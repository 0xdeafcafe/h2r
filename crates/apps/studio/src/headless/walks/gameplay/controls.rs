use anyhow::{Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Walk, local_row};
use crate::app::controls::View;
use crate::script::Button;

const CURSOR: &str = "##controls-picture";
const FILE: &str = "ui/controls.json";
const PLAYSTATION: usize = 2;

fn controls(w: &mut Walk<'_>) -> Result<()> {
    w.gameplay_command("Cursors and buttons")?;
    ensure!(w.app.controls.ready(), "Cursors and buttons did not open");
    Ok(())
}

fn new_set(w: &mut Walk<'_>, name: &str) -> Result<()> {
    w.click("##controls-new")?;
    w.gameplay_text(name)?;
    w.key(Key::Enter)
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn cursor_hot_spot() -> Result<()> {
    super::super::walk("cursor-hot-spot", |run| {
        let mut w = run.open()?;
        w.step("open-cursor", |w| {
            controls(w)?;
            new_set(w, "Proof pointer")?;
            ensure!(
                w.app.controls.cursor_set().name == "Proof pointer",
                "New set did not keep its name"
            );
            w.gameplay_park()
        });
        let before = w.last.clone();
        let start = w.app.controls.cursor_set().hot;
        let mut mouse = start;
        let mut keys = start;
        w.step("mouse", |w| {
            // The stock cursor is baked around (8, 8). Keep both the click
            // and the subsequent Right nudge within its unclipped range.
            let [l, t, r, b] = w.gameplay_rect(CURSOR)?;
            let x = (r - l) * 12.5 / 128.0;
            let y = (b - t) * 13.5 / 128.0;
            w.click(&format!("{CURSOR}@{x},{y}"))?;
            mouse = w.app.controls.cursor_set().hot;
            ensure!(
                mouse == [[12, 13]; 2] && mouse != start,
                "The linked hot spots did not move to (12, 13): {mouse:?}"
            );
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let [l, t, r, b] = w.gameplay_rect(CURSOR)?;
            w.compare(
                &before,
                [l + 2., t + 2., r - 2., b - 2.],
                [l + 2., t + 2., l + 82., t + 82.],
                true,
            )
        });
        w.step("arrow", |w| {
            w.key(Key::RightArrow)?;
            keys = w.app.controls.cursor_set().hot;
            ensure!(
                keys == [[mouse[0][0] + 1, mouse[0][1]]; 2],
                "Right did not move both linked hot spots one pixel"
            );
            w.shortcut(Key::Z, false)?;
            ensure!(
                w.app.controls.cursor_set().hot == mouse,
                "Undo did not put the hot spot back"
            );
            w.shortcut(Key::Z, true)?;
            ensure!(
                w.app.controls.cursor_set().hot == keys,
                "Redo did not restore the keyboard edit"
            );
            Ok(())
        });
        w.step("save", |w| {
            w.click("###controls-user")?;
            w.click("###menu-controls-user-1")?;
            ensure!(
                w.app.controls.cursor_set().spartan,
                "The pointer was not assigned to Spartan"
            );
            w.shortcut(Key::S, false)?;
            ensure!(
                !w.app.controls.dirty(),
                "Cursor set stayed dirty after Save"
            );
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            controls(w)?;
            w.click(&format!(
                "###controls-cursor-{}",
                content::controls::CURSORS.len()
            ))?;
            ensure!(
                w.app.controls.cursor_set().name == "Proof pointer"
                    && w.app.controls.cursor_set().hot == keys
                    && w.app.controls.cursor_set().spartan,
                "The saved hot spot did not reopen"
            );
            w.gameplay_park()
        });
        w.step("game", |w| w.gameplay_package("Cursors", FILE,
            "Use the Spartan cursor in the runtime menu. Check that the pointer's visible point and click target coincide at rest and pressed.",
            json!([["packages.list", {}], ["game.menu", {}], ["render.capture", {}]])));
        Ok(())
    })
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn headset_cursor_settings() -> Result<()> {
    super::super::walk("headset-cursor-settings", |run| {
        let mut w = run.open()?;
        w.step("open-headset", |w| {
            controls(w)?;
            w.click("###controls-headset")?;
            ensure!(w.app.controls.view == View::Headset, "Headset did not open");
            Ok(())
        });
        let initial = w.app.controls.headset();
        let mut edited = initial;
        w.step("both-eyes", |w| {
            let both = w.app.controls.both;
            w.click("###controls-both")?;
            ensure!(w.app.controls.both != both, "Both eyes did not change");
            ensure!(w.app.controls.headset() == initial, "Both eyes edited the headset settings");
            Ok(())
        });
        w.step("cursor-and-hand", |w| {
            let cursor = usize::from(initial.picture);
            w.click(&format!("###controls-vr-show-{cursor}"))?;
            let mut to = initial;
            to.picture = !initial.picture;
            ensure!(w.app.controls.headset() == to, "The choice did not change just the cursor");
            let hand = usize::from(initial.dominant_left);
            w.click(&format!("###controls-hand-{hand}"))?;
            to.dominant_left = !initial.dominant_left;
            ensure!(w.app.controls.headset() == to, "The choice did not change just the aiming hand");
            edited = to;
            Ok(())
        });
        w.step("undo-redo-save", |w| {
            w.shortcut(Key::Z, false)?;
            let mut cursor_only = edited;
            cursor_only.dominant_left = initial.dominant_left;
            ensure!(w.app.controls.headset() == cursor_only, "Undo also changed the cursor");
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.controls.headset() == initial, "Undo did not restore the headset");
            w.shortcut(Key::Z, true)?;
            w.shortcut(Key::Z, true)?;
            ensure!(w.app.controls.headset() == edited, "Redo did not restore the headset edits");
            w.shortcut(Key::S, false)?;
            ensure!(!w.app.controls.dirty(), "Headset settings stayed dirty after Save");
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            controls(w)?;
            w.click("###controls-headset")?;
            ensure!(w.app.controls.headset() == edited, "Headset settings did not reopen");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn controller_button_set() -> Result<()> {
    let own = content::controls::BUTTONS.len();
    let row = format!("###controls-pad-{own}");
    super::super::walk("controller-button-set", |run| {
        let mut w = run.open()?;
        w.step("open-buttons", |w| {
            controls(w)?;
            w.click("###controls-buttons")?;
            new_set(w, "Proof controller")?;
            ensure!(
                w.app.controls.button_set().name == "Proof controller",
                "New set did not keep its name"
            );
            w.click(&row)?;
            w.gameplay_park()
        });
        let before = w.last.clone();
        w.step("rename-by-mouse", |w| {
            w.gameplay_press(&row, Button::Right)?;
            w.click(&format!("###menu-controls-pad-{own}-rename"))?;
            w.gameplay_text("Arcade test")?;
            w.key(Key::Enter)?;
            ensure!(
                w.app.controls.button_set().name == "Arcade test",
                "Rename did not keep its name"
            );
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let (field, edit) = local_row(w.gameplay_rect(&row)?);
            w.compare(&before, field, edit, true)
        });
        w.step("rename-by-keyboard", |w| {
            w.click(&row)?;
            w.key(Key::F2)?;
            w.gameplay_text("Custom controller")?;
            w.key(Key::Enter)?;
            ensure!(
                w.app.controls.button_set().name == "Custom controller",
                "F2 did not rename the set"
            );
            w.shortcut(Key::Z, false)?;
            ensure!(
                w.app.controls.button_set().name == "Arcade test",
                "Undo did not restore the old name"
            );
            w.shortcut(Key::Z, true)?;
            ensure!(
                w.app.controls.button_set().name == "Custom controller",
                "Redo did not restore the new name"
            );
            Ok(())
        });
        w.step("copy-prompt", |w| {
            w.click(&format!("##controls-tile-{own}-2"))?;
            w.click("###controls-copy")?;
            w.click(&format!("###menu-controls-source-{PLAYSTATION}"))?;
            ensure!(
                w.app.controls.button_set().copied[2].as_deref() == Some("playstation"),
                "The selected control did not take the PlayStation picture"
            );
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::S, false)?;
            ensure!(
                !w.app.controls.dirty(),
                "Button set stayed dirty after Save"
            );
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            controls(w)?;
            w.click("###controls-buttons")?;
            w.click(&row)?;
            let set = w.app.controls.button_set();
            ensure!(
                set.name == "Custom controller"
                    && set.copied[2].as_deref() == Some("playstation")
                    && set
                        .mapping
                        .iter()
                        .enumerate()
                        .all(|(i, &p)| i == usize::from(p)),
                "The saved set or its original bindings did not reopen"
            );
            w.click(&format!("##controls-tile-{own}-2"))?;
            ensure!(
                w.app.controls.unit == 2,
                "Click did not pick the third control"
            );
            w.key(Key::RightArrow)?;
            ensure!(
                w.app.controls.unit == 3,
                "Right did not pick the next control"
            );
            Ok(())
        });
        w.step("game", |w| w.gameplay_package("Buttons", FILE,
            "Bind Custom controller to its physical device. Check that the third prompt uses its PlayStation picture and the original physical button still works.",
            json!([["packages.list", {}], ["render.capture", {}]])));
        Ok(())
    })
}
