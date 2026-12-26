//! Partitions nothing in the recovery writes.
//!
//! A device's configuration may name partitions the recovery never writes,
//! such as the boot chain's firmware, the phone's own identity and the
//! whole storage devices, where one wrong write leaves a phone that no
//! longer starts or no longer reaches a network. Two layers hold them:
//!
//! - As the recovery starts, each is marked read-only in the kernel, which
//!   then refuses a write through its block device from anything, an
//!   install script's `dd` as well.
//! - Skyward's own writes ask the guard first. That covers as well what the
//!   kernel's mark lets through: a discard, which older kernels do not
//!   check against the mark, and a mark taken off again.
//!
//! A whole storage device is marked only where the kernel keeps its mark
//! to itself. Linux 5.12 and newer, and older kernels that took its block
//! layer, take a disk marked read-only for every partition on it as well;
//! there the disk is left unmarked, as the partitions on it that are
//! written would be refused too, and only Skyward's own writes to it are
//! refused.
//!
//! A partition is told by its device number, not by its name, so it is
//! held by whatever path reaches it: `/dev/block/sda24` as well as
//! `/dev/block/by-name/recovery`.
//!
//! An image packed with `--read-only` starts in read-only mode: a write to
//! any device but misc is refused, a logical partition's as well, and
//! installing, wiping and restoring stop before they write. The recovery's
//! own settings and logs, files on the filesystems it mounts, are still
//! written. It brings a port up on a phone to look at what the
//! recovery does without its doing it. Misc stays writable: the recovery
//! clears there what the system asked of it, or the phone would start into
//! the recovery again and again.
//!
//! A configuration may name instead what the recovery writes (`writable`):
//! every other partition the phone has is then held as well, so one that
//! no list thought of, such as a newer firmware's, is held too.
//!
//! A device whose configuration names none, and an image packed without
//! the mark, are held against nothing.

use anyhow::{bail, Result};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// The partition holding the bootloader control block, which the recovery
/// writes in read-only mode too.
pub const MISC: &str = "misc";

/// What a path reaches: a device, by its number, or a file, by its inode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Device(u64),
    File(u64, u64),
}

/// What `path` reaches, following links; none where nothing is there.
fn key(path: &Path) -> Option<Key> {
    let meta = fs::metadata(path).ok()?;
    let kind = meta.file_type();
    Some(if kind.is_block_device() || kind.is_char_device() { Key::Device(meta.rdev()) } else { Key::File(meta.dev(), meta.ino()) })
}

/// The filesystems the recovery itself mounts writable to keep its
/// settings and logs: in read-only mode they are not marked read-only in
/// the kernel, which would keep them from mounting, but Skyward's own
/// writes to their devices are still refused.
pub const MOUNTED: [&str; 3] = ["userdata", "metadata", "cache"];

/// The partitions held, and whether the recovery is in read-only mode.
#[derive(Debug, Default)]
pub struct Guard {
    held: HashMap<Key, String>,
    /// Each partition marked read-only in the kernel, by name and by the
    /// path it was found at.
    partitions: Vec<(String, PathBuf)>,
    /// Names the configuration holds that the phone has no partition of.
    missing: Vec<String>,
    /// What kept the guard from being made as asked; it holds more for it.
    problems: Vec<String>,
    read_only: bool,
    /// Misc, which read-only mode leaves writable, where it was found.
    misc: Option<Key>,
}

impl Guard {
    /// The guard over `names` among the partitions `dir` holds, as
    /// `/dev/block/by-name` holds them. A name the phone has no partition
    /// of is left out, and told by [`Guard::missing`].
    pub fn new(dir: &Path, names: &[String]) -> Guard {
        let mut guard = Guard::default();
        for name in names {
            let path = dir.join(name);
            match key(&path) {
                Some(k) => {
                    guard.held.insert(k, name.clone());
                    guard.partitions.push((name.clone(), path));
                }
                None => guard.missing.push(name.clone()),
            }
        }
        guard
    }

    /// The guard over `protected`, as [`Guard::new`] makes it, and, where
    /// `writable` names any, over every other partition `dir` holds that it
    /// does not name: a list of what may be written holds what nobody
    /// thought of, such as a partition a newer firmware brings. Where `dir`
    /// cannot be listed only `protected` is held, and that is told by
    /// [`Guard::problems`].
    pub fn allowing(dir: &Path, protected: &[String], writable: &[String]) -> Guard {
        let mut guard = Guard::new(dir, protected);
        if writable.is_empty() {
            return guard;
        }
        match fs::read_dir(dir) {
            Ok(entries) => {
                let mut names: Vec<String> = entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
                names.sort();
                for name in names {
                    if writable.contains(&name) {
                        continue;
                    }
                    let path = dir.join(&name);
                    if let Some(k) = key(&path)
                        && !guard.held.contains_key(&k)
                    {
                        guard.held.insert(k, name.clone());
                        guard.partitions.push((name, path));
                    }
                }
            }
            Err(e) => guard.problems.push(format!("list {}: {e}; only the partitions named protected are held", dir.display())),
        }
        guard
    }

    /// The guard of read-only mode: it refuses a write to every device but
    /// misc, whatever path reaches it, a logical partition's or a loop
    /// device's as well, and it never fails to: where `dir` cannot be
    /// listed, misc too is refused. It marks read-only in the kernel each
    /// partition `dir` holds but misc and the filesystems in [`MOUNTED`].
    pub fn read_only_mode(dir: &Path) -> Guard {
        let mut guard = Guard { read_only: true, misc: key(&dir.join(MISC)), ..Guard::default() };
        match fs::read_dir(dir) {
            Ok(entries) => {
                let mut names: Vec<String> = entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
                names.sort();
                for name in names {
                    if name == MISC || MOUNTED.contains(&name.as_str()) {
                        continue;
                    }
                    let path = dir.join(&name);
                    if let Some(k) = key(&path) {
                        guard.held.insert(k, name.clone());
                        guard.partitions.push((name, path));
                    }
                }
            }
            Err(e) => guard.problems.push(format!("list {}: {e}; every device is refused, misc too", dir.display())),
        }
        guard
    }

    /// Whether the recovery is in read-only mode.
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// The partitions marked read-only in the kernel, by name and path.
    pub fn partitions(&self) -> &[(String, PathBuf)] {
        &self.partitions
    }

    /// The names held that the phone has no partition of.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// What kept the guard from being made as asked.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Whether the guard holds anything or has anything to say.
    pub fn is_empty(&self) -> bool {
        !self.read_only && self.held.is_empty() && self.missing.is_empty() && self.problems.is_empty()
    }

    /// Refuse a write to `path` where it reaches a partition held, by
    /// whatever path it reaches it; in read-only mode, where it reaches any
    /// device but misc.
    pub fn check(&self, path: &Path) -> Result<()> {
        let k = key(path);
        if self.read_only {
            if let Some(Key::Device(_)) = k
                && k != self.misc
            {
                let name = k.and_then(|k| self.held.get(&k)).map_or(String::new(), |n| format!(" (the {n} partition)"));
                bail!("{}{name} is a device, and this recovery is in read-only mode: it writes none but misc", path.display());
            }
            return Ok(());
        }
        if let Some(name) = k.and_then(|k| self.held.get(&k)) {
            bail!("{} is the {name} partition, which this recovery does not write, as the device's configuration says", path.display());
        }
        Ok(())
    }

    /// Refuse to start `what`, which writes the phone's partitions or its
    /// data, in read-only mode.
    pub fn writes_allowed(&self, what: &str) -> Result<()> {
        if self.read_only {
            bail!("{what} writes to the phone, and this recovery is in read-only mode: it writes nothing");
        }
        Ok(())
    }
}

/// The guard the device's configuration and the read-only mark under
/// `root` ask for, the partitions found in `dir`: held against nothing
/// where neither is there, as on a computer. It fails closed: with the mark
/// there, the guard of read-only mode whatever else goes wrong; and with a
/// configuration that does not read, the guard of read-only mode as well,
/// which says why.
pub fn from_ramdisk(root: &Path, dir: &Path) -> Guard {
    use skyward_config::ramdisk;
    if root.join(ramdisk::READ_ONLY).exists() {
        return Guard::read_only_mode(dir);
    }
    let config = root.join(ramdisk::CONFIG);
    if !config.exists() {
        return Guard::default();
    }
    match skyward_config::DeviceConfig::load(&config) {
        Ok(cfg) => Guard::allowing(dir, &cfg.partitions.protected, &cfg.partitions.writable),
        Err(e) => {
            let mut guard = Guard::read_only_mode(dir);
            guard.problems.insert(0, format!("{e:#}; held as in read-only mode"));
            guard
        }
    }
}

static GUARD: RwLock<Option<Arc<Guard>>> = RwLock::new(None);

/// The guard this process keeps: the one put in place, or else the one the
/// recovery's own ramdisk asks for, as a program an install script starts,
/// such as zstd, finds it.
pub fn current() -> Arc<Guard> {
    if let Some(guard) = GUARD.read().expect("the guard's lock").as_ref() {
        return guard.clone();
    }
    let guard = Arc::new(from_ramdisk(Path::new("/"), Path::new(crate::BY_NAME)));
    GUARD.write().expect("the guard's lock").get_or_insert(guard).clone()
}

/// Keep `guard` for this process from now on.
pub fn put(guard: Guard) {
    *GUARD.write().expect("the guard's lock") = Some(Arc::new(guard));
}

/// Refuse a write to `path` where it reaches a partition held.
pub fn check(path: &Path) -> Result<()> {
    current().check(path)
}

/// Refuse to start `what` in read-only mode.
pub fn writes_allowed(what: &str) -> Result<()> {
    current().writes_allowed(what)
}

/// Whether `path` reaches a device mounted writable, by `/proc/mounts`.
fn mounted_writable(path: &Path, mounts: &str) -> bool {
    let Some(k) = key(path) else { return false };
    mounts.lines().any(|line| {
        let mut f = line.split_whitespace();
        let (Some(device), _, _, Some(options)) = (f.next(), f.next(), f.next(), f.next()) else { return false };
        options.split(',').any(|o| o == "rw") && key(Path::new(device)) == Some(k)
    })
}

/// Mark each partition `guard` holds read-only in the kernel, so it refuses
/// a write through its block device from anything; and tell each that
/// could not be marked. One already mounted writable is left unmarked, as
/// the mark would fail its filesystem's next write, and one with
/// `errors=panic` would stop the kernel: Skyward's own writes to it are
/// still refused.
pub fn mark(guard: &Guard) -> Vec<String> {
    mark_in(guard, Path::new(SYS_DEV_BLOCK))
}

/// Where sysfs keeps each block device, by its numbers.
const SYS_DEV_BLOCK: &str = "/sys/dev/block";

/// [`mark`], with the block devices' sysfs folders under `sys`. The
/// partitions go first, then the whole disks: a disk whose mark the kernel
/// carries to its partitions, which shows as a partition that was writable
/// reading read-only once the disk is marked, has its mark taken off again.
fn mark_in(guard: &Guard, sys: &Path) -> Vec<String> {
    let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
    let mut told = Vec::new();
    let (disks, partitions): (Vec<_>, Vec<_>) =
        guard.partitions.iter().partition(|(_, path)| sysfs_of(path, sys).is_some_and(|dir| !partitions_of(&dir).is_empty()));
    for (name, path) in partitions {
        if mounted_writable(path, &mounts) {
            told.push(format!("{name}: mounted writable, left unmarked"));
        } else if let Err(e) = crate::set_read_only(path, true) {
            told.push(format!("{name}: {e:#}"));
        }
    }
    for (name, path) in disks {
        let parts = sysfs_of(path, sys).map(|dir| partitions_of(&dir)).unwrap_or_default();
        let before: Vec<PathBuf> = parts.iter().filter(|p| reads_read_only(p)).cloned().collect();
        if let Err(e) = crate::set_read_only(path, true) {
            told.push(format!("{name}: {e:#}"));
            continue;
        }
        let carried = newly_read_only(&parts, &before);
        if let Some(first) = carried.first() {
            let undone = crate::set_read_only(path, false).err().map_or(String::new(), |e| format!(", and taking it off failed: {e:#}"));
            told.push(format!(
                "{name}: the kernel takes a disk marked read-only for all its partitions ({} written ones, {} among them), so it is left unmarked{undone}; Skyward's own writes to it are still refused",
                carried.len(),
                first.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            ));
        }
    }
    told
}

/// The sysfs folder of the block device `path` reaches, under `sys` by its
/// numbers; none for anything else.
fn sysfs_of(path: &Path, sys: &Path) -> Option<PathBuf> {
    let meta = fs::metadata(path).ok()?;
    if !meta.file_type().is_block_device() {
        return None;
    }
    let dev = meta.rdev();
    let (major, minor) = (((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff), (dev & 0xff) | ((dev >> 12) & !0xff));
    Some(sys.join(format!("{major}:{minor}")))
}

/// The sysfs folders of the partitions of the whole disk at `dir`; none
/// where it is a partition itself.
fn partitions_of(dir: &Path) -> Vec<PathBuf> {
    if dir.join("partition").exists() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut parts: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("partition").is_file()).collect();
    parts.sort();
    parts
}

/// Whether the device at sysfs folder `dir` reads read-only.
fn reads_read_only(dir: &Path) -> bool {
    fs::read_to_string(dir.join("ro")).is_ok_and(|ro| ro.trim() == "1")
}

/// The partitions among `parts` that read read-only now and did not
/// `before`.
fn newly_read_only(parts: &[PathBuf], before: &[PathBuf]) -> Vec<PathBuf> {
    parts.iter().filter(|p| !before.contains(p) && reads_read_only(p)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder laid out as `/dev/block/by-name`: each name a link to a
    /// file standing for its partition, in a folder beside it.
    fn by_name(names: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, disks) = (tmp.path().join("by-name"), tmp.path().join("disks"));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&disks).unwrap();
        for (i, name) in names.iter().enumerate() {
            let disk = disks.join(format!("sda{i}"));
            fs::write(&disk, name).unwrap();
            std::os::unix::fs::symlink(&disk, dir.join(name)).unwrap();
        }
        (tmp, dir)
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_partition_held_is_refused_by_any_path_that_reaches_it() {
        let (tmp, dir) = by_name(&["boot", "efs", "xbl", "misc"]);
        let guard = Guard::new(&dir, &names(&["efs", "xbl", "abl"]));
        assert_eq!(guard.missing(), ["abl"], "a partition the phone has not is told");
        for path in [dir.join("efs"), tmp.path().join("disks/sda1"), dir.join("../by-name/xbl")] {
            let err = guard.check(&path).unwrap_err();
            assert!(format!("{err:#}").contains("which this recovery does not write"), "{err:#}");
        }
        guard.check(&dir.join("boot")).unwrap();
        guard.check(&dir.join("misc")).unwrap();
        guard.check(&tmp.path().join("not there")).unwrap();
        guard.check(Path::new("/dev/null")).unwrap();
        guard.writes_allowed("installing").unwrap();
        assert!(!guard.read_only() && !guard.is_empty());
    }

    #[test]
    fn a_partition_mounted_writable_is_told_by_any_path_that_reaches_it() {
        let (tmp, dir) = by_name(&["persist", "efs"]);
        let disk = tmp.path().join("disks/sda0");
        let mounts = format!("{} /mnt/vendor/persist ext4 rw,seclabel 0 0\n{} /efs ext4 ro 0 0\n", disk.display(), dir.join("efs").display());
        assert!(mounted_writable(&dir.join("persist"), &mounts), "by the path /proc/mounts does not name");
        assert!(!mounted_writable(&dir.join("efs"), &mounts), "read-only");
        assert!(!mounted_writable(&tmp.path().join("nothing"), &mounts));
    }

    #[test]
    fn a_link_made_later_to_a_partition_held_is_refused_too() {
        let (tmp, dir) = by_name(&["persist"]);
        let guard = Guard::new(&dir, &names(&["persist"]));
        let other = tmp.path().join("bootdevice-persist");
        std::os::unix::fs::symlink(dir.join("persist"), &other).unwrap();
        assert!(guard.check(&other).is_err());
    }

    #[test]
    fn read_only_mode_marks_all_but_misc_and_what_it_mounts_and_stops_what_writes() {
        let (_tmp, dir) = by_name(&["boot", "super", "userdata", "metadata", "cache", "misc"]);
        let guard = Guard::read_only_mode(&dir);
        assert!(guard.read_only() && guard.problems().is_empty());
        let marked: Vec<&str> = guard.partitions().iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(marked, ["boot", "super"], "the filesystems it mounts keep mounting");
        let err = guard.writes_allowed("installing a zip").unwrap_err();
        assert!(format!("{err:#}").contains("installing a zip writes to the phone"), "{err:#}");
    }

    /// A device node stands for a logical partition, a loop device or any
    /// device the by-name folder does not list: /dev/null, as a computer
    /// has one too.
    #[test]
    fn read_only_mode_refuses_every_device_but_misc_by_any_path() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("by-name");
        fs::create_dir(&dir).unwrap();
        let guard = Guard::read_only_mode(&dir);
        let err = guard.check(Path::new("/dev/null")).unwrap_err();
        assert!(format!("{err:#}").contains("is a device, and this recovery is in read-only mode"), "{err:#}");
        // Files are no devices: its settings and logs are written.
        fs::write(tmp.path().join("settings.json"), "{}").unwrap();
        guard.check(&tmp.path().join("settings.json")).unwrap();
        // Misc, where by-name lists it, stays writable.
        std::os::unix::fs::symlink("/dev/null", dir.join(MISC)).unwrap();
        let guard = Guard::read_only_mode(&dir);
        guard.check(Path::new("/dev/null")).unwrap();
    }

    #[test]
    fn read_only_mode_fails_closed_where_the_partitions_cannot_be_listed() {
        let tmp = tempfile::tempdir().unwrap();
        let guard = Guard::read_only_mode(&tmp.path().join("no by-name here"));
        assert!(guard.read_only() && guard.problems().len() == 1, "{:?}", guard.problems());
        assert!(guard.check(Path::new("/dev/null")).is_err());
        assert!(guard.writes_allowed("wiping").is_err());
    }

    /// The Galaxy S20 FE's configuration holds its boot chain and identity,
    /// and none of what a ROM or a kernel zip writes.
    #[test]
    fn the_s20_fe_holds_its_boot_chain_and_identity_and_not_what_its_zips_write() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let cfg = skyward_config::DeviceConfig::load(manifest.join("../../devices/r8q.toml")).unwrap();
        let held = &cfg.partitions.protected;
        for name in ["xbl", "abl", "tz", "efs", "sec_efs", "persist", "modemst1", "modemst2", "fsg", "sda", "sdd", "vbmeta_samsung"] {
            assert!(held.iter().any(|h| h == name), "{name} is held");
        }
        // What its ROM zip writes (super through its logical partitions,
        // dtbo, boot, prism), what a kernel zip writes, and what the
        // recovery needs.
        for name in ["super", "boot", "dtbo", "prism", "recovery", "cache", "userdata", "metadata", "misc", "vbmeta"] {
            assert!(!held.iter().any(|h| h == name), "{name} is written by a zip or by the recovery itself");
        }
        assert!(cfg.partitions.mounted.is_empty(), "persist, held, is not mounted writable");
        let names: Vec<&str> = held.iter().map(String::as_str).chain(["boot", "super", "misc"]).collect();
        let (_tmp, dir) = by_name(&names);
        let guard = Guard::new(&dir, held);
        assert!(guard.missing().is_empty());
        assert!(guard.check(&dir.join("efs")).is_err() && guard.check(&dir.join("boot")).is_ok());
        // It names what may be written, so that the partitions of its PIT
        // that no list names (the secure processor's firmware, Samsung's
        // own data) are held too.
        let mut writable = cfg.partitions.writable.clone();
        writable.sort();
        assert_eq!(writable, ["boot", "cache", "dtbo", "metadata", "misc", "prism", "recovery", "super", "userdata", "vbmeta"]);
        let unlisted = ["spu", "bota", "dpo", "vk", "hdm", "btd", "toolsfv", "debug", "dqmdbg", "logfs", "optics", "omr", "persistent", "up_param"];
        let names: Vec<&str> = held.iter().map(String::as_str).chain(writable.iter().map(String::as_str)).chain(unlisted).collect();
        let (_tmp, dir) = by_name(&names);
        let guard = Guard::allowing(&dir, held, &cfg.partitions.writable);
        assert!(guard.missing().is_empty() && guard.problems().is_empty());
        for name in unlisted.iter().chain(["efs", "xbl"].iter()) {
            assert!(guard.check(&dir.join(name)).is_err(), "{name} is held");
        }
        for name in &writable {
            guard.check(&dir.join(name)).unwrap();
        }
    }

    #[test]
    fn a_list_of_what_may_be_written_holds_everything_else() {
        let (tmp, dir) = by_name(&["boot", "super", "misc", "efs", "spu", "newfirmware"]);
        let guard = Guard::allowing(&dir, &names(&["efs", "xbl"]), &names(&["boot", "super", "misc", "recovery"]));
        assert_eq!(guard.missing(), ["xbl"], "a protected name the phone has not is told, a writable one is not");
        for name in ["efs", "spu", "newfirmware"] {
            assert!(guard.check(&dir.join(name)).is_err(), "{name} is held");
        }
        assert!(guard.check(&tmp.path().join("disks/sda4")).is_err(), "spu by the path its link reaches");
        for name in ["boot", "super", "misc"] {
            guard.check(&dir.join(name)).unwrap();
        }
        let held: Vec<&str> = guard.partitions().iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(held, ["efs", "newfirmware", "spu"], "each once, efs from the protected list first");
        assert!(Guard::allowing(&dir, &names(&["efs"]), &[]).check(&dir.join("spu")).is_ok(), "no list: only the protected are held");
    }

    #[test]
    fn a_list_of_what_may_be_written_falls_back_to_the_protected_where_nothing_can_be_listed() {
        let tmp = tempfile::tempdir().unwrap();
        let guard = Guard::allowing(&tmp.path().join("no by-name here"), &names(&["efs"]), &names(&["boot"]));
        assert_eq!(guard.problems().len(), 1, "{:?}", guard.problems());
        assert!(!guard.read_only());
    }

    #[test]
    fn a_disk_whose_mark_reaches_its_partitions_is_told_by_one_written_turning_read_only() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("8:0");
        let part = |name: &str, ro: &str| {
            let dir = disk.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("partition"), "1\n").unwrap();
            fs::write(dir.join("ro"), format!("{ro}\n")).unwrap();
        };
        fs::create_dir_all(disk.join("queue")).unwrap();
        part("sda9", "1");
        part("sda32", "0");
        part("sda29", "0");
        let parts = partitions_of(&disk);
        assert_eq!(parts.len(), 3, "the partitions, not the disk's other folders");
        assert!(partitions_of(&disk.join("sda9")).is_empty(), "a partition has none of its own");
        let before: Vec<PathBuf> = parts.iter().filter(|p| reads_read_only(p)).cloned().collect();
        assert!(newly_read_only(&parts, &before).is_empty(), "a kernel that keeps the mark to the disk");
        fs::write(disk.join("sda32/ro"), "1\n").unwrap();
        fs::write(disk.join("sda29/ro"), "1\n").unwrap();
        let carried = newly_read_only(&parts, &before);
        assert_eq!(carried, [disk.join("sda29"), disk.join("sda32")], "cache and super, as Linux 5.12's bdev_read_only has it; efs was held already");
    }

    #[test]
    fn a_ramdisk_holds_as_it_says_and_fails_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let (_parts, dir) = by_name(&["efs", "boot", "misc"]);
        let root = tmp.path();
        assert!(from_ramdisk(root, &dir).is_empty(), "neither a configuration nor the mark: as on a computer");
        fs::create_dir_all(root.join("skyward")).unwrap();
        let config = root.join(skyward_config::ramdisk::CONFIG);
        fs::write(&config, "[device]\ncodename = \"nezha\"\n").unwrap();
        assert!(from_ramdisk(root, &dir).is_empty(), "a configuration with no list, as every device's but those that name one");
        fs::write(&config, "[device]\ncodename = \"r8q\"\n[partitions]\nprotected = [\"efs\", \"nope\"]\n").unwrap();
        let guard = from_ramdisk(root, &dir);
        assert!(!guard.read_only() && guard.check(&dir.join("efs")).is_err() && guard.check(&dir.join("boot")).is_ok());
        assert_eq!(guard.missing(), ["nope"]);
        fs::write(&config, "not toml [").unwrap();
        let guard = from_ramdisk(root, &dir);
        assert!(guard.read_only() && guard.problems()[0].contains("held as in read-only mode"), "{:?}", guard.problems());
        fs::write(&config, "[device]\ncodename = \"r8q\"\n").unwrap();
        fs::write(root.join(skyward_config::ramdisk::READ_ONLY), "").unwrap();
        assert!(from_ramdisk(root, &dir).read_only(), "the mark");
        assert!(from_ramdisk(root, &root.join("missing")).check(Path::new("/dev/null")).is_err(), "the mark, with no partitions found");
    }
}
