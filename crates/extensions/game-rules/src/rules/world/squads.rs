//! A script's own squads on the host: `place_squad`, `spawn_squad`,
//! `order_squad`, `hunt`, `erase_squad`, `squad_alive` and `on squad_dead`
//! (docs/formats/rules/rules-engine-host.md, "Squads"). `drop_squad` brings
//! one by ship ([`super::drop_ships`]).
//!
//! ```text
//!  a squad value   0 .. 15                 16 .. 31
//!  what it is      the kit's ff_slot_NN    the level's own, by its name
//!  comes out by    place_squad, drop_squad spawn_squad
//! ```
//!
//! The map's Firefight kit holds what a match places a squad from: the 16
//! slots (`ff_slot_NN`), the classes and their characters, the zones and the
//! orders. `crate::firefight::guest` makes the engine calls; Firefight's own
//! director never runs in a match of a script, so every slot is the
//! script's. A map with no kit does not start a script that places one of
//! its squads ([`problems`]).
//!
//! The level's own squads need no kit: `level_squad` names one, and
//! [`Squads::learn`] gives each a number the first time a program names it,
//! which it keeps for the match, so a program swapped in finds the same
//! squad under it.
//!
//! A client is sent every living actor by the actor channel
//! (`crate::actor_net::host`), whoever placed it, and a machine that joins
//! in the middle gets the whole set at once. The channel holds
//! [`MAX_ACTORS`], so a placement past that is refused.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use ::actor_net::wire::MAX_ACTORS;
use ::firefight::director::SQUAD_SLOTS;
use ::rules::caps::id;
use ::rules::ir::{Event, Ir, Op};
use ::rules::ty::{MAX_LEVEL_SQUADS, SQUADS};
use ::rules::vm::{Arg, Call as VmCall};
use guest_layout::GuestMemory;
use guest_layout::entry::Cx;

use crate::actor_net::squads::{Placement, SquadOp};
use crate::firefight::guest::{self as kit, Encounters, KitLayout};
use crate::firefight::runtime::read_players;
use crate::rules::census::Table;
use crate::rules::runtime::Call;

/// The guest calls a placement, an order and an erase make.
pub const GUEST_CALLS: &[u32] = kit::GUEST_CALLS;
/// The scratch block a placement casts its ground from.
pub const SCRATCH_SIZE: u32 = kit::GROUND_SCRATCH;

static SCRATCH: AtomicU32 = AtomicU32::new(0);

/// Keeps the guest block the ground casts use.
pub fn set_scratch(at: u32) {
    SCRATCH.store(at, Ordering::SeqCst);
}

/// What a script is told when the map has no kit.
pub const NO_KIT: &str =
    "this map has no squads to place, and the script uses them: play it on a map with a Firefight kit";

/// A squad to place at the next boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub slot: u8,
    /// The kit's class, such as `elite`.
    pub class: String,
    pub count: i32,
    /// Where the label's thing is; none when it could not be read.
    pub at: Option<[f32; 3]>,
    /// The way that thing faces, in radians from +x towards +y.
    pub facing: Option<f32>,
}

/// What is done with a squad through its place in the scenario: everything
/// for one of the level's own, and an order for any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    /// The script's number for it.
    pub slot: u8,
    /// The scenario squad; none on a map that has no such squad.
    pub squad: Option<u16>,
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Spawn,
    /// The scenario order; the name of one the map lacks.
    Order(Result<u16, String>),
    Hunt,
    Erase,
}

impl Own {
    /// The API entry's name.
    pub fn name(&self) -> &'static str {
        match self.act {
            Act::Spawn => "spawn_squad",
            Act::Order(_) => "order_squad",
            Act::Hunt => "hunt",
            Act::Erase => "erase_squad",
        }
    }
}

/// The match's squads as the runtime keeps them.
#[derive(Clone, Debug, Default)]
pub struct Squads {
    kit: Option<Arc<KitLayout>>,
    /// The level's squads and orders by name.
    level: Arc<Encounters>,
    /// The level's own squads the match's programs named, in the order of
    /// their numbers, and each one's place in the scenario.
    own: Vec<(String, Option<u16>)>,
    /// Living actors by squad value as the script was last told. None after
    /// a start or a revert, when the next look only counts them.
    seen: Option<[u16; SQUADS]>,
    /// The squads the script placed and did not remove, a bit each.
    placed: u32,
}

/// Where `name` is among `names`, ignoring case as the game's names do.
fn find<'a>(mut names: impl Iterator<Item = &'a str>, name: &str) -> Option<u16> {
    names.position(|n| n.eq_ignore_ascii_case(name)).and_then(|i| u16::try_from(i).ok())
}

impl Squads {
    /// The loaded map's squads, with none placed.
    pub fn read(m: &dyn GuestMemory) -> Self {
        Self {
            kit: kit::read_kit(m).ok().flatten().map(Arc::new),
            level: Arc::new(kit::read_encounters(m).unwrap_or_default()),
            ..Self::default()
        }
    }

    /// Gives a number to each of the level's own squads `ir` names that has
    /// none yet.
    pub fn learn(&mut self, ir: &Ir) {
        for name in ir.level_squads() {
            if self.number(name).is_none() && self.own.len() < MAX_LEVEL_SQUADS {
                let at = find(self.level.squads.iter().map(|(n, _)| n.as_str()), name);
                self.own.push((name.to_owned(), at));
            }
        }
    }

    /// The squad value of the level's squad `name`.
    pub fn number(&self, name: &str) -> Option<u8> {
        let at = self.own.iter().position(|(n, _)| n.eq_ignore_ascii_case(name))?;
        u8::try_from(SQUAD_SLOTS + at).ok()
    }

    /// The scenario squad of a squad value.
    fn index(&self, slot: u8) -> Option<u16> {
        let slot = usize::from(slot);
        match slot.checked_sub(SQUAD_SLOTS) {
            Some(own) => self.own.get(own)?.1,
            None => self.kit()?.squads[slot],
        }
    }

    fn own(&self, slot: u8, act: Act) -> Call {
        Call::OwnSquad(Own { slot, squad: self.index(slot), act })
    }

    fn erase(&self, slot: u8) -> Call {
        if usize::from(slot) < SQUAD_SLOTS { Call::EraseSquad(slot) } else { self.own(slot, Act::Erase) }
    }

    pub fn kit(&self) -> Option<&KitLayout> {
        self.kit.as_deref()
    }

    /// Living actors by squad value now.
    pub fn alive(&self, m: &dyn GuestMemory) -> [u16; SQUADS] {
        let mut out = [0u16; SQUADS];
        let at: [Option<u16>; SQUADS] = std::array::from_fn(|slot| self.index(slot as u8));
        if at.iter().any(Option::is_some) {
            let _ = sim_state::visit_ai_units(m, false, |a| {
                for (n, at) in out.iter_mut().zip(&at) {
                    if *at == Some(a.squad) {
                        *n = n.saturating_add(1);
                    }
                }
            });
        }
        out
    }

    /// Marks what the boundary's `calls` place and remove. A squad the
    /// script removed is not told to it as dead.
    pub fn boundary(&mut self, calls: &[Call]) {
        for call in calls {
            let (slot, comes) = match call {
                Call::PlaceSquad(p) | Call::DropSquad(p) => (p.slot, true),
                Call::EraseSquad(slot) => (*slot, false),
                Call::OwnSquad(Own { slot, act: Act::Spawn, .. }) => (*slot, true),
                Call::OwnSquad(Own { slot, act: Act::Erase, .. }) => (*slot, false),
                _ => continue,
            };
            if usize::from(slot) >= SQUADS {
                continue;
            }
            if comes {
                self.placed |= 1 << slot;
                continue;
            }
            self.placed &= !(1 << slot);
            if let Some(seen) = &mut self.seen {
                seen[usize::from(slot)] = 0;
            }
        }
    }

    /// The slots whose last actor died since the last look, in order.
    pub fn died(&mut self, m: &dyn GuestMemory) -> Vec<u8> {
        if self.kit.is_none() && self.own.is_empty() {
            return Vec::new();
        }
        let now = self.alive(m);
        let Some(before) = self.seen.replace(now) else {
            return Vec::new();
        };
        (0..SQUADS).filter(|&i| before[i] > 0 && now[i] == 0).map(|i| i as u8).collect()
    }

    /// The state was put back to an earlier one: what stood there is not
    /// what was last seen here.
    pub fn reverted(&mut self) {
        self.seen = None;
    }

    /// One erase for each squad the script has out, for a new round and for
    /// a script that stops: its squads go with it.
    pub fn take_out(&mut self) -> Vec<Call> {
        let seen = self.seen.take().unwrap_or_default();
        let placed = std::mem::take(&mut self.placed);
        (0..SQUADS as u8)
            .filter(|&slot| placed & (1 << slot) != 0 || seen[usize::from(slot)] > 0)
            .map(|slot| self.erase(slot))
            .collect()
    }
}

/// Whether the script places, orders, counts or hears of squads.
pub fn uses(ir: &Ir) -> bool {
    let entries = [
        id::PLACE_SQUAD,
        id::DROP_SQUAD,
        id::SPAWN_SQUAD,
        id::ORDER_SQUAD,
        id::HUNT,
        id::ERASE_SQUAD,
        id::SQUAD_ALIVE,
    ];
    ir.handlers.iter().any(|h| h.event == Event::SquadDead) || calls(ir, &entries)
}

fn calls(ir: &Ir, entries: &[u16]) -> bool {
    let mut ops = ir.handlers.iter().flat_map(|h| &h.code);
    ops.any(|op| matches!(op, Op::Call { entry, .. } if entries.contains(entry)))
}

/// What the map lacks of the script's squads: each squad and order of the
/// level it names, a kit, each class it names by its text, and the ship of
/// each it drops. A class that comes from a table is looked up when it is
/// placed, and refused there by its name.
pub fn problems(ir: &Ir, squads: &Squads) -> Vec<String> {
    if !uses(ir) {
        return Vec::new();
    }
    let own = ir.level_squads();
    let mut out = level_problems(ir, &own, &squads.level);
    // With no squad of the level named, every squad value is a kit's slot.
    let kits = own.is_empty() || calls(ir, &[id::PLACE_SQUAD, id::DROP_SQUAD]);
    let Some(kit) = squads.kit() else {
        out.extend(kits.then(|| NO_KIT.to_owned()));
        return out;
    };
    let named = |entries: &[u16]| {
        let mut classes = ir.texts(entries, 1);
        classes.sort_unstable();
        classes
    };
    let lacking = named(&[id::PLACE_SQUAD, id::DROP_SQUAD])
        .into_iter()
        .filter(|c| row(kit, c).is_none())
        .map(|c| format!("{}; the script places \"{c}\"", has(kit)));
    out.extend(lacking);
    out.extend(super::drop_ships::problems(&named(&[id::DROP_SQUAD]), kit));
    out
}

fn level_problems(ir: &Ir, own: &[&str], level: &Encounters) -> Vec<String> {
    let mut out = Vec::new();
    if own.len() > MAX_LEVEL_SQUADS {
        out.push(format!("the script names {} of the level's squads, and {MAX_LEVEL_SQUADS} is the most", own.len()));
    }
    for name in own {
        match find(level.squads.iter().map(|(n, _)| n.as_str()), name) {
            None => out.push(format!("this map has no squad \"{name}\", and the script names it")),
            Some(at) if !level.squads[usize::from(at)].1 => {
                out.push(format!("the squad \"{name}\" has no starting location, so it cannot come out"));
            }
            Some(_) => {}
        }
    }
    for name in ir.texts(&[id::ORDER_SQUAD], 1) {
        if find(level.orders.iter().map(String::as_str), name).is_none() {
            out.push(format!("this map has no order \"{name}\", and the script gives it to a squad"));
        }
    }
    out
}

pub(super) fn row(kit: &KitLayout, class: &str) -> Option<u16> {
    kit.classes.iter().find(|(name, _)| name == class).map(|&(_, row)| row)
}

pub(super) fn has(kit: &KitLayout) -> String {
    let names: Vec<&str> = kit.classes.iter().map(|(name, _)| name.as_str()).collect();
    format!("this map's squads are {}", names.join(", "))
}

/// The call an entry asks: `None` for one that names no squad or class.
/// Squads of one wave placed by one label stand at its things in turn, by
/// their slots.
pub fn plan(m: &dyn GuestMemory, table: Option<&Table>, squads: Option<&Squads>, call: &VmCall) -> Option<Call> {
    let own = |slot: u8| usize::from(slot) >= SQUAD_SLOTS;
    match (call.entry.id, call.args.as_slice()) {
        (id::SPAWN_SQUAD, [Arg::Squad(slot)]) => Some(squads?.own(*slot, Act::Spawn)),
        (id::ORDER_SQUAD, [Arg::Squad(slot), Arg::Text(name)]) => {
            let squads = squads?;
            let order = find(squads.level.orders.iter().map(String::as_str), name);
            Some(squads.own(*slot, Act::Order(order.ok_or_else(|| name.clone()))))
        }
        (id::HUNT, [Arg::Squad(slot)]) if own(*slot) => Some(squads?.own(*slot, Act::Hunt)),
        (id::ERASE_SQUAD, [Arg::Squad(slot)]) if own(*slot) => Some(squads?.own(*slot, Act::Erase)),
        (
            entry @ (id::PLACE_SQUAD | id::DROP_SQUAD),
            [Arg::Squad(slot), Arg::Class(Some(class)), Arg::Int(count), Arg::Label(label)],
        ) => {
            let things = table.map_or_else(Vec::new, |t| t.labelled(label));
            let thing = (!things.is_empty()).then(|| things[usize::from(*slot) % things.len()].object);
            let place = Place {
                slot: *slot,
                class: class.clone(),
                count: *count,
                at: thing.and_then(|o| super::objects::position(m, table, o)),
                facing: thing.and_then(|o| super::objects::yaw(m, o)),
            };
            Some(if entry == id::DROP_SQUAD { Call::DropSquad(place) } else { Call::PlaceSquad(place) })
        }
        (id::HUNT, [Arg::Squad(slot)]) => Some(Call::Hunt(*slot)),
        (id::ERASE_SQUAD, [Arg::Squad(slot)]) => Some(Call::EraseSquad(*slot)),
        _ => None,
    }
}

fn guest_kit(cx: &Cx) -> anyhow::Result<KitLayout> {
    cx.read(|m| kit::read_kit(m)).map_err(kit::guest)?.ok_or_else(|| anyhow::anyhow!(NO_KIT))
}

/// The kit zone nearest `at`, which gives the squad its firing positions;
/// none on a kit with no zone.
fn zone_at(kit: &KitLayout, at: [f32; 3]) -> u8 {
    let from = |p: [f32; 3]| (0..3).map(|i| (p[i] - at[i]).powi(2)).sum::<f32>();
    kit.zones
        .iter()
        .enumerate()
        .filter(|(_, z)| !z.starts.is_empty())
        .min_by(|(_, a), (_, b)| from(a.point).total_cmp(&from(b.point)))
        .and_then(|(i, _)| u8::try_from(i).ok())
        .unwrap_or(::firefight::NO_ZONE)
}

/// A squad the match can hold, as the kit's calls take it.
pub(super) struct Ready {
    pub kit: KitLayout,
    pub placement: Placement,
    pub spot: ::firefight::Spot,
    /// The guest block its ground casts use.
    pub scratch: u32,
}

/// Places a squad on foot around its place, on a team no player holds.
pub async fn place(cx: &Cx, p: &Place) -> anyhow::Result<()> {
    let r = ready(cx, p)?;
    kit::place_squad_around(cx, &r.kit, r.placement, r.spot, r.scratch).await
}

/// Checks a squad against the map and the match, on a team no player holds,
/// and switches the match's AI on for it.
pub(super) fn ready(cx: &Cx, p: &Place) -> anyhow::Result<Ready> {
    let scratch = Some(SCRATCH.load(Ordering::SeqCst))
        .filter(|&a| a != 0)
        .ok_or_else(|| anyhow::anyhow!("the squads' scratch memory is not set"))?;
    let kit = guest_kit(cx)?;
    let character = row(&kit, &p.class).ok_or_else(|| anyhow::anyhow!("{}, not \"{}\"", has(&kit), p.class))?;
    let at = p.at.ok_or_else(|| anyhow::anyhow!("the place of squad {} has no position", p.slot))?;
    let count = u16::try_from(p.count).unwrap_or(0);
    room(cx, count)?;
    let (team, held) = free_team(cx, kit.team)?;
    let joins = kit.placement_team(character, team)?;
    anyhow::ensure!(!held.contains(&joins), "\"{}\" are on team {joins}, which a player is on", p.class);
    let spot = ::firefight::Spot::from_world(at, None, p.facing)?;
    let placement = Placement {
        slot: p.slot,
        character,
        count,
        zone: zone_at(&kit, at),
        team,
        weapon_tier: 0,
        at: Some(spot),
    };
    SquadOp::Place(placement).check(SQUAD_SLOTS).map_err(|e| anyhow::anyhow!("{e}"))?;
    // Retail leaves a match's AI off: a kit map has it ready, and the first
    // squad switches it on.
    cx.write(|m| kit::switch_ai_on(m)).map_err(kit::guest)?;
    Ok(Ready { kit, placement, spot, scratch })
}

/// That the match can hold `count` more actors.
fn room(cx: &Cx, count: u16) -> anyhow::Result<()> {
    let mut alive = 0usize;
    cx.read(|m| sim_state::visit_ai_units(m, false, |a| alive += usize::from(a.squad != u16::MAX)))
        .map_err(|e| anyhow::anyhow!("the actor pool faulted: {e:?}"))?;
    anyhow::ensure!(
        alive + usize::from(count) <= MAX_ACTORS,
        "{alive} are alive and {count} more is over the {MAX_ACTORS} a match sends its players"
    );
    Ok(())
}

/// `wanted`, or another team when a player is on it; and the teams players
/// are on.
fn free_team(cx: &Cx, wanted: u8) -> anyhow::Result<(u8, BTreeSet<u8>)> {
    let held: BTreeSet<u8> = cx
        .read(|m| read_players(m))
        .map_err(kit::guest)?
        .into_iter()
        .map(|(p, _)| p.team)
        .collect();
    let team = crate::firefight::host::actor_team(1, wanted, &held)
        .map_err(|_| anyhow::anyhow!("every team is a player's, so the squad has none to be on"))?;
    Ok((team, held))
}

/// Does what [`plan`] made of a call on a squad by its place in the
/// scenario.
pub async fn act(cx: &Cx, own: &Own) -> anyhow::Result<()> {
    let squad = own.squad.ok_or_else(|| anyhow::anyhow!("this map has no squad {}", own.slot))?;
    match &own.act {
        Act::Spawn if usize::from(own.slot) < SQUAD_SLOTS => {
            anyhow::bail!("squad {} is the Firefight kit's: place it with place_squad", own.slot)
        }
        Act::Spawn => spawn(cx, squad).await,
        Act::Order(Ok(order)) => kit::give_order(cx, squad, *order).await,
        Act::Order(Err(name)) => anyhow::bail!("this map has no order \"{name}\""),
        Act::Hunt => kit::see_players(cx, squad).await,
        Act::Erase => kit::erase(cx, squad).await,
    }
}

/// Brings a squad out as the level places it, on its own team unless a
/// player is on that one.
async fn spawn(cx: &Cx, squad: u16) -> anyhow::Result<()> {
    let level = cx.read(|m| kit::authored(m, squad)).map_err(kit::guest)?;
    anyhow::ensure!(level.count > 0, "the level places none of this squad on Normal");
    room(cx, level.count)?;
    for row in &level.characters {
        cx.read(|m| kit::character_ready(m, *row))?;
    }
    let (team, _) = free_team(cx, level.team)?;
    cx.write(|m| kit::switch_ai_on(m)).map_err(kit::guest)?;
    kit::place_authored(cx, squad, level.count, team).await
}

/// Sends a squad at the players.
pub async fn hunt(cx: &Cx, slot: u8) -> anyhow::Result<()> {
    kit::hunt(cx, &guest_kit(cx)?, slot, 0).await
}

/// Removes a squad: its actors, living and dead.
pub async fn erase(cx: &Cx, slot: u8) -> anyhow::Result<()> {
    kit::erase_squad(cx, &guest_kit(cx)?, slot).await
}
