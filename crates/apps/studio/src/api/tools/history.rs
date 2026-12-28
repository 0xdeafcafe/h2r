//! `history`: the steps of Undo by name, what is not saved, what was, and
//! taking back what `change` made. A step of the owner's is never taken
//! back from here.

use serde_json::{Value, json};
use studio_proto::method as m;

use super::super::P;
use super::{Answer, Desk, RpcError, copy, cut_text, ids, more, page, paged};
use crate::app::App;
use crate::app::change_sets::Entry;
use crate::app::string_drafts::DraftFilter;

/// Which Undo a change went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    /// The level's timeline, by the number of its newest step.
    Map(u64),
    /// The drafts of the Strings page.
    Strings,
}

/// One change `change` made.
#[derive(Clone, Debug)]
struct Change {
    what: What,
    label: String,
    /// Its edits, in a copy: what is offered to the owner.
    entries: Vec<Entry>,
}

/// The changes `change` made, for `undo` and `redo` to take in turn.
#[derive(Debug, Default)]
pub(in crate::api) struct Made {
    done: Vec<Change>,
    undone: Vec<Change>,
}

impl Made {
    pub(super) fn add(&mut self, what: What, label: String, entries: Vec<Entry>) {
        self.done.push(Change { what, label, entries });
        // As every Undo here: something new ends what could be made again.
        self.undone.clear();
    }

    /// Forgets the changes the owner took back in the window.
    fn sync(&mut self, app: &App) {
        self.done.retain(|Change { what, label, .. }| match what {
            What::Map(step) => app.step_is_made(*step),
            What::Strings => app.string_drafts.steps(true).any(|name| name == label),
        });
    }

    /// Every edit that stands, in the order they were made.
    pub(super) fn entries(&mut self, app: &App) -> Vec<Entry> {
        self.sync(app);
        self.done.iter().flat_map(|change| change.entries.iter().cloned()).collect()
    }

    /// The newest step of each change of the level.
    pub(super) fn steps(&self) -> Vec<u64> {
        self.done.iter().filter_map(|change| match change.what {
            What::Map(step) => Some(step),
            What::Strings => None,
        }).collect()
    }
}

/// Whether `what` is what its Undo (`undo`), or Redo, takes next.
fn on_top(app: &App, what: What, label: &str, undo: bool) -> bool {
    match what {
        What::Map(step) => app.next_group(undo).is_some_and(|group| group.steps.contains(&step)),
        What::Strings => app.string_drafts.steps(undo).next().is_some_and(|name| name == label),
    }
}

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    match p.opt_str("do")?.unwrap_or("steps") {
        "undo" => step(desk, p, true),
        "redo" => step(desk, p, false),
        "unsaved" => unsaved(desk, p),
        "saved" => saved(desk, p),
        "offer" => copy::offer(desk, p),
        _ => steps(desk, p),
    }
}

fn steps(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let limit = p.opt_usize("limit")?.unwrap_or(20);
    let Desk { api, app, .. } = desk;
    api.made.sync(app);
    let names = |undo| app.edit_steps(undo, limit).iter().map(|name| cut_text(name, 80)).collect::<Vec<_>>();
    let mine: Vec<&str> = api.made.done.iter().rev().take(limit).map(|change| change.label.as_str()).collect();
    let data = json!({"undo": names(true), "redo": names(false), "made_with_change": mine});
    let says = format!("{} steps can be undone where the owner is, the newest first.", names(true).len());
    Ok(Answer::new(says, data).next("do undo takes back the newest of made_with_change."))
}

fn step(desk: &mut Desk, p: &P, undo: bool) -> Result<Answer, RpcError> {
    let asked = p.opt_usize("count")?.unwrap_or(1);
    let mut names = Vec::new();
    let mut why = None;
    for _ in 0..asked {
        desk.api.made.sync(desk.app);
        let made = &desk.api.made;
        let Some(Change { what, label, .. }) = (if undo { made.done.last() } else { made.undone.last() }).cloned() else {
            why = Some(if undo { "Nothing else made with change is left to undo." } else { "Nothing else is left to do again." });
            break;
        };
        if !on_top(desk.app, what, &label, undo) {
            why = Some("A newer step is on top, and it is the owner's: only they can take it back.");
            break;
        }
        match what {
            What::Map(_) => {
                desk.act(if undo { m::DOC_UNDO } else { m::DOC_REDO }, json!({"doc": "map"}))?;
            }
            What::Strings => {
                desk.app.agent_gate(m::STRINGS_SET, &json!({}))?;
                desk.app.string_drafts.step(undo);
            }
        }
        // One that is refused stays on top and says so in the log.
        if on_top(desk.app, what, &label, undo) {
            why = Some("Studio could not take that step: call {\"method\":\"session.log\"} says why.");
            break;
        }
        let made = &mut desk.api.made;
        let (from, to) = if undo { (&mut made.done, &mut made.undone) } else { (&mut made.undone, &mut made.done) };
        to.extend(from.pop());
        names.push(cut_text(&label, 80));
    }
    let word = if undo { "undone" } else { "done again" };
    let mut answer = Answer::new(format!("{} {word}.", names.len()), json!({word.replace(' ', "_"): names}));
    answer.failed = names.is_empty();
    if let Some(why) = why {
        answer = answer.next(why);
    }
    Ok(answer)
}

/// Each edited field against what is saved, and each text.
fn unsaved(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let (offset, limit) = page(p, 20)?;
    let mut rows = Vec::new();
    if desk.app.loaded_map().is_some() {
        let account = desk.ask(m::TAG_CHANGES, json!({"state": "unsaved", "saved": false}))?;
        rows.extend(account["changes"].as_array().into_iter().flatten().map(|row| {
            json!({"id": ids::named(desk.app, row["tag"].as_str().unwrap_or_default()), "path": row["path"], "what": row["words"], "was": row["saved"], "now": row["draft"]})
        }));
        if desk.app.session.is_dirty() {
            rows.extend(desk.app.session.steps(true, 0).map(|(_, name)| json!({"id": "level", "what": cut_text(name, 80)})));
        }
    }
    rows.extend(desk.app.string_drafts.matching(&DraftFilter::default()).into_iter().map(|(key, text)| {
        json!({"id": format!("string:{}", key.id), "path": key.language, "level": key.map, "now": cut_text(&text, 200)})
    }));
    let data = paged(rows, offset, limit);
    Ok(more(Answer::new(format!("{} unsaved.", data["total"]), data)).next("They stay in Studio until the owner, or doc.save, saves them."))
}

fn saved(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let (offset, limit) = page(p, 20)?;
    let package = desk.app.patch_package(None);
    let listed = desk.ask(m::CHANGE_LIST, json!({"package": package}))?;
    let rows: Vec<Value> = listed["changes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| json!({"change": c["id"], "name": c["name"], "at": c["at"], "by": c["by"], "rows": c["count"]}))
        .collect();
    let mut data = paged(rows, offset, limit);
    data["id"] = json!(format!("package:{package}"));
    Ok(more(Answer::new(format!("{} saved changes, the newest first.", data["total"]), data)).next("call change.read with one of them for its rows."))
}
