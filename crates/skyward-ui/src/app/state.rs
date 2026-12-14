//! What the pages show and the user changes, all in one place.

use super::home::{Entry, Section};
use super::tiles::Tile;
use crate::settings::StaticV4;
use crate::line::Line;
use super::*;

/// Something the recovery started without, as it could not be opened or
/// read: the pages come up all the same, and the home page tells of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The vibration motor.
    Vibration,
    /// The panel's backlight, so its brightness stays as it is.
    Brightness,
    /// The settings kept from the starts before.
    Settings,
    /// The phone's details, but for what its configuration tells.
    Details,
}

/// Choices the pages show and the user changes, and where installing
/// stands.
/// 应用管理看的是用户装的应用，还是系统分区里的。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppsScope {
    #[default]
    User,
    System,
}

/// How fast the phone is let to charge, as the charge page offers it: which of
/// Xiaomi's programs the recovery starts. Those programs are started as the
/// recovery comes up and what they tell the kernel cannot be taken back while
/// the cable is in, so a step chosen on the page reaches the phone at the next
/// start of the recovery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChargeMode {
    /// Neither program: the kernel holds the charge at the ceiling it sets for
    /// a battery it has not been told passed its check.
    #[default]
    Plain,
    /// Xiaomi's charging service, which passes on the battery's check: the
    /// ceiling lifts, and the charge draws what a plain power delivery
    /// connection gives.
    Fast,
    /// That service and Xiaomi's secret keeper, which has the charger
    /// verified: the protocol goes on to the adjustable kind, and the charge
    /// draws what the charger can give.
    Fastest,
}

impl ChargeMode {
    /// The steps, in the order the page offers them.
    pub const ALL: [ChargeMode; 3] = [ChargeMode::Plain, ChargeMode::Fast, ChargeMode::Fastest];

    /// The name it is kept by in the settings file, so a later version that
    /// lists the steps otherwise reads it the same.
    pub fn name(self) -> &'static str {
        match self {
            ChargeMode::Plain => "plain",
            ChargeMode::Fast => "fast",
            ChargeMode::Fastest => "fastest",
        }
    }

    /// The step a settings file names, where it names one this version has.
    pub fn named(name: &str) -> Option<ChargeMode> {
        ChargeMode::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// Whether a charge the step allows can warm the battery enough for the
    /// limit to matter: on the plain step it cannot, so the guard is neither
    /// offered nor obeyed.
    pub fn guarded(self) -> bool {
        !matches!(self, ChargeMode::Plain)
    }
}

/// The least and the most the battery's temperature may be limited to, in
/// whole degrees Celsius, and where the slider starts.
pub const THERMAL_LIMIT_LEAST: u8 = 40;
pub const THERMAL_LIMIT_MOST: u8 = 55;
pub const THERMAL_LIMIT_DEFAULT: u8 = 45;

/// How a download asked for on the download page stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Fetch {
    /// Nothing asked for yet.
    #[default]
    Idle,
    /// How many bytes have come, and how many the server named where it did.
    Running { done: u64, total: Option<u64> },
    Done { path: String, bytes: u64 },
    Failed(String),
    Stopped,
}

/// 一份分区镜像备份，页面上按这个列出。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageCopy {
    /// 文件名里的分区名。
    pub partition: String,
    /// 文件名，`.img` 一起。
    pub file: String,
    pub size: u64,
    /// 旁边那份校验说的值；没有那份文件时为空，写回时就不核对。
    pub sha256: Option<String>,
    /// 写下来的时间，按秒；读不到时为 0。
    pub made: i64,
}

/// One module the phone's own system would load: KernelSU's and Magisk's keep
/// them the same way, a folder each with a `module.prop` beside it, and a
/// `disable` file inside a folder that is switched off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleRow {
    /// The folder's name, which is how the module is known.
    pub id: String,
    pub name: String,
    /// What module.prop says of it: its version and who made it.
    pub note: String,
    /// Its own words about what it does.
    pub about: String,
    pub enabled: bool,
    /// Marked to be removed the next time the phone starts.
    pub removing: bool,
}

/// 拼音输入：开没开、正在打的串、候选翻到第几页。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinyin {
    /// 中文模式开着（键盘上那条的「中/EN」键切）。
    pub on: bool,
    /// 正在打的拼音，全是小写字母。
    pub composing: String,
    /// 候选翻到第几页，从 0 起。
    pub page: usize,
}

impl Default for Pinyin {
    /// 默认就是中文：页面本来就是中文的，一进输入框就能打拼音。以前默认关着，
    /// 而那条只在开着时才画，于是「中/EN」这个开关永远没机会按到 —— v82 的
    /// 键盘上方什么都没有，就是这个（2026-11-21）。
    fn default() -> Self {
        Pinyin { on: true, composing: String::new(), page: 0 }
    }
}

/// 录屏这一页和状态栏要的东西：在不在录、从什么时候起、写哪个文件，
/// 以及录成多大、多清楚、多少帧。
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// 正在录。
    pub on: bool,
    /// 这一段开始的时间，毫秒。
    pub since: u64,
    /// 写进去的文件，显示用。
    pub file: String,
    /// 规格，如 `1080×2400 · 30 帧`。
    pub spec: String,
    /// 已录多久，形如 `0:42`；由 `tick` 每秒换一次。
    pub elapsed: String,
    /// 写进文件的帧数，收尾时由外面报回来。
    pub frames: u64,
    /// 分辨率，[`crate::record::SCALES`] 里的第几个。
    pub scale: usize,
    /// 画质，[`crate::record::QUALITIES`] 里的第几个。
    pub quality: usize,
    /// 帧率，[`crate::record::RATES`] 里的第几个。
    pub fps: usize,
    /// 计时胶囊摆在哪儿：左上角的 dp 坐标，`None` 是默认的右上角。拖过一次
    /// 就记住，下一段还从这儿开始。
    pub pill: Option<(f32, f32)>,
    /// 按了暂停，这一段停在那儿。
    pub paused: bool,
    /// 停下的时刻，毫秒。
    pub paused_at: u64,
    /// 这一段一共停了多久，毫秒：已录时长要把它减掉。
    pub held: u64,
}

impl Default for Record {
    /// 一上来是标准档：面板的一半、中等画质、30 帧 —— 编码有富余，画面真在动。
    fn default() -> Self {
        Record {
            on: false,
            since: 0,
            file: String::new(),
            spec: String::new(),
            elapsed: String::new(),
            frames: 0,
            scale: crate::record::DEFAULT_SCALE,
            quality: crate::record::DEFAULT_QUALITY,
            fps: crate::record::DEFAULT_FPS,
            pill: None,
            paused: false,
            paused_at: 0,
            held: 0,
        }
    }
}

/// 录屏页上那三条能改的：分辨率、画质、帧率。容器只有 MP4，没得选。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordSetting {
    Scale,
    Quality,
    Fps,
}

/// 记住的一张网：名字、SSID 与保护方式；密码不在这里，后台拿名单里的它去连。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedWlan {
    pub ssid: Vec<u8>,
    pub name: String,
    pub security: Security,
}

/// 搜索框找的是哪一类东西：整台机器的功能，还是某一页里的条目。
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    #[default]
    Features,
    Apps,
    Modules,
    /// 文件管理顶栏那一枚放大镜：在当前那个文件夹里按名字找（2026-11-24）。
    Files,
}

/// The folder served to the network the phone is on: not served, served and
/// where, or why it could not be served.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Serving {
    #[default]
    Off,
    Running {
        /// The address a browser on the same network opens. `None` while no
        /// network is joined: the port is open but nothing can reach it yet,
        /// and a made-up address (`http://<phone>:8080/`) read as if it were
        /// one (2026-11-25).
        at: Option<String>,
        /// How many requests it has answered, so the page shows it is alive.
        served: u64,
    },
    Failed(String),
}

/// 一份留在机主存储里的 vbmeta 备份，页面上按这个列出。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VbmetaKept {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    pub rollback_index: u64,
    pub slot: String,
}

/// What the runtime last read from the phone's charger.
///
/// Every field is something the kernel tells: a phone that does not carry the
/// charger nodes leaves them None, and the page leaves those rows out rather
/// than showing a figure it does not have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChargeNow {
    /// The power going into the battery now, in tenths of a watt.
    pub now: Option<u32>,
    /// The most the charger has given since it was plugged in, in tenths of
    /// a watt: the number that says how fast this charge has run.
    pub most: Option<u32>,
    /// The protocol the charger negotiated, as the kernel names it: `PD_PPS`
    /// and the like. None where the phone does not say, or where nothing is
    /// plugged in.
    pub protocol: Option<String>,
    /// The most power the charger says it can give, in watts.
    pub rated: Option<u32>,
    /// The voltage the charger delivers, in microvolts.
    pub volts: Option<u64>,
    /// The current the charger delivers, in microamps.
    pub amps: Option<u64>,
}

/// The order the file manager shows a folder's entries in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Type,
}

/// 镜像页上对选中的那份镜像做的事。
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageAction {
    #[default]
    /// 整份核对过再写回它的分区。
    Restore,
    /// 删掉这份镜像。
    Delete,
}

#[derive(Clone)]
pub struct State {
    /// The language the pages speak.
    pub lang: Lang,
    /// The language was chosen on the language page, now or at an earlier
    /// start, where otherwise it is the one the system names.
    pub language_chosen: bool,
    pub dark: bool,
    /// The screen's brightness, as a share of the panel's normal maximum.
    pub brightness: f32,
    /// How long the screen stays on with nothing touched, by its place in
    /// [`SCREEN_OFF`].
    pub screen_off: usize,
    /// The clock and the times on the pages keep the time zone the
    /// installed system is set to, where that is known.
    pub follow_system_zone: bool,
    /// The time zone chosen on its pages, by its place in [`TIME_ZONES`],
    /// which the clock keeps while the system's is not followed or not
    /// known.
    pub time_zone: usize,
    /// The time zone the installed system is set to, as far as it is
    /// known: read from the data partition once it opens, and until then
    /// the one read at an earlier start, or the one the system is built to
    /// start in.
    pub system_zone: Option<SystemZone>,
    /// The time, in Unix seconds and to the minute, at which the time zone
    /// pages tell how far each zone is from UTC.
    pub now: i64,
    pub vibrate: bool,
    /// How strongly the motor taps, from 0 at the slider's left end to 1
    /// at its right.
    pub vibration: f32,
    /// A computer connected over USB is offered internal storage.
    pub file_transfer: bool,
    /// A computer connected over USB gets a root shell over adb.
    pub adb: bool,
    pub reboot: usize,
    /// What the wipe page has chosen, by place in [`WIPES`].
    pub wipe: [bool; WIPES.len()],
    /// Wiping internal storage leaves the backups kept in it.
    pub keep_backups: bool,
    /// What the factory reset page has chosen to leave of internal
    /// storage; nothing is chosen until the user chooses.
    pub reset_keep: Option<Keep>,
    /// A factory reset that keeps files leaves the second system too.
    pub keep_systems: bool,
    /// The update that holds a factory reset back, where one does.
    pub reset_hold: Option<Hold>,
    /// A factory reset that keeps files stopped once files had gone, and
    /// is still to be gone on with.
    pub reset_unfinished: bool,
    /// What the wipe pages know of the data partition.
    pub sizes: Sizes,
    /// What the recovery started without, in the order the home page tells
    /// of it.
    pub missing: Vec<Missing>,
    /// The phone has a cache partition, which the wipe page then offers.
    pub cache_partition: bool,
    /// How many folders of its own the phone keeps logs in on the data
    /// partition, which erasing the logs takes in.
    pub phone_logs: usize,
    pub pattern: Vec<usize>,
    /// How far the swipe-to-confirm knob is dragged, 0 to 1.
    pub confirm: f32,
    pub install: Install,
    /// Where the package being installed comes from.
    pub source: Source,
    /// The name of the file being installed, when it is one on the phone.
    pub package_name: Option<String>,
    /// What the install script last run showed, its latest lines.
    pub script_output: Vec<String>,
    /// A zip's install script runs only if the zip was signed with one of
    /// the phone's update keys.
    pub check_signature: bool,
    /// The phone keeps its recovery in a partition of each slot, which the
    /// install page then offers to keep Skyward in.
    pub recovery_partitions: bool,
    /// Skyward goes back into the recovery partitions an install writes
    /// over.
    pub keep_recovery: bool,
    /// How Skyward went back into the recovery partitions the install
    /// wrote over, where it did.
    pub reflash: Option<Reflash>,
    /// The mount page's partitions, as the runtime last read them, or why
    /// it could not.
    pub mounts: Result<Vec<MountRow>, String>,
    pub mount_failure: Option<MountFailure>,
    /// Which of [`BACKUP_PARTS`] a backup takes.
    pub backup: [bool; 5],
    /// Where a backup goes.
    pub backup_to: Place,
    pub compress: bool,
    pub verify: bool,
    /// What the backup made next is called, and what is noted of it; none
    /// where nothing was typed.
    pub backup_name: Option<String>,
    pub backup_note: Option<String>,
    /// A backup's name and note as they are typed on their page.
    pub naming: Option<Naming>,
    /// The backups found, newest first, those that cannot be read last.
    pub backups: Vec<BackupEntry>,
    /// The backup the restore page shows, as it was found, and which of its
    /// parts to restore.
    pub restore: Option<(BackupEntry, [bool; 5])>,
    /// Backing up or restoring under way, or how it last ended.
    pub backup_job: Option<BackupJob>,
    /// Which logs to export, by place in [`LOGS`].
    pub logs: [bool; LOGS.len()],
    /// Which of the logs that are not always there the phone has now.
    pub log_sources: LogSources,
    /// Where the logs go: 0 for the temporary folder, 1 for internal
    /// storage.
    pub logs_to: usize,
    /// What the phone's boot control holds of the slots, as the runtime
    /// last read it for the slot or reboot page, or why it could not.
    pub boot_slots: Option<Result<BootSlots, String>>,
    /// The slot picked on the slot page to start next; with none picked,
    /// the page shows the one the boot control starts next.
    pub next_slot: Option<Slot>,
    /// The phone has what a second system needs: boot and init_boot
    /// partitions in both slots, which a switch writes, and recovery
    /// partitions apart from them, which keep Skyward through it.
    pub dual_boot: bool,
    /// The systems, as the runtime last read them, or why it could not;
    /// none until it has.
    pub systems: Option<Result<Overview, String>>,
    /// The system picked on the systems page to start next; with none
    /// picked, the page shows the one that starts.
    pub system_pick: Option<Who>,
    /// Work on the systems under way.
    pub systems_work: Option<SystemsWork>,
    /// Why the second system's start stopped, as its first program told
    /// it, which the systems page shows.
    pub system_notice: Option<String>,
    /// Where the data partition stands, and what is typed at the screen
    /// lock its users' own files wait on.
    pub data: Data,
    pub code: String,
    /// How the phone's secure hardware turned down the last try at that
    /// screen lock, until another is begun or the wait it asks for is
    /// over.
    pub turned_down: Option<TurnedDown>,
    /// What is typed in the search field.
    pub search: Line,
    /// The on-screen keyboard's layer.
    pub layer: Layer,
    /// The keys of the on-screen keyboard fingers hold down, and the choice
    /// of a list open over the page a finger holds down.
    pub held: Vec<Action>,
    /// The folder the file manager shows.
    pub files: Folder,
    /// The folder of internal storage a file to install is chosen in, its
    /// path from the top of the storage.
    pub storage: Folder,
    /// The USB drive plugged in, as the runtime last found it, and the
    /// folder of it a file to install is chosen in, its path from the top
    /// of the drive.
    pub usb_drive: Option<UsbDrive>,
    pub drive: Folder,
    /// The entry the file page describes.
    pub file: Option<FileRow>,
    pub fastboot: Fastboot,
    pub erase: Erase,
    pub asked: Asked,
    /// The entries of the folder shown that are ticked, by name, while the
    /// file manager has its entries ticked to copy, move or delete several
    /// at once.
    pub ticked: Option<BTreeSet<String>>,
    /// The list of what can be done in the folder shown is open under the
    /// round button that opens it.
    pub folder_menu: bool,
    /// The entries picked to copy or move, while a folder for them is
    /// looked for.
    pub clip: Option<Clip>,
    /// What is typed as an entry's new name, or as the name of a folder or
    /// a file to make.
    pub new_name: Line,
    /// The text file the editor page shows, as typed so far.
    pub editor: Option<Editor>,
    /// The text last cut or copied in the editor, kept to put in again
    /// there or in another file.
    pub text_clip: Option<String>,
    /// Deleting the entry the file page shows, or the backup the restore
    /// page shows, was asked for; a swipe confirms it.
    pub asking_delete: bool,
    /// A copy or move waiting on what to do with the names taken where it
    /// goes, and those names.
    pub clash: Option<Clash>,
    /// Work on files under way, or how it last ended.
    pub job: Option<FileJob>,
    /// Giving the data partition's files their SELinux labels under way, or
    /// how it last ended.
    pub relabel: Option<RelabelJob>,
    /// The filesystem page's partitions, as the runtime last read them, or
    /// why it could not; none until it has.
    pub filesystems: Option<Result<Vec<FsRow>, String>>,
    /// Which of them the page for one shows, and what it is to do to it:
    /// a repair, which leaves what it holds as it is, until another is
    /// chosen.
    pub fs_chosen: usize,
    pub fs_action: FsAction,
    /// Work on whole partitions under way, or how it last ended.
    pub part_work: Option<PartWork>,
    /// Where an update the system installed stands, as the runtime last
    /// read it.
    pub update: Standing,
    /// The WLAN, as the runtime last told it; none on a phone whose WLAN the
    /// recovery does not bring up.
    pub wlan: Option<Wlan>,
    /// The WLAN's switch as it was last turned, which is kept between
    /// starts: the WLAN comes on again with the recovery where it was on.
    pub wlan_on: bool,
    /// The networks joined before, kept between starts with what each was
    /// joined with, the one joined last first.
    pub saved: SavedNetworks,
    /// The networks kept that are not joined by themselves again until the
    /// recovery starts anew: those the user left, and those that refused
    /// the password kept for them.
    pub left: Vec<Vec<u8>>,
    /// The network the pages last asked the runtime to join, while it is
    /// the one being joined or the runtime has yet to tell of it; no other
    /// is joined by itself meanwhile.
    pub asked_join: Option<AskedJoin>,
    /// The network the password page is for, and what is typed there.
    pub joining: Option<Network>,
    /// The network the details page is of, as it was found.
    pub details: Option<Network>,
    /// The network the page that adds one is adding.
    pub adding: Option<Adding>,
    /// The password typed on the password page or the page that adds a
    /// network, and whether it shows.
    pub password: Line,
    pub show_password: bool,
    /// The phone maker's update server is known, and the update page asks
    /// it.
    pub update_server: bool,
    pub check: Check,
    pub have: Have,
    /// Downloading the newest system's full package, or how that last
    /// ended.
    pub download: Option<DownloadJob>,
    pub skyward_check: SkywardCheck,
    /// Updating Skyward, or how that last ended.
    pub skyward_job: Option<SkywardJob>,
    /// How fast data went over the network joined in the last second.
    pub traffic: Traffic,
    /// 主题：0 亮、1 暗、2 柔光、3 暗光（2026-11-28）。
    pub theme: u8,
    /// 自定义的强调色（R,G,B）；没有就用主题自带的（2026-11-28）。
    pub accent: Option<(u8, u8, u8)>,
    /// 自定义的背景色（R,G,B）；没有就用主题自带的（2026-11-28）。
    pub background: Option<(u8, u8, u8)>,
    /// 主题颜色页那几块开着没有：壁纸那一块的滑杆、强调色、页面背景、
    /// 磁贴底色（2026-11-28 主人要求可折叠）。
    pub palette_open: [bool; 4],
    /// 控制中心磁贴的底色（R,G,B）；没有就用主题自带的（2026-11-28）。
    pub tile_tint: Option<(u8, u8, u8)>,
    pub wallpaper_dim: f32,
    /// 壁纸缩放：1.0 刚好铺满，越大越放大（2026-11-28）。
    pub wallpaper_zoom: f32,
    /// 取原图哪一块：0..1，0.5 居中（2026-11-28）。
    pub wallpaper_pan_x: f32,
    pub wallpaper_pan_y: f32,
    /// 前景有多实：0 全透（只剩壁纸），1 全不透明。页面上的字压在壁纸
    /// 那一层薄纱上，太薄了字就压不住，所以这一根交给主人自己定
    /// （2026-11-28）。
    pub foreground: f32,
    /// 自己指定的壁纸文件夹：里面的图都拿来当壁纸（2026-11-28）。
    pub wallpaper_dir: String,
    /// 那个文件夹里找出来的图，存的是完整路径。
    pub wallpaper_dir_files: Vec<String>,
    /// 列那个文件夹时出的错，没有就是 `None`。
    pub wallpaper_dir_note: Option<String>,
    /// 选的是哪个文件（有它就压过内置那四张）。
    pub wallpaper_file: Option<String>,
    /// 输路径那一页的草稿。
    pub wallpaper_dir_edit: Line,
    /// 解码好的壁纸，跟 `wallpaper` 对上才算数。
    pub wallpaper_paper: Option<crate::wallpaper::Wallpaper>,
    /// 原图（按屏幕大小铺满、还没缩放/平移过的）：缩放与平移滑杆每动一下
    /// 都从它重新采一次，不能在已经缩放过的图上再缩一次（2026-11-28）。
    pub wallpaper_original: Option<crate::wallpaper::Wallpaper>,
    /// 挑壁纸页那几张缩略图，每张只解一次（2026-11-28）。
    pub wallpaper_thumbs: std::collections::BTreeMap<usize, crate::wallpaper::Wallpaper>,
    /// 手指还按在亮度滑杆上时，面板照旧停在这个值上：拖动的那几十帧一次也
    /// 不写背光，抬手才写最终值（2026-12-12：每帧写面板会爆闪，两端还会出
    /// 黑直角）。
    pub brightness_held: Option<f32>,
    /// 上一次解出来的锁屏是哪一种（图案 / 数字 / 混合），存在 /metadata 上，
    /// 这次起来先用它画键盘：不然一台混合密码的机器每次都先弹数字键盘，
    /// 等锁类型读出来再换成 26 键（2026-12-02 用户报）。
    pub lock_hint: Option<crate::app::decrypt::Keys>,
    /// 首页条目的自定义名字：`Entry::id()` → 名字；没在里面的用页面自带的名字。
    pub entry_names: std::collections::BTreeMap<String, String>,
    /// 首页顶上那个大字；空着就是 Skyward。
    pub home_title: String,
    /// 改它的时候输入框里的字（2026-11-27）。
    pub home_title_edit: Line,
    /// 存储里的布局文件；还没读过是 `None`。
    pub layouts: Option<Result<Vec<crate::layout::File>, String>>,
    /// 挑布局位置时正在看的目录，以及这是在挑导出位置（真）还是挑要导入
    /// 的文件（假）（2026-11-27）。
    pub layout_dir: Folder,
    pub layout_exporting: bool,
    /// 「其他」摆在分组之间的哪个位置：`None` 是末尾（老设置就是这样）。
    /// 它在首页与排序页都能上下挪，但不能删：删掉的分组的条目都落到这里。
    pub home_rest_at: Option<usize>,
    /// 正在改名的那一条，以及名字页输入框里的字（2026-11-27）。
    pub entry_edit: Option<Entry>,
    pub entry_name: Line,
    /// 文件传输的服务此刻是否真的在跑：首页开关只说要什么，这一项说实际。
    /// 由 ui.rs 每轮写回（2026-11-27）。
    pub transfer_running: bool,
    /// 正在等确认、或正在解开的那个模块包的路径。模块不进 installer
    /// 那套流程（它的 update-binary 是给 Magisk 跑的），但确认页上的
    /// 滑条与它记着的这个路径，让「滑过才装」和刷机包一样（2026-12-12）。
    pub module_zip: Option<String>,
    /// How far the bar on the installing page is drawn, 0 to 1: it follows
    /// what the installer reports a moment behind rather than jumping to
    /// it, so that a count written every thirty seconds still reads as one
    /// long job (2026-11-20).
    pub install_share: f32,
    /// The bytes a second the install is going at, as its reports tell.
    pub install_rate: f32,
    /// What update_engine is doing, its latest lines, the newest last: the
    /// page shows them under the bar and lets the older ones go up out of
    /// sight, so a nine-gigabyte package reads as work still going on.
    pub install_log: Vec<String>,
    /// What became of the phone's root as the update was installed: put
    /// back into the boot image it wrote, left for its own manager to
    /// patch, or missed (2026-11-20).
    pub root: Option<skyward_install::root::Rooted>,
    /// 装东西之前至少要有的电量，百分比；电池低于它就不开始。
    pub min_battery: u8,
    /// `by-name` 里的分区，名字与大小；还没读回来时是 `None`，读失败是
    /// `Some(Err)`，页上把原因写出来。
    pub partitions: Option<Result<Vec<(String, u64)>, String>>,
    /// 分区页上选中的那个分区，按它在分区表里的位置。
    pub dump_pick: Option<usize>,
    /// 备份文件夹里已有的分区镜像，新的在前。
    pub image_copies: Option<Result<Vec<ImageCopy>, String>>,
    /// 镜像页上选中的那份，按它在清单里的位置。
    pub image_pick: Option<usize>,
    /// 对选中的那份做什么：写回还是删除。
    pub image_action: ImageAction,
    /// Whether this build offers to update itself, as its device says.
    pub updates: bool,
    /// The modules installed for the phone's own system, read when the page
    /// opens: the folder each sits in, what its module.prop says of it, and
    /// whether it is switched on.
    pub modules: Option<Result<Vec<ModuleRow>, String>>,
    /// The module the detail page shows, by its place in the list.
    pub module_at: Option<usize>,
    /// The apps installed in the data partition, read when the page opens.
    pub apps: Option<Result<Vec<crate::app::dataapp::DataApp>, String>>,
    /// The app the detail page shows, by its place in the list.
    pub app_at: Option<usize>,
    /// 从系统应用页点进详情时记的是它的下标（同步自 Ff428，2026-11-28）。
    pub sys_at: Option<usize>,
    /// Each app's icon as pixels ready to draw: width, height and RGBA, the
    /// same order as `apps`.
    pub app_icons: Vec<(u32, u32, Vec<u8>)>,
    /// 模块管理这一页看到的第几屏。
    pub module_page: usize,
    /// 应用管理这一页看到的第几屏（一屏装不下一百多个应用）。
    pub app_page: usize,
    /// 应用管理当前显示哪一类：用户应用或系统应用。
    pub apps_scope: AppsScope,
    /// 系统分区的预装应用，只读页用；没有读过就是 None。
    pub sys_apps: Option<Vec<crate::app::dataapp::DataApp>>,
    /// 只读页看到第几屏。
    pub sys_page: usize,
    /// 系统应用详情页显示的是哪一个：有了它，详情页就从系统应用里取，
    /// 没有就从用户应用里取。
    pub app_disabled: Option<std::collections::BTreeMap<String, bool>>,
    /// 系统停止/启用的请求排着队，下次系统启动后执行。
    pub app_state_queued: std::collections::BTreeMap<String, bool>,
    /// 槽位是从「当前运行的系统」推出来的，不是问启动控制问到的：那一刻
    /// 它没起来，页面得说明白（2026-11-23）。
    pub slot_from_running: bool,
    /// 点过多少次翻页：用来判断点击到底有没有进来。
    pub app_page_taps: u32,
    /// 进过多少次应用管理这一页。
    pub app_arrivals: u32,
    /// 上一次落在翻页键上的点击：坐标与方向，用来核对是不是点错了键。
    pub page_tap: Option<(f32, f32, i32)>,
    /// 点在翻页那一条带上却没命中任何控件时的坐标。
    pub page_miss: Option<(f32, f32)>,
    /// 点在翻页带上却没命中时记下的意图：右半边 +1，左半边 -1。等翻页键画出来再执行。
    pub page_pending: Option<i32>,
    /// 应用管理里等确认卸载的那个应用。
    pub app_confirm: Option<usize>,
    /// 模块管理里等确认卸载的那个模块。
    pub module_confirm: Option<usize>,
    /// A copy or a move waiting to be told where it goes: the phone or the
    /// drive, asked before the folder it lands in is walked to.
    pub place_ask: Option<crate::app::FileOp>,
    /// How far the ring about the decrypt page's sign has turned, 0 to 1.
    pub data_phase: f32,
    /// How far opening the data partition has come, 0 to 1, as the work last
    /// reported it. The bar on the page runs toward it and never past it by
    /// much, so that it cannot promise work that is not done.
    pub data_reported: f32,
    /// Where that bar stands, 0 to 1: it only ever moves forward.
    pub data_progress: f32,
    /// Whether the phone's own parts -- its partitions, its drivers and its
    /// services -- are up. The decrypt page says it waits for them until they
    /// are, rather than that it is at the partition.
    pub prepared: bool,
    /// 搜索页在找什么：功能，还是应用、模块列表里的条目。
    pub search_scope: SearchScope,
    /// 搜索页与终端页的键盘摆着没有：点输入区摆出来，按键盘上的「搜索」
    /// /「回车」收回去，手指上下划一把也收回去。收起来时整页都让给内容，
    /// 手指滚得动（2026-11-30 用户报：文件搜索页键盘一直占着下半屏；
    /// 后来说「划动屏幕，键盘要收回去」「搜索界面和终端都这样呼出键盘」）。
    pub keys_up: bool,
    /// 拼音输入的状态，键盘上方那条读它。
    pub pinyin: Pinyin,
    /// 录屏的状态，页面与状态栏读它。
    pub record: Record,
    /// 控制中心摆着哪些磁贴，按摆的顺序；没存过时是 [`DEFAULT`] 那十二个。
    pub tiles: Vec<Tile>,
    /// The folder the OTG page shows.
    pub otg: Folder,
    /// The screen lock is about to be kept, and the risk of keeping it is
    /// shown before it is.
    pub asking_remember: bool,
    /// The entry the file page shows was opened on the OTG page, so its path
    /// is measured from the top of the drive rather than the owner's storage.
    pub file_on_drive: bool,
    /// The date the lock screen shows under the clock, as the phone's own
    /// lock screen shows it.
    pub date: String,
    /// The order the file manager shows entries in, kept between starts.
    /// 排序那一组收进了面板里：面板开着没有（2026-11-24）。
    pub sort_panel: bool,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub folders_first: bool,
    /// 新建文件夹时打进去的名字。
    pub folder_name: String,
    /// 认不出是什么的镜像：它在这一台上的完整路径，等着挑一个分区写进去。
    pub raw_image: Option<String>,
    /// The picture the phone shows for its owner, and the name it gives
    /// itself: both are on the encrypted data partition, so they come once it
    /// is open, and the home page shows a row of them once they do.
    pub avatar: Option<crate::avatar::Avatar>,
    pub device_name: Option<String>,
    /// The file manager is choosing several entries: the names it has chosen,
    /// in the folder it shows.
    pub choosing: bool,
    pub chosen: std::collections::BTreeSet<String>,
    /// Deleting the entries chosen was asked for: their full paths, waiting on
    /// the swipe that confirms it.
    pub asking_many: Option<Vec<String>>,
    /// What the runtime last read from the charger: the power it delivers,
    /// the protocol it negotiated, and the most it has given this charge.
    pub charge: ChargeNow,
    /// The battery's temperature in tenths of a degree, as the charge page
    /// last read it, which the battery card shows.
    pub battery_temp: Option<i32>,
    /// Whether the kernel's own node says the battery passed its check, which
    /// is what decides the current the charge may draw.
    pub fast_charge_kernel: bool,
    /// How fast the phone is let to charge, as the page offers it.
    pub charge_mode: ChargeMode,
    /// Whether the charge is stepped down when the battery gets too warm, and
    /// how warm is too warm in whole degrees Celsius.
    pub thermal_guard: bool,
    pub thermal_limit: u8,
    /// Whether the screen lock that opened the user's files is kept for the
    /// starts that follow, so the decrypt page needs nothing typed.
    pub remember: bool,
    /// The folder served to the network, where it is served and how many
    /// requests it has answered; and whether it is being chosen, the file
    /// manager shown for it.
    pub serving: Serving,
    pub picking: bool,
    /// Both of verified boot's checks in the slot the phone runs from, as
    /// read, as the page has turned them before the swipe, and what the last
    /// write said.
    pub avb: Option<Result<(bool, bool), String>>,
    pub avb_pending: Option<(bool, bool)>,
    pub avb_notice: Option<String>,
    /// 存下来的 vbmeta 备份，新的在前。
    pub vbmeta_kept: Option<Result<Vec<VbmetaKept>, String>>,
    /// 备份、列出、写回之后的一句话。
    pub vbmeta_note: Option<String>,
    /// 选中要写回的是第几份。
    pub vbmeta_choice: Option<usize>,
    /// The address typed on the download page, how its download stands, and
    /// where the page another device types an address for it is.
    pub fetch_url: String,
    pub fetch: Fetch,
    pub fetch_portal: Option<String>,
    /// Whether the WLAN opens as the recovery starts, and whether the
    /// password of the network joined last is kept with the network itself.
    pub wlan_auto: bool,
    pub wlan_keep: bool,
    /// 记住的那些网（/metadata 里那份名单，最近用过的在前）：密码留在后台，
    /// 页面上只有名字与保护方式（2026-11-24）。到了有其中一张的地方，点一下
    /// 就用记住的密码连它。
    pub wlan_saved: Vec<SavedWlan>,
    /// 手动 IP：勾了就用 `static_ip` 那一组，不勾就问 DHCP（2026-11-29）。
    pub static_on: bool,
    pub static_ip: crate::settings::StaticV4,
    /// 手动 IP 页上正在打的那一格。
    pub static_field: Field,
    /// 自己建的首页分组，想建几个建几个。
    pub home_sections: Vec<Section>,
    /// 单独放在首页最上面的条目（不进任何分组）。
    pub home_top: Vec<Entry>,
    /// 没进任何分组、也不置顶的条目，落在首页最下面的「其他」里。
    pub home_rest: Vec<Entry>,
    /// 「其他」在首页折起来了，以及它的名字（空着用「其他」）。
    /// 排序页上正被拎着的那一条，以及它跟到哪儿（页面坐标里那一行的顶）。
    /// 画的时候它从列表里拿掉、单独画在手指底下（2026-11-28）。
    pub home_drag: Option<(Entry, f32)>,
    /// 排序页上一栏刚挪过：它在画面上第几个、还要从多少行外滑回来。
    /// 每 16 ms 衰减一半，滑到位就清掉（2026-11-28，照系统设置的观感）。
    /// 手动 IP 页上填的值（地址、掩码、网关、DNS），以及键盘现在进哪一格。
    /// 手动 IP 现在生效，而不是 DHCP。2026-11-27。
    /// 自己建的首页分组，想建几个建几个。2026-11-27。
    pub home_rest_collapsed: bool,
    /// 记住每一栏打开还是折着：开着就按上次的来，关掉就每次起来全折起
    /// （同步自 Ff428，2026-11-28）。
    pub home_keep_open: bool,
    pub home_rest_name: String,
    /// 排序页拎着的那一条。
    pub home_pick: Option<Entry>,
    /// 按住拖起来的那一条，和它现在画在整页的哪个 y（同步自 Ff428，
    /// 2026-11-28）。
    pub home_slide: Option<(usize, f32)>,
    /// 排序页上正被拎着的那一栏：画它的标题条时点亮，让人看得见手上有东西
    /// （2026-12-02 用户：长按拖动「没有效果」——其实是抓到了，只是没有任何
    /// 动静，直到跨过邻居才换位）。
    pub home_grab: Option<usize>,
    /// 正在改名/新建的那个分组：`None` 是新建。
    pub section_edit: Option<usize>,
    /// 二级页正在看的那一栏。
    pub section_view: Option<usize>,
    /// 改名页上打的字，与挑的图标。
    pub section_name: Line,
    pub section_icon: crate::icons::Icon,
    /// 正在给栏目图标挑的颜色（2026-11-28）。
    pub section_icon_color: Option<(u8, u8, u8)>,
    /// 名字页改的是「其他」而不是某个分组（它不能删）。2026-11-27。
    pub section_rest: bool,
    /// KernelSU 的现状：打开页时读一次，读不到时是为什么。
    pub kernel_su: Option<Result<KernelSuStatus, String>>,
    /// 页上选中的 KMI，按它在列表里的位置。
    pub kernel_su_kmi: Option<usize>,
    /// 写入 KernelSU 走到哪一步、结果如何。
    pub kernel_su_job: Option<KernelSuJob>,
    /// 本地选的内核模块（.ko）路径，没有就用 KMI 自带的。
    pub kernel_su_ko: Option<String>,
    /// Magisk 的现状。
    pub magisk: Option<Result<MagiskStatus, String>>,
    /// 写入 Magisk 走到哪一步、结果如何。
    pub magisk_job: Option<KernelSuJob>,
    /// 正在下的这一份：已下字节、总字节（不知道时 None）、每秒字节。
    pub root_bytes: Option<(u64, Option<u64>, u64)>,
    /// 在线最新的 KernelSU 与 Magisk 版本号。
    pub latest_kernelsu: Option<String>,
    pub latest_magisk: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        State {
            lang: Lang::Hans,
            language_chosen: false,
            dark: false,
            brightness: START_BRIGHTNESS,
            // Two minutes.
            screen_off: 3,
            follow_system_zone: true,
            time_zone: listed(FIRST_ZONE).expect("the first zone is one listed"),
            system_zone: None,
            now: 0,
            vibrate: true,
            vibration: SLIDER_START,
            file_transfer: true,
            adb: true,
            reboot: 0,
            wipe: [false; WIPES.len()],
            keep_backups: true,
            reset_keep: None,
            keep_systems: true,
            reset_hold: None,
            reset_unfinished: false,
            sizes: Sizes::default(),
            missing: Vec::new(),
            cache_partition: false,
            phone_logs: 0,
            pattern: Vec::new(),
            confirm: 0.0,
            install: Install::Idle,
            source: Source::Computer,
            package_name: None,
            script_output: Vec::new(),
            check_signature: false,
            recovery_partitions: false,
            keep_recovery: true,
            reflash: None,
            mounts: Ok(Vec::new()),
            mount_failure: None,
            backup: [true, true, false, false, true],
            backup_to: Place::Storage,
            compress: false,
            verify: true,
            backup_name: None,
            backup_note: None,
            naming: None,
            backups: Vec::new(),
            restore: None,
            backup_job: None,
            logs: [true; LOGS.len()],
            log_sources: LogSources::default(),
            logs_to: 0,
            boot_slots: None,
            next_slot: None,
            dual_boot: false,
            systems: None,
            system_pick: None,
            systems_work: None,
            system_notice: None,
            data: Data::Closed,
            code: String::new(),
            turned_down: None,
            search: Line::default(),
            layer: Layer::Letters,
            held: Vec::new(),
            files: Folder::new("/"),
            storage: Folder::new(""),
            usb_drive: None,
            drive: Folder::new(""),
            file: None,
            fastboot: Fastboot { running: false, link: UsbLink::Unplugged },
            erase: Erase::default(),
            asked: Asked::default(),
            ticked: None,
            folder_menu: false,
            clip: None,
            new_name: Line::default(),
            editor: None,
            text_clip: None,
            asking_delete: false,
            clash: None,
            job: None,
            relabel: None,
            filesystems: None,
            fs_chosen: 0,
            fs_action: FsAction::Repair,
            part_work: None,
            update: Standing::None,
            wlan: None,
            wlan_on: false,
            saved: SavedNetworks::default(),
            left: Vec::new(),
            asked_join: None,
            joining: None,
            details: None,
            adding: None,
            password: Line::default(),
            show_password: false,
            update_server: false,
            check: Check::Idle,
            have: Have::Nothing,
            download: None,
            skyward_check: SkywardCheck::Idle,
            skyward_job: None,
            traffic: Traffic::default(),
            theme: 0,
            accent: None,
            background: None,
            palette_open: Default::default(),
            tile_tint: None,
            wallpaper_dim: 0.0,
            wallpaper_zoom: 0.0,
            wallpaper_pan_x: 0.0,
            wallpaper_pan_y: 0.0,
            foreground: 0.0,
            wallpaper_dir: String::new(),
            wallpaper_dir_files: Vec::new(),
            wallpaper_dir_note: None,
            wallpaper_file: None,
            wallpaper_dir_edit: Line::default(),
            wallpaper_paper: None,
            wallpaper_original: None,
            wallpaper_thumbs: Default::default(),
            brightness_held: None,
            lock_hint: None,
            entry_names: Default::default(),
            home_title: String::new(),
            home_title_edit: Line::default(),
            layouts: None,
            layout_dir: Default::default(),
            layout_exporting: false,
            home_rest_at: None,
            entry_edit: None,
            entry_name: Line::default(),
            transfer_running: false,
            module_zip: None,
            install_share: 0.0,
            install_rate: 0.0,
            install_log: Vec::new(),
            root: None,
            min_battery: 0,
            partitions: None,
            dump_pick: None,
            image_copies: None,
            image_pick: None,
            image_action: Default::default(),
            updates: false,
            modules: None,
            module_at: None,
            apps: None,
            app_at: None,
            sys_at: None,
            app_icons: Vec::new(),
            module_page: 0,
            app_page: 0,
            apps_scope: Default::default(),
            sys_apps: None,
            sys_page: 0,
            app_disabled: None,
            app_state_queued: Default::default(),
            slot_from_running: false,
            app_page_taps: 0,
            app_arrivals: 0,
            page_tap: None,
            page_miss: None,
            page_pending: None,
            app_confirm: None,
            module_confirm: None,
            place_ask: None,
            data_phase: 0.0,
            data_reported: 0.0,
            data_progress: 0.0,
            prepared: false,
            search_scope: Default::default(),
            keys_up: false,
            pinyin: Default::default(),
            record: Default::default(),
            tiles: DEFAULT.to_vec(),
            otg: Default::default(),
            asking_remember: false,
            file_on_drive: false,
            date: String::new(),
            sort_panel: false,
            sort: Default::default(),
            sort_desc: false,
            folders_first: false,
            folder_name: String::new(),
            raw_image: None,
            avatar: None,
            device_name: None,
            choosing: false,
            chosen: Default::default(),
            asking_many: None,
            charge: Default::default(),
            battery_temp: None,
            fast_charge_kernel: false,
            charge_mode: Default::default(),
            thermal_guard: false,
            thermal_limit: 0,
            remember: false,
            serving: Default::default(),
            picking: false,
            avb: None,
            avb_pending: None,
            avb_notice: None,
            vbmeta_kept: None,
            vbmeta_note: None,
            vbmeta_choice: None,
            fetch_url: String::new(),
            fetch: Default::default(),
            fetch_portal: None,
            wlan_auto: false,
            wlan_keep: false,
            wlan_saved: Vec::new(),
            static_on: false,
            static_ip: Default::default(),
            static_field: Default::default(),
            home_sections: Vec::new(),
            home_top: Vec::new(),
            home_rest: crate::app::home::default_rest(),
            home_drag: None,
            home_rest_collapsed: false,
            home_keep_open: false,
            home_rest_name: String::new(),
            home_pick: None,
            home_slide: None,
            home_grab: None,
            section_edit: None,
            section_view: None,
            section_name: Line::default(),
            section_icon: Default::default(),
            section_icon_color: None,
            section_rest: false,
            kernel_su: None,
            kernel_su_kmi: None,
            kernel_su_job: None,
            kernel_su_ko: None,
            magisk: None,
            magisk_job: None,
            root_bytes: None,
            latest_kernelsu: None,
            latest_magisk: None,
        }
    }
}

impl State {

    pub fn set_modules(&mut self, rows: Result<Vec<ModuleRow>, String>) {
        self.modules = Some(rows);
    }

    pub fn set_apps(&mut self, list: Result<Vec<crate::app::dataapp::DataApp>, String>) {
        self.apps = Some(list);
    }
    /// The backups found in internal storage: how many, and the bytes
    /// those that read take.
    pub fn storage_backups(&self) -> (usize, u64) {
        let there = self.backups.iter().filter(|b| b.place == Place::Storage);
        there.fold((0, 0), |(n, bytes), b| (n + 1, bytes + b.held.as_ref().map_or(0, |h| h.size)))
    }

    /// Whether wiping internal storage leaves its backups: there are some,
    /// and the wipe page's switch keeps them.
    pub fn keeps_backups(&self) -> bool {
        self.keep_backups && self.storage_backups().0 > 0
    }

    /// The second system, where the phone holds one.
    pub fn second_system(&self) -> Option<&Other> {
        match &self.systems {
            Some(Ok(Overview { other: Some(other), .. })) => Some(other),
            _ => None,
        }
    }

    /// Whether a factory reset as the page has it set leaves the second
    /// system: there is one, files are kept, and the switch keeps it.
    pub fn keeps_systems(&self) -> bool {
        self.keep_systems && self.second_system().is_some() && matches!(self.reset_keep, Some(Keep::Storage | Keep::Backups))
    }

    /// Why the factory reset the page has set does not start yet, where
    /// anything stands in its way.
    pub fn reset_waits(&self) -> Option<ResetWaits> {
        match self.reset_keep {
            None => Some(ResetWaits::Choice),
            Some(_) if self.reset_hold.is_some() => Some(ResetWaits::Update),
            Some(Keep::Storage | Keep::Backups) if !self.data.storage_open() => Some(ResetWaits::Decrypt),
            Some(_) => None,
        }
    }

    /// The bytes wiping what the wipe page has chosen frees, as far as
    /// they are measured, and how many parts are chosen.
    pub fn wipe_chosen(&self) -> (usize, u64) {
        let chosen = WIPES.iter().zip(self.wipe).filter(|(_, on)| *on);
        chosen.fold((0, 0), |(n, bytes), (&w, _)| (n + 1, bytes + self.wipe_size(w).unwrap_or(0)))
    }

    /// The bytes wiping `w` frees, once measured: of internal storage, all
    /// but the backups that stay.
    pub fn wipe_size(&self, w: Wipe) -> Option<u64> {
        let bytes = self.sizes.of(w.part())?;
        Some(match w {
            Wipe::Media if self.keeps_backups() => bytes.saturating_sub(self.storage_backups().1),
            _ => bytes,
        })
    }

    /// The logs the page offers: the recovery's and the kernel's always,
    /// the others where the phone has them now.
    pub fn logs_offered(&self) -> Vec<Log> {
        let there = |log: &Log| match log {
            Log::Recovery | Log::Kernel => true,
            Log::System => self.log_sources.system,
            Log::LastStart => self.log_sources.kept > 0,
        };
        LOGS.into_iter().filter(there).collect()
    }

    /// The logs an export takes: those offered that are ticked.
    pub fn logs_chosen(&self) -> Vec<Log> {
        let ticked = |log: &Log| LOGS.iter().zip(self.logs).any(|(l, on)| l == log && on);
        self.logs_offered().into_iter().filter(ticked).collect()
    }

    /// The keys of the on-screen keyboard fingers hold down.
    pub fn keys_held(&self) -> Vec<Cap> {
        self.held
            .iter()
            .filter_map(|action| match action {
                Action::Type(cap) => Some(*cap),
                _ => None,
            })
            .collect()
    }

    /// The folder the list on page `screen` shows: the file manager's, or
    /// a place's to choose a file to install in.
    pub fn folder(&self, screen: Screen) -> &Folder {
        match screen {
            Screen::Files => &self.files,
            Screen::Choose(Place::Storage) => &self.storage,
            Screen::Choose(Place::UsbDrive) => &self.drive,
            other => unreachable!("{other:?} lists no folder"),
        }
    }

    pub(super) fn folder_mut(&mut self, screen: Screen) -> &mut Folder {
        match screen {
            Screen::Files => &mut self.files,
            Screen::Choose(Place::Storage) => &mut self.storage,
            Screen::Choose(Place::UsbDrive) => &mut self.drive,
            other => unreachable!("{other:?} lists no folder"),
        }
    }

    /// Whether the files of `place` can be read: internal storage once it
    /// is open, a USB drive once the runtime shows it.
    pub fn place_open(&self, place: Place) -> bool {
        match place {
            Place::Storage => self.data.storage_open(),
            Place::UsbDrive => self.usb_drive == Some(UsbDrive::Shown),
        }
    }

    /// Whether a network is joined and has given an address.
    pub fn online(&self) -> bool {
        matches!(&self.wlan, Some(Wlan { joined: Some(j), .. }) if matches!(j.stage, Joining::Connected(_)))
    }

    /// The newest system the update server told of.
    pub fn newest(&self) -> Option<&Release> {
        match &self.check {
            Check::Answered(Some(r)) => Some(r),
            _ => None,
        }
    }

    /// Whether the full package is being downloaded.
    pub fn downloading(&self) -> bool {
        self.download.as_ref().is_some_and(|d| d.outcome.is_none())
    }

    /// Skyward's newest release, as GitHub told of it.
    pub fn skyward_newest(&self) -> Option<&Newest> {
        match &self.skyward_check {
            SkywardCheck::Answered(n) => Some(n),
            _ => None,
        }
    }

    /// Whether Skyward is being updated.
    pub fn updating_skyward(&self) -> bool {
        self.skyward_job.as_ref().is_some_and(|j| j.outcome.is_none())
    }

    /// What the list open under the file manager's round button offers in
    /// the folder shown, from the top: having its entries ticked, where it
    /// lists any and none is picked already, and making a folder or a file
    /// in it.
    pub fn folder_menu_items(&self) -> Vec<Action> {
        let listed = self.files.entries.as_ref().is_ok_and(|entries| !entries.is_empty());
        let tick = (listed && self.clip.is_none()).then_some(Action::TickEntries);
        tick.into_iter().chain([Action::NewFolder, Action::NewFile]).collect()
    }

    /// What the list open under the editor's round button offers, from
    /// the top: finding and replacing, going to a line, selecting all the
    /// text, and putting in what was cut or copied, once something was.
    pub fn editor_menu_items(&self) -> Vec<EditAct> {
        let paste = self.text_clip.is_some().then_some(EditAct::Paste);
        [EditAct::Find, EditAct::Goto, EditAct::SelectAll].into_iter().chain(paste).collect()
    }

    /// Whether the phone has the page `screen`: the WLAN page where the
    /// recovery brings the phone's WLAN up, and updating Skyward where the
    /// phone also keeps its recovery in a partition of each slot.
    pub fn offers(&self, screen: Screen) -> bool {
        match screen {
            Screen::Wlan => self.wlan.is_some(),
            Screen::SkywardUpdate => self.wlan.is_some() && self.recovery_partitions,
            Screen::Systems => self.dual_boot,
            _ => true,
        }
    }
}
