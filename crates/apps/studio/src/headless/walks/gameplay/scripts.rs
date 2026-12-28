//! The level's scripts: writing one, finding through them, renaming a squad
//! where a script names it, and what a script run in a playing level needs.
use anyhow::{Context, Result, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::Walk;
use crate::app::scripts::nav;
use crate::app::{Action, App, Doc, package_doc};
use crate::script::Step;

const MAP: &str = "05a_deltaapproach";
const NAME: &str = "walk_arrives";

/// The text being written of the script `name`.
fn text(app: &App, name: &str) -> Result<String> {
    let l = app.scripts_loaded().map_err(super::string_error)?;
    let e = l.entry(l.find(name).with_context(|| format!("no script {name}"))?).context("no text")?;
    let drafts = app.scripts.drafts.borrow();
    Ok(drafts.get(&nav::Key::of(&l.map, e)).map_or_else(|| e.source.source.clone(), |d| d.text.clone()))
}

fn field(name: &str) -> String {
    format!("screen-scripts>##script-text-false-{name}")
}

fn open(w: &mut Walk<'_>) -> Result<()> {
    w.gameplay_command("Level scripts")?;
    w.until("the scripts", |w| w.app.scripts_loaded().is_ok())?;
    w.input(Step::Wait(3))
}

/// Shows `name` as the list's search does.
fn show(w: &mut Walk<'_>, name: &str) -> Result<()> {
    w.click("pane-scripts-scripts>##scripts-find")?;
    w.gameplay_replace(name)?;
    w.key(Key::Enter)?;
    w.input(Step::Wait(3))?;
    let l = w.app.scripts_loaded().map_err(super::string_error)?;
    ensure!(w.app.scripts.selected == l.find(name), "the search did not show {name}");
    Ok(())
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn script_write_find_and_run() -> Result<()> {
    super::super::walk("level-scripts", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        w.step("new", |w| {
            open(w)?;
            w.app.session.set_allow_growth(true);
            w.click("tools-scripts>##script-actions")?;
            w.click("##script-new")?;
            w.click("##script-new-name")?;
            w.gameplay_text(NAME)?;
            w.click("###script-new-ok")?;
            ensure!(text(&w.app, NAME)?.contains(NAME), "the new script has no text");
            Ok(())
        });
        w.step("write", |w| {
            w.click(&field(NAME))?;
            w.gameplay_replace(&format!("(script startup {NAME}\n  (sleep nonsense))"))?;
            w.input(Step::Wait(3))?;
            w.words("tools-scripts", "1 mistake");
            w.gameplay_replace(&format!("(script startup {NAME}\n  (begin\n    (sleep 30)\n    (sleep 60)))"))?;
            w.input(Step::Wait(3))?;
            w.click("screen-scripts>###script-save")?;
            ensure!(w.app.scripts.drafts.borrow().values().all(|d| !d.changed()), "Compile into level kept a draft: {:?}", w.app.status());
            Ok(())
        });
        w.step("steps", |w| {
            w.click("tools-scripts>###script-view-1")?;
            w.words("screen-scripts", "When");
            w.words("screen-scripts", "Wait");
            w.click("tools-scripts>###script-view-0")
        });
        w.step("find", |w| {
            w.click("tools-scripts>##script-find-open")?;
            w.click("screen-scripts>##script-find")?;
            w.gameplay_text("ai_place")?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            let l = w.app.scripts_loaded().map_err(super::string_error)?;
            let e = w.app.scripts.selected.and_then(|i| l.entry(i)).context("nothing is shown")?;
            ensure!(e.source.source.contains("ai_place"), "Return did not go to a use of ai_place");
            w.click("screen-scripts>##script-find-close")
        });
        w.step("save", |w| {
            w.gameplay_park()?;
            w.gameplay_command("Save")?;
            ensure!(!w.app.doc_dirty(Doc::Map), "the level is still dirty: {:?}", w.app.status());
            Ok(())
        });
        // The level plays in a game of its own: what a person runs there, and
        // the change put in while it runs, as its agent takes them.
        w.step("game", |w| {
            let swap = |ticks: u32, again: bool| {
                let source = format!("(script startup {NAME} (begin (sleep 30) (sleep {ticks})))");
                json!(["hs.swap", {"source": source, "threads": "start_again", "run_finished": again}])
            };
            package_doc::local_dir(&w.app.data_root(), super::PACKAGE).map_err(|e| anyhow::anyhow!("{e}"))?;
            w.hand_over(super::PACKAGE, json!({
                "level": MAP,
                "package": "packages/scratch",
                "expect": "The first swap runs the script from its top. The second replaces it while it sleeps, and hs.threads has it once.",
                "launch": "Start h2 play with the same disc, --offline and --data pointing to this game folder.",
                "calls": [
                    ["game.load", {"scenario": MAP}],
                    ["session.wait", {"until": {"phase": "gameplay", "map_ticks": 30}, "timeout_ms": 120_000}],
                    swap(600, true), ["hs.threads", {}], swap(900, false), ["hs.threads", {}]
                ]
            }))
        });
        Ok(())
    })
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn squad_renamed_from_a_script() -> Result<()> {
    super::super::walk("script-squad-rename", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        let mut of = (String::new(), String::new(), 0, String::new());
        w.step("cursor", |w| {
            open(w)?;
            of = squad(&w.app)?;
            let (script, name, at, _) = &of;
            show(w, script)?;
            let key = {
                let l = w.app.scripts_loaded().map_err(super::string_error)?;
                nav::Key::of(&l.map, l.entry(l.find(script).context("gone")?).context("gone")?)
            };
            let mut drafts = w.app.scripts.drafts.borrow_mut();
            drafts.get_mut(&key).context("no text is shown")?.select(at + 1, at + 1);
            drop(drafts);
            w.input(Step::Wait(3))?;
            w.words("pane-scripts-help", name);
            Ok(())
        });
        let (script, name, _, before) = of;
        let new = format!("{name}_walk");
        w.step("rename", |w| {
            w.key(Key::F2)?;
            w.input(Step::Wait(2))?;
            w.gameplay_replace(&new)?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            ensure!(squads(&w.app).any(|n| n == new), "the squad kept its name: {:?}", w.app.status());
            ensure!(text(&w.app, &script)?.contains(&new), "the script still says {name}");
            Ok(())
        });
        w.step("undo", |w| {
            w.gameplay_park()?;
            w.app.dispatch(Action::Undo);
            w.input(Step::Wait(3))?;
            ensure!(squads(&w.app).any(|n| n == name) && squads(&w.app).all(|n| n != new), "one Undo did not give the squad its name back");
            ensure!(text(&w.app, &script)? == before, "one Undo did not give the script its text back");
            Ok(())
        });
        Ok(())
    })
}

fn squads(app: &App) -> impl Iterator<Item = String> {
    let index = app.level_name_index();
    let names: Vec<String> = index.groups().filter(|(key, _)| *key == "ai").flat_map(|(_, all)| all)
        .filter(|n| n.kind == "squad").map(|n| n.name.clone()).collect();
    names.into_iter()
}

/// A script that names a squad: the script, the squad, where, and the text.
fn squad(app: &App) -> Result<(String, String, usize, String)> {
    let l = app.scripts_loaded().map_err(super::string_error)?;
    let all: Vec<String> = squads(app).collect();
    for e in l.entries.iter().filter(|e| matches!(e.source.item, hs::Item::Script(_))) {
        let text = &e.source.source;
        for (at, call) in text.match_indices("(ai_place ") {
            let at = at + call.len();
            let name = text[at..].split(|c: char| c.is_whitespace() || c == ')').next().unwrap_or_default();
            if all.iter().any(|n| n == name) {
                return Ok((e.source.name.clone(), name.to_owned(), at, text.clone()));
            }
        }
    }
    anyhow::bail!("no script of the level places a squad")
}
