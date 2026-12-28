//! The Getting ready tab over pretend work, with no disc: how fast it goes,
//! a pause, and one kind put in front.

use anyhow::{Result, ensure};

use super::workspace::{away, page};
use super::{Walk, walk_bare};
use crate::app::ready_work::Kind;
use crate::app::shell::LinkPage;

const ROWS: [(Kind, u64, u64, &str); 7] = [
    (Kind::Disc, 27, 27, ""),
    (Kind::Tags, 27, 27, ""),
    (Kind::Palettes, 21, 40, "Zanzibar"),
    (Kind::Pictures, 0, 0, ""),
    (Kind::Plans, 3, 24, "Lockout"),
    (Kind::Pieces, 2, 24, "Headlong"),
    (Kind::Structures, 0, 6, ""),
];

fn front(w: &Walk<'_>) -> Option<String> {
    w.app.ready_work.rows().into_iter().next().map(|row| row.key)
}

#[test]
#[ignore = "draws pictures"]
fn getting_ready_is_paused_and_put_in_front() -> Result<()> {
    walk_bare("getting-ready", |run| {
        let mut w = run.start(false)?;
        w.step("under-way", |w| {
            w.app.ready_work.hold(&ROWS);
            w.app.show_getting_ready();
            away(w)?;
            page(w, LinkPage::GettingReady)?;
            ensure!(front(w).as_deref() == Some("palettes"), "the first is {:?}", front(w));
            Ok(())
        });
        w.step("paused", |w| {
            w.click("###ready-pause")?;
            away(w)?;
            ensure!(w.app.ready_work.is_paused() && w.app.ready_work.line() == "Paused", "it is not paused");
            Ok(())
        });
        w.step("goes-on", |w| {
            w.click("###ready-pause")?;
            away(w)?;
            ensure!(!w.app.ready_work.is_paused(), "it does not go on");
            Ok(())
        });
        w.step("pieces-first", |w| {
            w.click("###ready-first-building-pieces")?;
            away(w)?;
            ensure!(front(w).as_deref() == Some("building-pieces"), "the first is {:?}", front(w));
            Ok(())
        });
        w.step("setting", |w| {
            w.app.open_page("settings").map_err(anyhow::Error::msg)?;
            away(w)?;
            // General is folded until it is gone to.
            w.click("##settings-section-general")?;
            away(w)?;
            w.click("###settings-ready-show")?;
            away(w)?;
            page(w, LinkPage::GettingReady)
        });
        Ok(())
    })
}
