//! The Pose stage's Level background (docs/apps/studio/pose-studio.md,
//! "Level"): a map's level drawn by the game's renderer as the World
//! viewport draws it (its BSPs' worlds, `level_picture::layers::world_layers`,
//! and its sky), from the stage's camera carried to a spot of the level,
//! the character standing there and lit by the level's light under it.
//!
//! ```text
//!  map ─► read_all_with_palette ─► NativeWorld per BSP ─► world layers ─┐
//!      └► scenario_skies ─► HostSky ─► SkyLayer ────────────────────────┼─► LevelFrame from
//!      └► starting locations, camera points (app::pose_spots), dropped  │   level_view(stage view, spot)
//!         to the floor ────────────────────────────────────────────────┘
//!  stage (0, 0, feet) ─► the spot, turned by its facing; the backdrop pass
//!  keeps whichever of the character and the level is nearer per pixel
//! ```

use std::sync::{Arc, Mutex};

use game_render::native_objects_glue::SEAMS;
use game_render::native_objects_glue::host::HostSky;
use level_frame::Shared;
use scenario_edit::geometry::{Ray, Tri};
use scenario_edit::native_view::{Lighting, NativeLoad, NativeWorld, ScenePalette};
use scenario_edit::render::SharedWorlds;

use super::App;
use super::pose_spots::{Spot, level_spots};
use super::stage_light::{Ambient, Lamp, Rig};
use crate::viewport::level::SkyLayer;

/// How far the level's frame reaches: past any level's far side.
pub const LEVEL_FAR: f32 = 4000.0;

/// How far under a spot its floor is looked for.
const FLOOR_REACH: f32 = 200.0;

/// A loaded level for the Level background.
pub(crate) struct PoseLevel {
    /// The worlds as the frame's opaque and after-lights layers.
    pub layers: (Shared, Shared),
    /// Kept alive with the layers.
    _worlds: SharedWorlds,
    /// The level's sky, when it loaded.
    pub sky: Option<Arc<Mutex<SkyLayer>>>,
    /// What of the level does not draw: BSPs that did not read, the sky.
    pub gaps: Vec<String>,
    /// The BSPs as read, for the light under a spot.
    loads: Vec<NativeLoad>,
    /// The worlds' triangles, for the floor under a spot.
    floor: Vec<Tri>,
    /// The scenario's own spots, each on the floor under it.
    pub spots: Vec<Spot>,
}

impl PoseLevel {
    /// Render a clean still for HUD Design. A disc level starts at a
    /// player spawn, at eye height and looking along the spawn's facing.
    pub(super) fn hud_frame(
        &self, renderer: &mut native_render::Renderer, open: Option<scenario_edit::geometry::Camera>,
        size: (u32, u32), tick: u32,
    ) -> Result<(native_render::HostedFrame, bool), String> {
        let camera = if let Some(open) = open {
            let [forward, _, up] = open.basis();
            level_frame::camera(open.eye(), forward, up, open.fov_y)
        } else {
            let spot = self.spots.first().ok_or("the disc level has no camera or player start")?;
            let (sin, cos) = spot.facing.to_radians().sin_cos();
            let [x, y, z] = spot.position;
            level_frame::camera([x, y, z + 0.62], [cos, sin, 0.0], [0.0, 0.0, 1.0], 60f32.to_radians())
        };
        let camera = level_frame::fit_aspect(frame_types::RenderCamera { far: LEVEL_FAR, ..camera }, size.0 as f32 / size.1 as f32);
        let scene = self.sky.iter().cloned().map(|sky| sky as level_frame::SharedScene).collect();
        let hosted = level_frame::LevelFrame {
            camera, opaque: vec![self.layers.0.clone()],
            after_lights: vec![self.layers.1.clone()], scene, look: level_frame::Look::noon(),
        }.draw(renderer, size, tick);
        // The BSP is already drawable while the optional sky compiles.
        let warming = self.sky.as_ref().is_some_and(|sky| scenario_edit::render::lock(sky).warming());
        Ok((hosted, warming))
    }

    /// The open level from the preview camera, placed at its first floor spot.
    pub(crate) fn preview_frame(
        &mut self, renderer: &mut native_render::Renderer, view: frame_types::RenderCamera,
        size: [u32; 2], tick: u32, look: level_frame::Look, bounds: Option<([f32; 3], [f32; 3])>,
    ) -> (native_render::HostedFrame, f32) {
        let (spot, facing) = self.spots.first().map_or(([0.0; 3], 0.0), |s| (s.position, s.facing));
        let (centre, foot) = bounds.map_or(([0.0; 3], 0.0), |b| (super::model_view::framing::middle(b), b.0[2]));
        let (sin, cos) = facing.to_radians().sin_cos();
        let anchor = [spot[0] - cos * centre[0] + sin * centre[1], spot[1] - sin * centre[0] - cos * centre[1], spot[2]];
        let camera = level_view(view, anchor, facing, foot);
        let middle = level_point(centre, anchor, facing, foot);
        let camera = self.between(middle, camera.position).map_or(camera, |p| cut_near(camera, p));
        let scene: Vec<level_frame::SharedScene> = self.sky.iter().cloned().map(|s| s as level_frame::SharedScene).collect();
        let frame = level_frame::LevelFrame {
            camera, opaque: vec![Arc::clone(&self.layers.0)],
            after_lights: vec![Arc::clone(&self.layers.1)], scene, look,
        };
        (frame.draw(renderer, (size[0], size[1]), tick), camera.far)
    }

    /// The floor under `p` (looked for from a little above it), else `p`.
    pub fn floor_under(&self, p: [f32; 3]) -> [f32; 3] {
        let ray = Ray { origin: [p[0], p[1], p[2] + 0.25], dir: [0.0, 0.0, -1.0] };
        scenario_edit::geometry::surface(&self.floor, &ray).filter(|hit| p[2] + 0.25 - hit[2] <= FLOOR_REACH).unwrap_or(p)
    }

    /// Where the level stands between `eye` and `centre` (the character's
    /// middle): the point of the world nearest the character on the line
    /// from it to the eye, when the world crosses that line. What hides
    /// the character from the camera: the level's frame cuts away all of
    /// the world nearer the eye than it ([`cut_near`]).
    pub fn between(&self, centre: [f32; 3], eye: [f32; 3]) -> Option<[f32; 3]> {
        let d = [eye[0] - centre[0], eye[1] - centre[1], eye[2] - centre[2]];
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if length < 1e-3 {
            return None;
        }
        let ray = Ray { origin: centre, dir: d.map(|v| v / length) };
        let t = self.floor.iter().filter_map(|tri| ray.triangle(&tri.p)).filter(|t| *t < length).min_by(f32::total_cmp)?;
        Some([centre[0] + ray.dir[0] * t, centre[1] + ray.dir[1] * t, centre[2] + ray.dir[2] * t])
    }

    /// The light on the floor under `p` (`NativeLoad::light_at`): the
    /// first BSP's that has one.
    pub fn light_at(&self, p: [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
        self.loads.iter().find_map(|l| l.light_at(p))
    }
}

/// What the level's load reads of `app` for `map`, taken on the UI thread
/// (the map twice, the worlds' and the sky's, the executable's tables),
/// and the load itself, run off it.
pub(crate) fn level_load(app: &App, map: &str, ctx: &gfx::GfxContext) -> Result<impl FnOnce() -> Result<PoseLevel, String> + Send + 'static, String> {
    let native = app.source_native_map(map)?;
    let files = app.source_map_raw_files(map)?;
    let sky_map = app.source_native_map(map)?;
    let sky_files = app.source_map_raw_files(map)?;
    make_level(app, ctx, native, files, sky_map, sky_files)
}

/// Read the open document's BSP and sky for asset previews.
pub(crate) fn preview_level(app: &App, ctx: &gfx::GfxContext) -> Result<impl FnOnce() -> Result<PoseLevel, String> + Send + 'static, String> {
    let source = app.session.source().ok_or("Open a level to use its backdrop")?;
    let open = || super::tag_browse::ShownMap::of(source.clone()).open_native();
    let (native, files) = open()?;
    let (sky_map, sky_files) = open()?;
    make_level(app, ctx, native, files, sky_map, sky_files)
}

fn make_level(
    app: &App, ctx: &gfx::GfxContext,
    mut native: map::NativeMap, mut files: assets::ResourceFiles,
    sky_map: map::NativeMap, sky_files: assets::ResourceFiles,
) -> Result<impl FnOnce() -> Result<PoseLevel, String> + Send + 'static, String> {
    let palette = app.session.scene_palette.clone();
    let palettes = ScenePalette::stage_palettes(app.session.scene_palette.as_ref());
    let formats = app.session.stream_formats.clone();
    let defaults = app.session.object_defaults;
    let constants = app.session.sky_constants.clone();
    let (device, queue) = (ctx.device.clone(), ctx.queue.clone());
    Ok(move || {
        let (loads, errors) = scenario_edit::native_view::read_all_with_palette(&mut native, &mut files, palette.as_ref());
        if loads.is_empty() {
            let why = errors.first().map_or("its scenario has no BSP".to_owned(), |(i, e)| format!("BSP {i}: {e}"));
            return Err(why);
        }
        let mut gaps: Vec<String> = errors.iter().map(|(i, e)| format!("BSP {i}: {e}")).collect();
        let worlds: SharedWorlds = Arc::new(Mutex::new(loads.iter().map(|l| NativeWorld::new(&device, &queue, l, Lighting::Game)).collect()));
        for w in scenario_edit::render::lock(&worlds).iter() {
            gaps.extend(w.gap().map(|g| format!("world: {g}")));
        }
        let layers = level_picture::layers::world_layers(&worlds);
        let floor: Vec<Tri> = loads.iter().flat_map(NativeLoad::triangles).collect();
        let sky = constants.and_then(|constants| {
            let mut sky_map = sky_map;
            let sky = *scenario_edit::scene::scenario_skies(&mut sky_map).first().ok_or("its scenario names no sky")?;
            let host = HostSky::load(sky_map, sky_files, palettes, formats, sky, constants, &device, &queue, SEAMS)?;
            Ok(Arc::new(Mutex::new(SkyLayer::new(host, &device, defaults))))
        });
        let sky = sky.map_err(|why| gaps.push(format!("sky: {why}"))).ok();
        let mut level = PoseLevel { layers, _worlds: worlds, sky, gaps, loads, floor, spots: Vec::new() };
        level.spots = level_spots(&mut native).into_iter().map(|s| Spot { position: level.floor_under(s.position), ..s }).collect();
        Ok(level)
    })
}

/// The stage's view `view` carried into the level: the stage's point
/// (0, 0, `feet`), where the character's soles are, put at `spot`, the
/// stage's +x (the character's front) turned to `facing` (degrees about
/// up); its far plane past the level ([`LEVEL_FAR`]).
pub(crate) fn level_view(view: frame_types::RenderCamera, spot: [f32; 3], facing: f32, feet: f32) -> frame_types::RenderCamera {
    let (s, c) = facing.to_radians().sin_cos();
    let turn = |v: [f32; 3]| [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]];
    let eye = turn([view.position[0], view.position[1], view.position[2] - feet]);
    frame_types::RenderCamera {
        position: [eye[0] + spot[0], eye[1] + spot[1], eye[2] + spot[2]],
        forward: turn(view.forward),
        up: turn(view.up),
        far: LEVEL_FAR.max(view.far),
        ..view
    }
}

/// A point `p` of the stage carried into the level as [`level_view`]
/// carries the stage's camera.
pub(crate) fn level_point(p: [f32; 3], spot: [f32; 3], facing: f32, feet: f32) -> [f32; 3] {
    let (s, c) = facing.to_radians().sin_cos();
    [c * p[0] - s * p[1] + spot[0], s * p[0] + c * p[1] + spot[1], p[2] - feet + spot[2]]
}

/// `view` (in the level) with its near plane pushed just past `between`
/// (`PoseLevel::between`): the world between the eye and the character
/// cut away, as an editor's camera cuts a wall it stands behind. The W
/// depth the frame keeps does not move with the near plane.
pub(crate) fn cut_near(view: frame_types::RenderCamera, between: [f32; 3]) -> frame_types::RenderCamera {
    let depth: f32 = (0..3).map(|k| (between[k] - view.position[k]) * view.forward[k]).sum();
    frame_types::RenderCamera { near: view.near.max(depth + 0.05), ..view }
}

/// A way in the level (`way`) in the stage's frame, the character faced
/// to `facing` (degrees about up): [`level_point`]'s turn undone.
pub(crate) fn stage_way(way: [f32; 3], facing: f32) -> [f32; 3] {
    let (s, c) = facing.to_radians().sin_cos();
    [c * way[0] + s * way[1], -s * way[0] + c * way[1], way[2]]
}

impl Rig {
    /// The light of the level's floor under the character (`light`,
    /// `NativeLoad::light_at`) as a rig: its colour from everywhere, a
    /// little more from above, and a key from the way the lightmap says
    /// the light comes (`way`, the stage's frame, [`stage_way`]; from
    /// above the front with none), as the game lights an object from the
    /// lightmap it stands on: the light stays with the level as the
    /// character turns. The strengths
    /// go as the square root of the floor's light: the floor's texel is
    /// what reaches the ground, darker than what reaches a standing figure
    /// under an overhang or by a wall, and a figure in a dim spot still
    /// reads (Coagulation's open field, light 1.3, is lit as the root
    /// gives; Lockout's sheltered start, 0.21, about twice the linear).
    pub fn level(light: [f32; 3], way: [f32; 3]) -> Rig {
        let peak = light.iter().copied().fold(0.0f32, f32::max).max(1e-3);
        let colour = light.map(|c| (c / peak).clamp(0.0, 1.0));
        let root = peak.sqrt();
        // The lamps' frame with the camera not followed: yaw 0 from the
        // stage's +y, 90 from its -x (`stage_light::frame`); a light from
        // below is taken as one from above (the vector's sign).
        let length = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
        let (yaw, pitch) = if length > 1e-3 {
            let d = way.map(|v| v / length * if way[2] < 0.0 { -1.0 } else { 1.0 });
            ((-d[0]).atan2(d[1]).to_degrees().rem_euclid(360.0), d[2].clamp(-1.0, 1.0).asin().to_degrees().max(15.0))
        } else {
            (300.0, 55.0)
        };
        let key = Lamp { yaw, pitch, colour, strength: (root * 0.6).clamp(0.0, 2.0) };
        let off = Lamp { strength: 0.0, ..key };
        Rig {
            key,
            fill: off,
            rim: off,
            ambient: Ambient { sky: colour, ground: colour.map(|c| c * 0.6), strength: (root * 0.7).clamp(0.2, 2.0) },
            follow_camera: false,
            exposure: 0.0,
        }
        .clamped()
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stage's soles land on the spot, its front turned to the facing.
    #[test]
    fn the_stage_is_carried_to_the_spot() {
        let view = frame_types::RenderCamera {
            position: [2.0, 0.0, 1.0],
            forward: [-1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.05,
            far: 10.0,
        };
        let v = level_view(view, [10.0, 20.0, 5.0], 90.0, -0.5);
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        // Two in front of the character, 1.5 over its soles: now along +y.
        assert!(near(v.position, [10.0, 22.0, 6.5]), "{:?}", v.position);
        assert!(near(v.forward, [0.0, -1.0, 0.0]), "{:?}", v.forward);
        assert_eq!(v.far, LEVEL_FAR);
        assert!(near(level_point(view.position, [10.0, 20.0, 5.0], 90.0, -0.5), v.position), "a point goes where the eye goes");
        let cut = cut_near(v, [10.0, 21.0, 6.5]);
        assert!((cut.near - 1.05).abs() < 1e-4, "the near plane just past the wall: {}", cut.near);
        let rig = Rig::level([0.4, 0.8, 0.2], [0.0; 3]);
        // The light from the stage's -x (behind the character) and above.
        let back = Rig::level([1.0; 3], [-1.0, 0.0, 1.0]);
        assert!((back.key.yaw - 90.0).abs() < 1e-3 && (back.key.pitch - 45.0).abs() < 1e-3, "{:?}", back.key);
        assert!(near(stage_way([0.0, 1.0, 0.0], 90.0), [1.0, 0.0, 0.0]), "the level's +y is the stage's +x faced to 90");
        assert!(rig.ambient.strength > 0.0 && rig.key.colour[1] == 1.0);
    }
}
