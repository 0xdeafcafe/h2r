//! The unsaved-edits dialog that Quit, Restart, another map, a tab's Close
//! (named in it) and Open show (`app/pending_edits.rs`): one row an edit, each with Save
//! (where the list can save it) and Review, the reason a row did not save
//! or could not be reviewed under it, then Cancel, Discard and Save all
//! ("Save and close" over one row), which Enter runs.
//! Drawn inside the open unsaved-changes popup.

use crate::ui::kit::words;
use dear_imgui_rs::Ui;

use crate::app::pending_edits::{PendingEdit, PendingList};
use crate::app::{Action, Answer, App, Doc};
use crate::theme;
use crate::ui::kit::button::{Button, ButtonKind};
use crate::ui::kit::menu::{Foot, dialog_foot_buttons};
use crate::ui::kit::tips;

/// What the held action is, in the dialog's words: a close names the tab
/// it closes (the scenario by its map, another tab by its title).
fn doing(app: &App, action: Option<&Action>) -> (String, &'static str) {
    match action {
        Some(Action::Quit) => ("quitting".into(), "Discard and quit"),
        Some(Action::RestartStudio) => ("restarting".into(), "Discard and restart"),
        Some(Action::CloseDoc(Doc::Map)) => (format!("closing the scenario {}", app.doc_title(Doc::Map)), "Discard and close"),
        // Its title is the screen shown, not the edits the close drops.
        Some(Action::CloseDoc(Doc::Ui)) => ("closing the UI Screens tab".into(), "Discard and close"),
        Some(Action::CloseDoc(doc)) => (format!("closing the {} tab", app.doc_title(*doc)), "Discard and close"),
        Some(Action::OpenFont(_)) => ("opening another font".into(), "Discard and open"),
        _ => ("opening another map".into(), "Discard and open"),
    }
}

/// The Discard button's words: what it drops, when that is a count of
/// files (closing UI Screens drops every edited screen, a row each).
fn discard_words(action: Option<&Action>, list: &PendingList, plain: &str) -> String {
    match action {
        Some(Action::CloseDoc(Doc::Ui)) => {
            let n = list.edits.len();
            format!("Discard changes to {n} screen{}", if n == 1 { "" } else { "s" })
        }
        _ => plain.to_owned(),
    }
}

/// A row's button, answered after the list is drawn.
enum RowPick {
    Save(PendingEdit),
    Review(PendingEdit),
}

/// The dialog's body; the caller closes the popup once nothing is held.
pub(super) fn draw(ui: &Ui, app: &mut App) {
    let Some(list) = app.pending_list().cloned() else {
        return;
    };
    let (what, discard_label) = doing(app, app.pending());
    let discard_label = discard_words(app.pending(), &list, discard_label);
    let width = crate::ui::kit::dialog::dialog_width(ui, 460.0);
    let n = list.edits.len();
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    words::body(ui, format!("{n} unsaved edit{} would be lost by {what}.", if n == 1 { "" } else { "s" }));
    words::muted(ui, "Save writes a row here; Review opens it in its editor.");
    // What this list's saves already wrote: Cancel does not take a written
    // file back, so the list says so.
    for receipt in &list.saved {
        words::coloured(ui, theme::OK, format!("{} Saved {receipt}", theme::icon::CHECK));
    }
    drop(wrap);
    let notes = list.edits.iter().filter(|e| list.failure(e).is_some() || list.review_failure(e).is_some()).count();
    let rows = list.edits.len() + notes;
    let labels: Vec<String> = list.edits.iter().map(|e| e.label(app)).collect();
    let mut pick: Option<RowPick> = None;
    let style = ui.clone_style();
    // The Save button beside Review: its caption, its padding and the gap.
    let save_w = theme::caption_width(ui, "Save") + 2.0 * style.frame_padding()[0] + style.item_spacing()[0];
    theme::bounded_list(ui, "##pending-edits", width, theme::row_h(), rows, 10, || {
        for (i, (edit, label)) in list.edits.iter().zip(&labels).enumerate() {
            let saves = edit.saves_here();
            let buttons = theme::caption_width(ui, "Review") + if saves { save_w } else { 0.0 };
            let room = width - buttons - 32.0;
            use crate::ui::kit::bar::{self, End};
            bar::ends(ui, width, buttons + 16.0, |end| match end {
                End::Left => {
                    ui.align_text_to_frame_padding();
                    words::body(ui, crate::ui::kit::overlay::fit_text(ui, label, room.max(40.0)));
                    if ui.is_item_hovered() {
                        ui.tooltip_text(label);
                    }
                }
                End::Right => bar::action_group(ui, |row| {
                    if saves && tips::told(ui, row.ghost("Save", &format!("pending-save-{i}")), "Writes this edit to its file in the package") {
                        pick = Some(RowPick::Save(edit.clone()));
                    }
                    if row.ghost("Review", &format!("pending-review-{i}")) {
                        pick = Some(RowPick::Review(edit.clone()));
                    }
                    if !saves {
                        tips::says(ui, edit.saved_by().unwrap_or("Saved in its own editor: Review opens it"));
                    }
                }),
            });
            if let Some(why) = list.failure(edit) {
                crate::ui::kit::words::note(ui, &format!("Not saved: {why}"), Some(theme::ERROR));
            }
            if let Some(why) = list.review_failure(edit) {
                crate::ui::kit::words::note(ui, &format!("Review could not open it: {why}"), Some(theme::ERROR));
            }
        }
    });
    if let Some(pick) = pick {
        match pick {
            RowPick::Review(edit) => app.review_pending(&edit),
            RowPick::Save(edit) => app.save_pending_row(&edit),
        }
        return;
    }
    let none_save = list.edits.iter().all(|e| !e.saves_here()).then_some("Save these in their editors (Review)");
    // Cancel, Discard, then the save, which Enter runs when it can
    // (ringed); Escape is Cancel.
    let save_label = format!("{}###pending-save-all", save_label(list.edits.len(), &discard_label));
    let cancel = Button::from_label("Cancel###pending-cancel", ButtonKind::Ghost)
        .does("Goes back to your work. Nothing is saved or lost");
    let discard = Button::from_label(&discard_label, ButtonKind::Danger)
        .does("Carries on without these edits, which are lost");
    let save = Button::from_label(&save_label, ButtonKind::Primary)
        .does("Writes each edit to its file, then carries on").off(none_save);
    let on_return = none_save.is_none().then_some(Foot::Does);
    let buttons = [(Foot::Leaves, cancel), (Foot::Other, discard), (Foot::Does, save)];
    if let Some(answer) = dialog_foot_buttons(ui, &buttons, on_return, Some(Foot::Leaves)) {
        app.resolve(match answer {
            Foot::Leaves => Answer::Cancel,
            Foot::Other => Answer::Discard,
            Foot::Does => Answer::Save,
        });
    }
}

/// The list's save: "Save all" over several rows; over one, the discard
/// label's words with Save ("Save and close" beside "Discard and close").
fn save_label(rows: usize, discard: &str) -> String {
    match discard.strip_prefix("Discard") {
        Some(rest) if rows == 1 => format!("Save{rest}"),
        _ => "Save all".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blind-5 ux #40: one row's save says what it does with the action.
    #[test]
    fn one_row_saves_and_closes() {
        assert_eq!(save_label(1, "Discard and close"), "Save and close");
        assert_eq!(save_label(1, "Discard and quit"), "Save and quit");
        assert_eq!(save_label(2, "Discard and close"), "Save all");
    }

    /// The dialog names the tab a close takes: the scenario by its map,
    /// another tab by its title.
    #[test]
    fn a_close_names_its_tab() {
        let app = App::new();
        let (what, discard) = doing(&app, Some(&Action::CloseDoc(Doc::Skulls)));
        assert_eq!((what.as_str(), discard), ("closing the Skulls tab", "Discard and close"));
        let (what, _) = doing(&app, Some(&Action::CloseDoc(Doc::Campaigns)));
        assert_eq!(what, "closing the Campaigns tab");
        assert!(doing(&app, Some(&Action::CloseDoc(Doc::Map))).0.starts_with("closing the scenario "));
        assert_eq!(doing(&app, Some(&Action::Quit)).0, "quitting");
    }

    /// Closing UI Screens names the tool, not the screen shown, and its
    /// Discard counts the screens it drops (the blind review's finding 6).
    #[test]
    fn closing_ui_screens_counts_what_discard_drops() {
        use crate::app::pending_edits::{Draft, Item};
        let app = App::new();
        assert_eq!(doing(&app, Some(&Action::CloseDoc(Doc::Ui))).0, "closing the UI Screens tab");
        let row = |s: &str| PendingEdit::Draft(Draft { label: s.into(), page: None, item: Item::UiScreen { screen: s.into() } });
        let list = PendingList { edits: vec![row("a"), row("b")], ..Default::default() };
        let close = Action::CloseDoc(Doc::Ui);
        assert_eq!(discard_words(Some(&close), &list, "Discard and close"), "Discard changes to 2 screens");
        assert_eq!(discard_words(Some(&Action::Quit), &list, "Discard and quit"), "Discard and quit");
    }
}
