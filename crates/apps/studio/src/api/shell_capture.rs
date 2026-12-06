//! `shell.capture`: the shell as it draws for the open state, at a size and
//! scale (docs/apps/studio/ui-quality-gate.md). It renders real frames of
//! the same [`Studio`](crate::ui::Studio) over the same [`App`] offscreen
//! ([`Headless`]), writes the picture and answers every window it drew and
//! what the geometry checks ([`layout_check`]) found wrong: overlaps, cut
//! widgets, actions out of reach. The UI quality gate runs the same calls
//! over its fixtures.
//!
//! Refused in the window: a second Dear ImGui context cannot run beside the
//! window's own, so the call is for `h2-editor --serve`, where no window
//! owns one.

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::code;

use super::{P, Reply, err};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::{App, layout_check};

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

pub(super) fn call(
    app: &mut App,
    window: bool,
    mut lent: Option<&mut crate::play::Play>,
    p: &P,
) -> Reply {
    if window {
        return Err(err(
            code::REFUSED,
            "shell.capture draws a second Dear ImGui context, which the window's own forbids: run h2-editor --serve",
        ));
    }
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
            super::tool_name(app.tool),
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
    let mut h = Headless::new(size, scale)
        .map_err(|e| err(code::NO_GPU, format!("no renderer here: {e:#}")))?;
    // The capture never starts a game of its own. With the serve loop's
    // game link lent it draws that one (pill and status match the real
    // link); with none, it draws a link that is off.
    h.studio.play.auto_start = false;
    if let Some(l) = lent.as_deref_mut() {
        std::mem::swap(&mut h.studio.play.play, l);
    }
    let drawn = (|| -> Result<(), RpcError> {
        // The Rush chat runs `rush open` in a PTY: real time passes between
        // frames so its view has painted before the last one.
        let chat_wait = p.opt_u64("rush_chat")?.map(|ms| ms.clamp(100, 20_000));
        if let Some(ms) = chat_wait {
            h.studio.open_rush_chat();
            let start = std::time::Instant::now();
            while start.elapsed().as_millis() < u128::from(ms) {
                h.capture(app, 1).map_err(|e| err(code::FAILED, format!("{e:#}")))?;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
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
    Ok(json!({
        "path": out.display().to_string(),
        "size": size,
        "scale": scale,
        "scope": app.scope().id(),
        "tool": super::tool_name(app.tool),
        "windows": windows,
        "widgets": h.scene.items.len(),
        "findings": findings.iter().map(layout_check::Finding::json).collect::<Vec<_>>(),
    }))
}
