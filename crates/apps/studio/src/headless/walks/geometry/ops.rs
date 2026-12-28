//! The bar's operations on the end of the pulled wall, each kept from the
//! pane and taken back by one Undo.
use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;

use super::super::{Step, Walk, world::point};
use super::wall::Wall;
use super::{App, BuildOp, DISTANCE, PANE, bar_tool, face_mode};

type Counts = (usize, usize, usize);

fn counts(app: &App, wall: Wall) -> Result<Counts> {
    app.modeling.session.mesh(wall.room).map(|m| m.counts()).context("no wall mesh")
}

/// Where every corner of the room is, to a tenth of a millimetre.
fn corners(app: &App, wall: Wall) -> Result<Vec<[i64; 3]>> {
    let mesh = app.modeling.session.mesh(wall.room).context("no wall mesh")?;
    let mut all: Vec<_> = mesh.vert_ids().map(|v| mesh.position(v).map(|n| (f64::from(n) * 10_000.).round() as i64)).collect();
    all.sort_unstable();
    Ok(all)
}

pub(super) fn number(w: &mut Walk<'_>, id: &str, words: &str) -> Result<()> {
    let field = format!("##{id}-press");
    w.reveal(PANE, &field)?;
    w.click(&format!("{PANE}>{field}"))?;
    w.input(Step::Type(words.into()))?;
    w.key(Key::Enter)?;
    w.input(Step::Wait(3))
}

/// Picks the end of the wall alone.
fn pick_end(w: &mut Walk<'_>, wall: Wall) -> Result<()> {
    face_mode(w, true)?;
    w.click(&point(w.project(wall.cap(DISTANCE))?))?;
    let mesh = w.app.modeling.session.mesh(wall.room).context("no wall mesh")?;
    ensure!(mesh.selection().faces().count() == 1, "the click picked {} faces", mesh.selection().faces().count());
    Ok(())
}

/// Picks the longest edge of the end of the wall.
fn pick_edge(w: &mut Walk<'_>, wall: Wall) -> Result<()> {
    w.key(Key::Key2)?;
    let mut at = w.project(wall.cap_edge(DISTANCE))?;
    let centre = w.project(wall.cap(DISTANCE))?;
    for i in 0..2 {
        at[i] += (centre[i] - at[i]) * 0.02;
    }
    w.click(&point(at))?;
    let mesh = w.app.modeling.session.mesh(wall.room).context("no wall mesh")?;
    ensure!(mesh.selection().edges().count() == 1, "the click did not pick one edge");
    Ok(())
}

/// Starts one that is tried in the World, sets its numbers and keeps it.
pub(super) fn kept(w: &mut Walk<'_>, op: BuildOp, set: impl FnOnce(&mut Walk<'_>) -> Result<()>) -> Result<()> {
    bar_tool(w, &format!("###{}", op.id()))?;
    ensure!(w.app.desk().whole_trying().is_some_and(|t| t.op == op), "the bar did not start {}: {:?}", op.name(), w.app.unseen_error());
    set(w)?;
    let trying = w.app.desk().whole_trying().map(|t| (t.op, t.error.clone()));
    ensure!(trying == Some((op, None)), "{} cannot be kept: {trying:?}", op.name());
    w.reveal(PANE, "###geometry-keep-it")?;
    w.click("###geometry-keep-it")?;
    ensure!(w.app.desk().whole_trying().is_none(), "{} is still a preview", op.name());
    w.settled()
}

/// Undo, Redo and Undo: the edit is one step, and the wall is as it was.
fn history(w: &mut Walk<'_>, wall: Wall, name: &str, before: &[[i64; 3]], was: Counts) -> Result<()> {
    let (after, now) = (corners(&w.app, wall)?, counts(&w.app, wall)?);
    ensure!((after.as_slice(), now) != (before, was), "{name} left the wall as it was");
    w.shortcut(Key::Z, false)?;
    ensure!(corners(&w.app, wall)? == before && counts(&w.app, wall)? == was, "{name} was not one Undo step");
    w.shortcut(Key::Z, true)?;
    ensure!(corners(&w.app, wall)? == after && counts(&w.app, wall)? == now, "Redo did not bring {name} back");
    w.shortcut(Key::Z, false)?;
    ensure!(corners(&w.app, wall)? == before && counts(&w.app, wall)? == was, "{name} did not go again");
    w.settled()
}

/// Every operation but Pull, Round and Bridge, which have steps of their own.
pub(super) fn all(w: &mut Walk<'_>, wall: Wall, slot: u16) {
    let edit = |w: &mut Walk<'_>, name: &str, act: &dyn Fn(&mut Walk<'_>, Counts) -> Result<()>| {
        w.step(name, |w| {
            w.look(wall.eye(-1.), wall.centre)?;
            pick_end(w, wall)?;
            let (before, was) = (corners(&w.app, wall)?, counts(&w.app, wall)?);
            act(w, was)?;
            history(w, wall, name, &before, was)
        });
    };
    edit(w, "inset", &|w, was| {
        kept(w, BuildOp::Inset, |w| number(w, "geometry-inset", "0.05"))?;
        ensure!(counts(&w.app, wall)?.2 > was.2, "Inset added no face round the end");
        Ok(())
    });
    edit(w, "taper", &|w, was| {
        kept(w, BuildOp::Pull, |w| {
            number(w, "geometry-distance", "0.2")?;
            number(w, "geometry-taper", "50")
        })?;
        ensure!((w.app.bsp.build.taper - 0.5).abs() < 0.001, "Taper did not take 50%");
        ensure!(counts(&w.app, wall)?.2 > was.2, "the tapered pull has no sides");
        Ok(())
    });
    w.step("taper-off", |w| {
        // The pane keeps the numbers for the next pull.
        number(w, "geometry-taper", "0")?;
        ensure!(w.app.bsp.build.taper == 0., "Taper did not go back to 0%");
        Ok(())
    });
    edit(w, "cut-a-ring", &|w, was| {
        pick_edge(w, wall)?;
        kept(w, BuildOp::Cut, |w| number(w, "geometry-cut-at", "25"))?;
        ensure!(counts(&w.app, wall)?.2 > was.2, "Cut split no face");
        Ok(())
    });
    edit(w, "slice-in-half", &|w, was| {
        kept(w, BuildOp::Slice, across_z)?;
        ensure!(counts(&w.app, wall)?.2 > was.2, "Slice did not cut the end in two");
        Ok(())
    });
    edit(w, "copy-half", &|w, _| kept(w, BuildOp::CopyHalf, across_z));
    edit(w, "mirror", &|w, _| kept(w, BuildOp::Mirror, across_z));
    edit(w, "divide", &|w, was| {
        pick_edge(w, wall)?;
        bar_tool(w, "###divide")?;
        if counts(&w.app, wall)? == was {
            w.reveal(PANE, "###geometry-do")?;
            w.click("###geometry-do")?;
        }
        ensure!(counts(&w.app, wall)?.0 > was.0, "Divide put no corner on the edge");
        Ok(())
    });
    edit(w, "delete", &|w, was| {
        bar_tool(w, "###delete")?;
        ensure!(counts(&w.app, wall)?.2 + 1 == was.2, "Delete did not take the one face away");
        Ok(())
    });
    w.step("operations-taken-back", |w| {
        pick_end(w, wall)?;
        wall.surface(&w.app, DISTANCE, slot)
    });
}

/// Up and down is across the end of any wall.
fn across_z(w: &mut Walk<'_>) -> Result<()> {
    w.key(Key::Z)?;
    ensure!(w.app.bsp.build.plane.axis == 2, "Z did not turn the plane");
    Ok(())
}
