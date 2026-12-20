// The raising serves the phone and the host tests.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

//! The current the charger takes in, which a recovery leaves at the port's
//! floor.
//!
//! The kernel's charger driver keeps the input current where the port it is
//! plugged into puts it — the 100 mA of a standard downstream port — until a
//! program of the user's raises it. Android does that from its health service
//! and the phone maker's own charging programs, and a recovery runs none of
//! them: the driver says the charger is on and online, the fuel gauge counts
//! down, and the phone takes in a quarter of an ampere. The driver is there
//! and the limit is not, so what is raised here is the limit and not the
//! charger.
//!
//! The value is raised in the first of two ways that takes it:
//!
//! 1. Written into every `input_current_limit` the kernel's power supply
//!    class holds, which is where the charger's own driver keeps the limit of
//!    each current the charger takes from. The class is read first and the
//!    folders the drivers keep their supplies in after it, since a phone whose
//!    supplies the class does not show still has the files. **A write is read
//!    back, and one that reads back the value it held took nothing whatever it
//!    returned**: on this generation of Qualcomm's chargers the port's own
//!    file is an empty one, which takes the write and keeps the value it had,
//!    and the driver settles on less than was asked for as it sees fit.
//! 2. Where the driver takes none of them, voted through the PMIC's own debug
//!    folder, which this phone's own init votes through as it boots. **A vote
//!    made here stays in force**: the driver holds the input current at what
//!    is voted until the vote is taken back, and nothing in a recovery takes
//!    it back by itself. [`release`] is that, and it is what the phone's own
//!    init does as its system goes down.
//!
//! Neither the folder nor the names of the nodes in it are the same on every
//! phone, so both are found rather than written down. The charger of this
//! generation keeps them under `business-votable` and names each after the
//! rail a current comes in on — `buck_5v_ich` for the port's, `buck_input`,
//! `single_chg_cur` — with no `USB_ICL` among them; the one before keeps them
//! under `pmic-votable` and names the port's own `USB_ICL`. A node is one
//! holding both of the files a vote is written into, whatever it is called.
//!
//! **A vote is believed only once the port is seen to take more current**: the
//! folder takes a value whether or not the rail it votes on is the port's, so
//! each node is voted through, the port is watched for a few seconds, and a
//! node that leaves the current where it was has its vote taken back before
//! the next one is tried. What is left in force is the node that moved the
//! current, and none other.

use anyhow::{anyhow, bail, Context, Result};
use skyward_config::Charging;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where the kernel keeps a supply for each of the phone's: the charger, the
/// battery, the port, the wireless receiver.
const POWER_SUPPLY: &str = "/sys/class/power_supply";
/// Where the drivers of the phone's platform devices keep their own files: on
/// a phone whose supplies the class folder does not show, this is where the
/// charger driver's are.
const PLATFORM: &str = "/sys/devices/platform";
/// How many folders below [`PLATFORM`] the limit is looked for: the charger
/// driver's folder sits that deep under the bus of the phone's own.
const DEPTH: usize = 7;
/// The file each of the charger's supplies says the current it may take from
/// the port in, in µA.
const LIMIT: &str = "input_current_limit";
const DEBUGFS: &str = "/sys/kernel/debug";
const DEBUGFS_DEVICE: &str = "debugfs";
/// The folders the PMIC's own votes are kept in, in the order they are looked
/// for: the charger of this generation keeps them under `business-votable`,
/// the one before under `pmic-votable`.
const VOTABLE: [&str; 2] = ["business-votable", "pmic-votable"];
/// The files of one node in there: whether the vote is on, what is voted, and
/// what the driver says it is holding, which is the rail's value whether a
/// vote is on or not.
const ACTIVE: &str = "force_active";
const VALUE: &str = "force_val";
const STATUS: &str = "status";
/// How long the port is watched after a vote before the vote is believed: the
/// driver settles the rail a moment after it is voted on, and the gauge counts
/// in bursts.
const SETTLE: Duration = Duration::from_secs(6);
/// How often the port's current is read while it is watched.
const SAMPLING: Duration = Duration::from_secs(1);
/// How much more the port has to take for a vote to count, in µA: a vote that
/// moves the current by less than this has not moved it.
const MORE: i64 = 100_000;
/// How long after the first raise the second one is made: the driver settles
/// the limit again as the charger comes up, and Android raises it from a
/// program that keeps running, which a recovery has none of.
const AGAIN: Duration = Duration::from_secs(3);

/// One of the kernel's power supplies, read as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Supply {
    /// The name the supply is at under the class folder, such as `usb`.
    pub name: String,
    /// What the supply is, such as `Battery` or `USB`.
    pub kind: Option<String>,
    pub status: Option<String>,
    pub capacity: Option<u64>,
    /// What flows through the supply, in µA: positive is into the battery,
    /// negative out of it.
    pub current_now: Option<i64>,
    /// What the supply may take from the port, in µA.
    pub input_current_limit: Option<u64>,
    /// What the supply's `online` file says, as it says it.
    pub online: Option<String>,
}

impl Supply {
    /// Read the supply kept in `dir`. A file that is not there is one the
    /// supply has nothing to say through: drivers make and take them away as
    /// the port is plugged and unplugged, and Qualcomm's connector says it
    /// cannot tell yet early in a boot.
    fn read(dir: &Path) -> Supply {
        Supply {
            name: dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string()),
            kind: word(&dir.join("type")),
            status: word(&dir.join("status")),
            capacity: number(&dir.join("capacity")),
            current_now: number(&dir.join("current_now")),
            input_current_limit: number(&dir.join(LIMIT)),
            online: word(&dir.join("online")),
        }
    }

    /// The supply as one line, a `-` for each reading it did not answer with.
    pub fn said(&self) -> String {
        format!(
            "{}: type {}, online {}, status {}, capacity {}, current_now {}, input_current_limit {}",
            self.name,
            self.kind.as_deref().unwrap_or("-"),
            self.online.as_deref().unwrap_or("-"),
            self.status.as_deref().unwrap_or("-"),
            or_dash(self.capacity),
            or_dash(self.current_now),
            or_dash(self.input_current_limit),
        )
    }

    /// Whether the supply is the port's own, which carries the limit raised
    /// here: the one named `usb`, or the one that says it is a USB supply.
    fn is_the_port(&self) -> bool {
        self.name == "usb" || self.kind.as_deref() == Some("USB")
    }
}

/// One file the raise went through: what it held, and how writing it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tried {
    pub path: PathBuf,
    /// The value it held before, in µA, where it could be read.
    pub before: Option<u64>,
    /// The value read back after the write, or why the kernel took none.
    pub after: std::result::Result<u64, String>,
}

impl Tried {
    /// The file as one line: what it held and what came of it.
    pub fn said(&self) -> String {
        let before = or_dash(self.before);
        match &self.after {
            Ok(read) => format!("{}: {before} -> {read} µA", self.path.display()),
            Err(why) => format!("{}: {before} -> none taken, {why}", self.path.display()),
        }
    }
}

/// One node of the PMIC's own folder, where a current the charger takes from
/// is voted on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// The name the node's folder has, such as `buck_5v_ich`.
    pub name: String,
    pub path: PathBuf,
}

impl Node {
    /// Whether the node is one a vote can be made through: a folder holding
    /// both of the files a vote is written into.
    fn is_a_vote(&self) -> bool {
        self.path.join(ACTIVE).is_file() && self.path.join(VALUE).is_file()
    }

    /// How early the node is tried, with its name to break the ties: the rail
    /// the port's current comes in on first, then the names the port's input
    /// current is voted under, then the rail's input, then the whole charging
    /// current, then the rail, then anything that names a current, and the
    /// rest last.
    fn rank(&self) -> (u8, String) {
        let name = self.name.to_ascii_lowercase();
        let named = |word: &str| name.contains(word);
        let rank = if named("buck_5v_ich") {
            0
        } else if named("5v_ich") || named("usb_icl") {
            1
        } else if named("buck_input") {
            2
        } else if named("single_chg_cur") {
            3
        } else if named("5v_in") {
            4
        } else if ["ich", "icl", "cur"].iter().any(|word| named(word)) {
            5
        } else {
            6
        };
        (rank, name)
    }
}

/// Every node the PMIC's own folder holds, in the order a vote is tried in:
/// the nodes of both generations, those of the first found first.
fn nodes() -> Vec<Node> {
    let mut found = Vec::new();
    for root in VOTABLE {
        let Ok(entries) = std::fs::read_dir(Path::new(DEBUGFS).join(root)) else { continue };
        let mut nodes: Vec<Node> = entries
            .flatten()
            .map(|entry| Node { name: entry.file_name().to_string_lossy().into_owned(), path: entry.path() })
            .filter(Node::is_a_vote)
            .collect();
        nodes.sort_by_key(|a| a.rank());
        found.extend(nodes);
    }
    found
}

/// What came of voting through one node: what the node held, what was written
/// into it, and what the port took either side of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voted {
    pub node: Node,
    /// What `force_active` held before the vote, as it held it.
    pub active: Option<String>,
    /// What `force_val` held before the vote, in the unit the folder takes.
    pub before: Option<u64>,
    /// What was written into `force_val`, in the unit the folder takes.
    pub wrote: u64,
    /// The unit `force_val` takes, as the folder's own values told it.
    pub unit: &'static str,
    /// What `force_val` reads after the write, or why the kernel took none.
    pub after: std::result::Result<u64, String>,
    /// What the port took before the vote and the most it took over the
    /// seconds after it, in µA, where it could be watched both sides.
    pub took: Option<(i64, i64)>,
    /// How the node was put back, where the vote was not kept.
    pub undone: Option<String>,
}

impl Voted {
    /// Whether the vote is one to keep: the folder reads back what was written
    /// into it and the port is seen to take more current than it did. Where
    /// there is no supply to watch the port through, what the folder reads back
    /// is all there is to go on, and a folder that took the value is left
    /// voting.
    fn taken(&self) -> bool {
        let kept = matches!(&self.after, Ok(read) if *read == self.wrote);
        match self.took {
            Some((before, after)) => kept && after > before + MORE,
            None => kept,
        }
    }

    /// The node as one line: what it held, what was written, and what the port
    /// took of it.
    pub fn said(&self) -> String {
        let head = match &self.after {
            Ok(read) if *read == self.wrote => {
                format!("{ACTIVE} {} -> 1, {VALUE} {} -> {read} {}", or_dash(self.active.clone()), or_dash(self.before), self.unit)
            }
            Ok(read) => format!("{VALUE} {} -> {read} {}, not the {} written", or_dash(self.before), self.unit, self.wrote),
            Err(why) => format!("{why}, {ACTIVE} left at {}", or_dash(self.active.clone())),
        };
        let took = match self.took {
            Some((before, after)) => format!("the port took {before} -> {after} µA"),
            None => "the port could not be watched".to_string(),
        };
        let how = match &self.undone {
            Some(undone) => format!(", taken back: {undone}"),
            None => String::new(),
        };
        format!("{}: {head}; {took}{how}", self.name())
    }

    /// The node's folder, named from the votable folder down, as the kernel
    /// log has room for.
    fn name(&self) -> String {
        let path = &self.node.path;
        let root = path.parent().and_then(|parent| parent.file_name()).map(|name| name.to_string_lossy().into_owned());
        match root {
            Some(root) => format!("{root}/{}", self.node.name),
            None => path.display().to_string(),
        }
    }
}

/// The way the value was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// Written into the supply's own limit file.
    Limit,
    /// Voted through the PMIC's own debug folder, which holds it until the
    /// vote is taken back.
    Vote,
}

/// What a raise did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub via: Via,
    /// What was asked for, in µA.
    pub want: u64,
    /// What the port's own limit file says the port may take now, in µA, where
    /// the phone has such a supply to ask.
    pub read_back: Option<u64>,
    /// Every limit file the value was looked for in, and what came of each.
    pub tried: Vec<Tried>,
    /// Every node of the PMIC's own folder the value was voted through, in the
    /// order they were tried, and what came of each.
    pub voted: Vec<Voted>,
}

impl Outcome {
    /// How the value was taken, and what the kernel reads now.
    pub fn said(&self) -> String {
        let took: Vec<String> = self.tried.iter().filter(|tried| tried.after.is_ok()).map(Tried::said).collect();
        let way = match (self.via, self.voted.iter().find(|voted| voted.taken())) {
            (Via::Limit, _) => format!("through {LIMIT}, at {}", took.join("; ")),
            (Via::Vote, Some(voted)) => format!("voted through {}", voted.said()),
            (Via::Vote, None) => "voted through the PMIC's own folder".to_string(),
        };
        let now = match self.read_back {
            Some(read) if read == self.want => format!("{read} µA"),
            Some(read) => format!("{read} µA, not the {} µA asked for", self.want),
            None => "no supply to read it from".to_string(),
        };
        format!("{way}; the port's {LIMIT} file reads {now}")
    }
}

/// Raise the current the charger may take to `want` µA, and say how.
///
/// The limit is written first, into every file that holds one, and the PMIC's
/// own folders are voted through only where the driver took none of them: a
/// vote holds whatever else asks, so it is the last way rather than the first.
/// Where neither works, the error says what every file and every node
/// answered, errno by errno.
pub fn raise_input_current(want: u64) -> Result<Outcome> {
    if want == 0 {
        bail!("nothing to raise the current to");
    }
    let tried = limits(Path::new(POWER_SUPPLY), 0).into_iter().chain(limits(Path::new(PLATFORM), DEPTH)).map(|path| raise_at(&path, want)).collect::<Vec<_>>();
    if let Some(read) = took(&tried, want) {
        let read_back = port_limit();
        return Ok(Outcome { via: Via::Limit, want, read_back: read_back.or(Some(read)), tried, voted: Vec::new() });
    }
    // The driver took none of them. What the vote answers is said with the
    // files behind it: a limit that cannot be raised at all is one reason,
    // whichever way it was asked.
    let files: Vec<String> = tried.iter().map(Tried::said).collect();
    let voted = vote(want).with_context(|| format!("no {LIMIT} took {want} µA either: {}", files.join("; ")))?;
    Ok(Outcome { via: Via::Vote, want, read_back: port_limit(), tried, voted })
}

/// Take back every vote left in force through the PMIC's own folder:
/// `force_active` to 0 and `force_val` with it, as this phone's own init does as
/// its system goes down. The input current then falls back to what the port puts
/// it at. A node no vote is in force on is left as it is, and each node that was
/// held is said with what it reads once it is let go of.
pub fn release() -> Result<String> {
    let mounted = mount_debugfs();
    let mut said = Vec::new();
    for node in nodes() {
        let active = node.path.join(ACTIVE);
        let value = node.path.join(VALUE);
        let held = word(&active).is_some_and(|word| word != "0") || number::<u64>(&value).is_some_and(|voted| voted != 0);
        if !held {
            continue;
        }
        let took_back = |path: &Path, text: &str| written(path, text).map_err(|e| anyhow!("write {text:?} to {}: {}", path.display(), why(&e)));
        took_back(&active, "0")?;
        took_back(&value, "0")?;
        said.push(format!(
            "{}: {ACTIVE} is {} and {VALUE} is {}",
            node.name,
            word(&active).unwrap_or_else(|| "gone".into()),
            word(&value).unwrap_or_else(|| "gone".into())
        ));
    }
    if said.is_empty() {
        said.push(format!("no vote is in force under {DEBUGFS}/{} or {DEBUGFS}/{}", VOTABLE[0], VOTABLE[1]));
    }
    Ok(format!("{mounted}; {}", said.join("; ")))
}

/// Raise the current the configuration names, and again a few seconds later,
/// saying what the supplies read either side of each raise.
///
/// The raise is made on a thread of its own: it watches the port for seconds at
/// a time and tries each node of the PMIC's own folder in turn, and the rest of
/// the recovery works on whatever current it is given, so none of that is
/// waited for. The second raise is made because the driver settles the limit
/// again as the charger comes up.
pub fn start(charging: Option<&Charging>) {
    let Some(charging) = charging else {
        let _ = skyward_sys::kmsg("charging: the configuration names no current to raise");
        return;
    };
    let want = charging.input_current_limit;
    let raised = std::thread::Builder::new().name("charging".into()).spawn(move || {
        let _ = step("charging", || raise_and_report(want));
        std::thread::sleep(AGAIN);
        let _ = step("charging again", || raise_and_report(want));
    });
    if let Err(e) = raised {
        let _ = skyward_sys::kmsg(&format!("charging: no thread for the raise: {e}"));
    }
}

/// Raise the current to `want` µA and say what the supplies read before and
/// after it, as the command of its own says it.
pub fn raise_and_report(want: u64) -> Result<String> {
    let before = look();
    let outcome = raise_input_current(want)?;
    Ok(format!("{before}\n{}\nafter: {}", outcome.said(), look()))
}

/// Say what the supplies hold and what the PMIC's own folders hold, writing
/// nothing: debugfs is not mounted by this, since a reading leaves the phone as
/// it was, and a recovery that brought nothing up has none.
pub fn report() -> Result<()> {
    for supply in supplies()? {
        println!("{}", supply.said());
    }
    let nodes = nodes();
    if nodes.is_empty() {
        println!("no vote folder can be read: neither {DEBUGFS}/{} nor {DEBUGFS}/{} is there, and nothing here mounts debugfs", VOTABLE[0], VOTABLE[1]);
        return Ok(());
    }
    for node in nodes {
        println!(
            "{}: {ACTIVE} {}, {VALUE} {}, {STATUS} {}",
            node.path.display(),
            word(&node.path.join(ACTIVE)).unwrap_or_else(|| "-".into()),
            word(&node.path.join(VALUE)).unwrap_or_else(|| "-".into()),
            word(&node.path.join(STATUS)).unwrap_or_else(|| "-".into())
        );
    }
    Ok(())
}

/// Run one step of the raise, saying what it did as it does it: on the console,
/// and in the kernel's log, which is what a run that ends in a reset leaves
/// behind.
fn step<T: std::fmt::Display>(name: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
    match work() {
        Ok(done) => {
            println!("{name}: {done}");
            let _ = skyward_sys::kmsg(&format!("charging: {name}: {done}"));
            Ok(done)
        }
        Err(e) => {
            println!("{name}: FAILED: {e:#}");
            let _ = skyward_sys::kmsg(&format!("charging: {name}: FAILED: {e:#}"));
            Err(e)
        }
    }
}

/// What the supplies read now: the battery's own, and the one the port is
/// behind, which is the supply whose limit is raised.
fn look() -> String {
    let list = match supplies() {
        Ok(list) => list,
        Err(e) => return format!("the power supply class cannot be read: {e:#}"),
    };
    let mut said = Vec::new();
    match list.iter().find(|supply| supply.kind.as_deref() == Some("Battery")) {
        Some(battery) => said.push(format!(
            "battery: status {}, capacity {}%, current_now {} µA{}",
            battery.status.as_deref().unwrap_or("-"),
            or_dash(battery.capacity),
            or_dash(battery.current_now),
            match battery.current_now {
                Some(now) if now > 0 => " (positive: the battery takes current in)",
                Some(now) if now < 0 => " (negative: the battery gives current out)",
                _ => "",
            }
        )),
        None => said.push("battery: the class holds none".to_string()),
    }
    match list.iter().find(|supply| supply.is_the_port()) {
        Some(port) => said.push(format!(
            "usb: online {}, type {}, {LIMIT} {} µA, current_now {} µA",
            port.online.as_deref().unwrap_or("-"),
            port.kind.as_deref().unwrap_or("-"),
            or_dash(port.input_current_limit),
            or_dash(port.current_now)
        )),
        None => said.push("usb: the class holds no port".to_string()),
    }
    said.join("\n")
}

/// Every supply the kernel's class folder holds, read as they are now.
fn supplies() -> Result<Vec<Supply>> {
    supplies_under(Path::new(POWER_SUPPLY))
}

/// Every supply kept under `root`, in the order of their names.
fn supplies_under(root: &Path) -> Result<Vec<Supply>> {
    let entries = std::fs::read_dir(root).with_context(|| format!("read {}", root.display()))?;
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    dirs.sort();
    Ok(dirs.iter().map(|dir| Supply::read(dir)).collect())
}

/// What the port's supply says its limit is, in µA.
fn port_limit() -> Option<u64> {
    supplies().ok()?.into_iter().find(|supply| supply.is_the_port())?.input_current_limit
}

/// What the port takes in now, in µA: the port supply's own reading where the
/// phone has one, which is the current through the connector, and the battery's
/// where it has none. Positive is into the phone.
fn taking() -> Option<i64> {
    let list = supplies().ok()?;
    match list.iter().find(|supply| supply.is_the_port()).and_then(|port| port.current_now) {
        Some(now) => Some(now),
        None => list.iter().find(|supply| supply.kind.as_deref() == Some("Battery")).and_then(|battery| battery.current_now),
    }
}

/// The most the port took in over `how_long`, read each second: the driver
/// settles the rail a moment after it is voted on and the gauge counts in
/// bursts, so one reading is not what the charger takes.
fn watching(how_long: Duration) -> Option<i64> {
    let started = Instant::now();
    let mut most: Option<i64> = None;
    while started.elapsed() < how_long {
        std::thread::sleep(SAMPLING);
        if let Some(now) = taking() {
            most = Some(most.map_or(now, |most| most.max(now)));
        }
    }
    most
}

/// Every `input_current_limit` under `root`, in the root's own folders and down
/// to `depth` folders below it, each folder once: a supply's folder shows both
/// in the class folder and where its driver keeps it, and the class folder's
/// entries are links into those.
fn limits(root: &Path, depth: usize) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for path in entries.flatten().map(|entry| entry.path()) {
            // A phone's own tree is full of links, some of them back to folders
            // already walked: the folder behind each is walked once.
            let behind = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen.insert(behind) {
                continue;
            }
            let limit = path.join(LIMIT);
            if limit.is_file() {
                found.push(limit);
            }
            if depth > 0 && path.is_dir() {
                walk(&path, depth - 1, found, seen);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, depth, &mut found, &mut HashSet::new());
    found.sort();
    found
}

/// Write `want` into one limit file, saying what it held and what the kernel
/// took. A write the driver takes is read back: the driver may settle on another
/// value, and what it settled on is what the charger takes.
fn raise_at(path: &Path, want: u64) -> Tried {
    let before = number(path);
    let after = match written(path, &want.to_string()) {
        Ok(()) => match number(path) {
            Some(read) => Ok(read),
            None => Err("nothing read back".to_string()),
        },
        Err(e) => Err(why(&e)),
    };
    Tried { path: path.to_path_buf(), before, after }
}

/// What the driver took of the files written, where it took any. A file that
/// reads back the value it held before took nothing, whatever its write
/// returned: a driver that will not have the value may still say it wrote it,
/// and that file is one the next way has to make up for.
fn took(tried: &[Tried], want: u64) -> Option<u64> {
    tried.iter().find_map(|t| match t.after {
        Ok(read) if read == want => Some(read),
        Ok(read) if read > 0 && Some(read) != t.before => Some(read),
        _ => None,
    })
}

/// Vote `want` µA through the PMIC's own folders, node by node in the order they
/// are tried, and say what came of each.
///
/// A node the port is not seen to take more of is put back as it held before the
/// next one is tried: a vote left in force would hold the current where that
/// node put it, and the next one would be measured through it. Where no node
/// takes it, the error says what every node answered, and what each says it is
/// holding.
fn vote(want: u64) -> Result<Vec<Voted>> {
    let mounted = mount_debugfs();
    let nodes = nodes();
    if nodes.is_empty() {
        bail!(
            "no node of {DEBUGFS}/{} or {DEBUGFS}/{} holds both {ACTIVE} and {VALUE}: {mounted}",
            VOTABLE[0],
            VOTABLE[1]
        );
    }
    let baseline = taking();
    let mut voted = Vec::new();
    for node in nodes {
        let mut made = one(&node, want, baseline);
        if !made.taken() {
            made.undone = Some(put_back(&node, &made));
        }
        let kept = made.taken();
        voted.push(made);
        if kept {
            return Ok(voted);
        }
    }
    let files: Vec<String> = voted.iter().map(Voted::said).collect();
    bail!("{mounted}; no node took {want} µA: {}", files.join("; "))
}

/// Vote `want` µA through one node, and watch what the port takes of it.
fn one(node: &Node, want: u64, baseline: Option<i64>) -> Voted {
    let before = number(&node.path.join(VALUE));
    let active = word(&node.path.join(ACTIVE));
    let turned = written(&node.path.join(ACTIVE), "1").map_err(|e| format!("{ACTIVE} was not turned on: {}", why(&e)));
    let (wrote, unit, after) = match turned {
        Ok(()) => force(node, want),
        Err(why) => (0, "mA", Err(why)),
    };
    let took = match (&after, baseline) {
        (Ok(_), Some(before)) => watching(SETTLE).map(|after| (before, after)),
        _ => None,
    };
    Voted { node: node.clone(), active, before, wrote, unit, after, took, undone: None }
}

/// Write `want` µA into the node's `force_val` in the unit its own values tell,
/// and read back what the kernel kept of it.
///
/// The folder takes `force_val` in milliamps on this phone — its own init votes
/// 500 for a port that gives 500 mA — but a folder that says otherwise says it
/// through its own values: the vote and the port's limit are the same current,
/// so one being a thousand times the other tells which unit is which, and a
/// folder holding nothing to compare is taken as milliamps. A unit guessed
/// wrong comes back a thousand times off, so what the port's limit reads after
/// the write settles it, and it is written again in the other unit.
fn force(node: &Node, want: u64) -> (u64, &'static str, std::result::Result<u64, String>) {
    let value = node.path.join(VALUE);
    let mut unit = scale(number(&value), port_limit());
    let mut wrote = unit.of(want);
    let write = |wrote: u64| written(&value, &wrote.to_string()).map_err(|e| format!("write {wrote} to {}: {}", value.display(), why(&e)));
    if let Err(why) = write(wrote) {
        return (wrote, unit.said(), Err(why));
    }
    if let Some(read) = port_limit()
        && read != want
        && read.saturating_mul(1000) == want
    {
        unit = unit.other();
        wrote = unit.of(want);
        if let Err(why) = write(wrote) {
            return (wrote, unit.said(), Err(why));
        }
    }
    (wrote, unit.said(), number(&value).ok_or_else(|| "nothing read back".to_string()))
}

/// Put a node back as it held before the vote was made in it: `force_val` to
/// what it held, and then `force_active`, which is what makes the value mean
/// anything at all.
fn put_back(node: &Node, made: &Voted) -> String {
    let value = node.path.join(VALUE);
    let active = node.path.join(ACTIVE);
    let mut said = Vec::new();
    match made.before {
        Some(before) => match written(&value, &before.to_string()) {
            Ok(()) => said.push(format!("{VALUE} back to {before}")),
            Err(e) => said.push(format!("{VALUE} not put back: {}", why(&e))),
        },
        None => said.push(format!("{VALUE} held nothing to put back")),
    }
    let back = made.active.clone().unwrap_or_else(|| "0".into());
    match written(&active, &back) {
        Ok(()) => said.push(format!("{ACTIVE} back to {back}")),
        Err(e) => said.push(format!("{ACTIVE} not turned off: {}", why(&e))),
    }
    said.join(", ")
}

/// Which unit the PMIC's folder takes `force_val` in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scale {
    Milli,
    Micro,
}

impl Scale {
    /// The value `force_val` takes for `micros` µA.
    fn of(self, micros: u64) -> u64 {
        match self {
            Scale::Milli => micros / 1000,
            Scale::Micro => micros,
        }
    }

    fn said(self) -> &'static str {
        match self {
            Scale::Milli => "mA",
            Scale::Micro => "µA",
        }
    }

    fn other(self) -> Scale {
        match self {
            Scale::Milli => Scale::Micro,
            Scale::Micro => Scale::Milli,
        }
    }
}

/// The unit the folder takes `force_val` in, as the vote it holds now and the
/// port's limit tell: they are the same current, so one being a thousand times
/// the other says which is in what. A folder that holds nothing to compare — a
/// vote of 0, or no port — is taken as milliamps, which is what this phone's own
/// init writes.
fn scale(voted: Option<u64>, limit: Option<u64>) -> Scale {
    match (voted, limit) {
        (Some(voted), Some(limit)) if voted > 0 && limit > 0 => {
            if voted.saturating_mul(1000) == limit {
                Scale::Milli
            } else if voted == limit {
                Scale::Micro
            } else {
                Scale::Milli
            }
        }
        _ => Scale::Milli,
    }
}

/// Mount the kernel's debug filesystem, which a recovery leaves unmounted, so
/// the PMIC's own votes can be read and made, and say how it went. It is
/// idempotent: one already mounted is found and left as it is.
fn mount_debugfs() -> String {
    let at = Path::new(DEBUGFS);
    if skyward_block::mount::is_mount_point(at).unwrap_or(false) || VOTABLE.iter().any(|root| at.join(root).is_dir()) {
        return format!("{DEBUGFS} is mounted already");
    }
    if let Err(e) = std::fs::create_dir_all(at) {
        return format!("{DEBUGFS} was not made for {DEBUGFS_DEVICE} ({e})");
    }
    match skyward_block::mount::mount(Path::new(DEBUGFS_DEVICE), at, DEBUGFS_DEVICE, &[]) {
        Ok(()) => format!("mounted {DEBUGFS_DEVICE} at {DEBUGFS}"),
        Err(e) => format!("{DEBUGFS} was not mounted ({e:#})"),
    }
}

/// Write `text` into a file that is already there, as the kernel's own files
/// are. None of them is made here: one a driver has taken away is one this has
/// nothing to say to, and a write that made it would be a file in sysfs that
/// answers nothing.
fn written(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.write_all(format!("{text}\n").as_bytes())
}

/// The word a file holds, trimmed, where it can be read at all.
fn word(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|text| text.trim().to_string())
}

/// The number a file holds, where it can be read and is one.
fn number<T: std::str::FromStr>(path: &Path) -> Option<T> {
    word(path).and_then(|word| word.parse().ok())
}

/// `said` as it is, or a dash where there is none to say.
fn or_dash<T: std::fmt::Display>(said: Option<T>) -> String {
    said.map(|said| said.to_string()).unwrap_or_else(|| "-".into())
}

/// The names of the errno values these files give, as the kernel numbers them.
/// Anything else is said by its number.
const ERRNOS: [(i32, &str); 11] = [
    (1, "EPERM"),
    (2, "ENOENT"),
    (5, "EIO"),
    (13, "EACCES"),
    (16, "EBUSY"),
    (19, "ENODEV"),
    (22, "EINVAL"),
    (28, "ENOSPC"),
    (30, "EROFS"),
    (38, "ENOSYS"),
    (95, "EOPNOTSUPP"),
];

/// Why a write failed, as the errno the kernel gave, named where it is one these
/// files are known to answer with.
fn why(e: &std::io::Error) -> String {
    let Some(number) = e.raw_os_error() else { return e.to_string() };
    match ERRNOS.iter().find(|(errno, _)| *errno == number) {
        Some((_, name)) => format!("{name} ({number})"),
        None => format!("errno {number}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree as a driver's own folder is: the limit a few folders down, and
    /// one in the folder itself.
    fn tree() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for path in ["usb/input_current_limit", "soc/4000.charger/input_current_limit", "soc/4000.charger/temp"] {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "100000\n").unwrap();
        }
        root
    }

    #[test]
    fn a_limit_is_looked_for_in_the_root_and_the_folders_below_it() {
        let root = tree();
        let at = root.path();
        let found: Vec<String> = limits(at, 0).iter().map(|p| p.strip_prefix(at).unwrap().display().to_string()).collect();
        assert_eq!(found, ["usb/input_current_limit"], "the root's own folders alone");
        let found: Vec<String> = limits(at, 7).iter().map(|p| p.strip_prefix(at).unwrap().display().to_string()).collect();
        assert_eq!(found, ["soc/4000.charger/input_current_limit", "usb/input_current_limit"], "the folders below too, in order");
        assert!(limits(&at.join("nothing"), 7).is_empty(), "a folder that is not there holds no limit");
    }

    #[test]
    fn a_write_is_read_back_as_the_value_the_driver_settled_on() {
        let root = tree();
        let path = root.path().join("usb/input_current_limit");
        let tried = raise_at(&path, 900_000);
        assert_eq!(tried.before, Some(100_000));
        assert_eq!(tried.after, Ok(900_000));
        assert_eq!(took(std::slice::from_ref(&tried), 900_000), Some(900_000), "what the driver took is what it settled on");
        assert_eq!(tried.said(), format!("{}: 100000 -> 900000 µA", path.display()));
        let kept = Tried { path: path.clone(), before: Some(100_000), after: Ok(100_000) };
        assert_eq!(took(std::slice::from_ref(&kept), 900_000), None, "a file that reads back what it held took nothing");
        let settled = Tried { path: path.clone(), before: Some(100_000), after: Ok(300_000) };
        assert_eq!(took(std::slice::from_ref(&settled), 900_000), Some(300_000), "a driver that settled on less took that much");
        let missing = raise_at(&root.path().join("gone"), 1);
        assert_eq!(missing.before, None);
        assert_eq!(missing.after, Err("ENOENT (2)".to_string()), "a file that is not there takes nothing, and none is made");
        assert!(!root.path().join("gone").exists(), "the write makes no file in the tree it reads");
        assert_eq!(took(&[missing], 1), None);
    }

    #[test]
    fn a_refused_write_is_said_by_its_errno() {
        assert_eq!(why(&std::io::Error::from_raw_os_error(22)), "EINVAL (22)");
        assert_eq!(why(&std::io::Error::from_raw_os_error(4242)), "errno 4242", "one these files are not known to answer with");
    }

    #[test]
    fn the_folder_is_taken_as_milliamps_unless_its_own_values_say_otherwise() {
        assert_eq!(scale(Some(500), Some(500_000)), Scale::Milli, "the init's own vote of 500 for a port of 500 mA");
        assert_eq!(scale(Some(500_000), Some(500_000)), Scale::Micro, "a vote and a limit that are the same current");
        assert_eq!(scale(Some(0), Some(100_000)), Scale::Milli, "a vote of nothing to compare with");
        assert_eq!(scale(None, None), Scale::Milli, "no folder read at all");
        assert_eq!(scale(Some(100), Some(900_000)), Scale::Milli, "values that are neither, as the init's scale has them");
        assert_eq!(Scale::Milli.of(900_000), 900);
        assert_eq!(Scale::Micro.of(900_000), 900_000);
        assert_eq!(Scale::Milli.other(), Scale::Micro);
        assert_eq!((Scale::Milli.said(), Scale::Micro.said()), ("mA", "µA"));
    }

    #[test]
    fn a_supply_is_read_as_it_says_itself() {
        let root = tempfile::tempdir().unwrap();
        let usb = root.path().join("usb");
        std::fs::create_dir_all(&usb).unwrap();
        for (name, value) in [
            ("type", "USB\n"),
            ("online", "1\n"),
            ("status", "Charging\n"),
            ("current_now", "-1234560\n"),
            ("input_current_limit", "900000\n"),
        ] {
            std::fs::write(usb.join(name), value).unwrap();
        }
        let supply = Supply::read(&usb);
        assert_eq!(supply.name, "usb");
        assert_eq!((supply.kind.as_deref(), supply.online.as_deref()), (Some("USB"), Some("1")));
        assert_eq!((supply.current_now, supply.input_current_limit), (Some(-1_234_560), Some(900_000)));
        assert_eq!(supply.capacity, None, "a port has none");
        assert!(supply.is_the_port());
        assert_eq!(supply.said(), "usb: type USB, online 1, status Charging, capacity -, current_now -1234560, input_current_limit 900000");

        let battery = root.path().join("battery");
        std::fs::create_dir_all(&battery).unwrap();
        std::fs::write(battery.join("type"), "Battery\n").unwrap();
        std::fs::write(battery.join("capacity"), "61\n").unwrap();
        let battery = Supply::read(&battery);
        assert_eq!((battery.kind.as_deref(), battery.capacity), (Some("Battery"), Some(61)));
        assert!(!battery.is_the_port(), "the battery is not where the limit is raised");
        let all = supplies_under(root.path()).unwrap();
        assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["battery", "usb"], "in the order of their names");
    }

    /// A node of the PMIC's own folder, as the folder this generation keeps
    /// names it.
    fn node(name: &str) -> Node {
        Node { name: name.to_string(), path: Path::new("/sys/kernel/debug/business-votable").join(name) }
    }

    #[test]
    fn a_node_is_one_holding_both_files_a_vote_is_written_into() {
        let root = tempfile::tempdir().unwrap();
        for name in ["buck_5v_ich", "input_voltage"] {
            std::fs::create_dir_all(root.path().join(name)).unwrap();
        }
        for file in [ACTIVE, VALUE, STATUS] {
            std::fs::write(root.path().join("buck_5v_ich").join(file), "0\n").unwrap();
        }
        std::fs::write(root.path().join("input_voltage").join(STATUS), "0\n").unwrap();
        let named = |name: &str| Node { name: name.to_string(), path: root.path().join(name) };
        assert!(named("buck_5v_ich").is_a_vote(), "a folder with both files is one to vote through, whatever it is called");
        assert!(!named("input_voltage").is_a_vote(), "a folder with only a status is not");
    }

    #[test]
    fn the_nodes_are_tried_from_the_ports_own_rail_down() {
        let mut nodes = ["buck_9v_in", "single_chg_cur", "USB_ICL", "buck_5v_ich", "input_voltage", "buck_input", "buck_5v_in", "qcom_charge_cur"]
            .map(node)
            .to_vec();
        nodes.sort_by_key(|a| a.rank());
        let order: Vec<&str> = nodes.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(
            order,
            ["buck_5v_ich", "USB_ICL", "buck_input", "single_chg_cur", "buck_5v_in", "qcom_charge_cur", "buck_9v_in", "input_voltage"],
            "the rail the port comes in on first, the rest after it, and the ones naming no current last"
        );
    }

    /// A vote made through `buck_5v_ich`, as this generation keeps it, that the
    /// port took more of.
    fn kept() -> Voted {
        Voted {
            node: node("buck_5v_ich"),
            active: Some("0".into()),
            before: Some(500),
            wrote: 900,
            unit: "mA",
            after: Ok(900),
            took: Some((294_000, 512_000)),
            undone: None,
        }
    }

    #[test]
    fn a_vote_counts_only_once_the_port_is_seen_to_take_more() {
        assert!(kept().taken(), "the folder took the value and the port took more");
        let settled = Voted { took: Some((294_000, 296_000)), ..kept() };
        assert!(!settled.taken(), "a folder that took the value and left the rail where it was has done nothing");
        let unread = Voted { after: Err("EACCES (13)".into()), ..kept() };
        assert!(!unread.taken(), "a value the folder did not keep is no vote at all");
        let other = Voted { after: Ok(500), ..kept() };
        assert!(!other.taken(), "a value the folder settled elsewhere is not the one asked for");
        let unwatched = Voted { took: None, ..kept() };
        assert!(unwatched.taken(), "with no supply to watch the port through, what the folder reads back is all there is");
    }

    #[test]
    fn a_vote_says_the_node_it_went_through_and_what_the_port_took() {
        assert_eq!(
            kept().said(),
            "business-votable/buck_5v_ich: force_active 0 -> 1, force_val 500 -> 900 mA; the port took 294000 -> 512000 µA"
        );
        let taken_back = Voted { undone: Some("force_val back to 500, force_active back to 0".into()), ..kept() };
        assert!(taken_back.said().ends_with(", taken back: force_val back to 500, force_active back to 0"), "{}", taken_back.said());
        let settled = Voted { took: Some((294_000, 296_000)), ..kept() };
        assert!(settled.said().ends_with("the port took 294000 -> 296000 µA"), "{}", settled.said());
        let unwatched = Voted { took: None, ..kept() };
        assert!(unwatched.said().ends_with("the port could not be watched"), "{}", unwatched.said());
    }

    #[test]
    fn a_raise_says_the_way_it_took_and_what_the_kernel_reads_now() {
        let tried = vec![Tried { path: "/sys/class/power_supply/usb/input_current_limit".into(), before: Some(100_000), after: Ok(900_000) }];
        let outcome = Outcome { via: Via::Limit, want: 900_000, read_back: Some(900_000), tried, voted: Vec::new() };
        assert_eq!(
            outcome.said(),
            "through input_current_limit, at /sys/class/power_supply/usb/input_current_limit: 100000 -> 900000 µA; \
             the port's input_current_limit file reads 900000 µA"
        );
        let outcome = Outcome { via: Via::Vote, want: 900_000, read_back: Some(0), tried: Vec::new(), voted: vec![kept()] };
        assert_eq!(
            outcome.said(),
            "voted through business-votable/buck_5v_ich: force_active 0 -> 1, force_val 500 -> 900 mA; \
             the port took 294000 -> 512000 µA; the port's input_current_limit file reads 0 µA, not the 900000 µA asked for",
            "the port's own file is an empty one on this generation, and the vote is what moved the current"
        );
        let short = Outcome { read_back: Some(300_000), ..outcome };
        assert!(short.said().ends_with("reads 300000 µA, not the 900000 µA asked for"), "{}", short.said());
    }

    #[test]
    fn a_raise_to_nothing_is_refused() {
        assert!(raise_input_current(0).is_err());
    }
}
