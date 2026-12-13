//! The hover thrusters' effects: Halo 1's `0x36d20` (**E**,
//! docs/games/h1/physics.md, "Vehicle step"), which the hover control
//! (`0x38aaa`) and the flying control (`0x37fd8`, `0x37fe4`) call after
//! their physics. It changes no physics word; each hit is an effect the
//! host plays ([`StepEvent::Effect`]).
//!
//! | Part | Halo 1 | Here |
//! |---|---|---|
//! | the test | `0x36d5b..0x36d7d` | the vehicle's effect (`vehi +0x3ec`) named and the driver's power above 0 |
//! | the markers | `0x8d650` (the host's) | at most 15 `hover thrusters` markers in the world, from [`StepHost::markers`](sim_objects::steps::StepHost::markers) |
//! | the direction | `0xb5350` | [`random_direction`]: the marker's forward turned about a random axis square to it by a random angle |
//! | the ray | `0x1721b0`, flags `0x61` | one unit along the direction from the marker, against the structure ([`World::ray`]) |
//! | the scale | `0x36e22..0x36e7d` | `-forward.z (1 - t)` times the power, at most 1; none at 0 or below |
//! | the effect | `0x112070` (the host's) | at the hit; Halo 1's effect places its `incident`, `normal`, `reflected` and `midpoint` locations from the hit, the surface normal, the reflected direction and the midpoint, the event carries the hit, the incident ray and the normal |
//!
//! The plane's thrusters (`0x37080`, [`plane`]) take the same draws at
//! its `hover thrusters` and `jet thrusters` markers.
//!
//! The random directions draw on Halo 1's linear congruential generator
//! (`seed * 0x19660d + 0x3c6ef35f`, [`next`]) and on the table of 1026
//! unit vectors `0xb5460` fills at start from a geodesic sphere
//! (`0xb8840` with 16 divisions, [`sphere`]). Halo 1 keeps one seed
//! (`0x2e364c`) seeded from the clock; each vehicle keeps its own
//! ([`crate::state::VehicleState::seed`]).

use std::sync::OnceLock;

use sim_core::det::X87;
use sim_objects::steps::{Marker, StepEvent};

use crate::biped::vector::normalize;
use crate::physics::single::rotate;
use crate::physics::{ld, st};
use crate::world::World;

use super::Pieces;

/// The most markers `0x8d650` gives (`0x36d83`).
pub const MOST: usize = 15;
/// `0x36dca`: the angle range `0xb5350` draws from, as pushed: 0 to 15.
/// The routine takes the sine and cosine of it unconverted: radians.
const LOW: f32 = 0.0;
const HIGH: f32 = 15.0;
/// `0x1f0adc`: `1 / 65535`, a draw's high half to `[0, 1]`.
const UNIT: f32 = f32::from_bits(0x3780_0080);
/// The x87 control word of the tick ([`crate::physics`], "Arithmetic").
const CONTROL: u16 = 0x027f;
/// The divisions of the sphere `0xb5460` asks `0xb8840` for.
const DIVISIONS: i32 = 16;

/// The generator's step (`0xb5370`, `0xb53ff`): the seed advanced, and
/// answered.
pub fn next(seed: &mut u32) -> u32 {
    *seed = seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    *seed
}

/// The table `0xb5460` copies to `[0x277698]` (count `[0x27769c]`): the
/// vertices of `0xb8840`'s geodesic sphere of 16 divisions, in the order
/// it makes them.
pub fn sphere() -> &'static [[f32; 3]] {
    static TABLE: OnceLock<Vec<[f32; 3]>> = OnceLock::new();
    TABLE.get_or_init(|| Geodesic::new(DIVISIONS).build())
}

/// `0x1eaf48`: the octahedron's six vertices.
const OCTAHEDRON: [[f32; 3]; 6] =
    [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];
/// `0x1eaf90`: its eight faces, each subdivided in this order (`0xb8926`).
const FACES: [[u16; 3]; 8] = [[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 1], [5, 1, 4], [5, 4, 3], [5, 3, 2], [5, 2, 1]];

/// `0xb8840`'s state: the divisions, the vertices made so far, and the
/// cache of each octahedron edge's first vertex (`0x80` bytes, the key
/// `low * 8 + high`).
struct Geodesic {
    n: i32,
    vertices: Vec<[f32; 3]>,
    count: usize,
    edges: [u16; 64],
}

impl Geodesic {
    /// The allocation of `0xb887b..0xb888f`: `((n - 2)(n - 1) 8) / 2 + 12 n - 6`
    /// vertices, the octahedron's first.
    fn new(n: i32) -> Self {
        let len = (((n - 2) * (n - 1) * 8) / 2 + 12 * n - 6) as usize;
        let mut vertices = vec![[0.0; 3]; len];
        vertices[..6].copy_from_slice(&OCTAHEDRON);
        Geodesic { n, vertices, count: 6, edges: [u16::MAX; 64] }
    }

    fn build(mut self) -> Vec<[f32; 3]> {
        for [a, b, c] in FACES {
            self.face(a, b, c);
        }
        debug_assert_eq!(self.count, self.vertices.len(), "0xb8840 makes every vertex it allocates");
        self.vertices
    }

    /// `0xb8410` (**E**): vertex `k` is `t q + (1 - t) p`, `t = num / den`
    /// rounded to a dword, normalised (`0x11120`).
    fn between(&mut self, k: usize, p: u16, q: u16, num: i32, den: i32) {
        let t = st(f64::from(num) / f64::from(den));
        let s = st(1.0 - ld(t));
        let (p, q, t, s) = (self.vertices[usize::from(p)].map(ld), self.vertices[usize::from(q)].map(ld), ld(t), ld(s));
        let mut v = [st(s * p[0] + t * q[0]), st(t * q[1] + s * p[1]), st(t * q[2] + s * p[2])];
        normalize(&mut v);
        self.vertices[k] = v;
    }

    /// `0xb84b0` (**E**): the vertex `pos` divisions from `a` toward `b` on
    /// their edge: `a` at 0, `b` at `n`; the edge's `n - 1` inner vertices
    /// are made the first time it is asked for, from its lower vertex up.
    fn edge(&mut self, a: u16, b: u16, pos: i32) -> u16 {
        let flip = (a as i16) > (b as i16);
        let (low, high) = if flip { (b, a) } else { (a, b) };
        if pos == 0 {
            return a;
        }
        if pos == self.n {
            return b;
        }
        let key = usize::from(low) * 8 + usize::from(high);
        if self.edges[key] == u16::MAX {
            self.edges[key] = self.count as u16;
            for i in 1..self.n {
                let k = self.count;
                self.count += 1;
                self.between(k, low, high, i, self.n);
            }
        }
        let first = i32::from(self.edges[key]);
        (if flip { first + (self.n - pos) - 1 } else { first + pos - 1 }) as u16
    }

    /// `0xb8580` (**E**): the vertex at `row`, `col` of the face `v0`, `v1`,
    /// `v2` (row 0 the apex `v0`, row `n` the edge `v2..v1`), through the
    /// face's own cache: column 0 on the edge `v0..v2`, the last row on
    /// `v2..v1`, the diagonal on `v0..v1`, and an inner vertex `col / row`
    /// of the way between the row's two edge vertices, its index taken
    /// before them.
    fn at(&mut self, face: [u16; 3], cache: &mut [u16], row: i32, col: i32) -> u16 {
        let [v0, v1, v2] = face;
        let slot = ((self.n + 1) * row + col) as usize;
        if cache[slot] != u16::MAX {
            return cache[slot];
        }
        let v = if col == 0 {
            self.edge(v0, v2, row)
        } else if row == self.n {
            self.edge(v2, v1, col)
        } else if col == row {
            self.edge(v0, v1, row)
        } else {
            let k = self.count;
            self.count += 1;
            let p = self.edge(v0, v2, row);
            let q = self.edge(v0, v1, row);
            self.between(k, p, q, col, row);
            k as u16
        };
        cache[slot] = v;
        v
    }

    /// `0xb8680` (**E**): one octahedron face, row by row; the strips'
    /// indices it writes are not kept, only the order the vertices are
    /// made in.
    fn face(&mut self, v0: u16, v1: u16, v2: u16) {
        let face = [v0, v1, v2];
        let side = (self.n + 1) as usize;
        let mut cache = vec![u16::MAX; side * side];
        for r in 1..=self.n {
            for c in 1..=r {
                self.at(face, &mut cache, r - 1, c - 1);
                self.at(face, &mut cache, r, c - 1);
                self.at(face, &mut cache, r, c);
                if c < r {
                    self.at(face, &mut cache, r - 1, c);
                }
            }
        }
    }
}

/// `0xb5350` (**E**): `forward` turned about a random axis square to it
/// (`forward x v`, `v` a random entry of [`sphere`], normalised) by a
/// random angle from `low` to `high`; `forward` itself when the axis has
/// no length. Draws once, and again for the angle.
pub fn random_direction(forward: [f32; 3], seed: &mut u32, low: f32, high: f32) -> [f32; 3] {
    let table = sphere();
    let draw = next(seed);
    let count = table.len() as i16;
    let index = (((draw >> 16).wrapping_mul(count as i32 as u32)) >> 16) as u16 as i16;
    let v = table[index as usize].map(ld);
    let f = forward.map(ld);
    let mut axis = [st(v[2] * f[1] - v[1] * f[2]), st(v[0] * f[2] - v[2] * f[0]), st(v[1] * f[0] - v[0] * f[1])];
    if !(normalize(&mut axis) > 0.0) {
        return forward;
    }
    let draw = next(seed);
    let x = X87::new(CONTROL);
    let u = x.mul(x.int(i64::from(draw >> 16)), x.load32(UNIT.to_bits()));
    let range = x.sub(x.load32(high.to_bits()), x.load32(low.to_bits()));
    let angle = x.add(x.mul(u, range), x.load32(low.to_bits()));
    let cos = f32::from_bits(x.store32(x.cos(angle)));
    let sin = f32::from_bits(x.store32(x.sin(angle)));
    rotate(forward, axis, sin, cos)
}

/// `0x36d20`: the thrusters' effects for a vehicle whose definition names
/// an effect (`effect`), at its `markers`, with the driver's `power`.
pub fn thrusters(
    effect: bool,
    power: f32,
    markers: &[Marker],
    seed: &mut u32,
    world: &dyn World,
    events: &mut Vec<StepEvent>,
) {
    if !effect || !(ld(power) > 0.0) {
        return;
    }
    for m in markers.iter().take(MOST) {
        let direction = random_direction(m.forward, seed, LOW, HIGH);
        let Some(hit) = world.ray(m.position, direction) else { continue };
        // `0x36e22`: `fchs`, then `(1 - t)` times it, then the power.
        let x = (-ld(m.forward[2]) * (1.0 - ld(hit.t))) * ld(power);
        if !(x > 0.0) {
            continue;
        }
        let scale = if x > 1.0 { 1.0 } else { st(x) };
        events.push(StepEvent::Effect { position: hit.point, forward: direction, normal: hit.surface.normal, scale });
    }
}

/// `0x37098..0x37103`: the plane's markers, its `hover thrusters` (at
/// most 15) and then its `jet thrusters` (at most 16 less those).
pub const PLANE_MOST: usize = 16;
/// `0x3713a`: the angle range of the plane's directions, 0 to 15 degrees
/// in radians (`0x3e860a92`).
const PLANE_HIGH: f32 = f32::from_bits(0x3e86_0a92);
/// `0x1f0b58`, `0x1f0b04`: the ray's length, `word * 6 + 2`.
const PLANE_REACH: f32 = f32::from_bits(0x40c0_0000);
const PLANE_BASE: f32 = f32::from_bits(0x4000_0000);

/// `0x37080` (**E**): the plane's thrusters' effects, called by the plane
/// control at `0x38e7a`. For a definition that names an effect (`vehi
/// +0x3ec`), each `hover thrusters` marker (`hover` of them, at most 15)
/// and then each `jet thrusters` marker (at most 16 in all) casts a ray
/// along its forward turned by up to 15 degrees ([`random_direction`]),
/// `word * 6 + 2` long, `word` the lift word `+0x444` for a hover marker
/// and the thrust word `+0x448` for a jet; a hit plays the effect there at
/// `1 - t` (`0x372d3`, stored), with no power test and no clamp.
#[allow(clippy::too_many_arguments)]
pub fn plane(
    effect: bool,
    hover: &[Marker],
    jet: &[Marker],
    lift: f32,
    thrust: f32,
    seed: &mut u32,
    world: &dyn World,
    events: &mut Vec<StepEvent>,
) {
    if !effect {
        return;
    }
    let hover = &hover[..hover.len().min(MOST)];
    let jet = &jet[..jet.len().min(PLANE_MOST - hover.len())];
    for (i, m) in hover.iter().chain(jet).enumerate() {
        let direction = random_direction(m.forward, seed, LOW, PLANE_HIGH);
        // `0x37156..0x37188`: the word by the marker's group, on the stack.
        let word = if i < hover.len() { lift } else { thrust };
        let reach = ld(word) * ld(PLANE_REACH) + ld(PLANE_BASE);
        let delta = direction.map(|c| st(ld(c) * reach));
        let Some(hit) = world.ray(m.position, delta) else { continue };
        let scale = st(1.0 - ld(hit.t));
        events.push(StepEvent::Effect { position: hit.point, forward: direction, normal: hit.surface.normal, scale });
    }
}

/// [`plane`] with the plane control's pieces.
pub fn run_plane(p: &mut Pieces<'_>) {
    let (lift, thrust) = (p.state.hover, p.state.flight);
    plane(p.tail.effect, p.markers, p.jet_markers, lift, thrust, &mut p.state.seed, &*p.world, &mut *p.events);
}

/// [`thrusters`] with a type control's pieces: the definition's effect,
/// the driver's power, the vehicle's seed and the host's markers.
pub fn run(p: &mut Pieces<'_>) {
    thrusters(p.tail.effect, p.control.power[0], p.markers, &mut p.state.seed, &*p.world, &mut *p.events);
}

#[cfg(test)]
mod tests;
