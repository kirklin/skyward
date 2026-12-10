//! Running a module the phone's owner put beside the recovery, and seeing
//! that nothing it starts outlives the recovery.
//!
//! A module's folder becomes its whole world: the phone's `/proc` and
//! `/sys` are bound into it, since a program built for a phone expects them
//! there, its `/dev` is remade as memory carrying only the four devices a
//! program opens of its own accord, and the shared storage is bound in as
//! far as the module's own `main.json` allows. The folder is entered by
//! `chroot` inside a mount namespace of its own: this phone's recovery root
//! is a `rootfs`, which refuses to pivot, and a private namespace keeps what
//! the module mounts away from the recovery. What it starts leads a group of
//! its own, and the kernel kills that group when the thread that started it
//! goes.

use std::os::fd::{AsRawFd, RawFd};
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
#[cfg(target_os = "android")]
use std::sync::Arc;
use anyhow::{anyhow, bail, Context, Result};
use skyward_addon::{Access, Found};
use std::ffi::CString;
use std::fs;
#[cfg(target_os = "android")]
use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};

/// The folders of the phone a module finds inside its own: bound rather
/// than copied, so that it reads the phone's own processes and devices and
/// not a picture of them.
const BOUND: [&str; 2] = ["proc", "sys"];

/// The devices a program expects to find, made anew inside the module's own
/// folder: nothing of the phone's `/dev` is in reach, and in particular not
/// the block devices. Made rather than bound because the folder a module
/// sits in is not a filesystem that carries device nodes, and because a
/// module brought beside the recovery need not carry a `/dev` of its own.
const MADE: [(&str, u32, u32); 4] = [("null", 1, 3), ("zero", 1, 5), ("random", 1, 8), ("urandom", 1, 9)];

/// Where the phone's shared storage is, and the folders of the phone a
/// module asking for the whole of it finds beside it.
const STORAGE: &str = "/data/media/0";
const PHONE: [&str; 6] = ["system", "vendor", "odm", "product", "system_ext", "metadata"];

/// The module called `id`, as its folder stands now.
pub fn find(id: &str) -> Result<Found> {
    skyward_addon::all()
        .into_iter()
        .find(|found| found.name() == id)
        .ok_or_else(|| anyhow!("no module called {id} under {}", skyward_addon::AT))
}

/// The size of the panel every module draws for, once the display is open.
/// A module that draws is told it and given a buffer that size, rather than
/// working it out from devices it cannot see.
#[cfg(target_os = "android")]
static PANEL: std::sync::OnceLock<skyward_addon::wire::Shape> = std::sync::OnceLock::new();

/// Say how large the panel is, once the display has said so.
#[cfg(target_os = "android")]
pub fn panel_is(width: u32, height: u32) {
    let _ = PANEL.set(skyward_addon::wire::Shape { width, height });
}

/// The modules running, and the socket each is reached on, with the topics
/// each listens to. What one module says on a topic reaches the others
/// here, rather than through a folder each of them reads: a topic is what
/// is said while a module listens, not a mailbox that fills up.
#[cfg(target_os = "android")]
static TALKERS: std::sync::Mutex<Vec<(String, RawFd, Vec<String>)>> = std::sync::Mutex::new(Vec::new());

/// Say one message on a socket, whole: the socket keeps the boundary, so
/// nothing here frames or escapes what it says.
#[cfg(target_os = "android")]
fn send_message(fd: RawFd, message: &skyward_addon::wire::Message) -> Result<()> {
    let bytes = message.encode();
    anyhow::ensure!(bytes.len() <= skyward_addon::wire::MOST_MESSAGE, "a message larger than a message may be");
    let sent = unsafe { libc::send(fd, bytes.as_ptr().cast(), bytes.len(), 0) };
    match sent {
        -1 => Err(io::Error::last_os_error()).context("say it to the module"),
        n if n as usize == bytes.len() => Ok(()),
        _ => bail!("a message to a module was cut short"),
    }
}

/// What came of an ask, said back under the number it was asked with.
#[cfg(target_os = "android")]
fn reply(id: u32, answer: Result<String>) -> skyward_addon::wire::Message {
    use skyward_addon::wire::Message;
    match answer {
        Ok(text) => Message::Answer { id, ok: true, text },
        Err(why) => Message::Answer { id, ok: false, text: format!("{why:#}") },
    }
}

/// What a module talks to Skyward over: the socket its words travel on, and
/// the buffer its frames are drawn into.
#[cfg(target_os = "android")]
pub struct Channel {
    /// Skyward's end of the socket.
    socket: RawFd,
    /// The module's end, until it has been started and taken it.
    theirs: RawFd,
    /// The buffer both sides draw frames in, kept open while it runs.
    frame: Option<std::fs::File>,
    /// The shared view of that buffer: the page reads a whole frame here
    /// rather than copying its pixels out of the file.
    map: Option<Arc<skyward_addon::frame::Map>>,
    /// How large the frames are.
    shape: Option<skyward_addon::wire::Shape>,
}

#[cfg(target_os = "android")]
impl Channel {
    /// Make the socket and the buffer a module is given, and clear both of
    /// the mark that would close them at the exec that starts it, so that
    /// the numbers in its environment are the numbers it finds open.
    fn make(id: &str, shape: Option<skyward_addon::wire::Shape>) -> Result<Channel> {
        let mut ends = [0 as libc::c_int; 2];
        let made = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, ends.as_mut_ptr()) };
        if made != 0 {
            return Err(io::Error::last_os_error()).context("make the socket a module talks over");
        }
        let (socket, theirs) = (ends[0], ends[1]);
        let frame = match shape {
            Some(shape) => Some(frame_buffer(id, shape)?),
            None => None,
        };
        // One shared view of the buffer, held by every frame the page is
        // shown, so that passing a whole frame copies no pixels at all.
        let map = match (&frame, shape) {
            (Some(file), Some(shape)) => Some(Arc::new(skyward_addon::frame::Map::new(file.as_raw_fd(), shape.total())?)),
            _ => None,
        };
        unsafe { libc::fcntl(theirs, libc::F_SETFD, 0) };
        if let Some(file) = &frame {
            unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) };
        }
        Ok(Channel { socket, theirs, frame, map, shape })
    }

    /// The buffer a module draws in, and how large its frames are.
    fn frames(&self) -> Option<(&std::fs::File, skyward_addon::wire::Shape)> {
        match (&self.frame, self.shape) {
            (Some(file), Some(shape)) => Some((file, shape)),
            _ => None,
        }
    }

    /// The module has been started and holds its end: Skyward's copy of it
    /// would only keep the socket open after the module has gone.
    fn taken(&mut self) {
        if self.theirs >= 0 {
            unsafe { libc::close(self.theirs) };
            self.theirs = -1;
        }
    }
}

#[cfg(target_os = "android")]
impl Drop for Channel {
    fn drop(&mut self) {
        self.taken();
        unsafe { libc::close(self.socket) };
    }
}

/// Make the buffer a module's frames are drawn in: three frames of the
/// panel's size, in memory, and cleared so that a module drawing only part
/// of a frame draws it over nothing rather than over what was there.
#[cfg(target_os = "android")]
fn frame_buffer(id: &str, shape: skyward_addon::wire::Shape) -> Result<std::fs::File> {
    use std::os::unix::fs::FileExt;
    let at = Path::new(skyward_addon::FRAMES).join(id);
    if let Some(parent) = at.parent() {
        fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&at)
        .with_context(|| format!("make {}", at.display()))?;
    file.set_len(shape.total() as u64).with_context(|| format!("make {} as large as three frames", at.display()))?;
    let mut head = vec![0u8; skyward_addon::wire::FRAME_HEAD];
    skyward_addon::wire::write_head(&mut head, shape);
    file.write_all_at(&head, 0).with_context(|| format!("write {}", at.display()))?;
    Ok(file)
}

/// Nothing talks to a module on a host, but starting one still follows the
/// same path, so that what runs on the phone is what the tests build.
#[cfg(not(target_os = "android"))]
struct Channel {
    theirs: RawFd,
    frame: Option<std::fs::File>,
}

#[cfg(not(target_os = "android"))]
impl Channel {
    fn make(_id: &str, _shape: Option<skyward_addon::wire::Shape>) -> Result<Self> {
        Ok(Self { theirs: -1, frame: None })
    }

    fn taken(&mut self) {}
}

#[cfg(not(target_os = "android"))]
static PANEL: std::sync::OnceLock<skyward_addon::wire::Shape> = std::sync::OnceLock::new();

/// A module running.
pub struct Run {
    child: Child,
    /// Whether it was waited for: what ended of itself is not killed as if
    /// it had been left running.
    waited: bool,
    /// Where the phone's folders were bound into the module's, to be given
    /// back when it ends.
    bound: Vec<PathBuf>,
    /// What it talks to Skyward over, and draws its frames into.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    channel: Channel,
}

/// The folder a module's programs see as the root of their world. A module
/// may carry a whole filesystem inside its own folder; Skyward enters it on
/// its behalf, because a module is deliberately not given `CAP_SYS_CHROOT`.
/// A name that could lead out of the module's folder is refused here rather
/// than handed to `chroot`.
#[cfg(target_os = "android")]
fn world_of(found: &Found) -> Result<PathBuf> {
    let Some(manifest) = found.manifest.as_ref() else { return Ok(found.at.clone()) };
    match (&manifest.rootfs, manifest.rootfs_dir()) {
        (Some(_), None) => bail!("{} names a rootfs that could lead out of its folder", found.name()),
        (_, Some(name)) => {
            let at = found.at.join(name);
            anyhow::ensure!(at.is_dir(), "{} has no rootfs folder called {name}", found.name());
            Ok(at)
        }
        _ => Ok(found.at.clone()),
    }
}

#[cfg(not(target_os = "android"))]
fn world_of(found: &Found) -> Result<PathBuf> {
    Ok(found.at.clone())
}

impl Run {
    /// Start what `found` says to start, with `args`, in a chroot of its own
    /// folder, given as much of the phone as its `main.json` allows.
    pub fn start(found: &Found, args: &[&str], config: &std::collections::BTreeMap<String, String>, shape: Option<skyward_addon::wire::Shape>) -> Result<Run> {
        let manifest = found.manifest.as_ref().ok_or_else(|| anyhow!("{} does not say what to start", found.at.display()))?;
        let world = world_of(found)?;
        let entry = world.join(&manifest.entry);
        // What it is given to talk over and to draw in, made before it is
        // started: the numbers reach it in its environment, and the exec
        // leaves both open.
        let mut channel = Channel::make(found.name(), shape)?;
        // Said as the module's own root sees it: what is started is looked
        // for after the chroot, where the folder is the whole world and the
        // phone's own path to it is not there.
        let inside = format!("/{}", manifest.entry);
        let mut bound = Vec::new();
        if let Err(e) = prepare(&world, found.name(), manifest.access, &manifest.block, &mut bound) {
            give_back(&mut bound);
            return Err(e);
        }
        let root = CString::new(world.as_os_str().as_bytes()).context("the folder's path holds a zero")?;
        let mut command = Command::new(&inside);
        command.args(args);
        // The values the owner set on the module's own page travel as
        // environment variables, named for the settings the module declared.
        // A module that declares nothing gets none of them.
        // A setting left untouched still reaches the module as the value
        // its manifest calls the default; otherwise a downloader with no
        // address typed would read nothing at all.
        // Settled the way the module's own manifest says: a value of a kind
        // a field does not take never reaches it, and a field left empty
        // reaches it at its default.
        let settled = manifest.settled(config);
        for field in &manifest.config {
            let value = settled.get(&field.key).map_or(field.default.as_str(), String::as_str);
            command.env(format!("SKYWARD_{}", field.key.to_ascii_uppercase()), value);
        }
        // The folder that is its own, said where it looks for it: there
        // whatever it was given of the rest of the phone, and outliving the
        // run so that what it keeps between runs is not kept in the open.
        // Where it sees its own folder from inside the world it was put in:
        // the host path is not a path once it has been chrooted.
        command.env(skyward_addon::PRIVATE_ENV, "/private");
        // Where it talks to Skyward, and where it draws: two numbers, both
        // open when it starts. A module that only prints is given the
        // socket and never uses it.
        command.env(skyward_addon::wire::SOCKET_ENV, channel.theirs.to_string());
        if let Some(shape) = shape {
            command.env(skyward_addon::wire::WIDTH_ENV, shape.width.to_string());
            command.env(skyward_addon::wire::HEIGHT_ENV, shape.height.to_string());
            if let Some(file) = &channel.frame {
                command.env(skyward_addon::wire::FRAME_ENV, file.as_raw_fd().to_string());
            }
        }
        if manifest.fps > 0 {
            command.env(skyward_addon::wire::FPS_ENV, manifest.fps.to_string());
        }
        // A module reaching out to the network has no lease of its own to
        // read the DNS servers from: the ones the service holds are given
        // to it the same way as its own settings.
        #[cfg(target_os = "android")]
        {
            let servers: Vec<String> = skyward_net::dns::remembered().iter().map(ToString::to_string).collect();
            // Said in the log as well: a module that cannot reach a name is
            // asked here what it was given to look one up with.
            let _ = skyward_sys::kmsg(&format!("module {} starts with DNS [{}]", found.name(), servers.join(",")));
            if !servers.is_empty() {
                command.env(skyward_net::dns::ENV, servers.join(","));
            }
        }
        // What it prints is read line by line, and what it prints to its
        // error comes to the same place: a module that fails says why there.
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        // Only system calls run between the fork and the exec, on what was
        // worked out before it.
        let limits = manifest.limits;
        unsafe {
            command.pre_exec(move || entered(&root, limits));
        }
        match command.spawn() {
            Ok(child) => {
                // A group of its own, said from this side too: the kernel
                // number is not to be used until the group is there, and the
                // child may be a while before it says so itself.
                let _ = unsafe { libc::setpgid(child.id() as libc::pid_t, child.id() as libc::pid_t) };
                // The child holds its end from here on: Skyward keeping a
                // second one would leave the socket open after the module
                // has gone.
                channel.taken();
                Ok(Run { child, waited: false, bound, channel })
            }
            Err(e) => {
                give_back(&mut bound);
                Err(e).with_context(|| format!("start {}", entry.display()))
            }
        }
    }

    /// What the kernel knows it by.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// What it prints, to be read a line at a time; none once taken.
    pub fn out(&mut self) -> Option<BufReader<ChildStdout>> {
        self.child.stdout.take().map(BufReader::new)
    }

    /// Wait for it to end, giving back what was bound.
    pub fn wait(mut self) -> Result<ExitStatus> {
        let status = self.child.wait().context("wait for the module")?;
        self.waited = true;
        give_back(&mut self.bound);
        Ok(status)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // What it started leads its group, so stopping the group stops all
        // that it made. One that was waited for ended of itself, and its
        // number may already be another's: only a module left running is
        // killed.
        if !self.waited {
            unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
        }
        let _ = self.child.wait();
        give_back(&mut self.bound);
    }
}

/// What the child does between the fork and the exec: system calls, on the
/// strings worked out before it, and nothing that may take a lock the
/// thread that forked it held.
fn entered(root: &CString, limits: skyward_addon::Limits) -> io::Result<()> {
    // Only system calls run here: the fork left a process with one thread
    // and every allocation lock the others held.
    // A group of its own, so that what the module starts can be stopped
    // together with it.
    if unsafe { libc::setpgid(0, 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // Killed by the kernel when the thread that started it goes, which is
    // what keeps a module from outliving the recovery.
    if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // A namespace of its own for what it mounts, so that nothing it mounts
    // is seen by the recovery or by the phone, and what it unmounts is its
    // own business. Descending from here says the phone's own mounts are not
    // shared with anyone above it.
    if unsafe { libc::unshare(libc::CLONE_NEWNS) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let slash = CString::new("/").expect("a slash holds no zero");
    if unsafe { libc::mount(std::ptr::null(), slash.as_ptr(), std::ptr::null(), libc::MS_REC | libc::MS_PRIVATE, std::ptr::null()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // The module's folder becomes the whole world. A root can walk out of
    // a chroot, but the private namespace above keeps every mount it makes
    // from reaching the recovery, and this phone's rootfs will not pivot.
    if unsafe { libc::chroot(root.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::chdir(slash.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // What it says of a failure is read with what it prints.
    if unsafe { libc::dup2(1, 2) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // A module runs as root only to reach what the phone gave it. It has
    // no reason to leave its own root or to change what was bound in:
    // taking these out of the bounding set means the exec that follows
    // cannot chroot through /proc/1/root or remount sdcard writable, so
    // the access its manifest declares is the access it actually gets.
    for name in ["SYS_CHROOT", "SYS_ADMIN"] {
        let cap = skyward_config::capability(name).expect("a capability the kernel knows");
        if unsafe { libc::prctl(libc::PR_CAPBSET_DROP, cap as libc::c_ulong, 0, 0, 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    // A module is given the limits it asked for, and no core dump of its
    // own: one written to the storage would be as large as the module's
    // memory and nothing reads one. A limit of zero is no limit at all.
    let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if limits.open_files > 0 {
        let lim = libc::rlimit { rlim_cur: limits.open_files, rlim_max: limits.open_files };
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &lim) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    if limits.cpu_seconds > 0 {
        let lim = libc::rlimit { rlim_cur: limits.cpu_seconds, rlim_max: limits.cpu_seconds };
        if unsafe { libc::setrlimit(libc::RLIMIT_CPU, &lim) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    if limits.file_mb > 0 {
        let bytes = limits.file_mb.saturating_mul(1024 * 1024);
        let lim = libc::rlimit { rlim_cur: bytes, rlim_max: bytes };
        if unsafe { libc::setrlimit(libc::RLIMIT_FSIZE, &lim) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    if limits.memory_mb > 0 {
        let bytes = limits.memory_mb.saturating_mul(1024 * 1024);
        let lim = libc::rlimit { rlim_cur: bytes, rlim_max: bytes };
        if unsafe { libc::setrlimit(libc::RLIMIT_AS, &lim) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Put the phone's own folders into the module's, as far as `access` allows:
/// memory of its own for temporary files, the four devices, the kernel's own
/// folders, and the shared storage, read-only unless the module says it
/// writes.
fn prepare(root: &Path, id: &str, access: Access, block: &[String], bound: &mut Vec<PathBuf>) -> Result<()> {
    let tmp = root.join("tmp");
    fs::create_dir_all(&tmp).with_context(|| format!("make {}", tmp.display()))?;
    mount_tmpfs(&tmp, false)?;
    bound.push(tmp);
    make_dev(root, bound)?;
    // The partitions the module named, bound in where a program looks for
    // them. None of the phone's block devices is in reach of a module that
    // named none, so what it can change is what it asked for: a module that
    // never said it works on partitions cannot reach one by accident.
    for name in block {
        if name == "*" {
            give(root, Path::new("/dev/block"), "dev/block", true, bound)?;
            break;
        }
        let from = Path::new("/dev/block").join(name);
        anyhow::ensure!(from.exists(), "no partition called {name} under /dev/block");
        give_node(root, &from, &format!("dev/block/{name}"), bound)?;
    }
    for name in BOUND {
        // The kernel's own folders, as the phone keeps them: a program built
        // for a phone reads them, and writes to none of them.
        give(root, &Path::new("/").join(name), name, false, bound)?;
    }
    give(root, Path::new(STORAGE), "sdcard", access != Access::Readonly, bound)?;
    // A folder of its own, where what one module keeps another cannot read:
    // made for it here, and bound where it alone looks. A module given
    // nothing of the storage still has somewhere of its own to write.
    let own = Path::new(skyward_addon::PRIVATE).join(id);
    fs::create_dir_all(&own).with_context(|| format!("make {}", own.display()))?;
    give(root, &own, "private", true, bound)?;
    // The phone's own resolver keeps the names it looks up in a file, and a
    // module reaching out needs the same one: read-only, never written.
    let etc = root.join("etc");
    fs::create_dir_all(&etc).with_context(|| format!("make {}", etc.display()))?;
    for name in ["resolv.conf", "hosts"] {
        give_file(root, &Path::new("/etc").join(name), &format!("etc/{name}"), bound)?;
    }
    if access == Access::Full {
        give(root, Path::new("/data"), "data", true, bound)?;
        for name in PHONE {
            let from = Path::new("/").join(name);
            if from.is_dir() {
                give(root, &from, name, true, bound)?;
            }
        }
    }
    Ok(())
}

/// Bind the phone's `from` into the module's folder as `name`, making the
/// place for it there, and read-only where `writable` is not.
fn give(root: &Path, from: &Path, name: &str, writable: bool, bound: &mut Vec<PathBuf>) -> Result<()> {
    if !from.exists() {
        return Ok(());
    }
    let into = root.join(name);
    fs::create_dir_all(&into).with_context(|| format!("make {}", into.display()))?;
    bind(from, &into)?;
    bound.push(into.clone());
    if !writable {
        read_only(&into)?;
    }
    Ok(())
}

/// Put the phone's `from` in the module's folder as the node `name`, to be
/// read and written: the place is made as an empty file first, since what is
/// bound over it is a device and not a folder.
fn give_node(root: &Path, from: &Path, name: &str, bound: &mut Vec<PathBuf>) -> Result<()> {
    let into = root.join(name);
    if let Some(dir) = into.parent() {
        fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    }
    if !into.exists() {
        fs::write(&into, []).with_context(|| format!("make {}", into.display()))?;
    }
    bind(from, &into)?;
    bound.push(into);
    Ok(())
}

/// Put the phone's `from` in the module's folder as the file `name`, where
/// the phone has one: read-only, so that what it says is the phone's own.
fn give_file(root: &Path, from: &Path, name: &str, bound: &mut Vec<PathBuf>) -> Result<()> {
    if !from.is_file() {
        return Ok(());
    }
    let into = root.join(name);
    if let Some(dir) = into.parent() {
        fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    }
    if !into.is_file() {
        fs::write(&into, []).with_context(|| format!("make {}", into.display()))?;
    }
    bind(from, &into)?;
    bound.push(into.clone());
    read_only(&into)?;
    Ok(())
}

/// The folder `found` alone may write, below [`skyward_addon::PRIVATE`]:
/// named for the module, and made where the sandbox binds it.
#[cfg(target_os = "android")]
/// Where a module's own folder lives on the host, for what the host reads
/// back from it. Inside the module's world the same folder is `/private`.
pub fn private_of(found: &Found) -> PathBuf {
    let name = found.at.file_name().map_or_else(|| "module".to_string(), |name| name.to_string_lossy().to_string());
    Path::new(skyward_addon::PRIVATE).join(name)
}

/// Make the module's `dev` a memory of its own, carrying the four devices a
/// program opens without asking: memory, so that the nodes work where the
/// folder it sits in would not carry them.
fn make_dev(root: &Path, bound: &mut Vec<PathBuf>) -> Result<()> {
    let dev = root.join("dev");
    fs::create_dir_all(&dev).with_context(|| format!("make {}", dev.display()))?;
    // The four device nodes below are made here, so this memory must
    // allow devices; the other two memories carry no nodes.
    mount_tmpfs(&dev, true)?;
    bound.push(dev.clone());
    for (name, major, minor) in MADE {
        let at = dev.join(name);
        let at_c = CString::new(at.as_os_str().as_bytes()).context("a path holds a zero")?;
        let made = unsafe { libc::mknod(at_c.as_ptr(), libc::S_IFCHR | 0o666, libc::makedev(major, minor)) };
        if made != 0 {
            return Err(io::Error::last_os_error()).with_context(|| format!("make the device {}", at.display()));
        }
    }
    let shm = dev.join("shm");
    fs::create_dir_all(&shm).with_context(|| format!("make {}", shm.display()))?;
    mount_tmpfs(&shm, false)?;
    bound.push(shm);
    Ok(())
}

fn mount_tmpfs(at: &Path, devices: bool) -> Result<()> {
    let at_c = CString::new(at.as_os_str().as_bytes()).context("a path holds a zero")?;
    let kind = CString::new("tmpfs").expect("a name holds no zero");
    let options = CString::new("mode=755").expect("an option holds no zero");
    let flags = libc::MS_NOSUID | if devices { 0 } else { libc::MS_NODEV };
    let went = unsafe {
        libc::mount(kind.as_ptr(), at_c.as_ptr(), kind.as_ptr(), flags, options.as_ptr().cast())
    };
    if went != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("mount memory at {}", at.display()));
    }
    Ok(())
}

fn bind(from: &Path, to: &Path) -> Result<()> {
    let from_c = CString::new(from.as_os_str().as_bytes()).context("a path holds a zero")?;
    let to_c = CString::new(to.as_os_str().as_bytes()).context("a path holds a zero")?;
    let went = unsafe {
        libc::mount(from_c.as_ptr(), to_c.as_ptr(), std::ptr::null(), libc::MS_BIND | libc::MS_REC, std::ptr::null())
    };
    if went != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("bind {} into {}", from.display(), to.display()));
    }
    Ok(())
}

/// Have what was bound at `at` read and not written: a bind of its own,
/// turned to read-only where it stands and in everything mounted inside it.
/// Without the recursion a folder bound whole keeps its own submounts
/// writable, which is how `/sys` stayed open under a read-only `/sys`.
fn read_only(at: &Path) -> Result<()> {
    let at_c = CString::new(at.as_os_str().as_bytes()).context("a path holds a zero")?;
    let flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_REC;
    let went = unsafe { libc::mount(std::ptr::null(), at_c.as_ptr(), std::ptr::null(), flags, std::ptr::null()) };
    if went != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("make {} read-only", at.display()));
    }
    Ok(())
}

fn unbind(at: &Path) -> Result<()> {
    let at_c = CString::new(at.as_os_str().as_bytes()).context("a path holds a zero")?;
    let went = unsafe { libc::umount2(at_c.as_ptr(), libc::MNT_DETACH) };
    if went != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("unbind {}", at.display()));
    }
    Ok(())
}

fn give_back(bound: &mut Vec<PathBuf>) {
    // In the order they were made, and back out of it: what was mounted on
    // top of what has to go first.
    for at in bound.drain(..).rev() {
        let _ = unbind(&at);
    }
}

/// A line about a module, kept where it can be read after the phone has
/// been restarted: a module that takes the computer's link with it leaves
/// nothing on a terminal, and the kernel's log goes with the restart.
pub fn noted(line: &str) {
    let _ = skyward_sys::kmsg(line);
    // The log lives with the recovery's other logs, not at the storage's
    // top: making the folder first lets the first line of the first module
    // be kept there too.
    if let Err(e) = fs::create_dir_all(Path::new(NOTES).parent().expect("a log has a folder")) {
        let _ = skyward_sys::kmsg(&format!("cannot make the logs folder: {e}"));
        return;
    }
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(NOTES) {
        let _ = writeln!(log, "{line}");
    }
}

/// Where those lines are kept, with the recovery's other logs.
const NOTES: &str = "/data/media/0/Skyward/logs/modules.log";

/// What a module tells the page while it runs, and how it ended.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Telling {
    /// A line it printed, or one it said of a failure.
    Line(String),
    /// The picture it left for the page, or why it could not be read.
    Drawn(Result<Vec<u8>, String>),

    /// A frame of raw pixels it drew while running: the page draws them as
    /// they came, without decoding a picture first.
    Frame(skyward_addon::frame::Frame),

    /// The page it says holds, for Skyward to lay out in its own rows.
    Page(skyward_addon::page::Page),

    /// It ended: with this code, or with none of its own where it was
    /// stopped by a signal.
    Ended(Option<i32>),
}


/// A module running on a thread of its own, so that the page draws while it
/// runs and can stop it: what it prints is told as it is printed, and the
/// page reads that.
#[cfg(target_os = "android")]
pub struct Session {
    /// The group it leads, once it is running, so that it can be stopped
    /// before its thread has ended.
    pid: Arc<AtomicI32>,
    /// Whether it is to be stopped, read by the thread when it starts: a
    /// module stopped before it was running is killed as soon as it is.
    stopping: Arc<AtomicBool>,
    worker: skyward_sys::worker::Worker<Telling>,
    /// The socket the module talks over, once it is running: the page sends
    /// its events on it and asks it to stop on it. Zero until it has
    /// started, and a send before then does nothing.
    socket: Arc<AtomicI32>,
}

/// Whether the process group leader is still the process we started. A
/// pidfd keeps a reused PID from being mistaken for the old module.
#[cfg(target_os = "android")]
fn module_alive(pid: i32) -> bool {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    if fd >= 0 {
        unsafe { libc::close(fd as libc::c_int) };
        return true;
    }
    matches!(io::Error::last_os_error().raw_os_error(), Some(libc::ENOSYS) | Some(libc::EINVAL))
        && unsafe { libc::kill(pid, 0) == 0 }
}

/// Stop the group a module ran in, and only that group.
#[cfg(target_os = "android")]
pub(crate) fn kill_module_group(pid: i32) {
    if pid > 0 && module_alive(pid) {
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
}

#[cfg(target_os = "android")]
impl Session {
    /// Run the module called `id`, telling the page what it prints.
    pub fn start(id: String, args: Vec<String>, config: std::collections::BTreeMap<String, String>) -> Result<Session> {
        let pid = Arc::new(AtomicI32::new(0));
        let stopping = Arc::new(AtomicBool::new(false));
        let socket = Arc::new(AtomicI32::new(0));
        let (mine, stop, link) = (Arc::clone(&pid), Arc::clone(&stopping), Arc::clone(&socket));
        let worker = skyward_sys::worker::Worker::start("module", move |tell| {
            telling(&id, &args, &config, &mine, &stop, &link, &tell);
        })?;
        Ok(Session { pid, stopping, worker, socket })
    }

    /// Send one event to a module: a touch, a key, or something a page of
    /// Skyward's own said. The socket keeps them in order and keeps each
    /// whole, so a module never reads half of one.
    pub fn send_event(&self, line: &str) {
        let socket = self.socket.load(Ordering::SeqCst);
        if socket > 0 {
            let _ = send_message(socket, &skyward_addon::wire::Message::Event(line.to_string()));
        }
    }

    /// Readable while the module has something to say.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// What it said since the last call.
    pub fn told(&self) -> Vec<Telling> {
        self.worker.events()
    }

    /// Whether it has ended and been heard.
    pub fn ended(&self) -> bool {
        self.worker.ended()
    }

    /// Ask it to stop, and stop it where it stands once its time is up.
    ///
    /// It is asked first, so that a module writing a file or a partition can
    /// close what it opened; one that never looks is stopped anyway, from a
    /// thread of its own so that the page is not held while it finishes.
    pub fn stop(&self) {
        if self.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        let socket = self.socket.load(Ordering::SeqCst);
        if socket > 0 {
            let _ = send_message(socket, &skyward_addon::wire::Message::Stop);
        }
        let pid = self.pid.load(Ordering::SeqCst);
        if pid <= 0 {
            return;
        }
        let live = Arc::clone(&self.pid);
        std::thread::spawn(move || {
            std::thread::sleep(STOP_GRACE);
            if live.load(Ordering::SeqCst) == pid {
                kill_module_group(pid);
            }
        });
    }

    /// Stop it where it stands, with no time to finish: for a page that is
    /// being left, where nothing waits for it.
    fn kill(&self) {
        kill_module_group(self.pid.load(Ordering::SeqCst));
    }
}

#[cfg(target_os = "android")]
impl Drop for Session {
    fn drop(&mut self) {
        // A module still running goes with the page that ran it, and goes
        // now: what is dropped is not waited for.
        self.stopping.store(true, Ordering::SeqCst);
        self.kill();
        // The page held a duplicate of the socket: close it here, after
        // every send is done, so its number cannot be reused underneath one.
        let socket = self.socket.swap(0, Ordering::SeqCst);
        if socket > 0 {
            unsafe { libc::close(socket) };
        }
    }
}

/// The modules that ask to be run as Skyward comes up, and are allowed to:
/// ready, declared `on_boot`, and not one the owner turned off. Each comes
/// with the settings its page would give it, so a hook reads the same values
/// as a run from the page.
#[cfg(target_os = "android")]
pub fn boot_modules(off: &std::collections::BTreeSet<String>, values: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>) -> Vec<(String, std::collections::BTreeMap<String, String>)> {
    skyward_addon::all()
        .into_iter()
        .filter(|found| found.state == skyward_addon::State::Ready)
        .filter(|found| found.manifest.as_ref().is_some_and(|m| m.has_hook("on_boot")))
        .filter(|found| !off.contains(found.name()))
        .map(|found| {
            let id = found.name().to_string();
            let config = values.get(&id).cloned().unwrap_or_default();
            (id, config)
        })
        .collect()
}

/// What a module that ran away from the page asked for itself: whether it
/// is to be run again when it ends, how long to wait first, and how many
/// times at most. None for a module that asked for nothing, or is no longer
/// there — one that was taken away is not started again.
#[cfg(target_os = "android")]
pub fn supervise_of(id: &str) -> Option<(skyward_addon::Restart, std::time::Duration, u32)> {
    let found = find(id).ok()?;
    let manifest = found.manifest?;
    let policy = manifest.supervise;
    if policy.restart == skyward_addon::Restart::Never {
        return None;
    }
    Some((policy.restart, std::time::Duration::from_millis(manifest.wait()), policy.most))
}

/// A module running as a hook, away from the page: what it prints goes to
/// the kernel log, and the worker is kept until the module has ended.
#[cfg(target_os = "android")]
pub struct Hook {
    worker: skyward_sys::worker::Worker<Telling>,
}

/// The same where nothing can be run as a hook: the pages hold one list of
/// them whichever system they are built for, and here it stays empty.
#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
pub struct Hook;

#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
impl Hook {
    pub fn fd(&self) -> std::os::fd::RawFd {
        -1
    }

    pub fn told(&self) -> Vec<Telling> {
        Vec::new()
    }

    pub fn ended(&self) -> bool {
        true
    }
}

#[cfg(target_os = "android")]
impl Hook {
    /// Run `id` in the background with `config`, sending what it prints to
    /// the log rather than to a page.
    pub fn start(id: String, config: std::collections::BTreeMap<String, String>) -> Result<Hook> {
        let worker = skyward_sys::worker::Worker::<Telling>::start("hook", move |tell| {
            let pid = std::sync::atomic::AtomicI32::new(0);
            let stopping = std::sync::atomic::AtomicBool::new(false);
            let socket = std::sync::atomic::AtomicI32::new(0);
            telling(&id, &[], &config, &pid, &stopping, &socket, &tell);
        })?;
        Ok(Hook { worker })
    }

    /// Readable while the module has something to say.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// What it said since the last call.
    pub fn told(&self) -> Vec<Telling> {
        self.worker.events()
    }

    /// Whether it has ended and been heard.
    pub fn ended(&self) -> bool {
        self.worker.ended()
    }
}

/// What the module's thread does: start it, read what it prints, and read
/// the picture it left once it has ended.
#[cfg(target_os = "android")]
fn telling(
    id: &str,
    args: &[String],
    config: &std::collections::BTreeMap<String, String>,
    pid: &AtomicI32,
    stopping: &AtomicBool,
    socket: &AtomicI32,
    tell: &skyward_sys::worker::Teller<Telling>,
) {
    use skyward_addon::wire::Message;

    let found = match find(id) {
        Ok(found) => found,
        Err(e) => {
            tell.tell(Telling::Line(format!("{e:#}")));
            tell.tell(Telling::Ended(None));
            return;
        }
    };
    // A picture left by an earlier run is not this one's: a module the
    // image carries cannot write into its own folder, so it leaves one in
    // the folder it alone may write instead.
    let picture = world_of(&found).unwrap_or_else(|_| found.at.clone()).join(skyward_addon::PICTURE);
    let kept = private_of(&found).join("screen.png");
    let _ = fs::remove_file(&picture);
    let _ = fs::remove_file(&kept);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut started = match Run::start(&found, &words, config, PANEL.get().copied()) {
        Ok(run) => run,
        Err(e) => {
            tell.tell(Telling::Line(format!("{e:#}")));
            tell.tell(Telling::Ended(None));
            return;
        }
    };
    pid.store(started.pid() as i32, Ordering::SeqCst);
    // Let the watchdog know this group is live, so a module that starves the
    // main loop can still be stopped from outside it.
    crate::watchdog::guard(started.pid() as i32);
    let talk = started.channel.socket;
    // The run closes its own descriptor when it ends. The page keeps a
    // duplicate pointing at the same socket, so a late send fails harmlessly
    // instead of going to an unrelated file that reused the number.
    let held = unsafe { libc::dup(talk) };
    socket.store(if held >= 0 { held } else { 0 }, Ordering::SeqCst);
    if stopping.load(Ordering::SeqCst) {
        kill_module_group(started.pid() as i32);
    }
    let topics = found.manifest.as_ref().map(|manifest| manifest.topics.clone()).unwrap_or_default();
    talkers().push((found.name().to_string(), talk, topics));
    let mut canvas: Vec<u8> = Vec::new();
    // A page needs no more frames than it can show in a second. Frames
    // arriving faster are still taken out of the buffer, so the module's
    // count of what was read stays right, but the page is not redrawn for
    // each of them.
    let fps = found.manifest.as_ref().map_or(0, |manifest| manifest.fps).min(240);
    let gap = if fps > 0 {
        std::time::Duration::from_secs_f64(1.0 / fps as f64)
    } else {
        std::time::Duration::ZERO
    };
    let mut last_frame = std::time::Instant::now();
    let mut out = started.out();
    let mut buf = vec![0u8; skyward_addon::wire::MOST_MESSAGE];
    loop {
        let mut fds = [
            libc::pollfd { fd: talk, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: out.as_ref().map_or(-1, |reader| reader.get_ref().as_raw_fd()), events: libc::POLLIN, revents: 0 },
        ];
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, 200) };
        if ready < 0 {
            break;
        }
        if fds[0].revents & libc::POLLIN != 0 {
            loop {
                let got = unsafe { libc::recv(talk, buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) };
                if got <= 0 {
                    break;
                }
                let Some(message) = Message::decode(&buf[..got as usize]) else { continue };
                match message {
                    Message::Log(line) => {
                        tell.tell(Telling::Line(line));
                    }
                    Message::Page(page) => {
                        // A page past what a page may hold is refused whole:
                        // the module is told, rather than seeing half of it.
                        match page.fits() {
                            true => tell.tell(Telling::Page(page)),
                            false => tell.tell(Telling::Line("page: longer than a page may be".to_string())),
                        };
                    }
                    Message::Frame { seq, rect } => {
                        if let Some(frame) = drawn(&started, &mut canvas, seq, rect) {
                            // The page shows every frame it is given: one it
                            // skipped would go on pointing into a buffer the
                            // module is free to draw over next. What it can
                            // slow down is the count of frames taken, which
                            // the module reads to see how far ahead it is.
                            tell.tell(Telling::Frame(frame));
                            if last_frame.elapsed() >= gap {
                                last_frame = std::time::Instant::now();
                                consumed_to(&started, seq);
                            }
                        }
                    }
                    Message::Request { id, service, ask } => {
                        let answer = answer_request(&found, &service, &ask, config);
                        let _ = send_message(talk, &reply(id, answer));
                    }
                    Message::Call { id, module, args } => {
                        let answer = answer_call(&found, &module, &args, 0);
                        let _ = send_message(talk, &reply(id, answer));
                    }
                    Message::Publish { topic, line } => {
                        if let Err(why) = answer_publish(&found, &topic, &line) {
                            tell.tell(Telling::Line(format!("pub: {why:#}")));
                        }
                    }
                    _ => {}
                }
            }
        }
        if fds[1].revents != 0 {
            let mut line = String::new();
            match out.as_mut().map_or(Ok(0), |reader| reader.read_line(&mut line)) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    tell.tell(Telling::Line(line.trim_end_matches('\n').to_string()));
                }
            }
        }
    }
    // Remember the pid before wait() consumes `started`, so the watchdog
    // can be told this group is no longer live.
    let ended_pid = started.pid() as i32;
    let status = started.wait();
    crate::watchdog::unguard(ended_pid);
    let left = if picture.is_file() {
        Some(fs::read(&picture).map_err(|e| format!("{e}")))
    } else if kept.is_file() {
        Some(fs::read(&kept).map_err(|e| format!("{e}")))
    } else {
        None
    };
    if let Some(left) = left {
        tell.tell(Telling::Drawn(left));
    }
    let code = status.as_ref().ok().and_then(|status| status.code());
    if let Err(e) = &status {
        tell.tell(Telling::Line(format!("{e:#}")));
    }
    talkers().retain(|(who, _, _)| who != found.name());
    pid.store(0, Ordering::SeqCst);
    tell.tell(Telling::Ended(code));
}

/// Say how many frames the page has taken, at the rate the module asked
/// for. A module that draws faster sees its own `behind` grow and draws
/// less: the page stays in charge of the pace without holding a frame that
/// has already been passed over.
#[cfg(target_os = "android")]
fn consumed_to(run: &Run, seq: u64) {
    use std::os::unix::fs::FileExt;
    let Some(file) = run.channel.frame.as_ref() else { return };
    let mut head = [0u8; 32];
    if file.read_exact_at(&mut head, 0).is_ok() {
        skyward_addon::wire::set_consumed(&mut head, seq);
        let _ = file.write_all_at(&head, 0);
    }
}

/// The modules running, and the socket each is reached on.
#[cfg(target_os = "android")]
fn talkers() -> std::sync::MutexGuard<'static, Vec<(String, RawFd, Vec<String>)>> {
    TALKERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Put the rectangle a module just drew into the frame the page shows, and
/// hand over the whole frame: a module that redraws one line sends one
/// line, and the page still gets a frame it can draw as it stands.
#[cfg(target_os = "android")]
fn drawn(run: &Run, canvas: &mut Vec<u8>, seq: u64, rect: skyward_addon::wire::Rect) -> Option<skyward_addon::frame::Frame> {
    use std::os::unix::fs::FileExt;

    let (file, shape) = run.channel.frames()?;
    if !rect.fits(shape.width, shape.height) {
        return None;
    }
    let stride = shape.stride();
    let whole = stride * shape.height as usize;
    let base = skyward_addon::wire::FRAME_HEAD + skyward_addon::wire::slot_of(seq) * shape.slot();
    if rect.is_whole(shape.width, shape.height) {
        // The whole of what the module drew is already in shared memory:
        // the page points into it, and no pixel is copied here or in the
        // thread that hands it over.
        let map = run.channel.map.as_ref()?;
        let pixels = skyward_addon::frame::Pixels::mapped(Arc::clone(map), base, whole)?;
        return Some(skyward_addon::frame::Frame { width: shape.width, height: shape.height, rgba: pixels });
    }
    // A rectangle leaves the rest of the frame as it was, so the whole
    // frame is put together here before the page is shown it.
    if canvas.len() != whole {
        canvas.resize(whole, 0);
    }
    let mut row = vec![0u8; rect.w as usize * 4];
    for down in 0..rect.h as usize {
        let from = base + (rect.y as usize + down) * stride + rect.x as usize * 4;
        file.read_exact_at(&mut row, from as u64).ok()?;
        let to = (rect.y as usize + down) * stride + rect.x as usize * 4;
        canvas[to..to + row.len()].copy_from_slice(&row);
    }
    Some(skyward_addon::frame::Frame {
        width: shape.width,
        height: shape.height,
        rgba: skyward_addon::frame::Pixels::owned(canvas.clone()),
    })
}

/// How long a module has to stop of its own accord after being asked,
/// before it is stopped where it stands. Long enough for a file to be
/// closed and a partition unmounted, short enough that a module that never
/// looks does not hold the page.
#[cfg(target_os = "android")]
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// The version of every service this build answers at. A module written
/// against a newer one is refused rather than answered with something it
/// does not expect.
#[cfg(target_os = "android")]
const SERVICE_VERSION: u32 = 1;

/// The services this build answers, and the version of each: what
/// `host.services` says when a module asks what is here.
#[cfg(target_os = "android")]
const SERVICES: [(&str, u32); 4] = [
    ("host.paths", 1),
    ("host.services", 1),
    ("host.setting", 1),
    ("host.time", 1),
];

/// How many modules deep a call may go. A module that calls one that calls
/// it back would otherwise run until the phone runs out of memory, so the
/// chain is cut and the caller is told.
#[cfg(target_os = "android")]
const CALL_DEPTH: u32 = 4;

/// How long a called module may take to answer before it is given up: long
/// enough for real work, short enough that a stuck one does not hold the
/// caller for ever.
#[cfg(target_os = "android")]
const CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Answer one call: read who is wanted and with what words, make sure the
/// caller named it in `calls`, run it to its end, and leave what it printed
/// where the caller reads answers. A call to a module not named is refused.
///
/// `depth` is how many modules deep this call already is: a module that
/// calls one that calls it back is stopped at [`CALL_DEPTH`] rather than
/// run until the phone runs out of memory.
#[cfg(target_os = "android")]
fn answer_call(caller: &Found, module: &str, args: &[String], depth: u32) -> Result<String> {
    use skyward_addon::wire::Message;

    let manifest = caller.manifest.as_ref().context("the caller says nothing about itself")?;
    anyhow::ensure!(manifest.may_call(module), "{} did not name {} in calls", caller.name(), module);
    let target = find(module)?;
    anyhow::ensure!(target.state == skyward_addon::State::Ready, "{module} cannot be run");
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let config = std::collections::BTreeMap::new();
    let mut run = Run::start(&target, &words, &config, PANEL.get().copied())?;
    let talk = run.channel.socket;
    let mut out = run.out();
    let mut buf = vec![0u8; skyward_addon::wire::MOST_MESSAGE];
    let mut answer = String::new();
    let started = std::time::Instant::now();
    loop {
        let mut fds = [
            libc::pollfd { fd: talk, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: out.as_ref().map_or(-1, |reader| reader.get_ref().as_raw_fd()), events: libc::POLLIN, revents: 0 },
        ];
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, 200) };
        if ready < 0 {
            break;
        }
        if fds[0].revents & libc::POLLIN != 0 {
            loop {
                let got = unsafe { libc::recv(talk, buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) };
                if got <= 0 {
                    break;
                }
                let Some(message) = Message::decode(&buf[..got as usize]) else { continue };
                match message {
                    Message::Log(line) => {
                        answer.push_str(&line);
                        answer.push('\n');
                    }
                    // A module called may call another in turn, or ask for a
                    // service of Skyward's own: both are answered while it
                    // waits, rather than after it has given up waiting.
                    Message::Request { id, service, ask } => {
                        let said = answer_request(&target, &service, &ask, &config);
                        let _ = send_message(talk, &reply(id, said));
                    }
                    Message::Call { id, module, args } => {
                        let said = match depth + 1 >= CALL_DEPTH {
                            true => Err(anyhow!("called too deeply")),
                            false => answer_call(&target, &module, &args, depth + 1),
                        };
                        let _ = send_message(talk, &reply(id, said));
                    }
                    _ => {}
                }
            }
        }
        if fds[1].revents != 0 {
            let mut line = String::new();
            match out.as_mut().map_or(Ok(0), |reader| reader.read_line(&mut line)) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    answer.push_str(line.trim_end_matches('\n'));
                    answer.push('\n');
                }
            }
        }
        if started.elapsed() >= CALL_TIMEOUT {
            break;
        }
    }
    let _ = run.wait();
    Ok(answer)
}

/// Answer one request: read which service is wanted and what it is asked
/// for, make sure the caller named that service, and leave the answer where
/// the caller reads it. A service the module did not name is refused, and
/// so is one this build does not have: a module learns at once that what it
/// asked for is not here, rather than waiting for an answer that never comes.
#[cfg(target_os = "android")]
fn answer_request(caller: &Found, service: &str, ask: &str, config: &std::collections::BTreeMap<String, String>) -> Result<String> {
    let manifest = caller.manifest.as_ref().context("the caller says nothing about itself")?;
    anyhow::ensure!(manifest.may_request(service, SERVICE_VERSION), "{} did not name {service} in services", caller.name());
    serve(service, ask, caller, config)
}

/// Answer one thing a module said for the modules listening to a topic:
/// check that it named the topic in `topics`, then push what it said to
/// the sockets of the modules listening now. A topic is what is said while
/// a module listens, not a folder that fills up for one that is not there.
/// A module that says something on a topic it never named is refused, so
/// nothing reaches a module that did not ask for it.
#[cfg(target_os = "android")]
fn answer_publish(speaker: &Found, topic: &str, line: &str) -> Result<()> {
    anyhow::ensure!(!topic.is_empty(), "said nothing of a topic");
    // A topic reaches the modules that asked for it and no others, and is
    // held to the letters a name may be made of: what a module says is
    // never a way to reach one that did not listen.
    anyhow::ensure!(
        topic.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'),
        "no topic called {topic}"
    );
    let manifest = speaker.manifest.as_ref().context("the speaker says nothing about itself")?;
    anyhow::ensure!(manifest.topics.iter().any(|named| named == topic), "{} did not name {topic} in topics", speaker.name());
    let said = skyward_addon::wire::Message::Bus { topic: topic.to_string(), line: line.to_string() };
    for (_, fd, topics) in talkers().iter() {
        if topics.iter().any(|named| named == topic) {
            let _ = send_message(*fd, &said);
        }
    }
    Ok(())
}

/// What one of Skyward's own services answers.
///
/// These are the things a module cannot work out for itself inside its own
/// folder: what time it is, and where on the phone the folders it may keep
/// things in are. A name this build does not have is refused rather than
/// answered emptily, so that a module written for a newer build says so
/// instead of carrying on with nothing.
#[cfg(target_os = "android")]
fn serve(id: &str, ask: &str, caller: &Found, config: &std::collections::BTreeMap<String, String>) -> Result<String> {
    match id {
        // The time the phone keeps, in seconds since the epoch: a recovery
        // has no clock of its own to read, and a module has less.
        "host.time" => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            Ok(format!("{}\n", now.as_secs()))
        }
        // Where a module may keep what it makes, and where it was started
        // from. Empty `ask` lists them all; a name asks for that one alone.
        "host.paths" => {
            let all = [
                ("storage", "/sdcard".to_string()),
                ("downloads", "/sdcard/Skyward/downloads".to_string()),
                ("logs", "/sdcard/Skyward/logs".to_string()),
                ("modules", skyward_addon::AT.to_string()),
                ("own", caller.at.to_string_lossy().to_string()),
                ("private", "/private".to_string()),
            ];
            let want = ask.trim();
            let mut answer = String::new();
            for (name, at) in all {
                if want.is_empty() || want == name {
                    answer.push_str(&format!("{name} {at}\n"));
                }
            }
            anyhow::ensure!(!answer.is_empty(), "no path called {want}");
            Ok(answer)
        }
        // What is here, and at what version: a module written for another
        // build asks rather than guessing at names and waiting for answers
        // that never come.
        "host.services" => {
            let mut answer = String::new();
            for (name, version) in SERVICES {
                answer.push_str(&format!("{name} {version}\n"));
            }
            Ok(answer)
        }
        // The setting the owner typed on this module's page, after the same
        // normalising the module itself was started with: a program written
        // in another language asks for it by name rather than finding it in
        // the environment by a prefix it has to know.
        "host.setting" => {
            let want = ask.trim();
            anyhow::ensure!(!want.is_empty(), "name the setting you want");
            let manifest = caller.manifest.as_ref().context("the caller says nothing about itself")?;
            anyhow::ensure!(
                manifest.config.iter().any(|field| field.key.eq_ignore_ascii_case(want)),
                "{} has no setting called {want}",
                caller.name()
            );
            let settled = manifest.settled(config);
            let value = settled
                .iter()
                .find_map(|(key, value)| key.eq_ignore_ascii_case(want).then_some(value))
                .map(String::as_str)
                .unwrap_or_default();
            Ok(format!("{value}\n"))
        }
        other => bail!("this build has no service called {other}"),
    }
}

/// Where a package is taken apart before it is put beside the recovery.
///
/// This is the recovery's own storage, not the shell's temporary folder:
/// unpacking a browser package writes more than fourteen thousand files,
/// and the recovery's domain is not welcome to write under
/// `shell_data_file`. Staging and modules also share one filesystem here,
/// so putting a package in place is a rename rather than a copy.
#[cfg(target_os = "android")]
const STAGING: &str = "/data/media/0/Skyward/.staging";

/// The most of a manifest Skyward reads, whether it is looking at a zip or
/// importing one. A file claiming more than this is not a module.
#[cfg(target_os = "android")]
const MANIFEST_CAP: u64 = skyward_addon::MANIFEST_CAP;

/// What a zip is, so that opening one from a folder does the right thing.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageKind {
    /// A module: it carries a `main.json` saying what it is.
    Module,
    /// An update for the phone: it carries what an installer needs.
    Update,
    /// Anything else: files to be taken out where the zip was found.
    Archive,
}

/// One entry of a zip, as the page shows it.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// The name as the archive keeps it, with its folders.
    pub name: String,
    /// Bytes the file holds when it is taken out.
    pub size: u64,
    /// A folder, which holds no data of its own.
    pub folder: bool,
}

/// What `path` is, and what it holds, read once from its central directory.
///
/// A package of fifteen thousand files costs one walk of the directory at
/// the archive's end and nothing else: the names and sizes are there, and
/// no file's data is touched. The file is read through a buffer, since the
/// directory is walked field by field and every read would otherwise be
/// its own ask of the storage.
#[cfg(target_os = "android")]
pub fn package(path: &Path) -> Result<(PackageKind, Vec<ArchiveEntry>)> {
    use std::io::Read;

    let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut archive = zip::ZipArchive::new(BufReader::with_capacity(64 * 1024, file))
        .with_context(|| format!("read {}", path.display()))?;
    let mut entries = Vec::with_capacity(archive.len());
    let mut update = false;
    let mut module = false;
    for index in 0..archive.len() {
        let name = archive.name_for_index(index).unwrap_or_default().to_string();
        let folder = name.ends_with('/');
        // A module is what its manifest says, read within bounds. The whole
        // directory is still walked, so a package holding both a manifest
        // and an updater is named one way whatever order its entries have.
        if name == "main.json" || (name.ends_with("/main.json") && name.matches('/').count() == 1) {
            let mut entry = archive.by_index(index)?.take(MANIFEST_CAP);
            let mut text = String::new();
            let _ = entry.read_to_string(&mut text);
            if serde_json::from_str::<skyward_addon::Manifest>(&text).is_ok() {
                module = true;
            }
        }
        if name == "payload.bin" || name.ends_with("updater-script") || name.ends_with("update-binary") {
            update = true;
        }
        // The size is in the directory already read: the raw entry takes it
        // from there without seeking to that file's own header.
        let size = if folder { 0 } else { archive.by_index_raw(index).map(|entry| entry.size()).unwrap_or(0) };
        entries.push(ArchiveEntry { name, size, folder });
    }
    if module {
        return Ok((PackageKind::Module, Vec::new()));
    }
    Ok((if update { PackageKind::Update } else { PackageKind::Archive }, entries))
}

/// Refuse a path that runs through a link already in `root`: a file must
/// never be written through a link an earlier entry put down.
#[cfg(target_os = "android")]
fn refuse_links(root: &Path, at: &Path) -> Result<()> {
    let rest = at.strip_prefix(root).unwrap_or(at);
    let mut walk = root.to_path_buf();
    for part in rest.components() {
        walk.push(part);
        match fs::symlink_metadata(&walk) {
            Ok(meta) if meta.file_type().is_symlink() => {
                bail!("{} is a link and cannot be written through", walk.display())
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("look at {}", walk.display())),
        }
    }
    Ok(())
}

/// Take a zip apart in `staging`, in this process.
///
/// A browser package carries more than fourteen thousand files, many of
/// them links. Starting another program to unpack it depends on that
/// program's name being found and its domain being able to write here;
/// doing it here needs neither. A link is made as a link, which a rootfs
/// needs to run, rather than as a file holding the link's target.
#[cfg(target_os = "android")]
fn unpack_zip(path: &Path, staging: &Path) -> Result<()> {
    use std::io::Read;
    use std::os::unix::fs::{symlink, PermissionsExt};

    let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file)).with_context(|| format!("read {}", path.display()))?;
    // Links are put down only after every file has been written, so no
    // later entry can follow one out of the staging folder.
    let mut links: Vec<(PathBuf, String)> = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).with_context(|| format!("read file {index} of {}", path.display()))?;
        let name = entry.name().to_string();
        // Names out of an archive are never paths to trust.
        anyhow::ensure!(
            !name.is_empty()
                && !name.starts_with('/')
                && !name.contains('\\')
                && !name.split('/').any(|part| part == ".."),
            "bad filename {name}"
        );
        let out = staging.join(&name);
        refuse_links(staging, &out)?;
        if name.ends_with('/') {
            fs::create_dir_all(&out).with_context(|| format!("make {}", out.display()))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
        }
        let mode = entry.unix_mode().unwrap_or(0o644) & 0o777;
        if entry.unix_mode().is_some_and(|had| had & 0o170000 == 0o120000) {
            let mut target = String::new();
            entry.read_to_string(&mut target).with_context(|| format!("read link {name}"))?;
            links.push((out, target));
            continue;
        }
        let mut made = fs::File::create(&out).with_context(|| format!("make {}", out.display()))?;
        io::copy(&mut entry, &mut made).with_context(|| format!("write {}", out.display()))?;
        fs::set_permissions(&out, fs::Permissions::from_mode(mode))
            .with_context(|| format!("set the mode of {}", out.display()))?;
    }
    for (out, target) in links {
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
        }
        refuse_links(staging, &out)?;
        symlink(&target, &out).with_context(|| format!("link {} to {target}", out.display()))?;
    }
    Ok(())
}

/// Put the package at `path` beside the recovery as a module, named by what
/// it calls itself: taken apart in a folder of its own first, looked at
/// there, and moved into place only once it says what it is.
#[cfg(target_os = "android")]
pub fn import(path: &Path) -> Result<(String, Imported)> {
    let staging = Path::new(STAGING);
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).with_context(|| format!("make {}", staging.display()))?;
    let zipped = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    if zipped {
        unpack_zip(path, staging)?;
    } else {
        // Keep what the unpacker said: an exit status alone leaves no way
        // to tell a broken archive from a file it could not write.
        let args: Vec<&std::ffi::OsStr> = vec!["xzf".as_ref(), path.as_os_str(), "-C".as_ref(), staging.as_os_str()];
        let done = Command::new("tar")
            .args(&args)
            .output()
            .with_context(|| format!("take tar to {}", path.display()))?;
        if !done.status.success() {
            let mut said = String::from_utf8_lossy(&done.stderr).trim().to_string();
            if said.is_empty() {
                said = String::from_utf8_lossy(&done.stdout).trim().to_string();
            }
            bail!("tar ended with {}: {}", done.status, if said.is_empty() { "no reason given" } else { &said });
        }
    }
    // A package may hold its module at the top or wrap it in one folder.
    let mut at = staging.to_path_buf();
    if !at.join(skyward_addon::MANIFEST).is_file() {
        let mut inner = std::fs::read_dir(&at).with_context(|| format!("read {}", at.display()))?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.is_dir() && path.join(skyward_addon::MANIFEST).is_file());
        match (inner.next(), inner.next()) {
            (Some(only), None) => at = only,
            _ => bail!("the package holds no {} at its top", skyward_addon::MANIFEST),
        }
    }
    // What was unpacked is checked before it is moved beside the
    // recovery: an archive may carry a link that leads out of the module's
    // folder, or a path that climbs above it, and neither is put where a
    // module's whole world is its own folder.
    let found = skyward_addon::inspect(&at);
    if let skyward_addon::State::Broken(why) = &found.state {
        bail!("{why}");
    }
    // A module carrying a rootfs is a whole filesystem: links are how one
    // names its programs, and they stay inside that world once entered.
    // Anywhere else a module still may not carry a link.
    let rootfs = found.manifest.as_ref().is_some_and(|manifest| manifest.rootfs_dir().is_some());
    safe_tree(&at, rootfs)?;
    let id = found.name().to_string();
    let brought = found.manifest.as_ref().map_or_else(String::new, |manifest| manifest.version.clone());
    let into = Path::new(skyward_addon::AT).join(&id);
    std::fs::create_dir_all(skyward_addon::AT).with_context(|| format!("make {}", skyward_addon::AT))?;
    // A module of that name already beside the recovery is replaced only by
    // a later one: a package is not a way to go back, and one the image
    // carries is never put aside from the shared storage.
    let mut outcome = Imported::Placed;
    if let Some(old) = skyward_addon::all().into_iter().find(|module| module.name() == id) {
        anyhow::ensure!(!old.builtin, "{id} is carried by the recovery, and is not replaced from the shared storage");
        let here = old.manifest.as_ref().map_or_else(String::new, |manifest| manifest.version.clone());
        let later = match (skyward_addon::Version::parse(&brought), skyward_addon::Version::parse(&here)) {
            (Some(brought), Some(here)) => brought > here,
            (Some(_), None) => true,
            _ => false,
        };
        if !later {
            let _ = std::fs::remove_dir_all(staging);
            return Ok((id, Imported::Kept));
        }
        // What is there is put aside rather than written over, so that a
        // package that will not go where it should leaves the phone as it
        // was.
        std::fs::create_dir_all(OLD).with_context(|| format!("make {OLD}"))?;
        let aside = Path::new(OLD).join(&id);
        let _ = std::fs::remove_dir_all(&aside);
        std::fs::rename(&into, &aside).with_context(|| format!("put {} aside", into.display()))?;
        outcome = Imported::Replaced;
    }
    if let Err(e) = std::fs::rename(&at, &into) {
        let _ = std::fs::rename(Path::new(OLD).join(&id), &into);
        return Err(e).with_context(|| format!("move {} into {}", at.display(), into.display()));
    }
    let _ = std::fs::remove_dir_all(OLD);
    let _ = std::fs::remove_dir_all(staging);
    Ok((id, outcome))
}

/// Keep modules out of the phone's media scanner. A module rootfs can carry
/// thousands of icons and wallpapers, which the gallery otherwise indexes as
/// the owner's pictures. One marker at the top of the module folder hides the
/// whole tree. Only Skyward's own module folder is touched: the owner's
/// downloads, photos and packages elsewhere stay exactly as they were.
#[cfg(target_os = "android")]
pub(crate) fn hide_modules_from_media() {
    use std::fs;
    let at = std::path::Path::new(skyward_addon::AT);
    if at.is_dir() {
        let marker = at.join(".nomedia");
        if !marker.exists() {
            let _ = fs::write(&marker, b"");
        }
    }
}

/// Where a module put aside by an import waits until the new one is in
/// place: below the recovery's own temporary folder, so that it is not found
/// as a module while it waits.
#[cfg(target_os = "android")]
const OLD: &str = "/data/local/tmp/skyward-old";

/// What became of a package put beside the recovery.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Imported {
    /// It is there now, where nothing of that name was.
    Placed,
    /// It took the place of an earlier one of the same name.
    Replaced,
    /// An earlier one was left as it was: what is beside the recovery is
    /// already this, or later.
    Kept,
}

/// Whether what was unpacked under `root` holds only what a module may
/// hold: files and folders, none of them a link, each named plainly. An
/// archive that reaches outside the folder it is unpacked into is refused
/// before any of it is moved beside the recovery.
#[cfg(target_os = "android")]
fn safe_tree(root: &Path, links_ok: bool) -> Result<()> {
    fn walk(root: &Path, at: &Path, links_ok: bool) -> Result<()> {
        let entries = fs::read_dir(at).with_context(|| format!("read {}", at.display()))?;
        for entry in entries.filter_map(|entry| entry.ok()) {
            let at = entry.path();
            let kind = entry.file_type().with_context(|| format!("know {}", at.display()))?;
            if kind.is_symlink() {
                anyhow::ensure!(links_ok, "{} is a link, which a module may not carry", at.display());
                // An absolute target is inside the rootfs once it is
                // entered; a relative one is followed from here and must
                // not climb above the root it lives in.
                let target = fs::read_link(&at).with_context(|| format!("read link {}", at.display()))?;
                if !target.is_absolute() {
                    let below = at.strip_prefix(root).unwrap_or(&at);
                    let mut level = below.components().count() as i32 - 1;
                    for part in target.components() {
                        match part {
                            std::path::Component::CurDir => {}
                            std::path::Component::ParentDir => level -= 1,
                            std::path::Component::Normal(_) => level += 1,
                            _ => bail!("{} leads out of the module", at.display()),
                        }
                    }
                    anyhow::ensure!(level >= 0, "{} leads out of the module", at.display());
                }
                continue;
            }
            anyhow::ensure!(
                kind.is_dir() || kind.is_file(),
                "{} is neither a file nor a folder",
                at.display()
            );
            if kind.is_dir() {
                walk(root, &at, links_ok)?;
            }
        }
        Ok(())
    }
    walk(root, root, links_ok)
}

/// Take the module called `id` away, whole folder and all.
#[cfg(target_os = "android")]
pub fn remove(id: &str) -> Result<()> {
    let found = find(id)?;
    if found.builtin {
        bail!("{id} is carried by the recovery and is not the owner's to take away");
    }
    let at = &found.at;
    if !at.starts_with(skyward_addon::AT) || at == Path::new(skyward_addon::AT) {
        bail!("{} is not a module's own folder", at.display());
    }
    std::fs::remove_dir_all(at).with_context(|| format!("remove {}", at.display()))?;
    Ok(())
}

/// Run a module to its end, as the terminal would: in a chroot of its own
/// folder, with the phone's folders in reach as far as its `main.json`
/// allows, printing what it prints.
pub fn run(id: &str, args: &[String]) -> Result<()> {
    let found = find(id)?;
    match &found.state {
        skyward_addon::State::Ready => {}
        skyward_addon::State::OtherApi(api) => {
            bail!("{id} is written for interface {api}, and this build offers {}", skyward_addon::API_VERSION)
        }
        skyward_addon::State::Broken(why) => bail!("{id} cannot be run: {why}"),
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut run = Run::start(&found, &args, &std::collections::BTreeMap::new(), PANEL.get().copied())?;
    // Said to the kernel log as well as to the terminal: a module that takes
    // the computer's link with it leaves nothing on a pipe, but the kernel
    // log outlives it.
    let said = format!("{id} is running as {}", run.pid());
    noted(&said);
    println!("{said}");
    if let Some(out) = run.out() {
        for line in out.lines().map_while(Result::ok) {
            println!("{line}");
        }
    }
    let status = run.wait()?;
    noted(&format!("{id} ended with {status}"));
    if !status.success() {
        bail!("{id} ended with {status}");
    }
    Ok(())
}
