//! A converted level as loose tags in the Halo 1 store
//! (docs/games/h1/asset-store.md, "Levels into the store").
//!
//! The level conversions ([`crate::convert::multiplayer`] for a multiplayer map,
//! `h1_campaign::convert_set` for a campaign level) end, before any map is
//! written, in a fresh [`TagSet`] with exported gameplay keys, the local tags
//! and the scenario and BSPs, built as block trees whose datums are
//! the set's. [`to_loose`] turns the per-level tags of that set (`scnr`,
//! `sbsp`, `ltmp`, and the other tags only this level has) into [`Built`]
//! tags for the store:
//!
//! | In the set | In the store |
//! |---|---|
//! | the scenario, a BSP, a lightmap | `halo1\<path>.<group>`; the scenario's path is the Halo 1 scenario's |
//! | a tag the conversion built or edited ([`LevelSet::from_level`]) | `halo1\<path>.<group>` |
//! | an exported gameplay tag | its retail key, a Halo 2 template |
//! | a datum field, or a word in the scenario that is a tag's datum | `Ref(key)` |
//! | a local raw resource | the tag's raw resource |
//! | the tag's entry in [`LevelSet::payloads`] (a level `unic`'s rows) | the payload, a raw resource no field names |
//! | a BSP descriptor | `Value::Bsp` over its three words |
//!
//! The scenario's script nodes hold datums in plain words. The untyped scan
//! skips recorded control streams, which contain only input events.
//! An unresolved datum reports the tag and field. Import also rejects a
//! Halo 1 tag missing a payload required by [`h1_store::PAYLOAD_GROUPS`].

use std::collections::{BTreeSet, HashMap, HashSet};

use h1_store::{Built, Refs, key};
use map::build::{Block, FixupKind, RawId, RawRef, Slot, TagEntry, TagPayload, TagSet};
use map::{FourCC, TagId};
use tags::repo::TagKey;
use tags::schema::{Schema, Struct};

use crate::scratch::{BUILT_HERE, child_struct, datum_words, key_of};
use crate::{Error, Result};

/// Halo 2 `scnr` recorded animations block (E: `0x001fb360` bounds a
/// recording index by `scnr +0x110` and reads `0x34`-byte elements at
/// `+0x114`; no retail scenario holds one).
pub const H2_RECORDINGS: u32 = 0x110;
/// Size of each recorded animation row in the scenario.
pub const H2_RECORDING_LEN: usize = 0x34;
/// Data descriptor in `recorded_animation.txt`.
const RECORDING_STREAM: usize = 0x2c;

/// Reserve the exported keys in the same order as the object and shader
/// converters, then allocate the level's own IDs. Only references to keys
/// actually used in the level reach the store.
pub fn new_set(
    kind: map::CacheType,
    name: &str,
    path: &str,
    tags: &[(TagId, FourCC, String, u32)],
    root: Block,
) -> Result<TagSet> {
    let mut set = TagSet::new(kind, name, path);
    set.salt_base = crate::convert::halo1::SALT_BASE;
    for (id, group, name, _) in tags {
        if id.index() != set.slots.len() || *id == TagId::NULL {
            return Err(Error::Fresh(format!(
                "invalid gameplay tag index for {group} {name}: {id}"
            )));
        }
        set.slots.push(Slot {
            name: Some(name.clone()),
            tag: Some(TagEntry {
                id: *id,
                group: *group,
                payload: TagPayload::Empty,
            }),
        });
    }
    set.scenario = set.add_tag(FourCC(*b"scnr"), path, TagPayload::Built(root))?;
    Ok(set)
}

/// What a level conversion made, ready for [`to_loose`].
pub struct LevelSet {
    /// The conversion's tags.
    pub set: TagSet,
    /// The keys of `set` the conversion built or changed
    /// ([`crate::scratch::changed`]); the scenario and BSPs aside.
    pub from_level: HashSet<TagKey>,
    /// The Halo 1 scenario's path: the scenario's key in the store.
    pub scenario: String,
    /// The payload of a tag of `set`, by its key in the set: the rows of
    /// each `unic` the level's text made
    /// (`h1_assets::text::scenario::LevelText::unic_payloads`).
    pub payloads: HashMap<TagKey, Vec<u8>>,
}

/// A level's tags for the store.
#[derive(Debug)]
pub struct LevelTags {
    /// The scenario's key.
    pub scenario: TagKey,
    /// The scenario, its BSPs and lightmaps, first; then the tags only this
    /// level has that the store's per-asset conversions do not make
    /// (`extra` of [`to_loose`]).
    pub tags: Vec<Built>,
    /// Every key the tags name that is not under `halo1\`: the Halo 2
    /// templates the level reads.
    pub templates: BTreeSet<TagKey>,
    /// Every `halo1\` key the tags name, the level's own tags included.
    pub reaches: BTreeSet<TagKey>,
}

fn invalid(s: impl Into<String>) -> Error {
    Error::Fresh(s.into())
}

fn built_here(g: FourCC) -> bool {
    BUILT_HERE.iter().any(|b| g == FourCC(**b))
}

impl LevelSet {
    /// The key a tag of the set has in the store.
    pub fn key_of(&self, id: TagId) -> Result<TagKey> {
        let k = key_of(&self.set, id)
            .ok_or_else(|| invalid(format!("{}: datum {id} is no tag of the set", self.set.name)))?;
        self.store_key(&k)
    }

    /// The store key of the set's tag `k`.
    pub fn store_key(&self, k: &TagKey) -> Result<TagKey> {
        if key_of(&self.set, self.set.scenario).as_ref() == Some(k) {
            return key::key(k.group, &self.scenario).map_err(|e| invalid(e.to_string()));
        }
        if built_here(k.group) || self.from_level.contains(k) {
            return key::key(k.group, &k.path.to_ascii_lowercase()).map_err(|e| invalid(e.to_string()));
        }
        Ok(k.clone())
    }
}

/// The scenario, BSPs and lightmaps of `level`, and the tags `extra` takes
/// (it is asked each tag the conversion built or edited, by its store key:
/// the tags only this level has, such as the lightmap bitmap, not the assets
/// the store holds already), as store tags. Every tag named is a `Ref`; a
/// datum that is no tag of the set is an error.
pub fn to_loose(level: &LevelSet, extra: &dyn Fn(&TagKey) -> bool) -> Result<LevelTags> {
    let set = &level.set;
    let mut tags = Vec::new();
    let mut templates = BTreeSet::new();
    let mut reaches = BTreeSet::new();
    let scenario = level.key_of(set.scenario)?;
    let mut order: Vec<TagId> = Vec::new();
    order.push(set.scenario);
    for s in &set.slots {
        let Some(t) = &s.tag else { continue };
        if t.id == set.scenario {
            continue;
        }
        let name = s.name.clone().unwrap_or_default();
        let k = TagKey::new(t.group, name);
        let level_made = built_here(t.group)
            || (level.from_level.contains(&k)
                && level.store_key(&k).is_ok_and(|k| extra(&k)));
        if level_made && matches!(t.payload, TagPayload::Built(_)) {
            order.push(t.id);
        }
    }
    // BSPs and lightmaps first, then the scenario's other companions.
    order[1..].sort_by_key(|id| {
        let g = set.tag(*id).map(|t| t.group.0).unwrap_or_default();
        (!built_here(FourCC(g)), id.0)
    });
    for id in order {
        let entry = set.tag(id).expect("listed");
        let TagPayload::Built(root) = &entry.payload else {
            return Err(invalid(format!("{}: {} has no built tree", set.name, level.key_of(id)?)));
        };
        let me = level.key_of(id)?;
        let mut cx = Rewrite {
            level,
            refs: Refs::new(),
            keys: BTreeSet::new(),
            raws: Vec::new(),
            raw_ids: HashMap::new(),
            untyped: entry.group == FourCC(*b"scnr"),
            error: None,
            tag: me.to_string(),
            path: Vec::new(),
        };
        let mut b = root.clone();
        cx.block(&mut b, Schema::builtin().groups.get(&entry.group));
        if let Some(e) = cx.error {
            return Err(e);
        }
        let payload = key_of(set, id)
            .and_then(|k| level.payloads.get(&k))
            .map(Vec::as_slice);
        // A build reads this group's payload (`level_sandbox::settle`): one
        // put without it would load nowhere.
        if payload.is_none()
            && key::is_halo1(&me)
            && h1_store::PAYLOAD_GROUPS.contains(&me.group)
        {
            return Err(invalid(format!(
                "{me}: the level built it without the payload a build reads"
            )));
        }
        let mut built = Built::new(me.clone(), &b, &cx.raws, None, &cx.refs, payload)
            .map_err(|e| invalid(format!("{me}: {e}")))?;
        if matches!(&entry.group.0, b"sbsp" | b"ltmp") {
            built = built.in_bsp_region();
        }
        for k in cx.keys {
            if key::is_halo1(&k) {
                reaches.insert(k);
            } else {
                templates.insert(k);
            }
        }
        tags.push(built);
    }
    Ok(LevelTags {
        scenario,
        tags,
        templates,
        reaches,
    })
}

/// A tree of the set rewritten for the store: datums become stand-ins of
/// [`Refs`], raw resources local to the tag.
struct Rewrite<'a> {
    level: &'a LevelSet,
    refs: Refs,
    keys: BTreeSet<TagKey>,
    raws: Vec<(Vec<u8>, u32)>,
    raw_ids: HashMap<usize, RawId>,
    untyped: bool,
    error: Option<Error>,
    tag: String,
    path: Vec<u32>,
}

impl Rewrite<'_> {
    /// The stand-in of the set's datum `d`; a datum that is no tag is an
    /// error naming the field `at` of the block being rewritten.
    fn id(&mut self, d: TagId, at: u32) -> TagId {
        if d == TagId::NULL {
            return d;
        }
        match self.level.key_of(d) {
            Ok(k) => {
                self.keys.insert(k.clone());
                self.refs.id(&k)
            }
            Err(_) => {
                let path: String = self
                    .path
                    .iter()
                    .chain([&at])
                    .map(|o| format!("+{o:#x}"))
                    .collect();
                self.error.get_or_insert(invalid(format!(
                    "{}: {} {path} names datum {d}, which no tag of the level holds",
                    self.level.set.name, self.tag
                )));
                TagId::NULL
            }
        }
    }

    fn block(&mut self, b: &mut Block, s: Option<&Struct>) {
        let covered: HashSet<u32> = b
            .fixups
            .iter()
            .flat_map(|f| {
                let n = match f.kind {
                    FixupKind::Block { .. }
                    | FixupKind::Data(_)
                    | FixupKind::TagRef(_)
                    | FixupKind::TagOffset { .. } => 8,
                    FixupKind::Bsp { .. } => 4,
                    _ => 4,
                };
                f.offset..f.offset + n
            })
            .collect();
        let set = &self.level.set;
        let mut words = Vec::new();
        for k in datum_words(b, s, set, self.untyped) {
            if covered.contains(&(k as u32)) {
                continue;
            }
            let d = TagId(u32::from_le_bytes(b.bytes[k..k + 4].try_into().expect("4")));
            if d.0 != u32::MAX && key_of(set, d).is_some() {
                words.push((k, d));
            }
        }
        let mut fixups = std::mem::take(&mut b.fixups);
        for f in &mut fixups {
            match &mut f.kind {
                // A control stream can contain aligned input bytes that look
                // like 0xfc00xxxx template datums. Keep the data relocation
                // and leave the event bytes exactly as the converter wrote them.
                FixupKind::Data(_)
                    if self.untyped
                        && self.path.as_slice() == [H2_RECORDINGS]
                        && f.offset as usize % H2_RECORDING_LEN == RECORDING_STREAM =>
                {
                    continue;
                }
                FixupKind::Block { child, .. }
                | FixupKind::Data(child)
                | FixupKind::Pointer(child) => {
                    let c = s.and_then(|s| child_struct(s, f.offset));
                    self.path.push(f.offset);
                    self.block(child, c);
                    self.path.pop();
                }
                FixupKind::TagRef(t) | FixupKind::TagId(t) => *t = self.id(*t, f.offset),
                FixupKind::TagOffset { .. } => {
                    self.error.get_or_insert(invalid(format!(
                        "{}: {} points into another tag's bytes",
                        self.level.set.name, self.tag
                    )));
                }
                FixupKind::Raw(RawRef::Local(r)) => {
                    let new = match self.raw_ids.get(&r.0) {
                        Some(&n) => n,
                        None => {
                            let blob = &self.level.set.raw[r.0];
                            self.raws.push((blob.bytes.clone(), blob.align));
                            let n = RawId(self.raws.len() - 1);
                            self.raw_ids.insert(r.0, n);
                            n
                        }
                    };
                    *r = new;
                }
                _ => {}
            }
        }
        // A word that names a datum is a reference of its own.
        for (k, d) in words {
            let n = self.id(d, k as u32);
            fixups.push(map::build::Fixup {
                offset: k as u32,
                kind: FixupKind::TagId(n),
            });
        }
        b.fixups = fixups;
    }
}

#[cfg(test)]
#[path = "level_tests.rs"]
mod tests;
