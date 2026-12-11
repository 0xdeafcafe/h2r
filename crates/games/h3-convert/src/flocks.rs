//! Halo 3 flocks and creatures as Halo 2's (docs/games/h3/scenario.md,
//! "Creatures and flocks").
//!
//! Halo 3 splits a flock in three: the scenario's `flocks` element (where the
//! boids come from and go to), a `flck` tag (how they steer) and a `crea`
//! tag (what they are). Halo 2 has no `flck` tag: its scenario's flock
//! element (`scnr+0x350`, `0x84` bytes) holds the steering numbers itself and
//! names the `crea` directly. So a Halo 3 flock becomes one Halo 2 element,
//! the `flck`'s numbers copied into it, and a Halo 3 `crea` becomes a Halo 2
//! `crea` ([`apply_creature`], called by [`crate::objects::convert_object_with`]).
//!
//! The Halo 2 element (read off the retail campaign scenarios of 03a, 03b,
//! 04b, 05a, 05b, 06a, 06b and 07a, which hold 31 flocks; `tag-defs-data`
//! names only the three fields the retail flock step reads):
//!
//! | `+` | Field | Halo 3 |
//! |---|---|---|
//! | `0x00` | `i16` structure BSP (E `0x293b82`) | `bsp_index` |
//! | `0x04` | `i16` bounding trigger volume | `bounding_trigger_volume_index`, remapped ([`volume_elements`]) |
//! | `0x06` | `u16` flags | `hard_boundaries_on_volume` and `flock_initially_stopped` ([`halo2_flags`]); the rest named ([`element_losses`]) |
//! | `0x08` | `f32` ecology margin | `ecology_margin` |
//! | `0x0c` | block of sources, `0x1c` each: position, yaw, pitch, radius, weight | `sources` |
//! | `0x14` | block of sinks, `0x10` each: position, radius | `sinks` |
//! | `0x1c` | `f32` objects a second (E `0x293b30`) | mean of `production_frequency_bounds` |
//! | `0x20` | two `f32` scale | `scale` |
//! | `0x28` | `crea` reference | the `creature_palette_index` entry |
//! | `0x30` | two `i16` boid count; the largest is the most objects (E `0x293bc0`) | `boid_count` |
//! | `0x34` | 19 `f32`, [`Params::halo2`] | the `flck` |
//! | `0x80` | string ID name | `name` |
//!
//! The roles of the `0x34` numbers are named from the order of the same
//! parameters in Halo 3's `flck`, and the retail values bear it out (a
//! perception angle of 2.094 at `+0x50`; throttles at most 1; the
//! neighbourhood radius `0` of the sentinel flocks, which Halo 3's tag says
//! makes a flock cheap; a minimum position radius under the maximum); the
//! Halo 2 flock step that reads them is lifted code, so they are not proved
//! by a read of it.

use h3_map::tag::Struct;
use map::build::Block;

use crate::{Result, invalid};

/// `scnr +0x350`, the flocks block.
pub const FLOCKS: u32 = 0x350;
/// The flock element's size.
pub const FLOCK: usize = 0x84;
/// `scnr +0x108`, the trigger volumes block, and its element's size.
pub const TRIGGER_VOLUMES: u32 = 0x108;
pub const TRIGGER_VOLUME: usize = 0x44;

/// The flock element's fields.
pub mod at {
    pub const BSP: usize = 0x0;
    pub const VOLUME: usize = 0x4;
    pub const FLAGS: usize = 0x6;
    pub const ECOLOGY_MARGIN: usize = 0x8;
    pub const SOURCES: u32 = 0xc;
    pub const SINKS: u32 = 0x14;
    pub const PRODUCTION: usize = 0x1c;
    pub const SCALE: usize = 0x20;
    pub const CREATURE: u32 = 0x28;
    pub const BOIDS: usize = 0x30;
    pub const PARAMS: usize = 0x34;
    pub const NAME: u32 = 0x80;
}

/// One source's size, and one sink's.
pub const SOURCE: usize = 0x1c;
pub const SINK: usize = 0x10;

/// A Halo 3 `flck` tag's numbers, by name (`h3-map` `defs/flck.txt`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    pub forward_scale: f32,
    pub leveling_force_scale: f32,
    pub sink_scale: f32,
    pub average_throttle: f32,
    pub maximum_throttle: f32,
    pub movement_weight_threshold: f32,
    pub danger_radius: f32,
    pub danger_scale: f32,
    pub target_scale: f32,
    pub target_distance: f32,
    pub target_delay_time: f32,
    pub target_kill_chance: f32,
    pub random_offset_scale: f32,
    pub random_offset_period: [f32; 2],
    pub neighborhood_radius: f32,
    pub perception_angle: f32,
    pub avoidance_scale: f32,
    pub avoidance_radius: f32,
    pub alignment_scale: f32,
    pub position_scale: f32,
    pub position_minimum_radius: f32,
    pub position_maximum_radius: f32,
}

impl Params {
    /// The numbers of a decoded `flck`.
    pub fn read(s: &Struct) -> Result<Self> {
        let f = |name: &str| {
            s.float(name)
                .ok_or_else(|| invalid(format!("flck has no {name}")))
        };
        let period = s
            .floats("random_offset_period")
            .and_then(|p| p.get(..2))
            .ok_or_else(|| invalid("flck has no random_offset_period"))?;
        Ok(Self {
            forward_scale: f("forward_scale")?,
            leveling_force_scale: f("leveling_force_scale")?,
            sink_scale: f("sink_scale")?,
            average_throttle: f("average_throttle")?,
            maximum_throttle: f("maximum_throttle")?,
            movement_weight_threshold: f("movement_weight_threshold")?,
            danger_radius: f("danger_radius")?,
            danger_scale: f("danger_scale")?,
            target_scale: f("target_scale")?,
            target_distance: f("target_distance")?,
            target_delay_time: f("target_delay_time")?,
            target_kill_chance: f("target_kill_chance")?,
            random_offset_scale: f("random_offset_scale")?,
            random_offset_period: [period[0], period[1]],
            neighborhood_radius: f("neighborhood_radius")?,
            perception_angle: f("perception_angle")?,
            avoidance_scale: f("avoidance_scale")?,
            avoidance_radius: f("avoidance_radius")?,
            alignment_scale: f("alignment_scale")?,
            position_scale: f("position_scale")?,
            position_minimum_radius: f("position_minimum_radius")?,
            position_maximum_radius: f("position_maximum_radius")?,
        })
    }

    /// The 19 numbers of the Halo 2 element's `+0x34`, in its order.
    pub fn halo2(&self) -> [f32; 19] {
        [
            self.neighborhood_radius,
            self.avoidance_radius,
            self.forward_scale,
            self.alignment_scale,
            self.avoidance_scale,
            self.leveling_force_scale,
            self.sink_scale,
            self.perception_angle,
            self.average_throttle,
            self.maximum_throttle,
            self.position_scale,
            self.position_minimum_radius,
            self.position_maximum_radius,
            self.movement_weight_threshold,
            self.danger_radius,
            self.danger_scale,
            self.random_offset_scale,
            self.random_offset_period[0],
            self.random_offset_period[1],
        ]
    }

    /// What Halo 2's element has no field for, each named when set: the
    /// target numbers (Halo 3's flocks may chase and kill a target).
    pub fn losses(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (name, v) in [
            ("target_scale", self.target_scale),
            ("target_distance", self.target_distance),
            ("target_delay_time", self.target_delay_time),
            ("target_kill_chance", self.target_kill_chance),
        ] {
            if v != 0.0 {
                out.push(format!("{name} {v}: Halo 2's flock has no target to chase"));
            }
        }
        out
    }
}

/// One source of a flock (Halo 3 `sources`, `0x24` each).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlockSource {
    pub flags: u32,
    pub position: [f32; 3],
    /// Yaw and pitch the boids start at.
    pub starting: [f32; 2],
    pub radius: f32,
    pub weight: f32,
    pub bsp: i8,
    pub cluster: i8,
}

/// One flock of the scenario, as Halo 3 holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flock {
    pub name: String,
    /// The `flock_palette` entry (a `flck`), by index.
    pub palette: Option<usize>,
    /// The `creatures_palette` entry (a `crea`), by index.
    pub creature: Option<usize>,
    pub bsp: i16,
    /// The `trigger_volumes` element bounding it, -1 for none.
    pub volume: i16,
    pub flags: u16,
    pub ecology_margin: f32,
    pub sources: Vec<FlockSource>,
    /// Position and radius.
    pub sinks: Vec<[f32; 4]>,
    pub production: [f32; 2],
    pub scale: [f32; 2],
    pub source_scale_to_zero_radius: f32,
    pub sink_scale_to_zero_radius: f32,
    pub boids: [i16; 2],
    pub enemy_flock: i16,
}

/// One trigger volume of the scenario (`trigger_volumes`, `0x44` in both
/// games, the same layout).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Volume {
    pub name: String,
    /// The scenario object the volume is attached to, -1 for the world.
    pub object_name: i16,
    pub node: i16,
    pub node_name: String,
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub position: [f32; 3],
    pub extents: [f32; 3],
}

impl Volume {
    /// Reads a decoded `trigger_volumes` element; `name` reads a string ID
    /// field.
    pub fn read(s: &Struct, name: &dyn Fn(&Struct, &str) -> String) -> Self {
        let v3 = |n: &str| -> [f32; 3] {
            s.floats(n)
                .and_then(|f| f.get(..3))
                .and_then(|f| f.try_into().ok())
                .unwrap_or_default()
        };
        let i = |n: &str| s.int(n).unwrap_or(-1) as i16;
        Self {
            name: name(s, "name"),
            object_name: i("object_name_index"),
            node: i("node_index"),
            node_name: name(s, "node_name"),
            forward: v3("forward"),
            up: v3("up"),
            position: v3("position"),
            extents: v3("extents"),
        }
    }
}

impl Flock {
    /// Reads a decoded `flocks` element; `name` reads a string ID field.
    pub fn read(s: &Struct, name: &dyn Fn(&Struct, &str) -> String) -> Self {
        let index = |n: &str| s.int(n).and_then(|i| usize::try_from(i).ok());
        let pair = |n: &str| -> [f32; 2] {
            s.floats(n)
                .and_then(|f| f.get(..2))
                .and_then(|f| f.try_into().ok())
                .unwrap_or_default()
        };
        let sources = s
            .block("sources")
            .unwrap_or_default()
            .iter()
            .map(|e| FlockSource {
                flags: e.int("source_flags").unwrap_or(0) as u32,
                position: e
                    .floats("position")
                    .and_then(|f| f.get(..3))
                    .and_then(|f| f.try_into().ok())
                    .unwrap_or_default(),
                starting: e
                    .floats("starting")
                    .and_then(|f| f.get(..2))
                    .and_then(|f| f.try_into().ok())
                    .unwrap_or_default(),
                radius: e.float("radius").unwrap_or(0.0),
                weight: e.float("weight").unwrap_or(0.0),
                bsp: e.int("bsp_index").unwrap_or(0) as i8,
                cluster: e.int("cluster_index").unwrap_or(0) as i8,
            })
            .collect();
        let sinks = s
            .block("sinks")
            .unwrap_or_default()
            .iter()
            .map(|e| {
                let p: [f32; 3] = e
                    .floats("position")
                    .and_then(|f| f.get(..3))
                    .and_then(|f| f.try_into().ok())
                    .unwrap_or_default();
                [p[0], p[1], p[2], e.float("radius").unwrap_or(0.0)]
            })
            .collect();
        let boids = match s.get("boid_count") {
            Some(h3_map::tag::Value::Ints(r)) if r.len() >= 2 => [r[0] as i16, r[1] as i16],
            _ => [0, 0],
        };
        Self {
            name: name(s, "name"),
            palette: index("flock_palette_index"),
            creature: index("creature_palette_index"),
            bsp: s.int("bsp_index").unwrap_or(0) as i16,
            volume: s.int("bounding_trigger_volume_index").unwrap_or(-1) as i16,
            flags: s.int("flags").unwrap_or(0) as u16,
            ecology_margin: s.float("ecology_margin").unwrap_or(0.0),
            sources,
            sinks,
            production: pair("production_frequency_bounds"),
            scale: pair("scale"),
            source_scale_to_zero_radius: s.float("source_scale_to_0_radius").unwrap_or(0.0),
            sink_scale_to_zero_radius: s.float("sink_scale_to_0_radius").unwrap_or(0.0),
            boids,
            enemy_flock: s.int("enemy_flock_index").unwrap_or(-1) as i16,
        }
    }
}

fn put3(b: &mut Block, at: usize, v: [f32; 3]) {
    for (k, x) in v.into_iter().enumerate() {
        b.put_f32(at + 4 * k, x);
    }
}

/// A placed scenario object a trigger volume is attached to: where its
/// placement puts it (`Placement::position`, `rotation`), and whether it is
/// of a kind that moves after it is placed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ObjectFrame {
    pub position: [f32; 3],
    /// Yaw, pitch, roll, radians.
    pub rotation: [f32; 3],
    /// A biped, vehicle, weapon, equipment, machine or control: it can leave
    /// its placement.
    pub moves: bool,
}

impl ObjectFrame {
    /// The object's forward, left and up axes in the world: Halo's yaw about
    /// the up axis, then pitch (positive looks up), then roll about the
    /// forward axis.
    pub fn axes(&self) -> [[f32; 3]; 3] {
        let [yaw, pitch, roll] = self.rotation;
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        let forward = [cy * cp, sy * cp, sp];
        let up = [-cr * sp * cy + sr * sy, -cr * sp * sy - sr * cy, cr * cp];
        // left = up x forward
        let left = [
            up[1] * forward[2] - up[2] * forward[1],
            up[2] * forward[0] - up[0] * forward[2],
            up[0] * forward[1] - up[1] * forward[0],
        ];
        [forward, left, up]
    }

    /// `v`, a vector in the object's frame, in the world.
    pub fn vector(&self, v: [f32; 3]) -> [f32; 3] {
        let [f, l, u] = self.axes();
        std::array::from_fn(|k| v[0] * f[k] + v[1] * l[k] + v[2] * u[k])
    }

    /// `v`, a point in the object's frame, in the world.
    pub fn point(&self, v: [f32; 3]) -> [f32; 3] {
        let w = self.vector(v);
        std::array::from_fn(|k| w[k] + self.position[k])
    }

    /// Whether the placement is tilted (pitch or roll not zero).
    pub fn tilted(&self) -> bool {
        self.rotation[1] != 0.0 || self.rotation[2] != 0.0
    }
}

/// The Halo 2 trigger volumes the flocks name, in the order of first use,
/// and for each Halo 3 volume index its Halo 2 index. A volume attached to
/// an object is written in world space: its frame composed with the
/// object's placement (`frame` gives the placement of an object name
/// index), exact while the object stays where it was placed. What that does
/// not carry is named in the returned losses: an object that can move, a
/// volume on one of its nodes (the node's offset in the model is not
/// applied), a tilted object (the yaw-pitch-roll order is not proved on a
/// tilted placement) and an object name that names no placement (the
/// stored frame is written as it is).
pub fn volume_elements(
    flocks: &[Flock],
    volumes: &[Volume],
    frame: &dyn Fn(i16) -> Option<ObjectFrame>,
) -> (Vec<Block>, Vec<(i16, i16)>, Vec<String>) {
    let mut out = Vec::new();
    let mut map: Vec<(i16, i16)> = Vec::new();
    let mut losses = Vec::new();
    for f in flocks {
        let Some(v) = usize::try_from(f.volume).ok().and_then(|i| volumes.get(i)) else {
            continue;
        };
        if map.iter().any(|&(from, _)| from == f.volume) {
            continue;
        }
        let mut e = Block::zeroed(TRIGGER_VOLUME);
        if !v.name.is_empty() {
            e.string_id(0, &v.name);
        }
        // Object name and node: the world (-1), the frame in world space.
        e.put_u16(0x4, 0xffff).put_u16(0x6, 0xffff);
        let (mut forward, mut up, mut position) = (v.forward, v.up, v.position);
        // An object name of -1 is no attachment: the volume is in the world
        // as stored, whatever node it names.
        if v.object_name >= 0 {
            match frame(v.object_name) {
                Some(o) => {
                    forward = o.vector(v.forward);
                    up = o.vector(v.up);
                    position = o.point(v.position);
                    if o.moves {
                        losses.push(format!(
                            "trigger volume {:?} is attached to an object that can move: written where the object is placed",
                            v.name
                        ));
                    }
                    if v.node >= 0 || !v.node_name.is_empty() {
                        losses.push(format!(
                            "trigger volume {:?} is attached to node {:?} of its object: written at the object's placement, the node's offset in the model is not applied",
                            v.name, v.node_name
                        ));
                    }
                    if o.tilted() {
                        losses.push(format!(
                            "trigger volume {:?} is attached to a tilted object: composed in yaw, pitch, roll order, not proved on a tilted placement",
                            v.name
                        ));
                    }
                }
                None => losses.push(format!(
                    "trigger volume {:?} is attached to an object name ({}) that names no placed object: written in world space at its stored frame",
                    v.name, v.object_name
                )),
            }
        }
        put3(&mut e, 0xc, forward);
        put3(&mut e, 0x18, up);
        put3(&mut e, 0x24, position);
        put3(&mut e, 0x30, v.extents);
        e.put_u16(0x40, 0xffff);
        map.push((f.volume, out.len() as i16));
        out.push(e);
    }
    (out, map, losses)
}

/// Halo 3's flock flag bits that Halo 2 has: `hard_boundaries_on_volume`
/// (bit 1) and `flock_initially_stopped` (bit 2), which are Halo 2's bits 0
/// and 1 under the same names.
pub const FLAGS_KEPT: u16 = 0x6;

/// A Halo 2 flock's flags from a Halo 3 flock's: bit 1 to bit 0, bit 2 to
/// bit 1.
pub fn halo2_flags(h3: u16) -> u16 {
    (h3 & FLAGS_KEPT) >> 1
}

/// The Halo 3 flock flags Halo 2 has no bit for, named.
pub const FLAG_NAMES: [(u16, &str); 4] = [
    (0x1, "not_initially_created"),
    (0x8, "flock_initially_perched"),
    (0x10, "one_creature_per_source"),
    (0x20, "scared_by_ai"),
];

/// The Halo 2 structure BSP index a flock is written with, given the
/// converted level's `bsps` structure BSPs. Halo 2's flock step runs a flock
/// only when this equals the loaded BSP's index (E `0x293b82`), so an index
/// that names no converted BSP (a negative "none" or "all", or a past-the-end
/// one) would leave the flock dead for the whole level: it is written 0.
pub fn bsp_index(f: &Flock, bsps: usize) -> i16 {
    if usize::try_from(f.bsp).is_ok_and(|b| b < bsps) { f.bsp } else { 0 }
}

/// One Halo 2 flock element. `creature` is the `crea`'s datum, `params` the
/// `flck`'s numbers (zeros with none), `volume` the Halo 2 volume index (-1
/// for none), `bsp` the structure BSP index ([`bsp_index`]).
pub fn element(
    f: &Flock,
    creature: Option<map::TagId>,
    params: Option<&Params>,
    volume: i16,
    bsp: i16,
) -> Block {
    let mut e = Block::zeroed(FLOCK);
    e.put_u16(at::BSP, bsp as u16);
    e.put_u16(at::VOLUME, volume as u16);
    e.put_u16(at::FLAGS, halo2_flags(f.flags));
    e.put_f32(at::ECOLOGY_MARGIN, f.ecology_margin);
    let sources = f
        .sources
        .iter()
        .map(|s| {
            let mut b = Block::zeroed(SOURCE);
            put3(&mut b, 0, s.position);
            b.put_f32(0xc, s.starting[0])
                .put_f32(0x10, s.starting[1])
                .put_f32(0x14, s.radius)
                .put_f32(0x18, s.weight);
            b
        })
        .collect();
    put_block(&mut e, at::SOURCES, SOURCE, 4, sources);
    let sinks = f
        .sinks
        .iter()
        .map(|s| {
            let mut b = Block::zeroed(SINK);
            put3(&mut b, 0, [s[0], s[1], s[2]]);
            b.put_f32(0xc, s[3]);
            b
        })
        .collect();
    put_block(&mut e, at::SINKS, SINK, 4, sinks);
    e.put_f32(at::PRODUCTION, (f.production[0] + f.production[1]) / 2.0);
    e.put_f32(at::SCALE, f.scale[0])
        .put_f32(at::SCALE + 4, f.scale[1]);
    if let Some(c) = creature {
        e.tag_ref(at::CREATURE, c);
    } else {
        e.put_u32(at::CREATURE as usize, u32::MAX)
            .put_u32(at::CREATURE as usize + 4, u32::MAX);
    }
    e.put_u16(at::BOIDS, f.boids[0] as u16)
        .put_u16(at::BOIDS + 2, f.boids[1] as u16);
    if let Some(p) = params {
        for (k, x) in p.halo2().into_iter().enumerate() {
            e.put_f32(at::PARAMS + 4 * k, x);
        }
    }
    if !f.name.is_empty() {
        e.string_id(at::NAME, &f.name);
    }
    e
}

fn put_block(parent: &mut Block, at: u32, stride: usize, align: u32, elements: Vec<Block>) {
    if elements.is_empty() {
        return;
    }
    let n = elements.len() as u32;
    let mut out = Block::zeroed(n as usize * stride).aligned(align);
    for (i, e) in elements.into_iter().enumerate() {
        out.bytes[i * stride..(i + 1) * stride].copy_from_slice(&e.bytes);
        for mut f in e.fixups {
            f.offset += (i * stride) as u32;
            out.fixups.push(f);
        }
    }
    parent.block(at, n, out);
}

/// What one Halo 2 flock element does not carry of its Halo 3 flock, each
/// named. `volume` is whether its bounding volume was written, `bsp` the
/// index [`bsp_index`] gave it.
pub fn element_losses(f: &Flock, volume: bool, bsp: i16) -> Vec<String> {
    let mut out = Vec::new();
    if f.bsp != bsp {
        out.push(format!(
            "bsp_index {}: names no structure bsp of the converted level, {bsp} is written so the flock runs",
            f.bsp
        ));
    }
    let rest = f.flags & !FLAGS_KEPT;
    if rest != 0 {
        let known = FLAG_NAMES.iter().fold(0, |a, (b, _)| a | b);
        let mut names: Vec<String> =
            FLAG_NAMES.iter().filter(|(bit, _)| rest & bit != 0).map(|&(_, n)| n.to_owned()).collect();
        if rest & !known != 0 {
            names.push(format!("{:#x}", rest & !known));
        }
        out.push(format!("flags {}: Halo 2's flock has no such flag", names.join(", ")));
    }
    if f.production[0] != f.production[1] {
        out.push(format!(
            "production_frequency_bounds {}..{}: Halo 2 has one rate, the mean is written",
            f.production[0], f.production[1]
        ));
    }
    if f.enemy_flock >= 0 {
        out.push(format!(
            "enemy_flock_index {}: Halo 2's flock has no enemy flock",
            f.enemy_flock
        ));
    }
    if f.source_scale_to_zero_radius != 0.0 {
        out.push(format!(
            "source_scale_to_0_radius {}: Halo 2's flock has none",
            f.source_scale_to_zero_radius
        ));
    }
    if f.sink_scale_to_zero_radius != 0.0 {
        out.push(format!(
            "sink_scale_to_0_radius {}: Halo 2's flock has none",
            f.sink_scale_to_zero_radius
        ));
    }
    if f.sources.iter().any(|s| s.flags != 0) {
        out.push("source_flags ground_source: Halo 2's source has no such flag".into());
    }
    if f.sources.iter().any(|s| s.bsp != 0 || s.cluster != 0) {
        out.push("source bsp_index, cluster_index: Halo 2's source names neither".into());
    }
    if f.volume >= 0 && !volume {
        out.push(format!(
            "bounding_trigger_volume_index {}: names no trigger volume, no volume is written",
            f.volume
        ));
    }
    out
}

// ---- creatures ---------------------------------------------------------------

/// `crea` offsets of Halo 2's layout (`tag-defs-data` `defs/crea.txt`).
pub mod crea {
    pub const FLAGS: usize = 0xbc;
    pub const TEAM: usize = 0xc0;
    pub const BLIP: usize = 0xc2;
    pub const TURNING_VELOCITY: usize = 0xc4;
    pub const TURNING_ACCELERATION: usize = 0xc8;
    pub const CASUAL_TURNING: usize = 0xcc;
    pub const AUTOAIM_WIDTH: usize = 0xd0;
    pub const PHYSICS_FLAGS: usize = 0xd4;
    pub const HEIGHT_STANDING: usize = 0xd8;
    pub const HEIGHT_CROUCHING: usize = 0xdc;
    pub const RADIUS: usize = 0xe0;
    pub const MASS: usize = 0xe4;
    pub const LIVING_MATERIAL_NAME: u32 = 0xe8;
    pub const DEAD_MATERIAL_NAME: u32 = 0xec;
    pub const LIVING_MATERIAL_INDEX: usize = 0xf0;
    pub const DEAD_MATERIAL_INDEX: usize = 0xf2;
    pub const DEAD_SPHERES: u32 = 0xf4;
    pub const SPHERES: u32 = 0x104;
    /// The ground numbers, `0x10c` on, in Halo 2's order.
    pub const GROUND: usize = 0x10c;
    /// The flying numbers, `0x13c` on.
    pub const FLYING: usize = 0x13c;
    pub const DESTROY_AFTER_DEATH: usize = 0x178;
    /// A shape element's size, and its radius.
    pub const SHAPE: usize = 0x80;
    pub const SHAPE_RADIUS: usize = 0x2c;
}

/// Halo 3's ground numbers, in the order Halo 2 holds them from `0x10c`.
pub const GROUND_FIELDS: [&str; 12] = [
    "maximum_slope_angle",
    "downhill_falloff_angle",
    "downhill_cutoff_angle",
    "uphill_falloff_angle",
    "uphill_cutoff_angle",
    "downhill_velocity_scale",
    "uphill_velocity_scale",
    "cosine_maximum_slope_angle",
    "negative_sine_downhill_falloff_angle",
    "negative_sine_downhill_cutoff_angle",
    "sine_uphill_falloff_angle",
    "sine_uphill_cutoff_angle",
];

/// Halo 3's flying numbers, in the order Halo 2 holds them from `0x13c`.
pub const FLYING_FIELDS: [&str; 11] = [
    "bank_angle",
    "bank_apply_time",
    "bank_decay_time",
    "pitch_ratio",
    "maximum_velocity",
    "maximum_sidestep_velocity",
    "acceleration",
    "deceleration",
    "angular_velocity_maximum",
    "angular_acceleration_maximum",
    "crouch_velocity_modifier",
];

/// `physics_flags` bit 1, the shape is spherical.
pub const SHAPE_SPHERICAL: u32 = 1 << 1;
/// `physics_flags` bit 7, Halo 3's alone (suppress ground planes on bipeds).
pub const SUPPRESS_GROUND_PLANES: u32 = 1 << 7;
/// Halo 2's last team number with a name (`sentinel`); Halo 3 adds heretic,
/// prophet and guilty after it.
pub const LAST_TEAM: i64 = 5;

/// A Halo 3 `crea`'s numbers, the ones Halo 2's `crea` holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Creature {
    pub flags: u32,
    pub team: i64,
    pub blip: i64,
    pub turning_velocity: f32,
    pub turning_acceleration: f32,
    pub casual_turning: f32,
    pub autoaim_width: f32,
    pub physics_flags: u32,
    pub height_standing: f32,
    pub height_crouching: f32,
    pub radius: f32,
    pub mass: f32,
    pub living_material: String,
    pub dead_material: String,
    pub ground: [f32; 12],
    pub flying: [f32; 11],
    pub destroy_after_death: [f32; 2],
    /// What Halo 2 has no field for and Halo 3 set, each named.
    pub lost: Vec<String>,
}

impl Creature {
    /// Reads a decoded `crea`; `name` reads a string ID field.
    pub fn read(s: &Struct, name: &dyn Fn(&Struct, &str) -> String) -> Result<Self> {
        let f = |n: &str| {
            s.float(n)
                .ok_or_else(|| invalid(format!("crea has no {n}")))
        };
        let i = |n: &str| s.int(n).ok_or_else(|| invalid(format!("crea has no {n}")));
        let mut ground = [0.0; 12];
        for (k, n) in GROUND_FIELDS.iter().enumerate() {
            ground[k] = f(n)?;
        }
        let mut flying = [0.0; 11];
        for (k, n) in FLYING_FIELDS.iter().enumerate() {
            flying[k] = f(n)?;
        }
        let range = s
            .floats("destroy_after_death_time")
            .and_then(|r| r.get(..2))
            .ok_or_else(|| invalid("crea has no destroy_after_death_time"))?;
        let mut c = Self {
            flags: i("creature_flags")? as u32,
            team: i("default_team")?,
            blip: i("motion_sensor_blip_size")?,
            turning_velocity: f("turning_velocity_maximum")?,
            turning_acceleration: f("turning_acceleration_maximum")?,
            casual_turning: f("casual_turning_modifier")?,
            autoaim_width: f("autoaim_width")?,
            physics_flags: i("physics_flags")? as u32,
            height_standing: f("height_standing")?,
            height_crouching: f("height_crouching")?,
            radius: f("radius")?,
            mass: f("mass")?,
            living_material: name(s, "living_global_material_name"),
            dead_material: name(s, "dead_global_material_name"),
            ground,
            flying,
            destroy_after_death: [range[0], range[1]],
            lost: Vec::new(),
        };
        if c.team > LAST_TEAM {
            c.lost.push(format!(
                "default_team {}: Halo 2 has no such team, written as default",
                c.team
            ));
        }
        if c.physics_flags & SUPPRESS_GROUND_PLANES != 0 {
            c.lost.push(
                "physics_flags suppress_ground_planes_on_bipeds: Halo 2 has no such flag".into(),
            );
        }
        let flying_flags = s.int("flying_flags").unwrap_or(0);
        if flying_flags != 0 {
            c.lost.push(format!(
                "flying_flags {flying_flags:#x}: Halo 2's crea has no flying flags"
            ));
        }
        for (n, v) in [
            ("climb_inflection_angle", s.float("climb_inflection_angle")),
            (
                "airborne_reaction_time_scale",
                s.float("airborne_reaction_time_scale"),
            ),
            ("gravity_scale", s.float("gravity_scale")),
        ] {
            // Halo 3's own defaults (gravity 1, the rest 0) are not a loss.
            let normal = if n == "gravity_scale" { 1.0 } else { 0.0 };
            if let Some(v) = v.filter(|&v| v != normal && v != 0.0) {
                c.lost
                    .push(format!("{n} {v}: Halo 2's crea has no such number"));
            }
        }
        for (n, field) in [
            ("impact_damage", "impact_damage"),
            ("impact_shield_damage", "impact_shield_damage"),
        ] {
            if s.tag_ref(field).is_some_and(|r| !r.datum.is_none()) {
                c.lost.push(format!(
                    "{n}: the damage effect is not converted with the creature"
                ));
            }
        }
        if s.block("campaign_metagame_bucket")
            .is_some_and(|b| !b.is_empty())
        {
            c.lost
                .push("campaign_metagame_bucket: Halo 2 has no metagame".into());
        }
        Ok(c)
    }
}

/// One sphere shape of Halo 2's `crea` (`0x80`), as every retail flying
/// creature holds it (the seagull, quadwing, bonehead, sentinel, cmonkey and
/// spacefish of the campaign, 6 of 6): material -1, no mass, friction or
/// restitution, phantom and collision group -1, the shape record's word
/// `0x00800000` at `0x24` and `0x34`, the radius at `0x2c`, and a 3 by 3
/// identity at `0x40`, `0x54` and `0x68`. The runtime pointers (`0x20`,
/// `0x30`) and the stray word at `0x3c` retail wrote are zero here.
fn sphere_shape(radius: f32) -> Block {
    let mut b = Block::zeroed(crea::SHAPE);
    b.put_u16(0x4, 0xffff);
    b.put_u16(0x1e, 0xffff);
    b.put_u32(0x24, 0x0080_0000).put_u32(0x34, 0x0080_0000);
    b.put_f32(crea::SHAPE_RADIUS, radius);
    for at in [0x40, 0x54, 0x68] {
        b.put_f32(at, 1.0);
    }
    b
}

/// The living spheres a spherical creature of `radius` has in Halo 2: two of
/// the radius.
pub fn living_spheres(radius: f32) -> Vec<Block> {
    vec![sphere_shape(radius), sphere_shape(radius)]
}

/// The dead spheres: three, of 1, 1.35 and 1.7 times the radius (every
/// retail flying creature's).
pub fn dead_spheres(radius: f32) -> Vec<Block> {
    [1.0, 1.35, 1.7]
        .into_iter()
        .map(|k| sphere_shape(radius * k))
        .collect()
}

/// Writes `c` into the Halo 2 `crea` root `root` (the object header already
/// set): the numbers and flags (the same bits in both games), the material
/// names and indices (`living`, `dead`: the global material of each name,
/// from [`crate::objects::global_materials`]; `None` for one that names no
/// global material) and, for a spherical creature, the spheres
/// ([`living_spheres`], [`dead_spheres`]). Returns the losses.
pub fn apply_creature(
    root: &mut Block,
    c: &Creature,
    living: Option<(&str, i16)>,
    dead: Option<(&str, i16)>,
) -> Vec<String> {
    let mut lost = c.lost.clone();
    root.put_u32(crea::FLAGS, c.flags & 0x7f);
    if c.flags & !0x7f != 0 {
        lost.push(format!(
            "creature_flags {:#x}: bits Halo 2's crea has none for",
            c.flags & !0x7f
        ));
    }
    root.put_u16(
        crea::TEAM,
        if c.team <= LAST_TEAM {
            c.team as u16
        } else {
            0
        },
    );
    root.put_u16(crea::BLIP, c.blip as u16);
    root.put_f32(crea::TURNING_VELOCITY, c.turning_velocity)
        .put_f32(crea::TURNING_ACCELERATION, c.turning_acceleration)
        .put_f32(crea::CASUAL_TURNING, c.casual_turning)
        .put_f32(crea::AUTOAIM_WIDTH, c.autoaim_width);
    root.put_u32(
        crea::PHYSICS_FLAGS,
        c.physics_flags & !SUPPRESS_GROUND_PLANES,
    );
    root.put_f32(crea::HEIGHT_STANDING, c.height_standing)
        .put_f32(crea::HEIGHT_CROUCHING, c.height_crouching)
        .put_f32(crea::RADIUS, c.radius)
        .put_f32(crea::MASS, c.mass);
    for (k, v) in c.ground.iter().enumerate() {
        root.put_f32(crea::GROUND + 4 * k, *v);
    }
    for (k, v) in c.flying.iter().enumerate() {
        root.put_f32(crea::FLYING + 4 * k, *v);
    }
    root.put_f32(crea::DESTROY_AFTER_DEATH, c.destroy_after_death[0])
        .put_f32(crea::DESTROY_AFTER_DEATH + 4, c.destroy_after_death[1]);
    root.put_u16(crea::LIVING_MATERIAL_INDEX, 0xffff)
        .put_u16(crea::DEAD_MATERIAL_INDEX, 0xffff);
    for (what, at, index_at, material) in [
        (
            "living",
            crea::LIVING_MATERIAL_NAME,
            crea::LIVING_MATERIAL_INDEX,
            living,
        ),
        (
            "dead",
            crea::DEAD_MATERIAL_NAME,
            crea::DEAD_MATERIAL_INDEX,
            dead,
        ),
    ] {
        match material {
            Some((name, index)) => {
                root.string_id(at, name);
                root.put_u16(index_at, index as u16);
            }
            None => {
                let given = if what == "living" {
                    &c.living_material
                } else {
                    &c.dead_material
                };
                if !given.is_empty() {
                    lost.push(format!("{what}_global_material_name {given:?}: names no global material, left unset"));
                }
            }
        }
    }
    if c.physics_flags & SHAPE_SPHERICAL != 0 {
        put_block(
            root,
            crea::DEAD_SPHERES,
            crea::SHAPE,
            16,
            dead_spheres(c.radius),
        );
        put_block(
            root,
            crea::SPHERES,
            crea::SHAPE,
            16,
            living_spheres(c.radius),
        );
    } else {
        lost.push("physics shapes: a creature whose shape is not spherical keeps none (Halo 3's pills are not converted)".into());
    }
    lost
}
