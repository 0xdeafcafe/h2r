//! `schi`, transparent chicago, and `scex`, its Custom Edition extension
//! (the page's "The nine groups"): a list of up to four maps, each with its
//! own colour and alpha function, and a framebuffer blend.
//!
//! The root holds the extra layers block (`+0x48`, one shader reference
//! per element) and the maps block (`+0x54`); an `scex` adds a second maps
//! block (`+0x60`, the two-stage maps) and its root is 12 bytes longer.

use super::{
    Animation, BlockShape, Fields, Group, Maps, Ref, Resolve, Result, Shape, Slot, bitmap, lens,
    named,
};

/// `schi` root length (V: every `schi` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x6c;
/// `scex` root length (V: every `scex` of Custom Edition).
pub const EXTENDED_ROOT_LEN: usize = 0x78;

/// Numeric counter limit (`u8`): the largest number a numeric shader counts.
pub const COUNTER_LIMIT: usize = 0x28;
/// Flags (`u8`): bit 3 the first map is in screen space, bit 7 numeric.
pub const FLAGS: usize = 0x29;
/// Flags bit 3.
pub const SCREENSPACE: u8 = 1 << 3;
/// Flags bit 7: the shader draws one digit of a number.
pub const NUMERIC: u8 = 1 << 7;
/// First map type (`u16`): 0 a 2D map, the others reflection cubes and
/// object-centred maps.
pub const FIRST_MAP_TYPE: usize = 0x2a;
/// Framebuffer blend function (`u16`).
pub const BLEND: usize = 0x2c;
/// Framebuffer fade mode (`u16`): 0 none, 1 fade when perpendicular, 2
/// fade when parallel.
pub const FADE: usize = 0x2e;
/// Lens flare reference.
pub const LENS: usize = 0x38;
/// Extra layers block: one shader reference per element.
pub const LAYERS: usize = 0x48;
/// The maps block.
pub const MAPS: usize = 0x54;
/// The `scex` two-stage maps block.
pub const MAPS_TWO_STAGE: usize = 0x60;
/// `schi` extra flags (`u32`); bit 1 takes the engine's own number.
pub const EXTRA_FLAGS: usize = 0x60;
/// Extra flags bit 1.
pub const ENGINE_NUMBER: u32 = 1 << 1;

/// Bytes per map element.
pub const MAP_STRIDE: usize = 0xdc;
/// A map's bitmap reference, in its element.
pub const MAP_BITMAP: usize = 0x6c;
/// A map's u scale (`f32`), in its element.
pub const MAP_U_SCALE: usize = 0x54;
/// A map's colour function (`u16`): how this map and the next combine.
pub const MAP_COLOR_FUNCTION: usize = 0x2c;
/// A map's alpha function (`u16`).
pub const MAP_ALPHA_FUNCTION: usize = 0x2e;
/// A map's u animation run; v follows `0x10` later.
pub const MAP_ANIMATION: usize = 0xa4;
/// Bytes per extra layer element: one shader reference.
pub const LAYER_STRIDE: usize = 0x10;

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
const TWO_STAGE_BLOCK: BlockShape = BlockShape {
    at: MAPS_TWO_STAGE,
    stride: MAP_STRIDE,
    role: "two-stage maps",
    refs: &MAP_SLOTS,
    blocks: &[],
};

/// Every reference and block of a `schi` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[lens(LENS)],
    blocks: &[LAYERS_BLOCK, MAPS_BLOCK],
};

/// Every reference and block of an `scex`.
pub const EXTENDED_SHAPE: Shape = Shape {
    refs: &[lens(LENS)],
    blocks: &[LAYERS_BLOCK, MAPS_BLOCK, TWO_STAGE_BLOCK],
};

/// A `schi` or `scex` root.
#[derive(Clone, Copy, Debug)]
pub struct Chicago<'a> {
    group: Group,
    f: Fields<'a>,
}

impl<'a> Chicago<'a> {
    /// Reads a root of `group` (`schi` or `scex`).
    pub fn read(group: Group, d: &'a [u8]) -> Result<Self> {
        assert!(matches!(group, Group::Chicago | Group::ChicagoExtended));
        let f = Fields::new(group, d, group.root_len())?;
        Ok(Self { group, f })
    }

    /// [`COUNTER_LIMIT`].
    pub fn counter_limit(&self) -> u8 {
        self.f.u8(COUNTER_LIMIT)
    }

    /// [`FLAGS`].
    pub fn flags(&self) -> u8 {
        self.f.u8(FLAGS)
    }

    /// Whether the shader draws one digit of a number.
    pub fn numeric(&self) -> bool {
        self.flags() & NUMERIC != 0
    }

    /// [`FIRST_MAP_TYPE`].
    pub fn first_map_type(&self) -> u16 {
        self.f.u16(FIRST_MAP_TYPE)
    }

    /// [`BLEND`].
    pub fn blend(&self) -> u16 {
        self.f.u16(BLEND)
    }

    /// [`FADE`].
    pub fn fade(&self) -> u16 {
        self.f.u16(FADE)
    }

    /// [`EXTRA_FLAGS`], of a `schi` (an `scex` has none there).
    pub fn extra_flags(&self) -> Option<u32> {
        (self.group == Group::Chicago).then(|| self.f.u32(EXTRA_FLAGS))
    }

    /// The elements of the maps block, then (an `scex`) of the two-stage
    /// block, each as a [`Map`].
    pub fn maps_list<'r>(&self, resolve: &Resolve<'r>) -> Result<Vec<Map<'r>>> {
        let mut out = Vec::new();
        for b in self.group.shape().blocks.iter().filter(|b| b.at != LAYERS) {
            if let Some(bytes) = self.f.elements(b, resolve)? {
                for e in bytes.chunks_exact(MAP_STRIDE) {
                    out.push(Map::read(self.group, e)?);
                }
            }
        }
        Ok(out)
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
            .map(|e| Fields::new(self.group, e, LAYER_STRIDE)?.reference(LAYER_SLOTS[0]))
            .collect()
    }
}

/// One map of a `schi` or `scex`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map<'a> {
    /// The bitmap, `None` for a null reference.
    pub bitmap: Option<Ref>,
    /// The u scale.
    pub u_scale: f32,
    /// How this map and the next combine colours.
    pub color_function: u16,
    /// How this map and the next combine alphas.
    pub alpha_function: u16,
    /// The u animation run.
    pub u_animation: Animation,
    /// The v animation run.
    pub v_animation: Animation,
    /// The element's bytes.
    pub bytes: &'a [u8],
}

impl<'a> Map<'a> {
    /// Reads one element of `group`'s maps block.
    pub fn read(group: Group, e: &'a [u8]) -> Result<Self> {
        let f = Fields::new(group, e, MAP_STRIDE)?;
        Ok(Self {
            bitmap: named(f.reference(MAP_SLOTS[0])?),
            u_scale: f.f32(MAP_U_SCALE),
            color_function: f.u16(MAP_COLOR_FUNCTION),
            alpha_function: f.u16(MAP_ALPHA_FUNCTION),
            u_animation: Animation::read(&f, MAP_ANIMATION),
            v_animation: Animation::read(&f, MAP_ANIMATION + 0x10),
            bytes: e,
        })
    }
}
