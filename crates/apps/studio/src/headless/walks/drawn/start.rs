//! The drawn controls of Home and Games that the pages' own walks do not
//! press.
use anyhow::{Context as _, ensure};
use dear_imgui_rs::Key;

use super::{Step, Walk, walk, workspace};
use crate::app::shell::LinkPage;

/// home.png: "A row on to the tabs, opens it there".
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_level_of_home_let_go_on_the_tabs_opens() -> anyhow::Result<()> {
    walk("drawn-home-drag", |run| {
        let mut w = run.open()?;
        w.step("leave-a-level", |w: &mut Walk<'_>| {
            workspace::open_level(w, true)?;
            // The headless drop has no window quit callback.
            w.app.note_work_now();
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("drag-the-row", |w| {
            w.shortcut(Key::Key1, false)?;
            workspace::page(w, LinkPage::Home)?;
            w.app.pairing.level_view.enabled = false;
            let id = w.app.work_list().first().context("Home lost the last level")?.id();
            // A search lists every one, the one the page leads with too.
            w.click("##home-find")?;
            workspace::text(w, workspace::LEVEL)?;
            ensure!(w.app.loaded_map().is_none(), "nothing is open before the drag");
            for step in [Step::Hover(format!("###home-was-{id}")), Step::Down, Step::Move("win:##document-tabs".into()), Step::Up, Step::Wait(2)] {
                w.input(step)?;
            }
            workspace::loaded(w)
        });
        Ok(())
    })
}
