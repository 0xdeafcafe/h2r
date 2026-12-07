//! The turret detach trigger (docs/games/h3/vehicles.md, "Detaching a
//! turret"): a player seated in a turret whose game registered a
//! [`DetachRule`](crate::detach_rules::DetachRule) for the turret's
//! definition, who holds the action button for the rule's ticks, leaves the
//! seat, and the turret is deleted and replaced by the weapon the rule
//! names, with the turret's rounds.
//!
//! The update counts the held ticks per unit ([`HELD`]); the host answers
//! what is read of the guest (the button, the definition's path, the
//! turret's rounds) and makes what is done to it (the seat exit, the
//! delete, the give: [`UnitHost::detach_apply`]). A game with no rule
//! registered is asked for nothing but the button, and Halo 2 has no rule,
//! so a held action stays the seat's own.

use std::collections::BTreeMap;
use std::sync::Mutex;

use guest_layout::Datum;
use sim_tags::formats::TagFormat;

use super::{UnitHost, rec};
use crate::detach_rules::{self, DetachRules};
use crate::{ObjectCore, UnitPart};

/// The ticks the action has been held, by unit handle; a unit not holding
/// it has no entry.
static HELD: Held = Mutex::new(BTreeMap::new());

/// Held ticks by unit handle.
pub type Held = Mutex<BTreeMap<u32, u16>>;

/// Forgets every count (a new game).
pub fn reset() {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The ticks `unit` has held the action after this tick; `None`, and the
/// count forgotten, when it is not held.
fn count(counts: &Held, unit: u32, pressed: bool) -> Option<u16> {
    let mut all = counts.lock().unwrap_or_else(|e| e.into_inner());
    if !pressed {
        all.remove(&unit);
        return None;
    }
    let n = all.entry(unit).or_insert(0);
    *n = n.saturating_add(1);
    Some(*n)
}

/// One tick of the trigger with the process's rule
/// ([`detach_rules::registered`]) over the loaded map's tag formats
/// ([`sim_tags::formats::of`]).
pub async fn detach<H: UnitHost>(h: &mut H, unit: Datum) {
    hold(h, unit, &HELD, &detach_rules::registered(), |d| sim_tags::formats::of(d.raw())).await
}

/// One tick of the trigger with the held `counts`, `rules` and the format of
/// each definition.
/// Does nothing for a unit that is not a player's seated in a parent, or
/// whose parent's definition no rule claims; when the action has been held
/// for the rule's ticks and the rule detaches the turret, the host exits
/// the seat, deletes the turret and gives the weapon.
pub async fn hold<H: UnitHost>(
    h: &mut H,
    unit: Datum,
    counts: &Held,
    rules: &DetachRules,
    format: impl Fn(Datum) -> TagFormat,
) {
    // The cheap exits first: the button, then who rides what.
    if !h.action_held(unit) {
        count(counts, unit.raw(), false);
        return;
    }
    let (player, parent, seat) = {
        let r = rec(h.table(), "detach", unit.raw());
        (r.unit_field(UnitPart::PLAYER), r.field(ObjectCore::PARENT), r.unit_field(UnitPart::SEAT))
    };
    if player.is_none() || parent.is_none() || seat == -1 {
        count(counts, unit.raw(), false);
        return;
    }
    let def = rec(h.table(), "detach", parent.raw()).field(ObjectCore::DEFINITION);
    let Some(rule) = rules.claiming(format(def)) else {
        count(counts, unit.raw(), false);
        return;
    };
    let ticks = count(counts, unit.raw(), true).unwrap_or(0);
    if ticks < rule.hold_ticks() {
        return;
    }
    // Held long enough: count again from nothing whatever the answer.
    count(counts, unit.raw(), false);
    let Some(path) = h.tag_path(def) else { return };
    let ammo = h.turret_ammo(parent);
    let Some(d) = rule.detach(&path, ammo) else { return };
    h.detach_apply(unit, parent, &d).await;
}
