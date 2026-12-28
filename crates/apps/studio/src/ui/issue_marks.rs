//! What the running game says is wrong with an edit (`play::issues`), as
//! marks beside what it is about: a row of a placement list, and a field of
//! a tag with the two ways to end a difference.

use dear_imgui_rs::Ui;
use map::TagId;

use super::kit::bar;
use super::kit::button::{Button, Tone};
use super::kit::feedback::{self, Level};
use super::kit::tips::{Bound, Tip};
use crate::app::App;
use crate::play::issues::{Issue, IssueIndex, Kind};
use crate::play::{Apply, LinkTone};
use crate::theme;

pub(crate) fn issues(app: &App) -> &IssueIndex {
    app.pairing.link.as_ref().map_or(IssueIndex::empty(), |link| link.issues.as_ref())
}

fn mark(kind: Kind) -> Option<(LinkTone, &'static str)> {
    match kind {
        Kind::Refused => Some((LinkTone::Error, "Refused")),
        Kind::Mismatch => Some((LinkTone::Warn, "Changed in game")),
        _ => None,
    }
}

/// A placement's mark in a list: the words after its title and the title's
/// ink.
pub(super) fn of_row(issue: Option<&Issue>) -> Option<(&'static str, [f32; 4])> {
    issue.and_then(|i| mark(i.kind)).map(|(tone, words)| (words, theme::link_colour(tone)))
}

fn problem(ui: &Ui, kind: Kind, why: &str, at: Option<u32>, resolution: &mut Option<Apply>) {
    let Some((tone, words)) = mark(kind) else {
        return;
    };
    let level = if tone == LinkTone::Error { Level::Error } else { Level::Warning };
    let reason = match kind {
        Kind::Mismatch => "The game and the draft have different values for this field",
        _ => "The game did not accept this change",
    };
    let width = ui.content_region_avail()[0];
    bar::action_group(ui, |row| {
        row.item(feedback::state_width(ui, words), |ui| {
            feedback::state(ui, "issue", Some(level), &Tip::new(words, reason).note(why));
        });
        if let Some(at) = at.filter(|_| kind == Kind::Mismatch) {
            let take = |name| Button::new("take", name, "Puts the game's value in this field").tone(Tone::Link);
            let full = take("Take the game's value");
            let link = if full.natural(ui) > width { take("Use game") } else { full };
            if row.show(link.key(Bound::Focused("Return"))) {
                *resolution = Some(Apply::Take(at));
            }
            let overwrite = Button::new("overwrite", "Overwrite", "Replaces the game's value with the one in this draft");
            if row.show(overwrite.tone(Tone::Link).key(Bound::Focused("Return"))) {
                *resolution = Some(Apply::Overwrite(at));
            }
        }
    });
}

/// The marks under a tag's fields, for `fields::panel_with_marks`.
pub(super) fn of_tag_fields<'a>(ui: &'a Ui, issues: &'a IssueIndex, resolution: &'a mut Option<Apply>) -> impl FnMut(TagId, u32) + 'a {
    move |tag, at| {
        for (i, issue) in issues.tag_field(tag, at).enumerate() {
            let _field = ui.push_id(at as usize);
            let _issue = ui.push_id(i);
            problem(ui, issue.kind, &issue.text, issue.at, resolution);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_conflict_keeps_both_resolutions_on_the_right_field() {
        use crate::headless::{Headless, ONE_CONTEXT};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([600.0, 400.0], 1.0).unwrap();
        let draw = |h: &mut Headless, answer: &mut Option<Apply>| {
            h.draw(|ui| {
                ui.window("Field###conflict").size([155.0, 210.0], dear_imgui_rs::Condition::Always).build(|| {
                    if answer.is_none() {
                        problem(ui, Kind::Mismatch, "The game changed this value", Some(42), answer);
                    }
                });
            }).unwrap();
        };
        for id in ["##take", "##overwrite"] {
            let mut answer = None;
            draw(&mut h, &mut answer);
            draw(&mut h, &mut answer);
            let (_, at) = h.scene.find(id).unwrap();
            let (_, mark) = h.scene.find("##issue").unwrap();
            assert!(at[1] > mark[1], "the links wrap below the field status");
            for down in [false, true, false] {
                h.mouse(at, down);
                draw(&mut h, &mut answer);
            }
            assert!(matches!((id, &answer), ("##take", Some(Apply::Take(42))) | ("##overwrite", Some(Apply::Overwrite(42)))));
            draw(&mut h, &mut answer);
            assert!(h.scene.find(id).is_err());
        }
    }
}
