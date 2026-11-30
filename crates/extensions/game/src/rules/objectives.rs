//! The engine's objectives as a script on the host sees and makes them
//! (docs/formats/rules/rules-engine-host.md, "Objectives"): `for each objectives`,
//! `o.carrier` (`carrier_of`), `spawn_objective`, `reset_objective`,
//! `delete` of an objective, and the `pickup` and `drop` events.
//!
//! The set and the carrier are the objective registry `E+0xc18`/`E+0xc1c`
//! (`engine::objectives`): each record's object, and the player carrying
//! it. The registry belongs to the shared game-engine code, not to any one
//! engine, so it works on the script index as on a retail carrier: the
//! weapon system attaches a carried objective and records its carrier
//! through [`OBJECTIVE_PICKUP`](points::OBJECTIVE_PICKUP) and
//! [`OBJECTIVE_DROP`](points::OBJECTIVE_DROP), which the feature observes
//! for the script's `on pickup` and `on drop`.
//!
//! - [`spawn`] makes an objective as the CTF flag spawn (`0x2422d0`,
//!   `0x242210`) and Oddball's ball spawn (`0x2bc1f0`) do: the placement
//!   `placement_data_new(tag, -1, 0)`, the place at its `+0x1c`,
//!   `object_new`, `OBJECTIVE_REGISTER(object, team)` (8, neutral, for
//!   none) and the object's enrolment for the clients, `SIM_ENROLL_OBJECT`.
//! - [`reset`] returns one to where [`spawn`] made it through the
//!   objective return the engines share, `OBJECTIVE_RETURN` (`0x15e360`,
//!   CTF's flag return `0x242b41`, Oddball's ball return `0x2bc361`): it
//!   drops the object from its carrier and moves it there. The object keeps
//!   its datum, so the script's object variables stay with it.
//! - [`delete`] of an objective unregisters it (`OBJECTIVE_UNREGISTER`)
//!   and deletes it (`OBJECT_DELETE`), as the CTF round respawn does
//!   (`0x2424c6`); of any other object it deletes it.
//!
//! The place each objective was made at is kept here ([`made_at`]), on
//! the game thread, from the spawn's call; a game's start forgets them.

use std::cell::RefCell;
use std::collections::BTreeMap;

use agent::sim::calls::addr;
use engine::objectives::{self as objs, Registered};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::{DatumHandle, GuestMemory, MemFault, points};

pub const GUEST_CALLS: &[u32] = &[
    points::OBJECTIVE_RETURN.base,
    points::OBJECTIVE_REGISTER.base,
    points::OBJECTIVE_UNREGISTER.base,
    points::SIM_ENROLL_OBJECT.base,
    addr::PLACEMENT_NEW,
    addr::OBJECT_NEW,
    addr::OBJECT_DELETE,
];

/// The team an objective is registered with when the script names none:
/// the engines' neutral team (the CTF flag spawn's team 8, `0x242378`).
pub const NEUTRAL: u32 = 8;

fn fault(e: impl Into<EntryError>) -> anyhow::Error {
    anyhow::anyhow!("{}", e.into())
}

fn read_fault(e: MemFault) -> anyhow::Error {
    anyhow::anyhow!("guest memory at {:#x} faulted", e.addr)
}

/// The registry's records; none without the engine.
pub fn records(m: &dyn GuestMemory) -> Result<Vec<Registered>, MemFault> {
    let e = m.u32(points::GAME_ENGINE.base)?;
    if e == 0 {
        return Ok(Vec::new());
    }
    objs::registered(m, e)
}

/// The objective objects (salted datums), in record order.
pub fn objects(m: &dyn GuestMemory) -> Result<Vec<u32>, MemFault> {
    Ok(records(m)?.iter().map(|r| r.object.raw()).collect())
}

/// The roster slot of the player carrying `object`, or none when it is not
/// carried or not an objective.
pub fn carrier(m: &dyn GuestMemory, object: u32) -> Result<Option<u8>, MemFault> {
    Ok(records(m)?
        .into_iter()
        .find(|r| r.object.raw() == object)
        .and_then(|r| r.player)
        .map(|p| p.index() as u8))
}

/// Whether `object` has a registry record.
pub fn registered(m: &dyn GuestMemory, object: u32) -> Result<bool, MemFault> {
    Ok(records(m)?.iter().any(|r| r.object.raw() == object))
}

thread_local! {
    /// The places the game's objectives were made at, by datum. The game
    /// thread makes every call and starts every game, so the map is that
    /// thread's.
    static MADE: RefCell<BTreeMap<u32, [f32; 3]>> = const { RefCell::new(BTreeMap::new()) };
}

/// Where [`spawn`] made `object` in this game.
pub fn made_at(object: u32) -> Option<[f32; 3]> {
    MADE.with_borrow(|m| m.get(&object).copied())
}

/// Keeps where `object` was made, as [`spawn`] does.
pub fn remember_made(object: u32, at: [f32; 3]) {
    MADE.with_borrow_mut(|m| m.insert(object, at));
}

/// A game's start: no objective of the last game is returned anywhere.
pub fn forget_made() {
    MADE.with_borrow_mut(BTreeMap::clear);
}

/// The roster slot of the player whose unit `unit` is, from the unit's
/// player datum (`unit+0x13c`, which `OBJECTIVE_PICKUP` copies into the
/// record); none for a unit no player drives (an AI's).
pub fn player_of_unit(m: &dyn GuestMemory, unit: u32) -> Option<u8> {
    let (_, body) = guest_layout::view::objects::get(m, DatumHandle::from_raw(unit)?).ok()??;
    let player = m.u32(body.addr.wrapping_add(UNIT_PLAYER)).ok()?;
    DatumHandle::from_raw(player).map(|p| p.index() as u8).filter(|&s| s < 16)
}

/// In a unit: its player's salted datum (`OBJECTIVE_PICKUP`, `0x15e2cb`).
pub const UNIT_PLAYER: u32 = 0x13c;

/// Makes an objective of the map's tag `tag` (a datum) at `at` and
/// registers it with `team` (none is [`NEUTRAL`]), as the engines' spawns
/// do. Returns the new object.
pub async fn spawn(cx: &Cx, tag: u32, at: [f32; 3], team: Option<u8>) -> anyhow::Result<u32> {
    let scratch = super::world::loadout::scratch()
        .ok_or_else(|| anyhow::anyhow!("the placement's scratch memory is not set"))?;
    cx.call(GuestCall::new(addr::PLACEMENT_NEW).esi(scratch).args([tag, u32::MAX, 0]))
        .await
        .map_err(fault)?;
    let mut place = Vec::with_capacity(12);
    for v in at {
        place.extend_from_slice(&v.to_le_bytes());
    }
    cx.write(|m| m.write(scratch + addr::PLACEMENT_POSITION, &place))
        .map_err(read_fault)?;
    let object = cx
        .call(GuestCall::new(addr::OBJECT_NEW).args([scratch]))
        .await
        .map_err(fault)?
        .eax;
    anyhow::ensure!(object != u32::MAX, "object_new refused to make tag {tag:#010x}");
    let team = team.map_or(NEUTRAL, u32::from);
    cx.call(GuestCall::new(points::OBJECTIVE_REGISTER.base).args([object, team]))
        .await
        .map_err(fault)?;
    anyhow::ensure!(
        cx.read(|m| registered(m, object)).map_err(read_fault)?,
        "the registry did not take {object:#010x}: it holds {} objectives already, or no engine runs",
        objs::OBJECTIVE_MAX
    );
    cx.call(GuestCall::new(points::SIM_ENROLL_OBJECT.base).args([object]))
        .await
        .map_err(fault)?;
    remember_made(object, at);
    Ok(object)
}

/// Returns the objective to where [`spawn`] made it, through the
/// engines' shared objective return.
pub async fn reset(cx: &Cx, object: u32) -> anyhow::Result<()> {
    let scratch = super::world::loadout::scratch()
        .ok_or_else(|| anyhow::anyhow!("the placement's scratch memory is not set"))?;
    anyhow::ensure!(
        cx.read(|m| registered(m, object)).map_err(read_fault)?,
        "reset_objective: {object:#010x} is not a registered objective"
    );
    let at = made_at(object)
        .ok_or_else(|| anyhow::anyhow!("reset_objective: {object:#010x} was not made by spawn_objective in this game"))?;
    let mut place = Vec::with_capacity(12);
    for v in at {
        place.extend_from_slice(&v.to_le_bytes());
    }
    cx.write(|m| m.write(scratch, &place)).map_err(read_fault)?;
    cx.call(GuestCall::new(points::OBJECTIVE_RETURN.base).esi(object).args([scratch]))
        .await
        .map_err(fault)?;
    Ok(())
}

/// `delete(o)`: an objective is unregistered first, as the CTF round
/// respawn does; then the object is deleted. A map placement's handle
/// (a labelled flag) and an object that is gone are refused.
pub async fn delete(cx: &Cx, object: u32) -> anyhow::Result<()> {
    anyhow::ensure!(
        object & 0xc000_0000 != super::census::HANDLE,
        "delete: {object:#010x} is a map placement, which is not an object"
    );
    let (live, objective) = cx
        .read(|m| -> Result<(bool, bool), MemFault> {
            let live = DatumHandle::from_raw(object)
                .map(|h| guest_layout::view::objects::get(m, h))
                .transpose()?
                .flatten()
                .is_some();
            Ok((live, registered(m, object)?))
        })
        .map_err(read_fault)?;
    anyhow::ensure!(live, "delete: {object:#010x} is not a live object");
    if objective {
        cx.call(GuestCall::new(points::OBJECTIVE_UNREGISTER.base).eax(object))
            .await
            .map_err(fault)?;
    }
    cx.call(GuestCall::new(addr::OBJECT_DELETE).args([object]))
        .await
        .map_err(fault)?;
    MADE.with_borrow_mut(|m| m.remove(&object));
    Ok(())
}
