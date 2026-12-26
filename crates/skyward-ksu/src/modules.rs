//! KernelSU module discovery, toggle (disable/enable), bootloop rescue, and deletion.

use anyhow::{bail, ensure, Context, Result};
use std::fs::{self, File};
use std::path::Path;

pub const MODULES_DIR: &str = "/data/adb/modules";
pub const MODULES_UPDATE_DIR: &str = "/data/adb/modules_update";
pub const METAMODULE_LINK: &str = "/data/adb/metamodule";
pub const MODULES_IMG: &str = "/data/adb/ksu/modules.img";

const DISABLE_FILE: &str = "disable";
const REMOVE_FILE: &str = "remove";
const PROP_FILE: &str = "module.prop";

/// Metadata and flags of one installed KernelSU module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KsuModule {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub enabled: bool,
    pub pending_remove: bool,
    pub pending_update: bool,
}

/// Parse `module.prop` text using `dir_name` as fallback for `id` and `name`.
pub fn parse_module_prop(dir_name: &str, content: &str) -> KsuModule {
    let mut id = String::new();
    let mut name = String::new();
    let mut version = String::new();
    let mut author = String::new();
    let mut description = String::new();

    for raw in content.lines() {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let val = v.trim().to_string();
        match k.trim() {
            "id" => id = val,
            "name" => name = val,
            "version" => version = val,
            "author" => author = val,
            "description" => description = val,
            _ => {}
        }
    }

    if id.is_empty() {
        id = dir_name.to_string();
    }
    if name.is_empty() {
        name = dir_name.to_string();
    }

    KsuModule {
        id,
        name,
        version,
        author,
        description,
        enabled: true,
        pending_remove: false,
        pending_update: false,
    }
}

fn validate_id(id: &str) -> Result<()> {
    ensure!(!id.is_empty(), "module id is empty");
    ensure!(id != "." && id != "..", "invalid module id '{id}'");
    ensure!(
        !id.contains('/') && !id.contains('\\') && !id.contains('\0'),
        "invalid characters in module id '{id}'"
    );
    Ok(())
}

/// List all KernelSU modules in `modules_dir`, sorted case-insensitively by name then id.
pub fn list_modules(modules_dir: &Path, update_dir: &Path) -> Result<Vec<KsuModule>> {
    if !modules_dir.exists() {
        return Ok(Vec::new());
    }
    let mut modules = Vec::new();
    for entry in fs::read_dir(modules_dir).with_context(|| format!("read {}", modules_dir.display()))? {
        let entry = entry.with_context(|| format!("read entry in {}", modules_dir.display()))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        if dir_name.starts_with('.') {
            continue;
        }
        let prop_path = path.join(PROP_FILE);
        let prop_text = fs::read_to_string(&prop_path).unwrap_or_default();
        let mut module = parse_module_prop(&dir_name, &prop_text);
        module.id = dir_name.clone();
        module.enabled = !path.join(DISABLE_FILE).exists();
        module.pending_remove = path.join(REMOVE_FILE).exists();
        module.pending_update = update_dir.join(&dir_name).is_dir();
        modules.push(module);
    }
    modules.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(modules)
}

/// Enable (`enabled = true`) or disable (`enabled = false`) module `id` via its `disable` marker file.
pub fn set_enabled(modules_dir: &Path, id: &str, enabled: bool) -> Result<()> {
    validate_id(id)?;
    let module_dir = modules_dir.join(id);
    if !module_dir.is_dir() {
        bail!("module '{id}' does not exist");
    }
    let disable_file = module_dir.join(DISABLE_FILE);
    if enabled {
        match fs::remove_file(&disable_file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("remove {}", disable_file.display())),
        }
    } else if !disable_file.exists() {
        File::create(&disable_file).with_context(|| format!("create {}", disable_file.display()))?;
    }
    Ok(())
}

/// Disable all currently enabled modules in `modules_dir` and return how many were newly disabled.
pub fn disable_all(modules_dir: &Path) -> Result<usize> {
    if !modules_dir.exists() {
        return Ok(0);
    }
    let mut count = 0;
    for entry in fs::read_dir(modules_dir).with_context(|| format!("read {}", modules_dir.display()))? {
        let entry = entry.with_context(|| format!("read entry in {}", modules_dir.display()))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let disable_file = path.join(DISABLE_FILE);
        if !disable_file.exists() {
            File::create(&disable_file).with_context(|| format!("create {}", disable_file.display()))?;
            count += 1;
        }
    }
    Ok(count)
}

/// Immediately delete module `id` (and any staged update directory / matching metamodule symlink).
pub fn delete_module(modules_dir: &Path, update_dir: &Path, metamodule_link: &Path, id: &str) -> Result<()> {
    validate_id(id)?;
    let module_dir = modules_dir.join(id);
    if module_dir.exists() {
        fs::remove_dir_all(&module_dir).with_context(|| format!("remove {}", module_dir.display()))?;
    }
    let staged_dir = update_dir.join(id);
    if staged_dir.exists() {
        fs::remove_dir_all(&staged_dir).with_context(|| format!("remove {}", staged_dir.display()))?;
    }
    if let Ok(target) = fs::read_link(metamodule_link)
        && target.file_name().and_then(|n| n.to_str()) == Some(id)
    {
        fs::remove_file(metamodule_link).with_context(|| format!("remove {}", metamodule_link.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn lists_toggles_disables_all_and_deletes_modules() {
        let root = tempdir().unwrap();
        let mods = root.path().join("modules");
        let updates = root.path().join("modules_update");
        let meta = root.path().join("metamodule");
        fs::create_dir_all(mods.join("zygisk_next")).unwrap();
        fs::create_dir_all(mods.join("alpha_mod")).unwrap();
        fs::create_dir_all(mods.join(".hidden")).unwrap();
        fs::create_dir_all(updates.join("zygisk_next")).unwrap();

        fs::write(
            mods.join("zygisk_next/module.prop"),
            "id=zygisk_next\nname=Zygisk Next\nversion=v1.2.0\nauthor=Dr-TSNG\ndescription=Standalone Zygisk\r\n",
        )
        .unwrap();
        fs::write(mods.join("alpha_mod/module.prop"), "id=alpha_mod\nname=Alpha Mod\nversion=1.0\n").unwrap();
        fs::write(mods.join("alpha_mod/disable"), b"").unwrap();
        fs::write(mods.join("alpha_mod/remove"), b"").unwrap();

        let listed = list_modules(&mods, &updates).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, "alpha_mod");
        assert!(!listed[0].enabled);
        assert!(listed[0].pending_remove);
        assert!(!listed[0].pending_update);
        assert_eq!(listed[1].id, "zygisk_next");
        assert!(listed[1].enabled);
        assert!(!listed[1].pending_remove);
        assert!(listed[1].pending_update);
        assert_eq!(listed[1].description, "Standalone Zygisk");

        set_enabled(&mods, "alpha_mod", true).unwrap();
        assert!(list_modules(&mods, &updates).unwrap()[0].enabled);

        assert_eq!(disable_all(&mods).unwrap(), 2);
        assert_eq!(disable_all(&mods).unwrap(), 0);
        assert!(list_modules(&mods, &updates).unwrap().iter().all(|m| !m.enabled));

        assert!(set_enabled(&mods, "../evil", true).is_err());
        assert!(delete_module(&mods, &updates, &meta, "foo/bar").is_err());

        delete_module(&mods, &updates, &meta, "zygisk_next").unwrap();
        assert!(!mods.join("zygisk_next").exists());
        assert!(!updates.join("zygisk_next").exists());
        assert_eq!(list_modules(&mods, &updates).unwrap().len(), 1);
    }
}
