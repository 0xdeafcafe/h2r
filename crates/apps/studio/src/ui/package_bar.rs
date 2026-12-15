//! The package part of the global bar (docs/apps/studio/frame.md, "The global
//! bar"): **Package ▾**, labelled with the package edits go to (**Local
//! scratch** when none is chosen: the local `scratch`), lists
//! **Local scratch**, the other local packages, **New package…** and **Enabled
//! packages…**, the way to the Packages bench, where the stack is in load
//! order with each package's switch, order, export and what overrides what, and
//! **Import…** reads a `.h2pkg` and shows its preflight before anything is
//! written. When the running game does not have a change until its map is
//! reloaded, the bar says how many and offers **Reload map**.
//!
//! The reads and writes are `app::package_stack`'s; this file draws them.
use crate::ui::controls::{self, MenuItem};
use dear_imgui_rs::Ui;

use super::play::PlayUi;
use crate::app::{Action, App, EditChoice};
use crate::play::pair::Request;
use crate::play::{Apply, LinkView};
use crate::theme::{self, icon};

const IMPORT: &str = "Import package##bar-import";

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
    /// Open the Packages bench.
    Stack,
    /// The write target picked again: nothing to do.
    Stay,
}

/// What the Package menu says before its ▾: the package edits go to, or
/// **Local scratch** while they go to the scratch one, as the pages' write
/// chips say it (`patch_store::package_label`).
fn writes_label(app: &App) -> String {
    match app.edit_target() {
        None => crate::app::patch_store::SCRATCH_LABEL.to_owned(),
        Some(id) => target_name(&app.local_packages(), &id).unwrap_or_else(|| app.write_target_name()),
    }
}

/// The display name of local package `id`, the bar's label: a rename shows
/// at once, and the tooltip adds the id it keeps.
fn target_name(locals: &[(String, String)], id: &str) -> Option<String> {
    locals
        .iter()
        .find(|(local, name)| local == id && !name.is_empty())
        .map(|(_, name)| name.clone())
}

// Leave space for command search and the game link on a laptop.
const LABEL_LIMIT: f32 = 180.0;

/// The width the bar's package controls take, with the spacing between them.
pub(super) fn width(ui: &Ui, app: &App) -> f32 {
    let mut w = super::controls::menu_width(ui, &theme::fit(ui, &writes_label(app), LABEL_LIMIT));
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
    let target_name = writes_label(app);
    let label = controls::fit_text(ui, &target_name, LABEL_LIMIT);
    let named = match app.edit_target().filter(|id| *id != target_name) {
        Some(id) => format!("{target_name} (package ID {id})"),
        None => target_name.clone(),
    };
    let tip = format!("{named}\nWhere edits are written, and the packages that are on");
    let picked = controls::rich_menu(ui, &label, "bar-writes", &tip, || {
        let target = app.edit_target();
        let mut rows = vec![
            MenuItem::new(Ask::Scratch, "writes-scratch", icon::PACKAGE, crate::app::patch_store::SCRATCH_LABEL, "ick's own local package, made on the first edit")
                .current(target.is_none())
                .row(),
        ];
        for (id, name) in app.local_packages() {
            if id == crate::app::patch_store::SCRATCH {
                continue;
            }
            let on = target.as_deref() == Some(id.as_str());
            // The package in effect again changes nothing.
            let key = if on { Ask::Stay } else { Ask::Choose(id.clone()) };
            rows.push(
                MenuItem::new(key, format!("writes-{id}"), icon::PACKAGE, name, "Write every edit into this local package")
                    .current(on)
                    .row(),
            );
        }
        let listed = &app.package_set().listed;
        let on = listed.iter().filter(|l| l.on).count();
        rows.extend([
            MenuItem::new(Ask::NewPackage, "writes-new", icon::PLUS, "New package\u{2026}", "Make a local package and send edits there").row(),
            MenuItem::new(
                Ask::Stack,
                "writes-stack",
                icon::LAYERS,
                "Enabled packages\u{2026}",
                format!("{on} of {} on: switch them and set their load order", listed.len()),
            )
            .row(),
        ]);
        rows
    });
    match picked {
        Some(Ask::Stack) => {
            let target = app.write_target_name();
            super::frame::hop(app, crate::app::graph::Address::Other { kind: "pkg".into(), rest: target });
        }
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
    let path = format!("Every map, every level, the game \u{b7} edits go to {writes}");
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
            ui.text_disabled("writes here");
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
            if controls::ghost(ui, "Export", "export") {
                *ask = Some(Ask::Export(r.id.clone()));
            }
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
        // The menu handles these itself.
        Ask::Stack | Ask::Stay => Ok(()),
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

    #[test]
    fn the_bar_names_scratch_as_the_pages_do() {
        let t = crate::app::map_cards_tests::Temp::new("bar-scratch");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        assert_eq!(app.edit_target(), None);
        assert_eq!(writes_label(&app), crate::app::patch_store::package_label(crate::app::patch_store::SCRATCH));
    }

    #[test]
    fn the_bar_names_the_target_by_its_display_name_after_a_rename() {
        let t = crate::app::map_cards_tests::Temp::new("bar-named");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let data = app.data_root();
        crate::app::package_doc::new(&data, "ux-5", "Review").unwrap();
        crate::app::package_doc::edit_target(&data, Some("ux-5"), false).unwrap();
        app.packages_changed();
        assert_eq!(writes_label(&app), "Review");
        app.dispatch(Action::PackageCommand {
            method: studio_proto::method::PACKAGE_SET,
            params: serde_json::json!({"id": "ux-5", "path": "name", "value": "ReviewUX"}),
        });
        assert_eq!(writes_label(&app), "ReviewUX");
        assert_eq!(target_name(&[("a".into(), String::new())], "a"), None, "an empty name falls back");
    }
}
