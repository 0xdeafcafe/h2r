use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use hopper_edit::model::EditHopper;
use serde_json::json;

use super::{Walk, local_row};
use crate::app::Doc;
use crate::app::live_account::tests::serving;

const FILE: &str = "playlists/multiplayer_hopper.dat";

fn playlist<'a>(w: &'a Walk<'_>) -> Result<&'a EditHopper> {
    w.app
        .hoppers
        .hoppers()
        .and_then(|lists| lists.first())
        .context("No first playlist")
}

fn playlists(w: &mut Walk<'_>) -> Result<()> {
    w.gameplay_command("Playlists")?;
    ensure!(
        w.app.front_doc() == Some(Doc::Playlists),
        "Playlists did not open"
    );
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn playlist_rotation() -> Result<()> {
    super::super::walk("playlist-rotation", |run| {
        let mut w = run.open()?;
        let (live, _) = serving();
        w.app.live_account = live;
        w.step("lineup", |w| {
            playlists(w)?;
            w.click("###playlist-from-lineup")?;
            ensure!(
                playlist(w)?.title == "Rumble Pit",
                "Unexpected first playlist"
            );
            w.click("###playlist-0")?;
            w.gameplay_park()
        });
        let before = w.last.clone();
        let count = playlist(&w).map(|p| p.records.len());
        let starting = || {
            count
                .as_ref()
                .copied()
                .map_err(|err| anyhow::anyhow!("{err}"))
        };
        let mut added = None;
        let mut map = None;
        w.step("add-by-mouse", |w| {
            w.click("##playlist-add")?;
            w.gameplay_text("Lockout")?;
            let (id, _) = hopper_edit::map_variants::levels()
                .find(|(_, name)| *name == "Lockout")
                .context("No disc ID for Lockout")?;
            w.click(&format!("###playlist-add-level-{id}"))?;
            w.key(Key::Escape)?;
            let p = playlist(w)?;
            ensure!(
                p.records.len() == starting()? + 1 && p.records.last().is_some_and(|r| r.id == id),
                "Lockout was not added to Rumble Pit"
            );
            added = p.records.last().map(|r| r.key);
            map = Some(id);
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let (field, edit) = local_row(w.gameplay_rect("###playlist-0")?);
            w.compare(&before, field, edit, true)
        });
        w.step("take-out-by-keyboard", |w| {
            let key = added.context("No added playlist entry")?;
            w.click(&format!("screen-playlists>###playlist-entry-{key}"))?;
            w.key(Key::Delete)?;
            ensure!(
                playlist(w)?.records.len() == starting()?,
                "Delete did not take out the added map"
            );
            ensure!(
                playlist(w)?.records.iter().all(|r| Some(r.key) != added),
                "Delete took out a different map"
            );
            Ok(())
        });
        w.step("undo-redo-save", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                playlist(w)?
                    .records
                    .last()
                    .is_some_and(|r| Some(r.key) == added),
                "Undo did not restore the added map"
            );
            w.shortcut(Key::Z, true)?;
            ensure!(
                playlist(w)?.records.len() == starting()?,
                "Redo did not take it out again"
            );
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::S, false)?;
            ensure!(
                w.app.hoppers.path().is_some_and(|p| p.is_file()),
                "Save did not write the playlist"
            );
            Ok(())
        });
        let saved = w
            .app
            .hoppers
            .path()
            .context("No saved file to reopen")?
            .to_owned();
        drop(w);

        let mut w = run.open()?;
        let (live, _) = serving();
        w.app.live_account = live;
        w.step("reopen", |w| {
            w.shortcut(Key::P, false)?;
            w.gameplay_text(">doc.open")?;
            w.key(Key::Enter)?;
            w.until("Open form", |w| w.h.scene.find("##arg-playlists").is_ok())?;
            w.click("##arg-playlists")?;
            w.gameplay_text(saved.to_str().context("Non-UTF-8 playlist path")?)?;
            w.click("###command-pane-run")?;
            ensure!(
                w.app.front_doc() == Some(Doc::Playlists),
                "The saved file did not open Playlists"
            );
            ensure!(
                playlist(w)?.records.len() == starting()? + 1
                    && playlist(w)?
                        .records
                        .last()
                        .is_some_and(|entry| Some(entry.id) == map),
                "Saved rotation did not reopen"
            );
            Ok(())
        });
        w.step("game", |w| w.gameplay_package("Playlists", FILE,
            "On an isolated Live service, serve the saved rotation. Check that Rumble Pit includes its additional Lockout entry.",
            json!([["packages.list", {}]])));
        Ok(())
    })
}
