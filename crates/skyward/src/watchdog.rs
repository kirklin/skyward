//! A last-resort watchdog for modules that take the whole recovery down.
//!
//! A module runs as a process group of its own (see `addon`). Normally it is
//! stopped from the page, with time to close what it opened. But a module can
//! fill every CPU with software work — a browser rendering a page with no GPU
//! is the case in point — and starve the loop that would have stopped it. The
//! loop cannot kill what it never gets to notice.
//!
//! So a small thread outside that loop watches its heartbeat. When the loop
//! stops turning for longer than a few seconds while modules are still live,
//! the watchdog assumes one of them has the machine by the throat and kills
//! their process groups. It is deliberately blunt: it fires only when the
//! normal way of stopping a module has already become impossible, and it only
//! ever kills modules, never the recovery itself.
//!
//! Both the beat and the live set are global because the loop and the module
//! threads that register their pids are different parts of the same program.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Module process groups currently running, as registered by their workers.
static LIVE: Mutex<Vec<i32>> = Mutex::new(Vec::new());
/// Monotonic millisecond timestamp of the loop's last full turn.
static BEAT: AtomicU64 = AtomicU64::new(0);

/// How long the loop may go without a turn before the watchdog acts. Three
/// seconds is far above a normal turn (milliseconds) and short enough that a
/// frozen screen comes back before a person gives up on it.
const STALL_MS: u64 = 3000;
/// How often the watchdog looks. Also the shortest stall it can notice.
const TICK: Duration = Duration::from_millis(500);

/// Register a module's process group as live. Called from the worker once it
/// knows the pid; ignored when the group leader is not a real process.
pub fn guard(pid: i32) {
    if pid <= 0 {
        return;
    }
    if let Ok(mut live) = LIVE.lock()
        && !live.contains(&pid)
    {
        live.push(pid);
    }
}

/// Forget a module's process group. Called when its worker sees it end, and
/// by the watchdog itself after it kills the group.
pub fn unguard(pid: i32) {
    if let Ok(mut live) = LIVE.lock() {
        live.retain(|&p| p != pid);
    }
}

/// Mark one full turn of the main loop. The watchdog only acts while beats
/// stop coming, so a busy but responsive loop is never touched.
pub fn beat(now_ms: u64) {
    BEAT.store(now_ms, Ordering::SeqCst);
}

/// Start the watchdog thread. One per program; further calls are harmless.
pub fn start(clock: fn() -> u64, kill: fn(i32)) {
    std::thread::Builder::new()
        .name("watchdog".into())
        .spawn(move || loop {
            std::thread::sleep(TICK);
            let now = clock();
            let last = BEAT.load(Ordering::SeqCst);
            // A zero beat means the loop has not started; nothing to guard yet.
            if last == 0 || now.saturating_sub(last) < STALL_MS {
                continue;
            }
            let victims: Vec<i32> = match LIVE.lock() {
                Ok(live) if !live.is_empty() => live.clone(),
                _ => continue,
            };
            for pid in victims {
                skyward_sys::kmsg(&format!("watchdog: the loop stalled; stopping module group {pid}")).ok();
                kill(pid);
                unguard(pid);
            }
            // Give the loop a fresh beat to come back to; if it is truly dead
            // this changes nothing, and if it recovers it avoids a second
            // round of kills on the next tick.
            BEAT.store(clock(), Ordering::SeqCst);
        })
        .expect("start the module watchdog");
}
