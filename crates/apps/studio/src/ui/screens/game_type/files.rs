//! The script's files: Open, Export, and an outside editor's saves
//! (docs/apps/studio/guide/editor-guide.md, "Scripts in VS Code and Zed").
//! In the browser Open also lists the scripts the page keeps, and Export is
//! a download.

#[cfg(feature = "native")]
use std::time::Instant;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::rules_edit::{self, Replacement};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
#[cfg(not(feature = "native"))]
use crate::web::start::Ask;

/// The editors Open in names: its row, what it says, and the program.
#[cfg(feature = "native")]
const EDITORS: [(&str, &str, &str, Option<&str>); 3] = [
    ("rules-in-code", "VS Code", "Opens the script's file in VS Code at the cursor's line", Some("code")),
    ("rules-in-zed", "Zed", "Opens the script's file in Zed at the cursor's line", Some("zed")),
    ("rules-in-default", "Your editor", "Opens the script's file in the editor you have for it", None),
];

/// Once a frame, drawn or not: the outside editors and the files they
/// edit ([`App::poll_external`]).
#[cfg(feature = "native")]
pub(in crate::ui) fn poll(app: &mut App) {
    app.poll_external(Instant::now());
}

/// Open: asks for a script and opens it, once the one here has nothing to
/// lose.
#[cfg(feature = "native")]
pub(super) fn open(ui: &Ui, app: &mut App, dialogs: bool) {
    if !Tool::new("rules-open", Icon::FolderOpen, "Open", "Opens a .rules file").show(ui) || !dialogs {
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

/// Open: a file of the visitor's own, or a script the page keeps.
#[cfg(not(feature = "native"))]
pub(super) fn open(ui: &Ui, app: &mut App, _dialogs: bool) {
    const OPEN: &str = "##rules-open-list";
    if Tool::new("rules-open", Icon::FolderOpen, "Open", "Opens a .rules file of yours, or a script this browser keeps").more().show(ui) {
        menu::open_below(ui, OPEN, false);
    }
    let Some(_list) = menu::popup(ui, OPEN) else { return };
    if MenuRow::new("rules-open-file", "From your computer\u{2026}").icon(Icon::FolderOpen).does("Asks for a .rules file").show(ui) {
        app.start.ask(Ask::Script);
    }
    let kept = app.kept_scripts();
    if !kept.is_empty() {
        menu::rule(ui);
    }
    for path in kept {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let on = app.rules.path.as_deref() == Some(&*path);
        let id = format!("rules-open-{name}");
        let row = MenuRow::new(&id, &name).check(on);
        if row.does("A script saved in this browser").show(ui)
            && !on
            && let Err(why) = app.rules_replace(Replacement::Path(path))
        {
            app.error(why);
        }
    }
}

/// The rows of Export.
pub(super) fn export(ui: &Ui, app: &mut App, dialogs: bool) {
    if MenuRow::new("rules-export-script", "The script\u{2026}").icon(Icon::Script).does("Writes a copy of it to a .rules file").show(ui) && dialogs {
        let name = rules_edit::script_file_name(&app.rules.title);
        let text = app.rules.text.clone();
        give(app, "Export the game type script", ("Game type script", rules_edit::EXTENSION), name, text);
    }
    let off = app.rules.analysis.check.as_ref().is_some_and(|c| !c.ok).then_some("The script does not build");
    let does = "Writes a .h2variant file of it, every option as the script starts it";
    if MenuRow::new("rules-export-variant", "A game variant\u{2026}").icon(Icon::Rules).does(does).off(off).show(ui) && dialogs {
        match rules_edit::game_variant_file(&app.rules.text) {
            Ok((name, text)) => give(app, "Save the script as a game variant", ("Game variant", variants::portable::EXTENSION), name, text),
            Err(why) => app.error(format!("Not saved as a game variant: {why}")),
        }
    }
}

/// Writes `text` to the file the user names, `name` to start with.
#[cfg(feature = "native")]
fn give(app: &mut App, title: &str, (kind, extension): (&str, &str), name: String, text: String) {
    let asked = FileDialog::new().set_title(title).add_filter(kind, &[extension]);
    let Some(path) = asked.set_file_name(name).save_file() else { return };
    match std::fs::write(&path, text) {
        Ok(()) => app.info(format!("Exported {}", path.display())),
        Err(e) => app.error(format!("{}: {e}", path.display())),
    }
}

/// Gives the visitor `text` as the file `name`.
#[cfg(not(feature = "native"))]
fn give(app: &mut App, _title: &str, _kind: (&str, &str), name: String, text: String) {
    app.info(format!("Exported {name}. Your browser downloads it"));
    app.start.ask(Ask::Download { name, bytes: text.into_bytes() });
}

/// The rows of Open in.
#[cfg(feature = "native")]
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
#[cfg(feature = "native")]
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
