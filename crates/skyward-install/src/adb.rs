//! The phone's side of the adb protocol, as much as `adb sideload` needs:
//! the connection handshake, the sideload-host stream, and the block
//! requests that pull a package from the computer a piece at a time.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

pub const SYNC: u32 = 0x434e_5953;
pub const CNXN: u32 = 0x4e58_4e43;
pub const AUTH: u32 = 0x4854_5541;
pub const OPEN: u32 = 0x4e45_504f;
pub const OKAY: u32 = 0x5941_4b4f;
pub const CLSE: u32 = 0x4553_4c43;
pub const WRTE: u32 = 0x4554_5257;
pub const STLS: u32 = 0x534c_5453;

/// Protocol versions: the older one checksums every payload.
pub const VERSION_MIN: u32 = 0x0100_0000;
pub const VERSION: u32 = 0x0100_0001;

/// The largest payload this side takes.
pub const MAX_PAYLOAD: u32 = 1024 * 1024;

pub const HEADER_LEN: usize = 24;

/// Sent in place of a block number once the package has been read; the
/// computer then reports how much it sent and exits. In rescue, where the
/// computer stays for another command, the other is sent for work that
/// failed.
pub const DONE: &[u8; 8] = b"DONEDONE";
pub const FAILED: &[u8; 8] = b"FAILFAIL";

/// The most taken from the USB endpoint in one read.
const READ_CHUNK: usize = 16 * 1024;

/// The block sizes the package can be served in, and the most blocks: a
/// read never spans more than two blocks, and every block's hash is kept.
pub const MIN_BLOCK: u32 = 4096;
pub const MAX_BLOCK: u32 = 4 << 20;
pub const MAX_BLOCKS: u64 = 1 << 18;

/// The stream this side opens; the only one there is.
const LOCAL_ID: u32 = 1;

/// Who may connect where the cable is not there to say it, as over a
/// network: the computer signs a token with its key, and is answered only
/// once the key is one allowed, or the screen allows it.
pub struct Gate {
    /// The keys allowed so far.
    pub allowed: Vec<crate::auth::Key>,
    /// Whether a key the computer offers, not allowed yet, is allowed: what
    /// the screen says, which may take its time.
    decide: Box<dyn FnMut(&crate::auth::Key) -> bool + Send>,
    /// Where tokens come from: the kernel's random numbers, but in tests.
    tokens: Box<dyn FnMut() -> io::Result<[u8; crate::auth::TOKEN_LEN]> + Send>,
    /// The token last sent, which a signature is of.
    token: Option<[u8; crate::auth::TOKEN_LEN]>,
    /// Whether the computer on the connection proved who it is.
    passed: bool,
    /// The computer's CNXN, kept to be answered once it has.
    waiting: Option<Packet>,
}

impl Gate {
    pub fn new(allowed: Vec<crate::auth::Key>, decide: impl FnMut(&crate::auth::Key) -> bool + Send + 'static) -> Gate {
        Gate::with_tokens(allowed, decide, crate::auth::token)
    }

    fn with_tokens(
        allowed: Vec<crate::auth::Key>,
        decide: impl FnMut(&crate::auth::Key) -> bool + Send + 'static,
        tokens: impl FnMut() -> io::Result<[u8; crate::auth::TOKEN_LEN]> + Send + 'static,
    ) -> Gate {
        Gate { allowed, decide: Box::new(decide), tokens: Box::new(tokens), token: None, passed: false, waiting: None }
    }

    /// Whether a computer has proved who it is on this connection.
    pub fn passed(&self) -> bool {
        self.passed
    }
}

#[derive(Debug)]
pub enum Error {
    /// The USB endpoint failed: the cable came out or the function went
    /// away.
    Io(io::Error),
    /// The read was interrupted on purpose, to stop waiting.
    Interrupted,
    /// The computer closed the stream: `adb sideload` was stopped.
    Closed,
    /// The computer's adb is too old to send a package a block at a time.
    OldHost,
    /// The computer broke the protocol.
    Protocol(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "USB: {e}"),
            Error::Interrupted => f.write_str("interrupted"),
            Error::Closed => f.write_str("the computer closed the stream"),
            Error::OldHost => f.write_str("the computer's adb predates sideload-host"),
            Error::Protocol(m) => write!(f, "protocol: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// The header every packet starts with, as adb lays it out.
#[derive(FromBytes, IntoBytes, KnownLayout, Immutable)]
#[repr(C)]
struct Message {
    command: U32,
    arg0: U32,
    arg1: U32,
    data_length: U32,
    data_check: U32,
    magic: U32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub payload: Vec<u8>,
}

impl Packet {
    pub fn new(command: u32, arg0: u32, arg1: u32, payload: impl Into<Vec<u8>>) -> Packet {
        Packet { command, arg0, arg1, payload: payload.into() }
    }

    /// The packet's header; `version` decides whether it carries the
    /// payload's checksum.
    pub fn header(&self, version: u32) -> [u8; HEADER_LEN] {
        let check = if version < VERSION { checksum(&self.payload) } else { 0 };
        let len = u32::try_from(self.payload.len()).expect("payloads stay under MAX_PAYLOAD");
        let message = Message {
            command: U32::new(self.command),
            arg0: U32::new(self.arg0),
            arg1: U32::new(self.arg1),
            data_length: U32::new(len),
            data_check: U32::new(check),
            magic: U32::new(!self.command),
        };
        message.as_bytes().try_into().expect("a message is HEADER_LEN bytes")
    }
}

/// A header off the wire, with the payload still to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub len: u32,
    pub check: u32,
}

impl Header {
    pub fn parse(bytes: &[u8; HEADER_LEN]) -> Result<Header, Error> {
        let m = Message::read_from_bytes(bytes).expect("a message is HEADER_LEN bytes");
        let (command, magic) = (m.command.get(), m.magic.get());
        if magic != !command {
            return Err(Error::Protocol(format!("magic {magic:#010x} does not match command {command:#010x}")));
        }
        if ![SYNC, CNXN, AUTH, OPEN, OKAY, CLSE, WRTE, STLS].contains(&command) {
            return Err(Error::Protocol(format!("unknown command {command:#010x}")));
        }
        let len = m.data_length.get();
        if len > MAX_PAYLOAD {
            return Err(Error::Protocol(format!("a payload of {len} bytes")));
        }
        Ok(Header { command, arg0: m.arg0.get(), arg1: m.arg1.get(), len, check: m.data_check.get() })
    }
}

/// The payload checksum of the first protocol version: the sum of its
/// bytes.
pub fn checksum(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |sum, &b| sum.wrapping_add(u32::from(b)))
}

/// The modes the phone tells the computer it is in: waiting for `adb
/// sideload`, or for `adb rescue`.
pub const SIDELOAD: &str = "sideload";
pub const RESCUE: &str = "rescue";

/// What the phone answers the computer's CNXN with: the mode it is in, and
/// which product it is.
pub fn banner(mode: &str, name: &str, model: &str, device: &str) -> Vec<u8> {
    format!("{mode}::ro.product.name={name};ro.product.model={model};ro.product.device={device};features={DELAYED_ACK}").into_bytes()
}

/// The feature by which each side of a stream lets the other send up to so
/// many bytes without waiting for an OKAY each time, every OKAY giving back
/// what was taken: without it, the computer sends a block of the package
/// and waits for the phone to take it before the next, the cable idle for a
/// trip there and back with every 64 KiB. adb's server offers it where
/// started with ADB_BURST_MODE=1; adbd always does.
pub const DELAYED_ACK: &str = "delayed_ack";

/// How much the computer may send on a stream before the phone has taken
/// any of it, where acknowledgements are delayed; adbd lets it as much.
pub const WINDOW: u32 = 32 * 1024 * 1024;

/// Whether the computer's CNXN banner, `host::features=a,b,...`, lists
/// `feature`.
pub fn offers(banner: &[u8], feature: &str) -> bool {
    let banner = String::from_utf8_lossy(banner);
    let props = banner.split_once("::").map_or("", |(_, props)| props);
    props
        .trim_end_matches('\0')
        .split(';')
        .filter_map(|prop| prop.strip_prefix("features="))
        .any(|features| features.split(',').any(|f| f == feature))
}

/// A stream the computer opened, not taken yet: its id, and how much the
/// phone may send on it before the computer gives any back, where
/// acknowledgements are delayed.
#[derive(Debug, Clone, Copy)]
pub struct Opened {
    remote: u32,
    window: u32,
}

/// What the computer offers to send: the package's size and the block size
/// it serves it in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub size: u64,
    pub block_size: u32,
}

impl Offer {
    pub fn blocks(&self) -> u64 {
        self.size.div_ceil(u64::from(self.block_size))
    }

    /// The length of block `index`: the last one may be short.
    pub fn block_len(&self, index: u64) -> usize {
        let start = index * u64::from(self.block_size);
        (self.size.saturating_sub(start)).min(u64::from(self.block_size)) as usize
    }

    /// Whether the package can be served as offered.
    pub fn check(&self) -> Result<(), Error> {
        if self.size == 0 {
            return Err(Error::Protocol("an empty package".into()));
        }
        if !(MIN_BLOCK..=MAX_BLOCK).contains(&self.block_size) {
            return Err(Error::Protocol(format!("a block size of {} bytes", self.block_size)));
        }
        if self.blocks() > MAX_BLOCKS {
            return Err(Error::Protocol(format!("{} blocks", self.blocks())));
        }
        Ok(())
    }
}

/// A service the computer asked to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    /// `sideload-host:<size>:<block size>`: send a package block by block.
    SideloadHost(Offer),
    /// `sideload:<size>`: send the whole package in one go, as adb did
    /// before Android 4.4.
    Sideload,
    /// `rescue-install:<size>:<block size>`: send a package block by
    /// block, the computer staying on for another command after it.
    RescueInstall(Offer),
    /// `rescue-getprop:<name>`: what the phone says of itself under that
    /// name, or all of it that rescue answers for an empty name.
    RescueGetprop(String),
    /// `rescue-wipe:<target>:<size>`: erase what `target` names, the
    /// answer padded to `size` bytes.
    RescueWipe { target: String, size: usize },
    /// `reboot:<target>`: leave for that target, or for the system where
    /// it is empty.
    Reboot(String),
    Other(String),
}

pub fn service(payload: &[u8]) -> Service {
    let name = String::from_utf8_lossy(payload.trim_suffix(&[0])).into_owned();
    if let Some(args) = name.strip_prefix("sideload-host:") {
        return offered(args).map_or(Service::Other(name), Service::SideloadHost);
    }
    if let Some(args) = name.strip_prefix("rescue-install:") {
        return offered(args).map_or(Service::Other(name), Service::RescueInstall);
    }
    if let Some(prop) = name.strip_prefix("rescue-getprop:") {
        return Service::RescueGetprop(prop.to_string());
    }
    if let Some(args) = name.strip_prefix("rescue-wipe:") {
        let asked = args
            .split_once(':')
            .and_then(|(target, size)| Some(Service::RescueWipe { target: target.to_string(), size: size.parse().ok()? }));
        return asked.unwrap_or(Service::Other(name));
    }
    if let Some(target) = name.strip_prefix("reboot:") {
        return Service::Reboot(target.to_string());
    }
    if name.starts_with("sideload:") {
        return Service::Sideload;
    }
    Service::Other(name)
}

/// What `adb rescue getprop` may ask of the phone, in the order all of it
/// is given: its charge, under a name of rescue's own, and what its build
/// says of itself.
pub const RESCUE_PROPERTIES: [&str; 10] = [
    BATTERY_LEVEL,
    "ro.build.date.utc",
    "ro.build.fingerprint",
    "ro.build.flavor",
    "ro.build.id",
    "ro.build.product",
    "ro.build.tags",
    "ro.build.version.incremental",
    "ro.product.device",
    "ro.product.vendor.device",
];
pub const BATTERY_LEVEL: &str = "rescue.battery_level";

/// The answer to `rescue-getprop:<asked>`, given what `read` says of each
/// name: the value and a line's end, or for an empty name every value
/// there is as `[name]: [value]` lines. A name rescue does not answer for,
/// or one with no value, is answered with an empty line.
pub fn rescue_getprop(asked: &str, read: impl Fn(&str) -> Option<String>) -> String {
    let answer = match asked {
        "" => RESCUE_PROPERTIES
            .iter()
            .filter_map(|name| read(name).filter(|v| !v.is_empty()).map(|v| format!("[{name}]: [{v}]\n")))
            .collect(),
        name if RESCUE_PROPERTIES.contains(&name) => read(name).map(|v| v + "\n").unwrap_or_default(),
        _ => String::new(),
    };
    if answer.is_empty() {
        "\n".to_string()
    } else {
        answer
    }
}

/// What `rescue-wipe` answers, padded with NULs to the `size` the computer
/// reads.
pub fn rescue_wiped(erased: bool, size: usize) -> Vec<u8> {
    let mut answer = if erased { DONE } else { FAILED }.to_vec();
    answer.resize(size.max(answer.len()), 0);
    answer
}

/// What a service's `<size>:<block size>` offers to send.
fn offered(args: &str) -> Option<Offer> {
    let (size, block_size) = args.split_once(':')?;
    Some(Offer { size: size.parse().ok()?, block_size: block_size.parse().ok()? })
}

/// The USB endpoints the protocol runs over. A read fails with
/// [`io::ErrorKind::Interrupted`] when waiting is to stop, and with
/// [`io::ErrorKind::ConnectionAborted`] when the cable came out.
pub trait Link {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, data: &[u8]) -> io::Result<()>;
    /// The computer on the link proved who it is: a link that limits how
    /// long one that has not may stay, as one over a network does, lets it
    /// stay.
    fn trusted(&mut self) {}
    /// The computer on the link was refused: a link it can come back on
    /// lets it go.
    fn refused(&mut self) {}
}

#[derive(Debug, Clone, Copy)]
struct Stream {
    remote: u32,
    /// Whether the computer has taken the last write, so another may go.
    writable: bool,
    /// Where acknowledgements are delayed, how much more may be written
    /// before the computer gives some back, in place of `writable`; less
    /// than nothing after a write bigger than what was left.
    room: Option<i64>,
    /// The room given as the stream was taken: once `room` is back to it,
    /// the computer has taken everything written.
    granted: Option<i64>,
}

impl Stream {
    fn new(remote: u32, room: Option<i64>) -> Stream {
        Stream { remote, writable: true, room, granted: room }
    }

    /// Whether the computer has taken everything written so far.
    fn all_taken(&self) -> bool {
        match (self.room, self.granted) {
            (Some(room), Some(granted)) => room >= granted,
            _ => self.writable,
        }
    }

    fn may_write(&self) -> bool {
        self.room.map_or(self.writable, |room| room > 0)
    }
}

enum Incoming {
    Data(Vec<u8>),
    /// An OKAY, with what it gives back where acknowledgements are delayed.
    Ready(Option<i32>),
}

/// How many blocks beyond the one being read are asked for ahead while the
/// package is read in order. The computer answers each request in the
/// order it came, so the next blocks are on their way while one is used,
/// and the time a request takes to go there and back is no longer spent
/// once for every block: 512 KiB in blocks of 64 KiB.
pub const AHEAD: usize = 8;

/// As many over a network, whose round trip is longer than the cable's:
/// measured over the WLAN of the S20 FE (2026-12-13), with the computer
/// delaying acknowledgements, 32 blocks brought 49 MB/s, as 64 did.
pub const NETWORK_AHEAD: usize = 32;

/// What came and went on the cable while a package was served, to see how
/// the computer's adb packs the blocks.
#[derive(Default, Clone, Copy)]
pub struct Wire {
    /// Data packets that came, and their bytes.
    pub came: u64,
    pub came_bytes: u64,
    /// Of them, under 64 KiB, 64 KiB, up to 128 KiB, up to 512 KiB, more.
    pub sizes: [u64; 5],
    /// Packets of requests that went, and the requests in them.
    pub asks: u64,
    pub asked: u64,
}

impl Wire {
    fn came(&mut self, len: usize) {
        self.came += 1;
        self.came_bytes += len as u64;
        let at = match len {
            l if l < 65536 => 0,
            65536 => 1,
            l if l <= 128 * 1024 => 2,
            l if l <= 512 * 1024 => 3,
            _ => 4,
        };
        self.sizes[at] += 1;
    }

    /// In a line, for the kernel log.
    pub fn summary(&self) -> String {
        let [small, one, two, eight, more] = self.sizes;
        format!(
            "{} data packets, {} KiB on average (under 64 KiB {small}, 64 KiB {one}, to 128 KiB {two}, to 512 KiB {eight}, more {more}); {} requests in {} packets",
            self.came,
            self.came_bytes / self.came.max(1) / 1024,
            self.asked,
            self.asks,
        )
    }
}

/// A connection to the computer's adb.
pub struct Connection<L> {
    link: L,
    /// What came off the cable, from `inbox_at` on not taken yet: taken
    /// packets are stepped over, not moved out, so what follows them is
    /// moved only once the inbox is empty or half stepped over.
    inbox: Vec<u8>,
    inbox_at: usize,
    chunk: Vec<u8>,
    version: u32,
    banner: Vec<u8>,
    /// Whether the computer delays acknowledgements too, as its CNXN said.
    delayed: bool,
    stream: Option<Stream>,
    /// The package the computer serves, once it has offered one: how many
    /// blocks there are to ask ahead for.
    offer: Option<Offer>,
    /// The blocks asked for and not taken yet, in the order asked, each
    /// with its length.
    asked: VecDeque<(u64, usize)>,
    /// What has come of them so far, in that order, from `arrived_at` on:
    /// a payload of many blocks, as the computer sends where it does not
    /// wait for each to be taken, is taken a block at a time without the
    /// rest moving each time.
    arrived: Vec<u8>,
    arrived_at: usize,
    /// The block read last, to tell a package read in order.
    last: Option<u64>,
    /// Whether the last read followed the one before it, so the blocks
    /// after it are worth asking for ahead.
    in_order: bool,
    /// Where the blocks asked for and not read, and the time blocks took to
    /// come in between reads, are counted.
    dropped: Option<crate::fuse::Fetched>,
    /// What went wrong while a block was brought in between reads, for the
    /// next read to say.
    broken: Option<Error>,
    /// How many blocks are asked for ahead, [`AHEAD`] but for a measurement.
    ahead: usize,
    /// Whether the blocks asked for ahead together go in one packet.
    batch: bool,
    wire: Wire,
    /// Who may connect, where the link does not say it by itself.
    gate: Option<Gate>,
}

impl<L: Link> Connection<L> {
    pub fn new(link: L, banner: Vec<u8>) -> Connection<L> {
        Connection {
            link,
            inbox: Vec::new(),
            inbox_at: 0,
            chunk: vec![0; READ_CHUNK],
            version: VERSION,
            banner,
            delayed: false,
            stream: None,
            offer: None,
            asked: VecDeque::new(),
            arrived: Vec::new(),
            arrived_at: 0,
            last: None,
            in_order: false,
            dropped: None,
            broken: None,
            ahead: AHEAD,
            batch: false,
            wire: Wire::default(),
            gate: None,
        }
    }

    /// Answer only a computer that proves who it is, as [`Gate`] says.
    pub fn guarded(mut self, gate: Gate) -> Connection<L> {
        self.gate = Some(gate);
        self
    }

    /// The gate, with the keys it allowed meanwhile.
    pub fn gate(&self) -> Option<&Gate> {
        self.gate.as_ref()
    }

    /// How many blocks are asked for ahead.
    pub fn ahead(&self) -> usize {
        self.ahead
    }

    /// Ask for `ahead` blocks ahead, in one packet where `batch`: for a
    /// link whose round trip is longer than the cable's, or a measurement.
    pub fn try_asking(&mut self, ahead: usize, batch: bool) {
        self.ahead = ahead.max(1);
        self.batch = batch;
    }

    /// What came and went on the cable so far.
    pub fn wire(&self) -> Wire {
        self.wire
    }

    /// Count the blocks asked for ahead and then not read into `fetched`.
    pub fn count_dropped(&mut self, fetched: crate::fuse::Fetched) {
        self.dropped = Some(fetched);
    }

    /// Forget the blocks asked for: the stream they were asked on is gone.
    fn forget_asked(&mut self) {
        self.broken = None;
        self.in_order = false;
        self.asked.clear();
        self.arrived.clear();
        self.arrived_at = 0;
        self.last = None;
    }

    /// Whether acknowledgements are delayed on this connection, as both
    /// CNXNs offered.
    pub fn delayed(&self) -> bool {
        self.delayed
    }

    /// The endpoints back, once the connection is done with.
    pub fn into_link(self) -> L {
        self.link
    }

    /// What the protocol runs over.
    pub fn link(&self) -> &L {
        &self.link
    }

    /// Fill the inbox to `n` bytes. USB transfers end where the computer
    /// ended its write, so a read can bring part of a packet, several, or
    /// nothing at all.
    fn fill(&mut self, n: usize) -> Result<(), Error> {
        if self.inbox_at > 0 && (self.inbox_at == self.inbox.len() || self.inbox_at >= self.inbox.len() / 2) {
            self.inbox.drain(..self.inbox_at);
            self.inbox_at = 0;
        }
        while self.inbox.len() - self.inbox_at < n {
            let got = match self.link.read(&mut self.chunk) {
                Ok(got) => got,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Err(Error::Interrupted),
                Err(e) => return Err(Error::Io(e)),
            };
            self.inbox.extend_from_slice(&self.chunk[..got]);
        }
        Ok(())
    }

    pub fn receive(&mut self) -> Result<Packet, Error> {
        self.fill(HEADER_LEN)?;
        let at = self.inbox_at;
        let head: [u8; HEADER_LEN] = self.inbox[at..at + HEADER_LEN].try_into().expect("filled above");
        let header = Header::parse(&head)?;
        let len = header.len as usize;
        self.fill(HEADER_LEN + len)?;
        let at = self.inbox_at;
        let payload = self.inbox[at + HEADER_LEN..at + HEADER_LEN + len].to_vec();
        self.inbox_at += HEADER_LEN + len;
        if self.version < VERSION && checksum(&payload) != header.check {
            return Err(Error::Protocol("payload checksum mismatch".into()));
        }
        Ok(Packet::new(header.command, header.arg0, header.arg1, payload))
    }

    pub fn send(&mut self, packet: &Packet) -> Result<(), Error> {
        self.link.write(&packet.header(self.version)).map_err(Error::Io)?;
        if !packet.payload.is_empty() {
            self.link.write(&packet.payload).map_err(Error::Io)?;
        }
        Ok(())
    }

    /// Answer the computer's CNXN: this side's version and largest payload,
    /// and the banner. A new CNXN means the computer's adb started over, so
    /// any stream is gone.
    fn connect(&mut self, cnxn: &Packet) -> Result<(), Error> {
        if cnxn.arg0 < VERSION_MIN {
            return Err(Error::Protocol(format!("version {:#010x}", cnxn.arg0)));
        }
        self.version = cnxn.arg0.min(VERSION);
        self.delayed = offers(&self.banner, DELAYED_ACK) && offers(&cnxn.payload, DELAYED_ACK);
        self.stream = None;
        self.offer = None;
        self.forget_asked();
        if let Some(gate) = self.gate.as_mut() {
            // A computer that starts over proves who it is again.
            gate.passed = false;
            gate.waiting = Some(Packet::new(cnxn.command, cnxn.arg0, cnxn.arg1, cnxn.payload.clone()));
            return self.ask_token();
        }
        self.answer_cnxn()
    }

    fn answer_cnxn(&mut self) -> Result<(), Error> {
        let banner = self.banner.clone();
        self.send(&Packet::new(CNXN, VERSION, MAX_PAYLOAD, banner))
    }

    /// Send the computer a fresh token to sign.
    fn ask_token(&mut self) -> Result<(), Error> {
        let gate = self.gate.as_mut().expect("asked only behind a gate");
        let token = (gate.tokens)().map_err(Error::Io)?;
        gate.token = Some(token);
        self.send(&Packet::new(AUTH, crate::auth::TOKEN, 0, token.to_vec()))
    }

    /// What the computer says to prove who it is: a signature of the token,
    /// taken where an allowed key made it, or a key of its own, taken where
    /// the screen allows it. Anything else, and a key the screen does not
    /// allow, is left unanswered, as adbd leaves it.
    fn authenticate(&mut self, auth: &Packet) -> Result<(), Error> {
        let Some(gate) = self.gate.as_mut() else { return Ok(()) };
        if gate.passed || gate.waiting.is_none() {
            return Ok(());
        }
        let passed = match auth.arg0 {
            crate::auth::SIGNATURE => {
                let Some(token) = gate.token else { return Ok(()) };
                if !gate.allowed.iter().any(|key| key.signed(&token, &auth.payload)) {
                    // The computer tries each of its keys, then sends one.
                    return self.ask_token();
                }
                true
            }
            crate::auth::PUBLIC_KEY => match crate::auth::Key::parse(&auth.payload) {
                Ok(key) if gate.allowed.contains(&key) => false,
                Ok(key) => {
                    let allowed = (gate.decide)(&key);
                    if !allowed {
                        self.link.refused();
                        return Ok(());
                    }
                    gate.allowed.push(key);
                    true
                }
                Err(_) => false,
            },
            _ => false,
        };
        if !passed {
            return Ok(());
        }
        gate.passed = true;
        gate.token = None;
        gate.waiting = None;
        self.link.trusted();
        self.answer_cnxn()
    }

    /// Whether the computer may open streams: it proved who it is, or no
    /// one has to.
    fn let_in(&self) -> bool {
        self.gate.as_ref().is_none_or(|gate| gate.passed)
    }

    /// Answer the computer until it opens sideload-host, and return what it
    /// offers to send. A cable pulled out meanwhile only means waiting for
    /// the computer to come back.
    pub fn accept(&mut self) -> Result<Offer, Error> {
        loop {
            match self.accept_service()? {
                (Service::SideloadHost(offer), opened) => {
                    self.offer = Some(offer);
                    self.forget_asked();
                    self.take(opened)?;
                    return Ok(offer);
                }
                (Service::Sideload, opened) => {
                    self.refuse(opened)?;
                    return Err(Error::OldHost);
                }
                (_, opened) => self.refuse(opened)?,
            }
        }
    }

    /// Answer the computer until it opens a service, and give it with the
    /// stream the computer opened it on.
    pub fn accept_service(&mut self) -> Result<(Service, Opened), Error> {
        loop {
            let p = match self.receive() {
                Ok(p) => p,
                Err(Error::Io(e)) if e.kind() == io::ErrorKind::ConnectionAborted => {
                    self.inbox.clear();
                    self.inbox_at = 0;
                    self.stream = None;
                    continue;
                }
                Err(e) => return Err(e),
            };
            match p.command {
                CNXN => self.connect(&p)?,
                AUTH => self.authenticate(&p)?,
                // Nothing is opened for a computer that has not proved who
                // it is.
                OPEN if !self.let_in() => self.send(&Packet::new(CLSE, 0, p.arg0, []))?,
                // A stream opened as the connection did not say, refused
                // as adbd does.
                OPEN if self.delayed != (p.arg1 != 0) => self.send(&Packet::new(CLSE, 0, p.arg0, []))?,
                OPEN => return Ok((service(&p.payload), Opened { remote: p.arg0, window: p.arg1 })),
                // Streams this side never opened, and keys it never asked
                // for.
                _ => {}
            }
        }
    }

    /// Take the stream a service was opened on, so what the service says
    /// goes over it.
    pub fn take(&mut self, opened: Opened) -> Result<(), Error> {
        let room = self.delayed.then_some(i64::from(opened.window));
        self.stream = Some(Stream::new(opened.remote, room));
        self.send(&self.okay(opened.remote, WINDOW))
    }

    /// Close a stream the computer opened for a service not served.
    pub fn refuse(&mut self, opened: Opened) -> Result<(), Error> {
        self.send(&Packet::new(CLSE, 0, opened.remote, []))
    }

    /// An OKAY to `remote`, giving back `bytes` where acknowledgements are
    /// delayed.
    fn okay(&self, remote: u32, bytes: u32) -> Packet {
        let payload = if self.delayed { bytes.to_le_bytes().to_vec() } else { Vec::new() };
        Packet::new(OKAY, LOCAL_ID, remote, payload)
    }

    /// Say `data` on the stream and close it, which is how a service that
    /// answers in one go ends.
    pub fn answer(&mut self, data: &[u8]) -> Result<(), Error> {
        self.write_stream(data)?;
        self.end()
    }

    /// Close the stream, the service on it done.
    pub fn end(&mut self) -> Result<(), Error> {
        let Some(stream) = self.stream.take() else { return Ok(()) };
        self.send(&Packet::new(CLSE, LOCAL_ID, stream.remote, []))
    }

    /// The next thing the computer says on the stream: data, which is
    /// acknowledged at once, or that it took this side's last write.
    fn incoming(&mut self) -> Result<Incoming, Error> {
        loop {
            let p = self.receive()?;
            let Some(stream) = self.stream else { return Err(Error::Closed) };
            match p.command {
                WRTE if p.arg1 == LOCAL_ID => {
                    // Taken at once: what comes is only ever what was asked.
                    let taken = u32::try_from(p.payload.len()).expect("payloads stay under MAX_PAYLOAD");
                    self.send(&self.okay(stream.remote, taken))?;
                    self.wire.came(p.payload.len());
                    return Ok(Incoming::Data(p.payload));
                }
                OKAY if p.arg1 == LOCAL_ID => {
                    let given = match (stream.room, p.payload.as_slice()) {
                        (None, []) => None,
                        (Some(_), &[a, b, c, d]) => Some(i32::from_le_bytes([a, b, c, d])),
                        (room, payload) => {
                            return Err(Error::Protocol(format!("an OKAY of {} bytes (acknowledgements delayed: {})", payload.len(), room.is_some())))
                        }
                    };
                    return Ok(Incoming::Ready(given));
                }
                CLSE if p.arg1 == LOCAL_ID => {
                    self.stream = None;
                    self.forget_asked();
                    return Err(Error::Closed);
                }
                CNXN => {
                    self.connect(&p)?;
                    return Err(Error::Closed);
                }
                _ => {}
            }
        }
    }

    /// The computer took this side's last write, or gave back `given`
    /// bytes of room where acknowledgements are delayed.
    fn mark_writable(&mut self, given: Option<i32>) {
        if let Some(s) = self.stream.as_mut() {
            match (s.room.as_mut(), given) {
                (Some(room), Some(given)) => *room += i64::from(given),
                _ => s.writable = true,
            }
        }
    }

    /// Keep data that came on the stream: what blocks asked for ahead hold,
    /// and nothing more.
    fn arrive(&mut self, data: Vec<u8>) -> Result<(), Error> {
        let owed: usize = self.asked.iter().map(|&(_, len)| len).sum();
        if self.arrived_len() + data.len() > owed {
            return Err(Error::Protocol("data nobody asked for".into()));
        }
        if self.arrived_len() == 0 {
            // Kept as it came, not copied.
            self.arrived = data;
            self.arrived_at = 0;
        } else {
            if self.arrived_at >= self.arrived.len() / 2 {
                self.arrived.drain(..self.arrived_at);
                self.arrived_at = 0;
            }
            self.arrived.extend_from_slice(&data);
        }
        Ok(())
    }

    /// How much has come of the blocks asked for and not been taken yet.
    fn arrived_len(&self) -> usize {
        self.arrived.len() - self.arrived_at
    }

    /// Write on the stream once the computer has taken the last write. The
    /// blocks asked for ahead may come meanwhile, and are kept.
    fn write_stream(&mut self, data: &[u8]) -> Result<(), Error> {
        loop {
            match self.stream {
                None => return Err(Error::Closed),
                Some(s) if s.may_write() => break,
                Some(_) => match self.incoming()? {
                    Incoming::Ready(given) => self.mark_writable(given),
                    Incoming::Data(data) => self.arrive(data)?,
                },
            }
        }
        let stream = self.stream.as_mut().expect("checked above");
        match stream.room.as_mut() {
            Some(room) => *room -= data.len() as i64,
            None => stream.writable = false,
        }
        let remote = stream.remote;
        self.send(&Packet::new(WRTE, LOCAL_ID, remote, data))
    }

    /// Ask the computer for block `index`, `len` bytes long.
    fn ask(&mut self, index: u64, len: usize) -> Result<(), Error> {
        self.write_stream(format!("{index:08}").as_bytes())?;
        self.wire.asks += 1;
        self.wire.asked += 1;
        self.asked.push_back((index, len));
        Ok(())
    }

    /// Take the block asked for longest ago, once all of it has come, into
    /// `out`, or nowhere where it is of no use now.
    fn take_asked(&mut self, out: Option<&mut [u8]>) -> Result<(), Error> {
        let (index, len) = *self.asked.front().expect("a block is taken only once asked for");
        while self.arrived_len() < len {
            match self.incoming()? {
                Incoming::Ready(given) => self.mark_writable(given),
                Incoming::Data(data) => self.arrive(data)?,
            }
        }
        match out {
            Some(out) => {
                if out.len() != len {
                    return Err(Error::Protocol(format!("block {index}: {len} bytes for {}", out.len())));
                }
                out.copy_from_slice(&self.arrived[self.arrived_at..self.arrived_at + len]);
            }
            None => {
                if let Some(dropped) = &self.dropped {
                    dropped.dropped(len);
                }
            }
        }
        self.arrived_at += len;
        self.asked.pop_front();
        Ok(())
    }

    /// Ask for the blocks after `index` that are not asked for yet, up to
    /// [`AHEAD`] of them and never past the package's end, which the
    /// computer takes as a broken request.
    fn ask_ahead(&mut self, index: u64) -> Result<(), Error> {
        let Some(offer) = self.offer else { return Ok(()) };
        let mut next = self.asked.back().map_or(index + 1, |&(i, _)| i + 1).max(index + 1);
        if self.batch {
            // The computer reads a request 8 bytes at a time, however many
            // a packet holds.
            let mut requests = Vec::new();
            let mut blocks = Vec::new();
            while self.asked.len() + blocks.len() <= self.ahead && next < offer.blocks() {
                requests.extend_from_slice(format!("{next:08}").as_bytes());
                blocks.push((next, offer.block_len(next)));
                next += 1;
            }
            if !blocks.is_empty() {
                self.write_stream(&requests)?;
                self.wire.asks += 1;
                self.wire.asked += blocks.len() as u64;
                self.asked.extend(blocks);
            }
            return Ok(());
        }
        while self.asked.len() <= self.ahead && next < offer.blocks() {
            self.ask(next, offer.block_len(next))?;
            next += 1;
        }
        Ok(())
    }

    /// Between reads, while what reads the package works on the last block:
    /// ask for the blocks after it, where reads come in order, and take in
    /// the next one, all of it. The computer sends a block only once the one
    /// before it is taken, and a request goes only once the computer has
    /// taken the one before; both wait on the cable, which is why they are
    /// done here and not in a read, which then finds its block waiting and
    /// does not touch the cable at all. What goes wrong is kept for the next
    /// read to say.
    pub fn bring_next(&mut self) {
        if self.broken.is_some() {
            return;
        }
        let started = std::time::Instant::now();
        let brought = self.bring();
        if let Some(counts) = &self.dropped {
            counts.brought(started.elapsed().as_nanos() as u64);
        }
        if let Err(e) = brought {
            self.broken = Some(e);
        }
    }

    fn bring(&mut self) -> Result<(), Error> {
        if let (true, Some(last)) = (self.in_order, self.last) {
            self.ask_ahead(last)?;
        }
        let Some(&(_, len)) = self.asked.front() else { return Ok(()) };
        while self.arrived_len() < len {
            match self.incoming()? {
                Incoming::Ready(given) => self.mark_writable(given),
                Incoming::Data(data) => self.arrive(data)?,
            }
        }
        Ok(())
    }

    /// Read block `index` into `out`, which is as long as the block. Read in
    /// order, the blocks after it are asked for ahead by [`bring_next`]; a
    /// read elsewhere takes the blocks asked for that it passes over and
    /// drops them.
    ///
    /// [`bring_next`]: Connection::bring_next
    pub fn fetch(&mut self, index: u64, out: &mut [u8]) -> Result<(), Error> {
        if let Some(e) = self.broken.take() {
            return Err(e);
        }
        self.in_order = self.last.is_some_and(|last| last + 1 == index);
        self.last = Some(index);
        if self.asked.iter().any(|&(i, _)| i == index) {
            while self.asked.front().is_some_and(|&(i, _)| i != index) {
                self.take_asked(None)?;
            }
        } else {
            while !self.asked.is_empty() {
                self.take_asked(None)?;
            }
            self.ask(index, out.len())?;
        }
        self.take_asked(Some(out))
    }

    /// Tell the computer the package has been read and close the stream,
    /// once it has taken the message.
    pub fn finish(&mut self) -> Result<(), Error> {
        self.finish_with(DONE)
    }

    /// End the serving of a package with `message`: [`DONE`], or [`FAILED`]
    /// for one the recovery could not install in rescue.
    pub fn finish_with(&mut self, message: &[u8; 8]) -> Result<(), Error> {
        if let Some(e) = self.broken.take() {
            return Err(e);
        }
        // The computer answers what was asked ahead before it reads the
        // message; once it has, it ends, and a block it is still sending
        // when the stream closes would end it with an error.
        while !self.asked.is_empty() {
            self.take_asked(None)?;
        }
        self.write_stream(message)?;
        // Closed only once the computer has taken the message. Without
        // delayed acknowledgements the next OKAY says so, every write before
        // having waited for its own; with them, OKAYs of requests written
        // earlier may still be on their way, so it is once all the room
        // is given back.
        loop {
            match self.incoming()? {
                Incoming::Ready(given) => {
                    self.mark_writable(given);
                    if self.stream.is_none_or(|s| s.all_taken()) {
                        break;
                    }
                }
                Incoming::Data(_) => {}
            }
        }
        let stream = self.stream.take().expect("open until closed here");
        self.send(&Packet::new(CLSE, LOCAL_ID, stream.remote, []))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom};

    /// The computer's adb serving a package with `adb sideload`, as the
    /// phone sees it over USB: it answers each block asked for in the
    /// order asked, sends the next block only once the phone has taken the
    /// last one, and gives up on a block past the package's end.
    struct Computer {
        /// The package's bytes from an offset, and its size.
        package: Box<dyn FnMut(u64, usize) -> Vec<u8> + Send>,
        size: u64,
        block: usize,
        /// Where set, what the computer's adb sends is cut anywhere, as its
        /// server reads it off a socket: parts of blocks, or the end of one
        /// with the start of the next, the cuts drawn from this.
        cuts: Option<Lcg>,
        /// What it has to send, cut that way.
        owed: VecDeque<u8>,
        /// The longest a cut runs.
        cut_up_to: usize,
        from_phone: Vec<u8>,
        to_phone: Vec<u8>,
        /// Blocks asked for and not sent yet.
        queue: VecDeque<u64>,
        /// Whether a block sent waits for the phone's OKAY.
        sending: bool,
        asked: Vec<u64>,
        most_waiting: usize,
        /// The message that ended serving, and the blocks still owed then.
        ended: Option<([u8; 8], usize)>,
        /// How many blocks it sends before `adb sideload` is stopped.
        stops_after: Option<usize>,
        sent: usize,
        /// The reads the phone made of the cable.
        reads: usize,
        /// Where set, the computer's OKAY for a request comes only after the
        /// next block it sends, as it may from the computer's adb, whose
        /// server answers the phone and forwards what the client sends in
        /// whatever order they come.
        okays_late: bool,
        late: usize,
        /// Whether acknowledgements are delayed: the computer then sends
        /// what it owes while the phone has room for it, without waiting
        /// for an OKAY each time, and its OKAYs give back what it took.
        delayed: bool,
        /// How much more the phone lets it send, where they are.
        room: i64,
        /// Where set, the OKAYs of requests are all held back until the
        /// phone says it is done, and come just before the OKAY of that.
        hold_okays: bool,
        released: bool,
        /// Bytes ever said to the phone, and read by it; where the OKAY of
        /// the message that ends serving ends among them.
        said: usize,
        read_by_phone: usize,
        done_okay_end: Option<usize>,
        /// The most it had sent and the phone not taken yet.
        most_unacked: i64,
    }

    const REMOTE: u32 = 7;

    /// Numbers that look drawn at random, the same each run.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }
    }

    /// The package served over sideload, read the way the FUSE server
    /// reads it: a block at a time, the last one kept, and the next block
    /// taken in after each read.
    struct Sideloaded {
        conn: Connection<Computer>,
        offer: Offer,
        block: Vec<u8>,
        current: Option<u64>,
        at: u64,
    }

    impl Read for Sideloaded {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.at >= self.offer.size || buf.is_empty() {
                return Ok(0);
            }
            let size = u64::from(self.offer.block_size);
            let index = self.at / size;
            if self.current != Some(index) {
                let len = self.offer.block_len(index);
                self.conn.fetch(index, &mut self.block[..len]).map_err(|e| io::Error::other(e.to_string()))?;
                self.current = Some(index);
            }
            let within = (self.at % size) as usize;
            let n = buf.len().min(self.offer.block_len(index) - within);
            buf[..n].copy_from_slice(&self.block[within..within + n]);
            self.at += n as u64;
            self.conn.bring_next();
            Ok(n)
        }
    }

    impl Seek for Sideloaded {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.at = match pos {
                SeekFrom::Start(at) => at,
                SeekFrom::End(by) => self.offer.size.checked_add_signed(by).ok_or_else(|| io::Error::other("before the start"))?,
                SeekFrom::Current(by) => self.at.checked_add_signed(by).ok_or_else(|| io::Error::other("before the start"))?,
            };
            Ok(self.at)
        }
    }

    impl Computer {
        fn new(package: Vec<u8>, block: usize) -> Computer {
            let size = package.len() as u64;
            Computer::from(Box::new(move |at, len| package[at as usize..at as usize + len].to_vec()), size, block)
        }

        fn from(package: Box<dyn FnMut(u64, usize) -> Vec<u8> + Send>, size: u64, block: usize) -> Computer {
            Computer {
                package,
                size,
                block,
                cuts: None,
                owed: VecDeque::new(),
                cut_up_to: 2 * block,
                from_phone: Vec::new(),
                to_phone: Vec::new(),
                queue: VecDeque::new(),
                sending: false,
                asked: Vec::new(),
                most_waiting: 0,
                ended: None,
                stops_after: None,
                sent: 0,
                reads: 0,
                okays_late: false,
                late: 0,
                delayed: false,
                room: 0,
                hold_okays: false,
                released: false,
                said: 0,
                read_by_phone: 0,
                done_okay_end: None,
                most_unacked: 0,
            }
        }

        /// Delay acknowledgements, the phone having given `WINDOW` bytes of
        /// room as it took the stream.
        fn delaying(mut self) -> Computer {
            self.delayed = true;
            self.room = i64::from(WINDOW);
            self
        }

        fn okay(&self, taken: usize) -> Packet {
            let payload = if self.delayed { (taken as u32).to_le_bytes().to_vec() } else { Vec::new() };
            Packet::new(OKAY, REMOTE, LOCAL_ID, payload)
        }

        fn say_late_okays(&mut self) {
            if self.hold_okays && !self.released {
                return;
            }
            for _ in 0..std::mem::take(&mut self.late) {
                let okay = self.okay(8);
                self.say(okay);
            }
        }

        /// Send a block, or part of what is owed, to the phone.
        fn write(&mut self, data: Vec<u8>) {
            if self.delayed {
                self.room -= data.len() as i64;
                self.most_unacked = self.most_unacked.max(i64::from(WINDOW) - self.room);
            }
            self.say(Packet::new(WRTE, REMOTE, LOCAL_ID, data));
            self.sending = true;
        }

        fn say(&mut self, packet: Packet) {
            self.said += HEADER_LEN + packet.payload.len();
            self.to_phone.extend_from_slice(&packet.header(VERSION));
            self.to_phone.extend_from_slice(&packet.payload);
        }

        /// Send the next block owed, where the phone took the last one, or
        /// all it may where acknowledgements are delayed.
        fn pump(&mut self) {
            if !self.delayed {
                if !self.sending {
                    self.send_one();
                }
                return;
            }
            while self.room > 0 && self.send_one() {}
        }

        /// Send one block or part of what is owed: whether there was any.
        fn send_one(&mut self) -> bool {
            if self.stops_after == Some(self.sent) {
                if self.queue.pop_front().is_some() {
                    self.say(Packet::new(CLSE, REMOTE, LOCAL_ID, []));
                }
                return false;
            }
            if let Some(cuts) = self.cuts.as_mut() {
                while let Some(index) = self.queue.pop_front() {
                    self.sent += 1;
                    let start = index * self.block as u64;
                    let len = (self.size - start).min(self.block as u64) as usize;
                    self.owed.extend((self.package)(start, len));
                }
                if self.owed.is_empty() {
                    return false;
                }
                let n = (1 + cuts.next() as usize % self.cut_up_to).min(self.owed.len());
                let data: Vec<u8> = self.owed.drain(..n).collect();
                self.write(data);
                return true;
            }
            let Some(index) = self.queue.pop_front() else { return false };
            self.sent += 1;
            let start = index * self.block as u64;
            let len = (self.size - start).min(self.block as u64) as usize;
            let data = (self.package)(start, len);
            self.write(data);
            self.say_late_okays();
            true
        }

        fn heard(&mut self, p: Packet) {
            match p.command {
                WRTE => {
                    let block_coming = self.sending || !self.queue.is_empty();
                    let request = p.payload.as_slice() != DONE && p.payload.as_slice() != FAILED;
                    if (self.hold_okays && request) || (self.okays_late && request && block_coming) {
                        self.late += 1;
                    } else {
                        if !request {
                            self.released = true;
                            self.say_late_okays();
                        }
                        let okay = self.okay(p.payload.len());
                        self.say(okay);
                        if !request {
                            self.done_okay_end = Some(self.said);
                        }
                    }
                    match p.payload.as_slice() {
                        m if m == DONE || m == FAILED => {
                            self.ended = Some((m.try_into().unwrap(), self.queue.len() + usize::from(self.sending) + self.owed.len()));
                        }
                        asked => {
                            // Read 8 bytes at a time, as adb's client does.
                            assert_eq!(asked.len() % 8, 0, "requests of 8 bytes each");
                            for asked in asked.chunks(8) {
                                let index: u64 = std::str::from_utf8(asked).unwrap().parse().unwrap();
                                let blocks = self.size.div_ceil(self.block as u64);
                                assert!(index < blocks, "block {index} of {blocks}: the computer gives up");
                                assert!(self.ended.is_none(), "asked for block {index} after the end");
                                self.asked.push(index);
                                self.queue.push_back(index);
                                self.most_waiting = self.most_waiting.max(self.queue.len());
                            }
                        }
                    }
                }
                OKAY if self.delayed => {
                    let given: [u8; 4] = p.payload.as_slice().try_into().expect("an OKAY gives back what it took where acknowledgements are delayed");
                    self.room += i64::from(i32::from_le_bytes(given));
                    self.sending = false;
                }
                OKAY => {
                    assert!(p.payload.is_empty(), "an OKAY with a payload where acknowledgements are not delayed");
                    self.sending = false;
                }
                CLSE if self.ended.is_some() => {
                    let end = self.done_okay_end.expect("the message that ended serving was taken");
                    assert!(self.read_by_phone >= end, "the phone closed the stream before it heard the computer take its message");
                }
                _ => {}
            }
        }
    }

    impl Link for Computer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            if self.to_phone.is_empty() {
                self.pump();
            }
            if self.to_phone.is_empty() {
                self.say_late_okays();
            }
            if self.to_phone.is_empty() {
                return Err(io::Error::other("the phone waits for what the computer will never send"));
            }
            let mut n = buf.len().min(self.to_phone.len());
            if self.hold_okays && self.to_phone.len() >= HEADER_LEN {
                // A packet a read, so what was read is what the phone heard.
                let header = Header::parse(&self.to_phone[..HEADER_LEN].try_into().unwrap()).unwrap();
                n = n.min(HEADER_LEN + header.len as usize);
            }
            buf[..n].copy_from_slice(&self.to_phone[..n]);
            self.to_phone.drain(..n);
            self.read_by_phone += n;
            Ok(n)
        }

        fn write(&mut self, data: &[u8]) -> io::Result<()> {
            self.from_phone.extend_from_slice(data);
            while self.from_phone.len() >= HEADER_LEN {
                let header = Header::parse(&self.from_phone[..HEADER_LEN].try_into().unwrap()).unwrap();
                let len = HEADER_LEN + header.len as usize;
                if self.from_phone.len() < len {
                    break;
                }
                let payload = self.from_phone[HEADER_LEN..len].to_vec();
                self.from_phone.drain(..len);
                self.heard(Packet::new(header.command, header.arg0, header.arg1, payload));
            }
            Ok(())
        }
    }

    /// A connection serving a package of `blocks` blocks of 4 KiB, the
    /// last one short, the way sideload-host leaves it once accepted.
    fn serving(blocks: usize, offered: bool) -> (Connection<Computer>, Vec<u8>, Offer) {
        let block = 4096;
        let package: Vec<u8> = (0..blocks * block - 1000).map(|i| (i % 251) as u8).collect();
        let offer = Offer { size: package.len() as u64, block_size: block as u32 };
        let mut conn = Connection::new(Computer::new(package.clone(), block), Vec::new());
        conn.stream = Some(Stream::new(REMOTE, None));
        conn.offer = offered.then_some(offer);
        (conn, package, offer)
    }

    /// Have both sides of a connection delay acknowledgements, as they do
    /// once both CNXNs offered it and the computer opened the stream with
    /// `WINDOW` bytes of room for the phone.
    fn delay(conn: &mut Connection<Computer>) {
        conn.delayed = true;
        conn.stream = Some(Stream::new(REMOTE, Some(i64::from(WINDOW))));
        conn.link = std::mem::replace(&mut conn.link, Computer::new(Vec::new(), 1)).delaying();
    }

    fn read(conn: &mut Connection<Computer>, offer: &Offer, package: &[u8], index: u64) {
        let mut out = vec![0; offer.block_len(index)];
        conn.fetch(index, &mut out).unwrap();
        let start = index as usize * offer.block_size as usize;
        assert_eq!(out, package[start..start + out.len()], "block {index}");
    }

    #[test]
    fn a_package_read_in_order_has_its_next_blocks_asked_ahead_each_once_and_never_past_its_end() {
        let (mut conn, package, offer) = serving(40, true);
        for index in 0..offer.blocks() {
            read(&mut conn, &offer, &package, index);
            conn.bring_next();
        }
        conn.finish().unwrap();
        let computer = conn.into_link();
        assert_eq!(computer.asked, (0..offer.blocks()).collect::<Vec<_>>(), "each block once, in order");
        assert_eq!(computer.most_waiting, AHEAD + 1, "the block read and the ones ahead of it");
        assert_eq!(computer.ended, Some((*DONE, 0)), "nothing was still owed when serving ended");
    }

    #[test]
    fn serving_ends_cleanly_with_blocks_still_on_their_way() {
        let (mut conn, package, offer) = serving(40, true);
        for index in 0..5 {
            read(&mut conn, &offer, &package, index);
            conn.bring_next();
        }
        assert!(conn.asked.len() > 1, "blocks were asked for ahead");
        conn.finish().unwrap();
        assert_eq!(conn.into_link().ended, Some((*DONE, 0)), "the phone took them all before it said it was done");
    }

    #[test]
    fn a_read_elsewhere_drops_what_was_asked_ahead_and_still_gets_the_right_blocks() {
        let (mut conn, package, offer) = serving(40, true);
        conn.count_dropped(crate::fuse::Fetched::default());
        for index in [0, 1, 2, 30, 3, 4, 39, 38, 5] {
            read(&mut conn, &offer, &package, index);
            conn.bring_next();
        }
        let dropped = conn.dropped.clone().unwrap();
        let asked = conn.into_link().asked;
        assert!(asked.iter().all(|&i| i < offer.blocks()));
        assert_eq!(asked[..3], [0, 1, 2]);
        let now = dropped.now();
        assert!(now.dropped_blocks > 0, "what was asked ahead and passed over is counted");
        assert_eq!(asked.len() as u64, 9 + now.dropped_blocks, "every block asked for was read or counted as dropped");
    }

    #[test]
    fn without_an_offer_each_block_is_asked_for_as_it_is_read() {
        let (mut conn, package, offer) = serving(10, false);
        for index in 0..4 {
            read(&mut conn, &offer, &package, index);
        }
        let computer = conn.into_link();
        assert_eq!(computer.asked, vec![0, 1, 2, 3]);
        assert_eq!(computer.most_waiting, 1);
    }

    #[test]
    fn the_next_block_comes_in_between_reads_so_the_read_does_not_touch_the_cable() {
        for (okays_late, delayed) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut conn, package, offer) = serving(40, true);
            conn.link.okays_late = okays_late;
            if delayed {
                delay(&mut conn);
            }
            let counts = crate::fuse::Fetched::default();
            conn.count_dropped(counts.clone());
            for index in 0..offer.blocks() {
                if index > 1 {
                    assert!(conn.arrived_len() >= offer.block_len(index), "block {index} came in before it was read");
                    let before = conn.link.reads;
                    read(&mut conn, &offer, &package, index);
                    assert_eq!(conn.link.reads, before, "block {index} waited on the cable as it was read (OKAYs late: {okays_late})");
                } else {
                    read(&mut conn, &offer, &package, index);
                }
                conn.bring_next();
            }
            conn.bring_next();
            conn.finish().unwrap();
            let computer = conn.into_link();
            assert_eq!(computer.asked, (0..offer.blocks()).collect::<Vec<_>>(), "each block once, in order");
            assert_eq!(computer.ended, Some((*DONE, 0)));
            assert_eq!(counts.now().dropped_blocks, 0, "nothing brought in went unread");
            if delayed {
                assert!(computer.most_unacked > 4 * offer.block_size as i64, "the computer sent blocks ahead without waiting for each to be taken");
            }
        }
    }

    #[test]
    fn with_delayed_acknowledgements_the_stream_closes_only_once_the_computer_took_everything() {
        let (mut conn, package, offer) = serving(40, true);
        delay(&mut conn);
        conn.link.hold_okays = true;
        for index in 0..offer.blocks() {
            read(&mut conn, &offer, &package, index);
            conn.bring_next();
        }
        assert!(conn.link.late > 0, "OKAYs of requests are still to come as the phone ends");
        conn.finish().unwrap();
        let computer = conn.into_link();
        assert_eq!(computer.ended, Some((*DONE, 0)));
        assert!(computer.done_okay_end.is_some_and(|end| computer.read_by_phone >= end));
    }

    #[test]
    fn many_blocks_in_one_payload_are_taken_a_block_at_a_time_without_moving_the_rest() {
        for seed in 1..=4u64 {
            let (mut conn, package, offer) = serving(97, true);
            delay(&mut conn);
            conn.link.cuts = Some(Lcg(seed));
            conn.link.cut_up_to = 16 * offer.block_size as usize;
            for index in 0..offer.blocks() {
                read(&mut conn, &offer, &package, index);
                conn.bring_next();
                assert!(conn.arrived.len() <= 2 * (AHEAD + 2) * offer.block_size as usize, "seed {seed}: what came is kept no longer than it is of use");
            }
            conn.finish().unwrap();
            assert_eq!(conn.into_link().ended, Some((*DONE, 0)), "seed {seed}");
        }
    }

    #[test]
    fn delayed_acknowledgements_are_used_only_where_both_cnxns_offer_them() {
        assert!(offers(b"host::features=shell_v2,cmd,delayed_ack,abb", DELAYED_ACK));
        assert!(offers(b"host::features=delayed_ack\0", DELAYED_ACK));
        assert!(!offers(b"host::features=shell_v2,cmd,sendrecv_v2", DELAYED_ACK));
        assert!(!offers(b"host::features=delayed_acks", DELAYED_ACK));
        assert!(!offers(b"host::", DELAYED_ACK));
        let ours = banner("sideload", "r8qxx", "SM-G780G", "r8q");
        assert!(offers(&ours, DELAYED_ACK), "the phone offers them, as adbd does");
        for (theirs, delayed) in [(&b"host::features=cmd,delayed_ack"[..], true), (&b"host::features=cmd"[..], false)] {
            let mut conn = Connection::new(Computer::new(Vec::new(), 1), ours.clone());
            conn.connect(&Packet::new(CNXN, VERSION, MAX_PAYLOAD, theirs)).unwrap();
            assert_eq!(conn.delayed, delayed, "{}", String::from_utf8_lossy(theirs));
            let mut quiet = Connection::new(Computer::new(Vec::new(), 1), Vec::new());
            quiet.connect(&Packet::new(CNXN, VERSION, MAX_PAYLOAD, theirs)).unwrap();
            assert!(!quiet.delayed, "not where the phone's banner does not offer them");
        }
    }

    /// A cable that keeps what the phone says, and gives it what it is
    /// told to: for what a connection says itself.
    #[derive(Default)]
    struct Wire {
        to_phone: Vec<u8>,
        from_phone: Vec<u8>,
    }

    impl Wire {
        fn say(&mut self, packet: Packet) {
            self.to_phone.extend_from_slice(&packet.header(VERSION));
            self.to_phone.extend_from_slice(&packet.payload);
        }

        /// What the phone said since last asked.
        fn heard(&mut self) -> Vec<Packet> {
            let mut said = Vec::new();
            let mut rest = std::mem::take(&mut self.from_phone).into_iter().collect::<VecDeque<u8>>();
            while rest.len() >= HEADER_LEN {
                let head: Vec<u8> = rest.drain(..HEADER_LEN).collect();
                let header = Header::parse(&head.try_into().unwrap()).unwrap();
                let payload: Vec<u8> = rest.drain(..header.len as usize).collect();
                said.push(Packet::new(header.command, header.arg0, header.arg1, payload));
            }
            said
        }
    }

    impl Link for Wire {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.to_phone.is_empty() {
                return Err(io::Error::other("nothing more comes"));
            }
            let n = buf.len().min(self.to_phone.len());
            buf[..n].copy_from_slice(&self.to_phone[..n]);
            self.to_phone.drain(..n);
            Ok(n)
        }

        fn write(&mut self, data: &[u8]) -> io::Result<()> {
            self.from_phone.extend_from_slice(data);
            Ok(())
        }
    }

    mod gate {
        use super::*;
        use crate::auth::{Key, PUBLIC_KEY, SIGNATURE, TOKEN};
        use base64::Engine;
        use std::sync::{Arc, Mutex};

        const PUBLIC: &str = include_str!("../tests/auth/key.pub");
        const SIGNED: &str = include_str!("../tests/auth/signature.b64");
        const SIGNED_BY_ANOTHER: &str = include_str!("../tests/auth/other-signature.b64");
        const TOKEN_BYTES: &[u8; 20] = b"skyward-auth-test-to";

        fn b64(text: &str) -> Vec<u8> {
            base64::engine::general_purpose::STANDARD.decode(text.trim()).unwrap()
        }

        fn key() -> Key {
            Key::parse(PUBLIC.trim().as_bytes()).unwrap()
        }

        fn cnxn() -> Packet {
            Packet::new(CNXN, VERSION, MAX_PAYLOAD, b"host::features=shell_v2".to_vec())
        }

        /// A connection behind a gate allowing `allowed`, whose screen
        /// answers `screen` and keeps the keys it was asked about.
        fn guarded(allowed: Vec<Key>, screen: bool) -> (Connection<Wire>, Arc<Mutex<Vec<Key>>>) {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let seen = asked.clone();
            let gate = Gate::with_tokens(
                allowed,
                move |key| {
                    seen.lock().unwrap().push(key.clone());
                    screen
                },
                || Ok(*TOKEN_BYTES),
            );
            (Connection::new(Wire::default(), b"sideload::".to_vec()).guarded(gate), asked)
        }

        fn commands(said: &[Packet]) -> Vec<(u32, u32)> {
            said.iter().map(|p| (p.command, p.arg0)).collect()
        }

        #[test]
        fn a_computer_whose_key_is_allowed_signs_the_token_and_is_answered_and_none_is_before() {
            let (mut conn, asked) = guarded(vec![key()], false);
            conn.link.say(cnxn());
            conn.link.say(Packet::new(OPEN, 7, 0, b"sideload-host:1:65536\0".to_vec()));
            assert!(conn.accept_service().is_err(), "nothing more comes");
            let said = conn.link.heard();
            assert_eq!(commands(&said), [(AUTH, TOKEN), (CLSE, 0)], "a token, and the stream refused before it is signed");
            assert_eq!(said[0].payload, TOKEN_BYTES);
            conn.link.say(Packet::new(AUTH, SIGNATURE, 0, b64(SIGNED)));
            conn.link.say(Packet::new(OPEN, 7, 0, b"sideload-host:1:65536\0".to_vec()));
            assert!(matches!(conn.accept_service(), Ok((Service::SideloadHost(_), _))));
            assert_eq!(commands(&conn.link.heard()), [(CNXN, VERSION)]);
            assert!(conn.gate().unwrap().passed());
            assert!(asked.lock().unwrap().is_empty(), "the screen is not asked about an allowed key");
        }

        #[test]
        fn a_key_not_allowed_is_asked_for_a_new_token_and_then_taken_only_as_the_screen_allows() {
            let (mut conn, asked) = guarded(Vec::new(), true);
            conn.link.say(cnxn());
            conn.link.say(Packet::new(AUTH, SIGNATURE, 0, b64(SIGNED_BY_ANOTHER)));
            let mut sent = PUBLIC.trim().as_bytes().to_vec();
            sent.push(0);
            conn.link.say(Packet::new(AUTH, PUBLIC_KEY, 0, sent.clone()));
            assert!(conn.accept_service().is_err());
            assert_eq!(commands(&conn.link.heard()), [(AUTH, TOKEN), (AUTH, TOKEN), (CNXN, VERSION)]);
            assert_eq!(*asked.lock().unwrap(), [key()]);
            assert_eq!(conn.gate().unwrap().allowed, [key()], "kept for the next time it connects");

            let (mut conn, asked) = guarded(Vec::new(), false);
            conn.link.say(cnxn());
            conn.link.say(Packet::new(AUTH, PUBLIC_KEY, 0, sent));
            conn.link.say(Packet::new(OPEN, 7, 0, b"sideload-host:1:65536\0".to_vec()));
            assert!(conn.accept_service().is_err());
            assert_eq!(commands(&conn.link.heard()), [(AUTH, TOKEN), (CLSE, 0)], "a key the screen refuses is not answered");
            assert_eq!(asked.lock().unwrap().len(), 1);
            assert!(!conn.gate().unwrap().passed());
        }

        #[test]
        fn a_computer_that_starts_over_proves_who_it_is_again() {
            let (mut conn, _) = guarded(vec![key()], false);
            conn.link.say(cnxn());
            conn.link.say(Packet::new(AUTH, SIGNATURE, 0, b64(SIGNED)));
            conn.link.say(cnxn());
            conn.link.say(Packet::new(OPEN, 7, 0, b"sideload-host:1:65536\0".to_vec()));
            assert!(conn.accept_service().is_err());
            assert_eq!(commands(&conn.link.heard()), [(AUTH, TOKEN), (CNXN, VERSION), (AUTH, TOKEN), (CLSE, 0)]);
        }
    }

    #[test]
    fn a_stream_taken_where_acknowledgements_are_delayed_gives_room_and_okays_say_what_they_give_back() {
        let mut conn = Connection::new(Wire::default(), Vec::new());
        conn.delayed = true;
        conn.take(Opened { remote: REMOTE, window: 1000 }).unwrap();
        assert_eq!(conn.stream.unwrap().room, Some(1000));
        let said = conn.link.heard();
        assert_eq!((said[0].command, said[0].arg1, said[0].payload.as_slice()), (OKAY, REMOTE, &WINDOW.to_le_bytes()[..]));
        conn.write_stream(&[0; 600]).unwrap();
        conn.write_stream(&[0; 600]).unwrap();
        assert_eq!(conn.stream.unwrap().room, Some(-200), "a write goes while there is room, even past it");
        assert!(conn.write_stream(&[0; 8]).is_err(), "and the next waits for the computer, here for ever");
        conn.link.say(Packet::new(OKAY, REMOTE, LOCAL_ID, 500i32.to_le_bytes()));
        conn.write_stream(&[0; 8]).unwrap();
        assert_eq!(conn.stream.unwrap().room, Some(292), "once given some back");
        conn.link.say(Packet::new(WRTE, REMOTE, LOCAL_ID, vec![1; 300]));
        assert!(matches!(conn.incoming(), Ok(Incoming::Data(d)) if d.len() == 300));
        let okay = conn.link.heard().pop().unwrap();
        assert_eq!((okay.command, okay.payload.as_slice()), (OKAY, &300u32.to_le_bytes()[..]), "what came is given back as taken");
        conn.link.say(Packet::new(OKAY, REMOTE, LOCAL_ID, []));
        assert!(matches!(conn.incoming(), Err(Error::Protocol(_))), "an OKAY that gives back nothing is refused");
    }

    #[test]
    fn without_delayed_acknowledgements_okays_are_empty_and_each_write_waits_for_one() {
        let mut conn = Connection::new(Wire::default(), Vec::new());
        conn.take(Opened { remote: REMOTE, window: 0 }).unwrap();
        assert_eq!(conn.link.heard()[0].payload, Vec::<u8>::new());
        conn.write_stream(b"00000000").unwrap();
        assert!(conn.write_stream(b"00000001").is_err(), "the second waits for an OKAY");
        conn.link.say(Packet::new(OKAY, REMOTE, LOCAL_ID, 8i32.to_le_bytes()));
        assert!(matches!(conn.incoming(), Err(Error::Protocol(_))), "an OKAY giving back bytes nobody agreed to is refused");
    }

    #[test]
    fn a_stream_opened_against_how_the_connection_acknowledges_is_closed_as_adbd_closes_it() {
        let mut conn = Connection::new(Wire::default(), Vec::new());
        conn.link.say(Packet::new(OPEN, REMOTE, 1000, b"sideload-host:4096:4096\0".to_vec()));
        conn.link.say(Packet::new(OPEN, REMOTE + 1, 0, b"sideload-host:4096:4096\0".to_vec()));
        let (service, opened) = conn.accept_service().unwrap();
        assert!(matches!(service, Service::SideloadHost(_)));
        assert_eq!(opened.remote, REMOTE + 1, "the first, with room nobody agreed to, was closed");
        let said = conn.link.heard();
        assert_eq!((said[0].command, said[0].arg0, said[0].arg1), (CLSE, 0, REMOTE));
    }

    /// The package read through a pump, `reads` times, in an order drawn
    /// from `seed`, as [`reads_in_any_order_with_the_computer_cutting_what_it_sends_anywhere_get_the_right_bytes`]
    /// reads it.
    fn pumped_reads(conn: Connection<Computer>, offer: Offer, package: &[u8], seed: u64, reads: usize) -> Connection<Computer> {
        use crate::fuse::Source;
        let mut pumped = crate::pump::Pumped::new(conn, offer);
        let mut draw = Lcg(seed);
        let blocks = offer.blocks();
        let mut index = 0;
        for _ in 0..reads {
            index = match draw.next() % 10 {
                0..=6 => (index + 1) % blocks,
                7 => draw.next() % blocks,
                8 => index.saturating_sub(1 + draw.next() % 3),
                _ => index,
            };
            let mut out = vec![0; offer.block_len(index)];
            pumped.read_block(index, &mut out).unwrap();
            let start = index as usize * offer.block_size as usize;
            assert_eq!(out, package[start..start + out.len()], "seed {seed}: block {index}");
        }
        pumped.into_connection()
    }

    #[test]
    fn a_pumped_package_reads_right_in_any_order_however_the_computer_sends_it() {
        for seed in 1..=8u64 {
            let (mut conn, package, offer) = serving(97, true);
            if seed % 2 == 0 {
                delay(&mut conn);
            }
            if seed % 4 >= 2 {
                conn.link.cuts = Some(Lcg(seed * 3));
            }
            conn.link.okays_late = seed % 3 == 0 && seed % 2 == 1;
            let mut conn = pumped_reads(conn, offer, &package, seed, 1200);
            conn.finish().unwrap();
            assert_eq!(conn.into_link().ended, Some((*DONE, 0)), "seed {seed}: nothing owed when serving ended");
        }
    }

    #[test]
    fn requests_asked_together_read_right_in_any_order_however_the_computer_sends_it() {
        for seed in 1..=8u64 {
            let (mut conn, package, offer) = serving(97, true);
            if seed % 2 == 0 {
                delay(&mut conn);
            }
            if seed % 4 >= 2 {
                conn.link.cuts = Some(Lcg(seed * 3));
            }
            conn.link.okays_late = seed % 3 == 0 && seed % 2 == 1;
            conn.try_asking(if seed <= 4 { 32 } else { 3 }, true);
            let mut conn = pumped_reads(conn, offer, &package, seed, 1200);
            let wire = conn.wire();
            assert!(wire.asks < wire.asked, "seed {seed}: {} requests in {} packets", wire.asked, wire.asks);
            assert!(wire.came > 0 && wire.sizes.iter().sum::<u64>() == wire.came, "seed {seed}: {}", wire.summary());
            conn.finish().unwrap();
            assert_eq!(conn.into_link().ended, Some((*DONE, 0)), "seed {seed}: nothing owed when serving ended");
        }
    }

    #[test]
    fn the_pump_keeps_as_many_ready_as_it_is_given_room_for() {
        use crate::fuse::Source;
        for room in [1, 60] {
            let (conn, package, offer) = serving(97, true);
            let mut pumped = crate::pump::Pumped::new(conn, offer).holding(room);
            assert_eq!(pumped.room(), room);
            let mut out = vec![0; offer.block_len(0)];
            pumped.read_block(0, &mut out).unwrap();
            let started = std::time::Instant::now();
            while pumped.ready_now().len() < room && started.elapsed() < std::time::Duration::from_secs(5) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert_eq!(pumped.ready_now(), (1..=room as u64).collect::<Vec<_>>(), "room {room}: as many came, and no more");
            for index in 1..offer.blocks() {
                let mut out = vec![0; offer.block_len(index)];
                pumped.read_block(index, &mut out).unwrap();
                let start = index as usize * offer.block_size as usize;
                assert_eq!(out, package[start..start + out.len()], "room {room}: block {index}");
            }
        }
        let (conn, _, offer) = serving(97, true);
        assert_eq!(crate::pump::Pumped::new(conn, offer).holding(0).room(), 1, "never none");
    }

    #[test]
    fn the_pump_takes_blocks_in_while_the_reader_works() {
        use crate::fuse::Source;
        use crate::pump::READY;
        for delayed in [false, true] {
            let (mut conn, package, offer) = serving(97, true);
            if delayed {
                delay(&mut conn);
            }
            let mut pumped = crate::pump::Pumped::new(conn, offer);
            let mut out = vec![0; offer.block_len(0)];
            pumped.read_block(0, &mut out).unwrap();
            assert_eq!(out, package[..out.len()]);
            // The reader works and reads nothing; the cable goes on.
            let started = std::time::Instant::now();
            while pumped.ready_now().len() < READY && started.elapsed() < std::time::Duration::from_secs(5) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!(pumped.ready_now(), (1..=READY as u64).collect::<Vec<_>>(), "the next {READY} blocks came while nothing was read (delayed {delayed})");
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert_eq!(pumped.ready_now().len(), READY, "and no more than that");
            let summary = pumped.summary();
            assert!(summary.starts_with("1 reads, 0 ready, 1 waited"), "{summary}");
            // They are read without waiting on the cable, the pump going on.
            for index in 1..offer.blocks() {
                let mut out = vec![0; offer.block_len(index)];
                pumped.read_block(index, &mut out).unwrap();
                let start = index as usize * offer.block_size as usize;
                assert_eq!(out, package[start..start + out.len()]);
            }
            let mut conn = pumped.into_connection();
            conn.finish().unwrap();
            assert_eq!(conn.into_link().ended, Some((*DONE, 0)));
        }
    }

    #[test]
    fn after_the_end_is_read_first_as_a_zip_s_is_the_pump_reads_ahead_from_the_start() {
        use crate::fuse::Source;
        use crate::pump::READY;
        let (conn, package, offer) = serving(97, true);
        let mut pumped = crate::pump::Pumped::new(conn, offer);
        let read = |pumped: &mut crate::pump::Pumped<Computer>, index: u64| {
            let mut out = vec![0; offer.block_len(index)];
            pumped.read_block(index, &mut out).unwrap();
            let start = index as usize * offer.block_size as usize;
            assert_eq!(out, package[start..start + out.len()], "block {index}");
        };
        // The zip's end, then its script near the end, then its entries
        // from the start.
        for index in [96, 95, 90, 91, 92, 0] {
            read(&mut pumped, index);
        }
        let started = std::time::Instant::now();
        while pumped.ready_now() != (1..=READY as u64).collect::<Vec<_>>() && started.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(pumped.ready_now(), (1..=READY as u64).collect::<Vec<_>>(), "the blocks after the start came, not kept from coming by the end's");
        for index in 1..offer.blocks() {
            read(&mut pumped, index);
        }
        let mut conn = pumped.into_connection();
        conn.finish().unwrap();
        assert_eq!(conn.into_link().ended, Some((*DONE, 0)));
    }

    #[test]
    fn what_goes_wrong_on_the_cable_is_said_by_the_reads_after_and_the_pump_stops() {
        use crate::fuse::Source;
        let (mut conn, _package, offer) = serving(40, true);
        conn.link.stops_after = Some(5);
        let mut pumped = crate::pump::Pumped::new(conn, offer);
        let mut out = vec![0; offer.block_len(0)];
        pumped.read_block(0, &mut out).unwrap();
        let mut failed = None;
        for index in 1..offer.blocks() {
            let mut out = vec![0; offer.block_len(index)];
            if let Err(e) = pumped.read_block(index, &mut out) {
                failed = Some(index);
                assert!(!e.is_empty());
                break;
            }
        }
        assert!(failed.is_some_and(|i| i <= 5), "a read past what came fails: {failed:?}");
        let mut out = vec![0; offer.block_len(20)];
        assert!(pumped.read_block(20, &mut out).is_err(), "and every read after");
        drop(pumped.into_connection());
    }

    #[test]
    fn a_pump_never_started_gives_its_connection_back_untouched() {
        let (conn, _package, offer) = serving(10, true);
        let pumped = crate::pump::Pumped::new(conn, offer);
        let conn = pumped.into_connection();
        assert_eq!(conn.link.reads, 0);
    }

    #[test]
    fn what_goes_wrong_between_reads_is_said_by_the_next_read() {
        let (mut conn, package, offer) = serving(40, true);
        conn.link.stops_after = Some(3);
        for index in 0..3 {
            read(&mut conn, &offer, &package, index);
        }
        conn.bring_next();
        conn.bring_next();
        assert!(matches!(conn.broken, Some(Error::Closed)), "kept, not lost");
        let mut out = vec![0; offer.block_len(3)];
        assert!(matches!(conn.fetch(3, &mut out), Err(Error::Closed)));
    }

    #[test]
    fn reads_in_any_order_with_the_computer_cutting_what_it_sends_anywhere_get_the_right_bytes() {
        for seed in 1..=12u64 {
            let (mut conn, package, offer) = serving(97, true);
            if seed > 6 {
                delay(&mut conn);
            }
            let mut draw = Lcg(seed);
            if seed.is_multiple_of(2) {
                conn.link.cuts = Some(Lcg(seed * 7));
            }
            conn.link.okays_late = seed % 3 == 1;
            let blocks = offer.blocks();
            let mut index = 0;
            for _ in 0..1500 {
                index = match draw.next() % 10 {
                    0..=5 => (index + 1) % blocks,
                    6 => draw.next() % blocks,
                    7 => index.saturating_sub(1 + draw.next() % 3),
                    8 => index,
                    _ => blocks - 1 - draw.next() % 3,
                };
                read(&mut conn, &offer, &package, index);
                if !draw.next().is_multiple_of(3) {
                    conn.bring_next();
                }
            }
            conn.finish().unwrap();
            assert_eq!(conn.into_link().ended, Some((*DONE, 0)), "seed {seed}: nothing owed when serving ended");
        }
    }

    #[test]
    fn a_zip64_release_zip_of_5_gib_is_told_and_its_script_read_over_sideload() {
        use crate::package::{identify, Package, UPDATE_BINARY};
        let script = b"#!/sbin/sh\nexit 0\n";
        let (size, block) = (crate::testzip::release_zip(script).len, 65536);
        let computer = |cuts| {
            let mut zip = crate::testzip::release_zip(script);
            let mut c = Computer::from(
                Box::new(move |at, len| {
                    let mut v = vec![0; len];
                    zip.seek(SeekFrom::Start(at)).unwrap();
                    zip.read_exact(&mut v).unwrap();
                    v
                }),
                size,
                block,
            );
            c.cuts = cuts;
            c
        };
        for cuts in [None, Some(Lcg(3))] {
            let offer = Offer { size, block_size: block as u32 };
            let mut conn = Connection::new(computer(cuts), Vec::new());
            conn.stream = Some(Stream::new(REMOTE, None));
            conn.offer = Some(offer);
            let mut zip = Sideloaded { conn, offer, block: vec![0; block], current: None, at: 0 };
            assert_eq!(identify(&mut zip).unwrap(), Package::Script);
            zip.seek(SeekFrom::Start(0)).unwrap();
            let mut archive = zip::ZipArchive::new(zip).unwrap();
            let mut got = Vec::new();
            archive.by_name(UPDATE_BINARY).unwrap().read_to_end(&mut got).unwrap();
            assert_eq!(got, script, "the script past 4 GiB, its checksum checked");
            let mut zip = archive.into_inner();
            zip.conn.finish().unwrap();
            let computer = zip.conn.into_link();
            assert_eq!(computer.ended, Some((*DONE, 0)));
            assert!(computer.asked.len() < 64, "only the zip's ends were asked for: {} blocks", computer.asked.len());
        }
    }

    #[test]
    fn a_block_of_the_wrong_length_is_refused() {
        let (mut conn, _, _) = serving(10, false);
        let mut out = vec![0; 100];
        assert!(matches!(conn.fetch(0, &mut out), Err(Error::Protocol(_))));
    }

    #[test]
    fn headers_carry_the_inverted_command_and_a_checksum_only_on_the_first_version() {
        let p = Packet::new(WRTE, 1, 7, *b"00000042");
        let h = p.header(VERSION);
        assert_eq!(&h[..4], b"WRTE");
        assert_eq!(u32::from_le_bytes(h[12..16].try_into().unwrap()), 8);
        assert_eq!(u32::from_le_bytes(h[16..20].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(h[20..24].try_into().unwrap()), !WRTE);
        let old = p.header(VERSION_MIN);
        assert_eq!(u32::from_le_bytes(old[16..20].try_into().unwrap()), 8 * u32::from(b'0') + 4 + 2);
        let back = Header::parse(&h).unwrap();
        assert_eq!(back, Header { command: WRTE, arg0: 1, arg1: 7, len: 8, check: 0 });
    }

    #[test]
    fn broken_headers_are_refused() {
        let mut h = Packet::new(OKAY, 1, 2, []).header(VERSION);
        h[20] ^= 1;
        assert!(matches!(Header::parse(&h), Err(Error::Protocol(_))));
        let mut big = Packet::new(WRTE, 1, 2, []).header(VERSION);
        big[12..16].copy_from_slice(&(MAX_PAYLOAD + 1).to_le_bytes());
        assert!(matches!(Header::parse(&big), Err(Error::Protocol(_))));
        let unknown = Packet::new(0x1234_5678, 0, 0, []).header(VERSION);
        assert!(matches!(Header::parse(&unknown), Err(Error::Protocol(_))));
    }

    #[test]
    fn the_banner_names_the_mode_and_the_product_like_adbd_does() {
        assert_eq!(
            banner(SIDELOAD, "ishtar", "2304FPN6DC", "ishtar"),
            b"sideload::ro.product.name=ishtar;ro.product.model=2304FPN6DC;ro.product.device=ishtar;features=delayed_ack".to_vec()
        );
        assert!(banner(RESCUE, "ishtar", "2304FPN6DC", "ishtar").starts_with(b"rescue::"));
    }

    #[test]
    fn services_are_read_as_adb_names_them() {
        assert_eq!(
            service(b"sideload-host:7340032000:65536\0"),
            Service::SideloadHost(Offer { size: 7_340_032_000, block_size: 65536 })
        );
        assert_eq!(service(b"sideload:123456\0"), Service::Sideload);
        assert_eq!(service(b"shell:ls\0"), Service::Other("shell:ls".into()));
        assert_eq!(service(b"sideload-host:x:1\0"), Service::Other("sideload-host:x:1".into()));
    }

    #[test]
    fn the_services_of_rescue_are_read_too() {
        assert_eq!(service(b"rescue-install:4096:4096\0"), Service::RescueInstall(Offer { size: 4096, block_size: 4096 }));
        assert_eq!(service(b"rescue-getprop:ro.build.fingerprint\0"), Service::RescueGetprop("ro.build.fingerprint".into()));
        assert_eq!(service(b"rescue-getprop:\0"), Service::RescueGetprop(String::new()), "all that rescue answers for");
        assert_eq!(service(b"rescue-wipe:userdata:8\0"), Service::RescueWipe { target: "userdata".into(), size: 8 });
        assert_eq!(service(b"rescue-wipe:userdata\0"), Service::Other("rescue-wipe:userdata".into()));
        assert_eq!(service(b"reboot:bootloader\0"), Service::Reboot("bootloader".into()));
        assert_eq!(service(b"reboot:\0"), Service::Reboot(String::new()));
    }

    fn props(name: &str) -> Option<String> {
        match name {
            BATTERY_LEVEL => Some("76".into()),
            "ro.product.device" => Some("ishtar".into()),
            "ro.build.tags" => Some(String::new()),
            "ro.serialno" => Some("2674dc3e".into()),
            _ => None,
        }
    }

    #[test]
    fn rescue_answers_only_for_what_it_may_tell() {
        assert_eq!(rescue_getprop("ro.product.device", props), "ishtar\n");
        assert_eq!(rescue_getprop(BATTERY_LEVEL, props), "76\n");
        assert_eq!(rescue_getprop("ro.serialno", props), "\n", "the serial is not rescue's to give");
        assert_eq!(rescue_getprop("ro.build.id", props), "\n", "a name with no value");
    }

    #[test]
    fn rescue_gives_all_it_may_tell_for_an_empty_name() {
        assert_eq!(rescue_getprop("", props), "[rescue.battery_level]: [76]\n[ro.product.device]: [ishtar]\n");
        assert_eq!(rescue_getprop("", |_| None), "\n");
    }

    #[test]
    fn a_wipe_is_answered_padded_to_what_the_computer_reads() {
        assert_eq!(rescue_wiped(true, 8), b"DONEDONE");
        assert_eq!(rescue_wiped(false, 10), b"FAILFAIL\0\0");
    }

    #[test]
    fn offers_are_cut_into_blocks_and_checked() {
        let offer = Offer { size: 65536 * 3 + 100, block_size: 65536 };
        assert_eq!(offer.blocks(), 4);
        assert_eq!(offer.block_len(0), 65536);
        assert_eq!(offer.block_len(3), 100);
        assert!(offer.check().is_ok());
        assert!(Offer { size: 0, block_size: 65536 }.check().is_err());
        assert!(Offer { size: 10, block_size: 512 }.check().is_err());
        assert!(Offer { size: 65536 * (MAX_BLOCKS + 1), block_size: 65536 }.check().is_err());
    }
}
