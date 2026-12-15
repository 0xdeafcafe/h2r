//! The Patches list (docs/tools/workspace/tag-workspace.md, "Patches"): the
//! write target's patches, each with its op, the maps it applies to (drawn
//! in the warning colour when it is one level only), where it stands over
//! them, on and off, a maps picker that rescopes it and **Revert**. The
//! picker's counts (variants, skips, maps that lack the tag) are computed
//! before a scope is chosen (`App::picker_rows`). Drawn at the top of the
//! Patches window (`ui::play`), under [`unsaved`]: the unsaved documents
//! and drafts, the list Quit asks about, each with Review.
use crate::ui::controls;
use ::workspace::patches;
use content::package::Maps;
use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};

use crate::app::App;
use crate::theme;

const PICKER: &str = "Applies to##patch-maps";

/// What the frame's clicks ask of the patches.
enum Ask {
    Toggle(String, bool),
    Revert(String),
    Rescope(String, Maps),
}

/// The tag's last path segment, for a patch with no label.
fn short(tag: &str) -> String {
    let path = tag.split_once(':').map_or(tag, |(_, p)| p);
    format!(
        "{}:{}",
        tag.split(':').next().unwrap_or(""),
        path.rsplit('\\').next().unwrap_or(path)
    )
}

/// The unsaved documents and drafts, the one list Quit asks about
/// (`App::unsaved_rows`), each with **Review**, which goes to it. Whether
/// it drew any.
pub(super) fn unsaved(ui: &Ui, app: &mut App) -> bool {
    let rows = app.unsaved_rows();
    if rows.is_empty() {
        return false;
    }
    ui.text("Unsaved");
    ui.same_line();
    ui.text_colored(theme::FAINT, "\u{b7} Quit asks about these");
    let mut review = None;
    for (i, (edit, label)) in rows.iter().enumerate() {
        let _id = ui.push_id(i);
        ui.align_text_to_frame_padding();
        ui.text(format!("\u{2022} {label}"));
        ui.same_line();
        if controls::ghost(ui, "Review", "unsaved-review") {
            review = Some(edit.clone());
        }
    }
    if let Some(edit) = review {
        app.review_pending(&edit);
    }
    ui.separator();
    true
}

/// The write target's patches. `quiet` (unsaved rows drawn above) keeps
/// an empty list to one line, so the drawer never says it holds nothing.
pub(super) fn section(ui: &Ui, app: &mut App, quiet: bool) {
    let view = app.patch_view();
    // The package and what its patches reach: `Scratch · 0 maps`.
    let mut name = view.package.chars();
    let name: String = name.next().map_or_else(String::new, |c| c.to_uppercase().chain(name).collect());
    let reach = if view.receipt.is_empty() { "0 maps" } else { view.receipt.as_str() };
    ui.text(&name);
    ui.same_line();
    ui.text_colored(theme::FAINT, format!("\u{b7} {reach}"));
    if let Some(e) = &view.error {
        crate::ui::message::line(ui, "patches-1", e, theme::ERROR);
    }
    // The one empty line, drawn here: the Patches panel's own state (its
    // sentence stays for the API) is not drawn beside it.
    if view.rows.is_empty() && quiet {
        ui.text_disabled("No package patches yet");
    } else if view.rows.is_empty() {
        theme::empty_state(
            ui,
            theme::icon::PACKAGE,
            "No patches yet",
            "Edits you make in a package are listed here.",
        );
    }
    let mut ask: Option<Ask> = None;
    let mut open_picker: Option<String> = None;
    if !view.rows.is_empty()
        && let Some(_table) = ui.begin_table_with_flags("##patch-rows", 4, theme::table_flags())
    {
        ui.table_setup_column("On", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(32.0)));
        ui.table_setup_column("Patch", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(3.0)));
        ui.table_setup_column("Maps", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(2.0)));
        ui.table_setup_column("", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(64.0)));
        theme::table_head(ui, &[]);
        for r in &view.rows {
            let _id = ui.push_id(r.id.as_str());
            ui.table_next_row();
            ui.table_next_column();
            let mut on = r.on;
            if theme::checkbox(ui, "##on", &mut on) {
                ask = Some(Ask::Toggle(r.id.clone(), on));
            }
            ui.table_next_column();
            ui.align_text_to_frame_padding();
            let name = r.label.clone().unwrap_or_else(|| short(&r.tag));
            ui.text(format!("{}  {}  {}", r.id, r.op, name));
            if !r.summary.is_empty() {
                ui.text_disabled(&r.summary);
            }
            ui.table_next_column();
            if controls::ghost(ui, &format!("maps: {}", r.maps), "maps") {
                open_picker = Some(r.id.clone());
            }
            if r.level_only {
                ui.same_line();
                ui.text_colored(theme::WARN, "level only");
            }
            ui.text_disabled(r.effect);
            ui.table_next_column();
            if controls::ghost(ui, "Revert", "revert") {
                ask = Some(Ask::Revert(r.id.clone()));
            }
        }
    }
    if let Some(id) = open_picker {
        match app.open_picker_for(&view.package, &id) {
            Ok(()) => {
                ui.open_popup(PICKER);
            }
            Err(e) => app.error(e),
        }
    }
    if let Some(_popup) = ui.begin_popup(PICKER) {
        if let Some(pk) = app.patch_state.picker.clone() {
            ui.text(format!("Applies to  {}", pk.id));
            ui.separator();
            for r in &pk.rows {
                let label = format!("{}   {}##pick-{}", r.label, r.resolution.summary(), r.key);
                if ui.menu_item(label) {
                    ask = Some(Ask::Rescope(pk.id.clone(), r.maps.clone()));
                    ui.close_current_popup();
                }
            }
        }
    }
    if let Some(ask) = ask {
        let pkg = view.package.clone();
        let done = match ask {
            Ask::Toggle(id, on) => app.patches_edit(&pkg, |l| patches::toggle(l, &id, on)),
            Ask::Revert(id) => app.patches_edit(&pkg, |l| patches::revert(l, &id).map(|_| ())),
            Ask::Rescope(id, maps) => app.patches_edit(&pkg, |l| patches::rescope(l, &id, maps)),
        };
        if let Err(e) = done {
            app.error(e);
        }
    }
}
