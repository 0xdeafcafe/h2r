//! A small building of two rooms from single pieces, by the page's own
//! controls (docs/apps/studio/building-tool.md, "From single pieces").

use super::*;
use crate::app::building::rooms::{Change, Picked};
use crate::app::world_tool::BuildingView;

const PANE: &str = "##building-pane";
/// The first level of a style may have to be cut from the disc.
const READ: Duration = Duration::from_secs(210);

fn pieces(w: &Walk<'_>) -> Result<usize> {
    Ok(w.app.building.rooms().context("no building of single pieces")?.building.pieces.len())
}

fn offered(w: &mut Walk<'_>) -> Result<()> {
    w.until("pieces that fit", |w| w.app.building.rooms.piece().is_some())
}

fn filled(w: &mut Walk<'_>) -> Result<()> {
    w.until_for(READ, "filling", |w| !w.app.building.is_busy())?;
    ensure!(w.app.building.rooms.problem().is_none(), "{:?}", w.app.building.rooms.problem());
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn build_two_rooms() -> Result<()> {
    walk("building-rooms", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("begin", |w| {
            ground_view(w, WorldTool::Building)?;
            w.click("pane-world-buildings>###building-begin")?;
            w.until_for(READ, "the style's first level", |w| w.app.building.rooms().is_some())?;
            ensure!(w.app.building.is_carried() && pieces(w)? == 0);
            offered(w)?;
            let centre = point(w.project(on(&w.app, BRUSH)?)?);
            w.click(&centre)?;
            ensure!(!w.app.building.is_carried());
            Ok(())
        });
        w.step("keep-pieces", |w| {
            w.key(Key::Enter)?;
            ensure!(pieces(w)? == 1, "Return did not keep the first piece");
            ensure!(matches!(w.app.building.rooms.picked(), Some(Picked::Edge(_))), "no open edge came after it");
            offered(w)?;
            let was = w.app.building.rooms.piece().cloned();
            if w.app.building.rooms.offers().len() > 1 {
                w.key(Key::Tab)?;
                ensure!(w.app.building.rooms.piece().cloned() != was, "Tab did not go on to another piece");
            }
            w.key(Key::Enter)?;
            ensure!(pieces(w)? >= 2, "Return did not keep the second piece");
            Ok(())
        });
        w.step("history", |w| {
            let had = pieces(w)?;
            w.shortcut(Key::Z, false)?;
            ensure!(pieces(w)? < had, "Undo kept the piece");
            w.shortcut(Key::Z, true)?;
            ensure!(pieces(w)? == had, "Redo lost the piece");
            Ok(())
        });
        w.step("second-room", |w| {
            let first = w.app.building.rooms().context("lost building")?.building.rooms[0].id;
            w.app.rooms_pick(Some(Picked::Room(first))).map_err(|e| anyhow::anyhow!("{e}"))?;
            w.input(Step::Wait(2))?;
            action(w, PANE, "###building-room-add")?;
            let hand = w.app.building.rooms().context("lost building")?.clone();
            ensure!(hand.building.rooms.len() == 2);
            let second = hand.building.rooms[1].id;
            ensure!(w.app.building.rooms.picked() == Some(Picked::Room(second)));
            w.app.rooms_change(Change::RenameRoom(second, "lookout".into())).map_err(|e| anyhow::anyhow!("{e}"))?;
            offered(w)?;
            w.key(Key::Enter)?;
            ensure!(w.app.building.rooms().context("lost building")?.building.count(Some(second)) > 0, "the second room has no piece");
            Ok(())
        });
        w.step("fill", |w| {
            let had = pieces(w)?;
            action(w, PANE, "###building-fill")?;
            filled(w)?;
            ensure!(pieces(w)? > had, "filling put nothing");
            for (n, view) in [(1, BuildingView::Inside), (2, BuildingView::Cutaway), (0, BuildingView::Outside)] {
                w.click(&format!("tools-world>###building-view-{n}"))?;
                ensure!(w.app.world.building_view == view);
                w.input(Step::Wait(3))?;
            }
            Ok(())
        });
        let expected = w.app.building.rooms().context("lost building")?.building.clone();
        let name = w.app.building.name().to_owned();
        w.step("save", |w| {
            action(w, PANE, "###building-save")?;
            ensure!(w.app.building_files().contains(&name));
            Ok(())
        });
        drop(w);
        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("reopen-and-place", |w| {
            ground_view(w, WorldTool::Building)?;
            let id = format!("###building-file-{name}");
            w.until("saved building", |w| w.h.scene.find(&id).is_ok())?;
            action(w, PANE, &id)?;
            w.until_for(READ, "the building's levels", |w| w.app.building.rooms().is_some())?;
            ensure!(w.app.building.rooms().context("missing building")?.building == expected, "the file gave another building");
            let centre = point(w.project(on(&w.app, BRUSH)?)?);
            w.click(&centre)?;
            action(w, PANE, "###building-place")?;
            w.until_for(READ, "the level with the building", |w| !w.app.building.is_busy())?;
            ensure!(w.app.building.stands().is_some(), "the building does not stand in the level: {:?}", w.app.status());
            w.settled()
        });
        Ok(())
    })
}
