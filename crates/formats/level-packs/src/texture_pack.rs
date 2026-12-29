//! The texture pack (`.h2tp`): the maps a BSP's native Halo 3 materials
//! read, outside the built map (docs/games/h3/materials.md, "The texture
//! pack").
//!
//! A stored Halo 3 shader names its maps by a 64-bit key
//! (`h3_tags::shader::map_key`). The pack is an index from that key to the
//! map's layout and the hash of its pixels; the pixels are a raw file of
//! the store, `<data>/tags/raw/<hh>/<sha256>` (docs/formats/tags/tag-repo.md),
//! so a map that several BSPs, levels or source BSPs read is on disk once.
//! The game reads the pack beside the map, so the map's cache budget
//! carries none of them.
//!
//! Index file, little-endian: the magic [`MAGIC`], the version (u32), the
//! structure checksum of the BSP (u32), the texture count (u32), then per
//! texture [`ENTRY_LEN`] bytes: its key (u64), width and height (u32
//! each), [`Format`] (u8), [`Curve`] (u8), level count (u8), a zero byte
//! and the SHA-256 of its pixels (32 bytes). The pixels: every level,
//! level 0 first, tight; level `m` is `max(1, size >> m)` on each side, as
//! rows of texels ([`Format::Rgba8`]) or of 4x4 blocks.
//!
//! The raw prune (`tags::repo::prune`) counts every pack's hashes as
//! named.

use hostfs as fs;
use hostfs::PathExt as _;
use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use content_hash::{Hasher, Sha256};

use crate::relight::sun_directory;

/// The first four bytes of a pack.
pub const MAGIC: [u8; 4] = *b"H2TP";
/// The layout this code writes and reads.
pub const VERSION: u32 = 2;
/// The directory under the data root that holds the packs.
pub const DIRECTORY: &str = "materials";
/// A pack's file name in its BSP's directory.
pub const FILE: &str = "textures.h2tp";
/// The bytes of the index's header.
pub const HEADER_LEN: usize = 16;
/// The bytes of one texture's index entry.
pub const ENTRY_LEN: usize = 52;
/// Where in an entry the pixels' hash starts.
pub const HASH_AT: usize = 20;

const MAX_LEVELS: usize = 16;
const MAX_SIDE: u32 = 1 << 14;

/// The pack of `map`'s BSP `bsp`: `<data>/materials/<map>-bsp<N>/textures.h2tp`.
pub fn path_for(data_root: &Path, map: &str, bsp: u16) -> PathBuf {
    data_root.join(DIRECTORY).join(sun_directory(map, bsp)).join(FILE)
}

/// The store's raw files under `data_root`: `<data>/tags/raw`, where a
/// pack's pixels are.
pub fn raw_dir(data_root: &Path) -> PathBuf {
    content::store::tags_root(data_root).join("raw")
}

/// The raw file of `hash` under `raws` ([`raw_dir`]): `<hh>/<hash>`, the
/// tag store's layout.
pub fn raw_path(raws: &Path, hash: &Sha256) -> PathBuf {
    let hex = hash.to_string();
    raws.join(&hex[..2]).join(hex)
}

/// The raw folder of the pack at `path` (`<data>/materials/<dir>/<file>`).
fn raws_of(path: &Path) -> Result<PathBuf, PackError> {
    let data = path.parent().and_then(Path::parent).and_then(Path::parent);
    data.map(raw_dir).ok_or_else(|| invalid(format!("{}: not under <data>/{DIRECTORY}/<bsp>/", path.display())))
}

/// How a texture's levels are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Four bytes a texel: red, green, blue, alpha.
    Rgba8 = 0,
    /// BC1 (DXT1) blocks, 8 bytes.
    Bc1 = 1,
    /// BC2 (DXT3) blocks, 16 bytes.
    Bc2 = 2,
    /// BC3 (DXT5) blocks, 16 bytes.
    Bc3 = 3,
    /// BC5 (Halo 3's DXN) blocks, 16 bytes: x in red, y in green.
    Bc5 = 4,
}

impl Format {
    pub fn from_raw(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Rgba8,
            1 => Self::Bc1,
            2 => Self::Bc2,
            3 => Self::Bc3,
            4 => Self::Bc5,
            _ => return None,
        })
    }

    /// The bytes a level of `width` x `height` takes.
    pub fn level_len(self, width: u32, height: u32) -> usize {
        let blocks = width.div_ceil(4) as usize * height.div_ceil(4) as usize;
        match self {
            Self::Rgba8 => width as usize * height as usize * 4,
            Self::Bc1 => blocks * 8,
            Self::Bc2 | Self::Bc3 | Self::Bc5 => blocks * 16,
        }
    }
}

/// How the texture fetch turns a stored colour to linear: Halo 3's
/// `bitm` curve, which the fetch constant's gamma follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Curve {
    /// As stored.
    Linear = 0,
    /// Squared (`xrgb_gamma_about_2_0`, `gamma_2_0`).
    Gamma2 = 1,
    /// The sRGB curve.
    Srgb = 2,
}

impl Curve {
    pub fn from_raw(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Linear,
            1 => Self::Gamma2,
            2 => Self::Srgb,
            _ => return None,
        })
    }
}

/// One map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    pub curve: Curve,
    /// Level 0 first.
    pub levels: Vec<Vec<u8>>,
}

/// A pack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    /// The structure checksum of the BSP whose materials name the maps.
    pub structure_checksum: u32,
    pub textures: Vec<Texture>,
}

/// Why a pack does not read.
#[derive(Debug)]
pub enum PackError {
    Io(io::Error),
    BadMagic,
    Version(u32),
    Invalid(String),
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::BadMagic => f.write_str("not a texture pack"),
            Self::Version(v) => write!(f, "texture pack version {v}, this build reads {VERSION}"),
            Self::Invalid(why) => write!(f, "texture pack: {why}"),
        }
    }
}

impl std::error::Error for PackError {}

impl From<io::Error> for PackError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

fn invalid(why: impl Into<String>) -> PackError {
    PackError::Invalid(why.into())
}

impl Texture {
    /// Checks the sizes: a side of 1 to 16384, 1 to 16 levels, each its
    /// level's length.
    fn check(&self) -> Result<(), PackError> {
        if !(1..=MAX_SIDE).contains(&self.width) || !(1..=MAX_SIDE).contains(&self.height) {
            return Err(invalid(format!("{:#x}: size {}x{}", self.key, self.width, self.height)));
        }
        if self.levels.is_empty() || self.levels.len() > MAX_LEVELS {
            return Err(invalid(format!("{:#x}: {} levels", self.key, self.levels.len())));
        }
        for (m, l) in self.levels.iter().enumerate() {
            let (w, h) = self.level_size(m);
            if l.len() != self.format.level_len(w, h) {
                return Err(invalid(format!("{:#x} level {m}: {} bytes, {w}x{h} {:?} is {}", self.key, l.len(), self.format, self.format.level_len(w, h))));
            }
        }
        Ok(())
    }

    /// Level `m`'s width and height.
    pub fn level_size(&self, m: usize) -> (u32, u32) {
        ((self.width >> m).max(1), (self.height >> m).max(1))
    }

    /// One level as RGBA8 rows, as stored (no curve applied).
    pub fn rgba_level(&self, mip: usize) -> Option<Vec<u8>> {
        let pixels = self.levels.get(mip)?;
        let (width, height) = self.level_size(mip);
        Some(decode(self.format, width, height, pixels))
    }

    /// Every level as RGBA8 rows, as stored (no curve applied).
    pub fn rgba_levels(&self) -> Vec<Vec<u8>> {
        self.levels
            .iter()
            .enumerate()
            .map(|(m, l)| {
                let (w, h) = self.level_size(m);
                decode(self.format, w, h, l)
            })
            .collect()
    }

    /// The bytes the texture takes.
    pub fn bytes(&self) -> usize {
        self.levels.iter().map(Vec::len).sum()
    }
}


impl Texture {
    /// The SHA-256 of the pixels: every level, level 0 first.
    pub fn pixel_hash(&self) -> Sha256 {
        let mut h = Hasher::default();
        for l in &self.levels {
            h.update(l);
        }
        h.finish()
    }

    fn entry(&self, hash: &Sha256) -> Entry {
        Entry {
            key: self.key,
            width: self.width,
            height: self.height,
            format: self.format,
            curve: self.curve,
            levels: self.levels.len(),
            hash: *hash,
        }
    }
}

/// The levels of a stacked texture from per-slice base levels `slices`
/// (each `side` x `side` RGBA8): level 0 the slices stacked down, then each
/// smaller level the 2x2 box mean of the one before, per slice, down to one
/// texel a slice (`water_pack::Layout`).
pub fn stacked(side: u32, slices: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut levels = vec![slices.concat()];
    let mut cur: Vec<Vec<u8>> = slices.to_vec();
    let mut s = side as usize;
    while s > 1 {
        let h = s / 2;
        cur = cur
            .iter()
            .map(|sl| {
                let mut o = vec![0u8; h * h * 4];
                for y in 0..h {
                    for x in 0..h {
                        for c in 0..4 {
                            let at = |yy: usize, xx: usize| u32::from(sl[(yy * s + xx) * 4 + c]);
                            let sum = at(2 * y, 2 * x) + at(2 * y, 2 * x + 1) + at(2 * y + 1, 2 * x) + at(2 * y + 1, 2 * x + 1);
                            o[(y * h + x) * 4 + c] = ((sum + 2) / 4) as u8;
                        }
                    }
                }
                o
            })
            .collect();
        s = h;
        levels.push(cur.concat());
    }
    levels
}

/// One texture of an index: its layout and the hash of its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    pub curve: Curve,
    /// Level count, 1 to 16.
    pub levels: usize,
    pub hash: Sha256,
}

impl Entry {
    /// Level `m`'s width and height.
    fn level_size(&self, m: usize) -> (u32, u32) {
        ((self.width >> m).max(1), (self.height >> m).max(1))
    }

    /// The bytes of the pixels: every level's.
    pub fn pixel_len(&self) -> usize {
        (0..self.levels)
            .map(|m| {
                let (w, h) = self.level_size(m);
                self.format.level_len(w, h)
            })
            .sum()
    }

    /// The texture from its pixels, which must be [`Entry::pixel_len`]
    /// bytes.
    fn texture(&self, pixels: &[u8]) -> Result<Texture, PackError> {
        if pixels.len() != self.pixel_len() {
            return Err(invalid(format!("{:#x}: raw {} holds {} bytes, the layout {}", self.key, self.hash, pixels.len(), self.pixel_len())));
        }
        let mut levels = Vec::with_capacity(self.levels);
        let mut at = 0;
        for m in 0..self.levels {
            let (w, h) = self.level_size(m);
            let len = self.format.level_len(w, h);
            levels.push(pixels[at..at + len].to_vec());
            at += len;
        }
        Ok(Texture { key: self.key, width: self.width, height: self.height, format: self.format, curve: self.curve, levels })
    }

    fn write_to(self, b: &mut Vec<u8>) {
        b.extend_from_slice(&self.key.to_le_bytes());
        b.extend_from_slice(&self.width.to_le_bytes());
        b.extend_from_slice(&self.height.to_le_bytes());
        b.extend_from_slice(&[self.format as u8, self.curve as u8, self.levels as u8, 0]);
        b.extend_from_slice(&self.hash.0);
    }

    fn parse(b: &[u8; ENTRY_LEN]) -> Result<Self, PackError> {
        let key = u64::from_le_bytes(b[..8].try_into().unwrap());
        let width = u32::from_le_bytes(b[8..12].try_into().unwrap());
        let height = u32::from_le_bytes(b[12..16].try_into().unwrap());
        let format = Format::from_raw(b[16]).ok_or_else(|| invalid(format!("{key:#x}: format {}", b[16])))?;
        let curve = Curve::from_raw(b[17]).ok_or_else(|| invalid(format!("{key:#x}: curve {}", b[17])))?;
        let levels = usize::from(b[18]);
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) || !(1..=MAX_LEVELS).contains(&levels) {
            return Err(invalid(format!("{key:#x}: size {width}x{height} with {levels} levels")));
        }
        let hash = Sha256(b[HASH_AT..].try_into().unwrap());
        Ok(Self { key, width, height, format, curve, levels, hash })
    }
}

/// An index file's checksum and entries, in file order.
pub fn parse_index(b: &[u8]) -> Result<(u32, Vec<Entry>), PackError> {
    if b.get(..4) != Some(MAGIC.as_slice()) {
        return Err(PackError::BadMagic);
    }
    let head = b.get(..HEADER_LEN).ok_or_else(|| invalid("short file"))?;
    let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
    if word(4) != VERSION {
        return Err(PackError::Version(word(4)));
    }
    let (checksum, count) = (word(8), word(12) as usize);
    let body = &b[HEADER_LEN..];
    if body.len() != count.saturating_mul(ENTRY_LEN) {
        return Err(invalid(format!("{count} textures in {} bytes", body.len())));
    }
    let entries = body.as_chunks::<ENTRY_LEN>().0.iter().map(Entry::parse).collect::<Result<_, _>>()?;
    Ok((checksum, entries))
}

/// A pack's index, opened: a model reads its own maps without loading the
/// structure's pixels.
pub struct Index {
    raws: PathBuf,
    structure_checksum: u32,
    entries: HashMap<u64, Entry>,
}

impl Index {
    /// The index at `path`, whose pixels are under its data root's
    /// [`raw_dir`].
    pub fn open(path: &Path) -> Result<Self, PackError> {
        let raws = raws_of(path)?;
        let (structure_checksum, list) = parse_index(&read_index(path)?)?;
        let mut entries = HashMap::new();
        for e in list {
            entries.entry(e.key).or_insert(e);
        }
        Ok(Self { raws, structure_checksum, entries })
    }

    /// The structure checksum of the BSP the pack is for.
    pub fn structure_checksum(&self) -> u32 {
        self.structure_checksum
    }

    /// Reads only the texture of `key`, with its mips. `Ok(None)` when the
    /// pack has no such key; `Err` when its pixels do not read.
    pub fn read(&mut self, key: u64) -> Result<Option<Texture>, PackError> {
        let Some(e) = self.entries.get(&key) else { return Ok(None) };
        let path = raw_path(&self.raws, &e.hash);
        let pixels = fs::read(&path).map_err(|err| PackError::Io(io::Error::new(err.kind(), format!("{}: {err}", path.display()))))?;
        e.texture(&pixels).map(Some)
    }
}

/// What [`Pack::write`] wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wrote {
    /// The bytes of every texture's pixels.
    pub bytes: u64,
    /// Of those, the bytes written as new raw files: the rest were in the
    /// store already, written by an earlier pack.
    pub new: u64,
}

/// A writer's temporary file name: unique in the process, so two threads
/// storing the same pixels at once do not share one.
fn temporary(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".tmp{}-{n}", hostfs::tmp_id()));
    path.with_file_name(name)
}

/// Stores `bytes`, whose SHA-256 is `hash`, under `raws` unless a file of
/// that hash is there. Returns whether it wrote one.
pub fn put_raw(raws: &Path, hash: &Sha256, bytes: &[u8]) -> io::Result<bool> {
    let path = raw_path(raws, hash);
    if path.fs_is_file() {
        return Ok(false);
    }
    write_new(&path, bytes).map(|()| true)
}

impl Pack {
    /// The texture of `key`.
    pub fn get(&self, key: u64) -> Option<&Texture> {
        self.textures.iter().find(|t| t.key == key)
    }

    /// The bytes of every level.
    pub fn bytes(&self) -> usize {
        self.textures.iter().map(Texture::bytes).sum()
    }

    /// Checks every texture's sizes: a side of 1 to 16384, 1 to 16 levels,
    /// each its level's length.
    pub fn check(&self) -> Result<(), PackError> {
        self.textures.iter().try_for_each(Texture::check)
    }

    /// Adds the textures of the pack at `path` that this one does not hold,
    /// when it is the pack of the structure `checksum`. A key names the same
    /// map in every pack of a level, so one that is held is not read again.
    pub(crate) fn join_structure(&mut self, path: &Path, checksum: u32) -> Result<bool, PackError> {
        let raws = raws_of(path)?;
        let (structure_checksum, mut entries) = parse_index(&read_index(path)?)?;
        if structure_checksum != checksum {
            return Ok(false);
        }
        let held: BTreeSet<u64> = self.textures.iter().map(|t| t.key).collect();
        entries.retain(|entry| !held.contains(&entry.key));
        self.textures.extend(Self::read_textures(&raws, checksum, entries, None)?.textures);
        Ok(true)
    }

    /// The index file of this pack, and each texture's hash in order.
    pub fn index_bytes(&self) -> Result<(Vec<u8>, Vec<Sha256>), PackError> {
        self.check()?;
        let hashes: Vec<Sha256> = self.textures.iter().map(Texture::pixel_hash).collect();
        let mut b = Vec::with_capacity(HEADER_LEN + self.textures.len() * ENTRY_LEN);
        b.extend_from_slice(&MAGIC);
        b.extend_from_slice(&VERSION.to_le_bytes());
        b.extend_from_slice(&self.structure_checksum.to_le_bytes());
        b.extend_from_slice(&(self.textures.len() as u32).to_le_bytes());
        for (t, h) in self.textures.iter().zip(&hashes) {
            t.entry(h).write_to(&mut b);
        }
        Ok((b, hashes))
    }

    /// Writes the pack to `path` (`<data>/materials/<dir>/textures.h2tp`,
    /// [`path_for`]): each texture's pixels to the store's raw files
    /// ([`raw_dir`]) unless there already, then the index, making its
    /// directory. The index is written last, so a pack never names pixels
    /// that are not stored.
    pub fn write(&self, path: &Path) -> Result<Wrote, PackError> {
        let raws = raws_of(path)?;
        let (index, hashes) = self.index_bytes()?;
        let mut wrote = Wrote::default();
        let mut pixels = Vec::new();
        for (t, h) in self.textures.iter().zip(&hashes) {
            wrote.bytes += t.bytes() as u64;
            if raw_path(&raws, h).fs_is_file() {
                continue;
            }
            pixels.clear();
            for l in &t.levels {
                pixels.extend_from_slice(l);
            }
            if put_raw(&raws, h, &pixels)? {
                wrote.new += pixels.len() as u64;
            }
        }
        write_new(path, &index)?;
        Ok(wrote)
    }

    /// The pack at `path`, every texture's pixels read from the store.
    pub fn read(path: &Path) -> Result<Self, PackError> {
        let raws = raws_of(path)?;
        let (structure_checksum, entries) = parse_index(&read_index(path)?)?;
        Self::read_textures(&raws, structure_checksum, entries, None)
    }

    /// Read a matching pack, optionally fetching only the requested textures.
    /// The other raw files must still open and have the expected lengths, so
    /// selective readers skip the same incomplete sidecar packs.
    pub(crate) fn read_structure(path: &Path, checksum: u32, keys: Option<&BTreeSet<u64>>) -> Result<Option<Self>, PackError> {
        let raws = raws_of(path)?;
        let (structure_checksum, entries) = parse_index(&read_index(path)?)?;
        if structure_checksum != checksum {
            return Ok(None);
        }
        Self::read_textures(&raws, structure_checksum, entries, keys).map(Some)
    }

    fn read_textures(raws: &Path, structure_checksum: u32, entries: Vec<Entry>, keys: Option<&BTreeSet<u64>>) -> Result<Self, PackError> {
        let mut textures = Vec::with_capacity(keys.map_or(entries.len(), BTreeSet::len));
        for entry in &entries {
            let raw = raw_path(raws, &entry.hash);
            let raw_error = |err: io::Error| PackError::Io(io::Error::new(err.kind(), format!("{}: {err}", raw.display())));
            if keys.is_none_or(|keys| keys.contains(&entry.key)) {
                let pixels = fs::read(&raw).map_err(raw_error)?;
                textures.push(entry.texture(&pixels)?);
            } else {
                let metadata = fs::File::open(&raw).and_then(|file| file.metadata()).map_err(raw_error)?;
                if !metadata.is_file() || metadata.len() != entry.pixel_len() as u64 {
                    return Err(invalid(format!("{}: raw file is not {} bytes", raw.display(), entry.pixel_len())));
                }
            }
        }
        Ok(Self { structure_checksum, textures })
    }
}

/// The layout of version 1, which held each map's pixels in the pack:
/// after the header, per texture the 20 bytes of an entry's layout (no
/// hash), then per level its byte length (u32) and bytes. It is read only
/// to rewrite it as an index ([`upgrade`]), which the readers do on open.
const INLINE_VERSION: u32 = 1;

fn parse_inline(b: &[u8]) -> Result<Pack, PackError> {
    let short = || invalid("short file");
    let head = b.get(..HEADER_LEN).ok_or_else(short)?;
    let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
    let (structure_checksum, count) = (word(8), word(12) as usize);
    let mut at = HEADER_LEN;
    let mut take = |n: usize| -> Result<&[u8], PackError> {
        let s = b.get(at..at + n).ok_or_else(short)?;
        at += n;
        Ok(s)
    };
    let mut textures = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let mut layout = [0u8; ENTRY_LEN];
        layout[..HASH_AT].copy_from_slice(take(HASH_AT)?);
        let e = Entry::parse(&layout)?;
        let mut levels = Vec::with_capacity(e.levels);
        for _ in 0..e.levels {
            let len = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
            levels.push(take(len)?.to_vec());
        }
        let t = Texture { key: e.key, width: e.width, height: e.height, format: e.format, curve: e.curve, levels };
        t.check()?;
        textures.push(t);
    }
    if at != b.len() {
        return Err(invalid(format!("{} bytes past the last texture", b.len() - at)));
    }
    Ok(Pack { structure_checksum, textures })
}

/// Rewrites the pack at `path` in this layout when it is of version 1,
/// which held its maps' pixels itself: the same maps and checksum, the
/// pixels moved to the store's raw files ([`Pack::write`]). A store whose
/// packs predate the index needs only this, not its maps converted again.
/// `Ok(None)` for a pack of this version.
pub fn upgrade(path: &Path) -> Result<Option<Wrote>, PackError> {
    upgrade_bytes(path, fs::read(path)?)
}

/// [`upgrade`] of the pack at `path`, whose bytes are `bytes`.
fn upgrade_bytes(path: &Path, bytes: Vec<u8>) -> Result<Option<Wrote>, PackError> {
    if bytes.get(..4) != Some(MAGIC.as_slice()) {
        return Err(PackError::BadMagic);
    }
    let version = bytes.get(4..8).map(|w| u32::from_le_bytes(w.try_into().unwrap())).ok_or_else(|| invalid("short file"))?;
    match version {
        VERSION => Ok(None),
        INLINE_VERSION => {
            let pack = parse_inline(&bytes)?;
            drop(bytes);
            pack.write(path).map(Some)
        }
        v => Err(PackError::Version(v)),
    }
}

/// The index bytes at `path`. A pack of version 1 is first upgraded in
/// place ([`upgrade`]), so a reader opens a store's old packs as indexes
/// whether or not an import has run since: the start skips the import of
/// maps it has stamped current.
fn read_index(path: &Path) -> Result<Vec<u8>, PackError> {
    let bytes = fs::read(path)?;
    if bytes.get(..4) == Some(MAGIC.as_slice()) && bytes.get(4..8) == Some(INLINE_VERSION.to_le_bytes().as_slice()) {
        upgrade_bytes(path, bytes).map_err(|e| invalid(format!("{}: upgrading version 1: {e}", path.display())))?;
        return Ok(fs::read(path)?);
    }
    Ok(bytes)
}

/// Writes `bytes` to `path` whole, making its directory: to a temporary of
/// its own first ([`temporary`]: two writers of one raw file, or two
/// readers upgrading one pack, never share one), then renamed over `path`.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = temporary(path);
    let done = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// `data`, one level of `w` x `h` in `format`, as RGBA8 rows.
pub fn decode(format: Format, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    if format == Format::Rgba8 {
        return data.to_vec();
    }
    let unit = if format == Format::Bc1 { 8 } else { 16 };
    let bw = w.div_ceil(4);
    let mut out = vec![0u8; w * h * 4];
    for (i, block) in data.chunks_exact(unit).enumerate() {
        let (bx, by) = (i % bw, i / bw);
        let texels = match format {
            Format::Bc1 => bc1(block, true),
            Format::Bc2 => {
                let (a, c) = (bc2_alpha(block), bc1(&block[8..], false));
                std::array::from_fn(|k| [c[k][0], c[k][1], c[k][2], a[k]])
            }
            Format::Bc3 => {
                let (a, c) = (bc4(block), bc1(&block[8..], false));
                std::array::from_fn(|k| [c[k][0], c[k][1], c[k][2], a[k]])
            }
            Format::Bc5 => {
                let (x, y) = (bc4(block), bc4(&block[8..]));
                std::array::from_fn(|k| [x[k], y[k], 0, 255])
            }
            Format::Rgba8 => unreachable!(),
        };
        for (k, t) in texels.iter().enumerate() {
            let (x, y) = (bx * 4 + (k & 3), by * 4 + (k >> 2));
            if x < w && y < h {
                out[(y * w + x) * 4..][..4].copy_from_slice(t);
            }
        }
    }
    out
}

fn rgb565(v: u16) -> [u32; 3] {
    let (r, g, b) = (u32::from(v >> 11), u32::from((v >> 5) & 63), u32::from(v & 31));
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// A BC1 colour block's 16 texels; `punch` lets `c0 <= c1` mean three
/// colours and transparent black (BC1), else always four (BC2, BC3).
fn bc1(b: &[u8], punch: bool) -> [[u8; 4]; 16] {
    let (v0, v1) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
    let (c0, c1) = (rgb565(v0), rgb565(v1));
    let mix = |a: u32, b: u32, wa: u32, wb: u32| ((a * wa + b * wb) / (wa + wb)) as u8;
    let pal: [[u8; 4]; 4] = if v0 > v1 || !punch {
        [
            [c0[0] as u8, c0[1] as u8, c0[2] as u8, 255],
            [c1[0] as u8, c1[1] as u8, c1[2] as u8, 255],
            std::array::from_fn(|k| if k == 3 { 255 } else { mix(c0[k], c1[k], 2, 1) }),
            std::array::from_fn(|k| if k == 3 { 255 } else { mix(c0[k], c1[k], 1, 2) }),
        ]
    } else {
        [
            [c0[0] as u8, c0[1] as u8, c0[2] as u8, 255],
            [c1[0] as u8, c1[1] as u8, c1[2] as u8, 255],
            std::array::from_fn(|k| if k == 3 { 255 } else { mix(c0[k], c1[k], 1, 1) }),
            [0, 0, 0, 0],
        ]
    };
    let idx = u32::from_le_bytes(b[4..8].try_into().expect("4 bytes"));
    std::array::from_fn(|k| pal[((idx >> (2 * k)) & 3) as usize])
}

fn bc2_alpha(b: &[u8]) -> [u8; 16] {
    let bits = u64::from_le_bytes(b[..8].try_into().expect("8 bytes"));
    std::array::from_fn(|k| (((bits >> (4 * k)) & 15) * 17) as u8)
}

fn bc4(b: &[u8]) -> [u8; 16] {
    let (a0, a1) = (u32::from(b[0]), u32::from(b[1]));
    let pal: [u8; 8] = std::array::from_fn(|i| {
        let i = i as u32;
        match i {
            0 => a0 as u8,
            1 => a1 as u8,
            _ if a0 > a1 => (((8 - i) * a0 + (i - 1) * a1) / 7) as u8,
            6 => 0,
            7 => 255,
            _ => (((6 - i) * a0 + (i - 1) * a1) / 5) as u8,
        }
    });
    let mut bits = 0u64;
    for (k, &v) in b[2..8].iter().enumerate() {
        bits |= u64::from(v) << (8 * k);
    }
    std::array::from_fn(|k| pal[((bits >> (3 * k)) & 7) as usize])
}

#[cfg(test)]
#[path = "texture_pack_tests.rs"]
mod tests;
