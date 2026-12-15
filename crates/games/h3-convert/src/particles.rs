//! Halo 3 particle systems of an effect (`effe` `particle_systems`, their
//! `prt3`) as Halo 2 particle systems and `prt3` tags, through the Halo 1
//! conversion's builders (`h1_objects::particles`), so they play through
//! Halo 2's particle renderer (docs/games/h3/weapons.md, "Particles").
//!
//! One Halo 3 system is one Halo 2 system with one emitter. What carries,
//! each read off Guardian's assault rifle effects (`fx\firing` and its
//! three `prt3`, 2026-12-07, `h3-particles-evidence.md`):
//!
//! | Halo 3 | Halo 2 |
//! |---|---|
//! | `prt3` render method: `alpha_map` (else `base_map`) bitmap | the `prt3` bitmap parameter, the bitmap's `halo3\` key |
//! | `prt3` render method: `blend_mode` pick | the stem: additive blends `particle_additive`, every other `particle_alpha_blend` |
//! | `prt3` palette bitmap (`palette` texture, a gradient) | the emitter tint: the gradient's far half, as a colour of full strength |
//! | `prt3` `frames`, a sheet whose bitmap has a sprite sequence | that sequence's sprites, the `frame` property a ramp over the particle's life |
//! | `prt3` `frames`, a sheet whose bitmap has none | the first frame as the static `uv_window` |
//! | emitter angles (`ending_interpolant_function_2`, `_3`, degrees) | the emitter's cone (`velocity_input`), 180 degrees for a globe |
//! | emitter physics movement (`particle_movement_flags` bit 0, `movements` type 0), parameters 0, 1, 2 | a `pmov` tag of one kind 0 stage, parameters 0, 1, 2 |
//! | emitter `ending_interpolant_function_4` (starting count) and `_6` (emission rate) | the emitter's count: `starting + rate x event duration` |
//! | emitter `ending_interpolant_function_7` | the particle lifespan |
//! | emitter initial velocity | the initial speed |
//! | emitter size times its two scale multiples | the size |
//! | emitter alpha | the emitter alpha |
//! | the scale and alpha functions of the particle's age (a curve of type 8) | the `prt3`'s `size` and `alpha` properties, a four-key linear function over the particle's life ([`age_samples`], [`with_curves`]) |
//! | the system's `location_index` | the system's location |
//!
//! A Halo 3 function holds its output range as two big-endian floats at
//! `+4` and `+8` of its bytes (`0x35`: ranged, `0x30`, `0x34`: constant
//! or curve with the same words; a curve's range is its minimum and
//! maximum), and the emission rate, which an input times by the
//! location's LOD, holds its range at `+0x10` and `+0x14`. A range is
//! taken as its middle, the maximum for a scale or an alpha curve.
//!
//! Carried from Halo 2's own particle format where it has the same thing
//! (Halo 2's emitter shapes, movement stages and particle inputs are Halo 3's
//! in the same order; docs/games/h3/weapons.md, "Particles"):
//!
//! | Halo 3 | Halo 2 |
//! |---|---|
//! | `emission_shape` 0 to 9 (sprayer, disc, globe, implode, tube, halo, impact contour, impact area, debris, line) | the emitter's `emission_shape`, the same ten in the same order ([`Emitter::shape`]); the emitter's distance (`ending_interpolant_function`) is the `shape_input` radius ([`Emitter::radius`]), the cone angle the `velocity_input` |
//! | `prt3` palette bitmap | the `prt3`'s `color` property: four stops of the gradient over the particle's age ([`gradient_stops`], [`with_colour`]); the emitter tint is then white |
//! | initial rotation rate (rotations a second) | the emitter's spin rate (degrees a second) and the `prt3`'s `rotation` property over the particle's phase ([`Emitter::spin`], [`Look::rotates`]) |
//! | `particle_movement_flags` and `movements` of types 0 to 3 (physics, collider, swarm, wind) | a `pmov` of the same kinds with the same flags, each parameter a constant at its range's middle ([`Movement`], [`movement_tag_of`]) |
//! | a curve of another input, with an output modifier | the property's `input`, `output_modifier` and `modifier_input` ([`Feed`], [`h2_input`]) |
//!
//! Left out, each named by [`not_carried`] (a real loss, [`losses_of`]) or
//! as a difference by design ([`design_losses_of`]): the `breakable_surface`
//! shape, the particle's starting angle, a movement parameter or a curve
//! input Halo 2 has no slot for, curves of two inputs on one size, and a
//! curve piece of type `0xa`; the `prt3` attachments are not read.

use std::io::{Read, Seek};

use h1_objects::particles::{self, H1EffectParticle, H1Particle, ParticleShader};
use h1_store::Refs;
use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};
use map::FourCC;
use map::build::Block;
use tags::defs::{self, Defs, Val};
use tags::effects::function::{Function, FunctionType};
use tags::repo::TagKey;

use crate::shader;

/// The loss of a system whose `prt3` has a palette: the gradient's far half
/// is the emitter tint ([`palette_tint`]), one colour for the particle's life.
pub const PALETTE_LOSS: &str = "the palette's colour over a particle's age (one colour for its life)";

/// Halo 3's emission shapes by `emission_shape`; Halo 2's emitter has the
/// first ten, in this order (`sim_effects::particle::shape`).
const SHAPES: [&str; 11] = [
    "sprayer",
    "disc",
    "globe",
    "implode",
    "tube",
    "halo",
    "impact_contour",
    "impact_area",
    "debris",
    "line",
    "breakable_surface",
];

/// What starts a [`not_carried`] item that is a difference by design:
/// Halo 2's particle format has no slot for it.
pub const BY_DESIGN: &str = "by design: ";

fn named(lost: &[Vec<String>], design: bool) -> Vec<&str> {
    let mut all: Vec<&str> = Vec::new();
    for l in lost.iter().flatten() {
        if l.starts_with(BY_DESIGN) == design && !all.contains(&l.as_str()) {
            all.push(l);
        }
    }
    all
}

/// The effect's loss line for what the systems it wrote do not carry:
/// `lost` is each system's [`not_carried`] (and [`PALETTE_LOSS`]), joined
/// without repeats, the differences by design left to [`design_losses_of`].
/// `None` when every system carried all it has.
pub fn losses_of(lost: &[Vec<String>]) -> Option<String> {
    let all = named(lost, false);
    (!all.is_empty()).then(|| format!("particle systems: {} not carried", all.join(", ")))
}

/// The effect's line for what its systems do not carry by design (Halo 2's
/// format has no slot for it): one line that says so in its own text, which
/// `h3_store_losses::is_by_design` counts as Halo 2's design, not an error.
pub fn design_losses_of(lost: &[Vec<String>]) -> Option<String> {
    let all = named(lost, true);
    (!all.is_empty()).then(|| {
        let items: Vec<&str> = all.iter().map(|l| l.strip_prefix(BY_DESIGN).unwrap_or(l)).collect();
        format!("particle systems (by design: {}) not carried", items.join("; "))
    })
}

/// The Halo 1 blend function code of a Halo 3 `blend_mode` option: 3 is
/// additive (Halo 2's `particle_additive`), 0 alpha blend. Every other
/// option is drawn as alpha blend.
pub fn blend_code(option: &str) -> u16 {
    match option {
        "additive" | "add_src_times_srcalpha" | "add_src_times_dstalpha" | "multiply_add" | "maximum" => 3,
        _ => 0,
    }
}

/// A converted `prt3`: its tag and the Halo 1 blend code its systems share.
#[derive(Debug, Clone)]
pub struct Prt3 {
    /// The tag's key.
    pub key: TagKey,
    /// The tag.
    pub root: Block,
    /// The stand-ins of the keys it names (its stem, its bitmap).
    pub refs: Refs,
    /// The blend code ([`blend_code`]).
    pub blend: u16,
    /// The path of its `palette` bitmap, when it names one ([`palette_tint`]).
    pub palette: Option<String>,
}

/// One Halo 3 particle system, ready to be a Halo 2 one: the converted
/// `prt3`'s key and the Halo 1 values `h1_objects::particles` builds the
/// emitter from.
#[derive(Debug, Clone)]
pub struct SystemSpec {
    /// The `prt3` the system plays.
    pub prt3: TagKey,
    /// Location, count, velocity, size and tint.
    pub effect: H1EffectParticle,
    /// Lifespan (and blend and sequences, which the `prt3` holds).
    pub part: H1Particle,
    /// The emitter's gravity, drag and third physics parameter, when it
    /// has physics ([`Emitter::physics`]).
    pub physics: Option<[f32; 3]>,
    /// The `pmov` the caller wrote for [`SystemSpec::physics`]
    /// ([`movement_tag`]).
    pub movement: Option<TagKey>,
    /// The size over the particle's age ([`Emitter::size_curve`]); the
    /// caller writes a `prt3` that carries it ([`with_curves`]) and names
    /// it in [`SystemSpec::prt3`].
    pub size_curve: Option<[f32; CURVE_KEYS]>,
    /// The alpha over the particle's age ([`Emitter::alpha_curve`]).
    pub alpha_curve: Option<[f32; CURVE_KEYS]>,
    /// The emitter's `emission_shape` and its `shape_input` radius
    /// ([`Emitter::shape`], [`Emitter::radius`]).
    pub shape: (u8, f32),
    /// The emitter's spin, degrees a second ([`Emitter::spin`]).
    pub spin: f32,
    /// The `pmov` stages ([`Emitter::movement`]); the caller writes the tag
    /// ([`movement_tag_of`]) and names it in [`SystemSpec::movement`].
    pub stages: Option<Movement>,
    /// What the Halo 3 emitter has that Halo 2's system does not carry
    /// ([`not_carried`]); the caller adds [`PALETTE_LOSS`].
    pub lost: Vec<String>,
}

impl SystemSpec {
    /// The spec with the colour `rgb` (each 0 to 1) as its emitter tint.
    pub fn tinted(mut self, rgb: [f32; 3]) -> Self {
        let a = self.effect.tint[0][0];
        self.effect.tint = [[a, rgb[0], rgb[1], rgb[2]]; 2];
        self
    }
}

/// Per event of an effect, per particle system: its spec, or why it is
/// left out.
pub type Planned = Vec<Vec<Result<SystemSpec, String>>>;

fn be_f32(b: &[u8], at: usize) -> Option<f32> {
    let w: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
    Some(f32::from_be_bytes(w)).filter(|f| f.is_finite())
}

/// The output range of a function's bytes: the words at `+4` and `+8`.
/// `None` when the bytes are shorter or the words are no numbers.
pub fn range(blob: &[u8]) -> Option<[f32; 2]> {
    let (a, b) = (be_f32(blob, 4)?, be_f32(blob, 8)?);
    Some([a.min(b), a.max(b)])
}

/// The range an emission rate holds: its output words, else the words at
/// `+0x10` and `+0x14` (the input's range, times the LOD).
pub fn rate_range(blob: &[u8]) -> Option<[f32; 2]> {
    let r = range(blob)?;
    if r != [0.0, 0.0] {
        return Some(r);
    }
    let (a, b) = (be_f32(blob, 0x10)?, be_f32(blob, 0x14)?);
    Some([a.min(b), a.max(b)])
}

fn mid(r: [f32; 2]) -> f32 {
    (r[0] + r[1]) * 0.5
}

fn function(e: &Struct, name: &str) -> Option<Vec<u8>> {
    e.data(name).map(|d| d.data.clone()).filter(|d| !d.is_empty())
}

/// What a Halo 3 emitter's functions give ([`read_emitter`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Emitter {
    /// Particles at the start.
    pub start: [f32; 2],
    /// Particles a second after it.
    pub rate: [f32; 2],
    /// Seconds.
    pub lifespan: [f32; 2],
    /// World units a second.
    pub velocity: [f32; 2],
    /// World units.
    pub size: [f32; 2],
    /// The two multiples of the size (their maximum).
    pub scale: [f32; 2],
    /// Their maximum.
    pub alpha: f32,
    /// The emission cone's half angle, degrees: the larger of the two
    /// angle functions (`ending_interpolant_function_2`, `_3`), 180 for a
    /// globe that names none.
    pub cone: f32,
    /// Gravity, drag and the third parameter of the physics movement
    /// stage (parameter ids 0, 1, 2; Halo 3's values, kept as they are),
    /// `None` without the physics flag or with every value 0.
    pub physics: Option<[f32; 3]>,
    /// The size's change over the particle's age, as a fraction of the
    /// largest size, sampled at 0, 1/3, 2/3 and 1 of its life: the product
    /// of the two scale functions' curves, `None` when neither is a curve
    /// of the age ([`age_samples`]).
    pub size_curve: Option<[f32; CURVE_KEYS]>,
    /// The alpha's change over the particle's age, as a fraction of the
    /// largest alpha, `None` when it is not a curve of the age.
    pub alpha_curve: Option<[f32; CURVE_KEYS]>,
    /// What feeds the size curve ([`Feed`]).
    pub size_feed: Feed,
    /// What feeds the alpha curve.
    pub alpha_feed: Feed,
    /// Halo 2's emission shape (the same index as Halo 3's, 0 to 9).
    pub shape: u8,
    /// The `shape_input` radius, world units (the middle of the emitter's
    /// distance function).
    pub radius: f32,
    /// Spin, degrees a second (Halo 3 gives turns a second).
    pub spin: f32,
    /// Whether the particle rotates: a spin or a starting angle.
    pub rotates: bool,
    /// The `pmov` stages ([`Movement`]); `None` without any.
    pub movement: Option<Movement>,
}

/// What a curve of Halo 2's property reads: its input (an index of Halo 2's
/// particle input table, 0 the age) and an output modifier (1 add, 2
/// multiply) with its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Feed {
    /// The property's `input`.
    pub input: i16,
    /// The `output_modifier` and `modifier_input`.
    pub modifier: Option<(u16, i16)>,
}

/// Halo 2's particle input (`0x248df0`) for Halo 3's `input_variable`, when
/// Halo 2 has one (**S**: by the names and the table in
/// docs/engine/sim-effects/sim-effects.md): 0 age, 1 system age (the
/// normalised event time, input 4), 2 random, 4 to 6 the three further
/// per-particle draws (3, 14, 15), 8 and 9 the system's two phases (5, 6),
/// 11 the location's emission (7), 12 the game clock (8), 13 and 14 the
/// effect's two scales (9, 10), 15 the particle's phase (11), 16 the
/// location's byte (16). The others (system random, the fourth
/// correlation, emission time, distance, explosion) have none.
pub fn h2_input(h3: i64) -> Option<i16> {
    Some(match h3 {
        0 => 0,
        1 => 4,
        2 => 2,
        4 => 3,
        5 => 14,
        6 => 15,
        8 => 5,
        9 => 6,
        11 => 7,
        12 => 8,
        13 => 9,
        14 => 10,
        15 => 11,
        16 => 16,
        _ => return None,
    })
}

/// Most parameters a movement stage has (Halo 2's kind 2 has ids 0 to 8).
pub const STAGE_IDS: usize = 9;

/// How many parameter ids Halo 2's `pmov` stages of each kind have (**V**,
/// docs/formats/tags/effects.md): kind 0 `{0, 1, 2}`, kind 1 `{0, 1}`, kind 2
/// `{0..8}`, kind 3 `{0, 1, 2}`.
pub fn stage_ids(kind: usize) -> usize {
    [3, 2, 9, 3].get(kind).copied().unwrap_or(0)
}

/// The two stage words of each kind of a Halo 2 movement stage (**V**:
/// kind 0 `7, 0`, kind 1 `3, 0`, kind 2 `0x1ff, 0`, kind 3 `5, 8`).
const STAGE_WORDS: [[u32; 2]; 4] = [[7, 0], [3, 0], [0x1ff, 0], [5, 8]];

/// The movement stages of an emitter as Halo 2's `pmov` has them: its flags
/// (Halo 3's `particle_movement_flags` are `pmov`'s: physics, four
/// collisions, swarm, wind) and per kind (0 physics, 1 collider, 2 swarm, 3
/// wind) its parameters by id, each a constant (the middle of its range).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Movement {
    /// The `pmov`'s flags.
    pub flags: u32,
    /// Per kind, the stage's parameters by id, `None` for a stage not there.
    pub stages: [Option<[Option<f32>; STAGE_IDS]>; 4],
}

impl Movement {
    /// The physics stage alone: gravity, drag and the third value.
    pub fn physics(p: [f32; 3]) -> Self {
        let mut ids = [None; STAGE_IDS];
        for (i, v) in p.iter().enumerate() {
            ids[i] = Some(*v);
        }
        Self { flags: 1, stages: [Some(ids), None, None, None] }
    }

    /// The three values when this is the physics stage alone.
    fn physics_only(&self) -> Option<[f32; 3]> {
        let ids = self.stages[0]?;
        let alone = self.flags == 1 && self.stages[1..].iter().all(Option::is_none) && ids[3..].iter().all(Option::is_none);
        let [Some(g), Some(d), Some(t)] = [ids[0], ids[1], ids[2]] else { return None };
        alone.then_some([g, d, t])
    }
}

/// Samples of an age curve: the particle's age 0, 1/3, 2/3 and 1.
pub const CURVE_KEYS: usize = 4;

/// One piece of a Halo 3 curve function: it holds up to `end`.
struct Piece {
    end: f32,
    /// A line (slope, intercept; type 4) or a cubic (`x^3`, `x^2`, `x`,
    /// constant; type 7) of the age, in the order the data stores them.
    coefficients: Vec<f32>,
    /// A type `0xa` piece (Halo 2's spline 2): its cubic is of the piece's
    /// own age (0 where the piece starts, 1 where it ends) raised to the
    /// piece's exponent, the three words that follow the cubic.
    spline2: Option<Spline2>,
}

/// The three words after a type `0xa` piece's cubic (**D**, read off the
/// disc's weapon effects, docs/games/h3/notes/2026-12-12-h3-spline2-piece.md):
/// the age the piece starts at, its span, and the exponent Halo 2's spline 2
/// raises the piece's own age to before the cubic (Halo 2's `pow(x, e)`).
#[derive(Clone, Copy)]
struct Spline2 {
    start: f32,
    span: f32,
    exponent: f32,
}

/// The pieces of the curve a Halo 3 function holds at `at`: a count, then
/// per piece a header word (its type in the first byte), the age it holds
/// up to (`f32::MAX` for the last) and its coefficients. Type 4 has two
/// coefficients, type 7 four, type `0xa` seven (a cubic of the piece's own
/// age, then [`Spline2`]'s three words); any other type is not read.
fn curve_pieces(blob: &[u8], at: usize) -> Option<(Vec<Piece>, usize)> {
    let word = |o: usize| blob.get(o..o + 4).and_then(|w| w.try_into().ok()).map(u32::from_be_bytes);
    let count = word(at)? as usize;
    let mut o = at + 4;
    let mut pieces = Vec::new();
    for _ in 0..count.min(8) {
        let kind = *blob.get(o)?;
        let n = match kind {
            4 => 2,
            7 => 4,
            0xa => 7,
            _ => return None,
        };
        let end = be_f32(blob, o + 4)?;
        let coefficients = (0..n).map(|k| be_f32(blob, o + 8 + 4 * k)).collect::<Option<Vec<_>>>()?;
        let spline2 = (kind == 0xa).then(|| Spline2 { start: coefficients[4], span: coefficients[5], exponent: coefficients[6] });
        pieces.push(Piece { end, coefficients, spline2 });
        o += 8 + 4 * n;
    }
    (count > 0 && count <= 8).then_some((pieces, o))
}

fn piece_value(pieces: &[Piece], x: f32) -> f32 {
    let at = pieces.iter().position(|p| x <= p.end).or(pieces.len().checked_sub(1));
    let Some(at) = at else { return 0.0 };
    let p = &pieces[at];
    let x = match p.spline2 {
        Some(s) => {
            // The piece's own age, then Halo 2's `pow(x, e)` of it, clamped
            // to 0..1 (an exponent that is not a number leaves it as is).
            let u = if s.span > 0.0 { ((x - s.start) / s.span).clamp(0.0, 1.0) } else { 1.0 };
            if s.exponent.is_finite() { u.powf(s.exponent).clamp(0.0, 1.0) } else { u }
        }
        None => x,
    };
    let n = if p.spline2.is_some() { 4 } else { p.coefficients.len() };
    let v = p.coefficients[..n].iter().fold(0.0, |acc, c| acc * x + c);
    v.clamp(0.0, 1.0)
}

/// The change over the particle's age of a Halo 3 function's bytes: a
/// curve (type 8, a piecewise line or cubic of the age; **D**: read off
/// weapon effects' data, each piece continuous with the next on every
/// curve checked), sampled at [`CURVE_KEYS`] ages, each as a fraction of
/// the function's larger output limit (the limits are the words at `+4` and
/// `+8`, the curve maps `0..1` onto them). A ranged function (flag bit 0)
/// holds two curves, taken as their mean. `None` for another type, a
/// curve piece of another type, or a curve that stays at its maximum.
pub fn age_samples(blob: &[u8]) -> Option<[f32; CURVE_KEYS]> {
    if blob.first() != Some(&8) {
        return None;
    }
    let (a, b) = (be_f32(blob, 4)?, be_f32(blob, 8)?);
    let top = a.max(b);
    if top <= 0.0 {
        return None;
    }
    let sets = 1 + usize::from(blob.get(1)? & 1);
    let mut curves = Vec::new();
    let mut at = 0x20;
    for _ in 0..sets {
        let (pieces, next) = curve_pieces(blob, at)?;
        curves.push(pieces);
        at = next;
    }
    let mut out = [0.0f32; CURVE_KEYS];
    for (i, v) in out.iter_mut().enumerate() {
        let x = i as f32 / (CURVE_KEYS - 1) as f32;
        let c = curves.iter().map(|p| piece_value(p, x)).sum::<f32>() / curves.len() as f32;
        *v = ((a + (b - a) * c) / top).clamp(0.0, 1.0);
    }
    out.iter().any(|v| *v < 0.98).then_some(out)
}

/// The value a Halo 3 function holds at its input 0 and at its input 1, for
/// a function of a kind read: a constant (type 1, the word at `+4`) or a
/// curve (type 8, [`age_samples`]'s curve, mapped onto the limits, not as a
/// fraction of the larger). `None` for any other kind (periodic, transition,
/// linear), a curve piece of another type, or bytes too short.
pub fn value_ends(blob: &[u8]) -> Option<[f32; 2]> {
    match *blob.first()? {
        1 => be_f32(blob, 4).map(|v| [v, v]),
        8 => {
            let (a, b) = (be_f32(blob, 4)?, be_f32(blob, 8)?);
            let sets = 1 + usize::from(blob.get(1)? & 1);
            let mut curves = Vec::new();
            let mut at = 0x20;
            for _ in 0..sets {
                let (pieces, next) = curve_pieces(blob, at)?;
                curves.push(pieces);
                at = next;
            }
            let at = |x: f32| {
                let c = curves.iter().map(|p| piece_value(p, x)).sum::<f32>() / curves.len() as f32;
                a + (b - a) * c
            };
            Some([at(0.0), at(1.0)])
        }
        _ => None,
    }
}

/// What a curve function of an emitter reads, as Halo 2's property has it:
/// its input and output modifier, `None` when Halo 2 has no such input.
fn feed_of(e: &Struct, input: &str, modifier: &str, modifier_input: &str) -> Option<Feed> {
    let input = h2_input(e.int(input).unwrap_or(0))?;
    let mode = e.int(modifier).unwrap_or(0);
    let modifier = match mode {
        1 | 2 => Some((mode as u16, h2_input(e.int(modifier_input).unwrap_or(0))?)),
        _ => None,
    };
    Some(Feed { input, modifier })
}

/// What the emitter function `name` is as a curve over a Halo 2 input.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Curved {
    /// Not a curve (a constant), or one that stays at its maximum.
    Flat,
    /// A curve [`age_samples`] reads, over the feed.
    Carried([f32; CURVE_KEYS], Feed),
    /// A curve with a piece of another type (`0xa`).
    Piece,
    /// A curve over an input Halo 2 does not have.
    Input,
}

fn curved(e: &Struct, name: &str, input: &str, modifier: &str, modifier_input: &str) -> Curved {
    let Some(blob) = function(e, name).filter(|b| b.first() == Some(&8)) else { return Curved::Flat };
    let Some(feed) = feed_of(e, input, modifier, modifier_input) else { return Curved::Input };
    if !curve_readable(&blob) {
        return Curved::Piece;
    }
    age_samples(&blob).map_or(Curved::Flat, |s| Curved::Carried(s, feed))
}

/// The two size scale functions and the alpha function of `e` as curves.
fn curves_of(e: &Struct) -> [Curved; 3] {
    [
        curved(e, "particle_scale_multiple_of_size_function", "particle_scale_multiple_of_size_input_variable", "particle_scale_multiple_of_size_output_modifier", "particle_scale_multiple_of_size_output_modifier_input"),
        curved(e, "particle_scale_multiple_of_size_function_2", "particle_scale_multiple_of_size_input_variable_2", "particle_scale_multiple_of_size_output_modifier_2", "particle_scale_multiple_of_size_output_modifier_input_2"),
        curved(e, "particle_alpha_function", "particle_alpha_input_variable", "particle_alpha_output_modifier", "particle_alpha_output_modifier_input"),
    ]
}

/// The size curve of the two scale functions: their product when both read
/// the same feed, else the first that is a curve (`mixed` is then true).
fn size_curve(one: Curved, two: Curved) -> (Option<([f32; CURVE_KEYS], Feed)>, bool) {
    match (one, two) {
        (Curved::Carried(a, fa), Curved::Carried(b, fb)) if fa == fb => (Some((std::array::from_fn(|i| a[i] * b[i]), fa)), false),
        (Curved::Carried(a, fa), Curved::Carried(..)) => (Some((a, fa)), true),
        (Curved::Carried(a, f), _) | (_, Curved::Carried(a, f)) => (Some((a, f)), false),
        _ => (None, false),
    }
}

/// The physics stage of emitter `e` ([`Emitter::physics`]).
fn physics(e: &Struct) -> Option<[f32; 3]> {
    movement(e).and_then(|m| m.stages[0]).map(|ids| [ids[0].unwrap_or(0.0), ids[1].unwrap_or(0.0), ids[2].unwrap_or(0.0)]).filter(|p| p.iter().any(|v| *v != 0.0))
}

/// The `particle_movement_flags` bits that switch on a stage of each kind.
const STAGE_FLAGS: [i64; 4] = [0x1, 0x3e, 0x40, 0x80];

/// The movement stages of emitter `e` ([`Movement`]): each stage the flags
/// switch on, with the parameters Halo 2's stage of its kind has. A physics
/// stage of all zeros is left out.
pub fn movement(e: &Struct) -> Option<Movement> {
    let flags = e.int("particle_movement_flags").unwrap_or(0);
    let mut m = Movement::default();
    for stage in e.block("movements").unwrap_or_default() {
        let Some(kind) = stage.int("type").and_then(|k| usize::try_from(k).ok()).filter(|k| *k < 4) else { continue };
        if flags & STAGE_FLAGS[kind] == 0 {
            continue;
        }
        let mut ids = [None; STAGE_IDS];
        if kind == 0 {
            ids[..3].fill(Some(0.0));
        }
        for q in stage.block("parameters").unwrap_or_default() {
            let Some(id) = q.int("parameter_id").and_then(|i| usize::try_from(i).ok()).filter(|i| *i < stage_ids(kind)) else { continue };
            if let Some(r) = function(q, "function").and_then(|b| range(&b)) {
                ids[id] = Some(mid(r));
            }
        }
        if kind == 0 && ids.iter().flatten().all(|v| *v == 0.0) {
            continue;
        }
        m.stages[kind] = Some(ids);
        m.flags |= match kind {
            0 => 1,
            k => (flags & STAGE_FLAGS[k]) as u32,
        };
    }
    m.stages.iter().any(Option::is_some).then_some(m)
}

/// Reads emitter `e`'s functions.
pub fn read_emitter(e: &Struct) -> Emitter {
    let r = |name: &str| function(e, name).and_then(|b| range(&b));
    let angle = r("ending_interpolant_function_2").map_or(0.0, |v| v[1]).max(r("ending_interpolant_function_3").map_or(0.0, |v| v[1]));
    let shape = e.int("emission_shape").unwrap_or(0);
    let globe = shape == 2;
    let [one, two, alpha] = curves_of(e);
    let size = size_curve(one, two).0;
    let spin = r("particle_initial_rotation_rate_360_degree_rotations_per_second_function").map_or(0.0, |v| if mid(v) != 0.0 { mid(v) } else { v[1] }) * 360.0;
    let start = r("particle_rotation_25_90_5_180_1_360_adds_to_physics_function").is_some_and(|v| v != [0.0, 0.0]);
    Emitter {
        cone: if angle > 0.0 { angle.min(180.0) } else if globe { 180.0 } else { 0.0 },
        physics: physics(e),
        start: r("ending_interpolant_function_4").unwrap_or([0.0; 2]),
        rate: function(e, "ending_interpolant_function_6").and_then(|b| rate_range(&b)).unwrap_or([0.0; 2]),
        lifespan: r("ending_interpolant_function_7").unwrap_or([0.0; 2]),
        velocity: r("particle_initial_velocity_world_units_per_second_function").unwrap_or([0.0; 2]),
        size: r("particle_size_world_units_function").unwrap_or([0.0; 2]),
        scale: [
            r("particle_scale_multiple_of_size_function").map_or(1.0, |v| v[1]),
            r("particle_scale_multiple_of_size_function_2").map_or(1.0, |v| v[1]),
        ],
        alpha: r("particle_alpha_function").map_or(1.0, |v| v[1]).clamp(0.0, 1.0),
        size_curve: size.map(|s| s.0),
        alpha_curve: match alpha {
            Curved::Carried(s, _) => Some(s),
            _ => None,
        },
        size_feed: size.map_or_else(Feed::default, |s| s.1),
        alpha_feed: match alpha {
            Curved::Carried(_, f) => f,
            _ => Feed::default(),
        },
        shape: u8::try_from(shape).ok().filter(|s| *s < 10).unwrap_or(0),
        radius: r("ending_interpolant_function").map_or(0.0, mid).max(0.0),
        spin,
        rotates: spin != 0.0 || start,
        movement: movement(e),
    }
}

/// Whether the curve a Halo 3 function holds is one [`age_samples`] reads
/// (every piece a line or a cubic), flat or not.
fn curve_readable(blob: &[u8]) -> bool {
    let Some(sets) = blob.get(1).map(|f| 1 + usize::from(f & 1)) else { return false };
    let mut at = 0x20;
    for _ in 0..sets {
        match curve_pieces(blob, at) {
            Some((_, next)) => at = next,
            None => return false,
        }
    }
    true
}

/// What emitter `e` has that Halo 2's particle system does not carry, each
/// named once: a stage's flags without the stage, a curve with a piece of
/// a type not read, and the differences by design ([`BY_DESIGN`]: the
/// `breakable_surface` shape, the starting angle, a movement parameter or a
/// curve input Halo 2 has no slot for).
pub fn not_carried(e: &Struct) -> Vec<String> {
    let mut out = Vec::new();
    let shape = e.int("emission_shape").unwrap_or(0);
    if shape >= 10 {
        let name = usize::try_from(shape).ok().and_then(|i| SHAPES.get(i)).copied().unwrap_or("unknown");
        out.push(format!("{BY_DESIGN}the {name} emission shape (Halo 2's shapes end at the line; its point emitter with the cone stands)"));
    }
    let flags = e.int("particle_movement_flags").unwrap_or(0);
    let stages = e.block("movements").unwrap_or_default();
    let has = |kind: i64| stages.iter().any(|m| m.int("type") == Some(kind));
    for (kind, what) in [(0, "the physics movement"), (1, "the collider"), (2, "the swarm movement"), (3, "the wind movement")] {
        if flags & STAGE_FLAGS[kind as usize] != 0 && !has(kind) {
            out.push(format!("{what} (its flags are set, its stage is missing)"));
        }
        let off = stages.iter().filter(|m| m.int("type") == Some(kind)).flat_map(|m| m.block("parameters").unwrap_or_default().iter().map(|q| q.int("parameter_id").unwrap_or(0))).any(|id| usize::try_from(id).map_or(true, |i| i >= stage_ids(kind as usize)));
        if off {
            out.push(format!("{BY_DESIGN}a parameter of {what} past the ones Halo 2's stage has"));
        }
    }
    let moves = |name: &str| function(e, name).and_then(|b| range(&b)).is_some_and(|r| r != [0.0, 0.0]);
    if moves("particle_rotation_25_90_5_180_1_360_adds_to_physics_function") {
        out.push(format!("{BY_DESIGN}the particle's starting angle (Halo 2 starts every particle at a random phase of its spin)"));
    }
    let [one, two, alpha] = curves_of(e);
    if [one, two, alpha].contains(&Curved::Piece) {
        out.push("a size or alpha curve with a piece beyond lines, cubics and spline 2 (its range's middle stands)".into());
    }
    if [one, two, alpha].contains(&Curved::Input) || size_curve(one, two).1 {
        out.push(format!("{BY_DESIGN}a size or alpha curve of an input Halo 2's particle does not have, or two size curves of two inputs (Halo 2's size is one function; its range's middle stands)"));
    }
    out
}

/// The spec of the system whose first emitter is `emitter`, playing
/// `prt3` (of `blend`), in an event of `duration` seconds at `location`.
pub fn spec(emitter: &Emitter, prt3: &TagKey, blend: u16, duration: f32, location: i64) -> Result<SystemSpec, String> {
    let d = duration.max(particles::TICK);
    let n = mid(emitter.start) + mid(emitter.rate) * d;
    if n <= 0.0 {
        return Err("emits no particles (no starting count, no rate)".into());
    }
    let count = n.round().clamp(1.0, 200.0) as i16;
    let side = mid(emitter.size) * emitter.scale[0].max(0.0) * emitter.scale[1].max(0.0);
    if side <= 0.0 {
        return Err("its size is 0".into());
    }
    let life = if emitter.lifespan[1] > 0.0 { emitter.lifespan } else { [1.0; 2] };
    let location = i16::try_from(location).unwrap_or(0).max(0);
    Ok(SystemSpec {
        prt3: prt3.clone(),
        effect: H1EffectParticle {
            environment: 0,
            camera: 0,
            location,
            particle: None,
            count: [count; 2],
            velocity: emitter.velocity,
            velocity_cone: emitter.cone.clamp(0.0, 180.0).to_radians(),
            radius: [side; 2],
            tint: [[emitter.alpha, 1.0, 1.0, 1.0]; 2],
            direction: [0.0; 2],
            offset: [0.0; 3],
        },
        part: H1Particle {
            flags: 0,
            bitmap: None,
            collision_effect: None,
            death_effect: None,
            sequences: [0, 1, 0, 0],
            blend,
            lifespan: life,
            animation_rate: [0.0; 2],
            orientation: 0,
        },
        physics: emitter.physics,
        movement: None,
        size_curve: emitter.size_curve,
        alpha_curve: emitter.alpha_curve,
        shape: (emitter.shape, emitter.radius),
        spin: emitter.spin,
        stages: emitter.movement,
        lost: Vec::new(),
    })
}

/// A value in hundredths for a name; a value that is not a whole number of
/// hundredths is named by its bits, so two values of one name are one value.
fn quantity(v: f32) -> String {
    let n = (v * 100.0).round() as i32;
    if n as f32 / 100.0 != v {
        format!("x{:08x}", v.to_bits())
    } else if n < 0 {
        format!("n{}", -n)
    } else {
        n.to_string()
    }
}

/// The key and tag of the `pmov` of the physics `p` ([`Emitter::physics`])
/// under `prefix`: one kind 0 stage (Halo 2's retail default physics has
/// the same shape: kind 0, parameter ids 0, 1 and 2, stage words 7 and 0;
/// Halo 3's physics stage has the same ids and words), each parameter a
/// constant. Named by its values, so equal physics share one tag.
pub fn movement_tag(prefix: &str, p: [f32; 3]) -> Result<(TagKey, Block), String> {
    movement_tag_of(prefix, &Movement::physics(p))
}

/// The key and tag of the `pmov` of the stages `m` under `prefix`: its flags,
/// then per kind a stage of the kind's two words and its parameters, each a
/// constant. Named by its values, so equal movements share one tag; the
/// physics alone keeps its own name (`particle_physics`).
pub fn movement_tag_of(prefix: &str, m: &Movement) -> Result<(TagKey, Block), String> {
    let name = match m.physics_only() {
        Some(p) => format!("particle_physics\\g{}_d{}_t{}", quantity(p[0]), quantity(p[1]), quantity(p[2])),
        None => {
            let mut n = format!("particle_movement\\f{:02x}", m.flags);
            for (kind, stage) in m.stages.iter().enumerate() {
                let Some(ids) = stage else { continue };
                n.push_str(&format!("_k{kind}"));
                for (id, v) in ids.iter().enumerate() {
                    if let Some(v) = v {
                        n.push_str(&format!("_p{id}v{}", quantity(*v)));
                    }
                }
            }
            n
        }
    };
    let key = crate::structure::key(prefix, FourCC(*b"pmov"), &name);
    let def = Defs::builtin().group(FourCC(*b"pmov")).ok_or("no Halo 2 pmov definition")?;
    let stage_def = def.child("movements").ok_or("no pmov movements")?;
    let parameter_def = stage_def.child("parameters").ok_or("no pmov parameters")?;
    let mut stages = Vec::new();
    for (kind, ids) in m.stages.iter().enumerate() {
        let Some(ids) = ids else { continue };
        let mut parameters = Vec::new();
        for (id, v) in ids.iter().enumerate() {
            let Some(v) = v else { continue };
            let mut x = defs::default_record(parameter_def);
            x.set("id", Val::Int(id as i64)).map_err(|e| e.to_string())?;
            x.set("modifier_input", Val::Int(-1)).map_err(|e| e.to_string())?;
            x.set("function", Val::Data(particles::constant_data(*v, None))).map_err(|e| e.to_string())?;
            parameters.push(x);
        }
        let mut stage = defs::default_record(stage_def);
        stage.set("kind", Val::Int(kind as i64)).map_err(|e| e.to_string())?;
        let words = STAGE_WORDS[kind];
        stage.set("stage_masks", Val::Bytes([words[0].to_le_bytes(), words[1].to_le_bytes()].concat())).map_err(|e| e.to_string())?;
        stage.set("parameters", Val::Block(parameters)).map_err(|e| e.to_string())?;
        stages.push(stage);
    }
    let mut root = defs::default_record(def);
    root.set("flags", Val::Flags(m.flags)).map_err(|e| e.to_string())?;
    root.set("movements", Val::Block(stages)).map_err(|e| e.to_string())?;
    let block = defs::to_built(def, &root, &mut |_| None).map_err(|e| e.to_string())?;
    Ok((key, block))
}

/// The Halo 2 `prt3` record of a spec, an event's duration and stand-ins
/// for its `prt3` and its `pmov` (`None` without physics): the particle system record of the Halo 2 effect.
pub fn system_record(spec: &SystemSpec, prt3: map::TagId, movement: Option<map::TagId>, duration: f32) -> Result<defs::Record, String> {
    let mut r = particles::particle_system_with_movement(&spec.effect, &spec.part, prt3, duration, movement).map_err(|e| e.to_string())?;
    let mut set = |path: &str, v: Val| r.set(&format!("emitters[0].{path}"), v).map_err(|e| e.to_string());
    // The shape and its radius: Halo 2's emitter has Halo 3's shapes in
    // Halo 3's order (the sprayer is shape 0, the point and its cone).
    let (shape, radius) = spec.shape;
    set("emission_shape", Val::Int(shape.into()))?;
    if radius != 0.0 {
        set("shape_input.function", Val::Data(particles::constant_data(radius, None)))?;
    }
    // The spin rate, degrees a second (the property at `+0x38`).
    if spec.spin != 0.0 {
        set("spin_rate.function", Val::Data(particles::constant_data(spec.spin, None)))?;
    }
    Ok(r)
}

/// The first frame of a `frames` block (its first element counts the
/// frames; then each is x, y, width, height): the `uv_window` (`u0, u1,
/// v0, v1`) of a sheet of several, `None` for one whole picture.
pub fn first_frame(frames: &[[f32; 4]]) -> Option<[f32; 4]> {
    let count = frames.first()?[0];
    if count < 2.0 {
        return None;
    }
    let f = frames.get(1)?;
    Some([f[0], f[0] + f[2], f[1], f[1] + f[3]])
}

fn with_window(root: &Block, window: [f32; 4]) -> Result<Block, String> {
    let d = Defs::builtin().group(FourCC(*b"prt3")).ok_or("no Halo 2 prt3 definition")?;
    let mut r = defs::from_built(d, root).map_err(|e| e.to_string())?;
    r.set("flags_2", Val::Int(1)).map_err(|e| e.to_string())?;
    r.set("uv_window", Val::floats(&window)).map_err(|e| e.to_string())?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| e.to_string())
}

/// A sheet's `prt3` drawn from its bitmap's sprite sequence: the `frame`
/// property ramps 0 to 1 over the particle's life (input 0) and the last
/// sprite is the end (`prt3` flag `0x8`), so the sprites play in order.
fn with_animation(root: &Block) -> Result<Block, String> {
    let d = Defs::builtin().group(FourCC(*b"prt3")).ok_or("no Halo 2 prt3 definition")?;
    let mut r = defs::from_built(d, root).map_err(|e| e.to_string())?;
    let ramp = Function { kind: FunctionType::Identity, flags: 0, sub_types: [0; 2], range: [0.0, 1.0], unknown_0c: [0; 8], payload: Vec::new() };
    r.set("flags", Val::Int(0x18)).map_err(|e| e.to_string())?;
    r.set("frame.input", Val::Int(0)).map_err(|e| e.to_string())?;
    r.set("frame.function", Val::Data(ramp.to_bytes())).map_err(|e| e.to_string())?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| e.to_string())
}

/// The Halo 2 function of an age curve: a linear key function through
/// `samples` at 0, 1/3, 2/3 and 1 of the particle's life, valued 0 to 1.
fn curve_function(samples: [f32; CURVE_KEYS]) -> Result<Function, String> {
    use tags::effects::function::{Key, Set};
    let line = Function { kind: FunctionType::Identity, flags: 0, sub_types: [0; 2], range: [0.0, 1.0], unknown_0c: [0; 8], payload: Vec::new() };
    let mut f = line.with_kind(FunctionType::LinearKey).map_err(|e| e.to_string())?;
    let step = 1.0 / (CURVE_KEYS - 1) as f32;
    let keys = std::array::from_fn(|k| Key { value: samples[k + 1] - samples[k], position: k as f32 * step, inverse_span: 1.0 / step });
    f.write_set(0, &Set::LinearKey { base: samples[0], keys }).map_err(|e| e.to_string())?;
    Ok(f)
}

/// The `prt3` `root` with its `size` and `alpha` properties the age curves
/// `size` and `alpha` (input 0, the particle's age fraction; the emitter's
/// size and alpha are the curves' maximum). `None` leaves a property as it
/// is.
pub fn with_curves(root: &Block, size: Option<[f32; CURVE_KEYS]>, alpha: Option<[f32; CURVE_KEYS]>) -> Result<Block, String> {
    with_look(root, &Look { size: size.map(|s| (s, Feed::default())), alpha: alpha.map(|s| (s, Feed::default())), rotates: false })
}

/// What an emitter makes of its `prt3`'s properties: a curve for the size
/// and one for the alpha (samples and what feeds them), and whether the
/// sprite turns with the particle's phase.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    /// The size over its feed ([`Emitter::size_curve`], [`Emitter::size_feed`]).
    pub size: Option<([f32; CURVE_KEYS], Feed)>,
    /// The alpha over its feed.
    pub alpha: Option<([f32; CURVE_KEYS], Feed)>,
    /// The `rotation` property is the particle's phase, in turns ([`Emitter::rotates`]).
    pub rotates: bool,
}

impl Look {
    /// The look of `e`'s emitter.
    pub fn of(e: &Emitter) -> Self {
        Self { size: e.size_curve.map(|s| (s, e.size_feed)), alpha: e.alpha_curve.map(|s| (s, e.alpha_feed)), rotates: e.rotates }
    }

    /// Whether it changes the `prt3` at all.
    pub fn is_plain(&self) -> bool {
        self.size.is_none() && self.alpha.is_none() && !self.rotates
    }
}

/// The `prt3` `root` with the [`Look`]'s properties: the curves as linear key
/// functions of their feed's input (with its output modifier), the rotation
/// as the particle's phase (input 11, `0x4c`: turns).
pub fn with_look(root: &Block, look: &Look) -> Result<Block, String> {
    // The samples in 255ths, as [`look_key`] names them: one key, one tag.
    let (size, alpha) = (look.size.map(|(s, f)| (quantize(s), f)), look.alpha.map(|(s, f)| (quantize(s), f)));
    let d = Defs::builtin().group(FourCC(*b"prt3")).ok_or("no Halo 2 prt3 definition")?;
    let mut r = defs::from_built(d, root).map_err(|e| e.to_string())?;
    // The shared particle stem supplies the age and any random frame.
    // Each variant must also request the inputs its own properties read
    // at +0x98 (0x0022456a), including spin in the per-particle callback.
    let Some(&Val::Int(mut mask)) = r.at("input_mask") else { return Err("prt3 has no input mask".into()) };
    let bit = |i: i16| {
        1_u32.checked_shl(i as u32).map(i64::from).ok_or_else(|| format!("invalid prt3 input {i}"))
    };
    for (name, curve) in [("size", size), ("alpha", alpha)] {
        let Some((samples, feed)) = curve else { continue };
        mask |= bit(feed.input)?;
        r.set(&format!("{name}.input"), Val::Int(feed.input.into())).map_err(|e| e.to_string())?;
        if let Some((mode, input)) = feed.modifier {
            mask |= bit(input)?;
            r.set(&format!("{name}.output_modifier"), Val::Int(mode.into())).map_err(|e| e.to_string())?;
            r.set(&format!("{name}.modifier_input"), Val::Int(input.into())).map_err(|e| e.to_string())?;
        }
        r.set(&format!("{name}.function"), Val::Data(curve_function(samples)?.to_bytes())).map_err(|e| e.to_string())?;
    }
    if look.rotates {
        let ramp = Function { kind: FunctionType::Identity, flags: 0, sub_types: [0; 2], range: [0.0, 1.0], unknown_0c: [0; 8], payload: Vec::new() };
        mask |= 1 << PHASE_INPUT;
        r.set("rotation.input", Val::Int(PHASE_INPUT)).map_err(|e| e.to_string())?;
        r.set("rotation.function", Val::Data(ramp.to_bytes())).map_err(|e| e.to_string())?;
    }
    r.set("input_mask", Val::Int(mask)).map_err(|e| e.to_string())?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| e.to_string())
}

/// Halo 2's particle input 11: the particle's phase, wrapped to 0..1
/// (`0x248df0`; the spin adds to it, `0x00247307`).
const PHASE_INPUT: i64 = 11;

/// `samples` rounded to 255ths (the curve key's resolution).
fn quantize(samples: [f32; CURVE_KEYS]) -> [f32; CURVE_KEYS] {
    samples.map(|x| (x * 255.0).round().clamp(0.0, 255.0) / 255.0)
}

/// The key of the `prt3` `base` with the age curves `size` and `alpha`: the
/// base's path and the samples in 255ths, as hex.
pub fn curve_key(base: &TagKey, size: Option<[f32; CURVE_KEYS]>, alpha: Option<[f32; CURVE_KEYS]>) -> TagKey {
    look_key(base, &Look { size: size.map(|s| (s, Feed::default())), alpha: alpha.map(|s| (s, Feed::default())), rotates: false })
}

/// The key of the `prt3` `base` with the [`Look`]: [`curve_key`]'s name,
/// then each curve's feed when it is not the age, and `_r` for a rotation.
pub fn look_key(base: &TagKey, look: &Look) -> TagKey {
    let q = |c: Option<([f32; CURVE_KEYS], Feed)>| c.map_or_else(|| "x".to_owned(), |(v, _)| v.iter().map(|x| format!("{:02x}", (x * 255.0).round() as u8)).collect());
    let mut path = format!("{}_c{}_{}", base.path, q(look.size), q(look.alpha));
    for (tag, curve) in [('s', look.size), ('a', look.alpha)] {
        let Some((_, feed)) = curve else { continue };
        if feed != Feed::default() {
            path.push_str(&format!("_{tag}{}", feed.input));
            if let Some((mode, input)) = feed.modifier {
                path.push_str(&format!("m{mode}i{input}"));
            }
        }
    }
    if look.rotates {
        path.push_str("_r");
    }
    TagKey::new(base.group, path)
}

/// The tint of the gradient bitmap `path` of `set` ([`gradient_tint`]).
/// `None` when the bitmap is not in the map, does not decode or is black.
pub fn palette_tint<R: Read + Seek>(set: &mut h3_map::resource::MapSet<R>, path: &str) -> Option<[f32; 3]> {
    let texels = palette_texels(set, path)?;
    gradient_tint(texels.0, texels.1, &texels.2)
}

/// The stops of the gradient bitmap `path` of `set` ([`gradient_stops`]).
pub fn palette_stops<R: Read + Seek>(set: &mut h3_map::resource::MapSet<R>, path: &str) -> Option<[u32; 4]> {
    let texels = palette_texels(set, path)?;
    gradient_stops(texels.0, texels.1, &texels.2)
}

/// The gradient bitmap `path`'s texels (its first sprite), read once per set
/// (`MapSet::sprites`): effects name the same few gradients many times.
fn palette_texels<R: Read + Seek>(set: &mut h3_map::resource::MapSet<R>, path: &str) -> Option<std::sync::Arc<(usize, usize, Vec<u8>)>> {
    let id = set.main.find_tag(path, FourCc::new("bitm")?)?;
    if let Some(known) = set.sprites.get(&id) {
        return known.clone();
    }
    let read = read_palette(set, id);
    set.sprites.insert(id, read.clone());
    read
}

fn read_palette<R: Read + Seek>(set: &mut h3_map::resource::MapSet<R>, id: H3Id) -> Option<std::sync::Arc<(usize, usize, Vec<u8>)>> {
    let tag = set.main.read_typed(id).ok()?;
    let bm = h3_map::bitmap::Bitmap::read(&tag).ok()?;
    let mut pages = h3_map::bitmap::Pages::default();
    let (w, h, rgba) = crate::hud::sprite_texels(set, &mut pages, &bm, id, 0).ok()?;
    Some(std::sync::Arc::new((w as usize, h as usize, rgba)))
}

/// The four colours (packed ARGB, opaque) a gradient of RGBA8 texels `w` by
/// `h` has at 0, 1/3, 2/3 and 1 of its longer axis, each the average of the
/// texels within an eighth of the axis (and across the shorter one): the
/// stops Halo 2's colour function blends over the particle's age
/// ([`colour_function`]). `None` when the gradient is black throughout.
pub fn gradient_stops(w: usize, h: usize, rgba: &[u8]) -> Option<[u32; 4]> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let along_x = w >= h;
    let len = if along_x { w } else { h };
    let reach = (len / 8).max(1);
    let mut out = [0u32; 4];
    let mut lit = false;
    for (i, stop) in out.iter_mut().enumerate() {
        let centre = (len - 1) * i / (STOPS - 1);
        let (lo, hi) = (centre.saturating_sub(reach), (centre + reach).min(len - 1));
        let mut sum = [0.0f32; 3];
        let mut n = 0.0f32;
        for y in 0..h {
            for x in 0..w {
                let a = if along_x { x } else { y };
                if a >= lo && a <= hi {
                    let at = (y * w + x) * 4;
                    for (k, s) in sum.iter_mut().enumerate() {
                        *s += f32::from(rgba[at + k]);
                    }
                    n += 1.0;
                }
            }
        }
        let c = sum.map(|v| (v / n.max(1.0)).round().clamp(0.0, 255.0) as u32);
        lit |= c.iter().any(|v| *v > 12);
        *stop = 0xff00_0000 | c[0] << 16 | c[1] << 8 | c[2];
    }
    lit.then_some(out)
}

/// Stops of a colour function (Halo 2's `0x0013bc00` reads at most four).
const STOPS: usize = 4;

/// The bytes of a Halo 2 colour function over input `x` (0 to 1): four stops
/// blended along `x`. The header's flags carry the stop count in their high
/// nibble (4: all four; the output is raw), the first two stops sit in the
/// range words and the last two at `+0xc` (`Function::output_colour`).
pub fn colour_function(stops: [u32; 4]) -> Vec<u8> {
    let f = Function { kind: FunctionType::Identity, flags: 0x40, sub_types: [0; 2], range: [0.0, 0.0], unknown_0c: [0; 8], payload: Vec::new() };
    let mut b = f.to_bytes();
    b[4..8].copy_from_slice(&stops[0].to_le_bytes());
    b[8..12].copy_from_slice(&stops[1].to_le_bytes());
    b[12..16].copy_from_slice(&stops[2].to_le_bytes());
    b[16..20].copy_from_slice(&stops[3].to_le_bytes());
    b
}

/// The `prt3` `root` with its `color` property the gradient `stops` over the
/// particle's age (input 0).
pub fn with_colour(root: &Block, stops: [u32; 4]) -> Result<Block, String> {
    let d = Defs::builtin().group(FourCC(*b"prt3")).ok_or("no Halo 2 prt3 definition")?;
    let mut r = defs::from_built(d, root).map_err(|e| e.to_string())?;
    r.set("color.input", Val::Int(0)).map_err(|e| e.to_string())?;
    r.set("color.function", Val::Data(colour_function(stops))).map_err(|e| e.to_string())?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| e.to_string())
}

/// The tint of RGBA8 texels `w` by `h`: the average colour of the far half
/// of the longer axis (the bright end of a gradient), scaled so its
/// strongest channel is 1; `None` when that is black.
pub fn gradient_tint(w: usize, h: usize, rgba: &[u8]) -> Option<[f32; 3]> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let mut sum = [0.0f32; 3];
    let mut n = 0.0f32;
    for y in 0..h {
        for x in 0..w {
            let far = if w >= h { x >= w / 2 } else { y >= h / 2 };
            if far {
                let at = (y * w + x) * 4;
                for k in 0..3 {
                    sum[k] += f32::from(rgba[at + k]) / 255.0;
                }
                n += 1.0;
            }
        }
    }
    let c = sum.map(|v| v / n.max(1.0));
    let top = c[0].max(c[1]).max(c[2]);
    (top > 0.05).then(|| c.map(|v| v / top))
}

/// Converts the Halo 3 `prt3` `id` of `m` as a Halo 2 `prt3` on the stem
/// its blend picks from `shaders` (`h1_objects::particles::particle_shaders`),
/// its bitmap named by key under `prefix`. The error says why not.
pub fn convert_prt3<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id, key: TagKey, prefix: &str, shaders: &[ParticleShader]) -> Result<Prt3, String> {
    let tag = m.read_typed(id).map_err(|e| e.to_string())?;
    let group = FourCc::new("prt3").ok_or("prt3 fourcc")?;
    let rm = shader::read_method(m, group, &tag.root).map_err(|e| format!("its render method: {e}"))?;
    let blend_option = rm.picks.iter().find(|(c, _)| c == "blend_mode").map_or("alpha_blend", |(_, o)| o.as_str());
    let blend = blend_code(blend_option);
    let (stem_path, _) = particles::particle_stem(blend);
    let mut sh = shaders
        .iter()
        .find(|s| s.name == stem_path)
        .cloned()
        .ok_or_else(|| format!("the Halo 2 base has no stem {stem_path}"))?;
    let mut refs = Refs::new();
    sh.stem = refs.id(&TagKey::new(FourCC(*b"stem"), stem_path));
    let path = ["alpha_map", "base_map"]
        .iter()
        .find_map(|n| rm.params.textures.iter().find(|t| t.0 == *n).and_then(|t| t.1.clone()))
        .ok_or("no alpha_map or base_map bitmap")?;
    let bm_id = m.find_tag(&path, FourCc::new("bitm").ok_or("bitm fourcc")?).ok_or_else(|| format!("bitmap {path} is not in the map"))?;
    let bm_tag = m.read_typed(bm_id).map_err(|e| format!("bitmap {path}: {e}"))?;
    let bm = h3_map::bitmap::Bitmap::read(&bm_tag).map_err(|e| format!("bitmap {path}: {e}"))?;
    let image = bm.images.first().ok_or_else(|| format!("bitmap {path} has no image"))?;
    let size = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
    let bitmap = (refs.id(&shader::bitmap_key(prefix, &path)), size(image.width), size(image.height));
    let flag = H1Particle { flags: 0, bitmap: None, collision_effect: None, death_effect: None, sequences: [0, 1, 0, 0], blend, lifespan: [1.0; 2] , animation_rate: [0.0; 2], orientation: 0};
    let root = particles::particle(&flag, &sh, Some(bitmap), None, None).map_err(|e| e.to_string())?;
    let frames: Vec<[f32; 4]> = tag
        .root
        .block("frames")
        .unwrap_or_default()
        .iter()
        .map(|f| [f.float("x").unwrap_or(0.0), f.float("y").unwrap_or(0.0), f.float("width").unwrap_or(0.0), f.float("height").unwrap_or(0.0)])
        .collect();
    let sprites = bm.sequences.first().map_or(0, |s| s.sprites.len());
    let sheet = frames.first().is_some_and(|f| f[0] >= 2.0);
    let patched = if sheet && sprites >= 2 { Some(with_animation(&root)) } else { first_frame(&frames).map(|w| with_window(&root, w)) };
    let root = match patched {
        Some(Ok(patched)) => patched,
        _ => root,
    };
    let palette = rm.params.textures.iter().find(|t| t.0 == "palette").and_then(|t| t.1.clone());
    Ok(Prt3 { key, root, refs, blend, palette })
}

#[cfg(test)]
#[path = "particles_tests.rs"]
mod tests;
