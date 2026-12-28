//! A `change_set` item in the Review panel
//! (docs/apps/studio/agent-api/studio-tools.md, "A copy of its own"): each
//! edit an assistant made in its copy, beside what the owner's level says
//! now. An edit of a field the owner has changed since stands first, with
//! the three values and the owner's choice; the rest go in as they are.

use dear_imgui_rs::Ui;

use crate::app::change_sets::{Fit, Stands, in_words, summary};
use crate::app::review::ReviewAction;
use crate::app::{Action, App};
use crate::ui::kit::either::{Either, Face};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Table;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::words;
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

/// A clash is a choice about a future Accept. Neither side writes the level.
fn choice(ui: &Ui, set: &str, at: usize, fit: &Fit, place: &str, w: f32) -> Option<Action> {
    let base = format!("Originally {}", in_words(&fit.was));
    let mine = fit.yours.as_ref().map(in_words).unwrap_or_else(|| "Your current list".into());
    let proposed = if fit.verb.is_none() { in_words(&fit.now) } else { does(fit) };
    let pair = Either {
        id: &format!("change-set-{set}-{at}"),
        name: place,
        about: &base,
        icon: Icon::Label,
        faces: [
            Face { words: &mine, note: "Keep mine", picture: None },
            Face { words: &proposed, note: "Take the change", picture: None },
        ],
        chosen: Some(usize::from(fit.take)),
    };
    let keep = format!("{place}. {base}. Accept keeps your value.");
    let take = format!("{place}. {base}. Accept uses the assistant's change. Undo brings yours back.");
    let side = pair.show_with_tips(ui, w, [&keep, &take])?;
    let take = side == 1;
    (take != fit.take).then(|| Action::Review(ReviewAction::Take { set: set.to_owned(), row: at, take }))
}

fn place(fit: &Fit) -> String {
    if fit.path.is_empty() { fit.id.clone() } else { format!("{} · {}", fit.id, fit.path) }
}

fn cell(ui: &Ui, value: &str, tip: &str, dim: bool) {
    let shown = words::fit_middle(ui, value, ui.content_region_avail()[0].max(1.0));
    if dim { words::muted(ui, shown); } else { words::body(ui, shown); }
    tips::last(ui, &Tip::new(value, tip));
}

/// The set's edits, the clashes first. Whether Accept has anything to do.
pub(super) fn draw(ui: &Ui, app: &mut App, set: &str, actions: &mut Vec<Action>, w: f32) -> bool {
    let fits = match app.change_set_fits(set) {
        Ok(fits) => fits,
        Err(why) => {
            feedback::explain(ui, Level::Warning, "This set could not be compared with the open level.", w);
            tips::says(ui, why);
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
    // Every clash must remain reachable even for a large change set.
    let mut list = Vec::new();
    for (at, fit) in rows {
        match &fit.stands {
            Stands::Clash => {
                if let Some(action) = choice(ui, set, at, fit, &place(fit), w) {
                    actions.push(action);
                }
            }
            Stands::Moved(why) | Stands::Refused(why) => {
                let again = if matches!(fit.stands, Stands::Moved(_)) { " Ask for it to be made again." } else { "" };
                feedback::explain(ui, Level::Warning, &format!("{} is left out. {why}{again}", place(fit)), w);
            }
            _ => list.push(fit),
        }
    }
    if !list.is_empty() && let Some(table) = Table::data(ui, "##review-edits", 2, [w, 0.0]) {
        table.column("Field", None);
        table.column("On Accept", None);
        table.head(&[]);
        for fit in list.iter().take(LISTED) {
            table.row(t::size::row());
            table.cell(0);
            cell(ui, &place(fit), "The item and field in this level", true);
            table.cell(1);
            let result = match fit.stands {
                Stands::Same => "Already the same".to_owned(),
                Stands::Out => "Left out by you".to_owned(),
                _ => does(fit),
            };
            cell(ui, &result, "What accepting this set will do", !fit.goes());
        }
    }
    if list.len() > LISTED {
        paragraph(ui, &format!("and {} more", list.len() - LISTED), t::DIM, w);
    }
    fits.iter().any(Fit::goes)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    use crate::app::change_sets::{ChangeSet, Entry};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::ui::kit;
    use dear_imgui_rs::Condition;

    fn frame(h: &mut Headless, app: &mut App) {
        let entry = app.change_set("a1").unwrap().entries.remove(1);
        let fit = Fit {
            id: "Warthog".into(), path: "Mass".into(), verb: None,
            was: entry.was, now: entry.now, yours: Some(json!(2000)),
            stands: Stands::Clash, take: entry.take,
        };
        let mut action = None;
        h.draw(|ui| {
            kit::begin_frame(ui);
            ui.window("Review")
                .position([0.0; 2], Condition::Always)
                .size([600.0, 180.0], Condition::Always)
                .build(|| action = choice(ui, "a1", 1, &fit, &place(&fit), 540.0));
            kit::end_frame(ui);
        }).unwrap();
        if let Some(action) = action { app.dispatch(action); }
    }

    #[test]
    fn both_sides_change_the_original_entry_only() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = crate::app::graph::tests::Temp::new("review-sides");
        let mut app = App::new();
        app.set_data_root(tmp.path("data"));
        let entry = Entry {
            edit: json!({"id":"vehicles[0]"}), was: json!(1800), now: json!(2700),
            stood: Vec::new(), held: None, added: None, take: false, out: false,
        };
        app.keep_change_set(&ChangeSet {
            id: "a1".into(), title: "Heavier".into(), level: "example".into(),
            package: "mine".into(), entries: vec![entry; 2], left_out: 0,
        }).unwrap();
        let mut h = Headless::new([640.0, 240.0], 1.0).unwrap();
        frame(&mut h, &mut app);
        for (side, take) in [(1, true), (0, false)] {
            let (_, point) = h.scene.find(&format!("##change-set-a1-1-{side}")).unwrap();
            for down in [false, true, false, false] {
                h.mouse(point, down);
                frame(&mut h, &mut app);
            }
            let saved = app.change_set("a1").unwrap();
            assert!(!saved.entries[0].take);
            assert_eq!(saved.entries[1].take, take);
            assert!(h.scene.find("2000###change-set-a1-1-0").is_ok());
            assert!(h.scene.find("2700###change-set-a1-1-1").is_ok());
        }
    }
}
