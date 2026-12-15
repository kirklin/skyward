//! The phone's WLAN inside the recovery, on a thread of its own: the driver
//! brought up, the phone's own wpa_supplicant joining networks, and an
//! address asked for over DHCP and kept. The screen is told how things
//! stand each time that changes, and what a network was joined with once
//! it is joined. The first network found to reach the internet is asked
//! the time, which the system clock is set to.

use anyhow::{bail, ensure, Context, Result};
use skyward_config::{Firmware, Helper, Wlan as Config};
use skyward_net::dhcp::{self, Kept, Lease};
use skyward_net::http::Servers;
use skyward_net::iface;
use skyward_net::reach::{self, Reach};
use skyward_net::saved::{Saved, Secret};
use skyward_net::sntp::{self, Sought, Time};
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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The first folder the firmware loader looks in that a recovery can
/// write.
const FIRMWARE: &str = "/etc/firmware";

/// Where the helpers the driver needs run from, with the libraries they
/// ask for: copies in memory, which hold no partition.
const HELPERS: &str = "/skyward/run/wlan";

/// Where the phone keeps the libraries of its vendor partition, and where
/// the recovery keeps its own, which its loader looks in by itself.
const VENDOR_LIBRARIES: &str = "/vendor/lib64";
const OWN_LIBRARIES: &str = "/system/lib64";

/// How long a helper is given to open what the next one, or the driver,
/// talks to it over.
const HELPER_SETTLE: Duration = Duration::from_millis(500);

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

/// What the screen asks of the WLAN.
pub enum Command {
    On,
    Off,
    Scan,
    /// The networks every scan from here on asks for by name: those that
    /// hide their names, which no scan finds otherwise.
    Named(Vec<Vec<u8>>),
    /// Join a network, one `hidden` from the scans as it was joined
    /// before among them.
    Join { ssid: Vec<u8>, name: String, security: Security, password: String, hidden: bool },
    Leave,
}

/// What comes to the thread: a command, how asking for an address went,
/// how far the network joined reaches, the time the servers on the
/// internet gave or why they gave none, or that the screen has let the
/// thread go.
enum Inbox {
    Command(Command),
    Address(u64, Result<Asked>),
    Reach(u64, Reach),
    Time(Result<Time>),
    End,
}

enum Asked {
    Got(Lease),
    Kept(Kept),
}

/// What the thread tells the screen: how the WLAN stands, how fast data
/// went over it in the last second, that the network asked for is joined,
/// with what it was joined with, or that the system clock was set to the
/// time a server gave.
enum Report {
    Wlan(Wlan),
    Traffic(Traffic),
    Joined(Saved),
    Clock,
}

/// What the thread told since it was last asked.
#[derive(Default)]
pub struct Said {
    /// How the WLAN stands now.
    pub wlan: Option<Wlan>,
    /// How fast data went over it in the last second.
    pub traffic: Option<Traffic>,
    /// The networks joined, in the order they were, each with what it was
    /// joined with.
    pub joined: Vec<Saved>,
    /// Whether the system clock was set.
    pub clock_set: bool,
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
    /// interface's libraries, and `servers` where the DNS servers the
    /// network gives are kept for whoever looks names up.
    pub fn start(cfg: Config, modules: Vec<PathBuf>, libraries: Option<PathBuf>, servers: Servers) -> Result<Worker> {
        let (inbox, asked) = worker::telling().context("make the WLAN thread's inbox")?;
        let back = inbox.clone();
        let worker = worker::Worker::start("wlan", move |tell| {
            let mut s = Station {
                cfg,
                modules,
                libraries,
                servers,
                state: Wlan::default(),
                running: None,
                helpers: Vec::new(),
                sought: Sought::default(),
                named: Vec::new(),
                trying: None,
                back,
                tell,
            };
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

    /// What the thread told since the last call.
    pub fn told(&self) -> Said {
        let mut said = Said::default();
        for report in self.worker.events() {
            match report {
                Report::Wlan(w) => said.wlan = Some(w),
                Report::Traffic(t) => said.traffic = Some(t),
                Report::Joined(network) => said.joined.push(network),
                Report::Clock => said.clock_set = true,
            }
        }
        said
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
    running: Option<Running>,
    /// The helpers the driver needs, which run from when it first comes up
    /// for as long as the recovery does, the WLAN on or off.
    helpers: Vec<Child>,
    /// Whether the system clock has been set from the network, which a
    /// WLAN turned off and on again does not undo.
    sought: Sought,
    /// The networks each scan asks for by name.
    named: Vec<Vec<u8>>,
    /// What the network chosen is being joined with, until it is joined
    /// and the screen is told so, or it refuses the password.
    trying: Option<Saved>,
    /// What a thread asking for an address, looking how far the network
    /// reaches, or asking the time, answers to: the thread's own inbox.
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
                    Inbox::Time(answer) => self.timed(answer),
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
        let r = self.running.as_ref()?;
        let poll = matches!(self.state.joined, Some(Joined { stage: Stage::Connected(_), .. })).then(|| r.polled_at + POLL);
        // How fast the network goes is shown only on a lit panel.
        let count = r.lease.as_ref().filter(|_| !crate::readings::dark()).map(|_| r.counted.map_or_else(Instant::now, |c| c.at + TRAFFIC));
        [r.lease.as_ref().filter(|_| r.asking.is_none()).map(Held::due), r.retry_at, poll, count].into_iter().flatten().min()
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::On => self.on(),
            Command::Off => self.off(),
            Command::Scan => {
                if let Some(r) = &self.running {
                    // A scan under way answers FAIL-BUSY, and its results
                    // come all the same.
                    match r.control.ask(&supplicant::scan_command(&self.named)) {
                        Ok(answer) if matches!(answer.trim_end(), "OK" | "FAIL-BUSY") => {}
                        Ok(answer) => {
                            let _ = skyward_sys::kmsg(&format!("wpa_supplicant did not scan: {}", answer.trim_end()));
                        }
                        Err(e) => self.lost(e),
                    }
                }
            }
            Command::Named(named) => self.named = named,
            Command::Join { ssid, name, security, password, hidden } => {
                self.unaddress();
                // One the last scan did not see may hide its name, as one
                // added by hand may; one that hid it before still does,
                // though a scan that asked for it by name has found it.
                let seen = self.running.as_ref().is_some_and(|r| r.found.iter().any(|b| b.ssid == ssid));
                let with = Saved { ssid: ssid.clone(), security, password: Secret(password), hidden: hidden || !seen };
                let mut joined = Joined { ssid, name, security, stage: Stage::Joining };
                self.trying = match self.join(&with) {
                    Ok(()) => Some(with),
                    Err(e) => {
                        let _ = skyward_sys::kmsg(&format!("joining {} failed: {e:#}", joined.name));
                        joined.stage = Stage::Failed;
                        None
                    }
                };
                self.state.joined = Some(joined);
            }
            Command::Leave => {
                self.unaddress();
                if let Some(r) = &self.running
                    && let Err(e) = r.control.order("REMOVE_NETWORK all")
                {
                    self.lost(e);
                }
                self.trying = None;
                self.state.joined = None;
            }
        }
    }

    fn on(&mut self) {
        if self.running.is_some() {
            return;
        }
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
                self.state.power = Power::Failed(format!("{e:#}"));
            }
        }
    }

    fn start(&mut self) -> Result<Running> {
        bring_up(&self.cfg, &self.modules, &mut self.helpers)?;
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
        let mac = iface::hardware_address(&self.cfg.interface)?;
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
            retry_at: None,
            polled_at: Instant::now(),
            counted: None,
        })
    }

    fn off(&mut self) {
        self.unaddress();
        if let Some(mut r) = self.running.take() {
            end(&mut r.child, Some(&r.control));
        }
        if let Err(e) = iface::set_up(&self.cfg.interface, false) {
            let _ = skyward_sys::kmsg(&format!("{e:#}"));
        }
        self.trying = None;
        self.state = Wlan::default();
    }

    /// The supplicant no longer answers: the WLAN is off, and why is said.
    fn lost(&mut self, e: anyhow::Error) {
        let _ = skyward_sys::kmsg(&format!("the WLAN went away: {e:#}"));
        self.off();
        self.state.power = Power::Failed(format!("{e:#}"));
    }

    fn join(&self, with: &Saved) -> Result<()> {
        let r = self.running.as_ref().context("the WLAN is off")?;
        r.control.order("REMOVE_NETWORK all")?;
        let id: u32 = r.control.ask("ADD_NETWORK")?.trim().parse().context("wpa_supplicant numbered the network with no number")?;
        for c in supplicant::network_commands(id, &with.ssid, with.security, &with.password.0, with.hidden)? {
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
        let r = self.running.as_mut().expect("scan results come from a supplicant running");
        let mut found = Vec::new();
        let mut first = 0;
        loop {
            let page = supplicant::bss_list(&r.control.ask(&supplicant::bss_command(first))?)?;
            let Some(last) = page.last() else { break };
            first = last.id + 1;
            found.extend(page);
        }
        self.state.networks = wlan::networks(&found);
        r.found = found;
        Ok(())
    }

    fn joining(&mut self, told: &Told) {
        let Some(j) = &mut self.state.joined else { return };
        match j.on(told) {
            Next::Show => {}
            // The keys are agreed, so the password is the network's: the
            // screen is told what joined it, once for each time it was
            // asked for.
            Next::Address => {
                if let Some(with) = self.trying.take() {
                    self.tell.tell(Report::Joined(with));
                }
                self.ask_address()
            }
            Next::Unaddress => self.unaddress(),
            Next::Forget => {
                self.trying = None;
                if let Some(r) = &self.running
                    && let Err(e) = r.control.order("REMOVE_NETWORK all")
                {
                    self.lost(e);
                }
            }
        }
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
            Ok(Asked::Got(lease)) | Ok(Asked::Kept(Kept::Kept(lease))) => lease,
            Ok(Asked::Kept(Kept::Unanswered)) => {
                if let Some(h) = &mut r.lease {
                    h.phase += 1;
                }
                return;
            }
            Ok(Asked::Kept(Kept::Refused)) => {
                self.unaddress();
                return self.ask_address();
            }
            Err(e) if e.is::<skyward_net::Stopped>() => return,
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("no address: {e:#}"));
                r.retry_at = Some(Instant::now() + RETRY);
                if let Some(j) = &mut self.state.joined {
                    j.stage = Stage::NoAddress(format!("{e:#}"));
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
        *self.servers.lock().expect("the DNS servers are not held by a thread that panicked") = lease.dns.clone();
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
        let online = reach == Reach::Online;
        link.reach = Some(reach);
        if online {
            self.ask_time();
        }
    }

    /// Whether the network joined was found to reach the internet.
    fn online(&self) -> bool {
        matches!(&self.state.joined, Some(Joined { stage: Stage::Connected(link), .. }) if link.reach == Some(Reach::Online))
    }

    /// The network joined reaches the internet: unless the system clock
    /// was set from it already, or the servers are being asked, ask them
    /// the time on a thread of its own, their names looked up in the
    /// network's own DNS servers.
    fn ask_time(&mut self) {
        let Some(dns) = self.running.as_ref().and_then(|r| r.lease.as_ref()).map(|h| h.lease.dns.clone()) else { return };
        if !self.sought.online() {
            return;
        }
        let back = self.back.clone();
        thread::spawn(move || back.tell(Inbox::Time(sntp::query(&dns))));
    }

    /// The servers gave the time, which the system clock is set to and
    /// the screen told of, or gave none: they are asked again when a
    /// network is next found to reach the internet, and at once where one
    /// was while they were being asked. A time got is the time whatever
    /// has become of the network since.
    fn timed(&mut self, answer: Result<Time>) {
        let set = answer.and_then(|time| {
            let stood = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let now = time.now();
            skyward_sys::clock::set(now)?;
            Ok(format!("clock set to {} ms, as {} at stratum {} gave it; it stood at {} ms", now.as_millis(), time.server, time.stratum, stood.as_millis()))
        });
        match set {
            Ok(done) => {
                let _ = skyward_sys::kmsg(&done);
                self.sought.set();
                self.tell.tell(Report::Clock);
            }
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("clock not set from the network: {e:#}"));
                if self.sought.failed() && self.online() {
                    self.ask_time();
                }
            }
        }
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
        let Some(r) = &mut self.running else { return };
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
            && !crate::readings::dark()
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
/// interface up. The helpers it needs are started into `helpers`.
fn bring_up(cfg: &Config, modules: &[PathBuf], helpers: &mut Vec<Child>) -> Result<()> {
    let net = Path::new("/sys/class/net").join(&cfg.interface);
    if !net.exists() {
        for file in &cfg.firmware {
            place(file)?;
        }
        for path in skyward_modules::load(modules, &cfg.modules)? {
            skyward_sys::kmsg(&format!("loaded {}", path.display()))?;
        }
        // Mounted only for as long as the driver takes to come up, and only
        // where nothing else had it mounted already.
        let firmware = match &cfg.firmware_partition {
            Some(partition) => {
                let at = skyward_block::fstab::partition(partition)?
                    .with_context(|| format!("the phone's own table does not mount {partition}"))?
                    .mount_point;
                let mounted_here = !skyward_block::mount::is_mount_point(Path::new(&at))?;
                let at = skyward_block::fstab::mount(partition)?;
                mounted_here.then_some(at)
            }
            None => None,
        };
        let came_up = (|| -> Result<()> {
            if helpers.is_empty() {
                *helpers = start_helpers(&cfg.helpers)?;
            }
            for w in &cfg.writes {
                fs::write(&w.path, &w.value).with_context(|| format!("write {} to {}", w.value, w.path))?;
                thread::sleep(Duration::from_millis(w.wait_ms));
            }
            wait_for(&net, &cfg.interface)?;
            say_what_helpers_hold(helpers)
        })();
        if let Some(Err(e)) = firmware.map(|at| skyward_block::mount::umount(&at)) {
            skyward_sys::kmsg(&format!("the WLAN's firmware partition stays mounted: {e:#}"))?;
        }
        came_up?;
    }
    wait_for(&net, &cfg.interface)?;
    let until = Instant::now() + INTERFACE_WAIT;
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

/// Wait for the driver to make the interface at `net`.
fn wait_for(net: &Path, interface: &str) -> Result<()> {
    let until = Instant::now() + INTERFACE_WAIT;
    while !net.exists() {
        ensure!(Instant::now() < until, "the driver made no {interface} in {} seconds", INTERFACE_WAIT.as_secs());
        thread::sleep(INTERFACE_POLL);
    }
    Ok(())
}

/// Copy the helpers and the libraries they ask for into memory, from the
/// vendor partition and the bundle of the vendor interface's libraries,
/// the bundle open only meanwhile; then start them, in order.
fn start_helpers(wanted: &[Helper]) -> Result<Vec<Child>> {
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let (bin, lib) = (Path::new(HELPERS).join("bin"), Path::new(HELPERS).join("lib"));
    for dir in [&bin, &lib] {
        fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    }
    let bundle = crate::secure::libraries()?;
    let copied = (|| -> Result<Vec<PathBuf>> {
        let folders: Vec<PathBuf> = std::iter::once(PathBuf::from(VENDOR_LIBRARIES)).chain(bundle.clone()).collect();
        let mut programs = Vec::new();
        for helper in wanted {
            let from = Path::new(&helper.path);
            let to = bin.join(from.file_name().with_context(|| format!("{} names no file", helper.path))?);
            fs::copy(from, &to).with_context(|| format!("copy {} to {}", from.display(), to.display()))?;
            fs::set_permissions(&to, fs::Permissions::from_mode(0o755)).with_context(|| format!("let {} run", to.display()))?;
            let own = Path::new(OWN_LIBRARIES);
            let mut libraries = skyward_programs::loaded::taken(from, &folders, own)?;
            libraries.extend(skyward_programs::loaded::taken_for(&helper.opens, &folders, own).with_context(|| format!("{} opens it", helper.path))?);
            for library in libraries {
                let into = lib.join(library.file_name().expect("a library is a file"));
                if !into.exists() {
                    fs::copy(&library, &into).with_context(|| format!("copy {} to {}", library.display(), into.display()))?;
                }
            }
            programs.push(to);
        }
        Ok(programs)
    })();
    crate::secure::close_libraries()?;
    let mut started = Vec::new();
    for (helper, program) in wanted.iter().zip(copied?) {
        let child = Process::new(&program)
            .args(&helper.args)
            .env("LD_LIBRARY_PATH", &lib)
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("start {}", program.display()))?;
        skyward_sys::kmsg(&format!("the WLAN's helper {} runs from memory", helper.path))?;
        started.push(child);
        thread::sleep(HELPER_SETTLE);
    }
    Ok(started)
}

/// Say on the kernel's log which files of a partition the helpers have
/// open or mapped: each keeps its partition from being taken apart, as an
/// install does, for as long as the WLAN runs.
fn say_what_helpers_hold(helpers: &[Child]) -> Result<()> {
    for child in helpers {
        let pid = child.id();
        let maps = fs::read_to_string(format!("/proc/{pid}/maps")).unwrap_or_default();
        let held = held_from_partitions(&maps);
        if !held.is_empty() {
            skyward_sys::kmsg(&format!("the WLAN's helper {pid} holds {}", held.join(", ")))?;
        }
    }
    Ok(())
}

/// The files `maps`, as /proc/<pid>/maps writes it, has mapped from
/// anywhere but memory: the helpers' own copies and the recovery's own
/// files are in memory, and so is what the kernel names in brackets.
fn held_from_partitions(maps: &str) -> Vec<String> {
    let mut held: Vec<String> = maps
        .lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .filter(|file| file.starts_with('/') && !file.starts_with(HELPERS) && !file.starts_with("/system/") && !file.starts_with("/skyward/") && !file.starts_with("/dev/"))
        .map(str::to_string)
        .collect();
    held.sort();
    held.dedup();
    held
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
