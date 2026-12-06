//! `sotr`, transparent generic (the page's "The nine groups"): up to four
//! maps and up to seven combiner stages, the programmable one of Halo 1's
//! shaders.
//!
//! The root holds the extra layers block (`+0x48`, one shader reference
//! per element), the maps block (`+0x54`) and the stages block (`+0x60`).

use super::{
    Animation, BlockShape, Fields, Group, Maps, Ref, Resolve, Result, Shape, Slot, bitmap, lens,
    named,
};

/// Root length (V: every `sotr` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x6c;

/// Framebuffer blend function (`u16`).
pub const BLEND: usize = 0x2c;
/// Framebuffer fade mode (`u16`): 0 none, 1 fade when perpendicular, 2
/// fade when parallel.
pub const FADE: usize = 0x2e;
/// Lens flare reference.
pub const LENS: usize = 0x38;
/// Extra layers block.
pub const LAYERS: usize = 0x48;
/// Maps block.
pub const MAPS: usize = 0x54;
/// Stages block.
pub const STAGES: usize = 0x60;

/// Bytes per map element.
pub const MAP_STRIDE: usize = 0x64;
/// A map's bitmap reference, in its element.
pub const MAP_BITMAP: usize = 0x1c;
/// A map's u scale (`f32`), then its v scale, in its element.
pub const MAP_SCALE: usize = 0x04;
/// A map's u animation run; v follows `0x10` later.
pub const MAP_ANIMATION: usize = 0x2c;
/// Bytes per extra layer element: one shader reference.
pub const LAYER_STRIDE: usize = 0x10;

/// Bytes per stage element.
pub const STAGE_STRIDE: usize = 0x70;
/// A stage's flags (`u16`): bit 0 colour mux, bit 1 alpha mux, bit 2
/// colour 0 runs between its bounds by the object's A output.
pub const STAGE_FLAGS: usize = 0x00;
/// Stage flags bit 2.
pub const STAGE_A_OUT_COLOR0: u16 = 4;
/// Colour 0's lower bound (alpha, red, green, blue as `f32`).
pub const STAGE_C0_LOWER: usize = 0x0c;
/// Colour 0's upper bound.
pub const STAGE_C0_UPPER: usize = 0x1c;
/// The four colour inputs A to D (`u16` input, `u16` mapping each).
pub const STAGE_INPUTS: usize = 0x3c;
/// The output of the A x B + C x D sum (`u16`).
pub const STAGE_SUM_OUT: usize = 0x54;

const MAP_SLOTS: [Slot; 1] = [bitmap(MAP_BITMAP, "map")];
const LAYER_SLOTS: [Slot; 1] = [Slot {
    at: 0,
    target: b"shdr",
    role: "extra layer",
}];
const LAYERS_BLOCK: BlockShape = BlockShape {
    at: LAYERS,
    stride: LAYER_STRIDE,
    role: "extra layers",
    refs: &LAYER_SLOTS,
    blocks: &[],
};
const MAPS_BLOCK: BlockShape = BlockShape {
    at: MAPS,
    stride: MAP_STRIDE,
    role: "maps",
    refs: &MAP_SLOTS,
    blocks: &[],
};
const STAGES_BLOCK: BlockShape = BlockShape {
    at: STAGES,
    stride: STAGE_STRIDE,
    role: "stages",
    refs: &[],
    blocks: &[],
};

/// Every reference and block of a `sotr` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[lens(LENS)],
    blocks: &[LAYERS_BLOCK, MAPS_BLOCK, STAGES_BLOCK],
};

/// A `sotr` root.
#[derive(Clone, Copy, Debug)]
pub struct Generic<'a> {
    f: Fields<'a>,
}

impl<'a> Generic<'a> {
    /// Reads a `sotr` root.
    pub fn read(d: &'a [u8]) -> Result<Self> {
        let f = Fields::new(Group::Generic, d, ROOT_LEN)?;
        Ok(Self { f })
    }

    /// [`BLEND`].
    pub fn blend(&self) -> u16 {
        self.f.u16(BLEND)
    }

    /// [`FADE`].
    pub fn fade(&self) -> u16 {
        self.f.u16(FADE)
    }

    /// The maps.
    pub fn maps_list<'r>(&self, resolve: &Resolve<'r>) -> Result<Vec<Map>> {
        let Some(bytes) = self.f.elements(&MAPS_BLOCK, resolve)? else {
            return Ok(Vec::new());
        };
        bytes
            .chunks_exact(MAP_STRIDE)
            .map(Map::read)
            .collect::<Result<_>>()
    }

    /// The stages.
    pub fn stages<'r>(&self, resolve: &Resolve<'r>) -> Result<Vec<Stage>> {
        let Some(bytes) = self.f.elements(&STAGES_BLOCK, resolve)? else {
            return Ok(Vec::new());
        };
        bytes
            .chunks_exact(STAGE_STRIDE)
            .map(Stage::read)
            .collect::<Result<_>>()
    }

    /// The first map's bitmap as the base.
    pub fn maps<'r>(&self, resolve: &Resolve<'r>) -> Result<Maps> {
        Ok(Maps {
            base: self.maps_list(resolve)?.first().and_then(|m| m.bitmap),
            ..Maps::default()
        })
    }

    /// The shader each extra layer names.
    pub fn layers<'r>(&self, resolve: &Resolve<'r>) -> Result<Vec<Ref>> {
        let Some(bytes) = self.f.elements(&LAYERS_BLOCK, resolve)? else {
            return Ok(Vec::new());
        };
        bytes
            .chunks_exact(LAYER_STRIDE)
            .map(|e| Fields::new(Group::Generic, e, LAYER_STRIDE)?.reference(LAYER_SLOTS[0]))
            .collect()
    }
}

/// One map of a `sotr`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map {
    /// The bitmap, `None` for a null reference.
    pub bitmap: Option<Ref>,
    /// The u and v scale.
    pub scale: [f32; 2],
    /// The u animation run.
    pub u_animation: Animation,
    /// The v animation run.
    pub v_animation: Animation,
}

impl Map {
    /// Reads one element of the maps block.
    pub fn read(e: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Generic, e, MAP_STRIDE)?;
        Ok(Self {
            bitmap: named(f.reference(MAP_SLOTS[0])?),
            scale: [f.f32(MAP_SCALE), f.f32(MAP_SCALE + 4)],
            u_animation: Animation::read(&f, MAP_ANIMATION),
            v_animation: Animation::read(&f, MAP_ANIMATION + 0x10),
        })
    }
}

/// One combiner stage of a `sotr`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    /// [`STAGE_FLAGS`].
    pub flags: u16,
    /// Colour 0's lower bound, alpha first.
    pub color0_lower: [f32; 4],
    /// Colour 0's upper bound, alpha first.
    pub color0_upper: [f32; 4],
    /// The colour inputs A to D as (input, mapping).
    pub inputs: [(u16, u16); 4],
    /// [`STAGE_SUM_OUT`].
    pub sum_output: u16,
}

impl Stage {
    /// Reads one element of the stages block.
    pub fn read(e: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Generic, e, STAGE_STRIDE)?;
        let four = |at: usize| std::array::from_fn(|i| f.f32(at + 4 * i));
        Ok(Self {
            flags: f.u16(STAGE_FLAGS),
            color0_lower: four(STAGE_C0_LOWER),
            color0_upper: four(STAGE_C0_UPPER),
            inputs: std::array::from_fn(|i| {
                (f.u16(STAGE_INPUTS + 4 * i), f.u16(STAGE_INPUTS + 4 * i + 2))
            }),
            sum_output: f.u16(STAGE_SUM_OUT),
        })
    }
}
