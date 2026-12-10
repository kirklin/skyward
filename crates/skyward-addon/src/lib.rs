//! Modules the phone's owner puts beside Skyward: what each says of itself,
//! whether Skyward may run it, and what it offers.
//!
//! A module is a folder holding a `main.json` and whatever it runs from. The
//! folder's name is the module's own name, and its `main.json` says the same
//! name back, so that what the page lists and what the folder is are never
//! two different things. Nothing here runs a module: what this says is what
//! the page shows and what the sandbox is told to start.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub mod wire;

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

/// The most of a manifest Skyward reads. A file claiming more than this is
/// not a module, and no import reads past it either.
pub const MANIFEST_CAP: u64 = 256 * 1024;

/// The interface this build of Skyward offers. A module written against
/// another number is listed but not run: it would wait for words that never
/// come, so it is refused with the reason rather than left hanging.
///
/// Two is the socket: what a module says and what it is told travel as
/// messages over one file descriptor, and the frames it draws go into a
/// buffer both sides share. One was a folder of files the page appended to,
/// which could say nothing back and could not tell a message from a line of
/// its own writing.
pub const API_VERSION: u32 = 2;

/// Where a module leaves the one picture it wants shown once it has ended,
/// in its own folder: read when it is there, and shown in place of what the
/// page held. A module that draws while it runs sends frames instead.
pub const PICTURE: &str = "out/screen.png";

/// Where Skyward keeps what one module alone may read and write: a folder
/// per module under this, and no module given another's. It is there
/// whatever a module was given of the rest of the phone, and it is where a
/// module keeps what is its own rather than what the owner may look at.
pub const PRIVATE: &str = "/run/skyward/private";

/// The environment variable holding the folder a module alone may write:
/// [`PRIVATE`] with the module's own name under it.
pub const PRIVATE_ENV: &str = "SKY_PRIVATE";

/// Where the frames a module draws are held while it runs: one buffer of
/// three frames for each module, in memory and never on the storage, so that
/// a module redrawing often neither wears the flash nor waits for a file.
/// Both sides reach it by the descriptor Skyward passes, not by this path.
pub const FRAMES: &str = "/run/skyward/frames";

/// One service of Skyward's own that a module asks for, as its `main.json`
/// says: the service's name, and the version of it the module was written
/// against.
///
/// A service is Skyward's to provide and not another module's: naming one
/// here is asking, and the answer says whether this build has it. A module
/// that asks for a service it never named is refused, so a module written
/// before services existed reaches none of them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Service {
    /// The service's name, such as `host.paths`.
    pub id: String,
    /// The version of it the module was written against.
    #[serde(default = "first_version")]
    pub version: u32,
}

/// The version a service is taken to be when a manifest names none.
fn first_version() -> u32 {
    1
}

/// A version as a manifest writes it: `1`, `1.2` or `1.2.3`. Anything after
/// the numbers is read as a word and not as a part of the version, so that
/// `1.2.0-beta` is the version `1.2.0`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    parts: [u32; 3],
}

impl Version {
    /// What `text` says, where it says a version at all.
    pub fn parse(text: &str) -> Option<Self> {
        let written = text.trim();
        let written = written.strip_prefix('v').unwrap_or(written);
        let end = written.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(written.len());
        let numbers = &written[..end];
        if numbers.is_empty() {
            return None;
        }
        let mut parts = [0u32; 3];
        for (at, piece) in numbers.split('.').enumerate() {
            if at == parts.len() || piece.is_empty() {
                return None;
            }
            parts[at] = piece.parse().ok()?;
        }
        Some(Self { parts })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let last = self.parts.iter().rposition(|part| *part != 0).unwrap_or(0);
        for (i, part) in self.parts[..=last].iter().enumerate() {
            if i > 0 {
                out.write_str(".")?;
            }
            write!(out, "{part}")?;
        }
        Ok(())
    }
}

/// A module this one needs before it can run, and the least version of it
/// that will do: written `other` for any version at all, `other@1.2` for
/// that version or a later one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    /// The name of the module needed.
    pub id: String,
    /// The least version of it that will do, where the manifest names one.
    pub at_least: Option<Version>,
}

impl Requirement {
    /// What one entry of a `depends` list asks for.
    pub fn parse(entry: &str) -> Self {
        let entry = entry.trim();
        let Some((id, asked)) = entry.split_once('@') else {
            return Self { id: entry.to_string(), at_least: None };
        };
        let asked = asked.trim().trim_start_matches(['>', '=', '^', '~', ' ']);
        Self { id: id.trim().to_string(), at_least: Version::parse(asked) }
    }

    /// Whether a module saying `version` of itself is one that will do. A
    /// module that says no version of its own is not taken to be any: what
    /// is asked for is asked of what the manifest says.
    pub fn met_by(&self, version: &str) -> bool {
        match self.at_least {
            None => true,
            Some(least) => Version::parse(version).is_some_and(|said| said >= least),
        }
    }

    /// What it asks for, in the words the page says a module is broken in:
    /// `said` being the version the module there is, where there is one.
    pub fn why(&self, said: Option<&str>) -> String {
        match (self.at_least, said) {
            (None, _) => format!("needs {}", self.id),
            (Some(least), None) => format!("needs {} {least} or later", self.id),
            (Some(least), Some(said)) => format!("needs {} {least} or later, and has {said}", self.id),
        }
    }
}

/// What a module may take of the phone's memory, processor and storage.
///
/// Zero means no limit, which is what every module written before this
/// field existed gets: a limit is something a module asks for, and a build
/// is free to give it less than it asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Limits {
    /// The most memory it may hold at once, in mebibytes.
    pub memory_mb: u64,
    /// The most processor time it may take, in seconds.
    pub cpu_seconds: u64,
    /// The largest file it may write, in mebibytes.
    pub file_mb: u64,
    /// The most files it may hold open at once.
    pub open_files: u64,
}

/// Whether Skyward runs a module again after it ends, and how long it waits
/// before it does.
///
/// A module that says nothing here is run once and no more, which is what
/// every module written before this field existed does. One that says
/// otherwise is kept going: the phone's own watch over it, so that what it
/// keeps running is running again after it falls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Supervise {
    /// When it is run again.
    pub restart: Restart,
    /// How long to wait after it ends before running it again, in
    /// milliseconds. Zero means a second, which is what a module that says
    /// nothing waits: long enough that one that falls at once does not take
    /// the phone with it.
    pub backoff_ms: u64,
    /// The most times it is run again before the phone is restarted. Zero
    /// means no end to it, which is for a module that keeps something
    /// running rather than does something once.
    pub most: u32,
}

/// When a supervised module is run again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Restart {
    /// Never again: the same as saying nothing.
    #[default]
    Never,
    /// Again when it ends badly, and not when it ends of its own accord.
    Failure,
    /// Again whenever it ends, well or badly.
    Always,
}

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
    /// changes the system rather than looks at it. This is the whole of the
    /// phone, the system's own programs included, so a module given it can
    /// do anything the recovery itself can.
    Full,
}

/// One thing a module lets the owner set on its own page, as its
/// `main.json` says. The page shows `label`, keeps what is typed under
/// `key`, and gives it to the module when it is run. A module that says
/// nothing here has no settings page.
/// What a setting holds, so that the page shows the thing itself rather
/// than a line to type it into: a switch for a yes or no, the words it
/// offers for a choice, and a keyboard that takes only numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigKind {
    /// Anything the owner types: what a field that says nothing takes.
    #[default]
    Text,
    /// `true` or `false`, and nothing else.
    Bool,
    /// A number, as it is written: what a module parses itself.
    Number,
    /// One of the words the field offers, and no other.
    Choice,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ConfigField {
    /// The name the value is kept and passed under.
    pub key: String,
    /// What the page shows above the value.
    pub label: String,
    /// What the value is until the owner puts one there.
    #[serde(default)]
    pub default: String,
    /// What may be put there. Left out means anything, which is what every
    /// field written before this one existed takes.
    #[serde(default)]
    pub kind: ConfigKind,
    /// The words a choice may be, in the order the page offers them. Read
    /// only where `kind` is `choice`.
    #[serde(default)]
    pub choices: Vec<String>,
    /// Whether what is put there is kept out of sight on the page: a key, a
    /// password, an address with a token in it.
    #[serde(default)]
    pub secret: bool,
}

impl ConfigField {
    /// Whether `value` is something this field takes. One that does not is
    /// not the owner's mistake to be told about: the field's own default
    /// stands in its place, so a manifest naming a word it does not offer
    /// still leaves the page with something to run.
    pub fn accepts(&self, value: &str) -> bool {
        match self.kind {
            ConfigKind::Text => true,
            ConfigKind::Bool => matches!(value, "true" | "false"),
            ConfigKind::Number => value.parse::<f64>().is_ok_and(|number| number.is_finite()),
            ConfigKind::Choice => self.choices.iter().any(|choice| choice == value),
        }
    }

    /// What this field is kept at, given what was kept for it: that where
    /// the field takes it, and its own default where it does not.
    pub fn settled(&self, kept: Option<&String>) -> String {
        match kept {
            Some(value) if self.accepts(value) => value.clone(),
            _ => self.default.clone(),
        }
    }

    /// The words this field offers, where it offers any: nothing for the
    /// kinds that take typing.
    pub fn offers(&self) -> &[String] {
        if self.kind == ConfigKind::Choice { &self.choices } else { &[] }
    }
}

/// Whose page a module is: Skyward's, which shows the settings it declared
/// and a button that runs it, or the module's own, which it draws itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Page {
    /// Skyward draws it: the default, and all a module that says nothing
    /// about a page gets.
    #[default]
    Page,
    /// Skyward draws it from the nodes the module declares, so that a
    /// module's own page is laid out in Skyward's own rows and headings and
    /// looks like the pages around it.
    Skyward,
    /// The module draws it, reading the touchscreen and writing frames.
    Own,
    /// The module draws its own page and fills the whole screen with it:
    /// its frame is laid from the top-left corner at panel size, with no
    /// heading, button or status bar over it, and touches reach the module
    /// in the same coordinates the panel reports. A general full-window mode
    /// any module may ask for, not tied to any one kind of module.
    Fullscreen,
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
    /// A folder inside the module holding a whole filesystem for its
    /// programs to run in, with their own loader, libraries and shell.
    /// Skyward enters it on the module's behalf, so a module may carry a
    /// complete userland without being given `CAP_SYS_CHROOT` or
    /// `CAP_SYS_ADMIN`. Left out means the module folder itself is the
    /// whole world, as it always was.
    #[serde(default)]
    pub rootfs: Option<String>,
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
    /// Whether this module talks to the page while it runs: reading events
    /// and writing frames as they happen, rather than one picture at the
    /// end. Left out means no, which is how every module written before
    /// this field existed behaves.
    #[serde(default)]
    pub interactive: bool,
    /// Whether Skyward draws this module's page or the module draws its own.
    /// Left out means Skyward draws it; one that says `interactive` without
    /// saying this draws its own, as it always did.
    #[serde(default)]
    pub ui: Option<Page>,
    /// Moments when Skyward runs this module without anyone opening its
    /// page: `on_boot` at startup, and `on_file:<kind>` as an action on a
    /// file's page. Left out means never, which is every module written
    /// before this field existed.
    #[serde(default)]
    pub hooks: Vec<String>,
    /// Other modules this one needs before it can run, by their names. One
    /// that is missing or broken keeps this one from running, and the page
    /// says which. Left out means none.
    #[serde(default)]
    pub depends: Vec<String>,
    /// Modules this one may ask to run a job for it, by their names. A
    /// module that calls another without naming it here is refused. Left
    /// out means none.
    #[serde(default)]
    pub calls: Vec<String>,
    /// Services of Skyward's own this module asks for. A module that asks
    /// for one it did not name here is refused. Left out means none.
    #[serde(default)]
    pub services: Vec<Service>,
    /// How much of the phone's memory, processor and storage it may take.
    /// Left out means no limit of its own.
    #[serde(default)]
    pub limits: Limits,
    /// Partitions of the phone it may read and write, by the names under
    /// `/dev/block/by-name`. Left out means none: a module is given no block
    /// device at all unless it says which ones it works on, so the recovery's
    /// own partitions are not in reach of a module that never asked.
    #[serde(default)]
    pub block: Vec<String>,
    /// Whether Skyward runs it again after it ends, and how long it waits
    /// before it does. Left out means once and no more.
    #[serde(default)]
    pub supervise: Supervise,
    /// Topics it listens to. What is said on one reaches it as a message
    /// while it is running. Left out means it listens to nothing, which is
    /// every module written before this field existed.
    #[serde(default)]
    pub topics: Vec<String>,
    /// How many frames a second the page is to be shown. Zero, the default
    /// of older manifests, means show every frame a module draws; above
    /// zero, the page acknowledges drawn frames no faster than this: a module
    /// that reads its  sees itself fall behind and draws less. Every
    /// frame drawn is still shown. The number is given to the module as well,
    /// so it can aim at the rate the page will take.
    #[serde(default)]
    pub fps: u32,
    /// Who wrote it, as the module says: Skyward repeats the name as given.
    #[serde(default)]
    pub author: String,
    /// The terms it is given under, as the module says.
    #[serde(default)]
    pub license: String,
}

impl Manifest {
    /// The folder a module's programs run in, when it carries a whole
    /// filesystem of its own. None when the name was not given; a name that
    /// could climb out of the module's folder is refused rather than
    /// entered, so a manifest cannot point the host at the phone's root.
    pub fn rootfs_dir(&self) -> Option<&str> {
        self.rootfs.as_deref().filter(|name| {
            !name.is_empty()
                && Path::new(name)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
        })
    }

    /// Whether the module says it offers `capability`.
    pub fn offers(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|offered| offered == capability)
    }

    /// What this module needs before it can run, each entry of `depends` as
    /// it was written.
    pub fn requires(&self) -> Vec<Requirement> {
        self.depends.iter().map(|entry| Requirement::parse(entry)).collect()
    }

    /// The settings as they are kept: every field the module declared, at
    /// what was put there where the field takes it and at the field's own
    /// default where it does not. A value of a kind the field does not take
    /// never reaches the module.
    pub fn settled(&self, kept: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        self.config.iter().map(|field| (field.key.clone(), field.settled(kept.get(&field.key)))).collect()
    }

    /// How long to wait before running it again, in milliseconds: what it
    /// asked for, or a second where it asked for none.
    pub fn wait(&self) -> u64 {
        if self.supervise.backoff_ms == 0 { 1_000 } else { self.supervise.backoff_ms }
    }

    /// Whose page this module is. A module written before the field existed
    /// that talks to the page as it runs draws its own, as it always did.
    pub fn page(&self) -> Page {
        self.ui.unwrap_or(if self.interactive { Page::Own } else { Page::Page })
    }

    /// Whether the module draws its own page, and so is opened from the
    /// list of the ones that can be run rather than edited.
    pub fn draws_itself(&self) -> bool {
        matches!(self.page(), Page::Own | Page::Fullscreen)
    }

    /// Whether this module's own frame fills the whole screen, with touches
    /// passed through in panel coordinates. A general full-window mode.
    pub fn is_fullscreen(&self) -> bool {
        self.page() == Page::Fullscreen
    }

    /// Whether the module says what its own page holds, for Skyward to lay
    /// out in its own rows rather than draw a form of.
    pub fn declares_page(&self) -> bool {
        self.page() == Page::Skyward
    }

    /// Whether this module asks to be run at `hook`, such as `on_boot`.
    pub fn has_hook(&self, hook: &str) -> bool {
        self.hooks.iter().any(|named| named.as_str() == hook)
    }

    /// Whether this module asks to be offered as an action on a file of
    /// `kind`, such as `text`.
    pub fn on_file(&self, kind: &str) -> bool {
        let want = format!("on_file:{kind}");
        self.hooks.iter().any(|named| named.as_str() == want)
    }

    /// Whether this module may ask `id` to run a job for it.
    pub fn may_call(&self, id: &str) -> bool {
        self.calls.iter().any(|allowed| allowed.as_str() == id)
    }

    /// Whether this module asked for the service `id` at `version` or
    /// older. A module written against a newer one than the build has is
    /// refused, and so is one that never named the service at all.
    pub fn may_request(&self, id: &str, version: u32) -> bool {
        self.services.iter().any(|asked| asked.id == id && asked.version >= version)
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
    check_dependencies(&mut found);
    found
}

/// Mark a module broken when the modules it depends on are not there or
/// cannot run. A module that names none is left exactly as it was, so a
/// manifest written before this field existed behaves as before.
fn check_dependencies(found: &mut [Found]) {
    // A module breaks when what it needs is not ready. Readiness can fall
    // after this pass starts, since one that needs a broken module is broken
    // in turn, so the pass is repeated until nothing more breaks. Each round
    // takes a snapshot and only ever lowers readiness, so it settles.
    loop {
        let ready: Vec<(String, String)> = found
            .iter()
            .filter(|module| matches!(module.state, State::Ready))
            .map(|module| {
                let version = module.manifest.as_ref().map_or_else(String::new, |m| m.version.clone());
                (module.name().to_string(), version)
            })
            .collect();
        let mut broke = false;
        for module in found.iter_mut() {
            if !matches!(module.state, State::Ready) {
                continue;
            }
            let Some(manifest) = &module.manifest else { continue };
            let unmet: Vec<String> = manifest
                .requires()
                .into_iter()
                .filter_map(|needs| match ready.iter().find(|(name, _)| name == &needs.id) {
                    None => Some(needs.why(None)),
                    Some((_, said)) if !needs.met_by(said) => Some(needs.why(Some(said))),
                    Some(_) => None,
                })
                .collect();
            if !unmet.is_empty() {
                module.state = State::Broken(unmet.join(", "));
                broke = true;
            }
        }
        if !broke {
            break;
        }
    }
    // Two modules that need each other are both still ready by the pass
    // above; neither can run without the other, so both are said to be in a
    // circle rather than each quietly waiting for the other.
    break_circles(found);
}

/// Mark every module caught in a circle of dependencies broken, naming the
/// circle. A module not caught in one is left ready.
fn break_circles(found: &mut [Found]) {
    let names: Vec<String> = found.iter().filter(|m| matches!(m.state, State::Ready)).map(|m| m.name().to_string()).collect();
    let mut in_circle = vec![false; names.len()];
    for (start, name) in names.iter().enumerate() {
        // Walk from `name` through what it needs, ready modules only; coming
        // back to where the walk began is a circle.
        let mut seen = 0usize;
        let mut at = name.clone();
        while let Some(i) = names.iter().position(|n| n == &at) {
            let Some(module) = found.iter().find(|m| m.name() == names[i]) else { break };
            let Some(manifest) = &module.manifest else { break };
            let Some(next) = manifest.requires().into_iter().map(|needs| needs.id).find(|id| names.contains(id)) else { break };
            if &next == name {
                in_circle[start] = true;
                break;
            }
            at = next;
            seen += 1;
            if seen > names.len() {
                break;
            }
        }
    }
    for (i, name) in names.iter().enumerate() {
        if !in_circle[i] {
            continue;
        }
        if let Some(module) = found.iter_mut().find(|m| m.name() == name) {
            module.state = State::Broken("it and what it needs each need the other".into());
        }
    }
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
    let mut text = String::new();
    let read = fs::File::open(at.join(MANIFEST))
        .and_then(|file| file.take(MANIFEST_CAP).read_to_string(&mut text));
    if let Err(e) = read {
        return broken(at, format!("{MANIFEST} cannot be read: {e}"), builtin);
    }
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
    // A module carrying a rootfs starts from that root, not from the
    // folder the rootfs sits in: its `entry` names a path in the world it
    // will be entered in, just as it does for every other module.
    let world = match manifest.rootfs_dir() {
        Some(rootfs) => at.join(rootfs),
        None => at.to_path_buf(),
    };
    if !world.join(&manifest.entry).is_file() {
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

/// A page a module declares, for Skyward to lay out in its own rows.
///
/// A module that names `skyward` for its page says what the page holds and
/// Skyward draws it: the same headings, rows, switches and bars as the pages
/// around it, in the theme and the language the phone is set to. A module
/// that wants a page of its own pixels still can, with `own`.
///
/// The nodes are deliberately few: each is one of the things Skyward's own
/// pages are made of, so that a module's page cannot look like something the
/// rest of the recovery is not.
pub mod page {
    use serde::{Deserialize, Serialize};

    /// The most nodes one page may hold. A module is not let to hold the
    /// page's memory in its own hands, and a page longer than this is a page
    /// that wants to be several.
    pub const MOST_NODES: usize = 256;

    /// The most rows one group of rows, or one set of pairs, may hold.
    pub const MOST_ITEMS: usize = 256;

    /// What a page holds, in the order it is drawn.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum Node {
        /// A heading over what follows.
        Section { label: String },
        /// A group of rows, each a line with a title and what it trails.
        Rows { items: Vec<Item> },
        /// How far a job has got: a bar, a title and what it is doing.
        Progress {
            title: String,
            #[serde(default)]
            detail: String,
            /// From none to done; left out means the bar only says it is
            /// working, without a share of it.
            #[serde(default)]
            done: Option<f32>,
        },
        /// One line of quiet words under what it follows.
        Note { text: String },
        /// A paragraph of the module's own words, wrapped to the page.
        Paragraph { text: String },
        /// Pairs of a name and its value, side by side.
        Info { items: Vec<(String, String)> },
        /// A button that says what it does.
        Button { label: String, action: String },
        /// A track dragged to its far end to confirm, for what cannot be
        /// undone.
        Confirm {
            label: String,
            #[serde(default)]
            danger: bool,
            action: String,
        },
        /// A value the page itself edits and hands back to the module, apart
        /// from the settings kept for a run.
        Field {
            key: String,
            label: String,
            #[serde(default)]
            value: String,
        },
    }

    /// One row of a group: what it says, and what touching it does.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct Item {
        pub title: String,
        #[serde(default)]
        pub sub: Option<String>,
        /// A short word after the title, in an outline.
        #[serde(default)]
        pub tag: Option<String>,
        /// What the row trails: `arrow`, `value:<words>`, `text:<words>`,
        /// `switch:on` or `switch:off`, `check:on` or `check:off`,
        /// `badge:<words>`, or `none`.
        #[serde(default)]
        pub trail: String,
        /// What touching it asks the module for. A row without one is read
        /// and not touched.
        #[serde(default)]
        pub action: Option<String>,
    }

    impl Item {
        /// What this row trails, read from the words it was given.
        pub fn trailed(&self) -> Trail {
            Trail::parse(&self.trail)
        }
    }

    /// What a row trails at its right end.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Trail {
        None,
        Arrow,
        Value(String),
        Text(String),
        Switch(bool),
        Check(bool),
        Badge(String),
    }

    impl Trail {
        /// Read a trail from the words a manifest wrote: the kind of it, and
        /// after a colon what it says. Words Skyward does not know are no
        /// trail at all, rather than a wrong one.
        pub fn parse(text: &str) -> Self {
            let (word, rest) = text.split_once(':').unwrap_or((text, ""));
            match word.trim() {
                "arrow" => Self::Arrow,
                "value" => Self::Value(rest.to_string()),
                "text" => Self::Text(rest.to_string()),
                "switch" => Self::Switch(on(rest)),
                "check" => Self::Check(on(rest)),
                "badge" => Self::Badge(rest.to_string()),
                _ => Self::None,
            }
        }
    }

    /// Whether a word says a switch or a tick is on.
    fn on(word: &str) -> bool {
        matches!(word.trim(), "on" | "true" | "1" | "yes")
    }

    /// A page as a module declares it.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    pub struct Page {
        #[serde(default)]
        pub nodes: Vec<Node>,
    }

    impl Page {
        /// Read a page from the JSON a module wrote.
        pub fn parse(text: &str) -> serde_json::Result<Self> {
            serde_json::from_str(text)
        }

        /// Write a page as the JSON Skyward reads.
        pub fn to_json(&self) -> String {
            serde_json::to_string(self).unwrap_or_default()
        }

        /// Whether it is short enough to draw. A page past these limits is
        /// refused rather than drawn in part, so that a module learns its
        /// page is too long instead of seeing half of it.
        pub fn fits(&self) -> bool {
            self.nodes.len() <= MOST_NODES
                && self.nodes.iter().all(|node| match node {
                    Node::Rows { items } => items.len() <= MOST_ITEMS,
                    Node::Info { items } => items.len() <= MOST_ITEMS,
                    _ => true,
                })
        }

        /// The words this page's controls answer by, in the order they are
        /// drawn. A touch comes back as a place in this list, so the page
        /// and the module agree on what was touched without a word being
        /// kept anywhere else.
        pub fn actions(&self) -> Vec<&str> {
            let mut words = Vec::new();
            for node in &self.nodes {
                match node {
                    Node::Rows { items } => words.extend(items.iter().filter_map(|item| item.action.as_deref())),
                    Node::Button { action, .. } => words.push(action.as_str()),
                    Node::Confirm { action, .. } => words.push(action.as_str()),
                    _ => {}
                }
            }
            words
        }

        /// The words this page's swipe-to-confirm tracks answer by, in the
        /// order they are drawn: sliding one to its end is that word.
        pub fn confirms(&self) -> Vec<&str> {
            self.nodes
                .iter()
                .filter_map(|node| match node {
                    Node::Confirm { action, .. } => Some(action.as_str()),
                    _ => None,
                })
                .collect()
        }
    }
}

/// A frame a module drew, in the pixels the page keeps.
///
/// A module that redraws often writes its pixels raw rather than as a PNG:
/// the page reads the size from the frame itself and draws the pixels as
/// they are, so nothing is encoded or decoded between the module's hand and
/// the screen. A frame that carries no mark is a PNG, as it always was.
pub mod frame {
    use std::os::fd::RawFd;
    use std::sync::Arc;

    /// What a raw frame starts with: a mark, its size, and how its pixels
    /// are laid out. Sixteen bytes, so the pixels that follow begin where a
    /// reader of them expects.
    pub const HEADER: usize = 16;

    /// The mark that says a frame holds its pixels raw rather than as a PNG.
    pub const MAGIC: [u8; 4] = *b"SKYF";

    /// The only layout a frame carries now: four bytes a pixel, red first.
    pub const RGBA8: u8 = 1;

    /// Memory mapped once and shared with whoever draws the page, so that
    /// passing a frame from the module's thread to the page copies no
    /// pixels. The map is held by every frame that points into it.
    pub struct Map {
        ptr: *mut u8,
        len: usize,
    }

    // The mapping is read-only and never moved while a frame points into
    // it; the pointer is valid for as long as the map is held.
    unsafe impl Send for Map {}
    unsafe impl Sync for Map {}

    impl Map {
        /// Map `len` bytes of the descriptor `fd`, read-only and shared, so
        /// that writes a module makes to the same file are seen here.
        pub fn new(fd: RawFd, len: usize) -> std::io::Result<Self> {
            let at = unsafe {
                libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd, 0)
            };
            if at == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self { ptr: at as *mut u8, len })
        }

        /// The bytes of the whole mapping.
        pub fn as_slice(&self) -> &[u8] {
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }

    impl std::fmt::Debug for Map {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.debug_struct("Map").field("len", &self.len).finish_non_exhaustive()
        }
    }

    impl Drop for Map {
        fn drop(&mut self) {
            unsafe { libc::munmap(self.ptr.cast(), self.len) };
        }
    }

    /// Where the pixels of a frame live: in a shared map, when a module
    /// drew them into the frame buffer and the page can read them there;
    /// or owned, when a caller made a frame from bytes it already had.
    #[derive(Clone)]
    pub struct Pixels {
        source: Arc<Source>,
        at: usize,
        len: usize,
    }

    enum Source {
        Owned(Vec<u8>),
        Mapped(Arc<Map>),
    }

    impl Pixels {
        /// Take ownership of pixels already in hand, without another copy.
        pub fn owned(bytes: Vec<u8>) -> Self {
            let len = bytes.len();
            Self { source: Arc::new(Source::Owned(bytes)), at: 0, len }
        }

        /// Point into a shared map rather than copying out of it. None when
        /// the rectangle lies past the end of the mapping.
        pub fn mapped(map: Arc<Map>, at: usize, len: usize) -> Option<Self> {
            if at.checked_add(len).is_none_or(|end| end > map.as_slice().len()) {
                return None;
            }
            Some(Self { source: Arc::new(Source::Mapped(map)), at, len })
        }

        /// The pixels, row by row, four bytes each.
        pub fn as_slice(&self) -> &[u8] {
            match &*self.source {
                Source::Owned(bytes) => &bytes[self.at..self.at + self.len],
                Source::Mapped(map) => &map.as_slice()[self.at..self.at + self.len],
            }
        }
    }

    impl std::fmt::Debug for Pixels {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.debug_struct("Pixels").field("len", &self.len).finish_non_exhaustive()
        }
    }

    impl PartialEq for Pixels {
        fn eq(&self, other: &Self) -> bool {
            self.as_slice() == other.as_slice()
        }
    }

    impl Eq for Pixels {}

    /// A frame a module drew, in the pixels the page keeps.
    ///
    /// A module that redraws often writes its pixels raw rather than as a
    /// PNG: the page reads the size from the frame itself and draws the
    /// pixels as they are, so nothing is encoded or decoded between the
    /// module's hand and the screen. A frame that carries no mark is a PNG,
    /// as it always was.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Frame {
        pub width: u32,
        pub height: u32,
        /// The pixels, row by row, four bytes each.
        pub rgba: Pixels,
    }

    /// Lay a frame out: the header, then the pixels as given. None when the
    /// pixels are not exactly `width` by `height` of four bytes.
    pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
        let want = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != want {
            return None;
        }
        let mut out = Vec::with_capacity(HEADER + want);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.push(RGBA8);
        out.extend_from_slice(&[0; 3]);
        out.extend_from_slice(rgba);
        Some(out)
    }

    /// Whether what a module wrote is a frame of raw pixels rather than a
    /// PNG. A reader that finds no mark reads what it always did.
    pub fn is_frame(bytes: &[u8]) -> bool {
        bytes.len() >= HEADER && bytes[..4] == MAGIC
    }

    /// Read a frame, or none when it is not one or is not whole.
    pub fn decode(mut bytes: Vec<u8>) -> Option<Frame> {
        if !is_frame(&bytes) || bytes[12] != RGBA8 {
            return None;
        }
        let width = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
        let height = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
        let want = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if width == 0 || height == 0 {
            return None;
        }
        let _ = bytes.drain(..HEADER);
        if bytes.len() != want {
            return None;
        }
        Some(Frame { width, height, rgba: Pixels::owned(bytes) })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_frame_keeps_its_size_and_its_pixels() {
            let rgba: Vec<u8> = (0..2 * 3 * 4).map(|i| i as u8).collect();
            let laid = encode(2, 3, &rgba).unwrap();
            assert_eq!(laid.len(), HEADER + rgba.len());
            assert!(is_frame(&laid));
            let read = decode(laid).unwrap();
            assert_eq!((read.width, read.height), (2, 3));
            assert_eq!(read.rgba.as_slice(), rgba);
        }

        #[test]
        fn pixels_that_are_not_the_size_said_are_not_a_frame() {
            assert!(encode(2, 3, &[0; 5]).is_none(), "five bytes are not two by three of four");
            assert!(encode(0, 3, &[]).is_none(), "a frame with no width is no frame");
            let mut short = encode(2, 3, &[0; 24]).unwrap();
            short.truncate(HEADER + 8);
            assert!(decode(short).is_none(), "a frame cut short is not read");
        }

        #[test]
        fn owned_pixels_are_read_where_they_were_put() {
            let pixels = Pixels::owned(vec![1, 2, 3, 4]);
            assert_eq!(pixels.as_slice(), &[1, 2, 3, 4]);
        }

        #[test]
        fn mapped_pixels_point_into_shared_memory() {
            use std::os::fd::AsRawFd;
            use std::os::unix::fs::FileExt;

            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("frame");
            let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&at).unwrap();
            file.set_len(64).unwrap();
            file.write_all_at(&[1, 2, 3, 4], 8).unwrap();
            let map = Arc::new(Map::new(file.as_raw_fd(), 64).unwrap());
            let pixels = Pixels::mapped(Arc::clone(&map), 8, 4).unwrap();
            assert_eq!(pixels.as_slice(), &[1, 2, 3, 4]);
            // A rectangle reaching past the map is not pointed into.
            assert!(Pixels::mapped(map, 62, 4).is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_rootfs_name_stays_inside_the_module() {
        let base = r#"{"id":"x","name":"X","api_version":2,"entry":"run.sh""#;
        let read = |extra: &str| -> Manifest {
            let text = match extra.is_empty() {
                true => format!("{base}}}"),
                false => format!("{base},{extra}}}"),
            };
            serde_json::from_str(&text).expect("a manifest that says what it is")
        };
        assert_eq!(read(r#""rootfs":"chromium-arm64""#).rootfs_dir(), Some("chromium-arm64"));
        assert_eq!(read("").rootfs_dir(), None, "a module without one runs in its own folder");
        for bad in [r#""rootfs":"../root""#, r#""rootfs":"/system""#, r#""rootfs":"a/../b""#, r#""rootfs":"""#] {
            assert_eq!(read(bad).rootfs_dir(), None, "a name that could lead out is not entered");
        }
    }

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
            r#"{"id":"clock","name":"Clock","api_version":2,"entry":"run.sh","capabilities":["download"]}"#,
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
        folder(root.path(), "clock", r#"{"id":"timer","name":"Clock","api_version":2,"entry":"run.sh"}"#);
        let found = one(root.path());
        assert!(matches!(found.state, State::Broken(_)), "the two names disagree");
        assert!(!found.runnable(true), "not even the owner's word runs it");
        assert!(found.why().unwrap().contains("timer"), "it says who it calls itself");
    }

    #[test]
    fn what_it_starts_cannot_climb_out_of_its_folder() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":2,"entry":"../../run.sh"}"#);
        assert!(matches!(one(root.path()).state, State::Broken(_)), "a path above the folder is not in it");

        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":2,"entry":"/system/bin/sh"}"#);
        assert!(matches!(one(root.path()).state, State::Broken(_)), "and neither is one from the root");
    }

    #[test]
    fn a_name_a_folder_cannot_be_called_is_not_run() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clo ck","name":"Clock","api_version":2,"entry":"run.sh"}"#);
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
        let json = r#"{"id":"download","name":"Link downloader","api_version":2,"entry":"download","config":[{"key":"url","label":"Address","default":""}]}"#;
        let manifest: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.config.len(), 1);
        assert_eq!(manifest.config[0].key, "url");
        assert_eq!(manifest.config[0].label, "Address");
        assert_eq!(manifest.config[0].default, "");
        let without: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","api_version":2,"entry":"x"}"#).unwrap();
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
            r#"{"id":"clock","name":"Clock","api_version":2,"entry":"run.sh","access":"data"}"#,
        );
        assert_eq!(one(root.path()).manifest.unwrap().access, Access::Data, "the shared storage, to write too");

        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":2,"entry":"run.sh","access":"everything"}"#);
        assert!(one(root.path()).manifest.is_none(), "a word Skyward does not know is not a grant");
    }

    #[test]
    fn what_it_starts_must_be_there() {
        let root = tempfile::tempdir().unwrap();
        let at = folder(root.path(), "clock", r#"{"id":"clock","name":"Clock","api_version":2,"entry":"missing"}"#);
        assert!(at.join("run.sh").is_file());
        assert!(matches!(one(root.path()).state, State::Broken(_)), "it names what is not in the folder");
    }

    #[test]
    fn a_module_says_whose_page_it_is_and_a_quiet_one_gets_skywards() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "quiet", r#"{"id":"quiet","name":"Quiet","api_version":2,"entry":"run.sh"}"#);
        folder(root.path(), "talks", r#"{"id":"talks","name":"Talks","api_version":2,"entry":"run.sh","interactive":true}"#);
        folder(root.path(), "drawn", r#"{"id":"drawn","name":"Drawn","api_version":2,"entry":"run.sh","ui":"own"}"#);
        let found = scan(root.path(), false);
        let page = |id: &str| found.iter().find(|f| f.name() == id).and_then(|f| f.manifest.as_ref()).map(Manifest::page);
        assert_eq!(page("quiet"), Some(Page::Page), "a module that says nothing gets Skyward's page");
        assert_eq!(page("talks"), Some(Page::Own), "one that talks to the page as it runs draws its own");
        assert_eq!(page("drawn"), Some(Page::Own), "and one that says so draws its own too");
    }

    #[test]
    fn a_module_needing_a_missing_one_is_broken_and_says_which() {
        let root = tempfile::tempdir().unwrap();
        folder(
            root.path(),
            "notes",
            r#"{"id":"notes","name":"Notes","api_version":2,"entry":"run.sh","depends":["view"]}"#,
        );
        let mut found = scan(root.path(), false);
        check_dependencies(&mut found);
        assert!(matches!(&found[0].state, State::Broken(why) if why.contains("view")), "it says the one it needs");
    }

    #[test]
    fn a_module_needing_one_that_is_there_is_left_ready() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "view", r#"{"id":"view","name":"View","api_version":2,"entry":"run.sh"}"#);
        folder(
            root.path(),
            "notes",
            r#"{"id":"notes","name":"Notes","api_version":2,"entry":"run.sh","depends":["view"]}"#,
        );
        let mut found = scan(root.path(), false);
        check_dependencies(&mut found);
        assert!(found.iter().all(|m| matches!(m.state, State::Ready)), "both stay runnable");
    }

    #[test]
    fn hooks_and_calls_are_read_without_changing_the_interface() {
        let root = tempfile::tempdir().unwrap();
        folder(
            root.path(),
            "helper",
            r#"{"id":"helper","name":"Helper","api_version":2,"entry":"run.sh","hooks":["on_boot","on_file:text"],"calls":["view"]}"#,
        );
        let found = scan(root.path(), false).remove(0);
        let manifest = found.manifest.unwrap();
        assert!(manifest.has_hook("on_boot"));
        assert!(manifest.on_file("text"));
        assert!(!manifest.on_file("code"));
        assert!(manifest.may_call("view"));
        assert!(!manifest.may_call("download"));
        assert_eq!(found.state, State::Ready, "new fields do not change readiness");
    }


    #[test]
    fn a_module_needing_one_that_needs_a_missing_one_is_broken_too() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "deep", r#"{"id":"deep","name":"Deep","api_version":2,"entry":"run.sh"}"#);
        folder(
            root.path(),
            "mid",
            r#"{"id":"mid","name":"Mid","api_version":2,"entry":"run.sh","depends":["deep"]}"#,
        );
        folder(
            root.path(),
            "top",
            r#"{"id":"top","name":"Top","api_version":2,"entry":"run.sh","depends":["mid"]}"#,
        );
        // `deep` is taken away after the others were made, so `mid` breaks
        // and `top`, needing `mid`, breaks after it.
        std::fs::rename(root.path().join("deep"), root.path().join("deep-gone")).unwrap();
        let mut found = scan(root.path(), false);
        check_dependencies(&mut found);
        assert!(found.iter().filter(|m| matches!(m.state, State::Ready)).count() == 0, "both break in turn");
    }

    #[test]
    fn two_modules_needing_each_other_are_said_to_be_in_a_circle() {
        let root = tempfile::tempdir().unwrap();
        folder(
            root.path(),
            "ping",
            r#"{"id":"ping","name":"Ping","api_version":2,"entry":"run.sh","depends":["pong"]}"#,
        );
        folder(
            root.path(),
            "pong",
            r#"{"id":"pong","name":"Pong","api_version":2,"entry":"run.sh","depends":["ping"]}"#,
        );
        let mut found = scan(root.path(), false);
        check_dependencies(&mut found);
        assert!(
            found.iter().all(|m| matches!(&m.state, State::Broken(why) if why.contains("other"))),
            "each is in a circle, not silently waiting"
        );
    }

    #[test]
    fn services_are_asked_for_by_name_and_version() {
        let text = r#"{"id":"clock","name":"Clock","api_version":2,"entry":"run.sh","services":[{"id":"host.paths"},{"id":"host.time","version":2}]}"#;
        let manifest: Manifest = serde_json::from_str(text).unwrap();
        assert!(manifest.may_request("host.paths", 1), "a service named without a version is its first");
        assert!(manifest.may_request("host.time", 2), "and one named at a version is that version");
        assert!(!manifest.may_request("host.time", 3), "a newer one than it was written against is not it");
        assert!(!manifest.may_request("host.frame", 1), "a service it did not name is not its to ask for");
    }

    #[test]
    fn a_module_that_names_no_service_asks_for_none() {
        let manifest: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","api_version":2,"entry":"x"}"#).unwrap();
        assert!(manifest.services.is_empty());
        assert!(!manifest.may_request("host.paths", 1), "an old manifest reaches no service");
    }

    #[test]
    fn a_declared_page_reads_its_nodes_back() {
        let text = r#"{"nodes":[
            {"kind":"section","label":"Download"},
            {"kind":"rows","items":[{"title":"Open","trail":"arrow","action":"open"},{"title":"Share","trail":"switch:on"}]},
            {"kind":"progress","title":"Fetching","detail":"3 of 9","done":0.33},
            {"kind":"info","items":[["Size","9 MiB"]]},
            {"kind":"button","label":"Start","action":"start"},
            {"kind":"field","key":"url","label":"Address"}
        ]}"#;
        let page = page::Page::parse(text).unwrap();
        assert_eq!(page.nodes.len(), 6);
        assert!(page.fits());
        assert_eq!(
            page.nodes[1],
            page::Node::Rows {
                items: vec![
                    page::Item { title: "Open".into(), sub: None, tag: None, trail: "arrow".into(), action: Some("open".into()) },
                    page::Item { title: "Share".into(), sub: None, tag: None, trail: "switch:on".into(), action: None },
                ]
            }
        );
        assert_eq!(page::Page::parse(&page.to_json()).unwrap(), page, "a page written back reads the same");
    }

    #[test]
    fn a_page_names_the_tracks_it_slides_apart_from_the_rows_it_touches() {
        let text = r#"{"nodes":[
            {"kind":"rows","items":[{"title":"Open","action":"open"}]},
            {"kind":"confirm","label":"Wipe","action":"wipe"},
            {"kind":"button","label":"Start","action":"start"}
        ]}"#;
        let page = page::Page::parse(text).unwrap();
        assert_eq!(page.confirms(), vec!["wipe"], "a track is slid, not touched");
        assert_eq!(page.actions(), vec!["open", "wipe", "start"], "and it still answers as one of the page's controls");
    }

    #[test]
    fn a_page_names_the_words_its_controls_answer_by_in_order() {
        let text = r#"{"nodes":[
            {"kind":"rows","items":[{"title":"Open","action":"open"},{"title":"Read only"}]},
            {"kind":"button","label":"Start","action":"start"},
            {"kind":"note","text":"nothing to touch here"},
            {"kind":"confirm","label":"Wipe","action":"wipe"}
        ]}"#;
        let page = page::Page::parse(text).unwrap();
        assert_eq!(page.actions(), vec!["open", "start", "wipe"], "a row without one answers nothing");
    }

    #[test]
    fn a_trail_says_what_a_row_ends_in() {
        assert_eq!(page::Trail::parse("arrow"), page::Trail::Arrow);
        assert_eq!(page::Trail::parse("value:9 MiB"), page::Trail::Value("9 MiB".into()));
        assert_eq!(page::Trail::parse("switch:on"), page::Trail::Switch(true));
        assert_eq!(page::Trail::parse("switch:off"), page::Trail::Switch(false));
        assert_eq!(page::Trail::parse("check:yes"), page::Trail::Check(true));
        assert_eq!(page::Trail::parse("badge:beta"), page::Trail::Badge("beta".into()));
        assert_eq!(page::Trail::parse("nonsense"), page::Trail::None, "words Skyward does not know are no trail");
    }

    #[test]
    fn a_page_too_long_is_refused_whole() {
        let many = page::Node::Rows { items: Vec::new() };
        let page = page::Page { nodes: vec![many; page::MOST_NODES + 1] };
        assert!(!page.fits(), "a page past the limit is not drawn in part");
    }

    #[test]
    fn a_module_says_whether_skyward_lays_out_its_page() {
        let root = tempfile::tempdir().unwrap();
        folder(root.path(), "form", r#"{"id":"form","name":"Form","api_version":2,"entry":"run.sh","ui":"page"}"#);
        folder(root.path(), "declared", r#"{"id":"declared","name":"Declared","api_version":2,"entry":"run.sh","ui":"skyward"}"#);
        folder(root.path(), "drawn", r#"{"id":"drawn","name":"Drawn","api_version":2,"entry":"run.sh","ui":"own"}"#);
        folder(root.path(), "full", r#"{"id":"full","name":"Full","api_version":2,"entry":"run.sh","ui":"fullscreen"}"#);
        let found = scan(root.path(), false);
        let page = |id: &str| found.iter().find(|f| f.name() == id).and_then(|f| f.manifest.as_ref());
        assert_eq!(page("form").map(Manifest::page), Some(Page::Page));
        assert_eq!(page("declared").map(Manifest::page), Some(Page::Skyward));
        assert_eq!(page("drawn").map(Manifest::page), Some(Page::Own));
        let full = page("full").expect("a full-screen module is ready");
        assert_eq!(full.page(), Page::Fullscreen, "fullscreen names the whole-screen page");
        assert!(full.draws_itself() && full.is_fullscreen(), "a full-screen module draws itself");
        assert!(page("declared").is_some_and(Manifest::declares_page));
        assert!(page("declared").is_some_and(|m| !m.draws_itself()), "a declared page is not one the module draws");
    }

    #[test]
    fn block_devices_are_named_one_by_one_and_none_by_default() {
        let quiet: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","api_version":2,"entry":"x"}"#).unwrap();
        assert!(quiet.block.is_empty(), "a module that says nothing reaches no block device");
        let named: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","api_version":2,"entry":"x","block":["by-name/system"]}"#).unwrap();
        assert_eq!(named.block, vec!["by-name/system"]);
    }

    #[test]
    fn a_version_is_read_as_numbers_and_compared_by_them() {
        let said = |text: &str| Version::parse(text).map(|version| version.to_string());
        assert_eq!(said("1"), Some("1".to_string()));
        assert_eq!(said("1.2"), Some("1.2".to_string()));
        assert_eq!(said("1.2.0-beta"), Some("1.2".to_string()), "a word after the numbers is not part of them");
        assert_eq!(said("v2.0.1"), Some("2.0.1".to_string()));
        assert_eq!(said(""), None);
        assert_eq!(said("one"), None);
        assert_eq!(said("1.2.3.4"), None, "a version has three parts at most");
        assert!(Version::parse("1.10").unwrap() > Version::parse("1.9").unwrap(), "parts are numbers, not words");
    }

    #[test]
    fn what_a_module_needs_is_read_with_or_without_a_version() {
        let any = Requirement::parse("other");
        assert_eq!(any.id, "other");
        assert!(any.met_by(""), "nothing asked of the version means any of them");
        let least = Requirement::parse("other@>=1.2");
        assert_eq!(least.id, "other");
        assert!(least.met_by("1.2"));
        assert!(least.met_by("1.3.1"));
        assert!(!least.met_by("1.1"));
        assert!(!least.met_by(""), "a module saying no version of itself is not taken to be any");
    }

    #[test]
    fn a_setting_is_kept_at_what_its_kind_takes_and_its_default_otherwise() {
        let switch = ConfigField {
            key: "on".into(),
            label: "On".into(),
            default: "false".into(),
            kind: ConfigKind::Bool,
            ..Default::default()
        };
        assert!(switch.accepts("true"));
        assert!(!switch.accepts("yes"));
        assert_eq!(switch.settled(Some(&"true".to_string())), "true");
        assert_eq!(switch.settled(Some(&"yes".to_string())), "false", "what a switch does not take falls back to its default");
        assert_eq!(switch.settled(None), "false");
        let choice = ConfigField {
            key: "size".into(),
            label: "Size".into(),
            default: "small".into(),
            kind: ConfigKind::Choice,
            choices: vec!["small".into(), "large".into()],
            ..Default::default()
        };
        assert_eq!(choice.offers().len(), 2);
        assert!(!choice.accepts("medium"));
        let number = ConfigField { key: "n".into(), label: "N".into(), default: "1".into(), kind: ConfigKind::Number, ..Default::default() };
        assert!(number.accepts("2.5"));
        assert!(!number.accepts("two"));
        assert!(!number.accepts("inf"), "what is not a finite number is not a number here");
        assert!(ConfigField::default().offers().is_empty(), "only a choice offers words");
    }

    #[test]
    fn a_manifest_settles_every_setting_it_declares() {
        let manifest: Manifest = serde_json::from_str(
            r#"{"id":"x","name":"X","api_version":2,"entry":"x","config":[
                {"key":"url","label":"Address"},
                {"key":"on","label":"On","default":"true","kind":"bool"},
                {"key":"size","label":"Size","kind":"choice","choices":["s","l"],"secret":true}
            ]}"#,
        )
        .unwrap();
        let mut kept = BTreeMap::new();
        kept.insert("url".to_string(), "/a".to_string());
        kept.insert("on".to_string(), "maybe".to_string());
        let settled = manifest.settled(&kept);
        assert_eq!(settled.get("url").map(String::as_str), Some("/a"));
        assert_eq!(settled.get("on").map(String::as_str), Some("true"));
        assert_eq!(settled.get("size").map(String::as_str), Some(""), "a choice nothing was put into stays empty");
        assert!(manifest.config[2].secret);
    }

    #[test]
    fn a_module_that_asks_to_be_kept_running_says_how_and_how_long() {
        let manifest: Manifest = serde_json::from_str(
            r#"{"id":"x","name":"X","api_version":2,"entry":"x","supervise":{"restart":"failure","backoff_ms":250,"most":3},"topics":["net.up"]}"#,
        )
        .unwrap();
        assert_eq!(manifest.supervise.restart, Restart::Failure);
        assert_eq!(manifest.wait(), 250);
        assert_eq!(manifest.supervise.most, 3);
        assert_eq!(manifest.topics, vec!["net.up"]);
        let quiet: Manifest = serde_json::from_str(r#"{"id":"y","name":"Y","api_version":2,"entry":"y"}"#).unwrap();
        assert_eq!(quiet.supervise.restart, Restart::Never);
        assert_eq!(quiet.wait(), 1_000, "a module saying nothing waits a second");
        assert!(quiet.topics.is_empty());
        assert!(quiet.requires().is_empty());
    }

    #[test]
    fn a_manifest_is_read_only_as_far_as_it_may_be() {
        let root = tempfile::tempdir().unwrap();
        let at = root.path().join("huge");
        fs::create_dir_all(&at).unwrap();
        // The whole file is valid JSON, but its closing brace is past the
        // cap: reading it whole would hide the limit this module relies on.
        let text = format!(
            "{{\"id\":\"huge\",\"name\":\"Huge\",\"api_version\":2,\"entry\":\"run.sh\"{}}}",
            " ".repeat(MANIFEST_CAP as usize + 1)
        );
        fs::write(at.join(MANIFEST), text).unwrap();
        fs::write(at.join("run.sh"), "#!/bin/sh\n").unwrap();
        assert!(matches!(inspect(&at).state, State::Broken(_)), "a manifest past the cap is not a module");
    }

}
