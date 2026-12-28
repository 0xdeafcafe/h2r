//! The Sharing pane: what goes to Live, everything that keeps it here, each
//! with what puts it right, and how the last share went.

use crate::app::live_account::LiveAction;
pub(super) use crate::app::package_share::Check;
use crate::app::package_share::{CREDIT_STAYS, Fix, Form, OnLive, Part, UPDATE, named};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

/// What there is to say of sharing package `id`, which the app keeps.
pub(super) fn shown(app: &mut App, id: &str, _last: Option<Check>) -> Check {
    app.share_shown(id)
}

/// What a reason's button says and does.
fn mends(fix: Fix) -> (&'static str, &'static str) {
    match fix {
        Fix::SignIn => ("Sign in", "Opens the Live menu"),
        Fix::Save => ("Save", "Saves every open edit"),
        Fix::Item(_) => ("Show it", "Goes to the thing it is about"),
        Fix::Words => ("Fill it in", "Goes to its name, picture and words"),
    }
}

/// `bytes` as a person reads a size.
pub(super) fn weight(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// What goes, in one line.
pub(super) fn goes(c: &Check) -> String {
    let files = if c.files == 1 { "1 file".to_owned() } else { format!("{} files", crate::ui::kit::words::thousands(c.files)) };
    match c.form {
        Form::Files => format!("{files}, {}", weight(c.bytes)),
        Form::Recipe => format!("Its recipe: {files}, {}. Others build it from their own disc", weight(c.bytes)),
    }
}

/// How the share of package `id` stands: the words, how bad, and how much
/// of it Live has while it goes.
fn stands(app: &App, id: &str) -> Option<(Level, String, Option<f32>)> {
    let live = &app.live_account;
    if let Some(s) = live.sending.as_ref().filter(|s| s.id == id) {
        if s.words {
            return Some((Level::Info, "Updating it on Live".to_owned(), None));
        }
        let (sent, of) = (s.sent(), s.files);
        let part = sent as f32 / of.max(1) as f32;
        return Some((Level::Info, format!("Sharing it: {sent} of {of} files are on Live"), Some(part)));
    }
    let (_, how) = live.shared.as_ref().filter(|(of, _)| of == id)?;
    Some(match how {
        Ok(p) if !p.words.is_empty() => {
            (Level::Done, format!("Live has its new {}. What is in it is as it was", named(&p.words)), None)
        }
        Ok(p) if p.created => (Level::Done, "It is on Live. Everyone there can install it".to_owned(), None),
        Ok(_) => (Level::Done, "It was on Live already, with nothing new in it".to_owned(), None),
        Err(why) => (Level::Error, why.clone(), None),
    })
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, check: &Check) {
    let ui = cx.ui;
    cx.app.live_account.look_at_packages(check.live_id());
    let on = cx.app.on_live(check);
    // What is newer here of what it says, when that is all that is.
    let newer: &[Part] = match &on {
        Some(OnLive::Words { newer, .. }) => newer,
        _ => &[],
    };
    let going: Vec<Part> = newer.iter().copied().filter(|p| p.goes()).collect();
    let mut mend = None;
    scroll(ui, "##package-sharing", cx.room, || {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        let start = |y: f32| ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let below = || ui.cursor_screen_pos()[1] + space::ICON;
        start(y + space::EDGE);
        let goes = if going.is_empty() { goes(check) } else { format!("Only its new {}", named(&going)) };
        feedback::message(ui, Level::Info, &goes, w);
        start(below());
        let who = check.who.as_ref().map_or_else(|| "Signed out of Live".to_owned(), |who| format!("As {who} on Live"));
        feedback::message(ui, if check.who.is_some() { Level::Info } else { Level::Warning }, &who, w);

        for (n, said) in check.said.iter().enumerate() {
            start(below());
            feedback::explain(ui, if said.stops { Level::Error } else { Level::Info }, &said.words, w);
            if let Some(fix) = said.fix {
                let (words, does) = mends(fix);
                start(below());
                if Button::new(&format!("package-mend-{n}"), words, does).show(ui) {
                    mend = Some(fix);
                }
            }
        }

        start(below() + space::ICON);
        let refusal = check.refusal();
        let off = if cx.app.live_account.busy() {
            Some("Live is busy with the last request")
        } else if refusal.is_none() && !newer.is_empty() && going.is_empty() {
            Some(CREDIT_STAYS)
        } else {
            refusal.as_deref()
        };
        if going.is_empty() {
            let share = Button::new("package-share", "Share", "Puts it on Live, where everyone can install it");
            if share.tone(Tone::Primary).off(off).show(ui) {
                cx.app.share_start(&check.id);
            }
        } else {
            let update = Button::new("package-update", UPDATE, "Sends its new title, description or picture. What is in it stays as it is");
            if update.tone(Tone::Primary).off(off).show(ui) {
                cx.app.share_words_start(&check.id);
            }
        }
        if let Some((level, words, part)) = stands(cx.app, &check.id) {
            start(below());
            feedback::explain(ui, level, &words, w);
            if part.is_some() {
                start(below());
                feedback::progress(ui, w, part);
                crate::perf::keep_drawing("sharing a package");
            }
        }
        start(below());
        end_at(ui, [x, ui.cursor_screen_pos()[1]]);
        match (&cx.app.live_account.packages, &on) {
            (_, Some(on)) => words_in(ui, &on.words()),
            (Some(Err(why)), _) => words_in(ui, &format!("What Live has of it could not be read. {why}")),
            _ => {}
        }
    });
    match mend {
        Some(Fix::SignIn) => cx.actions.push(Action::Live(LiveAction::Menu)),
        Some(Fix::Save) => cx.actions.push(Action::SaveAll),
        Some(Fix::Item(n)) => {
            cx.app.package_document.picked_item = Some(format!("item:{}:{n}", check.id));
            cx.app.package_document.reveal_item = true;
        }
        Some(Fix::Words) => cx.show_pane("about"),
        None => {}
    }
}

/// The lines of the check at which a tab shows a count.
pub(super) fn count(check: &Check) -> usize {
    check.stops().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_reads_as_a_person_says_it() {
        assert_eq!([weight(12), weight(1500), weight(3_500_000)], ["12 bytes", "2 KB", "3.3 MB"]);
        let c = Check { files: 1, bytes: 12, ..Check::default() };
        assert_eq!(goes(&c), "1 file, 12 bytes");
        assert!(goes(&Check { form: Form::Recipe, ..c }).contains("their own disc"));
    }
}
