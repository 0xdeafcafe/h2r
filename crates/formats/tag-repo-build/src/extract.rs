//! Tags out of a retail map ([`MapSource`]).
//!
//! Each tag is walked with its group's layout from [`tags::schema`]:
//!
//! - a tag [`Relocator::check`] accepts is taken whole;
//! - a tag in a BSP region (`sbsp`, `ltmp`) is checked the same way against
//!   that region's bytes;
//! - any other tag (every `scnr`, a few others) is taken field by field: the
//!   root's words must hold no undescribed address, and each root block is
//!   checked on its own ([`Relocator::block_field`]). A block the scenario
//!   editor grew outside every tag is read from the file when its layout has
//!   no block or raw field, and whole after [`MapSource::read_grown`]. A
//!   block that cannot be taken is left empty and recorded in
//!   [`tags::repo::Tree::losses`];
//! - a tag with no bytes of its own (index size 0) becomes an alias of the
//!   tag holding its address.
//!
//! Raw resources are read from the map or the shared cache their pointer
//! names. A resource's length is its paired size field when the schema has
//! one (with two known pairs the inference misses: a bitmap's first level of
//! detail, a sound chunk). Locale rows and text use their descriptors.
//! Otherwise the next raw start of the file gives the length.
//!
//! Versions: [`plan`] compares the tree's `extract.toml`
//! ([`tags::repo::store::ExtractRecord`]) with the disc and this build's
//! [`EXTRACT_VERSION`], tag file format and per-group [`Layouts`], and
//! [`update`] does the work: a map whole, or only the groups whose layout
//! hash moved. A map is recorded after its manifest, so an interrupted run
//! redoes the map it was in.
use tags::repo::store::{MapSet, PutReport};
use tags::repo::{
    Body, Error, LooseTag, Node, Origin, RawRes, Region, Result, TagKey, TagSource, Tree, Value,
    sha256,
};
use tags::bytes::u32_at;
use tags::schema::{
    Field, Memory, Refusal, Relocator, Schema, Struct, check_subtree_with, stray_with, visit, walk,
};
use map::{FourCC, Map, ResourceFile, TagId};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek};

/// A raw-size field the schema does not pair: `(group, block path, raw
/// offset, size offset, mask)`.
/// `(group, block path, raw offset, size offset, mask)`.
type SizeOverride = (&'static [u8; 4], &'static [u32], u32, u32, u32);

const SIZE_OVERRIDES: [SizeOverride; 2] = [
    // A bitmap image's level 0 (`0x1c`) and its byte length (`0x34`).
    (b"bitm", &[0x44], 0x1c, 0x34, u32::MAX),
    // A sound gestalt chunk: pointer, then size with a flag in the top bit.
    (b"ugh!", &[0x40], 0x0, 0x4, 0x7fff_ffff),
];

/// Groups whose paired raw sizes are noise (one instance per map): the
/// length is at least the distance to the next raw start. Their normal
/// forms cut a resource back to the stored size (`crate::normal`).
pub(crate) const NOISY_SIZES: [&[u8; 4]; 2] = [b"matg", b"scnr"];

/// One cache's file and its raw starts.
pub struct RawFile<R> {
    map: Map<R>,
    /// Sorted local raw starts (and region bounds) of the file, found when a
    /// resource with no stored length is first met: they take a read of all
    /// its tags.
    starts: Option<Vec<u32>>,
    len: u64,
}

impl<R: Read + Seek> RawFile<R> {
    /// Index the raw starts of `map`.
    pub fn new(schema: &Schema, map: Map<R>) -> Result<Self> {
        let mut file = RawFile::unread(map);
        file.starts = Some(raw_starts(schema, &mut file.map)?);
        Ok(file)
    }

    /// `map` with its raw starts still to be indexed.
    fn unread(map: Map<R>) -> Self {
        let len = map.storage_length();
        RawFile { map, starts: None, len }
    }

    fn read(&mut self, offset: u32, len: u32) -> Result<Vec<u8>> {
        Ok(self.map.read_file_range(offset.into(), len.into())?)
    }

    /// Length of the resource at `offset`: `size` when trusted, else up to
    /// the next start that is not a sibling (and at least `size`).
    fn extent(
        &mut self,
        schema: &Schema,
        offset: u32,
        size: Option<u32>,
        exact: bool,
        siblings: &[u32],
    ) -> Result<u32> {
        let cap = u32::try_from(self.len.saturating_sub(u64::from(offset))).unwrap_or(u32::MAX);
        if exact && let Some(s) = size.filter(|s| *s > 0) {
            return Ok(s.min(cap));
        }
        let starts = match &mut self.starts {
            Some(starts) => starts,
            none => none.insert(raw_starts(schema, &mut self.map)?),
        };
        let i = starts.partition_point(|&x| x <= offset);
        let next = starts[i..]
            .iter()
            .copied()
            .find(|x| !siblings.contains(x))
            .unwrap_or(offset.saturating_add(cap));
        Ok(size.unwrap_or(0).max(next - offset).min(cap))
    }
}

/// The three shared caches, for pointers into them. Any may be missing; a
/// tag pointing into a missing one fails to extract.
pub struct SharedFiles<R> {
    /// `mainmenu.map`, `shared.map`, `single_player_shared.map`.
    pub files: [Option<RawFile<R>>; 3],
    /// Hashes of shared resources already read: (file, offset, length).
    hashes: HashMap<(usize, u32, u32), [u8; 32]>,
    /// Take a pointer into a cache that was not supplied as its place
    /// alone (no length unless stored, no hash), instead of refusing.
    pub unread_ok: bool,
}

impl<R: Read + Seek> Default for SharedFiles<R> {
    fn default() -> Self {
        SharedFiles {
            files: [None, None, None],
            hashes: HashMap::new(),
            unread_ok: false,
        }
    }
}

impl<R: Read + Seek> SharedFiles<R> {
    /// Add a shared cache by its file.
    pub fn set(&mut self, schema: &Schema, file: ResourceFile, map: Map<R>) -> Result<()> {
        if let Some(i) = shared_slot(file) {
            self.files[i] = Some(RawFile::new(schema, map)?);
        }
        Ok(())
    }

    /// Add a shared cache of which nothing but its index is read until a
    /// pointer goes into it: most resources have their length stored, and
    /// those need no more of it than their own bytes.
    pub fn set_unread(&mut self, file: ResourceFile, map: Map<R>) {
        if let Some(i) = shared_slot(file) {
            self.files[i] = Some(RawFile::unread(map));
        }
    }
}

fn shared_slot(f: ResourceFile) -> Option<usize> {
    match f {
        ResourceFile::Local => None,
        ResourceFile::MainMenu => Some(0),
        ResourceFile::Shared => Some(1),
        ResourceFile::SinglePlayerShared => Some(2),
    }
}

/// Every local raw pointer any tag of `map` holds (whether its tag
/// relocates or not), the BSP regions, the low-detail region and the tag
/// index: the next one bounds a resource with no stored length.
fn raw_starts<R: Read + Seek>(schema: &Schema, map: &mut Map<R>) -> Result<Vec<u32>> {
    let mem = Memory::of(map)?;
    let meta = map.metadata_space();
    let mut starts = Vec::new();
    for t in map.tags().to_vec() {
        let (Some(root), Some(l)) = (schema.groups.get(&t.group), t.location) else {
            continue;
        };
        if Some(l.space) != meta {
            starts.push(u32::try_from(l.space.file_offset).unwrap_or(u32::MAX));
            continue;
        }
        if l.size == 0 {
            continue;
        }
        let _ = visit(root, l.address, &mem, &mut |s, e, _| {
            for (&o, f) in &s.fields {
                if matches!(f, Field::Raw) {
                    let v = u32_at(e, o as usize);
                    if v != u32::MAX && v != 0 && v >> 30 == 0 {
                        starts.push(v);
                    }
                }
            }
        });
    }
    let h = map.header();
    starts.push(h.index_offset);
    if h.low_detail_size > 0 {
        starts.push(h.low_detail_offset);
        starts.push(h.low_detail_offset + h.low_detail_size);
    }
    starts.sort_unstable();
    starts.dedup();
    Ok(starts)
}

/// Why a tag did not come out of a map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The tag.
    pub key: TagKey,
    /// Why, readably.
    pub why: String,
}

/// A retail map as a [`TagSource`]. Raw resources are read on demand, from
/// the map or the shared caches.
pub struct MapSource<'s, R> {
    schema: &'s Schema,
    map: RawFile<R>,
    shared: &'s mut SharedFiles<R>,
    rel: Relocator<'s>,
    tags: Vec<map::Tag>,
    by_key: HashMap<TagKey, usize>,
    by_datum: HashMap<u32, usize>,
    strings: Vec<Option<String>>,
    groups: Vec<map::TagGroup>,
    /// Where each raw resource read so far is: hash → (file, offset, len).
    raws: HashMap<[u8; 32], (ResourceFile, u32, u32)>,
    /// BSP-region memory per region base, built on first use.
    bsp_memory: HashMap<u64, Memory>,
    /// Keep the bytes of every raw resource read, for [`MapSource::take_raw`].
    pub keep_raw: bool,
    /// Which cache this map is to the others (`Local` for a level).
    own_file: ResourceFile,
    kept: Vec<([u8; 32], Vec<u8>)>,
    /// Every resource read from this map's own file: (offset, length,
    /// hash), for its extent table ([`store_skeleton`]).
    local_places: Vec<(u64, u64, [u8; 32])>,
    /// Arrays an edit replaced in the bytes of a tag it grew, as (address,
    /// byte length) ([`MapSource::add_replaced`]).
    replaced: Vec<(u32, u32)>,
    /// The map's low-detail region, read on first use (`Some(None)`: the
    /// map has none).
    low_detail_region: Option<Option<tags::repo::LowDetail>>,
}

impl<'s, R: Read + Seek> MapSource<'s, R> {
    /// Open `map`; pointers into the shared caches read from `shared`.
    pub fn new(
        schema: &'s Schema,
        mut map: Map<R>,
        shared: &'s mut SharedFiles<R>,
    ) -> Result<Self> {
        let rel = Relocator::new(schema, &mut map)?;
        let own_file = match map.header().cache_type {
            map::CacheType::MainMenu => ResourceFile::MainMenu,
            map::CacheType::Shared => ResourceFile::Shared,
            map::CacheType::SinglePlayerShared => ResourceFile::SinglePlayerShared,
            _ => ResourceFile::Local,
        };
        let tags = map.tags().to_vec();
        let strings = map.strings().to_vec();
        let groups = map.groups().to_vec();
        let mut by_key = HashMap::new();
        let mut by_datum = HashMap::new();
        for (i, t) in tags.iter().enumerate() {
            by_key.insert(TagKey::new(t.group, t.name.clone().unwrap_or_default()), i);
            by_datum.insert(t.id.0, i);
        }
        Ok(MapSource {
            schema,
            map: RawFile::new(schema, map)?,
            shared,
            rel,
            tags,
            by_key,
            by_datum,
            strings,
            groups,
            raws: HashMap::new(),
            bsp_memory: HashMap::new(),
            low_detail_region: None,
            keep_raw: false,
            own_file,
            kept: Vec::new(),
            local_places: Vec::new(),
            replaced: Vec::new(),
        })
    }

    /// Words outside every field that are data on this map, not pointers
    /// ([`Memory::data_words`]): a caller that has checked them keeps the
    /// tags holding them from being taken with losses.
    pub fn data_words(&mut self, words: &[u32]) {
        self.rel.memory_mut().data_words(words);
    }

    /// Metadata of this map no tag owns that tags' arrays point into (the
    /// arrays an edit wrote for a pinned tag it grew,
    /// [`map::build::PinnedImage::grown`]): read as the tags' own.
    pub fn add_regions(&mut self, regions: impl IntoIterator<Item = (u32, Vec<u8>)>) {
        self.rel.memory_mut().add_regions(regions);
    }

    /// Reads the lists an edit of this map grew past its tags
    /// ([`Map::unowned_metadata`]) as the tags' own. For a map the level
    /// editor saved: without it such a list that holds lists of its own (a
    /// placed scenery's pathfinding) is a loss.
    pub fn read_grown(&mut self) -> Result<()> {
        let grown = self.map.map.unowned_metadata()?;
        self.add_regions(grown);
        Ok(())
    }

    /// The arrays an edit replaced in the bytes of a pinned tag it grew, as
    /// (address, byte length) ([`map::build::GrownTag::replaced`]). Nothing
    /// points at them any more, so no array of the tag's layout covers
    /// them; the check that a tag read by field is taken exactly counts
    /// them as described by the edit, not as bytes the read missed.
    pub fn add_replaced(&mut self, ranges: impl IntoIterator<Item = (u32, u32)>) {
        self.replaced.extend(ranges);
    }

    /// Raw resources read since the last call (with [`MapSource::keep_raw`]).
    pub fn take_raw(&mut self) -> Vec<([u8; 32], Vec<u8>)> {
        std::mem::take(&mut self.kept)
    }

    /// The map.
    pub fn map(&mut self) -> &mut Map<R> {
        &mut self.map.map
    }

    /// The map's string-ID table.
    pub fn strings(&self) -> &[Option<String>] {
        &self.strings
    }

    /// The key of the tag with this datum.
    pub fn key_of(&self, id: TagId) -> Option<TagKey> {
        let t = &self.tags[*self.by_datum.get(&id.0)?];
        Some(TagKey::new(t.group, t.name.clone().unwrap_or_default()))
    }

    /// Every tag in slot order.
    pub fn tags(&self) -> &[map::Tag] {
        &self.tags
    }

    /// Extract one tag, or say why not.
    pub fn extract(&mut self, id: TagId) -> Result<std::result::Result<LooseTag, Refused>> {
        let i = *self
            .by_datum
            .get(&id.0)
            .ok_or_else(|| Error::Invalid(format!("no tag {id}")))?;
        let t = self.tags[i].clone();
        let key = TagKey::new(t.group, t.name.clone().unwrap_or_default());
        let refuse = |why: String| {
            Ok(Err(Refused {
                key: key.clone(),
                why,
            }))
        };
        let Some(l) = t.location else {
            return refuse("no data".into());
        };
        let Some(root) = self.schema.groups.get(&t.group) else {
            return refuse("no layout for the group".into());
        };
        let meta = self.map.map.metadata_space();
        if Some(l.space) != meta {
            return self.extract_bsp(&t, key, root);
        }
        if l.size == 0 {
            let Some(owner) = self.rel.owner(l.address) else {
                return refuse("alias of no tag".into());
            };
            let start = self.rel.memory().region(l.address).expect("owned").0;
            if l.address != start {
                // Inside another tag: a depth-first copy of the owner has no
                // fixed offset for it, so the tag gets its own copy of the
                // bytes its layout reaches.
                return self.extract_inner(key, root, l.address);
            }
            let owner = self.key_of(owner).expect("owner in the index");
            return Ok(Ok(LooseTag {
                key,
                body: Body::Alias {
                    owner,
                    offset: l.address - start,
                },
            }));
        }
        let mut w = Walker::new(self, t.group);
        let whole = w.src.rel.check(id);
        let result = match whole {
            Ok(_) => w.node(root, l.address, 1, &mut Vec::new(), None),
            Err(_) => w.by_field(root, l.address),
        };
        match result {
            Ok(_) => {
                let tree = w.finish();
                Ok(Ok(LooseTag {
                    key,
                    body: Body::Tree(tree),
                }))
            }
            Err(WalkError::Refused(why)) => refuse(why),
            Err(WalkError::Fatal(e)) => Err(e),
        }
    }

    /// A tag whose bytes start inside another tag's, as a tree of its own.
    fn extract_inner(
        &mut self,
        key: TagKey,
        root: &'s Struct,
        address: u32,
    ) -> Result<std::result::Result<LooseTag, Refused>> {
        let (start, bytes) = self.rel.memory().region(address).expect("owned");
        let own = (start, start + bytes.len() as u32);
        if let Err(d) = check_subtree_with(
            root,
            address,
            1,
            own,
            self.rel.memory(),
            &mut Vec::new(),
            true,
        ) {
            return Ok(Err(Refused {
                key,
                why: format!(
                    "inside another tag: {:?} at {:x?} +{:#x}",
                    d.refusal, d.path, d.offset
                ),
            }));
        }
        let group = key.group;
        let mut w = Walker::new(self, group);
        match w.node(root, address, 1, &mut Vec::new(), None) {
            Ok(_) => Ok(Ok(LooseTag {
                key,
                body: Body::Tree(w.finish()),
            })),
            Err(WalkError::Refused(why)) => Ok(Err(Refused { key, why })),
            Err(WalkError::Fatal(e)) => Err(e),
        }
    }

    fn extract_bsp(
        &mut self,
        t: &map::Tag,
        key: TagKey,
        root: &'s Struct,
    ) -> Result<std::result::Result<LooseTag, Refused>> {
        let l = t.location.expect("located");
        let base = l.space.file_offset;
        if !self.bsp_memory.contains_key(&base) {
            // Every tag of this region, each its own region of memory, so
            // the walk checks tiling per tag.
            let mut regions = Vec::new();
            for o in self.tags.clone() {
                if let Some(ol) = o.location.filter(|ol| ol.space == l.space && ol.size > 0) {
                    regions.push((ol.address, self.map.map.read_tag_bytes(o.id)?));
                }
            }
            let mut spaces = vec![(
                l.space.virtual_base,
                l.space.virtual_base.saturating_add(l.space.size),
            )];
            if let Some(m) = self.map.map.metadata_space() {
                spaces.push((m.virtual_base, m.virtual_base.saturating_add(m.size)));
            }
            self.bsp_memory
                .insert(base, Memory::from_regions(regions, spaces));
        }
        let mem = self.bsp_memory.remove(&base).expect("built");
        let whole = walk(root, l.address, &mem).is_ok();
        let mut w = Walker::new(self, t.group);
        w.memory = Some(&mem);
        w.region = Region::Bsp;
        let result = if whole {
            w.node(root, l.address, 1, &mut Vec::new(), None)
        } else {
            w.by_field(root, l.address)
        };
        let out = match result {
            Ok(_) => {
                let tree = w.finish();
                Ok(Ok(LooseTag {
                    key,
                    body: Body::Tree(tree),
                }))
            }
            Err(WalkError::Refused(why)) => Ok(Err(Refused { key, why })),
            Err(WalkError::Fatal(e)) => Err(e),
        };
        self.bsp_memory.insert(base, mem);
        out
    }

    /// Where a raw resource this source has read sits: (file, offset, length).
    pub fn raw_place(&self, hash: &[u8; 32]) -> Option<(ResourceFile, u32, u32)> {
        self.raws.get(hash).copied()
    }

    /// Bytes of one of the files this source reads.
    pub fn read_raw(&mut self, file: ResourceFile, offset: u32, len: u32) -> Result<Vec<u8>> {
        match shared_slot(file) {
            None => self.map.read(offset, len),
            Some(i) => self.shared.files[i]
                .as_mut()
                .ok_or_else(|| Error::Invalid(format!("no {file:?} cache to read")))?
                .read(offset, len),
        }
    }

    /// The low-detail bitmap region (header `+0x158`, `+0x15c`).
    pub fn low_detail(&mut self) -> Result<Vec<u8>> {
        let h = self.map.map.header().clone();
        if h.low_detail_size == 0 {
            return Ok(Vec::new());
        }
        self.map.read(h.low_detail_offset, h.low_detail_size)
    }
}

enum WalkError {
    Refused(String),
    Fatal(Error),
}

impl From<Error> for WalkError {
    fn from(e: Error) -> Self {
        WalkError::Fatal(e)
    }
}

/// Builds one tag's nodes.
struct Walker<'a, 's, R> {
    src: &'a mut MapSource<'s, R>,
    group: FourCC,
    /// Memory to read arrays from (a BSP region), else the map's metadata.
    memory: Option<&'a Memory>,
    region: Region,
    nodes: Vec<Node>,
    /// (address or file offset, byte length, layout, from the file) → node.
    seen: HashMap<(u32, u32, usize, bool), u32>,
    raws: Vec<RawRes>,
    raw_index: HashMap<RawRes, u32>,
    losses: Vec<String>,
}

impl<'a, 's, R: Read + Seek> Walker<'a, 's, R> {
    fn new(src: &'a mut MapSource<'s, R>, group: FourCC) -> Self {
        Walker {
            src,
            group,
            memory: None,
            region: Region::Metadata,
            nodes: Vec::new(),
            seen: HashMap::new(),
            raws: Vec::new(),
            raw_index: HashMap::new(),
            losses: Vec::new(),
        }
    }

    fn finish(self) -> Tree {
        Tree {
            region: self.region,
            format: Default::default(),
            nodes: self.nodes,
            raws: self.raws,
            losses: self.losses,
        }
    }

    fn slice(&self, at: u32, n: u32) -> Option<Vec<u8>> {
        let mem = self.memory.unwrap_or(self.src.rel.memory());
        mem.slice(at, n).map(<[u8]>::to_vec)
    }

    /// `count` elements of `s` at `at` (or these `file` bytes, read from
    /// outside every tag) as a node; returns its index.
    fn node(
        &mut self,
        s: &Struct,
        at: u32,
        count: u32,
        path: &mut Vec<u32>,
        file: Option<Vec<u8>>,
    ) -> std::result::Result<u32, WalkError> {
        let n = s
            .size
            .checked_mul(count)
            .ok_or_else(|| WalkError::Refused("array too large".into()))?;
        let key = (at, n, s as *const Struct as usize, file.is_some());
        if let Some(&i) = self.seen.get(&key) {
            return Ok(i);
        }
        if path.len() > 64 {
            return Err(WalkError::Refused("blocks nested too deep".into()));
        }
        let mut bytes = match file {
            Some(b) => b,
            None => self
                .slice(at, n)
                .ok_or_else(|| WalkError::Refused(format!("array {at:#x} out of bounds")))?,
        };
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
                        let sub = self.node(child, a, c, path, None)?;
                        path.pop();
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
                        if d == u32::MAX {
                            continue;
                        }
                        let p = (at_f + d_at) as usize;
                        match self.src.key_of(TagId(d)) {
                            Some(k) => {
                                bytes[p..p + 4].fill(0);
                                fields.push((at_f + d_at, Value::Ref(k)));
                            }
                            // A datum naming no tag: null, as the engine
                            // would find it.
                            None => bytes[p..p + 4].fill(0xff),
                        }
                    }
                    Field::StringId => {
                        let v = w(&bytes, 0);
                        if v == 0 {
                            continue;
                        }
                        let text = self
                            .src
                            .strings
                            .get((v & 0x00ff_ffff) as usize)
                            .cloned()
                            .flatten()
                            .ok_or_else(|| {
                                WalkError::Refused(format!("unknown string ID {v:#x}"))
                            })?;
                        bytes[at_f as usize..(at_f + 4) as usize].fill(0);
                        fields.push((at_f, Value::String(text)));
                    }
                    Field::Raw => {
                        let v = w(&bytes, 0);
                        if v == 0 || v == u32::MAX {
                            continue;
                        }
                        let r =
                            self.raw(s, &bytes[e as usize..(e + s.size) as usize], o, v, path)?;
                        bytes[at_f as usize..(at_f + 4) as usize].fill(0);
                        fields.push((at_f, Value::Raw(r)));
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

    /// The raw resource of field `o` (value `v`) in element `elem` of `s`.
    fn raw(
        &mut self,
        s: &Struct,
        elem: &[u8],
        o: u32,
        v: u32,
        path: &[u32],
    ) -> std::result::Result<u32, WalkError> {
        let locale_len = (self.group == FourCC(*b"matg") && path.is_empty())
            .then(|| tags::localization::matg_locale_raw_len(elem, o))
            .flatten();
        let p = if locale_len.is_some() {
            // Locale offsets are in this map's file, without a selector.
            map::RawPointer {
                file: ResourceFile::Local,
                offset: v,
            }
        } else {
            map::RawPointer::decode(v).expect("not null")
        };
        let mut size = s.fields.iter().find_map(|(&k, f)| {
            matches!(f, Field::RawSize(of) if *of == o).then(|| u32_at(elem, k as usize))
        });
        let mut exact = size.is_some() && !NOISY_SIZES.iter().any(|g| self.group == FourCC(**g));
        for (g, p_, ro, so, mask) in SIZE_OVERRIDES {
            if self.group == FourCC(*g) && path == p_ && o == ro {
                size = Some(u32_at(elem, so as usize) & mask);
                exact = true;
            }
        }
        let siblings: Vec<u32> = s
            .fields
            .iter()
            .filter(|(k, f)| **k != o && matches!(f, Field::Raw))
            .map(|(&k, _)| u32_at(elem, k as usize))
            .filter(|x| *x >> 30 == v >> 30)
            .map(|x| x & 0x3fff_ffff)
            .collect();
        let len = match (locale_len, shared_slot(p.file)) {
            (Some(n), _) => u32::try_from(n).map_err(|_| Error::Map(map::Error::Limit))?,
            (None, None) => {
                let schema = self.src.schema;
                self.src.map.extent(schema, p.offset, size, exact, &siblings)?
            }
            (None, Some(i)) => match self.src.shared.files[i].as_mut() {
                Some(f) => f.extent(self.src.schema, p.offset, size, exact, &siblings)?,
                None if self.src.shared.unread_ok => {
                    // No cache to read: the pointer alone (length as
                    // stored, no hash). Enough to compare places.
                    let r = RawRes {
                        origin: Origin::External {
                            file: p.file,
                            offset: p.offset,
                        },
                        len: size.unwrap_or(0),
                        hash: [0; 32],
                    };
                    return Ok(self.push_raw(r));
                }
                None => {
                    return Err(WalkError::Refused(format!(
                        "points into {:?}, not supplied",
                        p.file
                    )));
                }
            },
        };
        let cached = shared_slot(p.file)
            .and_then(|i| self.src.shared.hashes.get(&(i, p.offset, len)).copied());
        let hash = match cached {
            Some(h) => h,
            None => {
                let bytes = self.src.read_raw(p.file, p.offset, len)?;
                let hash = sha256(&bytes);
                if let Some(i) = shared_slot(p.file) {
                    self.src.shared.hashes.insert((i, p.offset, len), hash);
                }
                if self.src.keep_raw {
                    self.src.kept.push((hash, bytes));
                }
                hash
            }
        };
        self.src.raws.insert(hash, (p.file, p.offset, len));
        let own = self.src.own_file != ResourceFile::Local && p.file == self.src.own_file;
        if p.file == ResourceFile::Local || own {
            self.src
                .local_places
                .push((p.offset.into(), len.into(), hash));
        }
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
        Ok(self.push_raw(RawRes { origin, len, hash }))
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

    /// A tag the whole-tag check refuses, one root field at a time (see the
    /// module docs).
    fn by_field(&mut self, root: &Struct, address: u32) -> std::result::Result<u32, WalkError> {
        let mem = self.memory.unwrap_or(self.src.rel.memory());
        let (start, bytes) = mem
            .region(address)
            .filter(|r| r.0 == address)
            .ok_or_else(|| WalkError::Refused("no bytes".into()))?;
        let own_range = (start, start + bytes.len() as u32);
        let own = mem
            .slice(address, root.size)
            .ok_or_else(|| WalkError::Refused("smaller than its root".into()))?
            .to_vec();
        // Root words other than block fields must hold no address. Block
        // fields are checked below, so blank them for this check.
        let mut blanked = own.clone();
        for (&o, f) in &root.fields {
            if matches!(f, Field::Block(_)) {
                blanked[o as usize..o as usize + 8].fill(0);
            }
        }
        if let Some((k, v)) = stray_with(root, &blanked, own_range, mem, true) {
            return Err(WalkError::Refused(format!(
                "{:?} in the root at +{k:#x} ({v:#x})",
                Refusal::UnknownPointer
            )));
        }
        let in_metadata = self.memory.is_none();
        let mut root_bytes = own;
        let mut children = Vec::new();
        for (&o, f) in &root.fields {
            let Field::Block(child) = f else { continue };
            let c = u32_at(&root_bytes, o as usize);
            let a = u32_at(&root_bytes, o as usize + 4);
            if c == 0 {
                root_bytes[o as usize + 4..o as usize + 8].fill(0);
                continue;
            }
            if a == 0 {
                continue;
            }
            let mem = self.memory.unwrap_or(self.src.rel.memory());
            match check_subtree_with(child, a, c, own_range, mem, &mut vec![o], true) {
                Ok(()) => children.push((o, child.as_ref(), a, c, None)),
                Err(d) => {
                    let flat = child
                        .fields
                        .values()
                        .all(|f| !matches!(f, Field::Block(_) | Field::Raw));
                    let read = (flat && in_metadata && d.refusal == Refusal::OutOfBounds)
                        .then(|| {
                            let n = c.checked_mul(child.size)?;
                            let off = self.src.map.map.file_offset(a, n).ok()?;
                            self.src.map.map.read_file_range(off, n.into()).ok()
                        })
                        .flatten();
                    match read {
                        Some(b) => children.push((o, child.as_ref(), a, c, Some(b))),
                        None => {
                            self.losses.push(format!(
                                "block +{o:#x} ({c} elements) left empty: {:?} at {:x?} +{:#x} ({:#x})",
                                d.refusal, d.path, d.offset, d.value
                            ));
                            root_bytes[o as usize..o as usize + 8].fill(0);
                        }
                    }
                }
            }
        }
        // The root as a node of its own bytes; its block fields filled in
        // from the children checked above.
        let mut root_only = root.clone();
        root_only
            .fields
            .retain(|_, f| !matches!(f, Field::Block(_)));
        let index = self.node(&root_only, address, 1, &mut Vec::new(), Some(root_bytes))?;
        let mut extra = Vec::new();
        for (o, child, a, c, file) in children {
            let mut path = vec![o];
            let sub = self.node(child, a, c, &mut path, file)?;
            let is_data = child.size == 1 && child.fields.is_empty();
            extra.push((
                o,
                if is_data {
                    Value::Data(sub)
                } else {
                    Value::Block(sub)
                },
            ));
        }
        let node = &mut self.nodes[index as usize];
        for (o, _) in &extra {
            node.bytes[*o as usize + 4..*o as usize + 8].fill(0);
        }
        node.fields.extend(extra);
        node.fields.sort_by_key(|f| f.0);
        // Without the whole-tag check nothing says the arrays found cover
        // the tag: count the bytes they miss that are not padding.
        let mut spans: Vec<(u32, u32, u32)> = self
            .seen
            .iter()
            .filter(|(k, _)| !k.3 && (own_range.0..own_range.1).contains(&k.0))
            .map(|(k, &i)| (k.0 - own_range.0, k.1, self.nodes[i as usize].align))
            .collect();
        // The arrays an edit replaced ([`MapSource::add_replaced`]).
        spans.extend(
            self.src
                .replaced
                .iter()
                .filter(|r| own_range.0 <= r.0 && r.0.saturating_add(r.1) <= own_range.1)
                .map(|r| (r.0 - own_range.0, r.1, 1)),
        );
        spans.push((0, root.size, 1));
        spans.sort_unstable();
        let mem = self.memory.unwrap_or(self.src.rel.memory());
        let tag = mem
            .slice(own_range.0, own_range.1 - own_range.0)
            .unwrap_or(&[]);
        let (mut pos, mut missed, mut gaps) = (0u32, 0u64, 0u32);
        let mut gap = |lo: u32, hi: u32| {
            let n = tag[lo as usize..hi as usize]
                .iter()
                .filter(|b| **b != 0 && **b != 0xcd)
                .count();
            if n > 0 && hi - lo >= 4 {
                missed += n as u64;
                gaps += 1;
            }
        };
        for (at, n, align) in spans {
            // As in schema::walk, an array can have stale bytes immediately
            // before its aligned start. BSP palettes use 64-byte alignment.
            if at > pos
                && !(self.region == Region::Bsp
                    && (address + pos).checked_next_multiple_of(align) == Some(address + at))
            {
                gap(pos, at);
            }
            pos = pos.max(at + n);
        }
        // The last member of retail BSP regions includes the unused tail
        // of its final page. Never excuse an extra page or a failed walk.
        let page_tail = self.region == Region::Bsp
            && self.group == FourCC(*b"ltmp")
            && self.losses.is_empty()
            && pos > root.size
            && (address + pos).checked_next_multiple_of(map::build::PAGE) == Some(own_range.1);
        if (pos as usize) < tag.len() && !page_tail {
            gap(pos, tag.len() as u32);
        }
        if missed > 0 {
            self.losses.push(format!(
                "{missed} nonzero bytes in {gaps} ranges no array covers"
            ));
        }
        Ok(index)
    }
}

impl<R: Read + Seek> TagSource for MapSource<'_, R> {
    fn keys(&self) -> Vec<TagKey> {
        self.tags
            .iter()
            .map(|t| TagKey::new(t.group, t.name.clone().unwrap_or_default()))
            .collect()
    }

    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        let Some(&i) = self.by_key.get(key) else {
            return Ok(None);
        };
        let id = self.tags[i].id;
        match self.extract(id)? {
            Ok(t) => Ok(Some(t)),
            Err(r) => Err(Error::Invalid(format!("{}: {}", r.key, r.why))),
        }
    }

    fn raw(&mut self, raw: &RawRes) -> Result<Vec<u8>> {
        let &(file, offset, len) = self
            .raws
            .get(&raw.hash)
            .ok_or_else(|| Error::Invalid(format!("raw {} not read from this map", raw.hex())))?;
        self.read_raw(file, offset, len)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.groups.clone()
    }

    /// Every tag of a map indexes the map's own region.
    fn low_detail_region(&mut self, key: &TagKey) -> Result<Option<tags::repo::LowDetail>> {
        if !self.by_key.contains_key(key) {
            return Ok(None);
        }
        if self.low_detail_region.is_none() {
            let bytes = self.low_detail()?;
            self.low_detail_region = Some((!bytes.is_empty()).then(|| tags::repo::LowDetail::new(bytes)));
        }
        Ok(self.low_detail_region.clone().flatten())
    }
}

/// Extract every tag of `src` (the map `stem`) into `repo`, with its
/// manifest, header, low-detail region, group table and string IDs. With
/// `verify`, each stored file is read back and must decode to the same tag.
/// The manifest is written last.
pub fn store_map<R: Read + Seek>(
    repo: &mut tags::repo::TagRepo,
    src: &mut MapSource<'_, R>,
    stem: &str,
    verify: bool,
) -> Result<PutReport> {
    store_map_of(repo, src, stem, MapSet::Disc, verify)
}

/// [`store_map`] for a map of `set`: the manifest says which disc it came
/// from.
pub fn store_map_of<R: Read + Seek>(
    repo: &mut tags::repo::TagRepo,
    src: &mut MapSource<'_, R>,
    stem: &str,
    set: MapSet,
    verify: bool,
) -> Result<PutReport> {
    use tags::repo::store::Manifest;
    let mut report = PutReport::default();
    src.keep_raw = true;
    let h = src.map.map.header().clone();
    let header = src.map.read(0, 0x800)?;
    let word14 = src.map.read(h.index_offset + 0x14, 4)?;
    let mut m = Manifest {
        map: stem.to_owned(),
        set,
        cache_type: u32::from_le_bytes(header[0x140..0x144].try_into().expect("4")),
        name: h.name.clone(),
        index_word_14: u32::from_le_bytes(word14[..4].try_into().expect("4")),
        ..Default::default()
    };
    let scenario = src.map.map.scenario().map(|t| t.id);
    let globals = src.map.map.globals().map(|t| t.id);
    m.scenario = scenario.and_then(|id| src.key_of(id));
    m.globals = globals.and_then(|id| src.key_of(id));
    let low = src.low_detail()?;
    if !low.is_empty() {
        m.low_detail = Some(repo.put_raw(&low)?);
    }
    repo.merge_groups(&src.groups)?;
    repo.merge_strings(&src.strings)?;
    let ids: Vec<TagId> = src.tags.iter().map(|t| t.id).collect();
    for id in ids {
        match store_one(repo, src, id, verify, &mut report)? {
            Ok(entry) => m.tags.push(entry),
            Err(r) => m.refused.push(r),
        }
    }
    repo.put_manifest(&m, &header)?;
    src.keep_raw = false;
    Ok(report)
}

/// Re-extract only the tags of `groups` from `src` (the map `stem`, already
/// extracted once from the same file). Its manifest keeps every other
/// entry and is rewritten last; header, group table and string IDs stay.
pub fn store_groups<R: Read + Seek>(
    repo: &mut tags::repo::TagRepo,
    src: &mut MapSource<'_, R>,
    stem: &str,
    groups: &BTreeSet<FourCC>,
    verify: bool,
) -> Result<PutReport> {
    let old = repo.manifest(stem)?;
    let kept: HashMap<TagKey, Option<String>> = old
        .tags
        .iter()
        .filter(|(k, _)| !groups.contains(&k.group))
        .cloned()
        .collect();
    let mut m = old.clone();
    m.tags.clear();
    m.refused.retain(|(k, _)| !groups.contains(&k.group));
    let mut report = PutReport::default();
    src.keep_raw = true;
    let tags: Vec<(TagId, FourCC, TagKey)> = src
        .tags
        .iter()
        .map(|t| {
            let key = TagKey::new(t.group, t.name.clone().unwrap_or_default());
            (t.id, t.group, key)
        })
        .collect();
    for (id, group, key) in tags {
        if !groups.contains(&group) {
            // Refused before: stays in `refused`.
            if let Some(v) = kept.get(&key) {
                m.tags.push((key, v.clone()));
            }
            continue;
        }
        match store_one(repo, src, id, verify, &mut report)? {
            Ok(entry) => m.tags.push(entry),
            Err(r) => m.refused.push(r),
        }
    }
    repo.write_manifest(&m)?;
    src.keep_raw = false;
    Ok(report)
}

/// Extract and store one tag: its manifest entry, or why it was refused.
fn store_one<R: Read + Seek>(
    repo: &mut tags::repo::TagRepo,
    src: &mut MapSource<'_, R>,
    id: TagId,
    verify: bool,
    report: &mut PutReport,
) -> Result<std::result::Result<(TagKey, Option<String>), (TagKey, String)>> {
    use tags::repo::store::Stored;
    let tag = match src.extract(id)? {
        Ok(t) => t,
        Err(r) => {
            report.refused.push((r.key.clone(), r.why.clone()));
            return Ok(Err((r.key, r.why)));
        }
    };
    if tag.key.group == FourCC(*b"matg") {
        crate::locales::store_keys(repo.root(), &tag, src)?;
    }
    for (hash, bytes) in src.take_raw() {
        let rr = RawRes {
            origin: Origin::Local,
            len: bytes.len() as u32,
            hash,
        };
        if !repo.has_raw(&rr) {
            repo.put_raw(&bytes)?;
            report.raw_new.0 += 1;
            report.raw_new.1 += bytes.len() as u64;
        }
    }
    if let Some(t) = tag.tree()
        && !t.losses.is_empty()
    {
        report.lossy.push(tag.key.clone());
    }
    let variant = match repo.put(&tag)? {
        Stored::New => {
            report.new += 1;
            None
        }
        Stored::Same => {
            report.same += 1;
            None
        }
        Stored::Variant(v) => {
            report.variants.insert(tag.key.clone(), v.clone());
            Some(v)
        }
    };
    if verify {
        let p = repo.path_of(&tag.key, variant.as_deref());
        let back = tags::repo::format::decode(&hostfs::read(&p)?)?;
        if back != tag {
            return Err(Error::Invalid(format!(
                "{} did not read back the same",
                tag.key
            )));
        }
    }
    Ok(Ok((tag.key, variant)))
}

/// Write the skeleton and extent table of `src` (the map `stem`, whose
/// file's SHA-256 is `file`) after its tags are stored ([`store_map`]):
/// the header, the BSP regions, the string tables and the tag index with
/// the metadata are the skeleton; each raw resource read from the map's
/// own file and present in `raw/` is an extent; every other range is
/// stored in `raw/` as an extent of its own ([`tags::repo::skeleton::partition`]).
pub fn store_skeleton<R: Read + Seek>(
    repo: &mut tags::repo::TagRepo,
    src: &mut MapSource<'_, R>,
    stem: &str,
    file: &str,
) -> Result<tags::repo::skeleton::SkeletonReport> {
    // Resources a refused tag read before it was refused are stored too,
    // so every place read can be an extent.
    for (hash, bytes) in src.take_raw() {
        let rr = RawRes {
            origin: Origin::Local,
            len: bytes.len() as u32,
            hash,
        };
        if !repo.has_raw(&rr) {
            repo.put_raw(&bytes)?;
        }
    }
    let map = &mut src.map.map;
    let h = map.header().clone();
    let len = map.storage_length();
    let meta = map.metadata_space();
    let mut structural: Vec<(u64, u64)> = vec![(0, 0x800)];
    for t in &src.tags {
        if let Some(l) = t.location
            && Some(l.space) != meta
        {
            structural.push((l.space.file_offset, l.space.size.into()));
        }
    }
    structural.push((
        h.index_offset.into(),
        u64::from(h.index_size) + u64::from(map.metadata_size()),
    ));
    for t in [h.strings, h.tag_names] {
        structural.push((t.index_offset.into(), u64::from(t.count) * 4));
        structural.push((t.data_offset.into(), t.data_size.into()));
    }
    let mut named: Vec<(u64, u64, String)> = Vec::new();
    for &(offset, l, hash) in &src.local_places {
        let rr = RawRes {
            origin: Origin::Local,
            len: l as u32,
            hash,
        };
        if repo.has_raw(&rr) {
            named.push((offset, l, tags::repo::hex(&hash)));
        }
    }
    if h.low_detail_size > 0
        && let Some(low) = repo.manifest(stem)?.low_detail
    {
        named.push((h.low_detail_offset.into(), h.low_detail_size.into(), low));
    }
    let parts = tags::repo::skeleton::partition(len, &structural, &named);
    let mut read = |o: u64, l: u64| -> Result<Vec<u8>> { Ok(map.read_storage_range(o, l)?) };
    repo.put_skeleton(stem, file, len, &parts, &mut read)
}

/// The extractor's version. Change it when what the extractor makes of the
/// same map and schema changes other than through a group's layout (the
/// walker, raw lengths, aliases): every map is extracted again.
pub const EXTRACT_VERSION: u32 = 1;

/// The extractor's own per-group inputs beside the schema: the raw-size
/// pairs it adds and the groups whose sizes it distrusts.
fn extractor_extra(group: FourCC) -> String {
    let mut s = String::new();
    if group == FourCC(*b"matg") {
        s.push_str("locale key names 1\n");
    }
    for (g, path, raw, size, mask) in SIZE_OVERRIDES {
        if *g == group.0 {
            s.push_str(&format!(
                "size override {path:x?} {raw:#x} {size:#x} {mask:#x}\n"
            ));
        }
    }
    if NOISY_SIZES.iter().any(|g| **g == group.0) {
        s.push_str("noisy sizes\n");
    }
    s
}

/// The layout hash of each group as this build extracts it: the schema's
/// ([`tags::schema::hash`]) and the extractor's own additions.
pub struct Layouts<'s> {
    hashes: tags::schema::hash::LayoutHashes<'s>,
}

impl<'s> Layouts<'s> {
    /// Over `schema`.
    pub fn new(schema: &'s Schema) -> Self {
        Layouts {
            hashes: tags::schema::hash::LayoutHashes::new(schema),
        }
    }

    /// The hash of `group` (64 hex digits).
    pub fn hash(&self, group: FourCC) -> String {
        tags::repo::hex(&self.hashes.of(group, &extractor_extra(group)))
    }
}

/// Why a map is in a [`Plan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Never extracted (or its manifest is gone).
    New,
    /// Extracted from another file.
    FileChanged,
    /// The tree was extracted under another extractor or format version.
    Versions,
    /// Asked for (a run without `--update`).
    Forced,
    /// These groups' layout hashes moved.
    Layouts,
    /// Extracted, but with no skeleton or extent table
    /// ([`tags::repo::skeleton`]): taken whole so the store can give the map
    /// back.
    Skeleton,
    /// Extracted as another disc's map: the same stem now comes from the
    /// other set.
    Set,
}

/// One map's work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapWork {
    /// Map stem.
    pub map: String,
    /// SHA-256 of its file (hex).
    pub file: String,
    /// Why.
    pub why: Why,
    /// The disc the map is read from.
    pub set: MapSet,
    /// Only these groups; `None`: the whole map.
    pub groups: Option<BTreeSet<FourCC>>,
}

/// What a run does to bring a tree up to date with a disc and this build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Empty the tree first ([`tags::repo::TagRepo::reset`]): no record, or one
    /// under another extractor or format version.
    pub reset: bool,
    /// Maps to extract, in extraction order.
    pub maps: Vec<MapWork>,
}

impl Plan {
    /// Nothing to do.
    pub fn is_empty(&self) -> bool {
        !self.reset && self.maps.is_empty()
    }
}

/// Compare the tree's record with the disc and this build. `disc` is each
/// wanted map's stem and file hash ([`file_hash`]). A map never extracted,
/// extracted from another file, or not finished is taken whole; a map
/// whose groups' layout hashes moved has those groups taken again; with
/// `force` every map is taken whole. A tree with no record, or one under
/// another extractor or format version, is emptied and every map taken.
pub fn plan(
    repo: &tags::repo::TagRepo,
    layouts: &Layouts<'_>,
    disc: &[(String, String)],
    force: bool,
) -> Result<Plan> {
    plan_sets(repo, layouts, disc, &BTreeMap::new(), force)
}

/// [`plan`] with the disc each map is read from: a stem in `sets` is that
/// set's, any other the disc's. The Map Pack's maps come after the disc's
/// in extraction order, so the disc's contents stay the main files of the
/// keys the two share. A map recorded under another set is taken whole
/// ([`Why::Set`]). Stems are unique: a caller with one stem in both sets
/// refuses it first ([`crate::compile::prepare`] does).
pub fn plan_sets(
    repo: &tags::repo::TagRepo,
    layouts: &Layouts<'_>,
    disc: &[(String, String)],
    sets: &BTreeMap<String, MapSet>,
    force: bool,
) -> Result<Plan> {
    let set_of = |stem: &str| sets.get(stem).copied().unwrap_or_default();
    let record = repo.extract_record()?;
    let current = record
        .as_ref()
        .filter(|r| r.extractor == EXTRACT_VERSION && r.format == tags::repo::format::VERSION);
    let reset = current.is_none();
    let mut stems: Vec<String> = disc.iter().map(|(s, _)| s.clone()).collect();
    stems.sort_by_key(|s| tags::repo::store::extraction_key(set_of(s), s));
    let mut maps = Vec::new();
    for stem in stems {
        let file = disc
            .iter()
            .find(|(s, _)| *s == stem)
            .map(|(_, h)| h.clone())
            .expect("from disc");
        let set = set_of(&stem);
        let whole = |why| MapWork {
            map: stem.clone(),
            file: file.clone(),
            why,
            set,
            groups: None,
        };
        let Some(rec) = current else {
            maps.push(whole(if record.is_some() {
                Why::Versions
            } else {
                Why::New
            }));
            continue;
        };
        let Some(m) = rec.maps.get(&stem).filter(|_| repo.has_manifest(&stem)) else {
            maps.push(whole(Why::New));
            continue;
        };
        if m.file != file {
            maps.push(whole(Why::FileChanged));
            continue;
        }
        if m.set != set {
            maps.push(whole(Why::Set));
            continue;
        }
        if !repo.has_skeleton(&stem) {
            maps.push(whole(Why::Skeleton));
            continue;
        }
        if force {
            maps.push(whole(Why::Forced));
            continue;
        }
        let moved: BTreeSet<FourCC> = m
            .groups
            .iter()
            .filter(|(g, r)| layouts.hash(**g) != r.layout)
            .map(|(g, _)| *g)
            .collect();
        if !moved.is_empty() {
            maps.push(MapWork {
                groups: Some(moved),
                ..whole(Why::Layouts)
            });
        }
    }
    Ok(Plan { reset, maps })
}

/// SHA-256 of a map file's bytes (hex), read in pieces.
pub fn file_hash(r: impl Read) -> Result<String> {
    file_hash_until(r, &|| false)
}

pub(crate) fn file_hash_until(mut r: impl Read, cancelled: &dyn Fn() -> bool) -> Result<String> {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancelled() {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, crate::compile::CANCELLED).into());
        }
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(tags::repo::hex(&h.finalize()))
}

/// The record of a map after this run: groups taken in this run get this
/// build's layout hash and the run's counts; with `only`, the other groups
/// keep `old`'s entries.
fn map_record<R: Read + Seek>(
    src: &MapSource<'_, R>,
    layouts: &Layouts<'_>,
    file: &str,
    set: MapSet,
    report: &PutReport,
    only: Option<&BTreeSet<FourCC>>,
    old: Option<&tags::repo::store::MapRecord>,
) -> tags::repo::store::MapRecord {
    use tags::repo::store::{GroupRecord, MapRecord};
    let mut groups: BTreeMap<FourCC, GroupRecord> = BTreeMap::new();
    for t in &src.tags {
        if only.is_some_and(|o| !o.contains(&t.group)) {
            continue;
        }
        groups
            .entry(t.group)
            .or_insert_with(|| GroupRecord {
                layout: layouts.hash(t.group),
                ..Default::default()
            })
            .tags += 1;
    }
    for k in &report.lossy {
        if let Some(g) = groups.get_mut(&k.group) {
            g.lossy += 1;
        }
    }
    for (k, _) in &report.refused {
        if let Some(g) = groups.get_mut(&k.group) {
            g.refused += 1;
        }
    }
    if let (Some(only), Some(old)) = (only, old) {
        for (g, r) in &old.groups {
            if !only.contains(g) {
                groups.insert(*g, r.clone());
            }
        }
    }
    MapRecord {
        file: file.to_owned(),
        set,
        groups,
    }
}

/// What [`update`] did.
#[derive(Clone, Debug, Default)]
pub struct Updated {
    /// Maps extracted (whole or by group).
    pub maps: usize,
    /// The tree was emptied first.
    pub reset: bool,
    /// What settling the main files did ([`tags::repo::TagRepo::settle`]).
    pub settled: tags::repo::store::Settled,
    /// After a reset, the raw files the new tree no longer names, removed
    /// ([`tags::repo::prune::prune_raws`]); or why none was.
    pub pruned: Option<std::result::Result<tags::repo::prune::PrunedRaws, String>>,
}

/// Run a [`plan`]: empty the tree if it says so, extract each map (whole,
/// or only its moved groups), record each map once its manifest is
/// written, then settle the main files. `open` gives a map by stem;
/// `on_map` is told of each map done. An empty plan reads the manifests and
/// writes nothing.
pub fn update<R: Read + Seek>(
    repo: &mut tags::repo::TagRepo,
    plan: &Plan,
    layouts: &Layouts<'_>,
    schema: &Schema,
    shared: &mut SharedFiles<R>,
    open: &mut dyn FnMut(&str) -> Result<Map<R>>,
    verify: bool,
    on_map: &mut dyn FnMut(&MapWork, &PutReport),
) -> Result<Updated> {
    update_until(repo, plan, layouts, schema, shared, open, verify, on_map, &|| false)
}

/// Finish every map already started, then settle the maps that are in the
/// store. A cancelled plan can be resumed from its extraction records.
pub(crate) fn update_until<R: Read + Seek>(
    repo: &mut tags::repo::TagRepo,
    plan: &Plan,
    layouts: &Layouts<'_>,
    schema: &Schema,
    shared: &mut SharedFiles<R>,
    open: &mut dyn FnMut(&str) -> Result<Map<R>>,
    verify: bool,
    on_map: &mut dyn FnMut(&MapWork, &PutReport),
    cancelled: &dyn Fn() -> bool,
) -> Result<Updated> {
    if cancelled() {
        return Ok(Updated::default());
    }
    if plan.reset {
        repo.reset(EXTRACT_VERSION, tags::repo::format::VERSION)?;
    }
    let mut maps = 0;
    for work in &plan.maps {
        if cancelled() {
            break;
        }
        let map = open(work.map.as_str())?;
        let mut src = MapSource::new(schema, map, shared)?;
        let old = repo
            .extract_record()?
            .and_then(|r| r.maps.get(&work.map).cloned());
        let report = match &work.groups {
            None => {
                let mut r = store_map_of(repo, &mut src, &work.map, work.set, verify)?;
                r.skeleton = Some(store_skeleton(repo, &mut src, &work.map, &work.file)?);
                // The map is recorded only once the store gives it back
                // exactly (not when raw resources are only counted).
                if repo.count_raw.is_none() {
                    repo.check_reassembly(&work.map, &work.file)?;
                }
                r
            }
            Some(g) => store_groups(repo, &mut src, &work.map, g, verify)?,
        };
        let rec = map_record(
            &src,
            layouts,
            &work.file,
            work.set,
            &report,
            work.groups.as_ref(),
            old.as_ref(),
        );
        repo.record_map(&work.map, rec)?;
        maps += 1;
        on_map(work, &report);
    }
    let settled = repo.settle()?;
    // A reset keeps raw files so the extraction need not write them again;
    // what the new tree does not name goes now (docs/formats/tags/tag-repo.md,
    // "Pruning raw resources"). A failed prune leaves everything.
    let pruned = (plan.reset && maps == plan.maps.len() && repo.count_raw.is_none()).then(|| {
        let root = repo.root().to_owned();
        tags::repo::prune::prune_raws(
            &root,
            &tags::repo::prune::beside(&root),
            tags::repo::prune::GRACE,
            false,
        )
        .map_err(|e| e.to_string())
    });
    Ok(Updated {
        maps,
        reset: plan.reset,
        settled,
        pruned,
    })
}

/// How a rebuilt map compares with its source.
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    /// Tags whose canonical forms (and local raw bytes) match.
    pub same: usize,
    /// Tags that differ, with the first differing line of each side.
    pub differ: Vec<(TagKey, String)>,
    /// Tags of the rebuilt map the source lacks.
    pub missing: Vec<TagKey>,
    /// Tags either side could not extract.
    pub refused: Vec<(TagKey, String)>,
    /// Local raw resources compared byte for byte.
    pub raw_compared: usize,
    /// Source tags with losses (their canonical forms are compared without
    /// the loss lines: both sides lose the same).
    pub lossy: Vec<TagKey>,
}

/// Compare every tag of `built` with the tag of the same key in `source`:
/// canonical forms with raw resources by place, then each local resource's
/// bytes (the source's length, read at the rebuilt map's pointer).
pub fn compare<R1: Read + Seek, R2: Read + Seek>(
    built: &mut MapSource<'_, R1>,
    source: &mut MapSource<'_, R2>,
) -> Result<Comparison> {
    let mut out = Comparison::default();
    for key in built.keys() {
        let Some(&si) = source.by_key.get(&key) else {
            out.missing.push(key);
            continue;
        };
        let b = built.extract(built.tags[built.by_key[&key]].id)?;
        let s = source.extract(source.tags[si].id)?;
        let (b, s) = match (b, s) {
            (Ok(b), Ok(s)) => (b, s),
            (Err(r), _) | (_, Err(r)) => {
                out.refused.push((key, r.why));
                continue;
            }
        };
        if s.tree().is_some_and(|t| !t.losses.is_empty()) {
            out.lossy.push(key.clone());
        }
        let strip = |(c, l): (Vec<String>, Vec<RawRes>)| {
            (
                c.into_iter()
                    .filter(|x| !x.starts_with("loss "))
                    .collect::<Vec<_>>(),
                l,
            )
        };
        let (cb, lb) = strip(tags::repo::canonical_with(&b, false));
        let (cs, ls) = strip(tags::repo::canonical_with(&s, false));
        if cb != cs {
            let i = cb
                .iter()
                .zip(&cs)
                .position(|(x, y)| x != y)
                .unwrap_or(cb.len().min(cs.len()));
            let line = |c: &[String]| c.get(i).cloned().unwrap_or_else(|| "(end)".into());
            out.differ.push((
                key,
                format!("line {i}: built {} / source {}", line(&cb), line(&cs)),
            ));
            continue;
        }
        let mut ok = true;
        for (rb, rs) in lb.iter().zip(&ls) {
            let Some((file, offset, _)) = built.raw_place(&rb.hash) else {
                ok = false;
                break;
            };
            let bytes = built.read_raw(file, offset, rs.len)?;
            out.raw_compared += 1;
            if tags::repo::sha256(&bytes) != rs.hash {
                ok = false;
                break;
            }
        }
        if ok {
            out.same += 1;
        } else {
            out.differ.push((key, "local raw bytes differ".into()));
        }
    }
    Ok(out)
}
