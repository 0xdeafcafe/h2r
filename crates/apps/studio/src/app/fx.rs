//! The effects family as the rich editors see it
//! (docs/apps/studio/rich-editors.md, "Effects, particles, decals and sky"):
//! an `effe`'s events, parts and particle systems, a `prt3`'s curves and
//! shader parameters, a `deca`, a `sky `, a `lens` and a `ligh`, each read
//! from the tag document with its edits applied, every value with the
//! address its field is written at.
//!
//! The offsets are the definitions' (`crates/formats/tag-defs-data/defs/`
//! `effe.txt`, `prt3.txt`, `deca.txt`, `sky_.txt`, `lens.txt`, `ligh.txt`);
//! the readers go by offset, not by field name, because a flattened
//! property struct repeats its leaf names (`input`, `function`) in one
//! element. A path to a field is written with `+0x` steps
//! ([`path`]), which `tag.set` takes ([`super::tag_api`]).
//!
//! Nothing here draws or writes: the Effect screen
//! (`ui::screens::effect`) and the sky's view (`fields::fx::sky`) draw it, and
//! `fx.read` (`api/fx.rs`) answers [`json`].

use map::{FourCC, TagId};
use serde_json::{Value, json};
use tags::effects::Property;
use tags::effects::function::Function;

use super::TagDoc;

pub mod preview;
pub mod render;

pub const EFFE: FourCC = FourCC(*b"effe");
pub const PRT3: FourCC = FourCC(*b"prt3");
pub const PRTM: FourCC = FourCC(*b"PRTM");
pub const DECA: FourCC = FourCC(*b"deca");
pub const SKY: FourCC = FourCC(*b"sky ");
pub const LENS: FourCC = FourCC(*b"lens");
pub const LIGH: FourCC = FourCC(*b"ligh");
pub const SCNR: FourCC = FourCC(*b"scnr");

/// The groups [`read`] models.
pub const GROUPS: [FourCC; 6] = [EFFE, PRT3, DECA, SKY, LENS, LIGH];

/// Elements of one block read at most (a corrupt count reads no further).
pub const MAX_ELEMENTS: u32 = 256;

/// Bytes by virtual address, edits applied: the tag document, or an
/// invented buffer in the tests.
pub trait Bytes {
    fn bytes(&self, at: u32, n: u32) -> Option<Vec<u8>>;
    /// A string ID's text.
    fn string(&self, _id: u32) -> Option<String> {
        None
    }
}

/// [`Bytes`] over one tag of the document (its region).
pub struct DocBytes<'a> {
    pub doc: &'a TagDoc,
    pub tag: TagId,
}

impl Bytes for DocBytes<'_> {
    fn bytes(&self, at: u32, n: u32) -> Option<Vec<u8>> {
        self.doc.read(self.tag, at, n)
    }
    fn string(&self, id: u32) -> Option<String> {
        self.doc.string(id).map(str::to_owned)
    }
}

fn u16_at(m: &dyn Bytes, at: u32) -> u16 {
    m.bytes(at, 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}
fn i16_at(m: &dyn Bytes, at: u32) -> i16 {
    u16_at(m, at) as i16
}
fn u32_at(m: &dyn Bytes, at: u32) -> u32 {
    m.bytes(at, 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn f32_at(m: &dyn Bytes, at: u32) -> f32 {
    f32::from_bits(u32_at(m, at))
}
fn floats<const N: usize>(m: &dyn Bytes, at: u32) -> [f32; N] {
    std::array::from_fn(|i| f32_at(m, at + 4 * i as u32))
}
/// A tag reference's datum (`+4` of the 8 bytes); none reads [`TagId::NULL`].
fn tag_at(m: &dyn Bytes, at: u32) -> TagId {
    m.bytes(at, 8)
        .map_or(TagId::NULL, |b| TagId(u32::from_le_bytes([b[4], b[5], b[6], b[7]])))
}
/// A tag reference's group word (`+0`).
fn group_at(m: &dyn Bytes, at: u32) -> FourCC {
    FourCC::from_u32(u32_at(m, at))
}
/// A block's elements: `(count, address)`, the count capped at
/// [`MAX_ELEMENTS`] and cut to what reads.
fn block(m: &dyn Bytes, at: u32, stride: u32) -> (u32, u32) {
    let n = u32_at(m, at).min(MAX_ELEMENTS);
    let a = u32_at(m, at + 4);
    if n == 0 || m.bytes(a, n * stride).is_none() {
        return (0, a);
    }
    (n, a)
}

/// A field path from an element path (per step, the block field's offset
/// and the element index) and the field's offset in that element, as
/// `tag.set` takes it: `+0x14[0].+0x30[1].+0x4`.
pub fn path(element: &[(u32, u32)], field: u32) -> String {
    let mut out: Vec<String> = element
        .iter()
        .map(|(o, i)| format!("+0x{o:x}[{i}]"))
        .collect();
    out.push(format!("+0x{field:x}"));
    out.join(".")
}

/// One property record (`effe.txt`'s `property`: inputs, modifier, the
/// function bytes) and where it is.
#[derive(Clone, Debug)]
pub struct Prop {
    /// The element it is in, and its offset there.
    pub element: Vec<(u32, u32)>,
    pub offset: u32,
    /// What the engine reads it as, in words.
    pub name: &'static str,
    pub record: Property,
    /// The function, or why it does not parse.
    pub function: Result<Function, String>,
}

impl Prop {
    fn read(m: &dyn Bytes, base: u32, element: &[(u32, u32)], offset: u32, name: &'static str) -> Prop {
        let at = base + offset;
        let n = u32_at(m, at + 8);
        let data_at = u32_at(m, at + 0xc);
        let data = if n == 0 || n > 0x1000 {
            Vec::new()
        } else {
            m.bytes(data_at, n).unwrap_or_default()
        };
        let function = if data.is_empty() {
            Err("no function bytes".to_owned())
        } else {
            Function::parse(&data).map_err(|e| e.to_string())
        };
        Prop {
            element: element.to_vec(),
            offset,
            name,
            record: Property {
                input: i16_at(m, at),
                range_input: i16_at(m, at + 2),
                output_modifier: u16_at(m, at + 4),
                modifier_input: i16_at(m, at + 6),
                data,
            },
            function,
        }
    }

    /// The function data field's offset in its element (the curve dialog's).
    pub fn function_offset(&self) -> u32 {
        self.offset + 8
    }

    /// The property's value over the input table `inputs` (the engine's
    /// property evaluator, ported: `Property::evaluate`); 0 without a
    /// function.
    pub fn value(&self, inputs: &[f32]) -> f32 {
        self.function
            .as_ref()
            .map_or(0.0, |f| self.record.evaluate(f, inputs))
    }

    /// The colour it reads as over the input table `inputs`, packed ARGB:
    /// its raw output picks along the function's colour stops
    /// (`Function::output_colour`). None without a function.
    pub fn colour(&self, inputs: &[f32]) -> Option<u32> {
        let f = self.function.as_ref().ok()?;
        let input = |i: i16| usize::try_from(i).ok().and_then(|i| inputs.get(i)).copied().unwrap_or(0.0);
        Some(f.output_colour(f.evaluate(input(self.record.input), input(self.record.range_input))))
    }

    /// The output range: the function's mapped range, else 0..1 for a
    /// raw output.
    pub fn range(&self) -> [f32; 2] {
        match &self.function {
            Ok(f) if !f.is_raw_output() => f.range,
            _ => [0.0, 1.0],
        }
    }

    fn json(&self) -> Value {
        json!({
            "name": self.name,
            "path": path(&self.element, self.function_offset()),
            "input": self.record.input,
            "range_input": self.record.range_input,
            "output_modifier": self.record.output_modifier,
            "modifier_input": self.record.modifier_input,
            "type": self.function.as_ref().ok().map(|f| f.kind.word()),
            "range": self.function.as_ref().ok().map(|f| f.range),
            "raw_output": self.function.as_ref().ok().map(Function::is_raw_output),
            "error": self.function.as_ref().err(),
        })
    }
}

// ---- effe ------------------------------------------------------------

/// The emitter's properties (`effe.txt`, the emitter; meanings from
/// docs/formats/tags/effects.md, "Emitter").
pub const EMITTER_PROPS: [(u32, &str); 9] = [
    (0x08, "Spawn rate (per tick)"),
    (0x18, "Lifespan (s)"),
    (0x28, "Initial speed"),
    (0x38, "Spin (degrees/s)"),
    (0x48, "Particle size"),
    (0x58, "Particle tint"),
    (0x68, "Particle alpha"),
    (0x7c, "Shape radius"),
    (0x8c, "Shape angle (degrees)"),
];

/// The emission shapes' names: the `PRTM` definition's and Halo 3's
/// (**S** for Halo 2's `effe`), the engine's table in
/// `sim_effects::particle::shape`.
pub const SHAPES: [&str; 10] = [
    "sprayer", "disc", "globe", "implode", "tube", "halo", "impact contour", "impact area",
    "debris", "line",
];

/// A shape's name.
pub fn shape_name(shape: u32) -> String {
    SHAPES
        .get(shape as usize)
        .map_or_else(|| format!("shape {shape}"), |s| (*s).to_owned())
}

#[derive(Clone, Debug)]
pub struct Emitter {
    pub index: u32,
    pub element: Vec<(u32, u32)>,
    pub movement: TagId,
    pub shape: u32,
    pub offset: [f32; 3],
    pub direction: [f32; 2],
    pub props: Vec<Prop>,
}

impl Emitter {
    /// The property at `offset`.
    pub fn prop(&self, offset: u32) -> Option<&Prop> {
        self.props.iter().find(|p| p.offset == offset)
    }
}

#[derive(Clone, Debug)]
pub struct System {
    pub index: u32,
    pub element: Vec<(u32, u32)>,
    pub particle: TagId,
    pub location: i32,
    pub environment: u16,
    pub emitters: Vec<Emitter>,
}

/// An effect part: what it makes and where.
#[derive(Clone, Debug)]
pub struct Part {
    pub index: u32,
    pub element: Vec<(u32, u32)>,
    /// The group word the engine dispatches on (`obje` for any object).
    pub group: FourCC,
    pub reference: TagId,
    pub location: i16,
    pub create_in: u16,
    pub velocity: [f32; 2],
    pub cone: f32,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub index: u32,
    pub element: Vec<(u32, u32)>,
    pub skip_fraction: f32,
    pub delay: [f32; 2],
    pub duration: [f32; 2],
    pub parts: Vec<Part>,
    pub beams: u32,
    pub accelerations: u32,
    pub systems: Vec<System>,
}

impl Event {
    /// The middle of the delay bounds, the event's wait before it starts.
    pub fn delay_mid(&self) -> f32 {
        mid(self.delay)
    }
    /// The middle of the duration bounds.
    pub fn duration_mid(&self) -> f32 {
        mid(self.duration)
    }
}

fn mid([a, b]: [f32; 2]) -> f32 {
    let m = 0.5 * (a + b);
    if m.is_finite() { m.max(0.0) } else { 0.0 }
}

/// A location the game knows by its own name, looked up before the object's
/// markers: a way out of where the effect is
/// (docs/games/h1/objects/rebuild-effects.md, "Effect locations").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub name: &'static str,
    pub words: &'static str,
    /// Which way a source there sends its particles in the picture: what it
    /// hits is the ground, what flies comes along x.
    pub along: [f32; 3],
}

pub const WAYS: [Way; 6] = [
    Way { name: "up", words: "upwards", along: [0.0, 0.0, 1.0] },
    Way { name: "gravity", words: "downwards", along: [0.0, 0.0, -1.0] },
    Way { name: "normal", words: "out of what it hits", along: [0.0, 0.0, 1.0] },
    Way { name: "forward", words: "the way it flies", along: [1.0, 0.0, 0.0] },
    Way { name: "backward", words: "back where it came from", along: [-1.0, 0.0, 0.0] },
    Way { name: "reflection", words: "the way it bounces", along: [0.0, 0.0, 1.0] },
];

/// The way `name` is, if it is one of the game's own.
pub fn way(name: &str) -> Option<&'static Way> {
    WAYS.iter().find(|w| w.name == name)
}

impl Way {
    /// `v`, of a source that sends along x, turned this way.
    pub fn turned(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        match self.along {
            [_, _, k] if k != 0.0 => [-k * z, y, k * x],
            [k, ..] => [k * x, k * y, z],
        }
    }
}

#[derive(Clone, Debug)]
pub struct Effect {
    pub locations: Vec<String>,
    pub loop_start_event: i16,
    pub looping_sound: TagId,
    pub events: Vec<Event>,
}

impl Effect {
    /// Each event's start and end in seconds when the events run in order,
    /// each after the one before it ends, its delay first (the engine's
    /// next-event step `0x179190`), at the middle of every bound. A
    /// skipped event (its skip fraction) is not modelled: every event runs.
    pub fn timeline(&self) -> Vec<[f32; 2]> {
        let mut t = 0.0f32;
        self.events
            .iter()
            .map(|e| {
                let start = t + e.delay_mid();
                let end = start + e.duration_mid();
                t = end;
                [start, end]
            })
            .collect()
    }

    /// The way `system` goes, where its location is one of the game's own.
    pub fn way(&self, system: &System) -> Option<&'static Way> {
        way(self.locations.get(usize::try_from(system.location).ok()?)?)
    }

    /// The timeline's length in seconds (at least a tick).
    pub fn length(&self) -> f32 {
        self.timeline()
            .last()
            .map_or(0.0, |[_, e]| *e)
            .max(1.0 / 30.0)
    }
}

fn systems(m: &dyn Bytes, at: u32, field: u32, parent: &[(u32, u32)]) -> Vec<System> {
    let (n, a) = block(m, at + field, 0x38);
    (0..n)
        .map(|i| {
            let s = a + i * 0x38;
            let mut element = parent.to_vec();
            element.push((field, i));
            let (en, ea) = block(m, s + 0x30, 0xb8);
            let emitters = (0..en)
                .map(|j| {
                    let e = ea + j * 0xb8;
                    let mut el = element.clone();
                    el.push((0x30, j));
                    Emitter {
                        index: j,
                        movement: tag_at(m, e),
                        shape: u32_at(m, e + 0x78),
                        offset: floats(m, e + 0x9c),
                        direction: floats(m, e + 0xa8),
                        props: EMITTER_PROPS
                            .iter()
                            .map(|(o, name)| Prop::read(m, e, &el, *o, name))
                            .collect(),
                        element: el,
                    }
                })
                .collect();
            System {
                index: i,
                particle: tag_at(m, s),
                location: u32_at(m, s + 8) as i32,
                environment: u16_at(m, s + 0xe),
                emitters,
                element,
            }
        })
        .collect()
}

/// Read an `effe` whose root is at `root`.
pub fn effect(m: &dyn Bytes, root: u32) -> Effect {
    let (ln, la) = block(m, root + 0xc, 4);
    let locations = (0..ln)
        .map(|i| {
            let id = u32_at(m, la + 4 * i);
            m.string(id).unwrap_or_else(|| format!("{id:#010x}"))
        })
        .collect();
    let (n, a) = block(m, root + 0x14, 0x38);
    let events = (0..n)
        .map(|i| {
            let e = a + i * 0x38;
            let element = vec![(0x14, i)];
            let (pn, pa) = block(m, e + 0x18, 0x38);
            let parts = (0..pn)
                .map(|j| {
                    let p = pa + j * 0x38;
                    Part {
                        index: j,
                        element: vec![(0x14, i), (0x18, j)],
                        group: group_at(m, p + 0x8),
                        reference: tag_at(m, p + 0xc),
                        location: i16_at(m, p + 4),
                        create_in: u16_at(m, p + 2),
                        velocity: floats(m, p + 0x14),
                        cone: f32_at(m, p + 0x1c),
                    }
                })
                .collect();
            Event {
                index: i,
                skip_fraction: f32_at(m, e + 4),
                delay: floats(m, e + 8),
                duration: floats(m, e + 0x10),
                parts,
                beams: block(m, e + 0x20, 0x3c).0,
                accelerations: block(m, e + 0x28, 0x14).0,
                systems: systems(m, e, 0x30, &element),
                element,
            }
        })
        .collect();
    Effect {
        locations,
        loop_start_event: i16_at(m, root + 4),
        looping_sound: tag_at(m, root + 0x1c),
        events,
    }
}

// ---- prt3 ------------------------------------------------------------

/// The particle's curves (`prt3.txt`, the root): each over the particle's
/// life (input 0, its age 0 to 1, as `sim_effects::particle::inputs`
/// reads it).
pub const PARTICLE_PROPS: [(u32, &str); 5] = [
    (0x1c, "Colour"),
    (0x2c, "Alpha"),
    (0x3c, "Size"),
    (0x4c, "Rotation (turns)"),
    (0x5c, "Frame"),
];

/// A shader parameter of the particle: a bitmap, a value, a colour.
#[derive(Clone, Debug)]
pub struct Parameter {
    pub index: u32,
    pub name: String,
    pub bitmap: TagId,
    pub value: f32,
    pub colour: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct Particle {
    pub flags: u16,
    pub first_sequence: i16,
    pub sequence_count: i16,
    pub template: TagId,
    pub parameters: Vec<Parameter>,
    pub props: Vec<Prop>,
    pub collision_effect: TagId,
    pub death_effect: TagId,
    pub systems: Vec<System>,
}

impl Particle {
    pub fn prop(&self, offset: u32) -> Option<&Prop> {
        self.props.iter().find(|p| p.offset == offset)
    }
    /// The first parameter with a bitmap (the sprite the particle draws).
    pub fn sprite(&self) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.bitmap != TagId::NULL)
    }
}

pub fn particle(m: &dyn Bytes, root: u32) -> Particle {
    let (n, a) = block(m, root + 0x14, 0x28);
    let parameters = (0..n)
        .map(|i| {
            let p = a + i * 0x28;
            let id = u32_at(m, p);
            Parameter {
                index: i,
                name: m.string(id).unwrap_or_else(|| format!("{id:#010x}")),
                bitmap: tag_at(m, p + 8),
                value: f32_at(m, p + 0x10),
                colour: floats(m, p + 0x14),
            }
        })
        .collect();
    Particle {
        flags: u16_at(m, root),
        first_sequence: i16_at(m, root + 8),
        sequence_count: i16_at(m, root + 0xa),
        template: tag_at(m, root + 0xc),
        parameters,
        props: PARTICLE_PROPS
            .iter()
            .map(|(o, name)| Prop::read(m, root, &[], *o, name))
            .collect(),
        collision_effect: tag_at(m, root + 0x6c),
        death_effect: tag_at(m, root + 0x74),
        systems: systems(m, root, 0x84, &[]),
    }
}

// ---- deca, sky, lens, ligh -------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Decal {
    pub flags: u16,
    pub kind: u16,
    pub layer: u16,
    pub max_overlapping: u16,
    pub next: TagId,
    pub radius: [f32; 2],
    pub colour_lower: [f32; 3],
    pub colour_upper: [f32; 3],
    pub lifetime: [f32; 2],
    pub decay: [f32; 2],
    pub bitmap: TagId,
    pub sprite_extent: f32,
}

pub fn decal(m: &dyn Bytes, root: u32) -> Decal {
    Decal {
        flags: u16_at(m, root),
        kind: u16_at(m, root + 2),
        layer: u16_at(m, root + 4),
        max_overlapping: u16_at(m, root + 6),
        next: tag_at(m, root + 8),
        radius: floats(m, root + 0x10),
        colour_lower: floats(m, root + 0x1c),
        colour_upper: floats(m, root + 0x28),
        lifetime: floats(m, root + 0x34),
        decay: floats(m, root + 0x3c),
        bitmap: tag_at(m, root + 0x88),
        sprite_extent: f32_at(m, root + 0xa4),
    }
}

impl Decal {
    /// The decal's opacity `t` seconds after it is placed at the middle of
    /// its bounds: whole for its lifetime, then a straight fade over its
    /// decay time (**S**: the fade's shape is not traced).
    pub fn opacity(&self, t: f32) -> f32 {
        let life = mid(self.lifetime);
        let decay = mid(self.decay);
        if t <= life {
            1.0
        } else if decay <= 0.0 {
            0.0
        } else {
            (1.0 - (t - life) / decay).clamp(0.0, 1.0)
        }
    }
}

/// A fog element of the sky.
#[derive(Clone, Debug, PartialEq)]
pub struct Fog {
    pub field: u32,
    pub colour: [f32; 3],
    pub max_density: f32,
    pub start: f32,
    pub opaque: f32,
}

/// A sky light: direction and its first parameter element.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyLight {
    pub index: u32,
    pub yaw: f32,
    pub pitch: f32,
    pub lens_flare: TagId,
    pub colour: Option<[f32; 3]>,
    pub power: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    pub model: TagId,
    pub model_scale: f32,
    pub indoor_ambient: [f32; 3],
    pub fallback: [f32; 3],
    pub clear: [f32; 3],
    pub fogs: Vec<Fog>,
    pub lights: Vec<SkyLight>,
    pub bitmaps: Vec<TagId>,
    pub rotation: f32,
}

pub fn sky(m: &dyn Bytes, root: u32) -> Sky {
    let fog = |field: u32| {
        let (n, a) = block(m, root + field, 0x18);
        (n > 0).then(|| Fog {
            field,
            colour: floats(m, a),
            max_density: f32_at(m, a + 0xc),
            start: f32_at(m, a + 0x10),
            opaque: f32_at(m, a + 0x14),
        })
    };
    let (ln, la) = block(m, root + 0x78, 0x34);
    let lights = (0..ln)
        .map(|i| {
            let l = la + i * 0x34;
            let (pn, pa) = block(m, l + 0x2c, 0x28);
            SkyLight {
                index: i,
                yaw: f32_at(m, l + 0xc),
                pitch: f32_at(m, l + 0x10),
                lens_flare: tag_at(m, l + 0x14),
                colour: (pn > 0).then(|| floats(m, pa + 8)),
                power: (pn > 0).then(|| f32_at(m, pa + 0x14)),
            }
        })
        .collect();
    let (bn, ba) = block(m, root + 0x1c, 0xc);
    Sky {
        model: tag_at(m, root),
        model_scale: f32_at(m, root + 0x14),
        indoor_ambient: floats(m, root + 0x24),
        fallback: floats(m, root + 0x34),
        clear: floats(m, root + 0xa0),
        fogs: [0x48, 0x50].into_iter().filter_map(fog).collect(),
        lights,
        bitmaps: (0..bn).map(|i| tag_at(m, ba + i * 0xc)).collect(),
        rotation: f32_at(m, root + 0x80),
    }
}

/// A lens flare reflection.
#[derive(Clone, Debug, PartialEq)]
pub struct Reflection {
    pub index: u32,
    pub bitmap_index: u32,
    pub position: f32,
    pub radius: [f32; 2],
    pub brightness: [f32; 2],
    pub tint: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    pub falloff_angle: f32,
    pub cutoff_angle: f32,
    pub occlusion_radius: f32,
    pub near_fade: f32,
    pub far_fade: f32,
    pub bitmap: TagId,
    pub reflections: Vec<Reflection>,
}

pub fn lens(m: &dyn Bytes, root: u32) -> Lens {
    let (n, a) = block(m, root + 0x40, 0x30);
    Lens {
        falloff_angle: f32_at(m, root),
        cutoff_angle: f32_at(m, root + 4),
        occlusion_radius: f32_at(m, root + 0x10),
        near_fade: f32_at(m, root + 0x18),
        far_fade: f32_at(m, root + 0x1c),
        bitmap: tag_at(m, root + 0x20),
        reflections: (0..n)
            .map(|i| {
                let r = a + i * 0x30;
                Reflection {
                    index: i,
                    bitmap_index: u32_at(m, r + 4),
                    position: f32_at(m, r + 8),
                    radius: floats(m, r + 0x10),
                    brightness: floats(m, r + 0x18),
                    tint: floats(m, r + 0x24),
                }
            })
            .collect(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub kind: u16,
    pub radius: f32,
    pub near_width: f32,
    pub height_stretch: f32,
    pub field_of_view: f32,
    pub falloff_distance: f32,
    pub cutoff_distance: f32,
    pub diffuse: [[f32; 3]; 2],
    pub specular: [[f32; 3]; 2],
    pub brightness: [f32; 2],
    pub bitmap: TagId,
    pub lens_flare: TagId,
    pub duration: f32,
}

pub fn light(m: &dyn Bytes, root: u32) -> Light {
    Light {
        kind: u16_at(m, root + 4),
        radius: f32_at(m, root + 0x18),
        near_width: f32_at(m, root + 0x20),
        height_stretch: f32_at(m, root + 0x24),
        field_of_view: f32_at(m, root + 0x28),
        falloff_distance: f32_at(m, root + 0x2c),
        cutoff_distance: f32_at(m, root + 0x30),
        specular: [floats(m, root + 0x40), floats(m, root + 0x4c)],
        diffuse: [floats(m, root + 0x58), floats(m, root + 0x64)],
        brightness: floats(m, root + 0x70),
        bitmap: tag_at(m, root + 0x78),
        lens_flare: tag_at(m, root + 0x90),
        duration: f32_at(m, root + 0xb0),
    }
}

/// The light kinds (`ligh.txt`'s enum).
pub const LIGHT_KINDS: [&str; 4] = ["sphere", "orthogonal", "frustum", "pyramid"];

// ---- the scenario's placed decals ------------------------------------

/// A decal placed in the level (`scnr.txt`, `decals` and `decal_palette`).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub index: u32,
    /// Its palette entry and the `deca` it names (none past the palette).
    pub palette: i16,
    pub decal: TagId,
    /// Yaw and pitch as stored, -127 to 127 for a half turn either way.
    pub yaw: i8,
    pub pitch: i8,
    pub position: [f32; 3],
}

impl Placed {
    /// The surface normal the decal faces, from its yaw and pitch (**S**:
    /// a byte of -127..127 read as -pi..pi).
    pub fn normal(&self) -> [f32; 3] {
        let to = |v: i8| f32::from(v) / 127.0 * std::f32::consts::PI;
        let (y, p) = (to(self.yaw), to(self.pitch));
        [y.cos() * p.cos(), y.sin() * p.cos(), p.sin()]
    }
}

/// The scenario's offsets of the two blocks.
pub const SCNR_DECALS: u32 = 0x138;
pub const SCNR_DECAL_PALETTE: u32 = 0x140;

pub fn placed_decals(m: &dyn Bytes, root: u32) -> Vec<Placed> {
    let (pn, pa) = block(m, root + SCNR_DECAL_PALETTE, 8);
    let palette: Vec<TagId> = (0..pn).map(|i| tag_at(m, pa + i * 8)).collect();
    let (n, a) = block(m, root + SCNR_DECALS, 0x10);
    (0..n)
        .map(|i| {
            let d = a + i * 0x10;
            let palette_index = i16_at(m, d);
            let b = m.bytes(d + 2, 2).unwrap_or_else(|| vec![0, 0]);
            Placed {
                index: i,
                palette: palette_index,
                decal: usize::try_from(palette_index)
                    .ok()
                    .and_then(|k| palette.get(k).copied())
                    .unwrap_or(TagId::NULL),
                yaw: b[0] as i8,
                pitch: b[1] as i8,
                position: floats(m, d + 4),
            }
        })
        .collect()
}

/// The open scenario's placed decals, from the tag document.
pub fn level_decals(doc: &TagDoc) -> Vec<Placed> {
    let Some(s) = doc.tags().iter().find(|t| t.group == SCNR && t.size != 0) else {
        return Vec::new();
    };
    placed_decals(&DocBytes { doc, tag: s.id }, s.address)
}

// ---- one read for every group ----------------------------------------

/// A tag of a modelled group, read.
#[derive(Clone, Debug)]
pub enum Read {
    Effect(Effect),
    Particle(Particle),
    Decal(Decal),
    Sky(Sky),
    Lens(Lens),
    Light(Light),
}

/// Read `tag` of the document: its group's model, or why not.
pub fn read(doc: &TagDoc, tag: TagId) -> Result<Read, String> {
    let t = doc.tag(tag).ok_or("no such tag")?;
    let m = DocBytes { doc, tag };
    let root = t.address;
    if m.bytes(root, 4).is_none() {
        return Err(format!("{} has no data in this map", doc.tag_label(tag.0)));
    }
    let g = t.group;
    Ok(match &g.0 {
        b"effe" => Read::Effect(effect(&m, root)),
        b"prt3" => Read::Particle(particle(&m, root)),
        b"deca" => Read::Decal(decal(&m, root)),
        b"sky " => Read::Sky(sky(&m, root)),
        b"lens" => Read::Lens(lens(&m, root)),
        b"ligh" => Read::Light(light(&m, root)),
        _ => {
            return Err(format!(
                "{} tags have no effects view (effe, prt3, deca, sky, lens and ligh do)",
                tags::defs::fourcc_text(g)
            ));
        }
    })
}

// ---- JSON (fx.read) --------------------------------------------------

fn tag_json(label: &dyn Fn(TagId) -> String, id: TagId) -> Value {
    if id == TagId::NULL {
        Value::Null
    } else {
        json!(label(id))
    }
}

fn systems_json(label: &dyn Fn(TagId) -> String, systems: &[System]) -> Value {
    Value::Array(
        systems
            .iter()
            .map(|s| {
                json!({
                    "index": s.index,
                    "particle": tag_json(label, s.particle),
                    "location": s.location,
                    "environment": s.environment,
                    "emitters": s.emitters.iter().map(|e| json!({
                        "index": e.index,
                        "movement": tag_json(label, e.movement),
                        "shape": e.shape,
                        "shape_name": shape_name(e.shape),
                        "offset": e.offset,
                        "direction": e.direction,
                        "properties": e.props.iter().map(Prop::json).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// The model as `fx.read` answers it; `label` names a tag (`group:name`).
pub fn json(read: &Read, label: &dyn Fn(TagId) -> String) -> Value {
    match read {
        Read::Effect(e) => {
            let timeline = e.timeline();
            json!({
                "kind": "effect",
                "locations": e.locations,
                "loop_start_event": e.loop_start_event,
                "looping_sound": tag_json(label, e.looping_sound),
                "length": e.length(),
                "events": e.events.iter().zip(&timeline).map(|(ev, [start, end])| json!({
                    "index": ev.index,
                    "start": start,
                    "end": end,
                    "skip_fraction": ev.skip_fraction,
                    "delay_bounds": ev.delay,
                    "duration_bounds": ev.duration,
                    "beams": ev.beams,
                    "accelerations": ev.accelerations,
                    "parts": ev.parts.iter().map(|p| json!({
                        "index": p.index,
                        "type": tags::defs::fourcc_text(p.group),
                        "tag": tag_json(label, p.reference),
                        "location": p.location,
                        "create_in": p.create_in,
                        "velocity_bounds": p.velocity,
                        "cone_angle": p.cone,
                        "path": path(&p.element, 0xc),
                    })).collect::<Vec<_>>(),
                    "particle_systems": systems_json(label, &ev.systems),
                })).collect::<Vec<_>>(),
            })
        }
        Read::Particle(p) => json!({
            "kind": "particle",
            "flags": p.flags,
            "first_sequence": p.first_sequence,
            "sequence_count": p.sequence_count,
            "shader_template": tag_json(label, p.template),
            "parameters": p.parameters.iter().map(|x| json!({
                "index": x.index,
                "name": x.name,
                "bitmap": tag_json(label, x.bitmap),
                "value": x.value,
                "colour": x.colour,
            })).collect::<Vec<_>>(),
            "properties": p.props.iter().map(Prop::json).collect::<Vec<_>>(),
            "collision_effect": tag_json(label, p.collision_effect),
            "death_effect": tag_json(label, p.death_effect),
            "particle_systems": systems_json(label, &p.systems),
        }),
        Read::Decal(d) => json!({
            "kind": "decal",
            "flags": d.flags,
            "type": d.kind,
            "layer": d.layer,
            "max_overlapping": d.max_overlapping,
            "next_decal": tag_json(label, d.next),
            "radius": d.radius,
            "colour_lower": d.colour_lower,
            "colour_upper": d.colour_upper,
            "lifetime_bounds": d.lifetime,
            "decay_time_bounds": d.decay,
            "bitmap": tag_json(label, d.bitmap),
            "maximum_sprite_extent": d.sprite_extent,
        }),
        Read::Sky(s) => json!({
            "kind": "sky",
            "model": tag_json(label, s.model),
            "model_scale": s.model_scale,
            "indoor_ambient_color": s.indoor_ambient,
            "fallback_color": s.fallback,
            "clear_color": s.clear,
            "rotation": s.rotation,
            "fog": s.fogs.iter().map(|f| json!({
                "block": if f.field == 0x48 { "fog_a" } else { "fog_b" },
                "color": f.colour,
                "max_density": f.max_density,
                "start_distance": f.start,
                "opaque_distance": f.opaque,
            })).collect::<Vec<_>>(),
            "lights": s.lights.iter().map(|l| json!({
                "index": l.index,
                "yaw": l.yaw,
                "pitch": l.pitch,
                "direction": preview::sun_direction(l.yaw, l.pitch),
                "lens_flare": tag_json(label, l.lens_flare),
                "color": l.colour,
                "power": l.power,
            })).collect::<Vec<_>>(),
            "bitmaps": s.bitmaps.iter().map(|b| tag_json(label, *b)).collect::<Vec<_>>(),
        }),
        Read::Lens(l) => json!({
            "kind": "lens_flare",
            "falloff_angle": l.falloff_angle,
            "cutoff_angle": l.cutoff_angle,
            "occlusion_radius": l.occlusion_radius,
            "near_fade_distance": l.near_fade,
            "far_fade_distance": l.far_fade,
            "bitmap": tag_json(label, l.bitmap),
            "reflections": l.reflections.iter().map(|r| json!({
                "index": r.index,
                "bitmap_index": r.bitmap_index,
                "position": r.position,
                "radius_bounds": r.radius,
                "brightness_bounds": r.brightness,
                "tint_colour": r.tint,
            })).collect::<Vec<_>>(),
        }),
        Read::Light(l) => json!({
            "kind": "light",
            "shape": LIGHT_KINDS.get(usize::from(l.kind)).copied(),
            "radius": l.radius,
            "near_width": l.near_width,
            "height_stretch": l.height_stretch,
            "field_of_view": l.field_of_view,
            "falloff_distance": l.falloff_distance,
            "cutoff_distance": l.cutoff_distance,
            "diffuse_colour": l.diffuse,
            "specular_colour": l.specular,
            "brightness": l.brightness,
            "bitmap": tag_json(label, l.bitmap),
            "lens_flare": tag_json(label, l.lens_flare),
            "duration": l.duration,
        }),
    }
}

#[cfg(test)]
mod tests;
