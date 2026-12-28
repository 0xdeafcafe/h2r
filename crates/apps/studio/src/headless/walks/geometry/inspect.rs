//! What stands beside a pick: the game's passes, and what the structure is
//! made of.
use serde_json::Value;

use super::*;
use crate::play::engine::live::{Answer, Job};
use crate::play::engine::{Ask, tests_stub};

const PASSES: &str = "pane-world-inspect-passes";
const LEVEL: &str = "pane-world-level";

/// The game's own words for a pass that was asked for.
fn asked(id: &str, mode: &str) -> Ask {
    Ask::Set { id: id.into(), mode: mode.into() }
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) and level-view"]
fn a_pass_is_turned_off_and_drawn_alone_beside_the_pick() -> Result<()> {
    walk("inspect-layers", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        w.step("layers", |w| {
            w.app.take_world_tool(WorldTool::Inspect).map_err(anyhow::Error::msg)?;
            // The game's own answers, so no game has to run.
            let status = json!({"at": {"map": MAP, "phase": "gameplay", "tick": 4}});
            w.app.pairing.engine_live.answer_for_test(1, Job::Session, vec![Answer { method: "session.status", result: Ok(status) }]);
            w.app.pairing.engine.passes = Some(tests_stub::passes());
            w.input(Step::Wait(3))?;
            if w.h.scene.find("###inspect-lens-2").is_ok() {
                w.click("###inspect-lens-2")?;
            } else {
                w.click("###inspect-view")?;
                w.click("###menu-inspect-2")?;
            }
            w.input(Step::Wait(3))?;
            ensure!(w.app.world_tool() == WorldTool::Inspect, "Layers left the World");
            ensure!(w.h.scene.find(&format!("{PASSES}>###inspect-pass-pass.post-show-1")).is_ok(), "the passes are not beside the pick");
            Ok(())
        });
        w.step("off-and-solo", |w| {
            for (at, id, mode) in [(1, "pass.post", "off"), (2, "pass.post", "solo"), (0, "pass.fog", "on")] {
                w.click(&format!("{PASSES}>###inspect-pass-{id}-show-{at}"))?;
                w.input(Step::Wait(2))?;
                ensure!(w.app.pairing.engine.asks.last() == Some(&asked(id, mode)), "{id} was not asked to be {mode}");
            }
            let before = w.app.pairing.engine.asks.len();
            w.click(&format!("{PASSES}>###inspect-pass-pass.post-show-2"))?;
            ensure!(w.app.pairing.engine.asks.len() == before, "the choice that stands was asked for again");
            Ok(())
        });
        w.step("reset", |w| {
            w.click(&format!("{PASSES}>###inspect-passes-reset"))?;
            w.input(Step::Wait(2))?;
            ensure!(w.app.pairing.engine.asks.last() == Some(&Ask::Reset), "Reset all did not reach the game");
            Ok(())
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn the_level_lists_its_rooms_openings_and_materials() -> Result<()> {
    walk("level-structure", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        let mut said = Value::Null;
        w.step("structure", |w| {
            said = w.h.api.call(&mut w.app, studio_proto::method::AREA_LIST, json!({})).map_err(|why| anyhow!("{}", why.message))?["structure"].take();
            ensure!(said["openings"].as_u64().is_some_and(|n| n > 0), "Coagulation has no openings: {said}");
            // The arrow opens it. The row itself starts picking parts, so
            // it is pressed once more to stop.
            w.reveal(LEVEL, "###level-structure")?;
            for _ in 0..2 {
                w.click(&format!("{LEVEL}>###level-structure"))?;
            }
            w.key(Key::RightArrow)?;
            w.input(Step::Wait(3))?;
            let openings = crate::ui::kit::words::thousands(said["openings"].as_u64().context("openings")? as usize);
            w.words(LEVEL, "Openings");
            w.words(LEVEL, &openings);
            Ok(())
        });
        w.step("rooms", |w| {
            let rooms = said["rooms"].as_array().context("rooms")?.clone();
            ensure!(rooms.len() > 3, "Coagulation has {} rooms", rooms.len());
            w.reveal(LEVEL, "###level-rooms")?;
            w.click(&format!("{LEVEL}>###level-rooms"))?;
            w.input(Step::Wait(2))?;
            w.reveal(LEVEL, "###level-rooms-all")?;
            w.click(&format!("{LEVEL}>###level-rooms-all"))?;
            w.input(Step::Wait(2))?;
            let last = rooms.last().context("no last room")?;
            let target = last["target"].as_str().context("a room with no target")?;
            let row = format!("###level-room-{}", target.rsplit(':').next().unwrap_or_default());
            w.reveal(LEVEL, &row)?;
            let eye = w.app.session.camera().eye();
            w.click(&format!("{LEVEL}>{row}"))?;
            w.input(Step::Wait(2))?;
            ensure!(w.app.areas.selected.is_some_and(|t| t.id() == target), "the room pressed is not the one picked");
            ensure!(w.app.session.camera().eye() != eye, "the picture did not go to the room");
            Ok(())
        });
        w.step("materials", |w| {
            w.reveal(LEVEL, "###level-materials")?;
            w.click(&format!("{LEVEL}>###level-materials"))?;
            w.input(Step::Wait(2))?;
            let shader = said["materials"][0]["shader"].as_str().context("the first material names no shader")?.to_owned();
            w.reveal(LEVEL, "###level-material-0")?;
            w.click(&format!("{LEVEL}>###level-material-0"))?;
            w.input(Step::Wait(3))?;
            let open = match w.app.visible_doc() {
                Some(Doc::Tag(id)) => w.app.tags.tag(id).map(|t| t.name.clone()),
                _ => None,
            };
            ensure!(open.as_ref() == Some(&shader), "{shader} was not opened: {open:?}");
            Ok(())
        });
        Ok(())
    })
}
