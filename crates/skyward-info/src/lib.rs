use anyhow::{anyhow, bail, Context, Result};
use skyward_config::DeviceConfig;
use skyward_sys::{prop, ToldOnce};
use skyward_vab::{Slot, SnapshotState};
use std::collections::HashMap;
use std::ffi::CStr;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

/// Version of this build, shown on the About page.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CPU: &str = "/sys/devices/system/cpu";
const POWER_SUPPLY: &str = "/sys/class/power_supply";
const SYS_BLOCK: &str = "/sys/class/block";

/// What the recovery shows about the device. A source that may legitimately
/// be absent (no battery driver loaded, build properties missing from the
/// recovery ramdisk) is an `Option`; a source that exists but cannot be read
/// or parsed is an error. The installed system's partitions are the one
/// source the recovery has to do without: where their build properties
/// cannot be read, the details are as where nothing is mounted, and the
/// log says why. The processor, the memory, the kernel and the storage are
/// read from the running phone, and are absent only in the details the
/// pages come up with where the phone's could not be read.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub model: String,
    pub codename: String,
    pub soc: Option<skyward_config::Names>,
    pub cpu: Option<Cpu>,
    /// `MemTotal` in KiB.
    pub ram_kib: Option<u64>,
    /// Panel resolution as width × height in pixels.
    pub panel: Option<(u32, u32)>,
    /// Marketed screen diagonal in inches.
    pub screen: Option<f32>,
    pub os_version: Option<String>,
    pub android: Option<String>,
    /// The locale the installed system is built to start in, such as
    /// `zh-CN`.
    pub locale: Option<String>,
    /// The time zone the installed system is built to start in, by its
    /// name in the tz database, such as `Asia/Shanghai`.
    pub time_zone: Option<String>,
    pub security_patch: Option<PatchLevel>,
    pub kernel: Option<String>,
    pub storage: Option<Storage>,
    pub battery: Option<Battery>,
    pub slot: Option<Slot>,
    pub snapshot: SnapshotState,
    pub boot: Boot,
}

impl DeviceInfo {
    /// What the phone's configuration alone tells of it, with `battery`
    /// for the battery: the details the pages come up with where the
    /// phone's could not be read, until a later reading brings them.
    pub fn of_config(cfg: &DeviceConfig, battery: Option<Battery>) -> DeviceInfo {
        let d = &cfg.display;
        DeviceInfo {
            model: cfg.device.model.clone(),
            codename: cfg.device.codename.clone(),
            soc: cfg.device.soc.clone(),
            cpu: None,
            ram_kib: None,
            panel: (d.width > 0 && d.height > 0).then_some((d.width, d.height)),
            screen: d.diagonal,
            os_version: None,
            android: None,
            locale: None,
            time_zone: None,
            security_patch: None,
            kernel: None,
            storage: None,
            battery,
            slot: None,
            snapshot: SnapshotState::None,
            boot: Boot { unlocked: None, verified: None },
        }
    }
}

/// `ro.build.version.security_patch`, a calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchLevel {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl FromStr for PatchLevel {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let parts: Vec<&str> = s.split('-').collect();
        let [y, m, d] = parts.as_slice() else { bail!("security patch {s:?} is not YYYY-MM-DD") };
        let level = PatchLevel { year: parse(y, "patch year")?, month: parse(m, "patch month")?, day: parse(d, "patch day")? };
        if !(1..=12).contains(&level.month) || !(1..=31).contains(&level.day) {
            bail!("security patch {s:?} is not a date");
        }
        Ok(level)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cpu {
    pub cores: u32,
    /// Highest `cpuinfo_max_freq` across cores in kHz; absent until the
    /// cpufreq driver is loaded.
    pub max_khz: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Storage {
    /// Size of the userdata partition in bytes.
    pub total: u64,
    /// Free bytes on /data, counted like `File.getFreeSpace()`, while /data
    /// is mounted.
    pub free: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charge {
    Charging,
    Discharging,
    NotCharging,
    Full,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    pub level: u8,
    pub charge: Charge,
    /// Tenths of a degree Celsius.
    pub temp: Option<i32>,
    /// Kernel `POWER_SUPPLY_HEALTH` text such as `Good`.
    pub health: Option<String>,
    pub cycles: Option<u32>,
    /// Design capacity in µAh.
    pub design: Option<u64>,
    /// Present full-charge capacity in µAh.
    pub full: Option<u64>,
    /// Voltage in µV.
    pub voltage: Option<u64>,
    /// A charger charging it quickly, as Xiaomi's Qualcomm phones tell
    /// beside their power supplies.
    pub quick: bool,
    /// A charger or a computer powers the phone, by cable or wirelessly: a
    /// power supply besides the battery is online.
    pub plugged: bool,
}

impl Battery {
    /// Whether it charges, or is full and topped up.
    pub fn charging(&self) -> bool {
        matches!(self.charge, Charge::Charging | Charge::Full)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boot {
    /// From `androidboot.vbmeta.device_state`.
    pub unlocked: Option<bool>,
    /// `androidboot.verifiedbootstate`: green, yellow, orange or red.
    pub verified: Option<String>,
}

/// The properties exported with the logs, of all the phone sets: how it
/// started, what it is and what is installed on it. None tells one phone
/// from the others of its model, as a serial number does.
pub const REPORTED_PROPS: [&str; 31] = [
    "ro.board.platform",
    "ro.boot.bootdevice",
    "ro.boot.bootreason",
    "ro.boot.dynamic_partitions",
    "ro.boot.flash.locked",
    "ro.boot.hardware.sku",
    "ro.boot.hwc",
    "ro.boot.hwlevel",
    "ro.boot.hwversion",
    "ro.boot.product.hardware.sku",
    "ro.boot.secureboot",
    "ro.boot.slot_suffix",
    "ro.boot.vbmeta.device_state",
    "ro.boot.verifiedbootstate",
    "ro.boot.veritymode",
    "ro.bootloader",
    "ro.bootmode",
    "ro.build.ab_update",
    "ro.build.fingerprint",
    "ro.build.type",
    "ro.build.version.incremental",
    "ro.build.version.release",
    "ro.build.version.sdk",
    "ro.build.version.security_patch",
    "ro.hardware",
    "ro.product.device",
    "ro.product.mod_device",
    "ro.product.model",
    "ro.product.name",
    "sys.usb.config",
    "sys.usb.state",
];

/// The properties init keeps the state of each service it runs in, which
/// are exported besides.
const SERVICES: &str = "init.svc.";

/// The properties exported with the logs as the phone has them set, in the
/// order of their names.
pub fn reported_props() -> Vec<(String, String)> {
    let mut set: Vec<(String, String)> = REPORTED_PROPS.iter().filter_map(|name| Some((name.to_string(), prop(name)?))).collect();
    set.extend(skyward_sys::props(SERVICES));
    set.sort();
    set
}

impl DeviceInfo {
    /// What a report of a fault is read with, as the text exported with the
    /// logs: the recovery's version and what is known of the phone, one to
    /// a line, then `props` as `getprop` prints them.
    pub fn report(&self, props: &[(String, String)]) -> String {
        let cpu = |c: Cpu| match c.max_khz {
            Some(khz) => format!("{} cores, up to {khz} kHz", c.cores),
            None => format!("{} cores", c.cores),
        };
        let storage = |s: Storage| match s.free {
            Some(free) => format!("{} bytes, {free} free", s.total),
            None => format!("{} bytes", s.total),
        };
        let facts = [
            ("model", Some(self.model.clone())),
            ("codename", Some(self.codename.clone())),
            ("soc", self.soc.as_ref().map(|soc| soc.en.clone())),
            ("cpu", self.cpu.map(cpu)),
            ("ram", self.ram_kib.map(|kib| format!("{kib} KiB"))),
            ("panel", self.panel.map(|(w, h)| format!("{w}x{h}"))),
            ("system", self.os_version.clone()),
            ("android", self.android.clone()),
            ("security patch", self.security_patch.map(|p| format!("{:04}-{:02}-{:02}", p.year, p.month, p.day))),
            ("kernel", self.kernel.clone()),
            ("storage", self.storage.map(storage)),
            ("battery", self.battery.as_ref().map(|b| format!("{}%, {:?}", b.level, b.charge))),
            ("slot", self.slot.map(|slot| slot.letter().to_string())),
            ("update", Some(format!("{:?}", self.snapshot))),
            ("bootloader", self.boot.unlocked.map(|unlocked| if unlocked { "unlocked" } else { "locked" }.to_string())),
            ("verified boot", self.boot.verified.clone()),
        ];
        let mut text = format!("Skyward {VERSION}\n");
        for (name, value) in facts {
            if let Some(value) = value {
                text.push_str(&format!("{name}: {value}\n"));
            }
        }
        if !props.is_empty() {
            text.push('\n');
        }
        for (name, value) in props {
            text.push_str(&format!("[{name}]: [{value}]\n"));
        }
        text
    }
}

/// Where the kernel shows what it kept in memory across the last restart,
/// once pstore is mounted there: its messages up to the restart, and what
/// it wrote as it stopped.
pub const PSTORE: &str = "/sys/fs/pstore";

/// The records the kernel kept across the last restart, as `folder` shows
/// them, in the order of their names; none where the kernel keeps none.
pub fn kept_records(folder: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("list {}", folder.display())),
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("list {}", folder.display()))?;
        let kind = entry.file_type().with_context(|| format!("look at {}", entry.path().display()))?;
        if kind.is_file() {
            records.push(entry.path());
        }
    }
    records.sort();
    Ok(records)
}

pub fn collect(cfg: &DeviceConfig) -> Result<DeviceInfo> {
    collect_with(cfg, battery_now()?)
}

/// The phone's details with `battery` for the battery, read apart: by one
/// who reads it oftener than the rest, or who goes on without it where it
/// cannot be read, as the pages do when they come up.
pub fn collect_with(cfg: &DeviceConfig, battery: Option<Battery>) -> Result<DeviceInfo> {
    let d = &cfg.display;
    let unlocked = match skyward_block::boot_param("androidboot.vbmeta.device_state")?.as_deref() {
        None => None,
        Some("locked") => Some(false),
        Some("unlocked") => Some(true),
        Some(other) => bail!("androidboot.vbmeta.device_state {other:?}"),
    };
    let system = SystemProps::current()?;
    Ok(DeviceInfo {
        // The system names the exact edition; the configured model covers a
        // system whose partitions are not mounted.
        model: system
            .get("ro.product.marketname")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| cfg.device.model.clone()),
        codename: cfg.device.codename.clone(),
        soc: cfg.device.soc.clone(),
        cpu: Some(cpu(Path::new(CPU))?),
        ram_kib: Some(mem_total(&read("/proc/meminfo")?)?),
        panel: (d.width > 0 && d.height > 0).then_some((d.width, d.height)),
        screen: d.diagonal,
        os_version: system.detect_os(&cfg.device.os_version_prop),
        android: system.get("ro.build.version.release"),
        locale: system.get("ro.product.locale"),
        time_zone: system.get(TIME_ZONE).filter(|zone| !zone.is_empty()),
        security_patch: system.get("ro.build.version.security_patch").map(|s| s.parse()).transpose()?,
        kernel: Some(kernel_release()?),
        storage: Some(storage()?),
        battery,
        slot: skyward_vab::current_slot()?,
        snapshot: skyward_vab::snapshot_state()?,
        boot: Boot { unlocked, verified: skyward_block::boot_param("androidboot.verifiedbootstate")? },
    })
}

/// The property Android keeps its time zone under, by the zone's name in
/// the tz database: the one a build starts in among its build properties,
/// and the one set since among the properties init keeps.
const TIME_ZONE: &str = "persist.sys.timezone";

/// Where init keeps the properties that last from one start to the next,
/// from the top of the data partition.
const KEPT_PROPS: &str = "property/persistent_properties";

/// init's `PersistentProperties` from persistent_properties.proto.
#[derive(Clone, PartialEq, prost::Message)]
struct KeptProps {
    #[prost(message, repeated, tag = "1")]
    properties: Vec<KeptProp>,
}

/// Its `PersistentPropertyRecord`.
#[derive(Clone, PartialEq, prost::Message)]
struct KeptProp {
    #[prost(string, optional, tag = "1")]
    name: Option<String>,
    #[prost(string, optional, tag = "2")]
    value: Option<String>,
}

/// The time zone the installed system is set to, by its name in the tz
/// database, as init keeps it in the data partition mounted at `data`. A
/// data partition made afresh keeps none until the system has started from
/// it.
pub fn kept_time_zone(data: &Path) -> Result<Option<String>> {
    use prost::Message;
    let path = data.join(KEPT_PROPS);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let kept = KeptProps::decode(bytes.as_slice()).with_context(|| format!("read {} as init's kept properties", path.display()))?;
    let zone = kept.properties.into_iter().find(|p| p.name.as_deref() == Some(TIME_ZONE)).and_then(|p| p.value);
    Ok(zone.filter(|zone| !zone.is_empty()))
}

/// Build properties of the system the About page describes.
enum SystemProps {
    /// Android is running and keeps them in its property area.
    Running,
    /// Recovery is running; they come from the build.prop files of the
    /// installed system's mounted partitions, none when nothing is mounted.
    Installed(HashMap<String, String>),
}

/// Why the installed system's properties could last not be read, as the
/// log was told: the details are collected again and again.
static PROPS_UNREAD: Mutex<ToldOnce> = Mutex::new(ToldOnce::new());

impl SystemProps {
    /// A recovery has to come up whatever state the installed system's
    /// partitions are in, so properties that cannot be read are none, as
    /// where nothing is mounted, and the log is told why.
    fn current() -> Result<SystemProps> {
        if !skyward_config::ramdisk::in_recovery() {
            return Ok(SystemProps::Running);
        }
        let read = match skyward_vab::current_slot()? {
            Some(slot) => installed_props(slot),
            None => Ok(HashMap::new()),
        };
        let why = read.as_ref().err().map(|e| format!("{e:#}"));
        if PROPS_UNREAD.lock().expect("nothing panics while it is held").untold(why.as_deref()) {
            skyward_sys::kmsg(&format!("the installed system's properties could not be read, and the phone's details go without them: {}", why.unwrap_or_default()))?;
        }
        Ok(SystemProps::Installed(read.unwrap_or_default()))
    }

    fn get(&self, name: &str) -> Option<String> {
        match self {
            SystemProps::Running => prop(name),
            SystemProps::Installed(props) => props.get(name).cloned(),
        }
    }

    fn detect_os(&self, configured: &str) -> Option<String> {
        detect_os_with(|name| self.get(name), configured)
    }
}

const CUSTOM_ROM_PROPS: &[(&str, &str)] = &[
    ("ro.lineage.version", "LineageOS"),
    ("ro.lineage.build.version", "LineageOS"),
    ("org.evolution.build_version", "Evolution X"),
    ("ro.evolution.version", "Evolution X"),
    ("org.pixelos.version", "PixelOS"),
    ("net.pixelos.version", "PixelOS"),
    ("ro.pixelos.version", "PixelOS"),
    ("ro.crdroid.version", "crDroid"),
    ("ro.pa.version", "Paranoid Android"),
    ("ro.aospa.version", "Paranoid Android"),
    ("ro.paranoid.version", "Paranoid Android"),
    ("ro.derpfest.version", "DerpFest"),
    ("org.elixir.version", "Project Elixir"),
    ("ro.elixir.version", "Project Elixir"),
    ("ro.matrixx.version", "Project Matrixx"),
    ("ro.rising.version", "RisingOS"),
    ("ro.yaap.version", "YAAP"),
    ("ro.arrow.version", "ArrowOS"),
    ("ro.statix.version", "StatiXOS"),
    ("ro.cherish.version", "CherishOS"),
    ("ro.superior.version", "SuperiorOS"),
    ("org.nameless.version", "Nameless"),
    ("ro.infinity.version", "Project Infinity X"),
    ("ro.afterlife.version", "AfterLife"),
    ("ro.voltage.version", "VoltageOS"),
    ("ro.alpha.version", "AlphaDroid"),
    ("ro.genesis.version", "GenesisOS"),
    ("ro.pixys.version", "PixysOS"),
    ("ro.stag.version", "StagOS"),
    ("ro.spark.version", "SparkOS"),
    ("ro.bliss.version", "BlissRoms"),
    ("ro.havoc.version", "Havoc-OS"),
    ("ro.aicp.version", "AICP"),
    ("ro.omni.version", "OmniROM"),
];

pub fn detect_os_version(props: &HashMap<String, String>, configured: &str) -> Option<String> {
    detect_os_with(|name| props.get(name).cloned(), configured)
}

fn detect_os_with(get_raw: impl Fn(&str) -> Option<String>, configured: &str) -> Option<String> {
    let get = |name: &str| get_raw(name).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if configured != "ro.build.display.id"
        && configured != "ro.build.nothing.version"
        && let Some(v) = get(configured)
    {
        return Some(v);
    }
    let prefix_with = |label: &str, v: &str| {
        if v.to_ascii_lowercase().starts_with(&label.to_ascii_lowercase()) {
            v.to_string()
        } else {
            format!("{label} {v}")
        }
    };
    if let Some(v) = get("ro.mi.os.version.incremental").or_else(|| get("ro.mi.os.version.name")) {
        return Some(format!("HyperOS {}", v.strip_prefix("OS").unwrap_or(&v)));
    }
    if let Some(v) = get("ro.miui.ui.version.name") {
        if let Some(inc) = get("ro.system.build.version.incremental").or_else(|| get("ro.build.version.incremental")) {
            return Some(prefix_with("MIUI", &inc));
        }
        return Some(format!("MIUI {}", v.strip_prefix('V').unwrap_or(&v)));
    }
    if let Some(v) = get("ro.oxygen.version") {
        return Some(prefix_with("OxygenOS", &v));
    }
    if let Some(v) = get("ro.build.display.ota").or_else(|| get("ro.oplus.version.my_manifest")) {
        if v.contains("OxygenOS") || v.contains("ColorOS") || v.contains("Realme") {
            return Some(v);
        }
        let brand = get("ro.product.system.brand").or_else(|| get("ro.product.brand")).unwrap_or_default();
        let label = if brand.eq_ignore_ascii_case("OnePlus") { "OxygenOS" } else { "ColorOS" };
        return Some(prefix_with(label, &v));
    }
    for (prop_name, label) in CUSTOM_ROM_PROPS {
        if let Some(v) = get(prop_name) {
            return Some(prefix_with(label, &v));
        }
    }
    for prop_name in ["ro.modversion", "ro.custom.version", "ro.rom.version"] {
        if let Some(v) = get(prop_name) {
            return Some(v);
        }
    }
    let is_nothing_system = get("ro.system.build.fingerprint")
        .or_else(|| get("ro.build.fingerprint"))
        .is_some_and(|fp| fp.starts_with("Nothing/"))
        && get("ro.build.flavor").is_none_or(|fl| fl.contains("Spacewar") || fl.contains("Nothing"));
    if is_nothing_system {
        if let Some(id) = get("ro.nothing.version.id") {
            return Some(prefix_with("Nothing OS", &id));
        }
        if let Some(v) = get("ro.build.nothing.version") {
            return Some(v);
        }
    }
    get("ro.build.display.id")
        .or_else(|| get(configured))
        .or_else(|| get("ro.system.build.version.incremental"))
        .or_else(|| get("ro.build.version.incremental"))
        .or_else(|| get("ro.build.nothing.version"))
}

/// The order init reads build.prop files in at boot; later files override
/// earlier ones.
const PROP_ORDER: [&str; 8] = ["system", "system_ext", "system_dlkm", "vendor", "vendor_dlkm", "odm_dlkm", "odm", "product"];

/// What init names the properties the bootloader passes.
const BOOT_PROPS: &str = "ro.boot.";

/// The installed system's build properties from its mounted partitions, in
/// init's order. Partitions init does not list, such as Xiaomi's mi_ext,
/// come after the ones it does. Init has the properties the bootloader
/// passes before it reads any of these, and a file may import another named
/// after them, as Xiaomi's odm imports what each hardware version sets; so
/// they come first here too, the same in a recovery as in the system.
pub fn installed_props(slot: Slot) -> Result<HashMap<String, String>> {
    let base = |m: &skyward_vab::Mounted| -> String {
        m.partition.strip_suffix(slot.suffix()).expect("mounted partitions carry the slot suffix").to_string()
    };
    let mut parts = skyward_vab::mounted_partitions(slot)?;
    parts.sort_by_key(|m| PROP_ORDER.iter().position(|b| *b == base(m)).unwrap_or(PROP_ORDER.len()));
    let mut props: HashMap<String, String> = skyward_sys::props(BOOT_PROPS).into_iter().collect();
    for m in &parts {
        let files: &[&str] = match base(m).as_str() {
            "system" => &[
                "system/build.prop",
                "system/system_ext/etc/build.prop",
                "system/product/etc/build.prop",
                "my_manifest/build.prop",
                "my_product/build.prop",
            ],
            "vendor" => &["default.prop", "build.prop"],
            _ => &["etc/build.prop", "build.prop"],
        };
        for f in files {
            let path = m.mount_point.join(f);
            match fs::metadata(&path) {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e).with_context(|| format!("stat {}", path.display())),
                Ok(_) => {}
            }
            rsproperties::load_properties_from_file(&path, None, "u:r:init:s0", &mut props)
                .with_context(|| format!("read {}", path.display()))?;
        }
    }
    Ok(props)
}

fn read(path: impl AsRef<Path>) -> Result<String> {
    let p = path.as_ref();
    Ok(fs::read_to_string(p).with_context(|| format!("read {}", p.display()))?.trim().to_string())
}

/// `None` when the file does not exist; any other failure is an error.
fn read_opt(path: impl AsRef<Path>) -> Result<Option<String>> {
    let p = path.as_ref();
    match fs::read_to_string(p) {
        Ok(s) => Ok(Some(s.trim().to_string())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {}", p.display())),
    }
}

fn parse<T: FromStr>(s: &str, what: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    s.parse().map_err(|e| anyhow!("{what}: {s:?}: {e}"))
}

fn parse_opt<T: FromStr>(path: impl AsRef<Path>, what: &str) -> Result<Option<T>>
where
    T::Err: std::fmt::Display,
{
    read_opt(path)?.map(|s| parse(&s, what)).transpose()
}

fn cpu(root: &Path) -> Result<Cpu> {
    let ids = cpulist(&read(root.join("possible"))?)?;
    let mut max_khz: Option<u32> = None;
    for id in &ids {
        let path = root.join(format!("cpu{id}/cpufreq/cpuinfo_max_freq"));
        if let Some(khz) = parse_opt::<u32>(&path, "cpuinfo_max_freq")? {
            max_khz = Some(max_khz.map_or(khz, |m| m.max(khz)));
        }
    }
    Ok(Cpu { cores: ids.len() as u32, max_khz })
}

/// Kernel cpulist syntax: comma-separated ids and inclusive ranges (`0-3,6`).
fn cpulist(s: &str) -> Result<Vec<u32>> {
    let mut ids = Vec::new();
    for part in s.split(',') {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (u32, u32) = (parse(a, "cpulist")?, parse(b, "cpulist")?);
                if a > b {
                    bail!("cpulist range {part:?} runs backwards");
                }
                ids.extend(a..=b);
            }
            None => ids.push(parse(part, "cpulist")?),
        }
    }
    Ok(ids)
}

fn mem_total(meminfo: &str) -> Result<u64> {
    let line = meminfo
        .lines()
        .find(|l| l.starts_with("MemTotal:"))
        .ok_or_else(|| anyhow!("MemTotal missing from /proc/meminfo"))?;
    let kib = line["MemTotal:".len()..]
        .trim()
        .strip_suffix("kB")
        .ok_or_else(|| anyhow!("MemTotal is not in kB: {line:?}"))?;
    parse(kib.trim(), "MemTotal")
}

fn kernel_release() -> Result<String> {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut u) } != 0 {
        return Err(std::io::Error::last_os_error()).context("uname");
    }
    let release = unsafe { CStr::from_ptr(u.release.as_ptr()) };
    Ok(release.to_str().context("kernel release is not UTF-8")?.to_string())
}

fn storage() -> Result<Storage> {
    let link = Path::new(skyward_block::BY_NAME).join("userdata");
    let dev = fs::canonicalize(&link).with_context(|| format!("resolve {}", link.display()))?;
    let name = dev.file_name().ok_or_else(|| anyhow!("{} has no device name", dev.display()))?;
    let sectors: u64 = parse(&read(Path::new(SYS_BLOCK).join(name).join("size"))?, "block size")?;
    let data = Path::new("/data");
    let free = if is_mountpoint(data)? { Some(skyward_block::mount::space(data).context("read the room in /data")?.free) } else { None };
    Ok(Storage { total: sectors * 512, free })
}

/// A directory is a mountpoint when it lives on a different filesystem from
/// its parent.
fn is_mountpoint(path: &Path) -> Result<bool> {
    let parent = path.parent().ok_or_else(|| anyhow!("{} has no parent", path.display()))?;
    let here = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    let up = fs::metadata(parent).with_context(|| format!("stat {}", parent.display()))?;
    Ok(here.dev() != up.dev())
}

/// The battery as it is now.
pub fn battery_now() -> Result<Option<Battery>> {
    battery(Path::new(POWER_SUPPLY))
}

/// The first power supply whose type is `Battery`; `None` while no fuel-gauge
/// driver is loaded.
fn battery(root: &Path) -> Result<Option<Battery>> {
    let entries = match fs::read_dir(root) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("read {}", root.display())),
    };
    let mut dirs: Vec<_> = entries.map(|e| e.map(|e| e.path())).collect::<Result<_, _>>()?;
    dirs.sort();
    let mut first = None;
    let mut plugged = false;
    for dir in dirs {
        match read_opt(dir.join("type"))?.as_deref() {
            Some("Battery") => {
                first.get_or_insert(dir);
            }
            Some(_) => plugged |= online(&dir)?,
            None => {}
        }
    }
    let Some(dir) = first else { return Ok(None) };
    let charge = match read(dir.join("status"))?.as_str() {
        "Charging" => Charge::Charging,
        "Discharging" => Charge::Discharging,
        "Not charging" => Charge::NotCharging,
        "Full" => Charge::Full,
        "Unknown" => Charge::Unknown,
        other => bail!("{}: status {other:?}", dir.display()),
    };
    Ok(Some(Battery {
        level: parse(&read(dir.join("capacity"))?, "capacity")?,
        charge,
        temp: parse_opt(dir.join("temp"), "temp")?,
        health: read_opt(dir.join("health"))?,
        cycles: parse_opt(dir.join("cycle_count"), "cycle_count")?,
        design: parse_opt(dir.join("charge_full_design"), "charge_full_design")?,
        full: parse_opt(dir.join("charge_full"), "charge_full")?,
        voltage: parse_opt(dir.join("voltage_now"), "voltage_now")?,
        // How quickly the charger charges: 0 normally, then fast, flash,
        // turbo and super, which the stock SystemUI all counts quick.
        quick: parse_opt::<u8>(root.with_file_name("qcom-battery").join("quick_charge_type"), "quick_charge_type")?.is_some_and(|k| (1..=4).contains(&k)),
        plugged,
    }))
}

/// Whether the power supply in `dir` says a charger or a computer is
/// attached to it.
fn online(dir: &Path) -> Result<bool> {
    let path = dir.join("online");
    said_online(fs::read_to_string(&path)).with_context(|| format!("read {}", path.display()))
}

/// What a power supply's `online` file says, as reading it went. A supply
/// without one has no say, and one whose driver cannot tell yet, as
/// Qualcomm's USB-C connector cannot early in a boot, answers "try again":
/// either is taken as offline, and the next reading asks again.
fn said_online(read: std::io::Result<String>) -> std::io::Result<bool> {
    match read {
        Ok(s) => Ok(s.trim() == "1"),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::WouldBlock) => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpulist_ranges_and_singles() {
        assert_eq!(cpulist("0-7").unwrap(), (0..8).collect::<Vec<_>>());
        assert_eq!(cpulist("0-3,6,8-9").unwrap(), vec![0, 1, 2, 3, 6, 8, 9]);
        assert_eq!(cpulist("0").unwrap(), vec![0]);
        assert!(cpulist("3-1").is_err());
        assert!(cpulist("").is_err());
    }

    #[test]
    fn a_report_tells_what_is_known_of_the_phone_and_then_the_properties() {
        let info = DeviceInfo {
            model: "Xiaomi 13 Ultra".into(),
            codename: "ishtar".into(),
            soc: None,
            cpu: Some(Cpu { cores: 8, max_khz: Some(3_187_200) }),
            ram_kib: Some(15_472_464),
            panel: Some((1440, 3200)),
            screen: Some(6.73),
            os_version: Some("OS3.0.305.0.WMACNXM".into()),
            android: Some("16".into()),
            locale: Some("zh-CN".into()),
            time_zone: Some("Asia/Shanghai".into()),
            security_patch: Some(PatchLevel { year: 2026, month: 4, day: 1 }),
            kernel: None,
            storage: Some(Storage { total: 494_384_795_648, free: None }),
            battery: None,
            slot: Some(Slot::B),
            snapshot: SnapshotState::Merging,
            boot: Boot { unlocked: Some(true), verified: Some("orange".into()) },
        };
        let props = [("init.svc.logd".to_string(), "running".to_string()), ("ro.bootmode".to_string(), "recovery".to_string())];
        let report = info.report(&props);
        let lines: Vec<&str> = report.lines().collect();
        assert_eq!(lines, [
            &format!("Skyward {VERSION}"),
            "model: Xiaomi 13 Ultra",
            "codename: ishtar",
            "cpu: 8 cores, up to 3187200 kHz",
            "ram: 15472464 KiB",
            "panel: 1440x3200",
            "system: OS3.0.305.0.WMACNXM",
            "android: 16",
            "security patch: 2026-04-01",
            "storage: 494384795648 bytes",
            "slot: B",
            "update: Merging",
            "bootloader: unlocked",
            "verified boot: orange",
            "",
            "[init.svc.logd]: [running]",
            "[ro.bootmode]: [recovery]",
        ]);
        assert!(!info.report(&[]).contains("\n\n"), "with no properties, the phone's details alone");
        let named: Vec<&str> = REPORTED_PROPS.into_iter().filter(|name| name.contains("serial")).collect();
        assert!(named.is_empty(), "no property that tells one phone from another is exported");
        assert!(REPORTED_PROPS.is_sorted(), "in the order they are exported in");
    }

    #[test]
    fn the_records_the_kernel_kept_are_the_files_its_folder_shows() {
        let at = tempfile::tempdir().unwrap();
        assert!(kept_records(&at.path().join("pstore")).unwrap().is_empty(), "a kernel that keeps none shows no folder");
        assert!(kept_records(at.path()).unwrap().is_empty(), "nothing kept across the last restart");
        fs::write(at.path().join("dmesg-ramoops-0"), b"Kernel panic").unwrap();
        fs::write(at.path().join("console-ramoops-0"), b"the messages up to the restart").unwrap();
        fs::create_dir(at.path().join("folder")).unwrap();
        let records = kept_records(at.path()).unwrap();
        assert_eq!(records, [at.path().join("console-ramoops-0"), at.path().join("dmesg-ramoops-0")]);
    }

    #[test]
    fn mem_total_from_meminfo() {
        // Values reported by a Xiaomi 17 Ultra.
        let text = "MemTotal:       15472464 kB\nMemFree:         2381608 kB\n";
        assert_eq!(mem_total(text).unwrap(), 15_472_464);
        assert!(mem_total("MemFree: 1 kB\n").is_err());
    }

    #[test]
    fn the_time_zone_the_system_is_set_to_is_read_from_what_init_keeps() {
        use prost::Message;
        let record = |name: &str, value: &str| KeptProp { name: Some(name.into()), value: Some(value.into()) };
        let data = tempfile::tempdir().unwrap();
        assert_eq!(kept_time_zone(data.path()).unwrap(), None, "a data partition made afresh");
        let file = data.path().join(KEPT_PROPS);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let kept = KeptProps { properties: vec![record("persist.sys.locale", "tr-TR"), record(TIME_ZONE, "Europe/Istanbul"), record("persist.sys.timezone_confidence", "100")] };
        fs::write(&file, kept.encode_to_vec()).unwrap();
        assert_eq!(kept_time_zone(data.path()).unwrap().as_deref(), Some("Europe/Istanbul"));
        fs::write(&file, KeptProps { properties: vec![record("persist.sys.locale", "tr-TR"), record(TIME_ZONE, "")] }.encode_to_vec()).unwrap();
        assert_eq!(kept_time_zone(data.path()).unwrap(), None, "a system that has set none");
        fs::write(&file, [0xff, 0xff, 0xff]).unwrap();
        assert!(kept_time_zone(data.path()).is_err(), "a file that is not init's");
    }

    #[test]
    fn patch_level_parses_dates_only() {
        let p: PatchLevel = "2026-10-01".parse().unwrap();
        assert_eq!(p, PatchLevel { year: 2026, month: 10, day: 1 });
        assert!("2026-13-01".parse::<PatchLevel>().is_err());
        assert!("2026-10".parse::<PatchLevel>().is_err());
        assert!("October 2026".parse::<PatchLevel>().is_err());
    }

    #[test]
    fn kernel_release_is_readable() {
        assert!(!kernel_release().unwrap().is_empty());
    }

    #[test]
    fn a_battery_charged_quickly_says_so_beside_the_power_supplies() {
        // The 17 Ultra's in the recovery, on a charger it charges slowly on.
        let class = tempfile::tempdir().unwrap();
        let supplies = class.path().join("power_supply");
        let bat = supplies.join("battery");
        fs::create_dir_all(&bat).unwrap();
        for (name, value) in [("type", "Battery"), ("status", "Charging"), ("capacity", "96"), ("temp", "377")] {
            fs::write(bat.join(name), format!("{value}\n")).unwrap();
        }
        let b = battery(&supplies).unwrap().expect("a battery");
        assert_eq!((b.level, b.temp, b.quick), (96, Some(377), false), "a phone that does not tell charges as it may");
        let qcom = class.path().join("qcom-battery");
        fs::create_dir_all(&qcom).unwrap();
        fs::write(qcom.join("quick_charge_type"), "0\n").unwrap();
        assert!(!battery(&supplies).unwrap().expect("a battery").quick);
        fs::write(qcom.join("quick_charge_type"), "3\n").unwrap();
        assert!(battery(&supplies).unwrap().expect("a battery").quick, "turbo charging is quick");
    }

    #[test]
    fn the_phone_is_plugged_in_while_a_power_supply_besides_the_battery_is_online() {
        // The 13 Ultra's power supplies in the recovery.
        let class = tempfile::tempdir().unwrap();
        let supplies = class.path().join("power_supply");
        let supply = |name: &str, files: &[(&str, &str)]| {
            let dir = supplies.join(name);
            fs::create_dir_all(&dir).unwrap();
            for (file, value) in files {
                fs::write(dir.join(file), format!("{value}\n")).unwrap();
            }
        };
        supply("battery", &[("type", "Battery"), ("status", "Discharging"), ("capacity", "80")]);
        supply("usb", &[("type", "USB"), ("online", "0")]);
        supply("wireless", &[("type", "Wireless"), ("online", "0")]);
        supply("ucsi-source-psy-soc:qcom,pmic_glink:qcom,ucsi1", &[("type", "USB"), ("online", "0")]);
        assert!(!battery(&supplies).unwrap().expect("a battery").plugged, "on its battery alone");
        supply("usb", &[("type", "USB_PD"), ("online", "1")]);
        supply("ucsi-source-psy-soc:qcom,pmic_glink:qcom,ucsi1", &[("online", "1")]);
        assert!(battery(&supplies).unwrap().expect("a battery").plugged, "on a charger's cable");
        supply("usb", &[("type", "USB"), ("online", "0")]);
        supply("ucsi-source-psy-soc:qcom,pmic_glink:qcom,ucsi1", &[("online", "0")]);
        supply("wireless", &[("online", "1")]);
        assert!(battery(&supplies).unwrap().expect("a battery").plugged, "on a wireless charger");
    }

    #[test]
    fn a_power_supply_that_cannot_tell_yet_is_taken_as_offline() {
        use std::io::Error;
        assert!(said_online(Ok("1\n".into())).unwrap());
        assert!(!said_online(Ok("0\n".into())).unwrap());
        assert!(!said_online(Err(Error::from(ErrorKind::WouldBlock))).unwrap(), "Qualcomm's USB-C connector early in a boot");
        assert!(!said_online(Err(Error::from(ErrorKind::NotFound))).unwrap(), "a supply without the file");
        assert!(said_online(Err(Error::from(ErrorKind::PermissionDenied))).is_err(), "anything else is an error");
    }
}
