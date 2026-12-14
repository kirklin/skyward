//! GKI Kernel Module Interface (KMI) detection and target boot partition selection.

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

/// Extract `<android_release>-<major>.<minor>` KMI string from a kernel `uname -r` release.
///
/// For example, `"6.6.118-android15-8-gc4127a25dcf3-ab15863337-4k"` yields `"android15-6.6"`.
pub fn parse_kmi(release: &str) -> Result<String> {
    let trimmed = release.trim();
    let (ver_part, rest) = trimmed
        .split_once('-')
        .with_context(|| format!("kernel release '{trimmed}' has no GKI suffix"))?;
    let mut ver_nums = ver_part.split('.');
    let major = ver_nums
        .next()
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .with_context(|| format!("kernel release '{trimmed}' lacks major version"))?;
    let minor = ver_nums
        .next()
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .with_context(|| format!("kernel release '{trimmed}' lacks minor version"))?;
    let android = rest
        .split('-')
        .find(|tok| tok.starts_with("android") && tok["android".len()..].bytes().all(|b| b.is_ascii_digit()) && tok.len() > "android".len())
        .with_context(|| format!("kernel release '{trimmed}' is not a GKI release (missing android<N>)"))?;
    Ok(format!("{android}-{major}.{minor}"))
}

/// Detect the running kernel's KMI from `/proc/sys/kernel/osrelease`.
pub fn detect_kmi() -> Result<String> {
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").context("read /proc/sys/kernel/osrelease")?;
    parse_kmi(&release)
}

/// Choose the boot partition (`init_boot` or `boot`) to patch for `slot_suffix` and `kmi`.
pub fn choose_partition(by_name: &Path, slot_suffix: &str, kmi: &str) -> Result<String> {
    let skip_init_boot = kmi.starts_with("android12-");
    let init_boot = by_name.join(format!("init_boot{slot_suffix}"));
    if !skip_init_boot && init_boot.exists() {
        return Ok("init_boot".to_string());
    }
    let boot = by_name.join(format!("boot{slot_suffix}"));
    if boot.exists() {
        return Ok("boot".to_string());
    }
    bail!(
        "neither init_boot{slot_suffix} nor boot{slot_suffix} exists in {}",
        by_name.display()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parses_standard_gki_releases() {
        assert_eq!(
            parse_kmi("6.6.118-android15-8-gc4127a25dcf3-ab15863337-4k\n").unwrap(),
            "android15-6.6"
        );
        assert_eq!(parse_kmi("5.10.198-android12-9-00001-g123456").unwrap(), "android12-5.10");
        assert_eq!(parse_kmi("5.15.148-android13-8-00001").unwrap(), "android13-5.15");
        assert_eq!(parse_kmi("6.1.75-android14-11-something").unwrap(), "android14-6.1");
        assert_eq!(parse_kmi("6.12.10-android16-0-gabcdef").unwrap(), "android16-6.12");
        assert_eq!(parse_kmi("6.18.1-android17-1-gabcdef").unwrap(), "android17-6.18");
    }

    #[test]
    fn rejects_non_gki_releases() {
        assert!(parse_kmi("6.6.118").is_err());
        assert!(parse_kmi("6.6.118-lineage-g1234").is_err());
        assert!(parse_kmi("6.6.118-android").is_err());
    }

    #[test]
    fn chooses_init_boot_for_android13_plus_and_boot_for_android12() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("boot_a"), b"").unwrap();
        fs::write(dir.path().join("init_boot_a"), b"").unwrap();

        assert_eq!(choose_partition(dir.path(), "_a", "android15-6.6").unwrap(), "init_boot");
        assert_eq!(choose_partition(dir.path(), "_a", "android12-5.10").unwrap(), "boot");
        assert!(choose_partition(dir.path(), "_b", "android15-6.6").is_err());
    }
}
