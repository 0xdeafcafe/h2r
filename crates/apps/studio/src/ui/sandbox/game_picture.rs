//! One capture shared by the Sandbox HUD's Game and Difference views.
use std::sync::Arc;

use serde_json::json;
use studio_proto::method::{GAME_PREVIEW, GAME_RESULT};

use crate::App;
use crate::api::Api;
use crate::app::map_pack::Picture;
use crate::app::pieces::Show;

use super::{Mode, editing};

#[derive(Default)]
pub(super) struct GamePicture {
    job: Option<u64>,
    pair: Option<(u64, String)>,
    pub(super) capture: Option<Result<Arc<Picture>, String>>,
    pub(super) difference: Option<Difference>,
}

pub(super) struct Difference {
    pub draft: Arc<Picture>,
    pub game: Arc<Picture>,
    pub picture: Result<Arc<Picture>, String>,
}

pub(crate) fn off(app: &App) -> Option<&'static str> {
    let Some(status) = app.pairing.published.as_ref().filter(|s| s["state"] == "connected") else {
        return Some("Pair with a game to see its HUD");
    };
    if status["phase"] != "gameplay" {
        return Some("Wait until the paired game is playing a level");
    }
    if status["session_paused"] == true {
        return Some("Resume the paired game to take a picture");
    }
    if status["matches"] != "same" {
        return Some("Open the same level in Studio and the paired game");
    }
    None
}

pub(crate) fn pick(app: &mut App, show: Show, retake: bool) {
    let desk = &mut app.sandbox_design;
    if !show.of_game() || !desk.picture_view.of_game() || retake {
        desk.game_picture.capture = None;
        desk.game_picture.difference = None;
    }
    desk.picture_view = show;
}

pub(crate) fn service(app: &mut App, api: &mut Api) {
    let active = editing(app) && matches!(app.sandbox_design.mode, Mode::Design | Mode::Weapons)
        && app.sandbox_design.picture_view.of_game();
    let pair = app.pairing.published.as_ref().and_then(|status| {
        if status["state"] != "connected" { return None }
        Some((status["session"]["instance"].as_u64()?, status["map"].as_str()?.to_owned()))
    });
    let slot = &mut app.sandbox_design.game_picture;
    if let Some(id) = slot.job {
        let captured = api.call(app, GAME_RESULT, json!({"id": id})).map_err(|why| why.message);
        if matches!(&captured, Ok(reply) if matches!(reply["state"].as_str(), Some("sending" | "running"))) {
            crate::perf::keep_drawing("the Sandbox game HUD");
            return;
        }
        let slot = &mut app.sandbox_design.game_picture;
        slot.job = None;
        if active && slot.pair == pair {
            slot.capture = Some(captured.and_then(|reply| {
                let why = || reply["why"].as_str().unwrap_or("The game took no HUD picture").to_owned();
                let path = reply["capture"]["path"].as_str().filter(|_| reply["state"] == "done").ok_or_else(why)?;
                crate::app::pieces::read_picture(path).map(Arc::new)
            }));
        }
    }
    let slot = &mut app.sandbox_design.game_picture;
    if slot.pair != pair || !active {
        *slot = GamePicture { pair, ..GamePicture::default() };
    }
    if !active || slot.capture.is_some() {
        return;
    }
    if let Some(why) = off(app) {
        app.sandbox_design.game_picture.capture = Some(Err(why.into()));
        return;
    }
    let started = api.call(app, GAME_PREVIEW, json!({"what": "hud", "ticks": 0, "edits": "skip"}))
        .map_err(|why| why.message)
        .and_then(|reply| reply["id"].as_u64().ok_or("The game did not start a HUD capture".into()));
    let slot = &mut app.sandbox_design.game_picture;
    match started {
        Ok(id) => slot.job = Some(id),
        Err(why) => slot.capture = Some(Err(why)),
    }
    crate::perf::keep_drawing("the Sandbox game HUD");
}

pub(crate) fn export(app: &App, path: &std::path::Path) -> Result<(), String> {
    let desk = &app.sandbox_design;
    let captured = desk.game_picture.capture.as_ref().ok_or("Wait for the game to take its picture")?
        .as_ref().map_err(Clone::clone)?;
    let picture = if desk.picture_view == Show::Difference {
        desk.game_picture.difference.as_ref().ok_or("Wait for the Difference view to draw")?
            .picture.as_ref().map_err(Clone::clone)?
    } else {
        captured
    };
    let bytes = bitmap_edit::encode_png(picture.width, picture.height, &picture.rgba)
        .map_err(|why| why.to_string())?;
    std::fs::write(path, bytes).map_err(|why| why.to_string())
}

impl Difference {
    pub(super) fn new(draft: &Arc<Picture>, game: &Arc<Picture>) -> Self {
        use crate::api::{bench_compare, stage_checks};

        let pixels = |frame: &Picture| stage_checks::Picture {
            w: frame.width,
            h: frame.height,
            rgba: frame.rgba.clone(),
        };
        let picture = bench_compare::compare(&pixels(draft), &pixels(game), &[], bench_compare::NOISE)
            .map(|(_, diff)| Arc::new(Picture { width: diff.w, height: diff.h, rgba: diff.rgba }));
        Self { draft: draft.clone(), game: game.clone(), picture }
    }
}

pub(crate) fn state(app: &App) -> &'static str {
    let desk = &app.sandbox_design;
    let shown = match desk.picture_view {
        Show::Now | Show::Before => return "local",
        Show::Game => desk.game_picture.capture.as_ref(),
        Show::Difference => match &desk.game_picture.capture {
            Some(Ok(_)) => desk.game_picture.difference.as_ref().map(|r| &r.picture),
            other => other.as_ref(),
        },
    };
    match shown {
        None => "waiting",
        Some(Ok(_)) => "ready",
        Some(Err(_)) => "failed",
    }
}
