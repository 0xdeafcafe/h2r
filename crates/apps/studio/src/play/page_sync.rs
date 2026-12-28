//! Edits while the level plays in the page (docs/apps/studio-web/web-play.md,
//! "Edits while it plays"): what the open level and its tags have that the
//! game has not goes to it, one call at a time, over what the game was started
//! with and has taken since. The difference is worked out as the desktop does
//! ([`super::sync`], [`super::tag_diff`]).

use page_play::Phase;
use scenario_edit::BlockKind;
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
    /// How many changes wait for the next start.
    pub waits: usize,
}

impl std::fmt::Debug for PageSync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageSync").field("epoch", &self.epoch).field("waits", &self.waits).finish_non_exhaustive()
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
    for (id, got) in app.pairing.game.take_apart() {
        heard(app, id, got, now);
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
    let restart = placed.reload.iter().filter(|kind| placed::live(**kind).is_none()).count();
    let waits = restart + rows.iter().chain(&stuck).filter(|row| Effect::is_reload(row)).count();
    app.pairing.sync.waits = waits;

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

fn heard(app: &mut App, id: u32, got: Result<Value, String>, now: f64) {
    let sync = &mut app.pairing.sync;
    let Some((_, sent)) = sync.flight.take_if(|(asked, _)| *asked == id) else { return };
    let reply = match (got, &sent) {
        (Ok(reply), _) => reply,
        (Err(_), Sent::Map) => {
            sync.after = now + RETRY;
            return;
        }
        (Err(why), _) => {
            sync.waits = sync.waits.max(1);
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
            }
            for write in &placed {
                held.level.wrote(write);
                let slot = (write.block, write.index);
                if placed::live(write.block) == Some(true) && !sync.again.contains(&slot) {
                    sync.again.push(slot);
                }
            }
        }
        Sent::Moves(moves) => held.tags.moved(&moves, &reply),
        Sent::Block(block) => held.level.placed(&block),
        Sent::Object => return,
    }
    // Another part of it, or what was changed meanwhile, goes next.
    sync.seen = None;
}
