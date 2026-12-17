//! Rooting an installed system the way KernelSU and the tools made from it
//! do: their own first program is put before the system's in the ramdisk
//! of init_boot, and loads the module they bring before it starts the
//! system's. The kernel stays as it is.

use crate::{lz4_legacy, BootImage, Ramdisk};
use anyhow::{ensure, Context, Result};

/// The first program of a ramdisk, where the tool's goes; the name the
/// system's own is kept under, which the tool's starts once the module is
/// loaded; and the module.
pub const INIT: &str = "init";
pub const REAL_INIT: &str = "init.real";
pub const MODULE: &str = "kernelsu.ko";

/// What Magisk leaves in a ramdisk it patched, as the tools' own patchers
/// tell one.
const MAGISK: [&str; 3] = [".backup/.magisk", "init.magisk.rc", "overlay/init.magisk.rc"];

/// The mode the tools' patchers give both files they add.
const MODE: u32 = 0o755;

/// Why a ramdisk is left as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Magisk patched it, and the tools do not go over Magisk.
    Magisk,
    /// It has no first program for the tool's to start.
    NoInit,
    /// It is not rooted, so there is nothing to take out.
    NotRooted,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refused::Magisk => "Magisk has patched it",
            Refused::NoInit => "it has no first program",
            Refused::NotRooted => "it is not rooted",
        })
    }
}

impl std::error::Error for Refused {}

/// Whether one of the tools has rooted the ramdisk.
pub fn rooted(rd: &Ramdisk) -> bool {
    rd.find(MODULE).is_some()
}

/// The first program and the module of a rooted ramdisk, which tell the
/// tool and its version.
pub fn carried(rd: &Ramdisk) -> Option<(&[u8], &[u8])> {
    Some((rd.find(INIT)?.data.as_slice(), rd.find(MODULE)?.data.as_slice()))
}

/// Root the ramdisk with a tool's first program and its module. One
/// rooted already has the tool put in the place of the one there, and
/// keeps the system's own first program where the first rooting put it.
pub fn root(rd: &mut Ramdisk, init: &[u8], module: &[u8]) -> Result<(), Refused> {
    if MAGISK.iter().any(|left| rd.find(left).is_some()) {
        return Err(Refused::Magisk);
    }
    if rooted(rd) {
        rd.remove(INIT);
        rd.remove(MODULE);
    } else {
        rd.rename(INIT, REAL_INIT).map_err(|_| Refused::NoInit)?;
    }
    rd.add(INIT, MODE, init.to_vec()).expect("nothing is named so now");
    rd.add(MODULE, MODE, module.to_vec()).expect("nothing is named so now");
    Ok(())
}

/// Take the tool out of a rooted ramdisk and give the system's own first
/// program its name back.
pub fn unroot(rd: &mut Ramdisk) -> Result<(), Refused> {
    if !rooted(rd) || rd.find(REAL_INIT).is_none() {
        return Err(Refused::NotRooted);
    }
    rd.remove(MODULE);
    rd.remove(INIT);
    rd.rename(REAL_INIT, INIT).expect("the system's own is there and the name is free");
    Ok(())
}

/// The init_boot image `image` with `change` made to its ramdisk, packed
/// as the kernel reads it, to go into a partition of `room` bytes: an
/// image that would not fit, a ramdisk this does not read whole and a
/// change refused all give no image.
pub fn patched(image: &[u8], room: usize, change: impl FnOnce(&mut Ramdisk) -> Result<(), Refused>) -> Result<Vec<u8>> {
    let mut boot = BootImage::parse(image).context("read the image")?;
    let mut rd = Ramdisk::decode(&boot.ramdisk).context("read the image's ramdisk, which is read only where it is packed as LZ4")?;
    ensure!(rd.is_all_of(&boot.ramdisk)?, "the image's ramdisk holds more than one archive, and only one such as a system's own init_boot holds is changed");
    change(&mut rd)?;
    boot.ramdisk = lz4_legacy(&rd.archive()?);
    let out = boot.to_bytes()?;
    ensure!(out.len() <= room, "the image would take {} bytes, where its partition has {room}", out.len());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use abootimg_oxide::{HeaderV3, OsVersionPatch};

    fn stock() -> Ramdisk {
        let mut rd = Ramdisk { entries: Vec::new() };
        rd.add("init", 0o750, b"stock".to_vec()).unwrap();
        rd.add("first_stage_ramdisk/fstab", 0o644, b"x".to_vec()).unwrap();
        rd
    }

    fn names_and_data(rd: &Ramdisk) -> Vec<(String, u32, Vec<u8>)> {
        rd.entries.iter().map(|e| (e.name.clone(), e.mode, e.data.clone())).collect()
    }

    /// A version 4 init_boot image with `rd` for its ramdisk and no kernel.
    fn image_of(rd: &Ramdisk) -> Vec<u8> {
        let header = HeaderV3 { kernel_size: 0, ramdisk_size: 0, osversionpatch: OsVersionPatch(0), cmdline: Box::new([0; 1536]), v4_signature_size: Some(0) };
        BootImage { header, kernel: Vec::new(), ramdisk: lz4_legacy(&rd.archive().unwrap()) }.to_bytes().unwrap()
    }

    #[test]
    fn rooting_puts_the_tools_init_before_the_systems_and_removing_it_puts_all_back() {
        let mut rd = stock();
        let before = names_and_data(&rd);
        assert!(!rooted(&rd));
        assert_eq!(carried(&rd), None);
        root(&mut rd, b"ksuinit", b"module").unwrap();
        assert!(rooted(&rd));
        assert_eq!(rd.find(INIT).unwrap().data, b"ksuinit");
        assert_eq!(rd.find(INIT).unwrap().mode & 0o777, 0o755);
        assert_eq!(rd.find(REAL_INIT).unwrap().data, b"stock");
        assert_eq!(rd.find(REAL_INIT).unwrap().mode & 0o777, 0o750, "the system's own keeps its mode");
        assert_eq!(carried(&rd), Some((&b"ksuinit"[..], &b"module"[..])));
        unroot(&mut rd).unwrap();
        assert_eq!(names_and_data(&rd), before);
    }

    #[test]
    fn rooting_again_replaces_the_tool_and_keeps_the_systems_init() {
        let mut rd = stock();
        root(&mut rd, b"one", b"m1").unwrap();
        root(&mut rd, b"two", b"m2").unwrap();
        assert_eq!(rd.find(REAL_INIT).unwrap().data, b"stock");
        assert_eq!(carried(&rd), Some((&b"two"[..], &b"m2"[..])));
        assert_eq!(rd.entries.iter().filter(|e| e.name == INIT).count(), 1);
        assert_eq!(rd.entries.iter().filter(|e| e.name == MODULE).count(), 1);
    }

    #[test]
    fn what_cannot_be_rooted_is_refused_and_left_as_it_was() {
        let mut magisk = stock();
        magisk.add(".backup/.magisk", 0o000, Vec::new()).unwrap();
        let before = names_and_data(&magisk);
        assert_eq!(root(&mut magisk, b"i", b"m"), Err(Refused::Magisk));
        assert_eq!(names_and_data(&magisk), before);
        let mut empty = Ramdisk { entries: Vec::new() };
        assert_eq!(root(&mut empty, b"i", b"m"), Err(Refused::NoInit));
        assert!(empty.entries.is_empty());
        assert_eq!(unroot(&mut stock()), Err(Refused::NotRooted));
    }

    #[test]
    fn a_ramdisk_holding_more_than_one_archive_is_not_guessed_at() {
        let (first, second) = (stock().archive().unwrap(), stock().archive().unwrap());
        let image = |ramdisk: Vec<u8>| {
            let mut boot = BootImage::parse(&image_of(&stock())).unwrap();
            boot.ramdisk = ramdisk;
            boot.to_bytes().unwrap()
        };
        let joined = image(lz4_legacy(&[first.clone(), second.clone()].concat()));
        assert!(patched(&joined, 1 << 20, |rd| root(rd, b"i", b"m")).is_err(), "two archives packed as one");
        let streams = image([lz4_legacy(&first), lz4_legacy(&second)].concat());
        assert!(patched(&streams, 1 << 20, |rd| root(rd, b"i", b"m")).is_err(), "two archives, each packed");
        let mut padded = first;
        padded.resize(padded.len() + 512, 0);
        assert!(patched(&image(lz4_legacy(&padded)), 1 << 20, |rd| root(rd, b"i", b"m")).is_ok(), "an archive may be padded out");
    }

    #[test]
    fn an_image_is_patched_whole_or_not_at_all() {
        let image = image_of(&stock());
        let out = patched(&image, 1 << 20, |rd| root(rd, b"ksuinit", &[7; 4096])).unwrap();
        let rd = Ramdisk::decode(&BootImage::parse(&out).unwrap().ramdisk).unwrap();
        assert!(rooted(&rd));
        assert_eq!(rd.find(REAL_INIT).unwrap().data, b"stock");
        let noise: Vec<u8> = (0..1u32 << 16).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        assert!(patched(&image, 8192, |rd| root(rd, b"ksuinit", &noise)).is_err(), "it would not fit its partition");
        let mut gzip = BootImage::parse(&image).unwrap();
        gzip.ramdisk = vec![0x1f, 0x8b, 8, 0];
        assert!(patched(&gzip.to_bytes().unwrap(), 1 << 20, |rd| root(rd, b"i", b"m")).is_err(), "a ramdisk packed otherwise is not read");
        assert!(patched(&image, 1 << 20, unroot).is_err(), "and a change refused changes nothing");
    }
}
