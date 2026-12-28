//! The dialogs of packages: what a `.h2pkg` that was opened would do before
//! anything is written ([`import_dialog`]), and where saves go
//! ([`picker_dialog`], from **New package...**).
//!
//! The reads and writes are `app::package_stack`'s and
//! `app::working_package`'s; this file draws them.

use super::kit::dialog::{Body, Dialog};
use super::kit::feedback::{self, Level};
use super::kit::icon::Icon;
use super::kit::row::Row;
use super::kit::tokens as t;
use super::kit::words::paragraph;
use crate::app::working_package::{EditChoice, NewPackage, new_package};
use crate::app::{Action, App};
use dear_imgui_rs::Ui;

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
        let ask = crate::ui::file_dialog::FileDialog::new()
            .set_title("Import a package")
            .add_filter("Package", &[::workspace::h2pkg::EXT]);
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
    let mut want = true;
    let a = &open.archive;
    let plural = crate::app::frame::plural;
    let lead = format!(
        "*{}* brings {} and {}.",
        a.name,
        plural(a.patches.len(), "change", "changes"),
        plural(a.files.len(), "file", "files")
    );
    Dialog::new(IMPORT).lead(&lead).show(ui, &mut want, |d| {
        d.body(|| {
            let w = d.width();
            let warn = |words: &str| feedback::explain(ui, Level::Warning, words, w);
            if let Some(p) = &open.preflight {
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
        });
        match d.action("import", if a.exists { "Replace" } else { "Import" }, a.exists, None) {
            Some(true) => match app.import_apply(a.exists) {
                Ok(_) => true,
                Err(why) => {
                    app.error(why);
                    false
                }
            },
            Some(false) => true,
            None => false,
        }
    });
    if !want {
        app.patch_state.import = None;
    }
}

/// Both package pickers put the name editor in the first row.
pub(super) fn packages(
    d: &Body<'_>,
    rows: &[(&str, &str, String)],
    selected: &mut Option<String>,
    name: &mut String,
    focus: &mut bool,
    moving: bool,
    issue: Option<&str>,
) -> bool {
    let (list, new, field, prefix) = if moving {
        ("##changes-move-to", "changes-move-new", "changes-move-name", "changes-move-to")
    } else {
        ("##edit-target-list", "edit-target-new", "edit-target-name", "edit-target")
    };
    let before = selected.clone();
    let on = selected.as_ref().map_or(0, |id| rows.iter().position(|r| r.0 == id).unwrap_or(0) + 1);
    let at = d.step(on.min(rows.len()), rows.len() + 1);
    *selected = at.checked_sub(1).map(|i| rows[i].0.to_owned());
    let mut typed = false;
    let draw = || {
        if at == 0 {
            typed = d.new_row(
                Icon::New,
                field,
                "The new package's name",
                name,
                std::mem::take(focus) || (before.is_some() && on == 1 && !rows.is_empty()),
                issue,
            );
        } else if d.pick(
            Row::new(new, "New package…").icon(Icon::New).does("Makes a package with the name you type"),
            false,
        ) {
            *selected = None;
            *focus = true;
        }
        for (i, (id, label, count)) in rows.iter().enumerate() {
            let key = format!("{prefix}-{id}");
            let row = Row::new(&key, label).icon(Icon::Package).note(count).does("Chooses this package");
            if d.pick(row, at == i + 1) {
                *selected = Some((*id).to_owned());
            }
        }
    };
    if at == 0 {
        d.editable_list(list, rows.len() + 1, issue, draw);
    } else {
        d.list(list, rows.len() + 1, false, draw);
    }
    typed || before != *selected
}

/// The package picker, while it is open: a package of yours, or a new one
/// made from the name that is typed. A Create that fails keeps the name and
/// says why under it (`App::choose_edit_target`).
pub(super) fn picker_dialog(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(mut picker) = app.edits.picker.take() else {
        if ui.is_popup_open(PICKER) {
            super::kit::dialog::close_popup_unshown(PICKER);
        }
        return;
    };
    let mut want = true;
    let mut answer = None;
    Dialog::new(PICKER).lead("Saves go to the package you pick.").show(ui, &mut want, |d| {
        d.body(|| {
            let all = app.package_summaries();
            let rows = all.iter().map(|s| (s.id.as_str(), s.name.as_str(), s.line())).collect::<Vec<_>>();
            let issue = picker.error.clone().or_else(|| match new_package(&picker.new_name, &app.known_packages()) {
                NewPackage::Taken { id, name, .. } => Some(format!("{name} has the package ID {id} already.")),
                _ => None,
            });
            if packages(d, &rows, &mut picker.selected, &mut picker.new_name, &mut picker.focus, false, issue.as_deref()) {
                picker.error = None;
            }
            if let Some(why) = &picker.error {
                if picker.selected.is_some() { d.error(why); }
            } else if picker.selected.is_none() {
                match new_package(&picker.new_name, &app.known_packages()) {
                    NewPackage::Free(id) => d.note(format!("Package ID {id}")),
                    NewPackage::Taken { id, name, local, free } => {
                        if local
                            && Row::new("edit-target-existing", &format!("Use {name}"))
                                .icon(Icon::Package)
                                .does("Saves go to this package")
                                .show(ui)
                                .clicked
                        {
                            answer = Some(EditChoice::Existing(id));
                        }
                        if Row::new("edit-target-free", &format!("Make it as {free}"))
                            .icon(Icon::New)
                            .does("Makes the package with a free ID")
                            .show(ui)
                            .clicked
                        {
                            answer = Some(EditChoice::NewAs(picker.new_name.clone(), free));
                        }
                    }
                    NewPackage::Empty => {}
                }
            }
        });
        let creating = picker.selected.is_none();
        let off = creating.then(|| new_package(&picker.new_name, &app.known_packages()).refusal()).flatten();
        match d.action("edit-target", if creating { "Make the package" } else { "Use package" }, false, off.as_deref()) {
            Some(true) => {
                answer = Some(
                    picker
                        .selected
                        .clone()
                        .map_or_else(|| EditChoice::New(picker.new_name.clone()), EditChoice::Existing),
                )
            }
            Some(false) => answer = Some(EditChoice::Cancel),
            None => {}
        }
        answer.is_some()
    });
    if let Some(choice) = answer {
        actions.push(Action::ChooseEditTarget(choice));
    }
    app.edits.picker = Some(picker);
}
