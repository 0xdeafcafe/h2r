//! What of the sky a click on the level viewport picks
//! (docs/apps/studio/light-lens.md, "Sky, clouds and sun in the
//! viewport"): the sun's or the moon's handle where they stand, else open
//! sky, which is the clouds at least [`CLOUDS_ABOVE`] degrees up while the
//! map has a cloud layer and the sky below that. The viewport
//! (`viewport::daylight`, `ViewportView::tool_input`) and `view.pick`
//! (`api::view`) both ask here, so a click and the API answer alike.
//!
//! Studio's viewport draws no volumetric clouds, so the clouds are a
//! band of the open sky, not a shape on the picture.
use timeline::host_clock::Instant;

use scenario_edit::geometry::Camera;

use crate::app::App;
use crate::app::environment::{self as env, CycleKind, SkyPick, SunAt};

/// The elevation (degrees) above which open sky picks the clouds.
pub const CLOUDS_ABOVE: f32 = 12.0;
/// How near the pointer must come to grab the sun or the moon, points.
pub const REACH: f32 = 14.0;

/// The elevation of direction `d` above the horizon, degrees (z up).
pub fn elevation(d: [f32; 3]) -> f32 {
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
    (d[2] / len).clamp(-1.0, 1.0).asin().to_degrees()
}

/// Open sky along `dir`: the clouds at [`CLOUDS_ABOVE`] degrees up and
/// higher when the map has a cloud layer (`clouds`), else the sky.
pub fn open_sky_pick(dir: [f32; 3], clouds: bool) -> SkyPick {
    if clouds && elevation(dir) >= CLOUDS_ABOVE { SkyPick::Clouds } else { SkyPick::Sky }
}

/// Whether the map has a cloud layer to pick: a `clds` tag as
/// `app::clouds::find` last read it (the time bar reads it each frame),
/// or cloud fields in the environment's draft. Those of a sky of its own are
/// layers of it, picked where they are.
pub fn has_clouds(app: &App) -> bool {
    if crate::app::clouds::in_its_sky(app) {
        return false;
    }
    crate::app::clouds::known(app) || !app.pairing.environment.draft.clouds.is_empty()
}

/// Toward the sun and the moon now, as the viewport's handles draw them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lights {
    pub sun: [f32; 3],
    pub moon: Option<[f32; 3]>,
    /// The map's script moves the sun: its handle takes no drag or click.
    pub scripted: bool,
}

/// The sun and the moon of the map's sky now; `None` with no sky sun. A level
/// whose sky tag has none has the sun of the sky it was given.
pub fn lights(app: &mut App, now: Instant) -> Option<Lights> {
    let Some((tag, _)) = env::tag_sun(app) else {
        let hour = app.pairing.environment.hour_now(now).rem_euclid(24.0);
        let sun = app.level_sky()?.day.sun(hour);
        return Some(Lights { sun, moon: Some(sun.map(|c| -c)), scripted: false });
    };
    // A sky of the level's own that stands still has its sun where its day has
    // it. What the game is given is what casts the light there: the moon at
    // night, and with neither up no way at all.
    let still = app.pairing.environment.draft.kind == CycleKind::Static;
    if let Some(sky) = app.level_sky().filter(|sky| still && !sky.light.keeps_level) {
        let sun = sky.day.sun(sky.day.hour(0.0));
        let moon = app.level_sky_now(None).and_then(|now| now.light().moon).map(|moon| moon.way);
        return Some(Lights { sun, moon, scripted: false });
    }
    let world = env::world(app);
    let state = &app.pairing.environment;
    let at = state.sun_at(now);
    let sun = env::sun_dir(&world, tag, at);
    let moon = match at {
        SunAt::Hour(h) => native_render::sky_bodies::moon_at(&world, tag, h, native_render::day_cycle::night().offset, native_render::sun_live::orbit_days()),
        _ => Some(sun.map(|c| -c)),
    };
    Some(Lights { sun, moon, scripted: state.draft.kind == CycleKind::Scripted })
}

/// Where the handles stand on a picture (0..1, x right, y down): the sun
/// while it is up, the moon while it is up and the sun is not. A handle
/// off the picture, or below `foot` (the time bar's top, as a share of
/// the picture's height), is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Handles {
    pub sun: Option<[f32; 2]>,
    pub moon: Option<[f32; 2]>,
}

/// The handles of `lights` on a picture `camera` draws at `aspect`.
pub fn handles(camera: &Camera, aspect: f32, lights: &Lights, foot: f32) -> Handles {
    let far = camera.near_far().1 * 0.5;
    let eye = camera.eye();
    let at = |d: [f32; 3]| {
        let p = [eye[0] + d[0] * far, eye[1] + d[1] * far, eye[2] + d[2] * far];
        camera.project(p, aspect).filter(|uv| (0.0..=1.0).contains(&uv[0]) && (0.0..=foot).contains(&uv[1]))
    };
    let up = |d: [f32; 3]| d[2] > -0.02;
    let sun = Some(lights.sun).filter(|d| up(*d)).and_then(at);
    let moon = lights.moon.filter(|m| up(*m) && !up(lights.sun)).and_then(at);
    Handles { sun, moon }
}

/// Which handle a pointer at `uv` on a picture `size` points across is on
/// (within [`REACH`]): the sun before the moon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Sun,
    Moon,
}

pub fn light_at(h: &Handles, uv: [f32; 2], size: [f32; 2]) -> Option<Light> {
    let near = |p: Option<[f32; 2]>| {
        p.is_some_and(|p| ((p[0] - uv[0]) * size[0]).hypot((p[1] - uv[1]) * size[1]) <= REACH)
    };
    if near(h.sun) {
        Some(Light::Sun)
    } else if near(h.moon) {
        Some(Light::Moon)
    } else {
        None
    }
}

/// The label a hover over open sky shows.
pub fn hover_text(pick: SkyPick) -> &'static str {
    match pick {
        SkyPick::Sky => "Sky \u{b7} click to select",
        SkyPick::Clouds => "Clouds \u{b7} double-click to edit",
        SkyPick::Sun => "Sun \u{b7} click to select",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(deg: f32) -> [f32; 3] {
        let r = deg.to_radians();
        [r.cos(), 0.0, r.sin()]
    }

    #[test]
    fn open_sky_is_the_clouds_from_twelve_degrees_up_when_the_map_has_a_layer() {
        assert_eq!(open_sky_pick(up(30.0), true), SkyPick::Clouds);
        assert_eq!(open_sky_pick(up(CLOUDS_ABOVE + 0.1), true), SkyPick::Clouds);
        assert_eq!(open_sky_pick(up(CLOUDS_ABOVE - 0.1), true), SkyPick::Sky, "low sky stays the sky");
        assert_eq!(open_sky_pick(up(5.0), true), SkyPick::Sky);
        assert_eq!(open_sky_pick(up(80.0), false), SkyPick::Sky, "no layer: the sky");
        assert!((elevation([0.0, 0.0, 2.0]) - 90.0).abs() < 1e-4);
        assert!((elevation([1.0, 1.0, 0.0])).abs() < 1e-4);
    }

    #[test]
    fn the_sun_handle_stands_where_its_direction_projects_and_the_moon_only_when_the_sun_is_down() {
        // Looking along +x from below, level: the sun 10 degrees up ahead.
        let camera = Camera { target: [10.0, 0.0, 0.0], yaw: std::f32::consts::PI, pitch: 0.0, distance: 10.0, ..Camera::default() };
        let lights = Lights { sun: up(10.0), moon: Some(up(-10.0)), scripted: false };
        let h = handles(&camera, 16.0 / 9.0, &lights, 1.0);
        let sun = h.sun.expect("ahead and up");
        assert!((sun[0] - 0.5).abs() < 1e-3 && sun[1] < 0.5, "{sun:?}");
        assert_eq!(h.moon, None, "the sun is up");
        assert_eq!(light_at(&h, sun, [960.0, 540.0]), Some(Light::Sun));
        assert_eq!(light_at(&h, [sun[0] + 0.1, sun[1]], [960.0, 540.0]), None, "96 points off");

        let night = Lights { sun: up(-10.0), moon: Some(up(10.0)), scripted: false };
        let h = handles(&camera, 16.0 / 9.0, &night, 1.0);
        assert_eq!(h.sun, None);
        assert_eq!(light_at(&h, h.moon.unwrap(), [960.0, 540.0]), Some(Light::Moon));
        // Above the time bar only.
        assert_eq!(handles(&camera, 16.0 / 9.0, &lights, 0.2).sun, None);
    }
}
