//! Pages with a picture of an object, one after another in one Studio: each
//! capture is a window of its own over the one App
//! (docs/apps/studio/level-lights.md, "What the pictures share").

use anyhow::{Result, anyhow, ensure};
use serde_json::json;

use super::tagdata_1::{disc_map, find_tag};
use super::{Headless, ONE_CONTEXT};
use crate::app::{Action, App, Doc};

/// The Warthog's model, a material of it and its moves.
const PAGES: [([u8; 4], &str); 3] = [
    (*b"hlmt", r"objects\vehicles\warthog\warthog"),
    (*b"shad", r"objects\vehicles\warthog\shaders\chassis"),
    (*b"jmad", r"objects\vehicles\warthog\warthog"),
];

/// Opens page `n` and gives how many frames its pictures took while `draw`
/// ran.
fn page(app: &mut App, n: usize, draw: impl FnOnce(&mut App) -> Result<()>) -> Result<u32> {
    let (group, name) = PAGES[n];
    let tag = find_tag(app, group, name).ok_or_else(|| anyhow!("the level has no {name}"))?;
    app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
    let before = app.object_pictures.frames();
    draw(app)?;
    ensure!(app.front_doc() == Some(Doc::Tag(tag)), "{name} is not in front");
    Ok(app.object_pictures.frames() - before)
}

/// The pages draw in one window, and in captures of `shell.capture`, twice
/// round so that each finds the renderer another left at its size; then in a
/// window on another device over the same App.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_model_then_a_material_then_a_clip_draw_whatever_window_was_before() -> Result<()> {
    let iso = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    let (temp, mut app) = disc_map(&iso, "coagulation");
    let window = |app: &mut App| -> Result<()> {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0)?;
        for (n, (_, name)) in PAGES.iter().enumerate() {
            ensure!(page(app, n, |app| h.frames(app, 8))? > 0, "{name} took no picture in the window");
        }
        Ok(())
    };
    window(&mut app)?;
    let mut api = crate::api::Api::new();
    for round in 0..2 {
        for (n, (_, name)) in PAGES.iter().enumerate() {
            let out = temp.0.join(format!("{round}-{n}.png"));
            let ask = json!({ "scale": 2, "items": false, "out": out.display().to_string() });
            let took = page(&mut app, n, |app| api.call(app, "shell.capture", ask).map(drop).map_err(|e| anyhow!("{e}")))?;
            ensure!(took > 0, "{name} took no picture in capture {round}");
            ensure!(out.exists(), "{} was not written", out.display());
        }
    }
    window(&mut app)
}
