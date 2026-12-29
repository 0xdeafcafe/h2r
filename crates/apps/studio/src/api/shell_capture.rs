//! `shell.capture`: the shell as it draws for the open state, at a size and
//! scale (docs/apps/studio/ui-quality-gate.md). It renders real frames of
//! the same [`Studio`](crate::ui::Studio) over the same [`App`] offscreen
//! ([`Headless`]), writes the picture and answers every window it drew and
//! what the geometry checks ([`layout_check`]) found wrong: overlaps, cut
//! widgets, actions out of reach. The UI quality gate runs the same calls
//! over its fixtures.
//!
//! In the window a second Dear ImGui context cannot run beside the window's
//! own, so the call asks the window instead ([`ask_window`]): its next
//! frame draws the window's own UI, at the window's size, into a texture
//! that is written as the PNG, covered or not. The call is parked until
//! that frame is in ([`Api::settle_waits`](super::Api::settle_waits),
//! [`window_answer`]). `size`, `scale` and `frames` are for
//! `h2studio --serve`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::code;

use super::view::Gpu;
use super::{P, Reply, err};
use crate::app::panel_state::Kind;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::{App, layout_check};

/// How long a capture waits for the renderer's first picture of the level,
/// and after that for the whole level to settle.
const PREVIEW: Duration = Duration::from_secs(5);
const FIRST_PICTURE: Duration = Duration::from_secs(20);
const WHOLE_LEVEL: Duration = Duration::from_secs(10);
/// The picture is asked for this often, and has settled when nothing more
/// came for [`STILL`].
const LOOK_EVERY: Duration = Duration::from_millis(50);
const STILL: Duration = Duration::from_millis(250);

/// Draws until the first current picture or, on request, a settled one at the
/// World's size, where the World has a place for it
/// (docs/apps/studio/level-view.md, "Who reads the picture"). The capture is
/// of what there is once its wait is over.
fn wait_for_level(h: &mut Headless, app: &mut App, settle: bool) -> anyhow::Result<()> {
    let world = app.session.world_rev();
    let started = Instant::now();
    let (mut shown, mut still) = (None, None);
    loop {
        let now = Instant::now();
        h.frame(app, 1.0 / 60.0)?;
        // The pane's size and camera go to the process from here.
        h.studio.play.play.drive_level_view(app, now);
        let view = &app.pairing.level_view;
        if !view.placed_since(now) {
            return Ok(());
        }
        if view.shows(world) {
            shown.get_or_insert(now);
        }
        // A cold open can spend seconds loading art behind a perfectly
        // usable sketch. A warm view still gets time to apply a camera move.
        if !settle && now.saturating_duration_since(started) >= PREVIEW {
            return Ok(());
        }
        // An edit on its way to the picture is waited for as well: its copy
        // of the map, and a picture that is being recoloured.
        let behind = view.copying_edits() || app.colours.pictures.behind();
        if behind || view.catching_up(world) && (settle || !view.sketch_ready(world)) {
            still = None;
        } else {
            still.get_or_insert(now);
        }
        let over = match shown {
            Some(at) => now.saturating_duration_since(at) >= WHOLE_LEVEL,
            None => now.saturating_duration_since(started) >= FIRST_PICTURE,
        };
        if over || still.is_some_and(|at| now.saturating_duration_since(at) >= STILL) {
            return Ok(());
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Two quiet frames give the widgets one frame to pick up completed
/// background work before the frame that is written.
#[derive(Default)]
struct QuietFrames(usize);

impl QuietFrames {
    fn ready(&mut self, pending: &[String], warmed: bool) -> bool {
        self.0 = if pending.is_empty() { self.0.saturating_add(1) } else { 0 };
        warmed && self.0 >= 2
    }
}

#[derive(Default)]
struct Readiness {
    pending: Vec<String>,
    errors: Vec<String>,
}

fn readiness(h: &Headless, app: &App, frame_start: Instant, picker: bool) -> Readiness {
    let mut state = Readiness::default();
    let active = |reason: &&str| !super::tour_state::expected_activity(reason);
    state.pending.extend(h.studio.settling.filter(active).map(str::to_owned));
    state.pending.extend(crate::probe::pose::pending_scroll());
    // The renderer is driven after the shell lays out the pane. A reply
    // taken there can ask the next frame to lay out textures from it.
    state.pending.extend(crate::perf::take_drawing().settling.filter(active).map(str::to_owned));
    for shown in &h.studio.states {
        let target = match shown.kind {
            Kind::Loading => &mut state.pending,
            Kind::Error => &mut state.errors,
            _ => continue,
        };
        target.push(format!("{}: {}", shown.window, shown.text));
    }
    let view = &app.pairing.level_view;
    let bsp = &app.areas.rendered;
    let world = app.session.world_rev();
    if view.enabled && (view.placed_since(frame_start) || picker) {
        if let Some(why) = view.failure() {
            state.errors.push(format!("World: {why}"));
        } else {
            if !view.ready_for_capture(world) {
                state.pending.push("World picture".into());
            }
            if picker && bsp.cached().is_some_and(|list| {
                list.iter().any(|b| bsp.picture_state(b.index) != "ready")
            }) {
                state.pending.push("BSP picker pictures".into());
            }
        }
        if let Some((_, why)) = &bsp.failed {
            state.errors.push(format!("BSP: {why}"));
        }
        if bsp.switch.is_some() || bsp.awaiting_frame.is_some() {
            state.pending.push("BSP switch".into());
        }
    }
    if picker && !bsp.pictures.open {
        state.pending.push("BSP picker has yet to open".into());
    }
    state.pending.sort();
    state.pending.dedup();
    state.errors.sort();
    state.errors.dedup();
    state
}

/// Whether `frame`, the first being 1, is the last there is time for. A page
/// lays out its panes by what it read the frame before, so a first frame that
/// took all the time is not the picture.
fn out_of_time(frame: usize, elapsed: Duration, timeout: Duration) -> bool {
    frame > 1 && elapsed >= timeout
}

/// Draw the very frame that certifies readiness, including the requested
/// theme and layout. If blocked past the deadline keep the blocked picture.
pub(super) fn draw_until_ready(
    h: &mut Headless,
    app: &mut App,
    started: Instant,
    timeout: Duration,
    frames: usize,
    picker: bool,
) -> anyhow::Result<Value> {
    let mut quiet = QuietFrames::default();
    for frame in 1.. {
        let frame_start = Instant::now();
        h.frame(app, 1.0 / 60.0)?;
        h.studio.play.play.drive_level_view(app, Instant::now());
        let mut state = readiness(h, app, frame_start, picker);
        let settled = quiet.ready(&state.pending, frame >= frames);
        let elapsed = started.elapsed();
        if settled || out_of_time(frame, elapsed, timeout) {
            if !settled && state.pending.is_empty() {
                state.pending.push("Waiting for quiet frames".into());
            }
            return Ok(json!({
                "settled": settled,
                "settle_ms": elapsed.as_millis() as u64,
                "pending": state.pending,
                "errors": state.errors,
            }));
        }
        // Let the workers and the renderer make progress without spending
        // the wait drawing the same screen as fast as the GPU can.
        std::thread::sleep(Duration::from_millis(16).saturating_sub(frame_start.elapsed()));
    }
    unreachable!()
}

/// The size a capture is drawn at when none is asked for: the normal size
/// of the quality gate (docs/apps/studio/ui-quality-gate.md).
pub const NORMAL: [f32; 2] = [1440.0, 900.0];

pub(super) fn size(p: &P) -> Result<[f32; 2], RpcError> {
    let Some(v) = p.get("size") else {
        return Ok(NORMAL);
    };
    match v
        .as_array()
        .map(|a| a.iter().map(Value::as_u64).collect::<Vec<_>>())
        .as_deref()
    {
        Some(&[Some(w), Some(h)]) if (320..=4096).contains(&w) && (240..=4096).contains(&h) => {
            Ok([w as f32, h as f32])
        }
        _ => Err(err(
            code::INVALID_PARAMS,
            format!("size: [w, h] of 320..4096 by 240..4096, not {v}"),
        )),
    }
}

fn preference(p: &P) -> Result<Option<crate::theme::Theme>, RpcError> {
    p.opt_str("theme")?.map(|key| crate::theme::Theme::parse(key)
        .ok_or_else(|| err(code::INVALID_PARAMS, "theme must be dark, light or system"))).transpose()
}

pub(super) fn theme(p: &P) -> Reply {
    if let Some(theme) = preference(p)? {
        crate::theme::choose(theme).map_err(|why| err(code::FAILED, why))?;
    }
    let choice = crate::theme::choice();
    Ok(json!({"theme":choice.key(), "effective":if choice.light() { "light" } else { "dark" }}))
}

/// A shell with no window, on the device the level is drawn on already: its
/// picture is a texture of that one, and another would have it read and
/// drawn afresh.
pub(super) fn offscreen(app: &App, gpu: &mut Option<Result<Gpu, String>>, size: [f32; 2], scale: f32) -> Result<Headless, RpcError> {
    let none = |why: String| err(code::NO_GPU, format!("no renderer here: {why}"));
    let ctx = match app.pairing.level_view.device() {
        Some(ctx) => ctx.clone(),
        None => {
            let made = gpu.get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}")));
            made.as_ref().map(|gpu| gpu.ctx.clone()).map_err(|why| none(why.clone()))?
        }
    };
    Headless::on(ctx, size, scale).map_err(|e| none(format!("{e:#}")))
}

pub(super) fn call(
    app: &mut App,
    window: bool,
    isolated: bool,
    mut lent: Option<&mut crate::play::Play>,
    gpu: &mut Option<Result<Gpu, String>>,
    p: &P,
) -> Reply {
    let components = match p.opt_str("components")? {
        None => None,
        Some(_) if window => return Err(err(code::REFUSED, "components requires a serve capture")),
        Some(_) if p.has("menu") => return Err(err(code::INVALID_PARAMS, "choose components or menu")),
        Some("compact") => Some(crate::ui::kit::tokens::density::Density::Compact),
        Some("comfortable") => Some(crate::ui::kit::tokens::density::Density::Comfortable),
        Some(_) => return Err(err(code::INVALID_PARAMS, "components must be compact or comfortable")),
    };
    let menu = match p.opt_str("menu")? {
        None => None,
        Some(_) if window => return Err(err(code::REFUSED, "menu requires a serve capture")),
        Some(word) => match crate::ui::native_menu::menu_titled(word) {
            Some(title) => Some(title),
            None => return Err(err(code::INVALID_PARAMS, format!("menu must be one of {}", crate::ui::native_menu::menu_titles().join(", ")))),
        },
    };
    let theme = preference(p)?;
    let settle_timeout = match p.opt_u64("settle_timeout_ms")? {
        Some(_) if window => return Err(err(code::REFUSED, "settle_timeout_ms requires a serve capture")),
        Some(n @ 1..=120_000) => Some(Duration::from_millis(n)),
        Some(_) => return Err(err(code::INVALID_PARAMS, "settle_timeout_ms must be 1 to 120000")),
        None => None,
    };
    let pose = p.get("pose").map(|value| {
        if window || !isolated {
            return Err(err(code::REFUSED, "pose requires h2studio --serve --isolated"));
        }
        let pose: crate::probe::pose::Pose = serde_json::from_value(value.clone())
            .map_err(|why| err(code::INVALID_PARAMS, format!("pose: {why}")))?;
        pose.validate().map_err(|why| err(code::INVALID_PARAMS, why))?;
        Ok(pose)
    }).transpose()?;
    let paint = p.bool("paint")?;
    let settle = p.bool("settle")?;
    if window && paint {
        return Err(err(code::REFUSED, "paint requires a serve capture"));
    }
    if window && settle {
        return Err(err(code::REFUSED, "settle requires a serve capture"));
    }
    if window {
        if theme.is_some() {
            return Err(err(code::REFUSED, "Use shell.theme for a window, or capture in serve mode"));
        }
        return ask_window(app, p);
    }
    let _appearance = crate::theme::photograph(theme.unwrap_or_else(crate::theme::choice));
    let size = size(p)?;
    let scale = p.opt_f32("scale")?.unwrap_or(1.0);
    if ![1.0, 1.5, 2.0].contains(&scale) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("scale: 1, 1.5 or 2, not {scale}"),
        ));
    }
    let frames = p.opt_u64("frames")?.unwrap_or(8)
        .clamp(if pose.is_some() { 8 } else { 2 }, 60) as usize;
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir().join("shell").join(format!(
            "{}_{}x{}@{}x.png",
            match components {
                Some(crate::ui::kit::tokens::density::Density::Compact) => "components-compact",
                Some(crate::ui::kit::tokens::density::Density::Form) => "components-form",
                Some(crate::ui::kit::tokens::density::Density::Comfortable) => "components-comfortable",
                None => super::tool_name(app.tool),
            },
            size[0],
            size[1],
            scale
        )),
    };
    super::docs::outside_git(&out)?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let started = Instant::now();
    let mut h = offscreen(app, gpu, size, scale)?;
    if let Some(pose) = &pose {
        h.studio.prepare_dialog_capture(app, pose).map_err(|why| err(code::REFUSED, why))?;
    }
    // The capture never starts a game of its own. With the serve loop's
    // game link lent it draws that one (pill and status match the real
    // link); with none, it draws a link that is off.
    if let Some(l) = lent.as_deref_mut() {
        std::mem::swap(&mut h.studio.play.play, l);
    }
    let posed = pose.is_some();
    let _picker = pose.as_ref().is_some_and(|pose| pose.wants_colour())
        .then(crate::ui::kit::colour::CapturePicker::start);
    let pose = (posed || paint).then(|| {
        let pose = pose.unwrap_or_default();
        h.studio.title_lights(pose.lights);
        let capture = crate::probe::pose::Capture::start(pose);
        capture.prepare(app);
        capture
    });
    let paint = paint.then(crate::paint_probe::Capture::start);
    let drawn = (|| -> Result<Option<Value>, RpcError> {
        let frame_error = |e| err(code::FAILED, format!("{e:#}"));
        if let Some(density) = components {
            h.components(density, frames, &out).map_err(frame_error)?;
            return Ok(settle_timeout.map(|_| json!({"settled": true, "settle_ms": 0, "pending": [], "errors": []})));
        }
        // Every serve capture creates a fresh ImGui context. Preserve the
        // picker seen on the last frame before warm-up clears its open bit.
        // An explicit area.render {menu:false} still closes it.
        let picker = app.areas.rendered.open_menu.take().or_else(|| {
            (menu.is_none() && app.areas.rendered.pictures.open
                && app.front_page() == crate::app::shell::Page::World)
                .then_some(true)
        });
        if settle_timeout.is_none() && app.pairing.level_view.enabled {
            wait_for_level(&mut h, app, settle).map_err(frame_error)?;
        }
        if menu.is_some() || picker == Some(true) {
            // Initial focus goes to the restored document. Opening a popup
            // before that focus transfer closes it on the very first frame.
            for _ in 0..3 {
                h.frame(app, 1.0 / 60.0).map_err(frame_error)?;
            }
            h.studio.want_menu = menu;
            app.areas.rendered.open_menu = picker;
        }
        if let Some(timeout) = settle_timeout {
            let status = draw_until_ready(&mut h, app, started, timeout, frames, picker == Some(true))
                .map_err(frame_error)?;
            h.save_drawn(&out).map_err(frame_error)?;
            Ok(Some(status))
        } else {
            h.screenshot(app, frames, &out).map_err(frame_error)?;
            Ok(None)
        }
    })();
    if let Some(l) = lent {
        std::mem::swap(&mut h.studio.play.play, l);
    }
    if let Some(pose) = &pose {
        pose.restore_layout(app);
    }
    let readiness = drawn?;
    let paint = paint.map(|paint| {
        h.measure_paint();
        paint.finish()
    });
    let findings = layout_check::check(&h.scene.items, &h.scene.windows, size);
    let windows: Vec<Value> = h
        .scene
        .windows
        .iter()
        .map(|w| json!({"name": w.name, "rect": w.rect, "docked": w.docked, "transient": w.transient}))
        .collect();
    // The panels the last frame drew, each with its rectangle and width,
    // and every labelled widget's rectangle (`items: false` leaves them out).
    let panels: Vec<Value> = super::layout::drawn(app)
        .iter()
        .map(|(panel, r)| json!({"id": panel.id(), "rect": [r.x, r.y, r.w, r.h], "width": r.w}))
        .collect();
    let panes: Vec<Value> = app
        .frame
        .panes
        .seen
        .iter()
        .filter_map(|p| Some(json!({"id": p.id, "place": p.place.id(), "rect": p.rect?})))
        .collect();
    let items: Vec<Value> = if p.has("items") && !p.bool("items")? {
        Vec::new()
    } else {
        h.scene
            .items
            .iter()
            .map(|i| json!({"label": i.label, "window": i.window, "rect": i.rect}))
            .collect()
    };
    let mut reply = json!({
        "path": out.display().to_string(),
        "size": size,
        "scale": scale,
        "scope": app.scope().id(),
        "tool": super::tool_name(app.tool),
        "body": app.frame.body_drawn,
        "windows": windows,
        "panels": panels,
        "panes": panes,
        "items": items,
        "widgets": h.scene.items.len(),
        "findings": findings.iter().map(layout_check::Finding::json).collect::<Vec<_>>(),
    });
    if let Some(pose) = pose {
        let mut state = pose.state(app);
        let mut selection = super::nav::selection_json(app.selection());
        if let Some(pick) = selection.as_object_mut() {
            let kind = if pick.contains_key("block") { "placement" } else { "tag" };
            pick.insert("kind".into(), json!(kind));
        } else if let Some(index) = app.session.selected_volume() {
            selection = json!({"kind": "volume", "index": index});
        }
        state["selection"] = selection;
        reply["state"] = state;
        if posed {
            reply["pose"] = json!({"problems": pose.problems(app)});
        }
    }
    if let Some(paint) = paint {
        reply["paint"] = json!(paint);
    }
    if let Some(Value::Object(readiness)) = readiness {
        reply.as_object_mut().expect("capture reply is an object").extend(readiness);
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_readiness_needs_two_quiet_frames_and_the_minimum_frame_count() {
        let mut quiet = QuietFrames::default();
        assert!(!quiet.ready(&[], false));
        assert!(!quiet.ready(&[], false));
        assert!(!quiet.ready(&["World picture".into()], true));
        assert!(!quiet.ready(&[], true));
        assert!(quiet.ready(&[], true));
    }

    #[test]
    fn tour_pose_is_refused_outside_isolated_serve_before_opening_a_renderer() {
        let mut app = App::new();
        for window in [false, true] {
            let mut api = crate::api::Api::new();
            api.window = window;
            let bad = api.call(&mut app, studio_proto::method::SHELL_CAPTURE,
                json!({"pose": {"lights": true}})).unwrap_err();
            assert_eq!(bad.code, code::REFUSED);
        }
    }

    #[test]
    fn a_first_frame_that_took_all_the_time_is_drawn_again() {
        let (timeout, late) = (Duration::from_secs(6), Duration::from_secs(9));
        assert!(!out_of_time(1, late, timeout));
        assert!(out_of_time(2, late, timeout));
        assert!(!out_of_time(2, Duration::from_secs(1), timeout));
    }

    #[test]
    fn shell_capture_reports_readiness_and_keeps_a_timeout_picture() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(tmp.path().join("data"));
        let mut api = crate::api::Api::new();
        let capture = studio_proto::method::SHELL_CAPTURE;
        let catalogue = tmp.path().join("catalogue.png");
        let got = match api.call(&mut app, capture, json!({
            "out": catalogue, "size": [1000, 700], "scale": 2,
            "components": "compact", "settle_timeout_ms": 1000, "paint": true,
        })) {
            Ok(got) => got,
            Err(error) if error.code == code::NO_GPU => return,
            Err(error) => panic!("{error}"),
        };
        assert!(catalogue.is_file());
        assert_eq!(got["settled"], true);
        assert_eq!(got["settle_ms"], 0);
        assert_eq!(got["pending"], json!([]));
        assert_eq!(got["errors"], json!([]));
        assert_eq!(got["paint"]["size"], json!([1000.0, 700.0]));
        assert!(got["paint"]["text"].as_array().is_some_and(|text| !text.is_empty()));
        assert!(got["paint"]["boxes"].as_array().is_some_and(|boxes| !boxes.is_empty()));

        let timed = tmp.path().join("timeout.png");
        let got = api.call(&mut app, capture, json!({
            "out": timed, "size": [1000, 700], "frames": 60, "settle_timeout_ms": 1,
        })).unwrap();
        assert!(timed.is_file());
        assert_eq!(got["settled"], false);
        assert!(got["settle_ms"].as_u64().unwrap() >= 1);
        assert!(got["pending"].as_array().is_some_and(|p| !p.is_empty()));
        assert!(got["findings"].is_array());
        assert!(got.get("paint").is_none());

        let bad = api.call(&mut app, capture, json!({"settle_timeout_ms": 0})).unwrap_err();
        assert_eq!(bad.code, code::INVALID_PARAMS);
        let bad = api.call(&mut app, capture, json!({"paint": "true"})).unwrap_err();
        assert_eq!(bad.code, code::INVALID_PARAMS);
    }
}

/// `shell.capture` in the window: where the picture goes, then the ask.
fn ask_window(app: &mut App, p: &P) -> Reply {
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir()
            .join("shell")
            .join(format!("window_{}.png", super::tool_name(app.tool))),
    };
    super::docs::outside_git(&out)?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    app.window_capture
        .ask(out.clone())
        .map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({"pending": true, "path": out.display().to_string()}))
}

/// The parked window capture's answer, once its frame is in: `None` while
/// the window has not drawn it.
pub(super) fn window_answer(app: &mut App, path: &str) -> Option<Reply> {
    let done = app.window_capture.poll()?;
    Some(match done {
        Ok(size) => Ok(json!({
            "path": path,
            "size": size,
            "source": "window",
            "scope": app.scope().id(),
            "tool": super::tool_name(app.tool),
        })),
        Err(why) => Err(err(code::FAILED, why)),
    })
}
