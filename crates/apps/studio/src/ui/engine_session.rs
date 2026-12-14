//! Engine > Session (docs/apps/studio/frame-world.md, "Engine pages"): the
//! paired game's own state, never the open scenario's. Its level (map,
//! mode, phase, tick, a load in flight), its process (id, window, uptime,
//! memory, frame rate), the game code it runs and its players, read about
//! once a second while the page is shown (`play::engine::live`).
use std::time::Instant;

use dear_imgui_rs::Ui;

use super::engine_page::{self, or_dash};
use crate::app::App;
use crate::play::engine::live::{Which, bytes, span};
use crate::theme;

/// The Session page.
pub fn draw(ui: &Ui, app: &mut App) {
    let now = Instant::now();
    app.pairing.engine_live.want(Which::Session);
    if !engine_page::frame(ui, app, Which::Session, now) {
        return;
    }
    let Some(s) = app.pairing.engine_live.session.as_ref() else { return };
    theme::group_header(ui, "Level");
    let phase = match (s.phase.as_deref(), s.paused) {
        (Some(p), Some(true)) => format!("{p}, paused"),
        (p, _) => or_dash(p),
    };
    let mut level = vec![
        ("Map", or_dash(s.map.as_deref())),
        ("Mode", or_dash(s.mode.as_deref())),
        ("Phase", phase),
        ("Tick", or_dash(s.tick)),
        // 30 ticks a second.
        ("On this map", s.map_ticks.map_or_else(|| "-".to_owned(), |t| span(t * 1000 / 30))),
    ];
    if let Some((stage, fraction)) = &s.load {
        level.push(("Loading", format!("{stage}, {:.0} %", fraction * 100.0)));
    }
    level.push(("Loads ended", or_dash(s.loads)));
    engine_page::rows(ui, "##engine-session-level", &level);

    theme::group_header(ui, "Process");
    let process = [
        ("Process id", or_dash(s.pid)),
        ("Window", s.windowed.map_or_else(|| "-".to_owned(), |w| (if w { "yes" } else { "headless" }).to_owned())),
        ("Uptime", s.uptime_ms.map_or_else(|| "-".to_owned(), span)),
        ("Memory", s.footprint.map_or_else(|| "-".to_owned(), bytes)),
        ("Frame rate", s.fps.map_or_else(|| "-".to_owned(), |f| format!("{f:.1} fps"))),
        ("Frames presented", or_dash(s.present)),
        ("Protocol", or_dash(s.protocol)),
    ];
    engine_page::rows(ui, "##engine-session-process", &process);

    theme::group_header(ui, "Game code");
    let code = [
        ("Tier", or_dash(s.tier.as_deref())),
        ("Build", or_dash(s.build.as_deref())),
        ("Full-speed build", s.background.clone().unwrap_or_else(|| "none running".to_owned())),
    ];
    engine_page::rows(ui, "##engine-session-code", &code);

    theme::group_header(ui, "Players");
    match &s.players {
        None => ui.text_disabled("Read once the load ends"),
        Some(p) if p.is_empty() => ui.text_disabled("No players"),
        Some(p) => {
            for name in p {
                ui.text(name);
            }
        }
    }
}
