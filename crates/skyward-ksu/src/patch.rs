//! Pure-Rust LKM boot/init_boot inspection, patching, backup, and restore.

use anyhow::{bail, ensure, Context, Result};
use sha1::{Digest, Sha1};
use skyward_bootimg::{BootImage, Ramdisk};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Ramdisk file recording the SHA-1 of the stock image backup stored under `/data/adb/ksu`.
pub const BACKUP_FILENAME: &str = "stock_image.sha1";
/// Persistent directory where KernelSU managers store raw stock boot backups.
pub const BACKUP_DIR: &str = "/data/adb/ksu";
/// Supported filename prefixes used by KernelSU / KernelSU-Next / SukiSU for backups.
pub const BACKUP_PREFIXES: [&str; 2] = ["ksu_backup_", "ksun_backup_"];

/// Patch state of a `boot` or `init_boot` image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootState {
    Stock,
    KernelSu { backup_sha1: Option<String> },
    Magisk,
}

/// Compute lowercase hex SHA-1 digest of `bytes`.
pub fn sha1_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Inspect a boot/init_boot image to determine whether it is stock, KernelSU-patched, or Magisk-patched.
pub fn inspect_image(bytes: &[u8]) -> Result<BootState> {
    let image = BootImage::parse(bytes).context("parse boot image header")?;
    ensure!(!image.ramdisk.is_empty(), "boot image has no ramdisk (select init_boot or a ramdisk-carrying boot image)");
    let (rd, _) = Ramdisk::decode_with_format(&image.ramdisk).context("decode boot ramdisk")?;
    if rd.find(".backup/.magisk").is_some() {
        return Ok(BootState::Magisk);
    }
    if rd.find("kernelsu.ko").is_some() {
        let backup_sha1 = rd
            .find(BACKUP_FILENAME)
            .and_then(|e| std::str::from_utf8(&e.data).ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        return Ok(BootState::KernelSu { backup_sha1 });
    }
    Ok(BootState::Stock)
}

/// Patch a stock or already-KernelSU-patched boot/init_boot image with `ksuinit` and `kernelsu_ko`.
pub fn patch_lkm(
    image_bytes: &[u8],
    ksuinit: &[u8],
    kernelsu_ko: &[u8],
    backup_sha1: Option<&str>,
) -> Result<Vec<u8>> {
    let mut image = BootImage::parse(image_bytes).context("parse boot image header")?;
    ensure!(!image.ramdisk.is_empty(), "boot image has no ramdisk");
    let (mut rd, fmt) = Ramdisk::decode_with_format(&image.ramdisk).context("decode boot ramdisk")?;
    if rd.find(".backup/.magisk").is_some() {
        bail!("boot image is patched by Magisk; restore stock boot before patching KernelSU");
    }
    let already_patched = rd.find("kernelsu.ko").is_some();
    if !already_patched && rd.find("init").is_some() {
        rd.rename("init", "init.real").context("preserve stock init as init.real")?;
    }
    rd.put("init", 0o755, ksuinit.to_vec()).context("install ksuinit")?;
    rd.put("kernelsu.ko", 0o755, kernelsu_ko.to_vec()).context("install kernelsu.ko")?;
    if let Some(sha) = backup_sha1
        && (!already_patched || rd.find(BACKUP_FILENAME).is_none())
    {
        rd.put(BACKUP_FILENAME, 0o644, sha.as_bytes().to_vec())
            .context("record stock_image.sha1")?;
    }
    image.ramdisk = rd.encode_in_process(fmt).context("repack ramdisk")?;
    image.to_bytes()
}

/// Remove KernelSU LKM files from a patched boot/init_boot image and restore `init.real` -> `init`.
pub fn unpatch_lkm(patched_bytes: &[u8]) -> Result<Vec<u8>> {
    let mut image = BootImage::parse(patched_bytes).context("parse boot image header")?;
    ensure!(!image.ramdisk.is_empty(), "boot image has no ramdisk");
    let (mut rd, fmt) = Ramdisk::decode_with_format(&image.ramdisk).context("decode boot ramdisk")?;
    ensure!(rd.find("kernelsu.ko").is_some(), "image is not patched with KernelSU");
    rd.remove("kernelsu.ko");
    rd.remove(BACKUP_FILENAME);
    rd.remove("ksu_config");
    rd.remove("allow_shell");
    if rd.find("init.real").is_some() {
        rd.rename("init.real", "init").context("restore init.real to init")?;
    }
    image.ramdisk = rd.encode_in_process(fmt).context("repack ramdisk")?;
    image.to_bytes()
}

/// Save a raw stock image under `dir` named `ksu_backup_<sha1>` and return its SHA-1.
pub fn save_backup(dir: &Path, stock_bytes: &[u8]) -> Result<String> {
    fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let sha1 = sha1_hex(stock_bytes);
    let path = dir.join(format!("{}{sha1}", BACKUP_PREFIXES[0]));
    if !path.exists() {
        let mut f = File::create(&path).with_context(|| format!("create {}", path.display()))?;
        f.write_all(stock_bytes).with_context(|| format!("write {}", path.display()))?;
        f.sync_all().with_context(|| format!("sync {}", path.display()))?;
    }
    Ok(sha1)
}

/// Locate and SHA-1-verify a stock image backup matching `sha1` under `dir`.
pub fn find_backup(dir: &Path, sha1: &str) -> Option<PathBuf> {
    let trimmed = sha1.trim();
    if trimmed.is_empty() {
        return None;
    }
    for prefix in BACKUP_PREFIXES {
        let candidate = dir.join(format!("{prefix}{trimmed}"));
        if let Ok(bytes) = fs::read(&candidate)
            && sha1_hex(&bytes).eq_ignore_ascii_case(trimmed)
        {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use abootimg_oxide::{HeaderV3, OsVersionPatch};
    use skyward_bootimg::Compression;
    use tempfile::tempdir;

    fn sample_boot_image(fmt: Compression, entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut rd = Ramdisk { entries: Vec::new() };
        for &(name, mode, data) in entries {
            rd.add(name, mode, data.to_vec()).unwrap();
        }
        let ramdisk = rd.encode_in_process(fmt).unwrap();
        let header = HeaderV3 {
            kernel_size: 0,
            ramdisk_size: ramdisk.len() as u32,
            osversionpatch: OsVersionPatch(0),
            cmdline: Box::new([0; 1536]),
            v4_signature_size: Some(0),
        };
        BootImage { header, kernel: Vec::new(), ramdisk }.to_bytes().unwrap()
    }

    #[test]
    fn patch_repatch_and_unpatch_round_trip() {
        for fmt in [Compression::Lz4Legacy, Compression::Gzip] {
            let stock = sample_boot_image(fmt, &[("init", 0o750, b"stock-init-bin"), ("fstab.qcom", 0o644, b"# fstab")]);
            assert_eq!(inspect_image(&stock).unwrap(), BootState::Stock);

            let sha = sha1_hex(&stock);
            let patched = patch_lkm(&stock, b"ksuinit-v1", b"ko-v1", Some(&sha)).unwrap();
            assert_eq!(
                inspect_image(&patched).unwrap(),
                BootState::KernelSu { backup_sha1: Some(sha.clone()) }
            );

            // Repatching must not overwrite init.real with old ksuinit.
            let repatched = patch_lkm(&patched, b"ksuinit-v2", b"ko-v2", None).unwrap();
            let parsed_repatched = BootImage::parse(&repatched).unwrap();
            let (rd, detected) = Ramdisk::decode_with_format(&parsed_repatched.ramdisk).unwrap();
            assert_eq!(detected, fmt);
            assert_eq!(rd.find("init").unwrap().data, b"ksuinit-v2");
            assert_eq!(rd.find("init.real").unwrap().data, b"stock-init-bin");
            assert_eq!(rd.find("kernelsu.ko").unwrap().data, b"ko-v2");
            assert_eq!(rd.find(BACKUP_FILENAME).unwrap().data, sha.as_bytes());

            // Unpatching restores original init and drops kernelsu artifacts.
            let restored = unpatch_lkm(&repatched).unwrap();
            assert_eq!(inspect_image(&restored).unwrap(), BootState::Stock);
            let parsed_restored = BootImage::parse(&restored).unwrap();
            let (rd_restored, _) = Ramdisk::decode_with_format(&parsed_restored.ramdisk).unwrap();
            assert_eq!(rd_restored.find("init").unwrap().data, b"stock-init-bin");
            assert!(rd_restored.find("init.real").is_none());
            assert!(rd_restored.find("kernelsu.ko").is_none());
        }
    }

    #[test]
    fn refuses_magisk_patched_image() {
        let magisk = sample_boot_image(
            Compression::Lz4Legacy,
            &[("init", 0o750, b"magiskinit"), (".backup/.magisk", 0o600, b"KEEPVERITY=true")],
        );
        assert_eq!(inspect_image(&magisk).unwrap(), BootState::Magisk);
        assert!(patch_lkm(&magisk, b"ksuinit", b"ko", None).is_err());
    }

    #[test]
    fn backup_save_and_verified_lookup() {
        let dir = tempdir().unwrap();
        let stock = b"fake-stock-init-boot-bytes";
        let sha = save_backup(dir.path(), stock).unwrap();
        let found = find_backup(dir.path(), &sha).unwrap();
        assert_eq!(fs::read(&found).unwrap(), stock);

        // Corrupt backup must not pass verification.
        fs::write(&found, b"corrupted").unwrap();
        assert!(find_backup(dir.path(), &sha).is_none());
    }
}
