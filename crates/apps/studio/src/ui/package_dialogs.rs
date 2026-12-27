//! The dialogs of packages: what a `.h2pkg` that was opened would do before
//! anything is written ([`import_dialog`]), and where saves go
//! ([`picker_dialog`], from **New package...**).
//!
//! The reads and writes are `app::package_stack`'s and
//! `app::working_package`'s; this file draws them.

use dear_imgui_rs::{StyleVar, Ui};

use super::controls;
use super::kit::feedback::{self, Level};
use super::kit::field::{TextField, returned};
use super::kit::icon::Icon;
use super::kit::menu;
use super::kit::row::Row;
use super::kit::tips::Tip;
use super::kit::tokens::{self as t, size, space};
use super::kit::touch::{end_at, scroll};
use super::kit::words::paragraph;
use crate::app::working_package::{EditChoice, NewPackage, new_package};
use crate::app::{Action, App};

const IMPORT: &str = "Import a package###bar-import";
const PICKER: &str = "Where saves go###edit-target";
/// Said while what every level holds is not known. A page never reads it.
const COUNTED: &str = if cfg!(feature = "native") {
    "The game's tags are not read yet, so this counts the level that is open and no other."
} else {
    "This counts the level that is open and no other: a page does not read what every level holds."
};
/// How many of the changes that are skipped are listed.
const SKIPPED: usize = 8;
/// How many packages the picker shows at once.
const SHOWN: usize = 6;

fn gap(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    end_at(ui, [x, y + space::WORD]);
}

/// Ask which `.h2pkg` to open, and read it: [`import_dialog`] shows it.
/// With no `dialogs`, nothing opens. In the browser the page's picker hands
/// the file in later (`web::shell`).
pub(super) fn ask_import(app: &mut App, dialogs: bool) {
    if !dialogs {
        return;
    }
    #[cfg(not(feature = "native"))]
    app.start.ask(crate::web::start::Ask::Package);
    #[cfg(feature = "native")]
    {
        let ask = crate::ui::file_dialog::FileDialog::new().set_title("Import a package").add_filter("Package", &[::workspace::h2pkg::EXT]);
        if let Some(path) = ask.pick_file()
            && let Err(why) = app.import_read(&path)
        {
            app.error(why);
        }
    }
}

/// The import preflight, modal while an archive is read.
pub(super) fn import_dialog(ui: &Ui, app: &mut App) {
    let Some(open) = app.patch_state.import.clone() else { return };
    if !ui.is_popup_open(IMPORT) {
        ui.open_popup(IMPORT);
    }
    let Some(_dialog) = crate::ui::kit::dialog::auto_dialog(ui, IMPORT, None) else {
        app.patch_state.import = None;
        return;
    };
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let w = crate::ui::kit::dialog::dialog_width(ui, size::FORM_W);
    let warn = |words: &str| {
        gap(ui);
        feedback::explain(ui, Level::Warning, words, w);
    };
    let a = &open.archive;
    let plural = crate::app::frame::plural;
    paragraph(ui, &format!("{}: {} and {}.", a.name, plural(a.patches.len(), "change", "changes"), plural(a.files.len(), "file", "files")), t::TEXT, w);
    if let Some(p) = &open.preflight {
        gap(ui);
        paragraph(ui, &p.summary, t::DIM, w);
        for (map, _, why) in p.skipped.iter().take(SKIPPED) {
            paragraph(ui, &format!("{} skips a change: {why}", app.name_of_map(map)), t::DIM, w);
        }
        if p.skipped.len() > SKIPPED {
            paragraph(ui, &format!("and {} more", p.skipped.len() - SKIPPED), t::DIM, w);
        }
    }
    if !open.tree && !a.patches.is_empty() {
        warn(COUNTED);
    }
    if !open.requires_missing.is_empty() {
        warn(&format!("It needs {}, which you do not have.", open.requires_missing.join(", ")));
    }
    if a.exists {
        warn(&format!("You have {} already. This one takes its place. History can bring yours back.", a.name));
    }
    gap(ui);
    match menu::dialog_foot(ui, "import", if a.exists { "Replace" } else { "Import" }, a.exists, None) {
        Some(true) => match app.import_apply(a.exists) {
            Ok(_) => ui.close_current_popup(),
            Err(why) => app.error(why),
        },
        Some(false) => {
            app.patch_state.import = None;
            ui.close_current_popup();
        }
        None => {}
    }
}

/// The package picker, while it is open: a package of yours, or a new one
/// made from the name that is typed. A Create that fails keeps the name and
/// says why under it (`App::choose_edit_target`).
pub(super) fn picker_dialog(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if app.edits.picker.is_some() && !ui.is_popup_open(PICKER) {
        ui.open_popup(PICKER);
    }
    let Some(_dialog) = crate::ui::kit::dialog::auto_dialog(ui, PICKER, None) else { return };
    let Some(mut picker) = app.edits.picker.take() else {
        ui.close_current_popup();
        return;
    };
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let w = crate::ui::kit::dialog::dialog_width(ui, size::FORM_W);
    let mut answer = None;
    let packages = app.package_summaries();
    if !packages.is_empty() {
        paragraph(ui, "Saves go to the package you pick.", t::TEXT, w);
        gap(ui);
        let working = app.edit_target();
        scroll(ui, "##edit-target-list", [w, packages.len().min(SHOWN) as f32 * size::ROW], || {
            for s in packages.iter() {
                let id = format!("edit-target-{}", s.id);
                let on = working.as_deref().map_or(s.unsorted(), |w| w == s.id);
                let hit = Row::new(&id, &s.name).icon(Icon::Package).note(&s.line()).list().selected(on, true).does("Saves go to it from here on").show(ui);
                if hit.clicked {
                    answer = Some(EditChoice::Existing(s.id.clone()));
                }
            }
        });
        gap(ui);
    }
    paragraph(ui, "Or make a new one. It needs a name.", t::TEXT, w);
    gap(ui);
    if std::mem::take(&mut picker.focus) {
        ui.set_keyboard_focus_here();
    }
    let tip = Tip::new("Name", "What the new package is called");
    if TextField::new("edit-target-name", tip, "The new package's name", w).show(ui, &mut picker.new_name) {
        picker.error = None;
    }
    let returned = returned(ui);
    // The ID the name makes is checked before anything closes: for one that
    // is taken there is that package, or the next ID that is free.
    let check = new_package(&picker.new_name, &app.known_packages());
    if let Some(why) = &picker.error {
        gap(ui);
        feedback::explain(ui, Level::Error, why, w);
    } else if let NewPackage::Free(id) = &check {
        gap(ui);
        paragraph(ui, &format!("Its package ID will be {id}."), t::DIM, w);
    } else if let NewPackage::Taken { id, name, local, free } = &check {
        gap(ui);
        feedback::explain(ui, Level::Warning, &format!("{name} has the package ID {id} already."), w);
        gap(ui);
        if *local && Row::new("edit-target-existing", &format!("Use {name}")).icon(Icon::Package).does("Saves go to the package that is there").show(ui).clicked {
            answer = Some(EditChoice::Existing(id.clone()));
        }
        if Row::new("edit-target-free", &format!("Make it as {free}")).icon(Icon::New).does("Makes the package with an ID that is free").show(ui).clicked {
            answer = Some(EditChoice::NewAs(picker.new_name.clone(), free.clone()));
        }
    }
    gap(ui);
    match menu::dialog_foot_typed(ui, "edit-target", "Make the package", check.refusal().as_deref(), returned) {
        Some(true) => answer = Some(EditChoice::New(picker.new_name.clone())),
        Some(false) => answer = Some(EditChoice::Cancel),
        None => {}
    }
    if ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        answer = Some(EditChoice::Cancel);
    }
    if let Some(choice) = answer {
        actions.push(Action::ChooseEditTarget(choice));
    }
    app.edits.picker = Some(picker);
}
