//! UE5 cooked Texture2D platform data and original GPU-compressed mip bytes.
//!
//! Unversioned UObject properties require a class schema. This reader does
//! not guess their sizes: it accepts exactly one self-consistent native
//! platform record inside the selected export. The format FName, relative
//! skip pointer, repeated format, complete native serialization and terminal
//! None FName must all agree. Ambiguous or unsupported records are refused.
//! Virtual textures are reassembled in block space; no pixels are invented,
//! decompressed or recompressed. UDIM blocks remain a single source atlas.

use crate::{Error, ZenPackage};

const MAX_ITEMS: usize = 1 << 20;
const MAX_MIP_BYTES: usize = 512 << 20;

/// The source GPU block format. BC4/BC6H/BC7 require downstream support
/// before use in a target which only accepts BC1/BC2/BC3/BC5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// DXT1, eight bytes per 4×4 block.
    Bc1,
    /// DXT3, sixteen bytes per 4×4 block.
    Bc2,
    /// DXT5, sixteen bytes per 4×4 block.
    Bc3,
    /// One-channel, eight bytes per 4×4 block.
    Bc4,
    /// Two-channel, sixteen bytes per 4×4 block.
    Bc5,
    /// HDR, sixteen bytes per 4×4 block.
    Bc6h,
    /// BC7, sixteen bytes per 4×4 block.
    Bc7,
}
impl PixelFormat {
    fn parse(name: &str) -> Result<Self, Error> {
        Ok(match name {
            "PF_DXT1" => Self::Bc1,
            "PF_DXT3" => Self::Bc2,
            "PF_DXT5" => Self::Bc3,
            "PF_BC4" => Self::Bc4,
            "PF_BC5" => Self::Bc5,
            "PF_BC6H" => Self::Bc6h,
            "PF_BC7" => Self::Bc7,
            _ => return Err(Error::Format("unsupported cooked texture pixel format")),
        })
    }
    /// Size in bytes of a 4×4 source block.
    pub fn block_bytes(self) -> usize {
        match self {
            Self::Bc1 | Self::Bc4 => 8,
            _ => 16,
        }
    }
}

/// A range in the package's separate `.ubulk` chunk, from the Zen table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkRegion {
    /// Byte offset in the uncompressed bulk chunk.
    pub offset: u64,
    /// Number of original serialized bytes.
    pub size: u64,
    /// UE bulk flags, retained for diagnostics.
    pub flags: u32,
    /// A nonzero index denotes a different cooked bulk stream.
    pub cooked_index: u8,
}
impl BulkRegion {
    fn bytes<'a>(&self, bulk: &'a [u8]) -> Result<&'a [u8], Error> {
        // Separate-file payload only: no optional stream, compression,
        // inline data or numbered alternate bulk stream is silently treated
        // as the default `.ubulk` stream.
        if self.cooked_index != 0
            || self.flags & 0x100 == 0
            || self.flags & (2 | 0x10 | 0x20 | 0x40 | 0x200 | 0x800 | 0x1000 | 0x20000) != 0
        {
            return Err(Error::Format(
                "texture requires an unsupported bulk stream or storage flags",
            ));
        }
        let start = usize::try_from(self.offset)
            .map_err(|_| Error::Format("texture bulk offset overflow"))?;
        let size =
            usize::try_from(self.size).map_err(|_| Error::Format("texture bulk size overflow"))?;
        let end = start
            .checked_add(size)
            .ok_or(Error::Format("texture bulk range overflow"))?;
        bulk.get(start..end)
            .ok_or(Error::Truncated("texture bulk region past its chunk"))
    }
}

/// One source virtual-texture chunk and its per-layer codecs.
#[derive(Clone, Debug)]
pub struct VirtualChunk {
    /// The original bulk byte range.
    pub bulk: BulkRegion,
    /// Byte count claimed by the virtual texture.
    pub size: u32,
    /// Codec identifiers in source layer order (4 is RawGPU).
    pub codecs: Vec<u8>,
}

#[derive(Clone, Debug)]
struct TileOffsets {
    width: u32,
    height: u32,
    max_address: u32,
    addresses: Vec<u32>,
    offsets: Vec<u32>,
}

/// Serialized virtual-texture layout; source tiling is retained explicitly.
#[derive(Clone, Debug)]
pub struct VirtualTexture {
    /// Tile width and height in texels, without its border.
    pub tile_size: u32,
    /// Border width on each side, in source texels.
    pub border: u32,
    /// Original UDIM block grid. No UV remapping is applied.
    pub blocks: [u32; 2],
    /// Formats in source layer order.
    pub formats: Vec<PixelFormat>,
    /// Serialized source chunks.
    pub chunks: Vec<VirtualChunk>,
    layer_ends: Vec<u32>,
    chunk_indices: Vec<u32>,
    bases: Vec<u32>,
    offsets: Vec<TileOffsets>,
}

/// A linear, already serialized mip and its dimensions.
#[derive(Clone, Debug)]
pub struct LinearMip {
    /// Width and height in texels.
    pub size: [u32; 2],
    /// Original bulk range.
    pub bulk: BulkRegion,
}

/// Original storage of the texture's mip chain.
#[derive(Clone, Debug)]
pub enum TextureStorage {
    /// UE5 virtual texture pages.
    Virtual(VirtualTexture),
    /// Ordinary separate-bulk mip chain.
    Linear(Vec<LinearMip>),
}

/// Validated source dimensions, format and GPU payload metadata.
#[derive(Clone, Debug)]
pub struct CookedTexture {
    /// Source atlas width and height (including its UDIM blocks).
    pub size: [u32; 2],
    /// Number of serialized mips.
    pub mip_count: u32,
    /// First source mip for a stripped ordinary mip chain.
    pub first_mip: u32,
    /// Primary source format; virtual layers expose their own formats too.
    pub format: PixelFormat,
    /// Offset in the export of the validated native format FName.
    pub platform_offset: usize,
    /// Source mip layout and bulk ranges.
    pub storage: TextureStorage,
}

impl CookedTexture {
    /// Reads one selected export. No object-class schema or asset filenames
    /// are assumed. More than one valid native record is an error.
    pub fn read(zen: &ZenPackage, package: &[u8], export: usize) -> Result<Self, Error> {
        let bytes = zen.export_payload(package, export)?;
        if bytes.len() > 8 << 20 {
            return Err(Error::Format(
                "cooked texture export exceeds discovery limit",
            ));
        }
        let bulk = bulk_regions(zen, package)?;
        let mut found = None;
        for at in 0..bytes.len().saturating_sub(24) {
            let index = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            let Some(name) = zen.names.get(index) else {
                continue;
            };
            if !name.starts_with("PF_") || bytes[at + 4..at + 8] != [0; 4] {
                continue;
            }
            let Ok(texture) = Self::at(zen, bytes, at, name, &bulk) else {
                continue;
            };
            if found.replace(texture).is_some() {
                return Err(Error::Format("ambiguous cooked texture platform records"));
            }
        }
        found.ok_or(Error::Format("no supported, fully validated cooked Texture2D platform record; property schema or unsupported native layout required"))
    }

    fn at(
        zen: &ZenPackage,
        bytes: &[u8],
        at: usize,
        name: &str,
        bulk: &[BulkRegion],
    ) -> Result<Self, Error> {
        let format = PixelFormat::parse(name)?;
        let mut r = Reader { bytes, pos: at + 8 };
        let skip =
            usize::try_from(r.u64()?).map_err(|_| Error::Format("texture skip offset overflow"))?;
        let end = (at + 8)
            .checked_add(skip)
            .ok_or(Error::Format("texture skip offset overflow"))?;
        // Single cooked format and terminal None must consume the export.
        if end.checked_add(8) != Some(bytes.len()) || end < r.pos {
            return Err(Error::Format("texture platform endpoint disagrees"));
        }
        let none = zen
            .names
            .iter()
            .position(|s| s == "None")
            .ok_or(Error::Format("texture package has no None name"))?;
        let mut terminal = Reader { bytes, pos: end };
        if terminal.u32()? as usize != none || terminal.u32()? != 0 {
            return Err(Error::Format("texture format list is not terminated"));
        }
        r.bytes = &bytes[..end];
        if r.take(16)? != [0; 16] {
            return Err(Error::Format(
                "derived-data texture platforms are unsupported",
            ));
        }
        let size = [dimension(r.u32()?)?, dimension(r.u32()?)?];
        if r.u32()? != 1 {
            return Err(Error::Format(
                "texture arrays, cubes and optional platform data require another reader",
            ));
        }
        if r.string()? != name {
            return Err(Error::Format(
                "texture native format disagrees with its FName",
            ));
        }
        let first_mip = r.u32()?;
        if first_mip > 31 {
            return Err(Error::Format("texture first mip out of range"));
        }
        let count = r.count(32)?;
        let mut mips = Vec::with_capacity(count);
        for _ in 0..count {
            let region = bulk
                .get(r.u32()? as usize)
                .ok_or(Error::Format("texture mip bulk index out of range"))?
                .clone();
            let size = [dimension(r.u32()?)?, dimension(r.u32()?)?];
            if r.u32()? != 1 {
                return Err(Error::Format("volume texture mip is unsupported"));
            }
            if region.size != image_bytes(size, format)? as u64 {
                return Err(Error::Format(
                    "texture mip byte count disagrees with its dimensions",
                ));
            }
            mips.push(LinearMip { size, bulk: region });
        }
        let is_virtual = r.u32()?;
        let (size, mip_count, storage) = match is_virtual {
            0 if !mips.is_empty() => {
                for pair in mips.windows(2) {
                    if pair[1].size != mip_size(pair[0].size, 1) {
                        return Err(Error::Format("texture mip dimensions do not form a chain"));
                    }
                }
                (mips[0].size, count as u32, TextureStorage::Linear(mips))
            }
            1 if mips.is_empty() && first_mip == 0 => {
                let (vt_size, vt) = read_virtual(&mut r, bulk)?;
                if vt_size != size || vt.formats.first() != Some(&format) {
                    return Err(Error::Format(
                        "virtual texture disagrees with platform dimensions or format",
                    ));
                }
                (size, vt.offsets.len() as u32, TextureStorage::Virtual(vt))
            }
            _ => return Err(Error::Format("invalid or unsupported texture mip storage")),
        };
        if r.pos != end {
            return Err(Error::Format(
                "texture native serialization does not reach its declared end",
            ));
        }
        Ok(Self {
            size,
            mip_count,
            first_mip,
            format,
            platform_offset: at,
            storage,
        })
    }

    /// Returns source blocks in normal row-major mip order. Virtual pages
    /// are border-cropped and copied in block space. Missing tiles, alternate
    /// streams and codecs other than RawGPU are refused, never filled.
    pub fn mip_bytes(&self, level: u32, layer: usize, bulk: &[u8]) -> Result<Vec<u8>, Error> {
        if level >= self.mip_count {
            return Err(Error::Format("texture mip index out of range"));
        }
        match &self.storage {
            TextureStorage::Linear(mips) => {
                if layer != 0 {
                    return Err(Error::Format("texture layer index out of range"));
                }
                Ok(mips[level as usize].bulk.bytes(bulk)?.to_vec())
            }
            TextureStorage::Virtual(vt) => {
                vt.mip_bytes(mip_size(self.size, level), level as usize, layer, bulk)
            }
        }
    }
}

impl VirtualTexture {
    fn mip_bytes(
        &self,
        size: [u32; 2],
        level: usize,
        layer: usize,
        bulk: &[u8],
    ) -> Result<Vec<u8>, Error> {
        let format = *self
            .formats
            .get(layer)
            .ok_or(Error::Format("texture layer index out of range"))?;
        let chunk = self
            .chunks
            .get(self.chunk_indices[level] as usize)
            .ok_or(Error::Format("texture chunk index out of range"))?;
        if chunk.codecs[layer] != 4 {
            return Err(Error::Format("virtual texture tile codec is not RawGPU"));
        }
        let data = chunk.bulk.bytes(bulk)?;
        let table = &self.offsets[level];
        let expected = [
            size[0].div_ceil(self.tile_size),
            size[1].div_ceil(self.tile_size),
        ];
        if expected != [table.width, table.height] {
            return Err(Error::Format(
                "virtual texture mip tile grid disagrees with its dimensions",
            ));
        }
        let mut out = vec![0; image_bytes(size, format)?];
        let block = format.block_bytes();
        let pitch = size[0].div_ceil(4) as usize * block;
        let physical = self.tile_size + 2 * self.border;
        let tile_pitch = physical as usize / 4 * block;
        let layer_start = if layer == 0 {
            0
        } else {
            self.layer_ends[layer - 1]
        };
        let layer_end = self.layer_ends[layer];
        if (layer_end - layer_start) as usize != image_bytes([physical, physical], format)? {
            return Err(Error::Format(
                "virtual texture layer tile byte count disagrees",
            ));
        }
        for y in 0..table.height {
            for x in 0..table.width {
                let address = morton(x, y);
                let run = table
                    .addresses
                    .partition_point(|a| *a <= address)
                    .checked_sub(1)
                    .ok_or(Error::Format("virtual texture tile address has no run"))?;
                let offset = table.offsets[run];
                if address >= table.max_address
                    || offset == u32::MAX
                    || self.bases[level] == u32::MAX
                {
                    return Err(Error::Format(
                        "virtual texture mip has a missing source tile",
                    ));
                }
                let tile = offset
                    .checked_add(address - table.addresses[run])
                    .ok_or(Error::Format("virtual texture tile offset overflow"))?;
                let start = u64::from(self.bases[level])
                    + u64::from(tile) * u64::from(*self.layer_ends.last().unwrap())
                    + u64::from(layer_start);
                let start = usize::try_from(start)
                    .map_err(|_| Error::Format("virtual texture tile offset overflow"))?;
                let end = start
                    .checked_add((layer_end - layer_start) as usize)
                    .ok_or(Error::Format("virtual texture tile range overflow"))?;
                let source = data.get(start..end).ok_or(Error::Truncated(
                    "virtual texture tile past its bulk region",
                ))?;
                let width = (size[0] - x * self.tile_size)
                    .min(self.tile_size)
                    .div_ceil(4) as usize;
                let height = (size[1] - y * self.tile_size)
                    .min(self.tile_size)
                    .div_ceil(4) as usize;
                for row in 0..height {
                    let from = (self.border as usize / 4 + row) * tile_pitch
                        + self.border as usize / 4 * block;
                    let to = (y as usize * self.tile_size as usize / 4 + row) * pitch
                        + x as usize * self.tile_size as usize / 4 * block;
                    out[to..to + width * block]
                        .copy_from_slice(&source[from..from + width * block]);
                }
            }
        }
        Ok(out)
    }
}

fn read_virtual(
    r: &mut Reader<'_>,
    bulk: &[BulkRegion],
) -> Result<([u32; 2], VirtualTexture), Error> {
    if r.u32()? != 1 {
        return Err(Error::Format("virtual texture is not cooked"));
    }
    let layers = r.count(8)?;
    if layers == 0 {
        return Err(Error::Format("virtual texture has no layers"));
    }
    let blocks = [dimension(r.u32()?)?, dimension(r.u32()?)?];
    let tile_size = r.u32()?;
    let border = r.u32()?;
    if !(4..=1024).contains(&tile_size)
        || !tile_size.is_power_of_two()
        || border > tile_size
        || border % 4 != 0
    {
        return Err(Error::Format("unsupported virtual texture tile geometry"));
    }
    let layer_ends = r.array()?;
    if layer_ends.len() != layers
        || layer_ends[0] == 0
        || layer_ends.windows(2).any(|p| p[0] >= p[1])
    {
        return Err(Error::Format("virtual texture layer offsets disagree"));
    }
    let mips = r.count(32)?;
    if mips == 0 {
        return Err(Error::Format("virtual texture has no mips"));
    }
    let size = [dimension(r.u32()?)?, dimension(r.u32()?)?];
    let chunk_indices = r.array()?;
    let bases = r.array()?;
    if chunk_indices.len() != mips || bases.len() != mips || r.count(32)? != mips {
        return Err(Error::Format("virtual texture mip tables disagree"));
    }
    let mut offsets = Vec::with_capacity(mips);
    for _ in 0..mips {
        let width = dimension(r.u32()?)?;
        let height = dimension(r.u32()?)?;
        let max_address = r.u32()?;
        let addresses = r.array()?;
        let offsets_ = r.array()?;
        if addresses.is_empty()
            || addresses[0] != 0
            || addresses.len() != offsets_.len()
            || addresses.windows(2).any(|p| p[0] >= p[1])
        {
            return Err(Error::Format("virtual texture address runs disagree"));
        }
        offsets.push(TileOffsets {
            width,
            height,
            max_address,
            addresses,
            offsets: offsets_,
        });
    }
    // Legacy address tables cannot be interpreted as modern tile runs.
    if !r.array()?.is_empty() || !r.array()?.is_empty() || !r.array()?.is_empty() {
        return Err(Error::Format(
            "legacy virtual texture tile tables are unsupported",
        ));
    }
    let mut formats = Vec::with_capacity(layers);
    for _ in 0..layers {
        formats.push(PixelFormat::parse(r.string()?)?);
    }
    r.take(layers * 16)?; // Source fallback colors; absent tiles are refused.
    let count = r.count(MAX_ITEMS)?;
    let mut chunks = Vec::with_capacity(count);
    for _ in 0..count {
        r.take(20)?; // FSHAHash of the original bulk chunk.
        let size = r.u32()?;
        let codec_payload_size = r.u32()?;
        let mut codecs = Vec::with_capacity(layers);
        for _ in 0..layers {
            codecs.push(r.take(1)?[0]);
            if r.u32()? > codec_payload_size {
                return Err(Error::Format(
                    "virtual texture codec offset exceeds codec payload",
                ));
            }
        }
        let region = bulk
            .get(r.u32()? as usize)
            .ok_or(Error::Format("virtual texture bulk index out of range"))?
            .clone();
        if region.size != u64::from(size) || codec_payload_size > size {
            return Err(Error::Format(
                "virtual texture chunk size disagrees with bulk data",
            ));
        }
        chunks.push(VirtualChunk {
            bulk: region,
            size,
            codecs,
        });
    }
    if chunk_indices.iter().any(|i| *i as usize >= chunks.len()) {
        return Err(Error::Format("virtual texture chunk index out of range"));
    }
    Ok((
        size,
        VirtualTexture {
            tile_size,
            border,
            blocks,
            formats,
            chunks,
            layer_ends,
            chunk_indices,
            bases,
            offsets,
        },
    ))
}

fn bulk_regions(zen: &ZenPackage, bytes: &[u8]) -> Result<Vec<BulkRegion>, Error> {
    // UE5.4+ Zen: name batch, padding count (u64), padding bytes,
    // bulk-table byte count (u64), 32-byte resource records. End must equal
    // ImportedPublicExportHashesOffset, not an asset-dependent offset.
    let mut r = Reader { bytes, pos: 0x34 };
    let count = r.count(MAX_ITEMS)?;
    let string_bytes = r.u32()? as usize;
    if count != zen.names.len() {
        return Err(Error::Format("texture name batch disagrees"));
    }
    r.take(8 + count * 10 + string_bytes)?;
    let pad =
        usize::try_from(r.u64()?).map_err(|_| Error::Format("texture Zen padding overflow"))?;
    if pad > 7 || r.take(pad)?.iter().any(|b| *b != 0) {
        return Err(Error::Format("unsupported Zen bulk table padding"));
    }
    let size = usize::try_from(r.u64()?)
        .map_err(|_| Error::Format("texture Zen bulk table size overflow"))?;
    let mut summary = Reader { bytes, pos: 0x18 };
    if size % 32 != 0
        || size / 32 > MAX_ITEMS
        || r.pos.checked_add(size) != Some(summary.u32()? as usize)
    {
        return Err(Error::Format("texture Zen bulk table endpoint disagrees"));
    }
    let mut bulk = Vec::with_capacity(size / 32);
    for _ in 0..size / 32 {
        let offset = r.u64()?;
        r.u64()?; // DuplicateSerialOffset (alternate optional payload).
        let size = r.u64()?;
        let flags = r.u32()?;
        let cooked_index = r.take(4)?[0];
        bulk.push(BulkRegion {
            offset,
            size,
            flags,
            cooked_index,
        });
    }
    Ok(bulk)
}

fn dimension(n: u32) -> Result<u32, Error> {
    if (1..=65536).contains(&n) {
        Ok(n)
    } else {
        Err(Error::Format("texture dimension out of range"))
    }
}
fn mip_size(size: [u32; 2], level: u32) -> [u32; 2] {
    size.map(|n| (n >> level).max(1))
}
fn image_bytes(size: [u32; 2], format: PixelFormat) -> Result<usize, Error> {
    let n = u64::from(size[0].div_ceil(4))
        * u64::from(size[1].div_ceil(4))
        * format.block_bytes() as u64;
    if n > MAX_MIP_BYTES as u64 {
        return Err(Error::Format("texture mip exceeds allocation limit"));
    }
    Ok(n as usize)
}
fn morton(x: u32, y: u32) -> u32 {
    let spread = |n: u32| {
        let mut out = 0;
        for bit in 0..16 {
            out |= ((n >> bit) & 1) << (bit * 2);
        }
        out
    };
    spread(x) | (spread(y) << 1)
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(Error::Format("texture record length overflow"))?;
        let b = self
            .bytes
            .get(self.pos..end)
            .ok_or(Error::Truncated("cooked texture record truncated"))?;
        self.pos = end;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, limit: usize) -> Result<usize, Error> {
        let n = self.u32()? as usize;
        if n > limit {
            return Err(Error::Format("cooked texture array count exceeds limit"));
        }
        Ok(n)
    }
    fn array(&mut self) -> Result<Vec<u32>, Error> {
        let n = self.count(MAX_ITEMS)?;
        let bytes = self.take(n * 4)?;
        Ok(bytes
            .chunks_exact(4)
            .map(|p| u32::from_le_bytes(p.try_into().unwrap()))
            .collect())
    }
    fn string(&mut self) -> Result<&'a str, Error> {
        let n = self.count(256)?;
        let bytes = self.take(n)?;
        if bytes.last() != Some(&0) {
            return Err(Error::Format("cooked texture string is not terminated"));
        }
        std::str::from_utf8(&bytes[..n - 1])
            .map_err(|_| Error::Format("cooked texture string is not UTF-8"))
    }
}

#[cfg(test)]
#[path = "texture_tests.rs"]
mod tests;
