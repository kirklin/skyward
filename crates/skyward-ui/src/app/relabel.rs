//! The page that gives the data partition's files their SELinux labels.

use super::*;

/// What the page is doing with the labels: looking for the entries whose
/// contexts are wrong, or giving them the right ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RelabelPhase {
    /// Walking the files without changing any.
    #[default]
    Look,
    /// Giving the entries the contexts the rules give them.
    Fix,
}

/// Looking at the data partition's SELinux labels, or repairing them, as the
/// page shows it: how far it has come, what a look found, and how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelabelJob {
    pub phase: RelabelPhase,
    /// Entries looked at and how many there are, 0 while they are still
    /// counted, and how many the rules disagree about.
    pub checked: u64,
    pub total: u64,
    pub changed: u64,
    /// What a look found; none until one has ended, and set aside once the
    /// repair starts.
    pub found: Option<u64>,
    pub outcome: Option<JobEnd>,
    /// Stopping was asked for and is under way.
    pub stopping: bool,
}

impl App {
    /// Looking at the data partition's labels has started: its page follows
    /// how far it comes, and says what it finds in the end.
    pub fn relabel_looking(&mut self) {
        self.state.relabel = Some(RelabelJob::default());
        self.refresh();
    }

    /// Giving the data partition's files their labels has started: its page
    /// follows how far it comes.
    pub fn relabel_started(&mut self) {
        self.state.relabel = Some(RelabelJob { phase: RelabelPhase::Fix, ..RelabelJob::default() });
        self.refresh();
    }

    /// The look ended: how many entries carry a context the rules do not
    /// give them, which the page then offers to repair.
    pub fn relabel_looked(&mut self, found: u64, now: u64) {
        let job = self.state.relabel.as_mut().expect("only work under way ends");
        job.stopping = false;
        job.found = Some(found);
        self.wake(now);
        self.refresh();
    }

    /// How far giving the data partition's files their labels has come:
    /// entries looked at, of how many, and how many took a new label.
    pub fn relabel_progress(&mut self, checked: u64, total: u64, changed: u64) {
        let job = self.state.relabel.as_mut().expect("only work under way moves on");
        (job.checked, job.total, job.changed) = (checked, total, changed);
        if self.screen() == Screen::Relabel {
            self.refresh();
        }
    }

    /// Giving the data partition's files their labels has ended: its page
    /// says how, lit for the user to read.
    pub fn relabel_ended(&mut self, end: JobEnd, now: u64) {
        let job = self.state.relabel.as_mut().expect("only work under way ends");
        job.stopping = false;
        // A look that ran its course has already said what it found.
        if job.found.is_some() && end == JobEnd::Done {
            return;
        }
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_labels_are_looked_at_before_anything_is_repaired() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Relabel));
        assert_eq!(app.screen(), Screen::Relabel);
        // A data partition not open is the page's to say first.
        assert!(tap(&mut app, &f, &i, Action::LookRelabel).is_empty());
        assert_eq!(toast(&app), Some("请先在「解密」中打开 data 分区"));
        app.state.data = Data::Locked { user: 0, keys: Keys::Digits, checking: false };
        app.refresh();
        assert_eq!(tap(&mut app, &f, &i, Action::LookRelabel), vec![Effect::LookRelabel], "open, though a user has yet to unlock");
        app.relabel_looking();
        assert!(!app.frame(&f, &i).back, "no going back while it looks");
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Relabel);
        assert_eq!(toast(&app), Some("请等待完成或停止后再返回"));
        app.relabel_progress(10, 400, 2);
        app.relabel_looked(2, 0);
        let job = app.state.relabel.clone().expect("the page shows what was found");
        assert_eq!((job.phase, job.found), (RelabelPhase::Look, Some(2)));
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::FixRelabel), "the repair is offered");
        // The repair is asked for in its turn, and shows how far it comes.
        app.state.data = Data::Open;
        app.refresh();
        assert_eq!(tap_at(&mut app, &f, &i, Action::FixRelabel, 3000), vec![Effect::Relabel]);
        app.relabel_started();
        let job = app.state.relabel.clone().expect("the repair has its own page");
        assert_eq!((job.phase, job.found), (RelabelPhase::Fix, None), "what was found is set aside");
        app.relabel_progress(12, 400, 3);
        assert_eq!(tap_at(&mut app, &f, &i, Action::StopRelabel, 4000), vec![Effect::StopRelabel]);
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::StopRelabel), "stopping, it is not asked again");
        app.relabel_ended(JobEnd::Stopped, 0);
        let job = app.state.relabel.clone().expect("the page shows how it ended");
        assert_eq!((job.checked, job.total, job.changed, job.outcome), (12, 400, 3, Some(JobEnd::Stopped)));
        assert!(app.frame(&f, &i).back);
        tap_at(&mut app, &f, &i, Action::Back, 2000);
        assert_eq!(app.screen(), Screen::Advanced);
        assert_eq!(app.state.relabel, None);
    }
}
