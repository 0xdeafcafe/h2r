//! The Patches list (docs/tools/workspace/tag-workspace.md, "Patches"): the
//! write target's patches, each with its op, the maps it applies to (drawn
//! in the warning colour when it is one level only), where it stands over
//! them, on and off, a maps picker that rescopes it and **Revert**. The
//! picker's counts (variants, skips, maps that lack the tag) are computed
//! before a scope is chosen (`App::picker_rows`). Drawn at the top of the
//! Patches window (`ui::play`).
use ::workspace::patches;
use content::package::Maps;
use dear_imgui_rs::Ui;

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

pub(super) fn section(ui: &Ui, app: &mut App) {
    let view = app.patch_view();
    ui.separator_with_text("Patches");
    ui.text(format!("Edits go to [{}]", view.package));
    if !view.receipt.is_empty() {
        ui.same_line();
        ui.text_disabled(format!("  {}", view.receipt));
    }
    if let Some(e) = &view.error {
        ui.text_colored(theme::ERROR, e);
    }
    if view.rows.is_empty() && view.error.is_none() {
        ui.text_disabled("No patches yet: an edit made with a package chosen is written here.");
    }
    let mut ask: Option<Ask> = None;
    let mut open_picker: Option<String> = None;
    for r in &view.rows {
        let _id = ui.push_id(r.id.as_str());
        let mut on = r.on;
        if ui.checkbox("##on", &mut on) {
            ask = Some(Ask::Toggle(r.id.clone(), on));
        }
        ui.same_line();
        let name = r.label.clone().unwrap_or_else(|| short(&r.tag));
        ui.text(format!("{}  {}  {}", r.id, r.op, name));
        ui.same_line();
        if r.level_only {
            ui.text_colored(theme::WARN, "level only");
            ui.same_line();
        }
        if ui.small_button(format!("maps: {}##maps", r.maps)) {
            open_picker = Some(r.id.clone());
        }
        ui.same_line();
        ui.text_disabled(r.effect);
        ui.same_line();
        if ui.small_button("Revert##revert") {
            ask = Some(Ask::Revert(r.id.clone()));
        }
        if !r.summary.is_empty() {
            ui.text_disabled(format!("    {}", r.summary));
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
