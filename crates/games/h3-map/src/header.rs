//! The `0x3000`-byte cache header.

use crate::{Error, Result};

/// Size of the header; the first section starts after it.
pub const HEADER_LEN: usize = 0x3000;
/// The only cache version this reader knows: Halo 3 Xbox 360 retail.
pub const VERSION: u32 = 11;
const HEAD: &[u8; 4] = b"head";
const FOOT: &[u8; 4] = b"foot";

// Field offsets, re-derived from the retail files.
const O_VERSION: usize = 0x4;
const O_FILE_SIZE: usize = 0x8;
const O_INDEX: usize = 0x10;
const O_TAG_BUFFER: usize = 0x14;
const O_META_SIZE: usize = 0x18;
const O_BUILD: usize = 0x11c;
const O_TYPE: usize = 0x13c;
const O_NAME: usize = 0x18c;
const O_SCENARIO: usize = 0x1b0;
const O_NAMES: usize = 0x2b4;
const O_STRING_IDS: usize = 0x158;
const O_CHECKSUM: usize = 0x2c4;
const O_META_BASE: usize = 0x2e8;
const O_XDK: usize = 0x2ec;
const O_PARTITIONS: usize = 0x2f0;
const O_MASKS: usize = 0x46c;
const O_SECTIONS: usize = 0x47c;
const O_FOOTER: usize = 0x2ffc;

/// What a map file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapType {
    /// A campaign level.
    Campaign,
    /// A multiplayer map.
    Multiplayer,
    /// `mainmenu.map`.
    MainMenu,
    /// `shared.map`: resources only, no tags.
    Shared,
    /// `campaign.map`: resources only, no tags.
    SinglePlayerShared,
    /// A value this reader does not name.
    Other(i16),
}

impl MapType {
    /// The map type a file's first bytes say (at least `0x140` of them), or
    /// `None` when they are too short. It does not check the rest of the header.
    pub fn of_head(head: &[u8]) -> Option<Self> {
        let b = head.get(O_TYPE..O_TYPE + 2)?;
        Some(Self::from_raw(i16::from_be_bytes([b[0], b[1]])))
    }

    fn from_raw(v: i16) -> Self {
        match v {
            0 => Self::Campaign,
            1 => Self::Multiplayer,
            2 => Self::MainMenu,
            3 => Self::Shared,
            4 => Self::SinglePlayerShared,
            n => Self::Other(n),
        }
    }
}

/// The four sections, in header order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    /// String ids and the tag name table.
    Debug = 0,
    /// Resource pages.
    Resource = 1,
    /// The tag memory image.
    Tag = 2,
    /// Localised strings.
    Locale = 3,
}

/// One section: its virtual range and the mask that maps it into the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Section {
    /// Virtual address of the section's start.
    pub vaddr: u32,
    /// Size in bytes; zero if the file has none.
    pub size: u32,
    /// Added to a virtual address (wrapping, 32 bit) to give a file offset.
    pub mask: u32,
}

impl Section {
    /// File offset of the section's first byte.
    pub fn file_start(&self) -> u64 {
        self.vaddr.wrapping_add(self.mask) as u64
    }

    /// File offset of `vaddr`, if it lies inside the section.
    pub fn file_offset(&self, vaddr: u32) -> Option<u64> {
        let rel = vaddr.checked_sub(self.vaddr)?;
        (rel < self.size).then(|| self.file_start() + rel as u64)
    }
}

/// Where a string table (tag names or string ids) is, in the debug section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NameTable {
    /// Number of strings.
    pub count: u32,
    /// Virtual address of the NUL-terminated names.
    pub data: u32,
    /// Byte size of the names.
    pub data_size: u32,
    /// Virtual address of the per-tag `i32` offsets into the names.
    pub index: u32,
}

/// The cache header.
#[derive(Debug, Clone)]
pub struct Header {
    /// Cache version, always [`VERSION`].
    pub version: u32,
    /// File length the header records.
    pub file_size: u32,
    /// Virtual address (tag space) of the tag index header; zero if none.
    pub index_vaddr: u32,
    /// The tag section's virtual start.
    pub tag_buffer: u32,
    /// Size of the tag memory image.
    pub meta_size: u32,
    /// Build string.
    pub build: String,
    /// What kind of map this is.
    pub map_type: MapType,
    /// Internal map name.
    pub name: String,
    /// Scenario tag path.
    pub scenario: String,
    /// Tag-name table location.
    pub names: NameTable,
    /// String-id table location: one string per global string index.
    pub string_ids: NameTable,
    /// The header's checksum field.
    pub checksum: u32,
    /// Virtual address tag pointers are relative to.
    pub meta_base: u32,
    /// XDK build the game was made with.
    pub xdk: u32,
    /// The six memory partitions: (load address, size).
    pub partitions: [(u32, u32); 6],
    /// Debug, resource, tag and locale sections.
    pub sections: [Section; 4],
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}

fn text(b: &[u8], o: usize, max: usize) -> String {
    let s = &b[o..o + max];
    let end = s.iter().position(|&c| c == 0).unwrap_or(max);
    String::from_utf8_lossy(&s[..end]).into_owned()
}

impl Header {
    /// Parses and checks `bytes`, the first [`HEADER_LEN`] bytes of a map.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < HEADER_LEN {
            return Err(Error::Invalid(format!("header is {} bytes", bytes.len())));
        }
        if &bytes[..4] != HEAD || &bytes[O_FOOTER..O_FOOTER + 4] != FOOT {
            return Err(Error::Invalid("no head/foot tags: not a cache file".into()));
        }
        let version = be32(bytes, O_VERSION);
        if version != VERSION {
            return Err(Error::Unsupported(format!("cache version {version}")));
        }
        let mut partitions = [(0, 0); 6];
        for (i, p) in partitions.iter_mut().enumerate() {
            *p = (be32(bytes, O_PARTITIONS + 8 * i), be32(bytes, O_PARTITIONS + 8 * i + 4));
        }
        let mut sections = [Section::default(); 4];
        for (i, s) in sections.iter_mut().enumerate() {
            *s = Section {
                vaddr: be32(bytes, O_SECTIONS + 8 * i),
                size: be32(bytes, O_SECTIONS + 8 * i + 4),
                mask: be32(bytes, O_MASKS + 4 * i),
            };
        }
        Ok(Self {
            version,
            file_size: be32(bytes, O_FILE_SIZE),
            index_vaddr: be32(bytes, O_INDEX),
            tag_buffer: be32(bytes, O_TAG_BUFFER),
            meta_size: be32(bytes, O_META_SIZE),
            build: text(bytes, O_BUILD, 32),
            map_type: MapType::from_raw(i16::from_be_bytes([bytes[O_TYPE], bytes[O_TYPE + 1]])),
            name: text(bytes, O_NAME, 32),
            scenario: text(bytes, O_SCENARIO, 32),
            names: NameTable {
                count: be32(bytes, O_NAMES),
                data: be32(bytes, O_NAMES + 4),
                data_size: be32(bytes, O_NAMES + 8),
                index: be32(bytes, O_NAMES + 12),
            },
            string_ids: NameTable {
                count: be32(bytes, O_STRING_IDS),
                data_size: be32(bytes, O_STRING_IDS + 4),
                index: be32(bytes, O_STRING_IDS + 8),
                data: be32(bytes, O_STRING_IDS + 12),
            },
            checksum: be32(bytes, O_CHECKSUM),
            meta_base: be32(bytes, O_META_BASE),
            xdk: be32(bytes, O_XDK),
            partitions,
            sections,
        })
    }

    /// The section of this kind.
    pub fn section(&self, kind: SectionKind) -> &Section {
        &self.sections[kind as usize]
    }

    /// File offset of a tag-space address (a pointer inside a tag), if it is
    /// inside the tag memory image.
    pub fn tag_file_offset(&self, addr: u32) -> Option<u64> {
        let tag = self.section(SectionKind::Tag);
        let rel = addr.checked_sub(self.meta_base)?;
        (rel < tag.size).then(|| tag.file_start() + rel as u64)
    }
}
