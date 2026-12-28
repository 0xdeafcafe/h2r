//! `view.*`: the viewport camera, and offscreen snapshots of the open map
//! (its textured world and placed models when it has them, else the grey
//! world and markers) through the viewport's own renderer, with no window,
//! and what that renderer draws (`view.stats`: lightmaps, materials, the
//! map's sun and fog), and what a click on the viewport picks
//! (`view.pick`: a placement, a surface, the sky, the clouds, the sun).

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use scenario_edit::geometry::{BspLighting, Camera, Occluders, Ortho};
use scenario_edit::layers::{LayerId, Preset};
use scenario_edit::native_view::Lighting;
use scenario_edit::render::Viewport;
use scenario_edit::scene::{Blend, Scene};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::vec3;
use super::{P, Reply, err};
use crate::App;
use crate::app::Action;
use crate::app::sky_from::From;
use crate::app::object_light::{Brightness, checked_brightness};
use crate::app::object_lights::Light as ObjectLight;
use crate::viewport::StageAction;

/// A wgpu device for offscreen renders, made on the first.
pub struct Gpu {
    _census: mem_watch::gpu::DeviceRegistration,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    /// The context the game's renderer draws the level on
    /// (`viewport::level::LevelView`), the same device.
    pub(super) ctx: gfx::GfxContext,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        // The process's one headless instance: devices of separate
        // instances can compare equal, and the renderers' per-device caches
        // would hand one device's shaders to another
        // (`gfx::GfxContext::headless`).
        let gpu = gfx::GfxContext::headless().map_err(|e| anyhow!("wgpu: {e}"))?;
        Ok(Gpu {
            _census: gpu.watch_resources(),
            device: gpu.device.clone(),
            queue: gpu.queue.clone(),
            ctx: gpu,
        })
    }
}

fn camera_json(c: &Camera) -> Value {
    let mut v = json!({
        "yaw": c.yaw.to_degrees(),
        "pitch": c.pitch.to_degrees(),
        "distance": c.distance,
        "target": c.target,
        "eye": c.eye(),
    });
    if let Some(o) = &c.ortho {
        v["projection"] = json!("ortho");
        v["ortho"] = json!({"span": o.span, "near": o.near, "far": o.far});
    }
    v
}

/// The revision of the picture the viewport draws, recorded in a capture's
/// receipt: a card's captures are stale when it differs
/// (docs/apps/studio/visual-bible.md, "Rules and limits"). Bump it with any
/// change to what the viewport draws for a fixed camera.
pub const RENDERER: &str = concat!("studio-viewport/", env!("CARGO_PKG_VERSION"), "+go4");

/// A scale bar's length in world units: `scale_bar` as a number, or for
/// `true` the largest 1, 2 or 5 times a power of ten that is at most a
/// quarter of `span`.
fn bar_length(p: &P, span: f32) -> Result<Option<f32>, agent_proto::RpcError> {
    let bad = || err(code::INVALID_PARAMS, "scale_bar: true, or a length in world units above 0 and under the span");
    match p.get("scale_bar") {
        None | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => {
            let cap = span / 4.0;
            let decade = 10f32.powf(cap.log10().floor());
            let len = [5.0, 2.0, 1.0]
                .into_iter()
                .map(|m| m * decade)
                .find(|l| *l <= cap)
                .unwrap_or(decade);
            Ok(Some(len))
        }
        Some(v) => match v.as_f64() {
            Some(l) if l > 0.0 && (l as f32) < span => Ok(Some(l as f32)),
            _ => Err(bad()),
        },
    }
}

/// The ortho camera `view.snapshot` asks for: `cam` turned to `axis` with
/// a `span` wide picture. `clip` is how far from the target plane the
/// slab reaches: `near` toward the camera, `far` away (both default to the
/// span).
fn ortho_camera(cam: &mut Camera, p: &P) -> Result<Ortho, agent_proto::RpcError> {
    let axis = p.opt_str("axis")?.unwrap_or("top");
    let (yaw, pitch) = crate::camera::axis_pose(axis).ok_or_else(|| {
        err(code::INVALID_PARAMS, format!("axis: +x, -x, +y, -y or top, not {axis:?}"))
    })?;
    let span = p
        .opt_f32("span")?
        .ok_or_else(|| err(code::INVALID_PARAMS, "span is required with projection ortho (world units across the picture)"))?;
    if !(0.01..=100_000.0).contains(&span) {
        return Err(err(code::INVALID_PARAMS, "span: 0.01 to 100000 world units"));
    }
    let (mut near, mut far) = (span, span);
    if let Some(c) = p.get("clip") {
        let c = P(c);
        near = c.opt_f32("near")?.unwrap_or(near);
        far = c.opt_f32("far")?.unwrap_or(far);
        if near <= 0.0 || far <= 0.0 {
            return Err(err(code::INVALID_PARAMS, "clip: near and far above 0"));
        }
    }
    cam.yaw = yaw;
    cam.pitch = pitch;
    cam.exact = None;
    cam.distance = near + 0.001;
    let o = Ortho { span, near: 0.001, far: cam.distance + far };
    cam.ortho = Some(o);
    Ok(o)
}

/// Applies `yaw`, `pitch` (degrees), `distance` and `target` from `p`.
/// Any of them leaves an authored pose (`Camera::exact`, the level's
/// opening camera), which would otherwise keep the eye where it was.
fn apply_camera(c: &mut Camera, p: &P) -> Result<(), agent_proto::RpcError> {
    if ["yaw", "pitch", "distance", "target"].iter().any(|k| p.has(k)) {
        c.exact = None;
    }
    if let Some(v) = p.opt_f32("yaw")? {
        c.yaw = v.to_radians();
    }
    if let Some(v) = p.opt_f32("pitch")? {
        c.pitch = v.to_radians().clamp(-1.55, 1.55);
    }
    if let Some(v) = p.opt_f32("distance")? {
        if v <= 0.0 {
            return Err(err(code::INVALID_PARAMS, "distance: more than 0"));
        }
        c.distance = v;
    }
    if let Some(v) = p.get("target") {
        c.target = vec3("target", v)?;
    }
    Ok(())
}

pub fn camera(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let speed = p.opt_f32("fly_speed")?;
    if speed.is_some_and(|s| !(crate::camera::MIN_SPEED..=crate::camera::MAX_SPEED).contains(&s)) {
        return Err(err(code::INVALID_PARAMS, "fly_speed: 0.5..1000 world units per second"));
    }
    let fov = p.opt_f32("fov")?;
    if fov.is_some_and(|f| !(crate::camera::MIN_FOV..=crate::camera::MAX_FOV).contains(&f)) {
        return Err(err(code::INVALID_PARAMS, "fov: 30..110 degrees across a 4:3 view, the game's measure"));
    }
    if let Some(f) = p.get("focus") {
        let q = P(f);
        let entry = q.entry(app)?;
        app.perform(Action::Select(Some(entry)), false)
            .map_err(super::scenario::refused)?;
        app.perform(Action::FocusSelected, false)
            .map_err(super::scenario::refused)?;
    }
    if p.bool("all")? {
        app.perform(Action::FrameAll, false)
            .map_err(super::scenario::refused)?;
    }
    if let Some(name) = p.opt_str("from")? {
        let from = From::ALL.into_iter().find(|from| from.id() == name).ok_or_else(|| err(code::INVALID_PARAMS, "from: level or outside"))?;
        app.sky_look_from(from).map_err(|why| err(code::REFUSED, why))?;
    }
    apply_camera(app.session.camera_mut(), p)?;
    // A pose given here ends the flight out of the Spartan's head.
    app.pairing.flight = app.pairing.flight.filter(|f| f.holds(app.session.camera()));
    // The level's opening camera does not take the pose back on the
    // next frame drawn.
    app.keep_level_camera();
    if let Some(speed) = speed {
        app.dispatch(Action::SetFlySpeed(speed));
    }
    if let Some(fov) = fov {
        app.dispatch(Action::SetCameraFov(fov));
    }
    // The lens setting over any pose the call gave.
    app.apply_camera_lens();
    let mut reply = camera_json(app.session.camera());
    reply["fly_speed"] = json!(app.fly_speed());
    reply["fov"] = json!(app.camera_fov());
    Ok(reply)
}

pub fn layers(app: &mut App, p: &P) -> Reply {
    // Validate the whole request before applying its changes in one action.
    let mut next = app.layers.clone();
    if let Some(name) = p.opt_str("preset")? {
        let preset = Preset::ALL.into_iter().find(|preset| preset.id() == name)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("unknown layer preset {name:?}")))?;
        next.apply(preset);
    }
    if let Some(set) = p.get("set") {
        let entries = set.as_object()
            .ok_or_else(|| err(code::INVALID_PARAMS, "set must map layer names to booleans"))?;
        for (name, value) in entries {
            let layer = LayerId::all().find(|id| id.id() == name.as_str())
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("unknown layer {name:?}")))?;
            let on = value.as_bool().ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("set.{name} must be true or false"))
            })?;
            next.set(layer, on);
        }
    }
    if let Some(marks) = p.get("marks") {
        let entries = marks.as_object()
            .ok_or_else(|| err(code::INVALID_PARAMS, "marks must map layer names to booleans"))?;
        for (name, value) in entries {
            let layer = LayerId::markers().chain(LayerId::VOLUMES).find(|id| id.id() == name.as_str())
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("no markers are named {name:?}")))?;
            let on = value.as_bool().ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("marks.{name} must be true or false"))
            })?;
            next.set_mark(layer, on);
        }
    }
    if let Some(value) = p.0.get("solo") {
        let row = if value.is_null() {
            None
        } else {
            let name = value.as_str().ok_or_else(|| {
                err(code::INVALID_PARAMS, "solo must be a placement or volume layer name, or null")
            })?;
            let id = LayerId::all().find(|id| id.id() == name && id.solo_kind().is_some())
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("invalid solo layer {name:?}")))?;
            Some(id)
        };
        next.set_solo(row);
    }
    if p.has("transparent_geometry") {
        next.transparent_geometry = p.bool("transparent_geometry")?;
    }
    if p.has("xray") {
        next.xray = p.bool("xray")?;
    }
    if p.has("all_labels") {
        next.all_labels = p.bool("all_labels")?;
    }
    if let Some(name) = p.opt_str("areas")? {
        next.area_style = scenario_edit::marker_view::game_markers::Style::of_name(name).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("areas must be in_game or simple, not {name:?}"))
        })?;
    }
    // The outliner's filter, which also picks the placements the view marks.
    if let Some(filter) = p.opt_str("filter")? {
        app.filter = filter.to_owned();
    }
    if let Some(v) = p.get("diff") {
        let want = match v {
            Value::Bool(true) => Some("default"),
            Value::Bool(false) | Value::Null => None,
            Value::String(s) if !s.is_empty() => Some(s.as_str()),
            _ => {
                return Err(err(
                    code::INVALID_PARAMS,
                    "diff must be true, false, a run id or \"baseline\"",
                ));
            }
        };
        let before = app.playtest.diff_with().map(str::to_owned);
        if let Err(why) = app.playtest.set_diff(want) {
            // Nothing to compare: leave the layers as they were.
            let _ = app.playtest.set_diff(before.as_deref());
            return Err(err(code::REFUSED, why));
        }
    }
    if next != app.layers {
        app.perform(Action::SetLayers(next), false)
            .map_err(super::scenario::refused)?;
    }
    let rows: Vec<Value> = LayerId::all()
        .map(|id| {
            let mut row = json!({
                "name": id.id(),
                "label": id.label(),
                "group": id.group(),
                "on": app.layers.visible(id),
                "marked": app.layers.marked(id),
                "count": app.layer_count(id),
                "color": crate::theme::layer_color(id),
            });
            // A playtest layer whose measure had too few events says so.
            if let LayerId::Playtest(layer) = id {
                row["refused"] = json!(crate::viewport::playtest::refused_shown(layer, &app.playtest));
            }
            row
        })
        .collect();
    let diff = app.playtest.diff().map(|c| json!({"a": c.a, "b": c.b, "game_type": c.game_type}));
    Ok(json!({
        "layers": rows, "solo": app.layers.solo().map(LayerId::id), "function": app.layers.function,
        "transparent_geometry": app.layers.transparent_geometry, "xray": app.layers.xray,
        "all_labels": app.layers.all_labels, "areas": app.layers.area_style.name(), "filter": app.filter, "diff": diff,
    }))
}

pub fn snapshot(gpu: &Gpu, app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    // While somebody plays, the World is the game's picture
    // (docs/apps/studio/level-view.md, "Who draws"): one from the World's own
    // camera is the game's frame the pane shows, at the game's size. Any
    // other is drawn offscreen (`source: studio`).
    let own_camera = p.has("camera") || p.opt_str("projection")?.is_some_and(|s| s != "perspective");
    if !own_camera
        && !app.pairing.level_view.has_world()
        && app.world_shown().source == crate::app::world::Source::Game
        && app.pairing.picture.as_ref().is_some_and(|pic| pic.frame().is_some())
    {
        let mut params = serde_json::Map::new();
        if let Some(out) = p.opt_str("out")? {
            params.insert("out".into(), json!(out));
        } else {
            let out = studio_proto::output_dir().join("view").join(format!("{}.png", app.loaded_map().unwrap_or("map")));
            params.insert("out".into(), json!(out.display().to_string()));
        }
        let params = Value::Object(params);
        let mut reply = super::game::snapshot(app, &P(&params))?;
        reply["source"] = json!("game");
        reply["camera"] = camera_json(app.session.camera());
        return Ok(reply);
    }
    let size = size_param(p, [960, 540])?;
    let mut cam = *app.session.camera();
    cam.ortho = None;
    if let Some(c) = p.get("camera").map(P) {
        apply_camera(&mut cam, &c)?;
        if c.bool("clear")? {
            cam = cam.clear_eye(&Occluders::new(app.session.world().0));
        }
    }
    let projection = p.opt_str("projection")?.unwrap_or("perspective");
    let ortho = match projection {
        "perspective" => {
            for k in ["axis", "span", "clip", "scale_bar"] {
                if p.has(k) {
                    return Err(err(code::INVALID_PARAMS, format!("{k}: only with projection ortho")));
                }
            }
            None
        }
        "ortho" => Some(ortho_camera(&mut cam, p)?),
        other => {
            return Err(err(
                code::INVALID_PARAMS,
                format!("projection: perspective or ortho, not {other:?}"),
            ));
        }
    };
    // Pixels across the picture's width, and the bar drawn at that scale.
    let bar = match ortho {
        Some(o) => {
            let len = bar_length(p, o.span)?;
            let per_px = o.span / size[0] as f32;
            if len.is_some_and(|l| l / per_px > size[0] as f32 - 32.0) {
                return Err(err(code::INVALID_PARAMS, "scale_bar: the bar does not fit the picture"));
            }
            len.map(|l| (l, per_px))
        }
        None => None,
    };
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir()
            .join("view")
            .join(format!("{}.png", app.loaded_map().unwrap_or("map"))),
    };
    super::docs::outside_git(&out)?;
    // A measuring picture is the level alone: no labels, no players.
    let (width, height, picture) = draw_framed(gpu, app, &cam, size, &out, ortho.is_none(), bar)?;
    let _ = m::VIEW_SNAPSHOT;
    let bytes = std::fs::read(&out).map_err(|e| err(code::FAILED, format!("{}: {e}", out.display())))?;
    let mut reply = json!({
        "path": out.display().to_string(),
        "width": width,
        "height": height,
        "camera": camera_json(&cam),
        "renderer": RENDERER,
        "sha256": super::shader::sha256_hex(&bytes),
        "picture": picture_json(picture.as_ref()),
        "source": "studio",
    });
    if let Some(o) = ortho {
        reply["projection"] = json!("ortho");
        reply["units_per_pixel"] = json!(o.span / width as f32);
        if let Some((len, per_px)) = bar {
            reply["scale_bar"] = json!({"length": len, "pixels": len / per_px});
        }
    }
    // The World lays the ground being shaped over the map; this draws the
    // map alone.
    if app.terrain.sheet().is_some() && !app.terrain.as_built() {
        reply["ground"] = json!("as the level was last built: shell.capture has the changes since");
    }
    Ok(reply)
}

/// The Forge window's **Preview**: `view.snapshot` of the World camera, as
/// a PNG of at most [`live_proto::map_variants::MAX_PREVIEW`] bytes (the
/// picture is drawn smaller until it fits). The renderer is made on the
/// first and kept for the next. Returns where the picture is.
pub(crate) fn preview_picture(app: &mut App) -> Result<PathBuf, String> {
    with_renderer(app, fitted_preview)
}

/// Runs `draw` with the renderer the pictures a page asks for are drawn
/// with: made on the first and kept for the next. The App holds it, not the
/// thread: a device cannot be let go of once its thread's store is gone.
fn with_renderer<T>(app: &mut App, draw: impl FnOnce(&Gpu, &mut App) -> Result<T, String>) -> Result<T, String> {
    let gpu = match app.page_gpu.take() {
        Some(g) => g,
        None => Gpu::new().map_err(|e| format!("No renderer here: {e:#}"))?,
    };
    let done = draw(&gpu, app);
    app.page_gpu = Some(gpu);
    done
}

/// The open level alone from the World's camera at `size`, as RGBA with
/// its width and height: none of Studio's marks, layers or labels
/// (`app::map_picture`).
pub(crate) fn still(app: &mut App, size: [u32; 2]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut cam = *app.session.camera();
    cam.ortho = None;
    with_renderer(app, |gpu, app| {
        let (w, h, rgba, _) = draw_pixels(gpu, app, &cam, size, Shown::Level, None).map_err(|e| e.message)?;
        Ok((w, h, rgba))
    })
}

fn fitted_preview(gpu: &Gpu, app: &mut App) -> Result<PathBuf, String> {
    use live_proto::map_variants::MAX_PREVIEW;
    let out = studio_proto::output_dir()
        .join("forge-preview")
        .join(format!("{}.png", app.loaded_map().unwrap_or("map")));
    let mut result = Err("The view's picture is over the preview's size".to_owned());
    for size in [[960, 540], [640, 360], [480, 270], [320, 180]] {
        let params = json!({"size": size, "out": out.display().to_string()});
        if let Err(e) = snapshot(gpu, app, &P(&params)) {
            result = Err(e.message);
            break;
        }
        match std::fs::metadata(&out) {
            Ok(m) if m.len() as usize <= MAX_PREVIEW => {
                result = Ok(out.clone());
                break;
            }
            Ok(_) => {}
            Err(e) => {
                result = Err(format!("{}: {e}", out.display()));
                break;
            }
        }
    }
    result
}

/// `size` of `p` (`[w, h]` of 1..8192), else `default`.
pub(super) fn size_param(p: &P, default: [u32; 2]) -> Result<[u32; 2], agent_proto::RpcError> {
    let Some(v) = p.get("size") else {
        return Ok(default);
    };
    let a: Option<Vec<u32>> = v.as_array().map(|a| {
        a.iter()
            .filter_map(|x| x.as_u64().and_then(|n| u32::try_from(n).ok()))
            .collect()
    });
    match a.as_deref() {
        Some(&[w, h]) if (1..=8192).contains(&w) && (1..=8192).contains(&h) => Ok([w, h]),
        _ => Err(err(
            code::INVALID_PARAMS,
            format!("size: [w, h] of 1..8192, not {v}"),
        )),
    }
}

/// Draws the open map from `cam` at `size` offscreen into `out` (a PNG,
/// its folder made): its width and height. `marks` draws what a snapshot
/// shows over the level too (gameplay labels, the live game's players); a
/// card (`card.render`) is the level alone.
pub(super) fn draw(
    gpu: &Gpu,
    app: &mut App,
    cam: &Camera,
    size: [u32; 2],
    out: &std::path::Path,
    marks: bool,
) -> Result<(u32, u32), agent_proto::RpcError> {
    draw_with(gpu, app, cam, size, out, marks, None)
}

/// [`draw`] with a scale bar in the bottom left corner: its length in
/// world units and the world units a pixel spans.
pub(super) fn draw_with(
    gpu: &Gpu,
    app: &mut App,
    cam: &Camera,
    size: [u32; 2],
    out: &std::path::Path,
    marks: bool,
    bar: Option<(f32, f32)>,
) -> Result<(u32, u32), agent_proto::RpcError> {
    draw_framed(gpu, app, cam, size, out, marks, bar).map(|(w, h, _)| (w, h))
}

/// What a snapshot's level frame drew (`picture` in `view.snapshot`):
/// `game` when the level came from the game's renderer (the viewport's
/// own path, `viewport::level::LevelView`), its stages in order, the
/// Lighting look it drew, whether the worlds drew the game's world
/// programs and the named gaps.
fn picture_json(drawn: Option<&crate::viewport::level::Drawn>) -> Value {
    match drawn {
        None => json!({ "game": false }),
        Some(d) => json!({
            "game": true,
            "stages": d.names,
            "game_world": d.game_world,
            "look": d.look.id(),
            "gaps": d.gaps,
            "graph_stages": d.stages,
            "draws": d.draws,
            "passes": d.passes,
            "ms": d.ms,
        }),
    }
}

/// [`draw_with`], with what the level frame drew: the level through the
/// game's renderer as the viewport draws it (`viewport::level::LevelView`,
/// the same stages, look and Lighting), the overlays over it.
fn draw_framed(
    gpu: &Gpu,
    app: &mut App,
    cam: &Camera,
    size: [u32; 2],
    out: &std::path::Path,
    marks: bool,
    bar: Option<(f32, f32)>,
) -> Result<(u32, u32, Option<crate::viewport::level::Drawn>), agent_proto::RpcError> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    let shown = if marks { Shown::Marks } else { Shown::Layers };
    let (w, h, rgba, picture) = draw_pixels(gpu, app, cam, size, shown, bar)?;
    crate::headless::write_png(out, &rgba, w, h).map_err(|e| err(code::FAILED, format!("{e:#}")))?;
    Ok((w, h, picture))
}

/// What a picture drawn offscreen shows over the level.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// Nothing.
    Level,
    /// The edit view's layers.
    Layers,
    /// And the labels and the live game's players.
    Marks,
}

type Pixels = (u32, u32, Vec<u8>, Option<crate::viewport::level::Drawn>);

/// [`draw_framed`]'s picture before it is written: its width, height and
/// RGBA.
fn draw_pixels(
    gpu: &Gpu,
    app: &mut App,
    cam: &Camera,
    size: [u32; 2],
    shown: Shown,
    bar: Option<(f32, f32)>,
) -> Result<Pixels, agent_proto::RpcError> {
    let cam = *cam;
    let live = crate::viewport::mirror::Scene::shown(app);
    let session = &app.session;
    let mut vp = Viewport::new(&gpu.device);
    vp.set_layers(&app.layers);
    match session.scene() {
        Some(scene) => vp.set_scene(&gpu.device, &gpu.queue, scene),
        None => vp.set_world(&gpu.device, &[]),
    }
    let native = session.native_world().map_or(&[][..], |n| n.as_slice());
    vp.set_lighting(app.lighting);
    vp.set_native(&gpu.device, &gpu.queue, native);
    vp.set_overlays(shown != Shown::Level);
    crate::viewport::follow_paint(&mut vp, &gpu.queue, &app.desk());
    let models = session.native_models().cloned().unwrap_or_default();
    vp.set_native_models(&gpu.device, &gpu.queue, models);
    let mut placements = crate::viewport::placements::Placements::default();
    placements.sync(&mut vp, &gpu.device, &gpu.queue, &app.desk(), Some(&*app), &live.linked, &cam, size, None, true);
    crate::viewport::upload_overlays(&mut vp, &gpu.device, &app.desk(), &halo1_overlay(app));
    vp.set_live_instances(&gpu.device, &gpu.queue, session.source(), &live.instances);
    // The level as the viewport draws it: the game's frame, then the edit
    // view's overlays over it; a map with no native world draws no level.
    let mut level = crate::viewport::level::LevelView::default();
    let drawn = if crate::viewport::level::LevelView::applies(&vp) {
        let inputs = crate::app::environment::level_inputs(app, timeline::host_clock::Instant::now());
        // The sky and the objects load off the UI thread and their
        // pipelines are visible a frame after they compile: a fresh view
        // draws again (a bounded number of times) until they have.
        for _ in 0..crate::viewport::level::WARM_FRAMES {
            level.draw(&gpu.ctx, &app.session, &vp, &app.layers, &inputs, &cam, size, app.session.collision());
            if !level.warming {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        level.draw(&gpu.ctx, &app.session, &vp, &app.layers, &inputs, &cam, size, app.session.collision()).map(|b| {
            let base = scenario_edit::render::HostedBase { colour: &b.colour, depth: &b.depth, size: [b.size.0, b.size.1] };
            vp.render_over(&gpu.device, &gpu.queue, &cam, size, Some(&base));
        })
    } else {
        None
    };
    if drawn.is_none() {
        vp.render(&gpu.device, &gpu.queue, &cam, size);
    }
    let picture = level.drawn.clone();
    app.record_placements(&placements, &vp);
    let texture = vp
        .color_texture()
        .ok_or_else(|| err(code::FAILED, "the viewport drew nothing"))?;
    let mut rgba = crate::headless::read_texture(&gpu.device, &gpu.queue, texture)
        .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
    if shown == Shown::Marks {
        crate::viewport::mirror::snapshot_labels(&mut rgba, size, &cam, &placements.labels);
        live.snapshot(&mut rgba, size, &cam);
    }
    if let Some((len, per_px)) = bar {
        draw_bar(&mut rgba, texture.width(), texture.height(), (len / per_px).round() as u32);
    }
    Ok((texture.width(), texture.height(), rgba, picture))
}

/// The Halo 1 source of an open converted map: its triangles and markers.
fn halo1_overlay(app: &App) -> Vec<scenario_edit::render::Vertex> {
    use scenario_edit::render;
    let Some(source) = app.compare().and_then(|c| c.view.as_ref().ok()) else {
        return Vec::new();
    };
    let color = crate::theme::layer_color(LayerId::Halo1);
    let mut tris = render::overlay_vertices(&crate::app::library_tris(source), color);
    tris.extend(render::glyph_vertices_styled(&crate::app::library_markers(source), &[], |_| false, |_| (color, None)));
    tris
}

/// A scale bar `length` pixels long, 6 high, white with a black edge, 16
/// pixels in from the bottom left of a `width` by `height` RGBA picture.
fn draw_bar(rgba: &mut [u8], width: u32, height: u32, length: u32) {
    let (x0, y1) = (16u32, height.saturating_sub(16));
    let y0 = y1.saturating_sub(6);
    for y in y0.saturating_sub(1)..(y1 + 1).min(height) {
        for x in x0.saturating_sub(1)..(x0 + length + 1).min(width) {
            let inside = (y0..y1).contains(&y) && (x0..x0 + length).contains(&x);
            let v = if inside { 255 } else { 0 };
            let i = ((y * width + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
}

/// `view.lighting`: the World's Lighting look (`mode`, an id of
/// [`Lighting`]), set when given. Every look is the game renderer's and
/// applies to whichever picture the World shows (Studio's own frame or the
/// game's, `play::shading`); `debug_modes` lists the renderer's debug views
/// (`flat`, `lightmap`, `lightmap_density`, `collision`). `lit` sets every
/// 3D view of Studio lit or not in place of a look (`app::lit`).
pub fn lighting(app: &mut App, p: &P) -> Reply {
    let _ = m::VIEW_LIGHTING;
    if p.has("view") {
        return Err(err(code::INVALID_PARAMS, "view: the World has one view; set mode"));
    }
    let mode = match p.opt_str("mode")? {
        Some(id) => Some(Lighting::from_id(id).ok_or_else(|| {
            let ids: Vec<_> = Lighting::ALL.iter().map(|l| l.id()).collect();
            err(code::INVALID_PARAMS, format!("mode: one of {}, not {id}", ids.join(", ")))
        })?),
        None => None,
    };
    let set = match (mode, p.has("lit")) {
        (Some(_), true) => return Err(err(code::INVALID_PARAMS, "lit: set mode or lit, not both")),
        (Some(mode), false) => Some(Action::SetLighting(mode)),
        (None, true) => Some(App::light_action(p.bool("lit")?)),
        (None, false) => None,
    };
    if let Some(set) = set {
        app.perform(set, false).map_err(super::scenario::refused)?;
    }
    Ok(json!({
        "lit": app.lit(),
        "mode": app.lighting.id(),
        "modes": Lighting::ALL.map(Lighting::id),
        "debug_modes": Lighting::ALL.into_iter().filter(|l| l.is_debug()).map(Lighting::id).collect::<Vec<_>>(),
    }))
}

/// `view.object_light`: the light the pictures of an object are in
/// (`app::object_lights`) and their brightness. Null restores the backdrop's
/// default light or Auto brightness.
pub fn object_light(app: &mut App, p: &P) -> Reply {
    let _ = m::VIEW_OBJECT_LIGHT;
    let brightness = preview_brightness(p)?;
    app.follow_object_lights();
    if p.0.get("name").is_some() {
        app.pick_object_light(p.opt_str("name")?).map_err(|why| err(code::INVALID_PARAMS, why))?;
    }
    if let Some(brightness) = brightness {
        app.preview_light.brightness = brightness;
    }
    Ok(json!({
        "light": app.object_light().name,
        "brightness": app.preview_light.brightness.json(),
        "brightness_used": app.lit().then(|| app.preview_light.brightness.resolve(app.preview_auto_brightness)),
        "lights": app.object_light_choices().iter().map(ObjectLight::json).collect::<Vec<_>>(),
        "waiting": app.object_lights_wait(),
    }))
}

pub(super) fn preview_brightness(p: &P<'_>) -> Result<Option<Brightness>, agent_proto::RpcError> {
    p.0.get("brightness").map(|value| {
        if value.is_null() || value.as_str().is_some_and(|s| s.eq_ignore_ascii_case("auto")) {
            return Ok(Brightness::Auto);
        }
        let value = value.as_f64().ok_or_else(|| err(code::INVALID_PARAMS, "brightness must be auto or a percentage"))?;
        checked_brightness(value as f32).map(Brightness::Manual).map_err(|why| err(code::INVALID_PARAMS, why))
    }).transpose()
}

/// `view.object_time`: the clock of what moves by itself in the pictures of
/// an object (`app::object_clock`), read, stood somewhere, run or stopped.
pub fn object_time(app: &mut App, p: &P) -> Reply {
    let _ = m::VIEW_OBJECT_TIME;
    let seconds = p.0.get("seconds").map(|v| v.as_f64().filter(|s| *s >= 0.0).ok_or("seconds: a number, 0 or more"));
    let running = p.0.get("running").map(|v| v.as_bool().ok_or("running: true or false"));
    let refused = |why: &str| err(code::INVALID_PARAMS, why);
    let (seconds, running) = (seconds.transpose().map_err(refused)?, running.transpose().map_err(refused)?);
    let clock = &mut app.object_clock;
    if let Some(seconds) = seconds {
        clock.stand_at(seconds);
    }
    if let Some(running) = running {
        clock.run(running);
    }
    Ok(json!({"seconds": clock.now(), "running": clock.runs()}))
}

/// `view.pick`: what a plain left click at `uv` (0..1 over the viewport's
/// picture, x right, y down) would pick (docs/apps/studio/light-lens.md,
/// "Sky, clouds and sun in the viewport"), in the order the viewport
/// tests it: the sun's or the moon's handle
/// (`app::sky_pick`, as `viewport::daylight` draws them), a live object, a
/// placement, a trigger volume, a navigation pick or a collision surface
/// (`viewport::pick_action`), a shown surface with nothing on it, else
/// open sky: the clouds from 12 degrees up while the map has a cloud
/// layer, the sky below. `select: true` does what the click does: a sky,
/// clouds, sun or moon pick goes to the inspector's Sky panels
/// (`EnvState::picked`), anything else is selected as a click selects it.
/// `size` is the picture's in points (default the window's last aspect at
/// 540 high): the handles' reach is in points.
pub fn pick(app: &mut App, p: &P) -> Reply {
    use crate::app::sky_pick::{self, Light};
    super::scenario::open(app)?;
    let _ = m::VIEW_PICK;
    let uv: Option<Vec<f32>> = p.get("uv").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect());
    let uv = match uv.as_deref() {
        Some(&[u, v]) if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) => [u, v],
        _ => return Err(err(code::INVALID_PARAMS, "uv: [u, v], each 0 to 1 over the viewport's picture")),
    };
    let size = match p.get("size") {
        Some(_) => size_param(p, [960, 540])?.map(|n| n as f32),
        None => {
            let aspect = app.frame.picture_aspect.unwrap_or(16.0 / 9.0);
            [540.0 * aspect, 540.0]
        }
    };
    let select = p.bool("select")?;
    // Alt-click, or a click again on the same spot: the thing that many behind.
    let cycle = p.get("cycle").and_then(Value::as_u64).unwrap_or(0) as usize;
    let aspect = size[0] / size[1].max(1.0);
    // The map's saved time of day, read once a map, places the sun.
    let _ = crate::app::environment::ensure(app);
    let camera = *app.session.camera();
    let ray = camera.ray(uv[0], uv[1], aspect);
    let lit = crate::viewport::daylight::shown(&app.desk(), size);

    // The handles take the click first, unless the map's script moves the sun.
    let lights = sky_pick::lights(app, timeline::host_clock::Instant::now());
    let light = lights.filter(|l| !l.scripted && lit).and_then(|l| {
        let h = sky_pick::handles(&camera, aspect, &l, 1.0);
        sky_pick::light_at(&h, uv, size)
    });

    let empty = std::collections::BTreeSet::new();
    let mut out = json!({});
    let kind = if let Some(light) = light {
        match light {
            Light::Sun => "sun",
            Light::Moon => "moon",
        }
    } else if let Some(hit) = crate::play::select::viewport_pick(app, &ray) {
        out["live"] = hit.json();
        "live"
    } else {
        match Some(crate::viewport::pick_action_at(&app.session, &ray, &app.layers, &empty, None, cycle)) {
            Some(StageAction::Select(Some((block, index)))) => {
                out["block"] = json!(super::params::block_name(block));
                out["index"] = json!(index);
                "placement"
            }
            Some(StageAction::SelectVolume(Some(index))) => {
                out["index"] = json!(index);
                "volume"
            }
            Some(StageAction::SelectNav(Some(pick))) => {
                out["nav"] = json!(pick.kind());
                out["index"] = json!(pick.index());
                "nav"
            }
            Some(StageAction::SelectSurface(Some(index))) => {
                out["index"] = json!(index);
                "surface"
            }
            Some(StageAction::SelectStructure(Some(id))) => {
                out["id"] = json!(id);
                "structure"
            }
            _ => match app.session.surface_hit_visible(&ray, &app.layers) {
                Some(point) => {
                    out["point"] = json!(point);
                    "none"
                }
                None => sky_pick::open_sky_pick(ray.dir, sky_pick::has_clouds(app)).name(),
            },
        }
    };

    if select {
        match kind {
            "sun" | "moon" => app.pairing.environment.picked = Some(crate::app::environment::SkyPick::Sun),
            "sky" | "clouds" => {
                app.dispatch(Action::Select(None));
                app.pairing.environment.picked = Some(sky_pick::open_sky_pick(ray.dir, sky_pick::has_clouds(app)));
            }
            "none" => {
                app.dispatch(Action::Select(None));
                app.pairing.environment.picked = None;
            }
            _ => {
                let mut actions = Vec::new();
                crate::viewport::pick_click(&app.desk(), Some(&*app), &ray, false, cycle, &empty, None, &mut actions);
                app.pairing.environment.picked = None;
                for a in actions {
                    app.stage_dispatch(a);
                }
            }
        }
    }
    out["kind"] = json!(kind);
    out["uv"] = json!(uv);
    out["size"] = json!(size);
    out["ray"] = json!({"origin": ray.origin, "dir": ray.dir});
    out["elevation"] = json!(sky_pick::elevation(ray.dir));
    out["clouds_above"] = json!(sky_pick::CLOUDS_ABOVE);
    out["has_clouds"] = json!(sky_pick::has_clouds(app));
    out["sun"] = json!(lights.map(|l| crate::app::environment::angles_of(l.sun)));
    out["selected"] = json!(select);
    out["picked"] = json!(app.pairing.environment.picked.map(|p| p.name()));
    Ok(out)
}

/// `view.stats`: what the viewport draws for the open map
/// ([`scene_stats`]); `{"scene": false}` while it shows the grey world.
/// `native` is the level on the native renderer ([`native_stats`]);
/// `hill_look` whether the hills' retail strip has its shader
/// (`App::hill_look_stats`).
pub fn stats(app: &mut App, _p: &P) -> Reply {
    super::scenario::open(app)?;
    let _ = m::VIEW_STATS;
    let mut out = match app.session.scene() {
        Some(scene) => scene_stats(scene),
        None => json!({ "scene": false }),
    };
    out["gameplay_overlay"] = app.gameplay_frame_stats().unwrap_or(Value::Null);
    out["hill_look"] = app.hill_look_stats();
    out["native"] = native_stats(app);
    out["halo1"] = super::h1_shaders::stats(app);
    out["render_view"] = render_view_stats(app, std::time::Instant::now());
    out["world"] = world_stats(app);
    out["picture"] = app.frame.world.drawn.map_or(Value::Null, |d| d.json());
    Ok(out)
}

/// `view.stats`' `world`: what the World draws (`game` or `draft`) and
/// why it is not the game, and how the own game last exited with the
/// restarts after it (`play::exit`).
pub fn world_stats(app: &App) -> Value {
    let shown = app.world_shown();
    json!({
        "source": shown.source.name(),
        "why": shown.why,
        "exited": app.pairing.exited.as_ref().map(|e| e.json(app.pairing.restarts)),
        "restarts": app.pairing.restarts,
    })
}

/// `view.stats`' `render_view`: where the World's picture of the
/// game comes from (`surface`: the game's shared GPU surfaces drawn with no
/// copy; `ring`: the shared-memory ring, one CPU copy a frame), the frames
/// Studio took a second over the last second, and why the surfaces are not
/// used when it fell back (docs/apps/studio/game-view.md, "Frames"). `null`
/// with no game picture. Reading it takes the newest frame, as
/// `game.status` does.
pub fn render_view_stats(app: &mut App, now: std::time::Instant) -> Value {
    let Some(picture) = app.pairing.picture.as_mut() else {
        return Value::Null;
    };
    picture.poll(now);
    let s = picture.stats(now);
    json!({
        "source": s.transport.map(|t| t.name()),
        "state": s.state.name(),
        "fps": s.fps,
        "game_fps": s.game_fps,
        "read_fps": s.fps,
        "frame_camera": picture.frame().and_then(|f| f.camera.map(|c| json!({
            "frame": f.number, "eye": c.position, "forward": c.forward, "up": c.up,
            "vertical_fov_rad": c.fov, "near": c.near, "far": c.far,
        }))),
        "frames": s.frames,
        "dropped": s.dropped,
        "dropped_per_s": s.dropped_per_s,
        "measuring": s.measuring,
        "input_to_photon_ms": s.input_to_photon_ms,
        "at_rest": picture.at_rest(now),
        "hitches": s.hitches,
        "hitch_max_ms": s.hitch_max_ms,
        "gap_ms": s.gap_ms,
        "size": s.size,
        "fell_back": s.fell_back,
    })
}

/// The open map's level on the native renderer: the Lighting mode, each
/// BSP's draws, batches, materials, lightmap pages, draws left out for a
/// missing picture, lit draws drawn with a white page for a page that did
/// not decode (`pageless`), sections that did not decode, every part the
/// GPU sets leave out or the draw skips by `layer N: material M: cause`
/// (`parts_refused`, `NativeLoad::parts_refused`), and why any BSP did
/// not load.
pub fn native_stats(app: &App) -> Value {
    let session = &app.session;
    // A map open reads no native art: reading the stats does not either.
    // `loaded` false says nothing has drawn the level here yet.
    if !session.native_loaded() {
        return json!({
            "loaded": false,
            "lighting": app.lighting.id(),
            "gaps": [],
            "bsps": [],
            "errors": [],
            "objects": null,
        });
    }
    let bsps: Vec<Value> = session
        .native_world()
        .map(|n| n.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|l| {
            let s = l.stats();
            json!({
                "bsp": l.bsp.0,
                "draws": s.draws,
                "batches": s.batches,
                "materials": s.materials,
                "lightmap_pages": s.lightmap_pages,
                "untextured": s.untextured,
                "pageless": s.pageless,
                "failed_sections": s.failed_sections,
                "parts_refused": l.parts_refused(),
                "gap": l.render_gap(),
                "lightmap_error": l.lightmap_error,
                "bake": bake_stats(l),
                "layers": layer_stats(l),
            })
        })
        .collect();
    let errors: Vec<Value> = session
        .native_errors()
        .iter()
        .map(|(index, why)| json!({ "index": index, "error": why }))
        .collect();
    // The placed objects: how many tags have a model, how many
    // placements draw one, and each tag left to the scene and why.
    let objects = session.native_models().map(|models| {
        let placed = session
            .markers()
            .iter()
            .filter(|m| m.object.is_some_and(|o| models.of(o).is_some()))
            .count();
        let refused: Vec<Value> = models
            .errors
            .iter()
            .map(|(tag, why)| json!({ "tag": tag.0, "error": why }))
            .collect();
        json!({ "models": models.len(), "placed": placed, "errors": refused })
    });
    // The gaps: what the game's renderer draws nothing of in this look,
    // with nothing standing in (`viewport::level::gaps`), in the Draft and in the game's picture.
    let bsp_gaps = session
        .native_world()
        .map(|n| n.as_slice())
        .unwrap_or_default()
        .iter()
        .filter_map(|l| l.render_gap());
    // With the last level frame's own (`part: reason`): the sky model's,
    // the objects'.
    let mut gaps = crate::viewport::level::gaps(app.lighting, bsp_gaps);
    gaps.extend(app.level_gaps.iter().filter(|g| !g.starts_with("world: ")).cloned());
    let gaps: Vec<Value> = gaps.into_iter().map(|g| json!(g)).collect();
    json!({
        "loaded": true,
        "lighting": app.lighting.id(),
        "gaps": gaps,
        "bsps": bsps,
        "errors": errors,
        "objects": objects,
    })
}

/// Our bake of a BSP as the Game mode binds it (`NativeLoad::take_bake`,
/// the game's `level_light::relight::level_bake`): where it came from
/// (`bundle`, `stale`, `retail`) and why, the bundle's state hash and
/// Null when no bake was looked for.
fn bake_stats(load: &scenario_edit::native_view::NativeLoad) -> Value {
    let Some((source, why)) = load.bake_note() else { return Value::Null };
    let bake = load.bake();
    json!({
        "source": source,
        "why": why,
        "state": bake.map(|b| b.bundle.manifest.state_hash.to_string()),
    })
}

/// One BSP's world layers 1, 3, 5, 7, 8, 15 and 20 (`NativeLayers`): the
/// world materials that did not resolve, by cause, and for each layer
/// the materials whose passes compiled, those drawn and their parts,
/// every other material's cause with how many, and (layer 3) the parts
/// left to the base look by cause. They draw in the Game lighting mode
/// only. Null when the BSP's layers were not read.
fn layer_stats(load: &scenario_edit::native_view::NativeLoad) -> Value {
    let Some(read) = load.layers() else { return Value::Null };
    let by_layer: Vec<Value> = read
        .plans()
        .iter()
        .map(|(layer, plan)| {
            json!({
                "layer": layer,
                "compiled": plan.compiled,
                "drawn": plan.drawn.len(),
                "parts": plan.parts.len(),
                "refused": plan.refused,
                "parts_refused": plan.parts_refused,
            })
        })
        .collect();
    json!({ "unresolved": read.unresolved(), "by_layer": by_layer })
}

/// A scene's render stats: the counts, each BSP's lighting, the world's
/// triangles by blend and how many solid ones a lightmap lights, every
/// material with its template, blend and picture, and the sky's sun and
/// fog.
pub fn scene_stats(scene: &Scene) -> Value {
    let st = &scene.stats;
    let mut by_blend = serde_json::Map::new();
    for b in Blend::ALL {
        let n: usize = scene
            .world
            .batches
            .iter()
            .filter(|x| x.blend == b)
            .map(|x| x.indices.len() / 3)
            .sum();
        by_blend.insert(b.name().into(), json!(n));
    }
    let (lit, all) = scene
        .world
        .batches
        .iter()
        .filter(|b| !b.blend.see_through())
        .fold((0usize, 0usize), |(l, a), b| {
            let n = b.indices.len() / 3;
            (l + if b.lightmap.is_some() { n } else { 0 }, a + n)
        });
    let a = &scene.atmosphere;
    let bsps: Vec<Value> = scene
        .lighting
        .iter()
        .map(|l| {
            let detail = match &l.lighting {
                BspLighting::ChecksumMismatch { group, bsp } => {
                    Some(format!("group checksum {group:#010x}, BSP {bsp:#010x}"))
                }
                BspLighting::Unreadable(e) => Some(e.clone()),
                _ => None,
            };
            json!({
                "bsp": l.bsp,
                "lighting": l.lighting.name(),
                "detail": detail,
            })
        })
        .collect();
    let materials: Vec<Value> = scene
        .materials
        .iter()
        .map(|m| {
            json!({
                "shader": m.shader,
                "template": m.template,
                "blend": m.blend.name(),
                "blend_from_passes": m.blend_from_passes,
                "emissive": m.emissive,
                "base": m.base,
                "details": m.details,
                "mask": m.mask,
            })
        })
        .collect();
    let sun = a.sun.map(|s| {
        json!({
            "direction": s.direction,
            "color": s.color,
            "power": s.power,
        })
    });
    let fog = a.fog.map(|f| {
        json!({
            "color": f.color,
            "density": f.density,
            "start": f.start,
            "opaque": f.opaque,
        })
    });
    json!({
        "scene": true,
        "shaders": st.shaders,
        "textured": st.textured,
        "bitmaps_failed": st.bitmaps_failed,
        "lightmap_pages": st.lightmap_pages,
        "objects": st.objects,
        "modelled": st.modelled,
        "bsps": bsps,
        "triangles": by_blend,
        "solid_triangles": all,
        "lightmapped_triangles": lit,
        "materials": materials,
        "sky": scene.sky.as_ref().map(|s| s.name.clone()),
        "sky_gap": scene.sky_gap,
        "atmosphere": {
            "sky": a.sky,
            "sun": sun,
            "fog": fog,
            "fallback_rgb": a.fallback_rgb,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::geometry::WorldPart;
    use scenario_edit::scene::{Atmosphere, BspLightingInfo, Fog, MaterialInfo, Sun};

    fn tri() -> WorldPart {
        WorldPart {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0; 2]; 3],
            lightmap_uvs: vec![[0.5; 2]; 3],
            tris: vec![[0, 1, 2]],
            ..WorldPart::default()
        }
    }

    /// Structure counts the BSP's triangles, read at open with no scene
    /// built (the native art loads only when something draws the level).
    #[test]
    fn view_layers_counts_structure_even_when_hidden() {
        let mut app = App::new();
        app.session.open_reference(scenario_edit::Reference {
            world: vec![scenario_edit::geometry::Tri { p: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], n: [0.0, 0.0, 1.0] }],
            ..Default::default()
        });
        app.layers.set(LayerId::Structure, false);
        assert_eq!(app.layer_count(LayerId::Structure), 1);
    }

    /// The stats say how each BSP is lit, count the world's triangles by
    /// blend and the solid ones a lightmap lights, list the materials and
    /// carry the sky's sun and fog.
    #[test]
    fn scene_stats_report_lighting_blends_materials_and_fog() {
        let mut scene = Scene::default();
        scene.world.push(Some(0), Some(1), Blend::Opaque, &tri());
        scene.world.push(Some(0), None, Blend::Opaque, &tri());
        scene.world.push(Some(0), None, Blend::Additive, &tri());
        scene.stats.lightmap_pages = 1;
        scene.lighting.push(BspLightingInfo {
            bsp: r"scenarios\ui\mainmenu\mainmenu".into(),
            lighting: BspLighting::EmptyGroup,
        });
        scene.materials.push(MaterialInfo {
            shader: "light_long_volume".into(),
            template: r"shaders\shader_templates\transparent\one_add_illum_detail".into(),
            blend: Blend::Additive,
            blend_from_passes: true,
            emissive: false,
            base: Some("light_volume".into()),
            details: 0,
            mask: Some("light_volume_mask".into()),
        });
        scene.atmosphere = Atmosphere {
            sky: Some("main_menu".into()),
            sun: Some(Sun {
                direction: [0.0, 0.0, 1.0],
                color: [1.0, 0.5, 0.25],
                power: 1.5,
            }),
            fog: Some(Fog {
                color: [0.5, 0.5, 0.75],
                density: 0.5,
                start: 10.0,
                opaque: 300.0,
            }),
            sky_fog: [None; 2],
            sky_tint: None,
            fallback_rgb: Some([0.25, 0.5, 0.75]),
        };
        let v = scene_stats(&scene);
        assert_eq!(v["scene"], true);
        assert_eq!(v["lightmap_pages"], 1);
        assert_eq!(v["bsps"][0]["lighting"], "empty lightmap group");
        assert_eq!(v["triangles"]["opaque"], 2);
        assert_eq!(v["triangles"]["additive"], 1);
        assert_eq!(v["triangles"]["translucent"], 0);
        assert_eq!(v["solid_triangles"], 2);
        assert_eq!(v["lightmapped_triangles"], 1);
        assert_eq!(v["materials"][0]["blend"], "additive");
        assert_eq!(v["materials"][0]["blend_from_passes"], true);
        assert_eq!(v["materials"][0]["mask"], "light_volume_mask");
        assert_eq!(v["atmosphere"]["fog"]["density"], 0.5);
        assert_eq!(v["atmosphere"]["sun"]["power"], 1.5);
        assert_eq!(v["atmosphere"]["sky"], "main_menu");
        assert_eq!(v["sky"], Value::Null);
        assert_eq!(v["sky_gap"], Value::Null);
        let gap = Scene {
            sky_gap: Some("sky_day: names no render model".into()),
            ..Scene::default()
        };
        assert_eq!(scene_stats(&gap)["sky_gap"], "sky_day: names no render model");
    }
}
