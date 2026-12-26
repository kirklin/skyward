use anyhow::{bail, ensure, Context, Result};
use procfs::process::{FDTarget, MMapPath, Process};
use skyward_config::Service;
use skyward_programs::loaded;
use skyward_programs::script::{Socket, SocketKind};
use skyward_programs::secure::Started;
use skyward_sys::ueventd;
use skyward_vab::Mounted;
use std::collections::{BTreeSet, HashMap};
use std::ffi::{CStr, CString};
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// A program that ends sooner than this after starting waits this long
/// before it is started again.
const RESTART_DELAY: Duration = Duration::from_secs(1);

/// How long a program gets to become what it says it will be.
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const READY_POLL: Duration = Duration::from_millis(100);

/// Where the kernel says the highest capability it knows.
const CAP_LAST_CAP: &str = "/proc/sys/kernel/cap_last_cap";

/// The version of the kernel's capability sets that holds 64 of them.
const CAPABILITY_VERSION_3: u32 = 0x2008_0522;

/// Where init makes the sockets it hands its programs, and what it names
/// the variable that tells a program which of its open files one of them
/// is: this and then the socket's name.
const SOCKETS: &str = "/dev/socket";
const SOCKET_VARIABLE: &str = "ANDROID_SOCKET_";

/// How many callers init has a socket it listens on hold while they wait:
/// as many as the kernel lets it.
const WAITING_CALLERS: libc::c_int = 1 << 30;

/// The variable a program's loader reads the folders of its libraries
/// from.
const LIBRARY_PATH: &str = "LD_LIBRARY_PATH";

/// Keep each program running, one thread per program: start it, and start
/// it again whenever it exits. They are started in the order they are
/// given, and one that says what it will be ready with holds up those
/// after it until it is. A program still running from an earlier instance
/// of the recovery service is waited on instead of started twice, unless
/// it is one to start anew, which is ended first. A program that runs once
/// is run to its end where it stands in that order. Each runs as the user,
/// in the groups and with the capabilities the phone's own init gives it,
/// with the sockets and the environment init hands it.
///
/// `libraries` is a directory of shared libraries every one of them may
/// need, searched after whatever it names itself.
pub fn start(programs: &[Started], libraries: Option<&Path>) -> Result<()> {
    let known = accounts();
    for program in programs {
        let (s, who, given) = readied(program, libraries, &known)?;
        if s.oneshot {
            // What it was run for may be done in part, and what comes
            // after it tells for itself whether it could do without.
            let status = to_its_end(&s, &who, &given)?;
            let how = if status.success() { String::new() } else { format!(", which ended: {status}") };
            skyward_sys::kmsg(&format!("ran {} {}{how}", s.path, s.args.join(" ")))?;
            continue;
        }
        if program.anew {
            end_left(&s)?;
        }
        // A property the program an earlier run of the recovery service
        // started has set says nothing of the one started now, which the
        // programs after it wait for.
        if let Some(property) = s.ready_property.as_ref().filter(|_| running(&s.path).is_none())
            && skyward_sys::prop(property).is_some_and(|value| !value.is_empty())
        {
            skyward_sys::set_prop(property, "")?;
        }
        let waiting = s.clone();
        let name = Path::new(&s.path).file_name().map_or_else(|| s.path.clone(), |n| n.to_string_lossy().into_owned());
        thread::Builder::new().name(name).spawn(move || supervise(&s, &who, &given)).context("start a supervising thread")?;
        ready(&waiting)?;
    }
    Ok(())
}

/// Run `program` once to its end and give how it ended, as init runs a
/// program one of its scripts has it run before it goes on: however the
/// program ends, init goes on, and so may whoever asks here. It runs as
/// [`start`] runs one, finding its libraries in the folders it names.
pub fn once(program: &Started) -> Result<ExitStatus> {
    let (s, who, given) = readied(program, None, &accounts())?;
    to_its_end(&s, &who, &given)
}

/// The accounts the phone knows, each by its name.
fn accounts() -> HashMap<String, u32> {
    ueventd::accounts(&ueventd::PASSWD_FILES.iter().chain(&ueventd::GROUP_FILES).copied().collect::<Vec<_>>())
}

/// What `program` is started with, worked out before it is: the program
/// itself, which has to be there, with `libraries` after its own, who it
/// runs as and what init hands it.
fn readied(program: &Started, libraries: Option<&Path>, known: &HashMap<String, u32>) -> Result<(Service, Credentials, Given)> {
    let mut s = program.service.clone();
    if !Path::new(&s.path).is_file() {
        bail!("{} is missing; is its partition mounted?", s.path);
    }
    if let Some(dir) = libraries {
        s.libraries.push(dir.to_string_lossy().into_owned());
    }
    s.libraries = found_in(&s.path, s.libraries)?;
    let who = Credentials::of(&s, known)?;
    let given = Given::of(program, known)?;
    if who.uid != 0 && carries_capabilities(&s.path)? {
        bring_within_reach(&s)?;
    }
    Ok((s, who, given))
}

/// The recovery's own loader, which loads every program the recovery
/// starts, and what has it say which libraries a program would load
/// without running the program.
const LOADER: &str = "/system/bin/linker64";
const LOADER_LISTS: &str = "--list";

/// The recovery's own folder of libraries, and the installed system's:
/// the one a program of the phone's shares libraries with the system out
/// of, and the one that holds the lowest of them, which have to be the
/// recovery's own for its loader.
const RECOVERY_LIBRARIES: &str = "/system/lib64";
const SYSTEM_LIBRARIES: &str = "/mnt/system/system/lib64";
const SYSTEM_LOWEST: &str = "/mnt/system/system/lib64/bootstrap";

/// The tools a script of a partition's runs, beside the shell that runs
/// the script: they load from the folders the shell was given.
const SHELL: &str = "sh";
const SHELL_TOOLS: [&str; 2] = ["toolbox", "toybox_vendor"];

/// Where the recovery keeps the libraries a program built apart from it
/// takes from the installed system ahead of all others: what such a
/// program shares with the system registers through the system's copies
/// of these, and the service directory takes calls from the copy of
/// libbinder it was built with.
const SHARED: &str = "/skyward/run/shared";
const BINDER: [&str; 2] = ["libbinder.so", "libbinder_ndk.so"];

/// The folders the program at `path` finds its libraries in, in the order
/// they are looked in: `named` as they are where the program loads from
/// them. A phone whose installed system was built apart from the one the
/// recovery is made on has programs that do not: its vendor partition
/// carries libraries of its own under the names of the recovery's, newer
/// than those. Such a program has the system's copies of libbinder first,
/// then its partition's folders, then the recovery's, where it loads from
/// them so. The recovery's stay ahead of the rest of the installed
/// system's: the lowest of them have to be the ones its loader was built
/// with.
pub fn found_in(path: &str, named: Vec<String>) -> Result<Vec<String>> {
    let Some(apart) = apart(path, &named)? else { return Ok(named) };
    skyward_sys::kmsg(&format!("{path} loads from its own partition's libraries before the recovery's: {}", apart.join(":")))?;
    Ok(apart)
}

/// Whether the program at `path`, given the folders `named`, is one built
/// apart from the system the recovery is made on.
pub fn built_apart(path: &str, named: &[String]) -> Result<bool> {
    Ok(apart(path, named)?.is_some())
}

/// The folders a program built apart from the recovery loads from, or
/// none for a program that loads from `named` as they are. A program of
/// the installed system's own runs on that system's loader and libraries
/// alone, and keeps its folders.
fn apart(path: &str, named: &[String]) -> Result<Option<Vec<String>>> {
    if !matches!(path.split('/').nth(1), Some("vendor" | "odm")) {
        return Ok(None);
    }
    let program = runs(Path::new(path))?;
    let mut asking = vec![program.clone()];
    if program.file_name().is_some_and(|name| name == SHELL) {
        asking.extend(SHELL_TOOLS.iter().map(|tool| program.with_file_name(tool)).filter(|tool| tool.is_file()));
    }
    if loads(&asking, named)? {
        return Ok(None);
    }
    let shared = Path::new(SHARED);
    for library in BINDER {
        let from = Path::new(SYSTEM_LIBRARIES).join(library);
        if !from.is_file() {
            return Ok(None);
        }
        let link = shared.join(library);
        if fs::read_link(&link).ok().as_deref() == Some(from.as_path()) {
            continue;
        }
        fs::create_dir_all(shared).with_context(|| format!("make {SHARED}"))?;
        fs::set_permissions(shared, fs::Permissions::from_mode(0o755)).with_context(|| format!("open {SHARED} to every user"))?;
        if link.symlink_metadata().is_ok() {
            fs::remove_file(&link).with_context(|| format!("take away {}", link.display()))?;
        }
        std::os::unix::fs::symlink(&from, &link).with_context(|| format!("point {} at {}", link.display(), from.display()))?;
    }
    let recovery = |folder: &&String| folder.starts_with("/system/");
    let system = |folder: &&String| *folder == SYSTEM_LIBRARIES || *folder == SYSTEM_LOWEST;
    let mut apart = vec![SHARED.to_string()];
    apart.extend(named.iter().filter(|f| !recovery(f) && !system(f)).cloned());
    apart.extend(named.iter().filter(recovery).cloned());
    if !apart.iter().any(|f| f == RECOVERY_LIBRARIES) {
        apart.push(RECOVERY_LIBRARIES.to_string());
    }
    apart.push(SYSTEM_LIBRARIES.to_string());
    apart.push(SYSTEM_LOWEST.to_string());
    Ok(loads(&asking, &apart)?.then_some(apart))
}

/// Whether the programs started from here on see the installed system's
/// device of the driver as the driver's first.
static ON_SYSTEM_DEVICE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where every program opens the driver, in the driver's own filesystem,
/// and the top of the tree.
const FIRST_DEVICE: &CStr = c"/dev/binderfs/binder";
const SYSTEM_DEVICE: &CStr = c"/dev/binderfs/system";
const ROOT: &CStr = c"/";

/// Start the phone's own programs, from here on, where the installed
/// system's service directory is the one they find.
pub fn start_on_system_device() {
    ON_SYSTEM_DEVICE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Give the program about to run mounts of its own, in which the driver's
/// first device is the installed system's, where the phone's programs are
/// started so. Its mounts still follow the recovery's: a partition the
/// recovery unmounts before an install is unmounted for the program too,
/// and would otherwise stay in use through it. Only system calls: this
/// runs between the fork and the exec, and before the program takes on
/// the user it runs as.
pub fn see_system_device() -> io::Result<()> {
    if !ON_SYSTEM_DEVICE.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    unsafe {
        if libc::unshare(libc::CLONE_NEWNS) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::mount(std::ptr::null(), ROOT.as_ptr(), std::ptr::null(), libc::MS_REC | libc::MS_SLAVE, std::ptr::null()) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::mount(SYSTEM_DEVICE.as_ptr(), FIRST_DEVICE.as_ptr(), std::ptr::null(), libc::MS_BIND, std::ptr::null()) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Where a process's mounts are told apart from another's.
const OWN_MOUNTS: &str = "/proc/self/ns/mnt";

/// Take what is mounted at `points` off for every program that has mounts
/// of its own, as the phone's programs have where they are started seeing
/// the installed system's device. The kernel carries the recovery's own
/// unmount over to them only where it finds the copy unused, and a copy
/// left behind keeps the partition's device in use. Each is taken off as a
/// partition still in use is: the files open on it stay until let go.
pub fn let_go(points: &[PathBuf]) -> Result<()> {
    let own = fs::read_link(OWN_MOUNTS).with_context(|| format!("read {OWN_MOUNTS}"))?;
    let mut seen = BTreeSet::new();
    let mut theirs = Vec::new();
    for entry in fs::read_dir("/proc").context("read /proc")?.flatten() {
        let mounts = entry.path().join("ns/mnt");
        // A process gone since it was listed has nothing mounted.
        let Ok(which) = fs::read_link(&mounts) else { continue };
        if which != own && seen.insert(which) {
            theirs.extend(fs::File::open(&mounts));
        }
    }
    let points: Vec<CString> = points.iter().map(|p| CString::new(p.as_os_str().as_bytes())).collect::<Result<_, _>>().context("a mount point has a zero byte in its name")?;
    for mounts in theirs {
        let points = points.clone();
        // Only a thread that shares where it stands in the tree with no
        // other may move to other mounts, so one is made for each move.
        thread::spawn(move || -> io::Result<()> {
            unsafe {
                if libc::unshare(libc::CLONE_FS) != 0 || libc::setns(mounts.as_raw_fd(), libc::CLONE_NEWNS) != 0 {
                    return Err(io::Error::last_os_error());
                }
                for point in &points {
                    // Not mounted there is as good as taken off.
                    if libc::umount2(point.as_ptr(), libc::MNT_DETACH) != 0 {
                        let error = io::Error::last_os_error();
                        if !matches!(error.raw_os_error(), Some(libc::EINVAL) | Some(libc::ENOENT)) {
                            return Err(error);
                        }
                    }
                }
            }
            Ok(())
        })
        .join()
        .expect("the thread does not panic")
        .context("take the partitions off for a program with mounts of its own")?;
    }
    Ok(())
}

/// The program the kernel loads for the file at `path`: the file itself,
/// or the one its first line names where it is a script.
fn runs(path: &Path) -> Result<PathBuf> {
    let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut first = String::new();
    // A program's first line is no text, and names nothing.
    if io::BufRead::read_line(&mut io::BufReader::new(io::Read::take(file, 256)), &mut first).is_err() {
        return Ok(path.to_path_buf());
    }
    Ok(match first.strip_prefix("#!").and_then(|line| line.split_whitespace().next()) {
        Some(named) => PathBuf::from(named),
        None => path.to_path_buf(),
    })
}

/// Whether every one of `programs` finds all it asks of its libraries in
/// `folders`, as the recovery's loader tells without running them.
fn loads(programs: &[PathBuf], folders: &[String]) -> Result<bool> {
    for program in programs {
        let listed = Command::new(LOADER)
            .arg(LOADER_LISTS)
            .arg(program)
            .env(LIBRARY_PATH, folders.join(":"))
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .with_context(|| format!("ask {LOADER} what {} loads", program.display()))?;
        if !listed.success() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The attribute the kernel keeps the capabilities of a file's own in.
const FILE_CAPABILITIES: &CStr = c"security.capability";

/// Whether the file at `path` carries capabilities of its own. A program
/// that does and runs as another account than root starts with more than
/// whoever starts it has, and the kernel has its loader take no folders
/// from them: the loader looks in its own alone.
fn carries_capabilities(path: &str) -> Result<bool> {
    let file = CString::new(path).with_context(|| format!("{path} has a zero byte in its name"))?;
    let length = unsafe { libc::getxattr(file.as_ptr(), FILE_CAPABILITIES.as_ptr(), std::ptr::null_mut(), 0) };
    if length >= 0 {
        return Ok(length > 0);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENODATA) | Some(libc::EOPNOTSUPP) => Ok(false),
        _ => Err(error).with_context(|| format!("read the capabilities {path} carries")),
    }
}

/// Put within the loader's reach the libraries `s` asks for that it finds
/// in none of its own folders: each is copied into the first of them, the
/// recovery's own, from the first folder `s` names that has it, where it
/// would have been found had the loader taken those folders. Copies stay
/// for the recovery's life, and a later start finds them there.
fn bring_within_reach(s: &Service) -> Result<()> {
    let loader: Vec<PathBuf> = loaded::OWN_FOLDERS.iter().map(PathBuf::from).collect();
    let named: Vec<PathBuf> = s.libraries.iter().map(PathBuf::from).collect();
    let own = &loader[0];
    let beyond = loaded::beyond(Path::new(&s.path), &loader, &named, own)?;
    for library in &beyond.elsewhere {
        let put = place(library, own)?;
        skyward_sys::kmsg(&format!("{} is at {} for {}, whose loader takes no folders from the recovery", library.display(), put.display(), s.path))?;
    }
    for name in &beyond.nowhere {
        skyward_sys::kmsg(&format!("{} asks for {name}, which none of its folders has", s.path))?;
    }
    Ok(())
}

/// Copy `library` into `folder` under its own name and give where it is
/// put. It is copied under another name and renamed into place, so a
/// program that has an earlier copy open keeps the one it has.
pub fn place(library: &Path, folder: &Path) -> Result<PathBuf> {
    let to = folder.join(library.file_name().with_context(|| format!("{} names no file", library.display()))?);
    let mut part = to.clone().into_os_string();
    part.push(".part");
    fs::copy(library, &part).with_context(|| format!("copy {} to {}", library.display(), Path::new(&part).display()))?;
    fs::rename(&part, &to).with_context(|| format!("put {} in place", to.display()))?;
    Ok(to)
}

/// Start the program, wait until it ends and give how it ended.
fn to_its_end(s: &Service, who: &Credentials, given: &Given) -> Result<ExitStatus> {
    let handed = given.make()?;
    command(s, who, given, &handed).status().with_context(|| format!("run {}", s.path))
}

/// What init hands a program as it starts it besides what its line gives
/// it, worked out before the program is started: the sockets it makes for
/// it, each with the user and the group it is given to, and what it sets
/// in its environment.
#[derive(Debug, Clone)]
struct Given {
    sockets: Vec<(Socket, libc::uid_t, libc::gid_t)>,
    environment: Vec<(String, String)>,
}

impl Given {
    /// What `program` is handed, by the names the phone gives its
    /// accounts: a socket that names no user or no group is root's.
    fn of(program: &Started, known: &HashMap<String, u32>) -> Result<Self> {
        let path = &program.service.path;
        let id = |name: &Option<String>| match name {
            Some(name) => ueventd::account(known, name).with_context(|| format!("{path}: the phone has no account named {name}")),
            None => Ok(0),
        };
        let sockets = program.sockets.iter().map(|s| Ok((s.clone(), id(&s.user)?, id(&s.group)?))).collect::<Result<Vec<_>>>()?;
        Ok(Self { sockets, environment: program.environment.clone() })
    }

    /// Make each socket, as init makes them afresh every time it starts
    /// the program, and give each with the variable that names it to the
    /// program: the socket's name, with whatever in it is neither a letter
    /// nor a digit turned into an underscore.
    fn make(&self) -> Result<Vec<(String, OwnedFd)>> {
        let mut handed = Vec::new();
        for (socket, uid, gid) in &self.sockets {
            let name: String = socket.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            handed.push((format!("{SOCKET_VARIABLE}{name}"), make_socket(socket, *uid, *gid)?));
        }
        Ok(handed)
    }
}

/// Make the socket under [`SOCKETS`] as init makes it: in the place of one
/// of its name left there, bound to its name, given to its user and its
/// group with its mode, and listening only where its line says so, a
/// program otherwise listening on it itself.
fn make_socket(socket: &Socket, uid: libc::uid_t, gid: libc::gid_t) -> Result<OwnedFd> {
    let path = Path::new(SOCKETS).join(&socket.name);
    let kind = match socket.kind {
        SocketKind::Stream => libc::SOCK_STREAM,
        SocketKind::Dgram => libc::SOCK_DGRAM,
        SocketKind::Seqpacket => libc::SOCK_SEQPACKET,
    };
    let done = |r: libc::c_int, what: &str| match r {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()).with_context(|| format!("{what} the socket {}", path.display())),
    };
    let fd = unsafe { libc::socket(libc::AF_UNIX, kind | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("make the socket {}", path.display()));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("take away the {} left there", path.display())),
    }
    if socket.passcred {
        let on: libc::c_int = 1;
        let size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        done(unsafe { libc::setsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PASSCRED, (&on as *const libc::c_int).cast(), size) }, "have each peer's credentials come over")?;
    }
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let name = path.as_os_str().as_bytes();
    // The name ends in a zero byte, which the address is already full of.
    ensure!(name.len() < address.sun_path.len(), "{} is too long a name for a socket", path.display());
    for (to, from) in address.sun_path.iter_mut().zip(name) {
        *to = *from as libc::c_char;
    }
    let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    done(unsafe { libc::bind(fd.as_raw_fd(), (&address as *const libc::sockaddr_un).cast(), size) }, "bind")?;
    std::os::unix::fs::lchown(&path, Some(uid), Some(gid)).with_context(|| format!("give the socket {} to {uid}:{gid}", path.display()))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(socket.mode)).with_context(|| format!("give the socket {} the mode {:o}", path.display(), socket.mode))?;
    if socket.listen {
        done(unsafe { libc::listen(fd.as_raw_fd(), WAITING_CALLERS) }, "listen on")?;
    }
    Ok(fd)
}

/// End the program an earlier run of the recovery service left running,
/// and wait until the service it was ready with is gone from the service
/// directory, so that waiting for the one started next waits for that one.
fn end_left(s: &Service) -> Result<()> {
    let Some(pid) = running(&s.path) else { return Ok(()) };
    if unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) } != 0 {
        let e = io::Error::last_os_error();
        // It ended between being found and being told to.
        if e.raw_os_error() != Some(libc::ESRCH) {
            return Err(e).with_context(|| format!("end {}, pid {pid}, left by an earlier recovery service", s.path));
        }
    }
    wait_for(pid)?;
    let until = Instant::now() + READY_TIMEOUT;
    while s.ready_service.as_deref().is_some_and(registered) {
        ensure!(Instant::now() < until, "{}, pid {pid}, is ended and still registered {} seconds on", s.path, READY_TIMEOUT.as_secs());
        thread::sleep(READY_POLL);
    }
    skyward_sys::kmsg(&format!("{}: pid {pid}, left by an earlier recovery service, ended to be started anew", s.path))
}

/// Who a program runs as and what of root's it keeps, as the phone's own
/// init has it run, worked out before it is started: between the fork and
/// the exec nothing may be looked up.
#[derive(Debug, Clone)]
struct Credentials {
    uid: libc::uid_t,
    gid: libc::gid_t,
    /// The other groups it is in.
    groups: Vec<libc::gid_t>,
    kept: Option<Kept>,
}

/// The capabilities a program keeps, as masks.
#[derive(Debug, Clone, Copy)]
struct Kept {
    mask: u64,
    /// Those and the right to drop the others for good, which goes once
    /// they are dropped.
    dropping: u64,
    /// The highest capability the kernel knows.
    last: u32,
}

impl Credentials {
    /// Who `s` runs as, by the names the phone gives its accounts: root,
    /// in no other group, keeping all of root's, where it names none.
    fn of(s: &Service, known: &HashMap<String, u32>) -> Result<Self> {
        let id = |name: &String| ueventd::account(known, name).with_context(|| format!("{}: the phone has no account named {name}", s.path));
        let uid = s.user.as_ref().map(id).transpose()?.unwrap_or(0);
        let mut groups = s.groups.iter().map(id).collect::<Result<Vec<_>>>()?;
        let gid = if groups.is_empty() { 0 } else { groups.remove(0) };
        let kept = if s.capabilities.is_empty() {
            None
        } else {
            let bit = |name: &str| skyward_config::capability(name).map(|n| 1u64 << n).with_context(|| format!("{}: {name} is not a capability", s.path));
            let mask = s.capabilities.iter().try_fold(0, |mask, c| bit(c).map(|b| mask | b))?;
            let last = fs::read_to_string(CAP_LAST_CAP).with_context(|| format!("read {CAP_LAST_CAP}"))?;
            let last = last.trim().parse().with_context(|| format!("read the number in {CAP_LAST_CAP}"))?;
            Some(Kept { mask, dropping: mask | bit("SETPCAP")?, last })
        };
        Ok(Self { uid, gid, groups, kept })
    }

    /// Become who the program runs as, in the child about to run it, as
    /// init does: take its groups and its user, keeping the capabilities
    /// through the change where it keeps some, then drop every other one
    /// for good and hand those it keeps on through the exec.
    fn take_on(&self) -> io::Result<()> {
        let done = |r: libc::c_int| if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
        let prctl = |option: libc::c_int, a: libc::c_ulong, b: libc::c_ulong| done(unsafe { libc::prctl(option, a, b, 0 as libc::c_ulong, 0 as libc::c_ulong) });
        if self.kept.is_some() {
            prctl(libc::PR_SET_KEEPCAPS, 1, 0)?;
        }
        done(unsafe { libc::setgroups(self.groups.len(), self.groups.as_ptr()) })?;
        done(unsafe { libc::setresgid(self.gid, self.gid, self.gid) })?;
        done(unsafe { libc::setresuid(self.uid, self.uid, self.uid) })?;
        let Some(kept) = self.kept else { return Ok(()) };
        set_capabilities(kept.dropping)?;
        for cap in (0..=kept.last).filter(|c| kept.mask & 1 << c == 0) {
            prctl(libc::PR_CAPBSET_DROP, cap.into(), 0)?;
        }
        set_capabilities(kept.mask)?;
        for cap in (0..=kept.last).filter(|c| kept.mask & 1 << c != 0) {
            prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_RAISE as libc::c_ulong, cap.into())?;
        }
        Ok(())
    }
}

/// Make `mask` the capabilities the process has, may take up and hands on.
fn set_capabilities(mask: u64) -> io::Result<()> {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: libc::c_int,
    }
    #[repr(C)]
    struct Sets {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    let header = Header { version: CAPABILITY_VERSION_3, pid: 0 };
    let half = |bits: u32| Sets { effective: bits, permitted: bits, inheritable: bits };
    let sets = [half(mask as u32), half((mask >> 32) as u32)];
    if unsafe { libc::syscall(libc::SYS_capset, &header, sets.as_ptr()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Wait until the program has what it says it will be ready with.
fn ready(s: &Service) -> Result<()> {
    let waited_on = match (&s.ready_property, &s.ready_service, &s.ready_hardware_service) {
        (Some(p), _, _) => format!("set no {p}"),
        (_, Some(n), _) => format!("registered no {n}"),
        (_, _, Some(n)) => format!("registered no {n}"),
        _ => return Ok(()),
    };
    let until = Instant::now() + READY_TIMEOUT;
    loop {
        if let Some(name) = &s.ready_property
            && skyward_sys::prop(name).is_some_and(|v| !v.is_empty())
        {
            return Ok(());
        }
        // Either directory may itself be starting again, and until it
        // answers nothing can be looked up in it.
        if let Some(name) = &s.ready_service
            && registered(name)
        {
            return Ok(());
        }
        if let Some(name) = &s.ready_hardware_service
            && registered_hardware(name)
        {
            return Ok(());
        }
        if Instant::now() >= until {
            bail!("{} {waited_on} in {} seconds", s.path, READY_TIMEOUT.as_secs());
        }
        thread::sleep(READY_POLL);
    }
}

fn supervise(s: &Service, who: &Credentials, given: &Given) -> ! {
    loop {
        let started = Instant::now();
        let ended = match running(&s.path) {
            Some(pid) => wait_for(pid).map(|()| format!("pid {pid}, left by an earlier recovery service, exited")),
            None => run(s, who, given),
        };
        let line = match ended {
            Ok(how) => format!("{}: {how}", s.path),
            Err(e) => format!("{}: {e:#}", s.path),
        };
        let _ = skyward_sys::kmsg(&line);
        if started.elapsed() < RESTART_DELAY {
            thread::sleep(RESTART_DELAY);
        }
    }
}

/// Start the program and wait for it to end.
fn run(s: &Service, who: &Credentials, given: &Given) -> Result<String> {
    let handed = given.make()?;
    let mut child = command(s, who, given, &handed).spawn().with_context(|| format!("start {}", s.path))?;
    // The program has its sockets now, and as init does, the recovery
    // keeps none of them open itself.
    drop(handed);
    let status = child.wait().context("wait for it")?;
    Ok(format!("pid {} ended: {status}", child.id()))
}

/// The program as it is started: with what it is given, from the top of the
/// tree, reading and writing nothing of the recovery's, with the
/// environment init sets it and each of the sockets in `handed` under the
/// variable that names it, finding its libraries where it names them, and
/// as `who`. Where init sets it folders of libraries of its own, they are
/// searched after those it is given here.
fn command(s: &Service, who: &Credentials, given: &Given, handed: &[(String, OwnedFd)]) -> Command {
    let mut cmd = Command::new(&s.path);
    cmd.args(&s.args).current_dir("/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut libraries = s.libraries.clone();
    for (name, value) in &given.environment {
        match name == LIBRARY_PATH {
            true => libraries.push(value.clone()),
            false => {
                cmd.env(name, value);
            }
        }
    }
    if !libraries.is_empty() {
        cmd.env(LIBRARY_PATH, libraries.join(":"));
    }
    for (variable, socket) in handed {
        cmd.env(variable, socket.as_raw_fd().to_string());
    }
    let who = who.clone();
    let sockets: Vec<RawFd> = handed.iter().map(|(_, socket)| socket.as_raw_fd()).collect();
    // Only system calls run between the fork and the exec, on what was
    // worked out before it. The sockets are open in the recovery so that
    // no other program it starts gets them, and in the program about to
    // run they have to stay open through the exec.
    unsafe {
        cmd.pre_exec(move || {
            for socket in &sockets {
                if libc::fcntl(*socket, libc::F_SETFD, 0) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            see_system_device()?;
            who.take_on()
        })
    };
    cmd
}

/// Lock in memory every file the running programs have mapped or open on
/// the `mounted` partitions, so they keep working once those partitions
/// are written over, and give the mount points the files are on. A file in
/// a bundle of libraries is on the partition the bundle was opened from.
/// The locked mappings stay for the rest of the recovery's life.
pub fn pin(services: &[Service], mounted: &[Mounted]) -> Result<Vec<PathBuf>> {
    let mut files = BTreeSet::new();
    // A program run once has ended, and one between restarts has nothing in
    // memory to keep either.
    for s in services.iter().filter(|s| !s.oneshot) {
        let Some(pid) = running(&s.path) else { continue };
        let process = Process::new(pid as i32).with_context(|| format!("open process {pid}"))?;
        for map in process.maps().with_context(|| format!("read the mappings of {}", s.path))? {
            if let MMapPath::Path(p) = map.pathname {
                files.insert(p);
            }
        }
        for fd in process.fd().with_context(|| format!("read the files {} has open", s.path))? {
            if let FDTarget::Path(p) = fd.with_context(|| format!("read a file {} has open", s.path))?.target {
                files.insert(p);
            }
        }
    }
    let mut busy: Vec<PathBuf> = Vec::new();
    for file in files {
        if !file.exists() {
            continue;
        }
        let on = skyward_block::loopdev::behind(&file)?.unwrap_or_else(|| file.clone());
        let Some(m) = mounted.iter().find(|m| on.starts_with(&m.mount_point)) else { continue };
        if !fs::metadata(&file).with_context(|| format!("stat {}", file.display()))?.is_file() {
            continue;
        }
        lock(&file)?;
        let _ = skyward_sys::kmsg(&format!("kept {} in memory", file.display()));
        if !busy.contains(&m.mount_point) {
            busy.push(m.mount_point.clone());
        }
    }
    Ok(busy)
}

/// Map `path` whole and lock the mapping: its pages then stay in memory
/// for every process that maps the file.
fn lock(path: &Path) -> Result<()> {
    let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let len = file.metadata().with_context(|| format!("stat {}", path.display()))?.len() as usize;
    if len == 0 {
        return Ok(());
    }
    let at = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), 0) };
    if at == libc::MAP_FAILED {
        return Err(io::Error::last_os_error()).with_context(|| format!("map {}", path.display()));
    }
    if unsafe { libc::mlock(at, len) } != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("lock {} in memory", path.display()));
    }
    Ok(())
}

/// Whether a service has registered. The service directory may itself be
/// starting again, and until it answers nothing is registered as far as
/// anyone can tell.
pub fn registered(name: &str) -> bool {
    match skyward_binder::driver::Binder::open() {
        Ok(binder) => matches!(skyward_binder::service::find(&binder, name), Ok(Some(_))),
        Err(_) => false,
    }
}

/// Whether a hardware service of the older kind has registered with the
/// directory its kind uses. It is named as the interface and then which of
/// them it is.
pub fn registered_hardware(name: &str) -> bool {
    let Some((interface, instance)) = name.rsplit_once('/') else { return false };
    match skyward_binder::driver::Binder::hardware() {
        Ok(binder) => matches!(skyward_binder::hidl::find(&binder, interface, instance), Ok(Some(_))),
        Err(_) => false,
    }
}

/// Whether the service directory takes calls. What it is asked about does
/// not matter; that it answers does.
pub fn reachable() -> bool {
    match skyward_binder::driver::Binder::open() {
        Ok(binder) => skyward_binder::service::find(&binder, "android.os.IServiceManager").is_ok(),
        Err(_) => false,
    }
}

/// A process already running `path`.
pub fn running(path: &str) -> Option<u32> {
    fs::read_dir("/proc").ok()?.flatten().find_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        (fs::read_link(e.path().join("exe")).ok()? == Path::new(path)).then_some(pid)
    })
}

/// Wait for a process that is not our child to exit.
fn wait_for(pid: u32) -> Result<()> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    if fd < 0 {
        let e = io::Error::last_os_error();
        // It exited between being found and being opened.
        if e.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        return Err(e).context("open a pidfd");
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let mut pfd = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    loop {
        if unsafe { libc::poll(&mut pfd, 1, -1) } >= 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e).context("wait on the pidfd");
        }
    }
}
