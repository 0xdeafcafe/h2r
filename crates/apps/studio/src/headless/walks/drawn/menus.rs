//! The menu bar, Play's menu and the menus at the pointer: the drawn controls no other walk presses.
use anyhow::{Context, ensure};
use dear_imgui_rs::{Key, MouseButton};
use scenario_edit::BlockKind;

use super::{Step, Walk, walk, workspace};
use crate::app::shell::LinkPage;
use crate::app::{Action, Doc};

const FILE: usize = 0;
const GAME: usize = 5;

/// shell-menu.png: a row that can do nothing says why, and what Game has
/// for the next start is kept. No game is started.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_game_menu_sets_the_next_start() -> anyhow::Result<()> {
    walk("drawn-game-menu", |run| {
        let mut w = run.open()?;
        w.step("no-level", |w| {
            workspace::menu(w, GAME, &["take-picture"])?;
            ensure!(!w.app.window_menus.enabled.contains(&crate::app::commands::menu_bar::WindowItem::TakePicture), "a picture of no game");
            w.key(Key::Escape)
        });
        w.step("open-a-level", |w| workspace::open_level(w, false));
        w.step("bots", |w| {
            let bots = |w: &Walk<'_>| w.h.studio.play.play.bots.map_or(0, |b| b.count);
            let was = bots(w);
            let to = if was == 4 { 3 } else { 4 };
            w.click(&format!("##menu-row>###menus-head-{GAME}"))?;
            w.input(Step::Hover("###menu-game-bots".into()))?;
            w.click(&format!("###menu-bots-{to}"))?;
            ensure!(bots(w) == to, "{} bots, not {to}", bots(w));
            Ok(())
        });
        w.step("play-on", |w| {
            w.click(&format!("##menu-row>###menus-head-{GAME}"))?;
            w.input(Step::Hover("###menu-game-play-on".into()))?;
            w.input(Step::Wait(3))?;
            w.h.scene.find("###menu-play-on-here")?;
            w.h.scene.find("###menu-play-on-add").context("no way to link a device")?;
            Ok(())
        });
        w.step("play-on-links-a-device", |w| {
            w.click("###menu-play-on-add")?;
            w.input(Step::Wait(3))?;
            workspace::page(w, LinkPage::Devices)
        });
        w.step("back-to-the-level", |w| w.click("##document-tabs>###document-Map"));
        w.step("play-set-up", |w| {
            workspace::menu(w, GAME, &["play-setup"])?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.dialog_open("play-setup"), "the set-up did not open");
            w.key(Key::Escape)
        });
        w.step("file-menu", |w| {
            w.click(&format!("##menu-row>###menus-head-{FILE}"))?;
            w.key(Key::Escape)
        });
        Ok(())
    })
}

/// Middle click in the middle of the World: the menu at the pointer.
fn at_the_pointer(w: &mut Walk<'_>) -> anyhow::Result<()> {
    let [l, t, r, b] = w.view()?;
    w.h.aim(&format!("{},{}", ((l + r) / 2.).round(), ((t + b) / 2.).round()))?;
    w.input(Step::Wait(2))?;
    w.h.button(MouseButton::Middle, true);
    w.input(Step::Wait(2))?;
    w.h.button(MouseButton::Middle, false);
    w.input(Step::Wait(2))
}

/// shell-menu.png, the menu on an object: what it is swapped for is one
/// step that Undo and Redo take, Copy copies, and its tag opens.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_menu_on_an_object_acts_on_it() -> anyhow::Result<()> {
    const KIND: BlockKind = BlockKind::Scenery;
    walk("drawn-object-menu", |run| {
        let mut w = run.open()?;
        w.level(workspace::LEVEL);
        w.step("swap-undo-redo", |w| {
            let made_of = |w: &Walk<'_>| w.app.session.scenario().and_then(|s| s.object_tag(KIND, 0));
            let was = made_of(w).context("the level has no scenery")?;
            let to = w.app.session.scenario().context("no level")?.block(KIND).palette.iter()
                .position(|tag| !tag.is_none() && *tag != was).context("only one kind of scenery")?;
            w.app.dispatch(Action::Select(Some((KIND, 0))));
            at_the_pointer(w)?;
            w.input(Step::Hover("###menu-pie-swap".into()))?;
            w.reveal("pie-swap-rows", &format!("###menu-swap-{to}"))?;
            w.click(&format!("###menu-swap-{to}"))?;
            w.input(Step::Wait(3))?;
            let now = made_of(w).context("it is gone")?;
            ensure!(now != was, "it is still what it was");
            w.shortcut(Key::Z, false)?;
            ensure!(made_of(w) == Some(was), "Undo did not put it back");
            w.shortcut(Key::Z, true)?;
            ensure!(made_of(w) == Some(now), "Redo did not swap it again");
            w.shortcut(Key::Z, false)
        });
        w.step("copy", |w| {
            w.app.dispatch(Action::Select(Some((KIND, 0))));
            at_the_pointer(w)?;
            w.click("###pie-copy")?;
            ensure!(w.app.clip().is_some(), "nothing was copied");
            Ok(())
        });
        w.step("open-its-tag", |w| {
            let tag = w.app.session.scenario().and_then(|s| s.object_tag(KIND, 0)).context("no scenery")?;
            at_the_pointer(w)?;
            w.click("###menu-pie-open")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.front_doc() == Some(Doc::Tag(tag.id)), "in front: {:?}", w.app.front_doc());
            Ok(())
        });
        Ok(())
    })
}
