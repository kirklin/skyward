use abootimg_oxide::{binrw::io::Cursor, Header, HeaderV0, HeaderV0Versioned, HeaderV3, OsVersionPatch};
use anyhow::{anyhow, ensure, Context, Result};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::Path;

/// The page size of headers version 3 and 4, which hold none of their own.
const PAGE: usize = 4096;

/// An Android boot image (`boot`, `init_boot`, `recovery`) split into its
/// header and the parts after it.
///
/// Headers version 3 and 4 carry a kernel and a ramdisk. Headers version 0
/// to 2, which phones that launched before Android 11 keep in `boot` and
/// `recovery`, carry as well a second-stage loader, and from version 1 the
/// recovery's own device tree overlays (DTBO) and from version 2 its device
/// tree (DTB). Those three are empty in an image of the newer kind.
pub struct BootImage {
    pub header: Header,
    pub kernel: Vec<u8>,
    pub ramdisk: Vec<u8>,
    pub second: Vec<u8>,
    pub recovery_dtbo: Vec<u8>,
    pub dtb: Vec<u8>,
}

fn section(bytes: &[u8], at: usize, len: u32, what: &str) -> Result<Vec<u8>> {
    let end = at.checked_add(len as usize).ok_or_else(|| anyhow!("{what} runs past the end of the image"))?;
    bytes.get(at..end).map(<[u8]>::to_vec).ok_or_else(|| anyhow!("{what} runs past the end of the image"))
}

/// Where each part of an image with a header version 0 to 2 starts, as
/// AOSP's mkbootimg lays them out: one after the other from the page after
/// the header, each padded to the image's page size.
struct Layout {
    kernel: usize,
    ramdisk: usize,
    second: usize,
    recovery_dtbo: usize,
    dtb: usize,
    end: usize,
}

impl Layout {
    fn of(page: usize, kernel: usize, ramdisk: usize, second: usize, recovery_dtbo: usize, dtb: usize) -> Self {
        let up = |n: usize| n.div_ceil(page) * page;
        let k = page;
        let r = k + up(kernel);
        let s = r + up(ramdisk);
        let d = s + up(second);
        let t = d + up(recovery_dtbo);
        Layout { kernel: k, ramdisk: r, second: s, recovery_dtbo: d, dtb: t, end: t + up(dtb) }
    }
}

/// The sizes a version 1 or 2 header gives the recovery DTBO and the DTB,
/// and the DTBO's offset in the image, which the field of the library
/// names an address.
fn legacy_sizes(header: &HeaderV0) -> (u32, u64, u32) {
    match header.versioned {
        HeaderV0Versioned::V0 => (0, 0, 0),
        HeaderV0Versioned::V1 { recovery_dtbo_size, recovery_dtbo_addr } => (recovery_dtbo_size, recovery_dtbo_addr, 0),
        HeaderV0Versioned::V2 { recovery_dtbo_size, recovery_dtbo_addr, dtb_size, .. } => {
            (recovery_dtbo_size, recovery_dtbo_addr, dtb_size)
        }
    }
}

fn page_size(header: &HeaderV0) -> Result<usize> {
    let page = header.page_size as usize;
    // The header itself, of at most 1660 bytes, fills the first page.
    ensure!(page.is_power_of_two() && page >= 2048, "a page size of {page} bytes");
    Ok(page)
}

impl BootImage {
    /// An image with a header version 3 or 4, of `kernel` and `ramdisk`.
    pub fn new(header: HeaderV3, kernel: Vec<u8>, ramdisk: Vec<u8>) -> Self {
        BootImage { header: Header::V3(header), kernel, ramdisk, second: Vec::new(), recovery_dtbo: Vec::new(), dtb: Vec::new() }
    }

    pub fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        BootImage::parse(&bytes).with_context(|| format!("read {}", path.display()))
    }

    /// The image `bytes` hold, as a partition holds it: the image, then
    /// whatever fills the partition after it, such as a Samsung signature
    /// and an AVB footer, which are not read.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        match Header::parse(&mut Cursor::new(bytes)).context("header")? {
            Header::V3(header) => {
                let kernel = section(bytes, HeaderV3::kernel_position(), header.kernel_size, "kernel")?;
                let ramdisk = section(bytes, header.ramdisk_position(), header.ramdisk_size, "ramdisk")?;
                Ok(BootImage::new(header, kernel, ramdisk))
            }
            Header::V0(header) => {
                let (dtbo_size, dtbo_offset, dtb_size) = legacy_sizes(&header);
                let at = Layout::of(
                    page_size(&header)?,
                    header.kernel_size as usize,
                    header.ramdisk_size as usize,
                    header.second_bootloader_size as usize,
                    dtbo_size as usize,
                    dtb_size as usize,
                );
                // mkbootimg writes where the DTBO starts; one elsewhere is an
                // image laid out some other way, whose parts would be misread.
                ensure!(
                    dtbo_size == 0 || dtbo_offset == at.recovery_dtbo as u64,
                    "the header puts the recovery DTBO at {dtbo_offset}, where the parts before it end at {}",
                    at.recovery_dtbo
                );
                Ok(BootImage {
                    kernel: section(bytes, at.kernel, header.kernel_size, "kernel")?,
                    ramdisk: section(bytes, at.ramdisk, header.ramdisk_size, "ramdisk")?,
                    second: section(bytes, at.second, header.second_bootloader_size, "second-stage loader")?,
                    recovery_dtbo: section(bytes, at.recovery_dtbo, dtbo_size, "recovery DTBO")?,
                    dtb: section(bytes, at.dtb, dtb_size, "DTB")?,
                    header: Header::V0(header),
                })
            }
        }
    }

    /// The header's version.
    pub fn header_version(&self) -> u32 {
        self.header.header_version()
    }

    /// The header's OS version and security patch level.
    pub fn os_version_patch(&self) -> OsVersionPatch {
        self.header.osversionpatch()
    }

    /// The image with sizes taken from its parts. A version 4 header keeps its
    /// version but carries no boot signature; unlocked bootloaders do not ask
    /// for one. A header version 0 to 2 gets the recovery DTBO's offset and
    /// the SHA-1 of its parts mkbootimg writes, so an image read and written
    /// again unchanged comes out the same, byte for byte. What a partition
    /// holds after the image, a Samsung signature of the parts that no longer
    /// holds once they change and an AVB footer, is not written.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        match &self.header {
            Header::V3(header) => self.v3_bytes(header.clone()),
            Header::V0(header) => self.legacy_bytes(header.clone()),
        }
    }

    fn v3_bytes(&self, mut header: HeaderV3) -> Result<Vec<u8>> {
        ensure!(
            self.second.is_empty() && self.recovery_dtbo.is_empty() && self.dtb.is_empty(),
            "a header version {} has no place for a second-stage loader, a recovery DTBO or a DTB",
            header.header_version()
        );
        header.kernel_size = u32::try_from(self.kernel.len()).context("kernel size")?;
        header.ramdisk_size = u32::try_from(self.ramdisk.len()).context("ramdisk size")?;
        header.v4_signature_size = header.v4_signature_size.map(|_| 0);
        let mut out = Vec::new();
        Header::V3(header).write(&mut out).context("write header")?;
        pad(&mut out, PAGE);
        out.extend_from_slice(&self.kernel);
        pad(&mut out, PAGE);
        out.extend_from_slice(&self.ramdisk);
        pad(&mut out, PAGE);
        Ok(out)
    }

    fn legacy_bytes(&self, mut header: HeaderV0) -> Result<Vec<u8>> {
        let size = |part: &[u8], what: &str| u32::try_from(part.len()).with_context(|| format!("{what} size"));
        let page = page_size(&header)?;
        let version = header.header_version();
        ensure!(version >= 1 || self.recovery_dtbo.is_empty(), "a header version 0 has no place for a recovery DTBO");
        ensure!(version >= 2 || self.dtb.is_empty(), "a header version {version} has no place for a DTB");
        header.kernel_size = size(&self.kernel, "kernel")?;
        header.ramdisk_size = size(&self.ramdisk, "ramdisk")?;
        header.second_bootloader_size = size(&self.second, "second-stage loader")?;
        let at = Layout::of(page, self.kernel.len(), self.ramdisk.len(), self.second.len(), self.recovery_dtbo.len(), self.dtb.len());
        let dtbo_offset = if self.recovery_dtbo.is_empty() { 0 } else { at.recovery_dtbo as u64 };
        match &mut header.versioned {
            HeaderV0Versioned::V0 => {}
            HeaderV0Versioned::V1 { recovery_dtbo_size, recovery_dtbo_addr } => {
                *recovery_dtbo_size = size(&self.recovery_dtbo, "recovery DTBO")?;
                *recovery_dtbo_addr = dtbo_offset;
            }
            HeaderV0Versioned::V2 { recovery_dtbo_size, recovery_dtbo_addr, dtb_size, .. } => {
                *recovery_dtbo_size = size(&self.recovery_dtbo, "recovery DTBO")?;
                *recovery_dtbo_addr = dtbo_offset;
                *dtb_size = size(&self.dtb, "DTB")?;
            }
        }
        // mkbootimg's id: the SHA-1 of each part and then its size, of the
        // parts the header's version has.
        let mut parts: Vec<&[u8]> = vec![&self.kernel, &self.ramdisk, &self.second];
        if version >= 1 {
            parts.push(&self.recovery_dtbo);
        }
        if version >= 2 {
            parts.push(&self.dtb);
        }
        let mut sha = Sha1::new();
        for part in parts {
            sha.update(part);
            sha.update((part.len() as u32).to_le_bytes());
        }
        header.hash_digest = [0; 32];
        header.hash_digest[..20].copy_from_slice(&sha.finalize());

        let mut out = Vec::with_capacity(at.end);
        Header::V0(header).write(&mut out).context("write header")?;
        for (start, part) in [
            (at.kernel, &self.kernel),
            (at.ramdisk, &self.ramdisk),
            (at.second, &self.second),
            (at.recovery_dtbo, &self.recovery_dtbo),
            (at.dtb, &self.dtb),
        ] {
            if part.is_empty() {
                continue;
            }
            out.resize(start, 0);
            out.extend_from_slice(part);
        }
        out.resize(at.end, 0);
        Ok(out)
    }
}

fn pad(out: &mut Vec<u8>, page: usize) {
    out.resize(out.len().div_ceil(page) * page, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header version 0 to 2 written field by field after AOSP's
    /// bootimg.h, not by the library under test, with `id` as its id and
    /// the DTBO offset given.
    #[allow(clippy::too_many_arguments)]
    fn legacy_header(version: u32, page: u32, sizes: [usize; 5], dtbo_offset: u64, id: [u8; 32], osv: u32) -> Vec<u8> {
        let [k, r, s, d, t] = sizes.map(|n| n as u32);
        let mut h = Vec::new();
        h.extend_from_slice(b"ANDROID!");
        for v in [k, 0x8000, r, 0x0200_0000, s, 0x00f0_0000, 0x0100, page, version, osv] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(b"SRPUB26A017\0\0\0\0\0");
        let mut cmd = [0u8; 512];
        cmd[..12].copy_from_slice(b"console=null");
        h.extend_from_slice(&cmd);
        h.extend_from_slice(&id);
        h.extend_from_slice(&[0u8; 1024]);
        if version >= 1 {
            h.extend_from_slice(&d.to_le_bytes());
            h.extend_from_slice(&dtbo_offset.to_le_bytes());
            h.extend_from_slice(&(if version == 1 { 1648u32 } else { 1660 }).to_le_bytes());
        }
        if version >= 2 {
            h.extend_from_slice(&t.to_le_bytes());
            h.extend_from_slice(&0x01f0_0000u64.to_le_bytes());
        }
        h
    }

    fn sha1_id(parts: &[&[u8]]) -> [u8; 32] {
        let mut sha = Sha1::new();
        for p in parts {
            sha.update(p);
            sha.update((p.len() as u32).to_le_bytes());
        }
        let mut id = [0; 32];
        id[..20].copy_from_slice(&sha.finalize());
        id
    }

    /// An image laid out by hand as mkbootimg lays it out, with `tail` after
    /// it as a partition holds a signature and a footer; and where the
    /// image ends.
    fn legacy_image(version: u32, page: usize, parts: [&[u8]; 5], tail: &[u8]) -> (Vec<u8>, usize) {
        let [k, r, s, d, t] = parts;
        let at = Layout::of(page, k.len(), r.len(), s.len(), d.len(), t.len());
        let ids: Vec<&[u8]> = parts[..3 + version.min(2) as usize].to_vec();
        let dtbo_offset = if d.is_empty() { 0 } else { at.recovery_dtbo as u64 };
        let osv = (11 << 25) | (((2025 - 2000) << 4 | 10) & 0x7ff);
        let mut img = legacy_header(version, page as u32, parts.map(<[u8]>::len), dtbo_offset, sha1_id(&ids), osv);
        for (start, part) in [(at.kernel, k), (at.ramdisk, r), (at.second, s), (at.recovery_dtbo, d), (at.dtb, t)] {
            if !part.is_empty() {
                img.resize(start, 0);
                img.extend_from_slice(part);
            }
        }
        img.resize(at.end, 0);
        let end = img.len();
        img.extend_from_slice(tail);
        (img, end)
    }

    fn filled(len: usize, byte: u8) -> Vec<u8> {
        (0..len).map(|i| byte ^ (i as u8)).collect()
    }

    #[test]
    fn a_version_2_recovery_is_read_into_its_parts_and_written_again_the_same() {
        let (kernel, ramdisk, dtbo, dtb) = (filled(10_000, 1), filled(5_000, 2), filled(3_000, 3), filled(2_000, 4));
        let (bytes, end) = legacy_image(2, 4096, [&kernel, &ramdisk, &[], &dtbo, &dtb], b"SEANDROIDENFORCE then a footer");
        let img = BootImage::parse(&bytes).unwrap();
        assert_eq!(img.header_version(), 2);
        assert_eq!((img.kernel.as_slice(), img.ramdisk.as_slice()), (kernel.as_slice(), ramdisk.as_slice()));
        assert_eq!((img.recovery_dtbo.as_slice(), img.dtb.as_slice()), (dtbo.as_slice(), dtb.as_slice()));
        assert!(img.second.is_empty());
        assert_eq!(img.os_version_patch(), OsVersionPatch((11 << 25) | (25 << 4 | 10)));
        assert_eq!(img.to_bytes().unwrap(), bytes[..end], "everything but what follows the image, unchanged");
    }

    #[test]
    fn versions_0_and_1_and_other_page_sizes_come_out_the_same() {
        let (kernel, ramdisk, second, dtbo) = (filled(7_001, 5), filled(9_999, 6), filled(100, 7), filled(4_097, 8));
        for (version, page, parts) in [
            (0, 2048, [kernel.as_slice(), &ramdisk, &second, &[], &[]]),
            (1, 4096, [kernel.as_slice(), &ramdisk, &[], &dtbo, &[]]),
            (2, 16384, [kernel.as_slice(), &ramdisk, &second, &dtbo, &[]]),
        ] {
            let (bytes, end) = legacy_image(version, page, parts, &[]);
            let img = BootImage::parse(&bytes).unwrap();
            assert_eq!(img.to_bytes().unwrap(), bytes[..end], "version {version}, pages of {page}");
        }
    }

    #[test]
    fn a_second_stage_loader_comes_before_the_dtbo_and_the_dtb() {
        // abootimg-oxide places the DTB right after the second-stage loader's
        // start, as if it were empty; mkbootimg places it after the DTBO,
        // which comes after the loader.
        let (second, dtbo, dtb) = (filled(5_000, 9), filled(6_000, 10), filled(7_000, 11));
        let (bytes, _) = legacy_image(2, 4096, [&filled(1, 0), &filled(1, 1), &second, &dtbo, &dtb], &[]);
        let img = BootImage::parse(&bytes).unwrap();
        assert_eq!((img.second, img.recovery_dtbo, img.dtb), (second, dtbo, dtb));
    }

    #[test]
    fn a_larger_ramdisk_moves_the_dtbo_and_gives_a_new_id() {
        let (kernel, dtbo, dtb) = (filled(10_000, 1), filled(3_000, 3), filled(2_000, 4));
        let (bytes, _) = legacy_image(2, 4096, [&kernel, &filled(5_000, 2), &[], &dtbo, &dtb], &[]);
        let mut img = BootImage::parse(&bytes).unwrap();
        let ramdisk = filled(50_000, 12);
        img.ramdisk = ramdisk.clone();
        let written = img.to_bytes().unwrap();
        // What mkbootimg itself writes of the same parts.
        let (expected, end) = legacy_image(2, 4096, [&kernel, &ramdisk, &[], &dtbo, &dtb], &[]);
        assert_eq!(written, expected[..end]);
        let back = BootImage::parse(&written).unwrap();
        assert_eq!((back.ramdisk, back.recovery_dtbo, back.dtb), (ramdisk, dtbo, dtb));
    }

    #[test]
    fn a_dtbo_offset_that_is_not_where_the_parts_end_is_refused() {
        let (mut bytes, _) = legacy_image(2, 4096, [&filled(10, 1), &filled(10, 2), &[], &filled(10, 3), &filled(10, 4)], &[]);
        // Header page, kernel, ramdisk: the DTBO starts at 12288. Say a page early.
        bytes[1636..1644].copy_from_slice(&8_192u64.to_le_bytes());
        let err = BootImage::parse(&bytes).err().expect("refused");
        assert!(format!("{err:#}").contains("recovery DTBO at 8192, where the parts before it end at 12288"), "{err:#}");
    }

    #[test]
    fn a_version_3_image_cannot_take_parts_of_the_older_layout() {
        let header = HeaderV3 {
            kernel_size: 0,
            ramdisk_size: 0,
            osversionpatch: OsVersionPatch(0),
            cmdline: Box::new([0; 1536]),
            v4_signature_size: None,
        };
        let mut img = BootImage::new(header, Vec::new(), filled(10, 1));
        img.dtb = filled(10, 2);
        assert!(img.to_bytes().is_err());
    }

    /// The phone's own image, where one is given: `SKYWARD_BOOTIMG_SAMPLE`
    /// names a stock boot or recovery image, which comes out the same up to
    /// where its parts end; and whose ramdisk, unpacked and packed again the
    /// way it came, unpacks to the same entries.
    #[test]
    fn a_stock_image_given_comes_out_the_same() {
        use crate::{Compression, Ramdisk};
        let Ok(path) = std::env::var("SKYWARD_BOOTIMG_SAMPLE") else { return };
        let bytes = fs::read(&path).unwrap();
        let img = BootImage::parse(&bytes).unwrap();
        let written = img.to_bytes().unwrap();
        assert_eq!(written, bytes[..written.len()], "{path}");
        eprintln!("{path}: header v{}, {} bytes the same", img.header_version(), written.len());

        let compression = Compression::of(&img.ramdisk);
        let rd = Ramdisk::decode(&img.ramdisk).unwrap();
        let packed = rd.encode_as(compression).unwrap();
        let again = Ramdisk::decode(&packed).unwrap();
        assert_eq!(rd.archive().unwrap(), again.archive().unwrap(), "{path}: the ramdisk's entries");
        eprintln!(
            "{path}: {compression:?} ramdisk, {} entries, {} bytes packed again (stock {})",
            rd.entries.len(),
            packed.len(),
            img.ramdisk.len()
        );
    }
}
