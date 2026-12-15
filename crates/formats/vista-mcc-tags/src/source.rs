//! A Halo 2 Vista or MCC map as a [`TagSource`]: each tag of the map read
//! into a position-free [`LooseTag`] tree with the Vista/MCC layouts of
//! [`crate::schema`], as `tag_repo_build::MapSource` does for an Xbox map.
//!
//! The metadata is one region of [`Memory`] at the header's mask. A tag is
//! walked from its root: every block and data reference becomes a child
//! node, a tag reference or datum a [`Value::Ref`] to the slot's group and
//! name, a string id its text, and a raw pointer a [`Value::Raw`] read from
//! the file its top two bits name. A tag of the shared map (an index entry
//! with no data here) reads as `None`; [`VistaMccSource::shared_keys`] lists them.
//! A walk that fails is an error naming the tag, the field and the reason.
//!
//! The node building is written here, not taken from `tag-repo-build`: its
//! walker is private to `MapSource` and reads an Xbox [`map::Map`].
//!
//! See `docs/formats/tags/vista-mcc-layouts.md`, "Reading a Vista/MCC map".
use map::{FourCC, RawPointer, ResourceFile, TagId};
use vista_mcc_map::VistaMccMap;
use std::collections::HashMap;
use tags::bytes::u32_at;
use tags::repo::{
    Body, Error, LooseTag, Node, Origin, RawRes, Region, Result, TagKey, TagSource, Tree, Value,
    sha256,
};
use tags::schema::{Field, Memory, Schema, Struct, visit};

/// Groups whose paired raw sizes are noise (as in `tag_repo_build`): the
/// length is at least the distance to the next raw start.
const NOISY_SIZES: [&[u8; 4]; 2] = [b"matg", b"scnr"];

/// Raw lengths an element states that the schema does not pair: (group,
/// element size, raw field, length field). A Vista bitmap image's LOD 0 is
/// one zlib stream of exactly its `+0x34` bytes (V: 1859 of 1859 on the
/// owner's three maps); read to the next raw start instead, a start inside
/// the stream cut it short.
const STATED_SIZES: [(&[u8; 4], u32, u32, u32); 1] = [(b"bitm", 0x74, 0x1c, 0x34)];

/// Deepest block nesting a walk follows.
const MAX_DEPTH: usize = 64;

/// A Vista/MCC map's tags as [`LooseTag`]s. Raw resources are read from the map,
/// or from a shared cache given with [`VistaMccSource::set_cache`].
pub struct VistaMccSource<'m> {
    map: &'m VistaMccMap,
    schema: Schema,
    mem: Memory,
    /// First address of tag data (past the index).
    data_start: u32,
    /// Which cache this map is to the others (`Local` for a level).
    own_file: ResourceFile,
    /// Main menu, shared, campaign shared.
    caches: [Option<&'m VistaMccMap>; 3],
    /// Sorted raw starts of each file, by [`file_slot`], built on first use.
    starts: [Option<Vec<u32>>; 4],
    keys: Vec<TagKey>,
    by_key: HashMap<TagKey, usize>,
    shared: Vec<TagKey>,
    /// Where each raw resource read so far is: hash → (file, offset, len).
    raws: HashMap<[u8; 32], (ResourceFile, u32, u32)>,
}

impl<'m> VistaMccSource<'m> {
    /// Read `map` with [`crate::schema`] of its kind.
    pub fn new(map: &'m VistaMccMap) -> Result<Self> {
        Self::with_schema(map, crate::schema(map.kind()))
    }

    /// Read `map` with these layouts.
    pub fn with_schema(map: &'m VistaMccMap, schema: Schema) -> Result<Self> {
        let mem = memory(map)?;
        let h = map.header();
        let own_file = match h.cache_type {
            map::CacheType::MainMenu => ResourceFile::MainMenu,
            map::CacheType::Shared => ResourceFile::Shared,
            map::CacheType::SinglePlayerShared => ResourceFile::SinglePlayerShared,
            _ => ResourceFile::Local,
        };
        let mut keys = Vec::new();
        let mut by_key = HashMap::new();
        let mut shared = Vec::new();
        for (slot, t) in map.slots().iter().enumerate() {
            let Some(t) = t else { continue };
            let key = TagKey::new(t.group, map.name(slot).unwrap_or_default());
            if t.external() {
                shared.push(key);
            } else {
                by_key.insert(key.clone(), slot);
                keys.push(key);
            }
        }
        Ok(VistaMccSource {
            map,
            schema,
            mem,
            data_start: h.mask.saturating_add(h.index_size),
            own_file,
            caches: [None; 3],
            starts: [None, None, None, None],
            keys,
            by_key,
            shared,
            raws: HashMap::new(),
        })
    }

    /// Give the cache `file` names (main menu, shared or campaign shared):
    /// raw pointers into it are read from `cache`. `Local` is ignored.
    pub fn set_cache(&mut self, file: ResourceFile, cache: &'m VistaMccMap) {
        if let Some(i) = cache_slot(file) {
            self.caches[i] = Some(cache);
            self.starts[file_slot(file)] = None;
        }
    }

    /// The tags of the shared map this map's index names (no data here).
    pub fn shared_keys(&self) -> &[TagKey] {
        &self.shared
    }

    /// The map.
    pub fn map(&self) -> &'m VistaMccMap {
        self.map
    }

    /// The shared caches given with [`VistaMccSource::set_cache`].
    pub fn cache_maps(&self) -> Vec<&'m VistaMccMap> {
        self.caches.iter().flatten().copied().collect()
    }

    /// The map that holds the bytes a raw pointer into `file` names.
    fn file_map(&self, file: ResourceFile) -> Option<&'m VistaMccMap> {
        if file == ResourceFile::Local || file == self.own_file {
            return Some(self.map);
        }
        self.caches[cache_slot(file)?]
    }

    /// Read one of this map's tags (slot `slot`).
    fn walk(&mut self, key: &TagKey, slot: usize) -> Result<LooseTag> {
        let fail = |at: &str, why: &str| Error::Invalid(format!("{key}: {at}: {why}"));
        let t = self.map.slots()[slot].expect("a used slot");
        let root = match self.schema.groups.get(&t.group) {
            Some(r) => r.clone(),
            None => return Err(fail("root", "no layout for the group")),
        };
        if t.size == 0 {
            // A whole tag the compiler shared: the entry has no size and
            // the address of another tag's bytes.
            let owner = self.map.slots().iter().enumerate().find_map(|(i, o)| {
                let o = o.as_ref()?;
                let inside = o.size > 0 && t.address >= o.address && t.address - o.address < o.size;
                inside.then_some((i, o.address, o.group))
            });
            match owner {
                None => return Err(fail("root", "a tag with no bytes, at no other tag's")),
                Some((i, address, group)) if address == t.address => {
                    return Ok(LooseTag {
                        key: key.clone(),
                        body: Body::Alias {
                            owner: TagKey::new(group, self.map.name(i).unwrap_or_default()),
                            offset: 0,
                        },
                    });
                }
                // Inside another tag: it reads as its own copy of the bytes
                // its layout reaches.
                Some(_) => {}
            }
        } else if t.size < root.size {
            return Err(fail(
                "root",
                &format!(
                    "the tag is {:#x} bytes, its root layout {:#x}",
                    t.size, root.size
                ),
            ));
        }
        let mut w = Walker {
            group: t.group,
            src: self,
            nodes: Vec::new(),
            seen: HashMap::new(),
            raws: Vec::new(),
            raw_index: HashMap::new(),
            losses: Vec::new(),
        };
        match w.node(&root, t.address, 1, &mut Vec::new(), (0, 0)) {
            Ok(_) => Ok(LooseTag {
                key: key.clone(),
                body: Body::Tree(Tree {
                    region: Region::Metadata,
                    format: Default::default(),
                    nodes: w.nodes,
                    raws: w.raws,
                    losses: w.losses,
                }),
            }),
            Err(Walk::Failed(f)) => Err(fail(&f.place(), &f.why)),
            Err(Walk::Fatal(e)) => Err(e),
        }
    }

    /// The sorted raw starts of `file`'s map.
    fn starts(&mut self, file: ResourceFile) -> Result<&[u32]> {
        let i = file_slot(file);
        if self.starts[i].is_none() {
            let map = self
                .file_map(file)
                .ok_or_else(|| Error::Invalid(format!("no {file:?} cache to read")))?;
            let own = if map_is(self.map, map) {
                self.own_file
            } else {
                file
            };
            let starts = if map_is(self.map, map) {
                raw_starts(&self.schema, map, &self.mem, own)
            } else {
                raw_starts(&self.schema, map, &memory(map)?, own)
            };
            self.starts[i] = Some(starts);
        }
        Ok(self.starts[i].as_deref().expect("built"))
    }
}

fn map_is(a: &VistaMccMap, b: &VistaMccMap) -> bool {
    std::ptr::eq(a, b)
}

/// The metadata as one region at the mask.
fn memory(map: &VistaMccMap) -> Result<Memory> {
    let h = map.header();
    let meta = map.memory(h.mask, h.meta_size)?.to_vec();
    Ok(Memory::from_regions(
        vec![(h.mask, meta)],
        vec![(h.mask, h.mask.saturating_add(h.meta_size))],
    ))
}

/// Index of a shared cache in [`VistaMccSource::caches`].
fn cache_slot(f: ResourceFile) -> Option<usize> {
    match f {
        ResourceFile::Local => None,
        ResourceFile::MainMenu => Some(0),
        ResourceFile::Shared => Some(1),
        ResourceFile::SinglePlayerShared => Some(2),
    }
}

/// Index of a file in [`VistaMccSource::starts`].
fn file_slot(f: ResourceFile) -> usize {
    cache_slot(f).map_or(0, |i| i + 1)
}

/// The selector a raw pointer into `f` carries.
fn selector(f: ResourceFile) -> u32 {
    cache_slot(f).map_or(0, |i| i as u32 + 1)
}

/// Every raw pointer into `map`'s own file that any of its tags holds
/// (selector 0, or `own`'s), and the starts and ends of the file's other
/// regions: the next one bounds a resource with no stored length.
fn raw_starts(schema: &Schema, map: &VistaMccMap, mem: &Memory, own: ResourceFile) -> Vec<u32> {
    let own_selector = selector(own);
    let mut starts = Vec::new();
    for t in map.tags() {
        let Some(root) = schema.groups.get(&t.group).filter(|_| !t.external()) else {
            continue;
        };
        let _ = visit(root, t.address, mem, &mut |s, e, _| {
            for (&o, f) in &s.fields {
                if matches!(f, Field::Raw) {
                    let v = u32_at(e, o as usize);
                    if v != u32::MAX && v != 0 && (v >> 30 == 0 || v >> 30 == own_selector) {
                        starts.push(v & 0x3fff_ffff);
                    }
                }
            }
        });
    }
    let h = map.header();
    let (raw_at, raw_len) = h.raw_table;
    starts.extend([
        raw_at,
        raw_at.saturating_add(raw_len),
        h.tag_names.index_offset,
        h.tag_names.data_offset,
        h.strings.index_offset,
        h.strings.data_offset,
        h.meta_offset,
        u32::try_from(map.bytes().len()).unwrap_or(u32::MAX),
    ]);
    starts.extend(h.string_block);
    if let Some((at, len)) = h.locale {
        starts.extend([at, at.saturating_add(len)]);
    }
    starts.retain(|s| *s != 0);
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// Length of the resource at `offset` in a file of `file_len` bytes:
/// `size` when trusted, else up to the next start that is not a sibling
/// (and at least `size`). As `tag_repo_build`'s `RawFile::extent`.
fn extent(
    starts: &[u32],
    file_len: usize,
    offset: u32,
    size: Option<u32>,
    exact: bool,
    siblings: &[u32],
) -> u32 {
    let cap = u32::try_from(file_len.saturating_sub(offset as usize)).unwrap_or(u32::MAX);
    if exact && let Some(s) = size.filter(|s| *s > 0) {
        return s.min(cap);
    }
    let i = starts.partition_point(|&x| x <= offset);
    let next = starts[i..]
        .iter()
        .copied()
        .find(|x| !siblings.contains(x))
        .unwrap_or(offset.saturating_add(cap));
    size.unwrap_or(0).max(next - offset).min(cap)
}

/// Where a walk failed: block offsets from the root, the element, the
/// field's offset in it, and why.
struct Failure {
    path: Vec<u32>,
    element: u32,
    offset: u32,
    why: String,
}

impl Failure {
    fn place(&self) -> String {
        place(&self.path, self.element, self.offset)
    }
}

/// `root +0x10`, or `block 0x20/0x8 element 3 +0x10`: field `offset` of
/// element `element` of the array at block path `path`.
fn place(path: &[u32], element: u32, offset: u32) -> String {
    if path.is_empty() {
        return format!("root +{offset:#x}");
    }
    let path: Vec<String> = path.iter().map(|o| format!("{o:#x}")).collect();
    format!("block {} element {element} +{offset:#x}", path.join("/"))
}

enum Walk {
    Failed(Failure),
    Fatal(Error),
}

enum RawError {
    Failed(String),
    Fatal(Error),
}

/// Builds one tag's nodes.
struct Walker<'a, 'm> {
    src: &'a mut VistaMccSource<'m>,
    group: FourCC,
    nodes: Vec<Node>,
    /// (address, byte length, layout) → node.
    seen: HashMap<(u32, u32, usize), u32>,
    raws: Vec<RawRes>,
    raw_index: HashMap<RawRes, u32>,
    losses: Vec<String>,
}

/// A walk failure at element `element`, field `offset`, of the array at
/// `path`.
fn failed(path: &[u32], element: u32, offset: u32, why: String) -> Walk {
    Walk::Failed(Failure {
        path: path.to_vec(),
        element,
        offset,
        why,
    })
}

impl Walker<'_, '_> {
    /// `count` elements of `s` at `at` as a node; its index. `path` holds
    /// the block offsets from the root to this array, and `from` the element
    /// and field offset of the pointer to it in its parent (for a failure).
    fn node(
        &mut self,
        s: &Struct,
        at: u32,
        count: u32,
        path: &mut Vec<u32>,
        from: (u32, u32),
    ) -> std::result::Result<u32, Walk> {
        let n = s.size.saturating_mul(count);
        let key = (at, n, s as *const Struct as usize);
        if let Some(&i) = self.seen.get(&key) {
            return Ok(i);
        }
        let parent = &path[..path.len().saturating_sub(1)];
        let mut bytes = self.array(s, at, count, path.len()).map_err(|why| failed(parent, from.0, from.1, why))?;
        let index = self.nodes.len() as u32;
        self.seen.insert(key, index);
        let data = s.size == 1 && s.fields.is_empty();
        self.nodes.push(Node {
            bytes: Vec::new(),
            count: if data { n } else { count },
            size: s.size,
            align: s.align.max(1),
            fields: Vec::new(),
        });
        let mut fields = Vec::new();
        for i in 0..count {
            let e = i * s.size;
            for (&o, f) in &s.fields {
                let at_f = e + o;
                let w = |b: &[u8], k: u32| u32_at(b, (at_f + k) as usize);
                let f = f.resolve(&bytes[e as usize..(e + s.size) as usize]);
                match f {
                    Field::Block(child) => {
                        let c = w(&bytes, 0);
                        let a = w(&bytes, 4);
                        if c == 0 {
                            // Empty: the builder writes address zero.
                            bytes[(at_f + 4) as usize..(at_f + 8) as usize].fill(0);
                            continue;
                        }
                        if a == 0 {
                            // A count with a null address: bytes kept.
                            continue;
                        }
                        path.push(o);
                        let sub = self.node(child, a, c, path, (i, o));
                        path.pop();
                        let sub = sub?;
                        bytes[(at_f + 4) as usize..(at_f + 8) as usize].fill(0);
                        let is_data = child.size == 1 && child.fields.is_empty();
                        fields.push((
                            at_f,
                            if is_data {
                                Value::Data(sub)
                            } else {
                                Value::Block(sub)
                            },
                        ));
                    }
                    Field::TagRef | Field::TagId => {
                        let d_at = if matches!(f, Field::TagRef) { 4 } else { 0 };
                        let d = w(&bytes, d_at);
                        // A null reference; some fields hold 0 for it.
                        if d == u32::MAX || d == 0 {
                            continue;
                        }
                        let map = self.src.map;
                        let Some(t) = map.tag(TagId(d)) else {
                            return Err(failed(path, i, o, format!("datum {d:#010x} names no tag")));
                        };
                        let k = TagKey::new(t.group, map.name(TagId(d).index()).unwrap_or_default());
                        let p = (at_f + d_at) as usize;
                        bytes[p..p + 4].fill(0);
                        fields.push((at_f + d_at, Value::Ref(k)));
                    }
                    Field::StringId => {
                        let v = w(&bytes, 0);
                        if v == 0 {
                            continue;
                        }
                        let Some(text) = self.src.map.string((v & 0x00ff_ffff) as usize) else {
                            return Err(failed(path, i, o, format!("unknown string id {v:#x}")));
                        };
                        bytes[at_f as usize..(at_f + 4) as usize].fill(0);
                        fields.push((at_f, Value::String(text.to_owned())));
                    }
                    Field::Raw => {
                        let v = w(&bytes, 0);
                        if v == 0 || v == u32::MAX {
                            continue;
                        }
                        let elem = bytes[e as usize..(e + s.size) as usize].to_vec();
                        let raw = match self.raw(s, &elem, o, v, path.is_empty()) {
                            Ok(r) => r,
                            Err(RawError::Failed(why)) => return Err(failed(path, i, o, why)),
                            Err(RawError::Fatal(err)) => return Err(Walk::Fatal(err)),
                        };
                        match raw {
                            Some(r) => {
                                bytes[at_f as usize..(at_f + 4) as usize].fill(0);
                                fields.push((at_f, Value::Raw(r)));
                            }
                            None => {
                                // In a cache that was not given: left empty
                                // (a null pointer), and said.
                                let at = place(path, i, o);
                                self.losses.push(format!(
                                    "{at}: raw pointer {v:#010x} left empty: its cache was not given"
                                ));
                                bytes[at_f as usize..(at_f + 4) as usize].fill(0xff);
                            }
                        }
                    }
                    Field::Bsp => {
                        if (0..3).all(|k| w(&bytes, k * 4) == 0) {
                            continue;
                        }
                        bytes[at_f as usize..(at_f + 12) as usize].fill(0);
                        fields.push((at_f, Value::Bsp));
                    }
                    Field::Word | Field::NodeData | Field::RawSize(_) => {}
                }
            }
        }
        fields.sort_by_key(|f| f.0);
        let node = &mut self.nodes[index as usize];
        node.bytes = bytes;
        node.fields = fields;
        Ok(index)
    }

    /// The bytes of `count` elements of `s` at `at`, `depth` blocks below
    /// the root; they must lie in the tag data.
    fn array(&self, s: &Struct, at: u32, count: u32, depth: usize) -> std::result::Result<Vec<u8>, String> {
        if depth > MAX_DEPTH {
            return Err("blocks nested too deep".into());
        }
        let Some(n) = s.size.checked_mul(count) else {
            return Err(format!("{count} elements of {:#x} bytes: too large", s.size));
        };
        if at < self.src.data_start {
            return Err(format!("array at {at:#x} is not in the tag data"));
        }
        match self.src.mem.slice(at, n) {
            Some(b) => Ok(b.to_vec()),
            None => Err(format!(
                "array at {at:#x} ({count} elements of {:#x} bytes) runs past the metadata",
                s.size
            )),
        }
    }

    /// The raw resource of field `o` (value `v`) in element `elem` of `s`;
    /// `None` when it is in a shared cache that was not given.
    fn raw(
        &mut self,
        s: &Struct,
        elem: &[u8],
        o: u32,
        v: u32,
        root: bool,
    ) -> std::result::Result<Option<u32>, RawError> {
        let p = RawPointer::decode(v).expect("not null");
        let Some(map) = self.src.file_map(p.file) else {
            return Ok(None);
        };
        let size = s
            .fields
            .iter()
            .find_map(|(&k, f)| {
                matches!(f, Field::RawSize(of) if *of == o).then(|| u32_at(elem, k as usize))
            })
            .or_else(|| {
                STATED_SIZES
                    .iter()
                    .find(|(g, size, raw, _)| self.group == FourCC(**g) && s.size == *size && o == *raw)
                    .map(|&(_, _, _, k)| u32_at(elem, k as usize))
            });
        let exact = size.is_some() && !NOISY_SIZES.iter().any(|g| self.group == FourCC(**g));
        let siblings: Vec<u32> = s
            .fields
            .iter()
            .filter(|(k, f)| **k != o && matches!(f, Field::Raw))
            .map(|(&k, _)| u32_at(elem, k as usize))
            .filter(|x| *x >> 30 == v >> 30)
            .map(|x| x & 0x3fff_ffff)
            .collect();
        let file_len = map.bytes().len();
        if p.offset as usize >= file_len {
            return Err(RawError::Failed(format!(
                "raw pointer {v:#010x} is past the end of its file ({file_len:#x} bytes)"
            )));
        }
        let starts = self.src.starts(p.file).map_err(RawError::Fatal)?;
        // The globals' locale tables say their own lengths (the index is
        // eight bytes a string, the text a byte count beside it).
        let locale = (root && self.group == FourCC(*b"matg"))
            .then(|| tags::localization::matg_locale_raw_len(elem, o))
            .flatten()
            .and_then(|n| u32::try_from(n).ok());
        let len = match locale {
            Some(n) => n.min(u32::try_from(file_len - p.offset as usize).unwrap_or(u32::MAX)),
            None => extent(starts, file_len, p.offset, size, exact, &siblings),
        };
        let bytes = map
            .file_range(p.offset, len)
            .map_err(|e| RawError::Failed(format!("raw pointer {v:#010x}: {e}")))?;
        let hash = sha256(bytes);
        self.src.raws.insert(hash, (p.file, p.offset, len));
        // A shared cache's own resources are where every other map points
        // at them: the same tag reads the same from either.
        let file = match p.file {
            ResourceFile::Local => self.src.own_file,
            f => f,
        };
        let origin = match file {
            ResourceFile::Local => Origin::Local,
            file => Origin::External {
                file,
                offset: p.offset,
            },
        };
        Ok(Some(self.push_raw(RawRes { origin, len, hash })))
    }

    fn push_raw(&mut self, r: RawRes) -> u32 {
        if let Some(&i) = self.raw_index.get(&r) {
            return i;
        }
        let i = self.raws.len() as u32;
        self.raws.push(r.clone());
        self.raw_index.insert(r, i);
        i
    }
}

impl TagSource for VistaMccSource<'_> {
    /// This map's own tags, in slot order (not the shared map's).
    fn keys(&self) -> Vec<TagKey> {
        self.keys.clone()
    }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        let Some(&slot) = self.by_key.get(key) else {
            return Ok(None);
        };
        self.walk(key, slot).map(Some)
    }

    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        let &(file, offset, len) = self
            .raws
            .get(&raw.hash)
            .ok_or_else(|| Error::Invalid(format!("raw {} not read from this map", raw.hex())))?;
        let map = self
            .file_map(file)
            .ok_or_else(|| Error::Invalid(format!("no {file:?} cache to read")))?;
        Ok(map.file_range(offset, len)?.to_vec())
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.map.groups().to_vec()
    }
}
