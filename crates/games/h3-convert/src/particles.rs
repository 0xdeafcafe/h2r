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
//! Left out, each named by [`not_carried`] and [`PALETTE_LOSS`] only for
//! the emitters that have it ([`losses_of`]): the palette's colour over a
//! particle's age (one colour for its life), the emission shape (every
//! system is Halo 2's point emitter), the collider, wind and swarm
//! movements, the rotation, curves of another input or with an output
//! modifier, and curve shapes of type `0xa`; the `prt3` attachments are
//! not read.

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

/// Halo 3's emission shapes by `emission_shape`. Sprayer (a cone) and globe
/// are the point emitter's cone ([`Emitter::cone`]); the others are left out.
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

/// The effect's loss line for what the systems it wrote do not carry:
/// `lost` is each system's [`not_carried`] (and [`PALETTE_LOSS`]), joined
/// without repeats. `None` when every system carried all it has.
pub fn losses_of(lost: &[Vec<String>]) -> Option<String> {
    let mut all: Vec<&str> = Vec::new();
    for l in lost.iter().flatten() {
        if !all.contains(&l.as_str()) {
            all.push(l);
        }
    }
    (!all.is_empty()).then(|| format!("particle systems: {} not carried", all.join(", ")))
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
}

/// Samples of an age curve: the particle's age 0, 1/3, 2/3 and 1.
pub const CURVE_KEYS: usize = 4;

/// One piece of a Halo 3 curve function: it holds up to `end`.
struct Piece {
    end: f32,
    /// A line (slope, intercept; type 4) or a cubic (`x^3`, `x^2`, `x`,
    /// constant; type 7) of the age, in the order the data stores them.
    coefficients: Vec<f32>,
}

/// The pieces of the curve a Halo 3 function holds at `at`: a count, then
/// per piece a header word (its type in the first byte), the age it holds
/// up to (`f32::MAX` for the last) and its coefficients. Type 4 has two
/// coefficients, type 7 four; any other type (type `0xa` has seven, with
/// the re-parameterisation of Halo 2's spline 2) is not read.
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
            _ => return None,
        };
        let end = be_f32(blob, o + 4)?;
        let coefficients = (0..n).map(|k| be_f32(blob, o + 8 + 4 * k)).collect::<Option<Vec<_>>>()?;
        pieces.push(Piece { end, coefficients });
        o += 8 + 4 * n;
    }
    (count > 0 && count <= 8).then_some((pieces, o))
}

fn piece_value(pieces: &[Piece], x: f32) -> f32 {
    let p = pieces.iter().find(|p| x <= p.end).or(pieces.last());
    let Some(p) = p else { return 0.0 };
    let v = p.coefficients.iter().fold(0.0, |acc, c| acc * x + c);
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

/// The age curve of the emitter function `name`, when its input is the
/// particle's age and it has no output modifier.
fn age_curve(e: &Struct, name: &str, input: &str, modifier: &str) -> Option<[f32; CURVE_KEYS]> {
    if e.int(input) != Some(0) || e.int(modifier).unwrap_or(0) != 0 {
        return None;
    }
    age_samples(&function(e, name)?)
}

/// The physics stage of emitter `e` ([`Emitter::physics`]).
fn physics(e: &Struct) -> Option<[f32; 3]> {
    if e.int("particle_movement_flags").unwrap_or(0) & 1 == 0 {
        return None;
    }
    let stage = e.block("movements")?.iter().find(|m| m.int("type") == Some(0))?;
    let mut p = [0.0f32; 3];
    for q in stage.block("parameters").unwrap_or_default() {
        let Some(slot) = q.int("parameter_id").and_then(|i| usize::try_from(i).ok()).filter(|i| *i < 3) else { continue };
        if let Some(r) = function(q, "function").and_then(|b| range(&b)) {
            p[slot] = mid(r);
        }
    }
    p.iter().any(|v| *v != 0.0).then_some(p)
}

/// Reads emitter `e`'s functions.
pub fn read_emitter(e: &Struct) -> Emitter {
    let r = |name: &str| function(e, name).and_then(|b| range(&b));
    let angle = r("ending_interpolant_function_2").map_or(0.0, |v| v[1]).max(r("ending_interpolant_function_3").map_or(0.0, |v| v[1]));
    let globe = e.int("emission_shape") == Some(2);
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
        size_curve: {
            let one = age_curve(e, "particle_scale_multiple_of_size_function", "particle_scale_multiple_of_size_input_variable", "particle_scale_multiple_of_size_output_modifier");
            let two = age_curve(e, "particle_scale_multiple_of_size_function_2", "particle_scale_multiple_of_size_input_variable_2", "particle_scale_multiple_of_size_output_modifier_2");
            match (one, two) {
                (None, None) => None,
                (a, b) => {
                    let (a, b) = (a.unwrap_or([1.0; CURVE_KEYS]), b.unwrap_or([1.0; CURVE_KEYS]));
                    Some(std::array::from_fn(|i| a[i] * b[i]))
                }
            }
        },
        alpha_curve: age_curve(e, "particle_alpha_function", "particle_alpha_input_variable", "particle_alpha_output_modifier"),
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
/// named once: an emission shape other than the cone, a collider, swarm or
/// wind movement, a rotation, and a size or alpha curve that is not a
/// readable curve of the particle's age ([`read_emitter`] reads those).
pub fn not_carried(e: &Struct) -> Vec<String> {
    let mut out = Vec::new();
    let shape = e.int("emission_shape").unwrap_or(0);
    if shape != 0 && shape != 2 {
        let name = usize::try_from(shape).ok().and_then(|i| SHAPES.get(i)).copied().unwrap_or("unknown");
        out.push(format!("the {name} emission shape (Halo 2's point emitter with the cone stands)"));
    }
    let flags = e.int("particle_movement_flags").unwrap_or(0);
    let stage = |kind: i64| e.block("movements").is_some_and(|b| b.iter().any(|m| m.int("type") == Some(kind)));
    if flags & 0x3e != 0 || stage(1) {
        out.push("the collider (particles pass through surfaces)".into());
    }
    if flags & 0x40 != 0 || stage(2) {
        out.push("the swarm movement".into());
    }
    if flags & 0x80 != 0 || stage(3) {
        out.push("the wind movement".into());
    }
    let moves = |name: &str| function(e, name).and_then(|b| range(&b)).is_some_and(|r| r != [0.0, 0.0]);
    if moves("particle_rotation_25_90_5_180_1_360_adds_to_physics_function")
        || moves("particle_initial_rotation_rate_360_degree_rotations_per_second_function")
    {
        out.push("the particle's rotation".into());
    }
    let curves = [
        ("particle_scale_multiple_of_size_function", "particle_scale_multiple_of_size_input_variable", "particle_scale_multiple_of_size_output_modifier"),
        ("particle_scale_multiple_of_size_function_2", "particle_scale_multiple_of_size_input_variable_2", "particle_scale_multiple_of_size_output_modifier_2"),
        ("particle_alpha_function", "particle_alpha_input_variable", "particle_alpha_output_modifier"),
    ];
    let unread = curves.iter().any(|(name, input, modifier)| {
        let Some(b) = function(e, name).filter(|b| b.first() == Some(&8)) else { return false };
        e.int(input) != Some(0) || e.int(modifier).unwrap_or(0) != 0 || !curve_readable(&b)
    });
    if unread {
        out.push("a size or alpha curve of another input, with an output modifier or of a shape beyond lines and cubics (its range's middle stands)".into());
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
        lost: Vec::new(),
    })
}

/// The key and tag of the `pmov` of the physics `p` ([`Emitter::physics`])
/// under `prefix`: one kind 0 stage (Halo 2's retail default physics has
/// the same shape: kind 0, parameter ids 0, 1 and 2, stage words 7 and 0;
/// Halo 3's physics stage has the same ids and words), each parameter a
/// constant. Named by its values, so equal physics share one tag.
pub fn movement_tag(prefix: &str, p: [f32; 3]) -> Result<(TagKey, Block), String> {
    // A value that is not a whole number of hundredths is named by its bits,
    // so two values of one name are one value.
    let q = |v: f32| {
        let n = (v * 100.0).round() as i32;
        if n as f32 / 100.0 != v {
            format!("x{:08x}", v.to_bits())
        } else if n < 0 {
            format!("n{}", -n)
        } else {
            n.to_string()
        }
    };
    let name = format!("particle_physics\\g{}_d{}_t{}", q(p[0]), q(p[1]), q(p[2]));
    let key = crate::structure::key(prefix, FourCC(*b"pmov"), &name);
    let def = Defs::builtin().group(FourCC(*b"pmov")).ok_or("no Halo 2 pmov definition")?;
    let stage_def = def.child("movements").ok_or("no pmov movements")?;
    let parameter_def = stage_def.child("parameters").ok_or("no pmov parameters")?;
    let mut parameters = Vec::new();
    for (id, v) in p.iter().enumerate() {
        let mut x = defs::default_record(parameter_def);
        x.set("id", Val::Int(id as i64)).map_err(|e| e.to_string())?;
        x.set("modifier_input", Val::Int(-1)).map_err(|e| e.to_string())?;
        x.set("function", Val::Data(particles::constant_data(*v, None))).map_err(|e| e.to_string())?;
        parameters.push(x);
    }
    let mut stage = defs::default_record(stage_def);
    stage.set("kind", Val::Int(0)).map_err(|e| e.to_string())?;
    stage.set("unknown_c", Val::Bytes([7u32.to_le_bytes(), [0; 4]].concat())).map_err(|e| e.to_string())?;
    stage.set("parameters", Val::Block(parameters)).map_err(|e| e.to_string())?;
    let mut root = defs::default_record(def);
    root.set("flags", Val::Flags(1)).map_err(|e| e.to_string())?;
    root.set("movements", Val::Block(vec![stage])).map_err(|e| e.to_string())?;
    let block = defs::to_built(def, &root, &mut |_| None).map_err(|e| e.to_string())?;
    Ok((key, block))
}

/// The Halo 2 `prt3` record of a spec, an event's duration and stand-ins
/// for its `prt3` and its `pmov` (`None` without physics): the particle system record of the Halo 2 effect.
pub fn system_record(spec: &SystemSpec, prt3: map::TagId, movement: Option<map::TagId>, duration: f32) -> Result<defs::Record, String> {
    particles::particle_system_with_movement(&spec.effect, &spec.part, prt3, duration, movement).map_err(|e| e.to_string())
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
    // The samples in 255ths, as [`curve_key`] names them: one key, one tag.
    let (size, alpha) = (size.map(quantize), alpha.map(quantize));
    let d = Defs::builtin().group(FourCC(*b"prt3")).ok_or("no Halo 2 prt3 definition")?;
    let mut r = defs::from_built(d, root).map_err(|e| e.to_string())?;
    for (name, samples) in [("size", size), ("alpha", alpha)] {
        let Some(samples) = samples else { continue };
        r.set(&format!("{name}.input"), Val::Int(0)).map_err(|e| e.to_string())?;
        r.set(&format!("{name}.function"), Val::Data(curve_function(samples)?.to_bytes())).map_err(|e| e.to_string())?;
    }
    defs::to_built(d, &r, &mut |_| None).map_err(|e| e.to_string())
}

/// `samples` rounded to 255ths (the curve key's resolution).
fn quantize(samples: [f32; CURVE_KEYS]) -> [f32; CURVE_KEYS] {
    samples.map(|x| (x * 255.0).round().clamp(0.0, 255.0) / 255.0)
}

/// The key of the `prt3` `base` with the age curves `size` and `alpha`: the
/// base's path and the samples in 255ths, as hex.
pub fn curve_key(base: &TagKey, size: Option<[f32; CURVE_KEYS]>, alpha: Option<[f32; CURVE_KEYS]>) -> TagKey {
    let q = |c: Option<[f32; CURVE_KEYS]>| c.map_or_else(|| "x".to_owned(), |v| v.iter().map(|x| format!("{:02x}", (x * 255.0).round() as u8)).collect());
    TagKey::new(base.group, format!("{}_c{}_{}", base.path, q(size), q(alpha)))
}

/// The tint of the gradient bitmap `path` of `set` ([`gradient_tint`]).
/// `None` when the bitmap is not in the map, does not decode or is black.
pub fn palette_tint<R: Read + Seek>(set: &mut h3_map::resource::MapSet<R>, path: &str) -> Option<[f32; 3]> {
    let id = set.main.find_tag(path, FourCc::new("bitm")?)?;
    let tag = set.main.read_typed(id).ok()?;
    let bm = h3_map::bitmap::Bitmap::read(&tag).ok()?;
    let mut pages = h3_map::bitmap::Pages::default();
    let (w, h, rgba) = crate::hud::sprite_texels(set, &mut pages, &bm, id, 0).ok()?;
    gradient_tint(w as usize, h as usize, &rgba)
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
