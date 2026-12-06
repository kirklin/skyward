use anyhow::{bail, ensure, Context, Result};
use clap::{Parser, Subcommand};
use sha2::{Digest, Sha256};
use skyward_config::ramdisk as paths;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

mod avb;
mod described;
mod system;

use skyward_bootimg::{BootImage, Ramdisk};

/// Builds Skyward recovery images from a device's own stock images.
#[derive(Parser)]
#[command(name = "skyward-pack")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print an image's header and the files in its ramdisk.
    List { image: PathBuf },
    /// Write one ramdisk file to stdout.
    Cat { image: PathBuf, path: String },
    /// Unpack and pack an image's ramdisk unchanged, to check that a rebuilt
    /// archive keeps every entry.
    Repack { image: PathBuf, out: PathBuf },
    /// Join a kernel and another image's ramdisk into one boot image.
    Boot {
        /// Image holding the kernel (the device's boot partition).
        #[arg(long)]
        kernel: PathBuf,
        /// Image holding the ramdisk.
        #[arg(long)]
        ramdisk: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Build a Skyward recovery image on top of the device's stock recovery:
    /// its init, adbd, SELinux policy and libraries stay, the recovery
    /// service becomes Skyward. The image fills the whole partition and ends
    /// in an unsigned AVB footer of its own.
    Recovery {
        /// The device's stock recovery image: the whole partition, as the
        /// phone or a full update package holds it, ending in its AVB footer.
        #[arg(long)]
        stock: PathBuf,
        /// Skyward built for the device (aarch64-linux-android).
        #[arg(long)]
        binary: PathBuf,
        /// The first program of a system installed beside the installed
        /// one, skyward-system-init built for the device and linked
        /// statically.
        #[arg(long)]
        system_init: PathBuf,
        /// The device configuration, devices/<codename>.toml.
        #[arg(long)]
        config: PathBuf,
        /// The UI typeface.
        #[arg(long)]
        font: PathBuf,
        /// The terminal's monospaced typeface.
        #[arg(long)]
        mono: PathBuf,
        /// The monospaced typeface's licence, which goes with it.
        #[arg(long)]
        mono_license: PathBuf,
        /// The folder holding the pieces of KernelSU's patch, a folder for
        /// each implementation of it: `ksuinit` inside, and a
        /// `lkm-aarch64-<interface>.ko` for each kernel module interface the
        /// image is to patch a phone of.
        #[arg(long)]
        ksu: Option<PathBuf>,
        /// The modules the recovery carries, one folder each with a
        /// `main.json` and whatever it runs, laid into the read-only image.
        #[arg(long)]
        modules: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Patch a boot image with KernelSU, as the recovery does it on the
    /// phone: the program that stands in for `init`, and the module of the
    /// kernel module interface named. Given somewhere to write it, also lay
    /// the image out afresh in the partition it fills, its footer moved
    /// along.
    Ksu {
        /// The partition, as the phone holds it, or as a full update package
        /// holds it.
        image: PathBuf,
        /// The folder the pieces are in, resources/ksu.
        #[arg(long)]
        ksu: PathBuf,
        /// The kernel module interface to patch for, such as
        /// `android15-6.6`; the one of the kernel the command runs on where
        /// none is named.
        #[arg(long)]
        kmi: Option<String>,
        /// The implementation to patch with, `kernelsu` or `kernelsu-next`;
        /// the first one the folder holds where none is named.
        #[arg(long)]
        flavor: Option<String>,
        /// Where to write the patched partition.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Print the stock build a device's recovery is made on, as lines of
    /// name=value: its version, where its full update package is, and the
    /// SHA-256 of the recovery partition in that package. Given somewhere
    /// to write it, also take that partition out of the package on its
    /// server, reading only what the partition takes, and write it there
    /// once its SHA-256 is that one.
    Stock {
        /// The device configuration, devices/<codename>.toml.
        #[arg(long)]
        config: PathBuf,
        /// The full update package to read where it already lies, in place
        /// of the one the configuration names by URL.
        #[arg(long)]
        package: Option<PathBuf>,
        /// The partition to take out, `recovery` where none is named.
        #[arg(long, default_value = "recovery")]
        partition: String,
        /// Where to write the stock recovery image.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Take what a device's own partitions say of the programs they carry
    /// out of its stock build's full update package on its server: the
    /// init scripts, the service descriptions, the accounts and the build
    /// properties of each partition that carries such programs, written
    /// under `out` as the partition and then the path in it. Only the
    /// parts of the package that hold these files are downloaded, each
    /// checked against the package's own sum of it.
    Described {
        /// The device configuration, devices/<codename>.toml.
        #[arg(long)]
        config: PathBuf,
        /// A partition to take them out of; vendor, odm and system_ext
        /// when none is named.
        #[arg(long = "partition")]
        partitions: Vec<String>,
        /// The folder to write the files under, which is not there yet.
        #[arg(long)]
        out: PathBuf,
    },
    /// Pack a system to install beside the installed one: a zip the
    /// recovery takes as `system.toml`, the boot image whose kernel starts
    /// it, and the image of its root filesystem.
    ///
    /// What the root comes from is a filesystem image, or a package that
    /// holds one: an OTA package, whose `system` and `boot` are taken out
    /// of its payload, or a card-flash zip, whose `system.img` is taken as
    /// it lies. A sparse image is laid out plain, since the recovery copies
    /// the image into its area as it is.
    System {
        /// What the root comes from: an image, or a zip holding one.
        from: PathBuf,
        /// The boot image the system starts with, its kernel alone; the one
        /// the package holds where it holds one and none is named.
        #[arg(long)]
        boot: Option<PathBuf>,
        /// What a request to switch to the system names it by, 1 to 32 of
        /// a-z, 0-9 and .-_; made of the file's name where none is named.
        #[arg(long)]
        id: Option<String>,
        /// What the system is called, 1 to 32 characters; its id where
        /// none is named.
        #[arg(long)]
        name: Option<String>,
        /// The version it calls itself; `1` where none is named.
        #[arg(long)]
        version: Option<String>,
        /// The filesystem its root image is, as the kernel names it, such
        /// as `ext4` or `erofs`; read from the image's superblock where
        /// none is named.
        #[arg(long)]
        filesystem: Option<String>,
        /// The program its root starts with, a full path, `/sbin/init`
        /// where none is named.
        #[arg(long)]
        init: Option<String>,
        /// The least room its root takes, in bytes, where the image alone
        /// is too little to run in.
        #[arg(long)]
        minimum: Option<u64>,
        /// Where to write the package.
        #[arg(long)]
        out: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::List { image } => list(&image),
        Cmd::Cat { image, path } => {
            let rd = Ramdisk::decode(&BootImage::read(&image)?.ramdisk)?;
            let e = rd.find(&path).with_context(|| format!("{path} is not in the ramdisk"))?;
            std::io::stdout().write_all(&e.data)?;
            Ok(())
        }
        Cmd::Repack { image, out } => {
            let mut img = BootImage::read(&image)?;
            img.ramdisk = Ramdisk::decode(&img.ramdisk)?.encode()?;
            write(&out, &img, &img.to_bytes()?)
        }
        Cmd::Boot { kernel, ramdisk, out } => {
            let mut img = BootImage::read(&ramdisk)?;
            img.kernel = BootImage::read(&kernel)?.kernel;
            write(&out, &img, &img.to_bytes()?)
        }
        Cmd::Recovery { stock, binary, system_init, config, font, mono, mono_license, ksu, modules, out } => {
            let size = partition_size(&stock)?;
            let mut img = BootImage::read(&stock)?;
            let mut rd = Ramdisk::decode(&img.ramdisk)?;
            // A stock recovery ramdisk has no third-party tree; refuse to build
            // on top of another custom recovery.
            if let Some(e) = rd.entries.iter().find(|e| e.name == "FFiles" || e.name.starts_with("twres")) {
                anyhow::bail!("{} holds {}, which is not a stock recovery", stock.display(), e.name);
            }
            let read = |p: &PathBuf| std::fs::read(p).with_context(|| format!("read {}", p.display()));
            let device = skyward_config::DeviceConfig::load(&config)?;
            if device.pack.prune_stock_ui {
                let freed: usize = STOCK_UI.iter().map(|name| rd.remove(name)).sum();
                println!("left out the screen the stock recovery drew: {freed} bytes");
            }
            rd.replace(paths::RECOVERY, read(&binary)?)?;
            // Install scripts look for the commands a stock recovery lacks
            // among its programs, and its unzip there too, a link to ziptool
            // until it points here; the recovery binary is each of them.
            let (_, recovery) = paths::RECOVERY.rsplit_once('/').expect("the recovery binary is in a folder");
            for command in paths::COMMANDS {
                rd.link(command, recovery)?;
            }
            rd.add(paths::SYSTEM_INIT, 0o755, read(&system_init)?)?;
            rd.add(paths::CONFIG, 0o644, read(&config)?)?;
            rd.add(paths::FONT, 0o644, read(&font)?)?;
            rd.add(paths::MONO, 0o644, read(&mono)?)?;
            rd.add(paths::MONO_LICENSE, 0o644, read(&mono_license)?)?;
            if let Some(ksu) = &ksu {
                // KernelSU's patch is made on the phone, of the program that
                // stands in for `init` and a module for the phone's kernel
                // module interface; both travel here, one folder each, so
                // that the recovery patches a phone without a computer. Each
                // implementation of the patch has a folder of its own, and
                // the recovery puts in the one the phone's manager is.
                //
                // A phone's kernel is of one interface and stays of it, so a
                // device's configuration names the interfaces its image is to
                // carry, and the rest are left out: eight modules for two
                // implementations are 4.4 MiB of the image for one phone's
                // worth of use.
                let wanted = &device.ksu.interfaces;
                let flavors = skyward_ksu::flavors(ksu)?;
                ensure!(!flavors.is_empty(), "{} holds no implementation of the patch", ksu.display());
                for flavor in &flavors {
                    let at = format!("{}/{}", paths::KSU, flavor.name);
                    let modules: Vec<&(skyward_ksu::Kmi, PathBuf)> = flavor
                        .modules
                        .iter()
                        .filter(|(kmi, _)| wanted.is_empty() || wanted.iter().any(|name| *name == kmi.name()))
                        .collect();
                    if modules.is_empty() {
                        println!("leaves {} out: it carries no module for {}", flavor.name, wanted.join(", "));
                        continue;
                    }
                    rd.add(&format!("{}/{}", at, skyward_ksu::KSUINIT), 0o755, read(&flavor.ksuinit)?)?;
                    for (kmi, module) in modules {
                        let name = module.file_name().context("a module without a name")?.to_string_lossy().into_owned();
                        rd.add(&format!("{}/{}", at, name), 0o644, read(module)?)?;
                        println!("carries {}'s module for {kmi}: {} bytes", flavor.name, module.metadata()?.len());
                    }
                }
            }
            if let Some(modules) = &modules {
                // The image carries its own modules beside the recovery's
                // programs, in folders the owner cannot write to: the
                // downloader and the look at a picture are there whatever
                // the phone's shared storage holds.
                let listing = std::fs::read_dir(modules).with_context(|| format!("read {}", modules.display()))?;
                for entry in listing {
                    let folder = entry.with_context(|| format!("read {}", modules.display()))?.path();
                    if !folder.is_dir() {
                        continue;
                    }
                    let id = folder.file_name().context("a module without a name")?.to_string_lossy().into_owned();
                    let at = format!("{}/{}", paths::MODULES, id);
                    let files = std::fs::read_dir(&folder).with_context(|| format!("read {}", folder.display()))?;
                    for file in files {
                        let file = file.with_context(|| format!("read {}", folder.display()))?.path();
                        if !file.is_file() {
                            continue;
                        }
                        let name = file.file_name().context("a file without a name")?.to_string_lossy().into_owned();
                        let mode = if name == "main.json" { 0o644 } else { 0o755 };
                        rd.add(&format!("{at}/{name}"), mode, read(&file)?)?;
                        println!("carries the module {id}/{}: {} bytes", name, file.metadata()?.len());
                    }
                }
            }
            // A stock ramdisk may run logd without any scheduling profiles,
            // and logd stops as soon as it cannot find the one it asks for.
            if rd.find(paths::TASK_PROFILES).is_none() {
                rd.add(paths::TASK_PROFILES, 0o644, TASK_PROFILES.to_vec())?;
            }
            rd.add(paths::MTP_RC, 0o644, MTP_RC.to_vec())?;
            // On an unlocked device adbd keeps root when ro.secure is 0 and
            // lets any computer in without authorization when ro.adb.secure is
            // 0; init lets a later line of a property file override an earlier
            // one. update_engine refuses a package built before the recovery
            // itself unless both of the last two are set; the recovery checks
            // packages against the installed system instead.
            let stock_props = &rd
                .find(paths::PROP_DEFAULT)
                .with_context(|| format!("{} is not in the ramdisk", paths::PROP_DEFAULT))?
                .data;
            let mut props = without(stock_props, &BUILD_VERSION);
            props.extend_from_slice(b"\nro.secure=0\nro.adb.secure=0\nro.debuggable=1\nro.ota.allow_downgrade=true\n");
            rd.replace(paths::PROP_DEFAULT, props)?;
            img.ramdisk = rd.encode()?;
            let bytes = img.to_bytes()?;
            // The bootloader holds the rollback index of each partition
            // against the one stored on the phone: the stock recovery set
            // the bar the built recovery has to keep up with, as an index
            // below it is refused as a rollback even unlocked.
            let rollback_index = avb::stock_rollback_index(&std::fs::read(&stock).with_context(|| format!("read {}", stock.display()))?)
                .with_context(|| format!("{} has no vbmeta image the rollback index is read of", stock.display()))?;
            write(&out, &img, &avb::footed(&bytes, "recovery", size, &Sha256::digest(&bytes), rollback_index)?)
        }
        Cmd::Ksu { image, ksu, kmi, flavor, out } => patch_ksu(&image, &ksu, kmi.as_deref(), flavor.as_deref(), out.as_deref()),
        Cmd::Stock { config, package, partition, out } => {
            let stock = skyward_config::DeviceConfig::load(&config)?.stock.with_context(|| format!("{} names no stock build", config.display()))?;
            println!("version={}\npackage={}\nrecovery={}", stock.version, stock.package, stock.recovery);
            match out {
                Some(out) => take_stock_recovery(&stock, package.as_deref(), &partition, &out),
                None => Ok(()),
            }
        }
        Cmd::Described { config, partitions, out } => {
            let stock = skyward_config::DeviceConfig::load(&config)?.stock.with_context(|| format!("{} names no stock build", config.display()))?;
            let partitions = if partitions.is_empty() { skyward_programs::phone::PARTITIONS.map(str::to_string).to_vec() } else { partitions };
            described::take(&stock.package, &partitions, &out)
        }
        Cmd::System { from, boot, id, name, version, filesystem, init, minimum, out } => {
            let named = system::Named { id, name, version, filesystem, init, minimum };
            let packed = system::pack(&from, boot.as_deref(), &named, &out)?;
            println!("the system {} {} ({}), of {}", packed.name, packed.version, packed.id, packed.filesystem);
            println!("a root image of {} bytes and a boot image of {} bytes", packed.root, packed.boot);
            println!("wrote {}", out.display());
            Ok(())
        }
    }
}

/// The partition a recovery is made on, as a full update package names it.
const RECOVERY: &str = "recovery";

/// The screen the stock recovery drew: the pictures under `res` and the
/// libraries it loaded. A recovery that draws its own may be tempted to
/// leave them out, but they are not its alone: the phone shows the stock
/// screen again on the way back from a restart, and `libpng` is in the chain
/// the vendor's wpa_supplicant links. Pruning these broke WiFi and left the
/// screen dark after a restart on the dada, so a device has to ask for it.
const STOCK_UI: [&str; 4] = ["res", "system/lib64/librecovery_ui.so", "system/lib64/librecovery_ui_ext.so", "system/lib64/libpng.so"];

/// Patch the boot image at `image` with KernelSU, for the kernel module
/// interface `named` or for the one of the kernel the command runs on: the
/// pieces are `dir`'s, of the implementation `flavor` names or of the first
/// one there, and the patched partition goes to `out`, which is only told of
/// where the pieces are where it is not named.
fn patch_ksu(image: &Path, dir: &Path, named: Option<&str>, flavor: Option<&str>, out: Option<&Path>) -> Result<()> {
    let kmi = match named {
        Some(name) => skyward_ksu::Kmi::named(name).with_context(|| format!("{name} names no kernel module interface"))?,
        None => {
            let release = skyward_ksu::release()?;
            skyward_ksu::Kmi::of_version(&release).with_context(|| format!("the kernel here calls itself {release}, which is of no interface"))?
        }
    };
    let of = match flavor {
        Some(name) => skyward_ksu::flavor(dir, name)?.with_context(|| format!("{} holds no implementation called {name}", dir.display()))?,
        None => skyward_ksu::flavors(dir)?.into_iter().next().with_context(|| format!("{} holds no implementation of the patch", dir.display()))?,
    };
    let Some(module) = of.module_for(kmi) else {
        let held: Vec<String> = of.interfaces();
        bail!("{} holds no module of {kmi} for {}, only for {}", dir.display(), of.name, held.join(", "));
    };
    let ksuinit = &of.ksuinit;
    println!("flavor={}\ninterface={kmi}\nmodule={}\nksuinit={}", of.name, module.display(), ksuinit.display());
    let Some(out) = out else { return Ok(()) };
    let read = |p: &Path| std::fs::read(p).with_context(|| format!("read {}", p.display()));
    let partition = read(image)?;
    println!("patched={}", skyward_ksu::patched(&partition)?);
    let patched = skyward_ksu::patch(&partition, &read(ksuinit)?, &read(module)?)?;
    std::fs::write(out, &patched).with_context(|| format!("write {}", out.display()))?;
    println!("wrote {} ({} bytes)", out.display(), patched.len());
    Ok(())
}

/// Take the recovery partition out of the stock build's full update package
/// on its server, reading only what that partition takes of it, and write it
/// to `out` once its SHA-256 is the one the configuration names.
fn take_stock_recovery(stock: &skyward_config::Stock, local: Option<&Path>, partition: &str, out: &Path) -> Result<()> {
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
    // Taken out beside where it goes, so it is moved there whole.
    let work = tempfile::Builder::new().prefix(".stock").tempdir_in(parent).with_context(|| format!("make a folder in {}", parent.display()))?;
    // A package that already lies here is read where it is; one that is
    // only on the server is fetched in the ranges the partition takes.
    let payload = match local {
        Some(path) => unpayload::Payload::open(path).with_context(|| format!("open {}", path.display()))?,
        None => unpayload::Payload::open_url(&stock.package).with_context(|| format!("open {}", stock.package))?,
    };
    let options = unpayload::ExtractOptions { output_dir: work.path().to_path_buf(), partitions: vec![partition.to_string()], ..Default::default() };
    let report = |event: unpayload::Event<'_>| match event {
        unpayload::Event::Started { partitions } => {
            for (name, bytes) in partitions {
                println!("taking {name} out of the package: {bytes} bytes");
            }
        }
        unpayload::Event::Extracted(image) => println!("took {} out: {} bytes", image.partition, image.size),
        unpayload::Event::Progress { .. } => {}
    };
    let taken = payload.extract(&options, &report).with_context(|| format!("take {partition} out of {}", stock.package))?;
    let image = taken.iter().find(|i| i.partition == partition).with_context(|| format!("{} holds no {partition} partition", stock.package))?;
    // The configuration names the recovery partition's sum alone; any other
    // partition is taken as the package holds it.
    if partition == RECOVERY {
        let sum = hex::encode(image.sha256.as_deref().context("the package's own sum of the image was not checked")?);
        ensure!(sum == stock.recovery, "the {RECOVERY} partition in {} has the SHA-256 {sum}, where the configuration names {}", stock.package, stock.recovery);
    }
    std::fs::rename(&image.path, out).with_context(|| format!("move {} to {}", image.path.display(), out.display()))?;
    println!("wrote {} ({} bytes)", out.display(), image.size);
    Ok(())
}

/// The size of the partition `stock` fills: all of it, as the phone and a
/// full update package hold it, which its AVB footer ends.
fn partition_size(stock: &Path) -> Result<usize> {
    let mut file = File::open(stock).with_context(|| format!("open {}", stock.display()))?;
    let size = file.metadata().with_context(|| format!("stat {}", stock.display()))?.len();
    let mut magic = [0u8; 4];
    if size >= 64 {
        file.seek(SeekFrom::Start(size - 64)).with_context(|| format!("seek in {}", stock.display()))?;
        file.read_exact(&mut magic).with_context(|| format!("read {}", stock.display()))?;
    }
    ensure!(
        &magic == b"AVBf",
        "{} does not end in an AVB footer; give the whole recovery partition, as the phone or a full update package holds it",
        stock.display()
    );
    Ok(usize::try_from(size)?)
}

/// What a recovery image says about the build it is: the version and patch
/// levels of its own ramdisk's system and vendor partition, which are older
/// than those installed beside it whenever the phone has taken an update.
/// The phone's secure services read these to tell the secure world which
/// build is running, and keys the installed system made are refused when
/// they say the wrong one, so they are left out here for the recovery to
/// fill in from the installed system once it has that mounted.
const BUILD_VERSION: [&str; 3] = ["ro.build.version.release", "ro.build.version.security_patch", "ro.vendor.build.security_patch"];

/// The scheduling profiles a recovery's programs look up by name. A
/// recovery's cgroup setup mounts no controllers, so of all a system's
/// profiles do, only the timer slack applies here.
const TASK_PROFILES: &[u8] = include_bytes!("task_profiles.json");

/// The init rules that give the USB port file transfer beside adb, which a
/// stock recovery does not offer.
const MTP_RC: &[u8] = include_bytes!("mtp.rc");

/// A property file without the lines that set any of `names`.
fn without(props: &[u8], names: &[&str]) -> Vec<u8> {
    let mut out = Vec::with_capacity(props.len());
    for line in props.split_inclusive(|b| *b == b'\n') {
        let key = line.split(|b| *b == b'=').next().unwrap_or_default();
        if !names.iter().any(|n| n.as_bytes() == key) {
            out.extend_from_slice(line);
        }
    }
    out
}

/// Write `bytes`, the image `img` makes, to `out`.
fn write(out: &Path, img: &BootImage, bytes: &[u8]) -> Result<()> {
    std::fs::write(out, bytes).with_context(|| format!("write {}", out.display()))?;
    println!(
        "wrote {} ({} bytes kernel, {} bytes ramdisk, {} bytes in all)",
        out.display(),
        img.kernel.len(),
        img.ramdisk.len(),
        bytes.len()
    );
    Ok(())
}

fn list(image: &Path) -> Result<()> {
    let img = BootImage::read(image)?;
    let h = &img.header;
    println!(
        "header v{}  kernel {} bytes  ramdisk {} bytes  {:?}",
        h.header_version(),
        img.kernel.len(),
        img.ramdisk.len(),
        h.osversionpatch
    );
    if img.ramdisk.is_empty() {
        return Ok(());
    }
    let rd = Ramdisk::decode(&img.ramdisk)?;
    for e in &rd.entries {
        println!("{:06o} {:>5}:{:<5} {:>10}  {}", e.mode, e.uid, e.gid, e.data.len(), e.name);
    }
    println!("{} entries", rd.entries.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_that_set_a_name_are_the_only_ones_left_out() {
        let props = b"ro.build.id=TQ\nro.build.version.release=13\nro.build.version.release_or_codename=13\nro.product.name=ishtar\n\
ro.vendor.build.security_patch=2026-10-01\nro.vendor.build.security_patch_level=1\n";
        let out = without(props, &BUILD_VERSION);
        let text = String::from_utf8(out).expect("property files are text");
        assert!(!text.contains("ro.build.version.release=13"));
        assert!(!text.contains("ro.vendor.build.security_patch=2026-10-01"), "the vendor partition's patch level is left out too");
        assert!(text.contains("ro.build.version.release_or_codename=13"), "a longer name is left alone");
        assert!(text.contains("ro.vendor.build.security_patch_level=1"), "a longer name is left alone");
        assert!(text.contains("ro.build.id=TQ") && text.contains("ro.product.name=ishtar"));
    }

    #[test]
    fn the_profiles_name_all_the_recovery_asks_for() {
        let profiles: serde_json::Value = serde_json::from_slice(TASK_PROFILES).expect("the profiles are JSON");
        let names = |key: &str| -> Vec<String> {
            profiles[key].as_array().expect("a list").iter().map(|p| p["Name"].as_str().expect("a name").to_string()).collect()
        };
        let (plain, aggregate) = (names("Profiles"), names("AggregateProfiles"));
        // What libprocessgroup asks for when a program sets its scheduling
        // policy, and what the recovery's own init scripts give logd.
        let asked = [
            "SCHED_SP_DEFAULT",
            "SCHED_SP_BACKGROUND",
            "SCHED_SP_FOREGROUND",
            "SCHED_SP_TOP_APP",
            "SCHED_SP_SYSTEM",
            "SCHED_SP_RT_APP",
            "CPUSET_SP_DEFAULT",
            "CPUSET_SP_BACKGROUND",
            "CPUSET_SP_FOREGROUND",
            "CPUSET_SP_TOP_APP",
            "CPUSET_SP_SYSTEM",
            "CPUSET_SP_RESTRICTED",
            "BlkIOBackground",
            "BlkIOForeground",
            "ServiceCapacityLow",
        ];
        for name in asked {
            assert!(plain.iter().chain(&aggregate).any(|n| n == name), "{name} is missing");
        }
        for a in profiles["AggregateProfiles"].as_array().expect("a list") {
            for part in a["Profiles"].as_array().expect("a list") {
                let part = part.as_str().expect("a name");
                assert!(plain.iter().any(|n| n == part), "{} is made of {part}, which is not a profile", a["Name"]);
            }
        }
    }

    #[test]
    fn the_screen_the_stock_recovery_drew_goes_and_a_name_beside_it_stays() {
        let entry = |name: &str, data: &[u8]| skyward_bootimg::Entry {
            name: name.into(),
            mode: 0o100644,
            uid: 0,
            gid: 0,
            mtime: 0,
            nlink: 1,
            dev: (0, 0),
            rdev: (0, 0),
            data: data.to_vec(),
        };
        let mut rd = Ramdisk {
            entries: vec![
                entry("res", b""),
                entry("res/images/ch/a.png", b"aa"),
                entry("rescue", b"bb"),
                entry("system/lib64/libpng.so", b"ccc"),
            ],
        };
        assert_eq!(rd.remove("res"), 2, "the folder and what is under it, and their bytes");
        assert_eq!(rd.entries.len(), 2);
        assert!(rd.find("rescue").is_some(), "a name that only starts with the folder's stays");
        assert_eq!(rd.remove("res"), 0, "nothing is left to take");
        assert_eq!(rd.remove("system/lib64/libpng.so"), 3);
        assert_eq!(rd.entries.len(), 1);
    }

    #[test]
    fn the_partition_is_as_large_as_a_stock_image_ending_in_its_footer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recovery.img");
        let mut whole = vec![0u8; 8192];
        whole[8192 - 64..8192 - 60].copy_from_slice(b"AVBf");
        std::fs::write(&path, &whole).unwrap();
        assert_eq!(partition_size(&path).unwrap(), 8192);
        std::fs::write(&path, &whole[..8000]).unwrap();
        assert!(partition_size(&path).is_err(), "an image cut short of its partition's end");
        std::fs::write(&path, b"AVBf").unwrap();
        assert!(partition_size(&path).is_err(), "too short to end in a footer");
    }

    #[test]
    fn a_file_without_a_last_newline_keeps_its_last_line() {
        let out = without(b"a=1\nro.build.version.release=13", &BUILD_VERSION);
        assert_eq!(out, b"a=1\n");
        let kept = without(b"a=1\nb=2", &BUILD_VERSION);
        assert_eq!(kept, b"a=1\nb=2");
    }
}
