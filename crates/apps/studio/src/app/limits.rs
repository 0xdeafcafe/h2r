//! How near the open level is to what a game holds, beside the original
//! Xbox (docs/apps/studio/globals-editor.md, "Limits"). The list is
//! `game_values::limits`: this counts what the level has of each, says what
//! uses it, and reads what a running game fills when it is asked to.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, Endpoint};
use game_values::limits::{self as list, Limit, Near, PLAYING, Room, Seen, What, near};
use scenario_edit::{BlockKind, layout};
use serde_json::{Value, json};

use super::frame::Drawer;
use super::map_facts::limit_of;
use super::problems::Problem;
use super::{App, tag_api, tag_structure};
use crate::api::checks::Severity;

/// The area of its line in Problems.
pub const AREA: &str = "limits";
/// How long the running game may take to answer.
const CONNECT: Duration = Duration::from_secs(2);
const ANSWER: Duration = Duration::from_secs(5);
/// How long a game that is still loading is left alone.
const AGAIN: Duration = Duration::from_secs(2);

/// A row of the pane: a limit, and what the level has of it here and as the
/// original has it. `None` is a count that was not read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Count {
    pub limit: Limit,
    pub now: Option<u64>,
}

impl Count {
    pub fn near(&self) -> Near {
        self.now.map_or(Near::Room, |now| near(now, self.limit.xbox))
    }

    /// Whether it is over what this game keeps.
    pub fn over_here(&self) -> bool {
        self.now.is_some_and(|now| now > self.limit.here)
    }
}

/// Things of one kind that use a limit.
#[derive(Clone, Debug, PartialEq)]
pub struct User {
    pub name: String,
    pub block: BlockKind,
    /// Where in the block they are, first to last.
    pub at: Vec<usize>,
}

/// What a running game answered.
#[derive(Clone, Debug, Default)]
pub enum Measured {
    #[default]
    Never,
    /// Play was asked for; it is read once the game is there.
    Waiting,
    Reading,
    Read(Vec<(&'static str, Seen)>),
    Failed(String),
}

/// What was read of the level's structure and file, and for which revision.
#[derive(Clone, Debug, Default)]
struct Held {
    of: Option<(u64, u64, Option<u32>)>,
    counts: BTreeMap<&'static str, u64>,
}

/// The pane's state.
#[derive(Default)]
pub struct Limits {
    /// The row picked, by its limit's key.
    pub picked: Option<&'static str>,
    /// The rows stand by how full this game is, not the original Xbox.
    pub by_here: bool,
    /// What a running game fills is unfolded.
    pub playing: bool,
    /// The level the line of Problems was last told for.
    told: Option<(u64, u64, Option<usize>)>,
    held: Held,
    measured: Arc<Mutex<Measured>>,
    /// When the game was asked last: one still loading is not asked every frame.
    asked: Option<Instant>,
}

impl Limits {
    pub fn measured(&self) -> Measured {
        self.measured.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&mut self, to: Measured) {
        // A thread still reading keeps the state it was given.
        self.measured = Arc::new(Mutex::new(to));
    }
}

/// The blocks of the scenario a limit counts.
fn block_of(what: What) -> Option<BlockKind> {
    let ty = match what {
        What::ComeBack => return Some(BlockKind::NetgameEquipment),
        What::Placed(ty) => i16::try_from(ty).ok()?,
        _ => return None,
    };
    layout::BLOCKS.iter().find(|b| b.object_type == Some(ty)).map(|b| b.kind)
}

/// The list of a structure's collision a limit counts.
fn structure_list(what: What) -> Option<&'static str> {
    Some(match what {
        What::Faces => "collision_bsp[0].surfaces",
        What::Edges => "collision_bsp[0].edges",
        What::Corners => "collision_bsp[0].vertices",
        What::Planes => "collision_bsp[0].planes",
        What::Nodes => "collision_bsp[0].nodes_2d",
        What::Lookups => "collision_bsp[0].references_2d",
        What::Rooms => "clusters",
        What::Openings => "portals",
        _ => return None,
    })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Every limit of the open level and what the level has of it, in the
    /// list's order; none with no level open. The structure's are of the
    /// one the level's Properties shows.
    pub fn limit_counts(&mut self) -> Vec<Count> {
        let Some(kind) = self.session.cache_type() else { return Vec::new() };
        let limits = list::level(kind);
        self.limits_read(&limits);
        limits
            .into_iter()
            .map(|limit| {
                let now = match limit.what {
                    What::TagMemory => self.tag_memory_now(),
                    // No block of the editor holds these: the tag does.
                    What::Placed(0) => self.characters_now(),
                    what => match block_of(what) {
                        Some(block) => self.placed_now(block),
                        None => self.limits.held.counts.get(limit.id).copied(),
                    },
                };
                Count { limit, now }
            })
            .collect()
    }

    /// Read the file and the solid ground again.
    pub fn count_limits_again(&mut self) {
        self.limits.held.of = None;
        self.limits.told = None;
    }

    /// The block of the scenario the limit `id` counts; `None` for one that
    /// counts nothing placed.
    pub fn limit_places(&self, id: &str) -> Option<BlockKind> {
        block_of(list::level(self.session.cache_type()?).into_iter().find(|l| l.id == id)?.what)
    }

    /// The count of one limit alone.
    pub fn limit_count(&mut self, what: What) -> Option<Count> {
        self.limit_counts().into_iter().find(|c| c.limit.what == what)
    }

    fn placed_now(&self, block: BlockKind) -> Option<u64> {
        self.session.scenario().map(|s| s.block(block).len() as u64)
    }

    fn characters_now(&self) -> Option<u64> {
        let level = self.tags.tags().iter().find(|t| t.group.0 == *b"scnr")?.id;
        tag_structure::list(&self.tags, level, "bipeds").ok().map(|l| l.count.into())
    }

    /// How many of `kind` the level has, and the limit on it.
    pub fn placed_count(&self, kind: BlockKind) -> Option<Count> {
        Some(Count { limit: limit_of(kind)?, now: self.placed_now(kind) })
    }

    /// What the status bar says from nine in ten of what an original Xbox
    /// keeps, for things of `kind`, or with none in hand for the fullest.
    pub fn limit_warning(&self, kind: Option<BlockKind>) -> Option<String> {
        let counts: Vec<Count> = match kind {
            Some(kind) => self.placed_count(kind).into_iter().collect(),
            None => layout::BLOCKS.iter().filter_map(|b| self.placed_count(b.kind)).collect(),
        };
        let all: Vec<_> = counts.iter().map(|c| (c.limit, c.now)).collect();
        let first = counts[*list::fullest(&all).first()?];
        let now = first.now.filter(|_| first.near() != Near::Room)?;
        let what = match first.limit.what {
            What::ComeBack => "come back".to_owned(),
            _ => first.limit.name.to_lowercase(),
        };
        Some(format!("{} {} {what} on an original Xbox", first.limit.unit.number(now), first.limit.unit.most(first.limit.xbox)))
    }

    /// What the view says of `n` things picked from the pane: how many, and
    /// how many more they are than the original keeps. `None` when what is
    /// picked is not from there.
    pub fn limit_picked_words(&self, n: usize) -> Option<(String, String)> {
        let id = self.limits.picked.filter(|_| self.frame.drawer == Some(Drawer::Limits))?;
        let limit = list::level(self.session.cache_type()?).into_iter().find(|l| l.id == id)?;
        let now = self.placed_now(block_of(limit.what)?)?;
        let over = if n as u64 == now { limit.left(now) } else { None };
        Some((format!("{n} picked"), over.unwrap_or_default()))
    }

    /// The level's own and what its edits and the copies of tags add.
    fn tag_memory_now(&self) -> Option<u64> {
        let m = self.session.tag_memory()?;
        Some(u64::from(m.source) + u64::from(m.appended) + u64::from(self.tags.copies_size()))
    }

    /// The file's size and the structure's lists, read again once the level
    /// or its tags change.
    fn limits_read(&mut self, limits: &[Limit]) {
        let structure = self.inspected_structure().map(|(_, tag)| tag);
        let of = (self.session.world_rev(), self.tags.rev(), structure.map(|t| t.0));
        if self.limits.held.of == Some(of) {
            return;
        }
        let mut counts = BTreeMap::new();
        if let Some(size) = self.session.source().and_then(|s| s.open().ok()).map(|m| m.header().file_size) {
            counts.insert("file", u64::from(size));
        }
        for limit in limits {
            if let Some((path, tag)) = structure_list(limit.what).zip(structure)
                && let Ok(l) = tag_structure::list(&self.tags, tag, path)
            {
                counts.insert(limit.id, u64::from(l.count));
            }
        }
        self.limits.held = Held { of: Some(of), counts };
    }

    /// Those over what the original keeps.
    pub fn limits_over(&mut self) -> Vec<Count> {
        self.limit_counts().into_iter().filter(|c| c.near() == Near::Over).collect()
    }

    /// Pick a row of the pane, or none: what uses it is picked in the level
    /// with it.
    pub fn pick_limit(&mut self, id: Option<&str>) -> Result<(), String> {
        let Some(id) = id else {
            self.limits.picked = None;
            return Ok(());
        };
        let count = self.limit_counts().into_iter().find(|c| c.limit.id == id);
        let count = count.ok_or_else(|| format!("no limit {id:?} on this level"))?;
        self.limits.picked = Some(count.limit.id);
        if let Some(block) = block_of(count.limit.what) {
            let n = self.placed_now(block).unwrap_or(0) as usize;
            self.pick_entries((0..n).map(|i| (block, i)).collect());
        }
        Ok(())
    }

    fn pick_entries(&mut self, all: Vec<(BlockKind, usize)>) {
        self.dispatch(super::Action::SelectMany(all));
    }

    /// The row picked, with its count now.
    pub fn picked_limit(&mut self) -> Option<Count> {
        let id = self.limits.picked?;
        self.limit_counts().into_iter().find(|c| c.limit.id == id)
    }

    /// Pick the last `n` of what uses the picked limit: what has to go, when
    /// `n` is what is over. They are the last placed.
    pub fn pick_last(&mut self, n: usize) -> Result<usize, String> {
        let count = self.picked_limit().ok_or("Pick a limit first")?;
        let block = block_of(count.limit.what).ok_or("It counts nothing that is placed in the level")?;
        let have = self.placed_now(block).unwrap_or(0) as usize;
        let from = have.saturating_sub(n);
        // The last one is the one the inspector shows.
        self.pick_entries((from..have).rev().map(|i| (block, i)).collect());
        Ok(have - from)
    }

    /// What uses the limit `what`, the most of a kind first; none for one
    /// that counts nothing placed.
    pub fn limit_users(&self, what: What) -> Vec<User> {
        let (Some(block), Some(s)) = (block_of(what), self.session.scenario()) else { return Vec::new() };
        let mut kinds: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for i in 0..s.block(block).len() {
            let name = s.object_tag(block, i).and_then(|r| s.tag_name(r.id)).and_then(tag_api::path_leaf);
            kinds.entry(name.unwrap_or("No tag").to_owned()).or_default().push(i);
        }
        let mut users: Vec<User> = kinds.into_iter().map(|(name, at)| User { name, block, at }).collect();
        users.sort_by(|a, b| b.at.len().cmp(&a.at.len()).then_with(|| a.name.cmp(&b.name)));
        users
    }

    /// The one line of Problems, for all that is over: it opens the pane.
    pub(super) fn limit_rows(&mut self) -> Vec<Problem> {
        let over = self.limits_over();
        let Some(message) = over.first().and_then(|c| c.limit.problem(c.now?)) else { return Vec::new() };
        let more = over.len() - 1;
        let message = match more {
            0 => message,
            1 => format!("{message}, and 1 more limit"),
            n => format!("{message}, and {n} more limits"),
        };
        vec![Problem {
            source: super::problems::source_of(AREA),
            area: AREA.to_owned(),
            code: "limits.over".to_owned(),
            severity: Severity::Warning,
            message,
            target: over[0].limit.id.to_owned(),
            path: None,
            asset: None,
            tool: None,
            field: None,
            at: None,
        }]
    }

    /// Open the pane, on the row `id` when one is named.
    pub fn show_limits(&mut self, id: Option<&str>) {
        self.frame.drawer = Some(Drawer::Limits);
        if let Some(id) = id
            && let Err(why) = self.pick_limit(Some(id))
        {
            self.error(why);
        }
    }

    /// Why what a running game fills cannot be read now: no game ick started
    /// runs. `None` when it can.
    pub fn measure_off(&self) -> Option<String> {
        super::encounters_live::paired_endpoint(self.pairing.published.as_ref()).err()
    }

    /// **Play and measure**: reads the running game's pools, or waits for
    /// the game that Play starts. True when Play has to be pressed.
    pub fn measure(&mut self) -> bool {
        match super::encounters_live::paired_endpoint(self.pairing.published.as_ref()) {
            Ok(endpoint) => {
                self.read_pools(endpoint);
                false
            }
            Err(_) => {
                self.limits.set(Measured::Waiting);
                true
            }
        }
    }

    /// Once a frame: the line of Problems follows the level, and what waited
    /// for the game is read when it is there.
    pub fn poll_limits(&mut self) {
        let placed = self.session.scenario().map(|s| layout::BLOCKS.iter().map(|b| s.block(b.kind).len()).sum::<usize>());
        let of = (self.session.world_rev(), self.tags.rev(), placed);
        if self.limits.told != Some(of) {
            self.limits.told = Some(of);
            let rows = self.limit_rows();
            self.problems.replace_rows(AREA, rows);
        }
        if matches!(self.limits.measured(), Measured::Waiting)
            && self.limits.asked.is_none_or(|at| at.elapsed() > AGAIN)
            && let Ok(endpoint) = super::encounters_live::paired_endpoint(self.pairing.published.as_ref())
        {
            self.read_pools(endpoint);
        }
    }

    fn read_pools(&mut self, endpoint: Endpoint) {
        if matches!(self.limits.measured(), Measured::Reading) {
            return;
        }
        self.limits.asked = Some(Instant::now());
        self.limits.set(Measured::Reading);
        let shared = self.limits.measured.clone();
        std::thread::spawn(move || {
            let read = read(&endpoint);
            *shared.lock().unwrap_or_else(|e| e.into_inner()) = match read {
                // The game is there before its level is.
                Ok(seen) if seen.is_empty() => Measured::Waiting,
                Ok(seen) => Measured::Read(seen),
                Err(why) => Measured::Failed(why),
            };
        });
    }
}

/// Asks the game at `endpoint` for what the list names.
fn read(endpoint: &Endpoint) -> Result<Vec<(&'static str, Seen)>, String> {
    let mut client = Client::connect_with_timeout(endpoint, Some(CONNECT)).map_err(|e| format!("The game does not answer: {e}"))?;
    client.set_timeout(Some(ANSWER)).map_err(|e| e.to_string())?;
    let mut answers: BTreeMap<&str, Value> = BTreeMap::new();
    for p in PLAYING {
        if !answers.contains_key(p.method) {
            let answer = client.call(p.method, json!({})).map_err(|e| match e {
                CallError::Rpc(e) => format!("{}: {}", p.method, e.message),
                e => format!("{}: {e}", p.method),
            })?;
            answers.insert(p.method, answer);
        }
    }
    Ok(told(&answers))
}

/// What the answers say of each: nothing before a level is there. The game
/// counts its sounds from its start, so they do not show that one is.
fn told(answers: &BTreeMap<&str, Value>) -> Vec<(&'static str, Seen)> {
    let seen: Vec<_> = PLAYING.iter().filter_map(|p| Some((p, p.read(answers.get(p.method)?)?))).collect();
    if seen.iter().all(|(p, _)| p.room == Room::Fixed) {
        return Vec::new();
    }
    seen.into_iter().map(|(p, seen)| (p.id, seen)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::{Temp, level_app};

    #[test]
    fn every_placement_limit_counts_a_block() {
        for limit in list::level(map::CacheType::Multiplayer) {
            let counted = matches!(limit.what, What::File | What::TagMemory)
                || structure_list(limit.what).is_some()
                || block_of(limit.what).is_some()
                || limit.id == "characters";
            assert!(counted, "{} is counted nowhere", limit.id);
        }
        for def in layout::BLOCKS {
            if let Some(limit) = limit_of(def.kind) {
                assert_eq!(block_of(limit.what), Some(def.kind), "{}", limit.id);
            }
        }
    }

    #[test]
    fn the_last_are_what_is_picked() {
        let t = Temp::new("limits-pick");
        let mut app = level_app(&t.0);
        let block = layout::BLOCKS.iter().map(|b| b.kind).find(|k| limit_of(*k).is_some() && app.placed_now(*k).is_some_and(|n| n > 0));
        let block = block.expect("a placement in the test level");
        let limit = limit_of(block).unwrap();
        app.pick_limit(Some(limit.id)).unwrap();
        let have = app.placed_now(block).unwrap() as usize;
        assert_eq!(app.session.selection().len(), have);
        assert_eq!(app.limit_users(limit.what).iter().map(|u| u.at.len()).sum::<usize>(), have);
        assert_eq!(app.pick_last(1).unwrap(), 1);
        assert_eq!(app.session.selection(), [(block, have - 1)]);
        assert_eq!(app.pick_last(have + 9).unwrap(), have, "no more than there are");
        assert!(app.pick_limit(Some("nothing")).is_err());
        app.pick_limit(None).unwrap();
        assert!(app.pick_last(1).is_err());
    }

    #[test]
    fn a_game_with_no_level_yet_says_nothing() {
        let empty = BTreeMap::from([("sim.pools", json!({"objects": {"live": null}})), ("world.pools", json!({})), ("audio.voices", json!({"starts": {"playing": 0}}))]);
        assert!(told(&empty).is_empty());
        let some = BTreeMap::from([("sim.pools", json!({"objects": {"live": 4, "peak_live": 9, "capacity": 4096}}))]);
        assert_eq!(told(&some), [("objects", Seen { now: 4, most: 9, here: 4096 })]);
    }
}
