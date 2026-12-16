//! The package chip in the global bar (docs/apps/studio/frame.md, "The
//! package chip"): `Package: Reach BR · 12  ● 3 unsaved ▾`, the working
//! package (the one saves go to; **Unsorted**, the local `scratch`, when
//! none is chosen), how many changes it holds and how many edits are
//! unsaved. Its menu: the working package, Unsorted, the five packages
//! written last, **All packages…**, **New package…**, **Save to ▸** (one
//! Save elsewhere, the working package left as it is) and **Open
//! Changes**. While saves go to Unsorted and it holds changes, the chip is
//! amber. When the running game does not have a change until its map is
//! reloaded, the bar says how many and offers **Reload map**.
//!
//! The Packages bench below it lists the stack in load order with each
//! package's switch, order, export and what overrides what, and
//! **Import…** reads a `.h2pkg` and shows its preflight before anything is
//! written.
//!
//! The reads and writes are `app::package_stack`'s and `app::changes`';
//! this file draws them.
use std::cell::Cell;

use crate::ui::controls::{self, MenuItem, MenuRow};
use dear_imgui_rs::Ui;

use super::play::PlayUi;
use crate::app::changes::Summary;
use crate::app::{Action, App, EditChoice};
use crate::play::pair::Request;
use crate::play::{Apply, LinkView};
use crate::theme::{self, icon};

const IMPORT: &str = "Import package##bar-import";

/// The chip's ID: its list is `##bar-writes-list` (`controls::menu`).
const CHIP: &str = "bar-writes";

/// How many packages the menu lists besides the working one and Unsorted.
const RECENT: usize = 5;

thread_local! {
    /// **Save to ▸** is open in the chip's menu.
    static SAVE_TO: Cell<bool> = const { Cell::new(false) };
}

/// What the stack and the Package menu ask of the app this frame.
#[derive(Clone)]
enum Ask {
    Toggle(String, bool),
    Move(String, i32),
    Export(String),
    Import,
    Scratch,
    NewPackage,
    Choose(String),
    /// Open the Packages page: **All packages…** and **Open Changes**.
    Stack,
    /// Open or close the **Save to ▸** rows.
    SaveToRows,
    /// One Save of every unsaved edit to this package.
    SaveTo(String),
    /// The working package picked again: nothing to do.
    Stay,
}

/// The chip's words: `Package: Reach BR · 12`, then `● 3 unsaved` while
/// anything is unsaved. The name is cut to [`LABEL_LIMIT`].
fn chip_text(ui: Option<&Ui>, working: &Summary, unsaved: usize) -> String {
    let name = match ui {
        Some(ui) => controls::fit_text(ui, &working.name, LABEL_LIMIT),
        None => working.name.clone(),
    };
    let mut text = format!("Package: {name} \u{b7} {}", working.changes);
    if unsaved > 0 {
        text.push_str(&format!("  \u{2022} {unsaved} unsaved"));
    }
    text
}

/// The chip is amber while saves go to Unsorted and it holds changes:
/// they are saved, and not yet in a package that can be released.
fn amber(working: &Summary) -> bool {
    working.unsorted() && working.changes > 0
}

/// The chip's tooltip: what the package is, and where the unsaved edits go.
fn chip_tip(working: &Summary, unsaved: usize) -> String {
    let id = if working.unsorted() || working.id == working.name { String::new() } else { format!(" (package ID {})", working.id) };
    let mut tip = format!("Saves go to {}{id}: {}", working.name, working.line());
    if unsaved > 0 {
        tip.push_str(&format!(". {} \u{2192} {} at the next Save", crate::app::frame::plural(unsaved, "unsaved edit", "unsaved edits"), working.name));
    }
    tip
}

/// The chip's menu (module docs).
fn menu_rows(app: &App, working: &Summary, unsaved: usize, save_to: bool) -> Vec<MenuRow<Ask>> {
    let all = app.package_summaries();
    let row = |s: &Summary| {
        let key = if s.id == working.id {
            Ask::Stay
        } else if s.unsorted() {
            Ask::Scratch
        } else {
            Ask::Choose(s.id.clone())
        };
        MenuItem::new(key, format!("writes-{}", s.id), icon::PACKAGE, s.name.clone(), s.line())
            .current(s.id == working.id)
            .row()
    };
    let mut rows = vec![row(working)];
    if let Some(unsorted) = all.iter().find(|s| s.unsorted() && s.id != working.id) {
        rows.push(row(unsorted));
    }
    rows.extend(all.iter().filter(|s| !s.unsorted() && s.id != working.id).take(RECENT).map(row));
    let on = all.iter().filter(|s| s.on).count();
    rows.push(
        MenuItem::new(Ask::Stack, "writes-all", icon::LAYERS, "All packages\u{2026}", format!("{} \u{b7} {on} on: search, switch and order them", crate::app::frame::plural(all.len(), "package", "packages")))
            .row(),
    );
    rows.push(MenuRow::Rule);
    rows.push(MenuItem::new(Ask::NewPackage, "writes-new", icon::PLUS, "New package\u{2026}", "Make a package and save to it").row());
    let off = (unsaved == 0).then_some("Nothing is unsaved");
    rows.push(
        MenuItem::new(Ask::SaveToRows, "writes-save-to", icon::SAVE, "Save to", "Save the unsaved edits to another package once")
            .submenu()
            .off(off)
            .row(),
    );
    if save_to && off.is_none() {
        for s in all.iter().filter(|s| s.id != working.id) {
            rows.push(
                MenuItem::new(Ask::SaveTo(s.id.clone()), format!("writes-save-to-{}", s.id), icon::SAVE, format!("    {}", s.name), format!("    Save {} here once", crate::app::frame::plural(unsaved, "unsaved edit", "unsaved edits")))
                    .row(),
            );
        }
    }
    rows.push(MenuItem::new(Ask::Stack, "writes-changes", icon::DIFF, "Open Changes", "Every package's changes, and the stack").row());
    rows
}

// Leave space for command search and the game link on a laptop.
const LABEL_LIMIT: f32 = 180.0;

/// The width the bar's package controls take, with the spacing between them.
pub(super) fn width(ui: &Ui, app: &App) -> f32 {
    let working = app.working_summary();
    let mut w = super::controls::menu_width(ui, &chip_text(Some(ui), &working, app.unsaved_count()));
    if app.waiting_count() > 0 {
        w += ui.calc_text_size(waiting_text(app.waiting_count()))[0]
            + ui.clone_style().item_spacing()[0]
            + controls::button_width(ui, "Reload map");
    }
    w
}

fn waiting_text(n: usize) -> String {
    format!("{} on a reload", crate::app::frame::plural(n, "change waits", "changes wait"))
}

/// Draw the buttons at the cursor, after the destinations.
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    play: &mut PlayUi,
    view: &LinkView,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    let mut ask: Option<Ask> = None;
    ui.same_line();
    let working = app.working_summary();
    let unsaved = app.unsaved_count();
    let label = chip_text(Some(ui), &working, unsaved);
    let tip = chip_tip(&working, unsaved);
    if !ui.is_popup_open(&format!("##{CHIP}-list")) {
        SAVE_TO.with(|s| s.set(false));
    }
    if amber(&working) {
        theme::tint_next_menu(theme::WARN);
    }
    let save_to = SAVE_TO.with(Cell::get);
    let picked = controls::rich_menu(ui, &label, CHIP, &tip, || menu_rows(app, &working, unsaved, save_to));
    match picked {
        Some(Ask::Stack) => {
            let target = app.write_target_name();
            super::frame::hop(app, crate::app::graph::Address::Other { kind: "pkg".into(), rest: target });
        }
        Some(Ask::SaveToRows) => SAVE_TO.with(|s| s.set(!s.get())),
        Some(Ask::Stay) | None => {}
        Some(pick) => ask = Some(pick),
    }
    let waiting = app.waiting_count();
    if waiting > 0 {
        ui.same_line();
        controls::readout(ui, &waiting_text(waiting), None);
        ui.same_line();
        let off = theme::off_if(ui, !view.paired, "Needs a game running");
        if super::controls::ghost(ui, "Reload map", "bar-reload") {
            play.play.request(Request::Apply(Apply::Reload));
        }
        drop(off);
        ui.set_item_tooltip("Read the map again with the packages as they are now");
    }
    if let Some(ask) = ask {
        run(app, ask, dialogs, actions);
    }
    import_dialog(ui, app);
}

/// The Packages bench: the kit's header (one **Packages** heading, what the
/// stack reaches and where edits go under it, and its commands in one
/// wrapping group), then the stack with its switches and order and what
/// each package overrides.
pub(super) fn stack_screen(ui: &Ui, app: &mut App, dialogs: bool, actions: &mut Vec<Action>) {
    let target = app.edit_target();
    let writes = crate::app::patch_store::package_label(target.as_deref().unwrap_or(crate::app::patch_store::SCRATCH));
    let path = format!("Every map, every level, the game \u{b7} saves go to {writes}");
    let commands = [
        controls::HeadAction { text: "Import\u{2026}", id: "packages-import", kind: theme::ButtonKind::Secondary, off: None },
        controls::HeadAction { text: "New package\u{2026}", id: "packages-new", kind: theme::ButtonKind::Secondary, off: None },
    ];
    let mut ask = match controls::page_header(ui, &controls::PageHead {
        glyph: (icon::PACKAGE, theme::DIM),
        title: "Packages",
        kind: "",
        path: &path,
        write: None,
        actions: &commands,
    }) {
        Some(0) => Some(Ask::Import),
        Some(1) => Some(Ask::NewPackage),
        _ => None,
    };
    stack(ui, app, &mut ask);
    if let Some(ask) = ask {
        run(app, ask, dialogs, actions);
    }
    ui.text_disabled("Tick a package or a patch: the maps it names rebuild; the game takes it live or asks to reload.");
}

/// The stack's rows in the open popup.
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
            match rfd::FileDialog::new()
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
        // The menu handles these itself.
        Ask::Stack | Ask::SaveToRows | Ask::Stay => Ok(()),
    };
    if let Err(e) = done {
        app.error(e);
    }
}

/// The import preflight, modal while an archive is read.
fn import_dialog(ui: &Ui, app: &mut App) {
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

    fn keys(rows: &[MenuRow<Ask>]) -> Vec<String> {
        rows.iter()
            .filter_map(|r| match r {
                MenuRow::Item(i) => Some(i.id.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_chip_names_unsorted_with_its_counts() {
        let t = crate::app::map_cards_tests::Temp::new("bar-scratch");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        assert_eq!(app.edit_target(), None);
        let working = app.working_summary();
        assert_eq!(working.name, SCRATCH_LABEL);
        assert_eq!(chip_text(None, &working, 0), "Package: Unsorted \u{b7} 0");
        assert_eq!(chip_text(None, &working, 3), "Package: Unsorted \u{b7} 0  \u{2022} 3 unsaved");
        assert!(!amber(&working), "an empty Unsorted is not amber");
        let full = Summary { changes: 5, ..working.clone() };
        assert!(amber(&full), "Unsorted holding changes is amber");
        assert_eq!(chip_tip(&full, 3), "Saves go to Unsorted: 5 changes. 3 unsaved edits \u{2192} Unsorted at the next Save");
    }

    #[test]
    fn the_chip_names_the_working_package_by_its_display_name_after_a_rename() {
        let t = crate::app::map_cards_tests::Temp::new("bar-named");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let data = app.data_root();
        crate::app::package_doc::new(&data, "ux-5", "Review").unwrap();
        crate::app::package_doc::edit_target(&data, Some("ux-5"), false).unwrap();
        app.packages_changed();
        assert_eq!(chip_text(None, &app.working_summary(), 0), "Package: Review \u{b7} 0");
        app.dispatch(Action::PackageCommand {
            method: studio_proto::method::PACKAGE_SET,
            params: serde_json::json!({"id": "ux-5", "path": "name", "value": "ReviewUX"}),
        });
        assert_eq!(app.working_summary().name, "ReviewUX");
        assert!(!amber(&app.working_summary()), "a package of its own is never amber");
    }

    #[test]
    fn the_menu_lists_working_unsorted_five_recent_then_the_commands() {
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
        let rows = menu_rows(&app, &working, 0, false);
        let ids = keys(&rows);
        assert_eq!(ids[0], "writes-p-3", "the working package first: {ids:?}");
        assert_eq!(ids[1], format!("writes-{SCRATCH}"), "Unsorted second: {ids:?}");
        let listed = ids.iter().filter(|i| i.starts_with("writes-p-")).count();
        assert_eq!(listed, 1 + RECENT, "the working one and five more: {ids:?}");
        assert_eq!(&ids[ids.len() - 4..], ["writes-all", "writes-new", "writes-save-to", "writes-changes"]);
        let MenuRow::Item(save_to) = rows.iter().find(|r| matches!(r, MenuRow::Item(i) if i.id == "writes-save-to")).unwrap() else { unreachable!() };
        assert_eq!(save_to.off.as_deref(), Some("Nothing is unsaved"));
        // Opened, Save to lists every other package, each a one-off Save.
        let rows = menu_rows(&app, &working, 2, true);
        let once: Vec<_> = keys(&rows).into_iter().filter(|i| i.starts_with("writes-save-to-")).collect();
        assert_eq!(once.len(), 7, "Unsorted and the six others: {once:?}");
        assert!(!once.contains(&"writes-save-to-p-3".to_owned()));
    }
}
