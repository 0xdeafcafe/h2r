//! Skill counts an event's squads in the picture, and Save on the level
//! keeps the events, which open with the level again.
use super::*;
use crate::app::{Doc, events::EventAction, world_tool::WorldTool};
use scenario_edit::encounters::Skill;

const LEVEL: &str = "03a_oldmombasa";

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn count_squads_and_save_events_with_the_level() -> Result<()> {
    super::super::walk("event-squads", |run| {
        let mut w = run.open()?;
        w.level(LEVEL);
        // A squad that comes out larger on Legendary, which a script can name.
        let squads = &w.app.session.encounters().context("no squads")?.now.squads;
        let (squad, name, counts) = squads.iter().enumerate().find_map(|(i, s)| {
            let counts = Skill::ALL.map(|skill| s.count(skill));
            let only = squads.iter().filter(|other| other.name() == s.name()).count() == 1;
            (only && !s.starts.is_empty() && counts[1] > 0 && counts[3] > counts[1]).then(|| (i, s.name(), counts))
        }).context("no squad grows with the skill")?;
        w.step("add", |w| {
            w.key(Key::J)?;
            ensure!(w.app.world_tool() == WorldTool::Event);
            w.click("pane-world-event>###event-none")?;
            w.click("pane-world-events>##event-new")?;
            w.gameplay_text("ambush")?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            w.click("pane-world-events>###event-0")?;
            w.app.event_apply(EventAction::Squad(squad)).map_err(|why| anyhow!("{}", why.message()))?;
            ensure!(w.app.event_squads() == [(squad, name.clone(), counts[1])], "{:?}", w.app.event_squads());
            Ok(())
        });
        w.step("skill", |w| {
            w.click("tools-world>###event-skill")?;
            w.click("###menu-event-skill-3")?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.events.skill == Skill::Legendary);
            ensure!(w.app.event_squads() == [(squad, name.clone(), counts[3])], "{:?}", w.app.event_squads());
            let at = w.app.session.encounters().and_then(|e| e.now.squads[squad].starts.first().map(|s| scenario_edit::encounters::start_position(s)))
                .context("the squad stands nowhere")?;
            w.look([at[0], at[1] - 5., at[2] + 4.], at)?;
            w.input(Step::Wait(3))?;
            w.words("screen-world", &name);
            w.gameplay_park()
        });
        let events = w.app.events_now().list.events.clone();
        w.step("save-the-level", |w| {
            ensure!(w.app.front_doc() == Some(Doc::Map), "the level is not in front");
            ensure!(w.app.doc_dirty(Doc::Map) && w.app.events_unsaved(), "the level does not count its events");
            w.shortcut(Key::S, false)?;
            w.until("saved level", |w| !w.app.saves.busy())?;
            ensure!(!w.app.events_unsaved() && !w.app.doc_dirty(Doc::Map), "{:?}", w.app.status());
            ensure!(w.app.rules.path.is_some(), "the events went nowhere: {:?}", w.app.status());
            Ok(())
        });
        drop(w);
        let mut w = run.open()?;
        w.level(LEVEL);
        w.step("reopen", |w| {
            w.key(Key::J)?;
            w.input(Step::Wait(3))?;
            ensure!(w.app.events_now().list.events == events, "the events did not open with the level");
            ensure!(!w.app.doc_dirty(Doc::Map), "opening the level edited it");
            Ok(())
        });
        Ok(())
    })
}
