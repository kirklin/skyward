//! Opening the data partition and its users' own files on a thread of its
//! own, so the screen keeps up: the keys come from the secure world, and
//! what a user enters at their screen lock is checked slowly on purpose.

use anyhow::{Context, Result};
use skyward_binder::driver::Binder;
use skyward_crypto::data::{self, Closed, Opening};
use skyward_crypto::keymint::KeyMint;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};

pub enum Job {
    /// Open the partition as far as it opens with nothing a user knows.
    Open,
    /// Open the own files of `user` with what they entered at their screen
    /// lock; `closed` are the users whose own files are still closed.
    Unlock {
        closed: Vec<Closed>,
        user: u32,
        credential: Vec<u8>,
    },
}

/// How a job ended: what it opened, or why it did not.
pub enum Ended {
    Opened(Result<Opening, String>),
    Unlocked(Result<Vec<Closed>, UnlockError>),
}

#[derive(Debug)]
pub struct UnlockError {
    pub rejection: Option<skyward_crypto::credential::Rejection>,
    pub details: String,
}

impl UnlockError {
    fn of(error: anyhow::Error) -> Self {
        Self {
            rejection: skyward_crypto::credential::rejection(&error),
            details: format!("{error:#}"),
        }
    }
}

/// The whole chain, as the log has always written it. The page shows a
/// sentence of its own instead, so this is only what the log says.
impl std::fmt::Display for UnlockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.details)
    }
}

pub struct Decryptor {
    ended: Receiver<Ended>,
    /// Readable once the job has ended.
    wake: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl Decryptor {
    pub fn start(job: Job) -> Result<Decryptor> {
        let mut fds = [0; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return Err(std::io::Error::last_os_error())
                .context("make the decrypting thread's wake pipe");
        }
        let (wake, signal) =
            unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (tx, ended) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("decrypt".into())
            .spawn(move || {
                let ended_as = match job {
                    Job::Open => Ended::Opened(with_data_keys(data::open_without_credential)),
                    Job::Unlock {
                        closed,
                        user,
                        credential,
                    } => Ended::Unlocked(
                        work_with_key_service(|service| {
                            data::unlock(service, &closed, user, &credential)
                        })
                        .map_err(UnlockError::of),
                    ),
                };
                // The screen only stops listening once it has let the
                // thread go.
                let _ = tx.send(ended_as);
                unsafe { libc::write(signal.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
            })
            .context("start the decrypting thread")?;
        Ok(Decryptor {
            ended,
            wake,
            thread: Some(thread),
        })
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    /// How the job ended, once it has.
    pub fn ended(&self) -> Option<Ended> {
        let mut drain = [0u8; 8];
        while unsafe {
            libc::read(
                self.wake.as_raw_fd(),
                drain.as_mut_ptr().cast(),
                drain.len(),
            )
        } > 0
        {}
        self.ended.try_recv().ok()
    }
}

impl Drop for Decryptor {
    /// The screen lets the thread go once its job has ended.
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the decrypting thread does not panic");
        }
    }
}

fn work_with_key_service<T>(work: impl FnOnce(&KeyMint) -> Result<T>) -> Result<T> {
    let binder = Binder::open()?;
    let service = KeyMint::open(&binder)?;
    work(&service)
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
        let binder = Binder::open()?;
        let service = KeyMint::open(&binder)?;
        work(Some(&service))
    })();
    done.map_err(|e| format!("{e:#}"))
}
