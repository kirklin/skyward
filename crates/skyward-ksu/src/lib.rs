//! KernelSU's patch of a boot image, the implementations it is made of, and
//! the kernel module interfaces they are carried for: the three things
//! `ksud boot-patch` does to a ramdisk, done here in process, for whichever
//! of the interfaces a module is bundled for.
//!
//! A phone's kernel is a generic one, and a module built for its kernel
//! module interface loads on every kernel of that interface: `android15-6.6`
//! covers 6.6.118 and 6.6.127 alike. The interface, not the kernel, is what
//! a module is chosen by, which is why one build of a recovery can patch the
//! boot images of every phone whose interface it carries a module for.
//!
//! The module's own `vermagic` names the kernel it was built against, not
//! its interface, and differs from the phone's: the kernel compares only
//! what follows the version there when modules carry versions, as a generic
//! kernel's do. A check against `vermagic` would turn away every module that
//! works.
//!
//! The patch is the same three things whichever project built the pieces,
//! and there are two: KernelSU, and KernelSU Next, a fork of it that the
//! manager of neither reads the other's module for. Each is carried as a
//! [`Flavor`], its own program and its own modules, and the one the phone's
//! manager is gets put in.

mod patch;

pub use patch::{module_in, patch, patched, unpatch};

/// The version a kernel module says of itself in its own `.modinfo`, read
/// from an ELF file without asking any library to load it: what the page
/// shows before a user's module is put in a boot image, and what the one the
/// recovery carries says.
///
/// A module built without a version says `vermagic` instead, which names
/// the kernel interface it was built for; where neither is there, the page
/// is told there is no version to show.
pub fn module_version(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 64 || &bytes[..4] != b"\x7fELF" || bytes[4] != 2 {
        // Only the 64-bit little-endian kernel modules a phone runs are
        // read; anything else is not one of them.
        return None;
    }
    let word = |at: usize| -> Option<u64> {
        let part = bytes.get(at..at + 8)?;
        Some(u64::from_le_bytes(part.try_into().ok()?))
    };
    let half = |at: usize| -> Option<u16> {
        let part = bytes.get(at..at + 2)?;
        Some(u16::from_le_bytes(part.try_into().ok()?))
    };
    let (shoff, size, count, names) = (word(0x28)?, half(0x3a)? as u64, half(0x3c)? as u64, half(0x3e)? as u64);
    if size < 64 || names >= count {
        return None;
    }
    let section = |at: u64| -> Option<(u32, u64, u64)> {
        let at = shoff.checked_add(at.checked_mul(size)?)? as usize;
        let name = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?);
        let from = word(at + 0x18)?;
        let len = word(at + 0x20)?;
        Some((name, from, len))
    };
    let (_, strings, strings_len) = section(names)?;
    let table = bytes.get(strings as usize..(strings.checked_add(strings_len)?) as usize)?;
    let named = |name: u32| -> Option<&[u8]> {
        let start = name as usize;
        let text = table.get(start..)?;
        let end = text.iter().position(|byte| *byte == 0)?;
        text.get(..end)
    };
    for at in 0..count {
        let (name, from, len) = section(at)?;
        if named(name)? != b".modinfo" {
            continue;
        }
        let info = bytes.get(from as usize..(from.checked_add(len)?) as usize)?;
        for field in info.split(|byte| *byte == 0) {
            for key in [b"version=".as_slice(), b"vermagic=".as_slice()] {
                if let Some(value) = field.strip_prefix(key) {
                    let text = String::from_utf8_lossy(value).trim().to_string();
                    if !text.is_empty() {
                        return Some(text);
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod version_tests {
    use super::module_version;

    #[test]
    fn a_module_that_does_not_say_its_version_has_none() {
        assert_eq!(module_version(b"not an elf"), None);
        assert_eq!(module_version(&[]), None);
    }
}


use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// The interface a kernel belongs to, such as `android15-6.6`: the release
/// of Android it is built for, and its major and minor version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kmi {
    /// The release of Android the kernel is built for, 15.
    pub android: u32,
    pub major: u32,
    pub minor: u32,
}

impl Kmi {
    /// The interface of the kernel that calls itself `version`: a release as
    /// `/proc/version` holds it,
    /// `6.6.118-android15-8-gf72a02f47f4b-abogki551678766-4k` among them.
    /// The number after the release's own name is the generation of the
    /// interface, which a module is not chosen by.
    pub fn of_version(version: &str) -> Option<Kmi> {
        let release = version.split_whitespace().find(|word| word.contains("-android"))?;
        let (kernel, android) = release.split_once("-android")?;
        let mut numbers = kernel.split('.');
        let major = numbers.next()?.parse().ok()?;
        let minor = numbers.next()?.parse().ok()?;
        let android = android.split(['-', '.']).next()?.parse().ok()?;
        Some(Kmi { android, major, minor })
    }

    /// The interface `name` names, as a module's file name carries it.
    pub fn named(name: &str) -> Option<Kmi> {
        let (android, kernel) = name.strip_prefix("android")?.split_once('-')?;
        let (major, minor) = kernel.split_once('.')?;
        Some(Kmi { android: android.parse().ok()?, major: major.parse().ok()?, minor: minor.parse().ok()? })
    }

    /// Its name, as a module's file name carries it.
    pub fn name(&self) -> String {
        format!("android{}-{}.{}", self.android, self.major, self.minor)
    }
}

impl std::fmt::Display for Kmi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

/// What the kernel the phone runs calls itself, as `/proc/version` names it:
/// `6.6.118-android15-8-gf72a02f47f4b-abogki551678766-4k` on a phone of the
/// `android15-6.6` interface.
pub fn release() -> Result<String> {
    let version = std::fs::read_to_string("/proc/version").context("read /proc/version")?;
    let release = version.split_whitespace().nth(2).context("/proc/version names no release")?;
    Ok(release.to_string())
}

/// What every module's file name starts and ends with,
/// `lkm-aarch64-android15-6.6.ko` among them.
const PREFIX: &str = "lkm-aarch64-";
const SUFFIX: &str = ".ko";

/// The program the patch puts where `init` was: it loads the module and
/// starts what was there as `init.real`.
pub const KSUINIT: &str = "ksuinit";

/// One implementation of the patch, whole: the program that stands in for
/// `init`, and the module it loads for each interface it was built for.
///
/// The two the recovery carries are KernelSU and KernelSU Next, which are
/// told apart by the folder their pieces are in and by the module itself:
/// a manager reads the version its own module reports and nothing else's,
/// so a phone with one manager's patch in it and the other's manager on it
/// shows no root at all, though the module loads and the modules the phone
/// has go on working.
#[derive(Clone, Debug)]
pub struct Flavor {
    /// What it is called: the name of the folder in the image holding its
    /// pieces, `kernelsu` and `kernelsu-next` among them.
    pub name: String,
    /// The program the patch puts where `init` was.
    pub ksuinit: PathBuf,
    /// Its modules, each with the interface it is for, in the order of the
    /// interfaces.
    pub modules: Vec<(Kmi, PathBuf)>,
}

impl Flavor {
    /// Whether it is carried for `kmi`.
    pub fn has(&self, kmi: Kmi) -> bool {
        self.modules.iter().any(|(for_this, _)| *for_this == kmi)
    }

    /// The module it is carried for `kmi` with, where it is.
    pub fn module_for(&self, kmi: Kmi) -> Option<&Path> {
        self.modules.iter().find(|(for_this, _)| *for_this == kmi).map(|(_, path)| path.as_path())
    }

    /// The interfaces it is carried for, in their order.
    pub fn interfaces(&self) -> Vec<String> {
        self.modules.iter().map(|(kmi, _)| kmi.name()).collect()
    }
}

/// The implementations `dir` holds, in the order of their names.
///
/// A folder there is an implementation: it holds the program that stands in
/// for `init` and the modules it loads. One without the program is named,
/// since a folder meant as an implementation and packed as none would leave
/// a phone it is meant to patch with nothing to patch it with. What is not a
/// folder is documentation, and is left alone.
pub fn flavors(dir: &Path) -> Result<Vec<Flavor>> {
    let listing = match std::fs::read_dir(dir) {
        Ok(listing) => listing,
        // A recovery built before there were two implementations carries
        // neither, and says so by holding nothing.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("read {}", dir.display())),
    };
    let mut found = Vec::new();
    for entry in listing {
        let path = entry.with_context(|| format!("read {}", dir.display()))?.path();
        if path.is_dir() {
            found.push(flavor_at(&path)?);
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

/// The implementation `dir` holds by `name`, where it holds one.
pub fn flavor(dir: &Path, name: &str) -> Result<Option<Flavor>> {
    Ok(flavors(dir)?.into_iter().find(|flavor| flavor.name == name))
}

/// The implementation whose pieces are in `dir`, read by the name the folder
/// carries.
fn flavor_at(dir: &Path) -> Result<Flavor> {
    let name = dir.file_name().and_then(|name| name.to_str()).with_context(|| format!("{} names no implementation", dir.display()))?;
    let ksuinit = dir.join(KSUINIT);
    if !ksuinit.is_file() {
        bail!("{} holds no {KSUINIT}, so it is no implementation of the patch", dir.display());
    }
    let modules = modules(dir)?;
    if modules.is_empty() {
        bail!("{} holds no {PREFIX}<interface>{SUFFIX}, so it patches no phone", dir.display());
    }
    Ok(Flavor { name: name.to_string(), ksuinit, modules })
}

/// The modules bundled in `dir`, each with the interface it is for, in the
/// order of the interfaces.
fn modules(dir: &Path) -> Result<Vec<(Kmi, PathBuf)>> {
    let listing = std::fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))?;
    let mut found = Vec::new();
    for entry in listing {
        let path = entry.with_context(|| format!("read {}", dir.display()))?.path();
        let named = path.file_name().and_then(|name| name.to_str());
        let kmi = named.and_then(|name| name.strip_prefix(PREFIX)).and_then(|name| name.strip_suffix(SUFFIX)).and_then(Kmi::named);
        if let Some(kmi) = kmi {
            found.push((kmi, path));
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interface_is_read_off_the_kernel_it_is_for() {
        let dada = "Linux version 6.6.118-android15-8-gf72a02f47f4b-abogki551678766-4k (build-user@build-host)";
        assert_eq!(Kmi::of_version(dada), Some(Kmi { android: 15, major: 6, minor: 6 }));
        assert_eq!(Kmi::of_version("6.6.118-android15-8-gf72a02f47f4b"), Some(Kmi { android: 15, major: 6, minor: 6 }));
        assert_eq!(Kmi::of_version("6.12.76-android16-5-g1234-ab123"), Some(Kmi { android: 16, major: 6, minor: 12 }));
        assert_eq!(Kmi::of_version("6.18.32-android17"), Some(Kmi { android: 17, major: 6, minor: 18 }));
        assert_eq!(Kmi::of_version("Linux version 5.10.209 (builder) #1 SMP"), None, "a kernel of no interface");
        assert_eq!(Kmi::of_version(""), None);
    }

    #[test]
    fn an_interface_is_named_as_a_module_names_it() {
        let kmi = Kmi::named("android15-6.6").unwrap();
        assert_eq!(kmi, Kmi { android: 15, major: 6, minor: 6 });
        assert_eq!(kmi.name(), "android15-6.6");
        assert_eq!(kmi.to_string(), "android15-6.6");
        assert_eq!(Kmi::named("android12-5.10").unwrap().to_string(), "android12-5.10");
        assert_eq!(Kmi::named("6.6-android15"), None);
        assert_eq!(Kmi::named("android15"), None);
        assert_eq!(Kmi::named("android15-6"), None);
        assert_eq!(Kmi::named("android fifteen-6.6"), None);
    }

    /// A folder holding the pieces of an implementation named `name`, with
    /// the modules it is given.
    fn carried(dir: &Path, name: &str, modules: &[&str]) {
        let of = dir.join(name);
        std::fs::create_dir_all(&of).unwrap();
        std::fs::write(of.join(KSUINIT), b"ksuinit").unwrap();
        for module in modules {
            std::fs::write(of.join(format!("{PREFIX}{module}{SUFFIX}")), b"module").unwrap();
        }
    }

    #[test]
    fn the_implementations_a_folder_holds_are_read_by_their_names() {
        let dir = tempfile::tempdir().unwrap();
        carried(dir.path(), "kernelsu", &["android15-6.6", "android16-6.12"]);
        carried(dir.path(), "kernelsu-next", &["android15-6.6"]);
        let found = flavors(dir.path()).unwrap();
        let named: Vec<&str> = found.iter().map(|flavor| flavor.name.as_str()).collect();
        assert_eq!(named, ["kernelsu", "kernelsu-next"], "in the order of their names");

        let next = flavor(dir.path(), "kernelsu-next").unwrap().unwrap();
        assert_eq!(next.interfaces(), ["android15-6.6"]);
        assert!(next.has(Kmi { android: 15, major: 6, minor: 6 }));
        assert!(!next.has(Kmi { android: 16, major: 6, minor: 12 }), "carried for one interface only");
        assert_eq!(next.module_for(Kmi { android: 15, major: 6, minor: 6 }), Some(dir.path().join("kernelsu-next/lkm-aarch64-android15-6.6.ko").as_path()));
        assert_eq!(next.module_for(Kmi { android: 12, major: 5, minor: 10 }), None);

        assert_eq!(flavor(dir.path(), "kernelsu").unwrap().unwrap().interfaces(), ["android15-6.6", "android16-6.12"]);
        assert!(flavor(dir.path(), "nowhere").unwrap().is_none());
    }

    #[test]
    fn a_folder_of_pieces_that_is_no_implementation_is_named() {
        let dir = tempfile::tempdir().unwrap();
        assert!(flavors(&dir.path().join("nowhere")).unwrap().is_empty(), "a recovery built before there were two");
        std::fs::write(dir.path().join("README.md"), b"what these are").unwrap();
        std::fs::write(dir.path().join("ksuinit"), b"loose").unwrap();
        assert!(flavors(dir.path()).unwrap().is_empty(), "what is not a folder is documentation, and an old layout carries no implementation");

        std::fs::create_dir(dir.path().join("kernelsu")).unwrap();
        let why = flavors(dir.path()).unwrap_err().to_string();
        assert!(why.contains("holds no ksuinit"), "{why}");

        std::fs::write(dir.path().join("kernelsu").join(KSUINIT), b"ksuinit").unwrap();
        let why = flavors(dir.path()).unwrap_err().to_string();
        assert!(why.contains("patches no phone"), "{why}");
    }
}
