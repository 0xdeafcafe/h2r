//! Opening a map (a file, a disc region or a store image) and saving
//! the edited scenario as a new `.map`.
//!
//! Saving goes through `map::writer::MapEditor`: the source streams through
//! unchanged except for the scenario patches from [`Scenario::changes`],
//! blocks that outgrew their source appended to the metadata (with the
//! header sizes that grow with it), and the header checksum at `+0x2d0`,
//! which the writer recomputes. With no edits the output is byte-identical
//! to the source.
use hostfs::{File, FileOps, Fs, OpenFlags, PathExt};
use crate::layout::BlockKind;
use crate::scenario::play_tags::PlayTags;
use crate::scenario::{Changes, GeometryChanges, Scenario, TagGrown, TagMove, TreeGrown};
use crate::{Error, Result};
use map::Map;
use map::writer::MapEditor;
use map::build::Block;
use std::io::{BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tags::decal_rows::{self, Row, StructureDecals};
use tags::geometry::TagView;
use tags::repo::StoreFile;
use tags::repo::skeleton::ImageFiles;

/// What serves a source in place of the disk: a level's immutable store
/// image, or a file system the caller has ([`MapSource::on`]). Comparing
/// sources never reads raw resources or scans the skeleton.
#[derive(Clone)]
pub struct StoreSource(Served);

#[derive(Clone)]
enum Served {
    Image(Arc<StoreFile>),
    Files(Arc<dyn Fs>),
}

impl std::fmt::Debug for StoreSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Served::Image(s) => f.debug_tuple("StoreSource").field(s).finish(),
            Served::Files(_) => f.write_str("StoreSource(files)"),
        }
    }
}

impl PartialEq for StoreSource {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Served::Image(a), Served::Image(b)) => {
                a.map() == b.map() && a.file_hash() == b.file_hash() && a.len() == b.len()
            }
            (Served::Files(a), Served::Files(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for StoreSource {}

/// A file, a region of an XISO or a level served from the tag store.
/// With a store level, `path` and `region` only locate the shared caches.
/// Resolved package `bytes` take precedence over any of these bases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapSource {
    pub path: PathBuf,
    /// `(offset, length)` inside `path`, or `None` for the whole file.
    pub region: Option<(u64, u64)>,
    pub bytes: Option<Arc<[u8]>>,
    pub store: Option<StoreSource>,
    /// Where the shared caches (`shared`, `mainmenu`, `single_player_shared`)
    /// are found when not beside the map itself: a disc image (their
    /// `/maps/`) or a directory of `.map` files. A Map Pack map leans on the
    /// Halo 2 disc's caches, not its own.
    pub shared: Option<PathBuf>,
}

/// A map's reader, with a cursor independent of every other reader.
pub enum MapReader {
    File(BufReader<File>),
    Memory(Cursor<Arc<[u8]>>),
    Store(StoreFile),
    Page(BufReader<PageFile>),
}

/// An open file of a caller's file system ([`MapSource::on`]).
pub struct PageFile(Box<dyn FileOps>);

impl Read for PageFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}
impl Seek for PageFile {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(pos)
    }
}

impl Read for MapReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::File(f) => f.read(buf),
            Self::Memory(m) => m.read(buf),
            Self::Store(s) => s.read(buf),
            Self::Page(f) => f.read(buf),
        }
    }
}
impl Seek for MapReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        match self {
            Self::File(f) => f.seek(pos),
            Self::Memory(m) => m.seek(pos),
            Self::Store(s) => s.seek(pos),
            Self::Page(f) => f.seek(pos),
        }
    }
}

impl MapSource {
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::region(path, None)
    }
    /// `length` bytes at `offset` in `path` (a map inside a disc image).
    pub fn region(path: impl Into<PathBuf>, region: Option<(u64, u64)>) -> Self {
        Self {
            path: path.into(),
            region,
            bytes: None,
            store: None,
            shared: None,
        }
    }
    /// The file at `path` of `fs`, with its shared caches beside it there:
    /// what the browser's disc worker and Studio's web build read a level
    /// from (docs/apps/studio-web/studio-crates.md, "Opening a map in a
    /// document"), on every target.
    pub fn on(fs: Arc<dyn Fs>, path: impl Into<PathBuf>) -> Self {
        Self { store: Some(StoreSource(Served::Files(fs))), ..Self::file(path) }
    }
    /// This source with its shared caches taken from `shared` (a disc image
    /// or a directory of maps).
    pub fn with_shared(mut self, shared: Option<PathBuf>) -> Self {
        self.shared = shared;
        self
    }
    /// Serve the local map from the store, keeping this location for
    /// shared resources. Each open shares the skeleton and extent index.
    pub fn with_store(mut self, file: StoreFile) -> Self {
        self.bytes = None;
        self.store = Some(StoreSource(Served::Image(Arc::new(file))));
        self
    }
    /// The opened map is the store image itself, with no package over it.
    pub fn is_store(&self) -> bool {
        self.store_file().is_some()
    }
    pub(crate) fn store_file(&self) -> Option<&StoreFile> {
        match &self.store.as_ref().filter(|_| self.bytes.is_none())?.0 {
            Served::Image(s) => Some(s.as_ref()),
            Served::Files(_) => None,
        }
    }
    /// The file system [`Self::on`] named, which its shared caches are on
    /// too.
    pub(crate) fn files(&self) -> Option<&Arc<dyn Fs>> {
        match &self.store.as_ref()?.0 {
            Served::Files(fs) => Some(fs),
            Served::Image(_) => None,
        }
    }
    /// The stem the game uses to find this image in the store.
    pub fn store_name(&self) -> Option<&str> {
        self.store_file().map(StoreFile::map)
    }
    /// The active store image's recorded SHA-256, without reading its raws.
    pub fn store_hash(&self) -> Option<&str> {
        self.store_file().map(StoreFile::file_hash)
    }
    /// The files of the store image this is, when it is a level built from
    /// the store and no map of the store's own.
    pub fn store_image(&self) -> Option<&ImageFiles> {
        self.store_file()?.image()
    }
    /// The map file this source is, whole and on the disk as it is.
    fn own_file(&self) -> Option<&Path> {
        (self.bytes.is_none() && self.store.is_none() && self.region.is_none()).then_some(self.path.as_path())
    }
    /// This source without its in-memory package layer.
    pub fn base(&self) -> Self {
        Self { bytes: None, ..self.clone() }
    }
    /// The entire source, including any saved tail records. Returns the
    /// reader and its (offset, length) within the backing file.
    pub fn reader_region(&self) -> Result<(MapReader, u64, u64)> {
        if let Some(b) = &self.bytes {
            return Ok((MapReader::Memory(Cursor::new(b.clone())), 0, b.len() as u64));
        }
        match self.store.as_ref().map(|s| &s.0) {
            Some(Served::Image(s)) => return Ok((MapReader::Store(s.reader()), 0, s.len())),
            Some(Served::Files(fs)) => {
                let file = fs.open(&self.path, OpenFlags { read: true, ..OpenFlags::default() })?;
                let (at, len) = match self.region {
                    Some(r) => r,
                    None => (0, file.len()?),
                };
                return Ok((MapReader::Page(BufReader::new(PageFile(file))), at, len));
            }
            None => {}
        }
        let file = File::open(&self.path)?;
        let (at, len) = match self.region {
            Some(r) => r,
            None => (0, file.metadata()?.len()),
        };
        Ok((MapReader::File(BufReader::new(file)), at, len))
    }
    /// Materialise the unedited base only when a caller needs all bytes.
    pub fn read_base(&self) -> Result<Vec<u8>> {
        let (mut f, at, len) = self.base().reader_region()?;
        let len = usize::try_from(len).map_err(|_| Error::Save("map too large"))?;
        f.seek(SeekFrom::Start(at))?;
        let mut out = vec![0; len];
        f.read_exact(&mut out)?;
        Ok(out)
    }
    /// The map, without the areas record a save of ours appended to its
    /// tail (`game_markers::record`): the editor sees the map it patches,
    /// and [`Self::areas`] reads the record.
    pub fn open(&self) -> Result<Map<MapReader>> {
        self.open_with(|r| r)
    }
    /// [`Self::open`] with its reader wrapped by `wrap` (boxed as a
    /// reader that takes a trait object: game-render's `NativeMap`).
    pub fn open_with<R: Read + Seek>(&self, wrap: impl FnOnce(MapReader) -> R) -> Result<Map<R>> {
        let (mut reader, base, len) = self.reader_region()?;
        let kept = len - tail_len(&mut reader, base, len);
        Ok(Map::from_region(wrap(reader), base, kept)?)
    }
    /// The areas the map was saved with (`game_markers::record`): the
    /// record at the end of its file, or none.
    pub fn areas(&self) -> Result<Vec<game_markers::record::Row>> {
        let (mut reader, base, len) = self.reader_region()?;
        let found = game_markers::record::read_tail(&mut Region {
            inner: &mut reader,
            base,
            len,
            at: 0,
        });
        Ok(found
            .map_err(|e| Error::Declined(e.to_string()))?
            .unwrap_or_default())
    }
    /// The maps under `/maps/` in an XISO, by name (no `.map`).
    pub fn disc_maps(iso: &Path) -> Result<Vec<(String, MapSource)>> {
        let mut x = xiso_open(iso)?;
        let partition = x.partition_offset();
        let entries = x
            .entries()
            .map_err(|_| Error::Save("cannot list the disc"))?;
        Ok(entries
            .into_iter()
            .filter(|e| !e.is_dir)
            .filter_map(|e| {
                let lower = e.path.to_ascii_lowercase();
                let rest = lower
                    .strip_prefix("/maps/")
                    .or_else(|| lower.strip_prefix("maps/"))?;
                let name = rest.strip_suffix(".map")?;
                if name.contains('/') {
                    return None;
                }
                let start = e.path.len() - 4 - name.len();
                Some((
                    e.path[start..e.path.len() - 4].to_owned(),
                    MapSource::region(
                        iso,
                        Some((
                            partition + u64::from(e.sector) * xiso::SECTOR,
                            u64::from(e.size),
                        )),
                    ),
                ))
            })
            .collect())
    }
}

fn xiso_open(iso: &Path) -> Result<xiso::Xiso<BufReader<File>>> {
    xiso::Xiso::open(BufReader::new(File::open(iso)?)).map_err(|_| Error::Save("not an XISO image"))
}

/// `len` bytes at `base` of `inner`, read as a file of their own.
struct Region<'a, R> {
    inner: &'a mut R,
    base: u64,
    len: u64,
    at: u64,
}
impl<R: Read + Seek> Read for Region<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.len.saturating_sub(self.at);
        let n = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        self.inner.seek(SeekFrom::Start(self.base + self.at))?;
        let got = self.inner.read(&mut buf[..n])?;
        self.at += got as u64;
        Ok(got)
    }
}
impl<R: Read + Seek> Seek for Region<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.at.checked_add_signed(d),
        };
        self.at = at.ok_or_else(|| std::io::Error::other("seek before the start"))?;
        Ok(self.at)
    }
}

/// The bytes of the records of a map's tail (the areas record and the
/// Forge record, `game_markers::record::TAIL_ENDS`) with their trailers, at
/// the end of the `len` bytes at `base` of `r`: none (0) when the file has
/// no trailer.
fn tail_len<R: Read + Seek>(r: &mut R, base: u64, len: u64) -> u64 {
    let mut region = Region { inner: r, base, len, at: 0 };
    game_markers::record::tail_len(&mut region, len)
}

/// What a save reads of a [`Scenario`], taken at one moment: the scenario
/// tag it was read from, its changes and its areas record. It owns its
/// bytes and no more of the document, so a worker thread can write a
/// preview copy while the document goes on being edited. Two snapshots of
/// one map are equal when they write the same bytes from the same source.
#[derive(Debug, PartialEq, Eq)]
pub struct PreviewSnapshot {
    tag: map::TagId,
    address: u32,
    size: u32,
    changes: Changes,
    /// The decals the scenario lost and the ones it gained, which the
    /// structures they are in list too.
    decals: (Vec<Row>, Vec<Row>),
    area_record: Option<Vec<u8>>,
    /// Tags the copy adds to the map's ([`Scenario::set_play_tags`]).
    tags: Option<PlayTags>,
}

impl PreviewSnapshot {
    /// What a play copy holds: the scenario with the tags a package has yet
    /// to add built into the copy, and without its placements of those that
    /// are not ([`Scenario::playable`]).
    pub fn new(scenario: &Scenario) -> Self {
        match scenario.playable() {
            Ok(Some(playable)) => Self::whole(&playable).with_tags(&playable),
            // One that cannot leave them out is refused when it is written.
            Ok(None) | Err(_) => Self::whole(scenario),
        }
    }

    /// Everything the scenario changes, for a map that is kept.
    fn whole(scenario: &Scenario) -> Self {
        Self::of(scenario, scenario.changes())
    }

    /// A copy only to look at, with the Modeling and Textures tools' edits
    /// as they stand in place of the ones last handed to the save. The
    /// scenario keeps its own.
    pub fn showing(scenario: &Scenario, geometry: &GeometryChanges, bitmap: &GeometryChanges) -> Self {
        match scenario.playable() {
            Ok(Some(playable)) => Self::of(&playable, playable.changes_with(geometry, bitmap)).with_tags(&playable),
            Ok(None) | Err(_) => Self::of(scenario, scenario.changes_with(geometry, bitmap)),
        }
    }

    fn of(scenario: &Scenario, changes: Changes) -> Self {
        Self {
            tag: scenario.tag,
            address: scenario.address,
            size: scenario.size,
            changes,
            decals: decals_changed(scenario),
            area_record: scenario.area_record(),
            tags: None,
        }
    }

    /// The copy with these writes as well: pictures it shows in other
    /// colours, that no tool has open.
    #[must_use]
    pub fn with_pictures(mut self, pictures: GeometryChanges) -> Self {
        self.changes.patches.extend(pictures.patches);
        self.changes.raw_patches.extend(pictures.raw_patches);
        self.changes.raw_appends.extend(pictures.raw_appends);
        self
    }

    fn with_tags(mut self, playable: &Scenario) -> Self {
        self.tags = playable.play_tags().cloned();
        self
    }

    /// The tags the copy adds, built on `source`.
    fn build_tags(&self, source: &MapSource) -> Result<Vec<Block>> {
        let Some(tags) = &self.tags else { return Ok(Vec::new()) };
        let blocks = (tags.build)(source).map_err(|why| Error::Declined(format!("building the level's new tags: {why}")))?;
        if blocks.len() != tags.tags.len() {
            return Err(Error::Save("the level's new tags were not all built"));
        }
        Ok(blocks)
    }

    /// Write the copy to `out` as [`save_preview`] does: the bytes of a
    /// save, renamed into place without waiting for durable storage.
    pub fn write(&self, source: &MapSource, out: &Path) -> Result<u64> {
        self.write_like(source, out, None)
    }

    /// [`Self::write`], sharing on the disk what the copy has in common with
    /// `like`, an earlier copy, or with the source when that is a map file
    /// of its own (`save/over.rs`). The bytes are the same whatever `like`
    /// holds.
    pub fn write_like(&self, source: &MapSource, out: &Path, like: Option<&Path>) -> Result<u64> {
        let like = like.filter(|p| p.fs_is_file()).or_else(|| source.own_file());
        write_file(source, self, out, like, false)
    }
}

/// The decal rows of the source `scenario` lacks, and the ones it adds.
fn decals_changed(scenario: &Scenario) -> (Vec<Row>, Vec<Row>) {
    let block = scenario.block(BlockKind::Decals);
    let row = |b: &[u8]| Row::try_from(b).ok();
    let was: Vec<Row> = block.source_entries().iter().filter_map(|b| row(b)).collect();
    let now: Vec<Row> = (0..block.len()).filter_map(|i| row(block.entry(i)?)).collect();
    decal_rows::changed(&was, &now)
}

/// What a structure lists of the decals after a change.
struct DecalWrite {
    space: map::AddressSpace,
    /// The address of the rows' `(count, address)` pair.
    pair: u32,
    /// Where they are, and how many fit there.
    home: (u32, usize),
    rows: Vec<Row>,
    /// Each cluster's words of them that changed, by address.
    runs: Vec<(u32, [u8; 4])>,
}

/// The structures' lists after `(gone, new)`: the game makes a level's
/// decals from those, not from the scenario's.
fn decal_writes<R: Read + Seek>(map: &mut Map<R>, (gone, new): &(Vec<Row>, Vec<Row>)) -> Result<Vec<DecalWrite>> {
    if gone.is_empty() && new.is_empty() {
        return Ok(Vec::new());
    }
    let mut laid = vec![false; new.len()];
    let mut out = Vec::new();
    let structures: Vec<_> = map
        .tags()
        .iter()
        .filter(|t| t.group.0 == *b"sbsp")
        .filter_map(|t| Some((t.id, t.location?)))
        .collect();
    for (id, at) in structures {
        let bytes = decal_rows::read_structure(map, id)?;
        let view = TagView::new(&bytes, at.address);
        let mut decals = StructureDecals::read(&view)
            .map_err(|e| Error::Declined(format!("a structure of the level does not take its decals: {e}")))?;
        if !decals.change(gone, new, &mut laid) {
            continue;
        }
        let word = |field: usize| -> Result<u32> {
            let bytes = view.at(field, 4)?;
            Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };
        let clusters = word(decal_rows::CLUSTERS_FIELD + 4)?;
        let runs = decals.moved_runs(&view)?;
        let runs = runs.into_iter().map(|(at, run)| (clusters + at as u32, run)).collect();
        out.push(DecalWrite {
            space: at.space,
            pair: at.address + decal_rows::FIELD as u32,
            home: (word(decal_rows::FIELD + 4)?, word(decal_rows::FIELD)? as usize),
            rows: decals.rows(),
            runs,
        });
    }
    Ok(out)
}

/// Puts tag `m` that grew (a bitmap with images or sequences added) in the
/// map: its raw blocks first, their pointers written into the copy, then the
/// copy at the end of the metadata with its block pointers rebased to where
/// it lands, and the tag's index entry pointed at it.
pub fn move_tag<R: Read + Seek>(editor: &mut MapEditor<'_, R>, m: &TagMove) -> Result<()> {
    let mut bytes = m.bytes.clone();
    for r in &m.raw {
        let word = editor.append_raw(&r.bytes, r.align)?.encode().to_le_bytes();
        let at = r.pointer as usize;
        bytes
            .get_mut(at..at + 4)
            .ok_or(Error::Save("a moved tag's raw pointer is past its bytes"))?
            .copy_from_slice(&word);
    }
    let address = editor.next_metadata_address(16)?;
    for &o in &m.rebase {
        let at = o as usize;
        let w = bytes
            .get_mut(at..at + 4)
            .ok_or(Error::Save("a moved tag's block pointer is past its bytes"))?;
        let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        w.copy_from_slice(&v.wrapping_add(address).to_le_bytes());
    }
    let at = editor.append_metadata(&bytes, 16)?;
    if at != address {
        return Err(Error::Save(
            "a moved tag did not land where it was laid out",
        ));
    }
    let size =
        u32::try_from(bytes.len()).map_err(|_| Error::Save("a moved tag is too large"))?;
    editor.move_tag(m.tag, at, size)?;
    Ok(())
}

/// Puts blocks that outgrew their source at the end of the metadata, their
/// root pairs pointed there. One of `trees` is written whole with its nested
/// blocks (the encounter editor's squads or zones, another tag's block that
/// holds blocks): laid out where it will land, its nested pairs rebased to
/// there.
pub fn put_grown<R: Read + Seek>(editor: &mut MapEditor<'_, R>, grown: &[TagGrown], trees: &[TreeGrown]) -> Result<()> {
    for g in grown {
        let at = editor.append_metadata(&g.bytes, 16)?;
        let mut pair = g.count.to_le_bytes().to_vec();
        pair.extend_from_slice(&at.to_le_bytes());
        editor.patch_metadata(g.root, &pair)?;
    }
    for g in trees {
        let address = editor.next_metadata_address(16)?;
        let mut bytes = g.bytes.clone();
        for &o in &g.rebase {
            let at = o as usize;
            let w = bytes
                .get_mut(at..at + 4)
                .ok_or(Error::Save("a grown block's nested pointer is past its bytes"))?;
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            w.copy_from_slice(&v.wrapping_add(address).to_le_bytes());
        }
        let at = editor.append_metadata(&bytes, 16)?;
        if at != address {
            return Err(Error::Save("a grown block did not land where it was laid out"));
        }
        let mut pair = g.count.to_le_bytes().to_vec();
        pair.extend_from_slice(&at.to_le_bytes());
        editor.patch_metadata(g.root, &pair)?;
    }
    Ok(())
}

/// Stream `map` with the scenario's patches applied into `out` (at its
/// current position), with the checksum repaired. Returns the bytes written.
pub fn write_patched<R: Read + Seek>(
    map: &mut Map<R>,
    scenario: &Scenario,
    out: &mut (impl Write + Seek),
) -> Result<u64> {
    write_snapshot(map, &PreviewSnapshot::whole(scenario), &[], out)
}

fn write_snapshot<R: Read + Seek>(
    map: &mut Map<R>,
    scenario: &PreviewSnapshot,
    new_tags: &[Block],
    out: &mut (impl Write + Seek),
) -> Result<u64> {
    let current = map.scenario().ok_or(Error::Save("map has no scenario"))?;
    let loc = current
        .location
        .ok_or(Error::Save("scenario has no payload"))?;
    if current.id != scenario.tag || loc.address != scenario.address || loc.size != scenario.size {
        return Err(Error::Save("the scenario was read from a different map"));
    }
    let changes = &scenario.changes;
    // A geometry edit that cannot be written refuses the whole save,
    // before anything is written (docs/tools/mesh-edit/modeling.md, "Rules and
    // limits").
    if let Some(reason) = &changes.geometry_refusal {
        return Err(Error::Declined(format!("geometry: {reason}")));
    }
    if let Some(reason) = &changes.bitmap_refusal {
        return Err(Error::Declined(format!("bitmap: {reason}")));
    }
    if let Some(reason) = &changes.sound_refusal {
        return Err(Error::Declined(format!("sound: {reason}")));
    }
    if let Some(reason) = &changes.level_refusal {
        return Err(Error::Declined(reason.clone()));
    }
    let decals = decal_writes(map, &scenario.decals)?;
    let metadata = map.metadata_space();
    let first = map.strings().len();
    let mut editor = map.edit();
    // New string IDs first: the patches already hold their values.
    for (k, s) in changes.strings.iter().enumerate() {
        let id = editor.add_string(s)?;
        if id & 0x00ff_ffff != (first + k) as u32 {
            return Err(Error::Save(
                "a new string ID did not get the index it was given",
            ));
        }
    }
    // Then the new tags: the palettes already name them by the ids the
    // map's next index slots give (`Scenario::playable`).
    let named = scenario.tags.iter().flat_map(|t| &t.tags);
    for (n, ((group, path), block)) in named.zip(new_tags).enumerate() {
        let id = editor.add_tag(*group, path, block)?;
        if id.index() != editor.source().index_slots() as usize + n {
            return Err(Error::Save("a new tag did not get the slot it was given"));
        }
    }
    // A tag written whole to a new place leaves its old bytes dead: a
    // patch there would be lost, so it refuses the save by name.
    for m in &changes.tag_moves {
        let loc = editor
            .source()
            .tag(m.tag)?
            .location
            .ok_or(Error::Save("a moved tag has no payload"))?;
        let (lo, hi) = (
            u64::from(loc.address),
            u64::from(loc.address) + u64::from(loc.size),
        );
        if changes.patches.iter().any(|(a, b)| {
            let (a, e) = (u64::from(*a), u64::from(*a) + b.len() as u64);
            a < hi && lo < e
        }) {
            return Err(Error::Declined(format!(
                "{:#010x} is written whole to a new place, and another edit patches its old bytes: save that edit first",
                m.tag.0
            )));
        }
    }
    for (address, bytes) in &changes.patches {
        editor.patch_metadata(*address, bytes)?;
    }
    for patch in &changes.bsp_patches {
        editor.patch_bsp(patch.space, patch.address, &patch.bytes)?;
    }
    for patch in &changes.raw_patches {
        editor.patch_raw(patch.block, patch.block_size, patch.offset, &patch.bytes)?;
    }
    // A grown section's block goes before the tag index (the index and
    // metadata follow it), and its owner's pointer word names it; the old
    // block stays as dead data.
    for a in &changes.raw_appends {
        let word = editor.append_raw(&a.bytes, a.align)?.encode().to_le_bytes();
        match a.pointer_space {
            None => editor.patch_metadata(a.pointer_address, &word)?,
            Some(space) => editor.patch_bsp(space, a.pointer_address, &word)?,
        }
    }
    // Never written without: a map with no room for it is refused.
    if changes.from_disc {
        editor.append_raw(&content::disc_mark::MARK, 16)?;
    }
    // A block that outgrew its source goes to the end of the metadata, and
    // its root pair points there; the old elements stay as dead data.
    for g in &changes.grown {
        let at = editor.append_metadata(&g.bytes, 16)?;
        let mut pair = g.count.to_le_bytes().to_vec();
        pair.extend_from_slice(&at.to_le_bytes());
        editor.patch_metadata(g.root, &pair)?;
    }
    put_grown(&mut editor, &changes.tag_grown, &changes.tree_grown)?;
    // The Modeling tool's grown blocks (a level's collision with a solid
    // added): the copy in the ordinary metadata, the pair wherever its tag
    // is, a structure BSP's region included.
    for g in &changes.geometry_grown {
        let at = editor.append_metadata(&g.bytes, g.align)?;
        let mut pair = g.count.to_le_bytes().to_vec();
        pair.extend_from_slice(&at.to_le_bytes());
        match g.pair_space {
            None => editor.patch_metadata(g.pair, &pair)?,
            Some(space) => editor.patch_bsp(space, g.pair, &pair)?,
        }
    }
    // The structures' own lists of the decals. What an earlier save moved
    // to the ordinary metadata is written there.
    for d in &decals {
        let mut put = |at: u32, bytes: &[u8]| match metadata.filter(|m| at >= m.virtual_base) {
            Some(_) => editor.patch_metadata(at, bytes),
            None => editor.patch_bsp(d.space, at, bytes),
        };
        for (at, run) in &d.runs {
            put(*at, run)?;
        }
        let bytes = d.rows.concat();
        let (home, room) = d.home;
        let at = if d.rows.len() <= room {
            if !bytes.is_empty() {
                put(home, &bytes)?;
            }
            home
        } else {
            editor.append_metadata(&bytes, 16)?
        };
        let mut pair = (d.rows.len() as u32).to_le_bytes().to_vec();
        pair.extend_from_slice(&at.to_le_bytes());
        editor.patch_bsp(d.space, d.pair, &pair)?;
    }
    for m in &changes.tag_moves {
        move_tag(&mut editor, m)?;
    }
    let mut written = editor.write_to(out)?;
    // The areas go at the very end, outside the map the engine reads
    // (`game_markers::record`), and are read again at the next open.
    if let Some(record) = &scenario.area_record {
        out.write_all(record)?;
        written += record.len() as u64;
    }
    Ok(written)
}

/// Save to `out`, never over the source file. Writes a sibling temporary
/// file, syncs it and renames it into place, so a failed save leaves `out`
/// as it was.
pub fn save_as(source: &MapSource, scenario: &Scenario, out: &Path) -> Result<u64> {
    write_file(source, &PreviewSnapshot::whole(scenario), out, None, true)
}

/// [`save_as`] for a copy that can be written again from the document (a
/// play or reload copy). Flush and rename the same bytes without waiting
/// for durable storage. Never for a map the user keeps: tags a package has
/// yet to add are built into it, or their placements left out
/// ([`Scenario::playable`]).
pub fn save_preview(source: &MapSource, scenario: &Scenario, out: &Path) -> Result<u64> {
    PreviewSnapshot::new(scenario).write(source, out)
}

/// Refuse a save whose destination, one of `to`, is the source map.
pub fn refuse_source(source: &MapSource, to: &[&Path]) -> Result<()> {
    match source.path.fs_canonicalize() {
        Ok(from) if to.iter().any(|p| p.fs_canonicalize().is_ok_and(|p| p == from)) => {
            Err(Error::Save("refusing to overwrite the source map"))
        }
        _ => Ok(()),
    }
}

/// The temporary file `tmp`, made by the caller as `file`: over a clone of
/// `like` where the file system has one, else written whole.
fn write_out(
    map: &mut Map<MapReader>,
    scenario: &PreviewSnapshot,
    new_tags: &[Block],
    file: File,
    like: Option<(&Path, &Path)>,
) -> Result<(File, u64)> {
    #[cfg(unix)]
    let file = match like {
        None => file,
        Some((like, tmp)) => match over::cloned(like, tmp) {
            Some(clone) => {
                let mut w = BufWriter::new(over::Over::new(clone)?);
                let n = write_snapshot(map, scenario, new_tags, &mut w)?;
                let over = w.into_inner().map_err(|e| e.into_error())?;
                return Ok((over.finish(n)?, n));
            }
            None => File::create(tmp)?,
        },
    };
    #[cfg(not(unix))]
    let _ = like;
    let mut w = BufWriter::new(file);
    let n = write_snapshot(map, scenario, new_tags, &mut w)?;
    Ok((w.into_inner().map_err(|e| e.into_error())?, n))
}

fn write_file(
    source: &MapSource,
    scenario: &PreviewSnapshot,
    out: &Path,
    like: Option<&Path>,
    sync: bool,
) -> Result<u64> {
    let mut name = out
        .file_name()
        .ok_or(Error::Save("output has no file name"))?
        .to_owned();
    name.push(".partial");
    let mut tmp = out.with_file_name(&name);
    // Neither the destination nor the temporary file may be the source.
    refuse_source(source, &[out, &tmp])?;
    let new_tags = scenario.build_tags(source)?;
    let mut map = source.open()?;
    // A sibling may be a link or another writer's work. Only clean up
    // a file we created. Most map data already arrives in 1 MiB chunks,
    // large enough to go straight through the standard buffer.
    let file = match File::create_new(&tmp) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            name.push(format!(".{}.{}", hostfs::tmp_id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            tmp = out.with_file_name(name);
            File::create_new(&tmp)?
        }
        Err(e) => return Err(e.into()),
    };
    let result = (|| {
        let like = like.map(|like| (like, tmp.as_path()));
        let (file, n) = write_out(&mut map, scenario, &new_tags, file, like)?;
        if sync {
            file.sync_all()?;
        }
        drop(file);
        hostfs::rename(&tmp, out)?;
        Ok(n)
    })();
    if result.is_err() {
        let _ = hostfs::remove_file(&tmp);
    }
    result
}

pub mod carry;
#[cfg(unix)]
mod over;

#[cfg(test)]
#[path = "save_tests.rs"]
mod tests;
