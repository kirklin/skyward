use super::*;
use skyward_addon::Found;

/// How a module ended: with a code of its own, or with none, stopped by a
/// signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Code(i32),
    Stopped,
}

/// What a module says while it runs: the lines it printed, the picture it
/// left in its folder for the page, and how it ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModuleRun {
    pub lines: Vec<String>,
    pub picture: Option<Result<Vec<u8>, String>>,
    /// A frame of raw pixels the module drew while running, kept as it came
    /// so that drawing it costs no decoding.
    pub frame: Option<skyward_addon::frame::Frame>,
    /// The page the module says holds, for Skyward to lay out in its own
    /// rows rather than draw a form of.
    pub page: Option<skyward_addon::page::Page>,
    pub ended: Option<Ended>,
}

/// The most lines of a module's own the page keeps: a module that prints
/// without end is not let to hold the page's memory in its own hands.
const LINES: usize = 200;

/// A module being put beside the recovery, or taken away, and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddonJob {
    /// A package being taken apart, as the file was called.
    Reading { name: String },
    /// Put beside the recovery: the module it turned out to be.
    Placed { name: String },
    /// It could not be put there: why.
    Failed { name: String, why: String },
    /// Being taken away.
    Removing { name: String },
    /// Gone, whole folder and all.
    Removed { name: String },
    /// Left as it was: what is beside the recovery is already this one, or
    /// a later one.
    Kept { name: String },
}

impl AddonJob {
    /// The module the work is about, as the page names it.
    pub fn name(&self) -> &str {
        match self {
            AddonJob::Reading { name }
            | AddonJob::Placed { name }
            | AddonJob::Failed { name, .. }
            | AddonJob::Removing { name }
            | AddonJob::Removed { name }
            | AddonJob::Kept { name } => name,
        }
    }

    /// Whether the work is over, which the page then says.
    pub fn ended(&self) -> bool {
        matches!(self, AddonJob::Placed { .. } | AddonJob::Failed { .. } | AddonJob::Removed { .. } | AddonJob::Kept { .. })
    }
}

impl State {
    /// The module the module page shows, where the page still has one.
    pub fn addon_shown(&self) -> Option<&Found> {
        let at = self.module_open?;
        self.addons.as_ref()?.get(at)
    }

    /// Whether the module the page shows draws its own page, and so is set
    /// up here rather than run here.
    pub fn shown_draws_itself(&self) -> bool {
        self.addon_shown().and_then(|found| found.manifest.as_ref()).is_some_and(|m| m.draws_itself())
    }

    /// The id of the module the page shows, where it can be run now: ready,
    /// left on by the owner, and opened.
    pub fn runnable_shown(&self) -> Option<String> {
        let found = self.addon_shown()?;
        let id = found.name();
        let ready = found.state == skyward_addon::State::Ready && !self.addons_off.contains(id) && found.manifest.is_some();
        ready.then(|| id.to_string())
    }

    /// Whether what the page shows is running now.
    pub fn shown_running(&self) -> bool {
        self.shown_run().is_some_and(|run| run.ended.is_none())
    }

    /// The name of the module the page shows, where it has one.
    pub fn shown_id(&self) -> Option<String> {
        self.addon_shown().map(|found| found.name().to_string())
    }

    /// What the module called `id` has said since it started.
    pub fn run_of(&self, id: &str) -> Option<&ModuleRun> {
        self.module_runs.get(id)
    }

    /// What the module the page shows has said, where it is one that runs.
    pub fn shown_run(&self) -> Option<&ModuleRun> {
        self.module_runs.get(&self.shown_id()?)
    }

    /// The same, to be written to as the module says more.
    fn run_of_mut(&mut self, id: &str) -> Option<&mut ModuleRun> {
        self.module_runs.get_mut(id)
    }

    /// The modules that draw their own page, ready and left on by the owner:
    /// their places among those found, and the names to show. These are the
    /// ones the modules page offers to open, apart from the ones to set up.
    pub fn launchable(&self) -> Vec<(usize, &str)> {
        let Some(found) = &self.addons else { return Vec::new() };
        found
            .iter()
            .enumerate()
            .filter(|(_, module)| {
                module.state == skyward_addon::State::Ready
                    && !self.addons_off.contains(module.name())
                    && module.manifest.as_ref().is_some_and(|m| m.draws_itself())
            })
            .map(|(i, module)| (i, module.manifest.as_ref().map_or_else(|| module.name(), |m| m.name.as_str())))
            .collect()
    }

    /// The enabled modules that offer an action on a file of this kind,
    /// as their places among those found and the names to show. A module
    /// the owner turned off offers nothing, and one that cannot run is
    /// left out.
    pub fn file_hook_modules(&self, kind: &str) -> Vec<(usize, &str)> {
        let Some(found) = &self.addons else { return Vec::new() };
        found
            .iter()
            .enumerate()
            .filter(|(_, module)| {
                let id = module.name();
                module.state == skyward_addon::State::Ready
                    && !self.addons_off.contains(id)
                    && module.manifest.as_ref().is_some_and(|m| m.on_file(kind))
            })
            .map(|(i, module)| (i, module.manifest.as_ref().map_or_else(|| module.name(), |m| m.name.as_str())))
            .collect()
    }
}

impl App {
    /// The modules the runtime found beside the recovery, as their folders
    /// stand after the last start, saying so to the modules page.
    pub fn set_addons(&mut self, addons: Vec<Found>) {
        self.state.addons = Some(addons);
        self.refresh();
    }

    /// The package chosen for a module: taken apart and put beside the
    /// recovery, the modules page saying how it went.
    pub fn import_addon(&mut self, place: Place, name: String, path: String) -> Vec<Effect> {
        self.state.importing = false;
        self.state.addon_job = Some(AddonJob::Reading { name });
        self.open(Screen::Modules);
        self.refresh();
        vec![Effect::ImportAddon(place, path)]
    }

    /// The module the package held is in place, and the pages are told of
    /// the modules as they now stand.
    pub fn addon_placed(&mut self, name: String) {
        self.state.addon_job = Some(AddonJob::Placed { name });
        self.refresh();
    }

    /// A package that would have gone back rather than forward: what is
    /// beside the recovery is already this one, or a later one.
    pub fn addon_kept(&mut self, name: String) {
        self.state.addon_job = Some(AddonJob::Kept { name });
        self.refresh();
    }

    /// The module is gone from beside the recovery.
    pub fn addon_removed(&mut self, name: String) {
        self.state.addon_job = Some(AddonJob::Removed { name });
        self.state.module_open = None;
        self.refresh();
    }

    /// The work did not go: why, as the runtime gave it.
    pub fn addon_failed(&mut self, name: String, why: String) {
        self.state.addon_job = Some(AddonJob::Failed { name, why });
        self.refresh();
    }

    /// The module called `id` has started: nothing of an earlier run of it
    /// is the page's to show.
    pub fn module_started(&mut self, id: &str) {
        self.state.module_runs.insert(id.to_string(), ModuleRun::default());
        self.refresh();
    }

    /// A line the module printed, kept while there is room for it.
    pub fn module_line(&mut self, id: &str, line: String) {
        let Some(run) = self.state.run_of_mut(id) else { return };
        if run.lines.len() < LINES {
            run.lines.push(line);
        }
        self.refresh();
    }

    /// The picture the module left the page, or why it could not be read.
    /// It is what the module ended with, so a frame drawn while it ran is
    /// no longer the page's to show.
    pub fn module_drawn(&mut self, id: &str, picture: Result<Vec<u8>, String>) {
        let Some(run) = self.state.run_of_mut(id) else { return };
        run.picture = Some(picture);
        run.frame = None;
        self.refresh();
    }

    /// A frame of raw pixels the module drew while it ran: the page keeps
    /// the pixels as they came and draws them itself.
    pub fn module_frame(&mut self, id: &str, frame: skyward_addon::frame::Frame) {
        let Some(run) = self.state.run_of_mut(id) else { return };
        run.frame = Some(frame);
        self.refresh();
    }

    /// The page the module says holds: its nodes are laid out in Skyward's
    /// own rows, headings and bars, so that a page of a module's own looks
    /// like the pages around it.
    pub fn module_page(&mut self, id: &str, page: skyward_addon::page::Page) {
        let Some(run) = self.state.run_of_mut(id) else { return };
        run.page = Some(page);
        self.refresh();
    }

    /// The module ended: with this code of its own, or with none of any.
    pub fn module_ended(&mut self, id: &str, code: Option<i32>) {
        let Some(run) = self.state.run_of_mut(id) else { return };
        run.ended = Some(code.map_or(Ended::Stopped, Ended::Code));
        // A fullscreen module's last frame must not keep covering its own
        // settings: the owner needs the fields (e.g. a URL) back to run it
        // again, and a stale frame would leave the page stuck full-screen.
        run.frame = None;
        self.refresh();
    }

    /// The module the page shows was asked to stop, and is stopping: the
    /// page says so at once rather than waiting for the signal to land.
    pub fn module_stopping(&mut self, id: &str) {
        let Some(run) = self.state.run_of_mut(id) else { return };
        run.frame = None;
        if run.ended.is_none() {
            run.ended = Some(Ended::Stopped);
        }
        self.refresh();
    }
}
