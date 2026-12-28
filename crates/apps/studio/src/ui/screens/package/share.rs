//! The Sharing inspector: audience, checks, coverage and the explicit send.

#[path = "share/levels.rs"]
mod levels;

use std::cell::RefCell;

use serde_json::Value;

use crate::app::changes_view::View;
use crate::app::live_account::LiveAction;
pub(super) use crate::app::package_share::Check;
use crate::app::package_share::{CREDIT_STAYS, Fix, Form, OnLive, Part, UPDATE, named};
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::layout::{fact_row, section_column};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::start;
use crate::ui::kit::touch::scroll;
use crate::ui::kit::words;
use crate::ui::shell::Cx;

thread_local! {
    static LISTING_FOCUS: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Take a request from a repair button when drawing the package listing.
pub(super) fn take_listing_focus(app: &App) -> bool {
    LISTING_FOCUS.with_borrow_mut(|id| id.take().as_deref().is_some_and(|id| app.package_document.id() == Some(id)))
}

pub(super) fn shown(app: &mut App, id: &str, _last: Option<Check>) -> Check {
    app.share_shown(id)
}

/// Desktop export uses the toolbar and the native exporter checks.
pub(super) fn export_off(_check: &Check) -> Option<&str> {
    None
}

/// Read the manifest index stored on the item, even in a filtered or sorted list.
fn item_index(item: &Value) -> Option<usize> {
    usize::try_from(item["index"].as_u64()?).ok()
}

pub(super) fn file_status(check: &Check, item: &Value) -> (&'static str, Option<String>) {
    let Some(index) = item_index(item) else { return ("Unchecked", None) };
    let findings = if let Some(source) = item["source"].as_str() {
        check.file_findings.get(source).map_or(&[][..], Vec::as_slice)
    } else {
        &check.said
    };
    let findings = || findings.iter().filter(move |said| said.fix == Some(Fix::Item(index)));
    let blocked = findings().any(|said| said.stops);
    let reasons: Vec<_> = findings().filter(|said| said.stops == blocked).map(|said| crate::plain::shown(&said.words)).collect();
    if reasons.is_empty() {
        ("Ready", None)
    } else {
        let status = if blocked && reasons.iter().any(|why| why.contains("one of the game's own files")) {
            "Original game file"
        } else if blocked {
            "Blocked"
        } else {
            "Note"
        };
        (status, Some(reasons.join("\n")))
    }
}

/// Keep precisely the item identified by the original manifest finding.
fn repair_asset<'a>(check: &Check, read: &'a Value, index: usize) -> Option<&'a str> {
    if read["id"].as_str()? != check.id.as_str() {
        return None;
    }
    let item = read["items"].as_array()?.iter().find(|item| item_index(item) == Some(index))?;
    if let Some(source) = item["source"].as_str() {
        let finding = check.file_findings.get(source)?.iter().any(|said| said.fix == Some(Fix::Item(index)));
        if !finding {
            return None;
        }
    }
    item["asset"].as_str()
}

fn mends(fix: Fix) -> (&'static str, &'static str) {
    match fix {
        Fix::SignIn => ("Sign in", "Opens the Live menu"),
        Fix::Save => ("Save", "Saves every open edit"),
        Fix::Item(_) => ("Show it", "Selects the manifest item in Files"),
        Fix::Words => ("Fill it in", "Focuses the title in the sharing listing"),
    }
}

pub(super) fn weight(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

pub(super) fn goes(c: &Check) -> String {
    let files = if c.files == 1 { "1 file".to_owned() } else { format!("{} files", words::thousands(c.files)) };
    match c.form {
        Form::Files => format!("{files}, {}", weight(c.bytes)),
        Form::Recipe => format!("Its recipe: {files}, {}. Others build it from their own disc", weight(c.bytes)),
    }
}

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
            (Level::Done, format!("Live has its new {}", named(&p.words)), None)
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
    let newer = match &on {
        Some(OnLive::Words { newer, .. }) => newer.as_slice(),
        _ => &[],
    };
    let going: Vec<Part> = newer.iter().copied().filter(|p| p.goes()).collect();
    let mut mend = None;
    scroll(ui, "##package-sharing", cx.room, || {
        let w = ui.content_region_avail()[0];
        let stops = count(check);
        if stops == 0 {
            start::section_note(ui, "Ready to share", "", w);
            if let Some(who) = &check.who {
                feedback::message(ui, Level::Done, &format!("Signed in to Live as {who}"), w);
            }
            feedback::message(ui, Level::Done, "Package checked", w);
            if !check.said.iter().any(|said| said.fix == Some(Fix::Save)) {
                feedback::message(ui, Level::Done, "All changes saved", w);
            }
        }
        for (blocked, heading, level) in [(true, "Before you can share", Level::Error), (false, "Notes", Level::Info)] {
            let findings = check.said.iter().enumerate().filter(|(_, said)| said.stops == blocked);
            let count = findings.clone().count();
            if count == 0 {
                continue;
            }
            start::section_note(ui, heading, &words::thousands(count), w);
            for (n, said) in findings {
                feedback::explain(ui, level, &said.words, w);
                if let Some(fix) = said.fix {
                    let (label, does) = mends(fix);
                    let cannot_show = matches!(fix, Fix::Item(index) if cx.app.package_document.read.as_ref()
                        .and_then(|read| repair_asset(check, read, index)).is_none());
                    let id = format!("package-mend-{n}");
                    let mut button = Button::new(&id, label, does);
                    if matches!(fix, Fix::Item(_)) {
                        button = button.icon(Icon::Open);
                    }
                    if button.off(cannot_show.then_some("The original item is no longer in this package")).show(ui) {
                        mend = Some(fix);
                    }
                }
            }
        }

        start::section_note(ui, "On Live", "", w);
        let version = match (&on, &cx.app.live_account.packages) {
            (Some(OnLive::Nothing), _) => "Not shared yet".to_owned(),
            (Some(on), _) => on.words(),
            (_, Some(Err(_))) => "Could not read the Live listing".to_owned(),
            _ if check.who.is_none() => "Sign in to check".to_owned(),
            _ => "Checking Live…".to_owned(),
        };
        let column = section_column(ui, &[("Visible to", ""), ("Version", "")]);
        fact_row(ui, "Visible to", "", "Everyone on Live", column, None);
        fact_row(ui, "Version", "", &version, column, None);

        start::section_note(ui, "What goes to Live", "", w);
        let column = section_column(ui, &[("Package", ""), ("Files", ""), ("Size", "")]);
        fact_row(ui, "Package", "", &check.name, column, None);
        if going.is_empty() {
            fact_row(ui, "Files", "", &words::thousands(check.files), column, None);
            fact_row(ui, "Size", "", &weight(check.bytes), column, None);
            if check.form == Form::Recipe {
                feedback::explain(ui, Level::Info, "Players build the recipe from their own disc.", w);
            }
        } else {
            feedback::explain(ui, Level::Info, &format!("Only its new {}", named(&going)), w);
        }
        levels::draw(cx, w);

        let refusal = check.refusal();
        let off = refusal.as_deref().or_else(|| {
            if cx.app.live_account.busy() {
                Some("Live is busy with the last request")
            } else if !newer.is_empty() && going.is_empty() {
                Some(CREDIT_STAYS)
            } else {
                None
            }
        });
        if let Some(words) = off {
            let level = if stops > 0 { Level::Error } else { Level::Info };
            let words = if stops > 0 { "Fix the stops above to share on Live." } else { words };
            feedback::explain(ui, level, words, w);
        }
        let (id, label, does) = if going.is_empty() {
            ("package-share", "Share on Live", "Shares this package where everyone on Live can see and install it")
        } else {
            ("package-update", UPDATE, "Sends the new title, description or picture to Live")
        };
        if Button::new(id, label, does).icon(Icon::Upload).tone(Tone::Primary).off(off).show(ui) {
            if going.is_empty() {
                cx.app.share_start(&check.id);
            } else {
                cx.app.share_words_start(&check.id);
            }
        }
        if let Some((level, words, part)) = stands(cx.app, &check.id) {
            feedback::explain(ui, level, &words, w);
            if part.is_some() {
                feedback::progress(ui, w, part);
                crate::perf::keep_drawing("sharing a package");
            }
        }
    });
    match mend {
        Some(Fix::SignIn) => cx.actions.push(Action::Live(LiveAction::Menu)),
        Some(Fix::Save) => cx.actions.push(Action::SaveAll),
        Some(Fix::Item(index)) => {
            let document = &mut cx.app.package_document;
            if let Some(asset) = document.read.as_ref().and_then(|read| repair_asset(check, read, index)) {
                document.picked_item = Some(asset.to_owned());
                document.reveal_item = true;
                cx.app.changes_page.view = View::Files;
            }
        }
        Some(Fix::Words) => {
            cx.app.changes_page.view = View::Sharing;
            LISTING_FOCUS.with_borrow_mut(|id| *id = Some(check.id.clone()));
        }
        None => {}
    }
}

pub(super) fn count(check: &Check) -> usize {
    check.stops().count()
}

#[cfg(test)]
mod tests;
