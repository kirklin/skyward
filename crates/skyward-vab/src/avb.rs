//! Verified boot as the bootloader keeps it: the two flags in the header of
//! the top-level vbmeta image of a slot, `verity` for dm-verity, which
//! checks each block of a partition as it is read, and `verification` for
//! the bootloader's checking of the partitions at all; the rollback index
//! it counts up, which a slot may not go back below; and a copy of the
//! image, kept so that a change of the flags can be undone without a
//! computer.
//!
//! An unlocked bootloader boots a slot whatever its vbmeta image says, and
//! an unsigned image whatever its digest. A locked one does not, which is
//! why changing the image on a phone whose bootloader is locked is refused
//! here unless the caller insists, as avbctl refuses it.

use anyhow::{anyhow, bail, Context, Result};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// A vbmeta image's header: 256 bytes starting with its magic, the rollback
/// index a big-endian 64-bit word 112 bytes in, and the flags a big-endian
/// 32-bit word 120 bytes in.
pub const HEADER_LEN: usize = 256;
const MAGIC: &[u8] = b"AVB0";
const ROLLBACK_AT: usize = 112;
const FLAGS_AT: usize = 120;

/// The footer ending a partition whose image carries its vbmeta image
/// along: 64 bytes starting with its magic, where that image starts a
/// big-endian 64-bit word 20 bytes in, and how long it is one 28 bytes in.
const FOOTER_LEN: usize = 64;
const FOOTER_MAGIC: &[u8] = b"AVBf";
const VBMETA_AT: usize = 20;
const VBMETA_SIZE_AT: usize = 28;

/// Which of the two checks the flags turn on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Verity,
    Verification,
}

impl Check {
    pub const ALL: [Check; 2] = [Check::Verity, Check::Verification];

    pub fn name(self) -> &'static str {
        match self {
            Check::Verity => "verity",
            Check::Verification => "verification",
        }
    }

    /// The flag in the header that turns it off.
    fn off(self) -> u32 {
        match self {
            Check::Verity => 1 << 0,
            Check::Verification => 1 << 1,
        }
    }

    /// The check a name from a command line or a setting means, such as
    /// `verity` or `verification`.
    pub fn named(name: &str) -> Option<Check> {
        Check::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// Where a slot's top-level vbmeta image is: the partition holding it, and
/// where in that partition it starts and how long it is. A phone with a
/// vbmeta partition keeps it whole at the partition's start; one without
/// keeps it in the boot partition, where that partition's footer says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub path: PathBuf,
    pub at: u64,
    pub len: u64,
}

/// What a slot's verified boot stands at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub verity: bool,
    pub verification: bool,
    pub rollback_index: u64,
}

impl State {
    pub fn is_on(&self, check: Check) -> bool {
        match check {
            Check::Verity => self.verity,
            Check::Verification => self.verification,
        }
    }
}

/// The slot's vbmeta image, `suffix` naming the slot as `_a` or `_b` and
/// empty on a phone with one slot.
pub fn image(by_name: &Path, suffix: &str) -> Result<Image> {
    let vbmeta = by_name.join(format!("vbmeta{suffix}"));
    if vbmeta.exists() {
        let len = vbmeta.metadata().with_context(|| format!("stat {}", vbmeta.display()))?.len();
        return Ok(Image { path: vbmeta, at: 0, len });
    }
    let boot = by_name.join(format!("boot{suffix}"));
    let mut file = File::open(&boot).map_err(|e| about(&boot, e))?;
    let mut footer = [0; FOOTER_LEN];
    file.seek(SeekFrom::End(-(FOOTER_LEN as i64))).and_then(|_| file.read_exact(&mut footer)).map_err(|e| about(&boot, e))?;
    if !footer.starts_with(FOOTER_MAGIC) {
        bail!("there is no {}, and {} does not end in a vbmeta footer", vbmeta.display(), boot.display());
    }
    let at = u64::from_be_bytes(footer[VBMETA_AT..VBMETA_AT + 8].try_into().expect("eight bytes"));
    let len = u64::from_be_bytes(footer[VBMETA_SIZE_AT..VBMETA_SIZE_AT + 8].try_into().expect("eight bytes"));
    Ok(Image { path: boot, at, len })
}

/// What the slot's verified boot stands at.
pub fn state(by_name: &Path, suffix: &str) -> Result<State> {
    let found = image(by_name, suffix)?;
    let header = read_header(&mut File::open(&found.path).map_err(|e| about(&found.path, e))?, &found)?;
    let flags = flags(&header);
    Ok(State {
        verity: flags & Check::Verity.off() == 0,
        verification: flags & Check::Verification.off() == 0,
        rollback_index: rollback_index(&header),
    })
}

/// Whether the bootloader is locked, which it says in a property of its
/// own. A locked bootloader turns away a slot whose vbmeta image has been
/// changed.
pub fn locked() -> bool {
    #[cfg(target_os = "android")]
    {
        skyward_sys::prop("ro.boot.vbmeta.device_state").as_deref() == Some("locked")
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

/// Turn `check` on or off in the slot's vbmeta image, leaving the rest of
/// the header as it was. A locked bootloader's image changes only when
/// `force` says so, since the slot may not start afterwards.
pub fn set(by_name: &Path, suffix: &str, check: Check, on: bool, force: bool) -> Result<()> {
    if locked() && !force {
        bail!("the bootloader is locked, and a locked bootloader does not boot a slot whose vbmeta image has been changed");
    }
    let found = image(by_name, suffix)?;
    let mut file = OpenOptions::new().read(true).write(true).open(&found.path).map_err(|e| about(&found.path, e))?;
    let mut header = read_header(&mut file, &found)?;
    let flags = match on {
        true => flags(&header) & !check.off(),
        false => flags(&header) | check.off(),
    };
    header[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&flags.to_be_bytes());
    file.seek(SeekFrom::Start(found.at))
        .and_then(|_| file.write_all(&header))
        .and_then(|()| file.sync_all())
        .map_err(|e| about(&found.path, e))
}

/// Write the slot's vbmeta image to `to`, and say how many bytes it took.
/// The copy is the whole image, the rollback index in it included, so that
/// restoring it puts the slot back exactly where it stood.
pub fn backup(by_name: &Path, suffix: &str, to: &Path) -> Result<u64> {
    let found = image(by_name, suffix)?;
    let mut file = File::open(&found.path).map_err(|e| about(&found.path, e))?;
    let mut bytes = vec![0; usize::try_from(found.len).context("the image is longer than this program can hold")?];
    file.seek(SeekFrom::Start(found.at)).and_then(|_| file.read_exact(&mut bytes)).map_err(|e| about(&found.path, e))?;
    if !bytes.starts_with(MAGIC) {
        bail!("{} holds no vbmeta header {} bytes in", found.path.display(), found.at);
    }
    if let Some(parent) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
    }
    std::fs::write(to, &bytes).with_context(|| format!("write {}", to.display()))?;
    Ok(found.len)
}

/// Put the vbmeta image `from` holds back into the slot's partition, once it
/// is one and its rollback index is not below the one there now: the
/// bootloader refuses a slot that goes back below the index it has seen, so
/// such a restore would leave the phone unable to start.
pub fn restore(by_name: &Path, suffix: &str, from: &Path) -> Result<()> {
    let bytes = std::fs::read(from).with_context(|| format!("read {}", from.display()))?;
    let header = header_of(&bytes, from)?;
    let found = image(by_name, suffix)?;
    if bytes.len() as u64 > found.len {
        bail!("{} is {} bytes, longer than the {} the slot's image is", from.display(), bytes.len(), found.len);
    }
    let current = state(by_name, suffix)?;
    let theirs = rollback_index(&header);
    if theirs < current.rollback_index {
        bail!(
            "{} holds rollback index {theirs}, below the {} the slot has reached; the bootloader would not start it",
            from.display(),
            current.rollback_index
        );
    }
    let mut file = OpenOptions::new().write(true).open(&found.path).map_err(|e| about(&found.path, e))?;
    file.seek(SeekFrom::Start(found.at))
        .and_then(|_| file.write_all(&bytes))
        .and_then(|()| file.sync_all())
        .map_err(|e| about(&found.path, e))
}

/// The unit avbtool lays an image, and the vbmeta image after it, out in.
const BLOCK: u64 = 4096;

/// `image` laid over the start of the `partition` it fills, which ended in
/// the vbmeta footer at its end: the image, the vbmeta image the footer
/// named carried along to where the image now ends, and the footer back at
/// the partition's end, naming the image's new length and where its vbmeta
/// image went.
///
/// The vbmeta image itself goes over as it was, digest and signature
/// included, so an image that has been signed stays as signed as it was,
/// and one that has not stays as unsigned: a bootloader that checks it
/// turns the image away either way, which an unlocked one does not. A
/// partition written whole rather than patched in place needs this, since
/// the footer's own place and what it points at both move with the image.
pub fn refoot(partition: &[u8], image: &[u8]) -> Result<Vec<u8>> {
    let end = partition.len();
    let footer_at = end.checked_sub(FOOTER_LEN).context("the partition is shorter than a footer")?;
    let footer = &partition[footer_at..];
    if !footer.starts_with(FOOTER_MAGIC) {
        bail!("the partition does not end in a vbmeta footer, so there is none to move along");
    }
    let at = word(footer, VBMETA_AT);
    let len = word(footer, VBMETA_SIZE_AT);
    let from = usize::try_from(at).context("the vbmeta image starts past what a buffer holds")?;
    let len = usize::try_from(len).context("the vbmeta image is longer than a buffer holds")?;
    let vbmeta = partition.get(from..from + len).context("the vbmeta image runs past the end of the partition")?;
    let at = u64::try_from(image.len()).context("the image is longer than a partition can be")?.next_multiple_of(BLOCK);
    let room = u64::try_from(end - FOOTER_LEN).context("the partition is longer than a partition can be")?;
    let fits = at.checked_add(len as u64).filter(|last| *last <= room);
    if fits.is_none() {
        bail!("a {} byte image leaves no room for its vbmeta image and footer in a {end} byte partition", image.len());
    }
    let mut out = Vec::with_capacity(end);
    out.extend_from_slice(image);
    out.resize(at as usize, 0);
    out.extend_from_slice(vbmeta);
    out.resize(end - FOOTER_LEN, 0);
    let mut footer = footer.to_vec();
    footer[12..20].copy_from_slice(&(image.len() as u64).to_be_bytes());
    footer[VBMETA_AT..VBMETA_AT + 8].copy_from_slice(&at.to_be_bytes());
    out.extend_from_slice(&footer);
    out.resize(end, 0);
    Ok(out)
}

/// The big-endian 64-bit word `bytes` holds `at` bytes in.
fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

fn read_header(file: &mut File, found: &Image) -> Result<[u8; HEADER_LEN]> {
    let mut header = [0; HEADER_LEN];
    file.seek(SeekFrom::Start(found.at)).and_then(|_| file.read_exact(&mut header)).map_err(|e| about(&found.path, e))?;
    if !header.starts_with(MAGIC) {
        bail!("{} holds no vbmeta header {} bytes in", found.path.display(), found.at);
    }
    Ok(header)
}

/// `bytes` as a vbmeta header, `path` naming where it came from.
fn header_of(bytes: &[u8], path: &Path) -> Result<[u8; HEADER_LEN]> {
    if bytes.len() < HEADER_LEN || !bytes.starts_with(MAGIC) {
        bail!("{} holds no vbmeta header", path.display());
    }
    let mut header = [0; HEADER_LEN];
    header.copy_from_slice(&bytes[..HEADER_LEN]);
    Ok(header)
}

fn flags(header: &[u8; HEADER_LEN]) -> u32 {
    u32::from_be_bytes(header[FLAGS_AT..FLAGS_AT + 4].try_into().expect("four bytes"))
}

fn rollback_index(header: &[u8; HEADER_LEN]) -> u64 {
    u64::from_be_bytes(header[ROLLBACK_AT..ROLLBACK_AT + 8].try_into().expect("eight bytes"))
}

/// `e`, saying which partition it came from.
fn about(path: &Path, e: std::io::Error) -> anyhow::Error {
    anyhow!("{}: {e}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vbmeta image whose flags are `flags` and whose rollback index is
    /// `index`: its header, and the authentication block after it, which
    /// changing the flags leaves as it is.
    fn vbmeta(flags: u32, index: u64) -> Vec<u8> {
        let mut image = vec![0u8; 256 + 64];
        image[..4].copy_from_slice(b"AVB0");
        image[ROLLBACK_AT..ROLLBACK_AT + 8].copy_from_slice(&index.to_be_bytes());
        image[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&flags.to_be_bytes());
        image[128..141].copy_from_slice(b"avbtool 1.3.0");
        for (i, b) in image[256..].iter_mut().enumerate() {
            *b = i as u8 + 1;
        }
        image
    }

    fn phone(dir: &Path, suffix: &str, image: &[u8]) -> PathBuf {
        let path = dir.join(format!("vbmeta{suffix}"));
        std::fs::write(&path, image).unwrap();
        path
    }

    #[test]
    fn the_state_is_the_two_flags_and_the_rollback_index() {
        let dir = tempfile::tempdir().unwrap();
        phone(dir.path(), "_a", &vbmeta(0, 7));
        let now = state(dir.path(), "_a").unwrap();
        assert_eq!(now, State { verity: true, verification: true, rollback_index: 7 });
        assert!(now.is_on(Check::Verity) && now.is_on(Check::Verification));
        phone(dir.path(), "_b", &vbmeta(3, 9));
        assert_eq!(state(dir.path(), "_b").unwrap(), State { verity: false, verification: false, rollback_index: 9 });
    }

    #[test]
    fn a_check_turns_off_and_on_again_leaving_the_rest_of_the_header_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = phone(dir.path(), "_a", &vbmeta(0, 7));
        set(dir.path(), "_a", Check::Verity, false, false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vbmeta(1, 7), "the verity flag and nothing else");
        set(dir.path(), "_a", Check::Verification, false, false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vbmeta(3, 7));
        set(dir.path(), "_a", Check::Verity, true, false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vbmeta(2, 7));
        set(dir.path(), "_a", Check::Verification, true, false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vbmeta(0, 7), "back as it was");
    }

    #[test]
    fn a_phone_with_one_slot_names_none() {
        let dir = tempfile::tempdir().unwrap();
        phone(dir.path(), "", &vbmeta(2, 0));
        assert_eq!(state(dir.path(), "").unwrap(), State { verity: true, verification: false, rollback_index: 0 });
        set(dir.path(), "", Check::Verification, true, false).unwrap();
        assert!(state(dir.path(), "").unwrap().verification);
    }

    #[test]
    fn without_a_vbmeta_partition_the_image_is_where_the_boot_partition_s_footer_says() {
        let dir = tempfile::tempdir().unwrap();
        let boot = dir.path().join("boot_b");
        let partition = |flags: u32| {
            let (kernel, image) = (vec![0x11u8; 4096], vbmeta(flags, 3));
            let mut boot = kernel.clone();
            boot.extend_from_slice(&image);
            boot.resize(4096 * 3, 0);
            let mut footer = b"AVBf".to_vec();
            footer.extend_from_slice(&1u32.to_be_bytes());
            footer.extend_from_slice(&0u32.to_be_bytes());
            footer.extend_from_slice(&(kernel.len() as u64).to_be_bytes());
            footer.extend_from_slice(&4096u64.to_be_bytes());
            footer.extend_from_slice(&(image.len() as u64).to_be_bytes());
            footer.resize(64, 0);
            let end = boot.len() - 64;
            boot[end..].copy_from_slice(&footer);
            boot
        };
        std::fs::write(&boot, partition(0)).unwrap();
        assert_eq!(image(dir.path(), "_b").unwrap(), Image { path: boot.clone(), at: 4096, len: 320 });
        assert_eq!(state(dir.path(), "_b").unwrap(), State { verity: true, verification: true, rollback_index: 3 });
        set(dir.path(), "_b", Check::Verity, false, false).unwrap();
        assert_eq!(std::fs::read(&boot).unwrap(), partition(1));
    }

    #[test]
    fn a_backup_is_the_whole_image_and_comes_back_over_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = phone(dir.path(), "_a", &vbmeta(0, 4));
        let copy = dir.path().join("kept/vbmeta.img");
        assert_eq!(backup(dir.path(), "_a", &copy).unwrap(), 320);
        assert_eq!(std::fs::read(&copy).unwrap(), vbmeta(0, 4));
        set(dir.path(), "_a", Check::Verification, false, false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vbmeta(2, 4));
        restore(dir.path(), "_a", &copy).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vbmeta(0, 4), "as the backup had it");
    }

    #[test]
    fn a_backup_below_the_rollback_index_the_slot_has_reached_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = phone(dir.path(), "_a", &vbmeta(0, 9));
        let older = dir.path().join("older.img");
        std::fs::write(&older, vbmeta(0, 8)).unwrap();
        let why = restore(dir.path(), "_a", &older).unwrap_err().to_string();
        assert!(why.contains("rollback index 8"), "{why}");
        assert_eq!(std::fs::read(&path).unwrap(), vbmeta(0, 9), "nothing written");
        std::fs::write(&older, vbmeta(0, 9)).unwrap();
        restore(dir.path(), "_a", &older).unwrap();
        std::fs::write(&older, vbmeta(0, 10)).unwrap();
        restore(dir.path(), "_a", &older).unwrap();
        assert_eq!(state(dir.path(), "_a").unwrap().rollback_index, 10, "a newer index goes back in");
    }

    #[test]
    fn what_holds_no_vbmeta_image_is_refused_and_stays_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let why = state(dir.path(), "_a").unwrap_err().to_string();
        assert!(why.contains("No such file") || why.contains("vbmeta footer"), "{why}");
        std::fs::write(dir.path().join("boot_a"), vec![0u8; 8192]).unwrap();
        assert!(set(dir.path(), "_a", Check::Verity, false, false).is_err(), "a boot partition without a footer");
        let other = b"ANDROID!".repeat(64);
        std::fs::write(dir.path().join("vbmeta_a"), &other).unwrap();
        let why = set(dir.path(), "_a", Check::Verification, false, false).unwrap_err().to_string();
        assert!(why.contains("holds no vbmeta header"), "{why}");
        assert_eq!(std::fs::read(dir.path().join("vbmeta_a")).unwrap(), other, "nothing written");
    }

    #[test]
    fn a_check_is_named_as_a_command_line_names_it() {
        assert_eq!(Check::named("verity"), Some(Check::Verity));
        assert_eq!(Check::named("verification"), Some(Check::Verification));
        assert_eq!(Check::named("dm-verity"), None);
    }

    /// A `size`-byte partition holding `image`, its vbmeta image from the
    /// next block on, and the footer naming both at its end, as avbtool
    /// lays one out.
    fn footed(image: &[u8], vbmeta: &[u8], size: usize) -> Vec<u8> {
        let at = image.len().next_multiple_of(4096);
        let mut out = image.to_vec();
        out.resize(at, 0);
        out.extend_from_slice(vbmeta);
        out.resize(size - FOOTER_LEN, 0);
        let mut footer = FOOTER_MAGIC.to_vec();
        footer.extend_from_slice(&1u32.to_be_bytes());
        footer.extend_from_slice(&0u32.to_be_bytes());
        for n in [image.len(), at, vbmeta.len()] {
            footer.extend_from_slice(&(n as u64).to_be_bytes());
        }
        footer.resize(FOOTER_LEN, 0);
        out.extend_from_slice(&footer);
        out
    }

    #[test]
    fn an_image_written_whole_carries_the_vbmeta_image_its_footer_named_along() {
        let (size, old_len, new_len) = (8 << 20, 2592768, 3067904);
        let old = footed(&vec![b'S'; old_len], &vbmeta(0, 5), size);
        let image = vec![b'N'; new_len];
        let got = refoot(&old, &image).unwrap();
        assert_eq!(got.len(), size, "the partition whole");
        assert_eq!(got[..new_len], image[..], "the image at its start");
        assert_eq!(&got[new_len..new_len + 320], &vbmeta(0, 5)[..], "the vbmeta image as it was");
        assert!(got[new_len + 320..size - FOOTER_LEN].iter().all(|&b| b == 0), "zeros between");
        let footer = &got[size - FOOTER_LEN..];
        let mut want = old[size - FOOTER_LEN..].to_vec();
        want[12..20].copy_from_slice(&(new_len as u64).to_be_bytes());
        want[VBMETA_AT..VBMETA_AT + 8].copy_from_slice(&(new_len as u64).to_be_bytes());
        assert_eq!(footer, &want[..], "the footer with the image's new place in it");
    }

    #[test]
    fn an_image_that_does_not_fill_its_last_block_has_its_vbmeta_image_on_the_next() {
        let size = 16384;
        let old = footed(&vec![b'S'; 4096], &vbmeta(0, 1), size);
        let got = refoot(&old, &vec![b'N'; 5000]).unwrap();
        let footer = &got[size - FOOTER_LEN..];
        assert_eq!(word(footer, 12), 5000, "the image's own length");
        assert_eq!(word(footer, VBMETA_AT), 8192, "where the vbmeta image went");
        assert_eq!(word(footer, VBMETA_SIZE_AT), 320);
        assert_eq!(&got[8192..8192 + 320], &vbmeta(0, 1)[..]);
        assert!(got[5000..8192].iter().all(|&b| b == 0));
    }

    #[test]
    fn an_image_that_leaves_no_room_for_its_vbmeta_image_and_footer_is_refused() {
        let old = footed(&vec![b'S'; 4096], &vbmeta(0, 1), 16384);
        assert!(refoot(&old, &vec![b'N'; 12000]).is_ok(), "12000 bytes and its vbmeta image inside 16320");
        assert!(refoot(&old, &vec![b'N'; 16000]).is_err());
    }

    #[test]
    fn a_partition_that_does_not_end_in_a_footer_is_refused() {
        let why = refoot(&vec![0; 8192], &vec![b'N'; 4096]).unwrap_err().to_string();
        assert!(why.contains("does not end in a vbmeta footer"), "{why}");
        assert!(refoot(&[0; 32], &[]).is_err(), "shorter than a footer");
    }
}
