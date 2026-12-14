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
use h3_tags::shader::Halo3Shader;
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
    if lib.group_of(shader) == Some(h3_tags::shader::GROUP) {
        let Some(s) = lib
            .stored_bytes(shader, h3_tags::shader::GROUP, h3_tags::shader::ROOT)
            .and_then(Halo3Shader::parse)
        else {
            return Resolved::NoPicture(Some("(halo 3 shader: root does not read)".into()));
        };
        if s.blend_mode.blended() {
            return Resolved::NoPicture(None);
        }
        let Some(layer) = s.layers.iter().find(|l| l.drawn) else {
            return Resolved::NoPicture(Some("(halo 3 shader: no drawn layer)".into()));
        };
        let Some(key) = layer.maps[0] else {
            return Resolved::NoPicture(Some("(halo 3 shader: no base map)".into()));
        };
        let image = ACTIVE.with(|a| a.borrow_mut().as_mut().and_then(|art| art.image(key)));
        return match image {
            Some(image) => {
                let t = layer.transforms[0];
                Resolved::Picture {
                    image,
                    key: (key ^ (key >> 32)) as u32,
                    scale: [tiling(t[0]), tiling(t[1])],
                    mask: s.alpha_test.is_some(),
                }
            }
            None => Resolved::NoPicture(Some("(halo 3 shader: base map not in the texture pack)".into())),
        };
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
