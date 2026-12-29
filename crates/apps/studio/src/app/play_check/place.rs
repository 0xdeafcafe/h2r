//! The place a saved check was recorded at, in the World: the camera a few
//! metres off it, the placed thing there picked, and a mark on it until
//! something else is picked.

use scenario_edit::BlockKind;
use scenario_edit::geometry::{Camera, Marker, dot, sub};

use super::super::App;

/// How near a placed thing is to be what a check without one was about.
const NEAR: f32 = 1.0;
/// Half as tall as who stands there: a place is recorded at the feet.
const MIDDLE: f32 = 0.35;
/// How much round the place is in view.
const RADIUS: f32 = 1.8;
/// How far down the camera looks at it, in radians: never up from under the
/// floor, and never straight down.
const DOWN: [f32; 2] = [0.3, 0.9];

/// Where a saved check failed, as the World marks it.
pub(super) struct Place {
    pub map: String,
    pub at: [f32; 3],
    pub words: String,
    pub picked: Option<(BlockKind, usize)>,
}

/// The placed thing nearest to `at`, when one is there.
pub(super) fn nearest(markers: &[Marker], at: [f32; 3]) -> Option<(BlockKind, usize)> {
    let far = |marker: &Marker| {
        let away = sub(marker.position, at);
        dot(away, away)
    };
    markers.iter().filter(|marker| far(marker) <= NEAR * NEAR)
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .map(|marker| (marker.block, marker.index))
}

/// `camera` where it looks down on what it is turned to.
fn looking_down(camera: &Camera) -> Camera {
    Camera { pitch: camera.pitch.clamp(DOWN[0], DOWN[1]), exact: None, ..*camera }
}

impl App {
    /// The World's camera a few metres off `at`, looking at it, with no wall
    /// in between where there is a clear side.
    pub(super) fn look_at_check(&mut self, at: [f32; 3]) {
        let level = looking_down(self.session.camera());
        *self.session.camera_mut() = level;
        let to = self.framed_clear([at[0], at[1], at[2] + MIDDLE], RADIUS);
        *self.session.camera_mut() = to;
    }

    /// The place and the words of the check that was gone to, for the World to
    /// mark. It is over once another thing is picked or another level opens.
    pub(crate) fn play_check_place(&mut self) -> Option<([f32; 3], String)> {
        let place = self.play_check.place.as_ref()?;
        if self.loaded_map() != Some(&place.map) || self.session.selected() != place.picked {
            self.play_check.place = None;
            return None;
        }
        Some((place.at, place.words.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(index: usize, position: [f32; 3]) -> Marker {
        Marker { block: BlockKind::StartingLocations, index, position, axes: [[0.0; 3]; 3], scale: 1.0, object: None }
    }

    #[test]
    fn a_check_without_a_thing_picks_what_stands_at_its_place() {
        let markers = [marker(0, [9.0, 0.0, 0.0]), marker(1, [0.6, 0.0, 0.0]), marker(2, [0.2, 0.0, 0.0])];
        assert_eq!(nearest(&markers, [0.0; 3]), Some((BlockKind::StartingLocations, 2)));
        assert_eq!(nearest(&markers, [4.0, 0.0, 0.0]), None, "nothing stands there");
    }

    #[test]
    fn a_level_opened_at_its_own_camera_still_goes_to_the_place() {
        // The pose a level opens at is exact, and looks up here.
        let opened = Camera::at([50.0, 20.0, 5.0], [0.4, 0.5, 0.0]).unwrap();
        assert!(opened.exact.is_some());
        let at = [84.0, -131.0, 13.8];
        let to = crate::camera::frame_sphere(&looking_down(&opened), at, RADIUS);
        let away = sub(to.eye(), at);
        let far = dot(away, away).sqrt();
        assert!((2.0..8.0).contains(&far), "{far} metres off");
        assert!(away[2] > 0.0, "it looks down on the place");
        let [u, v] = to.project(at, 1.6).expect("the place is in the picture");
        assert!((u - 0.5).abs() < 0.01 && (v - 0.5).abs() < 0.01);
    }
}
