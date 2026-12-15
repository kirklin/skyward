//! Android's suspend service, which the phone's own programs take wake
//! locks from: the weaver of a phone that keeps its slots in NXP's secure
//! element takes one around each exchange with the chip. In the system a
//! program of its own serves it; a recovery runs none, and a program that
//! asks for a lock waits for the service without end, so the recovery
//! serves it itself.

use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

/// The name the service registers under, which is the one the phone's
/// programs wait for.
#[cfg(target_os = "android")]
pub const SERVICE: &str = "android.system.suspend.ISystemSuspend/default";

/// Where the kernel is told to stay awake and that it may sleep again, by
/// a name for whoever asks; while a name is held, a suspend does not
/// begin.
#[cfg(target_os = "android")]
const TAKE: &str = "/sys/power/wake_lock";
#[cfg(target_os = "android")]
const GIVE: &str = "/sys/power/wake_unlock";

/// The one name the recovery holds for all the locks it has handed out.
const NAME: &str = "skyward.wakelocks";

/// The locks handed out and not yet given back, and the kernel kept awake
/// while there is one.
struct Awake {
    take: PathBuf,
    give: PathBuf,
    held: Mutex<usize>,
}

impl Awake {
    fn held(&self) -> std::sync::MutexGuard<'_, usize> {
        self.held.lock().expect("nothing panics while the count is held")
    }

    /// Count a lock handed out; the first keeps the kernel awake.
    fn take(&self) -> Result<()> {
        let mut held = self.held();
        if *held == 0 {
            fs::write(&self.take, NAME).with_context(|| format!("write {NAME} to {}", self.take.display()))?;
        }
        *held += 1;
        Ok(())
    }

    /// Count a lock given back; the last lets the kernel sleep again.
    fn give(&self) -> Result<()> {
        let mut held = self.held();
        *held -= 1;
        if *held == 0 {
            fs::write(&self.give, NAME).with_context(|| format!("write {NAME} to {}", self.give.display()))?;
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
mod service {
    use super::{Awake, GIVE, SERVICE, TAKE};
    use anyhow::{Context, Result};
    use skyward_binder::driver::Binder;
    use skyward_binder::parcel::{Parcel, Reader};
    use skyward_binder::serve::{Object, Objects};
    use skyward_binder::status::{self, Refusal};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, Weak};

    /// The interfaces served, the version of their package and the sum of
    /// that version's definition.
    const SUSPEND: &str = "android.system.suspend.ISystemSuspend";
    const LOCK: &str = "android.system.suspend.IWakeLock";
    const VERSION: i32 = 1;
    const HASH: &str = "082a58c2505b703702f34ab8abcb1d1b5e890be4";

    /// One lock handed out. Whoever took it gives it back by saying so or
    /// by letting go of it, as a program that ends does.
    struct Lock {
        awake: Arc<Awake>,
        given: AtomicBool,
    }

    impl Lock {
        fn give(&self) {
            if !self.given.swap(true, Ordering::SeqCst)
                && let Err(e) = self.awake.give()
            {
                let _ = skyward_sys::kmsg(&format!("wake locks: {e:#}"));
            }
        }
    }

    impl Object<Binder> for Lock {
        fn interface(&self) -> &'static str {
            LOCK
        }

        fn version(&self) -> i32 {
            VERSION
        }

        fn hash(&self) -> &'static str {
            HASH
        }

        fn call(&self, _with: &Binder, code: u32, _read: &mut Reader) -> Result<Option<Parcel>, Refusal> {
            const RELEASE: u32 = 1;
            if code != RELEASE {
                return Ok(None);
            }
            self.give();
            Ok(Some(status::went_through()))
        }

        fn let_go(&self, _with: &Binder) {
            self.give();
        }
    }

    struct Suspend {
        awake: Arc<Awake>,
        objects: Weak<Objects<Binder>>,
    }

    impl Object<Binder> for Suspend {
        fn interface(&self) -> &'static str {
            SUSPEND
        }

        fn version(&self) -> i32 {
            VERSION
        }

        fn hash(&self) -> &'static str {
            HASH
        }

        fn call(&self, _with: &Binder, code: u32, read: &mut Reader) -> Result<Option<Parcel>, Refusal> {
            const ACQUIRE_WAKE_LOCK: u32 = 1;
            if code != ACQUIRE_WAKE_LOCK {
                return Ok(None);
            }
            // Which kind of lock and the name it is asked under: the
            // recovery keeps the phone awake the same way for every kind,
            // under its own name.
            read.i32().map_err(|e| Refusal::illegal_argument(format!("{e:#}")))?;
            read.string().map_err(|e| Refusal::illegal_argument(format!("{e:#}")))?;
            let objects = self.objects.upgrade().ok_or_else(|| Refusal::illegal_state("the service is no longer served"))?;
            self.awake.take().map_err(|e| Refusal::illegal_state(format!("{e:#}")))?;
            let lock = objects.lend(Arc::new(Lock { awake: self.awake.clone(), given: AtomicBool::new(false) }));
            let mut reply = status::went_through();
            reply.object(lock);
            Ok(Some(reply))
        }
    }

    /// Serve the suspend service for as long as the program runs, and
    /// register it with the service directory.
    pub fn start() -> Result<()> {
        let objects: Arc<Objects<Binder>> = Arc::new(Objects::default());
        let binder = Arc::new(Binder::serving(objects.clone()).context("open the driver to serve the suspend service through")?);
        let taking = binder.clone();
        std::thread::Builder::new()
            .name("wakelocks".into())
            .spawn(move || {
                let Err(e) = taking.serve();
                let _ = skyward_sys::kmsg(&format!("wake locks: the thread stopped taking calls: {e:#}"));
            })
            .context("start a thread to take the suspend service's calls")?;
        let awake = Arc::new(Awake { take: PathBuf::from(TAKE), give: PathBuf::from(GIVE), held: Mutex::new(0) });
        let service = objects.keep(Arc::new(Suspend { awake, objects: Arc::downgrade(&objects) }));
        skyward_binder::service::add(&binder, SERVICE, service)
    }
}

#[cfg(target_os = "android")]
pub use service::start;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_is_kept_awake_from_the_first_lock_to_the_last() {
        let dir = tempfile::tempdir().unwrap();
        let awake = Awake { take: dir.path().join("take"), give: dir.path().join("give"), held: Mutex::new(0) };
        awake.take().unwrap();
        assert_eq!(fs::read_to_string(&awake.take).unwrap(), NAME);
        fs::remove_file(&awake.take).unwrap();
        awake.take().unwrap();
        assert!(!awake.take.exists(), "a second lock tells the kernel nothing new");
        awake.give().unwrap();
        assert!(!awake.give.exists(), "one lock is still held");
        awake.give().unwrap();
        assert_eq!(fs::read_to_string(&awake.give).unwrap(), NAME);
    }
}
