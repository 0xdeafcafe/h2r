//! What the running game says is wrong with an edit (`play::issues`), as
//! marks beside what it is about: a row of a placement list, and a field of
//! a tag with the two ways to end a difference.

use dear_imgui_rs::Ui;
use map::TagId;

use super::kit::button::Button;
use super::kit::feedback::{self, Level};
use super::kit::tips::Tip;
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

fn problem(ui: &Ui, issue: &Issue, resolution: &mut Option<Apply>) {
    let Some((tone, words)) = mark(issue.kind) else {
        return;
    };
    let level = if tone == LinkTone::Error { Level::Error } else { Level::Warning };
    feedback::state(ui, "issue", Some(level), &Tip::new(words, &issue.text));
    crate::ui::kit::words::wrapped(ui, &issue.text);
    if issue.kind == Kind::Mismatch
        && let Some(at) = issue.at
    {
        let _id = ui.push_id(at as usize);
        crate::ui::kit::bar::action_group(ui, |row| {
            if row.show(Button::new("take", "Take the game's value", "Puts what the game holds in this field")) {
                *resolution = Some(Apply::Take(at));
            }
            if row.show(Button::new("overwrite", "Overwrite", "Sends this field's value to the game again")) {
                *resolution = Some(Apply::Overwrite(at));
            }
        });
    }
}

/// The marks under a tag's fields, for `fields::panel_with_marks`.
pub(super) fn of_tag_fields<'a>(ui: &'a Ui, issues: &'a IssueIndex, resolution: &'a mut Option<Apply>) -> impl FnMut(TagId, u32) + 'a {
    move |tag, at| {
        for issue in issues.tag_field(tag, at) {
            problem(ui, issue, resolution);
        }
    }
}
