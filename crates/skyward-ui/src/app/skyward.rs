//! Skyward's own update page: asking GitHub for its newest release and
//! updating to it.

use super::*;

/// How far asking GitHub for Skyward's newest release has come.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SkywardCheck {
    #[default]
    Idle,
    Asking,
    Failed(Unanswered),
    Answered(Newest),
}

/// Updating Skyward, as its page shows it: downloading the newest release's
/// build for the phone, then writing it into the recovery partitions, how
/// far that has come, and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkywardJob {
    /// None until the download has begun.
    pub stage: Option<SkywardStage>,
    /// Bytes a second, while it downloads.
    pub rate: u64,
    /// The network joined does not reach the internet, or none is joined:
    /// the download waits for one that does, and goes on by itself then.
    pub waiting: bool,
    pub outcome: Option<SkywardEnd>,
    /// Stopping the download was asked for and is under way.
    pub stopping: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkywardStage {
    Download(Progress),
    /// The build is written into the recovery partitions and read back:
    /// bytes so far, of all.
    Write { done: u64, total: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkywardEnd {
    /// The build is in the recovery partitions of these slots.
    Updated(Vec<Slot>),
    /// The download was stopped; what it downloaded is kept to go on from.
    Stopped,
    /// The battery is too low to write the recovery partitions on: its
    /// level, and whether it charges. Nothing was written.
    LowCharge { level: u8, charging: bool },
    /// The download did not end with the build whole.
    Download(Failure),
    /// The build could not go in, or where it goes could not be told: why.
    /// Nothing was written.
    NotWritten(String),
    /// Writing it into the recovery partitions of these slots failed, after
    /// some of it was written: why.
    WriteFailed(Vec<Slot>, String),
}

impl App {
    /// What GitHub answered of Skyward's newest release.
    pub fn skyward_checked(&mut self, answer: Result<Newest, Unanswered>) {
        self.state.skyward_check = match answer {
            Ok(newest) => SkywardCheck::Answered(newest),
            Err(why) => SkywardCheck::Failed(why),
        };
        if matches!(self.screen(), Screen::Settings | Screen::SkywardUpdate) {
            self.refresh();
        }
    }

    /// How far updating Skyward has come, and how fast the download goes,
    /// in bytes a second.
    pub fn skyward_progress(&mut self, stage: SkywardStage, rate: u64) {
        let job = self.state.skyward_job.as_mut().expect("only an update under way moves on");
        job.stage = Some(stage);
        job.rate = rate;
        job.waiting = false;
        if self.screen() == Screen::SkywardUpdate {
            self.refresh();
        }
    }

    /// Whether downloading Skyward's build waits for a network that reaches
    /// the internet.
    pub fn skyward_waiting(&mut self, waiting: bool) {
        let job = self.state.skyward_job.as_mut().expect("only an update under way waits");
        if job.waiting != waiting {
            job.waiting = waiting;
            if self.screen() == Screen::SkywardUpdate {
                self.refresh();
            }
        }
    }

    /// Updating Skyward has ended: its page says how, lit for the user to
    /// read.
    pub fn skyward_ended(&mut self, end: SkywardEnd, now: u64) {
        let job = self.state.skyward_job.as_mut().expect("only an update under way ends");
        job.stopping = false;
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn skyward_newest(newer: bool) -> Newest {
        Newest {
            version: "0.1.4".into(),
            newer,
            build: Some(Build {
                name: "skyward-v0.1.4-ishtar-OS3.0.308.0.WMACNXM.zip".into(),
                url: "https://api.github.com/repos/kirklin/skyward/releases/assets/719751598".into(),
                link: "https://github.com/kirklin/skyward/releases/download/v0.1.4/skyward-v0.1.4-ishtar-OS3.0.308.0.WMACNXM.zip".into(),
                size: 42_739_608,
                sha256: "62b66f7d13a0eb6c9af3359b5ec6f9c223fd9a86b1f8abab3e9d2646cb2ce534".into(),
            }),
        }
    }

    #[test]
    fn skyward_updates_from_its_newest_release_and_its_page_stays_until_the_build_is_in() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        app.refresh();
        let offered = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Open(Screen::SkywardUpdate));
        assert!(!offered(&mut app), "a phone whose WLAN the recovery does not bring up");
        app.state.wlan = Some(Wlan::default());
        app.refresh();
        assert!(!offered(&mut app), "a phone that keeps no recovery partition in each slot");
        app.state.recovery_partitions = true;
        app.refresh();
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::SkywardUpdate)).is_empty(), "nothing is asked without a network");
        assert!(tap(&mut app, &f, &i, Action::CheckSkyward).is_empty());
        assert_eq!(app.screen(), Screen::Wlan, "asking takes a network, which the WLAN page joins");
        app.key(Key::Back, 0);
        app.set_wlan(connected("Skyward"), 0);
        assert_eq!(tap(&mut app, &f, &i, Action::CheckSkyward), vec![Effect::CheckSkyward]);
        assert_eq!(app.state.skyward_check, SkywardCheck::Asking);
        app.skyward_checked(Ok(skyward_newest(true)));
        let build = skyward_newest(true).build.unwrap();
        app.state.install = Install::Waiting;
        assert!(tap(&mut app, &f, &i, Action::UpdateSkyward).is_empty(), "an install under way goes first");
        app.state.install = Install::Idle;
        assert_eq!(tap(&mut app, &f, &i, Action::UpdateSkyward), vec![Effect::UpdateSkyward(build.clone())]);
        app.skyward_progress(SkywardStage::Download(Progress::Downloading { done: 10_000_000, total: 42_739_608 }), 2_000_000);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::SkywardUpdate, "the page stays while the build downloads");
        // A network lost is waited for, the update still under way.
        app.skyward_waiting(true);
        assert!(app.state.updating_skyward() && app.state.skyward_job.as_ref().unwrap().waiting);
        app.skyward_progress(SkywardStage::Download(Progress::Downloading { done: 10_000_000, total: 42_739_608 }), 0);
        assert!(!app.state.skyward_job.as_ref().unwrap().waiting, "it goes on once the network is back");
        app.skyward_waiting(true);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::SkywardUpdate, "the page stays while the build waits to download");
        assert_eq!(tap(&mut app, &f, &i, Action::StopSkywardUpdate), vec![Effect::StopSkywardUpdate], "a download waiting can be stopped as one going");
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::StopSkywardUpdate), "stopping, it is not asked again");
        // An end lights the panel, and a touch just after only keeps it lit.
        app.skyward_ended(SkywardEnd::Stopped, 0);
        assert_eq!(tap_at(&mut app, &f, &i, Action::UpdateSkyward, 2000), vec![Effect::UpdateSkyward(build.clone())], "a download stopped carries on");
        app.skyward_progress(SkywardStage::Write { done: 1 << 20, total: 4 << 20 }, 0);
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::StopSkywardUpdate), "writing goes on to its end");
        app.key(Key::Back, 2100);
        assert_eq!(app.screen(), Screen::SkywardUpdate, "nor is the page left while the build is written");
        app.skyward_ended(SkywardEnd::Updated(vec![Slot::A, Slot::B]), 3000);
        assert_eq!(tap_at(&mut app, &f, &i, Action::RebootTo(Target::Recovery), 5000), vec![Effect::Reboot(Target::Recovery)]);
        app.key(Key::Back, 5100);
        assert_eq!(app.screen(), Screen::Settings);
    }

    #[test]
    fn the_skyward_page_asks_github_as_it_opens_once_a_network_is_joined() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        app.state.wlan = Some(connected("Skyward"));
        app.state.recovery_partitions = true;
        app.refresh();
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::SkywardUpdate)), vec![Effect::CheckSkyward]);
        app.skyward_checked(Err(Unanswered::Failed("GitHub answered 403 Forbidden: API rate limit exceeded".into())));
        app.key(Key::Back, 0);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::SkywardUpdate)), vec![Effect::CheckSkyward], "a failed check is tried again");
        app.skyward_checked(Ok(skyward_newest(false)));
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::UpdateSkyward), "nothing newer to update to");
        app.key(Key::Back, 0);
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::SkywardUpdate)).is_empty(), "an answer heard is not asked again");
    }
}
