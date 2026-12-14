//! 每次启动都往 persist 留一份现场：成功也留，不只在失败时。
//!
//! 这一份的意义不在「好看」：解密失败、触控选错面板、WiFi 什么时候通，
//! 都是事后才问的问题，而这些问题只有 persist 上留着的日志答得了 ——
//! `/data` 没打开时 `/sdcard` 根本不存在，recovery 自己的
//! `/skyward/run/recovery.log` 重启就没了，kernel log 也在重启后从零开始
//! （2026-12-02，上游 v0.5.38 / v0.5.39）。
//!
//! 落盘在 `/mnt/vendor/persist/skyward/logs/live/`：
//!
//! | 文件 | 何时写 | 大约多大 |
//! | --- | --- | --- |
//! | `recovery.log` | 每两分钟 | 25 KB |
//! | `kernel.log` | 每两分钟 | 500 KB |
//! | `logcat.log` | 只在启动后第一次 | 1–1.4 MB |
//!
//! 整个 `/mnt/vendor/persist/skyward/` 有 8 MB 硬上限，超了从最老的那份
//! 失败日志删起；`logs/live`、`unlock.log`、壁纸副本不参与清理。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// persist 上这一整套东西的根。
const ROOT: &str = "/mnt/vendor/persist/skyward";
/// 每次都刷的那三份现场。
pub const LIVE: &str = "/mnt/vendor/persist/skyward/logs/live";
/// 整个目录的上限：8 MB。11 月 persist 被一份 4–5 MB 的 screen.png 撑到过
/// 100%（`No space left on device`），从那以后有两道闸 —— 失败日志留两份，
/// 全局 8 MB。
const BUDGET: u64 = 8 * 1024 * 1024;
/// 两分钟刷一次：进 recovery 只待几十秒的人也算「有现场」。
pub const EVERY: Duration = Duration::from_secs(120);

/// 这一套现场里「当前要用的」那几份：清理时跳过，不能被当成老日志删掉。
fn kept(path: &Path) -> bool {
    let live = Path::new(LIVE);
    path.starts_with(live) || path.ends_with("unlock.log") || path.ends_with("wallpaper.jpg") || path.ends_with("wallpaper.png")
}

/// 把 `text` 写成 `path`，先写临时名再改名：断电时不会留下一份截断的日志。
fn write_whole(path: &Path, text: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("new");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// 跑一个命令，把它说的拿回来；起不来或者不答都当成「没有这一份」。
fn run(program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let out = std::process::Command::new(program).args(args).output().ok()?;
    if !out.status.success() && out.stdout.is_empty() {
        return None;
    }
    Some(out.stdout)
}

/// 刷一遍现场。`whole` 为真时连 logcat 一起抄（只在启动后第一次）。
pub fn refresh(whole: bool) {
    let live = Path::new(LIVE);
    // recovery 自己那份日志：`skyward-sys` 一路往它里面写，这里只是抄一份
    // 到 persist —— 抄的是它那一刻的样子，不用再问它是怎么写的。
    if let Ok(text) = fs::read(skyward_sys::LOG) {
        let _ = write_whole(&live.join("recovery.log"), &text);
    }
    // 内核日志：`dmesg` 在 recovery 里就在 /system/bin 下，读一次不消耗
    // `/dev/kmsg` 的环形缓冲。
    if let Some(text) = run("/system/bin/dmesg", &[]) {
        let _ = write_whole(&live.join("kernel.log"), &text);
    }
    if whole
        && let Some(text) = run("/system/bin/logcat", &["-d"])
    {
        let _ = write_whole(&live.join("logcat.log"), &text);
    }
    prune();
}

/// 目录下所有文件加起来多大。
fn size_of(dir: &Path) -> u64 {
    let mut total = 0;
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            total += size_of(&path);
        } else if !kept(&path) {
            total += meta.len();
        }
    }
    total
}

/// 超过 8 MB 就从最老的失败日志删起：只删 `logs/<时间戳>/`，`logs/live` 与
/// unlock.log、壁纸副本一律跳过。
pub fn prune() {
    let root = Path::new(ROOT);
    let mut total = size_of(root);
    if total <= BUDGET {
        return;
    }
    let logs = root.join("logs");
    let Ok(entries) = fs::read_dir(&logs) else { return };
    let mut failures: Vec<(std::time::SystemTime, PathBuf, u64)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !entry.file_type().ok()?.is_dir() {
                return None;
            }
            if path == Path::new(LIVE) {
                return None;
            }
            let at = entry.metadata().ok()?.modified().ok()?;
            Some((at, path.clone(), size_of(&path)))
        })
        .collect();
    // 最老的先删。删掉一份，账上减一份，够了就停。
    failures.sort_by_key(|(at, _, _)| *at);
    for (_, path, bytes) in failures {
        if total <= BUDGET {
            break;
        }
        if fs::remove_dir_all(&path).is_ok() {
            let _ = skyward_sys::kmsg(&format!("the old logs at {} are removed to stay under 8 MB", path.display()));
            total = total.saturating_sub(bytes);
        }
    }
}

/// 记一份失败的现场：`logs/<时间戳>/` 下放这一轮的三份日志与一张屏，
/// 目录本身受 [`prune`] 管。
pub fn keep_failure(stamp: &str) {
    let dir = Path::new(ROOT).join("logs").join(stamp);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    for (name, source) in [("recovery.log", skyward_sys::LOG.to_string())] {
        if let Ok(text) = fs::read(&source) {
            let _ = write_whole(&dir.join(name), &text);
        }
    }
    if let Some(text) = run("/system/bin/dmesg", &[]) {
        let _ = write_whole(&dir.join("kernel.log"), &text);
    }
    if let Some(text) = run("/system/bin/logcat", &["-d"]) {
        let _ = write_whole(&dir.join("logcat.log"), &text);
    }
    prune();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_use_is_never_pruned() {
        assert!(kept(Path::new("/mnt/vendor/persist/skyward/logs/live/recovery.log")));
        assert!(kept(Path::new("/mnt/vendor/persist/skyward/unlock.log")));
        assert!(kept(Path::new("/mnt/vendor/persist/skyward/wallpaper.jpg")));
        assert!(!kept(Path::new("/mnt/vendor/persist/skyward/logs/2026-12-02-0731/recovery.log")));
    }
}

/// 把这一套现场打成一个 zip，交到 `to`（`/sdcard`），回写出的路径
/// （2026-12-12，日志导出）。
pub fn export(to: &Path) -> anyhow::Result<PathBuf> {
    use std::io::Write;
    let live = Path::new(LIVE);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let out = to.join(format!("skyward-logs-{stamp}.zip"));
    let file = fs::File::create(&out)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for name in ["recovery.log", "kernel.log", "logcat.log"] {
        if let Ok(data) = fs::read(live.join(name)) {
            zip.start_file(name, opts)?;
            zip.write_all(&data)?;
        }
    }
    zip.finish()?;
    Ok(out)
}
