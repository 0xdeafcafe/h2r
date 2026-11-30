//! Automatic texture coordinates: `MeshOp::UvUnwrap`, the agent API's
//! `mesh.uv.unwrap` (docs/tools/mesh-edit/modeling.md, "Retopology, unwrap and
//! LODs").
//!
//! 1. **Seams**: an edge of the selected faces is a seam when it is on the
//!    selection's boundary or on other than two selected faces, flagged
//!    seam or sharp, or its faces meet at more than `angle` degrees.
//! 2. **Charts**: faces grow from the lowest unassigned face across
//!    non-seam edges while their normal is within `angle` of the seed's.
//!    A chart that is not a disc (one boundary loop, Euler characteristic
//!    1) is cut in two across its longest extent, and each part's
//!       connected pieces tried again.
//! 3. **Flatten**: each chart by least squares conformal maps (Lévy and
//!    others, 2002): per triangle, the Cauchy-Riemann conditions on the
//!    map from the triangle's own plane, weighted by the square root of
//!    its area, two vertices pinned, solved by conjugate gradients from
//!    the chart's projection on its mean plane. The result is kept when
//!    every triangle keeps its orientation and the boundary does not
//!    cross itself (so the chart does not overlap itself); otherwise the
//!    projection is, when it passes; otherwise the chart is cut and
//!    flattened again.
//! 4. **Pack**: each chart scaled to its surface area, turned to its
//!    smallest bounding box, and placed on shelves, tallest first, with
//!    `margin` (a fraction of the atlas side) round each; then all of it
//!    scaled into 0 to 1.
//!
//! The selected corners take the coordinates (pinned corners keep theirs)
//! and edges between charts are flagged seams. The selection and the
//! topology are unchanged.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::error::MeshError;
use crate::ids::{EdgeId, FaceId, VertId};
use crate::math::{self, Vec3};
use crate::mesh::{Mesh, edge_flags};
use crate::triangulate::triangulate;

/// One chart flattened: each vertex's coordinate.
type Flat = BTreeMap<VertId, [f64; 2]>;

impl Mesh {
    pub(crate) fn uv_unwrap(&mut self, angle: f32, margin: f32) -> Result<(), MeshError> {
        if !(angle.is_finite() && angle > 0.0 && angle <= 180.0) {
            return Err(MeshError::BadInput("angle must be above 0 and at most 180 degrees".into()));
        }
        if !(margin.is_finite() && (0.0..0.25).contains(&margin)) {
            return Err(MeshError::BadInput("margin must be at least 0 and under 0.25".into()));
        }
        let faces = self.selected_faces();
        if faces.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let region: HashSet<FaceId> = faces.iter().copied().collect();
        let normal: HashMap<FaceId, Vec3> = faces.iter().map(|&f| (f, self.face_normal(f))).collect();
        let cos = angle.to_radians().cos();
        let mut seams = HashSet::new();
        for &f in &faces {
            for e in self.face_edges(f) {
                let on: Vec<FaceId> = self.edge_faces(e).into_iter().filter(|g| region.contains(g)).collect();
                let seam = on.len() != 2
                    || on[0] == on[1]
                    || self.edge_flags(e) & (edge_flags::SEAM | edge_flags::SHARP) != 0
                    || math::dot(normal[&on[0]], normal[&on[1]]) < cos;
                if seam {
                    seams.insert(e);
                }
            }
        }
        // Charts by growth inside a normal cone.
        let mut chart_of: HashMap<FaceId, usize> = HashMap::new();
        let mut grown: Vec<Vec<FaceId>> = Vec::new();
        for &f in &faces {
            if chart_of.contains_key(&f) {
                continue;
            }
            let id = grown.len();
            let seed = normal[&f];
            let mut chart = vec![f];
            chart_of.insert(f, id);
            let mut queue = VecDeque::from([f]);
            while let Some(g) = queue.pop_front() {
                for e in self.face_edges(g) {
                    if seams.contains(&e) {
                        continue;
                    }
                    for h in self.edge_faces(e) {
                        if region.contains(&h) && !chart_of.contains_key(&h) && math::dot(normal[&h], seed) >= cos {
                            chart_of.insert(h, id);
                            chart.push(h);
                            queue.push_back(h);
                        }
                    }
                }
            }
            grown.push(chart);
        }
        // Discs, flattened.
        let mut pending: Vec<Vec<FaceId>> = grown.into_iter().flat_map(|c| self.discs(c)).collect();
        pending.reverse();
        let mut charts: Vec<(Vec<FaceId>, Flat)> = Vec::new();
        while let Some(chart) = pending.pop() {
            match self.flatten(&chart) {
                Some(flat) => charts.push((chart, flat)),
                None if chart.len() > 1 => {
                    for part in self.halves(&chart) {
                        pending.extend(self.discs(part));
                    }
                }
                None => {
                    return Err(MeshError::BadInput("a face cannot be flattened (it is degenerate)".into()));
                }
            }
        }
        pack(charts.iter_mut().map(|(_, flat)| flat).collect(), f64::from(margin));
        // Write the coordinates and mark the seams between charts.
        let mut chart_index: HashMap<FaceId, usize> = HashMap::new();
        for (i, (chart, _)) in charts.iter().enumerate() {
            for &f in chart {
                chart_index.insert(f, i);
            }
        }
        for (chart, flat) in &charts {
            for &f in chart {
                for l in self.face_loops(f) {
                    if !self.uv_selected(l) {
                        continue;
                    }
                    let [u, v] = flat[&self.loop_vert(l)];
                    self.set_uv(l, [u as f32, v as f32]);
                }
            }
        }
        let mut cut: BTreeSet<EdgeId> = BTreeSet::new();
        for &f in &faces {
            for e in self.face_edges(f) {
                let on: Vec<usize> =
                    self.edge_faces(e).into_iter().filter_map(|g| chart_index.get(&g).copied()).collect();
                if on.len() == 2 && on[0] != on[1] {
                    cut.insert(e);
                }
            }
        }
        for e in cut {
            self.e_mut(e).flags |= edge_flags::SEAM;
        }
        Ok(())
    }

    /// Whether the faces make a disc: every edge on at most two of them,
    /// one boundary loop through vertices with two boundary edges each,
    /// and V - E + F = 1.
    fn is_disc(&self, chart: &[FaceId]) -> bool {
        let mut verts = BTreeSet::new();
        let mut uses: BTreeMap<EdgeId, usize> = BTreeMap::new();
        for &f in chart {
            verts.extend(self.face_verts(f));
            for e in self.face_edges(f) {
                *uses.entry(e).or_default() += 1;
            }
        }
        if uses.values().any(|&n| n > 2) {
            return false;
        }
        let euler = verts.len() as i64 - uses.len() as i64 + chart.len() as i64;
        if euler != 1 {
            return false;
        }
        let boundary: Vec<EdgeId> = uses.iter().filter(|&(_, &n)| n == 1).map(|(&e, _)| e).collect();
        let mut at: BTreeMap<VertId, Vec<EdgeId>> = BTreeMap::new();
        for &e in &boundary {
            for v in self.edge_verts(e) {
                at.entry(v).or_default().push(e);
            }
        }
        if boundary.is_empty() || at.values().any(|es| es.len() != 2) {
            return false;
        }
        // One loop: walk it from the first edge.
        let first = boundary[0];
        let [start, mut v] = self.edge_verts(first);
        let mut e = first;
        let mut walked = 1;
        while v != start {
            let es = &at[&v];
            e = if es[0] == e { es[1] } else { es[0] };
            v = self.other_end(e, v);
            walked += 1;
            if walked > boundary.len() {
                return false;
            }
        }
        walked == boundary.len()
    }

    /// The chart as discs: itself, or its halves' connected pieces as
    /// discs in turn.
    fn discs(&self, chart: Vec<FaceId>) -> Vec<Vec<FaceId>> {
        if chart.len() == 1 || self.is_disc(&chart) {
            return vec![chart];
        }
        self.halves(&chart).into_iter().flat_map(|part| self.discs(part)).collect()
    }

    /// The chart cut across its longest extent at the median face
    /// centre, as connected pieces.
    fn halves(&self, chart: &[FaceId]) -> Vec<Vec<FaceId>> {
        let centres: Vec<(FaceId, Vec3)> = chart.iter().map(|&f| (f, self.face_center(f))).collect();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for (_, c) in &centres {
            for k in 0..3 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
        }
        let axis = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap_or(0);
        let mut sorted = centres;
        sorted.sort_by(|x, y| x.1[axis].total_cmp(&y.1[axis]).then(x.0.cmp(&y.0)));
        let mid = sorted.len() / 2;
        let mut out = Vec::new();
        for half in [&sorted[..mid], &sorted[mid..]] {
            let set: BTreeSet<FaceId> = half.iter().map(|&(f, _)| f).collect();
            out.extend(self.pieces(&set));
        }
        out
    }

    /// `set`'s faces in pieces connected across shared edges.
    fn pieces(&self, set: &BTreeSet<FaceId>) -> Vec<Vec<FaceId>> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for &f in set {
            if !seen.insert(f) {
                continue;
            }
            let mut piece = vec![f];
            let mut stack = vec![f];
            while let Some(g) = stack.pop() {
                for e in self.face_edges(g) {
                    for h in self.edge_faces(e) {
                        if set.contains(&h) && seen.insert(h) {
                            piece.push(h);
                            stack.push(h);
                        }
                    }
                }
            }
            piece.sort_unstable();
            out.push(piece);
        }
        out
    }

    /// The chart flattened without overlapping itself, or `None`.
    fn flatten(&self, chart: &[FaceId]) -> Option<Flat> {
        let mut index: BTreeMap<VertId, usize> = BTreeMap::new();
        let mut verts: Vec<VertId> = Vec::new();
        let mut tris: Vec<[usize; 3]> = Vec::new();
        let mut boundary: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut mean = [0.0f32; 3];
        for &f in chart {
            let fv = self.face_verts(f);
            let points: Vec<Vec3> = fv.iter().map(|&v| self.position(v)).collect();
            mean = math::add(mean, math::newell(&points));
            let ids: Vec<usize> = fv
                .iter()
                .map(|&v| {
                    *index.entry(v).or_insert_with(|| {
                        verts.push(v);
                        verts.len() - 1
                    })
                })
                .collect();
            for [a, b, c] in triangulate(&points) {
                tris.push([ids[a], ids[b], ids[c]]);
            }
            for k in 0..ids.len() {
                let (a, b) = (ids[k], ids[(k + 1) % ids.len()]);
                *boundary.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let boundary: Vec<(usize, usize)> = boundary.into_iter().filter(|&(_, n)| n == 1).map(|(e, _)| e).collect();
        let points: Vec<[f64; 3]> = verts.iter().map(|&v| self.position(v).map(f64::from)).collect();
        let mut n = math::normalize(mean);
        if n == [0.0; 3] {
            n = self.face_normal(chart[0]);
        }
        if n == [0.0; 3] {
            return None;
        }
        // The projection on the mean plane: u, w and n right-handed, so a
        // face wound counter-clockwise from the front stays so.
        let helper = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let u = math::normalize(math::cross(helper, n));
        let w = math::cross(n, u);
        let (u, w) = (u.map(f64::from), w.map(f64::from));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let projected: Vec<[f64; 2]> = points.iter().map(|&p| [dot(p, u), dot(p, w)]).collect();
        let lscm = lscm(&points, &tris, &projected);
        let flat = [lscm, Some(projected)]
            .into_iter()
            .flatten()
            .find(|uv| no_overlap(&points, &tris, &boundary, uv))?;
        // Scaled to the surface's area (the map keeps angles, not areas).
        let (mut space, mut plane) = (0.0, 0.0);
        for t in &tris {
            let [a, b, c] = t.map(|i| points[i]);
            space += len3(cross3(sub3(b, a), sub3(c, a))) * 0.5;
            plane += area2(flat[t[0]], flat[t[1]], flat[t[2]]).abs() * 0.5;
        }
        let s = if space > 0.0 && plane > 0.0 { (space / plane).sqrt() } else { 1.0 };
        Some(verts.into_iter().zip(flat).map(|(v, p)| (v, [p[0] * s, p[1] * s])).collect())
    }
}

fn dotv(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(p, q)| p * q).sum()
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn len3(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn area2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Least squares conformal coordinates for the chart, from `start`; `None`
/// when the chart has fewer than two distinct vertices to pin.
fn lscm(points: &[[f64; 3]], tris: &[[usize; 3]], start: &[[f64; 2]]) -> Option<Vec<[f64; 2]>> {
    let n = points.len();
    // Pin the two ends of the projection's longer extent.
    let extent = |k: usize| {
        let lo = start.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min);
        let hi = start.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max);
        hi - lo
    };
    let k = if extent(0) >= extent(1) { 0 } else { 1 };
    let p0 = (0..n).min_by(|&a, &b| start[a][k].total_cmp(&start[b][k]))?;
    let p1 = (0..n).max_by(|&a, &b| start[a][k].total_cmp(&start[b][k]))?;
    if p0 == p1 {
        return None;
    }
    // Free vertex columns: u at 2i, v at 2i + 1.
    let mut col = vec![usize::MAX; n];
    let mut free = 0;
    for i in 0..n {
        if i != p0 && i != p1 {
            col[i] = free;
            free += 1;
        }
    }
    let pinned = |i: usize| i == p0 || i == p1;
    // Rows: (entries, right-hand side).
    let mut rows: Vec<(Vec<(usize, f64)>, f64)> = Vec::new();
    for t in tris {
        let [a, b, c] = t.map(|i| points[i]);
        let e1 = sub3(b, a);
        let e2 = sub3(c, a);
        let l1 = len3(e1);
        let nrm = cross3(e1, e2);
        let twice = len3(nrm);
        if l1 <= 0.0 || twice <= 1e-14 * l1 * l1 {
            continue;
        }
        let x = e1.map(|v| v / l1);
        let y = cross3(nrm.map(|v| v / twice), x);
        let dot = |p: [f64; 3], q: [f64; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
        let q = [[0.0, 0.0], [l1, 0.0], [dot(e2, x), dot(e2, y)]];
        let weight = (twice * 0.5).sqrt();
        // The gradient of each corner's hat function.
        let g: Vec<[f64; 2]> = (0..3)
            .map(|j| {
                let (p, r) = (q[(j + 1) % 3], q[(j + 2) % 3]);
                [-(r[1] - p[1]) / twice, (r[0] - p[0]) / twice]
            })
            .collect();
        // u_y + v_x = 0 and v_y - u_x = 0.
        for conds in [[(1usize, 1.0f64), (0usize, 1.0f64)], [(0, -1.0), (1, 1.0)]] {
            let mut entries = Vec::with_capacity(6);
            let mut rhs = 0.0;
            for j in 0..3 {
                let i = t[j];
                let cu = weight * conds[0].1 * g[j][conds[0].0];
                let cv = weight * conds[1].1 * g[j][conds[1].0];
                if pinned(i) {
                    rhs -= cu * start[i][0] + cv * start[i][1];
                } else {
                    entries.push((2 * col[i], cu));
                    entries.push((2 * col[i] + 1, cv));
                }
            }
            rows.push((entries, rhs));
        }
    }
    let size = 2 * free;
    let apply = |x: &[f64]| {
        let mut out = vec![0.0; size];
        for (entries, _) in &rows {
            let r: f64 = entries.iter().map(|&(c, a)| a * x[c]).sum();
            for &(c, a) in entries {
                out[c] += a * r;
            }
        }
        out
    };
    let mut rhs = vec![0.0; size];
    for (entries, b) in &rows {
        for &(c, a) in entries {
            rhs[c] += a * b;
        }
    }
    let mut x = vec![0.0; size];
    for i in 0..n {
        if !pinned(i) {
            x[2 * col[i]] = start[i][0];
            x[2 * col[i] + 1] = start[i][1];
        }
    }
    let ax = apply(&x[..]);
    let mut r: Vec<f64> = rhs.iter().zip(&ax).map(|(b, a)| b - a).collect();
    let mut p = r.clone();
    let mut rs = dotv(&r, &r);
    let scale = dotv(&rhs, &rhs).max(1e-300);
    for _ in 0..(4 * size).clamp(50, 4000) {
        if rs <= 1e-24 * scale {
            break;
        }
        let ap = apply(&p[..]);
        let pap = dotv(&p, &ap);
        if !(pap > 0.0) {
            break;
        }
        let alpha = rs / pap;
        for i in 0..size {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        let next = dotv(&r, &r);
        let beta = next / rs;
        rs = next;
        for i in 0..size {
            p[i] = r[i] + beta * p[i];
        }
    }
    let out: Vec<[f64; 2]> = (0..n)
        .map(|i| if pinned(i) { start[i] } else { [x[2 * col[i]], x[2 * col[i] + 1]] })
        .collect();
    out.iter().all(|p| p[0].is_finite() && p[1].is_finite()).then_some(out)
}

/// Whether the flattened chart lies over itself: every triangle with area
/// in space keeps a positive orientation, and no two boundary edges that
/// share no end cross.
fn no_overlap(points: &[[f64; 3]], tris: &[[usize; 3]], boundary: &[(usize, usize)], uv: &[[f64; 2]]) -> bool {
    for t in tris {
        let [a, b, c] = t.map(|i| points[i]);
        let space = len3(cross3(sub3(b, a), sub3(c, a)));
        let reach = len3(sub3(b, a)).max(len3(sub3(c, a)));
        if space <= 1e-12 * reach * reach {
            continue;
        }
        let flat = area2(uv[t[0]], uv[t[1]], uv[t[2]]);
        if !(flat > 1e-9 * space) {
            return false;
        }
    }
    let crosses = |(a, b): (usize, usize), (c, d): (usize, usize)| {
        let (pa, pb, pc, pd) = (uv[a], uv[b], uv[c], uv[d]);
        let d1 = area2(pa, pb, pc);
        let d2 = area2(pa, pb, pd);
        let d3 = area2(pc, pd, pa);
        let d4 = area2(pc, pd, pb);
        d1 * d2 < 0.0 && d3 * d4 < 0.0
    };
    for (i, &e) in boundary.iter().enumerate() {
        for &f in &boundary[i + 1..] {
            if e.0 == f.0 || e.0 == f.1 || e.1 == f.0 || e.1 == f.1 {
                continue;
            }
            if crosses(e, f) {
                return false;
            }
        }
    }
    true
}

/// Turns each chart to its smallest box and packs the boxes on shelves
/// into 0 to 1 with `margin` round each.
fn pack(mut charts: Vec<&mut Flat>, margin: f64) {
    let mut boxes = Vec::with_capacity(charts.len());
    for flat in charts.iter_mut() {
        let pts: Vec<[f64; 2]> = flat.values().copied().collect();
        // The turn whose box is smallest, among the directions of the
        // chart's edges between consecutive hull points.
        let hull = hull(&pts);
        let mut best = (f64::INFINITY, 0.0f64);
        let mut angles = vec![0.0];
        for k in 0..hull.len() {
            let (a, b) = (hull[k], hull[(k + 1) % hull.len()]);
            angles.push((b[1] - a[1]).atan2(b[0] - a[0]));
        }
        for &th in &angles {
            let (c, sn) = (th.cos(), th.sin());
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for p in &hull {
                let q = [c * p[0] + sn * p[1], -sn * p[0] + c * p[1]];
                for k in 0..2 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
            let a = (hi[0] - lo[0]) * (hi[1] - lo[1]);
            if a < best.0 - 1e-12 * a.abs() {
                best = (a, th);
            }
        }
        let (c, sn) = (best.1.cos(), best.1.sin());
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in flat.values_mut() {
            let q = [c * p[0] + sn * p[1], -sn * p[0] + c * p[1]];
            *p = q;
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        for p in flat.values_mut() {
            *p = [p[0] - lo[0], p[1] - lo[1]];
        }
        boxes.push([hi[0] - lo[0], hi[1] - lo[1]]);
    }
    let total: f64 = boxes.iter().map(|b| b[0] * b[1]).sum();
    let gap = margin * total.max(1e-30).sqrt();
    let padded: f64 = boxes.iter().map(|b| (b[0] + gap) * (b[1] + gap)).sum();
    let widest = boxes.iter().map(|b| b[0]).fold(0.0, f64::max);
    let limit = padded.sqrt().max(widest + 2.0 * gap);
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| boxes[b][1].total_cmp(&boxes[a][1]).then(a.cmp(&b)));
    let mut at = vec![[0.0f64; 2]; boxes.len()];
    let (mut x, mut y, mut shelf, mut right) = (gap, gap, 0.0f64, 0.0f64);
    for i in order {
        let [w, h] = boxes[i];
        if x > gap && x + w + gap > limit {
            y += shelf + gap;
            x = gap;
            shelf = 0.0;
        }
        at[i] = [x, y];
        x += w + gap;
        right = right.max(x);
        shelf = shelf.max(h);
    }
    let side = right.max(y + shelf + gap).max(1e-30);
    for (i, flat) in charts.iter_mut().enumerate() {
        for p in flat.values_mut() {
            *p = [(p[0] + at[i][0]) / side, (p[1] + at[i][1]) / side];
        }
    }
}

/// The convex hull, counter-clockwise (Andrew's monotone chain).
fn hull(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && area2(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && area2(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}
