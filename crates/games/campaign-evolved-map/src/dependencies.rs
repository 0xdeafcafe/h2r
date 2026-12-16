//! Dependency discovery for the converter, without extracting package copies.
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::{Container, Error, ZenPackage};

/// A package read once while following the cooked package dependency graph.
#[derive(Debug, Serialize)]
pub struct Asset {
    /// Mount-relative source filename, preserving the indexed spelling.
    pub package: String,
    /// Object names declared in this package's export map.
    pub exports: Vec<String>,
    /// Explicit imported-package names from the cooked header.
    pub dependencies: Vec<String>,
    /// Available bulk sidecar filenames belonging to the same package identity.
    pub bulk: Vec<String>,
}

/// The transitive source assets and imports absent from this container.
#[derive(Debug, Serialize)]
pub struct Closure {
    /// Unique source packages visited, sorted by package filename.
    pub assets: Vec<Asset>,
    /// Requested package identities absent from this container.
    pub missing: Vec<String>,
}

/// Bound discovery independently of the size of the game's shared pool.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Maximum number of present package identities to visit.
    pub assets: usize,
    /// Maximum decompressed package bytes read, including duplicate comparisons.
    pub bytes: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            assets: 4096,
            bytes: 512 * 1024 * 1024,
        }
    }
}

/// Read UE's imported-package name batch. These are names, not package IDs.
/// The bounded batch ends at the cooked package header, never in export data.
pub fn imported_names(bytes: &[u8]) -> Result<Vec<String>, Error> {
    let word = |at: usize| -> Result<u32, Error> {
        let b = bytes
            .get(at..at + 4)
            .ok_or(Error::Truncated("dependency batch word"))?;
        Ok(u32::from_le_bytes(b.try_into().unwrap()))
    };
    let end = word(4)? as usize;
    let start = word(0x30)? as usize;
    if start == end {
        return Ok(Vec::new());
    }
    let batch = bytes
        .get(start..end)
        .ok_or(Error::Truncated("dependency name batch"))?;
    if batch.len() < 4 {
        return Err(Error::Truncated("dependency name count"));
    }
    let count = u32::from_le_bytes(batch[..4].try_into().unwrap()) as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let lengths = 16usize
        .checked_add(
            count
                .checked_mul(8)
                .ok_or(Error::Format("dependency name count overflow"))?,
        )
        .ok_or(Error::Format("dependency batch overflow"))?;
    let strings = lengths
        .checked_add(
            count
                .checked_mul(2)
                .ok_or(Error::Format("dependency lengths overflow"))?,
        )
        .ok_or(Error::Format("dependency batch overflow"))?;
    if strings > batch.len() {
        return Err(Error::Truncated("dependency name lengths"));
    }
    let mut at = strings;
    let mut names = Vec::with_capacity(count);
    for i in 0..count {
        let a = batch[lengths + i * 2];
        let b = batch[lengths + i * 2 + 1];
        let wide = a & 0x80 != 0;
        let count = (((a & 0x7f) as usize) << 8) | b as usize;
        let len = count * if wide { 2 } else { 1 };
        let text = batch
            .get(at..at + len)
            .ok_or(Error::Truncated("dependency name text"))?;
        let name = if wide {
            let words: Vec<_> = text
                .chunks_exact(2)
                .map(|w| u16::from_le_bytes([w[0], w[1]]))
                .collect();
            String::from_utf16(&words).map_err(|_| Error::Format("invalid UTF-16 dependency"))?
        } else {
            std::str::from_utf8(text)
                .map_err(|_| Error::Format("invalid UTF-8 dependency"))?
                .to_owned()
        };
        names.push(name);
        at += len;
    }
    let declared = u32::from_le_bytes(batch[4..8].try_into().unwrap()) as usize;
    if at - strings != declared {
        return Err(Error::Format("dependency string byte count disagrees"));
    }
    Ok(names)
}

fn file_of(name: &str) -> Option<String> {
    let rest = name.strip_prefix("/Game/")?;
    if rest
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    Some(format!("Meteorite/Content/{rest}.uasset").to_ascii_lowercase())
}

/// Follow explicit cooked imports from any source roots. Cycles and shared
/// dependencies are visited once. No filename heuristics select a mesh or skin.
pub fn discover(container: &mut Container, roots: &[String]) -> Result<Closure, Error> {
    discover_with_budget(container, roots, Budget::default())
}

/// As [`discover`], with an explicit read budget. Exceeding it refuses the
/// operation rather than publishing an incomplete dependency closure.
pub fn discover_with_budget(
    container: &mut Container,
    roots: &[String],
    budget: Budget,
) -> Result<Closure, Error> {
    let mut index: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in container.packages() {
        index
            .entry(file.name.to_ascii_lowercase())
            .or_default()
            .push(file.name.clone());
    }
    let mut pending = roots.to_vec();
    let mut seen = BTreeSet::new();
    let mut missing = BTreeSet::new();
    let mut assets = Vec::new();
    let mut consumed = 0u64;
    while let Some(request) = pending.pop() {
        let key = file_of(&request).unwrap_or_else(|| request.to_ascii_lowercase());
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some(candidates) = index.get(&key) else {
            missing.insert(request);
            continue;
        };
        let first = &candidates[0];
        if assets.len() >= budget.assets {
            return Err(Error::Format(
                "asset dependency count exceeds discovery budget",
            ));
        }
        for candidate in candidates {
            consumed = consumed
                .checked_add(
                    container
                        .package(candidate)
                        .ok_or(Error::Format("dependency index changed"))?
                        .size,
                )
                .ok_or(Error::Format("asset dependency size overflow"))?;
        }
        if consumed > budget.bytes {
            return Err(Error::Format(
                "asset dependency bytes exceed discovery budget",
            ));
        }
        let bytes = container.read_package(first)?;
        for duplicate in &candidates[1..] {
            if container.read_package(duplicate)? != bytes {
                return Err(Error::Format("conflicting copies of a package identity"));
            }
        }
        let package = ZenPackage::read(&bytes)?;
        let dependencies = imported_names(&bytes)?;
        for dependency in &dependencies {
            if let Some(file) = file_of(dependency) {
                pending.push(file);
            }
        }
        let stem = key.strip_suffix(".uasset").unwrap_or(&key);
        let bulk = ["ubulk", "uptnl"]
            .into_iter()
            .filter_map(|extension| {
                index
                    .get(&format!("{stem}.{extension}"))
                    .map(|v| v[0].clone())
            })
            .collect();
        assets.push(Asset {
            package: first.clone(),
            exports: package.exports.into_iter().map(|e| e.name).collect(),
            dependencies,
            bulk,
        });
    }
    assets.sort_by(|a, b| a.package.cmp(&b.package));
    Ok(Closure {
        assets,
        missing: missing.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(names: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; 0x34];
        b[0x30..0x34].copy_from_slice(&0x34u32.to_le_bytes());
        b.extend_from_slice(&(names.len() as u32).to_le_bytes());
        b.extend_from_slice(&(names.iter().map(|n| n.len()).sum::<usize>() as u32).to_le_bytes());
        b.extend_from_slice(&0u64.to_le_bytes());
        b.resize(b.len() + names.len() * 8, 0);
        for n in names {
            b.extend_from_slice(&(n.len() as u16).to_be_bytes());
        }
        for n in names {
            b.extend_from_slice(n.as_bytes());
        }
        let end = b.len() as u32;
        b[4..8].copy_from_slice(&end.to_le_bytes());
        b
    }

    #[test]
    fn reads_names_not_hash_words_and_refuses_truncation() {
        let b = package(&["/Game/Weapons/Rifle", "/Game/Characters/Hands"]);
        assert_eq!(
            imported_names(&b).unwrap(),
            ["/Game/Weapons/Rifle", "/Game/Characters/Hands"]
        );
        for end in 0..b.len() {
            assert!(imported_names(&b[..end]).is_err());
        }
    }

    #[test]
    fn normalizes_game_dependencies_without_path_traversal() {
        assert_eq!(
            file_of("/Game/Weapons/Rifle").as_deref(),
            Some("meteorite/content/weapons/rifle.uasset")
        );
        assert!(file_of("/Game/../Rifle").is_none());
        assert!(file_of("/Script/Engine").is_none());
    }
}
