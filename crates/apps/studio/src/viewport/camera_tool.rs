//! The Camera tool on the picture (docs/apps/studio/design/world.md,
//! "Camera"): the cameras the level has of its own, each with what it sees,
//! and a press that picks one. The picked one has the arrows and the ring
//! every camera point has ([`super::cinematics::PointKey`]). While it is
//! looked through nothing is drawn: the picture is what it sees. What a
//! cinematic goes to is not shown with it: that is the Cinematics page's.

use dear_imgui_rs::Ui;
use hs::cinematic::level::CameraPoint;
use scenario_edit::geometry::{Camera, Vec3};

use super::cinematics::{Frustum, LOOK, PICK, SHOT_ASPECT};
use super::desk::Desk;
use super::measure_tool::ends;
use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::world_marks::{MARK_WIDTH, Marks, SELECTED_WIDTH};
use super::{Over, StageAction, ViewportView};
use crate::app::CinematicAction;
use crate::ui::kit::marks;
use crate::ui::kit::tokens as t;

/// Both pictures outline the field of view Studio will use on entering.
fn shape(desk: &Desk<'_>, point: &CameraPoint) -> Frustum {
    let lens = crate::camera::lens_of(desk.session.camera().fov_y);
    Frustum::new(point.position, point.orientation, lens, SHOT_ASPECT, LOOK * 0.25, LOOK)
}

/// What its hand says of it, each frame it is in hand.
#[derive(Debug, Default)]
pub(crate) struct CameraInput {
    /// The tool is in hand, and the World is what is drawn.
    pub(crate) on: bool,
    /// The picture is what the picked camera sees.
    pub(crate) through: bool,
    /// Which of the level's camera points are its own.
    pub(crate) own: Vec<usize>,
    /// The camera looked through and its lens, for the frame of the level
    /// picture.
    pub(crate) seen: Option<String>,
}

/// The cameras of `desk` in `own`, each with its place in the level's.
fn cameras<'a>(desk: &'a Desk<'_>, own: &'a [usize]) -> impl Iterator<Item = (usize, &'a CameraPoint)> {
    let points = desk.cinematics.level().map_or(&[][..], |level| level.points.as_slice());
    own.iter().filter_map(|&i| Some((i, points.get(i)?)))
}

/// The nearest of `places` to `at`, both in points on the picture, when it
/// is near enough to be meant.
fn nearest(places: impl Iterator<Item = (usize, [f32; 2])>, at: [f32; 2]) -> Option<usize> {
    let far = places.map(|(i, p)| (i, (p[0] - at[0]).hypot(p[1] - at[1])));
    far.filter(|(_, far)| *far <= PICK).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

impl CameraInput {
    /// The cameras in the level, for the game to draw.
    pub(super) fn world(&self, desk: &Desk<'_>, marks: &mut Marks) {
        if self.through {
            return;
        }
        for (i, p) in cameras(desk, &self.own) {
            let picked = desk.cinematics.point == Some(i);
            let (ink, wide) = if picked { (t::ACCENT, SELECTED_WIDTH) } else { (t::POINT, MARK_WIDTH) };
            for [a, b] in shape(desk, p).edges() {
                marks.line(a, b, ink, wide);
            }
        }
    }

    /// The camera that is nearest to the pointer. Not one behind the eye.
    fn under(&self, desk: &Desk<'_>, camera: &Camera, uv: [f32; 2], size: [f32; 2]) -> Option<usize> {
        let aspect = size[0] / size[1].max(1.0);
        let on = |p: [f32; 2]| [p[0] * size[0], p[1] * size[1]];
        let seen = cameras(desk, &self.own).filter_map(|(i, p)| Some((i, on(camera.project(p.position, aspect)?))));
        nearest(seen, on(uv))
    }
}

impl ViewportView {
    /// The cameras over the picture: their names, and their shapes until the
    /// game draws those.
    pub(super) fn level_cameras(&self, ui: &Ui, stage: &dyn Stage, over: &Over<'_>) {
        let input = &self.tools.camera;
        if !input.on || input.through {
            return;
        }
        let desk = stage.desk();
        let picture = marks::Over::new(over.origin, over.size);
        let aspect = over.size[0] / over.size[1].max(1.0);
        let picked = desk.cinematics.point;
        let mut named: Vec<(String, [f32; 2])> = Vec::new();
        for (i, p) in cameras(&desk, &input.own) {
            if !over.by_game {
                let shape = shape(&desk, p);
                let lines: Vec<_> = shape.edges().into_iter().filter_map(|edge: [Vec3; 2]| ends(over.camera, aspect, edge)).collect();
                let on = picked == Some(i);
                picture.lines(&lines, if on { t::ACCENT } else { t::POINT }, on);
            }
            if let Some(at) = over.camera.project(p.position, aspect) {
                named.push((p.name.clone(), at));
            }
        }
        let picked = picked.and_then(|i| desk.cinematics.level()?.points.get(i)).map(|p| p.name.as_str());
        picture.points(ui, &named, picked);
    }

    /// Its frame. `free` is a pointer on the picture and off every handle.
    pub(super) fn level_camera_input(&mut self, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        if !self.tools.camera.on || self.tool_armed() || !(press.pressed && free) {
            return false;
        }
        // The picture is the camera's own view: there is none to pick in it.
        if !self.tools.camera.through {
            let desk = stage.desk();
            let under = self.tools.camera.under(&desk, &pointer.camera, pointer.uv, size);
            if under != desk.cinematics.point {
                stage.dispatch(StageAction::Cinematic(CinematicAction::SelectPoint(under)));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_takes_the_nearest_camera_and_none_from_afar() {
        let places = || [(3, [100.0, 100.0]), (7, [106.0, 100.0])].into_iter();
        assert_eq!(nearest(places(), [105.0, 100.0]), Some(7));
        assert_eq!(nearest(places(), [99.0, 101.0]), Some(3));
        assert_eq!(nearest(places(), [150.0, 100.0]), None);
        assert_eq!(nearest(std::iter::empty(), [0.0; 2]), None);
    }
}
