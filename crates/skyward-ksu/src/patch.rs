//! The patch itself: what `ksud boot-patch` does to the ramdisk of a boot
//! image, which is three things, and what undoes it.
//!
//! The image it is made in is the whole partition, not the image alone: the
//! ramdisk grows by the size of the program that loads the module and of the
//! module, which pushes the vbmeta image and the footer after them along, and
//! the footer names where they went. [`skyward_vab::avb::refoot`] lays it out
//! again.

use anyhow::{ensure, Context, Result};
use skyward_bootimg::{lz4_legacy, BootImage, Entry, Ramdisk};

/// The name `init` has in the ramdisk, and the one the patch leaves it
/// under for the program that stands in for it to start.
const INIT: &str = "init";
const REAL: &str = "init.real";

/// The module's name in the ramdisk, which the program that stands in for
/// `init` loads it by.
const MODULE: &str = "kernelsu.ko";

/// The file beside them that says the module came with the ramdisk and is
/// not to be looked for in the data partition, and what it says.
const CONFIG: &str = "ksu_config";
const BUNDLED: &[u8] = b"bundled=1";

/// The mode of a regular file its owner may run, which the two the patch
/// adds are, and of one it may not, which the file that says where the
/// module is has.
const RUNNABLE: u32 = 0o100_755;
const READABLE: u32 = 0o100_644;

/// Whether `image` carries the patch: its ramdisk holds `init.real`, which
/// only the patch leaves there, and the module beside it.
pub fn patched(image: &[u8]) -> Result<bool> {
    let rd = Ramdisk::decode(&BootImage::parse(image).context("read the boot image")?.ramdisk)?;
    Ok(rd.find(REAL).is_some() && rd.find(MODULE).is_some())
}

/// The module `image` carries, where the patch is in it: the bytes that were
/// put beside `init.real`, which tell which implementation of the patch made
/// it, since each carries a module of its own.
pub fn module_in(image: &[u8]) -> Result<Option<Vec<u8>>> {
    let rd = Ramdisk::decode(&BootImage::parse(image).context("read the boot image")?.ramdisk)?;
    Ok(rd.find(MODULE).map(|entry| entry.data.clone()))
}

/// `image`, the whole partition, with the patch in it: `init` renamed to
/// `init.real`, `ksuinit` in its place as `init`, and `module` beside them
/// as `kernelsu.ko`, which the `init` that stands in loads before it starts
/// `init.real`, with the file beside them that says the module came with the
/// ramdisk.
///
/// The ramdisk is packed again with the framing the kernel reads, in
/// process, since the phone has no `lz4` to run.
pub fn patch(image: &[u8], ksuinit: &[u8], module: &[u8]) -> Result<Vec<u8>> {
    let mut boot = BootImage::parse(image).context("read the boot image")?;
    let mut rd = Ramdisk::decode(&boot.ramdisk).context("read the ramdisk")?;
    ensure!(rd.find(REAL).is_none(), "the ramdisk is patched already: it holds {REAL}");
    let at = rd.entries.iter().position(|e| e.name == INIT).context("the ramdisk holds no init to stand in for")?;
    let was = rd.entries[at].clone();
    let mut real = was.clone();
    real.name = REAL.to_string();
    // The four take the place of `init`, in the order ksud puts them in, so
    // that a ramdisk packed again here and one packed there read alike.
    let mut entries = Vec::with_capacity(rd.entries.len() + 3);
    entries.extend_from_slice(&rd.entries[..at]);
    entries.push(added(INIT, RUNNABLE, ksuinit, was.mtime));
    entries.push(real);
    entries.push(added(MODULE, RUNNABLE, module, was.mtime));
    entries.push(added(CONFIG, READABLE, BUNDLED, was.mtime));
    entries.extend_from_slice(&rd.entries[at + 1..]);
    rd.entries = entries;
    boot.ramdisk = lz4_legacy(&rd.archive()?);
    skyward_vab::avb::refoot(image, &boot.to_bytes()?)
}

/// `image`, the whole partition, with the patch taken out again: `init.real`
/// back as `init`, and the `init` that stood in, the module and the file that
/// says where it is gone, which leaves the ramdisk the one the stock image
/// had.
pub fn unpatch(image: &[u8]) -> Result<Vec<u8>> {
    let mut boot = BootImage::parse(image).context("read the boot image")?;
    let mut rd = Ramdisk::decode(&boot.ramdisk).context("read the ramdisk")?;
    let at = rd.entries.iter().position(|e| e.name == REAL).context("the ramdisk is not patched: it holds no {REAL}")?;
    let init = rd.entries.iter().position(|e| e.name == INIT).context("the ramdisk holds {REAL} without an {INIT} standing in")?;
    ensure!(init < at, "{INIT} stands after {REAL}, so the patch was not made here");
    let mut back = rd.entries[at].clone();
    back.name = INIT.to_string();
    rd.entries[init] = back;
    rd.entries.remove(at);
    rd.entries.retain(|e| e.name != MODULE && e.name != CONFIG);
    boot.ramdisk = lz4_legacy(&rd.archive()?);
    skyward_vab::avb::refoot(image, &boot.to_bytes()?)
}

/// A root-owned regular file as the patch adds it, of mode `mode`, made at
/// the time the ramdisk's own files were.
fn added(name: &str, mode: u32, data: &[u8], mtime: u32) -> Entry {
    Entry { name: name.to_string(), mode, uid: 0, gid: 0, mtime, nlink: 1, dev: (0, 0), rdev: (0, 0), data: data.to_vec() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size of the partition the images are made in, 1 MiB, which is
    /// room enough for the ramdisks here.
    const SIZE: usize = 1 << 20;
    /// The length of the vbmeta image a footer names, which nothing here
    /// reads.
    const VBMETA: usize = 832;

    fn entry(name: &str, mode: u32, data: &[u8]) -> Entry {
        Entry { name: name.to_string(), mode, uid: 0, gid: 0, mtime: 0, nlink: 1, dev: (0, 0), rdev: (0, 0), data: data.to_vec() }
    }

    /// A ramdisk as an `init_boot` partition carries one: a folder, the
    /// `init` the kernel starts, and another folder.
    fn stock() -> Ramdisk {
        Ramdisk {
            entries: vec![
                entry("debug_ramdisk", 0o040_755, b""),
                entry(INIT, 0o100_750, b"the stock init, 2812384 bytes of it"),
                entry("system", 0o040_755, b""),
            ],
        }
    }

    /// A `SIZE`-byte partition holding a version 4 boot image whose ramdisk
    /// is `rd`, with the vbmeta image and the footer avbtool leaves after
    /// it.
    fn partition(rd: &Ramdisk) -> Vec<u8> {
        let ramdisk = lz4_legacy(&rd.archive().unwrap());
        let mut out = vec![0u8; 1584];
        out[..8].copy_from_slice(b"ANDROID!");
        out[12..16].copy_from_slice(&u32::try_from(ramdisk.len()).unwrap().to_le_bytes());
        out[20..24].copy_from_slice(&1584u32.to_le_bytes());
        out[40..44].copy_from_slice(&4u32.to_le_bytes());
        out.resize(4096, 0);
        out.extend_from_slice(&ramdisk);
        out.resize(out.len().next_multiple_of(4096), 0);
        let image = out.len() as u64;
        out.extend_from_slice(&[0x5a; VBMETA]);
        out.resize(SIZE - 64, 0);
        let mut footer = b"AVBf".to_vec();
        footer.extend_from_slice(&1u32.to_be_bytes());
        footer.extend_from_slice(&0u32.to_be_bytes());
        for n in [image, image, VBMETA as u64] {
            footer.extend_from_slice(&n.to_be_bytes());
        }
        footer.resize(64, 0);
        out.extend_from_slice(&footer);
        out
    }

    /// The entries of the image `partition` holds, and the length of the
    /// image itself as its footer names it.
    fn read(partition: &[u8]) -> (Vec<Entry>, u64) {
        let boot = BootImage::parse(partition).unwrap();
        let rd = Ramdisk::decode(&boot.ramdisk).unwrap();
        let footer = &partition[partition.len() - 64..];
        let len = u64::from_be_bytes(footer[12..20].try_into().unwrap());
        (rd.entries, len)
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn the_patch_is_the_four_things_ksud_does_and_they_take_init_s_place() {
        let stock = partition(&stock());
        let got = patch(&stock, b"ksuinit, 603072 bytes of it", b"the module").unwrap();
        assert_eq!(got.len(), SIZE, "the partition whole");
        let (entries, len) = read(&got);
        assert_eq!(names(&entries), ["debug_ramdisk", "init", "init.real", "kernelsu.ko", "ksu_config", "system"]);
        assert_eq!(entries[1].data, b"ksuinit, 603072 bytes of it");
        assert_eq!(entries[1].mode, 0o100_755, "the program that stands in is made runnable");
        assert_eq!(entries[2].data, b"the stock init, 2812384 bytes of it", "the stock init, under its new name");
        assert_eq!(entries[2].mode, 0o100_750, "with the mode it had");
        assert_eq!(entries[3].data, b"the module");
        assert_eq!(entries[3].mode, 0o100_755);
        assert_eq!(entries[4].data, b"bundled=1", "the module came with the ramdisk");
        assert_eq!(entries[4].mode, 0o100_644, "and the file that says so is not one to run");
        assert!(len > 4096, "the image grew, and the footer names its new length");
        assert_eq!(len % 4096, 0, "laid out a block at a time");
    }

    #[test]
    fn the_vbmeta_image_goes_over_as_it_was_and_the_footer_names_where() {
        let stock = partition(&stock());
        let got = patch(&stock, b"ksuinit", b"the module").unwrap();
        let (_, len) = read(&got);
        let footer = &got[SIZE - 64..];
        assert_eq!(&footer[..4], b"AVBf");
        let at = u64::from_be_bytes(footer[20..28].try_into().unwrap());
        let size = u64::from_be_bytes(footer[28..36].try_into().unwrap());
        assert_eq!((at, size), (len, VBMETA as u64), "the vbmeta image right where the image now ends");
        assert_eq!(&got[at as usize..(at + size) as usize], &[0x5a; VBMETA], "as it was");
        assert!(got[(at + size) as usize..SIZE - 64].iter().all(|&b| b == 0), "zeros up to the footer");
    }

    #[test]
    fn the_module_in_an_image_is_the_one_the_patch_put_there() {
        let stock = partition(&stock());
        assert_eq!(module_in(&stock).unwrap(), None);
        let got = patch(&stock, b"ksuinit", b"the module").unwrap();
        assert_eq!(module_in(&got).unwrap().as_deref(), Some(&b"the module"[..]), "as it was put in, which tells the implementation");
        let back = unpatch(&got).unwrap();
        assert_eq!(module_in(&back).unwrap(), None);
    }

    #[test]
    fn a_patched_image_is_told_from_an_unpatched_one_and_is_patched_only_once() {
        let stock = partition(&stock());
        assert!(!patched(&stock).unwrap());
        let got = patch(&stock, b"ksuinit", b"the module").unwrap();
        assert!(patched(&got).unwrap());
        let why = patch(&got, b"ksuinit", b"the module").unwrap_err().to_string();
        assert!(why.contains("patched already"), "{why}");
    }

    #[test]
    fn taking_the_patch_out_leaves_the_ramdisk_the_stock_one_was() {
        let stock = partition(&stock());
        let got = patch(&stock, b"ksuinit", b"the module").unwrap();
        let back = unpatch(&got).unwrap();
        let (entries, _) = read(&back);
        assert_eq!(names(&entries), ["debug_ramdisk", "init", "system"]);
        assert_eq!(entries[1].data, b"the stock init, 2812384 bytes of it");
        assert_eq!(entries[1].mode, 0o100_750);
        let (was, _) = read(&stock);
        assert_eq!(entries.len(), was.len());
        for (now, then) in entries.iter().zip(&was) {
            assert_eq!((&now.name, now.mode, now.mtime, &now.data), (&then.name, then.mode, then.mtime, &then.data));
        }
        assert!(!patched(&back).unwrap());
    }

    #[test]
    fn a_ramdisk_that_cannot_be_patched_is_left_alone() {
        let bare = partition(&Ramdisk { entries: vec![entry("system", 0o040_755, b"")] });
        let why = patch(&bare, b"ksuinit", b"the module").unwrap_err().to_string();
        assert!(why.contains("holds no init"), "{why}");
        let why = unpatch(&bare).unwrap_err().to_string();
        assert!(why.contains("not patched"), "{why}");
    }
}
