//! The phone's WLAN inside the recovery, on a thread of its own: the driver
//! brought up, the phone's own wpa_supplicant joining networks, and an
//! address asked for over DHCP and kept. The screen is told how things
//! stand each time that changes.

use anyhow::{bail, ensure, Context, Result};
use skyward_config::{Firmware, Wlan as Config};
use skyward_net::dhcp::{self, Lease};
use skyward_net::http::Servers;
use skyward_net::iface;
use skyward_net::reach::{self, Reach};
use skyward_net::supplicant::{self, Bss, Control, Event as Told, Security};
use skyward_net::wlan::{self, Joined, Link, Next, Power, Stage, Traffic, Wlan};
use skyward_sys::worker::{self, Teller};
use std::fs;
use std::net::Ipv4Addr;
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// The first folder the firmware loader looks in that a recovery can
/// write.
const FIRMWARE: &str = "/etc/firmware";

/// Where a partition a firmware file is read from is mounted meanwhile.
const PARTITIONS: &str = "/skyward/wlan";

/// The supplicant's settings, and the folder of its control socket, in the
/// recovery service's own folder.
const HOME: &str = "/skyward/run/supplicant";

/// The user the supplicant takes on as it starts, who has to be able to
/// make its socket.
const WIFI: u32 = 1010;

/// How long the driver may take to make its interface, the chip's firmware
/// loading meanwhile.
const INTERFACE_WAIT: Duration = Duration::from_secs(20);

/// How often the interface is looked for, and asked to be taken up.
const INTERFACE_POLL: Duration = Duration::from_millis(100);

/// How long the supplicant may take to open its control socket.
const SOCKET_WAIT: Duration = Duration::from_secs(10);

/// How long the supplicant gets to end once asked to.
const END_WAIT: Duration = Duration::from_secs(3);

/// How often a network joined is read for its signal.
const POLL: Duration = Duration::from_secs(5);

/// How often what went over the interface is counted, for how fast it
/// goes.
const TRAFFIC: Duration = Duration::from_secs(1);

/// How long after the network gave no address it is asked again.
const RETRY: Duration = Duration::from_secs(10);

/// A start can fail while the chip is still calibrating even after the
/// interface turned up: the supplicant then starts on an unready driver and
/// ends at once. A start that fails is tried again a few times, so a boot
/// that happens to race the calibration recovers on its own.
const START_RETRY: Duration = Duration::from_secs(2);
const START_TRIES: u8 = 5;

/// How many times in a row asking for an address may come to nothing before
/// the network is joined anew: an association that came up wrong is the
/// likelier cause than a network with no server.
const ADDRESS_TRIES: u8 = 3;

/// How long the interface is waited on for a carrier before an address is
/// asked for, and how long after it is given one it is waited on further.
const CARRIER_WAIT: Duration = Duration::from_secs(5);
const CARRIER_SETTLE: Duration = Duration::from_millis(300);

/// How long after a scan that found nothing another is asked for while
/// nothing is joined, and how many times: the first scan after the driver
/// comes up often comes back empty, which is not the same as no network
/// being in range.
const SCAN_AGAIN: Duration = Duration::from_secs(4);
const SCANS: u8 = 8;

/// What the screen asks of the WLAN.
pub enum Command {
    On,
    Off,
    Scan,
    Join { ssid: Vec<u8>, name: String, security: Security, password: String },
    Leave,
}

/// How often a kept network is joined again by itself before it is left
/// alone until it is chosen again: a network that comes back into range is
/// joined once more, one that keeps failing is not tried for ever.
const JOINS: u8 = 3;

/// A network the WLAN joins again by itself: one kept from a start before,
/// and one joined now, with what was typed for it.
#[derive(Clone)]
pub struct Kept {
    pub ssid: Vec<u8>,
    pub name: String,
    pub security: Security,
    pub password: String,
}

/// What comes to the thread: a command, how asking for an address went,
/// how far the network joined reaches, or that the screen has let the
/// thread go.
enum Inbox {
    Command(Command),
    Address(u64, Result<Asked>),
    Reach(u64, Reach),
    End,
}

enum Asked {
    Got(Lease),
    Kept(dhcp::Kept),
}

/// What the thread tells the screen: how the WLAN stands, or how fast data
/// went over it in the last second.
enum Report {
    Wlan(Wlan),
    Traffic(Traffic),
}

pub struct Worker {
    /// What the thread is asked, each of which wakes it.
    inbox: Teller<Inbox>,
    /// What the screen is told. The thread is waited for once it has been
    /// asked to end.
    worker: worker::Worker<Report>,
}

impl Worker {
    /// Start the thread, with the WLAN off. `modules` are the folders the
    /// driver's modules are found in, `libraries` the bundle of the vendor
    /// interface's libraries, `servers` where the DNS servers the network
    /// gives are kept for whoever looks names up, and `kept` the networks to
    /// join again by itself once a scan finds them.
    pub fn start(cfg: Config, modules: Vec<PathBuf>, libraries: Option<PathBuf>, servers: Servers, kept: Vec<Kept>) -> Result<Worker> {
        let (inbox, asked) = worker::telling().context("make the WLAN thread's inbox")?;
        let back = inbox.clone();
        let worker = worker::Worker::start("wlan", move |tell| {
            let mut s = Station { cfg, modules, libraries, servers, state: Wlan::default(), kept, tries: Vec::new(), running: None, start_retry: None, start_tries: 0, back, tell };
            s.run(&asked);
        })?;
        Ok(Worker { inbox, worker })
    }

    pub fn send(&self, c: Command) {
        self.inbox.tell(Inbox::Command(c));
    }

    /// Readable while the screen has something to be told.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// How the WLAN stands now, and how fast data went over it in the last
    /// second, each if told since the last call.
    pub fn told(&self) -> (Option<Wlan>, Option<Traffic>) {
        let (mut wlan, mut traffic) = (None, None);
        for report in self.worker.events() {
            match report {
                Report::Wlan(w) => wlan = Some(w),
                Report::Traffic(t) => traffic = Some(t),
            }
        }
        (wlan, traffic)
    }
}

impl Drop for Worker {
    /// The WLAN goes off with the thread.
    fn drop(&mut self) {
        self.inbox.tell(Inbox::End);
    }
}

/// The supplicant running, and the address the network gave.
struct Running {
    child: Child,
    control: Control,
    monitor: Control,
    mac: [u8; 6],
    found: Vec<Bss>,
    lease: Option<Held>,
    /// The thread asking for an address or to keep one, and its number;
    /// what an earlier one answers is let go.
    asking: Option<(u64, Arc<AtomicBool>)>,
    asked: u64,
    /// The number of the last look at how far the network reaches; what an
    /// earlier one finds is let go.
    probed: u64,
    /// When the last scan was asked for, and how many were asked for since
    /// the WLAN came up while nothing was joined.
    scanned_at: Option<Instant>,
    scans: u8,
    /// How many times in a row the network gave no address.
    no_address: u8,
    /// When to ask for an address again after the network gave none.
    retry_at: Option<Instant>,
    polled_at: Instant,
    /// What had gone over the interface when last counted, while it has an
    /// address.
    counted: Option<Counted>,
}

/// The interface's totals in and out, in bytes, and when they were read.
#[derive(Clone, Copy)]
struct Counted {
    at: Instant,
    rx: u64,
    tx: u64,
}

/// A lease, when it was given, and how far keeping it has come: 0 asks its
/// server at the renewal time, 1 any server at the rebinding time, 2 lets
/// it go when it runs out.
struct Held {
    lease: Lease,
    at: Instant,
    phase: u8,
}

impl Held {
    fn due(&self) -> Instant {
        let after = match self.phase {
            0 => self.lease.renew,
            1 => self.lease.rebind,
            _ => self.lease.seconds,
        };
        self.at + Duration::from_secs(after.into())
    }
}

struct Station {
    cfg: Config,
    modules: Vec<PathBuf>,
    libraries: Option<PathBuf>,
    servers: Servers,
    state: Wlan,
    /// The networks joined again by itself, the one kept last at the end.
    kept: Vec<Kept>,
    /// How often each of them has been joined again by itself since it was
    /// chosen, which is not once the phone keeps a network it cannot reach.
    tries: Vec<(Vec<u8>, u8)>,
    running: Option<Running>,
    /// When a start that failed is tried again, and how many times it has
    /// been tried since it was asked for.
    start_retry: Option<Instant>,
    start_tries: u8,
    /// What a thread asking for an address, or looking how far the
    /// network reaches, answers to: the thread's own inbox.
    back: Teller<Inbox>,
    tell: Teller<Report>,
}

impl Station {
    fn run(&mut self, asked: &worker::Told<Inbox>) {
        let mut told = self.state.clone();
        loop {
            let mut fds = vec![libc::pollfd { fd: asked.fd(), events: libc::POLLIN, revents: 0 }];
            if let Some(r) = &self.running {
                fds.push(libc::pollfd { fd: r.monitor.fd(), events: libc::POLLIN, revents: 0 });
            }
            let timeout = self.next().map_or(-1, |at| at.saturating_duration_since(Instant::now()).as_millis().min(60_000) as i32);
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) } < 0 {
                let e = std::io::Error::last_os_error();
                assert_eq!(e.kind(), std::io::ErrorKind::Interrupted, "poll the WLAN thread's inputs: {e}");
            }
            for message in asked.take() {
                match message {
                    Inbox::Command(c) => self.command(c),
                    Inbox::Address(n, answer) => self.addressed(n, answer),
                    Inbox::Reach(n, reach) => self.reached(n, reach),
                    Inbox::End => return self.off(),
                }
            }
            self.listen();
            self.timers();
            if self.state != told {
                told = self.state.clone();
                self.tell.tell(Report::Wlan(told.clone()));
            }
        }
    }

    /// The soonest a timer is due.
    fn next(&self) -> Option<Instant> {
        let start = self.start_retry;
        let r = self.running.as_ref();
        let poll = r.filter(|_| matches!(self.state.joined, Some(Joined { stage: Stage::Connected(_), .. }))).map(|r| r.polled_at + POLL);
        let count = r.and_then(|r| r.lease.as_ref().map(|_| r.counted.map_or_else(Instant::now, |c| c.at + TRAFFIC)));
        let scan = r.and_then(|r| (r.scans < SCANS).then(|| r.scanned_at.map(|at| at + SCAN_AGAIN)).flatten());
        let live = [r.and_then(|r| r.lease.as_ref().filter(|_| r.asking.is_none()).map(Held::due)), r.and_then(|r| r.retry_at), poll, count, scan]
            .into_iter()
            .flatten()
            .min();
        [start, live].into_iter().flatten().min()
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::On => {
                // A fresh request starts the count over; a retry scheduled
                // by an earlier failure calls on() with the count kept.
                self.start_tries = 0;
                self.on();
            }
            Command::Off => self.off(),
            Command::Scan => {
                if let Some(r) = &mut self.running {
                    // A scan under way answers FAIL-BUSY, and its results
                    // come all the same; one the driver will not start yet is
                    // asked for again rather than taken for the WLAN going
                    // away.
                    if let Err(e) = r.control.ask("SCAN") {
                        let _ = skyward_sys::kmsg(&format!("the scan did not start: {e:#}"));
                    }
                    r.scanned_at = Some(Instant::now());
                }
            }
            Command::Join { ssid, name, security, password } => {
                self.remember(Kept { ssid: ssid.clone(), name: name.clone(), security, password: password.clone() });
                // A network the pages join is one the user chose: what it took
                // to join it again by itself starts over.
                self.tries.retain(|(kept, _)| kept != &ssid);
                self.start_join(ssid, name, security, password);
            }
            Command::Leave => {
                self.unaddress();
                if let Some(r) = &self.running
                    && let Err(e) = r.control.order("REMOVE_NETWORK all")
                {
                    self.lost(e);
                }
                // The network let go is not joined again by itself.
                if let Some(left) = self.state.joined.take() {
                    self.forget(&left.ssid);
                }
            }
        }
    }

    fn on(&mut self) {
        if self.running.is_some() {
            return;
        }
        self.start_retry = None;
        self.state.power = Power::Starting;
        self.tell.tell(Report::Wlan(self.state.clone()));
        match self.start() {
            Ok(r) => {
                self.running = Some(r);
                self.state.power = Power::On;
                self.command(Command::Scan);
            }
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("the WLAN did not come up: {e:#}"));
                if self.start_tries < START_TRIES {
                    self.start_tries += 1;
                    self.start_retry = Some(Instant::now() + START_RETRY);
                } else {
                    self.state.power = Power::Failed(format!("{e:#}"));
                }
            }
        }
    }

    fn start(&self) -> Result<Running> {
        bring_up(&self.cfg, &self.modules)?;
        let mut child = start_supplicant(&self.cfg, self.libraries.as_deref())?;
        let socket = Path::new(HOME).join("sockets").join(&self.cfg.interface);
        let connected = (|| -> Result<(Control, Control)> {
            let control = Control::open(&socket)?;
            ensure!(control.ask("PING")?.trim_end() == "PONG", "wpa_supplicant does not answer PING");
            let monitor = Control::open(&socket)?;
            monitor.attach()?;
            Ok((control, monitor))
        })();
        let (control, monitor) = match connected {
            Ok(both) => both,
            Err(e) => {
                end(&mut child, None);
                return Err(e);
            }
        };
        // This can fail after the supplicant was started. End it here,
        // or a retry leaves an orphan holding the control socket.
        let mac = match iface::hardware_address(&self.cfg.interface) {
            Ok(mac) => mac,
            Err(e) => {
                end(&mut child, None);
                return Err(e);
            }
        };
        Ok(Running {
            child,
            control,
            monitor,
            mac,
            found: Vec::new(),
            lease: None,
            asking: None,
            asked: 0,
            probed: 0,
            scanned_at: None,
            scans: 0,
            no_address: 0,
            retry_at: None,
            polled_at: Instant::now(),
            counted: None,
        })
    }

    fn off(&mut self) {
        self.start_retry = None;
        self.start_tries = 0;
        self.unaddress();
        if let Some(mut r) = self.running.take() {
            end(&mut r.child, Some(&r.control));
        }
        if let Err(e) = iface::set_up(&self.cfg.interface, false) {
            let _ = skyward_sys::kmsg(&format!("{e:#}"));
        }
        self.state = Wlan::default();
    }

    /// The supplicant no longer answers: the WLAN is off, and why is said.
    fn lost(&mut self, e: anyhow::Error) {
        let _ = skyward_sys::kmsg(&format!("the WLAN went away: {e:#}"));
        self.off();
        self.state.power = Power::Failed(format!("{e:#}"));
    }

    fn join(&self, joined: &Joined, password: &str) -> Result<()> {
        let r = self.running.as_ref().context("the WLAN is off")?;
        r.control.order("REMOVE_NETWORK all")?;
        let id: u32 = r.control.ask("ADD_NETWORK")?.trim().parse().context("wpa_supplicant numbered the network with no number")?;
        // One the last scan did not see may hide its name, as one added by
        // hand may.
        let hidden = !r.found.iter().any(|b| b.ssid == joined.ssid);
        for c in supplicant::network_commands(id, &joined.ssid, joined.security, password, hidden)? {
            r.control.order(&c)?;
        }
        r.control.order(&format!("SELECT_NETWORK {id}"))
    }

    /// Read what the supplicant has told.
    fn listen(&mut self) {
        let Some(r) = &self.running else { return };
        let messages = match r.monitor.messages() {
            Ok(m) => m,
            Err(e) => return self.lost(e),
        };
        for m in messages {
            let Some(told) = supplicant::event(&m) else { continue };
            match told {
                Told::ScanResults => {
                    if let Err(e) = self.read_scan() {
                        return self.lost(e);
                    }
                }
                Told::ScanFailed => {}
                Told::Terminating => return self.lost(anyhow::anyhow!("wpa_supplicant ended")),
                other => self.joining(&other),
            }
        }
    }

    fn read_scan(&mut self) -> Result<()> {
        let found = {
            let r = self.running.as_mut().expect("scan results come from a supplicant running");
            let mut found = Vec::new();
            let mut first = 0;
            loop {
                let page = supplicant::bss_list(&r.control.ask(&supplicant::bss_command(first))?)?;
                let Some(last) = page.last() else { break };
                first = last.id + 1;
                found.extend(page);
            }
            found
        };
        let empty = found.is_empty();
        self.state.networks = wlan::networks(&found);
        if let Some(r) = self.running.as_mut() {
            r.found = found;
            if empty {
                r.scanned_at = Some(Instant::now());
            }
        }
        self.join_kept();
        Ok(())
    }

    /// Join the network kept that is in range and has not been tried too
    /// often, where none is joined or being joined: the one kept last is
    /// tried first.
    fn join_kept(&mut self) {
        if self.state.joined.is_some() {
            return;
        }
        let Some(r) = &self.running else { return };
        let kept = self.kept.iter().rev().find(|kept| {
            self.tries_of(&kept.ssid) < JOINS && r.found.iter().any(|bss| bss.ssid == kept.ssid)
        });
        let Some(kept) = kept.cloned() else { return };
        let left = self.tried(&kept.ssid);
        let _ = skyward_sys::kmsg(&format!("joining {} again, as it was joined before ({left} of {JOINS} left)", kept.name));
        self.start_join(kept.ssid, kept.name, kept.security, kept.password);
    }

    /// How often `ssid` has been joined again by itself since it was chosen.
    fn tries_of(&self, ssid: &[u8]) -> u8 {
        self.tries.iter().find(|(kept, _)| kept == ssid).map_or(0, |(_, n)| *n)
    }

    /// `ssid` is joined again by itself once more: how many tries are left of
    /// it.
    fn tried(&mut self, ssid: &[u8]) -> u8 {
        if let Some((_, n)) = self.tries.iter_mut().find(|(kept, _)| kept == ssid) {
            *n = n.saturating_add(1);
            JOINS.saturating_sub(*n)
        } else {
            self.tries.push((ssid.to_vec(), 1));
            JOINS - 1
        }
    }

    /// Join `ssid` with `password`, told to the supplicant: what the pages
    /// ask for, and what a kept network is joined with again.
    fn start_join(&mut self, ssid: Vec<u8>, name: String, security: Security, password: String) {
        self.unaddress();
        let mut joined = Joined { ssid, name, security, stage: Stage::Joining };
        if let Err(e) = self.join(&joined, &password) {
            let _ = skyward_sys::kmsg(&format!("joining {} failed: {e:#}", joined.name));
            joined.stage = Stage::Failed;
        }
        self.state.joined = Some(joined);
    }

    fn joining(&mut self, told: &Told) {
        let Some(j) = &mut self.state.joined else { return };
        let next = j.on(told);
        match next {
            Next::Show => {}
            Next::Address => self.ask_address(),
            Next::Unaddress => self.unaddress(),
            Next::Forget => {
                // A password the network turned down is not kept to be tried
                // again. What is joined is read before the supplicant is
                // asked to remove it, as the WLAN going away leaves nothing
                // joined to read.
                if let Some(ssid) = self.state.joined.as_ref().map(|joined| joined.ssid.clone()) {
                    self.forget(&ssid);
                }
                if let Some(r) = &self.running
                    && let Err(e) = r.control.order("REMOVE_NETWORK all")
                {
                    self.lost(e);
                }
            }
        }
    }

    /// `network` is joined again by itself at a start after, the one kept
    /// last at the end.
    fn remember(&mut self, network: Kept) {
        self.kept.retain(|kept| kept.ssid != network.ssid);
        self.kept.push(network);
    }

    /// The network `ssid` is not joined again by itself.
    fn forget(&mut self, ssid: &[u8]) {
        self.kept.retain(|kept| kept.ssid != ssid);
        self.tries.retain(|(kept, _)| kept != ssid);
    }

    /// Ask the network for an address, on a thread of its own.
    fn ask_address(&mut self) {
        let interface = self.cfg.interface.clone();
        let back = self.back.clone();
        let Some(r) = &mut self.running else { return };
        r.retry_at = None;
        if let Some((_, stop)) = r.asking.take() {
            stop.store(true, Ordering::Relaxed);
        }
        r.asked += 1;
        let n = r.asked;
        let stop = Arc::new(AtomicBool::new(false));
        r.asking = Some((n, stop.clone()));
        let mac = r.mac;
        let keeping = r.lease.as_ref().map(|h| (h.lease.clone(), h.phase));
        thread::spawn(move || {
            // An association is not passing traffic the moment it is made on
            // every driver: wait for the carrier, and a moment after it, lest
            // the first request go out where nothing carries it.
            let carrier = Path::new("/sys/class/net").join(&interface).join("carrier");
            let until = Instant::now() + CARRIER_WAIT;
            while Instant::now() < until && !stop.load(Ordering::Relaxed) {
                if fs::read_to_string(&carrier).is_ok_and(|text| text.trim() == "1") {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            thread::sleep(CARRIER_SETTLE);
            let answer = match keeping {
                None => dhcp::obtain(&interface, mac, &stop).map(Asked::Got),
                Some((lease, phase)) => dhcp::keep(&interface, mac, &lease, phase > 0, &stop).map(Asked::Kept),
            };
            back.tell(Inbox::Address(n, answer));
        });
    }

    fn addressed(&mut self, n: u64, answer: Result<Asked>) {
        let Some(r) = &mut self.running else { return };
        if r.asking.as_ref().map(|(m, _)| *m) != Some(n) {
            return;
        }
        r.asking = None;
        let lease = match answer {
            Ok(Asked::Got(lease)) | Ok(Asked::Kept(dhcp::Kept::Kept(lease))) => lease,
            Ok(Asked::Kept(dhcp::Kept::Unanswered)) => {
                if let Some(h) = &mut r.lease {
                    h.phase += 1;
                }
                return;
            }
            Ok(Asked::Kept(dhcp::Kept::Refused)) => {
                self.unaddress();
                return self.ask_address();
            }
            Err(e) if e.is::<skyward_net::Stopped>() => return,
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("no address: {e:#}"));
                r.no_address += 1;
                if let Some(j) = &mut self.state.joined {
                    j.stage = Stage::NoAddress(format!("{e:#}"));
                }
                if r.no_address < ADDRESS_TRIES {
                    r.retry_at = Some(Instant::now() + RETRY);
                    return;
                }
                // Asking again where the association itself came up wrong
                // gets nowhere: the network is joined anew, and asking
                // starts over there.
                let again = self.state.joined.as_ref().and_then(|j| self.kept.iter().find(|kept| kept.ssid == j.ssid)).cloned();
                r.no_address = 0;
                if let Some(kept) = again {
                    let _ = skyward_sys::kmsg(&format!("{} gave no address; joining it again", kept.name));
                    self.start_join(kept.ssid, kept.name, kept.security, kept.password);
                } else {
                    r.retry_at = Some(Instant::now() + RETRY);
                }
                return;
            }
        };
        let same = r.lease.as_ref().is_some_and(|h| (h.lease.address, h.lease.mask, h.lease.router) == (lease.address, lease.mask, lease.router));
        if !same
            && let Err(e) = iface::configure(&self.cfg.interface, lease.address, lease.mask, lease.router)
        {
            let _ = skyward_sys::kmsg(&format!("{e:#}"));
            r.retry_at = Some(Instant::now() + RETRY);
            if let Some(j) = &mut self.state.joined {
                j.stage = Stage::NoAddress(format!("{e:#}"));
            }
            return;
        }
        let _ = skyward_sys::kmsg(&format!(
            "{} has {} ({}) through {:?} for {} s, kept again after {} s",
            self.cfg.interface, lease.address, lease.mask, lease.router, lease.seconds, lease.renew
        ));
        r.no_address = 0;
        *self.servers.lock().expect("the DNS servers are not held by a thread that panicked") = lease.dns.clone();
        // What runs beside the service — a module on a page of its own —
        // never sees this lease, and is given the same servers in its
        // environment when it starts.
        skyward_net::dns::remember(lease.dns.clone());
        let mut link = Link::new(&lease, r.mac);
        // An address kept keeps how far its network was found to reach; a
        // new one has it looked at.
        link.reach = match &self.state.joined {
            Some(Joined { stage: Stage::Connected(had), .. }) if same => had.reach.clone(),
            _ => None,
        };
        let look = link.reach.is_none().then(|| lease.dns.clone());
        r.lease = Some(Held { lease, at: Instant::now(), phase: 0 });
        if let Some(j) = &mut self.state.joined {
            j.stage = Stage::Connected(link);
        }
        if let Some(dns) = look {
            self.probe(dns);
        }
        self.poll_link();
    }

    /// Look how far the network joined reaches, on a thread of its own, the
    /// page's name looked up in the network's own DNS servers, `dns`.
    fn probe(&mut self, dns: Vec<Ipv4Addr>) {
        let (page, back) = (self.cfg.probe.clone(), self.back.clone());
        let Some(r) = &mut self.running else { return };
        r.probed += 1;
        let n = r.probed;
        thread::spawn(move || {
            let reach = reach::probe(&page, &dns);
            back.tell(Inbox::Reach(n, reach));
        });
    }

    fn reached(&mut self, n: u64, reach: Reach) {
        if self.running.as_ref().is_none_or(|r| r.probed != n) {
            return;
        }
        let Some(Joined { stage: Stage::Connected(link), .. }) = &mut self.state.joined else { return };
        let _ = skyward_sys::kmsg(&format!("the network on {} {reach}", self.cfg.interface));
        link.reach = Some(reach);
    }

    /// Give the address back, and stop asking for one or keeping it.
    fn unaddress(&mut self) {
        let Some(r) = &mut self.running else { return };
        r.retry_at = None;
        if let Some((_, stop)) = r.asking.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if r.lease.take().is_some()
            && let Err(e) = iface::unconfigure(&self.cfg.interface)
        {
            let _ = skyward_sys::kmsg(&format!("{e:#}"));
        }
        // Nothing goes over a network left, and counting starts afresh on
        // the next one.
        if r.counted.take().is_some() {
            self.tell.tell(Report::Traffic(Traffic::default()));
        }
        self.servers.lock().expect("the DNS servers are not held by a thread that panicked").clear();
    }

    fn timers(&mut self) {
        let now = Instant::now();
        if self.start_retry.is_some_and(|at| now >= at) {
            self.start_retry = None;
            return self.on();
        }
        let idle = self.state.joined.is_none();
        let Some(r) = &mut self.running else { return };
        if idle
            && r.scans < SCANS
            && r.scanned_at.is_some_and(|at| now >= at + SCAN_AGAIN)
        {
            r.scans += 1;
            r.scanned_at = Some(now);
            if let Err(e) = r.control.ask("SCAN") {
                let _ = skyward_sys::kmsg(&format!("the scan did not start: {e:#}"));
            }
            return;
        }
        if r.retry_at.is_some_and(|at| now >= at) {
            r.retry_at = None;
            return self.ask_address();
        }
        if r.asking.is_none()
            && let Some(h) = &r.lease
            && now >= h.due()
        {
            if h.phase >= 2 {
                // The lease ran out with no server to keep it.
                self.unaddress();
                if let Some(j) = &mut self.state.joined {
                    j.stage = Stage::Addressing;
                }
            }
            return self.ask_address();
        }
        if now >= r.polled_at + POLL {
            self.poll_link();
        }
        if let Some(r) = &self.running
            && r.lease.is_some()
            && r.counted.is_none_or(|c| now >= c.at + TRAFFIC)
        {
            self.count(now);
        }
    }

    /// Read what has gone over the interface, and tell how fast it went
    /// since the last reading.
    fn count(&mut self, now: Instant) {
        let stats = Path::new("/sys/class/net").join(&self.cfg.interface).join("statistics");
        let read = |name: &str| -> Result<u64> {
            let path = stats.join(name);
            let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
            text.trim().parse().with_context(|| format!("{} holds no count", path.display()))
        };
        let (rx, tx) = match (read("rx_bytes"), read("tx_bytes")) {
            (Ok(rx), Ok(tx)) => (rx, tx),
            (Err(e), _) | (_, Err(e)) => return self.lost(e),
        };
        let Some(r) = &mut self.running else { return };
        if let Some(c) = r.counted {
            let secs = now.duration_since(c.at).as_secs_f64();
            let rate = |total: u64, before: u64| (total.saturating_sub(before) as f64 / secs).round() as u64;
            self.tell.tell(Report::Traffic(Traffic { rx: rate(rx, c.rx), tx: rate(tx, c.tx) }));
        }
        r.counted = Some(Counted { at: now, rx, tx });
    }

    /// Read the network joined for its signal and speed.
    fn poll_link(&mut self) {
        let Some(r) = &mut self.running else { return };
        r.polled_at = Instant::now();
        let Some(Joined { stage: Stage::Connected(link), .. }) = &mut self.state.joined else { return };
        // A plain STATUS has Android's supplicant tell every listener again
        // that the network is connected; this one leaves that out.
        let (signal, status) = match (r.control.ask("SIGNAL_POLL"), r.control.ask("STATUS-NO_EVENTS")) {
            (Ok(signal), Ok(status)) => (signal, status),
            (Err(e), _) | (_, Err(e)) => return self.lost(e),
        };
        let fields = supplicant::fields(&signal);
        if let Some(rssi) = fields.get("RSSI").and_then(|v| v.parse().ok()) {
            link.signal = rssi;
        }
        if let Some(f) = fields.get("FREQUENCY").and_then(|v| v.parse().ok()) {
            link.frequency = f;
        }
        link.speed = fields.get("LINKSPEED").and_then(|v| v.parse().ok());
        link.generation = supplicant::fields(&status).get("wifi_generation").and_then(|v| v.parse().ok());
    }
}

/// Load the driver where its interface is not there yet, and bring the
/// interface up.
fn bring_up(cfg: &Config, modules: &[PathBuf]) -> Result<()> {
    let net = Path::new("/sys/class/net").join(&cfg.interface);
    if !net.exists() {
        for file in &cfg.firmware {
            place(file)?;
        }
        for path in skyward_modules::load(modules, &cfg.modules)? {
            skyward_sys::kmsg(&format!("loaded {}", path.display()))?;
        }
        for w in &cfg.writes {
            fs::write(&w.path, &w.value).with_context(|| format!("write {} to {}", w.value, w.path))?;
        }
    }
    let until = Instant::now() + INTERFACE_WAIT;
    while !net.exists() {
        ensure!(Instant::now() < until, "the driver made no {} in {} seconds", cfg.interface, INTERFACE_WAIT.as_secs());
        thread::sleep(INTERFACE_POLL);
    }
    // The driver makes its interface before it will take it up: on a cold
    // start it is still handing the chip its firmware, and the open answers
    // busy until that ends, seconds after the interface appears. Waiting
    // for the interface alone left the first try to fail, and the screen to
    // say so until the WLAN was asked for a second time.
    loop {
        match iface::set_up(&cfg.interface, true) {
            Ok(()) => return Ok(()),
            Err(e) if !still_coming_up(&e) || Instant::now() >= until => return Err(e),
            Err(_) => thread::sleep(INTERFACE_POLL),
        }
    }
}

/// Whether what the driver answered says it has the interface but is not
/// ready to have it taken up yet.
fn still_coming_up(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|c| c.downcast_ref::<std::io::Error>()).any(|io| io.raw_os_error() == Some(libc::EBUSY))
}

/// Put a file the driver asks for where the firmware loader looks. One the
/// phone may be without is passed over where the phone has none, and the
/// loader then tells the driver so, as it does in the phone's own system.
fn place(file: &Firmware) -> Result<()> {
    let to = Path::new(FIRMWARE).join(&file.name);
    let dir = to.parent().expect("a firmware file is in a folder");
    fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    let held = |path: &Path| match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if file.optional && e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    };
    let bytes = match &file.partition {
        None => held(Path::new(&file.path)).with_context(|| format!("read {}", file.path))?,
        Some(partition) => {
            let at = Path::new(PARTITIONS).join(partition);
            fs::create_dir_all(&at).with_context(|| format!("make {}", at.display()))?;
            skyward_block::mount::mount_ro(&Path::new(skyward_block::BY_NAME).join(partition), &at)?;
            let read = held(&at.join(&file.path)).with_context(|| format!("read {} on {partition}", file.path));
            skyward_block::mount::umount(&at)?;
            read?
        }
    };
    match bytes {
        Some(bytes) => fs::write(&to, bytes).with_context(|| format!("write {}", to.display())),
        None => skyward_sys::kmsg(&format!("the phone has no {}, and the driver starts without it", file.path)),
    }
}

/// Start the supplicant on the interface, and wait for its control socket.
fn start_supplicant(cfg: &Config, libraries: Option<&Path>) -> Result<Child> {
    let home = Path::new(HOME);
    let sockets = home.join("sockets");
    fs::create_dir_all(&sockets).with_context(|| format!("make {}", sockets.display()))?;
    fs::set_permissions(home, fs::Permissions::from_mode(0o755)).with_context(|| format!("open {} to the supplicant", home.display()))?;
    std::os::unix::fs::chown(&sockets, Some(WIFI), Some(WIFI)).with_context(|| format!("give {} to the supplicant", sockets.display()))?;
    fs::set_permissions(&sockets, fs::Permissions::from_mode(0o770)).with_context(|| format!("keep {} to the supplicant", sockets.display()))?;
    let settings = home.join("wpa_supplicant.conf");
    fs::write(&settings, format!("ctrl_interface={}\nupdate_config=0\np2p_disabled=1\npmf=1\nsae_pwe=2\n", sockets.display()))
        .with_context(|| format!("write {}", settings.display()))?;
    fs::set_permissions(&settings, fs::Permissions::from_mode(0o644)).with_context(|| format!("open {} to the supplicant", settings.display()))?;
    let socket = sockets.join(&cfg.interface);
    // One an earlier run left would answer nothing.
    if socket.exists() {
        fs::remove_file(&socket).with_context(|| format!("take away {}", socket.display()))?;
    }
    let mut path: Vec<String> = cfg.libraries.clone();
    if let Some(dir) = libraries {
        path.push(dir.to_string_lossy().into_owned());
    }
    let mut child = Process::new(&cfg.supplicant)
        .args(["-i", &cfg.interface, "-D", "nl80211", "-c"])
        .arg(&settings)
        .env("LD_LIBRARY_PATH", path.join(":"))
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("start {}", cfg.supplicant))?;
    let until = Instant::now() + SOCKET_WAIT;
    while !socket.exists() {
        if let Some(status) = child.try_wait().context("look at wpa_supplicant")? {
            bail!("wpa_supplicant ended as it started: {status}");
        }
        if Instant::now() >= until {
            end(&mut child, None);
            bail!("wpa_supplicant opened no control socket in {} seconds", SOCKET_WAIT.as_secs());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(child)
}

/// End the supplicant: asked to, where it can be, and killed after a while.
fn end(child: &mut Child, control: Option<&Control>) {
    if let Some(c) = control {
        let _ = c.ask("TERMINATE");
        let until = Instant::now() + END_WAIT;
        while Instant::now() < until {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
