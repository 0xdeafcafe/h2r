//! A pass-through plus patches, not a rebuild. Preserve all bytes, including unknown fields, resources and padding. Only
//! explicitly queued edits and the resulting length/name-offset/checksum fields
//! change. Variable-length tag names are appended; opaque metadata/raw pointers
//! keep their original addresses. New metadata bytes may be appended after the
//! last tag (growing the ordinary metadata region in place, see
//! [`MapEditor::append_metadata`]); nothing that exists moves, except a
//! tag whose index entry is pointed at a new whole copy of it there
//! ([`MapEditor::move_tag`], a bitmap that gained images) and, when tags are
//! added ([`MapEditor::add_tag`]), the tag index's entry table. New raw data
//! may be inserted before the tag index ([`MapEditor::append_raw`]): the
//! index and metadata move down the file, and nothing that a raw pointer, a
//! BSP descriptor or a virtual address names moves. This is not a general
//! tag-graph relocator.
use crate::build::{Block, FixupKind};
use crate::{AddressSpace, Error, FourCC, Map, Result, TagId, checksum::XorChecksum};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom, Write};

const CHUNK: u64 = 1024 * 1024;
const MAX_TABLE: usize = 64 * 1024 * 1024;

impl<R: Read + Seek> Map<R> {
    /// Write the entire original bounded input at the destination's current
    /// position, including physical trailing padding. Does not repair checksums.
    /// The destination must not alias the source. No files are opened for writing.
    pub fn write_to(&mut self, out: &mut impl Write) -> Result<u64> {
        let mut at = 0;
        while at < self.storage_length() {
            let n = (self.storage_length() - at).min(CHUNK);
            out.write_all(&self.read_storage_range(at, n)?)?;
            at += n;
        }
        Ok(at)
    }
    /// Why [`MapEditor::append_raw`] refuses this map, if it does: the
    /// metadata does not end the file, the file has bytes past its
    /// declared length, or a BSP region or a string or name table lies at
    /// or past the tag index (any of them would have to move).
    pub fn raw_append_refusal(&self) -> Option<&'static str> {
        let h = self.header();
        let index = u64::from(h.index_offset);
        let region_end = index + u64::from(h.index_size) + u64::from(self.metadata_size());
        if region_end != u64::from(h.file_size) || self.storage_length() != u64::from(h.file_size)
        {
            return Some("the metadata region does not end the file");
        }
        let metadata = self.metadata_space();
        if self
            .tags()
            .iter()
            .filter_map(|t| t.location.map(|l| l.space))
            .any(|s| Some(s) != metadata && s.file_offset + u64::from(s.size) > index)
        {
            return Some("a BSP region lies past the tag index");
        }
        let tables = [
            (h.fixed_strings_offset, h.strings.count),
            (h.strings.index_offset, h.strings.count),
            (h.strings.data_offset, h.strings.count),
            (h.tag_names.index_offset, h.tag_names.count),
            (h.tag_names.data_offset, h.tag_names.count),
        ];
        if tables
            .iter()
            .any(|&(at, count)| count != 0 && at != 0 && u64::from(at) >= index)
        {
            return Some("a string or name table lies past the tag index");
        }
        None
    }
    /// Begin a bounded edit transaction. Dropping it leaves the source unchanged.
    pub fn edit(&mut self) -> MapEditor<'_, R> {
        MapEditor {
            map: self,
            patches: BTreeMap::new(),
            names: BTreeMap::new(),
            appended: Vec::new(),
            raw: Vec::new(),
            strings: Vec::new(),
            added: Vec::new(),
            header: Vec::new(),
            growth: crate::arena::GROWTH,
        }
    }
}

/// Edits refer to full salted tag IDs and payload offsets, or to virtual
/// addresses in ordinary metadata or a known BSP region.
/// Writes stream from the source; they do not mutate it. A transaction rejects
/// overlapping patches. Callers own field semantics (especially pointers).
pub struct MapEditor<'a, R> {
    map: &'a mut Map<R>,
    patches: BTreeMap<u64, Vec<u8>>,
    names: BTreeMap<usize, String>,
    /// Bytes appended after the ordinary metadata region, unpadded.
    appended: Vec<u8>,
    /// Raw data inserted where the source's tag index starts, unpadded
    /// (its first byte lands at the source's `+0x10`).
    raw: Vec<u8>,
    /// New string IDs, after the source's.
    strings: Vec<String>,
    /// New tags, in the slots after the source's.
    added: Vec<Added>,
    /// Header bytes that name tables written as raw data
    /// ([`MapEditor::place_tables`]), by offset.
    header: Vec<(usize, Vec<u8>)>,
    /// The arena growth the edit is bounded for ([`MapEditor::for_arena_growth`]).
    growth: u32,
}

/// A tag [`MapEditor::add_tag`] laid out in the appended metadata.
struct Added {
    group: FourCC,
    id: TagId,
    address: u32,
    size: u32,
}

/// Growth granularity of the ordinary metadata region: every size the
/// engine reads for it (`+0x18`, `+0x1c`) and the file length stay
/// multiples of this when they were before (all retail maps are).
pub const METADATA_GROWTH_ALIGN: u32 = 0x1000;
impl<R: Read + Seek> MapEditor<'_, R> {
    /// Bound the edit for a runtime whose tag arena grows by `growth`
    /// instead of [`crate::arena::GROWTH`] (the limit [`max_metadata_size_for`]
    /// gives). A map grown past today's bound loads only on such a runtime.
    /// A growth [`crate::arena::growth_refusal`] refuses is refused.
    pub fn for_arena_growth(mut self, growth: u32) -> Result<Self> {
        if let Some(why) = crate::arena::growth_refusal(growth) {
            return Err(Error::Invalid(why));
        }
        self.growth = growth;
        Ok(self)
    }

    /// Inspect the immutable source map (queued edits are not reflected).
    pub fn source(&self) -> &Map<R> {
        self.map
    }

    /// Read a bounded source tag range; queued patches are not reflected.
    pub fn read_tag_range(&mut self, id: TagId, offset: u32, size: u32) -> Result<Vec<u8>> {
        let at = self.tag_range(id, offset, size)?;
        self.map.read_file_range(at, size.into())
    }
    fn tag_range(&self, id: TagId, offset: u32, size: u32) -> Result<u64> {
        let loc = self.map.tag(id)?.location.ok_or(Error::NoTagData)?;
        if offset > loc.size || size > loc.size - offset {
            return Err(Error::Bounds {
                what: "tag edit",
                offset: offset.into(),
                size: size.into(),
                limit: loc.size.into(),
            });
        }
        let at = loc.file_offset()? + u64::from(offset);
        if at < 0x800 {
            return Err(Error::Invalid("tag edit overlaps header"));
        }
        Ok(at)
    }
    /// Queue a fixed-length replacement inside a tag. The tag index, sizes and
    /// metadata pointers stay unchanged. Unknown fields are untouched.
    pub fn patch_tag(&mut self, id: TagId, offset: u32, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_TABLE {
            return Err(Error::Limit);
        }
        let size = u32::try_from(bytes.len()).map_err(|_| Error::Limit)?;
        let at = self.tag_range(id, offset, size)?;
        self.queue(at, bytes)
    }
    /// Queue a fixed-length replacement at an ordinary metadata virtual
    /// address (any tag's bytes, or bytes between tags). The range must lie
    /// inside the source's ordinary metadata region; bytes queued with
    /// [`Self::append_metadata`] are not patchable (pass their final value).
    pub fn patch_metadata(&mut self, address: u32, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_TABLE {
            return Err(Error::Limit);
        }
        let size = u32::try_from(bytes.len()).map_err(|_| Error::Limit)?;
        let space = self
            .map
            .metadata_space()
            .ok_or(Error::Invalid("map has no metadata region"))?;
        let at = space.translate(address, size)?;
        if at < 0x800 {
            return Err(Error::Invalid("tag edit overlaps header"));
        }
        self.queue(at, bytes)
    }
    /// Queue a fixed-length replacement at a virtual address in a resolved
    /// structure BSP region. The region is part of the target because separate
    /// BSPs can use the same virtual addresses. The region's header is protected.
    pub fn patch_bsp(&mut self, space: AddressSpace, address: u32, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_TABLE {
            return Err(Error::Limit);
        }
        let size = u32::try_from(bytes.len()).map_err(|_| Error::Limit)?;
        let at = space.translate(address, size)?;
        let metadata = self.map.metadata_space();
        let spaces = self
            .map
            .tags()
            .iter()
            .filter_map(|t| t.location.map(|l| l.space));
        if Some(space) == metadata || !spaces.clone().any(|s| s == space) {
            return Err(Error::Invalid("unrecognized BSP region"));
        }
        if at < 0x800 || at < space.file_offset + 16 {
            return Err(Error::Invalid("tag edit overlaps a map or BSP header"));
        }
        let end = at + u64::from(size);
        if spaces
            .chain(metadata)
            .any(|s| s != space && at < s.file_offset + u64::from(s.size) && s.file_offset < end)
        {
            return Err(Error::Invalid("BSP edit overlaps another tag region"));
        }
        self.queue(at, bytes)
    }

    /// Queue a fixed-length replacement inside a raw data block of this
    /// file (section geometry, bitmap pixels): `bytes` at `offset` into the
    /// `block_size` bytes `block` points at. The patch must lie inside the
    /// block and the file, and never touch the header, the ordinary
    /// metadata, a BSP region, the index or the string and name tables.
    /// A block in another file (`mainmenu.map`, the shared caches) is
    /// refused: the editor never writes those (docs/tools/mesh-edit/modeling.md,
    /// "Rules and limits").
    pub fn patch_raw(
        &mut self,
        block: crate::RawPointer,
        block_size: u32,
        offset: u32,
        bytes: &[u8],
    ) -> Result<()> {
        if block.file != crate::ResourceFile::Local {
            return Err(Error::Invalid("raw block is in another cache file"));
        }
        if bytes.len() > MAX_TABLE {
            return Err(Error::Limit);
        }
        let size = u32::try_from(bytes.len()).map_err(|_| Error::Limit)?;
        if offset > block_size || size > block_size - offset {
            return Err(Error::Bounds {
                what: "raw edit",
                offset: offset.into(),
                size: size.into(),
                limit: block_size.into(),
            });
        }
        let start = u64::from(block.offset);
        let end = start + u64::from(block_size);
        if end > self.map.storage_length() {
            return Err(Error::Bounds {
                what: "raw block",
                offset: start,
                size: block_size.into(),
                limit: self.map.storage_length(),
            });
        }
        if start < 0x800 {
            return Err(Error::Invalid("raw block overlaps the header"));
        }
        // The block itself may not be tag data: no tag region overlaps it.
        let regions = self
            .map
            .tags()
            .iter()
            .filter_map(|t| t.location.map(|l| l.space))
            .chain(self.map.metadata_space());
        for s in regions {
            let lo = s.file_offset;
            let hi = lo + u64::from(s.size);
            if start < hi && lo < end {
                return Err(Error::Invalid("raw block overlaps a tag region"));
            }
        }
        self.queue(start + u64::from(offset), bytes)
    }

    fn queue(&mut self, at: u64, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let size = bytes.len() as u64;
        // Patches must not corrupt structures the reader re-parses.
        let end = at + size;
        if self
            .protected_ranges()
            .iter()
            .any(|&(lo, hi)| at < hi && lo < end)
        {
            return Err(Error::Invalid("tag edit overlaps index or string table"));
        }
        self.queue_unprotected(at, bytes)
    }

    /// [`Self::queue`] without the protected ranges: still no overlap with
    /// another queued edit.
    fn queue_unprotected(&mut self, at: u64, bytes: &[u8]) -> Result<()> {
        let end = at + bytes.len() as u64;
        if let Some((&start, data)) = self.patches.range(..end).next_back()
            && start + data.len() as u64 > at
        {
            return Err(Error::Invalid("overlapping tag edits"));
        }
        self.patches.insert(at, bytes.to_vec());
        Ok(())
    }

    /// Append `bytes` to the ordinary metadata region, after every existing
    /// tag, and return the virtual address of their first byte (aligned to
    /// `align`, a power of two up to 0x1000). The caller then points a block
    /// at them with [`Self::patch_metadata`]; no tag owns the new bytes.
    ///
    /// The region is the last thing in a retail cache file, and its virtual
    /// base is the first tag's address, so growing it moves nothing: on
    /// write the region size (`+0x18`), the total metadata size (`+0x1c`)
    /// and the file length (`+8`) grow by the appended bytes rounded up to
    /// [`METADATA_GROWTH_ALIGN`] (zero padded). Refused when the region does
    /// not end the file, when the file has trailing bytes past its declared
    /// length, or when the grown sizes exceed the engine's limits
    /// ([`max_metadata_size_for`] at the editor's arena growth for `+0x1c`,
    /// and the per-type cache size).
    pub fn append_metadata(&mut self, bytes: &[u8], align: u32) -> Result<u32> {
        if !align.is_power_of_two() || align > METADATA_GROWTH_ALIGN {
            return Err(Error::Invalid("append alignment"));
        }
        let h = self.map.header();
        let space = self
            .map
            .metadata_space()
            .ok_or(Error::Invalid("map has no metadata region"))?;
        let region_end = u64::from(h.index_offset)
            + u64::from(h.index_size)
            + u64::from(self.map.metadata_size());
        if region_end != u64::from(h.file_size)
            || self.map.storage_length() != u64::from(h.file_size)
        {
            return Err(Error::Invalid(
                "metadata region does not end the file; cannot grow it",
            ));
        }
        let pad = (align as usize - self.appended.len() % align as usize) % align as usize;
        let start = self.appended.len() + pad;
        let total = start.checked_add(bytes.len()).ok_or(Error::Limit)?;
        let (growth, ..) = self.grown_sizes(total)?;
        // Nothing else may already use the grown addresses (a BSP's own
        // space; on retail maps those sit below the ordinary metadata).
        let lo = u64::from(space.virtual_base) + u64::from(space.size);
        let hi = lo + u64::from(growth);
        if self.map.tags().iter().filter_map(|t| t.location).any(|l| {
            let a = u64::from(l.space.virtual_base);
            l.space != space && a < hi && lo < a + u64::from(l.space.size)
        }) {
            return Err(Error::Invalid("grown metadata would overlap a BSP"));
        }
        let address = space
            .virtual_base
            .checked_add(space.size)
            .and_then(|a| a.checked_add(u32::try_from(start).ok()?))
            .ok_or(Error::Limit)?;
        self.appended.resize(start, 0);
        self.appended.extend_from_slice(bytes);
        Ok(address)
    }
    /// The virtual address [`Self::append_metadata`] would give bytes
    /// appended now with `align`: for a block whose own pointers must name
    /// where it lands before it is appended (a moved tag,
    /// [`Self::move_tag`]).
    pub fn next_metadata_address(&self, align: u32) -> Result<u32> {
        if !align.is_power_of_two() || align > METADATA_GROWTH_ALIGN {
            return Err(Error::Invalid("append alignment"));
        }
        let space = self
            .map
            .metadata_space()
            .ok_or(Error::Invalid("map has no metadata region"))?;
        let pad = (align as usize - self.appended.len() % align as usize) % align as usize;
        let start = u32::try_from(self.appended.len() + pad).map_err(|_| Error::Limit)?;
        space
            .virtual_base
            .checked_add(space.size)
            .and_then(|a| a.checked_add(start))
            .ok_or(Error::Limit)
    }

    /// Point tag `id`'s index entry at `size` bytes at `address`, bytes
    /// already queued with [`Self::append_metadata`]: the tag moves whole,
    /// and its old bytes stay as dead data. Every reader that finds a tag
    /// through the index (the engine, `Map::read_tag_bytes`) reads the new
    /// copy; references to the tag are by datum and do not change. The
    /// entry's group and datum are kept. Refused for the first slot, whose
    /// address anchors the ordinary metadata region, for a tag with no
    /// payload or a payload outside the ordinary metadata (a BSP), and for
    /// a range that is not wholly in the appended bytes.
    pub fn move_tag(&mut self, id: TagId, address: u32, size: u32) -> Result<()> {
        let tag = self.map.tag(id)?;
        let loc = tag.location.ok_or(Error::NoTagData)?;
        if id.index() == 0 {
            return Err(Error::Invalid(
                "the first tag anchors the metadata region; it does not move",
            ));
        }
        let space = self
            .map
            .metadata_space()
            .ok_or(Error::Invalid("map has no metadata region"))?;
        if loc.space != space {
            return Err(Error::Invalid("only a tag in the ordinary metadata moves"));
        }
        let lo = u64::from(space.virtual_base) + u64::from(space.size);
        let hi = lo + self.appended.len() as u64;
        let (a, e) = (u64::from(address), u64::from(address) + u64::from(size));
        if size == 0 || a < lo || e > hi {
            return Err(Error::Invalid(
                "a moved tag's new range is not in the appended metadata",
            ));
        }
        let at = self.map.tag_entry_offset(id)? + 8;
        let mut entry = address.to_le_bytes().to_vec();
        entry.extend_from_slice(&size.to_le_bytes());
        // The entry table is protected from ordinary patches; this is the
        // one write it takes.
        self.queue_unprotected(at, &entry)
    }

    /// Add `group` tag `name` after the map's tags (and those added before)
    /// and return its id, the one [`crate::build::new_tag_id`] gives its slot
    /// and `TagSet::add_tag` gives the same tag in a rebuild.
    ///
    /// `block` is laid out at the end of the ordinary metadata
    /// ([`Self::append_metadata`]). It may refer to the map's tags, to tags
    /// added before it, to string IDs (a new one is added,
    /// [`Self::add_string`]) and to raw data by its offset. On write the
    /// whole entry table goes after the appended metadata and the index
    /// header points there, as `map::build` places a table that outgrew its
    /// index (docs/formats/map/map-builder.md, "Adding tags to a pinned
    /// map"). The rebuilt name and string tables go before the index with
    /// the new raw data ([`Self::append_raw`]). Refused for a group the map
    /// does not declare, a name a tag of the group has, and a map whose
    /// metadata cannot grow.
    pub fn add_tag(&mut self, group: FourCC, name: &str, block: &Block) -> Result<TagId> {
        if !self.map.groups().iter().any(|g| g.class == group) {
            return Err(Error::Invalid("the map does not declare the new tag's group"));
        }
        if name.is_empty() || name.as_bytes().contains(&0) || name.len() >= MAX_TABLE {
            return Err(Error::Invalid("a new tag's name is empty, too long or with a NUL"));
        }
        let first = self.map.index_slots() as usize;
        let taken = self.map.tags().iter().any(|t| t.group == group && t.name.as_deref() == Some(name))
            || self
                .added
                .iter()
                .enumerate()
                .any(|(n, t)| t.group == group && self.names.get(&(first + n)).is_some_and(|had| had == name));
        if taken {
            return Err(Error::Invalid("the map has a tag of that name"));
        }
        let slot = first + self.added.len();
        let id = crate::build::new_tag_id(slot)?;

        let mut wanted = Vec::new();
        block.visit(&mut |k| {
            if let FixupKind::StringId(s) = k {
                wanted.push(s.clone());
            }
        });
        let mut strings = HashMap::new();
        for s in wanted {
            if strings.contains_key(&s) {
                continue;
            }
            let have = self.map.strings().iter().position(|t| t.as_deref() == Some(s.as_str()));
            let own = || self.strings.iter().position(|t| *t == s).map(|i| i + self.map.strings().len());
            let index = match have.or_else(own) {
                Some(i) => i,
                None => (self.add_string(&s)? & 0x00ff_ffff) as usize,
            };
            strings.insert(s, index);
        }
        let mut groups: HashMap<_, _> = self.map.tags().iter().map(|t| (t.id, t.group)).collect();
        groups.extend(self.added.iter().map(|t| (t.id, t.group)));
        groups.insert(id, group);

        let base = self.next_metadata_address(16)?;
        let (bytes, at) = crate::build::lay_out(block, base, groups, strings)?;
        if self.append_metadata(&bytes, 16)? != base {
            return Err(Error::Invalid("a new tag did not land where it was laid out"));
        }
        let size = u32::try_from(bytes.len()).map_err(|_| Error::Limit)? - at;
        self.added.push(Added { group, id, address: base + at, size });
        self.names.insert(slot, name.to_owned());
        Ok(id)
    }

    /// Queue the entry table with the added tags, after the appended
    /// metadata, and the index header's words that find it.
    fn place_entries(&mut self) -> Result<()> {
        if self.added.is_empty() {
            return Ok(());
        }
        let index = u64::from(self.map.header().index_offset);
        let base = self.map.index_space().virtual_base;
        let head = self.map.read_file_range(index, 32)?;
        let word = |o: usize| u32::from_le_bytes([head[o], head[o + 1], head[o + 2], head[o + 3]]);
        let slots = self.map.index_slots();
        let old = self.map.tag_table_offset();
        let mut table = self.map.read_file_range(old, u64::from(slots) * 16)?;
        // The table's own patches (a moved tag's address) go with it.
        let end = old + table.len() as u64;
        let own: Vec<u64> = self.patches.range(old..end).map(|(&at, _)| at).collect();
        for at in own {
            let bytes = self.patches.remove(&at).unwrap_or_default();
            let to = (at - old) as usize;
            table
                .get_mut(to..to + bytes.len())
                .ok_or(Error::Invalid("an edit runs past the tag entries"))?
                .copy_from_slice(&bytes);
        }
        for t in &self.added {
            for v in [t.group.as_u32(), t.id.0, t.address, t.size] {
                table.extend_from_slice(&v.to_le_bytes());
            }
        }
        // The index is found by the table right after its header. That is the
        // group table, unless an earlier build put it in the metadata: then
        // it goes back, over the entries that just left.
        let groups = self.map.groups().len() as u32 * 12;
        if word(0) != base + 32 {
            let space = self.map.metadata_space().ok_or(Error::Invalid("map has no metadata region"))?;
            if groups > slots * 16 || old != index + 32 {
                return Err(Error::Invalid("the map's group table has no room in its index"));
            }
            let at = space.translate(word(0), groups)?;
            let bytes = self.map.read_file_range(at, groups.into())?;
            self.queue_unprotected(index + 32, &bytes)?;
            self.queue_unprotected(index, &(base + 32).to_le_bytes())?;
        }
        let at = self.append_metadata(&table, 16)?;
        self.place_tables()?;
        self.queue_unprotected(index + 8, &at.to_le_bytes())?;
        self.queue_unprotected(index + 24, &(slots + self.added.len() as u32).to_le_bytes())
    }

    /// Queue the rebuilt name and string tables as raw data, before the
    /// index, so the metadata still ends the file and the result can be
    /// edited and rebuilt as its source can.
    fn place_tables(&mut self) -> Result<()> {
        let mut header = vec![0; 0x800];
        if !self.names.is_empty() {
            let base = self.next_sector();
            let names = self.rebuild_names(&mut header, base)?;
            self.place_table(&names, base)?;
            self.header.push((0x2c0, header[0x2c0..0x2d0].to_vec()));
            self.names.clear();
        }
        if !self.strings.is_empty() {
            let base = self.next_sector();
            let strings = self.rebuild_strings(&mut header, base)?;
            self.place_table(&strings, base)?;
            self.header.push((0x160, header[0x160..0x174].to_vec()));
            self.strings.clear();
        }
        Ok(())
    }

    /// Where raw data that starts a sector goes next.
    fn next_sector(&self) -> u64 {
        (u64::from(self.map.header().index_offset) + self.raw.len() as u64).next_multiple_of(0x200)
    }

    fn place_table(&mut self, table: &[u8], base: u64) -> Result<()> {
        if u64::from(self.append_raw(table, 0x200)?.offset) != base {
            return Err(Error::Invalid("a rebuilt table did not land where it was laid out"));
        }
        Ok(())
    }

    /// The bytes [`Self::append_metadata`] has queued, before padding.
    pub fn appended_len(&self) -> usize {
        self.appended.len()
    }
    /// Header sizes after appending `n` bytes of metadata, with the raw
    /// data queued so far inserted: (growth, new `+0x18`, new `+0x1c`, new
    /// file length), checked against the engine's limits.
    fn grown_sizes(&self, n: usize) -> Result<(u32, u32, u32, u32)> {
        self.sizes(self.raw.len(), n)
    }
    /// [`Self::grown_sizes`] for `raw` bytes of raw data and `n` of
    /// metadata.
    fn sizes(&self, raw: usize, n: usize) -> Result<(u32, u32, u32, u32)> {
        let h = self.map.header();
        let growth = grown(n)?;
        let inserted = grown(raw)?;
        let data = self
            .map
            .metadata_size()
            .checked_add(growth)
            .ok_or(Error::Limit)?;
        let total = h.meta_size.checked_add(growth).ok_or(Error::Limit)?;
        let file = h
            .file_size
            .checked_add(growth)
            .and_then(|f| f.checked_add(inserted))
            .ok_or(Error::Limit)?;
        if growth != 0 && total > max_metadata_size_for(h.cache_type, self.growth)? {
            return Err(Error::Invalid(
                "grown metadata exceeds the engine's tag memory",
            ));
        }
        if (growth != 0 || inserted != 0) && u64::from(file) > cache_size_limit(h.cache_type)? {
            return Err(Error::Invalid("edited map exceeds engine cache size limit"));
        }
        Ok((growth, data, total, file))
    }
    /// The length raw data takes in the file: [`Self::append_raw`]'s bytes
    /// padded to [`METADATA_GROWTH_ALIGN`].
    fn inserted_len(&self) -> Result<u32> {
        grown(self.raw.len())
    }

    /// Insert `bytes` as new raw data of this file (a grown section's
    /// block, a resized image's pixels) and return the raw pointer to
    /// their first byte, aligned to `align` (a power of two up to 0x1000)
    /// in the file. The caller points a tag at them with
    /// [`Self::patch_metadata`] or [`Self::patch_bsp`]; until then nothing
    /// names them.
    ///
    /// The bytes go where the source's tag index starts, as `map::build`
    /// places raw data (docs/tools/mesh-edit/modeling-targets.md, "The session and
    /// the save"): on write the index and the ordinary metadata follow
    /// them, header `+0x10` and `+8` grow by the bytes padded to
    /// [`METADATA_GROWTH_ALIGN`], and every queued patch at or past the
    /// index moves with it. Raw pointers, BSP descriptors and every
    /// virtual address stay valid, because everything they name lies
    /// before the index. The metadata still ends the file, so
    /// [`Self::append_metadata`] works in the same transaction and on the
    /// result.
    ///
    /// Refused when the metadata does not end the file, when the file has
    /// bytes past its declared length, when a BSP region or a string or
    /// name table lies at or past the index, when the new block would pass
    /// the 30-bit raw offset, and when the file would pass the per-type
    /// cache size limit.
    pub fn append_raw(&mut self, bytes: &[u8], align: u32) -> Result<crate::RawPointer> {
        if !align.is_power_of_two() || align > METADATA_GROWTH_ALIGN {
            return Err(Error::Invalid("raw append alignment"));
        }
        if bytes.is_empty() {
            return Err(Error::Invalid("empty raw append"));
        }
        if let Some(why) = self.map.raw_append_refusal() {
            return Err(Error::Invalid(why));
        }
        let index = u64::from(self.map.header().index_offset);
        let align = u64::from(align);
        let end = index + self.raw.len() as u64;
        let pad = (align - end % align) % align;
        let start = self.raw.len() + pad as usize;
        let total = start.checked_add(bytes.len()).ok_or(Error::Limit)?;
        let offset = index + start as u64;
        if offset + bytes.len() as u64 > 1 << 30 {
            return Err(Error::Invalid("raw data past the 30-bit raw offset"));
        }
        self.sizes(total, self.appended.len())?;
        self.raw.resize(start, 0);
        self.raw.extend_from_slice(bytes);
        Ok(crate::RawPointer {
            file: crate::ResourceFile::Local,
            offset: offset as u32,
        })
    }
    /// The raw bytes [`Self::append_raw`] has queued, before padding.
    pub fn appended_raw_len(&self) -> usize {
        self.raw.len()
    }
    /// Byte ranges (start, end) of the tag index and the string/name tables.
    fn protected_ranges(&self) -> Vec<(u64, u64)> {
        let h = self.map.header();
        let mut r = vec![(
            u64::from(h.index_offset),
            u64::from(h.index_offset) + u64::from(h.index_size),
        )];
        for t in [h.strings, h.tag_names] {
            if t.count != 0 {
                let i = u64::from(t.index_offset);
                let d = u64::from(t.data_offset);
                r.push((i, i + u64::from(t.count) * 4));
                r.push((d, d + u64::from(t.data_size)));
            }
        }
        r
    }
    /// Rename a live tag. Rebuilds the complete name blob and offset array at
    /// aligned EOF on write. Null-slot names, empty/missing names and duplicate
    /// names are preserved. String IDs are a separate table and are unchanged.
    pub fn rename_tag(&mut self, id: TagId, name: &str) -> Result<()> {
        self.map.tag(id)?;
        if name.as_bytes().contains(&0) {
            return Err(Error::Invalid("NUL in tag name"));
        }
        if name.len() >= MAX_TABLE {
            return Err(Error::Limit);
        }
        self.names.insert(id.index(), name.to_owned());
        Ok(())
    }
    /// Add a string ID after the map's own (and those added before) and
    /// return its value (index in the low 24 bits, byte length in the top
    /// 8). On write the three string tables (the fixed 0x80-byte slots,
    /// the offset index and the blob) are rewritten whole, the source's
    /// entries first and unchanged, and the header's `+0x160..+0x174`
    /// pointed at them; the old tables stay as dead bytes. The new ones go
    /// before the index with the new raw data ([`Self::append_raw`]), so
    /// the result can be grown and rebuilt as its source can, or at the end
    /// of the file when the source takes no raw data
    /// ([`Map::raw_append_refusal`]).
    /// A string the map already has is refused: use its value.
    pub fn add_string(&mut self, value: &str) -> Result<u32> {
        if value.is_empty() || value.as_bytes().contains(&0) {
            return Err(Error::Invalid("string ID empty or with a NUL"));
        }
        if value.len() >= crate::build::FIXED_STRING_SLOT {
            return Err(Error::Invalid("string ID too long for its fixed slot"));
        }
        let have = |s: &Option<String>| s.as_deref() == Some(value);
        if self.map.strings().iter().any(have) || self.strings.iter().any(|s| s == value) {
            return Err(Error::Invalid("the map already has that string ID"));
        }
        let index = self.map.strings().len() + self.strings.len();
        let id = crate::build::string_id(index, value)?;
        self.strings.push(value.to_owned());
        Ok(id)
    }
    /// Write at the destination's current position and refresh +0x2d0 if edited.
    /// Output must be empty at/after that position, and must not alias the source.
    /// The caller handles truncation/atomic replacement and flush/sync policy.
    /// Returns the byte length written, leaving the cursor at the end.
    pub fn write_to(mut self, out: &mut (impl Write + Seek)) -> Result<u64> {
        self.place_entries()?;
        if !self.strings.is_empty() && self.map.raw_append_refusal().is_none() {
            self.place_tables()?;
        }
        if self.patches.is_empty()
            && self.names.is_empty()
            && self.appended.is_empty()
            && self.raw.is_empty()
            && self.strings.is_empty()
        {
            return self.map.write_to(out);
        }
        let limit = cache_size_limit(self.map.header().cache_type)?;
        if self.map.storage_length() > limit {
            return Err(Error::Invalid("source exceeds engine cache size limit"));
        }
        // The header is rewritten (checksum, and name-table fields), so no table
        // the reader parses may live inside it.
        let h = self.map.header();
        for t in [h.strings, h.tag_names] {
            if t.count != 0 {
                let i = u64::from(t.index_offset);
                let d = u64::from(t.data_offset);
                if i < 0x800 || (d < 0x800 && t.data_size != 0) {
                    return Err(Error::Invalid("string or name table inside header"));
                }
            }
        }
        let origin = out.stream_position()?;
        let mut header = self.map.read_file_range(0, 0x800)?;
        for (at, bytes) in &self.header {
            header[*at..*at + bytes.len()].copy_from_slice(bytes);
        }
        // Raw data goes where the index was; the index, the metadata and
        // every patch at or past it follow (`append_raw`).
        let index_offset = self.map.header().index_offset;
        let inserted = self.inserted_len()?;
        let mut raw = std::mem::take(&mut self.raw);
        raw.resize(inserted as usize, 0);
        if inserted != 0 {
            let (.., file) = self.sizes(raw.len(), 0)?;
            let moved = index_offset.checked_add(inserted).ok_or(Error::Limit)?;
            for (at, value) in [(8, file), (0x10, moved)] {
                header[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let mut grown = Vec::new();
        if !self.appended.is_empty() {
            let (growth, data, total, file) = self.sizes(raw.len(), self.appended.len())?;
            grown = std::mem::take(&mut self.appended);
            grown.resize(growth as usize, 0);
            for (at, value) in [(8, file), (0x18, data), (0x1c, total)] {
                header[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let source_end = self.map.storage_length() + u64::from(inserted);
        let names_base = source_end + grown.len() as u64;
        let mut append = grown;
        append.extend(self.rebuild_names(&mut header, names_base)?);
        let strings_base = source_end + append.len() as u64;
        append.extend(self.rebuild_strings(&mut header, strings_base)?);
        let length = source_end + append.len() as u64;
        let end = origin.checked_add(length).ok_or(Error::Limit)?;
        if length > limit {
            return Err(Error::Invalid("edited map exceeds engine cache size limit"));
        }
        out.write_all(&header)?;
        let mut checksum = XorChecksum::default();
        let storage = self.map.storage_length();
        if inserted == 0 {
            self.copy_patched(0x800, storage, out, &mut checksum)?;
        } else {
            let index = u64::from(index_offset);
            self.copy_patched(0x800, index, out, &mut checksum)?;
            checksum.update(&raw);
            out.write_all(&raw)?;
            self.copy_patched(index, storage, out, &mut checksum)?;
        }
        checksum.update(&append);
        out.write_all(&append)?;
        out.seek(SeekFrom::Start(
            origin.checked_add(0x2d0).ok_or(Error::Limit)?,
        ))?;
        out.write_all(&checksum.finish().to_le_bytes())?;
        out.seek(SeekFrom::Start(end))?;
        Ok(length)
    }
    /// The patches and the appended metadata as `(offset, bytes)` in order,
    /// for a reader that lays them over the source in place of a written
    /// copy. The appended bytes start where the source ends. The checksum is
    /// left as the source has it. Refused with anything that moves what
    /// follows it: new raw data, names, strings and tags.
    pub fn over_source(self) -> Result<Vec<(u64, Vec<u8>)>> {
        let moves = !(self.names.is_empty() && self.raw.is_empty() && self.strings.is_empty() && self.added.is_empty());
        if moves {
            return Err(Error::Invalid("only patches and appended metadata lie over the source"));
        }
        let end = self.map.storage_length();
        let sizes = if self.appended.is_empty() { None } else { Some(self.sizes(0, self.appended.len())?) };
        let mut runs: Vec<(u64, Vec<u8>)> = self.patches.into_iter().collect();
        if let Some((growth, data, total, file)) = sizes {
            let mut grown = self.appended;
            grown.resize(growth as usize, 0);
            runs.push((end, grown));
            runs.extend([(8, file), (0x18, data), (0x1c, total)].map(|(at, value)| (at, value.to_le_bytes().to_vec())));
        }
        runs.sort_by_key(|(at, _)| *at);
        Ok(runs)
    }
    /// Stream the source's bytes `[from, to)` with the queued patches
    /// applied, into `out` and the checksum.
    fn copy_patched(
        &mut self,
        from: u64,
        to: u64,
        out: &mut impl Write,
        checksum: &mut XorChecksum,
    ) -> Result<()> {
        let mut at = from;
        while at < to {
            let n = (to - at).min(CHUNK);
            let mut bytes = self.map.read_storage_range(at, n)?;
            for (&start, patch) in self.patches.range(..at + n) {
                let end = start + patch.len() as u64;
                if end <= at {
                    continue;
                }
                let lo = start.max(at);
                let hi = end.min(at + n);
                bytes[(lo - at) as usize..(hi - at) as usize]
                    .copy_from_slice(&patch[(lo - start) as usize..(hi - start) as usize]);
            }
            checksum.update(&bytes);
            out.write_all(&bytes)?;
            at += n;
        }
        Ok(())
    }
    /// The string-ID tables with the added strings, placed from file offset
    /// `base` (the end of everything written before them), each sector
    /// aligned as the name tables are.
    fn rebuild_strings(&mut self, header: &mut [u8], base: u64) -> Result<Vec<u8>> {
        if self.strings.is_empty() {
            return Ok(Vec::new());
        }
        const SLOT: usize = crate::build::FIXED_STRING_SLOT;
        let table = self.map.header().strings;
        let fixed_offset = self.map.header().fixed_strings_offset;
        let count = table.count as usize;
        let mut index = self
            .map
            .read_file_range(table.index_offset.into(), table.count as u64 * 4)?;
        let mut blob = self
            .map
            .read_file_range(table.data_offset.into(), table.data_size.into())?;
        // The source's fixed slots as stored; a map without them gets them
        // from its strings.
        let mut fixed = if fixed_offset != 0 {
            self.map
                .read_file_range(fixed_offset.into(), (count * SLOT) as u64)?
        } else {
            let mut f = vec![0; count * SLOT];
            for (i, s) in self.map.strings().iter().enumerate() {
                if let Some(s) = s.as_deref().filter(|s| s.len() < SLOT) {
                    f[i * SLOT..][..s.len()].copy_from_slice(s.as_bytes());
                }
            }
            f
        };
        for s in &self.strings {
            let offset = u32::try_from(blob.len()).map_err(|_| Error::Limit)?;
            index.extend_from_slice(&offset.to_le_bytes());
            blob.extend_from_slice(s.as_bytes());
            blob.push(0);
            let mut slot = [0u8; SLOT];
            slot[..s.len()].copy_from_slice(s.as_bytes());
            fixed.extend_from_slice(&slot);
        }
        if blob.len() > MAX_TABLE || fixed.len() > MAX_TABLE {
            return Err(Error::Limit);
        }
        let sector = |n: u64| (n + 511) & !511;
        let fixed_at = sector(base);
        let index_at = sector(fixed_at + fixed.len() as u64);
        let blob_at = sector(index_at + index.len() as u64);
        let end = sector(blob_at + blob.len() as u64);
        let mut out = vec![0; usize::try_from(end - base).map_err(|_| Error::Limit)?];
        for (at, bytes) in [(fixed_at, &fixed), (index_at, &index), (blob_at, &blob)] {
            let at = (at - base) as usize;
            out[at..at + bytes.len()].copy_from_slice(bytes);
        }
        let word = |v: u64| u32::try_from(v).map_err(|_| Error::Limit);
        for (at, value) in [
            (8, word(end)?),
            (0x160, word(fixed_at)?),
            (0x164, word((count + self.strings.len()) as u64)?),
            (0x168, word(blob.len() as u64)?),
            (0x16c, word(index_at)?),
            (0x170, word(blob_at)?),
        ] {
            header[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        Ok(out)
    }
    /// The rebuilt name tables, placed from file offset `base` (the end of
    /// everything written before them).
    fn rebuild_names(&mut self, header: &mut [u8], base: u64) -> Result<Vec<u8>> {
        if self.names.is_empty() {
            return Ok(Vec::new());
        }
        let table = self.map.header().tag_names;
        let index = self
            .map
            .read_file_range(table.index_offset.into(), u64::from(table.count) * 4)?;
        let blob = self
            .map
            .read_file_range(table.data_offset.into(), table.data_size.into())?;
        let mut offsets = Vec::new();
        let mut names = Vec::new();
        let slots = self.map.index_slots() + self.added.len() as u32;
        for slot in 0..slots as usize {
            let name = if let Some(name) = self.names.get(&slot) {
                Some(name.as_bytes())
            } else if slot < table.count as usize {
                let p = u32::from_le_bytes(index[slot * 4..slot * 4 + 4].try_into().unwrap());
                if p == u32::MAX {
                    None
                } else {
                    let tail = blob
                        .get(p as usize..)
                        .ok_or(Error::Invalid("tag-name offset"))?;
                    let n = tail
                        .iter()
                        .position(|&b| b == 0)
                        .ok_or(Error::Invalid("tag-name terminator"))?;
                    Some(&tail[..n])
                }
            } else {
                None
            };
            let offset = if let Some(name) = name {
                if names
                    .len()
                    .checked_add(name.len() + 1)
                    .is_none_or(|n| n > MAX_TABLE)
                {
                    return Err(Error::Limit);
                }
                let offset = names.len() as u32;
                names.extend_from_slice(name);
                names.push(0);
                offset
            } else {
                u32::MAX
            };
            offsets.extend_from_slice(&offset.to_le_bytes());
        }
        let padding = (512 - base % 512) % 512;
        let data_offset = base + padding;
        let index_offset = (data_offset + names.len() as u64 + 511) & !511;
        let length = (index_offset + offsets.len() as u64 + 511) & !511;
        let length32 = u32::try_from(length).map_err(|_| Error::Limit)?;
        let mut append = vec![0; usize::try_from(length - base).map_err(|_| Error::Limit)?];
        append[padding as usize..padding as usize + names.len()].copy_from_slice(&names);
        let at = (index_offset - base) as usize;
        append[at..at + offsets.len()].copy_from_slice(&offsets);
        for (at, value) in [
            (8, length32),
            (0x2c0, slots),
            (0x2c4, data_offset as u32),
            (0x2c8, names.len() as u32),
            (0x2cc, index_offset as u32),
        ] {
            header[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        Ok(append)
    }
}

/// `n` bytes rounded up to [`METADATA_GROWTH_ALIGN`].
fn grown(n: usize) -> Result<u32> {
    let a = METADATA_GROWTH_ALIGN as usize;
    let g = n.div_ceil(a).checked_mul(a).ok_or(Error::Limit)?;
    u32::try_from(g).map_err(|_| Error::Limit)
}

/// Loose campaign files stop at the retail header validator's absolute
/// bound. Retail edits keep their separate type-specific limit below.
pub const NATIVE_CAMPAIGN_FILE_LIMIT: u32 = 0x2080_0000;

/// Campaign images assembled by the store and registered at boot. The
/// validator extension in game_core::campaign_cache checks this ceiling
/// and the actual capacity of slots 4 and 5. Raw offsets have 30 bits.
pub const NATIVE_STORE_CAMPAIGN_FILE_LIMIT: u32 = 640 << 20;
const _: () = assert!(NATIVE_STORE_CAMPAIGN_FILE_LIMIT < 1 << 30);

/// Store campaign images when the copy machine binds slots 4 and 5 as views
/// of their sources (`map-copy.alias`, docs/runtime/cache-slots.md "Rows
/// past the host files"): the campaign row's capacity then, which no host
/// file holds. Raw offsets have 30 bits.
pub const VIEW_STORE_CAMPAIGN_FILE_LIMIT: u32 = 1000 << 20;
const _: () = assert!(VIEW_STORE_CAMPAIGN_FILE_LIMIT > NATIVE_STORE_CAMPAIGN_FILE_LIMIT);
const _: () = assert!(VIEW_STORE_CAMPAIGN_FILE_LIMIT < 1 << 30);

/// A store campaign image's file size limit: [`VIEW_STORE_CAMPAIGN_FILE_LIMIT`]
/// with slot views (`map-copy.alias` on), else
/// [`NATIVE_STORE_CAMPAIGN_FILE_LIMIT`]. [`cache_size_limit`] is a loose or
/// edited campaign's.
pub fn store_campaign_file_limit(slot_views: bool) -> u32 {
    if slot_views { VIEW_STORE_CAMPAIGN_FILE_LIMIT } else { NATIVE_STORE_CAMPAIGN_FILE_LIMIT }
}

/// Retail's multiplayer file limit: `0x214ed0`'s answer for type 1 and slot
/// 3's capacity in the slot table at `0x448f98`.
pub const RETAIL_MULTIPLAYER_FILE_LIMIT: u32 = 0x0500_0000;

/// The multiplayer file limit of our engine: the boot gives slot 3 this
/// capacity and the header validator answers it for type 1
/// (`game_core::campaign_cache`, docs/runtime/cache-slots.md "Native
/// multiplayer slot"). Under the validator's absolute `0x2080_0000`.
pub const NATIVE_MULTIPLAYER_FILE_LIMIT: u32 = 0x0c80_0000;

/// Slot 3's capacity when the store holds a multiplayer level: such a level
/// is built on open, so its size is not known at boot, and its imported
/// content (sounds, effects) can pass [`NATIVE_MULTIPLAYER_FILE_LIMIT`].
/// The validator's absolute bound, as for the campaign slots. Only a boot
/// with a store multiplayer level gives slot 3 this
/// (`game_core::campaign_cache`); every other boot keeps
/// [`NATIVE_MULTIPLAYER_FILE_LIMIT`].
pub const NATIVE_STORE_MULTIPLAYER_FILE_LIMIT: u32 = 0x2080_0000;

/// The main menu's file limit of our engine: slot 2's capacity and the
/// validator's type 2 answer, as for multiplayer. The main menu grows with
/// the multiplayer map list (one picture per slot,
/// docs/extensions/game/map-select.md "The slot list").
pub const NATIVE_MAINMENU_FILE_LIMIT: u32 = 0x0c80_0000;

/// A map file's size limit by cache type: the header validator `0x122870`
/// and its per-type limits at `0x214ed0`, with multiplayer at our engine's
/// [`NATIVE_MULTIPLAYER_FILE_LIMIT`] and the main menu at
/// [`NATIVE_MAINMENU_FILE_LIMIT`]. The shared maps keep retail's. A store
/// level's build passes its own ([`store_campaign_file_limit`],
/// [`NATIVE_STORE_MULTIPLAYER_FILE_LIMIT`]).
pub fn cache_size_limit(cache_type: crate::CacheType) -> Result<u64> {
    Ok(match cache_type {
        crate::CacheType::Campaign => 0x1180_0000,
        crate::CacheType::Multiplayer => NATIVE_MULTIPLAYER_FILE_LIMIT.into(),
        crate::CacheType::MainMenu => NATIVE_MAINMENU_FILE_LIMIT.into(),
        crate::CacheType::Shared => 0x0b40_0000,
        crate::CacheType::SinglePlayerShared => 0x2080_0000,
        crate::CacheType::Unknown(_) => {
            return Err(Error::Invalid("unknown cache type for editing"));
        }
    })
}

/// The largest total metadata size (header `+0x1c`: index, BSP space and
/// ordinary metadata) an append may produce for a cache type, on our
/// runtime's arena ([`max_metadata_size_for`] at [`crate::arena::GROWTH`]).
pub fn max_metadata_size(cache_type: crate::CacheType) -> Result<u32> {
    max_metadata_size_for(cache_type, crate::arena::GROWTH)
}

/// [`max_metadata_size`] on an arena grown by `growth`.
///
/// The loader (`0x1228f0`) takes `+0x1c` rounded up to a page from the low
/// end of the physical arena (`crate::arena`) and fails only when it would
/// cross the arena's high cursor (`0x12296c`); no constant bounds it. After
/// load, `0x12c1e0` gives every page left between the cursors to one pool,
/// so growth is taken from that pool. The bound is the largest total of any
/// retail map of the same type on the owner's disc (V), which that pool is
/// known to tolerate on a retail arena, plus `growth`, the pages the
/// runtime adds to the arena: the pool keeps at least retail's worst case.
/// A growth [`crate::arena::growth_refusal`] refuses is refused here. See
/// docs/formats/map/map-format.md, "Growing the metadata".
pub fn max_metadata_size_for(cache_type: crate::CacheType, growth: u32) -> Result<u32> {
    if let Some(why) = crate::arena::growth_refusal(growth) {
        return Err(Error::Invalid(why));
    }
    Ok(match cache_type {
        crate::CacheType::Multiplayer => multiplayer_metadata_bound(growth),
        other => retail_max_metadata_size(other)? + growth,
    })
}

/// The multiplayer bound on an arena grown by `growth`: the campaign's
/// (see [`MULTIPLAYER_METADATA_BOUND`]).
pub const fn multiplayer_metadata_bound(growth: u32) -> u32 {
    RETAIL_CAMPAIGN_METADATA + growth
}

/// The multiplayer tag-memory bound: the largest header `+0x1c` a
/// multiplayer map may grow to (`max_metadata_size(Multiplayer)`, which every
/// multiplayer check, the level sandbox and the kits read).
///
/// It is the campaign's bound: retail's largest campaign `+0x1c`
/// (`0xc24000`) plus the arena's growth ([`crate::arena::GROWTH`]). The
/// loader takes `+0x1c` from the low end of one arena and `0x12c1e0` gives
/// every page left to the pool, whatever the map's type. `memory.tags` on a
/// loaded riverworld (2026-12-10) reads that arena as `0x61000..0x3945000`
/// for a multiplayer map, the same arena a campaign loads into, so a
/// multiplayer map at the campaign's bound leaves the pool exactly what
/// retail's largest campaign left it: retail's worst case, measured, not
/// guessed. Snowbound under the halo3 sandbox needs `0xf2d000`
/// (docs/games/h3/notes/2026-12-09-snowbound-halo3-tag-memory.md).
pub const MULTIPLAYER_METADATA_BOUND: u32 = multiplayer_metadata_bound(crate::arena::GROWTH);

/// The largest `+0x1c` of any retail campaign map on the owner's disc (V).
const RETAIL_CAMPAIGN_METADATA: u32 = 0x00c2_4000;

/// The largest `+0x1c` of any retail multiplayer map on the owner's disc (V).
const RETAIL_MULTIPLAYER_METADATA: u32 = 0x0062_c000;

/// The largest `+0x1c` of any retail map of the type on the owner's disc
/// (V): the bound on a retail arena.
pub fn retail_max_metadata_size(cache_type: crate::CacheType) -> Result<u32> {
    Ok(match cache_type {
        crate::CacheType::Campaign => RETAIL_CAMPAIGN_METADATA,
        crate::CacheType::Multiplayer => RETAIL_MULTIPLAYER_METADATA,
        crate::CacheType::MainMenu => 0x001d_3000,
        crate::CacheType::Shared => 0x0044_5000,
        crate::CacheType::SinglePlayerShared => 0x0069_e000,
        crate::CacheType::Unknown(_) => {
            return Err(Error::Invalid("unknown cache type for editing"));
        }
    })
}
