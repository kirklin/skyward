use crate::app::Screen;
use crate::lang::{same, Lang, Text};
use crate::texts::{self, page, search::keys};
use unicode_script::{Script, UnicodeScript};

/// A feature or partition the search finds, and the page it opens.
pub struct Entry {
    pub title: Text,
    /// Where it lives, shown under the title.
    pub place: Text,
    pub screen: Screen,
    /// What it answers to besides its title, in each language: words in
    /// the Latin letters the keyboard types, with a space between them.
    /// Chinese gives pinyin in full and by initials, a language written in
    /// other letters how it writes its words in Latin ones, and English
    /// the names every language borrows.
    pub keys: Text,
}

const fn entry(title: Text, place: Text, screen: Screen, keys: Text) -> Entry {
    Entry { title, place, screen, keys }
}

/// A title as the keyboard can type it: in small letters, each Latin
/// letter that carries a mark as the plain letter under it, so that
/// `guncelle` finds Güncelle. Letters of other scripts stay as they are.
fn typed(title: &str) -> String {
    title
        .chars()
        .map(|ch| match ch.script() {
            Script::Latin if !ch.is_ascii() => deunicode::deunicode_char(ch).unwrap_or_default().to_ascii_lowercase(),
            _ => ch.to_lowercase().collect(),
        })
        .collect()
}

/// A partition, named the same in every language.
const fn partition(name: &'static str, place: Text, screen: Screen) -> Entry {
    Entry { title: same(name), place, screen, keys: same("") }
}

const HOME: Text = page::HOME;
const INSTALL: Text = page::INSTALL;
const ADVANCED: Text = page::ADVANCED;
const SETTINGS: Text = page::SETTINGS;
const MOUNT: Text = page::MOUNT;

pub const ENTRIES: &[Entry] = &[
    entry(page::WLAN, HOME, Screen::Wlan, keys::WLAN),
    entry(page::DUAL_BOOT, HOME, Screen::Systems, keys::DUAL_BOOT),
    entry(INSTALL, HOME, Screen::Install, keys::INSTALL),
    entry(texts::install::title::FROM_STORAGE, INSTALL, Screen::Install, keys::FROM_STORAGE),
    entry(texts::install::title::FROM_USB_DRIVE, INSTALL, Screen::Install, keys::FROM_USB_DRIVE),
    entry(texts::install::title::FROM_COMPUTER, INSTALL, Screen::Install, keys::FROM_COMPUTER),
    entry(page::BACKUP, HOME, Screen::Backup, keys::BACKUP),
    entry(page::RESTORE, HOME, Screen::Restore, keys::RESTORE),
    entry(MOUNT, HOME, Screen::Mount, keys::MOUNT),
    entry(page::WIPE, HOME, Screen::Wipe, keys::WIPE),
    entry(ADVANCED, HOME, Screen::Advanced, keys::ADVANCED),
    entry(page::FILES, ADVANCED, Screen::Files, keys::FILES),
    entry(page::TERMINAL, ADVANCED, Screen::Terminal, keys::TERMINAL),
    entry(page::RELABEL, ADVANCED, Screen::Relabel, keys::RELABEL),
    entry(page::FILESYSTEMS, ADVANCED, Screen::Filesystems, keys::FILESYSTEMS),
    entry(page::LOGS, ADVANCED, Screen::Logs, keys::LOGS),
    entry(page::UPDATE, ADVANCED, Screen::Update, keys::UPDATE),
    entry(SETTINGS, HOME, Screen::Settings, keys::SETTINGS),
    entry(texts::settings::DARK_MODE, SETTINGS, Screen::Settings, keys::DARK_MODE),
    entry(texts::settings::SCREEN_BRIGHTNESS, SETTINGS, Screen::Settings, keys::BRIGHTNESS),
    entry(page::SCREEN_TIMEOUT, SETTINGS, Screen::ScreenOff, keys::SCREEN_TIMEOUT),
    entry(texts::access::TITLE, SETTINGS, Screen::RecoveryLock, keys::ACCESS),
    entry(texts::settings::VIBRATION_INTENSITY, SETTINGS, Screen::Settings, keys::VIBRATION_INTENSITY),
    entry(texts::settings::TOUCH_VIBRATION, SETTINGS, Screen::Settings, keys::TOUCH_VIBRATION),
    entry(texts::settings::FILE_TRANSFER, SETTINGS, Screen::Settings, keys::FILE_TRANSFER),
    entry(texts::settings::ADB, SETTINGS, Screen::Settings, keys::ADB),
    entry(page::LANGUAGE, SETTINGS, Screen::Language, keys::LANGUAGE),
    entry(page::TIME_ZONE, SETTINGS, Screen::TimeZone, keys::TIME_ZONE),
    // After the settings: in some languages its title holds their name,
    // and whoever types that name looks for them.
    entry(texts::wipe::RESET, page::WIPE, Screen::FactoryReset, keys::FACTORY_RESET),
    entry(page::REBOOT, HOME, Screen::Reboot, keys::REBOOT),
    entry(texts::slot::BOOT_SLOT, page::REBOOT, Screen::Slot, keys::SLOT),
    entry(page::ABOUT, SETTINGS, Screen::About, keys::ABOUT),
    entry(page::SKYWARD_UPDATE, SETTINGS, Screen::SkywardUpdate, keys::SKYWARD_UPDATE),
    entry(page::SPECS, texts::search::IN_ABOUT, Screen::Specs, keys::SPECS),
    entry(page::LICENSE, texts::search::IN_SPECS, Screen::License, keys::LICENSE),
    entry(page::FONTS, texts::search::IN_SPECS, Screen::FontLicense, keys::FONTS),
    partition("boot", INSTALL, Screen::Install),
    partition("init_boot", INSTALL, Screen::Install),
    partition("vendor_boot", INSTALL, Screen::Install),
    partition("recovery", INSTALL, Screen::Install),
    partition("dtbo", INSTALL, Screen::Install),
    partition("vbmeta", INSTALL, Screen::Install),
    partition("system", MOUNT, Screen::Mount),
    partition("system_ext", MOUNT, Screen::Mount),
    partition("product", MOUNT, Screen::Mount),
    partition("vendor", MOUNT, Screen::Mount),
    partition("odm", MOUNT, Screen::Mount),
    partition("vendor_dlkm", MOUNT, Screen::Mount),
    partition("system_dlkm", MOUNT, Screen::Mount),
    partition("odm_dlkm", MOUNT, Screen::Mount),
];

/// The entries `query` finds, best first: a title in `l` holding it, then a
/// key starting with it, then a key holding it. The keys are those of `l`
/// and the English ones.
pub fn find(query: &str, l: Lang) -> Vec<&'static Entry> {
    let q = typed(query.trim());
    if q.is_empty() {
        return Vec::new();
    }
    let rank = |e: &Entry| {
        let keys = || l.pick(e.keys).split(' ').chain(Lang::En.pick(e.keys).split(' '));
        if typed(l.pick(e.title)).contains(&q) {
            Some(0)
        } else if keys().any(|k| k.starts_with(&q)) {
            Some(1)
        } else if keys().any(|k| k.contains(&q)) {
            Some(2)
        } else {
            None
        }
    };
    let mut found: Vec<(u8, usize, &Entry)> = ENTRIES.iter().enumerate().filter_map(|(k, e)| rank(e).map(|r| (r, k, e))).collect();
    found.sort_by_key(|&(r, k, _)| (r, k));
    found.into_iter().map(|(_, _, e)| e).collect()
}

/// What [`find`] finds that the phone has, as `offers` tells of each page:
/// a phone whose WLAN the recovery does not bring up has no WLAN page.
pub fn find_on(query: &str, l: Lang, offers: impl Fn(Screen) -> bool) -> Vec<&'static Entry> {
    find(query, l).into_iter().filter(|e| offers(e.screen)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(query: &str) -> Vec<&'static str> {
        find(query, Lang::Hans).iter().map(|e| Lang::Hans.pick(e.title)).collect()
    }

    #[test]
    fn pinyin_initials_and_english_all_find_a_feature() {
        assert_eq!(titles("bf"), ["备份"]);
        assert_eq!(titles("beifen"), ["备份"]);
        assert_eq!(titles("Backup"), ["备份"]);
        assert_eq!(titles("xpsj"), ["息屏时间"]);
    }

    #[test]
    fn a_title_holding_the_query_comes_before_keys_that_do() {
        // vendor_boot holds "boot" in its title; the reboot page only in a key.
        let found = titles("boot");
        assert_eq!(&found[..3], ["boot", "init_boot", "vendor_boot"]);
        assert!(found.contains(&"重启"), "{found:?}");
    }

    #[test]
    fn the_recovery_lock_is_found_by_method_and_pinyin() {
        for query in ["mima", "fwbh", "password", "pattern", "pin"] {
            assert!(find(query, Lang::Hans).iter().any(|entry| entry.screen == Screen::RecoveryLock));
        }
    }

    #[test]
    fn chinese_titles_match_as_typed() {
        assert_eq!(titles("挂载"), ["挂载"]);
    }

    #[test]
    fn the_filesystem_page_is_found_by_what_it_does() {
        assert_eq!(titles("wjxt"), ["文件系统"]);
        assert_eq!(titles("fsck"), ["文件系统"]);
        assert_eq!(titles("genghuan"), ["文件系统"]);
    }

    #[test]
    fn the_wlan_is_found_where_the_phone_has_it() {
        assert_eq!(titles("wifi"), ["WLAN"]);
        assert_eq!(find_on("wlan", Lang::Hans, |_| true).iter().map(|e| Lang::Hans.pick(e.title)).collect::<Vec<_>>(), ["WLAN"]);
        assert!(find_on("wlan", Lang::Hans, |s| s != Screen::Wlan).is_empty());
        assert_eq!(titles("xiazai"), ["系统更新", "Skyward 更新"]);
    }

    #[test]
    fn the_second_system_is_found_where_the_phone_can_hold_one() {
        assert_eq!(titles("sxt"), ["双系统"]);
        assert_eq!(titles("qiehuan"), ["双系统"]);
        assert_eq!(find("dual", Lang::En).iter().map(|e| Lang::En.pick(e.title)).collect::<Vec<_>>(), ["Dual boot"]);
        assert!(find_on("shuangxitong", Lang::Hans, |s| s != Screen::Systems).is_empty());
    }

    #[test]
    fn skyward_is_updated_from_its_own_page() {
        assert_eq!(titles("skyward"), ["Skyward 更新"]);
        assert_eq!(titles("gengxin"), ["系统更新", "Skyward 更新"]);
        assert_eq!(titles("hfccsz"), ["恢复出厂设置"]);
        assert_eq!(titles("设置"), ["设置", "恢复出厂设置"], "the settings come before a title that holds their name");
        assert!(find_on("skyward", Lang::Hans, |s| s != Screen::SkywardUpdate).is_empty());
    }

    #[test]
    fn a_title_is_found_in_the_language_the_pages_speak() {
        let english = |query| find(query, Lang::En).iter().map(|e| Lang::En.pick(e.title)).collect::<Vec<_>>();
        assert_eq!(english("brightness"), ["Screen brightness"]);
        assert_eq!(english("about"), ["About phone"]);
        assert_eq!(english("wi-fi"), ["Wi-Fi"]);
        let traditional = find("設定", Lang::Hant);
        assert_eq!(traditional.first().map(|e| Lang::Hant.pick(e.title)), Some("設定"));
        assert!(find("设置", Lang::Hant).is_empty(), "the simplified title belongs to the other script");
    }

    #[test]
    fn a_language_answers_to_its_own_keys_and_the_english_ones() {
        assert!(find("beifen", Lang::En).is_empty(), "pinyin is Chinese's own");
        for l in Lang::ALL {
            let found: Vec<Screen> = find("sideload", l).iter().map(|e| e.screen).collect();
            assert_eq!(found, [Screen::Install], "{l:?} finds installing from a computer by the name every language borrows");
        }
    }

    #[test]
    fn a_title_is_found_as_the_keyboard_types_it() {
        assert_eq!(typed("Güncelle"), "guncelle");
        assert_eq!(typed("İptal Işık"), "iptal isik", "Turkish's two letters I");
        assert_eq!(typed("Tiếng Việt"), "tieng viet");
        assert_eq!(typed("Straße"), "strasse");
        assert_eq!(typed("Настройки"), "настройки", "letters the keyboard lacks stay themselves");
        assert_eq!(typed("設定"), "設定");
        for l in Lang::ALL {
            for e in ENTRIES {
                let title = typed(l.pick(e.title));
                let found = find(&title, l);
                assert!(found.iter().any(|f| f.screen == e.screen && l.pick(f.title) == l.pick(e.title)), "{l:?} finds {title:?} by its own title");
            }
        }
    }

    #[test]
    fn every_key_is_one_the_keyboard_types() {
        for l in Lang::ALL {
            for e in ENTRIES {
                let keys = l.pick(e.keys);
                assert!(keys.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == ' '), "{l:?} gives {keys:?}");
                assert!(!keys.starts_with(' ') && !keys.ends_with(' ') && !keys.contains("  "), "{l:?} gives {keys:?}");
            }
        }
    }

    #[test]
    fn nothing_typed_finds_nothing() {
        assert!(find("", Lang::Hans).is_empty());
        assert!(find("   ", Lang::En).is_empty());
        assert!(find("zzzz", Lang::Hant).is_empty());
    }
}
