//! `c6810 (unit)`: active camouflage.

use guest_layout::Datum;

use super::{UnitHost, rec, rec_mut};
use crate::ObjectCore;
use crate::unit_part::UnitPart;

/// Unit flags bit 3: the camouflage level rises.
const CLOAKED: u32 = 1 << 3;
/// Unit flags bit 4: the second blend rises.
const BLENDING: u32 = 1 << 4;

/// `comiss a, b; jbe`: not above, unordered included.
fn not_above(a: f32, b: f32) -> bool {
    !(a > b)
}

/// In the campaign with the Assassins skull on, an AI unit (an actor, no
/// player) whose team is none, out of `0..16` or not friendly to the
/// player's gets the cloak flag; then the level moves by its rate times
/// the tick toward 1 (flag set) or 0, and the unit's entity is told
/// (`b58c0`) when it hits the end; and the second blend moves by the tick
/// times the host's `camo_blend_rate` toward 1 (blend flag) or 0.
pub async fn camo<H: UnitHost>(h: &mut H, unit: Datum) {
    let (actor, team) = {
        let r = rec(h.table(), "camo", unit.raw());
        (r.unit_field(UnitPart::ACTOR), r.unit_field(UnitPart::TEAM))
    };
    if !actor.is_none() && h.assassins() {
        let cloak = if !(0..16).contains(&team) {
            true
        } else {
            !h.friendly_to_player(team).await
        };
        if cloak {
            let r = rec_mut(h.table_mut(), "camo", unit.raw());
            let f = r.unit_field(UnitPart::FLAGS);
            r.set_unit_field(UnitPart::FLAGS, f | CLOAKED);
        }
    }
    let dt = h.tick_seconds();
    let blend_rate = h.camo_blend_rate();
    let (flags, level, rate) = {
        let r = rec(h.table(), "camo", unit.raw());
        (r.unit_field(UnitPart::FLAGS), r.unit_field(UnitPart::CAMO_LEVEL), r.unit_field(UnitPart::CAMO_RATE))
    };
    let (next, end) = if flags & CLOAKED == 0 {
        let x = level - rate * dt;
        if not_above(0.0, x) { (x, false) } else { (0.0, true) }
    } else {
        let x = rate * dt + level;
        if not_above(x, 1.0) { (x, false) } else { (1.0, true) }
    };
    rec_mut(h.table_mut(), "camo", unit.raw()).set_unit_field(UnitPart::CAMO_LEVEL, next);
    if end {
        let entity = rec(h.table(), "camo", unit.raw()).field(ObjectCore::ENTITY);
        if entity != u32::MAX {
            let flags = h.camo_event_flags();
            h.entity_event(entity, flags).await;
        }
    }
    let (flags, blend) = {
        let r = rec(h.table(), "camo", unit.raw());
        (r.unit_field(UnitPart::FLAGS), r.unit_field(UnitPart::CAMO_BLEND))
    };
    let next = if flags & BLENDING == 0 {
        let x = blend - dt * blend_rate;
        if not_above(0.0, x) { x } else { 0.0 }
    } else {
        let x = dt * blend_rate + blend;
        if not_above(x, 1.0) { x } else { 1.0 }
    };
    rec_mut(h.table_mut(), "camo", unit.raw()).set_unit_field(UnitPart::CAMO_BLEND, next);
}
