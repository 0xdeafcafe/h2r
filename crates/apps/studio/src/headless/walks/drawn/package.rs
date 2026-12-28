//! Packages, the Library, history, captures, extraction and export: the drawn controls no other walk presses.

use anyhow::{Result, ensure};
use dear_imgui_rs::Key;

use super::{walk, workspace};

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
