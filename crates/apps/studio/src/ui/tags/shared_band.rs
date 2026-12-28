//! The band that asks about a write into data other tags share: the tags
//! named, **Edit both** (remembered for the tab) or **Cancel**
//! (`App::answer_shared`).

use dear_imgui_rs::Ui;

use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::Button;

/// A band: its lines at the cursor, then a rule, so the page's panes
/// start under it.
pub(super) fn band(ui: &Ui, body: impl FnOnce()) {
    body();
    ui.separator();
}

/// The question for the tag `t`, while it is asked.
pub(super) fn draw(ui: &Ui, app: &mut App, t: &TagEntry, actions: &mut Vec<Action>) {
    let Some(ask) = app.shared_ask(t.id) else { return };
    let others = ask.others.clone();
    let mut answer = None;
    let mut open = None;
    band(ui, || {
        let names = if others.is_empty() { "another tag".to_owned() } else { others.join(", ") };
        crate::ui::kit::words::wrapped(ui, format!(
            "{} These bytes are shared with {names}: an edit here changes {} too.",
            theme::icon::COPY,
            if others.len() > 1 { "them" } else { "it" }
        ));
        crate::ui::kit::bar::action_group(ui, |row| {
            if row.show(Button::new("tag-shared-both", "Edit both", "Changes the shared bytes for every tag that has them, from here on. Each tag's Save saves them")) {
                answer = Some(true);
            }
            if row.show(Button::new("tag-shared-cancel", "Cancel", "Leaves the value as it was")) {
                answer = Some(false);
            }
            if let Some(first) = others.first() {
                let does = format!("Shows {first}, which has the same bytes");
                if row.show(Button::new("tag-shared-open", "Open the other", &does)) {
                    open = Some(first.clone());
                }
            }
        });
    });
    if let Some(both) = answer {
        app.answer_shared(both);
    }
    if let Some(name) = open
        && let Some(id) = app.tags.tags().iter().find(|e| e.name == name).map(|e| e.id)
    {
        super::go_to_tag(app, id, actions);
    }
}
