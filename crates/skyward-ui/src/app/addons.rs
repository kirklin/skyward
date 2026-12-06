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
}

impl AddonJob {
    /// The module the work is about, as the page names it.
    pub fn name(&self) -> &str {
        match self {
            AddonJob::Reading { name }
            | AddonJob::Placed { name }
            | AddonJob::Failed { name, .. }
            | AddonJob::Removing { name }
            | AddonJob::Removed { name } => name,
        }
    }

    /// Whether the work is over, which the page then says.
    pub fn ended(&self) -> bool {
        matches!(self, AddonJob::Placed { .. } | AddonJob::Failed { .. } | AddonJob::Removed { .. })
    }
}

impl State {
    /// The module the module page shows, where the page still has one.
    pub fn addon_shown(&self) -> Option<&Found> {
        let at = self.module_open?;
        self.addons.as_ref()?.get(at)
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
    pub fn import_addon(&mut self, name: String, path: String) -> Vec<Effect> {
        self.state.importing = false;
        self.state.addon_job = Some(AddonJob::Reading { name });
        self.open(Screen::Modules);
        self.refresh();
        vec![Effect::ImportAddon(path)]
    }

    /// The module the package held is in place, and the pages are told of
    /// the modules as they now stand.
    pub fn addon_placed(&mut self, name: String) {
        self.state.addon_job = Some(AddonJob::Placed { name });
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

    /// The module the page shows has started: nothing of an earlier run of
    /// it is the page's to show.
    pub fn module_started(&mut self) {
        self.state.module_run = Some(ModuleRun::default());
        self.refresh();
    }

    /// A line the module printed, kept while there is room for it.
    pub fn module_line(&mut self, line: String) {
        let Some(run) = &mut self.state.module_run else { return };
        if run.lines.len() < LINES {
            run.lines.push(line);
        }
        self.refresh();
    }

    /// The picture the module left the page, or why it could not be read.
    pub fn module_drawn(&mut self, picture: Result<Vec<u8>, String>) {
        let Some(run) = &mut self.state.module_run else { return };
        run.picture = Some(picture);
        self.refresh();
    }

    /// The module ended: with this code of its own, or with none of any.
    pub fn module_ended(&mut self, code: Option<i32>) {
        let Some(run) = &mut self.state.module_run else { return };
        run.ended = Some(code.map_or(Ended::Stopped, Ended::Code));
        self.refresh();
    }
}
