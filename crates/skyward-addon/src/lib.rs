//! Modules the phone's owner puts beside Skyward: what each says of itself,
//! whether Skyward may run it, and what it offers.
//!
//! A module is a folder holding a `main.json` and whatever it runs from. The
//! folder's name is the module's own name, and its `main.json` says the same
//! name back, so that what the page lists and what the folder is are never
//! two different things. Nothing here runs a module: what this says is what
//! the page shows and what the sandbox is told to start.

use serde::Deserialize;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Where modules sit below the shared storage: `<storage>/Skyward/module`,
/// each module a folder of its own in it. `<storage>/Skyward/backups` holds
/// the backups and no module at all.
pub const FOLDER: &str = "Skyward/module";

/// Where the modules sit on the phone: the shared storage's root, and the
/// folder under it.
pub const AT: &str = "/data/media/0/Skyward/module";

/// Where the modules the image itself carries sit: in the recovery's own
/// read-only filesystem, always there, and not the owner's to take away or
/// to put anything in the place of.
pub const BUILT_IN: &str = "/system/skyward/module";

/// The file each module's folder carries, saying what the module is.
pub const MANIFEST: &str = "main.json";

/// The interface this build of Skyward offers. A module written against
/// another number is listed but not run: the owner may run it anyway, told
/// at the page what may break, and that word is remembered with the module.
pub const API_VERSION: u32 = 1;

/// Where a module leaves the picture it wants the page to show, in its own
/// folder: what Skyward reads once the module has ended, if it is there.
pub const PICTURE: &str = "out/screen.png";

/// How much of the phone a module is given to read and to write, as its
/// `main.json` says.
///
/// Nothing of the phone is in reach of a module but what this allows: its
/// own folder and a memory of its own for temporary files are always its
/// own to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// The shared storage, to read and not to write: what a module that only
    /// looks at the phone's files needs, and the word a module saying
    /// nothing of its own is given.
    #[default]
    Readonly,
    /// The shared storage, to read and to write; the rest of the phone stays
    /// out of reach.
    Data,
    /// Every partition of the phone, to read and to write: for a module that
    /// changes the system rather than looks at it.
    Full,
}

/// One thing a module lets the owner set on its own page, as its
/// `main.json` says. The page shows `label`, keeps what is typed under
/// `key`, and gives it to the module when it is run. A module that says
/// nothing here has no settings page.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConfigField {
    /// The name the value is kept and passed under.
    pub key: String,
    /// What the page shows above the value.
    pub label: String,
    /// What the value is until the owner puts one there.
    #[serde(default)]
    pub default: String,
}

/// What a module says of itself, read from its `main.json`.
///
/// The names are the module's own: `id` is what Skyward calls it when it
/// reports what it did, and the folder it sits in. `capabilities` names what
/// the module offers, in the module's own words: Skyward runs every module
/// the same way and asks nothing in particular of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    /// The module's name among modules, and the name of its folder.
    pub id: String,
    /// What the page shows above it.
    pub name: String,
    /// What the page says under the name, in the module's own words.
    #[serde(default)]
    pub description: String,
    /// The module's own version, shown as written.
    #[serde(default)]
    pub version: String,
    /// The interface the module is written against.
    pub api_version: u32,
    /// What the module offers, in the words Skyward knows.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// The settings the owner may change for this module.
    #[serde(default)]
    pub config: Vec<ConfigField>,
    /// How much of the phone it is given to read and to write.
    #[serde(default)]
    pub access: Access,
    /// What Skyward runs, as a path inside the module's folder.
    pub entry: String,
    /// Who wrote it, as the module says: Skyward repeats the name as given.
    #[serde(default)]
    pub author: String,
    /// The terms it is given under, as the module says.
    #[serde(default)]
    pub license: String,
}

impl Manifest {
    /// Whether the module says it offers `capability`.
    pub fn offers(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|offered| offered == capability)
    }
}

/// How far a folder found under the modules' root got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Written for this build's interface, and saying where to start.
    Ready,
    /// Written for another interface. The owner may still have it run.
    OtherApi(u32),
    /// Not a module Skyward can run, and why, in words for the page.
    Broken(String),
}

/// A folder found under the modules' root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The folder itself.
    pub at: PathBuf,
    /// What the module said of itself, where it said anything readable.
    pub manifest: Option<Manifest>,
    /// How far it got.
    pub state: State,
    /// Whether the image carries it rather than the phone's owner: what it
    /// is given to reach is the same either way, and it cannot be taken
    /// away.
    pub builtin: bool,
}

impl Found {
    /// The module's name, where the folder or its manifest gave one.
    pub fn name(&self) -> &str {
        if let Some(manifest) = &self.manifest {
            return &manifest.id;
        }
        self.at.file_name().and_then(|name| name.to_str()).unwrap_or_default()
    }

    /// What it calls itself, or the name of its folder where it says
    /// nothing of its own.
    pub fn title(&self) -> String {
        self.manifest.as_ref().map_or_else(|| self.name().to_string(), |m| m.name.clone())
    }

    /// Whether Skyward may run it now, `allowed` being the owner's word for
    /// modules written against another interface.
    pub fn runnable(&self, allowed: bool) -> bool {
        match self.state {
            State::Ready => true,
            State::OtherApi(_) => allowed,
            State::Broken(_) => false,
        }
    }

    /// Why it is not ready, where the page has something to say about it.
    pub fn why(&self) -> Option<String> {
        match &self.state {
            State::Ready => None,
            State::OtherApi(api) => Some(format!("written for interface {api}, and this build offers {API_VERSION}")),
            State::Broken(why) => Some(why.clone()),
        }
    }
}

/// Every module the phone has, the image's own first: those it carries,
/// then those the owner put beside the recovery, each in name order. A
/// module beside the recovery wearing the name of one the image carries is
/// passed over, since the image's is the one that would run.
pub fn all() -> Vec<Found> {
    let mut found = scan(Path::new(BUILT_IN), true);
    let mut kept = scan(Path::new(AT), false);
    kept.retain(|outside| !found.iter().any(|inside| inside.name() == outside.name()));
    found.extend(kept);
    found
}

/// Every module folder under `root`, in name order, `builtin` being whether
/// the image carries them. A folder without a `main.json` is not a module
/// and is passed over in silence; one with a `main.json` that cannot be used
/// is reported, so that a module put in wrongly is said to be rather than
/// hidden. Files and links are passed over: a package not yet unpacked is
/// the installer's business, and a link leads out of the root Skyward means
/// to read.
pub fn scan(root: &Path, builtin: bool) -> Vec<Found> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut folders: Vec<PathBuf> = entries.filter_map(|entry| entry.ok()).map(|entry| entry.path()).collect();
    folders.sort();
    folders
        .into_iter()
        .filter(|at| at.is_dir() && !at.is_symlink())
        .filter(|at| at.join(MANIFEST).is_file())
        .map(|at| read(at, builtin))
        .collect()
}

/// What the folder at `at` holds, read and checked, as a module the image
/// does not carry: a package being looked at before it is put beside the
/// recovery is the owner's.
pub fn inspect(at: &Path) -> Found {
    read(at.to_path_buf(), false)
}

fn read(at: PathBuf, builtin: bool) -> Found {
    let text = match fs::read_to_string(at.join(MANIFEST)) {
        Ok(text) => text,
        Err(e) => return broken(at, format!("{MANIFEST} cannot be read: {e}"), builtin),
    };
    let manifest: Manifest = match serde_json::from_str(&text) {
        Ok(manifest) => manifest,
        Err(e) => return broken(at, format!("{MANIFEST} is not what a manifest is: {e}"), builtin),
    };
    let state = checked(&at, &manifest);
    Found { at, manifest: Some(manifest), state, builtin }
}

/// How far a manifest that parsed gets, the folder it was found in being
/// what a manifest's own claims are held against.
fn checked(at: &Path, manifest: &Manifest) -> State {
    if !nameable(&manifest.id) {
        return State::Broken(
            "its name is not one a folder can be called: letters, digits, dots, dashes and underscores only".into(),
        );
    }
    let folder = at.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if folder != manifest.id {
        return State::Broken(format!("its folder is called {folder} and it calls itself {}", manifest.id));
    }
    if !inside(&manifest.entry) {
        return State::Broken(format!("what it starts, {:?}, is not a path inside its folder", manifest.entry));
    }
    if !at.join(&manifest.entry).is_file() {
        return State::Broken(format!("what it starts, {:?}, is not in its folder", manifest.entry));
    }
    if manifest.api_version == API_VERSION {
        State::Ready
    } else {
        State::OtherApi(manifest.api_version)
    }
}

fn broken(at: PathBuf, why: String, builtin: bool) -> Found {
    Found { at, manifest: None, state: State::Broken(why), builtin }
}

/// Whether `id` can be a folder's name: no separators, nothing that leads
/// out of the folder it names, and not hidden.
fn nameable(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && !id.contains("..")
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Whether `entry` names something inside the folder, and not the folder it
/// sits in or anything above it.
fn inside(entry: &str) -> bool {
    !entry.is_empty()
        && Path::new(entry)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder(root: &Path, id: &str, manifest: &str) -> PathBuf {
        let at = root.join(id);
        fs::create_dir_all(&at).unwrap();
        fs::write(at.join(MANIFEST), manifest).unwrap();
        fs::write(at.join("run.sh"), "#!/bin/sh\n").unwrap();
        at
    }

    fn one(root: &Path) -> Found {
        let mut found = scan(root, false);
        assert_eq!(found.len(), 1, "one module was put down");
        found.remove(0)
    }

    #[test]
    fn a_folder_that_says_what_it_is_and_where_to_start_is_ready() {
        let root = tempfile::tempdir().unwrap();
        folder(
            root.path(),
            "clock",
            r#"{"id":"clock","name":"Clock","api_version":1,"entry":"run.sh","capabilities":["download"]}"#,
        );
        let found = one(root.path());
        assert_eq!(found.state, State::Ready);
        assert_eq!(found.name(), "clock");
        assert!(found.runnable(false), "ready needs no one's word");
        let manifest = found.manifest.expect("it said what it is");
        assert_eq!(manifest.name, "Clock");
        assert!(manifest.offers("download"));
        assert!(!manifest.offers("render.audio"));
        assert_eq!(manifest.access, Access::Readonly, "a module that says nothing of its own writes nothing");
    }

    #[test]
    fn a_folder_named_other_than_its_manifest_is_not_run() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"timer","name":"Clock","api_version":1,"entry":"run.sh"}"#);
        let found = one(root.path());
        assert!(matches!(found.state, State::Broken(_)), "the two names disagree");
        assert!(!found.runnable(true), "not even the owner's word runs it");
        assert!(found.why().unwrap().contains("timer"), "it says who it calls itself");
    }

    #[test]
    fn what_it_starts_cannot_climb_out_of_its_folder() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":1,"entry":"../../run.sh"}"#);
        assert!(matches!(one(root.path()).state, State::Broken(_)), "a path above the folder is not in it");

        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":1,"entry":"/system/bin/sh"}"#);
        assert!(matches!(one(root.path()).state, State::Broken(_)), "and neither is one from the root");
    }

    #[test]
    fn a_name_a_folder_cannot_be_called_is_not_run() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clo ck","name":"Clock","api_version":1,"entry":"run.sh"}"#);
        assert!(matches!(one(root.path()).state, State::Broken(_)), "a space is not a folder's name");
    }

    #[test]
    fn a_module_written_for_another_interface_waits_for_the_owners_word() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":7,"entry":"run.sh"}"#);
        let found = one(root.path());
        assert_eq!(found.state, State::OtherApi(7));
        assert!(!found.runnable(false), "another interface is not run by itself");
        assert!(found.runnable(true), "the owner may still have it run");
        assert!(found.why().unwrap().contains('7'), "the page can say which interface it wants");
    }

    #[test]
    fn a_module_says_what_can_be_set_on_its_page() {
        let json = r#"{"id":"download","name":"Link downloader","api_version":1,"entry":"download","config":[{"key":"url","label":"Address","default":""}]}"#;
        let manifest: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.config.len(), 1);
        assert_eq!(manifest.config[0].key, "url");
        assert_eq!(manifest.config[0].label, "Address");
        assert_eq!(manifest.config[0].default, "");
        let without: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","api_version":1,"entry":"x"}"#).unwrap();
        assert!(without.config.is_empty(), "a module that says nothing has no settings");
    }

    #[test]
    fn a_folder_without_a_manifest_is_not_a_module() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("somewhere")).unwrap();
        fs::write(root.path().join("package.zip"), "PK").unwrap();
        assert!(scan(root.path(), false).is_empty(), "nothing there says it is a module");
    }

    #[test]
    fn a_manifest_that_does_not_parse_says_so_rather_than_vanishing() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", "{ not json");
        let found = one(root.path());
        assert_eq!(found.name(), "clock", "the folder still names it");
        assert!(matches!(found.state, State::Broken(_)));
        assert!(found.manifest.is_none(), "nothing readable came of it");
    }

    #[test]
    fn what_a_module_may_reach_is_the_word_it_gives_or_none_of_it() {
        let root = tempfile::tempdir().unwrap();
        folder(
            root.path(),
            "clock",
            r#"{"id":"clock","name":"Clock","api_version":1,"entry":"run.sh","access":"data"}"#,
        );
        assert_eq!(one(root.path()).manifest.unwrap().access, Access::Data, "the shared storage, to write too");

        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":1,"entry":"run.sh","access":"everything"}"#);
        assert!(one(root.path()).manifest.is_none(), "a word Skyward does not know is not a grant");
    }

    #[test]
    fn what_it_starts_must_be_there() {
        let root = tempfile::tempdir().unwrap();
        let at = folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":1,"entry":"missing"}"#);
        assert!(at.join("run.sh").is_file());
        assert!(matches!(one(root.path()).state, State::Broken(_)), "it names what is not in the folder");
    }
}
