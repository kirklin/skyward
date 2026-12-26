//! The libraries a program asks its loader for by name as it starts, and
//! where the loader finds each when the program may name it no folders.
//! The kernel has the loader take none from whoever starts a program that
//! starts with more than they have: one whose file carries capabilities of
//! its own, run as another account than root.

use anyhow::{Context, Result};
use object::elf::{DT_NEEDED, DT_RUNPATH};
use object::read::elf::ElfFile64;
use object::Endianness;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

/// The folders Android's loader looks in when nothing names it others, in
/// the order it looks in them.
pub const OWN_FOLDERS: [&str; 3] = ["/system/lib64", "/odm/lib64", "/vendor/lib64"];

/// The name the loader answers to itself, whatever files there are.
const LOADER: &str = "ld-android.so";

/// What a file may write for the folder it is in and for the name of the
/// folders of libraries, in the folders it has the loader look in.
const ORIGIN: &str = "ORIGIN";
const LIBRARIES: (&str, &str) = ("LIB", "lib64");

/// What a file asks of the loader: the libraries it names, and the folders
/// it has the loader look in for them before the loader's own.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asks {
    libraries: Vec<String>,
    folders: Vec<String>,
}

/// What the program or the library at `file` asks of the loader.
fn asks(file: &Path) -> Result<Asks> {
    let data = std::fs::read(file).with_context(|| format!("read {}", file.display()))?;
    let read = || -> object::Result<Asks> {
        let table = ElfFile64::<Endianness>::parse(data.as_slice())?.elf_dynamic_table()?;
        let mut asks = Asks::default();
        for entry in table.iter() {
            if entry.tag == DT_NEEDED {
                asks.libraries.push(String::from_utf8_lossy(table.string(entry)?).into_owned());
            } else if entry.tag == DT_RUNPATH {
                let folders = String::from_utf8_lossy(table.string(entry)?).into_owned();
                asks.folders.extend(folders.split(':').filter(|folder| !folder.is_empty()).map(str::to_string));
            }
        }
        Ok(asks)
    };
    read().with_context(|| format!("read what {} asks its loader for", file.display()))
}

/// `folder` as a file in `origin` names it: with the folder the file is in
/// and the name of the folders of libraries written out.
fn named_from(folder: &str, origin: &Path) -> PathBuf {
    let mut folder = folder.to_string();
    for (name, value) in [(ORIGIN, origin.to_string_lossy().as_ref()), LIBRARIES] {
        folder = folder.replace(&format!("${{{name}}}"), value).replace(&format!("${name}"), value);
    }
    PathBuf::from(folder)
}

/// Where the libraries a program asks for are, of those the loader finds
/// in none of the folders it looks in.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Beyond {
    /// Those another folder has, each as the file in the first that has
    /// it.
    pub elsewhere: Vec<PathBuf>,
    /// The names of those no folder has.
    pub nowhere: Vec<String>,
}

/// The libraries `program` asks for, by itself and by each library it
/// loads, that a loader looking in the `loader` folders finds in none of
/// them, as the first of the `others` folders that has each gives it. The
/// loader looks first in the folders the file that asks names; a library
/// found among `others` asks as it will from `placed`, the one of the
/// loader's folders it is to be put in.
pub fn beyond(program: &Path, loader: &[PathBuf], others: &[PathBuf], placed: &Path) -> Result<Beyond> {
    let mut out = Beyond::default();
    let mut asked: HashSet<String> = HashSet::from([LOADER.to_string()]);
    let origin = program.parent().with_context(|| format!("{} is in no folder", program.display()))?;
    let mut loading = VecDeque::from([(program.to_path_buf(), origin.to_path_buf())]);
    let has = |folder: PathBuf, name: &str| Some(folder.join(name)).filter(|file| file.is_file());
    while let Some((file, origin)) = loading.pop_front() {
        let asks = asks(&file)?;
        for name in asks.libraries {
            if !asked.insert(name.clone()) {
                continue;
            }
            let named = asks.folders.iter().map(|folder| named_from(folder, &origin));
            if let Some(found) = named.chain(loader.iter().cloned()).find_map(|folder| has(folder, &name)) {
                let folder = found.parent().expect("a file in a folder").to_path_buf();
                loading.push_back((found, folder));
            } else if let Some(found) = others.iter().cloned().find_map(|folder| has(folder, &name)) {
                out.elsewhere.push(found.clone());
                loading.push_back((found, placed.to_path_buf()));
            } else {
                out.nowhere.push(name);
            }
        }
    }
    Ok(out)
}

/// Where one library a copied program asks for is taken from.
enum Taken {
    /// This file, copied beside the program.
    Copied(PathBuf),
    /// The loader's own folder, which has it.
    Own,
    /// Nowhere: no folder has it with all it asks for.
    Nowhere,
}

/// The libraries to copy beside `program` for it to run from a folder of
/// its own, as the files to copy. Each is taken from the first of
/// `folders` that has it with every library it asks for, in turn, to be
/// had; one no folder has so is left to `own`, the folder the loader looks
/// in by itself, where `own` has it. A library built against more than the
/// recovery carries is so passed over for the recovery's own. The folders
/// a file names for its loader are not looked in: the copies are all in
/// one folder.
pub fn taken(program: &Path, folders: &[PathBuf], own: &Path) -> Result<Vec<PathBuf>> {
    taken_for(&asks(program)?.libraries, folders, own).with_context(|| format!("{} asks for it", program.display()))
}

/// The libraries to copy for the libraries named to be opened from a
/// folder of their own, as a program opens them while it runs, by name:
/// the named ones where they are copied, and what they ask for, taken as
/// [`taken`] takes them.
pub fn taken_for(names: &[String], folders: &[PathBuf], own: &Path) -> Result<Vec<PathBuf>> {
    let mut taken = HashMap::new();
    let mut taking = HashSet::new();
    for name in names {
        if !take(name, folders, own, &mut taken, &mut taking)? {
            anyhow::bail!("no folder has {name} with all it asks for");
        }
    }
    // What was taken while a library that was then passed over was looked
    // at is copied only where the program comes to it otherwise.
    let mut out = Vec::new();
    let mut seen = HashSet::from([LOADER.to_string()]);
    let mut loading = VecDeque::from(names.to_vec());
    while let Some(name) = loading.pop_front() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Some(Taken::Copied(file)) = taken.get(&name) {
            loading.extend(asks(file)?.libraries);
            out.push(file.clone());
        }
    }
    Ok(out)
}

/// Whether the library `name` can be had, deciding where from as
/// [`taken`] says. A library asked for again while it is looked at, in a
/// loop of libraries that ask for each other, is taken to be had.
fn take(name: &str, folders: &[PathBuf], own: &Path, taken: &mut HashMap<String, Taken>, taking: &mut HashSet<String>) -> Result<bool> {
    if name == LOADER {
        return Ok(true);
    }
    if let Some(t) = taken.get(name) {
        return Ok(!matches!(t, Taken::Nowhere));
    }
    if !taking.insert(name.to_string()) {
        return Ok(true);
    }
    let mut found = Taken::Nowhere;
    for folder in folders {
        let file = folder.join(name);
        if !file.is_file() {
            continue;
        }
        let mut all = true;
        for asked in asks(&file)?.libraries {
            all &= take(&asked, folders, own, taken, taking)?;
        }
        if all {
            found = Taken::Copied(file);
            break;
        }
    }
    if matches!(found, Taken::Nowhere) && own.join(name).is_file() {
        found = Taken::Own;
    }
    taking.remove(name);
    let had = !matches!(found, Taken::Nowhere);
    taken.insert(name.to_string(), found);
    Ok(had)
}
