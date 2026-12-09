//! A Halo 2 water shader's draw as a neutral water look.
//!
//! **What a Halo 2 water shader holds** (V: the 14 retail `water_pool`
//! instances, `h1_convert::shad::WATER_POOL`; `h2 shader` on Coagulation's
//! `coag_water_pool`; the ocean's pass, `shaders/tests/water_fresnel.rs`).
//! A retail map keeps a shader instance compiled: its parameters are slots
//! (bitmaps, colours, vectors) with no names, bound to a pass's texture
//! stages and constants by the template. The draw reads:
//!
//! | Stage or register | Holds |
//! |---|---|
//! | stage 0 | the ripple bump map (a 2D bitmap, tiled) |
//! | stage 1 | the reflection: a cube or a 2D bitmap on a pool; the mirror target `0x15` on the ocean |
//! | stage 2 | the refraction: the scene behind (target `0x16` on the ocean, the view's copy on a pool) |
//! | stage 3 | the facing-to-grazing Fresnel ramp |
//! | vertex constant `c[20]` | the ripple's tile, x and y scale |
//!
//! Stages 2 and 3 have no water-pack counterpart: the neutral stage copies
//! the scene itself and takes its Fresnel from the look's coefficient. A
//! retail instance carries no water colour; the ocean's definition holds the
//! reflection pass's clear colour, which is the look's flat colour.
//!
//! **The mapping** (the study's phase 5, `docs/engine/native-render/notes/2026-12-07-h3-water.md`
//! section 4(b)):
//!
//! | Halo 2 | `water_pack::Look` |
//! |---|---|
//! | ripple bump | the slope array, one slice, scrolled by [`SLOPE_SCROLL`]; the same slice at two scales stands for the main and aux waves |
//! | reflection cube | `environment` (a cube), the reflection option on |
//! | tile | the displacement and slope transforms' scale |
//! | colour | `water_color_pure`, the colour option `pure` |
//! | refraction | the option on, Halo 3's values ([`defaults`]) |
//!
//! There are no displacement maps: the displacement array is one flat slice
//! ([`FLAT_KEY`]) and its range is 0, so the surface does not move; the
//! waves are the ripple's slope alone, until authored.
//!
//! **S**: the values of [`defaults`] are Halo 3 Valhalla's
//! (`docs/games/h3/notes/2026-12-06-water-shader-evidence.md`) with the
//! cube's sun-spot cut and the reflection coefficient set for a low-range
//! Halo 2 cube; a retail frame is the check. **S**: the ripple bump is
//! taken as it decodes (its red and green biased about 128), not converted.

use level_packs::water_pack::{Layout, Look, MAPS, MapRef, Options, map as slot, param};
use map::TagId;
use tags_material::{Register, StageTexture, TextureSource};

use super::Gap;

/// The texture stage of the ripple bump, and of the reflection.
pub const RIPPLE_STAGE: usize = 0;
pub const REFLECTION_STAGE: usize = 1;

/// `c[20]`, the register the ripple's tile is bound to: `vertex_constants`
/// index 2 (`c[18 + 2]`).
pub const TILE_REGISTER: u8 = 2;

/// How far the aux ripple's offset moves a second (x, y). **S**.
pub const SLOPE_SCROLL: [f32; 2] = [0.02, -0.03];

/// The aux ripple's scale over the main's. **S**: any other than 1 keeps the
/// two from lying on each other.
pub const AUX_SCALE: f32 = 0.63;

/// The ocean's ripple repeats every this many world units: the grid has no
/// uv of its own on a plane, so the tile is per this length. **S**.
pub const OCEAN_REPEAT: f32 = 8.0;

/// The flat water colour of a pool, retail having none: a clear
/// blue-green. **S**.
pub const POOL_COLOUR: [f32; 3] = [0.06, 0.2, 0.24];

/// A texture-pack key above every bitmap's ([`key`]): the one flat
/// displacement slice every Halo 2 look names.
pub const FLAT_KEY: u64 = 0x4832_ffff_ffff_ffff;

const KEY_BASE: u64 = 0x4832_0000_0000_0000;

/// What a draw's water stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The BSP's water definition, drawn as a grid by the water end.
    Ocean,
    /// A `water_pool` or `water_pool_static` part of the structure.
    Pool,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ocean => "ocean",
            Self::Pool => "pool",
        }
    }
}

/// What a water shader's pass reads, from its resolved implementation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub kind: Kind,
    /// Image `image` of bitmap `bitmap`, the ripple (stage 0).
    pub ripple: (TagId, u32),
    /// Stage 1's bitmap when it is one: the reflection cube, or a 2D map
    /// that is no cube (the glue tells by the bitmap's shape).
    pub reflection: Option<(TagId, u32)>,
    /// The ripple's scale in u and v.
    pub tile: [f32; 2],
    /// The flat colour, where the shader or its definition gives one.
    pub colour: Option<[f32; 3]>,
}

/// The texture-pack key of image `image` of `bitmap`.
pub fn key(bitmap: TagId, image: u32) -> u64 {
    KEY_BASE | u64::from(bitmap.0) << 16 | u64::from(image & 0xffff)
}

/// The tile `registers` (a pass's vertex constants) bind: `c[20]`'s x and y
/// when both are written and finite, above 0.
pub fn tile_of(registers: &[Register]) -> Option<[f32; 2]> {
    let r = registers.iter().find(|r| r.index == TILE_REGISTER && r.written & 0b11 == 0b11)?;
    let tile = [r.value[0], r.value[1]];
    tile.iter().all(|v| v.is_finite() && *v > 0.0).then_some(tile)
}

/// The inputs of a water pass of `kind` from its implementation's stage
/// textures and vertex constants (`tags_material::ResolvedImplementation`'s
/// `textures` and `vertex_constants`). A gap when stage 0 is not a bitmap:
/// there is no ripple to take.
pub fn source_of(kind: Kind, textures: &[Option<StageTexture>; 4], vertex_constants: &[Register], colour: Option<[f32; 3]>) -> Result<Source, Gap> {
    let bitmap = |stage: usize| match textures[stage].map(|t| t.source) {
        Some(TextureSource::Bitmap { bitmap, image, .. }) => Some((bitmap, image)),
        _ => None,
    };
    let ripple = match (bitmap(RIPPLE_STAGE), textures[RIPPLE_STAGE].map(|t| t.source)) {
        (Some(ripple), _) => ripple,
        (None, None) => return Err(format!("{} water: stage {RIPPLE_STAGE} has no texture", kind.name())),
        (None, Some(other)) => return Err(format!("{} water: stage {RIPPLE_STAGE} is {other:?}, not the ripple bitmap", kind.name())),
    };
    Ok(Source { kind, ripple, reflection: bitmap(REFLECTION_STAGE), tile: tile_of(vertex_constants).unwrap_or([1.0, 1.0]), colour })
}

/// The values every Halo 2 look starts from (Halo 3 Valhalla's, with the
/// changes the module's doc gives), by [`param`] index.
pub fn defaults() -> [f32; param::COUNT] {
    let mut p = [0.0f32; param::COUNT];
    let mut set = |at: usize, v: &[f32]| p[at..at + v.len()].copy_from_slice(v);
    set(param::SLOPE_RANGE, &[0.5, 0.4]);
    // No displacement: the range is 0, so the flat slice moves nothing.
    set(param::DISPLACEMENT_RANGE, &[0.0, 0.0, 0.0]);
    // `wave_height` and `_aux` scale the ripple's slope (their square roots
    // are the weights); with no displacement they move nothing.
    set(param::WAVE_HEIGHT, &[0.25, 0.36]);
    set(param::CHOPPINESS, &[1.0, 0.5, 0.4]);
    set(param::WAVE_VISUAL_DAMPING_DISTANCE, &[24.0]);
    set(param::GLOBALSHAPE_INFLUENCE_DEPTH, &[1.0]);
    set(param::WATERCOLOR_COEFFICIENT, &[1.0]);
    // A low-range cube: its alpha is 1 (DXT1), so the sun-spot cut of 1
    // keeps the whole reflection as the sky term.
    set(param::REFLECTION_COEFFICIENT, &[1.0, 1.0, 0.5]);
    set(param::REFRACTION_TEXCOORD_SHIFT, &[0.12, 3.0, 1000.0, 1.0, 0.95]);
    set(param::BANKALPHA_INFLUENCE_DEPTH, &[0.22, 0.1]);
    set(param::FOAM_HEIGHT, &[0.5, 2.0]);
    p
}

/// The look of `source` named `name`: its ripple as the slope array (key
/// [`key`] of the ripple), its reflection as the cube when `cube` is the
/// key of the stacked cube the glue made of it.
pub fn look_of(name: &str, source: &Source, cube: Option<u64>) -> Look {
    let mut p = defaults();
    let [tx, ty] = source.tile;
    // The main ripple at the tile, the aux at a different scale, moving.
    p[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4].copy_from_slice(&[tx, ty, 0.0, 0.0]);
    p[param::SLOPE_XFORM..param::SLOPE_XFORM + 4].copy_from_slice(&[tx * AUX_SCALE, ty * AUX_SCALE, 0.0, 0.0]);
    p[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2].copy_from_slice(&SLOPE_SCROLL);
    let colour = source.colour.unwrap_or(POOL_COLOUR);
    p[param::WATER_COLOR_PURE..param::WATER_COLOR_PURE + 3].copy_from_slice(&colour);
    let mut maps = [MapRef::default(); MAPS];
    maps[slot::DISPLACEMENT] = MapRef { key: FLAT_KEY, layout: Layout::Array, layers: 0, clamp: false };
    maps[slot::SLOPE] = MapRef { key: key(source.ripple.0, source.ripple.1), layout: Layout::Array, layers: 0, clamp: false };
    if let Some(cube) = cube {
        maps[slot::ENVIRONMENT] = MapRef { key: cube, layout: Layout::Cube, layers: 6, clamp: true };
    }
    Look {
        name: name.to_owned(),
        options: Options { global_shape: 0, foam: 0, reflection: u8::from(cube.is_some()), refraction: 1, bank_alpha: 0, watercolor: 0 },
        params: p,
        maps,
    }
}
