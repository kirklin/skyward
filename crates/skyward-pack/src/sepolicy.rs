//! Make domains permissive in a compiled (kernel) SELinux policy, as a
//! recovery's `/sepolicy` holds it.
//!
//! Some stock recoveries load a policy in which the recovery's own domain
//! may not do what Skyward does, such as make a file in its own folder in
//! the ramdisk, and their kernels do not log the denials. Marking the domain
//! permissive leaves the rest of the policy as it is: SELinux still labels
//! and checks everything, and only refuses nothing the domain does.
//!
//! A kernel policy keeps the permissive domains in a bitmap near its start,
//! after its header and its policy capabilities, each domain by its type's
//! value. Only that bitmap changes; every other byte stays.

use anyhow::{bail, ensure, Context, Result};

const MAGIC: u32 = 0xf97c_ff8c;
/// The first policy version with a permissive map.
const PERMISSIVE_SINCE: u32 = 23;
/// The newest policy version this reads.
const NEWEST: u32 = 33;
/// The bits each node of a bitmap holds.
const NODE_BITS: u32 = 64;
/// A type's properties: a primary type, not an alias or an attribute.
const PRIMARY: u32 = 1;

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let bytes = b.get(at..at + 4).context("the policy ends early")?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

/// A bitmap as the policy writes it: its nodes, each the first bit it holds
/// and its 64 bits; and where it ends in the policy.
struct Ebitmap {
    highbit: u32,
    nodes: Vec<(u32, u64)>,
}

impl Ebitmap {
    fn read(b: &[u8], at: usize) -> Result<(Ebitmap, usize)> {
        let (size, highbit, count) = (u32_at(b, at)?, u32_at(b, at + 4)?, u32_at(b, at + 8)?);
        ensure!(size == NODE_BITS, "a bitmap of nodes of {size} bits");
        let mut nodes = Vec::with_capacity(count as usize);
        let mut o = at + 12;
        for _ in 0..count {
            let start = u32_at(b, o)?;
            let bits = u64::from_le_bytes(b.get(o + 4..o + 12).context("the policy ends early")?.try_into().expect("eight bytes"));
            ensure!(start % NODE_BITS == 0 && start < highbit, "a bitmap node at bit {start}");
            nodes.push((start, bits));
            o += 12;
        }
        Ok((Ebitmap { highbit, nodes }, o))
    }

    fn set(&mut self, bit: u32) {
        let start = bit / NODE_BITS * NODE_BITS;
        match self.nodes.binary_search_by_key(&start, |&(s, _)| s) {
            Ok(i) => self.nodes[i].1 |= 1 << (bit % NODE_BITS),
            Err(i) => self.nodes.insert(i, (start, 1 << (bit % NODE_BITS))),
        }
        self.highbit = self.highbit.max(start + NODE_BITS);
    }

    fn get(&self, bit: u32) -> bool {
        let start = bit / NODE_BITS * NODE_BITS;
        self.nodes.iter().any(|&(s, bits)| s == start && bits >> (bit % NODE_BITS) & 1 == 1)
    }

    fn write(&self, out: &mut Vec<u8>) {
        for v in [NODE_BITS, self.highbit, self.nodes.len() as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for &(start, bits) in &self.nodes {
            out.extend_from_slice(&start.to_le_bytes());
            out.extend_from_slice(&bits.to_le_bytes());
        }
    }
}

/// Where the permissive map starts in `b`, after the header and the policy
/// capabilities.
fn permissive_map_at(b: &[u8]) -> Result<usize> {
    ensure!(u32_at(b, 0)? == MAGIC, "not a kernel SELinux policy");
    let target_len = u32_at(b, 4)? as usize;
    ensure!(b.get(8..8 + target_len) == Some(b"SE Linux".as_slice()), "not a kernel SELinux policy");
    let o = 8 + target_len;
    let version = u32_at(b, o)?;
    ensure!((PERMISSIVE_SINCE..=NEWEST).contains(&version), "policy version {version}");
    // version, config, the number of symbol tables and of object contexts;
    // then the policy capabilities, a bitmap.
    let (_, after_caps) = Ebitmap::read(b, o + 16).context("read the policy capabilities")?;
    Ok(after_caps)
}

/// The value of the primary type `name`: its record in the policy's table of
/// types, its name's length, its value, its properties and its bounds, then
/// its name, found once, with the records after it read as records of the
/// same table.
fn type_value(b: &[u8], name: &str) -> Result<u32> {
    let n = name.as_bytes();
    let len = (n.len() as u32).to_le_bytes();
    let mut found = Vec::new();
    let last = b.len().checked_sub(16 + n.len()).context("the policy ends early")?;
    for at in 0..=last {
        if b[at..at + 4] == len && &b[at + 16..at + 16 + n.len()] == n && u32_at(b, at + 8)? == PRIMARY && u32_at(b, at + 12)? == 0 {
            found.push(at);
        }
    }
    let at = match found.as_slice() {
        [at] => *at,
        [] => bail!("the policy has no type {name}"),
        many => bail!("the policy names a type {name} at {} places", many.len()),
    };
    let value = u32_at(b, at + 4)?;
    // The records after it are types too: a name of a type's letters, its
    // properties those of a type or an attribute, its value a type's.
    let mut o = at;
    for _ in 0..8 {
        let (l, v, props) = (u32_at(b, o)? as usize, u32_at(b, o + 4)?, u32_at(b, o + 8)?);
        let word = b.get(o + 16..o + 16 + l).context("the policy ends early")?;
        ensure!(
            (1..256).contains(&l)
                && v > 0
                && v < 1 << 16
                && props <= 3
                && word.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(c)),
            "what follows the type {name} is not the policy's table of types"
        );
        o += 16 + l;
    }
    Ok(value)
}

/// `policy` with each of `domains` permissive, and nothing else changed.
pub fn permissive(policy: &[u8], domains: &[String]) -> Result<Vec<u8>> {
    let at = permissive_map_at(policy)?;
    let (mut map, end) = Ebitmap::read(policy, at).context("read the permissive map")?;
    for domain in domains {
        map.set(type_value(policy, domain).with_context(|| format!("find the domain {domain}"))?);
    }
    let mut out = Vec::with_capacity(policy.len() + 12 * domains.len());
    out.extend_from_slice(&policy[..at]);
    map.write(&mut out);
    out.extend_from_slice(&policy[end..]);
    Ok(out)
}

/// Whether `domain` is permissive in `policy`.
pub fn is_permissive(policy: &[u8], domain: &str) -> Result<bool> {
    let (map, _) = Ebitmap::read(policy, permissive_map_at(policy)?)?;
    Ok(map.get(type_value(policy, domain)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A policy written as the kernel's is laid out at its start: header,
    /// capabilities, an empty permissive map; then a table of types holding
    /// `types`, each primary.
    fn policy(types: &[(&str, u32)]) -> Vec<u8> {
        let mut b = Vec::new();
        let w = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
        w(&mut b, MAGIC);
        w(&mut b, 8);
        b.extend_from_slice(b"SE Linux");
        for v in [30, 0x8000_0001, 8, 7] {
            w(&mut b, v);
        }
        // Capabilities 0, 1, 2 and 5.
        for v in [64, 64, 1, 0] {
            w(&mut b, v);
        }
        b.extend_from_slice(&0x27u64.to_le_bytes());
        // No permissive domain.
        for v in [64, 0, 0] {
            w(&mut b, v);
        }
        b.extend_from_slice(b"symbol tables follow");
        for (name, value) in types {
            for v in [name.len() as u32, *value, PRIMARY, 0] {
                w(&mut b, v);
            }
            b.extend_from_slice(name.as_bytes());
        }
        b
    }

    fn types() -> Vec<(&'static str, u32)> {
        // Each type asked about has the seven records after it that are
        // read as the table's.
        let mut t = vec![("rootfs", 164), ("recovery", 765), ("sem_wifi_service", 766), ("sysfs_sdinfo", 767), ("su", 2510)];
        t.extend(["a", "b", "c", "d", "e", "f", "g"].into_iter().zip(768..));
        t
    }

    #[test]
    fn a_domain_made_permissive_is_the_only_change() {
        let stock = policy(&types());
        assert!(!is_permissive(&stock, "recovery").unwrap());
        let patched = permissive(&stock, &["recovery".to_string()]).unwrap();
        assert!(is_permissive(&patched, "recovery").unwrap());
        assert!(!is_permissive(&patched, "rootfs").unwrap());
        // One node of 12 bytes more, in the map; the rest the same.
        let at = permissive_map_at(&stock).unwrap();
        assert_eq!(patched.len(), stock.len() + 12);
        assert_eq!(&patched[..at], &stock[..at]);
        assert_eq!(&patched[at + 12 + 12..], &stock[at + 12..]);
        // Bit 765 is bit 61 of the node from 704; the map reaches to 768.
        let (map, _) = Ebitmap::read(&patched, at).unwrap();
        assert_eq!((map.highbit, map.nodes), (768, vec![(704, 1u64 << 61)]));
    }

    #[test]
    fn domains_in_one_node_and_in_others_are_all_kept() {
        let stock = policy(&types());
        let patched = permissive(&stock, &["recovery".to_string(), "sem_wifi_service".to_string(), "rootfs".to_string()]).unwrap();
        for t in ["recovery", "sem_wifi_service", "rootfs"] {
            assert!(is_permissive(&patched, t).unwrap(), "{t}");
        }
        assert!(!is_permissive(&patched, "sysfs_sdinfo").unwrap());
        let again = permissive(&patched, &["recovery".to_string()]).unwrap();
        assert_eq!(again, patched, "making it permissive twice changes nothing");
    }

    #[test]
    fn a_domain_the_policy_lacks_or_names_twice_is_refused() {
        let stock = policy(&types());
        assert!(format!("{:#}", permissive(&stock, &["nope".to_string()]).unwrap_err()).contains("no type nope"));
        // A second record of the name, at the very end of the policy.
        let mut twice = types();
        twice.push(("recovery", 999));
        let err = permissive(&policy(&twice), &["recovery".to_string()]).unwrap_err();
        assert!(format!("{err:#}").contains("at 2 places"), "{err:#}");
        assert!(permissive(b"not a policy at all, not at all", &[]).is_err());
    }

    /// The phone's own policy, where one is given: `SKYWARD_SEPOLICY_SAMPLE`
    /// names a stock recovery's /sepolicy.
    #[test]
    fn a_stock_policy_given_has_its_recovery_made_permissive() {
        let Ok(path) = std::env::var("SKYWARD_SEPOLICY_SAMPLE") else { return };
        let stock = std::fs::read(&path).unwrap();
        let patched = permissive(&stock, &["recovery".to_string()]).unwrap();
        assert!(is_permissive(&patched, "recovery").unwrap() && !is_permissive(&stock, "recovery").unwrap());
        let at = permissive_map_at(&stock).unwrap();
        let (_, end) = Ebitmap::read(&stock, at).unwrap();
        let (_, new_end) = Ebitmap::read(&patched, at).unwrap();
        assert_eq!(&patched[new_end..], &stock[end..], "{path}: everything after the map unchanged");
        eprintln!("{path}: recovery is type {}, {} bytes -> {}", type_value(&stock, "recovery").unwrap(), stock.len(), patched.len());
    }
}
