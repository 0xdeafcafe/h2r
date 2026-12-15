//! `hud.damage`: a local user's damage feedback, checkable without eyes
//! (docs/extensions/agent/agent-api-host.md, "Damage feedback: `hud.damage`").
//!
//! `{user?}` (0 to 3, default 0) answers, at a game boundary:
//!
//! - `flash`: the screen flash the frame draws now
//!   (`engine::sim_objects::damage_flash::showing`), or null, with the
//!   cover a lighten flash puts on screen (`damage_flash::lighten`);
//! - `feedback`: the last call of Halo 2's damage feedback for the user
//!   (`damage_flash::last`): the scale in, the path (`long`, `short`,
//!   `own`, `gated`, `no response`) and the flash it wrote, or null;
//! - `fade_drawn`: the fade words the last view's frame drew from
//!   (`damage_flash::fade_drawn`), with their cover, or null;
//! - `hits`: the user's hits of the last few seconds, newest first, each
//!   with what the HUD's glow takes from it
//!   (`render_bridge::native_hud::damage_glow::lit`), as the HUD's last draw
//!   took them (its camera and window; `read_at`), or as they stand when the
//!   HUD drew no glow;
//! - `glows`: the slots that draw took (at most four);
//! - `drawn`: what the HUD draw did on its last frame
//!   (`damage_glow::drawn`), or null before one.
//!
//! A slot's `rect` is in the view's guest pixels and `rect_1280x720` the same
//! part of a 1280 by 720 output the view is stretched over, so a reading
//! compares with a capture.

use agent_proto::{RpcError, code, method};
use engine::sim_objects::damage_flash;
use guest_layout::memory::GuestMemory;
use render_bridge::native_hud::damage_glow::{self, Lit, Source};
use hud_kit_core::damage_glow::{Flash, Glow};
use serde_json::{Value, json};

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, why)
}

/// The user the params name.
pub fn user_of(params: &Value) -> Result<u32, RpcError> {
    match params {
        Value::Null => Ok(0),
        Value::Object(o) => {
            if let Some(k) = o.keys().find(|k| k.as_str() != "user") {
                return Err(invalid(format!("hud.damage takes user, not {k:?}")));
            }
            match o.get("user") {
                None => Ok(0),
                Some(v) => v.as_u64().filter(|&u| u < 4).map(|u| u as u32).ok_or_else(|| invalid("user: wants 0 to 3")),
            }
        }
        _ => Err(invalid("hud.damage wants {user?}")),
    }
}

fn flash_json(f: &Flash) -> Value {
    json!({
        "duration": f.duration, "fade": f.fade, "size": f.size, "inner": f.inner, "outer": f.outer,
        "colour_argb": f.colour,
    })
}

/// A slot in a view `view` (left, top, right, bottom, guest pixels) and on a
/// 1280 by 720 output the view is stretched over.
pub fn glow_json(g: &Glow, view: [f32; 4]) -> Value {
    let side = if g.centre[0].abs() < 1e-4 && g.centre[1].abs() < 1e-4 {
        "centre"
    } else if g.centre[1].abs() >= 0.5 - 1e-4 {
        if g.centre[1] < 0.0 { "top" } else { "bottom" }
    } else if g.centre[0] < 0.0 {
        "left"
    } else {
        "right"
    };
    json!({
        "side": side,
        "centre": g.centre, "radius": g.radius,
        "alpha": g.peak, "wash_alpha": g.wash, "rgb": g.rgb,
        "rect": damage_glow::rect(g, view),
        "rect_1280x720": damage_glow::rect_on(g, view, [0.0, 0.0, 1280.0, 720.0]),
    })
}

fn hit_json(l: &Lit, view: [f32; 4]) -> Value {
    let (source, flash) = match l.flash {
        Some((Source::Effect, f)) => (json!("effect"), flash_json(&f)),
        Some((Source::Default(name), f)) => (json!(format!("default: {name}")), flash_json(&f)),
        None => (json!("none: the effect has no directional flash and no HUD default claims the marker"), Value::Null),
    };
    json!({
        "tick": l.hit.tick,
        "age": l.age,
        "effect": format!("{:#010x}", l.hit.effect.raw()),
        "shielded": l.hit.shielded,
        "from_world": l.hit.from,
        "direction": l.view,
        "source": source,
        "flash": flash,
        "strength": l.strength,
        "glow": l.glow.map(|g| glow_json(&g, view)),
    })
}


/// What a lighten flash of `colour` at `intensity` puts on screen; `null`
/// for another mode, whose blend is not a cover.
fn cover_json(mode: u32, colour: [f32; 4], intensity: f32) -> Value {
    if mode != 1 {
        return Value::Null;
    }
    let (cover, added) = damage_flash::lighten(colour, intensity);
    json!({ "cover_alpha": cover, "added_rgb": added })
}

fn feedback_json(f: &damage_flash::Feedback) -> Value {
    json!({
        "tick": f.tick,
        "effect": format!("{:#010x}", f.effect),
        "scale": f.scale,
        "scale_shape": f.scale_shape,
        "shielded": f.shielded,
        "on_foot": f.on_foot,
        "response": f.response,
        "response_duration": f.response_duration,
        "preset": f.path.name(),
        "written": f.written,
        "flash": f.flash.map(|r| json!({
            "type": r.kind, "priority": r.priority, "duration": r.duration, "fade": r.fade,
            "intensity": r.intensity, "peak": r.intensity * f.scale_shape, "colour_argb": r.colour,
            "peak_cover": cover_json(u32::from(r.kind), r.colour, r.intensity * f.scale_shape),
        })),
    })
}
/// The read for local user `user`.
pub fn read(m: &dyn GuestMemory, user: u32) -> Value {
    let view = scene_extract::hud::screen(m)
        .map(|s| {
            let [top, left, bottom, right] = s.window.map(f32::from);
            [left, top, right, bottom]
        })
        .filter(|[l, t, r, b]| r > l && b > t)
        .unwrap_or([0.0, 0.0, 640.0, 480.0]);
    let aspect = (view[2] - view[0]) / (view[3] - view[1]);
    // The hits and slots as the HUD draw took them, with its camera and its
    // window; the camera record between frames is not the view's. With no
    // draw yet (no marker, another HUD), the hits as they stand.
    let last = damage_glow::drawn(user).filter(|d| d.marked);
    let (lit, glows, glow_view, read_at) = match &last {
        Some(d) => (d.lit.clone(), d.glows.clone(), d.window, json!({ "from": "hud draw", "tick": d.tick })),
        None => {
            let lit = damage_glow::lit(m, user, aspect);
            let glows: Vec<Glow> = lit.iter().filter_map(|l| l.glow).take(4).collect();
            (lit, glows, view, json!({ "from": "now", "tick": damage_flash::now(m).ok() }))
        }
    };
    let glows: Vec<Value> = glows.iter().map(|g| glow_json(g, glow_view)).collect();
    let flash = damage_flash::showing(m, user).ok().flatten().map(|s| {
        json!({
            "type": s.kind, "priority": s.priority, "fade": s.fade,
            "colour_argb": s.colour, "peak": s.peak, "intensity": s.intensity,
            "ticks_left": s.ticks_left, "duration_ticks": s.duration_ticks, "seconds_left": s.seconds_left,
            "drawn": cover_json(m.u16(damage_flash::MODES + 2 * u32::from(s.kind)).map_or(0, u32::from), s.colour, s.intensity),
        })
    });
    let drawn = damage_glow::drawn(user).map(|d| {
        json!({
            "tick": d.tick, "marked": d.marked, "window": d.window, "cells": d.cells, "placed": d.placed,
            "glows": d.glows.iter().map(|g| glow_json(g, d.window)).collect::<Vec<_>>(),
        })
    });
    json!({
        "user": user,
        "shielded": damage_flash::shielded(m, user).ok().flatten(),
        "view": view,
        "flash": flash,
        "feedback": damage_flash::last(user).map(|f| feedback_json(&f)),
        "fade_drawn": damage_flash::fade_drawn(m).ok().flatten().map(|(mode, fraction, colour)| json!({
            "mode": mode, "fraction": fraction, "colour_argb": colour, "drawn": cover_json(mode, colour, fraction),
        })),
        "read_at": read_at,
        "hits": lit.iter().map(|l| hit_json(l, glow_view)).collect::<Vec<_>>(),
        "glows": glows,
        "drawn": drawn,
    })
}

/// Registers `hud.damage` on `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_game_method(method::HUD_DAMAGE, agent::Access::Read, |params, ctx| {
        let user = user_of(&params)?;
        ctx.with_guest(|m| Ok(read(&*m, user)))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Halo 2's red at its long peak covers 60% of the scene and adds 0.6
    /// red; a darken flash has no cover.
    #[test]
    fn a_lighten_flash_reads_as_its_cover_and_what_it_adds() {
        let v = cover_json(1, [1.0, 1.0, 0.0, 0.0], 0.6);
        assert!((v["cover_alpha"].as_f64().unwrap() - 0.6).abs() < 1e-6, "{v}");
        assert!((v["added_rgb"][0].as_f64().unwrap() - 0.6).abs() < 1e-6, "{v}");
        assert_eq!(v["added_rgb"][1], 0.0);
        let white = cover_json(1, [0.0, 1.0, 1.0, 1.0], 0.5);
        assert_eq!(white["cover_alpha"], 0.0, "alpha 0 adds and covers nothing");
        assert_eq!(cover_json(2, [1.0; 4], 1.0), Value::Null);
    }

    #[test]
    fn the_user_is_0_to_3_and_nothing_else_is_taken() {
        assert_eq!(user_of(&Value::Null).unwrap(), 0);
        assert_eq!(user_of(&json!({"user": 2})).unwrap(), 2);
        for p in [json!({"user": 4}), json!({"user": "x"}), json!({"who": 1}), json!(3)] {
            assert_eq!(user_of(&p).unwrap_err().code, code::INVALID_PARAMS, "{p}");
        }
    }

    #[test]
    fn a_slot_names_its_edge_and_its_square_at_1280_by_720() {
        let g = Glow { centre: [16.0 / 9.0 / 2.0, 0.0], radius: 0.35, peak: 0.2, wash: 0.025, rgb: [0.9, 0.0, 0.0] };
        let v = glow_json(&g, [0.0, 0.0, 1280.0, 720.0]);
        assert_eq!(v["side"], "right");
        let r: Vec<f64> = v["rect_1280x720"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        assert!((r[0] - 1028.0).abs() < 1e-3 && (r[3] - 612.0).abs() < 1e-3, "{r:?}");
        let below = Glow { centre: [0.0, 0.5], ..g };
        assert_eq!(glow_json(&below, [0.0, 0.0, 640.0, 480.0])["side"], "bottom");
    }
}
