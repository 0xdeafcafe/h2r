//! A rider's seat, read from guest memory (docs/games/h3/vehicles.md, "Rules
//! and limits"): the flags word of the seat a unit sits in, and the three
//! Halo 3 seat flags the sim runs through it ([`sim_objects::seat_ext`]):
//!
//! | Flag | Where it runs | Here |
//! |---|---|---|
//! | melee instant killable | the melee hook's hit ([`crate::sim_melee`]) | [`kill_on_melee`] marks the struck rider's kill |
//! | blocks headshots | the damage section pass (`damage::apply`) | [`blocks_headshots`] answers the host's `ApplyHost` |
//! | disallow AI shooting | the weapon's trigger input (`weapon::triggers`) | [`ai_fire_held`] answers the host's `WeaponHost` |
//!
//! The unit's body keeps its parent at `+0x14`, its seat at `+0x1fc` (an
//! `i16`, -1 none) and its actor at `+0x12c`; the vehicle definition's seat
//! block holds the flags ([`sim_tags::generated::Vehi`]).

use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use sim_objects::seat_ext;
use sim_tags::generated::Vehi;

use crate::sim_melee::object_at;

const NONE: u32 = u32::MAX;
/// Object body: the parent handle.
const PARENT: u32 = 0x14;
/// Object body: the first child and the next sibling.
const CHILD: u32 = 0x10;
const SIBLING: u32 = 0x0c;
/// Object body: the object type (`u8`, 0 biped, 1 vehicle).
const TYPE: u32 = 0xaa;
/// Unit body: the seat (`i16`) and the actor.
const SEAT: u32 = 0x1fc;
const ACTOR: u32 = 0x12c;
/// Object body: the damage body's flags (`damage_update::at::BODY + 0x26`).
const DAMAGE_FLAGS: u32 = 0xe4 + 0x26;
/// The most children of a vehicle walked: a vehicle holds a handful.
const CHILDREN_MAX: u32 = 64;

/// A source of a vehicle definition's seat flags: the definition's datum and
/// the seat, `None` when the tag has no such seat.
pub(crate) type SeatFlags<'a> = &'a dyn Fn(u32, i16) -> Option<u32>;

/// The seat flags the loaded tags hold.
pub(crate) fn tag_seat_flags(m: &dyn GuestMemory) -> impl Fn(u32, i16) -> Option<u32> + '_ {
    move |definition, seat| {
        let v = crate::tag_store::record_in::<Vehi>(m, Datum(definition))?;
        usize::try_from(seat).ok().and_then(|i| v.seats.get(i)).map(|s| s.flags)
    }
}

/// The flags word of the seat the unit `handle` rides, `None` when it rides
/// none (no parent, no seat, or a parent that is not a vehicle).
pub(crate) fn rider_flags(m: &dyn GuestMemory, handle: u32, seat_flags: SeatFlags) -> Option<u32> {
    let body = object_at(m, handle)?;
    rider_flags_at(m, body, seat_flags)
}

fn rider_flags_at(m: &dyn GuestMemory, body: u32, seat_flags: SeatFlags) -> Option<u32> {
    let parent = m.u32(body.wrapping_add(PARENT)).ok().filter(|&p| p != NONE)?;
    let seat = m.u16(body.wrapping_add(SEAT)).ok()? as i16;
    if seat < 0 {
        return None;
    }
    let holder = object_at(m, parent)?;
    if m.u8(holder.wrapping_add(TYPE)).ok()? != 1 {
        return None;
    }
    seat_flags(m.u32(holder).ok()?, seat)
}

/// Whether a hit on the unit `handle` is a headshot its seat blocks.
pub(crate) fn blocks_headshots(m: &dyn GuestMemory, handle: u32, seat_flags: SeatFlags) -> bool {
    rider_flags(m, handle, seat_flags).is_some_and(seat_ext::blocks_headshots)
}

/// Whether the weapon of the unit `holder` (a rider holding its own weapon,
/// or a vehicle whose own weapons its riders fire) is held back by an AI's
/// seat that disallows AI shooting: an actor's unit in such a seat, or, for
/// a vehicle, an actor's rider in a driver's or gunner's such seat.
pub(crate) fn ai_fire_held(m: &dyn GuestMemory, holder: u32, seat_flags: SeatFlags) -> bool {
    let Some(body) = object_at(m, holder) else { return false };
    let has_actor = |b: u32| m.u32(b.wrapping_add(ACTOR)).is_ok_and(|a| a != NONE);
    if let Some(flags) = rider_flags_at(m, body, seat_flags) {
        return has_actor(body) && seat_ext::disallows_ai_shooting(flags);
    }
    if m.u8(body.wrapping_add(TYPE)).ok() != Some(1) {
        return false;
    }
    let mut child = m.u32(body.wrapping_add(CHILD)).unwrap_or(NONE);
    for _ in 0..CHILDREN_MAX {
        let Some(c) = (child != NONE).then(|| object_at(m, child)).flatten() else { return false };
        let unit = matches!(m.u8(c.wrapping_add(TYPE)), Ok(0 | 1));
        if unit && has_actor(c) && rider_flags_at(m, c, seat_flags).is_some_and(seat_ext::disallows_vehicle_fire) {
            return true;
        }
        child = m.u32(c.wrapping_add(SIBLING)).unwrap_or(NONE);
    }
    false
}

/// A melee blow that lands on the unit `target` kills it when it rides a
/// seat that is melee instant killable: the damage body's pending kill
/// (`damage_update::flags::PENDING_KILL`) is set, and the object's next
/// damage update depletes it as a kill. Nothing for a body already
/// depleted. Answers whether the kill was marked.
pub(crate) fn kill_on_melee(m: &mut dyn GuestMemory, target: u32, seat_flags: SeatFlags) -> bool {
    let Some(body) = object_at(m, target) else { return false };
    if !rider_flags_at(m, body, seat_flags).is_some_and(seat_ext::melee_kills) {
        return false;
    }
    let at = body.wrapping_add(DAMAGE_FLAGS);
    let Ok(flags) = m.u16(at) else { return false };
    if flags & sim_objects::damage_update::flags::DEPLETED != 0 {
        return false;
    }
    m.write(at, &(flags | sim_objects::damage_update::flags::PENDING_KILL).to_le_bytes()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    use crate::sim_melee::OBJECTS;

    const BASE: u32 = 0x0040_0000;
    const ARRAY: u32 = BASE + 0x1000;
    const RECORDS: u32 = BASE + 0x2000;
    /// Handles 1 (the vehicle), 2 (a rider), 3 (a second rider), at records
    /// 12 bytes apart from the first.
    const VEHICLE: u32 = BASE + 0x4000;
    const RIDER: u32 = BASE + 0x5000;
    const OTHER: u32 = BASE + 0x6000;
    const VEHICLE_DEF: u32 = 0x77;

    fn put(m: &mut FlatMemory, at: u32, v: u32) {
        m.write(at, &v.to_le_bytes()).unwrap();
    }

    /// A vehicle (handle 1, definition 0x77) with a rider (handle 2) in seat 1
    /// and another (handle 3) in seat 0, the vehicle's children in that order.
    fn world() -> FlatMemory {
        let mut m = FlatMemory::new(BASE, (OBJECTS - BASE + 0x10) as usize);
        put(&mut m, OBJECTS, ARRAY);
        put(&mut m, ARRAY + 0x44, RECORDS);
        for (i, body) in [VEHICLE, RIDER, OTHER].into_iter().enumerate() {
            put(&mut m, RECORDS + 12 * (i as u32 + 1) + 8, body);
        }
        put(&mut m, VEHICLE, VEHICLE_DEF);
        m.write(VEHICLE + TYPE, &[1]).unwrap();
        put(&mut m, VEHICLE + CHILD, 2);
        for (body, seat, sibling) in [(RIDER, 1i16, 3), (OTHER, 0, NONE)] {
            put(&mut m, body + PARENT, 1);
            put(&mut m, body + SIBLING, sibling);
            put(&mut m, body + ACTOR, NONE);
            m.write(body + SEAT, &seat.to_le_bytes()).unwrap();
            m.write(body + TYPE, &[0]).unwrap();
        }
        m
    }

    /// Seat 0 is a driver's (bit 2), seat 1 a passenger's; `bits` is on both.
    fn seats(bits: u32) -> impl Fn(u32, i16) -> Option<u32> {
        move |def, seat| match (def, seat) {
            (VEHICLE_DEF, 0) => Some(bits | 1 << 2),
            (VEHICLE_DEF, 1) => Some(bits),
            _ => None,
        }
    }

    #[test]
    fn a_riders_seat_flags_come_from_its_parents_definition() {
        let m = world();
        assert_eq!(rider_flags(&m, 2, &seats(1 << 23)), Some(1 << 23));
        assert_eq!(rider_flags(&m, 3, &seats(1 << 23)), Some(1 << 23 | 1 << 2));
        // The vehicle itself rides nothing; a seat the tag lacks answers none.
        assert_eq!(rider_flags(&m, 1, &seats(0)), None);
        let mut m = world();
        m.write(RIDER + SEAT, &(-1i16).to_le_bytes()).unwrap();
        assert_eq!(rider_flags(&m, 2, &seats(0)), None);
        m.write(RIDER + SEAT, &5i16.to_le_bytes()).unwrap();
        assert_eq!(rider_flags(&m, 2, &seats(0)), None);
        // A parent that is not a vehicle has no seat block.
        let mut m = world();
        m.write(VEHICLE + TYPE, &[0]).unwrap();
        assert_eq!(rider_flags(&m, 2, &seats(0)), None);
    }

    #[test]
    fn a_seat_that_blocks_headshots_answers_for_its_rider_only() {
        let m = world();
        assert!(blocks_headshots(&m, 2, &seats(1 << 23)));
        assert!(!blocks_headshots(&m, 2, &seats(1 << 22)));
        assert!(!blocks_headshots(&m, 1, &seats(1 << 23)));
        assert!(!blocks_headshots(&m, NONE, &seats(1 << 23)));
    }

    #[test]
    fn a_melee_blow_marks_the_kill_on_a_rider_in_a_killable_seat_once() {
        let mut m = world();
        assert!(kill_on_melee(&mut m, 2, &seats(1 << 20)));
        assert_eq!(m.u16(RIDER + DAMAGE_FLAGS).unwrap(), 0x2000);
        // A seat without the bit, the vehicle and none: no kill.
        let mut m = world();
        assert!(!kill_on_melee(&mut m, 2, &seats(1 << 19)));
        assert!(!kill_on_melee(&mut m, 1, &seats(1 << 20)));
        assert!(!kill_on_melee(&mut m, NONE, &seats(1 << 20)));
        assert_eq!(m.u16(RIDER + DAMAGE_FLAGS).unwrap(), 0);
        // A body already depleted is left alone.
        m.write(RIDER + DAMAGE_FLAGS, &4u16.to_le_bytes()).unwrap();
        assert!(!kill_on_melee(&mut m, 2, &seats(1 << 20)));
        assert_eq!(m.u16(RIDER + DAMAGE_FLAGS).unwrap(), 4);
    }

    #[test]
    fn an_ai_rider_in_a_seat_that_disallows_ai_shooting_holds_its_own_weapon() {
        let mut m = world();
        // No actor: a player or a unit with no AI shoots.
        assert!(!ai_fire_held(&m, 2, &seats(1 << 27)));
        put(&mut m, RIDER + ACTOR, 9);
        assert!(ai_fire_held(&m, 2, &seats(1 << 27)));
        assert!(!ai_fire_held(&m, 2, &seats(1 << 26)), "other flags hold nothing");
        assert!(!ai_fire_held(&m, NONE, &seats(1 << 27)));
    }

    #[test]
    fn the_vehicles_own_weapons_are_held_by_an_ai_driver_or_gunner_only() {
        let mut m = world();
        // The passenger (seat 1) is an AI in a seat that disallows: it has no
        // say over the vehicle's weapons.
        put(&mut m, RIDER + ACTOR, 9);
        assert!(!ai_fire_held(&m, 1, &seats(1 << 27)));
        // The driver (seat 0, a driver's seat) is an AI: the vehicle's fire is held.
        put(&mut m, OTHER + ACTOR, 9);
        assert!(ai_fire_held(&m, 1, &seats(1 << 27)));
        assert!(!ai_fire_held(&m, 1, &seats(0)), "the seat allows AI shooting");
        // A driver with no actor shoots.
        put(&mut m, OTHER + ACTOR, NONE);
        assert!(!ai_fire_held(&m, 1, &seats(1 << 27)));
    }
}
