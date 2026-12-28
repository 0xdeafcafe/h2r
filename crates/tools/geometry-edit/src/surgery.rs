//! BSP surgery on a structure's clusters (docs/apps/studio/bsp-surgery.md):
//! a piece snipped off a cluster to a new instanced definition with its
//! placements, or moved or copied within the structure, every step
//! checked by the seal checker and the level collision.
//!
//! The rule: a step leaves the structure with no open edge and no
//! non-manifold edge it did not have (`mesh_edit::seal`, over every open
//! cluster of the structure), with its level collision rebuilt when the
//! structure is in step, or it is refused whole and changes nothing. A
//! refusal keeps the edges that would have opened
//! ([`GeometrySession::surgery_refusal`]) for the World to draw.
//!
//! A snipped definition lives in the session's undo state. A save holds it
//! as part of the rooms: [`GeometrySession::settle_pieces`] puts each
//! placement into the cluster it was cut from, and until then a save is
//! refused by name ([`SNIPPED_SAVE_REFUSAL`]). The level's picture has them
//! there all the while ([`GeometrySession::changes_seen`]).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

#[path = "surgery_join.rs"]
mod join;

use collision_build::from_render::{FromRender, from_render};
use map::TagId;
use mesh_edit::seal::{Seal, seal};
use mesh_edit::{Affine, Mesh, MeshOp, SnipTo};

use super::{Error, GeometrySession, Patches};
use crate::target::{Target, TargetKind};

/// Why a save with a snipped instance is refused.
pub const SNIPPED_SAVE_REFUSAL: &str = "a placed piece is not part of the level yet: set it into the level first, as Save the geometry does (bsp.mesh.settle)";

/// One placement of a snipped definition, as Halo 2 holds one
/// (`tags::structure::InstancedGeometryInstance`): a uniform scale, an
/// orthonormal basis (forward, left, up) and a position. A point `p` of
/// the definition is at `position + scale * (p.x forward + p.y left +
/// p.z up)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub scale: f32,
    pub basis: [[f32; 3]; 3],
    pub position: [f32; 3],
}

impl Placement {
    /// At `position`, unturned, scale 1.
    pub fn at(position: [f32; 3]) -> Placement {
        Placement { scale: 1.0, basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], position }
    }

    /// A definition point in the world.
    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let mut out = self.position;
        for (axis, &c) in self.basis.iter().zip(&p) {
            for k in 0..3 {
                out[k] += self.scale * c * axis[k];
            }
        }
        out
    }

    /// This placement moved by `matrix` about its position: the linear
    /// part turns and scales the basis, the translation moves it. Refused
    /// unless the result is rigid with one scale, as the format holds it.
    pub fn moved(&self, matrix: [[f32; 4]; 3]) -> Result<Placement, String> {
        let xf = Affine { rows: matrix };
        let axes = self.basis.map(|a| xf.apply_vector(a.map(|c| c * self.scale)));
        placement(axes, add(self.position, [matrix[0][3], matrix[1][3], matrix[2][3]]))
    }
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A placement from three scaled axes, if they are orthogonal, one
/// length and right-handed.
fn placement(axes: [[f32; 3]; 3], position: [f32; 3]) -> Result<Placement, String> {
    const RIGID: &str = "an instance moves rigidly with one scale: no shear, no stretch along one axis, no mirror";
    let len = axes.map(|a| dot(a, a).sqrt());
    let scale = len[0];
    if scale <= 1e-6 || len.iter().any(|&l| (l - scale).abs() > 1e-3 * scale) {
        return Err(RIGID.into());
    }
    let basis = axes.map(|a| a.map(|c| c / scale));
    let ortho = [(0, 1), (1, 2), (0, 2)].iter().all(|&(i, j)| dot(basis[i], basis[j]).abs() < 1e-3);
    let [f, l, u] = basis;
    let cross = [f[1] * l[2] - f[2] * l[1], f[2] * l[0] - f[0] * l[2], f[0] * l[1] - f[1] * l[0]];
    if !ortho || dot(cross, u) <= 0.0 {
        return Err(RIGID.into());
    }
    Ok(Placement { scale, basis, position })
}

/// A move by `translate` and a turn of `rotate` degrees about the up
/// axis, as the Geometry tool's numeric fields give it.
pub fn move_matrix(translate: [f32; 3], rotate: f32) -> [[f32; 4]; 3] {
    let mut m = Affine::rotate([0.0, 0.0, 1.0], rotate.to_radians()).rows;
    for (k, row) in m.iter_mut().enumerate() {
        row[3] = translate[k];
    }
    m
}

/// Original function and location before a piece is moved or joined.
#[derive(Clone, Debug)]
pub struct SnipSource {
    pub from: Target,
    pub pivot: [f32; 3],
    pub role: Option<String>,
    pub landmark: bool,
}

/// A piece snipped to a new instanced definition: its mesh about its
/// pivot (the foot's centre is the origin), the cluster it came from and
/// its placements in the structure.
#[derive(Clone, Debug)]
pub struct Snipped {
    pub structure: TagId,
    pub from: Target,
    pub sources: Vec<SnipSource>,
    pub mesh: Arc<Mesh>,
    /// Faces added to close the cut. Only these can be removed by joining.
    pub caps: Vec<mesh_edit::FaceId>,
    /// Whether collision samples across the last join had clearance and level support.
    pub crossing: Option<bool>,
    pub placements: Vec<Placement>,
}

fn check_collision(piece: &Mesh) -> Result<collision_build::Compiled, String> {
    let export = piece.export();
    let polygons = from_render(&export.positions, &export.triangles, &[], &FromRender::default());
    collision_build::build(&polygons).map_err(|e| format!("the piece's own collision does not compile: {e}"))
}

/// Where a snip puts the piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnipKind {
    /// A new instanced definition and a placement; the hole capped.
    Instance,
    /// A new definition and placement with the source cluster left intact.
    InstanceCopy,
    /// Moved (or with `copy`, copied) within the cluster.
    Structure { copy: bool },
}

/// What a snip made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snip {
    /// The piece moved or copied within the structure.
    Structure,
    /// A new definition (index among the session's snipped ones) and its
    /// first placement.
    Instance { definition: usize, placement: usize },
}

/// The steps that put placed pieces into the level, or why they cannot go
/// in, with the edges that would open.
type Settling = Result<Vec<(Target, Vec<MeshOp>)>, (Error, Option<Seal>)>;

impl GeometrySession {
    /// How many placed pieces the structures have that are not part of
    /// their rooms.
    pub fn placed_pieces(&self) -> usize {
        self.state.snipped.iter().map(|d| d.placements.len()).sum()
    }

    /// The steps that make each placement faces of the cluster its piece was
    /// cut from.
    fn set_in(&self) -> Vec<(Target, Vec<MeshOp>)> {
        let mut steps: Vec<(Target, Vec<MeshOp>)> = Vec::new();
        for d in &self.state.snipped {
            for p in &d.placements {
                let turn = Affine { rows: std::array::from_fn(|r| [p.basis[0][r], p.basis[1][r], p.basis[2][r], 0.0]) };
                let op = d.mesh.as_piece(&d.caps, |v| p.apply(v), |v| turn.apply_vector(v));
                match steps.iter_mut().find(|(t, _)| *t == d.from) {
                    Some((_, ops)) => ops.push(op),
                    None => steps.push((d.from, vec![op])),
                }
            }
        }
        steps
    }

    /// `t`'s mesh with `ops` done.
    fn with_ops(&self, t: Target, ops: &[MeshOp]) -> Result<Mesh, Error> {
        let mut mesh = Mesh::clone(self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?);
        mesh.apply_all(ops).map_err(|(i, e)| Error::Op(i, e))?;
        Ok(mesh)
    }

    /// What a picture of the level shows: [`Self::changes`], with each placed
    /// piece as faces of the room it was cut from, as a save would hold it.
    /// They are drawn where they stand, sealed or not, and the collision is
    /// without them. For a copy that is only looked at.
    pub fn changes_seen(&self) -> Result<Patches, Error> {
        let steps = self.set_in();
        let rooms = steps.iter().map(|(t, ops)| self.with_ops(*t, ops).map(|mesh| (*t, mesh)));
        self.collect(false, &rooms.collect::<Result<Vec<_>, Error>>()?)
    }

    /// Changes when a picture of the placed pieces does; 0 with none.
    pub fn placed_stamp(&self) -> u64 {
        if self.placed_pieces() == 0 {
            return 0;
        }
        let mut h = DefaultHasher::new();
        for d in &self.state.snipped {
            (Arc::as_ptr(&d.mesh) as usize, d.placements.len()).hash(&mut h);
            for p in &d.placements {
                (p.scale.to_bits(), p.basis.map(|v| v.map(f32::to_bits)), p.position.map(f32::to_bits)).hash(&mut h);
            }
        }
        h.finish()
    }

    /// [`Self::set_in`], when the structures stay sealed with them.
    fn settling(&self) -> Settling {
        let steps = self.set_in();
        for (t, ops) in &steps {
            let mesh = self.with_ops(*t, ops).map_err(|e| (e, None))?;
            let before = self.sealed(t.tag);
            let added = self.sealed_with(t.tag, Some((*t, &mesh))).added_since(&before, 0);
            if !added.is_sealed() {
                let reason = format!(
                    "a placed piece stands where the level would not stay sealed: {} open and {} non-manifold edges; move it clear of what it touches",
                    added.open.len(),
                    added.non_manifold.len()
                );
                return Err((Error::Refused { target: t.id(), reason }, Some(added)));
            }
        }
        Ok(steps)
    }

    /// Cost of saving a room including any outstanding placements.
    /// Use the same operations as settle, leaving undo and the draft alone.
    pub fn saved_room_corners(&self, t: Target) -> Option<crate::Fill> {
        let mut fill = self.room_corners(t)?;
        if self.placed_pieces() == 0 { return Some(fill); }
        if let Some((_, ops)) = self.settling().ok()?.into_iter().find(|(room, _)| *room == t) {
            let mut mesh = Mesh::clone(self.mesh(t)?);
            mesh.apply_all(&ops).ok()?;
            let export = mesh.export();
            fill.used = export.positions.len().max(export.triangles.len() * 3);
        }
        Some(fill)
    }

    /// Why [`Self::settle_pieces`] would be refused now, but for what the
    /// level's collision says.
    pub fn settle_refusal(&self) -> Option<String> {
        self.settling().err().map(|(e, _)| e.to_string())
    }

    /// Every placed piece put into the room it was cut from, as faces of
    /// it: what a save holds. A piece that stands flat in a face is
    /// stitched into it, any other stays a closed shell. One undo step,
    /// with the level collision rebuilt in step; refused whole, with the
    /// edges, unless the structures stay sealed. How many went in.
    pub fn settle_pieces(&mut self) -> Result<usize, Error> {
        let pieces = self.placed_pieces();
        if pieces == 0 {
            return Ok(0);
        }
        self.seal();
        self.surgery_refusal = None;
        let steps = self.settling().map_err(|(e, seal)| {
            self.surgery_refusal = seal;
            e
        })?;
        self.apply_many(&steps, None)?;
        // The step's undo state was taken before this, with the pieces.
        self.state.snipped.clear();
        Ok(pieces)
    }

    /// The seal of `structure` over its open clusters, as edited.
    pub fn sealed(&self, structure: TagId) -> Seal {
        self.sealed_with(structure, None)
    }

    /// [`Self::sealed`] with cluster `with.0`'s mesh as `with.1`.
    fn sealed_with(&self, structure: TagId, with: Option<(Target, &Mesh)>) -> Seal {
        let meshes: Vec<&Mesh> = self
            .open_targets()
            .into_iter()
            .filter(|t| t.tag == structure && t.kind == TargetKind::Cluster)
            .filter_map(|t| match with {
                Some((w, m)) if w == t => Some(m),
                _ => self.mesh(t).map(|m| &**m),
            })
            .collect();
        seal(&meshes)
    }

    /// The edges the last refused surgery would have opened or made
    /// non-manifold, until the next surgery.
    pub fn surgery_refusal(&self) -> Option<&Seal> {
        self.surgery_refusal.as_ref()
    }

    /// The pieces snipped to instances, every structure's.
    pub fn snipped(&self) -> &[Snipped] {
        &self.state.snipped
    }

    /// `ops` on cluster `t` as one undo step, refused whole unless the
    /// structure stays sealed ([`Self::sealed`]); then as
    /// [`Self::apply`], the level collision rebuilt in step. `allowed`
    /// non-manifold edges may be added (a copied piece's own).
    pub fn apply_sealed(&mut self, t: Target, ops: &[MeshOp], allowed: usize) -> Result<(), Error> {
        self.seal();
        self.surgery_refusal = None;
        if t.kind != TargetKind::Cluster {
            return Err(Error::Refused { target: t.id(), reason: "surgery works on a structure's cluster".into() });
        }
        let mut mesh = Mesh::clone(self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?);
        if let Err((i, e)) = mesh.apply_all(ops) {
            self.refuse_rim(t, &ops[..i]);
            return Err(if ops.len() == 1 { Error::Mesh(e) } else { Error::Op(i, e) });
        }
        let before = self.sealed(t.tag);
        let added = self.sealed_with(t.tag, Some((t, &mesh))).added_since(&before, allowed);
        if !added.is_sealed() {
            let reason = format!(
                "the structure would not stay sealed: {} open and {} non-manifold edges it does not have now; nothing changed",
                added.open.len(),
                added.non_manifold.len()
            );
            self.surgery_refusal = Some(added);
            return Err(Error::Refused { target: t.id(), reason });
        }
        if let Err(error) = self.apply(t, ops, None) {
            self.refuse_rim(t, &[]);
            return Err(error);
        }
        Ok(())
    }

    /// After a kernel refusal of a snip: the rim that would have opened,
    /// from the mesh with the ops before the failing one.
    fn refuse_rim(&mut self, t: Target, done: &[MeshOp]) {
        let Some(mesh) = self.mesh(t) else { return };
        let mut m = Mesh::clone(mesh);
        if m.apply_all(done).is_err() {
            return;
        }
        if let Ok((foot, hole)) = m.snip_rim() {
            let mut open = hole;
            open.extend(foot);
            self.surgery_refusal = Some(Seal { open, non_manifold: Vec::new() });
        }
    }

    /// Snip the selected faces of cluster `t` (BSP surgery): to a new
    /// instanced definition placed where the piece stood and then moved by
    /// `matrix`, the hole capped unless copying; or within the structure, moved (or
    /// copied) by `matrix`. One undo step; refused whole, with the reason
    /// and the edges, unless the structure stays sealed.
    pub fn snip(&mut self, t: Target, kind: SnipKind, matrix: [[f32; 4]; 3]) -> Result<Snip, Error> {
        self.snip_with_source(t, kind, matrix, None, false)
    }

    /// Keep a description of a reusable instance in its undo state.
    pub fn snip_with_source(
        &mut self, t: Target, kind: SnipKind, matrix: [[f32; 4]; 3], role: Option<String>, landmark: bool,
    ) -> Result<Snip, Error> {
        self.seal();
        self.surgery_refusal = None;
        let mesh = Mesh::clone(self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?);
        let refused = |reason: String| Error::Refused { target: t.id(), reason };
        match kind {
            SnipKind::Structure { copy } => {
                let allowed = if copy { mesh.piece().map_or(0, |(p, _)| seal(&[&p]).non_manifold.len()) } else { 0 };
                let to = if copy { SnipTo::Copy } else { SnipTo::Move };
                self.apply_sealed(t, &[MeshOp::Snip { to, matrix, pivot: None }], allowed)?;
                Ok(Snip::Structure)
            }
            SnipKind::Instance | SnipKind::InstanceCopy => {
                if t.kind != TargetKind::Cluster {
                    return Err(refused("surgery works on a structure's cluster".into()));
                }
                let (piece, pivot) = match mesh.piece() {
                    Ok(p) => p,
                    Err(e) => {
                        self.refuse_rim(t, &[]);
                        return Err(Error::Mesh(e));
                    }
                };
                let own = seal(&[&piece]);
                if !own.is_sealed() {
                    let reason = format!(
                        "the piece does not close into a definition: {} open and {} non-manifold edges",
                        own.open.len(),
                        own.non_manifold.len()
                    );
                    self.surgery_refusal = Some(own);
                    return Err(refused(reason));
                }
                check_collision(&piece).map_err(refused)?;
                // Mesh::piece preserves surviving face IDs and appends the caps.
                let first_new = mesh.id_marks().2;
                let caps = piece.face_ids().filter(|f| f.0 >= first_new).collect();
                let at = Placement::at(pivot).moved(matrix).map_err(refused)?;
                if kind == SnipKind::InstanceCopy {
                    // No cluster edit to take the undo snapshot or rebuild the level.
                    self.record(self.state.clone(), None, "copy a piece");
                    self.rev += 1;
                } else {
                    self.apply_sealed(t, &[MeshOp::Snip { to: SnipTo::Remove, matrix: Affine::IDENTITY.rows, pivot: None }], 0)?;
                }
                let sources = vec![SnipSource { from: t, pivot, role, landmark }];
                self.state.snipped.push(Snipped { structure: t.tag, from: t, sources, mesh: Arc::new(piece), caps, crossing: None, placements: vec![at] });
                Ok(Snip::Instance { definition: self.state.snipped.len() - 1, placement: 0 })
            }
        }
    }

    /// Move placement `placement` of snipped definition `definition` by
    /// `matrix` about its position, or with `copy`, place a copy so moved.
    /// One undo step; the placement's index.
    pub fn place(&mut self, definition: usize, placement: usize, matrix: [[f32; 4]; 3], copy: bool) -> Result<usize, Error> {
        let d = self.state.snipped.get(definition).ok_or_else(|| Error::NoTarget(format!("snipped definition {definition}")))?;
        let refused = |reason: String| Error::Refused { target: d.from.id(), reason };
        let old = d.placements.get(placement).ok_or_else(|| refused(format!("no placement {placement}")))?;
        let new = old.moved(matrix).map_err(refused)?;
        self.seal();
        let before = self.state.clone();
        self.record(before, None, if copy { "copy a piece" } else { "move a piece" });
        let d = &mut self.state.snipped[definition];
        let at = if copy {
            d.placements.push(new);
            d.placements.len() - 1
        } else {
            d.placements[placement] = new;
            placement
        };
        self.rev += 1;
        Ok(at)
    }
}

#[cfg(test)]
#[path = "surgery_tests.rs"]
mod tests;
