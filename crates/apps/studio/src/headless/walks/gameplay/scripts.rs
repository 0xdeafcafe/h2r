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

/// Puts the cursor at the byte `at` of the script `name`, which is shown.
fn cursor(w: &mut Walk<'_>, name: &str, at: usize) -> Result<()> {
    let key = {
        let l = w.app.scripts_loaded().map_err(super::string_error)?;
        nav::Key::of(&l.map, l.entry(l.find(name).context("gone")?).context("gone")?)
    };
    w.app.scripts.drafts.borrow_mut().get_mut(&key).context("no text is shown")?.select(at, at);
    w.input(Step::Wait(3))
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
            cursor(w, script, at + 1)?;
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

/// What Tab put after `(ai_place `, in the script `name`.
fn placed(app: &App, name: &str) -> Result<String> {
    let all = text(app, name)?;
    let at = all.find("(ai_place ").context("nothing is placed")? + "(ai_place ".len();
    Ok(all[at..].split(|c: char| c.is_whitespace() || c == ')').next().unwrap_or_default().to_owned())
}

/// The texts of every script as they are written now.
fn texts(app: &App) -> Result<Vec<String>> {
    let l = app.scripts_loaded().map_err(super::string_error)?;
    l.entries.iter().map(|e| text(app, &e.source.name)).collect()
}

/// A global that a script names, and where its own name stands in its text.
fn global(app: &App) -> Result<(String, usize)> {
    let l = app.scripts_loaded().map_err(super::string_error)?;
    for e in l.entries.iter().filter(|e| matches!(e.source.item, hs::Item::Global(_))) {
        let name = &e.source.name;
        let how = script_steps::Find { case: false, whole: true };
        let scripts = l.entries.iter().filter(|e| matches!(e.source.item, hs::Item::Script(_)));
        if script_steps::find(scripts.map(|e| e.source.source.as_str()), name, how).is_empty() {
            continue;
        }
        if let Some(at) = e.source.source.find(name.as_str()) {
            return Ok((name.clone(), at));
        }
    }
    anyhow::bail!("no script of the level names a global")
}

#[test]
#[ignore = "needs the Halo 2 disc and a graphics adapter"]
fn script_fix_complete_replace_and_rename() -> Result<()> {
    super::super::walk("script-edit-tools", |run| {
        let mut w = run.open()?;
        w.level(MAP);
        w.step("mistake", |w| {
            open(w)?;
            w.app.session.set_allow_growth(true);
            w.click("tools-scripts>##script-actions")?;
            w.click("##script-new")?;
            w.click("##script-new-name")?;
            w.gameplay_text(NAME)?;
            w.click("###script-new-ok")?;
            w.click(&field(NAME))?;
            w.gameplay_replace(&format!("(script startup {NAME}\n  (slep"))?;
            w.gameplay_text(" 30))")?;
            w.input(Step::Wait(3))?;
            w.words("tools-scripts", "1 mistake");
            Ok(())
        });
        w.step("fix", |w| {
            // The cursor goes onto the wrong word, and Return takes the first fix.
            let at = text(&w.app, NAME)?.find("slep").context("no mistake is typed")? + 2;
            cursor(w, NAME, at)?;
            w.shortcut(Key::Period, false)?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            ensure!(text(&w.app, NAME)?.contains("(sleep 30)"), "the fix did not go in: {}", text(&w.app, NAME)?);
            w.words("tools-scripts", "No mistakes");
            Ok(())
        });
        w.step("complete", |w| {
            let all: Vec<String> = squads(&w.app).collect();
            let name = all.iter().find(|n| n.len() > 4 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                .context("the level has no squad")?;
            let start = &name[..name.len() - 2];
            w.gameplay_replace(&format!("(script startup {NAME}\n  (ai_place {start}"))?;
            w.input(Step::Wait(2))?;
            w.key(Key::Tab)?;
            let put = placed(&w.app, NAME)?;
            let index = w.app.level_name_index();
            let known = index.groups().filter(|(key, _)| *key == "ai").flat_map(|(_, all)| all).any(|n| n.name == put);
            ensure!(put.starts_with(start) && known, "Tab put {put:?} after {start:?}, which the level does not have");
            w.gameplay_text("))")?;
            w.input(Step::Wait(3))?;
            w.words("tools-scripts", "No mistakes");
            Ok(())
        });
        let before = texts(&w.app)?;
        w.step("replace-all", |w| {
            w.click("tools-scripts>##script-find-open")?;
            w.click("screen-scripts>##script-find")?;
            w.gameplay_replace("ai_place")?;
            w.click("screen-scripts>##script-find-whole")?;
            w.click("screen-scripts>##script-find-into")?;
            w.gameplay_replace("ai_walk_place")?;
            w.click("screen-scripts>##script-replace-all")?;
            w.input(Step::Wait(3))?;
            let now = texts(&w.app)?;
            let changed = before.iter().zip(&now).filter(|(a, b)| a != b).count();
            ensure!(changed > 1, "Replace all changed {changed} scripts: {:?}", w.app.status());
            for (was, is) in before.iter().zip(&now) {
                let how = script_steps::Find { case: false, whole: true };
                ensure!(script_steps::find([is.as_str()], "ai_place", how).is_empty(), "a use was left in {is}");
                let count = script_steps::find([was.as_str()], "ai_place", how).len();
                ensure!(is.matches("ai_walk_place").count() == count, "{count} uses were not {count} changes");
            }
            Ok(())
        });
        w.step("replace-undone", |w| {
            w.click("screen-scripts>##script-find-close")?;
            w.gameplay_park()?;
            w.app.dispatch(Action::Undo);
            w.input(Step::Wait(3))?;
            ensure!(texts(&w.app)? == before, "one Undo did not give every script its text back: {:?}", w.app.status());
            Ok(())
        });
        let (name, at) = global(&w.app)?;
        let new = format!("{name}_walk");
        w.step("global", |w| {
            show(w, &name)?;
            cursor(w, &name, at + 1)?;
            w.key(Key::F2)?;
            w.input(Step::Wait(2))?;
            w.gameplay_replace(&new)?;
            w.key(Key::Enter)?;
            w.input(Step::Wait(3))?;
            let how = script_steps::Find { case: false, whole: true };
            let now = texts(&w.app)?;
            let count = |all: &[String], name: &str| script_steps::find(all.iter().map(String::as_str), name, how).len();
            ensure!(count(&now, &name) == 0, "{name} is still named: {:?}", w.app.status());
            ensure!(count(&now, &new) == count(&before, &name), "not every use of {name} took the new name");
            let l = w.app.scripts_loaded().map_err(super::string_error)?;
            ensure!(l.find(&new).is_some() && l.find(&name).is_none(), "the level's own global kept its name");
            Ok(())
        });
        w.step("global-undone", |w| {
            w.gameplay_park()?;
            w.app.dispatch(Action::Undo);
            w.input(Step::Wait(3))?;
            let l = w.app.scripts_loaded().map_err(super::string_error)?;
            ensure!(l.find(&name).is_some() && l.find(&new).is_none(), "one Undo did not give the global its name back");
            ensure!(texts(&w.app)? == before, "one Undo did not give the scripts their texts back");
            Ok(())
        });
        Ok(())
    })
}
