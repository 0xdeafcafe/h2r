//! `player.bot`'s route: the waypoints the brain walks between fights
//! (docs/extensions/agent/agent-api-sim.md, "`player.bot`", "A route").
//!
//! Each tick [`Route::step`] takes `player.0`'s position and says where
//! the brain's goal is ([`Command`]): the current waypoint, as an outside
//! order ([`bots::brain::Order::Go`]), which the brain walks to along the
//! nav mesh and fights from as from any goal. A waypoint is reached
//! within [`Route::within`] of its point (across, and [`Z_BAND`] up or
//! down), or inside its trigger volume. Getting [`PROGRESS`] nearer than
//! ever is progress; a window of ticks without it (firing ticks not
//! counted: a fight is not being stuck) asks for a replan, a second
//! window skips the waypoint with a note. [`HARD`] windows of ticks
//! without progress, firing or not, skip it too. Ticks in a cutscene
//! count towards none of them: the scripts hold the player.

use std::collections::VecDeque;

use agent::campaign_route::{Resolved, VolumeBox};
use agent_proto::player_bot::RouteStatus;

/// Getting this much nearer than ever (world units) is progress.
pub const PROGRESS: f32 = 0.5;
/// A point waypoint is reached this far above or below it, at most.
pub const Z_BAND: f32 = 2.5;
/// Windows without progress, fighting or not, before a skip.
pub const HARD: u32 = 6;
/// Notes kept.
pub const NOTES: usize = 16;

/// One sample of a living unit. The script volume test takes the world
/// bounding centre, while point destinations use the unit origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub origin: [f32; 3],
    pub centre: [f32; 3],
}

/// One waypoint.
#[derive(Clone, Debug, PartialEq)]
pub struct Leg {
    pub label: String,
    /// Where the brain walks: the point, the flag, or the middle of a
    /// trigger volume's floor.
    pub goal: [f32; 3],
    pub volume: Option<VolumeBox>,
}

impl Leg {
    pub fn from_resolved(r: Resolved) -> Leg {
        Leg {
            goal: r.volume.map_or(r.at, |b| b.floor()),
            label: r.label,
            volume: r.volume,
        }
    }
}

/// What the brain is told this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command {
    /// Its goal: `None` once the route is done (it plays free).
    pub goal: Option<[f32; 3]>,
    /// Drop its planned routes and plan the goal afresh.
    pub replan: bool,
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The route and how far along it is.
#[derive(Clone, Debug)]
pub struct Route {
    legs: Vec<Leg>,
    /// A single destination hands back control and must actually be
    /// reached, even when the next floor is within the usual Z band.
    pub(super) direct: bool,
    looped: bool,
    within: f32,
    /// Ticks without progress before a replan; twice that, a skip.
    window: u32,
    index: usize,
    reached: u32,
    skipped: u32,
    replans: u32,
    laps: u32,
    deaths: u32,
    /// Ticks without progress, firing ones left out.
    stuck: u32,
    /// Ticks without progress, all of them.
    idle: u32,
    best: Option<f32>,
    replanned: bool,
    last_reached_tick: Option<u32>,
    done: bool,
    alive: bool,
    distance: Option<f32>,
    notes: VecDeque<String>,
}

impl Route {
    /// `within`: the reach in world units; `window`: ticks without
    /// progress before a replan.
    pub fn new(legs: Vec<Leg>, looped: bool, within: f32, window: u32) -> Route {
        Route {
            done: legs.is_empty(),
            direct: false,
            legs,
            looped,
            within,
            window: window.max(1),
            index: 0,
            reached: 0,
            skipped: 0,
            replans: 0,
            laps: 0,
            deaths: 0,
            stuck: 0,
            idle: 0,
            best: None,
            replanned: false,
            last_reached_tick: None,
            alive: true,
            distance: None,
            notes: VecDeque::new(),
        }
    }

    pub fn within(&self) -> f32 {
        self.within
    }

    pub fn done(&self) -> bool {
        self.done
    }

    /// Navigation-only routes and single destinations give back the seat.
    pub(super) fn handback(&self, engage: bool) -> Option<&'static str> {
        (self.done && (self.direct || !engage)).then_some(if self.skipped == 0 {
            "arrived"
        } else {
            "stuck"
        })
    }

    fn note(&mut self, line: String) {
        if self.notes.len() == NOTES {
            self.notes.pop_front();
        }
        self.notes.push_back(line);
    }

    /// Whether `p` has reached `leg`.
    pub fn reaches(&self, leg: &Leg, position: Position) -> bool {
        if let Some(volume) = leg.volume {
            // Match hs_runtime::VolumeHost::volume_holds. Near a trigger
            // floor the origin and bounding centre can be on opposite sides.
            return volume.contains(position.centre);
        }
        let p = position.origin;
        if self.direct {
            return distance(p, leg.goal) <= self.within;
        }
        let across = ((p[0] - leg.goal[0]).powi(2) + (p[1] - leg.goal[1]).powi(2)).sqrt();
        across <= self.within && (p[2] - leg.goal[2]).abs() <= Z_BAND
    }

    /// On to the next waypoint, the current one reached at `tick` or
    /// skipped.
    fn advance(&mut self, tick: u32, reached: bool) {
        if reached {
            self.reached += 1;
            self.last_reached_tick = Some(tick);
        } else {
            self.skipped += 1;
        }
        self.index += 1;
        self.stuck = 0;
        self.idle = 0;
        self.best = None;
        self.replanned = false;
        self.distance = None;
        if self.index >= self.legs.len() {
            self.laps += 1;
            if self.looped {
                self.index = 0;
            } else {
                self.done = true;
            }
        }
    }

    /// One tick: `p`, `player.0`'s position (`None` with no living
    /// unit), `firing` whether the brain fired at the last tick,
    /// `cinematic` whether a cutscene holds the player (no stall counts).
    pub fn step(
        &mut self,
        tick: u32,
        p: Option<Position>,
        firing: bool,
        cinematic: bool,
    ) -> Command {
        if self.done {
            return Command {
                goal: None,
                replan: false,
            };
        }
        let Some(p) = p else {
            if std::mem::replace(&mut self.alive, false) {
                self.deaths += 1;
                // A new life starts the stall afresh.
                self.stuck = 0;
                self.idle = 0;
                self.best = None;
            }
            return Command {
                goal: Some(self.legs[self.index].goal),
                replan: false,
            };
        };
        self.alive = true;
        // Every waypoint reached at once, at most one lap of them.
        for _ in 0..self.legs.len() {
            if self.done || !self.reaches(&self.legs[self.index], p) {
                break;
            }
            self.advance(tick, true);
        }
        if self.done {
            return Command {
                goal: None,
                replan: false,
            };
        }
        let d = distance(p.origin, self.legs[self.index].goal);
        self.distance = Some(d);
        if self.best.is_none_or(|b| d < b - PROGRESS) {
            self.best = Some(d);
            self.stuck = 0;
            self.idle = 0;
            self.replanned = false;
        } else if !cinematic {
            self.idle += 1;
            if !firing {
                self.stuck += 1;
            }
        }
        let mut replan = false;
        if self.stuck >= 2 * self.window || self.idle >= HARD * self.window {
            let line = format!(
                "tick {tick}: skipped {} ({}), {d:.1} from it after {} ticks without getting nearer",
                self.index, self.legs[self.index].label, self.idle
            );
            self.note(line);
            self.advance(tick, false);
            if self.done {
                return Command {
                    goal: None,
                    replan: false,
                };
            }
            // The next goal is new: its route is planned anyway.
        } else if self.stuck >= self.window && !self.replanned {
            self.replanned = true;
            self.replans += 1;
            replan = true;
            let line = format!(
                "tick {tick}: replanned to {} ({}), {d:.1} from it",
                self.index, self.legs[self.index].label
            );
            self.note(line);
        }
        Command {
            goal: Some(self.legs[self.index].goal),
            replan,
        }
    }

    /// The route as replies give it.
    pub fn status(&self) -> RouteStatus {
        let leg = (!self.done).then(|| &self.legs[self.index]);
        RouteStatus {
            index: if self.done {
                self.legs.len() as u32
            } else {
                self.index as u32
            },
            reached: self.reached,
            total: self.legs.len() as u32,
            stuck_ticks: self.stuck,
            last_reached_tick: self.last_reached_tick,
            skipped: self.skipped,
            replans: self.replans,
            laps: self.laps,
            deaths: self.deaths,
            done: self.done,
            target: leg.map(|l| l.label.clone()),
            at: leg.map(|l| l.goal),
            distance: self.distance,
            notes: self.notes.iter().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests;
