use anyhow::{anyhow, Context, Result};
use clap::{Parser, Subcommand};
use skyward_config::{ramdisk, DeviceConfig};
#[cfg(target_os = "android")]
use skyward_programs::secure::Started;
use skyward_sys::{bcb, Power};
use skyward_vab::SnapshotState;
use std::path::{Path, PathBuf};

#[cfg(target_os = "android")]
mod backup;
#[cfg(target_os = "android")]
mod decrypt;
#[cfg(target_os = "android")]
mod filework;
#[cfg(target_os = "android")]
mod haptics;
#[cfg(target_os = "android")]
mod input;
#[cfg(target_os = "android")]
mod keys;
// The recovery runs on Android; its tests run on a computer too.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod kupdate;
#[cfg(target_os = "android")]
mod merge;
#[cfg(target_os = "android")]
mod partwork;
#[cfg(target_os = "android")]
mod pty;
#[cfg(target_os = "android")]
mod readings;
#[cfg(any(target_os = "android", test))]
mod redact;
#[cfg(target_os = "android")]
mod relabel;
#[cfg(any(target_os = "android", test))]
mod reset;
#[cfg(target_os = "android")]
mod secure;
#[cfg(target_os = "android")]
mod services;
#[cfg(target_os = "android")]
mod settings;
#[cfg(target_os = "android")]
mod systems;
#[cfg(target_os = "android")]
mod ui;
#[cfg(target_os = "android")]
mod updates;
#[cfg(any(target_os = "android", test))]
mod waveform;
#[cfg(target_os = "android")]
mod wipe;
#[cfg(target_os = "android")]
mod wlan;

#[derive(Parser)]
#[command(name = "skyward", version, about = "Skyward recovery")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print what the About page shows, plus a partition summary.
    Info {
        /// Device configuration, e.g. devices/nezha.toml.
        #[arg(long)]
        config: String,
    },
    /// Print the suffix of the slot the phone runs from and, where the
    /// phone's boot control runs, what it holds of each slot.
    Slot,
    /// List modules in dependency load order from a source directory.
    Modules {
        #[arg(long, default_value = "/vendor/lib/modules")]
        source: String,
    },
    /// Load kernel modules and their dependencies from the configured
    /// sources; with no names, the configuration's own list.
    Load {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
        names: Vec<String>,
    },
    /// Run as the recovery service (what init starts as /system/bin/recovery).
    Recovery,
    /// Leave the running recovery waiting for `adb sideload`, as its menu's
    /// ADB sideload does. Prints `ok`, and ends 0, once sideload waits; ends
    /// 2 with `busy:` or `refused:` and why, and 3 when the recovery gave
    /// no answer (read how the phone stands with `adb get-state`).
    Sideload,
    /// Reboot through init: system, recovery, fastboot, bootloader, edl, or
    /// off.
    Reboot { target: String },
    /// Print the bootloader control block in misc.
    Bcb,
    /// Print a report for someone testing the recovery on their phone:
    /// what the About page shows, the model as the bootloader names it,
    /// what the partition guard holds, and the recovery's and the kernel's
    /// logs, with what names the phone or its owner (serial numbers, IMEIs,
    /// MAC addresses, network names) taken out. Reads only.
    #[cfg(target_os = "android")]
    Report {
        /// Device configuration; the recovery's own where none is given.
        #[arg(long, default_value = "/skyward/device.toml")]
        config: PathBuf,
    },
    /// Print what the partition guard holds: the partitions a device's
    /// configuration protects as found on this phone, or in read-only mode
    /// every one, and the names it finds no partition of. Marks nothing.
    Guard {
        /// Device configuration; the recovery's own where none is given.
        #[arg(long, default_value = "/skyward/device.toml")]
        config: PathBuf,
        /// The guard of read-only mode instead.
        #[arg(long)]
        read_only: bool,
    },
    /// Print the logical partition metadata in super.
    Lp {
        /// The super partition, or an image of its start.
        #[arg(long = "super", default_value = "/dev/block/by-name/super")]
        super_dev: PathBuf,
        /// Metadata slot: 0 for _a, 1 for _b. Defaults to the booted slot.
        #[arg(long)]
        slot: Option<u32>,
    },
    /// Tell what a package or image is, the way the installer reads it.
    Identify { file: PathBuf },
    /// Discard all a block device holds and write zeros over its start, as
    /// a factory reset erases the data partition.
    #[cfg(target_os = "android")]
    Discard { device: PathBuf },
    /// Make a filesystem on a block device, f2fs or ext4, as a factory
    /// reset makes /metadata afresh.
    #[cfg(target_os = "android")]
    Mkfs { device: PathBuf, filesystem: String },
    /// Map the booted slot's partitions from super and mount them read-only.
    Mount,
    /// Unmount what `mount` mounted and remove its device-mapper devices.
    Umount,
    /// Print where an update stands: its state, the slot it came from, each
    /// snapshot as libsnapshot keeps it and as the kernel maps it, and the
    /// kernel's snapshot targets.
    Update,
    /// Merge the update into the slot the phone runs from, starting the
    /// merge where it has not begun, and follow it to its end.
    #[cfg(target_os = "android")]
    Merge,
    /// Keep the configuration's programs that this phone runs, and those
    /// its partitions name for its keys, going until stopped.
    #[cfg(target_os = "android")]
    Services {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
    },
    /// Print what the installed system's partitions say to do to use the
    /// phone's keys, in order, and do none of it. A build of the hardware
    /// the phone's init names as the phone starts is named first where it
    /// has no name yet.
    #[cfg(target_os = "android")]
    Keys,
    /// List the display connectors, their modes, CRTCs and planes.
    #[cfg(target_os = "android")]
    Kms {
        #[arg(long, default_value = "/dev/dri/card0")]
        card: String,
    },
    /// Play the vibration motor's click once, or the ticks of the screen
    /// going off by the power key, saying how strongly and for how long.
    #[cfg(target_os = "android")]
    Haptic {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
        /// Where on the strength slider, from 0 at its left end to 1 at its
        /// right.
        #[arg(long, default_value_t = skyward_ui::app::SLIDER_START)]
        position: f32,
        /// Play the ticks of the screen going off instead of the click.
        #[arg(long)]
        ticks: bool,
    },
    /// Save what the panel shows, as raw RGBA files cap-000.rgba onwards.
    #[cfg(target_os = "android")]
    Capture {
        out: PathBuf,
        #[arg(long, default_value_t = 1)]
        count: u32,
        /// Pause between captures, in milliseconds.
        #[arg(long, default_value_t = 100)]
        interval: u64,
        #[arg(long, default_value = "/dev/dri/card0")]
        card: String,
    },
    /// Set the system clock from the RTC and the offset Android keeps on
    /// persist, as the recovery does when it starts, and print the time in
    /// China, whose zone the clock keeps until the installed system's is
    /// known or another is chosen.
    #[cfg(target_os = "android")]
    Clock,
    /// Say whether a service has registered with the phone's service
    /// directory, such as android.hardware.security.keymint.IKeyMintDevice/default.
    #[cfg(target_os = "android")]
    Service { name: String },
    /// Report the phone's key service and, given a key directory Android
    /// wrote, unwrap the key it holds and say how long it is.
    #[cfg(target_os = "android")]
    Keymint {
        #[arg(long, default_value = "/metadata/vold/metadata_encryption/key")]
        key: PathBuf,
        /// Report instead what the key service keeps under this name, such
        /// as profile_key_name_decrypt_999.
        #[arg(long)]
        alias: Option<String>,
    },
    /// Say what the phone's credential service answers, which takes no
    /// credential and changes nothing.
    #[cfg(target_os = "android")]
    Gatekeeper,
    /// Say what the phone's weaver says of itself, which reads no slot and
    /// changes nothing.
    #[cfg(target_os = "android")]
    Weaver,
    /// Open the data partition with the key the phone keeps for it, check
    /// it and mount it writable as the phone does, and open each user's
    /// files that open; the owner's shared storage then shows at /sdcard.
    #[cfg(target_os = "android")]
    Data {
        /// What a user would type at their screen lock, where one is set.
        /// A wrong one is counted against that user by the phone's secure
        /// world, the same as a wrong try on the screen itself.
        #[arg(long)]
        credential: Option<String>,
        /// Close the data partition instead, as a factory reset does before
        /// it erases it: every other program holding it ends first.
        #[arg(long, conflicts_with = "credential")]
        close: bool,
    },
    /// Drive the panel and touchscreen with the recovery UI.
    #[cfg(target_os = "android")]
    Ui {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: std::path::PathBuf,
        #[arg(long, default_value = "/skyward/MiSansVF.ttf")]
        font: std::path::PathBuf,
        /// The terminal's monospaced typeface.
        #[arg(long, default_value = "/skyward/KirkMono-Regular.ttf")]
        mono: std::path::PathBuf,
        /// Open on the unlock page instead of the home page.
        #[arg(long)]
        unlock: bool,
        /// After each frame, also write it as raw RGBA to this file.
        #[arg(long)]
        dump: Option<std::path::PathBuf>,
    },
}

fn main() -> Result<()> {
    // init starts the recovery service by path with no arguments. Started
    // by that name with arguments, as from a shell on the phone, it reads
    // them as any other command line rather than start a second service.
    let started_as = std::env::args_os().next().unwrap_or_default();
    let name = Path::new(&started_as).file_name().unwrap_or_default();
    if name == "recovery" && std::env::args_os().len() == 1 {
        return recovery();
    }
    // Install scripts run the commands linked to this binary by their names.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(code) = skyward_install::commands::run(name, &args) {
        std::process::exit(code);
    }
    match Cli::parse().cmd {
        Cmd::Info { config } => info(&config),
        Cmd::Slot => slot(),
        Cmd::Modules { source } => modules(&source),
        Cmd::Load { config, names } => {
            let cfg = DeviceConfig::load(&config)?;
            let names = if names.is_empty() { cfg.modules.load.clone() } else { names };
            for path in load_modules(&cfg, &names)? {
                println!("{}", path.display());
            }
            Ok(())
        }
        Cmd::Recovery => {
            // From a shell, with the service running, a second one would
            // fight it for the panel and the port.
            if std::env::var_os("ANDROID_SOCKET_recovery").is_none() && skyward_sys::prop("init.svc.recovery").as_deref() == Some("running") {
                anyhow::bail!("the recovery service runs already; a second one would fight it for the screen and USB");
            }
            recovery()
        }
        Cmd::Sideload => std::process::exit(skyward_install::commands::sideload()),
        Cmd::Reboot { target } => {
            let p = Power::parse(&target).ok_or_else(|| anyhow!("unknown target {target:?}"))?;
            skyward_sys::power(p)
        }
        Cmd::Guard { config, read_only } => {
            use skyward_block::guard::Guard;
            let dir = std::path::Path::new(skyward_block::BY_NAME);
            let guard = if read_only {
                Guard::read_only_mode(dir)
            } else {
                let p = DeviceConfig::load(&config)?.partitions;
                Guard::allowing(dir, &p.protected, &p.writable)
            };
            println!("read-only mode: {}", guard.read_only());
            for (name, path) in guard.partitions() {
                let at = skyward_block::devnum(path).map_or_else(|e| format!("{e:#}"), |(major, minor)| format!("{major}:{minor}"));
                let marked = skyward_block::read_only(path).map_or_else(|e| format!("{e:#}"), |ro| if ro { "marked read-only".into() } else { "writable".into() });
                println!("held {name:<16} {at:<8} {marked}");
            }
            println!("missing: {:?}", guard.missing());
            println!("problems: {:?}", guard.problems());
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Report { config } => {
            print!("{}", redact::redact(&report(&config)));
            Ok(())
        }
        Cmd::Bcb => {
            let b = bcb::read(&bcb::misc())?;
            println!("command = {:?}", b.command);
            println!("args    = {:?}", b.args);
            println!("request = {:?}", b.request());
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Discard { device } => skyward_block::erase::discard(&device),
        #[cfg(target_os = "android")]
        Cmd::Mkfs { device, filesystem } => skyward_block::erase::make(&device, &filesystem, &[], false),
        Cmd::Lp { super_dev, slot } => lp(&super_dev, slot),
        Cmd::Update => update(),
        #[cfg(target_os = "android")]
        Cmd::Merge => {
            let slot = booted_slot()?;
            let start = skyward_vab::standing(slot)? == skyward_vab::Standing::Waiting;
            let end = merge::run(slot, start, &mut |m| println!("{m:?}"))?;
            println!("ended {end:?}");
            Ok(())
        }
        Cmd::Identify { file } => identify(&file),
        Cmd::Mount => {
            let mounts = skyward_vab::mount_partitions(booted_slot()?)?;
            for d in &mounts.damaged {
                println!("damaged: {d}");
            }
            for m in &mounts.partitions {
                println!("{:<14} {:<16} {:<18} {}", m.partition, m.device.display(), m.mount_point.display(), m.filesystem);
            }
            Ok(())
        }
        Cmd::Umount => skyward_vab::unmount_partitions(booted_slot()?),
        #[cfg(target_os = "android")]
        Cmd::Services { config } => {
            let slot = booted_slot()?;
            let props = skyward_info::installed_props(slot)?;
            let cfg = DeviceConfig::load(&config)?;
            let services: Vec<Started> = cfg.services.iter().filter(|s| s.runs_on(&props)).cloned().map(Started::from).collect();
            let libraries = secure::libraries()?;
            services::start(&services, libraries.as_deref())?;
            keys::start(&keys::found(slot, libraries.as_deref())?.steps?, &module_folders(&cfg)?)?;
            loop {
                std::thread::park();
            }
        }
        #[cfg(target_os = "android")]
        Cmd::Keys => {
            for line in keys::describe(&keys::found(booted_slot()?, secure::libraries()?.as_deref())?.steps?) {
                println!("{line}");
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Kms { card } => {
            print!("{}", skyward_ui::surface::kms::report(&card)?);
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Haptic { config, position, ticks } => {
            let haptics = DeviceConfig::load(&config)?.haptics.context("the configuration describes no vibration motor")?;
            haptics::probe(&haptics, position, ticks)
        }
        #[cfg(target_os = "android")]
        Cmd::Capture { out, count, interval, card } => {
            std::fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
            for i in 0..count {
                let t0 = std::time::Instant::now();
                let c = skyward_ui::surface::kms::capture(&card)?;
                let path = out.join(format!("cap-{i:03}.rgba"));
                std::fs::write(&path, &c.data).with_context(|| format!("write {}", path.display()))?;
                println!("{} {}x{} in {} ms", path.display(), c.w, c.h, t0.elapsed().as_millis());
                std::thread::sleep(std::time::Duration::from_millis(interval));
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Clock => {
            let ms = skyward_sys::clock::set_from_rtc()?;
            let china = skyward_ui::app::listed(skyward_ui::app::FIRST_ZONE).context("the first zone is one listed")?;
            println!("{}", skyward_ui::fmt::datetime(skyward_ui::Lang::En, (ms / 1000) as i64, skyward_ui::fmt::rules(china)));
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Service { name } => {
            let binder = skyward_binder::driver::Binder::open()?;
            let described = if skyward_binder::service::declared(&binder, &name)? { "described" } else { "not described" };
            let running = match skyward_binder::service::find(&binder, &name)? {
                Some(_) => "registered",
                None => "not registered",
            };
            println!("{name} is {described} and {running}");
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Keymint { key, alias } => {
            let binder = skyward_binder::driver::Binder::open()?;
            let service = skyward_crypto::keymint::KeyMint::open(&binder)?;
            let hw = service.hardware()?;
            println!("keymint {} version {} at security level {} by {}", hw.name, hw.version, hw.security_level, hw.author);
            if let Some(alias) = alias {
                let held = skyward_crypto::keystore2::key_blob(Path::new(skyward_crypto::keystore2::DATABASE), &alias)?;
                println!("{alias} is a key of {} bytes", held.len());
                for (tag, value) in service.authorizations(&held, &[])? {
                    println!("  tag {tag} = {value} ({value:#x})");
                }
                match service.usable(&held, &[]) {
                    Ok(()) => println!("the key service unwraps it and will use it"),
                    Err(e) => println!("the key service will not use it: {e:#}"),
                }
                return Ok(());
            }
            let stored = skyward_crypto::keystore::StoredKey::load(&key)?;
            for (tag, value) in stored.authorizations(&service)? {
                println!("  tag {tag} = {value}");
            }
            let raw = stored.unwrap(skyward_crypto::keystore::Unwrap::Hardware(&service))?;
            println!("{} holds a key of {} bytes", key.display(), raw.len());
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Gatekeeper => {
            let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
            let gatekeeper = skyward_crypto::gatekeeper::Gatekeeper::open(&binder, &hardware)?;
            println!("the credential service answers for {}", gatekeeper.serves()?);
            match gatekeeper.version() {
                Ok(Some(version)) => println!("it serves version {version} of that interface"),
                Ok(None) => println!("it numbers its version in its own name"),
                Err(e) => println!("it will not say which version it serves: {e:#}"),
            }
            // A credential belonging to no one, which the secure world
            // cannot recognise and counts against nobody. What comes back
            // says whether the service takes a check at all, apart from
            // whether it recognises what it is given.
            match gatekeeper.verify(NOBODY, &[], &[]) {
                Ok(_) => println!("it took a credential belonging to no one"),
                Err(e) => println!("asked about a credential belonging to no one it says: {e:#}"),
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Weaver => {
            let binder = skyward_binder::driver::Binder::open()?;
            let c = skyward_crypto::weaver::Weaver::open(&binder)?.config()?;
            println!("the weaver has {} slots, keeps keys of {} bytes and values of {} bytes", c.slots, c.key_bytes, c.value_bytes);
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Data { close: true, .. } => {
            wipe::release_data()?;
            println!("the data partition is closed");
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Data { credential, close: false } => {
            use skyward_crypto::data;
            let binder = skyward_binder::driver::Binder::open()?;
            // A partition the phone's table has encrypted in no way opens
            // with no key service.
            let service = match data::keyed()? {
                true => Some(skyward_crypto::keymint::KeyMint::open(&binder)?),
                false => None,
            };
            let opening = data::open_without_credential(service.as_ref())?;
            match &opening.mounted {
                Some(mounted) => {
                    if let Some(checked) = &mounted.checked {
                        print!("{}", checked.said);
                        println!("the check of {} ended with {}", mounted.mapped.display(), checked.status);
                    }
                    println!("{} holds {} at {}", mounted.mapped.display(), mounted.filesystem, data::MOUNT);
                }
                None => println!("{} is mounted already", data::MOUNT),
            }
            let mut closed = opening.closed;
            let asked = closed.iter().find(|c| !c.made_up).map(|c| c.user);
            if let (Some(credential), Some(user), Some(service)) = (&credential, asked, &service) {
                closed = data::unlock(service, &closed, user, credential.as_bytes())?;
            }
            for c in &closed {
                match &c.why {
                    Some(why) => println!("user {}'s own files stay closed: {why}", c.user),
                    None => println!("user {}'s own files stay closed", c.user),
                }
            }
            if closed.is_empty() {
                println!("every user's own files can be read");
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Ui { config, font, mono, unlock, dump } => {
            let cfg = DeviceConfig::load(&config)?;
            let start = if unlock { skyward_ui::app::Screen::Decrypt } else { skyward_ui::app::Screen::Home };
            // The programs the recovery service started for the phone's
            // keys are read from the partitions again, as it read them;
            // where they do not show, it started none.
            let mut programs = cfg.services.clone();
            match booted_slot().and_then(|slot| keys::found(slot, secure::libraries()?.as_deref())?.steps) {
                Ok(steps) => programs.extend(keys::programs(&steps)),
                Err(e) => eprintln!("the programs of the phone's keys are not known: {e:#}"),
            }
            let kept = settings::read()?;
            skyward_sys::usb::set_adb(kept.adb());
            ui::run(&cfg, &programs, &font, &mono, kept, bcb::Request::default(), start, dump.as_deref())
        }
    }
}

fn booted_slot() -> Result<skyward_vab::Slot> {
    skyward_vab::current_slot()?.context("not an A/B device")
}

fn lp(super_dev: &Path, slot: Option<u32>) -> Result<()> {
    let slot = match slot {
        Some(n) => n,
        None => booted_slot()?.number(),
    };
    let md = skyward_lp::read(super_dev, slot)?;
    let g = md.geometry;
    println!("slot {slot}: version {}.{}, flags {:#x}", md.major_version, md.minor_version, md.header_flags);
    println!(
        "geometry: {} metadata slots of {} bytes, logical block {} bytes",
        g.metadata_slot_count, g.metadata_max_size, g.logical_block_size
    );
    for d in &md.damaged {
        println!("damaged: {d}");
    }
    for d in &md.block_devices {
        println!(
            "device {}: first sector {}, {} bytes, alignment {} offset {}",
            d.partition_name, d.first_logical_sector, d.size, d.alignment, d.alignment_offset
        );
    }
    for gr in &md.groups {
        println!("group {}: max {} bytes", gr.name, gr.maximum_size);
    }
    for p in &md.partitions {
        println!(
            "partition {} group {} attributes {:#x}, {} bytes",
            p.name, md.groups[p.group].name, p.attributes, p.bytes()
        );
        let mut start = 0;
        for e in &p.extents {
            let end = start + e.sectors() - 1;
            match *e {
                skyward_lp::Extent::Linear { device, sector, .. } => {
                    println!("  {start} .. {end} linear {} {sector}", md.block_devices[device].partition_name)
                }
                skyward_lp::Extent::Zero { .. } => println!("  {start} .. {end} zero"),
            }
            start = end + 1;
        }
    }
    Ok(())
}

/// The folders of the module sources the configuration lists, in the
/// order a module is looked for in them.
fn module_folders(cfg: &DeviceConfig) -> Result<Vec<PathBuf>> {
    cfg.modules.sources.iter().map(|s| skyward_modules::source_dir(s)).collect()
}

/// Load `names` from the module sources the configuration lists.
fn load_modules(cfg: &DeviceConfig, names: &[String]) -> Result<Vec<PathBuf>> {
    skyward_modules::load(&module_folders(cfg)?, names)
}

/// Start the recovery's own logd where it needs libraries of the installed
/// system, make the phone's firmware reachable to its drivers, mount the
/// partitions its own programs and drivers use where it mounts them, load
/// the configured kernel modules, hand the files the phone's init hands
/// over as it boots to their accounts, and start the phone's own programs,
/// read from the partitions just mounted: on the 13 Ultra, the touchscreen
/// driver and the touch processing. Of the programs the configuration
/// names, only those this phone's build of the hardware runs are started.
/// The programs that use the phone's keys come after them, as `found`
/// among the phone's partitions: where what the partitions say could not
/// be made out, the phone's devices are up before that is said.
#[cfg(target_os = "android")]
fn bring_up(cfg: &DeviceConfig, slot: skyward_vab::Slot, found: Result<keys::Found>) -> Result<()> {
    let nodes = skyward_sys::ueventd::apply()?;
    skyward_sys::kmsg(&format!("{nodes} device nodes given the owner their phone describes"))?;
    let props = skyward_info::installed_props(slot)?;
    adopt_installed_version(&props)?;
    // Without logd the phone's own programs still run, and only what they
    // log is lost, so why it did not start goes to the kernel log.
    if let Some(logd) = &cfg.logd
        && let Err(e) = start_logd(logd)
    {
        skyward_sys::kmsg(&format!("logd not started: {e:#}"))?;
    }
    let services: Vec<Started> = cfg.services.iter().filter(|s| s.runs_on(&props)).cloned().map(Started::from).collect();
    // The drivers ask for their firmware by name, and the kernel looks only
    // in folders of its own unless told to pass on what it does not find
    // there to ueventd, which looks in the recovery's firmware folders.
    std::fs::write(FIRMWARE_FALLBACK, "1").with_context(|| format!("write 1 to {FIRMWARE_FALLBACK}"))?;
    if let Some(firmware) = &cfg.firmware {
        mount_firmware(&firmware.partition)?;
    }
    for name in &cfg.partitions.mounted {
        let at = skyward_block::fstab::mount(name)?;
        skyward_sys::kmsg(&format!("{name} is mounted on {}", at.display()))?;
    }
    for path in load_modules(cfg, &cfg.modules.load)? {
        skyward_sys::kmsg(&format!("loaded {}", path.display()))?;
    }
    if !cfg.owners.is_empty() {
        let handed = hand_over(&cfg.owners)?;
        skyward_sys::kmsg(&format!("{handed} of the phone's own files handed to the accounts its init gives them"))?;
    }
    // The programs that use the phone's keys are linked against libraries
    // the recovery's own folder does not hold, so these are in place before
    // any of them starts.
    if let Some(libraries) = &cfg.libraries {
        place_libraries(libraries)?;
    }
    // What the phone describes is known wherever its partitions could be
    // read at all; what they say of its keys may still not be.
    let (described, found) = match found {
        Ok(found) => (found.described, found.steps),
        Err(e) => (Vec::new(), Err(e)),
    };
    // What either service directory has to know of, it has to know before
    // anything registers with it, so both are told of the configuration's
    // programs and of those that use the phone's keys together.
    let key_programs = found.as_deref().map(keys::programs).unwrap_or_default();
    let programs = || services.iter().map(|p| &p.service).chain(&key_programs);
    let hardware: Vec<String> = programs().filter_map(|s| s.ready_hardware_service.clone()).collect();
    if !hardware.is_empty() {
        secure::prepare_hardware_directory(&hardware)?;
        skyward_sys::kmsg("the directory for the phone's hardware services can run")?;
    }
    // A program that registers with the service directory needs the
    // directory to know the phone describes what it registers, and so does
    // the secure element service where the recovery serves it. The WLAN's
    // supplicant registers whenever the WLAN is turned on, and the
    // directory can no longer start again by then: the key service
    // registers with it below, and nothing would register that again.
    let mut registering: Vec<String> = programs().flat_map(|s| s.ready_service.iter().chain(&s.registers).cloned()).collect();
    if found.as_deref().is_ok_and(keys::serves_elements) {
        registering.push(skyward_omapi::SERVICE.to_string());
    }
    registering.extend(cfg.wlan.iter().filter_map(|w| w.service.clone()));
    // A program may register more than the recovery waits for, as the
    // WLAN's supplicant registers its maker's own service beside
    // Android's, and ends where the directory turns one of them away. So
    // the directory is told of all the phone describes, as the phone's
    // own is.
    let mut told = registering.clone();
    told.extend(described.into_iter().filter(|name| !registering.contains(name)));
    if !told.is_empty() {
        secure::publish_descriptions(&told)?;
        skyward_sys::kmsg(&format!("the service directory is told of {} of the phone's own services", told.len()))?;
    }
    let libraries = secure::libraries()?;
    if let Some(dir) = &libraries {
        skyward_sys::kmsg(&format!("the phone's own libraries are at {}", dir.display()))?;
    }
    services::start(&services, libraries.as_deref())?;
    let steps = found.context("make out from the phone's partitions how its keys are used")?;
    for line in keys::describe(&steps) {
        skyward_sys::kmsg(&format!("for the phone's keys: {}", line.replace("\n  ", ", ")))?;
    }
    keys::start(&steps, &module_folders(cfg)?)?;
    agree_on_the_notes_key(&registering)
}

/// How long a file handed over may take to be there once the modules are
/// loaded: a driver makes its files as it takes its device up, and ueventd
/// makes the device's node once the kernel has told it of the device,
/// either of which may come after the load of the module returns.
#[cfg(target_os = "android")]
const FILES_MADE: std::time::Duration = std::time::Duration::from_secs(5);

/// Give each file the phone's own init hands over as it boots to the
/// account it names, with the mode it gives, as its chown and chmod lines
/// do. The files are the ones the modules just loaded make, which the
/// phone's own programs open as those accounts; one not there yet is
/// waited for.
#[cfg(target_os = "android")]
fn hand_over(owners: &[skyward_config::Owners]) -> Result<usize> {
    use skyward_sys::ueventd;
    use std::os::unix::fs::PermissionsExt;
    let known = ueventd::accounts(&ueventd::PASSWD_FILES.iter().chain(&ueventd::GROUP_FILES).copied().collect::<Vec<_>>());
    let id = |name: &str| ueventd::account(&known, name).with_context(|| format!("the phone has no account named {name}"));
    let mut handed = 0;
    for run in owners {
        let (uid, gid) = (id(&run.user)?, id(&run.group)?);
        for path in &run.paths {
            skyward_sys::wait_file(Path::new(path), FILES_MADE).context("wait for a file the modules just loaded make")?;
            std::os::unix::fs::chown(path, Some(uid), Some(gid)).with_context(|| format!("give {path} to {}:{}", run.user, run.group))?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(run.mode))
                .with_context(|| format!("give {path} the mode {:o}", run.mode))?;
            handed += 1;
        }
    }
    Ok(handed)
}

/// The folder the recovery's own programs load their libraries from.
#[cfg(target_os = "android")]
const RECOVERY_LIBRARIES: &str = "/system/lib64";

/// How long logd may take to say it is ready once started.
#[cfg(target_os = "android")]
const LOGD_READY: std::time::Duration = std::time::Duration::from_secs(5);

/// Give the recovery's own logd the libraries of the installed system it
/// loads, and start it at once rather than on init's next try, so that it
/// keeps what the phone's own programs log from their start. Each library
/// is copied beside the recovery's own under a name of its own and then
/// renamed into place, so a logd an earlier run of the recovery service
/// started keeps the copy it has open.
#[cfg(target_os = "android")]
fn start_logd(logd: &skyward_config::Logd) -> Result<()> {
    for library in &logd.libraries {
        services::place(Path::new(library), Path::new(RECOVERY_LIBRARIES))?;
    }
    skyward_sys::set_prop("ctl.start", "logd")?;
    skyward_sys::wait_prop("logd.ready", "true", LOGD_READY)?;
    skyward_sys::kmsg(&format!("logd runs with {} libraries of the installed system", logd.libraries.len()))
}

/// Put the libraries the phone keeps where a recovery's loader does not
/// look beside the recovery's own, and say how many are there: the programs
/// that use the phone's keys are linked against them, and on a phone whose
/// partitions were built against no bundle of libraries that the recovery
/// carries, nothing else puts them within reach.
#[cfg(target_os = "android")]
fn place_libraries(libraries: &skyward_config::Libraries) -> Result<()> {
    for library in &libraries.paths {
        services::place(Path::new(library), Path::new(RECOVERY_LIBRARIES))?;
    }
    skyward_sys::kmsg(&format!("{} of the phone's own libraries put beside the recovery's", libraries.paths.len()))
}

/// Have the parts of the secure world that keep keys agree on the key they
/// sign their notes with, where the phone has any that do. Android's key
/// service has them agree as the phone starts; until they have, the
/// credential service cannot write a note the key service will take, and
/// the keys the phone guards behind a screen lock stay unusable.
#[cfg(target_os = "android")]
fn agree_on_the_notes_key(registered: &[String]) -> Result<()> {
    let interface = format!("{}/", skyward_crypto::sharedsecret::INTERFACE);
    let names: Vec<String> = registered.iter().filter(|n| n.starts_with(&interface)).cloned().collect();
    if names.is_empty() {
        return Ok(());
    }
    let binder = skyward_binder::driver::Binder::open()?;
    let agreed = skyward_crypto::sharedsecret::agree(&binder, &names)?;
    skyward_sys::kmsg(&format!("{agreed} of the secure world agreed on the key it signs its notes with"))
}

/// A slot of the credential service that belongs to no user, which the
/// phone numbers its own from nothing upwards.
#[cfg(target_os = "android")]
const NOBODY: u32 = u32::MAX;

/// The switch that has the kernel pass the firmware requests it cannot
/// answer itself on to ueventd.
#[cfg(target_os = "android")]
const FIRMWARE_FALLBACK: &str = "/proc/sys/kernel/firmware_config/force_sysfs_fallback";

/// Where the firmware partition is shown as well: the recovery's own
/// ueventd looks in the image folder inside it.
#[cfg(target_os = "android")]
const FIRMWARE_SHOWN: &str = "/firmware";

/// Mount the partition holding the firmware images where and as the
/// phone's own table mounts it, which is where the loaders of the secure
/// world's apps look for theirs, and show it where the recovery's ueventd
/// looks for the rest. Both stay when the recovery service starts again.
#[cfg(target_os = "android")]
fn mount_firmware(partition: &str) -> Result<()> {
    let shown = Path::new(FIRMWARE_SHOWN);
    if skyward_block::mount::is_mount_point(shown)? {
        return Ok(());
    }
    let at = skyward_block::fstab::mount(partition)?;
    std::fs::create_dir_all(shown).with_context(|| format!("make {}", shown.display()))?;
    skyward_block::mount::bind(&at, shown)?;
    skyward_sys::kmsg(&format!("{partition} is mounted on {}, shown at {}", at.display(), shown.display()))
}

/// What the phone's own secure services read to tell the secure world which
/// build is running: the system's version and patch level, and the vendor
/// partition's patch level. A recovery image carries its own, older build's
/// values; the secure world then sees keys the installed system made as
/// made under a build it does not know, and refuses them. The recovery's
/// property files leave these out so that they can be set here instead.
#[cfg(target_os = "android")]
const BUILD_VERSION: [&str; 3] = ["ro.build.version.release", "ro.build.version.security_patch", "ro.vendor.build.security_patch"];

/// Set each of [`BUILD_VERSION`] to the installed system's value. An earlier
/// run of the recovery service may have set it already, and init sets such
/// a property only once.
#[cfg(target_os = "android")]
fn adopt_installed_version(props: &std::collections::HashMap<String, String>) -> Result<()> {
    for name in BUILD_VERSION {
        let value = props.get(name).with_context(|| format!("the installed system says no {name}"))?;
        if skyward_sys::prop(name).as_ref() != Some(value) {
            skyward_sys::set_prop(name, value)?;
        }
        skyward_sys::kmsg(&format!("{name} is the installed system's {value}"))?;
    }
    Ok(())
}

/// The recovery service. Its own folder is made and its log kept there from
/// the start. The settings kept are read next, for whether adb is on, and
/// where it is adb comes up before anything else, so a failure later on
/// can be inspected; file transfer joins the port once the screen starts.
/// Then the boot request in misc is read. A request whose work
/// goes on stays in misc until the work is done; any other is cleared at
/// once, so that any reboot from here boots the system. Failures go to the
/// kernel log and still end the process, which init then starts again.
fn recovery() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let run = || -> Result<()> {
        // Open to the programs the recovery runs as other users, the
        // supplicant among them, whatever the umask.
        std::fs::create_dir_all(skyward_sys::RUN).with_context(|| format!("make {}", skyward_sys::RUN))?;
        std::fs::set_permissions(skyward_sys::RUN, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("open {} to the recovery's other users", skyward_sys::RUN))?;
        skyward_sys::keep_log(Path::new(skyward_sys::LOG))?;
        // init starts adbd beside MTP only while sys.usb.config_disable is
        // 0, which some stock recoveries, Samsung's among them, never set:
        // there file transfer took adb off the port with it.
        if skyward_sys::prop("sys.usb.config_disable").is_none() {
            skyward_sys::set_prop("sys.usb.config_disable", "0")?;
        }
        // adb is on unless its switch was turned off: with no settings kept,
        // or none that can be read, a computer can still look into the
        // phone. Turned off, adbd is never started, as init starts it only
        // for a port that offers adb.
        #[cfg(target_os = "android")]
        let kept = settings::read()?;
        #[cfg(target_os = "android")]
        skyward_sys::usb::set_adb(kept.adb());
        let rest = skyward_sys::usb::resting();
        // A recovery that ended with a function of its own in the port took
        // the port with it; going through "none" takes that function off.
        if skyward_sys::prop("sys.usb.state").is_some_and(|s| s != rest) {
            skyward_sys::usb::set("none", std::time::Duration::from_secs(5))?;
        }
        if rest != "none" {
            skyward_sys::set_prop("sys.usb.config", rest)?;
        }
        let misc = bcb::misc();
        // A message this recovery cannot read, or one it does not know, is
        // not acted on: the recovery starts at its menu instead of failing
        // at every start, which left the phone on its logo while init
        // started it anew every five seconds.
        let message = bcb::read(&misc).unwrap_or_else(|e| {
            let _ = skyward_sys::kmsg(&format!("misc not read, starting at the menu: {e:#}"));
            bcb::Bcb::default()
        });
        let request = message.request();
        if !request.work.lasts()
            && let Err(e) = bcb::clear(&misc)
        {
            // Left as it was, the message brings the phone back here at its
            // next start, which the menu still leaves by Reboot > System
            // only if the bootloader follows the reboot reason.
            skyward_sys::kmsg(&format!("misc not cleared: {e:#}"))?;
        }
        let cfg = DeviceConfig::load(Path::new("/").join(ramdisk::CONFIG))?;
        skyward_sys::kmsg(&format!(
            "{} {} recovery up, misc command {:?} args {:?}, asking for {:?}",
            cfg.device.codename,
            skyward_info::VERSION,
            message.command,
            message.args,
            request.work
        ))?;
        if !request.unknown.is_empty() {
            skyward_sys::kmsg(&format!("misc arguments this recovery does not know: {:?}", request.unknown))?;
        }
        if request.work == bcb::Work::Exit {
            return skyward_sys::power(if request.shutdown_after { Power::Off } else { Power::System });
        }
        // An update the system asked for starts counting its starts in misc,
        // as Android's own recovery counts them, so that one a restart cuts
        // off is taken up again as a retry; one that follows the kernel
        // stopping is not started at all.
        #[cfg(target_os = "android")]
        if let bcb::Work::Update(update) = &request.work
            && update.retry == 0
            && !ui::panicked()
        {
            bcb::write(&misc, &message.with_retry(1))?;
        }
        // Partitions the device holds unwritten are marked read-only before
        // anything here mounts one: mounting persist for the clock would
        // otherwise replay its journal, which writes it.
        #[cfg(target_os = "android")]
        ui::hold_partitions();
        // The kernel starts the clock from the RTC, days after 1970 on these
        // phones; the screen and the files written still work without the
        // real time, so a failure goes to the kernel log. The WLAN sets it
        // again from the first network that reaches the internet.
        #[cfg(target_os = "android")]
        match skyward_sys::clock::set_from_rtc() {
            Ok(ms) => skyward_sys::kmsg(&format!("clock set to {} ms from the RTC and persist", ms))?,
            Err(e) => skyward_sys::kmsg(&format!("clock not set: {e:#}"))?,
        }
        // The kernel starts every core at its top frequency, and keeps idle
        // ones from powering down, until the phone's own system boots and
        // changes that; left so, the phone drains its battery with the
        // screen off. The recovery works either way, so a failure goes to
        // the kernel log.
        #[cfg(target_os = "android")]
        match skyward_sys::cpu::run_as_system() {
            Ok(done) => skyward_sys::kmsg(&format!("the CPUs run as the system runs them: {}", done.join(", ")))?,
            Err(e) => skyward_sys::kmsg(&format!("the CPUs run as the kernel started them: {e:#}"))?,
        }
        #[cfg(target_os = "android")]
        {
            use skyward_ui::app::Screen;
            // fastbootd rewrites super, which it cannot do while the slot's
            // partitions are mapped and mounted, so fastboot runs without
            // them and without what runs from them. So does work on whole
            // partitions the system asks for, as in Android's own recovery:
            // erasing them, which may take super with them, and undoing
            // shared blocks, which writes to the slot's own.
            let mut programs = cfg.services.clone();
            // A phone without A/B slots has its partitions in super mapped
            // and mounted read-only from its one metadata slot; nothing runs
            // from them yet. One that will not mount, as a vendor an install
            // stopped writing, is only logged: the pages come up all the
            // same, telling of the unfinished install, and can install again.
            if !cfg.device.ab {
                match skyward_vab::mount_single() {
                    Ok(mounts) => {
                        for d in &mounts.damaged {
                            skyward_sys::kmsg(&format!("super: {d}"))?;
                        }
                        for m in &mounts.partitions {
                            skyward_sys::kmsg(&format!("mounted {} on {} ({})", m.partition, m.mount_point.display(), m.filesystem))?;
                        }
                    }
                    Err(e) => skyward_sys::kmsg(&format!("partitions not mounted: {e:#}"))?,
                }
            } else if !matches!(request.work, bcb::Work::Fastboot | bcb::Work::WipeAb { .. } | bcb::Work::UnshareBlocks) {
                programs.extend(prepare(&cfg, booted_slot()?)?);
            }
            let root = Path::new("/");
            ui::run(&cfg, &programs, &root.join(ramdisk::FONT), &root.join(ramdisk::MONO), kept, request, Screen::Home, None)
        }
        #[cfg(not(target_os = "android"))]
        {
            anyhow::bail!("the recovery service runs only on Android")
        }
    };
    #[cfg(target_os = "android")]
    hold_other_models();
    #[cfg(target_os = "android")]
    leave_read_only_mode_in_time();
    run().inspect_err(|e| {
        let _ = skyward_sys::kmsg(&format!("recovery failed: {e:#}"));
        // A writable recovery that keeps failing does the same as one in
        // read-only mode once it has failed a few times in a row since the
        // phone started: the count is kept where init's restarts of the
        // service leave it, and a restart of the phone starts it again.
        #[cfg(target_os = "android")]
        let failed = count_failure(Path::new(skyward_sys::RUN));
        #[cfg(target_os = "android")]
        if (skyward_block::guard::current().read_only() || failed >= FAILURES_BEFORE_SYSTEM) && !kernel_update_panicked() {
            // A recovery brought up on a phone for the first time, in
            // read-only mode, starts the system rather than fail again and
            // again: init would start it anew every five seconds, and the
            // phone, asked to start the recovery, would stay on its logo.
            // It first offers adb for a while, so what went wrong can be
            // read from a computer while the phone still holds it.
            let usb = skyward_sys::usb::set("adb", std::time::Duration::from_secs(5));
            let _ = skyward_sys::kmsg(&format!(
                "the recovery failed ({failed} times since the phone started); adb is offered ({}) for {} s, then the system starts",
                usb.map_or_else(|e| format!("{e:#}"), |()| "up".into()),
                FAILED_ADB_FOR.as_secs()
            ));
            std::thread::sleep(FAILED_ADB_FOR);
            let _ = skyward_sys::power(Power::System);
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
    })
}

/// Whether the kernel's last start ended in the kernel update's panic net,
/// which restarted into the recovery: the system is then not started on the
/// recovery's own.
#[cfg(target_os = "android")]
fn kernel_update_panicked() -> bool {
    kupdate::last_start_panicked(&std::fs::read("/proc/last_kmsg").unwrap_or_default())
}

/// How many times in a row a writable recovery may fail to start before it
/// gives up as one in read-only mode does.
#[cfg(any(target_os = "android", test))]
const FAILURES_BEFORE_SYSTEM: u32 = 3;

/// Count one more failure to start in `dir`, the recovery's own directory,
/// which lives as long as the phone stays on, and return how many there
/// have been. A count that cannot be kept counts as the first.
#[cfg(any(target_os = "android", test))]
fn count_failure(dir: &Path) -> u32 {
    let file = dir.join("failures");
    let failed = std::fs::read_to_string(&file).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0).saturating_add(1);
    let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, failed.to_string()));
    failed
}

/// How long a recovery in read-only mode that failed offers adb before it
/// starts the system.
#[cfg(target_os = "android")]
const FAILED_ADB_FOR: std::time::Duration = std::time::Duration::from_secs(3 * 60);

/// How long a recovery in read-only mode keeps the phone before it starts
/// the system on its own.
#[cfg(target_os = "android")]
const READ_ONLY_FOR: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// On a phone the configuration's models do not include, such as another
/// model with the same board, start in read-only mode: nothing is written
/// but misc, and the system starts in time as in read-only mode. A phone
/// it does include is named in the kernel log; so is one whose
/// configuration names no models, as every phone was before.
#[cfg(target_os = "android")]
fn hold_other_models() {
    use skyward_block::guard::{self, Guard};
    let cfg = match DeviceConfig::load(Path::new("/").join(ramdisk::CONFIG)) {
        Ok(cfg) => cfg,
        // The guard holds as in read-only mode then already.
        Err(_) => return,
    };
    let models = &cfg.device.models;
    if models.is_empty() {
        return;
    }
    let read = |prop: &str, param: &str| {
        skyward_sys::prop(prop).filter(|v| !v.is_empty()).or_else(|| skyward_block::boot_param(param).ok().flatten())
    };
    let bootloader = read("ro.boot.bootloader", "androidboot.bootloader");
    let em_model = read("ro.boot.em.model", "androidboot.em.model");
    match cfg.device.model_of(bootloader.as_deref(), em_model.as_deref()) {
        Some(model) => {
            let _ = skyward_sys::kmsg(&format!("model {model} (bootloader {})", bootloader.as_deref().unwrap_or("not given")));
        }
        None => {
            let _ = skyward_sys::kmsg(&format!(
                "this recovery is made for {}; this phone says bootloader {bootloader:?}, model {em_model:?}: read-only mode",
                models.join(", ")
            ));
            if !guard::current().read_only() {
                guard::put(Guard::read_only_mode(Path::new(skyward_block::BY_NAME)));
            }
        }
    }
}

/// In read-only mode, start the system after [`READ_ONLY_FOR`], however the
/// recovery stands: one brought up for the first time may show nothing and
/// offer no adb, and a phone asked to start the recovery would otherwise
/// stay in it however it is restarted.
#[cfg(target_os = "android")]
fn leave_read_only_mode_in_time() {
    if !skyward_block::guard::current().read_only() {
        return;
    }
    // Starting the system would start the kernel that just failed again.
    if kernel_update_panicked() {
        let _ = skyward_sys::kmsg("read-only mode: the kernel update's last start panicked, so the recovery stays");
        return;
    }
    let _ = std::thread::Builder::new().name("read-only-timer".into()).spawn(|| {
        std::thread::sleep(READ_ONLY_FOR);
        let _ = skyward_sys::kmsg("read-only mode: time is up, so the system starts");
        let _ = skyward_sys::power(Power::System);
    });
}

/// Map and mount the slot's partitions from super, then bring up what runs
/// from them, and give the programs the partitions name for the phone's
/// keys, which the recovery keeps running from then on. Recovery has to
/// stay usable when super cannot be mounted, as after it is wiped, so the
/// reason goes to the kernel log instead.
#[cfg(target_os = "android")]
fn prepare(cfg: &DeviceConfig, slot: skyward_vab::Slot) -> Result<Vec<skyward_config::Service>> {
    match skyward_vab::mount_partitions(slot) {
        Ok(mounts) => {
            for d in &mounts.damaged {
                skyward_sys::kmsg(&format!("super: {d}"))?;
            }
            for m in &mounts.partitions {
                skyward_sys::kmsg(&format!("mounted {} on {} ({})", m.partition, m.mount_point.display(), m.filesystem))?;
            }
            let found = secure::libraries().and_then(|libraries| keys::found(slot, libraries.as_deref()));
            let steps = found.as_ref().ok().and_then(|found| found.steps.as_deref().ok());
            let programs = steps.map(keys::programs).unwrap_or_default();
            // Without them the screen still shows and the keys still work,
            // so this reason goes to the kernel log as well.
            if let Err(e) = bring_up(cfg, slot, found) {
                skyward_sys::kmsg(&format!("devices not brought up: {e:#}"))?;
            }
            Ok(programs)
        }
        Err(e) => {
            skyward_sys::kmsg(&format!("partitions not mounted: {e:#}"))?;
            Ok(Vec::new())
        }
    }
}

/// A tester's report, before what names the phone or its owner is taken
/// out: each part that cannot be read says why in its place, so one
/// failure leaves the rest.
#[cfg(target_os = "android")]
fn report(config: &Path) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let section = |out: &mut String, title: &str, body: Result<String>| {
        let _ = writeln!(out, "===== {title}");
        match body {
            Ok(text) => out.push_str(&text),
            Err(e) => {
                let _ = writeln!(out, "(could not be read: {e:#})");
            }
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
    };
    let props = ["ro.boot.bootloader", "ro.boot.em.model", "ro.product.vendor.model", "ro.boot.hardware", "ro.boot.verifiedbootstate", "ro.boot.flash.locked", "ro.build.version.incremental"];
    let mut said = String::new();
    for name in props {
        let _ = writeln!(said, "{name} = {}", skyward_sys::prop(name).unwrap_or_default());
    }
    section(&mut out, "properties", Ok(said));
    // Of the bootloader's command line only what tells the board and how
    // it booted: the line carries serial numbers as well.
    const BOOT_KEYS: [&str; 6] = ["androidboot.dtbo_idx", "androidboot.revision", "androidboot.hardware", "androidboot.bootloader", "androidboot.em.model", "androidboot.verifiedbootstate"];
    section(&mut out, "boot command line", std::fs::read_to_string("/proc/cmdline").context("read /proc/cmdline").map(|line| {
        line.split_whitespace().filter(|w| BOOT_KEYS.iter().any(|k| w.split('=').next() == Some(*k))).map(|w| format!("{w}
")).collect()
    }));
    section(&mut out, "filesystems", std::fs::read_to_string("/proc/filesystems").context("read /proc/filesystems"));
    section(&mut out, "partitions by name", skyward_block::list_by_name(skyward_block::BY_NAME).map(|parts| {
        let mut names: Vec<String> = parts.into_iter().map(|p| format!("{} -> {}", p.name, p.path.display())).collect();
        names.sort();
        names.join("
")
    }));
    section(&mut out, "about", config.to_str().context("the configuration's path is not UTF-8").and_then(info_text));
    section(&mut out, "guard", guard_text(config));
    section(&mut out, "recovery.log", std::fs::read(skyward_sys::LOG).map(|b| String::from_utf8_lossy(&b).into_owned()).with_context(|| format!("read {}", skyward_sys::LOG)));
    for path in [skyward_install::ENGINE_LOG, skyward_install::SCRIPT_LOG] {
        if Path::new(path).exists() {
            section(&mut out, path, std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).with_context(|| format!("read {path}")));
        }
    }
    section(&mut out, "kernel log", skyward_sys::kernel_log());
    out
}

/// What the partition guard of a device's configuration holds on this
/// phone, as `skyward guard` prints it.
#[cfg(target_os = "android")]
fn guard_text(config: &Path) -> Result<String> {
    use skyward_block::guard::Guard;
    use std::fmt::Write;
    let p = DeviceConfig::load(config)?.partitions;
    // An image packed read-only holds as read-only mode does, whatever the
    // configuration lists, as the recovery service's own guard does.
    let by_name = Path::new(skyward_block::BY_NAME);
    let guard = if Path::new("/").join(skyward_config::ramdisk::READ_ONLY).exists() {
        Guard::read_only_mode(by_name)
    } else {
        Guard::allowing(by_name, &p.protected, &p.writable)
    };
    let mut out = String::new();
    writeln!(out, "read-only mode: {}", guard.read_only())?;
    for (name, path) in guard.partitions() {
        let marked = skyward_block::read_only(path).map_or_else(|e| format!("{e:#}"), |ro| if ro { "marked read-only".into() } else { "writable".into() });
        writeln!(out, "held {name:<16} {marked}")?;
    }
    writeln!(out, "missing: {:?}", guard.missing())?;
    writeln!(out, "problems: {:?}", guard.problems())?;
    Ok(out)
}

fn info(config: &str) -> Result<()> {
    print!("{}", info_text(config)?);
    Ok(())
}

/// What `skyward info` prints.
fn info_text(config: &str) -> Result<String> {
    use std::fmt::Write;
    let mut out = String::new();
    let cfg = DeviceConfig::load(config)?;
    let i = skyward_info::collect(&cfg)?;
    let or_none = |v: Option<String>| v.unwrap_or_else(|| "(not read)".to_string());
    writeln!(out, "model         = {} ({})", i.model, i.codename)?;
    writeln!(out, "soc           = {:?}", i.soc)?;
    writeln!(out, "cpu           = {}", or_none(i.cpu.map(|c| format!("{} cores, max {:?} kHz", c.cores, c.max_khz))))?;
    writeln!(out, "ram           = {}", or_none(i.ram_kib.map(|k| format!("{k} KiB"))))?;
    writeln!(out, "panel         = {:?}", i.panel)?;
    writeln!(out, "screen        = {:?} in", i.screen)?;
    writeln!(out, "os_version    = {:?}", i.os_version)?;
    writeln!(out, "android       = {:?}", i.android)?;
    writeln!(out, "patch         = {:?}", i.security_patch)?;
    writeln!(out, "kernel        = {}", or_none(i.kernel.clone()))?;
    writeln!(out, "storage       = {}", or_none(i.storage.as_ref().map(|s| format!("{} bytes, free {:?}", s.total, s.free))))?;
    writeln!(out, "battery       = {:?}", i.battery)?;
    writeln!(out, "boot          = {:?}", i.boot)?;
    writeln!(out, "recovery      = {}", skyward_info::VERSION)?;
    match i.slot {
        Some(s) => writeln!(out, "current_slot  = {}", s.suffix())?,
        None => writeln!(out, "current_slot  = (not A/B)")?,
    }
    let snap = i.snapshot;
    writeln!(out, "snapshot      = {snap:?}")?;
    match snap {
        SnapshotState::None => {}
        SnapshotState::Unknown => writeln!(out, "  -> /metadata is not mounted; dynamic-partition writes stay refused")?,
        _ => writeln!(out, "  -> dynamic-partition writes are refused while a snapshot is outstanding")?,
    }
    let parts = skyward_block::list_by_name(skyward_block::BY_NAME)?;
    writeln!(out, "partitions    = {} under {}", parts.len(), skyward_block::BY_NAME)?;
    Ok(out)
}

fn identify(path: &Path) -> Result<()> {
    use skyward_install::package::{self, Package};
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    match package::identify(std::io::BufReader::new(file))? {
        Package::Update(u) => {
            println!("an A/B update to {}", u.version().unwrap_or("an unnamed version"));
            println!("payload.bin at byte {}, {} bytes", u.payload_offset, u.payload_size);
            for key in ["ota-type", "pre-device", "post-build", "post-timestamp", "post-security-patch-level", "pre-build"] {
                if let Some(v) = u.metadata.get(key) {
                    println!("{key:<26} {v}");
                }
            }
            if u.wipes() {
                println!("all user data is erased once it is in, after the user agrees");
            }
        }
        Package::Image(image) => {
            let how = if image.layout.sparse { ", in the sparse format" } else { "" };
            println!("an image of {:?}, {} bytes in its partition{how}", image.kind, image.layout.size);
            #[cfg(target_os = "android")]
            {
                use skyward_install::image::{named, targets};
                let name = path.file_name().and_then(|name| name.to_str()).map(named);
                let logical = skyward_vab::slot_names(booted_slot()?)?;
                for target in targets(image.kind, name, Path::new(skyward_block::BY_NAME), &logical)? {
                    println!("for {}, {:?}", target.name, target.place);
                }
            }
        }
        Package::Script => println!("a zip that installs itself with a script"),
        Package::System(c) => {
            println!("the system {} {} ({}), to install beside the installed one", c.manifest.name, c.manifest.version, c.manifest.id);
            println!("a boot image of {} bytes, a root image of {} bytes ({}), starting {}", c.boot, c.root, c.manifest.filesystem, c.manifest.init);
            println!("its root takes at least {} bytes", c.least());
            if c.init_boot {
                println!("it brings its own init_boot image");
            }
        }
        Package::Unknown => println!("nothing this recovery installs"),
    }
    Ok(())
}

fn slot() -> Result<()> {
    match skyward_vab::current_slot()? {
        Some(s) => println!("{}", s.suffix()),
        None => println!("(not A/B)"),
    }
    #[cfg(target_os = "android")]
    {
        use skyward_vab::boot::BootControl;
        let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
        let opened = BootControl::open(&binder, &hardware);
        match opened {
            Ok(control) => {
                let slots = control.slots()?;
                println!("next {}", slots.active.suffix());
                for slot in [skyward_vab::Slot::A, skyward_vab::Slot::B] {
                    let k = slot.number() as usize;
                    println!("{} bootable {} successful {}", slot.suffix(), slots.bootable[k], slots.successful[k]);
                }
                println!("update {:?}", control.merge_status()?);
            }
            Err(e) => println!("{e:#}"),
        }
    }
    Ok(())
}

fn update() -> Result<()> {
    let slot = booted_slot()?;
    println!("standing {:?}", skyward_vab::standing(slot)?);
    for kind in ["snapshot", "snapshot-merge", "user"] {
        println!("target {kind} {:?}", skyward_block::dm::target_version(kind)?);
    }
    let Some(snaps) = skyward_vab::snapshots::Snapshots::lock(false)? else {
        println!("no update was ever applied");
        return Ok(());
    };
    let u = snaps.update()?;
    println!("state {:?} phase {:?} failure {:?}", snaps.state()?, u.merge_phase, u.merge_failure_code);
    println!("snapuserd {} userspace {} allocated {} total {} metadata {}", u.using_snapuserd, u.userspace_snapshots, u.sectors_allocated, u.total_sectors, u.metadata_sectors);
    println!("from {:?}, {:?} for {}, built {:?}", snaps.source()?, snaps.side(slot)?, slot.suffix(), u.source_build_fingerprint);
    println!("needed {}", snaps.needed(slot)?);
    for name in snaps.list()? {
        let s = snaps.status(&name)?;
        println!(
            "{name}: {:?} device {} snapshot {} cow {} + {} allocated {} metadata {} snapuserd {} old {}",
            s.part_state()?,
            s.device_size,
            s.snapshot_size,
            s.cow_partition_size,
            s.cow_file_size,
            s.sectors_allocated,
            s.metadata_sectors,
            s.using_snapuserd,
            s.old_partition_size
        );
        for dev in [name.clone(), format!("{name}-base"), format!("{name}-cow"), format!("{name}-cow-img")] {
            if skyward_block::dm::status(&dev)?.is_some() {
                for line in skyward_block::dm::table_status(&dev)? {
                    println!("  {dev}: {} {}+{} {}", line.kind, line.start, line.sectors, line.text);
                }
            }
        }
    }
    Ok(())
}

fn modules(source: &str) -> Result<()> {
    let graph = skyward_modules::parse_dep(source)?;
    let order = graph.load_order(&[]);
    println!("{} modules in dependency order", order.len());
    for m in &order {
        println!("  {m}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_count_up_from_one_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        assert_eq!(count_failure(&run), 1, "a first failure, the directory made for it");
        assert_eq!(count_failure(&run), 2);
        assert_eq!(count_failure(&run), FAILURES_BEFORE_SYSTEM);
    }

    #[test]
    fn an_unreadable_count_counts_as_the_first() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("failures"), "garbage").unwrap();
        assert_eq!(count_failure(dir.path()), 1);
    }
}
