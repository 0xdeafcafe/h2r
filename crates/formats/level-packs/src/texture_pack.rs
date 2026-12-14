//! The texture pack (`.h2tp`): the maps a BSP's native Halo 3 materials
//! read, outside the built map (docs/games/h3/materials.md, "The texture
//! pack").
//!
//! A stored Halo 3 shader names its maps by a 64-bit key
//! (`h3_tags::shader::map_key`); the pack holds each map's pixels under
//! that key. The game reads it beside the map, so the map's cache budget
//! carries none of them.
//!
//! File, little-endian: the magic [`MAGIC`], the version (u32), the
//! structure checksum of the BSP (u32), the texture count (u32), then per
//! texture its key (u64), width and height (u32 each), [`Format`] (u8),
//! [`Curve`] (u8), level count (u8), a zero byte, and per level its byte
//! length (u32) and bytes. Level `m` is `max(1, size >> m)` on each side,
//! as rows of texels ([`Format::Rgba8`]) or of 4x4 blocks, tight.

use hostfs as fs;
use std::{
    collections::HashMap,
    io,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use crate::relight::sun_directory;

/// The first four bytes of a pack.
pub const MAGIC: [u8; 4] = *b"H2TP";
/// The layout this code writes and reads.
pub const VERSION: u32 = 1;
/// The directory under the data root that holds the packs.
pub const DIRECTORY: &str = "materials";
/// A pack's file name in its BSP's directory.
pub const FILE: &str = "textures.h2tp";

const MAX_LEVELS: usize = 16;
const MAX_SIDE: u32 = 1 << 14;

/// The pack of `map`'s BSP `bsp`: `<data>/materials/<map>-bsp<N>/textures.h2tp`.
pub fn path_for(data_root: &Path, map: &str, bsp: u16) -> PathBuf {
    data_root.join(DIRECTORY).join(sun_directory(map, bsp)).join(FILE)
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

/// A seekable pack. Index only the texture headers so a model can read
/// its own maps without loading the structure's pixels. Keep the file
/// open so an atomic replacement cannot invalidate the offsets.
pub struct Index<R> {
    reader: R,
    offsets: HashMap<u64, u64>,
}

impl<R: Read + Seek> Index<R> {
    pub fn new(mut reader: R) -> Result<Self, PackError> {
        let len = reader.seek(SeekFrom::End(0))?;
        reader.rewind()?;
        let mut head = [0; 16];
        reader.read_exact(&mut head)?;
        let (_, count) = pack_header(&head)?;
        let mut offsets = HashMap::new();
        let mut offset = 16;
        for _ in 0..count {
            reader.seek(SeekFrom::Start(offset))?;
            let (t, n) = texture_header(&mut reader)?;
            offsets.entry(t.key).or_insert(offset);
            offset += 20;
            for m in 0..n {
                let (w, h) = t.level_size(m);
                offset += 4 + t.format.level_len(w, h) as u64;
            }
            if offset > len {
                return Err(invalid("short file"));
            }
        }
        if offset != len {
            return Err(invalid(format!("{} bytes past the last texture", len - offset)));
        }
        Ok(Self { reader, offsets })
    }

    /// Read and validate only the requested texture, including its mips.
    pub fn read(&mut self, key: u64) -> Result<Option<Texture>, PackError> {
        let Some(&offset) = self.offsets.get(&key) else { return Ok(None) };
        self.reader.seek(SeekFrom::Start(offset))?;
        let (mut t, n) = texture_header(&mut self.reader)?;
        if t.key != key {
            return Err(invalid("indexed texture changed"));
        }
        t.levels.reserve(n);
        for m in 0..n {
            let mut bytes = [0; 4];
            self.reader.read_exact(&mut bytes)?;
            let (w, h) = t.level_size(m);
            let len = t.format.level_len(w, h);
            if u32::from_le_bytes(bytes) as usize != len {
                return Err(invalid(format!("{key:#x} level {m}: expected {len} bytes")));
            }
            let mut level = vec![0; len];
            self.reader.read_exact(&mut level)?;
            t.levels.push(level);
        }
        Ok(Some(t))
    }
}

fn pack_header(b: &[u8]) -> Result<(u32, usize), PackError> {
    if b.get(..4) != Some(MAGIC.as_slice()) {
        return Err(PackError::BadMagic);
    }
    let mut bytes = b[4..].chunks_exact(4);
    let mut word = || bytes.next().map(|v| u32::from_le_bytes(v.try_into().unwrap())).ok_or_else(|| invalid("short file"));
    let version = word()?;
    if version != VERSION {
        return Err(PackError::Version(version));
    }
    Ok((word()?, word()? as usize))
}

fn texture_header(reader: &mut impl Read) -> Result<(Texture, usize), PackError> {
    let mut b = [0; 20];
    reader.read_exact(&mut b)?;
    let key = u64::from_le_bytes(b[..8].try_into().unwrap());
    let width = u32::from_le_bytes(b[8..12].try_into().unwrap());
    let height = u32::from_le_bytes(b[12..16].try_into().unwrap());
    let format = Format::from_raw(b[16]).ok_or_else(|| invalid(format!("{key:#x}: format {}", b[16])))?;
    let curve = Curve::from_raw(b[17]).ok_or_else(|| invalid(format!("{key:#x}: curve {}", b[17])))?;
    let n = usize::from(b[18]);
    if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) || !(1..=MAX_LEVELS).contains(&n) {
        return Err(invalid(format!("{key:#x}: size {width}x{height} with {n} levels")));
    }
    Ok((Texture { key, width, height, format, curve, levels: Vec::new() }, n))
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

    pub fn to_bytes(&self) -> Result<Vec<u8>, PackError> {
        let mut b = Vec::with_capacity(16 + self.bytes() + self.textures.len() * 96);
        b.extend_from_slice(&MAGIC);
        b.extend_from_slice(&VERSION.to_le_bytes());
        b.extend_from_slice(&self.structure_checksum.to_le_bytes());
        b.extend_from_slice(&(self.textures.len() as u32).to_le_bytes());
        for t in &self.textures {
            t.check()?;
            b.extend_from_slice(&t.key.to_le_bytes());
            b.extend_from_slice(&t.width.to_le_bytes());
            b.extend_from_slice(&t.height.to_le_bytes());
            b.extend_from_slice(&[t.format as u8, t.curve as u8, t.levels.len() as u8, 0]);
            for l in &t.levels {
                b.extend_from_slice(&(l.len() as u32).to_le_bytes());
                b.extend_from_slice(l);
            }
        }
        Ok(b)
    }

    pub fn parse(b: &[u8]) -> Result<Self, PackError> {
        let (structure_checksum, count) = pack_header(b)?;
        let mut at = 16usize;
        let mut take = |n: usize| -> Result<&[u8], PackError> {
            let s = b.get(at..at + n).ok_or_else(|| invalid("short file"))?;
            at += n;
            Ok(s)
        };
        let u32_of = |s: &[u8]| u32::from_le_bytes(s.try_into().expect("4 bytes"));
        let mut textures = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            let (mut t, n) = texture_header(&mut take(20)?)?;
            t.levels.reserve(n);
            for _ in 0..n {
                let len = u32_of(take(4)?) as usize;
                t.levels.push(take(len)?.to_vec());
            }
            t.check()?;
            textures.push(t);
        }
        if at != b.len() {
            return Err(invalid(format!("{} bytes past the last texture", b.len() - at)));
        }
        Ok(Self { structure_checksum, textures })
    }

    /// Writes the pack to `path`, making its directory.
    pub fn write(&self, path: &Path) -> Result<(), PackError> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("h2tp.tmp");
        fs::write(&tmp, self.to_bytes()?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self, PackError> {
        Self::parse(&fs::read(path)?)
    }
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
