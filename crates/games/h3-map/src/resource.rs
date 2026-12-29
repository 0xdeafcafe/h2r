//! Resources: the `zone` tag's resource table and the `play` tag's pages.
//!
//! Bulk data (bitmap pixels, geometry, animation, sound) is not in the tag
//! image. `zone` lists each resource and `play` lists the pages that hold
//! them. A page is stored or raw Deflate, and lives in the map itself or in
//! one of the maps `play` names (`shared.map`, `mainmenu.map`). [`MapSet`]
//! routes a page to the right file.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Arc;

use flate2::read::DeflateDecoder;

use crate::map::{FourCc, H3Map, TagId};
use crate::resource_index::structures;
use crate::{Error, Result};

/// A page larger than this is refused: no retail page comes near it.
const MAX_PAGE: u64 = 1 << 28;

const ZONE_MIN: usize = 0x100;
const ZONE_TYPES: (usize, usize) = (0x4, 0x8);
const ZONE_RESOURCES: (usize, usize) = (0x58, 0x5c);
/// The zone's definition data: a data reference (size at `+0x13c`, address
/// at `+0x148`) holding every resource's definition bytes.
const ZONE_DEFINITIONS: (usize, usize) = (0x13c, 0x148);
const TYPE_LEN: usize = 0x1c;
const RESOURCE_LEN: usize = 0x40;

const PLAY_MIN: usize = 0x38;
const PLAY_EXTERNALS: (usize, usize) = (0xc, 0x10);
const PLAY_PAGES: (usize, usize) = (0x18, 0x1c);
const PLAY_SIZES: (usize, usize) = (0x24, 0x28);
const PLAY_SEGMENTS: (usize, usize) = (0x30, 0x34);
const EXTERNAL_LEN: usize = 0x108;
const PAGE_LEN: usize = 0x58;
const SEGMENT_LEN: usize = 0x10;
const SIZE_LEN: usize = 0x10;

/// The group code of the resource table tag.
pub fn zone_group() -> FourCc {
    FourCc::new("zone").unwrap()
}

/// The group code of the page table tag.
pub fn play_group() -> FourCc {
    FourCc::new("play").unwrap()
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes(b[o..o + 2].try_into().unwrap())
}

/// A resource type in `zone`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceType {
    /// The type's 16-byte GUID.
    pub guid: [u8; 16],
}

/// One entry of `zone`'s resource table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceEntry {
    /// The tag that owns the resource.
    pub parent: TagId,
    /// High half of the populated resource datum at +0x10.
    pub salt: u16,
    /// Index into [`Zone::types`]; `0xff` for an empty entry.
    pub type_index: u8,
    /// Flags byte (meaning not settled).
    pub flags: u8,
    /// Three words after the flags (meaning not settled).
    pub words: [i32; 3],
    /// The `u16` after them (meaning not settled).
    pub bits: u16,
    /// Index into [`Play::segments`], or negative for none.
    pub segment: i16,
    /// `+0x24`: where the resource's root definition struct is, as a fixup
    /// address ([`Target::decode`]; a definition offset on Guardian).
    pub root: u32,
    /// `+0x28`: the resource fixups (count, tag-space address of 8-byte
    /// `(definition offset, fixup address)` pairs).
    pub fixups: (u32, u32),
    /// `+0x34`: the definition fixups (count, address); not read.
    pub definition_fixups: (u32, u32),
}

impl ResourceEntry {
    /// Whether the entry is an unused slot.
    pub fn is_empty(&self) -> bool {
        self.type_index == 0xff
    }

    /// A wholly unused resource slot. An empty type alone does not allow
    /// reading a different map's payload for a damaged or partial entry.
    pub fn is_vacant(&self) -> bool {
        self.is_empty()
            && self.parent.is_none()
            && self.salt == u16::MAX
            && self.flags == 0
            && self.words == [0; 3]
            && self.bits == 0
            && self.segment == -1
            && self.root == 0
            && self.fixups == (0, 0)
            && self.definition_fixups == (0, 0)
    }
}

/// The `zone` tag's resource types and resource table.
#[derive(Debug, Clone)]
pub struct Zone {
    /// Resource types.
    pub types: Vec<ResourceType>,
    /// Resources, in table order.
    pub resources: Vec<ResourceEntry>,
    /// The definition data a resource's [`ResourceEntry::words`] `[0]`
    /// (offset) and `[1]` (size) index: (size, tag-space address). `None`
    /// when the zone tag is too short to hold the reference.
    pub definitions: Option<(u32, u32)>,
}

/// Where a page's bytes are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageSource {
    /// The map that owns the `play` tag.
    Local,
    /// A file `play` names, as its lower-case file name (`shared.map`).
    External(String),
}

/// One entry of `play`'s page table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    /// The page's salt.
    pub salt: u16,
    /// Flags byte (meaning not settled).
    pub flags: u8,
    /// Codec: [`Page::STORED`] or [`Page::DEFLATE`].
    pub codec: i8,
    /// Index into [`Play::externals`], or negative for this map.
    pub shared: i16,
    /// Offset of the page in its file's resource section.
    pub offset: i32,
    /// Bytes stored in the file.
    pub stored_size: i32,
    /// Bytes after decompression.
    pub size: i32,
    /// The page's checksum field.
    pub checksum: u32,
}

impl Page {
    /// Codec: the stored bytes are the page.
    pub const STORED: i8 = -1;
    /// Codec: the stored bytes are one raw Deflate stream.
    pub const DEFLATE: i8 = 0;
}

/// A segment: where a resource's bytes sit in the pages. Four words: the
/// required page (`i16`) and the optional page (`i16`), the offset in each
/// (`i32`, `-1` for none), and one more word, `-1` in every segment seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// The 16 bytes as they are in the file.
    pub raw: [u8; SEGMENT_LEN],
    /// `+0`: index into [`Play::pages`] of the primary page; negative for none.
    pub primary_page: i16,
    /// `+2`: the secondary page; negative for none.
    pub secondary_page: i16,
    /// `+4`: offset of the resource in the primary page.
    pub primary_offset: i32,
    /// `+8`: offset in the secondary page.
    pub secondary_offset: i32,
    /// `+0xc`, `+0xe`: the primary and secondary part's index into
    /// [`Play::sizes`], negative for none (-1 on geometry).
    pub size_indices: [i16; 2],
}

impl Segment {
    /// Parses the 16 bytes.
    pub fn parse(raw: [u8; SEGMENT_LEN]) -> Self {
        Self {
            raw,
            primary_page: be16(&raw, 0) as i16,
            secondary_page: be16(&raw, 2) as i16,
            primary_offset: be32(&raw, 4) as i32,
            secondary_offset: be32(&raw, 8) as i32,
            size_indices: [be16(&raw, 0xc) as i16, be16(&raw, 0xe) as i16],
        }
    }
}

/// Where a fixup address points: its top nibble is the space, the low 28
/// bits the offset in it. V (every resource of Guardian): only nibbles 2, 4
/// and 6 occur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// Nibble 2: an offset in the resource's own definition bytes.
    Definition(u32),
    /// Nibble 4: an offset in the resource's primary page data.
    Primary(u32),
    /// Nibble 6: an offset in the secondary page data.
    Secondary(u32),
}

impl Target {
    /// Decodes a fixup address; any other space is an error.
    pub fn decode(addr: u32) -> Result<Self> {
        let off = addr & 0x0fff_ffff;
        match addr >> 28 {
            2 => Ok(Self::Definition(off)),
            4 => Ok(Self::Primary(off)),
            6 => Ok(Self::Secondary(off)),
            k => Err(Error::Invalid(format!("fixup address {addr:#010x}: unknown space {k}"))),
        }
    }
}

/// One resource read whole: its definition bytes, where its fixups point,
/// and the pages they point into. A resource's structs live in the
/// definition bytes (big-endian, as tags are); a block in them is 12 bytes:
/// a count, an address a fixup fills, and a word not read.
#[derive(Debug, Clone)]
pub struct ResourceData {
    /// The definition bytes (the zone's definition data at the entry's offset).
    pub definition: Vec<u8>,
    /// Offset of the root struct in [`Self::definition`].
    pub root: u32,
    /// Fixups by the definition offset of the word they fill.
    pub fixups: HashMap<u32, Target>,
    /// The primary page's inflated bytes, and where the resource starts in it.
    pub primary: Option<(Arc<Vec<u8>>, usize)>,
    /// The secondary page and offset, if any.
    pub secondary: Option<(Arc<Vec<u8>>, usize)>,
}

impl ResourceData {
    pub(crate) fn read_definition(
        mem: &mut impl crate::tag::TagMemory,
        definitions: Option<(u32, u32)>,
        index: usize,
        e: &ResourceEntry,
    ) -> Result<Self> {
        let (size, addr) = definitions.ok_or_else(|| Error::Invalid("zone has no definition data".into()))?;
        let (off, len) = (e.words[0], e.words[1]);
        if off < 0 || len < 0 || off as u64 + len as u64 > size as u64 {
            return Err(Error::Invalid(format!("resource {index}: definition {off:#x}+{len:#x} past {size:#x}")));
        }
        let definition = mem.read_addr(addr.wrapping_add(off as u32), len as usize)?;
        let root = match Target::decode(e.root)? {
            Target::Definition(o) => o,
            t => return Err(Error::Invalid(format!("resource {index}: root {t:?} is not in its definition"))),
        };
        let (n, at) = e.fixups;
        let raw = read_table(mem, at, n, 8, "resource fixups")?;
        let mut fixups = HashMap::with_capacity(n as usize);
        for c in raw.chunks_exact(8) {
            fixups.insert(be32(c, 0), Target::decode(be32(c, 4))?);
        }
        Ok(Self { definition, root, fixups, primary: None, secondary: None })
    }

    /// A big-endian word of the definition bytes.
    pub fn word(&self, at: u32) -> Result<u32> {
        let a = at as usize;
        self.definition
            .get(a..a + 4)
            .map(|b| be32(b, 0))
            .ok_or_else(|| Error::Invalid(format!("resource definition word at {at:#x} is past its end")))
    }

    /// A big-endian half-word of the definition bytes.
    pub fn half(&self, at: u32) -> Result<u16> {
        let a = at as usize;
        self.definition
            .get(a..a + 2)
            .map(|b| be16(b, 0))
            .ok_or_else(|| Error::Invalid(format!("resource definition half at {at:#x} is past its end")))
    }

    /// Where the word at `at` points, if a fixup fills it.
    pub fn target(&self, at: u32) -> Option<Target> {
        self.fixups.get(&at).copied()
    }

    /// The block at `at`: its count and where its elements are; an empty
    /// block has no target. A count with no fixup is an error.
    pub fn block(&self, at: u32) -> Result<(u32, Option<Target>)> {
        let n = self.word(at)?;
        if n == 0 {
            return Ok((0, None));
        }
        let t = self
            .target(at + 4)
            .ok_or_else(|| Error::Invalid(format!("resource block at {at:#x} has {n} elements and no fixup")))?;
        Ok((n, Some(t)))
    }

    /// `len` bytes at `target`.
    pub fn bytes(&self, target: Target, len: usize) -> Result<&[u8]> {
        let (src, base, what): (&[u8], usize, &'static str) = match target {
            Target::Definition(o) => (&self.definition, o as usize, "resource definition"),
            Target::Primary(o) => {
                let (p, at) = self.primary.as_ref().ok_or_else(|| Error::Page("no primary page".into()))?;
                (p.as_slice(), at + o as usize, "primary page")
            }
            Target::Secondary(o) => {
                let (p, at) = self.secondary.as_ref().ok_or_else(|| Error::Page("no secondary page".into()))?;
                (p.as_slice(), at + o as usize, "secondary page")
            }
        };
        src.get(base..base.saturating_add(len)).ok_or(Error::Bounds {
            what,
            offset: base as u64,
            size: len as u64,
            limit: src.len() as u64,
        })
    }

    /// The definition offset `target` names; a page target is an error.
    pub fn definition_offset(target: Target) -> Result<u32> {
        match target {
            Target::Definition(o) => Ok(o),
            t => Err(Error::Invalid(format!("{t:?} where a definition struct was expected"))),
        }
    }
}

impl Segment {
    /// The page and byte offset of the segment's required data: the part
    /// every load reads. `None` when the segment has none.
    pub fn required(&self) -> Option<(usize, usize)> {
        let page = i16::from_be_bytes([self.raw[0], self.raw[1]]);
        let offset = i32::from_be_bytes(self.raw[4..8].try_into().unwrap());
        (page >= 0 && offset >= 0).then_some((page as usize, offset as usize))
    }

    /// The page and byte offset of the segment's optional data: the part a
    /// load may skip (a bitmap's high resolution pixels). `None` when the
    /// segment has none.
    pub fn optional(&self) -> Option<(usize, usize)> {
        let page = i16::from_be_bytes([self.raw[2], self.raw[3]]);
        let offset = i32::from_be_bytes(self.raw[8..12].try_into().unwrap());
        (page >= 0 && offset >= 0).then_some((page as usize, offset as usize))
    }
}

/// The `play` tag's external maps, page table and segment table.
#[derive(Debug, Clone)]
pub struct Play {
    /// Paths of the other maps pages may live in, as written in the tag.
    pub externals: Vec<String>,
    /// Pages.
    pub pages: Vec<Page>,
    /// Segments.
    pub segments: Vec<Segment>,
    /// The size table (`play +0x24`, `0x10` each): each element's overall
    /// size (`+0`), the bytes a segment part spans when its size index
    /// names it ([`Segment::size_indices`]).
    pub sizes: Vec<u32>,
}

impl Play {
    /// Which file holds `page`.
    pub fn source(&self, page: &Page) -> Result<PageSource> {
        if page.shared < 0 {
            return Ok(PageSource::Local);
        }
        let path = self
            .externals
            .get(page.shared as usize)
            .ok_or_else(|| Error::Page(format!("page names external {}", page.shared)))?;
        let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
        Ok(PageSource::External(name.to_ascii_lowercase()))
    }
}

fn read_table(
    mem: &mut impl crate::tag::TagMemory,
    addr: u32,
    count: u32,
    len: usize,
    what: &str,
) -> Result<Vec<u8>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let total = (count as usize)
        .checked_mul(len)
        .filter(|&t| t <= 1 << 28)
        .ok_or_else(|| Error::Invalid(format!("{what}: {count} entries")))?;
    mem.read_addr(addr, total)
}

impl<R: Read + Seek> H3Map<R> {
    /// Reads `count` entries of `len` bytes at `addr`, checking the count.
    fn table(&mut self, addr: u32, count: u32, len: usize, what: &str) -> Result<Vec<u8>> {
        read_table(self, addr, count, len, what)
    }

    /// The `zone` tag, read from the map the first time only: its table has a
    /// row for every resource, and each texture, model and sound asks for it.
    pub fn zone(&mut self) -> Result<Arc<Zone>> {
        if let Some(zone) = &self.zone {
            return Ok(zone.clone());
        }
        let zone = Arc::new(self.read_zone()?);
        self.zone = Some(zone.clone());
        Ok(zone)
    }

    fn read_zone(&mut self) -> Result<Zone> {
        let id = self.singleton(zone_group())?;
        let t = self.read_tag(id)?;
        if t.len() < ZONE_MIN {
            return Err(Error::Invalid("zone tag is too short".into()));
        }
        let tb = self.table(be32(&t, ZONE_TYPES.1), be32(&t, ZONE_TYPES.0), TYPE_LEN, "zone types")?;
        let types = tb
            .chunks_exact(TYPE_LEN)
            .map(|c| ResourceType { guid: c[..16].try_into().unwrap() })
            .collect();
        let rb = self.table(
            be32(&t, ZONE_RESOURCES.1),
            be32(&t, ZONE_RESOURCES.0),
            RESOURCE_LEN,
            "zone resources",
        )?;
        let resources = rb
            .chunks_exact(RESOURCE_LEN)
            .map(|c| ResourceEntry {
                parent: TagId(be32(c, 0xc)),
                salt: be16(c, 0x10),
                type_index: c[0x12],
                flags: c[0x13],
                words: [be32(c, 0x14) as i32, be32(c, 0x18) as i32, be32(c, 0x1c) as i32],
                bits: be16(c, 0x20),
                segment: be16(c, 0x22) as i16,
                root: be32(c, 0x24),
                fixups: (be32(c, 0x28), be32(c, 0x2c)),
                definition_fixups: (be32(c, 0x34), be32(c, 0x38)),
            })
            .collect();
        let definitions = (t.len() >= ZONE_DEFINITIONS.1 + 4)
            .then(|| (be32(&t, ZONE_DEFINITIONS.0), be32(&t, ZONE_DEFINITIONS.1)));
        Ok(Zone { types, resources, definitions })
    }

    /// The `play` tag, read from the map the first time only, as [`Self::zone`].
    pub fn play(&mut self) -> Result<Arc<Play>> {
        if let Some(play) = &self.play {
            return Ok(play.clone());
        }
        let play = Arc::new(self.read_play()?);
        self.play = Some(play.clone());
        Ok(play)
    }

    fn read_play(&mut self) -> Result<Play> {
        let id = self.singleton(play_group())?;
        let t = self.read_tag(id)?;
        if t.len() < PLAY_MIN {
            return Err(Error::Invalid("play tag is too short".into()));
        }
        let eb = self.table(
            be32(&t, PLAY_EXTERNALS.1),
            be32(&t, PLAY_EXTERNALS.0),
            EXTERNAL_LEN,
            "play externals",
        )?;
        let externals = eb
            .chunks_exact(EXTERNAL_LEN)
            .map(|c| {
                let end = c.iter().position(|&b| b == 0).unwrap_or(c.len());
                String::from_utf8_lossy(&c[..end]).into_owned()
            })
            .collect();
        let pb = self.table(be32(&t, PLAY_PAGES.1), be32(&t, PLAY_PAGES.0), PAGE_LEN, "play pages")?;
        let pages = pb
            .chunks_exact(PAGE_LEN)
            .map(|c| Page {
                salt: be16(c, 0),
                flags: c[2],
                codec: c[3] as i8,
                shared: be16(c, 4) as i16,
                offset: be32(c, 8) as i32,
                stored_size: be32(c, 0xc) as i32,
                size: be32(c, 0x10) as i32,
                checksum: be32(c, 0x14),
            })
            .collect();
        let sb = self.table(
            be32(&t, PLAY_SEGMENTS.1),
            be32(&t, PLAY_SEGMENTS.0),
            SEGMENT_LEN,
            "play segments",
        )?;
        let segments = sb
            .chunks_exact(SEGMENT_LEN)
            .map(|c| Segment::parse(c.try_into().unwrap()))
            .collect();
        let zb = self.table(be32(&t, PLAY_SIZES.1), be32(&t, PLAY_SIZES.0), SIZE_LEN, "play sizes")?;
        let sizes = zb.chunks_exact(SIZE_LEN).map(|c| be32(c, 0)).collect();
        Ok(Play { externals, pages, segments, sizes })
    }

    /// Reads one page from this map's own resource section: stored bytes as
    /// they are, Deflate pages inflated. The result is exactly
    /// [`Page::size`] bytes, or this is an error.
    pub fn read_page_here(&mut self, page: &Page) -> Result<Vec<u8>> {
        page.read(|offset, size| self.read_resource(offset, size))
    }
}

impl Page {
    pub(crate) fn read(&self, read: impl FnOnce(u64, usize) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
        let bad = |m: String| Error::Page(m);
        let (offset, stored, size) = (self.offset, self.stored_size, self.size);
        if offset < 0 || stored < 0 || size < 0 || size as u64 > MAX_PAGE {
            return Err(bad(format!("page range {offset}+{stored} -> {size}")));
        }
        let raw = read(offset as u64, stored as usize)?;
        let out = match self.codec {
            Page::STORED => raw,
            Page::DEFLATE => {
                let mut out = Vec::with_capacity(size as usize);
                // One byte past the recorded size, to tell "too long" from "exact".
                DeflateDecoder::new(&raw[..]).take(size as u64 + 1).read_to_end(&mut out)?;
                out
            }
            c => return Err(bad(format!("codec {c}"))),
        };
        if out.len() != size as usize {
            return Err(bad(format!("page is {} bytes, recorded {size}", out.len())));
        }
        Ok(out)
    }
}

/// A map and the shared maps its pages may live in, by lower-case file name.
pub struct MapSet<R> {
    /// The map that owns the tags.
    pub main: H3Map<R>,
    /// The maps `play` may name; a page in a map not here is an error.
    pub shared: Vec<(String, H3Map<R>)>,
    /// Pages [`MapSet::cached_page`] has inflated, by page index: a level's
    /// geometry and collision share one large page.
    pub cache: HashMap<usize, Arc<Vec<u8>>>,
    /// Source bitmap, sound, model buffer and animation group records from the same export, shared across levels.
    pub resources: Option<Arc<crate::resource_index::ResourceIndex<R>>>,
    /// Small images a converter has read once, by bitmap tag of [`Self::main`]:
    /// its width, height and RGBA8 texels, `None` when it did not read. A
    /// particle gradient many effects name sits on a page of up to 60 MB,
    /// which is then inflated once per set, not once per effect.
    pub sprites: HashMap<TagId, Option<Arc<(usize, usize, Vec<u8>)>>>,
}

impl<R: Read + Seek> MapSet<R> {
    /// A set of just `main`.
    pub fn new(main: H3Map<R>) -> Self {
        Self { main, shared: Vec::new(), cache: HashMap::new(), resources: None, sprites: HashMap::new() }
    }

    /// Adds a shared map under its file name (`shared.map`).
    pub fn with(mut self, name: &str, map: H3Map<R>) -> Self {
        self.shared.push((name.to_ascii_lowercase(), map));
        self
    }

    /// Reads a page of `play`, from this map or from the shared map it names.
    pub fn read_page(&mut self, play: &Play, page: &Page) -> Result<Vec<u8>> {
        match play.source(page)? {
            PageSource::Local => self.main.read_page_here(page),
            PageSource::External(name) => {
                let map = self
                    .shared
                    .iter_mut()
                    .find(|(n, _)| *n == name)
                    .map(|(_, m)| m)
                    .ok_or_else(|| Error::Page(format!("page is in {name}, which was not supplied")))?;
                map.read_page_here(page)
            }
        }
    }

    /// Reads a page of `play`, the `play` tag of shared map number `owner`
    /// (an index into [`Self::shared`]): a page that map calls its own is in
    /// that map, not in [`Self::main`]; one it puts in another shared map is
    /// read from there.
    pub fn read_page_of(&mut self, owner: usize, play: &Play, page: &Page) -> Result<Vec<u8>> {
        match play.source(page)? {
            PageSource::Local => self.shared.get_mut(owner).ok_or_else(|| Error::Page(format!("no shared map {owner}")))?.1.read_page_here(page),
            PageSource::External(name) => {
                let map = self
                    .shared
                    .iter_mut()
                    .find(|(n, _)| *n == name)
                    .map(|(_, m)| m)
                    .ok_or_else(|| Error::Page(format!("page is in {name}, which was not supplied")))?;
                map.read_page_here(page)
            }
        }
    }

    /// Page `index` of `play`, inflated once and kept in [`Self::cache`].
    pub fn cached_page(&mut self, play: &Play, index: usize) -> Result<Arc<Vec<u8>>> {
        if let Some(p) = self.cache.get(&index) {
            return Ok(p.clone());
        }
        let page = *play.pages.get(index).ok_or_else(|| Error::Page(format!("no page {index}")))?;
        let bytes = Arc::new(self.read_page(play, &page)?);
        self.cache.insert(index, bytes.clone());
        Ok(bytes)
    }

    /// The bytes of segment `segment`, bounded: the primary part (its page
    /// from its offset, [`Play::sizes`] of its size index long), then the
    /// secondary part the same way when the segment has one. A part with
    /// no size index, or a span past its page, is an error: the bytes of a
    /// neighbouring resource are never read.
    pub fn segment_bytes(&mut self, play: &Play, segment: usize) -> Result<Vec<u8>> {
        let seg = *play.segments.get(segment).ok_or_else(|| Error::Invalid(format!("no segment {segment}")))?;
        let mut out = Vec::new();
        for (part, (page, offset, size)) in [
            (seg.primary_page, seg.primary_offset, seg.size_indices[0]),
            (seg.secondary_page, seg.secondary_offset, seg.size_indices[1]),
        ]
        .into_iter()
        .enumerate()
        {
            if page < 0 {
                if part == 0 {
                    return Err(Error::Invalid(format!("segment {segment} has no primary page")));
                }
                continue;
            }
            let len = usize::try_from(size)
                .ok()
                .and_then(|i| play.sizes.get(i))
                .ok_or_else(|| Error::Invalid(format!("segment {segment} part {part}: size index {size}")))?;
            let bytes = self.cached_page(play, page as usize)?;
            let at = usize::try_from(offset).map_err(|_| Error::Invalid(format!("segment {segment}: offset {offset}")))?;
            let span = bytes.get(at..at + *len as usize).ok_or(Error::Bounds {
                what: "segment part",
                offset: at as u64,
                size: u64::from(*len),
                limit: bytes.len() as u64,
            })?;
            out.extend_from_slice(span);
        }
        Ok(out)
    }

    /// Reads resource `index` of `zone`: its definition bytes from the zone's
    /// definition data, its fixups, and the pages its segment names.
    pub fn read_resource(&mut self, zone: &Zone, play: &Play, index: usize) -> Result<ResourceData> {
        let e = *zone.resources.get(index).ok_or_else(|| Error::Invalid(format!("no resource {index}")))?;
        if e.is_empty() {
            return Err(Error::Invalid(format!("resource {index} is an empty slot")));
        }
        let mut data = ResourceData::read_definition(&mut self.main, zone.definitions, index, &e)?;
        let (mut primary, mut secondary) = (None, None);
        if e.segment >= 0 {
            let seg = *play
                .segments
                .get(e.segment as usize)
                .ok_or_else(|| Error::Invalid(format!("resource {index}: no segment {}", e.segment)))?;
            for (page, offset, slot) in [
                (seg.primary_page, seg.primary_offset, &mut primary),
                (seg.secondary_page, seg.secondary_offset, &mut secondary),
            ] {
                if page < 0 {
                    continue;
                }
                let bytes = self.cached_page(play, page as usize)?;
                if offset < 0 || offset as usize > bytes.len() {
                    return Err(Error::Page(format!("resource {index}: offset {offset:#x} past page {page}")));
                }
                *slot = Some((bytes, offset as usize));
            }
        }
        // A BSP another mission's map stores: its definition is here whole.
        if primary.is_none()
            && let Some(resources) = &self.resources
            && structures::page_left_out(&e, play, &data)
            && let Some(owner) = structures::Owner::of(&self.main, zone, &e)
        {
            let bytes = resources.structure(&owner, &data)?.ok_or_else(|| {
                Error::Page(format!("resource {index}: it names no page, and no map of the disc has its data"))
            })?;
            primary = Some((Arc::new(bytes), 0));
        }
        data.primary = primary;
        data.secondary = secondary;
        Ok(data)
    }
}
