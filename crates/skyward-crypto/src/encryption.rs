//! What a phone's own table says of how its data partition is encrypted,
//! whole and file by file, and the device-mapper target that reads a
//! partition encrypted whole through the storage hardware's decryption. A
//! table that says neither keeps the partition as the plain filesystem it
//! is, which opens with no key at all.

use anyhow::{Context, Result};
use skyward_block::dm::Target;
use skyward_block::fstab::Entry;
use std::path::{Path, PathBuf};

/// The key is in a directory of this name under the one the phone names.
const KEY_DIR: &str = "key";

/// How the kernel knows the cipher a phone names.
const CIPHERS: [(&str, &str); 2] = [("aes-256-xts", "aes-xts-plain64"), ("adiantum", "xchacha12,aes-adiantum-plain64")];

/// The hardware reads and writes in 4096-byte units, so the partition is
/// mapped in whole multiples of eight 512-byte sectors.
const SECTORS_PER_UNIT: u64 = 8;

/// How a phone says its data partition is encrypted whole: the cipher, and
/// whether the key is one only the storage hardware can unwrap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encryption {
    pub cipher: String,
    pub wrapped: bool,
}

impl Encryption {
    /// Read what an entry of the phone's own table says, which is nothing
    /// where the entry does not have the partition encrypted whole.
    pub fn of(entry: &Entry) -> Result<Option<Encryption>> {
        let Some(said) = entry.extra("metadata_encryption") else { return Ok(None) };
        let (name, rest) = said.split_once(':').unwrap_or((said, ""));
        let cipher = CIPHERS
            .iter()
            .find_map(|(theirs, kernels)| (*theirs == name).then_some(*kernels))
            .with_context(|| format!("no cipher here is the {name} the phone names"))?;
        Ok(Some(Encryption { cipher: cipher.to_string(), wrapped: rest == "wrappedkey_v0" }))
    }
}

/// The entry that has the partition encrypted whole, and how, among those
/// the phone's table has for it: a phone may name the partition once per
/// filesystem it might hold, and say how it is encrypted in one of them.
/// Nothing where none says so, and the filesystem is then read and written
/// on the partition itself.
pub fn whole(entries: &[Entry]) -> Result<Option<(&Entry, Encryption)>> {
    for entry in entries {
        if let Some(encryption) = Encryption::of(entry)? {
            return Ok(Some((entry, encryption)));
        }
    }
    Ok(None)
}

/// Whether the phone's table has the partition's files encrypted one by
/// one, each user's under keys of their own. Where it has not, every name
/// and every file reads as it is once the filesystem is mounted.
pub fn files(entries: &[Entry]) -> bool {
    entries.iter().any(|e| e.extra("fileencryption").is_some())
}

/// Whether the system makes the partition an entry names afresh as it
/// starts, once the partition has been emptied: the phone's table has to
/// call it formattable, and where the table has it encrypted whole, to say
/// where its key is kept as well, for the system makes the key anew with
/// the filesystem.
pub fn made_afresh(entry: &Entry) -> bool {
    let formattable = entry.extras.iter().any(|e| e == "formattable");
    let key_kept = entry.extra("metadata_encryption").is_none() || entry.extra("keydirectory").is_some();
    formattable && key_kept
}

/// Whether a factory reset makes the partition an entry names afresh in the
/// recovery, as Android's own recovery always does, where the system would
/// not make it afresh itself ([`made_afresh`]): the filesystem made on the
/// partition itself, plain, as the phone's table says it is to be, files
/// encrypted one by one as the system then sets up. `remade` is where the
/// partition a factory reset makes afresh after it is mounted, /metadata,
/// which Android's own recovery, and Samsung's, erases after the data
/// partition, on a phone whose configuration has a data partition
/// encrypted whole made here (`[wipe] data_made_here`); none on any other,
/// and one encrypted whole is refused there.
///
/// One the system encrypts whole is made here too, where its key is kept
/// there (`keydirectory`; `metadata_encryption` names only the cipher,
/// where it is not the default): with the key gone, the system finds a
/// plain filesystem, mounts it read-only, and encrypts it in place under a
/// new key as it first starts (fs_mgr's `encryptFstab`, vold's
/// `encrypt_inplace`). Samsung's fs_mgr maps the key it keeps, or the copy
/// under `sec_backup` beside it, over the partition without looking at what
/// is on it, so a key left behind would read the plain filesystem as noise
/// and the phone would not start: one whose key is kept anywhere else is
/// refused, and so is one encrypted whole with no word of where its key is.
/// The Galaxy S20 FE's table is of the first kind, and this is how its data
/// partition was first encrypted: Samsung's own table for it had no
/// `keydirectory`, and the system it now runs, which has one, encrypted the
/// filesystem OrangeFox had made in place as it first started.
pub fn made_here(entry: &Entry, remade: Option<&Path>) -> bool {
    if made_afresh(entry) {
        return false;
    }
    match (entry.extra("keydirectory"), remade) {
        (Some(dir), Some(remade)) => {
            let dir = Path::new(dir);
            dir.starts_with(remade) && dir.components().all(|c| c != std::path::Component::ParentDir)
        }
        (Some(_), None) => false,
        (None, _) => entry.extra("metadata_encryption").is_none(),
    }
}

/// Where the phone keeps the key for the filesystem an entry describes.
pub fn key_dir(entry: &Entry) -> Result<PathBuf> {
    let dir = entry.extra("keydirectory").context("the phone says where the key for its data partition is not")?;
    Ok(Path::new(dir).join(KEY_DIR))
}

/// Build the device-mapper target that reads the partition through the
/// storage hardware's decryption.
pub fn target(device: &str, sectors: u64, key: &[u8], encryption: &Encryption) -> Target {
    Target::DefaultKey {
        sectors: sectors - sectors % SECTORS_PER_UNIT,
        device: device.to_string(),
        cipher: encryption.cipher.clone(),
        key: hex::encode(key),
        wrapped: encryption.wrapped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(extras: &str) -> Entry {
        Entry {
            device: "/dev/block/bootdevice/by-name/userdata".into(),
            mount_point: "/data".into(),
            filesystem: "f2fs".into(),
            options: vec!["noatime".into(), "inlinecrypt".into()],
            extras: extras.split(',').map(str::to_string).collect(),
        }
    }

    /// Where a factory reset makes /metadata afresh.
    const METADATA: &str = "/metadata";

    #[test]
    fn a_data_partition_the_system_does_not_make_afresh_is_made_in_the_recovery_unless_its_key_outlives_it() {
        let remade = Some(Path::new(METADATA));
        // The Galaxy S20 FE: not formattable, and encrypted whole under the
        // default cipher, its key in /metadata, which the reset makes afresh.
        let s20fe = entry("latemount,wait,check,fileencryption=aes-256-xts:aes-256-cts:v2+inlinecrypt_optimized,fscompress,keydirectory=/metadata/vold/metadata_encryption,quota,reservedsize=128M,checkpoint=fs");
        assert!(!made_afresh(&s20fe) && made_here(&s20fe, remade), "made here: its key goes with /metadata");
        let files_only = entry("latemount,wait,check,fileencryption=aes-256-xts:aes-256-cts:v2,quota");
        assert!(!made_afresh(&files_only) && made_here(&files_only, remade));
        let named_cipher = entry("fileencryption=aes-256-xts,metadata_encryption=aes-256-xts,keydirectory=/metadata/vold/metadata_encryption");
        assert!(made_here(&named_cipher, remade), "the cipher named or not, its key goes with /metadata");
        let formattable = entry("formattable,fileencryption=aes-256-xts,metadata_encryption=aes-256-xts,keydirectory=/metadata/vold/metadata_encryption");
        assert!(made_afresh(&formattable) && !made_here(&formattable, remade), "the system makes it afresh");
        let whole_no_key = entry("fileencryption=aes-256-xts,metadata_encryption=aes-256-xts");
        assert!(!made_afresh(&whole_no_key) && !made_here(&whole_no_key, remade), "refused: encrypted whole, its key's place not said");
        // A phone whose configuration does not say so, as every Xiaomi one:
        // encrypted whole is refused as before, files only made here as before.
        assert!(!made_here(&s20fe, None) && !made_here(&named_cipher, None), "refused where the configuration does not say");
        assert!(made_here(&files_only, None) && made_afresh(&formattable));
        for elsewhere in ["/persist/vold/metadata_encryption", "/metadata2/vold", "/metadata/../persist/vold", "metadata/vold"] {
            let kept_elsewhere = entry(&format!("fileencryption=aes-256-xts,keydirectory={elsewhere}"));
            assert!(!made_here(&kept_elsewhere, remade), "refused: the key in {elsewhere} outlives the reset");
        }
    }

    #[test]
    fn the_galaxy_s20_fes_own_table_has_its_data_partition_made_here_its_key_going_with_metadata() {
        let table = skyward_block::fstab::entries(include_str!("../../../devices/r8q.recovery.fstab"));
        let of = |at: &str| table.iter().find(|e| e.mount_point == at).unwrap_or_else(|| panic!("no {at}"));
        let (data, metadata) = (of("/data"), of(METADATA));
        assert_eq!(key_dir(data).unwrap(), Path::new("/metadata/vold/metadata_encryption/key"));
        assert!(!made_afresh(data) && made_here(data, Some(Path::new(&metadata.mount_point))), "{data:?}");
        assert!(!made_here(data, None), "only where its configuration says so");
    }

    #[test]
    fn the_phones_own_words_for_the_cipher_become_the_kernels() {
        let e = entry("metadata_encryption=aes-256-xts:wrappedkey_v0,keydirectory=/metadata/vold/metadata_encryption");
        assert_eq!(Encryption::of(&e).unwrap(), Some(Encryption { cipher: "aes-xts-plain64".into(), wrapped: true }));
        let plain = entry("metadata_encryption=adiantum");
        assert_eq!(Encryption::of(&plain).unwrap(), Some(Encryption { cipher: "xchacha12,aes-adiantum-plain64".into(), wrapped: false }));
    }

    #[test]
    fn an_entry_that_names_no_whole_encryption_says_nothing_of_it() {
        assert_eq!(Encryption::of(&entry("quota")).unwrap(), None);
        assert_eq!(Encryption::of(&entry("fileencryption=aes-256-xts:aes-256-cts:v2")).unwrap(), None);
    }

    #[test]
    fn a_cipher_or_a_key_the_phone_does_not_name_is_an_error() {
        assert!(Encryption::of(&entry("metadata_encryption=rot13")).is_err());
        assert!(whole(&[entry("quota"), entry("metadata_encryption=rot13")]).is_err());
        assert!(key_dir(&entry("quota")).is_err());
    }

    /// What a phone's table says of its data partition, as the phone's
    /// maker wrote it: encrypted whole and file by file, and named a
    /// second time for another filesystem with neither said again.
    const STOCK: [&str; 2] = [
        "latemount,wait,check,formattable,fileencryption=aes-256-xts:aes-256-cts:v2,keydirectory=/metadata/vold/metadata_encryption,metadata_encryption=aes-256-xts:wrappedkey_v0,quota",
        "latemount,wait,keydirectory=/metadata/vold/metadata_encryption",
    ];
    /// The same with what encrypts the partition whole taken out, and with
    /// all that encrypts it taken out.
    const FILES_ONLY: &str = "latemount,wait,check,formattable,fileencryption=aes-256-xts:aes-256-cts:v2,quota";
    const PLAIN: &str = "latemount,wait,check,formattable,quota";

    #[test]
    fn a_table_is_read_for_both_ways_a_partition_is_encrypted() {
        let stock = STOCK.map(entry);
        let (said_in, encryption) = whole(&stock).unwrap().expect("encrypted whole");
        assert_eq!(said_in, &stock[0]);
        assert_eq!(encryption, Encryption { cipher: "aes-xts-plain64".into(), wrapped: true });
        assert!(files(&stock));

        let turned = [entry(STOCK[1]), entry(STOCK[0])];
        assert_eq!(whole(&turned).unwrap().expect("encrypted whole").0, &turned[1], "whichever entry says so");
        assert!(files(&turned));

        let files_only = [entry(FILES_ONLY)];
        assert_eq!(whole(&files_only).unwrap(), None);
        assert!(files(&files_only), "its files still open only under their keys");

        let plain = [entry(PLAIN), entry("latemount,wait")];
        assert_eq!(whole(&plain).unwrap(), None);
        assert!(!files(&plain));
    }

    #[test]
    fn an_emptied_partition_is_made_afresh_where_the_table_lets_the_system() {
        assert!(made_afresh(&entry(STOCK[0])));
        assert!(made_afresh(&entry(FILES_ONLY)), "its keys are in the partition, and go and come with it");
        assert!(made_afresh(&entry(PLAIN)));
        assert!(!made_afresh(&entry("latemount,wait,quota")), "not formattable");
        assert!(
            !made_afresh(&entry("latemount,wait,formattable,metadata_encryption=aes-256-xts:wrappedkey_v0")),
            "encrypted whole with nowhere said for the key"
        );
    }

    #[test]
    fn the_key_is_in_a_directory_under_the_one_the_phone_names() {
        let e = entry("keydirectory=/metadata/vold/metadata_encryption");
        assert_eq!(key_dir(&e).unwrap(), Path::new("/metadata/vold/metadata_encryption/key"));
    }

    #[test]
    fn the_partition_is_mapped_in_whole_units_of_the_hardwares_reads() {
        let e = Encryption { cipher: "aes-xts-plain64".into(), wrapped: true };
        let t = target("/dev/block/by-name/userdata", 969_825_751, &[0xAB, 0x01], &e);
        let Target::DefaultKey { sectors, key, cipher, device, wrapped } = t else { panic!("a decrypting target") };
        assert_eq!(sectors, 969_825_744, "a whole number of 4096-byte units");
        assert_eq!(key, "ab01");
        assert_eq!(cipher, "aes-xts-plain64");
        assert_eq!(device, "/dev/block/by-name/userdata");
        assert!(wrapped);
    }
}
