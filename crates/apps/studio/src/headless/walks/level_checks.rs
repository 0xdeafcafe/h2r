//! Click the Level checks pages with saved reports and a private runner.

use anyhow::{Result, anyhow, ensure};
use dear_imgui_rs::Key;
use play_check::{Game, RunState};
use serde_json::json;

use crate::api::Api;
use crate::app::level_tab::LevelTab;
use crate::app::play_check::View;
use crate::app::shell::{LinkPage, Page};

use super::{Step, Walk, walk, walk_bare};

const STAND_IN: &str = "tour.play_checks";
const BLOOD_GULCH: &str = "###checks-level-halo1/bloodgulch";
const CHILL_OUT: &str = "###checks-level-halo1/chillout";
const HALO: &str = "###checks-level-halo1/a30";

#[test]
fn the_level_checks_pages_take_real_clicks() -> Result<()> {
    walk_bare("level-checks-isolated", |run| {
        let mut w = run.start(false)?;
        let mut api = Api::isolated();
        ensure!(Api::new().call(&mut w.app, STAND_IN, json!({"on": true})).is_err(), "normal sessions could install the stand-in");
        api.call(&mut w.app, STAND_IN, json!({"on": true})).map_err(|why| anyhow!("{}", why.message))?;
        w.step("levels", |w| {
            api.call(&mut w.app, "shell.open", json!({"page": "level-checks"})).map_err(|why| anyhow!("{}", why.message))?;
            w.input(Step::Wait(3))?;
            must_draw(w, BLOOD_GULCH)?;
            must_draw(w, CHILL_OUT)?;
            w.click("###checks-halo3-multiplayer")?;
            must_draw(w, "###checks-level-halo3/riverworld")?;
            w.click("###checks-halo2-multiplayer")?;
            must_draw(w, "###checks-level-halo2/lockout")?;
            w.click("###checks-halo1-multiplayer")?;
            w.click(BLOOD_GULCH)?;
            w.h.hold(Key::ModShift, true);
            let picked = w.click(CHILL_OUT);
            w.h.hold(Key::ModShift, false);
            picked?;
            w.click("###checks-run-selected")?;
            let report = w.app.play_check.report().ok_or_else(|| anyhow!("the runner gave no report"))?;
            ensure!(report.total_levels == 2 && report.state == RunState::Running, "the chosen levels did not start");
            w.click("###checks-stop")?;
            ensure!(w.app.play_check.report().is_some_and(|r| r.state == RunState::Stopped), "Stop did not settle the run");
            Ok(())
        });

        w.step("fault", |w| {
            w.click(CHILL_OUT)?;
            w.click("###checks-show-halo1/chillout")?;
            view(w, View::Fault, "spawns.2")?;
            w.click("###checks-known")?;
            ensure!(w.app.play_check.known_fault(Game::Halo1, "chillout", "spawns.2"), "the fault was not marked");
            w.shortcut(Key::Z, false)?;
            ensure!(!w.app.play_check.known_fault(Game::Halo1, "chillout", "spawns.2"), "the mark did not undo");
            w.click("###checks-levels")?;
            view(w, View::Levels, "")?;
            Ok(())
        });

        w.step("physics", |w| {
            w.click("###checks-physics")?;
            must_draw(w, "###checks-trial-physics.halo1.walk.forward")?;
            w.click("###checks-trial-physics.halo1.walk.forward")?;
            view(w, View::Physics, "physics.halo1.walk.forward")?;
            let state = api.call(&mut w.app, "play_check.scrub", json!({"tick": 6, "compare": "halo3"}))
                .map_err(|why| anyhow!("{}", why.message))?;
            ensure!(state["page"]["motion_tick"] == 6, "the socket did not move to tick 6");
            ensure!(w.app.play_check.page.comparison == Some(Game::Halo3), "the socket did not choose Halo 3 physics");
            ensure!(api.call(&mut w.app, "play_check.scrub", json!({"tick": 1000})).is_err(), "the socket accepted an unrecorded tick");
            must_draw(w, "###checks-run-again")?;
            w.click("###checks-levels")?;
            Ok(())
        });

        w.step("campaign", |w| {
            w.click("###checks-halo1-campaign")?;
            w.click(HALO)?;
            w.click("###checks-show-halo1/a30")?;
            view(w, View::Campaign, "campaign.trigger.1")?;
            w.click("###checks-trigger-campaign.trigger.0")?;
            view(w, View::Campaign, "campaign.trigger.0")?;
            w.click("###checks-cutscene-campaign.cutscene.opening")?;
            view(w, View::Campaign, "campaign.cutscene.opening")?;
            w.click("###checks-frame-0")?;
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn world_playtest_opens_level_checks() -> Result<()> {
    walk("world-level-checks", |run| {
        let mut w = run.open_with_world(false)?;
        w.level("lockout");
        w.step("world-playtest", |w| {
            ensure!(w.app.choose_level_tab(LevelTab::Playtest), "the World did not show its Playtest pane");
            w.input(Step::Wait(3))?;
            w.click("###play-check-page")?;
            view(w, View::Levels, "")?;
            w.click("###checks-halo2-multiplayer")?;
            must_draw(w, "###checks-level-halo2/lockout")
        });
        Ok(())
    })
}

fn must_draw(w: &Walk<'_>, id: &str) -> Result<()> {
    w.h.scene.find(id).map(drop).map_err(|why| anyhow!("{id} did not draw: {why}"))
}

fn view(w: &Walk<'_>, view: View, check: &str) -> Result<()> {
    ensure!(w.app.front_page() == Page::Link(LinkPage::LevelChecks), "Level checks did not open");
    ensure!(w.app.play_check.page.view == view, "expected the {view:?} page");
    if !check.is_empty() {
        ensure!(w.app.play_check.page.check.as_deref() == Some(check), "the page did not select {check}");
    }
    Ok(())
}
