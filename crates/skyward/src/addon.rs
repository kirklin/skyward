//! Running a module the phone's owner put beside the recovery, and seeing
//! that nothing it starts outlives the recovery.
//!
//! A module's folder becomes its whole world: the phone's `/dev`, `/proc`
//! and `/sys` are bound into it, since a program built for a phone expects
//! them there, and nothing else of the phone is in reach. What it starts
//! leads a group of its own, and the kernel kills that group when the
//! thread that started it goes.

use anyhow::{anyhow, bail, Context, Result};
use skyward_addon::Found;
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};

/// The folders of the phone a module finds inside its own: bound rather
/// than copied, so that it reads the phone's own devices and processes and
/// not a picture of them.
const BOUND: [&str; 3] = ["dev", "proc", "sys"];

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
        let mut bound = Vec::new();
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
        let mut command = Command::new(&entry);
        command.args(args);
        // Only system calls run between the fork and the exec, on what was
        // worked out before it.
        unsafe {
            command.pre_exec(move || entered(&root, &slash));
        }
        match command.spawn() {
            Ok(child) => Ok(Run { child, bound }),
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
        give_back(&mut self.bound);
        Ok(status)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Everything it started leads its group, so stopping the group
        // stops all that it made.
        unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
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
    for at in bound.drain(..) {
        let _ = unbind(&at);
    }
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
    println!("{id} is running as {}", run.pid());
    let status = run.wait()?;
    if !status.success() {
        bail!("{id} ended with {status}");
    }
    Ok(())
}
