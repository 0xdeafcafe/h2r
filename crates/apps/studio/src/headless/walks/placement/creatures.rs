use super::*;
use crate::app::creatures::{Pick, Put};

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn set_flock_population() -> Result<()> {
    walk("flock-population", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let first = w.app.session.flocks().len();
        let boxes = |app: &App| app.session.volumes().map_or(0, |v| v.triggers.len());
        let before = boxes(&w.app);
        w.step("draw", |w| {
            floor.look(w)?;
            w.click("strip-world>##creature")?;
            w.click("pane-world-flock>###flock-creature")?;
            w.until("creatures from the disc", |w| w.app.palettes.held().is_some())?;
            w.key(Key::Enter)?;
            ensure!(w.app.creature_held().is_some(), "no creature picked");
            ensure!(w.app.creatures.placing == Some(Put::Flock));
            aim(w, floor.at[0])?;
            w.input(Step::Down)?;
            aim(w, floor.at[1])?;
            w.input(Step::Up)?;
            ensure!(boxes(&w.app) == before + 1 && w.app.session.flocks().len() == first + 1);
            ensure!(w.app.desk().creature_selected() == Some(Pick::Flock(first)));
            w.shortcut(Key::Z, false)?;
            ensure!(boxes(&w.app) == before && w.app.session.flocks().len() == first);
            w.shortcut(Key::Z, true)?;
            ensure!(boxes(&w.app) == before + 1 && w.app.session.flocks().len() == first + 1);
            Ok(())
        });
        let mut expected = w.app.session.flocks().to_vec();
        ensure!(expected.len() == first + 1, "the new flock has no population to edit");
        w.step("entry-and-preview", |w| {
            let item = format!("###level-flock-{first}-source-0");
            w.reveal("##level-rows", &item)?;
            w.click(&format!("##level-rows>{item}"))?;
            ensure!(w.app.desk().creature_selected() == Some(Pick::Source(first, 0)));
            w.click("tools-world>###creature-moving")?;
            ensure!(!w.app.creatures.moving);
            w.click("pane-world-behaviour>##creature-pause")?;
            ensure!(w.app.creatures.moving);
            w.click("pane-world-behaviour>##creature-restart")?;
            w.click("pane-world-behaviour>##behaviour-fit")?;
            ensure!(w.app.session.flocks() == expected.as_slice());
            Ok(())
        });
        w.step("population", |w| {
            let old = expected.clone();
            let cap = &mut expected[first].count;
            cap[1] = if cap[1] < 128 { cap[1] + 1 } else { 127 };
            cap[0] = cap[0].min(cap[1]);
            w.reveal("##flock-form", "##flock-most-press")?;
            w.click("##flock-form>##flock-most-press")?;
            w.input(Step::Type(cap[1].to_string()))?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.session.flocks() == expected.as_slice());
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.session.flocks() == old.as_slice());
            w.shortcut(Key::Z, true)?;
            ensure!(w.app.session.flocks() == expected.as_slice());
            save_level(w, MP)
        });
        drop(w);
        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            ensure!(boxes(&w.app) == before + 1 && w.app.session.flocks() == expected.as_slice());
            floor.look(w)
        });
        w.step("game", |w| hand_level(w, MP, floor, json!({
            "flock": first, "count": expected[first].count, "creature": expected[first].creature,
        }), "Check whether the saved flock is active in multiplayer and stays in the drawn area."));
        Ok(())
    })
}
