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
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tags::defs::{fourcc_text, parse_fourcc};
use tags::repo::format;
use tags::repo::store::{EXTRACT_FILE, Manifest, extraction_order};
use tag_repo_build::catalogue::{self, CATALOGUE_FILE};
use tags::repo::{TagKey, TagRepo, hex, sha256};

use super::App;

/// The Index file's first line.
const MAGIC: &str = "h2 studio index 2";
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
                let (tail, part) = match tail.split_once('#') {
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

/// One file of the tree: a key and its variant (`None`: the main file).
pub type FileId = (TagKey, Option<String>);

/// What a file points at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Edges {
    /// The tags it references, in field order.
    uses: Vec<TagKey>,
    /// The raw resources it holds, by hash.
    holds: Vec<String>,
}

/// What a map is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapEntry {
    /// `halo2` or `mappack` (`MapSet::name`).
    pub set: String,
    pub scenario: Option<TagKey>,
    /// Each tag the map holds, with the file it reads.
    pub tags: BTreeMap<TagKey, Option<String>>,
}

/// The Index over a tags tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// Every map of the tree.
    pub maps: BTreeMap<String, MapEntry>,
    files: BTreeMap<FileId, Edges>,
    /// Derived: the files that reference a key, the files that hold a raw,
    /// and each file's maps.
    used_by: BTreeMap<TagKey, BTreeSet<FileId>>,
    held_by: BTreeMap<String, BTreeSet<FileId>>,
    reach: BTreeMap<FileId, BTreeSet<String>>,
    /// The asset hash of each (map, tag) the store's catalogue holds
    /// (`assets.idx`): files that differ only in what ties them to their
    /// map are one asset, and so one variant. Empty without a current
    /// catalogue; a copy with no hash is a variant by its file.
    assets: BTreeMap<(String, TagKey), String>,
    /// Tag files that could not be read, and why (they stay nodes with no
    /// edges).
    pub problems: Vec<String>,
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
    fn derive(&mut self) {
        self.used_by.clear();
        self.held_by.clear();
        self.reach.clear();
        for (f, e) in &self.files {
            for u in &e.uses {
                self.used_by.entry(u.clone()).or_default().insert(f.clone());
            }
            for h in &e.holds {
                self.held_by.entry(h.clone()).or_default().insert(f.clone());
            }
        }
        for (name, m) in &self.maps {
            for (k, v) in &m.tags {
                self.reach
                    .entry((k.clone(), v.clone()))
                    .or_default()
                    .insert(name.clone());
            }
        }
    }

    /// Whether any map holds `key`.
    pub fn has_tag(&self, key: &TagKey) -> bool {
        self.reach
            .range((key.clone(), None)..)
            .next()
            .is_some_and(|((k, _), _)| k == key)
    }

    /// The variants of a key, each with the maps that read it: one per
    /// asset of the catalogue, else one per file. A variant is named by its
    /// first file (`None` for the main file) and listed in that order.
    pub fn copies(&self, key: &TagKey) -> Vec<Variant> {
        let mut by: BTreeMap<String, Variant> = BTreeMap::new();
        for ((_, file), maps) in self
            .reach
            .range((key.clone(), None)..)
            .take_while(|((k, _), _)| k == key)
        {
            for m in maps {
                let hash = self.assets.get(&(m.clone(), key.clone()));
                let id = match hash {
                    Some(h) => format!("a{h}"),
                    None => format!("f{}", file.as_deref().unwrap_or("")),
                };
                let c = by.entry(id).or_insert_with(|| Variant {
                    variant: file.clone(),
                    hash: hash.cloned(),
                    maps: Vec::new(),
                });
                if *file < c.variant {
                    c.variant = file.clone();
                }
                c.maps.push(m.clone());
            }
        }
        let mut out: Vec<Variant> = by.into_values().collect();
        for c in &mut out {
            c.maps.sort();
        }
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
        for ((k, _), maps) in &self.reach {
            if rows.last().is_none_or(|r| &r.key != k) {
                rows.push(LibRow {
                    key: k.clone(),
                    maps: BTreeSet::new(),
                    variants: 0,
                    copies: Vec::new(),
                    disc: false,
                    pack: false,
                });
            }
            let row = rows.last_mut().expect("a row");
            for m in maps {
                row.maps.insert(m.clone());
                match self.maps.get(m).map(|e| e.set.as_str()) {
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
                let files = self.held_by.get(h)?;
                let mut maps = BTreeSet::new();
                for f in files {
                    if let Some(m) = self.reach.get(f) {
                        maps.extend(m.iter().cloned());
                    }
                }
                Some(maps.into_iter().collect())
            }
            Address::Other { .. } => None,
        }
    }

    /// The files an address stands for: every copy of a tag, or one map's.
    fn files_of(&self, key: &TagKey, map: Option<&str>) -> Vec<&FileId> {
        match map {
            Some(m) => {
                let Some(v) = self.maps.get(m).and_then(|e| e.tags.get(key)) else {
                    return Vec::new();
                };
                self.files
                    .get_key_value(&(key.clone(), v.clone()))
                    .map(|(k, _)| vec![k])
                    .unwrap_or_default()
            }
            None => self
                .files
                .range((key.clone(), None)..)
                .take_while(|((k, _), _)| k == key)
                .map(|(k, _)| k)
                .collect(),
        }
    }

    /// Whether the node of an address is in the Index.
    pub fn exists(&self, a: &Address) -> bool {
        match a {
            Address::Map(m) => self.maps.contains_key(m),
            Address::Tag { key, map, .. } => match map {
                Some(m) => self.maps.get(m).is_some_and(|e| e.tags.contains_key(key)),
                None => self.has_tag(key),
            },
            Address::Raw(h) => self.held_by.contains_key(h),
            Address::Other { .. } => false,
        }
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
        match a {
            Address::Tag { key, map, .. } => {
                let scope = map.as_deref();
                let files = self.files_of(key, scope);
                for f in &files {
                    if let Some(e) = self.files.get(*f) {
                        for u in &e.uses {
                            out.add("uses", &fourcc_text(u.group), tag_in(u, scope));
                        }
                        for h in &e.holds {
                            out.add("holds", "raw", Address::Raw(h.clone()));
                        }
                    }
                    for m in self.reach.get(*f).into_iter().flatten() {
                        if scope.is_none_or(|s| s == m.as_str()) {
                            out.add("in", "map", Address::Map(m.clone()));
                        }
                    }
                }
                for f in self.used_by.get(key).into_iter().flatten() {
                    let there = match scope {
                        Some(m) => self.reach.get(f).is_some_and(|ms| ms.contains(m)),
                        None => true,
                    };
                    if there {
                        inn.add("uses", &fourcc_text(f.0.group), tag_in(&f.0, scope));
                    }
                }
            }
            Address::Map(m) => {
                if let Some(e) = self.maps.get(m) {
                    for k in e.tags.keys() {
                        inn.add("in", &fourcc_text(k.group), tag_in(k, Some(m)));
                    }
                }
            }
            Address::Raw(h) => {
                for f in self.held_by.get(h).into_iter().flatten() {
                    inn.add("holds", &fourcc_text(f.0.group), Address::tag(&f.0));
                }
            }
            Address::Other { .. } => {}
        }
        out.finish(limit);
        inn.finish(limit);
        Some((out, inn))
    }

    fn write(&self, stamp: &str) -> String {
        let mut s = format!("{MAGIC}\nstamp\t{stamp}\n");
        let key = |k: &TagKey, v: &Option<String>| {
            format!(
                "{}\t{}\t{}",
                fourcc_text(k.group),
                k.path,
                v.as_deref().unwrap_or("-")
            )
        };
        for (name, m) in &self.maps {
            let scenario = m
                .scenario
                .as_ref()
                .map(|k| format!("{}:{}", fourcc_text(k.group), k.path))
                .unwrap_or_else(|| "-".into());
            s.push_str(&format!("map\t{name}\t{}\t{scenario}\n", m.set));
            for (k, v) in &m.tags {
                s.push_str(&format!("t\t{}\n", key(k, v)));
            }
        }
        for ((k, v), e) in &self.files {
            s.push_str(&format!("f\t{}\n", key(k, v)));
            for u in &e.uses {
                s.push_str(&format!("u\t{}\t{}\n", fourcc_text(u.group), u.path));
            }
            for h in &e.holds {
                s.push_str(&format!("h\t{h}\n"));
            }
        }
        let mut hashes: BTreeMap<(&TagKey, &String), Vec<&str>> = BTreeMap::new();
        for ((m, k), h) in &self.assets {
            hashes.entry((k, h)).or_default().push(m.as_str());
        }
        for ((k, h), maps) in hashes {
            s.push_str(&format!(
                "a\t{}\t{}\t{h}\t{}\n",
                fourcc_text(k.group),
                k.path,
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
        let mut ix = Index::default();
        let mut map: Option<String> = None;
        let mut file: Option<FileId> = None;
        let key = |g: &str, p: &str| Some(TagKey::new(parse_fourcc(g)?, p));
        let variant = |v: &str| (v != "-").then(|| v.to_owned());
        for line in lines {
            let f: Vec<&str> = line.split('\t').collect();
            match (f[0], f.len()) {
                ("map", 4) => {
                    let scenario = match f[3] {
                        "-" => None,
                        s => {
                            let (g, p) = s.split_once(':')?;
                            Some(key(g, p)?)
                        }
                    };
                    ix.maps.insert(
                        f[1].to_owned(),
                        MapEntry {
                            set: f[2].to_owned(),
                            scenario,
                            tags: BTreeMap::new(),
                        },
                    );
                    map = Some(f[1].to_owned());
                }
                ("t", 4) => {
                    let tags = &mut ix.maps.get_mut(map.as_ref()?)?.tags;
                    tags.insert(key(f[1], f[2])?, variant(f[3]));
                }
                ("f", 4) => {
                    let id = (key(f[1], f[2])?, variant(f[3]));
                    ix.files.insert(id.clone(), Edges::default());
                    file = Some(id);
                }
                ("u", 3) => ix.files.get_mut(file.as_ref()?)?.uses.push(key(f[1], f[2])?),
                ("h", 2) => ix.files.get_mut(file.as_ref()?)?.holds.push(f[1].to_owned()),
                ("a", 5) => {
                    let k = key(f[1], f[2])?;
                    for m in f[4].split(',') {
                        ix.assets.insert((m.to_owned(), k.clone()), f[3].to_owned());
                    }
                }
                ("p", 2) => ix.problems.push(f[1].to_owned()),
                _ => return None,
            }
        }
        ix.derive();
        Some(ix)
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
    let repo = TagRepo::open(root).map_err(|e| e.to_string())?;
    let mut stems = repo.maps().map_err(|e| e.to_string())?;
    extraction_order(&mut stems);
    let mut ix = Index::default();
    progress(0, stems.len());
    for (n, stem) in stems.iter().enumerate() {
        let m: Manifest = repo.manifest(stem).map_err(|e| e.to_string())?;
        let mut entry = MapEntry {
            set: m.set.name().to_owned(),
            scenario: m.scenario.clone(),
            tags: BTreeMap::new(),
        };
        for (key, variant) in &m.tags {
            entry.tags.insert(key.clone(), variant.clone());
            let id = (key.clone(), variant.clone());
            if ix.files.contains_key(&id) {
                continue;
            }
            let path = repo.path_of(key, variant.as_deref());
            let edges = std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| format::decode(&b).map_err(|e| e.to_string()))
                .map(|tag| {
                    let mut holds: Vec<String> = Vec::new();
                    if let Some(t) = tag.tree() {
                        for r in &t.raws {
                            let h = r.hex();
                            if !holds.contains(&h) {
                                holds.push(h);
                            }
                        }
                    }
                    Edges {
                        uses: tag.references(),
                        holds,
                    }
                });
            match edges {
                Ok(e) => ix.files.insert(id, e),
                Err(e) => {
                    ix.problems.push(format!("{stem}: {key}: {e}"));
                    ix.files.insert(id, Edges::default())
                }
            };
        }
        ix.maps.insert(stem.clone(), entry);
        progress(n + 1, stems.len());
    }
    // The catalogue says which files are one asset; a stale or missing one
    // leaves the files as the variants.
    if let Ok(Some(c)) = catalogue::read(root)
        && c.is_current(root).unwrap_or(false)
    {
        for a in &c.assets {
            for m in &a.maps {
                ix.assets.insert((m.clone(), a.key.clone()), a.hash.clone());
            }
        }
    }
    ix.derive();
    Ok(ix)
}

/// The Index of the tree at `root`: read from `dir` when it is for this
/// tree, else built and written there.
fn load_or_build(root: &Path, dir: &Path, progress: &dyn Fn(usize, usize)) -> Result<Index, String> {
    let stems = TagRepo::open(root)
        .and_then(|r| r.maps())
        .map_err(|e| e.to_string())?;
    let stamp = stamp(root, &stems);
    if let Ok(text) = std::fs::read_to_string(dir.join(FILE))
        && let Some(ix) = Index::read(&text, &stamp)
    {
        progress(stems.len(), stems.len());
        return Ok(ix);
    }
    let ix = build(root, progress)?;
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
#[derive(Default)]
pub struct Job {
    done: AtomicUsize,
    total: AtomicUsize,
    finished: AtomicBool,
    result: Mutex<Option<Result<Index, String>>>,
}

/// The Index as the app holds it.
#[derive(Default)]
pub struct GraphState {
    /// The tree the Index (or the running job) is for.
    root: Option<PathBuf>,
    index: Option<Arc<Index>>,
    job: Option<Arc<Job>>,
    error: Option<String>,
}

/// The Index is not ready: `index_status` says how far it is.
#[derive(Debug)]
pub struct NotReady(pub Value);

impl App {
    /// Start reading or building the Index of the tags tree, unless it is
    /// current or running. A tree that is not there is no Index.
    pub fn start_index(&mut self) {
        let root = self.tags_root();
        if self.graph.root.as_ref() != Some(&root) {
            self.graph = GraphState::default();
        }
        if self.graph.index.is_some() || self.graph.job.is_some() || self.graph.error.is_some() {
            return;
        }
        if !root.join("maps").is_dir() {
            return;
        }
        let dir = self.data_root().join("workspace").join("index");
        let job = Arc::new(Job::default());
        self.graph.root = Some(root.clone());
        self.graph.job = Some(job.clone());
        std::thread::spawn(move || {
            let r = load_or_build(&root, &dir, &|d, t| {
                job.done.store(d, Ordering::Relaxed);
                job.total.store(t, Ordering::Relaxed);
            });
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

    /// The tree changed: the Index is read again.
    pub fn invalidate_index(&mut self) {
        self.graph = GraphState::default();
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
            Some(Ok(ix)) => self.graph.index = Some(Arc::new(ix)),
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

    /// How a tag is shared, for the lines that say what an edit or a drop
    /// touches: `This map only` when `map` alone holds it, else `shared by
    /// N maps`. None while the Index is not ready or does not list it.
    pub fn sharing_text(&self, key: &TagKey, map: Option<&str>) -> Option<String> {
        let maps = self.index_now()?.reach(&Address::tag(key))?;
        Some(match (maps.as_slice(), map) {
            ([only], Some(map)) if only == map => "This scenario only".to_owned(),
            ([only], _) => format!("only in {only}"),
            (many, _) => format!("shared by {} maps", many.len()),
        })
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
                "tags": ix.reach.keys().map(|(k, _)| k).collect::<BTreeSet<_>>().len(),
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

#[cfg(test)]
pub(crate) mod tests;
