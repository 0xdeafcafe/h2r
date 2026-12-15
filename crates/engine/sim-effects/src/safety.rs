//! The save policy's effects safety query `0x1778d0` (`safe_effects`) with
//! its two callees, the location search `0x17ae50` ([`find_location`]) and
//! the node matrix copy `0x17aec0` ([`node_matrix`]), over the effects and
//! objects stores (docs/engine/sim-effects/effects-parts.md, "The safety query").
//!
//! Retail answers whether any live effect that is not stopped and whose
//! definition has a reach (the float at `+8` of its tag data) has a
//! location within that reach plus a player's unit's bounding radius of the
//! unit's bounding centre. The answer takes no argument and writes nothing:
//! `al` is 1 for "an effect is near a unit" (unsafe) and 0 otherwise, and
//! the caller (`engine::game_seam::policy`) reads it as the query's verdict.
//!
//! ```text
//! for each live effect, in slot order
//!     skip it when flags bit 2 (stopped) is set, or its definition's +8 == 0.0
//!     for each player, in slot order, with a unit
//!         for each location of the effect's first chain (head +0x7c)
//!             a flagged location (node word not ffff, bit 15) is replaced by the next
//!             unflagged one after it (0x17ae50, mode 0); none ends this player
//!             position = the location's +0x30 (node ffff) or its node's matrix applied to it (0x17aec0)
//!             (reach + unit radius)^2 >= distance^2 to the unit's bounding centre: unsafe
//! ```
//!
//! The locations and the tag data are guest memory no store holds; the
//! effects, the players' units and the objects are the stores'.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::{ObjectCore, ObjectTable};

use crate::event::{LOCATION, LOCATIONS, ONE, TAGS};
use crate::lifecycle::find_location;
use crate::table::{Effect, EffectTable, NONE, flag};

/// The float `0.0` the query compares the definition's reach with.
pub const ZERO: u32 = 0x0045_dbd8;
/// The definition's reach, at `+8` of its tag data.
const REACH: u32 = 8;
/// The word of an object's body that names its node matrix table, as a
/// signed distance from the body's start (`movsx` of the half-word).
const NODE_TABLE: usize = 0x116;
/// A node matrix: 13 words, 52 bytes (`rep movsd` of `0x0d`).
const MATRIX_WORDS: usize = 13;
const MATRIX_BYTES: i64 = 0x34;
/// The effect's view-model word (`+0x58`), whose flagged nodes read the
/// local player's hand matrices.
const VIEW_MODEL: usize = 0x58;
/// The search mode `0x17ae50` is called with: the unflagged locations.
const UNFLAGGED: i16 = 0;

/// `17aec0 (ecx: out, edx: effect, eax: node word)`: the 13 words of the
/// effect's object's node matrix for `node`, as floats: the scale, the 3x3
/// rotation and the position.
///
/// A node of `0xffff` takes the matrix before the table's first (index -1),
/// as retail's `or edx,-1` does. A flagged node (bit 15) of an effect with a
/// view-model (`+0x58`) is retail's `0x1664da` (the local player's hand
/// matrices), which the Rust side has not: a logged gap, and the object's
/// own node matrix is taken. The object is the live one in the effect's
/// object slot (salt not compared); an effect with no object in the store,
/// or a table that starts or ends outside the body, is a gap that takes the
/// identity matrix (retail reads a dead datum or the memory past the body).
/// The matrix of no transform: scale 1, the rotation identity, the origin.
const IDENTITY: [f32; MATRIX_WORDS] = [1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

pub fn node_matrix(objects: &ObjectTable, effect: &Effect, node: u16) -> [f32; MATRIX_WORDS] {
    let index: i16 = if node == 0xffff {
        -1
    } else {
        if node & 0x8000 != 0 && effect.raw_u32(VIEW_MODEL) != NONE {
            logging::gap!((), "effect safety: a flagged node of an effect with a view-model reads the local player's hand matrices (0x1664da, 0x17aec0); the object's node matrix is taken");
        }
        (node & 0x7fff) as i16
    };
    let object = effect.object();
    let Some((_, record)) = objects.at_slot_of(object) else {
        return logging::gap!(IDENTITY, "effects: the object of an effect's node is not in the objects store (0x17aec0 reads a dead datum); the identity matrix is taken");
    };
    let at = i64::from(record.body_u16(NODE_TABLE) as i16) + i64::from(index) * MATRIX_BYTES;
    let start = usize::try_from(at)
        .ok()
        .filter(|s| s + MATRIX_WORDS * 4 <= record.body.len());
    let Some(start) = start else {
        return logging::gap!(IDENTITY, "effects: an object's node matrix is outside its body (0x17aec0 reads past it); the identity matrix is taken");
    };
    let mut words = [0.0f32; MATRIX_WORDS];
    for (n, w) in words.iter_mut().enumerate() {
        let b = start + n * 4;
        *w = f32::from_bits(u32::from_le_bytes(record.body[b..b + 4].try_into().expect("four bytes")));
    }
    words
}

/// A location's offset taken through a node matrix, as `0x1778d0` does
/// inline: scaled by the matrix's scale unless it equals `one`, then
/// rotated and moved. The sums are retail's order, so the floats are its.
pub fn through(w: &[f32; MATRIX_WORDS], v: [f32; 3], one: f32) -> [f32; 3] {
    let [mut x, mut y, mut z] = v;
    if w[0] != one {
        x *= w[0];
        y *= w[0];
        z *= w[0];
    }
    [
        ((w[4] * y + w[1] * x) + w[7] * z) + w[10],
        ((w[5] * y + w[2] * x) + w[8] * z) + w[11],
        ((w[9] * z + w[6] * y) + w[3] * x) + w[12],
    ]
}

/// Whether `reach` plus the unit's radius covers the point from `centre`:
/// retail's `comiss; jae` over squares, so a NaN is no.
fn covers(point: [f32; 3], centre: [f32; 3], radius: f32, reach: f32) -> bool {
    let (dx, dy, dz) = (point[0] - centre[0], point[1] - centre[1], point[2] - centre[2]);
    let r = radius + reach;
    let nearest = (dz * dz + dy * dy) + dx * dx;
    r * r >= nearest
}

/// `1778d0 () -> al`: whether a live, running effect with a reach has a
/// location within it of one of `units`' bounding spheres.
///
/// `units` are the players' unit handles in the players' slot order, none
/// (`-1`) skipped. A unit not in the objects store panics by name when the
/// first location of an effect near it is tested (retail reads the slot
/// whatever it holds).
pub fn effect_near_unit(effects: &EffectTable, units: &[u32], objects: &ObjectTable, m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let zero = f32::from_bits(m.u32(ZERO)?);
    let one = f32::from_bits(m.u32(ONE)?);
    for (_, effect) in effects.iter() {
        if effect.flags() & flag::STOPPED != 0 {
            continue;
        }
        let definition = m.u32(m.u32(TAGS)?.wrapping_add((effect.definition() & 0xffff) << 4).wrapping_add(8))?;
        let reach = f32::from_bits(m.u32(definition.wrapping_add(REACH))?);
        if reach == zero {
            continue;
        }
        for &unit in units.iter().filter(|&&u| u != NONE) {
            if near(effect, unit, reach, one, objects, m)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// One effect against one unit: the effect's first location chain.
fn near(effect: &Effect, unit: u32, reach: f32, one: f32, objects: &ObjectTable, m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let mut at = effect.location_head(0);
    while at != NONE {
        let row = m.u32(m.u32(LOCATIONS)?.wrapping_add(0x44))?.wrapping_add((at & 0xffff).wrapping_mul(LOCATION));
        let mut next = m.u32(row.wrapping_add(4))?;
        let word = m.u16(row.wrapping_add(2))?;
        let mut found = row;
        if word != 0xffff && word & 0x8000 != 0 {
            found = find_location(m, &mut next, UNFLAGGED)?;
            if found == 0 {
                return Ok(false);
            }
        }
        let offset = [f32::from_bits(m.u32(found.wrapping_add(0x30))?), f32::from_bits(m.u32(found.wrapping_add(0x34))?), f32::from_bits(m.u32(found.wrapping_add(0x38))?)];
        let node = m.u16(found.wrapping_add(2))?;
        let point = if node == 0xffff { offset } else { through(&node_matrix(objects, effect, node), offset, one) };
        let Some((_, body)) = objects.at_slot_of(unit) else {
            at = next;
            logging::gap!((), "effects: the player's unit is not in the objects store (0x1778d0 reads a dead datum); the location does not cover it");
            continue;
        };
        if covers(point, body.field(ObjectCore::BOUND_CENTER), body.field(ObjectCore::BOUND_RADIUS), reach) {
            return Ok(true);
        }
        at = next;
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use sim_objects::ObjectRecord;

    const TAG_TABLE: u32 = 0x0060_0000;
    const DEFINITION: u32 = 0x0060_1000;
    const LOCATION_HEADER: u32 = 0x0060_2000;
    const LOCATION_DATA: u32 = 0x0060_3000;

    const IDENTITY: [f32; 13] = [1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

    fn guest(reach: f32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(TAG_TABLE, 0x4000).map(0x0045_d000, 0x1000).map(0x004e_3000, 0x1000).map(0x004e_a000, 0x1000);
        g.put_u32(ZERO, 0).put_u32(ONE, 1.0f32.to_bits());
        g.put_u32(TAGS, TAG_TABLE).put_u32(TAG_TABLE + 16 + 8, DEFINITION).put_f32(DEFINITION + 8, reach);
        g.put_u32(LOCATIONS, LOCATION_HEADER).put_u32(LOCATION_HEADER + 0x44, LOCATION_DATA);
        g
    }

    /// Location `n` of the array: node word, next link, offset.
    fn location(g: &mut FakeGuest, n: u32, node: u16, next: u32, at: [f32; 3]) {
        let row = LOCATION_DATA + n * LOCATION;
        g.put_u16(row + 2, node).put_u32(row + 4, next);
        for (i, v) in at.iter().enumerate() {
            g.put_f32(row + 0x30 + 4 * i as u32, *v);
        }
    }

    fn effect(head: u32, object: u32) -> Effect {
        let mut e = Effect::default();
        e.set_definition(1);
        e.set_object(object);
        e.set_location_head(0, head);
        e
    }

    fn unit(centre: [f32; 3], radius: f32) -> ObjectRecord {
        let mut r = ObjectRecord::with_core(0, 0, 0x400);
        r.set_field(ObjectCore::BOUND_CENTER, centre);
        r.set_field(ObjectCore::BOUND_RADIUS, radius);
        r
    }

    fn world(e: Effect, objects: ObjectRecord) -> (EffectTable, ObjectTable, u32) {
        let mut effects = EffectTable::new(0x100, 0x6566);
        effects.alloc(e).unwrap();
        let mut table = ObjectTable::default();
        let handle = table.alloc(objects).unwrap();
        (effects, table, handle.raw())
    }

    #[test]
    fn a_location_inside_the_reach_is_unsafe_and_one_outside_is_safe() {
        let mut g = guest(2.0);
        location(&mut g, 0, 0xffff, NONE, [3.0, 0.0, 0.0]);
        let (effects, objects, u) = world(effect(0x8001_0000, NONE), unit([0.0; 3], 1.0));
        assert!(effect_near_unit(&effects, &[u], &objects, &g).unwrap(), "3 <= 2 + 1, the boundary is in");
        location(&mut g, 0, 0xffff, NONE, [3.01, 0.0, 0.0]);
        assert!(!effect_near_unit(&effects, &[u], &objects, &g).unwrap());
    }

    #[test]
    fn a_stopped_effect_a_zero_reach_and_no_unit_are_safe() {
        let mut g = guest(2.0);
        location(&mut g, 0, 0xffff, NONE, [0.0; 3]);
        let (mut effects, objects, u) = world(effect(0x8001_0000, NONE), unit([0.0; 3], 1.0));
        assert!(!effect_near_unit(&effects, &[NONE], &objects, &g).unwrap());
        assert!(!effect_near_unit(&effects, &[], &objects, &g).unwrap());
        let h = effects.handle_at(0).unwrap();
        effects.get_mut(h).unwrap().set_flags(flag::STOPPED);
        assert!(!effect_near_unit(&effects, &[u], &objects, &g).unwrap());
        effects.get_mut(h).unwrap().set_flags(0);
        assert!(effect_near_unit(&effects, &[u], &objects, &g).unwrap());
        g.put_f32(DEFINITION + 8, -0.0);
        assert!(!effect_near_unit(&effects, &[u], &objects, &g).unwrap(), "-0.0 equals 0.0");
    }

    #[test]
    fn a_flagged_location_is_replaced_by_the_next_unflagged_one() {
        let mut g = guest(0.5);
        // 0 flagged and at the unit; 1 flagged; 2 unflagged and far.
        location(&mut g, 0, 0x8001, 0x8001_0001, [0.0; 3]);
        location(&mut g, 1, 0x8002, 0x8002_0002, [0.0; 3]);
        location(&mut g, 2, 0xffff, NONE, [9.0, 0.0, 0.0]);
        let (effects, objects, u) = world(effect(0x8001_0000, NONE), unit([0.0; 3], 0.0));
        assert!(!effect_near_unit(&effects, &[u], &objects, &g).unwrap(), "only the unflagged is tested");
        location(&mut g, 2, 0xffff, NONE, [0.25, 0.0, 0.0]);
        assert!(effect_near_unit(&effects, &[u], &objects, &g).unwrap());
        // No unflagged location after the flagged one ends the player.
        location(&mut g, 1, 0x8002, NONE, [0.0; 3]);
        assert!(!effect_near_unit(&effects, &[u], &objects, &g).unwrap());
    }

    #[test]
    fn a_node_moves_the_location_through_the_objects_matrix() {
        let mut g = guest(0.5);
        location(&mut g, 0, 1, NONE, [1.0, 0.0, 0.0]);
        // The effect's object: a table at body +0x200 of matrices; node 1 is
        // the second: scale 2, identity rotation, moved 10 on x.
        let mut holder = ObjectRecord::with_core(0, 0, 0x400);
        holder.set_body_u16(NODE_TABLE, 0x200);
        for (n, w) in IDENTITY.iter().enumerate() {
            holder.set_body_u32(0x200 + 0x34 + n * 4, w.to_bits());
        }
        holder.set_body_u32(0x200 + 0x34, 2.0f32.to_bits());
        holder.set_body_u32(0x200 + 0x34 + 40, 10.0f32.to_bits());
        let mut objects = ObjectTable::default();
        let holder = objects.alloc(holder).unwrap();
        let u = objects.alloc(unit([12.0, 0.0, 0.0], 0.0)).unwrap().raw();
        let mut effects = EffectTable::new(0x100, 0x6566);
        effects.alloc(effect(0x8001_0000, holder.raw())).unwrap();
        assert!(effect_near_unit(&effects, &[u], &objects, &g).unwrap(), "(2 * 1) + 10 = 12");
    }

    #[test]
    fn the_matrix_is_applied_in_retails_order() {
        let w = [2.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 5.0, 6.0, 7.0];
        assert_eq!(through(&w, [1.0, 2.0, 3.0], 1.0), [((-4.0 + 0.0 * 2.0) + 0.0 * 6.0) + 5.0, ((0.0 * 4.0 + 1.0 * 2.0) + 0.0 * 6.0) + 6.0, ((1.0 * 6.0 + 0.0 * 4.0) + 0.0 * 2.0) + 7.0]);
        assert_eq!(through(&IDENTITY, [1.0, 2.0, 3.0], 1.0), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_unit_outside_the_store_is_a_gap_that_is_not_covered() {
        let mut g = guest(1.0);
        location(&mut g, 0, 0xffff, NONE, [0.0; 3]);
        let (effects, objects, _) = world(effect(0x8001_0000, NONE), unit([0.0; 3], 1.0));
        let got = logging::gap::probe(|| effect_near_unit(&effects, &[0x8001_0009], &objects, &g).unwrap());
        if let Some(near) = got {
            assert!(!near);
        }
    }

    #[test]
    fn a_node_matrix_of_an_object_outside_the_store_is_the_identity() {
        let e = effect(0x8001_0000, NONE);
        let empty = ObjectTable::default();
        let got = logging::gap::probe(|| node_matrix(&empty, &e, 1));
        if let Some(m) = got {
            assert_eq!(m, IDENTITY);
        }
    }
}
