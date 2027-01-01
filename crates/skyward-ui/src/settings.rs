//! The settings the pages keep from one start of the recovery to the next:
//! the Settings page's, the install page's options, what a backup takes and
//! where it goes, and which logs are exported where. They are kept as JSON,
//! each value as what it means, a language as its locale, a time in seconds,
//! a time zone by its name in the tz database, a part or a place by its
//! name, so a later version that lists them otherwise reads them the same.

use crate::app::{Order, Place, SortBy, State, SystemZone, SCREEN_OFF, TIME_ZONES};
use crate::editor;
use crate::term::TEXT_DP;
use crate::Lang;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// How long settings stand unchanged before they are written, so a slider
/// dragged across the page is written once, after the hand stops.
pub const WAIT_MS: u64 = 2000;

/// The parts a backup takes, by name, in the order of the backup page.
const PARTS: [&str; 5] = ["boot", "system", "data", "media", "modem"];
/// Where a backup goes, by name.
const STORAGE: &str = "storage";
const USB_DRIVE: &str = "usb_drive";
/// The logs the page that exports them offers, and where they go, by name,
/// in the order of the page.
const LOGS: [&str; 4] = ["recovery", "kernel", "system", "last_start"];
const LOG_PLACES: [&str; 2] = ["temporary", "storage"];

/// What folders list their entries by, by name.
const ORDERS: [(&str, SortBy); 4] = [("name", SortBy::Name), ("modified", SortBy::Modified), ("size", SortBy::Size), ("type", SortBy::Kind)];

/// The settings as they are kept. A value missing is the one a recovery
/// starts with, and one this version does not know is left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The language chosen on the language page, as a locale; none while
    /// the pages speak the one the system names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The language the pages last spoke, as a locale, for a start that
    /// names none, as fastboot's does.
    pub spoken: Option<String>,
    pub dark: bool,
    /// The screen's brightness, as a share of the panel's normal maximum:
    /// the light itself, wherever the slider's scale has it.
    pub brightness: f32,
    /// How long the screen stays on with nothing touched, in seconds; 0
    /// keeps it on.
    pub screen_off: u64,
    /// The clock keeps the time zone the installed system is set to.
    pub follow_system_time_zone: bool,
    /// The time zone chosen on its pages, by its name in the tz database.
    pub time_zone: String,
    /// The time zone the installed system was last seen set to, by its
    /// name in the tz database, for a start before the data partition
    /// opens.
    pub system_time_zone: Option<String>,
    pub vibrate: bool,
    /// The vibration slider's place, from 0 at its left end to 1.
    pub vibration: f32,
    /// The terminal's type size, in dp.
    pub terminal_text: u8,
    pub editor: Editor,
    pub files: Files,
    /// A computer connected over USB is offered internal storage.
    pub file_transfer: bool,
    /// A computer connected over USB gets a root shell over adb.
    pub adb: bool,
    /// The WLAN's switch is on, and the WLAN comes on again with the
    /// recovery.
    pub wlan: bool,
    /// Load the driver and bring the chip up as the recovery starts, so
    /// its first calibration happens before the WLAN is asked for.
    pub preheat_wlan: bool,
    pub install: Install,
    pub backup: Backup,
    pub logs: Logs,
}

/// The install page's options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Install {
    /// A zip's install script runs only if the zip was signed with one of
    /// the phone's update keys.
    pub check_signature: bool,
    /// Skyward goes back into the recovery partitions an install writes
    /// over.
    pub keep_recovery: bool,
    /// An update older than the installed system installs too, erasing the
    /// data partition with it. Offered only while the bootloader is
    /// unlocked.
    pub allow_downgrade: bool,
}

/// How the editor shows a text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Editor {
    /// Its type size, in dp.
    pub text: u8,
    /// Lines longer than the page go on under themselves.
    pub wrap: bool,
}

/// How folders list their entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Files {
    /// What they are listed by: name, modified, size, or type.
    pub sort: String,
    /// The last of them first.
    pub descending: bool,
    /// The file manager lists hidden entries.
    pub hidden: bool,
}

/// What a backup takes and where it goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backup {
    /// The parts it takes: boot, system, data and modem.
    pub parts: Vec<String>,
    /// Where it goes: storage, or usb_drive.
    pub to: String,
    pub compress: bool,
    pub verify: bool,
}

/// Which logs are exported, and where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Logs {
    /// The logs an export leaves out, of recovery, kernel, system and
    /// last_start: a log a later version offers is exported until it is
    /// unticked.
    pub skipped: Vec<String>,
    /// Where they go: temporary, or storage.
    pub to: String,
}

impl Default for Settings {
    /// The settings a recovery starts with.
    fn default() -> Self {
        Settings::of(&State::default())
    }
}

impl Default for Install {
    fn default() -> Self {
        Settings::default().install
    }
}

impl Default for Editor {
    fn default() -> Self {
        Settings::default().editor
    }
}

impl Default for Files {
    fn default() -> Self {
        Settings::default().files
    }
}

impl Default for Backup {
    fn default() -> Self {
        Settings::default().backup
    }
}

impl Default for Logs {
    fn default() -> Self {
        Settings::default().logs
    }
}

impl Settings {
    /// The settings `state` holds.
    pub fn of(state: &State) -> Settings {
        Settings {
            language: state.language_chosen.then(|| state.lang.tag().to_string()),
            spoken: Some(state.lang.tag().to_string()),
            dark: state.dark,
            brightness: state.brightness,
            screen_off: SCREEN_OFF[state.screen_off].map_or(0, |ms| ms / 1000),
            follow_system_time_zone: state.follow_system_zone,
            time_zone: TIME_ZONES[state.time_zone].tz.to_string(),
            system_time_zone: state.system_zone.as_ref().map(|zone| zone.name.clone()),
            vibrate: state.vibrate,
            vibration: state.vibration,
            terminal_text: state.term_text,
            editor: Editor { text: state.edit_text, wrap: state.edit_wrap },
            files: Files {
                sort: ORDERS.iter().find(|(_, by)| *by == state.order.by).expect("every order has a name").0.to_string(),
                descending: state.order.down,
                hidden: state.show_hidden,
            },
            file_transfer: state.file_transfer,
            adb: state.adb,
            wlan: state.wlan_on,
            preheat_wlan: state.preheat_wlan,
            install: Install { check_signature: state.check_signature, keep_recovery: state.keep_recovery, allow_downgrade: state.allow_downgrade },
            backup: Backup {
                parts: names(&state.backup, &PARTS),
                to: match state.backup_to {
                    Place::Storage => STORAGE,
                    Place::UsbDrive => USB_DRIVE,
                }
                .to_string(),
                compress: state.compress,
                verify: state.verify,
            },
            logs: Logs { skipped: names(&state.logs.map(|on| !on), &LOGS), to: LOG_PLACES[state.logs_to].to_string() },
        }
    }

    /// Read settings as [`Settings::text`] writes them.
    pub fn read(text: &str) -> Result<Settings> {
        serde_json::from_str(text).context("read the settings")
    }

    /// The settings as their file holds them.
    pub fn text(&self) -> String {
        serde_json::to_string_pretty(self).expect("settings always make JSON") + "\n"
    }

    /// The language chosen on the language page.
    pub fn chosen(&self) -> Option<Lang> {
        self.language.as_deref().and_then(|tag| Lang::for_locale(tag).ok())
    }

    /// The language the pages last spoke.
    pub fn spoken(&self) -> Option<Lang> {
        self.spoken.as_deref().and_then(|tag| Lang::for_locale(tag).ok())
    }

    /// Put the settings into `state`, each that is one the pages can show:
    /// a slider's place between its ends, a time, a time zone, a part or a
    /// place they offer. Any other stays as it is.
    pub fn apply(&self, state: &mut State) {
        if let Some(lang) = self.chosen() {
            state.lang = lang;
            state.language_chosen = true;
        }
        state.dark = self.dark;
        if (0.0..=1.0).contains(&self.brightness) {
            state.brightness = self.brightness;
        }
        if let Some(at) = SCREEN_OFF.iter().position(|off| off.map_or(0, |ms| ms / 1000) == self.screen_off) {
            state.screen_off = at;
        }
        state.follow_system_zone = self.follow_system_time_zone;
        if let Some(at) = TIME_ZONES.iter().position(|zone| zone.tz == self.time_zone) {
            state.time_zone = at;
        }
        if let Some(zone) = self.system_time_zone.as_deref().and_then(|name| SystemZone::named(name).ok()) {
            state.system_zone = Some(zone);
        }
        state.vibrate = self.vibrate;
        if (0.0..=1.0).contains(&self.vibration) {
            state.vibration = self.vibration;
        }
        if TEXT_DP.contains(&self.terminal_text) {
            state.term_text = self.terminal_text;
        }
        if editor::TEXT_DP.contains(&self.editor.text) {
            state.edit_text = self.editor.text;
        }
        state.edit_wrap = self.editor.wrap;
        if let Some((_, by)) = ORDERS.iter().find(|(name, _)| *name == self.files.sort) {
            state.order = Order { by: *by, down: self.files.descending };
        }
        state.show_hidden = self.files.hidden;
        state.file_transfer = self.file_transfer;
        state.adb = self.adb;
        state.wlan_on = self.wlan;
        state.preheat_wlan = self.preheat_wlan;
        state.check_signature = self.install.check_signature;
        state.keep_recovery = self.install.keep_recovery;
        state.allow_downgrade = self.install.allow_downgrade;
        state.backup = picked(&self.backup.parts, &PARTS);
        match self.backup.to.as_str() {
            STORAGE => state.backup_to = Place::Storage,
            USB_DRIVE => state.backup_to = Place::UsbDrive,
            _ => {}
        }
        state.compress = self.backup.compress;
        state.verify = self.backup.verify;
        state.logs = picked(&self.logs.skipped, &LOGS).map(|skipped| !skipped);
        if let Some(at) = LOG_PLACES.iter().position(|place| *place == self.logs.to) {
            state.logs_to = at;
        }
    }
}

/// The names of those of `all` that are `ticked`.
fn names(ticked: &[bool], all: &[&str]) -> Vec<String> {
    all.iter().zip(ticked).filter(|&(_, &on)| on).map(|(name, _)| name.to_string()).collect()
}

/// Which of `all` the names `kept` tick.
fn picked<const N: usize>(kept: &[String], all: &[&str; N]) -> [bool; N] {
    all.map(|name| kept.iter().any(|k| k == name))
}

/// What a file the recovery keeps between starts held as it started: the
/// settings, or the networks joined.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept<T = Settings> {
    Held(Box<T>),
    /// Nothing: no file, or one that does not read as what it keeps.
    Nothing,
    /// Where the file is could not be read; it is left alone this time.
    Unreadable,
}

impl<T> Kept<T> {
    /// What the file held, if it held anything.
    pub fn held(&self) -> Option<&T> {
        match self {
            Kept::Held(held) => Some(held),
            Kept::Nothing | Kept::Unreadable => None,
        }
    }
}

impl Kept {
    /// Whether adb is on as the settings file leaves it, which the
    /// recovery needs before its pages are up: as the settings held say,
    /// and with none held, as a recovery starts with.
    pub fn adb(&self) -> bool {
        self.held().map_or_else(|| Settings::default().adb, |settings| settings.adb)
    }

    /// Whether file transfer is on, told as [`Kept::adb`] tells of adb.
    pub fn file_transfer(&self) -> bool {
        self.held().map_or_else(|| Settings::default().file_transfer, |settings| settings.file_transfer)
    }
}

/// Keeps a file in step with what the pages show, the settings or the
/// networks joined: what changed goes into it once it has stood unchanged
/// for [`WAIT_MS`].
#[derive(Debug, Clone, PartialEq)]
pub struct Keeper<T = Settings> {
    /// What the file holds; none while that is not known, when the file is
    /// left alone.
    holds: Option<Option<T>>,
    /// What the pages showed when last looked at, and since when; with no
    /// time once writing it failed, until it changes.
    standing: Option<(T, Option<u64>)>,
}

impl<T: Clone + PartialEq> Keeper<T> {
    pub fn new(kept: &Kept<T>) -> Keeper<T> {
        let holds = match kept {
            Kept::Held(held) => Some(Some(held.as_ref().clone())),
            Kept::Nothing => Some(None),
            Kept::Unreadable => None,
        };
        Keeper { holds, standing: None }
    }

    /// What to write at `now`, given what the pages `show`: nothing while
    /// that is what the file holds, or has stood unchanged for less than
    /// [`WAIT_MS`], or what the file holds is not known.
    pub fn due(&mut self, show: T, now: u64) -> Option<T> {
        let holds = self.holds.as_ref()?;
        if holds.as_ref() == Some(&show) {
            self.standing = None;
            return None;
        }
        match &self.standing {
            Some((stood, since)) if *stood == show => since.filter(|&since| now >= since + WAIT_MS).map(|_| show),
            _ => {
                self.standing = Some((show, Some(now)));
                None
            }
        }
    }

    /// `shown` is in the file now.
    pub fn written(&mut self, shown: T) {
        self.holds = Some(Some(shown));
        self.standing = None;
    }

    /// Writing failed: what the pages show is written again once it
    /// changes.
    pub fn failed(&mut self) {
        if let Some((_, since)) = &mut self.standing {
            *since = None;
        }
    }

    /// The place the file is kept may have been made afresh, as erasing all
    /// data makes it: what the pages show is written there again.
    pub fn remade(&mut self) {
        self.holds = Some(None);
        self.standing = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{listed, slider_place};

    /// Where a zone is in [`TIME_ZONES`], by its name in the tz database.
    fn zone(tz: &str) -> usize {
        listed(tz).expect("a zone listed")
    }

    #[test]
    fn the_settings_go_round_through_their_file() {
        let state = State {
            lang: Lang::En,
            language_chosen: true,
            dark: true,
            brightness: 0.7,
            screen_off: 6,
            follow_system_zone: false,
            time_zone: zone("America/New_York"),
            system_zone: Some(SystemZone::named("Asia/Kabul").unwrap()),
            vibrate: false,
            vibration: 0.4,
            term_text: 9,
            edit_text: 11,
            edit_wrap: false,
            order: Order { by: SortBy::Kind, down: true },
            show_hidden: false,
            file_transfer: false,
            adb: false,
            wlan_on: true,
            check_signature: true,
            keep_recovery: false,
            allow_downgrade: true,
            backup: [false, true, true, true, false],
            backup_to: Place::UsbDrive,
            compress: true,
            verify: false,
            logs: [false, true, true, false],
            logs_to: 1,
            ..State::default()
        };
        let kept = Settings::read(&Settings::of(&state).text()).unwrap();
        let mut back = State::default();
        kept.apply(&mut back);
        assert_eq!(Settings::of(&back), Settings::of(&state));
        assert_eq!((back.lang, back.screen_off, back.time_zone), (Lang::En, 6, zone("America/New_York")));
        assert!(!back.follow_system_zone && back.wlan_on);
        assert!(!back.adb && !back.file_transfer, "each of the port's switches off");
        assert_eq!(back.system_zone, state.system_zone, "a zone of the system's that the pages do not list");
    }

    #[test]
    fn each_value_is_kept_as_what_it_means() {
        let system = Some(SystemZone::named("Europe/Rome").unwrap());
        let state = State { screen_off: 3, time_zone: zone("Asia/Hong_Kong"), system_zone: system, backup: [true, false, false, false, true], ..State::default() };
        let text = Settings::of(&state).text();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["screen_off"], 120, "two minutes, in seconds");
        assert_eq!(json["time_zone"], "Asia/Hong_Kong");
        assert_eq!(json["follow_system_time_zone"], true, "the system's zone is followed until one is chosen");
        assert_eq!(json["system_time_zone"], "Europe/Rome", "by the name the system gives it");
        assert_eq!(json["backup"]["parts"], serde_json::json!(["boot", "modem"]));
        assert_eq!(json["logs"]["to"], "temporary");
        assert_eq!(json["logs"]["skipped"], serde_json::json!([]), "every log is exported at first");
        assert_eq!(json["wlan"], false, "the WLAN starts off");
        assert_eq!(json["spoken"], "zh-Hans");
        assert!(json.get("language").is_none(), "no language is chosen until one is");
        let never = Settings::of(&State { screen_off: SCREEN_OFF.len() - 1, ..State::default() });
        assert_eq!(never.screen_off, 0, "a screen that stays on");
    }

    #[test]
    fn what_a_file_leaves_out_is_what_a_recovery_starts_with() {
        let kept = Settings::read(r#"{ "dark": true, "backup": { "compress": true }, "colour": "blue" }"#).unwrap();
        let mut state = State::default();
        kept.apply(&mut state);
        assert!(state.dark && state.compress);
        assert_eq!(Settings::of(&state), Settings { dark: true, backup: Backup { compress: true, ..Backup::default() }, ..Settings::default() });
        assert!(!state.language_chosen);
        let earlier = Settings::read(r#"{ "logs": { "kinds": ["kernel"], "to": "storage" } }"#).unwrap();
        let mut state = State::default();
        earlier.apply(&mut state);
        assert_eq!((state.logs, state.logs_to), ([true; 4], 1), "a file that names the logs taken leaves none out");
        assert!(Settings::read("dark = true").is_err(), "not JSON");
    }

    #[test]
    fn the_brightness_kept_is_the_light_wherever_the_slider_has_it() {
        let kept = Settings::read(r#"{ "brightness": 0.1 }"#).unwrap();
        let mut state = State::default();
        kept.apply(&mut state);
        assert_eq!(state.brightness, 0.1, "a tenth of the panel's normal maximum");
        assert_eq!(Settings::of(&state), kept, "which the file holds as it was read");
        let place = slider_place(state.brightness);
        assert!((0.49..0.5).contains(&place), "the slider shows it just short of its middle: {place}");
    }

    #[test]
    fn adb_is_on_until_its_switch_is_turned_off_and_kept_so() {
        assert!(State::default().adb && Settings::default().adb, "a recovery starts with adb on");
        assert!(Kept::Nothing.adb(), "with no settings kept");
        assert!(Kept::Unreadable.adb(), "and with none that could be read, when a computer may be the only way in");
        let earlier = Settings::read(r#"{ "file_transfer": false }"#).unwrap();
        assert!(Kept::Held(Box::new(earlier)).adb(), "a file an earlier version wrote names no adb");

        let off = Settings::of(&State { adb: false, ..State::default() });
        let json: serde_json::Value = serde_json::from_str(&off.text()).unwrap();
        assert_eq!((&json["adb"], &json["file_transfer"]), (&serde_json::json!(false), &serde_json::json!(true)), "file transfer keeps its own");
        let kept = Kept::Held(Box::new(Settings::read(&off.text()).unwrap()));
        assert!(!kept.adb(), "turned off, it is off at the next start, before the pages are up");
        let mut state = State::default();
        kept.held().unwrap().apply(&mut state);
        assert!(!state.adb && state.file_transfer, "and the switch shows it");
    }

    #[test]
    fn whether_file_transfer_is_on_is_known_before_the_pages_are_up() {
        assert_eq!(Kept::Nothing.file_transfer(), State::default().file_transfer, "with no settings kept, as the switch shows it");
        assert_eq!(Kept::Unreadable.file_transfer(), State::default().file_transfer);
        for on in [true, false] {
            let settings = Settings::of(&State { file_transfer: on, ..State::default() });
            assert_eq!(Kept::Held(Box::new(Settings::read(&settings.text()).unwrap())).file_transfer(), on);
        }
    }

    #[test]
    fn values_the_pages_cannot_show_leave_the_state_as_it_is() {
        let kept = Settings {
            language: Some("not a locale".into()),
            brightness: 17.5,
            vibration: f32::NAN,
            terminal_text: 90,
            files: Files { sort: "colour".into(), ..Files::default() },
            screen_off: 7,
            time_zone: "Mars/Olympus".into(),
            system_time_zone: Some("Mars/Olympus".into()),
            backup: Backup { parts: vec!["boot".into(), "photos".into()], to: "cloud".into(), ..Backup::default() },
            logs: Logs { skipped: vec!["recovery".into(), "tides".into()], to: "printer".into() },
            ..Settings::default()
        };
        let mut state = State::default();
        kept.apply(&mut state);
        let start = State::default();
        assert_eq!((state.brightness, state.vibration, state.term_text), (start.brightness, start.vibration, start.term_text));
        assert_eq!((state.screen_off, state.time_zone, state.backup_to, state.logs_to), (start.screen_off, start.time_zone, start.backup_to, start.logs_to));
        assert!(!state.language_chosen);
        assert_eq!(state.order, start.order);
        assert_eq!(state.system_zone, None, "a zone the recovery carries no rules for");
        assert_eq!(state.backup, [true, false, false, false, false], "a part this version has not is left out");
        assert_eq!(state.logs, [false, true, true, true], "a log this version has not is not one to leave out");
    }

    #[test]
    fn changed_settings_are_written_once_they_have_stood_for_a_moment() {
        let mut keeper = Keeper::new(&Kept::Held(Box::default()));
        assert_eq!(keeper.due(Settings::default(), 0), None, "what the file holds is not written again");
        let dark = Settings { dark: true, ..Settings::default() };
        assert_eq!(keeper.due(dark.clone(), 1_000), None);
        let dim = Settings { brightness: 0.5, ..dark.clone() };
        assert_eq!(keeper.due(dim.clone(), 2_500), None, "a change waits again");
        assert_eq!(keeper.due(dim.clone(), 4_000), None);
        assert_eq!(keeper.due(dim.clone(), 4_500), Some(dim.clone()), "having stood for the wait since the last change");
        keeper.written(dim.clone());
        assert_eq!(keeper.due(dim.clone(), 9_000), None, "and once");
        assert_eq!(keeper.due(Settings::default(), 9_000), None, "going back starts another wait");
        assert_eq!(keeper.due(Settings::default(), 11_000), Some(Settings::default()));
    }

    #[test]
    fn settings_that_failed_to_be_written_wait_for_the_next_change() {
        let mut keeper = Keeper::new(&Kept::Nothing);
        let dark = Settings { dark: true, ..Settings::default() };
        keeper.due(dark.clone(), 0);
        assert_eq!(keeper.due(dark.clone(), 2_000), Some(dark.clone()), "an empty file takes what the pages show");
        keeper.failed();
        assert_eq!(keeper.due(dark.clone(), 60_000), None, "not tried at every look");
        let light = Settings::default();
        keeper.due(light.clone(), 61_000);
        assert_eq!(keeper.due(light.clone(), 63_000), Some(light));
    }

    #[test]
    fn a_file_that_could_not_be_read_is_left_alone_until_its_place_is_made_afresh() {
        let mut keeper = Keeper::new(&Kept::Unreadable);
        let dark = Settings { dark: true, ..Settings::default() };
        keeper.due(dark.clone(), 0);
        assert_eq!(keeper.due(dark.clone(), 10_000), None);
        keeper.remade();
        keeper.due(dark.clone(), 10_000);
        assert_eq!(keeper.due(dark.clone(), 12_000), Some(dark.clone()));
        keeper.written(dark.clone());
        keeper.remade();
        keeper.due(dark.clone(), 20_000);
        assert_eq!(keeper.due(dark.clone(), 22_000), Some(dark), "erasing takes the file with it, so it is written again");
    }}
