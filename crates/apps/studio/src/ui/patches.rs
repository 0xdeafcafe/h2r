//! The Patches list (docs/tools/workspace/tag-workspace.md, "Patches"): the
//! write target's patches, each named by its tag, the field's label path
//! and the change (the id, op and whole tag in its tooltip), the maps it
//! applies to (drawn in the warning colour when it is one level only), a
//! maps picker that rescopes it, **Revert** and its on/off switch. The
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

/// The write target's patches, under a section head naming the package,
/// the count and, at its right, what they reach (`Scratch 5 ── 1 map`):
/// each a drawer row of the tag's type glyph, its name, the field and the
/// change, where it applies, then **Maps…** (the picker), **Revert** and
/// its switch. `quiet` (rows drawn above)
/// keeps an empty list to one line, so the drawer never says it holds
/// nothing.
pub(super) fn section(ui: &Ui, app: &mut App, quiet: bool) {
    let view = app.patch_view();
    let mut name = view.package.chars();
    let name: String = name.next().map_or_else(String::new, |c| c.to_uppercase().chain(name).collect());
    let reach = if view.receipt.is_empty() { "0 maps" } else { view.receipt.as_str() };
    drawer::section_note(ui, &name, (!view.rows.is_empty()).then_some(view.rows.len()), reach);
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
    let mut open_picker: Option<(String, controls::popup_anchor::Rect)> = None;
    for r in &view.rows {
        let _id = ui.push_id(r.id.as_str());
        // The row says what changed: the label the patch was given, else
        // the tag's name and the field's label path with the change. The
        // id, the op and the whole tag are the tooltip's.
        let title = match &r.label {
            Some(label) => format!("{label} \u{b7} {}", r.name),
            None if r.what.is_empty() => r.name.clone(),
            None => format!("{} \u{b7} {}", r.name, r.what),
        };
        let meta = format!("{} \u{b7} {}", r.reach, r.effect);
        let tip = [
            format!("{} \u{b7} {} \u{b7} {}", r.id, r.op, r.tag),
            r.what.clone(),
            format!("Applies to {} ({}); {}", r.maps, r.reach, r.effect),
            r.summary.clone(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
        let widths = [
            theme::action_width(ui, "Maps\u{2026}###maps", ButtonKind::Ghost),
            theme::action_width(ui, "Revert###revert", ButtonKind::Ghost),
            controls::switch_width(ui, ""),
        ];
        let glyph = r.group.map_or((theme::icon::FILE, theme::DIM), theme::type_glyph::tag);
        let hit = drawer::Row::new("##patch-row", &title)
            .glyph(glyph.0, if r.on { glyph.1 } else { theme::FAINT })
            .ink(if r.on { theme::TEXT } else { theme::DIM })
            .meta(&meta, if r.level_only { theme::WARN } else { theme::FAINT })
            .tip(&tip)
            .trailing(drawer::trailing_width(&widths))
            .draw(ui);
        hit.trailing(ui);
        if controls::ghost(ui, "Maps\u{2026}", "maps") {
            open_picker = Some((r.id.clone(), controls::popup_anchor::last_item_rect(ui)));
        }
        ui.set_item_tooltip(&format!("Applies to {}. Pick the maps it applies to", r.maps));
        ui.same_line_with_spacing(0.0, drawer::GAP);
        if controls::ghost(ui, "Revert", "revert") {
            ask = Some(Ask::Revert(r.id.clone()));
        }
        ui.same_line_with_spacing(0.0, drawer::GAP);
        if controls::switch(ui, "", "on", r.on) {
            ask = Some(Ask::Toggle(r.id.clone(), !r.on));
        }
        ui.set_item_tooltip(if r.on { "On: the patch applies. Click to turn it off" } else { "Off. Click to apply it again" });
        hit.end(ui);
    }
    if let Some((id, from)) = open_picker {
        match app.open_picker_for(&view.package, &id) {
            Ok(()) => {
                controls::open_popup_from(ui, PICKER, from);
            }
            Err(e) => app.error(e),
        }
    }
    if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, PICKER) {
        if let Some(pk) = app.patch_state.picker.clone() {
            ui.text(format!("Applies to  {}", pk.id));
            ui.separator();
            for r in &pk.rows {
                let label = format!("{}   {}##pick-{}", r.label, r.resolution.summary(), r.key);
                if theme::MenuEntry::new(&label).show(ui) {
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
