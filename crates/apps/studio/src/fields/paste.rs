//! The review before copied fields are pasted (docs/apps/studio/editor-tags.md,
//! "Copying several fields"): which fields change, old to new, and which
//! are skipped and why. **Paste** applies them as one undo step through
//! `Action::Clipboard`; Esc or **Cancel** leaves the tag alone.
use dear_imgui_rs::{Key, Ui, WindowFlags};
use map::TagId;
use serde_json::Value;

use super::PanelState;
use crate::app::field_clip::{self, FieldsClip, Plan};
use crate::app::interact::{ClipAction, PasteTo};
use crate::app::{Action, TagDoc};
use crate::theme;
use crate::ui::interact;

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
    let Some(_modal) = ui
        .begin_modal_popup_config(&title)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
        .begin()
    else {
        return;
    };
    // Recompute while open so the review reflects edits made since it opened.
    review.plan = field_clip::plan(doc, review.tag, &review.element, &review.clip);
    let source = review.clip.source().unwrap_or("Source unavailable (older clipboard)");
    let destination = field_clip::tag_path(doc, review.tag, "");
    ui.text_disabled(format!("From: {source}"));
    ui.text_disabled(format!("To: {}", field_clip::tag_path(doc, review.tag, &review.element)));
    ui.text_disabled(review.clip.summary());
    let mut apply = false;
    match &review.plan {
        Err(why) => {
            ui.text_colored(theme::WARN, why);
        }
        Ok(plan) => {
            if let Some(_t) = ui.begin_table("##review-changes", 3) {
                for c in &plan.changes {
                    ui.table_next_row();
                    ui.table_next_column();
                    ui.text(format!("{} → {}", field_clip::display_field(source, &c.from),
                        field_clip::display_field(&destination, &c.to)));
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
                    ui.bullet_text(format!("{}: {}", field_clip::display_field(source, &s.from), s.why));
                }
            }
            ui.separator();
            let k = plan.changes.len();
            let _off = ui.begin_disabled_with_cond(k == 0);
            apply = ui.button(format!(
                "Paste {k} field{}##review-apply",
                if k == 1 { "" } else { "s" }
            ));
        }
    }
    ui.same_line();
    let cancel = ui.button("Cancel##review-cancel") || ui.is_key_pressed(Key::Escape);
    if apply {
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
