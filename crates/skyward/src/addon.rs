//! Running a module the phone's owner put beside the recovery, and seeing
//! that nothing it starts outlives the recovery.
//!
//! A module's folder becomes its whole world: the phone's `/proc` and
//! `/sys` are bound into it, since a program built for a phone expects them
//! there, its `/dev` is remade as memory carrying only the four devices a
//! program opens of its own accord, and nothing else of the phone is in
//! reach. What it starts leads a group of its own, and the kernel kills that
//! group when the thread that started it goes.

use anyhow::{anyhow, bail, Context, Result};
use skyward_addon::Found;
use std::ffi::CString;
use std::io::Write;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};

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

/// The module called `id`, as its folder stands now.
pub fn find(id: &str) -> Result<Found> {
    skyward_addon::scan(Path::new(skyward_addon::AT))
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
    /// folder.
    pub fn start(found: &Found, args: &[&str]) -> Result<Run> {
        let manifest = found.manifest.as_ref().ok_or_else(|| anyhow!("{} does not say what to start", found.at.display()))?;
        let entry = found.at.join(&manifest.entry);
        // Said as the module's own root sees it: what is started is looked
        // for after the chroot, where the folder is the whole world and the
        // phone's own path to it is not there.
        let inside = format!("/{}", manifest.entry);
        let mut bound = Vec::new();
        if let Err(e) = make_dev(&found.at, &mut bound) {
            give_back(&mut bound);
            return Err(e);
        }
        for name in BOUND {
            let into = found.at.join(name);
            if !into.is_dir() {
                continue;
            }
            let from = Path::new("/").join(name);
            if let Err(e) = bind(&from, &into) {
                give_back(&mut bound);
                return Err(e);
            }
            bound.push(into);
        }
        let root = CString::new(found.at.as_os_str().as_bytes()).context("the folder's path holds a zero")?;
        let slash = CString::new("/").expect("a slash holds no zero");
        let mut command = Command::new(&inside);
        command.args(args);
        // Only system calls run between the fork and the exec, on what was
        // worked out before it.
        unsafe {
            command.pre_exec(move || entered(&root, &slash));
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
/// strings worked out before it.
fn entered(root: &CString, slash: &CString) -> io::Result<()> {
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
    if unsafe { libc::chroot(root.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::chdir(slash.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Make the module's `dev` a memory of its own, carrying the four devices a
/// program opens without asking: memory, so that the nodes work where the
/// folder it sits in would not carry them.
fn make_dev(root: &Path, bound: &mut Vec<PathBuf>) -> Result<()> {
    let dev = root.join("dev");
    std::fs::create_dir_all(&dev).with_context(|| format!("make {}", dev.display()))?;
    mount_tmpfs(&dev)?;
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
    std::fs::create_dir_all(&shm).with_context(|| format!("make {}", shm.display()))?;
    mount_tmpfs(&shm)?;
    bound.push(shm);
    Ok(())
}

fn mount_tmpfs(at: &Path) -> Result<()> {
    let at_c = CString::new(at.as_os_str().as_bytes()).context("a path holds a zero")?;
    let kind = CString::new("tmpfs").expect("a name holds no zero");
    let options = CString::new("mode=755").expect("an option holds no zero");
    let went = unsafe {
        libc::mount(
            kind.as_ptr(),
            at_c.as_ptr(),
            kind.as_ptr(),
            libc::MS_NOSUID | libc::MS_NODEV,
            options.as_ptr().cast(),
        )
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

/// The module that draws pages: the first beside the recovery that says it
/// offers to.
#[cfg(target_os = "android")]
pub fn web() -> Result<Found> {
    skyward_addon::scan(Path::new(skyward_addon::AT))
        .into_iter()
        .find(|found| {
            found.state == skyward_addon::State::Ready
                && found.manifest.as_ref().is_some_and(|m| m.capabilities.iter().any(|c| c.as_str() == skyward_addon::RENDER_WEB))
        })
        .ok_or_else(|| anyhow!("no module beside the recovery offers to draw pages"))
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
    let into = Path::new(skyward_addon::AT).join(&id);
    if into.exists() {
        bail!("a module called {id} is already beside the recovery");
    }
    std::fs::create_dir_all(skyward_addon::AT).with_context(|| format!("make {}", skyward_addon::AT))?;
    std::fs::rename(&at, &into).with_context(|| format!("move {} into {}", at.display(), into.display()))?;
    let _ = std::fs::remove_dir_all(staging);
    Ok(id)
}

/// Take the module called `id` away, whole folder and all.
#[cfg(target_os = "android")]
pub fn remove(id: &str) -> Result<()> {
    let found = find(id)?;
    let at = &found.at;
    if !at.starts_with(skyward_addon::AT) || at == Path::new(skyward_addon::AT) {
        bail!("{} is not a module's own folder", at.display());
    }
    std::fs::remove_dir_all(at).with_context(|| format!("remove {}", at.display()))?;
    Ok(())
}

/// Run a module to its end, as the modules page would: in a chroot of its
/// own folder, with the phone's devices in reach and nothing else of it.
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
    let run = Run::start(&found, &args)?;
    // Said to the kernel log as well as to the terminal: a module that takes
    // the computer's link with it leaves nothing on a pipe, but the kernel
    // log outlives it.
    let said = format!("{id} is running as {}", run.pid());
    noted(&said);
    println!("{said}");
    let status = run.wait()?;
    noted(&format!("{id} ended with {status}"));
    if !status.success() {
        bail!("{id} ended with {status}");
    }
    Ok(())
}
