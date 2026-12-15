//! Halo 1 structure collision BSP to Halo 2's.
//!
//! The two layouts hold the same tree (docs/games/h1/assets/map-format.md,
//! "Collision BSP"; docs/formats/tags/collision.md): Halo 1 stores every index as
//! an `i32` with bit 31 as the flag; Halo 2 packs 3D children into 24 bits
//! (bit 23 a leaf) and everything else into `u16` (bit 15 the flag). So the
//! conversion is a narrowing copy: planes and vertices bit for bit, every
//! index re-encoded, and a refusal when one doesn't fit.

use h1_map::bsp::{self as h1, CollisionBsp};
use tags::collision::{Bsp, Bsp2dRef, Child, Child2d, Edge, Leaf, Node3d, Plane, Surface, Vertex};

use crate::{Error, Result};

/// Largest 3D node or leaf index Halo 2's 24-bit children hold (bit 23 is
/// the leaf flag, `0xffffff` is none).
pub const MAX_CHILD: u32 = 0x7f_ffff;
/// Largest index a flagged `u16` holds (bit 15 is the flag).
pub const MAX_FLAGGED: u32 = 0x7fff;

fn narrow(what: &'static str, v: u32, max: u32) -> Result<u16> {
    if v > max {
        return Err(Error::TooBig {
            what,
            value: v,
            max,
        });
    }
    Ok(v as u16)
}

/// `u32::MAX` (Halo 1's `-1`) is Halo 2's `0xffff`.
fn index16(what: &'static str, v: u32) -> Result<u16> {
    if v == u32::MAX {
        return Ok(u16::MAX);
    }
    narrow(what, v, u16::MAX as u32 - 1)
}

/// Bit 31 flag and index to bit 15 flag and index.
fn flagged(what: &'static str, v: u32) -> Result<u16> {
    let flag = if v & 0x8000_0000 != 0 { 0x8000 } else { 0 };
    Ok(flag | narrow(what, v & 0x7fff_ffff, MAX_FLAGGED)?)
}

fn child(c: h1::Child) -> Result<Child> {
    let fits = |what, v: u32| {
        if v > MAX_CHILD {
            Err(Error::TooBig {
                what,
                value: v,
                max: MAX_CHILD,
            })
        } else {
            Ok(v)
        }
    };
    Ok(match c {
        h1::Child::Solid => Child::None,
        h1::Child::Node(n) => Child::Node(fits("3D node", n)?),
        h1::Child::Leaf(l) => Child::Leaf(fits("leaf", l)?),
    })
}

fn child2d(v: u32) -> Result<Child2d> {
    let i = narrow("2D child", v & 0x7fff_ffff, MAX_FLAGGED)?;
    Ok(if v & 0x8000_0000 != 0 {
        Child2d::Surface(i)
    } else {
        Child2d::Node(i)
    })
}

/// Most edges the Rust collision walk follows around one surface's ring.
pub const MAX_RING: usize = 64;
/// Deepest 3D tree (nodes on one root-to-leaf path) the engine's sphere
/// walk holds. `0x001dde10` keeps the walk's context on its own frame
/// (`sub esp, 228h`); `0x001ddea0` records the plane of every node the
/// sphere straddles at context `+0x1c + 4 * count` with no bound, and the
/// context's `+0x21c` (projection axis, side, the stop byte at `+0x21f`)
/// and the projected centre follow at entry 128, the frame's end and
/// `0x001dde10`'s return address at entry 131. So at most 128 nodes on any
/// path (docs/engine/sim-collision/collision-queries.md, "Volume search").
pub const MAX_DEPTH: usize = 128;

/// The longest surface ring (edges) and the deepest 3D path (nodes) of
/// `bsp`. A ring that doesn't close counts as one past `edges.len()`; a
/// tree that loops counts as unbounded (`usize::MAX`).
pub fn extent(bsp: &Bsp) -> (usize, usize) {
    let (ring, depth, _) = shape(bsp);
    (ring, depth)
}

/// [`extent`], and the most parents any 3D node has (1 in a tree).
pub fn shape(bsp: &Bsp) -> (usize, usize, usize) {
    let mut ring = 0;
    for (k, s) in bsp.surfaces.iter().enumerate() {
        let (mut e, mut n) = (s.first_edge, 0usize);
        while let Some(edge) = bsp.edges.get(usize::from(e)) {
            n += 1;
            e = if usize::from(edge.right_surface) == k {
                edge.reverse_edge
            } else {
                edge.forward_edge
            };
            if e == s.first_edge || n > bsp.edges.len() {
                break;
            }
        }
        ring = ring.max(n);
    }
    // Longest root-to-leaf path, heights memoised per node; only a node
    // reached again while it is still on the current path is a loop.
    let n = bsp.nodes.len();
    let mut parents = vec![0usize; n];
    for node in &bsp.nodes {
        for c in [node.back, node.front] {
            if let Child::Node(k) = c
                && let Some(p) = parents.get_mut(k as usize)
            {
                *p += 1;
            }
        }
    }
    let shared = parents.iter().copied().max().unwrap_or(0);
    let mut height = vec![0usize; n];
    let mut state = vec![0u8; n]; // 0 new, 1 on the path, 2 done
    let kids = |i: usize| {
        let node = &bsp.nodes[i];
        [node.back, node.front].into_iter().filter_map(|c| match c {
            Child::Node(k) if (k as usize) < n => Some(k as usize),
            _ => None,
        })
    };
    let mut depth = 0;
    if n > 0 {
        let mut stack = vec![(0usize, false)];
        while let Some((i, leaving)) = stack.pop() {
            if leaving {
                height[i] = 1 + kids(i).map(|k| height[k]).max().unwrap_or(0);
                state[i] = 2;
                continue;
            }
            match state[i] {
                2 => continue,
                1 => return (ring, usize::MAX, shared),
                _ => {}
            }
            state[i] = 1;
            stack.push((i, true));
            for k in kids(i) {
                if state[k] == 1 {
                    return (ring, usize::MAX, shared);
                }
                if state[k] == 0 {
                    stack.push((k, false));
                }
            }
        }
        depth = height[0];
    }
    (ring, depth, shared)
}

/// Refuses by name a surface ring over [`MAX_RING`] edges, a tree deeper
/// than [`MAX_DEPTH`], or a 3D node with two parents. The engine's walks
/// recurse with no memory of where they have been, so a shared subtree is
/// walked once per path to it; a compiled BSP is a tree. Nothing is split
/// or trimmed.
pub fn check_bounds(bsp: &Bsp) -> Result<()> {
    let (ring, depth, shared) = shape(bsp);
    if ring > MAX_RING {
        return Err(Error::CollisionBound { what: "surface ring edges", value: ring, max: MAX_RING });
    }
    if depth > MAX_DEPTH {
        return Err(Error::CollisionBound { what: "tree depth", value: depth, max: MAX_DEPTH });
    }
    if shared > 1 {
        return Err(Error::CollisionBound { what: "3D node parents", value: shared, max: 1 });
    }
    Ok(())
}

/// The leaf the engine's point walk puts `p` in (`d >= 0` is the front,
/// docs/formats/tags/collision.md, "What the engine does with a BSP"), or
/// `None` in solid. A looping tree ends at its node count.
pub fn locate(bsp: &Bsp, p: [f32; 3]) -> Option<usize> {
    let mut c = Child::Node(0);
    for _ in 0..=bsp.nodes.len() {
        match c {
            Child::None => return None,
            Child::Leaf(l) => return Some(l as usize),
            Child::Node(n) => {
                let node = bsp.nodes.get(n as usize)?;
                let [x, y, z, d] = bsp.planes.get(usize::from(node.plane & 0x7fff))?.0;
                c = if x * p[0] + y * p[1] + z * p[2] - d >= 0.0 { node.front } else { node.back };
            }
        }
    }
    None
}

/// What Halo 2's volume search (`0x001dde10`) does with one sphere: leaves
/// arrived at and surface tests (`0x001de2c0` calls) made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SphereWalk {
    pub leaves: usize,
    pub surface_tests: usize,
}

/// Most surface tests the volume searches for every placed scenery object
/// whose bounding centre is in solid may make together
/// ([`sphere_walk`]). An object whose centre the structure calls solid has
/// its location found by `0x000bf510` with the volume search at its
/// bounding radius, and every scenery object is placed in one stretch of
/// the game thread with no kernel call: the stretch the runtime stops at
/// 50,000,000 transfers (`thread 2: TransferLimit`). On the stored Halo PC
/// levels Danger Canyon's objects made about 103,600 such tests and ran;
/// Ice Fields' 106,300 and Timberland's 183,400 stopped
/// (docs/games/h1/notes/multiplayer.md, "2026-12-06"). A fifth of what ran.
pub const MAX_PLACEMENT_SURFACE_TESTS: usize = 20_000;

/// The volume search's sphere walk (`0x001ddea0`) over `bsp` for the sphere
/// at `centre` of `radius`, counted: a node the sphere straddles records
/// its plane with bit 15 set and walks the back child, then records it
/// clear and walks the front; a leaf's references whose plane word is
/// recorded walk their 2D tree (`0x001de220`: the child at `+0xc` when the
/// projected centre's distance is at most the radius, the one at `+0xe`
/// when it is at least minus the radius), and each surface reached is one
/// test. The surface tests' own cost (their vertex, edge and surface lists
/// scanned up to 256 entries each) is what spends the game thread's
/// budget, and the engine keeps no record of the surfaces it has tested.
pub fn sphere_walk(bsp: &Bsp, centre: [f32; 3], radius: f32) -> SphereWalk {
    let mut out = SphereWalk::default();
    let mut rec: Vec<u16> = Vec::new();
    // (child, recorded entries to keep): an explicit stack, the walk's
    // order, so a looping tree is bounded by the work cap below.
    enum Step {
        Visit(Child),
        Record(u16),
        Drop,
    }
    let cap = bsp.nodes.len().saturating_add(bsp.leaves.len()).saturating_mul(64).max(1 << 20);
    let mut work = 0usize;
    let mut stack = vec![Step::Visit(Child::Node(0))];
    while let Some(s) = stack.pop() {
        work += 1;
        if work > cap {
            out.surface_tests = usize::MAX;
            return out;
        }
        match s {
            Step::Record(w) => rec.push(w),
            Step::Drop => {
                rec.pop();
            }
            Step::Visit(Child::None) => {}
            Step::Visit(Child::Leaf(l)) => {
                out.leaves += 1;
                let Some(leaf) = bsp.leaves.get(l as usize) else { continue };
                let first = leaf.first_ref as usize;
                for r in bsp.refs.iter().skip(first).take(usize::from(leaf.ref_count)) {
                    if rec.contains(&r.plane) {
                        out.surface_tests = out
                            .surface_tests
                            .saturating_add(sphere_walk_2d(bsp, *r, centre, radius));
                    }
                }
            }
            Step::Visit(Child::Node(n)) => {
                let Some(node) = bsp.nodes.get(n as usize) else { continue };
                let Some(plane) = bsp.planes.get(usize::from(node.plane & 0x7fff)) else { continue };
                let [x, y, z, d] = plane.0;
                let dist = x * centre[0] + y * centre[1] + z * centre[2] - d;
                if radius > dist && dist > -radius {
                    let p = node.plane & 0x7fff;
                    // Popped in reverse: record flipped, back; record
                    // clear, front; drop.
                    stack.push(Step::Drop);
                    stack.push(Step::Visit(node.front));
                    stack.push(Step::Record(p));
                    stack.push(Step::Drop);
                    stack.push(Step::Visit(node.back));
                    stack.push(Step::Record(p | 0x8000));
                } else if dist >= radius {
                    stack.push(Step::Visit(node.front));
                } else {
                    stack.push(Step::Visit(node.back));
                }
            }
        }
    }
    out
}

/// The surfaces `0x001de220` reaches from reference `r` for the sphere.
fn sphere_walk_2d(bsp: &Bsp, r: Bsp2dRef, centre: [f32; 3], radius: f32) -> usize {
    let Some(plane) = bsp.planes.get(usize::from(r.plane & 0x7fff)) else { return 0 };
    let [x, y, z, d] = plane.0;
    let dist = x * centre[0] + y * centre[1] + z * centre[2] - d;
    let on = [centre[0] - dist * x, centre[1] - dist * y, centre[2] - dist * z];
    let uv = crate::surface_query::project(plane.0, r.plane & 0x8000 != 0, on);
    let mut tests = 0;
    let mut stack = vec![r.target()];
    let mut steps = 0;
    while let Some(c) = stack.pop() {
        match c {
            Child2d::Surface(_) => tests += 1,
            Child2d::Node(n) => {
                steps += 1;
                let Some(node) = bsp.nodes_2d.get(usize::from(n)) else { continue };
                if steps > bsp.nodes_2d.len() {
                    break;
                }
                let [a, b, d2] = node.plane;
                let e = a * uv[0] + b * uv[1] - d2;
                if e >= -radius {
                    stack.push(node.front);
                }
                if radius >= e {
                    stack.push(node.back);
                }
            }
        }
    }
    tests
}

/// Converts a Halo 1 collision BSP. Fails when an index or count is past
/// what Halo 2's packed fields hold; nothing is dropped silently.
pub fn convert(src: &CollisionBsp) -> Result<Bsp> {
    let nodes = src
        .nodes
        .iter()
        .map(|n| {
            Ok(Node3d {
                plane: index16("3D node plane", n.plane)?,
                back: child(n.back)?,
                front: child(n.front)?,
            })
        })
        .collect::<Result<_>>()?;
    let leaves = src
        .leaves
        .iter()
        .map(|l| {
            Ok(Leaf {
                // Halo 2's leaf has flag bit 0 only: bits 1 to 7 of its
                // byte belong to the first reference (tags::collision::Leaf).
                flags: u8::try_from(l.flags).ok().filter(|f| *f <= 1).ok_or(Error::TooBig {
                    what: "leaf flags",
                    value: l.flags.into(),
                    max: 1,
                })?,
                ref_count: u8::try_from(l.ref_count).map_err(|_| Error::TooBig {
                    what: "leaf 2D reference count",
                    value: l.ref_count.into(),
                    max: 0xff,
                })?,
                first_ref: if l.ref_count == 0 && l.first_ref == u32::MAX {
                    0xffff
                } else {
                    index16("leaf first 2D reference", l.first_ref)?.into()
                },
            })
        })
        .collect::<Result<_>>()?;
    let refs = src
        .refs
        .iter()
        .map(|r| {
            Ok(Bsp2dRef {
                plane: flagged("2D reference plane", r.plane)?,
                node: flagged("2D reference node", r.node)?,
            })
        })
        .collect::<Result<_>>()?;
    let nodes_2d = src
        .nodes_2d
        .iter()
        .map(|n| {
            Ok(tags::collision::Node2d {
                plane: n.plane,
                back: child2d(n.back)?,
                front: child2d(n.front)?,
            })
        })
        .collect::<Result<_>>()?;
    let surfaces = src
        .surfaces
        .iter()
        .map(|s| {
            Ok(Surface {
                plane: flagged("surface plane", s.plane)?,
                first_edge: index16("surface first edge", s.first_edge)?,
                flags: s.flags,
                breakable_surface: s.breakable_surface as u8,
                material: s.material,
            })
        })
        .collect::<Result<_>>()?;
    let edges = src
        .edges
        .iter()
        .map(|e| {
            Ok(Edge {
                start_vertex: index16("edge vertex", e.start_vertex)?,
                end_vertex: index16("edge vertex", e.end_vertex)?,
                forward_edge: index16("edge", e.forward_edge)?,
                reverse_edge: index16("edge", e.reverse_edge)?,
                left_surface: index16("edge surface", e.left_surface)?,
                right_surface: index16("edge surface", e.right_surface)?,
            })
        })
        .collect::<Result<_>>()?;
    for (what, n) in [
        ("planes", src.planes.len()),
        ("surfaces", src.surfaces.len()),
        ("2D nodes", src.nodes_2d.len()),
    ] {
        narrow(what, n.saturating_sub(1) as u32, MAX_FLAGGED)?;
    }
    for (what, n) in [
        ("edges", src.edges.len()),
        ("vertices", src.vertices.len()),
        ("2D references", src.refs.len()),
    ] {
        index16(what, n.saturating_sub(1) as u32)?;
    }
    let bsp = Bsp {
        unknown_00: 0,
        nodes,
        planes: src.planes.iter().map(|&p| Plane(p)).collect(),
        leaves,
        refs,
        nodes_2d,
        surfaces,
        edges,
        vertices: src
            .vertices
            .iter()
            .map(|v| Vertex {
                point: v.point,
                edge: v.first_edge,
            })
            .collect(),
    };
    check_bounds(&bsp)?;
    Ok(bsp)
}

/// A Halo 1 collision BSP in the game-neutral form (`level_geo::wide_bsp`,
/// docs/engine/wide-geometry.md, "The neutral entry"): every index a `u32`,
/// so nothing past a Halo 2 `u16` field is refused. What [`convert`] keeps
/// reads as [`convert`] then `level_geo::wide_bsp::from_tags` gives it
/// (test `the_wide_form_is_the_narrow_one_widened`). Refused by name, as
/// the guest's records hold them in the wide form too: a 3D child past 23
/// bits, a leaf's flags past bit 0, its reference count past a byte, its
/// first reference past [`level_geo::wide_bsp::LEAF_FIRST_LIMIT`].
pub fn wide(src: &CollisionBsp) -> Result<level_geo::wide_bsp::WideBsp> {
    use level_geo::wide_bsp::{
        LEAF_FIRST_LIMIT, NONE, SURFACE, WideBsp, WideEdge, WideLeaf, WideNode, WideNode2d, WideRef, WideSurface, WideVertex,
        leaf_child,
    };
    let too_big = |what: &'static str, value: u32, max: u32| Error::TooBig { what, value, max };
    let child = |c: h1::Child| -> Result<u32> {
        Ok(match c {
            h1::Child::Solid => NONE,
            h1::Child::Node(n) if n <= MAX_CHILD => n,
            h1::Child::Leaf(l) if l <= MAX_CHILD => leaf_child(l),
            h1::Child::Node(n) => return Err(too_big("3D node", n, MAX_CHILD)),
            h1::Child::Leaf(l) => return Err(too_big("leaf", l, MAX_CHILD)),
        })
    };
    // Bit 31 the flag, bits 0 to 30 the index.
    let flagged = |v: u32| (v & 0x7fff_ffff, v & 0x8000_0000 != 0);
    let child2d = |v: u32| if v & 0x8000_0000 != 0 { SURFACE | (v & 0x7fff_ffff) } else { v };
    let nodes = src
        .nodes
        .iter()
        .map(|n| Ok(WideNode { plane: n.plane, child: [child(n.back)?, child(n.front)?] }))
        .collect::<Result<_>>()?;
    let leaves = src
        .leaves
        .iter()
        .map(|l| {
            let flag = u8::try_from(l.flags).ok().filter(|f| *f <= 1).ok_or(too_big("leaf flags", l.flags.into(), 1))?;
            let ref_count =
                u8::try_from(l.ref_count).map_err(|_| too_big("leaf 2D reference count", l.ref_count.into(), 0xff))?;
            let first_ref = match l.first_ref {
                u32::MAX => 0xffff,
                f if f < LEAF_FIRST_LIMIT => f,
                f => return Err(too_big("leaf first 2D reference", f, LEAF_FIRST_LIMIT - 1)),
            };
            Ok(WideLeaf { flag, ref_count, first_ref })
        })
        .collect::<Result<_>>()?;
    Ok(WideBsp {
        nodes,
        planes: src.planes.iter().map(|p| p.map(f32::to_bits)).collect(),
        leaves,
        refs: src
            .refs
            .iter()
            .map(|r| {
                let (plane, flip) = flagged(r.plane);
                let node = if r.node == u32::MAX { NONE } else { child2d(r.node) };
                WideRef { plane, flip, node }
            })
            .collect(),
        nodes_2d: src
            .nodes_2d
            .iter()
            .map(|n| WideNode2d { plane: n.plane.map(f32::to_bits), child: [child2d(n.back), child2d(n.front)] })
            .collect(),
        surfaces: src
            .surfaces
            .iter()
            .map(|s| {
                let (plane, flip) = flagged(s.plane);
                WideSurface {
                    plane,
                    flip,
                    first_edge: s.first_edge,
                    flags: s.flags,
                    breakable: s.breakable_surface as u8,
                    material: s.material,
                }
            })
            .collect(),
        edges: src
            .edges
            .iter()
            .map(|e| WideEdge {
                vertex: [e.start_vertex, e.end_vertex],
                edge: [e.forward_edge, e.reverse_edge],
                surface: [e.left_surface, e.right_surface],
            })
            .collect(),
        vertices: src.vertices.iter().map(|v| WideVertex { point: v.point.map(f32::to_bits), edge: v.first_edge }).collect(),
    })
}

/// [`convert`]'s refusal of `src` for map `map`, named for what stops the
/// level: when the BSP is past a `u16` field and its [`wide`] form
/// converts, the refusal says the wide form is there and that the
/// converter's steps after it (the leaf triangles, the scenery merged into
/// the BSP, the placement and bounds checks, the MOPP and the `sbsp`
/// collision block) read Halo 2's `u16` form. Any other error is `e`.
pub fn past_u16(map: &str, src: &CollisionBsp, e: Error) -> Error {
    if !matches!(e, Error::TooBig { .. }) {
        return e;
    }
    match wide(src) {
        Ok(_) => Error::no_rebuild(
            map,
            "collision",
            format!(
                "{e}: the BSP converts to the wide form (collision::wide) and its wgeo collision writes \
                 (collision::wide_collision), but the leaf triangles, the scenery merge, the placement and \
                 bounds checks, the MOPP and the sbsp collision block read Halo 2's u16 form \
                 (docs/engine/wide-geometry.md, \"The neutral entry\")"
            ),
        ),
        Err(_) => e,
    }
}

/// The `wgeo` collision of a structure whose collision BSP is `bsp` (no
/// instanced geometry), through the neutral entry with the neutral writer
/// (`sim_collision_bridge::wide_twin::Writer`) under the limits that cover
/// it (`level_geo::entry::covering`): the collision block and the `sbsp`
/// MOPP over its collidables.
pub fn wide_collision(bsp: level_geo::wide_bsp::WideBsp) -> std::result::Result<level_geo::entry::Wgeo, String> {
    use level_geo::entry::{Level, LevelCollision, covering, write};
    let limits = covering(level_geo::GeoLimits::RETAIL, &[], std::slice::from_ref(&bsp));
    let level = Level {
        limits,
        slot: 0,
        sections: Vec::new(),
        collision: Some(LevelCollision { bsps: vec![bsp], placements: Vec::new(), path_refs: None, lit: None }),
    };
    write(&level, Some(&sim_collision_bridge::wide_twin::Writer)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod wide_tests {
    use super::*;

    /// What the narrow conversion keeps, the wide one gives widened.
    #[test]
    fn the_wide_form_is_the_narrow_one_widened() {
        let room = crate::tests::room();
        let narrow = convert(&room).unwrap();
        assert_eq!(wide(&room).unwrap(), level_geo::wide_bsp::from_tags(&narrow));
    }

    /// A BSP past Halo 2's `u16` fields (an edge naming vertex 70,000, a
    /// surface plane past 15 bits) is refused narrow and converts wide; the
    /// neutral entry writes its collision block, which reads back.
    #[test]
    fn a_bsp_past_a_u16_field_converts_wide_and_writes() {
        let mut room = crate::tests::room();
        let far = 70_000u32;
        let last = room.vertices.len() - 1;
        room.vertices.resize(far as usize + 1, room.vertices[last]);
        room.edges[0].start_vertex = far;
        assert!(matches!(convert(&room), Err(Error::TooBig { what: "edge vertex", .. })));
        let w = wide(&room).unwrap();
        assert_eq!(w.edges[0].vertex[0], far);
        assert_eq!(w.vertices.len(), far as usize + 1);
        let out = wide_collision(w).unwrap();
        let c = out.collision.expect("a collision block");
        assert_eq!(out.root.collision.size as usize, c.block.len());
        assert_eq!(c.surfaces as usize, room.surfaces.len());
        assert_eq!(out.root.limits.vertices as usize, far as usize + 1);
    }

    /// What the wide form still holds in a narrower field is refused by name.
    #[test]
    fn a_leaf_past_its_record_is_refused_by_name() {
        let mut room = crate::tests::room();
        room.leaves[0].first_ref = level_geo::wide_bsp::LEAF_FIRST_LIMIT;
        room.leaves[0].ref_count = 1;
        let e = wide(&room).unwrap_err().to_string();
        assert!(e.contains("leaf first 2D reference"), "{e}");
    }
}

#[cfg(test)]
mod bounds_tests {
    use super::*;
    use tags::collision::{Edge, Node3d, Surface};

    /// One surface whose ring has `n` edges, closed.
    fn ring(n: usize) -> Bsp {
        let edge = |k: usize| Edge {
            start_vertex: 0,
            end_vertex: 0,
            forward_edge: ((k + 1) % n) as u16,
            reverse_edge: ((k + n - 1) % n) as u16,
            left_surface: 0,
            right_surface: 0xffff,
        };
        Bsp {
            surfaces: vec![Surface {
                plane: 0,
                first_edge: 0,
                flags: 0,
                breakable_surface: 0xff,
                material: 0,
            }],
            edges: (0..n).map(edge).collect(),
            ..Bsp::default()
        }
    }

    /// A chain of `n` nodes, each the front of the one before.
    fn chain(n: usize) -> Bsp {
        Bsp {
            nodes: (0..n)
                .map(|k| Node3d {
                    plane: 0,
                    back: Child::None,
                    front: if k + 1 < n { Child::Node(k as u32 + 1) } else { Child::Leaf(0) },
                })
                .collect(),
            ..Bsp::default()
        }
    }

    #[test]
    fn a_ring_of_64_edges_passes_and_65_is_named() {
        assert_eq!(extent(&ring(64)), (64, 0));
        check_bounds(&ring(64)).unwrap();
        assert!(matches!(
            check_bounds(&ring(65)),
            Err(Error::CollisionBound { what: "surface ring edges", value: 65, max: 64 })
        ));
    }

    #[test]
    fn a_tree_128_deep_passes_and_129_is_named() {
        assert_eq!(extent(&chain(128)).1, 128);
        check_bounds(&chain(128)).unwrap();
        assert!(matches!(
            check_bounds(&chain(129)),
            Err(Error::CollisionBound { what: "tree depth", value: 129, max: 128 })
        ));
    }

    #[test]
    fn a_shared_subtree_is_no_loop_but_is_refused_by_name() {
        // 0 -> 1 on both sides; 1 -> 2 on both sides: four paths, depth 3.
        let n = |b: u32, f: u32| Node3d { plane: 0, back: Child::Node(b), front: Child::Node(f) };
        let mut b = Bsp { nodes: vec![n(1, 1), n(2, 2), n(2, 2)], ..Bsp::default() };
        b.nodes[2].back = Child::Leaf(0);
        b.nodes[2].front = Child::None;
        assert_eq!(shape(&b), (0, 3, 2));
        assert!(matches!(
            check_bounds(&b),
            Err(Error::CollisionBound { what: "3D node parents", value: 2, max: 1 })
        ));
        // A leaf with two parents is no walk twice over a subtree: allowed.
        let leafy = Bsp {
            nodes: vec![Node3d { plane: 0, back: Child::Leaf(0), front: Child::Leaf(0) }],
            ..Bsp::default()
        };
        check_bounds(&leafy).unwrap();
    }

    /// Open above `z = 0` (one leaf, or `x = 0` splitting it into the same
    /// leaf twice with `shared`), solid below; the leaf references the
    /// floor (surface 0 straight, the front of plane 0).
    fn floor(shared: bool) -> Bsp {
        use tags::collision::{Bsp2dRef, Child2d, Leaf, Plane};
        let mut nodes = vec![Node3d { plane: 0, back: Child::None, front: Child::Leaf(0) }];
        if shared {
            nodes[0].front = Child::Node(1);
            nodes.push(Node3d { plane: 1, back: Child::Leaf(0), front: Child::Leaf(0) });
        }
        Bsp {
            nodes,
            planes: vec![Plane([0.0, 0.0, 1.0, 0.0]), Plane([1.0, 0.0, 0.0, 0.0])],
            leaves: vec![Leaf { flags: 0, ref_count: 1, first_ref: 0 }],
            refs: vec![Bsp2dRef { plane: 0, node: Child2d::Surface(0).raw() }],
            ..ring(3)
        }
    }

    #[test]
    fn locate_takes_the_front_at_zero_and_solid_is_none() {
        let b = floor(false);
        assert_eq!(locate(&b, [0.0, 0.0, 1.0]), Some(0));
        assert_eq!(locate(&b, [0.0, 0.0, 0.0]), Some(0));
        assert_eq!(locate(&b, [0.0, 0.0, -0.1]), None);
    }

    #[test]
    fn the_sphere_walk_tests_a_surface_on_a_straddled_plane_per_leaf_arrival() {
        let b = floor(false);
        // Straddling the floor: the leaf on its front matches the plane
        // recorded clear.
        assert_eq!(sphere_walk(&b, [0.0, 0.0, 0.5], 1.0), SphereWalk { leaves: 1, surface_tests: 1 });
        // Wholly above: the leaf, but no plane recorded, so no test.
        assert_eq!(sphere_walk(&b, [0.0, 0.0, 2.0], 1.0), SphereWalk { leaves: 1, surface_tests: 0 });
        // A leaf reached twice is walked twice, its surface tested twice.
        let b = floor(true);
        assert_eq!(sphere_walk(&b, [0.0, 0.0, 0.5], 1.0), SphereWalk { leaves: 2, surface_tests: 2 });
        // A reference recorded only flipped (the leaf on the plane's back)
        // is not matched.
        let mut b = floor(false);
        b.refs[0].plane = 0x8000;
        assert_eq!(sphere_walk(&b, [0.0, 0.0, 0.5], 1.0).surface_tests, 0);
    }

    #[test]
    fn a_looping_tree_is_refused_not_walked_forever() {
        let mut b = chain(2);
        b.nodes[1].front = Child::Node(0);
        assert!(check_bounds(&b).is_err());
    }
}
