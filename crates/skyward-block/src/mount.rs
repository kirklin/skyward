use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Filesystems Android puts on logical and metadata partitions, in the order
/// a device's fstab lists alternatives for one mount point.
pub const FILESYSTEMS: [&str; 3] = ["erofs", "ext4", "f2fs"];

/// The words of a phone's mount options that the kernel takes as flags,
/// as the phone's own fs_mgr reads them, with the kernel's bits for them
/// (linux/mount.h); every other word is the filesystem's own.
const FLAGS: [(&str, u64); 18] = [
    ("noatime", 1 << 10),
    ("noexec", 1 << 3),
    ("nosuid", 1 << 1),
    ("nodev", 1 << 2),
    ("nodiratime", 1 << 11),
    ("ro", 1),
    ("rw", 0),
    ("sync", 1 << 4),
    ("remount", 1 << 5),
    ("bind", 1 << 12),
    ("rec", 1 << 14),
    ("unbindable", 1 << 17),
    ("private", 1 << 18),
    ("slave", 1 << 19),
    ("shared", 1 << 20),
    ("lazytime", 1 << 25),
    ("nosymfollow", 1 << 8),
    ("defaults", 0),
];

/// Split the mount options of a phone's table into the kernel's flags and
/// the options the filesystem reads, joined the way the kernel takes them.
pub fn split_options(options: &[String]) -> (u64, String) {
    let mut flags = 0;
    let mut own = Vec::new();
    for word in options.iter().filter(|w| !w.is_empty()) {
        match FLAGS.iter().find(|(name, _)| name == word) {
            Some((_, bit)) => flags |= bit,
            None => own.push(word.as_str()),
        }
    }
    (flags, own.join(","))
}

/// What the kernel's table of mounts shows among a mount's options without
/// its having been asked for: the access times it keeps unless told
/// otherwise, and that the filesystem keeps labels.
const REPORTED: [&str; 2] = ["relatime", "seclabel"];

/// A mount of a device as the kernel's table of mounts shows it, which is
/// what it takes to make it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub point: std::path::PathBuf,
    pub filesystem: String,
    /// The folder of the filesystem that shows at the mount point: its
    /// root, or a folder below it where the mount is a view of one.
    pub root: std::path::PathBuf,
    /// The options of this mount alone, and those of the filesystem, which
    /// every mount of it has; without the ones in [`REPORTED`].
    pub own: Vec<String>,
    pub shared: Vec<String>,
}

/// The words of a mount's options as the kernel's table shows them, each
/// with its value where it has one, in their order by name, without the
/// ones the kernel reports unasked.
pub fn option_words<'a>(shown: impl IntoIterator<Item = (&'a str, Option<&'a str>)>) -> Vec<String> {
    let mut words: Vec<String> = shown
        .into_iter()
        .filter(|(name, _)| !REPORTED.contains(name))
        .map(|(name, value)| match value {
            Some(value) => format!("{name}={value}"),
            None => name.to_string(),
        })
        .collect();
    words.sort_unstable();
    words
}

impl Kept {
    /// The options that mount the filesystem afresh as this mount shows
    /// it: the filesystem's own, read-only where either says so.
    pub fn options(&self) -> Vec<String> {
        let read_only = self.read_only() || self.shared.iter().any(|w| w == "ro");
        let mut options: Vec<String> = self.own.iter().chain(&self.shared).filter(|w| *w != "ro" && *w != "rw").cloned().collect();
        options.push(if read_only { "ro" } else { "rw" }.to_string());
        options
    }

    /// Whether this mount alone is read-only, whatever the filesystem is.
    pub fn read_only(&self) -> bool {
        self.own.iter().any(|w| w == "ro")
    }
}

/// The mount that shows at a mount point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visible {
    /// (major, minor) of the mounted device.
    pub device: (u32, u32),
    pub filesystem: String,
}

/// The room in a filesystem, in bytes: all of it, what no file takes, and
/// the part of that left for files other than the system's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    pub free: u64,
    pub available: u64,
}

/// The room in the filesystem that holds `path`.
pub fn space(path: &Path) -> io::Result<Space> {
    let s = statvfs(path)?;
    // The counts are 32 bits on some hosts and 64 on the phone.
    #[allow(clippy::useless_conversion)]
    let (blocks, free, available, size) = (u64::from(s.f_blocks), u64::from(s.f_bfree), u64::from(s.f_bavail), u64::from(s.f_frsize));
    Ok(Space { total: blocks * size, free: free * size, available: available * size })
}

/// What the kernel says of the filesystem that holds `path`.
fn statvfs(path: &Path) -> io::Result<libc::statvfs> {
    let c = CString::new(path.as_os_str().as_bytes()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(s)
}

#[cfg(target_os = "android")]
mod sys {
    use super::{Kept, Visible, FILESYSTEMS};
    use anyhow::{bail, Context, Result};
    use procfs::process::{all_processes, MMapPath, MountInfo, MountOptFields, Process};
    use procfs::{ProcError, ProcResult};
    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::ffi::CString;
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::ptr::null;

    /// Where mounts wait while the mount point above them is covered or
    /// uncovered. It is on rootfs, which is private during the moves.
    const PARK: &str = "/skyward/park";

    fn cstr(p: &Path) -> Result<CString> {
        CString::new(p.as_os_str().as_bytes()).with_context(|| format!("{} holds a NUL", p.display()))
    }

    fn os_error() -> std::io::Error {
        std::io::Error::last_os_error()
    }

    /// Mount `device` read-only at `target` with the first of [`FILESYSTEMS`]
    /// the kernel accepts, and return its name. Only the kernel's answers for
    /// "not this filesystem" move on to the next one.
    pub fn mount_ro(device: &Path, target: &Path) -> Result<&'static str> {
        let (src, dst) = (cstr(device)?, cstr(target)?);
        let mut refused = Vec::new();
        for fs in FILESYSTEMS {
            let ty = CString::new(fs).expect("filesystem names hold no NUL");
            if unsafe { libc::mount(src.as_ptr(), dst.as_ptr(), ty.as_ptr(), libc::MS_RDONLY, null()) } == 0 {
                return Ok(fs);
            }
            let e = os_error();
            match e.raw_os_error() {
                Some(libc::EINVAL | libc::ENODEV) => refused.push(format!("{fs}: {e}")),
                _ => {
                    return Err(e).with_context(|| format!("mount {} on {} as {fs}", device.display(), target.display()))
                }
            }
        }
        bail!("{} holds none of {} ({})", device.display(), FILESYSTEMS.join(", "), refused.join("; "))
    }

    /// Mount `device` at `target` as `filesystem` with `options` as a
    /// phone's own table gives them: writable, unless they say otherwise.
    pub fn mount(device: &Path, target: &Path, filesystem: &str, options: &[String]) -> Result<()> {
        let (flags, own) = super::split_options(options);
        let (src, dst) = (cstr(device)?, cstr(target)?);
        let ty = CString::new(filesystem).with_context(|| format!("{filesystem} holds a NUL"))?;
        let data = CString::new(own.as_str()).with_context(|| format!("{own} holds a NUL"))?;
        if unsafe { libc::mount(src.as_ptr(), dst.as_ptr(), ty.as_ptr(), flags as libc::c_ulong, data.as_ptr().cast()) } != 0 {
            return Err(os_error())
                .with_context(|| format!("mount {} on {} as {filesystem} with {}", device.display(), target.display(), options.join(",")));
        }
        Ok(())
    }

    /// Show the folder `from` at `to` as well: one tree, reached from both.
    pub fn bind(from: &Path, to: &Path) -> Result<()> {
        if unsafe { libc::mount(cstr(from)?.as_ptr(), cstr(to)?.as_ptr(), null(), libc::MS_BIND, null()) } != 0 {
            return Err(os_error()).with_context(|| format!("show {} at {}", from.display(), to.display()));
        }
        Ok(())
    }

    pub fn umount(target: &Path) -> Result<()> {
        if unsafe { libc::umount2(cstr(target)?.as_ptr(), 0) } != 0 {
            return Err(os_error()).with_context(|| format!("unmount {}", target.display()));
        }
        Ok(())
    }

    /// Take the mount at `target` out of the tree at once; whatever still
    /// has files open on it keeps them until it closes them.
    pub fn umount_detach(target: &Path) -> Result<()> {
        if unsafe { libc::umount2(cstr(target)?.as_ptr(), libc::MNT_DETACH) } != 0 {
            return Err(os_error()).with_context(|| format!("detach {}", target.display()));
        }
        Ok(())
    }

    /// Whether a loop device is backed by a file on the mount at `target`.
    /// The mount cannot leave the tree while such a loop is there, and the
    /// partition it is on cannot be written over until the loop goes.
    pub fn loop_backed(target: &Path) -> Result<bool> {
        for entry in fs::read_dir("/sys/block").context("read /sys/block")? {
            let entry = entry.context("read /sys/block")?;
            if !entry.file_name().to_string_lossy().starts_with("loop") {
                continue;
            }
            let Ok(backing) = fs::read_to_string(entry.path().join("loop/backing_file")) else {
                continue;
            };
            if Path::new(backing.trim()).starts_with(target) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn mounts() -> Result<Vec<MountInfo>> {
        Ok(Process::myself()?.mountinfo()?.0)
    }

    pub fn is_mount_point(path: &Path) -> Result<bool> {
        Ok(mounts()?.iter().any(|m| m.mount_point == path))
    }

    /// Every mount by its id, which no other mount has while it stays, and
    /// where it is, in the order they were made.
    pub fn mount_ids() -> Result<Vec<(i32, PathBuf)>> {
        Ok(mounts()?.into_iter().map(|m| (m.mnt_id, m.mount_point)).collect())
    }

    /// Where the device numbered `device` is mounted.
    pub fn points_of(device: (u32, u32)) -> Result<Vec<PathBuf>> {
        let mut out = Vec::new();
        for m in mounts()? {
            let (major, minor) = m.majmin.split_once(':').with_context(|| format!("device number {:?}", m.majmin))?;
            if (major.parse::<u32>()?, minor.parse::<u32>()?) == device {
                out.push(m.mount_point);
            }
        }
        Ok(out)
    }

    /// Unmount `device` wherever it is mounted, the mount made last first,
    /// for it to be written whole, and give what makes each mount again, in
    /// the order they were made. Where one of them does not come off, as
    /// while a program holds a file of it, those that did are made again
    /// and the device is left as it was.
    pub fn release(device: &Path) -> Result<Vec<Kept>> {
        let number = crate::devnum(device)?;
        let mut kept = Vec::new();
        for m in mounts()? {
            let (major, minor) = m.majmin.split_once(':').with_context(|| format!("device number {:?}", m.majmin))?;
            if (major.parse::<u32>()?, minor.parse::<u32>()?) == number {
                let words = |options: &HashMap<String, Option<String>>| super::option_words(options.iter().map(|(k, v)| (k.as_str(), v.as_deref())));
                kept.push(Kept {
                    point: m.mount_point.clone(),
                    filesystem: m.fs_type.clone(),
                    root: PathBuf::from(&m.root),
                    own: words(&m.mount_options),
                    shared: words(&m.super_options),
                });
            }
        }
        for (done, mount) in kept.iter().enumerate().rev() {
            if let Err(e) = umount(&mount.point) {
                let holders: Vec<String> = holding(number)?.into_iter().map(|(pid, name)| format!("{name} ({pid})")).collect();
                let e = e.context(format!("{} is held by {}", device.display(), if holders.is_empty() { "no program".to_string() } else { holders.join(", ") }));
                return Err(match again(device, &kept[done + 1..], &kept[..=done]) {
                    Ok(()) => e,
                    Err(r) => e.context(format!("mounting it again where it had come off failed too: {r:#}")),
                });
            }
        }
        Ok(kept)
    }

    /// Mount `device` again as [`release`] found it: the filesystem where
    /// the first of `kept` that showed its root had it, with the options it
    /// had, and every other mount as the view of it that it was.
    pub fn restore(device: &Path, kept: &[Kept]) -> Result<()> {
        again(device, kept, &[])
    }

    /// Make the mounts `off` of `device` again, beside those of it that are
    /// `on` still. Every mount but the first of the filesystem is a view of
    /// one that shows its root, with the flags of its own it had.
    fn again(device: &Path, off: &[Kept], on: &[Kept]) -> Result<()> {
        let whole = |m: &&Kept| m.root == Path::new("/");
        let shown = match on.iter().find(whole) {
            Some(shown) => shown,
            None => {
                let Some(first) = off.iter().find(whole) else {
                    anyhow::ensure!(off.is_empty(), "{} was mounted nowhere whole, only folders of it", device.display());
                    return Ok(());
                };
                mount(device, &first.point, &first.filesystem, &first.options())?;
                first
            }
        };
        for view in off.iter().filter(|m| !std::ptr::eq(*m, shown)) {
            let from = shown.point.join(view.root.strip_prefix("/").with_context(|| format!("the folder {} of a filesystem", view.root.display()))?);
            bind(&from, &view.point)?;
            let (flags, _) = super::split_options(&view.own);
            remount(&view.point, libc::MS_REMOUNT | libc::MS_BIND | flags as libc::c_ulong, "a view with its own flags")?;
        }
        Ok(())
    }

    /// Mount what shows at `target` again with the flags it has, writable
    /// or read-only. Going read-only writes all it holds out first.
    pub fn remount_writable(target: &Path, writable: bool) -> Result<()> {
        let st = super::statvfs(target).with_context(|| format!("look at the mount on {}", target.display()))?;
        let kept = [
            (libc::ST_NOSUID, libc::MS_NOSUID),
            (libc::ST_NODEV, libc::MS_NODEV),
            (libc::ST_NOEXEC, libc::MS_NOEXEC),
            (libc::ST_NOATIME, libc::MS_NOATIME),
            (libc::ST_NODIRATIME, libc::MS_NODIRATIME),
            (libc::ST_RELATIME, libc::MS_RELATIME),
        ];
        let mut flags = libc::MS_REMOUNT;
        for (has, keep) in kept {
            if st.f_flag & has != 0 {
                flags |= keep;
            }
        }
        if !writable {
            flags |= libc::MS_RDONLY;
        }
        let what = if writable { "writable" } else { "read-only" };
        remount(target, flags, what)
    }

    /// Mount `device` at `target` through `helper`, a program that reads the
    /// filesystem in user space, as Android's system mounts NTFS: the
    /// program opens `/dev/fuse` and hands the kernel the file of it that
    /// answers for the mount. It then keeps running to serve the mount, and
    /// the server it becomes outlives this call; what it says before that
    /// is the mount's answer, and a nonzero one is a refusal.
    pub fn mount_fuse(helper: &str, device: &Path, target: &Path, options: &[&str]) -> Result<()> {
        use std::process::{Command, Stdio};
        let asked = Command::new(helper)
            .arg("-o")
            .arg(options.join(","))
            .arg(device)
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("start {helper} for {} on {}", device.display(), target.display()))?;
        let out = asked.wait_with_output().with_context(|| format!("wait for {helper}"))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let last = said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
            let why = if last.is_empty() { "refused the mount".to_string() } else { last };
            bail!("{helper} {}: {why}", target.display());
        }
        Ok(())
    }

    /// Whether the mount at `target` is one a program in user space serves:
    /// the kernel's `fuse`, or `fuseblk` for a block device.
    pub fn is_fuse(target: &Path) -> Result<bool> {
        Ok(visible(target)?.is_some_and(|v| v.filesystem == "fuse" || v.filesystem == "fuseblk"))
    }

    /// What a mount at `target` reads from, when it is one a program in user
    /// space serves: the device the program was given, which the kernel's
    /// record of the mount keeps as its source. The program is not named
    /// there, so taking the mount away and making it again is up to whoever
    /// started it.
    pub fn fuse_source(target: &Path) -> Result<Option<PathBuf>> {
        if !is_fuse(target)? {
            return Ok(None);
        }
        let shown = mounts()?.into_iter().rev().find(|m| m.mount_point == target);
        Ok(shown.and_then(|m| m.mount_source).map(PathBuf::from))
    }

    /// What is visibly mounted at `path`, the last of any mounts stacked there.
    pub fn visible(path: &Path) -> Result<Option<Visible>> {
        let Some(m) = mounts()?.into_iter().rev().find(|m| m.mount_point == path) else {
            return Ok(None);
        };
        let (major, minor) = m.majmin.split_once(':').with_context(|| format!("device number {:?}", m.majmin))?;
        Ok(Some(Visible { device: (major.parse()?, minor.parse()?), filesystem: m.fs_type }))
    }

    fn remount(target: &Path, flags: libc::c_ulong, what: &str) -> Result<()> {
        if unsafe { libc::mount(null(), cstr(target)?.as_ptr(), null(), flags, null()) } != 0 {
            return Err(os_error()).with_context(|| format!("make {} {what}", target.display()));
        }
        Ok(())
    }

    fn move_mount(from: &Path, to: &Path) -> Result<()> {
        if unsafe { libc::mount(cstr(from)?.as_ptr(), cstr(to)?.as_ptr(), null(), libc::MS_MOVE, null()) } != 0 {
            return Err(os_error()).with_context(|| format!("move the mount on {} to {}", from.display(), to.display()));
        }
        Ok(())
    }

    #[derive(Default)]
    struct Parked {
        /// Original mount point and where it waits.
        moved: Vec<(PathBuf, PathBuf)>,
        /// Shared mounts made private for the moves.
        privatized: Vec<PathBuf>,
    }

    /// Move the mounts directly below `target` to the park. The kernel moves
    /// no mount whose parent is shared, so their parents and rootfs become
    /// private until `unpark`.
    fn park(target: &Path) -> Result<Parked> {
        let all = mounts()?;
        let below = |m: &MountInfo| m.mount_point.starts_with(target) && m.mount_point != target;
        let nested: HashSet<i32> = all.iter().filter(|m| below(m)).map(|m| m.mnt_id).collect();
        // `pid` is the parent mount's id.
        let top: Vec<&MountInfo> = all.iter().filter(|m| below(m) && !nested.contains(&m.pid)).collect();
        let mut parked = Parked::default();
        if top.is_empty() {
            return Ok(parked);
        }
        let rootfs = all.iter().rev().find(|m| m.mount_point == Path::new("/")).map(|m| m.mnt_id);
        let parents: HashSet<i32> = top.iter().map(|m| m.pid).chain(rootfs).collect();
        for m in all.iter().filter(|m| parents.contains(&m.mnt_id)) {
            if m.opt_fields.iter().any(|f| matches!(f, MountOptFields::Shared(_))) {
                remount(&m.mount_point, libc::MS_PRIVATE, "private")?;
                parked.privatized.push(m.mount_point.clone());
            }
        }
        for (i, m) in top.iter().enumerate() {
            let at = Path::new(PARK).join(i.to_string());
            fs::create_dir_all(&at).with_context(|| format!("create {}", at.display()))?;
            move_mount(&m.mount_point, &at)?;
            parked.moved.push((m.mount_point.clone(), at));
        }
        Ok(parked)
    }

    fn unpark(parked: Parked) -> Result<()> {
        for (home, at) in &parked.moved {
            move_mount(at, home)?;
            fs::remove_dir(at).with_context(|| format!("remove {}", at.display()))?;
        }
        if !parked.moved.is_empty() {
            fs::remove_dir(PARK).with_context(|| format!("remove {PARK}"))?;
        }
        for p in &parked.privatized {
            remount(p, libc::MS_SHARED, "shared")?;
        }
        Ok(())
    }

    /// Mount `device` read-only over `target` and keep the mounts below it on
    /// their paths: they move aside, `target` is covered, and they move back
    /// onto the same paths in the new filesystem.
    pub fn mount_ro_over(device: &Path, target: &Path) -> Result<&'static str> {
        let parked = park(target)?;
        let fs = match mount_ro(device, target) {
            Ok(fs) => fs,
            Err(e) => {
                unpark(parked).with_context(|| format!("after {e:#}"))?;
                return Err(e);
            }
        };
        if let Some((home, _)) = parked.moved.iter().find(|(home, _)| !home.is_dir()) {
            let home = home.clone();
            umount(target)?;
            unpark(parked)?;
            bail!("{} has no {} to keep the mount there", device.display(), home.display());
        }
        unpark(parked)?;
        Ok(fs)
    }

    /// Unmount `target` and keep the mounts below it on their paths.
    pub fn umount_over(target: &Path) -> Result<()> {
        under_parked(target, umount)
    }

    /// [`umount_detach`] `target` and keep the mounts below it on their
    /// paths.
    pub fn umount_detach_over(target: &Path) -> Result<()> {
        under_parked(target, umount_detach)
    }

    fn under_parked(target: &Path, unmount: fn(&Path) -> Result<()>) -> Result<()> {
        let mut parked = park(target)?;
        if let Err(e) = unmount(target) {
            unpark(parked).with_context(|| format!("after {e:#}"))?;
            return Err(e);
        }
        // The mount on `target` that park may have made private is gone.
        // What shows there now, if anything, is another mount, which park
        // left as it was.
        parked.privatized.retain(|p| p != target);
        // What shows at `target` now may lack a folder one of them was on,
        // as the recovery's own root lacks a phone partition's folders.
        for (home, _) in &parked.moved {
            fs::create_dir_all(home).with_context(|| format!("make {} to keep the mount there", home.display()))?;
        }
        unpark(parked)
    }

    /// The programs that hold each filesystem, keyed by the (major, minor)
    /// of its device: those with one of its files mapped or open, or one of
    /// its directories as their working or root directory, named by their
    /// executable. A filesystem a program holds does not unmount.
    pub fn holders() -> Result<HashMap<(u32, u32), BTreeSet<String>>> {
        let mut found: HashMap<(u32, u32), BTreeSet<String>> = HashMap::new();
        for h in held()? {
            for d in h.devices {
                found.entry(d).or_default().insert(h.name.clone());
            }
        }
        Ok(found)
    }

    /// The processes that hold the filesystem on `device`, as [`holders`]
    /// finds them: each one's id and the program it runs.
    pub fn holding(device: (u32, u32)) -> Result<Vec<(i32, String)>> {
        Ok(held()?.into_iter().filter(|h| h.devices.contains(&device)).map(|h| (h.pid, h.name)).collect())
    }

    /// A process and what it holds: the devices of the filesystems it has a
    /// file of mapped or open, or a directory of as its working or root
    /// directory.
    struct Held {
        pid: i32,
        /// The program it runs.
        name: String,
        devices: Vec<(u32, u32)>,
    }

    fn held() -> Result<Vec<Held>> {
        let mut out = Vec::new();
        for p in all_processes().context("list the processes")? {
            let Some(p) = present(p)? else { continue };
            // Kernel threads have no executable and hold no files.
            let Some(exe) = present(p.exe())? else { continue };
            let name = exe.file_name().with_context(|| format!("{} has no file name", exe.display()))?.to_string_lossy().into_owned();
            let proc_dir = Path::new("/proc").join(p.pid().to_string());
            let mut devices = Vec::new();
            if let Some(maps) = present(p.maps())? {
                let files = maps.into_iter().filter(|m| matches!(m.pathname, MMapPath::Path(_)));
                devices.extend(files.map(|m| (m.dev.0 as u32, m.dev.1 as u32)));
            }
            if let Some(fds) = present(p.fd())? {
                for fd in fds {
                    let Some(fd) = present(fd)? else { continue };
                    devices.extend(device_of(&proc_dir.join("fd").join(fd.fd.to_string()))?);
                }
            }
            for dir in ["cwd", "root"] {
                devices.extend(device_of(&proc_dir.join(dir))?);
            }
            out.push(Held { pid: p.pid(), name, devices });
        }
        Ok(out)
    }

    /// `None` for what went away while it was read: a process that ended,
    /// a file it closed.
    fn present<T>(read: ProcResult<T>) -> Result<Option<T>> {
        match read {
            Ok(v) => Ok(Some(v)),
            Err(ProcError::NotFound(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The device of the filesystem `path` is on, following it if it is a
    /// link; `None` when it went away.
    fn device_of(path: &Path) -> Result<Option<(u32, u32)>> {
        match fs::metadata(path) {
            Ok(m) => {
                let dev = m.dev() as libc::dev_t;
                Ok(Some((libc::major(dev) as u32, libc::minor(dev) as u32)))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("stat {}", path.display())),
        }
    }
}

#[cfg(not(target_os = "android"))]
mod sys {
    use super::{Kept, Visible};
    use anyhow::{bail, Result};
    use std::collections::{BTreeSet, HashMap};
    use std::path::Path;

    pub fn mount_ro(device: &Path, _target: &Path) -> Result<&'static str> {
        bail!("this host does not mount {}", device.display())
    }

    pub fn mount_ro_over(device: &Path, _target: &Path) -> Result<&'static str> {
        bail!("this host does not mount {}", device.display())
    }

    pub fn mount(device: &Path, _target: &Path, _filesystem: &str, _options: &[String]) -> Result<()> {
        bail!("this host does not mount {}", device.display())
    }

    pub fn bind(from: &Path, _to: &Path) -> Result<()> {
        bail!("this host does not mount {}", from.display())
    }

    pub fn umount(target: &Path) -> Result<()> {
        bail!("this host does not unmount {}", target.display())
    }

    pub fn umount_over(target: &Path) -> Result<()> {
        bail!("this host does not unmount {}", target.display())
    }

    pub fn umount_detach(target: &Path) -> Result<()> {
        bail!("this host does not unmount {}", target.display())
    }

    pub fn umount_detach_over(target: &Path) -> Result<()> {
        bail!("this host does not unmount {}", target.display())
    }

    pub fn is_mount_point(path: &Path) -> Result<bool> {
        bail!("this host has no mount table to look up {}", path.display())
    }

    pub fn loop_backed(_target: &Path) -> Result<bool> {
        Ok(false)
    }

    pub fn visible(path: &Path) -> Result<Option<Visible>> {
        bail!("this host has no mount table to look up {}", path.display())
    }

    pub fn points_of(_device: (u32, u32)) -> Result<Vec<std::path::PathBuf>> {
        bail!("this host has no mount table to look up")
    }

    pub fn mount_ids() -> Result<Vec<(i32, std::path::PathBuf)>> {
        bail!("this host has no mount table to look up")
    }

    pub fn remount_writable(target: &Path, _writable: bool) -> Result<()> {
        bail!("this host does not mount {}", target.display())
    }

    pub fn release(device: &Path) -> Result<Vec<Kept>> {
        bail!("this host has no mount table to look up {}", device.display())
    }

    pub fn restore(device: &Path, _kept: &[Kept]) -> Result<()> {
        bail!("this host does not mount {}", device.display())
    }

    pub fn holders() -> Result<HashMap<(u32, u32), BTreeSet<String>>> {
        bail!("this host does not look up which programs hold a filesystem")
    }

    pub fn holding(_device: (u32, u32)) -> Result<Vec<(i32, String)>> {
        bail!("this host does not look up which programs hold a filesystem")
    }
    pub fn mount_fuse(_helper: &str, _device: &Path, _target: &Path, _options: &[&str]) -> Result<()> {
        bail!("this host mounts nothing in user space")
    }

    pub fn is_fuse(_target: &Path) -> Result<bool> {
        Ok(false)
    }

    pub fn fuse_source(_target: &Path) -> Result<Option<std::path::PathBuf>> {
        Ok(None)
    }
}

pub use sys::{
    bind, fuse_source, holders, holding, is_fuse, is_mount_point, loop_backed, mount, mount_fuse, mount_ids,
    mount_ro, mount_ro_over, points_of, release, remount_writable, restore, umount, umount_detach,
    umount_detach_over, umount_over, visible,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_flags_are_taken_out_of_a_phones_mount_options() {
        let data: Vec<String> = "noatime,nosuid,nodev,discard,reserve_root=32768,resgid=1065,fsync_mode=nobarrier,inlinecrypt,gc_merge,atgc"
            .split(',')
            .map(str::to_string)
            .collect();
        let (flags, own) = split_options(&data);
        assert_eq!(flags, (1 << 10) | (1 << 1) | (1 << 2), "noatime, nosuid and nodev");
        assert_eq!(own, "discard,reserve_root=32768,resgid=1065,fsync_mode=nobarrier,inlinecrypt,gc_merge,atgc");
        let (flags, own) = split_options(&["ro".into(), "defaults".into(), String::new()]);
        assert_eq!((flags, own.as_str()), (1, ""), "read-only, and nothing for the filesystem");
    }

    #[test]
    fn a_mount_is_made_again_from_what_the_kernels_table_shows_of_it() {
        // The firmware partition of a Xiaomi 13 Ultra, as its recovery
        // mounts it.
        let shared = [
            ("ro", None),
            ("context", Some("u:object_r:firmware_file:s0")),
            ("uid", Some("1000")),
            ("gid", Some("1000")),
            ("fmask", Some("0337")),
            ("dmask", Some("0227")),
            ("codepage", Some("437")),
            ("iocharset", Some("iso8859-1")),
            ("shortname", Some("lower")),
            ("errors", Some("remount-ro")),
        ];
        let kept = Kept {
            point: "/vendor/firmware_mnt".into(),
            filesystem: "vfat".into(),
            root: "/".into(),
            own: option_words([("ro", None), ("relatime", None)]),
            shared: option_words(shared),
        };
        assert_eq!(kept.own, ["ro"], "the kernel keeps relative access times unasked");
        assert!(kept.read_only());
        let (flags, data) = split_options(&kept.options());
        assert_eq!(flags, 1, "read-only");
        assert_eq!(
            data,
            "codepage=437,context=u:object_r:firmware_file:s0,dmask=0227,errors=remount-ro,fmask=0337,gid=1000,iocharset=iso8859-1,shortname=lower,uid=1000"
        );
        // A writable filesystem whose labels the kernel reports.
        let data = Kept {
            point: "/data".into(),
            filesystem: "f2fs".into(),
            root: "/".into(),
            own: option_words([("rw", None), ("nosuid", None), ("nodev", None), ("noatime", None)]),
            shared: option_words([("rw", None), ("lazytime", None), ("seclabel", None), ("discard", None), ("reserve_root", Some("32768"))]),
        };
        assert!(!data.read_only());
        let (flags, own) = split_options(&data.options());
        assert_eq!(flags, (1 << 10) | (1 << 1) | (1 << 2) | (1 << 25), "noatime, nosuid, nodev and lazytime, writable");
        assert_eq!(own, "discard,reserve_root=32768");
    }

    /// Whether `point` shows a mount of the device numbered `device`.
    #[cfg(target_os = "android")]
    fn shows(point: &Path, device: (u32, u32)) -> bool {
        visible(point).unwrap().is_some_and(|v| v.device == device)
    }

    #[cfg(target_os = "android")]
    #[test]
    fn on_the_phone_a_device_comes_off_everywhere_it_is_mounted_and_goes_back_as_it_was() {
        let run = |program: &str, args: &[&str]| {
            let out = std::process::Command::new(program).args(args).output().unwrap();
            assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let at = std::env::temp_dir().join(format!("skyward-mounts-{}", std::process::id()));
        let (image, whole, view) = (at.join("image"), at.join("whole"), at.join("view"));
        for folder in [&whole, &view] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::File::create(&image).unwrap().set_len(64 << 20).unwrap();
        let device = std::path::PathBuf::from(run("/system/bin/losetup", &["-f", "--show", image.to_str().unwrap()]));
        crate::erase::make(&device, "ext4", &[], false).unwrap();
        let number = crate::devnum(&device).unwrap();
        mount(&device, &whole, "ext4", &["noatime".into(), "nosuid".into(), "errors=remount-ro".into()]).unwrap();
        std::fs::create_dir(whole.join("folder")).unwrap();
        std::fs::write(whole.join("folder/file"), b"kept").unwrap();
        // A view of one of its folders, read-only though the filesystem
        // is writable.
        bind(&whole.join("folder"), &view).unwrap();
        let at_view = std::ffi::CString::new(view.to_str().unwrap()).unwrap();
        let read_only = libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY;
        assert_eq!(unsafe { libc::mount(std::ptr::null(), at_view.as_ptr(), std::ptr::null(), read_only, std::ptr::null()) }, 0);
        assert!(std::fs::write(view.join("more"), b"x").is_err(), "the view is read-only");
        std::fs::write(whole.join("other"), b"x").unwrap();

        let kept = release(&device).unwrap();
        assert_eq!(kept.iter().map(|m| m.point.clone()).collect::<Vec<_>>(), [whole.clone(), view.clone()]);
        assert_eq!(kept[1].root, Path::new("/folder"));
        assert!(!kept[0].read_only() && kept[1].read_only());
        assert!(points_of(number).unwrap().is_empty(), "it is mounted nowhere");
        restore(&device, &kept).unwrap();
        assert!(shows(&whole, number) && shows(&view, number));
        assert_eq!(std::fs::read(view.join("file")).unwrap(), b"kept");
        assert!(std::fs::write(view.join("more"), b"x").is_err(), "the view is read-only again");
        std::fs::write(whole.join("more"), b"x").unwrap();

        // A program holding one of its files keeps it where it is, on every
        // mount point it had.
        let held = std::fs::File::open(whole.join("folder/file")).unwrap();
        let err = release(&device).unwrap_err();
        assert!(format!("{err:#}").contains("is held by"), "{err:#}");
        assert!(shows(&whole, number) && shows(&view, number), "nothing came off for good");
        drop(held);
        assert_eq!(release(&device).unwrap(), kept, "mounted again, it shows as it did");

        run("/system/bin/losetup", &["-d", device.to_str().unwrap()]);
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_filesystems_room_is_all_of_it_what_is_free_and_what_is_left_for_others() {
        let room = space(&std::env::temp_dir()).unwrap();
        assert!(room.total > 0);
        assert!(room.total >= room.free && room.free >= room.available, "{room:?}");
        assert_eq!(space(Path::new("/no/such/folder")).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(space(Path::new("/tmp/a\0b")).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
}
