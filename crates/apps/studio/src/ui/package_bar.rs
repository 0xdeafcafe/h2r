//! The package part of the global bar (docs/apps/studio/frame.md, "The global
//! bar"): **Writes to ▾** names the package edits go to (`scratch` when none
//! is chosen) and lists the others, with how many packages are on and the
//! way to the Packages bench, where the stack is in load order with each
//! package's switch, order, export and what overrides what, and
//! **Import…** reads a `.h2pkg` and shows its preflight before anything is
//! written. When the running game does not have a change until its map is
//! reloaded, the bar says how many and offers **Reload map**.
//!
//! The reads and writes are `app::package_stack`'s; this file draws them.
use crate::ui::controls;
use dear_imgui_rs::Ui;

use super::play::PlayUi;
use crate::app::{Action, App, EditChoice};
use crate::play::pair::Request;
use crate::play::{Apply, LinkView};
use crate::theme;

const IMPORT: &str = "Import package##bar-import";

/// What the stack asks of the app this frame.
enum Ask {
    Toggle(String, bool),
    Move(String, i32),
    Export(String),
    Import,
    Scratch,
    NewPackage,
    Choose(String),
}

/// The Writes to menu's text, as drawn (before its ▾).
fn writes_label(app: &App) -> String {
    format!("Writes to {}", app.write_target_name())
}

/// The width the bar's package controls take, with the spacing between them.
pub(super) fn width(ui: &Ui, app: &App) -> f32 {
    let style = ui.clone_style();
    let pad = style.frame_padding()[0] * 2.0 + style.item_spacing()[0];
    let text = |s: &str| ui.calc_text_size(s)[0] + pad;
    let mut w = super::controls::menu_width(ui, &writes_label(app));
    if app.waiting_count() > 0 {
        w += text(&waiting_text(app.waiting_count())) + text("Reload map");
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
    let tip = "The package edits are written to, and the package stack";
    // The popup is as wide as its longest row and the check column, so the
    // Package stack row (its count changes) is never fitted too narrow and
    // clipped.
    {
        let listed = &app.package_set().listed;
        let on = listed.iter().filter(|l| l.on).count();
        let mut rows = vec![format!("Package stack: {on} of {} on", listed.len()), "scratch (default)".to_owned()];
        rows.extend(app.local_packages().into_iter().map(|(_, name)| name));
        let widest = rows.iter().map(|r| ui.calc_text_size(r)[0]).fold(0.0, f32::max);
        let min = widest + 2.0 * ui.clone_style().window_padding()[0] + 2.0 * ui.frame_height();
        super::controls::next_popup_size([min, 0.0], [f32::MAX, f32::MAX]);
    }
    if let Some(_popup) = super::controls::menu(ui, &writes_label(app), "bar-writes", tip) {
        ui.text_disabled("Edits go to");
        let target = app.edit_target();
        if ui.menu_item_enabled_selected_no_shortcut("scratch (default)###writes-scratch", target.is_none(), true) {
            ask = Some(Ask::Scratch);
        }
        for (id, name) in app.local_packages() {
            if id == crate::app::patch_store::SCRATCH {
                continue;
            }
            let on = target.as_deref() == Some(id.as_str());
            if ui.menu_item_enabled_selected_no_shortcut(format!("{name}###writes-{id}"), on, true) && !on {
                ask = Some(Ask::Choose(id));
            }
        }
        ui.separator();
        if ui.menu_item("New package…") {
            ask = Some(Ask::NewPackage);
        }
        ui.separator();
        let listed = &app.package_set().listed;
        let on = listed.iter().filter(|l| l.on).count();
        if ui.menu_item(format!("Package stack: {on} of {} on", listed.len())) {
            let target = app.write_target_name();
            super::frame::hop(app, crate::app::graph::Address::Other { kind: "pkg".into(), rest: target });
        }
    }
    let waiting = app.waiting_count();
    if waiting > 0 {
        ui.same_line();
        super::controls::readout(ui, &waiting_text(waiting), Some(theme::WARN));
        ui.same_line();
        let off = ui.begin_disabled_with_cond(!view.paired);
        if super::controls::action(ui, "Reload map", "bar-reload") {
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

/// The Packages bench (`[K]`): the stack with its switches and order, the
/// import, and what each package overrides.
pub(super) fn stack_screen(ui: &Ui, app: &mut App, dialogs: bool, actions: &mut Vec<Action>) {
    let t = crate::app::frame::NodeType::PACKAGE;
    ui.text_colored(t.colour(), "[K] PACKAGES");
    ui.same_line();
    ui.text_disabled("global: every map, every level, the game");
    ui.separator();
    let mut ask = None;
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
        let disabled = ui.begin_disabled_with_cond(locked);
        if theme::checkbox(ui, &"##on", &mut on) {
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
    ui.separator();
    if ui.button("Import...##import") {
        *ask = Some(Ask::Import);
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
    let Some(_modal) = ui.begin_modal_popup_config(IMPORT).begin() else {
        return;
    };
    let a = &open.archive;
    ui.text(format!("{} ({})", a.name, a.id));
    ui.text_disabled(format!("{} files, {} patches", a.files.len(), a.patches.len()));
    ui.separator();
    let summary = open
        .preflight
        .as_ref()
        .map_or("no patches", |p| p.summary.as_str());
    ui.text_wrapped(summary);
    if !open.tree && !a.patches.is_empty() {
        ui.text_colored(theme::WARN, "No tag tree here: the counts are for the open map only.");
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
    ui.text_disabled("It is off until you tick it.");
    ui.separator();
    let label = if a.exists { "Replace##import-go" } else { "Import##import-go" };
    if ui.button(label) {
        match app.import_apply(a.exists) {
            Ok(_) => {}
            Err(e) => app.error(e),
        }
        ui.close_current_popup();
    }
    ui.same_line();
    if ui.button("Cancel##import-cancel") {
        app.patch_state.import = None;
        ui.close_current_popup();
    }
}
