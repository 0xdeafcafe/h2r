//! The tab strip on the bar (docs/apps/studio/studio-redesign.md, "The shell"):
//! **Home** first, then one tab per open document in the order they
//! opened, the one in front in the accent colour. Home has no close
//! button. Document tabs have one, and a click on either becomes
//! [`Action::FocusDoc`] and [`Action::CloseDoc`], the commands
//! `shell.focus` and `shell.close` run; Home is [`Action::ShowHome`]
//! (`shell.front`). The strip is always one row: tabs that do not fit go
//! in a **More** menu at its end, and Home never does. The strip sits in
//! the bar, so the docks under it never move.

use dear_imgui_rs::{StyleColor, Ui};

use crate::app::{Action, App, Doc};
use crate::theme;

/// The Home tab's label and its stable id, the one `--do 'click Home'`
/// names.
pub(super) const HOME_LABEL: &str = "Home###doc-tab-home";

/// The strip's label for a tab, with its unsaved mark, and its stable id.
fn label(app: &App, doc: Doc) -> String {
    let mark = if app.doc_dirty(doc) { " *" } else { "" };
    format!("{}{mark}###doc-tab-{}", app.doc_title(doc), app.doc_id(doc))
}

/// Draw the strip from the cursor, on one row `avail` points wide.
pub(super) fn draw(ui: &Ui, app: &App, actions: &mut Vec<Action>, avail: f32) {
    let row = ui.cursor_pos()[1];
    let home = app.home_front();
    let front = app.front_doc().filter(|&doc| app.doc_scope(doc) == app.scope());
    let docs: Vec<Doc> = app.tabs().iter().map(|t| t.doc).collect();
    let style = ui.clone_style();
    let spacing = style.item_spacing()[0];
    let pad = style.frame_padding()[0] * 2.0;
    let close_w = ui.calc_text_size("x")[0] + pad;
    let more_w = ui.calc_text_size("More")[0] + pad + spacing;

    // Home: always first, never closed, never in More.
    let tone = home.then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
    if ui.button(HOME_LABEL) && !home {
        actions.push(Action::ShowHome);
    }
    drop(tone);
    ui.set_item_tooltip("Home: the levels and the packages");
    let mut used = ui.calc_text_size("Home")[0] + pad + spacing;

    let mut hidden = Vec::new();
    for (i, &doc) in docs.iter().enumerate() {
        let text = label(app, doc);
        let shown = text.split("###").next().unwrap_or_default();
        let width = ui.calc_text_size(shown)[0] + pad + spacing + close_w + spacing;
        let room = if i + 1 == docs.len() {
            avail
        } else {
            avail - more_w
        };
        if used + width > room {
            hidden.extend_from_slice(&docs[i..]);
            break;
        }
        ui.same_line();
        ui.set_cursor_pos([ui.cursor_pos()[0], row]);
        used += width;
        let tone =
            (front == Some(doc)).then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
        if ui.button(&text) && front != Some(doc) {
            actions.push(Action::FocusDoc(doc));
        }
        drop(tone);
        ui.set_item_tooltip(format!(
            "{} ({})",
            app.doc_id(doc),
            crate::api::tool_name(app.doc_tool(doc))
        ));
        ui.same_line_with_spacing(0.0, 0.0);
        ui.set_cursor_pos([ui.cursor_pos()[0], row]);
        if ui.button(format!("x###doc-close-{}", app.doc_id(doc))) {
            actions.push(Action::CloseDoc(doc));
        }
        ui.set_item_tooltip("Close");
    }
    if hidden.is_empty() {
        return;
    }
    ui.same_line();
    ui.set_cursor_pos([ui.cursor_pos()[0], row]);
    if ui.button("More###doc-tabs-more") {
        ui.open_popup("##doc-tabs-more");
    }
    if let Some(_popup) = ui.begin_popup("##doc-tabs-more") {
        for doc in hidden {
            if ui.menu_item_enabled_selected_no_shortcut(label(app, doc), front == Some(doc), true)
            {
                actions.push(Action::FocusDoc(doc));
            }
        }
    }
}
