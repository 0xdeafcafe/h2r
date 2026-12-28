//! The graph: node addresses and the Index over the tags tree
//! (docs/apps/studio/agent-api/agent-api-workspace.md, "The graph"). `node.resolve`, `node.links` and `node.reach`
//! (`api/nodes.rs`) read it.
//!
//! An [`Address`] names one thing that can be clicked, as text:
//! `map:lockout`, `tag:weap:<path>`, `tag:weap:<path>@lockout` (one map's
//! copy), `tag:bitm:<path>#image/0` (a part of a tag), `raw:<sha256>`. The
//! other kinds of the concept (`place:`, `cine:`, `script:`, `rules:`,
//! `pkg:`, `patch:`, `game:`) parse and keep their text, and the Index does
//! not hold them yet.
//!
//! A tag is one node by its path, whatever the number of maps that hold it
//! ([`Index::library`]); its copies are variants, one per asset of the store's
//! catalogue (files that differ only in what ties them to their map are one),
//! else one per file ([`Index::copies`]).
//!
//! The [`Index`] is derived from the tree and nothing else: each map's
//! manifest says which tags (and which file of each) the map holds, and
//! each distinct tag file is read once for the tags it references (`uses`)
//! and the raw resources it points at (`holds`). It is kept as one text
//! file under `<data>/workspace/index/`, stamped with the hash of the
//! manifests and the extraction record, so it is read again only when the
//! tree changed. The build and the load run on a thread ([`Job`]); the
//! maps done are in `workspace.status` under `index`.
use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Value, json};
use tags::defs::{fourcc_text, parse_fourcc};
use tags::repo::format;
use tags::repo::store::{EXTRACT_FILE, Manifest, extraction_order};
use tag_repo_build::catalogue::{self, CATALOGUE_FILE};
use tags::repo::{TagKey, TagRepo, hex, sha256};

use super::App;

pub(crate) mod objects;

/// How the browser makes it.
#[cfg(any(not(feature = "native"), test))]
mod lists;
#[cfg(any(not(feature = "native"), test))]
pub use lists::Gathered;

/// The Index file's first line.
const MAGIC: &str = "h2 studio index 4";
/// The file under `<data>/workspace/index/`.
const FILE: &str = "index.txt";

/// A node's address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Address {
    /// `map:<stem>`
    Map(String),
    /// `tag:<group>:<path>`, with `@<map>` for one map's copy and
    /// `#<part>` for a resource of it.
    Tag {
        key: TagKey,
        map: Option<String>,
        part: Option<String>,
    },
    /// `raw:<sha256>`
    Raw(String),
    /// A kind the concept names and the Index does not hold yet.
    Other { kind: String, rest: String },
}

/// The kinds of address the concept names, beside `map`, `tag` and `raw`.
const OTHER_KINDS: &[&str] = &[
    "place", "cine", "script", "rules", "pkg", "patch", "game", "hud", "screen", "brush", "plan", "text", "reference", "article", "font",
    // Films & Screenshots (docs/apps/studio/films.md).
    "films", "film", "shot",
    // The guide's pages (docs/apps/studio/design/guide.md).
    "guide",
    // Home, Devices, and Games, which an older session has by the name its
    // conversions had (docs/apps/studio/imports.md).
    "home", "devices", "games", "imports",
    // The tools' pages (docs/apps/studio/frame.md, "Tool pages").
    "tool",
    // The Pose page (docs/apps/studio/pose-studio.md).
    "pose",
    // Motion capture (docs/apps/studio/mocap.md).
    "mocap",
    // A short film (docs/apps/studio/short-film.md).
    "short-film",
    // The Extract tool (docs/apps/studio/extract.md).
    "extract",
];

impl Address {
    /// Read an address; the refusal says what is wrong with the text.
    pub fn parse(text: &str) -> Result<Address, String> {
        let (kind, rest) = text
            .split_once(':')
            .ok_or_else(|| format!("{text:?} is not an address: no `kind:` in front"))?;
        match kind {
            "map" if !rest.is_empty() => Ok(Address::Map(rest.to_owned())),
            "raw" => {
                let ok = rest.len() == 64 && rest.bytes().all(|b| b.is_ascii_hexdigit());
                if !ok {
                    return Err(format!("{text:?}: raw: wants a SHA-256 in hex"));
                }
                Ok(Address::Raw(rest.to_ascii_lowercase()))
            }
            "tag" => {
                let (group, tail) = rest
                    .split_once(':')
                    .ok_or_else(|| format!("{text:?}: tag: wants <group>:<path>"))?;
                let group = parse_fourcc(group)
                    .ok_or_else(|| format!("{text:?}: {group:?} is not a tag group"))?;
                // An unnamed level tag uses its index as its entire path.
                let placeholder = tail.strip_prefix('#').is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
                let (tail, part) = match tail.split_once('#').filter(|_| !placeholder) {
                    Some((t, p)) if !p.is_empty() => (t, Some(p.to_owned())),
                    Some(_) => return Err(format!("{text:?}: empty part after #")),
                    None => (tail, None),
                };
                let (path, map) = match tail.rsplit_once('@') {
                    Some((p, m)) if !m.is_empty() && !m.contains('\\') => {
                        (p, Some(m.to_owned()))
                    }
                    _ => (tail, None),
                };
                if path.is_empty() {
                    return Err(format!("{text:?}: the tag has no path"));
                }
                Ok(Address::Tag {
                    key: TagKey::new(group, path),
                    map,
                    part,
                })
            }
            k if OTHER_KINDS.contains(&k) => Ok(Address::Other {
                kind: k.to_owned(),
                rest: rest.to_owned(),
            }),
            _ => Err(format!(
                "{text:?}: {kind:?} is not an address kind (map, tag, raw, place, cine, script, rules, pkg, patch, game, hud, screen, reference, article)"
            )),
        }
    }

    /// The address of a tag of the tree.
    pub fn tag(key: &TagKey) -> Address {
        Address::Tag {
            key: key.clone(),
            map: None,
            part: None,
        }
    }

    /// The kind word of the address.
    pub fn kind(&self) -> &str {
        match self {
            Address::Map(_) => "map",
            Address::Tag { part: Some(_), .. } => "resource",
            Address::Tag { .. } => "tag",
            Address::Raw(_) => "raw",
            Address::Other { kind, .. } => kind,
        }
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Address::Map(m) => write!(f, "map:{m}"),
            Address::Raw(h) => write!(f, "raw:{h}"),
            Address::Other { kind, rest } => write!(f, "{kind}:{rest}"),
            Address::Tag { key, map, part } => {
                write!(f, "tag:{}:{}", fourcc_text(key.group), key.path)?;
                if let Some(m) = map {
                    write!(f, "@{m}")?;
                }
                if let Some(p) = part {
                    write!(f, "#{p}")?;
                }
                Ok(())
            }
        }
    }
}

/// One file of the tree: the id of its key and of its variant (`None`: the
/// main file). Ids are ranks in the Index's sorted tables, so the order of
/// ids is the order of the names.
pub type FileId = (u32, Option<u32>);

/// What a file points at, by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Edges {
    /// The tags it references (key ids), in field order.
    uses: Box<[u32]>,
    /// The raw resources it holds (raw ids).
    holds: Box<[u32]>,
    /// (field path id, position in uses), unique and in path order.
    links: Box<[(u32, u32)]>,
}

/// What a map is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapEntry {
    /// `halo2` or `mappack` (`MapSet::name`).
    pub set: String,
    pub scenario: Option<TagKey>,
    /// Each tag the map holds (key id) with the file it reads (variant id),
    /// in key order.
    pub tags: Vec<(u32, Option<u32>)>,
}

/// The sorted tables ids point into: each distinct value once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Names {
    keys: Vec<TagKey>,
    variants: Vec<String>,
    /// Raw resource hashes.
    raws: Vec<String>,
    /// The map names, in the order of `Index::maps`.
    maps: Vec<String>,
    /// Format code followed by the offsets through the lists to the datum.
    paths: Vec<Vec<u32>>,
}

/// The asset hash of each (map, tag) the catalogue holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assets {
    /// (map id, key id, hash id), sorted by map then key.
    list: Vec<(u32, u32, u32)>,
    /// The asset hashes, sorted.
    hashes: Vec<String>,
    /// Entries put with [`Assets::insert`], taken in by [`Index::derive`].
    pending: Vec<(String, TagKey, String)>,
}

impl Assets {
    /// Add the hash of a (map, tag); it counts after [`Index::derive`].
    pub fn insert(&mut self, at: (String, TagKey), hash: String) {
        self.pending.push((at.0, at.1, hash));
    }

    fn get(&self, map: u32, key: u32) -> Option<&String> {
        let i = self
            .list
            .binary_search_by(|&(m, k, _)| (m, k).cmp(&(map, key)))
            .ok()?;
        Some(&self.hashes[self.list[i].2 as usize])
    }
}

/// The Index over a tags tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// Every map of the tree.
    pub maps: BTreeMap<String, MapEntry>,
    names: Names,
    files: BTreeMap<FileId, Edges>,
    slots: BTreeMap<FileId, objects::Slots>,
    /// Derived: the files that reference a key, the files that hold a raw,
    /// and each file's maps (map ids).
    used_by: BTreeMap<u32, Box<[FileId]>>,
    held_by: BTreeMap<u32, Box<[FileId]>>,
    reach: BTreeMap<FileId, Box<[u32]>>,
    /// The asset hash of each (map, tag) the store's catalogue holds
    /// (`assets.idx`): files that differ only in what ties them to their
    /// map are one asset, and so one variant. Empty without a current
    /// catalogue; a copy with no hash is a variant by its file.
    pub(crate) assets: Assets,
    /// Tag files that could not be read, and why (they stay nodes with no
    /// edges).
    pub problems: Vec<String>,
}

/// Distinct values with dense ids, in the order first seen.
struct Interner<T> {
    items: Vec<T>,
    ids: HashMap<T, u32>,
}

impl<T> Default for Interner<T> {
    fn default() -> Self {
        Interner {
            items: Vec::new(),
            ids: HashMap::new(),
        }
    }
}

impl<T: Clone + Eq + Hash + Ord> Interner<T> {
    /// The id of `q`, made (from `make`) when new.
    fn id<Q>(&mut self, q: &Q, make: impl FnOnce() -> T) -> u32
    where
        T: Borrow<Q>,
        Q: ?Sized + Hash + Eq,
    {
        if let Some(&i) = self.ids.get(q) {
            return i;
        }
        let i = self.items.len() as u32;
        let t = make();
        self.ids.insert(t.clone(), i);
        self.items.push(t);
        i
    }

    /// The values in order, and each first-seen id's rank.
    fn sorted(self) -> (Vec<T>, Vec<u32>) {
        let items = self.items;
        let mut order: Vec<u32> = (0..items.len() as u32).collect();
        order.sort_by(|&a, &b| items[a as usize].cmp(&items[b as usize]));
        let mut remap = vec![0u32; items.len()];
        for (rank, &old) in order.iter().enumerate() {
            remap[old as usize] = rank as u32;
        }
        let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
        let table = order
            .iter()
            .map(|&o| slots[o as usize].take().expect("each once"))
            .collect();
        (table, remap)
    }
}

impl Interner<String> {
    fn str_id(&mut self, s: &str) -> u32 {
        self.id(s, || s.to_owned())
    }
}

/// An Index being made: ids are first-seen ranks until [`Builder::finish`]
/// sorts the tables and gives the ids their final values.
#[derive(Default)]
struct Builder {
    keys: Interner<TagKey>,
    variants: Interner<String>,
    raws: Interner<String>,
    map_names: Interner<String>,
    asset_hashes: Interner<String>,
    maps: BTreeMap<String, MapEntry>,
    /// Each file's (uses, holds), until `finish` boxes them.
    uses: BTreeMap<FileId, (Vec<u32>, Vec<u32>)>,
    paths: Interner<Vec<u32>>,
    links: BTreeMap<FileId, Vec<(u32, u32)>>,
    slots: BTreeMap<FileId, objects::Slots>,
    /// (map name id, key id, hash id)
    assets: Vec<(u32, u32, u32)>,
    problems: Vec<String>,
}

impl Builder {
    fn key(&mut self, k: &TagKey) -> u32 {
        self.keys.id(k, || k.clone())
    }

    fn variant(&mut self, v: &Option<String>) -> Option<u32> {
        v.as_deref().map(|v| self.variants.str_id(v))
    }

    fn raw(&mut self, h: &str) -> u32 {
        self.raws.str_id(h)
    }

    /// A file, with no edges yet (a repeat starts it again).
    fn file(&mut self, id: FileId) {
        self.uses.insert(id, (Vec::new(), Vec::new()));
    }

    fn asset(&mut self, map: &str, key: &TagKey, hash: &str) {
        let m = self.map_names.str_id(map);
        let k = self.key(key);
        let h = self.asset_hashes.str_id(hash);
        self.assets.push((m, k, h));
    }

    fn link_paths(&mut self, file: FileId, tag: &tags::repo::LooseTag, references: &[TagKey]) {
        use tags::repo::Value;
        if references.is_empty() {
            return;
        }
        let Some(tree) = tag.tree() else { return };
        let positions: HashMap<_, _> = references.iter().enumerate()
            .map(|(i, key)| (key, i as u32))
            .collect();
        let mut path = vec![u32::from(tree.format.code())];
        let mut links = Vec::new();
        tag_links::walk(
            |i| tree.nodes.get(i as usize).map(|n| (n.size, n.fields.as_slice())),
            |v| match v {
                Value::Block(i) => Some(tag_links::Link::Block(*i)),
                Value::Ref(key) => Some(tag_links::Link::Reference(key)),
                _ => None,
            },
            |offsets, key| {
                let Some(&position) = positions.get(key) else { return };
                path.truncate(1);
                path.extend_from_slice(offsets);
                let id = self.paths.id(path.as_slice(), || path.clone());
                links.push((id, position));
            },
        );
        if !links.is_empty() {
            self.links.insert(file, links);
        }
    }

    fn finish(self) -> Index {
        let (keys, kmap) = self.keys.sorted();
        let (variants, vmap) = self.variants.sorted();
        let (raws, rmap) = self.raws.sorted();
        let (hashes, hmap) = self.asset_hashes.sorted();
        let (paths, pmap) = self.paths.sorted();
        let mut links = self.links;
        let asset_maps = self.map_names.items;
        let map_names: Vec<String> = self.maps.keys().cloned().collect();
        let mut maps = self.maps;
        for e in maps.values_mut() {
            for t in &mut e.tags {
                *t = (kmap[t.0 as usize], t.1.map(|v| vmap[v as usize]));
            }
            e.tags.sort_unstable_by_key(|t| t.0);
            e.tags.dedup_by_key(|t| t.0);
            e.tags.shrink_to_fit();
        }
        let files = self
            .uses
            .into_iter()
            .map(|((k, v), (uses, holds))| {
                let mut links = links.remove(&(k, v)).unwrap_or_default();
                for (p, _) in &mut links {
                    *p = pmap[*p as usize];
                }
                links.sort_unstable();
                links.dedup();
                (
                    (kmap[k as usize], v.map(|v| vmap[v as usize])),
                    Edges {
                        uses: uses.iter().map(|&u| kmap[u as usize]).collect(),
                        holds: holds.iter().map(|&h| rmap[h as usize]).collect(),
                        links: links.into_boxed_slice(),
                    },
                )
            })
            .collect();
        let mut list: Vec<(u32, u32, u32)> = self
            .assets
            .iter()
            .filter_map(|&(m, k, h)| {
                let m = map_names.binary_search(&asset_maps[m as usize]).ok()?;
                Some((m as u32, kmap[k as usize], hmap[h as usize]))
            })
            .collect();
        // Later entries win, as a later insert did.
        list.sort_by_key(|a| (a.0, a.1));
        list.dedup_by(|cur, prev| {
            let same = (cur.0, cur.1) == (prev.0, prev.1);
            if same {
                prev.2 = cur.2;
            }
            same
        });
        list.shrink_to_fit();
        let mut ix = Index {
            maps,
            names: Names {
                keys,
                variants,
                raws,
                maps: map_names,
                paths,
            },
            files,
            slots: self.slots.into_iter().map(|((k, v), slots)| {
                ((kmap[k as usize], v.map(|v| vmap[v as usize])), slots)
            }).collect(),
            assets: Assets {
                list,
                hashes,
                pending: Vec::new(),
            },
            problems: self.problems,
            ..Default::default()
        };
        ix.derive();
        ix
    }
}

/// One row of the Library: a tag, over every map and variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibRow {
    pub key: TagKey,
    /// The maps holding any copy of it.
    pub maps: BTreeSet<String>,
    /// How many variants it has (1: every map reads the same content). A
    /// variant is one asset of the catalogue, else one file.
    pub variants: usize,
    /// Each variant with the maps reading it.
    pub copies: Vec<Variant>,
    /// Held by a disc map, by a map pack map.
    pub disc: bool,
    pub pack: bool,
}

/// One variant of a tag: a content some maps share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    /// The first file of the content: its name, `None` for the main file.
    pub variant: Option<String>,
    /// The asset hash, when the catalogue has it.
    pub hash: Option<String>,
    pub maps: Vec<String>,
}

/// How many nodes a list names before it counts the rest.
pub const DEFAULT_LIMIT: usize = 50;

impl Index {
    /// Each tag a map holds with the file it reads, by name; `None` for a
    /// map the Index does not have.
    pub fn map_tags(&self, map: &str) -> Option<BTreeMap<TagKey, Option<String>>> {
        let e = self.maps.get(map)?;
        Some(
            e.tags
                .iter()
                .map(|&(k, v)| {
                    let variant = v.map(|v| self.names.variants[v as usize].clone());
                    (self.names.keys[k as usize].clone(), variant)
                })
                .collect(),
        )
    }

    fn derive(&mut self) {
        self.take_pending_assets();
        debug_assert!(self.maps.keys().eq(self.names.maps.iter()));
        let mut used_by: BTreeMap<u32, Vec<FileId>> = BTreeMap::new();
        let mut held_by: BTreeMap<u32, Vec<FileId>> = BTreeMap::new();
        for (f, e) in &self.files {
            for &u in e.uses.iter() {
                let v = used_by.entry(u).or_default();
                if v.last() != Some(f) {
                    v.push(*f);
                }
            }
            for &h in e.holds.iter() {
                let v = held_by.entry(h).or_default();
                if v.last() != Some(f) {
                    v.push(*f);
                }
            }
        }
        let mut reach: BTreeMap<FileId, Vec<u32>> = BTreeMap::new();
        for (mid, m) in self.maps.values().enumerate() {
            for &t in &m.tags {
                reach.entry(t).or_default().push(mid as u32);
            }
        }
        let boxed = |m: BTreeMap<u32, Vec<FileId>>| -> BTreeMap<u32, Box<[FileId]>> {
            m.into_iter().map(|(k, v)| (k, v.into_boxed_slice())).collect()
        };
        self.used_by = boxed(used_by);
        self.held_by = boxed(held_by);
        self.reach = reach
            .into_iter()
            .map(|(k, v)| (k, v.into_boxed_slice()))
            .collect();
    }

    /// Take the entries put with [`Assets::insert`] into the tables: one for
    /// a map or a tag the Index does not hold is dropped.
    fn take_pending_assets(&mut self) {
        if self.assets.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.assets.pending);
        let mut hashes: BTreeSet<String> = self.assets.hashes.iter().cloned().collect();
        hashes.extend(pending.iter().map(|p| p.2.clone()));
        let hashes: Vec<String> = hashes.into_iter().collect();
        let at = |h: &String| hashes.binary_search(h).expect("a hash of the table") as u32;
        let mut list: BTreeMap<(u32, u32), u32> = self
            .assets
            .list
            .iter()
            .map(|&(m, k, h)| ((m, k), at(&self.assets.hashes[h as usize])))
            .collect();
        for (m, k, h) in &pending {
            if let (Some(m), Some(k)) = (self.map_id(m), self.key_id(k)) {
                list.insert((m, k), at(h));
            }
        }
        self.assets.list = list.into_iter().map(|((m, k), h)| (m, k, h)).collect();
        self.assets.hashes = hashes;
    }

    fn key_id(&self, k: &TagKey) -> Option<u32> {
        self.names.keys.binary_search(k).ok().map(|i| i as u32)
    }

    fn map_id(&self, m: &str) -> Option<u32> {
        self.names
            .maps
            .binary_search_by(|x| x.as_str().cmp(m))
            .ok()
            .map(|i| i as u32)
    }

    fn raw_id(&self, h: &str) -> Option<u32> {
        self.names
            .raws
            .binary_search_by(|x| x.as_str().cmp(h))
            .ok()
            .map(|i| i as u32)
    }

    fn variant_name(&self, v: Option<u32>) -> Option<String> {
        v.map(|v| self.names.variants[v as usize].clone())
    }

    /// The reach entries of a key id, in file order.
    fn reach_of(&self, k: u32) -> impl Iterator<Item = (&FileId, &Box<[u32]>)> + '_ {
        self.reach
            .range((k, None)..)
            .take_while(move |((kk, _), _)| *kk == k)
    }

    /// Whether any map holds `key`.
    pub fn has_tag(&self, key: &TagKey) -> bool {
        self.key_id(key)
            .is_some_and(|k| self.reach_of(k).next().is_some())
    }

    /// The variants of a key, each with the maps that read it: one per
    /// asset of the catalogue, else one per file. A variant is named by its
    /// first file (`None` for the main file) and listed in that order.
    pub fn copies(&self, key: &TagKey) -> Vec<Variant> {
        let Some(k) = self.key_id(key) else {
            return Vec::new();
        };
        // By asset hash id, else by file: (variant id, maps).
        type Group = (Option<u32>, Vec<u32>);
        let mut by: BTreeMap<(Option<&String>, Option<u32>), Group> = BTreeMap::new();
        for ((_, file), maps) in self.reach_of(k) {
            for &m in maps.iter() {
                let hash = self.assets.get(m, k);
                let id = match hash {
                    Some(_) => (hash, None),
                    None => (None, *file),
                };
                let c = by.entry(id).or_insert_with(|| (*file, Vec::new()));
                if *file < c.0 {
                    c.0 = *file;
                }
                c.1.push(m);
            }
        }
        let mut out: Vec<Variant> = by
            .into_iter()
            .map(|((hash, _), (file, mut maps))| {
                maps.sort_unstable();
                Variant {
                    variant: self.variant_name(file),
                    hash: hash.cloned(),
                    maps: maps
                        .into_iter()
                        .map(|m| self.names.maps[m as usize].clone())
                        .collect(),
                }
            })
            .collect();
        out.sort_by(|a, b| a.variant.cmp(&b.variant).then(a.hash.cmp(&b.hash)));
        out
    }

    /// [`Index::copies`] as (variant, maps).
    pub fn variants(&self, key: &TagKey) -> Vec<(Option<String>, Vec<String>)> {
        self.copies(key)
            .into_iter()
            .map(|c| (c.variant, c.maps))
            .collect()
    }

    /// Every tag of every map, one row each, in key order: the maps that
    /// hold it, how many files (variants) it has and where it comes from
    /// (the Library, `library.list`).
    pub fn library(&self) -> Vec<LibRow> {
        let mut rows: Vec<LibRow> = Vec::new();
        let mut last: Option<u32> = None;
        for ((k, _), maps) in &self.reach {
            if last != Some(*k) {
                last = Some(*k);
                rows.push(LibRow {
                    key: self.names.keys[*k as usize].clone(),
                    maps: BTreeSet::new(),
                    variants: 0,
                    copies: Vec::new(),
                    disc: false,
                    pack: false,
                });
            }
            let row = rows.last_mut().expect("a row");
            for &m in maps.iter() {
                let name = &self.names.maps[m as usize];
                if !row.maps.contains(name) {
                    row.maps.insert(name.clone());
                }
                match self.maps.get(name).map(|e| e.set.as_str()) {
                    Some("mappack") => row.pack = true,
                    Some(_) => row.disc = true,
                    None => {}
                }
            }
        }
        for row in &mut rows {
            row.copies = self.copies(&row.key);
            row.variants = row.copies.len();
        }
        rows
    }

    /// The maps holding a tag (any copy, or the copy of one map), a map
    /// (itself) or a raw resource (the maps holding a tag that holds it).
    /// `None` when the node is not in the Index.
    pub fn reach(&self, a: &Address) -> Option<Vec<String>> {
        match a {
            Address::Map(m) => self.maps.contains_key(m).then(|| vec![m.clone()]),
            Address::Tag { key, map, .. } => {
                if !self.has_tag(key) {
                    return None;
                }
                let all: BTreeSet<String> = self
                    .variants(key)
                    .into_iter()
                    .flat_map(|(_, m)| m)
                    .collect();
                match map {
                    Some(m) => all.contains(m).then(|| vec![m.clone()]),
                    None => Some(all.into_iter().collect()),
                }
            }
            Address::Raw(h) => {
                let files = self.held_by.get(&self.raw_id(h)?)?;
                let mut maps = BTreeSet::new();
                for f in files.iter() {
                    if let Some(m) = self.reach.get(f) {
                        maps.extend(m.iter().copied());
                    }
                }
                Some(
                    maps.into_iter()
                        .map(|m| self.names.maps[m as usize].clone())
                        .collect(),
                )
            }
            Address::Other { .. } => None,
        }
    }

    /// The files an address stands for: every copy of a tag, or one map's.
    fn files_of(&self, key: &TagKey, map: Option<&str>) -> Vec<FileId> {
        let Some(k) = self.key_id(key) else {
            return Vec::new();
        };
        match map {
            Some(m) => {
                let Some(e) = self.maps.get(m) else {
                    return Vec::new();
                };
                let Ok(i) = e.tags.binary_search_by_key(&k, |t| t.0) else {
                    return Vec::new();
                };
                let id = (k, e.tags[i].1);
                if self.files.contains_key(&id) {
                    vec![id]
                } else {
                    Vec::new()
                }
            }
            None => self
                .files
                .range((k, None)..)
                .take_while(|((kk, _), _)| *kk == k)
                .map(|(f, _)| *f)
                .collect(),
        }
    }

    /// Whether the node of an address is in the Index.
    pub fn exists(&self, a: &Address) -> bool {
        match a {
            Address::Map(m) => self.maps.contains_key(m),
            Address::Tag { key, map, .. } => match map {
                Some(m) => self.maps.get(m).is_some_and(|e| {
                    self.key_id(key)
                        .is_some_and(|k| e.tags.binary_search_by_key(&k, |t| t.0).is_ok())
                }),
                None => self.has_tag(key),
            },
            Address::Raw(h) => self
                .raw_id(h)
                .is_some_and(|r| self.held_by.contains_key(&r)),
            Address::Other { .. } => false,
        }
    }

    /// How many tags refer to `key`, in any level.
    pub fn users(&self, key: &TagKey) -> usize {
        self.user_ids(key).len()
    }

    /// The tags that refer to `key`, in any level.
    pub fn users_of(&self, key: &TagKey) -> BTreeSet<TagKey> {
        self.user_ids(key).into_iter().map(|k| self.names.keys[k as usize].clone()).collect()
    }

    fn user_ids(&self, key: &TagKey) -> BTreeSet<u32> {
        let files = self.key_id(key).and_then(|k| self.used_by.get(&k));
        files.into_iter().flat_map(|b| b.iter()).map(|f| f.0).collect()
    }

    /// `node.links`: the edges out of the node (`uses`) and into it
    /// (`used_by`), each grouped by edge then by the type of the other end
    /// (a tag's group, `raw`, `map`). A list names `limit` nodes and counts
    /// the rest. `None` when the node is not in the Index.
    pub fn links(&self, a: &Address, limit: usize) -> Option<(Links, Links)> {
        if !self.exists(a) {
            return None;
        }
        let (mut out, mut inn) = (Links::default(), Links::default());
        let keys = &self.names.keys;
        match a {
            Address::Tag { key, map, .. } => {
                let scope = map.as_deref();
                let files = self.files_of(key, scope);
                for f in &files {
                    if let Some(e) = self.files.get(f) {
                        for &u in e.uses.iter() {
                            let u = &keys[u as usize];
                            out.add("uses", &fourcc_text(u.group), tag_in(u, scope));
                        }
                        for &h in e.holds.iter() {
                            out.add(
                                "holds",
                                "raw",
                                Address::Raw(self.names.raws[h as usize].clone()),
                            );
                        }
                    }
                    for &m in self.reach.get(f).into_iter().flat_map(|b| b.iter()) {
                        let name = &self.names.maps[m as usize];
                        if scope.is_none_or(|s| s == name.as_str()) {
                            out.add("in", "map", Address::Map(name.clone()));
                        }
                    }
                }
                let scope_id = scope.map(|m| self.map_id(m));
                let k = self.key_id(key)?;
                for f in self.used_by.get(&k).into_iter().flat_map(|b| b.iter()) {
                    let there = match scope_id {
                        Some(m) => m.is_some_and(|m| {
                            self.reach.get(f).is_some_and(|ms| ms.binary_search(&m).is_ok())
                        }),
                        None => true,
                    };
                    if there {
                        let from = &keys[f.0 as usize];
                        inn.add("uses", &fourcc_text(from.group), tag_in(from, scope));
                    }
                }
            }
            Address::Map(m) => {
                if let Some(e) = self.maps.get(m) {
                    for t in &e.tags {
                        let k = &keys[t.0 as usize];
                        inn.add("in", &fourcc_text(k.group), tag_in(k, Some(m)));
                    }
                }
            }
            Address::Raw(h) => {
                let files = self.raw_id(h).and_then(|r| self.held_by.get(&r));
                for f in files.into_iter().flat_map(|b| b.iter()) {
                    let k = &keys[f.0 as usize];
                    inn.add("holds", &fourcc_text(k.group), Address::tag(k));
                }
            }
            Address::Other { .. } => {}
        }
        out.finish(limit);
        inn.finish(limit);
        Some((out, inn))
    }

    fn write(&self, stamp: &str) -> String {
        use std::fmt::Write as _;
        let mut s = format!("{MAGIC}\nstamp\t{stamp}\n");
        let n = &self.names;
        let key = |k: u32, v: Option<u32>| {
            let k = &n.keys[k as usize];
            format!(
                "{}\t{}\t{}",
                fourcc_text(k.group),
                k.path,
                v.map_or("-", |v| n.variants[v as usize].as_str())
            )
        };
        for path in &n.paths {
            s.push('q');
            for offset in path {
                let _ = write!(s, "\t{offset}");
            }
            s.push('\n');
        }
        for (name, m) in &self.maps {
            let scenario = m
                .scenario
                .as_ref()
                .map(|k| format!("{}:{}", fourcc_text(k.group), k.path))
                .unwrap_or_else(|| "-".into());
            s.push_str(&format!("map\t{name}\t{}\t{scenario}\n", m.set));
            for &(k, v) in &m.tags {
                s.push_str(&format!("t\t{}\n", key(k, v)));
            }
        }
        for (&(k, v), e) in &self.files {
            s.push_str(&format!("f\t{}\n", key(k, v)));
            if let Some(slots) = self.slots.get(&(k, v)) {
                for (slot, field, position) in slots {
                    s.push_str(&format!("s\t{slot}\t{field}\t{position}\n"));
                }
            }
            for &u in e.uses.iter() {
                let u = &n.keys[u as usize];
                s.push_str(&format!("u\t{}\t{}\n", fourcc_text(u.group), u.path));
            }
            if !e.links.is_empty() {
                s.push('l');
                for &(path, position) in &e.links {
                    let _ = write!(s, "\t{path}:{position}");
                }
                s.push('\n');
            }
            for &h in e.holds.iter() {
                s.push_str(&format!("h\t{}\n", n.raws[h as usize]));
            }
        }
        let mut hashes: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
        for &(m, k, h) in &self.assets.list {
            hashes.entry((k, h)).or_default().push(m);
        }
        for ((k, h), maps) in hashes {
            let k = &n.keys[k as usize];
            let maps: Vec<&str> = maps.iter().map(|&m| n.maps[m as usize].as_str()).collect();
            s.push_str(&format!(
                "a\t{}\t{}\t{}\t{}\n",
                fourcc_text(k.group),
                k.path,
                self.assets.hashes[h as usize],
                maps.join(",")
            ));
        }
        for p in &self.problems {
            s.push_str(&format!("p\t{}\n", p.replace(['\n', '\t'], " ")));
        }
        s
    }

    /// Read a file [`Index::write`] made; `None` when it is for another
    /// stamp or does not read.
    fn read(text: &str, stamp: &str) -> Option<Index> {
        let mut lines = text.lines();
        if lines.next()? != MAGIC || lines.next()?.strip_prefix("stamp\t")? != stamp {
            return None;
        }
        let mut b = Builder::default();
        let mut map: Option<String> = None;
        let mut file: Option<FileId> = None;
        let key = |g: &str, p: &str| Some(TagKey::new(parse_fourcc(g)?, p));
        let variant = |v: &str| (v != "-").then(|| v.to_owned());
        for line in lines {
            let f: Vec<&str> = line.split('\t').collect();
            match (f[0], f.len()) {
                ("q", 3..) => {
                    let path: Vec<u32> = f[1..].iter().map(|s| s.parse().ok()).collect::<Option<_>>()?;
                    b.paths.id(path.as_slice(), || path.clone());
                }
                ("l", 2..) => {
                    let file = file?;
                    let uses = b.uses.get(&file)?.0.len();
                    let mut links = Vec::with_capacity(f.len() - 1);
                    for pair in &f[1..] {
                        let (path, position) = pair.split_once(':')?;
                        let (path, position): (u32, u32) = (path.parse().ok()?, position.parse().ok()?);
                        if path as usize >= b.paths.items.len() || position as usize >= uses {
                            return None;
                        }
                        links.push((path, position));
                    }
                    b.links.insert(file, links);
                }
                ("map", 4) => {
                    let scenario = match f[3] {
                        "-" => None,
                        s => {
                            let (g, p) = s.split_once(':')?;
                            Some(key(g, p)?)
                        }
                    };
                    b.maps.insert(
                        f[1].to_owned(),
                        MapEntry {
                            set: f[2].to_owned(),
                            scenario,
                            tags: Vec::new(),
                        },
                    );
                    map = Some(f[1].to_owned());
                }
                ("t", 4) => {
                    let k = b.key(&key(f[1], f[2])?);
                    let v = b.variant(&variant(f[3]));
                    b.maps.get_mut(map.as_ref()?)?.tags.push((k, v));
                }
                ("f", 4) => {
                    let k = b.key(&key(f[1], f[2])?);
                    let v = b.variant(&variant(f[3]));
                    b.file((k, v));
                    file = Some((k, v));
                }
                ("s", 4) => {
                    b.slots.entry(file?).or_default().push((f[1].parse().ok()?, f[2].parse().ok()?, f[3].parse().ok()?));
                }
                ("u", 3) => {
                    let k = b.key(&key(f[1], f[2])?);
                    b.uses.get_mut(file.as_ref()?)?.0.push(k);
                }
                ("h", 2) => {
                    let h = b.raw(f[1]);
                    b.uses.get_mut(file.as_ref()?)?.1.push(h);
                }
                ("a", 5) => {
                    let k = key(f[1], f[2])?;
                    for m in f[4].split(',') {
                        b.asset(m, &k, f[3]);
                    }
                }
                ("p", 2) => b.problems.push(f[1].to_owned()),
                _ => return None,
            }
        }
        Some(b.finish())
    }
}

/// A tag as the other end of an edge: in the copy of the map when the
/// question was scoped to one.
fn tag_in(k: &TagKey, scope: Option<&str>) -> Address {
    Address::Tag {
        key: k.clone(),
        map: scope.map(str::to_owned),
        part: None,
    }
}

/// One side of a node's edges: edge, then type of the other end, then the
/// nodes.
#[derive(Clone, Debug, Default)]
pub struct Links {
    by: BTreeMap<String, BTreeMap<String, BTreeSet<Text>>>,
    counted: BTreeMap<String, BTreeMap<String, usize>>,
}

/// An address kept ordered by its text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Text(String);

impl Links {
    fn add(&mut self, edge: &str, ty: &str, to: Address) {
        self.by
            .entry(edge.to_owned())
            .or_default()
            .entry(ty.to_owned())
            .or_default()
            .insert(Text(to.to_string()));
    }

    fn finish(&mut self, limit: usize) {
        for (edge, tys) in &mut self.by {
            for (ty, set) in tys.iter_mut() {
                self.counted
                    .entry(edge.clone())
                    .or_default()
                    .insert(ty.clone(), set.len());
                while set.len() > limit {
                    set.pop_last();
                }
            }
        }
    }

    /// `{edge: {type: {count, items}}}`, only the edges in `only` when given.
    pub fn json(&self, only: Option<&str>) -> Value {
        let mut out = serde_json::Map::new();
        for (edge, tys) in &self.by {
            if only.is_some_and(|o| o != edge) {
                continue;
            }
            let mut t = serde_json::Map::new();
            for (ty, set) in tys {
                t.insert(
                    ty.clone(),
                    json!({
                        "count": self.counted[edge][ty],
                        "items": set.iter().map(|a| a.0.clone()).collect::<Vec<_>>(),
                    }),
                );
            }
            out.insert(edge.clone(), Value::Object(t));
        }
        Value::Object(out)
    }
}

// ---- building ---------------------------------------------------------

/// The hash of what the Index is derived from: each manifest's text and the
/// extraction record.
fn stamp(root: &Path, stems: &[String]) -> String {
    let mut all = Vec::new();
    for s in stems {
        all.extend_from_slice(s.as_bytes());
        all.push(0);
        all.extend(std::fs::read(root.join("maps").join(format!("{s}.txt"))).unwrap_or_default());
        all.push(0);
    }
    all.extend(std::fs::read(root.join(EXTRACT_FILE)).unwrap_or_default());
    all.extend(std::fs::read(root.join(CATALOGUE_FILE)).unwrap_or_default());
    hex(&sha256(&all))
}

/// Build the Index of the tree at `root`; `progress(done, total)` after each
/// map.
pub fn build(root: &Path, progress: &dyn Fn(usize, usize)) -> Result<Index, String> {
    build_while(root, &Follow { progress, ..Follow::default() })
}

/// What a build tells of itself as it reads, and what it asks.
struct Follow<'a> {
    /// After each map: how many are read, of how many.
    progress: &'a dyn Fn(usize, usize),
    /// How far into the map being read, of its tags.
    part: &'a dyn Fn(usize, usize),
    /// Once, before the first map: the maps in the order they are read. A
    /// kept Index reads none and never says it.
    begins: &'a dyn Fn(&[String]),
    /// The build stops at the next map once this says no.
    wanted: &'a dyn Fn() -> bool,
    /// The maps to read before the others, the first of them first.
    first: &'a [String],
}

impl Default for Follow<'_> {
    fn default() -> Self {
        Self { progress: &|_, _| {}, part: &|_, _| {}, begins: &|_| {}, wanted: &|| true, first: &[] }
    }
}

/// `stems` with those of `first` before the others. What a build finds does
/// not depend on the order ([`Builder::finish`] sorts it all), so the
/// levels a person opened lately can be read before the rest.
fn read_order(stems: &mut [String], first: &[String]) {
    extraction_order(stems);
    stems.sort_by_key(|stem| first.iter().position(|f| f == stem).unwrap_or(first.len()));
}

/// What a build stopped by its `wanted` answers.
const SUPERSEDED: &str = "the Index build was superseded";

/// [`build`], stopped with an error at the next map once it is not wanted:
/// a build for a tree that has changed under it reads no further.
fn build_while(root: &Path, follow: &Follow<'_>) -> Result<Index, String> {
    let repo = TagRepo::open(root).map_err(|e| e.to_string())?;
    let mut stems = repo.maps().map_err(|e| e.to_string())?;
    read_order(&mut stems, follow.first);
    let mut b = Builder::default();
    (follow.begins)(&stems);
    (follow.progress)(0, stems.len());
    for (n, stem) in stems.iter().enumerate() {
        if !(follow.wanted)() {
            return Err(SUPERSEDED.to_owned());
        }
        let m: Manifest = repo.manifest(stem).map_err(|e| e.to_string())?;
        let mut entry = MapEntry {
            set: m.set.name().to_owned(),
            scenario: m.scenario.clone(),
            tags: Vec::with_capacity(m.tags.len()),
        };
        for (at, (key, variant)) in m.tags.iter().enumerate() {
            (follow.part)(at, m.tags.len());
            let id = (b.key(key), b.variant(variant));
            entry.tags.push(id);
            if b.uses.contains_key(&id) {
                continue;
            }
            let path = repo.path_of(key, variant.as_deref());
            let edges = std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| format::decode(&bytes).map_err(|e| e.to_string()))
                .map(|tag| {
                    let mut holds: Vec<u32> = Vec::new();
                    if let Some(t) = tag.tree() {
                        for r in &t.raws {
                            let h = b.raw(&r.hex());
                            if !holds.contains(&h) {
                                holds.push(h);
                            }
                        }
                    }
                    let references = tag.references();
                    b.link_paths(id, &tag, &references);
                    let slots = objects::slots(&tag, &references);
                    if !slots.is_empty() { b.slots.insert(id, slots); }
                    let uses = references.iter().map(|u| b.key(u)).collect();
                    (uses, holds)
                });
            match edges {
                Ok(e) => b.uses.insert(id, e),
                Err(e) => {
                    b.problems.push(format!("{stem}: {key}: {e}"));
                    b.uses.insert(id, (Vec::new(), Vec::new()))
                }
            };
        }
        b.maps.insert(stem.clone(), entry);
        (follow.part)(0, 0);
        (follow.progress)(n + 1, stems.len());
    }
    // The catalogue says which files are one asset; a stale or missing one
    // leaves the files as the variants.
    if let Ok(Some(c)) = catalogue::read(root)
        && c.is_current(root).unwrap_or(false)
    {
        for a in &c.assets {
            for m in &a.maps {
                b.asset(m, &a.key, &a.hash);
            }
        }
    }
    Ok(b.finish())
}

/// The Index of the tree at `root`: read from `dir` when it is for this
/// tree, else built and written there. A stopped build writes nothing.
fn load_or_build(root: &Path, dir: &Path, follow: &Follow<'_>) -> Result<Index, String> {
    let stems = TagRepo::open(root)
        .and_then(|r| r.maps())
        .map_err(|e| e.to_string())?;
    let stamp = stamp(root, &stems);
    if let Ok(text) = std::fs::read_to_string(dir.join(FILE))
        && let Some(ix) = Index::read(&text, &stamp)
    {
        (follow.progress)(stems.len(), stems.len());
        return Ok(ix);
    }
    let ix = build_while(root, follow)?;
    if std::fs::create_dir_all(dir).is_ok() {
        let tmp = dir.join(format!("{FILE}.tmp"));
        if std::fs::write(&tmp, ix.write(&stamp)).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join(FILE));
        }
    }
    Ok(ix)
}

// ---- the app's side ------------------------------------------------------

/// A build or load running on a thread.
#[cfg(feature = "native")]
#[derive(Default)]
pub struct Job {
    done: AtomicUsize,
    total: AtomicUsize,
    finished: AtomicBool,
    /// The app no longer waits on this job: its build stops at the next map.
    abandoned: AtomicBool,
    /// The maps in the order they are read, once the build has begun: a
    /// job that reads a kept Index never has it.
    order: OnceLock<Arc<[String]>>,
    /// The share of the map being read, in thousandths.
    part: AtomicUsize,
    /// No Index was kept for any tree before this one.
    first: bool,
    result: Mutex<Option<Result<Index, String>>>,
}

/// An Index being built, map by map (`App::index_reading`).
#[cfg(feature = "native")]
#[derive(Clone, Debug)]
pub(crate) struct IndexReading {
    pub order: Arc<[String]>,
    pub done: usize,
    /// How far into the map being read, 0 to 1.
    pub part: f32,
    /// Nothing was kept before it: the first time on this computer.
    pub first: bool,
}

/// The Index as the app holds it.
#[cfg(feature = "native")]
#[derive(Default)]
pub struct GraphState {
    /// The tree the Index (or the running job) is for.
    root: Option<PathBuf>,
    index: Option<Arc<Index>>,
    /// The Index's distinct tags, counted once when it lands: the footer
    /// reads `index_status` every frame.
    tags: usize,
    job: Option<Arc<Job>>,
    error: Option<String>,
}

#[cfg(feature = "native")]
impl GraphState {
    /// Forget everything, and stop a running build: nothing reads its
    /// result, and it would hold a core until it had read the whole tree.
    fn reset(&mut self) {
        if let Some(job) = &self.job {
            job.abandoned.store(true, Ordering::Release);
        }
        *self = GraphState::default();
    }
}

/// The Index is not ready: `index_status` says how far it is.
#[cfg(feature = "native")]
#[derive(Debug)]
pub struct NotReady(pub Value);

#[cfg(feature = "native")]
impl App {
    /// What other tags of this group use at the matching field, counted
    /// once per source tag across its files and repeated list elements.
    pub(crate) fn likely_links(&self, tag: map::TagId, path: &str) -> Option<Vec<(TagKey, usize)>> {
        let doc = self.shown_tags();
        let source = doc.tag(tag)?;
        let path = super::tag_api::reference_path(doc, tag, path)?;
        let ix = self.index_now()?;
        Some(ix.likely_links(&TagKey::new(source.group, &source.name), &path))
    }

    /// Start reading or building the Index of the tags tree, unless it is
    /// current or running. A tree that is not there is no Index.
    pub fn start_index(&mut self) {
        let root = self.tags_root();
        if self.graph.root.as_ref() != Some(&root) {
            self.graph.reset();
        }
        if self.graph.index.is_some() || self.graph.job.is_some() || self.graph.error.is_some() {
            return;
        }
        if !root.join("maps").is_dir() {
            return;
        }
        let dir = self.data_root().join("workspace").join("index");
        let job = Arc::new(Job { first: !dir.join(FILE).is_file(), ..Job::default() });
        let first: Vec<String> = self.recent_levels().iter()
            .filter_map(|level| level.with.identity())
            .filter(|(game, _)| *game == cmd_import::Game::Halo2)
            .map(|(_, stem)| stem)
            .collect();
        self.graph.root = Some(root.clone());
        self.graph.job = Some(job.clone());
        std::thread::spawn(move || {
            let progress = |d: usize, t: usize| {
                job.done.store(d, Ordering::Relaxed);
                job.total.store(t, Ordering::Relaxed);
            };
            let follow = Follow {
                progress: &progress,
                part: &|at, of| job.part.store(if of == 0 { 0 } else { at * 1000 / of }, Ordering::Relaxed),
                begins: &|stems| {
                    let _ = job.order.set(stems.into());
                },
                wanted: &|| !job.abandoned.load(Ordering::Acquire),
                first: &first,
            };
            let r = load_or_build(&root, &dir, &follow);
            *job.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            job.finished.store(true, Ordering::Release);
        });
    }

    /// Hold the Index as building until [`Self::invalidate_index`]: a job
    /// that never finishes (tests of what waits on it).
    #[cfg(test)]
    pub(crate) fn hold_index_building(&mut self) {
        self.graph = GraphState { root: Some(self.tags_root()), job: Some(Arc::new(Job::default())), ..Default::default() };
    }

    /// Hold the Index as building with `done` of `order` read and the next
    /// one part way: what the Getting ready page shows (tests and tours).
    pub(crate) fn hold_index_at(&mut self, order: &[&str], done: usize) {
        let order: Arc<[String]> = order.iter().map(|&s| s.to_owned()).collect();
        let job = Job {
            done: AtomicUsize::new(done),
            total: AtomicUsize::new(order.len()),
            part: AtomicUsize::new(550),
            first: true,
            order: OnceLock::from(order),
            ..Job::default()
        };
        self.graph.reset();
        self.graph.root = Some(self.tags_root());
        self.graph.job = Some(Arc::new(job));
    }

    /// End a held build with `result` (tests of what waits on it).
    #[cfg(test)]
    pub(crate) fn end_held_index(&mut self, result: Result<Index, String>) {
        let job = self.graph.job.clone().expect("an Index is held");
        *job.result.lock().unwrap() = Some(result);
        job.finished.store(true, Ordering::Release);
    }

    /// The Index being built, map by map. None when there is one, when none
    /// is made, and while a kept one is read.
    pub(crate) fn index_reading(&self) -> Option<IndexReading> {
        let job = self.graph.job.as_ref()?;
        Some(IndexReading {
            order: job.order.get()?.clone(),
            done: job.done.load(Ordering::Relaxed),
            part: job.part.load(Ordering::Relaxed) as f32 / 1000.0,
            first: job.first,
        })
    }

    /// Why the Index could not be built.
    pub(crate) fn index_error(&self) -> Option<&str> {
        self.graph.error.as_deref()
    }

    /// The tree changed: the Index is read again.
    pub fn invalidate_index(&mut self) {
        self.graph.reset();
        self.patch_state.forget();
    }

    /// Pick up a finished Index job.
    pub fn poll_index(&mut self) {
        let Some(job) = self.graph.job.clone() else {
            return;
        };
        if !job.finished.load(Ordering::Acquire) {
            return;
        }
        self.graph.job = None;
        let r = job.result.lock().unwrap_or_else(|e| e.into_inner()).take();
        match r {
            Some(Ok(ix)) => {
                self.graph.tags = ix.reach.keys().map(|(k, _)| k).collect::<BTreeSet<_>>().len();
                self.graph.index = Some(Arc::new(ix));
            }
            Some(Err(e)) => self.graph.error = Some(e),
            None => {}
        }
    }

    /// Wait for the running job (tests and headless runs).
    pub fn wait_index(&mut self) {
        while self
            .graph
            .job
            .as_ref()
            .is_some_and(|j| !j.finished.load(Ordering::Acquire))
        {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.poll_index();
    }

    /// The Index, starting its build when there is none.
    pub fn index(&mut self) -> Result<Arc<Index>, NotReady> {
        self.start_index();
        self.poll_index();
        match &self.graph.index {
            Some(ix) => Ok(ix.clone()),
            None => Err(NotReady(self.index_status())),
        }
    }

    /// The Index as it stands, without starting or polling its build: what
    /// a read-only check (a drop's, a list row's mark) may ask.
    pub fn index_now(&self) -> Option<Arc<Index>> {
        self.graph.index.clone()
    }

    /// `workspace.status`'s `index`: `none` (no tree), `building` with the
    /// maps read, `ready` with its counts, or `failed`.
    pub fn index_status(&self) -> Value {
        let g = &self.graph;
        if let Some(ix) = &g.index {
            let files = ix.files.len();
            return json!({
                "state": "ready",
                "maps": ix.maps.len(),
                "tags": g.tags,
                "files": files,
                "problems": ix.problems.len(),
            });
        }
        if let Some(j) = &g.job {
            return json!({
                "state": "building",
                "maps_done": j.done.load(Ordering::Relaxed),
                "maps_total": j.total.load(Ordering::Relaxed),
            });
        }
        if let Some(e) = &g.error {
            return json!({"state": "failed", "error": e});
        }
        json!({"state": "none"})
    }
}

impl App {
    /// How a tag is shared, for the lines that say what an edit or a drop
    /// touches: `This map only` when `map` alone holds it, else `shared by
    /// N maps`. None while the Index is not ready or does not list it.
    pub fn sharing_text(&self, key: &TagKey, map: Option<&str>) -> Option<String> {
        let maps = self.index_now()?.reach(&Address::tag(key))?;
        Some(match (maps.as_slice(), map) {
            ([only], Some(map)) if only == map => "This level only".to_owned(),
            ([only], _) => format!("only in {only}"),
            (many, _) => format!("shared by {} maps", many.len()),
        })
    }
}

impl Index {
    fn likely_links(&self, source: &TagKey, path: &[u32]) -> Vec<(TagKey, usize)> {
        let names = &self.names.keys;
        let Ok(path) = self.names.paths.binary_search_by(|p| p.as_slice().cmp(path)) else {
            return Vec::new();
        };
        let first = names.partition_point(|k| k.group < source.group) as u32;
        let path = path as u32;
        let mut counts = HashMap::<u32, (u32, usize)>::new();
        for (&(key, _), edges) in self.files.range((first, None)..) {
            let peer = &names[key as usize];
            if peer.group != source.group {
                break;
            }
            if peer == source {
                continue;
            }
            let start = edges.links.partition_point(|&(p, _)| p < path);
            for &(_, pos) in edges.links[start..].iter().take_while(|&&(p, _)| p == path) {
                let target = edges.uses[pos as usize];
                let entry = counts.entry(target).or_insert((key, 0));
                if entry.1 == 0 || entry.0 != key {
                    *entry = (key, entry.1 + 1);
                }
            }
        }
        let mut counts: Vec<_> = counts.into_iter().map(|(key, (_, count))| (key, count)).collect();
        counts.sort_unstable_by_key(|&(key, count)| (std::cmp::Reverse(count), key));
        counts.into_iter().map(|(key, count)| (names[key as usize].clone(), count)).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests;
