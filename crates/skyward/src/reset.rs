//! What a factory reset that keeps the users' files deletes from the data
//! partition, told by where Android keeps each thing in it. Everything
//! goes but the shared storage, the keys the files in it are encrypted
//! with, and what the system checks the owner's screen lock against,
//! which the owner's key is kept behind: with those left as the system
//! wrote them, the system that starts next opens the owner's files as it
//! always has, and makes everything else afresh as on its first start.

use anyhow::{Context, Result};
use skyward_sys::bcb::Keeps;
use std::fs;
use std::path::{Path, PathBuf};

/// The owner's number, which names the owner's folder wherever the system
/// keeps one for each user.
pub const OWNER: &str = "0";

/// The users' shared storage, a folder for each user.
pub const STORAGE: &str = "media";

/// In a user's shared storage, the folders apps keep their own files in,
/// one for each app.
const APP_FOLDERS: [&str; 3] = ["Android/data", "Android/media", "Android/obb"];

/// Beside the users' folders in shared storage, the folder apps' large
/// files are in for every user.
const SHARED_APP_FILES: &str = "obb";

/// The key of the files that belong to no one user, and how they are
/// encrypted.
const SHARED_KEY: &str = "unencrypted";

/// Skyward's own folder, which holds the second system.
const SYSTEMS: &str = "skyward";

/// The apps installed and what the system made of them.
const APPS: [&str; 8] = ["app", "app-asec", "app-ephemeral", "app-lib", "app-metadata", "app-private", "app-staging", "dalvik-cache"];

/// The owner's apps' own data, in the folder the system has kept it in
/// since before phones had more users.
const OWNER_APPS: &str = "data";

/// Every user's apps' own data, a folder for each user.
const USER_APPS: [&str; 2] = ["user", "user_de"];

/// What the system keeps for each user, a folder for each.
const PER_USER: [&str; 5] = ["system_ce", "misc_ce", "misc_de", "vendor_ce", "vendor_de"];

/// What the system keeps for each user that reads before the user signs
/// in, and in it what each user's secret is kept behind.
const EARLY: &str = "system_de";
const BLOBS: &str = "spblob";

/// The system's own folder, and the files in it that stay: what the screen
/// locks are checked against, and what tells the system as it starts that
/// the reset was no thief's, each by how its name begins, so the journals
/// SQLite keeps beside a database stay with it.
const SYSTEM: &str = "system";
const SYSTEM_KEPT: [&str; 2] = ["locksettings.db", "frp_secret"];

/// The folder the system's programs keep their own files in, and what
/// stays in it: what the gatekeeper keeps, the keys the owner's lock is
/// kept behind in the key store, and vold's folder, which holds each
/// user's keys.
const MISC: &str = "misc";
const GATEKEEPER: &str = "gatekeeper";
const VOLD: &str = "vold";
const USER_KEYS: &str = "user_keys";

/// The key store's folder, and how the database it keeps its keys in is
/// named, the journal SQLite keeps beside it with it.
const KEY_STORE: &str = "keystore";
const KEY_DATABASE: &str = "persistent.sqlite";

/// Where a key store older than the database keeps the owner's keys, a
/// file for each: the key the others are kept behind, and the lock
/// settings', named after the system's number and the key's own name,
/// with a dot before the file of what the store records about the key.
const OWNER_KEY_FILES: &str = "user_0";
const OWNER_KEY: &str = ".masterkey";
const SYSTEM_KEYS: &str = "1000_";
const PROTECTOR_KEYS: &str = "_synthetic_password_";

/// What a reset deletes from the data partition besides what is in shared
/// storage, by what it is to the user.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    /// The apps and their data.
    pub apps: Vec<PathBuf>,
    /// The accounts, the settings and all else the system keeps.
    pub settings: Vec<PathBuf>,
}

/// What the folder at `folder` holds, in the order of the names.
fn held(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut entries: Vec<PathBuf> = fs::read_dir(folder)
        .with_context(|| format!("read {}", folder.display()))?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<_>>()
        .with_context(|| format!("read {}", folder.display()))?;
    entries.sort();
    Ok(entries)
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}

fn is_folder(path: &Path) -> Result<bool> {
    Ok(fs::symlink_metadata(path).with_context(|| format!("look at {}", path.display()))?.is_dir())
}

/// Whether a name in a folder that holds one entry for each user is the
/// owner's: the owner's number, alone or with what a phone's maker adds
/// after it for a copy it keeps. A name that starts with no number is no
/// one user's, and stays with the owner's.
fn owners(name: &str) -> bool {
    let digits = name.bytes().take_while(u8::is_ascii_digit).count();
    digits == 0 || &name[..digits] == OWNER
}

/// What goes of a folder that holds one for each user: all the owner's
/// folder holds, the folder itself staying as the system made it, with its
/// owner, label and encryption, and every other user's whole. The owner's
/// entry where it is a link, as older systems make it, stays as it is.
fn per_user(folder: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in held(folder)? {
        match name(&entry) == OWNER {
            true if is_folder(&entry)? => out.extend(held(&entry)?),
            true => {}
            false => out.push(entry),
        }
    }
    Ok(())
}

/// What a reset deletes from the data partition at `root` besides what is
/// in shared storage. With `keep_systems`, Skyward's own folder stays.
pub fn sorted(root: &Path, keep_systems: bool) -> Result<Sorted> {
    let mut out = Sorted::default();
    for entry in held(root)? {
        let folder = is_folder(&entry)?;
        match name(&entry) {
            STORAGE | SHARED_KEY => {}
            SYSTEMS if keep_systems => {}
            OWNER_APPS if folder => out.apps.extend(held(&entry)?),
            n if folder && USER_APPS.contains(&n) => per_user(&entry, &mut out.apps)?,
            n if APPS.contains(&n) => out.apps.push(entry),
            n if folder && PER_USER.contains(&n) => per_user(&entry, &mut out.settings)?,
            EARLY if folder => early(&entry, &mut out.settings)?,
            SYSTEM if folder => out.settings.extend(held(&entry)?.into_iter().filter(|e| !SYSTEM_KEPT.iter().any(|kept| name(e).starts_with(kept)))),
            MISC if folder => misc(&entry, &mut out.settings)?,
            _ => out.settings.push(entry),
        }
    }
    Ok(out)
}

/// What a reset deletes from the shared storage at `storage`. Of the
/// owner's folder, what the apps that go kept in their own folders in it,
/// the folders staying as the system made them; or, where only the backups
/// are kept, all but the folder Skyward keeps them in. Every other user's
/// folder goes whole, and so does what the folder of apps' large files
/// holds.
pub fn storage(storage: &Path, keeps: Keeps) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in held(storage)? {
        match (name(&entry), is_folder(&entry)?) {
            (OWNER, true) => match keeps {
                Keeps::Storage => {
                    for apps in APP_FOLDERS {
                        let apps = entry.join(apps);
                        if apps.is_dir() && is_folder(&apps)? {
                            out.extend(held(&apps)?);
                        }
                    }
                }
                Keeps::Backups => out.extend(skyward_files::all_but(&entry, Path::new(skyward_backup::FOLDER))?),
            },
            (SHARED_APP_FILES, true) => out.extend(held(&entry)?),
            _ => out.push(entry),
        }
    }
    Ok(out)
}

/// The users the data partition at `root` holds besides the owner, in
/// order: each has a folder of what reads before they sign in.
pub fn other_users(root: &Path) -> Result<Vec<u32>> {
    let early = root.join(EARLY);
    if !early.is_dir() {
        return Ok(Vec::new());
    }
    let mut users: Vec<u32> = held(&early)?.iter().filter_map(|p| name(p).parse().ok()).filter(|&user: &u32| user != 0).collect();
    users.sort_unstable();
    Ok(users)
}

/// What goes of the folder read before users sign in: of the owner's, all
/// but what the owner's secret is kept behind, and every other user's
/// whole.
fn early(folder: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in held(folder)? {
        match name(&entry) == OWNER && is_folder(&entry)? {
            true => out.extend(held(&entry)?.into_iter().filter(|e| name(e) != BLOBS)),
            false => out.push(entry),
        }
    }
    Ok(())
}

/// Whether a file an older key store keeps for the owner is one the
/// owner's lock is kept behind.
fn lock_key(name: &str) -> bool {
    name == OWNER_KEY || (name.trim_start_matches('.').starts_with(SYSTEM_KEYS) && name.contains(PROTECTOR_KEYS))
}

/// What goes of the key store's folder: all but the database, which is
/// gone through on its own, and of the files an older store keeps for the
/// owner those the owner's lock is kept behind.
fn key_store(folder: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in held(folder)? {
        match name(&entry) {
            n if n.starts_with(KEY_DATABASE) => {}
            OWNER_KEY_FILES if is_folder(&entry)? => out.extend(held(&entry)?.into_iter().filter(|e| !lock_key(name(e)))),
            _ => out.push(entry),
        }
    }
    Ok(())
}

/// What goes of the folder of the system's programs: all but what the
/// gatekeeper keeps, of the key store what the owner's lock is kept
/// behind, and of vold's folder the owner's keys and what is no one
/// user's.
fn misc(folder: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in held(folder)? {
        match name(&entry) {
            GATEKEEPER => {}
            KEY_STORE if is_folder(&entry)? => key_store(&entry, out)?,
            VOLD if is_folder(&entry)? => {
                let keys = entry.join(USER_KEYS);
                if !keys.is_dir() {
                    continue;
                }
                for kind in held(&keys)? {
                    if is_folder(&kind)? {
                        out.extend(held(&kind)?.into_iter().filter(|e| !owners(name(e))));
                    }
                }
            }
            _ => out.push(entry),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A data partition as a phone with a second user and a second system
    /// has it, the files a phone's maker adds among them.
    fn phone() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let at = root.path();
        for folder in [
            "adb/modules/zygisk",
            "app/~~abc/com.example.notes-1",
            "app-staging",
            "dalvik-cache/arm64",
            "data/com.example.notes/databases",
            "local/tmp",
            "lost+found",
            "media/0/DCIM",
            "media/999/DCIM",
            "media/obb",
            "misc/adb",
            "misc/gatekeeper",
            "misc/keystore/user_0",
            "misc/keystore/user_999",
            "misc/vold/user_keys/ce/0/current",
            "misc/vold/user_keys/ce/0/miuser_backup",
            "misc/vold/user_keys/ce/999/current",
            "misc/vold/user_keys/de/0",
            "misc/vold/user_keys/de/0_backup",
            "misc/vold/user_keys/de/999",
            "misc/vold/user_keys/de/999_backup",
            "misc/wifi",
            "misc_ce/0/apexdata",
            "misc_ce/999",
            "skyward/systems",
            "system/users/0",
            "system_ce/0/accounts",
            "system_de/0/spblob",
            "system_de/999/spblob",
            "unencrypted/key",
            "user/0",
            "user/999/com.example.notes",
            "user_de/0/com.example.notes",
            "user_de/999/com.example.notes",
            "vendor/tzstorage",
        ] {
            fs::create_dir_all(at.join(folder)).unwrap();
        }
        for file in [
            "data/com.example.notes/databases/notes.db",
            "gsi_persistent_data",
            "media/0/DCIM/photo.jpg",
            "misc/keystore/persistent.sqlite",
            "misc/keystore/persistent.sqlite-journal",
            "misc/keystore/timestamp",
            "misc/keystore/user_0/.1000_chr_USRSKEY_synthetic_password_ef11d3d0ad152b73",
            "misc/keystore/user_0/.10135_chr_USRPKEY_notes",
            "misc/keystore/user_0/.masterkey",
            "misc/keystore/user_0/1000_USRPKEY_identity-cert-keypair",
            "misc/keystore/user_0/1000_USRSKEY_synthetic_password_ef11d3d0ad152b73",
            "misc/keystore/user_0/10001_USRSKEY_synthetic_password_mine",
            "misc/keystore/user_0/10135_USRPKEY_notes",
            "misc/keystore/user_999/.masterkey",
            "misc/keystore/vpnprofilestore.sqlite",
            "misc/vold/user_keys/ce/0/current/encrypted_key",
            "skyward/systems/root.img",
            "system/frp_secret",
            "system/locksettings.db",
            "system/locksettings.db-journal",
            "system/packages.xml",
            "system_de/0/accounts_de.db",
            "system_de/0/spblob/ef11d3d0ad152b73.spblob",
            "unencrypted/mode",
        ] {
            fs::write(at.join(file), b"x").unwrap();
        }
        root
    }

    fn under(root: &Path, paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| p.strip_prefix(root).unwrap().to_str().unwrap().to_string()).collect()
    }

    #[test]
    fn a_reset_sorts_the_apps_from_the_rest_and_leaves_the_keys_the_locks_and_the_storage() {
        let root = phone();
        let at = root.path();
        let sorted = sorted(at, true).unwrap();
        assert_eq!(
            under(at, &sorted.apps),
            ["app", "app-staging", "dalvik-cache", "data/com.example.notes", "user/999", "user_de/0/com.example.notes", "user_de/999"],
            "the owner's folders stay, emptied; another user's go whole"
        );
        assert_eq!(
            under(at, &sorted.settings),
            [
                "adb",
                "gsi_persistent_data",
                "local",
                "lost+found",
                "misc/adb",
                "misc/keystore/timestamp",
                "misc/keystore/user_0/.10135_chr_USRPKEY_notes",
                "misc/keystore/user_0/10001_USRSKEY_synthetic_password_mine",
                "misc/keystore/user_0/1000_USRPKEY_identity-cert-keypair",
                "misc/keystore/user_0/10135_USRPKEY_notes",
                "misc/keystore/user_999",
                "misc/keystore/vpnprofilestore.sqlite",
                "misc/vold/user_keys/ce/999",
                "misc/vold/user_keys/de/999",
                "misc/vold/user_keys/de/999_backup",
                "misc/wifi",
                "misc_ce/0/apexdata",
                "misc_ce/999",
                "system/packages.xml",
                "system/users",
                "system_ce/0/accounts",
                "system_de/0/accounts_de.db",
                "system_de/999",
                "vendor",
            ]
        );
    }

    #[test]
    fn what_a_reset_leaves_is_what_opens_the_owners_files() {
        let root = phone();
        let at = root.path();
        let sorted = sorted(at, false).unwrap();
        assert!(sorted.settings.contains(&at.join("skyward")), "the second system goes unless it is kept");
        for path in sorted.apps.iter().chain(&sorted.settings) {
            match is_folder(path).unwrap() {
                true => fs::remove_dir_all(path).unwrap(),
                false => fs::remove_file(path).unwrap(),
            }
        }
        let mut left = Vec::new();
        fn walk(at: &Path, root: &Path, left: &mut Vec<String>) {
            let held = held(at).unwrap();
            if held.is_empty() && at != root {
                left.push(format!("{}/", at.strip_prefix(root).unwrap().display()));
            }
            for entry in held {
                match is_folder(&entry).unwrap() {
                    true => walk(&entry, root, left),
                    false => left.push(entry.strip_prefix(root).unwrap().display().to_string()),
                }
            }
        }
        walk(at, at, &mut left);
        assert_eq!(
            left,
            [
                "data/",
                "media/0/DCIM/photo.jpg",
                "media/999/DCIM/",
                "media/obb/",
                "misc/gatekeeper/",
                "misc/keystore/persistent.sqlite",
                "misc/keystore/persistent.sqlite-journal",
                "misc/keystore/user_0/.1000_chr_USRSKEY_synthetic_password_ef11d3d0ad152b73",
                "misc/keystore/user_0/.masterkey",
                "misc/keystore/user_0/1000_USRSKEY_synthetic_password_ef11d3d0ad152b73",
                "misc/vold/user_keys/ce/0/current/encrypted_key",
                "misc/vold/user_keys/ce/0/miuser_backup/",
                "misc/vold/user_keys/de/0/",
                "misc/vold/user_keys/de/0_backup/",
                "misc_ce/0/",
                "system/frp_secret",
                "system/locksettings.db",
                "system/locksettings.db-journal",
                "system_ce/0/",
                "system_de/0/spblob/ef11d3d0ad152b73.spblob",
                "unencrypted/key/",
                "unencrypted/mode",
                "user/0/",
                "user_de/0/",
            ],
            "shared storage is gone through on its own"
        );
    }

    /// Shared storage as a phone with a second user has it.
    fn shared() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let at = root.path();
        for folder in [
            "0/Android/data/com.example.notes/cache",
            "0/Android/media/com.example.chat",
            "0/Android/obb",
            "0/DCIM/Camera",
            "0/Skyward/backups/20261021-200110",
            "0/Skyward/screenshots",
            "999/Android/data/com.example.chat",
            "999/DCIM",
            "obb/com.example.game",
        ] {
            fs::create_dir_all(at.join(folder)).unwrap();
        }
        for file in ["0/Android/data/.nomedia", "0/DCIM/Camera/IMG_0001.jpg", "0/Skyward/backups/20261021-200110/backup.toml", "0/notes.txt"] {
            fs::write(at.join(file), b"x").unwrap();
        }
        root
    }

    #[test]
    fn storage_kept_loses_what_apps_kept_in_it_and_the_other_users() {
        let root = shared();
        let at = root.path();
        assert_eq!(
            under(at, &storage(at, Keeps::Storage).unwrap()),
            ["0/Android/data/.nomedia", "0/Android/data/com.example.notes", "0/Android/media/com.example.chat", "999", "obb/com.example.game"],
            "the folders apps keep theirs in stay, emptied"
        );
        fs::remove_dir_all(at.join("0/Android")).unwrap();
        assert_eq!(under(at, &storage(at, Keeps::Storage).unwrap()), ["999", "obb/com.example.game"], "a storage no app wrote to");
    }

    #[test]
    fn with_only_the_backups_kept_all_else_in_the_owners_storage_goes() {
        let root = shared();
        let at = root.path();
        assert_eq!(
            under(at, &storage(at, Keeps::Backups).unwrap()),
            ["0/Android", "0/DCIM", "0/Skyward/screenshots", "0/notes.txt", "999", "obb/com.example.game"]
        );
    }

    #[test]
    fn the_other_users_are_those_with_a_folder_read_before_they_sign_in() {
        let root = phone();
        assert_eq!(other_users(root.path()).unwrap(), [999]);
        assert!(other_users(&root.path().join("media")).unwrap().is_empty(), "a partition the system has not set up");
    }

    #[test]
    fn a_link_where_the_owners_apps_folder_is_named_stays() {
        let root = tempfile::tempdir().unwrap();
        let at = root.path();
        fs::create_dir_all(at.join("data/com.example.notes")).unwrap();
        fs::create_dir_all(at.join("user")).unwrap();
        std::os::unix::fs::symlink("/data/data", at.join("user/0")).unwrap();
        let sorted = sorted(at, false).unwrap();
        assert_eq!(under(at, &sorted.apps), ["data/com.example.notes"]);
        assert!(sorted.settings.is_empty());
    }

    #[test]
    fn a_name_is_the_owners_by_the_number_it_starts_with() {
        assert!(owners("0") && owners("0_backup"));
        assert!(!owners("999") && !owners("10") && !owners("999_backup") && !owners("00"));
        assert!(owners("version"), "what is no one user's stays");
    }
}
