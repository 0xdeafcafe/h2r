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
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::theme::{self, ButtonKind};
use crate::ui::controls::drawer;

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
/// (`App::unsaved_rows`), each a drawer row with **Review**, which goes to
/// it (as a click on the row does). Whether it drew any.
pub(super) fn unsaved(ui: &Ui, app: &mut App) -> bool {
    let rows = app.unsaved_rows();
    if rows.is_empty() {
        return false;
    }
    drawer::section(ui, "Unsaved: Quit asks about these", Some(rows.len()));
    let mut review = None;
    let review_w = theme::action_width(ui, "Review###unsaved-review", ButtonKind::Ghost);
    for (i, (edit, label)) in rows.iter().enumerate() {
        let _id = ui.push_id(i);
        let hit = drawer::Row::new("##unsaved-row", label)
            .glyph(theme::icon::SAVE, theme::WARN)
            .trailing(drawer::trailing_width(&[review_w]))
            .draw(ui);
        hit.trailing(ui);
        if controls::ghost(ui, "Review", "unsaved-review") || hit.clicked {
            review = Some(edit.clone());
        }
        hit.end(ui);
    }
    if let Some(edit) = review {
        app.review_pending(&edit);
    }
    true
}

/// The write target's patches, under a section head naming the package
/// and what its patches reach (`Scratch · 0 maps`): each a drawer row with
/// its switch, its maps picker and **Revert**. `quiet` (rows drawn above)
/// keeps an empty list to one line, so the drawer never says it holds
/// nothing.
pub(super) fn section(ui: &Ui, app: &mut App, quiet: bool) {
    let view = app.patch_view();
    let mut name = view.package.chars();
    let name: String = name.next().map_or_else(String::new, |c| c.to_uppercase().chain(name).collect());
    let reach = if view.receipt.is_empty() { "0 maps" } else { view.receipt.as_str() };
    drawer::section(ui, &format!("{name} \u{b7} {reach}"), (!view.rows.is_empty()).then_some(view.rows.len()));
    if let Some(e) = &view.error {
        crate::ui::message::line(ui, "patches-1", e, theme::ERROR);
    }
    // The one empty line, drawn here: the Patches panel's own state (its
    // sentence stays for the API) is not drawn beside it.
    if view.rows.is_empty() && quiet {
        ui.text_disabled("No package patches yet");
    } else if view.rows.is_empty() {
        drawer::empty(ui, theme::icon::PACKAGE, "No patches yet", "Edits you make in a package are listed here.", None);
    }
    let mut ask: Option<Ask> = None;
    let mut open_picker: Option<String> = None;
    for r in &view.rows {
        let _id = ui.push_id(r.id.as_str());
        let name = r.label.clone().unwrap_or_else(|| short(&r.tag));
        let title = format!("{}  {}  {}", r.id, r.op, name);
        let maps = format!("maps: {}###maps", r.maps);
        let widths = [
            theme::control_h(),
            theme::action_width(ui, &maps, ButtonKind::Ghost),
            theme::action_width(ui, "Revert###revert", ButtonKind::Ghost),
        ];
        let (meta, ink) = if r.level_only { ("level only", theme::WARN) } else { (r.effect, theme::FAINT) };
        let tip = [title.as_str(), r.summary.as_str(), r.effect].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n");
        let hit = drawer::Row::new("##patch-row", &title)
            .ink(if r.on { theme::TEXT } else { theme::DIM })
            .meta(meta, ink)
            .tip(&tip)
            .trailing(drawer::trailing_width(&widths))
            .draw(ui);
        hit.trailing(ui);
        let mut on = r.on;
        if theme::checkbox(ui, "##on", &mut on) {
            ask = Some(Ask::Toggle(r.id.clone(), on));
        }
        ui.set_item_tooltip(if r.on { "On: the patch applies. Click to turn it off" } else { "Off. Click to apply it again" });
        ui.same_line_with_spacing(0.0, drawer::GAP);
        if controls::ghost(ui, &format!("maps: {}", r.maps), "maps") {
            open_picker = Some(r.id.clone());
        }
        ui.same_line_with_spacing(0.0, drawer::GAP);
        if controls::ghost(ui, "Revert", "revert") {
            ask = Some(Ask::Revert(r.id.clone()));
        }
        hit.end(ui);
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
