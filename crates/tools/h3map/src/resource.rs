//! Resources: the `zone` tag's resource table and the `play` tag's pages.
//!
//! Bulk data (bitmap pixels, geometry, animation, sound) is not in the tag
//! image. `zone` lists each resource and `play` lists the pages that hold
//! them. A page is stored or raw Deflate, and lives in the map itself or in
//! one of the maps `play` names (`shared.map`, `mainmenu.map`). [`MapSet`]
//! routes a page to the right file.

use std::io::{Read, Seek};

use flate2::read::DeflateDecoder;

use crate::map::{FourCc, H3Map, TagId};
use crate::{Error, Result};

/// A page larger than this is refused: no retail page comes near it.
const MAX_PAGE: u64 = 1 << 28;

const ZONE_MIN: usize = 0x100;
const ZONE_TYPES: (usize, usize) = (0x4, 0x8);
const ZONE_RESOURCES: (usize, usize) = (0x58, 0x5c);
const TYPE_LEN: usize = 0x1c;
const RESOURCE_LEN: usize = 0x40;

const PLAY_MIN: usize = 0x38;
const PLAY_EXTERNALS: (usize, usize) = (0xc, 0x10);
const PLAY_PAGES: (usize, usize) = (0x18, 0x1c);
const PLAY_SEGMENTS: (usize, usize) = (0x30, 0x34);
const EXTERNAL_LEN: usize = 0x108;
const PAGE_LEN: usize = 0x58;
const SEGMENT_LEN: usize = 0x10;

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
}

impl ResourceEntry {
    /// Whether the entry is an unused slot.
    pub fn is_empty(&self) -> bool {
        self.type_index == 0xff
    }
}

/// The `zone` tag's resource types and resource table.
#[derive(Debug, Clone)]
pub struct Zone {
    /// Resource types.
    pub types: Vec<ResourceType>,
    /// Resources, in table order.
    pub resources: Vec<ResourceEntry>,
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

impl<R: Read + Seek> H3Map<R> {
    /// Reads `count` entries of `len` bytes at `addr`, checking the count.
    fn table(&mut self, addr: u32, count: u32, len: usize, what: &str) -> Result<Vec<u8>> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let total = (count as usize)
            .checked_mul(len)
            .filter(|&t| t <= 1 << 28)
            .ok_or_else(|| Error::Invalid(format!("{what}: {count} entries")))?;
        self.read_tag_addr(addr, total)
    }

    /// Reads the `zone` tag.
    pub fn zone(&mut self) -> Result<Zone> {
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
                type_index: c[0x12],
                flags: c[0x13],
                words: [be32(c, 0x14) as i32, be32(c, 0x18) as i32, be32(c, 0x1c) as i32],
                bits: be16(c, 0x20),
                segment: be16(c, 0x22) as i16,
            })
            .collect();
        Ok(Zone { types, resources })
    }

    /// Reads the `play` tag.
    pub fn play(&mut self) -> Result<Play> {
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
            .map(|c| Segment { raw: c.try_into().unwrap() })
            .collect();
        Ok(Play { externals, pages, segments })
    }

    /// Reads one page from this map's own resource section: stored bytes as
    /// they are, Deflate pages inflated. The result is exactly
    /// [`Page::size`] bytes, or this is an error.
    pub fn read_page_here(&mut self, page: &Page) -> Result<Vec<u8>> {
        let bad = |m: String| Error::Page(m);
        let (offset, stored, size) = (page.offset, page.stored_size, page.size);
        if offset < 0 || stored < 0 || size < 0 || size as u64 > MAX_PAGE {
            return Err(bad(format!("page range {offset}+{stored} -> {size}")));
        }
        let raw = self.read_resource(offset as u64, stored as usize)?;
        let out = match page.codec {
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
}

impl<R: Read + Seek> MapSet<R> {
    /// A set of just `main`.
    pub fn new(main: H3Map<R>) -> Self {
        Self { main, shared: Vec::new() }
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
}
