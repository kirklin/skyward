//! Background worker for querying KernelSU releases, downloading LKM/bootstrapper
//! assets, patching or restoring `boot`/`init_boot`, and flashing with SHA-256
//! read-back verification.

use anyhow::{ensure, Context, Result};
use skyward_bootimg::BootImage;
use skyward_install::{image, low_charge_now};
use skyward_ksu::{find_backup, inspect_image, patch_lkm, save_backup, unpatch_lkm, BootState, BACKUP_DIR};
use skyward_net::download::{self, Damaged, Failure, Next, NoRoom, Progress, Refused, Sum, Tries};
use skyward_net::github;
use skyward_net::http::{self, Servers};
use skyward_net::ksu::{self as net_ksu, Asset, Channel, KsuRelease, Patcher};
use skyward_net::reach::{self, Reach};
use skyward_net::release::Unanswered;
use skyward_vab::Slot;
use std::fs;
use std::io::Cursor;
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const PROGRESS_EVERY: Duration = Duration::from_millis(200);
const RATE_OVER: Duration = Duration::from_secs(3);
const BETWEEN: Duration = Duration::from_secs(3);
const STOP_POLL: Duration = Duration::from_millis(100);
const WORK_DIR: &str = "/skyward/run/ksu";

pub enum Task {
    Check {
        channel: Channel,
        kmi: String,
        probe: String,
    },
    Patch {
        release: Box<KsuRelease>,
        slot: Slot,
        partition: String,
        probe: String,
    },
    Restore {
        slot: Slot,
        partition: String,
    },
}

pub enum Event {
    Checked {
        channel: Channel,
        result: Box<Result<KsuRelease, Unanswered>>,
    },
    Progress {
        file_index: u8,
        file_count: u8,
        progress: Progress,
        rate: u64,
    },
    Waiting(bool),
    Patching,
    Writing {
        done: u64,
        total: u64,
    },
    Ended(End),
}

pub enum End {
    Patched {
        channel: Channel,
        tag: String,
        partition: String,
    },
    Restored {
        partition: String,
        from_backup: bool,
    },
    Stopped,
    LowCharge(skyward_install::LowCharge),
    Download(Failure),
    Failed(String),
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    agent: Arc<Mutex<Option<ureq::Agent>>>,
    worker: skyward_sys::worker::Worker<Event>,
}

impl Worker {
    pub fn start(task: Task, servers: Servers) -> Result<Worker> {
        let stop = Arc::new(AtomicBool::new(false));
        let agent: Arc<Mutex<Option<ureq::Agent>>> = Arc::new(Mutex::new(None));
        let (stopping, using) = (stop.clone(), agent.clone());
        let worker = skyward_sys::worker::Worker::start("ksu", move |teller| {
            let tell = |event: Event| {
                teller.tell(event);
            };
            match task {
                Task::Check { channel, kmi, probe } => {
                    let a = http::agent(servers.clone());
                    *using.lock().expect("agent mutex not poisoned") = Some(a.clone());
                    let res = net_ksu::ask(&a, channel, &kmi, skyward_info::VERSION)
                        .map_err(|e| unanswered(&e, channel.latest_url(), &probe, &servers));
                    tell(Event::Checked { channel, result: Box::new(res) });
                }
                Task::Patch {
                    release,
                    slot,
                    partition,
                    probe,
                } => {
                    let end = run_patch(&release, slot, &partition, &probe, &servers, &stopping, &using, &tell);
                    let _ = fs::remove_dir_all(WORK_DIR);
                    tell(Event::Ended(end));
                }
                Task::Restore { slot, partition } => {
                    let end = run_restore(slot, &partition, &tell);
                    tell(Event::Ended(end));
                }
            }
        })?;
        Ok(Worker { stop, agent, worker })
    }

    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(a) = self.agent.lock().expect("agent mutex not poisoned").take() {
            a.shutdown();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_patch(
    release: &KsuRelease,
    slot: Slot,
    partition: &str,
    probe: &str,
    servers: &Servers,
    stop: &AtomicBool,
    using: &Mutex<Option<ureq::Agent>>,
    tell: &dyn Fn(Event),
) -> End {
    if let Some(end) = short_of_charge() {
        return end;
    }
    let (Some(lkm), Some(patcher)) = (&release.lkm, &release.patcher) else {
        return End::Failed("release lacks arm64 LKM or bootstrapper".into());
    };
    let work_dir = Path::new(WORK_DIR);
    let _ = fs::remove_dir_all(work_dir);
    if let Err(e) = fs::create_dir_all(work_dir) {
        return End::Failed(format!("create {WORK_DIR}: {e}"));
    }

    let ko_path = work_dir.join(&lkm.name);
    if let Err(end) = fetch_asset(lkm, &ko_path, 1, 2, probe, servers, stop, using, tell) {
        return end;
    }
    if stop.load(Ordering::Relaxed) {
        return End::Stopped;
    }

    let patcher_asset = patcher.asset();
    let patcher_path = work_dir.join(&patcher_asset.name);
    if let Err(end) = fetch_asset(patcher_asset, &patcher_path, 2, 2, probe, servers, stop, using, tell) {
        return end;
    }
    if stop.load(Ordering::Relaxed) {
        return End::Stopped;
    }

    tell(Event::Patching);
    let dev_path = skyward_install::image::device(Path::new(skyward_block::BY_NAME), partition, slot);
    let patched = match build_patched_image(&dev_path, &ko_path, patcher, &patcher_path, &release.kmi) {
        Ok(bytes) => bytes,
        Err(e) => return End::Failed(format!("{e:#}")),
    };

    if let Some(end) = short_of_charge() {
        return end;
    }
    match flash_image(&dev_path, &patched, tell) {
        Ok(()) => End::Patched {
            channel: release.channel,
            tag: release.tag.clone(),
            partition: format!("{partition}{}", slot.suffix()),
        },
        Err(e) => End::Failed(format!("{e:#}")),
    }
}

fn build_patched_image(
    dev_path: &Path,
    ko_path: &Path,
    patcher: &Patcher,
    patcher_path: &Path,
    kmi: &str,
) -> Result<Vec<u8>> {
    let raw = fs::read(dev_path).with_context(|| format!("read {}", dev_path.display()))?;
    let state = inspect_image(&raw)?;
    ensure!(
        !matches!(state, BootState::Magisk),
        "Magisk detected in {}; restore stock before patching KernelSU",
        dev_path.display()
    );

    let backup_sha1 = match &state {
        BootState::Stock => match save_backup(Path::new(BACKUP_DIR), &raw) {
            Ok(sha) => Some(sha),
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("ksu stock backup skipped ({BACKUP_DIR}): {e:#}"));
                None
            }
        },
        BootState::KernelSu { backup_sha1 } => backup_sha1.clone(),
        BootState::Magisk => unreachable!(),
    };

    let patched = match patcher {
        Patcher::KsuInit(_) => {
            let ksuinit = fs::read(patcher_path).with_context(|| format!("read {}", patcher_path.display()))?;
            let ko = fs::read(ko_path).with_context(|| format!("read {}", ko_path.display()))?;
            patch_lkm(&raw, &ksuinit, &ko, backup_sha1.as_deref())?
        }
        Patcher::Ksud(_) => {
            let work = Path::new(WORK_DIR);
            let stock_path = work.join("stock.img");
            let out_dir = work.join("out");
            fs::write(&stock_path, &raw).with_context(|| format!("write {}", stock_path.display()))?;
            fs::create_dir_all(&out_dir).with_context(|| format!("create {}", out_dir.display()))?;
            fs::set_permissions(patcher_path, fs::Permissions::from_mode(0o755))
                .with_context(|| format!("chmod {}", patcher_path.display()))?;
            let output = Command::new(patcher_path)
                .arg("boot-patch")
                .arg("-b")
                .arg(&stock_path)
                .arg("-m")
                .arg(ko_path)
                .arg("--kmi")
                .arg(kmi)
                .arg("-o")
                .arg(&out_dir)
                .arg("--out-name")
                .arg("patched.img")
                .output()
                .with_context(|| format!("run {}", patcher_path.display()))?;
            ensure!(
                output.status.success(),
                "ksud boot-patch failed ({}): {}{}",
                output.status,
                String::from_utf8_lossy(&output.stdout).trim(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
            let patched_path = out_dir.join("patched.img");
            fs::read(&patched_path).with_context(|| format!("read {}", patched_path.display()))?
        }
    };

    BootImage::parse(&patched).context("verify patched boot image header")?;
    ensure!(
        matches!(inspect_image(&patched)?, BootState::KernelSu { .. }),
        "patched image verification did not detect kernelsu.ko"
    );
    ensure!(
        patched.len() <= raw.len(),
        "patched image ({} bytes) exceeds {} ({} bytes)",
        patched.len(),
        dev_path.display(),
        raw.len()
    );
    Ok(patched)
}

fn run_restore(slot: Slot, partition: &str, tell: &dyn Fn(Event)) -> End {
    if let Some(end) = short_of_charge() {
        return end;
    }
    tell(Event::Patching);
    let dev_path = skyward_install::image::device(Path::new(skyward_block::BY_NAME), partition, slot);
    let restore = || -> Result<(Vec<u8>, bool)> {
        let raw = fs::read(&dev_path).with_context(|| format!("read {}", dev_path.display()))?;
        let state = inspect_image(&raw)?;
        let BootState::KernelSu { backup_sha1 } = state else {
            anyhow::bail!("{} is not patched with KernelSU", dev_path.display());
        };
        if let Some(sha) = &backup_sha1
            && let Some(backup_path) = find_backup(Path::new(BACKUP_DIR), sha)
        {
            let bytes = fs::read(&backup_path).with_context(|| format!("read {}", backup_path.display()))?;
            return Ok((bytes, true));
        }
        let unpatched = unpatch_lkm(&raw)?;
        BootImage::parse(&unpatched).context("verify unpatched boot image header")?;
        Ok((unpatched, false))
    };

    let (bytes, from_backup) = match restore() {
        Ok(res) => res,
        Err(e) => return End::Failed(format!("{e:#}")),
    };
    if let Some(end) = short_of_charge() {
        return end;
    }
    match flash_image(&dev_path, &bytes, tell) {
        Ok(()) => End::Restored {
            partition: format!("{partition}{}", slot.suffix()),
            from_backup,
        },
        Err(e) => End::Failed(format!("{e:#}")),
    }
}

fn flash_image(dev_path: &Path, bytes: &[u8], tell: &dyn Fn(Event)) -> Result<()> {
    let mut told: Option<Instant> = None;
    let total_len = bytes.len() as u64;
    let res = image::flash(&mut Cursor::new(bytes), total_len, &[dev_path.to_path_buf()], &mut |done, total| {
        if done == total || told.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
            tell(Event::Writing { done, total });
            told = Some(Instant::now());
        }
    });
    let _ = skyward_sys::kmsg(&format!("ksu flash {}: {res:?}", dev_path.display()));
    res
}

#[allow(clippy::too_many_arguments)]
fn fetch_asset(
    asset: &Asset,
    dest: &Path,
    file_index: u8,
    file_count: u8,
    probe: &str,
    servers: &Servers,
    stop: &AtomicBool,
    using: &Mutex<Option<ureq::Agent>>,
    tell: &dyn Fn(Event),
) -> std::result::Result<(), End> {
    let located = {
        let a = http::agent(servers.clone());
        *using.lock().expect("agent mutex not poisoned") = Some(a.clone());
        github::locate(&a, &asset.url, skyward_info::VERSION).ok()
    };
    let mut urls = asset.sources(located);
    let mut url_idx = 0usize;
    let mut tries = Tries::default();
    let mut waiting = false;
    let mut samples: Vec<(Instant, u64)> = Vec::new();
    let mut told = Instant::now() - PROGRESS_EVERY;
    let mut located_again = false;
    let sum = Sum::Sha256(asset.sha256.clone());

    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(End::Stopped);
        }
        let a = http::agent(servers.clone());
        *using.lock().expect("agent mutex not poisoned") = Some(a.clone());
        let mut came = None::<u64>;
        let mut gained = false;
        let mut last = None;
        let mut progress = |p: Progress| {
            if let Progress::Downloading { done, .. } = p {
                let now = Instant::now();
                if came.is_some_and(|before| done > before) {
                    gained = true;
                }
                came = Some(done);
                samples.push((now, done));
                samples.retain(|(at, _)| now.duration_since(*at) <= RATE_OVER);
                if waiting {
                    waiting = false;
                    tell(Event::Waiting(false));
                }
            }
            let rate = match (samples.first(), samples.last()) {
                (Some((t0, d0)), Some((t1, d1))) if t1 > t0 => ((d1 - d0) as f64 / t1.duration_since(*t0).as_secs_f64()) as u64,
                _ => 0,
            };
            if told.elapsed() >= PROGRESS_EVERY {
                told = Instant::now();
                tell(Event::Progress {
                    file_index,
                    file_count,
                    progress: p,
                    rate,
                });
            }
            last = Some((p, rate));
        };

        let result = download::fetch(&a, &urls[url_idx], dest, &sum, Some(asset.size), stop, &mut progress);
        if let Some((p, rate)) = last {
            tell(Event::Progress {
                file_index,
                file_count,
                progress: p,
                rate,
            });
        }
        let err = match result {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        if err.is::<skyward_net::Stopped>() || stop.load(Ordering::Relaxed) {
            return Err(End::Stopped);
        }
        if let Some(room) = err.downcast_ref::<NoRoom>() {
            return Err(End::Download(Failure::NoRoom {
                needed: room.needed,
                free: room.free,
            }));
        }
        if err.is::<Damaged>() {
            return Err(End::Download(Failure::Damaged));
        }

        let reach = match download::on_the_way(&err) {
            true => match reaches(probe, servers, stop) {
                Some(r) => Some(r),
                None => return Err(End::Stopped),
            },
            false => None,
        };
        let offline = matches!(reach, Some(Reach::Login(_) | Reach::Offline(_)));
        if !offline && err.is::<Refused>() && !located_again {
            located_again = true;
            if let Ok(fresh) = github::locate(&a, &asset.url, skyward_info::VERSION) {
                urls = asset.sources(Some(fresh));
                url_idx = 0;
                continue;
            }
        }
        match tries.failed(gained, offline) {
            Next::Wait => {
                waiting = true;
                tell(Event::Waiting(true));
            }
            Next::Retry => {
                if waiting {
                    waiting = false;
                    tell(Event::Waiting(false));
                }
            }
            Next::GiveUp => return Err(End::Download(Failure::Other(format!("{err:#}")))),
        }
        url_idx = (url_idx + 1) % urls.len();
        let until = Instant::now() + BETWEEN;
        while Instant::now() < until {
            if stop.load(Ordering::Relaxed) {
                return Err(End::Stopped);
            }
            thread::sleep(STOP_POLL);
        }
    }
}

fn reaches(probe: &str, servers: &Servers, stop: &AtomicBool) -> Option<Reach> {
    let dns = servers.lock().expect("dns mutex not poisoned").clone();
    let page = probe.to_string();
    let (found, finding) = mpsc::channel();
    thread::spawn(move || {
        let _ = found.send(reach::probe(&page, &dns));
    });
    loop {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match finding.recv_timeout(STOP_POLL) {
            Ok(reach) => return Some(reach),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Some(Reach::Offline(String::new())),
        }
    }
}

fn unanswered(e: &anyhow::Error, server: &str, probe: &str, servers: &Servers) -> Unanswered {
    let dns = servers.lock().expect("dns mutex not poisoned").clone();
    let reach = reach::probe(probe, &dns);
    let _ = skyward_sys::kmsg(&format!("asking {server}: {e:#}; the network joined {reach}"));
    match reach {
        Reach::Online => Unanswered::Failed(format!("{e:#}")),
        Reach::Login(_) => Unanswered::Login,
        Reach::Offline(why) => Unanswered::Offline(why),
    }
}

fn short_of_charge() -> Option<End> {
    match low_charge_now() {
        Ok(None) => None,
        Ok(Some(low)) => Some(End::LowCharge(low)),
        Err(e) => Some(End::Failed(format!("{e:#}"))),
    }
}
