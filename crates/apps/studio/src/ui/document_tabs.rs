//! The two homes (the open map, then Tags) and the open shell documents,
//! in shell.tabs order, below the global bar
//! (docs/apps/studio/studio-redesign.md, "Two homes").
use std::ops::Range;

use dear_imgui_rs::{MouseButton, StyleColor, StyleVar, Ui, WindowFlags};

use super::{chain_row, controls, frame};
use crate::app::interact::Payload;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App, Doc};
use crate::ui::interact;
use crate::theme;

pub(super) const WINDOW: &str = "##document-tabs";
/// The Tags home's tab.
const TAGS_HOME: &str = "Tags";
/// The gap after the two homes, before the open documents.
const HOME_RULE: f32 = 10.0;
/// The Map home's accent: the scenario's green.
const MAP_ACCENT: [f32; 4] = theme::OK;

/// Keep the front tab on the strip when there is room for it. The list
/// menu covers all documents, including a tab too wide for the strip.
fn visible(widths: &[f32], front: usize, room: f32) -> Range<usize> {
    let mut start = front;
    let mut end = front;
    let mut used = widths[front];
    if used <= room {
        end += 1;
        while start > 0 && used + widths[start - 1] <= room {
            start -= 1;
            used += widths[start];
        }
        while end < widths.len() && used + widths[end] <= room {
            used += widths[end];
            end += 1;
        }
    }
    start..end
}

/// Draw the homes, the tabs and the level menu. An empty Home has no strip.
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    top: f32,
    actions: &mut Vec<Action>,
    picker: &mut chain_row::LevelPicker,
    pictures: &mut super::map_list::MapListUi,
    gpu: &mut crate::viewport::Gpu<'_>,
) -> f32 {
    if app.frame.home && app.tabs().is_empty() {
        return 0.0;
    }
    let viewport = ui.main_viewport();
    let [x, y] = viewport.work_pos();
    let height = theme::control_h();
    let rect = frame::Rect {
        pos: [x, y + top],
        size: [viewport.work_size()[0], height],
    };
    let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
    let _pad = ui.push_style_var(StyleVar::WindowPadding([super::bar::EDGE, 0.0]));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
    frame::pinned(
        ui.window(WINDOW),
        rect,
        WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
    )
    .build(|| {
        let mut room = ui.content_region_avail()[0] - controls::menu_width(ui, chain_row::OPEN_LEVEL);
        let docs = app.tabs();
        // The two homes lead the strip: the open map, then Tags.
        let map_at = docs.iter().position(|tab| tab.doc == Doc::Map);
        let doc_label = |doc| match doc {
            Doc::Map => app.doc_title(doc),
            _ => app.doc_id(doc),
        };
        let labels: Vec<_> = docs
            .iter()
            .map(|tab| {
                let title = app.doc_title(tab.doc);
                let label = if app.doc_dirty(tab.doc) {
                    format!("* {title}")
                } else {
                    title
                };
                controls::fit_text(ui, &label, 160.0)
            })
            .collect();
        // A tag's tab carries its type glyph and where its edits go.
        let marks: Vec<_> = docs
            .iter()
            .map(|tab| match tab.doc {
                Doc::Tag(id) => (
                    app.tags.tag(id).map(|t| theme::type_glyph::tag(t.group)),
                    app.tab_scope(tab.doc).map(|s| s.label()),
                ),
                Doc::Map => (Some(theme::type_glyph::level_tab(LevelTab::Outliner)), Some("Map")),
                _ => (None, None),
            })
            .collect();
        let spacing = ui.clone_style().item_spacing()[0];
        let mut widths: Vec<_> = labels
            .iter()
            .zip(&marks)
            .map(|(label, (glyph, chip))| match (glyph, chip) {
                (None, None) => controls::button_width(ui, label),
                _ => theme::document_tab_marked_width(ui, label, *glyph, *chip) + spacing,
            })
            .collect();
        let front = app.front_doc().filter(|_| {
            !app.frame.home
                && app.browsing().is_none()
                && (!app.frame.repository || app.frame.chain.current().is_some())
        });
        let tags_glyph = theme::type_glyph::tags_home();
        let homes_w = map_at.map_or(0.0, |i| widths[i])
            + theme::document_tab_marked_width(ui, TAGS_HOME, Some(tags_glyph), None)
            + 2.0 * spacing
            + HOME_RULE;
        room -= homes_w;
        let in_tags = app.frame.repository && !app.frame.home;
        let in_map = !app.frame.repository && !app.frame.home && map_at.is_some() && app.browsing().is_none();
        let mut go_map = false;
        let mut go_tags = false;
        if let Some(i) = map_at {
            let id = format!("document-{:?}", Doc::Map);
            let (glyph, chip) = marks[i];
            if controls::document_tab_marked(ui, &labels[i], &id, front == Some(Doc::Map), glyph, chip, false) {
                actions.push(Action::FocusDoc(Doc::Map));
            }
            if in_map {
                theme::home_rule(ui, MAP_ACCENT);
            }
            // A tag dragged from Tags onto the map's tab opens the map, to drop it there.
            if in_tags && interact::dragging_over(ui, |p| matches!(p, Payload::Tag(_))) {
                go_map = true;
            }
            ui.set_item_tooltip(format!(
                "Map: {} · the scenario, what it places and the tags it holds · Right-click for Close document",
                doc_label(Doc::Map)
            ));
            if ui.is_item_clicked_with_button(MouseButton::Middle) {
                actions.push(Action::CloseDoc(Doc::Map));
            }
            if let Some(_popup) = ui.begin_popup_context_item()
                && ui.menu_item("Close document")
            {
                actions.push(Action::CloseDoc(Doc::Map));
            }
            ui.same_line();
            // The Map tab is drawn: the rest of the strip leaves it out.
            widths[i] = 0.0;
        }
        if controls::document_tab_marked(ui, TAGS_HOME, "home-tags", in_tags && app.frame.chain.current().is_none(), Some(tags_glyph), None, false) {
            go_tags = true;
        }
        if in_tags {
            theme::home_rule(ui, theme::DIM);
        }
        ui.set_item_tooltip("Tags: every tag across the maps and packages, with filters and previews (Content > Tags)");
        ui.same_line_with_spacing(0.0, spacing + HOME_RULE);
        let overflow = !docs.is_empty() && widths.iter().sum::<f32>() > room;
        let shown = if overflow {
            let active = docs
                .iter()
                .position(|tab| Some(tab.doc) == front)
                .unwrap_or(0);
            visible(
                &widths,
                active,
                room - controls::menu_width(ui, "Documents"),
            )
        } else {
            0..docs.len()
        };
        let mut pin = None;
        let mut first = true;
        for i in shown.clone().filter(|&i| Some(i) != map_at) {
            if !first {
                ui.same_line();
            }
            first = false;
            let doc = docs[i].doc;
            let preview = docs[i].preview;
            let (glyph, chip) = marks[i];
            let id = format!("document-{doc:?}");
            let clicked = match (glyph, chip) {
                (None, None) => controls::document_tab(ui, &labels[i], &id, front == Some(doc)),
                _ => controls::document_tab_marked(ui, &labels[i], &id, front == Some(doc), glyph, chip, preview),
            };
            if clicked {
                actions.push(Action::FocusDoc(doc));
            }
            let scope_tip = match chip {
                Some("This map") => " · Edits apply to this map only",
                Some(_) => " · Edits apply to every map that uses this tag",
                None => "",
            };
            let preview_tip = if preview {
                " · Preview: the next tag you open takes this tab. Double-click to keep it open"
            } else {
                ""
            };
            ui.set_item_tooltip(format!(
                "{}{scope_tip}{preview_tip} · Right-click for Close document or middle-click to close",
                doc_label(doc)
            ));
            if preview && ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
                pin = Some(doc);
            }
            if ui.is_item_clicked_with_button(MouseButton::Middle) {
                actions.push(Action::CloseDoc(doc));
            }
            if let Some(_popup) = ui.begin_popup_context_item() {
                if preview && ui.menu_item("Keep open") {
                    pin = Some(doc);
                }
                if ui.menu_item("Close document") {
                    actions.push(Action::CloseDoc(doc));
                }
            }
        }
        if overflow {
            if !first {
                ui.same_line();
            }
            first = false;
            let picked = controls::rich_menu(ui, "Documents", "document-overflow", "All open documents", || {
                docs.iter()
                    .zip(&marks)
                    .map(|(tab, (glyph, chip))| {
                        let doc = tab.doc;
                        let what = match *chip {
                            Some("This map") => "Edits apply to this map only".to_owned(),
                            Some("Map") => "The scenario, what it places and its tags".to_owned(),
                            Some(_) => "Edits apply to every map that uses this tag".to_owned(),
                            None => app.doc_title(doc),
                        };
                        let explain = if app.doc_dirty(doc) { format!("Unsaved \u{b7} {what}") } else { what };
                        let icon = (*glyph).map_or(theme::icon::FILE, |(shape, _)| shape);
                        controls::MenuItem::new(doc, format!("{doc:?}"), icon, doc_label(doc), explain)
                            .current(Some(doc) == front)
                            .row()
                    })
                    .collect()
            });
            if let Some(doc) = picked {
                actions.push(Action::FocusDoc(doc));
            }
        }
        if let Some(doc) = pin {
            app.pin_doc(doc);
        }
        if go_map {
            frame::show_map(app);
        }
        if go_tags {
            frame::show_repository(app);
        }
        if !first {
            ui.same_line();
        }
        chain_row::level_picker(ui, app, picker, pictures, gpu);
    });
    height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_keeps_the_front_tab_and_neighbours_in_order() {
        assert_eq!(visible(&[58.0; 5], 3, 125.0), 2..4);
        assert_eq!(visible(&[58.0; 5], 0, 125.0), 0..2);
        assert!(visible(&[58.0; 5], 0, 25.0).is_empty());
    }
}
