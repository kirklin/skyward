use anyhow::{bail, Context, Result};
use cpio::{NewcBuilder, NewcReader};
use sha2::{Digest, Sha256};
use skyward_config::ramdisk as paths;
use std::ffi::{CString, OsStr};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime: u32,
    pub nlink: u32,
    pub dev: (u32, u32),
    pub rdev: (u32, u32),
    pub data: Vec<u8>,
}

const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;
const S_IFLNK: u32 = 0o120000;
const S_IFCHR: u32 = 0o020000;
const S_IFBLK: u32 = 0o060000;
const S_IFIFO: u32 = 0o010000;
const S_IFSOCK: u32 = 0o140000;

const LINK_MODE: u32 = 0o755;
const GZIP_MAGIC: &[u8] = &[0x1f, 0x8b];
const NEWC_MAGIC: &[u8] = b"070701";
const BUILD_VERSION: [&str; 3] = ["ro.build.version.release", "ro.build.version.security_patch", "ro.vendor.build.security_patch"];
const SKYWARD_PROPS: &[u8] = b"\nro.secure=0\nro.adb.secure=0\nro.debuggable=1\nro.ota.allow_downgrade=true\n";
const NOTHING_INIT_RECOVERY_ORIG: [u8; 24] = [
    0xa0, 0x07, 0x00, 0x36, 0x40, 0x00, 0x80, 0x52, 0xe1, 0x03, 0x1f, 0xaa,
    0x81, 0xe5, 0x01, 0x94, 0x20, 0x38, 0x00, 0x37, 0xa0, 0xc3, 0x00, 0xd1,
];
const NOTHING_INIT_RECOVERY_PATCH: [u8; 8] = [0x1f, 0x20, 0x03, 0xd5, 0x98, 0x01, 0x00, 0x14];
const NOTHING_INIT_RET_TRUE: [u8; 4] = [0x33, 0x00, 0x80, 0x52];
const NOTHING_INIT_SELINUX_ORIG: [u8; 12] = [
    0x1f, 0x04, 0x00, 0x71, 0x00, 0x01, 0x00, 0x54, 0x20, 0x00, 0x80, 0x52,
];
const NOTHING_INIT_SELINUX_PATCH: [u8; 12] = [
    0x1f, 0x00, 0x00, 0x71, 0x00, 0x01, 0x00, 0x54, 0x00, 0x00, 0x80, 0x52,
];

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.mode & S_IFMT == S_IFDIR
    }
}

pub struct Ramdisk {
    pub entries: Vec<Entry>,
}

impl Ramdisk {
    pub fn decode(compressed: &[u8]) -> Result<Self> {
        let mut cpio = Vec::new();
        if compressed.starts_with(GZIP_MAGIC) {
            flate2::read::MultiGzDecoder::new(compressed).read_to_end(&mut cpio).context("gzip decode")?;
        } else if compressed.starts_with(NEWC_MAGIC) {
            cpio.extend_from_slice(compressed);
        } else {
            lz4_flex::frame::FrameDecoder::new(compressed).read_to_end(&mut cpio).context("lz4 decode")?;
        }
        let mut entries = Vec::new();
        let mut rest = Cursor::new(cpio.as_slice());
        loop {
            let mut r = NewcReader::new(rest).context("cpio entry")?;
            if r.entry().is_trailer() {
                break;
            }
            let e = r.entry();
            let mut entry = Entry {
                name: e.name().to_string(),
                mode: e.mode(),
                uid: e.uid(),
                gid: e.gid(),
                mtime: e.mtime(),
                nlink: e.nlink(),
                dev: (e.dev_major(), e.dev_minor()),
                rdev: (e.rdev_major(), e.rdev_minor()),
                data: Vec::with_capacity(e.file_size() as usize),
            };
            r.read_to_end(&mut entry.data).with_context(|| format!("cpio data of {}", entry.name))?;
            entries.push(entry);
            rest = r.finish().context("cpio entry end")?;
        }
        Ok(Ramdisk { entries })
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let raw = self.archive()?;
        lz4_tool(&raw).or_else(|_| Ok(lz4_legacy(&raw)))
    }

    pub fn encode_gzip(&self) -> Result<Vec<u8>> {
        gzip_encode(&self.archive()?)
    }

    pub fn encode_matching(&self, original: &[u8]) -> Result<Vec<u8>> {
        if original.starts_with(GZIP_MAGIC) {
            self.encode_gzip()
        } else {
            self.encode()
        }
    }

    pub fn encode_in_process_matching(&self, original: &[u8]) -> Result<Vec<u8>> {
        if original.starts_with(GZIP_MAGIC) {
            self.encode_gzip()
        } else {
            Ok(lz4_legacy(&self.archive()?))
        }
    }

    pub fn archive(&self) -> Result<Vec<u8>> {
        let mut cpio = Vec::new();
        for (ino, e) in self.entries.iter().enumerate() {
            let size = u32::try_from(e.data.len()).with_context(|| format!("{} is too large", e.name))?;
            let mut w = NewcBuilder::new(&e.name)
                .ino(300_000 + ino as u32)
                .mode(e.mode)
                .uid(e.uid)
                .gid(e.gid)
                .mtime(e.mtime)
                .nlink(e.nlink)
                .dev_major(e.dev.0)
                .dev_minor(e.dev.1)
                .rdev_major(e.rdev.0)
                .rdev_minor(e.rdev.1)
                .write(&mut cpio, size);
            w.write_all(&e.data)?;
            w.finish()?;
        }
        cpio::newc::trailer(&mut cpio)?;
        Ok(cpio)
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn unpack(&self, root: &Path) -> Result<()> {
        for e in &self.entries {
            let path = root.join(&e.name);
            unpack(e, &path).with_context(|| format!("unpack {}", path.display()))?;
        }
        for e in self.entries.iter().filter(|e| e.is_dir()) {
            let path = root.join(&e.name);
            set_time(&path, e.mtime).with_context(|| format!("unpack {}", path.display()))?;
        }
        Ok(())
    }

    pub fn replace(&mut self, name: &str, data: Vec<u8>) -> Result<()> {
        match self.entries.iter_mut().find(|e| e.name == name) {
            Some(e) if e.mode & S_IFMT == S_IFREG => {
                e.data = data;
                Ok(())
            }
            Some(_) => bail!("{name} is not a regular file"),
            None => bail!("{name} is not in the ramdisk"),
        }
    }

    pub fn add(&mut self, name: &str, mode: u32, data: Vec<u8>) -> Result<()> {
        self.insert(name, S_IFREG | mode, data)
    }

    pub fn upsert(&mut self, name: &str, mode: u32, data: Vec<u8>) -> Result<()> {
        if self.find(name).is_some() {
            self.replace(name, data)
        } else {
            self.add(name, mode, data)
        }
    }

    pub fn link(&mut self, name: &str, target: &str) -> Result<()> {
        match self.entries.iter_mut().find(|e| e.name == name) {
            Some(e) if e.mode & S_IFMT == S_IFLNK => {
                e.data = target.as_bytes().to_vec();
                Ok(())
            }
            Some(_) => bail!("{name} is in the ramdisk and is not a link"),
            None => self.insert(name, S_IFLNK | LINK_MODE, target.as_bytes().to_vec()),
        }
    }

    pub fn prune_stock_recovery_assets(&mut self) {
        self.entries.retain(|e| {
            !e.name.starts_with("res/images")
                && e.name != "res"
                && e.name != "system/lib64/librecovery_ui.so"
                && e.name != "system/lib64/librecovery_ui_ext.so"
                && e.name != "system/lib64/librecovery_updater.so"
        });
    }

    pub fn fix_nothing_init_recovery(&mut self) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.name == "system/bin/init" && (e.mode & S_IFMT == S_IFREG)) {
            let buf = &mut entry.data;
            if let Some(pos) = buf.windows(NOTHING_INIT_RECOVERY_ORIG.len()).position(|w| w == NOTHING_INIT_RECOVERY_ORIG) {
                let target = pos + 0x674;
                if buf.get(target..target + 4) == Some(&NOTHING_INIT_RET_TRUE) {
                    buf[pos + 16..pos + 24].copy_from_slice(&NOTHING_INIT_RECOVERY_PATCH);
                }
            }
            if let Some(pos) = buf.windows(NOTHING_INIT_SELINUX_ORIG.len()).position(|w| w == NOTHING_INIT_SELINUX_ORIG) {
                buf[pos..pos + NOTHING_INIT_SELINUX_PATCH.len()].copy_from_slice(&NOTHING_INIT_SELINUX_PATCH);
            }
        }
    }

    pub fn transplant_skyward_from(&mut self, source: &Ramdisk) -> Result<()> {
        self.prune_stock_recovery_assets();
        self.fix_nothing_init_recovery();
        let recovery_bin = source
            .find(paths::RECOVERY)
            .with_context(|| format!("{} is missing from the source Skyward ramdisk", paths::RECOVERY))?
            .data
            .clone();
        self.entries.retain(|e| e.name != paths::RECOVERY || e.mode & S_IFMT == S_IFREG);
        self.upsert(paths::RECOVERY, 0o750, recovery_bin)?;
        let (_, recovery_name) = paths::RECOVERY.rsplit_once('/').expect("recovery path has a folder");
        for command in paths::COMMANDS {
            self.entries.retain(|e| e.name != command || e.mode & S_IFMT == S_IFLNK);
            self.link(command, recovery_name)?;
        }
        for (path, mode) in [
            (paths::SYSTEM_INIT, 0o755),
            (paths::CONFIG, 0o644),
            (paths::FONT, 0o644),
            (paths::MONO, 0o644),
            (paths::MONO_LICENSE, 0o644),
            (paths::TASK_PROFILES, 0o644),
            (paths::MTP_RC, 0o644),
        ] {
            if let Some(entry) = source.find(path) {
                let mut data = entry.data.clone();
                if path == paths::MTP_RC || path == paths::TASK_PROFILES || path == paths::CONFIG {
                    data.retain(|&b| b != b'\r');
                }
                self.upsert(path, mode, data)?;
            }
        }
        if let Some(prop_entry) = self.find(paths::PROP_DEFAULT) {
            let mut props = without_props(&prop_entry.data, &BUILD_VERSION);
            if !props.ends_with(SKYWARD_PROPS) {
                props.extend_from_slice(SKYWARD_PROPS);
            }
            self.replace(paths::PROP_DEFAULT, props)?;
        }
        Ok(())
    }

    pub fn skyward_digest(&self) -> Option<[u8; 32]> {
        self.find(paths::CONFIG)?;
        let mut hasher = Sha256::new();
        for path in [
            paths::RECOVERY,
            paths::CONFIG,
            paths::SYSTEM_INIT,
            paths::FONT,
            paths::MONO,
            paths::MONO_LICENSE,
            paths::MTP_RC,
            "system/bin/init",
        ] {
            if let Some(entry) = self.find(path) {
                hasher.update(path.as_bytes());
                hasher.update((entry.data.len() as u64).to_le_bytes());
                hasher.update(&entry.data);
            }
        }
        Some(hasher.finalize().into())
    }

    fn insert(&mut self, name: &str, mode: u32, data: Vec<u8>) -> Result<()> {
        if self.find(name).is_some() {
            bail!("{name} is already in the ramdisk");
        }
        let parts: Vec<&str> = name.split('/').collect();
        let mut parent = String::new();
        for part in &parts[..parts.len() - 1] {
            if !parent.is_empty() {
                parent.push('/');
            }
            parent.push_str(part);
            match self.find(&parent) {
                Some(e) if e.is_dir() => {}
                Some(_) => bail!("{parent} is not a directory"),
                None => self.entries.push(root_entry(&parent, S_IFDIR | 0o755, Vec::new())),
            }
        }
        self.entries.push(root_entry(name, mode, data));
        Ok(())
    }
}

fn without_props(props: &[u8], names: &[&str]) -> Vec<u8> {
    let mut out = Vec::with_capacity(props.len());
    for line in props.split_inclusive(|b| *b == b'\n') {
        let key = line.split(|b| *b == b'=').next().unwrap_or_default();
        if !names.iter().any(|n| n.as_bytes() == key) {
            out.extend_from_slice(line);
        }
    }
    out
}

fn root_entry(name: &str, mode: u32, data: Vec<u8>) -> Entry {
    let nlink = if mode & S_IFMT == S_IFDIR { 2 } else { 1 };
    Entry { name: name.to_string(), mode, uid: 0, gid: 0, mtime: 0, nlink, dev: (0, 0), rdev: (0, 0), data }
}

fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).context("a NUL in the path")
}

fn unpack(e: &Entry, path: &Path) -> Result<()> {
    let kind = e.mode & S_IFMT;
    let mode = e.mode & 0o7777;
    let kept = match fs::symlink_metadata(path) {
        Ok(there) if there.is_dir() && kind == S_IFDIR => true,
        Ok(there) if there.is_dir() => {
            fs::remove_dir(path).context("take away the folder there")?;
            false
        }
        Ok(_) => {
            fs::remove_file(path).context("take away what is there")?;
            false
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => return Err(err).context("look at what is there"),
    };
    match kind {
        S_IFDIR if kept => {}
        S_IFDIR => fs::DirBuilder::new().mode(mode).create(path).context("make the folder")?,
        S_IFREG => {
            let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(path).context("make the file")?;
            file.write_all(&e.data).context("write the file")?;
        }
        S_IFLNK => std::os::unix::fs::symlink(OsStr::from_bytes(&e.data), path).context("make the link")?,
        S_IFCHR | S_IFBLK | S_IFIFO | S_IFSOCK => {
            let dev = libc::makedev(e.rdev.0 as _, e.rdev.1 as _);
            if unsafe { libc::mknod(c_path(path)?.as_ptr(), e.mode as libc::mode_t, dev) } != 0 {
                return Err(std::io::Error::last_os_error()).context("make the node");
            }
        }
        _ => bail!("mode {:o} is no kind of file", e.mode),
    }
    std::os::unix::fs::lchown(path, Some(e.uid), Some(e.gid)).context("give it its owner")?;
    if kind != S_IFLNK {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).context("give it its mode")?;
    }
    if kind != S_IFDIR {
        set_time(path, e.mtime)?;
    }
    Ok(())
}

fn set_time(path: &Path, mtime: u32) -> Result<()> {
    let at = libc::timespec { tv_sec: mtime as libc::time_t, tv_nsec: 0 };
    let times = [at, at];
    if unsafe { libc::utimensat(libc::AT_FDCWD, c_path(path)?.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(std::io::Error::last_os_error()).context("give it its time");
    }
    Ok(())
}

const LZ4_LEGACY_MAGIC: u32 = 0x184C_2102;
const LZ4_LEGACY_BLOCK: usize = 8 << 20;

pub fn lz4_legacy(input: &[u8]) -> Vec<u8> {
    let mut out = LZ4_LEGACY_MAGIC.to_le_bytes().to_vec();
    for chunk in input.chunks(LZ4_LEGACY_BLOCK) {
        let block = lz4_flex::block::compress(chunk);
        let len = u32::try_from(block.len()).expect("8 MiB compresses to less than 4 GiB");
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&block);
    }
    out
}

pub fn gzip_encode(input: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(input).context("gzip compress")?;
    encoder.finish().context("gzip finish")
}

fn lz4_tool(input: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new("lz4")
        .args(["-l", "-12", "--favor-decSpeed", "-c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("run lz4 (install it, e.g. `brew install lz4`)")?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let input = input.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let out = child.wait_with_output().context("lz4")?;
    writer.join().expect("lz4 writer thread").context("feed lz4")?;
    if !out.status.success() {
        bail!("lz4 exited with {}", out.status);
    }
    Ok(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_metadata() {
        let mut rd = Ramdisk { entries: Vec::new() };
        rd.add("system/bin/recovery", 0o750, b"binary".to_vec()).unwrap();
        rd.entries.push(Entry {
            name: "dev/console".into(),
            mode: 0o020600,
            uid: 0,
            gid: 0,
            mtime: 0,
            nlink: 1,
            dev: (0, 0),
            rdev: (5, 1),
            data: Vec::new(),
        });
        let back = Ramdisk::decode(&rd.encode().unwrap()).unwrap();
        let names: Vec<&str> = back.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["system", "system/bin", "system/bin/recovery", "dev/console"]);
        let bin = back.find("system/bin/recovery").unwrap();
        assert_eq!((bin.mode, bin.data.as_slice()), (S_IFREG | 0o750, b"binary".as_slice()));
        assert_eq!(back.find("dev/console").unwrap().rdev, (5, 1));
        assert!(rd.add("system/bin/recovery", 0o644, Vec::new()).is_err());
    }

    #[test]
    fn gzip_round_trip_and_transplant_work() {
        let mut stock = Ramdisk { entries: Vec::new() };
        stock.add("init", 0o750, b"stock-init".to_vec()).unwrap();
        stock.add("first_stage_ramdisk/fstab.qcom", 0o644, b"stock-fstab".to_vec()).unwrap();
        stock.add("system/bin/recovery", 0o750, b"stock-recovery".to_vec()).unwrap();
        stock.add("prop.default", 0o644, b"ro.build.version.release=15\nro.product.device=spacewar\n".to_vec()).unwrap();
        let gz = stock.encode_gzip().unwrap();
        assert!(gz.starts_with(GZIP_MAGIC));

        let mut skyward = Ramdisk { entries: Vec::new() };
        skyward.add("system/bin/recovery", 0o750, b"skyward-recovery".to_vec()).unwrap();
        skyward.add("skyward/device.toml", 0o644, b"[device]\ncodename = \"spacewar\"\n".to_vec()).unwrap();
        skyward.add("skyward/system-init", 0o755, b"sysinit".to_vec()).unwrap();

        let mut decoded = Ramdisk::decode(&gz).unwrap();
        assert!(decoded.skyward_digest().is_none());
        decoded.transplant_skyward_from(&skyward).unwrap();
        let reencoded = decoded.encode_in_process_matching(&gz).unwrap();
        assert!(reencoded.starts_with(GZIP_MAGIC));

        let final_rd = Ramdisk::decode(&reencoded).unwrap();
        assert_eq!(final_rd.find("init").unwrap().data, b"stock-init");
        assert_eq!(final_rd.find("first_stage_ramdisk/fstab.qcom").unwrap().data, b"stock-fstab");
        assert_eq!(final_rd.find("system/bin/recovery").unwrap().data, b"skyward-recovery");
        assert_eq!(final_rd.find("skyward/device.toml").unwrap().data, b"[device]\ncodename = \"spacewar\"\n");
        assert!(final_rd.skyward_digest().is_some());
    }

    fn unpacked_by_the_tool(packed: &[u8]) -> Vec<u8> {
        let mut child = Command::new("lz4").args(["-d", "-c"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let input = packed.to_vec();
        let writer = std::thread::spawn(move || stdin.write_all(&input));
        let out = child.wait_with_output().unwrap();
        writer.join().unwrap().unwrap();
        assert!(out.status.success(), "lz4 -d exited with {}", out.status);
        out.stdout
    }

    #[test]
    fn a_legacy_stream_starts_with_its_magic_and_unpacks_whole() {
        let input: Vec<u8> = (0..20u32 << 20).map(|i| if i % 3 == 0 { (i / 7) as u8 } else { 0x5a }).collect();
        let packed = lz4_legacy(&input);
        assert_eq!(packed[..4], [0x02, 0x21, 0x4c, 0x18]);
        assert!(packed.len() < input.len());
        assert_eq!(unpacked_by_the_tool(&packed), input, "the reference tool reads it");
        let mut back = Vec::new();
        lz4_flex::frame::FrameDecoder::new(packed.as_slice()).read_to_end(&mut back).unwrap();
        assert_eq!(back, input);
    }

    #[test]
    fn a_stream_after_the_vendor_ramdisk_is_read_on_into() {
        let mut vendor = Ramdisk { entries: Vec::new() };
        vendor.add("lib/modules/ufs_qcom.ko", 0o644, b"module".to_vec()).unwrap();
        let mut ours = Ramdisk { entries: Vec::new() };
        ours.add("init", 0o750, b"program".to_vec()).unwrap();
        let joined = [vendor.encode().unwrap(), lz4_legacy(&ours.archive().unwrap())].concat();
        assert_eq!(unpacked_by_the_tool(&joined), [vendor.archive().unwrap(), ours.archive().unwrap()].concat(), "both archives, one after the other");
    }

    #[test]
    fn a_link_is_kept_as_a_link_to_its_target() {
        let mut rd = Ramdisk { entries: Vec::new() };
        rd.add("system/bin/recovery", 0o750, b"binary".to_vec()).unwrap();
        rd.link("system/bin/zstd", "recovery").unwrap();
        rd.link("sbin/sh", "/system/bin/sh").unwrap();
        let back = Ramdisk::decode(&rd.encode().unwrap()).unwrap();
        let zstd = back.find("system/bin/zstd").unwrap();
        assert_eq!((zstd.mode, zstd.data.as_slice()), (S_IFLNK | LINK_MODE, b"recovery".as_slice()));
        assert_eq!((zstd.uid, zstd.gid, zstd.nlink), (0, 0, 1));
        assert!(back.find("sbin").is_some_and(Entry::is_dir), "a missing folder is made");
        assert!(rd.link("system/bin/recovery", "zstd").is_err(), "a file is no link to point anew");
        assert!(rd.link("system/bin/recovery/7za", "recovery").is_err(), "a file holds no links");
    }

    fn mine(name: &str, mode: u32, data: &[u8]) -> Entry {
        let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
        Entry { name: name.into(), mode, uid, gid, mtime: 1_500_000_000, nlink: 1, dev: (0, 0), rdev: (0, 0), data: data.to_vec() }
    }

    #[test]
    fn unpacking_over_an_archive_unpacked_before_follows_the_kernel() {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("init"), b"old program").unwrap();
        fs::create_dir(root.join("skyward")).unwrap();
        fs::write(root.join("skyward/system.toml"), b"id = \"test\"").unwrap();
        fs::DirBuilder::new().mode(0o700).create(root.join("dev")).unwrap();
        fs::write(root.join("etc"), b"a file").unwrap();
        std::os::unix::fs::symlink("nowhere", root.join("bin")).unwrap();
        let rd = Ramdisk {
            entries: vec![
                mine("init", S_IFLNK | 0o750, b"/system/bin/init"),
                mine("dev", S_IFDIR | 0o755, b""),
                mine("etc", S_IFLNK | 0o644, b"/system/etc"),
                mine("bin", S_IFDIR | 0o751, b""),
                mine("skyward", S_IFDIR | 0o750, b""),
                mine("system", S_IFDIR | 0o755, b""),
                mine("system/bin", S_IFDIR | 0o755, b""),
                mine("system/bin/init", S_IFREG | 0o750, b"new program"),
                mine("system/bin/pipe", S_IFIFO | 0o600, b""),
            ],
        };
        rd.unpack(root).unwrap();
        let meta = |name: &str| fs::symlink_metadata(root.join(name)).unwrap();
        assert_eq!(fs::read_link(root.join("init")).unwrap(), Path::new("/system/bin/init"), "a link in the file's place");
        assert_eq!(fs::read(root.join("skyward/system.toml")).unwrap(), b"id = \"test\"", "what the archive leaves out stays");
        assert_eq!(meta("dev").permissions().mode() & 0o7777, 0o755, "a folder there stays, with the archive's mode");
        assert_eq!(fs::read_link(root.join("etc")).unwrap(), Path::new("/system/etc"), "a link in the file's place");
        assert!(meta("bin").is_dir(), "a folder in the link's place");
        assert_eq!(meta("bin").permissions().mode() & 0o7777, 0o751);
        assert_eq!(fs::read(root.join("system/bin/init")).unwrap(), b"new program");
        assert_eq!(meta("system/bin/init").permissions().mode() & 0o7777, 0o750);
        assert!(meta("system/bin/pipe").file_type().is_fifo());
        for e in &rd.entries {
            let m = meta(&e.name);
            assert_eq!(m.mtime(), 1_500_000_000, "{} has the archive's time", e.name);
            assert_eq!((m.uid(), m.gid()), (e.uid, e.gid), "{} has the archive's owner", e.name);
        }
    }

    #[test]
    fn a_folder_with_files_in_it_keeps_its_place() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("lib")).unwrap();
        fs::write(dir.path().join("lib/modules.load"), b"").unwrap();
        let rd = Ramdisk { entries: vec![mine("lib", S_IFREG | 0o644, b"a file")] };
        assert!(rd.unpack(dir.path()).is_err());
        assert!(dir.path().join("lib/modules.load").exists());
    }

    #[test]
    fn a_link_already_there_is_pointed_anew_keeping_the_rest_of_its_entry() {
        let mut rd = Ramdisk { entries: Vec::new() };
        rd.add("system/bin/ziptool", 0o755, b"binary".to_vec()).unwrap();
        rd.entries.push(Entry {
            name: "system/bin/unzip".into(),
            mode: S_IFLNK | 0o755,
            uid: 0,
            gid: 2000,
            mtime: 0,
            nlink: 1,
            dev: (0, 0),
            rdev: (0, 0),
            data: b"ziptool".to_vec(),
        });
        let count = rd.entries.len();
        rd.link("system/bin/unzip", "recovery").unwrap();
        let back = Ramdisk::decode(&rd.encode().unwrap()).unwrap();
        let unzip = back.find("system/bin/unzip").unwrap();
        assert_eq!((unzip.data.as_slice(), unzip.mode, unzip.gid), (b"recovery".as_slice(), S_IFLNK | 0o755, 2000));
        assert_eq!(back.entries.len(), count, "no second entry of the name");
        assert!(back.find("system/bin/ziptool").is_some(), "what it pointed to stays");
    }

    #[test]
    fn transplant_replaces_regular_command_files_with_links() {
        let mut source = Ramdisk { entries: Vec::new() };
        source.add(paths::RECOVERY, 0o750, b"skyward".to_vec()).unwrap();
        source.add(paths::CONFIG, 0o644, b"codename = \"spacewar\"\n".to_vec()).unwrap();
        let mut target = Ramdisk { entries: Vec::new() };
        target.add("system/bin/avbctl", 0o755, b"regular-binary".to_vec()).unwrap();
        target.transplant_skyward_from(&source).unwrap();
        let avbctl = target.find("system/bin/avbctl").unwrap();
        assert_eq!(avbctl.mode & S_IFMT, S_IFLNK);
        assert_eq!(avbctl.data.as_slice(), b"recovery");
    }
}
