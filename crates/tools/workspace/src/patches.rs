//! Scoped patches (docs/tools/workspace/tag-workspace.md, "Patches"): every edit
//! a package holds is one record in `patches.yaml`, each with its own `maps`,
//! `id`, `label` and `on`. This module is the pure side: the record, the
//! file, the scope resolved against the maps of a tree, what a patch does
//! on each map (applies, is skipped by its guard, or lacks the tag), the
//! lowering of the patches that apply to the package items the build
//! already reads, and the receipt that lists them per map.
//!
//! ```yaml
//! - id: p-0001
//!   label: BR fires faster
//!   tag: 'weap:objects\weapons\rifle\battle_rifle\battle_rifle'
//!   maps: multiplayer            # all | multiplayer | campaign | [lockout, midship]
//!   on: true
//!   set:
//!     - {path: "barrels[0].rounds_per_second.upper", from: 8.0, value: 10.0}
//! ```
//!
//! # Ops
//!
//! | Op | Lowers to | Guard |
//! |---|---|---|
//! | `set` | an `edits` item of one entry, `maps` the maps that apply; a line may also be raw bytes at an offset (`+0x14`) or a data payload (`#data`, [`crate::edit`]) | each line's `from`, read from the variant the map holds (hex bytes, or the payload's SHA-256) |
//! | `block` | an `edits` item of one entry: `add`, `remove` and `move` lines | none |
//! | `raw` | the `bitmap`, `sound` or `model` item of the tag's group; a `bitmap`'s `like` is the image it replaces, its `inputs` the patch's; a `.mouth.yaml` source gives a sound mouths and leaves its audio | `was`: a `bitmap` item's own `was`, the hash of the bitmap it was painted over; on the other two the item's `replaces`, which their builders refuse by name |
//! | `new` | a `tag` item; with `like`, the item's file is derived (`like: <tag>`), so the copy is a new tag over the tag it copies; a `.glb` source on an `hlmt` or `vehi` is a `model` item | none |
//! | `take` | a `tag` item whose file is `take: <map>` (derived): the project build adds the tag and what it reaches that the map lacks | a Halo 2 donor map holds the tag as main content, a converted donor level ([`World::donors`]) holds it cleanly; a map that holds it is skipped |
//!
//! A `raw` patch scoped to some maps replaces the tag in those maps only:
//! each map is built from its own file, so a resource the other maps share
//! stays the shared pointer there, and the chosen maps hold their own copy
//! (`onto_retail`'s local raws; `Report::added` and `changed` per map).
//!
//! # Scope
//!
//! `maps` is a class word or a list of map names ([`Maps`]). `all` is every
//! map that holds the tag. `multiplayer`, `campaign`, `mainmenu` and
//! `shared` are the maps of that class, and a map of the class that lacks the
//! tag is counted as lacking, never given the tag quietly. A list names its
//! maps, and one that lacks the tag is counted the same way.
use std::collections::{BTreeMap, BTreeSet};

use content::package::{Item, Kind, MapScope, Maps};
use serde::{Deserialize, Serialize};
use tags::repo::TagKey;

use crate::edit::{BlockLine, SetLine, TagEdit, edits_text};
use crate::edit::parse_group_ref;
use crate::edits::parse_key;

/// The patch list's file in a package.
pub const FILE: &str = "patches.yaml";
/// The folder of the files the lowering writes (`patches/<id>.yaml`): an
/// item whose source is under it is derived, and rebuilt from the list.
pub const DIR: &str = "patches";

fn yes() -> bool {
    true
}

/// `raw`: replace pixels, samples or vertices from a file of the package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawOp {
    /// The image of a bitmap the source replaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<u32>,
    /// The source, in the package.
    pub source: String,
    /// More files of the package the builder reads with it: a bitmap's
    /// smaller copies ([`crate::stored_picture`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    /// The asset hash of what it replaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
}

/// `new`: a tag no map has, built from a source or `like` another tag. A
/// `.glb` source is a mesh file brought in as a model of its own (`hlmt`),
/// or a mesh with a document that compiles into a vehicle (`vehi`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewOp {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
}

impl NewOp {
    /// Whether it is a mesh file, which becomes a model and all it is made of.
    pub fn is_mesh(&self) -> bool {
        self.like.is_none() && self.source.ends_with(".glb")
    }
}

/// `take`: a tag and what it reaches, from a map that has it. The package
/// holds the key and the variant's hash, never the disc's bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeOp {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// A converted vehicle's physics: the Halo 2 vehicle (`vehi:<path>`)
    /// whose drive it runs. Its own game's when it is not named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<String>,
}

/// One patch.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    /// `p-0001`: stable; the Patches list and the receipt name it.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `<group>:<path>`.
    pub tag: String,
    #[serde(default)]
    pub maps: Maps,
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block: Vec<BlockLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set: Vec<SetLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<RawOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<NewOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<TakeOp>,
}

/// What a patch does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OpKind {
    Set,
    Block,
    Raw,
    New,
    Take,
}

impl OpKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Block => "block",
            Self::Raw => "raw",
            Self::New => "new",
            Self::Take => "take",
        }
    }
}

impl Patch {
    /// A `set` patch of one line.
    pub fn set(id: &str, tag: &str, maps: Maps, line: SetLine) -> Self {
        Self {
            id: id.to_owned(),
            label: None,
            tag: tag.to_owned(),
            maps,
            on: true,
            block: Vec::new(),
            set: vec![line],
            raw: None,
            new: None,
            take: None,
        }
    }

    /// "New from this": a copy of tag `like` (`<group>:<path>`) under
    /// `to_path`, in the same group, as a `new` patch whose file the
    /// lowering derives.
    pub fn new_from(id: &str, like: &str, to_path: &str, maps: Maps) -> Result<Self, String> {
        parse_group_ref(like)?;
        let group = like.split(':').next().unwrap_or_default();
        let to = to_path.trim().replace('/', "\\");
        if to.is_empty() {
            return Err("the new tag needs a path".into());
        }
        if like.split_once(':').is_some_and(|(_, p)| p == to) {
            return Err(format!("{like} is the tag to copy: the copy needs another path"));
        }
        Ok(Self {
            id: id.to_owned(),
            label: None,
            tag: format!("{group}:{to}"),
            maps,
            on: true,
            block: Vec::new(),
            set: Vec::new(),
            raw: None,
            new: Some(NewOp {
                source: derived_tag_source(id, group),
                like: Some(like.to_owned()),
            }),
            take: None,
        })
    }

    /// Install the mesh file `source` as a model (`hlmt:<path>`) or compile
    /// the vehicle document in it (`vehi:<path>`).
    pub fn bring(id: &str, tag: &str, source: &str, maps: Maps) -> Result<Self, String> {
        let made = Self {
            id: id.to_owned(),
            label: None,
            tag: tag.to_owned(),
            maps,
            on: true,
            block: Vec::new(),
            set: Vec::new(),
            raw: None,
            new: Some(NewOp { source: source.to_owned(), like: None }),
            take: None,
        };
        if !made.new.as_ref().is_some_and(NewOp::is_mesh) {
            return Err(format!("{source} is not a .glb"));
        }
        made.check()?;
        Ok(made)
    }

    /// "Bring into": tag `tag` taken from map `from`, which holds it as its
    /// main content (`hash` names a variant otherwise).
    pub fn take(id: &str, tag: &str, from: &str, hash: Option<String>, maps: Maps) -> Result<Self, String> {
        parse_group_ref(tag)?;
        if from.trim().is_empty() {
            return Err("take names no map to take from".into());
        }
        Ok(Self {
            id: id.to_owned(),
            label: None,
            tag: tag.to_owned(),
            maps,
            on: true,
            block: Vec::new(),
            set: Vec::new(),
            raw: None,
            new: None,
            take: Some(TakeOp {
                from: from.trim().to_owned(),
                hash,
                drive: None,
            }),
        })
    }

    /// The op the patch holds: exactly one kind of line.
    pub fn op(&self) -> Result<OpKind, String> {
        let held: Vec<OpKind> = [
            (!self.set.is_empty(), OpKind::Set),
            (!self.block.is_empty(), OpKind::Block),
            (self.raw.is_some(), OpKind::Raw),
            (self.new.is_some(), OpKind::New),
            (self.take.is_some(), OpKind::Take),
        ]
        .into_iter()
        .filter_map(|(h, k)| h.then_some(k))
        .collect();
        match held[..] {
            [one] => Ok(one),
            [] => Err(format!("patch {}: it holds no op (set, block, raw, new or take)", self.id)),
            _ => Err(format!(
                "patch {}: it holds {}: one patch is one op",
                self.id,
                held.iter().map(|k| k.word()).collect::<Vec<_>>().join(" and ")
            )),
        }
    }

    /// The tag it changes.
    pub fn key(&self) -> Result<TagKey, String> {
        parse_key(&self.tag).map_err(|e| format!("patch {}: {e}", self.id))
    }

    /// Whether the change can reach a running game at once (`live`) or
    /// needs the map reloaded (`reload`). A field write is live; a list
    /// change on a scenario (a placement) is live; the rest reload
    /// (docs/apps/studio/realtime-edits.md, "What is live and what is not").
    pub fn effect(&self) -> &'static str {
        match self.op() {
            Ok(OpKind::Set) => "live",
            Ok(OpKind::Block) if self.tag.starts_with("scnr:") => "live",
            _ => "reload",
        }
    }

    /// `maps` in words: the class, or the names.
    pub fn maps_word(&self) -> String {
        maps_word(&self.maps)
    }

    /// Whether the patch reaches `map`, of class `class` when known.
    pub fn reaches(&self, map: &str, class: Option<MapScope>) -> bool {
        match &self.maps {
            Maps::Scope(MapScope::All) => true,
            Maps::Scope(s) => class.is_none_or(|c| c == *s),
            Maps::Names(n) => n.iter().any(|n| n.eq_ignore_ascii_case(map)),
        }
    }

    /// The patch's own checks: an id, a tag, one op, the lines whole.
    pub fn check(&self) -> Result<(), String> {
        if !plain_id(&self.id) {
            return Err(format!(
                "patch id {:?} is not letters, digits and '-' (like p-0001)",
                self.id
            ));
        }
        let (group, _) = parse_group_ref(&self.tag).map_err(|e| format!("patch {}: {e}", self.id))?;
        let op = self.op()?;
        if let Maps::Names(n) = &self.maps
            && n.is_empty()
        {
            return Err(format!("patch {}: maps lists no map", self.id));
        }
        if let Some(like) = self.new.as_ref().and_then(|n| n.like.as_ref()) {
            let (g, _) = parse_group_ref(like).map_err(|e| format!("patch {}: like: {e}", self.id))?;
            if g != group {
                return Err(format!("patch {}: a copy is a tag of the group it copies", self.id));
            }
        }
        if self.new.as_ref().is_some_and(NewOp::is_mesh) && !matches!(&group.0, b"hlmt" | b"vehi") {
            return Err(format!("patch {}: give the mesh a model (hlmt) or vehicle (vehi) tag. Its tag is {}", self.id, self.tag));
        }
        if let Some(take) = &self.take {
            if take.from.trim().is_empty() {
                return Err(format!("patch {}: take names no map", self.id));
            }
            if let Some(drive) = &take.drive {
                let vehi = map::FourCC(*b"vehi");
                let (of, _) = parse_group_ref(drive).map_err(|e| format!("patch {}: drive: {e}", self.id))?;
                if of != vehi || group != vehi {
                    return Err(format!("patch {}: `drive` puts a vehicle on a vehicle's physics", self.id));
                }
            }
        }
        if op == OpKind::Raw {
            let ok = [b"bitm", b"snd!", b"mode"].iter().any(|g| **g == group.0);
            if !ok {
                return Err(format!(
                    "patch {}: raw replaces pixels, samples or vertices: {} is not a bitm, snd! or mode",
                    self.id, self.tag
                ));
            }
            if group.0 != *b"bitm" && self.raw.as_ref().is_some_and(|r| !r.inputs.is_empty()) {
                return Err(format!("patch {}: only a bitm's raw has `inputs`", self.id));
            }
        }
        Ok(())
    }
}

/// A `maps` value in words.
pub fn maps_word(maps: &Maps) -> String {
    match maps {
        Maps::Scope(s) => s.word().to_owned(),
        Maps::Names(n) => n.join(", "),
    }
}

/// The file a derived `new` or `take` patch writes: `patches/<id>.<group>.yaml`
/// (the group is the file's second extension, as a `tag` item reads it).
pub fn derived_tag_source(id: &str, group: &str) -> String {
    format!("{DIR}/{id}.{group}.yaml")
}

fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The next unused id: `p-0001`, `p-0002`, ... after the largest in `list`.
pub fn next_id(list: &[Patch]) -> String {
    let top = list
        .iter()
        .filter_map(|p| p.id.strip_prefix("p-")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("p-{:04}", top + 1)
}

/// A package's `patches.yaml`, checked: each patch whole, ids unique.
pub fn parse(text: &str) -> Result<Vec<Patch>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let list: Vec<Patch> = serde_yaml_ng::from_str(text).map_err(|e| format!("{FILE}: {e}"))?;
    let mut seen = BTreeSet::new();
    for p in &list {
        p.check()?;
        if !seen.insert(p.id.as_str()) {
            return Err(format!("{FILE}: the id {} is used twice", p.id));
        }
    }
    Ok(list)
}

/// The list as `patches.yaml`'s text; no patches is the empty text.
pub fn text(list: &[Patch]) -> Result<String, String> {
    if list.is_empty() {
        return Ok(String::new());
    }
    serde_yaml_ng::to_string(list).map_err(|e| e.to_string())
}

// ---- scope -----------------------------------------------------------------

/// A map as scope resolution sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapInfo {
    pub class: MapScope,
    /// Each tag the map holds and the variant (file) it reads: `None` is the
    /// main file.
    pub tags: BTreeMap<TagKey, Option<String>>,
}

/// Every map of the tree, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct World {
    pub maps: BTreeMap<String, MapInfo>,
    /// Converted levels a take may name as its donor, by map name
    /// (`halo3_guardian`), each with the tags it holds cleanly
    /// ([`crate::donor`]). A patch never applies to one: no scope names it.
    pub donors: BTreeMap<String, BTreeSet<TagKey>>,
    /// Named onto projects resolve through their base only when named explicitly.
    pub forks: BTreeMap<String, String>,
}

impl World {
    /// The tags the converted level `name` (any case) holds, when a donor.
    fn donor(&self, name: &str) -> Option<&BTreeSet<TagKey>> {
        self.donors
            .get(name)
            .or_else(|| self.donors.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
    }

    fn find(&self, name: &str) -> Option<(&String, &MapInfo)> {
        self.maps
            .get_key_value(name)
            .or_else(|| self.maps.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)))
    }

    fn info(&self, name: &str) -> Option<&MapInfo> {
        self.maps.get(name).or_else(|| {
            self.forks.iter()
                .find(|(fork, _)| fork.eq_ignore_ascii_case(name))
                .and_then(|(_, base)| self.find(base))
                .map(|(_, info)| info)
        })
    }

    /// The maps `maps` names, whether or not they hold a tag.
    pub fn in_scope(&self, maps: &Maps) -> Vec<String> {
        match maps {
            Maps::Scope(MapScope::All) => self.maps.keys().cloned().collect(),
            Maps::Scope(s) => self
                .maps
                .iter()
                .filter(|(_, m)| m.class == *s)
                .map(|(k, _)| k.clone())
                .collect(),
            Maps::Names(n) => {
                let mut out: Vec<String> = Vec::new();
                for name in n {
                    let at = self.find(name).map(|(k, _)| k)
                        .or_else(|| self.forks.keys().find(|k| k.eq_ignore_ascii_case(name)))
                        .unwrap_or(name).clone();
                    if !out.contains(&at) {
                        out.push(at);
                    }
                }
                out
            }
        }
    }
}

/// What a patch does on one map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", content = "why", rename_all = "lowercase")]
pub enum Outcome {
    Applies,
    /// The guard failed, or the op is not built: the map keeps its value.
    Skipped(String),
    /// The map does not hold the tag.
    Lacks,
}

/// A patch's maps, each with its outcome, computed before anything is
/// written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub maps: BTreeMap<String, Outcome>,
    /// Retail variants of the tag among the maps that hold it.
    pub variants: usize,
}

/// What the guard says of a `set` line on a variant: `Ok(None)` when its
/// `from` holds, `Ok(Some(text))` with the field's own value when not.
pub type Guard<'a> =
    dyn FnMut(&TagKey, Option<&str>, &SetLine) -> Result<Option<String>, String> + 'a;

impl Resolution {
    pub fn applying(&self) -> Vec<String> {
        self.pick(|o| matches!(o, Outcome::Applies))
    }

    pub fn skipped(&self) -> Vec<(String, String)> {
        self.maps
            .iter()
            .filter_map(|(m, o)| match o {
                Outcome::Skipped(why) => Some((m.clone(), why.clone())),
                _ => None,
            })
            .collect()
    }

    pub fn lacking(&self) -> Vec<String> {
        self.pick(|o| matches!(o, Outcome::Lacks))
    }

    fn pick(&self, f: impl Fn(&Outcome) -> bool) -> Vec<String> {
        self.maps
            .iter()
            .filter(|(_, o)| f(o))
            .map(|(m, _)| m.clone())
            .collect()
    }

    /// The maps that hold the tag and are chosen: those that apply and those
    /// the guard skips.
    pub fn total(&self) -> usize {
        self.maps
            .values()
            .filter(|o| !matches!(o, Outcome::Lacks))
            .count()
    }

    /// The count line of the picker and the patch row: `21 of 23, skipped
    /// 05a, 05b: was 6.0, not in 3 maps`.
    pub fn summary(&self) -> String {
        let applies = self.applying().len();
        let mut s = format!("{applies} of {}", self.total());
        if self.variants > 1 {
            s.push_str(&format!(", {} variants", self.variants));
        }
        let skipped = self.skipped();
        if let Some((_, why)) = skipped.first() {
            let names: Vec<&str> = skipped.iter().map(|(m, _)| m.as_str()).collect();
            s.push_str(&format!(", skipped {}: {why}", names.join(", ")));
        }
        let lacks = self.lacking().len();
        if lacks > 0 {
            s.push_str(&format!(
                ", not in {lacks} {}",
                if lacks == 1 { "map" } else { "maps" }
            ));
        }
        s
    }
}

/// The tags the `new` patches of a list add, each with the maps that get it.
/// A later patch of the list changes one as it changes a map's own tag.
#[derive(Debug, Clone, Default)]
pub struct Made {
    tags: BTreeMap<TagKey, BTreeSet<String>>,
    /// The paths of the models brought in as mesh files, whose tags are told
    /// by where they are ([`Made::of_mesh`]).
    meshes: BTreeMap<String, BTreeSet<String>>,
}

impl Made {
    /// What `patch`, resolved as `res`, adds to the maps it applies to.
    pub fn note(&mut self, patch: &Patch, res: &Resolution) -> Result<(), String> {
        if patch.on && patch.op()? == OpKind::New {
            let key = patch.key()?;
            if patch.new.as_ref().is_some_and(NewOp::is_mesh) {
                self.meshes.entry(key.path.clone()).or_default().extend(res.applying());
            }
            self.tags.entry(key).or_default().extend(res.applying());
        }
        Ok(())
    }

    fn holds(&self, key: &TagKey, map: &str) -> bool {
        self.tags.get(key).is_some_and(|maps| maps.contains(map))
            || self.meshes.iter().any(|(path, maps)| maps.contains(map) && Self::of_mesh(key, path))
    }

    /// Whether `key` is one of the tags the model at `path` is made of: its
    /// shapes at the path, and the picture and shader of a material under it.
    fn of_mesh(key: &TagKey, path: &str) -> bool {
        match &key.group.0 {
            b"mode" | b"coll" | b"phmo" | b"hlmt" => key.path == path,
            b"bitm" | b"shad" => key.path.strip_prefix(path).and_then(|r| r.strip_prefix('\\')).is_some_and(|name| !name.contains('\\')),
            _ => false,
        }
    }
}

/// `patch` over `world`, whose tags are the maps' own ([`resolve_after`]).
pub fn resolve(patch: &Patch, world: &World, guard: &mut Guard<'_>) -> Result<Resolution, String> {
    resolve_after(patch, world, &Made::default(), guard)
}

/// `patch` over `world` and the tags `made` before it in its list: the
/// outcome on each map the scope names. Reads each variant's guard once. A
/// tag the list makes has no disc value to guard: the build checks its lines.
pub fn resolve_after(patch: &Patch, world: &World, made: &Made, guard: &mut Guard<'_>) -> Result<Resolution, String> {
    let op = patch.op()?;
    let key = patch.key()?;
    let mut out = BTreeMap::new();
    let mut variants: BTreeSet<Option<String>> = BTreeSet::new();
    let chosen = world.in_scope(&patch.maps);
    match op {
        OpKind::New => {
            // A tag no map has: every chosen map that exists gets it.
            for m in &chosen {
                let o = if world.info(m).is_some() {
                    Outcome::Applies
                } else {
                    Outcome::Lacks
                };
                out.insert(m.clone(), o);
            }
        }
        OpKind::Take => {
            let take = patch.take.as_ref().expect("op is take");
            // A Halo 2 donor must hold the tag as its main content (the
            // build reads the tree's main file); a converted level gives the
            // copy it reads (`crate::donor`).
            let refusal = match world.find(&take.from).map(|(_, i)| i.tags.get(&key)) {
                None => match world.donor(&take.from) {
                    Some(held) if held.contains(&key) => None,
                    Some(_) => Some(format!(
                        "converted level {} does not hold it cleanly",
                        take.from
                    )),
                    None => Some(format!("no map {}", take.from)),
                },
                Some(None) => Some(format!("{} does not hold it", take.from)),
                Some(Some(Some(v))) => Some(format!(
                    "{} holds a variant of it ({v}): only main content is taken",
                    take.from
                )),
                Some(Some(None)) => None,
            };
            for m in &chosen {
                let o = match (world.info(m), &refusal) {
                    (None, _) => Outcome::Lacks,
                    (Some(_), Some(why)) => Outcome::Skipped(why.clone()),
                    (Some(i), None) if i.tags.contains_key(&key) => {
                        Outcome::Skipped("the map holds it already".to_owned())
                    }
                    (Some(_), None) => Outcome::Applies,
                };
                out.insert(m.clone(), o);
            }
        }
        OpKind::Set | OpKind::Block | OpKind::Raw => {
            let all = matches!(patch.maps, Maps::Scope(MapScope::All));
            let mut verdicts: BTreeMap<Option<String>, Option<String>> = BTreeMap::new();
            for m in &chosen {
                let held = world.info(m).and_then(|i| i.tags.get(&key));
                let Some(variant) = held else {
                    if made.holds(&key, m) {
                        variants.insert(None);
                        out.insert(m.clone(), Outcome::Applies);
                        continue;
                    }
                    // `all` is every map that has it: a map without it is not counted.
                    if !all {
                        out.insert(m.clone(), Outcome::Lacks);
                    }
                    continue;
                };
                variants.insert(variant.clone());
                if !verdicts.contains_key(variant) {
                    let mut skip = None;
                    if op == OpKind::Set {
                        for line in &patch.set {
                            match guard(&key, variant.as_deref(), line) {
                                Ok(None) => {}
                                Ok(Some(text)) => {
                                    skip = Some(format!("was {text}"));
                                    break;
                                }
                                Err(e) => {
                                    skip = Some(e);
                                    break;
                                }
                            }
                        }
                    }
                    verdicts.insert(variant.clone(), skip);
                }
                let o = match &verdicts[variant] {
                    None => Outcome::Applies,
                    Some(why) => Outcome::Skipped(why.clone()),
                };
                out.insert(m.clone(), o);
            }
        }
    }
    Ok(Resolution {
        maps: out,
        variants: variants.len(),
    })
}

// ---- lowering and the receipt -------------------------------------------------

/// The files and items the patches that apply lower to.
#[derive(Debug, Clone, Default)]
pub struct Lowered {
    /// `patches/<id>.yaml`, by path in the package.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The derived items, in patch order.
    pub items: Vec<Item>,
}

/// One patch skipped on a map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skip {
    pub patch: String,
    pub why: String,
}

/// What the build gets for one map.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MapReceipt {
    /// Patch ids that apply, in order.
    pub applies: Vec<String>,
    pub skips: Vec<Skip>,
    /// Patch ids whose tag the map lacks.
    pub lacks: Vec<String>,
}

/// A build receipt: per map, the patches that apply and those skipped, and
/// the patches that are off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Receipt {
    pub maps: BTreeMap<String, MapReceipt>,
    pub off: Vec<String>,
}

/// The package source a patch lowers to.
pub fn derived_source(id: &str) -> String {
    format!("{DIR}/{id}.yaml")
}

/// Whether an item is one the lowering made.
pub fn is_derived(item: &Item) -> bool {
    item.source
        .as_deref()
        .is_some_and(|s| s.strip_prefix(DIR).is_some_and(|r| r.starts_with('/')))
}

/// Whether `item` is one the lowering of `list` makes: a derived file's
/// item, or the item of a `raw` or `new` patch's source.
pub fn is_lowered(list: &[Patch], item: &Item) -> bool {
    is_derived(item) || list.iter().any(|patch| lowers_to(patch, item))
}

/// Whether one patch produces the item's source.
pub fn lowers_to(patch: &Patch, item: &Item) -> bool {
    let Some(source) = item.source.as_deref() else { return false };
    match patch.op() {
        Ok(OpKind::Set | OpKind::Block) => source == derived_source(&patch.id),
        Ok(OpKind::Raw) => patch.raw.as_ref().is_some_and(|r| source == r.source),
        Ok(OpKind::New) => patch.new.as_ref().is_some_and(|n| source == n.source),
        Ok(OpKind::Take) => patch.tag.split_once(':').is_some_and(|(group, _)| {
            source == derived_tag_source(&patch.id, group)
        }),
        Err(_) => false,
    }
}

fn raw_kind(tag: &str) -> Result<Kind, String> {
    let (group, _) = parse_group_ref(tag)?;
    match &group.0 {
        b"bitm" => Ok(Kind::Bitmap),
        b"snd!" => Ok(Kind::Sound),
        b"mode" => Ok(Kind::Model),
        _ => Err(format!("{tag}: raw is for bitm, snd! and mode")),
    }
}

/// The tag path of `group:path`.
fn path_of(tag: &str) -> Result<String, String> {
    Ok(parse_group_ref(tag)?.1)
}

/// Resolve every patch that is on and lower what applies; the receipt says
/// what each map gets. One refusal names the patch.
pub fn lower(
    list: &[Patch],
    world: &World,
    guard: &mut Guard<'_>,
) -> Result<(Lowered, Receipt), String> {
    let mut out = Lowered::default();
    let mut receipt = Receipt::default();
    let mut made = Made::default();
    for p in list {
        if !p.on {
            receipt.off.push(p.id.clone());
            continue;
        }
        let res = resolve_after(p, world, &made, guard)?;
        made.note(p, &res)?;
        for (m, o) in &res.maps {
            let r = receipt.maps.entry(m.clone()).or_default();
            match o {
                Outcome::Applies => r.applies.push(p.id.clone()),
                Outcome::Skipped(why) => r.skips.push(Skip {
                    patch: p.id.clone(),
                    why: why.clone(),
                }),
                Outcome::Lacks => r.lacks.push(p.id.clone()),
            }
        }
        let names = res.applying();
        if names.is_empty() {
            continue;
        }
        let maps = Maps::Names(names);
        let item = |kind: Kind, source: String, tag: Option<String>, replaces: Option<String>| Item {
            kind,
            source: Some(source),
            inputs: Vec::new(),
            tag,
            maps: maps.clone(),
            replaces,
            was: None,
            like: None,
            preset: None,
        };
        match p.op()? {
            OpKind::Set | OpKind::Block => {
                let source = derived_source(&p.id);
                let entry = TagEdit {
                    tag: p.tag.clone(),
                    was: None,
                    block: p.block.clone(),
                    set: p.set.clone(),
                };
                let body = edits_text(&[entry])?;
                out.files.insert(source.clone(), body.into_bytes());
                out.items
                    .push(item(Kind::Edits, source, Some(p.tag.clone()), None));
            }
            OpKind::Raw => {
                let raw = p.raw.as_ref().expect("op is raw");
                let kind = raw_kind(&p.tag)?;
                // A picture changes one image of its bitmap and leaves the
                // others, so it is a change to the asset, not a whole one
                // in its place.
                let picture = kind == Kind::Bitmap;
                let mut made = item(
                    kind,
                    raw.source.clone(),
                    Some(path_of(&p.tag)?),
                    raw.was.clone().filter(|_| !picture),
                );
                if picture {
                    made.was.clone_from(&raw.was);
                    made.like = Some(raw.image.unwrap_or(0));
                    made.inputs.clone_from(&raw.inputs);
                }
                out.items.push(made);
            }
            OpKind::New => {
                let new = p.new.as_ref().expect("op is new");
                if let Some(like) = &new.like
                    && new.source.strip_prefix(DIR).is_some_and(|r| r.starts_with('/'))
                {
                    out.files
                        .insert(new.source.clone(), format!("like: '{like}'\n").into_bytes());
                }
                let kind = if new.is_mesh() { Kind::Model } else { Kind::Tag };
                let tag = if new.is_mesh() && p.key()?.group.0 == *b"vehi" {
                    format!("vehi:{}", path_of(&p.tag)?)
                } else {
                    path_of(&p.tag)?
                };
                out.items.push(item(kind, new.source.clone(), Some(tag), None));
            }
            OpKind::Take => {
                let take = p.take.as_ref().expect("op is take");
                let group = p.tag.split(':').next().unwrap_or_default();
                let source = derived_tag_source(&p.id, group);
                let mut body = format!("take: '{}'\n", take.from);
                if let Some(h) = &take.hash {
                    body.push_str(&format!("hash: '{h}'\n"));
                }
                if let Some(d) = &take.drive {
                    body.push_str(&format!("drive: '{d}'\n"));
                }
                out.files.insert(source.clone(), body.into_bytes());
                out.items
                    .push(item(Kind::Tag, source, Some(path_of(&p.tag)?), None));
            }
        }
    }
    Ok((out, receipt))
}

// ---- the preflight of a package that was sent ---------------------------------

/// What a package's patches would do over a tree's maps, before the package
/// is turned on (docs/tools/workspace/tag-workspace.md, "Packages"): per map the
/// patches that apply, skip (their guard fails) or lack their tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Preflight {
    /// Patches that are on.
    pub patches: usize,
    /// Patches that are off.
    pub off: usize,
    /// Maps at least one patch applies to.
    pub maps_applied: usize,
    /// Maps where a guard fails: `(map, patch, why)`.
    pub skipped: Vec<(String, String, String)>,
    /// Maps that lack a tag a patch names: `(map, patch)`.
    pub lacking: Vec<(String, String)>,
    pub receipt: Receipt,
    /// `2 patches, 14 maps, every guard holds`.
    pub summary: String,
}

/// `list` over `world`: the receipt of what each map would get, in words.
pub fn preflight(list: &[Patch], world: &World, guard: &mut Guard<'_>) -> Result<Preflight, String> {
    let (_, receipt) = lower(list, world, guard)?;
    let on = list.iter().filter(|p| p.on).count();
    let maps_applied = receipt.maps.values().filter(|m| !m.applies.is_empty()).count();
    let mut skipped = Vec::new();
    let mut lacking = Vec::new();
    for (map, r) in &receipt.maps {
        for s in &r.skips {
            skipped.push((map.clone(), s.patch.clone(), s.why.clone()));
        }
        for id in &r.lacks {
            lacking.push((map.clone(), id.clone()));
        }
    }
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut summary = format!("{}, {}", count(on, "patch", "patches"), count(maps_applied, "map", "maps"));
    if skipped.is_empty() {
        summary.push_str(", every guard holds");
    } else {
        let mut names: Vec<&str> = skipped.iter().map(|(m, _, _)| m.as_str()).collect();
        names.dedup();
        let (_, _, why) = &skipped[0];
        summary.push_str(&format!(", skipped {}: {why}", names.join(", ")));
    }
    if !lacking.is_empty() {
        let mut names: Vec<&str> = lacking.iter().map(|(m, _)| m.as_str()).collect();
        names.dedup();
        summary.push_str(&format!(", the tag is not in {}", count(names.len(), "map", "maps")));
    }
    Ok(Preflight {
        patches: on,
        off: list.len() - on,
        maps_applied,
        skipped,
        lacking,
        receipt,
        summary,
    })
}

// ---- the window's journal -------------------------------------------------

/// The window's edit lines said over `list`: a line the document now holds
/// updates or makes a `set` patch; a line the document wrote to this list
/// (`owns`, by tag and field path) that it no longer holds (an undo to the
/// file's bytes) takes its patch out. Lines the document did not write stay,
/// also on a tag it changed: another package's or another session's line is
/// never removed by an edit of a neighbouring field. Only patches that reach
/// `open_map` are the document's; other patches stay as they are. `maps_for`
/// is the scope a new patch takes (the strip's), and `reaches` whether a
/// patch's `maps` reaches the open map. Answers whether anything changed.
pub fn journal(
    list: &mut Vec<Patch>,
    owns: &dyn Fn(&str, &str) -> bool,
    now: &[TagEdit],
    reaches: &dyn Fn(&Maps) -> bool,
    maps_for: &dyn Fn(&str) -> Maps,
) -> bool {
    let before = text(list).unwrap_or_default();
    let lines_of = |tag: &str, path: &str| -> Option<SetLine> {
        now.iter()
            .filter(|e| e.tag == tag)
            .flat_map(|e| e.set.iter())
            .find(|l| l.path == path)
            .cloned()
    };
    let mut emptied = BTreeSet::new();
    for p in list.iter_mut() {
        let plain = p.block.is_empty() && p.raw.is_none() && p.new.is_none() && p.take.is_none();
        if !plain || p.set.is_empty() || !reaches(&p.maps) {
            continue;
        }
        let tag = p.tag.clone();
        p.set.retain(|l| lines_of(&tag, &l.path).is_some() || !owns(&tag, &l.path));
        if p.set.is_empty() {
            emptied.insert(p.id.clone());
        }
        for l in &mut p.set {
            if let Some(n) = lines_of(&tag, &l.path) {
                l.value = n.value;
                if l.from.is_none() {
                    l.from = n.from;
                }
            }
        }
    }
    list.retain(|p| !emptied.contains(&p.id));
    for e in now {
        for l in &e.set {
            let held = list.iter().any(|p| {
                p.tag == e.tag
                    && p.block.is_empty()
                    && reaches(&p.maps)
                    && p.set.iter().any(|x| x.path == l.path)
            });
            if !held {
                let id = next_id(list);
                list.push(Patch::set(&id, &e.tag, maps_for(&e.tag), l.clone()));
            }
        }
    }
    text(list).unwrap_or_default() != before
}

/// Where [`file_draft`] put each line: `(tag, path, patch id)` for a `set`
/// line, `(tag, patch id)` for a tag's `block` lines (one patch per tag
/// and Save), and the `(tag, path)` resets it took out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filed {
    pub sets: Vec<(String, String, String)>,
    pub blocks: Vec<(String, String)>,
    pub reset: Vec<(String, String)>,
}

/// A Save of a draft into `list` (docs/apps/studio/editor-tags.md, "The
/// document"): each tag's `block` lines, relative to what the packages
/// already give, become one new `block` patch appended to the list (so it
/// applies after the patches it builds on, and before the `set` patches
/// made after it); each `set` line (fields, `+0x` bytes, `#data`
/// payloads) updates the plain `set` patch of the list that holds its
/// field over the open map (`reaches`), or makes a new one scoped
/// `maps_for`; for a tag with block lines, only a patch after its block
/// patch, since the line's index is after them. `resets` are fields the draft took back to the disc's
/// value: their lines in plain `set` patches over the open map come out,
/// and a patch left with none goes.
pub fn file_draft(
    list: &mut Vec<Patch>,
    now: &[TagEdit],
    resets: &[(String, String)],
    reaches: &dyn Fn(&Maps) -> bool,
    maps_for: &dyn Fn(&str) -> Maps,
) -> Filed {
    let mut out = Filed::default();
    let plain = |p: &Patch| p.block.is_empty() && p.raw.is_none() && p.new.is_none() && p.take.is_none();
    for e in now {
        // With block lines, a `set` line's index is after them: it goes in
        // a patch after the block patch, never one that applies before.
        let mut after = 0;
        if !e.block.is_empty() {
            let id = next_id(list);
            list.push(Patch {
                id: id.clone(),
                label: None,
                tag: e.tag.clone(),
                maps: maps_for(&e.tag),
                on: true,
                block: e.block.clone(),
                set: Vec::new(),
                raw: None,
                new: None,
                take: None,
            });
            out.blocks.push((e.tag.clone(), id));
            after = list.len();
        }
        for l in &e.set {
            let held = list[after..].iter_mut().find(|p| {
                plain(p) && p.tag == e.tag && reaches(&p.maps) && p.set.iter().any(|x| x.path == l.path)
            });
            let id = match held {
                Some(p) => {
                    let x = p.set.iter_mut().find(|x| x.path == l.path).expect("found above");
                    x.value = l.value.clone();
                    if x.from.is_none() {
                        x.from = l.from.clone();
                    }
                    p.id.clone()
                }
                None => {
                    let id = next_id(list);
                    list.push(Patch::set(&id, &e.tag, maps_for(&e.tag), l.clone()));
                    id
                }
            };
            out.sets.push((e.tag.clone(), l.path.clone(), id));
        }
    }
    // After the new patches: an id a reset frees is never given again.
    if !resets.is_empty() {
        let mut emptied = BTreeSet::new();
        for p in list.iter_mut() {
            if !plain(p) || p.set.is_empty() || !reaches(&p.maps) {
                continue;
            }
            let tag = p.tag.clone();
            let before = p.set.len();
            p.set.retain(|l| {
                let gone = resets.iter().any(|(t, path)| *t == tag && *path == l.path);
                if gone {
                    out.reset.push((tag.clone(), l.path.clone()));
                }
                !gone
            });
            if p.set.is_empty() && before > 0 {
                emptied.insert(p.id.clone());
            }
        }
        list.retain(|p| !emptied.contains(&p.id));
    }
    out
}

/// Rewrite the `maps` of patch `id`; the edit is not redone.
pub fn rescope(list: &mut [Patch], id: &str, maps: Maps) -> Result<(), String> {
    if let Maps::Names(n) = &maps
        && n.is_empty()
    {
        return Err("maps lists no map".into());
    }
    let p = list
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("no patch {id:?}"))?;
    p.maps = maps;
    Ok(())
}

/// Take patch `id` out of the list and answer it: the maps return to what
/// the layers below give.
pub fn revert(list: &mut Vec<Patch>, id: &str) -> Result<Patch, String> {
    let at = list
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| format!("no patch {id:?}"))?;
    Ok(list.remove(at))
}

/// Turn patch `id` on or off.
pub fn toggle(list: &mut [Patch], id: &str, on: bool) -> Result<(), String> {
    list.iter_mut()
        .find(|p| p.id == id)
        .map(|p| p.on = on)
        .ok_or_else(|| format!("no patch {id:?}"))
}

/// A `maps` value from the API's words: a class word or a list of names.
pub fn maps_from_json(v: &serde_json::Value) -> Result<Maps, String> {
    serde_json::from_value::<Maps>(v.clone())
        .map_err(|e| e.to_string())
        .and_then(|m| match &m {
            Maps::Names(n) if n.is_empty() => Err("maps lists no map".to_owned()),
            _ => Ok(m),
        })
}
