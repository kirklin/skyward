//! The interface a Skyward module is written against.
//!
//! A module is started with three things: its settings, as environment
//! variables named for the keys its `main.json` declared; a socket, whose
//! number is in [`wire::SOCKET_ENV`]; and a buffer, whose number is in
//! [`wire::FRAME_ENV`], that holds the three frames it draws.
//!
//! Nothing is polled and nothing is a file. Words, pages, asks, answers and
//! events are messages over the socket, and the socket says where one ends,
//! so a module that prints a line beginning with `@` can no longer be
//! mistaken for one that is asking for something. Pixels go into the shared
//! buffer, and a frame costs a message of twenty-four bytes.
//!
//! A module run without Skyward has no socket and no buffer: it still reads
//! its settings, it still prints, and everything it would have sent is
//! dropped, so the same program runs under a terminal.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::env;
use std::fs;
use std::io;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub use skyward_addon::wire::{self, Message, Rect, Shape};
pub use skyward_addon::{page, Manifest};

/// What every setting variable begins with.
const SETTING_PREFIX: &str = "SKYWARD_";

/// The `SKYWARD_*` names that are not settings: where the socket is, how
/// large the panel is, and where the names of the network are looked up.
/// They reach a module the same way its settings do, and are not its own.
const NOT_SETTINGS: [&str; 6] = ["fps", "socket", "frame", "width", "height", "dns"];


/// How long an ask waits for its answer before giving up. A call starts
/// another module and waits for it to end, so it is given longer than a
/// service of the recovery's own.
const ASK_WAIT: Duration = Duration::from_secs(30);
const CALL_WAIT: Duration = Duration::from_secs(300);

/// What a module says to Skyward, and what Skyward says back.
///
/// Every method that says something is a message and returns at once but
/// for [`Context::request`] and [`Context::call`], which wait for an answer
/// carrying the number they asked under.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    settings: BTreeMap<String, String>,
    args: Vec<String>,
    link: Link,
}

impl Context {
    /// Read what Skyward gave this run: every `SKYWARD_*` value is a
    /// setting, the rest of the arguments are the words it was run with,
    /// and the socket and buffer numbers are where Skyward says they are.
    pub fn from_env() -> Self {
        let settings = env::vars()
            .filter_map(|(key, value)| {
                let name = key.strip_prefix(SETTING_PREFIX)?.to_ascii_lowercase();
                match NOT_SETTINGS.contains(&name.as_str()) {
                    true => None,
                    false => Some((name, value)),
                }
            })
            .collect();
        let args = env::args().skip(1).collect();
        Self { settings, args, link: Link::from_env() }
    }

    /// Make a context from values already in hand, with nothing to talk to:
    /// what a test or a program run by hand needs.
    pub fn new(settings: BTreeMap<String, String>, args: Vec<String>) -> Self {
        Self { settings, args, link: Link::default() }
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

    /// The words the module was run with, after its own name.
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// The first word it was run with, when it was given one that is not
    /// blank.
    pub fn first_arg(&self) -> Option<&str> {
        self.args.first().map(String::as_str).filter(|word| !word.trim().is_empty())
    }

    /// The size of the panel a module draws for, when it was told one.
    pub fn shape(&self) -> Option<Shape> {
        self.link.shape
    }

    /// How many frames a second the page will show, when the module
    /// declared a rate. A module drawing faster than this only makes work
    /// the page throws away; [`Context::behind`] says when it has drawn
    /// more than the page has taken.
    pub fn fps(&self) -> Option<u32> {
        env::var(wire::FPS_ENV).ok().and_then(|text| text.parse().ok())
    }

    /// Say a line for whoever is looking at the module's page.
    ///
    /// A module run without Skyward prints it instead, so the same line is
    /// seen either way.
    pub fn say(&self, line: &str) {
        if !self.link.say(line) {
            println!("{line}");
        }
    }

    /// The page the module's own words are laid out on, replaced whole each
    /// time it is drawn: what a module that says what its page holds sends.
    pub fn draw_page(&self, page: &page::Page) -> Result<(), String> {
        if !page.fits() {
            return Err("the page holds more than a page may: shorten it, or draw your own".to_string());
        }
        self.link.send(Message::Page(page.clone())).map_err(|e| format!("say what the page holds: {e}"))
    }

    /// Draw the whole of a frame, from pixels red first, one byte each.
    pub fn draw_frame(&self, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        self.link.draw(Rect::whole(width, height), width, rgba)
    }

    /// Draw part of a frame, leaving the rest as it was: what a module that
    /// changes a line or a corner of the page sends rather than the screen.
    ///
    /// The pixels are `rect.w` by `rect.h`, red first, one byte each, from
    /// the rectangle's own top left corner.
    pub fn draw_part(&self, rect: Rect, rgba: &[u8]) -> Result<(), String> {
        let shape = self.link.shape.ok_or_else(|| "no panel to draw part of".to_string())?;
        self.link.draw(rect, shape.width, rgba)
    }

    /// How many frames have been drawn that Skyward has not taken yet.
    ///
    /// A module that draws faster than the page is read is drawing frames
    /// nobody sees: one that waits while this is above two draws only what
    /// will be shown.
    pub fn behind(&self) -> u64 {
        self.link.shared.as_ref().map_or(0, |shared| shared.borrow().behind())
    }

    /// Leave the one picture the page shows once the module has ended, for
    /// a module whose whole answer is an image.
    pub fn draw(&self, png: &[u8]) -> io::Result<PathBuf> {
        let at = self.picture_path();
        if let Some(parent) = at.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&at, png)?;
        Ok(at)
    }

    /// Where the picture [`Context::draw`] writes is read back from.
    ///
    /// A module the image carries cannot write into its own folder, so it
    /// writes the picture into the folder it alone may write instead.
    pub fn picture_path(&self) -> PathBuf {
        let own = PathBuf::from(skyward_addon::PICTURE);
        let writable = own.parent().is_some_and(|parent| parent.exists() || fs::create_dir_all(parent).is_ok());
        match writable {
            true => own,
            false => self.private().join("screen.png"),
        }
    }

    /// Ask Skyward for one of its services and wait for the answer.
    ///
    /// The module must name the service in `services` in its `main.json`; a
    /// refusal comes back as the error, so a module that is turned down
    /// learns why rather than waiting for nothing.
    pub fn request(&self, service: &str, ask: &str) -> Result<String, String> {
        let id = self.link.ask(Message::Request { id: 0, service: service.to_string(), ask: ask.to_string() }, ASK_WAIT)?;
        Ok(id)
    }

    /// Ask Skyward to run another module with these words and wait for what
    /// it prints.
    ///
    /// The module must name `id` in `calls` in its `main.json`. The other
    /// module starts with the defaults its own manifest declares, not with
    /// what the owner set on its page: a call is a job for a tool, not a way
    /// into another module's settings.
    pub fn call(&self, id: &str, args: &[&str]) -> Result<String, String> {
        let message = Message::Call { id: 0, module: id.to_string(), args: args.iter().map(|arg| (*arg).to_string()).collect() };
        self.link.ask(message, CALL_WAIT)
    }

    /// Say something for the modules listening to `topic`.
    ///
    /// Nothing is waited for: saying something is not asking, and a module
    /// with nothing to say does not hold the ones that listen.
    pub fn publish(&self, topic: &str, line: &str) -> Result<(), String> {
        self.link.send(Message::Publish { topic: topic.to_string(), line: line.to_string() }).map_err(|e| format!("say it on {topic}: {e}"))
    }

    /// The events that have arrived and not been read, oldest first.
    ///
    /// This does not wait: a module that wants the next event calls
    /// [`Context::next_event`], which does.
    pub fn events(&self) -> Vec<String> {
        self.link.take_events()
    }

    /// Wait up to `wait` for the next event, or give none when none came.
    pub fn next_event(&self, wait: Duration) -> Option<String> {
        self.link.next_event(wait)
    }

    /// The next thing said on a topic this module listens to, and which
    /// topic it was said on.
    pub fn next_bus(&self, wait: Duration) -> Option<(String, String)> {
        self.link.next_bus(wait)
    }

    /// Whether Skyward has asked this module to stop.
    ///
    /// A module that stops of its own accord leaves what it was doing in a
    /// state it chose — a file closed, a partition unmounted — rather than
    /// being stopped where it stood. One that never looks is stopped anyway
    /// once its time is up.
    pub fn stopping(&self) -> bool {
        self.link.stopping()
    }

    /// The folder this module alone may write, which outlives the run.
    pub fn private(&self) -> PathBuf {
        env::var_os(skyward_addon::PRIVATE_ENV).map_or_else(|| PathBuf::from("."), PathBuf::from)
    }
}

/// What a module has of Skyward: the socket it talks over and the buffer it
/// draws into. None of it when the module was run by hand.
#[derive(Debug, Clone, Default)]
struct Link {
    shared: Option<Rc<RefCell<Wire>>>,
    shape: Option<Shape>,
}

impl PartialEq for Link {
    /// Two handles are the same when they are the same run: a context that
    /// was cloned shares the socket, and one made by hand shares nothing.
    fn eq(&self, other: &Self) -> bool {
        match (&self.shared, &other.shared) {
            (Some(mine), Some(theirs)) => Rc::ptr_eq(mine, theirs),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Eq for Link {}

impl Link {
    /// Take the socket and the buffer Skyward says it gave this run.
    fn from_env() -> Self {
        let Some(fd) = env::var(wire::SOCKET_ENV).ok().and_then(|text| text.parse::<RawFd>().ok()) else {
            return Self::default();
        };
        let shape = env::var(wire::WIDTH_ENV)
            .ok()
            .and_then(|text| text.parse::<u32>().ok())
            .zip(env::var(wire::HEIGHT_ENV).ok().and_then(|text| text.parse::<u32>().ok()))
            .map(|(width, height)| Shape { width, height });
        let frame = env::var(wire::FRAME_ENV).ok().and_then(|text| text.parse::<RawFd>().ok());
        Self { shared: Some(Rc::new(RefCell::new(Wire::new(fd, frame, shape)))), shape }
    }

    fn send(&self, message: Message) -> io::Result<()> {
        match &self.shared {
            Some(wire) => wire.borrow_mut().send(&message),
            None => Ok(()),
        }
    }

    /// Say a line, saying whether there was anyone to say it to.
    fn say(&self, line: &str) -> bool {
        self.send(Message::Log(line.to_string())).is_ok() && self.shared.is_some()
    }

    /// Put pixels in the buffer and say which part of the frame they are.
    fn draw(&self, rect: Rect, width: u32, rgba: &[u8]) -> Result<(), String> {
        let Some(shared) = &self.shared else { return Ok(()) };
        let mut wire = shared.borrow_mut();
        wire.draw(rect, width, rgba)
    }

    /// Send an ask and wait for the answer carrying its number.
    fn ask(&self, message: Message, wait: Duration) -> Result<String, String> {
        let Some(shared) = &self.shared else { return Err("no Skyward to ask: this was run by hand".to_string()) };
        let (id, numbered) = shared.borrow_mut().number(message);
        shared.borrow_mut().send(&numbered).map_err(|e| format!("ask: {e}"))?;
        let deadline = Instant::now() + wait;
        loop {
            if let Some(answer) = shared.borrow_mut().take_answer(id) {
                return answer;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the ask took too long to answer".to_string());
            }
            shared.borrow_mut().wait(left.min(Duration::from_millis(200)));
        }
    }

    fn take_events(&self) -> Vec<String> {
        self.shared.as_ref().map(|shared| shared.borrow_mut().take_events()).unwrap_or_default()
    }

    fn next_event(&self, wait: Duration) -> Option<String> {
        let shared = self.shared.as_ref()?;
        let deadline = Instant::now() + wait;
        loop {
            if let Some(event) = shared.borrow_mut().events.pop_front() {
                return Some(event);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            shared.borrow_mut().wait(left);
        }
    }

    fn next_bus(&self, wait: Duration) -> Option<(String, String)> {
        let shared = self.shared.as_ref()?;
        let deadline = Instant::now() + wait;
        loop {
            if let Some(said) = shared.borrow_mut().bus.pop_front() {
                return Some(said);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            shared.borrow_mut().wait(left);
        }
    }

    fn stopping(&self) -> bool {
        let Some(shared) = &self.shared else { return false };
        let stopping = shared.borrow().stop;
        if !stopping {
            shared.borrow_mut().wait(Duration::ZERO);
        }
        shared.borrow().stop
    }
}

/// One run's socket and buffer, and what has been heard but not yet read.
#[derive(Debug)]
struct Wire {
    /// The socket Skyward is on.
    socket: RawFd,
    /// The buffer both sides draw frames in, when there is one.
    frame: Option<RawFd>,
    shape: Option<Shape>,
    /// How many frames this module has finished.
    seq: u64,
    /// What has arrived and not been read.
    events: VecDeque<String>,
    bus: VecDeque<(String, String)>,
    answers: HashMap<u32, Result<String, String>>,
    /// Whether Skyward has asked this module to stop.
    stop: bool,
    /// The number the next ask is given, so that an answer says which ask
    /// it belongs to.
    next: u32,
    /// Where a message is read into before it is looked at.
    buf: Vec<u8>,
}

impl Wire {
    fn new(socket: RawFd, frame: Option<RawFd>, shape: Option<Shape>) -> Self {
        Self {
            socket,
            frame,
            shape,
            seq: 0,
            events: VecDeque::new(),
            bus: VecDeque::new(),
            answers: HashMap::new(),
            stop: false,
            next: 1,
            buf: vec![0u8; wire::MOST_MESSAGE],
        }
    }

    /// Send one message, whole: the socket keeps the boundary, so nothing
    /// here has to be framed or escaped.
    fn send(&mut self, message: &Message) -> io::Result<()> {
        let bytes = message.encode();
        if bytes.len() > wire::MOST_MESSAGE {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a message larger than a message may be"));
        }
        let sent = unsafe { libc::send(self.socket, bytes.as_ptr().cast(), bytes.len(), 0) };
        match sent {
            -1 => Err(io::Error::last_os_error()),
            n if n as usize == bytes.len() => Ok(()),
            _ => Err(io::Error::new(io::ErrorKind::WriteZero, "the message was cut short")),
        }
    }

    /// Give an ask a number, so that the answer to it can be told from the
    /// answer to another asked at the same time.
    fn number(&mut self, message: Message) -> (u32, Message) {
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        let numbered = match message {
            Message::Request { service, ask, .. } => Message::Request { id, service, ask },
            Message::Call { module, args, .. } => Message::Call { id, module, args },
            other => other,
        };
        (id, numbered)
    }

    /// Put a rectangle of pixels into the frame about to be shown, then say
    /// the frame is ready.
    ///
    /// The pixels are written where they belong in the frame, so a module
    /// that redraws one line copies one line and not a screen.
    fn draw(&mut self, rect: Rect, width: u32, rgba: &[u8]) -> Result<(), String> {
        let shape = self.shape.ok_or_else(|| "no panel to draw on: this was run by hand".to_string())?;
        if !rect.fits(shape.width, shape.height) {
            return Err(format!("{}x{} at {},{} is not on a {}x{} panel", rect.w, rect.h, rect.x, rect.y, shape.width, shape.height));
        }
        let want = rect.w as usize * rect.h as usize * 4;
        if rgba.len() < want {
            return Err(format!("{}x{} needs {} bytes, not {}", rect.w, rect.h, want, rgba.len()));
        }
        let Some(frame) = self.frame else { return Err("no frame buffer: this was run by hand".to_string()) };
        let seq = self.seq + 1;
        let slot = wire::slot_of(seq);
        let base = wire::FRAME_HEAD + slot * shape.slot();
        let stride = shape.stride();
        // One write for the whole rectangle when it is a row of the frame,
        // and one per row when it is a band of them: a row of a frame is
        // contiguous, and a band of them is not.
        let written = if rect.w == width && rect.x == 0 {
            let at = base + rect.y as usize * stride;
            put(frame, at, &rgba[..want])
        } else {
            let mut done = 0usize;
            for row in 0..rect.h as usize {
                let at = base + (rect.y as usize + row) * stride + rect.x as usize * 4;
                match put(frame, at, &rgba[done..done + rect.w as usize * 4]) {
                    Ok(()) => done += rect.w as usize * 4,
                    Err(e) => return Err(format!("write the frame: {e}")),
                }
            }
            Ok(())
        };
        written.map_err(|e| format!("write the frame: {e}"))?;
        self.seq = seq;
        put(frame, 16, &seq.to_le_bytes()).map_err(|e| format!("say how far the frames have come: {e}"))?;
        self.send(&Message::Frame { seq, rect }).map_err(|e| format!("say the frame is ready: {e}"))
    }

    /// Wait up to `wait` for something to arrive, and read what did.
    fn wait(&mut self, wait: Duration) {
        let mut poll = libc::pollfd { fd: self.socket, events: libc::POLLIN, revents: 0 };
        let ms = wait.as_millis().min(i32::MAX as u128) as i32;
        let ready = unsafe { libc::poll(&mut poll, 1, ms) };
        if ready <= 0 {
            return;
        }
        self.read();
    }

    /// Read every message that is waiting, keeping the ones a module reads
    /// later and dropping the ones it has no use for.
    fn read(&mut self) {
        loop {
            let got = unsafe { libc::recv(self.socket, self.buf.as_mut_ptr().cast(), self.buf.len(), libc::MSG_DONTWAIT) };
            if got <= 0 {
                return;
            }
            let Some(message) = Message::decode(&self.buf[..got as usize]) else { continue };
            match message {
                Message::Event(line) => self.events.push_back(line),
                Message::Bus { topic, line } => self.bus.push_back((topic, line)),
                Message::Answer { id, ok, text } => {
                    self.answers.insert(id, if ok { Ok(text) } else { Err(text) });
                }
                Message::Stop => self.stop = true,
                _ => {}
            }
        }
    }

    /// How many frames this module has drawn that Skyward has not taken:
    /// a module far ahead of it is drawing frames nobody looks at, and is
    /// better off waiting than drawing them.
    fn behind(&self) -> u64 {
        let Some(frame) = self.frame else { return 0 };
        let mut head = [0u8; 32];
        match get(frame, 0, &mut head) {
            Ok(()) => self.seq.saturating_sub(wire::consumed_of(&head)),
            Err(_) => 0,
        }
    }

    fn take_answer(&mut self, id: u32) -> Option<Result<String, String>> {
        self.answers.remove(&id)
    }

    fn take_events(&mut self) -> Vec<String> {
        self.read();
        self.events.drain(..).collect()
    }
}

/// Write `bytes` at `at` in the file `fd`.
fn put(fd: RawFd, at: usize, bytes: &[u8]) -> io::Result<()> {
    let mut done = 0usize;
    while done < bytes.len() {
        let wrote = unsafe {
            libc::pwrite(fd, bytes[done..].as_ptr().cast(), bytes.len() - done, (at + done) as libc::off_t)
        };
        match wrote {
            -1 => return Err(io::Error::last_os_error()),
            0 => return Err(io::Error::new(io::ErrorKind::WriteZero, "nothing was written")),
            n => done += n as usize,
        }
    }
    Ok(())
}

/// Read `into.len()` bytes from `at` in the file `fd`.
fn get(fd: RawFd, at: usize, into: &mut [u8]) -> io::Result<()> {
    let mut done = 0usize;
    while done < into.len() {
        let read = unsafe {
            libc::pread(fd, into[done..].as_mut_ptr().cast(), into.len() - done, (at + done) as libc::off_t)
        };
        match read {
            -1 => return Err(io::Error::last_os_error()),
            0 => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the buffer is shorter than it says")),
            n => done += n as usize,
        }
    }
    Ok(())
}

/// One thing the page sent an interactive module.
///
/// The line is what Skyward writes; these are the shapes it takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A finger on the panel, at a place on it.
    Touch { x: u32, y: u32, down: bool },
    /// A key of the phone, held down or let go.
    Key { key: String, down: bool },
    /// Something a page of Skyward's own said, in its own word.
    Act(String),
    /// A setting typed on the module's page.
    Set { key: String, value: String },
}

impl Event {
    /// What the line says, or none when it says nothing this knows.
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
                let key = words.next()?.to_string();
                let down = words.next()? == "1";
                Some(Self::Key { key, down })
            }
            "act" => Some(Self::Act(words.collect::<Vec<_>>().join(" "))),
            "set" => {
                let key = words.next()?.to_string();
                Some(Self::Set { key, value: words.collect::<Vec<_>>().join(" ") })
            }
            _ => None,
        }
    }
}

/// Say a line to whoever is reading this module's output, flushing it so it
/// is seen as it happens rather than at the end.
pub fn say(line: &str) {
    use std::io::Write;
    let _ = io::stdout().flush();
    println!("{line}");
    let _ = io::stdout().flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(key, value)| ((*key).to_string(), (*value).to_string())).collect()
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
    fn a_run_by_hand_has_no_panel_and_says_nothing() {
        let ctx = Context::new(map(&[]), Vec::new());
        assert_eq!(ctx.shape(), None);
        assert!(ctx.events().is_empty());
        assert_eq!(ctx.next_event(Duration::ZERO), None);
        assert!(!ctx.stopping());
        assert!(ctx.draw_frame(2, 2, &[0; 16]).is_ok(), "a frame nobody shows is dropped, not refused");
        assert!(ctx.request("host.time", "").is_err(), "there is no one to ask");
        assert!(ctx.publish("topic", "line").is_ok(), "saying something with no one listening is not a failure");
        assert_eq!(ctx.behind(), 0);
    }

    #[test]
    fn a_page_too_long_for_a_page_is_refused_rather_than_cut() {
        let ctx = Context::new(map(&[]), Vec::new());
        let mut page = page::Page::default();
        page.nodes = (0..=page::MOST_NODES).map(|_| page::Node::Note { text: "x".into() }).collect();
        assert!(ctx.draw_page(&page).is_err());
    }

    #[test]
    fn a_socket_carries_words_and_a_buffer_carries_pixels() {
        use std::os::fd::IntoRawFd;
        use std::os::unix::fs::FileExt;

        let mut ends = [0i32; 2];
        let made = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, ends.as_mut_ptr()) };
        assert_eq!(made, 0, "a socket for the two sides to talk over");
        let shape = Shape { width: 4, height: 2 };
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("frame");
        let file = fs::File::create(&at).unwrap();
        file.set_len(shape.total() as u64).unwrap();
        let mut head = vec![0u8; wire::FRAME_HEAD];
        wire::write_head(&mut head, shape);
        file.write_all_at(&head, 0).unwrap();
        let verifier = fs::File::options().read(true).open(&at).unwrap();
        let module_file = fs::File::options().read(true).write(true).open(&at).unwrap();

        let mut host = Wire::new(ends[0], Some(file.into_raw_fd()), Some(shape));
        let mut module = Wire::new(ends[1], Some(module_file.into_raw_fd()), Some(shape));

        // What a module says is one message, even when it begins like a
        // signal: nothing is parsed out of a stream of printed lines.
        module.send(&Message::Log("hello @frame".into())).unwrap();
        let mut buf = [0u8; 1024];
        let got = unsafe { libc::recv(ends[0], buf.as_mut_ptr().cast(), buf.len(), 0) };
        assert!(got > 0);
        assert_eq!(Message::decode(&buf[..got as usize]), Some(Message::Log("hello @frame".into())));

        // An event and an answer pushed by the host wait for the module,
        // and the answer is told from the ask by its number.
        host.send(&Message::Event("touch 3 4 1".into())).unwrap();
        host.send(&Message::Answer { id: 7, ok: true, text: "now".into() }).unwrap();
        module.read();
        assert_eq!(module.events.pop_front(), Some("touch 3 4 1".into()));
        assert_eq!(module.take_answer(7), Some(Ok("now".into())));

        // A band of a frame lands in the second slot at the right rows.
        let pixels: Vec<u8> = (1..=16u8).collect();
        module.draw(Rect { x: 1, y: 0, w: 2, h: 2 }, 4, &pixels).unwrap();
        let base = wire::FRAME_HEAD + wire::slot_of(1) * shape.slot();
        let mut row = [0u8; 4];
        verifier.read_exact_at(&mut row, (base + 4) as u64).unwrap();
        assert_eq!(row, [1, 2, 3, 4]);
        verifier.read_exact_at(&mut row, (base + shape.stride() + 4) as u64).unwrap();
        assert_eq!(row, [9, 10, 11, 12]);
        let mut seq = [0u8; 8];
        verifier.read_exact_at(&mut seq, 16).unwrap();
        assert_eq!(u64::from_le_bytes(seq), 1);
    }

    #[test]
    fn an_event_line_becomes_the_shape_it_says() {
        assert_eq!(Event::from_line("touch 10 20 1"), Some(Event::Touch { x: 10, y: 20, down: true }));
        assert_eq!(Event::from_line("touch 0 0 0"), Some(Event::Touch { x: 0, y: 0, down: false }));
        assert_eq!(Event::from_line("key back 0"), Some(Event::Key { key: "back".into(), down: false }));
        assert_eq!(Event::from_line("act go"), Some(Event::Act("go".into())));
        assert_eq!(Event::from_line("set url example.test"), Some(Event::Set { key: "url".into(), value: "example.test".into() }));
        assert_eq!(Event::from_line("what"), None);
    }
}
