//! world.png: the drop-downs of the level's bar, and Saves to in the
//! window's. Each is opened, photographed and picked from.
use anyhow::{Context as _, ensure};
use dear_imgui_rs::Key;
use scenario_edit::native_view::Lighting;

use super::{Step, Walk, walk, workspace};

/// Open the box `id`, so the step's picture has its list.
fn open(w: &mut Walk<'_>, id: &str) -> anyhow::Result<()> {
    w.click(&format!("###{id}"))?;
    w.input(Step::Wait(3))
}

fn pick(w: &mut Walk<'_>, row: &str) -> anyhow::Result<()> {
    w.click(&format!("###menu-{row}"))?;
    w.input(Step::Wait(3))
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_levels_bar_opens_and_picks() -> anyhow::Result<()> {
    walk("drawn-level-bar", |run| {
        let mut w = run.open()?;
        w.step("open-a-level", |w| {
            workspace::open_level(w, false)?;
            workspace::menu(w, 3, &["move-gizmo"])
        });
        w.step("snap", |w| {
            let on = |w: &Walk<'_>| w.h.studio.viewport.snap.grid || w.h.studio.viewport.snap.angle;
            let was = on(w);
            w.click("##world-snap")?;
            ensure!(on(w) != was, "Snap did not turn");
            w.click("##world-snap")?;
            ensure!(on(w) == was, "Snap did not turn back");
            Ok(())
        });
        w.step("grid-list", |w| open(w, "world-grid"));
        w.step("grid-picked", |w| {
            pick(w, "world-grid-3")?;
            let snap = &w.h.studio.viewport.snap;
            ensure!(snap.grid && snap.grid_step == crate::viewport::GRID_STEPS[3], "a step of {}", snap.grid_step);
            Ok(())
        });
        w.step("angle-list", |w| open(w, "world-angle"));
        w.step("angle-picked", |w| {
            pick(w, "world-angle-2")?;
            let snap = &w.h.studio.viewport.snap;
            ensure!(snap.angle && snap.angle_step == crate::viewport::ANGLE_STEPS[2], "a step of {}", snap.angle_step);
            Ok(())
        });
        w.step("axes-list", |w| open(w, "world-axes"));
        w.step("axes-picked", |w| {
            pick(w, "world-axes-1")?;
            ensure!(w.h.studio.viewport.local, "the arrows still follow the world");
            Ok(())
        });
        w.step("perspective-list", |w| open(w, "world-view"));
        w.step("perspective-from-the-top", |w| {
            pick(w, "view-top")?;
            let (_, down) = crate::camera::axis_pose("top").context("no view from the top")?;
            let pitch = w.app.session.camera_mut().pitch;
            ensure!((pitch - down).abs() < 0.01, "it looks {pitch} down, not {down}");
            Ok(())
        });
        w.step("show-list", |w| open(w, "world-show"));
        w.step("show-names", |w| {
            let was = w.app.layers.all_labels;
            pick(w, "show-names")?;
            ensure!(w.app.layers.all_labels != was, "Names did not turn");
            w.key(Key::Escape)
        });
        w.step("retail-list", |w| {
            if w.app.lighting != Lighting::Game {
                w.click("##world-light")?;
                w.input(Step::Wait(3))?;
            }
            open(w, "world-lighting")
        });
        w.step("retail-and-evolve", |w| {
            pick(w, "world-lighting-1")?;
            let evolve = w.app.pairing.engine.lighting_shown();
            open(w, "world-lighting")?;
            pick(w, "world-lighting-0")?;
            ensure!(w.app.pairing.engine.lighting_shown() != evolve, "both rows light it the same way");
            Ok(())
        });
        Ok(())
    })
}

/// shell.png: Saves to, from its list to a new package and back to Unsorted.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn saves_to_picks_where_saves_go() -> anyhow::Result<()> {
    const SAVES: &str = "##studio-bar>###bar-writes";
    walk("drawn-saves-to", |run| {
        let mut w = run.open()?;
        w.step("the-list", |w| {
            w.click(SAVES)?;
            w.input(Step::Wait(3))?;
            w.h.scene.find("###menu-writes-all")?;
            w.h.scene.find("###menu-writes-new").map(drop)
        });
        w.step("a-new-package", |w| {
            pick(w, "writes-new")?;
            w.click("##edit-target-name")?;
            w.shortcut(Key::A, false)?;
            workspace::text(w, workspace::NAME)?;
            w.click("##edit-target-ok")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.edit_target().as_deref() == Some(workspace::PACKAGE), "saves go to {:?}", w.app.edit_target());
            Ok(())
        });
        w.step("the-list-with-a-package", |w| {
            w.click(SAVES)?;
            w.input(Step::Wait(3))?;
            w.h.scene.find(&format!("###menu-writes-{}", workspace::PACKAGE)).map(drop)
        });
        w.step("back-to-unsorted", |w| {
            pick(w, "writes-scratch")?;
            ensure!(w.app.working_summary().unsorted(), "saves go to {}", w.app.working_summary().name);
            Ok(())
        });
        Ok(())
    })
}
