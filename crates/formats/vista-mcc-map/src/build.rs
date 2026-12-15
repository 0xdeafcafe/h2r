//! Lay a set of tags out as a Halo 2 Vista or MCC cache image that
//! [`VistaMccMap::parse`](crate::VistaMccMap::parse) reads back.
//!
//! A tag of this map is a tree of [`map::build::Block`]s, as in the Xbox
//! builder; the layout here is the Vista/MCC container's: header, raw resources,
//! the string and tag-name tables, then the metadata, which ends the file.
//! See `docs/formats/map/vista-mcc-container.md`, "Building".
use crate::{FLAG_TOOL_BUILT, VistaMccHeader, VistaMccKind, VISTA_BUILDS, vista_mcc_xor};
use map::build::{Block, FixupKind, RawRef};
use map::{CacheType, Error, FourCC, ResourceFile, Result, StringTableLocation, TagGroup, TagId};
use std::collections::HashMap;

/// The index and the tag data are each padded to this.
const PAGE: usize = 0x1000;
/// Bytes of the index header.
const INDEX_HEADER: usize = 0x20;
/// What the reader accepts for the slot and group counts.
const MAX_SLOTS: usize = 0xffff;
/// Width of one of Vista's fixed string slots.
const STRING_SLOT: usize = 0x80;
/// MCC's minor version, a 16-bit word at `+0xc`.
const MCC_MINOR: (usize, u16) = (0xc, 0x0201);
/// MCC's shared dependency graph: offset (`-1` for none), size.
const MCC_SHARED_GRAPH: usize = 0x2dc;
/// MCC's compression words: chunk size, data offset, table offset, count.
const MCC_COMPRESSION: usize = 0x308;

/// A whole Vista/MCC map to build: its header fields, groups, strings and tags.
#[derive(Clone, Debug)]
pub struct VistaMccSet {
    /// Which engine's container.
    pub kind: VistaMccKind,
    /// Cache purpose.
    pub cache_type: CacheType,
    /// Internal name, under 32 bytes.
    pub name: String,
    /// Scenario path, under 256 bytes.
    pub scenario_path: String,
    /// Creation time, a FILETIME.
    pub created: u64,
    /// Virtual address of the index header.
    pub mask: u32,
    /// The group table, written as it is.
    pub groups: Vec<TagGroup>,
    /// The string ids, by index. Interned strings are appended.
    pub strings: Vec<Option<String>>,
    /// Every index slot; `None` is an empty one.
    pub slots: Vec<Option<VistaMccSlot>>,
    /// The scenario's datum (or null).
    pub scenario: TagId,
    /// The globals' datum (or null).
    pub globals: TagId,
    /// Raw resources, placed in this order after the header.
    pub raws: Vec<Vec<u8>>,
    /// Header bytes no field owns: empty for zeros, else the header's
    /// whole length.
    pub header: Vec<u8>,
}

/// One used slot of the tag index.
#[derive(Clone, Debug)]
pub struct VistaMccSlot {
    /// Tag group; must be in [`VistaMccSet::groups`].
    pub group: FourCC,
    /// Datum; its index is the slot's.
    pub id: TagId,
    /// Tag path.
    pub name: Option<String>,
    /// The tag's data.
    pub payload: VistaMccPayload,
}

/// Where a slot's tag data is.
#[derive(Clone, Debug)]
pub enum VistaMccPayload {
    /// A tag of this map: its root block and, through fixups, the rest.
    Built(Block),
    /// A tag of the shared map: address 0, size 0, in a slot at or past
    /// [`VistaMccKind::shared_base`].
    Shared,
    /// The bytes of another tag of this map: that tag's address and no
    /// size, as the retail compiler writes a tag it shares whole.
    Alias(TagId),
}

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn u32_of(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| Error::Limit)
}

/// Append `bytes` to `file` at the next multiple of `align`; the offset.
fn append(file: &mut Vec<u8>, bytes: &[u8], align: usize) -> Result<u32> {
    file.resize(file.len().next_multiple_of(align), 0);
    let at = u32_of(file.len())?;
    file.extend_from_slice(bytes);
    u32_of(file.len())?;
    Ok(at)
}

/// A table of NUL-terminated strings as (index, blob); `None` is `-1`.
fn string_table<S: AsRef<str>>(items: &[Option<S>]) -> (Vec<u8>, Vec<u8>) {
    let (mut index, mut blob) = (Vec::with_capacity(items.len() * 4), Vec::new());
    for item in items {
        match item {
            Some(s) => {
                index.extend_from_slice(&(blob.len() as u32).to_le_bytes());
                blob.extend_from_slice(s.as_ref().as_bytes());
                blob.push(0);
            }
            None => index.extend_from_slice(&u32::MAX.to_le_bytes()),
        }
    }
    (index, blob)
}

/// Vista's fixed string slots: each string's first 127 bytes, NUL-padded.
fn string_slots(items: &[Option<String>]) -> Vec<u8> {
    let mut out = vec![0u8; items.len() * STRING_SLOT];
    for (i, s) in items.iter().enumerate() {
        if let Some(s) = s {
            let n = s.len().min(STRING_SLOT - 1);
            out[i * STRING_SLOT..i * STRING_SLOT + n].copy_from_slice(&s.as_bytes()[..n]);
        }
    }
    out
}

/// Bytes a fixup writes.
fn width(kind: &FixupKind) -> u32 {
    match kind {
        FixupKind::Block { .. } | FixupKind::Data(_) | FixupKind::TagRef(_) | FixupKind::TagOffset { .. } => 8,
        _ => 4,
    }
}

impl VistaMccSet {
    /// The slot a datum names, salt and all.
    fn slot(&self, id: TagId) -> Option<&VistaMccSlot> {
        self.slots.get(id.index())?.as_ref().filter(|s| s.id == id)
    }

    fn check(&self) -> Result<()> {
        if self.slots.len() > MAX_SLOTS || self.groups.len() > MAX_SLOTS {
            return Err(Error::Limit);
        }
        let base = self.kind.shared_base();
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(s) = slot else { continue };
            if s.id == TagId::NULL || s.id.index() != i {
                return Err(Error::Invalid("a slot's datum does not name its slot"));
            }
            if !self.groups.iter().any(|g| g.class == s.group) {
                return Err(Error::Invalid("a tag's group is not in the group table"));
            }
            match (&s.payload, i >= base) {
                (VistaMccPayload::Shared, false) => return Err(Error::Invalid("a shared map's tag below the shared base")),
                (VistaMccPayload::Built(_) | VistaMccPayload::Alias(_), true) => {
                    return Err(Error::Invalid("a tag of this map in the shared map's slots"));
                }
                (VistaMccPayload::Alias(owner), false)
                    if !matches!(self.slot(*owner), Some(VistaMccSlot { payload: VistaMccPayload::Built(_), .. })) =>
                {
                    return Err(Error::Invalid("an alias names no built tag of this map"));
                }
                _ => {}
            }
        }
        for id in [self.scenario, self.globals] {
            if id != TagId::NULL && self.slot(id).is_none() {
                return Err(Error::Invalid("the scenario or globals datum names no tag in the set"));
            }
        }
        Ok(())
    }

    /// Lay the set out as an uncompressed image with its checksum.
    pub fn build(&self) -> Result<Vec<u8>> {
        let kind = self.kind;
        let f = kind.fields();
        let align = kind.region_align() as usize;
        self.check()?;
        let mut file = match self.header.len() {
            0 => vec![0; f.size],
            n if n == f.size => self.header.clone(),
            _ => return Err(Error::Invalid("header template is not the header's length")),
        };

        let mut raws = Vec::with_capacity(self.raws.len());
        for raw in &self.raws {
            raws.push(append(&mut file, raw, align)?);
        }
        let raw_table = match raws.first() {
            Some(&first) => (first, u32_of(file.len())? - first),
            None => (u32_of(f.size)?, 0),
        };

        let meta = Layout::new(self, &raws).run()?;

        let string_block = match f.string_block {
            Some(_) => Some(append(&mut file, &string_slots(&meta.strings), align)?),
            None => None,
        };
        let (index, blob) = string_table(&meta.strings);
        let string_index = append(&mut file, &index, align)?;
        let string_data = append(&mut file, &blob, align)?;
        let names: Vec<Option<&str>> = self.slots.iter().map(|s| s.as_ref().and_then(|s| s.name.as_deref())).collect();
        let (name_index, name_blob) = string_table(&names);
        let name_data = append(&mut file, &name_blob, align)?;
        let name_index_at = append(&mut file, &name_index, align)?;
        let meta_offset = append(&mut file, &meta.bytes, align)?;

        let header = VistaMccHeader {
            kind,
            file_size: u32_of(file.len())?,
            meta_offset,
            index_size: u32_of(meta.index_size)?,
            tag_data_size: u32_of(meta.bytes.len() - meta.index_size)?,
            meta_size: u32_of(meta.bytes.len())?,
            mask: self.mask,
            build: match kind {
                VistaMccKind::Vista => VISTA_BUILDS[VISTA_BUILDS.len() - 1].into(),
                VistaMccKind::Mcc => String::new(),
            },
            cache_type: self.cache_type,
            created: self.created,
            name: self.name.clone(),
            scenario_path: self.scenario_path.clone(),
            tag_names: StringTableLocation {
                count: u32_of(self.slots.len())?,
                index_offset: name_index_at,
                data_offset: name_data,
                data_size: u32_of(name_blob.len())?,
            },
            strings: StringTableLocation {
                count: u32_of(meta.strings.len())?,
                index_offset: string_index,
                data_offset: string_data,
                data_size: u32_of(blob.len())?,
            },
            string_block,
            locale: None,
            gestalt: TagId::NULL,
            raw_table,
            checksum: 0,
            flags: if kind == VistaMccKind::Mcc { FLAG_TOOL_BUILT } else { 0 },
            stores: 0,
        };
        header.write(&mut file[..f.size])?;
        if kind == VistaMccKind::Mcc {
            let (at, minor) = MCC_MINOR;
            file[at..at + 2].copy_from_slice(&minor.to_le_bytes());
            put(&mut file, MCC_SHARED_GRAPH, u32::MAX);
            put(&mut file, MCC_SHARED_GRAPH + 4, 0);
            for i in 0..4 {
                put(&mut file, MCC_COMPRESSION + 4 * i, 0);
            }
        }
        let sum = vista_mcc_xor(&file[f.size..]);
        put(&mut file, f.checksum, sum);
        Ok(file)
    }
}

/// The metadata as laid out: index, then tag data, each page-padded.
struct Metadata {
    bytes: Vec<u8>,
    index_size: usize,
    strings: Vec<Option<String>>,
}

/// Places blocks in the metadata and resolves their fixups.
struct Layout<'a> {
    set: &'a VistaMccSet,
    /// File offset of each raw resource.
    raws: &'a [u32],
    /// The metadata so far; offsets are from the index header.
    bytes: Vec<u8>,
    /// Address of each placed shared block, by key.
    shared: HashMap<u64, u32>,
    strings: Vec<Option<String>>,
    interned: HashMap<String, u32>,
    /// Tag offsets, resolved once every tag is placed: (field, tag, offset).
    later: Vec<(usize, TagId, u32)>,
    /// Blocks to sort by string id: (offset, length, stride).
    sorts: Vec<(usize, usize, u32)>,
}

impl<'a> Layout<'a> {
    fn new(set: &'a VistaMccSet, raws: &'a [u32]) -> Self {
        let mut interned = HashMap::new();
        for (i, s) in set.strings.iter().enumerate() {
            if let Some(s) = s {
                interned.entry(s.clone()).or_insert(i as u32);
            }
        }
        Self {
            set,
            raws,
            bytes: Vec::new(),
            shared: HashMap::new(),
            strings: set.strings.clone(),
            interned,
            later: Vec::new(),
            sorts: Vec::new(),
        }
    }

    fn address(&self, offset: usize) -> Result<u32> {
        u32_of(offset)?.checked_add(self.set.mask).ok_or(Error::Limit)
    }

    fn run(mut self) -> Result<Metadata> {
        let set = self.set;
        let tags_at = INDEX_HEADER + 12 * set.groups.len();
        let index_size = (tags_at + 16 * set.slots.len()).next_multiple_of(PAGE);
        self.bytes = vec![0; index_size];

        // Each tag's root address and the span its tree took.
        let mut roots: Vec<Option<(u32, u32)>> = vec![None; set.slots.len()];
        for (i, slot) in set.slots.iter().enumerate() {
            let Some(VistaMccSlot { payload: VistaMccPayload::Built(block), .. }) = slot else { continue };
            let start = self.bytes.len();
            let address = self.place(block)?;
            let at = (address - set.mask) as usize;
            let size = if self.bytes.len() > start { self.bytes.len() - at } else { block.bytes.len() };
            roots[i] = Some((address, u32_of(size)?));
        }

        for (field, tag, offset) in std::mem::take(&mut self.later) {
            let root = set.slot(tag).and(roots.get(tag.index()).copied().flatten());
            let (address, size) = root.ok_or(Error::Invalid("a tag offset names no tag of this map"))?;
            if offset > size {
                return Err(Error::Bounds { what: "tag offset", offset: offset.into(), size: 0, limit: size.into() });
            }
            put(&mut self.bytes, field, address + offset);
        }

        for (at, len, stride) in std::mem::take(&mut self.sorts) {
            let s = stride as usize;
            if s < 4 || len % s != 0 {
                return Err(Error::Invalid("a sorted block is not a whole number of elements"));
            }
            let mut elements: Vec<Vec<u8>> = self.bytes[at..at + len].chunks(s).map(<[u8]>::to_vec).collect();
            elements.sort_by_key(|e| u32::from_le_bytes(e[..4].try_into().expect("4 bytes")));
            for (i, e) in elements.iter().enumerate() {
                self.bytes[at + i * s..at + (i + 1) * s].copy_from_slice(e);
            }
        }

        let end = self.bytes.len().next_multiple_of(PAGE);
        self.bytes.resize(end, 0);

        let m = &mut self.bytes;
        put(m, 0, INDEX_HEADER as u32);
        put(m, 4, u32_of(set.groups.len())?);
        put(m, 8, u32_of(tags_at)?);
        put(m, 0xc, set.scenario.0);
        put(m, 0x10, set.globals.0);
        put(m, 0x14, 0);
        put(m, 0x18, u32_of(set.slots.len())?);
        m[0x1c..0x20].copy_from_slice(b"sgat");
        let or_none = |g: Option<FourCC>| g.map_or(u32::MAX, FourCC::as_u32);
        for (i, g) in set.groups.iter().enumerate() {
            let at = INDEX_HEADER + 12 * i;
            put(m, at, g.class.as_u32());
            put(m, at + 4, or_none(g.parent));
            put(m, at + 8, or_none(g.grandparent));
        }
        for (i, slot) in set.slots.iter().enumerate() {
            let at = tags_at + 16 * i;
            let (group, id, (address, size)) = match slot {
                None => (u32::MAX, u32::MAX, (0, 0)),
                Some(s) => {
                    let root = match s.payload {
                        VistaMccPayload::Alias(owner) => roots[owner.index()].map(|(address, _)| (address, 0)),
                        _ => roots[i],
                    };
                    (s.group.as_u32(), s.id.0, root.unwrap_or((0, 0)))
                }
            };
            put(m, at, group);
            put(m, at + 4, id);
            put(m, at + 8, address);
            put(m, at + 12, size);
        }
        Ok(Metadata { bytes: self.bytes, index_size, strings: self.strings })
    }

    /// Place a block and, depth first, its children; its address.
    fn place(&mut self, block: &Block) -> Result<u32> {
        if let Some(key) = block.share
            && let Some(&address) = self.shared.get(&key)
        {
            return Ok(address);
        }
        if !block.align.is_power_of_two() {
            return Err(Error::Invalid("a block's alignment is not a power of two"));
        }
        let align = u64::from(block.align);
        let phase = u64::from(block.phase) % align;
        let end = self.bytes.len() as u64;
        let here = u64::from(self.set.mask) + end;
        let at = (end + (phase + align - here % align) % align) as usize;
        let address = self.address(at)?;
        self.bytes.resize(at, 0);
        self.bytes.extend_from_slice(&block.bytes);
        if let Some(key) = block.share {
            self.shared.insert(key, address);
        }
        for fixup in &block.fixups {
            let w = width(&fixup.kind);
            if u64::from(fixup.offset) + u64::from(w) > block.bytes.len() as u64 {
                return Err(Error::Bounds {
                    what: "fixup",
                    offset: fixup.offset.into(),
                    size: w.into(),
                    limit: block.bytes.len() as u64,
                });
            }
            let field = at + fixup.offset as usize;
            match &fixup.kind {
                FixupKind::Block { count, child } => {
                    let child = self.child(child)?;
                    put(&mut self.bytes, field, *count);
                    put(&mut self.bytes, field + 4, child);
                }
                FixupKind::Data(child) => {
                    let len = u32_of(child.bytes.len())?;
                    let child = self.child(child)?;
                    put(&mut self.bytes, field, len);
                    put(&mut self.bytes, field + 4, child);
                }
                FixupKind::Pointer(child) => {
                    let child = self.child(child)?;
                    put(&mut self.bytes, field, child);
                }
                FixupKind::TagRef(id) => {
                    let (group, datum) = self.target(*id)?;
                    put(&mut self.bytes, field, group);
                    put(&mut self.bytes, field + 4, datum);
                }
                FixupKind::TagId(id) => {
                    let (_, datum) = self.target(*id)?;
                    put(&mut self.bytes, field, datum);
                }
                FixupKind::StringId(s) => {
                    let id = self.intern(s)?;
                    put(&mut self.bytes, field, id);
                }
                FixupKind::Raw(raw) => {
                    let value = self.raw(*raw)?;
                    put(&mut self.bytes, field, value);
                }
                FixupKind::Bsp { .. } => {
                    return Err(Error::Invalid("a BSP fixup: Vista/MCC BSPs are ordinary tags"));
                }
                FixupKind::TagOffset { count, tag, offset } => {
                    put(&mut self.bytes, field, *count);
                    self.later.push((field + 4, *tag, *offset));
                }
            }
        }
        if let Some(stride) = block.sort_by_string_id {
            self.sorts.push((at, block.bytes.len(), stride));
        }
        Ok(address)
    }

    /// A child's address; 0 for an empty one.
    fn child(&mut self, child: &Block) -> Result<u32> {
        if child.bytes.is_empty() && child.fixups.is_empty() {
            return Ok(0);
        }
        self.place(child)
    }

    /// A reference's group and datum; null writes `-1` for both.
    fn target(&self, id: TagId) -> Result<(u32, u32)> {
        if id == TagId::NULL {
            return Ok((u32::MAX, u32::MAX));
        }
        let slot = self.set.slot(id).ok_or(Error::Invalid("a reference names a tag not in the set"))?;
        Ok((slot.group.as_u32(), id.0))
    }

    /// A string id: index | length << 24, interned.
    fn intern(&mut self, s: &str) -> Result<u32> {
        if s.len() > 0xff {
            return Err(Error::Invalid("a string id longer than 255 bytes"));
        }
        let index = match self.interned.get(s) {
            Some(&i) => i,
            None => {
                let i = u32_of(self.strings.len())?;
                self.strings.push(Some(s.to_owned()));
                self.interned.insert(s.to_owned(), i);
                i
            }
        };
        if index >= 1 << 24 {
            return Err(Error::Limit);
        }
        Ok(index | ((s.len() as u32) << 24))
    }

    /// A raw pointer: the store selector in bits 31..30, the offset below.
    fn raw(&self, raw: RawRef) -> Result<u32> {
        match raw {
            RawRef::Null => Ok(u32::MAX),
            RawRef::Local(id) => {
                let offset = *self.raws.get(id.0).ok_or(Error::Invalid("a raw resource not in the set"))?;
                if offset >= 1 << 30 {
                    return Err(Error::Limit);
                }
                // A shared cache names its own resources as every other
                // map does: with its file's selector.
                let own = match self.set.cache_type {
                    CacheType::MainMenu => 1,
                    CacheType::Shared => 2,
                    CacheType::SinglePlayerShared => 3,
                    _ => 0,
                };
                Ok((own << 30) | offset)
            }
            RawRef::External { file, offset } => {
                if offset >= 1 << 30 {
                    return Err(Error::Invalid("a raw offset past 30 bits"));
                }
                let selector = match file {
                    ResourceFile::Local => 0,
                    ResourceFile::MainMenu => 1,
                    ResourceFile::Shared => 2,
                    ResourceFile::SinglePlayerShared => 3,
                };
                Ok((selector << 30) | offset)
            }
        }
    }
}
