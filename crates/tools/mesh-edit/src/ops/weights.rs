//! Skin weights as operations (docs/tools/anim-edit/animation-documents.md,
//! "The rig"): which nodes a vertex follows, and how much.
//!
//! - **Bind** ([`Bind`]) weights a mesh to bones. A vertex starts on the
//!   nearest bone that lies behind its surface, and each bone's distance to
//!   every other vertex is measured along the mesh's edges from there. A
//!   hand that rests on a hip is next to it through the air and far from it
//!   along the skin, so the hip does not follow the hand.
//! - **Paint** ([`WeightStroke`]) adds, takes away, smooths or sets one
//!   node's weight inside a ball swept along a path. The other nodes keep
//!   their shares of what is left.
//! - **Set** gives vertices exact weights.
//!
//! A vertex always has weights that sum to one (255) on at most four nodes.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

use serde::{Deserialize, Serialize};

use crate::attrs::{MAX_INFLUENCES, Skin};
use crate::error::MeshError;
use crate::ids::VertId;
use crate::math::{self, Vec3};
use crate::mesh::Mesh;
use crate::ops::Falloff;

/// A share of a vertex below this part of the whole is dropped when a mesh
/// is bound, so the middle of a limb follows its own bone alone.
const LEAST_SHARE: f32 = 0.01;
/// A vertex starts on every bone behind it within this many times its
/// nearest one's distance: both, at a joint.
const AS_NEAR: f32 = 1.5;

/// The vertices a weight operation writes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeightsOn {
    #[default]
    All,
    /// The selection's.
    Selected,
    /// Those that follow no node yet.
    Unweighted,
    /// These ids.
    Verts(Vec<u32>),
}

/// A bone as a line: from its joint to the next one. A bone with several
/// joints after it is several lines with one node; one with none is a point.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoneLine {
    pub node: u8,
    pub from: Vec3,
    pub to: Vec3,
}

impl Bind {
    pub const SHARPNESS: f32 = 4.0;
    pub const INFLUENCES: u8 = MAX_INFLUENCES as u8;
}

fn sharpness() -> f32 {
    Bind::SHARPNESS
}

fn influences() -> u8 {
    Bind::INFLUENCES
}

/// `MeshOp::BindWeights`'s value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bind {
    pub bones: Vec<BoneLine>,
    /// How quickly a bone lets go with distance, 1 to 16. A joint's bend is
    /// wide when low and tight when high.
    #[serde(default = "sharpness")]
    pub sharpness: f32,
    /// The most nodes a vertex follows, 1 to 4.
    #[serde(default = "influences")]
    pub influences: u8,
    #[serde(default)]
    pub on: WeightsOn,
}

/// What a weight stroke does to its node's weight.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeightBrush {
    /// More, by `strength` at the centre.
    Add,
    /// Less, by `strength` at the centre.
    Take,
    /// Toward the mean of the neighbours, by the fraction `strength`.
    Smooth,
    /// Toward `strength` itself.
    Set,
}

impl WeightBrush {
    pub const ALL: [WeightBrush; 4] = [WeightBrush::Add, WeightBrush::Take, WeightBrush::Smooth, WeightBrush::Set];

    pub const fn name(self) -> &'static str {
        match self {
            WeightBrush::Add => "add",
            WeightBrush::Take => "take",
            WeightBrush::Smooth => "smooth",
            WeightBrush::Set => "set",
        }
    }

    pub fn parse(s: &str) -> Option<WeightBrush> {
        WeightBrush::ALL.into_iter().find(|b| b.name() == s)
    }
}

fn half() -> f32 {
    0.5
}

/// `MeshOp::PaintWeights`'s value: one brush stroke for one node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeightStroke {
    pub node: u8,
    pub brush: WeightBrush,
    /// The brush centres in order, on the surface; one point is a dab.
    pub points: Vec<Vec3>,
    /// World units, every way.
    pub radius: f32,
    /// 0 to 1.
    #[serde(default = "half")]
    pub strength: f32,
    #[serde(default)]
    pub falloff: Falloff,
    /// The node that takes what a vertex on `node` alone loses.
    #[serde(default)]
    pub rest: Option<u8>,
    /// Every vertex in the ball. Otherwise only those joined to the point
    /// under the brush by surface inside it, so a stroke on a finger leaves
    /// the next finger alone.
    #[serde(default)]
    pub through: bool,
    #[serde(default)]
    pub on: WeightsOn,
}

fn refuse(why: impl Into<String>) -> MeshError {
    MeshError::Weights(why.into())
}

/// The point of `a`..`b` nearest to `p`.
fn nearest_on(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = math::sub(b, a);
    let len2 = math::dot(ab, ab);
    if len2 <= 0.0 {
        return a;
    }
    let t = (math::dot(math::sub(p, a), ab) / len2).clamp(0.0, 1.0);
    math::add(a, math::scale(ab, t))
}

/// A distance as an ordered heap key; every one is finite.
#[derive(PartialEq)]
struct Far(f32);
impl Eq for Far {}
impl PartialOrd for Far {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Far {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// The mesh's vertices as a graph, by slot index.
struct Surface {
    verts: Vec<VertId>,
    /// Each slot's neighbours and the edge lengths to them.
    near: Vec<Vec<(usize, f32)>>,
    /// Each slot's outward direction, not unit; zero where it has no face.
    normals: Vec<Vec3>,
}

impl Surface {
    fn new(mesh: &Mesh) -> Surface {
        let slots = mesh.id_marks().0 as usize;
        let mut near = vec![Vec::new(); slots];
        for e in mesh.edge_ids() {
            let [a, b] = mesh.edge_verts(e);
            let d = math::length(math::sub(mesh.position(a), mesh.position(b)));
            near[a.index()].push((b.index(), d));
            near[b.index()].push((a.index(), d));
        }
        let mut normals = vec![[0.0; 3]; slots];
        for f in mesh.face_ids() {
            let verts = mesh.face_verts(f);
            let points: Vec<Vec3> = verts.iter().map(|&v| mesh.position(v)).collect();
            let n = math::newell(&points);
            for v in verts {
                normals[v.index()] = math::add(normals[v.index()], n);
            }
        }
        Surface { verts: mesh.vert_ids().collect(), near, normals }
    }

    /// Every slot's least distance over the surface from `seeds`, each
    /// starting at its own distance. Infinite where none reaches.
    fn spread(&self, seeds: &[(usize, f32)]) -> Vec<f32> {
        let mut far = vec![f32::INFINITY; self.near.len()];
        let mut heap = BinaryHeap::new();
        for &(v, d) in seeds {
            if d < far[v] {
                far[v] = d;
                heap.push(Reverse((Far(d), v)));
            }
        }
        while let Some(Reverse((Far(d), v))) = heap.pop() {
            if d > far[v] {
                continue;
            }
            for &(n, step) in &self.near[v] {
                let to = d + step;
                if to < far[n] {
                    far[n] = to;
                    heap.push(Reverse((Far(to), n)));
                }
            }
        }
        far
    }

    /// The slots joined to `start` over slots `inside` holds.
    fn joined(&self, start: usize, inside: &[bool], out: &mut BTreeSet<usize>) {
        let mut todo = vec![start];
        while let Some(v) = todo.pop() {
            if inside[v] && out.insert(v) {
                todo.extend(self.near[v].iter().map(|&(n, _)| n));
            }
        }
    }
}

impl Skin {
    /// The strongest `most` of these shares, as bytes that sum to 255.
    /// `None` when none is above zero.
    pub fn of(shares: &[(u8, f32)], most: usize) -> Option<Skin> {
        let mut shares: Vec<(u8, f32)> = shares.iter().copied().filter(|s| s.1 > 0.0).collect();
        shares.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        shares.truncate(most.clamp(1, MAX_INFLUENCES));
        let total: f32 = shares.iter().map(|s| s.1).sum();
        let parts: Vec<(Skin, f32)> = shares.iter().map(|&(node, w)| (Skin::rigid(node), w / total)).collect();
        Skin::blend(&parts)
    }

    /// `node`'s byte of 255.
    pub fn weight(&self, node: u8) -> u8 {
        self.shares().find(|s| s.0 == node).map_or(0, |s| s.1)
    }

    /// The nodes followed, with their bytes.
    pub fn shares(&self) -> impl Iterator<Item = (u8, u8)> + '_ {
        self.nodes.iter().copied().zip(self.weights).filter(|s| s.1 > 0)
    }

    /// `node` at `byte` and the others in their shares of the rest, the
    /// three strongest of them. Where there are no others `rest` takes it,
    /// and with no `rest` the vertex stays on `node` alone.
    fn with(&self, node: u8, byte: u8, rest: Option<u8>) -> Skin {
        let mut others: Vec<(u8, f32)> =
            self.shares().filter(|s| s.0 != node).map(|(n, w)| (n, f32::from(w))).collect();
        others.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        others.truncate(if byte == 0 { MAX_INFLUENCES } else { MAX_INFLUENCES - 1 });
        if byte == 255 {
            return Skin::rigid(node);
        }
        if others.is_empty() {
            match rest.filter(|&r| r != node) {
                Some(r) => others.push((r, 1.0)),
                None => return Skin::rigid(node),
            }
        }
        let left = u32::from(255 - byte);
        let total: f32 = others.iter().map(|o| o.1).sum();
        let mut out = Skin::default();
        out.nodes[0] = node;
        out.weights[0] = byte;
        let first = usize::from(byte > 0);
        let mut given = 0;
        for (k, &(n, w)) in others.iter().enumerate().skip(1) {
            let share = (w / total * left as f32) as u32;
            given += share;
            (out.nodes[first + k], out.weights[first + k]) = (n, share as u8);
        }
        // The strongest takes what rounding leaves.
        (out.nodes[first], out.weights[first]) = (others[0].0, (left - given) as u8);
        out
    }
}

impl Mesh {
    /// The vertices `on` names.
    fn weighed(&self, on: &WeightsOn) -> Result<Vec<VertId>, MeshError> {
        let verts = match on {
            WeightsOn::All => self.vert_ids().collect(),
            WeightsOn::Selected => self.selected_verts(),
            WeightsOn::Unweighted => self.vert_ids().filter(|&v| self.skin(v).is_none()).collect(),
            WeightsOn::Verts(ids) => {
                let ids: Vec<VertId> = ids.iter().map(|&v| VertId(v)).collect();
                if ids.iter().any(|&v| !self.is_vert(v)) {
                    return Err(MeshError::Dead);
                }
                ids
            }
        };
        if verts.is_empty() && !matches!(on, WeightsOn::Unweighted) {
            return Err(MeshError::NothingSelected);
        }
        Ok(verts)
    }

    pub(crate) fn set_weights(&mut self, weights: &[(u8, f32)], on: &WeightsOn) -> Result<(), MeshError> {
        if weights.iter().any(|w| !w.1.is_finite() || w.1 < 0.0) {
            return Err(refuse("a weight is a number from 0 up"));
        }
        let held = weights.iter().filter(|w| w.1 > 0.0);
        if held.clone().count() > MAX_INFLUENCES {
            return Err(refuse("a vertex follows at most four bones"));
        }
        if held.map(|w| w.0).collect::<BTreeSet<_>>().len() != weights.iter().filter(|w| w.1 > 0.0).count() {
            return Err(refuse("a bone is given twice"));
        }
        let skin = Skin::of(weights, MAX_INFLUENCES).ok_or_else(|| refuse("a vertex follows at least one bone"))?;
        for v in self.weighed(on)? {
            self.v_mut(v).skin = Some(skin);
        }
        Ok(())
    }

    pub(crate) fn bind_weights(&mut self, b: &Bind) -> Result<(), MeshError> {
        if b.bones.is_empty() {
            return Err(refuse("a mesh is bound to at least one bone"));
        }
        if !b.bones.iter().all(|l| l.from.iter().chain(&l.to).all(|c| c.is_finite())) {
            return Err(refuse("a bone's end is not finite"));
        }
        if !(1.0..=16.0).contains(&b.sharpness) {
            return Err(refuse("sharpness is 1 to 16"));
        }
        if !(1..=MAX_INFLUENCES as u8).contains(&b.influences) {
            return Err(refuse("a vertex follows 1 to 4 bones"));
        }
        let written = self.weighed(&b.on)?;
        let surface = Surface::new(self);
        let nodes: Vec<u8> = b.bones.iter().map(|l| l.node).collect::<BTreeSet<_>>().into_iter().collect();
        let far = self.bone_distances(&surface, &b.bones, &nodes);
        for v in written {
            // The nearest is 1 and the rest fall from there, so no distance
            // is too small or large to raise to a power.
            let at = |k: usize| far[k][v.index()].max(1e-6);
            let least = (0..nodes.len()).map(at).fold(f32::INFINITY, f32::min);
            let mut shares: Vec<(u8, f32)> = nodes
                .iter()
                .enumerate()
                .map(|(k, &node)| (node, (least / at(k)).powf(b.sharpness)))
                .collect();
            let total: f32 = shares.iter().map(|s| s.1).sum();
            shares.retain(|s| s.1 >= total * LEAST_SHARE);
            self.v_mut(v).skin = Skin::of(&shares, usize::from(b.influences));
        }
        Ok(())
    }

    /// Each of `nodes`' distance to every vertex slot: to the bone where
    /// it is the vertex's own, and along the surface from there.
    fn bone_distances(&self, surface: &Surface, bones: &[BoneLine], nodes: &[u8]) -> Vec<Vec<f32>> {
        let place = |node: u8| nodes.binary_search(&node).expect("nodes holds every bone's");
        // A vertex's own bones: the nearest and any as near, of those
        // behind it unless `any`.
        let own = |v: VertId, any: bool| -> Vec<(usize, f32)> {
            let (p, n) = (self.position(v), surface.normals[v.index()]);
            let mut near: Vec<(usize, f32)> = bones
                .iter()
                .filter_map(|l| {
                    let to = math::sub(nearest_on(p, l.from, l.to), p);
                    (any || math::dot(to, n) <= 0.0).then(|| (place(l.node), math::length(to)))
                })
                .collect();
            let least = near.iter().map(|b| b.1).fold(f32::INFINITY, f32::min);
            near.retain(|b| b.1 <= least * AS_NEAR);
            near
        };
        let mut seeds: Vec<Vec<(usize, f32)>> = vec![Vec::new(); nodes.len()];
        let mut seeded = Vec::new();
        for &v in &surface.verts {
            for (k, d) in own(v, false) {
                seeds[k].push((v.index(), d));
                seeded.push((v.index(), 0.0));
            }
        }
        // A piece with no bone behind any of its surface (a badge, a mesh
        // wound inside out) goes by the nearest.
        let reached = surface.spread(&seeded);
        for &v in &surface.verts {
            if reached[v.index()].is_infinite() {
                for (k, d) in own(v, true) {
                    seeds[k].push((v.index(), d));
                }
            }
        }
        seeds.iter().map(|s| surface.spread(s)).collect()
    }

    pub(crate) fn paint_weights(&mut self, s: &WeightStroke) -> Result<(), MeshError> {
        if s.points.is_empty() {
            return Err(refuse("a stroke needs at least one point"));
        }
        if !s.points.iter().flatten().all(|c| c.is_finite()) {
            return Err(refuse("a stroke point is not finite"));
        }
        if !(s.radius.is_finite() && s.radius > 0.0) {
            return Err(refuse("the radius must be above 0"));
        }
        if !(0.0..=1.0).contains(&s.strength) {
            return Err(refuse("strength is 0 to 1"));
        }
        let surface = Surface::new(self);
        let last = s.points.len() - 1;
        let distance = |p: Vec3| {
            (0..last.max(1))
                .map(|i| math::length(math::sub(nearest_on(p, s.points[i], s.points[(i + 1).min(last)]), p)))
                .fold(f32::INFINITY, f32::min)
        };
        let mut far = vec![f32::INFINITY; surface.near.len()];
        for &v in &surface.verts {
            far[v.index()] = distance(self.position(v));
        }
        let inside: Vec<bool> = far.iter().map(|&d| d < s.radius).collect();
        let mut reached = BTreeSet::new();
        if s.through {
            reached.extend((0..inside.len()).filter(|&v| inside[v]));
        } else {
            for &p in &s.points {
                let under = surface.verts.iter().filter(|v| inside[v.index()]).min_by(|&&a, &&b| {
                    math::dist2(self.position(a), p).total_cmp(&math::dist2(self.position(b), p))
                });
                if let Some(v) = under {
                    surface.joined(v.index(), &inside, &mut reached);
                }
            }
        }
        if reached.is_empty() {
            let nearest = far.iter().copied().fold(f32::INFINITY, f32::min);
            return Err(refuse(format!("the stroke reaches no vertex: the nearest is {nearest:.3} away")));
        }
        let on: BTreeSet<usize> = self.weighed(&s.on)?.into_iter().map(VertId::index).collect();
        let now = |v: usize| {
            self.skin(VertId(v as u32)).map_or(0.0, |k| f32::from(k.weight(s.node)) / 255.0)
        };
        let mut painted: Vec<(VertId, Skin)> = Vec::new();
        for &v in reached.intersection(&on) {
            let (was, by) = (now(v), s.falloff.weight(far[v] / s.radius));
            let to = match s.brush {
                WeightBrush::Add => was + s.strength * by,
                WeightBrush::Take => was - s.strength * by,
                WeightBrush::Set => was + (s.strength - was) * by,
                WeightBrush::Smooth => {
                    let near = &surface.near[v];
                    if near.is_empty() {
                        continue;
                    }
                    let mean = near.iter().map(|&(n, _)| now(n)).sum::<f32>() / near.len() as f32;
                    was + (mean - was) * s.strength * by
                }
            };
            let id = VertId(v as u32);
            let old = self.skin(id);
            let byte = (to.clamp(0.0, 1.0) * 255.0).round() as u8;
            if old.is_some_and(|k| k.weight(s.node) == byte) || (old.is_none() && byte == 0) {
                continue;
            }
            let new = old.unwrap_or_default().with(s.node, byte, s.rest);
            if old != Some(new) {
                painted.push((id, new));
            }
        }
        if painted.is_empty() {
            return Err(refuse(format!("the {} stroke changes no vertex", s.brush.name())));
        }
        for (v, skin) in painted {
            self.v_mut(v).skin = Some(skin);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "weights_tests.rs"]
mod tests;
