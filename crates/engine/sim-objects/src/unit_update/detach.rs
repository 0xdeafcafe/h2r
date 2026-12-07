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
//! delete, the give: [`UnitHost::detach_apply`]). A game with no rule
//! registered is asked for nothing, and Halo 2 has no rule, so a held action
//! stays the seat's own.

use guest_layout::Datum;
use sim_tags::formats::TagFormat;

use super::{UnitHost, rec, rec_mut};
use crate::detach_rules::{self, DetachRules};
use crate::{ObjectCore, UnitPart};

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
/// ([`detach_rules::registered`]) over the loaded map's tag formats
/// ([`sim_tags::formats::of`]).
pub async fn detach<H: UnitHost>(h: &mut H, unit: Datum) {
    hold(h, unit, &detach_rules::registered(), |d| sim_tags::formats::of(d.raw())).await
}

/// One tick of the trigger with `rules` and the format of each definition.
/// Does nothing for a unit that is not a player's seated in a parent, or
/// whose parent's definition no rule claims; when the action has been held
/// for the rule's ticks and the rule detaches the turret, the host exits
/// the seat, deletes the turret and gives the weapon.
pub async fn hold<H: UnitHost>(h: &mut H, unit: Datum, rules: &DetachRules, format: impl Fn(Datum) -> TagFormat) {
    // The cheap exit first: nothing held and nothing counted.
    let (pressed, counted, player, parent, seat) = {
        let r = rec(h.table(), "detach", unit.raw());
        (
            r.unit_field(UnitPart::CONTROL_FLAGS) & ACTION != 0,
            r.unit_field(UnitPart::DETACH_TICKS) != 0,
            r.unit_field(UnitPart::PLAYER),
            r.field(ObjectCore::PARENT),
            r.unit_field(UnitPart::SEAT),
        )
    };
    if !pressed {
        if counted {
            count(h, unit, false);
        }
        return;
    }
    if player.is_none() || parent.is_none() || seat == -1 {
        count(h, unit, false);
        return;
    }
    let def = rec(h.table(), "detach", parent.raw()).field(ObjectCore::DEFINITION);
    let Some(rule) = rules.claiming(format(def)) else {
        count(h, unit, false);
        return;
    };
    let ticks = count(h, unit, true).unwrap_or(0);
    if ticks < rule.hold_ticks() {
        return;
    }
    // Held long enough: count again from nothing whatever the answer.
    count(h, unit, false);
    let Some(path) = h.tag_path(def) else { return };
    let ammo = h.turret_ammo(parent);
    let Some(d) = rule.detach(&path, ammo) else { return };
    h.detach_apply(unit, parent, &d).await;
}
