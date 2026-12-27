//! The level's ground in the paired game (docs/apps/studio/ground.md, "In the
//! editor"): each block of the height sheet is one of the game's live
//! patches, sent with `world.patch.set` when it changed. One call is out at a
//! time, so a stroke never queues more than the game takes; what changed
//! meanwhile goes with the next.
//!
//! The game drops its patches when a map loads. Every [`LOOK`] the ones it
//! has are listed: a block that is missing is sent again, and one the sheet
//! does not have is taken away.
//!
//! A map built with its ground needs none of them until the ground is
//! another than was built. From then on the game has all of it as patches,
//! and the built one is taken out ([`lift`]).

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto::hot::{encode_base64, method};
use ground_edit::Patch;
use ground_edit::sheet::BlockId;
use serde_json::{Value, json};

mod lift;

use lift::Lift;

use super::Play;
use super::link::Purpose;
use crate::App;
use crate::app::world_tool::WorldTool;

/// Blocks in one call: what the game takes at once.
const AT_ONCE: usize = 16;
/// Between two looks at what the game has.
const LOOK: Duration = Duration::from_secs(2);
/// An answer that took this long is not coming.
const LOST: Duration = Duration::from_secs(10);
/// How a block's patch is named ([`Patch::id`]).
const OURS: &str = "ground/";

/// What a call about the ground was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Set,
    List,
    Remove,
    /// What of the built map the game does not draw.
    Hidden,
    /// A part of the built map is drawn again.
    Show,
}

/// The ground's side of the link.
#[derive(Debug, Default)]
pub(super) struct Sent {
    /// The game runs this level, and has been sent its ground.
    here: bool,
    /// When the call that is out was made.
    out: Option<Instant>,
    looked: Option<Instant>,
    /// What the game has was listed since it came to run this level, and
    /// whether any of it was ground.
    has: Option<bool>,
    /// The game is sent the ground. It is not while it runs the map with the
    /// ground as it is.
    live: bool,
    /// Blocks it was never sent since then.
    first: BTreeSet<BlockId>,
    /// It has listed all of them since.
    whole: bool,
    lift: Lift,
    /// The built ground was taken out of it.
    cut: bool,
    /// `TerrainTool::builds` when the game came to run this level.
    builds: u64,
    /// The parts of the built map that were taken out. The game keeps them so
    /// for whatever map it loads next, so they are shown again then.
    out_of_it: Vec<[usize; 2]>,
}

impl Sent {
    /// The built ground is being taken out of the game.
    pub(super) fn telling(&self) -> bool {
        self.lift.telling()
    }
}

/// Whether a game that runs the level is to be sent its ground. `as_built`:
/// the ground is as the built map has it. `cut`: the game's collision was
/// committed again without some of the structure, and the built ground went
/// with it. `has`: it has ground patches already.
fn goes_live(as_built: bool, cut: bool, has: bool) -> bool {
    !as_built || cut || has
}

/// One entry of `world.patch.set`'s `patches`.
fn entry(patch: &Patch) -> Value {
    let mut one = json!({
        "id": patch.id(),
        "at": patch.at,
        "z0": patch.z0(),
        "heights": encode_base64(&patch.height_bytes()),
        "materials": patch.materials,
    });
    if let Some(holes) = patch.hole_bytes() {
        one["holes"] = json!(encode_base64(&holes));
    }
    if let Some(weights) = patch.weight_bytes() {
        one["weights"] = json!(encode_base64(weights));
    }
    one
}

/// The blocks of `ours` the game lacks, and the names it has that are none of
/// them. A patch another tool made is left alone.
fn differs(listed: &Value, ours: &[(BlockId, String)]) -> (Vec<BlockId>, Vec<String>) {
    let has: BTreeSet<&str> = listed["patches"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).collect();
    let known: BTreeSet<&str> = ours.iter().map(|(_, id)| id.as_str()).collect();
    let missing = ours.iter().filter(|(_, id)| !has.contains(id.as_str())).map(|(block, _)| *block).collect();
    let stray = has.iter().filter(|id| id.starts_with(OURS) && !known.contains(*id)).map(|id| (*id).to_owned()).collect();
    (missing, stray)
}

impl Play {
    /// The ground goes on by a frame, and what changed of it goes to the game
    /// when that runs this level.
    pub(super) fn send_terrain(&mut self, app: &mut App, now: Instant) {
        app.desk_mut().terrain_tick();
        app.terrain_along();
        if app.world_tool() == WorldTool::Paint && app.paints_things() {
            app.paint_pieces();
        }
        let here = self.is_paired()
            && self.map().is_some()
            && self.map() == app.session.map_name()
            && self.game_load().is_none()
            && !self.lab_read_only()
            && self.has_method(method::WORLD_PATCH_SET);
        if !here || !self.terrain.here {
            self.show_built_parts();
        }
        if !here {
            app.terrain.built_stays = None;
            self.terrain = Sent { out_of_it: std::mem::take(&mut self.terrain.out_of_it), ..Sent::default() };
            return;
        }
        self.lift_built(app);
        if self.terrain.out.is_some_and(|at| now.duration_since(at) < LOST) {
            return;
        }
        if app.terrain.opening().is_some() {
            return;
        }
        if app.terrain.sheet().is_none() {
            // Another package was chosen, or the ground was taken back: what
            // was sent of it goes. A game that was sent none is not asked.
            if self.terrain.here {
                self.terrain_ask(method::WORLD_PATCHES, json!({}), Asked::List, now);
                self.terrain.here = false;
            }
            return;
        }
        if !self.terrain.here {
            self.terrain = Sent {
                here: true,
                builds: app.terrain.builds,
                lift: if app.terrain.in_map() { Lift::Due } else { Lift::Over },
                cut: self.terrain.cut,
                out_of_it: std::mem::take(&mut self.terrain.out_of_it),
                ..Sent::default()
            };
        }
        let look = !app.terrain.dragging() || !self.terrain.whole;
        if look && self.terrain.looked.is_none_or(|at| now.duration_since(at) >= LOOK) {
            self.terrain.looked = Some(now);
            return self.terrain_ask(method::WORLD_PATCHES, json!({}), Asked::List, now);
        }
        let Some(has) = self.terrain.has else { return };
        if !self.terrain.live {
            let cut = self.terrain.cut || !app.blockout.live.stale.is_empty();
            if !goes_live(app.terrain.as_built(), cut, has) {
                app.terrain.outbox.clear();
                return;
            }
            self.terrain.live = true;
            app.terrain.send_all();
            self.terrain.first = app.terrain.outbox.clone();
        }
        let blocks: Vec<BlockId> = app.terrain.outbox.iter().copied().take(AT_ONCE).collect();
        if blocks.is_empty() {
            return;
        }
        // At another size the blocks have other numbers, and all are to go.
        self.terrain.first.retain(|block| app.terrain.outbox.contains(block));
        let Some(sheet) = app.terrain.sheet() else { return };
        let there = app.terrain.built_caves();
        let patches: Vec<Value> = sheet.ground().patches_with(blocks.iter().copied(), &there).iter().map(entry).collect();
        for block in &blocks {
            app.terrain.outbox.remove(block);
            if self.terrain.first.remove(block) && self.terrain.first.is_empty() {
                // Whether it has them all is asked at once.
                self.terrain.looked = None;
            }
        }
        self.terrain_ask(method::WORLD_PATCH_SET, json!({"patches": patches}), Asked::Set, now);
    }

    /// The ground the map was built with goes out of the game, a step a
    /// frame, once that has the ground as patches.
    fn lift_built(&mut self, app: &mut App) {
        if !self.terrain.live {
            return;
        }
        let mut lift = std::mem::take(&mut self.terrain.lift);
        let mut parts = None;
        let same = self.terrain.builds == app.terrain.builds;
        let read = || -> Result<lift::Answer<lift::Rest>, String> {
            if !same {
                return Err("the map was built again since the game loaded it".to_owned());
            }
            let name = app.opened_package().ok_or("no package of this level is open")?.to_owned();
            let ours = app.blockout.map() == Some(name.as_str());
            let (data, brushes) = (app.data_root(), app.blockout.live.baked.clone().filter(|_| ours));
            Ok(lift::aside(move || lift::Rest::read(&data, &name, brushes)))
        };
        let tell = |rest: lift::Rest| -> Result<lift::Answer<()>, String> {
            let to = self.endpoint().ok_or("the game link has no socket to send on")?.clone();
            let map = self.map().unwrap_or_default().to_owned();
            // Without the brushes that went, the game's collision is without
            // the ground as well.
            let solid = app.blockout.live.stale.is_empty();
            parts = Some(rest.parts.clone());
            Ok(lift::aside(move || lift::tell(&to, &map, &rest, solid)))
        };
        let done = lift.step(self.terrain.whole, read, tell);
        self.terrain.lift = lift;
        if self.terrain.lift.works() {
            crate::perf::keep_drawing("built ground taken out");
        }
        if let Some(parts) = parts {
            self.terrain.out_of_it = parts;
        }
        match done {
            None => {}
            Some(Ok(())) => self.terrain.cut = true,
            Some(Err(why)) => {
                app.error(format!("the game still has the ground its map was built with: {why}"));
                app.terrain.built_stays = Some(format!("{why}. Build the ground and load the map again"));
            }
        }
    }

    /// The parts of a map that was here are drawn again: the game keeps what
    /// is not drawn by its place, for any map.
    fn show_built_parts(&mut self) {
        let can = self.is_paired() && self.map().is_some() && self.game_load().is_none() && !self.lab_read_only();
        if self.terrain.out_of_it.is_empty() || !can || !self.has_method(method::RENDER_TOGGLE) {
            return;
        }
        for [cluster, part] in std::mem::take(&mut self.terrain.out_of_it) {
            self.show_built_part(&format!("structure.cluster{cluster}.part{part}"));
        }
    }

    fn show_built_part(&mut self, name: &str) {
        self.call(method::RENDER_TOGGLE, json!({"name": name, "on": null}), Purpose::Terrain(Asked::Show));
    }

    fn terrain_ask(&mut self, method: &str, params: Value, asked: Asked, now: Instant) {
        self.terrain.out = Some(now);
        self.call(method, params, Purpose::Terrain(asked));
    }

    pub(super) fn terrain_answer(&mut self, app: &mut App, asked: Asked, result: Result<Value, RpcError>) {
        if asked != Asked::Show {
            self.terrain.out = None;
        }
        let listed = match (asked, result) {
            (Asked::Show | Asked::Hidden, Err(e)) => {
                app.error(format!("parts of the map may not be drawn in the game: {}", e.message));
                return;
            }
            (_, Err(e)) => {
                // The next look sends it again: said once, and kept for the
                // pane.
                if app.terrain.game_refused.as_ref() != Some(&e.message) {
                    app.error(format!("the ground is not in the game: {}", e.message));
                    app.terrain.game_refused = Some(e.message);
                }
                return;
            }
            (Asked::Set, Ok(_)) => {
                app.terrain.game_refused = None;
                return;
            }
            (Asked::Remove | Asked::Show, Ok(_)) => return,
            (Asked::Hidden, Ok(listed)) => {
                for name in lift::hidden(&listed) {
                    self.show_built_part(&name);
                }
                return;
            }
            (Asked::List, Ok(listed)) => listed,
        };
        let ours: Vec<(BlockId, String)> = app.terrain.sheet().map_or_else(Vec::new, |sheet| {
            let ground = sheet.ground();
            ground.block_ids().map(|[i, j]| ([i, j], Patch::id_at([ground.at()[0] + i as i32, ground.at()[1] + j as i32]))).collect()
        });
        let (missing, stray) = differs(&listed, &ours);
        if self.terrain.live {
            self.terrain.whole |= missing.is_empty() && self.terrain.first.is_empty();
            app.terrain.outbox.extend(&missing);
        }
        if self.terrain.has.is_none() && self.terrain.here {
            let has = missing.len() < ours.len();
            self.terrain.has = Some(has);
            // Parts taken out before this map was loaded, by an ick that is
            // gone: the game would draw no ground at all.
            if !has && matches!(self.terrain.lift, Lift::Due) && self.has_method(method::RENDER_TOGGLE) {
                return self.terrain_ask(method::RENDER_TOGGLE, json!({}), Asked::Hidden, Instant::now());
            }
        }
        if !stray.is_empty() {
            self.terrain_ask(method::WORLD_PATCH_REMOVE, json!({"ids": stray}), Asked::Remove, Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ground_edit::{Brush, Ground, Op, Stroke};

    #[test]
    fn a_block_goes_as_the_games_patch() {
        let mut ground = Ground::flat([2, -1], [1, 1], 0.5).unwrap();
        let level = entry(&ground.patch([0, 0]).unwrap());
        assert_eq!((level["id"].as_str(), &level["at"], &level["z0"]), (Some("ground/2/-1"), &json!([2, -1]), &json!(0.5)));
        // 65 by 65 heights of two bytes, in base64.
        assert_eq!(level["heights"].as_str().map(str::len), Some((65 * 65 * 2usize).div_ceil(3) * 4));
        assert!(level.get("holes").is_none() && level.get("weights").is_none(), "what is not there is left out");
        ground.apply(&Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[80.0, -16.0]], 3.0))).unwrap();
        assert!(entry(&ground.patch([0, 0]).unwrap())["holes"].is_string());
    }

    #[test]
    fn a_game_that_runs_the_ground_as_built_is_sent_none_of_it() {
        assert!(!goes_live(true, false, false));
        assert!(goes_live(false, false, false), "the ground is another");
        assert!(goes_live(true, true, false), "the built one went with a brush that did");
        assert!(goes_live(true, false, true), "it was live before this ick looked");
    }

    #[test]
    fn a_game_that_lost_a_block_gets_it_and_one_too_many_goes() {
        let ours = vec![([0, 0], "ground/0/0".to_owned()), ([1, 0], "ground/1/0".to_owned())];
        let listed = json!({"patches": [{"id": "ground/0/0"}, {"id": "ground/9/9"}, {"id": "hill"}]});
        assert_eq!(differs(&listed, &ours), (vec![[1, 0]], vec!["ground/9/9".to_owned()]));
        assert_eq!(differs(&json!({}), &ours).0.len(), 2);
        assert_eq!(differs(&listed, &[]).1, ["ground/0/0", "ground/9/9"], "another tool's patch is left alone");
    }
}
