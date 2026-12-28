//! A posed character and how it is looked at: the part of the Pose page the
//! Clip screen and a page in a browser share.

use map::TagId;
use scenario_edit::geometry::Camera;
use crate::app::model_view::framing;
use tags::anim_sample::NodeDefault;

use crate::app::anim::PoseModel;

/// How far a point of a drag turns the picture, in radians.
const DRAG_TURN: f32 = 0.01;

/// How much of the picture's half-height a framed character fills.
pub const FILL: f32 = framing::FILL;

/// The character on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Character {
    /// The object tag posed (a biped, a vehicle...).
    pub object: TagId,
    pub name: String,
    /// Its group, four letters (`bipd`).
    pub group: String,
    /// The map it was opened on, as the Tags tool named it.
    pub map: Option<String>,
    /// The animation graph its model names.
    pub graph: TagId,
    /// The pose document.
    pub doc: u64,
    /// Its render model's rest pose: what an unkeyed bone shows.
    pub rest: Vec<NodeDefault>,
}

/// A camera angle the stage's buttons and `pose.render {view}` name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Angle {
    Front,
    Side,
    ThreeQuarter,
    Back,
}

impl Angle {
    pub const ALL: [Angle; 4] = [Angle::Front, Angle::Side, Angle::ThreeQuarter, Angle::Back];

    pub fn name(self) -> &'static str {
        match self {
            Angle::Front => "front",
            Angle::Side => "side",
            Angle::ThreeQuarter => "three_quarter",
            Angle::Back => "back",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Angle::Front => "Front",
            Angle::Side => "Side",
            Angle::ThreeQuarter => "3/4",
            Angle::Back => "Back",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.name() == name)
    }

    /// The orbit: Halo models face +x, so the front view looks back along
    /// it and the side view from the character's left (+y).
    pub fn yaw_pitch(self) -> (f32, f32) {
        match self {
            Angle::Front => (0.0, 0.08),
            Angle::Side => (std::f32::consts::FRAC_PI_2, 0.08),
            Angle::ThreeQuarter => (std::f32::consts::FRAC_PI_4, 0.3),
            Angle::Back => (std::f32::consts::PI, 0.08),
        }
    }
}

/// The stage's orbit: angles, a zoom over the framed distance, a pan of the
/// target, and the bounds it frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    /// The distance over the framed one: below 1 is nearer.
    pub zoom: f32,
    /// The target's offset from the framed centre, model units.
    pub pan: [f32; 3],
    /// What is framed: the posed bounds when the character opened or F
    /// was last pressed, so the camera does not drift as bones move.
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// A hand-moved camera keeps its distance when its pane is resized.
    pub(crate) distance: Option<f32>,
}

impl Default for View {
    fn default() -> Self {
        Self::angle(Angle::ThreeQuarter)
    }
}

impl View {
    pub fn angle(angle: Angle) -> Self {
        let (yaw, pitch) = angle.yaw_pitch();
        Self { yaw, pitch, zoom: 1.0, pan: [0.0; 3], bounds: None, distance: None }
    }

    /// The angle named, keeping what is framed.
    pub fn turn_to(&mut self, angle: Angle) {
        (self.yaw, self.pitch) = angle.yaw_pitch();
    }

    /// Frame a ball of `radius` round `centre` (a bone, Shift+F): no zoom,
    /// no pan.
    pub fn frame_on(&mut self, centre: [f32; 3], radius: f32) {
        self.bounds = Some((centre.map(|c| c - radius), centre.map(|c| c + radius)));
        self.zoom = 1.0;
        self.pan = [0.0; 3];
        self.distance = None;
    }

    /// The camera as it starts (`0`): the three-quarter view, framing what
    /// it framed.
    pub fn reset(&mut self) {
        let bounds = self.bounds;
        *self = View { bounds, ..View::default() };
    }

    /// Nearer or farther by `factor`, keeping the point `offset` points
    /// from the picture's centre (`height` points tall) under the pointer.
    pub fn zoom_toward(&mut self, camera: &Camera, factor: f32, offset: [f32; 2], height: f32) {
        let bounds = self.bounds.unwrap_or(([-0.5; 3], [0.5; 3]));
        let pointer = offset.map(|v| 0.5 + v / height.max(1.0));
        let next = framing::navigate(*camera, bounds, 1.0, [0.0; 2], [0.0; 2], factor.recip(), pointer);
        self.zoom = (self.zoom * next.distance / camera.distance).clamp(0.05, 20.0);
        self.distance = Some(next.distance);
        for k in 0..3 {
            self.pan[k] += next.target[k] - camera.target[k];
        }
    }

    /// Whether what lies in `bounds` is another thing to look at than what is
    /// framed: it stands elsewhere, or is of another size.
    pub fn strays(&self, bounds: Option<([f32; 3], [f32; 3])>) -> bool {
        let (Some(was), Some(now)) = (self.bounds, bounds) else { return bounds.is_some() };
        let long = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f32>().sqrt();
        let middle = |(lo, hi): ([f32; 3], [f32; 3])| [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
        let (of_was, of_now) = (long(was.0, was.1), long(now.0, now.1));
        long(middle(was), middle(now)) > of_was * 0.25 || of_now > of_was * 1.25 || of_was > of_now * 1.25
    }

    /// Frame `bounds` again: no zoom, no pan.
    pub fn frame(&mut self, bounds: Option<([f32; 3], [f32; 3])>) {
        self.bounds = bounds.or(self.bounds);
        self.zoom = 1.0;
        self.pan = [0.0; 3];
        self.distance = None;
    }

    /// The camera for a `size` picture of `model`, framing the view's
    /// bounds (the model's own when it has none).
    pub fn camera(&self, model: &PoseModel, size: [u32; 2]) -> Camera {
        let bounds = self.bounds.or(model.bounds).unwrap_or(([-0.5; 3], [0.5; 3]));
        let mut camera = framing::fit(bounds, &[], [self.yaw, self.pitch], size, 0.0);
        camera.exact = None;
        camera.distance = self.distance.unwrap_or(camera.distance * self.zoom).max(1e-4);
        camera.target = std::array::from_fn(|k| camera.target[k] + self.pan[k]);
        framing::clipped(camera, bounds)
    }

    /// Orbit by a drag of `dx`, `dy` points: right turns the camera round
    /// to the left, down looks from higher.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * DRAG_TURN;
        self.pitch = (self.pitch + dy * DRAG_TURN).clamp(-1.45, 1.45);
    }

    /// Nearer (`factor` below 1) or farther, within reason.
    pub fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            let next = (self.zoom * factor).clamp(0.05, 20.0);
            self.distance = self.distance.map(|distance| distance * next / self.zoom);
            self.zoom = next;
        }
    }

    /// Slide the target across the view by `dx`, `dy` points of a
    /// `height` point picture seen by `camera`: the picture follows the
    /// pointer.
    pub fn pan_by(&mut self, camera: &Camera, dx: f32, dy: f32, height: f32) {
        if dx != 0.0 || dy != 0.0 {
            self.distance.get_or_insert(camera.distance);
        }
        let units = 2.0 * camera.distance * (camera.fov_y * 0.5).tan() / height.max(1.0);
        let [_, right, up] = camera.basis();
        for k in 0..3 {
            self.pan[k] += -right[k] * dx * units + up[k] * dy * units;
        }
    }

    /// Go where a controller says: slid as a drag of `slid` points would,
    /// and turned by `turn`, in radians.
    pub(crate) fn fly(&mut self, camera: &Camera, slid: [f32; 2], turn: [f32; 2], height: f32) {
        self.pan_by(camera, slid[0], slid[1], height);
        if turn != [0.0; 2] {
            self.distance.get_or_insert(camera.distance);
        }
        let [round, down] = turn.map(|v| v / DRAG_TURN);
        self.orbit(round, down);
    }

    /// Move `self` toward `goal` by `t` (0 to 1): the stage's damping.
    /// Yaw goes the short way round.
    pub fn ease_to(&mut self, goal: &View, t: f32) {
        let t = t.clamp(0.0, 1.0);
        let turn = std::f32::consts::TAU;
        let dyaw = (goal.yaw - self.yaw + std::f32::consts::PI).rem_euclid(turn) - std::f32::consts::PI;
        self.yaw += dyaw * t;
        self.pitch += (goal.pitch - self.pitch) * t;
        self.zoom += (goal.zoom - self.zoom) * t;
        for k in 0..3 {
            self.pan[k] += (goal.pan[k] - self.pan[k]) * t;
        }
        self.bounds = goal.bounds;
        self.distance = goal.distance;
    }

    /// Whether `self` is within a hair of `goal`.
    pub fn settled(&self, goal: &View) -> bool {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let turn = std::f32::consts::TAU;
        let yaw = (goal.yaw - self.yaw + std::f32::consts::PI).rem_euclid(turn) - std::f32::consts::PI;
        yaw.abs() < 1e-4
            && close(self.pitch, goal.pitch)
            && close(self.zoom, goal.zoom)
            && (0..3).all(|k| close(self.pan[k], goal.pan[k]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_not_followed_and_a_new_place_is_framed() {
        let mut view = View::angle(Angle::Front);
        let stands = Some(([-0.2, -0.2, 0.0], [0.2, 0.2, 0.7]));
        assert!(view.strays(stands) && !view.strays(None));
        view.frame(stands);
        assert!(!view.strays(Some(([-0.1, -0.2, 0.0], [0.3, 0.2, 0.7]))), "a step");
        assert!(view.strays(Some(([1.0, -0.2, 0.5], [1.4, 0.2, 1.2]))), "he is up in a seat");
        assert!(view.strays(Some(([-0.1, -0.1, 0.0], [0.1, 0.1, 0.3]))), "he crouches");
    }
}
