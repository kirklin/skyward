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

#[cfg(target_os = "android")]
use std::os::fd::RawFd;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
#[cfg(target_os = "android")]
use std::sync::Arc;
use anyhow::{anyhow, bail, Context, Result};
use skyward_addon::{Access, Found};
use std::ffi::CString;
use std::fs;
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

/// A module running.
pub struct Run {
    child: Child,
    /// Whether it was waited for: what ended of itself is not killed as if
    /// it had been left running.
    waited: bool,
    /// Where the phone's folders were bound into the module's, to be given
    /// back when it ends.
    bound: Vec<PathBuf>,
}

impl Run {
    /// Start what `found` says to start, with `args`, in a chroot of its own
    /// folder, given as much of the phone as its `main.json` allows.
    pub fn start(found: &Found, args: &[&str], config: &std::collections::BTreeMap<String, String>) -> Result<Run> {
        let manifest = found.manifest.as_ref().ok_or_else(|| anyhow!("{} does not say what to start", found.at.display()))?;
        let entry = found.at.join(&manifest.entry);
        // Said as the module's own root sees it: what is started is looked
        // for after the chroot, where the folder is the whole world and the
        // phone's own path to it is not there.
        let inside = format!("/{}", manifest.entry);
        let mut bound = Vec::new();
        if let Err(e) = prepare(&found.at, manifest.access, &mut bound) {
            give_back(&mut bound);
            return Err(e);
        }
        let root = CString::new(found.at.as_os_str().as_bytes()).context("the folder's path holds a zero")?;
        let mut command = Command::new(&inside);
        command.args(args);
        // The values the owner set on the module's own page travel as
        // environment variables, named for the settings the module declared.
        // A module that declares nothing gets none of them.
        // A setting left untouched still reaches the module as the value
        // its manifest calls the default; otherwise a downloader with no
        // address typed would read nothing at all.
        for field in &manifest.config {
            let value = config.get(&field.key).map_or(field.default.as_str(), String::as_str);
            command.env(format!("SKYWARD_{}", field.key.to_ascii_uppercase()), value);
        }
        // What it prints is read line by line, and what it prints to its
        // error comes to the same place: a module that fails says why there.
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        // Only system calls run between the fork and the exec, on what was
        // worked out before it.
        unsafe {
            command.pre_exec(move || entered(&root));
        }
        match command.spawn() {
            Ok(child) => {
                // A group of its own, said from this side too: the kernel
                // number is not to be used until the group is there, and the
                // child may be a while before it says so itself.
                let _ = unsafe { libc::setpgid(child.id() as libc::pid_t, child.id() as libc::pid_t) };
                Ok(Run { child, waited: false, bound })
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
fn entered(root: &CString) -> io::Result<()> {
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
    Ok(())
}

/// Put the phone's own folders into the module's, as far as `access` allows:
/// memory of its own for temporary files, the four devices, the kernel's own
/// folders, and the shared storage, read-only unless the module says it
/// writes.
fn prepare(root: &Path, access: Access, bound: &mut Vec<PathBuf>) -> Result<()> {
    let tmp = root.join("tmp");
    fs::create_dir_all(&tmp).with_context(|| format!("make {}", tmp.display()))?;
    mount_tmpfs(&tmp, false)?;
    bound.push(tmp);
    make_dev(root, bound)?;
    for name in BOUND {
        // The kernel's own folders, as the phone keeps them: a program built
        // for a phone reads them, and writes to none of them.
        give(root, &Path::new("/").join(name), name, false, bound)?;
    }
    give(root, Path::new(STORAGE), "sdcard", access != Access::Readonly, bound)?;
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
/// turned to read-only where it stands.
fn read_only(at: &Path) -> Result<()> {
    let at_c = CString::new(at.as_os_str().as_bytes()).context("a path holds a zero")?;
    let flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY;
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
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(NOTES) {
        let _ = writeln!(log, "{line}");
    }
}

/// Where those lines are kept, beside the modules they are about.
const NOTES: &str = "/data/media/0/Skyward/modules.log";

/// What a module tells the page while it runs, and how it ended.
#[cfg(target_os = "android")]
pub enum Telling {
    /// A line it printed, or one it said of a failure.
    Line(String),
    /// The picture it left for the page, or why it could not be read.
    Drawn(Result<Vec<u8>, String>),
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
}

#[cfg(target_os = "android")]
impl Session {
    /// Run the module called `id`, telling the page what it prints.
    pub fn start(id: String, args: Vec<String>, config: std::collections::BTreeMap<String, String>) -> Result<Session> {
        let pid = Arc::new(AtomicI32::new(0));
        let stopping = Arc::new(AtomicBool::new(false));
        let (mine, stop) = (Arc::clone(&pid), Arc::clone(&stopping));
        let worker = skyward_sys::worker::Worker::start("module", move |tell| {
            telling(&id, &args, &config, &mine, &stop, &tell);
        })?;
        Ok(Session { pid, stopping, worker })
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

    /// Stop it, and all that it started.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let pid = self.pid.load(Ordering::SeqCst);
        if pid > 0 {
            let _ = unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
    }
}

#[cfg(target_os = "android")]
impl Drop for Session {
    fn drop(&mut self) {
        // A module still running goes with the page that ran it.
        self.stop();
    }
}

/// What the module's thread does: start it, read what it prints, and read
/// the picture it left once it has ended.
#[cfg(target_os = "android")]
fn telling(id: &str, args: &[String], config: &std::collections::BTreeMap<String, String>, pid: &AtomicI32, stopping: &AtomicBool, tell: &skyward_sys::worker::Teller<Telling>) {
    let found = match find(id) {
        Ok(found) => found,
        Err(e) => {
            tell.tell(Telling::Line(format!("{e:#}")));
            tell.tell(Telling::Ended(None));
            return;
        }
    };
    // A picture left by an earlier run is not this one's. A module whose
    // own folder is a read-only image writes its picture to the shared
    // storage instead, so both places are cleared and both are read.
    let picture = found.at.join(skyward_addon::PICTURE);
    let shared = Path::new("/sdcard/Skyward").join(skyward_addon::PICTURE);
    let _ = fs::remove_file(&picture);
    let _ = fs::remove_file(&shared);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut started = match Run::start(&found, &words, config) {
        Ok(run) => run,
        Err(e) => {
            tell.tell(Telling::Line(format!("{e:#}")));
            tell.tell(Telling::Ended(None));
            return;
        }
    };
    pid.store(started.pid() as i32, Ordering::SeqCst);
    if stopping.load(Ordering::SeqCst) {
        let _ = unsafe { libc::kill(-(started.pid() as i32), libc::SIGKILL) };
    }
    if let Some(out) = started.out() {
        for line in out.lines().map_while(Result::ok) {
            tell.tell(Telling::Line(line));
        }
    }
    let status = started.wait();
    let drawn = if picture.is_file() {
        Some(fs::read(&picture).map_err(|e| format!("{e}")))
    } else if shared.is_file() {
        Some(fs::read(&shared).map_err(|e| format!("{e}")))
    } else {
        None
    };
    if let Some(drawn) = drawn {
        tell.tell(Telling::Drawn(drawn));
    }
    let code = status.as_ref().ok().and_then(|status| status.code());
    if let Err(e) = &status {
        tell.tell(Telling::Line(format!("{e:#}")));
    }
    tell.tell(Telling::Ended(code));
}

/// Put the package at `path` beside the recovery as a module, named by what
/// it calls itself: taken apart in a folder of its own first, looked at
/// there, and moved into place only once it says what it is.
#[cfg(target_os = "android")]
pub fn import(path: &Path) -> Result<String> {
    let staging = Path::new("/data/local/tmp/skyward-addon");
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).with_context(|| format!("make {}", staging.display()))?;
    let zipped = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    let (tool, args): (&str, Vec<&std::ffi::OsStr>) = if zipped {
        ("unzip", vec!["-o".as_ref(), "-q".as_ref(), path.as_os_str(), "-d".as_ref(), staging.as_os_str()])
    } else {
        ("tar", vec!["xzf".as_ref(), path.as_os_str(), "-C".as_ref(), staging.as_os_str()])
    };
    let ended = Command::new(tool).args(&args).status().with_context(|| format!("take {tool} to {}", path.display()))?;
    if !ended.success() {
        bail!("{tool} ended with {ended}");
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
    let found = skyward_addon::inspect(&at);
    if let skyward_addon::State::Broken(why) = &found.state {
        bail!("{why}");
    }
    let id = found.name().to_string();
    if skyward_addon::all().iter().any(|there| there.name() == id) {
        bail!("a module called {id} is already on the phone");
    }
    let into = Path::new(skyward_addon::AT).join(&id);
    std::fs::create_dir_all(skyward_addon::AT).with_context(|| format!("make {}", skyward_addon::AT))?;
    std::fs::rename(&at, &into).with_context(|| format!("move {} into {}", at.display(), into.display()))?;
    let _ = std::fs::remove_dir_all(staging);
    Ok(id)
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
    let mut run = Run::start(&found, &args, &std::collections::BTreeMap::new())?;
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
