use abootimg_oxide::binrw::io::{Cursor, NoSeek};
use abootimg_oxide::binrw::{BinRead, BinWrite};
use abootimg_oxide::{Header, HeaderV3, VendorHeader};
use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::path::Path;

const PAGE: usize = 4096;

/// A boot image with header version 3 or 4 (`boot`, `init_boot`, `recovery`)
/// split into its header, kernel and ramdisk.
pub struct BootImage {
    pub header: HeaderV3,
    pub kernel: Vec<u8>,
    pub ramdisk: Vec<u8>,
}

fn section(bytes: &[u8], at: usize, len: u32, what: &str) -> Result<Vec<u8>> {
    let end = at + len as usize;
    bytes.get(at..end).map(<[u8]>::to_vec).ok_or_else(|| anyhow!("{what} runs past the end of the image"))
}

impl BootImage {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        BootImage::parse(&bytes).with_context(|| format!("read {}", path.display()))
    }

    /// The image `bytes` hold, as a partition holds it: the image, then
    /// whatever fills the partition after it.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let header = match Header::parse(&mut Cursor::new(bytes)).context("header")? {
            Header::V3(h) => h,
            Header::V0(h) => bail!("header version {} predates the ramdisk-only layout", h.header_version()),
        };
        let kernel = section(bytes, HeaderV3::kernel_position(), header.kernel_size, "kernel")?;
        let ramdisk = section(bytes, header.ramdisk_position(), header.ramdisk_size, "ramdisk")?;
        Ok(BootImage { header, kernel, ramdisk })
    }

    /// The image with sizes taken from its parts. A version 4 header keeps its
    /// version but carries no boot signature; unlocked bootloaders do not ask
    /// for one.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut header = self.header.clone();
        header.kernel_size = u32::try_from(self.kernel.len()).context("kernel size")?;
        header.ramdisk_size = u32::try_from(self.ramdisk.len()).context("ramdisk size")?;
        header.v4_signature_size = header.v4_signature_size.map(|_| 0);
        let mut out = Vec::new();
        Header::V3(header).write(&mut out).context("write header")?;
        pad(&mut out);
        out.extend_from_slice(&self.kernel);
        pad(&mut out);
        out.extend_from_slice(&self.ramdisk);
        pad(&mut out);
        Ok(out)
    }
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().div_ceil(PAGE) * PAGE, 0);
}

/// A vendor boot image with header version 3 or 4 (`vendor_boot`), split
/// into its header, vendor ramdisk and device tree blob and, of a version 4
/// image, its vendor ramdisk table and bootconfig.
pub struct VendorBootImage {
    pub header: VendorHeader,
    pub ramdisk: Vec<u8>,
    pub dtb: Vec<u8>,
    /// Of a version 4 image, its vendor ramdisk table and bootconfig; a
    /// version 3 image has neither.
    pub v4: Option<V4Sections>,
}

/// The version 4 vendor boot sections a version 3 image does not have.
pub struct V4Sections {
    pub ramdisk_table: Vec<u8>,
    pub bootconfig: Vec<u8>,
}

impl VendorBootImage {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        VendorBootImage::parse(&bytes).with_context(|| format!("read {}", path.display()))
    }

    /// The image `bytes` hold, as a partition holds it: the image, then
    /// whatever fills the partition after it.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let header = VendorHeader::read(&mut Cursor::new(bytes)).context("vendor boot header")?;
        let ramdisk = section(bytes, header.ramdisk_position(), header.vendor_ramdisk_size, "vendor ramdisk")?;
        let dtb = section(bytes, header.dtb_position(), header.dtb_size, "device tree blob")?;
        let v4 = match &header.v4 {
            Some(v4) => Some(V4Sections {
                ramdisk_table: section(bytes, header.ramdisk_table_position(), v4.vendor_ramdisk_table_size, "vendor ramdisk table")?,
                bootconfig: section(bytes, header.bootconfig_position().ok_or_else(|| anyhow!("a version 4 header without a bootconfig position"))?, v4.bootconfig_size, "bootconfig")?,
            }),
            None => None,
        };
        Ok(VendorBootImage { header, ramdisk, dtb, v4 })
    }

    /// The image with the ramdisk's size taken from it and each section in
    /// its place after the header. The device tree's size and load address
    /// and the version 4 fields are kept as the image had them; an unlocked
    /// bootloader does not ask for a signature.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut header = self.header.clone();
        header.vendor_ramdisk_size = u32::try_from(self.ramdisk.len()).context("vendor ramdisk size")?;
        if let (Some(v4h), Some(v4)) = (&mut header.v4, &self.v4) {
            v4h.vendor_ramdisk_table_size = u32::try_from(v4.ramdisk_table.len()).context("vendor ramdisk table size")?;
            v4h.bootconfig_size = u32::try_from(v4.bootconfig.len()).context("bootconfig size")?;
        }
        let mut out = Vec::new();
        header.write(&mut NoSeek::new(&mut out)).context("write vendor boot header")?;
        pad(&mut out);
        out.extend_from_slice(&self.ramdisk);
        pad(&mut out);
        out.extend_from_slice(&self.dtb);
        pad(&mut out);
        if let Some(v4) = &self.v4 {
            out.extend_from_slice(&v4.ramdisk_table);
            pad(&mut out);
            out.extend_from_slice(&v4.bootconfig);
            pad(&mut out);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod vendor_tests {
    use super::*;
    use abootimg_oxide::binrw::BinWrite;
    use abootimg_oxide::VendorHeaderV4;

    fn header(ramdisk_size: u32, dtb_size: u32) -> VendorHeader {
        VendorHeader {
            page_size: 0x1000,
            kernel_addr: 0x8000,
            ramdisk_addr: 0x100_0000,
            vendor_ramdisk_size: ramdisk_size,
            cmdline: Box::new([0u8; 2048]),
            tags_addr: 0x100,
            board_name: [0u8; 16],
            dtb_size,
            dtb_addr: 0,
            v4: None,
        }
    }

    fn assemble(hdr: VendorHeader, ramdisk: &[u8], dtb: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        hdr.write(&mut NoSeek::new(&mut out)).unwrap();
        pad(&mut out);
        out.extend_from_slice(ramdisk);
        pad(&mut out);
        out.extend_from_slice(dtb);
        out
    }

    #[test]
    fn a_version_3_vendor_boot_round_trips() {
        let ramdisk = vec![0xaa; 4096];
        let dtb = vec![0xbb; 4096];
        let bytes = assemble(header(4096, 4096), &ramdisk, &dtb);

        let img = VendorBootImage::parse(&bytes).unwrap();
        assert_eq!(img.ramdisk, ramdisk);
        assert_eq!(img.dtb, dtb);
        assert!(img.v4.is_none(), "version 3 has no table or bootconfig");
        assert_eq!(img.to_bytes().unwrap(), bytes, "unchanged, so byte for byte");
    }

    #[test]
    fn a_bigger_ramdisk_pushes_the_dtb_away_keeping_it_whole() {
        let ramdisk = vec![0xaa; 4096];
        let dtb = vec![0xbb; 4096];
        let mut img = VendorBootImage::parse(&assemble(header(4096, 4096), &ramdisk, &dtb)).unwrap();

        img.ramdisk = vec![0xcc; 5000];
        let out = img.to_bytes().unwrap();

        let back = VendorBootImage::parse(&out).unwrap();
        assert_eq!(back.ramdisk, [0xcc; 5000]);
        assert_eq!(back.dtb, dtb, "the tree moved, but not away or broken");
    }

    #[test]
    fn a_version_4_vendor_boot_round_trips() {
        let mut h = header(4096, 4096);
        h.v4 = Some(VendorHeaderV4 {
            vendor_ramdisk_table_size: 16,
            vendor_ramdisk_table_entry_num: 1,
            vendor_ramdisk_table_entry_size: 16,
            bootconfig_size: 10,
        });
        // The header says it is version 4.
        let mut bytes = Vec::new();
        h.write(&mut NoSeek::new(&mut bytes)).unwrap();
        pad(&mut bytes);
        bytes.extend_from_slice(&[0xaa; 4096]);
        pad(&mut bytes);
        bytes.extend_from_slice(&[0xbb; 4096]);
        pad(&mut bytes);
        bytes.extend_from_slice(&[0xdd; 16]);
        pad(&mut bytes);
        bytes.extend_from_slice(&[0xee; 10]);
        pad(&mut bytes);

        let img = VendorBootImage::parse(&bytes).unwrap();
        assert_eq!(img.ramdisk, vec![0xaa; 4096]);
        assert_eq!(img.dtb, vec![0xbb; 4096]);
        let v4 = img.v4.as_ref().unwrap();
        assert_eq!(v4.ramdisk_table, vec![0xdd; 16]);
        assert_eq!(v4.bootconfig, vec![0xee; 10]);
        assert_eq!(img.to_bytes().unwrap(), bytes);
    }

    /// Reads the phone's own vendor boot image and writes it back; run with
    /// `SKYWARD_VENDOR_BOOT` pointing at a copy of `vendor_boot_a.img`.
    #[test]
    #[ignore = "needs a vendor boot image in SKYWARD_VENDOR_BOOT"]
    fn a_real_vendor_boot_round_trips() {
        let Ok(path) = std::env::var("SKYWARD_VENDOR_BOOT") else {
            return;
        };
        let bytes = fs::read(&path).unwrap();
        let img = VendorBootImage::parse(&bytes).unwrap();
        assert!(img.v4.is_some(), "the phone's vendor boot is version 4");
        let out = img.to_bytes().unwrap();
        let n = out.len().min(bytes.len());
        assert!(out[..n] == bytes[..n], "unchanged, so the same bytes back");
    }

    /// Lists what the phone's own vendor ramdisk holds under `lib/modules`,
    /// to see where a module of ours could go.
    #[test]
    #[ignore = "needs a vendor boot image in SKYWARD_VENDOR_BOOT"]
    fn a_real_vendor_ramdisk_holds_modules() {
        let Ok(path) = std::env::var("SKYWARD_VENDOR_BOOT") else {
            return;
        };
        let bytes = fs::read(&path).unwrap();
        let img = VendorBootImage::parse(&bytes).unwrap();
        let rd = crate::ramdisk::Ramdisk::decode(&img.ramdisk).unwrap();
        println!("vendor ramdisk entries: {}", rd.entries.len());
        let mut names: Vec<&str> = rd.entries.iter().map(|e| e.name.as_str()).collect();
        names.sort();
        for n in names.iter().filter(|n| n.starts_with("lib/modules")) {
            println!("module file: {n}");
        }
        for n in names.iter().filter(|n| n.starts_with("etc/init") || n.starts_with("vendor/etc")) {
            println!("init file: {n}");
        }
        println!("top-level: {}", names.iter().filter(|n| !n.contains('/')).count());
        for n in names.iter().filter(|n| !n.contains('/')).take(20) {
            println!("top: {n}");
        }
        for n in names.iter().filter(|n| n.contains("modules.load") || n.contains("modules.dep")) {
            println!("=== {n} ===");
            if let Some(e) = rd.find(n) {
                let text = String::from_utf8_lossy(&e.data[..e.data.len().min(600)]);
                println!("{text}");
            }
        }
    }
}
