//! A converted block tree as a stored tag (docs/games/h1/asset-store.md,
//! "Per asset, per level, per build").
//!
//! Converters build Halo 2 tags as [`map::build::Block`] trees whose
//! references are datums of tags already in a set. A store has no set: a
//! reference is a key. [`Refs`] hands the converter a stand-in datum per key
//! ([`Refs::id`]); [`Built::new`] lays the block tree out as a
//! [`LooseTag`] and swaps each stand-in for its `Ref(key)`.
//!
//! | Block field | In the tree |
//! |---|---|
//! | `Block { count, child }` | `Value::Block`, the count kept in the bytes; none when empty |
//! | `Data(child)` | `Value::Data`; none when empty |
//! | `TagRef(id)` | the target's group word in the bytes, `Value::Ref` at the datum word |
//! | `TagId(id)` | `Value::Ref` |
//! | `StringId(s)` | `Value::String` |
//! | `Raw(Local)` | `Value::Raw`; the bytes go to the raw store |
//! | null reference or raw | `0xffffffff`, no field |
//! | `Bsp` (file offset, size, address) | one `Value::Bsp` at the file offset word |
//! | `Pointer`, `TagOffset`, an external raw | [`Error::Unsupported`] |
//!
//! A block's sort by string ID (jmad modes, classes, types and actions) and
//! its address phase are builder steps the tree has no field for: each
//! is a line in [`Tree::losses`], for the build to redo.
//!
//! A tag that carries a payload (a sound's samples and tables, a string
//! list's rows) holds it as one more raw resource the tree's fields do not
//! name ([`Built::new`]'s `payload`); the build that needs it reads it by
//! hash.

use std::collections::HashMap;

use map::TagId;
use map::build::{Block, BspField, FixupKind, RawRef, TagSet};
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, TagKey, Tree, Value, sha256};

use crate::key::Game;
use crate::sources::Source;
use crate::store::{Action, Outcome};
use crate::{Error, Inputs, Result, Store};

/// Stand-in datums for the keys a converter names.
#[derive(Clone, Debug, Default)]
pub struct Refs {
    keys: Vec<TagKey>,
    ids: HashMap<TagKey, TagId>,
    bound: HashMap<TagId, TagKey>,
}

/// The first stand-in datum; above the datums of any set a converter
/// builds and below its own-datum placeholder.
const BASE: u32 = 0xfc00_0000;

impl Refs {
    /// No references yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve the datums already assigned by an existing tag writer.
    pub fn from_tag_set(set: &TagSet) -> Self {
        let bound: HashMap<_, _> = set
            .slots
            .iter()
            .filter_map(|slot| {
                let tag = slot.tag.as_ref()?;
                Some((tag.id, TagKey::new(tag.group, slot.name.as_deref()?)))
            })
            .collect();
        let ids = bound.iter().map(|(id, key)| (key.clone(), *id)).collect();
        Self {
            keys: Vec::new(),
            ids,
            bound,
        }
    }

    /// The stand-in datum of `key`.
    pub fn id(&mut self, key: &TagKey) -> TagId {
        if let Some(&id) = self.ids.get(key) {
            return id;
        }
        let id = TagId(BASE + self.keys.len() as u32);
        self.keys.push(key.clone());
        self.ids.insert(key.clone(), id);
        id
    }

    /// The key a datum names.
    pub fn key(&self, id: TagId) -> Option<&TagKey> {
        self.bound
            .get(&id)
            .or_else(|| id.0.checked_sub(BASE).and_then(|i| self.keys.get(i as usize)))
    }
}

/// A converted tag ready for the store: the tag, the bytes of the raw
/// resources it names, and the Halo 2 tags it reads as templates.
#[derive(Clone, Debug)]
pub struct Built {
    /// The tag.
    pub tag: LooseTag,
    /// Bytes of each of the tree's raw resources, in order.
    pub raws: Vec<Vec<u8>>,
    /// The Halo 2 keys the tag names (shader stems, default bitmaps): every
    /// reference that is not under the game's own prefix (`halo1\` for
    /// [`Built::new`]).
    pub templates: Vec<TagKey>,
}

struct Lay<'a> {
    key: &'a TagKey,
    own: Option<TagId>,
    refs: &'a Refs,
    nodes: Vec<Node>,
    raws: Vec<RawRes>,
    bytes: Vec<Vec<u8>>,
    by_hash: HashMap<[u8; 32], u32>,
    losses: Vec<String>,
    raw_in: &'a [(Vec<u8>, u32)],
}

impl Lay<'_> {
    fn unsupported(&self, what: impl Into<String>) -> Error {
        Error::Unsupported {
            key: self.key.clone(),
            what: what.into(),
        }
    }

    fn target(&self, id: TagId) -> Result<TagKey> {
        if Some(id) == self.own {
            return Ok(self.key.clone());
        }
        self.refs.key(id).cloned().ok_or(Error::Unresolved {
            key: self.key.clone(),
            datum: id.0,
        })
    }

    fn check(&self, bytes: &[u8], at: u32, width: usize) -> Result<usize> {
        let at = at as usize;
        if at + width > bytes.len() {
            return Err(self.unsupported(format!(
                "a field at {at:#x} past its block of {:#x} bytes",
                bytes.len()
            )));
        }
        Ok(at)
    }

    /// Lays `b` out as node `index` (already reserved).
    fn node(&mut self, index: usize, b: &Block, count: u32, size: u32) -> Result<()> {
        if b.sort_by_string_id.is_some() {
            // The store keeps no element order. An animation graph's
            // lookup tree (modes, classes, types, actions, overlays,
            // damage sets) is laid out in string-ID order again when a map
            // is built from the store (`tag_repo_build::build`,
            // `sort_graph_lookups`).
            self.losses
                .push("elements sorted by string ID at build (not kept)".into());
        }
        if b.phase != 0 {
            self.losses
                .push(format!("address phase {} (not kept)", b.phase));
        }
        let mut bytes = b.bytes.clone();
        let mut fields: Vec<(u32, Value)> = Vec::new();
        for f in &b.fixups {
            let off = f.offset;
            match &f.kind {
                FixupKind::Block { count, child } => {
                    let at = self.check(&bytes, off, 8)?;
                    bytes[at..at + 4].copy_from_slice(&count.to_le_bytes());
                    bytes[at + 4..at + 8].fill(0);
                    if *count == 0 && child.bytes.is_empty() {
                        continue;
                    }
                    let n = *count as usize;
                    if n == 0 || child.bytes.len() % n != 0 {
                        return Err(self.unsupported(format!(
                            "a block of {n} elements over {} bytes",
                            child.bytes.len()
                        )));
                    }
                    let c = self.child(child, *count, (child.bytes.len() / n) as u32)?;
                    fields.push((off, Value::Block(c)));
                }
                FixupKind::Data(child) => {
                    let at = self.check(&bytes, off, 8)?;
                    bytes[at..at + 8].fill(0);
                    if child.bytes.is_empty() {
                        continue;
                    }
                    let c = self.child(child, child.bytes.len() as u32, 1)?;
                    fields.push((off, Value::Data(c)));
                }
                FixupKind::TagRef(id) => {
                    let at = self.check(&bytes, off, 8)?;
                    if *id == TagId::NULL {
                        bytes[at..at + 8].fill(0xff);
                    } else {
                        let k = self.target(*id)?;
                        bytes[at..at + 4].copy_from_slice(&k.group.as_u32().to_le_bytes());
                        bytes[at + 4..at + 8].fill(0);
                        fields.push((off + 4, Value::Ref(k)));
                    }
                }
                FixupKind::TagId(id) => {
                    let at = self.check(&bytes, off, 4)?;
                    if *id == TagId::NULL {
                        bytes[at..at + 4].fill(0xff);
                    } else {
                        bytes[at..at + 4].fill(0);
                        fields.push((off, Value::Ref(self.target(*id)?)));
                    }
                }
                FixupKind::StringId(s) => {
                    let at = self.check(&bytes, off, 4)?;
                    bytes[at..at + 4].fill(0);
                    fields.push((off, Value::String(s.clone())));
                }
                FixupKind::Raw(RawRef::Null) => {
                    let at = self.check(&bytes, off, 4)?;
                    bytes[at..at + 4].fill(0xff);
                }
                FixupKind::Raw(RawRef::Local(id)) => {
                    let at = self.check(&bytes, off, 4)?;
                    bytes[at..at + 4].fill(0);
                    let Some((data, _)) = self.raw_in.get(id.0) else {
                        return Err(self.unsupported(format!("raw resource {} not given", id.0)));
                    };
                    let r = self.raw(data);
                    fields.push((off, Value::Raw(r)));
                }
                FixupKind::Raw(RawRef::External { .. }) => {
                    return Err(self.unsupported("a raw resource in a shared cache"));
                }
                FixupKind::Pointer(_) => return Err(self.unsupported("a bare pointer")),
                FixupKind::TagOffset { .. } => {
                    return Err(self.unsupported("a reference into another tag's bytes"));
                }
                // A scenario BSP descriptor: its three words (file offset,
                // size, address) are the build's. One `Value::Bsp` stands
                // for all three, at the first.
                FixupKind::Bsp { field, .. } => {
                    let at = self.check(&bytes, off, 4)?;
                    bytes[at..at + 4].fill(0);
                    if *field == BspField::FileOffset {
                        self.check(&bytes, off, 12)?;
                        bytes[at..at + 12].fill(0);
                        fields.push((off, Value::Bsp));
                    }
                }
            }
        }
        fields.sort_by_key(|(o, _)| *o);
        self.nodes[index] = Node {
            bytes,
            count,
            size,
            align: b.align.max(1),
            fields,
        };
        Ok(())
    }

    fn child(&mut self, b: &Block, count: u32, size: u32) -> Result<u32> {
        let index = self.nodes.len();
        self.nodes.push(Node::default());
        self.node(index, b, count, size)?;
        Ok(index as u32)
    }

    fn raw(&mut self, data: &[u8]) -> u32 {
        let hash = sha256(data);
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
}

impl Built {
    /// The tag as one of a BSP region (`sbsp`, `ltmp`): the build lays it
    /// out in the region its scenario's descriptor names.
    pub fn in_bsp_region(mut self) -> Self {
        if let Body::Tree(t) = &mut self.tag.body {
            t.region = tags::repo::Region::Bsp;
        }
        self
    }

    /// Lays `root` out as the tag `key`. `raw` are the converted tag's raw
    /// resources (bytes and alignment) its `Raw(Local)` fixups index;
    /// `own` is the converter's stand-in for the tag's own datum, if it
    /// has one; `payload` is kept as a resource no field names.
    pub fn new(
        key: TagKey,
        root: &Block,
        raw: &[(Vec<u8>, u32)],
        own: Option<TagId>,
        refs: &Refs,
        payload: Option<&[u8]>,
    ) -> Result<Self> {
        Self::new_in(Game::Halo1, key, root, raw, own, refs, payload)
    }

    /// [`Built::new`] for a tag of `game`: the references under that game's
    /// prefix are its own, every other one is a Halo 2 template. The tag
    /// carries the game's format marker ([`Game::format`]).
    pub fn new_in(
        game: Game,
        key: TagKey,
        root: &Block,
        raw: &[(Vec<u8>, u32)],
        own: Option<TagId>,
        refs: &Refs,
        payload: Option<&[u8]>,
    ) -> Result<Self> {
        let mut lay = Lay {
            key: &key,
            own,
            refs,
            nodes: vec![Node::default()],
            raws: Vec::new(),
            bytes: Vec::new(),
            by_hash: HashMap::new(),
            losses: Vec::new(),
            raw_in: raw,
        };
        let size = root.bytes.len() as u32;
        lay.node(0, root, 1, size)?;
        if let Some(p) = payload {
            lay.raw(p);
        }
        let mut losses = std::mem::take(&mut lay.losses);
        losses.dedup();
        let raws = std::mem::take(&mut lay.bytes);
        let tree = Tree {
            nodes: std::mem::take(&mut lay.nodes),
            raws: std::mem::take(&mut lay.raws),
            losses,
            format: game.format(),
            ..Tree::default()
        };
        let mut templates: Vec<TagKey> = Vec::new();
        for n in &tree.nodes {
            for (_, v) in &n.fields {
                if let Value::Ref(k) = v
                    && !game.owns(k)
                    && !templates.contains(k)
                {
                    templates.push(k.clone());
                }
            }
        }
        Ok(Built {
            tag: LooseTag {
                key,
                body: Body::Tree(tree),
            },
            raws,
            templates,
        })
    }
}

impl Store {
    /// Puts a converted tag under the dedup rules. Its inputs hash covers
    /// the converter version and the tag as converted (its tree and the
    /// hashes of its raw resources): Halo 1 tags carry no layout a
    /// converter could take addresses out with, so what the source gave is
    /// read off what it became. A key the store has from the same content
    /// is [`Outcome::Reused`]; the raw bytes are written only for a tag
    /// that is stored.
    pub fn put_built(&mut self, source: &Source, converter: u32, built: &Built) -> Result<Outcome> {
        let bytes = tags::repo::format::encode(&built.tag);
        let inputs = self.built_inputs(&built.tag.key, converter, &bytes);
        match self.decide(&built.tag.key, source, inputs)? {
            Action::DiscWins => return Ok(Outcome::DiscWins),
            Action::Reuse { variant } => return Ok(Outcome::Reused { variant }),
            Action::Convert => {}
        }
        for r in &built.raws {
            self.repo().put_raw(r)?;
        }
        self.put(source, converter, &built.tag, inputs)
    }

    pub(crate) fn built_inputs(&mut self, key: &TagKey, converter: u32, bytes: &[u8]) -> crate::InputsHash {
        let inputs = Inputs::new(converter).source(bytes).finish();
        if self.tracing() {
            self.trace_built(key, inputs, sha256(bytes));
        }
        inputs
    }
}

/// The groups whose stored Halo 1 tag a build reads a payload from: a
/// sound's samples and tables, a string list's rows, a sky's model scale.
/// One without a [`payload_of`] cannot build.
pub const PAYLOAD_GROUPS: [map::FourCC; 3] = [
    map::FourCC(*b"snd!"),
    map::FourCC(*b"unic"),
    map::FourCC(*b"sky "),
];

pub use level_store::payload_of;
