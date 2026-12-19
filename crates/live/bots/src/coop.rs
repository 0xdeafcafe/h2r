//! Clankers in a co-op campaign
//! (docs/live/coop/live-coop-clankers.md, "The assist brain").
//!
//! A co-op Clanker assists the people and does not clear the level for
//! them: it holds a formation place of its own around the nearest
//! person (not on top of them), stays inside the campaign's gather
//! leash so the engine's own gather almost never has to fetch it,
//! leaves a person's fight to them, and leaves the power pickups
//! nearer a person than itself. A working gun is always free to take:
//! a Clanker that cannot shoot assists nobody.
//!
//! The campaign's AI goes through the Firefight actor path
//! ([`crate::firefight::read_actors`]), the actors on a team the engine
//! counts friendly to the players left out ([`read_enemies`]): a squad of
//! Marines beside the people is never a target. This module is the
//! campaign as the brains hold it ([`set_context`]), what they see of it,
//! the goal, the deferral and the courtesy; the game side sets the
//! [`Context`] when a co-op campaign runs with Clankers.

use std::sync::{Arc, RwLock};

use guest_layout::memory::{GuestMemory, MemFault};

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

static CONTEXT: RwLock<Option<Arc<Context>>> = RwLock::new(None);

/// Sets the running co-op campaign, or `None` when none runs.
pub fn set_context(ctx: Option<Context>) {
    *CONTEXT.write().unwrap_or_else(|e| e.into_inner()) = ctx.map(Arc::new);
}

/// The running co-op campaign ([`set_context`]).
pub fn current() -> Option<Arc<Context>> {
    CONTEXT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The keys (`guest::player_key`) of the campaign seats brains play alone
/// (`player.bot` on a local seat in a campaign level,
/// docs/extensions/agent/agent-api-sim.md, "`player.bot`"): no co-op
/// session, no people to assist.
static SOLO: RwLock<Vec<[u8; 6]>> = RwLock::new(Vec::new());

/// Sets the campaign seats brains play alone; an empty list for none.
pub fn set_solo(seats: &[[u8; 6]]) {
    let mut s = SOLO.write().unwrap_or_else(|e| e.into_inner());
    if s.as_slice() != seats {
        s.clear();
        s.extend_from_slice(seats);
    }
}

/// [`set_solo`]'s seats.
pub fn solo() -> Vec<[u8; 6]> {
    SOLO.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn is_solo(machine: [u8; 6]) -> bool {
    SOLO.read().unwrap_or_else(|e| e.into_inner()).contains(&machine)
}

/// Whether the brains read a campaign game as they read a multiplayer
/// one: a co-op campaign runs ([`current`]) or a seat is played alone
/// ([`solo`]).
pub fn campaign_reads() -> bool {
    current().is_some() || !SOLO.read().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// The campaign as the brain on `machine` holds it: the co-op one, else
/// for the seat played alone an empty one (no people: it fights the
/// campaign's AI and plays free, as in Slayer).
pub fn context_for(machine: [u8; 6]) -> Option<Arc<Context>> {
    // Asked by every brain every tick: one empty context, shared.
    static ALONE: std::sync::LazyLock<Arc<Context>> = std::sync::LazyLock::new(|| {
        Arc::new(Context {
            humans: Vec::new(),
            leash: 0.0,
        })
    });
    current().or_else(|| is_solo(machine).then(|| Arc::clone(&ALONE)))
}

/// The players' team in the engine's team relations, the one the AI and
/// the Assassins skull ask of (`guest_layout::global::TEAM_RELATIONS`).
pub const PLAYER_TEAM: i16 = 1;
/// Where the team relations sit in the block the global points at.
const RELATIONS: u32 = 0xc4;
/// A row of the relations: this many teams.
const TEAMS: i16 = 16;

/// Whether the engine counts teams `a` and `b` friendly to each other:
/// the same team always, else either way round of its relations (bit
/// `a * 16 + b`, read as `0xbfe60` reads it). A team outside the table,
/// or no block, is friendly to nobody.
pub fn friendly(m: &dyn GuestMemory, a: i16, b: i16) -> Result<bool, MemFault> {
    if a == b {
        return Ok(true);
    }
    if !(0..TEAMS).contains(&a) || !(0..TEAMS).contains(&b) {
        return Ok(false);
    }
    let block = m.u32(guest_layout::global::TEAM_RELATIONS.base)?;
    if block == 0 || block == u32::MAX {
        return Ok(false);
    }
    let set = block.wrapping_add(RELATIONS);
    let bit = |i: i32| -> Result<bool, MemFault> {
        let word = m.u32(set.wrapping_add(4 * (i as u32 >> 5)))?;
        Ok(word & (1 << (i & 31)) != 0)
    };
    let (a, b) = (i32::from(a), i32::from(b));
    Ok(bit(a * 16 + b)? || bit(b * 16 + a)?)
}

/// Appends the campaign's hostile actors to `out`, as
/// [`crate::firefight::read_actors`] reads them, leaving out the ones on
/// a team the engine counts friendly to the players ([`friendly`]): a
/// squad of Marines fighting beside the people is never a target.
pub fn read_enemies(m: &dyn GuestMemory, out: &mut Vec<Seen>) -> Result<(), MemFault> {
    let mut friends = [false; TEAMS as usize];
    for (team, is) in friends.iter_mut().enumerate() {
        *is = friendly(m, PLAYER_TEAM, team as i16)?;
    }
    let first = out.len();
    crate::firefight::read_actors(m, out)?;
    let mut actors = out.split_off(first);
    actors.retain(|o| !(0..TEAMS).contains(&o.team) || !friends[o.team as usize]);
    out.extend(actors);
    Ok(())
}

/// [`read_enemies`] read once a tick for every bot (crate::tick_reads):
/// what that read left is appended, and its fault returned.
pub(crate) fn read_enemies_shared(
    m: &dyn GuestMemory,
    out: &mut Vec<Seen>,
) -> Result<(), MemFault> {
    crate::tick_reads::with(
        |r| &mut r.enemies,
        |old| crate::tick_reads::actors(old, |found| read_enemies(m, found)),
        |a| {
            out.extend_from_slice(&a.found);
            a.result
        },
    )
}

/// Puts a guest-read perception in a co-op campaign's terms before the
/// sight filter: a team game, and every player on the perceiving
/// Clanker's team `team`, the people it assists and the Clankers beside
/// it, whatever team byte the engine gave them. The actors are enemies
/// whatever theirs ([`crate::firefight::hostile`]).
pub fn normalise(p: &mut Perception, team: i16) {
    p.teams = true;
    if let Some((_, t)) = &mut p.observations.player {
        *t = team;
    }
    for o in p
        .others
        .iter_mut()
        .filter(|o| !crate::firefight::is_actor(o.id))
    {
        o.team = team;
    }
}

/// The name's co-op numbers, as Firefight's are (crate::firefight).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traits {
    /// The formation's hold radius around the person: the leash, ranged
    /// wider by an aggressive name (5.6 of it to a wholly peaceful one,
    /// the whole of it from 0.75 aggression up).
    pub hold: f32,
    /// Falls back to its formation place under this vitality (shield,
    /// at most 1, plus health): higher with the name's retreat.
    pub hurt: f32,
    /// The bot leaves a person's fight while it is this many units
    /// farther from the enemy than the person is: a peaceful name stands
    /// down from near, an aggressive one only from far.
    pub defer: f32,
}

impl Traits {
    pub fn of(weights: Option<Weights>) -> Traits {
        let (aggression, retreat) = weights.map_or((0.5, 0.5), |w| (w.aggression, w.retreat));
        Traits {
            hold: LEASH * (0.7 + 0.4 * aggression),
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
            fan: std::f32::consts::TAU * ((seed % 0x10_0000) as f32 * 0.618_034),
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
