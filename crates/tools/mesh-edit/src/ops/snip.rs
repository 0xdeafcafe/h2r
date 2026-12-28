//! `Snip` and `Mesh::piece`: BSP surgery's kernel
//! (docs/apps/studio/bsp-surgery.md, "The rim and the caps").
//!
//! The **piece** is the selected faces. Its **rim** is where it meets the
//! rest: an edge with one piece face is the piece's foot, an edge with one
//! face outside it is the hole the piece leaves. Both are walked into
//! closed loops and capped with one face each (`add_fill_face`); a rim
//! that is not closed loops is refused, and the mesh is unchanged.
//!
//! A foot that lands, after a move or a copy, flat on one face facing it
//! is **stitched** into that face: a foot on the face's own corners is
//! welded to them, a foot inside the face is joined to its edges by a ring
//! of triangles, and the cap and the face go. Any other foot keeps its
//! cap: the piece is a closed shell resting where it landed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::attrs::Corner;
use crate::error::MeshError;
use crate::ids::{EdgeId, FaceId, VertId};
use crate::math::{self, Vec2, Vec3};
use crate::mesh::{Mesh, Poly, face_flags};
use crate::ops::Affine;

/// What `MeshOp::Snip` does with the piece.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnipTo {
    /// The piece goes; the hole it leaves is capped. Snip to instance
    /// does this to the structure after taking `Mesh::piece`.
    #[default]
    Remove,
    /// The piece is split off, its foot capped, the hole capped, and the
    /// piece moved.
    Move,
    /// A copy of the piece is split off, its foot capped, and moved.
    Copy,
}

/// How far off its plane a foot corner may lie, and how near two corners
/// must be to weld, world units.
const ON_PLANE: f32 = 0.01;
const WELD: f32 = 1e-4;

impl Mesh {
    /// The piece (the selected faces) and the edges of its foot and of the
    /// hole it would leave.
    fn rim(&self) -> Result<(BTreeSet<FaceId>, Vec<EdgeId>, Vec<EdgeId>), MeshError> {
        let piece: BTreeSet<FaceId> = self.selected_faces().into_iter().collect();
        if piece.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let edges: BTreeSet<EdgeId> = piece.iter().flat_map(|&f| self.face_edges(f)).collect();
        let (mut foot, mut hole) = (Vec::new(), Vec::new());
        for e in edges {
            let faces = self.edge_faces(e);
            let inside = faces.iter().filter(|f| piece.contains(f)).count();
            if inside == 1 {
                foot.push(e);
            }
            if faces.len() - inside == 1 {
                hole.push(e);
            }
        }
        Ok((piece, foot, hole))
    }

    /// The selected piece's rim by end points: its foot (edges with one
    /// piece face) and the hole it would leave (edges with one face
    /// outside it). What a refused snip draws.
    pub fn snip_rim(&self) -> Result<(Vec<[Vec3; 2]>, Vec<[Vec3; 2]>), MeshError> {
        let (_, foot, hole) = self.rim()?;
        let ends = |edges: Vec<EdgeId>| -> Vec<[Vec3; 2]> {
            edges.into_iter().map(|e| self.edge_verts(e).map(|v| self.position(v))).collect()
        };
        Ok((ends(foot), ends(hole)))
    }

    /// `edges` as closed vert cycles, or why they are not: `what` names
    /// them in the refusal.
    pub(crate) fn edge_cycles(&self, edges: &[EdgeId], what: &str) -> Result<Vec<Vec<VertId>>, MeshError> {
        let mut at: BTreeMap<VertId, Vec<EdgeId>> = BTreeMap::new();
        for &e in edges {
            for v in self.edge_verts(e) {
                at.entry(v).or_default().push(e);
            }
        }
        if let Some((&v, list)) = at.iter().find(|(_, l)| l.len() != 2) {
            let p = self.position(v);
            let how = if list.len() == 1 { "ends" } else { "crosses itself" };
            return Err(MeshError::BadInput(format!(
                "{what} is not a closed loop, so no face can fill it: it {how} at ({:.2}, {:.2}, {:.2})",
                p[0], p[1], p[2]
            )));
        }
        let mut used = BTreeSet::new();
        let mut cycles = Vec::new();
        for &e in edges {
            if !used.insert(e) {
                continue;
            }
            let [start, mut v] = self.edge_verts(e);
            let mut cur = e;
            let mut cycle = vec![start];
            while v != start {
                cycle.push(v);
                let list = &at[&v];
                cur = if list[0] == cur { list[1] } else { list[0] };
                used.insert(cur);
                v = self.other_end(cur, v);
            }
            cycles.push(cycle);
        }
        Ok(cycles)
    }

    /// The centre of the piece's foot (its rim corners), else of the
    /// piece's corners: where a snip turns about by default.
    pub fn snip_pivot(&self) -> Result<Vec3, MeshError> {
        let (piece, foot, _) = self.rim()?;
        let mut verts: BTreeSet<VertId> = foot.iter().flat_map(|&e| self.edge_verts(e)).collect();
        if verts.is_empty() {
            verts = piece.iter().flat_map(|&f| self.face_verts(f)).collect();
        }
        let points: Vec<Vec3> = verts.iter().map(|&v| self.position(v)).collect();
        Ok(math::centroid(&points))
    }

    /// `Snip`: see the module docs. `matrix` about `pivot` (default
    /// [`Self::snip_pivot`]) moves the piece or its copy. The moved piece
    /// and its foot are selected after a move or copy; the caps after a
    /// remove.
    pub(crate) fn snip(&mut self, to: SnipTo, matrix: [[f32; 4]; 3], pivot: Option<Vec3>) -> Result<(), MeshError> {
        let pivot = match pivot {
            Some(p) => p,
            None => self.snip_pivot()?,
        };
        let (piece, foot, hole) = self.rim()?;
        let feet = self.edge_cycles(&foot, "the piece's rim")?;
        let holes = match to {
            SnipTo::Copy => Vec::new(),
            _ => self.edge_cycles(&hole, "the hole the piece leaves")?,
        };
        let piece_edges: BTreeSet<EdgeId> = piece.iter().flat_map(|&f| self.face_edges(f)).collect();
        let piece_verts: BTreeSet<VertId> = piece.iter().flat_map(|&f| self.face_verts(f)).collect();
        if to == SnipTo::Remove {
            for &f in &piece {
                self.kill_face(f);
            }
            self.drop_loose(&piece_edges, &piece_verts);
            let caps = self.caps(holes)?;
            self.select_result(&[], &[], &caps);
            return Ok(());
        }
        // The piece's corners in its new place: copies of every corner a
        // face outside it also uses (Move), or of all of them (Copy).
        let mut copies = BTreeMap::new();
        for &v in &piece_verts {
            let shared = self.vert_faces(v).iter().any(|f| !piece.contains(f));
            if to == SnipTo::Copy || shared {
                self.copy_of(&mut copies, v);
            }
        }
        let mapped = |v: VertId| *copies.get(&v).unwrap_or(&v);
        let mut faces = Vec::new();
        for &f in &piece {
            let mut poly = self.face_poly(f);
            poly.verts = poly.verts.iter().map(|&v| mapped(v)).collect();
            poly.flags |= face_flags::LIGHTMAP_STALE;
            if to == SnipTo::Copy {
                poly.corners = poly.corners.iter().map(Corner::fresh).collect();
                poly.src = None;
                faces.push(self.add_face(&poly)?);
            } else {
                self.rebuild_face(f, &poly)?;
                faces.push(f);
            }
        }
        if to == SnipTo::Move {
            self.drop_loose(&piece_edges, &BTreeSet::new());
            self.caps(holes)?;
        }
        let feet: Vec<Vec<VertId>> = feet.into_iter().map(|c| c.into_iter().map(mapped).collect()).collect();
        let foot_caps = self.caps(feet)?;
        let moved: BTreeSet<VertId> = piece_verts.iter().map(|&v| mapped(v)).collect();
        self.move_verts(&moved, &Affine { rows: matrix }.about(pivot));
        let mut shell: BTreeSet<FaceId> = faces.iter().copied().collect();
        shell.extend(&foot_caps);
        let mut kept = Vec::new();
        for cap in foot_caps {
            if !self.stitch(cap, &shell)? {
                kept.push(cap);
            }
        }
        faces.retain(|&f| self.is_face(f));
        faces.extend(kept);
        self.select_result(&[], &[], &faces);
        Ok(())
    }

    /// Kills the edges of `edges` no face uses and the verts of `verts`
    /// no edge uses.
    pub(crate) fn drop_loose(&mut self, edges: &BTreeSet<EdgeId>, verts: &BTreeSet<VertId>) {
        for &e in edges {
            self.kill_edge_if_wire(e);
        }
        for &v in verts {
            self.kill_vert_if_loose(v);
        }
    }

    /// One cap face on each cycle.
    pub(crate) fn caps(&mut self, cycles: Vec<Vec<VertId>>) -> Result<Vec<FaceId>, MeshError> {
        cycles.into_iter().map(|c| self.add_fill_face(c)).collect()
    }

    /// The selected faces alone as a mesh of their own, their foot capped,
    /// moved so the foot's centre ([`Self::snip_pivot`]) is the origin;
    /// and that centre. What snip to instance keeps as a definition.
    pub fn piece(&self) -> Result<(Mesh, Vec3), MeshError> {
        let pivot = self.snip_pivot()?;
        let (piece, _, _) = self.rim()?;
        let mut m = self.clone();
        let all_edges: BTreeSet<EdgeId> = m.edge_ids().collect();
        let all_verts: BTreeSet<VertId> = m.vert_ids().collect();
        for f in m.face_ids().collect::<Vec<_>>() {
            if !piece.contains(&f) {
                m.kill_face(f);
            }
        }
        m.drop_loose(&all_edges, &all_verts);
        let foot: Vec<EdgeId> = m.edge_ids().filter(|&e| m.edge_face_count(e) == 1).collect();
        let feet = m.edge_cycles(&foot, "the piece's rim")?;
        m.caps(feet)?;
        let verts: BTreeSet<VertId> = m.vert_ids().collect();
        m.move_verts(&verts, &Affine::translate(math::scale(pivot, -1.0)));
        m.select.clear();
        if let Err(errors) = m.validate() {
            return Err(MeshError::Invalid(errors.join("; ")));
        }
        Ok((m, pivot))
    }

    // The inspector, face finder and actual weld must agree on what fits.
    fn accepts_foot(&self, face: FaceId, normal: Vec3, points: &[Vec3]) -> Result<(), u8> {
        let n = self.face_normal(face);
        if math::dot(n, normal) >= -0.9999 { return Err(1); }
        let d = math::dot(n, self.face_center(face));
        if !points.iter().all(|&p| (math::dot(n, p) - d).abs() <= ON_PLANE) { return Err(2); }
        if !points.iter().all(|&p| self.covers(face, p)) { return Err(3); }
        Ok(())
    }

    /// Why a generated cap on the selected shell survived a stitch.
    pub fn kept_foot_reason(&self, cap: FaceId) -> &'static str {
        let shell: BTreeSet<_> = self.selection().faces().collect();
        let normal = self.face_normal(cap);
        let points = self.face_positions(cap);
        let best = self.face_ids().filter(|g| !shell.contains(g))
            .map(|g| self.accepts_foot(g, normal, &points).err().unwrap_or(4)).max();
        match best {
            Some(4) => "The corners do not weld and there is no clear ring around the foot",
            Some(3) => "No single face contains the whole foot",
            Some(2) => "The foot is off the plane of the facing surfaces",
            _ => "No surface faces the foot",
        }
    }

    /// A nearby face that can contain this cap when centred on it.
    /// No rotation, scaling or topology changes. Only the weld can prove a ring.
    pub fn flat_landing(&self, cap: FaceId, shell: &[FaceId]) -> Option<Vec3> {
        if !self.is_face(cap) { return None; }
        let shell: BTreeSet<_> = shell.iter().copied().collect();
        let normal = self.face_normal(cap);
        let points = self.face_positions(cap);
        let centre = self.face_center(cap);
        self.face_ids().filter(|g| !shell.contains(g)).filter_map(|g| {
            if math::dot(self.face_normal(g), normal) >= -0.9999 { return None; }
            let at = self.face_center(g);
            let by = math::sub(at, centre);
            let moved: Vec<_> = points.iter().map(|&p| math::add(p, by)).collect();
            self.accepts_foot(g, normal, &moved).ok()?;
            Some(at)
        }).min_by(|a, b| math::dist2(*a, centre).total_cmp(&math::dist2(*b, centre)))
    }

    /// Stitches foot cap `cap` into the face it landed flat on, if one
    /// takes it (see the module docs); `shell` is the piece's faces, which
    /// never take it. Whether it was stitched.
    pub(super) fn stitch(&mut self, cap: FaceId, shell: &BTreeSet<FaceId>) -> Result<bool, MeshError> {
        let (cn, cp) = (self.face_normal(cap), self.face_positions(cap));
        let Some(g) = self.face_ids().find(|&g| {
            !shell.contains(&g) && self.accepts_foot(g, cn, &cp).is_ok()
        }) else {
            return Ok(false);
        };
        let cap_verts = self.face_verts(cap);
        let g_verts = self.face_verts(g);
        // On the face's own corners: weld the foot to them.
        if cap_verts.len() == g_verts.len() {
            let near = |v: VertId| {
                g_verts.iter().copied().find(|&w| math::dist2(self.position(v), self.position(w)) <= WELD * WELD)
            };
            let map: Option<BTreeMap<VertId, VertId>> = cap_verts.iter().map(|&v| near(v).map(|w| (v, w))).collect();
            if let Some(map) = map {
                let users: BTreeSet<FaceId> = cap_verts.iter().flat_map(|&v| self.vert_faces(v)).collect();
                let edges: BTreeSet<EdgeId> = cap_verts.iter().flat_map(|&v| self.vert_edges(v)).collect();
                self.kill_face(cap);
                self.kill_face(g);
                for f in users.into_iter().filter(|&f| f != cap && f != g) {
                    let mut poly = self.face_poly(f);
                    poly.verts = poly.verts.iter().map(|v| *map.get(v).unwrap_or(v)).collect();
                    self.rebuild_face(f, &poly)?;
                }
                self.drop_loose(&edges, &cap_verts.iter().copied().collect());
                return Ok(true);
            }
        }
        // Inside the face: a ring of triangles from its edges to the foot.
        if cp.iter().any(|&p| !self.covers_strictly(g, p)) {
            return Ok(false);
        }
        let Some(tris) = self.stitch_ring(g, cap) else { return Ok(false) };
        let template = self.face_poly(g);
        let uv = PlaneMap::new(self, g);
        let gn = self.face_normal(g);
        self.kill_face(cap);
        self.kill_face(g);
        for t in tris {
            let points = t.map(|v| self.position(v));
            let mut verts = t.to_vec();
            if math::dot(math::cross(math::sub(points[1], points[0]), math::sub(points[2], points[0])), gn) < 0.0 {
                verts.reverse();
            }
            let corners = verts
                .iter()
                .map(|&v| {
                    let mut c = Corner::default().fresh();
                    let p = self.position(v);
                    if let Some(map) = &uv {
                        (c.uv, c.lightmap) = (map.uv(p), map.lightmap(p));
                    }
                    c.normal = gn;
                    c
                })
                .collect();
            let poly = Poly {
                verts,
                corners,
                material: template.material,
                group: template.group,
                flags: face_flags::LIGHTMAP_STALE,
                src: None,
            };
            self.add_face(&poly)?;
        }
        Ok(true)
    }

    /// Face `f`'s corners projected to 2D on its plane, and `p`'s.
    fn flat(&self, f: FaceId, p: Vec3) -> (Vec<Vec2>, Vec2) {
        let n = self.face_normal(f);
        let axis = (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())).unwrap_or(2);
        let (u, v) = match axis {
            0 => (1, 2),
            1 => (2, 0),
            _ => (0, 1),
        };
        let poly = self.face_positions(f).iter().map(|q| [q[u], q[v]]).collect();
        (poly, [p[u], p[v]])
    }

    /// Whether `p` projects inside face `f` or onto its edges.
    fn covers(&self, f: FaceId, p: Vec3) -> bool {
        let (poly, q) = self.flat(f, p);
        inside(&poly, q, -ON_PLANE)
    }

    /// Whether `p` projects inside face `f`, clear of its edges.
    fn covers_strictly(&self, f: FaceId, p: Vec3) -> bool {
        let (poly, q) = self.flat(f, p);
        inside(&poly, q, ON_PLANE)
    }

    /// Triangles joining face `outer`'s corners to the cap `inner` inside
    /// it, zipped round the inner loop's centre. `None` when either loop
    /// does not turn steadily round that centre (the zip would fold).
    fn stitch_ring(&self, outer: FaceId, inner: FaceId) -> Option<Vec<[VertId; 3]>> {
        let n = self.face_normal(outer);
        let (a, b) = basis(n);
        let mut o = self.face_verts(outer);
        let mut i = self.face_verts(inner);
        let c = self.face_center(inner);
        let angle = |v: VertId| {
            let d = math::sub(self.position(v), c);
            math::dot(d, b).atan2(math::dot(d, a))
        };
        // Both loops counter-clockwise about the face's normal.
        let turn = |loop_: &[VertId]| -> f32 {
            let pts: Vec<Vec3> = loop_.iter().map(|&v| self.position(v)).collect();
            math::dot(math::newell(&pts), n)
        };
        if turn(&o) < 0.0 {
            o.reverse();
        }
        if turn(&i) < 0.0 {
            i.reverse();
        }
        // Unwrapped angles from the inner loop's first corner, rising.
        let start = angle(i[0]);
        let unwrap = |x: f32| (x - start).rem_euclid(std::f32::consts::TAU);
        let first = (0..o.len()).min_by(|&x, &y| unwrap(angle(o[x])).total_cmp(&unwrap(angle(o[y]))))?;
        o.rotate_left(first);
        let steady = |l: &[VertId]| -> Option<Vec<f32>> {
            let mut out: Vec<f32> = l.iter().map(|&v| unwrap(angle(v))).collect();
            if out.windows(2).any(|w| w[1] <= w[0]) {
                return None;
            }
            out.push(out[0] + std::f32::consts::TAU);
            Some(out)
        };
        let (ao, ai) = (steady(&o)?, steady(&i)?);
        let (no, ni) = (o.len(), i.len());
        let (mut x, mut y) = (0, 0);
        let mut tris = Vec::with_capacity(no + ni);
        while x < no || y < ni {
            if y == ni || (x < no && ao[x + 1] <= ai[y + 1]) {
                tris.push([o[x], o[(x + 1) % no], i[y % ni]]);
                x += 1;
            } else {
                tris.push([o[x % no], i[(y + 1) % ni], i[y]]);
                y += 1;
            }
        }
        Some(tris)
    }
}

/// Two unit vectors across normal `n`, `a x b = n`.
fn basis(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let a = math::normalize(math::cross(helper, n));
    (a, math::cross(n, a))
}

/// Even-odd point in polygon, `margin` from the edges: positive keeps
/// points that close to an edge out, negative lets them in.
fn inside(poly: &[Vec2], p: Vec2, margin: f32) -> bool {
    let n = poly.len();
    let mut odd = false;
    let mut near = f32::INFINITY;
    for k in 0..n {
        let (a, b) = (poly[k], poly[(k + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
        near = near.min(segment_distance(a, b, p));
    }
    if margin >= 0.0 { odd && near > margin } else { odd || near <= -margin }
}

fn segment_distance(a: Vec2, b: Vec2, p: Vec2) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) };
    let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (qx * qx + qy * qy).sqrt()
}

/// Face texture and lightmap coordinates as a map of the face's plane,
/// fitted to three of its corners, for the triangles that replace it.
struct PlaneMap {
    origin: Vec3,
    e: [Vec3; 2],
    uv: [Vec2; 3],
    lightmap: [Vec2; 3],
}

impl PlaneMap {
    fn new(mesh: &Mesh, f: FaceId) -> Option<PlaneMap> {
        let p = mesh.face_positions(f);
        let c = mesh.face_corners(f);
        let n = p.len();
        // The widest corner triple, so the fit is well conditioned.
        let mut best = None;
        let mut area = 0.0;
        for j in 1..n - 1 {
            let a = math::length(math::cross(math::sub(p[j], p[0]), math::sub(p[j + 1], p[0])));
            if a > area {
                area = a;
                best = Some(j);
            }
        }
        let j = best?;
        Some(PlaneMap {
            origin: p[0],
            e: [math::sub(p[j], p[0]), math::sub(p[j + 1], p[0])],
            uv: [c[0].uv, c[j].uv, c[j + 1].uv],
            lightmap: [c[0].lightmap, c[j].lightmap, c[j + 1].lightmap],
        })
    }

    /// `p`'s coordinates `(s, t)` along the two edges.
    fn coords(&self, p: Vec3) -> (f32, f32) {
        let d = math::sub(p, self.origin);
        let (e0, e1) = (self.e[0], self.e[1]);
        let (a, b, c) = (math::dot(e0, e0), math::dot(e0, e1), math::dot(e1, e1));
        let (r0, r1) = (math::dot(d, e0), math::dot(d, e1));
        let det = a * c - b * b;
        if det.abs() < 1e-12 {
            return (0.0, 0.0);
        }
        ((r0 * c - r1 * b) / det, (r1 * a - r0 * b) / det)
    }

    fn at(&self, k: &[Vec2; 3], p: Vec3) -> Vec2 {
        let (s, t) = self.coords(p);
        [
            k[0][0] + s * (k[1][0] - k[0][0]) + t * (k[2][0] - k[0][0]),
            k[0][1] + s * (k[1][1] - k[0][1]) + t * (k[2][1] - k[0][1]),
        ]
    }

    fn uv(&self, p: Vec3) -> Vec2 {
        self.at(&self.uv, p)
    }

    fn lightmap(&self, p: Vec3) -> Vec2 {
        self.at(&self.lightmap, p)
    }
}

#[cfg(test)]
#[path = "snip_tests.rs"]
mod tests;
