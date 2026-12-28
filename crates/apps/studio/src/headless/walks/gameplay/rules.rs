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
            w.click("##rules-format")?;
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
