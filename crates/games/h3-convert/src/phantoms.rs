//! A Halo 3 physics model's phantoms (push volumes: a man cannon's, a
//! lift's) as Halo 2 physics model phantoms (docs/games/h3/objects.md,
//! "Man cannons and lifts").
//!
//! Halo 3 and Halo 2 keep the same two parts, and the same layout of the
//! first (`defs/phmo.txt` of both: `phantom_types`, 0x68 bytes):
//!
//! | Halo 3 | Halo 2 |
//! |---|---|
//! | `phantom_types`: flags, sizes, marker names, Hooke term, dead radius, centre, axis and direction acceleration and greatest velocity, alignment terms | the same terms at the same offsets |
//! | a shape whose header (`+0x1e`) or material names a phantom type | a polyhedron whose header `+0x1e` and material (`phantom_type`) name it: the push volume |
//! | a rigid body of shape type 6 (`phantoms`, a child shape) | a rigid body of shape type 6 (`type6_shapes`, a child shape), fixed |
//!
//! The flag bits move where the two games list the same object kind at a
//! different bit ([`h2_flags`]). A volume's shape becomes its convex hull
//! (a box's corners, a polyhedron's vertices, a sphere's
//! [`crate::physics_shapes::SPHERE_POINTS`] points) in the object's space,
//! as a crate's solid cells are ([`crate::objects::crate_physics`]).
//!
//! Left out, each named: flag bits Halo 2 has no object kind or mode for,
//! orbit terms, a volume that names no phantom type, one whose shape does
//! not close, and a type index the model lacks.

use std::io::{Read, Seek};

use h1_objects::physics::{self as cells, Hull, Transform};
use h1_objects::rebuild::{PhantomBody, PhantomType, Phantoms};
use h3_map::TagId as H3Id;
use h3_map::resource::MapSet;
use tags::repo::TagKey;

use crate::Result;
use crate::objects::h3_key;
use crate::physics_shapes::{Piece, Shapes, convex_faces, read_shapes};

/// The loss every converted phantom carries: its terms are copied as
/// Halo 3 states them.
pub const TERMS_COPIED: &str = "phantom terms are copied as Halo 3 states them: Halo 2's lift reads the same fields, but their units and what use_acceleration_as_force does were not compared with a retail Halo 2 lift";

/// Halo 3's phantom flag bits (`defs/phmo.txt`) that Halo 2 lists at the
/// bit: the generic ones, the object kinds that share a bit and the
/// physics modes. A bit Halo 3 lists elsewhere moves ([`h2_flags`]).
const SAME_BITS: [u32; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 24];

/// Halo 3 bits that Halo 2 lists at another bit: sound scenery, crates and
/// creatures sit one bit up in Halo 2 (which lists light fixtures at 14).
const MOVED_BITS: [(u32, u32); 3] = [(14, 15), (15, 16), (16, 17)];

/// Halo 3 bits Halo 2 lists the same at 25 to 27.
const MODE_BITS: [u32; 3] = [25, 26, 27];

/// Halo 3's flag names by bit, for a loss.
const H3_FLAG_NAMES: [(u32, &str); 8] = [
    (9, "ignores_terminals"),
    (17, "ignores_giants"),
    (18, "ignores_effect_scenery"),
    (28, "reciprocal_acceleration"),
    (29, "reciprocal_acceleration_only"),
    (30, "latching_disabled"),
    (31, "mirrored_axis"),
    (19, "bit_19"),
];

/// Halo 2's flag word for Halo 3's `h3`, and the names of the bits Halo 2
/// has no place for (set in `h3`, left off).
pub fn h2_flags(h3: u32) -> (u32, Vec<&'static str>) {
    let bit = |b: u32| h3 >> b & 1 != 0;
    let mut out = 0u32;
    for b in SAME_BITS.into_iter().chain(MODE_BITS) {
        if bit(b) {
            out |= 1 << b;
        }
    }
    for (from, to) in MOVED_BITS {
        if bit(from) {
            out |= 1 << to;
        }
    }
    let lost = H3_FLAG_NAMES.iter().filter(|(b, _)| bit(*b)).map(|(_, n)| *n).collect();
    (out, lost)
}

/// The convex hull of one solid piece, `None` for a flat piece or a shape
/// that does not close or has no volume.
pub fn hull_of(p: &Piece) -> Option<Hull> {
    if p.flat {
        return None;
    }
    let faces = convex_faces(&p.points).ok()?;
    let mut planes: Vec<([f64; 3], f64)> = Vec::new();
    for f in &faces {
        // Newell's normal of the ring, counter-clockwise from outside.
        let mut n = [0.0f64; 3];
        for (i, a) in f.iter().enumerate() {
            let b = f[(i + 1) % f.len()];
            let (a, b) = (a.map(f64::from), b.map(f64::from));
            n[0] += (a[1] - b[1]) * (a[2] + b[2]);
            n[1] += (a[2] - b[2]) * (a[0] + b[0]);
            n[2] += (a[0] - b[0]) * (a[1] + b[1]);
        }
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-12 {
            continue;
        }
        let n = n.map(|x| x / len);
        let p0 = f[0].map(f64::from);
        planes.push((n, -(n[0] * p0[0] + n[1] * p0[1] + n[2] * p0[2])));
    }
    cells::hull(&planes)
}

/// The Halo 2 phantoms of `sh`: its types, and each volume's pieces moved
/// by `world` (a rigid body's node to the object), with what is left out.
/// `None` when `sh` has no volume to convert.
pub fn to_phantoms(sh: &Shapes, world: &dyn Fn(i16) -> Transform) -> (Option<Phantoms>, Vec<String>) {
    let mut losses = Vec::new();
    if sh.phantoms.is_empty() {
        return (None, losses);
    }
    let mut out = Phantoms::default();
    for (i, t) in sh.phantom_types.iter().enumerate() {
        let (flags, lost) = h2_flags(t.flags);
        if !lost.is_empty() {
            losses.push(format!("phantom type {i}: Halo 3's {} have no Halo 2 flag and are left off", lost.join(", ")));
        }
        if t.orbit != (0.0, 0.0) {
            losses.push(format!(
                "phantom type {i}: its orbit terms (acceleration {}, greatest velocity {}) are left out: Halo 2 has none",
                t.orbit.0, t.orbit.1
            ));
        }
        out.types.push(PhantomType {
            flags,
            sizes: t.sizes,
            marker: t.marker.clone(),
            alignment_marker: t.alignment_marker.clone(),
            hookes_law_e: t.hooke,
            linear_dead_radius: t.linear_dead_radius,
            center: t.center,
            axis: t.axis,
            direction: t.direction,
            alignment: t.alignment,
        });
    }
    let (mut untyped, mut open, mut missing) = (0usize, 0usize, 0usize);
    for v in &sh.phantoms {
        // The shape's own phantom type, else its first piece's material's.
        let by_material = v
            .pieces
            .iter()
            .filter_map(|p| usize::try_from(p.material).ok())
            .filter_map(|m| sh.material_phantoms.get(m).copied())
            .find(|t| *t >= 0);
        let ty = if v.type_index >= 0 { v.type_index } else { by_material.unwrap_or(-1) };
        if ty < 0 {
            untyped += 1;
            continue;
        }
        let Some(ty) = usize::try_from(ty).ok().filter(|t| *t < out.types.len()) else {
            missing += 1;
            continue;
        };
        let t = world(v.node);
        let hulls: Vec<Hull> = v
            .pieces
            .iter()
            .filter_map(hull_of)
            .map(|h| h.transformed(&t))
            .collect();
        open += v.pieces.len() - hulls.len();
        if hulls.is_empty() {
            continue;
        }
        out.bodies.push(PhantomBody { node: -1, pieces: hulls, phantom_type: ty });
    }
    if untyped > 0 {
        losses.push(format!("{untyped} phantom shapes name no phantom type (neither the shape nor its material), left out"));
    }
    if missing > 0 {
        losses.push(format!("{missing} phantom shapes name a phantom type the model lacks, left out"));
    }
    if open > 0 {
        losses.push(format!("{open} phantom pieces are flat or do not close into a solid, left out"));
    }
    if out.bodies.is_empty() {
        losses.push("no phantom volume is left to push with".into());
        return (None, losses);
    }
    losses.push(TERMS_COPIED.into());
    (Some(out), losses)
}

/// The phantoms of the physics model `id` of an object named `what`, its
/// rigid bodies' nodes mapped by name (else by index) to `h1`'s nodes. A
/// model that does not read, or has no phantom, gives `None`; its losses
/// go to `losses` under the `phmo`'s key.
pub(crate) fn phantoms_from_physics<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    h1: &h1_assets::models::h1::Model,
    what: &str,
    losses: &mut Vec<(TagKey, String)>,
) -> Result<Option<Phantoms>> {
    let key = h3_key(&set.main, id, prefix)?;
    let tag = set.main.read_typed(id)?;
    let main = &set.main;
    let name = |v: u32| if v == 0 { String::new() } else { main.string_id(v).unwrap_or("").to_owned() };
    let sh: Shapes = match read_shapes(&tag.root, &name) {
        Ok(sh) => sh,
        Err(e) => {
            losses.push((key, format!("{what}: no phantoms: its physics model's shapes do not convert: {e}")));
            return Ok(None);
        }
    };
    let nodes: Vec<_> = h1.nodes.iter().map(|n| (n.parent, n.rotation, n.translation)).collect();
    let worlds = h1_assets::models::mode::world_transforms(&nodes);
    let world = |node: i16| -> Transform {
        let by_name = usize::try_from(node)
            .ok()
            .and_then(|n| sh.nodes.get(n))
            .and_then(|n| h1.nodes.iter().position(|m| m.name == n.0));
        let by_index = usize::try_from(node).ok().filter(|n| *n < h1.nodes.len());
        match by_name.or(by_index).and_then(|i| worlds.get(i).copied()) {
            Some((r, t)) => Transform { r, t },
            None => Transform::IDENTITY,
        }
    };
    let (phantoms, notes) = to_phantoms(&sh, &world);
    losses.extend(notes.into_iter().map(|n| (key.clone(), format!("{what}: {n}"))));
    Ok(phantoms)
}

#[cfg(test)]
#[path = "phantoms_tests.rs"]
mod tests;
