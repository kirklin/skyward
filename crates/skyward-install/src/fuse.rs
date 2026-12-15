//! The package as a file: a FUSE filesystem with one read-only file,
//! /sideload/package.zip, whose blocks are fetched from where the package
//! is as they are read. A block read again must hash as it did the first
//! time, so whoever reads the file sees one package even if the copy it
//! comes from changes underneath.

use crate::adb::{Connection, Link, Offer, MAX_BLOCKS};
use anyhow::{anyhow, Context, Result};
use polyfuse_kernel::{
    fuse_attr, fuse_attr_out, fuse_entry_out, fuse_in_header, fuse_init_in, fuse_init_out, fuse_opcode, fuse_open_out,
    fuse_out_header, fuse_read_in, FUSE_COMPAT_22_INIT_OUT_SIZE, FUSE_KERNEL_MINOR_VERSION, FUSE_KERNEL_VERSION,
};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::mem::size_of;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use zerocopy::{FromBytes, IntoBytes};

pub const MOUNT_POINT: &str = "/sideload";
pub const PACKAGE: &str = "/sideload/package.zip";
/// Looking this name up stops the filesystem; it is how the installer
/// ends it from another thread.
pub const EXIT: &str = "/sideload/exit";

const ROOT_ID: u64 = 1;
const PACKAGE_ID: u64 = 2;
const EXIT_ID: u64 = 3;

/// File types in a mode, as Linux numbers them.
const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;

/// How long the kernel may keep names and attributes, in seconds.
const VALID: u64 = 10;

/// What a request comes to.
#[derive(Debug, PartialEq, Eq)]
pub enum Handled {
    Reply(Vec<u8>),
    /// The request takes no reply.
    Silent,
    /// Write the reply and stop serving.
    Exit(Vec<u8>),
}

/// Fetching a block from where the package is; the error says why it
/// failed.
pub type Fetch<'a> = dyn FnMut(u64, &mut [u8]) -> Result<(), String> + 'a;

/// Why the package stopped being readable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// Fetching a block failed: where the package is stopped giving it.
    Transfer(String),
    /// A block read again hashed differently: the package changed where
    /// it is while it was being read.
    Changed(u64),
}

/// Where the package's blocks come from.
pub trait Source {
    /// Block `index` into `out`, which is as long as the block; the error
    /// says why it could not be read.
    fn read_block(&mut self, index: u64, out: &mut [u8]) -> Result<(), String>;

    /// Count into `fetched` the blocks it brings and nobody reads.
    fn count_into(&mut self, _fetched: Fetched) {}

    /// Bring in what the next read will most likely want, while the reader
    /// is busy with what it was just given. What goes wrong meanwhile is
    /// for the next read to say.
    fn ahead(&mut self) {}
}

/// The computer, sending the package with `adb sideload`.
impl<L: Link> Source for Connection<L> {
    fn read_block(&mut self, index: u64, out: &mut [u8]) -> Result<(), String> {
        self.fetch(index, out).map_err(|e| e.to_string())
    }

    fn count_into(&mut self, fetched: Fetched) {
        self.count_dropped(fetched);
    }

    fn ahead(&mut self) {
        self.bring_next();
    }
}

/// The block size a file on the phone is served in, as the stock recovery
/// serves one.
const FILE_BLOCK: u32 = 64 * 1024;

/// A package that is a file on the phone: in internal storage, or on a USB
/// drive.
pub struct LocalFile {
    file: File,
    block_size: u64,
}

impl LocalFile {
    /// Open the file at `path` to serve, with its size and the block size
    /// it is served in.
    pub fn open(path: &Path) -> Result<(LocalFile, Offer)> {
        let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let size = file.metadata().with_context(|| format!("look at {}", path.display()))?.len();
        let block_size = file_block(size);
        Ok((LocalFile { file, block_size: u64::from(block_size) }, Offer { size, block_size }))
    }
}

impl Source for LocalFile {
    fn read_block(&mut self, index: u64, out: &mut [u8]) -> Result<(), String> {
        self.file.read_exact_at(out, index * self.block_size).map_err(|e| e.to_string())
    }
}

/// The block size for a file of `size` bytes: the usual one, or a bigger
/// one when the file has more blocks of it than the package may.
pub(crate) fn file_block(size: u64) -> u32 {
    let fits = size.div_ceil(MAX_BLOCKS).next_power_of_two();
    u32::try_from(fits).map_or(u32::MAX, |b| b.max(FILE_BLOCK))
}

/// How much of one part of the package has been read, kept where the
/// installer can ask from a thread of its own while the package is served.
/// The installer names the part once it knows where it lies, as an
/// update's payload lies inside its zip. From then on a block counts the
/// first time a read reaches it, for as many of its bytes as lie in the
/// part: what was read before the part was named, what is read again and
/// what lies outside the part add nothing, and the count comes to the
/// part's size once all of it has been read.
#[derive(Clone)]
pub struct Followed(Arc<Mutex<Part>>);

struct Part {
    block_size: u64,
    start: u64,
    end: u64,
    /// The blocks a read has reached since the part was named.
    reached: Vec<bool>,
    read: u64,
}

impl Followed {
    fn new(offer: Offer) -> Followed {
        let part = Part { block_size: u64::from(offer.block_size), start: 0, end: 0, reached: vec![false; offer.blocks() as usize], read: 0 };
        Followed(Arc::new(Mutex::new(part)))
    }

    fn part(&self) -> MutexGuard<'_, Part> {
        self.0.lock().expect("nothing panics while the part followed is held")
    }

    /// Follow the `len` bytes of the package from `start`, from now on.
    pub fn follow(&self, start: u64, len: u64) {
        let mut part = self.part();
        part.start = start;
        part.end = start + len;
        part.reached.fill(false);
        part.read = 0;
    }

    /// How many of the part's bytes reads have reached since it was named.
    pub fn read(&self) -> u64 {
        self.part().read
    }

    /// A read reached block `index`.
    fn reach(&self, index: u64) {
        let mut part = self.part();
        // A block past the package's end holds none of it.
        let Some(reached) = part.reached.get_mut(index as usize) else { return };
        if std::mem::replace(reached, true) {
            return;
        }
        let from = (index * part.block_size).max(part.start);
        let to = ((index + 1) * part.block_size).min(part.end);
        part.read += to.saturating_sub(from);
    }
}

/// How fetching the package's blocks has gone so far, kept where another
/// thread can read it while the package is served: how many blocks came,
/// how many bytes they held, and how long the fetches took all told, the
/// time reads waited on where the package is.
#[derive(Clone, Default)]
pub struct Fetched(Arc<FetchedCounts>);

#[derive(Default)]
struct FetchedCounts {
    blocks: AtomicU64,
    bytes: AtomicU64,
    nanos: AtomicU64,
    dropped_blocks: AtomicU64,
    dropped_bytes: AtomicU64,
    brought_nanos: AtomicU64,
    requests: AtomicU64,
    idle_nanos: AtomicU64,
}

/// What [`Fetched`] holds at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FetchedNow {
    pub blocks: u64,
    pub bytes: u64,
    pub waited_ms: u64,
    /// Blocks brought ahead of the reads and then not read: what asking
    /// ahead cost.
    pub dropped_blocks: u64,
    pub dropped_bytes: u64,
    /// How long blocks took to come in between reads, while the reader
    /// worked: time the cable took that reads did not wait for.
    pub brought_ms: u64,
    /// The requests the kernel made of the filesystem, and how long it
    /// waited for each next one, all told: the time what reads the package
    /// spent on what it had been given.
    pub requests: u64,
    pub idle_ms: u64,
}

impl Fetched {
    fn add(&self, bytes: usize, nanos: u64) {
        self.0.blocks.fetch_add(1, Ordering::Relaxed);
        self.0.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
        self.0.nanos.fetch_add(nanos, Ordering::Relaxed);
    }

    /// Count a block of `bytes` brought and not read.
    pub fn dropped(&self, bytes: usize) {
        self.0.dropped_blocks.fetch_add(1, Ordering::Relaxed);
        self.0.dropped_bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    /// Count a request that came after the filesystem waited `nanos` for it.
    pub fn request(&self, nanos: u64) {
        self.0.requests.fetch_add(1, Ordering::Relaxed);
        self.0.idle_nanos.fetch_add(nanos, Ordering::Relaxed);
    }

    /// Count `nanos` spent bringing a block in between reads.
    pub fn brought(&self, nanos: u64) {
        self.0.brought_nanos.fetch_add(nanos, Ordering::Relaxed);
    }

    pub fn now(&self) -> FetchedNow {
        FetchedNow {
            blocks: self.0.blocks.load(Ordering::Relaxed),
            bytes: self.0.bytes.load(Ordering::Relaxed),
            waited_ms: self.0.nanos.load(Ordering::Relaxed) / 1_000_000,
            dropped_blocks: self.0.dropped_blocks.load(Ordering::Relaxed),
            dropped_bytes: self.0.dropped_bytes.load(Ordering::Relaxed),
            brought_ms: self.0.brought_nanos.load(Ordering::Relaxed) / 1_000_000,
            requests: self.0.requests.load(Ordering::Relaxed),
            idle_ms: self.0.idle_nanos.load(Ordering::Relaxed) / 1_000_000,
        }
    }

    /// What has been counted since `before`.
    pub fn since(&self, before: FetchedNow) -> FetchedNow {
        let now = self.now();
        FetchedNow {
            blocks: now.blocks - before.blocks,
            bytes: now.bytes - before.bytes,
            waited_ms: now.waited_ms.saturating_sub(before.waited_ms),
            dropped_blocks: now.dropped_blocks - before.dropped_blocks,
            dropped_bytes: now.dropped_bytes - before.dropped_bytes,
            brought_ms: now.brought_ms.saturating_sub(before.brought_ms),
            requests: now.requests - before.requests,
            idle_ms: now.idle_ms.saturating_sub(before.idle_ms),
        }
    }
}

/// The filesystem's state: the package's blocks as served so far.
pub struct Server {
    offer: Offer,
    /// Each block's hash from the first time it was read.
    hashes: Vec<Option<[u8; 32]>>,
    /// The block in `block`, kept for the read that comes back for it.
    current: Option<u64>,
    block: Vec<u8>,
    /// Every read after a fault fails too.
    fault: Option<Fault>,
    followed: Followed,
    fetched: Fetched,
    /// How far ahead the kernel may read the package, at the least, in
    /// bytes; 0 to take what the kernel offers.
    readahead: u32,
}

/// How far ahead the kernel is let read the package: four blocks of an
/// `adb sideload`. Without it the kernel of the S20 FE asked for the package
/// a page of 4 KiB at a time, 55 000 requests for 225 MB, each a turn of
/// the FUSE thread; Android's own vold sets its FUSE mounts so too.
pub const READAHEAD: u32 = 256 * 1024;

impl Server {
    /// Let the kernel read at least `bytes` ahead, where it asks for less
    /// as the filesystem starts.
    pub fn read_ahead(&mut self, bytes: u32) {
        self.readahead = bytes;
    }

    pub fn new(offer: Offer) -> Server {
        Server {
            offer,
            hashes: vec![None; offer.blocks() as usize],
            current: None,
            block: vec![0; offer.block_size as usize],
            fault: None,
            followed: Followed::new(offer),
            fetched: Fetched::default(),
            readahead: 0,
        }
    }

    /// How fetching has gone, for another thread to ask after.
    pub fn fetched(&self) -> Fetched {
        self.fetched.clone()
    }

    /// The part of the package whose reading is followed, for another
    /// thread to name it and to ask after it.
    pub fn followed(&self) -> Followed {
        self.followed.clone()
    }

    pub fn fault(&self) -> Option<&Fault> {
        self.fault.as_ref()
    }

    pub fn handle(&mut self, request: &[u8], fetch: &mut Fetch) -> Result<Handled> {
        let (header, body) =
            fuse_in_header::read_from_prefix(request).map_err(|_| anyhow!("a request of {} bytes", request.len()))?;
        let unique = header.unique;
        let Ok(opcode) = fuse_opcode::try_from(header.opcode) else { return Ok(Handled::Reply(error(unique, libc::ENOSYS))) };
        Ok(match opcode {
            fuse_opcode::FUSE_INIT => {
                let (init, _) = fuse_init_in::read_from_prefix(body).map_err(|_| anyhow!("a short INIT"))?;
                Handled::Reply(self.init(unique, &init))
            }
            fuse_opcode::FUSE_LOOKUP => {
                let name = body.split(|&b| b == 0).next().unwrap_or_default();
                match (header.nodeid, name) {
                    (ROOT_ID, b"package.zip") => Handled::Reply(reply(unique, self.entry(PACKAGE_ID).as_bytes())),
                    (ROOT_ID, b"exit") => Handled::Exit(reply(unique, self.entry(EXIT_ID).as_bytes())),
                    _ => Handled::Reply(error(unique, libc::ENOENT)),
                }
            }
            fuse_opcode::FUSE_GETATTR => match self.attr(header.nodeid) {
                Some(attr) => {
                    let out = fuse_attr_out { attr_valid: VALID, attr, ..Default::default() };
                    let r = reply(unique, out.as_bytes());
                    if header.nodeid == EXIT_ID {
                        Handled::Exit(r)
                    } else {
                        Handled::Reply(r)
                    }
                }
                None => Handled::Reply(error(unique, libc::ENOENT)),
            },
            fuse_opcode::FUSE_OPEN => Handled::Reply(match header.nodeid {
                PACKAGE_ID => reply(unique, fuse_open_out::default().as_bytes()),
                EXIT_ID => error(unique, libc::EPERM),
                _ => error(unique, libc::ENOENT),
            }),
            fuse_opcode::FUSE_READ => {
                if header.nodeid != PACKAGE_ID {
                    return Ok(Handled::Reply(error(unique, libc::ENOENT)));
                }
                let (read, _) = fuse_read_in::read_from_prefix(body).map_err(|_| anyhow!("a short READ"))?;
                Handled::Reply(self.read(unique, read.offset, read.size as usize, fetch))
            }
            fuse_opcode::FUSE_FLUSH | fuse_opcode::FUSE_RELEASE => Handled::Reply(reply(unique, &[])),
            fuse_opcode::FUSE_DESTROY => Handled::Exit(reply(unique, &[])),
            fuse_opcode::FUSE_FORGET | fuse_opcode::FUSE_BATCH_FORGET | fuse_opcode::FUSE_INTERRUPT => Handled::Silent,
            _ => Handled::Reply(error(unique, libc::ENOSYS)),
        })
    }

    fn init(&self, unique: u64, init: &fuse_init_in) -> Vec<u8> {
        if init.major != FUSE_KERNEL_VERSION || init.minor < 6 {
            return error(unique, libc::EPROTO);
        }
        let out = fuse_init_out {
            minor: init.minor.min(FUSE_KERNEL_MINOR_VERSION),
            // The kernel keeps the smaller of this and how far its device
            // reads ahead, which is set before this answer.
            max_readahead: init.max_readahead.max(self.readahead),
            max_background: 32,
            congestion_threshold: 32,
            max_write: 4096,
            ..Default::default()
        };
        // Kernels before 7.23 take the reply's first fields only.
        let len = if init.minor <= 22 { FUSE_COMPAT_22_INIT_OUT_SIZE } else { size_of::<fuse_init_out>() };
        reply(unique, &out.as_bytes()[..len])
    }

    fn attr(&self, node: u64) -> Option<fuse_attr> {
        let (size, mode) = match node {
            ROOT_ID => (4096, S_IFDIR | 0o555),
            PACKAGE_ID => (self.offer.size, S_IFREG | 0o444),
            EXIT_ID => (0, S_IFREG),
            _ => return None,
        };
        Some(fuse_attr { ino: node, size, blocks: size.div_ceil(512), mode, nlink: 1, blksize: 4096, ..Default::default() })
    }

    fn entry(&self, node: u64) -> fuse_entry_out {
        let attr = self.attr(node).expect("entries are for nodes that exist");
        fuse_entry_out { nodeid: node, generation: node, entry_valid: VALID, attr_valid: VALID, attr, ..Default::default() }
    }

    /// `size` bytes from `offset`, zeros past the end of the package.
    fn read(&mut self, unique: u64, offset: u64, size: usize, fetch: &mut Fetch) -> Vec<u8> {
        if self.fault.is_some() {
            return error(unique, libc::EIO);
        }
        let block_size = u64::from(self.offer.block_size);
        // The answer is made in place behind room for its header, so the
        // bytes are copied out of the block once.
        let head = size_of::<fuse_out_header>();
        let mut out = Vec::with_capacity(head + size);
        out.resize(head, 0);
        let mut at = offset;
        while out.len() - head < size {
            let index = at / block_size;
            let within = (at % block_size) as usize;
            if let Err(e) = self.load(index, fetch) {
                self.fault = Some(e);
                return error(unique, libc::EIO);
            }
            self.followed.reach(index);
            let take = (block_size as usize - within).min(size - (out.len() - head));
            out.extend_from_slice(&self.block[within..within + take]);
            at += take as u64;
        }
        let header = fuse_out_header { len: out.len() as u32, error: 0, unique };
        out[..head].copy_from_slice(header.as_bytes());
        out
    }

    /// Bring block `index` into `block`. The last block is padded with
    /// zeros and hashed padded, and blocks past the end are all zeros.
    fn load(&mut self, index: u64, fetch: &mut Fetch) -> Result<(), Fault> {
        if self.current == Some(index) {
            return Ok(());
        }
        self.current = None;
        let len = self.offer.block_len(index);
        self.block[len..].fill(0);
        if len > 0 {
            let started = Instant::now();
            fetch(index, &mut self.block[..len]).map_err(Fault::Transfer)?;
            self.fetched.add(len, started.elapsed().as_nanos() as u64);
            let hash: [u8; 32] = Sha256::digest(&self.block).into();
            let seen = &mut self.hashes[index as usize];
            if seen.is_some_and(|h| h != hash) {
                return Err(Fault::Changed(index));
            }
            *seen = Some(hash);
        }
        self.current = Some(index);
        Ok(())
    }
}

fn reply(unique: u64, body: &[u8]) -> Vec<u8> {
    let len = size_of::<fuse_out_header>() + body.len();
    let header = fuse_out_header { len: len as u32, error: 0, unique };
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(body);
    out
}

fn error(unique: u64, errno: i32) -> Vec<u8> {
    fuse_out_header { len: size_of::<fuse_out_header>() as u32, error: -errno, unique }.as_bytes().to_vec()
}

/// The device the kernel made for filesystem `major`:`minor` among those it
/// lists: named by the numbers, after which some kernels put a word, as the
/// S20 FE's does (`0:57-fuse`).
/// The device of the filesystem mounted last at `point`, as `mountinfo`
/// lists it: `36 35 0:57 / /sideload rw,... - fuse ...`, the third field
/// the device and the fifth where it is mounted.
#[cfg(any(target_os = "android", test))]
pub(crate) fn device_of(mountinfo: &str, point: &str) -> Option<(u64, u64)> {
    mountinfo
        .lines()
        .rev()
        .find_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            (fields.get(4) == Some(&point)).then_some(*fields.get(2)?)
        })
        .and_then(|dev| {
            let (major, minor) = dev.split_once(':')?;
            Some((major.parse().ok()?, minor.parse().ok()?))
        })
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn bdi_of(names: &[String], major: u64, minor: u64) -> Option<&str> {
    let numbers = format!("{major}:{minor}");
    names.iter().map(String::as_str).find(|n| *n == numbers || n.strip_prefix(&numbers).is_some_and(|rest| rest.starts_with('-')))
}

#[cfg(target_os = "android")]
pub use device::{mount, Mount, Mounted};

#[cfg(target_os = "android")]
mod device {
    use super::{Fault, Fetched, Followed, Handled, Server, Source, EXIT, MOUNT_POINT, READAHEAD};
    use crate::adb::Offer;
    use anyhow::{Context, Result};
    use std::ffi::CString;
    use std::fs::{self, File, OpenOptions};
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;
    use std::thread::{self, JoinHandle};

    /// Big enough for any request: the kernel asks for at least 8 KiB, and
    /// writes never come.
    const REQUEST_BUFFER: usize = 64 * 1024;

    /// The filesystem, mounted and not served yet.
    pub struct Mounted {
        dev: File,
        offer: Offer,
        /// Whether the kernel's device for the mount reads ahead as far as
        /// [`READAHEAD`], so the first answer may ask it to as well.
        readahead: bool,
    }

    /// The filesystem, served from a thread of its own out of `S`.
    pub struct Mount<S> {
        thread: JoinHandle<(S, Result<Option<Fault>>)>,
        followed: Followed,
        fetched: Fetched,
    }

    /// Mount the package `offer` describes at /sideload, read-only.
    pub fn mount(offer: Offer) -> Result<Mounted> {
        let point = Path::new(MOUNT_POINT);
        if !point.try_exists().with_context(|| format!("look for {MOUNT_POINT}"))? {
            fs::create_dir(point).with_context(|| format!("create {MOUNT_POINT}"))?;
        }
        // An earlier recovery that died while installing leaves it mounted.
        if skyward_block::mount::is_mount_point(point)? {
            skyward_block::mount::umount_detach(point)?;
        }
        let dev = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_CLOEXEC)
            .open("/dev/fuse")
            .context("open /dev/fuse")?;
        let options = format!(
            "fd={},user_id=0,group_id=0,max_read={},allow_other,rootmode=040000",
            dev.as_raw_fd(),
            offer.block_size
        );
        let (source, target, kind, data) =
            (CString::new("/dev/fuse")?, CString::new(MOUNT_POINT)?, CString::new("fuse")?, CString::new(options)?);
        let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_RDONLY | libc::MS_NOEXEC;
        if unsafe { libc::mount(source.as_ptr(), target.as_ptr(), kind.as_ptr(), flags, data.as_ptr().cast()) } != 0 {
            return Err(std::io::Error::last_os_error()).context("mount the package at /sideload");
        }
        // The kernel reads the package ahead only as far as both the device
        // it made for the mount and the answer to its first request say.
        let readahead = match if skyward_sys::off::switched_off("readahead") { Err(anyhow::anyhow!("switched off")) } else { read_ahead(point, READAHEAD / 1024) } {
            Ok((was, now)) => {
                let _ = skyward_sys::kmsg(&format!("install: the package is read ahead {now} KiB (the kernel had {was} KiB)"));
                now >= u64::from(READAHEAD / 1024)
            }
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("install: the package is read ahead as the kernel has it: {e:#}"));
                false
            }
        };
        Ok(Mounted { dev, offer, readahead })
    }

    /// Have the kernel read the filesystem at `point` ahead by `kb` KiB at
    /// least: how far it did, and does now.
    fn read_ahead(point: &Path, kb: u32) -> Result<(u64, u64)> {
        // Not by looking at the mount point: anything asked of the new
        // filesystem waits for its server, which starts only once this is
        // done, so a stat there never comes back. The kernel's list of
        // mounts tells its device without asking it.
        let mounts = fs::read_to_string(MOUNTINFO).with_context(|| format!("read {MOUNTINFO}"))?;
        let point = point.to_str().context("a mount point named in UTF-8")?;
        let (major, minor) = super::device_of(&mounts, point).with_context(|| format!("{point} is not in {MOUNTINFO}"))?;
        let names: Vec<String> = fs::read_dir(BDI)
            .with_context(|| format!("list {BDI}"))?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .collect();
        let name = super::bdi_of(&names, major, minor).with_context(|| format!("no device {major}:{minor} in {BDI}"))?;
        let file = Path::new(BDI).join(name).join("read_ahead_kb");
        let read = || -> Result<u64> { fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?.trim().parse().context("a number of KiB") };
        let was = read()?;
        if was < u64::from(kb) {
            // Samsung's kernels take a number only after "temporary ", and
            // say a bare one was written while they drop it
            // (mm/backing-dev.c, read_ahead_kb_store); others take the
            // bare number, and refuse the word.
            if fs::write(&file, format!("temporary {kb}")).is_err() || read()? < u64::from(kb) {
                fs::write(&file, kb.to_string()).with_context(|| format!("write {}", file.display()))?;
            }
        }
        Ok((was, read()?))
    }

    /// Where the kernel lists the devices filesystems read through.
    const BDI: &str = "/sys/class/bdi";

    /// Where the kernel lists this process's mounts, each with its device.
    const MOUNTINFO: &str = "/proc/self/mountinfo";

    impl Mounted {
        /// Serve the package from `source`.
        pub fn serve<S: Source + Send + 'static>(self, source: S) -> Mount<S> {
            let mut server = Server::new(self.offer);
            if self.readahead {
                server.read_ahead(READAHEAD);
            }
            let followed = server.followed();
            let fetched = server.fetched();
            let thread = thread::Builder::new()
                .name("sideload-fuse".into())
                .spawn(move || {
                    let mut source = source;
                    source.count_into(server.fetched());
                    let result = serve(&self.dev, &mut server, &mut source);
                    (source, result.map(|()| server.fault().cloned()))
                })
                .expect("the FUSE thread starts");
            Mount { thread, followed, fetched }
        }
    }

    fn serve(dev: &File, server: &mut Server, source: &mut impl Source) -> Result<()> {
        let mut buf = vec![0u8; REQUEST_BUFFER];
        let counts = server.fetched();
        loop {
            let waited = std::time::Instant::now();
            let n = match { dev }.read(&mut buf) {
                Ok(n) => {
                    counts.request(waited.elapsed().as_nanos() as u64);
                    n
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                // The filesystem was unmounted under it.
                Err(e) if e.raw_os_error() == Some(libc::ENODEV) => return Ok(()),
                Err(e) => return Err(e).context("read a FUSE request"),
            };
            let mut fetch = |index: u64, out: &mut [u8]| source.read_block(index, out);
            let handled = server.handle(&buf[..n], &mut fetch)?;
            match handled {
                Handled::Reply(r) => {
                    answer(dev, &r)?;
                    // The reader has what it asked for and works on it; the
                    // next block comes in meanwhile.
                    source.ahead();
                }
                Handled::Silent => {}
                Handled::Exit(r) => return answer(dev, &r),
            }
        }
    }

    /// Write a reply; the kernel refuses one whose request was interrupted
    /// and gone.
    fn answer(dev: &File, reply: &[u8]) -> Result<()> {
        match { dev }.write(reply) {
            Ok(_) => Ok(()),
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => Ok(()),
            Err(e) => Err(e).context("write a FUSE reply"),
        }
    }

    impl<S> Mount<S> {
        /// Follow the reading of the `len` bytes of the package from
        /// `start`, from now on: an update's payload, which the program
        /// that installs it reads from its start to its end.
        pub fn follow(&self, start: u64, len: u64) {
            self.followed.follow(start, len);
        }

        /// How many bytes of the part followed reads have reached.
        pub fn followed(&self) -> u64 {
            self.followed.read()
        }

        /// How fetching the package's blocks has gone so far.
        pub fn fetched(&self) -> Fetched {
            self.fetched.clone()
        }

        /// Stop serving and unmount. The source always comes back; the
        /// result says whether serving went well, and why the package
        /// stopped being readable if it did.
        pub fn unmount(self) -> (S, Result<Option<Fault>>) {
            let stopped = stop();
            let (source, served) = self.thread.join().expect("the FUSE thread does not panic");
            let unmounted = skyward_block::mount::umount_detach(Path::new(MOUNT_POINT));
            (source, stopped.and(unmounted).and(served))
        }
    }

    /// The server answers the lookup and stops. If it has stopped already,
    /// the connection is gone and the lookup fails.
    fn stop() -> Result<()> {
        match fs::symlink_metadata(EXIT) {
            Err(e) if e.raw_os_error() != Some(libc::ENOTCONN) => Err(e).context("stop the FUSE server"),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{identify, Package};
    use polyfuse_kernel::fuse_open_in;
    use std::cell::Cell;
    use std::io::{Cursor, Read, Seek, SeekFrom, Write};
    use zerocopy::Immutable;
    use zip::write::SimpleFileOptions;
    use zip::CompressionMethod;

    fn request<T: IntoBytes + Immutable>(opcode: fuse_opcode, node: u64, body: &T) -> Vec<u8> {
        request_raw(opcode, node, body.as_bytes())
    }

    fn request_raw(opcode: fuse_opcode, node: u64, body: &[u8]) -> Vec<u8> {
        let header = fuse_in_header {
            len: (size_of::<fuse_in_header>() + body.len()) as u32,
            opcode: opcode as u32,
            unique: 7,
            nodeid: node,
            ..Default::default()
        };
        [header.as_bytes(), body].concat()
    }

    fn read_request(offset: u64, size: u32) -> Vec<u8> {
        request(fuse_opcode::FUSE_READ, PACKAGE_ID, &fuse_read_in { offset, size, ..Default::default() })
    }

    /// The reply's header and body.
    fn split(handled: Handled) -> (fuse_out_header, Vec<u8>) {
        let Handled::Reply(bytes) = handled else { panic!("a reply") };
        let (header, body) = fuse_out_header::read_from_prefix(&bytes).unwrap();
        assert_eq!(header.len as usize, bytes.len());
        assert_eq!(header.unique, 7);
        (header, body.to_vec())
    }

    /// A package of 2.5 blocks of 4096 bytes, each byte telling its offset.
    fn package() -> Vec<u8> {
        (0..10_240u32).map(|i| (i % 253) as u8).collect()
    }

    fn server_for(package: &[u8]) -> Server {
        Server::new(Offer { size: package.len() as u64, block_size: 4096 })
    }

    /// Fetching the blocks of `package`, counting the fetches.
    fn fetch_from<'a>(package: &'a [u8], fetches: &'a Cell<u32>) -> impl FnMut(u64, &mut [u8]) -> Result<(), String> + 'a {
        move |index, out| {
            fetches.set(fetches.get() + 1);
            let start = index as usize * 4096;
            out.copy_from_slice(&package[start..start + out.len()]);
            Ok(())
        }
    }

    #[test]
    fn the_package_is_the_one_file_and_exit_stops_serving() {
        let (pkg, fetches) = (package(), Cell::new(0));
        let (mut server, mut fetch) = (server_for(&pkg), fetch_from(&pkg, &fetches));
        let (h, body) = split(server.handle(&request_raw(fuse_opcode::FUSE_LOOKUP, ROOT_ID, b"package.zip\0"), &mut fetch).unwrap());
        assert_eq!(h.error, 0);
        let (entry, _) = fuse_entry_out::read_from_prefix(&body).unwrap();
        assert_eq!((entry.nodeid, entry.attr.size, entry.attr.mode), (PACKAGE_ID, 10_240, S_IFREG | 0o444));
        let (h, _) = split(server.handle(&request_raw(fuse_opcode::FUSE_LOOKUP, ROOT_ID, b"other.zip\0"), &mut fetch).unwrap());
        assert_eq!(h.error, -libc::ENOENT);
        let (h, _) = split(server.handle(&request(fuse_opcode::FUSE_OPEN, PACKAGE_ID, &fuse_open_in::default()), &mut fetch).unwrap());
        assert_eq!(h.error, 0);
        let (h, _) = split(server.handle(&request(fuse_opcode::FUSE_OPEN, EXIT_ID, &fuse_open_in::default()), &mut fetch).unwrap());
        assert_eq!(h.error, -libc::EPERM);
        let exit = server.handle(&request_raw(fuse_opcode::FUSE_LOOKUP, ROOT_ID, b"exit\0"), &mut fetch).unwrap();
        assert!(matches!(exit, Handled::Exit(_)));
        let forget = server.handle(&request_raw(fuse_opcode::FUSE_FORGET, PACKAGE_ID, &[0; 8]), &mut fetch).unwrap();
        assert_eq!(forget, Handled::Silent);
    }

    #[test]
    fn the_device_of_a_mount_is_found_by_its_numbers_with_or_without_a_word_after() {
        let names: Vec<String> = ["0:5", "0:57-fuse", "0:570", "253:0", "0:58"].map(String::from).to_vec();
        assert_eq!(bdi_of(&names, 0, 57), Some("0:57-fuse"));
        assert_eq!(bdi_of(&names, 0, 5), Some("0:5"));
        assert_eq!(bdi_of(&names, 0, 59), None);
    }

    #[test]
    fn the_device_of_a_mount_is_read_off_the_kernel_s_list_the_last_mount_there_counting() {
        let mountinfo = "\
22 1 253:0 / / ro,relatime shared:1 - erofs /dev/block/dm-0 ro
40 22 0:44 / /sideload rw,nosuid shared:20 - fuse /dev/fuse rw,user_id=0,group_id=0
41 22 0:45 / /sideloading rw shared:21 - tmpfs tmpfs rw
52 22 0:57 / /sideload rw,nosuid,nodev shared:30 - fuse /dev/fuse rw,user_id=0,group_id=0,allow_other
";
        assert_eq!(device_of(mountinfo, "/sideload"), Some((0, 57)), "the one mounted over the other");
        assert_eq!(device_of(mountinfo, "/"), Some((253, 0)));
        assert_eq!(device_of(mountinfo, "/side"), None);
        assert_eq!(device_of("garbage\n1 2 x:y / /sideload - fuse", "/sideload"), None);
    }

    #[test]
    fn the_first_answer_lets_the_kernel_read_ahead_at_least_as_far_as_asked() {
        let mut server = Server::new(Offer { size: 1 << 20, block_size: 65536 });
        let mut fetch = |_: u64, _: &mut [u8]| -> Result<(), String> { unreachable!() };
        let init = fuse_init_in { major: 7, minor: 31, max_readahead: 4096, flags: 0 };
        let (_, body) = split(server.handle(&request(fuse_opcode::FUSE_INIT, 0, &init), &mut fetch).unwrap());
        assert_eq!(fuse_init_out::read_from_prefix(&body).unwrap().0.max_readahead, 4096, "as the kernel has it, unless asked");
        server.read_ahead(READAHEAD);
        let (_, body) = split(server.handle(&request(fuse_opcode::FUSE_INIT, 0, &init), &mut fetch).unwrap());
        assert_eq!(fuse_init_out::read_from_prefix(&body).unwrap().0.max_readahead, READAHEAD);
        let more = fuse_init_in { max_readahead: 1 << 20, ..init };
        let (_, body) = split(server.handle(&request(fuse_opcode::FUSE_INIT, 0, &more), &mut fetch).unwrap());
        assert_eq!(fuse_init_out::read_from_prefix(&body).unwrap().0.max_readahead, 1 << 20, "never less than the kernel offers");
    }

    #[test]
    fn init_answers_with_the_older_of_both_versions() {
        let (pkg, fetches) = (package(), Cell::new(0));
        let (mut server, mut fetch) = (server_for(&pkg), fetch_from(&pkg, &fetches));
        let init = fuse_init_in { major: 7, minor: 38, max_readahead: 131_072, flags: 0 };
        let (h, body) = split(server.handle(&request(fuse_opcode::FUSE_INIT, 0, &init), &mut fetch).unwrap());
        assert_eq!(h.error, 0);
        let (out, _) = fuse_init_out::read_from_prefix(&body).unwrap();
        assert_eq!((out.major, out.minor, out.max_readahead), (7, FUSE_KERNEL_MINOR_VERSION, 131_072));
        let old = fuse_init_in { major: 7, minor: 22, max_readahead: 0, flags: 0 };
        let (_, body) = split(server.handle(&request(fuse_opcode::FUSE_INIT, 0, &old), &mut fetch).unwrap());
        assert_eq!(body.len(), FUSE_COMPAT_22_INIT_OUT_SIZE);
        let wrong = fuse_init_in { major: 6, minor: 0, max_readahead: 0, flags: 0 };
        let (h, _) = split(server.handle(&request(fuse_opcode::FUSE_INIT, 0, &wrong), &mut fetch).unwrap());
        assert_eq!(h.error, -libc::EPROTO);
    }

    #[test]
    fn reads_span_blocks_and_run_on_in_zeros_past_the_end() {
        let (pkg, fetches) = (package(), Cell::new(0));
        let (mut server, mut fetch) = (server_for(&pkg), fetch_from(&pkg, &fetches));
        let (_, body) = split(server.handle(&read_request(4000, 4096), &mut fetch).unwrap());
        assert_eq!(body, pkg[4000..8096]);
        let (_, body) = split(server.handle(&read_request(8192, 4096), &mut fetch).unwrap());
        assert_eq!(&body[..2048], &pkg[8192..]);
        assert!(body[2048..].iter().all(|&b| b == 0));
        let (_, body) = split(server.handle(&read_request(12_288, 100), &mut fetch).unwrap());
        assert_eq!(body, vec![0; 100]);
        // Blocks 0, 1 and 2; the block past the end needs no fetch.
        assert_eq!(fetches.get(), 3);
    }

    #[test]
    fn a_part_followed_counts_each_of_its_blocks_once_from_when_it_is_named() {
        let (pkg, fetches) = (package(), Cell::new(0));
        let (mut server, mut fetch) = (server_for(&pkg), fetch_from(&pkg, &fetches));
        let followed = server.followed();
        server.handle(&read_request(8192, 2048), &mut fetch).unwrap();
        server.handle(&read_request(0, 4096), &mut fetch).unwrap();
        assert_eq!(followed.read(), 0, "no part is named yet");
        // 4000 bytes from inside the second block to inside the third.
        followed.follow(5000, 4000);
        assert_eq!(followed.read(), 0, "what was read before the part was named is not counted");
        server.handle(&read_request(0, 4096), &mut fetch).unwrap();
        assert_eq!(followed.read(), 0, "the block before the part holds none of it");
        server.handle(&read_request(4096, 100), &mut fetch).unwrap();
        assert_eq!(followed.read(), 3192, "the second block, from the part's start");
        server.handle(&read_request(6000, 2000), &mut fetch).unwrap();
        assert_eq!(followed.read(), 3192, "a block read again adds nothing");
        server.handle(&read_request(8192, 2048), &mut fetch).unwrap();
        assert_eq!(followed.read(), 4000, "the third block, read before the part was named, counts now, up to the part's end");
        server.handle(&read_request(12_288, 100), &mut fetch).unwrap();
        assert_eq!(followed.read(), 4000, "past the package's end there is none of the part");
    }

    #[test]
    fn a_read_across_blocks_reaches_each_of_them_and_a_part_named_anew_starts_from_nothing() {
        let (pkg, fetches) = (package(), Cell::new(0));
        let (mut server, mut fetch) = (server_for(&pkg), fetch_from(&pkg, &fetches));
        let followed = server.followed();
        followed.follow(0, 10_240);
        server.handle(&read_request(4000, 4096), &mut fetch).unwrap();
        assert_eq!(followed.read(), 8192);
        followed.follow(8192, 2048);
        assert_eq!(followed.read(), 0);
        server.handle(&read_request(8192, 4096), &mut fetch).unwrap();
        assert_eq!(followed.read(), 2048, "the short last block is all of the part");
    }

    /// The package as a program reads it through the filesystem: each read
    /// is a request the server answers.
    struct Through<'a> {
        server: &'a mut Server,
        package: &'a [u8],
        at: u64,
    }

    impl Read for Through<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let left = (self.package.len() as u64).saturating_sub(self.at);
            let n = (buf.len() as u64).min(left) as usize;
            if n == 0 {
                return Ok(0);
            }
            let fetches = Cell::new(0);
            let mut fetch = fetch_from(self.package, &fetches);
            let (header, body) = split(self.server.handle(&read_request(self.at, n as u32), &mut fetch).unwrap());
            assert_eq!(header.error, 0);
            buf[..n].copy_from_slice(&body);
            self.at += n as u64;
            Ok(n)
        }
    }

    impl Seek for Through<'_> {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            let at = match to {
                SeekFrom::Start(at) => Some(at),
                SeekFrom::End(by) => (self.package.len() as u64).checked_add_signed(by),
                SeekFrom::Current(by) => self.at.checked_add_signed(by),
            };
            self.at = at.ok_or(std::io::ErrorKind::InvalidInput)?;
            Ok(self.at)
        }
    }

    /// An update package: a zip with its payload stored as it is, what
    /// tells of the payload after it, and the zip's directory at its end.
    fn update_package(payload: &[u8]) -> Vec<u8> {
        let entries: [(&str, &[u8]); 3] = [
            ("payload.bin", payload),
            ("payload_properties.txt", b"FILE_SIZE=40000\n"),
            ("META-INF/com/android/metadata", b"ota-type=AB\npre-device=ishtar\n"),
        ];
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            zip.start_file(name, SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn an_update_s_payload_is_followed_from_nothing_to_all_of_it_whatever_else_of_the_zip_was_read() {
        let payload: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
        let pkg = update_package(&payload);
        let mut server = server_for(&pkg);
        let followed = server.followed();
        // Telling what the package is reads its start and the zip's
        // directory, at its end, before anything is known of the payload.
        let whole = Through { server: &mut server, package: &pkg, at: 0 };
        let Package::Update(update) = identify(whole).unwrap() else { panic!("an update package") };
        assert_eq!(update.payload_size, 40_000);
        followed.follow(update.payload_offset, update.payload_size);
        assert_eq!(followed.read(), 0, "none of the payload has been read for the update yet");
        // The program that installs the update reads the payload from its
        // start to its end.
        let mut through = Through { server: &mut server, package: &pkg, at: update.payload_offset };
        let (mut taken, mut chunk) = (0u64, vec![0u8; 3000]);
        while taken < update.payload_size {
            let want = (update.payload_size - taken).min(chunk.len() as u64) as usize;
            through.read_exact(&mut chunk[..want]).unwrap();
            taken += want as u64;
            let read = followed.read();
            assert!((taken..=taken + 4096).contains(&read), "{read} of the payload counted with {taken} taken");
            assert!(read <= update.payload_size);
        }
        assert_eq!(followed.read(), update.payload_size, "all of the payload, and no more");
        // The zip's directory read again, as a program closing the file may.
        through.seek(SeekFrom::End(-64)).unwrap();
        through.read_exact(&mut chunk[..64]).unwrap();
        assert_eq!(followed.read(), update.payload_size);
    }

    #[test]
    fn each_block_fetched_is_counted_once_with_its_bytes() {
        let package = package();
        let mut server = server_for(&package);
        let fetched = server.fetched();
        let block = u64::from(server.offer.block_size);
        let mut fetch = |index: u64, out: &mut [u8]| {
            let start = (index * block) as usize;
            out.copy_from_slice(&package[start..start + out.len()]);
            Ok(())
        };
        server.handle(&read_request(0, 100), &mut fetch).unwrap();
        server.handle(&read_request(100, 100), &mut fetch).unwrap();
        assert_eq!(fetched.now().blocks, 1, "a read of the block held fetches nothing");
        server.handle(&read_request(block, 10), &mut fetch).unwrap();
        let now = fetched.now();
        assert_eq!((now.blocks, now.bytes), (2, block + server.offer.block_len(1) as u64));
    }

    #[test]
    fn a_block_that_changes_fails_every_read_after() {
        let (mut pkg, fetches) = (package(), Cell::new(0));
        let mut server = server_for(&pkg);
        let serve = |server: &mut Server, pkg: &[u8], offset| {
            let mut fetch = fetch_from(pkg, &fetches);
            split(server.handle(&read_request(offset, 4096), &mut fetch).unwrap()).0.error
        };
        assert_eq!(serve(&mut server, &pkg, 0), 0);
        assert_eq!(serve(&mut server, &pkg, 4096), 0);
        pkg[10] ^= 0xff;
        assert_eq!(serve(&mut server, &pkg, 0), -libc::EIO);
        assert_eq!(server.fault(), Some(&Fault::Changed(0)));
        assert_eq!(serve(&mut server, &pkg, 8192), -libc::EIO);
    }

    #[test]
    fn a_failed_fetch_fails_the_read() {
        let offer = Offer { size: 10_240, block_size: 4096 };
        let mut server = Server::new(offer);
        let mut fetch = |_: u64, _: &mut [u8]| Err("USB: the computer closed the stream".to_string());
        let (h, _) = split(server.handle(&read_request(0, 4096), &mut fetch).unwrap());
        assert_eq!(h.error, -libc::EIO);
        assert_eq!(server.fault(), Some(&Fault::Transfer("USB: the computer closed the stream".into())));
    }

    #[test]
    fn unknown_and_unsupported_requests_get_enosys() {
        let (pkg, fetches) = (package(), Cell::new(0));
        let (mut server, mut fetch) = (server_for(&pkg), fetch_from(&pkg, &fetches));
        let (h, _) = split(server.handle(&request_raw(fuse_opcode::FUSE_STATFS, ROOT_ID, &[]), &mut fetch).unwrap());
        assert_eq!(h.error, -libc::ENOSYS);
        let mut odd = request_raw(fuse_opcode::FUSE_STATFS, ROOT_ID, &[]);
        odd[4..8].copy_from_slice(&999u32.to_le_bytes());
        let (h, _) = split(server.handle(&odd, &mut fetch).unwrap());
        assert_eq!(h.error, -libc::ENOSYS);
        assert!(server.handle(&[0; 8], &mut fetch).is_err());
    }

    #[test]
    fn a_file_on_the_phone_is_served_in_blocks_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("boot.img");
        let content: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &content).unwrap();
        let (mut file, offer) = LocalFile::open(&path).unwrap();
        assert_eq!(offer, Offer { size: 150_000, block_size: FILE_BLOCK });
        assert!(offer.check().is_ok());
        let mut server = Server::new(offer);
        let mut fetch = |index: u64, out: &mut [u8]| file.read_block(index, out);
        // Across the first block into the second, and the short last one.
        let (h, body) = split(server.handle(&read_request(65_000, 1_000), &mut fetch).unwrap());
        assert_eq!(h.error, 0);
        assert_eq!(body, content[65_000..66_000]);
        let (_, body) = split(server.handle(&read_request(131_072, 65_536), &mut fetch).unwrap());
        assert_eq!(body[..18_928], content[131_072..]);
        assert!(body[18_928..].iter().all(|&b| b == 0), "zeros past the end");
    }

    #[test]
    fn a_file_cut_short_while_served_fails_the_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update.zip");
        std::fs::write(&path, vec![7u8; 200_000]).unwrap();
        let (mut file, offer) = LocalFile::open(&path).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_len(70_000).unwrap();
        let mut server = Server::new(offer);
        let mut fetch = |index: u64, out: &mut [u8]| file.read_block(index, out);
        let (h, _) = split(server.handle(&read_request(65_536, 4096), &mut fetch).unwrap());
        assert_eq!(h.error, -libc::EIO);
        assert!(matches!(server.fault(), Some(Fault::Transfer(_))));
    }

    #[test]
    fn a_file_too_big_for_the_usual_blocks_gets_bigger_ones() {
        assert_eq!(file_block(0), FILE_BLOCK);
        assert_eq!(file_block(7_103_041_280), FILE_BLOCK, "a whole system update");
        assert_eq!(file_block(16 << 30), FILE_BLOCK, "the most the usual blocks hold");
        assert_eq!(file_block((16 << 30) + 1), 2 * FILE_BLOCK);
        let size = 100 << 30;
        let offer = Offer { size, block_size: file_block(size) };
        assert!(offer.check().is_ok());
    }
}
