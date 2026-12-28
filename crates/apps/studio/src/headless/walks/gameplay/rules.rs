use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Walk, drawing};
use crate::app::Doc;
use crate::script::Button;

const TEXT: &str = "screen-game-type>##rules-text";
const NAME: &str = "Walk Slayer";
// Change a full line so the picture check measures the text edit.
const FIRST_ABOUT: &str = "Fight indoors with swords and shotguns.";
const SECOND_ABOUT: &str = "Patrol open ground with battle rifles.";

fn script(about: &str, gap: &str) -> String {
    format!("rules \"{NAME}\" 1\ntype slayer\nuses slayer\n\nabout{gap}\"{about}\"\n")
}

fn replace(w: &mut Walk<'_>, about: &str) -> Result<()> {
    w.click(TEXT)?;
    ensure!(w.app.rules.typing, "Click did not focus the script");
    let expected = script(about, "    ");
    w.gameplay_replace(&expected)?;
    ensure!(
        w.app.rules.text == expected,
        "Select All and typing did not replace the script"
    );
    Ok(())
}

fn verify(w: &Walk<'_>, about: &str, gap: &str) -> Result<()> {
    let expected = script(about, gap);
    ensure!(
        w.app.rules.text == expected,
        "Expected script {expected:?}, found {:?}",
        w.app.rules.text
    );
    ensure!(
        w.app.rules.analysis.check.as_ref().is_some_and(|c| c.ok),
        "the edited rules did not check"
    );
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn rules_script_edit() -> Result<()> {
    super::super::walk("rules-script-edit", |run| {
        let mut w = run.open()?;
        w.step("open-rules", |w| {
            w.gameplay_command("Rules script")?;
            ensure!(w.app.front_doc() == Some(Doc::Rules), "Rules did not open");
            w.click("##rules-source")?;
            w.click("###menu-rules-new")?;
            w.click("###rules-new-dialog>###rules-new-blank")?;
            w.click("###rules-new-dialog>###rules-new-ok")?;
            ensure!(
                w.h.scene.find("win:###rules-new-dialog").is_err(),
                "The script starting-point dialog did not close after Create"
            );
            ensure!(
                w.app.rules.text == crate::app::rules_edit::BLANK,
                "Create did not open the blank script"
            );
            replace(w, FIRST_ABOUT)?;
            w.click("##rules-source")?;
            w.click("###menu-rules-format")?;
            verify(w, FIRST_ABOUT, " ")?;
            w.gameplay_park()
        });
        let before = w.last.clone();
        w.step("replace-with-keys", |w| {
            replace(w, SECOND_ABOUT)?;
            w.h.hold(Key::ModAlt, true);
            w.h.hold(Key::ModShift, true);
            let format = w.key(Key::F);
            w.h.hold(Key::ModShift, false);
            w.h.hold(Key::ModAlt, false);
            format?;
            verify(w, SECOND_ABOUT, " ")?;
            w.gameplay_park()
        });
        w.step("picture", |w| {
            let [l, t, r, b] = w.gameplay_rect(TEXT)?;
            let field = [l + 1., t + 1., r.min(l + 420.) - 1., b.min(t + 300.) - 1.];
            let edit = [l + 1., t + 60., field[2], t + 155.];
            w.compare(&before, field, edit, true)
        });
        w.step("undo", |w| {
            w.gameplay_text_shortcut(Key::Z, false)?;
            verify(w, SECOND_ABOUT, "    ")
        });
        w.step("redo-save", |w| {
            w.gameplay_text_shortcut(Key::Z, true)?;
            verify(w, SECOND_ABOUT, " ")?;
            w.gameplay_text_shortcut(Key::S, false)?;
            ensure!(!w.app.rules.dirty(), "Rules stayed dirty after Save");
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.step("reopen", |w| {
            w.gameplay_command("Game types")?;
            w.click("##content-search")?;
            w.gameplay_text(NAME)?;
            let row = w
                .app
                .game_content_rows()
                .into_iter()
                .find(|row| row.title == NAME)
                .context("Saved rules missing from Game types")?;
            w.gameplay_press(&format!("###content-row-{}", row.id), Button::Double)?;
            drawing(w, TEXT)?;
            verify(w, SECOND_ABOUT, " ")
        });
        w.step("game", |w| {
            let path = w.app.rules.path.as_ref().context("No saved script")?;
            let dir = super::super::package_doc::local_dir(&w.app.data_root(), super::PACKAGE)
                .map_err(|why| anyhow::anyhow!("{why}"))?;
            let artifact = path.strip_prefix(dir)?.to_str().context("Non-UTF-8 script path")?;
            w.gameplay_package("Rules", artifact, "Start a multiplayer game as Walk Slayer. Check the selected script and score one kill.",
                json!([["packages.list", {}], ["rules.state", {}]]))
        });
        Ok(())
    })
}

/// A script with an option that a kill's handler reads, cut off in the middle
/// of the option's name.
const OPTION: &str = "rules \"Walk Live\" 1\ntype slayer\noption bounty: int 1..5 = 1 \"Bounty\"\non kill(victim, killer) {\n    let twice = bounty * 2\n    score(killer, bou";

/// What the paired stand-in answers `rules.watch` with: every place asked
/// for held 2 in the script `text`, and Blue leads.
fn watched(text: &str, marks: usize) -> Result<serde_json::Value> {
    use agent_proto::rules::{Held, Side, Watched};
    let ir = rules::compile(text).map_err(|why| anyhow::anyhow!("{why:?}"))?;
    Ok(serde_json::to_value(Watched {
        tick: 100,
        hash: Some(ir.id().to_string()),
        values: vec![Some(Held { tick: 100, value: 2 }); marks],
        sides: vec![Side { team: 0, score: 1 }, Side { team: 1, score: 4 }],
        ..Default::default()
    })?)
}

/// The open script goes into a paired game on a save: once in place, once
/// with a restart, and once the game refuses it.
#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn rules_script_live() -> Result<()> {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use agent_proto::rules::method::{RELOAD, WATCH};
    use agent_proto::{Endpoint, sim::SessionKind};

    use crate::app::rules_edit::ReloadState;

    const LIMIT: Duration = Duration::from_secs(8);
    super::super::walk("rules-script-live", |run| {
        let mut w = run.open()?;
        w.step("complete-an-option", |w| {
            w.gameplay_command("Rules script")?;
            w.click("##rules-source")?;
            w.click("###menu-rules-new")?;
            w.click("###rules-new-dialog>###rules-new-blank")?;
            w.click("###rules-new-dialog>###rules-new-ok")?;
            w.click(TEXT)?;
            w.gameplay_replace(OPTION)?;
            w.key(Key::Tab)?;
            ensure!(w.app.rules.text.ends_with("score(killer, bounty"), "Tab did not complete the option: {:?}", w.app.rules.text);
            w.gameplay_text(")\n}\n")?;
            w.input(crate::script::Step::Wait(3))?;
            ensure!(w.app.rules.analysis.check.as_ref().is_some_and(|c| c.ok), "the script does not build: {:?}", w.app.rules.analysis.diagnostics);
            Ok(())
        });

        let game = crate::play::testing::fake::Game::start("rules-live", "example", SessionKind::Local);
        let playing = Arc::new(Mutex::new(w.app.rules.text.clone()));
        let plays = Arc::clone(&playing);
        game.agent.add_method(WATCH, agent::Access::Read, move |p| {
            let marks = p["marks"].as_array().map_or(0, Vec::len);
            watched(&plays.lock().unwrap(), marks)
                .map_err(|why| agent_proto::RpcError::new(agent_proto::code::INVALID_REQUEST, why.to_string()))
        });
        w.h.studio.play.play.pair(&mut w.app, Endpoint::Unix(game.path.clone()));
        fn done(w: &Walk<'_>) -> bool {
            matches!(w.app.rules.reload, ReloadState::Done(_))
        }

        w.step("into-the-match", |w| {
            w.until_for(LIMIT, "the paired game", |w| w.app.game_paired())?;
            w.click("##rules-reload")?;
            w.until_for(LIMIT, "the first update", done)?;
            w.until_for(LIMIT, "the match's score", |w| !w.app.rules.match_watch.sides().is_empty())?;
            let sides = w.app.rules.match_watch.sides();
            ensure!(sides.iter().any(|s| s.score == 4), "the score is {sides:?}");
            let lines = w.app.rules.watched_lines();
            ensure!(lines.iter().any(|l| l.line == 4 && l.value.contains('2')), "the let line has no value: {lines:?}");
            Ok(())
        });
        let saved = |w: &mut Walk<'_>, points: u32| -> Result<()> {
            let sent = game.calls(RELOAD).len();
            let next = w.app.rules.text.split_inclusive('\n')
                .map(|l| if l.contains("let twice") { format!("    let twice = bounty * {points}\n") } else { l.to_owned() })
                .collect::<String>();
            w.click(TEXT)?;
            w.gameplay_replace(&next)?;
            next.clone_into(&mut playing.lock().unwrap());
            ensure!(game.calls(RELOAD).len() == sent, "what was typed went in before the save");
            w.gameplay_text_shortcut(Key::S, false)?;
            ensure!(!w.app.rules.dirty(), "Save left the script changed: {:?}", w.app.status());
            w.until_for(LIMIT, "the save in the game", |w| {
                game.calls(RELOAD).len() == sent + 1 && !matches!(w.app.rules.reload, ReloadState::Sending(_))
            })
        };
        w.step("saved-in-place", |w| {
            saved(w, 3)?;
            let (did, why) = w.app.rules.went_words().context("nothing is said of the update")?;
            ensure!(did == "Updated in place" && why.contains("kill"), "the page says {did:?}, {why:?}");
            Ok(())
        });
        w.step("saved-restarts", |w| {
            game.reloads(Ok(json!({"mode": "restarted", "hash": "invented", "reasons": ["option bounty changed"], "tick": 30})));
            saved(w, 4)?;
            let (did, why) = w.app.rules.went_words().context("nothing is said of the update")?;
            ensure!(did == "The match started again" && why.contains("option bounty"), "the page says {did:?}, {why:?}");
            Ok(())
        });
        w.step("saved-refused", |w| {
            game.reloads(Err("not in place: option bounty changed"));
            saved(w, 5)?;
            ensure!(matches!(&w.app.rules.reload, ReloadState::Refused(why) if why.contains("option bounty changed")),
                "the refusal is not kept: {:?}", w.app.rules.reload);
            // On the status bar, whichever pane is in front.
            w.words("", "Not updated");
            Ok(())
        });
        w.step("as-i-type", |w| {
            game.reloads(Ok(json!({"mode": "in_place", "hash": "invented", "reasons": [], "tick": 40})));
            w.app.rules.live.as_typed = true;
            let sent = game.calls(RELOAD).len();
            let next = w.app.rules.text.replace("bounty * 5", "bounty * 6");
            w.click(TEXT)?;
            w.gameplay_replace(&next)?;
            w.until_for(LIMIT, "the typed script in the game", |w| game.calls(RELOAD).len() == sent + 1 && done(w))?;
            ensure!(w.app.rules.dirty(), "typing saved the script");
            Ok(())
        });
        w.h.studio.play.play.unpair(&mut w.app);
        Ok(())
    })
}
