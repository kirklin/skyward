use super::*;
use skyward_addon::Found;

/// What a module offers that a page of Skyward's own asks for: the browser
/// page asks for this one, and a module that offers it draws the pages it
/// shows.
pub use skyward_addon::RENDER_WEB;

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

    /// Whether the module shown draws the pages of the browser, which is the
    /// only thing Skyward asks a module for.
    pub fn addon_draws_pages(&self) -> bool {
        self.addon_shown().is_some_and(|found| {
            found.state == skyward_addon::State::Ready
                && found.manifest.as_ref().is_some_and(|m| m.capabilities.iter().any(|c| c.as_str() == RENDER_WEB))
        })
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
}
