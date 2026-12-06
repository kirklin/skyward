use super::*;
use skyward_addon::Found;

impl App {
    /// The modules the runtime found beside the recovery, as their folders
    /// stand after the last start, saying so to the modules page.
    pub fn set_addons(&mut self, addons: Vec<Found>) {
        self.state.addons = Some(addons);
        self.refresh();
    }
}
