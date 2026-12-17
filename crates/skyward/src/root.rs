//! Rooting the installed system with a tool the image carries, and taking
//! its root away: what the root page reads of the phone, and the writing
//! of init_boot it asks for.

use skyward_ui::app::{RootBlock, RootStanding, RootTool};

/// A tool the image carries: what the page says of it, and the two files
/// it roots with.
pub struct Tool {
    pub about: RootTool,
    pub init: Vec<u8>,
    pub module: Vec<u8>,
}

/// What every symbol of KernelSU's in a kernel starts with, and the name
/// its module has once loaded.
const SYMBOLS: &str = "ksu_";
const MODULE: &str = "kernelsu";

/// Whether a kernel's symbol table, as /proc/kallsyms gives it, names
/// KernelSU.
pub fn names_root(symbols: &str) -> bool {
    symbols.lines().filter_map(|line| line.split_whitespace().nth(2)).any(|symbol| symbol.starts_with(SYMBOLS))
}

/// Whether KernelSU's module is among those loaded, as /proc/modules
/// lists them.
pub fn module_loaded(modules: &str) -> bool {
    modules.lines().any(|line| line.split_whitespace().next() == Some(MODULE))
}

/// Why the kernel of release `release` is not rooted by a module of the
/// family `wanted`; nothing where it can be, or is. A recovery starts
/// from the init_boot the system does, so a phone rooted by a module has
/// the module loaded here too, and its symbols are no sign of root built
/// into the kernel.
pub fn kernel_state(release: &str, wanted: &str, symbols_name_it: bool, module_loaded: bool) -> Option<RootBlock> {
    if symbols_name_it && !module_loaded {
        return Some(RootBlock::BuiltIn);
    }
    match skyward_config::kernel_family(release) {
        None => Some(RootBlock::OwnKernel),
        Some(family) if family != wanted => Some(RootBlock::OtherFamily),
        Some(_) => None,
    }
}

/// Whether the bootloader checks what it starts, by what it says of
/// itself and, where a system's kernel keeps that from being read, by the
/// state it started the phone in: green and yellow are a locked phone's.
/// One that says neither is taken as unlocked, as it has to be for a
/// recovery of its own to have started on it.
pub fn locked(device_state: Option<&str>, verified: Option<&str>) -> bool {
    match (device_state, verified) {
        (Some(state), _) => state == "locked",
        (None, Some(started)) => matches!(started, "green" | "yellow"),
        (None, None) => false,
    }
}

/// Whether a ramdisk is rooted, by the first program and the module it
/// carries where it carries them, and with which of `tools`.
pub fn standing(carried: Option<(&[u8], &[u8])>, tools: &[Tool]) -> RootStanding {
    match carried {
        None => RootStanding::NotRooted,
        Some((init, module)) => RootStanding::Rooted { tool: tools.iter().find(|t| t.init == init && t.module == module).map(|t| t.about.id.clone()) },
    }
}

/// Put `image` where `was` is, through `write`, and read it back through
/// `read`. Where it does not go in whole, what was there is written back:
/// a phone starts its system and its recovery alike from init_boot, and
/// half of a new one starts neither.
pub fn put(was: &[u8], image: &[u8], write: impl Fn(&[u8]) -> anyhow::Result<()>, read: impl Fn() -> anyhow::Result<Vec<u8>>) -> anyhow::Result<()> {
    let went_in = |data: &[u8]| -> anyhow::Result<()> {
        write(data)?;
        anyhow::ensure!(read()? == data, "it does not read back as it was written");
        Ok(())
    };
    let Err(why) = went_in(image) else { return Ok(()) };
    match went_in(was) {
        Ok(()) => Err(why.context("nothing is changed: what was there is put back")),
        Err(lost) => Err(why.context(format!("what was there could not be put back either ({lost:#}): write the system's own init_boot from a computer before restarting"))),
    }
}

#[cfg(target_os = "android")]
pub use phone::*;

#[cfg(target_os = "android")]
mod phone {
    use super::*;
    use anyhow::{bail, Context, Result};
    use skyward_bootimg::{root, BootImage, Ramdisk};
    use skyward_ui::app::{RootEnd, RootOverview};
    use skyward_vab::Slot;
    use std::fs;
    use std::io::{Read, Write};
    use std::os::fd::RawFd;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Sender};

    /// The kernel's release, its symbols and the modules it has loaded.
    const RELEASE: &str = "/proc/sys/kernel/osrelease";
    const KALLSYMS: &str = "/proc/kallsyms";
    const MODULES: &str = "/proc/modules";

    /// What the bootloader says of whether it checks what it starts, and
    /// the state it started the phone in.
    const DEVICE_STATE: &str = "androidboot.vbmeta.device_state";
    const VERIFIED: &str = "androidboot.verifiedbootstate";

    /// The files of a tool in its folder, as the image packer names them.
    const INIT: &str = "init";
    const KO: &str = "kernelsu.ko";
    const ABOUT: &str = "tool.toml";

    fn folder() -> PathBuf {
        Path::new("/").join(skyward_config::ramdisk::ROOT)
    }

    /// The tools the image carries for kernels of the family `kmi`, in the
    /// order of their folders' names; none where it carries none.
    pub fn tools(kmi: &str) -> Result<Vec<Tool>> {
        let folder = folder();
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).with_context(|| format!("read {}", folder.display())),
        };
        let mut folders: Vec<PathBuf> = entries.collect::<std::io::Result<Vec<_>>>().with_context(|| format!("read {}", folder.display()))?.into_iter().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        folders.sort();
        let mut tools = Vec::new();
        for at in folders {
            let id = at.file_name().and_then(|n| n.to_str()).with_context(|| format!("{} has no plain name", at.display()))?.to_string();
            let read = |name: &str| fs::read(at.join(name)).with_context(|| format!("read {}", at.join(name).display()));
            let about = skyward_config::RootTool::parse(&String::from_utf8(read(ABOUT)?).with_context(|| format!("{} is not text", at.join(ABOUT).display()))?)?;
            // A module for another family of kernel loads on none here.
            if about.kmi != kmi {
                skyward_sys::kmsg(&format!("{} is for kernels of {}, and is left out", at.display(), about.kmi))?;
                continue;
            }
            tools.push(Tool { about: RootTool { id, name: about.name, version: about.version }, init: read(INIT)?, module: read(KO)? });
        }
        Ok(tools)
    }

    /// The init_boot partition of the slot the phone started from: the
    /// kernel running here is the one that slot starts, and no other is
    /// judged by it.
    fn init_boot() -> Result<(Slot, PathBuf)> {
        let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
        Ok((slot, skyward_systems::store::partition(Path::new(skyward_block::BY_NAME), skyward_systems::store::INIT_BOOT, slot)))
    }

    fn whole(partition: &Path) -> Result<Vec<u8>> {
        let mut file = fs::File::open(partition).with_context(|| format!("open {}", partition.display()))?;
        skyward_block::drop_cache(&file)?;
        let mut image = Vec::new();
        file.read_to_end(&mut image).with_context(|| format!("read {}", partition.display()))?;
        Ok(image)
    }

    /// Why nothing is written at all now, if anything stops it: a locked
    /// bootloader, the second system's boot set in the boot partitions, or
    /// an update that starts next and has not yet.
    fn held_back(slot: Slot) -> Result<Option<RootBlock>> {
        if locked(skyward_block::boot_param(DEVICE_STATE)?.as_deref(), skyward_block::boot_param(VERIFIED)?.as_deref()) {
            return Ok(Some(RootBlock::Locked));
        }
        // A switch cut off part way has the boot partitions between the
        // two systems' sets, which the systems page finishes.
        let systems = skyward_systems::install::state()?;
        if systems.occupied.is_some() || systems.switching.is_some() {
            return Ok(Some(RootBlock::SecondSystem));
        }
        if crate::systems::next_slot()? != slot {
            return Ok(Some(RootBlock::Restart));
        }
        Ok(None)
    }

    /// What the page shows: the kernel, the tools, whether the installed
    /// system is rooted, and why it is not to be where it is not.
    fn read(kmi: &str, tools: &[Tool]) -> Result<RootOverview> {
        let release = fs::read_to_string(RELEASE).with_context(|| format!("read {RELEASE}"))?.trim().to_string();
        let (slot, partition) = init_boot()?;
        let image = BootImage::parse(&whole(&partition)?).with_context(|| format!("read {}", partition.display()))?;
        let ramdisk = Ramdisk::decode(&image.ramdisk).with_context(|| format!("read the ramdisk of {}, which is read only where it is packed as LZ4", partition.display()))?;
        let block = match held_back(slot)? {
            Some(block) => Some(block),
            None => {
                let symbols = fs::read_to_string(KALLSYMS).with_context(|| format!("read {KALLSYMS}"))?;
                let modules = fs::read_to_string(MODULES).with_context(|| format!("read {MODULES}"))?;
                kernel_state(&release, kmi, names_root(&symbols), module_loaded(&modules))
            }
        };
        Ok(RootOverview { release, tools: tools.iter().map(|t| t.about.clone()).collect(), standing: standing(root::carried(&ramdisk), tools), block })
    }

    /// Write init_boot with `change` made to its ramdisk, and read it back.
    /// Nothing is written where something stops every write, where the
    /// change is refused, or where the image would not fit.
    fn rewrite(change: impl FnOnce(&mut Ramdisk) -> Result<(), root::Refused>) -> Result<()> {
        let (slot, partition) = init_boot()?;
        if let Some(block) = held_back(slot)? {
            bail!("nothing is written now: {block:?}");
        }
        let was = whole(&partition)?;
        let mut image = root::patched(&was, was.len(), change)?;
        image.resize(was.len(), 0);
        let write = |data: &[u8]| -> Result<()> {
            let mut file = fs::OpenOptions::new().write(true).open(&partition).with_context(|| format!("open {}", partition.display()))?;
            file.write_all(data).with_context(|| format!("write {}", partition.display()))?;
            file.sync_all().with_context(|| format!("write {}", partition.display()))
        };
        put(&was, &image, write, || whole(&partition)).with_context(|| format!("write {}", partition.display()))
    }

    pub enum Task {
        /// Read the phone for the page.
        Read,
        /// Root with the tool of this id.
        Root(String),
        /// Take the root away.
        Remove,
    }

    pub enum Event {
        /// How the writing asked for ended.
        Ended(RootEnd),
        /// What the page shows, read after every task.
        Read(Result<RootOverview, String>),
    }

    /// The work on root, from a thread of its own.
    pub struct Worker {
        /// The thread ends once it has no more tasks to take: this end
        /// goes before the thread is waited for, being the field before it.
        tasks: Sender<Task>,
        /// The tasks sent and not yet ended.
        pending: usize,
        worker: skyward_sys::worker::Worker<Event>,
    }

    impl Worker {
        /// Start the thread; `kmi` is the family of kernel the device's
        /// configuration names, and `tools` what the image carries.
        pub fn start(kmi: String, tools: Vec<Tool>) -> Result<Worker> {
            let (tasks, todo) = mpsc::channel::<Task>();
            let worker = skyward_sys::worker::Worker::start("root", move |tell| {
                for task in todo {
                    let ended = match task {
                        Task::Read => None,
                        Task::Root(id) => Some(match tools.iter().find(|t| t.about.id == id) {
                            Some(tool) => match read(&kmi, &tools).and_then(|o| match o.block {
                                // The page offers no rooting where the kernel
                                // is not to be rooted; nor does the work.
                                Some(block) if block.stops_rooting() => bail!("this kernel is not rooted this way: {block:?}"),
                                _ => rewrite(|rd| root::root(rd, &tool.init, &tool.module)),
                            }) {
                                Ok(()) => RootEnd::Rooted(id),
                                Err(e) => RootEnd::Failed(format!("{e:#}")),
                            },
                            None => RootEnd::Failed(format!("the image carries no tool named {id}")),
                        }),
                        Task::Remove => Some(match rewrite(root::unroot) {
                            Ok(()) => RootEnd::Removed,
                            Err(e) => RootEnd::Failed(format!("{e:#}")),
                        }),
                    };
                    if let Some(end) = ended {
                        let _ = skyward_sys::kmsg(&format!("root: {end:?}"));
                        tell.tell(Event::Ended(end));
                    }
                    tell.tell(Event::Read(read(&kmi, &tools).map_err(|e| format!("{e:#}"))));
                }
            })?;
            Ok(Worker { tasks, pending: 0, worker })
        }

        pub fn send(&mut self, task: Task) {
            self.tasks.send(task).expect("the root worker takes tasks while the screen holds it");
            self.pending += 1;
        }

        /// Readable while events wait.
        pub fn fd(&self) -> RawFd {
            self.worker.fd()
        }

        /// Whether a task is under way or waiting.
        pub fn busy(&self) -> bool {
            self.pending > 0
        }

        /// The events since the last call.
        pub fn events(&mut self) -> Vec<Event> {
            let events = self.worker.events();
            self.pending -= events.iter().filter(|e| matches!(e, Event::Read(_))).count();
            events
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kernel_is_judged_by_its_release_and_by_what_it_has_loaded() {
        let fits = "6.1.75-android14-11-gabc";
        assert_eq!(kernel_state(fits, "android14-6.1", false, false), None);
        assert_eq!(kernel_state(fits, "android14-6.1", true, true), None, "rooted by a module, as seen from the recovery");
        assert_eq!(kernel_state(fits, "android14-6.1", true, false), Some(RootBlock::BuiltIn));
        assert_eq!(kernel_state("6.1.176-gedb8ab6735be", "android14-6.1", false, false), Some(RootBlock::OwnKernel));
        assert_eq!(kernel_state("6.1.176-gedb8ab6735be", "android14-6.1", true, false), Some(RootBlock::BuiltIn), "what is built in is said first");
        assert_eq!(kernel_state("6.12.23-android16-5-gabc", "android14-6.1", false, false), Some(RootBlock::OtherFamily));
    }

    #[test]
    fn only_a_kernel_known_not_to_take_the_module_stops_rooting() {
        assert!(!RootBlock::OwnKernel.stops_rooting(), "one that names no family may take it");
        for block in [RootBlock::OtherFamily, RootBlock::BuiltIn, RootBlock::Locked, RootBlock::SecondSystem, RootBlock::Restart] {
            assert!(block.stops_rooting(), "{block:?}");
        }
    }

    #[test]
    fn a_write_that_does_not_read_back_is_undone() {
        use std::cell::RefCell;
        let written: RefCell<Vec<Vec<u8>>> = RefCell::new(Vec::new());
        let write = |data: &[u8]| -> anyhow::Result<()> {
            written.borrow_mut().push(data.to_vec());
            Ok(())
        };
        // What was written last is what is read, where the device keeps it.
        let keeps = || -> anyhow::Result<Vec<u8>> { Ok(written.borrow().last().cloned().unwrap_or_default()) };
        put(b"old", b"new", write, keeps).unwrap();
        assert_eq!(*written.borrow(), [b"new".to_vec()]);

        written.borrow_mut().clear();
        // The new image reads back wrong; the old one reads back as written.
        let loses_new = || -> anyhow::Result<Vec<u8>> {
            let last = written.borrow().last().cloned().unwrap_or_default();
            Ok(if last == b"new" { b"n?w".to_vec() } else { last })
        };
        let refused = put(b"old", b"new", write, loses_new).unwrap_err().to_string();
        assert_eq!(*written.borrow(), [b"new".to_vec(), b"old".to_vec()], "what was there goes back");
        assert!(refused.contains("put back"), "{refused}");

        written.borrow_mut().clear();
        let loses_all = || -> anyhow::Result<Vec<u8>> { Ok(b"???".to_vec()) };
        let lost = put(b"old", b"new", write, loses_all).unwrap_err().to_string();
        assert!(lost.contains("could not be put back"), "{lost}");
    }

    #[test]
    fn a_bootloader_is_locked_only_where_it_says_so() {
        assert!(locked(Some("locked"), Some("green")));
        assert!(!locked(Some("unlocked"), Some("orange")));
        assert!(!locked(None, Some("orange")), "a system that hides the first still starts orange");
        assert!(locked(None, Some("green")));
        assert!(locked(None, Some("yellow")));
        assert!(!locked(None, None), "a recovery of its own does not start on a locked phone at all");
        assert!(!locked(Some("unlocked"), Some("green")), "what it says of itself comes first");
    }

    #[test]
    fn the_tool_a_phone_is_rooted_with_is_told_by_its_files() {
        let tool = |id: &str, init: &[u8], module: &[u8]| Tool { about: RootTool { id: id.into(), name: id.into(), version: "v1".into() }, init: init.to_vec(), module: module.to_vec() };
        let tools = vec![tool("kernelsu", b"i1", b"m1"), tool("sukisu", b"i2", b"m2")];
        assert_eq!(standing(None, &tools), RootStanding::NotRooted);
        assert_eq!(standing(Some((b"i2", b"m2")), &tools), RootStanding::Rooted { tool: Some("sukisu".into()) });
        assert_eq!(standing(Some((b"i1", b"other")), &tools), RootStanding::Rooted { tool: None });
    }

    #[test]
    fn a_kernel_names_root_built_in_by_its_symbols_and_a_module_by_its_name() {
        assert!(names_root("ffffffc008123456 t ksu_handle_prctl\n"));
        assert!(names_root("0000000000000000 T ksu_init\t[other]\n"));
        assert!(!names_root("ffffffc008123456 t tksu_handle\nffffffc008123457 T do_ksu_thing\n"));
        assert!(module_loaded("fuse 12345 0 - Live 0x0\nkernelsu 540672 0 - Live 0x0000000000000000 (O)\n"));
        assert!(!module_loaded("kernelsu_helper 1 0 - Live 0x0\nfuse 12345 0 - Live 0x0\n"));
    }
}
