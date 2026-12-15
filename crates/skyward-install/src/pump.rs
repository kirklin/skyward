//! The package from the computer, taken in on a thread of its own.
//!
//! With one thread both serving the kernel's reads and taking the package
//! off the cable, the two took turns: while the thread waited for the
//! program that installs to ask again, nothing drained USB or told the
//! computer a block was taken, so the computer sent nothing; a full ROM on
//! the S20 FE spent 157 s on the cable and 141 s waiting for the program,
//! one after the other, 298 s of 303.
//!
//! Here the connection runs on its own thread, the pump: it takes blocks in
//! order ahead of the reads, up to [`READY`] of them unless told another
//! number ([`Pumped::holding`]), acknowledging each as
//! it comes, so the cable keeps going while the program works. A read takes
//! its block from what is ready, or has the pump bring it and waits; a read
//! elsewhere than where the pump is moves the pump there.

use crate::adb::{Connection, Link, Offer};
use crate::fuse::{Fetched, Source};
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Instant;

/// How many blocks the pump takes in ahead of the reads: 2 MiB in blocks
/// of 64 KiB, enough for the cable to go on through the program's longest
/// stretches of work between reads.
pub const READY: usize = 32;

struct State {
    /// How many blocks may wait to be read: [`READY`] unless told.
    room: usize,
    /// The block a read waits for, where it is not ready.
    want: Option<u64>,
    /// Blocks taken in and not read yet, by index.
    ready: BTreeMap<u64, Vec<u8>>,
    /// The next block the pump takes in, unless a read wants another.
    next: u64,
    /// What went wrong on the cable; every read after says it.
    broken: Option<String>,
    stop: bool,
    /// How the pump went, for the trace.
    took_wanted: u64,
    took_ahead: u64,
    full_waits: u64,
    full_nanos: u64,
}

/// Where a pumped sideload's reads are traced, one line each: when, in
/// ms from the first; the block; whether it was ready; how long the read
/// waited, in µs; and how many blocks were ready ahead. In memory, gone at
/// the next start.
pub const TRACE: &str = "/tmp/skyward-pump-trace.txt";

/// One read, as traced.
struct Read {
    at_ms: u64,
    index: u64,
    ready: bool,
    waited_us: u64,
    ahead: usize,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("the pump's state lock is never poisoned")
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed.wait(state).expect("the pump's state lock is never poisoned")
    }
}

/// The package served by a pump over `L`.
pub struct Pumped<L: Link + Send + 'static> {
    offer: Offer,
    shared: Arc<Shared>,
    /// The connection until the first read starts the pump, which then has
    /// it until stopped.
    idle: Option<Connection<L>>,
    pump: Option<JoinHandle<Connection<L>>>,
    fetched: Option<Fetched>,
    started: Option<Instant>,
    reads: Vec<Read>,
}

impl State {
    fn new(room: usize) -> State {
        State {
            room: room.max(1),
            want: None,
            ready: BTreeMap::new(),
            next: 0,
            broken: None,
            stop: false,
            took_wanted: 0,
            took_ahead: 0,
            full_waits: 0,
            full_nanos: 0,
        }
    }
}

impl<L: Link + Send + 'static> Pumped<L> {
    pub fn new(conn: Connection<L>, offer: Offer) -> Pumped<L> {
        Pumped {
            offer,
            shared: Arc::new(Shared { state: Mutex::new(State::new(READY)), changed: Condvar::new() }),
            idle: Some(conn),
            pump: None,
            fetched: None,
            started: None,
            reads: Vec::new(),
        }
    }

    /// What the reads and the pump did, in a line, with the trace kept in
    /// [`TRACE`] where it can be written.
    pub fn summary(&self) -> String {
        let s = self.shared.lock();
        let waited: Vec<&Read> = self.reads.iter().filter(|r| !r.ready).collect();
        let waited_ms: u64 = waited.iter().map(|r| r.waited_us).sum::<u64>() / 1000;
        let backwards = self.reads.windows(2).filter(|w| w[1].index < w[0].index).count();
        let jumps = self.reads.windows(2).filter(|w| w[1].index > w[0].index + 1).count();
        let mut trace = String::with_capacity(self.reads.len() * 24);
        for r in &self.reads {
            trace.push_str(&format!("{} {} {} {} {}\n", r.at_ms, r.index, u8::from(r.ready), r.waited_us, r.ahead));
        }
        let kept = std::fs::write(TRACE, trace).map_or_else(|e| format!("trace not kept: {e}"), |()| format!("trace in {TRACE}"));
        format!(
            "{} reads, {} ready, {} waited {} ms; {} back, {} skipping ahead; the pump took {} wanted and {} ahead, waited full {} times {} ms; {kept}",
            self.reads.len(),
            self.reads.len() - waited.len(),
            waited.len(),
            waited_ms,
            backwards,
            jumps,
            s.took_wanted,
            s.took_ahead,
            s.full_waits,
            s.full_nanos / 1_000_000,
        )
    }

    /// Stop the pump once what it is bringing has come, and give the
    /// connection back, to end the serving on.
    pub fn into_connection(mut self) -> Connection<L> {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        match (self.idle.take(), self.pump.take()) {
            (Some(conn), _) => conn,
            (None, Some(pump)) => pump.join().expect("the pump does not panic"),
            (None, None) => unreachable!("the connection is idle or with the pump"),
        }
    }

    fn start(&mut self) {
        let Some(mut conn) = self.idle.take() else { return };
        if let Some(fetched) = &self.fetched {
            conn.count_dropped(fetched.clone());
        }
        let shared = self.shared.clone();
        let offer = self.offer;
        let fetched = self.fetched.clone();
        self.pump = Some(
            thread::Builder::new()
                .name("sideload-pump".into())
                .spawn(move || pump(conn, offer, &shared, fetched.as_ref()))
                .expect("the pump thread starts"),
        );
    }

    /// Let `blocks` wait to be read instead of [`READY`]: more keeps the
    /// link going through longer stretches of the program's work, as over a
    /// network, whose rate comes and goes. Before the first read.
    pub fn holding(self, blocks: usize) -> Pumped<L> {
        self.shared.lock().room = blocks.max(1);
        self
    }

    /// How many blocks may wait to be read.
    pub fn room(&self) -> usize {
        self.shared.lock().room
    }

    #[cfg(test)]
    pub(crate) fn ready_now(&self) -> Vec<u64> {
        self.shared.lock().ready.keys().copied().collect()
    }
}

/// Take blocks in until stopped: the one a read wants, or else the next
/// in order while fewer than the room for them are waiting to be read.
/// The time it spends taking blocks off the cable is counted into
/// `fetched` as brought between reads.
fn pump<L: Link>(mut conn: Connection<L>, offer: Offer, shared: &Shared, fetched: Option<&Fetched>) -> Connection<L> {
    let blocks = offer.blocks();
    loop {
        let index = {
            let mut s = shared.lock();
            loop {
                if s.stop {
                    return conn;
                }
                if s.broken.is_none() {
                    if let Some(want) = s.want.filter(|w| !s.ready.contains_key(w)) {
                        break want;
                    }
                    // Not again what is ready, as after a read went back.
                    while s.ready.contains_key(&s.next) {
                        s.next += 1;
                    }
                    if s.ready.len() < s.room && s.next < blocks {
                        break s.next;
                    }
                }
                let full = s.ready.len() >= s.room;
                let waited = Instant::now();
                s = shared.wait(s);
                if full {
                    s.full_waits += 1;
                    s.full_nanos += waited.elapsed().as_nanos() as u64;
                }
            }
        };
        let mut block = vec![0; offer.block_len(index)];
        let started = Instant::now();
        let got = conn.fetch(index, &mut block);
        if let Some(fetched) = fetched {
            fetched.brought(started.elapsed().as_nanos() as u64);
        }
        if got.is_ok() {
            // Asks for the blocks after it and takes the next one in; the
            // connection counts that time itself.
            conn.bring_next();
        }
        let mut s = shared.lock();
        match got {
            Ok(()) => {
                if s.want == Some(index) {
                    s.took_wanted += 1;
                } else {
                    s.took_ahead += 1;
                }
                s.ready.insert(index, block);
                s.next = index + 1;
            }
            Err(e) => s.broken = Some(e.to_string()),
        }
        drop(s);
        shared.changed.notify_all();
    }
}

impl<L: Link + Send + 'static> Source for Pumped<L> {
    fn read_block(&mut self, index: u64, out: &mut [u8]) -> Result<(), String> {
        self.start();
        let began = Instant::now();
        let first = *self.started.get_or_insert(began);
        let shared = self.shared.clone();
        let mut s = shared.lock();
        let ready = s.ready.contains_key(&index);
        let ahead = s.ready.range(index..).count();
        loop {
            if let Some(block) = s.ready.remove(&index) {
                self.reads.push(Read {
                    at_ms: began.duration_since(first).as_millis() as u64,
                    index,
                    ready,
                    waited_us: began.elapsed().as_micros() as u64,
                    ahead,
                });
                if block.len() != out.len() {
                    return Err(format!("block {index}: {} bytes for {}", block.len(), out.len()));
                }
                out.copy_from_slice(&block);
                // What was passed over is of no more use, and nor is what
                // lies further on than the pump reads ahead: read before
                // the reader went elsewhere, as the zip's end is read before
                // its entries, it would fill what may be kept ready and keep
                // the pump from reading ahead where the reader now is.
                let ahead = index + s.room as u64;
                let passed: Vec<u64> = s.ready.keys().copied().filter(|&i| i < index || i > ahead).collect();
                for i in passed {
                    let len = s.ready.remove(&i).map_or(0, |b| b.len());
                    if let Some(fetched) = &self.fetched {
                        fetched.dropped(len);
                    }
                }
                if s.want == Some(index) {
                    s.want = None;
                }
                drop(s);
                shared.changed.notify_all();
                return Ok(());
            }
            if let Some(e) = &s.broken {
                return Err(e.clone());
            }
            if s.want != Some(index) {
                s.want = Some(index);
                shared.changed.notify_all();
            }
            s = shared.wait(s);
        }
    }

    fn count_into(&mut self, fetched: Fetched) {
        self.fetched = Some(fetched);
    }
}
