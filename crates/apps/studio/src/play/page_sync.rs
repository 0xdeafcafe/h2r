//! Edits while the level plays in the page (docs/apps/studio-web/web-play.md,
//! "Edits while it plays"): what the open level and its tags have that the
//! game has not goes to it, one call at a time, over what the game was started
//! with and has taken since. The difference is worked out as the desktop does
//! ([`super::sync`], [`super::tag_diff`]).

use page_play::Phase;
use scenario_edit::{BlockKind, Scenario, layout};
use serde_json::{Value, json};

use super::effect::Effect;
use super::placed;
use super::sync::{self, Baseline, Transaction};
use super::tag_diff::{self, BlockMove, TagBaseline};
use crate::App;
use crate::app::tag_api;

/// How long after a refusal the map is asked for again, in seconds.
const RETRY: f64 = 0.5;

/// What the game holds of the open level.
struct Held {
    world: u64,
    tags: TagBaseline,
    level: Baseline,
}

/// What a call was for, to be written into [`Held`] when it is answered.
enum Sent {
    Map,
    Fields { tags: Vec<tag_diff::Write>, placed: Vec<sync::Write> },
    Moves(Vec<BlockMove>),
    Block(Box<Transaction>),
    /// The object of a placement, made again from its record.
    Object,
}

/// One change the game was asked to take, for the Changes pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    /// Where it is, as `app::play_changes::Reached::holds` reads it.
    pub change: Value,
    pub name: String,
    /// What the game was started with there. Empty for a list.
    was: Vec<u8>,
}

impl Told {
    fn of_tag(write: &tag_diff::Write) -> Self {
        let name = write.path.rsplit_once(" (").map_or(write.path.as_str(), |(name, _)| name).to_owned();
        let change = json!({"tag": write.tag.0, "at": write.at, "path": write.nav_path, "target": {"tag": write.tag.0, "path": write.nav_path}});
        Self { change, name, was: write.was.clone() }
    }

    fn of_placed(level: Option<&Scenario>, write: &sync::Write) -> Self {
        let target = json!({"block": tag_api::block_name(write.block), "index": write.index});
        let thing = level.map(|level| tag_api::placement_label(level, write.block, write.index)).unwrap_or_default();
        let name = format!("{thing} \u{b7} {}", write.field.replace('_', " "));
        Self { change: json!({"path": write.path, "field": write.field, "target": target}), name, was: write.was.as_bytes().to_vec() }
    }

    fn of_move(of: &BlockMove) -> Self {
        Self { change: json!({"tag": of.tag.0, "path": of.path, "target": {"tag": of.tag.0, "path": of.path}}), name: of.row_path.clone(), was: Vec::new() }
    }

    /// Things of a kind were added or taken away.
    fn of_list(kind: BlockKind) -> Self {
        Self { change: json!({"path": format!("{kind:?}")}), name: layout::block(kind).label.to_owned(), was: Vec::new() }
    }

    fn of_row(row: &Value) -> Self {
        let name = row["label"].as_str().or_else(|| row["path"].as_str()).unwrap_or("A change").to_owned();
        Self { change: row.clone(), name, was: Vec::new() }
    }
}

impl Sent {
    fn told(&self, level: Option<&Scenario>) -> Vec<Told> {
        match self {
            Self::Map => Vec::new(),
            Self::Fields { tags, placed } => tags.iter().map(Told::of_tag).chain(placed.iter().map(|write| Told::of_placed(level, write))).collect(),
            Self::Moves(moves) => moves.iter().map(Told::of_move).collect(),
            Self::Block(block) => vec![Told::of_list(block.block)],
            Self::Object => Vec::new(),
        }
    }
}

/// Writes `told` down, whose value is `value` since. What is back as the game
/// was started is no change.
fn took(all: &mut Vec<Told>, told: Told, value: &[u8]) {
    let same = |old: &Told| ["tag", "at", "path"].iter().all(|key| old.change[*key] == told.change[*key]);
    let Some(at) = all.iter().position(same) else { return all.push(told) };
    if !value.is_empty() && all[at].was == value {
        all.remove(at);
    }
}

/// The document as it was last compared.
type Seen = (u64, u64, u64);

#[derive(Default)]
pub struct PageSync {
    held: Option<Held>,
    epoch: Option<u64>,
    flight: Option<(u32, Sent)>,
    /// Placed things whose record the game took, and whose object it has not
    /// made again.
    again: Vec<(BlockKind, usize)>,
    seen: Option<Seen>,
    after: f64,
    /// What the game took since it started.
    pub took: Vec<Told>,
    /// What it turned down last, and why.
    pub refused: Option<(Vec<Told>, String)>,
    /// What waits for the next start.
    pub waits: Vec<Told>,
}

impl std::fmt::Debug for PageSync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageSync").field("epoch", &self.epoch).field("waits", &self.waits.len()).finish_non_exhaustive()
    }
}

fn seen_of(app: &App) -> Seen {
    (app.session.world_rev(), app.session.markers_rev(), app.tags.rev())
}

/// The game is asked to start with the level as it is here.
pub fn started(app: &mut App) {
    let level = app.session.scenario().map(Baseline::of).unwrap_or_default();
    let held = Held { world: app.session.world_rev(), tags: TagBaseline::of(&app.tags), level };
    app.pairing.sync = PageSync { held: Some(held), seen: Some(seen_of(app)), ..PageSync::default() };
}

/// Once a frame, after the game heard its answers: the next call, when one is
/// due and none is out.
pub fn follow(app: &mut App, now: f64) {
    if *app.pairing.game.phase() == Phase::Off {
        // A start that is asked for has its baseline already.
        app.pairing.sync = PageSync::default();
        return;
    }
    let out = app.pairing.sync.flight.as_ref().map(|(id, _)| *id);
    if let Some(got) = out.and_then(|id| app.pairing.game.answer(id)) {
        heard(app, got, now);
    }
    // The room a tag is tried in is another map, with addresses of its own.
    if !app.pairing.game.running() || app.pairing.game.trial().is_some() || app.pairing.sync.flight.is_some() {
        return;
    }
    let world = app.session.world_rev();
    if app.pairing.sync.held.as_ref().is_none_or(|held| held.world != world) || now < app.pairing.sync.after {
        return;
    }
    let Some(epoch) = app.pairing.sync.epoch else {
        return ask(app, "edit.map", json!({}), Sent::Map);
    };
    if let Some((block, index)) = app.pairing.sync.again.pop() {
        let place = json!({"placement": {"block": tag_api::block_name(block), "index": index}, "epoch": epoch});
        return ask(app, "world.object.respawn", place, Sent::Object);
    }
    let seen = seen_of(app);
    if app.pairing.sync.seen.replace(seen) != Some(seen) {
        send(app, epoch);
    }
}

fn ask(app: &mut App, method: &'static str, params: Value, sent: Sent) {
    app.pairing.sync.flight = app.pairing.game.call_apart(method, params).map(|id| (id, sent));
}

/// What the document has and the game has not: the blocks that gained or lost
/// something first, then lists of a tag, then fields.
fn send(app: &mut App, epoch: u64) {
    let Some(held) = &app.pairing.sync.held else { return };
    let level = app.session.scenario();
    let placed = level.map(|s| sync::diff(&held.level, s)).unwrap_or_default();
    let (tags, rows) = tag_diff::diff(&held.tags, &app.tags);
    let (moves, stuck) = tag_diff::block_moves(&held.tags, &app.tags);
    let block = placed.reload.iter().find_map(|&kind| held.level.transaction(level?, kind, placed::live(kind)?));
    let restart = placed.reload.iter().filter(|kind| placed::live(**kind).is_none()).map(|&kind| Told::of_list(kind));
    let waits = restart.chain(rows.iter().chain(&stuck).filter(|row| Effect::is_reload(row)).map(Told::of_row)).collect();
    app.pairing.sync.waits = waits;
    app.pairing.sync.refused = None;

    if let Some(block) = block {
        let params = json!(block.params(Some(epoch), None));
        return ask(app, "world.placement.edit", params, Sent::Block(Box::new(block)));
    }
    if !moves.is_empty() {
        let wire: Vec<_> = moves.iter().map(BlockMove::wire).collect();
        return ask(app, "edit.batch", json!({"epoch": epoch, "writes": [], "moves": wire}), Sent::Moves(moves));
    }
    let placed = placed.writes;
    if tags.is_empty() && placed.is_empty() {
        return;
    }
    let scenario = level.map(|s| format!("{:#010x}", s.tag.0));
    let mut writes: Vec<_> = tags.iter().map(tag_diff::Write::wire).collect();
    writes.extend(placed.iter().map(|w| json!({"tag": scenario, "group": "scnr", "path": w.path, "value": w.value, "was": w.was})));
    ask(app, "edit.batch", json!({"epoch": epoch, "writes": writes}), Sent::Fields { tags, placed });
}

fn heard(app: &mut App, got: Result<Value, String>, now: f64) {
    let scenario = app.session.scenario();
    let sync = &mut app.pairing.sync;
    let Some((_, sent)) = sync.flight.take() else { return };
    let reply = match (got, &sent) {
        (Ok(reply), _) => reply,
        (Err(_), Sent::Map) => {
            sync.after = now + RETRY;
            return;
        }
        (Err(why), _) => {
            sync.refused = Some((sent.told(scenario), why.clone()));
            return app.error(format!("The game did not take the change. Restart it to see it there: {why}"));
        }
    };
    let Some(held) = &mut sync.held else { return };
    match sent {
        Sent::Map => {
            sync.epoch = reply["epoch"].as_u64();
            if sync.epoch.is_none() {
                sync.after = now + RETRY;
            }
        }
        Sent::Fields { tags, placed } => {
            for write in &tags {
                held.tags.wrote(write.at, &write.value);
                took(&mut sync.took, Told::of_tag(write), &write.value);
            }
            for write in &placed {
                held.level.wrote(write);
                took(&mut sync.took, Told::of_placed(scenario, write), write.value.as_bytes());
                let slot = (write.block, write.index);
                if placed::live(write.block) == Some(true) && !sync.again.contains(&slot) {
                    sync.again.push(slot);
                }
            }
        }
        Sent::Moves(moves) => {
            held.tags.moved(&moves, &reply);
            for of in &moves {
                took(&mut sync.took, Told::of_move(of), &[]);
            }
        }
        Sent::Block(block) => {
            held.level.placed(&block);
            took(&mut sync.took, Told::of_list(block.block), &[]);
        }
        Sent::Object => return,
    }
    // Another part of it, or what was changed meanwhile, goes next.
    sync.seen = None;
}
