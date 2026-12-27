//! The functions the USB port offers, which init sets up as
//! `sys.usb.config` asks. While the recovery waits the port rests: it
//! offers adb while adb is on, and files over MTP while file transfer is
//! on, each whatever the other does, and nothing with both off.
//!
//! As the phone starts, the firmware that charges it takes up a charger or
//! a computer on the cable afresh, and to do so has it cut the cable's
//! power for about a second. A computer that found the phone before then
//! loses it, and a Mac that asks whether to let it connect takes its
//! question back: the port is held back at the start until that is past.

use crate::{kmsg, prop, set_prop, wait_prop};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

static ADB: AtomicBool = AtomicBool::new(true);
static MTP: AtomicBool = AtomicBool::new(false);

/// What the port offers while nothing else has it.
pub fn resting() -> &'static str {
    rest(ADB.load(Ordering::Relaxed), MTP.load(Ordering::Relaxed))
}

/// What a port at rest offers with `adb` and file transfer each on or off.
fn rest(adb: bool, mtp: bool) -> &'static str {
    match (adb, mtp) {
        (true, true) => "mtp,adb",
        (true, false) => "adb",
        (false, true) => "mtp",
        (false, false) => "none",
    }
}

/// Whether a port offering `config` offers MTP.
pub fn offers_mtp(config: &str) -> bool {
    config.split(',').any(|function| function == "mtp")
}

/// Whether the port offers adb while it rests.
pub fn set_adb(on: bool) {
    ADB.store(on, Ordering::Relaxed);
}

/// Whether the port offers MTP while it rests: from when its function has
/// its descriptors until it goes.
pub fn set_mtp(on: bool) {
    MTP.store(on, Ordering::Relaxed);
}

/// Ask init for `config` and wait until it is in place. Going to "none"
/// also waits for adbd to be gone, so its function is free.
pub fn set(config: &str, timeout: Duration) -> Result<()> {
    set_prop("sys.usb.config", config)?;
    wait_prop("sys.usb.state", config, timeout)?;
    if config == "none" {
        let start = Instant::now();
        while !matches!(prop("init.svc.adbd").as_deref(), None | Some("stopped")) {
            ensure!(start.elapsed() < timeout, "adbd still runs {} ms after the port went to none", timeout.as_millis());
            thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(())
}

/// Where the kernel tells of the phone's power supplies.
const POWER: &str = "/sys/class/power_supply";

/// How long a cable already there is given to show its power, at the start.
const LOOK: Duration = Duration::from_secs(1);
/// How long its power is given to go, on a phone whose firmware may never
/// cut it: the 13 Ultra's goes 1.6 s after the recovery starts.
const GOES: Duration = Duration::from_secs(3);
/// How long power that went is given to come back. A source cuts it for a
/// second at most; a cable pulled out brings none.
const BACK: Duration = Duration::from_secs(2);
/// How long after it is back the connector takes to tell the USB
/// controller of the computer again.
const TOLD: Duration = Duration::from_millis(250);
/// How often the power is looked at, and the longest the port is held back
/// whatever it does.
const EVERY: Duration = Duration::from_millis(40);
const LONGEST: Duration = Duration::from_secs(8);

/// The power on the cable since the recovery started, as it is looked at.
#[derive(Default)]
struct Power {
    /// The supplies that have been online.
    seen: BTreeSet<String>,
    /// When one of them was first found offline, and when all were back.
    gone: Option<Duration>,
    back: Option<Duration>,
}

impl Power {
    /// Take in the supplies `online` at `at` after the start, and tell
    /// whether the port need no longer be held back, and why.
    fn look(&mut self, online: BTreeSet<String>, at: Duration) -> Option<&'static str> {
        if !self.seen.is_subset(&online) {
            // Gone for the first time, or once more.
            if self.back.take().is_some() || self.gone.is_none() {
                self.gone = Some(at);
            }
        } else if self.gone.is_some() {
            self.back.get_or_insert(at);
        }
        self.seen.extend(online);
        match (self.gone, self.back) {
            _ if at >= LONGEST => Some("the cable's power comes and goes"),
            (None, _) if self.seen.is_empty() => (at >= LOOK).then_some("no cable gives power"),
            (None, _) => (at >= GOES).then_some("the cable's power stays on"),
            (Some(gone), None) => (at - gone >= BACK).then_some("the cable's power is gone"),
            (Some(_), Some(back)) => (at - back >= TOLD).then_some("the cable's power went and is back"),
        }
    }
}

/// The power supplies in `class` a cable feeds that are online. One whose
/// driver cannot tell yet, early in a start, is not.
fn online(class: &Path) -> Result<BTreeSet<String>> {
    let mut on = BTreeSet::new();
    for supply in std::fs::read_dir(class).with_context(|| format!("list {}", class.display()))? {
        let supply = supply.with_context(|| format!("list {}", class.display()))?;
        let read = |file: &str| match std::fs::read_to_string(supply.path().join(file)) {
            Ok(text) => Ok(Some(text.trim().to_string())),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::WouldBlock) => Ok(None),
            Err(e) => Err(e).with_context(|| format!("read {}/{file}", supply.path().display())),
        };
        let cable = read("type")?.is_some_and(|kind| kind.starts_with("USB") || kind == "Mains");
        if cable && read("online")?.as_deref() == Some("1") {
            on.insert(supply.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(on)
}

/// Whether the port is held back, and whether it goes to rest once it no
/// longer is.
struct Held {
    back: bool,
    rests: bool,
}

static HELD: Mutex<Held> = Mutex::new(Held { back: false, rests: false });
static LET_GO: Condvar = Condvar::new();

/// Have the port offer what it does at rest once the cable's power has been
/// cut and is back, or where it is not going to be. This returns at once; a
/// thread of its own waits, so that a computer finds adb even where the
/// recovery gets no further.
pub fn rest_when_powered() -> Result<()> {
    *HELD.lock().unwrap_or_else(PoisonError::into_inner) = Held { back: true, rests: true };
    let spawned = thread::Builder::new().name("usb".into()).spawn(move || {
        let start = Instant::now();
        let mut power = Power::default();
        let why = loop {
            match online(Path::new(POWER)) {
                Ok(on) => {
                    if let Some(why) = power.look(on, start.elapsed()) {
                        break why.to_string();
                    }
                }
                Err(e) => break format!("the cable's power cannot be read: {e:#}"),
            }
            thread::sleep(EVERY);
        };
        if let Err(e) = let_go(&why, start.elapsed()) {
            let _ = kmsg(&format!("the port did not come up: {e:#}"));
        }
    });
    if let Err(e) = spawned {
        let_go("no thread to hold it back", Duration::ZERO)?;
        return Err(e).context("start the thread that brings the port up");
    }
    Ok(())
}

/// The port is held back no longer, `after` the start, for `why`: it goes
/// to rest, unless something else asked for it meanwhile.
fn let_go(why: &str, after: Duration) -> Result<()> {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    held.back = false;
    let rests = std::mem::take(&mut held.rests).then(resting).filter(|&rest| rest != "none");
    let asked = rests.map_or(Ok(()), |rest| set_prop("sys.usb.config", rest));
    LET_GO.notify_all();
    drop(held);
    asked?;
    kmsg(&format!("the port was held back {} ms: {why}", after.as_millis()))?;
    match rests {
        Some(rest) => wait_prop("sys.usb.state", rest, SETTLES).or_else(|e| {
            // What asked for the port meanwhile tells how that went.
            if prop("sys.usb.config").as_deref() == Some(rest) { Err(e) } else { Ok(()) }
        }),
        None => Ok(()),
    }
}

/// How long init is given to set up what the port is asked for at the start.
const SETTLES: Duration = Duration::from_secs(5);

/// Take over a port still held back, once it no longer has to be: what is
/// asked of it now is what it comes up with.
fn take_over() {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    held.rests = false;
    drop(LET_GO.wait_while(held, |held| held.back).unwrap_or_else(PoisonError::into_inner));
}

/// Hand the port to `config` through "none", which stops the programs
/// serving it and takes every function off; init then sets the port up
/// once the programs behind the new configuration are ready. A port that
/// holds nothing already is not asked for "none" again: init would run its
/// rule for "none" once more, after `config` is asked for, and the rule's
/// last line writes whatever is asked for then as the port's state, before
/// the port is set up. A port held back at the start is waited for.
pub fn switch(config: &str, timeout: Duration) -> Result<()> {
    take_over();
    let holds_nothing = [prop("sys.usb.config"), prop("sys.usb.state")].iter().all(|held| held.as_deref() == Some("none"));
    if !holds_nothing {
        set("none", timeout)?;
    }
    if config == "none" {
        return Ok(());
    }
    set(config, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_at_rest_offers_what_each_switch_says_whatever_the_other_does() {
        assert_eq!(rest(true, false), "adb");
        assert_eq!(rest(true, true), "mtp,adb");
        assert_eq!(rest(false, true), "mtp", "file transfer goes on with adb off");
        assert_eq!(rest(false, false), "none", "and with both off the port offers nothing");
    }

    #[test]
    fn a_configuration_tells_whether_it_offers_mtp() {
        assert!(offers_mtp("mtp,adb") && offers_mtp("mtp"));
        assert!(!offers_mtp("adb") && !offers_mtp("none") && !offers_mtp("sideload") && !offers_mtp("fastboot"));
    }

    /// When a port is let go, and why, with the supplies online that `on`
    /// tells of each moment, in milliseconds since the start.
    fn let_go_at(on: impl Fn(u64) -> &'static [&'static str]) -> (u64, &'static str) {
        let mut power = Power::default();
        (0..)
            .step_by(EVERY.as_millis() as usize)
            .find_map(|at| power.look(on(at).iter().map(|s| s.to_string()).collect(), Duration::from_millis(at)).map(|why| (at, why)))
            .expect("it is let go in the end")
    }

    #[test]
    fn the_port_is_held_back_until_the_cables_power_was_cut_and_is_back() {
        // As the 13 Ultra's goes on a Mac's cable; its connector's own
        // supply comes on later, goes after it and comes back after it.
        let (at, why) = let_go_at(|at| match at {
            0..1500 => &["usb"],
            1500..1540 => &["ucsi", "usb"],
            1540..2600 => &["ucsi"],
            2600..2640 => &["usb"],
            _ => &["ucsi", "usb"],
        });
        assert!((2640 + 250..2640 + 250 + 80).contains(&at), "{at}: {why}");
        assert_eq!(why, "the cable's power went and is back");
    }

    #[test]
    fn a_port_whose_cable_loses_no_power_is_not_held_back_for_long() {
        let (at, why) = let_go_at(|_| &[]);
        assert!((1000..1080).contains(&at) && why == "no cable gives power", "{at}: {why}");
        // A supply that cannot tell at first, and a charger that has no say
        // in how it powers the phone.
        let (at, why) = let_go_at(|at| if at < 600 { &[] } else { &["usb"] });
        assert!((3000..3080).contains(&at) && why == "the cable's power stays on", "{at}: {why}");
        // The cable is pulled out.
        let (at, why) = let_go_at(|at| if at < 1000 { &["usb"] } else { &[] });
        assert!((3000..3080).contains(&at) && why == "the cable's power is gone", "{at}: {why}");
        // A cable with a loose contact.
        let (at, why) = let_go_at(|at| if at % 400 < 200 { &["usb"] } else { &[] });
        assert!((8000..8080).contains(&at) && why == "the cable's power comes and goes", "{at}: {why}");
    }

    #[test]
    fn only_a_cables_supplies_count_and_only_those_that_say_they_are_online() {
        let class = std::env::temp_dir().join(format!("skyward-power-{}", std::process::id()));
        for (name, kind, on) in [("battery", "Battery", None), ("usb", "USB_PD", Some("1")), ("ucsi", "USB", Some("0")), ("wireless", "Wireless", Some("1")), ("dc", "Mains", None)] {
            let dir = class.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
            if let Some(on) = on {
                std::fs::write(dir.join("online"), format!("{on}\n")).unwrap();
            }
        }
        assert_eq!(online(&class).unwrap(), BTreeSet::from(["usb".to_string()]));
        std::fs::remove_dir_all(&class).unwrap();
        assert!(online(&class).is_err());
    }
}
