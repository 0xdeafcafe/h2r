//! Packages, the Library, history, captures, extraction and export: the drawn controls no other walk presses.

use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;

use super::{Step, Walk, walk, workspace};
use crate::app::shell::LinkPage;
use crate::asset_maker::Route;
use crate::script::Button;

/// The toolbar's On switch, and the listing's words that only Sharing shows.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn package_switches_off_and_keeps_its_listing() -> Result<()> {
    const WORDS: &str = "Race around the platforms.";
    const RELEASE: &str = "1.2";
    walk("drawn-package", |run| {
        let mut w = run.open()?;
        w.step("switch-off-and-on", |w| {
            workspace::make_package(w, false)?;
            workspace::package_page(w)?;
            w.click("tools-package>##package-on")?;
            w.until("off", |w| w.app.package_document.read.as_ref().is_some_and(|p| p["on"] == false))?;
            w.click("tools-package>##package-on")?;
            w.until("on", |w| w.app.package_document.read.as_ref().is_some_and(|p| p["on"] == true))
        });
        w.step("write-the-listing", |w| {
            w.click("###changes-view-3")?;
            w.click("##package-listing>##package-description")?;
            workspace::text(w, WORDS)?;
            w.key(Key::Enter)?;
            w.until("description", |w| w.app.package_document.read.as_ref().is_some_and(|p| p["package"]["description"] == WORDS))?;
            w.click("##package-listing>##package-credit-release")?;
            workspace::text(w, RELEASE)?;
            w.key(Key::Enter)?;
            w.until("release", |w| w.app.package_document.read.as_ref().is_some_and(|p| p["credit"]["release"] == RELEASE))
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            workspace::package_page(w)?;
            let read = w.app.package_document.read.as_ref();
            ensure!(read.is_some_and(|p| p["on"] == true && p["package"]["description"] == WORDS && p["credit"]["release"] == RELEASE), "the listing was not kept");
            Ok(())
        });
        Ok(())
    })
}

/// The name of the item whose words begin with `words`, for a press.
fn named(w: &Walk<'_>, words: &str) -> Result<String> {
    let item = w.h.scene.items.iter().find(|item| item.label.starts_with(words)).with_context(|| format!("{words:?} is not drawn"))?;
    Ok(item.label[item.label.find("##").unwrap_or(0)..].to_owned())
}

/// The search, a day's heading, the row menu and the way back to now.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn history_searches_folds_and_looks_back() -> Result<()> {
    const FIRST: &str = "Save point: Before the ramps";
    const SECOND: &str = "Save point: Before the lights";
    walk("drawn-history", |run| {
        let mut w = run.open()?;
        w.step("two-save-points", |w| {
            workspace::open_level(w, false)?;
            workspace::command(w, ">History")?;
            w.until("History", |w| w.app.past.book.is_some())?;
            for words in ["Before the ramps", "Before the lights"] {
                workspace::focus_page(w)?;
                w.key(Key::S)?;
                w.until("save point name", |w| w.h.scene.find("##history-words").is_ok())?;
                workspace::text(w, words)?;
                w.key(Key::Enter)?;
                w.until(words, |w| named(w, &format!("Save point: {words}")).is_ok())?;
            }
            Ok(())
        });
        w.step("search", |w| {
            w.click("##history-find")?;
            workspace::text(w, "ramps")?;
            w.until("one save point", |w| named(w, FIRST).is_ok() && named(w, SECOND).is_err())?;
            w.shortcut(Key::A, false)?;
            w.key(Key::Backspace)?;
            w.until("both again", |w| named(w, FIRST).is_ok() && named(w, SECOND).is_ok())
        });
        w.step("fold-the-day", |w| {
            let day = w.h.scene.items.iter().find_map(|item| item.label.split_once("###history-day-")).map(|(_, id)| format!("###history-day-{id}"));
            let day = day.context("no day is drawn")?;
            w.click(&day)?;
            ensure!(named(w, FIRST).is_err(), "the day did not fold");
            w.click(&day)?;
            named(w, FIRST).map(drop)
        });
        w.step("look-back-and-return", |w| {
            let first = named(w, FIRST)?;
            w.input(Step::Click(first, Button::Right))?;
            w.click("###menu-history-row-look")?;
            w.until("then", |w| w.app.past.page.then.is_some())?;
            w.click("###history-now")?;
            w.until("now", |w| w.app.past.page.then.is_none())
        });
        Ok(())
    })
}

/// The two views of the changes, and the way to the package's own history.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn package_shelf_changes_view_and_opens_its_history() -> Result<()> {
    walk("drawn-package-shelf", |run| {
        let mut w = run.open()?;
        w.step("list-and-pictures", |w| {
            workspace::make_package(w, false)?;
            workspace::package_page(w)?;
            w.click("##changes-list")?;
            ensure!(w.app.changes_page.list, "the list did not open");
            w.click("##changes-cards-view")?;
            ensure!(!w.app.changes_page.list, "the pictures did not come back");
            Ok(())
        });
        w.step("its-history", |w| {
            w.click("###changes-past")?;
            workspace::page(w, LinkPage::History)?;
            ensure!(w.app.past.page.package_id.as_deref() == Some(workspace::PACKAGE), "History is of another package");
            Ok(())
        });
        Ok(())
    })
}

/// Every way to start in Make, and the kinds beside them.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn make_goes_from_one_start_to_another() -> Result<()> {
    walk("drawn-make", |run| {
        let mut w = run.open()?;
        w.step("from-code", |w| {
            workspace::open_level(w, false)?;
            workspace::command(w, ">New picture or sound from code")?;
            workspace::page(w, LinkPage::Make)?;
            ensure!(w.app.maker.ui.route == Route::Code, "From code did not open");
            Ok(())
        });
        for (step, id, route) in [
            ("like-another", "###maker-view-3", Route::Like),
            ("from-a-file", "###maker-view-1", Route::File),
        ] {
            w.step(step, |w| {
                if w.h.scene.find(id).is_err() {
                    w.click("###maker-view")?;
                }
                w.click(id)?;
                ensure!(w.app.maker.ui.route == route, "{step} did not open");
                Ok(())
            });
        }
        w.step("sound", |w| {
            w.click("###maker-kind-sound")?;
            ensure!(w.app.maker.ui.route == Route::Other, "Sound did not open");
            w.h.scene.find("###maker-route-new-sound-file").map(drop)
        });
        Ok(())
    })
}
