//! Where the settings the pages keep between starts live: the recovery's
//! configuration, a file of its own on /metadata, which every phone here
//! has, which needs no screen lock to open, and which is there before the
//! data partition opens, in fastboot too. It is meant to be written by hand
//! as well as by the pages, which write back whatever they change. Skyward
//! keeps /metadata read-only; it is writable only while the file is
//! written.

use anyhow::{Context, Result};
use skyward_block::mount;
use skyward_ui::settings::{Kept, Settings};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;

const METADATA: &str = "/metadata";
const FOLDER: &str = "/metadata/skyward";
const FILE: &str = "/metadata/skyward/config.toml";
/// What a write goes into first, to be moved over the file whole.
const WRITING: &str = "/metadata/skyward/config.toml.new";
/// Where a Skyward that kept the settings as JSON kept them, read once and
/// then left alone.
const OLDER: &str = "/metadata/skyward/settings.json";

/// What the file holds. The recovery starts as well where it cannot be
/// read, as with /metadata damaged, so why goes to the kernel log.
pub fn read() -> Result<Kept> {
    match with_metadata(read_file) {
        Ok(kept) => Ok(kept),
        Err(e) => {
            skyward_sys::kmsg(&format!("the settings were not read: {e:#}"))?;
            Ok(Kept::Unreadable)
        }
    }
}

fn read_file() -> Result<Kept> {
    match fs::read_to_string(FILE) {
        Ok(text) => match Settings::read(&text) {
            Ok(settings) => Ok(Kept::Settings(Box::new(settings))),
            Err(e) => {
                skyward_sys::kmsg(&format!("{FILE} does not read as settings, and is written afresh: {e:#}"))?;
                Ok(Kept::Nothing)
            }
        },
        Err(e) if e.kind() == ErrorKind::NotFound => read_older(),
        Err(e) => Err(e).with_context(|| format!("read {FILE}")),
    }
}

/// The settings a Skyward that kept them as JSON left, kept in the file this
/// one reads from now on, so that a phone keeps the settings it had.
fn read_older() -> Result<Kept> {
    let text = match fs::read_to_string(OLDER) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Kept::Nothing),
        Err(e) => return Err(e).with_context(|| format!("read {OLDER}")),
    };
    let settings = match Settings::read_json(&text) {
        Ok(settings) => settings,
        Err(e) => {
            skyward_sys::kmsg(&format!("{OLDER} does not read as settings: {e:#}"))?;
            return Ok(Kept::Nothing);
        }
    };
    match write(&settings) {
        Ok(()) => skyward_sys::kmsg(&format!("the settings {OLDER} held are kept in {FILE} from now on"))?,
        Err(e) => skyward_sys::kmsg(&format!("the settings {OLDER} held were not kept in {FILE}: {e:#}"))?,
    }
    Ok(Kept::Settings(Box::new(settings)))
}

/// Write `settings` whole: into a file beside theirs, flushed, then moved
/// over it, with /metadata writable only meanwhile.
pub fn write(settings: &Settings) -> Result<()> {
    with_metadata(|| {
        skyward_vab::metadata_writable(true)?;
        let wrote = write_file(settings);
        let back = skyward_vab::metadata_writable(false);
        wrote?;
        back
    })
}

fn write_file(settings: &Settings) -> Result<()> {
    fs::create_dir_all(FOLDER).with_context(|| format!("make {FOLDER}"))?;
    let mut file = File::create(WRITING).with_context(|| format!("make {WRITING}"))?;
    file.write_all(settings.text().as_bytes()).with_context(|| format!("write {WRITING}"))?;
    file.sync_all().with_context(|| format!("write {WRITING}"))?;
    fs::rename(WRITING, FILE).with_context(|| format!("move {WRITING} over {FILE}"))?;
    File::open(FOLDER).and_then(|folder| folder.sync_all()).with_context(|| format!("write {FOLDER}"))
}

/// Do `work` on /metadata, mounted read-only for the moment where it is not
/// mounted, as in fastboot, and taken away again after.
fn with_metadata<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    let at = Path::new(METADATA);
    if mount::is_mount_point(at)? {
        return work();
    }
    mount::mount_ro(&Path::new(skyward_block::BY_NAME).join("metadata"), at)?;
    let done = work();
    mount::umount(at)?;
    done
}
