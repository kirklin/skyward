//! Fetching one address to a file, saying how far it has come: what the
//! downloader module the recovery carries runs.
//!
//! It is given an address where it starts — the setting the owner typed on
//! its page, a word a terminal runs it with, or `link.txt` beside it — and
//! a folder to keep the file in, from its page, a second word, or the
//! shared storage. What it says goes to the page that ran it, and a file
//! left half-fetched is carried on from where it stopped rather than
//! fetched again.

use anyhow::{Context, Result};
use skyward_net::http::Servers;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What is read and written at a time.
const CHUNK: usize = 64 * 1024;

/// How often how far the download has come is said.
const EVERY: Duration = Duration::from_millis(400);

/// How long the network is given to come up before the first ask fails: the
/// recovery joins WLAN by itself, and the page may be opened before it has.
const WAIT_FOR_NETWORK: Duration = Duration::from_secs(30);

fn main() -> Result<()> {
    if let Err(why) = fetch() {
        // The page shows what a module prints, so a failure is said there
        // in the words of whoever refused it, not only in what the exit
        // says: what a module prints to its error is the page's to read.
        println!("Error: {why:#}");
        std::process::exit(1);
    }
    Ok(())
}

fn fetch() -> Result<()> {
    let mut words = std::env::args().skip(1);
    let word = words.next().filter(|word| !word.trim().is_empty());
    let setting = std::env::var("SKYWARD_URL").ok().filter(|link| !link.trim().is_empty());
    let link = word
        .or(setting)
        .or_else(|| {
            ["/sdcard/Skyward/link.txt", "link.txt"]
                .iter()
                .find_map(|at| fs::read_to_string(at).ok().map(|text| text.trim().to_string()))
                .filter(|link| !link.is_empty())
        })
        .context("no address: type one on the module's page, or put it in sdcard/Skyward/link.txt")?;
    // An address written without a scheme is taken as what a browser would
    // make of it, so that `example.com/file.zip` is not turned down.
    let link = match link.contains("://") {
        true => link,
        false => format!("https://{link}"),
    };
    let folder = words
        .next()
        .filter(|folder| !folder.trim().is_empty())
        .or_else(|| std::env::var("SKYWARD_FOLDER").ok().filter(|folder| !folder.trim().is_empty()))
        .unwrap_or_else(|| "/sdcard/Skyward/downloads".to_string());
    let into = PathBuf::from(&folder);
    fs::create_dir_all(&into).with_context(|| format!("make {}", into.display()))?;
    let named = named(&link);
    let path = into.join(&named);
    let part = partial(&path);
    let had = fs::metadata(&part).map_or(0, |meta| meta.len());
    println!("{link}");
    if had > 0 {
        println!("carrying on at {}", fmt_bytes(had));
    }
    // A page opened before the network came up would fail at the first
    // connect and say only what the kernel said of it: the route is waited
    // for, and said to be waited for, while the phone joins.
    if !wait_for_route(WAIT_FOR_NETWORK) {
        anyhow::bail!("the phone has no address on its network yet: join WLAN, then run it again");
    }
    let agent = skyward_net::http::agent(Servers::default());
    let mut asked = agent.get(&link);
    if had > 0 {
        asked = asked.header("Range", format!("bytes={had}-"));
    }
    let mut response = asked.call().with_context(|| format!("ask for {link}"))?;
    let code = response.status().as_u16();
    if code != 200 && code != 206 {
        anyhow::bail!("the server answered {code}");
    }
    let said: u64 = response.headers().get("content-length").and_then(|value| value.to_str().ok()).and_then(|text| text.parse().ok()).unwrap_or(0);
    let more = if code == 206 { said.saturating_sub(had) } else { said };
    let whole = if code == 206 { had + more } else { more };
    println!("{} to fetch, into {}", fmt_bytes(whole), path.display());
    let mut file = if had > 0 && code == 206 {
        fs::OpenOptions::new().append(true).open(&part).with_context(|| format!("open {}", part.display()))?
    } else {
        File::create(&part).with_context(|| format!("make {}", part.display()))?
    };
    let mut body = response.body_mut().with_config().limit(u64::MAX).reader();
    let (mut done, mut told) = (0u64, Instant::now());
    let mut buf = vec![0u8; CHUNK];
    loop {
        let read = body.read(&mut buf).with_context(|| format!("read {link}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buf[..read]).with_context(|| format!("write {}", part.display()))?;
        done += read as u64;
        if told.elapsed() >= EVERY {
            told = Instant::now();
            let got = had + done;
            match whole {
                0 => println!("{} fetched", fmt_bytes(got)),
                whole => println!("{} of {} ({}%)", fmt_bytes(got), fmt_bytes(whole), got * 100 / whole.max(1)),
            }
        }
    }
    file.flush().with_context(|| format!("write {}", part.display()))?;
    drop(file);
    fs::rename(&part, &path).with_context(|| format!("put {} in place", path.display()))?;
    println!("saved {} to {}", fmt_bytes(had + done), path.display());
    Ok(())
}

/// Wait until the phone has a way out to the network, saying so while it
/// has not, and giving `limit` for it to come up.
fn wait_for_route(limit: Duration) -> bool {
    let start = Instant::now();
    let mut said = Instant::now();
    loop {
        if default_route_in(&fs::read_to_string("/proc/net/route").unwrap_or_default()) {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        if said.elapsed() >= Duration::from_secs(3) {
            println!("waiting for the network");
            said = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// Whether the routes in `table` hold one to the whole of the network: a
/// destination of zero, as the kernel writes it.
fn default_route_in(table: &str) -> bool {
    table.lines().skip(1).any(|line| {
        let mut words = line.split_whitespace();
        words.next();
        words.next() == Some("00000000")
    })
}

/// A count of bytes in the words a person reads.
fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

/// The name the address ends with, which is what the file is called.
fn named(link: &str) -> String {
    let path = link.split(['?', '#']).next().unwrap_or(link);
    // A address that ends in a slash names a place, not a file: what is
    // fetched there is given a name of its own.
    let name = path.rsplit('/').next().unwrap_or_default();
    let name = name.rsplit('\\').next().unwrap_or(name);
    match name.is_empty() || name == "." || name == ".." {
        true => "download.bin".to_string(),
        false => name.to_string(),
    }
}

/// Where the file is kept until it is whole.
fn partial(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_taken_from_the_end_of_the_address() {
        assert_eq!(named("https://example.com/a/b/file.zip"), "file.zip");
        assert_eq!(named("https://example.com/a/file.zip?x=1#y"), "file.zip");
        assert_eq!(named("https://example.com/"), "download.bin");
        assert_eq!(named("https://example.com"), "example.com");
        assert_eq!(named("https://example.com/folder/.."), "download.bin");
    }

    #[test]
    fn a_part_is_the_name_with_a_suffix_beside_it() {
        assert_eq!(partial(Path::new("/sdcard/a.zip")), PathBuf::from("/sdcard/a.zip.part"));
    }

    #[test]
    fn bytes_are_said_in_units_a_person_reads() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(2048), "2.0 KiB");
        assert_eq!(fmt_bytes(3 * 1024 * 1024), "3.0 MiB");
    }

    #[test]
    fn a_way_out_is_the_route_to_the_whole_network() {
        let there = "Iface\tDestination\tGateway\nwlan0\t00000000\t0101A8C0\nwlan0\t0001A8C0\t00000000\n";
        assert!(default_route_in(there));
        let gone = "Iface\tDestination\tGateway\nwlan0\t0001A8C0\t00000000\n";
        assert!(!default_route_in(gone), "a route to the network's own address is not a way out");
        assert!(!default_route_in(""), "no table says nothing");
    }
}
