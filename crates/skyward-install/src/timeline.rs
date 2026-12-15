//! A timeline of an install, kept where it outlasts the recovery: how many
//! of the package's bytes had come and how long reads waited for them, how
//! much the storage had written, and how fast each CPU cluster ran, every
//! two seconds from when installing begins, once it is agreed to, to when
//! it ends. It
//! is written as JSON, for a person or a program to read after, and says
//! where the time went: on the cable, in the storage, or in the CPUs.

use crate::fuse::{Fetched, FetchedNow};
use anyhow::{Context, Result};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The file's name, in the first of [`PLACES`] that takes it.
pub const FILE: &str = "install-timeline.json";

/// Where the timeline is kept: the cache partition's recovery folder, where
/// Android's own recovery keeps its logs, on a phone that has one; otherwise
/// Skyward's folder in /metadata, where its settings are.
const PLACES: [&str; 2] = ["/cache/recovery", "/metadata/skyward"];

/// How often a sample is taken.
const EVERY: Duration = Duration::from_secs(2);

/// The most samples kept: an hour of them. A longer install keeps every
/// other one from then on, so the file stays small.
const MOST_SAMPLES: usize = 1800;

/// One moment of the install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sample {
    /// Since installing began, in milliseconds.
    pub t_ms: u64,
    pub fetched_bytes: u64,
    pub fetched_blocks: u64,
    /// How long reads of the package waited for its blocks, all told.
    pub fetch_wait_ms: u64,
    /// Blocks brought ahead of the reads and then not read.
    pub dropped_blocks: u64,
    pub dropped_bytes: u64,
    /// How long blocks took to come in between reads, while the package's
    /// reader worked: the cable's time that reads did not wait for.
    pub brought_ms: u64,
    /// The filesystem's requests so far, and how long it waited for them:
    /// the time the package's reader spent on what it was given.
    pub requests: u64,
    pub idle_ms: u64,
    /// The threads of the program that installs, where one is watched.
    pub threads: Vec<Thread>,
    /// What the phone's storage has written since the install began.
    pub disk_written_bytes: u64,
    /// Each CPU cluster's frequency, in kHz, by its policy.
    pub cpu_khz: Vec<(String, u64)>,
}

/// One thread of the program that installs, at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Thread {
    pub tid: u32,
    pub name: String,
    /// The CPU time it has had so far, in milliseconds.
    pub cpu_ms: u64,
    /// The core it ran on last.
    pub cpu: u32,
}

/// The whole timeline, as the file holds it.
#[derive(Debug, Serialize)]
struct Timeline<'a> {
    version: u32,
    started_unix_ms: u64,
    /// Where the package came from: `computer`, `file` or `asked`.
    origin: &'a str,
    package_bytes: u64,
    /// What was done to the CPUs for the install.
    cpu_boost: &'a [String],
    /// How the package came over the cable: whether adb's
    /// acknowledgements were delayed.
    link: &'a [String],
    outcome: &'a str,
    total_ms: u64,
    fetched_bytes: u64,
    fetch_wait_ms: u64,
    dropped_bytes: u64,
    brought_ms: u64,
    disk_written_bytes: u64,
    /// The package's bytes per second over the whole install, in MB/s.
    fetched_mb_per_s: f64,
    samples: &'a [Sample],
}

/// Samples taken on a thread of their own until the install ends.
pub struct Recorder {
    started: Instant,
    started_unix_ms: u64,
    origin: String,
    package_bytes: u64,
    cpu_boost: Vec<String>,
    link: Vec<String>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Vec<Sample>>,
    /// The program whose threads are sampled; 0 for none.
    program: Arc<AtomicU32>,
}

impl Recorder {
    /// Sample the threads of process `pid` too, from now on: the program
    /// that installs, where the work is split between the threads.
    pub fn watch(&self, pid: u32) {
        self.program.store(pid, Ordering::Relaxed);
    }

    /// Begin sampling an install of a package of `package_bytes` from
    /// `origin`, whose blocks `fetched` counts; what it counted before, as
    /// the package was looked at, is left out.
    pub fn start(fetched: Fetched, package_bytes: u64, origin: &str, cpu_boost: Vec<String>, link: Vec<String>) -> Result<Recorder> {
        let started = Instant::now();
        let before = fetched.now();
        let started_unix_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let program = Arc::new(AtomicU32::new(0));
        let watched = program.clone();
        let written_before = disk_written_now();
        let thread = thread::Builder::new()
            .name("install-timeline".into())
            .spawn(move || {
                let mut samples = Vec::new();
                let mut next = Instant::now();
                loop {
                    let ended = stopping.load(Ordering::Relaxed);
                    if ended || Instant::now() >= next {
                        let written = disk_written_now().saturating_sub(written_before);
                        let mut taken = sample(started.elapsed(), fetched.since(before), written, skyward_sys::cpu::frequencies());
                        taken.threads = threads_of(watched.load(Ordering::Relaxed));
                        keep(&mut samples, taken);
                        next += EVERY;
                    }
                    if ended {
                        return samples;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            })
            .context("start the install's timeline")?;
        Ok(Recorder { started, started_unix_ms, origin: origin.to_string(), package_bytes, cpu_boost, link, stop, thread, program })
    }

    /// Stop sampling as the install comes to `outcome`, and keep the
    /// timeline: where it was written, and a line that sums it up.
    pub fn finish(self, outcome: &str) -> Result<(PathBuf, String)> {
        self.stop.store(true, Ordering::Relaxed);
        let samples = self.thread.join().unwrap_or_default();
        let total_ms = self.started.elapsed().as_millis() as u64;
        let last = samples.last().cloned();
        let (fetched_bytes, fetch_wait_ms, dropped_bytes, brought_ms, disk_written_bytes) =
            last.map_or((0, 0, 0, 0, 0), |s| (s.fetched_bytes, s.fetch_wait_ms, s.dropped_bytes, s.brought_ms, s.disk_written_bytes));
        let timeline = Timeline {
            version: 1,
            started_unix_ms: self.started_unix_ms,
            origin: &self.origin,
            package_bytes: self.package_bytes,
            cpu_boost: &self.cpu_boost,
            link: &self.link,
            outcome,
            total_ms,
            fetched_bytes,
            fetch_wait_ms,
            dropped_bytes,
            brought_ms,
            disk_written_bytes,
            fetched_mb_per_s: mb_per_s(fetched_bytes, total_ms),
            samples: &samples,
        };
        let json = serde_json::to_string_pretty(&timeline).context("write the timeline as JSON")?;
        let path = keep_file(&PLACES.map(Path::new), &json)?;
        Ok((path, summary(&timeline)))
    }
}

/// A sample `at` that long into the install.
fn sample(at: Duration, fetched: FetchedNow, disk_written_bytes: u64, cpu_khz: Vec<(String, u64)>) -> Sample {
    Sample {
        t_ms: at.as_millis() as u64,
        fetched_bytes: fetched.bytes,
        fetched_blocks: fetched.blocks,
        fetch_wait_ms: fetched.waited_ms,
        dropped_blocks: fetched.dropped_blocks,
        dropped_bytes: fetched.dropped_bytes,
        brought_ms: fetched.brought_ms,
        requests: fetched.requests,
        idle_ms: fetched.idle_ms,
        threads: Vec::new(),
        disk_written_bytes,
        cpu_khz,
    }
}

/// Keep `sample`, thinning the samples out once there are too many.
fn keep(samples: &mut Vec<Sample>, sample: Sample) {
    if samples.len() >= MOST_SAMPLES {
        let mut k = 0;
        samples.retain(|_| {
            k += 1;
            k % 2 == 1
        });
    }
    samples.push(sample);
}

fn mb_per_s(bytes: u64, ms: u64) -> f64 {
    if ms == 0 {
        return 0.0;
    }
    (bytes as f64 / 1e6) / (ms as f64 / 1e3)
}

/// One line for the kernel log.
fn summary(t: &Timeline) -> String {
    format!(
        "{} MB of the package in {:.1} s ({:.2} MB/s), reads waited {:.1} s for it and {:.1} s more of it came in between reads, {:.1} MB brought ahead went unread, the storage wrote {} MB",
        t.fetched_bytes / 1_000_000,
        t.total_ms as f64 / 1e3,
        t.fetched_mb_per_s,
        t.fetch_wait_ms as f64 / 1e3,
        t.brought_ms as f64 / 1e3,
        t.dropped_bytes as f64 / 1e6,
        t.disk_written_bytes / 1_000_000
    )
}

/// The threads of process `pid` now; none for 0, or once it has ended.
fn threads_of(pid: u32) -> Vec<Thread> {
    if pid == 0 {
        return Vec::new();
    }
    // The kernel counts CPU time in ticks, 100 a second on Android.
    let tick_ms = match unsafe { libc::sysconf(libc::_SC_CLK_TCK) } {
        t if t > 0 => 1000 / t as u64,
        _ => 10,
    };
    let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
    let mut threads: Vec<Thread> = tasks
        .filter_map(|t| {
            let t = t.ok()?;
            let tid = t.file_name().to_str()?.parse().ok()?;
            thread_from(tid, &fs::read_to_string(t.path().join("stat")).ok()?, tick_ms)
        })
        .collect();
    threads.sort_by_key(|t| t.tid);
    threads
}

/// A thread from its line in /proc: its name in brackets, which may hold
/// anything, then its fields, the user and system time the 14th and 15th,
/// the core it ran on last the 39th.
fn thread_from(tid: u32, stat: &str, tick_ms: u64) -> Option<Thread> {
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let name = stat.get(open + 1..close)?.to_string();
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    // The fields after the name start at the third.
    let field = |n: usize| -> Option<u64> { fields.get(n - 3)?.parse().ok() };
    Some(Thread { tid, name, cpu_ms: (field(14)? + field(15)?) * tick_ms, cpu: u32::try_from(field(39)?).ok()? })
}

/// What the phone's storage has written since it started, in bytes.
fn disk_written_now() -> u64 {
    fs::read_to_string("/proc/diskstats").map_or(0, |s| disk_written(&s))
}

/// The bytes written to whole disks, as /proc/diskstats counts them in
/// sectors of 512 bytes: UFS and SCSI disks (`sda`), and eMMC and SD cards
/// (`mmcblk0`), but not their partitions, nor device-mapper or loop
/// devices over them, which would count the same writes again.
fn disk_written(diskstats: &str) -> u64 {
    diskstats
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let name = *fields.get(2)?;
            let sectors: u64 = fields.get(9)?.parse().ok()?;
            whole_disk(name).then_some(sectors * 512)
        })
        .sum()
}

fn whole_disk(name: &str) -> bool {
    if let Some(rest) = name.strip_prefix("sd") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_lowercase());
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

/// Write `json` as [`FILE`] in the first of `places` that is a folder and
/// takes it, whole or not at all: a new file goes in beside the old one and
/// takes its name.
fn keep_file(places: &[&Path], json: &str) -> Result<PathBuf> {
    let mut why = Vec::new();
    for place in places {
        if !place.is_dir() {
            why.push(format!("{} is no folder", place.display()));
            continue;
        }
        let path = place.join(FILE);
        let new = place.join(format!("{FILE}.new"));
        match fs::write(&new, json).and_then(|()| fs::rename(&new, &path)) {
            Ok(()) => return Ok(path),
            Err(e) => {
                let _ = fs::remove_file(&new);
                why.push(format!("{}: {e}", path.display()));
            }
        }
    }
    anyhow::bail!("keep the install's timeline: {}", why.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISKSTATS: &str = "\
   8       0 sda 1000 0 80000 500 2000 0 160000 900 0 1200 1400 0 0 0 0
   8       1 sda1 10 0 800 5 20 0 1600 9 0 12 14 0 0 0 0
   8      16 sdb 1 0 8 1 3 0 24 1 0 1 1 0 0 0 0
 179       0 mmcblk0 5 0 40 2 7 0 56 3 0 4 5 0 0 0 0
 179       1 mmcblk0p1 5 0 40 2 7 0 56 3 0 4 5 0 0 0 0
 253       0 dm-0 9 0 72 1 999 0 99999 1 0 1 1 0 0 0 0
   7       0 loop0 9 0 72 1 999 0 99999 1 0 1 1 0 0 0 0
";

    #[test]
    fn only_whole_disks_count_so_no_write_counts_twice() {
        assert_eq!(disk_written(DISKSTATS), (160_000 + 24 + 56) * 512);
        for (name, whole) in [("sda", true), ("sdd", true), ("sda24", false), ("mmcblk0", true), ("mmcblk0p1", false), ("dm-3", false), ("sd", false)] {
            assert_eq!(whole_disk(name), whole, "{name}");
        }
        assert_eq!(disk_written("garbage\n  1 2\n"), 0, "lines it cannot read add nothing");
    }

    #[test]
    fn a_long_install_keeps_every_other_sample_so_the_file_stays_small() {
        let mut samples = Vec::new();
        for t in 0..(MOST_SAMPLES as u64 + 1) {
            keep(&mut samples, sample(Duration::from_millis(t), FetchedNow::default(), 0, Vec::new()));
        }
        assert_eq!(samples.len(), MOST_SAMPLES / 2 + 1);
        assert_eq!(samples[0].t_ms, 0, "the first moment stays");
        assert_eq!(samples.last().unwrap().t_ms, MOST_SAMPLES as u64, "and the last");
    }

    #[test]
    fn the_timeline_goes_to_the_first_place_that_takes_it_and_says_what_it_came_to() {
        let root = std::env::temp_dir().join(format!("skyward-timeline-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (missing, place) = (root.join("cache/recovery"), root.join("metadata/skyward"));
        fs::create_dir_all(&place).unwrap();
        let samples = vec![sample(Duration::from_secs(4), FetchedNow { blocks: 2, bytes: 8_000_000, waited_ms: 1500, dropped_blocks: 1, dropped_bytes: 3_000_000, brought_ms: 2500, requests: 0, idle_ms: 0 }, 9_000_000, vec![("policy0".into(), 1_804_800)])];
        let t = Timeline {
            version: 1,
            started_unix_ms: 1,
            origin: "computer",
            package_bytes: 8_000_000,
            cpu_boost: &["policy0 walt -> performance".into()],
            link: &["adb acknowledgements delayed".into()],
            outcome: "Ran",
            total_ms: 4000,
            fetched_bytes: 8_000_000,
            fetch_wait_ms: 1500,
            dropped_bytes: 3_000_000,
            brought_ms: 2500,
            disk_written_bytes: 9_000_000,
            fetched_mb_per_s: mb_per_s(8_000_000, 4000),
            samples: &samples,
        };
        let json = serde_json::to_string_pretty(&t).unwrap();
        let path = keep_file(&[&missing, &place], &json).unwrap();
        assert_eq!(path, place.join(FILE));
        let read: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(read["fetched_mb_per_s"], 2.0);
        assert_eq!(read["samples"][0]["cpu_khz"][0][1], 1_804_800);
        assert_eq!(read["samples"][0]["dropped_bytes"], 3_000_000);
        assert_eq!(read["brought_ms"], 2500);
        assert!(!place.join(format!("{FILE}.new")).exists());
        assert_eq!(summary(&t), "8 MB of the package in 4.0 s (2.00 MB/s), reads waited 1.5 s for it and 2.5 s more of it came in between reads, 3.0 MB brought ahead went unread, the storage wrote 9 MB");
        assert!(keep_file(&[&missing], &json).is_err(), "nowhere to keep it is an error to log");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_thread_is_read_from_its_line_in_proc_whatever_its_name() {
        let stat = "1234 (update (bin) x) R 1 1234 1234 0 -1 4194560 100 0 0 0 250 30 0 0 20 0 3 0 500 100000 200 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 7 0 0 0 0 0";
        let t = thread_from(1234, stat, 10).unwrap();
        assert_eq!(t, Thread { tid: 1234, name: "update (bin) x".into(), cpu_ms: 2800, cpu: 7 });
        assert!(thread_from(1, "1 (short) R 1 2", 10).is_none(), "a line cut short is left out");
        assert!(threads_of(0).is_empty());
        #[cfg(target_os = "linux")]
        {
            let me = threads_of(std::process::id());
            assert!(!me.is_empty(), "this test's own threads");
        }
    }

    #[test]
    fn a_recorder_samples_until_it_finishes() {
        let fetched = Fetched::default();
        let recorder = Recorder::start(fetched, 10, "file", Vec::new(), Vec::new()).unwrap();
        thread::sleep(Duration::from_millis(250));
        recorder.stop.store(true, Ordering::Relaxed);
        let samples = recorder.thread.join().unwrap();
        assert!(!samples.is_empty() && samples.len() <= 2, "{samples:?}");
    }
}
