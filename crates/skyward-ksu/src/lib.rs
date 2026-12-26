//! KernelSU GKI LKM boot-image inspection/patching and module management.

pub mod kmi;
pub mod modules;
pub mod patch;

pub use kmi::{choose_partition, detect_kmi, parse_kmi};
pub use modules::{
    delete_module, disable_all, list_modules, parse_module_prop, set_enabled, KsuModule,
    METAMODULE_LINK, MODULES_DIR, MODULES_IMG, MODULES_UPDATE_DIR,
};
pub use patch::{
    find_backup, inspect_image, patch_lkm, save_backup, sha1_hex, unpatch_lkm, BootState,
    BACKUP_DIR, BACKUP_FILENAME, BACKUP_PREFIXES,
};
