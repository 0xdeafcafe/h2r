//! What the HUD reads of a unit's grenades when a game has more slots than
//! Halo 2's two (docs/games/h3/weapon-sim.md, "HUD"). Halo 2 keeps slots
//! 0 and 1 and the selected slot in the unit body; a game's grenade step
//! keeps the counts of the slots past them in its own store, which the
//! render thread cannot reach. The step publishes those counts here
//! ([`publish_high`]) after every change, and the HUD reads the unit's
//! four counts and selection back ([`grenades_of`]): the body's bytes with
//! the published ones.
//!
//! A held weapon's charge amount is published the same way
//! ([`publish_charge`], read back by [`charge_of`]): Halo 3's Spartan
//! laser keeps it in the game's store.
//!
//! The zoom magnification the camera uses for each local player is
//! published the same way ([`publish_zoom`], read back by [`zoom_of`]): the
//! camera hook knows it, the HUD walk cannot ask the camera.
//!
//! The tables are output only: the simulation never reads it, so it is not
//! saved, hashed or replicated, and a unit with nothing published reads as
//! 0 for the slots past two. The engine names no game; any game's grenade
//! step may publish.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use crate::grenade_steps::SLOTS;
use crate::table::ObjectTable;
use crate::unit_part::{BODY_OFFSET, UnitPart};

static HIGH: Mutex<BTreeMap<u32, [i8; SLOTS - 2]>> = Mutex::new(BTreeMap::new());

static CHARGE: Mutex<BTreeMap<u32, f32>> = Mutex::new(BTreeMap::new());

/// Local players' zoom magnifications, by player index.
static ZOOM: Mutex<[f32; USERS]> = Mutex::new([1.0; USERS]);

/// The local players the camera hook publishes for.
pub const USERS: usize = 4;

fn charges() -> MutexGuard<'static, BTreeMap<u32, f32>> {
    CHARGE.lock().unwrap_or_else(|e| e.into_inner())
}

fn high() -> MutexGuard<'static, BTreeMap<u32, [i8; SLOTS - 2]>> {
    HIGH.lock().unwrap_or_else(|e| e.into_inner())
}

/// A unit's grenades as the HUD shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitGrenades {
    /// The selected slot, -1 for none.
    pub selected: i8,
    /// The count of each slot (negative counts read as 0).
    pub counts: [u8; SLOTS],
}

/// Records the counts of slots 2 and 3 of unit `unit` (its raw handle).
pub fn publish_high(unit: u32, counts: [i8; SLOTS - 2]) {
    high().insert(unit, counts);
}

/// Lets unit `unit`'s published counts go (it was deleted).
pub fn forget(unit: u32) {
    high().remove(&unit);
}

/// Records the zoom magnification the camera uses for local player `user`
/// (1 unzoomed). A player past [`USERS`] is ignored.
pub fn publish_zoom(user: u32, magnification: f32) {
    if let Some(slot) = ZOOM.lock().unwrap_or_else(|e| e.into_inner()).get_mut(user as usize) {
        *slot = magnification;
    }
}

/// The zoom magnification the camera uses for local player `user`: 1 when
/// none was published, the player is past [`USERS`], or it is unzoomed.
pub fn zoom_of(user: u32) -> f32 {
    ZOOM.lock().unwrap_or_else(|e| e.into_inner()).get(user as usize).copied().unwrap_or(1.0)
}

/// Records the charge amount (0 to 1) of weapon `weapon` (its raw handle).
pub fn publish_charge(weapon: u32, charge: f32) {
    charges().insert(weapon, charge);
}

/// Lets weapon `weapon`'s published charge go (it was deleted).
pub fn forget_charge(weapon: u32) {
    charges().remove(&weapon);
}

/// The charge amount of the weapon unit `unit` (a raw handle) holds in
/// `table`: 0 with no live unit, no held weapon or nothing published.
pub fn charge_of(table: &ObjectTable, unit: u32) -> f32 {
    let Some(record) = table.by_raw(unit) else { return 0.0 };
    let at = BODY_OFFSET + UnitPart::WEAPONS.offset as usize;
    if record.body.len() < at + 16 {
        return 0.0;
    }
    let slot = record.unit_field(UnitPart::WEAPON_INDEX);
    let Some(weapon) = usize::try_from(slot).ok().and_then(|k| record.unit_field(UnitPart::WEAPONS).get(k).copied()) else {
        return 0.0;
    };
    charges().get(&weapon.0).copied().unwrap_or(0.0)
}

/// The published counts of slots 2 and 3, 0 when none were.
pub fn published_high(unit: u32) -> [i8; SLOTS - 2] {
    high().get(&unit).copied().unwrap_or([0; SLOTS - 2])
}

/// The grenades of unit `unit` (a raw handle) in `table`: the body's
/// selected slot and first two counts with the published ones. `None` when
/// the handle is not a live object whose body holds a unit part.
pub fn grenades_of(table: &ObjectTable, unit: u32) -> Option<UnitGrenades> {
    let record = table.by_raw(unit)?;
    let counts_at = BODY_OFFSET + UnitPart::GRENADE_COUNTS.offset as usize;
    if record.body.len() < counts_at + 2 {
        return None;
    }
    let selected = record.unit_field(UnitPart::GRENADE_INDEX);
    let low = record.unit_field(UnitPart::GRENADE_COUNTS);
    let high = published_high(unit);
    Some(UnitGrenades { selected, counts: [low[0], low[1], high[0], high[1]].map(|c| c.max(0) as u8) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::ObjectRecord;
    use guest_layout::Datum;

    fn unit_table(selected: i8, low: [i8; 2]) -> (ObjectTable, u32) {
        let mut table = ObjectTable::default();
        let size = BODY_OFFSET + 0x21c;
        let mut record = ObjectRecord { flags: 0, kind: 3, cluster: 0, body_size: size as u16, body_addr: 0x1000, body: vec![0; size] };
        record.set_unit_field(UnitPart::GRENADE_INDEX, selected);
        record.set_unit_field(UnitPart::GRENADE_COUNTS, low);
        let handle = table.alloc(record).expect("a free slot").raw();
        (table, handle)
    }

    #[test]
    fn a_players_zoom_is_what_the_camera_published_and_one_before() {
        // The process's table: this test is the only one that writes player 3.
        assert_eq!(zoom_of(3), 1.0);
        publish_zoom(3, 8.0);
        assert_eq!(zoom_of(3), 8.0);
        publish_zoom(3, 1.0);
        assert_eq!(zoom_of(3), 1.0);
        publish_zoom(USERS as u32, 5.0);
        assert_eq!(zoom_of(USERS as u32), 1.0);
    }

    /// The table is the process's, so each test uses a handle of its own.
    #[test]
    fn a_units_grenades_are_the_bodys_two_counts_with_the_published_two() {
        let (table, unit) = unit_table(2, [3, 1]);
        assert_eq!(
            grenades_of(&table, unit),
            Some(UnitGrenades { selected: 2, counts: [3, 1, 0, 0] }),
            "nothing published: slots 2 and 3 read 0"
        );
        publish_high(unit, [2, 1]);
        assert_eq!(grenades_of(&table, unit), Some(UnitGrenades { selected: 2, counts: [3, 1, 2, 1] }));
        forget(unit);
        assert_eq!(published_high(unit), [0, 0]);
    }

    /// A unit holding weapon `weapon` in slot 1, `slot` selected.
    fn armed_table(slot: i8, weapon: u32) -> (ObjectTable, u32) {
        let mut table = ObjectTable::default();
        let size = BODY_OFFSET + 0x21c;
        let mut record = ObjectRecord { flags: 0, kind: 3, cluster: 0, body_size: size as u16, body_addr: 0x1000, body: vec![0; size] };
        record.set_unit_field(UnitPart::WEAPON_INDEX, slot);
        record.set_unit_field(UnitPart::WEAPONS, [Datum(0), Datum(weapon), Datum(0), Datum(0)]);
        let handle = table.alloc(record).expect("a free slot").raw();
        (table, handle)
    }

    #[test]
    fn a_unit_reads_the_published_charge_of_its_held_weapon() {
        let weapon = 0x1234_5678;
        let (table, unit) = armed_table(1, weapon);
        assert_eq!(charge_of(&table, unit), 0.0, "nothing published");
        publish_charge(weapon, 0.75);
        assert_eq!(charge_of(&table, unit), 0.75);
        let (other, unit2) = armed_table(0, weapon);
        assert_eq!(charge_of(&other, unit2), 0.0, "slot 0 holds another weapon");
        let (none, unit3) = armed_table(-1, weapon);
        assert_eq!(charge_of(&none, unit3), 0.0, "no held weapon");
        assert_eq!(charge_of(&table, unit ^ 0x7fff_0000), 0.0, "no unit");
        forget_charge(weapon);
        assert_eq!(charge_of(&table, unit), 0.0, "forgotten");
    }

    #[test]
    fn a_negative_count_reads_as_none_and_a_missing_unit_as_nothing() {
        let (table, unit) = unit_table(-1, [-1, 0]);
        assert_eq!(grenades_of(&table, unit), Some(UnitGrenades { selected: -1, counts: [0; 4] }));
        assert_eq!(grenades_of(&table, unit ^ 0x7fff_0000), None);
    }
}
