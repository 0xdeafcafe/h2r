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
        if view.catching_up(world) && (settle || !view.sketch_ready(world)) {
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

/// The size a capture is drawn at when none is asked for: the normal size
/// of the quality gate (docs/apps/studio/ui-quality-gate.md).
pub const NORMAL: [f32; 2] = [1440.0, 900.0];

fn size(p: &P) -> Result<[f32; 2], RpcError> {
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

pub(super) fn call(
    app: &mut App,
    window: bool,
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
    let settle = p.bool("settle")?;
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
    let frames = p.opt_u64("frames")?.unwrap_or(8).clamp(2, 60) as usize;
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
    let none = |why: String| err(code::NO_GPU, format!("no renderer here: {why}"));
    let made = gpu.get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}")));
    let ctx = made.as_ref().map(|gpu| gpu.ctx.clone()).map_err(|why| none(why.clone()))?;
    let mut h = Headless::on(ctx, size, scale).map_err(|e| none(format!("{e:#}")))?;
    // The capture never starts a game of its own. With the serve loop's
    // game link lent it draws that one (pill and status match the real
    // link); with none, it draws a link that is off.
    if let Some(l) = lent.as_deref_mut() {
        std::mem::swap(&mut h.studio.play.play, l);
    }
    let drawn = (|| -> Result<(), RpcError> {
        if let Some(density) = components {
            return h.components(density, frames, &out).map_err(|e| err(code::FAILED, format!("{e:#}")));
        }
        // Restore focus before opening either popup. A capture creates a
        // new ImGui context, even when the level itself is already warm.
        let picker = app.areas.rendered.open_menu.take();
        if app.pairing.level_view.enabled {
            wait_for_level(&mut h, app, settle).map_err(|e| err(code::FAILED, format!("{e:#}")))?;
        }
        if menu.is_some() || picker == Some(true) {
            // Initial focus goes to the restored document. Opening a popup
            // before that focus transfer closes it on the very first frame.
            for _ in 0..3 {
                h.frame(app, 1.0 / 60.0).map_err(|e| err(code::FAILED, format!("{e:#}")))?;
            }
            h.studio.want_menu = menu;
            app.areas.rendered.open_menu = picker;
        }
        h.screenshot(app, frames, &out)
            .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
        Ok(())
    })();
    if let Some(l) = lent {
        std::mem::swap(&mut h.studio.play.play, l);
    }
    drawn?;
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
    Ok(json!({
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
    }))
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
