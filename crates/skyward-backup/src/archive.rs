//! A folder's files as an archive, and back: the data partition's files
//! for a backup, each with what the system gave it beyond its contents.
//! That is its owner, permissions and times, its SELinux label and its
//! other extended attributes, the project its storage is counted in and,
//! for a folder, whether a key of its own begins there. Only the system can
//! make such a folder, so one gone is not made again.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use skyward_files::Cancelled;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tar::{Archive, Builder, EntryType, Header};

/// How the archive's extended headers name what a tar header leaves out.
const XATTR: &str = "SCHILY.xattr.";
const XATTR_HEX: &str = "SKYWARD.xattr-hex.";
const PROJECT: &str = "SKYWARD.project";
const INHERITS: &str = "SKYWARD.project-inherit";
const KEY_ROOT: &str = "SKYWARD.key-root";
const MTIME: &str = "mtime";

/// Paths in a folder left out of its archive and left alone when an
/// archive is unpacked into it, each from the folder, a `*` in it standing
/// for any one name; paths inside those that are taken all the same; and
/// what a rule of the caller's leaves out besides.
pub struct Skipped {
    paths: Vec<Vec<String>>,
    kept: Vec<Vec<String>>,
    also: Option<Rule>,
}

/// A rule of the caller's: whether an entry is left out, by where it is
/// from the folder.
type Rule = Box<dyn Fn(&Path) -> bool>;

/// A path as the names it goes through.
fn names(path: &str) -> Vec<String> {
    path.split('/').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// Whether `names` are what `pattern` names, one for one.
fn named(pattern: &[String], names: &[&str]) -> bool {
    pattern.len() == names.len() && pattern.iter().zip(names).all(|(want, name)| want == "*" || want == name)
}

impl Skipped {
    pub fn new(paths: &[String]) -> Skipped {
        Skipped { paths: paths.iter().map(|p| names(p)).collect(), kept: Vec::new(), also: None }
    }

    /// Taking `kept` all the same, each a path inside what is skipped, with
    /// all it holds: the folders on the way to it are gone through, and
    /// what else they hold stays skipped.
    pub fn but(mut self, kept: &[String]) -> Skipped {
        self.kept.extend(kept.iter().map(|p| names(p)));
        self
    }

    /// Leaving out what `also` says besides, by where each entry is from
    /// the folder.
    pub fn and(mut self, also: impl Fn(&Path) -> bool + 'static) -> Skipped {
        self.also = Some(Box::new(also));
        self
    }

    /// Whether `rel` is left out: skipped or inside what is, and neither
    /// kept nor on the way to what is kept; or left out by the caller's
    /// rule.
    fn leaves(&self, rel: &Path) -> bool {
        if self.also.as_ref().is_some_and(|also| also(rel)) {
            return true;
        }
        let names: Vec<&str> = rel.components().map(|c| c.as_os_str().to_str().unwrap_or_default()).collect();
        let within = |patterns: &[Vec<String>]| (1..=names.len()).any(|n| patterns.iter().any(|p| named(p, &names[..n])));
        let on_the_way = self.kept.iter().any(|p| p.len() > names.len() && named(&p[..names.len()], &names));
        within(&self.paths) && !within(&self.kept) && !on_the_way
    }
}

/// What becomes of what a folder holds that an archive unpacked into it
/// does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Others {
    /// Taken away, so that the folder holds what the archive does and no
    /// more.
    Removed,
    /// Left as they are.
    Kept,
}

/// Why an entry did not read as its folder was archived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The key it is encrypted with is not in the kernel: a folder the
    /// system encrypts anew each time it starts, under a key it keeps
    /// nowhere.
    NoKey,
    /// It changed meanwhile: it is gone, or shorter than it was when its
    /// folder was listed.
    Changed,
    /// The system could not read it.
    Failed,
}

/// An entry that did not read as its folder was archived, and is not in the
/// archive, a folder with all it holds; or a file that read in part, whose
/// rest the archive holds as zeros. An archive is unpacked leaving these as
/// the folder unpacked into has them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    /// Where it is, from the folder archived.
    pub path: String,
    pub why: Why,
    /// What the system said of a failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

impl Unread {
    fn new(rel: &Path, e: &anyhow::Error) -> Unread {
        let io = e.chain().find_map(|cause| cause.downcast_ref::<io::Error>());
        let why = match io {
            Some(io) if no_key(io) => Why::NoKey,
            Some(io) if matches!(io.kind(), ErrorKind::NotFound | ErrorKind::UnexpectedEof) => Why::Changed,
            _ => Why::Failed,
        };
        Unread { path: rel.to_string_lossy().into_owned(), why, said: (why == Why::Failed).then(|| format!("{e:#}")) }
    }

    fn no_key(rel: &Path) -> Unread {
        Unread { path: rel.to_string_lossy().into_owned(), why: Why::NoKey, said: None }
    }
}

/// Whether the kernel refused to read for want of the key.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn no_key(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::ENOKEY)
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn no_key(_: &io::Error) -> bool {
    false
}

/// Whether `rel`, from a folder, is one of `unread` or inside one.
pub fn among(unread: &[Unread], rel: &Path) -> bool {
    let rel = rel.to_string_lossy();
    unread.iter().any(|u| Path::new(rel.as_ref()).starts_with(&u.path))
}

/// The key the entries of the folder at `path` are encrypted with, and
/// whether a key of its own begins there, `above` being its folder's: for a
/// folder whose key is in the kernel, or that is not encrypted.
enum Keyed {
    Open { own: Option<Vec<u8>>, begins: bool },
    /// The key that begins there is not in the kernel: neither the names
    /// in it nor what they hold read.
    Closed,
}

fn keyed(path: &Path, above: Option<&[u8]>) -> Result<Keyed> {
    let own = key(path)?;
    let begins = own.as_deref() != above;
    if begins && let Some(policy) = &own && !key_is_in(path, policy)? {
        return Ok(Keyed::Closed);
    }
    Ok(Keyed::Open { own, begins })
}

/// How many bytes of file contents `pack` would archive, each file with
/// more than one name once, and how many entries there are; stopping when
/// asked to. What does not read here is not counted: `pack` finds it again,
/// and tells of it.
pub fn measure(root: &Path, skipped: &Skipped, cancel: &AtomicBool) -> Result<(u64, u64)> {
    struct Measuring<'a> {
        dev: u64,
        skipped: &'a Skipped,
        cancel: &'a AtomicBool,
        seen: HashSet<(u64, u64)>,
        sum: (u64, u64),
    }
    fn walk(m: &mut Measuring, entries: Vec<Child>, rel: &Path, above: Option<&[u8]>) -> Result<()> {
        if m.cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        for (name, path, meta) in entries {
            let rel = rel.join(&name);
            let Ok(meta) = meta else { continue };
            if m.skipped.leaves(&rel) || meta.file_type().is_socket() || (meta.is_dir() && meta.dev() != m.dev) {
                continue;
            }
            if meta.is_dir() {
                let Ok(Keyed::Open { own, .. }) = keyed(&path, above) else { continue };
                m.sum.1 += 1;
                if let Ok(entries) = children(&path) {
                    walk(m, entries, &rel, own.as_deref())?;
                }
                continue;
            }
            m.sum.1 += 1;
            if meta.is_file() && (meta.nlink() == 1 || m.seen.insert((meta.dev(), meta.ino()))) {
                m.sum.0 += meta.len();
            }
        }
        Ok(())
    }
    let dev = fs::symlink_metadata(root).with_context(|| format!("look at {}", root.display()))?.dev();
    let mut measuring = Measuring { dev, skipped, cancel, seen: HashSet::new(), sum: (0, 0) };
    walk(&mut measuring, children(root)?, Path::new(""), key(root)?.as_deref())?;
    Ok(measuring.sum)
}

/// An entry of a folder: its name, where it is, and what it is, not
/// following links, or why that could not be seen.
type Child = (std::ffi::OsString, PathBuf, io::Result<fs::Metadata>);

/// The entries of a folder in the order of their names.
fn children(folder: &Path) -> Result<Vec<Child>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(folder).with_context(|| format!("read {}", folder.display()))? {
        let entry = entry.with_context(|| format!("read {}", folder.display()))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path);
        out.push((entry.file_name(), path, meta));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Write the files of `root` to `out` as an archive: all but what is
/// `skipped`, sockets, which only the program that made them answers, and
/// what another filesystem mounted inside holds. A folder comes before what
/// it holds. An entry that does not read is left out, a folder with all it
/// holds, and the rest is archived all the same: gives those entries, and
/// the files that read only in part. Tells how many bytes of file contents
/// are gone through so far.
pub fn pack(root: &Path, skipped: &Skipped, out: impl Write, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Vec<Unread>> {
    let mut b = Builder::new(out);
    let meta = fs::symlink_metadata(root).with_context(|| format!("look at {}", root.display()))?;
    let mut packing = Packing { links: HashMap::new(), unread_files: HashMap::new(), unread: Vec::new(), done: 0, cancel, progress };
    packing.folder(&mut b, children(root)?, Path::new(""), meta.dev(), skipped, key(root)?.as_deref())?;
    b.into_inner().context("finish the archive")?.flush().context("finish the archive")?;
    Ok(packing.unread)
}

struct Packing<'a> {
    /// The first path archived of each file with more than one name, by its
    /// device and inode; the others are archived as links to it.
    links: HashMap<(u64, u64), PathBuf>,
    /// The files with more than one name that did not read whole, each
    /// with why: their other names are left out as the first was.
    unread_files: HashMap<(u64, u64), Unread>,
    unread: Vec<Unread>,
    done: u64,
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(u64),
}

/// What an entry is archived from beyond what listing its folder showed of
/// it, read before anything of the entry is written: one that does not read
/// leaves nothing of itself in the archive.
struct Held {
    records: Vec<(String, Vec<u8>)>,
    body: Body,
}

enum Body {
    /// A folder, with the key its own entries are encrypted with.
    Folder(Option<Vec<u8>>),
    /// A link, and where it points.
    Link(PathBuf),
    /// A file, open to be read.
    File(File),
    /// Another name of a file archived already, at this path in the
    /// archive.
    Name(PathBuf),
    /// A device or a pipe.
    Node,
}

/// How an entry went into the archive.
enum Taken {
    /// Whole: a folder with the key its own entries are encrypted with.
    Whole(Option<Vec<u8>>),
    /// Not, or a file only in part.
    Not(Unread),
}

impl Packing<'_> {
    /// Archive `entries`, what a folder holds; `rel` is where the folder is
    /// in the archive and `above` the key its own entries are encrypted
    /// with.
    fn folder<W: Write>(&mut self, b: &mut Builder<W>, entries: Vec<Child>, rel: &Path, dev: u64, skipped: &Skipped, above: Option<&[u8]>) -> Result<()> {
        for (name, path, meta) in entries {
            let rel = rel.join(&name);
            if skipped.leaves(&rel) {
                continue;
            }
            let meta = match meta {
                Ok(meta) => meta,
                Err(e) => {
                    self.unread.push(Unread::new(&rel, &anyhow::Error::new(e).context("look at it")));
                    continue;
                }
            };
            if meta.file_type().is_socket() || (meta.is_dir() && meta.dev() != dev) {
                continue;
            }
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Cancelled.into());
            }
            let taken = match self.entry(b, &path, &rel, &meta, above) {
                Ok(taken) => taken,
                // A file stopped partway through comes back as an error of
                // the archive's writing; it was stopped all the same.
                Err(_) if self.cancel.load(Ordering::Relaxed) => return Err(Cancelled.into()),
                Err(e) => return Err(e.context(format!("archive {}", path.display()))),
            };
            match taken {
                Taken::Not(unread) => self.unread.push(unread),
                Taken::Whole(own) if meta.is_dir() => match children(&path) {
                    Ok(entries) => self.folder(b, entries, &rel, dev, skipped, own.as_deref())?,
                    // The folder itself is archived, and nothing it holds.
                    Err(e) => self.unread.push(Unread::new(&rel, &e)),
                },
                Taken::Whole(_) => {}
            }
        }
        Ok(())
    }

    /// Read what the entry at `path` is archived from; `first` is where a
    /// file with more than one name is archived already.
    fn held(path: &Path, meta: &fs::Metadata, above: Option<&[u8]>, first: Option<PathBuf>) -> Result<Option<(Held, bool)>> {
        let kind = meta.file_type();
        let (body, key_root) = if kind.is_dir() {
            match keyed(path, above)? {
                Keyed::Open { own, begins } => (Body::Folder(own), begins),
                Keyed::Closed => return Ok(None),
            }
        } else if kind.is_symlink() {
            (Body::Link(fs::read_link(path).context("read where it points")?), false)
        } else if let Some(first) = first {
            (Body::Name(first), false)
        } else if kind.is_file() {
            (Body::File(File::open(path).context("open it")?), false)
        } else {
            (Body::Node, false)
        };
        Ok(Some((Held { records: beyond(path, meta)?, body }, key_root)))
    }

    /// Archive the entry at `path`, `above` being the key its folder's
    /// entries are encrypted with. Fails only where the archive does not
    /// take what is written to it.
    fn entry<W: Write>(&mut self, b: &mut Builder<W>, path: &Path, rel: &Path, meta: &fs::Metadata, above: Option<&[u8]>) -> Result<Taken> {
        let kind = meta.file_type();
        let id = (meta.dev(), meta.ino());
        let names = kind.is_file() && meta.nlink() > 1;
        if names && let Some(first) = self.unread_files.get(&id) {
            return Ok(Taken::Not(Unread { path: rel.to_string_lossy().into_owned(), ..first.clone() }));
        }
        let first = if names { self.links.get(&id).cloned() } else { None };
        let counted = kind.is_file() && first.is_none();
        let (held, key_root) = match Self::held(path, meta, above, first) {
            Ok(Some(held)) => held,
            Ok(None) => return Ok(Taken::Not(Unread::no_key(rel))),
            Err(e) => {
                let unread = Unread::new(rel, &e);
                if counted {
                    self.pass(meta.len());
                }
                if names {
                    self.unread_files.insert(id, unread.clone());
                }
                return Ok(Taken::Not(unread));
            }
        };
        let mut header = Header::new_gnu();
        header.set_mode(meta.mode() & 0o7777);
        header.set_uid(u64::from(meta.uid()));
        header.set_gid(u64::from(meta.gid()));
        header.set_mtime(meta.mtime().max(0) as u64);
        header.set_size(0);
        let mut records = held.records;
        records.push((MTIME.into(), format!("{}.{:09}", meta.mtime(), meta.mtime_nsec()).into_bytes()));
        if key_root {
            records.push((KEY_ROOT.into(), b"1".to_vec()));
        }
        b.append_pax_extensions(records.iter().map(|(k, v)| (k.as_str(), v.as_slice())))?;
        match held.body {
            Body::Folder(own) => {
                header.set_entry_type(EntryType::Directory);
                b.append_data(&mut header, rel, io::empty())?;
                return Ok(Taken::Whole(own));
            }
            Body::Link(target) => {
                header.set_entry_type(EntryType::Symlink);
                b.append_link(&mut header, rel, target)?;
            }
            Body::Name(first) => {
                header.set_entry_type(EntryType::Link);
                b.append_link(&mut header, rel, first)?;
            }
            Body::File(file) => {
                header.set_entry_type(EntryType::Regular);
                header.set_size(meta.len());
                let mut feed = Feed { file, left: meta.len(), failed: None, done: &mut self.done, cancel: self.cancel, progress: &mut *self.progress };
                b.append_data(&mut header, rel, &mut feed)?;
                if let Some(e) = feed.failed {
                    let unread = Unread::new(rel, &anyhow::Error::new(e).context("read it"));
                    if names {
                        self.unread_files.insert(id, unread.clone());
                    }
                    return Ok(Taken::Not(unread));
                }
                if names {
                    self.links.insert(id, rel.to_path_buf());
                }
            }
            Body::Node => {
                header.set_entry_type(match kind {
                    k if k.is_char_device() => EntryType::Char,
                    k if k.is_block_device() => EntryType::Block,
                    _ => EntryType::Fifo,
                });
                header.set_device_major(major(meta.rdev()))?;
                header.set_device_minor(minor(meta.rdev()))?;
                b.append_data(&mut header, rel, io::empty())?;
            }
        }
        Ok(Taken::Whole(None))
    }

    /// Count `bytes` of file contents as gone through with nothing of them
    /// archived.
    fn pass(&mut self, bytes: u64) {
        self.done += bytes;
        (self.progress)(self.done);
    }
}

/// A file's contents as the archive takes them: as many bytes as it held
/// when it was looked at, telling the bytes gone through so far, and
/// stopping when asked to. Once the file does not read, the rest of those
/// bytes are given as zeros, the archive's header having said how many
/// come, and why it did not is kept.
struct Feed<'a> {
    file: File,
    left: u64,
    failed: Option<io::Error>,
    done: &'a mut u64,
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(u64),
}

impl Read for Feed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other(Cancelled));
        }
        if self.left == 0 {
            return Ok(0);
        }
        let want = buf.len().min(self.left as usize);
        let read = match self.failed {
            Some(_) => Ok(0),
            None => self.file.read(&mut buf[..want]),
        };
        let n = match read {
            Ok(n) if n > 0 => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => return Err(e),
            ended => {
                if self.failed.is_none() {
                    self.failed = Some(match ended {
                        Err(e) => e,
                        Ok(_) => io::Error::new(ErrorKind::UnexpectedEof, "the file got shorter while it was archived"),
                    });
                }
                buf[..want].fill(0);
                want
            }
        };
        self.left -= n as u64;
        *self.done += n as u64;
        (self.progress)(*self.done);
        Ok(n)
    }
}

/// What unpacking left out: the folders a key of their own began in that
/// are gone, with what the archive held in them; only the system makes
/// such a folder, for a user it knows.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Unpacked {
    pub unmade: Vec<PathBuf>,
}

/// What an entry's extended header held.
#[derive(Default)]
struct Records {
    xattrs: Vec<(String, Vec<u8>)>,
    project: Option<u32>,
    inherits: bool,
    key_root: bool,
    mtime: Option<(i64, u32)>,
}

/// Put what the archive from `input` holds into `root`: each entry as it
/// was archived, with all it had beyond its contents, a folder that is
/// there already kept as it is. Where `others` are removed, what the
/// archive does not hold is then taken away, but for what is `skipped` and
/// the folders a key of their own begins in. Tells how many bytes of file
/// contents are written so far.
pub fn unpack(
    input: impl Read,
    root: &Path,
    skipped: &Skipped,
    others: Others,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<Unpacked> {
    let mut archive = Archive::new(input);
    let mut held: HashSet<PathBuf> = HashSet::new();
    let mut folders: Vec<(PathBuf, (i64, u32))> = Vec::new();
    let mut unpacked = Unpacked::default();
    let mut done = 0u64;
    for entry in archive.entries().context("read the archive")? {
        if cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let mut entry = entry.context("read the archive")?;
        let rel = entry.path().context("read the archive")?.into_owned();
        ensure!(rel.components().all(|c| matches!(c, Component::Normal(_))), "the archive names {} outside its folder", rel.display());
        if skipped.leaves(&rel) || unpacked.unmade.iter().any(|u| rel.starts_with(u)) {
            continue;
        }
        let records = records(&mut entry).with_context(|| format!("read what the archive holds of {}", rel.display()))?;
        let header = entry.header().clone();
        let path = root.join(&rel);
        let mtime = records.mtime.unwrap_or((header.mtime()? as i64, 0));
        let made = (|| -> Result<bool> {
            match header.entry_type() {
                EntryType::Directory => {
                    match fs::symlink_metadata(&path) {
                        Ok(there) if there.is_dir() => {}
                        Ok(_) => remove(&path)?,
                        Err(e) if e.kind() == ErrorKind::NotFound => {}
                        Err(e) => return Err(e).context("look at it"),
                    }
                    if !path.exists() {
                        if records.key_root {
                            return Ok(false);
                        }
                        fs::create_dir(&path).context("make it")?;
                    }
                    give(&path, &header, &records, false)?;
                    folders.push((rel.clone(), mtime));
                }
                EntryType::Regular => {
                    let name = path.file_name().context("it has no name")?.to_string_lossy().into_owned();
                    let temp = path.with_file_name(format!(".{name}.skyward-restore"));
                    // One a restore that stopped left behind goes first.
                    remove_any(&temp)?;
                    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp).context("make it")?;
                    let mut buf = vec![0u8; 1 << 20];
                    loop {
                        if cancel.load(Ordering::Relaxed) {
                            drop(file);
                            fs::remove_file(&temp).context("take away the part written")?;
                            return Err(Cancelled.into());
                        }
                        let n = entry.read(&mut buf).context("read it from the archive")?;
                        if n == 0 {
                            break;
                        }
                        file.write_all(&buf[..n]).context("write it")?;
                        done += n as u64;
                        progress(done);
                    }
                    file.sync_all().context("write it")?;
                    drop(file);
                    give(&temp, &header, &records, false)?;
                    times(&temp, mtime)?;
                    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                        remove(&path)?;
                    }
                    fs::rename(&temp, &path).context("put it in place")?;
                }
                EntryType::Symlink => {
                    let target = entry.link_name().context("read where it points")?.context("it points nowhere")?.into_owned();
                    remove_any(&path)?;
                    std::os::unix::fs::symlink(&target, &path).context("make it")?;
                    give(&path, &header, &records, true)?;
                    times(&path, mtime)?;
                }
                EntryType::Link => {
                    let first = entry.link_name().context("read what it is another name of")?.context("it names no file")?.into_owned();
                    remove_any(&path)?;
                    fs::hard_link(root.join(first), &path).context("make it")?;
                }
                EntryType::Char | EntryType::Block | EntryType::Fifo => {
                    remove_any(&path)?;
                    let c = cstr(&path)?;
                    let mode = (header.mode()? & 0o7777) as libc::mode_t;
                    let made = match header.entry_type() {
                        EntryType::Fifo => unsafe { libc::mkfifo(c.as_ptr(), mode) },
                        kind => {
                            let kind = if kind == EntryType::Char { libc::S_IFCHR } else { libc::S_IFBLK };
                            let dev = libc::makedev(header.device_major()?.unwrap_or(0) as _, header.device_minor()?.unwrap_or(0) as _);
                            unsafe { libc::mknod(c.as_ptr(), kind | mode, dev) }
                        }
                    };
                    if made != 0 {
                        return Err(io::Error::last_os_error()).context("make it");
                    }
                    give(&path, &header, &records, false)?;
                    times(&path, mtime)?;
                }
                other => bail!("the archive holds a {other:?} there"),
            }
            Ok(true)
        })()
        .with_context(|| format!("restore {}", path.display()))?;
        if !made {
            unpacked.unmade.push(rel);
            continue;
        }
        held.insert(rel);
    }
    if others == Others::Removed {
        let dev = fs::symlink_metadata(root).with_context(|| format!("look at {}", root.display()))?.dev();
        sweep(root, Path::new(""), dev, &held, skipped, key(root)?.as_deref())?;
    }
    // A folder's time goes last, its contents having changed it, the
    // deepest first.
    for (rel, mtime) in folders.iter().rev() {
        times(&root.join(rel), *mtime)?;
    }
    Ok(unpacked)
}

/// Take away what the folder at `rel` in `root` holds that `held` does
/// not: all but what is `skipped`, what another filesystem mounted inside
/// holds, and the folders a key of their own begins in, which the system
/// made; `above` is the key the folder's own entries are encrypted with.
fn sweep(root: &Path, rel: &Path, dev: u64, held: &HashSet<PathBuf>, skipped: &Skipped, above: Option<&[u8]>) -> Result<()> {
    for (name, path, meta) in children(&root.join(rel))? {
        let meta = meta.with_context(|| format!("look at {}", path.display()))?;
        let rel = rel.join(&name);
        if skipped.leaves(&rel) || (meta.is_dir() && meta.dev() != dev) {
            continue;
        }
        let own = if meta.is_dir() { key(&path)? } else { None };
        if held.contains(&rel) {
            if meta.is_dir() {
                sweep(root, &rel, dev, held, skipped, own.as_deref())?;
            }
        } else if !(meta.is_dir() && own.as_deref() != above) {
            remove(&path)?;
        }
    }
    Ok(())
}

/// Take away whatever is at `path`, a folder whole.
fn remove(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("look at {}", path.display()))?;
    match meta.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    }
    .with_context(|| format!("take away {}", path.display()))
}

/// Take away whatever is at `path`, if anything is.
fn remove_any(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => remove(path),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("look at {}", path.display())),
    }
}

fn records(entry: &mut tar::Entry<impl Read>) -> Result<Records> {
    let mut r = Records::default();
    let Some(extensions) = entry.pax_extensions()? else { return Ok(r) };
    for ext in extensions {
        let ext = ext?;
        let key = ext.key()?;
        let value = ext.value_bytes();
        if let Some(name) = key.strip_prefix(XATTR) {
            r.xattrs.push((name.to_string(), value.to_vec()));
        } else if let Some(name) = key.strip_prefix(XATTR_HEX) {
            let decoded = hex::decode(value).with_context(|| format!("decode hex xattr {name}"))?;
            r.xattrs.push((name.to_string(), decoded));
        } else if key == PROJECT {
            r.project = Some(std::str::from_utf8(value)?.parse()?);
        } else if key == INHERITS {
            r.inherits = value == b"1";
        } else if key == KEY_ROOT {
            r.key_root = value == b"1";
        } else if key == MTIME {
            r.mtime = Some(time(std::str::from_utf8(value)?)?);
        }
    }
    Ok(r)
}

/// A time as the extended header writes it: seconds, and nanoseconds after
/// a point.
fn time(text: &str) -> Result<(i64, u32)> {
    let (secs, frac) = text.split_once('.').unwrap_or((text, ""));
    let digits: String = frac.chars().chain(std::iter::repeat('0')).take(9).collect();
    Ok((secs.parse().with_context(|| format!("read the time {text}"))?, digits.parse().with_context(|| format!("read the time {text}"))?))
}

/// Give an entry the owner, permissions and all else the archive held of
/// it. A link has no permissions of its own.
fn give(path: &Path, header: &Header, records: &Records, link: bool) -> Result<()> {
    let (uid, gid) = (header.uid()? as u32, header.gid()? as u32);
    std::os::unix::fs::lchown(path, Some(uid), Some(gid)).context("give it its owner")?;
    if !link {
        fs::set_permissions(path, fs::Permissions::from_mode(header.mode()? & 0o7777)).context("give it its permissions")?;
    }
    for (name, value) in &records.xattrs {
        set_xattr(path, name, value)?;
    }
    if !link && (records.project.is_some() || records.inherits) {
        set_project(path, records.project.unwrap_or(0), records.inherits)?;
    }
    Ok(())
}

/// Give an entry its times, a link its own: the time it changed, and the
/// same as the time it was read.
fn times(path: &Path, (secs, nanos): (i64, u32)) -> Result<()> {
    let c = cstr(path)?;
    let t = libc::timespec { tv_sec: secs as _, tv_nsec: nanos as _ };
    if unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), [t, t].as_ptr(), libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("give {} its times", path.display()));
    }
    Ok(())
}

fn cstr(path: &Path) -> Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes()).with_context(|| format!("{} holds a NUL", path.display()))
}

fn major(rdev: u64) -> u32 {
    ((rdev >> 32) & 0xffff_f000) as u32 | ((rdev >> 8) & 0xfff) as u32
}

fn minor(rdev: u64) -> u32 {
    ((rdev >> 12) & 0xffff_ff00) as u32 | (rdev & 0xff) as u32
}

/// The file's attributes on the filesystem, as the kernel hands them out
/// and takes them.
#[cfg(target_os = "android")]
#[repr(C)]
#[derive(Default)]
struct FsXattr {
    xflags: u32,
    extsize: u32,
    nextents: u32,
    projid: u32,
    cowextsize: u32,
    pad: [u8; 8],
}

#[cfg(target_os = "android")]
const FS_IOC_FSGETXATTR: libc::c_int = 0x801c_581f_u32 as libc::c_int;
#[cfg(target_os = "android")]
const FS_IOC_FSSETXATTR: libc::c_int = 0x401c_5820_u32 as libc::c_int;
/// New entries in a folder with this go in the folder's project.
#[cfg(target_os = "android")]
const FS_XFLAG_PROJINHERIT: u32 = 0x200;
#[cfg(target_os = "android")]
const FS_IOC_GET_ENCRYPTION_POLICY_EX: libc::c_int = 0xc009_6616_u32 as libc::c_int;

/// The extended attributes of an entry, a link's own, the SELinux label
/// among them, and the project its storage is counted in.
#[cfg(target_os = "android")]
fn beyond(path: &Path, meta: &fs::Metadata) -> Result<Vec<(String, Vec<u8>)>> {
    let c = cstr(path)?;
    let mut out = Vec::new();
    let size = unsafe { libc::llistxattr(c.as_ptr(), std::ptr::null_mut(), 0) };
    if size < 0 {
        return Err(io::Error::last_os_error()).context("list its attributes");
    }
    let mut names = vec![0u8; size as usize];
    let size = unsafe { libc::llistxattr(c.as_ptr(), names.as_mut_ptr().cast(), names.len()) };
    if size < 0 {
        return Err(io::Error::last_os_error()).context("list its attributes");
    }
    for raw in names[..size as usize].split(|&b| b == 0).filter(|n| !n.is_empty()) {
        let name = std::ffi::CString::new(raw).expect("a name split at NULs holds none");
        let len = unsafe { libc::lgetxattr(c.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0) };
        if len < 0 {
            return Err(io::Error::last_os_error()).with_context(|| format!("read its attribute {name:?}"));
        }
        let mut value = vec![0u8; len as usize];
        let len = unsafe { libc::lgetxattr(c.as_ptr(), name.as_ptr(), value.as_mut_ptr().cast(), value.len()) };
        if len < 0 {
            return Err(io::Error::last_os_error()).with_context(|| format!("read its attribute {name:?}"));
        }
        value.truncate(len as usize);
        let attr_name = String::from_utf8_lossy(raw);
        if value.contains(&b'\n') {
            out.push((format!("{XATTR_HEX}{attr_name}"), hex::encode(&value).into_bytes()));
        } else {
            out.push((format!("{XATTR}{attr_name}"), value));
        }
    }
    if meta.is_file() || meta.is_dir() {
        let fsx = fs_attributes(path)?;
        if fsx.projid != 0 {
            out.push((PROJECT.into(), fsx.projid.to_string().into_bytes()));
        }
        if fsx.xflags & FS_XFLAG_PROJINHERIT != 0 {
            out.push((INHERITS.into(), b"1".to_vec()));
        }
    }
    Ok(out)
}

#[cfg(not(target_os = "android"))]
fn beyond(_path: &Path, _meta: &fs::Metadata) -> Result<Vec<(String, Vec<u8>)>> {
    Ok(Vec::new())
}

/// A file or folder opened only to ask the kernel about it.
#[cfg(target_os = "android")]
fn open_bare(path: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .with_context(|| format!("open {}", path.display()))
}

#[cfg(target_os = "android")]
fn fs_attributes(path: &Path) -> Result<FsXattr> {
    use std::os::fd::AsRawFd;
    let file = open_bare(path)?;
    let mut fsx = FsXattr::default();
    if unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_FSGETXATTR, &mut fsx) } != 0 {
        let e = io::Error::last_os_error();
        if matches!(e.raw_os_error(), Some(libc::ENOTTY | libc::EOPNOTSUPP)) {
            return Ok(FsXattr::default());
        }
        return Err(e).context("read its project");
    }
    Ok(fsx)
}

#[cfg(target_os = "android")]
fn set_project(path: &Path, project: u32, inherits: bool) -> Result<()> {
    use std::os::fd::AsRawFd;
    let file = open_bare(path)?;
    let mut fsx = fs_attributes(path)?;
    fsx.projid = project;
    fsx.xflags = if inherits { fsx.xflags | FS_XFLAG_PROJINHERIT } else { fsx.xflags & !FS_XFLAG_PROJINHERIT };
    if unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_FSSETXATTR, &fsx) } != 0 {
        return Err(io::Error::last_os_error()).context("give it its project");
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn set_project(_path: &Path, _project: u32, _inherits: bool) -> Result<()> {
    unreachable!("only the phone counts storage in projects")
}

/// Give an entry an extended attribute, a link its own. One the filesystem
/// keeps none of is let go.
#[cfg(target_os = "android")]
fn set_xattr(path: &Path, name: &str, value: &[u8]) -> Result<()> {
    let c = cstr(path)?;
    let n = std::ffi::CString::new(name).with_context(|| format!("the attribute {name} holds a NUL"))?;
    if unsafe { libc::lsetxattr(c.as_ptr(), n.as_ptr(), value.as_ptr().cast(), value.len(), 0) } != 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::EOPNOTSUPP) {
            return Ok(());
        }
        return Err(e).with_context(|| format!("give it its attribute {name}"));
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn set_xattr(_path: &Path, _name: &str, _value: &[u8]) -> Result<()> {
    unreachable!("only the phone's archives hold extended attributes")
}

/// The key a folder's own entries are encrypted with, as the kernel tells
/// it; none for a folder of a filesystem that encrypts nothing, or one that
/// is not encrypted.
#[cfg(target_os = "android")]
fn key(path: &Path) -> Result<Option<Vec<u8>>> {
    use std::os::fd::AsRawFd;
    // The size of the policy, which the kernel takes and sets, then the
    // policy, the largest the kernel writes.
    const POLICY: usize = 24;
    let file = open_bare(path)?;
    let mut arg = [0u8; 8 + POLICY];
    arg[..8].copy_from_slice(&(POLICY as u64).to_ne_bytes());
    if unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_GET_ENCRYPTION_POLICY_EX, arg.as_mut_ptr()) } != 0 {
        let e = io::Error::last_os_error();
        if matches!(e.raw_os_error(), Some(libc::ENODATA | libc::ENOTTY | libc::EOPNOTSUPP)) {
            return Ok(None);
        }
        return Err(e).with_context(|| format!("read how {} is encrypted", path.display()));
    }
    let size = u64::from_ne_bytes(arg[..8].try_into().expect("eight bytes")) as usize;
    Ok(Some(arg[8..8 + size.min(POLICY)].to_vec()))
}

#[cfg(not(target_os = "android"))]
fn key(_path: &Path) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

/// Whether the key `policy` names, the one the entries of the folder at
/// `path` are encrypted with, is in the kernel: only then do the names in
/// the folder and what they hold read.
#[cfg(target_os = "android")]
fn key_is_in(path: &Path, policy: &[u8]) -> Result<bool> {
    use std::os::fd::AsRawFd;
    const FS_IOC_GET_ENCRYPTION_KEY_STATUS: libc::c_int = 0xc080_661a_u32 as libc::c_int;
    /// How the first kind of policy names its key, by eight bytes after
    /// its four of how it encrypts, and how the second does, by sixteen
    /// after eight.
    const BY_DESCRIPTOR: u32 = 1;
    const BY_IDENTIFIER: u32 = 2;
    const PRESENT: u32 = 2;
    // What names the key: its kind, four bytes reserved, and the name in
    // thirty-two; then twenty-four reserved, and what the kernel answers,
    // the key's status first.
    let mut arg = [0u8; 128];
    match policy.first() {
        Some(0) if policy.len() >= 12 => {
            arg[..4].copy_from_slice(&BY_DESCRIPTOR.to_ne_bytes());
            arg[8..16].copy_from_slice(&policy[4..12]);
        }
        Some(2) if policy.len() >= 24 => {
            arg[..4].copy_from_slice(&BY_IDENTIFIER.to_ne_bytes());
            arg[8..24].copy_from_slice(&policy[8..24]);
        }
        _ => bail!("{} is encrypted under a policy that is not known here: {}", path.display(), hex::encode(policy)),
    }
    let file = open_bare(path)?;
    if unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_GET_ENCRYPTION_KEY_STATUS, arg.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("ask whether the key for {} is in", path.display()));
    }
    Ok(u32::from_ne_bytes(arg[64..68].try_into().expect("four bytes")) == PRESENT)
}

#[cfg(not(target_os = "android"))]
fn key_is_in(_path: &Path, _policy: &[u8]) -> Result<bool> {
    unreachable!("only the phone encrypts its folders")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn scratch(test: &str) -> PathBuf {
        let at = std::env::temp_dir().join(format!("skyward-archive-{test}-{}", std::process::id()));
        if at.exists() {
            fs::remove_dir_all(&at).unwrap();
        }
        fs::create_dir_all(&at).unwrap();
        at
    }

    fn fifo(path: &Path) {
        let c = cstr(path).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o640) }, 0);
    }

    /// A folder as the data partition might hold one: apps' folders, a file
    /// with two names, links, a pipe, and what is left out.
    fn tree(at: &Path) {
        fs::create_dir_all(at.join("data/com.example/files")).unwrap();
        fs::write(at.join("data/com.example/files/notes.db"), vec![7u8; 300_000]).unwrap();
        fs::set_permissions(at.join("data/com.example/files/notes.db"), fs::Permissions::from_mode(0o660)).unwrap();
        fs::set_permissions(at.join("data/com.example"), fs::Permissions::from_mode(0o751)).unwrap();
        fs::write(at.join("data/com.example/empty"), b"").unwrap();
        fs::hard_link(at.join("data/com.example/files/notes.db"), at.join("data/com.example/notes-link.db")).unwrap();
        symlink("/data/user/0", at.join("data/self")).unwrap();
        fifo(&at.join("data/com.example/pipe"));
        fs::create_dir_all(at.join("system_de/0/spblob")).unwrap();
        fs::write(at.join("system_de/0/spblob/secret"), b"bound to the secure world").unwrap();
        fs::write(at.join("system_de/0/settings.xml"), b"<settings/>").unwrap();
        fs::create_dir_all(at.join("media/0/DCIM")).unwrap();
        fs::write(at.join("media/0/DCIM/photo.jpg"), b"jpeg").unwrap();
    }

    fn skipped() -> Skipped {
        Skipped::new(&["media".into(), "system_de/*/spblob".into()])
    }

    #[test]
    fn a_folder_comes_back_as_it_was_archived() {
        let at = scratch("round");
        let (from, to) = (at.join("from"), at.join("to"));
        tree(&from);
        #[cfg(target_os = "android")]
        set_xattr(&from.join("data/com.example/empty"), "user.skyward", b"kept").unwrap();
        let (bytes, entries) = measure(&from, &skipped(), &AtomicBool::new(false)).unwrap();
        assert_eq!((bytes, entries), (300_000 + 11, 11), "what is left out is not counted, nor a second name");
        let mut archived = Vec::new();
        let mut told = 0;
        let unread = pack(&from, &skipped(), &mut archived, &AtomicBool::new(false), &mut |n| told = n).unwrap();
        assert_eq!(unread, [], "all of it read");
        assert_eq!(told, 300_000 + 11, "a file with two names is archived once");
        // What is there before goes, but for what is left out.
        fs::create_dir_all(to.join("data/com.removed/cache")).unwrap();
        fs::write(to.join("data/com.removed/cache/x"), b"x").unwrap();
        fs::create_dir_all(to.join("data/com.example")).unwrap();
        fs::write(to.join("data/com.example/stale"), b"old").unwrap();
        fs::create_dir_all(to.join("system_de/0/spblob")).unwrap();
        fs::write(to.join("system_de/0/spblob/current"), b"the secure world's own").unwrap();
        fs::create_dir_all(to.join("media/0")).unwrap();
        fs::write(to.join("media/0/kept.jpg"), b"jpeg").unwrap();
        let unpacked = unpack(archived.as_slice(), &to, &skipped(), Others::Removed, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(unpacked, Unpacked::default());
        assert_eq!(fs::read(to.join("data/com.example/files/notes.db")).unwrap(), vec![7u8; 300_000]);
        assert_eq!(fs::metadata(to.join("data/com.example/files/notes.db")).unwrap().mode() & 0o7777, 0o660);
        assert_eq!(fs::metadata(to.join("data/com.example")).unwrap().mode() & 0o7777, 0o751);
        let (a, b) = (fs::metadata(to.join("data/com.example/files/notes.db")).unwrap(), fs::metadata(to.join("data/com.example/notes-link.db")).unwrap());
        assert_eq!(a.ino(), b.ino(), "two names of one file stay so");
        assert_eq!(fs::read_link(to.join("data/self")).unwrap(), Path::new("/data/user/0"));
        assert!(fs::symlink_metadata(to.join("data/com.example/pipe")).unwrap().file_type().is_fifo());
        assert_eq!(fs::read(to.join("data/com.example/empty")).unwrap(), b"");
        assert_eq!(fs::read(to.join("system_de/0/settings.xml")).unwrap(), b"<settings/>");
        assert!(!to.join("data/com.removed").exists(), "an app's folder the backup does not hold goes");
        assert!(!to.join("data/com.example/stale").exists());
        assert_eq!(fs::read(to.join("system_de/0/spblob/current")).unwrap(), b"the secure world's own", "what is left out stays");
        assert!(!to.join("system_de/0/spblob/secret").exists(), "and none of the backup's goes in");
        assert!(to.join("media/0/kept.jpg").exists());
        for rel in ["data/com.example/files/notes.db", "data/com.example", "data/self"] {
            let (was, now) = (fs::symlink_metadata(from.join(rel)).unwrap(), fs::symlink_metadata(to.join(rel)).unwrap());
            assert_eq!((was.mtime(), was.mtime_nsec()), (now.mtime(), now.mtime_nsec()), "{rel} keeps its time");
        }
        #[cfg(target_os = "android")]
        for rel in ["data/com.example/files/notes.db", "data/com.example/empty", "data/com.example", "data/self", "data/com.example/pipe"] {
            let (was, now) = (from.join(rel), to.join(rel));
            let held = |p: &Path| beyond(p, &fs::symlink_metadata(p).unwrap()).unwrap();
            assert_eq!(held(&was), held(&now), "{rel} keeps its label and all else beyond its contents");
            assert!(held(&now).iter().any(|(k, _)| k == "SCHILY.xattr.security.selinux"), "{rel} has a label");
        }
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn measuring_and_packing_stop_when_asked() {
        let at = scratch("stop");
        tree(&at.join("from"));
        let stop = AtomicBool::new(true);
        let e = measure(&at.join("from"), &skipped(), &stop).unwrap_err();
        assert!(e.is::<Cancelled>(), "{e:#}");
        let e = pack(&at.join("from"), &skipped(), io::sink(), &stop, &mut |_| {}).unwrap_err();
        assert!(e.is::<Cancelled>(), "{e:#}");
        let partway = AtomicBool::new(false);
        let e = pack(&at.join("from"), &skipped(), io::sink(), &partway, &mut |n| partway.store(n > 0, Ordering::Relaxed)).unwrap_err();
        assert!(e.is::<Cancelled>(), "stopped in the middle of a file: {e:#}");
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn what_does_not_read_is_left_out_and_the_rest_is_archived() {
        let at = scratch("unread");
        let (from, to) = (at.join("from"), at.join("to"));
        fs::create_dir_all(from.join("app")).unwrap();
        fs::write(from.join("app/a-first.bin"), vec![1u8; 100_000]).unwrap();
        fs::write(from.join("app/gone.txt"), b"there").unwrap();
        fs::write(from.join("app/short.bin"), vec![9u8; 2_000_000]).unwrap();
        fs::hard_link(from.join("app/short.bin"), from.join("app/short-too.bin")).unwrap();
        fs::write(from.join("app/zz.txt"), b"after").unwrap();
        let whole = 100_000 + 5 + 2_000_000 + 5;
        assert_eq!(measure(&from, &Skipped::new(&[]), &AtomicBool::new(false)).unwrap(), (whole, 6));
        // The folder is listed with all five; one is gone by the time it is
        // opened, and one is cut short once its first bytes are read.
        let (gone, short) = (from.join("app/gone.txt"), from.join("app/short.bin"));
        let mut told = 0;
        let mut archived = Vec::new();
        let unread = pack(&from, &Skipped::new(&[]), &mut archived, &AtomicBool::new(false), &mut |n| {
            if gone.exists() {
                fs::remove_file(&gone).unwrap();
            }
            if n > 100_005 {
                OpenOptions::new().write(true).open(&short).unwrap().set_len(0).unwrap();
            }
            told = n;
        })
        .unwrap();
        let changed = |path: &str| Unread { path: path.into(), why: Why::Changed, said: None };
        assert_eq!(unread, [changed("app/gone.txt"), changed("app/short-too.bin"), changed("app/short.bin")], "a file's other name is left out with it");
        assert_eq!(told, whole, "what did not read is gone through all the same");
        // The phone since holds its own of what did not read, and more.
        fs::create_dir_all(to.join("app")).unwrap();
        fs::write(to.join("app/gone.txt"), b"the phone's own").unwrap();
        fs::write(to.join("app/short.bin"), b"the phone's own too").unwrap();
        fs::write(to.join("app/later.txt"), b"later").unwrap();
        let left = unread.clone();
        let leaving = Skipped::new(&[]).and(move |rel| among(&left, rel));
        unpack(archived.as_slice(), &to, &leaving, Others::Removed, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(fs::read(to.join("app/a-first.bin")).unwrap(), vec![1u8; 100_000]);
        assert_eq!(fs::read(to.join("app/zz.txt")).unwrap(), b"after", "what came after what did not read is whole");
        assert_eq!(fs::read(to.join("app/gone.txt")).unwrap(), b"the phone's own", "what did not read stays as the phone has it");
        assert_eq!(fs::read(to.join("app/short.bin")).unwrap(), b"the phone's own too");
        assert!(!to.join("app/short-too.bin").exists(), "and the part of a file that did read is not put back");
        assert!(!to.join("app/later.txt").exists(), "what the backup does not hold goes all the same");
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn why_an_entry_did_not_read_is_told_from_what_the_system_said() {
        let rel = Path::new("misc/x");
        let of = |e: io::Error| Unread::new(rel, &anyhow::Error::new(e).context("open it"));
        assert_eq!(of(io::Error::from(ErrorKind::NotFound)), Unread { path: "misc/x".into(), why: Why::Changed, said: None });
        assert_eq!(of(io::Error::from(ErrorKind::UnexpectedEof)).why, Why::Changed);
        let denied = of(io::Error::from(ErrorKind::PermissionDenied));
        assert_eq!(denied.why, Why::Failed);
        assert!(denied.said.as_deref().is_some_and(|said| said.starts_with("open it: ")), "{denied:?}");
        #[cfg(any(target_os = "android", target_os = "linux"))]
        assert_eq!(of(io::Error::from_raw_os_error(libc::ENOKEY)), Unread { path: "misc/x".into(), why: Why::NoKey, said: None });
        let other = Unread::new(rel, &anyhow::anyhow!("its attribute holds a NUL"));
        assert_eq!((other.why, other.said.as_deref()), (Why::Failed, Some("its attribute holds a NUL")));
    }

    #[test]
    fn what_is_inside_a_folder_that_did_not_read_did_not_either() {
        let unread = [Unread { path: "extm".into(), why: Why::NoKey, said: None }];
        assert!(among(&unread, Path::new("extm")));
        assert!(among(&unread, Path::new("extm/0/tmp")));
        assert!(!among(&unread, Path::new("extm2")));
        assert!(!among(&unread, Path::new("misc/extm")));
    }

    #[test]
    fn skipped_paths_match_name_by_name() {
        let s = Skipped::new(&["misc/vold".into(), "system_de/*/spblob".into()]);
        assert!(s.leaves(Path::new("misc/vold")));
        assert!(s.leaves(Path::new("system_de/999/spblob")));
        assert!(!s.leaves(Path::new("misc/vold2")));
        assert!(!s.leaves(Path::new("system_de/0")));
        assert!(s.leaves(Path::new("misc/vold/user_keys/ce")));
        assert!(!s.leaves(Path::new("misc/profiles")));
    }

    #[test]
    fn what_is_kept_inside_what_is_skipped_is_taken_with_the_way_to_it() {
        let s = Skipped::new(&["media".into(), "cache".into()]).but(&["media/*/Android".into(), "media/obb".into()]);
        for on_the_way in ["media", "media/0", "media/10"] {
            assert!(!s.leaves(Path::new(on_the_way)), "{on_the_way}");
        }
        for kept in ["media/0/Android", "media/0/Android/data/com.example/files/a", "media/obb", "media/obb/com.example"] {
            assert!(!s.leaves(Path::new(kept)), "{kept}");
        }
        for left in ["media/0/DCIM", "media/0/DCIM/photo.jpg", "media/0/Androids", "media/0/Skyward/backups", "cache", "cache/x"] {
            assert!(s.leaves(Path::new(left)), "{left}");
        }
        assert!(!s.leaves(Path::new("system")));
    }

    #[test]
    fn a_rule_of_the_callers_leaves_out_besides() {
        let s = Skipped::new(&["cache".into()]).and(|rel| rel.starts_with("system/users/10"));
        assert!(s.leaves(Path::new("system/users/10")));
        assert!(s.leaves(Path::new("system/users/10/settings.xml")));
        assert!(!s.leaves(Path::new("system/users/0/settings.xml")));
        assert!(s.leaves(Path::new("cache/x")));
    }

    /// Internal storage as two users keep it: their own files, and the
    /// apps' folders.
    fn storage(at: &Path) {
        fs::create_dir_all(at.join("media/0/DCIM")).unwrap();
        fs::write(at.join("media/0/DCIM/photo.jpg"), b"jpeg").unwrap();
        fs::create_dir_all(at.join("media/0/Android/data/com.example/files")).unwrap();
        fs::write(at.join("media/0/Android/data/com.example/files/export.txt"), b"exported").unwrap();
        fs::create_dir_all(at.join("media/0/Android/media/com.example")).unwrap();
        fs::write(at.join("media/0/Android/media/com.example/voice.m4a"), b"voice").unwrap();
        fs::create_dir_all(at.join("media/obb/com.example")).unwrap();
        fs::write(at.join("media/obb/com.example/main.obb"), b"obb").unwrap();
        fs::create_dir_all(at.join("system")).unwrap();
        fs::write(at.join("system/packages.list"), b"com.example 10123").unwrap();
    }

    #[test]
    fn what_is_kept_inside_what_is_skipped_comes_back_and_the_rest_there_stays() {
        let at = scratch("kept");
        let (from, to) = (at.join("from"), at.join("to"));
        storage(&from);
        let apps_folders = || Skipped::new(&["media".into()]).but(&["media/*/Android".into(), "media/obb".into()]);
        let (bytes, entries) = measure(&from, &apps_folders(), &AtomicBool::new(false)).unwrap();
        assert_eq!((bytes, entries), (8 + 5 + 3 + 17, 15), "the users' own files are not counted");
        let mut archived = Vec::new();
        pack(&from, &apps_folders(), &mut archived, &AtomicBool::new(false), &mut |_| {}).unwrap();
        // A phone since: newer photos, an app the backup does not hold,
        // and a file the app made after.
        fs::create_dir_all(to.join("media/0/DCIM")).unwrap();
        fs::write(to.join("media/0/DCIM/newer.jpg"), b"newer").unwrap();
        fs::create_dir_all(to.join("media/0/Android/data/com.later/files")).unwrap();
        fs::write(to.join("media/0/Android/data/com.later/files/x"), b"x").unwrap();
        fs::create_dir_all(to.join("media/0/Android/data/com.example/files")).unwrap();
        fs::write(to.join("media/0/Android/data/com.example/files/after.txt"), b"after").unwrap();
        let unpacked = unpack(archived.as_slice(), &to, &apps_folders(), Others::Removed, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(unpacked, Unpacked::default());
        assert_eq!(fs::read(to.join("media/0/Android/data/com.example/files/export.txt")).unwrap(), b"exported");
        assert_eq!(fs::read(to.join("media/0/Android/media/com.example/voice.m4a")).unwrap(), b"voice");
        assert_eq!(fs::read(to.join("media/obb/com.example/main.obb")).unwrap(), b"obb");
        assert!(!to.join("media/0/Android/data/com.later").exists(), "an app's folder the backup does not hold goes");
        assert!(!to.join("media/0/Android/data/com.example/files/after.txt").exists());
        assert_eq!(fs::read(to.join("media/0/DCIM/newer.jpg")).unwrap(), b"newer", "the users' own files stay");
        assert!(!to.join("media/0/DCIM/photo.jpg").exists(), "and none of the phone's then come in");
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn others_kept_stay_beside_what_the_archive_puts_back() {
        let at = scratch("beside");
        let (from, to) = (at.join("from"), at.join("to"));
        fs::create_dir_all(from.join("0/DCIM/Camera")).unwrap();
        fs::write(from.join("0/DCIM/Camera/IMG_0001.jpg"), b"as it was").unwrap();
        fs::write(from.join("0/notes.txt"), b"notes").unwrap();
        fs::create_dir_all(from.join("0/Skyward/backups/20261021-200110")).unwrap();
        fs::write(from.join("0/Skyward/backups/20261021-200110/media.tar.000"), b"itself").unwrap();
        let left_out = Skipped::new(&["*/Skyward/backups".into()]);
        let mut archived = Vec::new();
        pack(&from, &left_out, &mut archived, &AtomicBool::new(false), &mut |_| {}).unwrap();
        fs::create_dir_all(to.join("0/DCIM/Camera")).unwrap();
        fs::write(to.join("0/DCIM/Camera/IMG_0001.jpg"), b"edited since").unwrap();
        fs::write(to.join("0/DCIM/Camera/IMG_0002.jpg"), b"taken since").unwrap();
        fs::create_dir_all(to.join("0/Download")).unwrap();
        fs::write(to.join("0/Download/since.pdf"), b"pdf").unwrap();
        let unpacked = unpack(archived.as_slice(), &to, &left_out, Others::Kept, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(unpacked, Unpacked::default());
        assert_eq!(fs::read(to.join("0/DCIM/Camera/IMG_0001.jpg")).unwrap(), b"as it was", "a file of the same name is the backup's again");
        assert_eq!(fs::read(to.join("0/notes.txt")).unwrap(), b"notes");
        assert_eq!(fs::read(to.join("0/DCIM/Camera/IMG_0002.jpg")).unwrap(), b"taken since", "what the backup does not hold stays");
        assert_eq!(fs::read(to.join("0/Download/since.pdf")).unwrap(), b"pdf");
        assert!(!to.join("0/Skyward/backups").exists(), "a backup holds none of the backups");
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn what_a_rule_leaves_out_is_neither_put_back_nor_taken_away() {
        let at = scratch("rule");
        let (from, to) = (at.join("from"), at.join("to"));
        for user in ["0", "10"] {
            fs::create_dir_all(from.join("system/users").join(user)).unwrap();
            fs::write(from.join("system/users").join(format!("{user}.xml")), b"<user/>").unwrap();
            fs::write(from.join("system/users").join(user).join("settings.xml"), b"<settings/>").unwrap();
        }
        fs::write(from.join("system/users/userlist.xml"), b"<users/>").unwrap();
        let without_ten = || {
            Skipped::new(&[]).and(|rel| {
                let mut names = rel.components().skip(2).map(|c| c.as_os_str().to_string_lossy().into_owned());
                rel.starts_with("system/users") && names.next().is_some_and(|name| name == "10" || name.starts_with("10."))
            })
        };
        let mut archived = Vec::new();
        pack(&from, &Skipped::new(&[]), &mut archived, &AtomicBool::new(false), &mut |_| {}).unwrap();
        fs::create_dir_all(to.join("system/users")).unwrap();
        fs::write(to.join("system/users/10.xml.bak"), b"the phone's own").unwrap();
        fs::write(to.join("system/users/11.xml"), b"<user/>").unwrap();
        unpack(archived.as_slice(), &to, &without_ten(), Others::Removed, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(fs::read(to.join("system/users/0.xml")).unwrap(), b"<user/>");
        assert_eq!(fs::read(to.join("system/users/0/settings.xml")).unwrap(), b"<settings/>");
        assert_eq!(fs::read(to.join("system/users/userlist.xml")).unwrap(), b"<users/>");
        assert!(!to.join("system/users/10.xml").exists() && !to.join("system/users/10").exists(), "left out");
        assert_eq!(fs::read(to.join("system/users/10.xml.bak")).unwrap(), b"the phone's own", "and left alone");
        assert!(!to.join("system/users/11.xml").exists(), "what the backup does not hold goes all the same");
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn times_keep_their_nanoseconds() {
        assert_eq!(time("1792561872.000000123").unwrap(), (1_792_561_872, 123));
        assert_eq!(time("-5.5").unwrap(), (-5, 500_000_000));
        assert_eq!(time("86400").unwrap(), (86_400, 0));
    }
}
