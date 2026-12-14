//! Policy for the madrid test image. No binder or device I/O here.
pub const PARTS: [bool; 5] = [true, true, false, false, false];
pub const BOOT: [&str; 6] = ["boot", "init_boot", "vendor_boot", "dtbo", "vbmeta", "vbmeta_system"];
const LOGICAL: [&str; 9] = [
    "mi_ext",
    "mi_product",
    "odm",
    "product",
    "system",
    "system_dlkm",
    "system_ext",
    "vendor",
    "vendor_dlkm",
];

pub fn check_request(device: &str, booted: &str, parts: [bool; 5], verify: bool) -> Result<(), &'static str> {
    if device != "madrid" || booted != "_b" {
        return Err("slot A export requires madrid running from B");
    }
    if parts != PARTS || !verify {
        return Err("slot A export requires boot, system and verification only");
    }
    Ok(())
}

pub fn check_layout(sizes: &[(String, u64)]) -> Result<(), &'static str> {
    if sizes.len() != LOGICAL.len()
        || LOGICAL.iter().any(|name| {
            !sizes
                .iter()
                .any(|(part, size)| part == name && *size > 0 && size.is_multiple_of(512))
        })
    {
        return Err("incomplete or unexpected madrid slot A layout");
    }
    Ok(())
}

pub fn can_return(booted: &str, target: &str, a_bootable: bool, a_successful: bool) -> bool {
    booted == "_b" && target == "_a" && a_bootable && a_successful
}

pub fn system_ready(active: &str, a_bootable: bool) -> bool {
    active == "_a" && a_bootable
}

pub fn restore_allowed(device: &str, source: &str, running: &str) -> bool {
    device != "madrid" || source == running
}

/// The experimental ramdisk carries only the Global 5 4K drivers.
/// Never substitute an installed slot or try to force an ABI match.
pub fn local_touch(device: &str, slot: &str) -> bool {
    device == "madrid" && slot == "_b"
}

pub fn compatible_touch(page: i64, release: &str) -> bool {
    page == 4096 && release.trim().starts_with("6.18.21-android17-5-") && release.trim().ends_with("-4k")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_madrid_b_uses_its_own_touch_files() {
        assert!(local_touch("madrid", "_b"));
        assert!(!local_touch("madrid", "_a"));
        assert!(!local_touch("madrid", ""));
        assert!(!local_touch("other", "_b"));
    }

    #[test]
    fn matching_4k_kernel_only() {
        let release = "6.18.21-android17-5-g73d8f0bd19e0-ab16191870-4k\n";
        assert!(compatible_touch(4096, release));
        assert!(!compatible_touch(16384, release));
        assert!(!compatible_touch(4096, "6.18.21-android17-5-new-16k"));
        assert!(!compatible_touch(4096, "6.18.21-android17-50-other-4k"));
        assert!(!compatible_touch(4096, ""));
    }

    #[test]
    fn only_a_verified_system_export_from_b() {
        assert!(check_request("madrid", "_b", PARTS, true).is_ok());
        for (device, slot, verify) in [
            ("madrid", "_a", true),
            ("other", "_b", true),
            ("madrid", "", true),
            ("madrid", "_b", false),
        ] {
            assert!(check_request(device, slot, PARTS, verify).is_err());
        }
        for i in 0..5 {
            let mut altered = PARTS;
            altered[i] = !altered[i];
            assert!(check_request("madrid", "_b", altered, true).is_err());
        }
    }

    #[test]
    fn no_partial_or_ambiguous_source() {
        let good: Vec<_> = LOGICAL.iter().map(|n| (n.to_string(), 4096)).collect();
        assert!(check_layout(&good).is_ok());
        assert!(check_layout(&[]).is_err());
        assert!(check_layout(&good[1..]).is_err());
        for bad in [("system", 512), ("../escape", 512), ("mi_ext", 0), ("mi_ext", 1)] {
            let mut copy = good.clone();
            copy[0] = (bad.0.into(), bad.1);
            assert!(check_layout(&copy).is_err());
        }
    }

    #[test]
    fn return_requires_known_good_a() {
        assert!(can_return("_b", "_a", true, true));
        assert!(!can_return("_b", "_a", false, true));
        assert!(!can_return("_b", "_a", true, false));
        assert!(!can_return("_b", "_b", true, true));
        assert!(!can_return("_a", "_b", true, true));
    }

    #[test]
    fn only_a_confirmed_a_can_start_android() {
        assert!(system_ready("_a", true));
        assert!(!system_ready("_a", false));
        assert!(!system_ready("_b", true));
        assert!(!system_ready("", true));
    }

    #[test]
    fn do_not_restore_over_the_other_slot() {
        assert!(restore_allowed("madrid", "_a", "_a"));
        assert!(!restore_allowed("madrid", "_a", "_b"));
        assert!(!restore_allowed("madrid", "", "_b"));
        assert!(restore_allowed("other", "_a", "_b"));
    }
}
