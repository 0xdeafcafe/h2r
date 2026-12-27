//! A `change_set` item in the Review panel
//! (docs/apps/studio/agent-api/studio-tools.md, "A copy of its own"): each
//! edit an assistant made in its copy, beside what the owner's level says
//! now. An edit of a field the owner has changed since stands first, with
//! the three values and the owner's choice; the rest go in as they are.

use dear_imgui_rs::Ui;

use crate::app::change_sets::{Fit, Stands, in_words, summary};
use crate::app::review::ReviewAction;
use crate::app::{Action, App};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::tokens as t;
use crate::ui::kit::words::paragraph;

/// How many edits are listed; the summary counts them all.
const LISTED: usize = 100;

/// What an edit does, in words.
fn does(fit: &Fit) -> String {
    let now = in_words(&fit.now);
    match fit.verb.as_deref() {
        None => format!("{} becomes {now}", in_words(&fit.was)),
        Some("add" | "duplicate" | "insert") => "One is added".to_owned(),
        Some("remove") => "One is removed".to_owned(),
        Some("clear") => "All of them are removed".to_owned(),
        Some("move") => "One is moved in the list".to_owned(),
        Some(other) => format!("{other}: {now}"),
    }
}

/// What the owner is told of a clash.
fn clash(fit: &Fit) -> String {
    match (&fit.yours, &fit.verb) {
        (Some(yours), None) => format!("You changed it to {} since. It was {}, and this makes it {}.", in_words(yours), in_words(&fit.was), in_words(&fit.now)),
        _ => format!("You changed what is in it since. {}.", does(fit)),
    }
}

/// The set's edits, the clashes first. Whether Accept has anything to do.
pub(super) fn draw(ui: &Ui, app: &mut App, set: &str, actions: &mut Vec<Action>, w: f32) -> bool {
    let fits = match app.change_set_fits(set) {
        Ok(fits) => fits,
        Err(why) => {
            feedback::explain(ui, Level::Warning, &format!("It cannot be compared: {why}"), w);
            return false;
        }
    };
    paragraph(ui, &summary(&fits), t::TEXT, w);
    let mut rows: Vec<(usize, &Fit)> = fits.iter().enumerate().collect();
    rows.sort_by_key(|(_, fit)| match fit.stands {
        Stands::Clash => 0,
        Stands::Moved(_) | Stands::Refused(_) => 1,
        Stands::Fits => 2,
        Stands::Same | Stands::Out => 3,
    });
    for (at, fit) in rows.iter().take(LISTED) {
        let place = if fit.path.is_empty() { fit.id.clone() } else { format!("{}: {}", fit.id, fit.path) };
        paragraph(ui, &place, t::DIM, w);
        match &fit.stands {
            Stands::Fits => paragraph(ui, &does(fit), t::TEXT, w),
            Stands::Same => paragraph(ui, "Yours says that already", t::DIM, w),
            Stands::Out => paragraph(ui, "Left out by you", t::DIM, w),
            Stands::Moved(why) => feedback::explain(ui, Level::Warning, &format!("Left out: {why}. Ask for it to be made again."), w),
            Stands::Refused(why) => feedback::explain(ui, Level::Warning, &format!("Left out: {why}"), w),
            Stands::Clash => {
                feedback::explain(ui, Level::Warning, &clash(fit), w);
                let (words, tip) = if fit.take {
                    ("Keep mine", "Accept leaves this one as you have it")
                } else {
                    ("Take the change", "Accept puts this one over yours. Undo brings yours back")
                };
                if Button::new(&format!("change-set-{at}"), words, tip).show(ui) {
                    actions.push(Action::Review(ReviewAction::Take { set: set.to_owned(), row: *at, take: !fit.take }));
                }
                paragraph(ui, if fit.take { "Accept takes the change" } else { "Accept keeps yours" }, t::DIM, w);
            }
        }
    }
    if rows.len() > LISTED {
        paragraph(ui, &format!("and {} more", rows.len() - LISTED), t::DIM, w);
    }
    fits.iter().any(Fit::goes)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_clash_says_all_three_values() {
        let mut fit = Fit {
            id: "vehi:warthog".into(),
            path: "mass".into(),
            verb: None,
            was: json!(1800),
            now: json!(2700),
            yours: Some(json!(2000)),
            stands: Stands::Clash,
            take: false,
        };
        assert_eq!(clash(&fit), "You changed it to 2000 since. It was 1800, and this makes it 2700.");
        fit.verb = Some("remove".into());
        assert_eq!(clash(&fit), "You changed what is in it since. One is removed.");
        assert_eq!(in_words(&json!([1.5, "a", null])), "1.5, a, nothing");
    }
}
