//! The biped's part of its body and the functions that read it as typed
//! methods of [`ObjectRecord`].

use guest_layout::Off;

use crate::ObjectCore;
use crate::biped_leaves::{self, Airborne};
use crate::table::ObjectRecord;

guest_layout::record! {
    /// A biped body's kind part: the bytes from `+12c` to `+3dd`. Offsets
    /// count from the start of the part ([`ObjectRecord::part_field`]); the
    /// comment on each gives the body's.
    pub struct BipedPart: 0x2b1, storage = bytes {
        /// Body `+348`: bit 0 says the biped may land (`e4050`), bit 1 that it is falling, bit 6 a landing is forced, bit 7 the post update's guard, bit 13 (as a word) the crouch is forced.
        flags @ (0x348 - 0x12c): u8,
        /// Body `+349`: bit 3 and bit 4 are the post update's per-tick marks, bit 7 the AI hook's.
        marks @ (0x349 - 0x12c): u8,
        /// Body `+34a`: the animation kind (`dd300`).
        animation_kind @ (0x34a - 0x12c): u8,
        /// Body `+34b`: non-zero in state 3.
        state3_flag @ (0x34b - 0x12c): u8,
        /// Body `+34c`: the landing's kind, all ones when idle.
        landing_kind @ (0x34c - 0x12c): u16,
        /// Body `+34e`.
        landing_phase @ (0x34e - 0x12c): u8,
        /// Body `+34f`: the landing's ticks.
        landing_ticks @ (0x34f - 0x12c): u8,
        /// Body `+354`: the ground contact's surface, none when absent.
        ground_surface @ (0x354 - 0x12c): u32,
        /// Body `+358`: cleared with the other contact words.
        ground_aux @ (0x358 - 0x12c): u32,
        /// Body `+35c`: the structure surface's BSP index, none otherwise.
        ground_structure @ (0x35c - 0x12c): u32,
        /// Body `+360`: the ground object, none otherwise.
        ground_object @ (0x360 - 0x12c): u32,
        /// Body `+364`: the ground object's part key.
        ground_key @ (0x364 - 0x12c): u32,
        /// Body `+368`: the world position the post update takes.
        world_position @ (0x368 - 0x12c): [u32; 3],
        /// Body `+374`: the contact's second vector, normalised.
        contact_normal @ (0x374 - 0x12c): [u32; 3],
        /// Body `+380`: the contact's first vector.
        contact_vector @ (0x380 - 0x12c): [u32; 3],
        /// Body `+38c`: the tick the stuck report last fired.
        stuck_stamp @ (0x38c - 0x12c): u32,
        /// Body `+390`: the seat's target object (state 6), none without one.
        seat_target @ (0x390 - 0x12c): u32,
        /// Body `+394`: the contact the counter counts.
        contact_last @ (0x394 - 0x12c): u32,
        /// Body `+398`: the contact counter, signed.
        contact_counter @ (0x398 - 0x12c): u8,
        /// Body `+399`: ticks since the biped left the ground, signed (`e4050` compares it with the landing delay).
        airborne_ticks @ (0x399 - 0x12c): i8,
        /// Body `+39a`: ticks falling, signed.
        fall_ticks @ (0x39a - 0x12c): u8,
        /// Body `+39b`: the animation state's counter, signed.
        animation_ticks @ (0x39b - 0x12c): u8,
        /// Body `+39c`: ticks since the jump, signed, to `7f`.
        jump_ticks @ (0x39c - 0x12c): u8,
        /// Body `+39d`: the timer's counter.
        timer_counter @ (0x39d - 0x12c): u8,
        /// Body `+39e`: the jump gate's ticks, signed, to `7f`.
        jump_gate @ (0x39e - 0x12c): u8,
        /// Body `+39f`: the fall impact's weight, signed.
        impact_weight @ (0x39f - 0x12c): u8,
        /// Body `+3a0`: state 2's scale, handed to its movement finisher.
        state2_scale @ (0x3a0 - 0x12c): f32,
        /// Body `+3a4`: a ramp the movement step walks by the unit's control flags: down to a floor, up to 1, or toward 0.
        ramp @ (0x3a4 - 0x12c): f32,
        /// Body `+3a8`: ticks the step word has held, cleared while `step_kind` is set.
        step_count @ (0x3a8 - 0x12c): u8,
        /// Body `+3a9`: the step word's animation kind (`dd300`).
        step_kind @ (0x3a9 - 0x12c): u8,
        /// Body `+3aa`: the crouch counter, signed; walks to zero unless the crouch is forced.
        crouch_count @ (0x3aa - 0x12c): u8,
        /// Body `+3ab`: the stuck counter.
        stuck_count @ (0x3ab - 0x12c): u8,
        /// Body `+3c8`: the look's first-frame flag.
        look_primed @ (0x3c8 - 0x12c): u8,
        /// Body `+3cc`: the look result's three floats.
        look_result @ (0x3cc - 0x12c): [u32; 3],
        /// Body `+3dc`: the movement state; 1 and 3 are the airborne ones.
        state @ (0x3dc - 0x12c): u8,
    }
}

/// Fields of the biped's body past its part's end, and bytes of the shared
/// part the biped kernels read that no record names. Offsets are the body's.
pub mod tail {
    use guest_layout::Off;

    /// Body `+348` as a word: bit 9 (byte `+349` bit 1) lifts the body and its nodes.
    pub const FLAGS_WORD: Off<u16> = Off::new(0x348);
    /// Body `+3ff`: the index of the biped's entry in the definition's dead sphere table.
    pub const ANIMATION_ENTRY: Off<u8> = Off::new(0x3ff);
    /// Body `+448`: the tick state 3 started its animation.
    pub const STATE3_STAMP: Off<u32> = Off::new(0x448);
    /// Body `+346`: the signed offset of the movement block.
    pub const MOVEMENT_BLOCK: Off<i16> = Off::new(0x346);
    /// Body `+3f9`: non-zero keeps the default reach off.
    pub const NO_DEFAULT_REACH: Off<u8> = Off::new(0x3f9);
    /// Body `+3f8`: non-zero with the forced crouch.
    pub const CROUCH_FORCED: Off<u8> = Off::new(0x3f8);
    /// Body `+404`: a word whose being set gates the state 3 physics input.
    pub const STATE3_WORD: Off<u32> = Off::new(0x404);
    /// Body `+408`: stored at the physics record's `+44` in state 1.
    pub const STATE1_WORD: Off<u32> = Off::new(0x408);
    /// Body `+45c`: the speed the landing update takes.
    pub const SPEED: Off<f32> = Off::new(0x45c);
    /// Body `+3ec`: the state 2 timer block (its address only).
    pub const TIMER_BLOCK: u32 = 0x3ec;
    /// Body `+bc`: the game tick the post update stamps.
    pub const TICK_STAMP: Off<u32> = Off::new(0xbc);
    /// Body `+110`: the orientation block's size in bytes, signed.
    pub const ORIENTATION_BYTES: Off<u16> = Off::new(0x110);
    /// Body `+10e`: the orientations' offset from the body, signed.
    pub const ORIENTATION_OFFSET: Off<i16> = Off::new(0x10e);
    /// Body `+112`: the node word the timer update tests.
    pub const NODE_WORD: Off<u16> = Off::new(0x112);
    /// Body `+34b` of a vehicle: the seat timer.
    pub const VEHICLE_SEAT_TIMER: Off<u8> = Off::new(0x34b);
    /// Body `+7c` of the animation block: its name.
    pub const BLOCK_NAME: u32 = 0x7c;
}

/// Body `+c1`: bit 0 latches the early mover (the byte after the core's
/// `physics_flags`; `vehicle::LATCH` names the same byte).
pub const LATCH: Off<u8> = Off::new(0xc1);

impl ObjectRecord {
    /// `e4050`: the biped is airborne for the landing. Body `+c1` bit 0
    /// clear, `flags` bit 0 set, the airborne ticks at or past `ticks`
    /// (signed), the movement state 1 or 3 and no parent. `ticks` is
    /// evaluated only once the first two tests pass, as retail reads the
    /// game time then.
    pub fn biped_landing(&self, ticks: impl FnOnce() -> i32) -> bool {
        biped_leaves::airborne(
            &Airborne {
                physics_flags: self.field(LATCH),
                flags_348: self.part_field(BipedPart::FLAGS),
                counter: self.part_field(BipedPart::AIRBORNE_TICKS),
                state: self.part_field(BipedPart::STATE),
                parent: self.field(ObjectCore::PARENT).raw(),
            },
            ticks,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::Datum;

    fn biped() -> ObjectRecord {
        let mut r = ObjectRecord::with_core(0, 0, 0x45c);
        r.set_part_field(BipedPart::FLAGS, 1);
        r.set_part_field(BipedPart::AIRBORNE_TICKS, 5);
        r.set_part_field(BipedPart::STATE, 3);
        r
    }

    #[test]
    fn landing_reads_the_parts_it_names() {
        let mut r = biped();
        assert!(r.biped_landing(|| 5));
        assert!(!r.biped_landing(|| 6));
        r.set_part_field(BipedPart::STATE, 2);
        assert!(!r.biped_landing(|| 0));
        r.set_part_field(BipedPart::STATE, 1);
        assert!(r.biped_landing(|| 0));
        r.set_field(ObjectCore::PARENT, Datum(7));
        assert!(!r.biped_landing(|| 0), "a parent keeps the biped up");
    }

    #[test]
    fn landing_reads_the_time_last() {
        let mut r = biped();
        r.set_field(LATCH, 1);
        assert!(!r.biped_landing(|| panic!("the latch stops the test first")));
        r.set_field(LATCH, 0);
        r.set_part_field(BipedPart::FLAGS, 0);
        assert!(!r.biped_landing(|| panic!("the flag stops the test first")));
    }

    #[test]
    fn the_part_lines_up_with_the_body() {
        let r = biped();
        assert_eq!(r.body[0x348], 1);
        assert_eq!(r.body[0x399], 5);
        assert_eq!(r.body[0x3dc], 3);
    }
}
