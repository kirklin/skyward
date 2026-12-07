//! The settings the pages keep from one start of the recovery to the next:
//! the Settings page's, the install page's options, what a backup takes and
//! where it goes, and which logs are exported where. They are kept as TOML,
//! each value as what it means, a language as its locale, a time in seconds,
//! a time zone by its name in the tz database, a part or a place by its
//! name, so a later version that lists them otherwise reads them the same.
//! The file is the recovery's configuration, and is meant to be written by
//! hand as well as by the pages: what the pages change, they write back. It
//! holds, too, what is typed at a screen lock and at a network, so that a
//! start opens the phone's own files and joins that network again without
//! asking; that is the one part of it worth keeping to oneself.

use crate::app::{Place, State, SystemZone, SCREEN_OFF, TIME_ZONES};
use crate::Lang;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use skyward_net::supplicant::Security;

/// How long settings stand unchanged before they are written, so a slider
/// dragged across the page is written once, after the hand stops.
pub const WAIT_MS: u64 = 2000;

/// What the file opens with: what it is, and that it may be written by hand.
/// The pages write it whole, so a line written by hand beside these is kept
/// until a page changes something.
const OPENS: &str = "\
# Skyward's configuration: what the recovery does, kept between starts and
# read at each one. Write any of it by hand; the pages write back what they
# change. A value left out is the one a recovery starts with.
#
# It holds what is typed at a screen lock and at a network, and a start then
# opens the phone's own files and joins the network without asking: keep the
# file to yourself. Keep neither by setting keep = false under [secrets].

";

/// The parts a backup takes, by name, in the order of the backup page.
const PARTS: [&str; 5] = ["boot", "system", "data", "media", "modem"];
/// Where a backup goes, by name.
const STORAGE: &str = "storage";
const USB_DRIVE: &str = "usb_drive";
/// The logs exported, and where they go, by name, in the order of the page
/// that exports them.
const LOGS: [&str; 2] = ["recovery", "kernel"];
const LOG_PLACES: [&str; 2] = ["temporary", "storage"];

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spoken: Option<String>,
    pub dark: bool,
    /// The brightness slider's place, from 0 at its left end to 1.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_time_zone: Option<String>,
    pub vibrate: bool,
    /// The vibration slider's place, from 0 at its left end to 1.
    pub vibration: f32,
    /// A computer connected over USB is offered internal storage.
    pub file_transfer: bool,
    pub wlan: Wlan,
    /// Modules the owner turned off: the ids are the folders' names.
    pub addons: Addons,
    pub install: Install,
    pub backup: Backup,
    pub logs: Logs,
    /// What is typed at a screen lock and at a network, the one part of the
    /// file worth keeping to oneself.
    pub secrets: Secrets,
}

/// Modules the owner turned off. Ones not named here are on.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Addons {
    /// The ids of modules that are off.
    pub off: Vec<String>,
    /// What the owner set, by module id and then by the setting's name.
    #[serde(default)]
    pub values: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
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
    /// The logs: recovery and kernel.
    pub kinds: Vec<String>,
    /// Where they go: temporary, or storage.
    pub to: String,
}

/// How the WLAN is left: on, it comes up with each start of the pages, and
/// joins the network it last joined once a scan finds it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wlan {
    pub on: bool,
}

/// What is typed at a screen lock and at a network, kept so that a start
/// opens the phone's own files, and joins that network, without asking. A
/// network's protection is named as a backup's parts are, by what it is:
/// `open`, `psk`, `sae` or `psk_sae`, and the two the recovery does not
/// join, `wep` and `enterprise`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets {
    /// What is typed at a screen lock and at a network is kept, to be used
    /// at a start after; taken away, neither is kept nor kept used, and what
    /// the file held of them goes with the next write.
    pub keep: bool,
    /// The code that opens the own files of the user it names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential: Option<Credential>,
    /// The networks joined, the one joined last at the end.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub networks: Vec<Saved>,
}

impl Default for Secrets {
    /// The secrets a recovery starts with: kept, and none of them yet. It is
    /// written here rather than taken from [`Settings`], which takes them
    /// from the state, which starts with these.
    fn default() -> Self {
        Secrets { keep: true, credential: None, networks: Vec::new() }
    }
}

/// What is typed at a screen lock, and the user whose own files it opens.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Credential {
    pub user: u32,
    pub code: String,
}

/// A network joined, and what was typed to join it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    /// The network's name as the bytes the supplicant joins it by, in hex: a
    /// name is not always text.
    #[serde(with = "hexed")]
    pub ssid: Vec<u8>,
    /// Its name to show.
    pub name: String,
    /// How it is protected, by the name [`security_name`] gives it.
    pub security: String,
    pub password: String,
}

impl std::fmt::Debug for Credential {
    /// What is printed leaves the code out: it is what opens the phone.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Credential {{ user: {}, code: {} characters }}", self.user, self.code.chars().count())
    }
}

impl std::fmt::Debug for Saved {
    /// What is printed leaves the password out.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Saved {{ ssid: {}, name: {:?}, security: {:?}, password: {} characters }}",
            hex::encode(&self.ssid),
            self.name,
            self.security,
            self.password.chars().count()
        )
    }
}

/// A network's bytes in the file as hex, which holds all of them.
mod hexed {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        hex::decode(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// How a network is protected, by the name the file gives it.
pub fn security_name(security: Security) -> &'static str {
    match security {
        Security::Open => "open",
        Security::Owe => "owe",
        Security::Psk => "psk",
        Security::Sae => "sae",
        Security::PskSae => "psk_sae",
        Security::Wep => "wep",
        Security::Enterprise => "enterprise",
    }
}

/// The protection the file names `name` is, where the recovery joins a
/// network protected so.
pub fn security_named(name: &str) -> Option<Security> {
    let joinable = [Security::Open, Security::Owe, Security::Psk, Security::Sae, Security::PskSae];
    joinable.into_iter().find(|security| security_name(*security) == name)
}

impl Secrets {
    /// Those of the secrets this version can use, where they are kept at
    /// all: a code where one could open a screen lock, and the networks the
    /// recovery joins. Any other is left out, as a value the pages cannot
    /// show is left out of the state.
    fn known(&self) -> Secrets {
        if !self.keep {
            return Secrets { keep: false, ..Secrets::default() };
        }
        let credential = self.credential.clone().filter(|credential| !credential.code.is_empty());
        let joinable = |network: &&Saved| !network.ssid.is_empty() && security_named(&network.security).is_some();
        Secrets { keep: true, credential, networks: self.networks.iter().filter(joinable).cloned().collect() }
    }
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
            file_transfer: state.file_transfer,
            wlan: Wlan { on: state.wlan_on },
            addons: Addons { off: state.addons_off.iter().cloned().collect(), values: state.addons_values.clone() },
            install: Install { check_signature: state.check_signature, keep_recovery: state.keep_recovery },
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
            logs: Logs { kinds: names(&state.logs, &LOGS), to: LOG_PLACES[state.logs_to].to_string() },
            secrets: state.secrets.clone(),
        }
    }

    /// Read settings as [`Settings::text`] writes them.
    pub fn read(text: &str) -> Result<Settings> {
        toml::from_str(text).context("read the settings")
    }

    /// The settings as their file holds them, under what the file says of
    /// itself.
    pub fn text(&self) -> String {
        let settings = toml::to_string(self).expect("settings always make TOML");
        format!("{OPENS}{}\n", settings.trim_end())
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
        state.file_transfer = self.file_transfer;
        state.wlan_on = self.wlan.on;
        state.addons_off = self.addons.off.iter().cloned().collect();
        state.addons_values = self.addons.values.clone();
        state.check_signature = self.install.check_signature;
        state.keep_recovery = self.install.keep_recovery;
        state.backup = picked(&self.backup.parts, &PARTS);
        match self.backup.to.as_str() {
            STORAGE => state.backup_to = Place::Storage,
            USB_DRIVE => state.backup_to = Place::UsbDrive,
            _ => {}
        }
        state.compress = self.backup.compress;
        state.verify = self.backup.verify;
        state.logs = picked(&self.logs.kinds, &LOGS);
        if let Some(at) = LOG_PLACES.iter().position(|place| *place == self.logs.to) {
            state.logs_to = at;
        }
        state.secrets = self.secrets.known();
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

/// What the settings file held as the recovery started.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept {
    Settings(Box<Settings>),
    /// No settings: no file, or one that does not read as settings.
    Nothing,
    /// Where the file is could not be read; it is left alone this time.
    Unreadable,
}

impl Kept {
    /// The settings the file held, if it held any.
    pub fn settings(&self) -> Option<&Settings> {
        match self {
            Kept::Settings(settings) => Some(settings),
            Kept::Nothing | Kept::Unreadable => None,
        }
    }
}

/// Keeps the settings file in step with the settings the pages show:
/// what changed goes into it once it has stood unchanged for [`WAIT_MS`].
#[derive(Debug, Clone, PartialEq)]
pub struct Keeper {
    /// What the file holds; none while that is not known, when the file is
    /// left alone.
    holds: Option<Option<Settings>>,
    /// The settings the pages showed when last looked at, and since when;
    /// with no time once writing them failed, until they change.
    standing: Option<(Settings, Option<u64>)>,
}

impl Keeper {
    pub fn new(kept: &Kept) -> Keeper {
        let holds = match kept {
            Kept::Settings(settings) => Some(Some(settings.as_ref().clone())),
            Kept::Nothing => Some(None),
            Kept::Unreadable => None,
        };
        Keeper { holds, standing: None }
    }

    /// The settings to write at `now`, given those the pages `show`: none
    /// while they are what the file holds, or have stood unchanged for less
    /// than [`WAIT_MS`], or what the file holds is not known.
    pub fn due(&mut self, show: Settings, now: u64) -> Option<Settings> {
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

    /// `settings` are in the file now.
    pub fn written(&mut self, settings: Settings) {
        self.holds = Some(Some(settings));
        self.standing = None;
    }

    /// Writing the settings failed: they are written again once they change.
    pub fn failed(&mut self) {
        if let Some((_, since)) = &mut self.standing {
            *since = None;
        }
    }

    /// The place the file is kept may have been made afresh, as erasing all
    /// data makes it: the settings the pages show are written there again.
    pub fn remade(&mut self) {
        self.holds = Some(None);
        self.standing = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::listed;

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
            file_transfer: false,
            check_signature: true,
            keep_recovery: false,
            backup: [false, true, true, true, false],
            backup_to: Place::UsbDrive,
            compress: true,
            verify: false,
            logs: [false, true],
            logs_to: 1,
            ..State::default()
        };
        let kept = Settings::read(&Settings::of(&state).text()).unwrap();
        let mut back = State::default();
        kept.apply(&mut back);
        assert_eq!(Settings::of(&back), Settings::of(&state));
        assert_eq!((back.lang, back.screen_off, back.time_zone), (Lang::En, 6, zone("America/New_York")));
        assert!(!back.follow_system_zone);
        assert_eq!(back.system_zone, state.system_zone, "a zone of the system's that the pages do not list");
    }

    #[test]
    fn each_value_is_kept_as_what_it_means() {
        let system = Some(SystemZone::named("Europe/Rome").unwrap());
        let state = State { screen_off: 3, time_zone: zone("Asia/Hong_Kong"), system_zone: system, backup: [true, false, false, false, true], ..State::default() };
        let text = Settings::of(&state).text();
        let kept: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(kept["screen_off"].as_integer(), Some(120), "two minutes, in seconds");
        assert_eq!(kept["time_zone"].as_str(), Some("Asia/Hong_Kong"));
        assert_eq!(kept["follow_system_time_zone"].as_bool(), Some(true), "the system's zone is followed until one is chosen");
        assert_eq!(kept["system_time_zone"].as_str(), Some("Europe/Rome"), "by the name the system gives it");
        let parts: Vec<&str> = kept["backup"]["parts"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(parts, ["boot", "modem"]);
        assert_eq!(kept["logs"]["to"].as_str(), Some("temporary"));
        assert_eq!(kept["spoken"].as_str(), Some("zh-Hans"));
        assert!(kept.get("language").is_none(), "no language is chosen until one is");
        let never = Settings::of(&State { screen_off: SCREEN_OFF.len() - 1, ..State::default() });
        assert_eq!(never.screen_off, 0, "a screen that stays on");
    }

    #[test]
    fn what_a_file_leaves_out_is_what_a_recovery_starts_with() {
        let kept = Settings::read("dark = true\ncolour = \"blue\"\n\n[backup]\ncompress = true\n").unwrap();
        let mut state = State::default();
        kept.apply(&mut state);
        assert!(state.dark && state.compress);
        assert_eq!(Settings::of(&state), Settings { dark: true, backup: Backup { compress: true, ..Backup::default() }, ..Settings::default() });
        assert!(!state.language_chosen);
        assert!(Settings::read(r#"{ "dark": true }"#).is_err(), "not TOML");
    }

    #[test]
    fn values_the_pages_cannot_show_leave_the_state_as_it_is() {
        let kept = Settings {
            language: Some("not a locale".into()),
            brightness: 17.5,
            vibration: f32::NAN,
            screen_off: 7,
            time_zone: "Mars/Olympus".into(),
            system_time_zone: Some("Mars/Olympus".into()),
            backup: Backup { parts: vec!["boot".into(), "photos".into()], to: "cloud".into(), ..Backup::default() },
            logs: Logs { kinds: vec!["kernel".into()], to: "printer".into() },
            ..Settings::default()
        };
        let mut state = State::default();
        kept.apply(&mut state);
        let start = State::default();
        assert_eq!((state.brightness, state.vibration), (start.brightness, start.vibration));
        assert_eq!((state.screen_off, state.time_zone, state.backup_to, state.logs_to), (start.screen_off, start.time_zone, start.backup_to, start.logs_to));
        assert!(!state.language_chosen);
        assert_eq!(state.system_zone, None, "a zone the recovery carries no rules for");
        assert_eq!(state.backup, [true, false, false, false, false], "a part this version has not is left out");
        assert_eq!(state.logs, [false, true]);
    }

    #[test]
    fn a_modules_settings_come_back_from_the_file() {
        let mut state = State::default();
        state.addons_values.insert("download".into(), [("url".to_string(), "https://example.com/x.zip".to_string())].into_iter().collect());
        let text = Settings::of(&state).text();
        let back = Settings::read(&text).unwrap();
        let mut restored = State::default();
        back.apply(&mut restored);
        assert_eq!(restored.addons_values, state.addons_values, "what was typed on the module's page comes back");
        assert!(!restored.addons_values.contains_key("view"), "a module with no setting stays out of the file");
    }

    #[test]
    fn changed_settings_are_written_once_they_have_stood_for_a_moment() {
        let mut keeper = Keeper::new(&Kept::Settings(Box::default()));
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
    fn a_module_turned_off_stays_off_through_the_file() {
        let mut state = State::default();
        state.addons_off.insert("download".to_string());
        state.addons_off.insert("view".to_string());
        let text = Settings::of(&state).text();
        let back = Settings::read(&text).unwrap();
        let mut restored = State::default();
        back.apply(&mut restored);
        assert_eq!(restored.addons_off, state.addons_off, "the switches come back from the file");
        assert!(restored.addons_off.contains("download"));
        assert!(restored.addons_off.contains("view"));
        // A module not named in the file is on.
        assert!(!restored.addons_off.contains("other"));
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
    }

    #[test]
    fn what_opens_the_phone_and_joins_its_networks_is_kept_with_the_rest() {
        let mut state = State { wlan_on: true, ..State::default() };
        state.secrets = Secrets {
            keep: true,
            credential: Some(Credential { user: 0, code: "1234".into() }),
            networks: vec![Saved {
                ssid: b"Skyward".to_vec(),
                name: "Skyward".into(),
                security: "psk".into(),
                password: "secret12".into(),
            }],
        };
        let text = Settings::of(&state).text();
        let kept = Settings::read(&text).unwrap();
        let mut back = State::default();
        kept.apply(&mut back);
        assert_eq!(back.secrets, state.secrets);
        assert!(back.wlan_on, "the WLAN left on comes up again");
        let toml: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(toml["secrets"]["credential"]["code"].as_str(), Some("1234"));
        assert_eq!(toml["secrets"]["networks"][0]["ssid"].as_str(), Some("536b7977617264"), "a name as the bytes it is joined by, in hex");
        assert_eq!(toml["secrets"]["networks"][0]["security"].as_str(), Some("psk"));
        let printed = format!("{:?}", back.secrets);
        assert!(!printed.contains("1234") && !printed.contains("secret12"), "what is printed leaves both out: {printed}");
    }

    #[test]
    fn a_network_the_recovery_does_not_join_is_left_out_and_a_code_kept() {
        let text = "[secrets]\ncredential = { user = 0, code = \"1234\" }\n\n[[secrets.networks]]\nssid = \"00\"\nname = \"odd\"\nsecurity = \"wep\"\npassword = \"\"\n";
        let mut state = State::default();
        Settings::read(text).unwrap().apply(&mut state);
        assert!(state.secrets.networks.is_empty(), "a network protected as the recovery joins none is left out");
        assert_eq!(state.secrets.credential.as_ref().map(|held| held.code.as_str()), Some("1234"), "a code for a lock the recovery does answer stays");
    }

    #[test]
    fn secrets_left_unkept_are_neither_used_nor_written_back() {
        let text = "[secrets]\nkeep = false\ncredential = { user = 0, code = \"1234\" }\n\n[[secrets.networks]]\nssid = \"00\"\nname = \"odd\"\nsecurity = \"open\"\npassword = \"\"\n";
        let kept = Settings::read(text).unwrap();
        let mut state = State::default();
        kept.apply(&mut state);
        assert!(!state.secrets.keep, "the file says they are not kept");
        assert!(state.secrets.credential.is_none() && state.secrets.networks.is_empty(), "so neither is used");
        let written = Settings::of(&state).text();
        let toml: toml::Value = toml::from_str(&written).unwrap();
        assert_eq!(toml["secrets"]["keep"].as_bool(), Some(false), "and the file says so still");
        assert!(toml["secrets"].get("credential").is_none() && toml["secrets"].get("networks").is_none(), "with nothing kept in it");
    }
}
