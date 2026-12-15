//! `110ab0 (unit: stack 0) -> al; ret 4`: whether the unit's animations hold
//! its weapons back, with its one callee `c70b0` (docs/engine/sim-bridge/
//! lifted-to-rust-map.md, "Unit callouts"). Read at its address with
//! `h2 disasm`. It calls no guest code.
//!
//! 1. Two tests of the unit, made only when it has a player (`+13c`): the
//!    weapons are spent (the held weapon's word `+17c` is not above 0 and
//!    the left-hand weapon's, when it has one, is not above 0 either), and
//!    the animation block's byte `+14` has bit 4.
//! 2. `c70b0`: the overlay name (`+7c` of the animation block) is one of
//!    the image's five (`c7070`) or of `c70b0`'s three immediates. Then the
//!    answer is 1; otherwise the overlay name picks it from the first
//!    switch's two sets.
//! 3. The channels block's name (`+a4`) picks it again from the second
//!    switch's two sets; any other name keeps it.
//!
//! The sets are the case labels of the two switches, immediates in the
//! code (the jumps compare them signed; the sets are exact).

use guest_layout::Datum;

use super::{UnitHost, rec, weapon_in};
use crate::unit_part::UnitPart;
use crate::{ObjectCore, ObjectRecord};

/// `c70b0`'s three names (`c70df`, `c70e7`, `c70ef`).
const OVERLAY_HOLDS: [u32; 3] = [0x0800_00c4, 0x0400_004a, 0x0500_00c3];

/// The overlay names after which the answer is the block bit's clear
/// (`110c06`).
const OVERLAY_BIT: [u32; 39] = [
    0x0400_004a, 0x0400_076c, 0x0400_076d, 0x0500_00c3, 0x0500_0768, 0x0500_0769, 0x0500_076a, 0x0500_076b,
    0x0600_005f, 0x0600_008c, 0x0600_00cc, 0x0600_00cd, 0x0600_06ac, 0x0700_002c, 0x0700_0543, 0x0700_076e,
    0x0800_00c4, 0x0800_076f, 0x0900_0011, 0x0900_0012, 0x0a00_0010, 0x0a00_0013, 0x0a00_002d, 0x0a00_003e,
    0x0a00_022d, 0x0a00_0767, 0x0b00_002e, 0x0b00_022e, 0x0b00_05b8, 0x0c00_0043, 0x0c00_05b7, 0x0d00_002b,
    0x0d00_0042, 0x0d00_022c, 0x0e00_002a, 0x0e00_003b, 0x0e00_00c3, 0x0f00_003a, 0x1000_003c,
];

/// The overlay names after which the answer is the weapons' not being
/// spent (`110e5c`).
const OVERLAY_SPENT: [u32; 17] = [
    0x0500_000a, 0x0500_0024, 0x0a00_0040, 0x0a00_05b9, 0x0b00_05b2, 0x0c00_0073, 0x0c00_0075, 0x0c00_0077,
    0x0c00_06b3, 0x0c00_06cd, 0x0d00_0021, 0x0e00_0038, 0x0e00_067d, 0x1000_006c, 0x1100_0074, 0x1100_0076,
    0x1400_05b3,
];

/// The channels block's names after which the answer is the block bit's
/// clear (`110f47`).
const CHANNEL_BIT: [u32; 3] = [0x0a00_022d, 0x0b00_022e, 0x0d00_022c];

/// The channels block's names after which the answer is the weapons' not
/// being spent (`110fa1`): the first switch's set less `0x5000024`.
const CHANNEL_SPENT: [u32; 16] = [
    0x0500_000a, 0x0a00_0040, 0x0a00_05b9, 0x0b00_05b2, 0x0c00_0073, 0x0c00_0075, 0x0c00_0077, 0x0c00_06b3,
    0x0c00_06cd, 0x0d00_0021, 0x0e00_0038, 0x0e00_067d, 0x1000_006c, 0x1100_0074, 0x1100_0076, 0x1400_05b3,
];

/// The animation block's offset in the body (`movsx` of the core's word).
fn block(r: &ObjectRecord) -> i64 {
    i64::from(r.field(ObjectCore::ANIMATION_MANAGER))
}

/// A word of `r` at `block + off`, read as retail reads it; outside the
/// body is a named stop.
fn at_u32(r: &ObjectRecord, base: i64, off: i64, what: &str) -> u32 {
    let at = usize::try_from(base + off).ok().filter(|a| a + 4 <= r.body.len());
    r.body_u32(at.unwrap_or_else(|| panic!("unit_update::weapon_hold: the {what} at body{:+#x} is outside the body", base + off)))
}

/// The word `+17c` of the weapon in slot `slot` (none or no weapon: none).
fn rounds<H: UnitHost + ?Sized>(h: &H, unit: Datum, slot: i8) -> Option<i16> {
    if slot == -1 {
        return None;
    }
    let weapon = weapon_in(rec(h.table(), "weapon_hold", unit.raw()), "weapon_hold", unit, slot);
    if weapon.is_none() {
        return None;
    }
    Some(rec(h.table(), "weapon_hold", weapon.raw()).body_u16(0x17c) as i16)
}

/// `c70b0 (eax unit) -> al`: the overlay name is one of `c7070`'s five or
/// `c70b0`'s three.
pub fn overlay_holds<H: UnitHost + ?Sized>(h: &H, unit: Datum) -> bool {
    let r = rec(h.table(), "weapon_hold", unit.raw());
    if r.animation_overlay_is(&h.link_names()) {
        return true;
    }
    OVERLAY_HOLDS.contains(&at_u32(r, block(r), 0x7c, "overlay name"))
}

/// `110ab0`: whether the unit's animations hold its weapons back.
pub fn weapon_hold<H: UnitHost + ?Sized>(h: &H, unit: Datum) -> bool {
    let u = unit.raw();
    let r = rec(h.table(), "weapon_hold", u);
    let channels = i64::from(r.unit_field(UnitPart::CHANNELS_OFFSET));
    let channel_name = at_u32(r, channels, 0xa4, "channels block's name");
    let overlay = at_u32(r, block(r), 0x7c, "overlay name");
    let (mut spent, mut bit) = (false, false);
    if !r.unit_field(UnitPart::PLAYER).is_none() {
        let (held, left) = (r.unit_field(UnitPart::WEAPON_INDEX), r.unit_field(UnitPart::LEFT_WEAPON_INDEX));
        spent = rounds(h, unit, held).is_some_and(|n| n <= 0);
        if rounds(h, unit, left).is_some_and(|n| n > 0) {
            spent = false;
        }
        let r = rec(h.table(), "weapon_hold", u);
        let flag = usize::try_from(block(r) + 0x14).unwrap_or_else(|_| panic!("unit_update::weapon_hold: no animation block"));
        bit = r.body_u8(flag) & 0x10 != 0;
    }
    let mut held = false;
    if overlay_holds(h, unit) {
        held = true;
    } else if OVERLAY_BIT.contains(&overlay) {
        held = !bit;
    } else if OVERLAY_SPENT.contains(&overlay) {
        held = !spent;
    }
    if CHANNEL_SPENT.contains(&channel_name) {
        held = !spent;
    } else if CHANNEL_BIT.contains(&channel_name) {
        held = !bit;
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sets_are_apart_and_the_second_spent_set_is_the_first_less_one() {
        for n in OVERLAY_BIT {
            assert!(!OVERLAY_SPENT.contains(&n), "{n:#x} is in both");
        }
        let less: Vec<u32> = OVERLAY_SPENT.iter().copied().filter(|&n| n != 0x0500_0024).collect();
        assert_eq!(less, CHANNEL_SPENT);
        for n in CHANNEL_BIT {
            assert!(OVERLAY_BIT.contains(&n));
        }
    }
}
