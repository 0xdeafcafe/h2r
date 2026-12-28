use super::*;
use crate::app::world_tool::BuildingView;

const PANE: &str = "##building-pane";

fn made(w: &mut Walk<'_>) -> Result<()> {
    w.until_for(Duration::from_secs(210), "building work", |w| !w.app.building.is_busy())?;
    ensure!(w.app.building.problem().is_none(), "{:?}", w.app.building.problem());
    Ok(())
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn shape_a_building() -> Result<()> {
    walk("building-shape", |run| {
        let mut w = run.open()?;
        new_ground(&mut w);
        w.step("choose", |w| {
            ground_view(w, WorldTool::Building)?;
            w.click("pane-world-buildings>###building-make")?;
            made(w)?;
            w.click("pane-world-buildings>###building-card-0")?;
            made(w)?;
            ensure!(w.app.building.is_carried());
            let centre = point(w.project(on(&w.app, BRUSH)?)?);
            w.input(Step::Move(centre.clone()))?;
            w.input(Step::Wait(2))?;
            let old = w.app.building.ghost().context("missing carried building")?;
            w.input(Step::Wheel(1.0))?;
            let turn = w.app.building.ghost().context("lost building")?;
            ensure!(turn.turn != old.turn && turn.at == old.at, "wheel did not turn at the same spot");
            w.click(&centre)?;
            ensure!(!w.app.building.is_carried());
            Ok(())
        });
        let initial = w.app.building.hand().context("no building in hand")?.form();
        w.step("floor-and-seed", |w| {
            for (n, view) in [(1, BuildingView::Inside), (2, BuildingView::Cutaway), (0, BuildingView::Outside)] {
                w.click(&format!("tools-world>###building-view-{n}"))?;
                ensure!(w.app.world.building_view == view);
            }
            action(w, PANE, "##building-seed")?;
            w.shortcut(Key::A, false)?;
            w.input(Step::Type("7".into()))?;
            w.key(Key::Enter)?;
            action(w, PANE, "###building-like")?;
            made(w)?;
            ensure!(w.app.building.offer().seed == 7 && !w.app.building.offer().cards.is_empty());
            ensure!(w.app.building.hand().context("lost building")?.form() == initial);
            Ok(())
        });
        w.step("shape", |w| {
            let hand = w.app.building.hand().context("no building")?;
            let handle = hand.handles.iter().find(|h| h.adds || h.drops).context("no adjustable handle")?;
            let way = if handle.adds { "more" } else { "less" };
            let id = format!("##building-{}-{way}", handle.id);
            action(w, PANE, "###building-more")?;
            action(w, PANE, &id)?;
            made(w)?;
            ensure!(w.app.building.hand().context("lost building")?.form() != initial);
            Ok(())
        });
        let expected = w.app.building.hand().context("lost shape")?.form();
        let name = w.app.building.name().to_owned();
        w.step("history-and-save", |w| {
            w.shortcut(Key::Z, false)?;
            made(w)?;
            ensure!(w.app.building.hand().context("no original")?.form() == initial);
            w.shortcut(Key::Z, true)?;
            made(w)?;
            ensure!(w.app.building.hand().context("no redo")?.form() == expected);
            action(w, PANE, "###building-save")?;
            ensure!(w.app.building_files().contains(&name));
            Ok(())
        });
        drop(w);
        let mut w = run.open()?;
        reopen_ground(&mut w);
        w.step("reopen", |w| {
            take(w, WorldTool::Building)?;
            let id = format!("###building-file-{name}");
            w.until("saved building", |w| w.h.scene.find(&id).is_ok())?;
            action(w, PANE, &id)?;
            made(w)?;
            ensure!(w.app.building.hand().context("missing reopened shape")?.form() == expected);
            Ok(())
        });
        Ok(())
    })
}
