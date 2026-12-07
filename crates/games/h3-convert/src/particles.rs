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
//! | `prt3` `frames` (first frame of a sheet) | the static `uv_window` |
//! | emitter `ending_interpolant_function_4` (starting count) and `_6` (emission rate) | the emitter's count: `starting + rate x event duration` |
//! | emitter `ending_interpolant_function_7` | the particle lifespan |
//! | emitter initial velocity | the initial speed |
//! | emitter size times its two scale multiples | the size |
//! | emitter alpha | the emitter alpha |
//! | the system's `location_index` | the system's location |
//!
//! A Halo 3 function holds its output range as two big-endian floats at
//! `+4` and `+8` of its bytes (`0x35`: ranged, `0x30`, `0x34`: constant
//! or curve with the same words; a curve's range is its minimum and
//! maximum), and the emission rate, which an input times by the
//! location's LOD, holds its range at `+0x10` and `+0x14`. A range is
//! taken as its middle, the maximum for a scale or an alpha curve.
//!
//! Left out, named by [`LOSSES`]: the palette's colour (white), the
//! sprite sheet's other frames and Halo 3's flipbook, gravity and the
//! movements, the emission shape and cone, the rotation, the scale and
//! alpha curves over the particle's age, and the `prt3` attachments.

use std::io::{Read, Seek};

use h1_objects::particles::{self, H1EffectParticle, H1Particle, ParticleShader};
use h1_store::Refs;
use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};
use map::FourCC;
use map::build::Block;
use tags::defs::{self, Defs, Val};
use tags::repo::TagKey;

use crate::shader;

/// What a converted particle does not carry, for the effect's losses.
pub const LOSSES: &str = "particle systems: the palette's colour (white), the sprite sheet's other frames, gravity and movements, the emission shape and cone, rotation and the curves over a particle's age are not carried";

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
#[derive(Debug, Clone, Copy, PartialEq)]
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
}

/// Reads emitter `e`'s functions.
pub fn read_emitter(e: &Struct) -> Emitter {
    let r = |name: &str| function(e, name).and_then(|b| range(&b));
    Emitter {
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
    }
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
            location,
            particle: None,
            count: [count; 2],
            velocity: emitter.velocity,
            velocity_cone: 0.1,
            radius: [side; 2],
            tint: [[emitter.alpha, 1.0, 1.0, 1.0]; 2],
        },
        part: H1Particle {
            flags: 0,
            bitmap: None,
            collision_effect: None,
            death_effect: None,
            sequences: [0, 1, 0, 0],
            blend,
            lifespan: life,
        },
    })
}

/// The Halo 2 `prt3` record of a spec, an event's duration and a stand-in
/// for its `prt3`: the particle system record of the Halo 2 effect.
pub fn system_record(spec: &SystemSpec, prt3: map::TagId, duration: f32) -> Result<defs::Record, String> {
    particles::particle_system(&spec.effect, &spec.part, prt3, duration).map_err(|e| e.to_string())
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
    let flag = H1Particle { flags: 0, bitmap: None, collision_effect: None, death_effect: None, sequences: [0, 1, 0, 0], blend, lifespan: [1.0; 2] };
    let root = particles::particle(&flag, &sh, Some(bitmap), None, None).map_err(|e| e.to_string())?;
    let frames: Vec<[f32; 4]> = tag
        .root
        .block("frames")
        .unwrap_or_default()
        .iter()
        .map(|f| [f.float("x").unwrap_or(0.0), f.float("y").unwrap_or(0.0), f.float("width").unwrap_or(0.0), f.float("height").unwrap_or(0.0)])
        .collect();
    let root = match first_frame(&frames).map(|w| with_window(&root, w)) {
        Some(Ok(patched)) => patched,
        _ => root,
    };
    Ok(Prt3 { key, root, refs, blend })
}

#[cfg(test)]
#[path = "particles_tests.rs"]
mod tests;
