//! The review before copied fields are pasted (docs/apps/studio/editor-tags.md,
//! "Copying several fields"): which fields change, old to new, and which
//! are skipped and why. **Paste** applies them as one undo step through
//! `Action::Clipboard`; Esc or **Cancel** leaves the tag alone.
//!
//! The dialog has a set width: the tag identities are in **From** and
//! **To**, a row names its field alone, and every column wraps, so old and
//! new values stay in view.
use dear_imgui_rs::{
    Key, TableColumnFlags, TableColumnWidth, TableOptions, TableSizingPolicy, Ui,
};
use map::TagId;
use serde_json::Value;

use super::PanelState;
use crate::app::field_clip::{self, FieldsClip, Plan};
use crate::app::interact::{ClipAction, PasteTo};
use crate::app::{Action, TagDoc};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::tips;
use tips::Bound;

/// The dialog's state while it is open.
pub struct Review {
    tag: TagId,
    element: String,
    clip: FieldsClip,
    plan: Result<Plan, String>,
    opening: bool,
}

/// A value in a row of the review.
fn show(v: &Value) -> String {
    let text = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if text.chars().count() > 40 {
        format!("{}...", text.chars().take(40).collect::<String>())
    } else {
        text
    }
}

/// The dialog's width in a viewport `room` wide.
fn review_width(room: f32) -> f32 {
    (room - 64.0).clamp(180.0, 760.0)
}

/// The field a row changes: one path when source and destination name it
/// alike, else both.
fn field_names(from: &str, to: &str) -> String {
    if from == to {
        to.to_owned()
    } else {
        format!("{from} -> {to}")
    }
}

/// Open the review a Cmd+V or a row menu asked for, and draw it while it
/// is open. Call once per panel, after its rows, at the panel's ID level.
pub(super) fn draw(ui: &Ui, doc: &TagDoc, tag: TagId, st: &mut PanelState, actions: &mut Vec<Action>) {
    if let Some(ask) = interact::take_review(tag) {
        let plan = field_clip::plan(doc, ask.tag, &ask.element, &ask.clip);
        st.review = Some(Review {
            tag: ask.tag,
            element: ask.element,
            clip: ask.clip,
            plan,
            opening: true,
        });
    }
    let Some(mut review) = st.review.take() else {
        return;
    };
    let n = review.clip.fields.len();
    let title = format!(
        "Paste {n} field{}###field-paste-review",
        if n == 1 { "" } else { "s" }
    );
    if std::mem::take(&mut review.opening) {
        ui.open_popup(&title);
    }
    let mut shown = true;
    let Some(_modal) = crate::ui::kit::dialog::auto_dialog(ui, &title, Some(&mut shown)) else {
        return;
    };
    // Recompute while open so the review reflects edits made since it opened.
    review.plan = field_clip::plan(doc, review.tag, &review.element, &review.clip);
    let source = review.clip.source().unwrap_or("Source unavailable (older clipboard)");
    let destination = field_clip::tag_path(doc, review.tag, "");
    let width = review_width(ui.main_viewport().work_size()[0]);
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    ui.text_disabled(format!("From: {source}"));
    ui.text_disabled(format!("To: {}", field_clip::tag_path(doc, review.tag, &review.element)));
    ui.text_disabled(review.clip.summary());
    let mut count = None;
    match &review.plan {
        Err(why) => {
            ui.text_colored(theme::WARN, why);
        }
        Ok(plan) => {
            if !plan.changes.is_empty()
                && let Some(_t) = ui.begin_table_with_sizing(
                    "##review-changes",
                    3,
                    TableOptions::new().sizing_policy(TableSizingPolicy::StretchProp),
                    [width, 0.0],
                    0.0,
                )
            {
                for (name, weight) in [("Field", 2.0), ("Old", 1.0), ("New", 1.0)] {
                    ui.table_setup_column(name, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(weight)));
                }
                ui.table_headers_row();
                // Each cell wraps at its own right edge.
                let _wrap = ui.push_text_wrap_pos(0.0);
                for c in &plan.changes {
                    ui.table_next_row();
                    ui.table_next_column();
                    ui.text(field_names(&c.from, &c.to));
                    if ui.is_item_hovered() {
                        tips::says(ui, format!(
                            "{} to {}",
                            field_clip::display_field(source, &c.from),
                            field_clip::display_field(&destination, &c.to)
                        ));
                    }
                    ui.table_next_column();
                    ui.text_disabled(show(&c.old));
                    ui.table_next_column();
                    ui.text(show(&c.new));
                }
            }
            if plan.changes.is_empty() {
                ui.text_disabled(plan.nothing());
            }
            if plan.unchanged > 0 {
                ui.text_disabled(format!("{} already hold the value", plan.unchanged));
            }
            if !plan.skipped.is_empty() {
                ui.separator();
                ui.text_disabled("Skipped");
                for s in &plan.skipped {
                    ui.bullet();
                    ui.text(format!("{}: {}", s.from, s.why));
                }
            }
            count = Some(plan.changes.len());
        }
    }
    drop(wrap);
    ui.separator();
    let (cancel, apply) = crate::ui::controls::action_group(ui, |row| {
        let cancel = Button::new("review-cancel", "Cancel", "Pastes nothing").key(Bound::Own("Escape"));
        let cancel = row.item(cancel.natural(ui), |ui| cancel.show(ui)) || ui.is_key_pressed(Key::Escape);
        let apply = count.is_some_and(|k| {
            let words = format!("Paste {k} field{}", if k == 1 { "" } else { "s" });
            let paste = Button::new("review-apply", &words, "Writes the values listed here, as one undo step")
                .tone(Tone::Primary)
                .off((k == 0).then_some("No field would change"));
            row.item(paste.natural(ui), |ui| paste.show(ui))
        });
        (cancel, apply)
    });
    if apply && !cancel {
        actions.push(Action::Clipboard(ClipAction::Paste {
            to: PasteTo::Fields { tag: review.tag, element: review.element.clone() },
            system: Some(crate::app::interact::Clip::Fields(review.clip.clone()).to_text()),
        }));
        ui.close_current_popup();
    } else if cancel {
        ui.close_current_popup();
    } else {
        st.review = Some(review);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_names_its_field_once_when_both_sides_agree() {
        assert_eq!(field_names("rounds", "rounds"), "rounds");
        assert_eq!(field_names("rounds", "barrels[1].rounds"), "rounds -> barrels[1].rounds");
    }

    #[test]
    fn the_review_fits_the_viewport() {
        assert_eq!(review_width(1920.0), 760.0);
        assert_eq!(review_width(600.0), 536.0);
        assert_eq!(review_width(100.0), 180.0);
    }
}
