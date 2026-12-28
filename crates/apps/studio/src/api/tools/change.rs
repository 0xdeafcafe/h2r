//! `change`: one or many edits as one step of Undo, all of them or none
//! (docs/apps/studio/agent-api/studio-tools.md, "change"). They are tried
//! first and taken back; only when each of them holds are they made.

use agent_proto::RpcError;
use scenario_edit::BlockKind;
use scenario_edit::encounters::Target;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::strings::{Draftable, draftable};
use super::super::{P, encounters, err, params, scenario};
use super::history::What;
use super::ids::{self, Id};
use super::read::field;
use super::{Answer, Desk, bring, copy, cut_text, notes, refused};
use crate::app::change_sets::Entry;
use crate::app::tag_api;

/// Letters of a value in a row.
const SHOWN: usize = 400;

/// What one edit did, or would do.
pub(super) struct Row {
    pub(super) id: String,
    pub(super) path: String,
    pub(super) was: Value,
    pub(super) now: Value,
    /// Edits past setting a value, and values that were so already.
    does: Option<&'static str>,
}

impl Row {
    fn json(self) -> Value {
        let short = |v: Value| match v {
            Value::String(text) => json!(cut_text(&text, SHOWN)),
            v if v.to_string().len() > SHOWN => json!(cut_text(&v.to_string(), SHOWN)),
            v => v,
        };
        let mut row = json!({"id": self.id, "path": self.path, "was": short(self.was), "now": short(self.now)});
        if let Some(does) = self.does {
            row["does"] = json!(does);
        }
        row
    }
}

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let edits = p.get("edits").and_then(Value::as_array).cloned().unwrap_or_default();
    let dry = p.bool("dry_run")?;
    match edits.iter().filter(|e| notes::is_note(&e["id"])).count() {
        0 => {}
        n if n == edits.len() => return notes::change(desk, &edits, dry),
        _ => return Err(err(code::INVALID_PARAMS, "notes go in a change of their own: they are no part of the level. Make two changes")),
    }
    copy::may_change(desk)?;
    let label = label(p.opt_str("label")?, &edits);
    let texts = edits.iter().filter(|e| e["id"].as_str().is_some_and(|id| id.trim().starts_with("string:"))).count();
    if texts == edits.len() {
        return strings(desk, &edits, dry, label);
    }
    if texts > 0 {
        return Err(err(code::INVALID_PARAMS, "strings go in a change of their own: they have their own Undo. Make two changes"));
    }
    // Another level's tags on the Tags page have an Undo of their own too.
    let browsed = desk.app.browsing().is_some();
    if browsed && edits.iter().any(|e| !e["id"].as_str().is_some_and(|id| id.contains(':'))) {
        return Err(err(code::REFUSED, "the Tags page shows another level's tags: change those alone, or go back to the open level's"));
    }
    let subject = subject(desk, &edits);
    let trial = desk.app.try_edits();
    let (rows, _, first) = each(desk, &edits, false);
    desk.app.take_back_edits(trial).map_err(stuck)?;
    if dry || first.is_some() {
        return Ok(told(rows, first, dry, None, &subject, &label));
    }

    // As the owner's own last step ends when they let go.
    desk.app.session.seal();
    let mark = desk.app.shown_tags().undo_len();
    let since = desk.app.step_clock_now();
    let trial = desk.app.try_edits();
    let (rows, entries, first) = each(desk, &edits, true);
    if first.is_some() {
        // It held when it was tried and does not now: nothing half made.
        desk.app.take_back_edits(trial).map_err(stuck)?;
        return Ok(told(rows, first, dry, None, &subject, &label));
    }
    let step = if browsed {
        desk.app.shown_tags_mut().squash(mark, label.clone());
        None
    } else {
        desk.app.keep_together(since, label.clone())
    };
    if let Some(step) = step {
        desk.api.made.add(What::Map(step), label.clone(), entries);
    }
    Ok(told(rows, None, dry, step, &subject, &label))
}

fn stuck(why: String) -> RpcError {
    err(code::FAILED, format!("the edits could not be taken back: {why}. Tell the owner to look at the last steps of Undo"))
}

/// What Undo calls it: the caller's words, else what is changed.
fn label(asked: Option<&str>, edits: &[Value]) -> String {
    let asked = asked.map(|l| l.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>());
    match asked.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) => label.chars().take(80).collect(),
        None => match edits {
            [one] if one["do"] == "own" => "a tag of its own".into(),
            [one] if one["do"] == "shared" => "back to the shared tag".into(),
            [one] => format!("change {}", one["path"].as_str().unwrap_or("one thing").chars().take(60).collect::<String>()),
            many => format!("{} changes", many.len()),
        },
    }
}

/// What the change is about, for whoever shows it: the tag when it is one
/// tag's, else the level.
fn subject(desk: &mut Desk, edits: &[Value]) -> String {
    let mut all = edits.iter().map(|e| match e["id"].as_str().map(|id| ids::parse(desk.app, id)) {
        Some(Ok(Id::Tag(tag))) => Some(tag),
        _ => None,
    });
    let first = all.next().flatten();
    let one = first.filter(|_| all.all(|tag| tag == first));
    match one {
        Some(tag) => ids::tag(desk.app, tag),
        None => desk.app.loaded_map().map(|map| format!("map:{map}")).unwrap_or_default(),
    }
}

/// Makes each edit in turn and answers its row; in a copy also what a set
/// keeps of it; the first refusal of them. Those after a refused one are
/// still tried, so that one answer names every row to mend.
fn each(desk: &mut Desk, edits: &[Value], real: bool) -> (Vec<Value>, Vec<Entry>, Option<RpcError>) {
    let kept = real && desk.api.copy.is_some();
    let (mut rows, mut entries, mut first) = (Vec::new(), Vec::new(), None);
    for edit in edits {
        // What it stands on is only there before it is made.
        let before = kept.then(|| bring::before(desk, edit)).transpose();
        match before.and_then(|before| Ok((before, one(desk, &P(edit), real)?))) {
            Ok((before, row)) => {
                entries.extend(before.map(|before| bring::entry(edit, before, &row)));
                rows.push(row.json());
            }
            Err(e) => {
                rows.push(json!({"id": edit["id"], "path": edit["path"], "refused": e.message}));
                first.get_or_insert(e);
            }
        }
    }
    (rows, entries, first)
}

fn told(rows: Vec<Value>, first: Option<RpcError>, dry: bool, step: Option<u64>, subject: &str, label: &str) -> Answer {
    let wrong = rows.iter().filter(|row| !row["refused"].is_null()).count();
    let all = rows.len();
    let same = rows.iter().filter(|row| row["does"] == SAME).count();
    let data = json!({"dry_run": dry, "step": step, "label": label, "subject": subject, "rows": rows});
    let says = match (first.is_some(), dry) {
        (true, _) => format!("{wrong} of {all} edits are refused, so nothing was changed."),
        (false, true) => format!("Nothing was changed. All {all} edits would be made."),
        (false, false) => format!("{} edits made, as one step of Undo.", all - same),
    };
    let mut answer = Answer::new(says, data);
    if let Some(e) = first {
        answer.failed = !dry;
        answer.refused = Some(refused(&e));
        return answer.next("Each refused row says why. Mend those and send all of them again.");
    }
    if dry {
        return answer.next("The same without dry_run makes them.");
    }
    if same > 0 {
        answer.next.push(format!("{same} said that already."));
    }
    answer.next("They are not saved yet: saving is a step of its own. check and picture show whether it is right; history with do undo takes it back.")
}

/// `does` of an edit that changed nothing.
const SAME: &str = "nothing: it says that already";

pub(super) fn one(desk: &mut Desk, edit: &P, real: bool) -> Result<Row, RpcError> {
    let id = ids::parse(desk.app, edit.str("id")?)?;
    let verb = edit.opt_str("do")?.unwrap_or("set");
    match id {
        Id::Tag(tag) => {
            let key = ids::tag(desk.app, tag);
            of_tag(desk, edit, key, verb, real)
        }
        Id::Placed(kind, index) => placed(desk, edit, kind, index, verb, real),
        Id::Squad(Some(index)) if verb == "set" => squad(desk, edit, index, real),
        Id::Squad(_) => Err(err(code::INVALID_PARAMS, "do: a squad is only set here. help finds encounters.edit, which adds and removes")),
        _ => Err(err(code::INVALID_PARAMS, "id: change takes a tag, a placement, a squad or a string. For anything else help finds the method that changes it")),
    }
}

/// The value an edit asks for, from the one there is.
fn wanted(edit: &P, was: &Value) -> Result<Value, RpcError> {
    let number = |key: &str| edit.get(key).and_then(Value::as_f64);
    let (times, plus) = (number("times"), number("plus"));
    if times.is_none() && plus.is_none() {
        return edit.0.get("value").cloned().ok_or_else(|| err(code::INVALID_PARAMS, "give value, or times or plus for a number"));
    }
    if edit.0.get("value").is_some() {
        return Err(err(code::INVALID_PARAMS, "value and times or plus: give one of them"));
    }
    reckoned(was, times.unwrap_or(1.0), plus.unwrap_or(0.0))
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("times and plus take a number; the field says {}", cut_text(&was.to_string(), 80))))
}

/// `was` times and plus, a whole number staying whole; each of a list of
/// numbers.
fn reckoned(was: &Value, times: f64, plus: f64) -> Option<Value> {
    match was {
        Value::Array(all) if !all.is_empty() => all.iter().map(|v| reckoned(v, times, plus)).collect::<Option<Vec<_>>>().map(Value::Array),
        Value::Number(n) => {
            let now = n.as_f64()? * times + plus;
            if !n.is_f64() {
                return Some(json!(now.round() as i64));
            }
            // The seven figures a field of the game holds: a 0.1 read from
            // one is not 0.10000000149 when it is written back.
            Some(json!(format!("{now:.6e}").parse::<f64>().unwrap_or(now)))
        }
        _ => None,
    }
}

fn path_of<'a>(edit: &'a P) -> Result<&'a str, RpcError> {
    edit.opt_str("path")?.map(str::trim).filter(|p| !p.is_empty()).ok_or_else(|| err(code::INVALID_PARAMS, "path is required: the field, as read names it"))
}

fn of_tag(desk: &mut Desk, edit: &P, key: String, verb: &str, real: bool) -> Result<Row, RpcError> {
    match verb {
        "own" => return own(desk, edit, key, real),
        "shared" => {
            let done = desk.api.gated(desk.app, m::TAG_OWN_SHARE, json!({"tag": key}), real)?;
            return Ok(Row { id: key, path: String::new(), was: done["tag"].clone(), now: done["to"].clone(), does: Some("what had the level's own tag has the shared one") });
        }
        _ => {}
    }
    let path = path_of(edit)?;
    let before = field(desk, &key, path)?;
    if verb == "set" {
        if before["count"].is_number() {
            return Err(err(code::INVALID_PARAMS, format!("{path} is a list: set a field of one of it, {path}[0].name, or do add, remove, duplicate, move or clear")));
        }
        let value = wanted(edit, &before["value"])?;
        let mut params = json!({"tag": key, "path": path, "value": value});
        for name in ["shared", "force"] {
            if let Some(given) = edit.get(name) {
                params[name] = given.clone();
            }
        }
        // Where the value goes is asked once it is made: trying it leaves
        // nothing behind.
        if let Some(reach) = edit.get("for").filter(|_| real) {
            params["for"] = reach.clone();
        }
        let done = desk.make(m::TAG_SET, params, real)?;
        let path = done["path"].as_str().unwrap_or(path).to_owned();
        let does = (done["value"] == before["value"]).then_some(SAME);
        return Ok(Row { id: key, path, was: before["value"].clone(), now: done["value"].clone(), does });
    }
    if !before["count"].is_number() {
        return Err(err(code::INVALID_PARAMS, format!("{path} is one value and not a list: do set changes it")));
    }
    let index = || edit.usize("index");
    let base = json!({"tag": key, "path": path});
    let with = |more: &[(&str, usize)]| {
        let mut params = base.clone();
        for (name, n) in more {
            params[*name] = json!(n);
        }
        params
    };
    let (method, params, does) = match verb {
        "add" => match edit.opt_usize("like")? {
            Some(like) => (m::TAG_BLOCK_ADD, with(&[("like", like)]), "adds a copy at the end"),
            None => (m::TAG_BLOCK_ADD, with(&[]), "adds an empty one at the end"),
        },
        "insert" => (m::TAG_BLOCK_INSERT, with(&[("index", index()?)]), "puts an empty one there"),
        "remove" => (m::TAG_BLOCK_REMOVE, with(&[("index", index()?)]), "removes one"),
        "duplicate" => (m::TAG_BLOCK_DUPLICATE, with(&[("index", index()?)]), "adds a copy"),
        "move" => (m::TAG_BLOCK_MOVE, with(&[("from", index()?), ("to", edit.usize("to")?)]), "moves one"),
        "clear" => (m::TAG_BLOCK_CLEAR, with(&[]), "removes all"),
        other => return Err(err(code::INVALID_PARAMS, format!("do {other:?} is not for a tag"))),
    };
    let done = desk.make(method, params, real)?;
    Ok(Row { id: key, path: path.to_owned(), was: before["count"].clone(), now: done["count"].clone(), does: Some(does) })
}

/// A tag of its own for the uses `here` names. `now` is the tag to edit.
fn own(desk: &mut Desk, edit: &P, key: String, real: bool) -> Result<Row, RpcError> {
    let mut params = json!({"tag": key});
    if let Some(here) = edit.get("here").and_then(Value::as_array) {
        let read = desk.ask(m::TAG_OWN_READ, json!({"tag": key}))?;
        let uses = read["uses"].as_array().cloned().unwrap_or_default();
        let mut meant = Vec::new();
        for id in here {
            let id = id.as_str().unwrap_or_default();
            let found: Vec<Value> = match ids::parse(desk.app, id)? {
                Id::Placed(kind, Some(index)) => vec![json!({"block": params::block_name(kind), "index": index})],
                Id::Tag(tag) => {
                    let structure = json!(ids::tag(desk.app, tag));
                    uses.iter().filter(|u| u["structure"] == structure).cloned().collect()
                }
                _ => Vec::new(),
            };
            if found.is_empty() {
                return Err(err(code::INVALID_PARAMS, format!("here: {id:?} has no {key}. Give placements as vehicles[3], or a structure (sbsp) with faces of it")));
            }
            meant.extend(found);
        }
        params["here"] = json!(meant);
    }
    let alone = |done: &Value| if done["alone"] == true { ONLY } else { "a copy for what here names: edit it by this id" };
    let mut dry = params.clone();
    dry["dry_run"] = json!(true);
    let would = desk.api.gated(desk.app, m::TAG_OWN_MAKE, dry, false)?;
    // With nothing to copy it is a choice of where the next edits go, and a
    // trial leaves that as it is.
    let done = if real || would["alone"] != true { desk.api.gated(desk.app, m::TAG_OWN_MAKE, params, real)? } else { would };
    Ok(Row { id: done["tag"].as_str().unwrap_or(&key).to_owned(), path: String::new(), was: json!(key), now: done["tag"].clone(), does: Some(alone(&done)) })
}

/// `does` of an `own` with nothing to copy.
const ONLY: &str = "nothing else on the level uses it: its edits are for this level alone";

fn placed(desk: &mut Desk, edit: &P, kind: BlockKind, index: Option<usize>, verb: &str, real: bool) -> Result<Row, RpcError> {
    let block = params::block_name(kind);
    let at = |desk: &Desk, index: usize| {
        let s = desk.app.session.scenario();
        json!(s.map(|s| tag_api::placement_label(s, kind, index)))
    };
    let one = || index.ok_or_else(|| err(code::INVALID_PARAMS, format!("id: {block} is all of them; {block}[0] is one")));
    match verb {
        "add" | "duplicate" => {
            let mut params = json!({"block": block});
            let like = match verb {
                "duplicate" => Some(one()?),
                _ => edit.opt_usize("like")?.or(index),
            };
            if let Some(like) = like {
                params["like"] = json!(like);
            }
            if let Some(position) = edit.get("position") {
                params["position"] = position.clone();
            }
            // A copy with no place of its own stands where the first does.
            let method = if like.is_some() && !edit.has("position") { m::SCENARIO_DUPLICATE } else { m::SCENARIO_ADD };
            if method == m::SCENARIO_DUPLICATE {
                params = json!({"block": block, "index": like});
            }
            let done = desk.make(method, params, real)?;
            let new = done["index"].as_u64().unwrap_or(0) as usize;
            Ok(Row { id: ids::placed(kind, new), path: String::new(), was: Value::Null, now: at(desk, new), does: Some("adds it") })
        }
        "remove" => {
            let index = one()?;
            let was = at(desk, index);
            desk.make(m::SCENARIO_DELETE, json!({"block": block, "index": index}), real)?;
            // The last of the block takes the place of one that goes.
            Ok(Row { id: ids::placed(kind, index), path: String::new(), was, now: Value::Null, does: Some("removes it; the last one takes its number") })
        }
        "set" | "move" => {
            let index = one()?;
            let before = scenario::get_json(scenario::open(desk.app)?, kind, index);
            let id = ids::placed(kind, index);
            if let Some(position) = edit.get("position") {
                if edit.has("value") || edit.has("path") {
                    return Err(err(code::INVALID_PARAMS, "position moves a placement: leave out path and value, or set the field in an edit of its own"));
                }
                let done = desk.make(m::SCENARIO_MOVE, json!({"block": block, "index": index, "position": position}), real)?;
                return Ok(Row { id, path: "position".into(), was: before["position"].clone(), now: done["position"].clone(), does: None });
            }
            let path = path_of(edit)?;
            let was = before["fields"].get(path).cloned().ok_or_else(|| {
                let names: Vec<&str> = before["fields"].as_object().into_iter().flat_map(|f| f.keys()).map(String::as_str).collect();
                err(code::INVALID_PARAMS, format!("{id} has no field {path:?}: it has {}", names.join(", ")))
            })?;
            let value = wanted(edit, &was)?;
            let done = desk.make(m::SCENARIO_SET, json!({"block": block, "index": index, "field": path, "value": value}), real)?;
            let does = (done["value"] == was).then_some(SAME);
            Ok(Row { id, path: path.to_owned(), was, now: done["value"].clone(), does })
        }
        other => Err(err(code::INVALID_PARAMS, format!("do {other:?} is for a list of a tag: a placement is set, added, duplicated or removed"))),
    }
}

/// What squad `index`'s field `path` says.
pub(super) fn squad_field(desk: &Desk, index: usize, path: &str) -> Result<Value, RpcError> {
    let state = desk.app.session.encounters().ok_or_else(|| err(code::NO_DOCUMENT, "no level is open"))?;
    let fields = encounters::fields_json(state, Target::Squad(index));
    let all = fields.as_array().map(Vec::as_slice).unwrap_or_default();
    all.iter().find(|f| f["name"] == path).map(|f| f["value"].clone()).ok_or_else(|| {
        let names: Vec<&str> = all.iter().filter_map(|f| f["name"].as_str()).collect();
        err(code::INVALID_PARAMS, format!("a squad has no field {path:?}: it has {}", names.join(", ")))
    })
}

fn squad(desk: &mut Desk, edit: &P, index: usize, real: bool) -> Result<Row, RpcError> {
    let path = path_of(edit)?;
    let was = squad_field(desk, index, path)?;
    let value = wanted(edit, &was)?;
    let params = json!({"op": "set", "target": {"kind": "squad", "index": index}, "fields": {path: value}});
    desk.make(m::ENCOUNTERS_EDIT, params, real)?;
    let now = squad_field(desk, index, path)?;
    let does = (now == was).then_some(SAME);
    Ok(Row { id: format!("squad[{index}]"), path: path.to_owned(), was, now, does })
}

/// Texts of strings: each a draft, all of them one step of the Strings
/// page's Undo.
fn strings(desk: &mut Desk, edits: &[Value], dry: bool, label: String) -> Result<Answer, RpcError> {
    let (mut rows, mut texts, mut entries, mut first) = (Vec::new(), Vec::new(), Vec::new(), None);
    for edit in edits {
        match text_of(desk, &P(edit)) {
            Ok((row, Draftable { key, .. }, text)) => {
                entries.push(bring::text_entry(&row));
                rows.push(row.json());
                texts.push((key, text));
            }
            Err(e) => {
                rows.push(json!({"id": edit["id"], "path": edit["path"], "refused": e.message}));
                first.get_or_insert(e);
            }
        }
    }
    let subject = desk.app.loaded_map().map(|map| format!("map:{map}")).unwrap_or_default();
    if !dry && first.is_none() {
        // An open Agent request is about something else than the strings.
        desk.app.agent_gate(m::STRINGS_SET, &edits[0])?;
        if desk.app.string_drafts.set_many(texts, label.clone()) > 0 {
            desk.api.made.add(What::Strings, label.clone(), entries);
        }
    }
    Ok(told(rows, first, dry, None, &subject, &label))
}

pub(super) fn text_of(desk: &mut Desk, edit: &P) -> Result<(Row, Draftable, String), RpcError> {
    if !matches!(edit.opt_str("do")?, None | Some("set")) {
        return Err(err(code::INVALID_PARAMS, "do: a string's text is only set"));
    }
    let id = match ids::parse(desk.app, edit.str("id")?)? {
        Id::Text(id) => id,
        _ => return Err(err(code::INVALID_PARAMS, "id: string:0x08000001, as find in strings answers it")),
    };
    let language = edit.opt_str("path")?.ok_or_else(|| err(code::INVALID_PARAMS, "path is the language: en ja de fr es it ko zh or pt"))?;
    let text = edit.str("value")?.to_owned();
    let draft = draftable(desk.app, &id, language, &text)?;
    let does = (draft.was.as_deref() == Some(text.as_str())).then_some(SAME);
    let row = Row { id: format!("string:{}", draft.key.id), path: draft.key.language.clone(), was: json!(draft.was), now: json!(text), does };
    Ok((row, draft, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_reckoned_from_what_it_is() {
        assert_eq!(reckoned(&json!(2.5), 1.2, 0.0), Some(json!(3.0)));
        assert_eq!(reckoned(&json!(3), 1.5, 0.0), Some(json!(5)));
        assert_eq!(reckoned(&json!(0.1f32), 1.0, 0.0), Some(json!(0.1)));
        assert_eq!(reckoned(&json!(4e-9), 2.0, 0.0), Some(json!(8e-9)));
        assert_eq!(reckoned(&json!([1.0, 0.5]), 2.0, 0.25), Some(json!([2.25, 1.25])));
        assert_eq!(reckoned(&json!("fast"), 2.0, 0.0), None);
        assert_eq!(reckoned(&json!([]), 2.0, 0.0), None);
    }

    #[test]
    fn a_change_is_named_by_its_maker_or_by_what_it_changes() {
        let edits = [json!({"id": "a", "path": "mass"})];
        assert_eq!(label(Some(" make it\nheavier "), &edits), "make it heavier");
        assert_eq!(label(Some("  "), &edits), "change mass");
        assert_eq!(label(None, &[json!({}), json!({})]), "2 changes");
        assert_eq!(label(Some(&"x".repeat(200)), &edits).len(), 80);
    }
}
