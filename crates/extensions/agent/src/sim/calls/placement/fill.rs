//! `world.placement.fill`: the level's own start made whole for a game held
//! at tick 0 (docs/extensions/agent/agent-api-sim.md, "Placement fill").
//!
//! The activation pass (`0xd5560`, called by `GAME_ACTIVATE`) makes the
//! objects of the placements it accepts; a multiplayer map's vehicles and
//! weapons come from the netgame equipment spawner on the first update,
//! which a game held with its simulation unmounted never runs. This makes
//! the rest:
//!
//! - every placement of the object blocks with no live object, by the
//!   linked creation of `world.placement.edit` ([`super::edit::create`]);
//! - every netgame equipment entry with no live object, by the engine's own
//!   item spawner (`NETGAME_ITEM_SPAWN`, `0x15aad0 (state, index)`), which
//!   stores the handle in the entry's state and the index in the object's
//!   byte `+0xaf` as the update does, so the first mounted tick finds the
//!   entry occupied.
//!
//! An entry that has an object is left alone (a held or attached one
//! included), so a second call makes nothing. What the engine path cannot
//! make (a named or flagged placement, one the spawner has no item for) is
//! counted as skipped, the first few with the reason.

use agent_proto::RpcError;
use guest_layout::GuestMemory;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::handle::DatumHandle;
use guest_layout::points::NETGAME_ITEM_SPAWN;
use guest_layout::view::objects;
use serde_json::{Map, Value, json};

use super::super::{Outcome, Shared, addr};
use super::edit::{BlockSpec, create, placed};
use super::{BLOCKS, fault};
use crate::sim::edits::refused;

pub const GUEST_CALLS: &[u32] = &[addr::OBJECT_NEW, NETGAME_ITEM_SPAWN.base];

/// How many skipped entries a block's answer names with their reason.
const NAMED: usize = 8;

/// The netgame block's name in the answer and the scenario.
const NETGAME: &str = "netgame_equipment";

/// The item tag of a netgame equipment record (`+0x58`, `itmc`/`vehc` or an
/// object), and what the spawner reads from it.
const NETGAME_ITEM: u32 = 0x58;

/// What one block's pass did.
#[derive(Default)]
struct Tally {
    count: u32,
    occupied: u32,
    created: u32,
    skipped: u32,
    named: Vec<Value>,
}

impl Tally {
    fn skip(&mut self, index: u16, why: impl Into<String>) {
        self.skipped += 1;
        if self.named.len() < NAMED {
            self.named.push(json!({ "index": index, "why": why.into() }));
        }
    }

    fn json(self) -> Value {
        json!({
            "count": self.count,
            "occupied": self.occupied,
            "created": self.created,
            "skipped": self.skipped,
            "skipped_named": self.named,
        })
    }
}

/// A placement block's entry count and the indices that have an object.
fn scan(m: &dyn GuestMemory, spec: &BlockSpec) -> Result<(u16, Vec<u16>), RpcError> {
    let scnr = m.u32(guest_layout::points::SCENARIO.base).map_err(fault)?;
    if scnr == 0 {
        return Err(refused("no loaded scenario"));
    }
    let (kind, ty) = spec.objects.expect("an object block");
    let header = scnr.checked_add(spec.offset).ok_or_else(|| refused("no loaded scenario block"))?;
    let count = m.i32(header).map_err(fault)?.clamp(0, i32::from(i16::MAX)) as u16;
    let (by_index, held) = placed(m, kind, ty)?;
    let mut occupied: Vec<u16> = by_index.into_keys().chain(held).collect();
    occupied.sort_unstable();
    occupied.dedup();
    Ok((count, occupied))
}

/// The netgame state's address, the scenario's entry count (held to the
/// state's room), and whether each entry's state names a live object.
fn netgame_scan(m: &dyn GuestMemory) -> Result<Option<(u32, Vec<bool>)>, RpcError> {
    let Some(state) = engine::game_shared::netgame::state_array(m).map_err(fault)? else {
        return Ok(None);
    };
    let n = engine::game_shared::netgame::entries(m)
        .map_err(fault)?
        .min(engine::game_shared::netgame::LIMITS.netgame_equipment as u32);
    let pool = objects::array(m).map_err(fault)?;
    let mut live = Vec::with_capacity(n as usize);
    for index in 0..n {
        let handle = m.u32(state + index * engine::game_shared::netgame::STRIDE).map_err(fault)?;
        let has = handle != u32::MAX
            && match &pool {
                Some(pool) => pool.get(m, DatumHandle(handle)).map_err(fault)?.is_some(),
                None => false,
            };
        live.push(has);
    }
    Ok(Some((state, live)))
}

/// Whether entry `index`'s record names an item (the spawner makes nothing
/// from a record whose `+0x58` tag is none).
fn netgame_item(m: &dyn GuestMemory, spec: &BlockSpec, index: u32) -> Result<bool, RpcError> {
    let scnr = m.u32(guest_layout::points::SCENARIO.base).map_err(fault)?;
    let base = m.u32(scnr + spec.offset + 4).map_err(fault)?;
    let at = base.wrapping_add(index * spec.stride + NETGAME_ITEM + 4);
    Ok(base != 0 && m.u32(at).map_err(fault)? != u32::MAX)
}

pub(in crate::sim::calls) async fn run(
    cx: &Cx,
    scratch: u32,
    queue: &Shared,
) -> Result<Outcome, EntryError> {
    let mut blocks = Map::new();
    for &(name, _, _) in BLOCKS {
        let Some(spec) = BlockSpec::named(name) else { continue };
        let (count, occupied) = match cx.read(|m| scan(m, &spec)) {
            Ok(scan) => scan,
            Err(e) => return Ok(Err(e)),
        };
        let mut tally = Tally { count: u32::from(count), occupied: occupied.len() as u32, ..Tally::default() };
        for index in (0..count).filter(|i| occupied.binary_search(i).is_err()) {
            let made = create(cx, scratch, queue, &spec, index).await?;
            if made.created {
                tally.created += 1;
            } else if made.why.as_deref().is_some_and(|w| w.starts_with("a live object already holds")) {
                tally.occupied += 1;
            } else {
                tally.skip(index, made.why.unwrap_or_default());
            }
        }
        blocks.insert(name.to_owned(), tally.json());
    }

    if let Some(spec) = BlockSpec::named(NETGAME) {
        let scan = match cx.read(netgame_scan) {
            Ok(scan) => scan,
            Err(e) => return Ok(Err(e)),
        };
        if let Some((state, live)) = scan {
            let mut tally = Tally { count: live.len() as u32, ..Tally::default() };
            for (index, has) in live.iter().enumerate() {
                let index = index as u32;
                if *has {
                    tally.occupied += 1;
                    continue;
                }
                let item = match cx.read(|m| netgame_item(m, &spec, index)) {
                    Ok(item) => item,
                    Err(e) => return Ok(Err(e)),
                };
                if !item {
                    tally.skip(index as u16, "the entry names no item");
                    continue;
                }
                cx.call(GuestCall::new(NETGAME_ITEM_SPAWN.base).args([state, index])).await?;
                let after = cx.read(|m| netgame_scan(m).map(|s| s.and_then(|(_, l)| l.get(index as usize).copied())));
                match after {
                    Ok(Some(true)) => tally.created += 1,
                    Ok(_) => tally.skip(index as u16, "the spawner made no object (no item to roll)"),
                    Err(e) => return Ok(Err(e)),
                }
            }
            blocks.insert(NETGAME.to_owned(), tally.json());
        }
    }

    let created: u64 = blocks.values().filter_map(|b| b["created"].as_u64()).sum();
    Ok(Ok(json!({ "created": created, "blocks": blocks })))
}
