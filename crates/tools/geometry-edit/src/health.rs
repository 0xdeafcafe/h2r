//! Whether the game would take a structure as it is edited: the edges the
//! edits opened, how full the level is of what its fields hold, and why a
//! save would be refused (docs/apps/studio/bsp-editing.md, "Whether the
//! game takes it").

use std::hash::{Hash, Hasher};

use collision_build::Limits;
use map::TagId;
use mesh_edit::Mesh;
use mesh_edit::seal::{Seal, seal};

use super::GeometrySession;
use super::bsp_step::changes_surface;
use crate::grow::SECTION_MAX;
use crate::target::{Target, TargetKind};

/// The most rooms, and openings between them, the engine floods through.
pub const MAX_ROOMS: usize = 512;
pub const MAX_OPENINGS: usize = 512;

/// So many of something, of the most the game holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fill {
    pub used: usize,
    pub most: usize,
}

impl Fill {
    pub fn over(self) -> bool {
        self.used > self.most
    }

    pub fn share(self) -> f32 {
        self.used as f32 / self.most.max(1) as f32
    }
}

/// How a structure stands with its edits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Health {
    /// Edges the edits left with one face, or with three or more, that the
    /// file's own surface does not have.
    pub seal: Seal,
    /// The level's collision faces.
    pub faces: Fill,
    pub rooms: Fill,
    pub openings: Fill,
    /// The fullest room's drawn corners or indices, whichever is more, and
    /// which room it is.
    pub room: Fill,
    pub fullest: Option<Target>,
    /// Why a save would be refused, one line an area, with the area.
    pub refused: Vec<(Target, String)>,
}

impl Health {
    /// No edge opened, nothing over, nothing refused.
    pub fn is_well(&self) -> bool {
        self.seal.is_sealed() && self.refused.is_empty() && self.over().is_none()
    }

    /// What there is too much of, in words.
    pub fn over(&self) -> Option<String> {
        [
            (self.faces, "collision faces in the level"),
            (self.rooms, "rooms"),
            (self.openings, "openings between rooms"),
            (self.room, "drawn corners in one room"),
        ]
        .into_iter()
        .find(|(fill, _)| fill.over())
        .map(|(fill, what)| format!("{} {what}: the game holds {}", fill.used, fill.most))
    }
}

impl GeometrySession {
    /// Which surface structure `tag` has: the same number until an edit, an
    /// undo or a redo changes a face of it. A selection does not. What a
    /// caller keeps [`Self::health`]'s answer by.
    pub fn surface_key(&self, tag: TagId) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        for (t, mesh, ops) in &self.state.edits {
            if t.tag != tag || !ops.iter().any(changes_surface) {
                continue;
            }
            (t.kind as u8, t.index).hash(&mut h);
            for v in mesh.vert_ids() {
                (v.0, mesh.position(v).map(f32::to_bits)).hash(&mut h);
            }
            for f in mesh.face_ids() {
                (f.0, mesh.face_material(f)).hash(&mut h);
                for v in mesh.face_verts(f) {
                    v.0.hash(&mut h);
                }
            }
        }
        self.state.snipped.len().hash(&mut h);
        self.level_change(tag).is_some().hash(&mut h);
        h.finish()
    }

    fn open_rooms(&self, tag: TagId) -> Vec<Target> {
        self.open_targets().into_iter().filter(|t| t.tag == tag && t.kind == TargetKind::Cluster).collect()
    }

    /// The edges structure `tag`'s edits opened ([`Health::seal`]), which
    /// is known while a drag still runs.
    pub fn opened_edges(&self, tag: TagId) -> Seal {
        let rooms = self.open_rooms(tag);
        if !rooms.iter().any(|t| self.state.get(*t).is_some()) {
            return Seal::default();
        }
        let now: Vec<&Mesh> = rooms.iter().filter_map(|t| self.mesh(*t).map(|m| &**m)).collect();
        let was: Vec<&Mesh> = rooms.iter().filter_map(|t| self.find(*t).map(|o| &*o.original)).collect();
        seal_added(&now, &was)
    }

    /// Room cost in the same units as the fullest-room check.
    pub fn room_corners(&self, target: Target) -> Option<Fill> {
        let (_, _, export) = self.classify(self.find(target)?);
        Some(Fill { used: export.positions.len().max(export.triangles.len() * 3), most: SECTION_MAX })
    }

    /// How structure `tag` stands, over its open areas. It exports every
    /// changed area, so a caller keeps the answer until the session's
    /// revision moves.
    pub fn health(&self, tag: TagId) -> Health {
        let rooms = self.open_rooms(tag);
        let seal = self.opened_edges(tag);
        let source = self.structure_level(tag);
        let faces = match self.level_change(tag) {
            Some(change) => change.rebuilt.level.bsp.surfaces.len(),
            None => source.map_or(0, |l| l.level.level.bsp.surfaces.len()),
        };
        let fullest = rooms
            .iter()
            .filter_map(|t| Some((self.room_corners(*t)?.used, *t)))
            .max_by_key(|(n, _)| *n);
        Health {
            seal,
            faces: Fill { used: faces, most: Limits::STRUCTURE.surfaces },
            rooms: Fill { used: rooms.len(), most: MAX_ROOMS },
            openings: Fill { used: source.map_or(0, |l| l.portals.len()), most: MAX_OPENINGS },
            room: Fill { used: fullest.map_or(0, |f| f.0), most: SECTION_MAX },
            fullest: fullest.map(|f| f.1),
            refused: self
                .check(None)
                .into_iter()
                .filter(|c| c.target.tag == tag)
                .filter_map(|c| Some((c.target, c.refused?)))
                .collect(),
        }
    }
}

fn seal_added(now: &[&Mesh], was: &[&Mesh]) -> Seal {
    seal(now).added_since(&seal(was), 0)
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
