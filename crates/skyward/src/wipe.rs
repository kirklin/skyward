//! Erasing what the system, the wipe page or an update asks to erase, the
//! way a phone's own recovery erases it, on a thread of its own.

use crate::reset;
use anyhow::{ensure, Context, Result};
use skyward_block::fstab::{self, Entry};
use skyward_block::{erase, mount};
use skyward_crypto::data::{self, Opening};
use skyward_sys::bcb::{self, Keeps};
use skyward_sys::worker::Worker;
use skyward_vab::Hold;
use std::ffi::CString;
use std::fs;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const DATA: &str = "/data";
const CACHE: &str = "/cache";
const METADATA: &str = "/metadata";

/// Set where the system's shared storage looks names up without regard to
/// case, which it asks of the data partition's filesystem.
const CASEFOLD: &str = "external_storage.casefold.enabled";

/// Where the system keeps each user's apps' own data: the owner's apps
/// in their own folder, every other user's in one named by number; then
/// the part that reads before the user signs in.
const OWNER_APPS: &str = "/data/data";
const USER_APPS: &str = "/data/user";
const USER_APPS_EARLY: &str = "/data/user_de";

/// In each app's own data, the folders it keeps caches in: of what it
/// fetched or worked out, and of code it compiled itself.
const APP_CACHES: [&str; 2] = ["cache", "code_cache"];

/// Where the system notes the inode of each, on the folder of the app's
/// own data, so the folders are found while the user's names are locked.
/// Clearing an app's data takes the folders with it, and the notes too.
const CACHE_INODES: [&str; 2] = ["user.inode_cache", "user.inode_code_cache"];

/// In each user's shared storage, the folders apps keep their own files
/// in, one for each app; the first also holds each app's cache folder.
const SHARED_APP_FOLDERS: [&str; 2] = ["Android/data", "Android/media"];

/// The caches the system keeps for itself: the apps it has parsed, the
/// resources of the overlays it applies, and /cache, which on phones with
/// no cache partition is this folder.
const SYSTEM_CACHES: [&str; 3] = ["/data/system/package_cache", "/data/resource-cache", "/data/cache"];

/// Where ART keeps on the data partition what it compiles ahead of time:
/// the system's own apps, what the ART module compiles for the boot
/// classpath and the system server, and what is compiled for the slot an
/// update was installed to. The system compiles all of it again as it
/// needs it.
const ART_CACHES: [&str; 3] = ["/data/dalvik-cache", "/data/misc/apexdata/com.android.art/dalvik-cache", "/data/ota"];

/// Where every Android phone keeps logs and dumps: crashes, programs that
/// stopped answering, the system's dropbox of reports, logcat kept across
/// starts, traces, the recovery's logs copied into the system, the update
/// engine's logs, and the system server's heap dumps.
const LOGS: [&str; 8] = [
    "/data/tombstones",
    "/data/anr",
    "/data/system/dropbox",
    "/data/misc/logd",
    "/data/misc/perfetto-traces",
    "/data/misc/recovery",
    "/data/misc/update_engine_log",
    "/data/system/heapdump",
];

/// Where each user's bug reports are: in the data of the shell, which takes
/// them, under the part read before the user signs in.
const BUG_REPORTS: &str = "com.android.shell/files/bugreports";

/// Where the system downloads an update before it installs it.
const UPDATES: &str = "/data/ota_package";

/// Where a root tool keeps the modules it loads, and the ones it is to
/// put in their place as the system next starts.
const MODULES: [&str; 2] = ["/data/adb/modules", "/data/adb/modules_update"];

/// The folder that holds the second system.
const SYSTEMS: &str = "/data/skyward";

/// The folder on the cache partition the recovery's logs are kept in, and
/// the most of each one kept while the partition is made afresh, as
/// Android's own recovery keeps them.
const CACHE_LOGS: &str = "recovery";
const LOG_KEPT: usize = 512 << 10;

/// How long the programs holding the data partition get to end.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

/// The most often how far a part has come is told.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// A part erasing goes through, as it begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Data,
    Cache,
    /// /metadata, which holds the key the data partition is opened with.
    Metadata,
    /// Each app's own data, for every user.
    AppData,
    /// The files users share between apps.
    Media,
    /// Each app's caches, for every user.
    AppCaches,
    SystemCaches,
    /// What ART compiled ahead of time.
    Art,
    Logs,
    /// The updates the system downloaded.
    Updates,
    /// The modules a root tool loads as the system starts.
    Modules,
    /// The second system, in a reset that keeps the users' files and not
    /// it.
    Systems,
    /// The apps and their data, in such a reset.
    Apps,
    /// The accounts, the settings and all else the system keeps, in such a
    /// reset.
    Settings,
    /// What goes of shared storage in such a reset.
    Storage,
}

impl Step {
    /// Whether the part is found only in folders users' own keys lock.
    fn needs_users(self) -> bool {
        matches!(self, Step::AppData | Step::AppCaches)
    }
}

/// Why erasing does not start.
#[derive(Debug)]
pub enum Refusal {
    /// An update the system has still to finish.
    Update(Hold),
    /// The system does not make an emptied data partition afresh, the
    /// phone's table not calling it formattable, and it is not made here
    /// either: the table has it encrypted whole and does not say where its
    /// key is kept, or keeps the key where a factory reset leaves it.
    NotRebuilt,
    /// The phone has no cache partition.
    NoCache,
    /// The battery holds too little charge to be sure the reset ends: it is
    /// at `level`, with a charger in where `charging`.
    Battery { level: u8, charging: bool },
}

/// How erasing stopped short.
#[derive(Debug)]
pub enum Stop {
    Refused(Refusal),
    /// The data partition did not open, for the parts in it.
    Closed(String),
    /// These users' own files are still locked, and the parts chosen are
    /// partly in them: nothing was erased.
    Locked(Vec<u32>),
    /// Erasing this part went wrong.
    Failed(Step, anyhow::Error),
    /// A factory reset found, before it erased anything, that what it needs
    /// is not all here or did not let go: nothing was erased.
    Unready(anyhow::Error),
    /// A factory reset went wrong at this part once it had begun to erase:
    /// the phone is left part erased, and may not start until it is reset
    /// again.
    Unfinished(Step, anyhow::Error),
}

fn failed(step: Step) -> impl FnOnce(anyhow::Error) -> Stop {
    move |e| Stop::Failed(step, e)
}

/// What a factory reset erases on this phone, once it is known that it
/// can.
pub struct Plan {
    data: Entry,
    cache: Option<Entry>,
    metadata: Entry,
    /// The filesystem each partition is made afresh as, where the system
    /// asked for one.
    reformat: Option<String>,
    /// The phone's configuration has the reset make sure of all it needs
    /// first (`[wipe] careful_reset`).
    careful: bool,
}

/// Find what a factory reset erases: the data partition, the cache
/// partition where the phone has one, and /metadata. An update the system
/// has still to finish holds it back, as Android's own recovery is held back
/// by one it cannot finish for the system. The data partition is erased
/// only as one the system makes afresh as it starts, unless `reformat`
/// names the filesystem the system asked for it to be made as here.
pub fn factory_reset(reformat: Option<String>) -> Result<Plan, Stop> {
    skyward_block::guard::writes_allowed("a factory reset").map_err(|e| Stop::Closed(format!("{e:#}")))?;
    let plan = (|| -> Result<Result<Plan, Refusal>> {
        if let Some(hold) = update_hold()? {
            return Ok(Err(Refusal::Update(hold)));
        }
        let configured = device_wipe();
        // A reset cut off by a battery that ran out leaves the phone part
        // erased: on a phone configured to, the charge is enough first, as
        // for an install.
        if configured.careful_reset
            && let Some(skyward_install::Refusal::Battery { level, charging }) = skyward_info::battery_now()?.as_ref().and_then(skyward_install::battery_refusal)
        {
            return Ok(Err(Refusal::Battery { level, charging }));
        }
        let data = first(DATA)?;
        let metadata = first(METADATA)?;
        let Some(reformat) = reformat_of(&data, &metadata, reformat, configured.data_made_here) else { return Ok(Err(Refusal::NotRebuilt)) };
        Ok(Ok(Plan { data, cache: cache()?, metadata, reformat, careful: configured.careful_reset }))
    })();
    match plan {
        Ok(Ok(plan)) => {
            if plan.careful {
                plan.ready().map_err(Stop::Unready)?;
            }
            Ok(plan)
        }
        Ok(Err(refusal)) => Err(Stop::Refused(refusal)),
        Err(e) => Err(Stop::Failed(Step::Data, e)),
    }
}

/// How a factory reset makes the data partition `data` afresh, /metadata
/// being `metadata`: as the filesystem `asked` where the system asked for
/// one; not at all, the partition only emptied, where the system makes it
/// afresh as it starts; otherwise here, as the filesystem the phone's table
/// names, as Android's own recovery always makes it, files encrypted one by
/// one as the system then sets up, and one encrypted whole encrypted in
/// place under a new key, its old one going with /metadata
/// ([`skyward_crypto::encryption::made_here`]), where `whole_here`, the
/// phone's configuration, says so. None where it cannot be: a key left
/// behind would be mapped over a filesystem made without it.
fn reformat_of(data: &Entry, metadata: &Entry, asked: Option<String>, whole_here: bool) -> Option<Option<String>> {
    let remade = whole_here.then(|| Path::new(&metadata.mount_point));
    match asked {
        Some(filesystem) => Some(Some(filesystem)),
        None if skyward_crypto::encryption::made_afresh(data) => Some(None),
        None if skyward_crypto::encryption::made_here(data, remade) => Some(Some(data.filesystem.clone())),
        None => None,
    }
}

/// What the phone's configuration says of erasing; what a phone that says
/// nothing has, where it cannot be read.
fn device_wipe() -> skyward_config::Wipe {
    skyward_config::DeviceConfig::load(Path::new("/").join(skyward_config::ramdisk::CONFIG)).map(|c| c.wipe).unwrap_or_default()
}

/// The update that keeps the data partition from being erased, if one does,
/// as /metadata tells it: mounted already, or mounted read-only to tell. A
/// /metadata that does not mount keeps track of no update to lose, and
/// erasing makes it afresh.
pub fn update_hold() -> Result<Option<Hold>> {
    let Some(current) = skyward_vab::current_slot()? else { return Ok(None) };
    let at = Path::new(METADATA);
    if !mount::is_mount_point(at)? {
        let device = fstab::device(&first(METADATA)?)?;
        if let Err(e) = mount::mount_ro(Path::new(&device), at) {
            skyward_sys::kmsg(&format!("{METADATA} does not mount, so it keeps no update: {e:#}"))?;
            return Ok(None);
        }
    }
    Ok(skyward_vab::update()?.and_then(|u| u.holds_wipe(current)))
}

impl Plan {
    /// The parts, in the order they are erased.
    pub fn steps(&self) -> Vec<Step> {
        let cache = self.cache.as_ref().map(|_| Step::Cache);
        std::iter::once(Step::Data).chain(cache).chain(std::iter::once(Step::Metadata)).collect()
    }

    /// Find, before anything is erased, each partition the reset makes
    /// afresh, and the program that makes its filesystem. One found missing
    /// only after the data partition was made afresh would leave the phone
    /// part erased: on a phone that encrypts it whole, the old key left in
    /// /metadata would be mapped over the new filesystem, and the phone
    /// would not start.
    fn ready(&self) -> Result<()> {
        fstab::device(&self.data)?;
        if let Some(filesystem) = &self.reformat {
            erase::ready(filesystem)?;
        }
        if let Some(cache) = &self.cache {
            fstab::device(cache)?;
            erase::ready(&cache.filesystem)?;
        }
        fstab::device(&self.metadata)?;
        erase::ready(&self.metadata.filesystem)
    }

    /// Erase each part, telling `tell` of each as it begins. Nothing is
    /// erased until the data partition and /metadata have both let go, so
    /// a reset that cannot begin stops with nothing erased
    /// ([`Stop::Unready`]), and one that goes wrong after it has begun says
    /// the phone is left part erased ([`Stop::Unfinished`]). The programs
    /// holding the data partition end and the partition is closed; then it
    /// is discarded whole, and the system makes it afresh the next time it
    /// starts, under a new key where it encrypts it. Where the system asked
    /// for a filesystem, or does not make the partition afresh itself, the
    /// data partition is made afresh here instead, as Android's own
    /// recovery makes it, on the partition itself, which a system that
    /// encrypts it whole encrypts in place as it next starts, under a new
    /// key: the old one is in /metadata, made afresh after it, as Android's
    /// own recovery and Samsung's make it. The cache partition and
    /// /metadata are made as the phone's table has them. Unless
    /// `keep_memtag_mode`, the memory tagging asked of the bootloader is
    /// forgotten too.
    pub fn carry_out(self, keep_memtag_mode: bool, tell: &mut dyn FnMut(Event)) -> Result<(), Stop> {
        tell(Event::At(Step::Data));
        // The second system's boot set, and what keeps it, go with the data
        // partition and /metadata: the installed system's goes back into
        // the boot partitions first, while /metadata still tells where it
        // is kept. One that does not mount keeps track of none.
        // A careful reset tells what stops it before it erases from what
        // stops it after; any other stops as a reset always has.
        let careful = self.careful;
        let before = move |e: anyhow::Error| if careful { Stop::Unready(e) } else { Stop::Failed(Step::Data, e) };
        let after = move |step: Step| move |e: anyhow::Error| if careful { Stop::Unfinished(step, e) } else { Stop::Failed(step, e) };
        let metadata = Path::new(METADATA);
        if mount::is_mount_point(metadata).map_err(before)? {
            skyward_systems::install::ensure_installed().map_err(before)?;
        }
        release_data().map_err(before)?;
        // /metadata lets go too before anything is erased: found held only
        // once the data partition was gone, it would keep the old key.
        if careful && mount::is_mount_point(metadata).map_err(before)? {
            mount::umount(metadata).map_err(before)?;
        }
        let device = fstab::device(&self.data).map_err(before)?;
        // From here on the phone is part erased until every part is done.
        match &self.reformat {
            Some(filesystem) => erase::make(Path::new(&device), filesystem, &self.data.extras, casefolds(&self.data)),
            None => erase::discard(Path::new(&device)),
        }
        .map_err(after(Step::Data))?;
        // Only the data partition takes the filesystem asked for, as in
        // Android's own recovery: the cache partition and /metadata are made
        // as the phone's table has them, which its first stage mounts them
        // as, and which a kernel update mounts the cache partition as.
        if let Some(cache) = &self.cache {
            tell(Event::At(Step::Cache));
            remake_cache(cache, &cache.filesystem).map_err(after(Step::Cache))?;
        }
        tell(Event::At(Step::Metadata));
        remake(&self.metadata, &self.metadata.filesystem).map_err(after(Step::Metadata))?;
        if !keep_memtag_mode {
            bcb::forget_memtag_mode(&bcb::misc()).map_err(failed(Step::Metadata))?;
        }
        Ok(())
    }
}

/// Parts erased on their own: what the data partition holds, each part as
/// the wipe page names it, and the cache partition.
pub struct Parts {
    steps: Vec<Step>,
    cache: Option<Entry>,
    /// The phone's own log folders in the data partition.
    logs: Vec<PathBuf>,
    /// The filesystem the cache partition is made afresh as, where the
    /// system asked for one.
    reformat: Option<String>,
    /// The backups each user keeps in shared storage stay when it is
    /// erased.
    keep_backups: bool,
}

/// Find the parts to erase on their own, in the order given: the cache
/// partition only where the phone has one, made afresh as `reformat` where
/// the system asked for that filesystem. `logs` are the phone's own log
/// folders in the data partition. With `keep_backups`, erasing shared
/// storage leaves the backups kept in it.
pub fn parts(steps: Vec<Step>, logs: &[String], reformat: Option<String>, keep_backups: bool) -> Result<Parts, Stop> {
    skyward_block::guard::writes_allowed("wiping").map_err(|e| Stop::Closed(format!("{e:#}")))?;
    assert!(
        steps.iter().all(|s| !matches!(s, Step::Data | Step::Metadata | Step::Systems | Step::Apps | Step::Settings | Step::Storage)),
        "what only a factory reset erases is not erased on its own: {steps:?}"
    );
    let cache = match steps.contains(&Step::Cache) {
        false => None,
        true => Some(cache().map_err(failed(Step::Cache))?.ok_or(Stop::Refused(Refusal::NoCache))?),
    };
    Ok(Parts { steps, cache, logs: logs.iter().map(PathBuf::from).collect(), reformat, keep_backups })
}

impl Parts {
    /// The parts, in the order they are erased.
    pub fn steps(&self) -> Vec<Step> {
        self.steps.clone()
    }

    /// Erase each part, telling `tell` of each as it begins and how far it
    /// has come. The data partition opens first where it is not open, as
    /// far as it opens without any user's credential. What users keep to
    /// themselves is deleted under the names it shows without their keys;
    /// the parts found only by name in users' own files wait for every
    /// user's files to be open, and until they are, nothing is erased. So
    /// does shared storage whose backups are to stay, which are told from
    /// the rest by their folder's name.
    pub fn carry_out(self, tell: &mut dyn FnMut(Event)) -> Result<(), Stop> {
        let in_data = self.steps.iter().any(|&s| s != Step::Cache);
        if in_data && !mount::is_mount_point(Path::new(DATA)).map_err(|e| Stop::Closed(format!("{e:#}")))? {
            let opening = crate::decrypt::with_data_keys(data::open_without_credential).map_err(Stop::Closed)?;
            tell(Event::Opened(opening));
        }
        let users = Users::of_the_phone();
        let keeping = self.keep_backups && self.steps.contains(&Step::Media);
        if keeping || self.steps.iter().any(|s| s.needs_users()) {
            let locked = users.locked().map_err(|e| Stop::Closed(format!("{e:#}")))?;
            if !locked.is_empty() {
                return Err(Stop::Locked(locked));
            }
        }
        for &step in &self.steps {
            tell(Event::At(step));
            let erased = match step {
                Step::AppData => users.app_data().and_then(|(paths, folders)| {
                    clear(&paths, tell)?;
                    forget_cache_inodes(&folders)
                }),
                Step::Media => shared_storage(&users.storage, self.keep_backups).and_then(|paths| clear(&paths, tell)),
                Step::AppCaches => users.app_caches().and_then(|paths| clear(&paths, tell)),
                Step::SystemCaches => clear_files(&SYSTEM_CACHES.map(PathBuf::from), tell),
                Step::Art => clear_files(&ART_CACHES.map(PathBuf::from), tell),
                Step::Logs => users.logs(&self.logs).and_then(|folders| clear_files(&folders, tell)),
                Step::Updates => clear_files(&[PathBuf::from(UPDATES)], tell),
                Step::Modules => modules().and_then(|paths| clear(&paths, tell)),
                Step::Cache => {
                    let cache = self.cache.as_ref().expect("the cache partition was found as the parts were");
                    remake_cache(cache, self.reformat.as_deref().unwrap_or(&cache.filesystem))
                }
                Step::Data | Step::Metadata | Step::Systems | Step::Apps | Step::Settings | Step::Storage => {
                    unreachable!("only a factory reset erases {step:?}")
                }
            };
            erased.map_err(failed(step))?;
        }
        Ok(())
    }
}

/// The modules a root tool keeps, each by its full path: what erasing them
/// deletes, the tool itself staying.
fn modules() -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for folder in MODULES {
        out.extend(folder_contents(Path::new(folder))?);
    }
    Ok(out)
}

/// A factory reset that keeps the users' files, once it is known that it
/// can start.
pub struct Reset {
    keeps: Keeps,
    /// A second system is installed, and with `keep_systems` it stays.
    second: bool,
    keep_systems: bool,
    cache: Option<Entry>,
}

/// Find what a factory reset that keeps `keeps` of the owner's internal
/// storage erases; with `keep_systems`, a second system stays too. An
/// update the system has still to finish holds it back, as it holds back
/// one that erases everything: what the update wrote is in the data
/// partition.
pub fn reset(keeps: Keeps, keep_systems: bool) -> Result<Reset, Stop> {
    skyward_block::guard::writes_allowed("a factory reset").map_err(|e| Stop::Closed(format!("{e:#}")))?;
    let found = (|| -> Result<Result<Reset, Refusal>> {
        if let Some(hold) = update_hold()? {
            return Ok(Err(Refusal::Update(hold)));
        }
        // A /metadata that does not mount keeps track of no second system.
        let second = match mount::is_mount_point(Path::new(METADATA))? {
            true => {
                let state = skyward_systems::install::state()?;
                state.system.is_some() || state.store.is_some()
            }
            false => false,
        };
        Ok(Ok(Reset { keeps, second, keep_systems, cache: cache()? }))
    })();
    match found {
        Ok(Ok(reset)) => Ok(reset),
        Ok(Err(refusal)) => Err(Stop::Refused(refusal)),
        Err(e) => Err(Stop::Failed(Step::Apps, e)),
    }
}

impl Reset {
    /// The parts, in the order they are erased.
    pub fn steps(&self) -> Vec<Step> {
        let systems = (self.second && !self.keep_systems).then_some(Step::Systems);
        let cache = self.cache.as_ref().map(|_| Step::Cache);
        systems.into_iter().chain([Step::Apps, Step::Settings, Step::Storage]).chain(cache).collect()
    }

    /// Erase each part, telling `tell` of each as it begins and how far it
    /// has come. The owner's files have to be open: what goes of shared
    /// storage is told from what stays by its names, and whoever opened
    /// them knows the screen lock the system asks for afterwards. Before
    /// the first file goes, misc is told to bring the phone back here
    /// until every part is through, so a reset cut off part way is gone on
    /// with, not started from by a system that finds half its files.
    pub fn carry_out(self, tell: &mut dyn FnMut(Event)) -> Result<(), Stop> {
        let closed = |e: anyhow::Error| Stop::Closed(format!("{e:#}"));
        let root = Path::new(DATA);
        if !mount::is_mount_point(root).map_err(closed)? {
            let opening = crate::decrypt::with_data_keys(data::open_without_credential).map_err(Stop::Closed)?;
            tell(Event::Opened(opening));
        }
        let storage = Path::new(data::SHARED_STORAGE);
        if !skyward_crypto::fscrypt::unlocked(&storage.join(reset::OWNER)).map_err(closed)? {
            return Err(Stop::Locked(vec![0]));
        }
        let first = self.steps()[0];
        let misc = bcb::misc();
        bcb::write(&misc, &bcb::reset(self.keeps, self.keep_systems)).map_err(failed(first))?;
        if self.second && !self.keep_systems {
            tell(Event::At(Step::Systems));
            skyward_systems::install::remove().map_err(failed(Step::Systems))?;
        }
        tell(Event::At(Step::Apps));
        let sorted = reset::sorted(root, self.second && self.keep_systems).map_err(failed(Step::Apps))?;
        clear(&sorted.apps, tell).map_err(failed(Step::Apps))?;
        tell(Event::At(Step::Settings));
        let locks = Path::new(skyward_crypto::locksettings::DATABASE);
        if locks.exists() {
            skyward_crypto::locksettings::forget_others(locks, 0).map_err(failed(Step::Settings))?;
        }
        let keys = Path::new(skyward_crypto::keystore2::DATABASE);
        if keys.exists() {
            skyward_crypto::keystore2::forget_all_but_lock(keys, 0).map_err(failed(Step::Settings))?;
        }
        clear(&sorted.settings, tell).map_err(failed(Step::Settings))?;
        tell(Event::At(Step::Storage));
        reset::storage(storage, self.keeps).and_then(|paths| clear(&paths, tell)).map_err(failed(Step::Storage))?;
        if let Some(cache) = &self.cache {
            tell(Event::At(Step::Cache));
            remake_cache(cache, &cache.filesystem).map_err(failed(Step::Cache))?;
        }
        bcb::clear(&misc).map_err(failed(*self.steps().last().expect("a reset has parts")))
    }
}

/// What the wipe pages are told of the data partition as it is found.
pub enum Found {
    /// How much a part takes.
    Size(Step, u64),
    /// The users besides the owner.
    Others(Vec<u32>),
    /// Whether a root tool keeps modules.
    Modules(bool),
}

/// Measuring what each part of the data partition takes, on a thread of
/// its own: walking all a user keeps takes a while.
pub struct Measurer {
    worker: Worker<Found>,
    stop: Arc<AtomicBool>,
}

impl Measurer {
    /// Measure the parts of a data partition that is open; `logs` are the
    /// phone's own log folders in it. What is found comes back as events,
    /// the parts quick to measure first.
    pub fn start(logs: &[String]) -> Result<Measurer> {
        let stop = Arc::new(AtomicBool::new(false));
        let (asked, logs) = (stop.clone(), logs.iter().map(PathBuf::from).collect::<Vec<_>>());
        let worker = Worker::start("measurer", move |teller| {
            let measured = measure(&logs, &asked, &mut |found| {
                teller.tell(found);
            });
            if let Err(e) = measured
                && !e.is::<skyward_files::Cancelled>()
            {
                skyward_sys::kmsg(&format!("the data partition was not measured through: {e:#}")).expect("the kernel log takes a line");
            }
        })?;
        Ok(Measurer { worker, stop })
    }

    /// Readable while events wait.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<Found> {
        self.worker.events()
    }

    /// Whether everything is measured, or measuring stopped.
    pub fn ended(&self) -> bool {
        self.worker.ended()
    }

    /// Stop measuring and wait for the thread to let go of the partition.
    pub fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Measure each part of the data partition the wipe pages tell the size
/// of. The parts found only by name in users' own files are measured once
/// those files are open.
fn measure(logs: &[PathBuf], stop: &AtomicBool, tell: &mut dyn FnMut(Found)) -> Result<()> {
    let root = Path::new(DATA);
    if !mount::is_mount_point(root)? {
        return Ok(());
    }
    tell(Found::Size(Step::Data, used(root)?));
    tell(Found::Modules(!modules()?.is_empty()));
    tell(Found::Others(reset::other_users(root)?));
    let mut size = |step: Step, paths: &[PathBuf]| -> Result<()> {
        tell(Found::Size(step, skyward_files::size(paths, stop)?));
        Ok(())
    };
    let users = Users::of_the_phone();
    let folders = |all: &[&str]| all.iter().map(PathBuf::from).collect::<Vec<_>>();
    let modules = modules()?;
    size(Step::Modules, &modules)?;
    size(Step::Updates, &[PathBuf::from(UPDATES)])?;
    size(Step::Logs, &users.logs(logs)?)?;
    size(Step::SystemCaches, &folders(&SYSTEM_CACHES))?;
    size(Step::Art, &folders(&ART_CACHES))?;
    size(Step::Systems, &[PathBuf::from(SYSTEMS)])?;
    if users.locked()?.is_empty() {
        size(Step::AppCaches, &users.app_caches()?)?;
        size(Step::AppData, &users.app_data()?.0)?;
    }
    if skyward_crypto::fscrypt::unlocked(&users.storage(0))? {
        size(Step::Storage, &reset::storage(&users.storage, Keeps::Storage)?)?;
    }
    size(Step::Media, &shared_storage(&users.storage, false)?)?;
    let sorted = reset::sorted(root, true)?;
    size(Step::Settings, &sorted.settings)?;
    size(Step::Apps, &sorted.apps)
}

/// The bytes in use on the filesystem mounted at `at`.
fn used(at: &Path) -> Result<u64> {
    let path = path_cstr(at)?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("measure {}", at.display()));
    }
    Ok((stat.f_blocks - stat.f_bfree) * stat.f_frsize)
}

/// Where the data partition keeps each user's apps' data and shared
/// storage.
struct Users {
    /// The owner's apps' own data, where the system has kept it since
    /// before phones had more users.
    owner_apps: PathBuf,
    /// Every user's apps' own data, in folders named by the user's number;
    /// the owner's is there too where the folder above is not.
    apps: PathBuf,
    /// The part of each user's apps' data that reads before they sign in.
    apps_early: PathBuf,
    /// Each user's shared storage.
    storage: PathBuf,
}

impl Users {
    fn of_the_phone() -> Users {
        Users {
            owner_apps: PathBuf::from(OWNER_APPS),
            apps: PathBuf::from(USER_APPS),
            apps_early: PathBuf::from(USER_APPS_EARLY),
            storage: PathBuf::from(data::SHARED_STORAGE),
        }
    }

    /// The users there is apps' data for, in order: each has a folder of
    /// it that reads before they sign in.
    fn list(&self) -> Result<Vec<u32>> {
        let mut users: Vec<u32> = contents(&self.apps_early)?
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse().ok()))
            .collect();
        users.sort_unstable();
        Ok(users)
    }

    /// Where `user`'s apps keep their own data, locked by the user's own
    /// key.
    fn apps(&self, user: u32) -> PathBuf {
        if user == 0 && fs::symlink_metadata(&self.owner_apps).is_ok_and(|m| m.is_dir()) {
            return self.owner_apps.clone();
        }
        self.apps.join(user.to_string())
    }

    /// Where `user`'s apps keep the part of their data that reads before
    /// the user signs in.
    fn apps_early(&self, user: u32) -> PathBuf {
        self.apps_early.join(user.to_string())
    }

    fn storage(&self, user: u32) -> PathBuf {
        self.storage.join(user.to_string())
    }

    /// The users whose own files are locked: their apps' data reads only
    /// as scrambled names until their key is let in.
    fn locked(&self) -> Result<Vec<u32>> {
        let mut locked = Vec::new();
        for user in self.list()? {
            let own = self.apps(user);
            if own.exists() && !skyward_crypto::fscrypt::unlocked(&own)? {
                locked.push(user);
            }
        }
        Ok(locked)
    }

    /// What clearing every app's data deletes, as the system clears one
    /// app's: all that the folders of each app's own data hold, for every
    /// user, both parts of it, and what each app keeps in its folders in
    /// shared storage. The folders stay as the system made them. The
    /// folders the system notes the caches of come with it, as the notes
    /// go too.
    fn app_data(&self) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
        let (mut paths, mut own) = (Vec::new(), Vec::new());
        for user in self.list()? {
            for app in folders(&self.apps(user))? {
                paths.extend(contents(&app)?);
                own.push(app);
            }
            for app in folders(&self.apps_early(user))? {
                paths.extend(contents(&app)?);
            }
            for shared in SHARED_APP_FOLDERS {
                for app in folders(&self.storage(user).join(shared))? {
                    paths.extend(contents(&app)?);
                }
            }
        }
        Ok((paths, own))
    }

    /// What clearing every app's caches deletes, as the system clears one
    /// app's: all its cache folders hold, in both parts of its own data and
    /// in its folder in shared storage, for every user. The folders stay.
    fn app_caches(&self) -> Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for user in self.list()? {
            for app in folders(&self.apps(user))?.into_iter().chain(folders(&self.apps_early(user))?) {
                for cache in APP_CACHES {
                    paths.extend(folder_contents(&app.join(cache))?);
                }
            }
            for app in folders(&self.storage(user).join(SHARED_APP_FOLDERS[0]))? {
                paths.extend(folder_contents(&app.join(APP_CACHES[0]))?);
            }
        }
        Ok(paths)
    }

    /// The folders the logs and crash records are in: every phone's, each
    /// user's bug reports, and the phone's own `extra`.
    fn logs(&self, extra: &[PathBuf]) -> Result<Vec<PathBuf>> {
        let mut out: Vec<PathBuf> = LOGS.iter().map(PathBuf::from).collect();
        for user in self.list()? {
            out.push(self.apps_early(user).join(BUG_REPORTS));
        }
        out.extend(extra.iter().cloned());
        Ok(out)
    }
}

/// The folders a folder holds, each by its full path; links and other
/// entries left out, and nothing for a folder that is not there.
fn folders(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in contents(folder)? {
        if fs::symlink_metadata(&entry).with_context(|| format!("look at {}", entry.display()))?.is_dir() {
            out.push(entry);
        }
    }
    Ok(out)
}

/// What `path` holds where it is a folder; nothing where it is not there,
/// or is something an app made in the folder's place.
fn folder_contents(path: &Path) -> Result<Vec<PathBuf>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => contents(path),
        Ok(_) => Ok(Vec::new()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("look at {}", path.display())),
    }
}

/// Forget the inodes noted on each of `folders` for the cache folders that
/// clearing an app's data took away; the app notes the new ones as it makes
/// them again.
fn forget_cache_inodes(folders: &[PathBuf]) -> Result<()> {
    for folder in folders {
        let path = path_cstr(folder)?;
        for name in CACHE_INODES {
            let name = cstr(name);
            if unsafe { libc::lremovexattr(path.as_ptr(), name.as_ptr()) } != 0 {
                let e = std::io::Error::last_os_error();
                if e.raw_os_error() != Some(libc::ENODATA) {
                    return Err(e).with_context(|| format!("forget the caches noted on {}", folder.display()));
                }
            }
        }
    }
    Ok(())
}

/// The cache partition, where the phone has one.
pub fn cache() -> Result<Option<Entry>> {
    Ok(fstab::read(CACHE)?.into_iter().next())
}

/// The first entry the phone's table has for `mount_point`: the one the
/// system tries first.
fn first(mount_point: &str) -> Result<Entry> {
    fstab::read(mount_point)?.into_iter().next().with_context(|| format!("the phone's table has no {mount_point}"))
}

/// Make the partition an entry names afresh as `filesystem`, with nothing
/// mounted from it.
pub fn remake(entry: &Entry, filesystem: &str) -> Result<()> {
    let at = Path::new(&entry.mount_point);
    if mount::is_mount_point(at)? {
        mount::umount(at)?;
    }
    erase::make(Path::new(&fstab::device(entry)?), filesystem, &entry.extras, casefolds(entry))
}

/// Whether the filesystem made for an entry looks names up without regard
/// to case: the data partition's, where the system's shared storage asks
/// for it, as Android's own recovery makes it. The property is the
/// installed system's: a recovery whose ramdisk came from the stock one
/// may not carry it, as the Galaxy S20 FE's does not, so where the
/// recovery's own properties do not say, the installed system's build
/// properties do, and where those cannot be read, the device's
/// configuration. A data partition the system expects case folded and
/// made without it leaves its shared storage broken.
fn casefolds(entry: &Entry) -> bool {
    if entry.mount_point != DATA {
        return false;
    }
    let installed = || -> Option<bool> {
        let props = match skyward_vab::current_slot().ok()? {
            Some(slot) => skyward_info::installed_props(slot),
            None => skyward_info::installed_props_without_slots(),
        };
        props.ok()?.get(CASEFOLD).map(|v| yes(v))
    };
    let configured = || device_wipe().data_casefold;
    let (folds, said_by) = match skyward_sys::prop(CASEFOLD) {
        Some(v) => (yes(&v), "the recovery's properties"),
        None => match installed() {
            Some(folds) => (folds, "the installed system's properties"),
            None => (configured().unwrap_or(false), "the device's configuration"),
        },
    };
    let _ = skyward_sys::kmsg(&format!("the data partition is made {}case folded, as {said_by} say", if folds { "" } else { "not " }));
    folds
}

/// A property's value read as Android reads a yes.
fn yes(value: &str) -> bool {
    matches!(value.trim(), "1" | "y" | "yes" | "on" | "true")
}

/// Let go of the data partition: every program but this one holding what is
/// mounted from it ends, the terminal's shell among them, and the partition
/// is closed.
pub fn release_data() -> Result<()> {
    let at = Path::new(DATA);
    if mount::is_mount_point(at)? {
        let device = mount::visible(at)?.with_context(|| format!("nothing shows at {DATA}"))?.device;
        end_holders(device)?;
    }
    data::close()
}

/// End every program but this one that holds the filesystem on `device`,
/// and wait for them to be gone.
fn end_holders(device: (u32, u32)) -> Result<()> {
    let me = std::process::id() as i32;
    let others = || -> Result<Vec<(i32, String)>> { Ok(mount::holding(device)?.into_iter().filter(|(pid, _)| *pid != me).collect()) };
    for (pid, name) in others()? {
        skyward_sys::kmsg(&format!("ending {name} ({pid}), which holds the data partition"))?;
        if unsafe { libc::kill(pid, libc::SIGKILL) } != 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::ESRCH) {
                return Err(e).with_context(|| format!("end {name} ({pid})"));
            }
        }
    }
    let until = Instant::now() + RELEASE_TIMEOUT;
    loop {
        let left = others()?;
        if left.is_empty() {
            return Ok(());
        }
        ensure!(
            Instant::now() < until,
            "{} still hold the data partition",
            left.iter().map(|(pid, name)| format!("{name} ({pid})")).collect::<Vec<_>>().join(", ")
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// What a folder holds, each entry by its full path; nothing for a folder
/// that is not there.
fn contents(folder: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_dir(folder) {
        Ok(entries) => entries.map(|e| e.map(|e| e.path())).collect::<std::io::Result<_>>().with_context(|| format!("read {}", folder.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("read {}", folder.display())),
    }
}

/// What erasing the shared storage at `root` deletes: all that each user's
/// folder in it holds, and the folder apps share their large files in, the
/// folders themselves staying as the system made them, with their owners,
/// labels and encryption. With `keep_backups`, the folder a user keeps
/// backups in stays with all it holds, and so do the folders on the way to
/// it, emptied of all else.
fn shared_storage(root: &Path, keep_backups: bool) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in contents(root)? {
        let meta = fs::symlink_metadata(&entry).with_context(|| format!("look at {}", entry.display()))?;
        match meta.is_dir() {
            true if keep_backups => out.extend(skyward_files::all_but(&entry, Path::new(skyward_backup::FOLDER))?),
            true => out.extend(contents(&entry)?),
            false => out.push(entry),
        }
    }
    Ok(out)
}

/// Delete `paths`, folders with all they hold, telling `tell` how many
/// entries are gone of how many.
fn clear(paths: &[PathBuf], tell: &mut dyn FnMut(Event)) -> Result<()> {
    told(tell, |cancel, progress| skyward_files::delete(paths, cancel, progress))
}

/// Delete every file under `folders`, leaving each folder in them as the
/// system made it, telling `tell` how many files are gone of how many.
fn clear_files(folders: &[PathBuf], tell: &mut dyn FnMut(Event)) -> Result<()> {
    told(tell, |cancel, progress| skyward_files::delete_files(folders, cancel, progress))
}

/// Do `work`, telling `tell` how much it is to delete as it starts, how
/// far it has come at most every [`PROGRESS_EVERY`], and once more as it
/// ends.
fn told(
    tell: &mut dyn FnMut(Event),
    work: impl FnOnce(&AtomicBool, &mut dyn FnMut(skyward_files::Progress)) -> Result<()>,
) -> Result<()> {
    let mut since = Instant::now() - PROGRESS_EVERY;
    let mut last = None;
    let done = work(&AtomicBool::new(false), &mut |p| {
        if last.is_none() {
            tell(Event::Size(p.total_bytes));
        }
        last = Some((p.entries, p.total_entries));
        if since.elapsed() >= PROGRESS_EVERY {
            since = Instant::now();
            tell(Event::Progress(p.entries, p.total_entries));
        }
    });
    if let Some((done, total)) = last {
        tell(Event::Progress(done, total));
    }
    done
}

/// A log kept from the cache partition while it is made afresh: its name
/// and what it holds, up to [`LOG_KEPT`], with the owner, permissions and
/// label it had.
struct Log {
    name: PathBuf,
    data: Vec<u8>,
    look: Look,
}

/// An entry's owner, permissions and SELinux label.
struct Look {
    uid: u32,
    gid: u32,
    mode: u32,
    label: Option<Vec<u8>>,
}

const LABEL: &str = "security.selinux";

fn look(path: &Path) -> Result<Look> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("look at {}", path.display()))?;
    Ok(Look { uid: meta.uid(), gid: meta.gid(), mode: meta.mode() & 0o7777, label: label(path)? })
}

fn cstr(text: &str) -> CString {
    CString::new(text).expect("the names here hold no NUL")
}

fn path_cstr(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).with_context(|| format!("{} holds a NUL", path.display()))
}

/// The SELinux label `path` carries, as stored; none on a filesystem that
/// keeps none.
fn label(path: &Path) -> Result<Option<Vec<u8>>> {
    let (p, name) = (path_cstr(path)?, cstr(LABEL));
    let mut buf = vec![0u8; 256];
    let n = unsafe { libc::lgetxattr(p.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        let e = std::io::Error::last_os_error();
        if matches!(e.raw_os_error(), Some(libc::ENODATA) | Some(libc::EOPNOTSUPP)) {
            return Ok(None);
        }
        return Err(e).with_context(|| format!("read the label of {}", path.display()));
    }
    buf.truncate(n as usize);
    Ok(Some(buf))
}

/// Give `path` the owner, permissions and label of `look`.
fn give(path: &Path, look: &Look) -> Result<()> {
    let p = path_cstr(path)?;
    if let Some(label) = &look.label {
        let name = cstr(LABEL);
        if unsafe { libc::lsetxattr(p.as_ptr(), name.as_ptr(), label.as_ptr().cast(), label.len(), 0) } != 0 {
            return Err(std::io::Error::last_os_error()).with_context(|| format!("label {}", path.display()));
        }
    }
    if unsafe { libc::lchown(p.as_ptr(), look.uid, look.gid) } != 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("give {} its owner", path.display()));
    }
    fs::set_permissions(path, fs::Permissions::from_mode(look.mode)).with_context(|| format!("give {} its permissions", path.display()))
}

/// Make the cache partition afresh as `filesystem`, keeping on it what is
/// not the user's and outlives a reset, each file back in its folder with
/// the owner, permissions and label it had: the recovery's logs, as
/// Android's own recovery keeps them, the earlier ones and the last, each up
/// to [`LOG_KEPT`]; the mark of an install cut off, which tells the next
/// start that partitions may be half written; and a kernel update's way
/// back, whole, which is of the boot partition and not of the data a reset
/// erases, these two only on a phone whose configuration asks for a
/// careful reset (`[wipe] careful_reset`). A partition that no longer
/// mounts has none to keep.
pub fn remake_cache(entry: &Entry, filesystem: &str) -> Result<()> {
    remake_cache_keeping(entry, filesystem, device_wipe().careful_reset)
}

/// [`remake_cache`], keeping a kernel update's way back and the mark of an
/// install cut off where `all`.
fn remake_cache_keeping(entry: &Entry, filesystem: &str, all: bool) -> Result<()> {
    let at = Path::new(&entry.mount_point);
    let device = PathBuf::from(fstab::device(entry)?);
    let kept = read_kept(&device, at, all)?;
    remake(entry, filesystem)?;
    if kept.iter().all(|(_, folder)| folder.is_none()) {
        return Ok(());
    }
    fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
    // The table's options are for the filesystem it names.
    let options: &[String] = if filesystem == entry.filesystem { &entry.options } else { &[] };
    mount::mount(&device, at, filesystem, options)?;
    let written = (|| -> Result<()> {
        for (name, folder) in &kept {
            let Some((look, files)) = folder else { continue };
            let dir = at.join(name);
            fs::create_dir(&dir).with_context(|| format!("make {}", dir.display()))?;
            give(&dir, look)?;
            for file in files {
                let path = dir.join(&file.name);
                fs::write(&path, &file.data).with_context(|| format!("write {}", path.display()))?;
                give(&path, &file.look)?;
            }
            let file = fs::File::open(&dir).with_context(|| format!("open {}", dir.display()))?;
            file.sync_all().with_context(|| format!("sync {}", dir.display()))?;
        }
        Ok(())
    })();
    let unmounted = mount::umount(at);
    written?;
    unmounted
}

/// What a folder kept across making the cache partition afresh holds: the
/// folder's look, and its files.
type Kept = Option<(Look, Vec<Log>)>;

/// The folders kept on the cache partition on `device`, each by its name
/// there, read with it mounted read-only at `at`: the recovery's logs, with
/// the mark of an install cut off among them, and a kernel update's way
/// back, these two only where `all`. Nothing in one the partition does not
/// have, and in each where it does not mount.
fn read_kept(device: &Path, at: &Path, all: bool) -> Result<[(&'static str, Kept); 2]> {
    let mark = Path::new(skyward_install::unfinished::MARK);
    debug_assert_eq!(mark.parent(), Some(Path::new(CACHE_LOGS)), "the mark is among the logs");
    let mark = mark.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut kept = [(CACHE_LOGS, None), (crate::kupdate::FOLDER, None)];
    if mount::is_mount_point(at)? {
        mount::umount(at)?;
    }
    fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
    if let Err(e) = mount::mount_ro(device, at) {
        skyward_sys::kmsg(&format!("{} does not mount, so it keeps no logs: {e:#}", device.display()))?;
        return Ok(kept);
    }
    let read = (|| -> Result<()> {
        kept[0].1 = read_folder(&at.join(CACHE_LOGS), |name| name.starts_with("last_") || name == "log" || (all && name == mark), Some(LOG_KEPT))?;
        if all {
            kept[1].1 = read_folder(&at.join(crate::kupdate::FOLDER), |_| true, None)?;
        }
        if kept[1].1.is_some() {
            skyward_sys::kmsg("a kernel update's way back is kept on the cache partition made afresh")?;
        }
        Ok(())
    })();
    let unmounted = mount::umount(at);
    read?;
    unmounted?;
    Ok(kept)
}

/// The files of the folder `dir` whose names `keep` takes, each up to
/// `most` bytes where that is given, and the folder's look; nothing where
/// there is no such folder.
fn read_folder(dir: &Path, keep: impl Fn(&str) -> bool, most: Option<usize>) -> Result<Kept> {
    if !dir.is_dir() {
        return Ok(None);
    }
    let mut files = Vec::new();
    for path in contents(dir)? {
        let name = path.file_name().with_context(|| format!("{} has no name", path.display()))?.to_owned();
        if !keep(&name.to_string_lossy()) || !path.is_file() {
            continue;
        }
        let mut data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        if let Some(most) = most {
            data.truncate(most);
        }
        files.push(Log { name: PathBuf::from(name), data, look: look(&path)? });
    }
    Ok(Some((look(dir)?, files)))
}

/// What erasing tells the screen.
pub enum Event {
    At(Step),
    /// How many bytes the part under way is deleting.
    Size(u64),
    /// How far the part under way has come: entries done, of how many.
    Progress(u64, u64),
    /// Erasing opened the data partition, as far as it opens without any
    /// user's credential.
    Opened(Opening),
    /// Done, or how it stopped.
    Ended(Result<(), Stop>),
}

/// Erasing on a thread of its own, so the screen keeps up while it runs:
/// discarding a whole data partition can take minutes, and so can deleting
/// all a user keeps.
pub struct Eraser {
    /// The screen lets it go once it has ended.
    worker: Worker<Event>,
}

impl Eraser {
    /// Run `work` on its thread; what it tells, and how it ends, come back
    /// as events.
    pub fn start(work: impl FnOnce(&mut dyn FnMut(Event)) -> Result<(), Stop> + Send + 'static) -> Result<Eraser> {
        let worker = Worker::start("eraser", move |teller| {
            let mut tell = |event: Event| {
                teller.tell(event);
            };
            let ended = work(&mut tell);
            tell(Event::Ended(ended));
        })?;
        Ok(Eraser { worker })
    }

    /// An eraser that ends at once, as `stop` says.
    pub fn stopped(stop: Stop) -> Result<Eraser> {
        Eraser::start(move |_| Err(stop))
    }

    /// Readable while events wait.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }
}

/// How erasing stopped, said for the kernel log.
pub fn said(stop: &Stop) -> String {
    match stop {
        Stop::Refused(r) => format!("refused: {r:?}"),
        Stop::Closed(why) => format!("the data partition did not open: {why}"),
        Stop::Locked(users) => format!("the own files of users {users:?} are locked"),
        Stop::Failed(step, e) => format!("{step:?} failed: {e:#}"),
        Stop::Unready(e) => format!("not begun, nothing erased: {e:#}"),
        Stop::Unfinished(step, e) => format!("{step:?} failed with the reset begun, the phone left part erased: {e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skyward_crypto::fscrypt::{self, NAME_BYTES};
    use std::os::fd::AsRawFd;

    /// A folder for a test, in the folder the users' shared storage is in:
    /// on the data partition, and encrypted under no key of its own, so a
    /// folder in it takes a key the way each user's own folder there does.
    fn scratch(test: &str) -> PathBuf {
        let at = Path::new(data::SHARED_STORAGE).join(format!("skyward-wipe-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        fs::create_dir_all(&at).unwrap();
        at
    }

    /// Encrypt what `folder`, empty, comes to hold under the key the kernel
    /// names `key`, as a phone encrypts a user's own files: contents with
    /// AES-256-XTS, names with AES-256-CTS padded to 16 bytes.
    fn encrypt(folder: &Path, key: &[u8; NAME_BYTES]) {
        const SET_POLICY: u32 = 0x800c_6613;
        let mut policy = [0u8; 24];
        policy[..4].copy_from_slice(&[2, 1, 4, 2]);
        policy[8..].copy_from_slice(key);
        let dir = fs::File::open(folder).unwrap();
        let set = unsafe { libc::ioctl(dir.as_raw_fd(), SET_POLICY as libc::Ioctl, policy.as_ptr()) };
        assert_eq!(set, 0, "encrypt {}: {}", folder.display(), std::io::Error::last_os_error());
    }

    /// Take the key the kernel names `key` out of the filesystem `folder` is
    /// on, as a phone does when a user's own files lock again.
    fn remove_key(folder: &Path, key: &[u8; NAME_BYTES]) {
        const REMOVE_KEY: u32 = 0xc040_6618;
        const BY_IDENTIFIER: u32 = 2;
        let mut arg = [0u8; 64];
        arg[..4].copy_from_slice(&BY_IDENTIFIER.to_ne_bytes());
        arg[8..8 + NAME_BYTES].copy_from_slice(key);
        let dir = fs::File::open(folder).unwrap();
        let removed = unsafe { libc::ioctl(dir.as_raw_fd(), REMOVE_KEY as libc::Ioctl, arg.as_mut_ptr()) };
        assert_eq!(removed, 0, "remove the key: {}", std::io::Error::last_os_error());
        assert_eq!(&arg[40..44], &[0; 4], "no file kept the key in use");
    }

    /// The Galaxy S20 FE's own table, as the recovery carries it.
    const R8Q_TABLE: &str = include_str!("../../../devices/r8q.recovery.fstab");

    fn of_r8q(mount_point: &str) -> Entry {
        fstab::entries(R8Q_TABLE).into_iter().find(|e| e.mount_point == mount_point).unwrap()
    }

    #[test]
    fn a_factory_reset_makes_the_galaxy_s20_fes_data_partition_here_as_the_system_asks_one_made() {
        // Not formattable and encrypted whole, its key in /metadata: made
        // here as its table's f2fs, just as where the system asks for f2fs,
        // and its key goes with /metadata, made afresh after it.
        let (data, metadata) = (of_r8q(DATA), of_r8q(METADATA));
        assert!(data.extra("keydirectory").is_some_and(|dir| dir.starts_with("/metadata/")), "{data:?}");
        assert_eq!(reformat_of(&data, &metadata, None, true), Some(Some("f2fs".to_string())));
        assert_eq!(reformat_of(&data, &metadata, None, true), reformat_of(&data, &metadata, Some("f2fs".into()), true));
        assert_eq!(reformat_of(&data, &metadata, None, false), None, "refused, as before, where the configuration does not say");
        let plan = Plan { data, cache: None, metadata, reformat: Some("f2fs".into()), careful: true };
        assert_eq!(plan.steps(), [Step::Data, Step::Metadata], "/metadata is made afresh after the data partition");
    }

    #[test]
    fn a_data_partition_whose_key_a_factory_reset_leaves_behind_is_not_made_afresh() {
        let mut data = of_r8q(DATA);
        let mut metadata = of_r8q(METADATA);
        metadata.mount_point = "/metadata_other".into();
        assert_eq!(reformat_of(&data, &metadata, None, true), None, "its key is not where the reset makes a partition afresh");
        data.extras.retain(|e| !e.starts_with("keydirectory="));
        data.extras.push("metadata_encryption=aes-256-xts".into());
        assert_eq!(reformat_of(&data, &of_r8q(METADATA), None, true), None, "encrypted whole, its key's place not said");
        assert_eq!(reformat_of(&data, &of_r8q(METADATA), Some("ext4".into()), false), Some(Some("ext4".to_string())), "the system's own ask stands");
    }

    #[test]
    fn on_the_phone_what_a_user_keeps_under_a_key_that_is_gone_is_deleted_by_the_names_it_shows() {
        let root = scratch("locked");
        assert!(contents(&root.join("absent")).unwrap().is_empty(), "a folder that is not there holds nothing");
        let locked = root.join("locked");
        fs::create_dir(&locked).unwrap();
        let raw: Vec<u8> = (0..64u8).map(|b| b ^ std::process::id() as u8).collect();
        let key = fscrypt::add_key(&root, &raw, false).unwrap();
        encrypt(&locked, &key);
        fs::create_dir_all(locked.join("DCIM/Camera")).unwrap();
        fs::write(locked.join("DCIM/Camera/IMG_0001.jpg"), vec![7u8; 100_000]).unwrap();
        fs::write(locked.join("note.txt"), b"mine").unwrap();
        remove_key(&root, &key);
        let entries = contents(&locked).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(!entries.iter().any(|e| e.ends_with("note.txt") || e.ends_with("DCIM")), "without the key the names do not read: {entries:?}");
        let mut told = Vec::new();
        clear(&entries, &mut |e| {
            if let Event::Progress(done, total) = e {
                told.push((done, total));
            }
        })
        .unwrap();
        assert!(contents(&locked).unwrap().is_empty(), "all of it is gone, the folder staying");
        assert_eq!(told.last(), Some(&(4, 4)), "the folder, the one in it, and two files");
        fs::remove_dir_all(&root).unwrap();
    }

    /// The folders of users' apps' data and shared storage, made the way
    /// the system makes them, under `root`: the owner and user 10, each
    /// with an app that keeps files, caches and a folder in shared storage.
    fn users_at(root: &Path) -> Users {
        let users = Users {
            owner_apps: root.join("data"),
            apps: root.join("user"),
            apps_early: root.join("user_de"),
            storage: root.join("media"),
        };
        fs::create_dir_all(&users.owner_apps).unwrap();
        for user in [0, 10] {
            let app = users.apps(user).join("com.example.notes");
            let early = users.apps_early(user).join("com.example.notes");
            for folder in [app.join("cache/thumbnails"), app.join("code_cache"), app.join("databases"), early.join("cache"), early.join("files")] {
                fs::create_dir_all(folder).unwrap();
            }
            fs::write(app.join("databases/notes.db"), b"notes").unwrap();
            fs::write(app.join("cache/thumbnails/1.png"), b"png").unwrap();
            fs::write(app.join("code_cache/jit.bin"), b"jit").unwrap();
            fs::write(early.join("cache/early.tmp"), b"tmp").unwrap();
            fs::write(early.join("files/alarm"), b"7:00").unwrap();
            let shared = users.storage(user).join("Android/data/com.example.notes");
            fs::create_dir_all(shared.join("cache")).unwrap();
            fs::write(shared.join("cache/download.part"), b"part").unwrap();
            fs::write(shared.join("export.txt"), b"exported").unwrap();
            fs::create_dir_all(users.storage(user).join("Android/media/com.example.notes")).unwrap();
            fs::write(users.storage(user).join("Android/media/com.example.notes/voice.m4a"), b"voice").unwrap();
            fs::create_dir_all(users.storage(user).join("DCIM")).unwrap();
            fs::write(users.storage(user).join("DCIM/photo.jpg"), b"photo").unwrap();
            for (name, inode) in CACHE_INODES.iter().zip([app.join("cache"), app.join("code_cache")]) {
                let ino = fs::metadata(inode).unwrap().ino().to_ne_bytes();
                let (path, name) = (path_cstr(&app).unwrap(), cstr(name));
                assert_eq!(unsafe { libc::lsetxattr(path.as_ptr(), name.as_ptr(), ino.as_ptr().cast(), ino.len(), 0) }, 0);
            }
        }
        users
    }

    fn quiet(_: Event) {}

    #[test]
    fn on_the_phone_every_apps_caches_go_and_the_rest_of_its_data_stays() {
        let root = scratch("caches");
        let users = users_at(&root);
        assert_eq!(users.list().unwrap(), [0, 10]);
        assert_eq!(users.apps(0), root.join("data"), "the owner's apps are where the system has always kept them");
        clear(&users.app_caches().unwrap(), &mut quiet).unwrap();
        for user in [0, 10] {
            let app = users.apps(user).join("com.example.notes");
            let early = users.apps_early(user).join("com.example.notes");
            let shared = users.storage(user).join("Android/data/com.example.notes");
            for emptied in [app.join("cache"), app.join("code_cache"), early.join("cache"), shared.join("cache")] {
                assert!(contents(&emptied).unwrap().is_empty(), "{} is emptied", emptied.display());
            }
            for kept in [app.join("databases/notes.db"), early.join("files/alarm"), shared.join("export.txt")] {
                assert!(kept.exists(), "{} stays", kept.display());
            }
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn on_the_phone_every_apps_data_goes_and_the_users_own_files_stay() {
        let root = scratch("app-data");
        let users = users_at(&root);
        let (paths, own) = users.app_data().unwrap();
        clear(&paths, &mut quiet).unwrap();
        forget_cache_inodes(&own).unwrap();
        for user in [0, 10] {
            let app = users.apps(user).join("com.example.notes");
            let storage = users.storage(user);
            for emptied in [
                app.clone(),
                users.apps_early(user).join("com.example.notes"),
                storage.join("Android/data/com.example.notes"),
                storage.join("Android/media/com.example.notes"),
            ] {
                assert!(emptied.is_dir() && contents(&emptied).unwrap().is_empty(), "{} is emptied and stays", emptied.display());
            }
            assert!(storage.join("DCIM/photo.jpg").exists(), "the user's own files stay");
            for name in CACHE_INODES {
                let (path, name) = (path_cstr(&app).unwrap(), cstr(name));
                let mut buf = [0u8; 8];
                let read = unsafe { libc::lgetxattr(path.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
                assert_eq!(read, -1, "the note of a cache folder that went goes with it");
            }
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn on_the_phone_a_user_whose_key_is_out_is_locked() {
        let root = scratch("lock");
        let users = users_at(&root);
        let other = users.apps(10);
        fs::remove_dir_all(&other).unwrap();
        fs::create_dir(&other).unwrap();
        let raw: Vec<u8> = (0..64u8).map(|b| b.wrapping_mul(3) ^ std::process::id() as u8).collect();
        let key = fscrypt::add_key(&root, &raw, false).unwrap();
        encrypt(&other, &key);
        fs::create_dir(other.join("com.example.notes")).unwrap();
        assert!(users.locked().unwrap().is_empty(), "with the key in, every user reads");
        remove_key(&root, &key);
        assert_eq!(users.locked().unwrap(), [10], "the owner's folder is not encrypted here; user 10's key is out");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn on_the_phone_the_logs_take_in_each_users_bug_reports_and_the_phones_own() {
        let root = scratch("logs");
        let users = users_at(&root);
        let extra = [PathBuf::from("/data/vendor/diag")];
        let folders = users.logs(&extra).unwrap();
        assert_eq!(&folders[..LOGS.len()], LOGS.map(PathBuf::from));
        assert!(folders.contains(&users.apps_early(10).join(BUG_REPORTS)));
        assert_eq!(folders.last(), Some(&extra[0]));
        fs::remove_dir_all(&root).unwrap();
    }

    /// A cache partition on a loop device, made as ext4 and holding the
    /// recovery's logs as Android's own recovery leaves them among other
    /// files, unmounted, with its entry in the phone's table.
    struct Cache {
        root: PathBuf,
        device: String,
        entry: Entry,
        /// The device, held open so nothing lets it go before the test does.
        held: fs::File,
        /// The label the earlier log carries.
        labelled: Option<Vec<u8>>,
    }

    fn cache_with_logs(test: &str) -> Cache {
        let root = scratch(test);
        let image = root.join("cache.img");
        fs::File::create(&image).unwrap().set_len(128 << 20).unwrap();
        let out = std::process::Command::new("/system/bin/losetup").args(["-f", "--show"]).arg(&image).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let device = String::from_utf8(out.stdout).unwrap().trim().to_string();
        let held = fs::File::open(&device).unwrap();
        erase::make(Path::new(&device), "ext4", &[], false).unwrap();
        let at = root.join("mnt");
        fs::create_dir(&at).unwrap();
        let entry = Entry {
            device: device.clone(),
            mount_point: at.to_string_lossy().into_owned(),
            filesystem: "ext4".into(),
            options: Vec::new(),
            extras: Vec::new(),
        };
        mount::mount(Path::new(&device), &at, "ext4", &[]).unwrap();
        let logs = at.join(CACHE_LOGS);
        fs::create_dir(&logs).unwrap();
        fs::set_permissions(&logs, fs::Permissions::from_mode(0o770)).unwrap();
        std::os::unix::fs::chown(&logs, Some(1000), Some(2001)).unwrap();
        fs::write(logs.join("last_kmsg"), vec![b'k'; LOG_KEPT + 1000]).unwrap();
        fs::write(logs.join("last_log.1"), b"an earlier log").unwrap();
        fs::set_permissions(logs.join("last_log.1"), fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::chown(logs.join("last_log.1"), Some(1000), Some(2001)).unwrap();
        fs::write(logs.join("log"), b"this one").unwrap();
        fs::write(logs.join("command"), b"--wipe_data").unwrap();
        fs::write(at.join(skyward_install::unfinished::MARK), b"what=sideload").unwrap();
        let way_back = at.join(crate::kupdate::FOLDER);
        fs::create_dir(&way_back).unwrap();
        fs::write(way_back.join(crate::kupdate::BACKUP), vec![b'b'; LOG_KEPT + 1000]).unwrap();
        fs::write(way_back.join("pending"), b"release=4.19").unwrap();
        fs::write(at.join("stray"), b"cached").unwrap();
        let labelled = label(&logs.join("last_log.1")).unwrap();
        mount::umount(&at).unwrap();
        Cache { root, device, entry, held, labelled }
    }

    impl Cache {
        /// Check that the cache partition, made afresh as `filesystem`,
        /// holds the logs as they were and nothing else, and let it go.
        fn holds_the_logs_alone(self, filesystem: &str) {
            let at = PathBuf::from(&self.entry.mount_point);
            let logs = at.join(CACHE_LOGS);
            assert_eq!(skyward_block::probe::filesystem(Path::new(&self.device)).unwrap().as_deref(), Some(filesystem));
            mount::mount(Path::new(&self.device), &at, filesystem, &[]).unwrap();
            assert!(!at.join("stray").exists(), "the rest is gone");
            assert!(!logs.join("command").exists(), "only the logs are kept");
            assert_eq!(fs::read(logs.join("last_kmsg")).unwrap().len(), LOG_KEPT, "each up to the most kept");
            assert_eq!(fs::read(logs.join("last_log.1")).unwrap(), b"an earlier log");
            assert_eq!(fs::read(logs.join("log")).unwrap(), b"this one");
            assert_eq!(fs::read(at.join(skyward_install::unfinished::MARK)).unwrap(), b"what=sideload", "the mark of an install cut off is kept");
            let way_back = at.join(crate::kupdate::FOLDER);
            assert_eq!(fs::read(way_back.join(crate::kupdate::BACKUP)).unwrap().len(), LOG_KEPT + 1000, "a kernel's way back is kept whole");
            assert_eq!(fs::read(way_back.join("pending")).unwrap(), b"release=4.19");
            let earlier = fs::metadata(logs.join("last_log.1")).unwrap();
            assert_eq!((earlier.uid(), earlier.gid(), earlier.mode() & 0o7777), (1000, 2001, 0o640));
            let folder = fs::metadata(&logs).unwrap();
            assert_eq!((folder.uid(), folder.gid(), folder.mode() & 0o7777), (1000, 2001, 0o770));
            assert_eq!(label(&logs.join("last_log.1")).unwrap(), self.labelled, "with the label it had");
            mount::umount(&at).unwrap();
            drop(self.held);
            let detached = std::process::Command::new("/system/bin/losetup").args(["-d", &self.device]).status().unwrap();
            assert!(detached.success(), "let {} go", self.device);
            fs::remove_dir_all(&self.root).unwrap();
        }
    }

    #[test]
    fn on_the_phone_the_cache_partition_is_made_afresh_with_the_recoverys_logs_kept() {
        let cache = cache_with_logs("cache");
        remake_cache_keeping(&cache.entry, "ext4", true).unwrap();
        cache.holds_the_logs_alone("ext4");
    }

    #[test]
    fn on_the_phone_the_cache_partition_made_afresh_as_another_filesystem_keeps_the_logs() {
        let cache = cache_with_logs("cache-f2fs");
        remake_cache_keeping(&cache.entry, "f2fs", true).unwrap();
        cache.holds_the_logs_alone("f2fs");
    }

    #[test]
    fn on_the_phone_a_cache_partition_made_afresh_without_care_keeps_the_logs_alone() {
        let cache = cache_with_logs("cache-plain");
        remake_cache_keeping(&cache.entry, "ext4", false).unwrap();
        let at = PathBuf::from(&cache.entry.mount_point);
        mount::mount(Path::new(&cache.device), &at, "ext4", &[]).unwrap();
        assert!(!at.join(skyward_install::unfinished::MARK).exists() && !at.join(crate::kupdate::FOLDER).exists(), "as it always has");
        assert!(at.join(CACHE_LOGS).join("log").exists());
        mount::umount(&at).unwrap();
        drop(cache.held);
        let detached = std::process::Command::new("/system/bin/losetup").args(["-d", &cache.device]).status().unwrap();
        assert!(detached.success());
        fs::remove_dir_all(&cache.root).unwrap();
    }
}
