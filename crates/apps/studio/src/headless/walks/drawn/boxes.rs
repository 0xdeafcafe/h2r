//! dialogs.png and package-share.png: the boxes that ask, opened, answered
//! and photographed, and the package page with things in it. What a package
//! holds is this program's own test data, and Live is a stand-in.
use anyhow::{Context as _, ensure};
use dear_imgui_rs::Key;
use scenario_edit::BlockKind;

use super::{Step, Walk, walk, workspace};
use crate::app::changes_rows::RowKey;
use crate::app::graph::tests::Temp;
use crate::app::live_account::tests::admin;
use crate::app::package_share::tests::{EDIT_ITEM, package};
use crate::app::patch_store::SCRATCH;
use crate::app::shell::{Doc, Page};
use crate::app::{Action, App};
use crate::headless::package_shots::changes_app;

const MOVE: &str = "win:###changes-moving";
const PICKER: &str = "win:###edit-target";
const TAKEN: &str = "There is a package called that already";

/// Open the package saves go to, from Saves to in the toolbar.
fn open_the_working_package(w: &mut Walk<'_>) -> anyhow::Result<()> {
    w.click("##studio-bar>###bar-writes")?;
    w.click("###menu-writes-changes")?;
    w.input(Step::Wait(4))?;
    ensure!(w.app.front_page() == Page::Doc(Doc::Package), "in front: {:?}", w.app.front_page());
    Ok(())
}

/// Press the card of the thing whose first change is `row`, then M.
fn ask_to_move(w: &mut Walk<'_>, row: &str) -> anyhow::Result<()> {
    let key = RowKey::parse(row);
    let at = w.app.past.holds.things().iter().position(|thing| thing.keys.first() == Some(&key));
    w.click(&format!("changes-cards>###changes-card-{}", at.with_context(|| format!("nothing is changed by {row}"))?))?;
    w.input(Step::Wait(3))?;
    w.key(Key::M)?;
    w.input(Step::Wait(4))?;
    w.h.scene.find(MOVE).map(drop)
}

fn retype(w: &mut Walk<'_>, field: &str, words: &str) -> anyhow::Result<()> {
    w.click(field)?;
    w.shortcut(Key::A, false)?;
    workspace::text(w, words)
}

fn changes_of(w: &Walk<'_>, id: &str) -> usize {
    w.app.package_summaries().iter().find(|s| s.id == id).map_or(0, |s| s.changes)
}

/// dialogs.png, "Pick one", "Pick one, a new one" and "Something wrong".
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn changes_move_to_a_package_or_to_a_new_one() -> anyhow::Result<()> {
    walk("drawn-move-boxes", |run| {
        let data = Temp::new("drawn-move-boxes");
        let mut w = run.open_on(changes_app(&data), false)?;
        w.step("a-package-with-things", |w| {
            w.input(Step::Wait(5))?;
            open_the_working_package(w)?;
            w.click(&format!("changes-packs>##changes-pack-{SCRATCH}"))?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.changes_package() == SCRATCH, "shown: {}", w.app.changes_package());
            Ok(())
        });
        w.step("move-asks-where", |w| {
            ask_to_move(w, "p-0001")?;
            w.words("###changes-moving", "2 changes");
            w.click("##changes-move-to-lockout-night")
        });
        w.step("moved", |w| {
            w.click("##changes-move-ok")?;
            w.input(Step::Wait(3))?;
            ensure!(w.h.scene.find(MOVE).is_err(), "the box stayed");
            let there = w.app.patches_read("lockout-night").map_err(anyhow::Error::msg)?.len();
            ensure!(there == 2, "{there} changes went");
            Ok(())
        });
        w.step("a-new-package-in-the-row", |w| {
            ask_to_move(w, "item:rules/slayer_pro.rules")?;
            w.click("##changes-move-new")?;
            w.input(Step::Wait(3))?;
            w.h.scene.find("##changes-move-name").map(drop)
        });
        w.step("a-name-that-is-taken", |w| {
            retype(w, "##changes-move-name", "Reach BR")?;
            // Leaving the field is what checks the name.
            w.click("##changes-move-find")?;
            w.input(Step::Wait(3))?;
            w.words("###changes-moving", TAKEN);
            w.click("##changes-move-ok")?;
            w.h.scene.find(MOVE).context("Move took a name that is taken").map(drop)
        });
        w.step("moved-to-the-new-one", |w| {
            if w.h.scene.find("##changes-move-name").is_err() {
                w.click("##changes-move-new")?;
                w.input(Step::Wait(3))?;
            }
            retype(w, "##changes-move-name", "Night rifles")?;
            w.click("##changes-move-ok")?;
            w.input(Step::Wait(4))?;
            ensure!(w.h.scene.find(MOVE).is_err(), "the box stayed");
            ensure!(changes_of(w, "night-rifles") > 0, "the new package is empty");
            Ok(())
        });
        w.step("saves-to-a-taken-name", |w| {
            w.click("##studio-bar>###bar-writes")?;
            w.click("###menu-writes-new")?;
            w.input(Step::Wait(4))?;
            w.h.scene.find(PICKER)?;
            retype(w, "##edit-target-name", "Lockout night")?;
            w.click("##edit-target-find")?;
            w.input(Step::Wait(3))?;
            w.words("###edit-target", TAKEN);
            Ok(())
        });
        w.step("cancel-keeps-the-package", |w| {
            w.click("##edit-target-cancel")?;
            w.input(Step::Wait(3))?;
            ensure!(w.h.scene.find(PICKER).is_err(), "Cancel left the box");
            ensure!(w.app.edit_target().as_deref() == Some("br"), "saves go to {:?}", w.app.edit_target());
            Ok(())
        });
        Ok(())
    })
}

/// dialogs.png, "Ask": Cancel keeps the level and its change, Don't save
/// closes it.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn closing_an_unsaved_level_asks() -> anyhow::Result<()> {
    walk("drawn-close-unsaved", |run| {
        let mut w = run.open()?;
        w.step("change-a-level", |w| {
            workspace::open_level(w, false)?;
            w.app.dispatch(Action::Select(Some((BlockKind::Scenery, 0))));
            workspace::focus_page(w)?;
            w.shortcut(Key::D, false)?;
            ensure!(w.app.session.is_dirty(), "Cmd+D changed nothing");
            Ok(())
        });
        w.step("close-asks", |w| {
            w.click("##document-tabs>##document-Map-Close")?;
            w.input(Step::Wait(4))?;
            ensure!(w.app.pending().is_some(), "it closed without a question");
            w.words("", "has changes that aren\u{2019}t saved");
            w.h.scene.find("Don\u{2019}t save").map(drop)
        });
        w.step("cancel-goes-back", |w| {
            w.click("Cancel")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.pending().is_none(), "the question is still up");
            ensure!(w.app.loaded_map() == Some(workspace::LEVEL) && w.app.session.is_dirty(), "the level or its change went");
            Ok(())
        });
        w.step("do-not-save-closes", |w| {
            w.click("##document-tabs>##document-Map-Close")?;
            w.input(Step::Wait(4))?;
            w.click("Don\u{2019}t save")?;
            w.until("the level to close", |w| w.app.pending().is_none() && w.app.loaded_map().is_none())
        });
        Ok(())
    })
}

/// package-share.png and package-share-blocked.png. Live is a stand-in: no
/// step of this leaves the computer.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn sharing_says_what_stops_it_and_then_shares() -> anyhow::Result<()> {
    const SHARE: &str = "pane-package-sharing>###package-share";
    walk("drawn-package-share", |run| {
        let data = run.data.path().join("data");
        package(&data, "", EDIT_ITEM);
        let mut app: App = run.fresh();
        let mut signed_out = admin();
        signed_out.sign_out().map_err(anyhow::Error::msg)?;
        app.live_account = signed_out;
        let mut w = run.open_on(app, false)?;
        w.step("a-package-with-things", |w| {
            w.input(Step::Wait(5))?;
            w.click("##studio-bar>###bar-writes")?;
            w.click("###menu-writes-mine")?;
            w.input(Step::Wait(3))?;
            open_the_working_package(w)?;
            w.click("tools-package>##changes-view-2")?;
            w.input(Step::Wait(3))?;
            w.h.scene.find("screen-package>###package-item-0").map(drop)
        });
        w.step("sharing-is-blocked", |w| {
            w.click("tools-package>##changes-view-3")?;
            w.until("the check", |w| w.h.scene.find(SHARE).is_ok())?;
            w.words("package-sharing", "Before you can share");
            w.words("package-sharing", "Nothing will be sent until this is fixed.");
            w.click(SHARE)?;
            w.input(Step::Wait(3))?;
            ensure!(!w.app.live_account.busy() && w.app.live_account.shared.is_none(), "a press that is off sent something");
            Ok(())
        });
        w.step("ready-to-share", |w| {
            w.app.live_account = admin();
            w.until("the stand-in's list", |w| !w.app.live_account.busy() && !crate::probe::says("package-sharing", "Before you can share"))?;
            w.words("package-sharing", "Everyone on Live");
            w.h.scene.find(SHARE).map(drop)
        });
        w.step("shared", |w| {
            w.click(SHARE)?;
            w.until("the stand-in's answer", |w| w.app.live_account.shared.is_some() && !w.app.live_account.busy())?;
            let (_, how) = w.app.live_account.shared.clone().context("nothing was shared")?;
            how.map(drop).map_err(anyhow::Error::msg)
        });
        Ok(())
    })
}
