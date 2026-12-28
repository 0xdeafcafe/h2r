//! [`H3Map`]: header, tag index, tag names and tag bytes.

use std::fmt;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use crate::header::{HEADER_LEN, Header, NameTable, SectionKind};
use crate::resource::{Play, Zone};
use crate::{Error, Result};

/// The largest block this reader will allocate for one read: far above any
/// page or tag, so a corrupt count cannot ask for gigabytes.
const MAX_READ: u64 = 1 << 30;

/// A four-character code, such as a tag group's.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FourCc(pub u32);

impl FourCc {
    /// The code for a four-byte string (`"zone"`), or `None` if it is not four
    /// ASCII bytes.
    pub fn new(s: &str) -> Option<Self> {
        let b: [u8; 4] = s.as_bytes().try_into().ok()?;
        Some(Self(u32::from_be_bytes(b)))
    }

    /// Whether this is the all-ones "none" code.
    pub fn is_none(self) -> bool {
        self.0 == u32::MAX
    }
}

impl fmt::Display for FourCc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_none() {
            return f.write_str("none");
        }
        for b in self.0.to_be_bytes() {
            f.write_str(&(if b.is_ascii_graphic() || b == b' ' { b as char } else { '?' }).to_string())?;
        }
        Ok(())
    }
}

impl fmt::Debug for FourCc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "'{self}'")
    }
}

/// A tag group in the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    /// The group's code.
    pub code: FourCc,
    /// Its parent group, or none.
    pub parent: FourCc,
    /// Its grandparent group, or none.
    pub grandparent: FourCc,
    /// The group name's string id (not decoded).
    pub name_id: u32,
}

/// A tag's index entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagEntry {
    /// Index into the group table; negative for an unused slot.
    pub group: i16,
    /// The tag's salt.
    pub salt: u16,
    /// Address of the tag's data in tag space; zero if it has none here.
    pub vaddr: u32,
}

/// A tag datum: the salt in the high half, the index in the low half.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagId(pub u32);

impl TagId {
    /// The datum for a tag index and salt.
    pub fn new(index: u16, salt: u16) -> Self {
        Self(((salt as u32) << 16) | index as u32)
    }

    /// Index into the tag table.
    pub fn index(self) -> usize {
        (self.0 & 0xffff) as usize
    }

    /// The salt.
    pub fn salt(self) -> u16 {
        (self.0 >> 16) as u16
    }

    /// Whether this is the all-ones null datum.
    pub fn is_none(self) -> bool {
        self.0 == u32::MAX
    }
}

impl fmt::Debug for TagId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TagId({:#010x})", self.0)
    }
}

/// An open Halo 3 map.
pub struct H3Map<R> {
    reader: R,
    len: u64,
    header: Header,
    groups: Vec<Group>,
    tags: Vec<TagEntry>,
    names: Vec<Option<String>>,
    /// The string-id table, by global index.
    strings: Vec<Option<String>>,
    /// Sorted, deduplicated tag addresses, to bound a tag's extent.
    addrs: Vec<u32>,
    /// The `zone` and `play` tags, once asked for: every texture, model and
    /// sound is found through these two.
    pub(crate) zone: Option<Arc<Zone>>,
    pub(crate) play: Option<Arc<Play>>,
}

impl<R: Read + Seek> H3Map<R> {
    /// Opens a map: parses the header and, if it has tags, the tag index and
    /// the name table. `shared.map` and `campaign.map` have no tags and open
    /// with empty tables.
    pub fn open(mut reader: R) -> Result<Self> {
        let len = reader.seek(SeekFrom::End(0))?;
        let mut hb = vec![0u8; HEADER_LEN];
        reader.seek(SeekFrom::Start(0))?;
        reader.read_exact(&mut hb).map_err(|_| Error::Invalid("file shorter than the header".into()))?;
        let header = Header::parse(&hb)?;
        if header.file_size as u64 != len {
            return Err(Error::Invalid(format!(
                "header says {:#x} bytes, file has {len:#x}",
                header.file_size
            )));
        }
        let mut map = Self {
            reader,
            len,
            header,
            groups: Vec::new(),
            tags: Vec::new(),
            names: Vec::new(),
            strings: Vec::new(),
            addrs: Vec::new(),
            zone: None,
            play: None,
        };
        if map.header.index_vaddr != 0 {
            map.read_index()?;
            map.read_names()?;
        }
        Ok(map)
    }

    fn read_index(&mut self) -> Result<()> {
        let at = self.header.index_vaddr;
        let ih = self.read_tag_addr(at, 24)?;
        let u = |i: usize| u32::from_be_bytes(ih[i * 4..i * 4 + 4].try_into().unwrap());
        let (ng, gp, nt, tp) = (u(0) as u64, u(1), u(2) as u64, u(3));
        let gb = self.read_tag_addr(gp, ng.checked_mul(16).filter(|&n| n <= MAX_READ).ok_or_else(|| Error::Invalid("group count".into()))? as usize)?;
        self.groups = gb
            .chunks_exact(16)
            .map(|c| {
                let w = |i: usize| FourCc(u32::from_be_bytes(c[i..i + 4].try_into().unwrap()));
                Group { code: w(0), parent: w(4), grandparent: w(8), name_id: u32::from_be_bytes(c[12..16].try_into().unwrap()) }
            })
            .collect();
        let tb = self.read_tag_addr(tp, nt.checked_mul(8).filter(|&n| n <= MAX_READ).ok_or_else(|| Error::Invalid("tag count".into()))? as usize)?;
        self.tags = tb
            .chunks_exact(8)
            .map(|c| TagEntry {
                group: i16::from_be_bytes([c[0], c[1]]),
                salt: u16::from_be_bytes([c[2], c[3]]),
                vaddr: u32::from_be_bytes(c[4..8].try_into().unwrap()),
            })
            .collect();
        if let Some(t) = self.tags.iter().find(|t| t.group >= 0 && t.group as usize >= self.groups.len()) {
            return Err(Error::Invalid(format!("tag names group {} of {}", t.group, self.groups.len())));
        }
        let mut addrs: Vec<u32> = self.tags.iter().map(|t| t.vaddr).filter(|&a| a != 0).collect();
        addrs.sort_unstable();
        addrs.dedup();
        self.addrs = addrs;
        Ok(())
    }

    fn read_names(&mut self) -> Result<()> {
        self.names = self.read_table(self.header.names, "name table")?;
        self.strings = self.read_table(self.header.string_ids, "string-id table")?;
        Ok(())
    }

    /// A table of NUL-terminated strings in the debug section: `count` `i32`
    /// offsets into a blob.
    fn read_table(&mut self, n: NameTable, what: &str) -> Result<Vec<Option<String>>> {
        if n.count == 0 {
            return Ok(Vec::new());
        }
        let debug = *self.header.section(SectionKind::Debug);
        let bad = |why: &str| Error::Invalid(format!("{what}: {why}"));
        let io = debug.file_offset(n.index).ok_or_else(|| bad("index outside the debug section"))?;
        let dat = debug.file_offset(n.data).ok_or_else(|| bad("data outside the debug section"))?;
        if n.count as u64 * 4 > MAX_READ || n.data_size as u64 > MAX_READ {
            return Err(bad("too large"));
        }
        let index = self.read_file(io, n.count as usize * 4, "string index")?;
        let blob = self.read_file(dat, n.data_size as usize, "string data")?;
        Ok(index
            .chunks_exact(4)
            .map(|c| {
                let off = i32::from_be_bytes(c.try_into().unwrap());
                let s = blob.get(usize::try_from(off).ok()?..)?;
                let end = s.iter().position(|&b| b == 0)?;
                Some(String::from_utf8_lossy(&s[..end]).into_owned())
            })
            .collect())
    }

    /// The text of a string id: its set (bits 16..24) and index in the set
    /// (bits 0..16) give a global index into the string-id table. `None` for
    /// an id outside the table. See [`string_index`].
    pub fn string_id(&self, id: u32) -> Option<&str> {
        self.strings.get(string_index(id)? as usize)?.as_deref()
    }

    /// The header.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The file's length in bytes.
    pub fn file_len(&self) -> u64 {
        self.len
    }

    /// The tag groups.
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// The tag table, indexed by [`TagId::index`].
    pub fn tags(&self) -> &[TagEntry] {
        &self.tags
    }

    /// The datum of the tag at `index`.
    pub fn tag_id(&self, index: usize) -> Option<TagId> {
        let t = self.tags.get(index)?;
        Some(TagId::new(index as u16, t.salt))
    }

    /// The tag's entry, if `id` names a tag of this map (index and salt).
    pub fn tag(&self, id: TagId) -> Result<&TagEntry> {
        self.tags.get(id.index()).filter(|t| t.salt == id.salt() && t.group >= 0).ok_or(Error::TagNotFound)
    }

    /// The tag's group code.
    pub fn tag_group(&self, id: TagId) -> Result<FourCc> {
        let t = self.tag(id)?;
        Ok(self.groups[t.group as usize].code)
    }

    /// The tag's name (its path without extension), from the file-name table.
    pub fn tag_name(&self, id: TagId) -> Option<&str> {
        self.tag(id).ok()?;
        self.names.get(id.index())?.as_deref()
    }

    /// Every tag of a group, in index order.
    pub fn tags_of_group(&self, code: FourCc) -> Vec<TagId> {
        (0..self.tags.len())
            .filter_map(|i| self.tag_id(i))
            .filter(|&id| self.tag_group(id).is_ok_and(|g| g == code))
            .collect()
    }

    /// The tag with this name and group.
    pub fn find_tag(&self, name: &str, code: FourCc) -> Option<TagId> {
        self.tags_of_group(code).into_iter().find(|&id| self.tag_name(id) == Some(name))
    }

    /// The only tag of a singleton group such as `zone` or `play`.
    pub fn singleton(&self, code: FourCc) -> Result<TagId> {
        let mut it = self.tags_of_group(code).into_iter();
        match (it.next(), it.next()) {
            (Some(id), None) => Ok(id),
            _ => Err(Error::TagNotFound),
        }
    }

    /// Bytes from a tag's address up to the next tag's (or the end of the tag
    /// image). An upper bound on its size: the index does not record sizes,
    /// and padding between tags is included.
    pub fn tag_extent(&self, id: TagId) -> Result<usize> {
        let vaddr = self.tag(id)?.vaddr;
        if vaddr == 0 {
            return Err(Error::TagNotFound);
        }
        let end = match self.addrs.binary_search(&vaddr) {
            Ok(i) => self.addrs.get(i + 1).copied(),
            Err(_) => None,
        }
        .unwrap_or_else(|| self.header.meta_base.saturating_add(self.header.section(SectionKind::Tag).size));
        Ok((end - vaddr) as usize)
    }

    /// A tag's bytes, by datum: from its address to the next tag's.
    pub fn read_tag(&mut self, id: TagId) -> Result<Vec<u8>> {
        let (vaddr, len) = (self.tag(id)?.vaddr, self.tag_extent(id)?);
        self.read_tag_addr(vaddr, len)
    }

    /// `len` bytes at a tag-space address: a tag, or something a tag points
    /// to.
    pub fn read_tag_addr(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
        read_tag(&mut self.reader, self.len, &self.header, addr, len)
    }

    /// `len` bytes at `offset` into the resource section.
    pub fn read_resource(&mut self, offset: u64, len: usize) -> Result<Vec<u8>> {
        let section = *self.header.section(SectionKind::Resource);
        read_resource(&mut self.reader, self.len, section, offset, len)
    }

    /// `len` bytes at an address in the locale section (the globals'
    /// language tables name them, [`crate::locale`]).
    pub fn read_locale(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let section = *self.header.section(SectionKind::Locale);
        let bounds = || Error::Bounds { what: "locale range", offset: addr as u64, size: len as u64, limit: section.size as u64 };
        let rel = addr.checked_sub(section.vaddr).ok_or_else(bounds)? as u64;
        if rel + len as u64 > section.size as u64 {
            return Err(bounds());
        }
        self.read_file(section.file_start() + rel, len, "locale data")
    }

    /// Drop all tag tables. The header bounds lazy reads of individual
    /// model layouts and the raw resource stream.
    pub(crate) fn into_resources(self) -> Resources<R> {
        Resources { reader: self.reader, len: self.len, header: self.header }
    }

    fn read_file(&mut self, off: u64, len: usize, what: &'static str) -> Result<Vec<u8>> {
        read_file(&mut self.reader, self.len, off, len, what)
    }
}

pub(crate) struct Resources<R> {
    reader: R,
    len: u64,
    header: Header,
}

impl<R: Read + Seek> Resources<R> {
    pub(crate) fn read(&mut self, offset: u64, len: usize) -> Result<Vec<u8>> {
        read_resource(&mut self.reader, self.len, *self.header.section(SectionKind::Resource), offset, len)
    }
}

fn read_tag<R: Read + Seek>(reader: &mut R, file_len: u64, header: &Header, addr: u32, len: usize) -> Result<Vec<u8>> {
    let limit = header.meta_base as u64 + header.section(SectionKind::Tag).size as u64;
    let off = header.tag_file_offset(addr).ok_or(Error::Bounds {
        what: "tag address",
        offset: addr as u64,
        size: len as u64,
        limit,
    })?;
    if addr as u64 + len as u64 > limit {
        return Err(Error::Bounds { what: "tag range", offset: addr as u64, size: len as u64, limit });
    }
    read_file(reader, file_len, off, len, "tag data")
}

impl<R: Read + Seek> crate::tag::TagMemory for Resources<R> {
    fn read_addr(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
        read_tag(&mut self.reader, self.len, &self.header, addr, len)
    }
}

fn read_resource<R: Read + Seek>(reader: &mut R, limit: u64, section: crate::Section, offset: u64, len: usize) -> Result<Vec<u8>> {
    if offset.checked_add(len as u64).is_none_or(|e| e > section.size as u64) {
        return Err(Error::Bounds { what: "resource range", offset, size: len as u64, limit: section.size as u64 });
    }
    read_file(reader, limit, section.file_start() + offset, len, "resource data")
}

fn read_file<R: Read + Seek>(reader: &mut R, limit: u64, off: u64, len: usize, what: &'static str) -> Result<Vec<u8>> {
    if len as u64 > MAX_READ || off.checked_add(len as u64).is_none_or(|e| e > limit) {
        return Err(Error::Bounds { what, offset: off, size: len as u64, limit });
    }
    let mut buf = vec![0u8; len];
    reader.seek(SeekFrom::Start(off))?;
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

/// Where each string-id set starts in the global string table, for the
/// retail Xbox 360 build. Set 0's ids below [`SET0_SPLIT`] index the table
/// directly; set 0 continues at the end of the others.
const SET_STARTS: [u32; 9] = [0xc11, 0x4b7, 0xa7d, 0xb0f, 0xbaf, 0xb63, 0xbbf, 0xbf0, 0xc04];
/// Set 0's ids from here on are its continuation after the other sets.
const SET0_SPLIT: u32 = 0x4b7;

/// The global string-table index of a string id; `None` for a set this
/// build does not have. The set table is from Assembly's retail Halo 3
/// string-id description, checked on Guardian's names
/// (`docs/games/h3/materials.md`).
pub fn string_index(id: u32) -> Option<u32> {
    let (set, index) = ((id >> 16) & 0xff, id & 0xffff);
    match set {
        0 if index < SET0_SPLIT => Some(index),
        0 => Some(index - SET0_SPLIT + SET_STARTS[0]),
        s => SET_STARTS.get(s as usize).map(|&start| start + index),
    }
}
