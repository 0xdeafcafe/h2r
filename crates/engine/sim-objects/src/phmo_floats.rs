//! What a Halo 2 definition floats on, from its physics model
//! (docs/engine/native-render/water.md, "Waves as simulation state").
//!
//! A Halo 2 `obje`, `phmo` and `vehc` carry no water field, so the water
//! values come from the body the physics model describes: its mass, the
//! volume of its shapes (the Havok shapes the tag holds) and their bounds.
//!
//! | Floater | From the `phmo` |
//! |---|---|
//! | `mass` | the sum of the rigid bodies' masses (`+0x3c`) |
//! | `density` | `mass / (volume * WATER_PER_WU3)`, the bodies' mass over the volume of their shapes, against water's 1 (floor [`MIN_DENSITY`]) |
//! | `min`, `max` | the bounds of the heaviest body's shapes, with every body on the same node |
//! | `center_of_mass` | the heaviest body's (`+0x40`) |
//! | drag | the kind's neutral drag ([`crate::object_floats::neutral`]); an item's is a crate's ([`CRATE_DRAG`]) |
//!
//! Units. The tag's lengths are world units, 1 wu = [`METRES_PER_WU`]
//! (3.048 m); its masses are kilograms; water is [`WATER_KG_PER_M3`]
//! (1000). So water weighs [`WATER_PER_WU3`] = 28,316.85 mass per cubic
//! world unit and a body's density is its mass per cubic world unit over
//! that. Halo 1's source gives `mass / density` over its `water_density`
//! (both in the part's own units) and Halo 3's extension carries the same
//! quantity as `water_density`: a body's density against water's 1, which
//! is what [`crate::buoyancy::Floater::density`] is. The retail numbers
//! (docs/engine/notes/2026-12-10-halo-2-phmo-densities.md) are 0.23 for the
//! Warthog, Ghost and every crate, 0.05 for small hand-held objects and
//! 0.35 for the heavy tanks, so each floats.
//!
//! Volumes: a sphere `4/3 pi r^3`, a pill `pi r^2 L + 4/3 pi r^3`, a box
//! `8 hx hy hz`, a convex polyhedron the sum over its planes of
//! `(-w) * face area / 3` (the faces from the planes and vertices the tag
//! stores, the same face rule as `tags::collision::visit_hull_faces`). The
//! shapes' convex radius (Havok's skin) is not added. A list or MOPP is its
//! children; a type 6 shape is its child.
//!
//! The `Halo2Floats` source reads the tag through the definition: the
//! `obje` model reference (`+0x38`), the `hlmt`'s physics model (`+0x24`),
//! then the `phmo` blocks. A definition with no physics model, no mass or
//! no volume (and every biped, whose model is a ragdoll) takes the named
//! neutral default of its kind.

use sim_tags::read::{MAX_ELEMENTS, bytes, f32_at, i16_at, i32_at, u16_at, u32_at};
use sim_tags::{Fault, TagBytes};

use crate::buoyancy::Floater;
use crate::object_floats::{CRATE_DRAG, Definition, FloaterSource, ObjectKind, neutral};

/// A world unit in metres.
pub const METRES_PER_WU: f32 = 3.048;
/// Water's density, kilograms per cubic metre.
pub const WATER_KG_PER_M3: f32 = 1000.0;
/// Water's mass per cubic world unit.
pub const WATER_PER_WU3: f32 = WATER_KG_PER_M3 * METRES_PER_WU * METRES_PER_WU * METRES_PER_WU;
/// The least density given: below it the step's spring over a hand-sized
/// box turns faster than the tick (`w * dt` over 1 for a 0.1 wu box at
/// 30 Hz), so the body would ring. The retail bodies' least is 0.05.
pub const MIN_DENSITY: f32 = 0.05;

/// The root's size.
const ROOT: u32 = 0x110;
/// Deepest list, MOPP or type 6 nesting followed.
const DEPTH: u8 = 6;
/// The tolerance a vertex is taken to lie on a plane, world units.
const ON_PLANE: f32 = 1.0e-3;

/// One convex shape, in its rigid body's space.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Sphere { centre: [f32; 3], radius: f32 },
    Pill { bottom: [f32; 3], top: [f32; 3], radius: f32 },
    /// Rows of `rotation` give `R * local`.
    Box { half: [f32; 3], rotation: [[f32; 3]; 3], translation: [f32; 3] },
    /// A convex polyhedron: vertices and planes `n.p + w <= 0` inside.
    Hull { vertices: Vec<[f32; 3]>, planes: Vec<[f32; 4]> },
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl Shape {
    /// The shape's volume in cubic world units.
    pub fn volume(&self) -> f32 {
        use std::f32::consts::PI;
        match self {
            Shape::Sphere { radius, .. } => 4.0 / 3.0 * PI * radius.powi(3),
            Shape::Pill { bottom, top, radius } => {
                let d = sub(*top, *bottom);
                let length = dot(d, d).sqrt();
                PI * radius * radius * length + 4.0 / 3.0 * PI * radius.powi(3)
            }
            Shape::Box { half, .. } => 8.0 * half[0] * half[1] * half[2],
            Shape::Hull { vertices, planes } => hull_volume(vertices, planes),
        }
    }

    /// The shape's axis-aligned bounds.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        match self {
            Shape::Sphere { centre, radius } => (centre.map(|c| c - radius), centre.map(|c| c + radius)),
            Shape::Pill { bottom, top, radius } => (
                std::array::from_fn(|a| bottom[a].min(top[a]) - radius),
                std::array::from_fn(|a| bottom[a].max(top[a]) + radius),
            ),
            Shape::Box { half, rotation, translation } => {
                let reach: [f32; 3] = std::array::from_fn(|a| (0..3).map(|k| rotation[a][k].abs() * half[k]).sum());
                (
                    std::array::from_fn(|a| translation[a] - reach[a]),
                    std::array::from_fn(|a| translation[a] + reach[a]),
                )
            }
            Shape::Hull { vertices, .. } => {
                let mut lo = [f32::INFINITY; 3];
                let mut hi = [f32::NEG_INFINITY; 3];
                for v in vertices {
                    for a in 0..3 {
                        lo[a] = lo[a].min(v[a]);
                        hi[a] = hi[a].max(v[a]);
                    }
                }
                (lo, hi)
            }
        }
    }
}

/// The volume of a convex polyhedron: the sum over its distinct faces of
/// `(-w) * area / 3`, the plane's signed distance from the origin along its
/// outward normal times the face's area. A hull with no face (or a
/// degenerate one) is its vertices' bounding box.
pub fn hull_volume(vertices: &[[f32; 3]], planes: &[[f32; 4]]) -> f32 {
    let mut seen: Vec<Vec<usize>> = Vec::new();
    let mut volume = 0.0f32;
    for plane in planes {
        let n = [plane[0], plane[1], plane[2]];
        let on: Vec<usize> = (0..vertices.len()).filter(|&i| (dot(n, vertices[i]) + plane[3]).abs() < ON_PLANE).collect();
        if on.len() < 3 || seen.contains(&on) {
            continue;
        }
        let centre: [f32; 3] = std::array::from_fn(|a| on.iter().map(|&i| vertices[i][a]).sum::<f32>() / on.len() as f32);
        // A basis in the plane, the vertices sorted by angle about the
        // centre, the area from the fan about it.
        let reference = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let u = cross(n, reference);
        let len = dot(u, u).sqrt().max(1.0e-12);
        let u = u.map(|c| c / len);
        let w = cross(n, u);
        let mut ring: Vec<[f32; 2]> = on
            .iter()
            .map(|&i| {
                let d = sub(vertices[i], centre);
                [dot(d, u), dot(d, w)]
            })
            .collect();
        ring.sort_by(|a, b| a[1].atan2(a[0]).total_cmp(&b[1].atan2(b[0])));
        let area = 0.5
            * (0..ring.len())
                .map(|k| {
                    let (p, q) = (ring[k], ring[(k + 1) % ring.len()]);
                    p[0] * q[1] - q[0] * p[1]
                })
                .sum::<f32>()
                .abs();
        volume += -plane[3] * area / 3.0;
        seen.push(on);
    }
    if volume > 0.0 && volume.is_finite() {
        return volume;
    }
    let (lo, hi) = Shape::Hull { vertices: vertices.to_vec(), planes: Vec::new() }.bounds();
    let v = (0..3).map(|a| (hi[a] - lo[a]).max(0.0)).product::<f32>();
    if v.is_finite() { v } else { 0.0 }
}

/// A rigid body of the model: its mass, centre of mass, node and the
/// convex shapes its shape reference resolves to.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub node: i16,
    pub mass: f32,
    pub center_of_mass: [f32; 3],
    pub shapes: Vec<Shape>,
}

/// The tag's `mass` and rigid bodies.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub mass: f32,
    pub bodies: Vec<Body>,
}

/// A block's elements: count `+0`, address `+4` at `at` in the root.
fn block(r: &dyn TagBytes, root: &[u8], at: usize, stride: u32) -> Result<Vec<u8>, Fault> {
    let (count, address) = (i32_at(root, at), u32_at(root, at + 4));
    if count <= 0 || address == 0 {
        return Ok(Vec::new());
    }
    if count > MAX_ELEMENTS {
        return Err(Fault::Count { at: address, count });
    }
    bytes(r, address, count as u32 * stride)
}

fn vec3(b: &[u8], o: usize) -> [f32; 3] {
    [f32_at(b, o), f32_at(b, o + 4), f32_at(b, o + 8)]
}

/// The model's blocks, and where each polyhedron's and list's run of the
/// shared blocks starts (the engine consumes them in element order).
struct Blocks {
    spheres: Vec<u8>,
    pills: Vec<u8>,
    boxes: Vec<u8>,
    polyhedra: Vec<u8>,
    four_vectors: Vec<u8>,
    planes: Vec<u8>,
    lists: Vec<u8>,
    children: Vec<u8>,
    mopps: Vec<u8>,
    type6: Vec<u8>,
    /// Per polyhedron: first four-vector group and first plane.
    runs: Vec<(usize, usize)>,
    /// Per list: first child in the shared block.
    child_runs: Vec<usize>,
}

impl Blocks {
    fn read(r: &dyn TagBytes, root: &[u8]) -> Result<Blocks, Fault> {
        let polyhedra = block(r, root, 0x70, 0x100)?;
        let lists = block(r, root, 0x90, 0x38)?;
        let (mut group, mut plane) = (0usize, 0usize);
        let runs = polyhedra
            .chunks_exact(0x100)
            .map(|c| {
                let at = (group, plane);
                if u32_at(c, 0x58) & 0x7fff_ffff > 3 {
                    group += u32_at(c, 0x54) as usize;
                }
                plane += u32_at(c, 0xf8) as usize;
                at
            })
            .collect();
        let mut child = 0usize;
        let child_runs = lists
            .chunks_exact(0x38)
            .map(|c| {
                let at = child;
                if u32_at(c, 0x14) & 0x7fff_ffff > 4 {
                    child += u32_at(c, 0x10) as usize;
                }
                at
            })
            .collect();
        Ok(Blocks {
            spheres: block(r, root, 0x48, 0x80)?,
            pills: block(r, root, 0x58, 0x50)?,
            boxes: block(r, root, 0x60, 0x90)?,
            polyhedra,
            four_vectors: block(r, root, 0x78, 0x30)?,
            planes: block(r, root, 0x80, 0x10)?,
            lists,
            children: block(r, root, 0x98, 8)?,
            mopps: block(r, root, 0xa0, 0x14)?,
            type6: block(r, root, 0x108, 0x20)?,
            runs,
            child_runs,
        })
    }

    /// The convex shapes of the shape reference `{kind, index}`, `None`
    /// for a reference that is not in the blocks.
    fn resolve(&self, kind: u16, index: u16, depth: u8, out: &mut Vec<Shape>) -> Option<()> {
        let i = usize::from(index);
        match kind {
            0 => {
                let c = self.spheres.chunks_exact(0x80).nth(i)?;
                out.push(Shape::Sphere { centre: vec3(c, 0x70), radius: f32_at(c, 0x2c) });
            }
            1 => {
                let c = self.pills.chunks_exact(0x50).nth(i)?;
                out.push(Shape::Pill { bottom: vec3(c, 0x30), top: vec3(c, 0x40), radius: f32_at(c, 0x2c) });
            }
            2 => {
                let c = self.boxes.chunks_exact(0x90).nth(i)?;
                out.push(Shape::Box {
                    half: vec3(c, 0x30),
                    rotation: [vec3(c, 0x50), vec3(c, 0x60), vec3(c, 0x70)],
                    translation: vec3(c, 0x80),
                });
            }
            4 => out.push(self.hull(i)?),
            6 if depth < DEPTH => {
                let c = self.type6.chunks_exact(0x20).nth(i)?;
                self.resolve(u16_at(c, 0xc), u16_at(c, 0xe), depth + 1, out)?;
            }
            0xe if depth < DEPTH => {
                let c = self.lists.chunks_exact(0x38).nth(i)?;
                let count = u32_at(c, 0x10) as usize;
                let shared = u32_at(c, 0x14) & 0x7fff_ffff > 4;
                for k in 0..count {
                    let child = if shared {
                        self.children.chunks_exact(8).nth(self.child_runs[i] + k)?
                    } else {
                        c.get(0x18 + 8 * k..0x20 + 8 * k)?
                    };
                    self.resolve(u16_at(child, 0), u16_at(child, 2), depth + 1, out)?;
                }
            }
            0xf if depth < DEPTH => {
                let c = self.mopps.chunks_exact(0x14).nth(i)?;
                self.resolve(u16_at(c, 0xc), u16_at(c, 0xe), depth + 1, out)?;
            }
            _ => return None,
        }
        Some(())
    }

    fn hull(&self, i: usize) -> Option<Shape> {
        let c = self.polyhedra.chunks_exact(0x100).nth(i)?;
        let (first_group, first_plane) = self.runs[i];
        let groups = u32_at(c, 0x54) as usize;
        let source: &[u8] = if u32_at(c, 0x58) & 0x7fff_ffff > 3 {
            self.four_vectors.get(first_group * 0x30..(first_group + groups) * 0x30)?
        } else {
            c.get(0x60..0x60 + groups * 0x30)?
        };
        let mut vertices: Vec<[f32; 3]> = source
            .chunks_exact(0x30)
            .flat_map(|g| (0..4).map(move |lane| [f32_at(g, lane * 4), f32_at(g, 16 + lane * 4), f32_at(g, 32 + lane * 4)]))
            .collect();
        vertices.truncate(u32_at(c, 0xf0) as usize);
        let count = u32_at(c, 0xf8) as usize;
        let planes = self
            .planes
            .get(first_plane * 0x10..(first_plane + count) * 0x10)?
            .chunks_exact(0x10)
            .map(|q| [f32_at(q, 0), f32_at(q, 4), f32_at(q, 8), f32_at(q, 12)])
            .collect();
        Some(Shape::Hull { vertices, planes })
    }
}

/// Reads the physics model whose data is at `address`.
///
/// A body whose shape reference does not resolve is left out; the model
/// may then hold no body, which is [`floater`]'s `None`.
pub fn read(r: &dyn TagBytes, address: u32) -> Result<Model, Fault> {
    let root = bytes(r, address, ROOT)?;
    let blocks = Blocks::read(r, &root)?;
    let table = block(r, &root, 0x38, 0x90)?;
    let bodies = table
        .chunks_exact(0x90)
        .filter_map(|c| {
            let mut shapes = Vec::new();
            blocks.resolve(u16_at(c, 0x38), u16_at(c, 0x3a), 0, &mut shapes)?;
            Some(Body { node: i16_at(c, 0), mass: f32_at(c, 0x3c), center_of_mass: vec3(c, 0x40), shapes })
        })
        .collect();
    Ok(Model { mass: f32_at(&root, 4), bodies })
}

/// What a physics model floats on, with `drag`: its bodies' mass over the
/// volume of their shapes against water's, in a box of the heaviest
/// body's bounds. `None` for a model with no mass, no volume or no box
/// with a height.
pub fn floater(model: &Model, drag: [f32; 3]) -> Option<Floater> {
    let weighed = || model.bodies.iter().filter(|b| b.mass.is_finite() && b.mass > 0.0);
    let mass: f32 = weighed().map(|b| b.mass).sum();
    let volume: f32 = weighed().flat_map(|b| &b.shapes).map(Shape::volume).filter(|v| v.is_finite()).sum();
    if !(mass > 0.0 && volume > 0.0) {
        return None;
    }
    let heaviest = weighed().max_by(|a, b| a.mass.total_cmp(&b.mass))?;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for body in weighed().filter(|b| b.node == heaviest.node) {
        for (lo, hi) in body.shapes.iter().map(Shape::bounds) {
            for a in 0..3 {
                min[a] = min[a].min(lo[a]);
                max[a] = max[a].max(hi[a]);
            }
        }
    }
    let density = (mass / (volume * WATER_PER_WU3)).max(MIN_DENSITY);
    let f = Floater { mass, density, drag, min, max, center_of_mass: heaviest.center_of_mass };
    f.is_valid().then_some(f)
}

/// The tag located by `datum` in `tags`: its data address, `None` when the
/// slot is empty, stale or of another group.
fn locate(tags: &dyn TagBytes, datum: u32, group: &[u8; 4]) -> Option<u32> {
    if datum == u32::MAX {
        return None;
    }
    let loc = tags.locate(datum as u16).ok()??;
    (loc.datum == datum && &loc.group == group).then_some(loc.address)
}

/// The data address of the `phmo` a definition's model names.
pub fn physics_model_of(def: &Definition<'_>) -> Option<u32> {
    let model = locate(def.tags, (def.word)(0x38), b"hlmt")?;
    let mut word = [0u8; 4];
    def.tags.read(model.checked_add(0x24)?, &mut word).ok()?;
    locate(def.tags, u32::from_le_bytes(word), b"phmo")
}

/// Halo 2's floater source: a vehicle or crate floats on the density and
/// box its physics model gives. Registered in the process's base sources
/// ([`crate::object_floats::registered`]).
pub struct Halo2Floats;

impl FloaterSource for Halo2Floats {
    fn model(&self) -> crate::movement::MovementModel {
        crate::movement::MovementModel::Halo2
    }

    /// A weapon, equipment or garbage lies as a loose body, so it floats as
    /// a crate does. Scenery and machines are fixed.
    fn kinds(&self) -> &'static [ObjectKind] {
        &[ObjectKind::Vehicle, ObjectKind::Biped, ObjectKind::Crate, ObjectKind::Item]
    }

    fn floater(&self, kind: ObjectKind, def: &Definition<'_>) -> Option<Floater> {
        let default = neutral(kind, def);
        // A biped's physics model is its ragdoll: it keeps the biped default.
        if kind == ObjectKind::Biped {
            return Some(default);
        }
        let model = physics_model_of(def).and_then(|at| read(def.tags, at).ok());
        // A lift with no drag would bob for ever.
        let drag = if kind == ObjectKind::Item { CRATE_DRAG } else { default.drag };
        let from_model = model.and_then(|m| floater(&m, drag));
        if from_model.is_none() {
            logging::log_once!(
                debug,
                target: "buoyancy",
                key: format_args!("{} {:#x}", kind.word(), def.datum),
                "{} definition {:#x} has no physics model with a mass and a volume: the neutral default (density {})",
                kind.word(),
                def.datum,
                default.density
            );
        }
        Some(from_model.unwrap_or(default))
    }
}

#[cfg(test)]
mod tests;
