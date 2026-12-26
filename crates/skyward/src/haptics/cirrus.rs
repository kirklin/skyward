use anyhow::{bail, ensure, Context, Result};
use std::fs;
use std::io;
use std::path::Path;

pub(super) const INPUT: &str = "cs40l26_input";
const I2C: &str = "/sys/bus/i2c";
const LOADER: &str = "/lib/firmware";

/// The stock ramdisk loads this driver before the installed ODM is
/// mounted. If that first probe failed, give the kernel the installed
/// firmware and bind the same I2C device again once ODM is available.
pub(super) fn reprobe(firmware: &Path) -> Result<()> {
    let bus = Path::new(I2C);
    let mut devices = Vec::new();
    for entry in fs::read_dir(bus.join("devices"))? {
        let entry = entry?;
        let path = entry.path().join("of_node/compatible");
        let compatible = match fs::read(&path) {
            Ok(value) => value,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
        };
        if compatible.split(|&byte| byte == 0).any(|name| matches!(name, b"cirrus,cs40l26a" | b"cirrus,cs40l26b")) {
            devices.push(entry);
        }
    }
    let [device] = devices.as_slice() else {
        bail!("expected one CS40L26 I2C device, found {}", devices.len());
    };
    let bound = device.path().join("driver");
    if bound.exists() {
        return Ok(());
    }

    let bind = bus.join("drivers/cs40l26/bind");
    ensure!(bind.exists(), "the CS40L26 driver is not loaded");
    for name in ["cs40l26.wmfw", "cs40l26.bin"] {
        ensure!(firmware.join(name).is_file(), "the installed system has no {}", firmware.join(name).display());
    }
    let loader = Path::new(LOADER);
    fs::create_dir_all(loader).with_context(|| format!("make {LOADER}"))?;
    for entry in fs::read_dir(firmware).with_context(|| format!("read {}", firmware.display()))? {
        let entry = entry?;
        let source = entry.path();
        let stem = source.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let extension = source.extension().and_then(|s| s.to_str());
        if (stem == "cs40l26" || stem.starts_with("cs40l26-")) && matches!(extension, Some("wmfw" | "bin")) && source.is_file() {
            crate::services::place(&source, loader)?;
        }
    }
    let name = device.file_name();
    if let Err(e) = fs::write(&bind, name.as_encoded_bytes())
        && !bound.exists()
    {
        return Err(e).with_context(|| format!("bind CS40L26 I2C device {}", name.to_string_lossy()));
    }
    skyward_sys::kmsg(&format!("CS40L26 I2C device {} probed with firmware from {}", name.to_string_lossy(), firmware.display()))
}
