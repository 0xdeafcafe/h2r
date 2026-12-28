//! The drawn controls of Home and Games that the pages' own walks do not
//! press.
use anyhow::{Context as _, ensure};
use dear_imgui_rs::Key;

use super::{Step, Walk, walk, workspace};
use crate::app::shell::LinkPage;

/// home-first.png: with no disc Home asks for it, says what is wrong with a
/// file that is none, and reads the one that is given.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_first_run_asks_for_the_disc() -> anyhow::Result<()> {
    walk("drawn-home-first", |run| {
        let mut app = run.fresh();
        // The folder ick looks for games in, with none in it.
        let games = run.data.path().join("games");
        std::fs::create_dir_all(&games)?;
        app.set_content_folder(games.clone());
        let mut w = run.open_on(app, false)?;
        let say = |w: &mut Walk<'_>, words: &str| -> anyhow::Result<()> {
            w.click("##start-disc")?;
            w.shortcut(Key::A, false)?;
            workspace::text(w, words)
        };
        w.step("no-disc", |w: &mut Walk<'_>| {
            w.until("the look for games", |w| w.app.content().is_some())?;
            workspace::page(w, LinkPage::Home)?;
            w.words("", "Add your Halo 2 disc");
            w.h.scene.find("##start-disc").map(drop)
        });
        w.step("a-file-that-is-no-disc", |w| {
            say(w, &games.join("holiday.iso").display().to_string())?;
            w.key(Key::Enter)?;
            workspace::away(w)?;
            w.words("", "is not a Halo disc");
            ensure!(w.app.source().is_none(), "it opened something");
            Ok(())
        });
        w.step("the-disc-is-read", |w| {
            let disc = w.run.disc.clone();
            say(w, &disc)?;
            // The page while the disc is read, and its Stop.
            w.mid_read = true;
            w.key(Key::Enter)?;
            w.until("the reading", |w| w.app.workspace.extraction().is_some())?;
            w.h.scene.find("###start-disc-cancel").map(drop)
        });
        w.step("stop-keeps-the-disc", |w| {
            w.click("###start-disc-cancel")?;
            w.mid_read = false;
            w.until("the end of the level being read", |w| w.app.workspace.extraction().is_none())?;
            ensure!(w.app.source().is_some(), "the disc went with it");
            Ok(())
        });
        Ok(())
    })
}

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

/// getting-started.png: "Try it: the real editor, on a copy in the Practice
/// package", from the card of a thing that is tried in a level.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_try_from_getting_started_opens_its_level_and_editor() -> anyhow::Result<()> {
    walk("drawn-guide-try", |run| {
        let mut w = run.open()?;
        w.step("try-a-sound", |w: &mut Walk<'_>| {
            w.app.pairing.level_view.enabled = false;
            w.app.open_page("guide").map_err(anyhow::Error::msg)?;
            w.input(Step::Wait(3))?;
            w.click("###guide-make-sound")?;
            w.click("###guide-make-sound-try")?;
            w.until("zanzibar", |w| w.app.loading().is_none() && w.app.loaded_map().is_some_and(|map| map.contains("zanzibar")))?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.practice().saves, "saves go to Practice");
            ensure!(w.app.front_page() != crate::app::shell::Page::Link(LinkPage::Guide), "the editor is in front");
            Ok(())
        });
        Ok(())
    })
}

/// games-states.png, "Looking in a folder": what is there already says so,
/// and Cancel adds nothing.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn a_folder_looked_in_from_games_says_what_is_added_already() -> anyhow::Result<()> {
    walk("drawn-games-look", |run| {
        let mut w = run.open()?;
        w.step("look-in-the-disc-folder", |w: &mut Walk<'_>| {
            w.app.open_page("games").map_err(anyhow::Error::msg)?;
            w.until("the games are listed", |w| w.app.content().is_some())?;
            let disc = w.app.content().and_then(|look| look.scan.sources.first()).context("no disc is listed")?.path.clone();
            // The folder picker is the system's, so its answer is given here.
            w.app.games_look_in(disc.parent().context("the disc is in no folder")?);
            w.until("the folder was looked in", |w| w.app.games_looking().is_none())?;
            let found = w.app.games_found().context("nothing was found")?;
            let at = found.held.iter().position(|held| held.path == disc).context("the disc is not in it")?;
            ensure!(found.held[at].says() == "Added already" && !found.held[at].on);
            w.click("###games-found-cancel")?;
            ensure!(w.app.games_found().is_none());
            Ok(())
        });
        Ok(())
    })
}
