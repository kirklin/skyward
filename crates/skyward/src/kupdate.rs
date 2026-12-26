//! A kernel update's way back, on a phone whose kernel update keeps the
//! kernel it replaced, as the Galaxy S20 FE's does: the boot image it wrote
//! over in `/cache/kupdate/boot.bak`, and `pending`, which names the kernel
//! it wrote and the one before, until the system confirms a healthy start
//! of the new one.
//!
//! Where the new kernel is still the one in the boot partition and its
//! start is not confirmed yet, the home page offers to put the one before
//! back, through the image install, which checks the partition against the
//! guard and reads back what it wrote. Where that kernel's last start ended
//! in a panic before the system confirmed it, which the kernel itself turns
//! into a restart into the recovery, the page says the new kernel did not
//! start. Nothing goes back on its own.

use anyhow::{Context, Result};
use std::path::Path;

/// The folder the kernel update keeps its way back in, under the cache
/// partition's mount point.
pub const FOLDER: &str = "kupdate";
/// The boot image the update wrote over.
pub const BACKUP: &str = "boot.bak";
/// What the update wrote, and over what.
const PENDING: &str = "pending";
/// The checksum of [`BACKUP`] the update took as it saved it.
const BACKUP_SUM: &str = "boot.bak.sha256";
/// What the kernel's panic safety net writes to its log as it restarts into
/// the recovery.
const PANIC_LINE: &[u8] = b"kupdate: panic ";
/// What a kernel's log opens with at each start.
const START_LINE: &[u8] = b"Linux version ";

/// A kernel update that can be taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// The kernel the update installed.
    pub release: String,
    /// What the boot partition held before, the backup's checksum.
    pub old_sha256: String,
    /// What the update wrote to the boot partition.
    pub new_sha256: String,
    /// The backup's size in bytes.
    pub size: u64,
}

/// The value of `key` in a file of `key=value` lines.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('=')).map(str::trim)
}

/// The way back the files in `cache/kupdate` describe, where they agree:
/// `pending` names the kernel written and the boot image before it, and the
/// backup is that image, as its own checksum file and its bytes say. Where
/// `boot_sha256`, the boot partition's checksum, is not the image the
/// update wrote, the update is not the one in place, and there is no way
/// back to offer.
pub fn way_back(cache: &Path, boot_sha256: &str, backup_sha256: impl FnOnce(&Path) -> Result<String>) -> Result<Option<Way>> {
    let folder = cache.join(FOLDER);
    let pending = match std::fs::read_to_string(folder.join(PENDING)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("read the kernel update's pending file"),
    };
    let (Some(release), Some(old), Some(new)) = (value(&pending, "kernel_release"), value(&pending, "old_sha256"), value(&pending, "new_sha256")) else {
        return Ok(None);
    };
    if new != boot_sha256 {
        return Ok(None);
    }
    let backup = folder.join(BACKUP);
    let Ok(meta) = std::fs::metadata(&backup) else { return Ok(None) };
    let said = std::fs::read_to_string(folder.join(BACKUP_SUM)).unwrap_or_default();
    if said.split_whitespace().next() != Some(old) || backup_sha256(&backup)? != old {
        return Ok(None);
    }
    Ok(Some(Way { release: release.to_string(), old_sha256: old.to_string(), new_sha256: new.to_string(), size: meta.len() }))
}

/// Whether the kernel's last start, as the log the kernel kept of the
/// starts before this one holds it, ended in the kernel update's panic
/// safety net. Only the last start the log holds counts: the log keeps
/// several, and a panic of an earlier one has been dealt with.
pub fn last_start_panicked(log: &[u8]) -> bool {
    let last = match log.windows(START_LINE.len()).rposition(|w| w == START_LINE) {
        Some(at) => &log[at..],
        None => return false,
    };
    last.windows(PANIC_LINE.len()).any(|w| w == PANIC_LINE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const OLD: &str = "ec5e21a8a807f20bae15803047cdaf0377d63cfee3c74e08de80ef3afa2440c5";
    const NEW: &str = "1eb7f0a6df871e8aa74694be4882e2877fc2a9c56058f218f5fb7fa8327b5bbb";

    /// A cache partition with a kernel update's files, as the S20 FE's
    /// kernel update leaves them.
    fn cache() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(FOLDER);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(BACKUP), vec![7u8; 4096]).unwrap();
        fs::write(folder.join(BACKUP_SUM), format!("{OLD}\n")).unwrap();
        fs::write(
            folder.join(PENDING),
            format!("kernel_release=4.19.325-cip137-st21-perf-g5d2bb38bd6ac\nmode=full\nnew_sha256={NEW}\nold_sha256={OLD}\n"),
        )
        .unwrap();
        dir
    }

    fn sum_is(sum: &'static str) -> impl FnOnce(&Path) -> Result<String> {
        move |_| Ok(sum.to_string())
    }

    #[test]
    fn the_new_kernel_in_place_with_its_backup_whole_can_be_taken_back() {
        let dir = cache();
        let way = way_back(dir.path(), NEW, sum_is(OLD)).unwrap().unwrap();
        assert_eq!(way, Way { release: "4.19.325-cip137-st21-perf-g5d2bb38bd6ac".into(), old_sha256: OLD.into(), new_sha256: NEW.into(), size: 4096 });
    }

    #[test]
    fn there_is_no_way_back_where_anything_disagrees() {
        let dir = cache();
        assert_eq!(way_back(dir.path(), OLD, sum_is(OLD)).unwrap(), None, "the boot partition holds another kernel now");
        assert_eq!(way_back(dir.path(), NEW, sum_is(NEW)).unwrap(), None, "the backup's bytes are not the kernel before");
        fs::write(dir.path().join(FOLDER).join(BACKUP_SUM), format!("{NEW}\n")).unwrap();
        assert_eq!(way_back(dir.path(), NEW, sum_is(OLD)).unwrap(), None, "the backup's checksum file says otherwise");
        let dir = cache();
        fs::remove_file(dir.path().join(FOLDER).join(BACKUP)).unwrap();
        assert_eq!(way_back(dir.path(), NEW, sum_is(OLD)).unwrap(), None, "no backup");
        let dir = cache();
        fs::remove_file(dir.path().join(FOLDER).join(PENDING)).unwrap();
        assert_eq!(way_back(dir.path(), NEW, sum_is(OLD)).unwrap(), None, "the system confirmed the new kernel");
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(way_back(empty.path(), NEW, sum_is(OLD)).unwrap(), None, "no kernel update at all");
    }

    #[test]
    fn only_a_panic_of_the_last_start_counts() {
        let earlier = b"<5>[    0.000000] Linux version 4.19.325-a\n<0>[   12.0] kupdate: panic 12s after boot, before the boot was confirmed: restarting into recovery\n";
        let healthy = b"<5>[    0.000000] Linux version 4.19.325-b\n<6>[   30.0] all fine\n";
        let bootloader_tail = b"{ 8416658 }[ ABL ] RAM Partitions.\n";
        assert!(last_start_panicked(&[&earlier[..], bootloader_tail].concat()), "the last start, the bootloader's lines after it");
        assert!(!last_start_panicked(&[&earlier[..], healthy, bootloader_tail].concat()), "a panic of an earlier start");
        assert!(!last_start_panicked(healthy));
        assert!(!last_start_panicked(b""));
    }
}
