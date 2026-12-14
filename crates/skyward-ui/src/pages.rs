use crate::app::{
    Action, BackupAt, BackupEnd, BackupField, BackupJob, Check, ClashChoice, Confirm, Damage, Data, Dock, DownloadEnd, EraseStop, Field, FileKind,
    FileOp, FileTask, Fold, Folder, Frame, FsAction, FsChoice, FsRow, Have, HeroArt, Hit, Install, JobEnd, Keep, Keys, LeftOut, LeftOutWhy, Log,
    Menu, Missing, Part, Pick, Place, Region, Rows,
    Screen, SkywardCheck, SkywardEnd, SkywardJob, SkywardStage, Slider, Source, State, Switch, SystemsWork, Target, UsbDrive, UsbLink, Wipe,
    ADDABLE, BACKUP_PARTS, DATA_PART, DATA_PARTITION, DOWNLOADS, FASTBOOT_CHOICES, LOGS, MEDIA_PART, SCREEN_OFF, TARGETS, TIME_ZONES, UTC, WIPES, installs, listed, slider_place, starting,
    Entry, Section, Tile, DEFAULT, TILES, from_ids, to_text, default_rest, default_sections, DEFAULT_TOP, rest_is_default, ModuleRow, ImageCopy, ImageAction, SearchScope, ChargeMode, ChargeNow, Fetch, Record, RecordSetting, Serving, VbmetaKept, SortKey, AppsScope, Pinyin, SavedWlan, KernelSuJob, KernelSuStatus, KernelSuStage, KernelSuEnd, KmiRow, MagiskStatus, SDCARD, DataApp,
    THERMAL_LIMIT_LEAST,
    THERMAL_LIMIT_MOST,
    THERMAL_LIMIT_DEFAULT,
    is_newer,
};
use crate::canvas::Canvas;
use crate::color::Rgba;
use crate::editor::{self, EditAct, EditPart, Under};
use crate::files;
use crate::fmt::{self, Verb};
use crate::font::Fonts;
use crate::geom::Rect;
use crate::lang::{same, Lang, Text};
use crate::search;
use crate::term::{self, Term};
use crate::texts;
use crate::theme::Theme;
use crate::icons::{self, Icon};
use crate::widgets::{self, Caption, Detail, DockButton, Fact, Outline, Row, Spec, SystemCard, SystemMark, Tone, Trail};
use skyward_info::{DeviceInfo, VERSION};
use skyward_install::{Outcome, Place as FlashPlace, Reflash, Refusal, Stage};
use skyward_net::download::Progress;
use skyward_net::saved::Saved;
use skyward_net::supplicant::Security;
use skyward_net::wlan::{Bands, Network, Power, Stage as Joining};
use skyward_systems::{Held, Other, Who};
use skyward_vab::{Slot, Standing};
use std::borrow::Cow;
use std::path::Path;

// The colours the stock Settings fills its icons' tiles with, the same in
// light and dark mode.
const BLUE: Rgba = Rgba::rgb(0x34, 0x82, 0xff);
const GREEN: Rgba = Rgba::rgb(0x1d, 0xcd, 0x3a);
const PURPLE: Rgba = Rgba::rgb(0x77, 0x67, 0xf9);
const SLATE: Rgba = Rgba::rgb(0x8c, 0x9d, 0xb0);
const ORANGE: Rgba = Rgba::rgb(0xff, 0x69, 0x00);
const RED: Rgba = Rgba::rgb(0xfa, 0x38, 0x2e);

/// What every page draws from: style, typefaces, the device readings, and
/// what the pages hold, from the choices made on them to where the data
/// partition stands.
pub struct Ctx<'a> {
    pub t: &'a Theme,
    pub f: &'a Fonts,
    pub info: &'a DeviceInfo,
    pub state: &'a State,
    /// The shell the terminal page shows, once one has started.
    pub term: Option<&'a Term>,
    /// The part of the page to draw; all of it if none is given. The page
    /// is laid out whole either way.
    pub band: Option<Band>,
}

/// Rows `rows` of a page, and of them the columns `cols`, each from the
/// first to one past the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub rows: (u32, u32),
    pub cols: (u32, u32),
}

pub fn render(screen: Screen, cx: &Ctx) -> Frame {
    match screen {
        Screen::Decrypt => decrypt(cx),
        Screen::Home => home(cx),
        Screen::Settings => settings(cx),
        Screen::Reboot => reboot(cx),
        Screen::Wipe => wipe(cx),
        Screen::FactoryReset => reset(cx),
        Screen::Mount => mount(cx),
        Screen::Install => install(cx),
        Screen::Choose(place) => choose(cx, place),
        Screen::Installing => installing(cx),
        Screen::About => about(cx),
        Screen::Specs => specs(cx),
        Screen::ScreenOff => screen_off(cx),
        Screen::Search => search(cx),
        Screen::Backup => backup(cx),
        Screen::Restore => restore(cx),
        Screen::RestoreBackup => restore_backup(cx),
        Screen::BackupName => backup_name(cx),
        Screen::BackupJob => backup_job(cx),
        Screen::Advanced => advanced(cx),
        Screen::Files => files(cx),
        Screen::FileInfo => file_info(cx),
        Screen::Permissions => permissions(cx),
        Screen::Editor => editor(cx),
        Screen::Unsaved => unsaved(cx),
        Screen::Terminal => terminal(cx),
        Screen::Relabel => relabel(cx),
        Screen::Filesystems => filesystems(cx),
        Screen::Filesystem => filesystem(cx),
        Screen::PartWork => part_work(cx),
        Screen::Language => language(cx),
        Screen::TimeZone => time_zone(cx),
        Screen::TimeZones(region) => time_zones(cx, region),
        Screen::Logs => logs(cx),
        Screen::Update => update(cx),
        Screen::SkywardUpdate => skyward_update(cx),
        Screen::License => license(cx),
        Screen::FontLicense => font_license(cx),
        Screen::Slot => slot(cx),
        Screen::Systems => systems(cx),
        Screen::Fastboot => fastboot(cx),
        Screen::Erase => erase(cx),
        Screen::CantStart => cant_start(cx),
        Screen::Unhandled => unhandled(cx),
        Screen::Rename => rename(cx),
        Screen::NewFolder => new_folder(cx),
        Screen::NewFile => new_file(cx),
        Screen::Clash => clash(cx),
        Screen::FileJob => file_job(cx),
        Screen::DeleteEntries => delete_entries(cx),
        Screen::Wlan => wlan(cx),
        Screen::WlanPassword => wlan_password(cx),
        Screen::WlanNetwork => wlan_network(cx),
        Screen::WlanAdd => wlan_add(cx),
        Screen::FileTransfer => file_transfer(cx),
        Screen::HomeIcon => home_icon(cx),
        Screen::KernelSuKmi => kernel_su_kmi(cx),
        Screen::Layout => layout(cx),
        Screen::PickPartition => pick_partition(cx),
        Screen::HomeSectionView => home_section_view(cx),
        Screen::KernelSu => kernel_su(cx),
        Screen::Magisk => magisk(cx),
        Screen::Record => record(cx),
        Screen::Root => root(cx),
        Screen::WallpaperBrowse => wallpaper_browse(cx),
        Screen::Shutdown => shutdown(cx),
        Screen::Tasks => tasks(cx),
        // 页面还没接上：给一个空页，别让整个 render 崩。
        _ => Frame::new(cx.t, crate::canvas::Canvas::new(1, 1), Vec::new(), "", 0.0),
    }
}

/// Label and colour of each swipe-to-confirm control: the filesystem
/// page's as `s` says what it is to do.
pub fn confirm_label(which: Confirm, s: &State) -> (&'static str, bool) {
    use texts::confirm;
    let (label, danger) = match which {
        Confirm::Filesystem => match s.fs_action {
            FsAction::Repair => (confirm::REPAIR, true),
            FsAction::Remake(_) => (confirm::CHANGE, true),
        },
        Confirm::Reboot => (confirm::REBOOT, false),
        Confirm::Edl => (confirm::ENTER_EDL, true),
        Confirm::Wipe => (confirm::WIPE, true),
        Confirm::Flash => (confirm::FLASH, true),
        Confirm::Backup => (confirm::BACK_UP, false),
        Confirm::Restore => (confirm::RESTORE, true),
        Confirm::Slot => (confirm::SWITCH, true),
        Confirm::FactoryReset => {
            let label = match s.reset_keep {
                None => confirm::FACTORY_RESET,
                Some(Keep::Storage) => confirm::RESET_KEEPING_STORAGE,
                Some(Keep::Backups) => confirm::RESET_KEEPING_BACKUPS,
                Some(Keep::Nothing) => confirm::RESET_ALL,
            };
            (label, true)
        }
        Confirm::DeleteEntry | Confirm::DeleteEntries | Confirm::DeleteBackup => (confirm::DELETE, true),
        Confirm::Install => (confirm::INSTALL, false),
        Confirm::InstallWipe => (confirm::INSTALL_AND_WIPE, true),
        Confirm::RunScript => (confirm::INSTALL, true),
        Confirm::Merge => (confirm::MERGE, true),
        Confirm::Relabel => (confirm::FIX, true),
        Confirm::SwitchSystem => (confirm::SWITCH_AND_REBOOT, false),
        Confirm::RemoveSystem => (confirm::REMOVE, true),
        Confirm::InstallSystem => (confirm::INSTALL, false),
        // 旧仓库这 6 个确认各自有文案，还没搬；先用通用的一条。
        _ => (confirm::WIPE, false),
    };
    (s.lang.pick(label), danger)
}

/// The home page's large title.
pub const HOME_TITLE: &str = "Skyward";

/// Where the phone can restart to, and what is said under the name of one
/// that wants it.
const REBOOT_TARGETS: [(Text, Option<Text>); 6] = [
    (texts::reboot::target::SYSTEM, None),
    (texts::reboot::target::RECOVERY, None),
    (same("Fastboot"), Some(texts::reboot::target::FASTBOOT_NOTE)),
    (same("Bootloader"), None),
    (same("EDL"), Some(texts::reboot::target::EDL_NOTE)),
    (texts::reboot::target::POWER_OFF, None),
];

/// A canvas for a page `h` tall in the colour `bg`, holding the rows `cx`
/// asks to be drawn.
fn sheet(cx: &Ctx, h: u32, bg: Rgba) -> Canvas {
    let w = cx.t.m.w;
    let Band { rows, cols } = cx.band.unwrap_or(Band { rows: (0, h), cols: (0, w) });
    Canvas::band(w, h, rows.0..rows.1, cols.0..cols.1, bg)
}

fn page(cx: &Ctx) -> Canvas {
    sheet(cx, cx.t.m.h, cx.t.pal.bg)
}

/// A canvas tall enough for a scrolling page; [`fit`] trims it to the content.
fn long_page(cx: &Ctx) -> Canvas {
    sheet(cx, cx.t.m.h * 3, cx.t.pal.bg)
}

/// How tall a long page whose content ends at `bottom` is: to the bottom
/// margin after it, and never shorter than one screen.
fn fitted(t: &Theme, bottom: f32) -> u32 {
    ((bottom + t.m.bottom_margin).ceil() as u32).max(t.m.h)
}

/// Trim a long page to its content plus the bottom margin, and never shorter
/// than one screen.
fn fit(c: Canvas, t: &Theme, bottom: f32) -> Canvas {
    c.crop_height(fitted(t, bottom))
}

fn hits(rects: &[Rect], actions: &[Action]) -> Vec<Hit> {
    rects.iter().zip(actions).map(|(&rect, &action)| Hit { rect, action }).collect()
}

/// Recovery home, laid out like the Settings root: title, search, a device
/// card, then grouped entries. The status bar carries the readings: the
/// slot, the data partition's lock and the battery's temperature.
pub fn home(cx: &Ctx) -> Frame {
    home_with_active(cx, None)
}

/// [`home`] with `active` screen highlighted for split-pane navigation sidebars.
pub fn home_with_active(cx: &Ctx, active: Option<Screen>) -> Frame {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    // The search bar is left room on the page and drawn over it, folding
    // away as the page scrolls up.
    let bar = Rect::new(t.m.margin, t.m.content_top, t.m.w as f32 - t.m.margin * 2.0, t.m.search_h);
    let mut y = bar.y + bar.h + t.m.after_search;
    let cards_top = y;
    let fold = Fold { bar, hint: l.pick(texts::search::HINT), span: cards_top - bar.y };
    out.push(Hit { rect: bar, action: Action::Open(Screen::Search) });

    let sub = match &i.os_version {
        Some(v) => format!("{} · {v}", i.codename),
        None => i.codename.clone(),
    };
    // Under the phone's name the card holds only what asks for something to
    // be done: a battery too low to install on, an update waiting to merge,
    // and a restart into the slot the system does not run from now.
    let low = match i.battery.as_ref().and_then(skyward_install::battery_refusal) {
        Some(Refusal::Battery { level, charging }) => Some(fmt::battery_low(l, level, charging)),
        _ => None,
    };
    let next = match (i.slot, &cx.state.boot_slots) {
        (Some(now), Some(Ok(slots))) if slots.active != now => Some(fmt::next_boot(l, slots.active, now)),
        _ => None,
    };
    let mut rows = Vec::new();
    let mut opens = Vec::new();
    if let Some((title, note)) = &low {
        rows.push(Row::new(title).icon(RED, Icon::Battery).subtitle(note).trail(Trail::None));
        opens.push(None);
    }
    if let Some(note) = fmt::snapshot_note(l, &i.snapshot) {
        rows.push(Row::new(fmt::snapshot(l, &i.snapshot)).icon(ORANGE, Icon::Layers).subtitle(note).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Update)));
    }
    if let Some((title, note)) = &next {
        rows.push(Row::new(title).icon(ORANGE, Icon::Power).subtitle(note).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Slot)));
    }
    if cx.state.system_notice.is_some() {
        let why = l.pick(texts::home::TAP_TO_SEE_WHY);
        rows.push(Row::new(l.pick(texts::systems::SECOND_FAILED)).icon(RED, Icon::Systems).subtitle(why).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Systems)));
    }
    // What the recovery started without, each with the way to the log
    // that says why.
    for missing in &cx.state.missing {
        use texts::home::missing as said;
        let title = l.pick(match missing {
            Missing::Vibration => said::VIBRATION,
            Missing::Brightness => said::BRIGHTNESS,
            Missing::Settings => said::SETTINGS,
            Missing::Details => said::DETAILS,
        });
        rows.push(Row::new(title).icon(ORANGE, Icon::Log).subtitle(l.pick(said::WHY)).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Logs)));
    }
    let card_active = if active == Some(Screen::About) {
        Some(0)
    } else {
        opens.iter().position(|open| active.is_some_and(|a| *open == Some(Action::Open(a)))).map(|k| k + 1)
    };
    let card = widgets::device_card_active(&mut c, t, f, y, &i.model, &sub, &rows, card_active);
    out.push(Hit { rect: card.rows[0], action: Action::Open(Screen::About) });
    out.extend(card.rows[1..].iter().zip(&opens).filter_map(|(&rect, open)| open.map(|action| Hit { rect, action })));
    y = card.bottom + t.m.card_gap;
    // On a phone whose WLAN the recovery brings up, the WLAN comes first
    // under the device, as on the stock settings home; with it, where the
    // phone can hold a second system, the two systems.
    let mut rows = Vec::new();
    let mut opens = Vec::new();
    if let Some(w) = &cx.state.wlan {
        rows.push(Row::new(l.pick(texts::page::WLAN)).icon(BLUE, Icon::Wlan).trail(Trail::Value(fmt::wlan_value(l, w))));
        opens.push(Action::Open(Screen::Wlan));
    }
    let starts = systems_value(cx);
    if cx.state.offers(Screen::Systems) {
        let row = Row::new(l.pick(texts::page::DUAL_BOOT)).icon(PURPLE, Icon::Systems);
        rows.push(match &starts {
            Some(value) => row.trail(Trail::Value(value)),
            None => row,
        });
        opens.push(Action::Open(Screen::Systems));
    }
    if !rows.is_empty() {
        let first_active = opens.iter().position(|open| active.is_some_and(|a| *open == Action::Open(a)));
        let first = widgets::list_active(&mut c, t, f, y, &rows, first_active);
        out.extend(hits(&first.rows, &opens));
        y = first.bottom + t.m.card_gap;
    }
    let tool_screens = [Screen::Install, Screen::Backup, Screen::Restore, Screen::Mount, Screen::Decrypt];
    let tools_active = active.and_then(|a| tool_screens.iter().position(|&s| s == a));
    let tools = widgets::list_active(&mut c, t, f, y, &[
        Row::new(l.pick(texts::page::INSTALL)).icon(GREEN, Icon::Install),
        Row::new(l.pick(texts::page::BACKUP)).icon(BLUE, Icon::Backup),
        Row::new(l.pick(texts::page::RESTORE)).icon(PURPLE, Icon::Restore),
        Row::new(l.pick(texts::page::MOUNT)).icon(SLATE, Icon::Mount),
        Row::new(l.pick(texts::page::DECRYPT)).icon(BLUE, Icon::Lock).trail(Trail::Value(fmt::data(l, &cx.state.data))),
    ], tools_active);
    out.extend(hits(&tools.rows, &tool_screens.map(Action::Open)));
    y = tools.bottom + t.m.card_gap;
    let target = l.pick(REBOOT_TARGETS[cx.state.reboot].0);
    let system_screens = [Screen::Wipe, Screen::Advanced, Screen::Settings, Screen::Reboot];
    let system_active = active.and_then(|a| system_screens.iter().position(|&s| s == a));
    let system = widgets::list_active(&mut c, t, f, y, &[
        Row::new(l.pick(texts::page::WIPE)).icon(RED, Icon::Wipe),
        Row::new(l.pick(texts::page::ADVANCED)).icon(SLATE, Icon::More),
        Row::new(l.pick(texts::page::SETTINGS)).icon(SLATE, Icon::Gear),
        Row::new(l.pick(texts::page::REBOOT)).icon(ORANGE, Icon::Power).trail(Trail::Value(target)),
    ], system_active);
    out.extend(hits(&system.rows, &system_screens.map(Action::Open)));
    // However little it holds, the page scrolls far enough to fold its bar
    // away.
    let height = fitted(t, system.bottom).max(t.m.h + fold.span.ceil() as u32);
    Frame { back: false, fold: Some(fold), ..Frame::new(t, c.crop_height(height), out, HOME_TITLE, cards_top) }
}

/// What the home page says beside its entry to the systems: the one that
/// starts, where a second system is installed, once they are read.
fn systems_value(cx: &Ctx) -> Option<String> {
    let l = cx.state.lang;
    match &cx.state.systems {
        Some(Ok(systems)) => Some(match (&systems.other, starting(systems)) {
            (None, _) => l.pick(texts::home::NO_SECOND_SYSTEM).into(),
            (Some(_), Who::Installed) => systems.installed.name.clone(),
            (Some(other), Who::Other) => other.name.clone(),
        }),
        _ => None,
    }
}

/// What the advanced page says beside its system update entry: a download
/// under way or waiting for the network, a newer system found, or where an
/// update the system installed stands.
fn update_value(cx: &Ctx) -> &'static str {
    let (s, l) = (cx.state, cx.state.lang);
    if let Some(job) = s.download.as_ref().filter(|job| job.outcome.is_none()) {
        return l.pick(if job.waiting { texts::update::WAITING_NETWORK } else { texts::update::DOWNLOADING });
    }
    if s.newest().is_some_and(|r| cx.info.os_version.as_deref() != Some(r.version.as_str())) {
        return l.pick(texts::update::NEW_VERSION);
    }
    fmt::update_value(l, &s.update)
}

/// Preferences, opening with the stock「显示与亮度」theme previews.
pub fn settings(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let themes = widgets::theme_picker(&mut c, t, f, l, top + t.m.dp(8.9));
    out.extend(hits(&themes.rows, &[Action::Theme { dark: false }, Action::Theme { dark: true }]));
    let mut y = widgets::section(&mut c, t, f, themes.bottom, l.pick(texts::settings::BRIGHTNESS));
    let off = fmt::screen_off(l, SCREEN_OFF[s.screen_off]);
    let below = Row::new(l.pick(texts::page::SCREEN_TIMEOUT)).trail(Trail::Value(&off));
    let slider = widgets::slider_card(&mut c, t, f, y, Caption::Sun, l.pick(texts::settings::SCREEN_BRIGHTNESS), slider_place(s.brightness), Some(below));
    out.push(Hit { rect: slider.track, action: Action::Slider(Slider::Brightness) });
    if let Some(r) = slider.below {
        out.push(Hit { rect: r, action: Action::Open(Screen::ScreenOff) });
    }
    y = widgets::section(&mut c, t, f, slider.bottom, l.pick(texts::settings::VIBRATION));
    let below = Row::new(l.pick(texts::settings::TOUCH_VIBRATION)).trail(Trail::Switch(s.vibrate));
    let vibration = widgets::slider_card(&mut c, t, f, y, Caption::Vibrate, l.pick(texts::settings::VIBRATION_INTENSITY), s.vibration, Some(below));
    out.push(Hit { rect: vibration.track, action: Action::Slider(Slider::Vibration) });
    if let Some(r) = vibration.below {
        out.push(Hit { rect: r, action: Action::Toggle(Switch::Vibrate) });
    }
    y = widgets::section(&mut c, t, f, vibration.bottom, l.pick(texts::settings::GENERAL));
    let general = widgets::list(&mut c, t, f, y, &[
        Row::new(l.pick(texts::page::LANGUAGE)).icon(BLUE, Icon::Globe).trail(Trail::Value(l.name())),
        Row::new(l.pick(texts::page::TIME_ZONE)).icon(ORANGE, Icon::Clock).trail(Trail::Value(s.zone_name())),
    ]);
    out.extend(hits(&general.rows, &[Action::Open(Screen::Language), Action::Open(Screen::TimeZone)]));
    y = widgets::section(&mut c, t, f, general.bottom, "USB");
    let usb = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::settings::FILE_TRANSFER)).icon(BLUE, Icon::Usb).trail(Trail::Switch(s.file_transfer))]);
    out.extend(hits(&usb.rows, &[Action::Toggle(Switch::FileTransfer)]));
    y = widgets::footnote(&mut c, t, f, usb.bottom, l.pick(texts::settings::FILE_TRANSFER_NOTE));
    let adb = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::settings::ADB)).icon(GREEN, Icon::Terminal).trail(Trail::Switch(s.adb))]);
    out.extend(hits(&adb.rows, &[Action::Toggle(Switch::Adb)]));
    y = widgets::footnote(&mut c, t, f, adb.bottom, l.pick(texts::settings::ADB_NOTE));
    y = widgets::section(&mut c, t, f, y, l.pick(texts::settings::DEBUGGING));
    let debug = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::page::TERMINAL)).icon(SLATE, Icon::Terminal)]);
    out.extend(hits(&debug.rows, &[Action::Open(Screen::Terminal)]));
    y = widgets::section(&mut c, t, f, debug.bottom, l.pick(texts::settings::ABOUT));
    let mut rows = vec![Row::new(l.pick(texts::page::ABOUT)).trail(Trail::Value(VERSION))];
    let mut opens = vec![Action::Open(Screen::About)];
    if s.offers(Screen::SkywardUpdate) {
        let row = Row::new(l.pick(texts::page::SKYWARD_UPDATE));
        rows.push(match skyward_value(cx) {
            Some(value) => row.trail(Trail::Value(value)),
            None => row,
        });
        opens.push(Action::Open(Screen::SkywardUpdate));
    }
    let about = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&about.rows, &opens));
    Frame::new(t, fit(c, t, about.bottom), out, l.pick(texts::page::SETTINGS), top)
}

/// What the settings page says beside its Skyward update entry: an update
/// under way, or a newer release found.
fn skyward_value(cx: &Ctx) -> Option<&'static str> {
    let (s, l) = (cx.state, cx.state.lang);
    if s.updating_skyward() {
        return Some(l.pick(texts::skyward_update::UPDATING));
    }
    match (s.skyward_newest(), &s.skyward_job) {
        (_, Some(SkywardJob { outcome: Some(SkywardEnd::Updated(_)), .. })) => Some(l.pick(texts::skyward_update::UPDATED)),
        (Some(n), _) if n.newer && n.build.is_some() => Some(l.pick(texts::update::NEW_VERSION)),
        _ => None,
    }
}

/// How long the screen stays on with nothing touched, opened from the
/// settings.
pub fn screen_off(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let labels = SCREEN_OFF.map(|ms| fmt::screen_off(l, ms));
    let rows: Vec<Row> = labels.iter().enumerate().map(|(k, label)| Row::new(label).trail(Trail::Check(s.screen_off == k))).collect();
    let times = widgets::list(&mut c, t, f, top, &rows);
    let picks: Vec<Action> = (0..SCREEN_OFF.len()).map(Action::ScreenOff).collect();
    let y = widgets::footnote(&mut c, t, f, times.bottom, l.pick(texts::screen_off::NOTE));
    if SCREEN_OFF[s.screen_off].is_none() {
        widgets::footnote(&mut c, t, f, y, l.pick(texts::screen_off::STAYS_ON));
    }
    Frame::new(t, c, hits(&times.rows, &picks), l.pick(texts::page::SCREEN_TIMEOUT), top)
}

/// Mount manager: the slot's partitions, each with a switch to mount it
/// read-only or unmount it; one that programs are using says which, and
/// stays.
pub fn mount(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;

    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::mount::PARTITIONS));
    let bottom = match &s.mounts {
        Err(why) => {
            let y = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::mount::UNREADABLE)).trail(Trail::None)]).bottom;
            widgets::footnote(&mut c, t, f, y, why)
        }
        Ok(mounts) if mounts.is_empty() => widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::mount::NONE)).trail(Trail::None)]).bottom,
        Ok(mounts) => {
            let subs: Vec<String> = mounts
                .iter()
                .map(|m| match m.holders.is_empty() {
                    true => m.point.clone(),
                    false => texts::mount::in_use_by(l, &m.point, m.holders.join(l.pick(texts::list::SEPARATOR))),
                })
                .collect();
            let rows: Vec<Row> = mounts
                .iter()
                .zip(&subs)
                .map(|(m, sub)| {
                    let trail = if m.holders.is_empty() { Trail::Switch(m.mounted) } else { Trail::Text(l.pick(texts::mount::IN_USE)) };
                    Row::new(&m.base).subtitle(sub).trail(trail)
                })
                .collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            out.extend(list.rows.iter().zip(mounts).enumerate().map(|(i, (&rect, m))| {
                let action = match m.holders.is_empty() {
                    true => Action::MountToggle(i),
                    false => Action::Unavailable(l.pick(texts::mount::CANT_UNMOUNT_IN_USE)),
                };
                Hit { rect, action }
            }));
            let y = match &s.mount_failure {
                Some(failure) => widgets::footnote(&mut c, t, f, list.bottom, &fmt::mount_failure(l, failure)),
                None => list.bottom,
            };
            let about = match cx.info.slot.map(|s| s.letter()) {
                Some(slot) => texts::mount::shows_slot(l, slot),
                None => l.pick(texts::mount::SHOWS).into(),
            };
            widgets::footnote(&mut c, t, f, y, &about)
        }
    };

    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::MOUNT), top)
}

/// Who made the recovery, as the About page names them under its version.
const AUTHOR: &str = "© 2026 Kirk Lin";

/// About this device, modelled on the stock「我的设备」: the wordmark, the
/// version and its author over a moving colour field, and the summary,
/// hardware and link cards scrolling over it. Only the cards are drawn
/// here; the canvas is clear wherever the field shows.
pub fn about(cx: &Ctx) -> Frame {
    let (t, f) = (cx.t, cx.f);
    let m = &t.m;
    // The page is drawn whole, under the field: laid out first to learn
    // how tall it comes to, then drawn that tall.
    let (_, _, bottom) = about_cards(cx, &mut Canvas::band(m.w, m.h * 3, 0..0, 0..0, Rgba { r: 0, g: 0, b: 0, a: 0 }));
    let mut c = Canvas::new(m.w, fitted(t, bottom));
    let (out, summary_top, bottom) = about_cards(cx, &mut c);
    let canvas = fit(c, t, bottom);
    let art = HeroArt {
        wordmark: widgets::wordmark(t, f, "Skyward", m.dp(233.7), m.dp(37.8)),
        version: widgets::version_line(t, f, VERSION),
        author: widgets::author_line(t, f, AUTHOR),
        runs: canvas.runs(),
    };
    Frame { header: false, hero: Some(art), ..Frame::new(t, canvas, out, cx.state.lang.pick(texts::page::ABOUT), summary_top) }
}

/// The phone's processor by its marketing name in `l`, from the phone's
/// settings, or else by its cores.
fn soc(l: Lang, i: &DeviceInfo) -> Option<&str> {
    i.soc.as_ref().map(|n| l.among(n.hans.as_str(), n.hant.as_str(), n.en.as_str()))
}

/// The About page's cards on `c`: what touching them does, where the
/// first starts, and where the last ends.
fn about_cards(cx: &Ctx, c: &mut Canvas) -> (Vec<Hit>, f32, f32) {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let m = &t.m;
    let tone = Tone::hero(t);
    let mut out = Vec::new();

    // The storage leads on to all the specs; where it is not known, the
    // model does.
    let storage = i.storage.as_ref().map(|s| fmt::storage_used(s).unwrap_or_else(|| fmt::capacity(s.total)));
    let mut facts = vec![Fact { title: l.pick(texts::specs::MODEL), value: i.model.clone(), link: storage.is_none() }];
    if let Some(storage) = storage {
        facts.push(Fact { title: l.pick(texts::specs::STORAGE), value: storage, link: true });
    }
    let link = facts.len() - 1;
    if let Some(v) = &i.os_version {
        facts.push(Fact { title: l.pick(texts::specs::OS_VERSION), value: v.clone(), link: false });
    }
    if let Some(r) = &i.android {
        facts.push(Fact { title: l.pick(texts::specs::ANDROID_VERSION), value: r.clone(), link: false });
    }
    let summary = widgets::facts(c, t, f, m.dp(490.7), &facts, &tone);
    out.push(Hit { rect: summary.rows[link], action: Action::Open(Screen::Specs) });

    let mut specs = Vec::new();
    if let Some(processor) = soc(l, i).map(str::to_string).or_else(|| i.cpu.as_ref().map(|cpu| fmt::cpu(l, cpu))) {
        specs.push((l.pick(texts::specs::PROCESSOR), processor));
    }
    if let Some(ram) = i.ram_kib {
        specs.push((l.pick(texts::specs::RAM), fmt::ram(ram)));
    }
    if let Some(design) = i.battery.as_ref().and_then(|b| b.design) {
        specs.push((l.pick(texts::specs::BATTERY_CAPACITY), fmt::mah(design)));
    }
    if let Some(d) = i.screen {
        specs.push((l.pick(texts::specs::SCREEN_SIZE), fmt::inches(d)));
    }
    if let Some(p) = i.panel {
        specs.push((l.pick(texts::specs::RESOLUTION), fmt::panel(p)));
    }
    let y = widgets::spec_card(c, t, f, summary.bottom + m.card_gap, &fmt::model_lines(&i.model), &specs, &tone);
    let links = widgets::list_toned(c, t, f, y + m.card_gap, &[Row::new(l.pick(texts::page::SPECS)), Row::new(l.pick(texts::page::LOGS))], &tone);
    out.extend(hits(&links.rows, &[Action::Open(Screen::Specs), Action::Open(Screen::Logs)]));
    (out, summary.rows[0].y, links.bottom)
}

/// Every reading the recovery has, modelled on the stock「全部参数与信息」.
pub fn specs(cx: &Ctx) -> Frame {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let gap = t.m.card_gap;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    // This page leaves more room under the title than the settings pages.
    let top = t.m.dp(188.0);

    let mut grid = vec![Spec { icon: Outline::Phone, label: l.pick(texts::specs::MODEL), value: fmt::model_lines(&i.model) }];
    if let Some(design) = i.battery.as_ref().and_then(|b| b.design) {
        grid.push(Spec { icon: Outline::Battery, label: l.pick(texts::specs::BATTERY_CAPACITY), value: fmt::mah(design) });
    }
    let cpu = match (soc(l, i), i.cpu.as_ref().map(|cpu| fmt::cpu(l, cpu))) {
        (Some(soc), Some(cpu)) => Some(format!("{soc}\n{cpu}")),
        (Some(soc), None) => Some(soc.to_string()),
        (None, cpu) => cpu,
    };
    if let Some(cpu) = cpu {
        grid.push(Spec { icon: Outline::Chip, label: l.pick(texts::specs::PROCESSOR), value: cpu });
    }
    if let Some(ram) = i.ram_kib {
        grid.push(Spec { icon: Outline::Memory, label: l.pick(texts::specs::RAM), value: fmt::ram(ram) });
    }
    if let Some(p) = i.panel {
        grid.push(Spec { icon: Outline::Resolution, label: l.pick(texts::specs::RESOLUTION), value: fmt::panel(p) });
    }
    if let Some(d) = i.screen {
        grid.push(Spec { icon: Outline::Screen, label: l.pick(texts::specs::SCREEN_SIZE), value: fmt::inches(d) });
    }
    if let Some(storage) = &i.storage {
        grid.push(Spec { icon: Outline::Storage, label: l.pick(texts::specs::STORAGE_CAPACITY), value: fmt::capacity(storage.total) });
    }
    grid.push(Spec { icon: Outline::Tag, label: l.pick(texts::specs::CODENAME), value: i.codename.clone() });
    let mut y = widgets::spec_grid(&mut c, t, f, top, &grid);

    if let Some(v) = &i.os_version {
        y = widgets::info_card(&mut c, t, f, y + gap, &[(l.pick(texts::specs::OS_VERSION), v.clone())]);
    }
    if let Some(r) = &i.android {
        y = widgets::info_card(&mut c, t, f, y + gap, &[(l.pick(texts::specs::ANDROID_VERSION), fmt::android(l, r, i.security_patch.as_ref()))]);
    }
    let mut versions = vec![(l.pick(texts::specs::RECOVERY_VERSION), format!("Skyward {VERSION}"))];
    if let Some(kernel) = &i.kernel {
        versions.push((l.pick(texts::specs::KERNEL_VERSION), kernel.clone()));
    }
    y = widgets::info_card(&mut c, t, f, y + gap, &versions);

    let mut boot = Vec::new();
    if let Some(s) = i.slot {
        boot.push((l.pick(texts::slot::CURRENT), s.letter().to_string()));
        boot.push((l.pick(texts::page::UPDATE), fmt::snapshot(l, &i.snapshot).to_string()));
    }
    if let Some(unlocked) = i.boot.unlocked {
        let state = if unlocked { texts::specs::UNLOCKED } else { texts::specs::LOCKED };
        boot.push(("Bootloader", l.pick(state).to_string()));
    }
    if let Some(v) = &i.boot.verified {
        boot.push((l.pick(texts::specs::VERIFIED_BOOT), fmt::verified(l, v)));
    }
    boot.push((l.pick(texts::specs::DATA_PARTITION), fmt::data(l, &cx.state.data).to_string()));
    y = widgets::info_card(&mut c, t, f, y + gap, &boot);

    if let Some(b) = &i.battery {
        let mut rows = vec![(l.pick(texts::specs::LEVEL), fmt::level(l, b))];
        if let Some(v) = b.temp {
            rows.push((l.pick(texts::specs::TEMPERATURE), fmt::celsius(v)));
        }
        if let Some(v) = fmt::wear(l, b) {
            rows.push((l.pick(texts::specs::HEALTH), v));
        }
        if let Some(v) = b.cycles {
            rows.push((l.pick(texts::specs::CHARGE_CYCLES), texts::specs::cycles(l, v)));
        }
        if let Some(v) = b.voltage {
            rows.push((l.pick(texts::specs::VOLTAGE), fmt::volts(v)));
        }
        y = widgets::info_card(&mut c, t, f, y + gap, &rows);
    }

    if let Some(storage) = &i.storage {
        let total = fmt::capacity(storage.total);
        let storage = match storage.free.map(fmt::gb) {
            Some(free) => texts::specs::free_of(l, free, total),
            None => texts::specs::total_unmounted(l, total),
        };
        y = widgets::info_card(&mut c, t, f, y + gap, &[(l.pick(texts::specs::INTERNAL_STORAGE), storage)]);
    }
    let links = widgets::list(&mut c, t, f, y + gap, &[
        Row::new(l.pick(texts::page::LICENSE)).trail(Trail::Value("AGPL-3.0")),
        Row::new(l.pick(texts::page::FONTS)).trail(Trail::Value("MiSans")),
    ]);
    out.extend(hits(&links.rows, &[Action::Open(Screen::License), Action::Open(Screen::FontLicense)]));
    Frame::new(t, fit(c, t, links.bottom), out, l.pick(texts::page::SPECS), top)
}

/// The data partition and its users' own files. The page opens the
/// partition as it shows, which is how it learns each user's screen lock;
/// a user whose files wait on one is asked with the control that lock is
/// answered with, from the start.
pub fn decrypt(cx: &Ctx) -> Frame {
    let (c, l) = (page(cx), cx.state.lang);
    match &cx.state.data {
        Data::Locked { user, keys, checking } => code(cx, c, *user, *keys, *checking),
        Data::Closed | Data::Opening => data_status(
            cx,
            c,
            Icon::Lock,
            l.pick(texts::decrypt::DATA_PARTITION),
            Some(l.pick(texts::decrypt::READING_LOCK)),
            None,
        ),
        Data::Open => data_status(cx, c, Icon::Folder, l.pick(texts::decrypt::DECRYPTED), Some(l.pick(texts::decrypt::SEE_FILES)), None),
        Data::Failed(why) => data_status(cx, c, Icon::Lock, l.pick(texts::decrypt::FAILED), None, Some(why)),
        Data::Erased => data_status(cx, c, Icon::Wipe, l.pick(texts::data::ERASED), Some(l.pick(texts::decrypt::MADE_ANEW)), None),
    }
}

/// How far apart, in dp, the lines of the Decrypt page's title are where
/// it takes more than one.
const TITLE_PITCH: f32 = 32.0;

/// Where the partition stands, under its sign: a line on it, or why it
/// did not open and a way to try again; then the way off the page.
fn data_status(cx: &Ctx, mut c: Canvas, icon: Icon, title: &str, note: Option<&str>, why: Option<&str>) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let m = &t.m;
    let x = m.w as f32 / 2.0;
    let sign_cy = m.dp(150.0);
    c.fill_circle(x, sign_cy, m.dp(30.0), t.pal.card);
    icons::glyph(&mut c, icon, x, sign_cy, m.dp(40.0), t.pal.accent);
    // What stands under the title moves down by the lines the title takes.
    let room = m.w as f32 - m.title_x * 2.0;
    let more = widgets::centred(&mut c, &f.heading, title, x, sign_cy + m.dp(64.0), m.dp(24.0), m.dp(TITLE_PITCH), t.pal.text, room);
    if let Some(note) = note {
        widgets::centred(&mut c, &f.body, note, x, sign_cy + m.dp(98.0) + more, m.sub_px, m.sub_pitch, t.pal.subtitle, room);
    }
    let mut out = Vec::new();
    if let Some(why) = why {
        widgets::paragraph(&mut c, t, f, sign_cy + m.dp(88.0) + more, why);
        let again = widgets::button(&mut c, t, f, m.h as f32 * 0.62, l.pick(texts::common::TRY_AGAIN));
        out.push(Hit { rect: again, action: Action::OpenData });
    }
    let leave_cy = m.h as f32 - m.dp(64.0);
    let leave = l.pick(if matches!(cx.state.data, Data::Open | Data::Erased) { texts::common::DONE } else { texts::decrypt::NOT_NOW });
    c.text_center(&f.heading, leave, x, leave_cy, m.row_title_px, t.pal.accent);
    out.push(Hit { rect: Rect::new(x - m.dp(80.0), leave_cy - m.dp(24.0), m.dp(160.0), m.dp(48.0)), action: Action::Skip });
    Frame { header: false, ..Frame::new(t, c, out, l.pick(texts::page::DECRYPT), 0.0) }
}

/// A user's own files wait on their screen lock: the control it is
/// answered with, which takes nothing while what was entered is checked,
/// nor while the phone's secure hardware holds off further tries for a
/// time the page counts down, the control drawn at rest meanwhile. Under
/// the title the page says how the hardware turned the last try down, in
/// the colour of what went wrong.
fn code(cx: &Ctx, mut c: Canvas, user: u32, keys: Keys, checking: bool) -> Frame {
    use crate::app::TurnedDown;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let x = m.w as f32 / 2.0;
    let mut out = Vec::new();
    let title = match (keys == Keys::Pattern, user) {
        (true, 0) => l.pick(texts::decrypt::DRAW_PATTERN).to_string(),
        (true, user) => texts::decrypt::draw_pattern_of(l, user),
        (false, 0) => l.pick(texts::decrypt::ENTER_LOCK).to_string(),
        (false, user) => texts::decrypt::enter_lock_of(l, user),
    };
    let held_off = matches!(s.turned_down, Some(TurnedDown::Wait { .. }));
    let takes = !checking && !held_off;
    let (note, ink) = match s.turned_down {
        _ if checking => (l.pick(texts::decrypt::CHECKING).to_string(), t.pal.subtitle),
        None => (l.pick(texts::decrypt::TO_SEE_FILES).to_string(), t.pal.subtitle),
        Some(TurnedDown::Wrong) if keys == Keys::Pattern => (l.pick(texts::decrypt::WRONG_PATTERN).to_string(), t.pal.danger),
        Some(TurnedDown::Wrong) => (l.pick(texts::decrypt::WRONG_PASSWORD).to_string(), t.pal.danger),
        Some(TurnedDown::Later) => (l.pick(texts::decrypt::TRY_LATER).to_string(), t.pal.danger),
        Some(TurnedDown::Wait { left, .. }) => (texts::decrypt::retry_in(l, left), t.pal.danger),
    };
    let room = m.w as f32 - m.title_x * 2.0;
    let more = widgets::centred(&mut c, &f.heading, &title, x, m.dp(130.0), m.dp(24.0), m.dp(TITLE_PITCH), t.pal.text, room);
    widgets::centred(&mut c, &f.body, &note, x, m.dp(166.0) + more, m.sub_px, m.sub_pitch, ink, room);
    let mut pattern = None;
    let bottom = match keys {
        Keys::Letters => {
            let top = m.h as f32 - widgets::keyboard_height(t);
            let caps = widgets::keyboard(&mut c, t, f, l, top, s.layer, &s.keys_held(), l.pick(texts::page::DECRYPT));
            if takes {
                out.extend(caps.into_iter().map(|(rect, cap)| Hit { rect, action: Action::Type(cap) }));
            }
            if held_off {
                widgets::resting(&mut c, t, Rect::new(0.0, top, m.w as f32, widgets::keyboard_height(t)));
            }
            top
        }
        Keys::Pattern => {
            let span = m.dp(300.0);
            let cy = m.dp(300.0) + span / 2.0;
            widgets::pattern_lock(&mut c, t, x, cy, span, &s.pattern, s.turned_down.is_some());
            if takes {
                out.push(Hit { rect: Rect::new(x - span, cy - span, span * 2.0, span * 2.0), action: Action::Pattern });
                pattern = Some((x, cy, span));
            }
            // A pattern turned down shows through until it is wiped; the
            // grid rests once it is empty.
            if held_off && s.pattern.is_empty() {
                let reach = widgets::pattern_reach(t, span);
                widgets::resting(&mut c, t, Rect::new(x - reach, cy - reach, reach * 2.0, reach * 2.0));
            }
            m.h as f32 - m.dp(26.0)
        }
        Keys::Digits => {
            let top = m.h as f32 - widgets::keypad_height(t);
            let caps = widgets::keypad(&mut c, t, f, l, top, &s.keys_held());
            if takes {
                out.extend(caps.into_iter().map(|(rect, cap)| Hit { rect, action: Action::Type(cap) }));
            }
            if held_off {
                widgets::resting(&mut c, t, Rect::new(0.0, top, m.w as f32, widgets::keypad_height(t)));
            }
            top
        }
    };
    // The dots sit just above whatever types into them; a pattern is its
    // own showing of what has been drawn.
    if keys != Keys::Pattern {
        widgets::code_dots(&mut c, t, x, bottom - m.dp(92.0), s.code.chars().count());
    }
    let skip_cy = bottom - m.dp(34.0);
    c.text_center(&f.heading, l.pick(texts::decrypt::NOT_NOW), x, skip_cy, m.row_title_px, t.pal.accent);
    out.push(Hit { rect: Rect::new(x - m.dp(80.0), skip_cy - m.dp(24.0), m.dp(160.0), m.dp(48.0)), action: Action::Skip });
    Frame { header: false, pattern, ..Frame::new(t, c, out, l.pick(texts::page::DECRYPT), 0.0) }
}

/// Reboot target picker with a swipe-to-confirm control. With emergency
/// download chosen, what the phone does there and how it is brought out
/// stand above the control, which is that target's own.
pub fn reboot(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut y = widgets::section_first(&mut c, t, f, top, l.pick(texts::reboot::TO));
    let rows: Vec<Row> = REBOOT_TARGETS
        .iter()
        .enumerate()
        .map(|(k, &(title, sub))| {
            let r = Row::new(l.pick(title)).trail(Trail::Check(s.reboot == k));
            match sub {
                Some(text) => r.subtitle(l.pick(text)),
                None => r,
            }
        })
        .collect();
    let targets = widgets::list(&mut c, t, f, y, &rows);
    let picks: Vec<Action> = (0..TARGETS.len()).map(Action::RebootTarget).collect();
    out.extend(hits(&targets.rows, &picks));
    y = targets.bottom;
    if let Some(slot) = cx.info.slot {
        let next = match &s.boot_slots {
            Some(Ok(slots)) if slots.active == slot => texts::reboot::current(l, slot.letter()),
            Some(Ok(slots)) => slots.active.letter().to_string(),
            Some(Err(_)) => l.pick(texts::common::UNREADABLE).to_string(),
            None => String::new(),
        };
        y = widgets::section(&mut c, t, f, y, l.pick(texts::slot::TITLE));
        let slots = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::reboot::NEXT_BOOT)).trail(Trail::Value(&next))]);
        out.extend(hits(&slots.rows, &[Action::Open(Screen::Slot)]));
        y = slots.bottom;
    }
    let which = crate::app::reboot_confirm(TARGETS[s.reboot]);
    if which == Confirm::Edl {
        use texts::reboot::edl;
        let points = [l.pick(edl::SCREEN), l.pick(edl::COMPUTER), l.pick(edl::LEAVE)];
        y = widgets::notes(&mut c, t, f, y + t.m.card_gap, l.pick(edl::ONCE_THERE), &points);
    }
    let (label, danger) = confirm_label(which, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(which) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::page::REBOOT), top)
}

/// Installing, opened from the home page: the system on the phone now, and
/// where a package can come from.
pub fn install(cx: &Ctx) -> Frame {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut facts = Vec::new();
    if let Some(v) = &i.os_version {
        facts.push((l.pick(texts::install::CURRENT_SYSTEM), v.clone()));
    }
    if let Some(p) = &i.security_patch {
        facts.push((l.pick(texts::install::SECURITY_PATCH), fmt::patch(l, p)));
    }
    if let Some(s) = i.slot {
        facts.push((l.pick(texts::slot::CURRENT), texts::install::slot_detail(l, s.letter(), s.other().letter())));
    }
    let ways = l.pick(texts::install::WAYS);
    let y = if facts.is_empty() {
        widgets::section_first(&mut c, t, f, top, ways)
    } else {
        let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::common::THIS_PHONE));
        let y = widgets::info_card(&mut c, t, f, y, &facts);
        widgets::section(&mut c, t, f, y, ways)
    };
    let mut rows = Vec::new();
    if let Some(note) = fmt::snapshot_note(l, &i.snapshot) {
        rows.push(Row::new(fmt::snapshot(l, &i.snapshot)).icon(ORANGE, Icon::Layers).subtitle(note).trail(Trail::None));
    }
    // Internal storage opens with the data partition, which the decrypt
    // page opens or tells why it does not.
    let data = &cx.state.data;
    let (storage, from_storage) = if data.storage_open() {
        (texts::install::CHOOSE_IN_STORAGE, Action::Open(Screen::Choose(Place::Storage)))
    } else if *data == Data::Erased {
        (texts::data::ERASED, Action::Open(Screen::Decrypt))
    } else {
        (texts::decrypt::NEEDED, Action::Open(Screen::Decrypt))
    };
    // The drive's page waits for one to be plugged in, and says why one
    // that is cannot be read.
    let usb = match &cx.state.usb_drive {
        Some(UsbDrive::Shown) => texts::install::CHOOSE_ON_USB_DRIVE,
        Some(UsbDrive::Unreadable(_)) => texts::usb_drive::UNREADABLE,
        None => texts::usb_drive::WANTED,
    };
    rows.push(Row::new(install_title(l, Source::File(Place::Storage))).icon(BLUE, Icon::Phone).subtitle(l.pick(storage)));
    rows.push(Row::new(install_title(l, Source::File(Place::UsbDrive))).icon(PURPLE, Icon::UsbDrive).subtitle(l.pick(usb)));
    let sideload = l.pick(texts::install::SIDELOAD);
    rows.push(Row::new(install_title(l, Source::Computer)).icon(GREEN, Icon::Usb).subtitle(sideload));
    let methods = widgets::list(&mut c, t, f, y, &rows);
    let from_usb = Action::Open(Screen::Choose(Place::UsbDrive));
    let mut out = hits(&methods.rows[methods.rows.len() - 3..], &[from_storage, from_usb, Action::Sideload]);
    // A phone that can hold a second system installs one from here too.
    let what = l.pick(match cx.state.dual_boot {
        true => texts::install::WHAT_WITH_SECOND_SYSTEM,
        false => texts::install::WHAT,
    });
    let y = widgets::footnote(&mut c, t, f, methods.bottom, what);
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::common::OPTIONS));
    let check = Row::new(l.pick(texts::install::VERIFY_SIGNATURES)).trail(Trail::Switch(cx.state.check_signature));
    let signature = widgets::list(&mut c, t, f, y, &[check]);
    out.extend(hits(&signature.rows, &[Action::Toggle(Switch::Signature)]));
    let mut y = widgets::footnote(&mut c, t, f, signature.bottom, l.pick(texts::install::VERIFY_SIGNATURES_NOTE));
    if cx.state.recovery_partitions {
        let row = Row::new(l.pick(texts::install::FLASH_SKYWARD_AGAIN)).trail(Trail::Switch(cx.state.keep_recovery));
        let options = widgets::list(&mut c, t, f, y + t.m.card_gap, &[row]);
        out.extend(hits(&options.rows, &[Action::Toggle(Switch::KeepRecovery)]));
        y = widgets::footnote(&mut c, t, f, options.bottom, l.pick(texts::install::FLASH_SKYWARD_AGAIN_NOTE));
    }
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::INSTALL), top)
}

/// How installing from `source` is named: on the install page, and as the
/// title of the page that installs.
fn install_title(l: Lang, source: Source) -> &'static str {
    use texts::install::title;
    l.pick(match source {
        Source::Computer => title::FROM_COMPUTER,
        Source::File(Place::Storage) => title::FROM_STORAGE,
        Source::File(Place::UsbDrive) => title::FROM_USB_DRIVE,
        Source::Opened { .. } => title::FROM_FILES,
        Source::Asked { security: false } => title::SYSTEM_UPDATE,
        Source::Asked { security: true } => title::SECURITY_UPDATE,
        Source::Rescue => title::RESCUE,
    })
}

/// What a place is called at the top of its folders.
fn place_name(l: Lang, place: Place) -> &'static str {
    l.pick(match place {
        Place::Storage => texts::place::STORAGE,
        Place::UsbDrive => texts::place::USB_DRIVE,
    })
}

/// A one-line card on how things stand.
fn standing<'a>(title: &'a str, color: Rgba, icon: Icon, detail: &'a str) -> Row<'a> {
    Row::new(title).icon(color, icon).subtitle(detail).trail(Trail::None)
}

fn share(done: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (done as f64 / total as f64) as f32
    }
}

fn percent(share: f32) -> u32 {
    (share * 100.0).floor() as u32
}

/// Where an update stands, and the share of its step done when known.
fn update_stage(l: Lang, stage: Option<&Stage>) -> (String, Option<f32>) {
    match stage {
        Some(Stage::Writing { done, total }) => {
            let s = share(*done, *total);
            (texts::installing::update_writing(l, percent(s)), Some(s))
        }
        Some(Stage::Verifying { index, count, partition }) => {
            (texts::installing::update_verifying(l, partition, index + 1, count), Some(*index as f32 / *count as f32))
        }
        Some(Stage::Finishing) => (l.pick(texts::installing::UPDATE_FINISHING).into(), None),
        Some(Stage::Reflashing { done, total }) => (l.pick(texts::installing::REFLASHING).into(), Some(*done as f32 / *total as f32)),
        Some(
            Stage::Resizing | Stage::Flashing { .. } | Stage::Script { .. } | Stage::Signature { .. } | Stage::Allocating { .. } | Stage::Root { .. } | Stage::Storing,
        )
        | None => {
            (l.pick(texts::installing::GETTING_READY).into(), None)
        }
    }
}

/// Where installing a system beside the installed one stands, and the share
/// of its step done when known.
fn system_stage(l: Lang, stage: Option<&Stage>) -> (String, Option<f32>) {
    match stage {
        Some(Stage::Allocating { done, total }) => {
            let s = share(*done, *total);
            (texts::installing::system_allocating(l, percent(s)), Some(s))
        }
        Some(Stage::Root { done, total }) => {
            let s = share(*done, *total);
            let said = match done * 2 <= *total {
                true => texts::installing::system_writing(l, percent(s)),
                false => texts::installing::system_verifying(l, percent(s)),
            };
            (said, Some(s))
        }
        Some(Stage::Storing) => (l.pick(texts::installing::SYSTEM_STORING).into(), None),
        _ => (l.pick(texts::installing::GETTING_READY).into(), None),
    }
}

/// What the card says while an install script runs, and how far it is: the
/// last line the script showed and how far it says it is, then Skyward
/// going back into the recovery partitions it wrote over.
fn script_stage<'a>(l: Lang, stage: Option<&Stage>, said: &'a [String]) -> (&'a str, Option<f32>) {
    let running = l.pick(texts::installing::RUNNING_SCRIPT);
    let last = said.iter().rev().map(|line| line.trim()).find(|line| !line.is_empty()).unwrap_or(running);
    match stage {
        Some(Stage::Reflashing { done, total }) => (l.pick(texts::installing::REFLASHING), Some(*done as f32 / *total as f32)),
        Some(Stage::Script { thousandths }) => (last, Some(f32::from(*thousandths) / 1000.0)),
        _ => (last, None),
    }
}

/// How Skyward went back into the recovery partitions the install wrote
/// over, where it did.
fn reflashed(c: &mut Canvas, cx: &Ctx, y: f32) -> f32 {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    match &cx.state.reflash {
        None => y,
        Some(Reflash::Written(written)) => {
            let said = match written.as_slice() {
                [slot] => texts::installing::reflashed_one(l, slot.letter()),
                [a, b] => texts::installing::reflashed_two(l, a.letter(), b.letter()),
                other => unreachable!("a phone has two slots, and Skyward went back into {other:?}"),
            };
            widgets::footnote(c, t, f, y, &said)
        }
        Some(Reflash::Failed(why)) => {
            let y = widgets::footnote(c, t, f, y, l.pick(texts::installing::REFLASH_FAILED));
            widgets::footnote(c, t, f, y, why)
        }
    }
}

/// What the install script showed, where there is any: its heading, and
/// under it the lines as the page's long list, the last thing on the page.
fn script_output(c: &mut Canvas, cx: &Ctx, y: f32, rows: &mut Option<Rows>) -> f32 {
    let lines = &cx.state.script_output;
    if lines.is_empty() {
        return y;
    }
    let y = widgets::section(c, cx.t, cx.f, y, cx.state.lang.pick(texts::installing::SCRIPT_OUTPUT));
    *rows = Some(Rows { edges: widgets::output_edges(c, cx.t, cx.f, y, lines), action: None });
    y
}

/// The slots an image can be flashed to, each by its letter where the
/// slot the phone runs from is known.
fn pick_title(l: Lang, pick: Pick, current: Option<Slot>) -> String {
    match (pick, current) {
        (Pick::Current, Some(slot)) => texts::flash::current_slot(l, slot.letter()),
        (Pick::Current, None) => l.pick(texts::slot::CURRENT).into(),
        (Pick::Other, Some(slot)) => texts::flash::other_slot(l, slot.other().letter()),
        (Pick::Other, None) => l.pick(texts::flash::OTHER_SLOT_UNNAMED).into(),
        (Pick::Both, _) => l.pick(texts::flash::BOTH_SLOTS).into(),
    }
}

/// Installing a package step by step: receiving what the computer sends
/// with `adb sideload`, or reading the file chosen, then installing it.
pub fn installing(cx: &Ctx) -> Frame {
    let (t, s) = (cx.t, cx.state);
    // Three screens hold every step but one: an image that tells nothing of
    // where it goes lists every partition of the phone, and is drawn again
    // on a canvas as tall as the page came to.
    let (mut c, mut out, mut rows, mut bottom) = installing_on(cx, long_page(cx));
    if fitted(t, bottom) > c.h {
        (c, out, rows, bottom) = installing_on(cx, sheet(cx, fitted(t, bottom), t.pal.bg));
    }
    Frame { rows, ..Frame::new(t, fit(c, t, bottom), out, install_title(s.lang, s.source), t.m.content_top) }
}

/// The installing page drawn on `c`, which is given back with what the page
/// answers to, its long list where it has one, and where its content ends:
/// past the end of `c`, where `c` is too short for it.
fn installing_on(cx: &Ctx, mut c: Canvas) -> (Canvas, Vec<Hit>, Option<Rows>, f32) {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let (mut out, mut rows) = (Vec::new(), None);
    let top = t.m.content_top;
    let computer = s.source == Source::Computer;
    let bottom = match &s.install {
        Install::Idle | Install::Starting | Install::Ending if computer => {
            let to = if s.adb { texts::installing::TO_SIDELOAD } else { texts::installing::TO_SIDELOAD_ADB_OFF };
            let row = standing(l.pick(texts::installing::SWITCHING_USB), GREEN, Icon::Usb, l.pick(to));
            widgets::list(&mut c, t, f, top, &[row]).bottom
        }
        Install::Idle | Install::Starting | Install::Ending if s.source == Source::Rescue => {
            let to = if s.adb { texts::installing::TO_RESCUE } else { texts::installing::TO_RESCUE_ADB_OFF };
            let row = standing(l.pick(texts::installing::SWITCHING_USB), GREEN, Icon::Usb, l.pick(to));
            widgets::list(&mut c, t, f, top, &[row]).bottom
        }
        Install::Idle | Install::Starting | Install::Ending => {
            widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::installing::READING_FILE)).icon(GREEN, Icon::Install).trail(Trail::None)]).bottom
        }
        Install::Opening => {
            let opening = Row::new(l.pick(texts::installing::OPENING_DATA)).icon(GREEN, Icon::Lock).trail(Trail::None);
            let y = widgets::list(&mut c, t, f, top, &[opening]).bottom;
            asked_package(&mut c, cx, y)
        }
        Install::Locked(_) => {
            let row = standing(l.pick(texts::installing::CANT_READ_YET), ORANGE, Icon::Lock, l.pick(texts::decrypt::NEEDED));
            let y = widgets::list(&mut c, t, f, top, &[row]).bottom;
            let open = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::page::DECRYPT))]);
            out.extend(hits(&open.rows, &[Action::Open(Screen::Decrypt)]));
            let y = widgets::footnote(&mut c, t, f, open.bottom, l.pick(texts::installing::INSTALLS_ONCE_DECRYPTED));
            asked_package(&mut c, cx, y)
        }
        Install::Waiting if s.source == Source::Rescue => {
            let row = standing(l.pick(texts::installing::WAITING), GREEN, Icon::Usb, l.pick(texts::installing::CONNECT));
            let y = widgets::list(&mut c, t, f, top, &[row]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::installing::RUN_ON_COMPUTER));
            let y = widgets::info_card(&mut c, t, f, y, &[
                (l.pick(texts::installing::RESCUE_INSTALL), l.pick(texts::installing::RESCUE_INSTALL_NOTE).into()),
                ("adb rescue getprop", l.pick(texts::installing::RESCUE_GETPROP_NOTE).into()),
                ("adb rescue wipe userdata", l.pick(texts::installing::RESCUE_WIPE_NOTE).into()),
            ]);
            widgets::footnote(&mut c, t, f, y, l.pick(if s.adb { texts::installing::RESCUE_NOTE } else { texts::installing::RESCUE_NOTE_ADB_OFF }))
        }
        Install::Waiting => {
            let row = standing(l.pick(texts::installing::WAITING), GREEN, Icon::Usb, l.pick(texts::installing::CONNECT));
            let y = widgets::list(&mut c, t, f, top, &[row]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::installing::RUN_ON_COMPUTER));
            let y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::installing::SIDELOAD), l.pick(texts::installing::SIDELOAD_FILE_NOTE).into())]);
            widgets::footnote(&mut c, t, f, y, l.pick(if s.adb { texts::installing::SIDELOAD_NOTE } else { texts::installing::SIDELOAD_NOTE_ADB_OFF }))
        }
        Install::Checking { stage: Some(Stage::Signature { done, total }), .. } => {
            let read = share(*done, *total);
            let detail = texts::installing::read(l, percent(read));
            let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::installing::VERIFYING_SIGNATURE), &detail, Some(read));
            let note = l.pick(match s.source {
                Source::Computer => texts::installing::CANCEL_ENDS_SIDELOAD,
                Source::Rescue => texts::installing::CANCEL_LEAVES_RESCUE,
                Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => texts::installing::CANCEL,
                Source::File(Place::UsbDrive) | Source::Opened { drive: true } => texts::installing::CANCEL_KEEP_USB_DRIVE,
            });
            widgets::footnote(&mut c, t, f, y, note)
        }
        Install::Checking { size, .. } => {
            let detail = texts::installing::file_size(l, fmt::bytes(*size));
            let y = widgets::list(&mut c, t, f, top, &[standing(l.pick(texts::installing::READING_FILE), GREEN, Icon::Install, &detail)]).bottom;
            match s.source {
                Source::Computer | Source::Rescue => widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::KEEP_CABLE)),
                Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => y,
                Source::File(Place::UsbDrive) | Source::Opened { drive: true } => widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::KEEP_USB_DRIVE)),
            }
        }
        Install::Choosing(choice) => {
            let (name, holds) = fmt::image_kind(l, choice.kind);
            let detail = texts::installing::size_and_holds(l, fmt::bytes(choice.size), &holds);
            let y = widgets::list(&mut c, t, f, top, &[standing(name, GREEN, Icon::Install, &detail)]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::flash::PARTITION));
            // Each partition shows the room it has. One the image does not
            // fit in says so in place of what it is for, and is not there
            // to choose.
            let rooms: Vec<String> = choice.partitions.iter().map(|p| fmt::partition_room(l, p)).collect();
            let rows: Vec<Row> = choice
                .partitions
                .iter()
                .zip(&rooms)
                .enumerate()
                .map(|(k, (p, room))| match p.fits {
                    true => Row::new(&p.target.name)
                        .subtitle(fmt::partition_role(l, &p.target))
                        .trail(Trail::CheckValue(room, Some(choice.partition == Some(k)))),
                    false => Row::new(&p.target.name)
                        .subtitle(fmt::partition_short(l, &p.target))
                        .tint(t.pal.placeholder)
                        .trail(Trail::CheckValue(room, None)),
                })
                .collect();
            let parts = widgets::list(&mut c, t, f, y, &rows);
            let fitting = parts.rows.iter().zip(&choice.partitions).enumerate().filter(|(_, (_, p))| p.fits);
            out.extend(fitting.map(|(k, (&rect, _))| Hit { rect, action: Action::FlashPartition(k) }));
            match choice.chosen() {
                // Nothing is there to agree to until a partition is chosen,
                // and nothing at all where the image fits in none of them.
                None => {
                    use texts::flash;
                    let note = l.pick(match (choice.fits(), s.source) {
                        (true, Source::Computer) => flash::CHOOSE_ENDS_SIDELOAD,
                        (true, Source::Rescue) => flash::CHOOSE_LEAVES_RESCUE,
                        (true, Source::File(_) | Source::Opened { .. } | Source::Asked { .. }) => flash::CHOOSE,
                        (false, Source::Computer) => flash::NONE_FITS_ENDS_SIDELOAD,
                        (false, Source::Rescue) => flash::NONE_FITS_LEAVES_RESCUE,
                        (false, Source::File(_) | Source::Opened { .. } | Source::Asked { .. }) => flash::NONE_FITS,
                    });
                    widgets::footnote(&mut c, t, f, parts.bottom, note)
                }
                Some(chosen) => {
                    // A partition the phone has in each slot goes to the
                    // slots picked, and a logical one to the slot the phone
                    // runs from, which is shown with nothing to pick; super
                    // is in no slot.
                    let bottom = match chosen.place {
                        FlashPlace::Slotted => {
                            let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::slot::TITLE));
                            let titles = Pick::ALL.map(|p| pick_title(l, p, i.slot));
                            let rows: Vec<Row> =
                                Pick::ALL.iter().zip(&titles).map(|(p, title)| Row::new(title).trail(Trail::Check(*p == choice.pick))).collect();
                            let picks = widgets::list(&mut c, t, f, y, &rows);
                            out.extend(hits(&picks.rows, &Pick::ALL.map(Action::FlashSlots)));
                            picks.bottom
                        }
                        FlashPlace::Logical => {
                            let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::slot::TITLE));
                            let title = pick_title(l, Pick::Current, i.slot);
                            widgets::list(&mut c, t, f, y, &[Row::new(&title).trail(Trail::Check(true))]).bottom
                        }
                        FlashPlace::Single => parts.bottom,
                    };
                    let (label, danger) = confirm_label(Confirm::Flash, cx.state);
                    let track = widgets::confirm(&mut c, t, f, bottom + t.m.dp(28.0), label, danger, s.confirm);
                    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Flash) });
                    let note = l.pick(match s.source {
                        Source::Computer => texts::flash::OVERWRITES_ENDS_SIDELOAD,
                        Source::Rescue => texts::flash::OVERWRITES_LEAVES_RESCUE,
                        Source::File(_) | Source::Opened { .. } | Source::Asked { .. } => texts::flash::OVERWRITES,
                    });
                    widgets::footnote(&mut c, t, f, track.y + track.h, note)
                }
            }
        }
        Install::Confirming { version, wipe } => {
            use texts::installing::confirm;
            let (title, color, icon, detail, which) = if *wipe {
                let detail = match (version, s.cache_partition) {
                    (Some(v), true) => confirm::version_resets_with_cache(l, v),
                    (Some(v), false) => confirm::version_resets(l, v),
                    (None, true) => l.pick(confirm::UPDATE_RESETS_WITH_CACHE).into(),
                    (None, false) => l.pick(confirm::UPDATE_RESETS).into(),
                };
                (l.pick(confirm::WIPE_NEEDED).to_string(), ORANGE, Icon::Wipe, detail, Confirm::InstallWipe)
            } else {
                let title = match version {
                    Some(v) => confirm::version(l, v),
                    None => l.pick(confirm::UPDATE).into(),
                };
                let detail = match i.slot.map(|s| s.other().letter()) {
                    Some(slot) => confirm::to_slot(l, slot),
                    None => l.pick(confirm::STARTS_AFTER_REBOOT).into(),
                };
                (title, GREEN, Icon::Install, detail, Confirm::Install)
            };
            let y = widgets::list(&mut c, t, f, top, &[standing(&title, color, icon, &detail)]).bottom;
            let (label, danger) = confirm_label(which, cx.state);
            let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(which) });
            widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::installing::CANCEL_WRITES_NOTHING))
        }
        Install::Updating { version, stage, overwriting } => {
            let title = match version {
                Some(v) => texts::installing::named(l, v),
                None => l.pick(texts::installing::UPDATE).into(),
            };
            let (detail, done) = update_stage(l, stage.as_ref());
            let y = widgets::progress_card(&mut c, t, f, top, &title, &detail, done);
            let until = until_installed(l, s.source);
            let note = match i.slot.map(|s| s.other().letter()) {
                Some(slot) => texts::installing::until_and_slot(l, until, slot),
                None => until.to_string(),
            };
            let y = widgets::footnote(&mut c, t, f, y, &note);
            if *overwriting {
                widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::OVERWRITING))
            } else {
                y
            }
        }
        Install::Flashing { partition, stage } => {
            let (detail, done) = match stage {
                Some(Stage::Flashing { done, total }) => {
                    let s = share(*done, *total);
                    let detail = match done * 2 < *total {
                        true => texts::flash::writing(l, percent(s)),
                        false => texts::flash::verifying(l, percent(s)),
                    };
                    (detail, Some(s))
                }
                _ => (l.pick(texts::installing::GETTING_READY).into(), None),
            };
            let y = widgets::progress_card(&mut c, t, f, top, &texts::flash::flashing(l, partition), &detail, done);
            let keep = l.pick(match s.source {
                Source::Computer | Source::Rescue => texts::flash::KEEP_CABLE,
                Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => texts::flash::KEEP_POWER,
                Source::File(Place::UsbDrive) | Source::Opened { drive: true } => texts::flash::KEEP_USB_DRIVE,
            });
            widgets::footnote(&mut c, t, f, y, keep)
        }
        Install::SystemChoosing(choice) => {
            let detail = texts::installing::as_second_system(l, &choice.version);
            let y = widgets::list(&mut c, t, f, top, &[standing(&choice.name, PURPLE, Icon::Systems, &detail)]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::installing::ROOM));
            let sizes: Vec<String> = choice.sizes.iter().map(|&b| fmt::bytes(b)).collect();
            let least = l.pick(texts::installing::LEAST_ROOM);
            let rows: Vec<Row> = sizes
                .iter()
                .enumerate()
                .map(|(k, size)| {
                    let row = Row::new(size).trail(Trail::Check(k == choice.size));
                    if k == 0 { row.subtitle(least) } else { row }
                })
                .collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            let picks: Vec<Action> = (0..choice.sizes.len()).map(Action::SystemSize).collect();
            out.extend(hits(&list.rows, &picks));
            let y = widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::installing::ROOM_NOTE));
            let (label, danger) = confirm_label(Confirm::InstallSystem, cx.state);
            let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::InstallSystem) });
            widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::installing::CANCEL_WRITES_NOTHING))
        }
        Install::Systeming { name, stage } => {
            let (detail, done) = system_stage(l, stage.as_ref());
            let y = widgets::progress_card(&mut c, t, f, top, &texts::installing::named(l, name), &detail, done);
            widgets::footnote(&mut c, t, f, y, until_installed(l, s.source))
        }
        Install::ConfirmingScript => {
            let name = s.package_name.as_deref().unwrap_or(l.pick(texts::installing::FLASHABLE_ZIP));
            let detail = l.pick(texts::installing::SCRIPT_WARNING);
            let mut y = widgets::list(&mut c, t, f, top, &[standing(name, ORANGE, Icon::Install, detail)]).bottom;
            if let Some(note) = fmt::snapshot_script_note(l, &i.snapshot) {
                y = widgets::footnote(&mut c, t, f, y, note);
            }
            let (label, danger) = confirm_label(Confirm::RunScript, cx.state);
            let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::RunScript) });
            widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::installing::CANCEL_RUNS_NOTHING))
        }
        Install::Scripting { stage, .. } => {
            let (detail, done) = script_stage(l, stage.as_ref(), &s.script_output);
            let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::installing::SCRIPT), detail, done);
            let y = widgets::footnote(&mut c, t, f, y, until_installed(l, s.source));
            script_output(&mut c, cx, y, &mut rows)
        }
        Install::Wiping => {
            let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::wipe::WIPING), factory_reset(s), None);
            widgets::footnote(&mut c, t, f, y, l.pick(texts::wipe::KEEP_POWER))
        }
        Install::Wiped(Ok(())) => {
            let made_anew = l.pick(texts::installing::DATA_MADE_ANEW);
            let y = widgets::list(&mut c, t, f, top, &[standing(l.pick(texts::wipe::WIPED), GREEN, Icon::Wipe, made_anew)]).bottom;
            widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::MORE_COMMANDS))
        }
        Install::Wiped(Err(stop)) => {
            let (what, detail) = fmt::erase_stop(l, stop);
            let mut y = widgets::list(&mut c, t, f, top, &[standing(l.pick(texts::wipe::INCOMPLETE), RED, Icon::Wipe, &what)]).bottom;
            if let Some(d) = detail {
                y = widgets::footnote(&mut c, t, f, y, &d);
            }
            widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::MORE_COMMANDS))
        }
        Install::Finished { outcome, damage } => finished(&mut c, cx, top, outcome, damage.as_ref(), &mut out, &mut rows),
        Install::Merging { .. } | Install::Rooting { .. } => 0.0,
    };
    // What the system asked for says why, where it said.
    let bottom = match (s.source, &s.asked.reason) {
        (Source::Asked { .. }, Some(reason)) => widgets::info_card(&mut c, t, f, bottom + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]),
        _ => bottom,
    };
    (c, out, rows, bottom)
}

/// The package the system asked for, by the path it gave, at `y`.
fn asked_package(c: &mut Canvas, cx: &Ctx, y: f32) -> f32 {
    let name = cx.state.package_name.clone().unwrap_or_default();
    widgets::info_card(c, cx.t, cx.f, y + cx.t.m.dp(12.0), &[(cx.state.lang.pick(texts::installing::PACKAGE), name)])
}

/// What not to do while a package from `source` is installed.
fn until_installed(l: Lang, source: Source) -> &'static str {
    l.pick(match source {
        Source::Computer | Source::Rescue => texts::installing::UNTIL_KEEP_CABLE,
        Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => texts::installing::UNTIL_KEEP_POWER,
        Source::File(Place::UsbDrive) | Source::Opened { drive: true } => texts::installing::UNTIL_KEEP_USB_DRIVE,
    })
}

/// How an install ended, and where to go from there: another package from
/// the computer, or back to choose another file.
fn finished(
    c: &mut Canvas,
    cx: &Ctx,
    top: f32,
    outcome: &Outcome,
    damage: Option<&Damage>,
    out: &mut Vec<Hit>,
    rows: &mut Option<Rows>,
) -> f32 {
    let (t, f, source, l) = (cx.t, cx.f, cx.state.source, cx.state.lang);
    let gap = t.m.card_gap;
    use texts::installed;
    let choose_another = installed::CHOOSE_ANOTHER;
    let (again, another) = match source {
        Source::Computer => (Row::new(l.pick(installed::SEND_AGAIN)).icon(GREEN, Icon::Usb), Action::Sideload),
        Source::File(_) | Source::Opened { .. } => (Row::new(l.pick(choose_another)).icon(GREEN, Icon::Folder), Action::Back),
        Source::Asked { .. } => (Row::new(l.pick(choose_another)).icon(GREEN, Icon::Folder), Action::Open(Screen::Install)),
        Source::Rescue => (Row::new(l.pick(installed::LEAVE_RESCUE)).icon(GREEN, Icon::Usb), Action::Back),
    };
    let restart = Row::new(l.pick(installed::REBOOT_TO_SYSTEM)).icon(ORANGE, Icon::Power);
    let done = l.pick(installed::INSTALLED);
    let nothing_written = l.pick(installed::NOTHING_WRITTEN);
    match outcome {
        Outcome::Installed { slot, .. } => {
            let detail = installed::to_slot(l, slot.letter());
            let y = widgets::list(c, t, f, top, &[standing(done, GREEN, Icon::Install, &detail)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[restart]);
            out.extend(hits(&next.rows, &[Action::RebootTo(Target::System)]));
            let y = reflashed(c, cx, next.bottom);
            afterwards_of(c, cx, y, true)
        }
        Outcome::Flashed { partition, slots } => {
            let detail = match slots.as_slice() {
                [] => installed::flashed_whole(l, partition),
                [slot] => installed::flashed_one(l, partition, slot.letter()),
                [a, b] => installed::flashed_two(l, partition, a.letter(), b.letter()),
                other => unreachable!("a phone has two slots, and the image went to {other:?}"),
            };
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::FLASHED), GREEN, Icon::Install, &detail)]).bottom;
            let mut rows = vec![restart];
            let mut acts = vec![Action::RebootTo(Target::System)];
            if *partition == "recovery" {
                rows.push(Row::new(l.pick(installed::REBOOT_TO_RECOVERY)).icon(ORANGE, Icon::Power));
                acts.push(Action::RebootTo(Target::Recovery));
            }
            rows.push(again);
            acts.push(another);
            let next = widgets::list(c, t, f, y + gap, &rows);
            out.extend(hits(&next.rows, &acts));
            afterwards_of(c, cx, next.bottom, true)
        }
        Outcome::Ran { .. } => {
            let ran = l.pick(installed::SCRIPT_RAN);
            let y = widgets::list(c, t, f, top, &[standing(done, GREEN, Icon::Install, ran)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[restart, again]);
            out.extend(hits(&next.rows, &[Action::RebootTo(Target::System), another]));
            let y = reflashed(c, cx, next.bottom);
            let y = afterwards_of(c, cx, y, true);
            script_output(c, cx, y, rows)
        }
        Outcome::SystemInstalled { name } => {
            let detail = installed::second_system(l, name);
            let y = widgets::list(c, t, f, top, &[standing(done, GREEN, Icon::Systems, &detail)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[Row::new(l.pick(texts::page::DUAL_BOOT)).icon(PURPLE, Icon::Systems)]);
            out.extend(hits(&next.rows, &[Action::Open(Screen::Systems)]));
            afterwards_of(c, cx, next.bottom, true)
        }
        Outcome::Cancelled => {
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::CANCELLED), SLATE, Icon::Install, nothing_written)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[again]);
            out.extend(hits(&next.rows, &[another]));
            next.bottom
        }
        Outcome::Refused(r) => {
            let reason = fmt::refusal(l, r, &cx.info.codename, source, cx.state.zone());
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::CANT_INSTALL), ORANGE, Icon::Install, &reason)]).bottom;
            // What the system asked for and did not go in leaves the phone
            // where it was, from which it may go back to the system.
            let (rows, acts) = match source {
                Source::Asked { .. } => (vec![again, restart], vec![another, Action::RebootTo(Target::System)]),
                _ => (vec![again], vec![another]),
            };
            let next = widgets::list(c, t, f, y + gap, &rows);
            out.extend(hits(&next.rows, &acts));
            let y = widgets::footnote(c, t, f, next.bottom, nothing_written);
            afterwards_of(c, cx, y, false)
        }
        Outcome::Failed(failure) => {
            let (what, detail) = fmt::failure(l, failure, source);
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::FAILED), RED, Icon::Install, &what)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[again, restart]);
            out.extend(hits(&next.rows, &[another, Action::RebootTo(Target::System)]));
            // The package is sent again, or installed or flashed again.
            let sent = matches!(source, Source::Computer | Source::Rescue);
            let warning = match (damage, sent) {
                (Some(Damage::System), true) => l.pick(installed::damage::SYSTEM_SEND).into(),
                (Some(Damage::System), false) => l.pick(installed::damage::SYSTEM_INSTALL).into(),
                (Some(Damage::Partition(p)), true) => installed::damage::partition_send(l, p),
                (Some(Damage::Partition(p)), false) => installed::damage::partition_flash(l, p),
                (Some(Damage::Script), true) => l.pick(installed::damage::SCRIPT_SEND).into(),
                (Some(Damage::Script), false) => l.pick(installed::damage::SCRIPT_INSTALL).into(),
                (None, _) => l.pick(installed::damage::NONE).to_string(),
            };
            let mut y = widgets::footnote(c, t, f, next.bottom, &warning);
            if let Some(d) = detail {
                y = widgets::footnote(c, t, f, y, &d);
            }
            let y = reflashed(c, cx, y);
            let y = afterwards_of(c, cx, y, false);
            script_output(c, cx, y, rows)
        }
    }
}

/// What comes after an install, where it is not the user's to choose:
/// rescue waits for the computer's next command, and a package the system
/// asked for, once in, has the phone leave on its own.
fn afterwards_of(c: &mut Canvas, cx: &Ctx, y: f32, installed: bool) -> f32 {
    let l = cx.state.lang;
    let leaving = match cx.state.asked.shutdown_after {
        true => texts::installed::leaving::POWER_OFF,
        false => texts::installed::leaving::REBOOT,
    };
    match cx.state.source {
        Source::Rescue => widgets::footnote(c, cx.t, cx.f, y, l.pick(texts::installing::MORE_COMMANDS)),
        Source::Asked { .. } if installed => widgets::footnote(c, cx.t, cx.f, y, l.pick(leaving)),
        _ => y,
    }
}

/// What the wipe page lists of [`WIPES`]: the parts that hold what a user
/// keeps, then the parts the system and the apps make again.
const WIPE_GROUPS: [(Text, &[Wipe]); 2] = [
    (texts::wipe::SINGLE, &[Wipe::AppData, Wipe::Media, Wipe::Modules]),
    (texts::wipe::FREE_SPACE, &[Wipe::AppCaches, Wipe::SystemCaches, Wipe::Art, Wipe::Logs, Wipe::Updates, Wipe::Cache]),
];

/// What a factory reset that keeps nothing erases, as the page that
/// carries one out for rescue tells it.
fn factory_reset(s: &State) -> &'static str {
    s.lang.pick(match s.cache_partition {
        true => texts::wipe::factory_reset::WITH_CACHE,
        false => texts::wipe::factory_reset::WITHOUT_CACHE,
    })
}

/// A choice of the wipe page as it lists it: its title, and exactly what it
/// erases.
fn wipe_row(w: Wipe, s: &State) -> (&'static str, String) {
    use texts::wipe::{part, what};
    let l = s.lang;
    let (title, what): (Text, String) = match w {
        Wipe::Modules => (part::MODULES, l.pick(what::MODULES).into()),
        Wipe::AppData => (part::APP_DATA, l.pick(what::APP_DATA).into()),
        Wipe::Media if s.keeps_backups() => (part::MEDIA, l.pick(what::MEDIA_KEEPING).into()),
        Wipe::Media => (part::MEDIA, l.pick(what::MEDIA).into()),
        Wipe::AppCaches => (part::APP_CACHES, l.pick(what::APP_CACHES).into()),
        Wipe::SystemCaches => (part::SYSTEM_CACHES, l.pick(what::SYSTEM_CACHES).into()),
        Wipe::Art => (part::ART, l.pick(what::ART).into()),
        Wipe::Logs => match s.phone_logs {
            0 => (part::LOGS, l.pick(what::LOGS).into()),
            n => (part::LOGS, what::logs_and_own(l, n as u64)),
        },
        Wipe::Updates => (part::UPDATES, l.pick(what::UPDATES).into()),
        Wipe::Cache => (part::CACHE, l.pick(what::CACHE).into()),
    };
    (l.pick(title), what)
}

/// What to erase: a factory reset, which has a page of its own, or parts
/// on their own, each with what it takes: the parts that hold what a user
/// keeps, then the parts the system and the apps make again, the cache
/// partition among them where the phone has one. A swipe erases the parts
/// chosen.
pub fn wipe(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let chosen = |w: Wipe| s.wipe[WIPES.iter().position(|&x| x == w).expect("every choice is one of WIPES")];
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let reset = widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::wipe::RESET)).subtitle(l.pick(texts::wipe::RESET_SUB))]);
    out.extend(hits(&reset.rows, &[Action::Open(Screen::FactoryReset)]));
    let mut y = reset.bottom;
    let (backups, bytes) = s.storage_backups();
    let kept = texts::wipe::backups_kept(l, backups as u64, fmt::bytes(bytes));
    for (title, items) in WIPE_GROUPS {
        let offered = |w: &Wipe| match w {
            Wipe::Cache => s.cache_partition,
            Wipe::Modules => s.sizes.modules,
            _ => true,
        };
        let shown: Vec<Wipe> = items.iter().copied().filter(offered).collect();
        let below = widgets::section(&mut c, t, f, y, l.pick(title));
        let lines: Vec<(&str, String, String)> = shown
            .iter()
            .map(|&w| {
                let (name, sub) = wipe_row(w, s);
                (name, sub, s.wipe_size(w).map(fmt::bytes).unwrap_or_default())
            })
            .collect();
        let mut rows = Vec::new();
        let mut acts = Vec::new();
        for (&w, (name, sub, size)) in shown.iter().zip(&lines) {
            rows.push(Row::new(name).subtitle(sub).trail(Trail::CheckValue(size, Some(chosen(w)))));
            acts.push(Action::WipeItem(w));
            // Wiping internal storage leaves the backups found in it, unless
            // the switch under it is turned off.
            if w == Wipe::Media && backups > 0 {
                rows.push(Row::new(l.pick(texts::wipe::KEEP_BACKUPS)).subtitle(&kept).trail(Trail::Switch(s.keep_backups)));
                acts.push(Action::Toggle(Switch::KeepBackups));
            }
        }
        let list = widgets::list(&mut c, t, f, below, &rows);
        out.extend(hits(&list.rows, &acts));
        y = list.bottom;
    }
    let mut y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wipe::FREES_NOTE));
    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wipe::NOTE));
    if let (n @ 1.., bytes @ 1..) = s.wipe_chosen() {
        y = widgets::footnote(&mut c, t, f, y, &texts::wipe::chosen(l, n as u64, fmt::bytes(bytes)));
    }
    let (label, danger) = confirm_label(Confirm::Wipe, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Wipe) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::page::WIPE), top)
}

/// A row of the factory reset page's lists: what it names, what that is,
/// and the room it takes where that is measured.
type ResetRow = (&'static str, Cow<'static, str>, String);

/// What the factory reset the page has set to `keep` erases, in the order
/// it goes.
fn reset_wipes(s: &State, keep: Keep) -> Vec<ResetRow> {
    use texts::reset;
    use texts::wipe::{part, what};
    let l = s.lang;
    let size = |p: Part| s.sizes.of(p).map(fmt::bytes).unwrap_or_default();
    let row = |title: Text, sub: Text, size: String| -> ResetRow { (l.pick(title), l.pick(sub).into(), size) };
    let system = |other: &Other| -> ResetRow { (l.pick(part::SYSTEMS), other.name.clone().into(), size(Part::Systems)) };
    let cache = s.cache_partition.then(|| row(part::CACHE, what::CACHE, String::new()));
    let mut out = Vec::new();
    match keep {
        Keep::Nothing => {
            out.push(row(part::DATA, reset::DATA_SUB, size(Part::Data)));
            out.push(row(part::METADATA, reset::METADATA_SUB, String::new()));
            out.extend(cache);
            out.extend(s.second_system().map(system));
        }
        Keep::Storage | Keep::Backups => {
            out.push(row(part::APPS, reset::APPS_SUB, size(Part::Apps)));
            out.push(row(part::SETTINGS, reset::SETTINGS_SUB, size(Part::Settings)));
            out.push(match keep {
                Keep::Backups => {
                    let rest = s.sizes.of(Part::Media).map(|all| fmt::bytes(all.saturating_sub(s.storage_backups().1)));
                    row(part::STORAGE_REST, reset::FILES_SUB, rest.unwrap_or_default())
                }
                _ => row(part::STORAGE, reset::STORAGE_SUB, size(Part::Storage)),
            });
            if !s.sizes.others.is_empty() {
                out.push(row(reset::OTHERS, reset::OTHERS_SUB, String::new()));
            }
            if s.sizes.modules {
                out.push(row(part::MODULES, reset::MODULES_SUB, String::new()));
            }
            out.extend(s.second_system().filter(|_| !s.keeps_systems()).map(system));
            out.extend(cache);
        }
    }
    out
}

/// What a factory reset that keeps `keep` leaves of what users keep on the
/// phone; with `systems`, the second system too.
fn reset_keeps(s: &State, keep: Keep, systems: bool) -> Vec<ResetRow> {
    use texts::reset;
    use texts::wipe::part;
    let l = s.lang;
    let row = |title: Text, sub: Text| -> ResetRow { (l.pick(title), l.pick(sub).into(), String::new()) };
    let mut out = Vec::new();
    match keep {
        Keep::Storage => out.push(row(part::MEDIA, reset::FILES_SUB)),
        Keep::Backups => {
            // Locked files tell nothing of the backups in them but where
            // they are.
            let (backups, bytes) = s.storage_backups();
            let kept = match backups {
                0 => "Skyward/backups".into(),
                n => texts::wipe::backups_kept(l, n as u64, fmt::bytes(bytes)).into(),
            };
            out.push((l.pick(reset::BACKUPS), kept, String::new()));
        }
        Keep::Nothing => {}
    }
    if keep != Keep::Nothing {
        out.push(row(reset::LOCK, reset::LOCK_SUB));
    }
    if let (true, Some(other)) = (systems, s.second_system()) {
        out.push((l.pick(part::SYSTEMS), other.name.clone().into(), String::new()));
    }
    out
}

/// The rows of one of the factory reset page's lists at `y`, none of them
/// to be tapped, and where the list ends.
fn reset_rows(c: &mut Canvas, t: &Theme, f: &Fonts, y: f32, lines: &[ResetRow]) -> f32 {
    let rows: Vec<Row> = lines
        .iter()
        .map(|(title, sub, size)| {
            let row = Row::new(title).trail(Trail::Text(size));
            if sub.is_empty() { row } else { row.subtitle(sub) }
        })
        .collect();
    widgets::list(c, t, f, y, &rows).bottom
}

/// A factory reset: what it leaves of internal storage, chosen first, and
/// with files kept whether a second system stays; then what stands in its
/// way, what it erases and what it leaves, each as chosen, and a swipe that
/// carries it out.
pub fn reset(cx: &Ctx) -> Frame {
    use texts::reset;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let storage = l.pick(texts::wipe::part::MEDIA);
    let y = match s.reset_unfinished {
        true => {
            let below = widgets::paragraph(&mut c, t, f, top, l.pick(reset::UNFINISHED));
            widgets::section(&mut c, t, f, below, storage)
        }
        false => widgets::section_first(&mut c, t, f, top, storage),
    };
    let (backups, bytes) = s.storage_backups();
    let kept: Cow<str> = match backups {
        0 => l.pick(reset::KEEP_BACKUPS_SUB).into(),
        n => texts::wipe::backups_kept(l, n as u64, fmt::bytes(bytes)).into(),
    };
    // Keeping the backups alone is offered where there are some, and while
    // locked files leave it unknown.
    let offered = [
        Some((Keep::Storage, reset::KEEP_STORAGE, Cow::from(l.pick(reset::KEEP_STORAGE_SUB)))),
        (backups > 0 || !s.data.storage_open() || s.reset_keep == Some(Keep::Backups)).then_some((Keep::Backups, reset::KEEP_BACKUPS, kept)),
        Some((Keep::Nothing, reset::KEEP_NOTHING, Cow::from(l.pick(reset::KEEP_NOTHING_SUB)))),
    ];
    let mut rows = Vec::new();
    let mut acts = Vec::new();
    for (keep, title, sub) in offered.iter().flatten() {
        rows.push(Row::new(l.pick(*title)).subtitle(sub).trail(Trail::Check(s.reset_keep == Some(*keep))));
        acts.push(Action::ResetKeep(*keep));
    }
    // With files kept, a second system can stay too; erasing the data
    // partition whole takes it either way.
    if let (Some(other), Some(Keep::Storage | Keep::Backups)) = (s.second_system(), s.reset_keep) {
        rows.push(Row::new(l.pick(reset::KEEP_SYSTEMS)).subtitle(&other.name).trail(Trail::Switch(s.keep_systems)));
        acts.push(Action::Toggle(Switch::KeepSystems));
    }
    let choices = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&choices.rows, &acts));
    let mut y = choices.bottom;
    if let Some(hold) = s.reset_hold {
        y = widgets::footnote(&mut c, t, f, y, &fmt::erase_stop(l, &EraseStop::Update(hold)).0);
    }
    if matches!(s.reset_keep, Some(Keep::Storage | Keep::Backups)) && !s.data.storage_open() {
        y = widgets::footnote(&mut c, t, f, y, l.pick(reset::NEEDS_DECRYPT));
        let decrypt = widgets::list(&mut c, t, f, y + t.m.dp(8.0), &[Row::new(l.pick(texts::page::DECRYPT)).trail(Trail::Value(fmt::data(l, &s.data)))]);
        out.extend(hits(&decrypt.rows, &[Action::Open(Screen::Decrypt)]));
        y = decrypt.bottom;
    }
    if let Some(keep) = s.reset_keep {
        let below = widgets::section(&mut c, t, f, y, l.pick(reset::WIPES));
        y = reset_rows(&mut c, t, f, below, &reset_wipes(s, keep));
        let below = widgets::section(&mut c, t, f, y, l.pick(reset::KEEPS));
        let mut keeps = reset_keeps(s, keep, s.keeps_systems());
        keeps.push((l.pick(reset::SYSTEM), "".into(), String::new()));
        y = reset_rows(&mut c, t, f, below, &keeps);
        if keep != Keep::Nothing {
            y = widgets::footnote(&mut c, t, f, y, l.pick(reset::SAME_KEY));
        }
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::cant_start::CANT_UNDO));
    }
    let (label, danger) = confirm_label(Confirm::FactoryReset, s);
    let track = match s.reset_waits() {
        Some(_) => widgets::confirm_waiting(&mut c, t, f, y + t.m.dp(24.0), label),
        None => widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm),
    };
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::FactoryReset) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::wipe::RESET), top)
}

/// A page laid out above the on-screen keyboard: where the keyboard's top
/// is, and its keys as touch targets.
fn keyboard_hits(c: &mut Canvas, t: &Theme, f: &Fonts, s: &State, enter: &str, out: &mut Vec<Hit>) -> f32 {
    let top = t.m.h as f32 - widgets::keyboard_height(t);
    let keys = widgets::keyboard(c, t, f, s.lang, top, s.layer, &s.keys_held(), enter);
    out.extend(keys.into_iter().map(|(rect, cap)| Hit { rect, action: Action::Type(cap) }));
    top
}

/// Finding a feature or partition: the field where the title would be, the
/// button that leaves the search beside it, what it finds, and the
/// keyboard.
pub fn search(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = page(cx);
    let mut out = Vec::new();
    let (at, cancel) = widgets::search_layout(t);
    let field = widgets::search_field(&mut c, t, f, at.x, at.w, at.y + at.h / 2.0, &s.search, l.pick(texts::search::HINT));
    widgets::cancel_button(&mut c, t, cancel);
    out.push(Hit { rect: cancel, action: Action::CloseSearch });
    // Under the button that clears it, which is pushed after.
    out.push(Hit { rect: field.text.rect, action: Action::Caret });
    let top = field.field.y + field.field.h + m.dp(12.0);
    let kb_top = m.h as f32 - widgets::keyboard_height(t);
    if s.search.trim().is_empty() {
        widgets::footnote(&mut c, t, f, top, l.pick(texts::search::HOW));
    } else {
        let found = search::find_on(&s.search, l, |screen| s.offers(screen));
        if found.is_empty() {
            let none = texts::search::none(l, s.search.trim());
            widgets::list(&mut c, t, f, top, &[Row::new(&none).trail(Trail::None)]);
        } else {
            let rows: Vec<Row> = found.iter().map(|e| Row::new(l.pick(e.title)).subtitle(l.pick(e.place))).collect();
            let list = widgets::list(&mut c, t, f, top, &rows);
            // The keyboard covers what does not fit above it.
            let shown = list.rows.iter().zip(&found).filter(|(r, _)| r.y + r.h <= kb_top);
            out.extend(shown.map(|(&rect, e)| Hit { rect, action: Action::Open(e.screen) }));
        }
    }
    let find = l.pick(texts::search::SEARCH);
    keyboard_hits(&mut c, t, f, s, find, &mut out);
    if let Some(rect) = field.clear {
        out.push(Hit { rect, action: Action::ClearSearch });
    }
    Frame { back: false, header: false, caret: Some(field.caret), fields: vec![(Action::Caret, field.text)], ..Frame::new(t, c, out, find, 0.0) }
}

/// Backing up: what to take, where it goes, and how.
pub fn backup(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::backup::CONTENTS));
    let system = fmt::snapshot_backup_note(l, &i.snapshot).unwrap_or(l.pick(texts::backup::SYSTEM_HOLDS));
    let (data, media) = match s.data == Data::Open {
        true => (texts::backup::DATA_HOLDS, texts::backup::MEDIA_HOLDS),
        false => (texts::backup::DATA_HOLDS_LOCKED, texts::backup::MEDIA_HOLDS_LOCKED),
    };
    let boot = l.pick(texts::backup::BOOT_HOLDS);
    let modem = l.pick(texts::backup::MODEM_HOLDS);
    let subs = [boot, system, l.pick(data), l.pick(media), modem];
    let rows: Vec<Row> = BACKUP_PARTS
        .iter()
        .zip(subs)
        .enumerate()
        .map(|(k, (name, sub))| Row::new(l.pick(*name)).subtitle(sub).trail(Trail::Check(s.backup[k])))
        .collect();
    let parts = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&parts.rows, &[0, 1, 2, 3, 4].map(Action::BackupPart)));
    let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::backup::SAVE_TO));
    let storage = match (s.data.storage_open(), i.storage.and_then(|storage| storage.free).map(fmt::gb)) {
        (true, Some(free)) => texts::backup::free(l, free),
        (true, None) => l.pick(texts::backup::FREE_UNKNOWN).to_string(),
        (false, _) if s.data == Data::Erased => l.pick(texts::data::ERASED).to_string(),
        (false, _) => l.pick(texts::decrypt::NEEDED).to_string(),
    };
    let usb = l.pick(match &s.usb_drive {
        Some(UsbDrive::Shown) => texts::backup::CONNECTED,
        Some(UsbDrive::Unreadable(_)) => texts::usb_drive::UNREADABLE,
        None => texts::usb_drive::WANTED,
    });
    let places = widgets::list(&mut c, t, f, y, &[
        Row::new(place_name(l, Place::Storage)).subtitle(&storage).trail(Trail::Check(s.backup_to == Place::Storage)),
        Row::new(place_name(l, Place::UsbDrive)).subtitle(usb).trail(Trail::Check(s.backup_to == Place::UsbDrive)),
    ]);
    out.extend(hits(&places.rows, &[Action::BackupTo(Place::Storage), Action::BackupTo(Place::UsbDrive)]));
    let named = name_rows(&mut c, cx, places.bottom, s.backup_name.as_deref(), s.backup_note.as_deref(), &mut out);
    let y = widgets::section(&mut c, t, f, named, l.pick(texts::common::OPTIONS));
    let options = widgets::list(&mut c, t, f, y, &[
        Row::new(l.pick(texts::backup::COMPRESS)).subtitle(l.pick(texts::backup::COMPRESS_NOTE)).trail(Trail::Switch(s.compress)),
        Row::new(l.pick(texts::backup::VERIFY)).subtitle(l.pick(texts::backup::VERIFY_NOTE)).trail(Trail::Switch(s.verify)),
    ]);
    out.extend(hits(&options.rows, &[Action::Toggle(Switch::Compress), Action::Toggle(Switch::Verify)]));
    let y = widgets::footnote(&mut c, t, f, options.bottom, l.pick(texts::backup::NOTE));
    let (label, danger) = confirm_label(Confirm::Backup, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Backup) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::page::BACKUP), top)
}

/// A backup's name and note under their heading from `y`, each a row that
/// opens the page they are typed on: what was typed, or that nothing was.
/// Returns where the rows end.
fn name_rows(c: &mut Canvas, cx: &Ctx, y: f32, name: Option<&str>, note: Option<&str>, out: &mut Vec<Hit>) -> f32 {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    use texts::backup::naming as said;
    let y = widgets::section(c, t, f, y, l.pick(said::TITLE));
    let unset = l.pick(said::UNSET);
    let rows = [Row::new(l.pick(said::NAME)).subtitle(name.unwrap_or(unset)), Row::new(l.pick(said::NOTE)).subtitle(note.unwrap_or(unset))];
    let list = widgets::list(c, t, f, y, &rows);
    out.extend(hits(&list.rows, &[Action::NameBackup(BackupField::Name), Action::NameBackup(BackupField::Note)]));
    list.bottom
}

/// A backup's name and note as they are typed, each in a field of its own
/// under its heading, and the keyboard, which types into the field
/// touched.
pub fn backup_name(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let naming = s.naming.as_ref().expect("the page names a backup");
    use texts::backup::naming as said;
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(said::NAME));
    let name = widgets::text_field(&mut c, t, f, y, &naming.name, false);
    let y = widgets::section(&mut c, t, f, name.bottom, l.pick(said::NOTE));
    let note = widgets::text_field(&mut c, t, f, y, &naming.note, false);
    let fields = vec![(Action::TypeIntoBackup(BackupField::Name), name.text), (Action::TypeIntoBackup(BackupField::Note), note.text)];
    out.extend(fields.iter().map(|(action, text)| Hit { rect: text.rect, action: *action }));
    let caret = if naming.field == BackupField::Note { note.caret } else { name.caret };
    widgets::footnote(&mut c, t, f, note.bottom, l.pick(said::HOW));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::common::DONE), &mut out);
    Frame { caret: Some(caret), fields, ..Frame::new(t, c, out, l.pick(said::TITLE), top) }
}

/// The backups found, newest first, to restore one, each by its name or,
/// with none, by when it was made; those that cannot be read are listed
/// after them, to be deleted.
pub fn restore(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::restore::BACKUPS));
    let bottom = if s.backups.is_empty() {
        widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::restore::NONE)).trail(Trail::None)]).bottom
    } else {
        let lines: Vec<(String, String)> = s
            .backups
            .iter()
            .map(|b| match &b.held {
                Ok(h) => fmt::backup_row(l, h, place_name(l, b.place), s.zone()),
                Err(_) => (b.name.clone(), format!("{} · {}", l.pick(texts::common::UNREADABLE), place_name(l, b.place))),
            })
            .collect();
        let rows: Vec<Row> = lines.iter().map(|(title, sub)| Row::new(title).subtitle(sub)).collect();
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(list.rows.iter().enumerate().map(|(k, &rect)| Hit { rect, action: Action::OpenBackup(k) }));
        list.bottom
    };
    let bottom = widgets::footnote(&mut c, t, f, bottom, l.pick(texts::restore::NOTE));
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::RESTORE), top)
}

/// One backup: when and where it was made, and which of its parts to
/// restore. One made on another phone is not restored here, and one that
/// cannot be read can only be deleted.
pub fn restore_backup(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let (entry, chosen) = s.restore.as_ref().expect("the restore page shows a backup");
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let location = l.pick(texts::common::LOCATION);
    let y = match &entry.held {
        Err(why) => {
            let facts = [(l.pick(texts::restore::FOLDER), entry.name.clone()), (location, place_name(l, entry.place).to_string())];
            let y = widgets::info_card(&mut c, t, f, top, &facts);
            widgets::footnote(&mut c, t, f, y, &texts::restore::unreadable(l, why))
        }
        Ok(held) => {
            let mut facts = vec![
                (l.pick(texts::restore::MADE), fmt::datetime(l, held.made, s.zone())),
                (l.pick(texts::common::SIZE), fmt::bytes(held.size)),
                (location, place_name(l, entry.place).to_string()),
            ];
            if let Some(system) = &held.system {
                facts.push((l.pick(texts::restore::SYSTEM_VERSION), system.clone()));
            }
            if let Some(slot) = held.slot {
                facts.push((l.pick(texts::slot::TITLE), slot.letter().to_string()));
            }
            let y = widgets::info_card(&mut c, t, f, top, &facts);
            let y = name_rows(&mut c, cx, y, held.name.as_deref(), held.note.as_deref(), &mut out);
            if held.device != i.codename {
                widgets::footnote(&mut c, t, f, y, &texts::backup::refused::other_phone(l, &held.device))
            } else {
                let y = widgets::section(&mut c, t, f, y, l.pick(texts::restore::CONTENTS));
                let kept: Vec<usize> = (0..BACKUP_PARTS.len()).filter(|&k| held.parts[k]).collect();
                let rows: Vec<Row> = kept.iter().map(|&k| Row::new(l.pick(BACKUP_PARTS[k])).trail(Trail::Check(chosen[k]))).collect();
                let list = widgets::list(&mut c, t, f, y, &rows);
                out.extend(list.rows.iter().zip(&kept).map(|(&rect, &k)| Hit { rect, action: Action::RestorePart(k) }));
                let mut y = widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::restore::OVERWRITES));
                if chosen[DATA_PART] {
                    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::restore::DATA_NOTE));
                }
                if chosen[MEDIA_PART] {
                    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::restore::MEDIA_NOTE));
                }
                // The partitions go to the slot the phone runs from, which
                // a backup made from the other slot says.
                if let (Some(was), Some(now)) = (held.slot, i.slot)
                    && was != now
                    && (chosen[0] || chosen[1])
                {
                    y = widgets::footnote(&mut c, t, f, y, &texts::restore::other_slot(l, was.letter(), now.letter()));
                }
                // The boot partitions' vbmeta checks the system's: one of
                // another version without the other may not start.
                if let (Some(was), Some(now)) = (&held.system, &i.os_version)
                    && was != now
                    && chosen[0] != chosen[1]
                {
                    y = widgets::footnote(&mut c, t, f, y, &texts::restore::other_version(l, was, now));
                }
                let (label, danger) = confirm_label(Confirm::Restore, cx.state);
                let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
                out.push(Hit { rect: track, action: Action::Confirm(Confirm::Restore) });
                left_out(&mut c, t, f, l, track.y + track.h, &held.left_out)
            }
        }
    };
    let delete = widgets::list(&mut c, t, f, y + t.m.dp(28.0), &[Row::new(l.pick(texts::restore::DELETE)).tint(t.pal.danger).trail(Trail::None)]);
    out.extend(hits(&delete.rows, &[Action::AskDelete]));
    let mut bottom = delete.bottom;
    if s.asking_delete {
        let y = widgets::footnote(&mut c, t, f, delete.bottom, l.pick(texts::restore::ASK_DELETE));
        let (label, danger) = confirm_label(Confirm::DeleteBackup, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::DeleteBackup) });
        bottom = track.y + track.h;
    }
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::restore::TITLE), top)
}

/// The share of its pass the part under way has done.
fn part_share(a: &BackupAt) -> f32 {
    if a.of == 0 {
        1.0
    } else {
        share(a.done, a.of).min(1.0)
    }
}

/// How far backing up or restoring has come over all, 0 to 1, and the
/// bytes of the parts the pass under way has gone through, the part under
/// way by its share. Each part counts by its bytes in each pass: a restore
/// checks all its parts first, and a backup checks them last.
fn job_progress(job: &BackupJob, a: &BackupAt) -> (f32, u64) {
    let total: u64 = job.plan.iter().map(|(_, n)| n).sum();
    let before: u64 = job.plan[..a.item].iter().map(|(_, n)| n).sum();
    let passed = before as f64 + f64::from(part_share(a)) * job.plan[a.item].1 as f64;
    let second = job.checks && a.checking != job.restore;
    let passes = if job.checks { 2.0 } else { 1.0 };
    let over = (if second { total as f64 } else { 0.0 } + passed) / (passes * total.max(1) as f64);
    (over as f32, passed as u64)
}

/// What a backup or a restore does to a part as it goes through them:
/// takes it, puts it back, or checks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    BackUp,
    Restore,
    Verify,
}

impl Pass {
    /// The pass that writes: a restore's, or a backup's.
    fn writing(restore: bool) -> Pass {
        if restore { Pass::Restore } else { Pass::BackUp }
    }

    /// The pass a job is on at `a`.
    fn at(job: &BackupJob, a: &BackupAt) -> Pass {
        if a.checking { Pass::Verify } else { Pass::writing(job.restore) }
    }

    /// Under way: 正在备份, Backing up.
    fn doing(self) -> Text {
        match self {
            Pass::BackUp => texts::backup::job::BACKING_UP,
            Pass::Restore => texts::backup::job::RESTORING,
            Pass::Verify => texts::backup::job::VERIFYING,
        }
    }

    /// Done to a part: 已备份, Backed up.
    fn done(self) -> Text {
        match self {
            Pass::BackUp => texts::backup::job::BACKED_UP,
            Pass::Restore => texts::backup::job::RESTORED,
            Pass::Verify => texts::backup::job::VERIFIED,
        }
    }

    /// Under way on the part `name`: 正在备份 boot.
    fn doing_part(self, l: Lang, name: &str) -> String {
        match self {
            Pass::BackUp => texts::backup::job::backing_up_part(l, name),
            Pass::Restore => texts::backup::job::restoring_part(l, name),
            Pass::Verify => texts::backup::job::verifying_part(l, name),
        }
    }

    /// Under way on a part, `p` hundredths of it done: 正在备份 37%.
    fn doing_share(self, l: Lang, p: u32) -> String {
        match self {
            Pass::BackUp => texts::backup::job::backing_up_share(l, p),
            Pass::Restore => texts::backup::job::restoring_share(l, p),
            Pass::Verify => texts::backup::job::verifying_share(l, p),
        }
    }

    /// How much of the whole is done: 已备份 1.2GB，共 5.0GB.
    fn done_of(self, l: Lang, passed: &str, total: &str) -> String {
        match self {
            Pass::BackUp => texts::backup::job::backed_up_of(l, passed, total),
            Pass::Restore => texts::backup::job::restored_of(l, passed, total),
            Pass::Verify => texts::backup::job::verified_of(l, passed, total),
        }
    }
}

/// Where part `k` of a backup or restore stands, as its row says it.
fn part_state(l: Lang, job: &BackupJob, k: usize) -> String {
    use std::cmp::Ordering;
    use texts::backup::job as said;
    let wrote = Pass::writing(job.restore).done();
    let ended = job.outcome.is_some();
    let a = match (&job.outcome, job.at) {
        (Some(BackupEnd::Saved { .. }), _) => return l.pick(if job.checks { said::VERIFIED } else { wrote }).to_string(),
        (Some(BackupEnd::Restored { .. }), _) => return l.pick(wrote).to_string(),
        (_, None) => return l.pick(if ended { said::NOT_STARTED } else { texts::common::WAITING }).to_string(),
        (_, Some(a)) => a,
    };
    let state = match k.cmp(&a.item) {
        Ordering::Less if a.checking => said::VERIFIED,
        Ordering::Less => wrote,
        Ordering::Equal if ended => texts::common::UNFINISHED,
        Ordering::Equal => return Pass::at(job, &a).doing_share(l, percent(part_share(&a))),
        // Ahead of the pass under way: a backup checks its parts once all
        // are written, and a restore writes them once all are checked.
        Ordering::Greater => match (a.checking, job.restore, ended) {
            (true, false, false) => wrote,
            (true, false, true) => said::NOT_VERIFIED,
            (false, false, false) | (true, true, false) => texts::common::WAITING,
            (false, false, true) => said::NOT_BACKED_UP,
            (false, true, false) => said::VERIFIED,
            (_, true, true) => said::NOT_RESTORED,
        },
    };
    l.pick(state).to_string()
}

/// How many of the entries a backup left out for one reason are listed by
/// where they are; its backup.toml lists them all.
const LEFT_OUT_SHOWN: usize = 5;

/// What of the phone's files a backup left out as it did not read, under
/// its heading: where each is, by why it did not read, with what the
/// system said of one it could not read, then what a restore makes of
/// them. Nothing for a backup that left nothing out.
fn left_out(c: &mut Canvas, t: &Theme, f: &Fonts, l: Lang, y: f32, left_out: &[LeftOut]) -> f32 {
    use texts::backup::left_out as said;
    if left_out.is_empty() {
        return y;
    }
    let mut facts = Vec::new();
    for (kind, label) in [said::NO_KEY, said::CHANGED, said::FAILED].into_iter().enumerate() {
        let of_kind: Vec<&LeftOut> = left_out.iter().filter(|o| o.why.kind() == kind).collect();
        if of_kind.is_empty() {
            continue;
        }
        let mut lines: Vec<String> = of_kind
            .iter()
            .take(LEFT_OUT_SHOWN)
            .map(|o| match &o.why {
                LeftOutWhy::Failed(why) => format!("{}\n{why}", o.path),
                LeftOutWhy::NoKey | LeftOutWhy::Changed => o.path.clone(),
            })
            .collect();
        if of_kind.len() > LEFT_OUT_SHOWN {
            lines.push(said::more(l, (of_kind.len() - LEFT_OUT_SHOWN) as u64));
        }
        facts.push((l.pick(label), lines.join("\n")));
    }
    let y = widgets::section(c, t, f, y, l.pick(said::TITLE));
    let y = widgets::info_card(c, t, f, y, &facts);
    widgets::footnote(c, t, f, y, &said::note(l, left_out.len() as u64))
}

/// Backing up or restoring: how far it has come over all, each part and
/// where it stands, and a way to stop while stopping breaks nothing. Once
/// it has ended, how, and where to go.
pub fn backup_job(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let job = s.backup_job.as_ref().expect("the backup page shows work");
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    use texts::backup::job as said;
    let icon = if job.restore { Icon::Restore } else { Icon::Backup };
    let writing = job.at.is_some_and(|a| !a.checking);
    let mut y = match &job.outcome {
        None => {
            let (title, detail, done) = match job.at {
                Some(a) => {
                    let (over, passed) = job_progress(job, &a);
                    let total = fmt::bytes(job.plan.iter().map(|(_, n)| n).sum());
                    let pass = Pass::at(job, &a);
                    (pass.doing_part(l, &job.plan[a.item].0), pass.done_of(l, &fmt::bytes(passed), &total), over)
                }
                None if job.restore => (l.pick(said::READING).to_string(), l.pick(said::CHECKING).to_string(), 0.0),
                None => (l.pick(texts::installing::GETTING_READY).to_string(), l.pick(said::SIZING).to_string(), 0.0),
            };
            widgets::progress_card(&mut c, t, f, top, &title, &detail, Some(done))
        }
        Some(end) => {
            let gone = l.pick(if job.restore { texts::installed::NOTHING_WRITTEN } else { said::NOTHING_SAVED });
            let failed = l.pick(if job.restore { said::RESTORE_FAILED } else { said::BACKUP_FAILED });
            let (title, color, detail) = match end {
                BackupEnd::Saved { name, .. } => {
                    let saved = match job.place {
                        Place::Storage => said::saved_to_storage(l, name),
                        Place::UsbDrive => said::saved_to_usb_drive(l, name),
                    };
                    (l.pick(said::BACKUP_COMPLETE), GREEN, saved)
                }
                BackupEnd::Restored { .. } => (l.pick(said::RESTORE_COMPLETE), GREEN, l.pick(said::USES_RESTORED).to_string()),
                BackupEnd::Stopped => (l.pick(texts::common::STOPPED), SLATE, gone.to_string()),
                BackupEnd::Refused(r) => {
                    let title = l.pick(if job.restore { said::CANT_RESTORE } else { said::CANT_BACK_UP });
                    (title, ORANGE, fmt::backup_refusal(l, r, job.restore))
                }
                BackupEnd::Failed(_) if job.restore && writing => (failed, RED, l.pick(said::PARTLY_WRITTEN).to_string()),
                BackupEnd::Failed(_) => (failed, RED, gone.to_string()),
            };
            widgets::list(&mut c, t, f, top, &[standing(title, color, icon, &detail)]).bottom
        }
    };
    match &job.outcome {
        None => {
            let note = match (job.restore, job.at, job.place) {
                (false, _, Place::Storage) => said::BACKUP_KEEP_POWER,
                (false, _, Place::UsbDrive) => said::BACKUP_KEEP_USB_DRIVE,
                (true, Some(a), Place::Storage) if !a.checking => said::RESTORE_KEEP_POWER,
                (true, Some(a), Place::UsbDrive) if !a.checking => said::RESTORE_KEEP_USB_DRIVE,
                (true, _, _) => said::NOTHING_UNTIL_VERIFIED,
            };
            y = widgets::footnote(&mut c, t, f, y, l.pick(note));
            // A restore that has begun writing goes on to its end.
            if !(job.restore && writing) {
                let label = l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP });
                let stop = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
                if !job.stopping {
                    out.extend(hits(&stop.rows, &[Action::StopBackup]));
                }
                y = stop.bottom;
            }
        }
        Some(end) => {
            match end {
                BackupEnd::Restored { unmade } if !unmade.is_empty() => {
                    let note = said::users_gone(l, unmade.join(l.pick(texts::list::SEPARATOR)));
                    y = widgets::footnote(&mut c, t, f, y, &note);
                }
                BackupEnd::Failed(why) => y = widgets::footnote(&mut c, t, f, y, why),
                _ => {}
            }
            let (rows, acts): (Vec<Row>, Vec<Action>) = match end {
                BackupEnd::Restored { .. } => (
                    vec![Row::new(l.pick(texts::installed::REBOOT_TO_SYSTEM)).icon(ORANGE, Icon::Power), Row::new(l.pick(texts::common::DONE)).trail(Trail::None)],
                    vec![Action::RebootTo(Target::System), Action::Back],
                ),
                _ => (vec![Row::new(l.pick(texts::common::DONE)).trail(Trail::None)], vec![Action::Back]),
            };
            let next = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
            out.extend(hits(&next.rows, &acts));
            y = next.bottom;
            if let BackupEnd::Saved { left_out: out_of_it, .. } = end {
                y = left_out(&mut c, t, f, l, y, out_of_it);
            }
        }
    }
    // The parts come after what can be done, which a long list would push
    // off the screen.
    if !job.plan.is_empty() {
        let heading = l.pick(if job.restore { texts::restore::CONTENTS } else { texts::backup::CONTENTS });
        let y0 = widgets::section(&mut c, t, f, y, heading);
        let states: Vec<String> = (0..job.plan.len()).map(|k| part_state(l, job, k)).collect();
        let rows: Vec<Row> = job.plan.iter().zip(&states).map(|((name, _), state)| Row::new(name).trail(Trail::Text(state))).collect();
        y = widgets::list(&mut c, t, f, y0, &rows).bottom;
    }
    let title = l.pick(match (&job.outcome, job.restore) {
        (None, restore) => Pass::writing(restore).doing(),
        (Some(BackupEnd::Saved { .. }), _) => said::BACKUP_COMPLETE,
        (Some(BackupEnd::Restored { .. }), _) => said::RESTORE_COMPLETE,
        (Some(_), false) => said::BACKUP_INCOMPLETE,
        (Some(_), true) => said::RESTORE_INCOMPLETE,
    });
    Frame { back: job.outcome.is_some(), ..Frame::new(t, fit(c, t, y), out, title, top) }
}

/// Tools for the experienced.
pub fn advanced(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let tools = widgets::list(&mut c, t, f, top, &[
        Row::new(l.pick(texts::page::FILES)).icon(BLUE, Icon::Folder),
        Row::new(l.pick(texts::page::TERMINAL)).icon(SLATE, Icon::Terminal),
        Row::new(l.pick(texts::page::RELABEL)).icon(PURPLE, Icon::Shield),
        Row::new(l.pick(texts::page::FILESYSTEMS)).icon(RED, Icon::Mount),
        Row::new(l.pick(texts::page::LOGS)).icon(ORANGE, Icon::Log),
        Row::new(l.pick(texts::page::UPDATE)).icon(GREEN, Icon::Layers).trail(Trail::Value(update_value(cx))),
    ]);
    let out = hits(&tools.rows, &[
        Action::Open(Screen::Files),
        Action::Open(Screen::Terminal),
        Action::Open(Screen::Relabel),
        Action::Open(Screen::Filesystems),
        Action::Open(Screen::Logs),
        Action::Open(Screen::Update),
    ]);
    Frame::new(t, c, out, l.pick(texts::page::ADVANCED), top)
}

/// Giving the data partition's files the SELinux labels the installed
/// system's rules give them: what it does, and a swipe to start it; then
/// how far it has come, a way to stop it, and how it ended.
pub fn relabel(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let title = l.pick(texts::page::RELABEL);
    let Some(job) = &s.relabel else {
        let mut y = widgets::paragraph(&mut c, t, f, top, l.pick(texts::relabel::WHAT));
        let note = match s.data {
            Data::Open | Data::Locked { .. } => None,
            Data::Erased => Some(texts::relabel::DATA_ERASED),
            Data::Closed | Data::Opening | Data::Failed(_) => Some(texts::relabel::OPEN_FIRST),
        };
        if let Some(note) = note {
            y = widgets::footnote(&mut c, t, f, y, l.pick(note));
        }
        let (label, danger) = confirm_label(Confirm::Relabel, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::Relabel) });
        return Frame::new(t, c, out, title, top);
    };
    let repair = Verb::of(&crate::app::PartKind::Repair);
    let heading = match &job.outcome {
        None => repair.going(l),
        Some(JobEnd::Done) => repair.complete(l),
        Some(JobEnd::Stopped) => l.pick(texts::common::STOPPED).into(),
        Some(JobEnd::Failed(_)) => repair.failed(l),
    };
    let detail = match (job.total, job.checked) {
        (0, _) if job.outcome.is_none() => l.pick(texts::installing::GETTING_READY).to_string(),
        (total, checked) => texts::relabel::checked(l, checked, total),
    };
    let y = widgets::progress_card(&mut c, t, f, top, &heading, &detail, Some(share(job.checked, job.total)));
    match &job.outcome {
        None => {
            let label = l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP });
            let stop = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopRelabel]));
            }
        }
        Some(end) => {
            let changed = job.changed;
            let note = match end {
                JobEnd::Done if changed == 0 => l.pick(texts::relabel::NOTHING_NEEDED).to_string(),
                JobEnd::Done => texts::relabel::changed(l, changed),
                JobEnd::Stopped => texts::relabel::stopped(l, changed),
                JobEnd::Failed(why) => texts::relabel::failed(l, why),
            };
            let y = widgets::footnote(&mut c, t, f, y, &note);
            let finish = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::common::DONE)).trail(Trail::None)]);
            out.extend(hits(&finish.rows, &[Action::Back]));
        }
    }
    Frame { back: job.outcome.is_some(), ..Frame::new(t, c, out, title, top) }
}

/// The partitions whose filesystems can be repaired or made afresh as
/// another, each with what it holds and its size.
pub fn filesystems(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::mount::PARTITIONS));
    let bottom = match &s.filesystems {
        None => widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::filesystems::READING)).trail(Trail::None)]).bottom,
        Some(Err(why)) => {
            let y = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::mount::UNREADABLE)).trail(Trail::None)]).bottom;
            widgets::footnote(&mut c, t, f, y, why)
        }
        Some(Ok(rows)) if rows.is_empty() => widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::filesystems::NONE)).trail(Trail::None)]).bottom,
        Some(Ok(rows)) => {
            let subs: Vec<String> = rows.iter().map(|r| format!("{} · {}", fs_held(l, r, &s.data), fmt::bytes(r.size))).collect();
            let shown: Vec<Row> = rows.iter().zip(&subs).map(|(r, sub)| Row::new(&r.name).subtitle(sub)).collect();
            let list = widgets::list(&mut c, t, f, y, &shown);
            out.extend(hits(&list.rows, &(0..rows.len()).map(Action::OpenFilesystem).collect::<Vec<_>>()));
            widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::filesystems::NOTE))
        }
    };
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::FILESYSTEMS), top)
}

/// What a partition holds, as its row and page name it: the data
/// partition's is read only once it is open, and until then the row says
/// where it stands, as the home page does.
fn fs_held(l: Lang, row: &FsRow, data: &Data) -> String {
    match (&row.filesystem, row.name == DATA_PARTITION) {
        (Some(filesystem), _) => filesystem.clone(),
        (None, true) => fmt::data(l, data).into(),
        (None, false) => l.pick(texts::filesystems::UNRECOGNIZED).into(),
    }
}

/// One partition: what it holds, what can be done to it, and a swipe to do
/// what is chosen.
pub fn filesystem(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let Some(Ok(rows)) = &s.filesystems else { unreachable!("a partition's page opens from the list read") };
    let row = &rows[s.fs_chosen];
    let data = row.name == DATA_PARTITION;
    let facts = [
        (l.pick(texts::filesystems::MOUNT_POINT), row.mount_point.clone()),
        (l.pick(texts::filesystems::FILESYSTEM), fs_held(l, row, &s.data)),
        (l.pick(texts::common::SIZE), fmt::bytes(row.size)),
    ];
    let y = widgets::info_card(&mut c, t, f, top, &facts);
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
    let chosen = |action: &FsAction| s.fs_action == *action;
    let remakes: Vec<String> = row.others.iter().map(|fs| texts::filesystems::change_to(l, fs)).collect();
    let made: Vec<String> = row.others.iter().map(|_| remade(row, s)).collect();
    let repair = Row::new(l.pick(texts::filesystems::REPAIR))
        .subtitle(l.pick(texts::filesystems::REPAIR_NOTE))
        .trail(Trail::Check(chosen(&FsAction::Repair)));
    let mut shown = vec![repair];
    let mut actions = vec![Action::ChooseFs(FsChoice::Repair)];
    for (k, fs) in row.others.iter().enumerate() {
        shown.push(Row::new(&remakes[k]).subtitle(&made[k]).trail(Trail::Check(chosen(&FsAction::Remake(fs.clone())))));
        actions.push(Action::ChooseFs(FsChoice::Remake(k)));
    }
    let list = widgets::list(&mut c, t, f, y, &shown);
    out.extend(hits(&list.rows, &actions));
    let mut y = list.bottom;
    if row.others.is_empty() {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::filesystems::CANT_CHANGE));
    }
    if data {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::filesystems::DATA_CLOSES));
    }
    if !row.others.is_empty() {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::filesystems::CANT_UNDO));
    }
    let (label, danger) = confirm_label(Confirm::Filesystem, s);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Filesystem) });
    Frame::new(t, fit(c, t, track.y + track.h), out, partition_title(l, &row.name), top)
}

/// The title of the page of a partition the filesystem page lists.
fn partition_title(l: Lang, name: &str) -> &'static str {
    l.pick(match name {
        DATA_PARTITION => texts::wipe::part::DATA,
        "metadata" => texts::wipe::part::METADATA,
        "cache" => texts::wipe::part::CACHE,
        _ => texts::flash::PARTITION,
    })
}

/// What making `row` afresh as another filesystem erases: the data
/// partition goes as a factory reset goes, with /metadata and the cache
/// partition beside it.
fn remade(row: &FsRow, s: &State) -> String {
    match (row.name == DATA_PARTITION, s.cache_partition) {
        (true, true) => s.lang.pick(texts::filesystems::FORMATS_DATA_AND_CACHE).into(),
        (true, false) => s.lang.pick(texts::filesystems::FORMATS_DATA).into(),
        (false, _) => texts::filesystems::formats(s.lang, &row.name),
    }
}

/// Work on whole partitions: each partition and where it stands, what the
/// program said of the last, and once it has ended, how. What the system
/// asked for leaves on its own once it went through every partition, and
/// offers where to go otherwise; what the user chose goes back to its page.
pub fn part_work(cx: &Ctx) -> Frame {
    use crate::app::{ItemEnd, ItemState, PartKind};
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let work = s.part_work.as_ref().expect("the page of partition work shows work");
    let mut c = long_page(cx);
    let (mut out, mut rows) = (Vec::new(), None);
    let top = t.m.content_top;
    let verb = Verb::of(&work.kind);
    // Work on one partition fails; work through several may get partway.
    let (title, several) = match &work.kind {
        PartKind::Disable => (texts::parts::title::WIPE, true),
        PartKind::Unshare => (texts::parts::title::UNSHARE, true),
        PartKind::Repair => (texts::parts::title::REPAIR, false),
        PartKind::Remake(_) => (texts::parts::title::FORMAT, false),
    };
    let failed = |state: &ItemState| matches!(state, ItemState::Ended(ItemEnd::Failed(_)));
    let short = matches!(work.outcome, Some(Err(_))) || work.items.iter().any(|(_, state)| failed(state));
    let heading = match (&work.outcome, short, several) {
        (None, _, _) => verb.going(l),
        (Some(_), false, _) => verb.complete(l),
        (Some(_), true, true) => verb.incomplete(l),
        (Some(_), true, false) => verb.failed(l),
    };
    let mut y = widgets::section_first(&mut c, t, f, top, &heading);
    if !work.items.is_empty() {
        let states: Vec<String> = work
            .items
            .iter()
            .map(|(_, state)| match state {
                ItemState::Waiting if work.outcome.is_some() => verb.not_done(l),
                ItemState::Waiting => l.pick(texts::common::WAITING).into(),
                ItemState::Working => verb.going(l),
                ItemState::Ended(end) => fmt::item_end(l, end, verb),
            })
            .collect();
        let held: Vec<Option<&str>> = work
            .items
            .iter()
            .map(|(_, state)| match state {
                ItemState::Ended(ItemEnd::NotShared(fs)) if !fs.is_empty() => Some(fs.as_str()),
                _ => None,
            })
            .collect();
        let shown: Vec<Row> = work
            .items
            .iter()
            .zip(&states)
            .zip(&held)
            .map(|(((name, _), state), held)| {
                let row = Row::new(name).trail(Trail::Text(state));
                match held {
                    Some(fs) => row.subtitle(fs),
                    None => row,
                }
            })
            .collect();
        y = widgets::list(&mut c, t, f, y, &shown).bottom;
    }
    let leaving = match s.asked.shutdown_after {
        true => texts::parts::leaving::POWER_OFF,
        false => texts::parts::leaving::REBOOT,
    };
    let mut notes: Vec<String> = Vec::new();
    match &work.outcome {
        None if work.asked => notes.push(l.pick(leaving).into()),
        None => notes.push(verb.hold_on(l)),
        Some(Err(stop)) => {
            let (what, detail) = fmt::part_stop(l, stop, &cx.info.codename);
            notes.push(what);
            notes.extend(detail);
        }
        Some(Ok(())) => {}
    }
    for (name, state) in &work.items {
        if let ItemState::Ended(ItemEnd::Failed(Some(why))) = state {
            notes.push(texts::common::with_reason(l, verb.failed_on(l, name), why));
        }
    }
    for note in &notes {
        y = widgets::footnote(&mut c, t, f, y, note);
    }
    if let (true, Some(reason)) = (work.asked, &s.asked.reason) {
        y = widgets::info_card(&mut c, t, f, y + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]);
    }
    match (&work.outcome, work.asked) {
        (None, _) => {}
        (Some(_), true) if !short => {}
        // The system's work ran without the slot's partitions, which going
        // on in the recovery brings up first, as leaving fastboot does.
        (Some(_), true) => {
            let below = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
            let rows: Vec<Row> = AFTERWARDS.iter().map(|&(title, _)| Row::new(l.pick(title)).trail(Trail::None)).collect();
            let actions = AFTERWARDS.map(|(_, action)| if action == Action::Dismiss { Action::EnterRecovery } else { action });
            let choices = widgets::list(&mut c, t, f, below, &rows);
            out.extend(hits(&choices.rows, &actions));
            y = choices.bottom;
        }
        (Some(_), false) => {
            let finish = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::common::DONE)).trail(Trail::None)]);
            out.extend(hits(&finish.rows, &[Action::Back]));
            y = finish.bottom;
        }
    }
    if !work.output.is_empty() {
        let below = widgets::section(&mut c, t, f, y, l.pick(texts::parts::OUTPUT));
        rows = Some(Rows { edges: widgets::output_edges(&c, t, f, below, &work.output), action: None });
        y = below;
    }
    let back = work.outcome.is_some() && !work.asked;
    Frame { rows, back, ..Frame::new(t, fit(c, t, y), out, l.pick(title), top) }
}

/// The system on the phone now; the newest system the phone maker's
/// server knows, and downloading its full package to install it; and
/// where an update the system installed stands, merging it into the slot it
/// went to: how far a merge under way has come, and a swipe to merge one
/// that waits there for the system to start it.
pub fn update(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    if let Standing::Merging(done) = s.update {
        let share = done as f32;
        let detail = texts::common::share_done(l, percent(share));
        let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::snapshot::MERGING), &detail, Some(share));
        let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::update::MERGING_NOTE));
        return Frame::new(t, fit(c, t, y), out, l.pick(texts::page::UPDATE), top);
    }
    let mut y = top;
    if let Some(v) = &i.os_version {
        y = widgets::section_first(&mut c, t, f, y, l.pick(texts::common::THIS_PHONE));
        y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::update::CURRENT_VERSION), v.clone())]);
    }
    if s.update_server {
        let online_update = l.pick(texts::update::ONLINE);
        y = if y == top { widgets::section_first(&mut c, t, f, y, online_update) } else { widgets::section(&mut c, t, f, y, online_update) };
        y = online(&mut c, cx, y, &mut out);
    }
    let next = match &s.boot_slots {
        Some(Ok(slots)) => Some(slots.active),
        _ => None,
    };
    let (title, detail) = fmt::update(l, &s.update, next);
    let color = match s.update {
        Standing::None => SLATE,
        Standing::Merged => GREEN,
        Standing::Failed(_) | Standing::Unknown => RED,
        _ => ORANGE,
    };
    let mut row = Row::new(title).icon(color, Icon::Layers).trail(Trail::None);
    if let Some(detail) = &detail {
        row = row.subtitle(detail);
    }
    let merging = l.pick(texts::update::MERGING);
    y = if y == top { widgets::section_first(&mut c, t, f, y, merging) } else { widgets::section(&mut c, t, f, y, merging) };
    y = widgets::list(&mut c, t, f, y, &[row]).bottom;
    if s.update == Standing::Waiting {
        let (label, danger) = confirm_label(Confirm::Merge, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::Merge) });
        y = widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::update::CANT_GO_BACK));
    }
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::UPDATE), top)
}

/// Asking the update server for the newest system, then its full package:
/// downloading it, how far that has come, and installing it once it is
/// whole; then what to note before installing it.
fn online(c: &mut Canvas, cx: &Ctx, y: f32, out: &mut Vec<Hit>) -> f32 {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let release = match &s.check {
        Check::Asking => return widgets::list(c, t, f, y, &[Row::new(l.pick(texts::update::CHECKING)).trail(Trail::None)]).bottom,
        Check::Answered(Some(r)) => r,
        other => {
            let mut row = Row::new(l.pick(texts::update::CHECK));
            if !s.online() {
                row = row.subtitle(l.pick(texts::update::WLAN_FIRST));
            }
            let check = widgets::list(c, t, f, y, &[row]);
            out.extend(hits(&check.rows, &[Action::CheckUpdate]));
            return match other {
                Check::Failed(why) => widgets::footnote(c, t, f, check.bottom, &fmt::unanswered(l, why)),
                Check::Answered(None) => widgets::footnote(c, t, f, check.bottom, l.pick(texts::update::NONE_KNOWN)),
                _ => check.bottom,
            };
        }
    };
    let newer = i.os_version.as_deref() != Some(release.version.as_str());
    let title = if newer { texts::update::new_version_named(l, &release.version) } else { l.pick(texts::update::UP_TO_DATE).to_string() };
    let size = match release.length {
        Some(length) => fmt::file_size(length),
        None => fmt::package_size(&release.size),
    };
    let package = texts::update::full_package(l, size);
    let mut y = widgets::list(c, t, f, y, &[Row::new(&title).icon(GREEN, Icon::Layers).subtitle(&package).trail(Trail::None)]).bottom;
    match (&s.download, s.have) {
        (Some(job), _) if job.outcome.is_none() => {
            let (heading, detail, share) = match job.progress {
                _ if job.waiting => waiting(l, job.progress),
                None => (l.pick(texts::installing::GETTING_READY), String::new(), None),
                Some(p) => downloaded(l, p, job.rate),
            };
            y = widgets::progress_card(c, t, f, y + t.m.card_gap, heading, &detail, share);
            let label = l.pick(if job.stopping { texts::update::PAUSING } else { texts::update::PAUSE });
            let stop = widgets::list(c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopDownload]));
            }
            y = stop.bottom;
        }
        (_, Have::Whole(_)) => {
            let row = Row::new(l.pick(texts::page::INSTALL)).subtitle(l.pick(texts::update::DOWNLOADED_TO_STORAGE));
            let install = widgets::list(c, t, f, y + t.m.card_gap, &[row]);
            out.extend(hits(&install.rows, &[Action::InstallDownloaded]));
            y = install.bottom;
        }
        (job, have) => {
            match job.as_ref().and_then(|j| j.outcome.as_ref()) {
                Some(DownloadEnd::Failed(why)) => y = widgets::footnote(c, t, f, y, &fmt::download_failure(l, why)),
                Some(DownloadEnd::Stopped) => y = widgets::footnote(c, t, f, y, l.pick(texts::update::PAUSED)),
                _ => {}
            }
            let title = l.pick(if matches!(have, Have::Part(_)) { texts::update::RESUME } else { texts::update::DOWNLOAD });
            let had = match have {
                Have::Part(done) => Some(texts::update::downloaded(l, fmt::file_size(done))),
                _ => None,
            };
            let sub = if !s.data.storage_open() {
                Some(l.pick(texts::decrypt::NEEDED))
            } else if !s.online() {
                Some(l.pick(texts::update::WLAN_FIRST))
            } else {
                had.as_deref()
            };
            let row = Row::new(title);
            let download = widgets::list(c, t, f, y + t.m.card_gap, &[sub.map_or(row, |sub| row.subtitle(sub))]);
            out.extend(hits(&download.rows, &[Action::Download]));
            y = download.bottom;
        }
    }
    let saved = texts::update::saved_in(l, DOWNLOADS);
    let points = [l.pick(texts::update::KEEPS_DATA), saved.as_str(), l.pick(texts::update::RESUMABLE), l.pick(texts::update::OPTIMIZES)];
    widgets::notes(c, t, f, y + t.m.card_gap, l.pick(texts::common::NOTES), &points)
}

/// What a progress card says of a download, and the share of it done:
/// what an earlier download left being checked, or the rest coming at
/// `rate` bytes a second.
fn downloaded(l: Lang, progress: Progress, rate: u64) -> (&'static str, String, Option<f32>) {
    match progress {
        Progress::Checking { done, total } => (l.pick(texts::update::CHECKING_PART), format!("{} / {}", fmt::file_size(done), fmt::file_size(total)), Some(share(done, total))),
        Progress::Downloading { done, total } => (
            l.pick(texts::update::DOWNLOADING),
            format!("{} / {} · {}/s", fmt::file_size(done), fmt::file_size(total), fmt::file_size(rate)),
            Some(share(done, total)),
        ),
    }
}

/// What a progress card says of a download that waits for a network that
/// reaches the internet: how far it had come, where that is known.
fn waiting(l: Lang, progress: Option<Progress>) -> (&'static str, String, Option<f32>) {
    let heading = l.pick(texts::update::WAITING_NETWORK);
    match progress {
        Some(Progress::Downloading { done, total }) => (heading, format!("{} / {}", fmt::file_size(done), fmt::file_size(total)), Some(share(done, total))),
        Some(Progress::Checking { .. }) | None => (heading, String::new(), None),
    }
}

/// Skyward's own update: the build running now; Skyward's newest release
/// on GitHub, and updating to it; then what to note before updating.
pub fn skyward_update(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::common::THIS_PHONE));
    let y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::update::CURRENT_VERSION), VERSION.to_string())]);
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::update::ONLINE));
    let y = skyward_online(&mut c, cx, y, &mut out);
    let points = [l.pick(texts::skyward_update::FROM_GITHUB), l.pick(texts::skyward_update::BOTH_SLOTS), l.pick(texts::skyward_update::REBOOT_TO_USE)];
    let y = widgets::notes(&mut c, t, f, y + t.m.card_gap, l.pick(texts::common::NOTES), &points);
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::SKYWARD_UPDATE), top)
}

/// Asking GitHub for Skyward's newest release, then updating to it: its
/// build for the phone downloaded and written into the recovery partitions,
/// how far that has come, and how it ended.
fn skyward_online(c: &mut Canvas, cx: &Ctx, y: f32, out: &mut Vec<Hit>) -> f32 {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let gap = t.m.card_gap;
    let newest = match &s.skyward_check {
        SkywardCheck::Asking => return widgets::list(c, t, f, y, &[Row::new(l.pick(texts::update::CHECKING)).trail(Trail::None)]).bottom,
        SkywardCheck::Answered(n) => n,
        other => {
            let mut row = Row::new(l.pick(texts::update::CHECK));
            if !s.online() {
                row = row.subtitle(l.pick(texts::update::WLAN_FIRST));
            }
            let check = widgets::list(c, t, f, y, &[row]);
            out.extend(hits(&check.rows, &[Action::CheckSkyward]));
            return match other {
                SkywardCheck::Failed(why) => widgets::footnote(c, t, f, check.bottom, &fmt::unanswered(l, why)),
                _ => check.bottom,
            };
        }
    };
    let version = &newest.version;
    let (title, detail) = match (newest.newer, &newest.build) {
        (true, Some(build)) => (texts::update::new_version_named(l, version), texts::skyward_update::package(l, fmt::file_size(build.size))),
        (true, None) => (texts::update::new_version_named(l, version), l.pick(texts::skyward_update::NO_PACKAGE).to_string()),
        (false, _) => (l.pick(texts::update::UP_TO_DATE).to_string(), texts::skyward_update::newest_is(l, version)),
    };
    let y = widgets::list(c, t, f, y, &[Row::new(&title).icon(GREEN, Icon::Install).subtitle(&detail).trail(Trail::None)]).bottom;
    if !newest.newer || newest.build.is_none() {
        return y;
    }
    match &s.skyward_job {
        Some(job) if job.outcome.is_none() => {
            let (heading, detail, share) = match job.stage {
                None if job.waiting => waiting(l, None),
                Some(SkywardStage::Download(p)) if job.waiting => waiting(l, Some(p)),
                None => (l.pick(texts::installing::GETTING_READY), String::new(), None),
                Some(SkywardStage::Download(p)) => downloaded(l, p, job.rate),
                Some(SkywardStage::Write { done, total }) => {
                    let part = share(done, total);
                    (l.pick(texts::skyward_update::WRITING), texts::common::share_done(l, percent(part)), Some(part))
                }
            };
            let y = widgets::progress_card(c, t, f, y + gap, heading, &detail, share);
            if matches!(job.stage, Some(SkywardStage::Write { .. })) {
                return widgets::footnote(c, t, f, y, l.pick(texts::skyward_update::KEEP_POWER));
            }
            let stop = widgets::list(c, t, f, y + gap, &[Row::new(l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP })).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopSkywardUpdate]));
            }
            stop.bottom
        }
        Some(SkywardJob { outcome: Some(SkywardEnd::Updated(slots)), .. }) => {
            let detail = match slots.as_slice() {
                [slot] => texts::skyward_update::in_one(l, version, slot.letter()),
                [a, b] => texts::skyward_update::in_two(l, version, a.letter(), b.letter()),
                other => unreachable!("a phone has two slots, and Skyward went into {other:?}"),
            };
            let y = widgets::list(c, t, f, y + gap, &[standing(l.pick(texts::skyward_update::SUCCEEDED), GREEN, Icon::Install, &detail)]).bottom;
            let restart = widgets::list(c, t, f, y + gap, &[Row::new(l.pick(texts::installed::REBOOT_TO_RECOVERY)).icon(ORANGE, Icon::Power)]);
            out.extend(hits(&restart.rows, &[Action::RebootTo(Target::Recovery)]));
            restart.bottom
        }
        job => {
            let mut y = y;
            match job.as_ref().and_then(|j| j.outcome.as_ref()) {
                Some(SkywardEnd::Stopped) => y = widgets::footnote(c, t, f, y, l.pick(texts::skyward_update::STOPPED)),
                Some(SkywardEnd::LowCharge { level, charging }) => y = widgets::footnote(c, t, f, y, &fmt::low_charge(l, *level, *charging)),
                Some(SkywardEnd::Download(why)) => y = widgets::footnote(c, t, f, y, &fmt::skyward_download_failure(l, why)),
                Some(SkywardEnd::NotWritten(why)) => {
                    y = widgets::footnote(c, t, f, y, l.pick(texts::skyward_update::NOT_WRITTEN));
                    y = widgets::footnote(c, t, f, y, why);
                }
                Some(SkywardEnd::WriteFailed(slots, why)) => {
                    let warning = match slots.as_slice() {
                        [slot] => texts::skyward_update::partly_one(l, slot.letter()),
                        [a, b] => texts::skyward_update::partly_two(l, a.letter(), b.letter()),
                        other => unreachable!("a phone has two slots, and Skyward was written to {other:?}"),
                    };
                    y = widgets::footnote(c, t, f, y, &warning);
                    y = widgets::footnote(c, t, f, y, why);
                }
                Some(SkywardEnd::Updated(_)) => unreachable!("an update that went in shows how it did"),
                None => {}
            }
            let mut row = Row::new(l.pick(texts::skyward_update::DOWNLOAD_AND_UPDATE));
            if !s.online() {
                row = row.subtitle(l.pick(texts::update::WLAN_FIRST));
            }
            let update = widgets::list(c, t, f, y + gap, &[row]);
            out.extend(hits(&update.rows, &[Action::UpdateSkyward]));
            update.bottom
        }
    }
}

/// The WLAN switch; then the network chosen and how joining it goes, and
/// the networks in range, strongest first.
pub fn wlan(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let w = s.wlan.as_ref().expect("the WLAN page shows on a phone whose WLAN is brought up");
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let on = !matches!(w.power, Power::Off | Power::Failed(_));
    let switch = widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::page::WLAN)).trail(Trail::Switch(on))]);
    out.extend(hits(&switch.rows, &[Action::Toggle(Switch::Wlan)]));
    let mut y = switch.bottom;
    match &w.power {
        Power::Off => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wlan::TURN_ON_NOTE)),
        Power::Failed(why) => y = widgets::footnote(&mut c, t, f, y, &texts::wlan::cant_turn_on(l, why)),
        Power::Starting => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wlan::TURNING_ON_WLAN)),
        Power::On => {
            let locked = |s: Security| !matches!(s, Security::Open | Security::Owe);
            // The network chosen stands out in the accent, as the stock
            // page shows the one it is on.
            if let Some(j) = &w.joined {
                let found = w.networks.iter().find(|n| n.ssid == j.ssid);
                let (signal, bands) = match (&j.stage, found) {
                    (Joining::Connected(link), found) => (Some(link.signal), found.map_or(Bands::of(link.frequency), |n| n.bands)),
                    (_, Some(n)) => (Some(n.signal), n.bands),
                    (_, None) => (None, Bands::default()),
                };
                let tag = fmt::band_tag(bands);
                let mut row = Row::new(&j.name).fan(signal.map_or(0, fmt::signal_level)).subtitle(fmt::joining(l, &j.stage));
                row = row.trail(Trail::Network { locked: locked(j.security) });
                if let Some(tag) = &tag {
                    row = row.tag(tag);
                }
                let joined = widgets::list_toned(&mut c, t, f, y + t.m.card_gap, &[row], &Tone::lit(t));
                out.extend(hits(&joined.rows, &[Action::OpenJoined]));
                out.push(Hit { rect: widgets::round_button(t, joined.rows[0]), action: Action::JoinedDetails });
                y = joined.bottom;
                if let Joining::Connected(link) = &j.stage
                    && let Some(note) = link.reach.as_ref().and_then(|r| fmt::reach(l, r))
                {
                    y = widgets::footnote(&mut c, t, f, y, &note);
                }
            }
            let others: Vec<(usize, &Network)> =
                w.networks.iter().enumerate().filter(|(_, n)| w.joined.as_ref().is_none_or(|j| j.ssid != n.ssid)).collect();
            let (below, rescan) = widgets::section_action(&mut c, t, f, y, l.pick(texts::wlan::NEARBY), l.pick(texts::wlan::REFRESH));
            out.push(Hit { rect: rescan, action: Action::Rescan });
            y = below;
            if others.is_empty() {
                y = widgets::footnote(&mut c, t, f, y - t.m.dp(10.0), l.pick(texts::wlan::LOOKING)) + t.m.card_gap;
            }
            let tags: Vec<Option<String>> = others.iter().map(|(_, n)| fmt::band_tag(n.bands)).collect();
            let mut rows: Vec<Row> = others
                .iter()
                .zip(&tags)
                .map(|((_, n), tag)| {
                    let mut row = Row::new(&n.name).fan(fmt::signal_level(n.signal)).trail(Trail::Network { locked: locked(n.security) });
                    // One joined before is joined again with what is kept
                    // of it.
                    if s.saved.of(n).is_some() {
                        row = row.subtitle(l.pick(texts::wlan::SAVED));
                    }
                    match tag {
                        Some(tag) => row.tag(tag),
                        None => row,
                    }
                })
                .collect();
            // The list ends with adding a network by hand, as the stock one
            // does.
            rows.push(Row::new(l.pick(texts::wlan::ADD_NETWORK)).tint(t.pal.accent).trail(Trail::None));
            let list = widgets::list(&mut c, t, f, y, &rows);
            let mut picks: Vec<Action> = others.iter().map(|(k, _)| Action::JoinNetwork(*k)).collect();
            picks.push(Action::AddNetwork);
            out.extend(hits(&list.rows, &picks));
            // The round buttons come after the rows they sit on, and a touch
            // finds the last control under it.
            for (rect, (k, _)) in list.rows.iter().zip(&others) {
                out.push(Hit { rect: widgets::round_button(t, *rect), action: Action::NetworkDetails(*k) });
            }
            y = list.bottom;
            // The networks kept that no scan finds come last, each to be
            // looked at and forgotten.
            let away: Vec<(usize, &Saved)> = s
                .saved
                .all()
                .iter()
                .enumerate()
                .filter(|(_, k)| w.joined.as_ref().is_none_or(|j| j.ssid != k.ssid) && !w.networks.iter().any(|n| n.ssid == k.ssid && k.fits(n.security)))
                .collect();
            if !away.is_empty() {
                y = widgets::section(&mut c, t, f, y, l.pick(texts::wlan::SAVED_NETWORKS));
                let names: Vec<String> = away.iter().map(|(_, k)| k.name()).collect();
                let rows: Vec<Row> = away
                    .iter()
                    .zip(&names)
                    .map(|((_, k), name)| Row::new(name).fan(0).subtitle(l.pick(texts::wlan::OUT_OF_RANGE)).trail(Trail::Network { locked: locked(k.security) }))
                    .collect();
                let list = widgets::list(&mut c, t, f, y, &rows);
                let picks: Vec<Action> = away.iter().map(|(k, _)| Action::SavedDetails(*k)).collect();
                out.extend(hits(&list.rows, &picks));
                y = list.bottom;
            }
        }
    }
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::WLAN), top)
}

/// The password of the network chosen: its name, what is typed, a switch
/// to show it, and the keyboard.
pub fn wlan_password(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let network = s.joining.as_ref().expect("the password page is for a network");
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, &network.name);
    let field = widgets::text_field(&mut c, t, f, y, &s.password, !s.show_password);
    out.push(Hit { rect: field.text.rect, action: Action::Caret });
    let show =
        widgets::list(&mut c, t, f, field.bottom + t.m.card_gap, &[Row::new(l.pick(texts::wlan::SHOW_PASSWORD)).trail(Trail::Switch(s.show_password))]);
    out.extend(hits(&show.rows, &[Action::Toggle(Switch::ShowPassword)]));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::wlan::CONNECT), &mut out);
    Frame { caret: Some(field.caret), fields: vec![(Action::Caret, field.text)], ..Frame::new(t, c, out, l.pick(texts::wlan::ENTER_PASSWORD), top) }
}

/// A network added by hand: its name, how it is protected, its password
/// where it takes one with the switch that shows it, and the keyboard,
/// which types into the field touched. The protections open over the page
/// from their row, which alone then answers a touch.
pub fn wlan_add(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let a = s.adding.as_ref().expect("the page adds a network");
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::wlan::NETWORK_NAME));
    let name = widgets::text_field(&mut c, t, f, y, &a.name, false);
    let mut caret = name.caret;
    let mut fields = vec![(Action::TypeInto(Field::Name), name.text)];
    // Held down while its list is open, as the stock row stays.
    let tone = if a.choosing { Tone::page(&t.pressed()) } else { Tone::page(t) };
    let protection = [Row::new(l.pick(texts::wlan::SECURITY_TITLE)).trail(Trail::Choice(fmt::security(l, a.security)))];
    let security = widgets::list_toned(&mut c, t, f, name.bottom + m.card_gap, &protection, &tone);
    out.extend(hits(&security.rows, &[Action::ChooseSecurity]));
    if a.security.password() {
        let y = widgets::section(&mut c, t, f, security.bottom, l.pick(texts::wlan::PASSWORD));
        let password = widgets::text_field(&mut c, t, f, y, &s.password, !s.show_password);
        fields.push((Action::TypeInto(Field::Password), password.text));
        if a.field == Field::Password {
            caret = password.caret;
        }
        let rows = [Row::new(l.pick(texts::wlan::SHOW_PASSWORD)).trail(Trail::Switch(s.show_password))];
        let show = widgets::list(&mut c, t, f, password.bottom + m.card_gap, &rows);
        out.extend(hits(&show.rows, &[Action::Toggle(Switch::ShowPassword)]));
    }
    out.extend(fields.iter().map(|(action, text)| Hit { rect: text.rect, action: *action }));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::wlan::CONNECT), &mut out);
    if !a.choosing {
        return Frame { caret: Some(caret), fields, ..Frame::new(t, c, out, l.pick(texts::wlan::ADD_NETWORK), top) };
    }
    // A touch anywhere off the list closes it.
    out.clear();
    out.push(Hit { rect: Rect::new(0.0, 0.0, m.w as f32, m.h as f32), action: Action::CloseChoices });
    let names = ADDABLE.map(|p| fmt::security(l, p));
    let chosen = ADDABLE.iter().position(|&p| p == a.security);
    let held = ADDABLE.iter().position(|&p| s.held.contains(&Action::PickSecurity(p)));
    let list = widgets::choices(&mut c, t, f, security.rows[0], &names, chosen, held);
    out.extend(hits(&list, &ADDABLE.map(Action::PickSecurity)));
    Frame::new(t, c, out, l.pick(texts::wlan::ADD_NETWORK), top)
}

/// A network's details, in the stock page's grid: for the one chosen, how
/// joining it goes and what it gave, leaving it where it is kept, and
/// forgetting it; for any other, how strong and how protected it is, or
/// that it is out of range, and forgetting it where it is kept.
pub fn wlan_network(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let network = s.details.as_ref().expect("the details page is of a network");
    let w = s.wlan.as_ref().expect("the details page shows on a phone whose WLAN is brought up");
    let joined = w.joined.as_ref().filter(|j| j.ssid == network.ssid);
    let y = widgets::section_first(&mut c, t, f, top, &network.name);
    let detail = |icon, title, value: String| Detail { icon, title, value };
    let security = detail(Outline::Shield, l.pick(texts::wlan::SECURITY_TITLE), fmt::security(l, network.security).to_string());
    let signal = l.pick(texts::wlan::SIGNAL_STRENGTH);
    let title = l.pick(texts::wlan::DETAILS);
    let forget = Row::new(l.pick(texts::wlan::FORGET)).tint(t.pal.danger).trail(Trail::None);
    let Some(j) = joined else {
        let found = w.networks.iter().any(|n| n.ssid == network.ssid && n.security == network.security);
        let items = match found {
            true => vec![
                detail(Outline::Wifi, l.pick(texts::wlan::BANDS), fmt::bands(l, network.bands)),
                detail(Outline::Signal, signal, fmt::signal(l, network.signal).to_string()),
                security,
            ],
            false => vec![detail(Outline::Info, l.pick(texts::wlan::STATUS), l.pick(texts::wlan::OUT_OF_RANGE).to_string()), security],
        };
        let mut y = widgets::detail_grid(&mut c, t, f, y, &items);
        if s.saved.of(network).is_some() {
            let forget = widgets::list(&mut c, t, f, y + t.m.card_gap, &[forget]);
            out.extend(hits(&forget.rows, &[Action::ForgetNetwork]));
            y = forget.bottom;
        }
        return Frame::new(t, fit(c, t, y), out, title, top);
    };
    let mut items = vec![detail(Outline::Info, l.pick(texts::wlan::STATUS), fmt::joining(l, &j.stage).to_string())];
    match &j.stage {
        Joining::Connected(link) => {
            if let Some(n) = link.generation {
                items.push(detail(Outline::Wifi, l.pick(texts::wlan::STANDARD), fmt::generation(l, n)));
            }
            if let Some(speed) = link.speed {
                items.push(detail(Outline::Speed, l.pick(texts::wlan::LINK_SPEED), format!("{speed} Mbps")));
            }
            items.push(detail(Outline::Signal, signal, fmt::signal(l, link.signal).to_string()));
            items.push(security);
            items.push(detail(Outline::Address, l.pick(texts::wlan::IP_ADDRESS), link.address.to_string()));
            items.push(detail(Outline::Mask, l.pick(texts::wlan::SUBNET_MASK), link.mask.to_string()));
            if let Some(router) = link.router {
                items.push(detail(Outline::Router, l.pick(texts::wlan::ROUTER), router.to_string()));
            }
        }
        _ => {
            items.push(detail(Outline::Signal, signal, fmt::signal(l, network.signal).to_string()));
            items.push(security);
        }
    }
    let y = widgets::detail_grid(&mut c, t, f, y, &items);
    // A network kept can be left and stay kept; forgetting it leaves it
    // too.
    let (rows, picks) = match s.saved.get(&network.ssid) {
        Some(_) => (vec![Row::new(l.pick(texts::wlan::DISCONNECT)).tint(t.pal.accent).trail(Trail::None), forget], vec![Action::LeaveNetwork, Action::ForgetNetwork]),
        None => (vec![forget], vec![Action::ForgetNetwork]),
    };
    let leave = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
    out.extend(hits(&leave.rows, &picks));
    Frame::new(t, fit(c, t, leave.bottom), out, title, top)
}

/// The file manager, every entry of the folder shown, folders first.
pub fn files(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let (root, none) = (l.pick(texts::files::ROOT), l.pick(texts::files::NONE));
    // With its entries ticked, the folder counts them in its title, its
    // round button ticks them all, and the bar held at the bottom copies,
    // moves or deletes those ticked, faint while none is.
    if let Some(ticked) = &s.ticked {
        let look = |look: DockButton| if ticked.is_empty() { DockButton::Faint } else { look };
        let buttons = [
            (l.pick(texts::files::COPY), look(DockButton::Plain)),
            (l.pick(texts::files::MOVE_TO), look(DockButton::Plain)),
            (l.pick(texts::files::DELETE), look(DockButton::Danger)),
        ];
        let (canvas, rects) = widgets::dock_bar(t, f, files::page(t), None, &buttons);
        let acts = [Action::PickTicked(FileOp::Copy), Action::PickTicked(FileOp::Move), Action::DeleteTicked];
        let title: Cow<'static, str> = match ticked.len() {
            0 => l.pick(texts::files::TICK_ENTRIES).into(),
            n => texts::files::ticked(l, n as u64).into(),
        };
        let all = Some((widgets::Glyph::TickAll, Action::TickAll));
        let dock = Some(Dock { canvas, hits: hits(&rects, &acts) });
        return Frame { dock, button: all, ..listing(cx, &s.files, root, None, none, Action::TickEntry, title) };
    }
    // Entries picked to copy or move go to the folder shown, from the bar
    // held at the bottom, which counts them when they are several.
    let dock = s.clip.as_ref().map(|clip| {
        let go = l.pick(match clip.op {
            FileOp::Copy => texts::files::COPY_HERE,
            FileOp::Move => texts::files::MOVE_HERE,
        });
        let several = (clip.paths.len() > 1).then(|| texts::files::line::items(l, clip.paths.len() as u64));
        let buttons = [(l.pick(texts::common::CANCEL), DockButton::Plain), (go, DockButton::Accent)];
        let (canvas, rects) = widgets::dock_bar(t, f, files::page(t), several.as_deref(), &buttons);
        Dock { canvas, hits: hits(&rects, &[Action::Unpick, Action::Paste]) }
    });
    let button = Some((widgets::Glyph::Terminal, Action::TerminalHere));
    // A folder that was read has more done in it from its second round
    // button, which opens a list under itself.
    let second = s.files.entries.is_ok().then_some((widgets::Glyph::More, Action::OpenFolderMenu));
    let menu = s.folder_menu.then(|| folder_menu(t, f, s));
    Frame { dock, button, second, menu, ..listing(cx, &s.files, root, None, none, Action::OpenEntry, l.pick(texts::page::FILES).into()) }
}

/// A place's folders and the files in them that can be installed, to
/// choose one. A USB drive's page waits for one to be plugged in, and the
/// drive's files show as soon as it is.
pub fn choose(cx: &Ctx, place: Place) -> Frame {
    let (s, l) = (cx.state, cx.state.lang);
    let unreadable;
    let absent = match (place, &s.usb_drive) {
        (Place::UsbDrive, None) => Some((l.pick(texts::choose::NO_USB_DRIVE), l.pick(texts::choose::CONNECT_USB_DRIVE))),
        (Place::UsbDrive, Some(UsbDrive::Unreadable(why))) => {
            unreadable = texts::choose::usb_drive_format(l, why);
            Some((l.pick(texts::usb_drive::UNREADABLE), unreadable.as_str()))
        }
        _ => None,
    };
    let empty = l.pick(texts::choose::NONE);
    listing(cx, s.folder(Screen::Choose(place)), place_name(l, place), absent, empty, Action::ChooseEntry, l.pick(texts::choose::TITLE).into())
}

/// A folder laid out as the stock file manager lays one out: the path as
/// capsules from `top`, held under the bar once scrolled there, then the
/// entries in one list on the plain page, each row drawn as it scrolls into
/// view and touched for `action`. In place of the list, `absent` says why
/// nothing of the folder can be shown, and `empty` that it holds nothing.
fn listing(
    cx: &Ctx,
    folder: &Folder,
    top: &str,
    absent: Option<(&str, &str)>,
    empty: &str,
    action: fn(usize) -> Action,
    title: Cow<'static, str>,
) -> Frame {
    let (t, f) = (cx.t, cx.f);
    let bg = files::page(t);
    let mut c = sheet(cx, t.m.h, bg);
    let rows = match (absent, &folder.entries) {
        (Some((note, why)), _) => {
            files::note(&mut c, t, f, note, Some(why));
            None
        }
        (None, Err(why)) => {
            files::note(&mut c, t, f, cx.state.lang.pick(texts::files::UNREADABLE), Some(why));
            None
        }
        (None, Ok(entries)) if entries.is_empty() => {
            files::note(&mut c, t, f, empty, None);
            None
        }
        (None, Ok(entries)) => Some(files::rows(t, f, entries, action)),
    };
    let pinned = Some(files::strip(t, f, top, &folder.path));
    Frame { bg, rows, pinned, ..Frame::new(t, c, Vec::new(), title, t.m.dp(files::STRIP_TOP_DP)) }
}

/// Row `i` of the page's long list over the whole of `c`, sized for it,
/// drawn as the row comes into view.
pub fn row(screen: Screen, cx: &Ctx, i: usize, c: &mut Canvas) {
    match screen {
        Screen::Files | Screen::Choose(_) => {
            let folder = cx.state.folder(screen);
            let entries = folder.entries.as_ref().expect("a folder listed draws its rows");
            let ticked = cx.state.ticked.as_ref().filter(|_| screen == Screen::Files).map(|ticked| ticked.contains(&entries[i].name));
            files::row(c, cx.t, cx.f, cx.state.lang, &entries[i], folder.listed, cx.state.zone(), ticked);
        }
        Screen::Installing => widgets::output_row(c, cx.t, cx.f, &cx.state.script_output, i),
        Screen::PartWork => {
            let work = cx.state.part_work.as_ref().expect("the page of partition work shows work");
            widgets::output_row(c, cx.t, cx.f, &work.output, i)
        }
        other => unreachable!("{other:?} draws no list row by row"),
    }
}

/// One entry of a folder, a file or a folder: what it is, and what can be
/// done with it. Deleting asks first, with a swipe.
pub fn file_info(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let e = s.file.as_ref().expect("the file page shows an entry");
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let folder = matches!(e.kind, FileKind::Folder { .. });
    let mut facts = vec![
        (l.pick(texts::files::NAME), e.name.clone()),
        (l.pick(texts::common::LOCATION), Path::new(&s.files.path).join(&e.name).to_string_lossy().into_owned()),
    ];
    let holds = l.pick(texts::files::HOLDS);
    match &e.kind {
        FileKind::Link { target, .. } => facts.push((l.pick(texts::files::POINTS_TO), target.clone())),
        FileKind::Folder { items: Some(n) } => facts.push((holds, texts::files::line::items(l, *n as u64))),
        FileKind::Folder { items: None } => facts.push((holds, l.pick(texts::common::UNREADABLE).to_string())),
        FileKind::File | FileKind::Special => facts.push((l.pick(texts::common::SIZE), texts::files::size(l, e.size, fmt::file_size(e.size)))),
    }
    facts.push((l.pick(texts::files::MODIFIED), fmt::datetime(l, e.modified, s.zone())));
    facts.push((l.pick(texts::files::PERMISSIONS), texts::files::owned_by(l, fmt::mode(e.mode), e.uid, e.gid)));
    let y = widgets::info_card(&mut c, t, f, top, &facts);
    let mut rows = Vec::new();
    let mut acts = Vec::new();
    // Images are flashed; packages and zips that install themselves are
    // installed.
    if installs(e) {
        let image = Path::new(&e.name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("img"));
        rows.push(Row::new(l.pick(if image { texts::files::FLASH } else { texts::page::INSTALL })));
        acts.push(Action::InstallEntry);
    }
    if e.kind == FileKind::File {
        rows.push(Row::new(l.pick(texts::files::EDIT)));
        acts.push(Action::EditEntry);
    }
    rows.extend([Row::new(l.pick(texts::files::COPY)), Row::new(l.pick(texts::files::MOVE_TO)), Row::new(l.pick(texts::files::RENAME))]);
    acts.extend([Action::PickEntry(FileOp::Copy), Action::PickEntry(FileOp::Move), Action::RenameEntry]);
    // A link's own permissions mean nothing; its target is changed where
    // it is.
    if !matches!(e.kind, FileKind::Link { .. }) {
        rows.push(Row::new(l.pick(texts::files::CHANGE_PERMISSIONS)));
        acts.push(Action::OpenPermissions);
    }
    rows.push(Row::new(l.pick(texts::files::DELETE)).tint(t.pal.danger).trail(Trail::None));
    acts.push(Action::AskDelete);
    let actions = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
    let mut out = hits(&actions.rows, &acts);
    let mut bottom = actions.bottom;
    if s.asking_delete {
        let what = match folder {
            true => texts::files::ask_delete_folder(l, &e.name),
            false => texts::files::ask_delete(l, &e.name),
        };
        let y = widgets::footnote(&mut c, t, f, actions.bottom, &what);
        let (label, danger) = confirm_label(Confirm::DeleteEntry, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::DeleteEntry) });
        bottom = track.y + track.h;
    }
    let title = l.pick(if folder { texts::files::FOLDER_INFO } else { texts::files::FILE_INFO });
    Frame::new(t, fit(c, t, bottom), out, title, top)
}

/// The permission bits of the entry the file page shows, a switch each that
/// takes effect at once: reading, writing and running for its owner, its
/// group and everyone else, then the set-ID and sticky bits.
pub fn permissions(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let e = s.file.as_ref().expect("the permissions page shows an entry");
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mode = e.mode & 0o7777;
    let bits = fmt::mode(e.mode);
    use texts::files::mode as said;
    let facts = [(l.pick(texts::files::NAME), e.name.clone()), (l.pick(texts::files::PERMISSIONS), said::bits(l, bits, format!("{mode:04o}")))];
    let mut y = widgets::info_card(&mut c, t, f, top, &facts);
    let mut out = Vec::new();
    let classes = [(said::OWNER, 6), (said::GROUP, 3), (said::OTHERS, 0)];
    let (read, write, run) = (l.pick(said::READ), l.pick(said::WRITE), l.pick(said::EXECUTE));
    let groups = classes.map(|(title, shift)| (l.pick(title), [(read, 4 << shift), (write, 2 << shift), (run, 1 << shift)]));
    let special = (l.pick(said::SPECIAL), [("SUID", 0o4000), ("SGID", 0o2000), (l.pick(said::STICKY), 0o1000)]);
    for (title, bits) in groups.into_iter().chain([special]) {
        y = widgets::section(&mut c, t, f, y, title);
        let rows = bits.map(|(name, bit)| Row::new(name).trail(Trail::Switch(mode & bit != 0)));
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(hits(&list.rows, &bits.map(|(_, bit)| Action::ModeBit(bit))));
        y = list.bottom;
    }
    Frame::new(t, fit(c, t, y), out, l.pick(texts::files::CHANGE_PERMISSIONS), top)
}

/// A new name for the entry the file page shows, typed on the keyboard.
pub fn rename(cx: &Ctx) -> Frame {
    name_page(cx, texts::files::RENAME, texts::files::RENAME_NOTE)
}

/// A page that types an entry's name: the field at its top, `note` under
/// it, and the keyboard.
fn name_page(cx: &Ctx, title: Text, note: Text) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let field = widgets::text_field(&mut c, t, f, top, &s.new_name, false);
    let mut out = vec![Hit { rect: field.text.rect, action: Action::Caret }];
    widgets::footnote(&mut c, t, f, field.bottom, l.pick(note));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::common::DONE), &mut out);
    Frame { caret: Some(field.caret), fields: vec![(Action::Caret, field.text)], ..Frame::new(t, c, out, l.pick(title), top) }
}

/// The name of a folder to make in the folder the file manager shows,
/// typed on the keyboard as an entry's new name is.
pub fn new_folder(cx: &Ctx) -> Frame {
    name_page(cx, texts::files::NEW_FOLDER, texts::files::NEW_FOLDER_NOTE)
}

/// The name of a file to make in the folder the file manager shows and
/// open in the editor, typed on the keyboard as a new folder's is.
pub fn new_file(cx: &Ctx) -> Frame {
    name_page(cx, texts::files::NEW_FILE, texts::files::NEW_FILE_NOTE)
}

/// The list open under the file manager's second round button: what can
/// be done in the folder shown, the choice a finger holds darkened.
pub fn folder_menu(t: &Theme, f: &Fonts, s: &State) -> Menu {
    let l = s.lang;
    let items = s.folder_menu_items();
    let names: Vec<&str> = items
        .iter()
        .map(|item| match item {
            Action::TickEntries => l.pick(texts::files::TICK),
            Action::NewFolder => l.pick(texts::files::NEW_FOLDER),
            Action::NewFile => l.pick(texts::files::NEW_FILE),
            other => unreachable!("{other:?} is not in the folder's list"),
        })
        .collect();
    let held = items.iter().position(|item| s.held.contains(item));
    let (canvas, at, rects) = widgets::button_menu(t, f, 1, &names, held);
    Menu { canvas, at, hits: hits(&rects, &items) }
}

/// The folder entries go to already holds the names of some: which, and
/// what to do with them all.
pub fn clash(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let clash = s.clash.as_ref().expect("the clash page shows a clash");
    let (clip, into, folders) = (&clash.clip, &clash.into, clash.folders);
    use texts::files::clash as said;
    // One name is told in a sentence; several are listed under a sentence
    // of their own. A folder can go into the folder of its name; replacing
    // that one takes all it holds with it, which the choice says.
    let (there, merge, replace, skip, keep_both) = match &clash.taken[..] {
        [name] => {
            let replace = if folders { said::REPLACE_FOLDER_NOTE } else { said::REPLACE_NOTE };
            let skip = match clip.op {
                FileOp::Copy => said::SKIP_COPY,
                FileOp::Move => said::SKIP_MOVE,
            };
            (said::there(l, into, name), said::MERGE_NOTE, replace, skip, said::KEEP_BOTH_NOTE)
        }
        names => {
            let replace = if folders { said::REPLACE_FOLDERS_NOTE_SEVERAL } else { said::REPLACE_NOTE_SEVERAL };
            let skip = match clip.op {
                FileOp::Copy => said::SKIP_COPY_SEVERAL,
                FileOp::Move => said::SKIP_MOVE_SEVERAL,
            };
            let there = format!("{}\n\n{}", said::several(l, into), names.join("\n"));
            (there, said::MERGE_NOTE_SEVERAL, replace, skip, said::KEEP_BOTH_NOTE_SEVERAL)
        }
    };
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let y = widgets::paragraph(&mut c, t, f, top, &there);
    let mut choices = vec![
        (said::REPLACE, replace, ClashChoice::Replace),
        (said::SKIP, skip, ClashChoice::Skip),
        (said::KEEP_BOTH, keep_both, ClashChoice::KeepBoth),
    ];
    if folders {
        choices.insert(0, (said::MERGE, merge, ClashChoice::Merge));
    }
    let rows: Vec<Row> = choices.iter().map(|(title, note, _)| Row::new(l.pick(*title)).subtitle(l.pick(*note))).collect();
    let list = widgets::list(&mut c, t, f, y + t.m.dp(12.0), &rows);
    let out = hits(&list.rows, &choices.iter().map(|(_, _, choice)| Action::Resolve(*choice)).collect::<Vec<_>>());
    Frame::new(t, fit(c, t, list.bottom), out, l.pick(said::TITLE), top)
}

/// The entries ticked in the file manager, about to be deleted: how many
/// and where they are, that they cannot be brought back, and a swipe to
/// delete them.
pub fn delete_entries(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let n = s.ticked.as_ref().expect("the page asks about the entries ticked").len() as u64;
    let mut c = page(cx);
    let top = t.m.content_top;
    let facts = [(l.pick(texts::files::TICKED_ENTRIES), texts::files::line::items(l, n)), (l.pick(texts::common::LOCATION), s.files.path.clone())];
    let y = widgets::info_card(&mut c, t, f, top, &facts);
    let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::files::ASK_DELETE_TICKED));
    let (label, danger) = confirm_label(Confirm::DeleteEntries, s);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    let out = vec![Hit { rect: track, action: Action::Confirm(Confirm::DeleteEntries) }];
    Frame::new(t, c, out, l.pick(texts::files::DELETE), top)
}

/// Copying, moving or deleting: how far it has come and a way to stop it,
/// then, if it did not finish, why.
pub fn file_job(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let job = s.job.as_ref().expect("the job page shows work on files");
    use texts::files::job as said;
    // One entry is named; several are counted.
    let paths = job.task.paths();
    let name = match paths {
        [path] => Path::new(path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned()),
        several => texts::files::line::items(l, several.len() as u64),
    };
    let share = |(done, total): (u64, u64)| if total == 0 { 0.0 } else { done as f32 / total as f32 };
    // The bar stays while the work measures, so that the button under it
    // does not move. Deleting, and copying entries that hold no bytes, is
    // counted in entries.
    let (detail, done) = match (job.progress, &job.task) {
        (None, _) => (l.pick(texts::installing::GETTING_READY).to_string(), 0.0),
        (Some((bytes, _)), FileTask::Copy { .. }) if bytes.1 > 0 => (said::copied_of(l, fmt::file_size(bytes.0), fmt::file_size(bytes.1)), share(bytes)),
        (Some((bytes, _)), FileTask::Move { .. }) if bytes.1 > 0 => (said::moved_of(l, fmt::file_size(bytes.0), fmt::file_size(bytes.1)), share(bytes)),
        (Some((_, entries)), FileTask::Copy { .. }) => (said::copied_items(l, entries.0, entries.1), share(entries)),
        (Some((_, entries)), FileTask::Move { .. }) => (said::moved_items(l, entries.0, entries.1), share(entries)),
        (Some((_, entries)), FileTask::Delete { .. }) => (said::deleted_items(l, entries.0, entries.1), share(entries)),
    };
    let mut c = page(cx);
    let top = t.m.content_top;
    let y = widgets::progress_card(&mut c, t, f, top, &name, &detail, Some(done));
    let mut out = Vec::new();
    match &job.outcome {
        None => {
            let label = l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP });
            let stop = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopJob]));
            }
        }
        Some(end) => {
            let why = match (end, &job.task) {
                (JobEnd::Stopped, FileTask::Copy { .. }) => l.pick(said::COPY_STOPPED).to_string(),
                (JobEnd::Stopped, FileTask::Move { .. }) => l.pick(said::MOVE_STOPPED).to_string(),
                (JobEnd::Stopped, FileTask::Delete { .. }) => l.pick(said::DELETE_STOPPED).to_string(),
                (JobEnd::Failed(why), FileTask::Copy { .. }) => said::copy_failed(l, why),
                (JobEnd::Failed(why), FileTask::Move { .. }) => said::move_failed(l, why),
                (JobEnd::Failed(why), FileTask::Delete { .. }) => said::delete_failed(l, why),
                (JobEnd::Done, _) => unreachable!("work done leaves its page"),
            };
            // Of several entries, how many the work was through with and
            // how many it left, the one it was on among them.
            let mut y = y;
            if paths.len() > 1 {
                let (did, left) = match &job.task {
                    FileTask::Copy { .. } => (said::COPIED, said::NOT_COPIED),
                    FileTask::Move { .. } => (said::MOVED, said::NOT_MOVED),
                    FileTask::Delete { .. } => (said::DELETED, said::NOT_DELETED),
                };
                let rest = paths.len() as u64 - job.finished;
                let facts = [(l.pick(did), texts::files::line::items(l, job.finished)), (l.pick(left), texts::files::line::items(l, rest))];
                y = widgets::info_card(&mut c, t, f, y + t.m.card_gap, &facts);
            }
            let y = widgets::footnote(&mut c, t, f, y, &why);
            let finish = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::common::DONE)).trail(Trail::None)]);
            out.extend(hits(&finish.rows, &[Action::Back]));
        }
    }
    let title = l.pick(match (&job.task, job.outcome.is_none()) {
        (FileTask::Copy { .. }, true) => said::COPYING,
        (FileTask::Copy { .. }, false) => said::COPY_INCOMPLETE,
        (FileTask::Move { .. }, true) => said::MOVING,
        (FileTask::Move { .. }, false) => said::MOVE_INCOMPLETE,
        (FileTask::Delete { .. }, true) => said::DELETING,
        (FileTask::Delete { .. }, false) => said::DELETE_INCOMPLETE,
    });
    Frame { back: job.outcome.is_some(), ..Frame::new(t, c, out, title, top) }
}

/// A shell on a terminal: the screen it writes, the keys a phone keyboard
/// lacks, and the keyboard, every key of which goes to the shell.
pub fn terminal(cx: &Ctx) -> Frame {
    let (t, f, s) = (cx.t, cx.f, cx.state);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    keyboard_hits(&mut c, t, f, s, s.lang.pick(texts::keyboard::ENTER), &mut out);
    let l = term::layout(t, f, top);
    term::draw(&mut c, t, f, &l, cx.term);
    let held = cx.term.is_some_and(|term| term.ctrl);
    let keys = term::keys(&mut c, t, f, &l, &term::TERM_KEYS, held);
    out.extend(keys.into_iter().map(|(rect, key)| Hit { rect, action: Action::TermKey(key) }));
    Frame { scrollback: Some((l.card, l.pitch)), ..Frame::new(t, c, out, s.lang.pick(texts::page::TERMINAL), top) }
}

/// A text file being read or edited: its name in the bar, where it is and
/// where the cursor stands, and its lines wrapped on a card beside their
/// numbers. A tap on the text brings up the keyboard under the editor's
/// own keys; the bar that finds and replaces, or the one that goes to a
/// line, takes those keys' place. The round button opens a list of what
/// else can be done, and once the text is changed, the one beside it
/// saves it.
pub fn editor(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let ed = s.editor.as_ref().expect("the editor page shows a file");
    let mut c = page(cx);
    let mut out = Vec::new();
    let under = ed.under();
    if under != Under::Nothing {
        let enter = match &ed.bar {
            None => texts::keyboard::NEW_LINE,
            Some(editor::Bar::Find { field: editor::Field::Query, .. }) => texts::editor::NEXT,
            Some(editor::Bar::Find { field: editor::Field::With, .. }) => texts::editor::REPLACE,
            Some(editor::Bar::Goto { .. }) => texts::editor::GO,
        };
        keyboard_hits(&mut c, t, f, s, l.pick(enter), &mut out);
    }
    let lay = editor::layout(t, editor::cell(t, f), under);
    let held: Vec<EditPart> = s.held.iter().filter_map(|action| if let Action::Edit(part) = action { Some(*part) } else { None }).collect();
    let look = editor::Look { lang: l, held: &held, clip: s.text_clip.is_some() };
    let drawn = editor::draw(&mut c, t, f, &lay, ed, &look);
    out.extend(drawn.parts.into_iter().map(|(rect, part)| Hit { rect, action: Action::Edit(part) }));
    // A field of the bar that finds answers as the part that types into
    // it; the one that takes a line's number is the only field there.
    let fields: Vec<(Action, widgets::TextBox)> = drawn
        .fields
        .into_iter()
        .map(|(field, text)| (field.map_or(Action::Caret, |field| Action::Edit(EditPart::Do(EditAct::Into(field)))), text))
        .collect();
    out.extend(fields.iter().filter(|(action, _)| *action == Action::Caret).map(|(action, text)| Hit { rect: text.rect, action: *action }));
    let button = Some((widgets::Glyph::More, Action::Edit(EditPart::Do(EditAct::Menu))));
    let second = ed.changed().then_some((widgets::Glyph::Done, Action::SaveText));
    let menu = ed.menu.then(|| editor_menu(t, f, s));
    let title = editor::name(&ed.path).to_string();
    Frame { header: false, scrollback: Some((lay.card, lay.pitch)), caret: drawn.caret, fields, button, second, menu, ..Frame::new(t, c, out, title, 0.0) }
}

/// The list open under the editor's round button: what else can be done
/// with the text, the choice a finger holds darkened.
pub fn editor_menu(t: &Theme, f: &Fonts, s: &State) -> Menu {
    let l = s.lang;
    let items: Vec<Action> = s.editor_menu_items().into_iter().map(|act| Action::Edit(EditPart::Do(act))).collect();
    let names: Vec<&str> = s
        .editor_menu_items()
        .into_iter()
        .map(|act| match act {
            EditAct::Find => l.pick(texts::editor::FIND_AND_REPLACE),
            EditAct::Goto => l.pick(texts::editor::GO_TO_LINE),
            EditAct::SelectAll => l.pick(texts::editor::SELECT_ALL),
            EditAct::Paste => l.pick(texts::editor::PASTE),
            other => unreachable!("{other:?} is not in the editor's list"),
        })
        .collect();
    let held = items.iter().position(|item| s.held.contains(item));
    let (canvas, at, rects) = widgets::button_menu(t, f, 0, &names, held);
    Menu { canvas, at, hits: hits(&rects, &items) }
}

/// The file the editor shows has changes not saved and is about to be
/// left: which file, and whether to save them first. Going back keeps
/// editing.
pub fn unsaved(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let ed = s.editor.as_ref().expect("the page asks about the file the editor shows");
    let mut c = page(cx);
    let top = t.m.content_top;
    let y = widgets::paragraph(&mut c, t, f, top, &texts::editor::unsaved(l, editor::name(&ed.path)));
    use texts::editor as said;
    let rows = [(said::SAVE, said::SAVE_NOTE), (said::DISCARD, said::DISCARD_NOTE)].map(|(title, note)| Row::new(l.pick(title)).subtitle(l.pick(note)));
    let list = widgets::list(&mut c, t, f, y + t.m.dp(12.0), &rows);
    let out = hits(&list.rows, &[Action::LeaveEditor { save: true }, Action::LeaveEditor { save: false }]);
    Frame::new(t, c, out, l.pick(said::UNSAVED_TITLE), top)
}

/// The languages the pages speak, each named in itself, to speak another.
pub fn language(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let rows: Vec<Row> = Lang::ALL.iter().map(|&k| Row::new(k.name()).trail(Trail::Check(k == l))).collect();
    let list = widgets::list(&mut c, t, f, top, &rows);
    let out = hits(&list.rows, &Lang::ALL.map(Action::Language));
    Frame::new(t, fit(c, t, list.bottom), out, l.pick(texts::page::LANGUAGE), top)
}

/// The time zone the status bar's clock and the times on the pages keep.
/// On a phone whose installed system's zone is known, a switch follows it
/// and tells which it is; a phone with no system, or one that has set no
/// zone, shows none. Under it a zone is chosen from a part of the world,
/// whose row names the zone kept while that is one of its own.
pub fn time_zone(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = match &s.system_zone {
        Some(zone) => {
            let name = listed(&zone.name).map_or(zone.name.as_str(), |at| l.pick(TIME_ZONES[at].name));
            let system = format!("{} · {name}", fmt::utc_offset(s.now, &zone.rules));
            let follow = Row::new(l.pick(texts::time_zone::FOLLOW_SYSTEM)).subtitle(&system).trail(Trail::Switch(s.follow_system_zone));
            let follow = widgets::list(&mut c, t, f, top, &[follow]);
            out.extend(hits(&follow.rows, &[Action::Toggle(Switch::SystemTimeZone)]));
            widgets::section(&mut c, t, f, follow.bottom, l.pick(texts::time_zone::CHOOSE))
        }
        None => top,
    };
    let kept = s.zone_listed();
    let rows = Region::ALL.map(|region| {
        let row = Row::new(l.pick(region.name()));
        match kept.filter(|&at| TIME_ZONES[at].region == Some(region)) {
            Some(at) => row.trail(Trail::Value(l.pick(TIME_ZONES[at].name))),
            None => row,
        }
    });
    let regions = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&regions.rows, &Region::ALL.map(|region| Action::Open(Screen::TimeZones(region)))));
    let utc = listed(UTC).expect("UTC is a zone listed");
    let offset = fmt::utc_offset(s.now, fmt::rules(utc));
    let universal = Row::new(l.pick(TIME_ZONES[utc].name)).subtitle(&offset).trail(Trail::Check(kept == Some(utc)));
    let universal = widgets::list(&mut c, t, f, regions.bottom + t.m.card_gap, &[universal]);
    out.extend(hits(&universal.rows, &[Action::TimeZone(utc)]));
    let bottom = widgets::footnote(&mut c, t, f, universal.bottom, l.pick(texts::time_zone::NOTE));
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::TIME_ZONE), top)
}

/// The time zones of one part of the world, from the one furthest behind
/// UTC now to the one furthest ahead, each with how far that is and the
/// cities it is known by.
pub fn time_zones(cx: &Ctx, region: Region) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut zones: Vec<usize> = (0..TIME_ZONES.len()).filter(|&at| TIME_ZONES[at].region == Some(region)).collect();
    zones.sort_by_key(|&at| fmt::utc_offset_seconds(s.now, fmt::rules(at)));
    let lines: Vec<String> = zones.iter().map(|&at| format!("{} · {}", fmt::utc_offset(s.now, fmt::rules(at)), l.pick(TIME_ZONES[at].cities))).collect();
    let kept = s.zone_listed();
    let rows: Vec<Row> = zones.iter().zip(&lines).map(|(&at, line)| Row::new(l.pick(TIME_ZONES[at].name)).subtitle(line).trail(Trail::Check(kept == Some(at)))).collect();
    let list = widgets::list(&mut c, t, f, top, &rows);
    let picks: Vec<Action> = zones.iter().map(|&at| Action::TimeZone(at)).collect();
    Frame::new(t, fit(c, t, list.bottom), hits(&list.rows, &picks), l.pick(region.name()), top)
}

/// Saving the logs, as a bug report asks for them.
pub fn logs(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::logs::CONTENTS));
    let offered = s.logs_offered();
    let mut rows = Vec::new();
    let mut ticks = Vec::new();
    for (k, log) in LOGS.iter().enumerate().filter(|(_, log)| offered.contains(log)) {
        use texts::logs as said;
        let (name, note) = match log {
            Log::Recovery => (said::RECOVERY_LOG, said::RECOVERY_LOG_NOTE),
            Log::Kernel => (said::KERNEL_LOG, said::KERNEL_LOG_NOTE),
            Log::System => (said::SYSTEM_LOG, said::SYSTEM_LOG_NOTE),
            Log::LastStart => (said::LAST_START_LOG, said::LAST_START_LOG_NOTE),
        };
        rows.push(Row::new(l.pick(name)).subtitle(l.pick(note)).trail(Trail::Check(s.logs[k])));
        ticks.push(Action::LogPart(k));
    }
    let parts = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&parts.rows, &ticks));
    let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::logs::SAVE_TO));
    let storage = l.pick(match cx.state.data.storage_open() {
        true => texts::logs::FOLDER,
        false => texts::decrypt::NEEDED,
    });
    let places = widgets::list(&mut c, t, f, y, &[
        Row::new(l.pick(texts::logs::TEMPORARY)).subtitle(l.pick(texts::logs::TEMPORARY_NOTE)).trail(Trail::Check(s.logs_to == 0)),
        Row::new(place_name(l, Place::Storage)).subtitle(storage).trail(Trail::Check(s.logs_to == 1)),
    ]);
    out.extend(hits(&places.rows, &[Action::LogsTo(0), Action::LogsTo(1)]));
    let y = widgets::footnote(&mut c, t, f, places.bottom, l.pick(texts::logs::NOTE));
    let export = widgets::button(&mut c, t, f, y + t.m.dp(24.0), l.pick(texts::logs::EXPORT));
    out.push(Hit { rect: export, action: Action::ExportLogs });
    Frame::new(t, fit(c, t, export.y + export.h), out, l.pick(texts::page::LOGS), top)
}

/// The words the licence gives for a program's notice, which every
/// language but English reads its own rendering ahead of.
const LICENSE_ORIGINAL: &str = "Skyward\nCopyright (C) 2026 Kirk Lin\n\n\
This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.\n\n\
This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.\n\n\
You should have received a copy of the GNU Affero General Public License along with this program. If not, see <https://www.gnu.org/licenses/>.";

/// Skyward's own licence.
pub fn license(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let y = widgets::info_card(&mut c, t, f, top, &[(l.pick(texts::license::TERMS_TITLE), l.pick(texts::license::TERMS).to_string())]);
    let bottom = match l.pick(texts::license::ORIGINAL_ALONE) {
        true => widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), LICENSE_ORIGINAL),
        false => {
            let y = widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), l.pick(texts::license::NOTICE));
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::license::ORIGINAL));
            widgets::paragraph(&mut c, t, f, y - t.m.dp(16.0), LICENSE_ORIGINAL)
        }
    };
    Frame::new(t, fit(c, t, bottom), Vec::new(), l.pick(texts::page::LICENSE), top)
}

/// The monospaced typeface's licence, which names the copyright holders on
/// its first lines; the image carries the same file beside the font.
const MONO_LICENSE: &str = include_str!("../../../resources/fonts/KirkMono-OFL.txt");

/// The typefaces, as they name themselves, and the terms each is used under.
pub fn font_license(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let (typeface, version, copyright) = (l.pick(texts::fonts::TYPEFACE), l.pick(texts::fonts::VERSION), l.pick(texts::fonts::COPYRIGHT));
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::fonts::INTERFACE_TEXT));
    let y = widgets::info_card(&mut c, t, f, y, &[
        (typeface, f.info.family.clone()),
        (version, f.info.version.clone()),
        (copyright, f.info.copyright.clone().expect("MiSans names its copyright holder")),
    ]);
    let y = widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), l.pick(texts::fonts::MISANS));
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::fonts::TERMINAL_TEXT));
    let holders: Vec<&str> = MONO_LICENSE.lines().take_while(|l| l.starts_with("Copyright")).collect();
    let y = widgets::info_card(&mut c, t, f, y, &[
        (typeface, f.mono_info.family.clone()),
        (version, f.mono_info.version.clone()),
        (copyright, holders.join("\n")),
        (l.pick(texts::license::TERMS_TITLE), l.pick(texts::fonts::OFL).to_string()),
    ]);
    let bottom = widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), l.pick(texts::fonts::MONO));
    Frame::new(t, fit(c, t, bottom), Vec::new(), l.pick(texts::page::FONTS), top)
}

/// Which slot the phone starts from next, as the boot control holds it,
/// and what it holds of each; picking the other and swiping switches.
/// While an update is in flight the slot stays as the update set it.
pub fn slot(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let title = l.pick(texts::slot::BOOT_SLOT);
    let Some(current) = i.slot else {
        widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::slot::NO_SLOTS)).trail(Trail::None)]);
        return Frame::new(t, c, out, title, top);
    };
    let slots = match &s.boot_slots {
        Some(Ok(slots)) => *slots,
        Some(Err(why)) => {
            let list = widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::slot::UNREADABLE)).trail(Trail::None)]);
            widgets::footnote(&mut c, t, f, list.bottom, why);
            return Frame::new(t, c, out, title, top);
        }
        None => return Frame::new(t, c, out, title, top),
    };
    let chosen = s.next_slot.unwrap_or(slots.active);
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::reboot::NEXT_BOOT));
    let titles = [Slot::A, Slot::B].map(|slot| texts::slot::named(l, slot.letter()));
    let subs = [Slot::A, Slot::B].map(|slot| {
        let k = slot.number() as usize;
        l.pick(match (slot == current, slots.bootable[k], slots.successful[k]) {
            (true, false, _) => texts::slot::RUNNING_UNBOOTABLE,
            (true, true, false) => texts::slot::RUNNING_UNSTARTED,
            (true, true, true) => texts::slot::RUNNING,
            (false, false, _) => texts::slot::OTHER_UNBOOTABLE,
            (false, true, false) => texts::slot::OTHER_UNSTARTED,
            (false, true, true) => texts::slot::OTHER,
        })
    });
    let rows: Vec<Row> =
        [Slot::A, Slot::B].iter().enumerate().map(|(k, &slot)| Row::new(&titles[k]).subtitle(subs[k]).trail(Trail::Check(slot == chosen))).collect();
    let list = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&list.rows, &[Slot::A, Slot::B].map(Action::PickSlot)));
    if let Some(note) = fmt::snapshot_slot_note(l, &i.snapshot) {
        widgets::footnote(&mut c, t, f, list.bottom, note);
        return Frame::new(t, c, out, title, top);
    }
    let y = widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::slot::SWITCH_NOTE));
    let (label, danger) = confirm_label(Confirm::Slot, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Slot) });
    Frame::new(t, c, out, title, top)
}

/// The two systems as big cards one over the other, laid out as the boot
/// slot page lays out its slots: the main system, in the phone's own
/// partitions, and the second, whose files lie in the data partition, or
/// the place to install one, the one that starts next checked. Picking the
/// other and swiping writes its boot images into the slot that starts
/// next, and restarts into it. Under them, the second system, and removing
/// it.
pub fn systems(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let title = l.pick(texts::page::DUAL_BOOT);
    // While the boot partitions are written, or the second system removed,
    // the page only says so: of a switch the system asked for, perhaps
    // before the systems are read.
    if let Some(work) = s.systems_work {
        let (heading, detail) = match work {
            SystemsWork::Switching(to) => {
                let name = match (&s.systems, to) {
                    (Some(Ok(systems)), Who::Installed) => Some(systems.installed.name.as_str()),
                    (Some(Ok(systems)), Who::Other) => systems.other.as_ref().map(|o| o.name.as_str()),
                    _ => None,
                };
                let heading = match name {
                    Some(name) => texts::systems::switching_to(l, name),
                    None => l.pick(texts::systems::SWITCHING).to_string(),
                };
                (heading, l.pick(texts::systems::WRITING_BOOT_IMAGES))
            }
            SystemsWork::Removing => (l.pick(texts::systems::REMOVING).to_string(), l.pick(texts::systems::GIVING_ROOM_BACK)),
        };
        let y = widgets::progress_card(&mut c, t, f, top, &heading, detail, None);
        let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::KEEP_POWER));
        return Frame::new(t, fit(c, t, y), out, title, top);
    }
    let systems = match &s.systems {
        Some(Ok(systems)) => systems,
        Some(Err(why)) => {
            let list = widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::systems::UNREADABLE)).trail(Trail::None)]);
            let y = widgets::footnote(&mut c, t, f, list.bottom, why);
            return Frame::new(t, fit(c, t, y), out, title, top);
        }
        None => return Frame::new(t, fit(c, t, top), out, title, top),
    };
    let starts = starting(systems);
    let chosen = s.system_pick.unwrap_or(starts);
    let second_role = l.pick(texts::systems::SECOND);
    // Boot partitions that hold a second system's image nothing is kept of
    // start neither system the page knows.
    let main = SystemCard {
        role: l.pick(texts::systems::MAIN),
        name: &systems.installed.name,
        detail: systems.installed.version.as_deref().unwrap_or_default(),
        mark: SystemMark::Check(chosen == Who::Installed && systems.held != Held::Unrecorded),
    };
    let second = match &systems.other {
        Some(other) => SystemCard { role: second_role, name: &other.name, detail: &other.version, mark: SystemMark::Check(chosen == Who::Other) },
        None => SystemCard {
            role: second_role,
            name: l.pick(texts::systems::INSTALL),
            detail: l.pick(texts::systems::CHOOSE_PACKAGE),
            mark: SystemMark::Opens,
        },
    };
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::reboot::NEXT_BOOT));
    let shown = widgets::system_cards(&mut c, t, f, y, &[main, second]);
    let second_opens = match systems.other {
        Some(_) => Action::PickSystem(Who::Other),
        None => Action::Open(Screen::Install),
    };
    out.extend(hits(&shown.rows, &[Action::PickSystem(Who::Installed), second_opens]));
    let mut y = shown.bottom + t.m.dp(12.0);
    if let Some(why) = &s.system_notice {
        y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::systems::SECOND_FAILED), why.clone())]);
    }
    if chosen != starts {
        match (chosen, fmt::snapshot_system_note(l, &i.snapshot)) {
            (Who::Other, Some(note)) => y = widgets::footnote(&mut c, t, f, y, note),
            _ => {
                let (label, danger) = confirm_label(Confirm::SwitchSystem, s);
                let track = widgets::confirm(&mut c, t, f, y + t.m.dp(12.0), label, danger, s.confirm);
                out.push(Hit { rect: track, action: Action::Confirm(Confirm::SwitchSystem) });
                y = track.y + track.h;
            }
        }
    }
    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::WHAT));
    match systems.held {
        Held::Recorded => {}
        Held::Rewritten => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::REWRITTEN)),
        Held::Unrecorded => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::UNRECORDED)),
    }
    if systems.other.is_some() && systems.changed {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::CHANGED));
    }
    if let Some(other) = &systems.other {
        y = widgets::section(&mut c, t, f, y, second_role);
        let size = fmt::bytes(other.size);
        let facts = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::systems::SPACE_USED)).trail(Trail::Text(&size))]);
        let mounted = matches!(s.data, Data::Open | Data::Locked { .. });
        let remove = Row::new(l.pick(texts::systems::REMOVE)).tint(t.pal.danger);
        let (remove, act) = match mounted {
            true => (remove.trail(Trail::None), Action::AskDelete),
            false => (remove.subtitle(l.pick(texts::decrypt::NEEDED)), Action::Open(Screen::Decrypt)),
        };
        let removing = widgets::list(&mut c, t, f, facts.bottom + t.m.card_gap, &[remove]);
        out.extend(hits(&removing.rows, &[act]));
        y = removing.bottom;
        if s.asking_delete && mounted {
            let ask = l.pick(match starts {
                Who::Other => texts::systems::ASK_REMOVE_RUNNING,
                Who::Installed => texts::systems::ASK_REMOVE,
            });
            let y2 = widgets::footnote(&mut c, t, f, y, ask);
            let (label, danger) = confirm_label(Confirm::RemoveSystem, s);
            let track = widgets::confirm(&mut c, t, f, y2 + t.m.dp(24.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::RemoveSystem) });
            y = track.y + track.h;
        }
    }
    Frame::new(t, fit(c, t, y), out, title, top)
}

/// The phone's own fastbootd serving the computer: whether it runs, how far
/// the computer has the port, and where to go from here, chosen with the
/// keys and lit where they are.
pub fn fastboot(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let running = l.pick(if s.fastboot.running { texts::fastboot::RUNNING } else { texts::fastboot::NOT_RUNNING });
    let link = l.pick(match s.fastboot.link {
        UsbLink::Connected => texts::fastboot::CONNECTED,
        UsbLink::Connecting => texts::fastboot::CONNECTING,
        UsbLink::Unplugged => texts::fastboot::NO_COMPUTER,
    });
    let slot = i.slot.map(|s| s.letter());
    let mut facts = vec![
        Row::new("fastbootd").trail(Trail::Text(running)),
        Row::new("USB").trail(Trail::Text(link)),
        Row::new(l.pick(texts::specs::CODENAME)).trail(Trail::Text(&i.codename)),
    ];
    if let Some(letter) = slot {
        facts.push(Row::new(l.pick(texts::slot::CURRENT)).trail(Trail::Text(letter)));
    }
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::fastboot::STATUS));
    let state = widgets::list(&mut c, t, f, y, &facts);
    let y = widgets::footnote(&mut c, t, f, state.bottom, l.pick(texts::fastboot::NOTE));
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::fastboot::LEAVE));
    let rows: Vec<Row> = FASTBOOT_CHOICES.iter().map(|&(title, _)| Row::new(l.pick(title)).trail(Trail::None)).collect();
    let choices = widgets::list(&mut c, t, f, y, &rows);
    let actions: Vec<Action> = FASTBOOT_CHOICES.iter().map(|&(_, action)| action).collect();
    let out = hits(&choices.rows, &actions);
    widgets::footnote(&mut c, t, f, choices.bottom, l.pick(texts::fastboot::KEYS));
    Frame { back: false, ..Frame::new(t, c, out, "Fastboot", top) }
}

/// Where to go once what the system asked for has stopped or cannot be
/// done, in the order the pages list them.
const AFTERWARDS: [(Text, Action); 3] = [
    (texts::installed::REBOOT_TO_SYSTEM, Action::RebootTo(Target::System)),
    (texts::afterwards::ENTER_RECOVERY, Action::Dismiss),
    (texts::reboot::target::POWER_OFF, Action::RebootTo(Target::PowerOff)),
];

/// The list of [`AFTERWARDS`] at `y`, and where it ends. Work the user
/// chose in the recovery goes back to its home page, rather than into it.
fn afterwards(c: &mut Canvas, t: &Theme, f: &Fonts, l: Lang, y: f32, asked: bool, out: &mut Vec<Hit>) -> f32 {
    let rows: Vec<Row> = AFTERWARDS
        .iter()
        .map(|&(title, action)| Row::new(l.pick(if action == Action::Dismiss && !asked { texts::afterwards::BACK_HOME } else { title })).trail(Trail::None))
        .collect();
    let choices = widgets::list(c, t, f, y, &rows);
    out.extend(hits(&choices.rows, &AFTERWARDS.map(|(_, action)| action)));
    choices.bottom
}

/// Erasing: each part and how far it has come, and once erasing has
/// stopped, why. What the system asked for leaves on its own once it is
/// done, and offers where to go only if it stops; what the user chose
/// offers where to go once it ends either way.
pub fn erase(cx: &Ctx) -> Frame {
    use std::cmp::Ordering;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let e = &s.erase;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let failed = matches!(e.outcome, Some(Err(_)));
    // Only a part that went wrong was under way; whatever else stopped
    // erasing stopped it before any part began.
    let begun = !failed || matches!(e.outcome, Some(Err(EraseStop::Failed(..))));
    let heading = l.pick(match &e.outcome {
        None => texts::wipe::WIPING,
        Some(Ok(())) => texts::wipe::WIPED,
        Some(Err(_)) => texts::wipe::INCOMPLETE,
    });
    let mut y = widgets::section_first(&mut c, t, f, top, heading);
    if !e.parts.is_empty() {
        let states: Vec<String> = (0..e.parts.len())
            .map(|k| match (k.cmp(&e.done), failed) {
                (Ordering::Less, _) => match e.sizes[k] {
                    Some(bytes @ 1..) => texts::wipe::wiped_size(l, fmt::bytes(bytes)),
                    _ => l.pick(texts::wipe::WIPED).into(),
                },
                (Ordering::Equal, false) => match e.progress {
                    Some((done, total)) if total > 0 => texts::wipe::wiping_share(l, percent(share(done, total))),
                    _ => l.pick(texts::wipe::WIPING).into(),
                },
                (Ordering::Equal, true) if begun => l.pick(texts::common::UNFINISHED).into(),
                (Ordering::Greater, false) => l.pick(texts::common::WAITING).into(),
                (Ordering::Equal | Ordering::Greater, true) => l.pick(texts::wipe::NOT_WIPED).into(),
            })
            .collect();
        // With only the backups kept, what goes of internal storage is the
        // rest of it.
        let name = |part: Part| match (part, e.keep) {
            (Part::Storage, Keep::Backups) => l.pick(texts::wipe::part::STORAGE_REST),
            _ => fmt::part(l, part),
        };
        let rows: Vec<Row> = e.parts.iter().zip(&states).map(|(&part, state)| Row::new(name(part)).trail(Trail::Text(state))).collect();
        y = widgets::list(&mut c, t, f, y, &rows).bottom;
    }
    let keeping = e.reset && e.keep != Keep::Nothing;
    let leaving = l.pick(if s.asked.shutdown_after { texts::parts::leaving::POWER_OFF } else { texts::parts::leaving::REBOOT });
    let notes: Vec<String> = match (&e.outcome, e.asked, e.reset) {
        (Some(Err(stop)), _, _) => {
            let (what, detail) = fmt::erase_stop(l, stop);
            std::iter::once(what).chain(detail).collect()
        }
        (_, true, true) if keeping => vec![l.pick(texts::reset::AFTER_KEEPING).into(), leaving.into()],
        (_, true, true) => {
            let leaving = match s.asked.shutdown_after {
                true => texts::erase::ALL_THEN_POWER_OFF,
                false => texts::erase::ALL_THEN_REBOOT,
            };
            vec![l.pick(leaving).into()]
        }
        (_, true, false) => vec![leaving.into()],
        (None, false, _) => vec![l.pick(texts::wipe::KEEP_POWER).into()],
        (Some(Ok(())), false, true) if keeping => vec![l.pick(texts::reset::AFTER_KEEPING).into()],
        (Some(Ok(())), false, true) => vec![l.pick(texts::erase::MADE_ANEW).into()],
        (Some(Ok(())), false, false) => Vec::new(),
    };
    // A reset that kept files tells what it left, once it is through.
    if let (true, Some(Ok(()))) = (keeping, &e.outcome) {
        let below = widgets::section(&mut c, t, f, y, l.pick(texts::reset::KEPT));
        y = reset_rows(&mut c, t, f, below, &reset_keeps(s, e.keep, e.keep_systems));
    }
    for note in &notes {
        y = widgets::footnote(&mut c, t, f, y, note);
    }
    if let (true, Some(reason)) = (e.asked, &s.asked.reason) {
        y = widgets::info_card(&mut c, t, f, y + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]);
    }
    if failed || (!e.asked && e.outcome.is_some()) {
        let below = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
        y = afterwards(&mut c, t, f, l, below, e.asked, &mut out);
    }
    let title = l.pick(match (e.reset, e.asked) {
        (true, _) => texts::wipe::RESET,
        (false, true) => texts::erase::WIPE_CACHE,
        (false, false) => texts::page::WIPE,
    });
    Frame { back: false, ..Frame::new(t, fit(c, t, y), out, title, top) }
}

/// The system could not start Android and asks whether to erase all user
/// data: start it again, look around the recovery first, or go on to the
/// factory reset page.
pub fn cant_start(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut y = widgets::paragraph(&mut c, t, f, top, l.pick(texts::cant_start::WHAT));
    if let Some(reason) = &s.asked.reason {
        y = widgets::info_card(&mut c, t, f, y + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]);
    }
    y = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
    let rows = [
        Row::new(l.pick(texts::common::TRY_AGAIN)).subtitle(l.pick(texts::cant_start::STARTS_AGAIN)).trail(Trail::None),
        Row::new(l.pick(texts::afterwards::ENTER_RECOVERY)).subtitle(l.pick(texts::cant_start::WIPES_NOTHING)).trail(Trail::None),
        Row::new(l.pick(texts::wipe::RESET)).subtitle(l.pick(texts::wipe::RESET_SUB)),
    ];
    let choices = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&choices.rows, &[Action::RebootTo(Target::System), Action::Dismiss, Action::Open(Screen::FactoryReset)]));
    Frame { back: false, ..Frame::new(t, c, out, l.pick(texts::cant_start::TITLE), top) }
}

/// Something the system asked of the recovery that it does not do: what
/// was asked, and where to go instead.
pub fn unhandled(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut items = vec![(l.pick(texts::unhandled::REQUEST), s.asked.unhandled.clone().unwrap_or_default())];
    if let Some(reason) = &s.asked.reason {
        items.push((l.pick(texts::installing::REASON), reason.clone()));
    }
    let y = widgets::info_card(&mut c, t, f, top, &items);
    let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::unhandled::NOTE));
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
    afterwards(&mut c, t, f, l, y, true, &mut out);
    Frame { back: false, ..Frame::new(t, c, out, l.pick(texts::unhandled::TITLE), top) }
}

const AVB: [&str; 3] = ["AVB 校验", "AVB 驗證", "AVB verification"];


const CHARGE: [&str; 3] = ["充电", "充電", "Charging"];


const FETCH: [&str; 3] = ["网络下载", "網路下載", "Download"];


const CANCEL: [&str; 3] = ["取消", "取消", "Cancel"];


const SYSTEM_APPS: [&str; 3] = ["系统应用", "系統應用程式", "System apps"];


const DATA_APPS: [&str; 3] = ["应用管理", "應用程式管理", "Apps"];


const IMAGE_BACKUP: [&str; 3] = ["分区镜像", "分割區映像檔", "Partition images"];


const MODULES: [&str; 3] = ["模块管理", "模組管理", "Modules"];


const FILESYSTEMS: [&str; 3] = ["文件系统", "檔案系統", "Filesystems"];


const SERVE: [&str; 3] = ["无线传输", "無線傳輸", "Wireless transfer"];


const STOPPED_APPS: [&str; 3] = ["已停用的应用", "已停用的應用程式", "Disabled apps"];

/// 文件传输：内部存储交给电脑的那一个开关，以及它现在到底是不是在跑。
pub fn file_transfer(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let on = s.file_transfer;
    let open = s.data.storage_open();

    let y = widgets::section_first(&mut c, t, f, top, l.pick3(["开关", "開關", "Switch"]));
    let rows = [Row::new(l.pick3(["文件传输", "檔案傳輸", "File transfer"])).icon(BLUE, Icon::Usb).subtitle(l.pick3([
        "打开后内部存储交给电脑；数据线插上，电脑上就能看到手机。",
        "開啟後內部儲存交給電腦；資料線插上，電腦上就能看到手機。",
        "Turn it on and internal storage goes to the computer: plug the cable in and the phone shows up there.",
    ])).trail(Trail::Switch(on))];
    let list = widgets::list(&mut c, t, f, y, &rows);
    out.push(Hit { rect: list.rows[0], action: Action::Toggle(Switch::FileTransfer) });
    let mut y = list.bottom;

    // 「现在」这一格说实话：开关开着，服务没跑起来也照说。
    y = widgets::section(&mut c, t, f, y + t.m.card_gap, l.pick3(["现在", "現在", "Now"]));
    let now = match (s.transfer_running, open) {
        (false, _) => l.pick3(["关着，电脑上看不到手机", "關著，電腦上看不到手機", "Off: the computer finds no phone"]),
        (true, true) => l.pick3(["开着，内部存储已经交给电脑", "開著，內部儲存已經交給電腦", "On: internal storage is offered"]),
        (true, false) => l.pick3([
            "开着，但内部存储还没解锁，暂时不交给电脑",
            "開著，但內部儲存還沒解鎖，暫時不交給電腦",
            "On, but internal storage is not unlocked yet, so nothing is offered",
        ]),
    };
    let rows = [Row::new(now).icon(if s.transfer_running { BLUE } else { SLATE }, Icon::Layers)];
    let list = widgets::list(&mut c, t, f, y, &rows);
    y = list.bottom;

    let note = l.pick3([
        "开关只决定 recovery 里那套 MTP 服务跑不跑；电脑上看不看得见，还要数据线插在电脑上、电脑认这个设备。数据分区没解锁时不会把盘交出去，先解密再来。",
        "開關只決定 recovery 裡那套 MTP 服務跑不跑；電腦上看不看得見，還要資料線插在電腦上、電腦認這個裝置。資料分區沒解鎖時不會把盤交出去，先解密再來。",
        "The switch settles whether the recovery's own MTP service runs: whether the computer sees the phone still needs the cable in it and the device recognised there. Nothing is offered while the data partition is locked, so unlock it first.",
    ]);
    let y = widgets::footnote(&mut c, t, f, y + t.m.dp(10.0), note);

    Frame::new(t, fit(c, t, y), out, l.pick3(["文件传输", "檔案傳輸", "File transfer"]), top)
}

/// 首页每一条的图标颜色。
pub(crate) fn home_color(entry: Entry) -> Rgba {
    match entry {
        Entry::Wlan | Entry::Files | Entry::Backup | Entry::SkywardUpdate | Entry::Decrypt | Entry::Serve | Entry::FileTransfer => BLUE,
        Entry::Modules | Entry::DataApps | Entry::Restore | Entry::Systems | Entry::Root | Entry::Usb | Entry::Relabel => PURPLE,
        Entry::Install | Entry::Charge | Entry::Fetch | Entry::Update => GREEN,
        Entry::Settings | Entry::HomeOrder | Entry::Terminal | Entry::Partitions | Entry::Mount => SLATE,
        Entry::Reboot | Entry::Logs => ORANGE,
        Entry::Wipe | Entry::Avb | Entry::Filesystems | Entry::Record | Entry::Shutdown => RED,
        Entry::Tasks => BLUE,
    }
}

/// 一份镜像下面的一句：多大、什么时候写的、有没有校验。
fn image_copy_note(l: Lang, s: &State, copy: &ImageCopy) -> String {
    let checked = match copy.sha256 {
        Some(_) => l.pick3(["有校验", "有核對", "checked"]),
        None => l.pick3(["无校验", "無核對", "no checksum"]),
    };
    let when = match copy.made {
        0 => "—".to_string(),
        seconds => fmt::datetime(l, seconds, s.zone()),
    };
    format!("{} · {when} · {checked}", fmt::bytes(copy.size))
}

/// 分区在导出那一行下面的一句：多重，super 另外说明。
fn image_size_note(l: Lang, name: &str, size: u64) -> String {
    if name == "super" {
        format!(
            "{} · {}",
            fmt::bytes(size),
            l.pick3(["共享分区，包含双槽逻辑分区", "共用分割區，包含雙槽邏輯分割區", "Shared, holds both slots' logical partitions"])
        )
    } else {
        fmt::bytes(size)
    }
}

/// What the KernelSU row of the root page says beside its name.
fn kernel_su_saying(s: &State) -> String {
    match s.kernel_su.as_ref() {
        Some(Ok(st)) => st.version.as_deref().map(short_version).unwrap_or_else(|| s.lang.pick3(["未安装", "未安裝", "Not installed"]).to_owned()),
        Some(Err(why)) => clip_saying(why),
        None => s.lang.pick3(["读取失败", "讀取失敗", "Couldn't read"]).to_owned(),
    }
}

/// 一页画布，高到装得下 `rows` 行内容：默认三屏，行多了按行高估一个上界（标题、
/// 节标题、脚注与卡片间隔算作六行）。上限六屏 —— 画布是整屏的像素，再长就不值
/// 得了。`fit` 之后仍按真画到的位置裁短，所以估多了并不浪费。
///
/// 2026-11-25 用户报的「下拉到最后」：无线网络页把整个扫描结果一次画进画布，
/// 三屏装不下时列表尾、卡片底圆角与「添加网络」就永远滚不到。
fn long_page_rows(cx: &Ctx, rows: usize) -> Canvas {
    let m = &cx.t.m;
    let wanted = m.content_top + (rows as f32 + 6.0) * m.row_h + m.margin * 2.0;
    let (least, most) = ((m.h * 3) as f32, (m.h * 6) as f32);
    sheet(cx, wanted.max(least).min(most) as u32, cx.t.pal.bg)
}

/// What the Magisk row of the root page says beside its name.
fn magisk_saying(s: &State) -> String {
    match s.magisk.as_ref() {
        Some(Ok(st)) => st.version.as_deref().map(short_version).unwrap_or_else(|| s.lang.pick3(["未安装", "未安裝", "Not installed"]).to_owned()),
        Some(Err(why)) => clip_saying(why),
        None => s.lang.pick3(["读取失败", "讀取失敗", "Couldn't read"]).to_owned(),
    }
}

/// A length of bytes in the units the pages speak.
fn mb(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / (1u64 << 10) as f64),
        b => format!("{b} B"),
    }
}

/// 在线那一版怎么写在页面上：比装着的这一版新就写「可升级」，一样或旧写
/// 「已是最新」，装都没装就只写版本号（2026-11-26）。
fn online_saying(l: Lang, online: Option<&str>, installed: Option<&str>, not_installed: bool) -> String {
    let Some(online) = online else {
        return tr!(l, "读取中…", "讀取中…", "Reading…");
    };
    if not_installed {
        return online.to_string();
    }
    match is_newer(installed, Some(online)) {
        Some(true) => format!("{online} · {}", tr!(l, "可升级", "可升級", "Update available")),
        Some(false) => format!("{online} · {}", tr!(l, "已是最新", "已是最新", "Up to date")),
        None => online.to_string(),
    }
}

/// 排序页上的「其他」：标题（点它把拎着的条目放进来）、改名与上下挪，以及
/// 它里面的条目。它不能删——删掉的分组的条目都落到这里。
#[allow(clippy::too_many_arguments)]
fn order_rest_block(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    l: Lang,
    mut y: f32,
    out: &mut Vec<Hit>,
    s: &State,
    rest: &[Entry],
    pick: Option<Entry>,
    hint: &str,
) -> f32 {
    let m = &t.m;
    let before = y;
    let rest_name = if s.home_rest_name.is_empty() {
        l.pick3(["其他", "其他", "Others"]).to_string()
    } else {
        s.home_rest_name.clone()
    };
    y = widgets::section_bar(c, t, f, y, &format!("{rest_name} · {}", rest.len()));
    let d = m.dp(30.0);
    let step = m.dp(38.0);
    out.push(Hit {
        rect: Rect::new(m.margin, before, m.w as f32 - m.margin * 2.0 - step * 3.0, m.section_block),
        action: Action::HomeToSection(None),
    });
    let cy = before + m.section_block / 2.0;
    let right = m.w as f32 - m.margin - d / 2.0;
    // 三个钮：改名、上移、下移。没有删除——它是兜底的那一栏。
    let acts = [
        (Action::HomeRenameRest, Icon::Pencil),
        (Action::HomeShiftRest { up: true }, Icon::SortUp),
        (Action::HomeShiftRest { up: false }, Icon::SortDown),
    ];
    for (k, (action, icon)) in acts.into_iter().enumerate() {
        let bx = right - (2 - k) as f32 * step;
        widgets::icon_button(c, t, bx, cy, d, t.pal.subtitle, icon);
        out.push(Hit {
            rect: Rect::new(bx - d / 2.0 - m.dp(6.0), cy - d / 2.0 - m.dp(6.0), d + m.dp(12.0), d + m.dp(12.0)),
            action,
        });
    }
    if rest.is_empty() {
        return widgets::footnote(c, t, f, y, l.pick3(["没有剩下的条目", "沒有剩下的條目", "Nothing left over"]));
    }
    let dragged = s.home_drag.map(|(entry, _)| entry);
    let shown: Vec<Entry> = rest.to_vec();
    let rows: Vec<Row> = shown
        .iter()
        .map(|entry| {
            let mut row = Row::new(entry.shown(l, &s.entry_names)).icon(home_color(*entry), entry.icon()).trail(Trail::Button);
            if pick == Some(*entry) {
                row = row.subtitle(hint);
            }
            row
        })
        .collect();
    let list = widgets::list(c, t, f, y, &rows);
    let actions: Vec<Action> = shown
        .iter()
        .map(|entry| match pick {
            Some(picked) if picked == *entry => Action::HomePick(*entry),
            Some(_) => Action::HomePlace(*entry),
            None => Action::HomePick(*entry),
        })
        .collect();
    out.extend(hits(&list.rows, &actions));
    pencil_buttons(c, t, out, &list.rows, &shown);
    list.bottom
}

/// 排序页每一条右边一枚铅笔：点它进改名页；整行仍然是拎起来 / 放下。
fn pencil_buttons(c: &mut Canvas, t: &Theme, out: &mut Vec<Hit>, rows: &[Rect], entries: &[Entry]) {
    let m = &t.m;
    let d = m.dp(30.0);
    for (k, row) in rows.iter().enumerate() {
        let cx = row.x + row.w - m.inner - d / 2.0;
        let cy = row.y + row.h / 2.0;
        widgets::icon_button(c, t, cx, cy, d, t.pal.subtitle, Icon::Pencil);
        out.push(Hit {
            rect: Rect::new(cx - d / 2.0 - m.dp(6.0), cy - d / 2.0 - m.dp(6.0), d + m.dp(12.0), d + m.dp(12.0)),
            action: Action::EntryRename(entries[k]),
        });
    }
}

/// 小药丸的点击区：竖直放宽到 44dp，手指略有抖动也算点在它上面。
fn pill_hit(t: &Theme, x: f32, y: f32, w: f32, h: f32, action: Action) -> Hit {
    let pad = (t.m.dp(44.0) - h).max(0.0) / 2.0;
    Hit { rect: Rect::new(x - t.m.dp(4.0), y - pad, w + t.m.dp(8.0), h + pad * 2.0), action }
}

/// The partition a backup belongs to, as the restore row's title names it.
fn st_target(target: Option<String>) -> String {
    match target {
        Some(t) => t,
        None => "\u{2014}".to_owned(),
    }
}

/// 写入卡该停在哪、写什么：滑到底开始后停在底并说「正在写入」；写完停在底说
/// 「已写入」；失败回到原位，让手指知道可以再滑一次（2026-11-26）。
fn write_state(job: Option<&KernelSuJob>, bytes: Option<(u64, Option<u64>, u64)>, l: Lang, idle: &str) -> (f32, String) {
    match job {
        Some(job) if job.outcome.is_none() => {
            let worked = match bytes {
                Some((done, Some(total), rate)) if total > 0 => format!("{}% · {}", done.saturating_mul(100) / total, per_second(rate)),
                Some((done, None, rate)) => format!("{} · {}", size_text(done), per_second(rate)),
                _ => tr!(l, "准备中…", "準備中…", "Preparing…"),
            };
            (1.0, format!("{} {}", tr!(l, "正在在线写入", "正在線上寫入", "Writing online"), worked))
        }
        Some(job) if let Some(KernelSuEnd::Failed(why)) = &job.outcome => {
            (0.0, format!("{} · {}", tr!(l, "未写入", "未寫入", "Not written"), clip_saying(why)))
        }
        Some(_) => (1.0, tr!(l, "已写入", "已寫入", "Written")),
        None => (0.0, idle.to_string()),
    }
}

/// 版本串只留第一段：`3.3.1-56-gcfc60f8d (uapi: 6) (32736)` 后面那截是
/// 内核接口与编号，右栏放不下，会把左边的名字挤成「K...」。
fn short_version(text: &str) -> String {
    clip_saying(text.split_whitespace().next().unwrap_or(text))
}

/// 一行说法最多这么长，理由太长就截断，别把右侧那一栏撑满。
fn clip_saying(why: &str) -> String {
    let line = why.lines().next().unwrap_or(why).trim();
    let mut out: String = line.chars().take(28).collect();
    if out.chars().count() < line.chars().count() {
        out.push('…');
    }
    out
}

fn per_second(rate: u64) -> String {
    if rate == 0 {
        "…".to_string()
    } else if rate >= 1 << 20 {
        format!("{:.1} MiB/s", rate as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KiB/s", rate / 1024)
    }
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KiB", bytes / 1024)
    }
}

/// 挑栏目图标：全部图标排成格子，点一个就用它。
pub fn home_icon(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let columns = 5usize;
    let gap = m.dp(10.0);
    let size = (m.w as f32 - m.margin * 2.0 - gap * (columns as f32 - 1.0)) / columns as f32;
    let y = top;
    for (at, icon) in crate::icons::ALL.iter().enumerate() {
        let column = at % columns;
        let row = at / columns;
        let x = m.margin + column as f32 * (size + gap);
        let at_y = y + row as f32 * (size + gap);
        if *icon == s.section_icon {
            // 选中的那枚加一圈浅底，一眼看得出来。
            c.fill_round_rect(x - 4.0, at_y - 4.0, size + 8.0, size + 8.0, m.card_radius, t.pal.search);
        }
        icons::tile(&mut c, t, x + size / 2.0 - m.dp(24.0), at_y + size / 2.0 - m.dp(24.0), if *icon == s.section_icon { t.pal.accent } else { BLUE }, *icon);
        out.push(Hit { rect: Rect::new(x, at_y, size, size), action: Action::HomePickIcon(at) });
    }
    let rows = crate::icons::ALL.len().div_ceil(columns);
    let bottom = y + rows as f32 * (size + gap);
    let note = widgets::footnote(&mut c, t, f, bottom, l.pick3(["点一个图标就用它", "點一個圖示就用它", "Tap an icon to use it"]));
    Frame::new(t, fit(c, t, note), out, l.pick3(["选个图标", "選個圖示", "Pick an icon"]), top)
}

/// The KMI the KernelSU page writes: the list, each one checked or not.
pub fn kernel_su_kmi(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let y = t.m.content_top;
    let st = s.kernel_su.as_ref().and_then(|r| r.as_ref().ok());
    let rows: Vec<Row> = st
        .map(|st| {
            st.kmis
                .iter()
                .enumerate()
                .map(|(k, row)| Row::new(&row.id).subtitle(&row.target).trail(Trail::Check(s.kernel_su_kmi == Some(k) || st.default == Some(k))))
                .collect()
        })
        .unwrap_or_default();
    let picks: Vec<Action> = (0..rows.len()).map(Action::KernelSuKmi).collect();
    let list = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&list.rows, &picks));
    Frame::new(t, c.crop_height(fitted(t, list.bottom)), out, l.pick3(["KMI", "KMI", "KMI"]), t.m.content_top)
}

/// 布局备份：首页的分组、顺序、名字、标题，以及控制中心的磁贴，写成一个
/// 文件，也能从文件读回来。
pub fn layout(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = m.content_top;

    // 这一份现在是什么样：几栏、几条、几枚磁贴。
    let held: usize = s.home_top.len() + s.home_rest.len() + s.home_sections.iter().map(|section| section.entries.len()).sum::<usize>();
    let about = format!(
        "{} {} · {} {} · {} {}",
        l.pick3(["分组", "分組", "Groups"]),
        s.home_sections.len(),
        l.pick3(["条目", "條目", "Entries"]),
        held,
        l.pick3(["磁贴", "磁貼", "Tiles"]),
        s.tiles.len(),
    );
    y = widgets::section_first(&mut c, t, f, y, l.pick3(["这一份", "這一份", "This one"]));
    let card = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[
            Row::new(&about).icon(BLUE, Icon::Layers),
            Row::new(l.pick3(["导出到存储", "匯出到儲存", "Write it to storage"])).icon(GREEN, Icon::Backup).trail(Trail::Arrow),
            Row::new(l.pick3(["导出到别处…", "匯出到別處…", "Write it elsewhere…"])).icon(GREEN, Icon::Folder).trail(Trail::Arrow),
        ],
    );
    // 第一行只说这一份有多少，点了不动。
    out.extend(hits(&card.rows[1..], &[Action::ExportLayout, Action::LayoutBrowseExport]));
    y = card.bottom;

    // 存储里的那些：点一条就按它改。
    y = widgets::section(&mut c, t, f, y + m.card_gap, l.pick3(["存储里的布局", "儲存裡的佈局", "Layouts in storage"]));
    match &s.layouts {
        None => y = widgets::footnote(&mut c, t, f, y, l.pick3(["正在读……", "正在讀……", "Reading…"])),
        Some(Err(why)) => y = widgets::footnote(&mut c, t, f, y, why),
        Some(Ok(files)) if files.is_empty() => {
            y = widgets::footnote(
                &mut c,
                t,
                f,
                y,
                l.pick3([
                    "还没有导出过布局。导出一次，文件就落在存储的 Skyward 文件夹里。",
                    "還沒有匯出過佈局。匯出一次，檔案就落在儲存的 Skyward 資料夾裡。",
                    "Nothing written out yet: export once and the file lands in the Skyward folder in storage.",
                ]),
            )
        }
        Some(Ok(files)) => {
            // 一行两份含义：点名字按这一份改，右边那枚是删掉它。行尾不再画
            // 箭头，那枚圆钮就是它的去处（2026-11-28）。
            let rows: Vec<Row> = files.iter().map(|file| Row::new(&file.name).icon(BLUE, Icon::Backup)).collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            let d = m.dp(30.0);
            for (k, row) in list.rows.iter().enumerate() {
                let cut = m.inner + d + m.dp(8.0);
                out.push(Hit { rect: Rect { w: row.w - cut, ..*row }, action: Action::ImportLayout(k) });
                let cx = row.x + row.w - m.inner - d / 2.0;
                let cy = row.y + row.h / 2.0;
                widgets::icon_button(&mut c, t, cx, cy, d, t.pal.danger, Icon::Wipe);
                out.push(Hit {
                    rect: Rect::new(cx - d / 2.0 - m.dp(6.0), cy - d / 2.0 - m.dp(6.0), d + m.dp(12.0), d + m.dp(12.0)),
                    action: Action::DeleteLayout(k),
                });
            }
            y = list.bottom;
        }
    }
    // 不在默认位置的文件：自己挑。
    let elsewhere = widgets::list(
        &mut c,
        t,
        f,
        y + m.card_gap,
        &[Row::new(l.pick3(["从别处导入…", "從別處匯入…", "Take one from elsewhere…"])).icon(PURPLE, Icon::Folder).trail(Trail::Arrow)],
    );
    out.extend(hits(&elsewhere.rows, &[Action::LayoutBrowseImport]));
    y = elsewhere.bottom;

    let note = widgets::footnote(
        &mut c,
        t,
        f,
        y + m.dp(10.0),
        l.pick3([
            "导入会按文件里那一份改掉首页的分组、顺序、名字、标题，以及控制中心的磁贴；文件本身不动。文件名里的时间是导出它的那一刻。",
            "匯入會按檔案裡那一份改掉首頁的分組、順序、名字、標題，以及控制中心的磁貼；檔案本身不動。檔名裡的時間是匯出它的那一刻。",
            "Importing changes the home page's groups, order, names and title, and the control centre's tiles, to what the file holds; the file itself is left alone. The time in its name is when it was written out.",
        ]),
    );
    Frame::new(t, fit(c, t, note), out, l.pick3(["布局备份", "佈局備份", "Layout backup"]), m.content_top)
}

/// 认不出是什么的镜像（没有像样的文件名，头也不认识）：`by-name` 里挑一个
/// 分区，原样写进去。以前这种文件只有一个「不是本 recovery 认识的镜像」，
/// 而 logo、modem 之类正是这样写回手机里的（2026-12-12）。
pub fn pick_partition(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let name = s
        .raw_image
        .as_deref()
        .and_then(|p| Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let note = tr!(
        l,
        "「{name}」不是 recovery 认得的镜像格式，选一个分区原样写入。写错分区会让手机起不来，请核对文件名。",
        "「{name}」不是 recovery 認得的映像格式，選一個分割區原樣寫入。寫錯分割區會讓手機起不來，請核對檔案名稱。",
        "“{name}” isn't an image this recovery knows. Choose the partition to write it to as it is; the wrong one leaves the phone unable to start."
    );
    let y = widgets::footnote(&mut c, t, f, top, &note);
    let y = widgets::section(&mut c, t, f, y + t.m.dp(12.0), l.pick3(["分区", "分割區", "Partition"]));
    let bottom = match &s.partitions {
        Some(Ok(list)) => {
            let texts: Vec<(String, String)> = list.iter().map(|(name, size)| (name.clone(), fmt::bytes(*size))).collect();
            let rows: Vec<Row> = texts.iter().map(|(name, size)| Row::new(name).trail(Trail::Text(size))).collect();
            let block = widgets::list(&mut c, t, f, y, &rows);
            out.extend(block.rows.iter().enumerate().map(|(k, &rect)| Hit { rect, action: Action::PickRawPartition(k) }));
            block.bottom
        }
        Some(Err(why)) => widgets::list(&mut c, t, f, y, &[Row::new(l.pick3(["无法读取分区表", "無法讀取分割表", "The partition table can't be read"])).subtitle(why)]).bottom,
        None => widgets::list(&mut c, t, f, y, &[Row::new(l.pick3(["正在读取分区表", "正在讀取分割表", "Reading the partition table"])).trail(Trail::None)]).bottom,
    };
    let note = l.pick3([
        "写入前会整份核对，完成后请重启。",
        "寫入前會整份核對，完成後請重新啟動。",
        "It is checked whole before it is written. Restart when it is done.",
    ]);
    let bottom = widgets::footnote(&mut c, t, f, bottom, note);
    Frame::new(t, fit(c, t, bottom), out, l.pick3(["写入分区", "寫入分割區", "Write to a partition"]), top)
}

/// 某一栏自己的页面：这一栏的条目在这里排序；「其他」里的条目点一下收进来；
/// 最下面能改名、上下挪、删除（删了条目回「其他」）。
pub fn home_section_view(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = m.content_top;
    let title = l.pick3(["首页分组", "首頁分組", "Home groups"]);
    let Some(i) = s.section_view.filter(|i| *i < s.home_sections.len()) else {
        return Frame::new(t, fit(c, t, y), out, title, m.content_top);
    };
    let section = &s.home_sections[i];
    // 栏名画成页面里的小标题：`Frame` 的标题只收静态字。
    y = widgets::section_first(&mut c, t, f, y, &section.name);
    let hint = l.pick3([
        "点一条拎起来，再点一条放到它前面。",
        "點一條拎起來，再點一條放到它前面。",
        "Tap an entry to pick it up, then tap where it goes.",
    ]);
    let pick = s.home_pick;
    if section.entries.is_empty() {
        y = widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.pick3([
                "这一栏还是空的：下面「其他」里的条目点一下就进来。",
                "這一欄還是空的：下面「其他」裡的條目點一下就進來。",
                "This group is empty: tap entries under Others to bring them in.",
            ]),
        );
    } else {
        let rows: Vec<Row> = section
            .entries
            .iter()
            .map(|entry| {
                let mut row = Row::new(entry.shown(l, &s.entry_names)).icon(home_color(*entry), entry.icon());
                if pick == Some(*entry) {
                    row = row.subtitle(hint);
                }
                row
            })
            .collect();
        let list = widgets::list(&mut c, t, f, y, &rows);
        let actions: Vec<Action> = section
            .entries
            .iter()
            .map(|entry| match pick {
                Some(picked) if picked == *entry => Action::HomePick(*entry),
                Some(_) => Action::HomePlace(*entry),
                None => Action::HomePick(*entry),
            })
            .collect();
        out.extend(hits(&list.rows, &actions));
        y = list.bottom;
    }
    if !s.home_rest.is_empty() {
        y = widgets::section(&mut c, t, f, y + m.card_gap, l.pick3(["其他里的条目", "其他裡的條目", "Entries in Others"]));
        let rows: Vec<Row> = s
            .home_rest
            .iter()
            .map(|entry| Row::new(entry.shown(l, &s.entry_names)).icon(home_color(*entry), entry.icon()).trail(Trail::Arrow))
            .collect();
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(hits(&list.rows, &s.home_rest.iter().map(|entry| Action::HomeAdopt(*entry)).collect::<Vec<_>>()));
        y = list.bottom;
    }
    let more = widgets::list(
        &mut c,
        t,
        f,
        y + m.card_gap,
        &[
            Row::new(l.pick3(["改名", "改名", "Rename"])).trail(Trail::Arrow),
            Row::new(l.pick3(["上移这一栏", "上移這一欄", "Move up"])).trail(Trail::Arrow),
            Row::new(l.pick3(["下移这一栏", "下移這一欄", "Move down"])).trail(Trail::Arrow),
            Row::new(l.pick3(["删除这一栏", "刪除這一欄", "Remove this group"])).tint(t.pal.danger),
        ],
    );
    out.extend(hits(&more.rows, &[
        Action::HomeEditSection(i),
        Action::HomeShiftSection { at: i, up: true },
        Action::HomeShiftSection { at: i, up: false },
        Action::HomeDeleteSection(i),
    ]));
    let note = widgets::footnote(
        &mut c,
        t,
        f,
        more.bottom,
        l.pick3(["删掉的栏里的条目回到「其他」。", "刪掉的欄裡的條目回到「其他」。", "Entries of a removed group go back to Others."]),
    );
    Frame::new(t, fit(c, t, note), out, title, m.content_top)
}

/// KernelSU 的页：现状、要写的 KMI，以及写进当前槽的 boot 镜像。
pub fn kernel_su(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = t.m.content_top;

    let status = s.kernel_su.as_ref().and_then(|r| r.as_ref().ok());
    let why = match s.kernel_su.as_ref() {
        Some(Err(why)) => Some(why.clone()),
        _ => None,
    };
    let mut rows = Vec::new();
    let version = status.and_then(|st| st.version.clone()).unwrap_or_else(|| l.pick3(["无", "無", "None"]).into());
    let (slot_label, lock_label, latest_label) = (
        tr!(l, "当前槽位", "目前槽位", "Current slot"),
        tr!(l, "开机锁", "開機鎖", "Bootloader"),
        tr!(l, "在线最新", "線上最新", "Latest online"),
    );
    let latest = online_saying(l, s.latest_kernelsu.as_deref(), status.and_then(|st| st.version.as_deref()), !status.is_some_and(|st| st.installed));
    match status {
        Some(st) => {
            let state_row = if st.installed {
                l.pick3(["已安装", "已安裝", "Installed"])
            } else {
                l.pick3(["未安装", "未安裝", "Not installed"])
            };
            rows.push(Row::new(state_row).trail(Trail::Value(&version)));
            rows.push(Row::new(&latest_label).trail(Trail::Value(&latest)));
            if let Some(target) = &st.backup_target {
                rows.push(Row::new(l.pick3(["已写入", "已寫入", "Written to"])).trail(Trail::Value(target)));
            }
            if let Some(slot) = &st.slot {
                rows.push(Row::new(&slot_label).trail(Trail::Value(slot)));
            }
            let locked = if st.unlocked {
                l.pick3(["已解锁", "已解鎖", "Unlocked"])
            } else {
                l.pick3(["已锁定", "已鎖定", "Locked"])
            };
            rows.push(Row::new(&lock_label).trail(Trail::Value(locked)));
        }
        None => rows.push(Row::new(l.pick3(["读取失败", "讀取失敗", "Couldn't read"])).trail(Trail::None)),
    }
    let list = widgets::list(&mut c, t, f, y, &rows);
    y = list.bottom + t.m.card_gap;

    let said = match s.kernel_su_job.as_ref().map(|j| j.stage) {
        Some(_) if s.kernel_su_job.as_ref().is_some_and(|j| j.outcome.is_none()) => {
            l.pick3(["正在写入 KernelSU…", "正在寫入 KernelSU…", "Writing KernelSU…"])
        }
        _ => l.pick3(["写入 KernelSU", "寫入 KernelSU", "Write KernelSU"]),
    };
    let stage_note = widgets::footnote(&mut c, t, f, y, said);
    y = stage_note + t.m.card_gap;
    let idle = tr!(l, "滑动以写入 KernelSU", "滑動以寫入 KernelSU", "Slide to write KernelSU");
    let (progress, write_label) = write_state(s.kernel_su_job.as_ref(), s.root_bytes, l, &idle);
    let track = widgets::confirm(&mut c, t, f, y, &write_label, false, progress);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::KernelSu) });
    y = track.y + track.h + t.m.card_gap;

    if let Some(st) = status {
        y = widgets::section(&mut c, t, f, y, l.pick3(["KMI", "KMI", "KMI"]));
        let kmis: Vec<Row> = st
            .kmis
            .iter()
            .enumerate()
            .map(|(k, row)| Row::new(&row.id).subtitle(&row.target).trail(Trail::Check(s.kernel_su_kmi == Some(k) || st.default == Some(k))))
            .collect();
        let picks: Vec<Action> = (0..kmis.len()).map(Action::KernelSuKmi).collect();
        let chosen = widgets::list(&mut c, t, f, y, &kmis);
        out.extend(hits(&chosen.rows, &picks));
        y = chosen.bottom + t.m.card_gap;
    }
    let note = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.pick3([
            "默认按内核版本选择 KMI；如果本机需要别的 KMI，可以手动选择。只写入当前槽。",
            "預設按核心版本選擇 KMI；如果本機需要別的 KMI，可以手動選擇。只寫入目前槽。",
            "The KMI is picked by the kernel's version; choose another by hand where this phone needs it. Only the current slot is written.",
        ]),
    );
    y = note + t.m.card_gap;
    let online = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.pick3([
            "从 GitHub 下载最新的 ksud、匹配的模块和管理器；需要网络。",
            "從 GitHub 下載最新的 ksud、符合的模組與管理器；需要網路。",
            "The newest ksud, the matching module and the manager are downloaded from GitHub; it needs the network.",
        ]),
    );
    y = online + t.m.card_gap;
    if let Some(why) = &why {
        let at = widgets::footnote(&mut c, t, f, y, why);
        y = at + t.m.card_gap;
    }

    // 只有本恢复模式真备份过原厂 boot，才有东西可恢复；这台机器的
    // KernelSU 若是别的工具装的（没有 kernelsu.conf），这里就说清楚，
    // 不摆一行点下去必然失败的「已恢复」（2026-11-26 真机）。
    let bottom = if status.is_some_and(|st| st.has_backup) {
        let target = st_target(status.and_then(|st| st.backup_target.clone()));
        let saved_label = format!("{} {target}", tr!(l, "恢复原厂", "恢復原廠", "Restore stock"));
        let saved = widgets::section(&mut c, t, f, y, &saved_label);
        let row = Row::new(l.pick3(["已恢复", "已恢復", "Restored"])).icon(SLATE, Icon::Restore);
        let saved = widgets::list(&mut c, t, f, saved, &[row]);
        out.extend(hits(&saved.rows, &[Action::RestoreKernelSu]));
        saved.bottom
    } else {
        widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.pick3([
                "这台机器的 KernelSU 不是本恢复模式装的，没有原厂 boot 备份可恢复。",
                "這台機器的 KernelSU 不是本復原模式裝的，沒有原廠 boot 備份可還原。",
                "KernelSU here was not installed by this recovery, so it has no stock boot backup to restore.",
            ]),
        )
    };
    Frame::new(t, c.crop_height(fitted(t, bottom)), out, l.pick3(["KernelSU", "KernelSU", "KernelSU"]), t.m.content_top)
}

/// Magisk 的页：现状与写进当前槽的 boot 镜像。
pub fn magisk(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = t.m.content_top;
    let st = s.magisk.as_ref().and_then(|r| r.as_ref().ok());
    let version = st.and_then(|st| st.version.clone()).unwrap_or_else(|| l.pick3(["无", "無", "None"]).into());
    let (latest_label, latest) = (
        tr!(l, "在线最新", "線上最新", "Latest online"),
        online_saying(l, s.latest_magisk.as_deref(), st.and_then(|st| st.version.as_deref()), !st.is_some_and(|st| st.installed)),
    );
    let mut rows = Vec::new();
    match st {
        Some(st) => {
            let state_row = if st.installed {
                l.pick3(["已安装", "已安裝", "Installed"])
            } else {
                l.pick3(["未安装", "未安裝", "Not installed"])
            };
            rows.push(Row::new(state_row).trail(Trail::Value(&version)));
            rows.push(Row::new(&latest_label).trail(Trail::Value(&latest)));
            if let Some(target) = &st.backup_target {
                rows.push(Row::new(l.pick3(["已写入", "已寫入", "Written to"])).trail(Trail::Value(target)));
            }
            rows.push(Row::new(l.pick3(["目标分区", "目標分割區", "Target partition"])).trail(Trail::Value(&st.target)));
            if let Some(slot) = &st.slot {
                rows.push(Row::new(l.pick3(["当前槽位", "目前槽位", "Current slot"])).trail(Trail::Value(slot)));
            }
        }
        None => rows.push(Row::new(l.pick3(["读取失败", "讀取失敗", "Couldn't read"])).trail(Trail::None)),
    }
    let list = widgets::list(&mut c, t, f, y, &rows);
    y = list.bottom + t.m.card_gap;
    let note = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.pick3([
            "Magisk 会修改当前槽的 boot 镜像。先做备份；只写入当前槽。",
            "Magisk 會修改目前槽的 boot 鏡像。先做備份；只寫入目前槽。",
            "Magisk patches the current slot's boot image. The stock image is backed up first; only the current slot is written.",
        ]),
    );
    y = note + t.m.card_gap;
    let online = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.pick3([
            "从 GitHub 下载最新的 Magisk APK，补丁器就在里面；需要网络。",
            "從 GitHub 下載最新的 Magisk APK，補丁器就在裡面；需要網路。",
            "The newest Magisk APK is downloaded from GitHub, with its boot patcher inside; it needs the network.",
        ]),
    );
    y = online + t.m.card_gap;
    let idle = tr!(l, "滑动以写入 Magisk", "滑動以寫入 Magisk", "Slide to write Magisk");
    let (progress, write_label) = write_state(s.magisk_job.as_ref(), s.root_bytes, l, &idle);
    let track = widgets::confirm(&mut c, t, f, y, &write_label, false, progress);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Magisk) });
    y = track.y + track.h + t.m.card_gap;
    let bottom = if st.is_some_and(|st| st.has_backup) {
        let target = st_target(st.map(|s| s.target.clone()));
        let saved_label = format!("{} {target}", tr!(l, "恢复原厂", "恢復原廠", "Restore stock"));
        let saved = widgets::section(&mut c, t, f, y, &saved_label);
        let row = Row::new(l.pick3(["已恢复", "已恢復", "Restored"])).icon(SLATE, Icon::Restore);
        let saved = widgets::list(&mut c, t, f, saved, &[row]);
        out.extend(hits(&saved.rows, &[Action::RestoreMagisk]));
        saved.bottom
    } else {
        widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.pick3([
                "没有 Magisk 的原厂 boot 备份可恢复：本恢复模式还没在这里写过 Magisk。",
                "沒有 Magisk 的原廠 boot 備份可還原：本復原模式還沒在這裡寫過 Magisk。",
                "There is no stock boot backup to restore: this recovery has not written Magisk here.",
            ]),
        )
    };
    Frame::new(t, c.crop_height(fitted(t, bottom)), out, l.pick3(["Magisk", "Magisk", "Magisk"]), t.m.content_top)
}

/// 录屏：这一段写在哪、录了多久，下面一条开始或停止。
pub fn record(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    // 这一页比一屏长一点：底下那句说明以前被屏幕边缘切掉半行，现在按内容裁、
    // 能滚到底（2026-11-21）。
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick3(["这一段", "這一段", "This take"]));
    let state = match (s.record.on, s.record.paused) {
        (true, true) => l.pick3(["已暂停", "已暫停", "Paused"]),
        (true, false) => l.pick3(["正在录制", "正在錄影", "Recording"]),
        _ => l.pick3(["没有在录", "沒有在錄", "Not recording"]),
    };
    let length = if s.record.on { s.record.elapsed.clone() } else { "—".to_string() };
    let file = if s.record.file.is_empty() { l.pick3(["还没有录过", "還沒有錄過", "None yet"]).to_string() } else { s.record.file.clone() };
    let spec = if s.record.spec.is_empty() { "—".to_string() } else { s.record.spec.clone() };
    let rows = [
        (l.pick3(["状态", "狀態", "State"]), state.to_string()),
        (l.pick3(["已录", "已錄", "Length"]), length),
        (l.pick3(["文件", "檔案", "File"]), file),
        (l.pick3(["规格", "規格", "Specs"]), spec),
    ];
    let y = widgets::info_card(&mut c, t, f, y, &rows);

    // 录成什么样：三条各点一下换一档。正在录的时候不让改 —— 画面大小一变，
    // 编码线程与已经写出去的文件头都得重来。容器只有 MP4，没得选。
    let y = widgets::section(&mut c, t, f, y, l.pick3(["录成什么样", "錄成什麼樣", "How it records"]));
    let panel = (t.m.w, t.m.h);
    let scale_names = [l.pick3(["原画", "原畫", "Full"]), l.pick3(["高清", "高清", "Sharp"]), l.pick3(["标准", "標準", "Std"]), l.pick3(["流畅", "流暢", "Smooth"])];
    let quality_names = [l.pick3(["高", "高", "High"]), l.pick3(["中", "中", "Mid"]), l.pick3(["低", "低", "Low"])];
    let chosen = crate::record::Settings::of(panel, s.record.scale, s.record.quality, s.record.fps);
    let per_minute = chosen.per_frame() as f64 * chosen.fps as f64 * 60.0 / 1e6;
    // 右边只写档位名，尺寸与码率在副标题里 —— 以前两边都把「600×1304」写了一遍，
    // 副标题换到两行时还和右边的值撞在一起（2026-11-30 真机）。
    let values = [
        scale_names[s.record.scale.min(3)].to_string(),
        quality_names[s.record.quality.min(2)].to_string(),
        format!("{:.0} fps", crate::record::RATES[s.record.fps.min(3)]),
    ];
    let sized = format!("{}×{} · 每分钟约 {per_minute:.0} MB", chosen.width, chosen.height);
    let locked = l.pick3(["正在录制，停下这一段才能改", "正在錄影，停下這一段才能改", "Recording: stop this take to change it"]);
    let rows = [
        Row::new(l.pick3(["分辨率", "解析度", "Size"]))
            .icon(BLUE, Icon::Record)
            .subtitle(if s.record.on { locked } else { sized.as_str() })
            .trail(Trail::Value(values[0].as_str())),
        Row::new(l.pick3(["画质", "畫質", "Quality"]))
            .icon(ORANGE, Icon::Record)
            .subtitle(if s.record.on { locked } else { l.pick3(["画质越高越清楚，文件也越大", "畫質越高越清楚，檔案也越大", "Higher quality is sharper and bigger"]) })
            .trail(Trail::Value(values[1].as_str())),
        Row::new(l.pick3(["帧率", "幀率", "Frame rate"]))
            .icon(GREEN, Icon::Record)
            .subtitle(if s.record.on { locked } else { l.pick3(["画面不动也照样出帧；编码跟不上就少几帧，时长不变", "畫面不動也照樣出幀；編碼跟不上就少幾幀，時長不變", "Held at this rate even when nothing moves; if the encoder falls behind, fewer frames but the same length"]) })
            .trail(Trail::Value(values[2].as_str())),
        Row::new(l.pick3(["容器", "容器", "Container"]))
            .icon(PURPLE, Icon::Record)
            .subtitle(l.pick3([
                "只有 MP4：里面是 H.264，相册、ffmpeg、VLC 都放得开",
                "只有 MP4：裡面是 H.264，相簿、ffmpeg、VLC 都放得開",
                "MP4 only, carrying H.264; galleries, ffmpeg and VLC all open it",
            ]))
            .trail(Trail::Value(crate::record::Container::ONLY.short())),
    ];
    let list = widgets::list(&mut c, t, f, y, &rows);
    let mut out = hits(&list.rows, &[
        Action::RecordSetting(RecordSetting::Scale),
        Action::RecordSetting(RecordSetting::Quality),
        Action::RecordSetting(RecordSetting::Fps),
    ]);

    let doing = if s.record.on { l.pick3(["停止录制", "停止錄影", "Stop recording"]) } else { l.pick3(["开始录制", "開始錄影", "Start recording"]) };
    let rows = [Row::new(doing).icon(RED, Icon::Record).trail(Trail::None)];
    let list = widgets::list(&mut c, t, f, list.bottom + t.m.dp(10.0), &rows);
    out.extend(hits(&list.rows, &[Action::Record]));
    let bottom = widgets::footnote(&mut c, t, f, list.bottom, l.pick3([
        "录好的文件在内部存储的 DCIM/Screenrecords，边录边写：断电最多丢最后一秒。容器只有 MP4，里面是 H.264 Baseline —— 相册、ffmpeg、VLC 都直接能放，拖动也不糊。以前装的是 MJPEG，相册一律说文件损坏，因为系统把 mp4v 当 MPEG-4 去解，解不出来。MP4 的索引写在文件末尾，录制中途断电那份打不开。录的时候那枚胶囊可以拖到任意位置：点左边的红点是暂停或继续，点右边的方块是结束这一段。",
        "錄好的檔案在內部儲存的 DCIM/Screenrecords，邊錄邊寫：斷電最多丟最後一秒。容器只有 MP4，裡面是 H.264 Baseline —— 相簿、ffmpeg、VLC 都直接能放，拖動也不糊。以前裝的是 MJPEG，相簿一律說檔案損壞，因為系統把 mp4v 當 MPEG-4 去解，解不出來。MP4 的索引寫在檔案末尾，錄影中途斷電那份打不開。錄的時候那枚膠囊可以拖到任意位置：點左邊的紅點是暫停或繼續，點右邊的方塊是結束這一段。",
        "Takes go to DCIM/Screenrecords on internal storage and are written as they are recorded: a power cut loses the last second at most. MP4 is the only container and it carries H.264 Baseline, which galleries, ffmpeg and VLC all decode, and which seeks cleanly. Earlier builds carried MJPEG, which every gallery called a broken file: the system maps the mp4v sample entry to MPEG-4 and the decoder chokes on the first JPEG. An MP4 keeps its index at the end, so a take cut off by a power loss will not open. Drag the pill anywhere while it runs; tap its dot to pause or carry on, tap its square to end the take.",
    ]));
    Frame::new(t, fit(c, t, bottom), out, l.pick3(["录屏", "錄影", "Screen recording"]), top)
}

/// Root 自己的页：KernelSU 与 Magisk 各一行看现状，下面两张卡直接在线写入。
pub fn root(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = t.m.content_top;

    let (kernel_su, magisk) = (kernel_su_saying(&s), magisk_saying(&s));
    let rows = [
        Row::new("KernelSU").icon(BLUE, Icon::Shield).trail(Trail::Value(&kernel_su)),
        Row::new("Magisk").icon(PURPLE, Icon::Layers).trail(Trail::Value(&magisk)),
        Row::new(l.pick3(["模块管理", "模組管理", "Modules"])).icon(GREEN, Icon::Layers),
    ];
    let opens = [Action::Open(Screen::KernelSu), Action::Open(Screen::Magisk), Action::Open(Screen::Modules)];
    let first = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&first.rows, &opens));
    y = first.bottom + t.m.card_gap;

    y = widgets::section(&mut c, t, f, y, l.pick3(["在线安装", "線上安裝", "Install online"]));
    let (ks_label, mg_label) = (
        tr!(l, "滑动以在线写入 KernelSU", "滑動以線上寫入 KernelSU", "Slide to write KernelSU online"),
        tr!(l, "滑动以在线写入 Magisk", "滑動以線上寫入 Magisk", "Slide to write Magisk online"),
    );
    let (ks_progress, ks_text) = write_state(s.kernel_su_job.as_ref(), s.root_bytes, l, &ks_label);
    let (mg_progress, mg_text) = write_state(s.magisk_job.as_ref(), s.root_bytes, l, &mg_label);
    for (label, progress, which) in [(ks_text, ks_progress, Confirm::KernelSu), (mg_text, mg_progress, Confirm::Magisk)] {
        let track = widgets::confirm(&mut c, t, f, y, &label, false, progress);
        out.push(Hit { rect: track, action: Action::Confirm(which) });
        y = track.y + track.h + t.m.card_gap;
    }

    let note = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.pick3([
            "素材在线取：ksud、对应 KMI 的模块与管理器 APK 都从 GitHub 下载；写之前先把原厂 boot 备份到 Skyward/root。只写入当前槽。",
            "素材線上取：ksud、對應 KMI 的模組與管理器 APK 都從 GitHub 下載；寫之前先把原廠 boot 備份到 Skyward/root。只寫入目前槽。",
            "Payloads come from GitHub: ksud, the matching KMI module and the manager APK. The stock boot image is backed up to Skyward/root before anything is written. Only the current slot is written.",
        ]),
    );
    Frame::new(t, c.crop_height(fitted(t, note)), out, l.pick3(["Root 管理", "Root 管理", "Root"]), t.m.content_top)
}

pub fn wallpaper_browse(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = m.content_top;

    // 内置那四张已经去掉：这一页顶上就是「挑一张」，下面一格一张缩略图；
    // 「壁纸文件夹」那一行挪到缩略图后面去（2026-11-28 主人要求挑图在顶部）。
    y = widgets::section_first(&mut c, t, f, y, l.pick3(["挑一张", "挑一張", "Pick one"]));
    if s.wallpaper_dir.is_empty() {
        y = widgets::footnote(&mut c, t, f, y, l.pick3([
            "还没设壁纸文件夹。点上面那一行填一个路径，往里丢 jpg、png 就能选。",
            "還沒設壁紙資料夾。點上面那一行填一個路徑，往裡丟 jpg、png 就能選。",
            "No wallpaper folder yet. Tap the row above to set one, then put jpg or png files in it.",
        ]));
    } else if let Some(why) = &s.wallpaper_dir_note {
        y = widgets::footnote(&mut c, t, f, y, why);
    } else if s.wallpaper_dir_files.is_empty() {
        y = widgets::footnote(&mut c, t, f, y, l.pick3([
            "这个文件夹里还没找到图。把 jpg、png 丢进去，退出去再进来就看得见。",
            "這個資料夾裡還沒找到圖。把 jpg、png 丟進去，退出去再進來就看得到。",
            "No pictures in that folder yet. Put some jpg or png files in it and open this page again.",
        ]));
    } else {
        let columns = 2usize;
        let gap = m.dp(10.0);
        let narrow = (m.w as f32 - m.margin * 2.0 - gap * (columns as f32 - 1.0)) / columns as f32;
        // 一行只摆得下一张时（总共一张、或者剩最后一张），它自己就占满一屏宽
        // 的大预览，并且居中 —— 缩在左上角半格看着像没画出来（2026-11-28）。
        let wide = m.w as f32 - m.margin * 4.0;
        let name_h = m.dp(20.0);
        // 缩略图也是正方形（2026-11-28 主人要求）。
        // 一页最多摆 8 张：再多也没人愿意在这上面翻，而且每张都要解一次
        // 缩略图（2026-11-28）。
        let shown = s.wallpaper_dir_files.len().min(8);
        let mut row = 0usize;
        while row * columns < shown {
            let in_row = (shown - row * columns).min(columns);
            let cell_w = if in_row == 1 { wide } else { narrow };
            let cell_h = cell_w;
            let row_w = in_row as f32 * cell_w + (in_row as f32 - 1.0) * gap;
            let row_x = (m.w as f32 - row_w) / 2.0;
            for column in 0..in_row {
                let at = row * columns + column;
                let path = &s.wallpaper_dir_files[at];
                let x = row_x + column as f32 * (cell_w + gap);
                let cy = y;
                c.fill_round_rect(x, cy, cell_w, cell_h, m.card_radius, t.pal.search);
                if let Some(paper) = s.wallpaper_thumbs.get(&at) {
                    c.paint_picture_in(paper, x, cy, cell_w, cell_h, m.card_radius);
                }
                // 文件名压在缩略图下沿，认得出是哪张就够。
                let name = path.rsplit('/').next().unwrap_or(path);
                let shown_name = if name.chars().count() > 22 {
                    format!("{}…", name.chars().take(22).collect::<String>())
                } else {
                    name.to_string()
                };
                let name_w = c.text_width(&f.body, &shown_name, m.dp(11.0));
                c.text_top(&f.body, &shown_name, x + (cell_w - name_w) / 2.0, cy + cell_h + m.dp(4.0), m.dp(11.0), t.pal.subtitle, Some(cell_w));
                let chosen = s.wallpaper_file.as_deref() == Some(path.as_str());
                if chosen {
                    c.stroke_round_rect(x, cy, cell_w, cell_h, m.card_radius, m.dp(3.0), t.pal.accent);
                    let d = m.dp(24.0);
                    let bx = x + cell_w - d * 0.55;
                    let by = cy + d * 0.55;
                    c.fill_circle(bx, by, d / 2.0, t.pal.accent);
                    let k = d * 0.5;
                    let ink = Rgba::rgb(255, 255, 255);
                    c.line(bx - k * 0.42, by + k * 0.02, bx - k * 0.1, by + k * 0.32, m.dp(2.2), ink);
                    c.line(bx - k * 0.1, by + k * 0.32, bx + k * 0.44, by - k * 0.3, m.dp(2.2), ink);
                }
                out.push(Hit {
                    rect: Rect::new(x, cy, cell_w, cell_h + name_h),
                    action: Action::WallpaperFile(at),
                });
            }
            y += cell_h + name_h + gap;
            row += 1;
        }
        if s.wallpaper_dir_files.len() > shown {
            y = widgets::footnote(&mut c, t, f, y + m.dp(6.0), l.pick3([
                "这里只摆前 8 张，其余的换个文件夹放。",
                "這裡只擺前 8 張，其餘的換個資料夾放。",
                "Only the first eight show here; put the rest in another folder.",
            ]));
        }
    }

    // 图都列完了才说文件夹在哪：这一页第一眼要看到的是图。
    y = widgets::section(&mut c, t, f, y + m.card_gap * 2.0, l.pick3(["壁纸文件夹", "壁紙資料夾", "Wallpaper folder"]));
    let folder = widgets::list(&mut c, t, f, y, &[Row::new(l.pick3(["壁纸文件夹", "壁紙資料夾", "Wallpaper folder"]))
        .icon(PURPLE, Icon::Folder)
        .trail(Trail::Value(if s.wallpaper_dir.is_empty() { l.pick3(["没设", "沒設", "not set"]) } else { &s.wallpaper_dir }))]);
    out.push(Hit { rect: folder.rows[0], action: Action::EditWallpaperDir });
    y = folder.bottom;

    // 主人问「是不是每次都要确认文件夹路径才显示」：不是，选中的图记住的是
    // 完整文件路径，开机直接读它。这里把怎么选、选完会记住说清楚（2026-11-29）。
    let note = widgets::footnote(&mut c, t, f, y + m.card_gap * 2.0, l.pick3([
        "点一张缩略图就换上，打勾的是当前壁纸。选中的图会记住，下次开机直接显示，不用回来重设路径。",
        "點一張縮圖就換上，打勾的是當前壁紙。選中的圖會記住，下次開機直接顯示，不用回來重設路徑。",
        "Tap a thumbnail to use it; the tick marks the one in use. The file is remembered and shown on every start, with no need to revisit this path.",
    ]));
    let note = widgets::footnote(&mut c, t, f, note + m.card_gap, l.pick3([
        "压暗、缩放、左右上下和「前景」都在「主题颜色」那一页调。",
        "壓暗、縮放、左右上下和「前景」都在「主題顏色」那一頁調。",
        "Dim, zoom, position and foreground are set on the colours page.",
    ]));
    Frame::new(t, fit(c, t, note), out, l.pick3(["挑一张壁纸", "挑一張壁紙", "Choose a wallpaper"]), m.content_top)
}

/// 关机页：先说清楚手上没做完的活会被切断，再滑到底关机。
pub fn shutdown(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let mut y = widgets::section_first(&mut c, t, f, top, l.pick3(["关机前", "關機前", "Before it goes off"]));
    if s.install.writes() {
        y = widgets::paragraph(&mut c, t, f, y, l.pick3([
            "安装还在写：现在关机，那个槽位会停在写到一半的位置，可能开不了机。",
            "安裝還在寫：現在關機，那個槽位會停在寫到一半的位置，可能開不了機。",
            "An install is still writing: off now, that slot stops half written and may not start.",
        ]));
    }
    if s.backup_job.is_some() {
        y = widgets::paragraph(&mut c, t, f, y, l.pick3([
            "备份或恢复还在跑：现在关机，这一次不会留下完整的一份。",
            "備份或還原還在跑：現在關機，這一次不會留下完整的一份。",
            "A backup or a restore is running: off now, this one is left without a whole copy.",
        ]));
    }
    y = widgets::paragraph(&mut c, t, f, y, l.pick3([
        "已经写进分区的数据不会自己回来；下次按住电源键就能重新开机，进的是恢复。",
        "已經寫進分割區的資料不會自己回來；下次按住電源鍵就能重新開機，進的是復原模式。",
        "What has gone into the partitions stays as it is; hold the power key to start again, into the recovery.",
    ]));
    let (label, danger) = confirm_label(Confirm::Shutdown, s);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
    let out = vec![Hit { rect: track, action: Action::Confirm(Confirm::Shutdown) }];
    Frame::new(t, c, out, l.pick3(["关机", "關機", "Power off"]), top)
}

/// 任务页：安装进行到哪一步、安装脚本最后说了什么、系统更新在下什么。
/// 三条路各自通向能动手的那一页，这里只把状态摊开。
pub fn tasks(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    // 安装：进行中看百分比，停下时看它最后一句。
    let writing = s.install.writes();
    let percent = format!("{}%", (s.install_share * 100.0).round().clamp(0.0, 100.0) as u32);
    let install = if writing {
        percent
    } else {
        l.pick3(["未开始", "未開始", "Not started"]).to_string()
    };
    let last = s
        .install_log
        .last()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .unwrap_or_else(|| l.pick3(["还没有开始安装", "還沒有開始安裝", "Nothing has been installed"]).to_string());
    // 安装脚本：脚本跑过才有话，最后一行就是它最后说的。
    let script = s
        .script_output
        .last()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .unwrap_or_else(|| l.pick3(["没有跑过安装脚本", "沒有執行過安裝腳本", "No install script has run"]).to_string());
    // 系统更新：下载到哪一步、写完了没有。
    let (fetch, fetch_note) = match &s.fetch {
        Fetch::Idle => (l.pick3(["空闲", "閒置", "Idle"]).to_string(), String::new()),
        Fetch::Running { done, total } => match total {
            Some(total) if *total > 0 => (format!("{}%", (done * 100 / total).min(100)), format!("{} / {}", mb(*done), mb(*total))),
            _ => (mb(*done), String::new()),
        },
        Fetch::Done { bytes, .. } => (l.pick3(["已下载", "已下載", "Downloaded"]).to_string(), mb(*bytes)),
        Fetch::Failed(why) => (l.pick3(["失败", "失敗", "Failed"]).to_string(), why.clone()),
        Fetch::Stopped => (l.pick3(["已停止", "已停止", "Stopped"]).to_string(), String::new()),
    };
    let rows = [
        Row::new(l.pick3(["安装进度", "安裝進度", "Install"]))
            .icon(BLUE, Icon::Install)
            .trail(Trail::Value(&install))
            .subtitle(&last),
        Row::new(l.pick3(["安装脚本最后一行", "安裝腳本最後一行", "The install script's last line"]))
            .icon(SLATE, Icon::Terminal)
            .trail(Trail::Arrow)
            .subtitle(&script),
        Row::new(l.pick3(["系统下载", "系統下載", "System download"]))
            .icon(GREEN, Icon::Globe)
            .trail(Trail::Value(&fetch))
            .subtitle(&fetch_note),
    ];
    let list = widgets::list(&mut c, t, f, top, &rows);
    let out = hits(&list.rows, &[Action::Open(Screen::Install), Action::Open(Screen::Install), Action::Open(Screen::Update)]);
    Frame::new(t, c, out, l.pick3(["任务", "任務", "Tasks"]), top)
}

/// Tools for the experienced.
/// The folder the file manager shows, served to a browser on the same
/// network: the folder, the switch that serves it, and where it is.
pub fn serve(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = widgets::section(&mut c, t, f, m.content_top, l.pick3(["传输", "傳輸", "Transfer"]));
    let folder = &s.files.path;
    let row = Row::new(l.pick3(["文件夹", "資料夾", "Folder"]))
        .icon(BLUE, Icon::Folder)
        .subtitle(folder)
        .trail(Trail::Value(l.pick3(["更改", "更改", "Change"])));
    let pick = widgets::list(&mut c, t, f, y, &[row]);
    out.extend(hits(&pick.rows, &[Action::ServePick]));
    y = widgets::section(&mut c, t, f, pick.bottom, l.pick3(["服务", "服務", "Server"]));
    let on = matches!(s.serving, Serving::Running { .. });
    let mut line = Row::new(l.pick3(["启动服务", "啟動服務", "Serve"]))
        .icon(if on { GREEN } else { SLATE }, Icon::Globe)
        .trail(Trail::Switch(on));
    if let Serving::Failed(why) = &s.serving {
        line = line.subtitle(why);
    }
    let run = widgets::list(&mut c, t, f, y, &[line]);
    out.extend(hits(&run.rows, &[Action::ServeToggle]));
    let below = run.bottom;
    let bottom;
    if let Serving::Running { at, served } = &s.serving {
        let said = tr!(l, "已应答 {served} 次请求", "已回應 {served} 次請求", "{served} requests answered");
        // 没有连上 WLAN 时端口其实是开着的，只是没有地址可以给别人：
        // 编一个 `http://<phone>:8080/` 出来，照着敲只会「找不到主机」
        // （2026-11-25）。
        let address = match at {
            Some(at) => at.clone(),
            None => l
                .pick3([
                    "WLAN 未连接，连上后再看地址",
                    "Wi-Fi 未連線，連上後再看位址",
                    "Not joined to Wi-Fi; the address shows once it is",
                ])
                .to_owned(),
        };
        bottom = widgets::info_card(&mut c, t, f, below + m.card_gap, &[
            (l.pick3(["地址", "位址", "Address"]), address),
            (l.pick3(["请求", "請求", "Requests"]), said),
        ]);
    } else {
        let hint = l.pick3([
            "启动服务后，在同一网络下用浏览器打开给出的地址，即可上传或下载这个文件夹里的文件。WLAN 需先连接。",
            "啟動服務後，在同一網路下用瀏覽器開啟給出的位址，即可上傳或下載這個資料夾裡的檔案。Wi-Fi 需先連線。",
            "Once the server is on, open the address it gives in a browser on the same network to move files in and out of this folder. Wi-Fi has to be joined first.",
        ]);
        bottom = widgets::footnote(&mut c, t, f, below, hint);
    }
    Frame::new(t, fit(c, t, bottom), out, l.pick3(SERVE), m.content_top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::BackupRefusal;

    fn job(restore: bool, checks: bool) -> BackupJob {
        let plan = vec![("boot".into(), 200), ("system".into(), 800)];
        BackupJob { restore, place: Place::Storage, checks, plan, at: None, outcome: None, stopping: false }
    }

    fn at(item: usize, done: u64, of: u64, checking: bool) -> BackupAt {
        BackupAt { item, done, of, checking }
    }

    #[test]
    fn a_script_shows_its_last_line_until_skyward_goes_back() {
        let said = ["- Flashing boot".to_string(), "  ".to_string()];
        let l = Lang::Hans;
        assert_eq!(script_stage(l, None, &[]), ("正在运行安装脚本", None));
        assert_eq!(script_stage(Lang::En, None, &[]), ("Running the install script", None));
        assert_eq!(script_stage(l, Some(&Stage::Script { thousandths: 250 }), &said), ("- Flashing boot", Some(0.25)), "past a blank line");
        assert_eq!(script_stage(l, Some(&Stage::Reflashing { done: 1, total: 4 }), &said), ("正在重新刷入 Skyward", Some(0.25)));
        assert_eq!(update_stage(Lang::En, Some(&Stage::Reflashing { done: 3, total: 4 })), ("Flashing Skyward again".to_string(), Some(0.75)));
        assert_eq!(update_stage(Lang::Hant, Some(&Stage::Writing { done: 1, total: 4 })).0, "第 1 步，共 3 步：寫入新系統 25%");
    }

    #[test]
    fn a_backup_checks_its_parts_last_and_a_restore_first() {
        // Halfway through writing system, 600 of the 1000 bytes: the first
        // of two passes, then the second.
        assert_eq!(job_progress(&job(false, true), &at(1, 400, 800, false)), (0.3, 600));
        assert_eq!(job_progress(&job(false, true), &at(1, 400, 800, true)), (0.8, 600));
        assert_eq!(job_progress(&job(false, false), &at(1, 400, 800, false)), (0.6, 600), "without a check, writing is all");
        assert_eq!(job_progress(&job(true, true), &at(0, 100, 200, true)), (0.05, 100));
        assert_eq!(job_progress(&job(true, true), &at(0, 100, 200, false)), (0.55, 100));
    }

    #[test]
    fn each_part_says_where_it_stands() {
        let states = |j: &BackupJob| (0..2).map(|k| part_state(Lang::Hans, j, k)).collect::<Vec<_>>();
        let mut b = job(false, true);
        assert_eq!(states(&b), ["等待中", "等待中"]);
        b.at = Some(at(1, 400, 800, false));
        assert_eq!(states(&b), ["已备份", "正在备份 50%"]);
        b.at = Some(at(0, 50, 200, true));
        assert_eq!(states(&b), ["正在校验 25%", "已备份"]);
        b.outcome = Some(BackupEnd::Failed("the backup does not hold what was stored".into()));
        assert_eq!(states(&b), ["未完成", "未校验"]);
        b.outcome = Some(BackupEnd::Saved { name: "20261021-141639".into(), left_out: Vec::new() });
        assert_eq!(states(&b), ["已校验", "已校验"]);
        let mut r = job(true, true);
        r.at = Some(at(1, 0, 800, true));
        assert_eq!(states(&r), ["已校验", "正在校验 0%"]);
        r.at = Some(at(0, 200, 400, false));
        assert_eq!(states(&r), ["正在恢复 50%", "已校验"]);
        r.outcome = Some(BackupEnd::Failed("write /dev/block/by-name/boot_b".into()));
        assert_eq!(states(&r), ["未完成", "未恢复"]);
        r.at = None;
        r.outcome = Some(BackupEnd::Refused(BackupRefusal::OlderAndroid { was: "17".into(), now: "16".into() }));
        assert_eq!(states(&r), ["未开始", "未开始"]);
    }

    #[test]
    fn each_part_says_where_it_stands_in_the_language() {
        let mut b = job(false, true);
        b.at = Some(at(1, 400, 800, false));
        assert_eq!((0..2).map(|k| part_state(Lang::En, &b, k)).collect::<Vec<_>>(), ["Backed up", "Backing up 50%"]);
        let mut r = job(true, true);
        r.at = Some(at(0, 200, 400, false));
        assert_eq!((0..2).map(|k| part_state(Lang::Hant, &r, k)).collect::<Vec<_>>(), ["正在還原 50%", "已驗證"]);
    }
}
