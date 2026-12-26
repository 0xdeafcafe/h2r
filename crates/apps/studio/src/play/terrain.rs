//! The level's ground in the paired game (docs/apps/studio/ground.md, "In the
//! editor"): each block of the height sheet is one of the game's live
//! patches, sent with `world.patch.set` when it changed. One call is out at a
//! time, so a stroke never queues more than the game takes; what changed
//! meanwhile goes with the next.
//!
//! The game drops its patches when a map loads. Every [`LOOK`] the ones it
//! has are listed: a block that is missing is sent again, and one the sheet
//! does not have is taken away.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use agent_proto::RpcError;
use agent_proto::hot::{encode_base64, method};
use ground_edit::Patch;
use ground_edit::sheet::BlockId;
use serde_json::{Value, json};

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
}

/// The ground's side of the link.
#[derive(Debug, Default)]
pub(super) struct Sent {
    /// The game runs this level, and has been sent its ground.
    here: bool,
    /// When the call that is out was made.
    out: Option<Instant>,
    looked: Option<Instant>,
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
        if app.world_tool() == WorldTool::Paint && app.paints_things() {
            app.paint_pieces();
        }
        let here = self.is_paired()
            && self.map().is_some()
            && self.map() == app.session.map_name()
            && self.game_load().is_none()
            && !self.lab_read_only()
            && self.has_method(method::WORLD_PATCH_SET);
        if !here {
            self.terrain = Sent::default();
            return;
        }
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
        if !std::mem::replace(&mut self.terrain.here, true) {
            app.terrain.send_all();
            self.terrain.looked = None;
        }
        if self.terrain.looked.is_none_or(|at| now.duration_since(at) >= LOOK) && !app.terrain.dragging() {
            self.terrain.looked = Some(now);
            return self.terrain_ask(method::WORLD_PATCHES, json!({}), Asked::List, now);
        }
        let blocks: Vec<BlockId> = app.terrain.outbox.iter().copied().take(AT_ONCE).collect();
        if blocks.is_empty() {
            return;
        }
        let Some(sheet) = app.terrain.sheet() else { return };
        let patches: Vec<Value> = blocks.iter().filter_map(|b| sheet.ground().patch(*b)).map(|p| entry(&p)).collect();
        for block in &blocks {
            app.terrain.outbox.remove(block);
        }
        self.terrain_ask(method::WORLD_PATCH_SET, json!({"patches": patches}), Asked::Set, now);
    }

    fn terrain_ask(&mut self, method: &str, params: Value, asked: Asked, now: Instant) {
        self.terrain.out = Some(now);
        self.call(method, params, Purpose::Terrain(asked));
    }

    pub(super) fn terrain_answer(&mut self, app: &mut App, asked: Asked, result: Result<Value, RpcError>) {
        self.terrain.out = None;
        let listed = match (asked, result) {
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
            (Asked::Remove, Ok(_)) => return,
            (Asked::List, Ok(listed)) => listed,
        };
        let ours: Vec<(BlockId, String)> = app.terrain.sheet().map_or_else(Vec::new, |sheet| {
            let ground = sheet.ground();
            ground.block_ids().map(|[i, j]| ([i, j], Patch::id_at([ground.at()[0] + i as i32, ground.at()[1] + j as i32]))).collect()
        });
        let (missing, stray) = differs(&listed, &ours);
        app.terrain.outbox.extend(missing);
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
    fn a_game_that_lost_a_block_gets_it_and_one_too_many_goes() {
        let ours = vec![([0, 0], "ground/0/0".to_owned()), ([1, 0], "ground/1/0".to_owned())];
        let listed = json!({"patches": [{"id": "ground/0/0"}, {"id": "ground/9/9"}, {"id": "hill"}]});
        assert_eq!(differs(&listed, &ours), (vec![[1, 0]], vec!["ground/9/9".to_owned()]));
        assert_eq!(differs(&json!({}), &ours).0.len(), 2);
        assert_eq!(differs(&listed, &[]).1, ["ground/0/0", "ground/9/9"], "another tool's patch is left alone");
    }
}
