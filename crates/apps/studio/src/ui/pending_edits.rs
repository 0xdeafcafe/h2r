//! The unsaved-edits dialog that Quit, Restart, another map, Close scenario
//! and Open show (`app/pending_edits.rs`): one row an edit, each with
//! Review, the reason a row did not save under it, then Cancel, Discard and
//! Save all. Drawn inside the open unsaved-changes popup.

use dear_imgui_rs::{Key, Ui};

use super::controls;
use crate::app::pending_edits::PendingEdit;
use crate::app::{Action, Answer, App};
use crate::theme;

/// What the held action is, in the dialog's words.
fn doing(action: Option<&Action>) -> (&'static str, &'static str) {
    match action {
        Some(Action::Quit) => ("quitting", "Discard and quit"),
        Some(Action::RestartStudio) => ("restarting", "Discard and restart"),
        Some(Action::CloseDoc(_)) => ("closing the scenario", "Discard and close"),
        Some(Action::OpenFont(_)) => ("opening another font", "Discard and open"),
        _ => ("opening another map", "Discard and open"),
    }
}

/// The dialog's body; the caller closes the popup once nothing is held.
pub(super) fn draw(ui: &Ui, app: &mut App) {
    let Some(list) = app.pending_list().cloned() else {
        return;
    };
    let (what, discard_label) = doing(app.pending());
    let width = controls::dialog_width(ui, 460.0);
    let n = list.edits.len();
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    ui.text(format!("{n} unsaved edit{} would be lost by {what}.", if n == 1 { "" } else { "s" }));
    ui.text_disabled("Save all writes what it can here; Review opens a row's editor.");
    drop(wrap);
    let rows = list.edits.len() + list.failed.len();
    let labels: Vec<String> = list.edits.iter().map(|e| e.label(app)).collect();
    let mut review: Option<PendingEdit> = None;
    theme::bounded_list(ui, "##pending-edits", width, theme::row_h(), rows, 10, || {
        for (i, (edit, label)) in list.edits.iter().zip(&labels).enumerate() {
            let button = "Review";
            let room = width - theme::caption_width(ui, button) - 32.0;
            ui.align_text_to_frame_padding();
            ui.text(controls::fit_text(ui, label, room.max(40.0)));
            if ui.is_item_hovered() {
                ui.tooltip_text(label);
            }
            ui.same_line_with_pos((width - theme::caption_width(ui, button) - 24.0).max(0.0));
            if controls::ghost(ui, button, &format!("pending-review-{i}")) {
                review = Some(edit.clone());
            }
            if !edit.saves_here() {
                ui.set_item_tooltip("Saved in its own editor: Review opens it");
            }
            if let Some(why) = list.failure(edit) {
                controls::note(ui, &format!("Not saved: {why}"), Some(theme::ERROR));
            }
        }
    });
    if let Some(edit) = review {
        app.review_pending(&edit);
        return;
    }
    let none_save = list.edits.iter().all(|e| !e.saves_here()).then_some("Save these in their editors (Review)");
    let answer = controls::action_group(ui, |row| {
        let cancel = row.ghost("Cancel", "pending-cancel") || ui.is_key_pressed(Key::Escape);
        let discard = row.button(discard_label, theme::ButtonKind::Danger);
        let save = row.primary_action_off("Save all", "pending-save-all", none_save);
        if cancel {
            Some(Answer::Cancel)
        } else if discard {
            Some(Answer::Discard)
        } else if save {
            Some(Answer::Save)
        } else {
            None
        }
    });
    if let Some(a) = answer {
        app.resolve(a);
    }
}
