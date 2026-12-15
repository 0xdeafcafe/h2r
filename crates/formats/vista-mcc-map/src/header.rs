//! The two Vista/MCC header layouts and the fields read from them.
use crate::VistaMccKind;
use map::{CacheType, Error, Result, StringTableLocation, TagId};

/// Build strings of Halo 2 Vista.
pub const VISTA_BUILDS: [&str; 4] = [
    "11028.07.03.23.1927.main",
    "11081.07.04.30.0934.main",
    "11091.07.05.11.1104.main",
    "11122.07.08.24.1808.main",
];

/// Where a header keeps each field: byte offsets from the file start.
#[derive(Debug)]
pub struct Fields {
    /// Header length; `toof` ends it.
    pub size: usize,
    /// Cache version at `+4`.
    pub version: u32,
    /// File size (MCC: of the uncompressed image).
    pub file_size: usize,
    /// File offset of the tag index header.
    pub meta_offset: usize,
    /// Bytes from the index header to the first tag's data.
    pub index_size: usize,
    /// Bytes of tag data.
    pub tag_data_size: usize,
    /// Index plus tag data.
    pub meta_size: usize,
    /// Virtual address of the index header.
    pub mask: usize,
    /// Build string, 32 bytes.
    pub build: usize,
    /// Cache type, 16 bits.
    pub cache_type: usize,
    /// Creation time, a 64-bit FILETIME.
    pub created: usize,
    /// Internal name, 32 bytes.
    pub name: usize,
    /// Scenario path, 256 bytes.
    pub scenario: usize,
    /// Tag names: count, data offset, data size, index offset.
    pub names: usize,
    /// String id count.
    pub string_count: usize,
    /// String id index offset.
    pub string_index: usize,
    /// String id data offset.
    pub string_data: usize,
    /// String id data size.
    pub string_size: usize,
    /// The 128-byte string slots (Vista only).
    pub string_block: Option<usize>,
    /// Locale globals: offset (`-1` for none), size.
    pub locale: usize,
    /// The map's sound gestalt datum.
    pub gestalt: usize,
    /// The geometry block region: offset, size.
    pub raw_table: usize,
    /// XOR checksum of the bytes after the header.
    pub checksum: usize,
    /// Flags and resource store mask, 16 bits each (MCC only).
    pub flags: Option<usize>,
}

/// Halo 2 Vista's header.
pub const VISTA: Fields = Fields {
    size: 0x800,
    version: 8,
    file_size: 0x8,
    meta_offset: 0x10,
    index_size: 0x14,
    tag_data_size: 0x18,
    meta_size: 0x1c,
    mask: 0x20,
    build: 0x12c,
    cache_type: 0x14c,
    created: 0x184,
    name: 0x1a4,
    scenario: 0x1c8,
    names: 0x2cc,
    string_count: 0x170,
    string_index: 0x178,
    string_data: 0x17c,
    string_size: 0x174,
    string_block: Some(0x16c),
    locale: 0x2dc,
    gestalt: 0x2e4,
    raw_table: 0x2e8,
    checksum: 0x2f0,
    flags: None,
};

/// MCC's header (cache v13).
pub const MCC: Fields = Fields {
    size: 0x380,
    version: 13,
    file_size: 0x8,
    meta_offset: 0x10,
    index_size: 0x2d4,
    tag_data_size: 0x2d8,
    meta_size: 0x14,
    mask: 0x2d0,
    build: 0x90,
    cache_type: 0x18,
    created: 0x48,
    name: 0xb0,
    scenario: 0xd0,
    names: 0x20,
    string_count: 0x30,
    string_index: 0x3c,
    string_data: 0x34,
    string_size: 0x38,
    string_block: None,
    locale: 0x2e4,
    gestalt: 0x2ec,
    raw_table: 0x2f0,
    checksum: 0x2f8,
    flags: Some(0x1c),
};

/// MCC flag: the bytes after the header are stored as compressed chunks.
pub const FLAG_COMPRESSED: u16 = 1;
/// MCC flag the editing kit's maps carry.
pub const FLAG_TOOL_BUILT: u16 = 0x10;

/// The fields read from a Vista/MCC header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VistaMccHeader {
    /// Which engine's layout.
    pub kind: VistaMccKind,
    /// File size (MCC: of the uncompressed image).
    pub file_size: u32,
    /// File offset of the tag index header.
    pub meta_offset: u32,
    /// Bytes from the index header to the first tag's data.
    pub index_size: u32,
    /// Bytes of tag data.
    pub tag_data_size: u32,
    /// Index plus tag data.
    pub meta_size: u32,
    /// Virtual address of the index header.
    pub mask: u32,
    /// Build string (empty in MCC).
    pub build: String,
    /// Cache purpose.
    pub cache_type: CacheType,
    /// Creation time, a FILETIME.
    pub created: u64,
    /// Internal name.
    pub name: String,
    /// Scenario path.
    pub scenario_path: String,
    /// Tag paths, one per index slot.
    pub tag_names: StringTableLocation,
    /// String ids.
    pub strings: StringTableLocation,
    /// The 128-byte string slots (Vista).
    pub string_block: Option<u32>,
    /// Locale globals as (file offset, size).
    pub locale: Option<(u32, u32)>,
    /// The map's sound gestalt.
    pub gestalt: TagId,
    /// The geometry block region as (file offset, size).
    pub raw_table: (u32, u32),
    /// Recorded XOR checksum.
    pub checksum: u32,
    /// MCC flags (0 for Vista).
    pub flags: u16,
    /// MCC resource stores kept outside the map, a bit each (0 for Vista).
    pub stores: u16,
}

pub(crate) fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}
fn half(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().expect("2 bytes"))
}
fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn text(b: &[u8], what: &'static str) -> Result<String> {
    let end = b.iter().position(|c| *c == 0).ok_or(Error::Invalid(what))?;
    String::from_utf8(b[..end].to_vec()).map_err(|_| Error::Invalid(what))
}
fn put_text(b: &mut [u8], s: &str, what: &'static str) -> Result<()> {
    if s.len() >= b.len() {
        return Err(Error::Invalid(what));
    }
    b.fill(0);
    b[..s.len()].copy_from_slice(s.as_bytes());
    Ok(())
}

impl VistaMccHeader {
    /// Which Vista/MCC engine a file's first bytes are for.
    pub fn kind_of(file: &[u8]) -> Result<VistaMccKind> {
        if file.len() < 8 || &file[..4] != b"daeh" {
            return Err(Error::Invalid("header signature"));
        }
        let kind = match word(file, 4) {
            8 => VistaMccKind::Vista,
            13 => VistaMccKind::Mcc,
            10 => return Err(Error::Unsupported("cache version 10 (an MCC build before v13)".into())),
            v => return Err(Error::Unsupported(format!("version {v}"))),
        };
        let f = kind.fields();
        if file.len() < f.size || &file[f.size - 4..f.size] != b"toof" {
            return Err(Error::Invalid("header/footer signature"));
        }
        if kind == VistaMccKind::Vista {
            let build = text(&file[f.build..f.build + 32], "build")?;
            if !VISTA_BUILDS.contains(&build.as_str()) {
                let xbox = text(&file[0x120..0x140], "build").unwrap_or_default();
                return Err(Error::Unsupported(match xbox.as_str() {
                    "02.09.27.09809" => "an Xbox map, not a Vista/MCC one".into(),
                    _ => format!("v8 build {build:?}; expected Halo 2 Vista"),
                }));
            }
        }
        Ok(kind)
    }

    /// Read the header of a file.
    pub fn read(file: &[u8]) -> Result<Self> {
        let kind = Self::kind_of(file)?;
        let f = kind.fields();
        let h = &file[..f.size];
        let table = |count, index, data, size| StringTableLocation {
            count: word(h, count),
            index_offset: word(h, index),
            data_offset: word(h, data),
            data_size: word(h, size),
        };
        let locale = word(h, f.locale);
        Ok(Self {
            kind,
            file_size: word(h, f.file_size),
            meta_offset: word(h, f.meta_offset),
            index_size: word(h, f.index_size),
            tag_data_size: word(h, f.tag_data_size),
            meta_size: word(h, f.meta_size),
            mask: word(h, f.mask),
            build: text(&h[f.build..f.build + 32], "build")?,
            cache_type: u32::from(half(h, f.cache_type)).into(),
            created: u64::from(word(h, f.created)) | u64::from(word(h, f.created + 4)) << 32,
            name: text(&h[f.name..f.name + 32], "name")?,
            scenario_path: text(&h[f.scenario..f.scenario + 256], "scenario path")?,
            tag_names: table(f.names, f.names + 0xc, f.names + 4, f.names + 8),
            strings: table(f.string_count, f.string_index, f.string_data, f.string_size),
            string_block: f.string_block.map(|at| word(h, at)),
            locale: (locale != u32::MAX).then(|| (locale, word(h, f.locale + 4))),
            gestalt: TagId(word(h, f.gestalt)),
            raw_table: (word(h, f.raw_table), word(h, f.raw_table + 4)),
            checksum: word(h, f.checksum),
            flags: f.flags.map_or(0, |at| half(h, at)),
            stores: f.flags.map_or(0, |at| half(h, at + 2)),
        })
    }

    /// Write these fields over a header of this kind's length. Bytes no
    /// field owns are left as they are; the signatures and version are set.
    pub fn write(&self, h: &mut [u8]) -> Result<()> {
        let f = self.kind.fields();
        if h.len() != f.size {
            return Err(Error::Invalid("header length"));
        }
        h[..4].copy_from_slice(b"daeh");
        put(h, 4, f.version);
        h[f.size - 4..].copy_from_slice(b"toof");
        put(h, f.file_size, self.file_size);
        put(h, f.meta_offset, self.meta_offset);
        put(h, f.index_size, self.index_size);
        put(h, f.tag_data_size, self.tag_data_size);
        put(h, f.meta_size, self.meta_size);
        put(h, f.mask, self.mask);
        put_text(&mut h[f.build..f.build + 32], &self.build, "build")?;
        let kind = match self.cache_type {
            CacheType::Campaign => 0u16,
            CacheType::Multiplayer => 1,
            CacheType::MainMenu => 2,
            CacheType::Shared => 3,
            CacheType::SinglePlayerShared => 4,
            CacheType::Unknown(_) => return Err(Error::Invalid("cache type")),
        };
        h[f.cache_type..f.cache_type + 2].copy_from_slice(&kind.to_le_bytes());
        h[f.created..f.created + 8].copy_from_slice(&self.created.to_le_bytes());
        put_text(&mut h[f.name..f.name + 32], &self.name, "name")?;
        put_text(&mut h[f.scenario..f.scenario + 256], &self.scenario_path, "scenario path")?;
        put(h, f.names, self.tag_names.count);
        put(h, f.names + 4, self.tag_names.data_offset);
        put(h, f.names + 8, self.tag_names.data_size);
        put(h, f.names + 0xc, self.tag_names.index_offset);
        put(h, f.string_count, self.strings.count);
        put(h, f.string_index, self.strings.index_offset);
        put(h, f.string_data, self.strings.data_offset);
        put(h, f.string_size, self.strings.data_size);
        if let (Some(at), Some(v)) = (f.string_block, self.string_block) {
            put(h, at, v);
        }
        let (locale, locale_size) = self.locale.unwrap_or((u32::MAX, 0));
        put(h, f.locale, locale);
        put(h, f.locale + 4, locale_size);
        put(h, f.gestalt, self.gestalt.0);
        put(h, f.raw_table, self.raw_table.0);
        put(h, f.raw_table + 4, self.raw_table.1);
        put(h, f.checksum, self.checksum);
        if let Some(at) = f.flags {
            h[at..at + 2].copy_from_slice(&self.flags.to_le_bytes());
            h[at + 2..at + 4].copy_from_slice(&self.stores.to_le_bytes());
        }
        Ok(())
    }

    /// Whether an MCC file's body is stored compressed.
    pub fn compressed(&self) -> bool {
        self.flags & FLAG_COMPRESSED != 0
    }
}
