//! What a run of the simulation has in the level, as the renderer's process
//! draws it (docs/apps/studio/level-view.md, "A run of the simulation"): a
//! match of a playtest out of its film, or the last look at a mission that
//! runs with no picture. Neither needs a game in the World.

use std::collections::BTreeMap;
use std::time::Duration;

use ::level_view::wire::Body;
use scenario_edit::BlockKind;

use crate::app::App;
use crate::app::training::{Reel, Watching};

/// "No handle", as the game writes it.
pub const NONE: u32 = u32::MAX;

const CHARACTER: u8 = 0;
const VEHICLE: u8 = 1;
const WEAPON: u8 = 2;
/// The kinds a run moves, makes or takes away, in the type table's order:
/// those, equipment, garbage, projectiles, machines, crates and creatures.
/// The rest stands where the level has it.
const MOVES: [u8; 9] = [CHARACTER, VEHICLE, WEAPON, 3, 4, 5, 7, 11, 12];
/// The placements a run has its own of.
const HIDES: [BlockKind; 7] = [
    BlockKind::Vehicles,
    BlockKind::Equipment,
    BlockKind::Weapons,
    BlockKind::Machines,
    BlockKind::Crates,
    BlockKind::Creatures,
    BlockKind::NetgameEquipment,
];
/// How long a watched match takes from one tick shown to the next: a little
/// over the time between two calls, so that it never stands still.
const STEP: Duration = Duration::from_millis(60);

/// One object of a run at a tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub id: u32,
    pub kind: u8,
    pub tag: u32,
    pub parent: u32,
    pub at: [f32; 13],
    pub nodes: Vec<[f32; 13]>,
    /// The weapon a character or a vehicle has in use.
    pub weapon: Option<u32>,
}

/// Scale, forward, left, up and place, as a node's matrix is written.
pub fn matrix(place: [f32; 3], forward: [f32; 3], up: [f32; 3], scale: f32) -> [f32; 13] {
    let (f, u) = (forward, up);
    let left = [u[1] * f[2] - u[2] * f[1], u[2] * f[0] - u[0] * f[2], u[0] * f[1] - u[1] * f[0]];
    let mut out = [scale; 13];
    for (at, v) in [(1, f), (4, left), (7, u), (10, place)] {
        out[at..at + 3].copy_from_slice(&v);
    }
    out
}

/// What of `things` is drawn at its nodes. A weapon somebody carries is, as
/// long as it is the one in use: nothing says which of the others are put
/// away, so a second one in the other hand is left out too.
pub fn bodies(things: Vec<Thing>) -> Vec<Body> {
    let holds: BTreeMap<u32, u32> = things.iter().filter_map(|t| Some((t.id, t.weapon?))).collect();
    let body = |t: Thing| {
        if !MOVES.contains(&t.kind) || t.tag == NONE {
            return None;
        }
        if t.kind == WEAPON && holds.get(&t.parent).is_some_and(|used| *used != t.id) {
            return None;
        }
        // The place of a thing on another is told from that one.
        let at = if t.parent == NONE { t.at } else { *t.nodes.first()? };
        Some(Body { id: t.id, object: t.tag, at, nodes: t.nodes, colours: None })
    };
    things.into_iter().filter_map(body).collect()
}

/// Names one moment: which run it is of, and which of its moments.
pub type Key = (u64, u64);

/// What a run has for the World now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Now {
    /// No run is shown: the level is as it is placed.
    Nothing,
    /// The moment is being read. What is on show stays.
    Coming,
    Moment { key: Key, over: Duration },
}

pub fn hides() -> Vec<String> {
    HIDES.iter().map(|b| b.name().to_owned()).collect()
}

/// The bots of a match in the colours their rows have.
fn coloured(watching: &Watching, reel: &Reel, tick: u32) -> Vec<Body> {
    let Some(shot) = reel.shot(tick) else { return Vec::new() };
    let mut bodies = shot.bodies.clone();
    for cast in &shot.players {
        let Some(track) = watching.tracks.iter().find(|t| t.player == cast.player) else { continue };
        let Some(body) = bodies.iter_mut().find(|b| b.id == cast.unit) else { continue };
        body.colours = Some([crate::theme::team_color(i64::from(track.team)).map(|v| f32::from(v) / 255.0); 4]);
    }
    bodies
}

impl App {
    /// The moment of a run the World should show.
    pub(crate) fn run_now(&self) -> Now {
        if let (Some(watching), Some(reel)) = (self.training_round(), &self.training.reel) {
            let Some(tick) = reel.tick(watching.game_tick()) else {
                return if reel.why().is_some() { Now::Nothing } else { Now::Coming };
            };
            reel.want(tick);
            return match reel.shot(tick) {
                Some(shot) => Now::Moment { key: (reel.id(), u64::from(shot.tick)), over: STEP },
                None if reel.why().is_some() => Now::Nothing,
                None => Now::Coming,
            };
        }
        match self.apart.look_at(self.loaded_map()) {
            Some(look) => Now::Moment { key: (0, look.count), over: look.over },
            None => Now::Nothing,
        }
    }

    /// Everything of that moment.
    pub(crate) fn run_bodies(&self) -> Vec<Body> {
        if let (Some(watching), Some(reel)) = (self.training_round(), &self.training.reel) {
            return reel.tick(watching.game_tick()).map(|tick| coloured(watching, reel, tick)).unwrap_or_default();
        }
        self.apart.look_at(self.loaded_map()).map(|look| look.bodies.clone()).unwrap_or_default()
    }

    /// A run is what the World shows: the renderer draws it, whatever game
    /// is at rest behind it. Somebody who plays keeps the game's picture.
    pub(crate) fn run_takes_the_world(&self) -> bool {
        (self.pairing.play_state == crate::play::warm::PlayState::Idle || self.pairing.at_rest()) && self.run_now() != Now::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(id: u32, kind: u8, parent: u32) -> Thing {
        let at = matrix([id as f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0);
        Thing { id, kind, tag: 10 + id, parent, at, nodes: vec![matrix([9.0, 9.0, 9.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0)], weapon: None }
    }

    #[test]
    fn a_matrix_has_its_left_from_its_up_and_its_forward() {
        let m = matrix([1.0, 2.0, 3.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 2.0);
        assert_eq!(m, [2.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_weapon_put_away_is_not_drawn_and_one_in_hand_is_where_the_hand_is() {
        let holder = Thing { weapon: Some(2), ..thing(1, CHARACTER, NONE) };
        let all = vec![holder, thing(2, WEAPON, 1), thing(3, WEAPON, 1), thing(4, WEAPON, NONE), thing(5, 6, NONE)];
        let drawn = bodies(all);
        assert_eq!(drawn.iter().map(|b| b.id).collect::<Vec<_>>(), [1, 2, 4], "scenery is as it is placed");
        assert_eq!((drawn[0].place(), drawn[1].place(), drawn[2].place()), ([1.0, 0.0, 0.0], [9.0; 3], [4.0, 0.0, 0.0]));
        assert_eq!(drawn[0].object, 11);
    }

    #[test]
    fn it_hides_blocks_the_renderer_knows() {
        assert!(hides().iter().all(|name| BlockKind::from_name(name).is_some()));
    }
}
