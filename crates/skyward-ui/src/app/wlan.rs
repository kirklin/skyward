//! The WLAN pages: the networks nearby, joining one with its password,
//! adding one by hand, the networks kept from the starts before and joined
//! again by themselves, and what the status bar shows of the one joined.

use super::*;

pub use skyward_net::saved::Secret;

/// A network the pages asked the runtime to join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedJoin {
    pub ssid: Vec<u8>,
    /// It was asked with the password kept for it, which the network has
    /// neither taken nor refused yet.
    pub kept: bool,
}

/// A network being added by hand, as its page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adding {
    pub name: Line,
    pub security: Security,
    /// What the keyboard types into.
    pub field: Field,
    /// The protections to choose from are open over the page.
    pub choosing: bool,
}

/// A text field of the page that adds a network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Password,
}

/// How a network added by hand can be protected, in the order the stock
/// list gives them: those the recovery joins.
pub const ADDABLE: [Security; 3] = [Security::Open, Security::Psk, Security::Sae];

/// What turns down a password the protection `security` cannot take.
pub(super) fn refused(l: Lang, security: Security, password: &str) -> Option<&'static str> {
    match security {
        Security::Psk | Security::PskSae if !(8..=63).contains(&password.len()) => Some(l.pick(texts::toast::PASSWORD_LENGTH)),
        _ if password.is_empty() => Some(l.pick(texts::toast::ENTER_PASSWORD)),
        _ => None,
    }
}

impl App {
    /// How the WLAN stands, as the runtime last told it. With no network
    /// chosen, the one joined last of those kept and in range is joined by
    /// itself.
    pub fn set_wlan(&mut self, w: Wlan, now: u64) -> Vec<Effect> {
        if self.state.wlan.as_ref() == Some(&w) {
            return Vec::new();
        }
        let refused = w.joined.as_ref().filter(|j| j.stage == Joining::WrongPassword).map(|j| j.ssid.clone());
        if w.power != Power::On {
            self.state.asked_join = None;
        }
        self.state.wlan = Some(w);
        if matches!(self.screen(), Screen::Home | Screen::Wlan | Screen::WlanNetwork | Screen::Update | Screen::SkywardUpdate) {
            self.refresh();
        }
        // The status bar shows the network joined over every page.
        self.dirty = true;
        // A network that refuses the password kept for it is not joined by
        // itself again, and where the WLAN page shows, its password is
        // asked for at once.
        if let Some(ssid) = refused
            && let Some(asked) = self.state.asked_join.as_mut().filter(|a| a.kept && a.ssid == ssid)
        {
            asked.kept = false;
            if !self.state.left.contains(&ssid) {
                self.state.left.push(ssid);
            }
            if self.screen() != Screen::Wlan {
                return Vec::new();
            }
            self.say(self.state.lang.pick(texts::wlan::joining::WRONG_PASSWORD), now);
            return self.act(Action::OpenJoined, now);
        }
        self.join_kept().into_iter().collect()
    }

    /// Join the network joined last of those kept and in range, where the
    /// WLAN is on with no network chosen, and the pages have asked for
    /// none the runtime has yet to tell of.
    fn join_kept(&mut self) -> Option<Effect> {
        let w = self.state.wlan.as_ref()?;
        if w.power != Power::On || w.joined.is_some() || self.state.asked_join.is_some() {
            return None;
        }
        let (kept, found) = self.state.saved.pick(&w.networks, &self.state.left)?;
        let (password, found) = (kept.password.clone(), found.clone());
        Some(self.join_wlan(found.ssid, found.name, found.security, password, true))
    }

    /// Ask the runtime to join a network, `kept` where that is with the
    /// password kept for it. One the user had left is joined by itself
    /// again from here on.
    pub(super) fn join_wlan(&mut self, ssid: Vec<u8>, name: String, security: Security, password: Secret, kept: bool) -> Effect {
        let hidden = self.state.saved.get(&ssid).is_some_and(|n| n.hidden);
        self.state.left.retain(|left| *left != ssid);
        self.state.asked_join = Some(AskedJoin { ssid: ssid.clone(), kept });
        Effect::JoinWlan { ssid, name, security, password, hidden }
    }

    /// A network was joined, as the runtime tells with what it was joined
    /// with: it is kept ahead of those joined before it, where it takes no
    /// password, was joined with what was kept for it, or its password was
    /// typed with the switch to remember it on ([`Saved::to_keep`]). One
    /// joined with a password not to be kept is forgotten, as what was kept
    /// for it may no longer be its password.
    pub fn wlan_joined(&mut self, network: Saved) {
        let kept = self.state.asked_join.as_ref().is_some_and(|a| a.kept && a.ssid == network.ssid);
        let ssid = network.ssid.clone();
        match network.to_keep(kept, self.state.remember_wlan) {
            Some(network) => self.state.saved.remember(network),
            None => self.state.saved.forget(&ssid),
        }
        self.saved_changed();
    }

    /// The networks kept, as their file holds them: at the start, and once
    /// the place the file is kept has been made afresh.
    pub fn set_saved(&mut self, saved: SavedNetworks) {
        if self.state.saved != saved {
            self.state.saved = saved;
            self.saved_changed();
        }
    }

    fn saved_changed(&mut self) {
        if matches!(self.screen(), Screen::Wlan | Screen::WlanNetwork) {
            self.refresh();
        }
    }

    /// Turn the WLAN on where its switch was left on at the start before.
    pub fn resume_wlan(&mut self) -> Vec<Effect> {
        match &mut self.state.wlan {
            Some(w) if self.state.wlan_on && w.power == Power::Off => {
                w.power = Power::Starting;
                self.refresh();
                vec![Effect::Wlan(true)]
            }
            _ => Vec::new(),
        }
    }

    /// How fast data went over the network joined in the last second, which
    /// only the status bar shows.
    pub fn set_traffic(&mut self, t: Traffic) {
        if self.state.traffic != t {
            self.state.traffic = t;
            self.dirty = true;
        }
    }

    /// What the status bar shows of the WLAN: the network joined, while it
    /// has an address.
    pub fn wlan_mark(&self) -> Option<WlanMark> {
        let Some(Joined { stage: Joining::Connected(link), .. }) = self.state.wlan.as_ref()?.joined.as_ref() else { return None };
        let t = self.state.traffic;
        let (speed, unit) = fmt::speed(t.rx + t.tx);
        Some(WlanMark { level: fmt::signal_level(link.signal), receiving: t.rx > 0, sending: t.tx > 0, speed, unit })
    }

    /// Open the password page for `network`, empty.
    pub(super) fn ask_password(&mut self, network: Network) {
        self.state.joining = Some(network);
        self.state.password.clear();
        self.state.show_password = false;
        self.state.remember_wlan = false;
        self.state.layer = Layer::Letters;
        self.open(Screen::WlanPassword);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::color::over;

    #[test]
    fn the_wlan_page_joins_a_network_with_its_password_and_leaves_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let entry = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Open(Screen::Wlan));
        assert!(!entry(&mut app), "a phone whose WLAN is not brought up has no WLAN");
        app.state.wlan = Some(Wlan::default());
        app.refresh();
        assert!(entry(&mut app));
        assert!(app.act(Action::Open(Screen::Wlan), 0).is_empty(), "a WLAN that is off is not scanned");
        assert_eq!(tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan)), vec![Effect::Wlan(true)]);
        assert_eq!(app.state.wlan.as_ref().unwrap().power, Power::Starting, "the switch moves at once");
        let nearby = vec![network("Skyward", -34, Security::Psk), network("Skyward-Open", -72, Security::Open), network("Skyward-WEP", -60, Security::Wep)];
        assert!(app.set_wlan(Wlan { power: Power::On, networks: nearby, joined: None }, 0).is_empty(), "with none joined before, none is joined by itself");
        tap(&mut app, &f, &i, Action::JoinNetwork(2));
        assert_eq!(toast(&app), Some("暂不支持 WEP 加密的网络"));
        let cafe = Effect::JoinWlan { ssid: b"Skyward-Open".to_vec(), name: "Skyward-Open".into(), security: Security::Open, password: Secret::default(), hidden: false };
        assert_eq!(tap(&mut app, &f, &i, Action::JoinNetwork(1)), vec![cafe], "an open network is joined at once");
        tap(&mut app, &f, &i, Action::JoinNetwork(0));
        assert_eq!(app.screen(), Screen::WlanPassword);
        let type_in = |app: &mut App, text: &str| {
            for ch in text.chars() {
                tap(app, &f, &i, Action::Type(Cap::Char(ch)));
            }
        };
        type_in(&mut app, "secret");
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!(toast(&app), Some("请输入 8 到 63 位密码"));
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Digits)));
        type_in(&mut app, "12");
        let fx = tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        let join = Effect::JoinWlan { ssid: b"Skyward".to_vec(), name: "Skyward".into(), security: Security::Psk, password: Secret("secret12".into()), hidden: false };
        assert_eq!(
            format!("{join:?}"),
            r#"JoinWlan { ssid: [83, 107, 121, 119, 97, 114, 100], name: "Skyward", security: Psk, password: Secret(8 characters), hidden: false }"#,
            "what is printed leaves the password out"
        );
        assert_eq!(fx, vec![join]);
        assert_eq!(app.screen(), Screen::Wlan, "the WLAN page shows how joining goes");
        assert_eq!((app.state.password.as_str(), app.state.joining.as_ref()), ("", None), "the password typed is not held on to");
        app.set_wlan(connected("Skyward"), 0);
        assert_eq!(fmt::wlan_value(Lang::Hans, app.state.wlan.as_ref().unwrap()), "Skyward");
        tap(&mut app, &f, &i, Action::OpenJoined);
        assert_eq!(app.screen(), Screen::WlanNetwork);
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::LeaveNetwork), "leaving a network that is not kept is forgetting it");
        assert_eq!(tap(&mut app, &f, &i, Action::ForgetNetwork), vec![Effect::LeaveWlan]);
        assert_eq!(app.screen(), Screen::Wlan);
        assert_eq!(tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan)), vec![Effect::Wlan(false)]);
        assert_eq!(app.state.wlan, Some(Wlan::default()));
    }

    #[test]
    fn a_refused_password_is_asked_for_again_from_the_networks_row() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(joined("Skyward", Joining::WrongPassword));
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::OpenJoined);
        assert_eq!(app.screen(), Screen::WlanPassword);
        assert_eq!(app.state.joining.as_ref().map(|n| n.name.as_str()), Some("Skyward"));
        app.key(Key::Back, 0);
        app.set_wlan(joined("Skyward", Joining::Joining), 0);
        tap(&mut app, &f, &i, Action::OpenJoined);
        assert_eq!(app.screen(), Screen::WlanNetwork, "a network being joined shows how that goes");
        assert_eq!(app.state.details.as_ref().map(|n| n.name.as_str()), Some("Skyward"));
        app.key(Key::Back, 0);
        assert_eq!(app.state.details, None);
    }

    #[test]
    fn the_status_bar_shows_the_network_joined_and_how_fast_data_goes_without_the_page_drawn_again() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.set_wlan(Wlan { power: Power::On, networks: Vec::new(), joined: None }, 0);
        assert!(app.wlan_mark().is_none(), "no network joined");
        app.set_wlan(joined("Skyward", Joining::Addressing), 0);
        assert!(app.wlan_mark().is_none(), "not while it has no address");
        app.set_wlan(connected("Skyward"), 0);
        let mark = app.wlan_mark().unwrap();
        assert_eq!((mark.level, mark.speed.as_str(), mark.unit, mark.receiving, mark.sending), (3, "0.00", "KB/s", false, false));
        app.frame(&f, &i);
        app.dirty = false;
        app.set_traffic(Traffic { rx: 42_000, tx: 0 });
        assert!(app.dirty && app.frame.is_some(), "the status bar is drawn again, and the page as it was");
        let mark = app.wlan_mark().unwrap();
        assert_eq!((mark.speed.as_str(), mark.receiving, mark.sending), ("41.0", true, false));
    }

    #[test]
    fn a_network_is_added_by_hand_with_its_name_protection_and_password() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan { power: Power::On, networks: Vec::new(), joined: None });
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::AddNetwork);
        assert_eq!(app.screen(), Screen::WlanAdd, "the list ends with adding one, found networks or none");
        let type_in = |app: &mut App, text: &str| {
            for ch in text.chars() {
                tap(app, &f, &i, Action::Type(Cap::Char(ch)));
            }
        };
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!(toast(&app), Some("请输入网络名称"));
        type_in(&mut app, "skyward");
        let frame = app.frame(&f, &i);
        assert!(!frame.hits.iter().any(|h| h.action == Action::TypeInto(Field::Password)), "an open network takes no password");
        // The protections open over the page, which then answers no touch
        // but closes them.
        tap(&mut app, &f, &i, Action::ChooseSecurity);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().all(|h| matches!(h.action, Action::CloseChoices | Action::PickSecurity(_))));
        assert!(frame.caret.is_none(), "no cursor shows through the list");
        let below = (W as f32 / 2.0, H as f32 - 20.0);
        app.touch(Touch::Down(0, below.0, below.1), &f, 0);
        app.touch(Touch::Up(0), &f, 0);
        let a = app.state.adding.clone().unwrap();
        assert_eq!((a.name.as_str(), a.security, a.choosing), ("skyward", Security::Open, false), "a touch off the list types nothing");
        tap(&mut app, &f, &i, Action::ChooseSecurity);
        app.key(Key::Back, 0);
        assert_eq!((app.screen(), app.state.adding.as_ref().unwrap().choosing), (Screen::WlanAdd, false), "back closes the list first");
        tap(&mut app, &f, &i, Action::ChooseSecurity);
        tap(&mut app, &f, &i, Action::PickSecurity(Security::Psk));
        let a = app.state.adding.clone().unwrap();
        assert_eq!((a.security, a.choosing, a.field), (Security::Psk, false, Field::Name));
        // The keyboard types into the field touched.
        tap(&mut app, &f, &i, Action::TypeInto(Field::Password));
        type_in(&mut app, "secret");
        tap(&mut app, &f, &i, Action::TypeInto(Field::Name));
        assert_eq!((app.state.adding.as_ref().unwrap().name.as_str(), app.state.password.as_str()), ("skyward", "secret"));
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!(toast(&app), Some("请输入 8 到 63 位密码"));
        assert_eq!(app.state.adding.as_ref().unwrap().field, Field::Password, "the keyboard types into the field turned down");
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Digits)));
        type_in(&mut app, "12");
        let fx = tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        let join = Effect::JoinWlan { ssid: b"skyward".to_vec(), name: "skyward".into(), security: Security::Psk, password: Secret("secret12".into()), hidden: false };
        assert_eq!(fx, vec![join]);
        assert_eq!(app.screen(), Screen::Wlan, "the WLAN page shows how joining goes");
        assert_eq!((app.state.adding.as_ref(), app.state.password.as_str()), (None, ""), "nothing typed is kept");
    }

    #[test]
    fn a_network_added_by_hand_is_turned_down_for_a_name_too_long_and_joined_open_without_its_password() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan { power: Power::On, networks: vec![network("Skyward-Open", -72, Security::Open)], joined: None });
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::AddNetwork);
        tap(&mut app, &f, &i, Action::ChooseSecurity);
        tap(&mut app, &f, &i, Action::PickSecurity(Security::Sae));
        tap(&mut app, &f, &i, Action::TypeInto(Field::Password));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('x')));
        tap(&mut app, &f, &i, Action::ChooseSecurity);
        tap(&mut app, &f, &i, Action::PickSecurity(Security::Open));
        assert_eq!(app.state.adding.as_ref().unwrap().field, Field::Name, "with the password field gone, the keyboard types the name");
        for _ in 0..33 {
            tap(&mut app, &f, &i, Action::Type(Cap::Char('a')));
        }
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!(toast(&app), Some("网络名称不能超过 32 个字符"));
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        let fx = tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        let name = "a".repeat(32);
        assert_eq!(fx, vec![Effect::JoinWlan { ssid: name.clone().into_bytes(), name, security: Security::Open, password: Secret::default(), hidden: false }]);
    }

    #[test]
    fn the_keys_open_a_list_of_choices_take_one_and_close_it_going_back() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan { power: Power::On, networks: Vec::new(), joined: None });
        app.act(Action::Open(Screen::Wlan), 0);
        app.act(Action::AddNetwork, 0);
        app.frame(&f, &i);
        light_on(&mut app, &f, &i, Stop::Hit(Action::ChooseSecurity));
        press(&mut app, Key::Power, 0);
        assert!(app.state.adding.as_ref().unwrap().choosing);
        let t = app.theme();
        let stops: Vec<Stop> = focus::spots(&t, app.frame(&f, &i)).iter().map(|s| s.stop).collect();
        let pick = |s| Stop::Hit(Action::PickSecurity(s));
        assert_eq!(stops, [Stop::Back, pick(Security::Open), pick(Security::Psk), pick(Security::Sae)], "only the list and back");
        light_on(&mut app, &f, &i, pick(Security::Sae));
        press(&mut app, Key::Power, 0);
        let a = app.state.adding.clone().unwrap();
        assert_eq!((a.security, a.choosing), (Security::Sae, false));
        light_on(&mut app, &f, &i, Stop::Hit(Action::ChooseSecurity));
        press(&mut app, Key::Power, 0);
        press(&mut app, Key::Back, 0);
        assert_eq!((app.screen(), app.state.adding.as_ref().unwrap().choosing), (Screen::WlanAdd, false));
    }

    #[test]
    fn a_choice_shows_held_down_while_touched() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan { power: Power::On, networks: Vec::new(), joined: None });
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::AddNetwork);
        tap(&mut app, &f, &i, Action::ChooseSecurity);
        let wpa3 = Action::PickSecurity(Security::Sae);
        let rect = app.frame(&f, &i).hits.iter().find(|h| h.action == wpa3).unwrap().rect;
        // Clear of the words, where only the list's own colour shows.
        let at = |app: &mut App| {
            let c = &app.frame(&f, &i).canvas;
            let (x, y) = ((rect.x + rect.w) as u32 - 20, (rect.y + rect.h / 2.0) as u32);
            let k = ((y - c.held().start) * c.w + x) as usize * 4;
            Rgba::rgb(c.data[k], c.data[k + 1], c.data[k + 2])
        };
        let t = app.theme();
        assert_eq!(at(&mut app), t.pal.popup);
        let (x, y) = spot(&mut app, &f, &i, wpa3);
        app.touch(Touch::Down(0, x, y), &f, 0);
        assert_eq!(app.state.held, [wpa3]);
        assert_eq!(at(&mut app), over(t.pal.row_press, t.pal.popup));
        app.touch(Touch::Up(0), &f, 0);
        assert_eq!(app.state.held, []);
        assert_eq!(app.state.adding.as_ref().unwrap().security, Security::Sae);
    }

    #[test]
    fn a_networks_round_button_opens_its_details_and_its_row_joins_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let nearby = vec![network("Skyward", -34, Security::Psk), network("Skyward-Open", -72, Security::Open)];
        app.state.wlan = Some(Wlan { power: Power::On, networks: nearby, joined: None });
        app.act(Action::Open(Screen::Wlan), 0);
        assert_eq!(tap(&mut app, &f, &i, Action::Rescan), vec![Effect::ScanWlan]);
        tap(&mut app, &f, &i, Action::NetworkDetails(1));
        assert_eq!(app.screen(), Screen::WlanNetwork);
        assert_eq!(app.state.details.as_ref().map(|n| n.name.as_str()), Some("Skyward-Open"));
        assert!(!app.frame(&f, &i).hits.iter().any(|h| matches!(h.action, Action::LeaveNetwork | Action::ForgetNetwork)), "a network neither chosen nor kept has nothing to forget");
        app.key(Key::Back, 0);
        // The round button sits on its row, and is what a touch on it finds.
        let fr = app.frame(&f, &i);
        let row = fr.hits.iter().find(|h| h.action == Action::JoinNetwork(1)).expect("the row").rect;
        let round = fr.hits.iter().find(|h| h.action == Action::NetworkDetails(1)).expect("its round button").rect;
        assert!(row.contains(round.x + round.w / 2.0, round.y + round.h / 2.0));
        assert_eq!(fr.hit(round.x + round.w / 2.0, round.y + round.h / 2.0).map(|h| h.action), Some(Action::NetworkDetails(1)));
        assert_eq!(fr.hit(row.x + row.w / 3.0, row.y + row.h / 2.0).map(|h| h.action), Some(Action::JoinNetwork(1)));
    }

    fn kept(name: &str, password: &str) -> Saved {
        Saved { ssid: name.as_bytes().to_vec(), security: Security::Psk, password: Secret(password.into()), hidden: false }
    }

    /// The WLAN on with `networks` in range and none chosen.
    fn on(networks: &[Network]) -> Wlan {
        Wlan { power: Power::On, networks: networks.to_vec(), joined: None }
    }

    /// The WLAN on with `networks` in range and the one named `name` chosen.
    fn joining(networks: &[Network], name: &str, stage: Joining) -> Wlan {
        Wlan { joined: joined(name, stage).joined, ..on(networks) }
    }

    fn join(name: &str, security: Security, password: &str, hidden: bool) -> Effect {
        Effect::JoinWlan { ssid: name.as_bytes().to_vec(), name: name.into(), security, password: Secret(password.into()), hidden }
    }

    fn type_in(app: &mut App, f: &Fonts, i: &DeviceInfo, text: &str) {
        for ch in text.chars() {
            tap(app, f, i, Action::Type(Cap::Char(ch)));
        }
    }

    #[test]
    fn the_network_joined_last_of_those_kept_and_in_range_is_joined_by_itself() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan::default());
        // Joined before, and kept.
        app.state.saved.remember(kept("Home", "home-password"));
        app.state.saved.remember(Saved { hidden: true, ..kept("Office", "office-password") });
        assert!(app.set_wlan(on(&[]), 0).is_empty(), "nothing is found yet");
        let near = [network("Cafe", -30, Security::Open), network("Home", -40, Security::Psk)];
        assert_eq!(app.set_wlan(on(&near), 0), vec![join("Home", Security::Psk, "home-password", false)], "the office, joined last, is out of range");
        let all = [near[0].clone(), near[1].clone(), network("Office", -60, Security::PskSae)];
        assert!(app.set_wlan(on(&all), 0).is_empty(), "what was asked for is not asked over before the runtime tells of it");
        assert!(app.set_wlan(joining(&all, "Home", Joining::Joining), 0).is_empty());
        app.wlan_joined(kept("Home", "home-password"));
        assert!(app.set_wlan(joining(&all, "Home", Joining::Addressing), 0).is_empty(), "a network chosen stays the one");
        // Left by the user, it is kept, and passed over from then on.
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::JoinedDetails);
        assert_eq!(tap(&mut app, &f, &i, Action::LeaveNetwork), vec![Effect::LeaveWlan]);
        assert_eq!((app.screen(), app.state.saved.all().len()), (Screen::Wlan, 2));
        assert!(app.set_wlan(joining(&near, "Home", Joining::Addressing), 0).is_empty(), "a scan's results come before the runtime has left it");
        let office = join("Office", Security::PskSae, "office-password", true);
        assert_eq!(app.set_wlan(on(&all), 0), vec![office], "as the scan found it protected, and as one that hid its name");
        app.set_wlan(joining(&all, "Office", Joining::Joining), 0);
        tap(&mut app, &f, &i, Action::JoinedDetails);
        tap(&mut app, &f, &i, Action::LeaveNetwork);
        assert!(app.set_wlan(on(&all), 0).is_empty(), "neither network left is joined by itself again");
        // Turning the WLAN off and on brings neither back.
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        assert!(app.set_wlan(on(&all), 0).is_empty());
        // One the user joins again is joined by itself from then on.
        assert_eq!(tap(&mut app, &f, &i, Action::JoinNetwork(1)), vec![join("Home", Security::Psk, "home-password", false)]);
        assert_eq!(app.screen(), Screen::Wlan, "its password is kept, and none is asked for");
        app.set_wlan(joining(&all, "Home", Joining::Addressing), 0);
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        assert_eq!(app.set_wlan(on(&all), 0), vec![join("Home", Security::Psk, "home-password", false)]);
    }

    #[test]
    fn a_network_the_user_chooses_is_not_overtaken_by_one_kept() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let near = [network("Cafe", -30, Security::Open), network("Home", -40, Security::Psk)];
        app.state.wlan = Some(on(&near));
        app.state.saved.remember(kept("Home", "home-password"));
        app.act(Action::Open(Screen::Wlan), 0);
        assert_eq!(tap(&mut app, &f, &i, Action::JoinNetwork(0)), vec![join("Cafe", Security::Open, "", false)]);
        let found = [near[0].clone(), near[1].clone(), network("Skyward", -70, Security::Psk)];
        assert!(app.set_wlan(on(&found), 0).is_empty(), "a scan's results come before the runtime tells of the network chosen");
        app.set_wlan(joining(&found, "Cafe", Joining::Joining), 0);
        // A network that only shares a kept one's name is another network.
        let twin = [network("Home", -40, Security::Open)];
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        assert!(app.set_wlan(on(&twin), 0).is_empty(), "one that takes no password is not joined for one that took one");
        assert_eq!(tap(&mut app, &f, &i, Action::JoinNetwork(0)), vec![join("Home", Security::Open, "", false)], "nor with the password kept");
    }

    #[test]
    fn a_password_kept_that_is_refused_is_asked_for_again_and_the_new_one_kept_once_it_joins() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let near = [network("Home", -40, Security::Psk)];
        app.state.wlan = Some(on(&near));
        app.state.saved.remember(kept("Home", "old-password"));
        app.act(Action::Open(Screen::Wlan), 0);
        assert_eq!(tap(&mut app, &f, &i, Action::JoinNetwork(0)), vec![join("Home", Security::Psk, "old-password", false)]);
        app.set_wlan(joining(&near, "Home", Joining::Joining), 0);
        assert!(app.set_wlan(joining(&near, "Home", Joining::WrongPassword), 0).is_empty());
        assert_eq!(app.screen(), Screen::WlanPassword, "the password page opens by itself");
        assert_eq!(toast(&app), Some("密码错误"));
        assert_eq!(app.state.joining.as_ref().map(|n| n.name.as_str()), Some("Home"));
        assert_eq!(app.state.saved.all(), [kept("Home", "old-password")], "what is kept stays until another password joins");
        // A password typed and refused shows on the network's row, as one
        // typed for a network joined for the first time does.
        type_in(&mut app, &f, &i, "wrongpassword");
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![join("Home", Security::Psk, "wrongpassword", false)]);
        app.set_wlan(joining(&near, "Home", Joining::Joining), 0);
        app.set_wlan(joining(&near, "Home", Joining::WrongPassword), 0);
        assert_eq!(app.screen(), Screen::Wlan);
        tap(&mut app, &f, &i, Action::OpenJoined);
        assert_eq!(app.screen(), Screen::WlanPassword);
        assert!(!app.state.remember_wlan, "the switch that keeps it is off as the page opens");
        tap(&mut app, &f, &i, Action::Toggle(Switch::RememberWlan));
        type_in(&mut app, &f, &i, "rightpassword");
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![join("Home", Security::Psk, "rightpassword", false)]);
        app.set_wlan(joining(&near, "Home", Joining::Joining), 0);
        assert_eq!(app.state.saved.all(), [kept("Home", "old-password")], "not before the network takes it");
        // The runtime tells what the network was joined with, and what is
        // kept is the key the password makes, not the password.
        app.wlan_joined(kept("Home", "rightpassword"));
        app.set_wlan(joining(&near, "Home", Joining::Addressing), 0);
        let key: String = skyward_net::supplicant::psk(b"Home", "rightpassword").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(app.state.saved.all(), [kept("Home", &key)]);
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        assert_eq!(app.set_wlan(on(&near), 0), vec![join("Home", Security::Psk, &key, false)], "and joined by itself with it");
    }

    #[test]
    fn a_password_typed_with_the_switch_off_joins_and_is_not_kept() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let near = [network("Home", -40, Security::Psk), network("Cafe", -30, Security::Open)];
        app.state.wlan = Some(on(&near));
        app.state.saved.remember(kept("Home", "old-password"));
        app.act(Action::Open(Screen::Wlan), 0);
        assert_eq!(tap(&mut app, &f, &i, Action::JoinNetwork(0)), vec![join("Home", Security::Psk, "old-password", false)]);
        app.set_wlan(joining(&near, "Home", Joining::Joining), 0);
        app.set_wlan(joining(&near, "Home", Joining::WrongPassword), 0);
        assert_eq!(app.screen(), Screen::WlanPassword, "the password kept is refused");
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|h| h.action == Action::Toggle(Switch::RememberWlan)), "the page offers to keep it");
        type_in(&mut app, &f, &i, "newpassword");
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![join("Home", Security::Psk, "newpassword", false)]);
        app.set_wlan(joining(&near, "Home", Joining::Joining), 0);
        app.wlan_joined(kept("Home", "newpassword"));
        assert!(app.state.saved.get(b"Home").is_none(), "neither the new password nor the old one is kept");
        // One with no password keeps no secret, and is kept as before.
        app.wlan_joined(Saved { ssid: b"Cafe".to_vec(), security: Security::Open, password: Secret::default(), hidden: false });
        assert_eq!(app.state.saved.all().len(), 1);
    }

    #[test]
    fn a_password_kept_that_is_refused_behind_another_page_waits_on_the_networks_row() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let near = [network("Home", -40, Security::Psk)];
        app.state.wlan = Some(Wlan { power: Power::Starting, ..Wlan::default() });
        app.state.saved.remember(kept("Home", "old-password"));
        assert_eq!(app.set_wlan(on(&near), 0), vec![join("Home", Security::Psk, "old-password", false)]);
        app.set_wlan(joining(&near, "Home", Joining::Joining), 0);
        assert!(app.set_wlan(joining(&near, "Home", Joining::WrongPassword), 0).is_empty());
        assert_eq!((app.screen(), toast(&app)), (Screen::Home, None), "no page opens over the one shown");
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::JoinedDetails);
        assert_eq!(app.screen(), Screen::WlanNetwork, "the round button opens its details, where it can be forgotten");
        app.key(Key::Back, 0);
        tap(&mut app, &f, &i, Action::OpenJoined);
        assert_eq!(app.screen(), Screen::WlanPassword, "and its row asks for the password");
        app.key(Key::Back, 0);
        // It is not tried by itself again with the password refused.
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        assert!(app.set_wlan(on(&near), 0).is_empty());
    }

    #[test]
    fn a_network_kept_is_forgotten_from_its_details_in_range_or_out() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let near = [network("Cafe", -30, Security::Open), network("Home", -40, Security::Psk)];
        app.state.wlan = Some(joining(&near, "Home", Joining::Addressing));
        app.state.saved.remember(Saved { hidden: true, ..kept("Attic", "attic-password") });
        app.state.saved.remember(kept("Home", "home-password"));
        app.act(Action::Open(Screen::Wlan), 0);
        let away = |app: &mut App| -> Vec<Action> { app.frame(&f, &i).hits.iter().map(|h| h.action).filter(|a| matches!(a, Action::SavedDetails(_))).collect() };
        assert_eq!(away(&mut app), [Action::SavedDetails(1)], "the one out of range, by its place among those kept");
        tap(&mut app, &f, &i, Action::SavedDetails(1));
        assert_eq!((app.screen(), app.state.details.as_ref().map(|n| n.name.as_str())), (Screen::WlanNetwork, Some("Attic")));
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::LeaveNetwork), "a network not joined is not left");
        assert!(tap(&mut app, &f, &i, Action::ForgetNetwork).is_empty(), "the network joined stays joined");
        assert_eq!((app.screen(), app.state.saved.all()), (Screen::Wlan, [kept("Home", "home-password")].as_slice()));
        assert!(away(&mut app).is_empty());
        // Forgetting the one joined leaves it, and it is not joined again.
        tap(&mut app, &f, &i, Action::JoinedDetails);
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::LeaveNetwork), "a network kept can be left and stay kept");
        assert_eq!(tap(&mut app, &f, &i, Action::ForgetNetwork), vec![Effect::LeaveWlan]);
        assert!(app.state.saved.all().is_empty());
        assert!(app.set_wlan(on(&near), 0).is_empty());
        tap(&mut app, &f, &i, Action::JoinNetwork(1));
        assert_eq!(app.screen(), Screen::WlanPassword, "its password is asked for as a new network's is");
        app.key(Key::Back, 0);
        // One kept and in range is forgotten from the details its round
        // button opens.
        app.state.saved.remember(kept("Home", "home-password"));
        tap(&mut app, &f, &i, Action::NetworkDetails(1));
        assert!(tap(&mut app, &f, &i, Action::ForgetNetwork).is_empty());
        assert!(app.state.saved.all().is_empty());
    }

    #[test]
    fn the_wlan_comes_on_again_where_its_switch_was_left_on() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        assert!(app.resume_wlan().is_empty(), "a phone whose WLAN is not brought up");
        app.state.wlan = Some(Wlan::default());
        assert!(app.resume_wlan().is_empty(), "left off, it stays off");
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::Toggle(Switch::Wlan));
        let kept = app.settings();
        assert!(kept.wlan);
        // A WLAN that did not come up is tried again at the next start.
        app.set_wlan(Wlan { power: Power::Failed("wpa_supplicant ended as it started".into()), ..Wlan::default() }, 0);
        assert!(app.settings().wlan);
        let mut next = App::new(Screen::Home, W, H, PPD);
        next.state.wlan = Some(Wlan::default());
        next.take_settings(Some(&kept), None);
        assert_eq!(next.resume_wlan(), vec![Effect::Wlan(true)]);
        assert_eq!(next.state.wlan.as_ref().unwrap().power, Power::Starting, "the switch shows on at once");
        assert!(next.resume_wlan().is_empty(), "asked once");
        next.set_wlan(on(&[]), 0);
        next.act(Action::Open(Screen::Wlan), 0);
        tap(&mut next, &f, &i, Action::Toggle(Switch::Wlan));
        assert!(!next.settings().wlan);
    }
}
