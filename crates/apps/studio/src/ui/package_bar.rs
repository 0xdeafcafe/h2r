//! **Saves to** in the toolbar (docs/apps/studio/frame.md, "Saves to"):
//! the working package (the one saves go to; **Unsorted**, the local
//! `scratch`, when none is chosen). Its tip says how many changes it holds
//! and how many edits are unsaved. Its list: the working package,
//! Unsorted, the five packages written last, **All packages...**, **New
//! package...**, **Save to** (one Save elsewhere, the working package left
//! as it is) and **Open Changes**. While saves go to Unsorted and it holds
//! changes, the name is amber.
//!
//! [`ask_import`] reads a `.h2pkg`, and [`import_dialog`] shows what it would
//! do before anything is written.
//!
//! The reads and writes are `app::package_stack`'s and `app::changes`';
//! this file draws them.
use dear_imgui_rs::{StyleVar, Ui};

use super::controls;
use super::kit::feedback::{self, Level};
use super::kit::field::Combo;
use super::kit::icon::Icon;
use super::kit::menu::{self, MenuRow};
use super::kit::tips::Tip;
use super::kit::tokens::{self as t, size, space};
use super::kit::touch::end_at;
use super::kit::words::paragraph;
use crate::app::changes::Summary;
use crate::app::{Action, App, EditChoice};

const IMPORT: &str = "Import a package###bar-import";
/// How many of the changes that are skipped are listed.
const SKIPPED: usize = 8;

/// The box's ID: its list is `##bar-writes-list` ([`Combo::list`]).
const CHIP: &str = "bar-writes";

/// How many packages the list has besides the working one and Unsorted.
const RECENT: usize = 5;

/// What the list asks of the app.
#[derive(Clone)]
enum Ask {
    Scratch,
    NewPackage,
    Choose(String),
    /// Open the Changes page: **All packages...** and **Open Changes**.
    Changes,
    /// One Save of every unsaved edit to this package.
    SaveTo(String),
    /// The working package picked again: nothing to do.
    Stay,
}

/// Whether the box is amber: saves go to Unsorted and it holds changes,
/// saved and not yet in a package that can be released.
fn amber(working: &Summary) -> bool {
    working.unsorted() && working.changes > 0
}

/// What the box says of itself: the package, what it holds, and where the
/// unsaved edits go.
fn holds(working: &Summary, unsaved: usize) -> String {
    let id = if working.unsorted() || working.id == working.name { String::new() } else { format!(" (package ID {})", working.id) };
    let mut out = format!("Saves go to {}{id}: {}", working.name, working.line());
    if unsaved > 0 {
        out.push_str(&format!(". {} \u{2192} {} at the next Save", crate::app::frame::plural(unsaved, "unsaved edit", "unsaved edits"), working.name));
    }
    out
}

/// A package in the list under the box.
struct Pick {
    ask: Ask,
    id: String,
    words: String,
    does: String,
    on: bool,
}

/// The working package, Unsorted and the five written last.
fn packages(app: &App, working: &Summary) -> Vec<Pick> {
    let all = app.package_summaries();
    let row = |s: &Summary| Pick {
        ask: if s.id == working.id {
            Ask::Stay
        } else if s.unsorted() {
            Ask::Scratch
        } else {
            Ask::Choose(s.id.clone())
        },
        id: format!("writes-{}", s.id),
        words: s.name.clone(),
        does: s.line(),
        on: s.id == working.id,
    };
    let mut rows = vec![row(working)];
    rows.extend(all.iter().find(|s| s.unsorted() && s.id != working.id).map(row));
    rows.extend(all.iter().filter(|s| !s.unsorted() && s.id != working.id).take(RECENT).map(row));
    rows
}

/// Every other package, each for one Save that leaves the working one.
fn elsewhere(app: &App, working: &Summary) -> Vec<Pick> {
    let all = app.package_summaries();
    all.iter()
        .filter(|s| s.id != working.id)
        .map(|s| Pick {
            ask: Ask::SaveTo(s.id.clone()),
            id: format!("writes-save-to-{}", s.id),
            words: s.name.clone(),
            does: format!("Save the unsaved edits to {} once", s.name),
            on: false,
        })
        .collect()
}

/// What the bar says while the running game has not got a change.
pub(super) fn waiting_text(n: usize) -> String {
    format!("{} on a reload", crate::app::frame::plural(n, "change waits", "changes wait"))
}

/// The package saves go to, as the toolbar's combo at the cursor.
pub(super) fn saves_to(ui: &Ui, app: &mut App, width: f32, actions: &mut Vec<Action>) {
    let working = app.working_summary();
    let unsaved = app.unsaved_count();
    let holds = holds(&working, unsaved);
    let tip = Tip::new("Saves to", "Picks the package a save goes to").note(&holds);
    let ink = if amber(&working) { t::GOLD } else { t::TEXT };
    let mut ask: Option<Ask> = None;
    Combo::new(CHIP, tip, &working.name, width).bar().icon(Icon::Package).ink(ink).list(ui, || {
        for p in packages(app, &working) {
            if MenuRow::new(&p.id, &p.words).does(&p.does).icon(Icon::Package).radio(p.on).show(ui) {
                ask = Some(p.ask);
            }
        }
        let all = app.package_summaries();
        let on = all.iter().filter(|s| s.on).count();
        let does = format!("{} packages, {on} on: search, switch and order them", all.len());
        if MenuRow::new("writes-all", "&All packages...").does(&does).show(ui) {
            ask = Some(Ask::Changes);
        }
        menu::rule(ui);
        if MenuRow::new("writes-new", "&New package...").does("Makes a package and saves to it").icon(Icon::New).show(ui) {
            ask = Some(Ask::NewPackage);
        }
        let off = (unsaved == 0).then_some("Nothing is unsaved");
        menu::sub(ui, "writes-save-to", "Save to", "Saves the unsaved edits to another package once", off, || {
            for p in elsewhere(app, &working) {
                if MenuRow::new(&p.id, &p.words).does(&p.does).icon(Icon::Package).show(ui) {
                    ask = Some(p.ask);
                }
            }
        });
        if MenuRow::new("writes-changes", "&Open Changes").does("Every package's changes, and the order they load in").show(ui) {
            ask = Some(Ask::Changes);
        }
    });
    if let Some(ask) = ask {
        run(app, ask, actions);
    }
}

/// Ask which `.h2pkg` to import, and read it: [`import_dialog`] shows it.
/// With no `dialogs`, nothing opens.
pub(super) fn ask_import(app: &mut App, dialogs: bool) {
    if !dialogs {
        return;
    }
    let ask = crate::ui::file_dialog::FileDialog::new().set_title("Import a package").add_filter("Package", &[::workspace::h2pkg::EXT]);
    if let Some(path) = ask.pick_file()
        && let Err(why) = app.import_read(&path)
    {
        app.error(why);
    }
}

fn run(app: &mut App, ask: Ask, actions: &mut Vec<Action>) {
    let done = match ask {
        Ask::Scratch => {
            let data = app.data_root();
            crate::app::package_doc::edit_target(&data, None, true)
                .map(|_| app.packages_changed())
                .map_err(|e| e.to_string())
        }
        Ask::NewPackage => {
            app.edits.open_picker();
            Ok(())
        }
        Ask::Choose(id) => {
            actions.push(Action::ChooseEditTarget(EditChoice::Existing(id)));
            Ok(())
        }
        Ask::SaveTo(id) => {
            app.save_all_to(&id);
            Ok(())
        }
        Ask::Changes => {
            let target = app.write_target_name();
            super::frame::hop(app, crate::app::graph::Address::Other { kind: "pkg".into(), rest: target });
            Ok(())
        }
        Ask::Stay => Ok(()),
    };
    if let Err(e) = done {
        app.error(e);
    }
}

/// The import preflight, modal while an archive is read.
pub(super) fn import_dialog(ui: &Ui, app: &mut App) {
    let Some(open) = app.patch_state.import.clone() else { return };
    if !ui.is_popup_open(IMPORT) {
        ui.open_popup(IMPORT);
    }
    let Some(_dialog) = controls::auto_dialog(ui, IMPORT, None) else {
        app.patch_state.import = None;
        return;
    };
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let w = controls::dialog_width(ui, size::FORM_W);
    let gap = || {
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::WORD]);
    };
    let warn = |words: &str| {
        gap();
        feedback::explain(ui, Level::Warning, words, w);
    };
    let a = &open.archive;
    let plural = crate::app::frame::plural;
    paragraph(ui, &format!("{}: {} and {}.", a.name, plural(a.patches.len(), "change", "changes"), plural(a.files.len(), "file", "files")), t::TEXT, w);
    if let Some(p) = &open.preflight {
        gap();
        paragraph(ui, &p.summary, t::DIM, w);
        for (map, _, why) in p.skipped.iter().take(SKIPPED) {
            paragraph(ui, &format!("{} skips a change: {why}", app.name_of_map(map)), t::DIM, w);
        }
        if p.skipped.len() > SKIPPED {
            paragraph(ui, &format!("and {} more", p.skipped.len() - SKIPPED), t::DIM, w);
        }
    }
    if !open.tree && !a.patches.is_empty() {
        warn("The game's tags are not read yet, so this counts the level that is open and no other.");
    }
    if !open.requires_missing.is_empty() {
        warn(&format!("It needs {}, which you do not have.", open.requires_missing.join(", ")));
    }
    if a.exists {
        warn(&format!("You have {} already. Importing replaces all of it.", a.name));
    }
    gap();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::patch_store::{SCRATCH, SCRATCH_LABEL};

    #[test]
    fn the_box_names_unsorted_with_its_counts() {
        let t = crate::app::map_cards_tests::Temp::new("bar-scratch");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        assert_eq!(app.edit_target(), None);
        let working = app.working_summary();
        assert_eq!(working.name, SCRATCH_LABEL);
        assert!(!amber(&working), "an empty Unsorted is not amber");
        let full = Summary { changes: 5, ..working.clone() };
        assert!(amber(&full), "Unsorted holding changes is amber");
        assert_eq!(holds(&full, 3), "Saves go to Unsorted: 5 changes. 3 unsaved edits \u{2192} Unsorted at the next Save");
    }

    #[test]
    fn the_box_names_the_working_package_by_its_display_name_after_a_rename() {
        let t = crate::app::map_cards_tests::Temp::new("bar-named");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let data = app.data_root();
        crate::app::package_doc::new(&data, "ux-5", "Review").unwrap();
        crate::app::package_doc::edit_target(&data, Some("ux-5"), false).unwrap();
        app.packages_changed();
        assert_eq!(packages(&app, &app.working_summary())[0].words, "Review");
        app.dispatch(Action::PackageCommand {
            method: studio_proto::method::PACKAGE_SET,
            params: serde_json::json!({"id": "ux-5", "path": "name", "value": "ReviewUX"}),
        });
        assert_eq!(app.working_summary().name, "ReviewUX");
        assert!(!amber(&app.working_summary()), "a package of its own is never amber");
    }

    #[test]
    fn the_list_has_the_working_one_unsorted_and_five_recent() {
        let t = crate::app::map_cards_tests::Temp::new("bar-menu");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let data = app.data_root();
        for i in 0..7 {
            crate::app::package_doc::new(&data, &format!("p-{i}"), &format!("P {i}")).unwrap();
        }
        crate::app::package_doc::edit_target(&data, Some("p-3"), false).unwrap();
        app.packages_changed();
        let working = app.working_summary();
        let rows = packages(&app, &working);
        let ids: Vec<&str> = rows.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids[0], "writes-p-3", "the working package first: {ids:?}");
        assert!(rows[0].on && rows[1..].iter().all(|p| !p.on));
        assert_eq!(ids[1], format!("writes-{SCRATCH}"), "Unsorted second: {ids:?}");
        assert_eq!(ids.len(), 2 + RECENT, "{ids:?}");
        // Save to lists every other package, each a one-off Save.
        let once = elsewhere(&app, &working);
        assert_eq!(once.len(), 7, "Unsorted and the six others");
        assert!(once.iter().all(|p| p.id != "writes-save-to-p-3" && matches!(p.ask, Ask::SaveTo(_))));
    }
}
