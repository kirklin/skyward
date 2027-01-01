//! Making a block device out of part of a file, which is how the bundles a
//! phone keeps its shared libraries in are opened, and telling which files
//! are open that way.

use anyhow::{Context, Result};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

#[cfg(target_os = "android")]
pub use android::*;

/// Where the kernel lists the block devices.
const BLOCKS: &str = "/sys/block";

/// A loop device that has a file, which it keeps open: the filesystem the
/// file lies on does not unmount until the device lets go of it, whether or
/// not anything is read through the device.
#[derive(Debug, PartialEq, Eq)]
pub struct Opened {
    /// The (major, minor) of the device.
    pub device: (u32, u32),
    /// The file, by the path it shows at now.
    pub file: PathBuf,
}

/// Every loop device that has a file.
pub fn opened() -> Result<Vec<Opened>> {
    opened_in(Path::new(BLOCKS))
}

fn opened_in(blocks: &Path) -> Result<Vec<Opened>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(blocks).with_context(|| format!("read {}", blocks.display()))? {
        let entry = entry.with_context(|| format!("read {}", blocks.display()))?;
        if !entry.file_name().to_string_lossy().starts_with("loop") {
            continue;
        }
        // The kernel makes most of its loop devices ahead of any use, and
        // tells of a file only while a device has one.
        let told = entry.path().join("loop/backing_file");
        let mut file = match fs::read(&told) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("read {}", told.display())),
        };
        if file.last() == Some(&b'\n') {
            file.pop();
        }
        if file.is_empty() {
            continue;
        }
        // The number is not the one in the device's name: room is left
        // between two devices for the partitions on each.
        let numbered = entry.path().join("dev");
        let number = fs::read_to_string(&numbered).with_context(|| format!("read {}", numbered.display()))?;
        let (major, minor) = number.trim().split_once(':').with_context(|| format!("device number {number:?}"))?;
        found.push(Opened { device: (major.parse()?, minor.parse()?), file: PathBuf::from(OsString::from_vec(file)) });
    }
    Ok(found)
}

#[cfg(target_os = "android")]
mod android {
    use anyhow::{Context, Result};
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::path::{Path, PathBuf};

    const CONTROL: &str = "/dev/loop-control";

    const GET_FREE: u32 = 0x4C82;
    const CONFIGURE: u32 = 0x4C0A;

    /// The device only ever reads. It stays pointed at the file until the
    /// recovery ends, which is as long as anything mounted from it lasts.
    const READ_ONLY: u32 = 1;

    /// Every field is a plain number or a run of bytes, so the request is
    /// made by zeroing it and filling in what matters.
    #[repr(C)]
    struct Info {
        device: u64,
        inode: u64,
        rdevice: u64,
        offset: u64,
        size_limit: u64,
        number: u32,
        encrypt_type: u32,
        encrypt_key_size: u32,
        flags: u32,
        file_name: [u8; 64],
        crypt_name: [u8; 64],
        encrypt_key: [u8; 32],
        init: [u64; 2],
    }

    #[repr(C)]
    struct Config {
        fd: u32,
        block_size: u32,
        info: Info,
        reserved: [u64; 8],
    }

    /// Open `file` from `offset` for `length` bytes as a block device, and
    /// give its path. The device goes away once whatever is mounted from it
    /// is unmounted.
    pub fn attach(file: &Path, offset: u64, length: u64) -> Result<PathBuf> {
        let backing = File::open(file).with_context(|| format!("open {}", file.display()))?;
        let control = File::open(CONTROL).with_context(|| format!("open {CONTROL}"))?;
        let number = unsafe { libc::ioctl(control.as_raw_fd(), GET_FREE as libc::Ioctl) };
        if number < 0 {
            return Err(std::io::Error::last_os_error()).context("ask for a free loop device");
        }
        let path = free_device(number as u32)?;
        let device = File::options()
            .read(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("open {}", path.display()))?;
        let mut config: Config = unsafe { std::mem::zeroed() };
        config.fd = backing.as_raw_fd() as u32;
        config.info.offset = offset;
        config.info.size_limit = length;
        config.info.flags = READ_ONLY;
        if unsafe { libc::ioctl(device.as_raw_fd(), CONFIGURE as libc::Ioctl, &mut config) } < 0 {
            return Err(std::io::Error::last_os_error()).with_context(|| format!("point {} at {}", path.display(), file.display()));
        }
        Ok(path)
    }

    /// Where the kernel put the loop device it just handed out: Android
    /// keeps its block devices in their own directory.
    fn free_device(number: u32) -> Result<PathBuf> {
        for dir in ["/dev/block", "/dev"] {
            let path = Path::new(dir).join(format!("loop{number}"));
            if path.exists() {
                return Ok(path);
            }
        }
        anyhow::bail!("the kernel handed out loop device {number}, which is in neither /dev/block nor /dev")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block device as the kernel lists it, and the file it says a loop
    /// device has, where it has one.
    fn device(blocks: &Path, name: &str, number: &str, file: Option<&str>) {
        let at = blocks.join(name);
        fs::create_dir_all(&at).unwrap();
        fs::write(at.join("dev"), number).unwrap();
        if let Some(file) = file {
            fs::create_dir(at.join("loop")).unwrap();
            fs::write(at.join("loop/backing_file"), file).unwrap();
        }
    }

    #[test]
    fn a_loop_device_is_told_of_with_its_own_number_while_it_has_a_file() {
        let blocks = std::env::temp_dir().join(format!("skyward-loops-{}", std::process::id()));
        let _ = fs::remove_dir_all(&blocks);
        device(&blocks, "loop0", "7:0\n", None);
        device(&blocks, "loop1", "7:8\n", Some(""));
        device(&blocks, "loop4", "7:32\n", Some("/mnt/system_ext/apex/com.android.vndk.v34.apex\n"));
        device(&blocks, "dm-3", "254:3\n", None);
        let found = opened_in(&blocks).unwrap();
        assert_eq!(found, [Opened { device: (7, 32), file: "/mnt/system_ext/apex/com.android.vndk.v34.apex".into() }]);
        fs::remove_dir_all(&blocks).unwrap();
    }
}
