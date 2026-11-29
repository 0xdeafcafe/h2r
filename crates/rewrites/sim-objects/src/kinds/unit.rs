//! The unit's leaf functions as typed methods (docs/engine/
//! sim-world-design.md, slice K1). Each is retail's function written as the
//! values it reads: the unit's record, the records it links to, and the few
//! words of tag data and image constants a host answers.

use guest_layout::Datum;

use crate::anim_channels::{Channel, NONE, block};
use crate::table::ObjectTable;
use crate::unit_part::UnitPart;
use crate::unit_update::rec;
use crate::vehicle::VehiclePart;
use crate::{ObjectCore, ObjectRecord};

/// The body kinds that have seats a unit can ride (bit 0 and bit 1 of the
/// kind mask `c48f0` tests): the biped and the vehicle.
const SEAT_HOLDERS: u32 = 0b11;
/// The seat record's flag bit `c48f0` answers: the seat does not clamp the
/// rider's aim.
const SEAT_UNCLAMPED: u32 = 1 << 6;

impl ObjectRecord {
    /// The body offset of the animation block (the core's
    /// `animation_manager`). A negative offset is a body that has none:
    /// retail would read below the object, so this stops by name.
    fn animation_block(&self, who: &str) -> usize {
        usize::try_from(self.field(ObjectCore::ANIMATION_MANAGER))
            .unwrap_or_else(|_| panic!("kinds::unit::{who}: the object has no animation block"))
    }

    /// `10f5f0`: the name of the overlay the animation block plays, all
    /// ones when its tick word is all ones or its first channel has no name
    /// or clip.
    pub fn animation_overlay_name(&self) -> u32 {
        let at = self.animation_block("animation_overlay_name");
        if self.body_u32(at + block::TICKS) == NONE || !Channel(at + block::CHANNELS[0]).named(self) {
            return NONE;
        }
        self.body_u32(at + block::NAME_B)
    }

    /// `c7070`: the overlay name the animation block holds is one of
    /// `names` (the image's table of five). The name is read whatever the
    /// channel says.
    pub fn animation_overlay_is(&self, names: &[u32]) -> bool {
        let at = self.animation_block("animation_overlay_is");
        names.contains(&self.body_u32(at + block::NAME_B))
    }

    /// `f42f0`: the vehicle's ramp is still held. The ramp kind byte
    /// (`+350`) is nonzero and the limit its kind picks (`short` for 1 and
    /// 2, `long` for 3, none for the rest) is above the time the ramp has
    /// run, its age byte (`+351`) times the tick's seconds. An unordered
    /// compare is false.
    pub fn vehicle_ramp_held(&self, tick_seconds: f32, short: f32, long: f32) -> bool {
        let kind = self.part_field(VehiclePart::RAMP_KIND);
        if kind == 0 {
            return false;
        }
        let ran = f32::from(self.part_field(VehiclePart::RAMP_AGE)) * tick_seconds;
        let limit = match kind {
            1 | 2 => short,
            3 => long,
            _ => 0.0,
        };
        limit > ran
    }
}

/// `cc380`: the unit's driver, or the unit itself with none, has an actor.
pub fn driver_has_actor(t: &ObjectTable, unit: Datum) -> bool {
    let r = rec(t, "driver_has_actor", unit.raw());
    let driver = r.unit_field(UnitPart::DRIVER);
    let who = if driver.is_none() { r } else { rec(t, "driver_has_actor", driver.raw()) };
    !who.unit_field(UnitPart::ACTOR).is_none()
}

/// `c48f0`: `unit` rides a biped or a vehicle, and the seat it holds
/// (`seat_flags` answers a definition's seat record's flags word) has
/// bit 6 set.
pub fn seat_unclamped(t: &ObjectTable, unit: Datum, seat_flags: impl Fn(Datum, i16) -> u32) -> bool {
    if unit.is_none() {
        return false;
    }
    let r = rec(t, "seat_unclamped", unit.raw());
    let parent = r.field(ObjectCore::PARENT);
    if parent.is_none() {
        return false;
    }
    let holder = rec(t, "seat_unclamped", parent.raw());
    // `shl ebx, cl` masks the count to five bits.
    if (1u32 << (holder.field(ObjectCore::BODY_KIND) & 31)) & SEAT_HOLDERS == 0 {
        return false;
    }
    seat_flags(holder.field(ObjectCore::DEFINITION), r.unit_field(UnitPart::SEAT)) & SEAT_UNCLAMPED != 0
}

/// `c4970`: the aim's clamp runs. It does for a unit no player controls;
/// a controlled unit has it run unless it has a parent whose seat does not
/// clamp ([`seat_unclamped`]), and a controlled unit with no parent has it
/// not run.
pub fn clamp_runs(t: &ObjectTable, unit: Datum, seat_flags: impl Fn(Datum, i16) -> u32) -> bool {
    let r = rec(t, "clamp_runs", unit.raw());
    if r.unit_field(UnitPart::PLAYER).is_none() {
        return true;
    }
    if r.field(ObjectCore::PARENT).is_none() {
        return false;
    }
    !seat_unclamped(t, unit, seat_flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit_update::rec_mut;

    const AB: usize = 0x200;

    fn unit(kind: u8) -> ObjectRecord {
        let mut r = ObjectRecord::with_core(0, kind, 0x45c);
        r.set_field(ObjectCore::BODY_KIND, kind);
        r.set_unit_field(UnitPart::ACTOR, Datum::NONE);
        r.set_unit_field(UnitPart::PLAYER, Datum::NONE);
        r.set_unit_field(UnitPart::DRIVER, Datum::NONE);
        r.set_unit_field(UnitPart::SEAT, -1);
        r.set_field(ObjectCore::ANIMATION_MANAGER, AB as i16);
        r
    }

    fn add(t: &mut ObjectTable, r: ObjectRecord) -> Datum {
        Datum(t.alloc(r).expect("a free slot").raw())
    }

    #[test]
    fn the_overlay_name_needs_a_tick_word_and_a_named_first_channel() {
        let mut r = unit(0);
        // Zeroed: the tick word is 0 and the first channel's name is 0 with
        // word 6 zero, so the name is read.
        r.set_body_u32(AB + block::NAME_B, 0x77);
        assert_eq!(r.animation_overlay_name(), 0x77);
        r.set_body_u32(AB + block::TICKS, NONE);
        assert_eq!(r.animation_overlay_name(), NONE, "the tick word stops it");
        r.set_body_u32(AB + block::TICKS, 0);
        r.set_body_u32(AB + block::CHANNELS[0], NONE);
        assert_eq!(r.animation_overlay_name(), NONE, "an unnamed channel stops it");
        r.set_body_u32(AB + block::CHANNELS[0], 3);
        r.set_body_u16(AB + block::CHANNELS[0] + 6, 0xffff);
        assert_eq!(r.animation_overlay_name(), NONE, "a channel with no clip stops it");
    }

    #[test]
    fn the_overlay_test_reads_the_name_whatever_the_channel_says() {
        let mut r = unit(0);
        r.set_body_u32(AB + block::TICKS, NONE);
        r.set_body_u32(AB + block::NAME_B, 0x33);
        assert!(r.animation_overlay_is(&[1, 2, 0x33, 4, 5]));
        assert!(!r.animation_overlay_is(&[1, 2, 4, 5, 6]));
    }

    #[test]
    #[should_panic(expected = "no animation block")]
    fn a_body_with_no_animation_block_is_a_named_stop() {
        let mut r = unit(0);
        r.set_field(ObjectCore::ANIMATION_MANAGER, -1);
        r.animation_overlay_name();
    }

    #[test]
    fn the_ramp_is_held_while_its_limit_is_above_the_time_it_ran() {
        let mut r = unit(1);
        assert!(!r.vehicle_ramp_held(0.5, 10.0, 20.0), "kind 0 is no ramp");
        r.set_part_field(VehiclePart::RAMP_AGE, 4);
        // The short limit (3 s) is above the 2 s the ramp ran; the long one
        // (1 s) is not.
        for (kind, held) in [(1u8, true), (2, true), (3, false), (4, false)] {
            r.set_part_field(VehiclePart::RAMP_KIND, kind);
            assert_eq!(r.vehicle_ramp_held(0.5, 3.0, 1.0), held, "kind {kind}");
        }
        // 4 ticks of 0.5 s ran for 2 s: a limit of 2 no longer holds it.
        r.set_part_field(VehiclePart::RAMP_KIND, 1);
        assert!(!r.vehicle_ramp_held(0.5, 2.0, 9.0));
        r.set_part_field(VehiclePart::RAMP_KIND, 3);
        assert!(r.vehicle_ramp_held(0.5, 0.0, 2.5));
        assert!(!r.vehicle_ramp_held(f32::NAN, 9.0, 9.0), "an unordered compare is false");
    }

    #[test]
    fn the_driver_or_the_unit_itself_answers_for_an_actor() {
        let mut t = ObjectTable::default();
        let mut d = unit(0);
        d.set_unit_field(UnitPart::ACTOR, Datum(5));
        let d = add(&mut t, d);
        let u = add(&mut t, unit(0));
        assert!(!driver_has_actor(&t, u));
        rec_mut(&mut t, "test", u.raw()).set_unit_field(UnitPart::DRIVER, d);
        assert!(driver_has_actor(&t, u), "the driver's actor");
        rec_mut(&mut t, "test", u.raw()).set_unit_field(UnitPart::ACTOR, Datum(9));
        rec_mut(&mut t, "test", d.raw()).set_unit_field(UnitPart::ACTOR, Datum::NONE);
        assert!(!driver_has_actor(&t, u), "the unit's own actor is not asked with a driver");
        rec_mut(&mut t, "test", u.raw()).set_unit_field(UnitPart::DRIVER, Datum::NONE);
        assert!(driver_has_actor(&t, u), "with no driver it is");
    }

    #[test]
    fn the_clamp_runs_by_player_parent_and_seat() {
        let flags = |def: Datum, seat: i16| if def == Datum(0x10) && seat == 2 { SEAT_UNCLAMPED } else { 0 };
        let mut t = ObjectTable::default();
        let mut holder = unit(1);
        holder.set_field(ObjectCore::DEFINITION, Datum(0x10));
        let holder = add(&mut t, holder);
        let u = add(&mut t, unit(0));
        assert!(clamp_runs(&t, u, flags), "no player");
        rec_mut(&mut t, "test", u.raw()).set_unit_field(UnitPart::PLAYER, Datum(1));
        assert!(!clamp_runs(&t, u, flags), "a player and no parent");
        let r = rec_mut(&mut t, "test", u.raw());
        r.set_field(ObjectCore::PARENT, holder);
        r.set_unit_field(UnitPart::SEAT, 1);
        assert!(clamp_runs(&t, u, flags), "the seat clamps");
        rec_mut(&mut t, "test", u.raw()).set_unit_field(UnitPart::SEAT, 2);
        assert!(!clamp_runs(&t, u, flags), "the seat is unclamped");
        // A holder of another kind has no seats.
        rec_mut(&mut t, "test", holder.raw()).set_field(ObjectCore::BODY_KIND, 5);
        assert!(clamp_runs(&t, u, flags));
        assert!(!seat_unclamped(&t, Datum::NONE, flags));
    }
}
