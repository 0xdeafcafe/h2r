//! `spla`, transparent plasma (the page's "The nine groups"): a flat root
//! with two noise maps, no block. The numbers the draw reads are the ones
//! the Xbox draw routine (`0x6d4a0`) reads; the page's `spla` section lists
//! them.

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, named};

/// Root length (V: every `spla` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x14c;

/// Intensity source (`u16`: 0 none, 1 to 4 an object function), then its
/// exponent (`f32`).
pub const INTENSITY_SOURCE: usize = 0x2c;
pub const INTENSITY_EXPONENT: usize = 0x30;
/// Offset source (`u16`), its scale and its exponent (`f32`): how far the
/// shell stands off the surface, along the normal.
pub const OFFSET_SOURCE: usize = 0x34;
pub const OFFSET_SCALE: usize = 0x38;
pub const OFFSET_EXPONENT: usize = 0x3c;
/// The two colours, each as four `f32`: alpha, red, green, blue.
pub const COLOUR_A: usize = 0x60;
pub const COLOUR_B: usize = 0x70;
/// The tint source (`u16`: 0 none, 1 to 4 a change colour of the object).
pub const TINT_SOURCE: usize = 0x80;
/// The first noise map's period in seconds (`f32`), velocity (three `f32`)
/// and scale (`f32`); its reference is [`MAP`].
pub const FIRST_PERIOD: usize = 0xc0;
pub const FIRST_VELOCITY: usize = 0xc4;
pub const FIRST_SCALE: usize = 0xd0;
/// The second noise map's; its reference is [`SECOND_MAP`].
pub const SECOND_PERIOD: usize = 0x108;
pub const SECOND_VELOCITY: usize = 0x10c;
pub const SECOND_SCALE: usize = 0x118;

/// The first noise map.
pub const MAP: usize = 0xd4;
/// The second noise map.
pub const SECOND_MAP: usize = 0x11c;

/// Every reference of an `spla` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[bitmap(MAP, "noise"), bitmap(SECOND_MAP, "second noise")],
    blocks: &[],
};

/// One noise map's animation: it scrolls by `velocity` once per `period`
/// seconds and tiles `scale` times over the model's space.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Noise {
    pub period: f32,
    pub velocity: [f32; 3],
    pub scale: f32,
}

/// An `spla`'s numbers.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Params {
    /// 0 none, 1 to 4 an object function.
    pub intensity_source: u16,
    pub intensity_exponent: f32,
    pub offset_source: u16,
    pub offset_scale: f32,
    pub offset_exponent: f32,
    /// Alpha, red, green, blue.
    pub colour_a: [f32; 4],
    pub colour_b: [f32; 4],
    /// 0 none, 1 to 4 a change colour of the object.
    pub tint_source: u16,
    pub noise: [Noise; 2],
}

/// An `spla`'s root as the converter and the renderer read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plasma {
    /// The first noise map.
    pub map: Option<Ref>,
    /// The second noise map.
    pub second_map: Option<Ref>,
    /// The numbers the draw reads.
    pub params: Params,
}

fn argb(f: &Fields, at: usize) -> [f32; 4] {
    [f.f32(at), f.f32(at + 4), f.f32(at + 8), f.f32(at + 12)]
}

fn noise(f: &Fields, period: usize, velocity: usize, scale: usize) -> Noise {
    Noise { period: f.f32(period), velocity: f.rgb(velocity), scale: f.f32(scale) }
}

impl Plasma {
    /// Reads an `spla` root.
    pub fn read(d: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Plasma, d, ROOT_LEN)?;
        Ok(Self {
            map: named(f.reference(SHAPE.refs[0])?),
            second_map: named(f.reference(SHAPE.refs[1])?),
            params: Params {
                intensity_source: f.u16(INTENSITY_SOURCE),
                intensity_exponent: f.f32(INTENSITY_EXPONENT),
                offset_source: f.u16(OFFSET_SOURCE),
                offset_scale: f.f32(OFFSET_SCALE),
                offset_exponent: f.f32(OFFSET_EXPONENT),
                colour_a: argb(&f, COLOUR_A),
                colour_b: argb(&f, COLOUR_B),
                tint_source: f.u16(TINT_SOURCE),
                noise: [
                    noise(&f, FIRST_PERIOD, FIRST_VELOCITY, FIRST_SCALE),
                    noise(&f, SECOND_PERIOD, SECOND_VELOCITY, SECOND_SCALE),
                ],
            },
        })
    }

    /// The first noise map as the base.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.map,
            ..Maps::default()
        }
    }
}
