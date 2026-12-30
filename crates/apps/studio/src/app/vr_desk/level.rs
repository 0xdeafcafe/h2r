//! The headset that is not there, on the open level: where it stands, what
//! it walks on, and the gun it holds as the renderer's process draws it.

use level_view::wire::Body;
use scenario_edit::geometry::Ray;
use scenario_edit::native_view::preview::Matrix;

use super::wear::Sticks;
use crate::app::App;
use crate::play::bodies::matrix;
use crate::play::select::EYE_HEIGHT;

type V3 = [f32; 3];

/// How high over the floor something is walked into, and how near it.
const KNEE: f32 = 0.3;
const NEAR: f32 = 0.1;

/// Whether something of the level is between `from` and a little past `to`.
fn walled(hit: impl Fn(&Ray) -> Option<V3>, from: V3, to: V3) -> bool {
    let way = [to[0] - from[0], to[1] - from[1], 0.0];
    let far = way[0].hypot(way[1]);
    if far < 1e-6 {
        return false;
    }
    let at = [from[0], from[1], from[2] + KNEE];
    let met = hit(&Ray { origin: at, dir: way.map(|v| v / far) });
    met.is_some_and(|p| (p[0] - at[0]).hypot(p[1] - at[1]) < far + NEAR)
}

impl App {
    fn vr_floor(&self, at: V3) -> Option<V3> {
        self.session.surface_hit(&Ray { origin: at, dir: [0.0, 0.0, -1.0] })
    }

    /// Stand on the floor under the World's camera, or under what it looks
    /// at where it is over nothing, facing as it does.
    pub fn vr_stand(&mut self) -> Result<(), String> {
        if !self.session.is_open() {
            return Err("No level is open to stand in".into());
        }
        let (eye, f) = (self.session.camera().eye(), self.session.camera().forward());
        let ahead = || {
            let hit = self.session.surface_hit(&Ray { origin: eye, dir: f })?;
            // A little back from it: it may be a wall.
            self.vr_floor(std::array::from_fn(|i| hit[i] - f[i] * KNEE))
        };
        let feet = self.vr_floor(eye).or_else(ahead).unwrap_or([eye[0], eye[1], eye[2] - EYE_HEIGHT]);
        self.vr_desk.wear.stand(self.session.world_rev(), feet, f[1].atan2(f[0]));
        Ok(())
    }

    /// A moment with the sticks held so. Whether anything moved. Only the
    /// level's own ground and walls are in the way.
    pub fn vr_walk(&mut self, sticks: Sticks, dt: f32) -> bool {
        let (session, desk) = (&self.session, &mut self.vr_desk);
        let feet = desk.wear.feet.unwrap_or_default();
        let hit = |ray: &Ray| session.surface_hit(ray);
        desk.wear.step(&desk.tuning.now, sticks, dt, |to| {
            if walled(hit, feet, to) {
                return None;
            }
            hit(&Ray { origin: to, dir: [0.0, 0.0, -1.0] }).map(|p| p[2])
        })
    }

    /// The gun and the hands on it, for the renderer's process: the first
    /// person's models, as the original holds them. Without `hands` it is the
    /// gun alone.
    pub fn vr_gun_bodies(&self, hands: bool) -> Vec<Body> {
        let desk = &self.vr_desk;
        let (Some(docs), Some(held)) = (desk.hold.docs(), desk.hold.held()) else { return Vec::new() };
        let gun = desk.wear.gun(&desk.tuning.now, &docs.grip);
        let at = matrix(gun.root, gun.forward, gun.up, 1.0);
        let words = |n: Matrix| matrix(n.position, n.forward, n.up, n.scale);
        let pieces = held.held_at(Matrix::from_words(&at)).zip(1..).take(if hands { 2 } else { 1 });
        pieces.map(|((object, nodes), id)| Body { id, object, at, nodes: nodes.into_iter().map(words).collect(), colours: None }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_stops_a_step_and_an_open_way_does_not() {
        // A wall across the way at x = 2.
        let wall = |r: &Ray| (r.dir[0] > 0.0 && r.origin[0] < 2.0).then_some([2.0, r.origin[1], r.origin[2]]);
        assert!(!walled(wall, [0.0; 3], [1.0, 0.0, 0.0]));
        assert!(walled(wall, [1.5, 0.0, 0.0], [1.95, 0.0, 0.0]), "it stops short of it");
        assert!(walled(wall, [1.5, 0.0, 0.0], [2.5, 0.0, 0.0]));
        assert!(!walled(wall, [1.95, 0.0, 0.0], [1.0, 0.0, 0.0]), "the way back is open");
        assert!(!walled(wall, [1.95, 0.0, 0.0], [1.95, 0.0, 0.0]));
    }

    #[test]
    fn with_no_level_there_is_nowhere_to_stand() {
        let mut app = App::new();
        assert!(app.vr_stand().is_err());
        assert!(app.vr_desk.wear.feet.is_none() && app.vr_gun_bodies(true).is_empty());
    }
}
