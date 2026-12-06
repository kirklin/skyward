//! A system packed to be installed beside the installed one: a zip holding
//! what the system is in `system.toml`, the boot image whose kernel starts
//! it, and the image of its root filesystem, which the recovery writes into
//! an area of the data partition and mounts there.
//!
//! What the root comes from is an image, or a package that holds one: an
//! OTA package, whose `system` and `boot` are taken out of its payload, or
//! a card-flash zip, whose `system.img` is taken as it lies. Either way it
//! is laid out the one way a package takes it, as a plain filesystem image:
//! what comes out of a payload already is one, and a card-flash zip's may
//! be sparse, which is expanded here, since the recovery copies the image
//! into its area as it is and reads no framing of its own.

use android_sparse_image::{ChunkHeader, ChunkType, FileHeader, CHUNK_HEADER_BYTES_LEN, FILE_HEADER_BYTES_LEN, HEADER_MAGIC};
use anyhow::{bail, ensure, Context, Result};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// What a package holds, by the names the recovery reads them as.
pub const MANIFEST: &str = "system.toml";
const BOOT: &str = "boot.img";
const ROOT: &str = "rootfs.img";

/// What a card-flash zip holds its system in, as one of the two ways it
/// does: the image itself, or the block image its transfer list lays out.
const SYSTEM_IMAGE: &str = "system.img";

/// What an OTA package holds, and the partitions of it a system is made
/// from: the one its root is, and the one its kernel is.
const PAYLOAD: &str = "payload.bin";
const SYSTEM_PARTITION: &str = "system";
const BOOT_PARTITION: &str = "boot";

/// What a boot image starts with, whichever of its versions it is.
const BOOT_MAGIC: &[u8] = b"ANDROID!";
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

/// The filesystems Android puts on a logical partition each keep a
/// superblock 1024 bytes in. Those of erofs and f2fs start with their magic
/// number, and ext4 keeps its own 56 bytes further on; all three are
/// little-endian.
const EROFS_MAGIC: (usize, &[u8]) = (1024, &[0xe2, 0xe1, 0xf5, 0xe0]);
const F2FS_MAGIC: (usize, &[u8]) = (1024, &[0x10, 0x20, 0xf5, 0xf2]);
const EXT4_MAGIC: (usize, &[u8]) = (1080, &[0x53, 0xef]);

/// How much of an image is read to tell what filesystem it holds.
const HEAD: usize = 2048;

const CHUNK: usize = 1 << 20;

/// What a package was made of, for the command to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub filesystem: String,
    /// The bytes the root image takes.
    pub root: u64,
    /// The bytes the boot image takes.
    pub boot: u64,
}

/// What the package is told of the system, each part taken from the root
/// image or from the file's own name where it is not named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    pub id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub filesystem: Option<String>,
    pub init: Option<String>,
    pub minimum: Option<u64>,
}

/// Pack the system `from` holds, with the kernel of `boot` where it is
/// named and of the package itself where it is not, into the zip at `out`.
pub fn pack(from: &Path, boot: Option<&Path>, named: &Named, out: &Path) -> Result<Packed> {
    ensure!(from.exists(), "{} is not there", from.display());
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
    // Taken out beside where it goes, so the package is written whole or
    // not at all.
    let work = tempfile::Builder::new().prefix(".system").tempdir_in(parent).with_context(|| format!("make a folder in {}", parent.display()))?;
    let (root, held) = take(from, work.path())?;
    let boot = match boot {
        Some(path) => path.to_path_buf(),
        None => held.with_context(|| format!("{} holds no boot image, and none was named", from.display()))?,
    };
    let root_len = root.metadata().with_context(|| format!("stat {}", root.display()))?.len();
    let boot_len = boot.metadata().with_context(|| format!("stat {}", boot.display()))?.len();
    ensure!(root_len > 0, "{} is empty", root.display());
    ensure!(boot_len > 0, "{} is empty", boot.display());
    check_boot(&boot)?;
    let filesystem = match &named.filesystem {
        Some(name) => name.clone(),
        None => filesystem_of(&root).with_context(|| format!("{} holds no filesystem read here", root.display()))?,
    };
    let id = named.id.clone().unwrap_or_else(|| id_of(from));
    let name = named.name.clone().unwrap_or_else(|| id.clone());
    let version = named.version.clone().unwrap_or_else(|| "1".into());
    let told = Manifest { id: &id, name: &name, version: &version, filesystem: &filesystem, init: named.init.as_deref(), minimum: named.minimum };
    check(&told)?;
    write_zip(&manifest(&told), &boot, &root, out)?;
    Ok(Packed { id, name, version, filesystem, root: root_len, boot: boot_len })
}

/// Check what the manifest is to say against what the recovery takes of
/// one, so that a package it would refuse is refused here, where the
/// system can be packed again.
fn check(m: &Manifest<'_>) -> Result<()> {
    let id_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-_".contains(c);
    ensure!(!m.id.is_empty() && m.id.len() <= 32 && m.id.chars().all(id_char), "the system's id {:?} is not 1 to 32 of a-z, 0-9 and .-_", m.id);
    ensure!(m.id != "installed", "the system's id names the installed system");
    ensure!(!m.name.trim().is_empty() && m.name.chars().count() <= 32, "the system's name {:?} is not 1 to 32 characters", m.name);
    ensure!(m.version.chars().count() <= 32, "the system's version {:?} is longer than 32 characters", m.version);
    ensure!(!m.filesystem.is_empty() && m.filesystem.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()), "the filesystem {:?} is no kernel's name of one", m.filesystem);
    if let Some(init) = m.init {
        ensure!(init.starts_with('/'), "the program the system starts with, {init:?}, is not a full path");
    }
    Ok(())
}

/// What the manifest a package carries says of the system.
struct Manifest<'a> {
    id: &'a str,
    name: &'a str,
    version: &'a str,
    filesystem: &'a str,
    init: Option<&'a str>,
    minimum: Option<u64>,
}

/// The manifest as the recovery reads it: the fields `system.toml` takes,
/// and nothing else, since a field it does not know is a package it
/// refuses.
fn manifest(m: &Manifest<'_>) -> String {
    let mut text = format!("id = {:?}\nname = {:?}\nversion = {:?}\nfilesystem = {:?}\n", m.id, m.name, m.version, m.filesystem);
    if let Some(init) = m.init {
        text.push_str(&format!("init = {init:?}\n"));
    }
    if let Some(minimum) = m.minimum {
        text.push_str(&format!("minimum = {minimum}\n"));
    }
    text
}

/// The package, written with its three parts in the order the recovery
/// reads them, each stored rather than deflated: the images are written
/// into the phone as they are, and taking them apart again to read them is
/// time the install spends for nothing.
fn write_zip(manifest: &str, boot: &Path, root: &Path, out: &Path) -> Result<()> {
    let file = File::create(out).with_context(|| format!("make {}", out.display()))?;
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true);
    zip.start_file(MANIFEST, options).context("start the manifest")?;
    zip.write_all(manifest.as_bytes()).context("write the manifest")?;
    for (name, path) in [(BOOT, boot), (ROOT, root)] {
        zip.start_file(name, options).with_context(|| format!("start {name}"))?;
        let mut from = File::open(path).with_context(|| format!("open {}", path.display()))?;
        io::copy(&mut from, &mut zip).with_context(|| format!("write {name}"))?;
    }
    let mut file = zip.finish().context("finish the package")?;
    file.flush().context("write the package")?;
    file.get_ref().sync_all().with_context(|| format!("sync {}", out.display()))
}

/// The root image `from` holds, laid out plain in `work`, and the boot
/// image the package held beside it where it held one.
fn take(from: &Path, work: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    let mut file = File::open(from).with_context(|| format!("open {}", from.display()))?;
    let mut head = [0u8; 4];
    file.read_exact(&mut head).with_context(|| format!("read {}", from.display()))?;
    if head != ZIP_MAGIC {
        let root = work.join(ROOT);
        lay(&mut file, &root)?;
        return Ok((root, None));
    }
    file.seek(SeekFrom::Start(0)).with_context(|| format!("rewind {}", from.display()))?;
    let mut zip = ZipArchive::new(BufReader::with_capacity(CHUNK, file)).with_context(|| format!("read {} as a zip", from.display()))?;
    if zip.index_for_name(PAYLOAD).is_some() {
        return take_payload(from, work);
    }
    let boot = match zip.index_for_name(BOOT) {
        Some(_) => {
            let to = work.join(BOOT);
            let mut entry = zip.by_name(BOOT).context("open the package's boot image")?;
            let mut out = File::create(&to).with_context(|| format!("make {}", to.display()))?;
            io::copy(&mut entry, &mut out).context("take the boot image out")?;
            Some(to)
        }
        None => None,
    };
    if zip.index_for_name(SYSTEM_IMAGE).is_none() {
        let held: Vec<String> = zip.file_names().map(str::to_string).collect();
        bail!("{} holds no {SYSTEM_IMAGE}, and no {PAYLOAD}; it holds {}", from.display(), held.join(", "));
    }
    let to = work.join(ROOT);
    let mut entry = zip.by_name(SYSTEM_IMAGE).context("open the package's root image")?;
    let mut out = BufWriter::new(File::create(&to).with_context(|| format!("make {}", to.display()))?);
    expand(&mut entry, &mut out).context("lay the root image out")?;
    out.flush().context("write the root image")?;
    out.get_ref().sync_all().with_context(|| format!("sync {}", to.display()))?;
    Ok((to, boot))
}

/// The `system` and `boot` partitions of the OTA package at `from`, taken
/// out of its payload and laid out in `work`.
fn take_payload(from: &Path, work: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    let payload = unpayload::Payload::open(from).with_context(|| format!("open the payload of {}", from.display()))?;
    let options = unpayload::ExtractOptions {
        output_dir: work.to_path_buf(),
        partitions: vec![SYSTEM_PARTITION.to_string(), BOOT_PARTITION.to_string()],
        ..Default::default()
    };
    let taken = payload.extract(&options, &|_| {}).with_context(|| {
        format!("take the {SYSTEM_PARTITION} and {BOOT_PARTITION} partitions out of {}", from.display())
    })?;
    let find = |name: &str| taken.iter().find(|image| image.partition == name).map(|image| image.path.clone());
    let root = find(SYSTEM_PARTITION).with_context(|| format!("{} holds no {SYSTEM_PARTITION} partition", from.display()))?;
    Ok((root, find(BOOT_PARTITION)))
}

/// The image `from` holds written to `to` as it is, with Android's sparse
/// framing expanded where it is in it.
fn lay(from: &mut (impl Read + Seek), to: &Path) -> Result<()> {
    from.seek(SeekFrom::Start(0)).context("rewind the image")?;
    let mut out = BufWriter::new(File::create(to).with_context(|| format!("make {}", to.display()))?);
    expand(from, &mut out).with_context(|| format!("lay {} out", to.display()))?;
    out.flush().context("write the image")?;
    out.get_ref().sync_all().with_context(|| format!("sync {}", to.display()))
}

/// Copy `from` into `to`, a chunk at a time, expanding the sparse framing
/// Android writes an image too large for its partition in.
fn expand(from: &mut impl Read, to: &mut impl Write) -> Result<()> {
    let mut start = [0u8; FILE_HEADER_BYTES_LEN];
    from.read_exact(&mut start).context("read the image's first bytes")?;
    if u32::from_le_bytes(start[..4].try_into().expect("four bytes")) != HEADER_MAGIC {
        to.write_all(&start).context("write the image")?;
        io::copy(from, to).context("copy the image")?;
        return Ok(());
    }
    let header = FileHeader::from_bytes(&start).context("read the sparse image's header")?;
    let block = u64::from(header.block_size.get());
    let mut buf = vec![0u8; CHUNK];
    for _ in 0..header.chunks {
        let mut raw = [0u8; CHUNK_HEADER_BYTES_LEN];
        from.read_exact(&mut raw).context("read a chunk's header")?;
        let chunk = ChunkHeader::from_bytes(&raw).context("read a chunk's header")?;
        let len = u64::from(chunk.chunk_size) * block;
        match chunk.chunk_type {
            ChunkType::Raw => copy(from, to, len, &mut buf)?,
            ChunkType::Fill => {
                let mut fill = [0u8; 4];
                from.read_exact(&mut fill).context("read a fill chunk's bytes")?;
                fill_with(to, fill, len, &mut buf)?;
            }
            // What the image leaves out is nothing a filesystem keeps, so
            // the zeros are as good as any other bytes would be.
            ChunkType::DontCare => fill_with(to, [0u8; 4], len, &mut buf)?,
            ChunkType::Crc32 => {
                let mut crc = [0u8; 4];
                from.read_exact(&mut crc).context("read a checksum chunk")?;
            }
        }
    }
    Ok(())
}

/// `len` bytes of `from` into `to`.
fn copy(from: &mut impl Read, to: &mut impl Write, len: u64, buf: &mut [u8]) -> Result<()> {
    let mut left = len;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        from.read_exact(&mut buf[..n]).context("read the image")?;
        to.write_all(&buf[..n]).context("write the image")?;
        left -= n as u64;
    }
    Ok(())
}

/// `len` bytes of `fill`, over and over, into `to`.
fn fill_with(to: &mut impl Write, fill: [u8; 4], len: u64, buf: &mut [u8]) -> Result<()> {
    let mut left = len;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        for (at, byte) in buf[..n].iter_mut().enumerate() {
            *byte = fill[at % 4];
        }
        to.write_all(&buf[..n]).context("write the image")?;
        left -= n as u64;
    }
    Ok(())
}

/// The filesystem the image at `path` holds, as the kernel names it.
fn filesystem_of(path: &Path) -> Result<String> {
    let mut head = vec![0u8; HEAD];
    File::open(path).with_context(|| format!("open {}", path.display()))?.read_exact(&mut head).context("read the image's first bytes")?;
    for (magic, name) in [(EROFS_MAGIC, "erofs"), (F2FS_MAGIC, "f2fs"), (EXT4_MAGIC, "ext4")] {
        if head.get(magic.0..magic.0 + magic.1.len()) == Some(magic.1) {
            return Ok(name.into());
        }
    }
    bail!("the image holds no superblock of a filesystem read here")
}

/// Whether `path` is a boot image, by what it starts with.
fn check_boot(path: &Path) -> Result<()> {
    let mut head = [0u8; 8];
    File::open(path).with_context(|| format!("open {}", path.display()))?.read_exact(&mut head).with_context(|| format!("read {}", path.display()))?;
    ensure!(head == BOOT_MAGIC, "{} is no boot image: it starts {:02x?}, where a boot image starts {BOOT_MAGIC:02x?}", path.display(), head);
    Ok(())
}

/// The id a system packed from `path` takes: its file's name, in the
/// letters an id may hold, at most 32 of them.
fn id_of(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("system");
    let id: String = stem
        .chars()
        .map(|c| match c.is_ascii_uppercase() {
            true => c.to_ascii_lowercase(),
            false if c.is_ascii_lowercase() || c.is_ascii_digit() || ".-_".contains(c) => c,
            false => '-',
        })
        .take(32)
        .collect();
    match id.is_empty() {
        true => "system".into(),
        false => id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    /// An image whose superblock says it is ext4, `len` bytes long.
    fn ext4(len: usize) -> Vec<u8> {
        let mut image = vec![0u8; len];
        image[EXT4_MAGIC.0..EXT4_MAGIC.0 + 2].copy_from_slice(EXT4_MAGIC.1);
        image
    }

    fn boot(len: usize) -> Vec<u8> {
        let mut image = vec![0u8; len];
        image[..8].copy_from_slice(BOOT_MAGIC);
        image
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            out.start_file(*name, SimpleFileOptions::default()).unwrap();
            out.write_all(bytes).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn a_plain_image_is_packed_with_the_boot_image_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("system.img");
        let kernel = dir.path().join("boot.img");
        std::fs::write(&root, ext4(8192)).unwrap();
        std::fs::write(&kernel, boot(4096)).unwrap();
        let out = dir.path().join("second.zip");
        let packed = pack(&root, Some(&kernel), &Named::default(), &out).unwrap();
        assert_eq!((packed.id.as_str(), packed.filesystem.as_str(), packed.root, packed.boot), ("system", "ext4", 8192, 4096));
        let mut zip = ZipArchive::new(File::open(&out).unwrap()).unwrap();
        let names: Vec<&str> = zip.file_names().collect();
        assert_eq!(names, [MANIFEST, BOOT, ROOT]);
        let mut text = String::new();
        zip.by_name(MANIFEST).unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "id = \"system\"\nname = \"system\"\nversion = \"1\"\nfilesystem = \"ext4\"\n");
        // The images go in as they lie, since the recovery copies them out.
        for (name, len) in [(BOOT, 4096), (ROOT, 8192)] {
            let entry = zip.by_name(name).unwrap();
            assert_eq!((entry.compression(), entry.size()), (CompressionMethod::Stored, len));
        }
    }

    #[test]
    fn a_sparse_image_is_packed_expanded() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("system.img");
        // Four blocks: two of raw bytes, one filled with 0xab, one left
        // out altogether.
        let mut image = Vec::new();
        image.extend_from_slice(&FileHeader { block_size: android_sparse_image::DEFAULT_BLOCKSIZE, blocks: 4, chunks: 3, checksum: 0 }.to_bytes());
        let mut raw = [1u8; 8192];
        raw[EXT4_MAGIC.0..EXT4_MAGIC.0 + 2].copy_from_slice(EXT4_MAGIC.1);
        image.extend_from_slice(&ChunkHeader::new_raw(2, android_sparse_image::DEFAULT_BLOCKSIZE).unwrap().to_bytes());
        image.extend_from_slice(&raw);
        image.extend_from_slice(&ChunkHeader::new_fill(1).to_bytes());
        image.extend_from_slice(&[0xab; 4]);
        image.extend_from_slice(&ChunkHeader::new_dontcare(1).to_bytes());
        std::fs::write(&root, &image).unwrap();
        let kernel = dir.path().join("boot.img");
        std::fs::write(&kernel, boot(4096)).unwrap();
        let out = dir.path().join("second.zip");
        pack(&root, Some(&kernel), &Named::default(), &out).unwrap();
        let mut zip = ZipArchive::new(File::open(&out).unwrap()).unwrap();
        let mut laid = Vec::new();
        zip.by_name(ROOT).unwrap().read_to_end(&mut laid).unwrap();
        assert_eq!(laid.len(), 16384);
        assert_eq!(&laid[..8192], &raw[..]);
        assert_eq!(&laid[8192..12288], &[0xab; 4096][..]);
        assert!(laid[12288..].iter().all(|&b| b == 0), "what the image leaves out reads as zeros");
    }

    #[test]
    fn a_card_flash_zip_gives_up_its_system_and_its_boot_image() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("card.zip");
        std::fs::write(&package, zip_of(&[(SYSTEM_IMAGE, &ext4(8192)), (BOOT, &boot(4096))])).unwrap();
        let out = dir.path().join("second.zip");
        let packed = pack(&package, None, &Named::default(), &out).unwrap();
        assert_eq!((packed.root, packed.boot, packed.filesystem.as_str()), (8192, 4096, "ext4"));
        assert_eq!(packed.id, "card", "the file's own name, in the letters an id may hold");
    }

    #[test]
    fn what_the_package_is_told_of_the_system_is_what_it_is_packed_with() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("gsi.img");
        std::fs::write(&root, ext4(8192)).unwrap();
        let kernel = dir.path().join("boot.img");
        std::fs::write(&kernel, boot(4096)).unwrap();
        let named = Named {
            id: Some("aosp".into()),
            name: Some("AOSP GSI".into()),
            version: Some("14".into()),
            filesystem: Some("erofs".into()),
            init: Some("/system/bin/init".into()),
            minimum: Some(1 << 30),
        };
        let out = dir.path().join("second.zip");
        pack(&root, Some(&kernel), &named, &out).unwrap();
        let mut zip = ZipArchive::new(File::open(&out).unwrap()).unwrap();
        let mut text = String::new();
        zip.by_name(MANIFEST).unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "id = \"aosp\"\nname = \"AOSP GSI\"\nversion = \"14\"\nfilesystem = \"erofs\"\ninit = \"/system/bin/init\"\nminimum = 1073741824\n");
    }

    #[test]
    fn a_package_with_no_root_or_no_boot_image_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("system.img");
        std::fs::write(&root, ext4(8192)).unwrap();
        let out = dir.path().join("second.zip");
        let said = pack(&root, None, &Named::default(), &out).unwrap_err().to_string();
        assert!(said.contains("holds no boot image"), "{said}");
        let kernel = dir.path().join("boot.img");
        std::fs::write(&kernel, [0u8; 4096]).unwrap();
        let said = pack(&root, Some(&kernel), &Named::default(), &out).unwrap_err().to_string();
        assert!(said.contains("is no boot image"), "{said}");
        let empty = dir.path().join("empty.zip");
        std::fs::write(&empty, zip_of(&[("README", b"nothing")])).unwrap();
        let said = pack(&empty, Some(&kernel), &Named::default(), &out).unwrap_err().to_string();
        assert!(said.contains("holds no system.img"), "{said}");
        assert!(!out.exists(), "nothing written for a package that was refused");
    }

    #[test]
    fn what_the_recovery_would_refuse_is_refused_here() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("system.img");
        std::fs::write(&root, ext4(8192)).unwrap();
        let kernel = dir.path().join("boot.img");
        std::fs::write(&kernel, boot(4096)).unwrap();
        let out = dir.path().join("second.zip");
        let with = |named: Named| pack(&root, Some(&kernel), &named, &out).unwrap_err().to_string();
        assert!(with(Named { id: Some("Bad Id".into()), ..Default::default() }).contains("is not 1 to 32 of a-z, 0-9 and .-_"));
        assert!(with(Named { id: Some("installed".into()), ..Default::default() }).contains("names the installed system"));
        assert!(with(Named { name: Some("x".repeat(33)), ..Default::default() }).contains("is not 1 to 32 characters"));
        assert!(with(Named { filesystem: Some("EXT4".into()), ..Default::default() }).contains("is no kernel's name of one"));
        assert!(with(Named { init: Some("sbin/init".into()), ..Default::default() }).contains("is not a full path"));
        assert!(!out.exists(), "nothing written for a package that was refused");
    }

    #[test]
    fn an_id_is_made_of_a_file_s_name_in_the_letters_one_may_hold() {
        assert_eq!(id_of(Path::new("AOSP GSI 14.zip")), "aosp-gsi-14");
        assert_eq!(id_of(Path::new("/tmp/system.img")), "system");
        assert_eq!(id_of(Path::new("x")), "x");
        assert_eq!(id_of(Path::new("图像.img")), "--", "what an id may not hold becomes a dash, a character at a time");
    }

    #[test]
    fn the_filesystem_is_read_from_the_superblock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image");
        let mut image = vec![0u8; HEAD];
        image[EROFS_MAGIC.0..EROFS_MAGIC.0 + 4].copy_from_slice(EROFS_MAGIC.1);
        std::fs::write(&path, &image).unwrap();
        assert_eq!(filesystem_of(&path).unwrap(), "erofs");
        image[EROFS_MAGIC.0..EROFS_MAGIC.0 + 4].fill(0);
        image[F2FS_MAGIC.0..F2FS_MAGIC.0 + 4].copy_from_slice(F2FS_MAGIC.1);
        std::fs::write(&path, &image).unwrap();
        assert_eq!(filesystem_of(&path).unwrap(), "f2fs");
        std::fs::write(&path, vec![0u8; HEAD]).unwrap();
        assert!(filesystem_of(&path).is_err());
    }
}
