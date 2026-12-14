//! Halo 1 particles and contrails as Halo 2 `prt3` and `cont`, written
//! from the definitions (`crates/formats/tag-defs-data/defs/prt3.txt`, `cont.txt`).
//!
//! **Contrails.** Halo 2's `cont` is Halo 1's with its two tag references
//! shortened (16 bytes to 8) and the padding between the root's halves
//! dropped: V, word for word on the contrails both games ship (the sniper
//! rifle's, the needler's, the plasma rifle's; `tests/particles_disc.rs`
//! `contrail_survey`). So a converted contrail is Halo 1's spans at Halo
//! 2's offsets ([`CONT_SPANS`], [`CONT_POINT_SPANS`]), its bitmap converted
//! (`h1bitmaps`). The points' physics (`pphy`) has no converter here: it is
//! null, as on Halo 2's plasma streaks (V).

use h1_map::{H1Map, Tag, TagId as H1TagId};
use map::build::Block;
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Record, StructDef, Val};
use tags::effects::function::{Function, FunctionType};
use h1_tags::attachment::{
    DIRECTIONAL_BIRTH, POPULATION_CLOCK, RADIAL_BIRTH, population_word,
};

use crate::h1::{reference, tag_bytes};
use crate::{Error, Result};

#[path = "particle_mask.rs"]
mod particle_mask;
pub(crate) use particle_mask::{Mask, sprite_sequences};

/// Halo 1 `cont` root size (V: every one is `0x144` plus `0x68` per point,
/// its point block at `+0x138`).
pub const H1_CONT_SIZE: usize = 0x144;
/// Halo 1 contrail point size.
pub const H1_CONT_POINT_SIZE: usize = 0x68;
/// Halo 1 `cont +0x138`: the points.
pub const H1_CONT_POINTS: usize = 0x138;

/// (Halo 2 field, Halo 1 offset, length) of a contrail root (`cont.txt`).
pub const CONT_SPANS: &[(&str, usize, usize)] = &[
    ("point_generation_rate", 0x4, 0x2c),
    ("first_sequence_index", 0x40, 0x4),
    ("@0x60", 0xa8, 0x28),
    ("secondary_map_anchor", 0xe0, 0x58),
];
/// The same for a point.
pub const CONT_POINT_SPANS: &[(&str, usize, usize)] = &[("duration", 0x0, 0x10), ("width", 0x40, 0x28)];

/// A Halo 1 contrail: its root and points' bytes and its bitmap.
#[derive(Clone, Debug, PartialEq)]
pub struct H1Contrail {
    pub flags: u32,
    pub root: Vec<u8>,
    pub bitmap: Option<H1TagId>,
    pub points: Vec<Vec<u8>>,
}

impl H1Contrail {
    pub fn read(map: &H1Map, tag: &Tag) -> Result<Self> {
        let b = tag_bytes(map, tag, b"cont", H1_CONT_SIZE)?;
        let blk = h1_map::Block::read(b, H1_CONT_POINTS).ok_or(Error::Truncated("cont points"))?;
        let points = map
            .block(blk, H1_CONT_POINT_SIZE)?
            .chunks_exact(H1_CONT_POINT_SIZE)
            .map(<[u8]>::to_vec)
            .collect();
        Ok(Self {
            flags: u32::from_le_bytes(b[0..4].try_into().expect("4")),
            root: b[..H1_CONT_SIZE].to_vec(),
            bitmap: reference(map, b, 0x30),
            points,
        })
    }
}

fn def(group: &[u8; 4]) -> Result<&'static StructDef> {
    Defs::builtin()
        .group(FourCC(*group))
        .ok_or_else(|| Error::Invalid(format!("no definition for {}", FourCC(*group))))
}

fn set(r: &mut Record, path: &str, v: Val) -> Result<()> {
    r.set(path, v).map_err(|e| Error::Invalid(e.to_string()))
}

fn spans(r: &mut Record, from: &[u8], list: &[(&str, usize, usize)]) -> Result<()> {
    for (field, at, len) in list {
        let bytes = from
            .get(*at..at + len)
            .ok_or(Error::Truncated("contrail span"))?;
        set(r, field, Val::Bytes(bytes.to_vec()))?;
    }
    Ok(())
}

/// Rebuild the point-physics tag named by a contrail point.
pub fn point_physics(source: &[u8]) -> Result<Block> {
    let b = source
        .get(..0x34)
        .ok_or(Error::Truncated("point physics"))?;
    let word = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().expect("field"));
    let d = def(b"pphy")?;
    let mut r = defs::default_record(d);
    set(&mut r, "flags", Val::Int(word(0).into()))?;
    for (name, at) in [
        ("mass", 4),
        ("liquid_buoyancy", 8),
        ("air_buoyancy", 12),
        ("density", 0x20),
        ("air_drag", 0x24),
        ("liquid_drag", 0x28),
        ("friction", 0x2c),
        ("restitution", 0x30),
    ] {
        set(&mut r, name, Val::Float(f32::from_bits(word(at))))?;
    }
    defs::to_built(d, &r, &mut |_| None).map_err(|e| Error::Invalid(e.to_string()))
}

/// The `cont` root for `c`, its bitmap `bitmap` (converted, or null).
pub fn contrail(c: &H1Contrail, bitmap: Option<TagId>, physics: &[Option<TagId>]) -> Result<Block> {
    if physics.len() != c.points.len() {
        return Err(Error::Invalid("contrail physics count".into()));
    }
    let d = def(b"cont")?;
    let mut r = defs::default_record(d);
    set(&mut r, "flags", Val::Int(c.flags.into()))?;
    spans(&mut r, &c.root, CONT_SPANS)?;
    set(&mut r, "bitmap", Val::tag(FourCC(*b"bitm"), bitmap.unwrap_or(TagId::NULL)))?;
    let pd = d.child("points").expect("cont points");
    let points = c
        .points
        .iter()
        .zip(physics)
        .map(|(p, physics)| {
            let mut x = defs::default_record(pd);
            if let Some(id) = physics {
                set(&mut x, "physics", Val::tag(FourCC(*b"pphy"), *id))?;
            }
            spans(&mut x, p, CONT_POINT_SPANS)?;
            Ok(x)
        })
        .collect::<Result<Vec<_>>>()?;
    set(&mut r, "points", Val::Block(points))?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| Error::Invalid(e.to_string()))
}

// ------------------------------------------------------------ particle shader
//
// **The compiled particle shader.** A `prt3`'s `postprocess` (`+0x8c`) is
// what Halo 2's tag compiler makes of its shader template (`stem`) and its
// parameters; the draw path reads only this (`prt3.txt`). Retail particles
// with no animated parameter follow one rule from their stem (V, every one
// on the disc, `tests/particles_disc.rs`
// `retail_particle_shaders_compile_from_their_stems`):
//
// - one `bitmaps`, `colors` and `vectors` element per instance source the
//   stem's bindings name (the binding's `source` byte, through each
//   implementation's bitmap, pixel-constant and vertex-constant ranges);
// - `lods`, `layers` and `passes` mirror the stem's: a lod's layer range,
//   a layer's pass range and a pass's implementation range are the
//   stem's, the lod's layer mask (layers with animation data) zero;
// - one `implementations` element per stem implementation, its animation
//   ranges empty; no properties, property references or animations;
// - a bitmap's `lod_offset` is `log2(max(width, height))` of its first
//   image times `ln(2)^2`, its image 0;
// - `parameter_bitmaps` is five entries, the first naming bitmap 0, the
//   rest `-1`; `parameter_colors` two zero colours, `parameter_scalars`
//   six zeros.
//
// The texture transform is identity (unit scale, zero offset). The second
// vertex default is the homogeneous origin. The blend's pixel constants
// start at zero; the emitter supplies the particle colours.
/// One stem's compiled-shader role on a base: the stem, its compiled
/// postprocess and the colour and vector values its particles hold.
#[derive(Clone, Debug)]
pub struct ParticleShader {
    pub name: String,
    pub stem: TagId,
    pub template: tags::shader::TemplatePostprocess,
    pub colors: Vec<u32>,
    pub vectors: Vec<[f32; 4]>,
}

impl ParticleShader {
    /// Default parameter values for the compiled stem's binding ranges.
    pub fn from_template(name: String, stem: TagId, template: tags::shader::TemplatePostprocess) -> Self {
        let (_, colors, count) = source_counts(&template);
        let mut vectors = vec![[0.0; 4]; count];
        if let Some(uv) = vectors.first_mut() {
            *uv = [1.0, 1.0, 0.0, 0.0];
        }
        if let Some(origin) = vectors.get_mut(1) {
            *origin = [0.0, 0.0, 0.0, 1.0];
        }
        Self { name, stem, template, colors: vec![0; colors], vectors }
    }
}

/// The instance elements the stem's bindings read: (bitmaps, colors,
/// vectors), each one past the highest `source` its ranges name.
pub fn source_counts(t: &tags::shader::TemplatePostprocess) -> (usize, usize, usize) {
    let mut n = [0usize; 3];
    for i in &t.implementations {
        for (k, r) in [i.bitmaps, i.pixel_constants, i.vertex_constants].into_iter().enumerate() {
            for b in r.indices() {
                if let Some(b) = t.bindings.get(b) {
                    n[k] = n[k].max(usize::from(b.source) + 1);
                }
            }
        }
    }
    (n[0], n[1], n[2])
}

/// A bitmap parameter's `lod_offset` for a bitmap whose first image is
/// `width` by `height`.
pub fn lod_offset(width: u16, height: u16) -> f32 {
    let ln2 = std::f32::consts::LN_2;
    f32::from(width.max(height).max(1)).log2() * ln2 * ln2
}

/// Read the compiled particle stems directly. Conversion only needs a
/// stem's bindings; a base can supply a stem without any particle on it.
pub fn particle_shaders(base: &crate::base::Base) -> Result<Vec<ParticleShader>> {
    let meta = base.meta.shader_view();
    let mut out = Vec::new();
    for t in base.tags.iter().filter(|t| t.1 == FourCC(*b"stem")
        && t.2.rsplit('\\').next().is_some_and(|name| name.starts_with("particle_"))) {
        let template = tags::shader::ShaderTemplate::decode(&meta, t.3)
            .map_err(|e| Error::Invalid(format!("{}: {e}", t.2)))?
            .compiled()
            .map_err(|e| Error::Invalid(format!("{}: {e}", t.2)))?
            .clone();
        out.push(ParticleShader::from_template(t.2.clone(), t.0, template));
    }
    Ok(out)
}

/// The compiled shader (`prt3` `postprocess` element) of a particle on
/// `s` whose one bitmap parameter is `bitmap` (its tag and first image's
/// size), compiled by the rule above.
pub fn particle_postprocess(s: &ParticleShader, bitmap: Option<(TagId, u16, u16)>) -> Result<Record> {
    let d = def(b"prt3")?.child("postprocess").expect("prt3 postprocess");
    let t = &s.template;
    let (bitmaps, colors, vectors) = source_counts(t);
    let mut r = defs::default_record(d);
    let datum = |id: Option<TagId>| Val::Datum(id.map_or(defs::Target::Null, defs::Target::Id));
    set(&mut r, "template", datum(Some(s.stem)))?;
    let el = |name: &str| d.child(name).expect("postprocess child");
    let mut list = Vec::new();
    for k in 0..bitmaps {
        let mut x = defs::default_record(el("bitmaps"));
        let b = bitmap.filter(|_| k == 0);
        set(&mut x, "bitmap", datum(b.map(|b| b.0)))?;
        set(&mut x, "image", Val::Int(0))?;
        set(&mut x, "lod_offset", Val::Float(b.map_or(0.0, |b| lod_offset(b.1, b.2))))?;
        list.push(x);
    }
    set(&mut r, "bitmaps", Val::Block(list))?;
    let mut list = Vec::new();
    for k in 0..colors {
        let mut x = defs::default_record(el("colors"));
        set(&mut x, "color", Val::Int(s.colors.get(k).copied().unwrap_or(0).into()))?;
        list.push(x);
    }
    set(&mut r, "colors", Val::Block(list))?;
    let mut list = Vec::new();
    for k in 0..vectors {
        let mut x = defs::default_record(el("vectors"));
        set(&mut x, "vector", Val::floats(&s.vectors.get(k).copied().unwrap_or([0.0; 4])))?;
        list.push(x);
    }
    set(&mut r, "vectors", Val::Block(list))?;
    let mut list = Vec::new();
    for l in &t.lods {
        let mut x = defs::default_record(el("lods"));
        set(&mut x, "layer_mask", Val::Int(0))?;
        set(&mut x, "layers", Val::Int(l.layers.encode().into()))?;
        list.push(x);
    }
    set(&mut r, "lods", Val::Block(list))?;
    let mut list = Vec::new();
    for l in &t.layers {
        let mut x = defs::default_record(el("layers"));
        set(&mut x, "passes", Val::Int(l.encode().into()))?;
        list.push(x);
    }
    set(&mut r, "layers", Val::Block(list))?;
    let mut list = Vec::new();
    for p in &t.passes {
        let mut x = defs::default_record(el("passes"));
        set(&mut x, "implementations", Val::Int(p.implementations.encode().into()))?;
        list.push(x);
    }
    set(&mut r, "passes", Val::Block(list))?;
    let mut list = Vec::new();
    for _ in &t.implementations {
        list.push(defs::default_record(el("implementations")));
    }
    set(&mut r, "implementations", Val::Block(list))?;
    let mut list = Vec::new();
    for k in 0..5 {
        let mut x = defs::default_record(el("parameter_bitmaps"));
        let named = k == 0 && bitmaps > 0;
        set(&mut x, "bitmap_index", Val::Int(if named { 0 } else { -1 }))?;
        set(&mut x, "animated_parameter_index", Val::Int(-1))?;
        list.push(x);
    }
    set(&mut r, "parameter_bitmaps", Val::Block(list))?;
    let list = (0..2).map(|_| defs::default_record(el("parameter_colors"))).collect();
    set(&mut r, "parameter_colors", Val::Block(list))?;
    let list = (0..6).map(|_| defs::default_record(el("parameter_scalars"))).collect();
    set(&mut r, "parameter_scalars", Val::Block(list))?;
    Ok(r)
}

// ------------------------------------------------------------- particles
//
// **Particles.** A Halo 1 `part` (root `0x164`; `tests/particles_disc.rs`
// `halo1_layout_survey`, `particle_root_survey`) becomes a `prt3` on the
// shader template its framebuffer blend function names: the `u16` at
// `+0xda` holds 0, 3, 6 or 7 (V), and the particles Halo 2 ships again
// pair them with Halo 2's stems (V: smoke, blood and debris are 0 and
// alpha blend in Halo 2; flashes and sparks 3 and additive; ice 7 and
// premultiplied). Blends 6 and 7 build the pass and the secondary-map
// bindings from the H1 effect shader. Its primary bitmap (`+0x4`) is the
// stem's `alpha_map_texture`, its sprite sequences Halo 1's (`+0x98` first, `+0x9a`
// initial and `+0x9c` looping counts: one random sequence per particle
// among them, prt3 flag `0x10`), its collision and death effects
// (`+0x48`, `+0x58`) converted. The five properties are constants as the
// base's particle evaluator reads them: white, opaque,
// unit size (the emitter scales it), no rotation, the first sprite.
//
// **The frame property is never empty.** Many of the base's static
// particles leave `frame` (`+0x5c`) with no function data: they draw the
// static quad (`flags_2` bit 0, E `0x002246e0`), a path that never reads
// it. A converted particle draws its bitmap's sprites (`flags_2` 0), and
// that path (E `0x00224846`: a sprites bitmap with sprites in the chosen
// sequence) evaluates `frame` through the property wrapper `0x00246cd0`,
// which reads the function's header byte 1 (`test byte [edi+1], 0xf0`
// at `0x00246cfc`) with no check for a null pointer. An empty `frame`
// faults reading address 1 the moment such a particle is drawn (Blood
// Gulch's grenade effects, P: the fault's property was a converted prt3's
// `frame`, data count 0 and address 0). So an empty or unparseable frame
// is written as [`first_sprite_frame`]: a constant with range `[0, 0]`,
// the first sprite of the particle's sequence.

/// Halo 1 `part` root size (V: all 143 distinct tags).
pub const H1_PART_SIZE: usize = 0x164;

/// A Halo 1 particle, the fields converted.
#[derive(Clone, Debug, PartialEq)]
pub struct H1Particle {
    pub flags: u32,
    /// `+0x4` bitmap.
    pub bitmap: Option<H1TagId>,
    /// `+0x48` collision effect (`effe` or `snd!`), `+0x58` death effect.
    pub collision_effect: Option<H1TagId>,
    pub death_effect: Option<H1TagId>,
    /// `+0x98`, `+0x9a`, `+0x9c`, `+0x9e`: first sequence, then the
    /// initial, looping and final sequence counts.
    pub sequences: [u16; 4],
    /// `+0xda` framebuffer blend function.
    pub blend: u16,
    /// `+0x38` lifespan bounds, seconds.
    pub lifespan: [f32; 2],
    /// `+0x80` animation rate bounds, sprites a second (see "Particle
    /// life").
    pub animation_rate: [f32; 2],
    /// `+0xac` orientation: 0 screen facing, 1 parallel to direction, 2
    /// perpendicular to direction (see "Particle orientation").
    pub orientation: u16,
}

impl H1Particle {
    pub fn read(map: &H1Map, tag: &Tag) -> Result<Self> {
        let b = tag_bytes(map, tag, b"part", H1_PART_SIZE)?;
        let h = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().expect("4"));
        Ok(Self {
            flags: u32::from_le_bytes(b[0..4].try_into().expect("4")),
            bitmap: reference(map, b, 0x4),
            collision_effect: reference(map, b, 0x48),
            death_effect: reference(map, b, 0x58),
            sequences: [h(0x98), h(0x9a), h(0x9c), h(0x9e)],
            blend: h(0xda),
            lifespan: [f(0x38), f(0x3c)],
            animation_rate: [f(0x80), f(0x84)],
            orientation: h(0xac),
        })
    }

    /// The sequences a particle picks from: (first, count).
    pub fn sequence_range(&self) -> (u16, u16) {
        (self.sequences[0], (self.sequences[1] + self.sequences[2]).max(1))
    }
}

/// A `part`'s point physics (see "Particle physics" in
/// docs/games/h1/objects/rebuild-effects.md). Halo 1 steps every free effect
/// particle through 0x00080720 (`0x0010e2da`) with the `part`'s `pphy`,
/// a radius of the particle's radius times its radius animation
/// (`0x0010dc20`), and deletes it by the medium it is in or a contact
/// (`0x0010e3c3..0x0010e418`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct H1PartPhysics {
    /// `+0x14` point physics (`pphy`).
    pub physics: Option<H1TagId>,
    /// `+0x74`, `+0x78` radius animation: the radius scale at birth and at
    /// the end of the lifespan, lerped by age (`0x0010dc51`).
    pub radius_animation: [f32; 2],
    /// `+0x0` flags; 0x20 dies on contact with structure, 0x80 in liquid,
    /// 0x100 in air.
    pub flags: u32,
}

impl H1PartPhysics {
    pub fn read(map: &H1Map, tag: &Tag) -> Result<Self> {
        let b = tag_bytes(map, tag, b"part", H1_PART_SIZE)?;
        let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().expect("4"));
        Ok(Self {
            physics: reference(map, b, 0x14),
            radius_animation: [f(0x74), f(0x78)],
            flags: u32::from_le_bytes(b[0..4].try_into().expect("4")),
        })
    }

    /// The flags as the runtime's death flags
    /// (`h1_tags::attachment::KILL_*`): Halo 1 deletes on contact with
    /// `+0x0` bit 0x20 (`0x0010e3c3`), in air with 0x100 (`0x0010e406`),
    /// in liquid with 0x80 (`0x0010e413`).
    pub fn type_flags(&self) -> u32 {
        use h1_tags::attachment::{KILL_IN_AIR, KILL_IN_LIQUID, KILL_ON_CONTACT};
        [(0x20, KILL_ON_CONTACT), (0x80, KILL_IN_LIQUID), (0x100, KILL_IN_AIR)]
            .into_iter()
            .filter(|(bit, _)| self.flags & bit != 0)
            .fold(0, |a, (_, kill)| a | kill)
    }

    /// The radius the drag reads at birth and at the end of the life
    /// Halo 2 gives the particle: the midpoint of effect particle radius
    /// bounds `radius` times [`radius_scale`] (`life` the seconds written
    /// as the emitter's lifespan, `lifespan` the `part`'s own bounds).
    /// The runtime lerps between the two by the particle's age
    /// (`h1_particle_physics`), as Halo 1 lerps `+0x74..+0x78` each tick
    /// (`0x0010dc20`).
    pub fn radius(&self, radius: [f32; 2], life: f32, lifespan: [f32; 2]) -> [f32; 2] {
        radius_scale(self.radius_animation, life, mid(lifespan)).map(|s| mid(radius) * s)
    }
}

/// The radius animation `+0x74..+0x78` over the life Halo 2 gives a
/// particle: its scale at birth and at the end of `life` seconds. Halo 1
/// lerps it by the age over the particle's lifespan (`0x0010dc20`:
/// `(a + (b - a) x age / lifespan) x radius`), so a life cut short of
/// `lifespan` ends part way; a lifespan of zero takes the whole span.
pub fn radius_scale(animation: [f32; 2], life: f32, lifespan: f32) -> [f32; 2] {
    let [a, b] = animation;
    let k = if lifespan > 0.0 && life.is_finite() { life / lifespan } else { 1.0 };
    [a, a + (b - a) * k]
}

/// `part` flag `0x10`: deleted when it comes to rest on the ground
/// (`0x0010e497`); Halo 2's `prt3` flag `0x200` is the same test
/// (`0x00247317`), see "Dies at rest".
pub const PART_DIES_AT_REST: u32 = 0x10;
/// `prt3` flag `0x200`: dies at rest (accessor `0x002242f0`).
pub const PRT3_DIES_AT_REST: i64 = 0x200;

/// What a converted `part` draws that is not in [`H1Particle`]: the
/// `prt3`'s size property over the particle's life (its scale at birth
/// and at death, the emitter giving the radius) and whether it dies at
/// rest. [`Default`] is the constant 1 and no death at rest, what a `pctl`
/// state and a Halo 3 emitter take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartLook {
    pub size: [f32; 2],
    pub dies_at_rest: bool,
    /// The alpha over the particle's life (see "Particle fade"); `None` is
    /// the constant 1.
    pub fade: Option<AlphaFade>,
}

impl Default for PartLook {
    fn default() -> Self {
        Self { size: [1.0; 2], dies_at_rest: false, fade: None }
    }
}

/// A `part`'s draw fields beyond [`H1Particle`] (see "Particle size" and
/// "Dies at rest").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct H1PartDraw {
    /// `+0x0` flags.
    pub flags: u32,
    /// `+0x74`, `+0x78` radius animation.
    pub radius_animation: [f32; 2],
    /// `+0xa8`: one over the longest side in pixels of the particle's
    /// largest sprite (`0x0005a27d`).
    pub pixel_scale: f32,
    /// `+0x40`, `+0x44` fade-in and fade-out times, seconds
    /// (`0x0005a2ba`).
    pub fade: [f32; 2],
}

impl H1PartDraw {
    pub fn read(map: &H1Map, tag: &Tag) -> Result<Self> {
        let b = tag_bytes(map, tag, b"part", H1_PART_SIZE)?;
        let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().expect("4"));
        Ok(Self {
            flags: u32::from_le_bytes(b[0..4].try_into().expect("4")),
            radius_animation: [f(0x74), f(0x78)],
            pixel_scale: f(0xa8),
            fade: [f(0x40), f(0x44)],
        })
    }

    /// The `prt3` look of the particle, `life` the seconds the emitter
    /// gives it ([`particle_life`]), `lifespan` its `+0x38` bounds and
    /// `sprite` [`sprite_scale`] of its first sprites.
    pub fn look(&self, life: f32, lifespan: [f32; 2], sprite: f32) -> PartLook {
        PartLook {
            size: radius_scale(self.radius_animation, life, mid(lifespan)).map(|s| s * sprite),
            dies_at_rest: self.flags & PART_DIES_AT_REST != 0,
            fade: alpha_fade(self.fade, life, mid(lifespan)),
        }
    }
}

/// The alpha of a particle over its life as piecewise-linear points: up to
/// four `(age over life, alpha)` pairs, in order, the last at 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlphaFade {
    pub points: [[f32; 2]; 4],
    /// How many of `points` are used.
    pub len: usize,
}

/// A `part`'s fade as the alpha its sprite is drawn at (`0x0005a2ba`): the
/// age over the fade-in time while the age is under it, times the time left
/// (the particle's lifespan less its age) over the fade-out time while that
/// is under it. A time of 0 does not fade. `life` is the seconds the emitter
/// gives the particle (it may be cut short of `lifespan`), `lifespan` the
/// particle's own. `None` when neither time fades. The product of an
/// overlapping fade-in and fade-out is joined by straight lines between its
/// breakpoints (D).
pub fn alpha_fade(fade: [f32; 2], life: f32, lifespan: f32) -> Option<AlphaFade> {
    let [fade_in, fade_out] = fade;
    if !(fade_in > 0.0 || fade_out > 0.0) {
        return None;
    }
    let life = if life.is_finite() && life > 0.0 { life } else { lifespan };
    if !(life > 0.0) {
        return None;
    }
    let alpha = |age: f32| {
        let mut a = 1.0f32;
        if fade_in > 0.0 && age < fade_in {
            a = age / fade_in;
        }
        let left = lifespan - age;
        if fade_out > 0.0 && left < fade_out {
            a *= left / fade_out;
        }
        a.clamp(0.0, 1.0)
    };
    let mut ages = vec![0.0, life];
    for knee in [fade_in, lifespan - fade_out] {
        if knee > 0.0 && knee < life {
            ages.push(knee);
        }
    }
    ages.sort_by(f32::total_cmp);
    ages.dedup();
    let mut points = [[1.0, 0.0]; 4];
    for (k, age) in ages.iter().enumerate() {
        points[k] = [age / life, alpha(*age)];
    }
    Some(AlphaFade { points, len: ages.len() })
}

/// The share of the particle's size its drawn sprite spans (see "Particle
/// size"): Halo 1 draws a sprite at its own pixels times `2 x radius x
/// pixel_scale` (`0x0005a27d`, `0x00059090`), so one smaller than the
/// largest is smaller in proportion; Halo 2 spans every frame at the
/// size. A converted particle draws its sequence's first sprite (its frame
/// property is [`first_sprite_frame`]), or one picked at random from the
/// sequence when `random_frame` (`part` flag `0x4`, see "Particle frame"),
/// so the share is that sprite's longest side times `pixel_scale`, the mean
/// over the sprites it picks among and the `count` sequences from `first`
/// (D: Halo 2 picks one sequence per particle and sizes them alike). 1
/// with no sprite or no pixel scale.
pub fn sprite_scale(
    sequences: &[h1_map::bitmap::Sequence],
    widths: &[u16],
    first: u16,
    count: u16,
    pixel_scale: f32,
    random_frame: bool,
) -> f32 {
    if !(pixel_scale > 0.0) {
        return 1.0;
    }
    let sides: Vec<f32> = sequences
        .iter()
        .skip(usize::from(first))
        .take(usize::from(count.max(1)))
        .filter(|s| s.first_image != -1)
        .flat_map(|s| s.sprites.iter().take(if random_frame { usize::MAX } else { 1 }))
        .filter_map(|sprite| {
            let w = usize::try_from(sprite.image).ok().and_then(|i| widths.get(i))?;
            let [l, r, t, b] = sprite.bounds;
            Some((r - l).abs().max((b - t).abs()) * f32::from(*w))
        })
        .collect();
    if sides.is_empty() {
        return 1.0;
    }
    sides.iter().sum::<f32>() / sides.len() as f32 * pixel_scale
}

/// The Halo 2 stem for a Halo 1 blend function, and whether the pairing
/// is proven. For 6 and 7 the secondary map selects a compiled program variant.
pub fn particle_stem(blend: u16) -> (&'static str, bool) {
    use h1_convert::shad::program::glass::{ParticleBlend, ParticleCoordinates};
    if let Some(program) = ParticleBlend::from_source(blend) {
        return (program.stem(ParticleCoordinates::Primary), true);
    }
    match blend {
        0 => ("shaders\\shader_templates\\transparent\\particle_alpha_blend", true),
        3 => ("shaders\\shader_templates\\transparent\\particle_additive", true),
        _ => ("shaders\\shader_templates\\transparent\\particle_additive", false),
    }
}

/// The function blob of a frame property that always picks the first
/// sprite: a constant (type 1, unranged, so the evaluator gives 0) mapped
/// onto the range `[0, 0]`; one set of one word, `0x1c` bytes.
pub fn first_sprite_frame() -> Vec<u8> {
    use tags::effects::function::{Function, FunctionType};
    let kind = FunctionType::Constant;
    Function {
        kind,
        flags: 0,
        sub_types: [0, 0],
        range: [0.0, 0.0],
        unknown_0c: [0; 8],
        payload: vec![0; kind.blob_len().expect("constant has a length") - tags::effects::function::HEADER_LEN],
    }
    .to_bytes()
}

/// Writes [`first_sprite_frame`] into a `prt3` record's `frame` function
/// when it holds no function the engine can read (empty, or not one).
pub fn sprite_frame(r: &mut Record) -> Result<()> {
    let readable = matches!(r.at("frame.function"), Some(Val::Data(b))
        if tags::effects::function::Function::parse(b).is_ok());
    if !readable {
        set(r, "frame.function", Val::Data(first_sprite_frame()))?;
    }
    Ok(())
}

/// The `prt3` root of a Halo 1 particle on `shader`: its bitmap (converted
/// tag and first image's size), its collision and death effects
/// (converted, with their groups).
pub fn particle(
    p: &H1Particle,
    shader: &ParticleShader,
    bitmap: Option<(TagId, u16, u16)>,
    collision_effect: Option<(FourCC, TagId)>,
    death_effect: Option<(FourCC, TagId)>,
) -> Result<Block> {
    particle_with_mask(p, shader, bitmap, None, p.orientation, collision_effect, death_effect, PartLook::default())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn particle_with_mask(
    p: &H1Particle,
    shader: &ParticleShader,
    bitmap: Option<(TagId, u16, u16)>,
    mask: Option<Mask<(TagId, u16, u16)>>,
    orientation: u16,
    collision_effect: Option<(FourCC, TagId)>,
    death_effect: Option<(FourCC, TagId)>,
    look: PartLook,
) -> Result<Block> {
    let d = def(b"prt3")?;
    let mut r = defs::default_record(d);
    let (first, count) = p.sequence_range();
    set(&mut r, "vertex_shader", Val::Int(orientation.into()))?;
    // H1 0x10e9f9/0x10ea10 randomize each allowed mirror axis. H2
    // performs the corresponding per-particle U/V mirroring at draw time.
    // `part` flags 0x400 and 0x800 are the two mirror axes (`0x0010e9f9`,
    // `0x0010ea10`), whatever the blend; H2's 0x20 stops the blend between
    // frames, which a random frame needs.
    let random_frame = p.flags & RANDOM_FIRST_FRAME != 0;
    let flags = 0x10
        | ((p.flags >> 9) & 6)
        | if matches!(p.blend, 6 | 7) || random_frame { 0x20 } else { 0 };
    let flags = i64::from(flags) | if look.dies_at_rest { PRT3_DIES_AT_REST } else { 0 };
    set(&mut r, "flags", Val::Int(flags))?;
    set(&mut r, "flags_2", Val::Int(0))?;
    set(&mut r, "first_sequence", Val::Int(first.into()))?;
    set(&mut r, "sequence_count", Val::Int(count.into()))?;
    set(&mut r, "shader_template", Val::tag(FourCC(*b"stem"), shader.stem))?;
    let pd = d.child("parameters").expect("prt3 parameters");
    let mut x = defs::default_record(pd);
    set(&mut x, "name", Val::text("alpha_map_texture"))?;
    set(&mut x, "bitmap", Val::tag(FourCC(*b"bitm"), bitmap.map_or(TagId::NULL, |b| b.0)))?;
    let mut parameters = vec![x];
    if let Some(m) = mask {
        let mut secondary = defs::default_record(pd);
        set(&mut secondary, "name", Val::text("secondary_map"))?;
        set(
            &mut secondary,
            "bitmap",
            Val::tag(FourCC(*b"bitm"), m.bitmap.0),
        )?;
        parameters.push(secondary);
    }
    set(&mut r, "parameters", Val::Block(parameters))?;
    // 0x2245ad..0x224caf multiplies these three particle properties by
    // emitter tint, alpha and size. Their neutral values preserve the H1 emitter.
    for (field, scalar, colour) in [
        ("color", 1.0, Some(u32::MAX)), ("alpha", 1.0, None),
        ("size", look.size[0], None), ("rotation", 0.0, None), ("frame", 0.0, None),
    ] {
        constant_property(&mut r, field, scalar, colour)?;
    }
    if let Some(fade) = look.fade {
        // The fade over the particle's life (see "Particle fade"): input 0
        // is its age over its life, through a linear key function.
        set(&mut r, "alpha.input", Val::Int(0))?;
        set(&mut r, "alpha.function", Val::Data(fade_curve(&fade)?))?;
    }
    if look.size[0] != look.size[1] {
        // The radius animation over the particle's life (see "Particle
        // size"): input 0 is the particle's age over its life
        // (`0x00248df0`), the identity mapped onto the two scales.
        set(&mut r, "size.input", Val::Int(0))?;
        set(&mut r, "size.function", Val::Data(life_ramp(look.size)))?;
    }
    // Input index zero is used by each constant (0x173ba0 builds this mask).
    let mut input_mask = 1;
    if random_frame {
        // A random first frame (`0x0010ec5d`, see "Particle frame"): the
        // frame property is the particle's own random word, input 2
        // (`0x00248df0`), 0..1 over the sequence's sprites.
        set(&mut r, "frame.input", Val::Int(2))?;
        set(&mut r, "frame.function", Val::Data(life_ramp([0.0, 1.0])))?;
        input_mask |= 1 << 2;
    }
    set(&mut r, "input_mask", Val::Int(input_mask))?;
    set(&mut r, "quad", Val::floats(&[-0.5, -0.5, 0.5, 0.5]))?;
    set(&mut r, "uv_window", Val::floats(&[0.0, 1.0, 0.0, 1.0]))?;
    for (f, e) in [("collision_effect", collision_effect), ("death_effect", death_effect)] {
        let v = match e {
            Some((g, id)) => Val::tag(g, id),
            None => Val::tag(FourCC(*b"effe"), TagId::NULL),
        };
        set(&mut r, f, v)?;
    }
    let mut pp = particle_postprocess(shader, bitmap)?;
    if let Some(m) = mask {
        m.bind_postprocess(&mut pp)?;
    }
    set(&mut r, "postprocess", Val::Block(vec![pp]))?;
    defs::to_built(d, &r, &mut |_| None).map_err(|e| Error::Invalid(e.to_string()))
}

// ------------------------------------------------------ effect particles
//
// **Effect particles as particle systems.** A Halo 1 effect event's
// particles (`+0x38`, `0xe8` each; `tests/particles_disc.rs`
// `halo1_effect_particle_survey`, V) become the event's Halo 2 particle
// systems, one emitter each, on the engine's emitter slots (E,
// docs/formats/tags/effects.md "Emitter"):
//
// - `+0x8` spawn rate: the engine creates `rate x 30 x dt` particles per
//   step, `dt` the event's step in seconds (the game tick's length,
//   `[0x510c54]+4`, cut to what is left of the event), so an event of
//   duration `d` spawns `rate x 30 x d`. Halo 1's count (`+0x6c`, `+0x6e`
//   bounds) is created at the event's start; the rate is the count over
//   `30 x d`, the event's duration floored at one tick (`1/30`, retail's
//   most common duration; an event with converted particles and a shorter
//   duration is given one tick).
// - `+0x18` lifespan: the particle's life ([`particle_life`]: `part +0x38`
//   bounds, cut to its sprite animation), see "Particle life" below.
// - `+0x28` initial speed: Halo 1's velocity bounds (`+0x84`), world units
//   per second in both (`0x00111950`); [`AXIS_SPEED`] for a particle that is
//   not screen facing and has none, see "Particle orientation" below.
// - `+0x78` shape 0, its cone (`+0x8c`, degrees) Halo 1's velocity cone
//   (`+0x8c`, radians).
// - `+0x48` size: Halo 1's radius (`+0xa0` bounds), see "Particle size"
//   below.
// - `+0x9c` translational offset and `+0xa8` relative direction: Halo 1's
//   `+0x14` offset and `+0xc` relative direction, see "Direction and
//   offset" below.
// - `+0x58` tint and `+0x68` alpha: Halo 1's tint bounds (`+0xb0`, `+0xc0`,
//   alpha then RGB) as a packed colour and a scalar.
//
// Bounds become their midpoint. The constant property encoding is built
// directly. Optional system flags and distance controls keep the defaults.
//
// **Direction and offset.** Halo 1 makes an effect particle at its
// location turned by the location's matrix, plus `+0x14` offset in that
// frame (`0x0011250e..0x001125c5`), moving along `+0x20`, the unit vector
// of the relative direction `+0xc` (yaw, pitch, radians), spread over the
// cone and turned the same way (`0x00111950`, `0x001125d2..0x0011262a`).
// Halo 2's emitter moves its frame by `+0x9c` and turns it by
// `euler(+0xa8, +0xac, 0)` (`sim_effects::particle::emitter`), whose
// forward axis is `(cos yaw cos pitch, sin yaw cos pitch, sin pitch)`.
// V: every one of Gephyrophobia's 2,102 effect particles stores that
// vector at `+0x20` for its `+0xc` angles; 532 have a direction other
// than straight ahead, 196 an offset. So both are written as they are.
//
// **Particle size.** Both games size a sprite by its longest side, in
// different units (E, Halo 1 XBE; docs/games/h1/objects/rebuild-effects.md
// "Particle size"):
//
// - Halo 1's sprite draw (`0x00059550`) takes a size in world units per
//   pixel and multiplies it by the image's width (`0x00059090`), so a
//   sprite spans its own pixels times that size. A `part` passes
//   `2 x radius x part +0xa8` (`0x0005a013..0x0005a283`: the radius times
//   the radius animation `+0x74..+0x78` over the life), `+0xa8` being one
//   over the longest side in pixels of the particle's largest sprite
//   (V: `1/98` on `flash c generic`, whose sprites are 98 by 84 pixels).
//   So the largest sprite's longest side is twice the radius. A `pctl`
//   particle passes its state's `+0x48` scale itself (`0x00110747`,
//   `0x001107f5`): world units per pixel, so a state of scale 0.02 on
//   `cloud c fire`'s 36-pixel sprites spans 0.72 world units.
// - Halo 2's sprite path (`0x00224bdf`, `particle_compute.wgsl`) spans
//   twice the size on a frame's longest side.
//
// So Halo 2's size is Halo 1's radius for a `part`, and half the scale
// times the longest sprite side in pixels ([`sprite_pixels`]) for a
// `pctl` state. Halo 2 draws every frame at that size; Halo 1 draws a
// sprite smaller than the particle's largest in proportion, and grows the
// radius over the life by `+0x74..+0x78`: neither is carried.
//
// **A particle with no sprite draws nothing.** `0x00059550` returns before
// drawing when the particle's sequence is past the bitmap's sequences, the
// sequence names no image (`+0x20` is -1) or the sprite is past its
// sprites (`0x0005959e..0x000595d9`). A plain 2D bitmap's one sequence
// has no sprites, so Halo 1 never draws a particle on one (V: `flare h
// stealth cannon`, 60 of them in the plasma grenade's `detonation start`,
// on `flares weapon lens`, a 2D bitmap of one empty sequence, sequence 3).
// Halo 2 draws a bitmap without sprites as one whole-image quad, so the
// converter leaves such particles out.
//
// **Particle life.** A `part` dies at its lifespan or when its sprite
// sequences have played, whichever is first ([`particle_life`]; E, Halo 1
// XBE):
//
// - A new particle's frame is -1 (`0x0010eca0`), or a random frame with
//   flag bit 2 (`0x0010ec5d`). Each step advances it one sprite a period
//   (`0x0010e6b0`): the period is 1 over the animation rate (`+0x80`
//   bounds, `0x0010eaba`; a rate of 0 never advances), or one sprite a
//   tick with flag bit 3 (`0x0010e6ef`). The first step takes the frame
//   from -1 to 0 at once.
// - Past a sequence's last sprite (`0x0010e688`) the particle takes its
//   next phase (`0x0010e0a0`): initial (`+0x9a` sequences from `+0x98`),
//   looping (`+0x9c`, while its age is under its lifespan), final
//   (`+0x9e`). With none left it is deleted (`0x0010e22b`).
// - The step deletes it at its lifespan unless it has final sequences
//   (`0x0010e82f`).
//
// So a particle with no looping or final sequences lives its initial
// sequence's sprites over the rate (half that plus half a sprite with a
// random first frame), at most its lifespan. V: `plasma electric bolts`
// (the plasma grenade's `detonation start`, 60 over its 2 seconds) has one
// 98 by 32 sprite at 30 a second and a lifespan of 1: Halo 1 shows each
// bolt one tick, 0.27 units at its fastest (8 a second). Written with the
// lifespan, each rose 5 units (the speed bounds' midpoint for a second).
//
// **Particle orientation.** Halo 1's sprite draw (`0x00059550`) lays the
// quad by `part +0xac` (`0x0005a33c`, `0x00059260`): 0 on the view, 1 its
// sprite's width along the particle's direction and its height across it
// facing the eye, 2 across the direction. Halo 2's `prt3 +4` classes 0 to 2
// are the same three (native-particles.md, "Orientations"), so the
// converter writes it as is. V: 879 of the particles in Gephyrophobia's
// effects are 1, among them `plasma electric bolts`, whose 98 by 32 bolt drew across
// the screen, not along its flight. Halo 1's direction is the particle's
// velocity once its speed is 0.25 a second or more (`0x0010e474`), else
// the direction it was made with; Halo 2's axis is the velocity. So an
// effect particle that is not screen facing and has no speed is made at
// [`AXIS_SPEED`], which gives it its direction (V: the assault rifle's and
// shotgun's muzzle flashes).

/// The longest side in pixels of the largest sprite Halo 1 draws for a
/// particle on a bitmap of `sequences`, `widths` its images' widths,
/// picking among `count` sequences from `first`: `None` when none of them
/// has a sprite to draw (`0x0005959e..0x000595d9`). A side is its bounds
/// times its image's width, as `0x00059090` scales both axes by the width.
pub fn sprite_pixels(
    sequences: &[h1_map::bitmap::Sequence],
    widths: &[u16],
    first: u16,
    count: u16,
) -> Option<f32> {
    let first = usize::from(first);
    let mut longest: Option<f32> = None;
    for s in sequences.iter().skip(first).take(usize::from(count.max(1))) {
        if s.first_image == -1 {
            continue;
        }
        for sprite in &s.sprites {
            let Some(&w) = usize::try_from(sprite.image).ok().and_then(|i| widths.get(i)) else {
                continue;
            };
            let [l, r, t, b] = sprite.bounds;
            let side = (r - l).abs().max((b - t).abs()) * f32::from(w);
            longest = Some(longest.map_or(side, |m| m.max(side)));
        }
    }
    longest
}

/// `part` flag bit 2: a random first frame (`0x0010ec5d`).
pub const RANDOM_FIRST_FRAME: u32 = 1 << 2;
/// `part` flag bit 3: one sprite a tick (`0x0010e6ef`).
const SPRITE_A_TICK: u32 = 1 << 3;

/// The seconds Halo 1 shows particle `p` (see "Particle life"),
/// `sprites` its bitmap's sprite count per sequence: its lifespan, cut
/// to the time its sequences take to play when it has no looping ones.
pub fn particle_life(p: &H1Particle, sprites: &[usize]) -> f32 {
    let lifespan = mid(p.lifespan);
    let rate = if p.flags & SPRITE_A_TICK != 0 { 30.0 } else { mid(p.animation_rate) };
    if rate.is_nan() || rate <= 0.0 {
        // The frame never passes the first sprite (`0x0010eae8`).
        return lifespan;
    }
    let [first, initial, looping, last] = p.sequences.map(usize::from);
    // The mean sprite count of `count` sequences from `from`.
    let mean = |from: usize, count: usize| -> f32 {
        if count == 0 {
            return 0.0;
        }
        let total: usize = (0..count)
            .map(|k| sprites.get(from + k).copied().unwrap_or(0))
            .sum();
        total as f32 / count as f32
    };
    let mut start = mean(first, initial);
    if p.flags & RANDOM_FIRST_FRAME != 0 && initial != 0 {
        // A first frame drawn from 0 to n - 1 leaves (n + 1) / 2 on average.
        start = (start + 1.0) * 0.5;
    }
    let start = start / rate;
    if last != 0 {
        // No death at the lifespan (`0x0010e82f`): the final sequence plays.
        let end = mean(first + initial + looping, last) / rate;
        let body = if looping != 0 { start.max(lifespan) } else { start };
        return body + end;
    }
    if looping != 0 { lifespan } else { start.min(lifespan) }
}

/// World units a second an effect particle that is not screen facing and
/// has no speed is made at (see "Particle orientation"): Halo 2 lays such a
/// quad along its velocity, Halo 1 along the direction it was made with. A
/// thousandth of a unit a second moves it a thirty-thousandth a tick.
pub const AXIS_SPEED: f32 = 1e-3;

/// Halo 1 effect particle size.
pub const H1_EFFECT_PARTICLE: usize = 0xe8;

/// A Halo 1 effect particle (`0xe8`), the fields converted.
#[derive(Clone, Debug, PartialEq)]
pub struct H1EffectParticle {
    /// `+0x0` create in environment: 0 any, 1 air only, 2 water only, 3
    /// space only (never; `0x001128bd`, see "Create in environment").
    pub environment: u16,
    /// `+0x4` camera mode: 0 any view, 1 first person only, 2 not first
    /// person, 3 first person where there is one (see "First-person copies
    /// of an object effect's systems").
    pub camera: u16,
    /// `+0x8` index into the effect's locations.
    pub location: i16,
    /// `+0xc` relative direction (yaw, pitch; radians) and `+0x14` offset,
    /// in the location's frame (see "Direction and offset").
    pub direction: [f32; 2],
    pub offset: [f32; 3],
    /// `+0x54` the `part`.
    pub particle: Option<H1TagId>,
    /// `+0x6c`, `+0x6e` count bounds.
    pub count: [i16; 2],
    /// `+0x84` velocity bounds (world units per second), `+0x8c` cone
    /// angle (radians).
    pub velocity: [f32; 2],
    pub velocity_cone: f32,
    /// `+0xa0` radius bounds, world units: half the longest side of the
    /// particle's largest sprite (see "Particle size").
    pub radius: [f32; 2],
    /// `+0xb0`, `+0xc0` tint bounds, (alpha, red, green, blue).
    pub tint: [[f32; 4]; 2],
}

/// A source event's duration bounds and the particles emitted over them.
pub type ParticleEvent = ([f32; 2], Vec<H1EffectParticle>);

/// Per event of a Halo 1 effect, its particles, with the event's
/// duration bounds.
pub fn effect_particles(map: &H1Map, tag: &Tag) -> Result<Vec<ParticleEvent>> {
    let b = tag_bytes(map, tag, b"effe", crate::h1::EFFE_SIZE)?;
    let mut out = Vec::new();
    let Some(ev) = h1_map::Block::read(b, 0x34) else { return Ok(out) };
    let evs = map.block(ev, crate::h1::EFFE_EVENT)?.to_vec();
    let f = |x: &[u8], o: usize| f32::from_le_bytes(x[o..o + 4].try_into().expect("4"));
    let i = |x: &[u8], o: usize| i16::from_le_bytes([x[o], x[o + 1]]);
    for e in evs.chunks_exact(crate::h1::EFFE_EVENT) {
        let mut list = Vec::new();
        if let Some(pb) = h1_map::Block::read(e, 0x38) {
            for p in map.block(pb, H1_EFFECT_PARTICLE)?.chunks_exact(H1_EFFECT_PARTICLE) {
                let argb = |o: usize| [f(p, o), f(p, o + 4), f(p, o + 8), f(p, o + 0xc)];
                list.push(H1EffectParticle {
                    environment: u16::from_le_bytes([p[0], p[1]]),
                    camera: u16::from_le_bytes([p[4], p[5]]),
                    location: i(p, 0x8),
                    direction: [f(p, 0xc), f(p, 0x10)],
                    offset: [f(p, 0x14), f(p, 0x18), f(p, 0x1c)],
                    particle: reference(map, p, 0x54),
                    count: [i(p, 0x6c), i(p, 0x6e)],
                    velocity: [f(p, 0x84), f(p, 0x88)],
                    velocity_cone: f(p, 0x8c),
                    radius: [f(p, 0xa0), f(p, 0xa4)],
                    tint: [argb(0xb0), argb(0xc0)],
                });
            }
        }
        out.push(([f(e, 0x10), f(e, 0x14)], list));
    }
    Ok(out)
}

/// The events the converter writes, with each event's particle list.
/// Keep simultaneous marker bursts together before giving the emitters
/// a tick of their own. Halo 2 runs events in sequence (0x1792b0) and a
/// repeated shot restarts a live effect at event zero (0x17b160, 0x177310).
/// On b30 the assault rifle's first-person flashes are events 2 and 3 of
/// four instantaneous events, while the rifle fires every two ticks.
pub fn effect_for_conversion(map: &H1Map, tag: &Tag) -> Result<(crate::h1::Effect, Vec<ParticleEvent>)> {
    let mut effect = crate::h1::Effect::read(map, tag)?;
    let mut particles = effect_particles(map, tag)?;
    if effect.events.len() != particles.len() {
        return Err(Error::Invalid(format!("{}: inconsistent effect event count", tag.name)));
    }
    merge_marker_bursts(&mut effect, &mut particles);
    Ok((effect, particles))
}

fn merge_marker_bursts(effect: &mut crate::h1::Effect, particles: &mut Vec<ParticleEvent>) {
    use crate::rebuild::{EffectPlace, effect_place};

    // Loop indices name the original rows. A delay, duration or chance
    // also gives a row timing of its own.
    if effect.events.len() < 2
        || effect.loop_start_event != -1
        || effect.loop_stop_event != -1
        || effect_place(&effect.locations) != EffectPlace::Object
    {
        return;
    }
    let burst = |e: &crate::h1::EffectEvent| {
        e.skip_fraction == 0.0 && e.delay_bounds == [0.0; 2] && e.duration_bounds == [0.0; 2]
    };
    let rows = std::mem::take(&mut effect.events);
    let lists = std::mem::take(particles);
    for (mut row, (duration, mut list)) in rows.into_iter().zip(lists) {
        if burst(&row)
            && let Some(prev) = effect.events.last_mut()
            && burst(prev)
        {
            prev.parts.append(&mut row.parts);
            prev.particles += row.particles;
            particles.last_mut().expect("one list per event").1.append(&mut list);
        } else {
            effect.events.push(row);
            particles.push((duration, list));
        }
    }
}

fn mid(b: [f32; 2]) -> f32 {
    (b[0] + b[1]) * 0.5
}

/// One tick, seconds.
pub const TICK: f32 = 1.0 / 30.0;

/// The rate (particles per tick, the engine's `+0x8` unit) that spawns
/// `count` over an event of `duration` seconds (floored at one tick).
pub fn spawn_rate(count: [i16; 2], duration: f32) -> f32 {
    let n = (f32::from(count[0].max(0)) + f32::from(count[1].max(count[0]).max(0))) * 0.5;
    n / (30.0 * duration.max(TICK))
}

/// Encode a constant directly in the property definition. The scalar
/// evaluator (0x246cd0) maps to its two equal endpoints. The colour
/// evaluator (0x246d80) reads packed ARGB at +4 with flag 0x10.
fn constant_property(r: &mut Record, field: &str, scalar: f32, colour: Option<u32>) -> Result<()> {
    set(r, &format!("{field}.function"), Val::Data(constant_data(scalar, colour)))
}

pub fn constant_data(scalar: f32, colour: Option<u32>) -> Vec<u8> {
    let mut data = first_sprite_frame();
    if let Some(argb) = colour {
        data[1] = 0x10;
        data[4..8].copy_from_slice(&argb.to_le_bytes());
        data[8..12].copy_from_slice(&1.0f32.to_le_bytes());
    } else {
        data[4..8].copy_from_slice(&scalar.to_le_bytes());
        data[8..12].copy_from_slice(&scalar.to_le_bytes());
    }
    data
}

/// A property function that runs from `range[0]` to `range[1]` as its
/// input runs from 0 to 1: the identity mapped onto the range, as the
/// emitter rate ramp is (`0x00246cd0`).
pub fn life_ramp(range: [f32; 2]) -> Vec<u8> {
    Function {
        kind: FunctionType::Identity,
        flags: 0,
        sub_types: [0; 2],
        range,
        unknown_0c: [0; 8],
        payload: Vec::new(),
    }
    .to_bytes()
}

/// The function blob of a fade (type 5, linear key): its first point's alpha,
/// then the three ramps to the next points, over input 0 to 1, unmapped
/// (range 0 to 1).
pub fn fade_curve(fade: &AlphaFade) -> Result<Vec<u8>> {
    use tags::effects::function::{Function, FunctionType, Key, Set};
    let at = |k: usize| fade.points[k.min(fade.len - 1)];
    let keys = [0, 1, 2].map(|k| {
        let ([t0, v0], [t1, v1]) = (at(k), at(k + 1));
        if k + 1 < fade.len && t1 > t0 {
            Key { value: v1 - v0, position: t0, inverse_span: 1.0 / (t1 - t0) }
        } else {
            Key { value: 0.0, position: 1.0, inverse_span: 1.0 }
        }
    });
    let base = Function {
        kind: FunctionType::Identity,
        flags: 0,
        sub_types: [0; 2],
        range: [0.0, 1.0],
        unknown_0c: [0; 8],
        payload: Vec::new(),
    };
    let mut f = base.with_kind(FunctionType::LinearKey).map_err(|e| Error::Invalid(e.to_string()))?;
    for i in 0..2 {
        f.write_set(i, &Set::LinearKey { base: at(0)[1], keys })
            .map_err(|e| Error::Invalid(e.to_string()))?;
    }
    Ok(f.to_bytes())
}

/// Halo 1's tint midpoint as a packed colour (alpha 0xff, the alpha is the
/// emitter's own property).
pub fn packed_tint(t: &[[f32; 4]; 2]) -> u32 {
    let c = |k: usize| (((t[0][k] + t[1][k]) * 0.5).clamp(0.0, 1.0) * 255.0).round() as u32;
    0xff00_0000 | c(1) << 16 | c(2) << 8 | c(3)
}

/// A particle system's near fade (near, ramp in, 1 / ramp in): from any
/// distance, at full strength. V: the commonest Halo 2 value (335 retail
/// systems).
pub const EMIT_FADE: [f32; 3] = [0.0, 0.0, 1.0];
/// A particle system's far fade (far, ramp out, 1 / ramp out): out to
/// 99999 world units, so never in a level. V: 53 retail systems.
pub const EMIT_LOD: [f32; 3] = [99999.0, 10.0, 0.1];

/// The `effe` particle-system record (one emitter) of a Halo 1 effect
/// particle `p` whose `part` converted to `prt3` (`particle`), in an event
/// of `duration` seconds.
pub fn particle_system(
    p: &H1EffectParticle,
    part: &H1Particle,
    particle: TagId,
    duration: f32,
) -> Result<Record> {
    particle_system_with_movement(p, part, particle, duration, None)
}

/// [`particle_system`] whose emitter names the `pmov` movement tag
/// `movement`: a Halo 1 particle's point physics
/// (`Converter::point_movement`) or a converted Halo 3 emitter's gravity
/// and drag.
pub fn particle_system_with_movement(
    p: &H1EffectParticle,
    part: &H1Particle,
    particle: TagId,
    duration: f32,
    movement: Option<TagId>,
) -> Result<Record> {
    particle_system_at_rate(
        p,
        part,
        particle,
        [spawn_rate(p.count, duration); 2],
        None,
        movement,
        H1ParticleBirth::default(),
        SizeScale::default(),
    )
}

/// A `pctl` system state's scale multiplier on its particles' size (see
/// "Particle systems' scale"): `scale` times the radius, and with
/// `with_effect` times the owning effect's primary object function too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeScale {
    pub scale: f32,
    pub with_effect: bool,
}

impl Default for SizeScale {
    fn default() -> Self {
        Self { scale: 1.0, with_effect: false }
    }
}

/// [`particle_system_with_movement`] for a `pctl` particle state: its
/// type's first system state's scale multiplier on the size (see
/// "Particle systems' scale") and its creation physics `birth` (the
/// type's `+0x54` and constants, "Particle creation physics"), which
/// `h1_runtime::h1_particle_physics` applies to each particle born.
pub fn particle_system_scaled(
    p: &H1EffectParticle,
    part: &H1Particle,
    particle: TagId,
    duration: f32,
    movement: Option<TagId>,
    size: SizeScale,
    birth: H1ParticleBirth,
) -> Result<Record> {
    particle_system_at_rate(
        p,
        part,
        particle,
        [spawn_rate(p.count, duration); 2],
        None,
        movement,
        birth,
        size,
    )
}

/// Emitter rate in particles per tick, optionally multiplied by the
/// owning effect's primary object function.
#[allow(clippy::too_many_arguments)]
fn particle_system_at_rate(
    p: &H1EffectParticle,
    part: &H1Particle,
    particle: TagId,
    rate: [f32; 2],
    scale_rate: Option<bool>,
    movement: Option<TagId>,
    birth: H1ParticleBirth,
    size: SizeScale,
) -> Result<Record> {
    let sd = def(b"effe")?.child("events.particle_systems").expect("effe particle systems");
    let ed = sd.child("emitters").expect("emitters");
    let mut s = defs::default_record(sd);
    set(&mut s, "particle", Val::tag(FourCC(*b"prt3"), particle))?;
    set(&mut s, "location", Val::Int(p.location.into()))?;
    // Created only where Halo 1 creates it: the same four modes
    // (`0x001128bd`; `0x00178c80`, see "Create in environment").
    set(&mut s, "environment", Val::Int(p.environment.into()))?;
    // E 0x00248970 emits nothing unless the observer's distance is past
    // `fade`'s near end and short of `lod`'s far end; Halo 1 draws a
    // particle at any distance.
    set(&mut s, "fade", Val::floats(&EMIT_FADE))?;
    set(&mut s, "lod", Val::floats(&EMIT_LOD))?;
    if scale_rate.is_some() {
        // 0x00247beb uses a zero word for world-space particles. The
        // object velocity is added in that branch (0x00247da9).
        set(&mut s, "coordinate_system", Val::Enum(0))?;
    }
    let mut e = defs::default_record(ed);
    set(
        &mut e,
        "movement",
        Val::tag(FourCC(*b"pmov"), movement.unwrap_or(TagId::NULL)),
    )?;
    set(&mut e, "emission_shape", Val::Int(0))?;
    set(&mut e, "translational_offset", Val::floats(&p.offset))?;
    set(&mut e, "relative_direction", Val::floats(&p.direction))?;
    let alpha = mid([p.tint[0][0], p.tint[1][0]]);
    let mut speed = mid(p.velocity);
    if part.orientation != 0 && speed == 0.0 {
        // Its quad lies along its velocity (see "Particle orientation").
        speed = AXIS_SPEED;
    }
    let props: [(&str, f32, Option<u32>); 9] = [
        ("spawn_rate", rate[0], None),
        ("lifespan", mid(part.lifespan), None),
        ("initial_speed", speed, None),
        ("spin_rate", 0.0, None),
        ("particle_size", mid(p.radius) * size.scale, None),
        ("particle_tint", 0.0, Some(packed_tint(&p.tint))),
        ("particle_alpha", alpha, None),
        ("shape_input", 0.0, None),
        ("velocity_input", p.velocity_cone.to_degrees(), None),
    ];
    for (f, v, c) in props {
        let mut property = defs::default_record(ed.child(f).expect("emitter property"));
        set(&mut property, "function", Val::Data(constant_data(v, c)))?;
        if f == "spawn_rate"
            && let Some(scale) = scale_rate
        {
            set(
                &mut property,
                "output_modifier",
                Val::Int(if scale { 2 } else { 0 }),
            )?;
            // E 0x00248eac reads effect +0x6c (selector 9); 0x001795e3
            // updates that scalar from the attachment's primary function.
            set(
                &mut property,
                "modifier_input",
                Val::Int(if scale { 9 } else { -1 }),
            )?;
            if rate[0] != rate[1] {
                // Selector 4 reads the system's normalised event time
                // (0x00248e65, assigned at 0x001752f6).
                let ramp = Function {
                    kind: FunctionType::Identity,
                    flags: 0,
                    sub_types: [0; 2],
                    range: rate,
                    unknown_0c: [0; 8],
                    payload: Vec::new(),
                };
                set(&mut property, "input", Val::Int(4))?;
                set(&mut property, "function", Val::Data(ramp.to_bytes()))?;
            }
        }
        if f == "particle_size" && size.with_effect {
            // Halo 1 multiplies the state's scale by the attachment's
            // output with type flag 0x2000 (`0x0010fc3d`); selector 9 as
            // the rate's.
            set(&mut property, "output_modifier", Val::Int(2))?;
            set(&mut property, "modifier_input", Val::Int(9))?;
        }
        if f == "initial_speed"
            && let Some(words) = birth.words()
        {
            let mut constant = Function {
                kind: FunctionType::Constant,
                flags: 0,
                sub_types: [0; 2],
                range: [0.0; 2],
                unknown_0c: [0; 8],
                payload: vec![0; 8],
            }
            .to_bytes();
            for (bytes, word) in constant[12..].chunks_exact_mut(4).zip(words) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
            set(&mut property, "output_modifier", Val::Int(0))?;
            set(&mut property, "modifier_input", Val::Int(-1))?;
            set(&mut property, "function", Val::Data(constant))?;
        }
        set(&mut e, f, Val::Struct(property))?;
    }
    set(&mut s, "emitters", Val::Block(vec![e]))?;
    Ok(s)
}

// ----------------------------------------------------- particle systems
//
// **Halo 1 particle systems (`pctl`).** V over all 28 distinct tags
// (`tests/particles_disc.rs` `halo1_pctl_structure_survey`): a `0x68`
// root (`+0x38` point physics, `+0x48` update physics, `+0x50` a block of
// 4-byte constants, `+0x5c` particle types of `0x80`). A type: `+0x0`
// name, `+0x24` initial particle count (u16), `+0x2c` radius, `+0x54`
// creation physics (0, 1 or 2) with `+0x5c` its 4-byte constants, `+0x68`
// system states (`0xc0`) and `+0x74` particle states (`0x178`). A
// particle state: `+0x0` name, `+0x20` duration bounds, `+0x28`
// transition time bounds, `+0x30` bitmap, `+0x40` sequence index (i16),
// `+0x48` scale bounds (world units per pixel, not a radius; see
// "Particle size"), `+0x58` rotation rate bounds, `+0x60` and
// `+0x70` colour bounds (alpha, red, green, blue), `+0x84` point
// physics, and from `+0xdc` the shader words `part` has from `+0xd4`
// (`+0xe2` the framebuffer blend function, `part`'s `+0xda`: fire states
// 3, smoke states 0, as on `part`).
//
// A particle moves through its type's particle states in order; Halo 2's
// particle has one look. So each particle state that lasts (its duration
// and transition not both zero) and draws a sprite becomes its own
// particle system, its `prt3` built from the state as a `part` ([`H1Particle`]), all created
// with the effect part: the type's initial count each, the end of the
// state's window in the state sequence as lifespan and the window as its
// alpha ([`state_windows`]; rebuild-effects.md, "Particle state
// sequence"), its size (half its scale times
// its longest sprite side) and colour, and the type's creation physics
// (`+0x54`, its constants `+0x5c`; [`H1ParticleBirth`]), which scatters
// the burst (docs/games/h1/objects/rebuild-effects.md, "Particle creation
// physics"), and a random first sprite. The scale and colour lerp across a
// transition, the system states' emission after the burst, the rotational
// draw and the rotation rate are not carried. For object attachments we also use the system
// states’ emission rates and timing ([`attached_particle_effect`]).

/// Halo 1 `pctl` sizes.
pub const H1_PCTL_SIZE: usize = 0x68;
pub const H1_PCTL_TYPE: usize = 0x80;
pub const H1_PCTL_PARTICLE_STATE: usize = 0x178;
const H1_PCTL_SYSTEM_STATE: usize = 0xc0;
// E (Halo 1) 0x0010fc27 scales the emission rate by the attachment output.
const H1_SCALE_RATE: u32 = 0x1000;
// E (Halo 1) 0x0010fc38: the system state's scale multiplier times the
// attachment output.
const H1_SCALE_SIZE: u32 = 0x2000;
// E (Halo 1) 0x0010edbf: on the last state, stop, wrap or reverse.
const H1_LOOP_STATES: u32 = 1;
const H1_REVERSE_AT_END: u32 = 2;
/// Type flag `0x4`, the particle states loop (D: Guerilla's field order);
/// such a type keeps each state drawn at once ([`state_windows`]).
const H1_LOOP_PARTICLE_STATES: u32 = 4;

/// One particle state of a Halo 1 particle system type.
#[derive(Clone, Debug, PartialEq)]
pub struct H1ParticleState {
    pub name: String,
    pub duration: [f32; 2],
    pub transition: [f32; 2],
    pub bitmap: Option<H1TagId>,
    pub sequence: i16,
    /// `+0x48` scale bounds, world units per pixel (`0x00110747`): not a
    /// radius (see "Particle size").
    pub scale: [f32; 2],
    /// The longest side in pixels of the largest sprite of the state's
    /// sequence ([`sprite_pixels`]); `None` when it has none, so Halo 1
    /// draws the state not at all. Read only for a state that
    /// [`lasts`](Self::lasts).
    pub sprite_pixels: Option<f32>,
    pub colour: [[f32; 4]; 2],
    pub blend: u16,
    pub physics: Option<H1TagId>,
    pub collision_radius_scale: f32,
    /// When the state shows over its particle's life ([`state_windows`],
    /// "Particle state sequence"); `None` draws it at once, for its
    /// duration plus transition.
    pub window: Option<StateWindow>,
}

/// When a `pctl` particle state shows, seconds from the particle's birth
/// (see "Particle state sequence"): its alpha ramps 0 to 1 over `fade_in`
/// and 1 to 0 over `fade_out`, and the particle ends at `fade_out[1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateWindow {
    pub fade_in: [f32; 2],
    pub fade_out: [f32; 2],
}

/// Each state's window in a Halo 1 particle's state sequence, by the mids of
/// the bounds. A particle starts in the first state, holds each state for
/// its duration, then crossfades into the next over the state's transition:
/// the old state drawn at weight `f`, the new at `1 - f` (`0x00110a27`,
/// `0x00110ba9`). So a state fades in over the previous state's transition,
/// holds for its duration and fades out over its own; the last fades into
/// nothing (the disc's last state is a `death` that draws no sprite).
pub fn state_windows(states: &[H1ParticleState]) -> Vec<StateWindow> {
    let mut start = 0.0f32;
    let mut previous = 0.0f32;
    states
        .iter()
        .map(|s| {
            let (hold, out) = (mid(s.duration).max(0.0), mid(s.transition).max(0.0));
            let w = StateWindow {
                fade_in: [(start - previous).max(0.0), start],
                fade_out: [start + hold, start + hold + out],
            };
            start += hold + out;
            previous = out;
            w
        })
        .collect()
}

impl StateWindow {
    /// The alpha over the particle's life ([`fade_curve`] points; before
    /// the first point it is the first's alpha). `None` when the state
    /// draws at full alpha all its life.
    pub fn fade(&self) -> Option<AlphaFade> {
        let end = self.fade_out[1];
        if !(end > 0.0) {
            return None;
        }
        let [a, b] = self.fade_in;
        let mut points = [[1.0, 0.0]; 4];
        let mut len = 0;
        let mut push = |t: f32, v: f32| {
            let t = (t / end).clamp(0.0, 1.0);
            if len > 0 && points[len - 1][0] >= t {
                points[len - 1][1] = v;
            } else {
                points[len] = [t, v];
                len += 1;
            }
        };
        if b > a {
            push(a, 0.0);
        }
        push(b, 1.0);
        push(self.fade_out[0], 1.0);
        push(end, 0.0);
        Some(AlphaFade { points, len })
    }
}

/// Initial velocity and scatter of particles born in a system state.
/// E (Halo 1) creation dispatch at 0x0010f8c9; the emitter state supplies
/// its kind at +0xb0. The initial burst instead uses the type's +0x54.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct H1ParticleBirth {
    pub kind: u16,
    pub constants: [f32; 3],
}

impl H1ParticleBirth {
    fn words(self) -> Option<[u32; 4]> {
        let kind = match self.kind {
            1 => RADIAL_BIRTH,
            2 => DIRECTIONAL_BIRTH,
            // Kind 0 inherits object velocity natively (0x00247da9).
            _ => return None,
        };
        let [a, b, c] = self.constants.map(f32::to_bits);
        Some([kind, a, b, c])
    }
}

/// The emission phase of a Halo 1 particle system type.
#[derive(Clone, Debug, PartialEq)]
pub struct H1EmitterState {
    /// `+0x34` scale multiplier on the particles' size (`0x001107f5`:
    /// the particle's scale times it, lerped across a transition at
    /// `0x0010fbb4`; see "Particle systems' scale").
    pub scale: f32,
    pub duration: [f32; 2],
    pub transition: [f32; 2],
    pub particles_per_second: f32,
    pub minimum_population: f32,
    pub birth: H1ParticleBirth,
}

/// A Halo 1 particle system type, with separate emitter and particle states.
#[derive(Clone, Debug, PartialEq)]
pub struct H1ParticleType {
    pub name: String,
    pub flags: u32,
    pub initial_count: u16,
    pub initial_birth: H1ParticleBirth,
    pub particle_radius: f32,
    pub default_physics: Option<H1TagId>,
    pub emitter_states: Vec<H1EmitterState>,
    pub states: Vec<H1ParticleState>,
}

fn name32(b: &[u8]) -> String {
    let end = b.iter().take(32).position(|c| *c == 0).unwrap_or(32.min(b.len()));
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// [`sprite_pixels`] of a `pctl` particle state's one sequence on its
/// bitmap; `None` with no bitmap.
fn state_sprite_pixels(map: &H1Map, bitmap: Option<H1TagId>, sequence: u16) -> Result<Option<f32>> {
    let Some(id) = bitmap else { return Ok(None) };
    let bm = h1_map::bitmap::Bitmap::read(map, map.tag(id)?)?;
    let widths: Vec<u16> = bm.images.iter().map(|i| i.width).collect();
    Ok(sprite_pixels(&bm.sequences, &widths, sequence, 1))
}

/// The particle types of a Halo 1 `pctl`.
pub fn particle_system_types(map: &H1Map, tag: &Tag) -> Result<Vec<H1ParticleType>> {
    let b = tag_bytes(map, tag, b"pctl", H1_PCTL_SIZE)?;
    let f = |x: &[u8], o: usize| f32::from_le_bytes(x[o..o + 4].try_into().expect("4"));
    let h = |x: &[u8], o: usize| u16::from_le_bytes([x[o], x[o + 1]]);
    let birth =
        |bytes: &[u8], kind_at, constants_at, fallback: [f32; 3]| -> Result<H1ParticleBirth> {
            let mut constants = fallback;
            if let Some(block) = h1_map::Block::read(bytes, constants_at) {
                for (c, x) in constants
                    .iter_mut()
                    .zip(map.block(block, 4)?.chunks_exact(4))
                {
                    *c = f(x, 0);
                }
            }
            Ok(H1ParticleBirth {
                kind: h(bytes, kind_at),
                constants,
            })
        };
    let mut out = Vec::new();
    let Some(tb) = h1_map::Block::read(b, 0x5c) else {
        return Ok(out);
    };
    for t in map.block(tb, H1_PCTL_TYPE)?.chunks_exact(H1_PCTL_TYPE) {
        let initial_birth = birth(t, 0x54, 0x5c, [0.0; 3])?;
        let mut emitter_states = Vec::new();
        if let Some(sb) = h1_map::Block::read(t, 0x68) {
            for s in map
                .block(sb, H1_PCTL_SYSTEM_STATE)?
                .chunks_exact(H1_PCTL_SYSTEM_STATE)
            {
                emitter_states.push(H1EmitterState {
                    scale: f(s, 0x34),
                    duration: [f(s, 0x20), f(s, 0x24)],
                    transition: [f(s, 0x28), f(s, 0x2c)],
                    // E (Halo 1) 0x0010f6a5 uses this rate times the timestep.
                    particles_per_second: f(s, 0x58),
                    minimum_population: f(s, 0x54),
                    birth: birth(s, 0xb0, 0xb4, initial_birth.constants)?,
                });
            }
        }
        let mut states = Vec::new();
        if let Some(sb) = h1_map::Block::read(t, 0x74) {
            for s in map.block(sb, H1_PCTL_PARTICLE_STATE)?.chunks_exact(H1_PCTL_PARTICLE_STATE) {
                let argb = |o: usize| [f(s, o), f(s, o + 4), f(s, o + 8), f(s, o + 0xc)];
                states.push(H1ParticleState {
                    name: name32(s),
                    duration: [f(s, 0x20), f(s, 0x24)],
                    transition: [f(s, 0x28), f(s, 0x2c)],
                    bitmap: reference(map, s, 0x30),
                    sequence: h(s, 0x40) as i16,
                    scale: [f(s, 0x48), f(s, 0x4c)],
                    // Read for the states that last, the ones converted.
                    sprite_pixels: if f(s, 0x24) > 0.0 || f(s, 0x2c) > 0.0 {
                        state_sprite_pixels(map, reference(map, s, 0x30), h(s, 0x40))?
                    } else {
                        None
                    },
                    colour: [argb(0x60), argb(0x70)],
                    blend: h(s, 0xe2),
                    physics: reference(map, s, 0x84),
                    collision_radius_scale: f(s, 0x80),
                    window: None,
                });
            }
        }
        let flags = u32::from_le_bytes(t[0x20..0x24].try_into().expect("4"));
        if flags & H1_LOOP_PARTICLE_STATES == 0 {
            let windows = state_windows(&states);
            for (st, w) in states.iter_mut().zip(windows) {
                st.window = Some(w);
            }
        }
        out.push(H1ParticleType {
            name: name32(t),
            flags,
            initial_count: h(t, 0x24),
            initial_birth,
            particle_radius: f(t, 0x2c),
            default_physics: reference(map, b, 0x38),
            emitter_states,
            states,
        });
    }
    Ok(out)
}

impl H1ParticleType {
    /// The size scale of particles made at the system's start: its first
    /// system state's multiplier (1 with none), times the effect's
    /// output with flag `0x2000` (see "Particle systems' scale").
    pub fn size_scale(&self) -> SizeScale {
        self.size_scale_of(self.emitter_states.first().map_or(1.0, |s| s.scale))
    }

    fn size_scale_of(&self, scale: f32) -> SizeScale {
        SizeScale { scale, with_effect: self.flags & H1_SCALE_SIZE != 0 }
    }
}

impl H1ParticleState {
    /// Lasts some time: its duration or transition bounds not all zero.
    pub fn lasts(&self) -> bool {
        self.duration[1] > 0.0 || self.transition[1] > 0.0
    }

    /// Draws a sprite: its sequence has one (see "A particle with no
    /// sprite draws nothing").
    pub fn draws(&self) -> bool {
        self.sprite_pixels.is_some()
    }

    /// The state's size as a Halo 1 radius, world units: half its scale
    /// times its longest sprite side (see "Particle size"); zero when it
    /// draws nothing.
    pub fn radius(&self) -> [f32; 2] {
        let px = self.sprite_pixels.unwrap_or(0.0);
        self.scale.map(|s| s * px * 0.5)
    }

    /// The state as a `part`: its bitmap, sequence and blend function, its
    /// duration plus transition as lifespan, and a random first sprite
    /// (see "Particle creation physics": Halo 1 makes a `pctl` particle at
    /// frame -1, `0x0010f850`, and its first draw picks a random sprite,
    /// `0x001108d4..0x00110910`).
    pub fn as_particle(&self) -> H1Particle {
        H1Particle {
            flags: RANDOM_FIRST_FRAME,
            bitmap: self.bitmap,
            collision_effect: None,
            death_effect: None,
            sequences: [self.sequence.max(0) as u16, 1, 0, 0],
            blend: self.blend,
            lifespan: match self.window {
                Some(w) => [w.fade_out[1]; 2],
                None => [self.duration[0] + self.transition[0], self.duration[1] + self.transition[1]],
            },
            // A state's life is its duration, not a sprite animation. Every
            // disc type is rotational (type `+0x28` 1), drawn by `0x00059a20`
            // (`0x00110a19`), which has no orientation.
            animation_rate: [0.0; 2],
            orientation: 0,
        }
    }

    /// The state as an effect particle of `count` at `location`, still.
    pub fn as_effect_particle(&self, count: u16, location: i16) -> H1EffectParticle {
        let n = count.min(i16::MAX as u16) as i16;
        H1EffectParticle {
            camera: 0,
            environment: 0,
            location,
            direction: [0.0; 2],
            offset: [0.0; 3],
            particle: None,
            count: [n, n],
            velocity: [0.0, 0.0],
            velocity_cone: 0.0,
            radius: self.radius(),
            tint: self.colour,
        }
    }
}

/// A native effect for one attached particle type. Each type has its own
/// clock. An initial burst plays once. Later events follow the emission states,
/// including pauses and the source loop mode.
pub(crate) fn attached_particle_effect(
    ty: &H1ParticleType,
    states: &[AttachmentParticle],
    marker: &str,
) -> Result<Option<Block>> {
    if states.is_empty() {
        return Ok(None);
    }
    let d = def(b"effe")?;
    let mut r = defs::default_record(d);
    let mut location = defs::default_record(d.child("locations").expect("effe locations"));
    // On an object: Halo 1's empty marker is the origin, Halo 2's `root`
    // (an empty Halo 2 location plays nothing; `rebuild::effect_location`).
    let marker = crate::rebuild::effect_location(marker, crate::rebuild::EffectPlace::Object);
    set(&mut location, "marker", Val::text(marker))?;
    set(&mut r, "locations", Val::Block(vec![location]))?;
    let ev_def = d.child("events").expect("effe events");
    let event = |bounds: [f32; 2],
                 rate: [f32; 2],
                 scale: bool,
                 minimum: [f32; 2],
                 birth: H1ParticleBirth,
                 size: SizeScale|
     -> Result<Record> {
        let mut ev = defs::default_record(ev_def);
        set(
            &mut ev,
            "duration_bounds",
            Val::floats(&bounds.map(|v| v.max(TICK))),
        )?;
        set(
            &mut ev,
            "attachment_population",
            Val::Int(population_word(minimum, ty.flags & 0x800 != 0).into()),
        )?;
        let mut systems = Vec::new();
        if rate[0] > 0.0 || rate[1] > 0.0 {
            for p in states {
                systems.push(particle_system_at_rate(
                    &p.source.as_effect_particle(0, 0),
                    &p.source.as_particle(),
                    p.tag,
                    rate,
                    Some(scale),
                    p.movement,
                    birth,
                    size,
                )?);
            }
        }
        set(&mut ev, "particle_systems", Val::Block(systems))?;
        Ok(ev)
    };
    let mut events = Vec::new();
    if ty.initial_count != 0 {
        events.push(event(
            [TICK; 2],
            [f32::from(ty.initial_count); 2],
            false,
            [0.0; 2],
            ty.initial_birth,
            ty.size_scale(),
        )?);
    }
    let first_phase = events.len();
    let phases = &ty.emitter_states;
    let loops = ty.flags & H1_LOOP_STATES != 0;
    if phases.iter().any(|s| s.particles_per_second > 0.0) {
        let scale = ty.flags & H1_SCALE_RATE != 0;
        let mut order: Vec<_> = (0..phases.len()).collect();
        if loops && ty.flags & H1_REVERSE_AT_END != 0 {
            order.extend((0..phases.len()).rev());
        }
        for (i, &index) in order.iter().enumerate() {
            let s = &phases[index];
            let rate = s.particles_per_second.max(0.0) * TICK;
            let next = order.get(i + 1).or_else(|| loops.then(|| &order[0]));
            if s.duration[1] > 0.0 || s.transition[1] <= 0.0 || next.is_none() {
                events.push(event(
                    s.duration,
                    [rate; 2],
                    scale,
                    [s.minimum_population; 2],
                    s.birth,
                    ty.size_scale_of(s.scale),
                )?);
            }
            if let Some(&next) = next
                && s.transition[1] > 0.0
            {
                let next = &phases[next];
                let next_rate = next.particles_per_second.max(0.0) * TICK;
                events.push(event(
                    s.transition,
                    [rate, next_rate],
                    scale,
                    [s.minimum_population, next.minimum_population],
                    s.birth,
                    // Halo 1 lerps the scale across the transition
                    // (`0x0010fbb4`); one value for the event (D).
                    ty.size_scale_of(mid([s.scale, next.scale])),
                )?);
            }
        }
    }
    let loop_start = if loops && events.len() > first_phase {
        first_phase as i64
    } else {
        -1
    };
    if events.is_empty() {
        return Ok(None);
    }
    // The stock effect root ends with two words at +0x28 (MCC's always-
    // and never-play distances). Mark the tag there so event population
    // words never affect retail effects: the first word's bits are
    // POPULATION_CLOCK, the second 0.
    set(&mut r, "always_play_distance", Val::Float(f32::from_bits(POPULATION_CLOCK)))?;
    set(&mut r, "never_play_distance", Val::Float(0.0))?;
    set(&mut r, "loop_start_event", Val::Int(loop_start))?;
    set(&mut r, "events", Val::Block(events))?;
    defs::to_built(d, &r, &mut |_| None)
        .map(Some)
        .map_err(|e| Error::Invalid(e.to_string()))
}

pub(crate) struct AttachmentParticle {
    pub tag: TagId,
    pub source: H1ParticleState,
    pub movement: Option<TagId>,
}

#[cfg(test)]
mod attachment_tests {
    use super::*;

    fn block_of<'r>(r: &'r Record, path: &str) -> &'r [Record] {
        match r.at(path) {
            Some(Val::Block(b)) => b,
            _ => &[],
        }
    }

    #[test]
    fn contrail_point_physics_preserves_authored_coefficients() {
        let mut source = vec![0xaa; 0x40];
        source[..4].copy_from_slice(&5u32.to_le_bytes());
        for (i, at) in [4usize, 8, 12, 0x20, 0x24, 0x28, 0x2c, 0x30]
            .into_iter()
            .enumerate()
        {
            source[at..at + 4].copy_from_slice(&(i as f32 * 0.25 - 0.5).to_le_bytes());
        }
        let root = super::point_physics(&source).unwrap();
        assert_eq!(root.bytes.len(), 0x40);
        assert_eq!(root.bytes[..0x10], source[..0x10]);
        assert_eq!(root.bytes[0x20..0x34], source[0x20..0x34]);
        assert_eq!(root.bytes[0x10..0x20], [0; 0x10]);
        assert!(super::point_physics(&source[..0x30]).is_err());
    }

    #[test]
    fn attached_particle_effect_uses_burst_and_emitter_states() {
        let d = def(b"effe").unwrap();
        let state = H1ParticleState {
            name: "smoke".into(),
            duration: [0.5, 0.75],
            transition: [0.25, 0.5],
            bitmap: None,
            sequence: 0,
            scale: [1.0, 2.0],
            sprite_pixels: Some(2.0),
            colour: [[1.0; 4]; 2],
            blend: 0,
            physics: None,
            collision_radius_scale: 1.0,
            window: None,
        };
        let tag = TagId(0xe100_0007);
        let mut ty = H1ParticleType {
            name: "test".into(),
            flags: H1_LOOP_STATES | H1_SCALE_RATE,
            initial_count: 3,
            initial_birth: H1ParticleBirth::default(),
            particle_radius: 1.0,
            default_physics: None,
            emitter_states: vec![
                H1EmitterState {
                    scale: 1.0,
                    duration: [1.0, 2.0],
                    transition: [0.25, 0.5],
                    particles_per_second: 30.0,
                    minimum_population: 10.0,
                    birth: H1ParticleBirth::default(),
                },
                H1EmitterState {
                    scale: 1.0,
                    duration: [2.0, 3.0],
                    transition: [0.0; 2],
                    particles_per_second: 0.0,
                    minimum_population: 2.0,
                    birth: H1ParticleBirth::default(),
                },
            ],
            states: vec![],
        };
        let states = [AttachmentParticle {
            tag,
            source: state,
            movement: None,
        }];
        let root = attached_particle_effect(&ty, &states, "burn")
            .unwrap()
            .unwrap();
        let effect = defs::from_built(d, &root).unwrap();
        assert_eq!(effect.at("loop_start_event"), Some(&Val::Int(1)));
        assert_eq!(effect.at("locations[0].marker"), Some(&Val::text("burn")));
        let events = block_of(&effect, "events");
        assert_eq!(events.len(), 4);
        assert_eq!(
            events[2].at("attachment_population"),
            Some(&Val::Int(population_word([10.0, 2.0], false).into()))
        );
        for (ev, bounds, rate, modifier) in [
            (&events[0], [TICK; 2], [3.0; 2], -1),
            (&events[1], [1.0, 2.0], [1.0; 2], 9),
            (&events[2], [0.25, 0.5], [1.0, 0.0], 9),
        ] {
            assert_eq!(ev.at("duration_bounds"), Some(&Val::floats(&bounds)));
            assert_eq!(ev.at("particle_systems[0].location"), Some(&Val::Int(0)));
            assert_eq!(ev.at("particle_systems[0].fade"), Some(&Val::floats(&EMIT_FADE)));
            assert_eq!(ev.at("particle_systems[0].lod"), Some(&Val::floats(&EMIT_LOD)));
            assert!(matches!(ev.at("particle_systems[0].particle"),
                Some(Val::Ref { target: defs::Target::Id(id), .. }) if *id == tag
            ));
            let property = "particle_systems[0].emitters[0].spawn_rate";
            assert_eq!(
                ev.at(&format!("{property}.modifier_input")),
                Some(&Val::Int(modifier))
            );
            let Some(Val::Data(curve)) = ev.at(&format!("{property}.function")) else {
                panic!("missing rate curve")
            };
            let curve = Function::parse(curve).unwrap();
            assert_eq!(curve.range, rate);
            if rate[0] != rate[1] {
                assert_eq!(ev.at(&format!("{property}.input")), Some(&Val::Int(4)));
                assert_eq!(curve.evaluate(0.5, 0.0), 0.5);
            }
        }
        assert_eq!(
            events[3].at("duration_bounds"),
            Some(&Val::floats(&[2.0, 3.0]))
        );
        assert!(block_of(&events[3], "particle_systems").is_empty());

        ty.flags = 0;
        let root = attached_particle_effect(&ty, &states, "burn")
            .unwrap()
            .unwrap();
        let finite = defs::from_built(d, &root).unwrap();
        assert_eq!(finite.at("loop_start_event"), Some(&Val::Int(-1)));

        ty.initial_count = 0;
        ty.emitter_states.clear();
        assert!(
            attached_particle_effect(&ty, &states, "burn")
                .unwrap()
                .is_none()
        );
    }
}

/// Particle sizes against Halo 1's draw, with the numbers of the tags the
/// plasma grenade and the Ghost's gun use (Gephyrophobia; the effect and
/// `pctl` words the same on the disc's Blood Gulch; see "Particle size").
#[cfg(test)]
mod size_tests {
    use super::*;
    use h1_map::bitmap::{Sequence, Sprite};

    fn sequence(first_image: i16, sprites: &[[f32; 4]]) -> Sequence {
        Sequence {
            name: String::new(),
            first_image,
            image_count: 1,
            sprites: sprites
                .iter()
                .map(|&bounds| Sprite { image: 0, bounds, registration: [0.0; 2] })
                .collect(),
        }
    }

    fn emitter_size(r: &Record) -> f32 {
        let Some(Val::Data(b)) = r.at("emitters[0].particle_size.function") else {
            panic!("no size")
        };
        f32::from_le_bytes(b[4..8].try_into().unwrap())
    }

    /// `flash c generic muzzle`: 256 by 256, its first sprite 98 by 84
    /// pixels (`part +0xa8` of `flash c generic` is 1/98).
    #[test]
    fn the_longest_side_of_the_largest_sprite_in_pixels() {
        let flash = [sequence(0, &[[0.0, 98.0 / 256.0, 84.0 / 256.0, 168.0 / 256.0]])];
        assert_eq!(sprite_pixels(&flash, &[256], 0, 1), Some(98.0));
        // `cloud c fire`: 36-pixel sprites on 256-pixel sheets.
        let cloud = [sequence(0, &[[0.703125, 0.84375, 0.84375, 0.984375], [0.0, 0.140625, 0.0, 0.140625]])];
        assert_eq!(sprite_pixels(&cloud, &[256], 0, 1), Some(36.0));
        // The largest among the sequences picked, none past them.
        let two = [sequence(0, &[[0.0, 0.25, 0.0, 0.25]]), sequence(0, &[[0.0, 0.5, 0.0, 0.5]])];
        assert_eq!(sprite_pixels(&two, &[64], 0, 1), Some(16.0));
        assert_eq!(sprite_pixels(&two, &[64], 0, 2), Some(32.0));
    }

    /// `flares weapon lens` is a 2D bitmap: one sequence, no sprites. The
    /// plasma grenade's `detonation start` makes 60 `flare h stealth
    /// cannon` (radius 0.8 to 1.25) on it at sequence 3, which Halo 1
    /// never draws.
    #[test]
    fn a_bitmap_without_sprites_draws_nothing() {
        let lens = [sequence(0, &[])];
        assert_eq!(sprite_pixels(&lens, &[64], 3, 1), None);
        assert_eq!(sprite_pixels(&lens, &[64], 0, 1), None);
        // A sequence that names no image.
        let none = [sequence(-1, &[[0.0, 1.0, 0.0, 1.0]])];
        assert_eq!(sprite_pixels(&none, &[64], 0, 1), None);
        // A sequence index past the sequences (a state's -1 read as u16).
        let one = [sequence(0, &[[0.0, 1.0, 0.0, 1.0]])];
        assert_eq!(sprite_pixels(&one, &[64], u16::MAX, 1), None);
    }

    /// The Ghost's `ghost gun fire beam`: `flash c generic`, radius 0.12
    /// to 0.15. Halo 1 draws its 98-pixel sprite at `2 x 0.135 / 98` world
    /// units a pixel, 0.27 across; Halo 2 spans twice the size, so the
    /// size is the radius, 0.135 (it was twice that, 0.54 across).
    #[test]
    fn an_effect_particle_s_size_is_its_radius() {
        let p = H1EffectParticle {
            camera: 0,
            environment: 0,
            location: 0,
            direction: [0.0; 2],
            offset: [0.0; 3],
            particle: None,
            count: [1, 1],
            velocity: [0.0; 2],
            velocity_cone: 0.0,
            radius: [0.12, 0.15],
            tint: [[1.0; 4]; 2],
        };
        let part = H1Particle {
            flags: 0x208,
            bitmap: None,
            collision_effect: None,
            death_effect: None,
            sequences: [0, 1, 0, 0],
            blend: 3,
            lifespan: [0.3, 0.3],
            animation_rate: [30.0, 30.0],
            orientation: 0,
        };
        let s = particle_system(&p, &part, TagId(0xe100_0001), 0.0).unwrap();
        assert!((emitter_size(&s) - 0.135).abs() < 1e-6, "{}", emitter_size(&s));
    }

    /// The plasma grenade's `explosion` pctl, type `c fire`, state
    /// `fuelrod burst`: scale 0.015 to 0.025 world units a pixel on `cloud
    /// c fire`'s 36-pixel sprites, 0.54 to 0.9 across in Halo 1. As a
    /// radius 0.27 to 0.45, so the size is 0.36 (it was 0.04: the scale
    /// read as a radius and doubled).
    #[test]
    fn a_pctl_state_s_size_is_its_scale_times_its_sprite() {
        let st = H1ParticleState {
            name: "fuelrod burst".into(),
            duration: [0.0; 2],
            transition: [0.4, 0.5],
            bitmap: None,
            sequence: 0,
            scale: [0.015, 0.025],
            sprite_pixels: Some(36.0),
            colour: [[1.0; 4]; 2],
            blend: 3,
            physics: None,
            collision_radius_scale: 1.0,
            window: None,
        };
        assert!(st.lasts() && st.draws());
        let r = st.radius();
        assert!((r[0] - 0.27).abs() < 1e-6 && (r[1] - 0.45).abs() < 1e-6, "{r:?}");
        let s = particle_system(&st.as_effect_particle(10, 0), &st.as_particle(), TagId(0xe100_0002), 0.0)
            .unwrap();
        assert!((emitter_size(&s) - 0.36).abs() < 1e-6, "{}", emitter_size(&s));
        let none = H1ParticleState { sprite_pixels: None, ..st };
        assert!(!none.draws());
        assert_eq!(none.radius(), [0.0; 2]);
    }
}

/// Particle life, orientation, direction and offset against Halo 1, with
/// the numbers of Gephyrophobia's tags (see "Particle life", "Particle
/// orientation" and "Direction and offset").
#[cfg(test)]
mod life_tests {
    use super::*;

    fn part(flags: u32, sequences: [u16; 4], lifespan: [f32; 2], animation_rate: [f32; 2], orientation: u16) -> H1Particle {
        H1Particle {
            flags,
            bitmap: None,
            collision_effect: None,
            death_effect: None,
            sequences,
            blend: 3,
            lifespan,
            animation_rate,
            orientation,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn emitter_value(r: &Record, field: &str) -> f32 {
        let Some(Val::Data(b)) = r.at(&format!("emitters[0].{field}.function")) else {
            panic!("no {field}")
        };
        f32::from_le_bytes(b[4..8].try_into().unwrap())
    }

    /// `plasma electric bolts`, which the plasma grenade's `detonation
    /// start` makes 60 of over its 2 seconds: flags `0xe05` (a random first
    /// frame), one initial sequence of one 98 by 32 sprite, 30 sprites a
    /// second, lifespan 1. Halo 1 shows each one tick.
    #[test]
    fn the_plasma_grenade_bolts_live_one_tick() {
        let bolts = part(0xe05, [0, 1, 0, 0], [1.0, 1.0], [30.0, 30.0], 1);
        assert!(close(particle_life(&bolts, &[1, 1, 1, 1]), 1.0 / 30.0));
    }

    #[test]
    fn a_sequence_shorter_than_the_lifespan_ends_the_particle() {
        // `smoke c generic` (the same effect): 13 sprites at 30 a second,
        // the lifespan 0.433333 the sprites take.
        let smoke = part(0xe00, [0, 1, 0, 0], [0.433333; 2], [30.0; 2], 0);
        assert!(close(particle_life(&smoke, &[13]), 0.433333));
        // `dirt animated kick`: 9 sprites at 30, lifespan 0.533333.
        let kick = part(0x240, [0, 1, 0, 0], [0.533333; 2], [30.0; 2], 0);
        assert!(close(particle_life(&kick, &[9]), 0.3));
        // `plasma overcharge spark`: 4 sprites from a random first one,
        // 10 to 12 a second, lifespan 2 to 2.25.
        let spark = part(0xe84, [0, 1, 0, 0], [2.0, 2.25], [10.0, 12.0], 1);
        assert!(close(particle_life(&spark, &[4]), 2.5 / 11.0));
        // `flash c generic med`: flag bit 3, one sprite a tick, one of
        // sequences 3 to 5 of one sprite each, rate 10, lifespan 1.
        let flash = part(0x208, [3, 3, 0, 0], [1.0; 2], [10.0; 2], 1);
        assert!(close(particle_life(&flash, &[1, 1, 1, 1, 1, 1]), 1.0 / 30.0));
    }

    #[test]
    fn looping_or_still_sprites_live_the_lifespan() {
        // `bubbles`: one looping sequence of 4 sprites at 7.5 to 10,
        // lifespan 4.
        let bubbles = part(0x310, [0, 0, 1, 0], [4.0; 2], [7.5, 10.0], 0);
        assert!(close(particle_life(&bubbles, &[4]), 4.0));
        // `smoke h generic still`: rate 0, 18 sprites, lifespan 3.5 to 4.5.
        let still = part(0x4, [0, 1, 0, 0], [3.5, 4.5], [0.0; 2], 0);
        assert!(close(particle_life(&still, &[18]), 4.0));
        // A final sequence plays past the lifespan (none on the disc).
        let last = part(0, [0, 1, 0, 1], [0.1; 2], [10.0; 2], 0);
        assert!(close(particle_life(&last, &[2, 3]), 0.5));
    }

    /// The bolts' emitter in `detonation start`: 60 over 2 seconds, 2 to 8
    /// units a second in a 45 degree cone, each living a tick (it was 1
    /// second at 5 a second, which made a column 5 units tall).
    #[test]
    fn the_bolts_emitter_lives_a_tick_at_their_speed() {
        let mut bolts = part(0xe05, [0, 1, 0, 0], [1.0, 1.0], [30.0, 30.0], 1);
        bolts.lifespan = [particle_life(&bolts, &[1, 1, 1, 1]); 2];
        let p = H1EffectParticle {
            camera: 0,
            environment: 0,
            location: 1,
            direction: [0.0; 2],
            offset: [0.0; 3],
            particle: None,
            count: [60, 60],
            velocity: [2.0, 8.0],
            velocity_cone: std::f32::consts::FRAC_PI_4,
            radius: [0.35, 0.45],
            tint: [[1.0; 4]; 2],
        };
        let s = particle_system(&p, &bolts, TagId(0xe100_0003), 2.0).unwrap();
        assert!(close(emitter_value(&s, "lifespan"), 1.0 / 30.0));
        assert!(close(emitter_value(&s, "initial_speed"), 5.0));
        assert!(close(emitter_value(&s, "velocity_input"), 45.0));
    }

    /// `flash h ar` in the assault rifle's `fire bullet`: parallel to its
    /// direction, no speed, turned straight up (yaw 1.047, pitch 1.571;
    /// its stored vector `(0, 0, 1)`), offset `(-0.005, 0, 0.025)`.
    #[test]
    fn a_still_particle_along_its_direction_moves_at_the_axis_speed() {
        let flash = part(0x288, [0, 6, 0, 0], [0.075; 2], [30.0; 2], 1);
        let p = H1EffectParticle {
            camera: 0,
            environment: 0,
            location: 0,
            direction: [1.047, 1.571],
            offset: [-0.005, 0.0, 0.025],
            particle: None,
            count: [1, 1],
            velocity: [0.0; 2],
            velocity_cone: 0.0,
            radius: [0.07, 0.1],
            tint: [[1.0; 4]; 2],
        };
        let s = particle_system(&p, &flash, TagId(0xe100_0004), 0.0).unwrap();
        assert_eq!(emitter_value(&s, "initial_speed"), AXIS_SPEED);
        assert_eq!(s.at("emitters[0].relative_direction"), Some(&Val::floats(&[1.047, 1.571])));
        assert_eq!(s.at("emitters[0].translational_offset"), Some(&Val::floats(&[-0.005, 0.0, 0.025])));
        // Facing the view, it keeps no speed.
        let facing = H1Particle { orientation: 0, ..flash };
        let s = particle_system(&p, &facing, TagId(0xe100_0004), 0.0).unwrap();
        assert_eq!(emitter_value(&s, "initial_speed"), 0.0);
    }

    /// `part +0xac` is the `prt3`'s `+4` class: `plasma electric bolts`
    /// (1) lies along its flight.
    #[test]
    fn a_particle_keeps_its_orientation() {
        use h1_convert::shad::program::glass::{ParticleCoordinates, particle_graph};
        let shader = ParticleShader {
            name: "particle_additive".into(),
            stem: TagId(0xe100_0005),
            template: particle_graph(TagId(0xe100_0006), ParticleCoordinates::Primary),
            colors: vec![],
            vectors: vec![[1.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
        };
        let d = def(b"prt3").unwrap();
        for orientation in 0..3u16 {
            let p = part(0xe05, [0, 1, 0, 0], [1.0; 2], [30.0; 2], orientation);
            let built = particle(&p, &shader, None, None, None).unwrap();
            let r = defs::from_built(d, &built).unwrap();
            assert_eq!(r.at("vertex_shader"), Some(&Val::Int(orientation.into())));
        }
    }
}

#[cfg(test)]
mod physics_tests {
    use super::H1PartPhysics;
    use h1_tags::attachment::{KILL_IN_AIR, KILL_IN_LIQUID, KILL_ON_CONTACT};

    fn part(flags: u32, radius_animation: [f32; 2]) -> H1PartPhysics {
        H1PartPhysics { physics: None, radius_animation, flags }
    }

    /// Gephyrophobia, the plasma grenade's `detonation start`: `smoke c
    /// generic` (flags 0xe00, radius 0.3..0.35, animation 1..1), `plasma
    /// electric bolts` (0xe05, 0.35..0.45, 1..1.5) and `bubbles` (0x310,
    /// 0.012..0.01, 1..1: dies in air).
    ///
    /// The bolts live one tick of their lifespan of 1, so their drag radius
    /// grows from 0.4 to 0.4 x (1 + 0.5 / 30); the smoke lives its whole
    /// lifespan at one radius.
    #[test]
    fn retail_parts_give_drag_radius_and_death_flags() {
        let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6;
        let smoke = part(0xe00, [1.0, 1.0]);
        assert!(close(smoke.radius([0.3, 0.35], 0.433333, [0.433333; 2]), [0.325; 2]));
        assert_eq!(smoke.type_flags(), 0);
        let bolts = part(0xe05, [1.0, 1.5]);
        let r = bolts.radius([0.35, 0.45], 1.0 / 30.0, [1.0, 1.0]);
        assert!(close(r, [0.4, 0.4 * (1.0 + 0.5 / 30.0)]), "{r:?}");
        assert_eq!(bolts.type_flags(), 0);
        let bubbles = part(0x310, [1.0, 1.0]);
        assert!(close(bubbles.radius([0.012, 0.01], 4.0, [4.0; 2]), [0.011; 2]));
        assert_eq!(bubbles.type_flags(), KILL_IN_AIR);
        assert_eq!(part(0x20, [1.0; 2]).type_flags(), KILL_ON_CONTACT);
        assert_eq!(part(0x80, [1.0; 2]).type_flags(), KILL_IN_LIQUID);
    }
}

/// What a converted `part` draws beyond its emitter: the first sprite's
/// share of the particle's size, the radius animation over its life, death
/// at rest, the creation environment and a `pctl` state's scale (see
/// "Particle size", "Dies at rest", "Create in environment" and "Particle
/// systems' scale"), with Gephyrophobia's numbers.
#[cfg(test)]
mod look_tests {
    use super::*;
    use h1_map::bitmap::{Sequence, Sprite};
    use tags::effects::function::{Function, FunctionType};

    fn sequence(sprites: &[[f32; 4]]) -> Sequence {
        Sequence {
            name: String::new(),
            first_image: 0,
            image_count: 1,
            sprites: sprites
                .iter()
                .map(|&bounds| Sprite { image: 0, bounds, registration: [0.0; 2] })
                .collect(),
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn shader() -> ParticleShader {
        use h1_convert::shad::program::glass::{ParticleCoordinates, particle_graph};
        ParticleShader {
            name: "particle_additive".into(),
            stem: TagId(0xe100_0005),
            template: particle_graph(TagId(0xe100_0006), ParticleCoordinates::Primary),
            colors: vec![],
            vectors: vec![[1.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
        }
    }

    fn effect_particle(environment: u16, radius: [f32; 2]) -> H1EffectParticle {
        H1EffectParticle {
            camera: 0,
            environment,
            location: 0,
            direction: [0.0; 2],
            offset: [0.0; 3],
            particle: None,
            count: [1, 1],
            velocity: [0.0; 2],
            velocity_cone: 0.0,
            radius,
            tint: [[1.0; 4]; 2],
        }
    }

    #[test]
    fn marker_bursts_preserve_timing_boundaries() {
        use crate::h1::{Effect, EffectEvent};

        let burst = EffectEvent {
            skip_fraction: 0.0,
            delay_bounds: [0.0; 2],
            duration_bounds: [0.0; 2],
            parts: Vec::new(),
            particles: 1,
        };
        let mut effect = Effect {
            flags: 0,
            loop_start_event: -1,
            loop_stop_event: -1,
            locations: vec!["primary trigger".into()],
            events: vec![burst; 7],
        };
        effect.events[2].delay_bounds = [0.03; 2];
        effect.events[3].duration_bounds = [0.1; 2];
        effect.events[4].skip_fraction = 0.5;
        let mut lists: Vec<_> = effect.events.iter().enumerate()
            .map(|(i, row)| (row.duration_bounds, vec![effect_particle(0, [i as f32; 2])]))
            .collect();

        let mut looping = effect.clone();
        looping.loop_start_event = 0;
        let mut point = effect.clone();
        point.locations = vec!["normal".into()];
        for mut protected in [looping, point] {
            let original = protected.clone();
            merge_marker_bursts(&mut protected, &mut lists.clone());
            assert_eq!(protected, original);
        }

        merge_marker_bursts(&mut effect, &mut lists);
        assert_eq!(effect.events.iter().map(|e| e.particles).collect::<Vec<_>>(), [2, 1, 1, 1, 2]);
        assert_eq!(effect.events[1].delay_bounds, [0.03; 2]);
        assert_eq!(effect.events[2].duration_bounds, [0.1; 2]);
        assert_eq!(effect.events[3].skip_fraction, 0.5);
        assert_eq!(lists.len(), effect.events.len());
        for ((duration, list), event) in lists.iter().zip(&effect.events) {
            assert_eq!(*duration, event.duration_bounds);
            assert_eq!(list.len(), event.particles);
        }
        let order: Vec<_> = lists.iter().flat_map(|(_, list)| list.iter().map(|p| p.radius[0])).collect();
        assert_eq!(order, [0., 1., 2., 3., 4., 5., 6.]);
    }

    fn h1_part(flags: u32, lifespan: [f32; 2]) -> H1Particle {
        H1Particle {
            flags,
            bitmap: None,
            collision_effect: None,
            death_effect: None,
            sequences: [0, 1, 0, 0],
            blend: 3,
            lifespan,
            animation_rate: [30.0; 2],
            orientation: 0,
        }
    }

    /// `dirt animated kick` draws a 21-pixel first sprite on a 128-pixel
    /// sheet with `+0xa8` 1/56 (its largest sprite 56 pixels): Halo 1 draws
    /// it at 21/56 of the particle's size. Over several sequences the share
    /// is the mean of their first sprites.
    #[test]
    fn a_smaller_sprite_draws_in_proportion() {
        let side = 21.0 / 128.0;
        let kick = [sequence(&[[0.0, side, 0.0, side], [0.0, 0.4375, 0.0, 0.4375]])];
        assert!(close(sprite_scale(&kick, &[128], 0, 1, 1.0 / 56.0, false), 0.375));
        let two = [sequence(&[[0.0, 0.25, 0.0, 0.25]]), sequence(&[[0.0, 0.5, 0.0, 0.5]])];
        assert!(close(sprite_scale(&two, &[64], 0, 2, 1.0 / 32.0, false), 0.75));
        assert_eq!(sprite_scale(&two, &[64], 0, 2, 0.0, false), 1.0);
        assert_eq!(sprite_scale(&[sequence(&[])], &[64], 0, 1, 1.0 / 32.0, false), 1.0);
    }

    /// `plasma electric bolts` (flags 0xe05, radius animation 1..1.5,
    /// lifespan 1) live one tick: their size runs 1 to 1 + 0.5/30.
    /// `bubbles` (0x310) die at rest. An animation over the whole lifespan
    /// (1..0.6, the Scorpion cannon's `flash` large) ends at its end value.
    #[test]
    fn the_radius_animation_is_the_size_over_the_life() {
        let bolts = H1PartDraw { flags: 0xe05, radius_animation: [1.0, 1.5], pixel_scale: 1.0 / 98.0, fade: [0.0; 2] };
        let look = bolts.look(1.0 / 30.0, [1.0; 2], 1.0);
        assert!(close(look.size[0], 1.0) && close(look.size[1], 1.0 + 0.5 / 30.0), "{look:?}");
        assert!(!look.dies_at_rest);
        let bubbles = H1PartDraw { flags: 0x310, radius_animation: [1.0; 2], pixel_scale: 0.0, fade: [0.0; 2] };
        assert_eq!(bubbles.look(4.0, [4.0; 2], 1.0), PartLook { size: [1.0; 2], dies_at_rest: true, fade: None });
        assert_eq!(radius_scale([1.0, 0.6], 2.0, 2.0), [1.0, 0.6]);
        assert_eq!(radius_scale([1.0, 0.6], 2.0, 0.0), [1.0, 0.6]);
        let flash = H1PartDraw { flags: 0, radius_animation: [1.0, 0.6], pixel_scale: 0.0, fade: [0.0; 2] };
        let half = flash.look(0.5, [1.0; 2], 0.375);
        assert!(close(half.size[0], 0.375) && close(half.size[1], 0.375 * 0.8), "{half:?}");
    }

    /// The `prt3` carries the look: the size property starts at the birth
    /// scale and, when it changes, reads input 0 (the age over the life)
    /// through the identity onto the two scales; death at rest is flag
    /// 0x200.
    #[test]
    fn a_prt3_carries_its_size_over_life_and_death_at_rest() {
        let d = def(b"prt3").unwrap();
        let p = h1_part(0x310, [4.0; 2]);
        let look = PartLook { size: [0.375, 0.3], dies_at_rest: true, fade: None };
        let built = particle_with_mask(&p, &shader(), None, None, 0, None, None, look).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        let Some(Val::Int(flags)) = r.at("flags") else { panic!("flags") };
        assert_eq!(*flags & PRT3_DIES_AT_REST, PRT3_DIES_AT_REST);
        assert_eq!(r.at("size.input"), Some(&Val::Int(0)));
        let Some(Val::Data(b)) = r.at("size.function") else { panic!("size") };
        let f = Function::parse(b).unwrap();
        assert_eq!((f.kind, f.range), (FunctionType::Identity, [0.375, 0.3]));

        let built = particle(&p, &shader(), None, None, None).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        let Some(Val::Int(flags)) = r.at("flags") else { panic!("flags") };
        assert_eq!(*flags & PRT3_DIES_AT_REST, 0);
        let Some(Val::Data(b)) = r.at("size.function") else { panic!("size") };
        assert_eq!(Function::parse(b).unwrap().kind, FunctionType::Constant);
    }

    /// V (Halo 1 a10): `smoke h fp` (the assault rifle's first-person
    /// muzzle smoke, flags 0x204: random first frame, bit 9; its bitmap's
    /// one sequence holds 18 smoke sprites) draws a random sprite per
    /// particle: the frame property reads the particle's random input 2 over
    /// the sequence, frames do not blend, and the input is in the mask.
    #[test]
    fn a_random_first_frame_picks_a_sprite_per_particle() {
        let d = def(b"prt3").unwrap();
        let random = h1_part(0x204, [0.8, 1.2]);
        let built = particle_with_mask(&random, &shader(), None, None, 0, None, None, PartLook::default()).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        assert_eq!(r.at("frame.input"), Some(&Val::Int(2)));
        let Some(Val::Data(b)) = r.at("frame.function") else { panic!("frame") };
        let f = Function::parse(b).unwrap();
        assert_eq!((f.kind, f.range), (FunctionType::Identity, [0.0, 1.0]));
        assert_eq!(r.at("input_mask"), Some(&Val::Int(0b101)));
        let Some(Val::Int(flags)) = r.at("flags") else { panic!("flags") };
        assert_eq!(*flags & 0x30, 0x30);
        // Without the flag the frame stays the first sprite.
        let still = h1_part(0, [0.8, 1.2]);
        let built = particle_with_mask(&still, &shader(), None, None, 0, None, None, PartLook::default()).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        assert_eq!(r.at("input_mask"), Some(&Val::Int(1)));
        let Some(Val::Data(b)) = r.at("frame.function") else { panic!("frame") };
        assert_eq!(Function::parse(b).unwrap().kind, FunctionType::Constant);
    }

    /// Flags 0x400 and 0x800 mirror at random on any blend
    /// (`0x0010e9f9`, `0x0010ea10`): H2's 0x2 and 0x4.
    #[test]
    fn the_mirror_flags_carry_on_any_blend() {
        let d = def(b"prt3").unwrap();
        let p = h1_part(0xc00, [1.0; 2]);
        assert_eq!(p.blend, 3);
        let built = particle_with_mask(&p, &shader(), None, None, 0, None, None, PartLook::default()).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        let Some(Val::Int(flags)) = r.at("flags") else { panic!("flags") };
        assert_eq!(*flags & 0x36, 0x16);
    }

    /// With a random first frame the size share is the mean over all of the
    /// sequence's sprites, not the first.
    #[test]
    fn a_random_frame_sizes_by_the_mean_sprite() {
        let two = [sequence(&[[0.0, 0.25, 0.0, 0.25], [0.0, 0.5, 0.0, 0.5]])];
        assert!(close(sprite_scale(&two, &[64], 0, 1, 1.0 / 32.0, false), 0.5));
        assert!(close(sprite_scale(&two, &[64], 0, 1, 1.0 / 32.0, true), 0.75));
    }

    /// V (Halo 1 a10): `smoke impact` (the assault rifle's `impact stone`,
    /// 8 to 12 a hit) has lifespan 1..2, fade-in 0 and fade-out 3.5: the time
    /// left is always under the fade-out, so it starts at 1.5 / 3.5 and
    /// falls in a line to nothing at its end, instead of full alpha for
    /// its whole life.
    #[test]
    fn smoke_impact_fades_out_over_its_whole_life() {
        let smoke = H1PartDraw { flags: 0xb4, radius_animation: [1.0; 2], pixel_scale: 0.02439, fade: [0.0, 3.5] };
        let fade = smoke.look(1.5, [1.0, 2.0], 1.0).fade.expect("fades");
        assert_eq!(fade.len, 2);
        assert!(close(fade.points[0][0], 0.0) && close(fade.points[0][1], 1.5 / 3.5), "{fade:?}");
        assert!(close(fade.points[1][0], 1.0) && close(fade.points[1][1], 0.0), "{fade:?}");
        // Cut short of its lifespan, it ends part way, as in Halo 1.
        let cut = smoke.look(1.0, [1.0, 2.0], 1.0).fade.expect("fades");
        assert!(close(cut.points[1][1], 0.5 / 3.5), "{cut:?}");
        // No fade times, no fade.
        let still = H1PartDraw { fade: [0.0; 2], ..smoke };
        assert_eq!(still.look(1.5, [1.0, 2.0], 1.0).fade, None);
    }

    /// A fade-in then a fade-out is three ramps: 0 up over the fade-in,
    /// flat, down over the fade-out.
    #[test]
    fn a_fade_in_and_out_have_a_flat_between() {
        let fade = alpha_fade([0.5, 1.0], 4.0, 4.0).expect("fades");
        assert_eq!(fade.len, 4);
        let at = |k: usize| fade.points[k];
        assert!(close(at(0)[1], 0.0) && close(at(1)[0], 0.125) && close(at(1)[1], 1.0));
        assert!(close(at(2)[0], 0.75) && close(at(2)[1], 1.0) && close(at(3)[1], 0.0));
    }

    /// The `prt3` carries the fade: alpha reads input 0 through a linear
    /// key that evaluates to the fade.
    #[test]
    fn a_prt3_carries_its_fade() {
        let d = def(b"prt3").unwrap();
        let p = h1_part(0xb4, [1.0, 2.0]);
        let fade = alpha_fade([0.0, 3.5], 1.5, 1.5);
        let look = PartLook { fade, ..PartLook::default() };
        let built = particle_with_mask(&p, &shader(), None, None, 0, None, None, look).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        assert_eq!(r.at("alpha.input"), Some(&Val::Int(0)));
        let Some(Val::Data(b)) = r.at("alpha.function") else { panic!("alpha") };
        let f = Function::parse(b).unwrap();
        assert_eq!(f.kind, FunctionType::LinearKey);
        assert!(close(f.evaluate(0.0, 0.0), 1.5 / 3.5));
        assert!(close(f.evaluate(0.5, 0.0), 0.75 / 3.5));
        assert!(close(f.evaluate(1.0, 0.0), 0.0));
    }

    /// The assault rifle's `fire bullet` makes its `bubbles` only in water
    /// (create in environment 2): the system's environment is 2.
    #[test]
    fn the_system_keeps_its_creation_environment() {
        let bubbles = h1_part(0x310, [4.0; 2]);
        let s = particle_system(&effect_particle(2, [0.012, 0.01]), &bubbles, TagId(0xe100_0007), 0.0).unwrap();
        assert_eq!(s.at("environment"), Some(&Val::Int(2)));
        let s = particle_system(&effect_particle(0, [0.012, 0.01]), &bubbles, TagId(0xe100_0007), 0.0).unwrap();
        assert_eq!(s.at("environment"), Some(&Val::Int(0)));
    }

    /// A `pctl` system state's multiplier 2.4 (the flamethrower's
    /// `defoliant flames`) scales the size; type flag 0x2000 multiplies it
    /// by the effect's output, as the rate is.
    #[test]
    fn a_system_state_scale_multiplies_the_size() {
        let part = h1_part(0, [1.0; 2]);
        let p = effect_particle(0, [0.3, 0.42]);
        let size = SizeScale { scale: 2.4, with_effect: true };
        let s = particle_system_scaled(&p, &part, TagId(0xe100_0008), 0.0, None, size, H1ParticleBirth::default())
            .unwrap();
        let Some(Val::Data(b)) = s.at("emitters[0].particle_size.function") else { panic!("size") };
        assert!(close(f32::from_le_bytes(b[4..8].try_into().unwrap()), 0.36 * 2.4));
        assert_eq!(s.at("emitters[0].particle_size.output_modifier"), Some(&Val::Int(2)));
        assert_eq!(s.at("emitters[0].particle_size.modifier_input"), Some(&Val::Int(9)));
        let plain = particle_system(&p, &part, TagId(0xe100_0008), 0.0).unwrap();
        assert_ne!(plain.at("emitters[0].particle_size.modifier_input"), Some(&Val::Int(9)));
    }

    /// The frag grenade's `explosion med` (V, Gephyrophobia): type `fire to
    /// smoke`, 35 at once, creation physics 1 (explosion) with constants
    /// 0.012, 0.08, 200. Its `fire` state, additive (blend 3), keeps the
    /// scatter in its system's initial speed words, so its 35 particles
    /// spread from the detonation as Halo 1's do (`0x0010f2d0`) rather
    /// than sitting in one blob at the grenade.
    #[test]
    fn a_detonation_pctl_system_keeps_its_creation_physics() {
        let fire = H1ParticleState {
            name: "fire".into(),
            duration: [0.1, 0.2],
            transition: [0.1, 0.8],
            bitmap: None,
            sequence: 0,
            scale: [0.01, 0.03],
            sprite_pixels: Some(36.0),
            colour: [[1.0, 1.0, 0.92, 0.64], [1.0, 1.0, 0.5, 0.28]],
            blend: 3,
            physics: None,
            collision_radius_scale: 1.0,
            window: None,
        };
        let birth = H1ParticleBirth { kind: 1, constants: [0.012, 0.08, 200.0] };
        let s = particle_system_scaled(
            &fire.as_effect_particle(35, 0),
            &fire.as_particle(),
            TagId(0xe100_0009),
            TICK,
            None,
            SizeScale::default(),
            birth,
        )
        .unwrap();
        let Some(Val::Data(b)) = s.at("emitters[0].initial_speed.function") else { panic!("speed") };
        let word = |k: usize| u32::from_le_bytes(b[12 + 4 * k..16 + 4 * k].try_into().unwrap());
        assert_eq!(b.len(), 0x1c, "the birth hook reads a 0x1c-byte constant");
        assert_eq!(word(0), RADIAL_BIRTH);
        assert_eq!([word(1), word(2), word(3)], [0.012f32, 0.08, 200.0].map(f32::to_bits));
        // 35 in the event's one tick, additive.
        let Some(Val::Data(r)) = s.at("emitters[0].spawn_rate.function") else { panic!("rate") };
        assert!((f32::from_le_bytes(r[4..8].try_into().unwrap()) - 35.0).abs() < 1e-3);
        assert_eq!(particle_stem(fire.blend).0, "shaders\\shader_templates\\transparent\\particle_additive");
        // Creation physics 0 (default) leaves the speed a plain constant.
        let still = particle_system_scaled(
            &fire.as_effect_particle(35, 0),
            &fire.as_particle(),
            TagId(0xe100_0009),
            TICK,
            None,
            SizeScale::default(),
            H1ParticleBirth::default(),
        )
        .unwrap();
        let Some(Val::Data(b)) = still.at("emitters[0].initial_speed.function") else { panic!("speed") };
        assert_ne!(u32::from_le_bytes(b[12..16].try_into().unwrap()), RADIAL_BIRTH);
    }

    /// A `pctl` particle starts at frame -1 and its first draw picks a
    /// random sprite (`0x001108d4..0x00110910`): the state's `prt3` reads
    /// its frame from the particle's random word over the sequence, not
    /// the first sprite for all 35 of the frag's `fire`.
    #[test]
    fn a_pctl_state_draws_a_random_sprite() {
        let fire = H1ParticleState {
            name: "fire".into(),
            duration: [0.1, 0.2],
            transition: [0.1, 0.8],
            bitmap: None,
            sequence: 0,
            scale: [0.01, 0.03],
            sprite_pixels: Some(36.0),
            colour: [[1.0; 4]; 2],
            blend: 3,
            physics: None,
            collision_radius_scale: 1.0,
            window: None,
        };
        let d = def(b"prt3").unwrap();
        let built = particle(&fire.as_particle(), &shader(), None, None, None).unwrap();
        let r = defs::from_built(d, &built).unwrap();
        assert_eq!(r.at("frame.input"), Some(&Val::Int(2)));
        let Some(Val::Int(flags)) = r.at("flags") else { panic!("flags") };
        assert_eq!(flags & 0x20, 0x20, "no blend into the next frame");
        assert_eq!(r.at("sequence_count"), Some(&Val::Int(1)));
    }

    /// The frag's `explosion med` particle is `fire` for 0.15 s, crossfades
    /// to `smoke plume` over 0.45 s, holds 0.45 s and fades out over 0.55
    /// s: the fire draws alone at first, and the smoke shows only as the
    /// fire goes, not born over it at full alpha.
    #[test]
    fn pctl_states_show_in_turn_and_crossfade() {
        let state = |name: &str, duration: [f32; 2], transition: [f32; 2]| H1ParticleState {
            name: name.into(),
            duration,
            transition,
            bitmap: None,
            sequence: 0,
            scale: [0.01, 0.03],
            sprite_pixels: Some(36.0),
            colour: [[1.0; 4]; 2],
            blend: 3,
            physics: None,
            collision_radius_scale: 1.0,
            window: None,
        };
        let mut states = vec![
            state("fire", [0.1, 0.2], [0.1, 0.8]),
            state("smoke plume", [0.3, 0.6], [0.3, 0.8]),
            state("death", [0.0; 2], [0.0; 2]),
        ];
        let w = state_windows(&states);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(close(w[0].fade_in[1], 0.0) && close(w[0].fade_out[0], 0.15) && close(w[0].fade_out[1], 0.6), "{w:?}");
        assert!(close(w[1].fade_in[0], 0.15) && close(w[1].fade_in[1], 0.6), "{w:?}");
        assert!(close(w[1].fade_out[0], 1.05) && close(w[1].fade_out[1], 1.6), "{w:?}");
        for (s, w) in states.iter_mut().zip(&w) {
            s.window = Some(*w);
        }
        assert!(states[1].as_particle().lifespan.iter().all(|l| close(*l, 1.6)));
        let fire = w[0].fade().unwrap();
        assert_eq!(fire.len, 3, "{fire:?}");
        assert!(close(fire.points[0][1], 1.0) && close(fire.points[1][0], 0.25) && close(fire.points[2][1], 0.0));
        let smoke = w[1].fade().unwrap();
        assert_eq!(smoke.len, 4, "{smoke:?}");
        let want = [[0.15 / 1.6, 0.0], [0.6 / 1.6, 1.0], [1.05 / 1.6, 1.0], [1.0, 0.0]];
        for (p, q) in smoke.points.iter().zip(want) {
            assert!(close(p[0], q[0]) && close(p[1], q[1]), "{smoke:?}");
        }
        // Before its first point the curve holds that point's alpha, 0.
        fade_curve(&smoke).unwrap();
    }
}

/// Which view a particle system is drawn in (the entry's `+0x12`, which the
/// location walk `0x178c80` reads as its location filter and the view test
/// `0x17b270` reads as the view): 1 the flagged first-person locations in
/// the first-person view, 2 the unflagged ones in any other view.
pub const VIEW_FIRST_PERSON: u32 = 1;
pub const VIEW_THIRD_PERSON: u32 = 2;

/// Each system as a pair, as retail's weapon effects hold them: the system
/// on the object's own marker (third person, the unflagged location) and a
/// copy on the first-person model's marker (the flagged location `0x178360`
/// adds for an effect with a user). Without the copy the one system takes
/// only unflagged locations (filter 0) and so draws on the weapon's world
/// model, not the gun the player sees.
pub fn first_person_pairs(systems: Vec<(Record, u16)>) -> Result<Vec<Record>> {
    let mut out = Vec::with_capacity(systems.len() * 2);
    for (mut third, camera) in systems {
        // The particle's camera mode (`+0x4`): only the views it names.
        let mut first = third.clone();
        set(&mut third, "camera_mode", Val::Enum(VIEW_THIRD_PERSON))?;
        set(&mut first, "camera_mode", Val::Enum(VIEW_FIRST_PERSON))?;
        if camera != 1 {
            out.push(third);
        }
        if camera != 2 {
            out.push(first);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod first_person_pair_tests {
    use super::*;

    #[test]
    fn a_system_becomes_a_third_person_and_a_first_person_system() {
        let sd = def(b"effe").unwrap().child("events.particle_systems").expect("particle systems");
        let mut one = defs::default_record(sd);
        set(&mut one, "location", Val::Int(2)).unwrap();
        let pair = first_person_pairs(vec![(one, 0)]).unwrap();
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0].at("camera_mode"), Some(&Val::Enum(VIEW_THIRD_PERSON)));
        assert_eq!(pair[1].at("camera_mode"), Some(&Val::Enum(VIEW_FIRST_PERSON)));
        for s in &pair {
            assert_eq!(s.at("location"), Some(&Val::Int(2)), "the same location slot");
        }
    }

    /// V (a10): the assault rifle's `fire bullet` holds `flash h ar` with
    /// camera mode 2 (not first person), `flash h ar center` in the first
    /// person event with 1, and `smoke h fp` with 3: a mode keeps only the
    /// views it names.
    #[test]
    fn a_camera_mode_keeps_only_its_views() {
        let sd = def(b"effe").unwrap().child("events.particle_systems").expect("particle systems");
        let views = |mode| -> Vec<Option<Val>> {
            first_person_pairs(vec![(defs::default_record(sd), mode)])
                .unwrap()
                .iter()
                .map(|s| s.at("camera_mode").cloned())
                .collect()
        };
        assert_eq!(views(1), vec![Some(Val::Enum(VIEW_FIRST_PERSON))]);
        assert_eq!(views(2), vec![Some(Val::Enum(VIEW_THIRD_PERSON))]);
        assert_eq!(views(3).len(), 2);
        assert_eq!(views(0).len(), 2);
    }
}
