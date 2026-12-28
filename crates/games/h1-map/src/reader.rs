//! Inflating a map and reading its index.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use crate::format::*;
use crate::protect::{self, Entry, Protection};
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
    /// Why there is no bump palette, when the opener said
    /// ([`H1Map::without_bump_palette`]).
    no_bump_palette: Option<String>,
    /// What was put back in a protected map.
    protection: Option<Protection>,
    /// What a conversion reads ([`crate::Reads`]).
    notes: crate::reads::Notes,
}

/// Where a tag a resource map holds was found ([`H1Map::resolve`]).
#[derive(Debug)]
pub enum Resolved<'a> {
    /// In the resource map of `kind`, by the tag's path: its bytes.
    Resource {
        /// Which resource map.
        kind: ResourceKind,
        /// The resource's bytes.
        bytes: &'a [u8],
    },
    /// A text tag, in a text donor's inline copy of the same group and path.
    Donor {
        /// The donor's label.
        label: &'a str,
        /// The donor map.
        map: &'a H1Map,
        /// Its tag.
        tag: &'a Tag,
    },
}

/// Where a map's references into resource maps resolve
/// ([`H1Map::resource_report`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ResourceReport {
    /// Each source (a resource map's path, or `<donor> (inline)`) with how
    /// many references it resolved, in first-met order.
    pub resolved: Vec<(String, usize)>,
    /// Each reference that resolves nowhere: its named error.
    pub unresolved: Vec<String>,
    /// Each `loc.map` text tag of Halo PC's shell menus (`ui\shell\...`)
    /// that resolves nowhere: its named error. No Halo 2 screen reads one, so
    /// it is not an unresolved reference ([`H1Map::is_pc_menu_text`]).
    pub menu_text: Vec<String>,
}

impl ResourceReport {
    /// One line: the counts by source, then how many did not resolve.
    pub fn line(&self) -> String {
        let mut parts: Vec<String> =
            self.resolved.iter().map(|(s, n)| format!("{n} from {s}")).collect();
        parts.push(format!("{} unresolved", self.unresolved.len()));
        if !self.menu_text.is_empty() {
            parts.push(format!("{} PC menu text", self.menu_text.len()));
        }
        format!("resource references: {}", parts.join(", "))
    }
}

/// Whether a text tag's name is under Halo PC's shell menus (`ui\shell\`).
pub fn is_pc_menu_name(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("ui\\shell\\")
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
    if version == PC_RETAIL_VERSION {
        return Err(Error::Unsupported(format!(
            "cache version {version} is a retail Halo PC (2004) map; this reader reads the \
             Custom Edition build of the PC maps (version {CE_VERSION}) and Halo 1 Xbox maps \
             (version {VERSION})"
        )));
    }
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
        let file = hostfs::read(path)?;
        Ok(Self::from_bytes(&file)?.with_resources(ResourceMaps::dir(resource_dir)))
    }

    /// This map with these resource maps (Custom Edition only; an Xbox map
    /// never looks in them).
    pub fn with_resources(mut self, resources: ResourceMaps) -> Self {
        self.resources = resources;
        self
    }

    /// The resource maps this map's tags live in, with how many tags each
    /// holds: a Custom Edition tag held wholly by a resource map
    /// ([`Tag::resource`]: `bitm`, `font`, `ustr`, `hmt `), and an external
    /// `snd!`, whose pitch ranges and samples are in `sounds.map`. Kinds no
    /// tag uses are left out; an Xbox map uses none.
    pub fn resource_tags(&self) -> Vec<(ResourceKind, usize)> {
        if self.version != Version::CustomEdition {
            return Vec::new();
        }
        ResourceKind::ALL
            .into_iter()
            .map(|kind| {
                let n = self
                    .tags
                    .iter()
                    .filter(|t| {
                        ResourceKind::of_group(t.group) == Some(kind)
                            && (t.resource.is_some() || (t.group == Group::SOUND && t.external))
                    })
                    .count();
                (kind, n)
            })
            .filter(|&(_, n)| n > 0)
            .collect()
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
        self.no_bump_palette = None;
        self
    }

    /// This map with no bump palette, for the reason `why` (a P8 bump
    /// image's conversion fails with it).
    pub fn without_bump_palette(mut self, why: impl Into<String>) -> Self {
        self.bump_palette = None;
        self.no_bump_palette = Some(why.into());
        self
    }

    /// Why the map has no bump palette, when its opener said.
    pub fn no_bump_palette(&self) -> Option<&str> {
        self.no_bump_palette.as_deref()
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
            no_bump_palette: None,
            protection: None,
            notes: Default::default(),
        };
        if map.index.tag_count > MAX_TAGS {
            return Err(Error::Invalid(format!("{} tags", map.index.tag_count)));
        }
        let count = map.index.tag_count as usize;
        let array = map
            .read(map.index.tag_array_address, count * TAG_ENTRY_LEN)?
            .to_vec();
        let mut entries = Vec::with_capacity(count);
        let mut raw = Vec::with_capacity(count);
        for (i, e) in array.as_chunks::<TAG_ENTRY_LEN>().0.iter().enumerate() {
            let u = |at| u32_at(e.as_slice(), at).unwrap();
            let id = TagId(u(0x0c));
            if id.index() as usize != i {
                return Err(Error::Invalid(format!(
                    "tag {i} has ID {id}, whose index is {}",
                    id.index()
                )));
            }
            entries.push(Entry {
                group: Group(u(0x00)),
                parent: Group(u(0x04)),
                grandparent: Group(u(0x08)),
                id,
                data_address: u(0x14),
            });
            raw.push((u(0x10), u(0x18) != 0));
        }
        let scenario = map.index.scenario;
        if entries.get(scenario.index() as usize).is_none_or(|e| e.id != scenario) {
            return Err(Error::Invalid(format!("scenario {scenario} is not a tag")));
        }
        // A map with a tag whose group is no Halo 1 group is protected:
        // groups and names are put back (`protect`). Any other map is read
        // as it is, and a name it cannot read is an error.
        let protected = entries.iter().any(|e| !protect::is_group(e.group));
        let groups: Vec<(Group, Group, Group)> = if protected {
            let (groups, regrouped, unknown) =
                protect::regroup(&map, &entries, scenario.index() as usize)?;
            map.protection = Some(Protection {
                regrouped,
                unknown,
                renamed: Vec::new(),
            });
            groups
        } else {
            entries.iter().map(|e| (e.group, e.parent, e.grandparent)).collect()
        };
        let mut uses: BTreeMap<u32, usize> = BTreeMap::new();
        for &(name_address, _) in &raw {
            *uses.entry(name_address).or_default() += 1;
        }
        let mut tags = Vec::with_capacity(count);
        for (e, (&(group, parent, grandparent), &(name_address, external))) in
            entries.iter().zip(groups.iter().zip(&raw))
        {
            let name = if protected {
                // Stripped: shared with another tag, unreadable (past the
                // tag data, no NUL) or empty.
                let read = (uses[&name_address] == 1)
                    .then(|| map.read_cstr(name_address).ok())
                    .flatten()
                    .filter(|n| !n.is_empty());
                match read {
                    Some(n) => tag_path(&n),
                    None => {
                        let n = protect::made_up_name(&map.header.name, group, e.id.index());
                        if let Some(p) = map.protection.as_mut() {
                            p.renamed.push((e.id, n.clone()));
                        }
                        n
                    }
                }
            } else {
                tag_path(&map.read_cstr(name_address)?)
            };
            // Custom Edition: bitm and the text tags are wholly in a resource
            // map, `data_address` being the index; a snd! keeps its header here.
            let resource = (version == Version::CustomEdition
                && external
                && group != Group::SOUND
                && ResourceKind::of_group(group).is_some())
            .then_some(e.data_address);
            tags.push(Tag {
                group,
                parent,
                grandparent,
                id: e.id,
                name_address,
                name,
                data_address: e.data_address,
                external,
                resource,
                data: None,
            });
        }
        map.set_ranges(&mut tags);
        map.tags = tags;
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

    /// What the reader put back, for a protected map (a tag's stored group
    /// is no Halo 1 group: [`crate::protect`]); `None` for any other map.
    pub fn protection(&self) -> Option<&Protection> {
        self.protection.as_ref()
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
        self.notes.listed();
        &self.tags
    }

    /// [`H1Map::tags`], not noted as read.
    pub(crate) fn every_tag(&self) -> &[Tag] {
        &self.tags
    }

    /// Whether any tag is of `group` or derives from it. Not noted as read:
    /// it tells a null reference from other words, and a tag's hash has it.
    pub fn has_group(&self, group: Group) -> bool {
        self.tags.iter().any(|t| t.group == group || t.parent == group || t.grandparent == group)
    }

    pub(crate) fn notes(&self) -> &crate::reads::Notes {
        &self.notes
    }

    /// The tag with this ID; the salt must match too.
    pub fn tag(&self, id: TagId) -> Result<&Tag> {
        self.tags
            .get(id.index() as usize)
            .filter(|t| t.id == id)
            .ok_or(Error::TagNotFound)
    }

    /// The tag with this group and name (case-insensitive, as the engine;
    /// a doubled separator is one, [`tag_path`]).
    pub fn find(&self, group: Group, name: &str) -> Option<&Tag> {
        let name = tag_path(name);
        let found = self.tags.iter().find(|t| t.group == group && t.name.eq_ignore_ascii_case(&name));
        match found {
            Some(t) => self.notes.tag(t),
            None => self.notes.listed(),
        }
        found
    }

    /// Whether [`H1Map::find`] finds one, not noted as read: for a name made
    /// from a tag's own, whose hash already stands for it.
    pub fn holds(&self, group: Group, name: &str) -> bool {
        let name = tag_path(name);
        self.tags.iter().any(|t| t.group == group && t.name.eq_ignore_ascii_case(&name))
    }

    /// The scenario tag the index header names.
    pub fn scenario(&self) -> &Tag {
        self.notes.listed();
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
        self.notes.tag(tag);
        self.tag_bytes(tag)
    }

    /// [`H1Map::tag_data`], not noted as read.
    pub(crate) fn tag_bytes(&self, tag: &Tag) -> Result<&[u8]> {
        if tag.resource.is_some() {
            return match self.resolve(tag)? {
                Resolved::Resource { bytes, .. } => Ok(bytes),
                Resolved::Donor { map, tag, .. } => map.tag_data(tag),
            };
        }
        let r = tag.data.clone().ok_or(Error::NoTagData)?;
        Ok(&self.data[r])
    }

    /// The bytes and addresses to read `tag`'s own structure with: the tag
    /// data space and the tag's address in it, or for a tag in a resource map
    /// the resource's bytes at address 0, where its blocks' addresses are
    /// offsets from the start of the resource (or, for a text tag a
    /// [`crate::resource::TextDonor`] holds, the donor's tag data space).
    pub fn tag_view(&self, tag: &Tag) -> Result<(Space<'_>, u32)> {
        if tag.resource.is_none() {
            self.tag_data(tag)?;
            return Ok((self.metadata(), tag.data_address));
        }
        match self.resolve(tag)? {
            Resolved::Resource { bytes, .. } => Ok((Space::new(bytes, 0), 0)),
            Resolved::Donor { map, tag, .. } => map.tag_view(tag),
        }
    }

    /// Where a tag a resource map holds ([`Tag::resource`]) is, found by
    /// its path, never by the index the map stores: in its resource map;
    /// for a text tag with no `loc.map`, in the first text donor holding
    /// the tag's group and path. Not found is a named error.
    pub fn resolve(&self, tag: &Tag) -> Result<Resolved<'_>> {
        self.notes.tag(tag);
        let kind = ResourceKind::of_group(tag.group).ok_or_else(|| {
            Error::Invalid(format!("a {} tag is not in a resource map", tag.group))
        })?;
        let res = &self.resources;
        if kind != ResourceKind::Loc || res.has(ResourceKind::Loc) {
            let map = res.get(kind)?;
            if let Some(index) = map.find(&tag.name) {
                return Ok(Resolved::Resource {
                    kind,
                    bytes: map.data(index)?,
                });
            }
            if kind != ResourceKind::Loc {
                return Err(Error::Invalid(format!(
                    "{} \"{}\": {} has no resource by that path",
                    tag.group,
                    tag.name,
                    res.place(kind)
                )));
            }
        }
        for d in res.text_donors() {
            if let Some(t) = d.map.find(tag.group, &tag.name).filter(|t| t.resource.is_none()) {
                return Ok(Resolved::Donor {
                    label: &d.label,
                    map: &d.map,
                    tag: t,
                });
            }
        }
        let looked: Vec<&str> = res.text_donors().iter().map(|d| d.label.as_str()).collect();
        Err(Error::Invalid(format!(
            "{} \"{}\" is a loc.map text tag: {} and no inline copy has it (looked in {})",
            tag.group,
            tag.name,
            if res.has(ResourceKind::Loc) {
                format!("{} has no resource by that path", res.place(ResourceKind::Loc))
            } else {
                format!("{} is not there", res.place(ResourceKind::Loc))
            },
            if looked.is_empty() { "none given".to_string() } else { looked.join(", ") }
        )))
    }

    /// Why a text tag (`font`, `ustr`, `hmt `) a resource map holds has no
    /// data in any source this map was given: `Some` for a tag whose
    /// [`H1Map::resolve`] finds no `loc.map` entry and no donor copy (Halo
    /// PC's `ui.map` lacks `slayer_edit\var_kill_penalty`, which only
    /// `loc.map` holds), `None` for one that resolves, is not held by a
    /// resource map, or is another group's.
    pub fn missing_text(&self, tag: &Tag) -> Option<String> {
        if tag.resource.is_none() || ResourceKind::of_group(tag.group) != Some(ResourceKind::Loc) {
            return None;
        }
        self.resolve(tag).err().map(|e| e.to_string())
    }

    /// Whether `tag` is a text tag of Halo PC's own shell menus: a `font`,
    /// `ustr` or `hmt ` a resource map holds, named `ui\shell\...`
    /// (`ui\shell\solo_game\pause_game\pause_game_options`). The Halo 2
    /// menus never show one, so one no source has the text of is left out
    /// without a note; a level's own text (`ui\hud\...`) is never one.
    pub fn is_pc_menu_text(&self, tag: &Tag) -> bool {
        tag.resource.is_some()
            && ResourceKind::of_group(tag.group) == Some(ResourceKind::Loc)
            && is_pc_menu_name(&tag.name)
    }

    /// Where each of this map's references into resource maps resolves
    /// ([`H1Map::resolve`] for the tags a resource map holds, `sounds.map`
    /// by path for an external `snd!`), counted by source, and those that
    /// resolve nowhere, each named once. On borrowed resource maps a local
    /// `bitm` with pixels stored by offset into its own `bitmaps.map` does
    /// not resolve. Empty for an Xbox map.
    pub fn resource_report(&self) -> ResourceReport {
        let mut out = ResourceReport::default();
        if self.version != Version::CustomEdition {
            return out;
        }
        let mut count = |source: String| {
            match out.resolved.iter_mut().find(|(s, _)| *s == source) {
                Some((_, n)) => *n += 1,
                None => out.resolved.push((source, 1)),
            }
        };
        let mut unresolved = Vec::new();
        for t in &self.tags {
            if t.resource.is_some() {
                match self.resolve(t) {
                    Ok(Resolved::Resource { kind, .. }) => count(self.resources.place(kind)),
                    Ok(Resolved::Donor { label, .. }) => count(format!("{label} (inline)")),
                    Err(e) if self.is_pc_menu_text(t) => out.menu_text.push(e.to_string()),
                    Err(e) => unresolved.push(e.to_string()),
                }
            } else if t.group == Group::SOUND && t.external {
                match self.sound_blocks(t) {
                    Ok(_) => count(self.resources.place(ResourceKind::Sounds)),
                    Err(e) => unresolved.push(e.to_string()),
                }
            } else if t.group == crate::bitmap::BITM && self.resources.is_borrowed() {
                if let Err(e) = crate::bitmap::Bitmap::read(self, t) {
                    unresolved.push(e.to_string());
                }
            }
        }
        out.unresolved = unresolved;
        out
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
        Ok(self
            .sound_resource(tag)?
            .map(|blob| Space::new(&blob[SND_HEADER_LEN..], 0)))
    }

    /// A Custom Edition external `snd!`'s copy of its `0xa4`-byte header in
    /// `sounds.map` (found by the tag's path). The map's own header has
    /// the sample rate (`+0x06`), encoding (`+0x6c`) and compression
    /// (`+0x6e`) zeroed; the copy has them. `None` on Xbox and for a local
    /// sound.
    pub fn sound_resource_header(&self, tag: &Tag) -> Result<Option<&[u8]>> {
        Ok(self.sound_resource(tag)?.map(|blob| &blob[..SND_HEADER_LEN]))
    }

    fn sound_resource(&self, tag: &Tag) -> Result<Option<&[u8]>> {
        if self.version != Version::CustomEdition || !tag.external {
            return Ok(None);
        }
        let sounds = self.resources.get(ResourceKind::Sounds)?;
        let index = sounds.find(&tag.name).ok_or_else(|| {
            Error::Invalid(format!(
                "snd! \"{}\": {} has no resource by that path",
                tag.name,
                self.resources.place(ResourceKind::Sounds)
            ))
        })?;
        let blob = sounds.data(index)?;
        if blob.len() < SND_HEADER_LEN {
            return Err(Error::Bounds {
                what: "sound resource",
                offset: SND_HEADER_LEN as u64,
                size: 0,
                limit: blob.len() as u64,
            });
        }
        Ok(Some(blob))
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

impl protect::Source for H1Map {
    fn read(&self, address: u32, len: usize) -> Result<&[u8]> {
        H1Map::read(self, address, len)
    }

    fn tag_data_after_array(&self) -> (&[u8], u32) {
        let array = self.index.tag_count as usize * TAG_ENTRY_LEN;
        let address = self.index.tag_array_address.wrapping_add(array as u32);
        let end = self.metadata_end();
        let start = self.offset(address, 0).unwrap_or(end);
        (&self.data[start..end], address)
    }

    fn file_range(&self, offset: usize, len: usize) -> Result<&[u8]> {
        self.data
            .get(offset..offset.saturating_add(len))
            .ok_or(Error::Bounds {
                what: "structure BSP",
                offset: offset as u64,
                size: len as u64,
                limit: self.data.len() as u64,
            })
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
