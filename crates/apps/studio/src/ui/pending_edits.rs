//! The unsaved-edits dialog that Quit, Restart, another map, a tab's Close
//! (named in it) and Open show (`app/pending_edits.rs`): one row an edit, each with Save
//! (where the list can save it) and Review, the reason a row did not save
//! or could not be reviewed under it, then Save all, Discard and Cancel
//! ("Save and close" over one row), which Enter runs.
//! Drawn inside the open unsaved-changes popup.

use crate::ui::kit::words;
use dear_imgui_rs::Ui;

use crate::app::pending_edits::{PendingEdit, PendingList};
use crate::app::{Action, Answer, App, Doc};
use crate::theme;
use crate::ui::kit::button::{Button, ButtonKind};
use crate::ui::kit::dialog::{Body, Foot};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::size;

/// The Discard button's words for what the held action does.
fn discard_does(action: Option<&Action>) -> &'static str {
    match action {
        Some(Action::Quit) => "Discard and quit",
        Some(Action::RestartStudio) => "Discard and restart",
        Some(Action::CloseDoc(_)) => "Discard and close",
        _ => "Discard and open",
    }
}

/// The Discard button's words: what it drops, when that is a count of
/// files (closing UI Screens drops every edited screen, a row each).
fn discard_words(action: Option<&Action>, list: &PendingList) -> String {
    match action {
        Some(Action::CloseDoc(Doc::Ui)) => {
            let n = list.edits.len();
            format!("Discard changes to {n} screen{}", if n == 1 { "" } else { "s" })
        }
        _ => discard_does(action).to_owned(),
    }
}

/// A row's button, answered after the list is drawn.
enum RowPick {
    Save(PendingEdit),
    Review(PendingEdit),
}

/// The dialog's body; the caller closes the popup once nothing is held.
pub(super) fn draw(ui: &Ui, d: &Body<'_>, app: &mut App) {
    let Some(list) = app.pending_list().cloned() else {
        return;
    };
    let Some(asks) = app.unsaved_asks() else {
        return;
    };
    let discard_label = discard_words(app.pending(), &list);
    let closing_level = matches!(app.pending(), Some(Action::CloseDoc(Doc::Map)));
    let mut pick: Option<RowPick> = None;
    d.body(|| layout::column(ui, |column| {
        column.put(|_| d.ask(&asks.question, &asks.detail));
        // What this list's saves already wrote: Cancel does not take a written
        // file back, so the list says so.
        for receipt in &list.saved {
            column.put(|_| words::coloured(ui, theme::OK, format!("{} Saved {receipt}", theme::icon::CHECK)));
        }
        let notes = list.edits.iter().map(|edit| {
            usize::from(list.failure(edit).is_some()) + usize::from(list.review_failure(edit).is_some())
        }).sum::<usize>();
        let rows = list.edits.len() + notes;
        if rows != 0 {
            column.put(|_| d.well("##pending-edits", size::row() * rows as f32, || {
                for (i, edit) in list.edits.iter().enumerate() {
                    if let Some(asked) = edit_row(ui, app, &list, i, edit) {
                        pick = Some(asked);
                    }
                }
            }));
        }
    }));
    if let Some(pick) = pick {
        match pick {
            RowPick::Review(edit) => app.review_pending(&edit),
            RowPick::Save(edit) => app.save_pending_row(&edit),
        }
        return;
    }
    let none_save = list.edits.iter().all(|e| !e.saves_here()).then_some("Save these in their editors (Review)");
    let save = if closing_level { "Save and close".to_owned() } else { save_label(list.edits.len(), &discard_label) };
    let save_label = format!("{save}###pending-save-all");
    let cancel = Button::from_label("Cancel###pending-cancel", ButtonKind::Secondary)
        .does("Goes back to your work. Nothing is saved or lost");
    let discard_label = format!("{}###pending-discard", if closing_level { "Don’t save" } else { &discard_label });
    let discard = Button::from_label(&discard_label, ButtonKind::Danger)
        .does("Carries on without these edits, which are lost");
    let save = Button::from_label(&save_label, ButtonKind::Primary)
        .does("Writes each edit to its file, then carries on").off(none_save);
    if let Some(answer) = d.buttons(&[(Foot::Does, save), (Foot::Other, discard), (Foot::Leaves, cancel)]) {
        app.resolve(match answer {
            Foot::Leaves => Answer::Cancel,
            Foot::Other => Answer::Discard,
            Foot::Does => Answer::Save,
        });
    }
}

fn edit_row(ui: &Ui, app: &App, list: &PendingList, i: usize, edit: &PendingEdit) -> Option<RowPick> {
    let id = format!("pending-edit-{i}");
    let label = edit.label(app);
    let hit = Row::new(&id, &label).list().does("Has options to save or review this change")
        .trail_on_hover(Icon::More, "More", "Shows ways to save or review this change").show(ui);
    let asked = hit.trail || hit.at.asks_menu(ui);
    let mut pick = None;
    if let Some(_menu) = menu::context_at(ui, &id, hit.at.rect(), asked) {
        if edit.saves_here() && MenuRow::from_label(&format!("Save###pending-save-{i}"))
            .does("Writes this edit to its file in the package").show(ui)
        {
            pick = Some(RowPick::Save(edit.clone()));
        }
        let review = edit.saved_by().unwrap_or("Opens this change in its editor");
        if MenuRow::from_label(&format!("Review###pending-review-{i}")).does(review).show(ui) {
            pick = Some(RowPick::Review(edit.clone()));
        }
    }
    if let Some(why) = list.failure(edit) {
        words::note(ui, &format!("Not saved: {why}"), Some(theme::ERROR));
    }
    if let Some(why) = list.review_failure(edit) {
        words::note(ui, &format!("Review could not open it: {why}"), Some(theme::ERROR));
    }
    pick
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

    /// The dialog names the tab a close takes: the level by its name,
    /// another tab by its title.
    #[test]
    fn a_close_names_its_tab() {
        let app = App::new();
        let close = Action::CloseDoc(Doc::Skulls);
        assert_eq!((app.held_words(&close).as_str(), discard_does(Some(&close))), ("closing the Skulls tab", "Discard and close"));
        assert_eq!(app.held_words(&Action::CloseDoc(Doc::Campaigns)), "closing the Campaigns tab");
        assert!(app.held_words(&Action::CloseDoc(Doc::Map)).starts_with("closing the level "));
        assert_eq!(app.held_words(&Action::Quit), "quitting");
    }

    /// Closing UI Screens names the tool, not the screen shown, and its
    /// Discard counts the screens it drops (the blind review's finding 6).
    #[test]
    fn closing_ui_screens_counts_what_discard_drops() {
        use crate::app::pending_edits::{Draft, Item};
        let app = App::new();
        assert_eq!(app.held_words(&Action::CloseDoc(Doc::Ui)), "closing the UI Screens tab");
        let row = |s: &str| PendingEdit::Draft(Draft { label: s.into(), page: None, item: Item::UiScreen { screen: s.into() } });
        let list = PendingList { edits: vec![row("a"), row("b")], ..Default::default() };
        let close = Action::CloseDoc(Doc::Ui);
        assert_eq!(discard_words(Some(&close), &list), "Discard changes to 2 screens");
        assert_eq!(discard_words(Some(&Action::Quit), &list), "Discard and quit");
    }
}
