//! The turret detach trigger (docs/games/h3/vehicles.md, "Detaching a
//! turret"): a player seated in a turret whose game registered a
//! [`DetachRule`](crate::detach_rules::DetachRule) for the turret's
//! definition, who holds the action button for the rule's ticks, leaves the
//! seat, and the turret is deleted and replaced by the weapon the rule
//! names, with the turret's rounds.
//!
//! The button is the unit's own control flags ([`ACTION`] in
//! `UnitPart::control_flags`), which every player's input writes on the
//! machine that runs the sim, so a remote player's hold counts as the local
//! one's. The held ticks are a word of the unit's record
//! (`UnitPart::detach_ticks`), so a save, a restore and the world hash carry
//! them. The host answers what is read of the guest (the definition's path,
//! the turret's rounds) and makes what is done to it (the seat exit, the
//! delete, the give: [`UnitHost::detach_apply`]). The seat must have Halo 3's
//! `allows exit and detach` ([`seat_ext::allows_detach`]); one without it
//! exits as a tap does. A game with no rule
//! registered is asked for nothing, and Halo 2 has no rule, so a held action
//! stays the seat's own.

use guest_layout::Datum;
use crate::bridge::{self, Capability};
use crate::movement::MovementModel;

use super::{UnitHost, rec, rec_mut};
use crate::detach_rules::{self, Ammo, DetachRule, DetachRules};
use crate::seat_ext;
use crate::{ObjectCore, ObjectTable, UnitPart};

/// The action button's bit in the unit's control flags.
///
/// Read from the control update `185be0` (Ghidra, Halo 2's XBE): it builds
/// the control word the entry carries to `c6de0` (`1505f0` copies the entry's
/// word 0 into the packet, `c6de0` into body `+0x14c`, `UnitPart::
/// control_flags`). Its jump (bit 1) and flashlight (bit 2) are the bits
/// `biped::post` and `unit_update::light` read, so it is this word. One
/// held button index sets four bits together (`0x800`, `0x4000`, `0x20000`,
/// `0x200000`, with a held latch at the player's `+0x90`); the engine reads
/// bits 11 and 14 as other states, so the trigger takes bit 21. Bit 3, the
/// first guess, is never set by `185be0`. Not verified: that this index is X
/// in the layouts; check it in a game (the unit's control flags while X is
/// held).
pub const ACTION: u32 = 1 << 21;

/// The ticks `unit` has held the action, kept in its record, after this
/// tick; `None` when it is not held (a count left behind is cleared).
fn count<H: UnitHost>(h: &mut H, unit: Datum, pressed: bool) -> Option<u16> {
    let r = rec_mut(h.table_mut(), "detach", unit.raw());
    let old = r.unit_field(UnitPart::DETACH_TICKS);
    if !pressed {
        if old != 0 {
            r.set_unit_field(UnitPart::DETACH_TICKS, 0);
        }
        return None;
    }
    let n = old.saturating_add(1);
    r.set_unit_field(UnitPart::DETACH_TICKS, n);
    Some(n)
}

/// One tick of the trigger with the process's rule
/// ([`detach_rules::registered`]) over each definition's model word
/// ([`data_of`]).
pub async fn detach<H: UnitHost>(h: &mut H, unit: Datum) {
    hold(h, unit, &detach_rules::registered(), data_of).await
}

/// The model word a turret definition's data is in ([`bridge::model_of`]).
fn data_of(def: Datum) -> MovementModel {
    bridge::model_of(Capability::VehicleDetach, def.raw())
}

/// The rule that serves the turret `parent` the player's unit sits in, when
/// that turret detaches: the router gives its data's word a rule that names
/// its path.
fn detachable<'r>(
    rules: &'r DetachRules,
    def: Datum,
    data: &impl Fn(Datum) -> MovementModel,
    path: &impl Fn(Datum) -> Option<String>,
) -> Option<&'r dyn DetachRule> {
    let rule = rules.rule(data(def), def.raw())?;
    let path = path(def)?;
    rule.detach(&path, Ammo::default()).map(|_| rule)
}

/// The seated player's unit, its parent and the parent's definition: `None`
/// for a unit that is not a player's, not seated, or whose parent is gone.
fn seated(t: &ObjectTable, unit: Datum) -> Option<(Datum, Datum)> {
    let r = t.by_raw(unit.raw())?;
    if r.unit_field(UnitPart::PLAYER).is_none() || r.unit_field(UnitPart::SEAT) == -1 {
        return None;
    }
    let parent = r.field(ObjectCore::PARENT);
    if parent.is_none() {
        return None;
    }
    Some((parent, t.by_raw(parent.raw())?.field(ObjectCore::DEFINITION)))
}

/// The seam of the players' tick (the entry's reply to the unit, which
/// takes the action's press as the seat's exit): whether `unit` sits in a
/// turret a rule detaches. Such a seat's exit waits for the release, so the
/// press must not leave it. When it holds, the held count starts at 1 (a
/// count the unit update's [`hold`] carries on, or releases as a tap), and
/// the caller clears the exit bits from the entry.
pub fn suppress_exit_with(
    t: &mut ObjectTable,
    unit: Datum,
    rules: &DetachRules,
    data: impl Fn(Datum) -> MovementModel,
    path: impl Fn(Datum) -> Option<String>,
) -> bool {
    let Some((_, def)) = seated(t, unit) else { return false };
    if detachable(rules, def, &data, &path).is_none() {
        return false;
    }
    let Some((h, _)) = t.at_slot_of(unit.raw()) else { return false };
    if let Some(r) = t.get_mut(h) {
        if r.unit_field(UnitPart::DETACH_TICKS) == 0 {
            r.set_unit_field(UnitPart::DETACH_TICKS, 1);
        }
    }
    true
}

/// [`suppress_exit_with`] over the process's rules, the definitions' model words
/// and paths.
pub fn suppress_exit(t: &mut ObjectTable, unit: Datum) -> bool {
    suppress_exit_with(
        t,
        unit,
        &detach_rules::registered(),
        data_of,
        |d| detach_rules::path_of(d.raw()),
    )
}

/// One tick of the trigger with `rules` and the model word of each definition.
/// Does nothing for a unit that is not a player's seated in a parent, or
/// whose parent is not a turret a rule detaches. While the action is held the
/// ticks count; at the rule's ticks the host exits the seat, deletes the
/// turret and gives the weapon. A release before that is a tap: the seat's
/// exit, held back by [`suppress_exit`], runs now ([`UnitHost::exit_request`]).
pub async fn hold<H: UnitHost>(h: &mut H, unit: Datum, rules: &DetachRules, data: impl Fn(Datum) -> MovementModel) {
    // The cheap exit first: nothing held and nothing counted.
    let (pressed, counted) = {
        let r = rec(h.table(), "detach", unit.raw());
        (r.unit_field(UnitPart::CONTROL_FLAGS) & ACTION != 0, r.unit_field(UnitPart::DETACH_TICKS) != 0)
    };
    if !pressed && !counted {
        return;
    }
    let Some((parent, def)) = seated(h.table(), unit) else {
        count(h, unit, false);
        return;
    };
    let path = h.tag_path(def);
    let Some(rule) = detachable(rules, def, &data, &|_| path.clone()) else {
        count(h, unit, false);
        return;
    };
    // A seat without Halo 3's `allows exit and detach` does not tear its
    // turret off: the press the players' seam held back leaves the seat as a
    // tap does, and the action held on it is the seat's own.
    let seat = rec(h.table(), "detach", unit.raw()).unit_field(UnitPart::SEAT);
    if !seat_ext::allows_detach(h.seat_flags(def, seat)) {
        if counted {
            count(h, unit, false);
            h.exit_request(unit).await;
        }
        return;
    }
    if !pressed {
        // Released: a tap leaves the seat, a count past the hold was
        // already taken.
        let ticks = rec(h.table(), "detach", unit.raw()).unit_field(UnitPart::DETACH_TICKS);
        count(h, unit, false);
        if ticks < rule.hold_ticks() {
            h.exit_request(unit).await;
        }
        return;
    }
    let ticks = count(h, unit, true).unwrap_or(0);
    if ticks < rule.hold_ticks() {
        return;
    }
    // Held long enough: count again from nothing whatever the answer.
    count(h, unit, false);
    let Some(path) = path else { return };
    let ammo = h.turret_ammo(parent);
    let Some(d) = rule.detach(&path, ammo) else { return };
    h.detach_apply(unit, parent, &d).await;
}
