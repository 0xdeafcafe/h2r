//! A Halo 3 physics model's (`phmo`) solid shapes as a Halo 2 collision
//! model, for an object or item whose `hlmt` names a physics model and no
//! collision model (docs/games/h3/objects.md, "Collision from the physics
//! model").
//!
//! Halo 3 keeps the shape of a man cannon, a lift, a hologram and some
//! items only in Havok shapes. Halo 2 shoots, stands on and drives over a
//! `coll`'s BSPs, so each solid shape becomes one convex BSP
//! (`collision_build::build`) in its rigid body's node space:
//!
//! | Halo 3 shape (`defs/phmo.txt`) | Halo 2 |
//! |---|---|
//! | polyhedron (`polyhedra`, its four-vectors) | the hull of its vertices |
//! | box (`boxes`: half extents, rotation columns, translation) | its eight corners' hull |
//! | sphere, pill, multi-sphere | a [`SPHERE_POINTS`]-point polyhedron per sphere end, named |
//! | triangle | a two-sided triangle; an extruded one the prism's hull |
//! | list, mopp | their children, in order |
//! | phantom | not a solid: its child's pieces are a push volume ([`Shapes::phantoms`], [`crate::phantoms`]) |
//!
//! The `coll`'s regions and permutations are the `phmo`'s (`regions`, each
//! permutation's rigid bodies), its nodes the `phmo`'s (else the render
//! model's), its materials the `phmo`'s with each one's global material.
//! A polyhedron's convex radius (Havok's shell round its vertices) is laid
//! on its hull ([`inflate`]): each face's corners move out along the face's
//! normal, so the hull's faces lie where Halo 3's do. A box's half extents
//! already include its convex radius (the radius only rounds its edges
//! inside them), so a box is taken as it is. A polyhedron whose hull cannot
//! be built keeps its core, named with the radius. A shape whose hull does not close, or that the
//! collision compiler refuses, is left out, named; a model left with no
//! solid shape has no collision, named.

use std::f32::consts::PI;
use std::io::{Read, Seek};

use collision_build::Polygon;
use h3_map::TagId as H3Id;
use h3_map::resource::MapSet;
use h3_map::tag::Struct;
use map::FourCC;
use tags::collision::Bsp;
use tags::repo::TagKey;

use crate::objects::{self, CollRegion, Collision, h3_key};
use crate::structure::{block, floats, int};
use crate::{Error, Result, invalid};

/// Halo 3 Havok shape types (`rigid_bodies +0x58`, `list_shapes +0`,
/// `mopps +0x14`; `defs/phmo.txt`).
pub mod shape_type {
    pub const SPHERE: i64 = 0;
    pub const PILL: i64 = 1;
    pub const BOX: i64 = 2;
    pub const TRIANGLE: i64 = 3;
    pub const POLYHEDRON: i64 = 4;
    pub const MULTI_SPHERE: i64 = 5;
    pub const PHANTOM: i64 = 6;
    pub const LIST: i64 = 14;
    pub const MOPP: i64 = 15;
}

/// Rings between a sphere's poles, and points round each ring.
pub const SPHERE_RINGS: usize = 5;
pub const SPHERE_SEGMENTS: usize = 12;
/// The points of one sphere's polyhedron: the poles and the rings.
pub const SPHERE_POINTS: usize = 2 + SPHERE_RINGS * SPHERE_SEGMENTS;

/// The most points one hull is built from (the brute-force hull is cubic
/// in them); a larger shape is left out, named.
pub const MAX_HULL_POINTS: usize = 256;

/// How deep lists and mopps may nest.
pub const MAX_DEPTH: usize = 8;

/// The loss every model whose collision is built here carries, on its
/// `phmo`.
pub const FROM_PHYSICS: &str = "its collision is built from its Halo 3 physics model's solid shapes (one convex BSP per shape), and a crate's Halo 2 physics model is built from that collision (by design: the same solid shapes collide and carry the body; Halo 2 has no separate shape list to convert)";

/// One solid shape in its rigid body's node space.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// The hull's points; a flat piece's three corners in order.
    pub points: Vec<[f32; 3]>,
    /// Index into [`Shapes::materials`], -1 for none.
    pub material: i16,
    /// A lone triangle: one two-sided polygon, not a solid.
    pub flat: bool,
}

/// What [`read_shapes`] reads of a Halo 3 `phmo`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shapes {
    /// Each material's name and its global material's name.
    pub materials: Vec<(String, String)>,
    /// Name, parent, next sibling, first child.
    pub nodes: Vec<(String, i16, i16, i16)>,
    /// Each rigid body's node and solid pieces.
    pub bodies: Vec<(i16, Vec<Piece>)>,
    /// Each region's name, and each permutation's name and rigid bodies.
    pub regions: Vec<(String, Vec<(String, Vec<usize>)>)>,
    /// Each material's phantom type (-1 none).
    pub material_phantoms: Vec<i64>,
    /// The model's phantom types, in its order.
    pub phantom_types: Vec<PhantomTerms>,
    /// The push volumes of each rigid body's shape.
    pub phantoms: Vec<PhantomVolume>,
    /// What the reading leaves out or changes, each named.
    pub losses: Vec<String>,
}

impl Shapes {
    /// Resolve a rigid body's node to the render model's default pose.
    /// The physics and render models can number the same nodes differently.
    pub(crate) fn node_transform(
        &self,
        node: i16,
        model: &h1_assets::models::h1::Model,
        world: &[([[f32; 3]; 3], [f32; 3])],
    ) -> Option<h1_objects::physics::Transform> {
        use h1_objects::physics::Transform;
        if node == -1 {
            return Some(Transform::IDENTITY);
        }
        let i = usize::try_from(node).ok()?;
        let by_name = self.nodes.get(i).and_then(|n| model.nodes.iter().position(|m| m.name == n.0));
        let &(r, t) = world.get(by_name.unwrap_or(i))?;
        Some(Transform { r, t })
    }

    /// A single moving body can have far fewer solid shapes than the BSP
    /// cells cut from its collision mesh. Keep the whole compound or leave
    /// the caller's collision intact. Partial hulls would leave holes.
    pub(crate) fn solid_compound(
        &self,
        model: &h1_assets::models::h1::Model,
        world: &[([[f32; 3]; 3], [f32; 3])],
    ) -> Option<Vec<h1_objects::physics::Hull>> {
        let [(node, pieces)] = self.bodies.as_slice() else { return None };
        if !self.losses.is_empty() || pieces.is_empty() || pieces.len() > h1_objects::physics::MAX_PIECES {
            return None;
        }
        let transform = self.node_transform(*node, model, world)?;
        pieces
            .iter()
            .map(|piece| {
                let (hull, slab) = crate::phantoms::hull_or_slab(piece)?;
                (!slab).then(|| hull.transformed(&transform))
            })
            .collect()
    }
}

/// A Halo 3 phantom type (`phantom_types`, `defs/phmo.txt`): what a push
/// volume does to what enters it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhantomTerms {
    pub flags: u32,
    /// The least and greatest object size it moves.
    pub sizes: [u8; 2],
    pub marker: String,
    pub alignment_marker: String,
    pub hooke: f32,
    pub linear_dead_radius: f32,
    /// Acceleration and greatest velocity towards the centre, along the
    /// axis, along the direction and in orbit.
    pub center: (f32, f32),
    pub axis: (f32, f32),
    pub direction: (f32, f32),
    pub orbit: (f32, f32),
    /// The alignment's Hooke term, acceleration and greatest velocity.
    pub alignment: [f32; 3],
}

/// One phantom shape: the solid pieces of its child shape, in its rigid
/// body's node space. Each piece's material selects its force.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhantomVolume {
    pub node: i16,
    pub pieces: Vec<Piece>,
}

/// What the shape walk counts for [`Shapes::losses`].
#[derive(Debug, Default)]
struct Notes {
    rounded: usize,
    shell: f32,
    /// Each phantom shape met, with the pieces of its child.
    volumes: Vec<Vec<Piece>>,
}

impl Notes {
    fn shell(&mut self, r: f32) {
        if r.is_finite() && r > self.shell {
            self.shell = r;
        }
    }

    fn losses(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.rounded > 0 {
            out.push(format!(
                "{} sphere ends (spheres, pills, multi-spheres) are cut to {SPHERE_POINTS}-point polyhedra inside the sphere (by design: Halo 2's collision holds planes, not spheres; the polyhedron's faces lie within 7% of the radius)",
                self.rounded
            ));
        }
        if self.shell > 0.0 {
            out.push(format!(
                "the convex radius of its polyhedra whose hull cannot be built (up to {:.4}) is left off: the collision lies that far inside Halo 3's shape",
                self.shell
            ));
        }
        out
    }
}

fn float(s: &Struct, name: &str) -> Result<f32> {
    s.float(name).ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

/// A Havok four-vector field: the `vector3` `name` and its `w_<name>`.
fn four(s: &Struct, name: &str) -> Result<[f32; 4]> {
    let v: [f32; 3] = floats(s, name)?;
    Ok([v[0], v[1], v[2], float(s, &format!("w_{name}"))?])
}

/// The shape tables of a `phmo`, indexed as its shape references index them.
#[derive(Debug, Default)]
struct Tables {
    /// Material, centre, radius.
    spheres: Vec<(i16, [f32; 3], f32)>,
    /// Material, bottom, top, radius.
    pills: Vec<(i16, [f32; 3], [f32; 3], f32)>,
    /// Material, half extents, rotation columns, translation, convex radius.
    boxes: Vec<(i16, [f32; 3], [[f32; 3]; 3], [f32; 3], f32)>,
    /// Material, corners, extrusion.
    triangles: Vec<(i16, [[f32; 3]; 3], Option<[f32; 3]>)>,
    /// Material, vertices, convex radius.
    polyhedra: Vec<(i16, Vec<[f32; 3]>, f32)>,
    /// Material, each sphere's centre and radius.
    multi_spheres: Vec<(i16, Vec<([f32; 3], f32)>)>,
    /// Each list's children (shape type, index).
    lists: Vec<Vec<(i64, i64)>>,
    /// Each mopp's child.
    mopps: Vec<(i64, i64)>,
    /// Each phantom's child (shape type, index).
    phantoms: Vec<(i64, i64)>,
}

/// A material's phantom type index. Both -1 and 0xff mean none.
fn phantom_index(e: &Struct) -> Result<i64> {
    let v = int(e, "phantom_type_index")?;
    Ok(if v < 0 || v == 255 { -1 } else { v })
}

fn material(s: &Struct) -> Result<i16> {
    Ok(int(s, "material_index")? as i16)
}

impl Tables {
    fn read(s: &Struct) -> Result<Self> {
        let mut t = Tables::default();
        for e in block(s, "spheres")? {
            t.spheres.push((material(e)?, floats(e, "translation")?, float(e, "radius")?));
        }
        for e in block(s, "pills")? {
            t.pills.push((material(e)?, floats(e, "bottom")?, floats(e, "top")?, float(e, "radius")?));
        }
        for e in block(s, "boxes")? {
            t.boxes.push((
                material(e)?,
                floats(e, "half_extents")?,
                [floats(e, "rotation_i")?, floats(e, "rotation_j")?, floats(e, "rotation_k")?],
                floats(e, "translation")?,
                float(e, "radius")?,
            ));
        }
        for e in block(s, "triangles")? {
            let corners = [floats(e, "point_a")?, floats(e, "point_b")?, floats(e, "point_c")?];
            let extruded = int(e, "is_extruded")? != 0;
            t.triangles.push((material(e)?, corners, if extruded { Some(floats(e, "extrusion")?) } else { None }));
        }
        // A polyhedron's vertices are its run of four-vectors, each holding
        // four vertices' x, then y, then z (Havok's transposed layout); the
        // runs follow one another in the block.
        let fours = block(s, "polyhedron_four_vectors")?;
        let mut at = 0usize;
        for (i, e) in block(s, "polyhedra")?.iter().enumerate() {
            let size = int(e, "four_vectors_size")?;
            let n = int(e, "number_of_vertices")?;
            if size < 0 || n < 0 || n > size * 4 {
                return Err(invalid(format!("polyhedron {i}: {n} vertices in {size} four-vectors")));
            }
            let size = size as usize;
            let rows = fours.get(at..at + size).ok_or_else(|| {
                invalid(format!("polyhedron {i}: four-vectors {at}..{} past the block's {}", at + size, fours.len()))
            })?;
            at += size;
            let mut points = Vec::with_capacity(size * 4);
            for r in rows {
                let (x, y, z) = (four(r, "four_vectors_x")?, four(r, "four_vectors_y")?, four(r, "four_vectors_z")?);
                points.extend((0..4).map(|k| [x[k], y[k], z[k]]));
            }
            points.truncate(n as usize);
            t.polyhedra.push((material(e)?, points, float(e, "radius")?));
        }
        if at != fours.len() {
            return Err(invalid(format!("the polyhedra name {at} four-vectors of the block's {}", fours.len())));
        }
        for e in block(s, "multi_spheres")? {
            let n = int(e, "number_of_spheres")?;
            if !(0..=8).contains(&n) {
                return Err(invalid(format!("a multi-sphere of {n} spheres (8 at most)")));
            }
            let mut spheres = Vec::new();
            for k in 0..n {
                let v = four(e, &format!("sphere_{k}"))?;
                spheres.push(([v[0], v[1], v[2]], v[3]));
            }
            t.multi_spheres.push((material(e)?, spheres));
        }
        // A list's children are its run of `list_shapes`, the runs in order.
        let children = block(s, "list_shapes")?;
        let mut at = 0usize;
        for (i, e) in block(s, "lists")?.iter().enumerate() {
            let n = int(e, "child_shapes_size")?;
            let n = usize::try_from(n).map_err(|_| invalid(format!("list {i}: {n} children")))?;
            let run = children.get(at..at + n).ok_or_else(|| {
                invalid(format!("list {i}: children {at}..{} past the block's {}", at + n, children.len()))
            })?;
            at += n;
            let run: Vec<(i64, i64)> = run
                .iter()
                .map(|c| -> Result<(i64, i64)> { Ok((int(c, "shape_type")?, int(c, "shape_index")?)) })
                .collect::<Result<_>>()?;
            t.lists.push(run);
        }
        if at != children.len() {
            return Err(invalid(format!("the lists name {at} children of the block's {}", children.len())));
        }
        for e in block(s, "mopps")? {
            t.mopps.push((int(e, "shape_type")?, int(e, "shape_index")?));
        }
        for e in block(s, "phantoms")? {
            t.phantoms.push((int(e, "shape_type")?, int(e, "shape_index")?));
        }
        Ok(t)
    }

    /// The solid pieces of shape `index` of type `ty`, appended to `out`.
    fn shape(&self, ty: i64, index: i64, depth: usize, out: &mut Vec<Piece>, notes: &mut Notes) -> Result<()> {
        use shape_type::*;
        if depth > MAX_DEPTH {
            return Err(invalid(format!("shapes nest past {MAX_DEPTH} lists or mopps")));
        }
        let i = usize::try_from(index).map_err(|_| invalid(format!("shape type {ty}: index {index}")))?;
        let missing = |what: &str, len: usize| invalid(format!("{what} {i} of {len}"));
        match ty {
            SPHERE => {
                let (m, c, r) = self.spheres.get(i).ok_or_else(|| missing("sphere", self.spheres.len()))?;
                notes.rounded += 1;
                out.push(Piece { points: sphere_points(*c, *r), material: *m, flat: false });
            }
            PILL => {
                let (m, a, b, r) = self.pills.get(i).ok_or_else(|| missing("pill", self.pills.len()))?;
                notes.rounded += 2;
                let mut points = sphere_points(*a, *r);
                points.extend(sphere_points(*b, *r));
                out.push(Piece { points, material: *m, flat: false });
            }
            BOX => {
                let (m, h, rot, t, _) = self.boxes.get(i).ok_or_else(|| missing("box", self.boxes.len()))?;
                out.push(Piece { points: box_points(*h, rot, *t), material: *m, flat: false });
            }
            TRIANGLE => {
                let (m, c, e) = self.triangles.get(i).ok_or_else(|| missing("triangle", self.triangles.len()))?;
                match e {
                    Some(e) => {
                        let mut points = c.to_vec();
                        points.extend(c.iter().map(|p| [p[0] + e[0], p[1] + e[1], p[2] + e[2]]));
                        out.push(Piece { points, material: *m, flat: false });
                    }
                    None => out.push(Piece { points: c.to_vec(), material: *m, flat: true }),
                }
            }
            POLYHEDRON => {
                let (m, p, r) = self.polyhedra.get(i).ok_or_else(|| missing("polyhedron", self.polyhedra.len()))?;
                let points = match inflate(p, *r) {
                    Some(points) => points,
                    None => {
                        notes.shell(*r);
                        p.clone()
                    }
                };
                out.push(Piece { points, material: *m, flat: false });
            }
            MULTI_SPHERE => {
                let (m, s) = self.multi_spheres.get(i).ok_or_else(|| missing("multi-sphere", self.multi_spheres.len()))?;
                for (c, r) in s {
                    notes.rounded += 1;
                    out.push(Piece { points: sphere_points(*c, *r), material: *m, flat: false });
                }
            }
            PHANTOM => {
                let &(t, k) = self.phantoms.get(i).ok_or_else(|| missing("phantom", self.phantoms.len()))?;
                // Its child's pieces are the volume, not solid: they are
                // kept apart, and the child's rounding is not the solid
                // collision's.
                let (rounded, shell) = (notes.rounded, notes.shell);
                let mut inner = Vec::new();
                self.shape(t, k, depth + 1, &mut inner, notes)?;
                notes.rounded = rounded;
                notes.shell = shell;
                notes.volumes.push(inner);
            }
            LIST => {
                let l = self.lists.get(i).ok_or_else(|| missing("list", self.lists.len()))?;
                for &(t, k) in l {
                    self.shape(t, k, depth + 1, out, notes)?;
                }
            }
            MOPP => {
                let &(t, k) = self.mopps.get(i).ok_or_else(|| missing("mopp", self.mopps.len()))?;
                self.shape(t, k, depth + 1, out, notes)?;
            }
            other => return Err(Error::Unsupported(format!("Havok shape type {other} has no reading"))),
        }
        Ok(())
    }
}

/// The points of a polyhedron's hull with its convex radius `r` laid on:
/// every corner of every face moved out `r` along the face's normal (each
/// such point is on Halo 3's shape, and the hull's faces are its faces
/// moved out `r`). `r` of zero or less is the points as they are; `None`
/// when the hull cannot be built or has too many points.
pub fn inflate(points: &[[f32; 3]], r: f32) -> Option<Vec<[f32; 3]>> {
    if !(r.is_finite() && r > 0.0) {
        return Some(points.to_vec());
    }
    let faces = convex_faces(points).ok()?;
    let mut out: Vec<[f32; 3]> = Vec::new();
    for f in &faces {
        let (a, b, c) = (f.first()?, f.get(1)?, f.get(2)?);
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len <= 0.0 {
            return None;
        }
        for p in f {
            out.push([p[0] + r * n[0] / len, p[1] + r * n[1] / len, p[2] + r * n[2] / len]);
        }
    }
    (out.len() <= MAX_HULL_POINTS).then_some(out)
}

/// The points of a sphere's polyhedron: the poles and [`SPHERE_RINGS`]
/// rings of [`SPHERE_SEGMENTS`], every point on the sphere.
pub fn sphere_points(c: [f32; 3], r: f32) -> Vec<[f32; 3]> {
    let mut p = vec![[c[0], c[1], c[2] + r], [c[0], c[1], c[2] - r]];
    for ring in 1..=SPHERE_RINGS {
        let phi = PI * ring as f32 / (SPHERE_RINGS + 1) as f32;
        let (s, z) = (phi.sin(), phi.cos());
        for seg in 0..SPHERE_SEGMENTS {
            let th = 2.0 * PI * seg as f32 / SPHERE_SEGMENTS as f32;
            p.push([c[0] + r * s * th.cos(), c[1] + r * s * th.sin(), c[2] + r * z]);
        }
    }
    p
}

/// A box's eight corners: `t + sx h.x i + sy h.y j + sz h.z k` for every
/// sign, `rot` the rotation's columns `i, j, k` (Havok's `hkTransform`).
pub fn box_points(h: [f32; 3], rot: &[[f32; 3]; 3], t: [f32; 3]) -> Vec<[f32; 3]> {
    (0..8)
        .map(|c| {
            let s = [
                if c & 1 != 0 { 1.0 } else { -1.0 },
                if c & 2 != 0 { 1.0 } else { -1.0 },
                if c & 4 != 0 { 1.0 } else { -1.0 },
            ];
            std::array::from_fn(|a| t[a] + (0..3).map(|k| s[k] * h[k] * rot[k][a]).sum::<f32>())
        })
        .collect()
}

/// Reads the solid shapes of a Halo 3 `phmo` (its typed root `s`; `name`
/// gives a string id's text).
pub fn read_shapes(s: &Struct, name: &dyn Fn(u32) -> String) -> Result<Shapes> {
    let sid = |e: &Struct, f: &str| -> Result<String> { Ok(name(int(e, f)? as u32)) };
    let mut out = Shapes::default();
    for m in block(s, "materials")? {
        out.materials.push((sid(m, "name")?, sid(m, "global_material_name")?));
        out.material_phantoms.push(phantom_index(m)?);
    }
    for t in block(s, "phantom_types")? {
        let pair = |a: &str, b: &str| -> Result<(f32, f32)> { Ok((float(t, a)?, float(t, b)?)) };
        out.phantom_types.push(PhantomTerms {
            flags: int(t, "flags")? as u32,
            sizes: [int(t, "minimum_size")? as u8, int(t, "maximum_size")? as u8],
            marker: sid(t, "marker_name")?,
            alignment_marker: sid(t, "alignment_marker_name")?,
            hooke: float(t, "hooke_s_law_e")?,
            linear_dead_radius: float(t, "linear_dead_radius")?,
            center: pair("center_acceleration", "center_maximum_velocity")?,
            axis: pair("axis_acceleration", "axis_maximum_velocity")?,
            direction: pair("direction_acceleration", "direction_maximum_velocity")?,
            orbit: pair("orbit_acceleration", "orbit_maximum_velocity")?,
            alignment: [
                float(t, "alignment_hooke_s_law_e")?,
                float(t, "alignment_acceleration")?,
                float(t, "alignment_maximum_velocity")?,
            ],
        });
    }
    for n in block(s, "nodes")? {
        out.nodes.push((
            sid(n, "name")?,
            int(n, "parent_index")? as i16,
            int(n, "sibling_index")? as i16,
            int(n, "child_index")? as i16,
        ));
    }
    let tables = Tables::read(s)?;
    let mut notes = Notes::default();
    for (i, b) in block(s, "rigid_bodies")?.iter().enumerate() {
        let mut pieces = Vec::new();
        tables
            .shape(int(b, "shape_type")?, int(b, "shape_index")?, 0, &mut pieces, &mut notes)
            .map_err(|e| invalid(format!("rigid body {i}: {e}")))?;
        let node = int(b, "node_index")? as i16;
        for pieces in std::mem::take(&mut notes.volumes) {
            out.phantoms.push(PhantomVolume { node, pieces });
        }
        out.bodies.push((node, pieces));
    }
    for g in block(s, "regions")? {
        let mut perms = Vec::new();
        for p in block(g, "permutations")? {
            let mut bodies = Vec::new();
            for r in block(p, "rigid_bodies")? {
                let k = int(r, "rigid_body_index")?;
                match usize::try_from(k) {
                    Ok(k) if k < out.bodies.len() => bodies.push(k),
                    _ => return Err(invalid(format!("a region names rigid body {k} of {}", out.bodies.len()))),
                }
            }
            perms.push((sid(p, "name")?, bodies));
        }
        out.regions.push((sid(g, "name")?, perms));
    }
    out.losses = notes.losses();
    Ok(out)
}

// ---- hulls --------------------------------------------------------------------

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The faces of the convex hull of `points`, each a ring of corners
/// counter-clockwise seen from outside (the winding `collision_build`
/// takes for a solid's faces). An error for fewer than four points, more
/// than [`MAX_HULL_POINTS`], a flat or degenerate set, or faces that do not
/// close.
pub fn convex_faces(points: &[[f32; 3]]) -> Result<Vec<Vec<[f32; 3]>>> {
    let all: Vec<V> = points.iter().map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]).collect();
    if all.iter().any(|p| p.iter().any(|x| !x.is_finite())) {
        return Err(invalid("a hull point is not finite"));
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &all {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let scale = (0..3).map(|a| hi[a] - lo[a]).fold(0.0, f64::max);
    if scale <= 1e-6 {
        return Err(invalid("a hull with no extent"));
    }
    // Weld points closer than a hundred-thousandth of the extent; plane
    // tests take a ten-thousandth.
    let weld = 1e-5 * scale;
    let eps = 1e-4 * scale;
    let mut p: Vec<V> = Vec::new();
    for q in all {
        if !p.iter().any(|x| dot(sub(*x, q), sub(*x, q)) < weld * weld) {
            p.push(q);
        }
    }
    if p.len() < 4 {
        return Err(invalid(format!("a hull of {} distinct points", p.len())));
    }
    if p.len() > MAX_HULL_POINTS {
        return Err(invalid(format!("a hull of {} points, over the {MAX_HULL_POINTS} the conversion builds", p.len())));
    }
    let n = p.len();
    // Every supporting plane through three points: all points on its back.
    let mut faces: Vec<(V, Vec<usize>)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let c = cross(sub(p[j], p[i]), sub(p[k], p[i]));
                let len = dot(c, c).sqrt();
                if len < 1e-9 * scale * scale {
                    continue;
                }
                let mut nrm = [c[0] / len, c[1] / len, c[2] / len];
                let w = -dot(nrm, p[i]);
                let (mut pos, mut neg) = (false, false);
                for q in &p {
                    let d = dot(nrm, *q) + w;
                    pos |= d > eps;
                    neg |= d < -eps;
                    if pos && neg {
                        break;
                    }
                }
                match (pos, neg) {
                    (true, true) => continue,
                    (false, false) => return Err(invalid("a flat hull: every point on one plane")),
                    (true, false) => nrm = [-nrm[0], -nrm[1], -nrm[2]],
                    (false, true) => {}
                }
                let w = -dot(nrm, p[i]);
                let on: Vec<usize> = (0..n).filter(|&q| (dot(nrm, p[q]) + w).abs() <= eps).collect();
                if seen.insert(on.clone()) {
                    faces.push((nrm, on));
                }
            }
        }
    }
    // A face whose points all lie on a larger face is that face again,
    // found through a plane tilted inside the tolerance.
    faces.sort_by_key(|f| std::cmp::Reverse(f.1.len()));
    let mut kept: Vec<(V, Vec<usize>)> = Vec::new();
    for f in faces {
        if !kept.iter().any(|k| f.1.iter().all(|i| k.1.contains(i))) {
            kept.push(f);
        }
    }
    // Each face's ring: the 2D hull of its points in its plane,
    // counter-clockwise about the outward normal.
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for (nrm, on) in &kept {
        let axis = if nrm[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let u = cross(*nrm, axis);
        let ul = dot(u, u).sqrt();
        let u = [u[0] / ul, u[1] / ul, u[2] / ul];
        let v = cross(*nrm, u);
        let uv: Vec<(f64, f64, usize)> = on.iter().map(|&i| (dot(p[i], u), dot(p[i], v), i)).collect();
        let ring = hull_2d(uv, weld);
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    if rings.len() < 4 {
        return Err(invalid(format!("a hull of {} faces", rings.len())));
    }
    // Closed: every directed edge has its reverse in another face.
    let mut edges = std::collections::BTreeSet::new();
    for r in &rings {
        for e in 0..r.len() {
            edges.insert((r[e], r[(e + 1) % r.len()]));
        }
    }
    if let Some((a, b)) = edges.iter().find(|(a, b)| !edges.contains(&(*b, *a))) {
        return Err(invalid(format!("the hull's faces do not close (edge {a}-{b} has one face)")));
    }
    let f = |q: V| [q[0] as f32, q[1] as f32, q[2] as f32];
    Ok(rings.into_iter().map(|r| r.into_iter().map(|i| f(p[i])).collect()).collect())
}

/// Andrew's monotone chain over `(u, v, index)`: the hull's indices
/// counter-clockwise, a point within `tol` of the line past it dropped
/// (collinear, or inside).
fn hull_2d(mut pts: Vec<(f64, f64, usize)>, tol: f64) -> Vec<usize> {
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    if pts.len() < 3 {
        return pts.iter().map(|p| p.2).collect();
    }
    // The turn `o`, `a`, `b` (positive counter-clockwise) as `a`'s distance
    // from the line `o` to `b`.
    let turn = |o: &(f64, f64, usize), a: &(f64, f64, usize), b: &(f64, f64, usize)| {
        let cross = (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
        let len = ((b.0 - o.0).powi(2) + (b.1 - o.1).powi(2)).sqrt();
        if len > 0.0 { cross / len } else { 0.0 }
    };
    let mut lower: Vec<(f64, f64, usize)> = Vec::new();
    for q in &pts {
        while lower.len() >= 2 && turn(&lower[lower.len() - 2], &lower[lower.len() - 1], q) <= tol {
            lower.pop();
        }
        lower.push(*q);
    }
    let mut upper: Vec<(f64, f64, usize)> = Vec::new();
    for q in pts.iter().rev() {
        while upper.len() >= 2 && turn(&upper[upper.len() - 2], &upper[upper.len() - 1], q) <= tol {
            upper.pop();
        }
        upper.push(*q);
    }
    lower.pop();
    upper.pop();
    lower.into_iter().chain(upper).map(|q| q.2).collect()
}

/// One piece as a collision BSP whose surfaces name `material`.
pub fn piece_bsp(p: &Piece, material: u16) -> Result<Bsp> {
    let polygons: Vec<Polygon> = if p.flat {
        vec![Polygon::new(p.points.clone(), material).two_sided()]
    } else {
        convex_faces(&p.points)?.into_iter().map(|f| Polygon::new(f, material)).collect()
    };
    collision_build::build(&polygons)
        .map(|c| c.bsp)
        .map_err(|e| invalid(format!("the collision compiler refuses it: {e}")))
}

/// The collision model of `sh`, the table of each material's global
/// material, and what it leaves out. An error when no shape is left.
pub fn to_collision(sh: &Shapes) -> Result<(Collision, Vec<(String, String)>, Vec<String>)> {
    let mut c = Collision { materials: sh.materials.iter().map(|m| m.0.clone()).collect(), ..Default::default() };
    let table: Vec<(String, String)> = sh.materials.iter().filter(|m| !m.1.is_empty()).cloned().collect();
    let default = c.materials.len() as u16;
    let mut any_none = false;
    let mut losses = sh.losses.clone();
    let mut body_bsps: Vec<Vec<(i16, Bsp)>> = Vec::new();
    for (i, (node, pieces)) in sh.bodies.iter().enumerate() {
        let mut bsps = Vec::new();
        for (k, p) in pieces.iter().enumerate() {
            let mat = match usize::try_from(p.material) {
                Err(_) => {
                    any_none = true;
                    default
                }
                Ok(m) if m < sh.materials.len() => m as u16,
                Ok(m) => {
                    return Err(invalid(format!("rigid body {i}, shape {k}: material {m} of {}", sh.materials.len())));
                }
            };
            match piece_bsp(p, mat) {
                Ok(b) => bsps.push(((*node).max(0), b)),
                Err(e) => losses.push(format!("rigid body {i}, shape {k}: left out of the collision: {e}")),
            }
        }
        body_bsps.push(bsps);
    }
    if any_none {
        c.materials.push(crate::materials::DEFAULT.to_owned());
    }
    let regions: Vec<(String, Vec<(String, Vec<usize>)>)> = if sh.regions.is_empty() {
        vec![("default".to_owned(), vec![("default".to_owned(), (0..sh.bodies.len()).collect())])]
    } else {
        sh.regions.clone()
    };
    for (name, perms) in regions {
        if let Some(b) = perms.iter().flat_map(|p| p.1.iter()).find(|&&b| b >= body_bsps.len()) {
            return Err(invalid(format!("region {name} names rigid body {b} of {}", body_bsps.len())));
        }
        let permutations: Vec<(String, Vec<(i16, Bsp)>)> = perms
            .into_iter()
            .map(|(p, bodies)| (p, bodies.iter().flat_map(|&b| body_bsps[b].iter().cloned()).collect()))
            .collect();
        c.regions.push(CollRegion { name, permutations });
    }
    if c.regions.iter().all(|g| g.permutations.iter().all(|p| p.1.is_empty())) {
        let why = if losses.is_empty() { String::new() } else { format!(": {}", losses.join("; ")) };
        return Err(invalid(format!("no solid shape is left to collide with{why}")));
    }
    c.nodes = sh.nodes.iter().map(|(n, p, s, ch)| (n.clone(), -1, *p, *s, *ch)).collect();
    Ok((c, table, losses))
}

/// The collision of an object or item whose model names the physics model
/// `id` and no collision model, built from the shapes ([`to_collision`]),
/// with each material's global material (`halo2`); stored at the
/// `phmo`'s path as a `coll`. `render_nodes` name the nodes when the
/// `phmo` has none. `None` when nothing solid converts, the loss named on
/// the `phmo`'s key in `losses`; [`FROM_PHYSICS`] named there otherwise.
pub(crate) fn collision_from_physics<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    halo2: &[String],
    render_nodes: &[crate::model::Node],
    what: &str,
    losses: &mut Vec<(TagKey, String)>,
) -> Result<Option<(TagKey, Collision, Vec<(String, i16)>)>> {
    let phmo_key = h3_key(&set.main, id, prefix)?;
    let coll_key = TagKey::new(FourCC(*b"coll"), phmo_key.path.clone());
    let tag = set.main.read_typed(id)?;
    let main = &set.main;
    let name = |v: u32| if v == 0 { String::new() } else { main.string_id(v).unwrap_or("").to_owned() };
    let read = read_shapes(&tag.root, &name).map(|mut sh| {
        if sh.nodes.is_empty() {
            sh.nodes = render_nodes
                .iter()
                .map(|n| (n.name.clone(), n.parent, n.next_sibling, n.first_child))
                .collect();
        }
        sh
    });
    let sh = match read {
        Ok(sh) => sh,
        Err(e) => {
            losses.push((phmo_key, format!("{what}: no collision: its physics model's shapes do not convert: {e}")));
            return Ok(None);
        }
    };
    // A model whose bodies hold no solid shape at all (a man cannon's, a
    // lift's or a jump pad's: only phantoms, whose push volumes convert
    // apart) has no collision to convert, and nothing is lost by it. One
    // with no shape of any kind is named.
    if sh.bodies.iter().all(|b| b.1.is_empty()) {
        if sh.phantoms.is_empty() {
            losses.push((phmo_key, format!("{what}: no collision: its physics model holds no shape, solid or push volume")));
        }
        return Ok(None);
    }
    let (col, table, notes) = match to_collision(&sh) {
        Ok(b) => b,
        Err(e) => {
            losses.push((phmo_key, format!("{what}: no collision: its physics model's shapes do not convert: {e}")));
            return Ok(None);
        }
    };
    losses.extend(notes.into_iter().map(|n| (phmo_key.clone(), format!("{what}: {n}"))));
    match objects::global_materials(&objects::by_table(&col.materials, &table), halo2) {
        Err(names) => {
            losses.push((
                phmo_key,
                format!("{what}: no collision: its physics model's materials have no global material: {names}"),
            ));
            Ok(None)
        }
        Ok(globals) => {
            losses.push((phmo_key, format!("{what}: {FROM_PHYSICS}")));
            Ok(Some((coll_key, col, globals)))
        }
    }
}

/// How the rigid bodies of a Halo 3 `phmo` move, for a crate's physics model
/// ([`bodies_of`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BodyMotion {
    /// The first body that is not keyframed or fixed: its `motion_type`
    /// (`0` sphere, `1` stabilized sphere, `2` box, `3` stabilized box),
    /// the same order as Halo 2's rigid body motion (`+0x1a`, 0 to 5), so
    /// it is written as is.
    pub motion: Option<u16>,
    /// The mass of the bodies that move, the sum.
    pub mass: f32,
    /// Its spring motors, position motors and powered chains: what Halo 3
    /// drives a body with, which Halo 2's model has no form for.
    pub motors: usize,
    /// Its phantom shapes and phantom types: a lift's or man cannon's push
    /// ([`crate::phantoms`]), which stands where the scenery is placed.
    pub phantoms: usize,
    /// It is a bush: a plant ([`PLANT`]) with no trunk. Its leaves and stems
    /// hang on springs, and whoever walks into it pushes them aside.
    pub is_bush: bool,
}

/// The `phmo` flag of a plant (`expensive_plant`).
const PLANT: i64 = 2;
/// The pills that stand on each other in a tree's trunk, at least. A bush has
/// one stem, and a fern's or a vine's are leaves.
const TRUNK: usize = 2;

/// Whether a `phmo`'s bodies make a bush: each as its motion type and its
/// shape type.
fn is_bush(flags: i64, springs: usize, bodies: &[(i64, i64)]) -> bool {
    let (box_motion, pill) = (2, 1);
    let trunk = bodies.iter().filter(|b| **b == (box_motion, pill)).count();
    flags & PLANT != 0 && (springs == 0 || trunk < TRUNK)
}

/// The motion of the rigid bodies of the `phmo`: dynamic when any body
/// is not keyframed (4) or fixed (5).
pub(crate) fn bodies_of(s: &Struct) -> Result<BodyMotion> {
    let mut out = BodyMotion::default();
    for b in block(s, "rigid_bodies")? {
        let m = int(b, "motion_type")?;
        if (0..4).contains(&m) {
            out.motion.get_or_insert(m as u16);
            out.mass += float(b, "mass")?;
        }
    }
    for name in ["damped_spring_motors", "position_motors", "powered_chains"] {
        out.motors += block(s, name)?.len();
    }
    out.phantoms = block(s, "phantoms")?.len() + block(s, "phantom_types")?.len();
    let bodies = block(s, "rigid_bodies")?.iter().map(|b| Ok((int(b, "motion_type")?, int(b, "shape_type")?)));
    let springs = block(s, "damped_spring_motors")?.len();
    out.is_bush = is_bush(int(s, "flags")?, springs, &bodies.collect::<Result<Vec<_>>>()?);
    Ok(out)
}

#[cfg(test)]
#[path = "physics_shapes_tests.rs"]
mod tests;
