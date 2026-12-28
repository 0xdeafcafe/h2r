//! The dialogs of packages: what a `.h2pkg` that was opened would do before
//! anything is written ([`import_dialog`]), and where saves go
//! ([`picker_dialog`], from **New package...**).
//!
//! The reads and writes are `app::package_stack`'s and
//! `app::working_package`'s; this file draws them.

use super::kit::dialog::{Body, Dialog};
use super::kit::feedback::{self, Level};
use super::kit::icon::Icon;
use super::kit::layout;
use super::kit::row::Row;
use super::kit::tokens as t;
use super::kit::words::paragraph;
use crate::app::working_package::{EditChoice, NewPackage, Picker, new_package};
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
                d.ask(&format!("Replace your copy of {}?", a.name), "You can restore your copy from History.");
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

/// A search matches the displayed name and the id, in any word order.
fn matches_package(query: &str, id: &str, name: &str) -> bool {
    if query.is_empty() { return true; }
    let words = format!("{name} {id}").to_lowercase();
    query.split_whitespace().all(|word| words.contains(word))
}

pub(super) fn suggested_name(known: &[(String, String, bool)]) -> String {
    let base = "New package";
    match new_package(base, known) {
        NewPackage::Taken { free, .. } => format!("{base} {}", free.rsplit('-').next().unwrap_or_default()),
        _ => base.into(),
    }
}

/// A name collision can name the duplicate directly. A slug collision
/// between different display names still identifies the conflicting ID.
pub(super) fn package_name_issue(name: &str, known: &[(String, String, bool)]) -> Option<String> {
    let check = new_package(name, known);
    if matches!(&check, NewPackage::Taken { name: taken, .. } if taken.eq_ignore_ascii_case(name.trim())) {
        Some("There is a package called that already".into())
    } else {
        check.refusal()
    }
}

/// Both package pickers keep the draft in the first row. Filtering never
/// moves the keyboard from the search to that row.
pub(super) fn packages(d: &Body<'_>, app: &App, picker: &mut Picker, from: Option<&str>) {
    let (list, new, field, prefix, search) = if from.is_some() {
        ("##changes-move-to", "changes-move-new", "changes-move-name", "changes-move-to", "changes-move-find")
    } else {
        ("##edit-target-list", "edit-target-new", "edit-target-name", "edit-target", "edit-target-find")
    };
    let search_first = !(picker.creating && picker.focus);
    let searched = d.search_with_initial_focus(search, "Find a package", &mut picker.find, search_first);
    let query = picker.find.trim().to_lowercase();
    let all = app.package_summaries();
    let rows: Vec<_> = all.iter()
        .filter(|s| Some(s.id.as_str()) != from && matches_package(&query, &s.id, &s.name))
        .collect();
    let before = picker.selected.clone();
    if searched {
        picker.selected = rows.first().map(|s| s.id.clone());
        picker.creating = false;
        picker.error = None;
        picker.checked_name = false;
    }
    let on = picker.selected.as_ref().and_then(|id| rows.iter().position(|s| s.id == *id)).map_or(0, |i| i + 1);
    let at = d.step(on, rows.len() + 1);
    picker.selected = at.checked_sub(1).map(|i| rows[i].id.clone());
    if at == 0 && on != 0 {
        picker.focus = true;
        picker.creating = true;
    }
    if picker.selected.is_some() { picker.creating = false; }
    if picker.focus && picker.new_name.is_empty() && picker.error.is_none() {
        picker.new_name = suggested_name(&app.known_packages());
    }
    let issue = picker.error.clone().or_else(|| picker.checked_name.then(|| package_name_issue(&picker.new_name, &app.known_packages())).flatten());
    let editing = picker.creating;
    let draw = || {
        if editing {
            let (typed, left) = d.new_row(
                Icon::New,
                field,
                "The new package's name",
                &mut picker.new_name,
                &mut picker.focus,
                issue.as_deref(),
            );
            if typed {
                picker.error = None;
                picker.checked_name = false;
            }
            picker.checked_name |= left;
        } else if d.pick(
            Row::new(new, "New package…").icon(Icon::New).does("Makes a package with the name you type"),
            false,
        ) {
            picker.selected = None;
            picker.creating = true;
            picker.focus = true;
        }
        for (i, s) in rows.iter().enumerate() {
            let key = format!("{prefix}-{}", s.id);
            let count = match (s.changes, from) {
                (0, _) => "Empty".to_owned(),
                (n, Some(_)) => crate::app::frame::plural(n, "change", "changes"),
                (_, None) => s.line(),
            };
            let tip = if from.is_some() && s.release.is_some() {
                format!("Chooses this package. {}", s.line())
            } else {
                "Chooses this package".to_owned()
            };
            let row = Row::new(&key, &s.name).icon(Icon::Package).note(&count).does(&tip);
            if d.pick(row, at == i + 1) {
                picker.selected = Some(s.id.clone());
                picker.creating = false;
            }
        }
    };
    if editing {
        d.editable_list(list, rows.len() + 1, issue.as_deref(), draw);
    } else {
        d.list(list, rows.len() + 1, false, draw);
    }
    if before != picker.selected {
        picker.error = None;
        picker.checked_name = false;
    }
    if picker.selected.is_some() && let Some(why) = &picker.error {
        d.error(why);
    }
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
            packages(d, app, &mut picker, None);
            layout::column(ui, |column| {
                if picker.error.is_some() || !picker.creating {
                    return;
                }
                match new_package(&picker.new_name, &app.known_packages()) {
                    NewPackage::Free(id) => d.note(format!("Package ID {id}")),
                    NewPackage::Taken { id, name, local, free } if picker.checked_name => {
                        if local && column.put(|width| {
                            Row::new("edit-target-existing", &format!("Use {name}"))
                                .icon(Icon::Package)
                                .does("Saves go to this package")
                                .show_width(ui, width)
                                .clicked
                        })
                        {
                            answer = Some(EditChoice::Existing(id));
                        }
                        if column.put(|width| {
                            Row::new("edit-target-free", &format!("Make it as {free}"))
                                .icon(Icon::New)
                                .does("Makes the package with a free ID")
                                .show_width(ui, width)
                                .clicked
                        }) {
                            answer = Some(EditChoice::NewAs(picker.new_name.clone(), free));
                        }
                    }
                    NewPackage::Taken { .. } | NewPackage::Empty => {}
                }
            });
        });
        let off = picker.refusal(app);
        match d.action("edit-target", if picker.creating { "Make package" } else { "Use package" }, false, off.as_deref()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_search_uses_both_the_name_and_id() {
        assert!(matches_package("br night", "reach-br", "Night rifles"));
        assert!(!matches_package("br day", "reach-br", "Night rifles"));
        assert!(matches_package("", "scratch", "Unsorted"));
    }

    #[test]
    fn suggested_package_name_skips_ids_already_taken() {
        let known = [
            ("new-package".into(), "Night".into(), true),
            ("new-package-2".into(), "Day".into(), false),
        ];
        let name = suggested_name(&known);
        assert_eq!(name, "New package 3");
        assert!(new_package(&name, &known).refusal().is_none());
    }
}
