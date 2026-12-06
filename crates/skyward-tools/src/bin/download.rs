//! Fetching one address to a file, saying how far it has come: what the
//! downloader module the recovery carries runs.
//!
//! It is given an address where it starts, in `link.txt` beside it, or as
//! the first word a terminal runs it with, and a folder to keep the file in
//! as the second: the shared storage by default. What it says goes to the
//! page that ran it, and the file is asked for from where an earlier run
//! left it.

use anyhow::{Context, Result};
use skyward_net::http::Servers;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What is read and written at a time.
const CHUNK: usize = 64 * 1024;

/// How often how far the download has come is said.
const EVERY: Duration = Duration::from_millis(500);

fn main() -> Result<()> {
    let mut words = std::env::args().skip(1);
    let link = match words.next() {
        Some(word) => word,
        // The module's own folder is in the image and cannot be written to,
        // so the link the owner wants fetched is read from the shared
        // storage, where they can edit it with the file manager.
        None => ["/sdcard/Skyward/link.txt", "link.txt"]
            .iter()
            .find_map(|at| fs::read_to_string(at).ok().map(|text| text.trim().to_string()))
            .context("no link: put the address in sdcard/Skyward/link.txt")?,
    };
    if link.is_empty() {
        anyhow::bail!("no address: put one in link.txt, or give one to run it with");
    }
    let folder = words.next().unwrap_or_else(|| "/sdcard/Skyward/downloads".to_string());
    let into = PathBuf::from(&folder);
    fs::create_dir_all(&into).with_context(|| format!("make {}", into.display()))?;
    let named = named(&link);
    let path = into.join(&named);
    let part = partial(&path);
    // Where an earlier run stopped is asked for again rather than fetched
    // whole: the server says whether it can carry on.
    let had = fs::metadata(&part).map_or(0, |meta| meta.len());
    println!("{link}");
    let agent = skyward_net::http::agent(Servers::default());
    let mut asked = agent.get(&link);
    if had > 0 {
        asked = asked.header("Range", format!("bytes={had}-"));
        println!("carrying on at {had} bytes");
    }
    let mut response = asked.call().with_context(|| format!("ask for {link}"))?;
    let code = response.status().as_u16();
    if code != 200 && code != 206 {
        anyhow::bail!("the server answered {code}");
    }
    let said: u64 = response.headers().get("content-length").and_then(|value| value.to_str().ok()).and_then(|text| text.parse().ok()).unwrap_or(0);
    let more = if code == 206 { said.saturating_sub(had) } else { said };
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
            match more {
                0 => println!("{} bytes", had + done),
                more => println!("{} of {} ({}%)", had + done, had + more, (had + done) * 100 / (had + more).max(1)),
            }
        }
    }
    drop(file);
    fs::rename(&part, &path).with_context(|| format!("put {} in place", path.display()))?;
    println!("saved to {}", path.display());
    Ok(())
}

/// The name the address ends with, which is what the file is called.
fn named(link: &str) -> String {
    let path = link.split(['?', '#']).next().unwrap_or(link);
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    match name.is_empty() {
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
