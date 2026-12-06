//! The KernelSU page: what the kernel the phone runs is, which
//! implementation of KernelSU's patch the image carries, and whether the
//! slot's boot image carries the patch, which the page puts in or takes out
//! on a swipe.
//!
//! The patch is the one `ksud boot-patch` makes, of the module built for the
//! kernel module interface the phone's kernel is of: an image built here
//! patches a phone of any interface it carries a module for, and the page
//! names the ones it does not.
//!
//! There are two implementations of it, KernelSU and KernelSU Next, and a
//! manager reads only its own: the page puts in the one the phone's manager
//! is, and offers the other where the phone's own is not the one wanted.

use super::*;

/// One implementation of KernelSU's patch, as the image carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carried {
    /// What it is called, as the folder holding its pieces is:
    /// `kernelsu`, and `kernelsu-next` beside it.
    pub name: String,
    /// The kernel module interfaces it has a module for, in their order.
    pub interfaces: Vec<String>,
}

impl Carried {
    /// What the page calls it. The names are the projects' own and read the
    /// same in every language, so they are here and not in the texts; one
    /// this does not know is called by the name its folder carries.
    pub fn title(&self) -> &str {
        match self.name.as_str() {
            "kernelsu" => "KernelSU",
            "kernelsu-next" => "KernelSU Next",
            name => name,
        }
    }
}

/// What KernelSU's patch stands at, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ksu {
    /// What the kernel the phone runs calls itself, such as
    /// `6.6.118-android15-8-gf72a02f47f4b-abogki551678766-4k`.
    pub release: String,
    /// The kernel module interface that kernel is of, where it is one at
    /// all.
    pub kmi: Option<String>,
    /// The implementations the image carries, in the order of their names.
    pub carried: Vec<Carried>,
    /// The slot's boot image carries the patch.
    pub patched: bool,
    /// The implementation it carries the patch of, where it carries one.
    pub of: Option<String>,
    /// The implementation the phone's manager is, where the phone has one:
    /// what the page puts in when nothing else says.
    pub manager: Option<String>,
    /// The version the module the image carries says of itself, where it
    /// says one; shown beside the one a user may provide instead.
    pub version: Option<String>,
}

impl App {
    /// What the module the owner gave says of itself, where it said
    /// anything readable.
    pub fn ksu_custom_version(&mut self, version: Option<String>) {
        self.state.ksu_custom_version = version;
        self.refresh();
    }
}

impl Ksu {
    /// Whether the image can patch the kernel the phone runs with the
    /// implementation at `at`: it has a module for that kernel's interface.
    fn usable(&self, at: usize) -> bool {
        let Some(carried) = self.carried.get(at) else { return false };
        self.kmi.as_ref().is_some_and(|kmi| carried.interfaces.contains(kmi))
    }

    /// The implementation the page puts in, of those the image carries: the
    /// one picked on the page, else the one the phone's manager is, else the
    /// one the image carries the patch of already, else the first it can
    /// patch the kernel with.
    ///
    /// The manager comes before the patch in the image, since a phone whose
    /// manager is not the one the patch was made for has no root at all, and
    /// that is the one thing the page is for.
    pub fn chosen(&self, picked: Option<usize>) -> Option<usize> {
        if let Some(at) = picked.filter(|&at| self.usable(at)) {
            return Some(at);
        }
        let named = |name: &Option<String>| {
            let at = name.as_ref().and_then(|name| self.carried.iter().position(|carried| &carried.name == name))?;
            self.usable(at).then_some(at)
        };
        named(&self.manager).or_else(|| named(&self.of)).or_else(|| (0..self.carried.len()).find(|&at| self.usable(at)))
    }

    /// Whether the image carries the patch of one implementation while the
    /// phone's manager is the other's: the module loads and the phone's
    /// modules go on working, but the manager shows no root.
    pub fn mismatched(&self) -> bool {
        match (&self.of, &self.manager) {
            (Some(of), Some(manager)) => of != manager,
            _ => false,
        }
    }

    /// Whether the page offers the patch: the image carries a module for the
    /// kernel's interface, or it is patched already, which it takes out again
    /// without one.
    pub fn offered(&self) -> bool {
        self.patched || self.chosen(None).is_some()
    }

    /// Whether the page names the implementations, which it does when the
    /// image carries more than one to choose between.
    pub fn several(&self) -> bool {
        self.carried.len() > 1
    }
}

impl App {
    /// What the runtime read of KernelSU's patch.
    pub fn set_ksu(&mut self, read: Result<Ksu, String>) {
        // A phone carrying the patch of the one implementation while its
        // manager is the other's shows no root: the page says so at once,
        // and the change waits for the swipe like any other.
        let wrong = matches!(&read, Ok(read) if read.mismatched());
        self.state.ksu = Some(read);
        if wrong && self.state.ksu_next.is_none() {
            self.state.ksu_next = Some(true);
            self.state.confirm = 0.0;
            self.refresh();
        }
    }

    /// The implementation the page would put in, by name.
    pub(super) fn ksu_flavor(&self) -> Option<String> {
        let read = match self.state.ksu.as_ref() {
            Some(Ok(read)) => read,
            _ => return None,
        };
        read.chosen(self.state.ksu_flavor).map(|at| read.carried[at].name.clone())
    }

    /// Pick the change to the patch that a swipe makes.
    pub(super) fn pick_ksu(&mut self, on: bool) {
        self.state.ksu_next = Some(on);
        self.state.confirm = 0.0;
        self.refresh();
    }

    /// Pick the implementation to patch with. One picked while the image
    /// carries another's patch is a change to make, so it waits for the
    /// swipe like the rest.
    pub(super) fn pick_ksu_flavor(&mut self, at: usize) {
        self.state.ksu_flavor = Some(at);
        let carries_another = match self.state.ksu.as_ref() {
            Some(Ok(read)) => read.of.as_ref().is_some_and(|of| read.carried.get(at).is_some_and(|carried| &carried.name != of)),
            _ => false,
        };
        if carries_another {
            self.state.ksu_next = Some(true);
            self.state.confirm = 0.0;
        }
        self.refresh();
    }

    /// How putting the patch in or taking it out went: the change then
    /// waits for nothing, and the page shows what the runtime reads next.
    pub fn ksu_changed(&mut self, on: bool, went: Result<(), String>, now: u64) {
        self.state.ksu_next = None;
        let l = self.state.lang;
        match went {
            Ok(()) => {
                let state = l.pick(if on { texts::ksu::ON } else { texts::ksu::OFF });
                self.say(&texts::ksu::changed(l, state), now);
            }
            Err(why) => self.say(&why, now),
        }
        self.refresh();
    }
}
