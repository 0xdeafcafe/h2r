//! The unit update's guest leaves that need the host for the one thing
//! outside the table (docs/engine/sim-world-design.md, slice K1): each is
//! retail's function written over the unit's record ([`crate::kinds::unit`]
//! holds the parts that read only records), with the host answering the
//! animation graph, the tag data and the image's constants, and the guest
//! functions that are not leaves of the unit's own (the animation step
//! `1d9240`, the delay's notice `d6660` and `d7b80`) as narrow callouts.
//!
//! | Retail | Here |
//! |---|---|
//! | `10f720` | [`link_state`] |
//! | `1143d0` | [`stance_ok`] |
//! | `113d20`, `113d60` | [`gate_step`] |
//! | `d1540` | [`finish`] |
//! | `cffc0` | [`delay_ended`] |
//! | `cbec0` | [`crate::ObjectRecord::grenade_pick`] |

use guest_layout::Datum;

use super::{UnitHost, rec, rec_mut};
use crate::UnitPart;
use crate::kinds::unit::{wake, weapon_hand_flag};

/// The unit flags `cffc0` clears (bits 21 and 5: the first twice, as
/// retail's two stores do).
const DELAY_CLEARS: u32 = 0x0020_0020;
/// The core flags byte (`+0x10a`) `cffc0` clears bit 7 of, tests bit 2 of
/// and sets bit 5 of.
const CORE_FLAGS_BYTE: usize = 0x10a;
/// The game phase byte `cffc0` does nothing in.
const PHASE_NO_DELAY: u8 = 4;

/// `10f720(linked, 1) -> eax`: where the linked unit's first channel is in
/// its animation, 0 when it has none, else 1 or 2.
pub async fn link_state<H: UnitHost>(h: &mut H, linked: Datum) -> u32 {
    let Some(probe) = rec(h.table(), "link_state", linked.raw()).animation_phase_probe() else {
        return 0;
    };
    let marker = h.animation_marker(probe.graph, probe.packed, true).await;
    let (time, rate) = h.link_phase_scales();
    rec(h.table(), "link_state", linked.raw()).animation_phase(marker, time, rate)
}

/// `1143d0(unit) -> al`: the unit's stance is fine. A unit that is none,
/// or whose animation names none of the two stances, passes; the others
/// pass when [`link_state`] answers the state the stance needs.
pub async fn stance_ok<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    if unit.is_none() {
        return true;
    }
    let names = h.stance_names();
    let Some(state) = rec(h.table(), "stance_ok", unit.raw()).stance_state_needed(names) else {
        return true;
    };
    link_state(h, unit).await == state
}

/// `113d20(unit, half)` (`up` false) and `113d60(unit, half)` (`up`
/// true): the unit's channels block steps its gate by the host's half. A
/// unit that is none is left.
pub async fn gate_step<H: UnitHost>(h: &mut H, unit: Datum, up: bool) {
    if !unit.is_none() {
        h.channel_step(unit, up).await;
    }
}

/// `d1540(unit)`: the state update's last call. A unit holding two weapons
/// that both pass the hand test (`101640`) is left; any other sets state
/// `0x13`.
pub async fn finish<H: UnitHost>(h: &mut H, unit: Datum) {
    let Some((a, b)) = rec(h.table(), "finish", unit.raw()).held_pair() else {
        return;
    };
    for weapon in [a, b] {
        let def = rec(h.table(), "finish", weapon.raw()).field(crate::ObjectCore::DEFINITION);
        if !weapon_hand_flag(h.weapon_def_flags(def)) {
            h.state_set(unit, 0x13).await;
            return;
        }
    }
}

/// `cffc0(unit)`: the delayed effect runs, in every game phase but 4. The
/// unit's flags lose bits 21 and 5, and its core flags byte bit 7. With an
/// effect in the globals (`delay_effect`, none for none) the host builds and
/// runs its notice (`d6660`, `d7b80`). A unit whose core flags byte has
/// bit 2 clear then gets bit 5 and is woken (`b7360`).
pub async fn delay_ended<H: UnitHost>(h: &mut H, unit: Datum) {
    if h.game_phase() == PHASE_NO_DELAY {
        return;
    }
    {
        let r = rec_mut(h.table_mut(), "delay_ended", unit.raw());
        let flags = r.unit_field(UnitPart::FLAGS);
        r.set_unit_field(UnitPart::FLAGS, flags & !DELAY_CLEARS);
        let byte = r.body_u8(CORE_FLAGS_BYTE);
        r.set_body_u8(CORE_FLAGS_BYTE, byte & 0x7f);
    }
    let effect = h.delay_effect();
    if !effect.is_none() {
        h.delay_notice(unit, effect).await;
    }
    let r = rec_mut(h.table_mut(), "delay_ended", unit.raw());
    let byte = r.body_u8(CORE_FLAGS_BYTE);
    if byte >> 2 & 1 == 0 {
        r.set_body_u8(CORE_FLAGS_BYTE, byte | 0x20);
        wake(h.table_mut(), unit);
    }
}
