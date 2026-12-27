//! The light the game gives an object over a level's floor (`0x000d4080`),
//! from what the floor under it holds and the map's own tags, for a host
//! with no game (docs/engine/native-render/objects/native-objects-host.md,
//! "The light over a floor").
//!
//! ```text
//!  scnr +0x338, else matg +0x180 ─> gldf ─> the last variable that names
//!                                           the object's kind
//!  the floor's three texels ──────────────────────┴─> HostLight
//! ```
//!
//! Every retail map names a `gldf` in its globals, so [`LightRules`] is what
//! retail's objects are lit by. The built-in rule is for a map with none.
//! It is the game's sum and not its registers' last bit.
use std::io::{Read, Seek};

use engine::render::object_lighting::light::{HALO1_MARKER, halo1};
use map::{FourCC, Map, TagId};
use tags::effects::function::{Function, Tables};

use crate::Opened;
use crate::host::ObjectLight;

/// What the game samples of the floor under an object. Colours are as they
/// are stored, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorTexels {
    /// The lightmap page's texel.
    pub page: [f32; 3],
    /// The base map's.
    pub base: [f32; 3],
    /// The lighting vector: toward the light, longer the more of the light
    /// comes from one way. All zero for a floor that has none, which the
    /// game takes for straight up (`0x000d1f51`).
    pub way: [f32; 3],
}

/// How an object's shadow falls (`+0xc`, `+0x1c` of its light).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast {
    /// The way it falls: from the light down.
    pub direction: [f32; 3],
    /// How dark it is, 0 to 1. A dark floor's is faint.
    pub strength: f32,
}

/// A placed object's light, and its shadow where the light says how it
/// falls. With none it falls along the first light at full strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostLight {
    pub light: ObjectLight,
    pub cast: Option<Cast>,
}

impl From<ObjectLight> for HostLight {
    fn from(light: ObjectLight) -> Self {
        Self { light, cast: None }
    }
}

/// The least and the most a colour is held to.
type Held = [[f32; 3]; 2];

/// One lighting variable of a `gldf` (0x90 bytes).
#[derive(Clone, Debug, PartialEq)]
struct Variable {
    /// Bit 0 for every kind, else bit `kind + 1`.
    kinds: u32,
    /// Added to the lightmap's texel.
    offset: f32,
    primary: Held,
    /// The first light comes no nearer to straight up than this, degrees.
    from_up: f32,
    /// How much of it there is by the lighting vector's length.
    primary_by: Option<Function>,
    secondary: Held,
    /// What the floor's own colour is held to.
    floor: Held,
    /// How far round the second light is turned, degrees.
    turned: f32,
    secondary_by: Option<Function>,
    ambient: Held,
    /// How much light is around it by the texel's brightness.
    ambient_by: Option<Function>,
    /// The shadow's strength by twice the texel's brightness.
    shadow_by: Option<Function>,
}

/// The bytes of a [`Variable`].
const VARIABLE: u32 = 0x90;

/// What lights a map's objects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightRules {
    variables: Vec<Variable>,
    /// A converted Halo 1 level: Halo 1's own rule (`0x91660`).
    halo1: bool,
}

impl LightRules {
    /// The rules of the map in `o`. `Err` says why a map that names a `gldf`
    /// has none that reads.
    pub fn read(o: &mut Opened) -> Result<Self, String> {
        Self::of(&mut o.map, &o.ctx)
    }

    /// The rules of `map`, whose tags are `ctx`: [`Self::read`], for a
    /// caller that draws no object.
    pub fn of<R: Read + Seek>(map: &mut Map<R>, ctx: &tags::object::Context) -> Result<Self, String> {
        let halo1 = marked_halo1(map);
        let bytes = |at: u32, n: u32| ctx.meta.slice(at, u64::from(n)).map_err(|e| format!("the object lighting's tag: {e}"));
        let word = |tag: &map::Tag, offset: u32| {
            let root = tag.location.ok_or("the object lighting's tag has no data")?;
            let b = bytes(root.address + offset, 4)?;
            Ok::<_, String>(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let named = |tag: Option<&map::Tag>, offset| {
            let datum = TagId(word(tag?, offset).ok()?);
            map.tags().iter().find(|t| t.id == datum && datum != TagId::NULL)
        };
        let Some(tag) = named(map.scenario(), 0x33c).or_else(|| named(map.globals(), 0x184)) else {
            return Ok(Self { variables: Vec::new(), halo1 });
        };
        let count = word(tag, 0)?.min(0x100);
        let block = word(tag, 4)?;
        let variables = (0..count)
            .map(|i| Variable::read(bytes(block.wrapping_add(i * VARIABLE), VARIABLE)?, &bytes))
            .collect::<Result<_, _>>()?;
        Ok(Self { variables, halo1 })
    }

    /// The light of an object of `kind` (`obje +0`) over `floor`.
    pub fn over(&self, floor: &FloorTexels, kind: u8) -> HostLight {
        let mut floor = *floor;
        if floor.way == [0.0; 3] {
            floor.way = [0.0, 0.0, 1.0];
        }
        if self.halo1 {
            let own = built_in(&floor, kind);
            let h = halo1(floor.way, floor.base, floor.page);
            let light = ObjectLight {
                ambient: h.ambient,
                primary: h.primary,
                primary_direction: h.primary_direction.unwrap_or(own.light.primary_direction),
                secondary: h.secondary,
                secondary_direction: h.secondary_direction,
            };
            return HostLight { light, ..own };
        }
        let bit = 1u32.wrapping_shl(u32::from(kind) + 1) | 1;
        match self.variables.iter().rfind(|v| v.kinds & bit != 0) {
            Some(variable) => variable.over(&floor),
            None => built_in(&floor, kind),
        }
    }
}

/// Whether `map` is a converted Halo 1 level: the word at its lightmap's
/// `+0x38` (`light::halo1_level`).
fn marked_halo1<R: Read + Seek>(map: &mut Map<R>) -> bool {
    let ltmp = map.tags().iter().filter(|t| t.group == FourCC(*b"ltmp"));
    let at: Vec<u64> = ltmp.filter_map(|t| t.location?.file_offset().ok()).collect();
    at.into_iter().any(|at| map.read_file_range(at + 0x38, 4).is_ok_and(|word| word == HALO1_MARKER.to_le_bytes()))
}

impl Variable {
    /// The variable in `b`, its functions read by `at`.
    fn read<'a>(b: &[u8], at: &impl Fn(u32, u32) -> Result<&'a [u8], String>) -> Result<Self, String> {
        let word = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let float = |o: usize| f32::from_bits(word(o));
        let held = |o: usize| [0, 12].map(|end| [0, 4, 8].map(|c| float(o + end + c)));
        let function = |o: usize| match word(o) {
            0 => Ok::<_, String>(None),
            size => Function::parse(at(word(o + 4), size)?).map(Some).map_err(|e| format!("the object lighting's function at {o:#x}: {e}")),
        };
        Ok(Self {
            kinds: word(0),
            offset: float(4),
            primary: held(8),
            from_up: float(0x20),
            primary_by: function(0x24)?,
            secondary: held(0x2c),
            floor: held(0x44),
            turned: float(0x5c),
            secondary_by: function(0x60)?,
            ambient: held(0x68),
            ambient_by: function(0x80)?,
            shadow_by: function(0x88)?,
        })
    }

    /// `0x000d37f0`.
    fn over(&self, floor: &FloorTexels) -> HostLight {
        let (length, toward) = measured(floor.way);
        let page = floor.page.map(|c| c + self.offset);
        let primary = hold(page, &self.primary);
        let from = off_vertical(toward, self.from_up);
        let (second, ground) = (hold(page, &self.secondary), hold(floor.base, &self.floor));
        let one_way = length * length;
        let bounced = |c: usize| ground[c] * second[c] * one_way * 2.0 + primary[c] * (1.0 - one_way);
        let around = value(&self.ambient_by, brightness(page)) * (0.4 - 0.1 * length) * 1.4;
        let down = toward.map(|v| -v);
        let grey = 0.3 * floor.page[0] + 0.59 * floor.page[1] + 0.11 * floor.page[2];
        HostLight {
            light: ObjectLight {
                ambient: lit(hold(page, &self.ambient), around),
                primary: lit(primary, value(&self.primary_by, length)),
                primary_direction: from.map(|v| -v),
                secondary: lit([0, 1, 2].map(bounced), value(&self.secondary_by, length)),
                secondary_direction: turned(from, self.turned),
            },
            cast: Some(Cast {
                direction: if down[2] > -0.75 { measured([down[0], down[1], -0.75]).1 } else { down },
                strength: value(&self.shadow_by, (2.0 * grey).clamp(0.0, 1.0)),
            }),
        }
    }
}

/// The rule of a map that names no `gldf` for the object's kind
/// (`0x000d41cf`). A biped, a vehicle or a weapon has more light around it on
/// a bright floor.
fn built_in(floor: &FloorTexels, kind: u8) -> HostLight {
    let (length, toward) = measured(floor.way);
    let from = off_vertical(toward, 15.0);
    let page = floor.page;
    let base = floor.base.map(|c| c.clamp(0.25, 0.75));
    let lifted = if kind <= 2 { 0.48 } else { 0.05 };
    let around = (0.4 - 0.1 * length) * (0.7 + lifted * brightness(page));
    let one_way = length * length;
    let bounced = |c: usize| (1.0 - one_way) * page[c] + one_way * (2.0 * base[c] * page[c]).clamp(0.0, 1.0);
    HostLight {
        light: ObjectLight {
            ambient: lit(page, around),
            primary: lit(page, 0.4 + 0.05 * length),
            primary_direction: from.map(|v| -v),
            secondary: lit([0, 1, 2].map(bounced), 0.4 - 0.05 * length),
            secondary_direction: turned(from, 5.0),
        },
        cast: Some(Cast {
            direction: measured([-toward[0], -toward[1], -2.0 * toward[2]]).1,
            strength: 1.0,
        }),
    }
}

/// `colour` as strong as `share`, each channel 0 to 1.
fn lit(colour: [f32; 3], share: f32) -> [f32; 3] {
    colour.map(|c| (c * share).clamp(0.0, 1.0))
}

fn hold(colour: [f32; 3], [least, most]: &Held) -> [f32; 3] {
    [0, 1, 2].map(|c| colour[c].max(least[c]).min(most[c]))
}

fn brightness(colour: [f32; 3]) -> f32 {
    0.299 * colour[0] + 0.587 * colour[1] + 0.114 * colour[2]
}

/// `function` at `x`, over its range where it has one (`0x000d3e4b`).
fn value(function: &Option<Function>, x: f32) -> f32 {
    let Some(function) = function else { return 0.0 };
    let raw = function.evaluate_with(x, 1.0, Tables::engine());
    if function.is_raw_output() {
        return raw;
    }
    let [low, high] = function.range;
    low + (high - low) * raw.clamp(0.0, 1.0)
}

/// The length of `v`, and `v` made one long.
fn measured(v: [f32; 3]) -> (f32, [f32; 3]) {
    let length = v[0].hypot(v[1]).hypot(v[2]);
    (length, if length > 1e-4 { v.map(|c| c / length) } else { v })
}

/// `way`, a unit vector, no nearer to straight up or down than `degrees`
/// (`0x00117c80`).
fn off_vertical(way: [f32; 3], degrees: f32) -> [f32; 3] {
    let limit = degrees.to_radians().cos();
    let z = if way[2].abs() > limit { limit.copysign(way[2]) } else { way[2] };
    let flat = way[0].hypot(way[1]);
    let upright = way[0].abs() < 0.01 && way[1].abs() < 0.01;
    let [x, y] = if upright { [1.0, 0.0] } else { [way[0] / flat, way[1] / flat] };
    let out = (1.0 - z * z).max(0.0).sqrt();
    [x * out, y * out, z]
}

/// `way` turned about up by `degrees`.
fn turned(way: [f32; 3], degrees: f32) -> [f32; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [way[0] * cos - way[1] * sin, way[0] * sin + way[1] * cos, way[2]]
}

#[cfg(test)]
#[path = "object_light_tests.rs"]
mod tests;
