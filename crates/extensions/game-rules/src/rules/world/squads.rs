//! A script's own squads on the host: `place_squad`, `hunt`, `erase_squad`,
//! `squad_alive` and `on squad_dead` (docs/formats/rules/rules-engine-host.md,
//! "Squads"). `drop_squad` brings one by ship ([`super::drop_ships`]).
//!
//! The map's Firefight kit holds what a match places a squad from: the 16
//! slots (`ff_slot_NN`), the classes and their characters, the zones and the
//! orders. `crate::firefight::guest` makes the engine calls; Firefight's own
//! director never runs in a match of a script, so every slot is the
//! script's. A map with no kit has no squads and does not start a script
//! that uses them ([`problems`]).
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
use ::rules::ir::{Event, Handler, Ir, Op};
use ::rules::vm::{Arg, Call as VmCall};
use guest_layout::GuestMemory;
use guest_layout::entry::Cx;

use crate::actor_net::squads::{Placement, SquadOp};
use crate::firefight::guest::{self as kit, KitLayout};
use crate::firefight::runtime::{read_actors, read_players};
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

/// The match's squads as the runtime keeps them.
#[derive(Clone, Debug, Default)]
pub struct Squads {
    kit: Option<Arc<KitLayout>>,
    /// Living actors by slot as the script was last told. None after a
    /// start or a revert, when the next look only counts them.
    seen: Option<[u16; SQUAD_SLOTS]>,
    /// The slots the script placed and did not remove, a bit each.
    placed: u16,
}

impl Squads {
    /// The loaded map's kit, with no squad placed.
    pub fn read(m: &dyn GuestMemory) -> Self {
        Self { kit: kit::read_kit(m).ok().flatten().map(Arc::new), seen: None, placed: 0 }
    }

    pub fn kit(&self) -> Option<&KitLayout> {
        self.kit.as_deref()
    }

    /// Living actors by slot now; all 0 on a map with no kit.
    pub fn alive(&self, m: &dyn GuestMemory) -> [u16; SQUAD_SLOTS] {
        self.kit().map_or([0; SQUAD_SLOTS], |kit| read_actors(m, kit))
    }

    /// Marks what the boundary's `calls` place and remove. A squad the
    /// script removed is not told to it as dead.
    pub fn boundary(&mut self, calls: &[Call]) {
        for call in calls {
            match call {
                Call::PlaceSquad(p) | Call::DropSquad(p) if p.slot < 16 => self.placed |= 1 << p.slot,
                Call::EraseSquad(slot) if *slot < 16 => {
                    self.placed &= !(1 << slot);
                    if let Some(seen) = &mut self.seen {
                        seen[usize::from(*slot)] = 0;
                    }
                }
                _ => {}
            }
        }
    }

    /// The slots whose last actor died since the last look, in order.
    pub fn died(&mut self, m: &dyn GuestMemory) -> Vec<u8> {
        if self.kit.is_none() {
            return Vec::new();
        }
        let now = self.alive(m);
        let Some(before) = self.seen.replace(now) else {
            return Vec::new();
        };
        (0..SQUAD_SLOTS).filter(|&i| before[i] > 0 && now[i] == 0).map(|i| i as u8).collect()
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
        (0..SQUAD_SLOTS as u8)
            .filter(|&slot| placed & (1 << slot) != 0 || seen[usize::from(slot)] > 0)
            .map(Call::EraseSquad)
            .collect()
    }
}

/// Whether the script places, orders, counts or hears of squads.
pub fn uses(ir: &Ir) -> bool {
    let entries = [id::PLACE_SQUAD, id::DROP_SQUAD, id::HUNT, id::ERASE_SQUAD, id::SQUAD_ALIVE];
    ir.handlers.iter().any(|h| {
        h.event == Event::SquadDead
            || h.code.iter().any(|op| matches!(op, Op::Call { entry, .. } if entries.contains(entry)))
    })
}

/// What the map lacks of the script's squads: a kit, each class it names by
/// its text, and the ship of each it drops. A class that comes from a table
/// is looked up when it is placed, and refused there by its name.
pub fn problems(ir: &Ir, kit: Option<&KitLayout>) -> Vec<String> {
    if !uses(ir) {
        return Vec::new();
    }
    let Some(kit) = kit else {
        return vec![NO_KIT.into()];
    };
    let named = |entries: &[u16]| {
        let mut classes: Vec<&str> = ir.handlers.iter().flat_map(|h| classes(ir, h, entries)).collect();
        classes.sort_unstable();
        classes.dedup();
        classes
    };
    let lacking = named(&[id::PLACE_SQUAD, id::DROP_SQUAD])
        .into_iter()
        .filter(|c| row(kit, c).is_none())
        .map(|c| format!("{}; the script places \"{c}\"", has(kit)));
    lacking.chain(super::drop_ships::problems(&named(&[id::DROP_SQUAD]), kit)).collect()
}

/// The classes a handler's calls of `entries` name by their text.
fn classes<'a>(ir: &'a Ir, h: &'a Handler, entries: &[u16]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for (at, op) in h.code.iter().enumerate() {
        let Op::Call { entry, args, .. } = op else { continue };
        if !entries.contains(entry) {
            continue;
        }
        let Some(class) = args.get(1) else { continue };
        let set = h.code[..at].iter().rev().find(|op| match op {
            Op::Const { dst, .. } | Op::Move { dst, .. } | Op::TableRead { dst, .. } | Op::Load { dst, .. } => {
                dst == class
            }
            _ => false,
        });
        if let Some(Op::Const { value, .. }) = set
            && let Some(text) = usize::try_from(*value).ok().and_then(|i| ir.strings.get(i))
        {
            out.push(text.as_str());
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
pub fn plan(m: &dyn GuestMemory, table: Option<&Table>, call: &VmCall) -> Option<Call> {
    match (call.entry.id, call.args.as_slice()) {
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
    let alive: u16 = cx.read(|m| read_actors(m, &kit)).iter().sum();
    anyhow::ensure!(
        usize::from(alive) + usize::from(count) <= MAX_ACTORS,
        "{alive} are alive and {count} more is over the {MAX_ACTORS} a match sends its players"
    );
    let held: BTreeSet<u8> = cx
        .read(|m| read_players(m))
        .map_err(kit::guest)?
        .into_iter()
        .map(|(p, _)| p.team)
        .collect();
    let team = crate::firefight::host::actor_team(1, kit.team, &held)
        .map_err(|_| anyhow::anyhow!("every team is a player's, so the squad has none to be on"))?;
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

/// Sends a squad at the players.
pub async fn hunt(cx: &Cx, slot: u8) -> anyhow::Result<()> {
    kit::hunt(cx, &guest_kit(cx)?, slot, 0).await
}

/// Removes a squad: its actors, living and dead.
pub async fn erase(cx: &Cx, slot: u8) -> anyhow::Result<()> {
    kit::erase_squad(cx, &guest_kit(cx)?, slot).await
}
