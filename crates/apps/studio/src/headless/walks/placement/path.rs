//! A path drawn on the ground of Coagulation: the pieces along it, how they
//! stand, Place, Undo, and the path again after a save.

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use path_array::{Align, Spacing};
use scenario_edit::{BlockKind, layout};
use serde_json::json;

use super::{Floor, MP, Step, Walk, close, hand_level, park, save_level, surface_click, walk};
use crate::app::{App, path_tool::PathDoc, world_tool::WorldTool};

const PANE: &str = "##path-pane";

fn act(w: &mut Walk<'_>, id: &str) -> Result<()> {
    w.reveal(PANE, id)?;
    w.click(&format!("{PANE}>{id}"))
}

/// Types `words` in number `id` of the pane.
fn number(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    act(w, &format!("##{id}-press"))?;
    w.input(Step::Type(words.into()))?;
    w.key(Key::Enter)?;
    w.input(Step::Wait(3))
}

/// Picks line `n` of the list `id` of the pane.
fn choose(w: &mut Walk<'_>, id: &str, n: usize) -> Result<()> {
    act(w, &format!("###{id}"))?;
    w.click(&format!("###menu-{id}-{n}"))?;
    w.input(Step::Wait(3))
}

/// How many of everything the level has.
fn counts(app: &App) -> Result<Vec<(BlockKind, usize)>> {
    let s = app.session.scenario().context("missing level")?;
    Ok(layout::BLOCKS.iter().map(|def| (def.kind, s.block(def.kind).len())).collect())
}

/// What a change of the pane left alone, and what it was to change.
fn field(w: &mut Walk<'_>, id: &str, words: &str, put: impl FnOnce(&mut PathDoc)) -> Result<()> {
    let mut want = w.app.path_tool.doc.clone();
    put(&mut want);
    number(w, id, words)?;
    let now = &w.app.path_tool.doc;
    ensure!(*now == want, "{id} made the path {now:?}, expected {want:?}");
    Ok(())
}

fn take(w: &mut Walk<'_>) -> Result<()> {
    w.click("strip-world>##path")?;
    ensure!(w.app.world_tool() == WorldTool::Path, "click did not take Path");
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn lay_pieces_along_a_path() -> Result<()> {
    walk("place-path", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let before = counts(&w.app)?;
        w.step("pick-piece", |w| {
            floor.look(w)?;
            take(w)?;
            w.click("pane-world-path>###path-empty")?;
            w.click("path-choose-piece>###path-use-piece-ok")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.path_tool.doc.pieces.len() == 1, "the picker chose no piece");
            Ok(())
        });
        w.step("draw", |w| {
            for at in floor.at {
                surface_click(w, at)?;
            }
            let points = &w.app.path_tool.doc.recipe.points;
            ensure!(
                points.len() == 2 && points.iter().zip(floor.at).all(|(p, at)| close(p.position.map(|x| x as f32), at)),
                "two presses drew {points:?}"
            );
            ensure!(counts(&w.app)? == before, "drawing put something in the level");
            park(w)
        });
        w.step("spaces", |w| {
            choose(w, "path-spacing", 1)?;
            field(w, "path-length", "0.5", |doc| doc.recipe.pieces[0].length = 0.5)?;
            field(w, "path-gap", "0.25", |doc| doc.recipe.spacing = Spacing::Gap { gap: 0.25 })?;
            field(w, "path-start", "0.5", |doc| doc.recipe.start_offset = 0.5)?;
            field(w, "path-end", "0.25", |doc| doc.recipe.end_offset = 0.25)?;
            act(w, "###path-fit")?;
            ensure!(w.app.path_tool.doc.recipe.scale_to_fit, "Reach the end stayed off");
            w.words("screen-world", "0.50");
            park(w)
        });
        w.step("stand", |w| {
            let on = usize::from(w.app.path_tool.doc.recipe.align == Align::Follow);
            choose(w, "path-align", on)?;
            let want = if on == 1 { Align::Upright } else { Align::Follow };
            ensure!(w.app.path_tool.doc.recipe.align == want, "Direction stayed as it was");
            field(w, "path-side", "0.25", |doc| doc.recipe.offset[0] = 0.25)?;
            field(w, "path-lift", "0.5", |doc| doc.recipe.offset[1] = 0.5)?;
            field(w, "path-bank", "15", |doc| doc.recipe.bank = 15.)?;
            park(w)
        });
        w.step("point", |w| {
            surface_click(w, floor.at[0])?;
            ensure!(w.app.path_tool.point == Some(0), "a press on the first point did not pick it");
            field(w, "path-tilt", "10", |doc| doc.recipe.points[0].tilt = 10.)?;
            field(w, "path-scale", "1.5", |doc| doc.recipe.points[0].scale = 1.5)?;
            act(w, "###path-point-split")?;
            ensure!(w.app.path_tool.doc.recipe.points.len() == 3, "Add one after added no point");
            act(w, "###path-point-shape-0")?;
            act(w, "###path-point-remove")?;
            ensure!(w.app.path_tool.doc.recipe.points.len() == 2, "Remove point left it there");
            ensure!(counts(&w.app)? == before, "the path was not placed, and the level changed");
            park(w)
        });
        let piece = w.app.path_tool.doc.pieces[0];
        let laid = w.app.path_tool.preview_made().map_or(0, |made| made.puts().len());
        let with = |n: usize| -> Vec<_> {
            before.iter().map(|&(kind, had)| (kind, had + if kind == piece.block { n } else { 0 })).collect()
        };
        w.step("place", |w| {
            ensure!(laid > 0, "the path has no pieces to place");
            act(w, "###path-place")?;
            ensure!(counts(&w.app)? == with(laid), "Place did not add {laid} pieces and nothing else");
            park(w)
        });
        let doc = w.app.path_tool.doc.clone();
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(counts(&w.app)? == before && w.app.path_tool.placed().is_empty(), "Undo did not take every piece back at once");
            park(w)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(counts(&w.app)? == with(laid) && w.app.path_tool.placed().len() == 1, "Redo did not bring the path back");
            park(w)
        });
        w.step("change-placed", |w| {
            number(w, "path-lift", "1")?;
            ensure!(w.app.path_tool.doc.recipe.offset[1] == 1., "the placed path did not take the height");
            ensure!(counts(&w.app)? == with(laid), "a height changed how many there are");
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.path_tool.doc == doc, "Undo did not take back the height alone");
            park(w)
        });
        w.step("save", |w| save_level(w, MP));
        drop(w);

        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            floor.look(w)?;
            take(w)?;
            ensure!(counts(&w.app)? == with(laid), "reopen lost pieces");
            let placed = w.app.path_tool.placed();
            ensure!(placed.len() == 1 && *w.app.path_tool.doc_of(&placed[0]) == doc, "the path did not reopen as saved");
            let line = w.app.path_tool.line_of(&placed[0]);
            let middle = *line.get(line.len() / 2).context("the path has no line")?;
            surface_click(w, middle)?;
            ensure!(w.app.path_tool.id.is_some(), "a press on its line did not pick the path");
            park(w)
        });
        w.step("game", |w| hand_level(w, MP, floor, json!({
            "block": piece.block.name(), "added": laid, "positions": floor.at,
        }), "The pieces stand in a row between the recorded points, rolled and lifted alike."));
        w.step("remove", |w| {
            act(w, "###path-remove")?;
            ensure!(counts(&w.app)? == before, "Remove path did not take its pieces alone");
            Ok(())
        });
        Ok(())
    })
}
