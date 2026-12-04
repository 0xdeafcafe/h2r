//! The live grip edit: one pinned contact for the equipped right weapon, and
//! the generation that names what the next extract draws with
//! (docs/extensions/game/vr-head-look.md, "Editing the grip live").
//!
//! The map loader publishes the weapons the map names ([`publish_map`]), once
//! per load. A first-person extract pins the grip it draws with ([`pin`]): the
//! measured stock grip, or the edit when it was made for this map, this load
//! and this weapon datum. A call ([`set`], [`reset`]) is checked against the
//! same three, against the weapon in the right hand (the call never equips)
//! and against the generation the caller last saw. A new map or load drops
//! the edit and takes a generation, so an update made for the old one is
//! stale. The grip is presentation: nothing in the shot's ray reads it.
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use super::{Grip, stock_or_typical};

/// What a call names: the map, the weapon's full path, and optionally its
/// datum and the generation the caller last saw.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub map: &'a str,
    pub weapon: &'a str,
    pub datum: Option<u32>,
    pub base: Option<u64>,
}

/// Why a call changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No map is published, or the call names another.
    Map,
    /// The map names no such weapon.
    Weapon,
    /// The call's datum is not the one the map resolves the weapon to.
    Datum { resolved: u32 },
    /// The weapon is not in the right hand.
    NotEquipped,
    /// The call's `base` is not the generation in force.
    Stale { current: u64 },
    /// A coordinate is not finite.
    Value,
}

/// A grip in force after a call.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub generation: u64,
    pub map: String,
    pub weapon: String,
    pub datum: u32,
    pub contact: [f32; 3],
    /// Whether the contact is the measured stock one.
    pub stock: bool,
}

/// What the table holds, for `vr.grip`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub generation: u64,
    pub applied: u64,
    pub map: Option<String>,
    pub equipped: Option<u32>,
    pub equipped_weapon: Option<String>,
    pub edit: Option<Applied>,
}

struct Resolved {
    name: String,
    /// The load the weapons were read in (`NativeSet::generation`).
    load: u64,
    /// Lowercased path to tag datum.
    weapons: HashMap<String, u16>,
}

struct Edit {
    weapon: String,
    datum: u16,
    contact: [f32; 3],
    generation: u64,
}

struct Table {
    map: Option<Resolved>,
    equipped: Option<u16>,
    edit: Option<Edit>,
    generation: u64,
    applied: u64,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    map: None,
    equipped: None,
    edit: None,
    generation: 0,
    applied: 0,
});

fn lock() -> MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Table {
    fn resolve(&self, req: &Request<'_>) -> Result<(u16, &Resolved), Refusal> {
        let map = self
            .map
            .as_ref()
            .filter(|m| m.name.eq_ignore_ascii_case(req.map))
            .ok_or(Refusal::Map)?;
        let datum = *map
            .weapons
            .get(&req.weapon.to_ascii_lowercase())
            .ok_or(Refusal::Weapon)?;
        if req.datum.is_some_and(|d| d != u32::from(datum)) {
            return Err(Refusal::Datum {
                resolved: u32::from(datum),
            });
        }
        Ok((datum, map))
    }

    fn stale(&self, req: &Request<'_>) -> Result<(), Refusal> {
        match req.base {
            Some(base) if base != self.generation => Err(Refusal::Stale {
                current: self.generation,
            }),
            _ => Ok(()),
        }
    }

    fn applied_edit(&self, map: &str, load: u64, datum: Option<u16>) -> Option<&Edit> {
        let resolved = self.map.as_ref()?;
        (resolved.load == load && resolved.name.eq_ignore_ascii_case(map))
            .then_some(())
            .and(self.edit.as_ref())
            .filter(|e| Some(e.datum) == datum)
    }
}

/// The weapons `name`'s load `load` holds, by full tag path. A new map or load
/// drops the edit, and a dropped edit takes a generation.
pub fn publish_map(name: &str, load: u64, weapons: impl IntoIterator<Item = (String, u16)>) {
    let weapons = weapons
        .into_iter()
        .map(|(path, datum)| (path.to_ascii_lowercase(), datum))
        .collect();
    let mut t = lock();
    let same = t
        .map
        .as_ref()
        .is_some_and(|m| m.load == load && m.name.eq_ignore_ascii_case(name));
    if !same && t.edit.take().is_some() {
        t.generation += 1;
    }
    t.map = Some(Resolved {
        name: name.to_owned(),
        load,
        weapons,
    });
}

/// Pins the grip a first-person extract draws with: `stock` (the measured
/// one for the right weapon `datum`), or the edit made for this map, this
/// load and this datum. Notes the right weapon and the generation drawn.
pub fn pin(map: &str, load: u64, datum: Option<u16>, stock: Option<&Grip>) -> Grip {
    let mut t = lock();
    t.equipped = datum;
    let pinned = t.applied_edit(map, load, datum).map(|e| e.contact);
    let consistent = t
        .map
        .as_ref()
        .is_some_and(|m| m.load == load && m.name.eq_ignore_ascii_case(map));
    t.applied = if consistent { t.generation } else { 0 };
    let base = stock.copied().unwrap_or_default();
    match (pinned, stock) {
        (Some(contact), Some(_)) => Grip {
            point: contact,
            ..base
        },
        _ => base,
    }
}

/// The generation the newest extract drew with (0 before one).
pub fn applied() -> u64 {
    lock().applied
}

fn applied_of(
    map: &Resolved,
    weapon: &str,
    datum: u16,
    contact: [f32; 3],
    stock: bool,
    generation: u64,
) -> Applied {
    Applied {
        generation,
        map: map.name.clone(),
        weapon: weapon.to_owned(),
        datum: u32::from(datum),
        contact,
        stock,
    }
}

/// Pins `contact` as the right weapon's grip contact. The weapon must be in
/// the right hand; the call never equips.
pub fn set(req: &Request<'_>, contact: [f32; 3]) -> Result<Applied, Refusal> {
    let mut t = lock();
    let (datum, _) = t.resolve(req)?;
    let stock = stock_or_typical(req.weapon);
    if t.equipped != Some(datum) {
        return Err(Refusal::NotEquipped);
    }
    t.stale(req)?;
    if !contact.iter().all(|c| c.is_finite()) {
        return Err(Refusal::Value);
    }
    t.generation += 1;
    let generation = t.generation;
    t.edit = Some(Edit {
        weapon: req.weapon.to_owned(),
        datum,
        contact,
        generation,
    });
    let map = t.map.as_ref().expect("resolved above");
    let is_stock = contact.map(f32::to_bits) == stock.point.map(f32::to_bits);
    Ok(applied_of(
        map, req.weapon, datum, contact, is_stock, generation,
    ))
}

/// Drops the pinned grip of the weapon the call names. With none pinned the
/// generation stays.
pub fn reset(req: &Request<'_>) -> Result<Applied, Refusal> {
    let mut t = lock();
    let (datum, _) = t.resolve(req)?;
    let stock = stock_or_typical(req.weapon);
    t.stale(req)?;
    if t.edit.as_ref().is_some_and(|e| e.datum == datum) {
        t.edit = None;
        t.generation += 1;
    }
    let generation = t.generation;
    let map = t.map.as_ref().expect("resolved above");
    Ok(applied_of(
        map,
        req.weapon,
        datum,
        stock.point,
        true,
        generation,
    ))
}

/// What the table holds.
pub fn status() -> Status {
    let t = lock();
    let name_of = |datum: u16| {
        t.map.as_ref().and_then(|m| {
            m.weapons
                .iter()
                .find(|(_, d)| **d == datum)
                .map(|(p, _)| p.clone())
        })
    };
    let resolved = t.map.as_ref();
    Status {
        generation: t.generation,
        applied: t.applied,
        map: resolved.map(|m| m.name.clone()),
        equipped: t.equipped.map(u32::from),
        equipped_weapon: t.equipped.and_then(name_of),
        edit: t.edit.as_ref().and_then(|e| {
            resolved.map(|m| applied_of(m, &e.weapon, e.datum, e.contact, false, e.generation))
        }),
    }
}

#[cfg(test)]
pub(crate) fn clear() {
    let mut t = lock();
    *t = Table {
        map: None,
        equipped: None,
        edit: None,
        generation: 0,
        applied: 0,
    };
}

/// The tests share the table.
#[cfg(test)]
pub(crate) static SERIAL: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::super::{measured_grip, set_packaged_grips, stock_grip};
    use super::*;

    const SHOTGUN: &str = r"objects\weapons\rifle\shotgun\shotgun";
    const SMG: &str = r"objects\weapons\rifle\smg\smg";
    const DATUM: u16 = 0x1a2;

    fn publish() {
        publish_map(
            "a30",
            4,
            [
                (SHOTGUN.to_owned(), DATUM),
                (SMG.to_owned(), 0x1b0),
                ("objects\\scenery\\x".into(), 9),
            ],
        );
    }

    fn req<'a>(weapon: &'a str, base: Option<u64>) -> Request<'a> {
        Request {
            map: "a30",
            weapon,
            datum: None,
            base,
        }
    }

    fn equipped() -> Grip {
        pin("a30", 4, Some(DATUM), measured_grip(SHOTGUN).as_ref())
    }

    #[test]
    fn an_edit_for_the_equipped_weapon_pins_at_the_next_extract_and_reset_restores_stock() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        publish();
        let stock = measured_grip(SHOTGUN).unwrap();
        assert_eq!(equipped(), stock, "no edit: the measured grip, bit for bit");
        assert_eq!(applied(), 0);
        let moved = [-0.2, -0.01, -0.05];
        let set1 = set(&req(SHOTGUN, Some(0)), moved).unwrap();
        assert_eq!(
            (set1.generation, set1.stock, set1.datum),
            (1, false, u32::from(DATUM))
        );
        let drawn = equipped();
        assert_eq!(drawn.point, moved);
        assert_eq!(
            (drawn.tip, drawn.axis, drawn.roll_deg),
            (stock.tip, stock.axis, stock.roll_deg),
            "only the contact moves"
        );
        assert_eq!(applied(), 1);
        let back = reset(&req(SHOTGUN, Some(1))).unwrap();
        assert_eq!(
            (back.generation, back.stock, back.contact),
            (2, true, stock.point)
        );
        assert_eq!(equipped(), stock);
        assert_eq!(
            applied(),
            2,
            "the stock grip is drawn under the new generation"
        );
        let again = reset(&req(SHOTGUN, None)).unwrap();
        assert_eq!(again.generation, 2, "nothing pinned: no new generation");
    }

    #[test]
    fn a_call_for_another_map_weapon_datum_or_generation_changes_nothing() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        assert_eq!(
            set(&req(SHOTGUN, None), [0.; 3]),
            Err(Refusal::Map),
            "before the loader"
        );
        publish();
        equipped();
        let one = [-0.1, 0.0, 0.0];
        assert_eq!(
            set(
                &Request {
                    map: "b30",
                    ..req(SHOTGUN, None)
                },
                one
            ),
            Err(Refusal::Map)
        );
        assert_eq!(
            set(&req(r"objects\weapons\rifle\nope\nope", None), one),
            Err(Refusal::Weapon)
        );
        assert_eq!(
            set(&req(r"objects\scenery\x", None), one),
            Err(Refusal::NotEquipped),
            "a weapon with no measured grip takes the typical one, so only the hand refuses"
        );
        assert_eq!(
            set(
                &Request {
                    datum: Some(7),
                    ..req(SHOTGUN, None)
                },
                one
            ),
            Err(Refusal::Datum {
                resolved: u32::from(DATUM)
            })
        );
        assert_eq!(
            set(&req(SMG, None), one),
            Err(Refusal::NotEquipped),
            "the call never equips"
        );
        assert_eq!(
            set(&req(SHOTGUN, Some(3)), one),
            Err(Refusal::Stale { current: 0 })
        );
        assert_eq!(
            set(&req(SHOTGUN, None), [f32::NAN, 0., 0.]),
            Err(Refusal::Value)
        );
        assert_eq!(status().generation, 0, "every refusal left the table alone");
        assert_eq!(equipped(), measured_grip(SHOTGUN).unwrap());
        // A good update moves the generation; the same base is then stale.
        set(&req(SHOTGUN, Some(0)), one).unwrap();
        assert_eq!(
            set(&req(SHOTGUN, Some(0)), [-0.3, 0., 0.]),
            Err(Refusal::Stale { current: 1 })
        );
        assert_eq!(equipped().point, one, "the last good grip stands");
    }

    #[test]
    fn the_edit_draws_only_for_its_map_load_and_datum_and_a_new_load_drops_it() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        publish();
        equipped();
        let one = [-0.1, 0.0, 0.0];
        set(&req(SHOTGUN, None), one).unwrap();
        let stock = measured_grip(SHOTGUN);
        assert_eq!(pin("a30", 4, Some(DATUM), stock.as_ref()).point, one);
        assert_eq!(
            pin("a30", 5, Some(DATUM), stock.as_ref()),
            stock.unwrap(),
            "another load"
        );
        assert_eq!(
            pin("b30", 4, Some(DATUM), stock.as_ref()),
            stock.unwrap(),
            "another map"
        );
        assert_eq!(
            pin("A30", 4, Some(0x1b0), stock.as_ref()),
            stock.unwrap(),
            "another weapon"
        );
        assert_eq!(
            pin("A30", 4, Some(DATUM), stock.as_ref()).point,
            one,
            "map names compare without case"
        );
        publish_map("a30", 5, [(SHOTGUN.to_owned(), DATUM)]);
        assert_eq!(status().edit, None, "a new load drops the edit");
        assert_eq!(
            status().generation,
            2,
            "and takes a generation, so an update made for the old one is stale"
        );
        assert_eq!(pin("a30", 5, Some(DATUM), stock.as_ref()), stock.unwrap());
        assert_eq!(
            set(&req(SHOTGUN, Some(1)), one),
            Err(Refusal::Stale { current: 2 })
        );
    }

    #[test]
    fn a_packaged_grip_is_the_stock_that_set_and_reset_compare_with() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        publish();
        let packaged = Grip {
            point: [-0.3, -0.02, -0.04],
            ..measured_grip(SHOTGUN).unwrap()
        };
        set_packaged_grips([(SHOTGUN.to_uppercase(), packaged)]);
        assert_eq!(stock_grip(SHOTGUN), Some(packaged), "the path is compared without case");
        assert_eq!(
            stock_grip(SMG),
            measured_grip(SMG),
            "a weapon the package lacks keeps the measured grip"
        );
        equipped();
        assert!(
            set(&req(SHOTGUN, None), packaged.point).unwrap().stock,
            "the packaged contact is the stock one"
        );
        let reset = reset(&req(SHOTGUN, None)).unwrap();
        assert_eq!((reset.contact, reset.stock), (packaged.point, true));
        set_packaged_grips([]);
        assert_eq!(stock_grip(SHOTGUN), measured_grip(SHOTGUN));
    }
}
