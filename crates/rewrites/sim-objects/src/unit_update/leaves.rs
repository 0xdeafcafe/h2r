//! The unit update's guest leaves that need the host for the one thing
//! outside the table (docs/rewrites/sim-world/sim-world-design.md, slice K1): each is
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
//! | `d0d20` | [`control_read`] |
//! | `d0c10` | [`control_begin`] |
//! | `d1080` | [`control_frame`] |
//! | `cbec0` | [`crate::ObjectRecord::grenade_pick`] |

use guest_layout::Datum;

use super::{ControlFrame, UnitHost, rec, rec_mut};
use crate::{ObjectCore, UnitPart};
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

/// The four controller binding calls `d0d20` makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlCall {
    /// `a94b0`: the unit's player stops controlling it.
    Release,
    /// `a9440`: the unit is attached to the player `datum`.
    Attach,
    /// `a7bc0`: the unit gives back its controller slot.
    Free,
    /// `a9500`: the unit takes the controller slot `datum`.
    Bind,
}

/// The game phase `d0d20`, `d0c10` run only in.
const PHASE_CONTROL: u8 = 4;

/// `d0d20(unit)`: in game phase 4, when the player the unit has is not the
/// one it was last bound to, the old binding is released (when there is a
/// player) and the last player, when the player array still holds it, is
/// attached; then when the unit's controller slot is not the last one it
/// gave, that is freed (when it has one) and the last slot, when there is
/// one, bound.
pub async fn control_read<H: UnitHost>(h: &mut H, unit: Datum) {
    if h.game_phase() != PHASE_CONTROL {
        return;
    }
    let u = unit.raw();
    let (player, last_player) = {
        let r = rec(h.table(), "control_read", u);
        (r.unit_field(UnitPart::PLAYER), r.unit_field(UnitPart::LAST_PLAYER))
    };
    if player != last_player {
        if !player.is_none() {
            h.control_call(ControlCall::Release, unit, Datum::NONE).await;
        }
        let last = rec(h.table(), "control_read", u).unit_field(UnitPart::LAST_PLAYER);
        if !last.is_none() && h.player_datum_valid(last) {
            h.control_call(ControlCall::Attach, unit, last).await;
        }
    }
    let (slot, last_slot) = {
        let r = rec(h.table(), "control_read", u);
        (r.unit_field(UnitPart::CONTROL_SLOT), r.unit_field(UnitPart::LAST_CONTROL_SLOT))
    };
    if slot != last_slot {
        if !slot.is_none() {
            h.control_call(ControlCall::Free, unit, Datum::NONE).await;
        }
        let last = rec(h.table(), "control_read", u).unit_field(UnitPart::LAST_CONTROL_SLOT);
        if !last.is_none() {
            h.control_call(ControlCall::Bind, unit, last).await;
        }
    }
}

/// The unit states `d0c10` tests and sets.
const STATE_SEATED: u32 = 0x1f;
const STATE_A: u32 = 0x1d;
const STATE_B: u32 = 0x1e;
const STATE_C: u32 = 0x20;
/// The state word `e6900` is given: a seat change.
const STATE_SEAT_CHANGE: u32 = 0x1c;

/// `d0c10(unit)`: in game phase 4. A unit in a seat of a parent other than
/// the one (and seat) its control had last clears state `0x1f` (when set and
/// it had no last parent) and sets state `0x1e` unless one of `0x1d`,
/// `0x1e` and `0x20` is set. A unit with no parent that had a last parent
/// then applies the seat change (`e6900`) with the last parent and seat.
pub async fn control_begin<H: UnitHost>(h: &mut H, unit: Datum) {
    if h.game_phase() != PHASE_CONTROL {
        return;
    }
    let u = unit.raw();
    let (parent, seat, last_parent, last_seat) = {
        let r = rec(h.table(), "control_begin", u);
        (
            r.field(ObjectCore::PARENT),
            r.unit_field(UnitPart::SEAT),
            r.unit_field(UnitPart::LAST_PARENT),
            r.unit_field(UnitPart::LAST_SEAT),
        )
    };
    if !parent.is_none() && seat != -1 && !(parent == last_parent && seat == last_seat) {
        if rec(h.table(), "control_begin", u).unit_state(STATE_SEATED) && last_parent.is_none() {
            h.state_clear(unit, STATE_SEATED).await;
        }
        let set = |h: &H, n| rec(h.table(), "control_begin", u).unit_state(n);
        if !set(h, STATE_A) && !set(h, STATE_B) && !set(h, STATE_C) {
            h.state_set(unit, STATE_B).await;
        }
    }
    let (parent, last_parent, last_seat, seated) = {
        let r = rec(h.table(), "control_begin", u);
        (
            r.field(ObjectCore::PARENT),
            r.unit_field(UnitPart::LAST_PARENT),
            r.unit_field(UnitPart::LAST_SEAT),
            r.unit_state(STATE_SEATED),
        )
    };
    if parent.is_none() && !last_parent.is_none() {
        h.state_apply(unit, STATE_SEAT_CHANGE, last_parent.raw(), last_seat as u16, seated).await;
    }
}

/// `d1080(unit, &frame, &gains) -> al`: the unit's control frame and gains.
/// A unit with no parent, or in no seat, has its own: scale 1, the
/// forward and up of its record, its world position (`b9dd0`), and the
/// five floats of its definition at `+0xf0`. A unit in a seat has the
/// frame of the seat's marker on its parent (`b8d30`), the parent's world
/// position, and the five floats of the seat's record at `+0x24`; none when
/// the parent has no such marker. The frame's second axis is not written
/// for the first: it is zero.
pub async fn control_frame<H: UnitHost>(h: &mut H, unit: Datum) -> Option<ControlFrame> {
    let u = unit.raw();
    let (parent, seat) = {
        let r = rec(h.table(), "control_frame", u);
        (r.field(ObjectCore::PARENT), r.unit_field(UnitPart::SEAT))
    };
    if parent.is_none() || seat == -1 {
        let position = h.object_position(unit).await;
        let r = rec(h.table(), "control_frame", u);
        let (forward, up, def) = (r.field(ObjectCore::FORWARD), r.field(ObjectCore::UP), r.field(ObjectCore::DEFINITION));
        let g = h.control_gains(def);
        return Some(ControlFrame {
            scale: 1.0,
            axes: [forward, [0.0; 3], up],
            position,
            gains: [g[0], g[1], g[2]],
            limits: [g[3], g[4]],
        });
    }
    let vehicle = rec(h.table(), "control_frame", parent.raw()).field(ObjectCore::DEFINITION);
    let (marker, g) = h.seat_control(vehicle, seat);
    let m = h.marker_matrix(parent, marker).await?;
    let parent = rec(h.table(), "control_frame", u).field(ObjectCore::PARENT);
    let position = h.object_position(parent).await;
    Some(ControlFrame {
        scale: m[0],
        axes: [[m[1], m[2], m[3]], [m[4], m[5], m[6]], [m[7], m[8], m[9]]],
        position,
        gains: [g[0], g[1], g[2]],
        limits: [g[3], g[4]],
    })
}
