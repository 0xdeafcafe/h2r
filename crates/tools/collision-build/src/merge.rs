//! A solid added to a level's collision BSP by appending
//! (docs/tools/mesh-edit/modeling-targets.md, "Structure collision", step 2):
//! every plane, surface, edge, vertex, 2D node, 2D reference and leaf the
//! level has keeps its index, so everything that holds one (pathfinding's
//! surface references, objects' leaves, Havok's cached keys, the per-leaf
//! cluster block) stays valid. This is the `append` mode of
//! `edit.collision.commit` (docs/apps/studio/realtime-edits.md, "Collision").
//!
//! The method is `h1_convert::scenery_collision::merge`'s, on this crate's
//! types and limits; the cells, the cut of a leaf's references
//! ([`crate::cell::narrowed`]) and the pocket's planes are
//! [`crate::cell`]'s, shared by both:
//!
//! - A BSP's solid space is the union of its solid leaves' cells, so the
//!   piece's tree goes in place of each open leaf of the level that the
//!   piece's solid reaches: inside that leaf's cell the piece decides,
//!   everywhere else the level does.
//! - Each such leaf gets its own copy of the piece's tree. It reaches the
//!   copy through six nodes testing the piece's bounding box (grown by
//!   [`BOX_MARGIN`]) whose outside keeps the level leaf, so a piece whose
//!   tree calls unbounded space solid cannot reach past its box.
//! - An open leaf of the copy stands in part of the level, so it carries,
//!   besides its own references, those of each level leaf it stands in
//!   whose planes its cell there touches: a ray leaving the piece's open
//!   space into the level's solid looks its surface up in the leaf it
//!   leaves (`query::surface_at`), which tries every reference on the
//!   crossed plane and keeps a surface only when the point is on its
//!   polygon. Leaf flag bit 0 is set when the leaf's references then
//!   reach a two-sided surface, the compiler's rule. Each carried reference
//!   is narrowed to the surfaces that cell reaches, as Halo 2's sphere walk
//!   (`0x001ddea0`) tests a matched reference's surfaces once per leaf
//!   holding it and caps at 128 planes.
//! - With a pocket ([`merge_pocket`]), the placed object's bounding centre
//!   stays open inside the solid ([`crate::cell::POCKET`]), so the engine's
//!   placement search (`0x000bf510`) finds room there.
//! - The piece's surfaces keep their material (an index into the level's
//!   collision materials) and flags but get no breakable surface: bit 3
//!   is cleared and the byte is [`NO_BREAKABLE`], since the structure's
//!   breakable-surface list has no entry for them.
//!
//! Cells are clipped convex polyhedra in `f64`.
//!
//! Each level leaf the piece reaches gets its own copy of the piece's
//! tree, so a copy leaf carries the references of the one leaf it stands
//! in and each lies on the path to it: [`crate::verify::check`]'s path
//! rule holds on a merged level.

use tags::collision::{Bsp, Bsp2dRef, Child, Child2d, Leaf, Node2d, Node3d, Plane};

use crate::cell::{
    BREAKABLE, Cell, Malformed, NO_SURFACE, Slot, V, narrowed, plane_of, pocket_planes, slots, wide,
};
use crate::{Error, Limits, NO_BREAKABLE, Result, TWO_SIDED, verify};

/// How far a piece's gate box stands off its vertices (world units).
pub const BOX_MARGIN: f32 = 0.05;

impl From<Malformed> for Error {
    fn from(m: Malformed) -> Self {
        Error::Invalid(m.0.into())
    }
}

/// What [`merge`] added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    /// For each leaf added, in order (leaf `first_leaf + i`), the level
    /// leaf whose space it stands in first: an added leaf takes that
    /// leaf's cluster.
    pub stand_ins: Vec<usize>,
    /// For each leaf added, every level leaf it stands in, the first being
    /// its stand-in.
    pub hosts: Vec<Vec<usize>>,
    /// Index of the first added leaf (the level's leaf count before).
    pub first_leaf: usize,
    /// Index of the first added surface (the level's surface count before).
    pub first_surface: usize,
    /// Level leaves the piece was put in.
    pub slots: usize,
}

/// Index offsets of the piece's blocks in the merged BSP.
#[derive(Clone, Copy)]
struct Base {
    planes: usize,
    nodes_2d: usize,
    surfaces: usize,
    edges: usize,
    vertices: usize,
    refs: usize,
}

fn shift_flagged(v: u16, by: usize) -> u16 {
    (v & 0x8000) | ((usize::from(v & 0x7fff) + by) as u16)
}

fn shift_2d(c: Child2d, b: Base) -> Child2d {
    match c {
        Child2d::Node(n) => Child2d::Node((usize::from(n) + b.nodes_2d) as u16),
        Child2d::Surface(NO_SURFACE) => Child2d::Surface(NO_SURFACE),
        Child2d::Surface(s) => Child2d::Surface((usize::from(s) + b.surfaces) as u16),
    }
}

fn shift(v: u16, by: usize) -> u16 {
    if v == u16::MAX {
        v
    } else {
        (usize::from(v) + by) as u16
    }
}

fn shift_ref(r: &Bsp2dRef, b: Base) -> Bsp2dRef {
    Bsp2dRef {
        plane: shift_flagged(r.plane, b.planes),
        node: if r.node == u16::MAX {
            r.node
        } else {
            shift_2d(r.target(), b).raw()
        },
    }
}

/// What a copy of a piece's tree must hold for the level leaf it stands
/// in: per piece leaf, the level references its cells touch and
/// the level leaves it stands in, in the order first reached.
struct Gather<'a> {
    level: &'a Bsp,
    piece: &'a Bsp,
    carried: Vec<Vec<Bsp2dRef>>,
    hosts: Vec<Vec<usize>>,
    /// The point to hollow ([`POCKET`]); cleared once the solid holding it
    /// is found.
    pocket: Option<V>,
    /// The piece node and side whose solid holds the pocket.
    hollow: Option<(usize, bool)>,
}

impl Gather<'_> {
    /// Walks the piece's subtree `c` over `cell`, inside level leaf
    /// `host`; `true` when it reaches the piece's solid there.
    fn walk(
        &mut self,
        c: Child,
        at: (usize, bool),
        cell: &Cell,
        host: usize,
        depth: usize,
    ) -> Result<bool> {
        if depth > self.piece.nodes.len() {
            return Err(Error::Invalid("the solid's 3D tree has a cycle".into()));
        }
        match c {
            Child::None => {
                if self.pocket.is_some_and(|p| cell.contains(p)) {
                    self.pocket = None;
                    self.hollow = Some(at);
                }
                Ok(true)
            }
            Child::Leaf(l) => {
                self.leaf(l as usize, cell, host)?;
                Ok(false)
            }
            Child::Node(n) => {
                let src = *self
                    .piece
                    .nodes
                    .get(n as usize)
                    .ok_or_else(|| Error::Invalid("the solid's 3D child names no node".into()))?;
                let (normal, d) = plane_of(self.piece, usize::from(src.plane))?;
                let mut solid = false;
                for (front, child) in [(false, src.back), (true, src.front)] {
                    let part = cell.clip(normal, d, front);
                    if !part.is_empty() {
                        solid |= self.walk(child, (n as usize, front), &part, host, depth + 1)?;
                    }
                }
                Ok(solid)
            }
        }
    }

    /// Piece leaf `l` reached over `cell` inside level leaf `host`: it
    /// carries each of the host's references whose plane `cell` touches.
    fn leaf(&mut self, l: usize, cell: &Cell, host: usize) -> Result<()> {
        if l >= self.piece.leaves.len() {
            return Err(Error::Invalid("a leaf of the solid is missing".into()));
        }
        let h = *self
            .level
            .leaves
            .get(host)
            .ok_or_else(|| Error::Invalid("a level leaf is missing".into()))?;
        if !self.hosts[l].contains(&host) {
            self.hosts[l].push(host);
        }
        if h.ref_count == 0 {
            return Ok(());
        }
        let first = h.first_ref as usize;
        let refs = self
            .level
            .refs
            .get(first..first + usize::from(h.ref_count))
            .ok_or_else(|| Error::Invalid("a level leaf's references run past the block".into()))?;
        for &r in refs {
            narrowed(self.level, r, cell, &mut self.carried[l])?;
        }
        Ok(())
    }
}

/// Merges `piece` (in the level's space, its materials the level's) into
/// `level`, as the module docs describe. Nothing changes when the piece's
/// solid reaches no open leaf (`slots` is 0), or when it fails (an index
/// past what [`Limits::HALO2`] holds, or a malformed tree).
pub fn merge(level: &mut Bsp, piece: &Bsp) -> Result<Merged> {
    merge_with(level, piece, &Limits::HALO2)
}

/// [`merge`] with other limits.
pub fn merge_with(level: &mut Bsp, piece: &Bsp, limits: &Limits) -> Result<Merged> {
    merge_pocket(level, piece, limits, None)
}

/// [`merge_with`] with `pocket`, a placed object's bounding centre in the
/// level's space: where the piece's solid holds it, each copy keeps a cube
/// of side `2 *` [`POCKET`] round it open (six nodes whose fronts are solid
/// and an open leaf with no references standing in the copy's level leaf,
/// so in its cluster). The engine finds an object's location (`0x000bf510`)
/// by the structure leaf at its bounding centre and, only when that is
/// solid, with the volume search at its bounding radius, which on a level
/// of solid objects tests thousands of surfaces apiece; a ray reaches the
/// pocket only through the piece's surface, where it has already hit.
pub fn merge_pocket(
    level: &mut Bsp,
    piece: &Bsp,
    limits: &Limits,
    pocket: Option<[f32; 3]>,
) -> Result<Merged> {
    if piece.nodes.is_empty() || piece.surfaces.is_empty() || piece.vertices.is_empty() {
        return Ok(Merged::default());
    }
    let base = Base {
        planes: level.planes.len(),
        nodes_2d: level.nodes_2d.len(),
        surfaces: level.surfaces.len(),
        edges: level.edges.len(),
        vertices: level.vertices.len(),
        refs: level.refs.len(),
    };
    let gate = base.planes + piece.planes.len();
    limits.check("plane", gate + 6 + if pocket.is_some() { 6 } else { 0 })?;
    limits.check("2D node", base.nodes_2d + piece.nodes_2d.len())?;
    limits.check("surface", base.surfaces + piece.surfaces.len())?;
    limits.check("edge", base.edges + piece.edges.len())?;
    limits.check("vertex", base.vertices + piece.vertices.len())?;
    limits.check("2D reference", base.refs + piece.refs.len())?;

    let mut out = level.clone();
    out.planes.extend_from_slice(&piece.planes);
    out.nodes_2d.extend(piece.nodes_2d.iter().map(|n| Node2d {
        plane: n.plane,
        back: shift_2d(n.back, base),
        front: shift_2d(n.front, base),
    }));
    out.surfaces.extend(piece.surfaces.iter().map(|s| {
        let mut s = *s;
        s.plane = shift_flagged(s.plane, base.planes);
        s.first_edge = shift(s.first_edge, base.edges);
        s.flags &= !BREAKABLE;
        s.breakable_surface = NO_BREAKABLE;
        s
    }));
    out.edges.extend(piece.edges.iter().map(|e| {
        let mut e = *e;
        e.start_vertex = shift(e.start_vertex, base.vertices);
        e.end_vertex = shift(e.end_vertex, base.vertices);
        e.forward_edge = shift(e.forward_edge, base.edges);
        e.reverse_edge = shift(e.reverse_edge, base.edges);
        e.left_surface = shift(e.left_surface, base.surfaces);
        e.right_surface = shift(e.right_surface, base.surfaces);
        e
    }));
    out.vertices.extend(piece.vertices.iter().map(|v| {
        let mut v = *v;
        v.edge = v.edge.wrapping_add(base.edges as u32);
        v
    }));
    out.refs.extend(piece.refs.iter().map(|r| shift_ref(r, base)));

    // The gate box: inside is every plane's back.
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &piece.vertices {
        for a in 0..3 {
            lo[a] = lo[a].min(f64::from(v.point[a]));
            hi[a] = hi[a].max(f64::from(v.point[a]));
        }
    }
    let m = f64::from(BOX_MARGIN);
    let (lo, hi): (V, V) = (lo.map(|v| v - m), hi.map(|v| v + m));
    for a in 0..3 {
        let mut n = [0.0f32; 3];
        n[a] = 1.0;
        out.planes.push(Plane([n[0], n[1], n[2], hi[a] as f32]));
        n[a] = -1.0;
        out.planes.push(Plane([n[0], n[1], n[2], -lo[a] as f32]));
    }
    // The pocket's six planes after the box's, inside each one's back.
    if let Some(c) = pocket {
        out.planes.extend(pocket_planes(c));
    }
    let pocket = pocket.map(wide);

    // The level leaves the piece's solid reaches, and what each one's copy
    // carries from it.
    struct Kept {
        slot: Slot,
        carried: Vec<Vec<Bsp2dRef>>,
        hosts: Vec<Vec<usize>>,
        hollow: Option<(usize, bool)>,
    }
    let mut kept: Vec<Kept> = Vec::new();
    for slot in slots(level, lo, hi)? {
        let mut cell = Cell::cube(lo, hi);
        for s in slot.path.iter().filter(|s| s.cuts) {
            cell = cell.clip(s.normal, s.d, s.front);
        }
        if cell.is_empty() {
            continue;
        }
        let mut gather = Gather {
            level: &*level,
            piece,
            carried: vec![Vec::new(); piece.leaves.len()],
            hosts: vec![Vec::new(); piece.leaves.len()],
            pocket,
            hollow: None,
        };
        // A leaf behind an earlier merge's shared copy is reached once per
        // gate in front of it: gated once.
        if gather.walk(Child::Node(0), (0, false), &cell, slot.leaf, 0)?
            && !kept.iter().any(|k| (k.slot.node, k.slot.front) == (slot.node, slot.front))
        {
            let (carried, hosts, hollow) = (gather.carried, gather.hosts, gather.hollow);
            kept.push(Kept { slot, carried, hosts, hollow });
        }
    }
    if kept.is_empty() {
        return Ok(Merged::default());
    }

    // One copy of the piece's nodes and leaves per level leaf, so each
    // copy leaf carries only the references of the one leaf it stands in
    // and every one of them lies on the path to it.
    let hollows = kept.iter().filter(|k| k.hollow.is_some()).count();
    limits.check("3D node", out.nodes.len() + (piece.nodes.len() + 6) * kept.len() + 6 * hollows)?;
    limits.check("leaf", out.leaves.len() + piece.leaves.len() * kept.len() + hollows)?;
    let mut merged = Merged {
        first_leaf: out.leaves.len(),
        first_surface: base.surfaces,
        ..Merged::default()
    };
    for mut k in kept {
        let (n0, l0) = (out.nodes.len(), out.leaves.len());
        let kid = |c: Child| -> Result<Child> {
            Ok(match c {
                Child::None => Child::None,
                Child::Node(i) if (i as usize) < piece.nodes.len() => Child::Node(i + n0 as u32),
                Child::Leaf(j) if (j as usize) < piece.leaves.len() => Child::Leaf(j + l0 as u32),
                _ => return Err(Error::Invalid("a 3D child of the solid is out of range".into())),
            })
        };
        for n in &piece.nodes {
            out.nodes.push(Node3d {
                plane: (usize::from(n.plane) + base.planes) as u16,
                back: kid(n.back)?,
                front: kid(n.front)?,
            });
        }
        for (j, src) in piece.leaves.iter().enumerate() {
            let carried = &k.carried[j];
            let leaf = if carried.is_empty() {
                Leaf {
                    flags: src.flags,
                    ref_count: src.ref_count,
                    first_ref: if src.ref_count == 0 {
                        0xffff
                    } else {
                        (src.first_ref as usize + base.refs) as u32
                    },
                }
            } else {
                let first = src.first_ref as usize;
                let own = if src.ref_count == 0 {
                    &[][..]
                } else {
                    piece
                        .refs
                        .get(first..first + usize::from(src.ref_count))
                        .ok_or_else(|| Error::Invalid("a leaf of the solid has references past the block".into()))?
                };
                let count = carried.len() + own.len();
                limits.check("leaf 2D reference", count)?;
                let at = out.refs.len();
                limits.check("2D reference", at + count)?;
                out.refs.extend_from_slice(carried);
                out.refs.extend(own.iter().map(|r| shift_ref(r, base)));
                // The compiler's rule: bit 0 where a reference reaches a
                // two-sided surface.
                let two_sided = out.refs[at..at + count].iter().any(|r| {
                    verify::reached(&out, r.target())
                        .into_iter()
                        .any(|s| out.surfaces.get(s).is_some_and(|s| s.flags & TWO_SIDED != 0))
                });
                Leaf {
                    flags: u8::from(two_sided),
                    ref_count: count as u8,
                    first_ref: at as u32,
                }
            };
            out.leaves.push(leaf);
            let hosts = std::mem::take(&mut k.hosts[j]);
            merged.stand_ins.push(hosts.first().copied().unwrap_or(k.slot.leaf));
            merged.hosts.push(if hosts.is_empty() { vec![k.slot.leaf] } else { hosts });
        }

        // The pocket: six nodes whose fronts are solid, ending in an open
        // leaf with no references in the level leaf's cluster, in place of
        // the solid that holds the centre.
        if let Some((at, front)) = k.hollow {
            let hole = out.leaves.len() as u32;
            out.leaves.push(Leaf { flags: 0, ref_count: 0, first_ref: 0xffff });
            merged.stand_ins.push(k.slot.leaf);
            merged.hosts.push(vec![k.slot.leaf]);
            let chain = out.nodes.len();
            for q in 0..6 {
                out.nodes.push(Node3d {
                    plane: (gate + 6 + q) as u16,
                    back: if q == 5 { Child::Leaf(hole) } else { Child::Node((chain + q + 1) as u32) },
                    front: Child::None,
                });
            }
            let parent = &mut out.nodes[n0 + at];
            let entry = Child::Node(chain as u32);
            if front {
                parent.front = entry;
            } else {
                parent.back = entry;
            }
        }

        // The level leaf behind the gate box.
        let first = out.nodes.len();
        for g in 0..6 {
            out.nodes.push(Node3d {
                plane: (gate + g) as u16,
                back: Child::Node((first + g + 1) as u32),
                front: Child::Leaf(k.slot.leaf as u32),
            });
        }
        out.nodes[first + 5].back = Child::Node(n0 as u32);
        let parent = &mut out.nodes[k.slot.node];
        let gated = Child::Node(first as u32);
        if k.slot.front {
            parent.front = gated;
        } else {
            parent.back = gated;
        }
        merged.slots += 1;
    }
    *level = out;
    Ok(merged)
}
