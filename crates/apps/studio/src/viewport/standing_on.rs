//! What a move does about the ground (docs/apps/studio/editor-scenario.md,
//! "The keys of a move"): F puts what goes on the ground under it and keeps it
//! there, N turns it to the slope, for this one move. Both begin as the Snap
//! list has them.

use dear_imgui_rs::{Key, Ui};
use move_teach::{Feet, Footing};
use scenario_edit::geometry::{self, Ray, Vec3};
use scenario_edit::session::SlideOpts;
use scenario_edit::{RotationField, Session};

use super::stage::Stage;
use super::{StageAction, ViewportView};

/// How far over a thing the ground may be and still be the ground under it.
const LIFT: f32 = 0.5;
/// How far up the ground is looked for once there is none under it: it was
/// carried into a hill.
const SKY: f32 = 200.0;

/// Whether what is picked can be turned to a slope.
fn tilts(session: &Session) -> bool {
    session.selected_transform().is_some_and(|t| matches!(t.rotation, Some(RotationField::Ypr(_))))
}

/// The ray down onto the ground a thing at `to` stands on.
fn down(session: &Session, to: Vec3) -> Option<Ray> {
    let now = session.selected_transform().map_or(to[2], |t| t.position[2]);
    let from = [to[2].max(now) + LIFT, to[2].max(now) + SKY];
    from.map(|z| Ray { origin: [to[0], to[1], z], dir: [0.0, 0.0, -1.0] })
        .into_iter()
        .find(|ray| session.slide_hit(ray, &session.selection()).is_some())
}

impl ViewportView {
    /// A move begins as the Snap list has it.
    pub(super) fn begin_footing(&mut self, stage: &dyn Stage) {
        let desk = stage.desk();
        let options = desk.tool_options;
        let ground = options.slide && desk.session.selected_stood().is_none();
        self.footing = Footing { ground, slope: options.ground_align && tilts(desk.session) };
    }

    /// What a move of the selection can do about the ground, for the keys
    /// under the picture. None for what the level keeps nowhere but where it
    /// was built.
    pub(super) fn feet(&self, session: &Session) -> Option<Feet> {
        let stands = session.selected_transform().is_some() && session.selected_stood().is_none();
        stands.then(|| Feet { on: self.footing, tilts: tilts(session) })
    }

    /// F and N of one frame. What the move did goes back when the ground lets
    /// go of it, so that it is as high and as upright as it was; the frame
    /// then moves it again. Whether either was pressed.
    pub(super) fn footing_keys(&mut self, ui: &Ui, stage: &dyn Stage, actions: &mut Vec<StageAction>) -> bool {
        let Some(feet) = self.feet(stage.desk().session) else { return false };
        let io = ui.io();
        if io.key_super() || io.key_ctrl() {
            return false;
        }
        let hit = |key| ui.is_key_pressed_with_repeat(key, false);
        let was = self.footing;
        let (ground, slope) = (hit(Key::F), hit(Key::N) && feet.tilts);
        if ground {
            self.footing.press_ground();
        }
        if slope {
            self.footing.press_slope();
        }
        if self.footing.lets_go_of(was) {
            self.take_back(stage, actions);
        }
        ground || slope
    }

    /// Ends the gesture that goes and undoes what it did.
    pub(super) fn take_back(&self, stage: &dyn Stage, actions: &mut Vec<StageAction>) {
        actions.push(StageAction::EndGesture);
        if self.left.is_gone(stage.desk().session) {
            actions.push(StageAction::Undo);
        }
    }

    /// Puts what was just moved to `to` on the ground there, everything that
    /// goes with it on its own. `along` is the pointer's ray with how far off
    /// the thing's middle it took hold, for a move kept to no axis: it goes
    /// where the pointer meets the ground, on the `grid`.
    pub(super) fn set_down(&self, session: &Session, to: Vec3, along: Option<(Ray, [f32; 2])>, grid: Option<f32>) -> Option<StageAction> {
        if !self.footing.ground {
            return None;
        }
        let pointed = along.filter(|(ray, _)| session.slide_hit(ray, &session.selection()).is_some()).map(|(ray, grab)| (ray, grab, grid));
        let (ray, grab, grid) = pointed.or_else(|| Some((down(session, to)?, [0.0; 2], None)))?;
        let opts = SlideOpts { align: self.footing.matches(), grid, angle: None };
        Some(StageAction::GestureSlide { ray, grab, offsets: Vec::new(), opts })
    }

    /// The way the ground under the selection faces, and where it is, for one
    /// that stands on it.
    pub(super) fn ground_of(&self, session: &Session) -> Option<(Vec3, Vec3)> {
        let at = session.selected_transform()?.position;
        let hit = session.slide_below(at)?;
        self.footing.ground.then_some((hit.point, geometry::normalize(hit.normal)))
    }
}

/// How far off the middle of a thing at `at` the pointer took hold of the
/// ground.
pub(super) fn grab(session: &Session, ray: &Ray, at: Vec3) -> [f32; 2] {
    session.slide_hit(ray, &session.selection()).map_or([0.0; 2], |h| [h.point[0] - at[0], h.point[1] - at[1]])
}
