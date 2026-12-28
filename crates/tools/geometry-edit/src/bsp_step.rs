//! Level geometry edited with its collision in step
//! (docs/apps/studio/bsp-editing.md, "Collision in step"): a structure the
//! editor keeps in step has its level collision, portals and pathfinding
//! rebuilt ([`crate::level_rebuild`]) on every edit that changes a
//! cluster's surface, not only on a sculpt stroke. A drag's merged steps
//! rebuild it once, when the run is sealed; a rebuild the compiler or a
//! portal refuses refuses the edit, and a refused drag is taken back.
//!
//! An instanced definition's own collision is not rebuilt, so a surface
//! edit of one on a structure in step is refused by name.
//!
//! [`lightmap_stale`] counts the faces whose baked light no longer fits
//! them: the note that the level needs a rebake.

use mesh_edit::{FaceId, Mesh, MeshOp, dirty, face_flags};
use mesh_edit::{math, triangulate};

use super::GeometrySession;
use crate::target::{Target, TargetKind};
use map::TagId;

/// Why a surface edit of an instanced definition is refused while its
/// structure is in step.
pub const INSTANCE_REFUSAL: &str = "an instanced definition's own collision is not rebuilt: edit the cluster around it, or turn off Keep collision in step";

/// Whether `op` changes the surface the level collides with: positions,
/// faces, windings or materials. Selection, normals and texture
/// coordinates do not.
pub fn changes_surface(op: &MeshOp) -> bool {
    !matches!(
        op,
        MeshOp::Mode { .. }
            | MeshOp::Select { .. }
            | MeshOp::SelectAll
            | MeshOp::SelectNone
            | MeshOp::SelectInvert
            | MeshOp::SelectMore
            | MeshOp::SelectLess
            | MeshOp::SelectLinked
            | MeshOp::SelectMaterial { .. }
            | MeshOp::SelectGroup { .. }
            | MeshOp::SelectLoop { .. }
            | MeshOp::RecalcNormals
            | MeshOp::SmoothNormals { .. }
            | MeshOp::BindWeights(_)
            | MeshOp::PaintWeights(_)
            | MeshOp::SetWeights { .. }
            | MeshOp::UvSelectIsland
            | MeshOp::UvPin { .. }
            | MeshOp::UvPinCorners { .. }
            | MeshOp::UvTransform { .. }
            | MeshOp::UvProject { .. }
            | MeshOp::UvPlace { .. }
            | MeshOp::UvSeam { .. }
            | MeshOp::UvUnwrap { .. }
    )
}

/// The faces whose baked light no longer fits them: marked stale by an
/// op, with a corner moved, or new (no source triangle).
pub fn lightmap_stale(mesh: &Mesh) -> Vec<FaceId> {
    mesh.face_ids()
        .filter(|&f| {
            mesh.face_flags(f) & face_flags::LIGHTMAP_STALE != 0
                || mesh.face_src(f).is_none()
                || mesh.face_corners(f).iter().any(|c| c.dirty & dirty::POSITION != 0)
        })
        .collect()
}

/// Where a target's collision stands against its render surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollisionState {
    /// No surface edit: the file's collision fits.
    File,
    /// Rebuilt with the edit: surfaces taken out and polygons put in.
    InStep { removed: usize, added: usize },
    /// A drag whose rebuild waits for the run to end.
    Pending,
    /// The surface changed and the collision did not follow it.
    Stale,
}

impl CollisionState {
    /// The name the agent API uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::InStep { .. } => "in_step",
            Self::Pending => "pending",
            Self::Stale => "stale",
        }
    }
}

impl GeometrySession {
    /// The one collision material under the selected render faces, if each
    /// sampled triangle is on collision and they all meet the same slot.
    pub fn selected_collision_material(&self, tag: TagId) -> Option<u16> {
        if self.pending_level.is_some() || self.collision_boxes().contains_key(&tag) {
            return None;
        }
        let bsp = if let Some(change) = self.level_change(tag) {
            &change.rebuilt.level.bsp
        } else {
            &self.structure_level(tag)?.level.level.bsp
        };
        let mut slot = None;
        for target in self.open_targets().into_iter().filter(|target| target.tag == tag) {
            let Some(mesh) = self.mesh(target) else { continue };
            for face in mesh.selection().faces().filter(|&f| mesh.is_face(f)) {
                if target.kind != TargetKind::Cluster {
                    return None;
                }
                let points = mesh.face_positions(face);
                let triangles = triangulate(&points);
                if triangles.is_empty() {
                    return None;
                }
                for triangle in triangles {
                    let [a, b, c] = triangle.map(|i| points[i]);
                    let at = math::centroid(&[a, b, c]);
                    let normal = math::normalize(math::cross(math::sub(b, a), math::sub(c, a)));
                    let reach = collision_build::rebuild::ON;
                    let a = math::add(at, math::scale(normal, reach));
                    let b = math::sub(at, math::scale(normal, reach));
                    let hit = collision_build::query::vector(bsp, a, b).hit
                        .or_else(|| collision_build::query::vector(bsp, b, a).hit)?;
                    let material = bsp.surfaces.get(hit.surface)?.material;
                    if material == u16::MAX || slot.is_some_and(|k| k != material) {
                        return None;
                    }
                    slot = Some(material);
                }
            }
        }
        slot
    }

    /// Keep structure `structure`'s level collision in step with every
    /// surface edit of its clusters (`on`), or only with sculpt strokes.
    pub fn keep_collision(&mut self, structure: TagId, on: bool) {
        self.in_step.retain(|&t| t != structure);
        if on {
            self.in_step.push(structure);
        }
    }

    pub fn keeps_collision(&self, structure: TagId) -> bool {
        self.in_step.contains(&structure)
    }

    /// Whether `ops` on `t` rebuild its structure's level now; the error
    /// is why they are refused.
    pub(super) fn follows(&self, t: Target, ops: &[MeshOp]) -> Result<bool, String> {
        if !self.keeps_collision(t.tag) || !ops.iter().any(changes_surface) {
            return Ok(false);
        }
        match t.kind {
            TargetKind::Cluster => Ok(true),
            TargetKind::InstanceDef => Err(INSTANCE_REFUSAL.into()),
            _ => Ok(false),
        }
    }

    /// The level of a sealed drag on a cluster in step: rebuilt from the
    /// mesh the drag left, or the drag taken back with the reason kept.
    pub(super) fn settle_level(&mut self) {
        let Some(t) = self.pending_level.take() else {
            return;
        };
        let Some(mesh) = self.mesh(t).cloned() else {
            return;
        };
        match self.stroke_collision(t, &mesh, true) {
            Ok(Some(change)) => {
                self.put_level(t.tag, change);
                self.rev += 1;
            }
            Ok(None) => {}
            Err(reason) => {
                self.undo();
                self.refusal = Some(format!("{t}: {reason}; the drag is taken back"));
            }
        }
    }

    /// Why the last sealed drag was taken back, once.
    pub fn take_refusal(&mut self) -> Option<String> {
        self.refusal.take()
    }

    /// Where `t`'s collision stands.
    pub fn collision_state(&self, t: Target) -> CollisionState {
        if self.pending_level == Some(t) {
            return CollisionState::Pending;
        }
        if t.kind == TargetKind::Cluster
            && let Some(change) = self.level_change(t.tag)
        {
            return CollisionState::InStep { removed: change.rebuilt.removed, added: change.rebuilt.added };
        }
        if self.ops(t).iter().any(changes_surface) {
            CollisionState::Stale
        } else {
            CollisionState::File
        }
    }

    /// A manual retry uses the same level compiler as a whole-BSP edit.
    /// It must not seal a pending drag or replace separately edited solids.
    pub fn collision_rebuild_target(&self, tag: TagId) -> Result<Target, &'static str> {
        if self.pending_level.is_some() {
            return Err("Finish the current drag before rebuilding collision");
        }
        if self.collision_boxes().contains_key(&tag) {
            return Err("Resolve the separate collision boxes first. A rebuild would replace their edits.");
        }
        let mut first = None;
        for (target, _, ops) in &self.state.edits {
            if target.tag != tag || target.kind != TargetKind::Cluster || !ops.iter().any(changes_surface) {
                continue;
            }
            if !self.is_open(*target) || !self.is_local(*target) {
                return Err("Open every edited cluster from a writable local map before rebuilding");
            }
            first.get_or_insert(*target);
        }
        first.filter(|t| self.collision_state(*t) == CollisionState::Stale)
            .ok_or("This BSP has no stale cluster collision to rebuild")
    }

    /// Compile from all edited cluster meshes before recording anything.
    /// A failed retry leaves the meshes, op logs, undo and redo untouched.
    pub fn rebuild_collision(&mut self, tag: TagId) -> Result<(), String> {
        let target = self.collision_rebuild_target(tag)?;
        let change = self.level_over(target, &[])?;
        self.record(self.state.clone(), None, "rebuild the collision");
        self.put_level(tag, change);
        self.rev += 1;
        Ok(())
    }

    /// The faces of `t` that need a lightmap bake ([`lightmap_stale`]).
    pub fn lightmap_stale_faces(&self, t: Target) -> Vec<FaceId> {
        self.mesh(t).map_or_else(Vec::new, |m| lightmap_stale(m))
    }
}

#[cfg(test)]
#[path = "bsp_step_tests.rs"]
mod tests;
