//! Opening the data partition and its users' own files on a thread of its
//! own, so the screen keeps up: the keys come from the secure world, and
//! what a user enters at their screen lock is checked slowly on purpose.

use anyhow::{Context, Result};
use skyward_binder::driver::Binder;
use skyward_crypto::data::{self, Closed, Opening};
use skyward_crypto::keymint::KeyMint;
use skyward_crypto::refused::Refused;
use skyward_sys::worker::Worker;
use std::fs;
use std::io::ErrorKind;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};

pub enum Job {
    /// Open the partition as far as it opens with nothing a user knows.
    Open,
    /// Open the own files of `user` with what they entered at their screen
    /// lock; `closed` are the users whose own files are still closed.
    Unlock { closed: Vec<Closed>, user: u32, credential: Vec<u8> },
}

/// How a job ended: what it opened, or why it did not.
pub enum Ended {
    Opened(Result<Opening, String>),
    /// The users whose own files are still closed once those of `user`
    /// opened, or why theirs did not.
    Unlocked { user: u32, still: Result<Vec<Closed>, NotOpened> },
}

/// Why what a user entered at their screen lock did not open their own
/// files.
pub enum NotOpened {
    /// The phone's secure hardware turned it down, answering at `at` on
    /// [`boottime_ms`]'s clock.
    Refused { how: Refused, at: u64 },
    /// Anything else, in words for the page.
    Failed(String),
}

/// A job done on a thread of its own, which the screen lets go once the
/// job has ended.
pub struct Decryptor {
    /// Tells how the job ended, once.
    worker: Worker<Ended>,
}

impl Decryptor {
    pub fn start(job: Job) -> Result<Decryptor> {
        let worker = Worker::start("decrypt", move |tell| {
            tell.tell(match job {
                Job::Open => Ended::Opened(with_data_keys(data::open_without_credential)),
                Job::Unlock { closed, user, credential } => Ended::Unlocked { user, still: unlock(&closed, user, &credential) },
            });
        })?;
        Ok(Decryptor { worker })
    }

    /// Readable once the job has ended.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// How the job ended, once it has.
    pub fn ended(&self) -> Option<Ended> {
        self.worker.events().pop()
    }
}

/// Open the own files of `user` with `credential`, what they entered at
/// their screen lock, with the phone's key service reached afresh for it;
/// give the users of `closed` whose own files are still closed, or why
/// those of `user` did not open.
fn unlock(closed: &[Closed], user: u32, credential: &[u8]) -> Result<Vec<Closed>, NotOpened> {
    let done = (|| {
        let needs_retry = match (Binder::open(), Binder::hardware()) {
            (Ok(b), Ok(h)) => KeyMint::open(&b, &h).is_err(),
            _ => true,
        };
        if needs_retry {
            crate::retry_key_services();
        }
        let (binder, hardware) = (Binder::open()?, Binder::hardware()?);
        let service = KeyMint::open(&binder, &hardware)?;
        data::unlock(&service, closed, user, credential)
    })();
    done.map_err(|e| match Refused::told_by(&e) {
        Some(how) => NotOpened::Refused { how, at: boottime_ms() },
        None => NotOpened::Failed(format!("{e:#}")),
    })
}

/// Milliseconds on the clock that goes on while the phone sleeps, as the
/// clocks of its secure hardware do.
pub fn boottime_ms() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) };
    assert_eq!(rc, 0, "read the clock that goes on while the phone sleeps");
    ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000
}

/// Where the recovery service keeps when the phone's secure hardware next
/// takes a try at a user's screen lock: a file named after each user it
/// holds off, holding the time on [`boottime_ms`]'s clock. The hardware
/// tells how long it holds off only as it answers a try, and asking again
/// would be another try, so what it told is kept here, where a recovery
/// service started again finds it for as long as the phone stays on.
const HELD_OFF: &str = "/skyward/run/held-off";

fn held_off_file(user: u32) -> PathBuf {
    Path::new(HELD_OFF).join(user.to_string())
}

/// Keep that the secure hardware takes no try at the screen lock of
/// `user` until `until` on [`boottime_ms`]'s clock.
pub fn hold_off(user: u32, until: u64) -> Result<()> {
    fs::create_dir_all(HELD_OFF).with_context(|| format!("make {HELD_OFF}"))?;
    // Written beside the file and moved over it whole, so a recovery
    // service ended meanwhile leaves no file cut short.
    let (file, writing) = (held_off_file(user), held_off_file(user).with_extension("new"));
    fs::write(&writing, until.to_string()).with_context(|| format!("write {}", writing.display()))?;
    fs::rename(&writing, &file).with_context(|| format!("move {} over {}", writing.display(), file.display()))
}

/// How many milliseconds the secure hardware still holds off tries at the
/// screen lock of `user`, as far as it told; none once it takes them.
pub fn held_off(user: u32) -> Result<Option<u64>> {
    let file = held_off_file(user);
    let kept = match fs::read_to_string(&file) {
        Ok(kept) => kept,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
    };
    let until: u64 = kept.parse().with_context(|| format!("{} holds {kept:?}, which is no time", file.display()))?;
    Ok(until.checked_sub(boottime_ms()).filter(|left| *left > 0))
}

/// Do `work` with what reaching the data partition takes: the phone's key
/// service, reached afresh for it, where the phone's own table has the
/// partition encrypted, and nothing where it has not, so that a partition
/// kept as the plain filesystem it is opens on a phone whose key service
/// does not start. Says why it failed in words for the page.
pub fn with_data_keys<T>(work: impl FnOnce(Option<&KeyMint>) -> Result<T>) -> Result<T, String> {
    let done = (|| {
        if !data::keyed()? {
            return work(None);
        }
        let needs_retry = match (Binder::open(), Binder::hardware()) {
            (Ok(b), Ok(h)) => KeyMint::open(&b, &h).is_err(),
            _ => true,
        };
        if needs_retry {
            crate::retry_key_services();
        }
        let (binder, hardware) = (Binder::open()?, Binder::hardware()?);
        let service = KeyMint::open(&binder, &hardware)?;
        work(Some(&service))
    })();
    done.map_err(|e| format!("{e:#}"))
}
