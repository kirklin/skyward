//! The page that roots the installed system, or takes its root away.

use super::*;

/// A tool the recovery carries to root with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootTool {
    /// The name its folder in the image has.
    pub id: String,
    pub name: String,
    pub version: String,
}

/// Whether the installed system is rooted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootStanding {
    NotRooted,
    /// Rooted, with the tool of this id where it is one the recovery
    /// carries, in the version it carries.
    Rooted { tool: Option<String> },
}

/// Why nothing is offered to root with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootBlock {
    /// The bootloader is locked, and starts no changed init_boot.
    Locked,
    /// The second system's boot images are in the boot partitions.
    SecondSystem,
    /// An update was installed and has not started yet.
    Restart,
    /// The kernel is its system's maker's own build and names no family:
    /// whether it takes the module is not known until it is tried.
    OwnKernel,
    /// The kernel is of another family than the tools are for.
    OtherFamily,
    /// The kernel has root built in.
    BuiltIn,
}

impl RootBlock {
    /// Whether nothing at all is written while this holds: the others are
    /// about the kernel, which taking root away does not depend on.
    pub fn stops_removal(self) -> bool {
        matches!(self, RootBlock::Locked | RootBlock::SecondSystem | RootBlock::Restart)
    }

    /// Whether no tool is offered while this holds. A kernel that names no
    /// family is rooted at the user's word: the tool's first program goes
    /// on to the system's own where the kernel turns the module away, and
    /// the system then starts as it did, without root.
    pub fn stops_rooting(self) -> bool {
        self != RootBlock::OwnKernel
    }
}

/// What the page shows of the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootOverview {
    /// The kernel's release, as the kernel gives it.
    pub release: String,
    pub tools: Vec<RootTool>,
    pub standing: RootStanding,
    pub block: Option<RootBlock>,
}

/// How rooting or taking root away ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootEnd {
    /// Rooted with the tool of this id.
    Rooted(String),
    Removed,
    Failed(String),
}

/// The root page as it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootPage {
    /// What was read of the phone, or why it could not be; nothing until
    /// it is read.
    pub overview: Option<Result<RootOverview, String>>,
    /// The tool picked to root with, by its place among the tools.
    pub picked: usize,
    /// The work is under way.
    pub working: bool,
    /// How the last work ended, until the page is left.
    pub ended: Option<RootEnd>,
}

impl App {
    /// Whether the image carries tools to root with, which is whether the
    /// advanced page lists the root page.
    pub fn set_root_tools(&mut self, carried: bool) {
        self.state.root_tools = carried;
        self.refresh();
    }

    /// What the runtime read of the phone for the root page, or why it
    /// could not.
    pub fn root_read(&mut self, read: Result<RootOverview, String>) {
        let tools = read.as_ref().map_or(0, |o| o.tools.len());
        self.state.root.picked = self.state.root.picked.min(tools.saturating_sub(1));
        self.state.root.overview = Some(read);
        if self.screen() == Screen::Root {
            self.refresh();
        }
    }

    /// Rooting, or taking root away, has started.
    pub fn root_started(&mut self) {
        self.state.root.working = true;
        self.state.root.ended = None;
        self.refresh();
    }

    /// Rooting, or taking root away, has ended: the page says how, lit
    /// for the user to read.
    pub fn root_ended(&mut self, end: RootEnd, now: u64) {
        self.state.root.working = false;
        self.state.root.ended = Some(end);
        self.wake(now);
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn tools() -> Vec<RootTool> {
        vec![
            RootTool { id: "kernelsu".into(), name: "KernelSU".into(), version: "v3.3.2".into() },
            RootTool { id: "sukisu".into(), name: "SukiSU Nova".into(), version: "v3.0.0".into() },
        ]
    }

    fn overview(standing: RootStanding, block: Option<RootBlock>) -> RootOverview {
        RootOverview { release: "6.1.75-android14-11-gabc".into(), tools: tools(), standing, block }
    }

    fn opened(read: Result<RootOverview, String>) -> (App, Fonts, DeviceInfo) {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        app.set_root_tools(true);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Root)), vec![Effect::ReadRoot], "read as the page opens");
        app.root_read(read);
        (app, f, i)
    }

    fn offered(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Vec<Action> {
        app.frame(f, i).hits.iter().map(|h| h.action).collect()
    }

    #[test]
    fn advanced_lists_the_page_only_where_the_image_carries_tools() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        assert!(!offered(&mut app, &f, &i).contains(&Action::Open(Screen::Root)));
        app.set_root_tools(true);
        assert!(offered(&mut app, &f, &i).contains(&Action::Open(Screen::Root)));
    }

    #[test]
    fn rooting_goes_with_the_tool_picked_and_ends_on_the_page() {
        let (mut app, f, i) = opened(Ok(overview(RootStanding::NotRooted, None)));
        assert!(!offered(&mut app, &f, &i).contains(&Action::Confirm(Confirm::Unroot)));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Root), vec![Effect::Root("kernelsu".into())], "the first tool unless another is picked");
        tap(&mut app, &f, &i, Action::PickRootTool(1));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Root), vec![Effect::Root("sukisu".into())]);
        app.root_started();
        assert!(!app.frame(&f, &i).back, "no going back while init_boot is written");
        assert!(offered(&mut app, &f, &i).iter().all(|a| !matches!(a, Action::Confirm(_) | Action::PickRootTool(_))));
        app.root_ended(RootEnd::Rooted("sukisu".into()), 0);
        app.root_read(Ok(overview(RootStanding::Rooted { tool: Some("sukisu".into()) }, None)));
        let now = offered(&mut app, &f, &i);
        assert!(now.contains(&Action::Confirm(Confirm::Unroot)));
        assert!(!now.contains(&Action::Confirm(Confirm::Root)), "a rooted phone is offered removal alone");
        assert_eq!(swipe_at(&mut app, &f, &i, Confirm::Unroot, 2000), vec![Effect::Unroot]);
    }

    #[test]
    fn a_kernel_that_names_no_family_is_rooted_at_the_users_word() {
        let (mut app, f, i) = opened(Ok(overview(RootStanding::NotRooted, Some(RootBlock::OwnKernel))));
        let now = offered(&mut app, &f, &i);
        assert!(now.contains(&Action::PickRootTool(1)), "the tools are there to pick from");
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Root), vec![Effect::Root("kernelsu".into())]);
    }

    #[test]
    fn a_kernel_that_cannot_be_rooted_offers_nothing_to_tap() {
        for block in [RootBlock::OtherFamily, RootBlock::BuiltIn] {
            let (mut app, f, i) = opened(Ok(overview(RootStanding::NotRooted, Some(block))));
            assert!(offered(&mut app, &f, &i).iter().all(|a| !matches!(a, Action::Confirm(_) | Action::PickRootTool(_))), "{block:?}");
        }
    }

    #[test]
    fn root_put_on_such_a_kernel_another_way_can_still_be_removed() {
        let (mut app, f, i) = opened(Ok(overview(RootStanding::Rooted { tool: None }, Some(RootBlock::OwnKernel))));
        let now = offered(&mut app, &f, &i);
        assert!(now.contains(&Action::Confirm(Confirm::Unroot)));
        assert!(!now.contains(&Action::Confirm(Confirm::Root)));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Unroot), vec![Effect::Unroot]);
    }

    #[test]
    fn the_second_system_an_update_waiting_or_a_locked_phone_stops_every_write() {
        for block in [RootBlock::SecondSystem, RootBlock::Restart, RootBlock::Locked] {
            let (mut app, f, i) = opened(Ok(overview(RootStanding::Rooted { tool: Some("kernelsu".into()) }, Some(block))));
            assert!(offered(&mut app, &f, &i).iter().all(|a| !matches!(a, Action::Confirm(_) | Action::PickRootTool(_))), "{block:?}");
        }
    }

    #[test]
    fn what_could_not_be_read_is_said_and_offers_nothing() {
        let (mut app, f, i) = opened(Err("no init_boot".into()));
        assert!(offered(&mut app, &f, &i).iter().all(|a| !matches!(a, Action::Confirm(_))));
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Advanced);
        assert_eq!(app.state.root, RootPage::default(), "left, the page forgets what it read");
    }
}
