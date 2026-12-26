//! **Saves to** in the toolbar (docs/apps/studio/frame.md, "Saves to"):
//! the working package (the one saves go to; **Unsorted**, the local
//! `scratch`, when none is chosen). Its tip says how many changes it holds
//! and how many edits are unsaved. Its list: the working package,
//! Unsorted, the five packages written last, **All packages...**, **New
//! package...**, **Save to** (one Save elsewhere, the working package left
//! as it is) and **Open Changes**. While saves go to Unsorted and it holds
//! changes, the name is amber.
//!
//! The Packages bench below it lists the stack in load order with each
//! package's switch, order, export and what overrides what, and
//! **Import…** reads a `.h2pkg` and shows its preflight before anything is
//! written.
//!
//! The reads and writes are `app::package_stack`'s and `app::changes`';
//! this file draws them.
use dear_imgui_rs::Ui;

use super::controls;
use super::kit::field::Combo;
use super::kit::icon::Icon;
use super::kit::menu::{self, MenuRow};
use super::kit::tips::Tip;
use super::kit::tokens as t;
use crate::app::changes::Summary;
use crate::app::{Action, App, EditChoice};
use crate::theme;

const IMPORT: &str = "Import package##bar-import";

/// The box's ID: its list is `##bar-writes-list` ([`Combo::list`]).
const CHIP: &str = "bar-writes";

/// How many packages the list has besides the working one and Unsorted.
const RECENT: usize = 5;

/// What the stack and the list ask of the app this frame.
#[derive(Clone)]
enum Ask {
    Toggle(String, bool),
    Move(String, i32),
    Export(String),
    Import,
    Scratch,
    NewPackage,
    Choose(String),
    /// Open the Packages page: **All packages...** and **Open Changes**.
    Stack,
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
pub(super) fn saves_to(ui: &Ui, app: &mut App, width: f32, dialogs: bool, actions: &mut Vec<Action>) {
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
            ask = Some(Ask::Stack);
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
        if MenuRow::new("writes-changes", "&Open Changes").does("Every package's changes, and the stack").show(ui) {
            ask = Some(Ask::Stack);
        }
    });
    if let Some(ask) = ask {
        run(app, ask, dialogs, actions);
    }
}

/// The Changes page's **Stack** tab (`ui/changes_page.rs`): every package
/// in load order with its switch, Up, Down and Export, and what each
/// overrides.
pub(super) fn stack_body(ui: &Ui, app: &mut App, dialogs: bool, actions: &mut Vec<Action>) {
    let mut ask = None;
    stack(ui, app, &mut ask);
    if let Some(ask) = ask {
        run(app, ask, dialogs, actions);
    }
    ui.text_disabled("Tick a package: the maps it names rebuild; the game takes it live or asks to reload.");
}

/// The Changes page's **Import…**: pick a `.h2pkg` and show its preflight.
pub(super) fn ask_import(app: &mut App, dialogs: bool, actions: &mut Vec<Action>) {
    run(app, Ask::Import, dialogs, actions);
}

/// The stack's rows.
fn stack(ui: &Ui, app: &mut App, ask: &mut Option<Ask>) {
    let rows = app.package_stack();
    let overrides = app.stack_overrides();
    for r in &rows {
        let _id = ui.push_id(r.id.as_str());
        let mut on = r.on;
        let locked = r.always_on;
        let disabled = theme::off_if(ui, locked, "This package is always on");
        if theme::checkbox(ui, "##on", &mut on) {
            *ask = Some(Ask::Toggle(r.id.clone(), on));
        }
        drop(disabled);
        ui.same_line();
        ui.text(crate::app::package_stack::row_line(r));
        if r.target {
            ui.same_line();
            ui.text_disabled("saves go here");
        }
        if let Some(why) = &r.why {
            ui.same_line();
            ui.text_colored(theme::WARN, why);
        }
        if !r.builtin {
            ui.same_line();
            if controls::ghost(ui, "Up", "up") {
                *ask = Some(Ask::Move(r.id.clone(), -1));
            }
            ui.same_line();
            if controls::ghost(ui, "Down", "down") {
                *ask = Some(Ask::Move(r.id.clone(), 1));
            }
            ui.same_line();
            let unsorted = theme::off(ui, (r.id == crate::app::patch_store::SCRATCH).then_some(crate::app::patch_store::UNSORTED_OFF));
            if controls::ghost(ui, "Export", "export") {
                *ask = Some(Ask::Export(r.id.clone()));
            }
            drop(unsorted);
        }
        for o in overrides.iter().filter(|o| o.loser.0 == r.id || o.winner.0 == r.id) {
            let text = if o.loser.0 == r.id {
                format!("    {} is overridden by {} ({})", o.path, o.winner.0, o.winner.1)
            } else {
                format!("    {} overrides {} ({})", o.path, o.loser.0, o.loser.1)
            };
            ui.text_disabled(text);
        }
    }
}

fn run(app: &mut App, ask: Ask, dialogs: bool, actions: &mut Vec<Action>) {
    let done = match ask {
        Ask::Toggle(id, on) => app.stack_toggle(&id, on).map(|_| ()),
        Ask::Move(id, by) => app.stack_move(&id, by).map(|_| ()),
        Ask::Export(id) => app.export_h2pkg(&id, None).map(|path| {
            app.info(format!("exported {id} to {}", path.display()));
        }),
        Ask::Import => {
            if !dialogs {
                return;
            }
            match crate::ui::file_dialog::FileDialog::new()
                .set_title("Import a package")
                .add_filter("Package", &[::workspace::h2pkg::EXT])
                .pick_file()
            {
                Some(path) => app.import_read(&path).map(|_| ()),
                None => Ok(()),
            }
        }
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
        Ask::Stack => {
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
    let Some(open) = app.patch_state.import.clone() else {
        return;
    };
    if !ui.is_popup_open(IMPORT) {
        ui.open_popup(IMPORT);
    }
    let mut shown = true;
    let Some(_modal) = controls::auto_dialog(ui, IMPORT, Some(&mut shown)) else {
        if !shown {
            app.patch_state.import = None;
        }
        return;
    };
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + controls::dialog_width(ui, 480.0));
    let a = &open.archive;
    theme::section(ui, format!("{} ({})", a.name, a.id));
    ui.text_disabled(format!("{} files, {} patches", a.files.len(), a.patches.len()));
    ui.separator();
    let summary = open
        .preflight
        .as_ref()
        .map_or("no patches", |p| p.summary.as_str());
    ui.text(summary);
    if !open.tree && !a.patches.is_empty() {
        ui.text_colored(theme::WARN, "No tag tree here: the counts are for the open scenario only.");
    }
    if let Some(p) = &open.preflight {
        for (map, id, why) in p.skipped.iter().take(8) {
            ui.text_disabled(format!("  {map}: {id} skipped, {why}"));
        }
        if p.skipped.len() > 8 {
            ui.text_disabled(format!("  and {} more", p.skipped.len() - 8));
        }
    }
    if !open.requires_missing.is_empty() {
        ui.text_colored(
            theme::WARN,
            format!("Requires {}, which is not here.", open.requires_missing.join(", ")),
        );
    }
    if a.exists {
        ui.text_colored(theme::WARN, "A package of this id is here: importing replaces it.");
    }
    ui.text_disabled("Enable the package after importing to use it.");
    drop(wrap);
    ui.separator();
    let (cancel, apply) = controls::action_group(ui, |row| {
        let cancel = row.button("Cancel##import-cancel", theme::ButtonKind::Ghost) || ui.is_key_pressed(dear_imgui_rs::Key::Escape);
        let apply = if a.exists {
            row.button("Replace##import-go", theme::ButtonKind::Danger)
        } else {
            row.button("Import##import-go", theme::ButtonKind::Primary)
        };
        (cancel, apply)
    });
    if cancel {
        app.patch_state.import = None;
        ui.close_current_popup();
    } else if apply {
        match app.import_apply(a.exists) {
            Ok(_) => ui.close_current_popup(),
            Err(e) => app.error(e),
        }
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
