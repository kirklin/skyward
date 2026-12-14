//! KernelSU LKM auto-fetch patching and module management state transitions.

use super::*;
use crate::texts;

/// Status of querying GitHub for a channel's latest KernelSU release.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum KsuCheck {
    #[default]
    Idle,
    Asking,
    Failed(Unanswered),
    Answered(Box<KsuRelease>),
}

/// Active KernelSU boot-patch or stock-restore job state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KsuJob {
    pub restore: bool,
    pub stage: Option<KsuStage>,
    pub rate: u64,
    pub waiting: bool,
    pub outcome: Option<KsuEnd>,
    pub stopping: bool,
}

/// Progress stage of an active KernelSU patch/restore job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KsuStage {
    Download {
        file_index: u8,
        file_count: u8,
        progress: Progress,
    },
    Patching,
    Write {
        done: u64,
        total: u64,
    },
}

/// Outcome of a KernelSU patch or restore job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KsuEnd {
    Patched {
        channel: Channel,
        tag: String,
        partition: String,
    },
    Restored {
        partition: String,
        from_backup: bool,
    },
    Stopped,
    LowCharge {
        level: u8,
        charging: bool,
    },
    Download(Failure),
    Failed(String),
}

/// Probed on-device KernelSU environment details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KsuEnv {
    pub kmi: Result<String, String>,
    pub slot: Option<Slot>,
    pub partition: Option<String>,
    pub boot: Result<BootState, String>,
    pub has_backup: bool,
    pub legacy_modules_img: bool,
}

impl App {
    /// Store the probed on-device KernelSU environment.
    pub fn set_ksu_env(&mut self, env: KsuEnv) {
        self.state.ksu_env = Some(env);
        if matches!(self.screen(), Screen::Home | Screen::KernelSu | Screen::KernelSuModule)
            || self.split_active()
        {
            self.refresh();
        }
    }

    /// Store the current KernelSU modules list.
    pub fn set_ksu_modules(&mut self, modules: Result<Vec<KsuModule>, String>) {
        self.state.ksu_modules = Some(modules);
        if matches!(self.screen(), Screen::KernelSu | Screen::KernelSuModule) {
            self.refresh();
        }
    }

    /// Update the GitHub release query result for `channel` (ignoring stale results if the user switched channels).
    pub fn ksu_checked(&mut self, channel: Channel, answer: Result<KsuRelease, Unanswered>) {
        if self.state.ksu_channel != channel {
            return;
        }
        self.state.ksu_check = match answer {
            Ok(release) => KsuCheck::Answered(Box::new(release)),
            Err(why) => KsuCheck::Failed(why),
        };
        if self.screen() == Screen::KernelSu {
            self.refresh();
        }
    }

    /// Update progress of the active KernelSU download/patch/flash job.
    pub fn ksu_progress(&mut self, stage: KsuStage, rate: u64) {
        let Some(job) = self.state.ksu_job.as_mut() else { return };
        job.stage = Some(stage);
        job.rate = rate;
        job.waiting = false;
        if self.screen() == Screen::KernelSu {
            self.refresh();
        }
    }

    /// Update whether the download is waiting for internet reachability.
    pub fn ksu_waiting(&mut self, waiting: bool) {
        let Some(job) = self.state.ksu_job.as_mut() else { return };
        if job.waiting != waiting {
            job.waiting = waiting;
            if self.screen() == Screen::KernelSu {
                self.refresh();
            }
        }
    }

    /// Complete the active KernelSU job, wake the panel, and refresh the page.
    pub fn ksu_ended(&mut self, end: KsuEnd, now: u64) {
        let Some(job) = self.state.ksu_job.as_mut() else { return };
        job.stopping = false;
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }

    /// Leave the module detail page after deleting a module and update the list.
    pub fn ksu_module_deleted(&mut self, modules: Result<Vec<KsuModule>, String>, now: u64) {
        self.state.ksu_modules = Some(modules);
        self.state.ksu_module = None;
        self.state.asking_delete = false;
        if self.screen() == Screen::KernelSuModule {
            self.leave(true);
            self.stack.pop();
            self.state.confirm = 0.0;
            self.settle_page();
        }
        self.say(self.state.lang.pick(texts::ksu::MODULE_DELETED), now);
        self.refresh();
    }
}
