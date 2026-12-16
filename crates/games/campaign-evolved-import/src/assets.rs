//! One source asset reader per conversion. Shared references reuse decoded
//! tags and package bytes; the reader never extracts per-map file copies.

use campaign_evolved_map::{Container, ZenPackage};
use campaign_evolved_tags::{Definitions, Tag, TagRef};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

/// Source read counts, useful for verifying shared-dependency reuse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub packages: usize,
    pub tags: usize,
    pub bytes: usize,
}

/// A decoded UE package and the original source bytes backing its exports.
pub struct Package {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
    pub zen: Arc<ZenPackage>,
}

/// Source packages and typed tags cached by their normalized source identity.
pub struct Assets {
    container: Container,
    definitions: Definitions,
    index: BTreeMap<String, Vec<String>>,
    bytes: BTreeMap<String, Arc<Vec<u8>>>,
    packages: BTreeMap<String, Arc<ZenPackage>>,
    tags: BTreeMap<String, Arc<Tag>>,
    tag_payloads: BTreeMap<(String, [u8; 32]), Arc<Tag>>,
    budget: usize,
    stats: Stats,
}

fn normalized(input: &str) -> Result<String, String> {
    let path = input.replace('\\', "/");
    let path = if let Some(game) = path.strip_prefix("/Game/") {
        format!("Meteorite/Content/{game}.uasset")
    } else {
        path
    };
    if path
        .split('/')
        .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(format!("invalid source asset path {input:?}"));
    }
    Ok(path.to_ascii_lowercase())
}

impl Assets {
    /// Open a conversion source and its matching tag definitions. The budget
    /// caps retained source bytes before any package is read or decoded.
    pub fn open(container: &Path, definitions: &Path, budget: usize) -> Result<Self, String> {
        let container = Container::open(container).map_err(|e| e.to_string())?;
        let definitions = Definitions::load_dir(definitions).map_err(|e| e.to_string())?;
        let mut index: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for package in container.packages() {
            index
                .entry(normalized(&package.name)?)
                .or_default()
                .push(package.name.clone());
        }
        Ok(Self {
            container,
            definitions,
            index,
            bytes: BTreeMap::new(),
            packages: BTreeMap::new(),
            tags: BTreeMap::new(),
            tag_payloads: BTreeMap::new(),
            budget,
            stats: Stats::default(),
        })
    }

    /// Current source work; cache hits do not increment these counts.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Validate importer prerequisites without opening a second definitions
    /// collection or exposing a separate source decoder.
    pub fn has_definition(&self, class_or_group: &str) -> bool {
        self.definitions.get(class_or_group).is_some()
    }

    /// Read one source identity once. Case aliases share a cache entry;
    /// different payloads for the same identity refuse the import.
    pub fn bytes(&mut self, input: &str) -> Result<Arc<Vec<u8>>, String> {
        let key = normalized(input)?;
        if let Some(bytes) = self.bytes.get(&key) {
            return Ok(Arc::clone(bytes));
        }
        let candidates = self
            .index
            .get(&key)
            .ok_or_else(|| format!("missing source asset {input}"))?;
        let first = &candidates[0];
        let size = self
            .container
            .package(first)
            .ok_or("source index changed")?
            .size;
        let size = usize::try_from(size).map_err(|_| "source asset exceeds address space")?;
        let total = self
            .stats
            .bytes
            .checked_add(size)
            .ok_or("source read budget overflow")?;
        if total > self.budget {
            return Err(format!(
                "source asset cache exceeds {} byte budget at {first}",
                self.budget
            ));
        }
        let mut chunks = BTreeSet::new();
        chunks.insert(self.container.package(first).unwrap().chunk);
        let bytes = self
            .container
            .read_package(first)
            .map_err(|e| format!("{first}: {e}"))?;
        for other in &candidates[1..] {
            if !chunks.insert(
                self.container
                    .package(other)
                    .ok_or("source index changed")?
                    .chunk,
            ) {
                continue;
            }
            if self
                .container
                .read_package(other)
                .map_err(|e| e.to_string())?
                != bytes
            {
                return Err(format!(
                    "conflicting duplicate source asset {input}: {first} and {other}"
                ));
            }
        }
        let bytes = Arc::new(bytes);
        self.stats.bytes = total;
        self.stats.packages += 1;
        self.bytes.insert(key, Arc::clone(&bytes));
        Ok(bytes)
    }

    /// Read a cooked package and cache its header without copying its payload.
    pub fn package(&mut self, input: &str) -> Result<Package, String> {
        let key = normalized(input)?;
        let bytes = self.bytes(&key)?;
        let zen = if let Some(zen) = self.packages.get(&key) {
            Arc::clone(zen)
        } else {
            let zen = Arc::new(ZenPackage::read(&bytes).map_err(|e| format!("{input}: {e}"))?);
            self.packages.insert(key.clone(), Arc::clone(&zen));
            zen
        };
        Ok(Package {
            name: key,
            bytes,
            zen,
        })
    }

    /// Resolve a typed tag reference through the matching definition's class
    /// name, then decode its bulk payload once. No filename substring search.
    pub fn tag(&mut self, reference: &TagRef) -> Result<Arc<Tag>, String> {
        if reference.path.is_empty() {
            return Err("null source tag reference".into());
        }
        let key = self.tag_package_name(reference)?;
        let tag = self.tag_asset(&key)?;
        if tag.group != reference.group {
            return Err(format!("source tag group mismatch for {}", reference.path));
        }
        Ok(tag)
    }

    /// Decode one explicit tag package identity using its bulk's declared
    /// group. Typed references and package-based roots share this same cache.
    /// The package name is not trusted to establish the binary tag class.
    pub fn tag_asset(&mut self, asset: &str) -> Result<Arc<Tag>, String> {
        let key = normalized(asset)?;
        if let Some(tag) = self.tags.get(&key) {
            return Ok(Arc::clone(tag));
        }
        let stem = key
            .strip_suffix(".uasset")
            .ok_or("source tag package must be a .uasset")?;
        let bulk = self.bytes(&format!("{stem}.ubulk"))?;
        let framing =
            campaign_evolved_map::TagFraming::read(&bulk).map_err(|why| format!("{key}: {why}"))?;
        let group = framing.group_name();
        let payload = (group.clone(), tags::repo::sha256(&bulk));
        if let Some(tag) = self.tag_payloads.get(&payload) {
            let tag = Arc::clone(tag);
            self.tags.insert(key, Arc::clone(&tag));
            return Ok(tag);
        }
        let definition = self
            .definitions
            .get(&group)
            .ok_or_else(|| format!("{key}: no source definition for declared group {group}"))?;
        let tag =
            campaign_evolved_tags::decode(&bulk, definition).map_err(|e| format!("{key}: {e}"))?;
        let tag = Arc::new(tag);
        self.stats.tags += 1;
        self.tag_payloads.insert(payload, Arc::clone(&tag));
        self.tags.insert(key, Arc::clone(&tag));
        Ok(tag)
    }

    /// The package wrapper associated with a typed tag identity. Its Unreal
    /// properties carry actor/material bindings independently of the tag bulk.
    pub fn tag_package_name(&self, reference: &TagRef) -> Result<String, String> {
        let definition = self
            .definitions
            .get(&reference.group)
            .ok_or_else(|| format!("no source definition for {}", reference.group))?;
        let stem = reference.path.replace('\\', "/");
        normalized(&format!(
            "Meteorite/Content/Tags/{stem}-{}.uasset",
            definition.name
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_shared_source_references_without_allowing_parent_paths() {
        assert_eq!(
            normalized("/Game/Weapons/Rifle").unwrap(),
            normalized("Meteorite\\Content\\Weapons\\Rifle.uasset").unwrap()
        );
        assert!(normalized("/Game/../Other").is_err());
    }

    #[test]
    fn installed_source_tag_is_decoded_once_for_case_aliases() {
        let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
            return;
        };
        let Some(defs) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
            return;
        };
        let mut source = Assets::open(
            &Path::new(&paks).join("pakchunk0-Windows.utoc"),
            Path::new(&defs),
            64 << 20,
        )
        .unwrap();
        let mut reference = TagRef {
            path: "objects\\weapons\\rifle\\assault_rifle\\assault_rifle".into(),
            group: "weap".into(),
        };
        let package = source.tag_package_name(&reference).unwrap();
        let first = source.tag_asset(&package).unwrap();
        let stats = source.stats();
        let typed = source.tag(&reference).unwrap();
        assert!(Arc::ptr_eq(&first, &typed));
        reference.path.make_ascii_uppercase();
        let second = source.tag(&reference).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(source.stats(), stats);
        assert_eq!(stats.tags, 1);
        assert!(source.has_definition("weap"));
        assert!(!source.has_definition("not-a-source-group"));
    }

    #[test]
    fn identical_source_rigs_share_one_decode_across_distinct_package_identities() {
        let (Some(paks), Some(defs)) = (
            std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
            std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
        ) else {
            return;
        };
        let mut assets = Assets::open(
            &Path::new(&paks).join("pakchunk0-Windows.utoc"),
            Path::new(&defs),
            64 << 20,
        )
        .unwrap();
        let hands = assets
            .tag(&TagRef {
                group: "skel".into(),
                path: "objects\\characters\\spartans_fp\\spartans_fp".into(),
            })
            .unwrap();
        let weapon = assets.tag(&TagRef { group: "skel".into(), path: "objects\\characters\\spartans_fp\\weapons\\rifle\\assault_rifle\\spartans_fp_assault_rifle".into() }).unwrap();
        assert!(Arc::ptr_eq(&hands, &weapon));
        assert_eq!(assets.stats().tags, 1);
    }
}
