//! Halo 3's ripples: the three `rwrd` definitions its liquids name, whole,
//! and which liquid makes which (docs/engine/native-render/water.md,
//! "Ripples"). All five liquids name the same three.

use level_packs::texture_pack::Texture;
use level_packs::water_pack::{self, Layout, MapRef, RippleDefinition, RippleMaterial};

use crate::Pictures;

/// The array of ripple shapes: fixed by Halo 3's engine, named by no tag.
pub const PATTERN: &str = r"levels\shared\bitmaps\nature\water\water_ripples";

/// How a value goes over its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Curve {
    Linear = 0,
    Early = 1,
    VeryEarly = 2,
    Late = 3,
    VeryLate = 4,
    Cosine = 5,
    One = 6,
    Zero = 7,
}

/// The bits of [`Ripple::flags`].
pub mod flag {
    /// It goes with the water's flow.
    pub const DRIFTS: u32 = 1 << 0;
    /// Its height swings as [`super::Swing`] says.
    pub const SWINGS: u32 = 1 << 1;
    /// It flashes foam as [`super::Flash`] says.
    pub const FOAMS: u32 = 1 << 2;
    /// The foam's size is in world units.
    pub const FOAM_IN_UNITS: u32 = 1 << 3;
}

/// How it is as it starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub radius: f32,
    pub height: f32,
    /// How fast it widens, world units a second.
    pub speed: f32,
    pub speed_bias: f32,
    /// How far off its place it may start.
    pub scatter: f32,
}

/// How long it lives, and its height over that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Life {
    pub longest: f32,
    pub shortest: f32,
    /// The share of its life it rises for.
    pub rising: f32,
    pub rise: Curve,
    pub fall: Curve,
}

/// The swing of its height, for one with [`flag::SWINGS`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    pub turning: f32,
    pub repeats: f32,
}

/// The slices of [`PATTERN`] it goes between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub from: f32,
    pub to: f32,
    pub over: Curve,
}

/// The foam it flashes, for one with [`flag::FOAMS`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flash {
    pub radius: f32,
    pub fades_over: f32,
    pub seconds: f32,
    pub fade: Curve,
}

/// A ripple definition: all 0x4c bytes of a `rwrd` on the Xbox 360 disc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ripple {
    pub name: &'static str,
    pub flags: u32,
    pub start: Start,
    pub life: Life,
    pub swing: Swing,
    pub shape: Shape,
    pub foam: Flash,
}

/// What the three have alike: they drift, rise late for a tenth of their
/// life and fall early, neither swing nor foam, and go from the second shape
/// to the third.
const fn ripple(name: &'static str, start: Start, longest: f32, shortest: f32) -> Ripple {
    Ripple {
        name,
        flags: flag::DRIFTS,
        start,
        life: Life { longest, shortest, rising: 0.1, rise: Curve::Late, fall: Curve::Early },
        swing: Swing { turning: 0.0, repeats: 0.0 },
        shape: Shape { from: 1.0, to: 2.0, over: Curve::Linear },
        foam: Flash { radius: 0.0, fades_over: 0.0, seconds: 0.0, fade: Curve::Linear },
    }
}

/// Small, medium and large.
pub const RIPPLES: [Ripple; 3] = [
    ripple(r"fx\water\default_small", Start { radius: 0.05, height: 0.01, speed: 0.3, speed_bias: 1.0, scatter: 0.01 }, 0.2, 0.1),
    ripple(r"fx\water\default_medium", Start { radius: 0.15, height: 0.06, speed: 0.6, speed_bias: 1.0, scatter: 0.15 }, 1.3, 0.4),
    ripple(r"fx\water\default_large", Start { radius: 0.2, height: 0.06, speed: 1.0, speed_bias: 1.0, scatter: 0.1 }, 2.0, 0.5),
];

/// A liquid, and the ripple of [`RIPPLES`] each size of splash makes in it.
pub const LIQUIDS: [(&str, [usize; 3]); 5] = [
    ("liquid_thin_water", [0, 1, 2]),
    ("liquid_thin_water_puddle", [0, 1, 2]),
    ("liquid_thin_water_shallow", [0, 1, 2]),
    ("liquid_thin_water_deep", [0, 1, 2]),
    ("liquid_thin_water_bottomless", [0, 1, 2]),
];

/// A drawn height for one of the tag's (0x82022850 in Halo 3's default.xex).
const HEIGHT_SCALE: f32 = 10.0;

/// The most a height is drawn at (0x820242d8).
const MOST_HEIGHT: f32 = 2.0;

/// The most a ripple widens in a second: 0.03 units each 0.033 s (the clamp
/// in 0x8244ae08; 0x82025498).
const MOST_SPEED: f32 = 0.03 / 0.033;

/// A ripple as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Made {
    pub radius: f32,
    /// The height its shape is drawn at.
    pub strength: f32,
    /// The seconds it lives, on average: the shortest life and the square of
    /// a lot (0 to 1) of the rest.
    pub seconds: f32,
    /// How much wider it is when it dies than when it starts.
    pub widens: f32,
}

/// How Halo 3's engine makes a ripple of a definition's first eight floats
/// (0x8244ae08 in its default.xex, which draws lots for the ranges). It also
/// scales height and speed by how fast the thing that made it moved, which
/// this leaves at 1. `None` for one with no radius or life.
pub fn made(&[radius, height, speed, _, _, longest, shortest, _]: &[f32; 8]) -> Option<Made> {
    let seconds = shortest + (longest - shortest) / 3.0;
    if !(radius > 0.0 && seconds > 0.0) {
        return None;
    }
    let widens = 1.0 + speed.min(MOST_SPEED) * seconds / radius;
    Some(Made { radius, strength: (height * HEIGHT_SCALE).min(MOST_HEIGHT), seconds, widens })
}

impl Ripple {
    /// Its first eight floats, in the tag's order.
    pub fn entry(&self) -> [f32; 8] {
        let (start, life) = (&self.start, &self.life);
        [start.radius, start.height, start.speed, start.speed_bias, start.scatter, life.longest, life.shortest, life.rising]
    }

    /// The tag's bytes, big-endian, without what follows its root.
    pub fn bytes(&self) -> Vec<u8> {
        let (start, life, swing, shape, foam) = (&self.start, &self.life, &self.swing, &self.shape, &self.foam);
        let mut out = self.flags.to_be_bytes().to_vec();
        let floats = |out: &mut Vec<u8>, values: &[f32]| out.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        let curves = |out: &mut Vec<u8>, a: u16, b: u16| out.extend([a, b].iter().flat_map(|v| v.to_be_bytes()));
        floats(&mut out, &[start.radius, start.height, start.speed, start.speed_bias, start.scatter]);
        floats(&mut out, &[life.longest, life.shortest, life.rising]);
        curves(&mut out, life.rise as u16, life.fall as u16);
        floats(&mut out, &[swing.turning, swing.repeats, shape.from, shape.to]);
        curves(&mut out, shape.over as u16, 0);
        floats(&mut out, &[foam.radius, foam.fades_over, foam.seconds]);
        curves(&mut out, foam.fade as u16, 0);
        out
    }

    /// As the water pack holds one: its flags and first eight floats.
    fn packed(&self) -> RippleDefinition {
        RippleDefinition { name: self.name.to_owned(), header: self.flags, entries: vec![self.entry()] }
    }
}

/// The ripples as a water pack holds them, their shapes under `key`.
pub fn packed(key: u64) -> water_pack::Ripples {
    let liquid = |(name, sizes): &(&str, [usize; 3])| RippleMaterial { name: (*name).to_owned(), sizes: sizes.map(|at| u16::try_from(at).ok()) };
    water_pack::Ripples {
        pattern: MapRef { key, layout: Layout::Array, layers: 0, clamp: true },
        definitions: RIPPLES.iter().map(Ripple::packed).collect(),
        materials: LIQUIDS.iter().map(liquid).collect(),
    }
}

/// The shapes under `key`: Halo 3's own, or made ones where `pictures` has
/// none. The renderer takes a shape's alpha for its foam, and none of the
/// three [`RIPPLES`] foams, so it is nothing in both.
pub fn shapes(key: u64, pictures: &mut Pictures) -> Texture {
    let mut texture = pictures.ripples(key);
    for texel in texture.levels.iter_mut().flat_map(|level| level.chunks_exact_mut(4)) {
        texel[3] = 0;
    }
    texture
}
