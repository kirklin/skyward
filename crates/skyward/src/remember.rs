//! The screen lock a user chose to have kept, so that the data partition
//! opens as the recovery starts rather than waiting for it to be typed.
//!
//! It is kept where the recovery keeps its own settings, readable by root
//! alone, and sealed: a file that anybody with root could read is a file that
//! hands over the screen lock, and root is not hard to come by on a phone
//! that has a recovery like this one (2026-12-02, upstream v0.5.41).
//!
//! What is written is `1 byte mark ‖ 12 byte nonce ‖ AES-256-GCM 密文与 tag`.
//! The key is the phone's own serial number, so a copy of the file on another
//! phone opens nothing. A file written before this (the lock in the clear) is
//! still taken, and written back sealed as it is read.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The partition the file is on. The recovery mounts it read-only, as the
/// phone's own recovery does, so it is made writable for as long as this
/// takes and then read-only again.
const METADATA: &str = "/metadata";

/// Where it is kept: beside the recovery's own settings.
pub const FILE: &str = "/metadata/skyward/credential";

/// The mark a sealed credential starts with. A file that starts with anything
/// else was written before the lock was sealed, and is the lock itself.
const SEALED: u8 = 1;
/// The nonce AES-GCM is given, different for every write.
const NONCE_BYTES: usize = 12;
/// What the tag on the ciphertext adds.
const TAG_BYTES: usize = 16;

/// The key the kept lock is sealed with: 32 bytes out of the phone's own
/// serial number, so the file alone is worth nothing on another phone.
fn key() -> [u8; 32] {
    let serial = skyward_sys::prop("ro.serialno").unwrap_or_default();
    let mut h = Sha256::new();
    h.update(b"skyward kept screen lock, v1");
    h.update(serial.as_bytes());
    h.finalize().into()
}

/// `credential` sealed, with a fresh nonce in front of it.
fn seal(credential: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0u8; NONCE_BYTES];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut nonce))
        .context("read /dev/urandom for the nonce")?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key()));
    let body = cipher.encrypt(Nonce::from_slice(&nonce), credential).map_err(|_| anyhow::anyhow!("seal the screen lock"))?;
    let mut out = Vec::with_capacity(1 + NONCE_BYTES + body.len());
    out.push(SEALED);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&body);
    Ok(out)
}

/// The lock inside a file this version wrote, or None where it is not one or
/// does not open with this phone's key.
fn unseal(kept: &[u8]) -> Option<Vec<u8>> {
    if kept.len() < 1 + NONCE_BYTES + TAG_BYTES || kept[0] != SEALED {
        return None;
    }
    let (nonce, body) = (&kept[1..1 + NONCE_BYTES], &kept[1 + NONCE_BYTES..]);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key()));
    cipher.decrypt(Nonce::from_slice(nonce), body).ok()
}

/// The screen lock kept from before, where one was kept.
///
/// /metadata is not mounted yet when the pages are built -- the recovery mounts
/// it read-only for the moment it takes to read its settings, and takes it away
/// again -- so it is mounted here the same way. Read without that, the file is
/// never found and the partition waits to be typed every start (2026-11-15).
pub fn read() -> Option<Vec<u8>> {
    let at = Path::new(METADATA);
    let mounted = skyward_block::mount::is_mount_point(at).unwrap_or(false);
    if !mounted && skyward_block::mount::mount_ro(&Path::new(skyward_block::BY_NAME).join("metadata"), at).is_err() {
        return None;
    }
    // A file that is empty, or longer than any credential a phone takes (and
    // the mark, nonce and tag around a sealed one), is not one: tried, it
    // would only be held against the user by the secure world counting it.
    let kept = std::fs::read(FILE).ok().filter(|kept| !kept.is_empty() && kept.len() <= 1024);
    if !mounted {
        let _ = skyward_block::mount::umount(at);
    }
    let kept = kept?;
    if let Some(lock) = unseal(&kept) {
        return Some(lock);
    }
    if kept[0] == SEALED {
        // Sealed by another phone, or damaged: not a lock this one can use.
        let _ = skyward_sys::kmsg("the kept screen lock does not open with this phone's key; it is left out");
        return None;
    }
    // Written before the lock was sealed: taken as it is, and sealed on the
    // way in so the next start reads a sealed one.
    let _ = skyward_sys::kmsg("the kept screen lock was in the clear; it is sealed now");
    let _ = write(&kept);
    Some(kept)
}

/// Do `work` with the partition writable, and read-only again afterwards.
fn writable<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    let at = Path::new(METADATA);
    // The partition is mounted read-only only for the moment its settings
    // are read, and may not be mounted at all by the time this runs: a write
    // or a removal under an unmounted /metadata lands in the empty folder
    // the mount point is, reads as done, and leaves the file on the
    // partition untouched. That is how a screen lock the secure world no
    // longer takes kept being tried at every start (2026-11-19).
    let mounted = skyward_block::mount::is_mount_point(at)?;
    if !mounted {
        skyward_block::mount::mount_ro(&Path::new(skyward_block::BY_NAME).join("metadata"), at)
            .context("mount /metadata to write the recovery's own settings")?;
    }
    let done = (|| {
        skyward_block::mount::remount_writable(at, true).context("make /metadata writable")?;
        work()
    })();
    let _ = skyward_block::mount::remount_writable(at, false);
    if !mounted {
        let _ = skyward_block::mount::umount(at);
    }
    done
}

/// Keep `credential` for the starts that follow, sealed.
pub fn write(credential: &[u8]) -> Result<()> {
    let sealed = seal(credential)?;
    writable(|| {
    let at = Path::new(FILE);
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    }
    std::fs::write(at, &sealed).with_context(|| format!("write {}", at.display()))?;
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("keep {} to root alone", at.display()))?;
    Ok(())
    })
}

/// Forget the screen lock kept from before, if there is one.
pub fn forget() -> Result<()> {
    writable(|| match std::fs::remove_file(FILE) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("remove {FILE}")),
    })
}

/// 上一次解出来的锁屏是哪一种，按手机自己的编号（1 图案、3 PIN、4 混合密码）。
/// 只为一个用处：下次起来先把对的键盘摆出来 —— 不然混合密码的机器每次都先
/// 弹数字键盘，等锁类型读出来再换成 26 键（2026-12-02 用户报）。
///
/// 它不进 `credential` 那份文件：那份已经封起来了，这一条只是「键盘长什么样」，
/// 丢了最多先闪一下数字键盘。
pub const LOCK_KIND: &str = "/metadata/skyward/lock-kind";

/// 上一次的锁屏类型，没有记录就是 `None`。
pub fn lock_kind() -> Option<i32> {
    let at = Path::new(METADATA);
    let mounted = skyward_block::mount::is_mount_point(at).unwrap_or(false);
    if !mounted && skyward_block::mount::mount_ro(&Path::new(skyward_block::BY_NAME).join("metadata"), at).is_err() {
        return None;
    }
    let kept = std::fs::read_to_string(LOCK_KIND).ok().and_then(|t| t.trim().parse::<i32>().ok());
    if !mounted {
        let _ = skyward_block::mount::umount(at);
    }
    // 0 是「没有锁屏」，不是一种键盘。
    kept.filter(|kind| *kind > 0)
}

/// 记下这一次的锁屏类型。
pub fn keep_lock_kind(kind: i32) {
    if kind <= 0 {
        return;
    }
    let _ = writable(|| {
        let at = Path::new(LOCK_KIND);
        if let Some(dir) = at.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
        }
        std::fs::write(at, kind.to_string()).with_context(|| format!("write {}", at.display()))?;
        Ok(())
    });
}

/// Where the mark that the switch was turned off lies: a phone that has one
/// keeps no lock, and keeps none at the next start either.
pub const OPTED_OUT: &str = "/metadata/skyward/no-remember";

/// Where the mark that the kept lock is being tried lies. A start that finds
/// it was cut off while the lock was being tried — the process ended, the
/// phone was restarted, the secure world never answered — and asks for the
/// lock itself rather than try the same one again. Without it, a lock the
/// secure world will not answer holds every start at the same page
/// (2026-11-19).
pub const TRYING: &str = "/metadata/skyward/trying";

/// Whether the start before this one was cut off while the kept lock was
/// being tried. The mark is taken away as it is read, so that it costs one
/// start and no more.
pub fn take_trying() -> bool {
    let at = Path::new(METADATA);
    let mounted = skyward_block::mount::is_mount_point(at).unwrap_or(false);
    if !mounted && skyward_block::mount::mount_ro(&Path::new(skyward_block::BY_NAME).join("metadata"), at).is_err() {
        return false;
    }
    let mark = Path::new(TRYING);
    let was = mark.is_file();
    if was {
        let _ = skyward_block::mount::remount_writable(at, true);
        let _ = std::fs::remove_file(mark);
        let _ = skyward_block::mount::remount_writable(at, false);
    }
    if !mounted {
        let _ = skyward_block::mount::umount(at);
    }
    was
}

/// Leave the mark that the kept lock is being tried.
pub fn mark_trying() -> Result<()> {
    writable(|| std::fs::write(TRYING, b"").with_context(|| format!("write {TRYING}")))
}

/// Take the mark away: the trial ended, opened or not.
pub fn done_trying() {
    let _ = writable(|| match std::fs::remove_file(TRYING) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("remove {TRYING}")),
    });
}

/// Leave the mark that the switch was turned off.
pub fn opt_out() -> std::io::Result<()> {
    let _ = skyward_block::mount::remount_writable(std::path::Path::new("/metadata"), true);
    let written = std::fs::write(OPTED_OUT, b"");
    let _ = skyward_block::mount::remount_writable(std::path::Path::new("/metadata"), false);
    written
}

/// Take the mark away: the switch was turned on.
pub fn opt_in() -> std::io::Result<()> {
    let _ = skyward_block::mount::remount_writable(std::path::Path::new("/metadata"), true);
    let taken = std::fs::remove_file(OPTED_OUT).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    let _ = skyward_block::mount::remount_writable(std::path::Path::new("/metadata"), false);
    taken
}
