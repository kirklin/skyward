//! The time, asked over SNTP of servers on the internet. A phone whose
//! time daemon never stored how far its real-time clock is from the real
//! time, as after it was flashed, starts its clock days after 1970; a
//! network that reaches the internet tells it the time.

use crate::dns;
use anyhow::{anyhow, bail, ensure, Context, Result};
use sntpc::{NtpContext, NtpTimestampGenerator, NtpUdpSocket};
use std::cell::RefCell;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The servers asked, one after another until one gives the time. Alibaba's
/// and Tencent's answer on the Chinese mainland, where some of the others
/// are not reached; the others answer around the world, where those two
/// may be far away.
pub const SERVERS: [&str; 6] = ["ntp.aliyun.com", "time.cloudflare.com", "ntp.tencent.com", "time.apple.com", "pool.ntp.org", "time.google.com"];

pub const PORT: u16 = 123;

/// How long a server gets to answer.
const WAIT: Duration = Duration::from_secs(3);

/// How many of the addresses a name has are asked before the next name
/// is.
const ADDRESSES: usize = 2;

/// No time before this is believed, in Unix seconds: the first of December
/// 2026, when this was written.
const EARLIEST: u64 = 1_796_083_200;

/// Nor is a time from this on: the first of January 2100. The seconds a
/// server sends start over every 136 years, and are read as the time
/// nearest the phone's own clock, which may stand in 1970.
const LATEST: u64 = 4_102_444_800;

/// The time a server gave, and when it was heard on the clock that only
/// runs forward, which setting the system clock does not move.
#[derive(Debug, Clone)]
pub struct Time {
    unix: Duration,
    heard: Instant,
    /// The server that gave it, by name and address.
    pub server: String,
    /// How many servers stand between that one and a reference clock, itself
    /// counted.
    pub stratum: u8,
}

impl Time {
    /// The time now, since 1970 began: what the server gave, and how long
    /// ago it was heard.
    pub fn now(&self) -> Duration {
        self.unix + self.heard.elapsed()
    }
}

/// Whether the clock has been set from the network since the recovery
/// started, and so whether a network found to reach the internet is asked
/// the time. The time got once is enough; servers that gave none are
/// asked again when a network is next found to reach the internet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sought {
    #[default]
    Unset,
    /// The servers are being asked; `again` once a network has been found
    /// to reach the internet since they began to be.
    Asking {
        again: bool,
    },
    Set,
}

impl Sought {
    /// A network was found to reach the internet: whether the servers are
    /// to be asked now.
    pub fn online(&mut self) -> bool {
        match self {
            Sought::Unset => {
                *self = Sought::Asking { again: false };
                true
            }
            Sought::Asking { again } => {
                *again = true;
                false
            }
            Sought::Set => false,
        }
    }

    /// The servers asked gave no time: whether a network has been found to
    /// reach the internet since they began to be asked, through which they
    /// may answer where they did not through the one before.
    pub fn failed(&mut self) -> bool {
        let again = *self == Sought::Asking { again: true };
        *self = Sought::Unset;
        again
    }

    /// The clock was set to the time a server gave.
    pub fn set(&mut self) {
        *self = Sought::Set;
    }
}

/// The time, asked of [`SERVERS`] in turn, their names looked up in the
/// DNS servers `dns`.
pub fn query(dns: &[Ipv4Addr]) -> Result<Time> {
    let servers = SERVERS.map(|host| (host, PORT));
    ask_each(&servers, dns, WAIT, system_clock)
}

/// The system clock, since 1970 began.
fn system_clock() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// Ask each of `servers`, a name and a port, until one gives the time,
/// each address getting `wait` to answer; where none does, why each did
/// not. `clock` reads the phone's own clock.
fn ask_each(servers: &[(&str, u16)], dns: &[Ipv4Addr], wait: Duration, clock: fn() -> Duration) -> Result<Time> {
    let mut tried = Vec::new();
    for &(host, port) in servers {
        let addresses = match dns::lookup(host, dns) {
            Ok(addresses) => addresses,
            Err(e) => {
                tried.push(format!("{host}: {e:#}"));
                continue;
            }
        };
        for address in addresses.into_iter().take(ADDRESSES) {
            match ask(SocketAddrV4::new(address, port), wait, clock) {
                Ok((unix, heard, stratum)) => return Ok(Time { unix, heard, server: format!("{host} at {address}"), stratum }),
                Err(e) => tried.push(format!("{host} at {address}: {e:#}")),
            }
        }
    }
    Err(anyhow!("no server gave the time: {}", tried.join("; ")))
}

/// The phone's own clock as the SNTP library reads it: once for the
/// question, which the answer has to carry back, and once as the answer
/// comes.
#[derive(Clone, Copy)]
struct Stamp {
    clock: fn() -> Duration,
    read: Duration,
}

impl NtpTimestampGenerator for Stamp {
    fn init(&mut self) {
        self.read = (self.clock)();
    }

    fn timestamp_sec(&self) -> u64 {
        self.read.as_secs()
    }

    fn timestamp_subsec_micros(&self) -> u32 {
        self.read.subsec_micros()
    }
}

/// A socket that sends to one server and hears only what comes from it,
/// and keeps why sending or hearing failed: the library says only that it
/// did.
struct Socket {
    socket: UdpSocket,
    server: SocketAddr,
    failed: RefCell<Option<std::io::Error>>,
}

impl Socket {
    fn fail(&self, e: std::io::Error) -> sntpc::Error {
        *self.failed.borrow_mut() = Some(e);
        sntpc::Error::Network
    }
}

impl NtpUdpSocket for Socket {
    async fn send_to(&self, buf: &[u8], _to: SocketAddr) -> sntpc::Result<usize> {
        self.socket.send(buf).map_err(|e| self.fail(e))
    }

    async fn recv_from(&self, buf: &mut [u8]) -> sntpc::Result<(usize, SocketAddr)> {
        loop {
            match self.socket.recv(buf) {
                Ok(n) => return Ok((n, self.server)),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(self.fail(e)),
            }
        }
    }
}

/// Ask the server at `at`, which gets `wait` to answer: the time as its
/// answer came, since 1970 began, when that was, and the server's stratum.
/// The library takes an answer only from a server, in answer to the very
/// question sent, whose own clock is set and no more than 15 servers from
/// a reference clock; the time it gives is the server's as it sent its
/// answer, and half of what the way there and back took.
fn ask(at: SocketAddrV4, wait: Duration, clock: fn() -> Duration) -> Result<(Duration, Instant, u8)> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).context("make an SNTP socket")?;
    socket.connect(at).with_context(|| format!("send to {at}"))?;
    socket.set_read_timeout(Some(wait)).context("time the SNTP socket")?;
    socket.set_write_timeout(Some(wait)).context("time the SNTP socket")?;
    let socket = Socket { socket, server: SocketAddr::V4(at), failed: RefCell::new(None) };
    let context = NtpContext::new(Stamp { clock, read: Duration::ZERO });
    let answer = match sntpc::sync::get_time(socket.server, &socket, context) {
        Ok(answer) => answer,
        Err(e) => match socket.failed.take() {
            Some(io) if matches!(io.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => bail!("no answer in {} ms", wait.as_millis()),
            Some(io) => return Err(io).context("no answer"),
            None => bail!("{}", untaken(e)),
        },
    };
    let heard = Instant::now();
    let sent = Duration::new(answer.sec(), sntpc::fraction_to_nanoseconds(answer.sec_fraction()));
    let unix = sent + Duration::from_micros(answer.roundtrip() / 2);
    ensure!((EARLIEST..LATEST).contains(&unix.as_secs()), "it gives a time that cannot be, {} s after 1970 began", unix.as_secs());
    Ok((unix, heard, answer.stratum()))
}

/// Why the library did not take a server's answer.
fn untaken(e: sntpc::Error) -> String {
    match e {
        sntpc::Error::IncorrectOriginTimestamp => "its answer is to another question".into(),
        sntpc::Error::IncorrectMode => "its answer is not a server's".into(),
        sntpc::Error::KissOfDeath(code) => format!("it turns the phone away ({})", code.as_str()),
        sntpc::Error::UnsynchronizedClock => "its own clock is not set".into(),
        sntpc::Error::IncorrectStratumHeaders => "it is too far from a reference clock".into(),
        sntpc::Error::IncorrectPayload => "its answer is cut short".into(),
        other => format!("its answer is not taken: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;
    use std::thread;

    /// How long a server on this computer gets to answer.
    const SHORT: Duration = Duration::from_millis(300);

    /// 2027-03-04T05:06:07.5Z.
    const SERVED: Duration = Duration::new(1_804_136_767, 500_000_000);

    /// `unix` as SNTP sends a time: the seconds since 1900 began, as many
    /// as fit in four bytes, and the fraction of a second in four more.
    fn stamp(unix: Duration) -> [u8; 8] {
        let seconds = (unix.as_secs() + 2_208_988_800) as u32;
        let fraction = (u64::from(unix.subsec_nanos()) << 32) / 1_000_000_000;
        (u64::from(seconds) << 32 | fraction).to_be_bytes()
    }

    /// What a server whose clock says `unix` answers to `asked`: version
    /// 4, from a server at stratum 2, the question's own time sent back.
    fn served(asked: &[u8], unix: Duration) -> Vec<u8> {
        let mut answer = vec![0u8; 48];
        answer[0] = 4 << 3 | 4;
        answer[1] = 2;
        answer[2] = 6;
        answer[3] = -20i8 as u8;
        answer[4..8].copy_from_slice(&0x100u32.to_be_bytes());
        answer[8..12].copy_from_slice(&0x100u32.to_be_bytes());
        answer[12..16].copy_from_slice(&[10, 0, 0, 1]);
        answer[16..24].copy_from_slice(&stamp(unix - Duration::from_secs(16)));
        answer[24..32].copy_from_slice(&asked[40..48]);
        answer[32..40].copy_from_slice(&stamp(unix));
        answer[40..48].copy_from_slice(&stamp(unix));
        answer
    }

    /// A server on this computer that answers each question it is asked
    /// as `reply` makes of it, for as long as the test runs, and the port
    /// it listens at.
    fn serving(reply: impl Fn(&[u8]) -> Vec<u8> + Send + 'static) -> u16 {
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = udp.local_addr().unwrap().port();
        thread::spawn(move || {
            let mut buf = [0u8; 1500];
            loop {
                let (n, from) = udp.recv_from(&mut buf).unwrap();
                udp.send_to(&reply(&buf[..n]), from).unwrap();
            }
        });
        port
    }

    /// A server that is asked and never answers, held for as long as the
    /// socket is.
    fn silent() -> (UdpSocket, u16) {
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = udp.local_addr().unwrap().port();
        (udp, port)
    }

    /// The clock of a phone whose time daemon stored nothing: days after
    /// 1970, and running.
    fn unset_clock() -> Duration {
        static STARTED: OnceLock<Instant> = OnceLock::new();
        Duration::from_secs(411_912) + STARTED.get_or_init(Instant::now).elapsed()
    }

    fn ask_at(port: u16) -> Result<(Duration, Instant, u8)> {
        ask(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port), SHORT, system_clock)
    }

    fn why(port: u16) -> String {
        ask_at(port).unwrap_err().to_string()
    }

    #[test]
    fn a_server_s_answer_gives_its_time() {
        let port = serving(|asked| served(asked, SERVED));
        let (unix, _, stratum) = ask_at(port).unwrap();
        assert!(unix >= SERVED && unix < SERVED + SHORT, "{unix:?}");
        assert_eq!(stratum, 2);
    }

    #[test]
    fn a_clock_days_after_1970_is_told_the_real_time() {
        let port = serving(|asked| served(asked, SERVED));
        let (unix, _, _) = ask(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port), SHORT, unset_clock).unwrap();
        assert!(unix >= SERVED && unix < SERVED + SHORT, "{unix:?}");
        // The seconds sent start over in 2036.
        let later = Duration::from_secs(2_208_988_800);
        let port = serving(move |asked| served(asked, later));
        let (unix, _, _) = ask(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port), SHORT, unset_clock).unwrap();
        assert!(unix >= later && unix < later + SHORT, "{unix:?}");
    }

    #[test]
    fn the_time_runs_on_from_when_it_was_heard() {
        let heard = Instant::now();
        let time = Time { unix: SERVED, heard, server: "a server".into(), stratum: 2 };
        thread::sleep(Duration::from_millis(20));
        let now = time.now();
        assert!(now >= SERVED + Duration::from_millis(20) && now <= SERVED + heard.elapsed(), "{now:?}");
    }

    #[test]
    fn an_answer_to_another_question_is_not_taken() {
        let port = serving(|asked| {
            let mut answer = served(asked, SERVED);
            answer[31] ^= 1;
            answer
        });
        assert_eq!(why(port), "its answer is to another question");
    }

    #[test]
    fn only_a_server_s_answer_is_taken() {
        for mode in [1, 2, 3, 5, 6] {
            let port = serving(move |asked| {
                let mut answer = served(asked, SERVED);
                answer[0] = 4 << 3 | mode;
                answer
            });
            assert_eq!(why(port), "its answer is not a server's", "mode {mode}");
        }
        // The question itself, sent back as it came.
        let port = serving(|asked| asked.to_vec());
        assert!(ask_at(port).is_err());
    }

    #[test]
    fn a_server_with_no_time_of_its_own_is_not_believed() {
        let port = serving(|asked| {
            let mut answer = served(asked, SERVED);
            answer[1] = 0;
            answer[12..16].copy_from_slice(b"RATE");
            answer
        });
        assert_eq!(why(port), "it turns the phone away (RATE)");
        let port = serving(|asked| {
            let mut answer = served(asked, SERVED);
            answer[1] = 16;
            answer
        });
        assert_eq!(why(port), "it is too far from a reference clock");
        let port = serving(|asked| {
            let mut answer = served(asked, SERVED);
            answer[0] |= 3 << 6;
            answer
        });
        assert_eq!(why(port), "its own clock is not set");
        let port = serving(|asked| served(asked, SERVED)[..40].to_vec());
        assert_eq!(why(port), "its answer is cut short");
    }

    #[test]
    fn a_time_that_cannot_be_is_not_believed() {
        let port = serving(|asked| served(asked, Duration::from_secs(EARLIEST - 1)));
        assert_eq!(why(port), format!("it gives a time that cannot be, {} s after 1970 began", EARLIEST - 1));
        let port = serving(|asked| served(asked, Duration::from_secs(LATEST)));
        assert_eq!(why(port), format!("it gives a time that cannot be, {LATEST} s after 1970 began"));
        let port = serving(|asked| served(asked, Duration::from_secs(EARLIEST)));
        assert!(ask_at(port).is_ok(), "the earliest time believed");
    }

    #[test]
    fn a_server_that_does_not_answer_is_waited_for_no_longer_than_its_wait() {
        let (held, port) = silent();
        let began = Instant::now();
        assert_eq!(why(port), "no answer in 300 ms");
        assert!(began.elapsed() >= SHORT && began.elapsed() < SHORT * 3, "{:?}", began.elapsed());
        drop(held);
    }

    #[test]
    fn the_servers_are_asked_in_turn_until_one_gives_the_time() {
        let (held, unanswering) = silent();
        let wrong = serving(|asked| {
            let mut answer = served(asked, SERVED);
            answer[24] ^= 0x80;
            answer
        });
        let right = serving(|asked| served(asked, SERVED));
        let unasked = serving(|asked| served(asked, SERVED + Duration::from_secs(86_400)));
        let servers = [("127.0.0.1", unanswering), ("no.server.example", PORT), ("127.0.0.1", wrong), ("127.0.0.1", right), ("127.0.0.1", unasked)];
        let time = ask_each(&servers, &[], SHORT, system_clock).unwrap();
        assert_eq!((time.server.as_str(), time.stratum), ("127.0.0.1 at 127.0.0.1", 2));
        let now = time.now();
        assert!(now >= SERVED && now < SERVED + Duration::from_secs(60), "the third server's time, not the fourth's: {now:?}");
        drop(held);
    }

    #[test]
    fn where_no_server_gives_the_time_each_one_s_reason_is_given() {
        let (held, unanswering) = silent();
        let turning_away = serving(|asked| {
            let mut answer = served(asked, SERVED);
            answer[1] = 0;
            answer[12..16].copy_from_slice(b"DENY");
            answer
        });
        let servers = [("127.0.0.1", unanswering), ("no.server.example", PORT), ("127.0.0.1", turning_away)];
        let why = ask_each(&servers, &[], SHORT, system_clock).unwrap_err().to_string();
        assert_eq!(
            why,
            "no server gave the time: 127.0.0.1 at 127.0.0.1: no answer in 300 ms; no.server.example: the network gave no DNS server; \
             127.0.0.1 at 127.0.0.1: it turns the phone away (DENY)"
        );
        drop(held);
    }

    /// The servers do not answer through the first network found to reach
    /// the internet, and do through the next; the one after that has
    /// nothing left to ask.
    #[test]
    fn servers_that_gave_no_time_are_asked_again_when_a_network_next_reaches_the_internet() {
        let (held, unanswering) = silent();
        let answering = serving(|asked| served(asked, SERVED));
        let mut sought = Sought::default();
        assert!(sought.online(), "the first network has the servers asked");
        assert!(ask_each(&[("127.0.0.1", unanswering)], &[], SHORT, system_clock).is_err());
        assert!(!sought.failed(), "no network reached the internet meanwhile");
        assert_eq!(sought, Sought::Unset);
        assert!(sought.online(), "the next network has them asked again");
        let time = ask_each(&[("127.0.0.1", answering)], &[], SHORT, system_clock).unwrap();
        assert!(time.now() >= SERVED);
        sought.set();
        assert!(!sought.online(), "the time got once is enough");
        assert_eq!(sought, Sought::Set);
        drop(held);
    }

    /// A network left for another while the servers were being asked
    /// through it: they are asked again through the other as soon as the
    /// first asking fails.
    #[test]
    fn a_network_found_to_reach_the_internet_while_the_servers_are_asked_has_them_asked_again() {
        let mut sought = Sought::default();
        assert!(sought.online());
        assert!(!sought.online(), "one asking at a time");
        assert!(sought.failed(), "asked again at once");
        assert!(sought.online());
        assert!(!sought.failed());
        assert!(sought.online());
        assert!(!sought.online());
        sought.set();
        assert_eq!(sought, Sought::Set, "an answer that came all the same is enough");
    }
}
