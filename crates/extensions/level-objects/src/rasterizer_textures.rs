//! The light textures the globals name (`matg`'s rasterizer data): the
//! normalization cube, the attenuation volume and the engine's bitmaps.

use std::sync::{Arc, Mutex};

use native_render::light_gpu::{LayeredImage, StaticLightTexture, TextureDim, layered};

use crate::native_verbose;

/// The `matg` tag block of rasterizer data: its count at `+0x108`, the
/// elements' address at `+0x10c`. `0x00022590` reads the globals tag
/// (`[0x004e034c]`), tests the count (`[eax+0x108]`) and keeps the address
/// (`[eax+0x10c]`, the first element) at `[0x00485a80]`, zero when the
/// block is empty.
pub const RASTERIZER_DATA: u32 = 0x108;

/// The element's bitmap datums the light passes sample: engine texture 1
/// (`+0xc`, the normalization cube) and 9 (`+4`, the attenuation volume),
/// the datum words of the tag references at `+8` and `+0` (`0x00019581`
/// reads `[[0x00485a80]+0xc]`, `0x00019673` `[[0x00485a80]+4]`).
pub const NORMALIZATION_DATUM: u32 = 0xc;

pub const ATTENUATION_DATUM: u32 = 4;

/// The element's bitmap datum engine textures 14 and 15 bind (`+0x14`,
/// the datum word of the tag reference at `+0x10`: `0x000197e6` and
/// `0x00019801` read `[[0x00485a80]+0x14]`); 15 is its image 1.
pub const RASTERIZER_DATUM_14: u32 = 0x14;

/// The light textures' bitmaps named by the `matg` at `matg` (its payload
/// address), read through `read(address, len)`: `(normalization,
/// attenuation)`, each `None` when null or unreadable.
pub fn light_bitmaps(
    read: &dyn Fn(u32, usize) -> Option<Vec<u8>>,
    matg: u32,
) -> (Option<map::TagId>, Option<map::TagId>) {
    (
        rasterizer_bitmap(read, matg, NORMALIZATION_DATUM),
        rasterizer_bitmap(read, matg, ATTENUATION_DATUM),
    )
}

/// The bitmap datum at `offset` of the `matg`'s first rasterizer data
/// element (`[0x00485a80] + offset`), `None` when null or unreadable.
pub fn rasterizer_bitmap(
    read: &dyn Fn(u32, usize) -> Option<Vec<u8>>,
    matg: u32,
    offset: u32,
) -> Option<map::TagId> {
    let word = |a: u32| -> Option<u32> { Some(u32::from_le_bytes(read(a, 4)?.try_into().ok()?)) };
    let count = word(matg.wrapping_add(RASTERIZER_DATA))?;
    (count > 0).then_some(())?;
    let e = word(matg.wrapping_add(RASTERIZER_DATA + 4))?;
    word(e.wrapping_add(offset))
        .filter(|&d| d != u32::MAX)
        .map(map::TagId)
}

/// [`light_bitmaps`] over the map's ordinary metadata (`matg` the tag's
/// virtual address, `Tag::location`, which the element's address shares).
pub fn matg_light_bitmaps(
    meta: &tags::shader::Metadata,
    matg: u32,
) -> (Option<map::TagId>, Option<map::TagId>) {
    light_bitmaps(
        &|addr, len| meta.bytes(addr, len).ok().map(<[u8]>::to_vec),
        matg,
    )
}

/// [`rasterizer_bitmap`] over the map's ordinary metadata at `offset`.
pub fn matg_rasterizer_bitmap(
    meta: &tags::shader::Metadata,
    matg: u32,
    offset: u32,
) -> Option<map::TagId> {
    rasterizer_bitmap(
        &|addr, len| meta.bytes(addr, len).ok().map(<[u8]>::to_vec),
        matg,
        offset,
    )
}

/// What a decoded light texture is, for the load's log line.
pub fn shape(levels: &[assets::bitmap::Level]) -> String {
    let faces = levels.iter().map(|l| l.face).max().map_or(0, |f| f + 1);
    let top: Vec<_> = levels
        .iter()
        .filter(|l| l.level == 0)
        .map(|l| (l.width, l.height, l.depth))
        .collect();
    format!("{faces} faces, level 0 {top:?}")
}

pub struct DecodedLightTexture {
    pub desc: gfx::texture::TextureDesc,
    pub bytes: Vec<u8>,
    pub texture: Arc<StaticLightTexture>,
}

pub fn cached_light_texture(
    slot: &mut Option<DecodedLightTexture>,
    desc: gfx::texture::TextureDesc,
    bytes: Vec<u8>,
    decode: impl FnOnce(&gfx::texture::TextureDesc, &[u8]) -> Result<LayeredImage, String>,
) -> Result<Arc<StaticLightTexture>, String> {
    if let Some(cached) = slot.as_ref().filter(|c| c.desc == desc && c.bytes == bytes) {
        return Ok(Arc::clone(&cached.texture));
    }
    let texture = Arc::new(StaticLightTexture::new(decode(&desc, &bytes)?));
    *slot = Some(DecodedLightTexture {
        desc,
        bytes,
        texture: Arc::clone(&texture),
    });
    Ok(texture)
}

/// [`light_bitmaps`] of the map's `matg`, decoded: `(normalization cube,
/// attenuation volume)`. Says on stderr what loaded and, for what does not,
/// why (the light passes that sample it are refused).
pub fn light_textures<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    meta: &tags::shader::Metadata,
    files: &mut assets::ResourceFiles,
) -> (
    Option<Arc<StaticLightTexture>>,
    Option<Arc<StaticLightTexture>>,
) {
    // One entry per engine texture. Match the descriptor and exact bytes so
    // different maps or mods can share unchanged images without aliasing.
    static TEXTURES: Mutex<[Option<DecodedLightTexture>; 2]> = Mutex::new([None, None]);
    let matg = map
        .tags()
        .iter()
        .find(|t| t.group.0 == *b"matg")
        .and_then(|t| t.location.as_ref().map(|l| l.address));
    let Some(matg) = matg else {
        logging::warn!(target: "native_lights", "no matg; the light textures do not load");
        return (None, None);
    };
    let (n, a) = matg_light_bitmaps(meta, matg);
    let mut decode = |slot: usize, id: Option<map::TagId>, dim, what| {
        let image = (|| -> Result<Arc<StaticLightTexture>, String> {
            let id = id.ok_or_else(|| {
                format!("no datum in matg {matg:#x} +{RASTERIZER_DATA:#x}'s element")
            })?;
            let tag = tags::DecodedTag::read(map, id)
                .map_err(|e| format!("{id:?} does not read: {e}"))?;
            let tags::TagData::Bitmap(b) = tag.data else {
                return Err(format!("{id:?} is not a bitmap"));
            };
            let image = b
                .images
                .first()
                .ok_or_else(|| format!("{id:?} has no image"))?;
            let (desc, bytes) = assets::bitmap::image_bytes(image, files)
                .map_err(|e| format!("{id:?} does not read: {e}"))?;
            let mut cache = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
            cached_light_texture(&mut cache[slot], desc, bytes, |desc, bytes| {
                let levels = assets::bitmap::decode_bytes(desc, bytes)
                    .map_err(|e| format!("{id:?} does not decode: {e}"))?;
                let shape = shape(&levels);
                let image = layered(levels, dim)
                    .ok_or_else(|| format!("{id:?} is not a {dim:?} ({shape})"))?;
                if native_verbose() {
                    logging::info!(
                        target: "native_lights", "the {what} loads ({}x{}, {} layers, {} levels)",
                        image.width,
                        image.height,
                        image.layers,
                        1 + image.mips.len()
                    );
                }
                Ok(image)
            })
        })();
        match image {
            Ok(i) => Some(i),
            Err(why) => {
                logging::warn!(target: "native_lights", "the {what} does not load: {why}");
                None
            }
        }
    };
    (
        decode(0, n, TextureDim::Cube, "normalization cube"),
        decode(1, a, TextureDim::D3, "attenuation volume"),
    )
}
