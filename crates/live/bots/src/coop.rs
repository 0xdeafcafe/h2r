//! Clankers in a co-op campaign
//! (docs/live/coop/live-coop-clankers.md, "The assist brain").
//!
//! A co-op Clanker assists the people and does not clear the level for
//! them: it holds a formation place of its own around the nearest
//! person — not on top of them — stays inside the campaign's gather
//! leash so the engine's own gather almost never has to fetch it,
//! leaves a person's fight to them, and leaves the power pickups
//! nearer a person than itself. A working gun is always free to take:
//! a Clanker that cannot shoot assists nobody.
//!
//! The campaign's AI goes through the Firefight actor path
//! ([`crate::firefight`]): actors are enemies, a squadmate never is.
//! This module is the goal, the deferral and the courtesy; the game
//! side sets the [`Context`] when a co-op campaign runs with Clankers.

use std::sync::Arc;

use crate::arms::Pickup;
use crate::brain::{Me, Perception, Seen, Vec3};
use crate::name_profile::Weights;
use crate::objective::Goal;

/// The gather leash of a co-op campaign: `coop_players::LEASH`, which
/// the game side passes in [`Context::leash`] (this crate cannot read
/// the game crate's).
pub const LEASH: f32 = 8.0;
/// The nearest a formation place stands to the person it screens: the
/// Oddball escorts' screen distance (docs/live/bots, "Objectives").
pub const SCREEN: f32 = 3.5;
/// A person this near an enemy has a claim on it.
pub const CLAIM: f32 = 6.0;
/// An enemy this near the bot is its own fight whatever anyone claims.
pub const MINE: f32 = 4.0;
/// A power pickup this much nearer a person than the bot is theirs.
pub const COURTESY: f32 = 4.0;
/// A hurt bot falls back this far into its formation place.
pub const FALLBACK_RADIUS: f32 = 2.5;

/// The co-op campaign as the game describes it to the bots. The co-op
/// glue fills it and each Clanker's mind holds it ([`Mind::set_coop`]);
/// `None` outside a co-op campaign, and a mind with no people to assist
/// is free as in Slayer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    /// The player slots that are people: the squad the Clankers assist.
    /// A Clanker's own slot is not among them.
    pub humans: Vec<u32>,
    /// The campaign's gather leash in world units (coop_players::LEASH).
    pub leash: f32,
}

/// The name's co-op numbers, as Firefight's are (crate::firefight).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traits {
    /// The formation's hold radius around the person: the leash, ranged
    /// wider by an aggressive name.
    pub hold: f32,
    /// Falls back to its formation place under this vitality (shield,
    /// at most 1, plus health): higher with the name's retreat.
    pub hurt: f32,
    /// A person's claim on an enemy reaches this many units beyond
    /// their distance to it: an aggressive name needs the person much
    /// closer before it stands down.
    pub defer: f32,
}

impl Traits {
    pub fn of(weights: Option<Weights>) -> Traits {
        let (aggression, retreat) = weights.map_or((0.5, 0.5), |w| (w.aggression, w.retreat));
        Traits {
            hold: LEASH * (0.7 + 0.4 * (1.0 - aggression)),
            hurt: 0.4 + 0.6 * retreat,
            defer: 2.0 + 4.0 * aggression,
        }
    }
}

fn dist(a: Vec3, b: Vec3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The co-op part of a Clanker's mind: the campaign and whether it is
/// on its way back to formation.
#[derive(Clone, Debug)]
pub struct State {
    pub(crate) ctx: Option<Arc<Context>>,
    /// Its own angle around the person it screens, from the mind's
    /// seed: the golden-ratio sequence spreads the squad without the
    /// bots knowing each other's slots.
    fan: f32,
    /// Walking back inside the hold radius: outside the formation it
    /// is not free again until there.
    returning: bool,
}

impl State {
    pub fn new(seed: u64) -> State {
        State {
            ctx: None,
            fan: std::f32::consts::TAU * ((seed % 0x10_0000) as f32 * 0.61803398875),
            returning: false,
        }
    }

    pub fn set(&mut self, ctx: Option<Arc<Context>>) {
        if ctx.is_none() {
            self.returning = false;
        }
        self.ctx = ctx;
    }

    pub fn context(&self) -> Option<&Context> {
        self.ctx.as_deref()
    }

    pub(crate) fn release(&mut self) {
        self.returning = false;
    }

    /// The people in `p`, as perceived ([`Context::humans`]).
    fn humans<'a>(&self, p: &'a Perception) -> Vec<&'a Seen> {
        let Some(ctx) = self.ctx.as_deref() else {
            return Vec::new();
        };
        p.others
            .iter()
            .filter(|o| ctx.humans.contains(&o.id) && !crate::firefight::is_actor(o.id))
            .collect()
    }

    /// The person this Clanker screens: the nearest of
    /// [`Context::humans`]. `None` when it sees no people.
    fn anchor(&self, p: &Perception, me: &Me) -> Option<Seen> {
        self.humans(p)
            .into_iter()
            .min_by(|a, b| dist(a.position, me.position).total_cmp(&dist(b.position, me.position)))
            .copied()
    }

    /// This Clanker's formation place: `radius` out from the person at
    /// its own angle, so a squad fans around them instead of standing
    /// on them.
    fn stand(&self, person: Vec3, radius: f32) -> Vec3 {
        [
            person[0] + self.fan.cos() * radius,
            person[1] + self.fan.sin() * radius,
            person[2],
        ]
    }

    /// The goal co-op asks this tick, `None` when the Clanker is free
    /// to play as it would (in formation, inside the leash), or outside
    /// a co-op campaign:
    ///
    /// - hurt (under [`Traits::hurt`]): fall back into its formation
    ///   place ([`FALLBACK_RADIUS`]);
    /// - inside [`Traits::hold`] of the person: free (it fights, takes
    ///   working guns, roams within the leash);
    /// - otherwise: hold its formation place. Once outside it walks
    ///   back in before it is free again.
    pub fn plan(&mut self, p: &Perception, me: &Me, weights: Option<Weights>) -> Option<Goal> {
        let ctx = self.ctx.as_deref()?;
        let person = self.anchor(p, me)?;
        let traits = Traits::of(weights);
        // However wide a name ranges, the gather leash caps it: a bot
        // the engine has to fetch back is a bot that left.
        let hold = traits
            .hold
            .min(if ctx.leash > 0.0 { ctx.leash } else { LEASH });
        let stand = self.stand(person.position, SCREEN + (hold - SCREEN) / 2.0);
        if me.shield.min(1.0) + me.health < traits.hurt {
            self.returning = true;
            return Some(Goal::Hold(stand, FALLBACK_RADIUS));
        }
        if dist(me.position, person.position) <= hold {
            self.returning = false;
            return None;
        }
        self.returning = true;
        Some(Goal::Hold(stand, FALLBACK_RADIUS))
    }

    /// Whether the bot leaves the enemy `o` to the person it would
    /// finish it for: `o` is a person's nearest enemy, that person is
    /// within [`CLAIM`] of it, the bot is not within [`MINE`], and the
    /// bot is farther from `o` than that person by [`Traits::defer`].
    /// A bot never defers on its own close fight, whatever the name.
    pub fn defers(&self, o: &Seen, p: &Perception, me: &Me, weights: Option<Weights>) -> bool {
        if self.ctx.is_none() {
            return false;
        }
        let mine = dist(me.position, o.position);
        if mine < MINE || !crate::firefight::is_actor(o.id) {
            return false;
        }
        let margin = Traits::of(weights).defer;
        self.humans(p).iter().any(|h| {
            let theirs = dist(h.position, o.position);
            theirs < CLAIM && theirs + margin < mine && nearest_actor(p, h.position) == Some(o.id)
        })
    }

    /// Whether the bot leaves the pickup `pk` for a person: only a
    /// power weapon or powerup (a working ordinary gun is always free
    /// to take), and a person nearer it than the bot by [`COURTESY`].
    /// The cool shit is the person's.
    pub fn leaves(&self, pk: &Pickup, p: &Perception, me: &Me) -> bool {
        // A power weapon rates 4 and up; a dry one rates nothing and is
        // nobody's prize.
        if pk.gun.rating() < 4 || self.ctx.is_none() {
            return false;
        }
        let mine = dist(me.position, pk.position);
        self.humans(p)
            .iter()
            .any(|h| dist(h.position, pk.position) + COURTESY < mine)
    }
}

/// The nearest actor to `at` in `p`, the one a person there fights.
fn nearest_actor(p: &Perception, at: Vec3) -> Option<u32> {
    p.others
        .iter()
        .filter(|o| crate::firefight::is_actor(o.id))
        .min_by(|a, b| dist(a.position, at).total_cmp(&dist(b.position, at)))
        .map(|o| o.id)
}

#[cfg(test)]
mod tests;
