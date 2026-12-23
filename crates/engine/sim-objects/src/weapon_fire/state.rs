//! The weapon's animation state setter `1058b0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`. The callees stay guest calls: the changed mark
//! `b7360`, the held test `101f20` (typed), `cd660`, the animation
//! start `1cd070` and the holder's notice `c9d00`.
//!
//! `1058b0 (stack: weapon, state, force byte) -> al`; `ret 0c`.
//!
//! | Step | Does |
//! |---|---|
//! | mark | `b7360(weapon)` |
//! | gate | without the force byte, a body state `+178` of 1 or 2 only moves up (`state >= +178`); any other non-zero state ends the call (answer 0) |
//! | animation | when the word `+12a` is not all ones, the animation block at the body plus that word is started with the state's selector (a table of eleven, [`SELECTORS`]) by `1cd070`; when it starts, `+178` takes the state; with a holder alive (`cd660`) the sound flags try the held variant first and the plain one after it fails |
//! | notice | when flags `+12c` bit 0 is set and `+154` is a handle, `c9d00(holder, weapon, state)` |
//!
//! The answer is 1 once the animation step is past (even with no holder to
//! notify), 0 for the gate's early outs. The rest of `eax` is the last
//! callee's; no caller reads it, so the kernel answers the byte.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, callee};
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::weapon::part::WeaponPart;

/// [`WeaponPart::FLAGS`] bit 0: the weapon is in a holder's hand.
const HELD: u32 = 1;
/// [`ObjectCore::ANIMATION_MANAGER`] when the weapon has no animation.
const NO_ANIMATION: i16 = -1;

/// The jump table at `105a50`: the animation selector of each state.
pub const SELECTORS: [u32; 11] = [
    0x0400_000c,
    0x0600_0006,
    0x0600_0007,
    0x0900_0004,
    0x0900_0005,
    0x0800_0002,
    0x0800_0002,
    0x0900_0009,
    0x0900_0009,
    0x0500_0024,
    0x0800_0025,
];

/// The selector that takes `0x96` for its fourth argument (the rest `0x82`).
const READY_SELECTOR: u32 = 0x0400_000c;
/// The sound flags when no holder is alive, and when one is.
const SOUND_PLAIN: u32 = 0x0700_0001;
const SOUND_HELD: u32 = 0x0400_054b;
const SOUND_BASE: u32 = 0x0700_0101;

/// `1058b0`: whether the call got past the gate.
pub async fn set_state<H: Callout>(h: &mut H, weapon: u32, state: u32, force: u8) -> bool {
    h.call("weapon set state mark b7360", GuestCall::new(callee::MARK_CHANGED).eax(weapon)).await;
    let b = h.body(Datum(weapon));
    if force == 0 {
        let current = h.field(kind_part(b), WeaponPart::STATE);
        if current != 0 {
            if !(0..=2).contains(&current) {
                return false;
            }
            if (state as i32) < current {
                return false;
            }
        }
    }
    if h.field(b, ObjectCore::ANIMATION_MANAGER) != NO_ANIMATION {
        let animation = b.wrapping_add(i32::from(h.field(b, ObjectCore::ANIMATION_MANAGER)) as u32);
        let selector = *SELECTORS
            .get(state as usize)
            .unwrap_or_else(|| panic!("weapon set state 1058b0: state {state:#x} is outside the jump table at 105a50"));
        let fourth = if selector == READY_SELECTOR { 0x96 } else { 0x82 };
        let held = h.call("weapon set state held 101f20", GuestCall::new(callee::HELD_BY).eax(weapon)).await.eax;
        let mut sound = SOUND_PLAIN;
        if held != NONE {
            let acts = h.call("weapon set state can act cd660", GuestCall::new(callee::UNIT_CAN_ACT).eax(held)).await.eax;
            if acts & 0xff != 0 {
                sound = SOUND_HELD;
            }
        }
        let start = |sound: u32| GuestCall::new(callee::ANIMATION_START).eax(selector).ecx(animation).args([SOUND_BASE, sound, SOUND_PLAIN, fourth, 0x3f]);
        let started = h.call("weapon set state animation 1cd070", start(sound)).await.eax & 0xff != 0;
        if started {
            h.set_field(kind_part(b), WeaponPart::STATE, state as i32);
        } else if sound == SOUND_HELD {
            let again = h.call("weapon set state animation again 1cd070", start(SOUND_PLAIN)).await.eax & 0xff != 0;
            if again {
                h.set_field(kind_part(b), WeaponPart::STATE, state as i32);
            }
        }
    }
    let b = h.body(Datum(weapon));
    if h.field(kind_part(b), WeaponPart::FLAGS) & HELD != 0 {
        let holder = h.field(kind_part(b), WeaponPart::HOLDER);
        if holder != NONE {
            h.call("weapon set state notice c9d00", GuestCall::new(callee::HOLDER_NOTICE).args([holder, weapon, state])).await;
        }
    }
    true
}
