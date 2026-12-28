//! The game that plays in the page, as the editor's screens reach it
//! (docs/apps/studio-web/web-play.md): what a press asks and what came back is
//! `page_play::Game`; here are its places and its picture in the editor's own
//! measures. `web/shell/play.rs` carries the asks to the page's host.

use dear_imgui_rs::TextureId;

pub use page_play::{Ask, Bots, Eye, Game, GameType, Level, Phase, Place, Said, Skill, Spawn, Start, View, Way};

use scenario_edit::RotationField;

use crate::app::App;
use crate::app::environment::SunAt;
use crate::camera::{MAX_FOV, MIN_FOV, lens_of, lens_vertical_for};

/// Why the tools rest while the game has the keyboard and the mouse.
pub const CAPTURED: &str = "The game has the mouse and keys. Press Escape to release them";
/// `render.view` refuses a steeper look: straight up has no way round.
const STEEPEST: f32 = 1.55;

/// The newest picture of the game, which the World shows in place of its own.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub texture: TextureId,
    /// How many came in the last second.
    pub fps: f32,
}

/// Where a Spartan at the editor's camera stands and looks.
pub fn place_of(app: &App) -> Place {
    let camera = app.session.camera();
    let (yaw, pitch) = agent_proto::sim::yaw_pitch(camera.forward().map(f64::from)).unwrap_or_default();
    Place { pos: camera.eye(), yaw, pitch }
}

/// Where a game that starts at `spawn` puts him: the level's own spawn needs
/// no place, and has the camera's.
pub fn start_place(app: &App, spawn: Spawn) -> Result<Place, &'static str> {
    if spawn != Spawn::Selection {
        return Ok(place_of(app));
    }
    let at = app.session.selected_transform().ok_or("Pick something in the level first: the game starts you at it")?;
    let [x, y, z] = at.position;
    let yaw = match at.rotation {
        Some(RotationField::Ypr([yaw, ..]) | RotationField::Facing(yaw)) => f64::from(yaw).to_degrees(),
        None => 0.0,
    };
    Ok(Place { pos: [x, y, z + ::try_range::LIFT], yaw, pitch: 0.0 })
}

/// The editor's camera as the game takes it, in a picture of `aspect` (width
/// over height): the lens is the one whose drawn vertical field is the
/// camera's, as the desktop sends it (`play::camera::Pose::of`).
pub fn eye_of(app: &App, aspect: f32) -> Option<Eye> {
    let camera = app.session.camera();
    let [x, y, z] = camera.forward();
    let eye = Eye {
        eye: camera.eye(),
        yaw: y.atan2(x),
        pitch: z.clamp(-1.0, 1.0).asin().clamp(-STEEPEST, STEEPEST),
        fov: lens_of(lens_vertical_for(camera.fov_y, aspect)).clamp(MIN_FOV, MAX_FOV),
    };
    (eye.eye.iter().all(|v| v.is_finite()) && eye.yaw.is_finite() && eye.pitch.is_finite() && eye.fov.is_finite()).then_some(eye)
}

/// The hour the level stands at here, in fiftieths: a cycle that runs would
/// ask for the sun every frame. `None` for the map's own light.
pub fn hour_of(app: &App) -> Option<f32> {
    match app.pairing.environment.sun_at(timeline::host_clock::Instant::now()) {
        SunAt::Hour(hour) => Some((hour.rem_euclid(24.0) * 50.0).round() / 50.0),
        SunAt::Own | SunAt::Angles(_) => None,
    }
}
