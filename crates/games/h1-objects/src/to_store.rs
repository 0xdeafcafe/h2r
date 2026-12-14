//! Halo 1 objects into the tag store (docs/games/h1/asset-store.md, "Tag
//! paths", "Per asset, per level, per build", slice 4).
//!
//! [`to_store`] runs the [`Converter`] over the objects asked for and puts
//! what it built into a [`Store`] as `LooseTag`s under `halo1\`:
//!
//! | Converter output | In the store |
//! |---|---|
//! | a tree tag of an object group (`weap`, `proj`, `eqip`, `bipd`, `vehi`, `hlmt`, `coll`, `phmo`, `effe`, `jpt!`, particles, HUD, ...) | `halo1\<Halo 1 path>.<group>`, one file per key |
//! | a tree tag of an asset group (`bitm`, `mode`, `jmad`, `snd!`, `lsnd`, the shaders) | not stored here: the tags naming it hold its `halo1\` key and [`Report::assets`] lists it |
//! | a tree `bitm` no Halo 1 bitmap has the name of (a derived HUD copy: `<bitmap>_alpha_<aa>`, `<bitmap>_meter`, a zoom sprite), when a stored tag names it | `halo1\<name>.bitm`, with the tags that name it (no asset converter has its source), taking the inputs of the Halo 1 bitmap its name starts with |
//! | a generated `shad` an object names for a native Halo 1 shader | stored with the object, since the asset pass writes the native group instead |
//! | a `mode` selecting a texture override or per-material image | stored with the object, along with its selected `shad` instances and their single-image bitmaps |
//! | a reference to a tree tag | `Ref(halo1\<path>.<group>)` |
//! | a reference to a Halo 2 tag of the base | `Ref(<retail path>.<group>)`, listed in [`Report::templates`] |
//! | a `vehi` or `bipd`'s Halo 1 movement data | `halo1\<Halo 1 path>.h1mv`, named by the converted unit's mark (`h1_contract::physics::entry`); a unit the Halo 1 step cannot run has none, and its error is recorded against that key ([`Report::movement_errors`]) |
//!
//! A reference is never nulled or pointed at another tag to make a tag
//! convert: an object group nothing handles, a converter failure, a path
//! that is not a key, a fixup or a raw resource a loose tag cannot hold are
//! named errors ([`Error::Convert`], [`h1_store::Error::Unhandled`]),
//! recorded in the store's `errors.txt` for the map.
//!
//! Each stored key has its own inputs hash ([`h1_store::Inputs`]): the
//! converter version, the Halo 1 tags the key's source name finds (and every
//! tag they reference, by name, with addresses taken out), the Halo 2
//! templates the key names or was built on ([`Templates`]) and the base's
//! global tables. Two maps that hold the same object give the same hash,
//! so the second adds nothing.
//!
//! The old per-map entry points ([`crate::sandbox::Objects`],
//! [`Tree::install`]) are untouched; slice 7 deletes them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use h1_map::H1Map;
use h1_store::{Action, Inputs, InputsHash, Outcome, Source, Store, key};
use map::build::{Block, FixupKind, RawRef};
use map::{FourCC, TagId};
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, TagKey, TagRepo, TagSource, Tree as LooseTree, Value};

use crate::base::Base;
use crate::convert::{Converter, Tree, local_index};
use crate::fingerprint::SourceIndex;
use crate::{Error, Result};

/// The converter version, in every inputs hash. Raise it when a conversion
/// changes what it writes.
pub const CONVERTER: u32 = 53;

/// Groups of the tree whose tags are the asset converters' (slice 3): a
/// stored tag names them by key and does not hold them.
pub fn is_asset_group(g: FourCC) -> bool {
    matches!(&g.0, b"bitm" | b"mode" | b"mod2" | b"jmad" | b"snd!" | b"lsnd" | b"unic" | b"ustr")
        || (g.0[0] == b'r' && g.0[1] == b'm')
        || matches!(&g.0, b"shad" | b"sky " | b"scnr" | b"sbsp" | b"ltmp")
}

/// Whether the tree tag `name` of `group` is an animation graph with no
/// nodes of its own. The asset stage cannot convert it (it needs the
/// skeleton of the model of the object that animates it), so the object
/// stage, which converted it with that model, stores it.
fn object_graph(h1: &H1Map, group: FourCC, name: &str) -> bool {
    &group.0 == b"jmad"
        && h1
            .find(h1_map::Group::new(b"antr"), name)
            .is_some_and(|t| h1_assets::models::graph_needs_skeleton(h1, t).unwrap_or(false))
}

/// Where the Halo 2 templates a conversion names come from. The key is
/// looked up and its content is counted in the inputs hash of every key
/// that names it.
pub trait Templates {
    /// A hash of the template's content, `None` when it is not there.
    fn hash(&mut self, key: &TagKey) -> Result<Option<[u8; 32]>>;
}

/// Templates read from a tag repository (the store's Halo 2 tags).
pub struct RepoTemplates<'a>(pub &'a mut TagRepo);

impl Templates for RepoTemplates<'_> {
    fn hash(&mut self, key: &TagKey) -> Result<Option<[u8; 32]>> {
        let Some(tag) = TagSource::read(self.0, key).map_err(|e| Error::Invalid(e.to_string()))?
        else {
            return Ok(None);
        };
        Ok(Some(tags::repo::sha256(
            tags::repo::canonical(&tag).join("\n").as_bytes(),
        )))
    }
}

/// Templates read from the Halo 2 map the converter's [`Base`] is made from:
/// the bytes the converter copies from them.
pub struct BaseTemplates<'a>(pub &'a Base);

impl Templates for BaseTemplates<'_> {
    fn hash(&mut self, key: &TagKey) -> Result<Option<[u8; 32]>> {
        let Some(id) = self.0.find(&key.group.0, &key.path) else {
            return Ok(None);
        };
        let bytes = self.0.root(id)?;
        Ok(Some(tags::repo::sha256(&bytes)))
    }
}

/// What [`to_store`] did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Each object asked for and the key it was stored as.
    pub roots: Vec<(String, TagKey)>,
    /// Every key the objects reached that this call put through the store,
    /// and what the store did.
    pub tags: Vec<(TagKey, Outcome)>,
    /// The variant file a level must name, per key (from [`Outcome`]).
    pub variants: BTreeMap<TagKey, String>,
    /// Keys the store already held from these inputs.
    pub reused: usize,
    /// Keys the disc holds, met in a Custom Edition map.
    pub disc_wins: usize,
    /// `halo1\` keys of asset groups the stored tags name. The asset
    /// converters ([`is_asset_group`]) store them from the same Halo 1 path.
    pub assets: BTreeSet<TagKey>,
    /// Halo 2 tags the stored tags name (and were built on).
    pub templates: BTreeSet<TagKey>,
    /// The HUD pairs an owner switches between at game start.
    pub hud_swaps: Vec<[TagKey; 3]>,
    /// Body and shield damage scales the damage effects name: the build
    /// adds the matching rows to the globals.
    pub player_damage_scales: Vec<[u32; 2]>,
    /// `h1mv` keys a unit has no entry at, and why (an unknown type word):
    /// each is in the store's errors too.
    pub movement_errors: Vec<(TagKey, String)>,
}

fn named(map: &str, tag: impl std::fmt::Display, why: impl std::fmt::Display) -> Error {
    Error::Convert {
        map: map.into(),
        tag: tag.to_string(),
        why: why.to_string(),
    }
}

/// Converts the objects `(group, name)` of `h1` and puts them, and every
/// tag they need that is not an asset, into `store` as `source` (the map
/// the objects were read from).
///
/// `base` is the Halo 2 map the templates' bytes come from; `templates`
/// gives their content for the inputs hashes. An object group no converter
/// handles, or any failure, is recorded for the map and returned.
pub fn to_store(
    h1: &H1Map,
    base: &Base,
    templates: &mut dyn Templates,
    store: &mut Store,
    source: &Source,
    objects: &[([u8; 4], String)],
) -> Result<Report> {
    to_store_in(&mut SourceIndex::new(h1), base, templates, store, source, objects)
}

/// [`to_store`] over `index`, the map's references and hashes, which a
/// driver keeps for every object of the map.
pub fn to_store_in(
    index: &mut SourceIndex<'_>,
    base: &Base,
    templates: &mut dyn Templates,
    store: &mut Store,
    source: &Source,
    objects: &[([u8; 4], String)],
) -> Result<Report> {
    let h1 = index.map();
    let stem = source.stem.as_str();
    let mut conv = Converter::new(h1, base);
    let mut asked = Vec::new();
    for (group, name) in objects {
        let k = key::key(FourCC(*group), name)?;
        if !crate::h1::OBJECT_TYPES.contains(&group) {
            return Err(store.record_unhandled(stem, &k)?.into());
        }
        let tag = h1
            .find(h1_map::Group::new(group), name)
            .ok_or_else(|| named(stem, &k, "no such Halo 1 tag in the map"))?;
        let id = match conv.object(tag) {
            Ok(id) => id,
            Err(e) => {
                store.record_error(stem, &k, &e.to_string())?;
                return Err(named(stem, &k, e));
            }
        };
        let at = local_index(id)
            .ok_or_else(|| named(stem, &k, "the converter built no tag of its own"))?;
        asked.push((name.clone(), at));
    }
    let tree = std::mem::take(&mut conv.tree);
    let root = asked
        .first()
        .and_then(|(_, at)| tree.tags.get(*at))
        .map(|t| t.0.clone());
    put_tree_in(index, base, templates, store, source, objects, &asked, root.as_deref(), tree)
}

/// Puts every tag of `tree` (but the assets) into `store`. `root` is the
/// Halo 1 tag whose inputs a product with no Halo 1 tag of its own name
/// takes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn put_tree(
    h1: &H1Map,
    base: &Base,
    templates: &mut dyn Templates,
    store: &mut Store,
    source: &Source,
    objects: &[([u8; 4], String)],
    asked: &[(String, usize)],
    root: Option<&str>,
    tree: Tree,
) -> Result<Report> {
    let mut index = SourceIndex::new(h1);
    put_tree_in(&mut index, base, templates, store, source, objects, asked, root, tree)
}

/// [`put_tree`] over `index`.
#[allow(clippy::too_many_arguments)]
fn put_tree_in(
    index: &mut SourceIndex<'_>,
    base: &Base,
    templates: &mut dyn Templates,
    store: &mut Store,
    source: &Source,
    objects: &[([u8; 4], String)],
    asked: &[(String, usize)],
    root: Option<&str>,
    tree: Tree,
) -> Result<Report> {
    let h1 = index.map();
    let stem = source.stem.as_str();
    let mut report = Report::default();
    let keys = tree_keys(&tree).map_err(|e| {
        let _ = store.record_error(stem, &TagKey::new(FourCC(*b"obje"), "objects"), &e.to_string());
        named(stem, "objects", e)
    })?;
    for ((group, name), (_, at)) in objects.iter().zip(asked) {
        report.roots.push((
            format!("{} {name}", String::from_utf8_lossy(group)),
            keys[*at].clone(),
        ));
    }
    let resolver = Resolver {
        tree: &tree,
        keys: &keys,
        base,
    };
    let tables = tables_hash(base);
    let built_on = built_on(base, &tree);
    // A bitmap the converter derived (a HUD sprite with its colour's alpha,
    // a meter copy, a zoom sprite) has no Halo 1 bitmap of its name, so no
    // asset converter stores it: this stage does, once a stored tag names
    // it, after the tags that name it. The Elite's shield is similar:
    // the asset pass puts a native spla, but the hlmt names the shad
    // built with its stem and pass. A loose object has no level pass.
    // The tree is built leaves first. Visit owners before their generated
    // assets so each edge is known before deciding whether to store its
    // target. In particular hlmt -> mode -> shad -> bitm must retain the
    // matching base and change-colour images of each material.
    let stage = |k: usize| {
        let (name, conv) = &tree.tags[k];
        let selected = tree.material_variants.contains(&crate::convert::local(k));
        match &conv.group.0 {
            b"mode" if selected => 1,
            b"shad"
                if selected
                    || index.of(name).iter().any(|tag| {
                        tag.name == *name
                            && h1_convert::h1_shaders::is_native(&tag.group.0.to_be_bytes())
                    }) =>
            {
                2
            }
            b"bitm" if h1.find(h1_map::Group::new(b"bitm"), name).is_none() => 3,
            _ => 0,
        }
    };
    let mut order: Vec<_> = (0..tree.tags.len()).map(|k| (stage(k), k)).collect();
    order.sort_unstable();
    for (stage, k) in order {
        let derived = stage != 0;
        let (name, conv) = &tree.tags[k];
        let me = &keys[k];
        if derived && !report.assets.contains(me) {
            continue;
        }
        if !derived && is_asset_group(conv.group) && !object_graph(h1, conv.group, name) {
            report.assets.insert(me.clone());
            continue;
        }
        let fail = |store: &mut Store, why: String| -> Error {
            let _ = store.record_error(stem, me, &why);
            named(stem, me, why)
        };
        let mut refs = Refs::default();
        let (loose, raw_bytes) = match to_loose(me, &conv.root, &conv.raw, &resolver, &mut refs) {
            Ok(t) => t,
            Err(e) => return Err(fail(store, e.to_string())),
        };
        let inputs = match inputs_for(
            index,
            name,
            root,
            &refs.templates,
            built_on.get(name.as_str()),
            &keys[k],
            templates,
            tables,
        ) {
            Ok(i) => i,
            Err(e) => return Err(fail(store, e.to_string())),
        };
        if store.tracing() {
            let content = tags::repo::sha256(&tags::repo::format::encode(&loose));
            store.trace_built(me, inputs, content);
        }
        let outcome = match store.decide(me, source, inputs)? {
            Action::Convert => {
                for r in &raw_bytes {
                    store
                        .repo()
                        .put_raw(r)
                        .map_err(|e| fail(store, format!("writing a raw resource: {e}")))?;
                }
                store.put(source, CONVERTER, &loose, inputs)?
            }
            Action::Reuse { variant } => Outcome::Reused { variant },
            Action::DiscWins => Outcome::DiscWins,
        };
        match &outcome {
            Outcome::Reused { variant } => {
                report.reused += 1;
                if let Some(v) = variant {
                    report.variants.insert(me.clone(), v.clone());
                }
            }
            Outcome::Variant(v) => {
                report.variants.insert(me.clone(), v.clone());
            }
            Outcome::DiscWins => report.disc_wins += 1,
            Outcome::New => {}
        }
        report.assets.extend(refs.assets);
        report.templates.extend(refs.templates);
        report.tags.push((me.clone(), outcome));
    }
    for s in &tree.hud_swaps {
        let one = |id| resolver.key(id, None).map(|k| k.expect("a HUD swap names tags"));
        report
            .hud_swaps
            .push([one(s.owner)?, one(s.halo1)?, one(s.halo2)?]);
    }
    report.player_damage_scales = tree.player_damage_scales.iter().copied().collect();
    for (name, why) in &tree.movement_errors {
        let k = key::key(FourCC(h1_contract::physics::entry::GROUP), name)?;
        store.record_error(stem, &k, why)?;
        report.movement_errors.push((k, why.clone()));
    }
    Ok(report)
}

/// Puts `loose`, a tag built here with no converter tree behind it (a
/// globals sheet, `crate::globals_sheet`), into `store`. Its inputs are the
/// Halo 1 tags named `name` and everything they reference; it names no
/// Halo 2 template. Adds the outcome to `report`.
pub(crate) fn put_loose(
    h1: &H1Map,
    base: &Base,
    templates: &mut dyn Templates,
    store: &mut Store,
    source: &Source,
    name: &str,
    loose: &LooseTag,
    report: &mut Report,
) -> Result<()> {
    let stem = source.stem.as_str();
    let me = &loose.key;
    let mut index = SourceIndex::new(h1);
    let inputs = inputs_for(
        &mut index,
        name,
        None,
        &BTreeSet::new(),
        None,
        me,
        templates,
        tables_hash(base),
    )
    .map_err(|e| {
        let _ = store.record_error(stem, me, &e.to_string());
        named(stem, me, e)
    })?;
    if store.tracing() {
        store.trace_built(me, inputs, tags::repo::sha256(&tags::repo::format::encode(loose)));
    }
    let outcome = match store.decide(me, source, inputs)? {
        Action::Convert => store.put(source, CONVERTER, loose, inputs)?,
        Action::Reuse { variant } => Outcome::Reused { variant },
        Action::DiscWins => Outcome::DiscWins,
    };
    match &outcome {
        Outcome::Reused { variant } => {
            report.reused += 1;
            if let Some(v) = variant {
                report.variants.insert(me.clone(), v.clone());
            }
        }
        Outcome::Variant(v) => {
            report.variants.insert(me.clone(), v.clone());
        }
        Outcome::DiscWins => report.disc_wins += 1,
        Outcome::New => {}
    }
    if let Body::Tree(t) = &loose.body {
        for n in &t.nodes {
            for (_, v) in &n.fields {
                if let Value::Ref(k) = v
                    && key::is_halo1(k)
                    && is_asset_group(k.group)
                {
                    report.assets.insert(k.clone());
                }
            }
        }
    }
    report.tags.push((me.clone(), outcome));
    Ok(())
}

/// The `halo1\` key of each tree tag.
pub(crate) fn tree_keys(tree: &Tree) -> Result<Vec<TagKey>> {
    tree.tags
        .iter()
        .map(|(name, t)| Ok(key::key(t.group, name)?))
        .collect()
}

/// What a tag's references pointed at.
#[derive(Default)]
struct Refs {
    templates: BTreeSet<TagKey>,
    assets: BTreeSet<TagKey>,
}

/// Turns the converter's placeholders and the base's datums into keys.
struct Resolver<'a> {
    tree: &'a Tree,
    keys: &'a [TagKey],
    base: &'a Base,
}

impl Resolver<'_> {
    /// The key `id` names: `own` for the tag's own datum, `None` for null.
    fn key(&self, id: TagId, own: Option<&TagKey>) -> Result<Option<TagKey>> {
        if id == TagId::NULL {
            return Ok(None);
        }
        if id == h1_assets::models::SELF_ID {
            return own
                .cloned()
                .map(Some)
                .ok_or_else(|| Error::Invalid("a tag's own datum outside a tag".into()));
        }
        if let Some(k) = local_index(id) {
            return self
                .keys
                .get(k)
                .cloned()
                .map(Some)
                .ok_or_else(|| Error::Invalid(format!("unresolved tree datum {id:?}")));
        }
        const SOUND: u32 = 0xfffc_0000;
        const LOOP: u32 = 0xfffb_0000;
        match id.0 & 0xffff_0000 {
            SOUND => {
                let name = self
                    .tree
                    .sounds
                    .get(id.index())
                    .map(|s| s.0.as_str())
                    .ok_or_else(|| Error::Invalid(format!("unresolved sound datum {id:?}")))?;
                return Ok(Some(key::key(FourCC(*b"snd!"), name)?));
            }
            LOOP => {
                let name = self
                    .tree
                    .loops
                    .get(id.index())
                    .map(|l| l.name.as_str())
                    .ok_or_else(|| Error::Invalid(format!("unresolved looping datum {id:?}")))?;
                return Ok(Some(key::key(FourCC(*b"lsnd"), name)?));
            }
            _ => {}
        }
        let (group, name) = self
            .base
            .name(id)
            .ok_or_else(|| Error::Invalid(format!("datum {id:?} is no tag of the tree or the base")))?;
        Ok(Some(TagKey::new(group, name)))
    }
}

/// `root` as a loose tag: a [`LooseTree`] whose layout-dependent fields are
/// [`Value`]s, bytes zero where the field is. A graph the object stage
/// converts (its model's skeleton known) carries its animation data as raw
/// resources; their bytes come back beside the tag, for the store to write.
fn to_loose(
    me: &TagKey,
    root: &Block,
    raw: &[(Vec<u8>, u32)],
    r: &Resolver<'_>,
    refs: &mut Refs,
) -> Result<(LooseTag, Vec<Vec<u8>>)> {
    let mut lay = Lay {
        me,
        r,
        refs,
        nodes: Vec::new(),
        raw_in: raw,
        raws: Vec::new(),
        bytes: Vec::new(),
        by_hash: HashMap::new(),
    };
    lay.node(root, 1, root.bytes.len() as u32, false)?;
    Ok((
        LooseTag {
            key: me.clone(),
            body: Body::Tree(LooseTree {
                nodes: lay.nodes,
                raws: lay.raws,
                ..LooseTree::default()
            }),
        },
        lay.bytes,
    ))
}

struct Lay<'a, 'r> {
    me: &'a TagKey,
    r: &'a Resolver<'r>,
    refs: &'a mut Refs,
    nodes: Vec<Node>,
    raw_in: &'a [(Vec<u8>, u32)],
    raws: Vec<RawRes>,
    bytes: Vec<Vec<u8>>,
    by_hash: HashMap<[u8; 32], u32>,
}

impl Lay<'_, '_> {
    /// The index of `data` among the tag's raw resources, shared when two
    /// fields name the same bytes.
    fn raw(&mut self, data: &[u8]) -> u32 {
        let hash = tags::repo::sha256(data);
        if let Some(&i) = self.by_hash.get(&hash) {
            return i;
        }
        let i = self.raws.len() as u32;
        self.raws.push(RawRes {
            origin: Origin::Local,
            len: data.len() as u32,
            hash,
        });
        self.bytes.push(data.to_vec());
        self.by_hash.insert(hash, i);
        i
    }

    fn bad(&self, at: u32, what: &str) -> Error {
        Error::Invalid(format!("{} +{at:#x}: {what}", self.me))
    }

    fn node(&mut self, b: &Block, count: u32, size: u32, data: bool) -> Result<u32> {
        let index = self.nodes.len() as u32;
        self.nodes.push(Node::default());
        let mut bytes = b.bytes.clone();
        let mut fields: Vec<(u32, Value)> = Vec::new();
        for f in &b.fixups {
            let o = f.offset;
            let at = o as usize;
            let put = |bytes: &mut Vec<u8>, at: usize, w: &[u8]| {
                if bytes.len() < at + w.len() {
                    return false;
                }
                bytes[at..at + w.len()].copy_from_slice(w);
                true
            };
            let fit = match &f.kind {
                FixupKind::Block { .. } | FixupKind::Data(_) | FixupKind::TagRef(_) => 8,
                _ => 4,
            };
            if at + fit > bytes.len() {
                return Err(self.bad(o, "a field past the end of its block"));
            }
            match &f.kind {
                FixupKind::Block { count: n, child } => {
                    put(&mut bytes, at, &n.to_le_bytes());
                    put(&mut bytes, at + 4, &[0; 4]);
                    if *n == 0 {
                        continue;
                    }
                    if child.bytes.len() % *n as usize != 0 {
                        return Err(self.bad(o, "a block whose bytes are not a whole number of elements"));
                    }
                    let size = (child.bytes.len() / *n as usize) as u32;
                    let sub = self.node(child, *n, size, false)?;
                    fields.push((o, Value::Block(sub)));
                }
                FixupKind::Data(child) => {
                    put(&mut bytes, at, &(child.bytes.len() as u32).to_le_bytes());
                    put(&mut bytes, at + 4, &[0; 4]);
                    if child.bytes.is_empty() {
                        continue;
                    }
                    let n = child.bytes.len() as u32;
                    let sub = self.node(child, n, 1, true)?;
                    fields.push((o, Value::Data(sub)));
                }
                FixupKind::TagRef(id) | FixupKind::TagId(id) => {
                    let word = if matches!(f.kind, FixupKind::TagRef(_)) { 4 } else { 0 };
                    match self.r.key(*id, Some(self.me))? {
                        None => {
                            put(&mut bytes, at, &[0xff; 4]);
                            if word == 4 {
                                put(&mut bytes, at + 4, &[0xff; 4]);
                            }
                        }
                        Some(k) => {
                            if word == 4 {
                                put(&mut bytes, at, &k.group.as_u32().to_le_bytes());
                            }
                            put(&mut bytes, at + word, &[0; 4]);
                            self.note(&k);
                            fields.push((o + word as u32, Value::Ref(k)));
                        }
                    }
                }
                FixupKind::StringId(s) => {
                    put(&mut bytes, at, &[0; 4]);
                    if !s.is_empty() {
                        fields.push((o, Value::String(s.clone())));
                    }
                }
                FixupKind::Raw(RawRef::Null) => {
                    put(&mut bytes, at, &[0xff; 4]);
                }
                FixupKind::Raw(RawRef::Local(id)) => {
                    put(&mut bytes, at, &[0; 4]);
                    let Some((data, _)) = self.raw_in.get(id.0) else {
                        return Err(self.bad(o, &format!("raw resource {} not given", id.0)));
                    };
                    let i = self.raw(data);
                    fields.push((o, Value::Raw(i)));
                }
                FixupKind::Raw(RawRef::External { .. }) => {
                    return Err(self.bad(o, "a raw resource in a shared cache"))
                }
                FixupKind::Pointer(_) => return Err(self.bad(o, "a bare pointer")),
                FixupKind::Bsp { .. } => return Err(self.bad(o, "a BSP descriptor")),
                FixupKind::TagOffset { .. } => return Err(self.bad(o, "an offset into another tag")),
            }
        }
        fields.sort_by_key(|f| f.0);
        self.nodes[index as usize] = Node {
            bytes,
            count: if data { b.bytes.len() as u32 } else { count },
            size,
            align: b.align.max(1),
            fields,
        };
        Ok(index)
    }

    fn note(&mut self, k: &TagKey) {
        if key::is_halo1(k) {
            if is_asset_group(k.group) {
                self.refs.assets.insert(k.clone());
            }
        } else {
            self.refs.templates.insert(k.clone());
        }
    }
}

/// The base's own tables the converters read by value.
fn tables_hash(base: &Base) -> [u8; 32] {
    let mut t = String::new();
    for m in &base.materials {
        t.push_str(m);
        t.push('\n');
    }
    t.push('\u{1}');
    for d in &base.dialogue_names {
        t.push_str(d);
        t.push('\n');
    }
    tags::repo::sha256(t.as_bytes())
}

#[allow(clippy::too_many_arguments)]
fn inputs_for(
    index: &mut SourceIndex<'_>,
    name: &str,
    fallback: Option<&str>,
    halo2: &BTreeSet<TagKey>,
    built_on: Option<&Vec<TagKey>>,
    me: &TagKey,
    templates: &mut dyn Templates,
    tables: [u8; 32],
) -> Result<InputsHash> {
    let mut roots = index.of(name);
    if roots.is_empty() {
        // Built from no tag of this name (a converter's own product): it
        // follows the object it was built for.
        if let Some(f) = fallback {
            roots = index.of(f);
        }
    }
    if roots.is_empty() {
        return Err(Error::Invalid(format!(
            "{}: no Halo 1 tag of the name {name:?} to take inputs from",
            me
        )));
    }
    let all = index.closure(&roots)?;
    let mut inputs = Inputs::new(CONVERTER);
    let mut root_hashes: Vec<u8> = Vec::new();
    for t in &roots {
        root_hashes.extend_from_slice(&index.address_free(t)?);
    }
    inputs = inputs.source(&root_hashes);
    for ((g, n), h) in &all {
        inputs = inputs.inlined(&format!("{g} {n}"), h);
    }
    // Templates: the Halo 2 tags it names, and the one it was built on.
    let mut wanted: BTreeSet<TagKey> = halo2.clone();
    wanted.extend(built_on.into_iter().flatten().cloned());
    for k in wanted {
        match templates.hash(&k)? {
            Some(h) => inputs = inputs.template(&k, &h),
            None => {
                return Err(Error::Invalid(format!(
                    "{}: the Halo 2 template {k} is not in the template source",
                    me
                )));
            }
        }
    }
    inputs = inputs.template(&TagKey::new(FourCC(*b"matg"), "<base tables>"), &tables);
    Ok(inputs.finish())
}

/// Per tree tag name, the Halo 2 tags its object report says it was built
/// on (a retail path of the base; a report's note, "none: ...", names none).
fn built_on(base: &Base, tree: &Tree) -> HashMap<String, Vec<TagKey>> {
    let mut out: HashMap<String, Vec<TagKey>> = HashMap::new();
    for r in &tree.reports {
        let Ok(g) = <[u8; 4]>::try_from(r.group.as_bytes()) else {
            continue;
        };
        if let Some(id) = base.find(&g, &r.template)
            && let Some((group, name)) = base.name(id)
        {
            out.entry(r.source.clone())
                .or_default()
                .push(TagKey::new(group, name));
        }
    }
    out
}

#[cfg(test)]
#[path = "to_store_tests.rs"]
mod tests;
