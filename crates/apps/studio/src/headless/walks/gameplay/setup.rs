use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Walk, local_row};
use crate::app::Doc;
use crate::script::Button;

const IRON: &str = "###skull-card-iron";

fn skulls(w: &mut Walk<'_>) -> Result<()> {
    w.gameplay_command("Skulls")?;
    ensure!(
        w.app.front_doc() == Some(Doc::Skulls),
        "Skulls did not open"
    );
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn skull_set_membership() -> Result<()> {
    super::super::walk("skull-set-membership", |run| {
        let mut w = run.open()?;
        w.step("open", |w| {
            skulls(w)?;
            w.click(IRON)?;
            w.gameplay_park()
        });
        let before = w.last.clone();
        w.step("mouse", |w| {
            w.click("pane-skulls-about>###skull-on")?;
            ensure!(
                w.app
                    .game_setup
                    .skulls
                    .set
                    .on
                    .iter()
                    .any(|key| key == "iron"),
                "Iron stayed off"
            );
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let (field, edit) = local_row(w.gameplay_rect(IRON)?);
            w.compare(&before, field, edit, true)
        });
        w.step("space", |w| {
            w.click(IRON)?;
            w.key(Key::Space)?;
            ensure!(
                w.app.game_setup.skulls.set.on.is_empty(),
                "Space did not remove Iron"
            );
            Ok(())
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            ensure!(
                w.app.game_setup.skulls.set.on == ["iron"],
                "Undo did not restore Iron"
            );
            Ok(())
        });
        w.step("redo", |w| {
            w.shortcut(Key::Z, true)?;
            ensure!(
                w.app.game_setup.skulls.set.on.is_empty(),
                "Redo did not remove Iron"
            );
            Ok(())
        });
        w.step("save", |w| {
            w.shortcut(Key::Z, false)?;
            w.shortcut(Key::S, false)?;
            ensure!(!w.app.game_setup.skulls.dirty(), "Skull set stayed dirty");
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            skulls(w)?;
            w.click("###skull-set-0")?;
            ensure!(
                w.app.game_setup.skulls.set.on == ["iron"],
                "Saved set did not restore Iron"
            );
            w.gameplay_park()
        });
        w.step("game", |w| {
            let source = w
                .app
                .game_setup
                .skulls
                .source
                .as_ref()
                .context("no saved skull set")?;
            w.gameplay_package(
                "Skulls",
                &source.path,
                "Select the saved set for a campaign. Iron is its only active skull.",
                json!([
                    ["packages.list", {}],
                    ["game.menu", {}],
                    ["render.capture", {}]
                ]),
            )
        });
        Ok(())
    })
}

fn campaigns(w: &mut Walk<'_>) -> Result<()> {
    w.gameplay_command("Campaigns")?;
    ensure!(
        w.app.front_doc() == Some(Doc::Campaigns),
        "Campaigns did not open"
    );
    Ok(())
}

fn mission_order(w: &Walk<'_>, order: &[&str]) -> Result<()> {
    let missions: Vec<_> = w
        .app
        .game_setup
        .campaign
        .missions
        .iter()
        .map(|m| m.map.as_str())
        .collect();
    ensure!(
        missions == order,
        "Mission order was {missions:?}, expected {order:?}"
    );
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn campaign_missions_from_disc() -> Result<()> {
    const STATION: &str = "01b_spacestation";
    const CITY: &str = "03a_oldmombasa";
    super::super::walk("campaign-missions-from-disc", |run| {
        let mut w = run.open()?;
        w.step("open", |w| {
            campaigns(w)?;
            w.click("##campaign-add")?;
            w.gameplay_text(STATION)?;
            w.click("###campaign-level-halo2-01b_spacestation")?;
            mission_order(w, &[STATION])
        });
        w.step("add-by-keyboard", |w| {
            // Give the selected mission's list the keyboard before N.
            w.click("###mission-01b_spacestation")?;
            w.key(Key::N)?;
            w.gameplay_replace(CITY)?;
            w.key(Key::Enter)?;
            mission_order(w, &[STATION, CITY])
        });
        w.step("before-reorder", |w| {
            w.click("###mission-03a_oldmombasa")?;
            w.gameplay_park()
        });
        let before = w.last.clone();
        w.step("reorder", |w| {
            w.h.hold(Key::ModAlt, true);
            let sent = w.key(Key::UpArrow);
            w.h.hold(Key::ModAlt, false);
            sent?;
            mission_order(w, &[CITY, STATION])
        });
        w.step("picture", |w| {
            let top = w.gameplay_rect("###mission-03a_oldmombasa")?;
            let next = w.gameplay_rect("###mission-01b_spacestation")?;
            let (field, edit) = local_row([top[0], top[1], top[2], next[3]]);
            w.compare(&before, field, edit, true)
        });
        w.step("undo", |w| {
            w.shortcut(Key::Z, false)?;
            mission_order(w, &[STATION, CITY])
        });
        w.step("redo-save", |w| {
            w.shortcut(Key::Z, true)?;
            mission_order(w, &[CITY, STATION])?;
            w.shortcut(Key::S, false)?;
            ensure!(
                !w.app.game_setup.campaign.dirty(),
                "Campaign stayed dirty after Save"
            );
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            campaigns(w)?;
            w.click("###campaign-0")?;
            mission_order(w, &[CITY, STATION])
        });
        w.step("game", |w| {
            let (_, path) = w.app.game_setup.campaign.source.as_ref().context("no saved campaign")?;
            w.gameplay_package("Campaigns", path, "The campaign lists Outskirts first and Cairo Station second. Start it and verify the first level.", json!([
                ["packages.list", {}], ["game.menu", {}], ["session.status", {}], ["campaign.route", {}]
            ]))
        });
        Ok(())
    })
}
