//! A world material's bounce colour and glow, read from its `shad` tag
//! (docs/engine/native-render/lighting/dynamic-cluster-light.md, "Probe
//! volume"): the albedo a ray that hits the material bounces and the
//! radiance it emits, with no lightmap read.
//!
//! The decode is the one Studio's offline baker uses
//! (`cmd-live`'s `lighting::gi::disc`), kept here so the renderer and the
//! baker read a material one way.

use std::collections::HashMap;
use std::io::{Read, Seek};

use assets::ResourceFiles;
use map::{FourCC, Map, TagId};
use tags::{DecodedTag, TagData, geometry::TagView};

/// The bounce colour's luminance is held in this range (live-gi.md,
/// "Albedo and normals").
pub const ALBEDO_LUMINANCE: (f32, f32) = (0.05, 0.85);

/// A linear colour.
pub type V3 = [f32; 3];

/// The words of a `shad`'s parameter block (`+0x0c`, element 0) live GI
/// reads (docs/formats/tags, `defs/shad.txt`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShaderParams {
    pub base_map: Option<TagId>,
    pub self_illum_map: Option<TagId>,
    pub colour: V3,
    /// `lightmap_emission`, "lightmap emission strength".
    pub power: f32,
}

impl ShaderParams {
    /// An explicit emission strength can light a uniform panel without a
    /// mask. A colour alone is also used by non-emitting materials.
    pub fn glows(&self) -> bool {
        (self.self_illum_map.is_some() || self.power > 0.0)
            && self.colour.iter().any(|&c| c > 0.0)
    }

    pub fn decode(element: &[u8]) -> Option<Self> {
        let word = |at: usize| element.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        let id = |at: usize| word(at).map(TagId).filter(|&t| t != TagId::NULL);
        let f = |at: usize| word(at).map(f32::from_bits).filter(|x| x.is_finite()).unwrap_or(0.0);
        (element.len() >= 0x20).then(|| Self {
            base_map: id(0x4),
            self_illum_map: id(0xc),
            colour: [f(0x10), f(0x14), f(0x18)],
            power: f(0x1c),
        })
    }
}

/// `shader`'s parameter block, `None` for a tag that is not a `shad` (or
/// is null, or holds no element).
pub fn shader_params<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Result<Option<ShaderParams>, String> {
    if shader == TagId::NULL {
        return Ok(None);
    }
    let tag = map.tag(shader).map_err(|e| e.to_string())?.clone();
    if tag.group != FourCC(*b"shad") {
        return Ok(None);
    }
    let Some(location) = tag.location else { return Ok(None) };
    let bytes = map.read_tag_bytes(shader).map_err(|e| e.to_string())?;
    let view = TagView::new(&bytes, location.address);
    let head = view.at(0, 0x54).map_err(|e| e.to_string())?;
    if let Ok(elements) = view.block(head, 0x0c, 0x50) {
        return Ok(elements.first().and_then(|e| ShaderParams::decode(e)));
    }
    // The block may sit outside the shader's own payload (data the map
    // shares between tags): read its first element from the map's
    // metadata at its address.
    let count = u32::from_le_bytes(head[0x0c..0x10].try_into().expect("four bytes"));
    let address = u32::from_le_bytes(head[0x10..0x14].try_into().expect("four bytes"));
    if count == 0 {
        return Ok(None);
    }
    let offset = map.file_offset(address, 0x50).map_err(|e| e.to_string())?;
    let element = map.read_file_range(offset, 0x50).map_err(|e| e.to_string())?;
    Ok(ShaderParams::decode(&element))
}

fn luminance(c: V3) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Scales a colour so its luminance is inside [`ALBEDO_LUMINANCE`].
pub fn held(c: V3) -> V3 {
    let l = luminance(c);
    if l <= 0.0 || !l.is_finite() {
        return [ALBEDO_LUMINANCE.0; 3];
    }
    let target = l.clamp(ALBEDO_LUMINANCE.0, ALBEDO_LUMINANCE.1);
    c.map(|v| v * target / l)
}

/// A bitmap's mean colour, from its smallest 2D level; `None` for a
/// palette format or a bitmap with no 2D image.
pub fn mean<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bitmap: TagId,
    cache: &mut HashMap<TagId, Option<V3>>,
) -> Result<Option<V3>, String> {
    if let Some(&c) = cache.get(&bitmap) {
        return Ok(c);
    }
    let TagData::Bitmap(b) = DecodedTag::read(map, bitmap).map_err(|e| e.to_string())?.data else {
        cache.insert(bitmap, None);
        return Ok(None);
    };
    let value = match b.images.first() {
        Some(frame)
            if frame.kind == tags::TextureKind::D2
                && !matches!(frame.format, tags::PixelFormat::P8 | tags::PixelFormat::P8Bump) =>
        {
            let decoded = assets::decode_image(frame, files).map_err(|e| e.to_string())?;
            decoded
                .levels
                .iter()
                .filter(|l| l.face == 0 && l.depth == 1 && !l.rgba.is_empty())
                .max_by_key(|l| l.level)
                .map(|l| {
                    let n = (l.rgba.len() / 4).max(1) as f64;
                    let mut sum = [0.0f64; 3];
                    for px in l.rgba.chunks_exact(4) {
                        for k in 0..3 {
                            sum[k] += f64::from(px[k]);
                        }
                    }
                    sum.map(|s| (s / n / 255.0) as f32)
                })
        }
        _ => None,
    };
    cache.insert(bitmap, value);
    Ok(value)
}

/// What one material gives a ray that hits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialLook {
    /// The bounce colour, its luminance held in [`ALBEDO_LUMINANCE`].
    pub albedo: V3,
    /// The radiance a glowing material emits (page units); 0 for most.
    pub emission: V3,
    /// A glowing material's explicit `lightmap_emission`, 0 where unset.
    /// A transparent part emits into the probes only with one
    /// (`gi_volume::glowing_transparents`).
    pub bake_power: f32,
}

impl Default for MaterialLook {
    fn default() -> Self {
        Self { albedo: [0.5; 3], emission: [0.0; 3], bake_power: 0.0 }
    }
}

/// The look of each of `shaders` (a world's material slots): a base map's
/// mean as the albedo (grey where it has none), and a glowing material's
/// colour times its self-illumination map's mean times its power as the
/// emission. A shader that does not read keeps the grey default.
pub fn looks<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, shaders: &[TagId]) -> Vec<MaterialLook> {
    let mut means: HashMap<TagId, Option<V3>> = HashMap::new();
    shaders
        .iter()
        .map(|&shader| {
            let mut look = MaterialLook::default();
            let Ok(params) = shader_params(map, shader) else { return look };
            if let Some(Ok(Some(c))) = params.and_then(|p| p.base_map).map(|b| mean(map, files, b, &mut means)) {
                look.albedo = held(c);
            }
            if let Some(p) = params.filter(ShaderParams::glows) {
                let map_mean = match p.self_illum_map {
                    Some(id) => mean(map, files, id, &mut means).ok().flatten().unwrap_or([1.0; 3]),
                    None => [1.0; 3],
                };
                let power = if p.power > 0.0 { p.power } else { 1.0 };
                look.emission = std::array::from_fn(|k| p.colour[k] * map_mean[k] * power);
                look.bake_power = p.power.max(0.0);
            }
            look
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_parameters_decode_the_glow_and_its_maps() {
        let mut e = vec![0u8; 0x50];
        e[0x4..0x8].copy_from_slice(&7u32.to_le_bytes());
        e[0xc..0x10].copy_from_slice(&u32::MAX.to_le_bytes());
        e[0x10..0x14].copy_from_slice(&1.0f32.to_le_bytes());
        let p = ShaderParams::decode(&e).unwrap();
        assert_eq!((p.base_map, p.self_illum_map), (Some(TagId(7)), None));
        assert!(!p.glows(), "a colour alone does not glow");
        e[0x1c..0x20].copy_from_slice(&2.5f32.to_le_bytes());
        assert!(ShaderParams::decode(&e).unwrap().glows(), "an unmasked panel with authored emission");
        e[0xc..0x10].copy_from_slice(&9u32.to_le_bytes());
        let p = ShaderParams::decode(&e).unwrap();
        assert!(p.glows() && p.power == 2.5);
        assert!(ShaderParams::decode(&e[..0x10]).is_none());
    }

    #[test]
    fn bounce_colours_are_held_in_range() {
        let dark = held([0.001, 0.001, 0.001]);
        let l = luminance(dark);
        assert!((l - ALBEDO_LUMINANCE.0).abs() < 1e-5, "{l}");
        let bright = held([1.0, 1.0, 1.0]);
        assert!((luminance(bright) - ALBEDO_LUMINANCE.1).abs() < 1e-5);
        let mid = held([0.3, 0.2, 0.1]);
        assert!((luminance(mid) - luminance([0.3, 0.2, 0.1])).abs() < 1e-5, "in range: unchanged");
        assert_eq!(held([0.0; 3]), [ALBEDO_LUMINANCE.0; 3]);
        // The hue is kept.
        assert!(mid[0] > mid[1] && mid[1] > mid[2]);
    }
}
