//! Takes out of a log what names this phone or its owner before the log
//! leaves the recovery: serial numbers, IMEI and MEID, device ids, MAC
//! addresses, Wi-Fi network names and passwords. Logs are often attached to
//! public issues, and the kernel's command line alone carries the phone's
//! serial numbers.
//!
//! A value is found three ways: after a known key (`key=value`,
//! `[key]: [value]`, `key: value`, `key="value"`, with the key's last dotted
//! part compared, so `androidboot.serialno` counts as `serialno`); as a MAC
//! address anywhere; and as a lone run of exactly 15 digits, the length of
//! an IMEI. Everything else is left as it is.

/// What a removed value is replaced with.
pub const REMOVED: &str = "[removed]";

/// What a MAC address is replaced with.
const MAC: &str = "xx:xx:xx:xx:xx:xx";

/// The keys whose values are taken out, as the last dotted part of the key,
/// in lower case.
const KEYS: [&str; 21] = [
    "serialno",
    "serial",
    "ap_serial",
    "cp_serial",
    "serial_number",
    "imei",
    "imei1",
    "imei2",
    "meid",
    "did",
    "uniquenumber",
    "macaddr",
    "wifimacaddr",
    "btmacaddr",
    "bt_addr",
    "mac",
    "ssid",
    "bssid",
    "psk",
    "password",
    "passphrase",
];

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'.'
}

/// The length of a MAC address (six hex pairs joined by `:` or `-`) that
/// starts at `at`, if one does and is not part of something longer.
fn mac_at(b: &[u8], at: usize) -> Option<usize> {
    const LEN: usize = 17;
    let s = b.get(at..at + LEN)?;
    let sep = s[2];
    if sep != b':' && sep != b'-' {
        return None;
    }
    if at > 0 && (b[at - 1] == sep || b[at - 1].is_ascii_hexdigit()) {
        return None;
    }
    for (i, &c) in s.iter().enumerate() {
        let ok = if i % 3 == 2 { c == sep } else { c.is_ascii_hexdigit() };
        if !ok {
            return None;
        }
    }
    match b.get(at + LEN) {
        Some(&c) if c.is_ascii_hexdigit() || c == sep => None,
        _ => Some(LEN),
    }
}

/// Where the value after a key that ends at `end` lies: past an optional
/// `]`, a `=` or `:`, spaces and an optional `[` or quote, up to the
/// matching close or the first space or separator. None when there is no
/// value there.
fn value_after(b: &[u8], end: usize) -> Option<(usize, usize)> {
    let mut j = end;
    if b.get(j) == Some(&b']') {
        j += 1;
    }
    let separated = matches!(b.get(j), Some(b'=') | Some(b':'));
    if separated {
        j += 1;
    }
    while b.get(j) == Some(&b' ') {
        j += 1;
    }
    let close = match b.get(j) {
        Some(b'[') if separated => Some(b']'),
        Some(&q) if q == b'"' || q == b'\'' => Some(q),
        // Without `=` or `:` only a quoted value counts: `ssid 'name'`.
        _ if !separated => return None,
        _ => None,
    };
    let start = if close.is_some() { j + 1 } else { j };
    let mut k = start;
    match close {
        Some(c) => {
            while k < b.len() && b[k] != c && b[k] != b'\n' {
                k += 1;
            }
        }
        None => {
            while k < b.len() && !b[k].is_ascii_whitespace() && !b",;)]\"'".contains(&b[k]) {
                k += 1;
            }
        }
    }
    (k > start).then_some((start, k))
}

fn is_private_key(word: &str) -> bool {
    let last = word.rsplit('.').next().unwrap_or(word).to_ascii_lowercase();
    KEYS.contains(&last.as_str())
}

/// `text` with what names the phone or its owner replaced.
pub fn redact(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut i, mut copied) = (0, 0);
    while i < b.len() {
        if !(b[i].is_ascii_alphanumeric() && (i == 0 || !is_word(b[i - 1]))) {
            i += 1;
            continue;
        }
        if let Some(len) = mac_at(b, i) {
            out.push_str(&text[copied..i]);
            out.push_str(MAC);
            i += len;
            copied = i;
            continue;
        }
        let mut end = i;
        while end < b.len() && is_word(b[end]) {
            end += 1;
        }
        let word = &text[i..end];
        if word.len() == 15 && word.bytes().all(|c| c.is_ascii_digit()) {
            out.push_str(&text[copied..i]);
            out.push_str(REMOVED);
            copied = end;
        } else if is_private_key(word)
            && let Some((start, stop)) = value_after(b, end)
        {
            out.push_str(&text[copied..start]);
            out.push_str(REMOVED);
            copied = stop;
            i = stop;
            continue;
        }
        i = end;
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_command_line_loses_its_serial_numbers() {
        let line = "Kernel command line: console=null androidboot.serialno=R58N123ABCD androidboot.ap_serial=0x1A2B3C4D androidboot.em.did=ABCDEF0123 androidboot.em.model=SM-G781B";
        let out = redact(line);
        assert_eq!(
            out,
            "Kernel command line: console=null androidboot.serialno=[removed] androidboot.ap_serial=[removed] androidboot.em.did=[removed] androidboot.em.model=SM-G781B"
        );
    }

    #[test]
    fn properties_as_getprop_prints_them() {
        assert_eq!(redact("[ro.serialno]: [R58N123ABCD]\n[ro.product.model]: [SM-G780G]"), "[ro.serialno]: [[removed]]\n[ro.product.model]: [SM-G780G]");
    }

    #[test]
    fn mac_addresses_anywhere() {
        assert_eq!(redact("wlan0: addr 3C:5A:B4:01:02:0f up"), "wlan0: addr xx:xx:xx:xx:xx:xx up");
        assert_eq!(redact("bt=aa-bb-cc-dd-ee-ff."), "bt=xx:xx:xx:xx:xx:xx.");
        assert_eq!(redact("not 3C:5A:B4:01:02:0f:11 a mac"), "not 3C:5A:B4:01:02:0f:11 a mac", "seven pairs are something else");
    }

    #[test]
    fn network_names_and_passwords() {
        assert_eq!(redact("Trying to associate with SSID 'Home Wifi'"), "Trying to associate with SSID '[removed]'", "quoted, no separator");
        assert_eq!(redact("serial 0x1234"), "serial 0x1234", "unquoted, no separator: not taken for a value");
        assert_eq!(redact("ssid=\"Home Wifi\" key_mgmt=WPA-PSK psk=\"hunter22\""), "ssid=\"[removed]\" key_mgmt=WPA-PSK psk=\"[removed]\"");
        assert_eq!(redact("bssid: 3c:5a:b4:01:02:03"), "bssid: [removed]");
    }

    #[test]
    fn an_imei_alone_but_not_longer_numbers_or_times() {
        assert_eq!(redact("imei 356789012345678 ok"), "imei [removed] ok");
        assert_eq!(redact("[ 1234.567890] block 3567890123456789"), "[ 1234.567890] block 3567890123456789");
    }

    #[test]
    fn keys_that_only_end_alike_are_left() {
        let line = "androidboot.serialconsole=1 sec_debug.dump_sink=0x0 mount_point=/cache";
        assert_eq!(redact(line), line);
    }

    #[test]
    fn text_outside_ascii_passes_through() {
        assert_eq!(redact("güç: serial=ÄBC1 ok"), "güç: serial=[removed] ok");
    }
}
