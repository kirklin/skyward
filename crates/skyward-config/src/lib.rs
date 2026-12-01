use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

/// Recovery ramdisk files Skyward reads, adds or changes, as archive paths
/// (they sit under `/` once the kernel unpacks the ramdisk).
pub mod ramdisk {
    /// The device configuration, copied from `devices/<codename>.toml`.
    pub const CONFIG: &str = "skyward/device.toml";
    /// The UI typeface.
    pub const FONT: &str = "skyward/MiSansVF.ttf";
    /// The terminal's monospaced typeface.
    pub const MONO: &str = "skyward/KirkMono-Regular.ttf";
    /// The monospaced typeface's licence, which travels with every copy of
    /// it.
    pub const MONO_LICENSE: &str = "skyward/KirkMono-OFL.txt";
    /// The recovery service binary init starts.
    pub const RECOVERY: &str = "system/bin/recovery";
    /// The first program of a system installed beside the installed one,
    /// which Skyward puts in that system's init_boot image: linked
    /// statically, since it runs before any system's libraries are there.
    pub const SYSTEM_INIT: &str = "skyward/system-init";
    /// The commands install scripts written for other recoveries run that
    /// Skyward answers itself: 7za, avbctl, resetprop and zstd, which a
    /// stock recovery does not carry, and unzip, whose stock version holds
    /// all that `-p` takes out in memory. Each is a link to the recovery
    /// service binary beside it, which runs the command it is started as.
    pub const COMMANDS: [&str; 5] =
        ["system/bin/7za", "system/bin/avbctl", "system/bin/resetprop", "system/bin/unzip", "system/bin/zstd"];
    /// The first property file init loads in recovery mode.
    pub const PROP_DEFAULT: &str = "prop.default";
    /// The scheduling profiles libprocessgroup reads.
    pub const TASK_PROFILES: &str = "system/etc/task_profiles.json";
    /// The init rules that set up file transfer's USB function.
    pub const MTP_RC: &str = "system/etc/init/skyward-mtp.rc";

    /// Whether the running root is Skyward's recovery ramdisk.
    pub fn in_recovery() -> bool {
        std::path::Path::new("/").join(CONFIG).exists()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceConfig {
    pub device: Device,
    #[serde(default)]
    pub display: Display,
    #[serde(default)]
    pub modules: Modules,
    #[serde(default)]
    pub touch: Touch,
    #[serde(default)]
    pub partitions: Partitions,
    /// Where the firmware the phone's drivers ask for is, on phones whose
    /// recovery leaves it out of their reach.
    #[serde(default)]
    pub firmware: Option<FirmwarePartition>,
    #[serde(default, rename = "service")]
    pub services: Vec<Service>,
    /// The vibration motor's click, on phones that have one.
    #[serde(default)]
    pub haptics: Option<Haptics>,
    /// The panel's own doze, on phones whose display driver offers one: what
    /// keeps a little on the glass with the backlight out.
    #[serde(default)]
    pub aod: Option<Aod>,
    /// The recovery's own logd, on phones whose recovery leaves out
    /// libraries it needs.
    #[serde(default)]
    pub logd: Option<Logd>,
    /// Files the phone's own init hands to an account as it boots, before
    /// the programs that open them start; a recovery runs none of init's
    /// boot actions.
    #[serde(default)]
    pub owners: Vec<Owners>,
    #[serde(default)]
    pub wipe: Wipe,
    #[serde(default)]
    pub backup: Backup,
    /// The phone's WLAN, on phones whose driver the recovery brings up.
    #[serde(default)]
    pub wlan: Option<Wlan>,
    /// Where the phone maker answers which system is the newest, on phones
    /// whose server the recovery knows.
    #[serde(default)]
    pub update: Option<Update>,
    /// The stock build the recovery is made on.
    #[serde(default)]
    pub stock: Option<Stock>,
}

/// The stock build a recovery is made on: the phone maker's full update
/// package of it, whose recovery partition the recovery is built on top
/// of, and that partition as it should come out of the package.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Stock {
    /// The build's version, such as OS4.0.4.0.XPACNXM.
    pub version: String,
    /// Where the package is downloaded from, over HTTPS.
    pub package: String,
    /// The recovery partition's SHA-256, in lowercase hex.
    pub recovery: String,
}

/// What brings the phone's WLAN up inside a recovery, which loads none of
/// it: the driver, what it reads as it starts, and the phone's own
/// wpa_supplicant, which joins networks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Wlan {
    /// The driver's kernel modules; what they depend on loads first.
    pub modules: Vec<String>,
    /// What is written once they are in, each value to its file, such as
    /// what tells a platform driver it may start the chip.
    #[serde(default)]
    pub writes: Vec<Write>,
    /// What is written when the WLAN is put away, each value to its file:
    /// the switch above set back, so that the driver stops the chip rather
    /// than leaving it running for whatever the phone boots next.
    #[serde(default)]
    pub release: Vec<Write>,
    /// Files the driver asks the kernel's firmware loader for that are not
    /// where the loader looks in a recovery.
    #[serde(default)]
    pub firmware: Vec<Firmware>,
    /// The network interface the driver makes.
    pub interface: String,
    /// The phone's own wpa_supplicant.
    pub supplicant: String,
    /// Directories for its LD_LIBRARY_PATH, searched in order and before
    /// the libraries of the vendor interface the phone was built against.
    #[serde(default)]
    pub libraries: Vec<String>,
    /// The service it registers with the service directory as it starts,
    /// which the directory takes only from a program the running system
    /// describes.
    pub service: String,
    /// The page the stock system asks over plain HTTP to tell whether a
    /// network reaches the internet, which answers 204 with nothing.
    pub probe: String,
}

/// A value written to a file, such as a switch in sysfs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Write {
    pub path: String,
    pub value: String,
}

/// The partition holding the firmware images of a phone's processors and
/// radios, which their drivers ask the kernel's firmware loader for, and of
/// the apps its secure world runs. It is mounted where and as the phone's
/// own table mounts it, and shown as well at the folder whose image folder
/// the recovery's own ueventd looks in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FirmwarePartition {
    /// The partition's name, without the slot it is of.
    pub partition: String,
}

/// A file a driver asks the firmware loader for, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Firmware {
    /// The name the driver asks for, from the top of the loader's folders.
    pub name: String,
    /// Where the file is: a path in the running recovery, or from the top
    /// of `partition`.
    pub path: String,
    /// A partition the recovery does not keep mounted, which is mounted
    /// read-only while the file is read.
    #[serde(default)]
    pub partition: Option<String>,
    /// Whether the phone may be without the file, as it is without the
    /// MAC address until its own system has written one into the folder
    /// its init makes for it: the driver then starts without the file, as
    /// it does in the phone's own system. Any other failure to read it
    /// still ends bringing the WLAN up.
    #[serde(default)]
    pub optional: bool,
}

/// The phone maker's update server, which the stock updater asks about the
/// installed system.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Update {
    /// Where the questions are sent.
    pub server: String,
}

/// What a backup takes in and leaves out beyond what every Android phone
/// keeps the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Backup {
    /// The partitions that keep the baseband's settings, with the phone's
    /// own identity, and the sensors' calibration.
    #[serde(default)]
    pub efs: Vec<String>,
    /// Folders in the data partition, from its top, that the phone's own
    /// secure world keeps in step with itself, as its own storage and the
    /// fingerprint templates: an older copy written back would not open.
    /// A `*` stands for any one name.
    #[serde(default)]
    pub data_skipped: Vec<String>,
}

/// What erasing on the wipe page takes in beyond the places every Android
/// phone keeps the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Wipe {
    /// Folders in the data partition where the phone's own programs keep
    /// their logs and dumps: their files go with the logs and crash
    /// records, the folders staying.
    #[serde(default)]
    pub logs: Vec<String>,
}

/// The data partition, which the folders erasing takes in are in.
const DATA: &str = "/data";

/// The vibration motor, played through the kernel's force-feedback events:
/// its click, a waveform its driver keeps or one made from samples at the
/// motor's resonant frequency, which the driver plays as they are given,
/// and the ticks of the screen going off by the power key, made too.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Haptics {
    /// The driver's number for a click waveform it keeps, on phones whose
    /// driver plays the waveforms it keeps.
    #[serde(default)]
    pub click: Option<i16>,
    /// The file the driver says the motor's resonant frequency in, in
    /// The file the motor's driver says its resonant frequency in, in
    /// tenths of a hertz whatever its label, on phones whose click is made
    /// for the motor's own frequency. A driver that says it nowhere, as
    /// Cirrus Logic's CS40L26 does not, takes a click made at the nominal
    /// frequency instead, which is why this may be left out.
    #[serde(default)]
    pub resonance: Option<String>,
    /// The kernel modules the motor's driver is in, which the recovery loads
    /// as it brings the motor up: a motor whose driver the phone's own
    /// recovery leaves out makes no force-feedback device until it is.
    #[serde(default)]
    pub modules: Vec<String>,
    /// Firmware files the driver asks the kernel's loader for, which the
    /// phone's own recovery keeps out of its reach: a motor driver that ends
    /// its probe for want of one makes no force-feedback device either.
    #[serde(default)]
    pub firmware: Vec<Firmware>,
    pub strength: Strength,
    /// Whether the strength goes into the samples made, each made that
    /// share of itself and played at the driver's full magnitude, on
    /// phones whose driver plays samples at only two strengths whatever
    /// magnitude between none and the full one it is given.
    #[serde(default)]
    pub scale_samples: bool,
}

/// The panel's own doze: what the display driver is told to keep a little of
/// the panel alight with the backlight out, as the stock system keeps its
/// always-on display on these phones. The driver is Xiaomi's `mi_disp`, which
/// lives inside `msm_drm` — the same module that drives the pages.
///
/// A panel is put into its doze by sending it one of its own command sets and
/// taken out of it by sending others, through the node the driver writes a
/// set's number to; the panel stays dark to the rest of the system either
/// way, its backlight at 0. What glows is decided by the frame, not by the
/// light: an OLED lights the subpixels the framebuffer lights, so the pages
/// draw black but for the clock.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Aod {
    /// The display driver's folder for the panel: it holds the node that
    /// lists the driver's features, and one node per feature.
    #[serde(default = "default_aod_dir")]
    pub dir: String,
    /// The node a command set's number is written to, which has the driver
    /// send that set to the panel.
    #[serde(default = "default_aod_node")]
    pub node: String,
    /// The driver's features written as the panel goes into its doze, each by
    /// the number `disp_param` gives it: a feature the driver does not list
    /// is left alone rather than written blind.
    #[serde(default)]
    pub enter: Vec<Feature>,
    /// The command sets sent as it goes in, by the number the node's own
    /// listing gives each.
    #[serde(default)]
    pub enter_cmds: Vec<u32>,
    /// The features written as it comes back out.
    #[serde(default)]
    pub leave: Vec<Feature>,
    /// The command sets sent as it comes back out.
    #[serde(default)]
    pub leave_cmds: Vec<u32>,
}

/// One of the display driver's features, as `disp_param` lists it: the number
/// it gives the feature in brackets after its name, and the value to write.
/// The driver's own folder carries a node for each feature it lets be
/// written, named as the listing names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Feature {
    /// The number in brackets after the feature's name: `doze_brightness` is
    /// `[03]`, `apl_dimming` is `[36]`. The driver counts them in hex.
    pub id: u32,
    /// What is written to the feature's node, as text.
    pub value: String,
}

fn default_aod_dir() -> String {
    "/sys/class/mi_display/disp-DSI-0".into()
}

fn default_aod_node() -> String {
    "/proc/mi_display/tx_cmd_set_prim".into()
}

/// How strongly the click plays, each as a share of the most its waveform
/// drives the motor with. The strength slider goes from the lightest to the
/// strongest, each step the same share of the throw rather than the same
/// factor, which is what a finger reads as a heavier click.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Strength {
    pub lightest: f32,
    pub strongest: f32,
}

/// What the recovery's own logd, which keeps what programs log for
/// logcat, needs from the installed system before it can start.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Logd {
    /// Libraries of the installed system it loads that the recovery's own
    /// library folder lacks, put there before it is started.
    pub libraries: Vec<String>,
}

/// Files the phone's own init hands to one account as it boots, each given
/// the same mode, as a run of its chown and chmod lines does: device nodes,
/// and the kernel's switches that the phone's own programs open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Owners {
    pub user: String,
    pub group: String,
    /// The mode init's chmod lines give them, written as an octal number.
    pub mode: u32,
    pub paths: Vec<String>,
}

/// A name as each language the pages speak writes it: Chinese in
/// simplified and in traditional characters, and English.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Names {
    pub hans: String,
    pub hant: String,
    pub en: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Device {
    pub codename: String,
    #[serde(default)]
    pub brand: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_true")]
    pub ab: bool,
    /// SoC marketing name shown on the About page.
    #[serde(default)]
    pub soc: Option<Names>,
    /// System property that carries the vendor OS version.
    #[serde(default = "default_os_version_prop")]
    pub os_version_prop: String,
    /// Start the credential service, the secure element's HAL and the
    /// weaver as root rather than as the user their scripts name: on a phone
    /// whose QSEECom and secure element nodes are root's alone, the scripts'
    /// `system` makes every call come back as though the secure world had
    /// taken the credential and written no note. Nothing asks for it unless
    /// the phone's build is known to need it.
    #[serde(default)]
    pub root_key_services: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Display {
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub density: u32,
    /// Marketed screen diagonal in inches.
    #[serde(default)]
    pub diagonal: Option<f32>,
    /// How round the screen's corners are, as a radius in pixels; a page
    /// sliding over another rounds its leading corners to it.
    #[serde(default)]
    pub corner_radius: u32,
    /// Whether the panel is switched to its fastest refresh once it is up.
    ///
    /// Off unless a phone asks for it. A recovery's pages are mostly still,
    /// and 60 Hz draws the moving ones quite well enough; the switch to the
    /// faster mode is a modeset the panel and the display controller both pay
    /// for, in power and in the frames it takes to settle. A phone whose
    /// panel is its own thing to drive, and whose config says so, still gets
    /// it.
    #[serde(default)]
    pub fastest_refresh: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Modules {
    /// Partitions the phone keeps its kernel modules on, searched in order.
    #[serde(default = "default_module_sources")]
    pub sources: Vec<String>,
    /// Modules the recovery loads at startup that first-stage init leaves
    /// out, such as the touchscreen driver. Dependencies come from the
    /// source's modules.dep and load first.
    #[serde(default)]
    pub load: Vec<String>,
}

impl Default for Modules {
    fn default() -> Self {
        Self { sources: default_module_sources(), load: Vec::new() }
    }
}

/// The touchscreen, on phones whose touch controller is to be told
/// something before a recovery can read touches from it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Touch {
    /// What is written once the touchscreen's input device has appeared,
    /// each value to its file: the driver makes that device as the last
    /// step of starting the controller.
    #[serde(default)]
    pub writes: Vec<Write>,
    /// Whether two taps on the dark panel light it, as the phone's own
    /// system's double tap does. A phone whose panel goes dark but whose
    /// controller keeps reporting taps is one this is worth setting on: the
    /// recovery then keeps the phone awake while the panel is off, since a
    /// suspended phone is one the touchscreen cannot report a tap to.
    #[serde(default)]
    pub double_tap: bool,
}

/// Partitions as the phone itself mounts them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Partitions {
    /// Partitions the phone's own programs and drivers use where its own
    /// table mounts them, mounted there as that table says before any of
    /// them starts.
    #[serde(default)]
    pub mounted: Vec<String>,
}

/// A program from the phone's own partitions that the recovery keeps
/// running, such as the touch processing of a panel that hands raw frames
/// to the host.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Service {
    pub path: String,
    /// What the program is given after its own path, as init gives a
    /// service the words after its path.
    #[serde(default)]
    pub args: Vec<String>,
    /// Directories for LD_LIBRARY_PATH, searched in order.
    #[serde(default)]
    pub libraries: Vec<String>,
    /// The program runs once, to its end, as a service of init's marked
    /// oneshot does: it is not started again, the programs after it start
    /// once it has ended, and it has to end well.
    #[serde(default)]
    pub oneshot: bool,
    /// A property the program sets once it is ready for the rest. Programs
    /// are started in the order they are written, and one that says it has
    /// something to wait for holds up the ones after it.
    #[serde(default)]
    pub ready_property: Option<String>,
    /// A service the program registers with the phone's service directory
    /// once it is ready.
    #[serde(default)]
    pub ready_service: Option<String>,
    /// Services the program registers besides that one, which the
    /// directory takes only when they are described to it as well.
    #[serde(default)]
    pub registers: Vec<String>,
    /// The file that describes what the program registers, where the phone
    /// keeps that file apart from its other descriptions, as one its init
    /// puts in place of another on some builds of the hardware.
    #[serde(default)]
    pub description: Option<String>,
    /// A service the program registers with the other directory, the one
    /// the phone's hardware services of the older kind use. It is written
    /// as the interface and then which of them it is.
    #[serde(default)]
    pub ready_hardware_service: Option<String>,
    /// Where one model's hardware comes in more than one build, the
    /// installed system's own properties say which build it is: the program
    /// runs only where the property has this value.
    #[serde(default)]
    pub when: Option<Property>,
    /// The user the program runs as, as the phone's own init runs it, by
    /// the name Android gives the account; root where none is given. What
    /// the program makes in the data partition is then that user's, as it
    /// is when the phone runs it, and the phone's own copy of the program
    /// can still read and remove it.
    #[serde(default)]
    pub user: Option<String>,
    /// Its group and then the others it is in, as init's group line names
    /// them.
    #[serde(default)]
    pub groups: Vec<String>,
    /// What it may do of what only root may, as init's capabilities line
    /// names it: it keeps these alone, through its change of user.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Listening sockets init would make for the program and pass in
    /// ANDROID_SOCKET_<name>. A program that opens its listener by that name
    /// cannot start without it, as Qualcomm's hlosminkdaemon does.
    #[serde(default)]
    pub sockets: Vec<InitSocket>,
}

/// A listening socket a phone's own init passes to a service. `kind` is
/// "stream", "dgram" or "seqpacket", as in an init socket line.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InitSocket {
    pub name: String,
    pub kind: String,
    pub mode: u32,
    pub user: String,
    pub group: String,
}

/// The kernel's capabilities, by the names init's capabilities lines give
/// them, in the order the kernel numbers them.
const CAPABILITIES: [&str; 41] = [
    "CHOWN",
    "DAC_OVERRIDE",
    "DAC_READ_SEARCH",
    "FOWNER",
    "FSETID",
    "KILL",
    "SETGID",
    "SETUID",
    "SETPCAP",
    "LINUX_IMMUTABLE",
    "NET_BIND_SERVICE",
    "NET_BROADCAST",
    "NET_ADMIN",
    "NET_RAW",
    "IPC_LOCK",
    "IPC_OWNER",
    "SYS_MODULE",
    "SYS_RAWIO",
    "SYS_CHROOT",
    "SYS_PTRACE",
    "SYS_PACCT",
    "SYS_ADMIN",
    "SYS_BOOT",
    "SYS_NICE",
    "SYS_RESOURCE",
    "SYS_TIME",
    "SYS_TTY_CONFIG",
    "MKNOD",
    "LEASE",
    "AUDIT_WRITE",
    "AUDIT_CONTROL",
    "SETFCAP",
    "MAC_OVERRIDE",
    "MAC_ADMIN",
    "SYSLOG",
    "WAKE_ALARM",
    "BLOCK_SUSPEND",
    "AUDIT_READ",
    "PERFMON",
    "BPF",
    "CHECKPOINT_RESTORE",
];

/// The kernel's number for a capability, by the name init's capabilities
/// line gives it.
pub fn capability(name: &str) -> Option<u32> {
    CAPABILITIES.iter().position(|c| *c == name).map(|n| n as u32)
}

/// A property of the installed system, and a value it may have.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Property {
    pub property: String,
    pub value: String,
}

impl Service {
    /// Whether the program, or a directory it loads libraries from, is
    /// under `dir`: without what is mounted there it cannot start again.
    pub fn uses(&self, dir: &Path) -> bool {
        Path::new(&self.path).starts_with(dir) || self.libraries.iter().any(|l| Path::new(l).starts_with(dir))
    }

    /// Whether the program is this phone's to run, by the installed
    /// system's own properties.
    pub fn runs_on(&self, props: &HashMap<String, String>) -> bool {
        self.when.as_ref().is_none_or(|p| props.get(&p.property) == Some(&p.value))
    }
}

fn default_true() -> bool {
    true
}

fn default_os_version_prop() -> String {
    "ro.build.display.id".into()
}

fn default_module_sources() -> Vec<String> {
    vec!["vendor_boot".into(), "vendor_dlkm".into(), "vendor".into()]
}

/// The phone a device configuration is for, read on its own: the
/// configuration a newer build of Skyward carries may hold what this build
/// does not read.
pub fn codename(text: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Named {
        device: NamedDevice,
    }
    #[derive(Deserialize)]
    struct NamedDevice {
        codename: String,
    }
    let named: Named = toml::from_str(text).context("parse device config")?;
    Ok(named.device.codename)
}

impl DeviceConfig {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let p = path.as_ref();
        let text = std::fs::read_to_string(p)
            .with_context(|| format!("read config {}", p.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let cfg: DeviceConfig = toml::from_str(text).context("parse device config")?;
        for log in &cfg.wipe.logs {
            let path = Path::new(log);
            let plain = path.components().all(|c| matches!(c, std::path::Component::RootDir | std::path::Component::Normal(_)));
            ensure!(
                path.has_root() && plain && path.starts_with(DATA) && path != Path::new(DATA),
                "[wipe] logs: {log} is not a folder inside {DATA}"
            );
        }
        for name in &cfg.backup.efs {
            ensure!(!name.is_empty() && !name.contains('/'), "[backup] efs: {name} is not a partition's name");
        }
        if let Some(firmware) = &cfg.firmware {
            let name = &firmware.partition;
            ensure!(!name.is_empty() && !name.contains('/'), "[firmware] partition: {name} is not a partition's name");
        }
        for name in &cfg.partitions.mounted {
            ensure!(!name.is_empty() && !name.contains('/'), "[partitions] mounted: {name} is not a partition's name");
        }
        for s in cfg.services.iter().filter(|s| s.oneshot) {
            let waits = s.ready_property.is_some() || s.ready_service.is_some() || s.ready_hardware_service.is_some();
            ensure!(
                !waits && s.registers.is_empty() && s.description.is_none(),
                "[[service]] {}: a program run once is ready when it ends, and registers nothing",
                s.path
            );
        }
        for s in &cfg.services {
            ensure!(s.user.is_none() || !s.groups.is_empty(), "[[service]] {}: a program given a user is given its group too", s.path);
            for name in s.user.iter().chain(&s.groups) {
                ensure!(!name.is_empty() && !name.contains(char::is_whitespace), "[[service]] {}: {name:?} is not an account's name", s.path);
            }
            for name in &s.capabilities {
                ensure!(capability(name).is_some(), "[[service]] {}: {name} is not a capability init knows", s.path);
            }
            for socket in &s.sockets {
                ensure!(!socket.name.is_empty() && !socket.name.contains('/'), "[[service]] {}: a socket needs a plain name", s.path);
                ensure!(matches!(socket.kind.as_str(), "stream" | "dgram" | "seqpacket"), "[[service]] {}: {} is not a socket kind", s.path, socket.kind);
                ensure!(socket.mode <= 0o7777, "[[service]] {}: socket mode {:o} is not a file mode", s.path, socket.mode);
                ensure!(!socket.user.is_empty() && !socket.group.is_empty(), "[[service]] {}: a socket needs its user and group", s.path);
            }
        }
        for folder in &cfg.backup.data_skipped {
            let path = Path::new(folder);
            let plain = path.components().all(|c| matches!(c, std::path::Component::Normal(_)));
            ensure!(plain && !folder.is_empty(), "[backup] data_skipped: {folder} is not a path from the top of {DATA}");
        }
        if let Some(aod) = &cfg.aod {
            for path in [&aod.dir, &aod.node] {
                ensure!(Path::new(path).has_root(), "[aod] {path} is not an absolute path");
            }
            ensure!(!aod.enter_cmds.is_empty(), "[aod] enter_cmds names no command set that puts the panel into its doze");
            ensure!(!aod.leave_cmds.is_empty(), "[aod] leave_cmds names no command set that brings the panel back out");
        }
        if let Some(haptics) = &cfg.haptics {
            // A click is either a waveform the driver keeps or one made at
            // the motor's own frequency, and a phone may name the frequency
            // beside a kept waveform too, for the ticks the screen going off
            // plays. A driver that says its motor's frequency nowhere, as
            // Cirrus Logic's CS40L26 does not, names neither and takes a
            // click made at the nominal frequency.
            if let Some(file) = &haptics.resonance {
                ensure!(Path::new(file).has_root(), "[haptics] resonance: {file} is not an absolute path");
            }
            let Strength { lightest, strongest } = haptics.strength;
            ensure!(
                0.0 < lightest && lightest < strongest && strongest <= 1.0,
                "[haptics] strength: {lightest} and {strongest} are not shares rising from above 0 to at most 1"
            );
            for name in &haptics.modules {
                ensure!(!name.is_empty() && !name.contains('/') && !name.ends_with(".ko"), "[haptics] modules: {name} is not a module's name");
            }
            for file in &haptics.firmware {
                ensure!(
                    !file.name.is_empty() && !file.name.starts_with('/') && !file.name.contains(".."),
                    "[haptics] firmware: {} is not a name from the loader's folders",
                    file.name
                );
                ensure!(!file.path.is_empty(), "[haptics] firmware: {} names no file", file.name);
                if let Some(partition) = &file.partition {
                    ensure!(
                        !partition.is_empty() && !partition.contains('/'),
                        "[haptics] firmware: {partition} is not a partition's name"
                    );
                }
            }
        }
        if let Some(logd) = &cfg.logd {
            for library in &logd.libraries {
                let path = Path::new(library);
                let plain = path.components().all(|c| matches!(c, std::path::Component::RootDir | std::path::Component::Normal(_)));
                ensure!(path.has_root() && plain && path.file_name().is_some(), "[logd] libraries: {library} is not an absolute path to a file");
            }
        }
        for owners in &cfg.owners {
            for name in [&owners.user, &owners.group] {
                ensure!(!name.is_empty() && !name.contains(char::is_whitespace), "[[owners]] {name:?} is not an account's name");
            }
            ensure!(owners.mode <= 0o7777, "[[owners]] mode {:o} is not a file's mode", owners.mode);
            ensure!(!owners.paths.is_empty(), "[[owners]] for {}:{} names no file", owners.user, owners.group);
            for file in &owners.paths {
                let path = Path::new(file);
                let plain = path.components().all(|c| matches!(c, std::path::Component::RootDir | std::path::Component::Normal(_)));
                ensure!(path.has_root() && plain && path.file_name().is_some(), "[[owners]] paths: {file} is not an absolute path to a file");
            }
        }
        if let Some(stock) = &cfg.stock {
            let name = stock.package.rsplit('/').next().unwrap_or_default();
            ensure!(
                stock.package.starts_with("https://") && name.ends_with(".zip") && name.contains(&stock.version) && !stock.version.is_empty(),
                "[stock] package: {} is not an HTTPS address of the full package of {}",
                stock.package,
                stock.version
            );
            ensure!(
                stock.recovery.len() == 64 && stock.recovery.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "[stock] recovery: {} is not a SHA-256 in lowercase hex",
                stock.recovery
            );
        }
        if let Some(wlan) = &cfg.wlan {
            ensure!(wlan.probe.starts_with("http://"), "[wlan] probe: {} is not a plain HTTP address", wlan.probe);
            for file in &wlan.firmware {
                let name = Path::new(&file.name);
                let plain = name.components().all(|c| matches!(c, std::path::Component::Normal(_)));
                ensure!(plain && !file.name.is_empty(), "[wlan] firmware: {} is not a name from the top of the loader's folders", file.name);
                let path = Path::new(&file.path);
                match &file.partition {
                    Some(partition) => {
                        let plain = path.components().all(|c| matches!(c, std::path::Component::Normal(_)));
                        ensure!(
                            !partition.is_empty() && !partition.contains('/'),
                            "[wlan] firmware: {partition} is not a partition's name"
                        );
                        ensure!(plain && !file.path.is_empty(), "[wlan] firmware: {} is not a path from the top of {partition}", file.path);
                    }
                    None => ensure!(path.has_root(), "[wlan] firmware: {} is not an absolute path", file.path),
                }
            }
        }
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_sit_beside_the_recovery_service_binary() {
        let folder = |path: &str| Path::new(path).parent().map(Path::to_path_buf);
        for command in ramdisk::COMMANDS {
            assert_eq!(folder(command), folder(ramdisk::RECOVERY), "{command}");
        }
    }

    #[test]
    fn parses_minimal() {
        let cfg = DeviceConfig::parse("[device]\ncodename = \"nezha\"\n").unwrap();
        assert_eq!(cfg.device.codename, "nezha");
        assert!(cfg.device.ab);
        assert_eq!(cfg.device.os_version_prop, "ro.build.display.id");
        assert_eq!(cfg.modules.sources, default_module_sources());
        assert!(cfg.modules.load.is_empty());
        assert_eq!((cfg.firmware, cfg.wlan, cfg.update), (None, None, None), "a phone may have none of them");
        assert_eq!(cfg.logd, None, "a recovery's own logd usually has all it needs");
    }

    #[test]
    fn a_phone_gives_its_logd_the_libraries_its_recovery_leaves_out() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        let logd = cfg.logd.expect("haotian's recovery leaves out what its logd loads");
        assert_eq!(logd.libraries, ["/mnt/system/system/lib64/libsysutils.so", "/mnt/system/system/lib64/libcap.so"]);
        // A phone whose recovery carries both names none, and has no logd of
        // its own started for it.
        let bare = DeviceConfig::parse("[device]\ncodename = \"x\"\n").unwrap();
        assert_eq!(bare.logd, None);
    }

    #[test]
    fn haotian_clicks_at_the_frequency_its_motor_swings_at() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        let haptics = cfg.haptics.expect("haotian has a motor");
        // The CS40L26 says its frequency nowhere, so the click is made at the
        // nominal one rather than played from a waveform kept by the driver.
        assert_eq!((haptics.click, haptics.resonance.as_deref()), (None, Some("/sys/bus/i2c/devices/0-0043/input/input6/calibration/f0_stored")));
        assert_eq!(haptics.strength, Strength { lightest: 0.4, strongest: 1.0 });
    }

    #[test]
    fn a_click_is_kept_or_made_and_its_strengths_rise() {
        let with = |body: &str| DeviceConfig::parse(&format!("[device]\ncodename = \"x\"\n[haptics]\n{body}\n"));
        let (strength, resonance) = ("strength = { lightest = 0.25, strongest = 1.0 }", "resonance = \"/sys/class/qcom-haptics/lra_frequency_hz\"");
        assert!(with(&format!("click = 0\n{strength}")).is_ok());
        assert!(with(&format!("resonance = \"/sys/class/qcom-haptics/lra_frequency_hz\"\n{strength}")).is_ok());
        assert!(with(strength).is_ok(), "a driver that keeps neither takes a made click at a nominal frequency");
        assert!(with(&format!("click = 0\nresonance = \"/sys/f\"\n{strength}")).is_ok(), "a kept click beside the frequency its ticks are made at");
        assert!(with(&format!("resonance = \"sys/f\"\n{strength}")).is_err(), "a file named from nowhere");
        assert!(with(resonance).is_err(), "a click without its strengths");
        for (lightest, strongest) in [(0.0, 0.5), (0.5, 0.5), (0.5, 0.25), (0.25, 1.5)] {
            let s = format!("{resonance}\nstrength = {{ lightest = {lightest:?}, strongest = {strongest:?} }}");
            assert!(with(&s).is_err(), "{lightest} to {strongest} is refused");
        }
    }

    #[test]
    fn a_service_socket_is_named_as_init_names_it() {
        let text = "[device]\ncodename = \"x\"\n[[service]]\npath = \"/vendor/bin/daemon\"\nsockets = [{ name = \"hlos_mink_opener\", kind = \"stream\", mode = 0o660, user = \"system\", group = \"system\" }]\n";
        let cfg = DeviceConfig::parse(text).unwrap();
        assert_eq!(cfg.services[0].sockets[0].name, "hlos_mink_opener");
        assert_eq!(cfg.services[0].sockets[0].mode, 0o660);
        assert!(DeviceConfig::parse(&text.replace("kind = \"stream\"", "kind = \"unknown\"")).is_err());
        assert!(DeviceConfig::parse(&text.replace("name = \"hlos_mink_opener\"", "name = \"/dev/bad\"")).is_err());
    }

    #[test]
    fn a_motor_names_its_drivers_modules_and_firmware_plainly() {
        let with = |body: &str| DeviceConfig::parse(&format!("[device]\ncodename = \"x\"\n[haptics]\n{body}\n"));
        let strength = "strength = { lightest = 0.25, strongest = 1.0 }";
        assert!(with(&format!("modules = [\"cs40l26-core\", \"cs40l26-i2c\"]\n{strength}")).is_ok());
        assert!(with(&format!("firmware = [{{ name = \"cs40l26.wmfw\", path = \"/odm/firmware/o8/cs40l26.wmfw\" }}]\n{strength}")).is_ok());
        assert!(with(&format!("firmware = [{{ name = \"cs40l26.wmfw\", partition = \"odm\", path = \"firmware/o8/cs40l26.wmfw\" }}]\n{strength}")).is_ok());
        for bad in ["\"cs40l26-core.ko\"", "\"/lib/modules/x\"", "\"\""] {
            assert!(with(&format!("modules = [{bad}]\n{strength}")).is_err(), "module {bad} is refused");
        }
        for bad in ["\"/cs40l26.wmfw\"", "\"../x.wmfw\"", "\"\""] {
            let body = format!("firmware = [{{ name = {bad}, path = \"/x\" }}]\n{strength}");
            assert!(with(&body).is_err(), "firmware name {bad} is refused");
        }
        let bad = format!("firmware = [{{ name = \"a.wmfw\", partition = \"by-name/odm\", path = \"a\" }}]\n{strength}");
        assert!(with(&bad).is_err(), "a partition named by a path is refused");
    }

    #[test]
    fn a_library_for_logd_is_an_absolute_path_to_a_file() {
        let with = |library: &str| DeviceConfig::parse(&format!("[device]\ncodename = \"x\"\n[logd]\nlibraries = [\"{library}\"]\n"));
        assert!(with("/mnt/system/system/lib64/libcap.so").is_ok());
        for bad in ["lib64/libcap.so", "/", "/mnt/system/../lib64/libcap.so", ""] {
            assert!(with(bad).is_err(), "{bad} is refused");
        }
    }

    #[test]
    fn files_handed_over_name_their_accounts_a_mode_and_absolute_paths() {
        let with = |body: &str| DeviceConfig::parse(&format!("[device]\ncodename = \"x\"\n[[owners]]\n{body}\n"));
        let ok = with("user = \"system\"\ngroup = \"system\"\nmode = 0o664\npaths = [\"/dev/xiaomi-touch\"]").unwrap();
        assert_eq!(ok.owners, [Owners { user: "system".into(), group: "system".into(), mode: 0o664, paths: vec!["/dev/xiaomi-touch".into()] }]);
        assert!(with("user = \"system\"\ngroup = \"system\"\nmode = 0o664\npaths = []").is_err(), "no file");
        assert!(with("user = \"sys tem\"\ngroup = \"system\"\nmode = 0o664\npaths = [\"/dev/a\"]").is_err());
        assert!(with("user = \"system\"\ngroup = \"system\"\nmode = 0o17777\npaths = [\"/dev/a\"]").is_err(), "not a file's mode");
        for bad in ["dev/a", "/", "/sys/../dev/a"] {
            assert!(with(&format!("user = \"system\"\ngroup = \"system\"\nmode = 0o664\npaths = [\"{bad}\"]")).is_err(), "{bad} is refused");
        }
        assert!(DeviceConfig::parse("[device]\ncodename = \"x\"\n").unwrap().owners.is_empty(), "a phone may need none");
    }

    #[test]
    fn parses_haotian() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        assert_eq!(cfg.device.codename, "haotian");
        assert_eq!(cfg.device.model, "Xiaomi 15 Pro");
        assert!(cfg.device.ab);
        assert_eq!(cfg.device.os_version_prop, "ro.mi.os.version.incremental");
        let soc = cfg.device.soc.expect("haotian names its SoC");
        assert_eq!(soc.en, "Snapdragon® 8 Elite Mobile Platform");
        assert_eq!((cfg.display.width, cfg.display.height, cfg.display.density), (1440, 3200, 600));
        assert_eq!(cfg.display.diagonal, Some(6.73));
        assert_eq!(cfg.display.corner_radius, 140);
        // The touchscreen, and the two drivers the secure element's HAL needs
        // before it can see the eSE at all.
        assert_eq!(cfg.modules.load, ["synaptics_tcm2", "stm_st54se_gpio", "stm_nfc_i2c"]);
        assert_eq!(
            cfg.touch.writes,
            [Write { path: "/sys/class/touch/touch_dev/enable_touch_raw".into(), value: "0".into() }],
            "its controller reports positions itself"
        );
        assert!(cfg.touch.double_tap, "two taps light its dark panel, as the phone's own system's do");
        assert_eq!(cfg.firmware, Some(FirmwarePartition { partition: "modem".into() }));
        assert_eq!(cfg.partitions.mounted, ["persist"], "the secure world keeps its own files there");
        // The programs the credential chain runs, in the order they start:
        // the TEE's listener, its mink daemon, the loader, then the key,
        // credential and secure-element services, the OMAPI service the
        // Thales weaver reaches its element through, and that weaver.
        let paths: Vec<&str> = cfg.services.iter().map(|s| s.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/vendor/bin/sh",
                "/vendor/bin/qseecomd",
                "/vendor/bin/ssgtzd",
                "/vendor/bin/hlosminkdaemon",
                "/vendor/bin/hw/android.hardware.security.keymint-service-qti",
                "/vendor/bin/hw/android.hardware.gatekeeper-service-qti",
                "/vendor/bin/hw/android.hardware.secure_element-service.qti",
                "/system/bin/se_omapi",
                "/odm/bin/hw/android.hardware.weaver-service.thales",
                "/vendor/bin/hw/android.hardware.boot-service.qti",
            ]
        );
        for s in &cfg.services {
            assert_eq!(s.libraries[..2], ["/system/lib64", "/vendor/lib64"], "{} loads the recovery's own libraries first", s.path);
            assert_eq!(s.ready_hardware_service, None, "{} is of the newer kind", s.path);
        }
        let [post_boot, listeners, mink, opener, keymint, gatekeeper, element, omapi, weaver, boot] = &cfg.services[..] else {
            panic!("ten programs")
        };
        assert!(post_boot.oneshot, "the system's own settings for after start are made once");
        assert_eq!(post_boot.args, ["/vendor/bin/init.kernel.post_boot.sh"]);
        assert!(cfg.services[1..].iter().all(|s| !s.oneshot && s.args.is_empty()));
        assert_eq!(listeners.ready_property.as_deref(), Some("vendor.sys.listeners.registered"));
        // The mink daemon registers nothing: what it makes is the two sockets
        // the trustlets wait on.
        assert_eq!((mink.ready_property.as_ref(), mink.ready_service.as_ref()), (None, None));
        assert_eq!(mink.sockets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["ssgtzd", "ssgtzd_opener"]);
        assert_eq!((opener.ready_property.as_ref(), opener.ready_service.as_ref()), (None, None));
        assert_eq!(keymint.ready_service.as_deref(), Some("android.hardware.security.keymint.IKeyMintDevice/default"));
        assert!(keymint.registers.contains(&"android.hardware.security.secureclock.ISecureClock/default".to_string()));
        assert!(keymint.registers.contains(&"android.hardware.security.sharedsecret.ISharedSecret/default".to_string()));
        assert_eq!(gatekeeper.ready_service.as_deref(), Some("android.hardware.gatekeeper.IGatekeeper/default"));
        assert_eq!(gatekeeper.user.as_deref(), Some("root"), "the trustlet is unreachable as system");
        assert_eq!(element.ready_service.as_deref(), Some("android.hardware.secure_element.ISecureElement/eSE1"));
        assert_eq!(element.user.as_deref(), Some("root"), "it opens QSEECom, and asks the element over the ADSP");
        assert_eq!(omapi.ready_service.as_deref(), Some("android.se.omapi.ISecureElementService/default"));
        assert_eq!(weaver.ready_service.as_deref(), Some("android.hardware.weaver.IWeaver/default"));
        assert_eq!(weaver.user.as_deref(), Some("vendor_thales_weaver"));
        assert_eq!(boot.ready_service.as_deref(), Some("android.hardware.boot.IBootControl/default"));
        // The CS40L26 says its frequency nowhere, so the click is made at the
        // nominal one, from the calibration the motor was tested with.
        let haptics = cfg.haptics.expect("haotian has a motor");
        assert_eq!(
            (haptics.click, haptics.resonance.as_deref()),
            (None, Some("/sys/bus/i2c/devices/0-0043/input/input6/calibration/f0_stored"))
        );
        assert_eq!(haptics.strength, Strength { lightest: 0.4, strongest: 1.0 }, "the owner found both ends too weak at three quarters, so the slider reaches the top");
        assert_eq!(haptics.modules, ["cs40l26-core", "cs40l26-i2c"]);
        assert_eq!(cfg.backup.efs, ["modemst1", "modemst2", "fsg", "fsc", "persist"]);
        assert!(cfg.backup.data_skipped.contains(&"vendor/mitee".to_string()));
        assert!(cfg.wipe.logs.contains(&"/data/vendor/bsplog".to_string()));
        // The panel's own doze, and the two taps that light it.
        assert_eq!((cfg.aod.as_ref().map(|a| a.enter_cmds.clone()), cfg.aod.as_ref().map(|a| a.leave_cmds.clone())), (Some(vec![44]), Some(vec![18])));
        assert_eq!(cfg.wlan.as_ref().map(|w| w.interface.as_str()), Some("wlan0"));
    }



    #[test]
    fn a_program_runs_only_where_the_property_has_its_value() {
        let base = "[device]\ncodename = \"x\"\n[[service]]\npath = \"/odm/bin/a\"\n";
        let only = DeviceConfig::parse(&format!("{base}when = {{ property = \"ro.sku\", value = \"p\" }}\n")).unwrap();
        let always = DeviceConfig::parse(base).unwrap();
        let props = |v: Option<&str>| -> HashMap<String, String> { v.map(|v| ("ro.sku".to_string(), v.to_string())).into_iter().collect() };
        for (value, runs) in [(Some("p"), true), (Some("q"), false), (None, false)] {
            assert_eq!(only.services[0].runs_on(&props(value)), runs, "with ro.sku {value:?}");
            assert!(always.services[0].runs_on(&props(value)));
        }
    }

    #[test]
    fn a_program_run_once_waits_for_nothing_and_registers_nothing() {
        let base = "[device]\ncodename = \"x\"\n[[service]]\npath = \"/vendor/bin/sh\"\nargs = [\"/vendor/bin/a.sh\"]\noneshot = true\n";
        let once = DeviceConfig::parse(base).unwrap();
        assert!(once.services[0].oneshot);
        assert_eq!(once.services[0].args, ["/vendor/bin/a.sh"]);
        assert!(DeviceConfig::parse(&format!("{base}ready_property = \"vendor.a\"\n")).is_err());
        assert!(DeviceConfig::parse(&format!("{base}ready_service = \"a.IA/default\"\n")).is_err());
        assert!(DeviceConfig::parse(&format!("{base}registers = [\"a.IB/default\"]\n")).is_err());
        assert!(DeviceConfig::parse(&format!("{base}description = \"/vendor/etc/a.xml\"\n")).is_err());
        let kept = DeviceConfig::parse("[device]\ncodename = \"x\"\n[[service]]\npath = \"/vendor/bin/a\"\n").unwrap();
        assert!(!kept.services[0].oneshot && kept.services[0].args.is_empty(), "a program is kept running unless it says otherwise");
    }

    #[test]
    fn a_program_runs_as_its_user_in_its_groups_keeping_named_capabilities() {
        let base = "[device]\ncodename = \"x\"\n[[service]]\npath = \"/odm/bin/a\"\n";
        let root = DeviceConfig::parse(base).unwrap();
        let s = &root.services[0];
        assert_eq!((s.user.as_ref(), s.groups.len(), s.capabilities.len()), (None, 0, 0), "root, as init runs one that names no user");
        let named = DeviceConfig::parse(&format!("{base}user = \"system\"\ngroups = [\"system\", \"drmrpc\"]\ncapabilities = [\"WAKE_ALARM\"]\n")).unwrap();
        let s = &named.services[0];
        assert_eq!((s.user.as_deref(), &s.groups[..], &s.capabilities[..]), (Some("system"), &["system".to_string(), "drmrpc".to_string()][..], &["WAKE_ALARM".to_string()][..]));
        assert!(DeviceConfig::parse(&format!("{base}user = \"system\"\n")).is_err(), "a user without its group");
        assert!(DeviceConfig::parse(&format!("{base}user = \"system\"\ngroups = [\"system\"]\ncapabilities = [\"WAKE\"]\n")).is_err(), "no such capability");
        assert!(DeviceConfig::parse(&format!("{base}user = \"sys tem\"\ngroups = [\"system\"]\n")).is_err());
        assert_eq!(
            [capability("CHOWN"), capability("SETPCAP"), capability("WAKE_ALARM"), capability("BLOCK_SUSPEND"), capability("CHECKPOINT_RESTORE"), capability("CAP_CHOWN")],
            [Some(0), Some(8), Some(35), Some(36), Some(40), None],
            "numbered as the kernel numbers them, named as init names them"
        );
    }

    #[test]
    fn haotians_programs_run_as_their_init_scripts_run_them() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        for s in &cfg.services {
            assert!(s.user.is_some(), "{} names the user its init script does", s.path);
        }
        let find = |path: &str| cfg.services.iter().find(|s| s.path == path).cloned().expect("listed");
        let element = find("/vendor/bin/hw/android.hardware.secure_element-service.qti");
        assert_eq!(
            (element.user.as_deref(), &element.groups[..]),
            (Some("root"), &["root".to_string(), "nfc".to_string()][..]),
            "it opens QSEECom, and asks the element for its vendor id over the ADSP"
        );
        let weaver = find("/odm/bin/hw/android.hardware.weaver-service.thales");
        assert_eq!(
            (weaver.user.as_deref(), &weaver.groups[..]),
            (
                Some("vendor_thales_weaver"),
                &["vendor_thales_weaver".to_string(), "system".to_string(), "drmrpc".to_string()][..]
            )
        );
        let listeners = find("/vendor/bin/qseecomd");
        assert_eq!((listeners.user.as_deref(), &listeners.groups[..]), (Some("root"), &["root".to_string(), "drmrpc".to_string()][..]));
        let opener = find("/vendor/bin/hlosminkdaemon");
        assert_eq!(opener.capabilities, ["WAKE_ALARM", "BLOCK_SUSPEND"]);
        // The mink daemon keeps falling asleep off the CPU without these, and
        // a trustlet waiting on it then waits for good.
        let mink = find("/vendor/bin/ssgtzd");
        assert_eq!(mink.capabilities, ["WAKE_ALARM", "BLOCK_SUSPEND"]);
        assert_eq!(mink.user.as_deref(), Some("system"));
    }

    #[test]
    fn the_phone_names_the_stock_build_its_recovery_is_made_on() {
        let text = include_str!("../../../devices/haotian.toml");
        let version = "OS4.0.0.19.XOBCNXM";
        let stock = DeviceConfig::parse(text).unwrap().stock.expect("a stock build to build on");
        assert_eq!(stock.version, version);
        assert!(stock.package.ends_with(".zip") && stock.package.contains(&format!("/{version}/")), "{}", stock.package);
    }

    #[test]
    fn a_stock_build_is_a_full_package_over_https_and_a_sha_256() {
        let ok = "[device]\ncodename = \"x\"\n[stock]\nversion = \"OS1.0.1.0.XXXCNXM\"\npackage = \"https://d.example/OS1.0.1.0.XXXCNXM/x-ota_full-OS1.0.1.0.XXXCNXM-user-16.0-0123456789.zip\"\n";
        let hash = "faa425b10231a0cfe2d74ff34f344f032ee2d891ea5e9420bf4e67cd86d622a7";
        assert!(DeviceConfig::parse(&format!("{ok}recovery = \"{hash}\"\n")).is_ok());
        assert!(DeviceConfig::parse(&format!("{ok}recovery = \"{}\"\n", hash.to_uppercase())).is_err(), "in lowercase");
        assert!(DeviceConfig::parse(&format!("{ok}recovery = \"{}\"\n", &hash[1..])).is_err(), "too short");
        let plain = ok.replace("https://", "http://");
        assert!(DeviceConfig::parse(&format!("{plain}recovery = \"{hash}\"\n")).is_err(), "over plain HTTP");
        let other = ok.replace("version = \"OS1.0.1.0", "version = \"OS1.0.2.0");
        assert!(DeviceConfig::parse(&format!("{other}recovery = \"{hash}\"\n")).is_err(), "the package of another build");
        assert_eq!(DeviceConfig::parse("[device]\ncodename = \"x\"\n").unwrap().stock, None);
    }

    #[test]
    fn the_firmware_partition_is_named_plainly() {
        let base = "[device]\ncodename = \"x\"\n[firmware]\n";
        assert!(DeviceConfig::parse(&format!("{base}partition = \"modem\"\n")).is_ok());
        assert!(DeviceConfig::parse(&format!("{base}partition = \"by-name/modem\"\n")).is_err());
        assert!(DeviceConfig::parse(&format!("{base}partition = \"\"\n")).is_err());
    }

    #[test]
    fn a_partition_mounted_as_the_phone_mounts_it_is_named_plainly() {
        let with = |name: &str| DeviceConfig::parse(&format!("[device]\ncodename = \"x\"\n[partitions]\nmounted = [\"{name}\"]\n"));
        assert_eq!(with("persist").unwrap().partitions.mounted, ["persist"]);
        assert!(with("by-name/persist").is_err());
        assert!(with("").is_err());
        assert!(DeviceConfig::parse("[device]\ncodename = \"x\"\n").unwrap().partitions.mounted.is_empty(), "a phone may need none");
    }
    #[test]
    fn parses_haotians_touch_layer() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        assert_eq!(cfg.device.codename, "haotian");
        assert_eq!((cfg.display.width, cfg.display.height, cfg.display.density), (1440, 3200, 600));
        assert_eq!(cfg.modules.load, ["synaptics_tcm2", "stm_st54se_gpio", "stm_nfc_i2c"]);
        // The node the phone's own init opens to every program, which a
        // recovery leaves the owner's alone: the touch layer writes through
        // it, so it is handed back to root with a mode every account may use.
        let [touch_owners] = &cfg.owners[..] else { panic!("one run of the touch layer's files") };
        assert_eq!((touch_owners.user.as_str(), touch_owners.group.as_str(), touch_owners.mode), ("root", "root", 0o666));
        assert!(
            touch_owners.paths.iter().any(|p| p == "/dev/xiaomi-touch"),
            "the touch layer's node, which the panel reports positions through"
        );
        assert_eq!(cfg.firmware, Some(FirmwarePartition { partition: "modem".into() }), "the modem partition holds the firmware");
        // The programs the recovery starts, in the order it starts them: the
        // phone's own settings made once, then the TEE's listener, its mink
        // daemon, the loader, the key and credential services, the secure
        // element, the OMAPI service the Thales weaver reaches it through,
        // that weaver itself, and the boot control.
        let paths: Vec<&str> = cfg.services.iter().map(|s| s.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/vendor/bin/sh",
                "/vendor/bin/qseecomd",
                "/vendor/bin/ssgtzd",
                "/vendor/bin/hlosminkdaemon",
                "/vendor/bin/hw/android.hardware.security.keymint-service-qti",
                "/vendor/bin/hw/android.hardware.gatekeeper-service-qti",
                "/vendor/bin/hw/android.hardware.secure_element-service.qti",
                "/system/bin/se_omapi",
                "/odm/bin/hw/android.hardware.weaver-service.thales",
                "/vendor/bin/hw/android.hardware.boot-service.qti",
            ]
        );
        assert!(cfg.services[0].oneshot, "the settings for after start are made once");
        assert_eq!(cfg.services[2].ready_property, None, "the mink daemon is ready when its sockets are, and registers nothing");
        assert_eq!(
            cfg.services[4].ready_service.as_deref(),
            Some("android.hardware.security.keymint.IKeyMintDevice/default")
        );
        assert_eq!(cfg.services[6].ready_service.as_deref(), Some("android.hardware.secure_element.ISecureElement/eSE1"));
        assert_eq!(cfg.services[7].ready_service.as_deref(), Some("android.se.omapi.ISecureElementService/default"));
        assert_eq!(cfg.services[9].ready_service.as_deref(), Some("android.hardware.boot.IBootControl/default"));
        assert!(cfg.services.iter().all(|s| s.ready_hardware_service.is_none()), "every one of them is of the newer kind");
        assert_eq!(cfg.backup.efs, ["modemst1", "modemst2", "fsg", "fsc", "persist"]);
        assert!(cfg.backup.data_skipped.contains(&"vendor/tzstorage".to_string()));
    }

    #[test]
    fn the_phone_is_read_from_a_configuration_this_build_cannot_read_whole() {
        assert_eq!(codename(include_str!("../../../devices/haotian.toml")).unwrap(), "haotian");
        let later = "[device]\ncodename = \"x\"\nab = \"no longer a switch\"\n[display]\nwidth = \"wide\"\n[aurora]\nnew = 1\n";
        assert!(DeviceConfig::parse(later).is_err());
        assert_eq!(codename(later).unwrap(), "x");
        assert!(codename("[display]\nwidth = 1440\n").is_err(), "a configuration that names no phone");
    }

    #[test]
    fn what_a_backup_takes_in_is_named_plainly() {
        let base = "[device]\ncodename = \"x\"\n";
        assert!(DeviceConfig::parse(&format!("{base}[backup]\nefs = [\"by-name/fsg\"]\n")).is_err());
        assert!(DeviceConfig::parse(&format!("{base}[backup]\ndata_skipped = [\"/data/vendor\"]\n")).is_err());
        assert!(DeviceConfig::parse(&format!("{base}[backup]\ndata_skipped = [\"vendor/../system\"]\n")).is_err());
        assert!(DeviceConfig::parse(&format!("{base}[backup]\ndata_skipped = [\"vendor_de/*/fpdata\"]\n")).is_ok());
    }

    #[test]
    fn the_phones_own_logs_are_folders_inside_the_data_partition() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        assert!(cfg.wipe.logs.contains(&"/data/vendor/diag".to_string()));
        assert!(DeviceConfig::parse("[device]\ncodename = \"x\"\n").unwrap().wipe.logs.is_empty(), "a phone may have none");
        for bad in ["/data", "/data/", "/metadata/logs", "data/log", "/data/../system"] {
            let text = format!("[device]\ncodename = \"x\"\n[wipe]\nlogs = [\"{bad}\"]\n");
            assert!(DeviceConfig::parse(&text).is_err(), "{bad} is refused");
        }
    }

    #[test]
    fn haotian_brings_its_wlan_up_from_its_own_partitions() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        assert!(cfg.modules.sources.iter().any(|s| s == "system_dlkm"), "the kernel's own modules are a source");
        let wlan = cfg.wlan.expect("haotian's WLAN is described");
        assert_eq!(wlan.modules, ["rfkill", "qca_cld3_peach_v2"]);
        assert_eq!(
            wlan.writes,
            [Write { path: "/sys/bus/platform/devices/b0000000.qcom,cnss-peach/fs_ready".into(), value: "1".into() }]
        );
        assert_eq!(
            wlan.release,
            [Write { path: "/sys/bus/platform/devices/b0000000.qcom,cnss-peach/fs_ready".into(), value: "0".into() }],
            "the switch is set back when the WLAN is put away"
        );
        assert_eq!(wlan.firmware[0].path, "/vendor/etc/wifi/peach/WCNSS_qcom_cfg.ini");
        assert_eq!(wlan.firmware[1].partition.as_deref(), Some("persist"));
        assert_eq!(wlan.firmware[1].path, "wlan/wlan_mac.bin");
        assert_eq!(wlan.libraries, ["/system/lib64", "/vendor/lib64"], "the recovery's own libraries come first");
        assert_eq!(wlan.interface, "wlan0");
        assert_eq!(wlan.service, "android.hardware.wifi.supplicant.ISupplicant/default");
        assert_eq!(wlan.probe, "http://connect.rom.miui.com/generate_204");
        assert_eq!(cfg.update.expect("its update server is known").server, "https://update.miui.com/updates/miotaV3.php");
    }


    #[test]
    fn a_wlan_is_probed_over_plain_http() {
        let base = "[device]\ncodename = \"x\"\n[wlan]\nmodules = []\ninterface = \"wlan0\"\nsupplicant = \"/s\"\nservice = \"a/b\"\n";
        assert!(DeviceConfig::parse(&format!("{base}probe = \"http://connect.rom.miui.com/generate_204\"\n")).is_ok());
        assert!(DeviceConfig::parse(&format!("{base}probe = \"https://connect.rom.miui.com/generate_204\"\n")).is_err(), "a login cannot answer in its stead");
        assert!(DeviceConfig::parse(base).is_err(), "a WLAN says how it is probed");
    }

    #[test]
    fn firmware_is_named_from_the_loaders_folders_and_found_plainly() {
        let base = "[device]\ncodename = \"x\"\n[wlan]\nmodules = []\ninterface = \"wlan0\"\nsupplicant = \"/s\"\nservice = \"a/b\"\nprobe = \"http://p/\"\n";
        let with = |file: &str| DeviceConfig::parse(&format!("{base}firmware = [{file}]\n"));
        assert!(with("{ name = \"wlan/a.ini\", path = \"/vendor/etc/a.ini\" }").is_ok());
        assert!(with("{ name = \"wlan/mac.bin\", partition = \"persist\", path = \"kiwi/mac.bin\" }").is_ok());
        assert!(with("{ name = \"/etc/firmware/a.ini\", path = \"/vendor/etc/a.ini\" }").is_err());
        assert!(with("{ name = \"../a.ini\", path = \"/vendor/etc/a.ini\" }").is_err());
        assert!(with("{ name = \"a.ini\", path = \"vendor/etc/a.ini\" }").is_err());
        assert!(with("{ name = \"mac.bin\", partition = \"persist\", path = \"/kiwi/mac.bin\" }").is_err());
        assert!(with("{ name = \"mac.bin\", partition = \"by-name/persist\", path = \"mac.bin\" }").is_err());
        let file = |file: &str| with(file).unwrap().wlan.unwrap().firmware.remove(0);
        assert!(!file("{ name = \"wlan/a.ini\", path = \"/vendor/etc/a.ini\" }").optional, "a phone has each file unless it is said it may not");
        assert!(file("{ name = \"wlan/mac.bin\", partition = \"persist\", path = \"kiwi/mac.bin\", optional = true }").optional);
    }

    #[test]
    fn socrates_brings_its_wlan_up_without_a_mac_address_in_persist() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/socrates.toml")).unwrap();
        let wlan = cfg.wlan.expect("the K60 Pro's WLAN is described");
        let [settings, address] = &wlan.firmware[..] else { panic!("its settings and its MAC address") };
        assert!(!settings.optional, "the driver does not start without its settings");
        assert_eq!((address.partition.as_deref(), address.path.as_str(), address.optional), (Some("persist"), "kiwi_v2/wlan_mac.bin", true));
        assert_eq!(cfg.update.expect("its update server is known").server, "https://update.miui.com/updates/miotaV3.php");
    }

    #[test]
    fn services_use_the_partitions_they_run_from() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        let find = |path: &str| cfg.services.iter().find(|s| s.path == path).cloned().expect("listed");
        // The weaver runs out of the odm partition and its libraries come from
        // there too; the TEE's listener is the vendor partition's.
        let weaver = find("/odm/bin/hw/android.hardware.weaver-service.thales");
        assert!(weaver.uses(Path::new("/odm")));
        assert!(!weaver.uses(Path::new("/odm_dlkm")), "a longer name is another partition");
        assert!(weaver.uses(Path::new("/vendor/lib64")), "its libraries are there as well");
        let listeners = find("/vendor/bin/qseecomd");
        assert!(listeners.uses(Path::new("/vendor")));
        // The OMAPI service is the recovery's own, in the ramdisk.
        let omapi = find("/system/bin/se_omapi");
        assert!(!omapi.uses(Path::new("/mnt/system")), "its /system/lib64 is the recovery's own");
    }

    #[test]
    fn a_doze_names_its_command_sets_both_ways() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        let aod = cfg.aod.expect("haotian dozes with the panel's own command sets");
        assert_eq!((aod.enter_cmds, aod.leave_cmds), (vec![44], vec![18]), "the high-brightness doze in, the way out");
        assert_eq!(aod.enter.len(), 1, "the driver's doze brightness is set before the panel dozes");
        assert_eq!((aod.enter[0].id, aod.enter[0].value.as_str()), (3, "1"));
        assert_eq!(aod.node, "/proc/mi_display/tx_cmd_set_prim");
        let base = "[device]\ncodename = \"x\"\n";
        assert!(DeviceConfig::parse(base).unwrap().aod.is_none(), "a phone that names none blanks the ordinary way");
        assert!(DeviceConfig::parse(&format!("{base}\n[aod]\nenter_cmds = [45]\n")).is_err(), "no way back out");
        assert!(DeviceConfig::parse(&format!("{base}\n[aod]\nleave_cmds = [18]\n")).is_err(), "no way in");
        let relative = format!("{base}\n[aod]\nnode = \"proc/x\"\nenter_cmds = [45]\nleave_cmds = [18]\n");
        assert!(DeviceConfig::parse(&relative).is_err());
    }

    /// haotian's panel lights on two taps, as the phone's own system's does;
    /// no other phone is given that, since a phone whose controller stops
    /// reporting fingers with its panel off has nothing for it to work with.
    #[test]
    fn the_phone_whose_panel_lights_on_two_taps_names_it() {
        let cfg = DeviceConfig::parse(include_str!("../../../devices/haotian.toml")).unwrap();
        assert!(cfg.touch.double_tap, "two taps on its dark panel light it");
        // A phone that names nothing lights only by its power key.
        let none = "[device]\ncodename = \"x\"\n";
        assert!(!DeviceConfig::parse(none).unwrap().touch.double_tap);
        let set = format!("{none}\n[touch.double_tap]\n");
        assert!(DeviceConfig::parse(&set).is_err(), "the flag is a word of [touch], not a table of its own");
    }
}
