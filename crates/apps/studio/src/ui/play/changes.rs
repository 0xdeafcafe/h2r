//! What the running game has said of the changes, for the Changes pane at
//! the foot (`ui::shell::changes`), and the words for one of its rows.

use serde_json::Value;

use crate::app::play_changes::Listed;
use crate::app::tag_api;
use crate::app::tag_changes::Record;
use crate::app::{Action, App, Doc, NavAction, ToolKind};
use crate::play::tag_sync::Effect;
use crate::play::{LinkState, LinkView, Play};
use crate::ui::shell::changes::{Fact, Facts, InGame};

/// What a change the game has not spoken of says.
const SILENT: &str = "The game hasn't said it has this";

/// A game runs that the changes can be in: this computer's, once it is
/// played and not only held for its picture, or a device's.
pub(in crate::ui) fn runs(play: &Play, app: &App) -> bool {
    app.devices.target_live().is_some() || !app.pairing.held && play.displayed_link(app).paired
}

/// Every change the running game has spoken of, and those of `records`,
/// the open level's unsaved tag changes, that it has not. Each says which
/// of what was changed `during` play it is of.
pub(in crate::ui) fn facts(app: &App, play: &Play, records: &[Record], during: &Listed) -> Facts {
    let view = play.displayed_link(app);
    facts_of(app, &view, play.game_load().is_some(), records, during)
}

/// Where each change made `during` play stands in the game, as a word for a
/// program and why; nothing with no game.
pub(crate) fn states(app: &App, during: &Listed) -> Vec<Option<(&'static str, String)>> {
    let told = app.pairing.link.as_deref().filter(|_| app.plays_now()).map(|view| facts_of(app, view, false, &[], during));
    during.rows.iter().map(|row| {
        let state = told.as_ref()?.of_played(row.id);
        Some((state.id(), state.why().to_owned()))
    }).collect()
}

fn facts_of(app: &App, view: &LinkView, loading: bool, records: &[Record], during: &Listed) -> Facts {
    let of = |change: &Value| -> (Vec<u64>, bool) {
        let of: Vec<u64> = during.rows.iter().filter(|row| row.reached.holds(app, change)).map(|row| row.id).collect();
        let beside = !of.is_empty() && during.beside.holds(app, change);
        (of, beside)
    };
    let away = away(app, view, loading);
    let blocked = match &view.state {
        LinkState::Viewing { .. } => Some("Sending edits to the game is off".to_owned()),
        LinkState::Editing { .. } => None,
        _ => view.why.as_deref().map(crate::plain::from_game),
    };
    let level = app.session.is_level_dirty();
    let mut told = Vec::new();
    let mut rows: Vec<Fact> = Vec::new();
    let mut placed = false;
    for (index, change) in app.pairing.pending.iter().enumerate() {
        let target = view.issues.get(index).map(|issue| &issue.target);
        let doc = change["doc"].as_str().unwrap_or("level");
        let path = change["path"].as_str().unwrap_or_default();
        let record = record_of(app, records, change);
        told.extend(record);
        let own = record.is_none() && level && matches!(doc, "scenario" | "object" | "geometry" | "level");
        placed |= own;
        let (of, beside) = of(change);
        rows.push(Fact {
            id: format!("play-change-{doc}-{}-{path}", change["tag"]),
            name: pending_name(app, change, target),
            state: pending_state(change, away.as_deref(), blocked.as_deref()),
            unsaved: own || record.is_some(),
            go: target.cloned(),
            stops: STOPS,
            of,
            beside,
        });
    }
    let waiting = told.clone();
    let journal = if away.is_none() { app.pairing.journal.as_slice() } else { &[] };
    for change in journal {
        let waits = |p: &&Value| p["tag"] == change["tag"] && p["path"] == change["path"] && !p["path"].is_null();
        // One that waits again is that row: what the game has is the older.
        if app.pairing.pending.iter().any(|p| waits(&p)) {
            continue;
        }
        let record = record_of(app, records, change);
        if record.is_some_and(|n| waiting.contains(&n)) {
            continue;
        }
        told.extend(record);
        let own = record.is_none() && level && in_level(app, change);
        placed |= own;
        let (of, beside) = of(change);
        rows.push(Fact {
            id: format!("play-journal-{}-{}", change["id"], change["addr"]),
            name: journal_name(app, change),
            state: if change["live"] == true { InGame::Live } else { InGame::NotSent(SILENT.into()) },
            unsaved: own || record.is_some(),
            go: tag_api::lookup(&app.tags, &change["tag"]).ok().map(|tag| serde_json::json!({"tag": tag.0, "path": change["path"]})),
            stops: if view.own.is_some() { STOPS } else { "You choose when you unpair" },
            of,
            beside,
        });
    }
    for (_, record) in records.iter().enumerate().filter(|(n, _)| !told.contains(n)) {
        let (tag, path) = (record.addr.tag, record.addr.path.as_str());
        let (of, beside) = of(&serde_json::json!({"tag": tag.0, "at": record.addr.at}));
        rows.push(Fact {
            id: format!("play-untold-{}-{path}", tag.0),
            name: format!("{} \u{b7} {}", app.doc_title(Doc::Tag(tag)), record.addr.path.words()),
            state: InGame::NotSent(away.clone().or_else(|| blocked.clone()).unwrap_or_else(|| SILENT.to_owned())),
            unsaved: true,
            go: Some(serde_json::json!({"tag": tag.0, "path": path})),
            stops: STOPS,
            of,
            beside,
        });
    }
    let any = rows.iter().any(|row| row.unsaved);
    // Every unsaved step has a row of its own among those.
    let all_told = !during.rows.is_empty() && !during.others;
    let beside = app.paths_unsaved() || app.mouths_unsaved(None) || app.own_shapes_unsaved();
    let needed = app.pairing.pending.iter().any(needs_reload) || app.changes_waiting().next().is_some();
    Facts {
        rows,
        untold: beside || !all_told && (level && !placed || !any),
        silent: away.or(blocked).unwrap_or_else(|| SILENT.to_owned()),
        reload: (needed && view.paired).then(|| reload_refusal(view, needed, loading)),
    }
}

/// What becomes of a change that is not in the level as the game stops.
const STOPS: &str = "Goes with the game";

/// The unsaved tag change that `change` is of: by where it is in the game,
/// else by its tag and path.
fn record_of(app: &App, records: &[Record], change: &Value) -> Option<usize> {
    if let Some(at) = change["at"].as_u64() {
        let holds = |r: &Record| (u64::from(r.addr.at)..u64::from(r.addr.at) + u64::from(r.addr.len.max(1))).contains(&at);
        if let Some(n) = records.iter().position(holds) {
            return Some(n);
        }
    }
    let tag = tag_api::lookup(&app.tags, &change["tag"]).ok()?;
    let path = change["path"].as_str()?;
    records.iter().position(|r| r.addr.tag == tag && of_one(r.addr.path.as_str(), path))
}

/// What the game holds is in the open level's own tag, where everything
/// placed is.
fn in_level(app: &App, change: &Value) -> bool {
    let Some(level) = app.session.scenario().map(|level| level.tag) else { return false };
    if tag_api::lookup(&app.tags, &change["tag"]).is_ok_and(|tag| tag == level) {
        return true;
    }
    let Some(at) = change["at"].as_u64() else { return false };
    app.tags.tag(level).is_some_and(|t| (u64::from(t.address)..u64::from(t.address) + u64::from(t.size)).contains(&at))
}

/// Two field paths name one change: the same field, or a list and what is
/// in it.
fn of_one(a: &str, b: &str) -> bool {
    let within = |whole: &str, part: &str| part.strip_prefix(whole).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']));
    !a.is_empty() && !b.is_empty() && (within(a, b) || within(b, a))
}

/// Why nothing the game holds can be told now.
fn away(app: &App, view: &LinkView, loading: bool) -> Option<String> {
    if !view.paired {
        let device = app.devices.target_name().unwrap_or("The device");
        return Some(format!("{device} has the level as it was sent. Play it again to send this"));
    }
    if loading {
        return Some("The game is loading the level".to_owned());
    }
    match &view.state {
        LinkState::OtherMap { .. } => Some("The game is on another level".to_owned()),
        _ => None,
    }
}

fn pending_state(change: &Value, away: Option<&str>, blocked: Option<&str>) -> InGame {
    if let Some(away) = away {
        return InGame::NotSent(away.to_owned());
    }
    let why = |plain: &str| change["why"].as_str().filter(|why| !why.is_empty()).map_or_else(|| plain.to_owned(), crate::plain::from_game);
    if change["unknown"] == true {
        return InGame::NotSent(SILENT.to_owned());
    }
    if change["conflict"] == true {
        return InGame::Refused(why("The game changed this too"));
    }
    if change["refused"] == true {
        return InGame::Refused(why("The game gave no reason"));
    }
    if needs_reload(change) {
        return InGame::NextLoad(why("The game reads this as the level loads"));
    }
    InGame::NotSent(blocked.unwrap_or("Waiting for the game to take it").to_owned())
}

fn needs_reload(row: &Value) -> bool {
    Effect::is_reload(row) || row["needs_reload"] == true
}

fn reload_refusal(view: &LinkView, needed: bool, loading: bool) -> Option<String> {
    if !view.paired {
        return Some("Pair with a game on this level first".into());
    }
    if loading || view.playtest_busy {
        return Some("Wait for the game to finish its current action".into());
    }
    if !needed {
        return Some("No reported edit needs a reload".into());
    }
    match &view.state {
        LinkState::Viewing { .. } => return Some("Turn on Send edits to game first".into()),
        LinkState::Editing { .. } => {}
        _ => {
            return Some(view.why.as_deref().map_or_else(
                || "The game is not ready to take edits for this level".into(),
                crate::plain::from_game,
            ));
        }
    }

    view.reload_off.as_deref().map(crate::plain::from_game)
}

pub(super) fn waiting_label(change: &Value, current_game: bool) -> &'static str {
    if !current_game {
        "Game status unavailable"
    } else if change["unknown"] == true {
        "Not confirmed"
    } else if change["conflict"] == true {
        "Conflict in game"
    } else if change["refused"] == true {
        "Refused by game"
    } else if needs_reload(change) {
        "Needs reload"
    } else {
        "Awaiting confirmation"
    }
}

pub(super) fn journal_label(change: &Value) -> &'static str {
    if change["live"] == true {
        "Confirmed by game"
    } else {
        "Not confirmed"
    }
}

pub(super) fn journal_name(app: &App, change: &Value) -> String {
    let name = change["name"].as_str().and_then(tag_api::path_leaf).unwrap_or("Game field edit");
    if let Ok(tag) = tag_api::lookup(&app.tags, &change["tag"])
        && let Some(path) = change["path"].as_str()
        && let Ok((_, _, field)) = tag_api::resolve(&app.tags, tag, path)
    {
        return format!("{name} · {}", field.name);
    }
    name.to_owned()
}

fn pending_name(app: &App, change: &Value, target: Option<&Value>) -> String {
    if let Some(label) = change["label"].as_str() {
        let label = label.trim();
        if let Some((tag, field)) = label.split_once(" · ") {
            let tag = tag_api::path_leaf(tag).unwrap_or("Tag");
            return format!("{tag} · {field}");
        }
        return crate::plain::shown(label).into_owned();
    }
    if let Some((kind, index)) = target.and_then(|target| crate::api::P(target).entry(app).ok())
        && let Some(scenario) = app.session.scenario()
    {
        return tag_api::placement_label(scenario, kind, index);
    }
    let block = change["block"].as_str().or_else(|| change["path"].as_str());
    if let Some(block) = block
        && let Some(def) = scenario_edit::layout::BLOCKS.iter().find(|def| format!("{:?}", def.kind) == block)
    {
        return def.label.to_owned();
    }
    match change["doc"].as_str() {
        Some("scenario" | "object") => "Placement edit",
        Some("geometry") => "Geometry edit",
        Some("tags") => "Tag edit",
        _ => "Level edit",
    }
    .into()
}

pub(in crate::ui) fn go_to(app: &mut App, target: &Value) {
    if target["panel"] == "pending" {
        app.pairing.open_pending = true;
    } else if let Ok(entry) = crate::api::P(target).entry(app) {
        app.dispatch(Action::Select(Some(entry)));
        app.dispatch(Action::SetTool(ToolKind::Scenario));
    } else if let Ok(tag) = tag_api::lookup(&app.tags, &target["tag"]) {
        app.dispatch(Action::Navigate(NavAction::Go {
            tag,
            path: target["path"].as_str().map(str::to_owned),
            element: None,
        }));
        app.dispatch(Action::SetTool(ToolKind::Scenario));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::Phase;
    use serde_json::json;

    fn editing(app: &App) -> LinkView {
        let mut view = Play::new().link_view(app);
        view.paired = true;
        view.reload_off = None;
        view.state = LinkState::Editing { map: "Example".into(), phase: Phase::Gameplay, tick: 7 };
        view
    }

    #[test]
    fn timing_does_not_confirm_a_write() {
        let pending = json!({"effect": "now"});
        assert_eq!(waiting_label(&pending, true), "Awaiting confirmation");
        assert_eq!(waiting_label(&pending, false), "Game status unavailable");
        assert_eq!(waiting_label(&json!({"effect": "reload"}), true), "Needs reload");
        assert_eq!(waiting_label(&json!({"effect": "reload", "refused": true}), true), "Refused by game");
        assert_eq!(journal_label(&json!({"holds": "1234", "live": false})), "Not confirmed");
        assert_eq!(journal_label(&json!({"holds": "1234", "live": true})), "Confirmed by game");
        assert_eq!(pending_state(&pending, None, None).word(), "Not sent", "what will be live at once isn't live yet");
        assert_eq!(pending_state(&json!({"effect": "reload"}), None, None).word(), "Next load");
        assert_eq!(pending_state(&json!({"effect": "reload", "refused": true}), None, None).word(), "Refused");
        assert_eq!(pending_state(&json!({"effect": "reload"}), Some("The game is on another level"), None).word(), "Not sent");
    }

    #[test]
    fn live_next_load_and_refused_come_from_what_the_game_said() {
        let mut app = App::new();
        app.pairing.pending.push(json!({"doc": "scenario", "path": "PlayerStarts", "effect": "reload"}));
        app.pairing.pending.push(json!({"doc": "scenario", "path": "Vehicles", "effect": "now", "refused": true, "why": "there is no room for it"}));
        app.pairing.journal = vec![json!({"id": 1, "addr": "0x10", "holds": "1234", "live": true})];
        let view = editing(&app);
        let told = facts_of(&app, &view, false, &[], &Listed::default());
        let words: Vec<_> = told.rows.iter().map(|row| row.state.word()).collect();
        assert_eq!(words, ["Next load", "Refused", "Live"]);
        assert_eq!(told.rows[1].state, InGame::Refused("There is no room for it".into()));
        assert_eq!(told.reload, Some(None), "a change needs the level loaded again, and the game can");
        assert!(told.rows.iter().all(|row| !row.unsaved), "no level is open, so none is its edit");
    }

    #[test]
    fn reload_is_there_only_when_a_change_needs_it() {
        let mut app = App::new();
        let mut view = editing(&app);
        app.pairing.pending.push(json!({"doc": "scenario", "path": "Vehicles", "effect": "now"}));
        assert_eq!(facts_of(&app, &view, false, &[], &Listed::default()).reload, None);
        app.pairing.pending.push(json!({"doc": "scenario", "path": "PlayerStarts", "effect": "reload"}));
        assert_eq!(facts_of(&app, &view, false, &[], &Listed::default()).reload, Some(None));
        view.reload_off = Some("The host cannot reload a play copy".into());
        let off = facts_of(&app, &view, false, &[], &Listed::default()).reload.flatten();
        assert!(off.is_some_and(|why| !why.is_empty()), "off, and it says why");
        assert_eq!(app.pairing.pending.len(), 2, "looking changes nothing");
    }

    #[test]
    fn a_field_and_its_list_are_one_change() {
        assert!(of_one("weapons[2].rounds", "weapons[2].rounds"));
        assert!(of_one("weapons", "weapons[2].rounds"));
        assert!(!of_one("weapon", "weapons[2]"));
        assert!(!of_one("", "weapons"));
    }
}
