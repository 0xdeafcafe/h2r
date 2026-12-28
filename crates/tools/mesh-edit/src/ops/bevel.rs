//! `Bevel`: each selected edge replaced by a strip of one face.

use std::collections::{BTreeMap, BTreeSet};

use crate::attrs::{Corner, blend_skins};
use crate::error::MeshError;
use crate::ids::{EdgeId, FaceId, LoopId, VertId};
use crate::math::{self, Vec2, Vec3};
use crate::mesh::{Mesh, Poly, face_flags};

/// Where a face's corner goes once edges at its vertex are bevelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Spot {
    /// It stays at the vertex.
    Stay,
    /// Along this edge, which is not bevelled itself.
    Cut(EdgeId),
    /// Into the face: both of the corner's edges are bevelled.
    Meet,
}

/// The corners round an end of a bevelled edge, in the order their edges
/// join them, and how many of those edges are bevelled.
struct Fan {
    v: VertId,
    loops: Vec<LoopId>,
    bevelled: usize,
}

/// What a bevel does, read off before anything changes.
#[derive(Default)]
struct Plan {
    fans: Vec<Fan>,
    spots: BTreeMap<LoopId, Vec<Spot>>,
    /// The edges cut short, each with the end it is cut from.
    cuts: BTreeSet<(EdgeId, VertId)>,
    /// The first corners of the bevelled edges whose strip passes through
    /// the vertex there, for other faces still use it.
    through: BTreeSet<LoopId>,
}

/// A corner of a face to be: its vertex, its attributes and the corner it
/// comes from.
type Made = (VertId, Corner, LoopId);

fn bad(what: &str) -> MeshError {
    MeshError::BadInput(what.into())
}

fn poly_of(like: &Poly, corners: impl IntoIterator<Item = (VertId, Corner)>) -> Poly {
    let (verts, corners) = corners.into_iter().unzip();
    Poly { verts, corners, material: like.material, group: like.group, flags: like.flags | face_flags::LIGHTMAP_STALE, src: None }
}

impl Mesh {
    /// Whether `Bevel` takes the selected edges, or what it refuses them
    /// for.
    pub fn can_bevel(&self) -> Result<(), MeshError> {
        let edges = self.selected_edges();
        if edges.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        self.bevel_plan(&edges).map(drop)
    }

    /// `Bevel`: each selected edge, which must have two faces that run it
    /// in opposite directions, is replaced by a strip face. At each end the
    /// edges beside it are cut at `width` from the end (at most half of the
    /// edge, or two fifths when it is cut from both ends); where the edge
    /// beside it is bevelled too, the face between them has its corner
    /// moved in by `width` from both. The strip joins the four, and where
    /// two bevelled edges or more meet, a face fills what is left between
    /// the strips. A vertex no face is left on is removed. The strip takes
    /// material and group from the first face, coordinates from the faces
    /// it joins, and a flat normal. Selects the new faces. For an edge
    /// whose ends each have three edges: V +2, E +3, F +1.
    pub(crate) fn bevel(&mut self, width: f32) -> Result<(), MeshError> {
        if !width.is_finite() || width <= 0.0 {
            return Err(bad("width: more than zero"));
        }
        let edges = self.selected_edges();
        if edges.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let plan = self.bevel_plan(&edges)?;
        let made = self.bevel_corners(&plan, width);

        // Every face to be is read off the mesh as it was.
        let moved = plan.spots.iter().filter(|(_, spots)| spots[..] != [Spot::Stay]);
        let faces: BTreeSet<FaceId> = moved.map(|(&l, _)| self.loop_face(l)).collect();
        let mut rebuilt = Vec::with_capacity(faces.len());
        for f in faces {
            let mut corners = Vec::new();
            for l in self.face_loops(f) {
                match made.get(&l) {
                    Some(new) => corners.extend(new.iter().map(|&(v, c, _)| (v, c))),
                    None => corners.push((self.loop_vert(l), self.corner(l))),
                }
            }
            rebuilt.push((f, poly_of(&self.face_poly(f), corners)));
        }
        let mut added = Vec::new();
        for &e in &edges {
            added.push(self.bevel_strip(e, &plan, &made));
        }
        for fan in plan.fans.iter().filter(|fan| fan.bevelled > 1) {
            self.bevel_middle(fan, &made, &mut added);
        }

        for (f, poly) in &rebuilt {
            self.rebuild_face(*f, poly)?;
        }
        let mut new = Vec::with_capacity(added.len());
        for poly in added {
            let f = self.add_face(&Poly { flags: face_flags::LIGHTMAP_STALE, ..poly })?;
            self.flat_normals(f);
            new.push(f);
        }
        for e in edges.into_iter().chain(plan.cuts.iter().map(|&(e, _)| e)) {
            self.kill_edge_if_wire(e);
        }
        for fan in &plan.fans {
            self.kill_vert_if_loose(fan.v);
        }
        self.select_result(&[], &[], &new);
        Ok(())
    }

    /// Checks every selected edge and reads off where each corner at its
    /// ends goes, before anything changes.
    fn bevel_plan(&self, edges: &[EdgeId]) -> Result<Plan, MeshError> {
        let bevelled: BTreeSet<EdgeId> = edges.iter().copied().collect();
        let mut plan = Plan::default();
        for &e in edges {
            let [l1, l2] = self.edge_loops(e)[..] else { return Err(MeshError::NotBoundary) };
            if self.loop_face(l1) == self.loop_face(l2) || self.loop_vert(l1) == self.loop_vert(l2) {
                return Err(bad("a bevelled edge needs two faces that run it in opposite directions"));
            }
            for start in [l1, l2] {
                if !plan.spots.contains_key(&start) {
                    self.plan_end(start, &bevelled, &mut plan)?;
                }
            }
        }
        Ok(plan)
    }

    /// Plans the end that the bevelled edge of `start` leaves from.
    fn plan_end(&self, start: LoopId, bevelled: &BTreeSet<EdgeId>, plan: &mut Plan) -> Result<(), MeshError> {
        let v = self.loop_vert(start);
        let loops = self.corners_round(start)?;
        let sides = |l: LoopId| [self.loop_edge(self.loop_prev(l)), self.loop_edge(l)];
        let mut cuts = BTreeSet::new();
        let mut ends = BTreeSet::new();
        for &l in &loops {
            let [into, out] = sides(l);
            ends.extend([into, out].into_iter().filter(|e| bevelled.contains(e)));
            match [into, out].map(|e| bevelled.contains(&e)) {
                [true, false] => cuts.insert(out),
                [false, true] => cuts.insert(into),
                _ => false,
            };
        }
        if ends.len() == 1 && cuts.len() < 2 {
            return Err(bad("a bevelled edge ends at a vertex of two edges"));
        }
        let mut stays = false;
        for &l in &loops {
            let [into, out] = sides(l);
            let spots = match [into, out].map(|e| bevelled.contains(&e)) {
                [true, true] => vec![Spot::Meet],
                [true, false] => vec![Spot::Cut(out)],
                [false, true] => vec![Spot::Cut(into)],
                [false, false] => match [into, out].map(|e| cuts.contains(&e)) {
                    [true, true] => vec![Spot::Cut(into), Spot::Cut(out)],
                    [true, false] => vec![Spot::Cut(into), Spot::Stay],
                    [false, true] => vec![Spot::Stay, Spot::Cut(out)],
                    [false, false] => vec![Spot::Stay],
                },
            };
            stays |= spots.contains(&Spot::Stay);
            plan.spots.insert(l, spots);
        }
        if ends.len() == 1 && stays {
            plan.through.insert(start);
        }
        plan.cuts.extend(cuts.into_iter().map(|e| (e, v)));
        plan.fans.push(Fan { v, loops, bevelled: ends.len() });
        Ok(())
    }

    /// The other face's loop on the edge of `l`, which must run the edge
    /// the other way. `None` on a border.
    fn loop_across(&self, l: LoopId) -> Result<Option<LoopId>, MeshError> {
        match self.edge_loops(self.loop_edge(l))[..] {
            [_] => Ok(None),
            [a, b] if self.loop_vert(a) != self.loop_vert(b) => Ok(Some(if a == l { b } else { a })),
            _ => Err(bad("the faces round a bevelled edge's end do not join one to the next")),
        }
    }

    /// The corners round the vertex of `start`, each joined to the next by
    /// the edge it leaves along: from the border when there is one, else
    /// from the one after `start` round to it.
    fn corners_round(&self, start: LoopId) -> Result<Vec<LoopId>, MeshError> {
        let mut first = start;
        while let Some(l) = self.loop_across(self.loop_prev(first))? {
            if l == start {
                break;
            }
            first = l;
        }
        let mut round = vec![first];
        let mut last = first;
        while let Some(l) = self.loop_across(last)? {
            last = self.loop_next(l);
            if last == first {
                break;
            }
            round.push(last);
        }
        Ok(round)
    }

    /// Makes the new vertices, and gives every corner the plan moves what
    /// takes its place, in the face's order.
    fn bevel_corners(&mut self, plan: &Plan, width: f32) -> BTreeMap<LoopId, Vec<Made>> {
        let mut cut = BTreeMap::new();
        for &(e, v) in &plan.cuts {
            let far = self.other_end(e, v);
            let (from, to) = (self.position(v), self.position(far));
            let len = math::length(math::sub(to, from));
            let most = if plan.cuts.contains(&(e, far)) { 0.4 } else { 0.5 };
            let t = if len > 0.0 { (width / len).min(most) } else { most };
            let skin = blend_skins(&[(self.skin(v), 1.0 - t), (self.skin(far), t)]);
            cut.insert((e, v), (self.add_vert(math::lerp(from, to, t), skin), t));
        }
        let mut made = BTreeMap::new();
        for (&l, spots) in &plan.spots {
            let v = self.loop_vert(l);
            let own = self.corner(l);
            let mut corners = Vec::with_capacity(spots.len());
            for spot in spots {
                let (at, corner) = match *spot {
                    Spot::Stay => (v, own),
                    Spot::Cut(e) => {
                        let (at, t) = cut[&(e, v)];
                        let far = if e == self.loop_edge(l) { self.loop_next(l) } else { self.loop_prev(l) };
                        (at, own.lerp(&self.corner(far), t))
                    }
                    Spot::Meet => {
                        let (at, along) = self.meeting(l, width);
                        let ends = [self.loop_prev(l), self.loop_next(l)].map(|x| self.corner(x));
                        let mix = |a: Vec2, [b, c]: [Vec2; 2]| {
                            [0, 1].map(|i| a[i] + along[0] * (b[i] - a[i]) + along[1] * (c[i] - a[i]))
                        };
                        let uv = mix(own.uv, ends.map(|c| c.uv));
                        let lightmap = mix(own.lightmap, ends.map(|c| c.lightmap));
                        let skin = self.skin(v);
                        (self.add_vert(at, skin), Corner { uv, lightmap, ..own.fresh() })
                    }
                };
                corners.push((at, corner, l));
            }
            made.insert(l, corners);
        }
        made
    }

    /// The point `width` in from both edges of the corner `l`, and how far
    /// along each (to the corner before, to the one after) it is. Not past
    /// the middle of either edge, nor so far that the face turns over.
    fn meeting(&self, l: LoopId, width: f32) -> (Vec3, [f32; 2]) {
        let f = self.loop_face(l);
        let at = self.position(self.loop_vert(l));
        let [to_last, to_next] =
            [self.loop_prev(l), self.loop_next(l)].map(|x| math::sub(self.position(self.loop_vert(x)), at));
        let [a, b] = [to_last, to_next].map(math::length);
        if a <= 0.0 || b <= 0.0 {
            return (at, [0.0; 2]);
        }
        let outline = self.face_positions(f);
        let round: f32 = (0..outline.len())
            .map(|i| math::length(math::sub(outline[(i + 1) % outline.len()], outline[i])))
            .sum();
        let width = width.min(math::length(math::newell(&outline)) * 0.5 / round);
        let up = self.face_normal(f);
        let (last, next) = (math::scale(to_last, 1.0 / a), math::scale(to_next, 1.0 / b));
        let (cos, sin) = (math::dot(last, next), math::dot(math::cross(next, last), up));
        if sin.abs() < 1e-3 && cos < 0.0 {
            // The two edges run straight on.
            return (math::add(at, math::scale(math::cross(up, next), width)), [0.0; 2]);
        }
        let by = (width / sin.abs()).min(0.5 * a.min(b) / (1.0 + cos)).copysign(sin);
        (math::add(at, math::scale(math::add(last, next), by)), [by / a, by / b])
    }

    /// The face in place of the bevelled edge `e`.
    fn bevel_strip(&self, e: EdgeId, plan: &Plan, made: &BTreeMap<LoopId, Vec<Made>>) -> Poly {
        let mut corners = Vec::with_capacity(6);
        let loops = self.edge_loops(e);
        for &l in &loops {
            // A corner with a bevelled edge has one corner in its place.
            for end in [self.loop_next(l), l] {
                let (v, corner, _) = made[&end][0];
                corners.push((v, corner.fresh()));
            }
            if plan.through.contains(&l) {
                corners.push((self.loop_vert(l), self.corner(l).fresh()));
            }
        }
        poly_of(&self.face_poly(self.loop_face(loops[0])), corners)
    }

    /// The faces between the strips that meet at `fan`: one, or one each
    /// side of the vertex when faces on both sides still use it.
    fn bevel_middle(&self, fan: &Fan, made: &BTreeMap<LoopId, Vec<Made>>, out: &mut Vec<Poly>) {
        let mut ring: Vec<Made> = fan.loops.iter().flat_map(|l| made[l].iter().copied()).collect();
        ring.dedup_by_key(|x| x.0);
        while ring.len() > 1 && ring[0].0 == ring[ring.len() - 1].0 {
            ring.pop();
        }
        if let Some(i) = ring.iter().position(|x| x.0 == fan.v) {
            ring.rotate_left(i);
        }
        let mut parts: Vec<Vec<Made>> = Vec::new();
        for corner in ring {
            match parts.last_mut() {
                Some(part) if corner.0 != fan.v => part.push(corner),
                _ => parts.push(vec![corner]),
            }
        }
        for part in parts.into_iter().filter(|part| part.len() > 2) {
            let like = self.face_poly(self.loop_face(part[0].2));
            // The corners go round the vertex against the winding.
            out.push(poly_of(&like, part.into_iter().rev().map(|(v, corner, _)| (v, corner.fresh()))));
        }
    }
}
