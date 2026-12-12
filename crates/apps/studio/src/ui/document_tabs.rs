//! The one tab strip below the global bar: the World | Tags switch between
//! the two homes at its left, a divider, then the open shell documents in
//! shell.tabs order (docs/apps/studio/studio-redesign.md, "Two homes").
//! The level menu is on the global bar (`bar::draw`).
use std::ops::Range;

use dear_imgui_rs::{MouseButton, StyleColor, StyleVar, Ui, WindowFlags};

use super::{controls, frame};
use crate::app::interact::Payload;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App, Doc};
use crate::ui::interact;
use crate::theme;

pub(super) const WINDOW: &str = "##document-tabs";
/// The switch's two words: the Map home and the Tags home.
const MAP_HOME: &str = "World";
const TAGS_HOME: &str = "Tags";
const SCRIPTS: &str = "Scripts";
const CINEMATICS: &str = "Cinematics";
/// The strip's width under which the chain's links are left out.
const CHAIN_NEEDS: f32 = 640.0;
/// The gap after the switch, with the divider in its middle.
const HOME_RULE: f32 = 13.0;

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

/// The map stays visible as World, including when the range starts after it.
fn hidden_tabs(count: usize, map_at: Option<usize>, shown: &Range<usize>) -> usize {
    count - shown.len() - usize::from(map_at.is_some_and(|i| !shown.contains(&i)))
}

/// Draw the home switch and the tabs. An empty Home has no strip.
pub(super) fn draw(ui: &Ui, app: &mut App, top: f32, actions: &mut Vec<Action>) -> f32 {
    app.frame.hovered = None;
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
        let mut room = ui.content_region_avail()[0];
        // The chain's links keep the strip's right end, when it is wide
        // enough for both; the tabs overflow into the +n menu before they
        // take the links' room or leave the window.
        let crumbs = if app.frame.home { Vec::new() } else { super::chain_row::links(app) };
        let chain_w = if crumbs.len() < 2 || room < CHAIN_NEEDS { 0.0 } else { (room * 0.3).clamp(120.0, 260.0).round() };
        room -= chain_w;
        let docs = app.tabs();
        // The switch leads the strip: Map (while a map is open), then Tags.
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
                Doc::Map => (Some(theme::type_glyph::level_tab(LevelTab::Outliner)), None),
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
        let level_tools = map_at.is_some() && app.session.is_open() && app.loaded_halo1().is_none();
        let cine_glyph = Some(theme::type_glyph::level_tab(LevelTab::Cinematics));
        let script_glyph = Some(theme::type_glyph::level_tab(LevelTab::Scripts));
        let tools_width = if level_tools {
            2.0 * theme::SEGMENT_GAP
                + theme::document_tab_marked_width(ui, CINEMATICS, cine_glyph, None)
                + theme::document_tab_marked_width(ui, SCRIPTS, script_glyph, None)
        } else {
            0.0
        };
        let homes_w = tools_width + map_at.map_or(0.0, |i| theme::document_tab_marked_width(ui, MAP_HOME, marks[i].0, None) + theme::SEGMENT_GAP)
            + theme::document_tab_marked_width(ui, TAGS_HOME, Some(tags_glyph), None)
            + HOME_RULE;
        room -= homes_w;
        let mut go_cine = false;
        let in_cine = level_tools && frame::cinematics_in_front(app);
        let mut go_scripts = false;
        let in_scripts = level_tools && frame::scripts_in_front(app);
        let in_tags = app.frame.repository && !app.frame.home;
        let in_map = !in_cine && !in_scripts && front == Some(Doc::Map) && !in_tags;
        let mut go_map = false;
        let mut go_tags = false;
        if let Some(i) = map_at {
            let id = format!("document-{:?}", Doc::Map);
            let (glyph, _) = marks[i];
            if controls::document_tab_marked(ui, MAP_HOME, &id, in_map, glyph, None, false) {
                go_map = true;
            }
            // A tag dragged from Tags onto the map's tab opens the map, to drop it there.
            if in_tags && interact::dragging_over(ui, |p| matches!(p, Payload::Tag(_))) {
                go_map = true;
            }
            ui.set_item_tooltip(format!(
                "Scenario: {} · what it places and the tags it holds · Right-click for Close document",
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
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
            // The map is the switch's: the rest of the strip leaves it out.
            widths[i] = 0.0;
        }
        if controls::document_tab_marked(ui, TAGS_HOME, "home-tags", in_tags && app.frame.chain.current().is_none(), Some(tags_glyph), None, false) {
            go_tags = true;
        }
        ui.set_item_tooltip("Tags: every tag across the maps and packages, with filters and previews (Content > Tags)");
        if level_tools {
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
            go_scripts = controls::document_tab_marked(
                ui, SCRIPTS, "document-scripts", in_scripts, script_glyph, None, false,
            );
            ui.set_item_tooltip("HaloScript for this scenario · Content → Game types for .rules");
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
            go_cine = controls::document_tab_marked(
                ui, CINEMATICS, "document-cinematics", in_cine, cine_glyph, None, false,
            );
            ui.set_item_tooltip("Open this scenario’s shots, camera and timeline");
        }
        // The divider between the switch and the documents.
        {
            let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
            let x = (max[0] + HOME_RULE * 0.5).round() + 0.5;
            ui.get_window_draw_list()
                .add_line([x, min[1] + 4.0], [x, max[1] - 4.0], theme::RULE)
                .build();
        }
        ui.same_line_with_spacing(0.0, HOME_RULE);
        let overflow = docs.len() > usize::from(map_at.is_some()) && widths.iter().sum::<f32>() > room;
        let shown = if overflow {
            let active = docs
                .iter()
                .position(|tab| Some(tab.doc) == front)
                .unwrap_or(0);
            visible(
                &widths,
                active,
                room - controls::menu_width(ui, "+99"),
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
                Some("This scenario") => " · Edits apply to this scenario only",
                Some(_) => " · Edits apply to every map that uses this tag",
                None => "",
            };
            let preview_tip = if preview {
                " · Preview: the next tag you open takes this tab. Double-click to keep it open"
            } else {
                ""
            };
            if ui.is_item_hovered() {
                let help = format!("{scope_tip}{preview_tip} · Right-click for options or middle-click to close");
                if let Doc::Tag(id) = doc
                    && let Some(tag) = app.tags.tag(id)
                {
                    let key = tags::repo::TagKey::new(tag.group, &tag.name);
                    super::tags::preview::offer(ui, &key, help.trim_start_matches(" · "));
                } else {
                    ui.set_item_tooltip(format!("{}{help}", doc_label(doc)));
                }
            }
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
            let hidden = hidden_tabs(docs.len(), map_at, &shown);
            let picked = controls::rich_menu(ui, &format!("+{hidden}"), "document-overflow", "All open documents", || {
                docs.iter()
                    .zip(&marks)
                    .map(|(tab, (glyph, chip))| {
                        let doc = tab.doc;
                        let what = match *chip {
                            Some("This scenario") => "Edits apply to this scenario only".to_owned(),
                            Some("Scenario") => "The scenario, what it places and its tags".to_owned(),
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
        if chain_w > 0.0 {
            let right = ui.window_size()[0] - super::bar::EDGE;
            ui.same_line_with_pos(right - chain_w);
            super::chain_row::draw(ui, app, &crumbs, right);
        }
        if let Some(doc) = pin {
            app.pin_doc(doc);
        }
        if go_map {
            if matches!(app.level_tab(), Some(LevelTab::Cinematics | LevelTab::Scripts)) {
                app.choose_level_tab(LevelTab::Outliner);
            } else {
                frame::show_map(app);
            }
        }
        if go_scripts {
            app.choose_level_tab(LevelTab::Scripts);
        }
        if go_cine {
            app.choose_level_tab(LevelTab::Cinematics);
        }
        if go_tags {
            frame::show_repository(app);
        }
    });
    height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_switch_does_not_count_as_a_hidden_document() {
        assert_eq!(hidden_tabs(5, Some(0), &(3..5)), 2);
        assert_eq!(hidden_tabs(5, Some(0), &(0..3)), 2);
        assert_eq!(hidden_tabs(5, None, &(3..5)), 3);
    }

    #[test]
    fn overflow_keeps_the_front_tab_and_neighbours_in_order() {
        assert_eq!(visible(&[58.0; 5], 3, 125.0), 2..4);
        assert_eq!(visible(&[58.0; 5], 0, 125.0), 0..2);
        assert!(visible(&[58.0; 5], 0, 25.0).is_empty());
    }
}
