//! Backups: what one holds, as the manifest in its folder records it, and
//! the files each of its parts is kept in.

pub mod archive;
pub mod store;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use skyward_files::Ownership;
use std::io::Write;
use std::path::Path;

/// The file in a backup's folder that records what the backup holds. It is
/// written last, so a folder with one holds a whole backup.
pub const MANIFEST: &str = "backup.toml";

/// Where backups go, from the top of the place they are kept in.
pub const FOLDER: &str = "Skyward/backups";

/// The layout of a backup this recovery writes: its data partition's files
/// take in the apps' folders in internal storage, and the users' own files
/// there are a part of their own.
pub const FORMAT: u32 = 2;

/// The layout before it, which this recovery reads as well: its data
/// partition's files hold nothing of internal storage.
pub const FORMAT_WITHOUT_STORAGE: u32 = 1;

/// The layout of a backup some of whose files did not read as they were
/// archived: its manifest names them, and restoring it leaves each as the
/// phone has it. A recovery that knows only the layouts before it restores
/// no such backup, having no way to leave them.
pub const FORMAT_WITH_UNREAD: u32 = 3;

/// What a backup can hold, in the order the backup page lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The slot's boot images, and the partitions that check what the
    /// phone starts.
    Boot,
    /// The slot's partitions in super.
    System,
    /// The data partition's files, with the apps' folders in internal
    /// storage.
    Data,
    /// The users' own files in internal storage.
    Media,
    /// The baseband's settings with the phone's own identity, and the
    /// sensors' calibration.
    Efs,
}

impl Part {
    pub const ALL: [Part; 5] = [Part::Boot, Part::System, Part::Data, Part::Media, Part::Efs];
}

/// What a backup holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// The phone it was made on, by its codename.
    pub device: String,
    /// When it was made, in Unix seconds.
    pub made: i64,
    /// The slot it was made from, by its suffix.
    pub slot: String,
    /// The system it was made from, as its version reads.
    pub system: Option<String>,
    /// The Android that system is, as its release reads.
    pub android: Option<String>,
    /// With the data partition's files, the reference of the key the
    /// partition encrypts with: one made afresh, as a factory reset makes
    /// it, has another.
    pub data_key: Option<String>,
    /// What its user calls it, and what its user noted of it; either may
    /// be none. Its folder is named by when it was begun whatever it is
    /// called, so that one called anew is found where it was.
    pub name: Option<String>,
    pub note: Option<String>,
    pub items: Vec<Item>,
}

/// A backup's name or note as it is kept: what was typed, on one line with
/// its words a space apart and none around it; none if that leaves nothing.
pub fn label(typed: &str) -> Option<String> {
    let kept = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    (!kept.is_empty()).then_some(kept)
}

/// One part of what a backup holds: a partition's image, or the files of
/// the data partition or of internal storage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub part: Part,
    /// The partition's name without its slot's suffix, `data`, or `media`.
    pub name: String,
    #[serde(flatten)]
    pub stored: store::Stored,
    /// What of its files did not read as they were archived, and so is not
    /// in it, or only in part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<archive::Unread>,
}

impl Manifest {
    /// The layout a backup holding `items` is in.
    pub fn layout(items: &[Item]) -> u32 {
        if items.iter().all(|i| i.unread.is_empty()) { FORMAT } else { FORMAT_WITH_UNREAD }
    }

    /// The manifest in the backup's `folder`.
    pub fn read(folder: &Path) -> Result<Manifest> {
        let path = folder.join(MANIFEST);
        let text = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        let manifest: Manifest = toml::from_str(&text).with_context(|| format!("read {}", path.display()))?;
        ensure!(
            (FORMAT_WITHOUT_STORAGE..=FORMAT_WITH_UNREAD).contains(&manifest.format),
            "{} is in layout {}, which this recovery does not read",
            path.display(),
            manifest.format
        );
        ensure!(!manifest.items.is_empty(), "{} lists no backup items", path.display());
        Ok(manifest)
    }

    /// Write it into the backup's `folder`, given what `ownership` says.
    pub fn write(&self, folder: &Path, ownership: Ownership) -> Result<()> {
        let path = folder.join(MANIFEST);
        let text = toml::to_string(self).context("write the manifest")?;
        let mut file = skyward_files::make_file(&path, ownership)?;
        file.write_all(text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
        file.sync_all().with_context(|| format!("write {}", path.display()))
    }

    /// Call the backup in `folder` `name` and note `note` of it, either
    /// none for a backup with none. Its manifest is written whole beside
    /// the one there and then takes its place at once, as what it was made:
    /// one cut short leaves the backup as it was. Gives the manifest as it
    /// now reads.
    pub fn call(folder: &Path, name: Option<&str>, note: Option<&str>) -> Result<Manifest> {
        let mut manifest = Manifest::read(folder)?;
        manifest.name = name.and_then(label);
        manifest.note = note.and_then(label);
        let text = toml::to_string(&manifest).context("write the manifest")?;
        skyward_files::replace(&folder.join(MANIFEST), text.as_bytes())?;
        Ok(manifest)
    }

    /// Which of [`Part::ALL`] it holds.
    pub fn parts(&self) -> [bool; 5] {
        Part::ALL.map(|p| self.items.iter().any(|i| i.part == p))
    }

    /// The bytes its files take.
    pub fn size(&self) -> u64 {
        self.items.iter().map(|i| i.stored.stored).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use store::Stored;

    #[test]
    fn a_manifest_reads_back_as_written() {
        let at = std::env::temp_dir().join(format!("skyward-manifest-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let stored = |name: &str, size| Stored { files: vec![format!("{name}.000")], size, stored: size / 2, compressed: true, sha256: "ab".repeat(32) };
        let item = |part, name: &str, size| Item { part, name: name.into(), stored: stored(name, size), unread: Vec::new() };
        let mut m = Manifest {
            format: FORMAT,
            device: "ishtar".into(),
            made: 1_792_561_872,
            slot: "_b".into(),
            system: Some("OS3.0.305.0.WMACNXM".into()),
            android: Some("16".into()),
            data_key: Some("00112233445566778899aabbccddeeff".into()),
            name: Some("Before OS4".into()),
            note: Some("Stock, rooted; the banking app still signed in".into()),
            items: vec![item(Part::Boot, "boot", 201_326_592), item(Part::Data, "data", 9_000_000_000), item(Part::Media, "media", 40_000_000_000)],
        };
        assert_eq!(Manifest::layout(&m.items), FORMAT);
        m.write(&at, Ownership::Kept).unwrap();
        assert_eq!(Manifest::read(&at).unwrap(), m);
        assert_eq!(m.parts(), [true, false, true, true, false]);
        assert_eq!(m.size(), 100_663_296 + 4_500_000_000 + 20_000_000_000);
        // Some of the data partition's files did not read.
        m.items[1].unread = vec![
            archive::Unread { path: "extm".into(), why: archive::Why::NoKey, said: None },
            archive::Unread { path: "misc/x".into(), why: archive::Why::Failed, said: Some("open it: Permission denied (os error 13)".into()) },
        ];
        m.format = Manifest::layout(&m.items);
        assert_eq!(m.format, FORMAT_WITH_UNREAD);
        std::fs::remove_file(at.join(MANIFEST)).unwrap();
        m.write(&at, Ownership::Kept).unwrap();
        assert_eq!(Manifest::read(&at).unwrap(), m);
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_backup_in_the_layout_before_reads_and_one_in_a_later_layout_does_not() {
        let at = std::env::temp_dir().join(format!("skyward-manifest-layouts-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let before = "format = 1\ndevice = \"ishtar\"\nmade = 1792561872\nslot = \"_b\"\nsystem = \"OS3.0.305.0.WMACNXM\"\ndata_key = \"0011\"\n\n[[items]]\npart = \"data\"\nname = \"data\"\nfiles = [\"data.tar.000\"]\nsize = 9\nstored = 9\ncompressed = false\nsha256 = \"ab\"\n";
        std::fs::write(at.join(MANIFEST), before).unwrap();
        let m = Manifest::read(&at).unwrap();
        assert_eq!((m.format, m.android.as_deref(), m.parts()), (FORMAT_WITHOUT_STORAGE, None, [false, false, true, false, false]));
        std::fs::write(at.join(MANIFEST), before.replace("format = 1", "format = 4")).unwrap();
        let e = Manifest::read(&at).unwrap_err();
        assert!(e.to_string().ends_with("is in layout 4, which this recovery does not read"), "{e:#}");
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// A manifest as a recovery that knew no names wrote it, in the layout
    /// this one writes.
    const UNNAMED: &str = "format = 2\ndevice = \"ishtar\"\nmade = 1792561872\nslot = \"_b\"\nsystem = \"OS3.0.305.0.WMACNXM\"\nandroid = \"16\"\n\n[[items]]\npart = \"boot\"\nname = \"boot\"\nfiles = [\"boot.img.000\"]\nsize = 9\nstored = 9\ncompressed = false\nsha256 = \"ab\"\n";

    #[test]
    fn a_backup_made_before_backups_had_names_reads_as_one_with_none() {
        let at = std::env::temp_dir().join(format!("skyward-manifest-unnamed-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join(MANIFEST), UNNAMED).unwrap();
        let m = Manifest::read(&at).unwrap();
        assert_eq!((m.name, m.note), (None, None));
        assert_eq!((m.format, m.made, m.items[0].name.as_str()), (FORMAT, 1_792_561_872, "boot"), "a part's own name is not the backup's");
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_backup_is_called_anew_where_it_is_and_keeps_all_else() {
        let at = std::env::temp_dir().join(format!("skyward-manifest-called-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join(MANIFEST), UNNAMED).unwrap();
        let unnamed = Manifest::read(&at).unwrap();
        let called = Manifest::call(&at, Some("  Before   OS4 "), Some("Stock,\nrooted")).unwrap();
        assert_eq!((called.name.as_deref(), called.note.as_deref()), (Some("Before OS4"), Some("Stock, rooted")), "each on one line");
        assert_eq!(Manifest::read(&at).unwrap(), called);
        assert_eq!(Manifest { name: None, note: None, ..called }, unnamed, "nothing else of it changes");
        let names: Vec<_> = std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, [MANIFEST], "nothing is left beside the manifest");
        // The name changes and the note goes.
        let called = Manifest::call(&at, Some("Daily"), Some(" ")).unwrap();
        assert_eq!((called.name.as_deref(), called.note), (Some("Daily"), None));
        let text = std::fs::read_to_string(at.join(MANIFEST)).unwrap();
        assert!(text.contains("\nname = \"Daily\"\n") && !text.contains("note"), "{text}");
        // With neither it reads as one never called anything.
        assert_eq!(Manifest::call(&at, None, None).unwrap(), unnamed);
        assert_eq!(Manifest::read(&at).unwrap(), unnamed);
        std::fs::remove_file(at.join(MANIFEST)).unwrap();
        assert!(Manifest::call(&at, Some("x"), None).is_err(), "a folder with no manifest holds no backup to call anything");
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_name_is_kept_on_one_line_without_the_spaces_around_it() {
        assert_eq!(label("  Before OS4  ").as_deref(), Some("Before OS4"));
        assert_eq!(label("two\nlines\tand  spaces").as_deref(), Some("two lines and spaces"));
        assert_eq!(label("升级前").as_deref(), Some("升级前"));
        assert_eq!((label(""), label(" \n ")), (None, None));
    }
}
