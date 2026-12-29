//! Asking Guilty Spark with a made-up AI: he answers, shines on three
//! real controls one after another, waits until each is really pressed, and stops.
//! No disc, no game, no program is started.

use anyhow::{Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;
use spark_guide::meet::Source;
use spark_guide::pace::Often;

use super::{Headless, Run, SIZE, Step, Walk, walk_bare};
use crate::app::App;
use crate::app::spark::Talk;
use crate::assistant::tests::Fakes;

const STEPS: &str = r#"Settings has it. I would have looked there first.
```steps
[{"control":"Rarely","words":"Press **Rarely**. Less of me. Your loss.","done_when":"press"},
 {"control":"Often","words":"Now **Often**. Better.","done_when":"press"},
 {"control":"All 24 hints","words":"And **All 24 hints** lists every one.","done_when":"press"}]
```"#;

fn step_is(w: &Walk<'_>, n: usize) -> bool {
    w.app.spark.tour.as_ref().is_some_and(|t| t.place() == [n, 3]) && w.app.spark.meant().is_some_and(|c| !c.hidden)
}

fn open(run: &mut Run) -> Result<(Walk<'_>, Fakes)> {
    let h = Headless::new(SIZE, 1.)?;
    let mut app = App::default();
    app.set_data_root(run.data.path().to_owned());
    app.no_window = true;
    let fake = Fakes::install(&mut app);
    app.spark.choose(|c| c.answers = Source::Ai)?;
    app.open_page("settings").map_err(anyhow::Error::msg)?;
    Ok((Walk::of(run, h, Box::new(app)), fake))
}

#[test]
#[ignore = "a proof walk"]
fn spark_answers_and_guides() -> Result<()> {
    walk_bare("spark-guides", |run| {
        let (mut w, fake) = open(run)?;
        w.step("here", |w| {
            w.input(Step::Wait(40))?;
            w.check(w.app.spark.page == "settings", format!("he thinks this is {:?}", w.app.spark.page));
            w.check(!w.app.spark.screen.is_empty(), "nothing on screen can be pointed at");
            Ok(())
        });
        w.step("asked", |w| {
            w.h.hold(Key::ModShift, true);
            let sent = w.key(Key::F1);
            w.h.hold(Key::ModShift, false);
            sent?;
            w.until("his field", |w| w.app.spark.talk == Some(Talk::Ask))?;
            w.input(Step::Wait(3))?;
            w.input(Step::Type("How often do you speak".into()))?;
            w.key(Key::Enter)?;
            w.until("the question to be sent", |w| w.app.spark.thinks())?;
            let sent = fake.sent().join("\n");
            ensure!(sent.contains("How often do you speak"), "the assistant was sent {sent}");
            Ok(())
        });
        w.step("first", |w| {
            fake.say(&[
                json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m1", "content": [{"type": "text", "text": STEPS}]}}),
                json!({"type": "result", "subtype": "success", "is_error": false, "result": ""}),
            ]);
            w.until("the first step, in sight", |w| step_is(w, 1))?;
            w.input(Step::Wait(30))?;
            w.check(step_is(w, 1), "he went on before anything was pressed");
            Ok(())
        });
        w.step("second", |w| {
            w.click("###spark-often-0")?;
            w.until("the second step", |w| step_is(w, 2))?;
            w.check(w.app.spark.choices().often == Often::Rarely, "Rarely was not really pressed");
            Ok(())
        });
        w.step("third", |w| {
            w.click("###spark-often-2")?;
            w.until("the third step", |w| step_is(w, 3))?;
            w.check(w.app.spark.choices().often == Often::Often, "Often was not really pressed");
            Ok(())
        });
        w.step("done", |w| {
            w.click("###spark-all")?;
            w.until("the end of the walk", |w| w.app.spark.tour.is_none())?;
            w.until("him to ask for what comes next", |w| w.app.spark.talk == Some(Talk::Next) && fake.sent().last().is_some_and(|s| s.contains("did those steps")))?;
            fake.say(&[
                json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m2", "content": [{"type": "text", "text": "That is all of it."}]}}),
                json!({"type": "result", "subtype": "success", "is_error": false, "result": ""}),
            ]);
            w.until("his last word", |w| w.app.spark.words().0 == "That is all of it.")?;
            w.click("###spark-chat")?;
            w.until("the conversation", |w| w.app.assistant.shown == w.app.spark.chat && w.app.frame.assistant.out)
        });
        w.step("stopped", |w| {
            w.app.spark_ask("make a hill");
            w.until("him to answer", |w| w.app.spark.thinks())?;
            w.key(Key::Escape)?;
            w.until("him to stop", |w| w.app.spark.talk.is_none())
        });
        Ok(())
    })
}
