use crate::backup;
use crate::decrypt::{self, Decryptor};
use crate::filework;
use crate::haptics::Haptics;
use crate::relabel;
use crate::input::{monotonic_ms, Event, Inputs};
use crate::merge;
use crate::partwork;
use crate::pty;
use crate::readings::{Reading, Readings};
use crate::secure;
use crate::services;
use crate::settings;
use crate::systems;
use crate::updates;
use crate::wipe::{self, Eraser, Measurer, Step};
use crate::wlan;
use anyhow::{anyhow, ensure, Context, Result};
use skyward_block::fsck::Fixed;
use skyward_block::{fstab, mount, probe};
use skyward_config::{DeviceConfig, Service};
use skyward_crypto::data::{Closed, Opened};
use skyward_crypto::refused::Refused;
use skyward_install::asked::{self, Needs};
use skyward_install::{Detach, Installer, Options};
use skyward_sys::bcb::{self, Keeps, Work, REFORMATS};
use skyward_sys::control::{Control, Request};
use skyward_sys::Power;
use skyward_files::Ownership;
use skyward_block::usb::{self, Drive};
use skyward_net::download::{self, Failure};
use skyward_net::http::Servers;
use skyward_net::release::{Installed, Release, Unanswered};
use skyward_net::saved::SavedNetworks;
use skyward_net::wlan::{Power as WlanPower, Stage as Joining, Wlan};
use skyward_sys::sleep::{Sleeper, Slept};
use skyward_sys::uevent;
use skyward_systems::Who;
use skyward_ui::app::{
    App, Asked, BackupAt, BackupEnd, BackupEntry, BackupRefusal, ClashChoice, Data, DownloadEnd, Effect, EraseStop, FileKind, FileOp,
    FileRow, FileTask, FolderRefused, FsAction, FsRow, Have, Held, ItemEnd, ItemState, JobEnd, Keep, Keys, LeftOut, LeftOutWhy, Log, LogSources,
    Missing, MountFailure, NotUnlocked, Part, PartKind, PartStop, Place, RenameRefused, Screen, Shot, SkywardEnd, SkywardStage, Target,
    Touch, UsbDrive, UsbLink, Wipe, DATA_OPENING, DATA_PARTITION, DOWNLOADS, INSTALL_UNFINISHED, USB_DRIVE,
};
use skyward_ui::fmt::TimeZone;
use skyward_ui::settings::{Keeper, Kept};
use skyward_ui::surface::kms::KmsSurface;
use skyward_ui::{Canvas, Fonts, Lang, Surface};
use skyward_vab::{Merge, Standing};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long init may take to hand the USB port to another function: the
/// program behind the new one has to start and get ready first.
const USB_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the page shows that the work the system asked for is done
/// before the phone starts the system or powers off.
const LEAVE_AFTER_MS: u64 = 1500;

/// How long after the screen starts a touch panel may still come up; with
/// none by then, the pages are worked with the keys, their light shown.
const TOUCH_WAIT: Duration = Duration::from_secs(5);

/// How long a panel gone dark rests, ready to light again at once, before
/// the display turns off; the phone's own system keeps its panel dozing
/// about as long after the screen goes off.
const REST: Duration = Duration::from_secs(5);

/// Where logs saved to the temporary folder go, in the recovery service's
/// own folder, and where in internal storage the others do.
const TMP_LOGS: &str = "/skyward/run/logs";
const STORAGE_LOGS: &str = "Skyward/logs";

/// The folder of internal storage the system saves its own screenshots in,
/// which the gallery shows as its screenshots, and where in the recovery
/// service's own folder a screenshot waits for internal storage to open.
const SCREENSHOTS: &str = "DCIM/Screenshots";
const HELD_SCREENSHOTS: &str = "/skyward/run/screenshots";

/// The panel backlight under /sys/class/backlight.
struct Backlight {
    path: PathBuf,
    /// The raw level at the top of the slider: the panel's normal maximum.
    top: u32,
    /// The raw level last written, where it is known to stand. It starts
    /// unknown, and is forgotten as the panel comes on from off: enabling
    /// a panel can set its backlight to 0 in the driver while the file
    /// still reads the level from before, and a level only written where
    /// it changes would then never be written again.
    level: Option<u32>,
}

impl Backlight {
    fn open() -> Result<Self> {
        let mut dirs: Vec<PathBuf> = fs::read_dir("/sys/class/backlight")
            .context("read /sys/class/backlight")?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<_>>()?;
        dirs.sort();
        // Qualcomm panels expose panel0-backlight; take it when present.
        let dir = dirs
            .iter()
            .find(|d| d.file_name().is_some_and(|n| n == "panel0-backlight"))
            .or(dirs.first())
            .ok_or_else(|| anyhow!("no backlight device"))?
            .clone();
        let read = |name: &str| -> Result<u32> {
            fs::read_to_string(dir.join(name))
                .with_context(|| format!("read {}/{name}", dir.display()))?
                .trim()
                .parse()
                .with_context(|| format!("parse {name}"))
        };
        let top = normal_max(read("max_brightness")?)?;
        // Read once so a file that cannot be read is told of now; the
        // level itself is not taken as standing, as above.
        let _ = read("brightness")?;
        Ok(Backlight { path: dir.join("brightness"), top, level: None })
    }

    /// Light the panel at `level` of its normal maximum, or turn it off
    /// with `None`. The file is written only when the raw level changes.
    fn show(&mut self, level: Option<f32>) -> Result<()> {
        let raw = level.map_or(0, |v| ((v.clamp(0.0, 1.0) * self.top as f32).round() as u32).max(1));
        if self.level != Some(raw) {
            fs::write(&self.path, raw.to_string()).with_context(|| format!("write {}", self.path.display()))?;
            eprintln!("backlight {raw}");
            self.level = Some(raw);
        }
        Ok(())
    }

    /// Forget the level last written, so the next one is written whatever
    /// it is: the panel coming on from off may have set its backlight to
    /// 0 in the driver after it was written.
    fn forget(&mut self) {
        self.level = None;
    }

    /// How the backlight stands, for a wake log: the file, the level last
    /// written where it is known, and what the file reads now.
    fn describe(&self) -> String {
        let reads = fs::read_to_string(&self.path).map(|s| s.trim().to_string()).unwrap_or_else(|e| format!("unreadable: {e}"));
        format!("backlight {} last written {:?}, reads {reads}", self.path.display(), self.level)
    }
}

/// How a panel's node in the device tree may give its normal maximum: the
/// property holding it, and the one holding the whole range on the same
/// scale. The 13 Ultra's panel gives both on a finer scale of its own that
/// spans the same light as the backlight's range; the 17 Ultra's gives them
/// on the backlight's own scale. The panels of the Xiaomi 13 and 15, of the
/// 14 and the K80 series and one of the K90's give it only as the level
/// their factory tests drive the panel to, on the backlight's own scale:
/// the 13 Ultra's panels give that level as well, and it comes to the same
/// half of their range as the normal maximum they give.
const NORMAL_MAX: [(&str, &str); 3] = [
    ("mi,normal-max-brightness-clone", "mi,max-brightness-clone"),
    ("mi,max-brightness-normal", "qcom,mdss-dsi-bl-max-level"),
    ("mi,mdss-dsi-fac-bl-max-level", "qcom,mdss-dsi-bl-max-level"),
];

/// The raw backlight level, out of `max`, at the panel's normal maximum.
/// Above it the panel runs in high brightness mode, which the stock system
/// keeps for strong sunlight and its slider does not reach. The panel the
/// display driver booted with gives that maximum in the device tree.
fn normal_max(max: u32) -> Result<u32> {
    let param = "/sys/module/msm_drm/parameters/dsi_display0";
    let boot = fs::read_to_string(param).with_context(|| format!("read {param}"))?;
    // The panel's node, then its configuration after a colon, as in
    // "qcom,mdss_dsi_m1_42_02_0a_dsc_cmd:"; the driver takes no name
    // without the colon either.
    let (name, _) = boot.trim().split_once(':').with_context(|| format!("{param} names no panel: {boot:?}"))?;
    let soc = Path::new("/proc/device-tree/soc");
    let node = fs::read_dir(soc)
        .with_context(|| format!("read {}", soc.display()))?
        .map(|e| e.map(|e| e.path().join(name)))
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .find(|p| p.is_dir())
        .ok_or_else(|| anyhow!("panel {name} is not in the device tree"))?;
    let cell = |prop: &str| -> Result<u32> {
        let path = node.join(prop);
        let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let cell: [u8; 4] = bytes.as_slice().try_into().map_err(|_| anyhow!("{} is not one cell", path.display()))?;
        Ok(u32::from_be_bytes(cell))
    };
    let (normal, full) = NORMAL_MAX
        .iter()
        .find(|(normal, _)| node.join(normal).exists())
        .with_context(|| format!("panel {name} gives its normal maximum as none of {NORMAL_MAX:?}"))?;
    let (normal, full) = (cell(normal)?, cell(full)?);
    ensure!(normal > 0 && normal <= full, "panel {name}: normal maximum {normal} out of {full}");
    Ok((f64::from(max) * f64::from(normal) / f64::from(full)).round() as u32)
}

/// Leave recovery for the chosen target.
fn power(target: Target) -> Result<()> {
    skyward_sys::power(match target {
        Target::System => Power::System,
        Target::Recovery => Power::Recovery,
        Target::Fastboot => Power::Fastboot,
        Target::Bootloader => Power::Bootloader,
        Target::Edl => Power::Edl,
        Target::PowerOff => Power::Off,
    })
}

/// File transfer: the service offering internal storage to a computer over
/// USB, whether it offers the storage now, and the zone it tells the times
/// of files in.
struct Transfer {
    service: skyward_mtp::Service,
    offered: bool,
    zone: TimeZone,
}

impl Transfer {
    /// Serve file transfer; the port offers it from when it next rests.
    fn start(cfg: &DeviceConfig, info: &skyward_info::DeviceInfo, zone: &TimeZone) -> Result<Transfer> {
        let device = skyward_mtp::Device {
            manufacturer: cfg.device.brand.clone(),
            model: info.model.clone(),
            version: format!("Skyward {}", skyward_info::VERSION),
            serial: skyward_sys::prop("ro.serialno").unwrap_or_default(),
            name: info.model.clone(),
            battery: Box::new(|| skyward_info::battery_now().ok().flatten().map(|b| b.level)),
        };
        let service = skyward_mtp::Service::start(device, zone.clone())?;
        skyward_sys::usb::set_mtp(true);
        Ok(Transfer { service, offered: false, zone: zone.clone() })
    }

    /// Offer internal storage, named for the computer in `lang`, or take it
    /// back. Once this returns, nothing the computer had under way in it
    /// goes on.
    fn offer(&mut self, offer: bool, lang: Lang) -> Result<()> {
        if offer != self.offered {
            let description = skyward_ui::fmt::storage_name(lang).into();
            let storage = offer.then(|| skyward_mtp::Storage { top: PathBuf::from(skyward_crypto::data::SDCARD), description });
            self.service.offer(storage)?;
            self.offered = offer;
        }
        Ok(())
    }

    /// Stop serving: a port at rest goes to what it offers without file
    /// transfer first.
    fn stop(self, rests: bool) -> Result<()> {
        skyward_sys::usb::set_mtp(false);
        let switched = if rests { skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT) } else { Ok(()) };
        let stopped = self.service.stop();
        switched.and(stopped)
    }
}

/// Take internal storage back from file transfer, if it is on, before work
/// that erases or rewrites the data partition, or installs; whether that
/// work can start, which the page is told otherwise.
fn withhold(transfer: &mut Option<Transfer>, app: &mut App, now: u64) -> Result<bool> {
    let Some(t) = transfer else { return Ok(true) };
    match t.offer(false, app.state.lang) {
        Ok(()) => Ok(true),
        Err(e) => {
            skyward_sys::kmsg(&format!("file transfer kept internal storage: {e:#}"))?;
            app.report(&skyward_ui::fmt::transfer_kept(app.state.lang, &format!("{e:#}")), now);
            Ok(false)
        }
    }
}

/// Whether the phone's fastbootd runs, as init tells it, and how far a
/// computer has the port, as the USB controller tells it.
fn fastboot_status() -> Result<(bool, UsbLink)> {
    let running = skyward_sys::prop("init.svc.fastbootd").as_deref() == Some("running");
    Ok((running, usb_link()?))
}

/// Light the panel, as on a cable going in or out, when the battery as it
/// `was` and as it `is` disagree on whether a charger or a computer powers
/// the phone.
fn plug(app: &mut App, was: &Option<skyward_info::Battery>, is: &Option<skyward_info::Battery>, now: u64) -> Result<()> {
    let plugged = |b: &Option<skyward_info::Battery>| b.as_ref().is_some_and(|b| b.plugged);
    if plugged(was) != plugged(is) {
        skyward_sys::kmsg(if plugged(is) { "a charger or a computer powers the phone" } else { "the phone runs on its battery" })?;
        app.plugged(now, plugged(is));
    }
    Ok(())
}

/// The phone's readings that could not be taken, and why the log was last
/// told each could not: the battery's, read each second, and all the
/// phone's details, read less often and after what changes them.
#[derive(Default)]
struct Untaken {
    battery: skyward_sys::ToldOnce,
    details: skyward_sys::ToldOnce,
}

/// Take in how reading `what` went, `why` it failed where it did. A reading
/// that cannot be taken leaves the pages with the one they have, and what
/// is under way goes on; the log is told why, once for as long as the
/// reason stays the same.
fn untaken(told: &mut skyward_sys::ToldOnce, what: &str, why: Option<&anyhow::Error>) -> Result<()> {
    let why = why.map(|e| format!("{e:#}"));
    if told.untold(why.as_deref()) {
        skyward_sys::kmsg(&format!("{what} could not be read, and the pages keep what they have: {}", why.unwrap_or_default()))?;
    }
    Ok(())
}

/// Read all the phone's details anew into `info`, which keeps what it has
/// where they cannot be read. Read, the pages have them, where they came
/// up without.
fn read_details(cfg: &DeviceConfig, info: &mut skyward_info::DeviceInfo, told: &mut skyward_sys::ToldOnce, app: &mut App) -> Result<()> {
    let read = skyward_info::collect(cfg);
    untaken(told, "the phone's details", read.as_ref().err())?;
    if let Ok(read) = read {
        *info = read;
        app.came(Missing::Details);
    }
    Ok(())
}

/// How far a computer has the USB port, as the port's controller tells.
fn usb_link() -> Result<UsbLink> {
    let controller = skyward_sys::prop("sys.usb.controller").context("init names no USB controller")?;
    let path = Path::new("/sys/class/udc").join(controller).join("state");
    let state = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    Ok(match state.trim() {
        "configured" => UsbLink::Connected,
        "not attached" => UsbLink::Unplugged,
        _ => UsbLink::Connecting,
    })
}

/// What a request from misc shows on the pages that answer it.
fn asked(request: &bcb::Request) -> Asked {
    Asked {
        reason: request.reason.clone(),
        shutdown_after: request.shutdown_after,
        unhandled: match &request.work {
            Work::Unsupported(what) => Some(what.clone()),
            _ => None,
        },
    }
}

/// Read a folder for the file manager, as it is now.
fn list(app: &mut App, folder: String) -> Result<()> {
    let files = read_folder(Path::new(&folder)).map_err(|e| format!("{e:#}"));
    app.set_files(folder, files, unix_now()?);
    Ok(())
}

/// Read a folder of `place` to choose a file to install in, as it is now;
/// `folder` is its path from the place's top.
fn list_place(app: &mut App, place: Place, folder: String) -> Result<()> {
    let files = read_folder(&in_place(place, &folder)).map_err(|e| format!("{e:#}"));
    app.set_place(place, folder, files, unix_now()?);
    Ok(())
}

/// Where `path`, from the top of `place`, is: internal storage is the
/// owner's shared storage, where the data partition shows it.
fn in_place(place: Place, path: &str) -> PathBuf {
    let top = match place {
        Place::Storage => Path::new(skyward_crypto::data::SDCARD),
        Place::UsbDrive => Path::new(USB_DRIVE),
    };
    if path.is_empty() {
        top.to_path_buf()
    } else {
        top.join(path)
    }
}

/// The program that reads what logd keeps of what programs log.
const LOGCAT: &str = "/system/bin/logcat";

/// The folder of an export that the records the kernel kept across the
/// last restart go in, each under its own name.
const KEPT_RECORDS: &str = "pstore";

/// Which of the logs that are not always there the phone has now: the
/// programs' own while logd runs for logcat to read, and the records the
/// kernel kept across the last restart.
fn log_sources() -> Result<LogSources> {
    let system = skyward_sys::prop("init.svc.logd").as_deref() == Some("running") && Path::new(LOGCAT).exists();
    Ok(LogSources { system, kept: kept_records()?.len() })
}

/// The records the kernel kept across the last restart, pstore mounted
/// where it shows them if it is not yet: read-only, so that nothing done
/// there erases one. None on a kernel that keeps none.
fn kept_records() -> Result<Vec<PathBuf>> {
    let at = Path::new(skyward_info::PSTORE);
    if !at.is_dir() {
        return Ok(Vec::new());
    }
    if !mount::is_mount_point(at)? {
        mount::mount(Path::new("pstore"), at, "pstore", &["ro", "nodev", "noexec", "nosuid"].map(String::from))?;
    }
    skyward_info::kept_records(at)
}

/// What the phone's own programs logged since this start, as logcat prints
/// it: each line with its date and the zone its time is in.
fn logcat() -> Result<Vec<u8>> {
    let out = std::process::Command::new(LOGCAT)
        .args(["-d", "-b", "main,system,crash", "-v", "threadtime", "-v", "year", "-v", "zone"])
        .output()
        .with_context(|| format!("run {LOGCAT}"))?;
    ensure!(out.status.success(), "{LOGCAT} ended with {}: {}", out.status, String::from_utf8_lossy(&out.stderr).trim());
    Ok(out.stdout)
}

/// Save `logs` into a folder of their own in `into`, named by when they
/// were saved in the zone the settings chose: the recovery's own, with
/// what update_engine wrote while it last installed an update and what the
/// last install script wrote; the kernel's; what the phone's own programs
/// logged; and the records the kernel kept across the last restart. With
/// them goes `device`, what is known of the phone. Each file is owned as a
/// copy into the folder would be. Gives the folder.
fn export_logs(logs: &[Log], device: &str, into: &Path, zone: &TimeZone) -> Result<PathBuf> {
    let there = into.ancestors().find(|p| p.exists()).context("the root is always there")?;
    let ownership = ownership(there)?;
    let folder = into.join(skyward_ui::fmt::stamp(unix_now()?, zone));
    skyward_files::make_folders(&folder, ownership)?;
    let save = |name: &Path, contents: &[u8]| -> Result<()> {
        let path = folder.join(name);
        let mut file = skyward_files::make_file(&path, ownership)?;
        file.write_all(contents).with_context(|| format!("write {}", path.display()))?;
        file.sync_all().with_context(|| format!("write {}", path.display()))
    };
    save(Path::new("device.txt"), device.as_bytes())?;
    for log in logs {
        match log {
            Log::Recovery => {
                save(Path::new("recovery.log"), &fs::read(skyward_sys::LOG).with_context(|| format!("read {}", skyward_sys::LOG))?)?;
                for (name, path) in [("update_engine.log", skyward_install::ENGINE_LOG), ("install-script.log", skyward_install::SCRIPT_LOG)] {
                    match fs::read(path) {
                        Ok(log) => save(Path::new(name), &log)?,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e).with_context(|| format!("read {path}")),
                    }
                }
            }
            Log::Kernel => save(Path::new("kernel.log"), skyward_sys::kernel_log()?.as_bytes())?,
            Log::System => save(Path::new("logcat.log"), &logcat()?)?,
            Log::LastStart => {
                let records = kept_records()?;
                if !records.is_empty() {
                    skyward_files::make_folders(&folder.join(KEPT_RECORDS), ownership)?;
                }
                for record in records {
                    let name = record.file_name().context("a record has a name")?;
                    let kept = fs::read(&record).with_context(|| format!("read {}", record.display()))?;
                    save(&Path::new(KEPT_RECORDS).join(name), &kept)?;
                }
            }
        }
    }
    Ok(folder)
}

/// The last `most` bytes of `text`, from the start of a line.
fn tail(text: &[u8], most: usize) -> String {
    let from = text.len().saturating_sub(most);
    let text = &text[from..];
    let text = match text.iter().position(|&b| b == b'\n') {
        Some(at) if from > 0 => &text[at + 1..],
        _ => text,
    };
    String::from_utf8_lossy(text).into_owned()
}

/// The marker that tells an automatic session folder from a folder of
/// logs exported by hand, and the markers its ending leaves: one where
/// the recovery was left in the ordinary way, the other where a later
/// start found the session with no such ending, as a forced restart
/// leaves it.
const SESSION_MARKER: &str = "session.txt";
const SESSION_CLEAN: &str = "CLEAN.txt";
const SESSION_UNCLEAN: &str = "UNCLEAN.txt";

/// How often the session's logs are brought up to date in internal
/// storage, how often the kernel log among them is taken afresh, and how
/// long a failure to write them waits before it is tried again. The
/// recovery log is appended to; the kernel log is a snapshot of its tail,
/// taken over the one before only where it changed.
const SESSION_SYNC_EVERY: Duration = Duration::from_secs(1);
const SESSION_KERNEL_EVERY: Duration = Duration::from_secs(5);
const SESSION_RETRY_AFTER: Duration = Duration::from_secs(30);
const SESSION_KERNEL_TAIL: usize = 1024 * 1024;
const SESSION_RECOVERY_MOST: u64 = 2 * 1024 * 1024;

/// This start's logs, kept in internal storage as they grow, in a folder
/// of their own under `Skyward/logs`, so that a phone restarted by force
/// -- a dark panel, the power key held -- still holds them in Android
/// afterwards. Internal storage opens only once the data partition does,
/// so until then the logs wait where they are written anyway, in the
/// recovery's own folder and the kernel's ring, and are copied over
/// whole when it opens. Leaving in the ordinary way takes the folder
/// away again, so nothing is saved but where the phone is restarted
/// by force; a later start that finds a session still standing marks
/// and renames it as unclean, and leaves it there to be sent in.
struct SessionLogs {
    folder: Option<PathBuf>,
    ownership: Option<Ownership>,
    /// How much of the recovery log has been mirrored, and how much of
    /// it the mirror holds where the cap cut it short.
    mirrored: u64,
    kept: u64,
    truncated: bool,
    /// A hash of the kernel snapshot last written, where one was.
    kernel: Option<u64>,
    next_sync: Instant,
    next_kernel: Instant,
    failing: bool,
    clean: bool,
}

impl SessionLogs {
    fn new() -> SessionLogs {
        SessionLogs {
            folder: None,
            ownership: None,
            mirrored: 0,
            kept: 0,
            truncated: false,
            kernel: None,
            next_sync: Instant::now(),
            next_kernel: Instant::now(),
            failing: false,
            clean: false,
        }
    }

    fn started(&self) -> bool {
        self.folder.is_some()
    }

    /// Bring the session's folder up to date, starting it where internal
    /// storage has just opened. A failure is told to the kernel log once
    /// and tried again later; it never takes the pages down.
    fn keep(&mut self, zone: &TimeZone, device: Option<&str>, force: bool, kernel_now: bool) {
        if self.clean || (!force && Instant::now() < self.next_sync) {
            return;
        }
        // The folder went with the data partition where that was erased
        // and made afresh under this same start; a new session begins in
        // the storage that stands now.
        if self.folder.as_ref().is_some_and(|folder| !folder.exists()) {
            self.folder = None;
            self.ownership = None;
            self.mirrored = 0;
            self.kept = 0;
            self.truncated = false;
            self.kernel = None;
        }
        match self.sync(zone, device, kernel_now) {
            Ok(()) => {
                self.failing = false;
                self.next_sync = Instant::now() + SESSION_SYNC_EVERY;
            }
            Err(e) => {
                if !self.failing {
                    let _ = skyward_sys::kmsg(&format!("the session logs were not kept: {e:#}"));
                }
                self.failing = true;
                self.next_sync = Instant::now() + SESSION_RETRY_AFTER;
            }
        }
    }

    fn sync(&mut self, zone: &TimeZone, device: Option<&str>, kernel_now: bool) -> Result<()> {
        if self.folder.is_none() {
            self.start(zone, device)?;
        }
        let folder = self.folder.clone().context("the session folder stands")?;
        let ownership = self.ownership.context("the session folder's ownership is known")?;
        self.mirror_recovery(&folder)?;
        if kernel_now || Instant::now() >= self.next_kernel {
            self.snapshot_kernel(&folder, ownership)?;
            self.next_kernel = Instant::now() + SESSION_KERNEL_EVERY;
        }
        Ok(())
    }

    /// Make this session's folder, first marking any earlier session
    /// that ended without its clean marker and clearing any that ended
    /// with one. Neither is allowed to keep this session from starting.
    fn start(&mut self, zone: &TimeZone, device: Option<&str>) -> Result<()> {
        let root = Path::new(skyward_crypto::data::SDCARD).join(STORAGE_LOGS);
        let there = root.ancestors().find(|p| p.exists()).context("the root is always there")?;
        let root_ownership = ownership(there)?;
        skyward_files::make_folders(&root, root_ownership)?;
        let stamp = skyward_ui::fmt::stamp(unix_now()?, zone);
        match preserve_unclean(&root, root_ownership, &stamp) {
            Ok(kept) => {
                for folder in kept {
                    let _ = skyward_sys::kmsg(&format!("a session that did not end cleanly is kept as {}", folder.display()));
                }
            }
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("sessions that did not end cleanly were not marked: {e:#}"));
            }
        }
        if let Err(e) = prune_clean(&root, 0) {
            let _ = skyward_sys::kmsg(&format!("old session logs were not cleared: {e:#}"));
        }
        let mut folder = None;
        for nth in 1.. {
            let name = if nth == 1 { format!("session-{stamp}") } else { format!("session-{stamp}-{nth}") };
            match skyward_files::make_folder(&root, &name, root_ownership) {
                Ok(made) => {
                    folder = Some(made);
                    break;
                }
                Err(e) if e.is::<skyward_files::Taken>() => continue,
                Err(e) => return Err(e),
            }
        }
        let folder = folder.context("a name is found")?;
        let ownership = ownership(&folder).unwrap_or(root_ownership);
        write_new(&folder.join(SESSION_MARKER), format!("Skyward session logs, started {stamp}.\nrecovery.log and kernel.log are kept up to date here while internal storage is open.\nLeaving recovery in the ordinary way takes this folder away; a session found still standing at a later start ended by a forced restart, is marked {SESSION_UNCLEAN} and renamed with -unclean, and kept.\n").as_bytes(), ownership)?;
        if let Some(device) = device {
            write_new(&folder.join("device.txt"), device.as_bytes(), ownership)?;
        }
        write_new(&folder.join("recovery.log"), b"", ownership)?;
        write_new(&folder.join("kernel.log"), b"", ownership)?;
        sync_folder(&folder)?;
        sync_folder(&root)?;
        let _ = skyward_sys::kmsg(&format!("the session logs are kept in {}", folder.display()));
        self.folder = Some(folder);
        self.ownership = Some(ownership);
        Ok(())
    }

    /// Append what the recovery log has grown by since the last mirror,
    /// up to the cap. What is past the cap is passed over, so the mirror
    /// stays the size it is allowed.
    fn mirror_recovery(&mut self, folder: &Path) -> Result<()> {
        let mut source = fs::File::open(skyward_sys::LOG).with_context(|| format!("read {}", skyward_sys::LOG))?;
        let len = source.metadata().with_context(|| format!("look at {}", skyward_sys::LOG))?.len();
        if len < self.mirrored {
            self.mirrored = len;
            return Ok(());
        }
        if len == self.mirrored {
            return Ok(());
        }
        let room = SESSION_RECOVERY_MOST.saturating_sub(self.kept);
        let take = (len - self.mirrored).min(room);
        let mut bytes = vec![0u8; take as usize];
        source.seek(SeekFrom::Start(self.mirrored)).with_context(|| format!("read {}", skyward_sys::LOG))?;
        source.read_exact(&mut bytes).with_context(|| format!("read {}", skyward_sys::LOG))?;
        let path = folder.join("recovery.log");
        let mut file = fs::OpenOptions::new().append(true).open(&path).with_context(|| format!("write {}", path.display()))?;
        file.write_all(&bytes).with_context(|| format!("write {}", path.display()))?;
        self.kept += take;
        if len - self.mirrored > take && !self.truncated {
            file.write_all(b"\n[the session recovery log is cut here; later lines are not kept]\n").with_context(|| format!("write {}", path.display()))?;
            self.truncated = true;
        }
        file.sync_data().with_context(|| format!("write {}", path.display()))?;
        self.mirrored = len;
        Ok(())
    }

    /// Write the kernel log's tail over the snapshot before, by way of a
    /// file beside it, so a restart in the middle leaves the earlier
    /// snapshot whole. One that has not changed is not written again.
    fn snapshot_kernel(&mut self, folder: &Path, ownership: Ownership) -> Result<()> {
        let kernel = skyward_sys::kernel_log().unwrap_or_default();
        let text = tail(kernel.as_bytes(), SESSION_KERNEL_TAIL);
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let hash = hasher.finish();
        let path = folder.join("kernel.log");
        if self.kernel == Some(hash) && path.exists() {
            return Ok(());
        }
        let writing = folder.join("kernel.log.new");
        match fs::remove_file(&writing) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("take away {}", writing.display())),
            _ => {}
        }
        write_new(&writing, text.as_bytes(), ownership)?;
        fs::rename(&writing, &path).with_context(|| format!("move {} over {}", writing.display(), path.display()))?;
        sync_folder(folder)?;
        self.kernel = Some(hash);
        Ok(())
    }

    /// Take the session folder away, where one stands, for leaving in
    /// the ordinary way: nothing is saved but where the phone is
    /// restarted by force. Where leaving then fails, the next keeping
    /// finds the folder gone and starts a fresh session.
    fn discard(&self) -> Result<()> {
        let Some(folder) = &self.folder else { return Ok(()) };
        fs::remove_dir_all(folder).with_context(|| format!("take away {}", folder.display()))?;
        if let Some(root) = folder.parent() {
            sync_folder(root)?;
        }
        Ok(())
    }

    /// Write the clean marker, where a session folder stands: the
    /// fallback where the folder cannot be taken away on leaving, so
    /// a later start clears it instead of keeping it as unclean. The
    /// caller takes it away again where leaving then fails, so the
    /// session goes on as one that has not ended.
    fn mark_clean(&self, zone: &TimeZone, target: Target) -> Result<()> {
        let Some(folder) = &self.folder else { return Ok(()) };
        let ownership = self.ownership.context("the session folder's ownership is known")?;
        let stamp = skyward_ui::fmt::stamp(unix_now()?, zone);
        write_new(&folder.join(SESSION_CLEAN), format!("ended cleanly {stamp}, leaving for {target:?}\n").as_bytes(), ownership)?;
        sync_folder(folder)
    }

    fn unmark_clean(&self) {
        if let Some(folder) = &self.folder {
            let _ = fs::remove_file(folder.join(SESSION_CLEAN));
        }
    }
}

/// Write `contents` into a new file at `path`, flushed before it is
/// counted written.
fn write_new(path: &Path, contents: &[u8], ownership: Ownership) -> Result<()> {
    let mut file = skyward_files::make_file(path, ownership)?;
    file.write_all(contents).with_context(|| format!("write {}", path.display()))?;
    file.sync_all().with_context(|| format!("write {}", path.display()))
}

/// Flush a folder, so the names made or moved in it stand.
fn sync_folder(folder: &Path) -> Result<()> {
    fs::File::open(folder).and_then(|file| file.sync_all()).with_context(|| format!("write {}", folder.display()))
}

/// The automatic session folders in `root`, by name.
fn session_folders(root: &Path) -> Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(folders),
        Err(e) => return Err(e).with_context(|| format!("read {}", root.display())),
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", root.display()))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("session-") && path.is_dir() && path.join(SESSION_MARKER).exists() {
            folders.push(path);
        }
    }
    folders.sort();
    Ok(folders)
}

/// Mark every session in `root` that has no clean marker as unclean and
/// rename it so, where it is not already, and give where each stands
/// now. One that cannot be marked does not keep the others from being.
fn preserve_unclean(root: &Path, ownership: Ownership, stamp: &str) -> Result<Vec<PathBuf>> {
    let mut kept = Vec::new();
    let mut failed = None;
    for folder in session_folders(root)? {
        if folder.join(SESSION_CLEAN).exists() {
            continue;
        }
        match preserve_one(&folder, ownership, stamp) {
            Ok(there) => kept.push(there),
            Err(e) => failed = Some(e),
        }
    }
    match failed {
        Some(e) if kept.is_empty() => Err(e),
        _ => Ok(kept),
    }
}

fn preserve_one(folder: &Path, ownership: Ownership, stamp: &str) -> Result<PathBuf> {
    let marker = folder.join(SESSION_UNCLEAN);
    if !marker.exists() {
        write_new(&marker, format!("found without {SESSION_CLEAN} at the start of {stamp}: the session before ended by a forced restart, a crash, or a restart asked for outside the pages.\nIts logs are kept here as they stood.\n").as_bytes(), ownership)?;
        sync_folder(folder)?;
    }
    let name = folder.file_name().context("a session folder has a name")?.to_string_lossy().into_owned();
    if name.ends_with("-unclean") {
        return Ok(folder.to_path_buf());
    }
    let renamed = folder.with_file_name(format!("{name}-unclean"));
    if renamed.exists() {
        return Ok(folder.to_path_buf());
    }
    fs::rename(folder, &renamed).with_context(|| format!("rename {} to {}", folder.display(), renamed.display()))?;
    if let Some(root) = folder.parent() {
        sync_folder(root)?;
    }
    Ok(renamed)
}

/// Take away all but the newest `keep` sessions in `root` that ended
/// cleanly. The rest stand, however many there are.
fn prune_clean(root: &Path, keep: usize) -> Result<()> {
    let mut clean: Vec<PathBuf> = session_folders(root)?.into_iter().filter(|folder| folder.join(SESSION_CLEAN).exists()).collect();
    clean.sort();
    let spare = clean.len().saturating_sub(keep);
    for folder in clean.into_iter().take(spare) {
        fs::remove_dir_all(&folder).with_context(|| format!("take away {}", folder.display()))?;
    }
    if spare > 0 {
        sync_folder(root)?;
    }
    Ok(())
}

/// Save `frame`, what the panel shows, as a picture named for when it was
/// taken: into the gallery's screenshots where internal storage is open, as
/// `storage` says, and otherwise into the recovery's own memory until it
/// opens. Each is made as the system makes what it saves there.
fn save_screenshot(frame: &Canvas, storage: bool, zone: &TimeZone) -> Result<Shot> {
    let (folder, shot) = match storage {
        true => (Path::new(skyward_crypto::data::SDCARD).join(SCREENSHOTS), Shot::Album),
        false => (PathBuf::from(HELD_SCREENSHOTS), Shot::Held),
    };
    let there = folder.ancestors().find(|p| p.exists()).context("the root is always there")?;
    let ownership = ownership(there)?;
    skyward_files::make_folders(&folder, ownership)?;
    let path = folder.join(skyward_ui::fmt::screenshot_name(unix_ms_now()?, zone));
    let file = skyward_files::make_file(&path, ownership)?;
    let mut out = std::io::BufWriter::new(&file);
    frame.write_png(&mut out).with_context(|| format!("write {}", path.display()))?;
    out.flush().with_context(|| format!("write {}", path.display()))?;
    drop(out);
    file.sync_all().with_context(|| format!("write {}", path.display()))?;
    skyward_sys::kmsg(&format!("screenshot saved as {}", path.display()))?;
    Ok(shot)
}

/// Move the screenshots held while internal storage was closed into the
/// gallery's, now that it is open: each keeps its name, and is made there
/// as the system makes what it saves.
fn keep_held_screenshots() -> Result<()> {
    let held = Path::new(HELD_SCREENSHOTS);
    let shots = match fs::read_dir(held) {
        Ok(entries) => entries.map(|e| e.map(|e| e.path())).collect::<std::io::Result<Vec<_>>>().with_context(|| format!("read {}", held.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("read {}", held.display())),
    };
    if shots.is_empty() {
        return Ok(());
    }
    let album = Path::new(skyward_crypto::data::SDCARD).join(SCREENSHOTS);
    let there = album.ancestors().find(|p| p.exists()).context("the root is always there")?;
    let ownership = ownership(there)?;
    skyward_files::make_folders(&album, ownership)?;
    let stop = std::sync::atomic::AtomicBool::new(false);
    skyward_files::move_into(&shots, &album, skyward_files::Clash::KeepBoth, ownership, &stop, &mut |_| {})?;
    skyward_sys::kmsg(&format!("{} screenshots held in {} moved into {}", shots.len(), held.display(), album.display()))
}

/// The folder backups go in and are found in, in `place`.
fn backups_in(place: Place) -> PathBuf {
    in_place(place, skyward_backup::FOLDER)
}

/// The backups in `place`: each folder in its backups folder, with what its
/// manifest records or why that cannot be read. A place with no backups
/// folder has none.
fn backups_at(place: Place) -> Result<Vec<BackupEntry>> {
    let folder = backups_in(place);
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("read {}", folder.display())),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", folder.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !entry.file_type().with_context(|| format!("look at {}", entry.path().display()))?.is_dir() {
            continue;
        }
        let held = skyward_backup::Manifest::read(&entry.path()).map(|m| held(&m)).map_err(|e| format!("{e:#}"));
        found.push(BackupEntry { place, name, held });
    }
    Ok(found)
}

/// What a backup's manifest records, as the pages show it.
fn held(m: &skyward_backup::Manifest) -> Held {
    Held {
        made: m.made,
        name: m.name.as_deref().and_then(skyward_backup::label),
        note: m.note.as_deref().and_then(skyward_backup::label),
        size: m.size(),
        parts: m.parts(),
        device: m.device.clone(),
        system: m.system.clone(),
        slot: skyward_vab::Slot::from_suffix(&m.slot),
        left_out: left_out(backup::unread(m)),
    }
}

/// Look for backups in the places asked, the restore page showing what is
/// found and saying why a place could not be looked in.
fn find_backups(app: &mut App, storage: bool, usb: bool, now: u64) {
    let mut found = Vec::new();
    for (place, look) in [(Place::Storage, storage), (Place::UsbDrive, usb)] {
        if look {
            match backups_at(place) {
                Ok(mut there) => found.append(&mut there),
                Err(e) => app.report(&format!("{e:#}"), now),
            }
        }
    }
    app.set_backups(found);
}

/// Change the backups kept in `place` as `change` does; a USB drive, shown
/// read-only, is made writable for it and read-only again after.
fn change_backups(place: Place, change: impl FnOnce() -> Result<()>) -> Result<()> {
    let drive = Path::new(USB_DRIVE);
    if place == Place::UsbDrive {
        skyward_block::mount::remount_writable(drive, true)?;
    }
    let changed = change();
    if place == Place::UsbDrive {
        let read_only = skyward_block::mount::remount_writable(drive, false);
        changed?;
        return read_only;
    }
    changed
}

/// Delete the backup in `folder` of `place`.
fn delete_backup(place: Place, folder: &Path) -> Result<()> {
    change_backups(place, || fs::remove_dir_all(folder).with_context(|| format!("delete {}", folder.display())))
}

/// Call the backup in `folder` of `place` `name` and note `note` of it,
/// either none for a backup with none. Its folder keeps its name.
fn name_backup(place: Place, folder: &Path, name: Option<&str>, note: Option<&str>) -> Result<()> {
    change_backups(place, || {
        let manifest = skyward_backup::Manifest::call(folder, name, note)?;
        skyward_sys::kmsg(&format!("the backup in {} is called {:?}, with the note {:?}", folder.display(), manifest.name, manifest.note))
    })
}

/// What a backup left out as it did not read, as the pages tell it.
fn left_out(unread: Vec<skyward_backup::archive::Unread>) -> Vec<LeftOut> {
    use skyward_backup::archive::Why;
    let why = |u: &skyward_backup::archive::Unread| match u.why {
        Why::NoKey => LeftOutWhy::NoKey,
        Why::Changed => LeftOutWhy::Changed,
        Why::Failed => LeftOutWhy::Failed(u.said.clone().unwrap_or_default()),
    };
    unread.iter().map(|u| LeftOut { path: u.path.clone(), why: why(u) }).collect()
}

/// How backing up or restoring ended, as its page tells it.
fn backup_end(end: backup::End) -> BackupEnd {
    match end {
        backup::End::Saved { folder, unread } => BackupEnd::Saved {
            name: folder.file_name().expect("a backup's folder has a name").to_string_lossy().into_owned(),
            left_out: left_out(unread),
        },
        backup::End::Restored { unmade } => BackupEnd::Restored { unmade: unmade.iter().map(|p| p.display().to_string()).collect() },
        backup::End::Stopped => BackupEnd::Stopped,
        backup::End::Refused(refusal) => BackupEnd::Refused(match refusal {
            backup::Refusal::Room { needed, free } => BackupRefusal::Room { needed, free },
            backup::Refusal::Update(state) => BackupRefusal::Update(state),
            backup::Refusal::OtherPhone(device) => BackupRefusal::OtherPhone(device),
            backup::Refusal::Resized(name) => BackupRefusal::Resized(name),
            backup::Refusal::OlderAndroid { was, now } => BackupRefusal::OlderAndroid { was, now },
            backup::Refusal::LowCharge(low) => BackupRefusal::LowCharge { level: low.level, charging: low.charging },
        }),
        backup::End::Failed(why) => BackupEnd::Failed(why),
    }
}

/// Now, in Unix seconds.
fn unix_now() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH).context("the clock is before 1970")?.as_secs() as i64)
}

/// Now, in Unix milliseconds.
fn unix_ms_now() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH).context("the clock is before 1970")?.as_millis() as i64)
}

/// The USB drive plugged in, and whether it is shown at [`USB_DRIVE`] or
/// why it could not be.
struct Plugged {
    drive: Drive,
    shown: Result<(), String>,
}

/// Look for the USB drive plugged in: one gone is taken away from where it
/// was shown, even with files on it still open, and one found in two looks
/// running is shown, the kernel having listed its partitions by then.
/// `seen` is a drive found by the look before that is not shown yet. What
/// the pages are told comes back when it changed.
fn look_for_drive(plugged: &mut Option<Plugged>, seen: &mut Option<String>) -> Result<Option<Option<UsbDrive>>> {
    let found = usb::drives()?.into_iter().find(Drive::ready);
    if let Some(p) = plugged {
        if found.is_some_and(|d| d.disk == p.drive.disk) {
            return Ok(None);
        }
        if p.shown.is_ok() {
            skyward_block::mount::umount_detach(Path::new(USB_DRIVE))?;
        }
        skyward_sys::kmsg(&format!("USB drive {} is gone", p.drive.disk))?;
        *plugged = None;
        *seen = None;
        return Ok(Some(None));
    }
    let Some(drive) = found else {
        *seen = None;
        return Ok(None);
    };
    if seen.as_deref() != Some(drive.disk.as_str()) {
        *seen = Some(drive.disk.clone());
        return Ok(None);
    }
    let shown = match usb::mount(&drive, Path::new(USB_DRIVE)) {
        Ok((part, filesystem)) => {
            skyward_sys::kmsg(&format!("USB drive {part} shown at {USB_DRIVE} as {filesystem}"))?;
            Ok(())
        }
        Err(e) => {
            skyward_sys::kmsg(&format!("USB drive {} not shown: {e:#}", drive.disk))?;
            Err(format!("{e:#}"))
        }
    };
    let told = match &shown {
        Ok(()) => UsbDrive::Shown,
        Err(why) => UsbDrive::Unreadable(why.clone()),
    };
    *plugged = Some(Plugged { drive, shown });
    *seen = None;
    Ok(Some(Some(told)))
}

/// What a choice on the clash page asks of the work on files.
fn clash_rule(choice: ClashChoice) -> skyward_files::Clash {
    match choice {
        ClashChoice::Replace => skyward_files::Clash::Replace,
        ClashChoice::Merge => skyward_files::Clash::Merge,
        ClashChoice::Skip => skyward_files::Clash::Skip,
        ClashChoice::KeepBoth => skyward_files::Clash::KeepBoth,
    }
}

/// What a copy or move into the folder `into` gives the entries it makes.
/// On the data partition each takes the owner, group and label the folder
/// gives its own, as the system makes them there; in shared storage, the
/// folder's permissions as well. Elsewhere each keeps what it had.
fn ownership(into: &Path) -> Result<Ownership> {
    use skyward_crypto::data;
    let at = Path::new(data::MOUNT);
    if !skyward_block::mount::is_mount_point(at)? {
        return Ok(Ownership::Kept);
    }
    let here = fs::metadata(into).with_context(|| format!("look at {}", into.display()))?;
    if here.dev() != fs::metadata(at).with_context(|| format!("look at {}", at.display()))?.dev() {
        return Ok(Ownership::Kept);
    }
    let real = fs::canonicalize(into).with_context(|| format!("find {}", into.display()))?;
    let shared = [data::SHARED_STORAGE, data::SDCARD].iter().any(|s| real.starts_with(s));
    Ok(if shared { Ownership::Shared } else { Ownership::Folder })
}

/// Why a folder or a file was not made, as its page tells it: its name is
/// taken, the filesystem it goes on is shown read only, or what the system
/// says.
fn folder_refused(e: &anyhow::Error) -> FolderRefused {
    if e.is::<skyward_files::Taken>() {
        FolderRefused::Taken
    } else if skyward_files::read_only(e) {
        FolderRefused::ReadOnly
    } else {
        FolderRefused::Failed(format!("{e:#}"))
    }
}

/// The page's name for a part erasing goes through.
fn part(step: Step) -> Part {
    match step {
        Step::Data => Part::Data,
        Step::Cache => Part::Cache,
        Step::Metadata => Part::Metadata,
        Step::AppData => Part::AppData,
        Step::Media => Part::Media,
        Step::AppCaches => Part::AppCaches,
        Step::SystemCaches => Part::SystemCaches,
        Step::Art => Part::Art,
        Step::Logs => Part::Logs,
        Step::Updates => Part::Updates,
        Step::Modules => Part::Modules,
        Step::Systems => Part::Systems,
        Step::Apps => Part::Apps,
        Step::Settings => Part::Settings,
        Step::Storage => Part::Storage,
    }
}

/// The part of the phone a choice of the wipe page erases.
fn step(choice: Wipe) -> Step {
    match choice {
        Wipe::AppData => Step::AppData,
        Wipe::Media => Step::Media,
        Wipe::Modules => Step::Modules,
        Wipe::AppCaches => Step::AppCaches,
        Wipe::SystemCaches => Step::SystemCaches,
        Wipe::Art => Step::Art,
        Wipe::Cache => Step::Cache,
        Wipe::Logs => Step::Logs,
        Wipe::Updates => Step::Updates,
    }
}

/// What a factory reset that keeps files leaves of internal storage, as
/// misc and the eraser name what its page chose.
fn keeps(keep: Keep) -> Keeps {
    match keep {
        Keep::Storage => Keeps::Storage,
        Keep::Backups => Keeps::Backups,
        Keep::Nothing => unreachable!("a reset that keeps nothing erases the data partition whole"),
    }
}

/// Start a factory reset that keeps files, its page following it; why it
/// cannot start ends it at once, on the same page. `asked` when it answers
/// the system, which could not start.
fn keeping_reset(app: &mut App, keep: Keep, systems: bool, asked: bool) -> Result<Eraser> {
    match wipe::reset(keeps(keep), systems) {
        Ok(reset) => {
            app.reset_started(keep, systems, asked, reset.steps().into_iter().map(part).collect());
            Eraser::start(move |tell| reset.carry_out(tell))
        }
        Err(stop) => {
            app.reset_started(keep, systems, asked, Vec::new());
            Eraser::stopped(stop)
        }
    }
}

/// How erasing stopped, as its page tells it.
fn erase_stop(stop: wipe::Stop) -> EraseStop {
    match stop {
        wipe::Stop::Refused(wipe::Refusal::Update(hold)) => EraseStop::Update(hold),
        wipe::Stop::Refused(wipe::Refusal::NotRebuilt) => EraseStop::NotRebuilt,
        wipe::Stop::Refused(wipe::Refusal::NoCache) => EraseStop::NoCache,
        wipe::Stop::Closed(why) => EraseStop::Closed(why),
        wipe::Stop::Locked(users) => EraseStop::Locked(users),
        wipe::Stop::Failed(step, e) => EraseStop::Failed(part(step), format!("{e:#}")),
    }
}

/// Start erasing all user data, its page following it; why it cannot
/// start ends it at once, on the same page. `asked` when the system asked
/// for it; `reformat` the filesystem every part is made afresh as, where
/// one was asked for.
fn factory_reset(app: &mut App, keep_memtag_mode: bool, asked: bool, reformat: Option<String>) -> Result<Eraser> {
    match wipe::factory_reset(reformat) {
        Ok(plan) => {
            app.erase_started(true, asked, plan.steps().into_iter().map(part).collect());
            Eraser::start(move |tell| plan.carry_out(keep_memtag_mode, tell))
        }
        Err(stop) => {
            app.erase_started(true, asked, Vec::new());
            Eraser::stopped(stop)
        }
    }
}

/// Start erasing all user data for rescue, the installing page saying so
/// meanwhile: as a factory reset erases it, the memory tagging asked of the
/// bootloader forgotten too.
fn rescue_wipe(app: &mut App) -> Result<Eraser> {
    app.rescue_wiping();
    match wipe::factory_reset(None) {
        Ok(plan) => Eraser::start(move |tell| plan.carry_out(false, tell)),
        Err(stop) => Eraser::stopped(stop),
    }
}

/// Start erasing parts on their own, its page following it: parts of the
/// data partition, and the cache partition, made afresh as `reformat`
/// where the system asked for that filesystem; `logs` are the phone's own
/// log folders. `asked` when the system asked for it. With `keep_backups`,
/// internal storage keeps the backups in it.
fn parts_wipe(app: &mut App, steps: Vec<Step>, logs: &[String], asked: bool, reformat: Option<String>, keep_backups: bool) -> Result<Eraser> {
    match wipe::parts(steps, logs, reformat, keep_backups) {
        Ok(parts) => {
            app.erase_started(false, asked, parts.steps().into_iter().map(part).collect());
            Eraser::start(move |tell| parts.carry_out(tell))
        }
        Err(stop) => {
            app.erase_started(false, asked, Vec::new());
            Eraser::stopped(stop)
        }
    }
}

/// The reasons the bootloader gives for a start that followed the kernel
/// stopping, as Android's own recovery lists them; it does not start an
/// install the system asked for before such a start.
const PANICS: [&str; 2] = ["kernel_panic", "Panic"];

/// Whether the phone came to the recovery after its kernel stopped.
pub fn panicked() -> bool {
    skyward_sys::prop("ro.boot.bootreason").is_some_and(|reason| PANICS.iter().any(|p| p.eq_ignore_ascii_case(&reason)))
}

/// An install the system asked for that waits for the data partition to
/// open, or for the user whose own files hold the package to unlock them.
struct Pending {
    package: asked::Asked,
    needs: Needs,
    retry: bool,
}

/// Start installing the package the system asked for.
fn install_asked(programs: &[Service], app: &App, pending: Pending) -> Result<Installer> {
    if pending.needs == Needs::Cache {
        let cache = wipe::cache()?.context("the phone has no cache partition")?;
        let at = Path::new(&cache.mount_point);
        if !mount::is_mount_point(at)? {
            fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
            mount::mount_ro(Path::new(&fstab::device(&cache)?), at)?;
        }
    }
    Installer::asked(pending.package, pending.retry, detach(programs.to_vec()), install_options(app))
}

/// Where a reboot rescue asked for goes: the target, and whether it is
/// rescue again, which the recovery is told in misc.
fn rescue_target(target: &str) -> (Target, bool) {
    match target {
        "bootloader" => (Target::Bootloader, false),
        "fastboot" => (Target::Fastboot, false),
        "recovery" => (Target::Recovery, false),
        "rescue" => (Target::Recovery, true),
        // As minadbd has it, anything else starts the system.
        _ => (Target::System, false),
    }
}

/// How a partition's work ended, as its page tells it.
fn item_end(item: partwork::Item) -> ItemEnd {
    match item {
        partwork::Item::Erased => ItemEnd::Erased,
        partwork::Item::Unshared => ItemEnd::Unshared,
        partwork::Item::NotShared(filesystem) => ItemEnd::NotShared(filesystem),
        partwork::Item::Fixed(Fixed::Clean) => ItemEnd::Clean,
        partwork::Item::Fixed(Fixed::Fixed) => ItemEnd::Fixed,
        partwork::Item::Made => ItemEnd::Made,
        // What the program said shows below.
        partwork::Item::Fixed(Fixed::Failed) => ItemEnd::Failed(None),
        partwork::Item::Failed(why) => ItemEnd::Failed(Some(why)),
    }
}

/// Why work on whole partitions stopped, as its page tells it.
fn part_stop(stop: partwork::Stop) -> PartStop {
    match stop {
        partwork::Stop::Refused(refusal) => PartStop::Refused(refusal),
        partwork::Stop::Unmounted(base) => PartStop::Unmounted(base),
        partwork::Stop::Failed(why) => PartStop::Failed(why),
    }
}

/// The partitions the filesystem page lists, in this order, where the
/// phone's table has them: the data partition, /metadata and the cache
/// partition. Each comes with what it holds now, its size, and the other
/// filesystems the table lists for it that the recovery makes. The data
/// partition reads only through its decryption, so what it holds is known
/// only once it is open; until then, any of the table's filesystems may be
/// it, and where the table lists one, it is that. /metadata keeps the key
/// the data partition opens with, which making it afresh would lose, so it
/// is offered no other.
fn read_filesystems() -> Result<Vec<FsRow>> {
    let mut rows = Vec::new();
    for (name, point) in [(DATA_PARTITION, "/data"), ("metadata", "/metadata"), ("cache", "/cache")] {
        let entries = fstab::read(point)?;
        let Some(entry) = entries.first() else { continue };
        let device = fstab::device(entry)?;
        let size = skyward_block::size_bytes(&device)?;
        let mut listed: Vec<String> = Vec::new();
        for e in &entries {
            if REFORMATS.contains(&e.filesystem.as_str()) && !listed.contains(&e.filesystem) {
                listed.push(e.filesystem.clone());
            }
        }
        let filesystem = match name {
            DATA_PARTITION => mount::visible(Path::new(point))?.map(|v| v.filesystem),
            _ => probe::filesystem(Path::new(&device))?,
        };
        let others = match (name, &filesystem) {
            ("metadata", _) => Vec::new(),
            (_, Some(held)) => listed.into_iter().filter(|fs| fs != held).collect(),
            (_, None) if listed.len() > 1 => listed,
            (_, None) => Vec::new(),
        };
        rows.push(FsRow { name: name.to_string(), mount_point: point.to_string(), filesystem, size, others });
    }
    Ok(rows)
}

/// The filesystem page's partition `name` for its work: the data partition,
/// or the table's first entry for another.
fn fs_part(name: &str) -> Result<partwork::Part> {
    if name == DATA_PARTITION {
        return Ok(partwork::Part::Data);
    }
    let point = format!("/{name}");
    let entry = fstab::read(&point)?.into_iter().next().with_context(|| format!("the phone's table has no {point}"))?;
    Ok(partwork::Part::Entry(entry))
}

/// What the pages act on: a touch or a key, what a program asked on the
/// recovery socket, or a USB drive plugged in or pulled out.
enum Incoming {
    /// The page shown first, which may ask for work as it shows.
    Arrived,
    Input(Event),
    Asked(Request),
    Drive(Option<UsbDrive>),
}

/// What a request on the recovery socket comes to. adbd asks for fastboot
/// while the slot's partitions are up, which fastbootd cannot work with, so
/// the phone restarts into fastboot as from the reboot page; fastbootd asks
/// for the recovery it runs in. A request that finds the recovery already
/// where it asks to be, as when the keys left fastboot first, needs nothing.
fn answer(request: Request, fastboot: bool) -> Vec<Effect> {
    match (request, fastboot) {
        (Request::Fastboot, false) => vec![Effect::Reboot(Target::Fastboot)],
        (Request::Recovery, true) => vec![Effect::EnterRecovery],
        _ => Vec::new(),
    }
}

/// Tell the pages which time zone the installed system is set to, where
/// one is named: `kept`, the one init keeps in the data partition, and
/// else the one the system is built to start in. A name the recovery
/// carries no rules for goes to the kernel log, and the clock stays in the
/// zone it keeps.
fn follow_system_zone(app: &mut App, kept: Option<&str>, info: &skyward_info::DeviceInfo) -> Result<()> {
    let Some(name) = kept.or(info.time_zone.as_deref()) else { return Ok(()) };
    match app.set_system_zone(name) {
        Ok(()) => skyward_sys::kmsg(&format!("the installed system keeps the time zone {name}")),
        Err(e) => skyward_sys::kmsg(&format!("the installed system's time zone is not followed: {e:#}")),
    }
}

/// The time zone init keeps in the data partition, once that is mounted.
/// One that cannot be read goes to the kernel log, and counts as none.
fn kept_time_zone() -> Result<Option<String>> {
    match skyward_info::kept_time_zone(Path::new(skyward_crypto::data::MOUNT)) {
        Ok(zone) => Ok(zone),
        Err(e) => {
            skyward_sys::kmsg(&format!("the time zone the installed system keeps was not read: {e:#}"))?;
            Ok(None)
        }
    }
}

/// Tell the kernel log how the data partition was mounted, where opening
/// it mounted it: the check made first, in full where it found something,
/// and the device it is read through.
fn log_mounted(mounted: &Opened) -> Result<()> {
    if let Some(checked) = &mounted.checked {
        skyward_sys::kmsg(&format!("the check of {} ended with {}", mounted.mapped.display(), checked.status))?;
        if checked.status != 0 {
            for line in checked.said.lines() {
                skyward_sys::kmsg(line)?;
            }
        }
    }
    skyward_sys::kmsg(&format!("{} holds {} at {}", mounted.mapped.display(), mounted.filesystem, skyward_crypto::data::MOUNT))
}

/// Show what the data partition still keeps closed: the first user whose
/// own files wait on a screen lock they set themselves, with the control
/// that lock is answered with, or nothing. Users whose credential the phone
/// made up open behind the owner and are never asked; one that did not
/// open goes to the kernel log with why. Where the phone's secure hardware
/// still holds off tries at the screen lock asked for, as an earlier try
/// was told, the page counts the rest of the wait down.
fn show_closed(app: &mut App, closed: &[Closed], now: u64) -> Result<()> {
    use skyward_crypto::user::Lock;
    skyward_sys::kmsg(&format!("the users whose own files are still closed: {:?}", closed.iter().map(|c| c.user).collect::<Vec<_>>()))?;
    for c in closed {
        if let Some(why) = &c.why {
            skyward_sys::kmsg(&format!("the files of user {} stay closed: {why}", c.user))?;
        }
    }
    let waiting = closed.iter().find(|c| !c.made_up).map(|c| {
        let keys = match c.lock {
            Lock::PATTERN => Keys::Pattern,
            Lock::PIN => Keys::Digits,
            _ => Keys::Letters,
        };
        (c.user, keys)
    });
    app.data_waiting(waiting);
    if let Some((user, _)) = waiting
        && let Some(left) = decrypt::held_off(user)?
    {
        app.held_off(left, now);
    }
    Ok(())
}

/// What the file manager lists for a folder: its entries, folders and
/// links to folders first, then by name ignoring case, each folder with how
/// many entries it holds. An entry gone by the time it is looked at, as
/// processes in /proc go, is left out.
fn read_folder(path: &Path) -> Result<Vec<FileRow>> {
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let mut rows = Vec::new();
    for entry in fs::read_dir(path).with_context(|| format!("read {}", path.display()))? {
        let full = entry.with_context(|| format!("read {}", path.display()))?.path();
        let meta = match fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(e).with_context(|| format!("stat {}", full.display())),
        };
        let kind = if meta.file_type().is_symlink() {
            let target = fs::read_link(&full).with_context(|| format!("read the link {}", full.display()))?;
            // A link to nothing leads to no folder.
            let folder = match fs::metadata(&full) {
                Ok(to) => to.is_dir(),
                Err(e) if gone(&e) => false,
                Err(e) => return Err(e).with_context(|| format!("follow {}", full.display())),
            };
            FileKind::Link { target: target.to_string_lossy().into_owned(), folder }
        } else if meta.is_dir() {
            // A folder that may not be read shows that in place of a count.
            let items = match fs::read_dir(&full) {
                Ok(inside) => Some(inside.count()),
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => None,
                Err(e) if gone(&e) => continue,
                Err(e) => return Err(e).with_context(|| format!("read {}", full.display())),
            };
            FileKind::Folder { items }
        } else if meta.is_file() {
            FileKind::File
        } else {
            FileKind::Special
        };
        let name = full.file_name().with_context(|| format!("{} has no name", full.display()))?.to_string_lossy().into_owned();
        rows.push(FileRow { name, kind, size: meta.len(), modified: meta.mtime(), mode: meta.mode(), uid: meta.uid(), gid: meta.gid() });
    }
    rows.sort_by_key(|r| (!matches!(r.kind, FileKind::Folder { .. } | FileKind::Link { folder: true, .. }), r.name.to_lowercase()));
    Ok(rows)
}

/// The slot's logical partitions and how each shows now, for the mount page.
/// A mounted partition is in use when a program holds it, or when one of
/// `services` this phone's build of the hardware runs is run from it: those
/// are started again from there whenever they end.
fn read_mounts(services: &[Service]) -> Result<Vec<skyward_ui::app::MountRow>> {
    use skyward_ui::app::MountRow;
    let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
    let shown = skyward_vab::mounted_partitions(slot)?;
    let holders = skyward_block::mount::holders()?;
    let props = skyward_info::installed_props(slot)?;
    let services: Vec<&Service> = services.iter().filter(|s| s.runs_on(&props)).collect();
    let mut rows = Vec::new();
    for base in skyward_vab::slot_bases(slot)? {
        let point = skyward_vab::mount_point(&base);
        let name = format!("{base}{}", slot.suffix());
        let mounted = shown.iter().find(|m| m.partition == name);
        let mut using = BTreeSet::new();
        if let Some(m) = mounted {
            using.extend(holders.get(&skyward_block::devnum(&m.device)?).into_iter().flatten().cloned());
            for s in services.iter().filter(|s| !s.oneshot && s.uses(&point)) {
                let program = Path::new(&s.path).file_name().with_context(|| format!("{} names no program", s.path))?;
                using.insert(program.to_string_lossy().into_owned());
            }
        }
        rows.push(MountRow {
            base,
            point: point.display().to_string(),
            mounted: mounted.is_some(),
            holders: using.into_iter().collect(),
        });
    }
    Ok(rows)
}

/// What the phone's boot control holds of the slots, or why it cannot be
/// asked.
fn read_slots() -> Result<skyward_vab::BootSlots, String> {
    let read = || -> Result<skyward_vab::BootSlots> {
        let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
        let control = skyward_vab::boot::BootControl::open(&binder, &hardware)?;
        control.slots()
    };
    read().map_err(|e| format!("{e:#}"))
}

/// Have the bootloader start `slot` next and give what the boot control
/// holds of the slots then, unless an update is in flight: it set the
/// slot it needs itself.
fn set_slot(slot: skyward_vab::Slot) -> Result<skyward_vab::BootSlots, String> {
    let set = || -> Result<skyward_vab::BootSlots> {
        let state = skyward_vab::snapshot_state()?;
        ensure!(state == skyward_vab::SnapshotState::None, "an update is in flight ({state:?}), and it set the slot it needs");
        // The second system starts only from the slot its boot set was put
        // in, and the installed system's goes back there first.
        skyward_systems::install::ensure_installed()?;
        let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
        let control = skyward_vab::boot::BootControl::open(&binder, &hardware)?;
        control.set_active(slot)?;
        skyward_sys::kmsg(&format!("slot {} starts next", slot.letter()))?;
        control.slots()
    };
    set().map_err(|e| format!("{e:#}"))
}

/// What has to happen before an update writes over the installed system's
/// partitions: the files the phone's own programs run from stay in memory,
/// and the booted slot's partitions come off.
fn detach(services: Vec<Service>) -> Detach {
    Box::new(move || {
        let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
        let mounted = skyward_vab::mounted_partitions(slot)?;
        let busy = services::pin(&services, &mounted)?;
        skyward_vab::release_partitions(slot, &busy)
    })
}

/// What an install does besides installing, as the install page's switches
/// are set: puts Skyward back into the recovery partitions it writes over,
/// on a phone that has them, and checks a zip's signature before its
/// install script runs.
fn install_options(app: &App) -> Options {
    Options { keep: app.state.keep_recovery && app.state.recovery_partitions, signed: app.state.check_signature }
}

/// How often the WLAN page scans while it shows.
const SCAN_EVERY: Duration = Duration::from_secs(10);

fn wlan_worker(w: &Option<wlan::Worker>) -> Result<&wlan::Worker> {
    w.as_ref().context("the phone's WLAN is not brought up")
}

/// The installed system, as the update server is told of it.
fn installed(cfg: &DeviceConfig, info: &skyward_info::DeviceInfo) -> Result<Installed> {
    let slot = info.slot.context("only an A/B phone is updated")?;
    let props = skyward_info::installed_props(slot)?;
    let prop = |name: &str| props.get(name).cloned().with_context(|| format!("the installed system says no {name}"));
    Ok(Installed {
        device: prop("ro.product.mod_device")?,
        version: prop(&cfg.device.os_version_prop)?,
        android: prop("ro.build.version.release")?,
        unlocked: skyward_block::boot_param("androidboot.flash.locked")?.as_deref() == Some("0"),
    })
}

/// Where `release`'s full package is downloaded to.
fn downloaded(release: &Release) -> PathBuf {
    Path::new(skyward_crypto::data::SDCARD).join(DOWNLOADS).join(&release.name)
}

/// What internal storage holds of `release`'s full package; nothing while it
/// cannot be read.
fn have(app: &App, release: &Release) -> Have {
    if !app.state.data.storage_open() {
        return Have::Nothing;
    }
    let path = downloaded(release);
    let size = |p: &Path| match fs::metadata(p) {
        Ok(m) => Some(m.len()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("read {}: {e}", p.display()));
            None
        }
    };
    match (size(&path), size(&download::partial(&path))) {
        (Some(whole), _) => Have::Whole(whole),
        (None, Some(part)) => Have::Part(part),
        (None, None) => Have::Nothing,
    }
}

/// Wait until a device, the installer or the recovery socket has something,
/// or `timeout_ms` passes.
fn wait(fds: &[i32], timeout_ms: i32) -> Result<()> {
    let mut polls: Vec<libc::pollfd> = fds.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    let n = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, timeout_ms) };
    if n < 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(err).context("poll input devices");
        }
    }
    Ok(())
}

/// How work on files ended, as its page tells it.
fn job_end(end: filework::End) -> JobEnd {
    match end {
        filework::End::Done => JobEnd::Done,
        filework::End::Stopped => JobEnd::Stopped,
        filework::End::Failed(why) => JobEnd::Failed(why),
    }
}

/// Run the pages. What `request`, read from misc, asks for decides the
/// first of them; asking for nothing, they start at `start`. `programs`
/// are the phone's own that the recovery keeps running: the
/// configuration's, and those the phone's partitions name for its keys.
/// `kept` is what the settings file held as the recovery started.
#[allow(clippy::too_many_arguments)]
pub fn run(cfg: &DeviceConfig, programs: &[Service], font: &Path, mono: &Path, kept: Kept, request: bcb::Request, start: Screen, dump: Option<&Path>) -> Result<()> {
    let mut pages = Pages::open(cfg, programs, font, mono, kept, request, start, dump)?;
    pages.begin()?;
    // The phone sleeps while its screen is off and nothing needs it awake.
    let sleeper = Sleeper::start()?;
    // A uevent may be a charger or a computer attached or taken away: the
    // battery is read at once, and the phone stays awake until it is.
    let uevents = uevent::Listener::open()?;
    loop {
        pages.turn(&sleeper, &uevents)?;
    }
}

/// The pages, and all the loop that runs them holds from one turn to the
/// next: the panel and what is drawn on it, what the phone tells of
/// itself, the request from misc, and the work under way, each on a thread
/// of its own.
struct Pages<'a> {
    cfg: &'a DeviceConfig,
    /// The phone's own programs that the recovery keeps running.
    programs: &'a [Service],
    /// What misc asked for as the recovery started.
    request: bcb::Request,
    /// Where each frame shown is written as well.
    dump: Option<&'a Path>,
    app: App,
    info: skyward_info::DeviceInfo,
    unread: Untaken,
    fonts: Fonts,
    /// The display surface. It is taken out only while a wake from off
    /// rebuilds it, the old DRM file being closed before the new one is
    /// opened; a rebuild that fails ends the pages, as a failed wake
    /// did before, and the process starts again.
    surface: Option<KmsSurface>,
    /// The frame last drawn.
    screen: Canvas,
    inputs: Inputs,
    started: Instant,
    /// Whether the wait for a touch panel to come up is over.
    touch_known: bool,
    /// adbd and fastbootd ask over it to go over to fastboot and back.
    control: Option<Control>,
    /// The vibration motor and the backlight, where each opened.
    haptics: Option<Haptics>,
    backlight: Option<Backlight>,
    keeper: Keeper,
    /// Keeps the file of the WLAN networks joined as the settings' is kept.
    networks: Keeper<SavedNetworks>,
    shown_clock: String,
    /// The page shown first, until it has been told it shows.
    arriving: Option<Incoming>,
    /// The readings are taken again on a thread of their own; those taken
    /// here as work ends say how it left the phone, and readings started
    /// before them are out of date.
    readings: Readings,
    read_at: Instant,
    /// When the battery was asked for at once, after a uevent; the phone
    /// stays awake until it is read.
    asked: Option<Instant>,
    /// Whether the panel's frame memory has been blacked out for an off
    /// panel; cleared once a real frame is shown again.
    blanked: bool,
    /// When the panel gone dark began to rest.
    rested_at: Option<Instant>,
    /// When the backlight is written again after a wake from off, the
    /// panel's enabling being done by then where it reset the backlight
    /// after it was first written.
    backlight_again_at: Option<Instant>,
    /// When how a wake from off went is told to the kernel log, the
    /// panel's enabling and the backlight's rewriting being in the logs
    /// by then.
    wake_outcome_at: Option<Instant>,
    /// This start's logs, kept in internal storage as they grow.
    session_logs: SessionLogs,
    /// Started for fastboot, the port goes to the phone's own fastbootd. The
    /// page says whether it came up and how far a computer has the port;
    /// why it did not come up goes to the kernel log and on screen.
    fastboot: bool,
    port_at: Instant,
    /// File transfer runs while its switch is on, and offers internal
    /// storage while that is open; one that does not start says why on
    /// screen, and the recovery carries on.
    transfer: Option<Transfer>,
    /// A sideload has the port, which goes back to rest once it ends.
    sideloading: bool,
    misc: PathBuf,
    /// Work the request asks for that goes on keeps the request in misc,
    /// so a restart halfway comes back to it, until it is done or the user
    /// leaves it for somewhere else.
    kept: bool,
    /// Once the work the system asked for is done, the page shows it for a
    /// moment; then the phone starts the system, or powers off where the
    /// request says to.
    leave: Target,
    leave_at: Option<u64>,
    installer: Option<Installer>,
    /// The install the system asked for, until the data partition it is in
    /// opens, or the user whose own files hold it unlocks them.
    pending: Option<Pending>,
    /// Where rescue asked the phone to leave for, once it lets USB go.
    rescue_leaves: Option<(Target, bool)>,
    eraser: Option<Eraser>,
    /// Measuring the data partition for the wipe pages, while they show.
    measurer: Option<Measurer>,
    /// Erasing the system asked for leaves on its own once it is done, as
    /// does erasing an update asked for, sideloaded with a restart after it;
    /// what the user chose waits for them.
    erase_leaves: bool,
    /// Erasing all user data rescue asked for, whose end goes back to rescue
    /// rather than to a page of its own.
    rescue_erasing: bool,
    /// Opening the data partition, or a user's own files in it, under way,
    /// and the users whose own files are still closed once it is open.
    decryptor: Option<Decryptor>,
    closed: Vec<Closed>,
    /// Work on whole partitions under way.
    part_worker: Option<partwork::Worker>,
    /// Copying, moving or deleting under way.
    worker: Option<filework::Worker>,
    /// Giving the data partition's files their SELinux labels under way.
    relabeler: Option<filework::Worker>,
    /// Backing up or restoring under way.
    backuper: Option<backup::Worker>,
    /// An update's merge followed: one the recovery found under way, which
    /// the kernel took up again as the snapshots were mapped, or one started
    /// on the update page.
    merger: Option<merge::Merger>,
    /// The second system's work, on a phone that can hold one.
    systems_worker: Option<systems::Worker>,
    /// A switch the system asked for, under way; then the phone starts the
    /// system switched to.
    switch_asked: bool,
    /// A switch went through and the phone is restarting into the system.
    switched: bool,
    /// The DNS servers the network joined gave, for looking names up.
    servers: Servers,
    /// The WLAN, on a phone whose driver the recovery brings up.
    wlan: Option<wlan::Worker>,
    /// The networks the WLAN was last told to ask for by name in its
    /// scans: those kept that hide their names.
    named: Vec<Vec<u8>>,
    scanned_at: Instant,
    /// Asking the update server, and downloading the full package.
    checker: Option<updates::Worker>,
    downloader: Option<updates::Worker>,
    /// Asking GitHub for Skyward's newest release, and updating to it.
    skyward_checker: Option<updates::Worker>,
    skyward_updater: Option<updates::Worker>,
    /// The terminal page's shell, from when the page first asks for one.
    shell: Option<pty::Shell>,
    /// The USB drive plugged in, looked for each second.
    plugged: Option<Plugged>,
    seen: Option<String>,
    drive_at: Instant,
}

impl<'a> Pages<'a> {
    /// Bring up the panel, the touchscreen and the pages, as the settings
    /// `kept` from the starts before leave them, with none of the work the
    /// request asks for started yet.
    #[allow(clippy::too_many_arguments)]
    fn open(cfg: &'a DeviceConfig, programs: &'a [Service], font: &Path, mono: &Path, kept: Kept, request: bcb::Request, start: Screen, dump: Option<&'a Path>) -> Result<Pages<'a>> {
        if cfg.display.density == 0 {
            return Err(anyhow!("{}: [display] density is required to lay out the UI", cfg.device.codename));
        }
        // The pages come up without a battery that cannot be read, as while no
        // driver for it is loaded; the readings taken each second bring it in
        // once it can.
        let mut unread = Untaken::default();
        let battery = skyward_info::battery_now();
        untaken(&mut unread.battery, "the battery", battery.as_ref().err())?;
        let battery = battery.unwrap_or_default();
        // So do they without the phone's details, with what its
        // configuration tells of it until a later reading brings them; and
        // without the vibration motor or the backlight where either does
        // not open. The home page tells what they came up without.
        let mut missing = Vec::new();
        let details = skyward_info::collect_with(cfg, battery.clone());
        untaken(&mut unread.details, "the phone's details", details.as_ref().err())?;
        let info = details.unwrap_or_else(|_| {
            missing.push(Missing::Details);
            skyward_info::DeviceInfo::of_config(cfg, battery)
        });
        let fonts = Fonts::load(font, 0, mono)?;
        let mut surface = KmsSurface::open("/dev/dri/card0")?;
        let (w, h) = surface.size();
        // A touch controller that follows the panel wakes as the panel goes
        // from rest to running, and at no other time. The recovery service
        // running again finds it as the earlier run left it, at rest where the
        // panel rested then, so the panel is put to rest and woken with a dark
        // frame, as every later wake wakes it, before the touchscreen is taken
        // in and told its settings: a controller at rest answers none of them.
        if skyward_sys::runs_again() {
            surface.rest()?;
            surface.present(&Canvas::new(w, h))?;
            surface.settle()?;
        }
        eprintln!("display {}", surface.describe());
        let inputs = Inputs::open(w, h, cfg.touch.writes.clone())?;
        let started = Instant::now();
        let control = Control::open()?;
        let haptics = match cfg.haptics.as_ref().map(Haptics::open).transpose() {
            Ok(haptics) => haptics,
            Err(e) => {
                skyward_sys::kmsg(&format!("the vibration motor did not open, and the pages come up without it: {e:#}"))?;
                missing.push(Missing::Vibration);
                None
            }
        };
        let backlight = match Backlight::open() {
            Ok(backlight) => Some(backlight),
            Err(e) => {
                skyward_sys::kmsg(&format!("the backlight did not open, and the panel stays as bright as it is: {e:#}"))?;
                missing.push(Missing::Brightness);
                None
            }
        };
        let first = match &request.work {
            Work::Fastboot => Screen::Fastboot,
            Work::PromptWipeData => Screen::CantStart,
            Work::Unsupported(_) => Screen::Unhandled,
            // The reset page opens over the home page, and leads on to
            // the decrypt page itself.
            Work::Reset { .. } => Screen::Home,
            Work::Menu
            | Work::Exit
            | Work::Update(_)
            | Work::WipeData { .. }
            | Work::WipeCache { .. }
            | Work::WipeAb { .. }
            | Work::Sideload { .. }
            | Work::Rescue
            | Work::UnshareBlocks
            | Work::SwitchSystem { .. }
            | Work::SystemStopped => start,
        };
        let mut app = App::new(first, w, h, cfg.display.density as f32 / 160.0);
        app.set_screen_corners(cfg.display.corner_radius as f32);
        // The settings kept from the starts before, read before the port came
        // up, are back before the first frame, and before file transfer
        // starts with its switch and the time zone. The pages speak the
        // language chosen then, or else the one the system named with the
        // work it asks for, or the one the installed system is built to
        // start in, or else the one they last spoke.
        if kept == Kept::Unreadable {
            missing.push(Missing::Settings);
        }
        // A locale that does not read as one names no language.
        let locale = request.locale.as_deref().or(info.locale.as_deref());
        let named = match locale.map(Lang::for_locale).transpose() {
            Ok(named) => named,
            Err(e) => {
                skyward_sys::kmsg(&format!("the locale named tells no language: {e:#}"))?;
                None
            }
        };
        app.take_settings(kept.held(), named);
        for what in missing {
            app.started_without(what);
        }
        let keeper = Keeper::new(&kept);
        // So are the WLAN networks joined then, which the WLAN joins again
        // by itself once it is on.
        let kept_networks = settings::read_networks()?;
        app.set_saved(kept_networks.held().cloned().unwrap_or_default());
        let networks = Keeper::new(&kept_networks);
        skyward_sys::kmsg(&format!(
            "the pages speak {:?}, {}, and the locale named is {}",
            app.state.lang,
            if app.state.language_chosen { "the language chosen" } else { "with none chosen" },
            locale.unwrap_or("none")
        ))?;
        // The clock follows the time zone the installed system was last
        // seen set to, or else the one it is built to start in, until the
        // data partition opens and tells which it is set to now. A phone
        // with no system names none, and keeps the zone chosen.
        if app.state.system_zone.is_none() {
            follow_system_zone(&mut app, None, &info)?;
        }
        app.set_now(unix_now()?);
        // The home page tells of a restart into the slot the system does not
        // run from now: an update or a switch left for the next boot.
        if info.slot.is_some() {
            app.set_boot_slots(read_slots());
        }
        app.set_asked(asked(&request));
        let screen = Canvas::new(w, h);
        // A page sliding over another draws on three screens' worth of canvas
        // besides the panel's: made ready now, the first slide finds them so.
        Canvas::keep_ready(w, h, 3);
        let readings = Readings::start(cfg)?;
        let read_at = Instant::now();
        let fastboot = first == Screen::Fastboot;
        let port_at = Instant::now();
        let mut transfer: Option<Transfer> = None;
        if app.state.file_transfer {
            match Transfer::start(cfg, &info, app.state.zone()) {
                Ok(t) => transfer = Some(t),
                Err(e) => {
                    skyward_sys::kmsg(&format!("file transfer did not start: {e:#}"))?;
                    app.file_transfer_failed(false, &skyward_ui::fmt::transfer_failed(app.state.lang, &format!("{e:#}")), monotonic_ms());
                }
            }
        }
        if fastboot {
            if let Err(e) = skyward_sys::usb::switch("fastboot", USB_TIMEOUT) {
                skyward_sys::kmsg(&format!("fastbootd has not taken the port: {e:#}"))?;
                app.report(&format!("{e:#}"), monotonic_ms());
            }
            let (running, link) = fastboot_status()?;
            app.set_fastboot(running, link);
        }
        // The wipe page offers the cache partition where the phone's table has
        // one; a table that does not read leaves it out, and the page still
        // works.
        app.state.cache_partition = match wipe::cache() {
            Ok(cache) => cache.is_some(),
            Err(e) => {
                skyward_sys::kmsg(&format!("whether the phone has a cache partition is not known: {e:#}"))?;
                false
            }
        };
        app.state.phone_logs = cfg.wipe.logs.len();
        // Skyward lives in a recovery partition of each slot where the phone
        // has them, and the install page then offers to keep it there. Such a
        // phone holds a second system where it also has boot and init_boot
        // partitions in both slots, which a switch writes.
        let by_name = Path::new(skyward_block::BY_NAME);
        let both = |base: &str| -> Result<bool> { Ok(by_name.join(format!("{base}_a")).try_exists()? && by_name.join(format!("{base}_b")).try_exists()?) };
        app.state.recovery_partitions = both("recovery")?;
        app.state.dual_boot = app.state.recovery_partitions && both("boot")? && both("init_boot")?;
        // The second system's work; the systems are read at once, for the home
        // page to name the one that starts, once a switch cut off before is
        // finished.
        let systems_worker = match app.state.dual_boot {
            true => Some(systems::Worker::start(cfg.device.os_version_prop.clone())?),
            false => None,
        };
        // fastbootd may write the boot partitions, which the installed system's
        // boot set goes back into first, and finds /metadata as it was; why the
        // boot set could not go back is shown, and fastboot goes on, as the way
        // left to repair the phone.
        if fastboot && app.state.dual_boot {
            let metadata = Path::new("/metadata");
            let mounted = mount::is_mount_point(metadata)?;
            let put_back = skyward_systems::install::ensure_installed();
            if !mounted && mount::is_mount_point(metadata)? {
                mount::umount(metadata)?;
            }
            if let Err(e) = put_back {
                skyward_sys::kmsg(&format!("the installed system's boot set did not go back before fastboot: {e:#}"))?;
                app.report(&format!("{e:#}"), monotonic_ms());
            }
        }
        Ok(Pages {
            cfg,
            programs,
            dump,
            app,
            info,
            unread,
            fonts,
            surface: Some(surface),
            screen,
            inputs,
            started,
            touch_known: false,
            control,
            haptics,
            backlight,
            keeper,
            networks,
            shown_clock: String::new(),
            arriving: Some(Incoming::Arrived),
            readings,
            read_at,
            asked: None,
            blanked: false,
            rested_at: None,
            backlight_again_at: None,
            wake_outcome_at: None,
            session_logs: SessionLogs::new(),
            fastboot,
            port_at,
            transfer,
            sideloading: false,
            misc: bcb::misc(),
            kept: request.work.lasts(),
            leave: if request.shutdown_after { Target::PowerOff } else { Target::System },
            leave_at: None,
            request,
            installer: None,
            pending: None,
            rescue_leaves: None,
            eraser: None,
            measurer: None,
            erase_leaves: false,
            rescue_erasing: false,
            decryptor: None,
            closed: Vec::new(),
            part_worker: None,
            worker: None,
            relabeler: None,
            backuper: None,
            merger: None,
            systems_worker,
            switch_asked: false,
            switched: false,
            servers: Arc::new(Mutex::new(Vec::new())),
            wlan: None,
            named: Vec::new(),
            scanned_at: Instant::now(),
            checker: None,
            downloader: None,
            skyward_checker: None,
            skyward_updater: None,
            shell: None,
            plugged: None,
            seen: None,
            drive_at: Instant::now(),
        })
    }

    /// Start the work the request in misc asks for, take up what an earlier
    /// start left under way, and bring the port and the WLAN to where the
    /// pages start from.
    fn begin(&mut self) -> Result<()> {
        let cfg = self.cfg;
        match &self.request.work {
            Work::WipeData { reformat } => {
                self.eraser = Some(factory_reset(&mut self.app, self.request.keep_memtag_mode, true, reformat.clone())?);
                self.erase_leaves = true;
            }
            Work::WipeCache { reformat } => {
                self.eraser = Some(parts_wipe(&mut self.app, vec![Step::Cache], &cfg.wipe.logs, true, reformat.clone(), false)?);
                self.erase_leaves = true;
            }
            Work::Sideload { .. } => {
                self.app.start_sideload();
                self.installer = Some(Installer::start(detach(self.programs.to_vec()), install_options(&self.app))?);
                self.sideloading = true;
            }
            Work::Rescue => {
                self.app.start_rescue();
                self.installer = Some(Installer::rescue(detach(self.programs.to_vec()), install_options(&self.app))?);
                self.sideloading = true;
            }
            Work::Update(update) => {
                self.app.start_asked(update.security, update.package.clone());
                let retry = update.retry > 0;
                if !retry && panicked() {
                    skyward_sys::kmsg("the phone came here after its kernel stopped, so the update asked for is not installed")?;
                    self.app.install(skyward_install::Event::Finished(skyward_install::Outcome::Refused(skyward_install::Refusal::Panicked)), monotonic_ms());
                    bcb::clear(&self.misc)?;
                    self.kept = false;
                } else {
                    let (package, needs) = asked::locate(&update.package, self.app.state.cache_partition);
                    skyward_sys::kmsg(&format!("the update asked for is {package:?}, which needs {needs:?}"))?;
                    let wanted = Pending { package, needs, retry };
                    match needs {
                        Needs::Data | Needs::User(_) => {
                            self.app.asked_opening();
                            self.decryptor = Some(Decryptor::start(decrypt::Job::Open)?);
                            self.pending = Some(wanted);
                        }
                        Needs::Nothing | Needs::Cache => self.installer = Some(install_asked(self.programs, &self.app, wanted)?),
                    }
                }
            }
            Work::WipeAb { package_size } => {
                self.app.part_work_started(PartKind::Disable, true);
                self.part_worker = Some(partwork::Worker::start(partwork::Task::Disable { package_size: *package_size })?);
            }
            Work::UnshareBlocks => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                self.app.part_work_started(PartKind::Unshare, true);
                self.part_worker = Some(partwork::Worker::start(partwork::Task::Unshare { slot })?);
            }
            // The installed system is asked for by a word, and the second by
            // its id.
            Work::SwitchSystem { to } => match self.systems_worker.as_mut() {
                Some(worker) => {
                    self.app.switch_asked(if to == "installed" { Who::Installed } else { Who::Other });
                    worker.send(systems::Task::SwitchNamed(to.clone()));
                    self.switch_asked = true;
                }
                // A phone that cannot hold a second system has none to switch
                // to, and the request is done with.
                None => {
                    skyward_sys::kmsg(&format!("asked to switch to the system {to:?}, which this phone cannot hold"))?;
                    bcb::clear(&self.misc)?;
                    self.kept = false;
                }
            },
            // The second system's start stopped and brought the recovery up to
            // say why; it still starts next, unless the user switches.
            Work::SystemStopped => {
                let why = self.request.reason.clone().unwrap_or_default();
                skyward_sys::kmsg(&format!("the second system's start stopped: {why}"))?;
                if self.app.state.dual_boot {
                    self.app.system_stopped(why);
                }
            }
            // A reset that keeps files, cut off part way, is gone on with
            // on its page once the user's screen lock has opened their
            // files: it shows as it was set.
            Work::Reset { keeps, systems } => {
                let keep = match keeps {
                    Keeps::Storage => Keep::Storage,
                    Keeps::Backups => Keep::Backups,
                };
                let systems = *systems;
                skyward_sys::kmsg(&format!("a factory reset keeping {keeps:?} was cut off, and its page shows to go on with it"))?;
                let asked = self.app.reset_cut_off(keep, systems);
                self.carry_out(asked, monotonic_ms())?;
            }
            Work::Menu | Work::Exit | Work::Fastboot | Work::PromptWipeData | Work::Unsupported(_) => {}
        }
        // A switch asked for finishes one cut off before itself; fastboot leaves
        // /metadata to fastbootd until the recovery's pages come up.
        if let (Some(worker), false, false) = (self.systems_worker.as_mut(), self.switch_asked, self.fastboot) {
            worker.send(systems::Task::Resume);
        }
        // The port came up without file transfer, which it offers at rest.
        if self.transfer.is_some()
            && !self.fastboot
            && !self.sideloading
            && let Err(e) = skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)
        {
            skyward_sys::kmsg(&format!("the port did not take file transfer: {e:#}"))?;
            self.app.report(&format!("{e:#}"), monotonic_ms());
        }
        if let Some(slot) = self.info.slot {
            let standing = skyward_vab::standing(slot)?;
            if matches!(standing, Standing::Merging(_)) && skyward_vab::snapshots_mapped(slot)? {
                skyward_sys::kmsg("the update's merge goes on")?;
                self.merger = Some(merge::Merger::start(slot, false)?);
            }
            self.app.set_update(standing);
        }
        // Without the bundle of the vendor interface's libraries the
        // supplicant does not start, and the WLAN page says why. The WLAN
        // comes on where its switch was left on at the start before, and
        // the pages start with nothing asked of them: work the system asked
        // for goes on with the WLAN off, and fastboot shows no pages until
        // it is left.
        if let Some(w) = &cfg.wlan {
            self.app.state.wlan = Some(Wlan::default());
            let modules = cfg.modules.sources.iter().map(|s| skyward_modules::source_dir(s)).collect::<Result<Vec<_>>>()?;
            let libraries = secure::libraries().unwrap_or_else(|e| {
                let _ = skyward_sys::kmsg(&format!("the vendor interface's libraries are not open: {e:#}"));
                None
            });
            self.wlan = Some(wlan::Worker::start(w.clone(), modules, libraries, self.servers.clone())?);
            if !self.fastboot && !self.request.work.lasts() {
                self.resume_wlan()?;
            }
        }
        self.scanned_at = Instant::now();
        self.app.state.update_server = cfg.update.is_some();
        self.drive_at = Instant::now();
        Ok(())
    }

    /// One turn of the loop: the page is shown as it stands, the loop waits
    /// for something to happen, and what happened is taken in. What the work
    /// under way told comes first, so a touch acts on the page as it now
    /// stands.
    fn turn(&mut self, sleeper: &Sleeper, uevents: &uevent::Listener) -> Result<()> {
        let now = monotonic_ms();
        if self.leave_at.is_some_and(|at| now >= at) {
            self.leave_at = None;
            self.leave(self.leave)?;
        }
        if !self.touch_known && self.started.elapsed() >= TOUCH_WAIT {
            self.touch_known = true;
            if !self.inputs.has_panel() {
                skyward_sys::kmsg("no touch panel came up; the pages are worked with the keys")?;
                self.app.touchscreen_missing();
            }
        }
        self.tick(now)?;
        self.take_readings(now)?;
        self.wake_outcome_due();
        // In fastboot the page follows fastbootd and the cable each second.
        if self.fastboot && self.port_at.elapsed().as_secs() >= 1 {
            let (running, link) = fastboot_status()?;
            self.app.set_fastboot(running, link);
            self.port_at = Instant::now();
        }
        let (lit, shown) = self.show(now)?;
        self.wait(sleeper, uevents, now, lit, shown)?;
        let now = monotonic_ms();
        for slept in sleeper.slept() {
            match slept {
                // The clock the pages count on stood still meanwhile, and
                // the phone's secure hardware went on counting its wait.
                Slept::Woke => {
                    skyward_sys::kmsg("the phone slept and woke")?;
                    if let Data::Locked { user, .. } = self.app.state.data {
                        self.app.held_off(decrypt::held_off(user)?.unwrap_or(0), now);
                    }
                }
                Slept::Refused(why) => skyward_sys::kmsg(&format!("the phone did not sleep: {why}"))?,
            }
        }
        if uevents.heard()? {
            self.readings.ask();
            self.asked = Some(Instant::now());
        }
        let mut drive_told = None;
        if self.drive_at.elapsed().as_secs() >= 1 {
            drive_told = look_for_drive(&mut self.plugged, &mut self.seen)?;
            self.drive_at = Instant::now();
        }
        self.installer_told(now)?;
        self.eraser_told(now)?;
        self.measurer_told();
        self.files_told(now)?;
        self.relabel_told(now);
        self.parts_told(now)?;
        self.backup_told(now);
        self.merge_told(now)?;
        self.systems_told(now)?;
        self.wlan_told(now)?;
        self.keep_settings(now)?;
        self.updates_told(now)?;
        self.skyward_told(now)?;
        self.decrypt_told(now)?;
        self.shell_told()?;
        self.take_in(drive_told, now)?;
        self.sync_session_logs(false, false);
        self.offer_storage(now)
    }

    /// What time passing asks for: the motor's clicks and ticks, what a key
    /// of the on-screen keyboard held down types again and again, and the
    /// status bar's clock drawn again as its minute turns.
    fn tick(&mut self, now: u64) -> Result<()> {
        let effects = self.app.tick(now);
        self.carry_out(effects, now)?;
        self.read_clock()
    }

    /// Read the system clock for the pages, and have the status bar's
    /// clock drawn again where it shows another minute.
    fn read_clock(&mut self) -> Result<()> {
        let unix = unix_now()?;
        self.app.set_now(unix);
        let time = skyward_ui::fmt::clock(unix, self.app.state.zone());
        if time != self.shown_clock {
            self.shown_clock = time;
            self.app.redraw();
        }
        Ok(())
    }

    /// One click of the motor, as strong as the settings say.
    fn click(&mut self) -> Result<()> {
        if let Some(h) = &mut self.haptics {
            h.click(self.app.state.vibration)?;
        }
        Ok(())
    }

    /// The motor's ticks of the screen going off.
    fn ticks(&mut self) -> Result<()> {
        if let Some(h) = &mut self.haptics {
            h.ticks()?;
        }
        Ok(())
    }

    /// Take in the readings taken since the last turn.
    fn take_readings(&mut self, now: u64) -> Result<()> {
        for reading in self.readings.taken() {
            match reading {
                Reading::Battery(battery, at) => {
                    if self.asked.is_some_and(|asked| at >= asked) {
                        self.asked = None;
                    }
                    untaken(&mut self.unread.battery, "the battery", battery.as_ref().err())?;
                    if let Ok(battery) = battery
                        && battery != self.info.battery
                    {
                        plug(&mut self.app, &self.info.battery, &battery, now)?;
                        self.info.battery = battery;
                        self.app.refresh();
                    }
                }
                Reading::All(all, at) => {
                    if self.asked.is_some_and(|asked| at >= asked) {
                        self.asked = None;
                    }
                    untaken(&mut self.unread.details, "the phone's details", all.as_ref().as_ref().err())?;
                    if all.is_ok() {
                        self.app.came(Missing::Details);
                    }
                    if let Ok(all) = *all
                        && at >= self.read_at
                        && all != self.info
                    {
                        plug(&mut self.app, &self.info.battery, &all.battery, now)?;
                        self.info = all;
                        self.app.refresh();
                    }
                }
            }
        }
        Ok(())
    }

    /// Tell the kernel log how the last wake from off went, once it
    /// is due, and bring the session logs up to date with it. No file
    /// of its own is saved: the session logs stand only where the
    /// phone is restarted by force.
    fn wake_outcome_due(&mut self) {
        if self.wake_outcome_at.is_some_and(|at| Instant::now() >= at) {
            self.wake_outcome_at = None;
            let backlight = self.backlight.as_ref().map_or_else(|| "no backlight opened".to_string(), Backlight::describe);
            let outcome = format!(
                "wake from off: presenting the frame succeeded; the surface is {}; {backlight}",
                if self.surface().is_on() { "on" } else if self.surface().is_off() { "off" } else { "resting" }
            );
            let _ = skyward_sys::kmsg(&outcome);
            self.sync_session_logs(true, true);
        }
    }

    /// Keep this start's logs in internal storage, where it is open:
    /// brought up to date each second, and at once where `force` says,
    /// with the kernel snapshot taken afresh where `kernel_now` says.
    /// Before storage opens they wait where they are written anyway and
    /// are copied over whole when it does. A failure is the kernel
    /// log's to tell; the pages carry on.
    fn sync_session_logs(&mut self, force: bool, kernel_now: bool) {
        if !self.app.state.data.storage_open() {
            return;
        }
        let device = (!self.session_logs.started()).then(|| self.info.report(&skyward_info::reported_props()));
        self.session_logs.keep(self.app.state.zone(), device.as_deref(), force, kernel_now);
    }

    /// Leave recovery for `target` in the ordinary way: the session
    /// logs are taken away before the phone is told to go, so nothing
    /// is saved but where it is restarted by force. Where they cannot
    /// be taken away they carry their clean marker instead, and a
    /// later start clears them; neither keeps the phone here. Where
    /// leaving itself fails, the marker is taken away and the session
    /// goes on, in a fresh folder where the old one went.
    fn leave(&mut self, target: Target) -> Result<()> {
        let _ = skyward_sys::kmsg(&format!("leaving recovery for {target:?}"));
        self.sync_session_logs(true, true);
        if let Err(e) = self.session_logs.discard() {
            let _ = skyward_sys::kmsg(&format!("the session logs were not taken away: {e:#}"));
            if let Err(e) = self.session_logs.mark_clean(self.app.state.zone(), target) {
                let _ = skyward_sys::kmsg(&format!("the session logs were not marked clean: {e:#}"));
            }
        }
        match power(target) {
            Ok(()) => {
                self.session_logs.clean = true;
                Ok(())
            }
            Err(e) => {
                self.session_logs.unmark_clean();
                Err(e)
            }
        }
    }

    /// The display surface, open whenever the pages are running.
    fn surface(&self) -> &KmsSurface {
        self.surface.as_ref().expect("the display surface is open")
    }

    fn surface_mut(&mut self) -> &mut KmsSurface {
        self.surface.as_mut().expect("the display surface is open")
    }

    /// Rebuild the display surface after a wake from off was refused:
    /// the old surface is dropped, closing its DRM file, and a fresh
    /// one opened, whose first commit sets everything and brings the
    /// panel straight on, as the first commit after the process
    /// restarted did on the Turbo 3. Retrying on the old surface is
    /// accepted there but leaves the panel dark in its doze mode, so
    /// it is not tried. The panel is then put to rest and woken with
    /// a dark frame, as `Pages::open` does when the recovery runs
    /// again, so a touch controller that follows the panel wakes with
    /// it. The pages and their state are untouched.
    fn rebuild_surface(&mut self) -> Result<()> {
        let (w, h) = self.surface().size();
        drop(self.surface.take());
        let mut surface = KmsSurface::open("/dev/dri/card0").context("rebuild the display surface")?;
        surface.rest()?;
        surface.present(&Canvas::new(w, h))?;
        surface.settle()?;
        eprintln!("display {}", surface.describe());
        self.surface = Some(surface);
        Ok(())
    }

    /// Put the page on the panel where it changed, and light the panel,
    /// rest it or turn it off as the page asks. Gives whether the panel is
    /// lit, and whether a frame was shown.
    fn show(&mut self, now: u64) -> Result<(bool, bool)> {
        let panel = self.app.panel(now);
        let mut shown = false;
        if panel.is_some() {
            // A display turned off comes on again with a frame drawn for it.
            if self.app.take_dirty() || !self.surface().is_on() {
                let waking = self.surface().is_off();
                let t0 = Instant::now();
                self.app.compose(&mut self.screen, &self.fonts, &self.info, &self.shown_clock, now);
                if let Err(e) = self.surface.as_mut().expect("the display surface is open").present(&self.screen) {
                    if !waking {
                        return Err(e);
                    }
                    // The display would not come on again on the surface
                    // it went off on. Rebuild the surface and present the
                    // frame on the fresh one, as a restarted process
                    // would; only where that fails too is the wake given
                    // up, and the process starts again as it did before.
                    let _ = skyward_sys::kmsg(&format!("wake from off: presenting the frame failed: {e:#}; rebuilding the surface"));
                    let mut rebuilt = self.rebuild_surface();
                    if rebuilt.is_ok() {
                        rebuilt = self.surface.as_mut().expect("the display surface is open").present(&self.screen);
                    }
                    if let Err(rebuild) = rebuilt {
                        let outcome = format!("wake from off: presenting the frame failed: {e:#}; rebuilding the surface failed: {rebuild:#}");
                        let _ = skyward_sys::kmsg(&outcome);
                        self.sync_session_logs(true, true);
                        return Err(rebuild);
                    }
                    let _ = skyward_sys::kmsg("wake from off: the surface was rebuilt and the frame presented");
                }
                if waking {
                    // Enabling the panel can reset its backlight after the
                    // level below is written, and can take a few hundred
                    // milliseconds over it; the level is written again
                    // once that is done, and how the wake went is told
                    // to the kernel log once both are in the logs.
                    if let Some(backlight) = &mut self.backlight {
                        backlight.forget();
                    }
                    self.backlight_again_at = Some(Instant::now() + Duration::from_millis(400));
                    self.wake_outcome_at = Some(Instant::now() + Duration::from_millis(700));
                    // The recovery log of the wake stands in internal
                    // storage at once, where it is open, so a panel that
                    // stays dark through it and is restarted by force
                    // leaves it there; the kernel snapshot follows when
                    // the outcome is told above.
                    self.sync_session_logs(true, false);
                }
                eprintln!("frame {:?} in {} ms", self.app.screen(), t0.elapsed().as_millis());
                if let Some(path) = self.dump {
                    fs::write(path, &self.screen.data).with_context(|| format!("write {}", path.display()))?;
                }
                shown = true;
            }
            self.blanked = false;
        } else if !self.blanked {
            // Black out the panel's frame memory before the backlight goes
            // to 0 and the display off, so an OLED that floors the backlight
            // above zero rather than cutting it shows nothing as it goes off.
            self.screen.data.fill(0);
            self.surface.as_mut().expect("the display surface is open").present(&self.screen)?;
            self.surface_mut().settle()?;
            self.blanked = true;
        }
        // After the frame is on the panel, so a panel coming back on lights
        // with what it should show now, never with what it showed when it
        // went off.
        if panel.is_some() && self.backlight_again_at.is_some_and(|at| Instant::now() >= at) {
            self.backlight_again_at = None;
            if let Some(backlight) = &mut self.backlight {
                backlight.forget();
            }
        }
        if panel.is_some() && self.backlight.as_ref().is_some_and(|backlight| backlight.level.is_none()) {
            self.surface_mut().settle()?;
        }
        if let Some(backlight) = &mut self.backlight {
            backlight.show(panel)?;
        }
        if panel.is_some() {
            // Lit, a panel that came on again switches to its fastest
            // refresh.
            self.surface_mut().speed_up()?;
            self.rested_at = None;
        } else if self.surface().is_on() {
            // With the backlight off, the panel rests, and the touch
            // controller following it stops drawing power.
            self.surface_mut().rest()?;
            self.rested_at = Some(Instant::now());
        } else if self.rested_at.is_some_and(|at| at.elapsed() >= REST) {
            // Rested long enough, the display goes off: the panel and the
            // display processor feeding it stop drawing power. The
            // session logs stand whole in internal storage first, where
            // it is open: the phone may sleep now, and a wake that stays
            // dark may end in a forced restart.
            self.sync_session_logs(true, true);
            self.surface_mut().turn_off()?;
            self.rested_at = None;
        }
        Ok((panel.is_some(), shown))
    }

    /// Wait until something the loop listens to has something, or the page
    /// is due to change; the phone is let sleep meanwhile where nothing
    /// needs it awake. `lit` and `shown` are as [`Pages::show`] gave them.
    fn wait(&mut self, sleeper: &Sleeper, uevents: &uevent::Listener, now: u64, lit: bool, shown: bool) -> Result<()> {
        // A page at rest draws the rows it has yet to while nothing else
        // is to be done, a band at a time, looking for input between bands.
        let ahead = lit && !shown && self.app.draw_ahead(&self.fonts, &self.info);
        // A frame shown has waited for the one before it to reach the
        // panel, which keeps the loop to the panel's pace; otherwise the CPU
        // gets at least a millisecond.
        let floor = if shown { 0 } else { 1 };
        let until_due = self.app.deadline(now).map(|d| d.saturating_sub(now) as i32);
        // A resting panel turns off once its rest is over; a wake's
        // backlight is written again and its outcome told once each is due.
        let rest_left = self.rested_at.map(|at| REST.saturating_sub(at.elapsed()).as_millis() as i32);
        let again_left = [self.backlight_again_at, self.wake_outcome_at]
            .into_iter()
            .flatten()
            .map(|at| at.saturating_duration_since(Instant::now()).as_millis() as i32);
        let timeout = if ahead { 0 } else { until_due.into_iter().chain(rest_left).chain(again_left).min().map_or(1000, |t| t.clamp(floor, 1000)) };
        sleeper.allow(self.may_sleep()?);
        let mut fds = vec![self.inputs.fd(), uevents.fd(), sleeper.fd()];
        if let Some(i) = &self.installer {
            fds.push(i.fd());
        }
        if let Some(c) = &self.control {
            fds.push(c.fd());
        }
        if let Some(e) = &self.eraser {
            fds.push(e.fd());
        }
        if let Some(m) = &self.measurer {
            fds.push(m.fd());
        }
        if let Some(sh) = &self.shell {
            fds.extend(sh.fds());
        }
        if let Some(w) = &self.worker {
            fds.push(w.fd());
        }
        if let Some(r) = &self.relabeler {
            fds.push(r.fd());
        }
        if let Some(b) = &self.backuper {
            fds.push(b.fd());
        }
        if let Some(m) = &self.merger {
            fds.push(m.fd());
        }
        if let Some(d) = &self.decryptor {
            fds.push(d.fd());
        }
        if let Some(p) = &self.part_worker {
            fds.push(p.fd());
        }
        if let Some(w) = &self.wlan {
            fds.push(w.fd());
        }
        if let Some(c) = &self.checker {
            fds.push(c.fd());
        }
        if let Some(d) = &self.downloader {
            fds.push(d.fd());
        }
        if let Some(c) = &self.skyward_checker {
            fds.push(c.fd());
        }
        if let Some(u) = &self.skyward_updater {
            fds.push(u.fd());
        }
        if let Some(s) = &self.systems_worker {
            fds.push(s.fd());
        }
        fds.push(self.readings.fd());
        wait(&fds, timeout)
    }

    /// Whether the phone may sleep. With the display off, it sleeps unless
    /// something needs it awake: work under way, fastboot or sideload, a
    /// restart on its way, a command running in the terminal, a network
    /// being joined, the battery read after a uevent, or a computer on the
    /// USB port, whose adb and file transfer stay up.
    fn may_sleep(&self) -> Result<bool> {
        let systems_busy = self.systems_worker.as_ref().is_some_and(systems::Worker::busy);
        let busy = self.installer.is_some()
            || self.eraser.is_some()
            || self.worker.is_some()
            || self.relabeler.is_some()
            || self.backuper.is_some()
            || self.merger.is_some()
            || self.decryptor.is_some()
            || self.part_worker.is_some()
            || self.checker.is_some()
            || self.downloader.is_some()
            || self.skyward_checker.is_some()
            || self.skyward_updater.is_some()
            || systems_busy;
        let joining = self.app.state.wlan.as_ref().and_then(|w| w.joined.as_ref()).is_some_and(|j| matches!(j.stage, Joining::Joining | Joining::Addressing));
        let running = match &self.shell {
            Some(sh) => !sh.waiting()?,
            None => false,
        };
        Ok(self.surface().is_off()
            && !busy
            && !self.fastboot
            && !self.sideloading
            && self.leave_at.is_none()
            && !joining
            && !running
            && self.asked.is_none()
            && usb_link()? != UsbLink::Connected)
    }

    /// The request in misc is done with: a restart from here on starts the
    /// system rather than coming back to what it asked.
    fn done_with_request(&mut self) -> Result<()> {
        // A reset that keeps files and is not through has its own request
        // in misc, which stays: the phone comes back to it until it is.
        if self.kept && !self.app.state.reset_unfinished {
            bcb::clear(&self.misc)?;
            self.kept = false;
        }
        Ok(())
    }

    /// The mount page shows the partitions as they are when it opens and
    /// after each change; why they cannot be read is the page's to say.
    fn mounts(&self) -> Result<Vec<skyward_ui::app::MountRow>, String> {
        read_mounts(self.programs).map_err(|e| format!("{e:#}"))
    }
}

/// What the work under way told since the last turn, each kind of work
/// taken in by a method of its own.
impl Pages<'_> {
    /// What the installer told: its page follows it, and its end starts
    /// what the package, the request or rescue asked for after it.
    fn installer_told(&mut self, now: u64) -> Result<()> {
        use skyward_install::{Event as Told, Outcome};
        let told = self.installer.as_ref().map(Installer::events).unwrap_or_default();
        for ev in told {
            let finished = matches!(ev, Told::Finished(_));
            let installed = matches!(ev, Told::Finished(Outcome::Installed { .. } | Outcome::Ran { .. }));
            let wipe_after = matches!(ev, Told::Finished(Outcome::Installed { wipe: true, .. }));
            let script_cache = matches!(ev, Told::Finished(Outcome::Ran { wipe_cache: true, .. }));
            // A second system installed is read for the pages to show.
            if matches!(ev, Told::Done(Outcome::SystemInstalled { .. }) | Told::Finished(Outcome::SystemInstalled { .. })) {
                self.systems_worker.as_mut().context("a second system went in on a phone that cannot hold one")?.send(systems::Task::Read);
            }
            eprintln!("install {ev:?}");
            match &ev {
                // Rescue's own erasing tells rescue how it went once it
                // ends; file transfer that will not let internal
                // storage go keeps it from starting.
                Told::Wipe => {
                    ensure!(self.eraser.is_none(), "erasing is under way already");
                    if withhold(&mut self.transfer, &mut self.app, now)? {
                        self.eraser = Some(rescue_wipe(&mut self.app)?);
                        self.rescue_erasing = true;
                    } else {
                        self.installer.as_ref().context("rescue asked for erasing")?.wiped(false);
                    }
                }
                Told::Reboot(target) => self.rescue_leaves = Some(rescue_target(target)),
                _ => {}
            }
            self.app.install(ev, now);
            if finished {
                self.installer = None;
                self.sideloading = false;
                // A sideload or an update the system asked for is done
                // with however it went, and so is rescue, once its page
                // is left or the computer asks the phone to leave. A
                // sideload asked to leaves on its own after it, and an
                // update that went in does, once what the package or the
                // request asked to be erased is.
                if matches!(self.request.work, Work::Sideload { .. } | Work::Update(_) | Work::Rescue) {
                    self.done_with_request()?;
                }
                let (leaves, cache_after) = match &self.request.work {
                    Work::Sideload { auto_reboot } => (*auto_reboot, script_cache),
                    Work::Update(update) => (installed, script_cache || (installed && update.wipe_cache)),
                    _ => (false, script_cache),
                };
                if cache_after && !self.app.state.cache_partition {
                    skyward_sys::kmsg("the install asked for the cache partition to be erased, and the phone has none")?;
                }
                if wipe_after {
                    ensure!(self.eraser.is_none(), "erasing is under way already");
                    self.eraser = Some(factory_reset(&mut self.app, false, false, None)?);
                    self.erase_leaves = leaves;
                } else if cache_after && self.app.state.cache_partition {
                    ensure!(self.eraser.is_none(), "erasing is under way already");
                    self.eraser = Some(parts_wipe(&mut self.app, vec![Step::Cache], &self.cfg.wipe.logs, false, None, false)?);
                    self.erase_leaves = leaves;
                } else if leaves {
                    self.leave_at = Some(now + LEAVE_AFTER_MS);
                }
                // Rescue asked to come back is told so in misc, as
                // Android's own recovery tells it.
                if let Some((target, again)) = self.rescue_leaves.take() {
                    if again {
                        bcb::write(&self.misc, &bcb::Bcb { command: "boot-rescue".into(), args: Vec::new() })?;
                    }
                    self.leave(target)?;
                }
            }
        }
        Ok(())
    }

    /// What the eraser told: its page follows it, or rescue's does, and
    /// its end is the end of what asked for it.
    fn eraser_told(&mut self, now: u64) -> Result<()> {
        let told = self.eraser.as_ref().map(Eraser::events).unwrap_or_default();
        let mut erased = false;
        for ev in told {
            match ev {
                // Rescue's page says only that erasing is under way.
                wipe::Event::At(_) | wipe::Event::Progress(..) if self.rescue_erasing => {}
                wipe::Event::Size(_) if self.rescue_erasing => {}
                wipe::Event::At(step) => self.app.erase_at(part(step)),
                wipe::Event::Size(bytes) => self.app.erase_size(bytes),
                wipe::Event::Progress(done, total) => self.app.erase_progress(done, total),
                // Rescue stays on: its request stays in misc, and the
                // computer hears how erasing went.
                wipe::Event::Ended(outcome) if self.rescue_erasing => {
                    let said = outcome.as_ref().map_or_else(wipe::said, |_| "done".to_string());
                    skyward_sys::kmsg(&format!("erasing for rescue ended: {said}"))?;
                    self.installer.as_ref().context("rescue waits for erasing to end")?.wiped(outcome.is_ok());
                    self.app.rescue_wiped(outcome.map_err(erase_stop), now);
                    if self.app.state.data == Data::Erased {
                        self.closed.clear();
                    }
                    self.rescue_erasing = false;
                    erased = true;
                }
                wipe::Event::Opened(opening) => {
                    if let Some(mounted) = &opening.mounted {
                        log_mounted(mounted)?;
                    }
                    self.closed = opening.closed;
                    show_closed(&mut self.app, &self.closed, now)?;
                    follow_system_zone(&mut self.app, kept_time_zone()?.as_deref(), &self.info)?;
                }
                wipe::Event::Ended(outcome) => {
                    let said = outcome.as_ref().map_or_else(wipe::said, |_| "done".to_string());
                    skyward_sys::kmsg(&format!("erasing ended: {said}"))?;
                    // As with the phone's own recovery, the request is
                    // done with either way, so a restart starts the
                    // system rather than erasing again. A factory
                    // reset done is what an update that asked for one
                    // asked, too. The page hears of the end first: a
                    // reset that keeps files and stopped part way keeps
                    // its own request in misc.
                    let done = outcome.is_ok();
                    self.app.erase_ended(outcome.map_err(erase_stop), now);
                    self.done_with_request()?;
                    if done && self.app.state.erase.reset {
                        bcb::clear(&self.misc)?;
                    }
                    if done && self.erase_leaves {
                        self.leave_at = Some(now + LEAVE_AFTER_MS);
                    }
                    // Users of a data partition erased whole have no
                    // files left to open.
                    if self.app.state.data == Data::Erased {
                        self.closed.clear();
                    }
                    erased = true;
                }
            }
        }
        // Erasing all data makes /metadata afresh.
        if erased {
            self.eraser = None;
            self.metadata_remade()?;
        }
        Ok(())
    }

    /// /metadata may have been erased or made afresh. The settings the
    /// pages show are written there again. The networks kept go with what
    /// was erased, passwords and all: with their file gone the pages keep
    /// none, and with it still there they keep theirs, which it is brought
    /// in step with.
    fn metadata_remade(&mut self) -> Result<()> {
        self.keeper.remade();
        let kept = settings::read_networks()?;
        if kept == Kept::Nothing {
            skyward_sys::kmsg("the file of networks is gone, and the networks kept with it")?;
            self.app.set_saved(SavedNetworks::default());
        }
        self.networks = Keeper::new(&kept);
        Ok(())
    }

    /// What copying, moving or deleting told; once it has ended, the
    /// folder shown is read again for what the work changed.
    fn files_told(&mut self, now: u64) -> Result<()> {
        let told = self.worker.as_ref().map(filework::Worker::events).unwrap_or_default();
        let mut worked = false;
        for ev in told {
            match ev {
                filework::Event::Progress(p) => self.app.file_progress((p.bytes, p.total_bytes), (p.entries, p.total_entries), p.finished),
                filework::Event::Relabeling(_) => unreachable!("work on files gives no labels"),
                filework::Event::Ended(end) => {
                    self.app.file_job_ended(job_end(end), now);
                    worked = true;
                }
            }
        }
        if worked {
            self.worker = None;
            let folder = self.app.state.files.path.clone();
            list(&mut self.app, folder)?;
        }
        Ok(())
    }

    /// What giving the data partition's files their labels told.
    fn relabel_told(&mut self, now: u64) {
        let told = self.relabeler.as_ref().map(filework::Worker::events).unwrap_or_default();
        let mut relabeled = false;
        for ev in told {
            match ev {
                filework::Event::Relabeling(p) => self.app.relabel_progress(p.checked, p.total, p.changed),
                filework::Event::Progress(_) => unreachable!("relabeling moves no bytes"),
                filework::Event::Ended(end) => {
                    self.app.relabel_ended(job_end(end), now);
                    relabeled = true;
                }
            }
        }
        if relabeled {
            self.relabeler = None;
        }
    }

    /// What the work on whole partitions told.
    fn parts_told(&mut self, now: u64) -> Result<()> {
        let told = self.part_worker.as_ref().map(partwork::Worker::events).unwrap_or_default();
        let mut parted = false;
        for ev in told {
            match ev {
                partwork::Event::Listed(names) => self.app.part_listed(names),
                partwork::Event::At(index) => self.app.part_at(index),
                partwork::Event::Ended(index, item, said) => {
                    skyward_sys::kmsg(&format!("partition work: item {index} ended as {item:?}"))?;
                    self.app.part_ended(index, item_end(item), &said);
                }
                partwork::Event::Done(done) => {
                    skyward_sys::kmsg(&format!("partition work ended: {done:?}"))?;
                    let work = self.app.state.part_work.as_ref().context("partition work shows on its page")?;
                    let whole = done.is_ok() && !work.items.iter().any(|(_, s)| matches!(s, ItemState::Ended(ItemEnd::Failed(_))));
                    let data = work.items.iter().any(|(name, _)| name == DATA_PARTITION);
                    let asked = work.asked;
                    // What the system asked for is done with either way,
                    // and the phone leaves on its own once it went
                    // through every partition.
                    if asked {
                        self.done_with_request()?;
                        if whole {
                            self.leave_at = Some(now + LEAVE_AFTER_MS);
                        }
                    }
                    // Work on the data partition leaves it closed.
                    if data {
                        self.closed.clear();
                    }
                    self.app.part_work_ended(done.map_err(part_stop), now);
                    parted = true;
                }
            }
        }
        // Work on whole partitions may have erased or made afresh the one
        // the settings are kept on.
        if parted {
            self.part_worker = None;
            self.metadata_remade()?;
        }
        Ok(())
    }

    /// What backing up or restoring told.
    fn backup_told(&mut self, now: u64) {
        let told = self.backuper.as_ref().map(backup::Worker::events).unwrap_or_default();
        let mut backed = false;
        for ev in told {
            match ev {
                backup::Event::Plan(plan) => self.app.backup_plan(plan),
                backup::Event::At { item, done, of, checking } => self.app.backup_at(BackupAt { item, done, of, checking }),
                backup::Event::Ended(end) => {
                    self.app.backup_ended(backup_end(end), now);
                    backed = true;
                }
            }
        }
        if backed {
            self.backuper = None;
        }
    }

    /// What the merge followed told.
    fn merge_told(&mut self, now: u64) -> Result<()> {
        let Some(m) = &self.merger else { return Ok(()) };
        let slot = self.info.slot.context("only an A/B phone merges an update")?;
        for ev in m.events() {
            match ev {
                merge::Event::Looked(look) => {
                    eprintln!("merge {look:?}");
                    self.app.set_update(match look {
                        Merge::Going(done) => Standing::Merging(done),
                        Merge::Done | Merge::NeedsReboot => Standing::Merged,
                        Merge::Failed(code) => Standing::Failed(code),
                        Merge::Cancelled | Merge::Idle(_) => skyward_vab::standing(slot)?,
                    });
                }
                merge::Event::Failed(why) => {
                    skyward_sys::kmsg(&format!("the update did not merge: {why}"))?;
                    self.app.report(&skyward_ui::fmt::merge_failed(self.app.state.lang, &why), now);
                    self.app.set_update(skyward_vab::standing(slot)?);
                }
            }
        }
        // Merged or not, the phone's readings say where the update
        // stands now.
        if m.ended() {
            self.merger = None;
            self.read_at = Instant::now();
            read_details(self.cfg, &mut self.info, &mut self.unread.details, &mut self.app)?;
            self.app.refresh();
        }
        Ok(())
    }

    /// What the work on the two systems told.
    fn systems_told(&mut self, now: u64) -> Result<()> {
        let Some(worker) = &mut self.systems_worker else { return Ok(()) };
        for ev in worker.events() {
            let lang = self.app.state.lang;
            match ev {
                systems::Event::Resumed(to) => {
                    skyward_sys::kmsg(&format!("a switch cut off before is finished, and the {to:?} system starts next"))?;
                    self.app.report(skyward_ui::fmt::switch_resumed(lang), now);
                }
                systems::Event::NotResumed(why) => {
                    skyward_sys::kmsg(&format!("a switch cut off before is not finished: {why}"))?;
                    self.app.report(&skyward_ui::fmt::switch_unfinished(lang, &why), now);
                }
                systems::Event::Switched(to) => {
                    skyward_sys::kmsg(&format!("the {to:?} system starts next"))?;
                    // A switch the system asked for is done with.
                    if self.switch_asked {
                        self.done_with_request()?;
                    }
                    self.switch_asked = false;
                    self.switched = true;
                    self.leave(Target::System)?;
                }
                systems::Event::Failed(why) => {
                    skyward_sys::kmsg(&format!("work on the systems failed: {why}"))?;
                    if self.switch_asked {
                        self.done_with_request()?;
                    }
                    self.switch_asked = false;
                    self.app.systems_work_failed(&why, now);
                }
                // The page stays as it is while the phone restarts.
                systems::Event::Read(read) => {
                    if !self.switched {
                        self.app.set_systems(read);
                    }
                }
            }
        }
        Ok(())
    }

    /// What the WLAN told; its page scans again now and then while it
    /// shows, as the stock settings do. A system clock set to the time a
    /// server gave shows in the status bar at once.
    fn wlan_told(&mut self, now: u64) -> Result<()> {
        if let Some(said) = self.wlan.as_ref().map(wlan::Worker::told) {
            for network in said.joined {
                skyward_sys::kmsg(&format!("joined {}, which is kept", network.name()))?;
                self.app.wlan_joined(network);
            }
            // With no network chosen, the pages ask for one kept to be
            // joined.
            if let Some(w) = said.wlan {
                let effects = self.app.set_wlan(w, now);
                self.carry_out(effects, now)?;
            }
            if let Some(t) = said.traffic {
                self.app.set_traffic(t);
            }
            if said.clock_set {
                self.read_clock()?;
            }
        }
        // The networks kept that hide their names are asked for by name
        // in each scan.
        if let Some(worker) = &self.wlan {
            let named = self.app.state.saved.hidden();
            if named != self.named {
                worker.send(wlan::Command::Named(named.clone()));
                self.named = named;
            }
        }
        let wlan_on = self.app.state.wlan.as_ref().is_some_and(|w| w.power == WlanPower::On);
        if self.app.screen() == Screen::Wlan && wlan_on && self.scanned_at.elapsed() >= SCAN_EVERY {
            self.scanned_at = Instant::now();
            wlan_worker(&self.wlan)?.send(wlan::Command::Scan);
        }
        Ok(())
    }

    /// Settings changed go into their file a moment after the last change,
    /// while nothing else has /metadata: not in fastboot, whose fastbootd
    /// may, nor while an install, a merge, erasing, a backup or work on
    /// whole partitions is under way. So do the WLAN networks joined, into
    /// theirs.
    fn keep_settings(&mut self, now: u64) -> Result<()> {
        let metadata_busy = self.fastboot
            || self.installer.is_some()
            || self.merger.is_some()
            || self.eraser.is_some()
            || self.backuper.is_some()
            || self.part_worker.is_some()
            || self.systems_worker.as_ref().is_some_and(systems::Worker::busy);
        if metadata_busy {
            return Ok(());
        }
        if let Some(due) = self.keeper.due(self.app.settings(), now) {
            match settings::write(&due) {
                Ok(()) => {
                    skyward_sys::kmsg("the settings are kept")?;
                    self.keeper.written(due);
                }
                Err(e) => {
                    skyward_sys::kmsg(&format!("the settings were not kept: {e:#}"))?;
                    self.keeper.failed();
                }
            }
        }
        if let Some(due) = self.networks.due(self.app.state.saved.clone(), now) {
            match settings::write_networks(&due) {
                Ok(()) => {
                    skyward_sys::kmsg(&format!("{} networks are kept", due.all().len()))?;
                    self.networks.written(due);
                }
                Err(e) => {
                    skyward_sys::kmsg(&format!("the networks were not kept: {e:#}"))?;
                    self.networks.failed();
                }
            }
        }
        Ok(())
    }

    /// What asking the update server, and downloading the system's full
    /// package, told.
    fn updates_told(&mut self, now: u64) -> Result<()> {
        let told = self.checker.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut checked = false;
        for ev in told {
            let updates::Event::Checked(answer) = ev else { unreachable!("asking the server downloads nothing") };
            let have = match &answer {
                Ok(Some(release)) => have(&self.app, release),
                _ => Have::Nothing,
            };
            self.app.update_checked(answer, have);
            checked = true;
        }
        if checked {
            self.checker = None;
        }
        let told = self.downloader.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut fetched = false;
        for ev in told {
            match ev {
                updates::Event::Progress(progress, rate) => self.app.download_progress(progress, rate),
                updates::Event::Waiting(waiting) => self.app.download_waiting(waiting),
                updates::Event::Ended(end) => {
                    let release = self.app.state.newest().context("a download is of the newest system")?.clone();
                    let end = match end {
                        updates::End::Downloaded => DownloadEnd::Downloaded,
                        updates::End::Stopped => DownloadEnd::Stopped,
                        updates::End::Failed(why) => DownloadEnd::Failed(why),
                        updates::End::Updated(_) | updates::End::LowCharge(_) | updates::End::NotWritten(_) | updates::End::WriteFailed(..) => {
                            unreachable!("a system's full package is only downloaded")
                        }
                    };
                    skyward_sys::kmsg(&format!("downloading {} ended: {end:?}", release.name))?;
                    let have = have(&self.app, &release);
                    self.app.download_ended(end, have, now);
                    fetched = true;
                }
                updates::Event::Checked(_) | updates::Event::SkywardChecked(_) | updates::Event::Writing { .. } => {
                    unreachable!("a download asks nothing of its own, and writes nothing")
                }
            }
        }
        if fetched {
            self.downloader = None;
        }
        Ok(())
    }

    /// What asking GitHub for Skyward's newest release, and updating to it,
    /// told.
    fn skyward_told(&mut self, now: u64) -> Result<()> {
        let told = self.skyward_checker.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut asked = false;
        for ev in told {
            let updates::Event::SkywardChecked(answer) = ev else { unreachable!("asking GitHub downloads nothing") };
            skyward_sys::kmsg(&format!("GitHub told of Skyward's newest release: {answer:?}"))?;
            self.app.skyward_checked(answer);
            asked = true;
        }
        if asked {
            self.skyward_checker = None;
        }
        let told = self.skyward_updater.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut updated = false;
        for ev in told {
            match ev {
                updates::Event::Progress(progress, rate) => self.app.skyward_progress(SkywardStage::Download(progress), rate),
                updates::Event::Waiting(waiting) => self.app.skyward_waiting(waiting),
                updates::Event::Writing { done, total } => self.app.skyward_progress(SkywardStage::Write { done, total }, 0),
                updates::Event::Ended(end) => {
                    let end = match end {
                        updates::End::Updated(slots) => SkywardEnd::Updated(slots),
                        updates::End::Stopped => SkywardEnd::Stopped,
                        updates::End::Failed(why) => SkywardEnd::Download(why),
                        updates::End::LowCharge(low) => SkywardEnd::LowCharge { level: low.level, charging: low.charging },
                        updates::End::NotWritten(why) => SkywardEnd::NotWritten(why),
                        updates::End::WriteFailed(slots, why) => SkywardEnd::WriteFailed(slots, why),
                        updates::End::Downloaded => unreachable!("Skyward's build is written once it is downloaded"),
                    };
                    skyward_sys::kmsg(&format!("updating Skyward ended: {end:?}"))?;
                    self.app.skyward_ended(end, now);
                    updated = true;
                }
                updates::Event::Checked(_) | updates::Event::SkywardChecked(_) => unreachable!("an update asks nothing of its own"),
            }
        }
        if updated {
            self.skyward_updater = None;
        }
        Ok(())
    }

    /// How opening the data partition, or a user's own files in it, ended.
    fn decrypt_told(&mut self, now: u64) -> Result<()> {
        let Some(ended) = self.decryptor.as_ref().and_then(Decryptor::ended) else { return Ok(()) };
        self.decryptor = None;
        match ended {
            decrypt::Ended::Opened(Ok(opening)) => {
                if let Some(mounted) = &opening.mounted {
                    log_mounted(mounted)?;
                }
                self.closed = opening.closed;
                show_closed(&mut self.app, &self.closed, now)?;
                follow_system_zone(&mut self.app, kept_time_zone()?.as_deref(), &self.info)?;
            }
            decrypt::Ended::Opened(Err(why)) => {
                skyward_sys::kmsg(&format!("the data partition stays closed: {why}"))?;
                // The update the system asked for cannot be read, and
                // is done with.
                if self.pending.take().is_some() {
                    let failed = skyward_install::Outcome::Failed(skyward_install::Failure::Unreadable(why.clone()));
                    self.app.install(skyward_install::Event::Finished(failed), now);
                    self.done_with_request()?;
                }
                self.app.data_failed(why);
            }
            decrypt::Ended::Unlocked { still: Ok(still), .. } => {
                self.closed = still;
                show_closed(&mut self.app, &self.closed, now)?;
            }
            decrypt::Ended::Unlocked { user, still: Err(decrypt::NotOpened::Refused { how, at }) } => {
                skyward_sys::kmsg(&format!("what was entered did not open the files of user {user}: {how}"))?;
                let why = match how {
                    Refused::Wrong => NotUnlocked::Wrong,
                    Refused::HoldingOff(None) => NotUnlocked::HeldOff(None),
                    // The wait runs from the hardware's answer, and is kept
                    // for a recovery service started again to find.
                    Refused::HoldingOff(Some(wait)) => {
                        let until = at + wait.as_millis() as u64;
                        decrypt::hold_off(user, until)?;
                        NotUnlocked::HeldOff(Some(until.saturating_sub(decrypt::boottime_ms())))
                    }
                };
                self.app.unlock_failed(why, now);
            }
            decrypt::Ended::Unlocked { user, still: Err(decrypt::NotOpened::Failed(why)) } => {
                skyward_sys::kmsg(&format!("what was entered did not open the files of user {user}: {why}"))?;
                self.app.unlock_failed(NotUnlocked::Failed(why), now);
            }
        }
        // Screenshots taken while internal storage was closed go into
        // the gallery's once it opens.
        if self.app.state.place_open(Place::Storage)
            && let Err(e) = keep_held_screenshots()
        {
            let why = format!("{e:#}");
            skyward_sys::kmsg(&format!("the screenshots held did not go into the gallery's: {why}"))?;
            self.app.screenshots_not_kept(&why, now);
        }
        // The update the system asked for starts once what holds it is
        // open; until the user whose own files hold it unlocks them,
        // its page says to.
        if let Some(wanted) = self.pending.take() {
            match wanted.needs {
                Needs::User(user) if self.closed.iter().any(|c| c.user == user) => {
                    self.app.asked_locked(user, now);
                    self.pending = Some(wanted);
                }
                _ => self.installer = Some(install_asked(self.programs, &self.app, wanted)?),
            }
        }
        Ok(())
    }

    /// What the terminal's shell wrote, and its end.
    fn shell_told(&mut self) -> Result<()> {
        let Some(sh) = &mut self.shell else { return Ok(()) };
        let wrote = sh.read()?;
        if !wrote.is_empty() {
            self.app.term_output(&wrote);
        }
        if let Some(status) = sh.ended()? {
            // What it wrote last shows before its end does.
            let last = sh.read()?;
            if !last.is_empty() {
                self.app.term_output(&last);
            }
            self.app.term_ended(pty::how(status));
            self.shell = None;
        }
        Ok(())
    }

    /// Internal storage goes to the computer while it is open, and no
    /// erasing or installing could take it away. File transfer that does
    /// not follow, or whose service ended, stops, and the page says why.
    fn offer_storage(&mut self, now: u64) -> Result<()> {
        let kept = match &mut self.transfer {
            Some(t) if !t.service.running() => Err(anyhow!("the file transfer service ended")),
            Some(t) => {
                let offer = self.app.state.data.storage_open() && self.eraser.is_none() && self.installer.is_none();
                t.offer(offer, self.app.state.lang).and_then(|()| {
                    if &t.zone != self.app.state.zone() {
                        t.zone = self.app.state.zone().clone();
                        t.service.set_zone(t.zone.clone())?;
                    }
                    Ok(())
                })
            }
            None => Ok(()),
        };
        if let Err(e) = kept {
            // An ended service's own error says more than its ending does.
            let why = match self.transfer.take().expect("only file transfer that runs fails").stop(!self.fastboot && !self.sideloading) {
                Err(cause) => cause,
                Ok(()) => e,
            };
            skyward_sys::kmsg(&format!("file transfer stops: {why:#}"))?;
            self.app.file_transfer_failed(false, &skyward_ui::fmt::transfer_stopped(self.app.state.lang, &format!("{why:#}")), now);
        }
        Ok(())
    }
}

/// What comes in to the pages, and what they ask for in answer.
impl Pages<'_> {
    /// Hand the pages what came in since the last turn: the first page
    /// showing, a USB drive plugged in or pulled out, what programs asked on
    /// the recovery socket, each answered as the recovery stands when its
    /// turn comes, and touches and keys. What the pages ask for is done in
    /// the order they ask.
    fn take_in(&mut self, drive_told: Option<Option<UsbDrive>>, now: u64) -> Result<()> {
        let requests = match &self.control {
            Some(c) => c.requests()?,
            None => Vec::new(),
        };
        let incoming = self
            .arriving
            .take()
            .into_iter()
            .chain(drive_told.map(Incoming::Drive))
            .chain(requests.into_iter().map(Incoming::Asked))
            .chain(self.inputs.read()?.into_iter().map(Incoming::Input));
        for came in incoming {
            let effects = match came {
                Incoming::Arrived => self.app.arrive(),
                Incoming::Drive(drive) => self.app.set_usb_drive(drive),
                Incoming::Asked(asked) => {
                    skyward_sys::kmsg(&format!("asked on the recovery socket: {asked:?}"))?;
                    answer(asked, self.fastboot)
                }
                Incoming::Input(Event::Touch(t, at)) => {
                    // A finger lands on the page as it now stands: one that
                    // what came in before it changed is drawn first, so the
                    // finger finds the control under it.
                    if self.app.display_on() && matches!(t, Touch::Down(..)) {
                        self.app.frame(&self.fonts, &self.info);
                    }
                    self.app.touch(t, &self.fonts, at)
                }
                Incoming::Input(Event::Key(k, true)) => self.app.key(k, now),
                Incoming::Input(Event::Key(k, false)) => self.app.key_up(k, now),
            };
            self.carry_out(effects, now)?;
        }
        Ok(())
    }

    /// Do what the pages ask for, in the order they ask; what they ask for
    /// in answer to the work done goes on after it.
    fn carry_out(&mut self, effects: Vec<Effect>, now: u64) -> Result<()> {
        let mut queue = VecDeque::from(effects);
        while let Some(fx) = queue.pop_front() {
            eprintln!("effect {fx:?}");
            queue.extend(self.effect(fx, now)?);
        }
        Ok(())
    }

    /// Turn the WLAN on where its switch was left on at the start before.
    fn resume_wlan(&mut self) -> Result<()> {
        let effects = self.app.resume_wlan();
        self.carry_out(effects, monotonic_ms())
    }

    /// Do what a page asks for, and give what the pages ask for in answer
    /// to it.
    fn effect(&mut self, fx: Effect, now: u64) -> Result<Vec<Effect>> {
        let cfg = self.cfg;
        match fx {
            // Leaving is the user's answer to whatever the request
            // still kept in misc asked.
            Effect::Reboot(target) => {
                self.done_with_request()?;
                self.leave(target)?
            }
            Effect::Dismiss => self.done_with_request()?,
            Effect::FactoryReset { keep, systems } => self.reset(keep, systems, now)?,
            Effect::Wipe(chosen) => self.wipe(chosen, now)?,
            Effect::MeasureWipe => self.measure_wipe()?,
            Effect::Install => self.installer.as_ref().context("no installer holds an update")?.install(),
            Effect::StartShell(folder) => self.start_shell(&folder, now)?,
            // A shell that will not take keys is the page's to report; the
            // recovery carries on.
            Effect::TermInput(bytes) => {
                let sh = self.shell.as_mut().context("keys went to a shell that has ended")?;
                if let Err(e) = sh.write(&bytes) {
                    self.app.report(&format!("{e:#}"), now);
                }
            }
            Effect::ShellTo(folder) => self.shell_to(&folder, now)?,
            Effect::Haptic => self.click()?,
            Effect::Ticks => self.ticks()?,
            // The panel shows the last frame drawn, which is what is
            // saved; one that cannot be is the page's to report.
            Effect::Screenshot { storage } => {
                let t0 = Instant::now();
                let saved = save_screenshot(&self.screen, storage, self.app.state.zone()).map_err(|e| format!("{e:#}"));
                eprintln!("screenshot {saved:?} in {} ms", t0.elapsed().as_millis());
                self.app.screenshot_saved(saved, now);
            }
            Effect::Sideload => {
                if self.may_install(now)? {
                    self.installer = Some(Installer::start(detach(self.programs.to_vec()), install_options(&self.app))?);
                    self.sideloading = true;
                }
            }
            Effect::InstallFile(place, path) => {
                if self.may_install(now)? {
                    self.installer = Some(Installer::open(in_place(place, &path), detach(self.programs.to_vec()), install_options(&self.app))?);
                }
            }
            Effect::InstallPath(path) => {
                if self.may_install(now)? {
                    self.installer = Some(Installer::open(PathBuf::from(path), detach(self.programs.to_vec()), install_options(&self.app))?);
                }
            }
            Effect::Flash { partition, place, pick } => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                self.installer.as_ref().context("no installer holds an image")?.flash(partition, pick.slots(place, slot));
            }
            Effect::Cancel => self.cancel_install(now)?,
            Effect::ReadMounts => self.app.set_mounts(self.mounts()),
            Effect::ReadSlots => self.app.set_boot_slots(read_slots()),
            Effect::SetSlot(slot) => self.app.slot_switched(set_slot(slot), now),
            Effect::ReadSystems => self.systems()?.send(systems::Task::Read),
            // An install still under way may yet write the boot
            // partitions; a switch waits for it.
            Effect::SwitchSystem(to) => {
                if self.installer.is_some() {
                    self.app.systems_work_failed(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
                } else {
                    skyward_sys::kmsg(&format!("switching to the {to:?} system, as the systems page asked"))?;
                    self.systems()?.send(systems::Task::Switch(to));
                }
            }
            Effect::RemoveSystem => {
                if self.installer.is_some() {
                    self.app.systems_work_failed(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
                } else {
                    skyward_sys::kmsg("removing the second system, as the systems page asked")?;
                    self.systems()?.send(systems::Task::Remove);
                }
            }
            Effect::InstallSystem { size } => self.installer.as_ref().context("no installer holds a system")?.install_system(size),
            // The decrypt page shows meanwhile that the work is
            // under way, and takes nothing more until it is done.
            Effect::OpenData => {
                ensure!(self.decryptor.is_none(), "the data partition is being opened already");
                self.decryptor = Some(Decryptor::start(decrypt::Job::Open)?);
            }
            Effect::Unlock { user, code } => {
                ensure!(self.decryptor.is_none(), "the data partition is being opened already");
                let job = decrypt::Job::Unlock { closed: self.closed.clone(), user, credential: code.into_bytes() };
                self.decryptor = Some(Decryptor::start(job)?);
            }
            Effect::ReadDir(folder) => list(&mut self.app, folder)?,
            Effect::ReadPlace(place, folder) => list_place(&mut self.app, place, folder)?,
            Effect::Paste { op, paths, into, clash } => self.paste(op, paths, into, clash, now)?,
            Effect::Delete(paths) => {
                ensure!(self.worker.is_none(), "work on files is under way already");
                self.worker = Some(filework::Worker::start(filework::Task::Delete { paths: paths.iter().map(PathBuf::from).collect() })?);
                self.app.file_job_started(FileTask::Delete { paths });
            }
            Effect::StopJob => self.worker.as_ref().context("there is no work on files to stop")?.stop(),
            Effect::Relabel => self.relabel(now)?,
            Effect::StopRelabel => self.relabeler.as_ref().context("there is no relabeling to stop")?.stop(),
            // Partitions that cannot be read are the page's to say.
            Effect::ReadFilesystems => self.app.set_filesystems(read_filesystems().map_err(|e| format!("{e:#}"))),
            Effect::Filesystem { name, action } => self.filesystem(&name, action, now)?,
            Effect::Backup { parts, place, compress, verify, name, note } => self.back_up(parts, place, compress, verify, (name, note), now)?,
            Effect::Restore { place, name, parts } => self.restore(place, &name, parts, now)?,
            Effect::FindBackups { storage, usb } => find_backups(&mut self.app, storage, usb, now),
            Effect::DeleteBackup { place, name } => {
                let deleted = delete_backup(place, &backups_in(place).join(&name)).map_err(|e| format!("{e:#}"));
                return Ok(self.app.backup_deleted(deleted, now));
            }
            Effect::NameBackup { place, folder, name, note } => {
                let named = name_backup(place, &backups_in(place).join(&folder), name.as_deref(), note.as_deref()).map_err(|e| format!("{e:#}"));
                self.app.backup_named(named, now);
            }
            Effect::StopBackup => self.backuper.as_ref().context("there is no backup or restore to stop")?.stop(),
            Effect::ReadUpdate => {
                let slot = self.info.slot.context("only an A/B phone has an update to merge")?;
                // A merge followed tells where it stands itself.
                if self.merger.is_none() {
                    self.app.set_update(skyward_vab::standing(slot)?);
                }
                // An update in the other slot starts with that slot,
                // which a system's updater may not have set yet.
                self.app.set_boot_slots(read_slots());
            }
            Effect::Merge => {
                ensure!(self.merger.is_none(), "the update is being merged already");
                let slot = self.info.slot.context("only an A/B phone merges an update")?;
                skyward_sys::kmsg("merging the update, as the update page asked")?;
                self.merger = Some(merge::Merger::start(slot, true)?);
            }
            Effect::Wlan(on) => wlan_worker(&self.wlan)?.send(if on { wlan::Command::On } else { wlan::Command::Off }),
            Effect::ScanWlan => {
                self.scanned_at = Instant::now();
                wlan_worker(&self.wlan)?.send(wlan::Command::Scan);
            }
            Effect::JoinWlan { ssid, name, security, password, hidden } => {
                wlan_worker(&self.wlan)?.send(wlan::Command::Join { ssid, name, security, password: password.0, hidden })
            }
            Effect::LeaveWlan => wlan_worker(&self.wlan)?.send(wlan::Command::Leave),
            Effect::CheckUpdate => self.check_update()?,
            Effect::Download(release) => self.download(release, now)?,
            Effect::StopDownload => self.downloader.as_ref().context("there is no download to stop")?.stop(),
            Effect::CheckSkyward => {
                ensure!(self.skyward_checker.is_none(), "GitHub is being asked already");
                let probe = cfg.wlan.as_ref().context("the phone's WLAN is not brought up")?.probe.clone();
                let task = updates::Task::CheckSkyward { probe, codename: cfg.device.codename.clone() };
                self.skyward_checker = Some(updates::Worker::start(task, self.servers.clone())?);
            }
            // The zip goes into the recovery's own folder, which is
            // in memory, before its image goes into the recovery
            // partitions.
            Effect::UpdateSkyward(build) => {
                ensure!(self.skyward_updater.is_none(), "Skyward is being updated already");
                ensure!(self.installer.is_none(), "an installer is running already");
                skyward_sys::kmsg(&format!("updating Skyward to {}", build.name))?;
                let path = Path::new(skyward_sys::RUN).join(&build.name);
                let probe = cfg.wlan.as_ref().context("the phone's WLAN is not brought up")?.probe.clone();
                let task = updates::Task::UpdateSkyward { build, probe, codename: cfg.device.codename.clone(), path };
                self.skyward_updater = Some(updates::Worker::start(task, self.servers.clone())?);
            }
            Effect::StopSkywardUpdate => self.skyward_updater.as_ref().context("Skyward is not being updated")?.stop(),
            // Logs that cannot be saved are the page's to report;
            // the recovery carries on.
            Effect::ExportLogs { logs, storage } => {
                let into = match storage {
                    true => Path::new(skyward_crypto::data::SDCARD).join(STORAGE_LOGS),
                    false => PathBuf::from(TMP_LOGS),
                };
                let device = self.info.report(&skyward_info::reported_props());
                match export_logs(&logs, &device, &into, self.app.state.zone()) {
                    Ok(folder) => self.app.report(&skyward_ui::fmt::exported(self.app.state.lang, &folder.display().to_string()), now),
                    Err(e) => self.app.report(&skyward_ui::fmt::export_failed(self.app.state.lang, &format!("{e:#}")), now),
                }
            }
            // Logs that cannot be looked for are not offered, and the
            // kernel log says why.
            Effect::ReadLogSources => match log_sources() {
                Ok(sources) => self.app.set_log_sources(sources),
                Err(e) => {
                    skyward_sys::kmsg(&format!("the logs the phone has besides its own and the kernel's were not found: {e:#}"))?;
                    self.app.set_log_sources(LogSources::default());
                }
            },
            Effect::SetMode { path, mode } => {
                let outcome = skyward_files::set_mode(Path::new(&path), mode).map_err(|e| format!("{e:#}"));
                self.app.mode_set(mode, outcome, now);
            }
            Effect::OpenText(path) => {
                let read = skyward_files::read_up_to(Path::new(&path), skyward_ui::editor::MAX_BYTES).map_err(|e| format!("{e:#}"));
                self.app.text_opened(&self.fonts, path, read, now);
            }
            // The folder is listed again, for the file's new size
            // and time.
            Effect::SaveText { path, bytes } => match skyward_files::replace(Path::new(&path), &bytes) {
                Ok(()) => {
                    self.app.text_saved(Ok(()), now);
                    let folder = self.app.state.files.path.clone();
                    list(&mut self.app, folder)?;
                }
                Err(e) => self.app.text_saved(Err(format!("{e:#}")), now),
            },
            Effect::Rename { path, name } => match skyward_files::rename(Path::new(&path), &name) {
                Ok(_) => {
                    self.app.renamed(Ok(()), now);
                    let folder = self.app.state.files.path.clone();
                    list(&mut self.app, folder)?;
                }
                Err(e) if e.is::<skyward_files::Taken>() => self.app.renamed(Err(RenameRefused::Taken), now),
                Err(e) => self.app.renamed(Err(RenameRefused::Failed(format!("{e:#}"))), now),
            },
            // The new folder is given what the folder it is made in gives
            // its own, and that folder is listed again before the page is
            // told, which finds the new one in the list.
            Effect::MakeFolder { into, name } => {
                let at = Path::new(&into);
                match ownership(at).and_then(|ownership| skyward_files::make_folder(at, &name, ownership)) {
                    Ok(_) => {
                        list(&mut self.app, into)?;
                        self.app.folder_made(Ok(name), now);
                    }
                    Err(e) => self.app.folder_made(Err(folder_refused(&e)), now),
                }
            }
            // So is a new file, which then opens in the editor.
            Effect::MakeFile { into, name } => {
                let at = Path::new(&into);
                match ownership(at).and_then(|ownership| skyward_files::new_file(at, &name, ownership)) {
                    Ok(_) => {
                        list(&mut self.app, into)?;
                        self.app.file_made(&self.fonts, Ok(name), now);
                    }
                    Err(e) => self.app.file_made(&self.fonts, Err(folder_refused(&e)), now),
                }
            }
            // A partition that will not mount, or is in use, is the
            // page's to report; the recovery carries on.
            Effect::Mount(base) => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                if let Err(e) = skyward_vab::mount_one(slot, &base) {
                    self.app.mount_failed(MountFailure { mounting: true, base, detail: format!("{e:#}") });
                }
                self.app.set_mounts(self.mounts());
            }
            Effect::Unmount(base) => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                if let Err(e) = skyward_vab::unmount_one(slot, &base) {
                    self.app.mount_failed(MountFailure { mounting: false, base, detail: format!("{e:#}") });
                }
                self.app.set_mounts(self.mounts());
            }
            Effect::EnterRecovery => self.enter_recovery()?,
            Effect::FileTransfer(on) => self.file_transfer(on, now)?,
            Effect::Adb(on) => self.adb(on, now)?,
        }
        Ok(Vec::new())
    }

    /// The second system's work, which only a phone that can hold a second
    /// system has.
    fn systems(&mut self) -> Result<&mut systems::Worker> {
        self.systems_worker.as_mut().context("this phone holds no second system")
    }

    /// Whether an install may start: none runs, and file transfer has let
    /// internal storage go, which the page is told otherwise.
    fn may_install(&mut self, now: u64) -> Result<bool> {
        ensure!(self.installer.is_none(), "an installer is running already");
        withhold(&mut self.transfer, &mut self.app, now)
    }

    /// Carry out the factory reset its page set: with nothing kept, the
    /// data partition is erased whole; with files kept, all else in it is
    /// deleted. A reset that answers the system, which could not start and
    /// still waits in misc, leaves on its own once it is done. Opening the
    /// data partition and erasing it are not to cross; the page says to
    /// wait for the one under way.
    fn reset(&mut self, keep: Keep, systems: bool, now: u64) -> Result<()> {
        ensure!(self.eraser.is_none(), "erasing is under way already");
        if self.decryptor.is_some() {
            self.app.report(self.app.state.lang.pick(DATA_OPENING), now);
            return Ok(());
        }
        if !withhold(&mut self.transfer, &mut self.app, now)? {
            return Ok(());
        }
        self.stop_measuring();
        let asked = self.kept && self.request.work == Work::PromptWipeData;
        self.eraser = Some(match keep {
            Keep::Nothing => factory_reset(&mut self.app, asked && self.request.keep_memtag_mode, asked, None)?,
            Keep::Storage | Keep::Backups => keeping_reset(&mut self.app, keep, systems, asked)?,
        });
        self.erase_leaves = asked;
        Ok(())
    }

    /// Measure the data partition for the wipe pages, from the start, and
    /// tell which update holds a factory reset back. A partition that is
    /// not open, or is being erased or opened, is not measured.
    fn measure_wipe(&mut self) -> Result<()> {
        self.stop_measuring();
        self.app.reset_held(wipe::update_hold()?);
        if self.eraser.is_none() && self.decryptor.is_none() && self.app.state.data != Data::Erased {
            self.measurer = Some(Measurer::start(&self.cfg.wipe.logs)?);
        }
        Ok(())
    }

    /// Stop measuring the data partition, so that nothing of this program
    /// holds it.
    fn stop_measuring(&mut self) {
        if let Some(measurer) = self.measurer.take() {
            measurer.stop();
        }
    }

    /// What measuring found since the last turn. The wipe pages are the
    /// only ones that show it, and it stops once neither shows.
    fn measurer_told(&mut self) {
        let Some(measurer) = &self.measurer else { return };
        for found in measurer.events() {
            match found {
                wipe::Found::Size(step, bytes) => self.app.wipe_measured(part(step), bytes),
                wipe::Found::Others(users) => self.app.wipe_others(users),
                wipe::Found::Modules(there) => self.app.wipe_modules(there),
            }
        }
        if measurer.ended() || !matches!(self.app.screen(), Screen::Wipe | Screen::FactoryReset) {
            self.stop_measuring();
        }
    }

    /// Erase what the wipe page chose. Opening the data partition and
    /// erasing it are not to cross; the page says to wait for the one under
    /// way.
    fn wipe(&mut self, chosen: Vec<Wipe>, now: u64) -> Result<()> {
        ensure!(self.eraser.is_none(), "erasing is under way already");
        if self.decryptor.is_some() {
            self.app.report(self.app.state.lang.pick(DATA_OPENING), now);
            return Ok(());
        }
        if !withhold(&mut self.transfer, &mut self.app, now)? {
            return Ok(());
        }
        self.stop_measuring();
        self.erase_leaves = false;
        if chosen.iter().any(|&w| w != Wipe::Cache) && self.app.state.data == Data::Erased {
            self.app.erase_started(false, false, Vec::new());
            self.app.erase_ended(Err(EraseStop::Erased), now);
        } else {
            let steps = chosen.into_iter().map(step).collect();
            let keep_backups = self.app.state.keeps_backups();
            self.eraser = Some(parts_wipe(&mut self.app, steps, &self.cfg.wipe.logs, false, None, keep_backups)?);
        }
        Ok(())
    }

    /// Start the terminal's shell in `folder`. A shell that will not start
    /// is the page's to report; the recovery carries on.
    fn start_shell(&mut self, folder: &str, now: u64) -> Result<()> {
        ensure!(self.shell.is_none(), "a shell runs already");
        let (rows, cols) = self.app.term_size(&self.fonts);
        match pty::Shell::start(rows, cols, &self.cfg.device.codename, Path::new(folder)) {
            Ok(sh) => {
                self.shell = Some(sh);
                self.app.term_started(rows, cols);
            }
            Err(e) => {
                skyward_sys::kmsg(&format!("no shell for the terminal: {e:#}"))?;
                self.app.report(&format!("{e:#}"), now);
            }
        }
        Ok(())
    }

    /// Have the terminal's shell go to `folder`, while it waits for a
    /// command; one that will not is the page's to report.
    fn shell_to(&mut self, folder: &str, now: u64) -> Result<()> {
        let sh = self.shell.as_mut().context("a folder went to a shell that has ended")?;
        let went = match sh.waiting() {
            Ok(true) => sh.change_to(folder),
            Ok(false) => {
                self.app.report(self.app.state.lang.pick(skyward_ui::fmt::TERMINAL_BUSY), now);
                Ok(())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = went {
            self.app.report(&format!("{e:#}"), now);
        }
        Ok(())
    }

    /// Stop waiting for the computer, for where an image goes, or for an
    /// update to be agreed to.
    fn cancel_install(&mut self, now: u64) -> Result<()> {
        match &self.installer {
            Some(i) => i.cancel()?,
            // The update the system asked for, waiting on the
            // lock of the user whose files hold it, is given up
            // as its page is left, and is done with.
            None => {
                ensure!(self.pending.take().is_some(), "no installer to cancel");
                skyward_sys::kmsg("the update asked for is given up, its page left")?;
                self.done_with_request()?;
                let cancelled = skyward_install::Event::Finished(skyward_install::Outcome::Cancelled);
                self.app.install(cancelled, now);
            }
        }
        Ok(())
    }

    /// Copy or move the entries at `paths` into the folder `into`. A name
    /// taken where one of them goes is the user's to decide on before
    /// anything is written.
    fn paste(&mut self, op: FileOp, paths: Vec<String>, into: String, clash: Option<ClashChoice>, now: u64) -> Result<()> {
        ensure!(self.worker.is_none(), "work on files is under way already");
        let from: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let clash = match clash {
            Some(choice) => clash_rule(choice),
            None => match skyward_files::clashes(&from, Path::new(&into)) {
                Ok(taken) if taken.is_empty() => skyward_files::Clash::Refuse,
                Ok(taken) => {
                    let names = taken.iter().map(|t| t.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())).collect();
                    // A folder can go into the folder of its name.
                    let is_folder = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
                    let going = |there: &Path| from.iter().any(|p| p.file_name() == there.file_name() && is_folder(p));
                    let folders = taken.iter().any(|there| is_folder(there) && going(there));
                    self.app.file_clash(op, paths, into, names, folders);
                    return Ok(());
                }
                Err(e) => {
                    self.app.report(&format!("{e:#}"), now);
                    return Ok(());
                }
            },
        };
        let ownership = match ownership(Path::new(&into)) {
            Ok(ownership) => ownership,
            Err(e) => {
                self.app.report(&format!("{e:#}"), now);
                return Ok(());
            }
        };
        let to = PathBuf::from(&into);
        let (task, shown) = match op {
            FileOp::Copy => (filework::Task::Copy { from, into: to, clash, ownership }, FileTask::Copy { paths, into }),
            FileOp::Move => (filework::Task::Move { from, into: to, clash, ownership }, FileTask::Move { paths, into }),
        };
        self.worker = Some(filework::Worker::start(task)?);
        self.app.file_job_started(shown);
        Ok(())
    }

    /// Give the data partition's files the labels the installed system's
    /// rules give them. Rules kept on a partition that is not mounted are
    /// the page's to report, with what to do first.
    fn relabel(&mut self, now: u64) -> Result<()> {
        ensure!(self.relabeler.is_none(), "relabeling is under way already");
        let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
        match relabel::rule_files(slot) {
            Ok(rules) => {
                self.relabeler = Some(filework::Worker::start(filework::Task::Relabel { rules })?);
                self.app.relabel_started();
            }
            Err(e) => match e.downcast_ref::<relabel::Unmounted>() {
                Some(relabel::Unmounted(base)) => self.app.report(&skyward_ui::fmt::mount_first(self.app.state.lang, base), now),
                None => self.app.report(&skyward_ui::fmt::rules_unread(self.app.state.lang, &format!("{e:#}")), now),
            },
        }
        Ok(())
    }

    /// Repair the filesystem of the partition `name`, or make it afresh.
    /// The data partition made afresh as another filesystem is a factory
    /// reset, as the system asks for one; the rest is work on one
    /// partition. Opening the data partition and working on it are not to
    /// cross, and file transfer lets internal storage go first.
    fn filesystem(&mut self, name: &str, action: FsAction, now: u64) -> Result<()> {
        ensure!(self.eraser.is_none() && self.part_worker.is_none(), "work on partitions is under way already");
        if name == DATA_PARTITION && self.decryptor.is_some() {
            self.app.report(self.app.state.lang.pick(DATA_OPENING), now);
            return Ok(());
        }
        if name == DATA_PARTITION && !withhold(&mut self.transfer, &mut self.app, now)? {
            return Ok(());
        }
        let part = fs_part(name)?;
        let (kind, task) = match action {
            FsAction::Remake(filesystem) if name == DATA_PARTITION => {
                self.erase_leaves = false;
                self.eraser = Some(factory_reset(&mut self.app, false, false, Some(filesystem))?);
                return Ok(());
            }
            FsAction::Repair => (PartKind::Repair, partwork::Task::Repair(part)),
            FsAction::Remake(filesystem) => (PartKind::Remake(filesystem.clone()), partwork::Task::Remake(part, filesystem)),
        };
        skyward_sys::kmsg(&format!("{kind:?} the filesystem of {name}, as the filesystem page asked"))?;
        self.app.part_work_started(kind, false);
        self.part_worker = Some(partwork::Worker::start(task)?);
        Ok(())
    }

    /// Back the parts chosen up into `place`, the backup called and noted
    /// as `called` gives its name and note. An install still stopping may
    /// yet write; a backup waits for it.
    fn back_up(&mut self, parts: [bool; 5], place: Place, compress: bool, verify: bool, called: (Option<String>, Option<String>), now: u64) -> Result<()> {
        ensure!(self.backuper.is_none(), "a backup or restore is under way already");
        if self.installer.is_some() {
            self.app.report(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
            return Ok(());
        }
        let into = backups_in(place);
        let there = into.ancestors().find(|p| p.exists()).context("the root is always there")?;
        let ownership = match ownership(there) {
            Ok(ownership) => ownership,
            Err(e) => {
                self.app.report(&format!("{e:#}"), now);
                return Ok(());
            }
        };
        let made = unix_now()?;
        let (name, note) = called;
        let task = backup::BackupTask {
            parts,
            stamp: skyward_ui::fmt::stamp(made, self.app.state.zone()),
            name,
            note,
            into,
            ownership,
            compress,
            verify,
            remount: (place == Place::UsbDrive).then(|| PathBuf::from(USB_DRIVE)),
            made,
            device: self.cfg.device.codename.clone(),
            system: self.info.os_version.clone(),
            android: self.info.android.clone(),
            efs: self.cfg.backup.efs.clone(),
            skipped: self.cfg.backup.data_skipped.clone(),
        };
        self.backuper = Some(backup::Worker::start(backup::Task::Backup(task))?);
        self.app.backup_started(false, place, verify);
        Ok(())
    }

    /// Restore the parts chosen of the backup `name` in `place`. An install
    /// still stopping may yet write; a restore waits for it.
    fn restore(&mut self, place: Place, name: &str, parts: [bool; 5], now: u64) -> Result<()> {
        ensure!(self.backuper.is_none(), "a backup or restore is under way already");
        if self.installer.is_some() {
            self.app.report(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
            return Ok(());
        }
        let task = backup::RestoreTask {
            folder: backups_in(place).join(name),
            parts,
            device: self.cfg.device.codename.clone(),
            android: self.info.android.clone(),
            skipped: self.cfg.backup.data_skipped.clone(),
            detach: detach(self.programs.to_vec()),
        };
        self.backuper = Some(backup::Worker::start(backup::Task::Restore(task))?);
        self.app.backup_started(true, place, true);
        Ok(())
    }

    /// Ask the update server for the newest system. What the installed
    /// system is called is the page's to report when it cannot be read.
    fn check_update(&mut self) -> Result<()> {
        ensure!(self.checker.is_none(), "the update server is being asked already");
        let server = self.cfg.update.as_ref().context("the phone's update server is not known")?.server.clone();
        let probe = self.cfg.wlan.as_ref().context("the phone's WLAN is not brought up")?.probe.clone();
        match installed(self.cfg, &self.info) {
            Ok(installed) => {
                self.checker = Some(updates::Worker::start(updates::Task::Check { server, probe, installed }, self.servers.clone())?)
            }
            Err(e) => self.app.update_checked(Err(Unanswered::Failed(format!("{e:#}"))), Have::Nothing),
        }
        Ok(())
    }

    /// Download `release`'s full package into internal storage.
    fn download(&mut self, release: Release, now: u64) -> Result<()> {
        ensure!(self.downloader.is_none(), "the full package is being downloaded already");
        let server = self.cfg.update.as_ref().context("the phone's update server is not known")?.server.clone();
        let probe = self.cfg.wlan.as_ref().context("the phone's WLAN is not brought up")?.probe.clone();
        let path = downloaded(&release);
        match installed(self.cfg, &self.info) {
            Ok(installed) => {
                let task = updates::Task::Download { server, probe, installed, release, path };
                self.downloader = Some(updates::Worker::start(task, self.servers.clone())?);
            }
            Err(e) => {
                let have = have(&self.app, &release);
                self.app.download_ended(DownloadEnd::Failed(Failure::Other(format!("{e:#}"))), have, now);
            }
        }
        Ok(())
    }

    /// Leave fastboot for the recovery's pages. init stops fastbootd as the
    /// port goes through "none"; then the slot's partitions come up as at
    /// boot.
    fn enter_recovery(&mut self) -> Result<()> {
        skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)?;
        let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
        crate::prepare(self.cfg, slot)?;
        self.read_at = Instant::now();
        read_details(self.cfg, &mut self.info, &mut self.unread.details, &mut self.app)?;
        self.fastboot = false;
        self.app.enter_recovery();
        if let Some(w) = self.systems_worker.as_mut() {
            w.send(systems::Task::Resume);
        }
        self.resume_wlan()
    }

    /// Turn file transfer on or off. A port that something else has takes
    /// file transfer on, or leaves it, when it comes back to rest.
    fn file_transfer(&mut self, on: bool, now: u64) -> Result<()> {
        let rests = !self.fastboot && !self.sideloading;
        match (on, self.transfer.take()) {
            (true, None) => match Transfer::start(self.cfg, &self.info, self.app.state.zone()) {
                Ok(t) => {
                    self.transfer = Some(t);
                    if rests
                        && let Err(e) = skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)
                    {
                        skyward_sys::kmsg(&format!("the port did not take file transfer: {e:#}"))?;
                        self.app.report(&format!("{e:#}"), now);
                    }
                }
                Err(e) => {
                    skyward_sys::kmsg(&format!("file transfer did not start: {e:#}"))?;
                    self.app.file_transfer_failed(false, &skyward_ui::fmt::transfer_failed(self.app.state.lang, &format!("{e:#}")), now);
                }
            },
            (false, Some(t)) => {
                if let Err(e) = t.stop(rests) {
                    skyward_sys::kmsg(&format!("file transfer did not stop cleanly: {e:#}"))?;
                    self.app.report(&skyward_ui::fmt::transfer_left_on(self.app.state.lang, &format!("{e:#}")), now);
                }
            }
            (on, t) => unreachable!("the switch turned file transfer {on} while it was {}", t.is_some()),
        }
        Ok(())
    }

    /// Turn adb on or off. A port at rest goes over at once, through
    /// "none", which ends adbd and every program a computer started through
    /// it; file transfer comes back by itself where it is on. A port that
    /// something else has takes adb on, or leaves it, when it comes back
    /// to rest.
    fn adb(&mut self, on: bool, now: u64) -> Result<()> {
        skyward_sys::usb::set_adb(on);
        skyward_sys::kmsg(if on { "adb is turned on" } else { "adb is turned off" })?;
        if !self.fastboot
            && !self.sideloading
            && let Err(e) = skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)
        {
            skyward_sys::kmsg(&format!("the port did not go over to adb turned {}: {e:#}", if on { "on" } else { "off" }))?;
            self.app.report(&format!("{e:#}"), now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skyward_ui::app::LOGS;

    /// The names of what `folder` holds, in their order.
    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_log_tail_starts_at_a_line() {
        assert_eq!(tail(b"one\ntwo\nthree\n", 100), "one\ntwo\nthree\n");
        assert_eq!(tail(b"one\ntwo\nthree\n", 10), "three\n");
        assert_eq!(tail(b"", 10), "");
    }

    #[test]
    fn a_session_without_a_clean_end_is_marked_renamed_and_kept() {
        let root = std::env::temp_dir().join(format!("skyward-session-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let make = |name: &str, clean: bool| {
            let folder = root.join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(SESSION_MARKER), "session\n").unwrap();
            fs::write(folder.join("recovery.log"), "log\n").unwrap();
            if clean {
                fs::write(folder.join(SESSION_CLEAN), "clean\n").unwrap();
            }
            folder
        };
        // A folder exported by hand carries no session marker and is
        // left alone, however it is named.
        let manual = root.join("20261226-120000");
        fs::create_dir_all(&manual).unwrap();
        fs::write(manual.join("recovery.log"), "log\n").unwrap();
        make("session-20261226-100000", true);
        make("session-20261226-110000", true);
        make("session-20261226-120000", false);

        let kept = preserve_unclean(&root, Ownership::Kept, "20261226-130000").unwrap();
        assert_eq!(kept, [root.join("session-20261226-120000-unclean")]);
        assert!(root.join("session-20261226-120000-unclean").join(SESSION_UNCLEAN).exists());
        assert!(root.join("session-20261226-120000-unclean").join("recovery.log").exists());
        // Marking again changes nothing.
        assert_eq!(preserve_unclean(&root, Ownership::Kept, "20261226-140000").unwrap(), kept);

        // Only the newest clean session is spared where one is kept; the
        // unclean one and the manual export stand.
        prune_clean(&root, 1).unwrap();
        assert_eq!(
            names_in(&root),
            ["20261226-120000", "session-20261226-110000", "session-20261226-120000-unclean"]
        );
        // Keeping none, as a start does, clears every clean session and
        // still leaves the unclean one and the manual export.
        prune_clean(&root, 0).unwrap();
        assert_eq!(names_in(&root), ["20261226-120000", "session-20261226-120000-unclean"]);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn on_the_phone_an_export_holds_the_logs_chosen_and_what_is_known_of_the_phone() {
        let into = Path::new(skyward_sys::RUN).join(format!("logs-test-{}", std::process::id()));
        let sources = log_sources().unwrap();
        assert!(sources.system, "logd runs beside the recovery");
        let device = skyward_info::DeviceInfo::of_config(&DeviceConfig::load("/skyward/device.toml").unwrap(), None).report(&skyward_info::reported_props());
        assert!(device.contains("[init.svc.logd]: [running]"), "the services init runs are told: {device}");
        assert!(!device.contains(&skyward_sys::prop("ro.serialno").unwrap()), "and nothing that tells this phone from another");

        let all = export_logs(&LOGS, &device, &into.join("all"), &TimeZone::UTC).unwrap();
        assert_eq!(fs::read_to_string(all.join("device.txt")).unwrap(), device);
        assert!(!fs::read(all.join("recovery.log")).unwrap().is_empty());
        assert!(!fs::read(all.join("kernel.log")).unwrap().is_empty());
        let logcat = fs::read_to_string(all.join("logcat.log")).unwrap();
        assert!(logcat.starts_with("--------- beginning of "), "as logcat prints what logd keeps: {}", logcat.lines().next().unwrap_or_default());
        match sources.kept {
            0 => assert!(!all.join(KEPT_RECORDS).exists(), "a kernel that kept nothing leaves no folder"),
            kept => assert_eq!(names_in(&all.join(KEPT_RECORDS)).len(), kept),
        }

        let one = export_logs(&[Log::Kernel], &device, &into.join("one"), &TimeZone::UTC).unwrap();
        assert_eq!(names_in(&one), ["device.txt", "kernel.log"], "only what is chosen, with the phone's details");
        fs::remove_dir_all(&into).unwrap();
    }
}
