//! The root tools an image carries: read from the manifest that names
//! them, downloaded from their projects' releases and checked, and put in
//! the folder the image is packed from.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use skyward_bootimg::Ramdisk;
use skyward_config::ramdisk as paths;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

/// The files of a tool as its folder holds them: its first program, its
/// module for the image's family of kernel, and what the page says of it.
pub const INIT: &str = "init";
pub const MODULE: &str = "kernelsu.ko";
pub const ABOUT: &str = "tool.toml";

/// The licence all the tools are under, as the image names it.
const LICENCE: &str = "GPL-3.0.txt";

/// The most a file of a tool's is read to: several times what any is.
const MOST: u64 = 16 << 20;

/// One file of a release, and the SHA-256 it has to have.
#[derive(Debug, Clone, Deserialize)]
pub struct File {
    pub url: String,
    pub sha256: String,
}

/// A tool, as the manifest names it.
#[derive(Debug, Clone, Deserialize)]
pub struct Tool {
    /// The name of its folder in the image.
    pub id: String,
    pub name: String,
    pub version: String,
    /// Where its source is, which goes into the image with it.
    pub source: String,
    pub init: File,
    /// Its module for each family of kernel, by the family's name.
    #[serde(default)]
    pub modules: BTreeMap<String, File>,
}

/// What the page says of a tool, kept in its folder.
#[derive(Serialize)]
struct About<'a> {
    name: &'a str,
    version: &'a str,
    source: &'a str,
    /// The family of kernel the module beside it is for.
    kmi: &'a str,
}

/// The tools a manifest names, each under a folder name of its own.
pub fn manifest(text: &str) -> Result<Vec<Tool>> {
    #[derive(Deserialize)]
    struct Manifest {
        #[serde(default, rename = "tool")]
        tools: Vec<Tool>,
    }
    let tools = toml::from_str::<Manifest>(text).context("read the manifest")?.tools;
    for (i, tool) in tools.iter().enumerate() {
        let plain = !tool.id.is_empty() && tool.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        ensure!(plain, "{:?} is no name for a tool's folder: small letters, digits and hyphens make one", tool.id);
        ensure!(!tools[..i].iter().any(|t| t.id == tool.id), "the manifest names {} twice", tool.id);
    }
    Ok(tools)
}

/// That `data`, which `what` names, has the SHA-256 `sha256`.
pub fn check(what: &str, data: &[u8], sha256: &str) -> Result<()> {
    let sum = hex::encode(Sha256::digest(data));
    ensure!(sum == sha256.to_ascii_lowercase(), "{what} has the SHA-256 {sum}, where the manifest names {sha256}");
    Ok(())
}

fn download(file: &File) -> Result<Vec<u8>> {
    let mut response = ureq::get(&file.url).call().with_context(|| format!("ask for {}", file.url))?;
    let mut data = Vec::new();
    response.body_mut().as_reader().take(MOST + 1).read_to_end(&mut data).with_context(|| format!("read {}", file.url))?;
    ensure!(data.len() as u64 <= MOST, "{} is more than {MOST} bytes", file.url);
    check(&file.url, &data, &file.sha256)?;
    Ok(data)
}

/// Download each tool of `manifest` that has a module for the kernel
/// family `kmi` into a folder of its own under `out`, every file checked
/// against the sum the manifest names.
pub fn fetch(manifest_text: &str, kmi: &str, out: &Path) -> Result<()> {
    let mut taken = 0;
    for tool in manifest(manifest_text)? {
        let Some(module) = tool.modules.get(kmi) else {
            println!("{} {} has no module for {kmi}, and is left out", tool.name, tool.version);
            continue;
        };
        let folder = out.join(&tool.id);
        std::fs::create_dir_all(&folder).with_context(|| format!("make {}", folder.display()))?;
        let write = |name: &str, data: &[u8]| std::fs::write(folder.join(name), data).with_context(|| format!("write {}", folder.join(name).display()));
        write(INIT, &download(&tool.init)?)?;
        write(MODULE, &download(module)?)?;
        let about = About { name: &tool.name, version: &tool.version, source: &tool.source, kmi };
        write(ABOUT, toml::to_string(&about).context("write what the page says of the tool")?.as_bytes())?;
        println!("took {} {} for {kmi} into {}", tool.name, tool.version, folder.display());
        taken += 1;
    }
    ensure!(taken > 0, "the manifest names no tool with a module for {kmi}");
    Ok(())
}

/// The first program and the module of the tool in `folder`.
pub fn files(folder: &Path) -> Result<(Vec<u8>, Vec<u8>)> {
    let read = |name: &str| std::fs::read(folder.join(name)).with_context(|| format!("read {}", folder.join(name).display()));
    Ok((read(INIT)?, read(MODULE)?))
}

/// Put the tools under `folder`, as [`fetch`] left them, into the ramdisk
/// with `licence` beside them. They are for the image's device only where
/// their modules are for the family of kernel `kmi`, which the device
/// names: a module for another would go in and load on no kernel there.
pub fn add(rd: &mut Ramdisk, folder: &Path, licence: &Path, kmi: &str) -> Result<()> {
    let mut tools: Vec<_> = std::fs::read_dir(folder)
        .with_context(|| format!("read {}", folder.display()))?
        .collect::<std::io::Result<Vec<_>>>()
        .with_context(|| format!("read {}", folder.display()))?
        .into_iter()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    tools.sort();
    if tools.is_empty() {
        bail!("{} holds no tool", folder.display());
    }
    let mut files = Vec::new();
    for tool in tools {
        let id = tool.file_name().and_then(|n| n.to_str()).with_context(|| format!("{} has no plain name", tool.display()))?;
        for name in [INIT, MODULE, ABOUT] {
            let data = std::fs::read(tool.join(name)).with_context(|| format!("read {}", tool.join(name).display()))?;
            if name == ABOUT {
                let about = skyward_config::RootTool::parse(std::str::from_utf8(&data).with_context(|| format!("{} is not text", tool.join(name).display()))?)?;
                ensure!(about.kmi == kmi, "{} was taken for kernels of {}, and the device's is of {kmi}", tool.display(), about.kmi);
            }
            files.push((format!("{}/{id}/{name}", paths::ROOT), data));
        }
    }
    files.push((format!("{}/{LICENCE}", paths::ROOT), std::fs::read(licence).with_context(|| format!("read {}", licence.display()))?));
    for (name, data) in files {
        rd.add(&name, 0o644, data)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_names_each_tools_files() {
        let tools = manifest(include_str!("../../../resources/root.toml")).unwrap();
        assert_eq!(tools.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["kernelsu", "kernelsu-next", "sukisu"]);
        for tool in &tools {
            let module = tool.modules.get("android14-6.1").expect("a module for the K80's kernel family");
            assert!(module.url.starts_with(&format!("{}/releases/download/{}/", tool.source, tool.version)), "{} comes from the release it names", module.url);
            for file in [&tool.init, module] {
                assert!(file.url.starts_with("https://github.com/") && file.url.contains("/releases/download/"), "{} is a project's release", file.url);
                assert!(file.sha256.len() == 64 && file.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            }
        }
    }

    #[test]
    fn a_manifest_that_names_a_tool_twice_or_a_folder_out_of_place_is_refused() {
        let tool = |id: &str| format!("[[tool]]\nid = \"{id}\"\nname = \"x\"\nversion = \"v1\"\nsource = \"s\"\ninit = {{ url = \"u\", sha256 = \"00\" }}\n");
        assert!(manifest(&tool("a")).is_ok());
        assert!(manifest(&format!("{}{}", tool("a"), tool("a"))).is_err());
        assert!(manifest(&tool("../a")).is_err());
        assert!(manifest(&tool("")).is_err());
    }

    #[test]
    fn tools_taken_for_another_family_of_kernel_do_not_go_into_an_image() {
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("kernelsu");
        std::fs::create_dir(&tool).unwrap();
        for (name, data) in [(INIT, "i"), (MODULE, "m"), (ABOUT, "name = \"KernelSU\"\nversion = \"v1\"\nsource = \"s\"\nkmi = \"android14-6.1\"\n")] {
            std::fs::write(tool.join(name), data).unwrap();
        }
        let licence = dir.path().join("licence");
        std::fs::write(&licence, "text").unwrap();
        let mut rd = Ramdisk { entries: Vec::new() };
        assert!(add(&mut rd, dir.path(), &licence, "android16-6.12").is_err());
        assert!(rd.entries.is_empty(), "nothing of them goes in");
        add(&mut rd, dir.path(), &licence, "android14-6.1").unwrap();
        assert!(rd.find("skyward/root/kernelsu/kernelsu.ko").is_some());
    }

    #[test]
    fn a_file_with_another_sum_is_refused() {
        let right = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";
        assert!(check("x", b"x", right).is_ok());
        let wrong = "0".repeat(64);
        let refused = check("x", b"x", &wrong).unwrap_err().to_string();
        assert!(refused.contains(right) && refused.contains(&wrong), "{refused}");
    }
}
