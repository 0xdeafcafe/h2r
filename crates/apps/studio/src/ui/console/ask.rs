//! "Ask Agent": one request about what the owner is looking at, sent to the
//! assistant as an Agent request (`app::agent_edit`, docs/apps/studio/assistant.md,
//! "Agent requests"). The subject (tag or squad, map, package, scope) is
//! captured when the box opens and shown above the request; a box whose
//! subject is no longer what is in front does not send. Once sent, the box
//! shows the request where it was asked: what the assistant changed, original
//! against proposed, its review, and the owner's Roll back, One undo step
//! and End. Accept stays in the Review panel.

use crate::ui::kit::words;
use std::cell::RefCell;

use dear_imgui_rs::Ui;

use crate::app::agent_edit::{AgentAction, Ask, AskScope, Phase, RequestView, Subject};
use crate::app::review::{ReviewAction, State as Verdict};
use crate::app::{Action, App, ScriptAction};
use crate::theme;
use crate::ui::kit::{bar::action_group, tips};

const MAX_REQUEST_BYTES: usize = 4096;

/// Changes the box lists before "and N more".
const SHOWN_CHANGES: usize = 12;

/// What the box shows over the request.
fn lines(scope: &AskScope) -> Vec<String> {
    let c = &scope.context;
    let package = c.package.as_deref().unwrap_or("none");
    vec![scope.subject.label(), format!("Map {} · package {package} · {}", c.map, c.scope)]
}

/// The request Send gives for `request`, or why none goes. `now` is the
/// subject in front now: a box opened on another one is stale.
fn ask(opened: &AskScope, now: Option<&AskScope>, request: &str) -> Result<Ask, &'static str> {
    if now != Some(opened) {
        return Err("The box was opened on something else: ask about what is in front");
    }
    let request = request.trim();
    if request.is_empty() {
        return Err("Describe the change first");
    }
    if request.len() > MAX_REQUEST_BYTES {
        return Err("The request is too long to send");
    }
    Ok(Ask { scope: opened.clone(), request: request.to_owned() })
}

/// The one-line chip beside the button.
pub(super) fn chip(view: &RequestView) -> String {
    let review = match view.review {
        Some((id, state)) => format!(" · review {id} {}", state.label().to_lowercase()),
        None => String::new(),
    };
    format!("#{} {} · {} changed{review}", view.id, view.phase.label(), view.changes.len() + view.more)
}

/// The box's state: the subject it opened on and what has been typed.
#[derive(Default)]
struct Draft {
    subject: Option<AskScope>,
    request: String,
}

thread_local! {
    /// Studio draws on one thread; the box is one at a time.
    static DRAFT: RefCell<Draft> = RefCell::default();
}

/// The "Ask Agent" button, the chip of its newest request (`view`) and
/// the box both open, for `subject` (what is in front now); disabled, with
/// `off` as its tooltip, without one.
pub(super) fn button(
    ui: &Ui,
    label: &str,
    id: &str,
    subject: Option<AskScope>,
    view: Option<RequestView>,
    chip_width: Option<f32>,
    off: &str,
    actions: &mut Vec<Action>,
) {
    let popup = format!("Ask Agent###{id}-box");
    let why = subject.is_none().then_some(off);
    let open = action_group(ui, |row| {
        let open = row.action_off(label, id, why);
        tips::says(ui, "Asks the assistant for a change to this. It answers in its own panel");
        let Some(view) = view.as_ref().filter(|_| chip_width.is_none_or(|w| w >= ui.calc_text_size("…")[0])) else {
            return open;
        };
        let colour = match view.phase {
            Phase::Working | Phase::Proposed if !view.notes.is_empty() => theme::WARN,
            Phase::Working | Phase::Proposed => theme::OK,
            Phase::RolledBack | Phase::Ended => theme::DIM,
        };
        let full = chip(view);
        let clipped = chip_width.map(|w| crate::ui::kit::overlay::fit_text(ui, &full, w));
        let shown = clipped.as_deref().unwrap_or(&full);
        let clicked = row.item(ui.calc_text_size(shown)[0], |ui| {
            if chip_width.is_some() {
                ui.align_text_to_frame_padding();
            }
            words::coloured(ui, colour, shown);
            let clicked = ui.is_item_clicked();
            tips::says(ui, format!("{full} · Click to compare and review"));
            clicked
        });
        open || clicked
    });
    if open {
        DRAFT.with_borrow_mut(|draft| {
            // Another subject starts empty: a request never moves over.
            if draft.subject != subject {
                draft.request.clear();
            }
            draft.subject = subject.clone();
        });
        crate::ui::kit::popup_anchor::open_popup_below(ui, &popup);
    }
    let Some(_box) = crate::ui::kit::popup_anchor::begin_popup_below(ui, &popup) else {
        return;
    };
    if let Some(view) = &view {
        card(ui, id, view, actions);
        ui.separator();
    }
    DRAFT.with_borrow_mut(|draft| {
        let Some(opened) = draft.subject.clone() else {
            return;
        };
        for (i, line) in lines(&opened).iter().enumerate() {
            if i == 0 {
                words::body(ui, line);
            } else {
                words::coloured(ui, theme::DIM, line);
            }
        }
        if subject.as_ref() != Some(&opened) {
            words::coloured(ui,
                theme::WARN,
                match &subject {
                    Some(now) => format!("Stale: {} is in front now", now.subject.label()),
                    None => "Stale: nothing editable is in front now".to_owned(),
                },
            );
            if let Some(now) = &subject
                && tips::told(ui, crate::ui::kit::button::action_off(ui, "Ask about it instead", &format!("{id}-retarget"), None), "Asks about what is in front instead, and empties the request")
            {
                draft.subject = Some(now.clone());
                draft.request.clear();
            }
        }
        let entered = crate::ui::kit::field::TextField::new(&format!("{id}-request"), crate::ui::kit::tips::Tip::new("Request", "What the assistant is to change here, in your own words. Enter sends it"), "Describe the change", 420.0).on_return().show(ui, &mut draft.request);
        let sent_ask = ask(&opened, subject.as_ref(), &draft.request);
        let sent = action_group(ui, |row| {
            let sent = row.action_off("Send", &format!("{id}-send"), sent_ask.as_ref().err().copied());
            tips::says(ui, "Asks the assistant to make the change to what is named above");
            let note = "It stages the change here and leaves it for your review";
            row.item(ui.calc_text_size(note)[0], |ui| words::coloured(ui, theme::DIM, note));
            sent
        });
        if (sent || entered)
            && let Ok(ask) = sent_ask
        {
            actions.push(Action::Script(ScriptAction::Agent(AgentAction::Ask(Box::new(ask)))));
            draft.request.clear();
            ui.close_current_popup();
        }
    });
}

/// The request as the box shows it: original against proposed, notes,
/// and the owner's buttons. Accept is the Review panel's.
fn card(ui: &Ui, id: &str, view: &RequestView, actions: &mut Vec<Action>) {
    words::body(ui, format!("Agent request #{} · {}", view.id, view.phase.label()));
    if let Some((review, state)) = view.review {
        ui.same_line();
        let colour = match state {
            Verdict::Accepted => theme::OK,
            Verdict::Pending => theme::WARN,
            _ => theme::DIM,
        };
        words::coloured(ui, colour, format!("review {review}: {}", state.label()));
    }
    words::coloured(ui, theme::DIM, format!("\u{201c}{}\u{201d}", view.request));
    if view.changes.is_empty() {
        let line = match view.calls {
            0 => "Nothing staged yet".to_owned(),
            n => format!("{n} edits by the assistant"),
        };
        words::coloured(ui, theme::DIM, line);
    } else {
        words::coloured(ui, theme::DIM, "Field · original -> proposed");
        for c in view.changes.iter().take(SHOWN_CHANGES) {
            words::body(ui, &c.path);
            ui.same_line();
            words::coloured(ui, theme::DIM, &c.original);
            ui.same_line();
            words::body(ui, "->");
            ui.same_line();
            words::coloured(ui, theme::OK, &c.proposed);
        }
        let more = view.changes.len().saturating_sub(SHOWN_CHANGES) + view.more;
        if more > 0 {
            words::coloured(ui, theme::DIM, format!("and {more} more"));
        }
    }
    for note in &view.notes {
        words::warning(ui, note);
    }
    let agent = |a: AgentAction| Action::Script(ScriptAction::Agent(a));
    let off = |r: &Result<(), String>| r.as_ref().err().cloned();
    action_group(ui, |row| {
        if let Some((review, _)) = view.review {
            if row.action_off("Open review", &format!("{id}-review"), None) {
                actions.push(Action::Review(ReviewAction::Open(review)));
            }
            tips::says(ui, "Accept, ask for changes or discard it in the Review panel");
        }
        let rollback = row.action_off("Roll back all", &format!("{id}-rollback"), off(&view.roll_back).as_deref());
        if tips::told(ui, rollback, "Undoes every edit the assistant made for this request") {
            actions.push(agent(AgentAction::RollBack(view.id)));
        }
        let group = row.action_off("One undo step", &format!("{id}-group"), off(&view.group).as_deref());
        if tips::told(ui, group, "Joins the assistant's edits for this request, so one Undo takes them all back") {
            actions.push(agent(AgentAction::Group(view.id)));
        }
        let end = (!view.phase.open()).then_some("The request is closed");
        let end = row.action_off("End request", &format!("{id}-end"), end);
        if tips::told(ui, end, "Stops the assistant from editing for this request. What it changed stays") {
            actions.push(agent(AgentAction::End(view.id)));
        }
    });
}

/// The scope for the tag in front, if it can be edited.
pub(super) fn tag_subject(app: &App) -> Option<AskScope> {
    app.active_tag_context()
        .map(|(key, context)| AskScope { subject: Subject::Tag(key), context })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::requests::EditContext;

    fn squad(index: usize) -> AskScope {
        AskScope {
            subject: Subject::Squad { scenario: r"scnr:levels\a10\a10".into(), index, name: "grunts".into() },
            context: EditContext {
                map: "a10".into(),
                package: None,
                scope: "this scenario only (a10)".into(),
            },
        }
    }

    #[test]
    fn the_box_names_its_subject_and_scope() {
        let lines = lines(&squad(2));
        assert_eq!(lines[0], "Squad grunts (#2)");
        assert_eq!(lines[1], "Map a10 · package none · this scenario only (a10)");
    }

    #[test]
    fn an_empty_or_huge_request_is_not_sent() {
        let s = squad(2);
        assert!(ask(&s, Some(&s), "  ").is_err());
        assert!(ask(&s, Some(&s), &"x".repeat(MAX_REQUEST_BYTES + 1)).is_err());
        let sent = ask(&s, Some(&s), " add a spawn ").unwrap();
        assert_eq!(sent.request, "add a spawn");
        assert_eq!(sent.scope, s);
    }

    #[test]
    fn a_box_opened_on_another_subject_does_not_send() {
        let opened = squad(2);
        assert!(ask(&opened, Some(&squad(3)), "add a spawn").is_err(), "another squad is in front");
        assert!(ask(&opened, None, "add a spawn").is_err(), "nothing is in front");
        let mut moved = squad(2);
        moved.context.package = Some("street-pass".into());
        assert!(ask(&opened, Some(&moved), "add a spawn").is_err(), "another package is open");
    }

    #[test]
    fn the_chip_counts_changes_and_names_the_review() {
        let view = RequestView {
            id: 3,
            phase: Phase::Proposed,
            request: "fire faster".into(),
            review: Some((12, Verdict::Pending)),
            changes: vec![crate::app::agent_edit::Change {
                path: "rounds_per_second".into(),
                original: "4".into(),
                proposed: "6".into(),
            }],
            more: 2,
            calls: 1,
            notes: Vec::new(),
            roll_back: Ok(()),
            group: Ok(()),
        };
        assert_eq!(chip(&view), "#3 Proposed · 3 changed · review 12 pending");
    }
}
