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
        /// Body `+348`: bit 0 says the biped may land (`e4050`).
        flags @ (0x348 - 0x12c): u8,
        /// Body `+399`: ticks since the biped left the ground, signed
        /// (`e4050` compares it with the landing delay).
        airborne_ticks @ (0x399 - 0x12c): i8,
        /// Body `+3dc`: the movement state; 1 and 3 are the airborne ones.
        state @ (0x3dc - 0x12c): u8,
    }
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
