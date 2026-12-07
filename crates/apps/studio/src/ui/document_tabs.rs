//! Open shell documents, in shell.tabs order, below the global bar.
use std::ops::Range;

use dear_imgui_rs::{MouseButton, StyleColor, StyleVar, Ui, WindowFlags};

use super::{chain_row, controls, frame};
use crate::app::{Action, App, Doc};
use crate::theme;

pub(super) const WINDOW: &str = "##document-tabs";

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

/// Draw the tabs and level menu. An empty Home has no strip.
pub(super) fn draw(ui: &Ui, app: &mut App, top: f32, actions: &mut Vec<Action>) -> f32 {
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
        let room = ui.content_region_avail()[0] - controls::menu_width(ui, chain_row::OPEN_LEVEL);
        let docs = app.tabs();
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
        let widths: Vec<_> = labels
            .iter()
            .map(|label| controls::button_width(ui, label))
            .collect();
        let front = app.front_doc().filter(|_| {
            !app.frame.home
                && app.browsing().is_none()
                && (!app.frame.repository || app.frame.chain.current().is_some())
        });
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
        for i in shown.clone() {
            if i != shown.start {
                ui.same_line();
            }
            let doc = docs[i].doc;
            if controls::document_tab(
                ui,
                &labels[i],
                &format!("document-{doc:?}"),
                front == Some(doc),
            ) {
                actions.push(Action::FocusDoc(doc));
            }
            ui.set_item_tooltip(format!(
                "{}\nRight-click for Close document, or middle-click to close",
                doc_label(doc)
            ));
            if ui.is_item_clicked_with_button(MouseButton::Middle) {
                actions.push(Action::CloseDoc(doc));
            }
            if let Some(_popup) = ui.begin_popup_context_item() {
                if ui.menu_item("Close document") {
                    actions.push(Action::CloseDoc(doc));
                }
            }
        }
        if overflow {
            if !shown.is_empty() {
                ui.same_line();
            }
            if let Some(_menu) =
                controls::menu(ui, "Documents", "document-overflow", "All open documents")
            {
                for tab in docs {
                    let doc = tab.doc;
                    let label = format!("{}###{doc:?}", doc_label(doc));
                    if ui
                        .selectable_config(label)
                        .selected(Some(doc) == front)
                        .build()
                    {
                        actions.push(Action::FocusDoc(doc));
                    }
                }
            }
        }
        if overflow || !shown.is_empty() {
            ui.same_line();
        }
        chain_row::level_picker(ui, app);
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
