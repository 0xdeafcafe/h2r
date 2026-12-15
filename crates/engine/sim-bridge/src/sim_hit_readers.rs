//! The lifted readers of a level hit's surface, in Rust
//! (docs/engine/wide-geometry.md, "Ids at the guest boundary"). A hit on a
//! wide BSP reaches the guest as a live hull's hit does, with no surface
//! word; its ids are in `sim_collision::wide_level`. Each reader answers a
//! retail hit as its lifted body does, and a wide hit from the ids.
//!
//! | Reader | Here | Wide hit |
//! |---|---|---|
//! | The item impulse `0x10cf80` (`ITEM_IMPULSE`) | [`impulse`], `replaces_guest` | the plane of the hit held for the item ([`sites`] holds it at `0x10b850`'s rest record copy) |
//! | The pathfinding sector of a hit `0x1fa3a0` (`PATH_SECTOR_OF_HIT`) | [`sector`], `replaces_guest` | [`sector::wide_sector`], from the hit's surface through [`sector::SurfaceRefs`] |
//! | Its three callers' arms `0x26d100`, `0xdfdb0`, `0xf1070` | [`sites`] | the wide hit J wrote to the caller's record, through [`sector::wide_sector`] |

pub mod impulse;
pub mod sector;
pub mod sites;
#[cfg(test)]
mod tests;

use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::Builder;
use sim_collision::wide_level::{self, WideHit};
use sim_objects::sse::Sse;

/// Every guest function the entries call.
pub const GUEST_CALLS: &[u32] = impulse::GUEST_CALLS;

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 2] = [&points::ITEM_IMPULSE, &points::PATH_SECTOR_OF_HIT];

/// No handle, index or surface.
pub const NONE: u32 = u32::MAX;

/// The structure's address (`[0x4e0348]`) and its collision BSP's (`[0x4e0340]`).
pub(crate) const STRUCTURE: u32 = 0x004e_0348;
pub(crate) const STRUCTURE_BSP: u32 = 0x004e_0340;
/// In the structure: the instance placements (`0x58` bytes each, the
/// definition index at `+0x34`) and the instance definitions (`0xc8`
/// bytes each, the BSP header at `+0x70`).
pub(crate) const PLACEMENTS: u32 = 0x144;
pub(crate) const PLACEMENT_BYTES: u32 = 0x58;
pub(crate) const PLACEMENT_DEFINITION: u32 = 0x34;
pub(crate) const DEFINITIONS: u32 = 0x13c;
pub(crate) const DEFINITION_BYTES: u32 = 0xc8;
pub(crate) const DEFINITION_BSP: u32 = 0x70;

/// The game tick, `[[0x510c54] + 8]`: 0 while the pointer is null, as J
/// keys its hits (`sim_collision_bridge`'s `query::native::game_tick`).
pub fn game_tick(m: &dyn GuestMemory) -> u32 {
    match m.u32(points::GAME_TIME.base) {
        Ok(0) | Err(_) => 0,
        Ok(time) => m.u32(time.wrapping_add(8)).unwrap_or(0),
    }
}

/// The guest pointer of the BSP header of the instance placed at
/// `instance` (a placement index, sign-extended from its low half, as
/// `0x10cf80` and `0x10b850` take it).
pub fn instance_bsp(m: &dyn GuestMemory, instance: u32) -> Option<u32> {
    let s = m.u32(STRUCTURE).ok()?;
    let placement = m
        .u32(s.wrapping_add(PLACEMENTS))
        .ok()?
        .wrapping_add((instance as u16 as i16 as i32 as u32).wrapping_mul(PLACEMENT_BYTES));
    let definition = m.u16(placement.wrapping_add(PLACEMENT_DEFINITION)).ok()? as i16 as i32 as u32;
    Some(
        m.u32(s.wrapping_add(DEFINITIONS))
            .ok()?
            .wrapping_add(definition.wrapping_mul(DEFINITION_BYTES))
            .wrapping_add(DEFINITION_BSP),
    )
}

/// The wide hit J wrote to the result record at `record` in this tick,
/// when the record still holds it: a structure hit (`+0`, 1) on the
/// structure BSP or an instance hit (3) on the placement's definition BSP,
/// with no surface word (`+0x50` none), whose BSP is the hit's. None on a
/// retail map.
pub fn record_hit(m: &dyn GuestMemory, record: u32) -> Option<WideHit> {
    if !wide_level::installed() {
        return None;
    }
    if m.u32(record.wrapping_add(0x50)).ok()? != NONE {
        return None;
    }
    let hit = wide_level::hit_of(record, game_tick(m))?;
    let bsp = match m.u32(record).ok()? {
        1 => m.u32(STRUCTURE_BSP).ok()?,
        3 => instance_bsp(m, m.u32(record.wrapping_add(0x3c)).ok()?)?,
        _ => return None,
    };
    let (id, _) = wide_level::named(bsp)?;
    (id == hit.bsp).then_some(hit)
}

/// One scalar SSE instruction under the game's MXCSR
/// (`sim_objects::sse::Sse`), as a function so a sequence nests as the
/// guest's register order reads: `addss a, b`.
pub(crate) fn add(a: f32, b: f32) -> f32 {
    Sse::new().add(a, b)
}

/// `subss a, b`: `a - b`.
pub(crate) fn sub(a: f32, b: f32) -> f32 {
    Sse::new().sub(a, b)
}

/// `mulss a, b`.
pub(crate) fn mul(a: f32, b: f32) -> f32 {
    Sse::new().mul(a, b)
}

/// `comiss a, b; ja`: `a > b`, false when unordered.
pub(crate) fn above(a: f32, b: f32) -> bool {
    Sse::new().above(a, b)
}

/// The registry row: no register-level body is replaced, the impulse's
/// guest calls are declared, and the entries and the hit sites install.
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    impulse::install(b);
    sector::install(b);
    sites::install(b);
}
