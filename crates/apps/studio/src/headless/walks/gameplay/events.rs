//! The event list, inspector and saved script must describe the same event.
use super::*;
use crate::app::{Doc, events::words, world_tool::WorldTool};

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn set_event_delay() -> Result<()> {
    super::super::walk("event-delay", |run| {
        let mut w = run.open()?;
        w.level("coagulation");
        w.step("add", |w| {
            w.key(Key::J)?;
            ensure!(w.app.world_tool() == WorldTool::Event);
            w.click("pane-world-event>###event-none")?;
            w.click("pane-world-events>##event-new")?;
            w.gameplay_text("hall_ambush")?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            w.click("pane-world-events>###event-0")?;
            let now = w.app.events_now();
            ensure!(now.list.events.len() == 1 && now.list.events[0].name == "hall_ambush");
            ensure!(w.app.events.selected == Some(0));
            Ok(())
        });
        let before = w.app.events_now().list.events.clone();
        let mut after = before.clone();
        after.first_mut().context("missing event")?.delay = words::ticks(2.0);
        ensure!(after != before);
        w.step("delay", |w| {
            w.reveal("##event-form", "##event-after-press")?;
            w.click("##event-form>##event-after-press")?;
            w.gameplay_text("2")?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.events_now().list.events == after, "delay changed something else");
            w.shortcut(Key::Z, false)?;
            ensure!(w.app.events_now().list.events == before);
            w.shortcut(Key::Z, true)?;
            ensure!(w.app.events_now().list.events == after);
            Ok(())
        });
        let name = w.app.rules.display_name();
        let saved = w.app.rules.text.clone();
        w.step("save", |w| {
            w.click("pane-world-events>##events-page")?;
            ensure!(w.app.front_doc() == Some(Doc::Rules));
            w.shortcut(Key::S, false)?;
            ensure!(!w.app.rules.dirty() && w.app.rules.path.is_some());
            Ok(())
        });
        drop(w);
        let mut w = run.open()?;
        w.level("coagulation");
        w.step("reopen", |w| {
            w.gameplay_command("Game types")?;
            w.click("##content-search")?;
            w.gameplay_text(&name)?;
            let row = w.app.game_content_rows().into_iter()
                .find(|row| row.title == name).context("missing saved event script")?;
            w.gameplay_press(&format!("###content-row-{}", row.id), Button::Double)?;
            ensure!(w.app.rules.text == saved);
            ensure!(w.app.events_now().list.events == after);
            Ok(())
        });
        w.step("game", |w| {
            let path = w.app.rules.path.as_ref().context("no saved script")?;
            let dir = super::super::package_doc::local_dir(&w.app.data_root(), PACKAGE)
                .map_err(|why| anyhow!("{why}"))?;
            let file = path.strip_prefix(dir)?.to_str().context("non-UTF-8 script path")?;
            w.gameplay_package("Events", file, "Start the edited game type on Coagulation. Check that hall_ambush appears two seconds after round start.",
                json!([["packages.list", {}], ["rules.state", {}]]))
        });
        Ok(())
    })
}
