//! Gameplay documents exercised through the controls they draw.
use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Step, Walk, picture::Rect};
use crate::script::Button;

mod controls;
mod event_squads;
mod events;
mod hud;
mod menus;
mod mixer;
mod playlists;
mod rules;
mod scripts;
mod setup;

pub(super) use hud::tag_view;

const PACKAGE: &str = "scratch";

impl Walk<'_> {
    /// Use the same command as the menu and verify that the pane dismissed.
    fn gameplay_command(&mut self, words: &str) -> Result<()> {
        self.shortcut(Key::P, false)?;
        self.input(Step::Type(format!(">{words}")))?;
        self.key(Key::Enter)?;
        self.input(Step::Wait(3))?;
        ensure!(
            self.h.scene.find("win:###palette").is_err(),
            "command did not run: {words}"
        );
        Ok(())
    }

    fn gameplay_text(&mut self, text: &str) -> Result<()> {
        self.input(Step::Type(text.into()))
    }

    fn gameplay_replace(&mut self, text: &str) -> Result<()> {
        self.gameplay_text_shortcut(Key::A, false)?;
        self.gameplay_text(text)
    }

    fn gameplay_text_shortcut(&mut self, key: Key, shift: bool) -> Result<()> {
        // ImGui text widgets expect Command on macOS and Control elsewhere.
        let modifier = if self.h.ctx.io().config_macosx_behaviors() {
            Key::ModSuper
        } else {
            Key::ModCtrl
        };
        self.h.hold(modifier, true);
        self.h.hold(Key::ModShift, shift);
        let sent = self.key(key);
        self.h.hold(Key::ModShift, false);
        self.h.hold(modifier, false);
        sent?;
        self.input(Step::Wait(3))
    }

    fn gameplay_press(&mut self, item: &str, button: Button) -> Result<()> {
        self.input(Step::Click(item.into(), button))
    }

    fn gameplay_rect(&self, item: &str) -> Result<Rect> {
        Ok(self.h.scene.find(item)?.0)
    }

    fn gameplay_park(&mut self) -> Result<()> {
        self.h.aim("2,2")?;
        self.input(Step::Wait(3))
    }

    fn gameplay_package(
        &self,
        editor: &str,
        artifact: &str,
        expect: &str,
        calls: serde_json::Value,
    ) -> Result<()> {
        let path = super::package_doc::local_dir(&self.app.data_root(), PACKAGE)
            .map_err(|why| anyhow!("{why}"))?;
        ensure!(
            path.join(artifact).is_file(),
            "Save did not write {artifact}"
        );
        self.hand_over(PACKAGE, json!({
            "editor": editor, "package": "packages/scratch", "artifact": artifact,
            "launch": "Start h2 play with the same disc and --data pointing to this game folder.",
            "expect": expect, "calls": calls
        }))
    }
}

/// Compare the edited control and the adjacent static part of its row.
/// The synthetic pointer is parked before sampling either frame.
fn local_row([l, t, r, b]: Rect) -> (Rect, Rect) {
    ([l - 4.0, t - 4.0, r + 4.0, b + 4.0], [l, t, r, b])
}

fn string_error(why: String) -> anyhow::Error {
    anyhow!("{why}")
}

fn drawing(w: &Walk<'_>, name: &str) -> Result<()> {
    w.gameplay_rect(name)
        .with_context(|| format!("{name} is missing from the editor"))?;
    Ok(())
}
