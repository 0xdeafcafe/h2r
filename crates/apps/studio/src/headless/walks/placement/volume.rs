use std::time::Duration;

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use scenario_edit::{
    layers::LayerId,
    volumes::{Frame, VolumeKind},
};
use serde_json::json;

use super::{
    Floor, MP, Walk, aim, close, hand_level, park, picture_bounds, save_level, show_marks,
    surface_click, walk,
};
use crate::app::{bot_nav::reach::VolumeReach, world_tool::WorldTool};

fn count(w: &Walk<'_>) -> usize {
    w.app.session.volumes().map_or(0, |v| v.triggers.len())
}

fn clear(w: &mut Walk<'_>, floor: Floor) -> Result<()> {
    aim(w, floor.centre)?;
    w.key(Key::Q)?;
    if w.app.session.selected_volume().is_some() {
        w.key(Key::Escape)?;
    }
    ensure!(
        w.app.session.selected_volume().is_none(),
        "volume selection remained after Escape"
    );
    park(w)
}

fn frame(w: &Walk<'_>, index: usize) -> Result<Frame> {
    w.app
        .session
        .volumes()
        .and_then(|v| v.triggers.get(index))
        .map(|v| v.frame)
        .context("missing trigger volume")
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn resize_and_link_trigger() -> Result<()> {
    walk("trigger-properties", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let index = count(&w);
        let kills = w.app.session.volumes().context("no volumes")?.kills.clone();
        let mut linked = kills.clone();
        linked.push(i16::try_from(index)?);
        let pane = "##world-properties-volume";
        w.step("draw", |w| {
            floor.look(w)?;
            w.click("strip-world>##volume")?;
            aim(w, floor.at[0])?;
            w.input(super::Step::Down)?;
            aim(w, floor.at[1])?;
            w.input(super::Step::Up)?;
            ensure!(w.app.session.selected_volume() == Some(index), "box was not selected");
            Ok(())
        });
        let original = frame(&w, index)?;
        let mut expected = original;
        expected.size[0] += 0.75;
        expected.origin[0] -= expected.size[0] - original.size[0];
        w.step("move-near-face", |w| {
            w.click("tools-world>###volume-faces")?;
            ensure!(w.h.studio.viewport.volume_isolate, "a drawn box did not stand alone");
            w.click("tools-world>###volume-isolate")?;
            ensure!(!w.h.studio.viewport.volume_isolate, "Isolate stayed on");
            w.click("tools-world>###volume-isolate")?;
            w.reveal(pane, "##volume-distance-press")?;
            w.click(&format!("{pane}>##volume-distance-press"))?;
            w.input(super::Step::Type("0.75".into()))?;
            w.key(Key::Enter)?;
            ensure!(frame(w, index)? == expected, "the opposite face moved or the offset was lost");
            w.shortcut(Key::Z, false)?;
            ensure!(frame(w, index)? == original, "Undo did not put the near face back");
            w.shortcut(Key::Z, true)?;
            ensure!(frame(w, index)? == expected, "Redo did not move the near face");
            w.click("tools-world>###volume-isolate")?;
            w.click("tools-world>###volume-box")?;
            ensure!(!w.h.studio.viewport.volume_faces && !w.h.studio.viewport.volume_isolate);
            Ok(())
        });
        w.step("reach", |w| {
            // The box stands on open floor of a level whose starts are known.
            w.app.volume_reach(index);
            w.until_for(Duration::from_secs(180), "the ways through the level", |w| {
                w.app.session.bot_nav().is_some() || w.app.bot_nav_error().is_some()
            })?;
            let reach = w.app.volume_reach(index);
            ensure!(matches!(reach, Some(VolumeReach::Way(_))), "the floor in view is not reached: {reach:?}");
            w.reveal(pane, "###volume-checks")?;
            w.words(pane, "A player can reach the trigger");
            // Far over the level there is no ground to stand on.
            let mut high = expected;
            high.origin[2] += 500.;
            w.app.dispatch(crate::app::Action::SetVolumeFrame { index, frame: high, merge: None });
            let reach = w.app.volume_reach(index);
            ensure!(matches!(reach, Some(VolumeReach::Unknown(_))), "a box in the sky says {reach:?}");
            w.shortcut(Key::Z, false)?;
            ensure!(frame(w, index)? == expected, "Undo did not bring the box back");
            Ok(())
        });
        w.step("kill-on-entry", |w| {
            w.reveal(pane, "###volume-kills")?;
            w.click(&format!("{pane}>###volume-kills"))?;
            ensure!(w.app.session.volumes().context("no volumes")?.kills == linked);
            ensure!(count(w) == index + 1 && frame(w, index)? == expected);
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.session.volumes().context("no volumes")?.kills == kills);
            ensure!(frame(w, index)? == expected);
            w.shortcut(Key::Z, true)?;
            ensure!(w.app.session.volumes().context("no volumes")?.kills == linked);
            save_level(w, MP)
        });
        drop(w);
        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            ensure!(count(w) == index + 1 && frame(w, index)? == expected);
            ensure!(w.app.session.volumes().context("no volumes")?.kills == linked);
            floor.look(w)
        });
        w.step("game", |w| hand_level(w, MP, floor, json!({
            "volume": index, "origin": expected.origin, "size": expected.size, "kill": true,
        }), "Cross the extended near face and check that entering the box kills the player."));
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn draw_trigger_volume() -> Result<()> {
    walk("trigger-volume", |run| {
        let mut w = run.open()?;
        w.level(MP);
        let floor = Floor::find(&w.app, |_| true)?;
        let first = count(&w);
        let layer = LayerId::Volume(VolumeKind::Trigger);
        w.step("before", |w| {
            show_marks(w, layer, 2)?;
            floor.look(w)?;
            park(w)
        });
        let before = w.last.clone();
        w.step("draw", |w| {
            w.click("strip-world>##volume")?;
            ensure!(
                w.app.world_tool() == WorldTool::Volume,
                "click did not take Volume"
            );
            aim(w, floor.at[0])?;
            let picture = crate::probe::items().into_iter()
                .find(|item| item.label == "##game-view-picture")
                .context("missing World picture under the Volume tool")?;
            w.check(picture.tip.contains("selected tool") && !picture.tip.contains("play"),
                format!("Volume picture offered the wrong action: {}", picture.tip));
            w.input(super::Step::Down)?;
            aim(w, floor.at[1])?;
            w.input(super::Step::Up)?;
            ensure!(
                count(w) == first + 1 && w.app.session.selected_volume() == Some(first),
                "drag did not draw and select a volume"
            );
            let box_frame = frame(w, first)?;
            let corner = [
                floor.at[0][0],
                floor.at[0][1],
                floor.at[0][2].min(floor.at[1][2]),
            ];
            ensure!(
                close(box_frame.origin, corner)
                    && (box_frame.size[0] - 2.5).abs() < 0.2
                    && (box_frame.size[1] - 1.875).abs() < 0.2,
                "wrong box from the two corners: {box_frame:?}"
            );
            clear(w, floor)
        });
        let made = frame(&w, first)?;
        let corners = made.corners().context("box has invalid corners")?;
        let edited = w.last.clone();
        w.step("draw-picture", |w| {
            let (field, edit) = picture_bounds(w, &corners, 14.)?;
            w.compare(&before, field, edit, true)
        });
        w.step("keyboard-delete", |w| {
            surface_click(w, made.center().context("box has no centre")?)?;
            ensure!(
                w.app.session.selected_volume() == Some(first),
                "World picked something else over the box"
            );
            w.key(Key::Delete)?;
            ensure!(
                count(w) == first,
                "Delete did not remove the selected trigger volume"
            );
            park(w)
        });
        w.step("delete-picture", |w| {
            let (field, edit) = picture_bounds(w, &corners, 14.)?;
            w.compare(&before, field, edit, false)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(frame(w, first)? == made, "Undo did not restore the box");
            clear(w, floor)
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(count(w) == first, "Redo did not remove the box");
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                frame(w, first)? == made,
                "second Undo did not restore the box"
            );
            save_level(w, MP)
        });
        drop(w);

        let mut w = run.open()?;
        w.level(MP);
        w.step("reopen", |w| {
            show_marks(w, layer, 2)?;
            floor.look(w)?;
            ensure!(
                frame(w, first)? == made,
                "reopen changed the trigger volume"
            );
            park(w)
        });
        w.step("retained-picture", |w| {
            let (field, edit) = picture_bounds(w, &corners, 14.)?;
            w.compare(&edited, field, edit, false)
        });
        w.step("game", |w| hand_level(w, MP, floor, json!({
            "volume": first, "origin": made.origin, "size": made.size,
        }), "Check the trigger-volume overlay at the recorded corners, then cross the boundary and check that a script can observe entry and exit."));
        Ok(())
    })
}
