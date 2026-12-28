//! Pick from the level as opened. No cluster numbers, saved camera or
//! guessed screen coordinates, and no trial edits to find a passing face.
use anyhow::{Context, Result, bail, ensure};
use geometry_edit::Target;
use geometry_edit::mesh_edit::{FaceId, math::*};
use scenario_edit::geometry::{Gameplay, Ray};

use super::super::picture::Rect;
use super::{App, DISTANCE, Walk};

#[derive(Clone, Copy)]
pub(super) struct Wall {
    pub room: Target,
    pub face: FaceId,
    pub centre: Vec3,
    pub normal: Vec3,
    pub old: u16,
    corners: [Vec3; 3],
    range: f32,
}

impl Wall {
    pub fn find(app: &App) -> Result<Self> {
        let session = &app.session;
        let flag = session
            .markers()
            .iter()
            .find(|m| Gameplay::of(session.scenario(), m).flag_type == Some(0))
            .context("no CTF flag stand")?
            .position;
        let mut walls = Vec::new();
        for (room, m) in app.desk().whole_meshes() {
            for face in m.face_ids() {
                let centre = m.face_center(face);
                let distance = length(sub(centre, flag));
                if distance > 5.0 || (centre[2] - flag[2]).abs() > 2.0 {
                    continue;
                }
                let normal = m.face_normal(face);
                if normal[2].abs() > 0.1 || m.face_edges(face).iter().any(|&e| m.edge_face_count(e) != 2) {
                    continue;
                }
                let Ok(corners @ [a, b, c]) = <[Vec3; 3]>::try_from(m.face_positions(face)) else { continue };
                let longest = length(sub(b, a)).max(length(sub(c, b))).max(length(sub(a, c)));
                let altitude = length(cross(sub(b, a), sub(c, a))) / longest;
                if altitude < 0.3 || longest > 4.0 {
                    continue;
                }
                let wall =
                    Self { room, face, centre, normal, old: m.face_material(face), corners, range: longest.max(1.5) * 1.4 };
                walls.push((altitude / (1. + distance), wall));
            }
        }
        walls.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, wall) in walls {
            if [-1., 1.].into_iter().all(|side| {
                let origin = wall.eye(side);
                let dir = normalize(sub(wall.centre, origin));
                app.desk().whole_hit(&Ray { origin, dir }).is_some_and(|h| (h.target, h.face) == (wall.room, wall.face))
            }) {
                return Ok(wall);
            }
        }
        bail!("no broad vertical wall visible from both sides near the flag at {flag:?}")
    }

    pub fn eye(self, side: f32) -> Vec3 {
        let along = cross([0., 0., 1.], self.normal);
        add(self.centre, scale(add(self.normal, scale(along, side * 0.55)), self.range))
    }

    pub fn cap(self, distance: f32) -> Vec3 {
        add(self.centre, scale(self.normal, distance))
    }

    pub fn cap_edge(self, distance: f32) -> Vec3 {
        let [a, b, c] = self.corners;
        let (a, b) = [(a, b), (b, c), (c, a)].into_iter()
            .max_by(|&(a, b), &(c, d)| length(sub(a, b)).total_cmp(&length(sub(c, d)))).unwrap();
        add(scale(add(a, b), 0.5), scale(self.normal, distance))
    }

    /// The saved mesh may be triangulated and renumbered. Measure the
    /// surface along its original normal instead of comparing face IDs.
    pub fn surface(self, app: &App, distance: f32, material: u16) -> Result<()> {
        let origin = self.cap(0.9);
        let hit = app.desk().whole_hit(&Ray { origin, dir: scale(self.normal, -1.) }).context("hole at the wall")?;
        ensure!(
            hit.target == self.room
                && length(sub(hit.point, self.cap(distance))) < 0.005
                && dot(hit.normal, self.normal) > 0.999
                && hit.material == material,
            "expected material {material} at {:?}, found {hit:?}",
            self.cap(distance)
        );
        Ok(())
    }

    pub fn bounds(self, w: &Walk<'_>) -> Result<(Rect, Rect)> {
        let [l, t, r, b] = w.view()?;
        // Omit World controls, including the facts chip below the picture.
        let field = [l + 8., t + 44., r - 8., b - 44.];
        let mut edit = [r, b, l, t];
        for corner in self.corners {
            for p in [corner, add(corner, scale(self.normal, DISTANCE))] {
                let [x, y] = w.project(p)?;
                edit = [edit[0].min(x - 4.), edit[1].min(y - 4.), edit[2].max(x + 4.), edit[3].max(y + 4.)];
            }
        }
        Ok((field, edit))
    }
}
