//! The networks the recovery has joined, kept from one start to the next so
//! that it joins them again by itself: each with its name, how it is
//! protected and its password, the one joined last first. They are kept as
//! JSON, a name in hex, since it need not be UTF-8, and a protection by its
//! name, so a later version that lists them otherwise reads them the same.

use crate::supplicant::{self, Security};
use crate::wlan::Network;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// The longest name a network can have, in bytes.
pub const SSID_MAX: usize = 32;

/// How a network kept is protected, by name: those the recovery joins.
const SECURITIES: [(Security, &str); 5] =
    [(Security::Open, "open"), (Security::Owe, "owe"), (Security::Psk, "psk"), (Security::Sae, "sae"), (Security::PskSae, "psk_sae")];

/// A password, which what is printed of it leaves out: the recovery prints
/// each effect the pages ask for.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secret({} characters)", self.0.chars().count())
    }
}

/// A network joined, and what it was joined with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// Its name as the access point sends it, which need not be UTF-8.
    pub ssid: Vec<u8>,
    pub security: Security,
    /// Empty for a network joined with none.
    pub password: Secret,
    /// No scan saw the network as it was joined: it hides its name, and
    /// answers only a scan that names it.
    pub hidden: bool,
}

impl Saved {
    /// Its name to show: as UTF-8, with what is not put right.
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.ssid).into_owned()
    }

    /// Whether a network of this name a scan found protected as `security`
    /// is this one: joined with a password as it was, or with none as it
    /// was, and with a password such a protection takes.
    pub fn fits(&self, security: Security) -> bool {
        security.password() == self.security.password() && supplicant::network_commands(0, &self.ssid, security, &self.password.0, self.hidden).is_ok()
    }
}

/// The networks kept, the one joined last first, each name once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedNetworks {
    networks: Vec<Saved>,
}

/// The networks as their file holds them.
#[derive(Serialize, Deserialize)]
struct File {
    #[serde(default)]
    networks: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    /// The name's bytes, in hex.
    ssid: String,
    /// The protection: open, owe, psk, sae or psk_sae.
    security: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    password: String,
    #[serde(default)]
    hidden: bool,
}

impl SavedNetworks {
    /// Read networks as [`SavedNetworks::text`] writes them. One whose name
    /// is no network's, or whose protection this version does not join, is
    /// left out, as is one named a second time.
    pub fn read(text: &str) -> Result<SavedNetworks> {
        let file: File = serde_json::from_str(text).context("read the networks kept")?;
        let mut networks: Vec<Saved> = Vec::new();
        for entry in file.networks {
            let Ok(ssid) = hex::decode(&entry.ssid) else { continue };
            let Some(&(security, _)) = SECURITIES.iter().find(|(_, name)| *name == entry.security) else { continue };
            if ssid.is_empty() || ssid.len() > SSID_MAX || networks.iter().any(|n| n.ssid == ssid) {
                continue;
            }
            networks.push(Saved { ssid, security, password: Secret(entry.password), hidden: entry.hidden });
        }
        Ok(SavedNetworks { networks })
    }

    /// The networks as their file holds them.
    pub fn text(&self) -> String {
        let entry = |n: &Saved| Entry {
            ssid: hex::encode(&n.ssid),
            security: SECURITIES.iter().find(|(s, _)| *s == n.security).expect("a network kept is one the recovery joins").1.to_string(),
            password: n.password.0.clone(),
            hidden: n.hidden,
        };
        let file = File { networks: self.networks.iter().map(entry).collect() };
        serde_json::to_string_pretty(&file).expect("networks always make JSON") + "\n"
    }

    /// The networks, the one joined last first.
    pub fn all(&self) -> &[Saved] {
        &self.networks
    }

    /// The network kept under the name `ssid`.
    pub fn get(&self, ssid: &[u8]) -> Option<&Saved> {
        self.networks.iter().find(|n| n.ssid == ssid)
    }

    /// The network kept that `found`, one a scan found, is.
    pub fn of(&self, found: &Network) -> Option<&Saved> {
        self.get(&found.ssid).filter(|n| n.fits(found.security))
    }

    /// Keep `network`, just joined, ahead of the others, in place of what
    /// was kept under its name.
    pub fn remember(&mut self, network: Saved) {
        self.networks.retain(|n| n.ssid != network.ssid);
        self.networks.insert(0, network);
    }

    /// Keep the network named `ssid` no longer.
    pub fn forget(&mut self, ssid: &[u8]) {
        self.networks.retain(|n| n.ssid != ssid);
    }

    /// The network to join with no one asking, of those `found` in range:
    /// the one joined last of those kept, but for the ones `left`, which
    /// are not joined again by themselves.
    pub fn pick<'a>(&'a self, found: &'a [Network], left: &[Vec<u8>]) -> Option<(&'a Saved, &'a Network)> {
        self.networks.iter().filter(|n| !left.contains(&n.ssid)).find_map(|n| found.iter().find(|f| f.ssid == n.ssid && n.fits(f.security)).map(|f| (n, f)))
    }

    /// The names of the networks kept that hide theirs, which a scan has
    /// to ask for by name to find.
    pub fn hidden(&self) -> Vec<Vec<u8>> {
        self.networks.iter().filter(|n| n.hidden).map(|n| n.ssid.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wlan::Bands;

    fn saved(name: &[u8], security: Security, password: &str) -> Saved {
        Saved { ssid: name.to_vec(), security, password: Secret(password.into()), hidden: false }
    }

    fn found(name: &[u8], security: Security) -> Network {
        Network { ssid: name.to_vec(), name: String::from_utf8_lossy(name).into_owned(), signal: -50, frequency: 5805, bands: Bands::of(5805), security }
    }

    fn kept(networks: &[Saved]) -> SavedNetworks {
        let mut all = SavedNetworks::default();
        for n in networks.iter().rev() {
            all.remember(n.clone());
        }
        all
    }

    #[test]
    fn the_networks_go_round_through_their_file() {
        let all = kept(&[
            saved("Skyward客厅".as_bytes(), Security::Psk, "pass\"word"),
            Saved { hidden: true, ..saved(b"\xff\xfe attic", Security::Sae, "密码") },
            saved(b"Skyward-Open", Security::Open, ""),
            saved(b"Skyward-Owe", Security::Owe, ""),
            saved(b"Skyward-Both", Security::PskSae, "12345678"),
        ]);
        let back = SavedNetworks::read(&all.text()).unwrap();
        assert_eq!(back, all, "in the order they were kept, a name that is not UTF-8 as it is");
        assert_eq!(back.all()[1].name(), "\u{fffd}\u{fffd} attic");
        assert_eq!(SavedNetworks::read(&SavedNetworks::default().text()).unwrap(), SavedNetworks::default());
    }

    #[test]
    fn each_network_is_kept_as_what_it_means() {
        let all = kept(&[Saved { hidden: true, ..saved(b"Skyward", Security::Psk, "secret12") }, saved(b"Open", Security::Open, "")]);
        let json: serde_json::Value = serde_json::from_str(&all.text()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "networks": [
                { "ssid": "536b7977617264", "security": "psk", "password": "secret12", "hidden": true },
                { "ssid": "4f70656e", "security": "open", "hidden": false },
            ] })
        );
    }

    #[test]
    fn what_this_version_cannot_join_is_left_out() {
        let text = r#"{ "version": 2, "networks": [
            { "ssid": "536b7977617264", "security": "psk", "password": "secret12", "band": "5" },
            { "ssid": "not hex", "security": "psk", "password": "secret12" },
            { "ssid": "", "security": "open" },
            { "ssid": "4141414141414141414141414141414141414141414141414141414141414141aa", "security": "open" },
            { "ssid": "4f70656e", "security": "wpa4", "password": "secret12" },
            { "ssid": "536b7977617264", "security": "open" },
            { "ssid": "4f70656e", "security": "owe" }
        ] }"#;
        let all = SavedNetworks::read(text).unwrap();
        assert_eq!(all.all(), [saved(b"Skyward", Security::Psk, "secret12"), saved(b"Open", Security::Owe, "")]);
        assert_eq!(SavedNetworks::read("{}").unwrap(), SavedNetworks::default(), "a file with none");
        assert!(SavedNetworks::read("networks = []").is_err(), "not JSON");
        assert!(SavedNetworks::read(r#"{ "networks": [{ "ssid": "4f70656e" }] }"#).is_err(), "a network kept names its protection");
    }

    #[test]
    fn a_network_joined_again_goes_first_with_what_it_was_joined_with() {
        let mut all = kept(&[saved(b"Home", Security::Psk, "old-password"), saved(b"Office", Security::Psk, "12345678")]);
        all.remember(saved(b"Office", Security::Sae, "new"));
        assert_eq!(all.all(), [saved(b"Office", Security::Sae, "new"), saved(b"Home", Security::Psk, "old-password")]);
        assert_eq!(all.get(b"Home").map(|n| n.password.0.as_str()), Some("old-password"));
        all.forget(b"Office");
        assert_eq!(all.all(), [saved(b"Home", Security::Psk, "old-password")]);
        all.forget(b"Nowhere");
        assert_eq!(all.all().len(), 1);
    }

    #[test]
    fn a_network_found_is_the_one_kept_where_its_password_still_joins_it() {
        let home = saved(b"Home", Security::Psk, "12345678");
        assert!(home.fits(Security::Psk) && home.fits(Security::PskSae) && home.fits(Security::Sae), "a router moved on to WPA3");
        assert!(!home.fits(Security::Open) && !home.fits(Security::Owe), "one of its name that asks no password is another");
        assert!(!home.fits(Security::Wep) && !home.fits(Security::Enterprise));
        let short = saved(b"Home", Security::Sae, "short");
        assert!(short.fits(Security::Sae) && !short.fits(Security::Psk), "a password WPA2 cannot take");
        let open = saved(b"Cafe", Security::Open, "");
        assert!(open.fits(Security::Open) && open.fits(Security::Owe) && !open.fits(Security::Psk) && !open.fits(Security::Wep));
        let all = kept(&[home.clone(), open]);
        assert_eq!(all.of(&found(b"Home", Security::PskSae)), Some(&home));
        assert_eq!(all.of(&found(b"Home", Security::Open)), None);
        assert_eq!(all.of(&found(b"Elsewhere", Security::Psk)), None);
    }

    #[test]
    fn the_network_joined_last_of_those_in_range_is_the_one_joined_by_itself() {
        let all = kept(&[saved(b"Office", Security::Psk, "12345678"), saved(b"Home", Security::Psk, "87654321"), saved(b"Cafe", Security::Open, "")]);
        let range = [found(b"Cafe", Security::Open), found(b"Stranger", Security::Open), found(b"Home", Security::Psk)];
        let picked = |all: &SavedNetworks, range: &[Network], left: &[Vec<u8>]| all.pick(range, left).map(|(n, f)| (n.name(), f.security));
        assert_eq!(picked(&all, &range, &[]), Some(("Home".into(), Security::Psk)), "the office, joined last, is not in range");
        assert_eq!(picked(&all, &range, &[b"Home".to_vec()]), Some(("Cafe".into(), Security::Open)), "one left is passed over");
        assert_eq!(picked(&all, &range, &[b"Home".to_vec(), b"Cafe".to_vec()]), None);
        assert_eq!(picked(&all, &[found(b"Stranger", Security::Open)], &[]), None, "none kept is in range");
        assert_eq!(picked(&all, &[], &[]), None, "nothing found yet");
        let twin = [found(b"Office", Security::Open), found(b"Cafe", Security::Owe)];
        assert_eq!(picked(&all, &twin, &[]), Some(("Cafe".into(), Security::Owe)), "a network that took a password is not joined open");
        let mut again = all.clone();
        again.remember(saved(b"Cafe", Security::Open, ""));
        assert_eq!(picked(&again, &range, &[]), Some(("Cafe".into(), Security::Open)), "joined again, it comes first");
    }

    #[test]
    fn networks_that_hide_their_names_are_the_ones_a_scan_asks_for() {
        let all = kept(&[Saved { hidden: true, ..saved(b"Attic", Security::Psk, "12345678") }, saved(b"Home", Security::Psk, "87654321")]);
        assert_eq!(all.hidden(), [b"Attic".to_vec()]);
        assert!(SavedNetworks::default().hidden().is_empty());
    }

    #[test]
    fn what_is_printed_of_a_network_leaves_its_password_out() {
        let printed = format!("{:?}", kept(&[saved(b"Home", Security::Psk, "hunter2-hunter2")]));
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(printed.contains("Secret(15 characters)"), "{printed}");
    }
}
