use anyhow::{anyhow, bail, Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub mod modprobe;

/// Where a module source's files are in the recovery: the vendor_boot
/// ramdisk's modules under /lib/modules, the vendor_dlkm and vendor
/// partitions where they are mounted, and the kernel's own modules in
/// system_dlkm, which it also keeps in one folder.
///
/// A system_dlkm keeps its modules either under flatten/, as the phones
/// this was written for do, or straight in lib/, as the OnePlus Pad 2 Pro
/// does; whichever the partition has is taken.
pub fn source_dir(source: &str) -> Result<PathBuf> {
    Ok(match source {
        "vendor_boot" => PathBuf::from("/lib/modules"),
        "vendor_dlkm" => PathBuf::from("/vendor_dlkm/lib/modules"),
        "vendor" => PathBuf::from("/vendor/lib/modules"),
        "system_dlkm" => {
            let flat = Path::new("/system_dlkm/flatten/lib/modules");
            if flat.is_dir() { flat.to_path_buf() } else { PathBuf::from("/system_dlkm/lib/modules") }
        }
        _ => bail!("unknown module source {source:?}"),
    })
}

/// Load `names` (module names without `.ko`) with their dependencies. Each
/// comes from the first of `dirs` that holds it, and its dependencies from
/// that directory's modules.dep; a module the kernel already has counts as
/// loaded. Returns the files loaded, dependencies first.
///
/// A dependency is looked for in every one of `dirs`, not only in the one
/// its module came from: a vendor driver asks for a kernel module the vendor
/// partition does not hold, as the OnePlus Pad 2 Pro's WLAN driver asks for
/// rfkill, which lives in system_dlkm while the driver lives in vendor_dlkm.
pub fn load(dirs: &[PathBuf], names: &[String]) -> Result<Vec<PathBuf>> {
    let mut loaded = Vec::new();
    for name in names {
        let file = format!("{name}.ko");
        let dir = dirs
            .iter()
            .find(|d| d.join(&file).is_file())
            .ok_or_else(|| anyhow!("{file} is in none of {dirs:?}"))?;
        let graph = parse_dep(dir)?;
        for m in graph.load_order(std::slice::from_ref(&file)) {
            let path = graph
                .resolve_path(&m)
                .or_else(|| dirs.iter().find_map(|d| ModuleGraph::at(d).resolve_path(&m)))
                .ok_or_else(|| anyhow!("{m} is listed in {}/modules.dep but missing", dir.display()))?;
            insmod(&path, "")?;
            loaded.push(path);
        }
    }
    Ok(loaded)
}

/// A `modules.dep` graph: each module file mapped to the module files it
/// depends on. Keys and values are reduced to bare file names so the graph is
/// independent of where the modules were sourced from (GKI devices keep them
/// in several places: vendor_boot ramdisk, vendor_dlkm, vendor).
#[derive(Debug, Default)]
pub struct ModuleGraph {
    pub base: PathBuf,
    pub deps: BTreeMap<String, Vec<String>>,
}

pub fn parse_dep(base: impl AsRef<Path>) -> Result<ModuleGraph> {
    let base = base.as_ref().to_path_buf();
    let dep_path = base.join("modules.dep");
    let text = fs::read_to_string(&dep_path)
        .with_context(|| format!("read {}", dep_path.display()))?;
    let mut deps = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once(':') else {
            continue;
        };
        let name = basename(lhs.trim());
        let ds = rhs.split_whitespace().map(basename).collect();
        deps.insert(name, ds);
    }
    Ok(ModuleGraph { base, deps })
}

fn basename(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string())
}

impl ModuleGraph {
    /// A graph that resolves its modules in `dir` alone, for looking up one
    /// a module of another source asks for.
    fn at(dir: &Path) -> Self {
        ModuleGraph { base: dir.to_path_buf(), deps: BTreeMap::new() }
    }

    /// Topologically ordered load list. With an empty `requested`, every module
    /// in the graph is scheduled; otherwise only the requested modules and
    /// their transitive dependencies, dependencies first.
    pub fn load_order(&self, requested: &[String]) -> Vec<String> {
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        let list: Vec<String> = if requested.is_empty() {
            self.deps.keys().cloned().collect()
        } else {
            requested.to_vec()
        };
        for m in list {
            self.visit(&m, &mut seen, &mut order);
        }
        order
    }

    fn visit(&self, m: &str, seen: &mut BTreeSet<String>, order: &mut Vec<String>) {
        if !seen.insert(m.to_string()) {
            return;
        }
        if let Some(ds) = self.deps.get(m) {
            for d in ds {
                self.visit(d, seen, order);
            }
        }
        order.push(m.to_string());
    }

    pub fn resolve_path(&self, module: &str) -> Option<PathBuf> {
        let direct = self.base.join(module);
        if direct.exists() {
            return Some(direct);
        }
        find_file(&self.base, module)
    }
}

/// Whether the module `name`, which the kernel has loaded, is serving a
/// device: one of the drivers it registered has a device bound to it. A
/// module that is not is free to be taken out and put back, so that it
/// binds after the modules it registers with; one that is serving a device
/// is left alone, because taking it out stops that device.
pub fn in_use(name: &str) -> bool {
    in_use_in(Path::new("/sys/bus"), name)
}

fn in_use_in(buses: &Path, name: &str) -> bool {
    let Ok(buses) = fs::read_dir(buses) else {
        return false;
    };
    for bus in buses.flatten() {
        let Ok(drivers) = fs::read_dir(bus.path().join("drivers")) else {
            continue;
        };
        for driver in drivers.flatten() {
            let Ok(module) = fs::read_link(driver.path().join("module")) else {
                continue;
            };
            if module.file_name().and_then(|n| n.to_str()) != Some(name) {
                continue;
            }
            if serving(&driver.path()) {
                return true;
            }
        }
    }
    false
}

/// Whether a driver directory holds a bound device: the device's name is a
/// symbol among the files the driver's own interface keeps there.
fn serving(driver: &Path) -> bool {
    let Ok(entries) = fs::read_dir(driver) else {
        return false;
    };
    entries.flatten().any(|entry| {
        !matches!(
            entry.file_name().to_str(),
            Some("module" | "bind" | "unbind" | "uevent" | "new_id" | "remove_id")
        ) && entry.path().is_symlink()
    })
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let rd = fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().map(|s| s == name).unwrap_or(false) {
            return Some(p);
        }
    }
    None
}

/// Hand the open module `file` to the kernel with the settings `params`.
#[cfg(target_os = "android")]
fn finit_module(file: &fs::File, params: &str) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let params = std::ffi::CString::new(params).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let rc = unsafe { libc::syscall(libc::SYS_finit_module, file.as_raw_fd(), params.as_ptr(), 0 as libc::c_int) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn finit_module(_file: &fs::File, _params: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "modules are loaded only on the phone"))
}

pub fn insmod(path: impl AsRef<Path>, params: &str) -> Result<()> {
    let path = path.as_ref();
    let f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    match finit_module(&f, params) {
        Ok(()) => Ok(()),
        // Already loaded is success for our purposes.
        Err(e) if e.raw_os_error() == Some(libc::EEXIST) => Ok(()),
        Err(e) => Err(e).with_context(|| format!("finit_module {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_dependencies_first() {
        let mut deps = BTreeMap::new();
        deps.insert("a.ko".to_string(), vec!["b.ko".to_string()]);
        deps.insert("b.ko".to_string(), vec!["c.ko".to_string()]);
        deps.insert("c.ko".to_string(), vec![]);
        let g = ModuleGraph { base: PathBuf::new(), deps };
        let order = g.load_order(&["a.ko".to_string()]);
        assert_eq!(order, vec!["c.ko", "b.ko", "a.ko"]);
    }

    #[test]
    fn strips_paths_to_basenames() {
        assert_eq!(basename("kernel/drivers/foo/bar.ko"), "bar.ko");
    }

    #[test]
    fn a_module_serving_a_device_is_in_use() {
        let root = std::env::temp_dir().join(format!("skyward-modules-in-use-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let driver = root.join("spi/drivers/gtx8_spi");
        fs::create_dir_all(&driver).unwrap();
        std::os::unix::fs::symlink("../../../../module/goodix_core", driver.join("module")).unwrap();
        assert!(!in_use_in(&root, "goodix_core"), "no device bound yet");
        std::os::unix::fs::symlink("../../../../devices/spi0.0", driver.join("spi0.0")).unwrap();
        assert!(in_use_in(&root, "goodix_core"), "the driver serves a device");
        assert!(!in_use_in(&root, "xiaomi_touch"), "another module is not this one");
        fs::remove_dir_all(&root).unwrap();
    }
}
