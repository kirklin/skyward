//! The mark an install script leaves on a phone without A/B slots while it
//! runs, in the cache partition: such a phone has one copy of each
//! partition, and a script cut off by a restart, an empty battery or the
//! cable coming out leaves them half written, a system that may not start.
//! The mark is made before the script writes anything and taken away only
//! once it ends well, so that the recovery, started again, can tell the
//! last install did not finish, and say to install the package again
//! before starting the system. A phone with slots installs to the other
//! slot and keeps the one that works.

use anyhow::{Context, Result};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Where the mark lies under the cache partition's mount point.
pub const MARK: &str = "recovery/skyward-unfinished";

fn mark(cache: &Path) -> PathBuf {
    cache.join(MARK)
}

/// Leave the mark under `cache`: what was installed, `size` bytes, from
/// where, and when, at `now` seconds since 1970. The mark and its folder
/// are synced, so a restart right after finds it.
pub fn begin(cache: &Path, what: &str, size: u64, now: u64) -> Result<()> {
    let path = mark(cache);
    let dir = path.parent().expect("the mark is in a folder");
    fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    let mut file = File::create(&path).with_context(|| format!("make {}", path.display()))?;
    writeln!(file, "what={what}\nsize={size}\nstarted={now}").with_context(|| format!("write {}", path.display()))?;
    file.sync_all().with_context(|| format!("sync {}", path.display()))?;
    File::open(dir).and_then(|d| d.sync_all()).with_context(|| format!("sync {}", dir.display()))
}

/// Take the mark away under `cache`, the install having ended well. None
/// there is no error.
pub fn end(cache: &Path) -> Result<()> {
    let path = mark(cache);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("remove {}", path.display())),
    }
    let dir = path.parent().expect("the mark is in a folder");
    File::open(dir).and_then(|d| d.sync_all()).with_context(|| format!("sync {}", dir.display()))
}

/// What the mark under `cache` says, where an install did not finish.
pub fn found(cache: &Path) -> Option<String> {
    fs::read_to_string(mark(cache)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_stays_until_the_install_ends_well() {
        let cache = tempfile::tempdir().unwrap();
        assert_eq!(found(cache.path()), None);
        end(cache.path()).unwrap();
        begin(cache.path(), "sideload", 6_600_000_000, 1_765_700_000).unwrap();
        assert_eq!(found(cache.path()).unwrap(), "what=sideload\nsize=6600000000\nstarted=1765700000\n");
        begin(cache.path(), "sideload", 45_000_000, 1_765_700_100).unwrap();
        assert!(found(cache.path()).unwrap().contains("size=45000000"), "a second install marks over the first");
        end(cache.path()).unwrap();
        assert_eq!(found(cache.path()), None);
    }

    #[test]
    fn a_mark_that_cannot_be_made_is_an_error() {
        let cache = tempfile::tempdir().unwrap();
        fs::write(cache.path().join("recovery"), "a file where the folder goes").unwrap();
        assert!(begin(cache.path(), "sideload", 1, 1).is_err());
    }
}
