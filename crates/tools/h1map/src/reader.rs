//! Inflating a map and reading its index.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use crate::format::*;
use crate::resource::{ResourceKind, ResourceMaps};
use crate::{Error, Result, Space};

/// Longest tag name read before giving up on finding its NUL.
const MAX_NAME: usize = 0x200;

/// A Halo 1 cache file (Xbox, or Custom Edition), its header and its tag
/// index. The whole file is in memory (an Xbox map decompressed).
///
/// A Custom Edition map keeps bitmap pixels, sound samples and some whole
/// tags in the shared resource maps; [`H1Map::open`] and
/// [`H1Map::with_resources`] say where those are, and the readers here
/// (`tag_data`, [`H1Map::image_pixels`], [`H1Map::resource_bytes`]) go to
/// them, so a caller reads both builds the same way.
#[derive(Debug, Clone)]
pub struct H1Map {
    data: Vec<u8>,
    header: Header,
    version: Version,
    index: IndexHeader,
    base: u32,
    tags: Vec<Tag>,
    resources: ResourceMaps,
    bump_palette: Option<crate::BumpPalette>,
}

/// Bytes of a `snd!` header: the part of a Custom Edition sound resource
/// before its pitch ranges.
pub const SND_HEADER_LEN: usize = 0xa4;

/// Parses and checks the uncompressed `0x800`-byte header.
pub fn parse_header(h: &[u8]) -> Result<Header> {
    if h.len() < HEADER_LEN {
        return Err(Error::Invalid(format!(
            "header is {:#x} bytes, want {HEADER_LEN:#x}",
            h.len()
        )));
    }
    let u = |at| u32_at(h, at).unwrap();
    if u(0) != HEAD || u(FOOT_OFFSET) != FOOT {
        return Err(Error::Invalid(
            "no head/foot FourCCs: not a cache file".into(),
        ));
    }
    let version = u(4);
    if Version::from_raw(version).is_none() {
        return Err(Error::Unsupported(format!(
            "cache version {version}; this reader reads Halo 1 Xbox maps (version {VERSION}) \
             and Custom Edition maps (version {CE_VERSION})"
        )));
    }
    let header = Header {
        version,
        file_length: u(0x08),
        field_0c: u(0x0c),
        index_offset: u(0x10),
        metadata_size: u(0x14),
        name: fixed_str(&h[0x20..0x40]),
        build: fixed_str(&h[0x40..0x60]),
        cache_type: CacheType::from_raw(u16_at(h, 0x60).unwrap()),
        checksum: u(0x64),
    };
    if header.file_length < HEADER_LEN as u32 || header.file_length > MAX_FILE_LEN {
        return Err(Error::Invalid(format!(
            "decompressed length {:#x} is out of range",
            header.file_length
        )));
    }
    let end = header.index_offset as u64 + header.metadata_size as u64;
    if (header.index_offset as usize) < HEADER_LEN || end > header.file_length as u64 {
        return Err(Error::Bounds {
            what: "tag data",
            offset: header.index_offset as u64,
            size: header.metadata_size as u64,
            limit: header.file_length as u64,
        });
    }
    Ok(header)
}

impl H1Map {
    /// Opens a map file. A Custom Edition map's resource maps are looked for
    /// in the same directory; use [`H1Map::open_ce`] to name another.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let dir = path.parent().unwrap_or(Path::new("."));
        Self::open_ce(path, dir)
    }

    /// Opens a map file; a Custom Edition map's `bitmaps.map`, `sounds.map`
    /// and `loc.map` are read from `resource_dir` when something needs them.
    /// An Xbox map has no resource maps and ignores `resource_dir`.
    pub fn open_ce(path: impl AsRef<Path>, resource_dir: impl AsRef<Path>) -> Result<Self> {
        let file = std::fs::read(path)?;
        Ok(Self::from_bytes(&file)?.with_resources(ResourceMaps::dir(resource_dir)))
    }

    /// This map with these resource maps (Custom Edition only; an Xbox map
    /// never looks in them).
    pub fn with_resources(mut self, resources: ResourceMaps) -> Self {
        self.resources = resources;
        self
    }

    /// Which build wrote this map.
    pub fn version(&self) -> Version {
        self.version
    }

    /// The resource maps a Custom Edition map reads (none for Xbox).
    pub fn resources(&self) -> &ResourceMaps {
        &self.resources
    }

    /// This map with the palette its P8 bump maps' indices stand for (an
    /// Xbox map's, read from its disc's `default.xbe`:
    /// `crate::disc::Disc::bump_palette`).
    pub fn with_bump_palette(mut self, palette: Option<crate::BumpPalette>) -> Self {
        self.bump_palette = palette;
        self
    }

    /// The P8 bump palette, when the map was opened with one.
    pub fn bump_palette(&self) -> Option<&crate::BumpPalette> {
        self.bump_palette.as_ref()
    }

    /// Reads a compressed map as stored on the disc: the header, then the
    /// zlib stream, which must inflate to exactly the header's decompressed
    /// length less the header. Bytes after the stream are ignored. A Custom
    /// Edition map is not compressed and is read as it is.
    pub fn from_reader(mut r: impl Read) -> Result<Self> {
        let mut file = Vec::new();
        r.read_to_end(&mut file)?;
        Self::from_bytes(&file)
    }

    /// [`Self::from_reader`] of a map file already in memory.
    ///
    /// The stream is inflated in one pass straight into the map's buffer
    /// (no window to copy out of, no buffer grown as it goes), by zlib-rs.
    pub fn from_bytes(file: &[u8]) -> Result<Self> {
        let Some((head, stream)) = file.split_at_checked(HEADER_LEN) else {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        };
        let header = parse_header(head)?;
        if header.version == CE_VERSION {
            let end = file.len().min(header.file_length as usize);
            return Self::from_decompressed(file[..end].to_vec());
        }
        let want = (header.file_length as usize).saturating_sub(HEADER_LEN);
        // One byte over the length tells "too long" from "exactly right".
        let mut data = vec![0u8; HEADER_LEN + want + 1];
        data[..HEADER_LEN].copy_from_slice(head);
        let (out, code) = zlib_rs::decompress_slice(
            &mut data[HEADER_LEN..],
            stream,
            zlib_rs::InflateConfig::default(),
        );
        let got = out.len();
        match code {
            // `BufError` with the buffer full: the stream goes on past
            // the length.
            zlib_rs::ReturnCode::Ok | zlib_rs::ReturnCode::BufError => {}
            e => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("corrupt or short zlib stream: {e:?}"),
                )
                .into());
            }
        }
        if got != want {
            return Err(Error::Invalid(format!(
                "zlib stream inflates to {got:#x} bytes; the header says {want:#x} ({:#x} with the header)",
                header.file_length
            )));
        }
        data.truncate(HEADER_LEN + want);
        Self::parse(data, header)
    }

    /// Reads an already decompressed map (or a Custom Edition map, which
    /// never is compressed): the header followed by the body, `file_length`
    /// bytes in all.
    pub fn from_decompressed(data: Vec<u8>) -> Result<Self> {
        let header = parse_header(&data)?;
        if data.len() != header.file_length as usize {
            return Err(Error::Invalid(format!(
                "{:#x} bytes; the header says {:#x}",
                data.len(),
                header.file_length
            )));
        }
        Self::parse(data, header)
    }

    fn parse(data: Vec<u8>, header: Header) -> Result<Self> {
        let version = Version::from_raw(header.version).expect("checked by parse_header");
        let index = parse_index(&data, header.index_offset as usize)?;
        // The tag array follows the index header, so the index header's
        // address (the metadata base) is the array's address less its length.
        let base = index.tag_array_address.wrapping_sub(index.len);
        let mut map = Self {
            data,
            header,
            version,
            index,
            base,
            tags: Vec::new(),
            resources: ResourceMaps::none(),
            bump_palette: None,
        };
        if map.index.tag_count > MAX_TAGS {
            return Err(Error::Invalid(format!("{} tags", map.index.tag_count)));
        }
        let count = map.index.tag_count as usize;
        let array = map
            .read(map.index.tag_array_address, count * TAG_ENTRY_LEN)?
            .to_vec();
        let mut tags = Vec::with_capacity(count);
        for (i, e) in array.as_chunks::<TAG_ENTRY_LEN>().0.iter().enumerate() {
            let u = |at| u32_at(e.as_slice(), at).unwrap();
            let id = TagId(u(0x0c));
            if id.index() as usize != i {
                return Err(Error::Invalid(format!(
                    "tag {i} has ID {id}, whose index is {}",
                    id.index()
                )));
            }
            let name_address = u(0x10);
            let group = Group(u(0x00));
            let external = u(0x18) != 0;
            // Custom Edition: bitm and the text tags are wholly in a resource
            // map, `data_address` being the index; a snd! keeps its header here.
            let resource = (version == Version::CustomEdition
                && external
                && group != Group::SOUND
                && ResourceKind::of_group(group).is_some())
            .then(|| u(0x14));
            tags.push(Tag {
                group,
                parent: Group(u(0x04)),
                grandparent: Group(u(0x08)),
                id,
                name_address,
                name: map.read_cstr(name_address)?,
                data_address: u(0x14),
                external,
                resource,
                data: None,
            });
        }
        map.set_ranges(&mut tags);
        map.tags = tags;
        map.tag(map.index.scenario)
            .map_err(|_| Error::Invalid(format!("scenario {} is not a tag", map.index.scenario)))?;
        Ok(map)
    }

    /// Each local tag's data runs to the next tag's data, or the end of the
    /// tag data region.
    fn set_ranges(&self, tags: &mut [Tag]) {
        let mut starts: Vec<usize> = tags
            .iter()
            .filter(|t| self.has_local_data(t))
            .filter_map(|t| self.offset(t.data_address, 0).ok())
            .collect();
        starts.sort_unstable();
        starts.dedup();
        let end = self.metadata_end();
        for t in tags.iter_mut().filter(|t| self.has_local_data(t)) {
            let Ok(start) = self.offset(t.data_address, 0) else {
                continue;
            };
            if start >= end {
                continue;
            }
            let next = starts.partition_point(|&s| s <= start);
            t.data = Some(start..starts.get(next).copied().unwrap_or(end));
        }
    }

    /// The file header.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The tag index header.
    pub fn index(&self) -> &IndexHeader {
        &self.index
    }

    /// The address of the tag index header, derived from this file. Retail
    /// Xbox maps use [`XBOX_METADATA_BASE`].
    pub fn metadata_base(&self) -> u32 {
        self.base
    }

    /// The whole decompressed file, header included.
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    /// Every tag, in tag array order.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// The tag with this ID; the salt must match too.
    pub fn tag(&self, id: TagId) -> Result<&Tag> {
        self.tags
            .get(id.index() as usize)
            .filter(|t| t.id == id)
            .ok_or(Error::TagNotFound)
    }

    /// The tag with this group and name (case-insensitive, as the engine).
    pub fn find(&self, group: Group, name: &str) -> Option<&Tag> {
        self.tags
            .iter()
            .find(|t| t.group == group && t.name.eq_ignore_ascii_case(name))
    }

    /// The scenario tag the index header names.
    pub fn scenario(&self) -> &Tag {
        self.tag(self.index.scenario).expect("checked when opened")
    }

    /// Tag counts by group, sorted by group name.
    pub fn group_counts(&self) -> Vec<(Group, usize)> {
        let mut counts: BTreeMap<String, (Group, usize)> = BTreeMap::new();
        for t in &self.tags {
            counts.entry(t.group.to_string()).or_insert((t.group, 0)).1 += 1;
        }
        counts.into_values().collect()
    }

    /// Whether the tag's data address is in this file's tag data: not an
    /// Xbox external tag, and not a Custom Edition tag held by a resource map.
    fn has_local_data(&self, t: &Tag) -> bool {
        match self.version {
            Version::Xbox => !t.external,
            Version::CustomEdition => t.resource.is_none(),
        }
    }

    /// A tag's bytes: [`Tag::data`], or for a Custom Edition tag in a
    /// resource map ([`Tag::resource`]) that resource's bytes, whose block
    /// addresses are offsets into them (see [`H1Map::tag_view`]).
    pub fn tag_data(&self, tag: &Tag) -> Result<&[u8]> {
        if let Some(index) = tag.resource {
            return self.resource_data(tag.group, index);
        }
        let r = tag.data.clone().ok_or(Error::NoTagData)?;
        Ok(&self.data[r])
    }

    /// The bytes and addresses to read `tag`'s own structure with: the tag
    /// data space and the tag's address in it, or for a tag in a resource map
    /// the resource's bytes at address 0, where its blocks' addresses are
    /// offsets from the start of the resource.
    pub fn tag_view(&self, tag: &Tag) -> Result<(Space<'_>, u32)> {
        match tag.resource {
            Some(index) => Ok((Space::new(self.resource_data(tag.group, index)?, 0), 0)),
            None => {
                self.tag_data(tag)?;
                Ok((self.metadata(), tag.data_address))
            }
        }
    }

    fn resource_data(&self, group: Group, index: u32) -> Result<&[u8]> {
        let kind = ResourceKind::of_group(group)
            .ok_or_else(|| Error::Invalid(format!("a {group} tag is not in a resource map")))?;
        self.resources.get(kind)?.data(index)
    }

    /// `size` bytes at `offset` in a resource map: where a Custom Edition
    /// image's pixels or permutation's samples are when their data
    /// reference is flagged external.
    pub fn resource_bytes(&self, kind: ResourceKind, offset: u32, size: u32) -> Result<&[u8]> {
        self.resources.get(kind)?.range(offset, size)
    }

    /// Where a `snd!` tag's pitch ranges and permutations are. On Custom
    /// Edition that is the resource named like the tag in `sounds.map`,
    /// after its `0xa4`-byte copy of the header, as a space at address 0
    /// (the tag's own header holds address 0 for its first block). `None` on
    /// Xbox, where they are in the tag data.
    pub fn sound_blocks(&self, tag: &Tag) -> Result<Option<Space<'_>>> {
        if self.version != Version::CustomEdition || !tag.external {
            return Ok(None);
        }
        let sounds = self.resources.get(ResourceKind::Sounds)?;
        let index = sounds.find(&tag.name).ok_or_else(|| {
            Error::Invalid(format!("sounds.map has no resource for {}", tag.name))
        })?;
        let blob = sounds.data(index)?;
        let rest = blob.get(SND_HEADER_LEN..).ok_or(Error::Bounds {
            what: "sound resource",
            offset: SND_HEADER_LEN as u64,
            size: 0,
            limit: blob.len() as u64,
        })?;
        Ok(Some(Space::new(rest, 0)))
    }

    /// `len` bytes at a tag data address.
    pub fn read(&self, address: u32, len: usize) -> Result<&[u8]> {
        let at = self.offset(address, len)?;
        Ok(&self.data[at..at + len])
    }

    /// Custom Edition's model data: `(vertices, indices)`, each part's
    /// vertices at its offset in the first and its strip at its offset in
    /// the second. `None` for an Xbox map (its model data is in tag
    /// memory) or when the header's ranges do not fit the file.
    pub fn pc_model_data(&self) -> Option<(&[u8], &[u8])> {
        let (at, vertices, total) = self.index.pc_model_data()?;
        let (at, vertices, total) = (at as usize, vertices as usize, total as usize);
        let all = self.data.get(at..at.checked_add(total)?)?;
        all.split_at_checked(vertices)
    }

    /// The bytes of a tag block's elements, `elem_len` bytes each. An empty
    /// block is an empty slice whatever its address.
    pub fn block(&self, block: Block, elem_len: usize) -> Result<&[u8]> {
        if block.count == 0 {
            return Ok(&[]);
        }
        let len = (block.count as usize)
            .checked_mul(elem_len)
            .filter(|&n| n <= self.data.len())
            .ok_or(Error::Bounds {
                what: "tag block",
                offset: block.address as u64,
                size: u64::MAX,
                limit: self.data.len() as u64,
            })?;
        self.read(block.address, len)
    }

    /// A NUL-terminated string at a tag data address.
    pub fn read_cstr(&self, address: u32) -> Result<String> {
        let at = self.offset(address, 1)?;
        let window = &self.data[at..self.metadata_end().min(at + MAX_NAME)];
        let len = window
            .iter()
            .position(|&c| c == 0)
            .ok_or(Error::Invalid(format!(
                "no NUL within {MAX_NAME:#x} bytes of the string at {address:#x}"
            )))?;
        Ok(String::from_utf8_lossy(&window[..len]).into_owned())
    }

    /// The scenario's structure BSPs: where each one's region of the file
    /// is, and its `sbsp` tag.
    pub fn structure_bsps(&self) -> Result<Vec<BspRef>> {
        let scnr = self.scenario();
        if scnr.group != Group::SCENARIO {
            return Err(Error::Invalid(format!(
                "the scenario tag is a {}",
                scnr.group
            )));
        }
        let bytes = self.tag_data(scnr)?;
        let block = Block::read(bytes, SCNR_STRUCTURE_BSPS).ok_or(Error::Bounds {
            what: "scenario structure BSP block",
            offset: SCNR_STRUCTURE_BSPS as u64,
            size: BLOCK_LEN as u64,
            limit: bytes.len() as u64,
        })?;
        let elems = self.block(block, SCNR_BSP_LEN)?;
        let mut out = Vec::with_capacity(block.count as usize);
        for e in elems.as_chunks::<SCNR_BSP_LEN>().0 {
            let u = |at| u32_at(e.as_slice(), at).unwrap();
            let tag = TagRef::read(e.as_slice(), 0x10).unwrap();
            let target = self.tag(tag.id)?;
            if target.group != Group::STRUCTURE_BSP {
                return Err(Error::Invalid(format!(
                    "structure BSP reference names a {} tag",
                    target.group
                )));
            }
            let bsp = BspRef {
                file_offset: u(0x00),
                size: u(0x04),
                address: u(0x08),
                tag,
                name: target.name.clone(),
            };
            self.bsp_bytes(&bsp)?;
            out.push(bsp);
        }
        Ok(out)
    }

    /// A structure BSP's region of the decompressed file.
    pub fn bsp_bytes(&self, bsp: &BspRef) -> Result<&[u8]> {
        let (at, len) = (bsp.file_offset as usize, bsp.size as usize);
        self.data
            .get(at..at.saturating_add(len))
            .ok_or(Error::Bounds {
                what: "structure BSP",
                offset: at as u64,
                size: len as u64,
                limit: self.data.len() as u64,
            })
    }

    /// The tag data as the engine loads it: the index header at
    /// [`H1Map::metadata_base`].
    pub fn metadata(&self) -> crate::Space<'_> {
        let start = self.header.index_offset as usize;
        crate::Space::new(&self.data[start..self.metadata_end()], self.base)
    }

    fn metadata_end(&self) -> usize {
        (self.header.index_offset + self.header.metadata_size) as usize
    }

    /// File offset of `len` bytes at a tag data address.
    fn offset(&self, address: u32, len: usize) -> Result<usize> {
        let size = self.header.metadata_size as u64;
        let rel = address.wrapping_sub(self.base) as u64;
        if address < self.base || rel + len as u64 > size {
            return Err(Error::Bounds {
                what: "tag data address",
                offset: address as u64,
                size: len as u64,
                limit: self.base as u64 + size,
            });
        }
        Ok(self.header.index_offset as usize + rel as usize)
    }
}

/// The tag index header at `at`: four fields, the model data fields, then
/// `tags` (at `0x20` on Xbox; `0x24` on PC).
fn parse_index(data: &[u8], at: usize) -> Result<IndexHeader> {
    let u = |off: usize| {
        u32_at(data, at + off).ok_or(Error::Bounds {
            what: "tag index header",
            offset: (at + off) as u64,
            size: 4,
            limit: data.len() as u64,
        })
    };
    let tags_at = [0x20, 0x24]
        .into_iter()
        .find(|&o| u(o).is_ok_and(|v| v == TAGS))
        .ok_or_else(|| Error::Invalid("no 'tags' FourCC closing the tag index header".into()))?;
    Ok(IndexHeader {
        tag_array_address: u(0x00)?,
        scenario: TagId(u(0x04)?),
        checksum: u(0x08)?,
        tag_count: u(0x0c)?,
        model_fields: (0x10..tags_at).step_by(4).map(&u).collect::<Result<_>>()?,
        len: tags_at as u32 + 4,
    })
}
