//! Settings, shortcuts, the assistant, dialogs and the docked panes: the drawn controls no other walk presses.
use anyhow::{Context, ensure};
use dear_imgui_rs::Key;
use scenario_edit::BlockKind;

use super::{Step, Walk, walk, workspace};
use crate::app::Action;
use crate::app::shell::LinkPage;

/// settings.png: "Open the new build" and "Search settings".
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn settings_restart_switch_and_search() -> anyhow::Result<()> {
    walk("drawn-settings", |run| {
        let mut w = run.open()?;
        w.step("restart-switch", |w| {
            workspace::menu(w, 7, &["settings"])?;
            workspace::page(w, LinkPage::Settings)?;
            let was = w.app.update.restart_when_built();
            w.click("##settings-restart-when-built-on")?;
            ensure!(w.app.update.restart_when_built() != was, "the switch kept nothing");
            w.click("##settings-restart-when-built-on")?;
            ensure!(w.app.update.restart_when_built() == was, "it did not turn back");
            Ok(())
        });
        w.step("search-the-sections", |w| {
            w.click("##settings-find")?;
            workspace::text(w, "notifications")?;
            w.h.scene.find("##settings-section-notices")?;
            ensure!(w.h.scene.find("##settings-section-appearance").is_err(), "the search kept every section");
            Ok(())
        });
        Ok(())
    })
}

fn out(w: &mut Walk<'_>, pane: &str) -> anyhow::Result<()> {
    w.click(&format!("##edge-row>###edge-{pane}"))?;
    w.input(Step::Wait(3))
}

/// panes-problems.png, panes-output.png, panes-console.png: each pane
/// slides out with its drawn tools, and its menus and tabs act.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_foot_panes_have_their_tools() -> anyhow::Result<()> {
    walk("drawn-foot-panes", |run| {
        let mut w = run.open()?;
        w.step("problems", |w| {
            out(w, "problems")?;
            w.h.scene.find("##problems-check")?;
            w.h.scene.find("##problems-source")?;
            w.h.scene.find("##problems-find")?;
            w.key(Key::Escape)
        });
        w.step("output-run-a-job", |w| {
            out(w, "jobs")?;
            w.h.scene.find("##output-filter")?;
            w.click("##console-run-job")?;
            w.h.scene.find("win:###console-run-job")?;
            w.key(Key::Escape)?;
            ensure!(w.h.scene.find("win:###console-run-job").is_err(), "Escape did not close the job");
            Ok(())
        });
        w.step("console-tabs", |w| {
            out(w, "console")?;
            w.click("###console-view-2")?;
            w.h.scene.find("##log-debug")?;
            w.h.scene.find("##log-copy-all")?;
            ensure!(w.h.scene.find("##game-prompt").is_err(), "the Log kept the game's prompt");
            w.click("###console-view-0")?;
            w.h.scene.find("##game-prompt")?;
            ensure!(w.h.scene.find("##log-debug").is_err(), "the Game tab kept the Log's tools");
            Ok(())
        });
        Ok(())
    })
}
/// panes-problems.png: a player start in a wall is found, and "Move it out"
/// puts it on clear floor in one step that Undo takes back.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_start_in_a_wall_is_moved_out_by_its_link() -> anyhow::Result<()> {
    const START: BlockKind = BlockKind::StartingLocations;
    let at = |w: &Walk<'_>| w.app.session.scenario().and_then(|s| s.get(START, 0, "position").ok()?.as_vec3());
    walk("drawn-start-in-a-wall", |run| {
        let mut w = run.open()?;
        w.step("open-a-level", |w| workspace::open_level(w, false));
        w.step("move-it-out", |w| {
            let wall = w.app.problem_start_position(0).context("no wall near the first start")?;
            w.app.dispatch(Action::MovePlacement { block: START, index: 0, position: wall, ypr: None });
            out(w, "problems")?;
            w.click("##problems-check")?;
            let row = |w: &Walk<'_>| w.app.problems.rows.iter().position(|p| p.message == "Player start 0 is inside a wall");
            w.until("the check", |w| row(w).is_some())?;
            let n = row(w).context("the start is not listed")?;
            w.click(&format!("###problem-{n}-fix"))?;
            w.until("the move", |w| at(w).is_some_and(|now| now != wall))?;
            ensure!(row(w).is_none(), "the start is still listed");
            w.shortcut(Key::Z, false)?;
            ensure!(at(w) == Some(wall), "Undo did not take the move back");
            Ok(())
        });
        Ok(())
    })
}
