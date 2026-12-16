//! A second system beside the one installed: its root in a fixed area of
//! the data partition, and the boot sets of both, the kernel and ramdisk
//! the bootloader starts, kept in a store area of their own. Switching
//! writes one or the other into the boot and init_boot partitions of the
//! slot that starts next; nothing else of the phone changes.

use std::collections::HashMap;

pub mod boot;
pub mod install;
pub mod package;
pub mod state;
pub mod store;
pub mod switch;

pub use state::{State, Who};
pub use switch::Held;

/// What the pages show of the systems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    /// The system installed in the phone's own partitions, as it names
    /// itself.
    pub installed: Named,
    pub other: Option<Other>,
    /// The other system's boot set is in the boot partitions, so it is the
    /// one that starts.
    pub other_starts: bool,
    /// The installed system's kernel side has changed since the other
    /// system was installed: its vendor_boot or its dtbo, which the other
    /// system starts with too.
    pub changed: bool,
    /// What the boot partitions hold, set against what is kept of them.
    pub held: Held,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Other {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The bytes its root takes in the data partition.
    pub size: u64,
}

/// What the installed system calls itself, by its properties: HyperOS by
/// the major version Xiaomi gives it, any other by its Android version;
/// with the build it is, where it says. A system built by others that
/// carries Xiaomi's properties for Xiaomi's apps is one of the others.
pub fn installed_name(props: &HashMap<String, String>, version_prop: &str) -> Named {
    let makers = skyward_config::makers_version(version_prop, |name| props.get(name).cloned());
    let name = match (props.get("ro.mi.os.version.code").filter(|_| makers.is_some()), props.get("ro.build.version.release")) {
        (Some(code), _) => format!("HyperOS {code}"),
        (None, Some(release)) => format!("Android {release}"),
        (None, None) => "Android".into(),
    };
    let version = makers.or_else(|| props.get("ro.build.display.id").cloned());
    Named { name, version }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn the_installed_system_is_named_as_it_names_itself() {
        let hyper = props(&[("ro.mi.os.version.code", "3"), ("ro.build.version.release", "16"), ("ro.mi.os.version.incremental", "OS3.0.308.0.WMACNXM")]);
        assert_eq!(installed_name(&hyper, "ro.mi.os.version.incremental"), Named { name: "HyperOS 3".into(), version: Some("OS3.0.308.0.WMACNXM".into()) });
        let carrying = props(&[
            ("ro.mi.os.version.code", "3"),
            ("ro.mi.os.version.incremental", "OS3.0.304.0.WOKMIXM"),
            ("ro.build.version.incremental", "1796964177"),
            ("ro.build.version.release", "16"),
            ("ro.build.display.id", "BP4A.251205.006"),
        ]);
        assert_eq!(installed_name(&carrying, "ro.mi.os.version.incremental"), Named { name: "Android 16".into(), version: Some("BP4A.251205.006".into()) });
        let custom = props(&[("ro.build.version.release", "16"), ("ro.build.display.id", "lineage_ishtar-userdebug 16 BP2A")]);
        assert_eq!(
            installed_name(&custom, "ro.mi.os.version.incremental"),
            Named { name: "Android 16".into(), version: Some("lineage_ishtar-userdebug 16 BP2A".into()) }
        );
    }
}
