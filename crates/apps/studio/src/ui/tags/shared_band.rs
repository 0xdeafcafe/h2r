//! A held write is a choice about the field being edited. Closing the
//! question always cancels. Opening a neighbour leaves the write pending.

use dear_imgui_rs::Ui;

use crate::app::tag_doc::{TagAction, TagEntry};
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::menu::{self, Foot};
use crate::ui::kit::tokens::{self as k, size};
use crate::ui::kit::{dialog, words};

fn subject(action: &TagAction) -> String {
    let name = match action {
        TagAction::Write(w) => &w.label,
        TagAction::WriteMany(m) => &m.label,
        TagAction::SetString { label, .. } | TagAction::ResizeData { label, .. } => label,
        TagAction::Block { .. } => return "This list".into(),
        TagAction::SetPhysicsShape { .. } => return "This shape".into(),
        _ => return "This field".into(),
    };
    if name.is_empty() { "This field".into() } else { crate::fields::row::words(name) }
}

pub(super) fn draw(ui: &Ui, app: &mut App, t: &TagEntry, actions: &mut Vec<Action>) {
    const ASK: &str = "Shared tag data###tag-shared";
    let Some(ask) = app.shared_ask(t.id).filter(|a| a.of == app.shown_of()) else { return };
    let other = match ask.others.first() {
        Some(name) => {
            let mut matching = app.shown_tags().tags().iter()
                .filter(|e| e.id != t.id && e.name.eq_ignore_ascii_case(name));
            matching.next().filter(|_| matching.next().is_none()).map(|e| e.id)
        }
        None => None,
    };
    // Two tags in different folders can have the same leaf. Keep enough
    // of their names to tell which other tags an edit would change.
    let leaf = |name: &String| name.rsplit('\\').next().unwrap_or(name).to_owned();
    let mut names: Vec<_> = ask.others.iter().map(leaf).collect();
    if names.iter().enumerate().any(|(i, name)| names[..i].contains(name)) {
        names.clone_from(&ask.others);
    }
    let with = if names.is_empty() { "another tag".into() } else { names.join(", ") };
    let question = format!("{} shares data with {with}. Editing it changes every tag that uses those bytes.", subject(&ask.action));
    let mut open = true;
    if !ui.is_popup_open(ASK) {
        ui.open_popup(ASK);
    }
    let choice = {
        let Some(_dialog) = dialog::auto_dialog(ui, ASK, Some(&mut open)) else {
            app.answer_shared(false);
            return;
        };
        words::paragraph(ui, &question, k::TEXT, dialog::dialog_width(ui, size::FORM_W));
        let mut buttons = Vec::new();
        if other.is_some() {
            buttons.push((Foot::Other, Button::new("tag-shared-open", if names.len() > 1 { "Open the first" } else { "Open the other" }, "Shows the first named tag before you decide")));
        }
        let edit = if names.len() > 1 { "Edit all" } else { "Edit both" };
        buttons.push((Foot::Does, Button::new("tag-shared-both", edit, "Allows shared edits for this tab and makes the held edit").tone(Tone::Primary)));
        buttons.push((Foot::Leaves, Button::new("tag-shared-cancel", "Cancel", "Leaves every tag unchanged")));
        // An Enter that committed the original field must not approve a shared write.
        let answer = menu::dialog_foot_buttons(ui, &buttons, None, Some(Foot::Leaves));
        if answer.is_some() {
            ui.close_current_popup();
        }
        answer
    };
    match choice {
        Some(Foot::Other) => {
            if let Some(id) = other {
                super::go_to_tag(app, id, actions);
            }
        }
        Some(Foot::Does) => app.answer_shared(true),
        Some(Foot::Leaves) => app.answer_shared(false),
        None if !open => app.answer_shared(false),
        None => {}
    }
}
