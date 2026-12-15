//! A Vista/MCC map held in memory: its index, names and strings, and tag data by
//! address.
use crate::header::{VistaMccHeader, word};
use crate::{VistaMccKind, compress};
use map::{Error, FourCC, Result, StringTableLocation, TagGroup, TagId};
use std::borrow::Cow;

/// Tables are far smaller in shipped maps. Bounds what a header can ask for.
const MAX_SLOTS: u32 = 0xffff;
const MAX_STRINGS: u32 = 1 << 20;

/// One used slot of the tag index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VistaMccTag {
    /// Tag group.
    pub group: FourCC,
    /// Datum: salt and index slot.
    pub id: TagId,
    /// Virtual address of the tag's data; 0 for a tag of the shared map.
    pub address: u32,
    /// Bytes of the tag's root; 0 for a tag of the shared map.
    pub size: u32,
}

impl VistaMccTag {
    /// Whether the entry names a tag kept in another map: it has no data
    /// here.
    pub fn external(&self) -> bool {
        self.address == 0 && self.size == 0
    }
}

/// A Halo 2 Vista or MCC map, whole and uncompressed in memory.
#[derive(Debug)]
pub struct VistaMccMap {
    bytes: Vec<u8>,
    header: VistaMccHeader,
    was_compressed: bool,
    groups: Vec<TagGroup>,
    slots: Vec<Option<VistaMccTag>>,
    names: Vec<Option<String>>,
    strings: Vec<Option<String>>,
    scenario: TagId,
    globals: TagId,
    index_word_14: u32,
}

/// XOR of every little-endian dword of `bytes`; a last 1 to 3 bytes are
/// left out. The Vista/MCC checksum is this over the file after its header.
pub fn vista_mcc_xor(bytes: &[u8]) -> u32 {
    let (words, _) = bytes.as_chunks::<4>();
    words.iter().fold(0, |x, w| x ^ u32::from_le_bytes(*w))
}

fn range<'a>(bytes: &'a [u8], offset: u64, size: u64, what: &'static str) -> Result<&'a [u8]> {
    let end = offset.checked_add(size).filter(|end| *end <= bytes.len() as u64);
    match end {
        Some(end) => Ok(&bytes[offset as usize..end as usize]),
        None => Err(Error::Bounds { what, offset, size, limit: bytes.len() as u64 }),
    }
}

/// An index of offsets into a blob of NUL-terminated strings; `-1` is none.
fn string_table(bytes: &[u8], t: StringTableLocation, max: u32, what: &'static str) -> Result<Vec<Option<String>>> {
    if t.count > max {
        return Err(Error::Limit);
    }
    let index = range(bytes, t.index_offset.into(), u64::from(t.count) * 4, what)?;
    let blob = range(bytes, t.data_offset.into(), t.data_size.into(), what)?;
    let (offsets, _) = index.as_chunks::<4>();
    offsets
        .iter()
        .map(|o| {
            let at = u32::from_le_bytes(*o);
            if at == u32::MAX {
                return Ok(None);
            }
            let rest = blob.get(at as usize..).ok_or(Error::Invalid(what))?;
            let end = rest.iter().position(|c| *c == 0).ok_or(Error::Invalid(what))?;
            Ok(Some(String::from_utf8_lossy(&rest[..end]).into_owned()))
        })
        .collect()
}

fn group(value: u32) -> Option<FourCC> {
    (value != u32::MAX && value != 0).then(|| FourCC::from_u32(value))
}

impl VistaMccMap {
    /// Read a map file.
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self> {
        Self::parse(std::fs::read(path)?)
    }

    /// Read a map from its file's bytes. A compressed MCC file is inflated.
    pub fn parse(file: Vec<u8>) -> Result<Self> {
        let first = VistaMccHeader::read(&file)?;
        let was_compressed = first.compressed();
        let bytes = if was_compressed { compress::decompress(&file)? } else { file };
        let header = VistaMccHeader::read(&bytes)?;
        if u64::from(header.index_size) + u64::from(header.tag_data_size) != u64::from(header.meta_size) {
            return Err(Error::Invalid("metadata size is not the index plus the tag data"));
        }
        let meta = range(&bytes, header.meta_offset.into(), header.meta_size.into(), "metadata")?;
        if meta.len() < 0x20 || &meta[0x1c..0x20] != b"sgat" {
            return Err(Error::Invalid("tag index signature"));
        }
        // The index header's pointers are offsets from itself.
        let (groups_at, group_count) = (word(meta, 0), word(meta, 4));
        let (tags_at, slot_count) = (word(meta, 8), word(meta, 0x18));
        if slot_count > MAX_SLOTS || group_count > MAX_SLOTS {
            return Err(Error::Limit);
        }
        let table = range(meta, groups_at.into(), u64::from(group_count) * 12, "group table")?;
        let groups = table
            .as_chunks::<12>()
            .0
            .iter()
            .map(|g| {
                Ok(TagGroup {
                    class: group(word(g, 0)).ok_or(Error::Invalid("group table entry"))?,
                    parent: group(word(g, 4)),
                    grandparent: group(word(g, 8)),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let table = range(meta, tags_at.into(), u64::from(slot_count) * 16, "tag table")?;
        let slots = table
            .as_chunks::<16>()
            .0
            .iter()
            .map(|t| {
                group(word(t, 0)).filter(|_| word(t, 4) != u32::MAX).map(|group| VistaMccTag {
                    group,
                    id: TagId(word(t, 4)),
                    address: word(t, 8),
                    size: word(t, 12),
                })
            })
            .collect::<Vec<_>>();
        if header.tag_names.count != slot_count {
            return Err(Error::Invalid("tag name count is not the slot count"));
        }
        let names = string_table(&bytes, header.tag_names, MAX_SLOTS, "tag names")?;
        let strings = string_table(&bytes, header.strings, MAX_STRINGS, "string ids")?;
        Ok(Self {
            scenario: TagId(word(meta, 0xc)),
            globals: TagId(word(meta, 0x10)),
            index_word_14: word(meta, 0x14),
            bytes,
            header,
            was_compressed,
            groups,
            slots,
            names,
            strings,
        })
    }

    /// Which Vista/MCC engine the file is for.
    pub fn kind(&self) -> VistaMccKind {
        self.header.kind
    }
    /// The header's fields (of the uncompressed image).
    pub fn header(&self) -> &VistaMccHeader {
        &self.header
    }
    /// Whether the file was stored compressed.
    pub fn was_compressed(&self) -> bool {
        self.was_compressed
    }
    /// The whole uncompressed image.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// The group table.
    pub fn groups(&self) -> &[TagGroup] {
        &self.groups
    }
    /// Every index slot; `None` is an empty one.
    pub fn slots(&self) -> &[Option<VistaMccTag>] {
        &self.slots
    }
    /// The used slots.
    pub fn tags(&self) -> impl Iterator<Item = &VistaMccTag> {
        self.slots.iter().flatten()
    }
    /// The tag a datum names, salt and all.
    pub fn tag(&self, id: TagId) -> Option<&VistaMccTag> {
        self.slots.get(id.index())?.as_ref().filter(|t| t.id == id)
    }
    /// A slot's tag path.
    pub fn name(&self, slot: usize) -> Option<&str> {
        self.names.get(slot)?.as_deref()
    }
    /// A string id's text, by its index (the id's low 24 bits).
    pub fn string(&self, index: usize) -> Option<&str> {
        self.strings.get(index)?.as_deref()
    }
    /// How many string ids the map has.
    pub fn string_count(&self) -> usize {
        self.strings.len()
    }
    /// The scenario's datum.
    pub fn scenario(&self) -> TagId {
        self.scenario
    }
    /// The globals' datum.
    pub fn globals(&self) -> TagId {
        self.globals
    }
    /// The index header's uninterpreted word at `+0x14`.
    pub fn index_word_14(&self) -> u32 {
        self.index_word_14
    }
    /// Whether a tag is the shared map's: an entry with no data here, in
    /// the slots the engine keeps for the shared map.
    pub fn is_shared(&self, tag: &VistaMccTag) -> bool {
        tag.external() && tag.id.index() >= self.kind().shared_base()
    }

    /// The file offset of `size` bytes of tag memory at `address`:
    /// `meta_offset + (address - mask)`. An address below the mask is the
    /// shared map's memory and is refused.
    pub fn offset_of(&self, address: u32, size: u32) -> Result<usize> {
        let h = &self.header;
        let bounds = || Error::Bounds {
            what: "virtual address",
            offset: address.into(),
            size: size.into(),
            limit: u64::from(h.mask) + u64::from(h.meta_size),
        };
        let relative = address.checked_sub(h.mask).ok_or_else(bounds)?;
        if u64::from(relative) + u64::from(size) > u64::from(h.meta_size) {
            return Err(bounds());
        }
        Ok(h.meta_offset as usize + relative as usize)
    }
    /// The virtual address of a file offset inside the metadata.
    pub fn address_of(&self, offset: usize) -> Option<u32> {
        let h = &self.header;
        let relative = u32::try_from(offset).ok()?.checked_sub(h.meta_offset)?;
        (relative < h.meta_size).then(|| h.mask.wrapping_add(relative))
    }
    /// `size` bytes of tag memory at `address`.
    pub fn memory(&self, address: u32, size: u32) -> Result<&[u8]> {
        let at = self.offset_of(address, size)?;
        Ok(&self.bytes[at..at + size as usize])
    }
    /// A tag's root bytes; `None` for a tag kept in another map.
    pub fn tag_bytes(&self, tag: &VistaMccTag) -> Result<Option<&[u8]>> {
        if tag.external() {
            return Ok(None);
        }
        self.memory(tag.address, tag.size).map(Some)
    }
    /// A file range outside the metadata (raw resources, locale tables).
    pub fn file_range(&self, offset: u32, size: u32) -> Result<&[u8]> {
        range(&self.bytes, offset.into(), size.into(), "file range")
    }

    /// The XOR checksum of the image after its header.
    pub fn computed_checksum(&self) -> u32 {
        vista_mcc_xor(&self.bytes[self.kind().fields().size..])
    }
    /// Reject a file whose recorded checksum is not its bytes'.
    pub fn validate_checksum(&self) -> Result<()> {
        if self.computed_checksum() != self.header.checksum {
            return Err(Error::Invalid("XOR checksum mismatch"));
        }
        Ok(())
    }
    /// The image as a file: itself, or compressed again for MCC.
    pub fn to_file(&self, compressed: bool) -> Result<Cow<'_, [u8]>> {
        match (compressed, self.kind()) {
            (false, _) => Ok(Cow::Borrowed(&self.bytes)),
            (true, VistaMccKind::Mcc) => compress::compress(&self.bytes).map(Cow::Owned),
            (true, VistaMccKind::Vista) => Err(Error::Unsupported("Halo 2 Vista maps are not compressed".into())),
        }
    }
}
