//! What the file page tells of an entry beside what its folder lists: the
//! names of its owner and group and its label, at once, and what takes a
//! while, a folder's size and a file's checksums, on a thread of its own.

use anyhow::{Context, Result};
use skyward_files::Sums;
use skyward_sys::worker::Worker;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// What takes a while to look up.
pub enum Task {
    /// How many bytes this folder holds.
    Size(PathBuf),
    /// The checksums of this file.
    Sums(PathBuf),
}

/// What looking up found.
pub enum Found {
    /// The bytes a folder holds; none where something in it could not be
    /// read.
    Size(Option<u64>),
    /// What share of a file is read for its checksums, told as each
    /// hundredth of it is.
    Read(f32),
    Sums(Result<Sums, String>),
}

/// Looking up one thing of one entry.
pub struct Inspector {
    /// Where the entry is, as the page asked for it.
    pub path: String,
    /// Its checksums are what is looked up.
    pub sums: bool,
    worker: Worker<Found>,
    stop: Arc<AtomicBool>,
}

impl Inspector {
    pub fn start(path: String, task: Task) -> Result<Inspector> {
        let stop = Arc::new(AtomicBool::new(false));
        let (asked, sums) = (stop.clone(), matches!(task, Task::Sums(_)));
        let worker = Worker::start("inspector", move |teller| {
            let found = match task {
                Task::Size(folder) => skyward_files::size(&[folder], &asked).map(Some).map(Found::Size).or_else(|e| stopped(e, |e| {
                    skyward_sys::kmsg(&format!("a folder was not measured: {e:#}")).expect("the kernel log takes a line");
                    Found::Size(None)
                })),
                Task::Sums(file) => {
                    let mut told = 0;
                    let sums = skyward_files::sums(&file, &asked, &mut |done, total| {
                        let share = done * 100 / total.max(1);
                        if share > told {
                            told = share;
                            teller.tell(Found::Read(share as f32 / 100.0));
                        }
                    });
                    sums.map(|sums| Found::Sums(Ok(sums))).or_else(|e| stopped(e, |e| Found::Sums(Err(format!("{e:#}")))))
                }
            };
            // Stopped, it has nothing to tell.
            if let Ok(found) = found {
                teller.tell(found);
            }
        })?;
        Ok(Inspector { path, sums, worker, stop })
    }

    /// Readable while events wait.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<Found> {
        self.worker.events()
    }

    /// Whether all there was to find is told.
    pub fn ended(&self) -> bool {
        self.worker.ended()
    }

    /// Stop looking, and wait for the thread to let go of the entry.
    pub fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What `failed` makes of a failure; one that is only the work stopped as
/// asked stays one.
fn stopped(e: anyhow::Error, failed: impl FnOnce(&anyhow::Error) -> Found) -> Result<Found, anyhow::Error> {
    if e.is::<skyward_files::Cancelled>() { Err(e) } else { Ok(failed(&e)) }
}

/// The name of the user numbered `uid`, as the C library knows it; none
/// for a number it has no name for.
pub fn owner(uid: u32) -> Option<String> {
    let found = unsafe { libc::getpwuid(uid) };
    // SAFETY: what is found stands until the next call, on this thread.
    (!found.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr((*found).pw_name) }.to_string_lossy().into_owned())
}

/// The name of the group numbered `gid`, as the C library knows it.
pub fn group(gid: u32) -> Option<String> {
    let found = unsafe { libc::getgrgid(gid) };
    // SAFETY: as above.
    (!found.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr((*found).gr_name) }.to_string_lossy().into_owned())
}

/// The names of the owner and group of the entry at `path`, a link's own,
/// and its label.
pub fn known(path: &Path) -> Result<(Option<String>, Option<String>, Option<String>)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).with_context(|| format!("stat {}", path.display()))?;
    Ok((owner(meta.uid()), group(meta.gid()), skyward_files::own_label(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// All a look at `path` tells, in order.
    fn found(path: &Path, task: Task) -> Vec<Found> {
        let looking = Inspector::start(path.display().to_string(), task).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        let mut all = Vec::new();
        loop {
            // Asked first, so that nothing told before the end is missed.
            let ended = looking.ended();
            all.extend(looking.events());
            if ended {
                return all;
            }
            assert!(Instant::now() < end, "still looking");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn on_the_phone_a_file_s_checksums_come_after_how_far_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("abc.bin");
        std::fs::write(&file, vec![b'a'; 5 << 20]).unwrap();
        let mut all = found(&file, Task::Sums(file.clone()));
        let Some(Found::Sums(Ok(sums))) = all.pop() else { panic!("no checksums") };
        let said = |tool: &str| {
            let out = std::process::Command::new(tool).arg(&file).output().unwrap();
            String::from_utf8(out.stdout).unwrap().split_whitespace().next().unwrap().to_string()
        };
        assert_eq!((sums.md5, sums.sha256), (said("md5sum"), said("sha256sum")), "as the phone's own tools have them");
        let read: Vec<f32> = all.iter().map(|f| if let Found::Read(share) = f { *share } else { panic!("only how far it is") }).collect();
        assert!(!read.is_empty() && read.is_sorted() && read.last() == Some(&1.0), "{read:?}");
    }

    #[test]
    fn on_the_phone_a_folder_is_measured_with_all_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("in")).unwrap();
        std::fs::write(dir.path().join("a"), [0; 1000]).unwrap();
        std::fs::write(dir.path().join("in/b"), [0; 234]).unwrap();
        let all = found(dir.path(), Task::Size(dir.path().to_path_buf()));
        assert!(matches!(all.as_slice(), [Found::Size(Some(1234))]));
    }

    #[test]
    fn on_the_phone_an_owner_a_group_and_a_label_are_named() {
        assert_eq!((owner(0).as_deref(), group(1023).as_deref()), (Some("root"), Some("media_rw")));
        let (owner, group, label) = known(Path::new("/system/bin/sh")).unwrap();
        assert_eq!(owner.as_deref(), Some("root"));
        assert!(group.is_some() && label.is_some_and(|label| label.starts_with("u:object_r:")));
        assert!(known(Path::new("/system/no such entry")).is_err());
    }
}
