//! The Game panel's cameras on the own game's `render.view`
//! (docs/apps/studio/game-view.md, "Own mode", "Cameras").
//!
//! * **Editor** (the default; "Free cam" in Play): the view driven by the
//!   editor camera, flown with the editor's controls. The eye is sent once
//!   a frame at most, and only when it changed since the last send. Outside
//!   Play (the simulation unmounted) it is the only camera
//!   ([`Sync::editor_at_rest`]).
//! * **Player** ("Spartan" in Play): the game's own first-person view, with
//!   the game's own lens; `render.view` is reset.
//! * **Free**: a private world view placed at a given pose (a cinematic's
//!   look-through, `game.camera` with an `eye`) and then left where it is;
//!   it takes the editor's lens when that changes. Never offered in the UI.
//!
//! Play offers [`Mode::PLAY`] in the Camera menu: Spartan and Free cam.
//!
//! Every pose carries its lens (`fov`, horizontal degrees across the
//! guest's 4:3 view, the game's measure: the game keeps that vertical
//! field at any picture shape, Hor+), so the pose last sent
//! ([`Sync::drawn`]) is the camera the picture was drawn from: the panel
//! unprojects its pixels with [`Pose::camera`] (docs/apps/studio/game-view.md,
//! "Editing in the panel").
//!
//! [`Sync::step`] is the whole policy over a [`Link`], so tests drive it with
//! the invented game (`play::testing::StageGame`); `Play::drive_camera` runs
//! it once a frame over the real link without waiting on the answer.

use agent_proto_render::{ViewParams, method};
use scenario_edit::geometry::{Camera, Exact, Vec3, add, cross, normalize};
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use super::stage::Link;
use crate::App;

/// The panel's camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Player,
    Free,
    #[default]
    Editor,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Player, Self::Free, Self::Editor];
    /// The cameras Play offers (the Camera menu): the Spartan's and the
    /// editor camera flown while the simulation runs.
    pub const PLAY: [Self; 2] = [Self::Player, Self::Editor];

    pub fn name(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Free => "free",
            Self::Editor => "editor",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Player => "Spartan",
            Self::Free => "Placed",
            Self::Editor => "Free cam",
        }
    }

    /// What the camera shows, its button's tooltip.
    pub fn does(self) -> &'static str {
        match self {
            Self::Player => "The game as the player sees it",
            Self::Free => "The game from where a call has put the camera",
            Self::Editor => "Flies your own camera while the game runs",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// The picture's aspect before its first frame.
pub const DEFAULT_ASPECT: f32 = 16.0 / 9.0;

/// The lens a Free view placed by `game.camera` takes when the viewport
/// has none to give, horizontal degrees across 4:3.
pub const DEFAULT_FOV: f32 = crate::camera::DEFAULT_FOV;

/// The clip planes the panel's gizmo draws with: the picture has no depth
/// to agree with, so only the near plane's clipping shows.
const PICTURE_NEAR: f32 = 0.05;
const PICTURE_FAR: f32 = 4000.0;

/// An eye in the conventions of `render.view`: radians, yaw about +z from
/// +x towards +y, pitch up positive; `fov` is the horizontal lens in
/// degrees, as `render.view` takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

impl Pose {
    /// The pose the viewport's camera draws from, or `None` when it is
    /// not finite. Its lens is the 4:3 view's, in the game's measure
    /// (horizontal degrees across 4:3, `crate::camera::lens_of`): the game
    /// widens that view to the picture's `aspect` itself
    /// (`crate::camera::drawn_vertical`), so the lens sent is the one whose
    /// drawn vertical field is the camera's: the camera's own at 4:3 and
    /// wider, a smaller 4:3 lens in a narrower picture. (A lens widened to
    /// the picture's aspect first came out wider again in the game: 60
    /// degrees vertical drew at 75.)
    pub fn of(camera: &Camera, aspect: f32) -> Option<Self> {
        let forward = camera.forward();
        let fov = crate::camera::lens_of(crate::camera::lens_vertical_for(camera.fov_y, aspect))
            .clamp(*ViewParams::FOV_DEGREES.start(), *ViewParams::FOV_DEGREES.end());
        let pose = Self {
            eye: camera.eye(),
            yaw: forward[1].atan2(forward[0]),
            pitch: forward[2]
                .clamp(-1.0, 1.0)
                .asin()
                .clamp(-ViewParams::PITCH_LIMIT, ViewParams::PITCH_LIMIT),
            fov,
        };
        (pose.eye.iter().all(|v| v.is_finite())
            && pose.yaw.is_finite()
            && pose.pitch.is_finite()
            && pose.fov.is_finite())
        .then_some(pose)
    }

    /// The `render.view` params.
    pub fn params(&self) -> Value {
        json!({"eye": self.eye, "yaw": self.yaw, "pitch": self.pitch, "fov": self.fov})
    }

    pub(crate) fn padded(mut self, scale: f32) -> Self {
        let half = (self.fov.to_radians() * 0.5).tan() * scale;
        self.fov = (2.0 * half.atan()).to_degrees().min(*ViewParams::FOV_DEGREES.end());
        self
    }

    /// The camera the game draws this pose with in a picture of `aspect`
    /// (width over height): [`Camera::ray`] unprojects a pixel of the
    /// picture, [`Camera::project`] finds a world point's pixel, and its
    /// view and projection place the gizmo over the picture.
    pub fn camera(&self, aspect: f32) -> Camera {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let forward = [cy * cp, sy * cp, sp];
        let right = normalize(cross(forward, [0.0, 0.0, 1.0]));
        let up = cross(right, forward);
        // The vertical field the game draws the lens with at this aspect.
        let fov_y = crate::camera::drawn_vertical(crate::camera::vertical_of(self.fov), aspect);
        Camera {
            target: add(self.eye, forward),
            // The orbit camera's yaw and pitch name the other way.
            yaw: self.yaw + std::f32::consts::PI,
            pitch: -self.pitch,
            distance: 1.0,
            fov_y,
            exact: Some(Exact {
                eye: self.eye,
                forward,
                up,
                near: PICTURE_NEAR,
                far: PICTURE_FAR,
            }),
            ortho: None,
        }
    }
}

/// The Game panel picture's aspect (width over height): its newest
/// frame's, or [`DEFAULT_ASPECT`] before the first.
pub fn picture_aspect(app: &App) -> f32 {
    app.pairing
        .picture
        .as_ref()
        .and_then(|p| p.frame())
        .filter(|f| f.width > 0 && f.height > 0)
        .map_or(DEFAULT_ASPECT, |f| f.width as f32 / f.height as f32)
}

/// How long after a refused `render.view` the view is sent again.
pub(super) const RETRY: std::time::Duration = std::time::Duration::from_secs(1);

/// What the panel's camera has sent to the game.
#[derive(Debug, Default)]
pub struct Sync {
    mode: Mode,
    /// A choice not yet sent: the explicit placement `game.camera` gave a
    /// Free view, if any.
    due: Option<Option<Pose>>,
    /// The pose the game last drew from `render.view`; `None` after a reset
    /// or before any.
    sent: Option<Pose>,
    /// A Free view placed at a given pose (a cinematic, `game.camera` with
    /// an `eye`): it stays outside Play.
    pinned: bool,
}

impl Sync {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The pose the game's picture is drawn from: the last `render.view`
    /// sent, or `None` in Player (the game's own view, whose pose Studio
    /// does not send) and before any.
    pub fn drawn(&self) -> Option<Pose> {
        self.sent
    }

    /// Choose `mode`; the next [`Sync::step`] sends it. `place` is where a
    /// Free view starts (default: the viewport's eye).
    pub fn choose(&mut self, mode: Mode, place: Option<Pose>) {
        self.mode = mode;
        self.pinned = mode == Mode::Free && place.is_some();
        self.due = Some(place);
        self.sent = None;
    }

    /// Outside Play (`state` not playing) there is one camera, the
    /// editor's, and the game at rest follows it:
    /// Player and an unplaced Free view are left for Editor. A Free view
    /// placed at a pose (a cinematic's camera, `game.camera` with an `eye`)
    /// is a choice and stays.
    pub fn editor_at_rest(&mut self, state: super::warm::PlayState) {
        let pinned = self.mode == Mode::Free && self.pinned;
        if state != super::warm::PlayState::Playing && self.mode != Mode::Editor && !pinned {
            self.choose(Mode::Editor, None);
        }
    }

    /// The game was not there this frame (or is a new one): whatever it
    /// drew from is gone, so Editor sends again when it is back.
    pub fn forget(&mut self) {
        self.sent = None;
        // A private view a new game does not have is placed again.
        if self.mode != Mode::Player && self.due.is_none() {
            self.due = Some(None);
        }
    }

    /// Once a frame, with the viewport's `eye`: send what the mode needs,
    /// at most one `render.view`. `Ok(true)` when one was sent.
    pub fn step(&mut self, game: &mut dyn Link, eye: Option<Pose>) -> Result<bool, String> {
        if let Some(place) = self.due.take() {
            let pose = match self.mode {
                Mode::Player => None,
                _ => match place.or(eye) {
                    Some(pose) => Some(pose),
                    // No eye to place yet: try again next frame.
                    None => {
                        self.due = Some(place);
                        return Ok(false);
                    }
                },
            };
            let params = pose.map_or_else(|| json!({"reset": true}), |p| p.params());
            if let Err(why) = game.call(method::RENDER_VIEW, params) {
                self.due = Some(place);
                return Err(why);
            }
            self.sent = pose;
            return Ok(true);
        }
        // Free stays where it was placed, with the editor's lens.
        if self.mode == Mode::Free
            && let (Some(sent), Some(eye)) = (self.sent, eye)
            && sent.fov != eye.fov
        {
            let pose = Pose { fov: eye.fov, ..sent };
            game.call(method::RENDER_VIEW, pose.params())?;
            self.sent = Some(pose);
            return Ok(true);
        }
        let Some(pose) = eye.filter(|_| self.mode == Mode::Editor) else {
            return Ok(false);
        };
        if self.sent == Some(pose) {
            return Ok(false);
        }
        // The view is placed (`render.view` above, which waits for the
        // game's frame): the editor camera moving on goes by
        // `render.view.live`, answered at once and drawn on the game's
        // display frames, not at the guest's scene rate.
        let live = self.sent.is_some();
        game.call(if live { method::RENDER_VIEW_LIVE } else { method::RENDER_VIEW }, pose.params())?;
        self.sent = Some(pose);
        Ok(true)
    }
}

/// The real game's link: the call goes to the link's thread and its answer
/// is not held up for. A live move of a placed view goes on the camera's own
/// connection instead (`play::camera_link`), never behind the link's calls.
struct Queued<'a>(&'a Play, &'a super::camera_link::LiveCamera);

impl Link for Queued<'_> {
    fn call(&mut self, name: &str, params: Value) -> Result<Value, String> {
        // A game that does not offer the live move places the view again.
        let name = if name == method::RENDER_VIEW_LIVE && !self.0.has_method(method::RENDER_VIEW_LIVE) {
            method::RENDER_VIEW
        } else {
            name
        };
        if name == method::RENDER_VIEW_LIVE && self.1.send(&params) {
            return Ok(Value::Null);
        }
        // A placement (or a reset): the moves wait on the link until the
        // game has answered it.
        if name == method::RENDER_VIEW {
            self.1.placed.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        // The newest pose replaces one the link has not sent yet (the
        // slots are per method: a placement and a live move are two).
        if let Some(l) = &self.0.link {
            l.call_latest(name, params, Purpose::Control("camera"));
        }
        Ok(Value::Null)
    }
}

impl Play {
    /// Once a frame: the panel's camera, over the own game's link. With no
    /// own game paired that offers `render.view` there is nothing to send,
    /// and the next one is told the camera again.
    pub(super) fn drive_camera(&mut self, app: &mut App) {
        // The VR bench's mirror camera owns `render.view` while it is on.
        if self.bench.mirror {
            return;
        }
        // Walk here on a tick-zero preview mounts before the local player
        // exists. Keep drawing from the editor eye while the game runs its
        // opening ticks and places the player. The pending Player reset
        // goes out on the move's reply (or if the spawn is abandoned).
        if app.pairing.view.mode() == Mode::Player
            && app.pairing.play_state == super::warm::PlayState::Playing
            && self.pending_spawn.is_some()
            && matches!(self.waiting, super::Waiting::Launch | super::Waiting::Spawn(_))
        {
            return;
        }
        // A held boot can name the map before activation clears private
        // views. The launch pose covers the first draw. Wait for in-level
        // status before placing the latest eye over the link.
        let up = self.is_paired()
            && self.child_endpoint.is_some()
            && self.endpoint() == self.child_endpoint.as_ref()
            && self.has_method(method::RENDER_VIEW)
            && self.map().is_some()
            && self.game_load().is_none()
            && !(app.pairing.held && self.world_cut.waiting())
            && self.camera_refused.is_none_or(|t| t.elapsed() >= RETRY);
        // The camera's own connection stays open while the own game is
        // paired, whether or not a move can go now (a load, a refusal).
        let own = self.is_paired() && self.child_endpoint.is_some() && self.endpoint() == self.child_endpoint.as_ref();
        let now = std::time::Instant::now();
        app.pairing.live_camera.keep(self.endpoint().filter(|_| own), now);
        if app.pairing.live_camera.take_refusal().is_some() {
            // The game has no view to move (a map change or an activation
            // released it): it is placed again on the link.
            app.pairing.view.forget();
        }
        if !up {
            app.pairing.view.forget();
            app.pairing.live_camera.placed.store(false, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        // At rest the editor camera flies free. The view mode was selected
        // before drive_fly_out sampled the player's eye.
        if app.pairing.held && !app.pairing.input.captured() {
            if app.pairing.camera.mode != super::presence::CameraMode::Free
                && let Err(why) = Play::set_camera_mode(app, super::presence::CameraMode::Free)
            {
                app.error(why);
            }
        }
        self.send_camera(app, now);
    }

    /// The viewport samples navigation after the regular Play update.
    /// Give an already placed live camera that move before UI submission.
    /// Sync remembers it, so the next update sends nothing for the same eye.
    pub(crate) fn camera_moved(&self, app: &mut App) {
        if !self.bench.mirror && app.pairing.view.mode() == Mode::Editor
            && app.pairing.view.drawn().is_some() && !app.pairing.input.captured()
        {
            self.send_camera(app, std::time::Instant::now());
        }
    }

    fn send_camera(&self, app: &mut App, now: std::time::Instant) {
        let mut eye = Pose::of(app.session.camera(), picture_aspect(app));
        let wide = super::pane_size::overscan(app);
        if wide {
            eye = eye.map(|pose| pose.padded(app.pairing.pane.margin.scale()));
        }
        let pairing = &mut app.pairing;
        let stepped = pairing.view.step(&mut Queued(self, &pairing.live_camera), eye);
        match stepped {
            Ok(true) => {
                if wide && let Some(pose) = eye {
                    app.pairing.pane.margin.sent(pose, now);
                }
                app.pairing.world_pick.camera_moved();
                if let Some(picture) = app.pairing.picture.as_mut() {
                    picture.note_input(now);
                }
            }
            Ok(false) => {}
            Err(why) => app.error(why),
        }
    }
}

#[cfg(test)]
mod tests;
