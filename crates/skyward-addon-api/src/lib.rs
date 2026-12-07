//! How a module talks to Skyward: the values it is given and the things it
//! gives back.
//!
//! A Skyward module is a plain program in a folder with a `main.json`. It
//! runs in a chroot of that folder, so it carries no library of its own
//! from the recovery: it links this crate into its own binary when it is
//! built. What this crate does is take the few conventions a module used
//! to have to know by heart — `SKYWARD_<KEY>` for settings, command-line
//! words, `out/screen.png` for a picture — and give them names and types.
//!
//! Nothing here requires a new `api_version`. A module that declares
//! `api_version: 1` and reads its values with `std::env` still runs exactly
//! as before; this crate is simply the easier way to write the same thing.
//!
//! # Writing a module
//!
//! A module is a folder with two things: a `main.json` that says what it
//! is, and a program that does the work. Build the program for Android's
//! `aarch64` ABI, put it in the folder beside `main.json`, zip or tar.gz
//! the folder, and open the package in Skyward's file manager to install
//! it. Skyward copies it to `/sdcard/Skyward/module/<id>`.
//!
//! ## The manifest
//!
//! ```json
//! {
//!   "id": "hello",
//!   "name": "Hello",
//!   "description": "Says hello to the owner.",
//!   "version": "1.0",
//!   "api_version": 1,
//!   "entry": "hello",
//!   "capabilities": [],
//!   "config": [{ "key": "who", "label": "Who to greet", "default": "world" }],
//!   "access": "readonly",
//!   "author": "You",
//!   "license": "GPL-3.0-or-later"
//! }
//! ```
//!
//! `id` must equal the folder's name. `entry` is the program's name inside
//! the folder. `access` is `readonly`, `data`, or `full`. `api_version` is
//! 1: newer optional declarations may appear in a manifest, and a module
//! that never uses them keeps running unchanged.
//!
//! ## The program
//!
//! ```no_run
//! use skyward_addon_api::Context;
//!
//! fn main() {
//!     let ctx = Context::from_env();
//!     let who = ctx.setting_or("who", "world");
//!     ctx.say(&format!("hello, {who}"));
//!     // For a picture, hand PNG bytes to ctx.draw(); the page shows them
//!     // when the module ends. A module may also read another's manifest
//!     // with Manifest::parse() to see what it offers.
//! }
//! ```
//!
//! Settings arrive as `SKYWARD_<KEY>` in the environment without this
//! crate too, so a module in any language can read them. This crate simply
//! gives Rust modules typed names for the same values.
//!
//! ## Building
//!
//! Cross-compile for the phone, then copy the binary next to `main.json`:
//!
//! ```text
//! cargo ndk -t aarch64-v8a --platform 30 build --release
//! ```
//!
//! The binary is `arm64` and links only what the module crate links: the
//! recovery does not supply a runtime to it. Package the folder as a
//! `.zip` or `.tar.gz` with `main.json` at the top, or with exactly one
//! folder around it.
//!
//! ## What is available now, and what is coming
//!
//! Today a module is started from its page, receives its settings and
//! arguments, prints lines, and may leave one picture. Work is under way
//! on optional declarations for lifecycle hooks, dependencies on other
//! modules, calling another module, and a two-way channel for events and
//! frames. Each will be an optional field in `main.json` and an addition
//! to this crate — never a new `api_version` — so a module written now
//! keeps working as the platform grows.

use serde::Deserialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The version of this interface. Kept at 1: a new optional declaration in
/// `main.json` does not break a module that never mentions it.
pub const API_VERSION: u32 = 1;

/// The prefix Skyward puts before a setting's key in the environment.
const SETTING_PREFIX: &str = "SKYWARD_";

/// Where a picture is looked for and written back: the module's own folder
/// first, and the shared storage for a module the image carries, whose own
/// folder cannot be written to.
const PICTURE: &str = "out/screen.png";
const SHARED_PICTURE: &str = "/sdcard/Skyward/out/screen.png";
/// Where an interactive module writes the next frame, and the line it
/// prints after a frame is whole so the page shows it at once.
const FRAME: &str = "out/frame";
const SHARED_FRAME: &str = "/sdcard/Skyward/out/frame";
const FRAME_SIGNAL: &str = "@frame";

/// Where a call to another module is written and its answer read, for a
/// module the owner put beside the recovery, and the shared-storage pair
/// for one the image carries.
const CALL: &str = "in/call";
const SHARED_CALL: &str = "/sdcard/Skyward/in/call";
const CALL_RESULT: &str = "out/call_result";
const SHARED_CALL_RESULT: &str = "/sdcard/Skyward/out/call_result";
const CALL_SIGNAL: &str = "@call";

/// Whether this module can write its own folder: the test used by `draw`
/// and `draw_frame` too, so a call lands in the same place its pictures do.
fn call_root(path: &str) -> bool {
    let p = Path::new(path);
    p.parent().is_some_and(|dir| dir.exists() || fs::create_dir_all(dir).is_ok())
}

/// Lay out a call: the module's name on the first line, then one word each.
fn encode_call(id: &str, args: &[&str]) -> String {
    let mut text = String::new();
    text.push_str(id);
    text.push('\n');
    for word in args {
        text.push_str(word);
        text.push('\n');
    }
    text
}

/// The values a module was given when it started.
///
/// Settings come from the module's own page, each under the key its
/// `main.json` declared. Command-line words come from the terminal or from
/// a file handed to the module. Either way a module asks by name rather
/// than spelling an environment variable itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    settings: BTreeMap<String, String>,
    args: Vec<String>,
    /// Where the event reader last got to, shared by readers handed out
    /// so asking again never replays events already seen.
    event_pos: Rc<RefCell<u64>>,
}

impl Context {
    /// Read what Skyward gave this run: every `SKYWARD_*` value is a
    /// setting, and the rest of the arguments are the words it was run
    /// with. A run outside Skyward simply has none of either.
    pub fn from_env() -> Self {
        let settings = env::vars()
            .filter_map(|(key, value)| key.strip_prefix(SETTING_PREFIX).map(|name| (name.to_ascii_lowercase(), value)))
            .collect();
        let args = env::args().skip(1).collect();
        Self { settings, args, event_pos: Rc::new(RefCell::new(0)) }
    }

    /// Make a context from values already in hand: what a test or another
    /// module passes in directly.
    pub fn new(settings: BTreeMap<String, String>, args: Vec<String>) -> Self {
        Self { settings, args, event_pos: Rc::new(RefCell::new(0)) }
    }

    /// The value the owner set for `key`, or none when it was never
    /// declared or set.
    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings.get(&key.to_ascii_lowercase()).map(String::as_str)
    }

    /// The value the owner set, or `default` when there is none.
    pub fn setting_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.setting(key).unwrap_or(default)
    }

    /// All the settings, by their lower-case keys.
    pub fn settings(&self) -> &BTreeMap<String, String> {
        &self.settings
    }

    /// The words this run was given, in order.
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// The first word, where a module takes a single path or address.
    pub fn first_arg(&self) -> Option<&str> {
        self.args.first().map(String::as_str)
    }

    /// Say a line to the page that ran this: the same as printing it, with
    /// a name that says why.
    pub fn say(&self, line: &str) {
        println!("{line}");
    }

    /// Write a picture for the page to show once this module ends.
    ///
    /// A module the owner put beside the recovery can write into its own
    /// folder; one the image carries cannot, so the shared storage is used
    /// as a fallback. The bytes are written whole: this crate does not
    /// decode or encode an image, only hands PNG bytes to Skyward.
    pub fn draw(&self, png: &[u8]) -> io::Result<PathBuf> {
        let own = Path::new(PICTURE);
        if let Some(parent) = own.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::write(own, png).is_ok() {
            return Ok(own.to_path_buf());
        }
        let shared = Path::new(SHARED_PICTURE);
        if let Some(parent) = shared.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(shared, png)?;
        Ok(shared.to_path_buf())
    }

    /// Show one frame now, without waiting for the module to end: write
    /// the PNG to `out/frame` and say `@frame` once it is whole. The page
    /// reads it at that signal and draws it while the module keeps running.
    pub fn draw_frame(&self, png: &[u8]) -> io::Result<PathBuf> {
        let own = Path::new(FRAME);
        if let Some(parent) = own.parent() {
            fs::create_dir_all(parent)?;
        }
        let at = if fs::write(own, png).is_ok() {
            own.to_path_buf()
        } else {
            let shared = Path::new(SHARED_FRAME);
            if let Some(parent) = shared.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(shared, png)?;
            shared.to_path_buf()
        };
        say(FRAME_SIGNAL);
        Ok(at)
    }

    /// Ask Skyward to run `id` with these words and wait for what it says.
    ///
    /// The module must declare `id` in `calls` in its `main.json`; a module
    /// that calls one it did not name is refused, and the reason comes back
    /// as the error. The answer is every line the other module printed. A
    /// call is only granted to a module that names who it may call, so an
    /// old module that says nothing about calls can call no one. The other
    /// module starts with the defaults its own manifest declares, not with
    /// values the owner set on its page: a call is a job for a tool, not a
    /// way to reach into another module's settings.
    pub fn call(&self, id: &str, args: &[&str]) -> Result<String, String> {
        // A module the owner put beside the recovery writes into its own
        // folder; one the image carries is read-only there, so both the
        // request and the answer use the shared storage instead.
        let (call_at, answer_at) = if call_root(CALL) {
            (PathBuf::from(CALL), PathBuf::from(CALL_RESULT))
        } else {
            (PathBuf::from(SHARED_CALL), PathBuf::from(SHARED_CALL_RESULT))
        };
        if let Some(parent) = call_at.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::remove_file(&answer_at);
        fs::write(&call_at, encode_call(id, args)).map_err(|e| format!("write the call: {e}"))?;
        say(CALL_SIGNAL);
        // The recovery runs the other module and writes its answer here.
        // A short sleep between looks keeps the waiting module from taking
        // the processor while it waits.
        for _ in 0..600 {
            if let Ok(text) = fs::read_to_string(&answer_at) {
                let _ = fs::remove_file(&answer_at);
                return Ok(text);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Err("the call took too long to answer".into())
    }

    /// The events Skyward has sent this interactive module, oldest first.
    ///
    /// A module that did not declare itself interactive has no events file,
    /// and gets an empty iterator rather than an error.
    pub fn events(&self) -> EventLines {
        // A module the owner put beside the recovery reads events from its
        // own folder; one the image carries is read-only there, so the page
        // writes to the shared storage, which the module sees as sdcard.
        let reader = fs::File::open("/in/events")
            .or_else(|_| fs::File::open("/sdcard/Skyward/in/events"))
            .ok().map(io::BufReader::new);
        EventLines { reader, pos: Rc::clone(&self.event_pos) }
    }

    /// Where a picture written by `draw` would be read back from. Useful
    /// for a module that writes the file itself, as the built-in picture
    /// viewer does.
    pub fn picture_path(&self) -> PathBuf {
        if Path::new(PICTURE).parent().is_some_and(|p| p.exists() || fs::create_dir_all(p).is_ok()) {
            PathBuf::from(PICTURE)
        } else {
            PathBuf::from(SHARED_PICTURE)
        }
    }
}

/// What a module says of itself in `main.json`.
///
/// This is the same shape the recovery reads. It is offered here so a
/// module can carry its own manifest as a test fixture, or read another
/// module's to decide what it can call, without keeping a second copy of
/// the format by hand. Fields added later are optional, so a manifest
/// written for interface 1 still parses.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    pub api_version: u32,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub config: Vec<ManifestField>,
    #[serde(default)]
    pub access: String,
    #[serde(default)]
    pub hooks: Vec<String>,
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default)]
    pub calls: Vec<String>,
    pub entry: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            version: String::new(),
            api_version: API_VERSION,
            capabilities: Vec::new(),
            config: Vec::new(),
            access: String::new(),
            hooks: Vec::new(),
            depends: Vec::new(),
            calls: Vec::new(),
            entry: String::new(),
            author: String::new(),
            license: String::new(),
        }
    }
}

impl Manifest {
    /// Read a manifest from JSON text.
    pub fn parse(text: &str) -> serde_json::Result<Self> {
        serde_json::from_str(text)
    }

    /// Whether this manifest says it offers `capability`.
    pub fn offers(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|offered| offered == capability)
    }

    /// Whether this manifest asks to be run at `hook`, such as `on_boot`.
    pub fn has_hook(&self, hook: &str) -> bool {
        self.hooks.iter().any(|named| named.as_str() == hook)
    }

    /// Whether this manifest asks to be offered as an action on a file of
    /// `kind`, such as `text`.
    pub fn on_file(&self, kind: &str) -> bool {
        let want = format!("on_file:{kind}");
        self.hooks.iter().any(|named| named.as_str() == want)
    }

    /// Whether this manifest may ask `id` to run a job for it.
    pub fn may_call(&self, id: &str) -> bool {
        self.calls.iter().any(|allowed| allowed.as_str() == id)
    }
}

/// Something the owner did while an interactive module's page was shown.
///
/// These are the same events the recovery's own pages see, laid out as a
/// line a module reads from its events file. One line is one event; the
/// module asks [`Context::events`] for an iterator rather than opening the
/// file itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A press at a point, or the finger leaving the panel.
    Touch { x: u32, y: u32, down: bool },
    /// A key going down, or coming back up.
    Key { name: String, down: bool },
    /// The page was left and the module should stop.
    Stop,
}

impl Event {
    /// Write this event as the line Skyward reads.
    pub fn to_line(&self) -> String {
        match self {
            Self::Touch { x, y, down } => format!("touch {x} {y} {}", u8::from(*down)),
            Self::Key { name, down } => format!("key {name} {}", u8::from(*down)),
            Self::Stop => "stop".to_string(),
        }
    }

    /// Read an event from a line. An unrecognised line is none, so a new
    /// kind of event sent by a newer recovery does not break an older
    /// module: it simply has no meaning for it.
    pub fn from_line(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        match words.next()? {
            "touch" => {
                let x = words.next()?.parse().ok()?;
                let y = words.next()?.parse().ok()?;
                let down = words.next()? == "1";
                Some(Self::Touch { x, y, down })
            }
            "key" => {
                let name = words.next()?.to_string();
                let down = words.next()? == "1";
                Some(Self::Key { name, down })
            }
            "stop" => Some(Self::Stop),
            _ => None,
        }
    }
}

/// One setting a module declares on its own page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ManifestField {
    pub key: String,
    pub label: String,
    pub default: String,
}

/// An iterator over the event lines an interactive module has received.
///
/// It reads one line at a time and stops when there is nothing more for
/// now. A module that wants to wait for the next event calls this again
/// after a short sleep; the recovery writes to the same file as events
/// happen.
pub struct EventLines {
    reader: Option<io::BufReader<fs::File>>,
    /// Shared with the context, so a new reader starts where the last
    /// one stopped rather than replaying the whole file.
    pos: Rc<RefCell<u64>>,
}

impl Iterator for EventLines {
    type Item = Event;

    fn next(&mut self) -> Option<Self::Item> {
        use std::io::{BufRead, Seek, SeekFrom};
        let reader = self.reader.as_mut()?;
        let start = *self.pos.borrow();
        if reader.seek(SeekFrom::Start(start)).is_err() { return None; }
        let mut line = String::new();
        let taken = reader.read_line(&mut line).ok()?;
        if taken == 0 { return None; }
        *self.pos.borrow_mut() = start + taken as u64;
        Event::from_line(line.trim_end())
    }
}

/// Say a line to whoever is reading this module's output, flushing it so
/// the page sees it as it happens rather than at the end.
pub fn say(line: &str) {
    let _ = io::stdout().flush();
    println!("{line}");
    let _ = io::stdout().flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn settings_are_read_by_their_key_without_the_prefix() {
        let ctx = Context::new(map(&[("url", "https://example.test/a"), ("path", "")]), vec!["/sdcard/a.png".into(), "extra".into()]);
        assert_eq!(ctx.setting("url"), Some("https://example.test/a"));
        assert_eq!(ctx.setting_or("path", "/default"), "");
        assert_eq!(ctx.setting_or("missing", "/default"), "/default");
        assert_eq!(ctx.first_arg(), Some("/sdcard/a.png"));
        assert_eq!(ctx.args().len(), 2);
    }

    #[test]
    fn keys_are_case_insensitive_like_the_environment_is() {
        let ctx = Context::new(map(&[("url", "a")]), Vec::new());
        assert_eq!(ctx.setting("URL"), Some("a"));
        assert_eq!(ctx.setting("Url"), Some("a"));
    }

    #[test]
    fn a_manifest_written_for_interface_one_still_parses() {
        let text = r#"{"id":"view","name":"Picture viewer","api_version":1,"entry":"view","capabilities":["open:picture"]}"#;
        let manifest = Manifest::parse(text).unwrap();
        assert_eq!(manifest.id, "view");
        assert_eq!(manifest.api_version, 1);
        assert!(manifest.offers("open:picture"));
        assert!(!manifest.offers("download"));
        assert!(manifest.config.is_empty(), "a field left out is empty, not an error");
        assert!(manifest.access.is_empty(), "an access left out is empty here; the recovery applies its own default");
    }

    #[test]
    fn a_manifest_with_settings_and_a_written_version_parses() {
        let text = r#"{"id":"download","name":"Downloader","version":"1.0","api_version":1,"entry":"download","config":[{"key":"url","label":"Address","default":""}],"access":"data"}"#;
        let manifest = Manifest::parse(text).unwrap();
        assert_eq!(manifest.version, "1.0");
        assert_eq!(manifest.access, "data");
        assert_eq!(manifest.config.len(), 1);
        assert_eq!(manifest.config[0].key, "url");
        assert_eq!(manifest.config[0].label, "Address");
    }

    #[test]
    fn a_frame_signal_is_a_plain_line() {
        // The page treats any line other than @frame as words, and @frame
        // as the signal to read the frame file. Keep it unmistakable.
        assert_eq!(FRAME_SIGNAL, "@frame");
        assert_eq!(Event::from_line(FRAME_SIGNAL), None, "the signal is not an event");
    }

    #[test]
    fn events_round_trip_as_lines() {
        for event in [
            Event::Touch { x: 12, y: 34, down: true },
            Event::Touch { x: 0, y: 9, down: false },
            Event::Key { name: "back".into(), down: true },
            Event::Stop,
        ] {
            let line = event.to_line();
            assert_eq!(Event::from_line(&line), Some(event), "{line} reads back as itself");
        }
    }

    #[test]
    fn an_unknown_event_line_is_passed_over_not_obeyed() {
        assert_eq!(Event::from_line("gesture 1 2"), None);
        assert_eq!(Event::from_line("touch x y 1"), None);
        assert_eq!(Event::from_line(""), None);
    }

    #[test]
    fn a_new_reader_does_not_replay_events_already_seen() {
        // The page appends event lines to one file. A module asks for a new
        // reader each time it wakes; it must carry on from where it last
        // got to, not read the whole file again. This test drives the shared
        // position directly with a temp file, standing in for /in/events.
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("events");
        fs::write(&at, "touch 1 2 1\nkey back 1\n").unwrap();

        let ctx = Context::new(BTreeMap::new(), Vec::new());
        // Point the context's reader at the temp file by reading it through
        // a fresh EventLines whose file is the one under test.
        let reader = fs::File::open(&at).unwrap();
        let mut lines = EventLines { reader: Some(io::BufReader::new(reader)), pos: Rc::clone(&ctx.event_pos) };
        assert_eq!(lines.next(), Some(Event::Touch { x: 1, y: 2, down: true }));
        assert_eq!(lines.next(), Some(Event::Key { name: "back".into(), down: true }));
        assert_eq!(lines.next(), None);

        // More events arrive, appended by the page.
        fs::OpenOptions::new().append(true).open(&at).unwrap().write_all(b"stop\n").unwrap();
        // A new reader takes over at the same position: only the new event.
        let reader = fs::File::open(&at).unwrap();
        let mut again = EventLines { reader: Some(io::BufReader::new(reader)), pos: Rc::clone(&ctx.event_pos) };
        assert_eq!(again.next(), Some(Event::Stop), "only what was not seen before");
        assert_eq!(again.next(), None, "old events are not replayed");
    }

    #[test]
    fn lifecycle_and_dependency_declarations_are_read() {
        let text = r#"{"id":"x","name":"X","api_version":1,"entry":"x","hooks":["on_boot","on_file:text"],"depends":["view"],"calls":["download"]}"#;
        let manifest = Manifest::parse(text).unwrap();
        assert_eq!(manifest.id, "x");
        assert!(manifest.has_hook("on_boot"));
        assert!(manifest.on_file("text"));
        assert!(!manifest.on_file("code"));
        assert_eq!(manifest.depends, vec!["view"]);
        assert!(manifest.may_call("download"));
        assert!(!manifest.may_call("view"));
    }

    #[test]
    fn a_call_puts_the_name_first_then_each_word() {
        assert_eq!(encode_call("view", &["/sdcard/a.png", "fit"]), "view\n/sdcard/a.png\nfit\n");
        assert_eq!(encode_call("clock", &[]), "clock\n");
    }

}
