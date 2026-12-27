//! The script's files: Open, Export, and an outside editor's saves
//! (docs/apps/studio/guide/editor-guide.md, "Scripts in VS Code and Zed").

use std::path::PathBuf;
use std::time::Instant;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::rules_edit::{self, Replacement};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};

/// The editors Open in names: its row, what it says, and the program.
const EDITORS: [(&str, &str, &str, Option<&str>); 3] = [
    ("rules-in-code", "VS Code", "Opens the script's file in VS Code at the cursor's line", Some("code")),
    ("rules-in-zed", "Zed", "Opens the script's file in Zed at the cursor's line", Some("zed")),
    ("rules-in-default", "Your editor", "Opens the script's file in the editor your Mac opens it with", None),
];

/// Once a frame, drawn or not: the outside editors and the files they
/// edit ([`App::poll_external`]).
pub(in crate::ui) fn poll(app: &mut App) {
    app.poll_external(Instant::now());
}

/// Asks for a script and opens it, once the one here has nothing to lose.
pub(super) fn open(app: &mut App, dialogs: bool) {
    if !dialogs {
        return;
    }
    let asked = FileDialog::new().set_title("Open a game type script").add_filter("Game type script", &[rules_edit::EXTENSION]);
    let Some(path) = asked.pick_file() else { return };
    match app.rules_replace(Replacement::Path(path.clone())) {
        Ok(false) => {}
        Ok(true) => app.info(format!("Opened {}", path.display())),
        Err(why) => app.error(why),
    }
}

/// The rows of Export.
pub(super) fn export(ui: &Ui, app: &mut App, dialogs: bool) {
    if MenuRow::new("rules-export-script", "The script\u{2026}").icon(Icon::Script).does("Writes a copy of it to a .rules file").show(ui) && dialogs {
        let name = rules_edit::script_file_name(&app.rules.title);
        let asked = FileDialog::new().set_title("Export the game type script").add_filter("Game type script", &[rules_edit::EXTENSION]);
        if let Some(path) = asked.set_file_name(name).save_file() {
            let wrote = std::fs::write(&path, &app.rules.text).map(|()| path.clone()).map_err(|e| format!("{}: {e}", path.display()));
            tell(app, "Exported", wrote);
        }
    }
    let off = app.rules.analysis.check.as_ref().is_some_and(|c| !c.ok).then_some("The script does not build");
    let does = "Writes a .h2variant file of it, every option as the script starts it";
    if MenuRow::new("rules-export-variant", "A game variant\u{2026}").icon(Icon::Rules).does(does).off(off).show(ui) && dialogs {
        let name = match rules_edit::game_variant_file(&app.rules.text) {
            Ok((name, _)) => name,
            Err(why) => return app.error(format!("Not saved as a game variant: {why}")),
        };
        let asked = FileDialog::new().set_title("Save the script as a game variant").add_filter("Game variant", &[variants::portable::EXTENSION]);
        if let Some(path) = asked.set_file_name(name).save_file() {
            let wrote = app.rules.save_game_variant(&path);
            tell(app, "Saved", wrote);
        }
    }
}

fn tell(app: &mut App, did: &str, wrote: Result<PathBuf, String>) {
    match wrote {
        Ok(path) => app.info(format!("{did} {}", path.display())),
        Err(why) => app.error(why),
    }
}

/// The rows of Open in.
pub(super) fn open_in(ui: &Ui, app: &mut App) {
    for (id, words, does, only) in EDITORS {
        if MenuRow::new(id, words).icon(Icon::Open).does(does).show(ui) {
            open_in_editor(app, only);
        }
    }
    let watched = app.rules.watch.is_some();
    menu::rule(ui);
    let both = MenuRow::new("rules-in-sync", "Write changes here to its file").check(app.rules.sync_to_file);
    let off = (!watched).then_some("No outside editor has it open");
    if both.does("What is typed here goes to the file as you type, so the outside editor shows it").off(off).show(ui) {
        app.rules.sync_to_file ^= true;
    }
}

/// Saves the script to a file (its own, or a new one under the data root)
/// and opens it in `only`, or any editor, at the cursor's line. [`poll`]
/// watches the file.
fn open_in_editor(app: &mut App, only: Option<&'static str>) {
    let root = app.data_root();
    match app.rules.external_launches(&root, only, None) {
        Ok((_, _, launches)) if launches.is_empty() => app.error(rules_edit::no_editor(only)),
        Ok((path, _, launches)) => {
            app.rules.launched = Some(rules_edit::launch(launches));
            let ready = match only {
                Some(e) => rules_edit::extension_installed_here(e),
                None => ["code", "zed"].into_iter().any(rules_edit::extension_installed_here),
            };
            let more = if ready { "" } else { ". For checks and completion there, run h2 rules editors install" };
            app.info(format!("Opening {}{more}", path.display()));
        }
        Err(why) => app.error(format!("Not opened in an editor: {why}")),
    }
}
