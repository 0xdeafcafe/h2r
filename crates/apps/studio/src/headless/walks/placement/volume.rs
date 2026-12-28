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
use crate::app::world_tool::WorldTool;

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
