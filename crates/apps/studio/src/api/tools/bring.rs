//! A set of edits made in a copy, over the owner's level
//! (docs/apps/studio/agent-api/studio-tools.md, "A copy of its own"):
//! recorded with what each was made over, compared field by field, and made
//! as one step of Undo when the owner says yes. An edit goes through the
//! code `change` itself uses, so a set can do nothing `change` cannot.

use std::collections::{HashMap, HashSet};

use agent_proto::RpcError;
use scenario_edit::BlockKind;
use serde_json::{Value, json};
use studio_proto::code;

use super::super::{Api, P, err, params, scenario};
use super::change::{self, Row};
use super::ids::{self, Id};
use super::read::{field, rows_of};
use super::Desk;
use crate::app::App;
use crate::app::change_sets::{ChangeSet, Entry, Fit, Stands, Stood};
use crate::app::string_drafts::DraftKey;
use crate::app::tag_api;

/// The elements of a cleared list that are looked at one by one.
const LOOKED_AT: u64 = 64;

/// What an edit stands on, taken before it is made.
pub(super) struct Before {
    stood: Vec<Stood>,
    held: Option<String>,
}

fn verb(edit: &Value) -> &str {
    edit["do"].as_str().unwrap_or("set")
}

/// Whether `edit` sets a value and leaves every list as it is.
fn sets(edit: &Value) -> bool {
    matches!(verb(edit), "set") || edit["position"].is_array() && verb(edit) == "move"
}

/// The lists a field of a tag is in: `a[2].b[1].c` is in `a` and `a[2].b`.
fn lists_of(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('[').map(|(at, _)| &path[..at])
}

/// What placement `index` is called, without its number.
fn called(desk: &Desk, kind: BlockKind, index: usize) -> Option<String> {
    let scenario = desk.app.session.scenario()?;
    let label = tag_api::placement_label(scenario, kind, index);
    Some(label.split_once(": ").map_or(label.as_str(), |(_, name)| name).to_owned())
}

/// A short mark of `value`, the same for the same value.
fn mark(value: &Value) -> String {
    let hash = value.to_string().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, b| (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}")
}

/// What the element of a tag's list says, field by field.
fn element(desk: &mut Desk, key: &str, path: &str) -> Result<Value, RpcError> {
    let rows = rows_of(desk, key, path, true)?;
    Ok(rows.iter().map(|row| json!([row["path"], row["value"], row["count"]])).collect())
}

/// What `edit` depends on now.
pub(super) fn before(desk: &mut Desk, edit: &Value) -> Result<Before, RpcError> {
    let verb = verb(edit).to_owned();
    let given = |key: &str| edit[key].as_u64().map(|n| n as usize);
    let mut held = None;
    let stood = match ids::parse(desk.app, edit["id"].as_str().unwrap_or_default())? {
        Id::Tag(tag) => {
            let key = ids::tag(desk.app, tag);
            let path = edit["path"].as_str().unwrap_or_default().trim().to_owned();
            let own = (verb != "set").then_some(path.as_str());
            let mut stood = Vec::new();
            for list in lists_of(&path).chain(own) {
                let count = field(desk, &key, list)?["count"].as_u64().unwrap_or(0) as usize;
                stood.push(Stood { list: list.to_owned(), count, name: None });
            }
            held = match (verb.as_str(), given("index")) {
                ("remove", Some(index)) => Some(mark(&element(desk, &key, &format!("{path}[{index}]"))?)),
                ("clear", _) => {
                    let all = stood.last().map_or(0, |own| own.count as u64).min(LOOKED_AT);
                    let all = (0..all).map(|i| element(desk, &key, &format!("{path}[{i}]"))).collect::<Result<Vec<_>, _>>()?;
                    Some(mark(&json!(all)))
                }
                _ => None,
            };
            stood
        }
        Id::Placed(kind, index) => {
            let on = index.or(given("like"));
            let all = scenario::open(desk.app)?.block(kind).len();
            let on = on.filter(|&on| on < all);
            if let (true, Some(index)) = (verb == "remove", on) {
                held = Some(mark(&scenario::get_json(scenario::open(desk.app)?, kind, index)["fields"]));
            }
            vec![Stood { list: params::block_name(kind), count: all, name: on.and_then(|on| called(desk, kind, on)) }]
        }
        Id::Squad(Some(index)) => {
            let count = desk.app.session.encounters().map_or(0, |e| e.now.squads.len());
            let name = change::squad_field(desk, index, "name")?.as_str().map(str::to_owned);
            vec![Stood { list: "squads".into(), count, name }]
        }
        _ => Vec::new(),
    };
    Ok(Before { stood, held })
}

/// `edit`, once made, as a set keeps it.
pub(super) fn entry(edit: &Value, before: Before, row: &Row) -> Entry {
    let mut edit = edit.clone();
    if let Some(given) = edit.as_object_mut() {
        // What was reckoned from the copy's number is the number itself.
        if given.remove("times").is_some() | given.remove("plus").is_some() {
            given.insert("value".into(), row.now.clone());
        }
        if !row.path.is_empty() && !given.contains_key("position") {
            given.insert("path".into(), json!(row.path));
        }
    }
    let added = row.was.is_null() && matches!(verb(&edit), "add" | "duplicate");
    if !added {
        edit["id"] = json!(row.id);
    }
    Entry { added: added.then(|| row.id.clone()), edit, was: row.was.clone(), now: row.now.clone(), stood: before.stood, held: before.held, take: false, out: false }
}

/// A text, once set, as a set keeps it.
pub(super) fn text_entry(row: &Row) -> Entry {
    let edit = json!({"id": row.id, "path": row.path, "value": row.now});
    Entry { edit, was: row.was.clone(), now: row.now.clone(), stood: Vec::new(), held: None, added: None, take: false, out: false }
}

/// `entries` with a field that was set more than once set once: from what it
/// was at first to what it is at last. Edits of a list between them keep
/// them apart, for the same path may be another thing then.
pub(super) fn folded(entries: impl IntoIterator<Item = Entry>) -> Vec<Entry> {
    let mut all: Vec<Entry> = Vec::new();
    for entry in entries {
        let field = |e: &Entry| (e.edit["id"].clone(), e.edit["path"].clone(), e.edit["position"].is_array());
        let since = all.iter().rposition(|e| !sets(&e.edit)).map_or(0, |at| at + 1);
        let earlier = sets(&entry.edit).then(|| all[since..].iter().position(|e| field(e) == field(&entry))).flatten();
        match earlier {
            Some(at) => {
                let first = &mut all[since + at];
                *first = Entry { was: first.was.take(), stood: std::mem::take(&mut first.stood), ..entry };
            }
            None => all.push(entry),
        }
    }
    all.retain(|e| !sets(&e.edit) || e.was != e.now);
    all
}

/// What the field `edit` sets says in this level.
fn says(desk: &mut Desk, edit: &Value) -> Result<Value, RpcError> {
    let path = edit["path"].as_str().unwrap_or_default().trim().to_owned();
    match ids::parse(desk.app, edit["id"].as_str().unwrap_or_default())? {
        Id::Tag(tag) => {
            let key = ids::tag(desk.app, tag);
            Ok(field(desk, &key, &path)?["value"].clone())
        }
        Id::Placed(kind, Some(index)) => {
            let now = scenario::get_json(scenario::open(desk.app)?, kind, index);
            Ok(if edit["position"].is_array() { now["position"].clone() } else { now["fields"][&path].clone() })
        }
        Id::Squad(Some(index)) => change::squad_field(desk, index, &path),
        _ => Err(err(code::INVALID_PARAMS, "id: a set holds tags, placements, squads and strings")),
    }
}

/// Why `entry` may mean another thing in this level than it did in the copy.
fn moved(entry: &Entry, here: &[Stood]) -> Option<String> {
    entry.stood.iter().zip(here).find_map(|(then, now)| {
        // A list of a tag has no names to tell its elements by. In the
        // level's own, one that is added goes at the end and moves nothing.
        let same = match (&then.name, verb(&entry.edit)) {
            (None, _) if entry.added.is_some() => true,
            (Some(_), "remove") | (None, _) => now.count == then.count,
            (Some(_), _) => now.count >= then.count,
        };
        if !same {
            return Some(format!("{} has {} now, and had {} when this was made", now.list, now.count, then.count));
        }
        (then.name.is_some() && then.name != now.name)
            .then(|| format!("that one of {} is {} now, and was {}", now.list, now.name.as_deref().unwrap_or("nothing"), then.name.as_deref().unwrap_or("nothing")))
    })
}

/// The walk of a set over a level: each edit in turn, over those before it.
struct Walk {
    /// What was added, by its id in the copy: its id here.
    here: HashMap<String, String>,
    /// Lists whose order is not the copy's, for an edit of them was left out.
    off: HashSet<String>,
    texts: Vec<(DraftKey, String)>,
}

impl Walk {
    /// `edit` with what the set itself added called what it is called here.
    fn settled(&self, edit: &Value) -> Value {
        let mut edit = edit.clone();
        let id = edit["id"].as_str().unwrap_or_default().to_owned();
        if let Some(here) = self.here.get(&id) {
            edit["id"] = json!(here);
        }
        if let (Some(like), None) = (edit["like"].as_u64(), edit["path"].as_str())
            && let Some(here) = self.here.get(&format!("{}[{like}]", id.split('[').next().unwrap_or_default()))
            && let Some(n) = here.split_once('[').and_then(|(_, n)| n.strip_suffix(']')?.parse::<u64>().ok())
        {
            edit["like"] = json!(n);
        }
        edit
    }

    fn step(&mut self, desk: &mut Desk, entry: &Entry, real: bool) -> Fit {
        let edit = self.settled(&entry.edit);
        let text = |key: &str| edit[key].as_str().unwrap_or_default().to_owned();
        let mut fit = Fit {
            id: text("id"),
            path: if edit["position"].is_array() { "position".into() } else { text("path") },
            verb: (!sets(&edit)).then(|| verb(&edit).to_owned()),
            was: entry.was.clone(),
            now: entry.now.clone(),
            yours: None,
            stands: Stands::Fits,
            take: entry.take,
        };
        if entry.out {
            fit.stands = Stands::Out;
        } else if fit.id.starts_with("string:") {
            self.text(desk, &edit, entry, &mut fit);
            return fit;
        } else {
            match self.made(desk, &edit, entry, &mut fit, real) {
                Ok(stands) => fit.stands = stands,
                Err(e) => fit.stands = Stands::Refused(e.message),
            }
        }
        if !fit.goes() && !sets(&edit) {
            // Every later edit of this list counts on this one.
            self.off.extend(entry.stood.last().map(|own| list_here(&fit.id, &own.list)));
        }
        fit
    }

    fn made(&mut self, desk: &mut Desk, edit: &Value, entry: &Entry, fit: &mut Fit, real: bool) -> Result<Stands, RpcError> {
        if let Some(own) = entry.stood.iter().find(|own| self.off.contains(&list_here(&fit.id, &own.list))) {
            return Ok(Stands::Moved(format!("an earlier edit of {} is left out", own.list)));
        }
        let now = before(desk, edit)?;
        if let Some(why) = moved(entry, &now.stood) {
            return Ok(Stands::Moved(why));
        }
        let mut stands = Stands::Fits;
        if sets(edit) {
            let yours = says(desk, edit)?;
            if yours == entry.now {
                return Ok(Stands::Same);
            }
            if yours != entry.was {
                fit.yours = Some(yours);
                stands = Stands::Clash;
            }
        } else if entry.held != now.held {
            fit.yours = Some(json!("changed since"));
            stands = Stands::Clash;
        }
        if stands == Stands::Clash && !entry.take {
            return Ok(stands);
        }
        let row = change::one(desk, &P(edit), real)?;
        if let Some(added) = &entry.added {
            self.here.insert(added.clone(), row.id.clone());
            fit.id = row.id;
        }
        Ok(stands)
    }

    fn text(&mut self, desk: &mut Desk, edit: &Value, entry: &Entry, fit: &mut Fit) {
        let (row, draft, text) = match change::text_of(desk, &P(edit)) {
            Ok(all) => all,
            Err(e) => {
                fit.stands = Stands::Refused(e.message);
                return;
            }
        };
        if row.was == entry.now {
            fit.stands = Stands::Same;
        } else if row.was != entry.was {
            fit.yours = Some(row.was);
            fit.stands = Stands::Clash;
        }
        if fit.goes() {
            self.texts.push((draft.key, text));
        }
    }
}

/// A list by a name no other has: those of a tag are the tag's.
fn list_here(id: &str, list: &str) -> String {
    if id.contains(':') { format!("{id} {list}") } else { list.to_owned() }
}

fn walk(desk: &mut Desk, set: &ChangeSet, real: bool) -> (Vec<Fit>, Vec<(DraftKey, String)>) {
    let mut walk = Walk { here: HashMap::new(), off: HashSet::new(), texts: Vec::new() };
    let fits = set.entries.iter().map(|entry| walk.step(desk, entry, real)).collect();
    (fits, walk.texts)
}

/// Whether `set` can be held against what is open.
fn ready(app: &App, set: &ChangeSet) -> Result<(), String> {
    if app.loaded_map() != Some(set.level.as_str()) {
        return Err(format!("it was made in {}: open that level first", set.level));
    }
    if app.browsing().is_some() {
        return Err("the Tags page shows another level's tags: go back to the open level's first".into());
    }
    Ok(())
}

/// How each edit of `set` stands against the open level. Nothing is changed.
pub(crate) fn compare(app: &mut App, set: &ChangeSet) -> Result<Vec<Fit>, String> {
    ready(app, set)?;
    let trial = app.try_edits();
    let mut api = Api::new();
    let (fits, _) = walk(&mut Desk { api: &mut api, app, owner: true, set: None }, set, false);
    app.take_back_edits(trial)?;
    Ok(fits)
}

/// Makes the edits of `set` that fit and the clashes the owner takes: those
/// of tags and placements one step of Undo, the texts one on the Strings
/// page. It is the owner's own doing: no assistant takes it back.
pub(crate) fn bring(app: &mut App, set: &ChangeSet) -> Result<Vec<Fit>, String> {
    if !compare(app, set)?.iter().any(Fit::goes) {
        return Err("none of its edits can be made as your level is now: take the change on one of them, or Discard it".into());
    }
    app.session.seal();
    let since = app.step_clock_now();
    let mut api = Api::new();
    let (fits, texts) = walk(&mut Desk { api: &mut api, app, owner: true, set: None }, set, true);
    app.keep_together(since, set.title.clone());
    if !texts.is_empty() {
        app.string_drafts.set_many(texts, set.title.clone());
    }
    Ok(fits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(path: &str, was: i32, now: i32) -> Entry {
        let edit = json!({"id": "weap:a", "path": path, "value": now});
        Entry { edit, was: json!(was), now: json!(now), stood: Vec::new(), held: None, added: None, take: false, out: false }
    }

    fn add(list: &str) -> Entry {
        Entry { edit: json!({"id": "weap:a", "path": list, "do": "add"}), ..set(list, 1, 2) }
    }

    #[test]
    fn a_field_set_twice_is_one_edit_unless_a_list_changed_between() {
        let all = folded([set("speed", 1, 2), set("mass", 5, 6), set("speed", 2, 3)]);
        assert_eq!(all.len(), 2);
        assert_eq!((&all[0].was, &all[0].now, &all[0].edit["value"]), (&json!(1), &json!(3), &json!(3)));
        // Put back to what it was, it is no edit.
        assert!(folded([set("speed", 1, 2), set("speed", 2, 1)]).is_empty());
        assert_eq!(folded([set("parts[0].value", 1, 2), add("parts"), set("parts[0].value", 2, 3)]).len(), 3);
    }

    #[test]
    fn a_field_depends_on_every_list_it_is_in() {
        assert_eq!(lists_of("a[2].b[1].c").collect::<Vec<_>>(), ["a", "a[2].b"]);
        assert_eq!(lists_of("speed").count(), 0);
    }

    #[test]
    fn another_thing_by_the_same_number_has_moved() {
        let stood = |count, name: Option<&str>| Stood { list: "vehicles".into(), count, name: name.map(str::to_owned) };
        let of = |verb: &str, count, name| Entry { edit: json!({"id": "vehicles[1]", "do": verb}), stood: vec![stood(count, name)], ..set("scale", 1, 2) };
        let why = |entry: &Entry, count, name| moved(entry, &[stood(count, name)]);
        let one = of("set", 3, Some("warthog"));
        assert_eq!(why(&one, 3, Some("warthog")), None);
        assert_eq!(why(&one, 4, Some("warthog")), None, "one that is added goes at the end");
        assert!(why(&one, 2, Some("warthog")).unwrap().contains("had 3"));
        assert!(why(&one, 3, Some("ghost")).unwrap().contains("is ghost now"));
        assert!(why(&of("remove", 3, Some("warthog")), 4, Some("warthog")).is_some(), "the last takes its place");
        assert!(why(&of("set", 3, None), 4, None).is_some(), "a tag's list has no names");
    }
}
