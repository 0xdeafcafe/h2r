//! A unit's melee hit with a game's weapon blows (docs/games/h3/weapon-sim.md,
//! "Melee"). Halo 2's hit test `0xcf3d0` (`unit: stack 0`, three more
//! stack arguments, `ret 0x10`) stays guest code: it casts the held weapon's
//! reach, finds the target and applies the weapon's damage effect, read from
//! the definition's `player_melee_damage` (`+0x190`) and `_response`
//! (`+0x198`) unless a kind-specific block (`+0x1bc`..`+0x1ec`) names one.
//!
//! A before hook asks [`sim_objects::melee_hook::decide`] for the unit's
//! held weapon. For a weapon no registered step runs (every Halo 2 weapon,
//! and every weapon in a match whose model does not enable the step) it does
//! nothing and Halo 2's code runs. Otherwise:
//!
//! | Decision | The hook |
//! |---|---|
//! | [`Hook::Blow`] | writes the blow's two datums into the definition's `+0x190` and `+0x198`; the after hook puts the weapon's own back |
//! | [`Hook::Cancel`] | returns at once, popping the four arguments: no hit lands |
//!
//! Halo 2's lunge blocks keep their own datums, so only the player blow is
//! swapped. The hit test finds its target after the hook, so
//! [`MeleeIn::struck_in_melee`] and `lunging` are not known here and are
//! asked as false: a clang cannot be chosen yet, and the clang effect is a
//! named gap when a step names one (docs/games/h3/notes/2026-12-07-h3-weapons-melee.md).
//! No guest function is called, so the lift's keep list does not change.

use std::sync::{Arc, Mutex};

use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::{Builder, Flow};
use sim_objects::melee_hook::{self, Hook};
use sim_objects::weapon_steps::{self, MeleeIn, WeaponStepHost};
use sim_tags::generated::Weap;
use sim_world::Store;

/// The label of the hooks.
pub const LABEL: &str = "unit melee: weapon blows";

/// The object datum array's pointer, whose `+0x44` is the first record and
/// whose records are 12 bytes, the object's address at `+8`; and the tag
/// table's pointer, whose entries are 16 bytes, the tag data's address first
/// (`+8` from the table).
const OBJECTS: u32 = 0x004e_0300;
const TAG_TABLE: u32 = 0x004e_3b44;

/// Unit body: the held weapon's slot (`i8`, -1 none) and the slots' handles.
const UNIT_SLOT: u32 = 0x212;
const UNIT_WEAPONS: u32 = 0x218;
/// Weapon body: magazine 0's rounds (`i16`, magazines `0x10` apart).
const WEAPON_MAGAZINE: u32 = 0x22c;
/// Weapon definition: `player_melee_damage` and `player_melee_response`
/// (the datums of the two tag references).
const DEF_DAMAGE: u32 = 0x190;
const DEF_RESPONSE: u32 = 0x198;

/// What the hit test is told about the unit's weapon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    /// The weapon's object handle and its definition datum.
    pub weapon: u32,
    pub definition: u32,
    /// The definition's tag data in guest memory.
    pub data: u32,
    /// Magazine 0 holds no rounds.
    pub empty: bool,
}

/// The address of the object `handle` names, or `None` for none or a
/// handle past what the memory holds.
fn object_at(m: &dyn GuestMemory, handle: u32) -> Option<u32> {
    if handle == u32::MAX {
        return None;
    }
    let array = m.u32(OBJECTS).ok()?;
    let records = m.u32(array.wrapping_add(0x44)).ok()?;
    let at = records.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8);
    m.u32(at).ok().filter(|&p| p != 0)
}

/// The tag data of definition `datum`.
fn data_at(m: &dyn GuestMemory, datum: u32) -> Option<u32> {
    let table = m.u32(TAG_TABLE).ok()?;
    let at = table.wrapping_add((datum & 0xffff) << 4).wrapping_add(8);
    m.u32(at).ok().filter(|&p| p != 0)
}

/// The unit's held weapon, `None` when it holds none.
pub(crate) fn held(m: &dyn GuestMemory, unit: u32) -> Option<Held> {
    let body = object_at(m, unit)?;
    let slot = m.u8(body.wrapping_add(UNIT_SLOT)).ok()? as i8;
    if slot < 0 {
        return None;
    }
    let weapon = m.u32(body.wrapping_add(UNIT_WEAPONS + 4 * slot as u32)).ok()?;
    let at = object_at(m, weapon)?;
    let definition = m.u32(at).ok()?;
    let data = data_at(m, definition)?;
    let empty = m.u16(at.wrapping_add(WEAPON_MAGAZINE)).ok()? as i16 == 0;
    Some(Held { weapon, definition, data, empty })
}

/// The step's view of the weapon's tag.
struct View(Arc<Weap>);

impl WeaponStepHost for View {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
    fn weapon(&mut self, _: u32) -> Option<Arc<Weap>> {
        Some(Arc::clone(&self.0))
    }
}

/// The definition's own blow, held from the before hook to the after.
static SWAPPED: Mutex<Vec<(u32, u32, u32)>> = Mutex::new(Vec::new());

fn pending() -> std::sync::MutexGuard<'static, Vec<(u32, u32, u32)>> {
    SWAPPED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The hit's decision for `unit`, with the memory it was read from.
fn plan(m: &dyn GuestMemory, unit: u32) -> Option<(Hook, Held)> {
    let held = held(m, unit)?;
    let steps = weapon_steps::registered();
    let format = crate::tag_store::format_of(held.definition);
    if !steps.claims_any(format) {
        return None;
    }
    let weap = crate::tag_store::record_in::<Weap>(m, Datum(held.definition))?;
    let strike = MeleeIn { lunging: false, empty: held.empty, struck_in_melee: false };
    let hook = melee_hook::decide(
        &steps,
        sim_objects::movement::resolve(),
        format,
        held.weapon,
        held.definition,
        &strike,
        &mut View(weap),
    );
    Some((hook, held))
}

pub(crate) fn install(b: &mut Builder) {
    b.raw().before(&points::UNIT_MELEE_HIT, LABEL, |c| {
        let rt = Arc::clone(c.ctx.runtime());
        let mut mem = rt.memory();
        let Some(unit) = mem.u32(c.cpu.esp.wrapping_add(4)).ok() else {
            return Ok(Flow::Continue);
        };
        match plan(&*mem, unit) {
            None | Some((Hook::Halo2, _)) => Ok(Flow::Continue),
            Some((Hook::Cancel { effect }, _)) => {
                if effect.is_some() {
                    let _ = logging::gap!(
                        false,
                        "melee clang: the clang effect is not played (the hit test's target is unknown before it runs)"
                    );
                }
                drop(mem);
                c.ret(0x10).map(Flow::Return)
            }
            Some((Hook::Blow(blow), held)) => {
                let (damage, response) = (held.data.wrapping_add(DEF_DAMAGE), held.data.wrapping_add(DEF_RESPONSE));
                let current = (mem.u32(damage).unwrap_or(u32::MAX), mem.u32(response).unwrap_or(u32::MAX));
                if let Some((d, r)) = melee_hook::swap(current, blow) {
                    let _ = mem.write(damage, &d.to_le_bytes());
                    let _ = mem.write(response, &r.to_le_bytes());
                    pending().push((held.data, current.0, current.1));
                }
                Ok(Flow::Continue)
            }
        }
    });
    b.raw().after(&points::UNIT_MELEE_HIT, LABEL, |c| {
        let restore = pending().pop();
        if let Some((data, damage, response)) = restore {
            let rt = Arc::clone(c.ctx.runtime());
            let mut mem = rt.memory();
            let _ = mem.write(data.wrapping_add(DEF_DAMAGE), &damage.to_le_bytes());
            let _ = mem.write(data.wrapping_add(DEF_RESPONSE), &response.to_le_bytes());
        }
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const BASE: u32 = 0x0040_0000;
    const ARRAY: u32 = BASE + 0x1000;
    const RECORDS: u32 = BASE + 0x2000;
    const TABLE: u32 = BASE + 0x3000;
    const UNIT: u32 = BASE + 0x4000;
    const WEAPON: u32 = BASE + 0x5000;
    const DATA: u32 = BASE + 0x6000;

    fn put(m: &mut FlatMemory, at: u32, v: u32) {
        m.write(at, &v.to_le_bytes()).unwrap();
    }

    /// Unit 1 holds weapon 2 in slot 0; the weapon's definition is tag 5.
    fn world(slot: i8, rounds: i16) -> FlatMemory {
        let mut m = FlatMemory::new(BASE, 0x8000);
        put(&mut m, OBJECTS, ARRAY);
        put(&mut m, ARRAY + 0x44, RECORDS);
        put(&mut m, RECORDS + 12 + 8, UNIT);
        put(&mut m, RECORDS + 24 + 8, WEAPON);
        put(&mut m, TAG_TABLE, TABLE);
        put(&mut m, TABLE + (5 << 4) + 8, DATA);
        m.write(UNIT + UNIT_SLOT, &[slot as u8]).unwrap();
        put(&mut m, UNIT + UNIT_WEAPONS, 0xe1e1_0002);
        put(&mut m, WEAPON, 5);
        m.write(WEAPON + WEAPON_MAGAZINE, &rounds.to_le_bytes()).unwrap();
        m
    }

    #[test]
    fn the_held_weapon_is_found_through_the_slot() {
        let m = world(0, 3);
        let h = held(&m, 1).unwrap();
        assert_eq!((h.weapon, h.definition, h.data, h.empty), (0xe1e1_0002, 5, DATA, false));
    }

    #[test]
    fn a_magazine_with_no_rounds_is_empty() {
        assert!(held(&world(0, 0), 1).unwrap().empty);
    }

    #[test]
    fn a_unit_with_no_held_weapon_asks_nothing() {
        assert_eq!(held(&world(-1, 3), 1), None);
        assert_eq!(held(&world(0, 3), u32::MAX), None);
    }
}
