//! Downloading a package whole: from where an earlier download of it
//! stopped, over connections that may drop, and checked against the digest
//! its server gave before it takes its own name.

use anyhow::{anyhow, bail, ensure, Context, Result};
use md5::{Digest, Md5};
use sha2::Sha256;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// How much is read and written at a time.
const CHUNK: usize = 1 << 20;

/// The digest a package's server gives of it, in hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sum {
    Md5(String),
    Sha256(String),
}

/// Where a package is downloaded to until it is whole and checked.
pub fn partial(path: &Path) -> PathBuf {
    let mut name = path.file_name().expect("a package has a name").to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

/// How far a download has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// What an earlier download left is read for its digest, before the
    /// rest is added to it.
    Checking { done: u64, total: u64 },
    Downloading { done: u64, total: u64 },
}

/// Why a download did not end with the package whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The folder has too little room for what is left of it.
    NoRoom { needed: u64, free: u64 },
    /// What was downloaded was not the package its server described, and
    /// is gone.
    Damaged,
    /// The server now offers another system than the one downloaded.
    Changed,
    /// The connection kept failing, or anything else: why.
    Other(String),
}

/// The server turned the download down: what a signed address that has
/// run out gets, or one it no longer serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused(pub u16);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the server answered {}", self.0)
    }
}

impl std::error::Error for Refused {}

/// The server could not be asked, or what it sent stopped before its end,
/// while this was done: what a network that reaches nothing leads to, and
/// a server that is down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreached(pub &'static str);

impl std::fmt::Display for Unreached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Unreached {}

/// What answered in the server's name did not describe the package: a
/// network that wants a login first, or a router that reaches nothing,
/// answers with a page of its own. What was downloaded before is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misdescribed {
    /// It gave no length.
    NoLength,
    /// It gave another length than the package has.
    Length { said: u64, has: u64 },
    /// Taken at its word, what was downloaded before would be thrown away,
    /// and nothing says the word is the server's own: it came over plain
    /// HTTP, and the package's length is not known to hold it against.
    Unvouched,
}

impl std::fmt::Display for Misdescribed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Misdescribed::NoLength => f.write_str("the server does not say how long the package is"),
            Misdescribed::Length { said, has } => write!(f, "the server says the package is {said} bytes long, and it is {has}"),
            Misdescribed::Unvouched => f.write_str("an answer over plain HTTP would have what was downloaded before thrown away"),
        }
    }
}

impl std::error::Error for Misdescribed {}

/// Whether a try that failed with `e` failed on the way to the server:
/// the server was not reached, turned the download down, or did not
/// describe the package. A network that does not reach the internet
/// explains each of these.
pub fn on_the_way(e: &anyhow::Error) -> bool {
    e.is::<Unreached>() || e.is::<Refused>() || e.is::<Misdescribed>()
}

/// How many tries in a row may fail with nothing more downloaded, on a
/// network that reaches the internet, before a download gives up.
pub const TRIES: u32 = 5;

/// What a try that failed leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// The network joined does not reach the internet: the download waits
    /// for it to, trying again for as long as that takes.
    Wait,
    Retry,
    GiveUp,
}

/// The tries of one download that failed in a row.
#[derive(Debug, Default)]
pub struct Tries {
    failed: u32,
}

impl Tries {
    /// What the try that just failed leads to: `gained` says whether it
    /// downloaded anything more, and `offline` that it failed on the way to
    /// the server over a network found not to reach the internet. Tries
    /// that failed for the network are not counted, and those before them
    /// are forgotten.
    pub fn failed(&mut self, gained: bool, offline: bool) -> Next {
        if offline {
            self.failed = 0;
            return Next::Wait;
        }
        self.failed = if gained { 1 } else { self.failed + 1 };
        if self.failed >= TRIES { Next::GiveUp } else { Next::Retry }
    }
}

/// The whole package does not have the digest its server gave; what was
/// downloaded of it is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damaged;

impl std::fmt::Display for Damaged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the package downloaded does not have the digest its server gave")
    }
}

impl std::error::Error for Damaged {}

/// The folder has too little room for what is left to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoRoom {
    pub needed: u64,
    pub free: u64,
}

impl std::fmt::Display for NoRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes more are needed, and {} are free", self.needed, self.free)
    }
}

impl std::error::Error for NoRoom {}

/// The digest, by `D`, of what `file` holds, read from its start.
fn hash_of<D: Digest>(file: &mut File, total: u64, stop: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<D> {
    let mut hash = D::new();
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            bail!(crate::Stopped);
        }
        let n = file.read(&mut buf).context("read what was downloaded before")?;
        if n == 0 {
            return Ok(hash);
        }
        hash.update(&buf[..n]);
        done += n as u64;
        progress(Progress::Checking { done, total });
    }
}

/// Download `url` to `path`, carrying on from what an earlier download
/// left, and give it its name once it has the digest `sum`. A part as long
/// as the package is only checked; a server that will not send from the
/// middle sends it all again. `length` is how many bytes the package has,
/// where that is known: what describes another is not the package's
/// server, and is not downloaded from.
pub fn fetch(agent: &ureq::Agent, url: &str, path: &Path, sum: &Sum, length: Option<u64>, stop: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    match sum {
        Sum::Md5(hex) => fetch_as::<Md5>(agent, url, path, hex, length, stop, progress),
        Sum::Sha256(hex) => fetch_as::<Sha256>(agent, url, path, hex, length, stop, progress),
    }
}

/// [`fetch`], with the digest by `D` in hex.
fn fetch_as<D: Digest>(
    agent: &ureq::Agent,
    url: &str,
    path: &Path,
    sum: &str,
    length: Option<u64>,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let part = partial(path);
    let dir = path.parent().context("a package's path is in a folder")?;
    fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    let head = agent.head(url).call().context(Unreached("ask the server about the package"))?;
    match head.status().as_u16() {
        200 => {}
        status => bail!(Refused(status)),
    }
    let total = content_length(head.headers()).ok_or(Misdescribed::NoLength)?;
    if let Some(has) = length
        && total != has
    {
        bail!(Misdescribed::Length { said: total, has });
    }
    // Over plain HTTP the network between may answer in the server's
    // stead. An answer that has what was downloaded before thrown away is
    // taken at its word where it is the server's own for sure: it gave the
    // length the package is known to have, or came over HTTPS.
    let vouched = length.is_some() || url.starts_with("https://");
    let mut file = OpenOptions::new().create(true).read(true).append(true).open(&part).with_context(|| format!("open {}", part.display()))?;
    let mut have = file.metadata().with_context(|| format!("read {}", part.display()))?.len();
    if have > total {
        ensure!(vouched, Misdescribed::Unvouched);
        file.set_len(0).with_context(|| format!("empty {}", part.display()))?;
        have = 0;
    }
    let room = skyward_block::mount::space(dir).with_context(|| format!("read the free space of {}", dir.display()))?.available;
    if total - have > room {
        bail!(NoRoom { needed: total - have, free: room });
    }
    let mut hash = hash_of::<D>(&mut file, have, stop, progress)?;
    if have < total {
        let mut asked = agent.get(url);
        if have > 0 {
            asked = asked.header("Range", format!("bytes={have}-"));
        }
        let mut response = asked.call().context(Unreached("start the download"))?;
        let from = match response.status().as_u16() {
            206 if have > 0 => have,
            200 => 0,
            status => bail!(Refused(status)),
        };
        // What comes is the package from there on only where it is as
        // long as the rest of it.
        if let Some(said) = content_length(response.headers())
            && from + said != total
        {
            bail!(Misdescribed::Length { said: from + said, has: total });
        }
        if from < have {
            ensure!(vouched, Misdescribed::Unvouched);
            file.set_len(0).with_context(|| format!("empty {}", part.display()))?;
            have = 0;
            hash = D::new();
        }
        let mut body = response.body_mut().with_config().limit(u64::MAX).reader();
        let mut buf = vec![0u8; CHUNK];
        let mut done = have;
        progress(Progress::Downloading { done, total });
        while done < total {
            if stop.load(Ordering::Relaxed) {
                bail!(crate::Stopped);
            }
            let n = body.read(&mut buf).context(Unreached("download the package"))?;
            if n == 0 {
                return Err(anyhow!("the server stopped sending at {done} of {total} bytes").context(Unreached("download the package")));
            }
            let n = n.min((total - done) as usize);
            file.write_all(&buf[..n]).with_context(|| format!("write {}", part.display()))?;
            hash.update(&buf[..n]);
            done += n as u64;
            progress(Progress::Downloading { done, total });
        }
        file.sync_all().with_context(|| format!("write {} through", part.display()))?;
    }
    if hex::encode(hash.finalize()) != sum.to_lowercase() {
        drop(file);
        fs::remove_file(&part).with_context(|| format!("delete {}", part.display()))?;
        bail!(Damaged);
    }
    fs::rename(&part, path).with_context(|| format!("name {} {}", part.display(), path.display()))
}

/// The length a response says its body has.
pub(crate) fn content_length(headers: &ureq::http::HeaderMap) -> Option<u64> {
    headers.get(ureq::http::header::CONTENT_LENGTH)?.to_str().ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::{Arc, Mutex};
    use std::thread;

    /// A server on the loopback that hands `body` out, from the middle
    /// where asked to, one request to a connection. The first GET stops
    /// `cut` bytes into what it sends, where that is given, as a connection
    /// lost does. Returns the address it serves at, and where each GET
    /// asked to be sent from.
    fn serving(body: Vec<u8>, cut: Option<usize>) -> (String, Arc<Mutex<Vec<usize>>>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = format!("http://{}/a.zip", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        thread::spawn(move || {
            let mut cut = cut;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = Vec::new();
                let mut chunk = [0u8; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    let n = stream.read(&mut chunk).unwrap();
                    assert!(n > 0, "a request ends with an empty line");
                    request.extend_from_slice(&chunk[..n]);
                }
                let mut headers = [httparse::EMPTY_HEADER; 32];
                let mut parsed = httparse::Request::new(&mut headers);
                parsed.parse(&request).unwrap();
                if parsed.method == Some("HEAD") {
                    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
                    continue;
                }
                let from = match parsed.headers.iter().find(|h| h.name.eq_ignore_ascii_case("range")) {
                    Some(range) => std::str::from_utf8(range.value).unwrap().strip_prefix("bytes=").unwrap().strip_suffix('-').unwrap().parse().unwrap(),
                    None => 0,
                };
                seen.lock().unwrap().push(from);
                let rest = &body[from..];
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len()).as_bytes()).unwrap();
                // The other end may have gone by the time the last of it is
                // sent.
                let _ = stream.write_all(&rest[..cut.take().unwrap_or(rest.len())]);
            }
        });
        (url, asked)
    }

    /// A folder of its own for the test `name`, and a package's path in it.
    fn package(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("skyward-net-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.zip");
        (dir, path)
    }

    fn agent() -> ureq::Agent {
        crate::http::agent(Arc::new(Mutex::new(Vec::new())))
    }

    #[test]
    fn a_download_cut_short_goes_on_from_where_it_stopped() {
        let body: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let sum = Sum::Sha256(hex::encode(Sha256::digest(&body)));
        let (url, asked) = serving(body.clone(), Some(1_500_000));
        let (dir, path) = package("cut");
        let stop = AtomicBool::new(false);
        let e = fetch(&agent(), &url, &path, &sum, Some(body.len() as u64), &stop, &mut |_| {}).unwrap_err();
        assert!(e.is::<Unreached>() && on_the_way(&e), "{e:#}");
        let had = fs::metadata(partial(&path)).unwrap().len() as usize;
        assert!(had > 0 && had <= 1_500_000, "what came before the connection was lost is kept: {had}");
        let mut seen = Vec::new();
        fetch(&agent(), &url, &path, &sum, Some(body.len() as u64), &stop, &mut |p| seen.push(p)).unwrap();
        assert_eq!(*asked.lock().unwrap(), [0, had], "the rest is asked for, and no more");
        assert!(seen.contains(&Progress::Checking { done: had as u64, total: had as u64 }), "what was kept is read for its digest");
        assert_eq!(seen.last(), Some(&Progress::Downloading { done: 3_000_000, total: 3_000_000 }));
        assert!(fs::read(&path).unwrap() == body, "the package is whole under its own name");
        assert!(!partial(&path).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_does_not_describe_the_package_leaves_what_was_downloaded() {
        // What a router that reaches nothing answers every address with.
        let (url, asked) = serving(b"<html>no internet</html>".to_vec(), None);
        let (dir, path) = package("misdescribed");
        fs::write(partial(&path), vec![7u8; 1000]).unwrap();
        let sum = Sum::Md5("0123456789abcdef0123456789abcdef".into());
        let stop = AtomicBool::new(false);
        let e = fetch(&agent(), &url, &path, &sum, Some(3000), &stop, &mut |_| {}).unwrap_err();
        assert_eq!(e.downcast_ref(), Some(&Misdescribed::Length { said: 24, has: 3000 }));
        let e = fetch(&agent(), &url, &path, &sum, None, &stop, &mut |_| {}).unwrap_err();
        assert_eq!(e.downcast_ref(), Some(&Misdescribed::Unvouched), "over plain HTTP, with no length to hold the answer against");
        assert!(on_the_way(&e));
        assert_eq!(fs::read(partial(&path)).unwrap(), vec![7u8; 1000]);
        assert!(asked.lock().unwrap().is_empty(), "nothing is downloaded from it");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_network_that_reaches_nothing_is_waited_for_and_a_server_that_fails_is_given_up_on() {
        let mut tries = Tries::default();
        for _ in 0..100 {
            assert_eq!(tries.failed(false, true), Next::Wait);
        }
        for _ in 1..TRIES {
            assert_eq!(tries.failed(false, false), Next::Retry);
        }
        assert_eq!(tries.failed(true, false), Next::Retry, "a try that downloaded more starts the count again");
        for _ in 2..TRIES {
            assert_eq!(tries.failed(false, false), Next::Retry);
        }
        assert_eq!(tries.failed(false, true), Next::Wait, "as does a network that stopped reaching the internet");
        for _ in 1..TRIES {
            assert_eq!(tries.failed(false, false), Next::Retry);
        }
        assert_eq!(tries.failed(false, false), Next::GiveUp);
        assert!(on_the_way(&anyhow!(Refused(404))));
        assert!(!on_the_way(&anyhow!(Damaged)) && !on_the_way(&anyhow!(NoRoom { needed: 2, free: 1 })) && !on_the_way(&anyhow!(crate::Stopped)));
    }

    #[test]
    fn a_part_is_named_after_its_package() {
        assert_eq!(partial(Path::new("/sdcard/downloaded_rom/a.zip")), Path::new("/sdcard/downloaded_rom/a.zip.part"));
    }

    #[test]
    fn what_is_there_is_read_for_its_digest() {
        let dir = std::env::temp_dir().join(format!("skyward-net-hash-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.part");
        fs::write(&path, vec![7u8; CHUNK + 5]).unwrap();
        let mut seen = Vec::new();
        let hash = hash_of::<Md5>(&mut File::open(&path).unwrap(), (CHUNK + 5) as u64, &AtomicBool::new(false), &mut |p| seen.push(p)).unwrap();
        assert_eq!(hash.finalize(), Md5::digest(vec![7u8; CHUNK + 5]));
        assert_eq!(seen.last(), Some(&Progress::Checking { done: (CHUNK + 5) as u64, total: (CHUNK + 5) as u64 }));
        let hash = hash_of::<Sha256>(&mut File::open(&path).unwrap(), (CHUNK + 5) as u64, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert_eq!(hash.finalize(), Sha256::digest(vec![7u8; CHUNK + 5]));
        let stopped = hash_of::<Md5>(&mut File::open(&path).unwrap(), 1, &AtomicBool::new(true), &mut |_| {});
        assert!(stopped.unwrap_err().is::<crate::Stopped>());
        fs::remove_dir_all(&dir).unwrap();
    }
}
