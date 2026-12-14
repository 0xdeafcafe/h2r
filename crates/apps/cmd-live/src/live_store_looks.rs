//! The pictures of a store level's surfaces (docs/live/live-server/art/live-art.md, "Store levels"): what
//! `live_looks` and the model sources draw a Halo 1 or Halo 3 material as,
//! where the Halo 2 readers (`live_models::shader_bitmaps`) find a bitmap
//! list that is not there.
//!
//! - **Halo 3.** A level's materials are stored Halo 3 shaders (group
//!   `rmsh`, `h3_tags::shader`), a fixed root that names its maps by key.
//!   The built map carries no Halo 3 bitmap: the pixels are in the level's
//!   texture packs (`<data>/materials/<stem>-bsp<N>/textures.h2tp`,
//!   `level_packs::texture_pack`), one per BSP, each holding the maps of its
//!   own materials and of the level's object materials. The base map of the
//!   first drawn layer is the picture, tiled by that layer's scale.
//! - **Halo 1.** A level's materials are Halo 1 shader tags (`senv`, `soso`,
//!   `h1_contract::shaders`) whose base map is a converted `bitm` in the
//!   map, decoded as any Halo 2 bitmap.
//!
//! Transparent groups and blend modes (glass, water, glows) get no picture
//! here, as Halo 2's do not; a material with no base map or whose map the
//! pack lacks is a gap named in the manifest's `shaders` note.
//!
//! The packs belong to the level being loaded: [`activate`] opens them for
//! the thread that loads it, so a model source reads them without carrying
//! them through every signature.

use std::cell::RefCell;
use std::fs::File;
use std::path::PathBuf;

use assets::ResourceFiles;
use h3_tags::shader::{Albedo, BlendMode, Family, Halo3Shader};
use level_packs::texture_pack::{self, Curve, Format, Index, Texture};
use map::TagId;
use tags_material::{H1Group, ShaderLibrary};

use crate::live_geometry::MapReader;
use crate::live_models::{self, Image};

/// A level's texture packs, opened.
struct StoreArt {
    packs: Vec<Index<File>>,
}

impl StoreArt {
    /// The pictures of the key `key`, from the first pack that has it.
    fn image(&mut self, key: u64) -> Option<Image> {
        self.packs.iter_mut().find_map(|p| match p.read(key) {
            Ok(Some(t)) => image_of(&t),
            _ => None,
        })
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<StoreArt>> = const { RefCell::new(None) };
}

/// Keeps a level's packs open for this thread until dropped.
pub struct Active;

impl Drop for Active {
    fn drop(&mut self) {
        ACTIVE.with(|a| *a.borrow_mut() = None);
    }
}

/// Opens the packs at `paths` (a store level's, `live_halo1::Halo1Map::packs`;
/// none for any other map) for the level this thread loads.
pub fn activate(paths: &[PathBuf]) -> Active {
    let packs: Vec<Index<File>> = paths
        .iter()
        .filter_map(|p| match File::open(p).map_err(|e| e.to_string()).and_then(|f| Index::new(f).map_err(|e| e.to_string())) {
            Ok(i) => Some(i),
            Err(e) => {
                eprintln!("store levels: {}: {e}", p.display());
                None
            }
        })
        .collect();
    ACTIVE.with(|a| *a.borrow_mut() = (!packs.is_empty()).then_some(StoreArt { packs }));
    Active
}

/// A pack texture's first level as a picture, in display encoding: a
/// linear map is encoded as sRGB; the gamma 2 and sRGB maps are drawn as
/// stored. A normal map (two channels) is no picture.
fn image_of(t: &Texture) -> Option<Image> {
    if t.format == Format::Bc5 {
        return None;
    }
    let mut rgba = texture_pack::decode(t.format, t.width, t.height, t.levels.first()?);
    if t.curve == Curve::Linear {
        for px in rgba.as_chunks_mut::<4>().0.iter_mut() {
            for c in &mut px[..3] {
                let v = f32::from(*c) / 255.0;
                let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
                *c = (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }
    Some(Image { width: t.width, height: t.height, rgba })
}

/// What a shader tag is, as a surface picture.
pub enum Resolved {
    /// Not a Halo 1 or Halo 3 store shader: the Halo 2 readers go on.
    NotStore,
    /// A store shader with no picture: a blended one (drawn as glass, water
    /// or a layer), or a solid one left in its class colour for the reason
    /// given (counted in the `shaders` note).
    NoPicture(Option<String>),
    /// A solid shader's base map.
    Picture {
        image: Image,
        /// A key of the picture, one per map in the level (the pack's key
        /// folded to 32 bits; the bitmap tag for Halo 1).
        key: u32,
        /// How often it tiles per texture coordinate (u, v).
        scale: [f32; 2],
        /// Alpha tested: cut out where the picture's alpha is low.
        mask: bool,
    },
}

/// A scale as a tiling count: finite and positive, else 1.
fn tiling(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 1.0 }
}

/// Reads the picture of `shader` when it is a Halo 1 or Halo 3 store shader
/// (`lib` is the map's shader library). Never panics: a root that does not
/// read, a map the pack lacks or a bitmap that does not decode is
/// [`Resolved::NoPicture`] with the reason.
pub fn resolve(map: &mut MapReader, files: &mut ResourceFiles, lib: &ShaderLibrary, shader: TagId) -> Resolved {
    resolve_for(map, files, lib, shader, false)
}

/// [`resolve`] for a sky layer when `sky`: a sky's clouds, glows and haze
/// are blended shaders whose pictures are the sky, so a Halo 3 blended
/// shader keeps its picture there; a solid one with no map is not drawn as
/// a flat colour (the sky's own colours, `asset.extras.sky`, fill it).
pub fn resolve_for(
    map: &mut MapReader,
    files: &mut ResourceFiles,
    lib: &ShaderLibrary,
    shader: TagId,
    sky: bool,
) -> Resolved {
    if lib.group_of(shader) == Some(h3_tags::shader::GROUP) {
        let Some(s) = lib
            .stored_bytes(shader, h3_tags::shader::GROUP, h3_tags::shader::ROOT)
            .and_then(Halo3Shader::parse)
        else {
            return Resolved::NoPicture(Some("(halo 3 shader: root does not read)".into()));
        };
        return resolve_h3(&s, sky);
    }
    let Some(group) = lib.h1_group(shader) else {
        return Resolved::NotStore;
    };
    let (base, mask) = match group {
        H1Group::Senv => lib
            .h1_bytes(shader, h1_contract::shaders::environment::ROOT_LEN)
            .and_then(|b| h1_contract::shaders::environment::Environment::read(b).ok())
            .map(|e| (e.base, e.alpha_tested())),
        H1Group::Soso => lib
            .h1_bytes(shader, h1_contract::shaders::model::ROOT_LEN)
            .and_then(|b| h1_contract::shaders::model::Model::read(b).ok())
            .map(|m| (m.base, false)),
        // The transparent groups are glass, water, glows and layers.
        _ => return Resolved::NoPicture(None),
    }
    .unwrap_or((None, false));
    let Some(base) = base else {
        return Resolved::NoPicture(Some("(halo 1 shader: no base map)".into()));
    };
    match live_models::decode_bitmap(map, files, TagId(base.id)) {
        Ok(image) => Resolved::Picture { image, key: base.id, scale: [1.0, 1.0], mask },
        Err(_) => Resolved::NoPicture(Some("(halo 1 shader: base map does not decode)".into())),
    }
}

/// How a Halo 3 stored shader blends, as a sky layer says it
/// (`live_sky::sky_blend`): `additive`, `alpha` or `opaque`; `None` for any
/// other shader.
pub fn sky_blend(lib: &ShaderLibrary, shader: TagId) -> Option<&'static str> {
    if lib.group_of(shader) != Some(h3_tags::shader::GROUP) {
        return None;
    }
    let s = lib
        .stored_bytes(shader, h3_tags::shader::GROUP, h3_tags::shader::ROOT)
        .and_then(Halo3Shader::parse)?;
    Some(match s.blend_mode {
        BlendMode::OPAQUE => "opaque",
        BlendMode::ADDITIVE => "additive",
        _ => "alpha",
    })
}

/// A Halo 3 stored material's picture: the first of its maps the level's
/// packs hold, in the order the shader's albedo draws them (the first drawn
/// layer's base, then its detail, the second and third detail maps, the
/// self-illumination map), tinted by `albedo_color` where the albedo
/// multiplies it in; a material with no map at all (a constant colour, or
/// a plain tint) is a 4 x 4 picture of that colour. A blended material
/// (glass, water, glows) has none, except in a sky.
fn resolve_h3(s: &Halo3Shader, sky: bool) -> Resolved {
    if s.blend_mode.blended() && !sky {
        return Resolved::NoPicture(None);
    }
    let layer = s.layers.iter().find(|l| l.drawn);
    // (key, tiling transform, is the base map)
    let mut maps: Vec<(u64, [f32; 4], bool)> = Vec::new();
    if let Some(l) = layer {
        if s.albedo != Albedo::ConstantColor {
            for k in 0..2 {
                if let Some(key) = l.maps[k] {
                    maps.push((key, l.transforms[k], k == 0));
                }
            }
        }
    }
    if s.albedo != Albedo::ConstantColor {
        if let Some(key) = s.second {
            maps.push((key, s.second_transform, false));
        }
        if let Some(key) = s.third {
            maps.push((key, s.third_transform, false));
        }
    }
    if let Some(i) = &s.self_illum
        && let Some(key) = i.maps[0]
    {
        maps.push((key, i.transforms[0], false));
    }
    let mut missing = false;
    for (key, t, base) in maps {
        let image = ACTIVE.with(|a| a.borrow_mut().as_mut().and_then(|art| art.image(key)));
        let Some(mut image) = image else {
            missing = true;
            continue;
        };
        if base && s.family == Family::Standard && s.albedo == Albedo::Default {
            tint(&mut image, s.albedo_color);
        }
        return Resolved::Picture {
            image,
            key: (key ^ (key >> 32)) as u32,
            scale: [tiling(t[0]), tiling(t[1])],
            mask: base && s.alpha_test.is_some(),
        };
    }
    if sky {
        return Resolved::NoPicture(None);
    }
    if !missing && s.family != Family::Decal && s.family != Family::Halogram {
        if let Some(px) = colour_pixel(s.albedo_color) {
            let key = px.iter().fold(0x811c_9dc5_u32, |h, &b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)) | 0x8000_0000;
            let image = Image { width: 4, height: 4, rgba: px.repeat(16) };
            return Resolved::Picture { image, key, scale: [1.0, 1.0], mask: false };
        }
    }
    Resolved::NoPicture(Some(
        if missing { "(halo 3 shader: map not in the texture pack)" } else { "(halo 3 shader: no map and no colour)" }
            .into(),
    ))
}

/// `albedo_color` as an opaque display-encoded pixel; `None` when it is
/// not a colour (non-finite or far out of range).
fn colour_pixel(c: [f32; 4]) -> Option<[u8; 4]> {
    if c[..3].iter().any(|v| !v.is_finite() || *v < 0.0 || *v > 8.0) {
        return None;
    }
    let enc = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0 + 0.5) as u8
    };
    Some([enc(c[0]), enc(c[1]), enc(c[2]), 255])
}

/// Multiplies a picture by `albedo_color` (display-encoded picture, linear
/// colour: the colour is encoded first). Anything near white, or that is
/// not a colour, leaves it as it is.
fn tint(image: &mut Image, c: [f32; 4]) {
    let Some(t) = colour_pixel(c) else { return };
    if t[..3].iter().all(|&v| v >= 250) {
        return;
    }
    for px in image.rgba.as_chunks_mut::<4>().0.iter_mut() {
        for k in 0..3 {
            px[k] = (u16::from(px[k]) * u16::from(t[k]) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linear_map_is_drawn_as_srgb_and_a_normal_map_is_no_picture() {
        let mut t = Texture {
            key: 1,
            width: 1,
            height: 1,
            format: Format::Rgba8,
            curve: Curve::Linear,
            levels: vec![vec![128, 0, 255, 200]],
        };
        let img = image_of(&t).unwrap();
        assert!(img.rgba[0] > 128 && img.rgba[1] == 0 && img.rgba[2] == 255 && img.rgba[3] == 200);
        t.curve = Curve::Srgb;
        assert_eq!(image_of(&t).unwrap().rgba, vec![128, 0, 255, 200]);
        t.format = Format::Bc5;
        assert!(image_of(&t).is_none());
    }

    #[test]
    fn a_scale_that_is_not_a_tiling_is_one() {
        assert_eq!(tiling(4.0), 4.0);
        assert_eq!(tiling(0.0), 1.0);
        assert_eq!(tiling(f32::NAN), 1.0);
    }
}
