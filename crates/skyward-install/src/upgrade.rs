//! A newer build of Skyward, as its release zips it: the image in the zip,
//! checked to be Skyward for this phone, and the recovery partitions it
//! goes into, those of the slot that starts next and of any other slot
//! that holds Skyward.

use crate::image;
use anyhow::{ensure, Context, Result};
use skyward_bootimg::BootImage;
use skyward_vab::Slot;
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

const PARTITION: &str = "recovery";
const BOOT_PARTITION: &str = "boot";

fn target_partition(dir: &Path) -> (&'static str, bool) {
    if image::device(dir, PARTITION, Slot::A).exists() {
        (PARTITION, false)
    } else {
        (BOOT_PARTITION, true)
    }
}

/// The image the zip at `path` holds, its only entry, read whole.
pub fn unzip(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).with_context(|| format!("read {} as a zip", path.display()))?;
    ensure!(zip.len() == 1, "{} holds {} entries, and a release's zip holds its image alone", path.display(), zip.len());
    let mut entry = zip.by_index(0).context("open the image in the zip")?;
    ensure!(entry.name().ends_with(".img"), "the zip holds {}, which is not an image", entry.name());
    let mut image = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut image).context("unzip the image")?;
    Ok(image)
}

/// The phone the Skyward in `image` is packed for, by its codename; none
/// where the image is no Skyward recovery.
pub fn made_for<R: Read + Seek>(image: &mut R) -> Result<Option<String>> {
    let Some(config) = image::device_config(image).context("look into the image")? else { return Ok(None) };
    let config = std::str::from_utf8(&config).context("the image's device configuration is not text")?;
    skyward_config::codename(config).context("read the image's device configuration").map(Some)
}

/// Check that `image` is Skyward, packed for the phone `codename` names.
pub fn check(image: &[u8], codename: &str) -> Result<()> {
    let named = made_for(&mut Cursor::new(image))?.context("the image is not Skyward")?;
    ensure!(named == codename, "the image is Skyward for {named}, not for {codename}");
    Ok(())
}

/// The slots whose recovery partition, among the links in `dir`, the newer
/// build goes into, slot A first: `next`, the slot that starts next, and
/// any other whose partition holds Skyward now, any build of it.
pub fn slots(dir: &Path, next: Slot) -> Result<Vec<Slot>> {
    let (part, _) = target_partition(dir);
    let mut slots = Vec::new();
    for slot in [Slot::A, Slot::B] {
        let path = image::device(dir, part, slot);
        let mut file = File::open(&path).with_context(|| format!("open {}", path.display()))?;
        image::drop_cache(&file).with_context(|| format!("drop the cached pages of {}", path.display()))?;
        if slot == next || image::is_skyward(&mut file).with_context(|| format!("look into {}", path.display()))? {
            slots.push(slot);
        }
    }
    Ok(slots)
}

/// Write `image` into the recovery partitions of `slots`, among the links
/// in `dir`, and read each back; `progress` hears the bytes so far, of all.
pub fn write(dir: &Path, image: &[u8], slots: &[Slot], progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let (part, in_boot) = target_partition(dir);
    if !in_boot {
        let devices: Vec<PathBuf> = slots.iter().map(|&slot| image::device(dir, part, slot)).collect();
        return image::flash(&mut Cursor::new(image), image.len() as u64, &devices, progress);
    }
    let count = slots.len() as u64;
    for (idx, &slot) in slots.iter().enumerate() {
        let dev = image::device(dir, BOOT_PARTITION, slot);
        let mut file = File::open(&dev).with_context(|| format!("open {}", dev.display()))?;
        image::drop_cache(&file).with_context(|| format!("drop the cached pages of {}", dev.display()))?;
        let mut target_bytes = Vec::new();
        file.read_to_end(&mut target_bytes).with_context(|| format!("read {}", dev.display()))?;
        let patched = BootImage::patch_skyward_from(&target_bytes, image)
            .with_context(|| format!("patch Skyward into {}", dev.display()))?;
        let len = patched.len() as u64;
        let step = idx as u64;
        {
            use std::os::unix::fs::FileTypeExt;
            const BLKROSET: u64 = 0x125d;
            if file.metadata().with_context(|| format!("stat {}", dev.display()))?.file_type().is_block_device() {
                let mut writable: libc::c_int = 0;
                if unsafe { libc::ioctl(file.as_raw_fd(), BLKROSET as _, &mut writable) } != 0 {
                    return Err(std::io::Error::last_os_error()).with_context(|| format!("let {} be written", dev.display()));
                }
            }
        }
        image::flash(&mut Cursor::new(&patched), len, std::slice::from_ref(&dev), &mut |done, total| {
            progress(step * total + done, count * total);
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::samples::{recovery, skyward_for};
    use std::io::Write;

    /// A zip of `entries`, each a name and what it holds.
    fn zipped(entries: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        file
    }

    #[test]
    fn the_image_in_a_releases_zip_is_taken_whole() {
        let image = skyward_for("ishtar");
        let zip = zipped(&[("skyward-v0.1.4-ishtar-OS3.0.308.0.WMACNXM.img", &image)]);
        assert_eq!(unzip(zip.path()).unwrap(), image);
        let two = zipped(&[("a.img", &image), ("b.img", &image)]);
        assert!(unzip(two.path()).is_err(), "a zip with more than the image");
        let other = zipped(&[("notes.txt", b"not an image")]);
        assert!(unzip(other.path()).is_err());
        let unzipped = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(unzipped.path(), &image).unwrap();
        assert!(unzip(unzipped.path()).is_err(), "an image that is not zipped");
    }

    #[test]
    fn only_skyward_for_this_phone_goes_in() {
        assert!(check(&skyward_for("ishtar"), "ishtar").is_ok());
        let e = check(&skyward_for("nezha"), "ishtar").unwrap_err();
        assert_eq!(e.to_string(), "the image is Skyward for nezha, not for ishtar");
        assert_eq!(check(&recovery(false), "ishtar").unwrap_err().to_string(), "the image is not Skyward");
        assert!(check(&recovery(true), "ishtar").is_err(), "a device configuration that names no phone");
    }

    /// Recovery partitions of `size` bytes holding `a` and `b`.
    fn partitions(a: &[u8], b: &[u8], size: usize) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, image) in [("recovery_a", a), ("recovery_b", b)] {
            let mut bytes = image.to_vec();
            bytes.resize(size, 0);
            std::fs::write(dir.path().join(name), bytes).unwrap();
        }
        dir
    }

    #[test]
    fn the_build_goes_where_the_phone_starts_next_and_where_skyward_is() {
        let (skyward, stock) = (skyward_for("ishtar"), recovery(false));
        let size = skyward.len().max(stock.len()) + 4096;
        assert_eq!(slots(partitions(&skyward, &stock, size).path(), Slot::A).unwrap(), [Slot::A]);
        assert_eq!(slots(partitions(&skyward, &skyward, size).path(), Slot::A).unwrap(), [Slot::A, Slot::B], "an older build in the other slot");
        assert_eq!(slots(partitions(&stock, &skyward, size).path(), Slot::A).unwrap(), [Slot::A, Slot::B], "Skyward started without being flashed");
        assert_eq!(slots(partitions(&stock, &stock, size).path(), Slot::B).unwrap(), [Slot::B]);
    }

    #[test]
    fn the_build_is_written_and_read_back() {
        let (older, newer, stock) = (recovery(true), skyward_for("ishtar"), recovery(false));
        let size = older.len().max(newer.len()) + 4096;
        let dir = partitions(&older, &stock, size);
        let mut told = Vec::new();
        write(dir.path(), &newer, &[Slot::A], &mut |done, total| told.push((done, total))).unwrap();
        let total = 2 * newer.len() as u64;
        assert_eq!(told.last(), Some(&(total, total)), "written and read back");
        assert_eq!(&std::fs::read(dir.path().join("recovery_a")).unwrap()[..newer.len()], &newer[..]);
        assert_eq!(&std::fs::read(dir.path().join("recovery_b")).unwrap()[..stock.len()], &stock[..], "the other slot left alone");
    }
}
