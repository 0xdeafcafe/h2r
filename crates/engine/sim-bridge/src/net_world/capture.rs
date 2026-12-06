//! The own fields of the unit, item, weapon and projectile records, read
//! from the objects store the way retail's capture slot reads them from the
//! object (slot 27 of each entity class: the unit's `0x9d450`, the item's
//! `0xa02e0`, the weapon's `0xa1f70`, the projectile's `0xa0be0`). Each
//! compares the object's fact with the record's last value and returns the
//! mask of fields that changed, so a record is kept per entity and each
//! capture updates it in place.
//!
//! Offsets are body offsets, which are the object's own (`ObjectCore` at 0,
//! the unit part from `0x12c`).
//!
//! ```text
//!  unit   f10 0x400   player index (word of +0x13c), control slot (word +0x130)
//!                     skipped while both are set
//!         f11 0x800   entity of the parent (+0x14) and seat (word +0x1fc), none without a seat
//!         f12 0x1000  desired aim (+0x15c), kept until a component moves 1e-4
//!         f13 0x2000  the dword at +0x214: a word, two bytes
//!         f14-17 / f18-21  weapon slot i (+0x218 + 4 i): its definition and state (+0x17e);
//!                     its magazine words (+0x22c, +0x22a, when the definition has magazines)
//!                     and amount (float +0x184)
//!         f22 0x400000  the word at +0x23e (the grenade counts)
//!         f23 0x800000  flag bit 3 of +0x134, the camouflage level (+0x2b0) and rate (+0x2b8) in 0 to 1
//!  item   f10 0x400   bit 0 of the byte at +0xc1
//!  weapon f11 0x800   bits 8 to 11 of the word at +0x16c    (definition word +0x290 not 0)
//!         f12 0x1000  the word at +0x17e                     (the same gate)
//!         f13 0x2000  amount, magazine words; see [`weapon`]
//! ```
//!
//! The definition facts retail reads from the weapon's tag are a
//! [`Definitions`]: a store of them is the caller's, and a capture that needs
//! one without it panics by name.

use sim_net::kinds::{Item, Weapon};
use sim_net::unit::{NONE, Unit};
use sim_objects::{ObjectRecord, ObjectTable};

const DEFINITION: usize = 0x00;
const PARENT: usize = 0x14;
const ITEM_FLAGS: usize = 0xc1;
const UNIT_CONTROL_SLOT: usize = 0x130;
const UNIT_FLAGS: usize = 0x134;
const UNIT_PLAYER: usize = 0x13c;
const UNIT_SEAT: usize = 0x1fc;
const UNIT_DESIRED_AIM: usize = 0x15c;
const UNIT_WEAPON_WORD: usize = 0x214;
const UNIT_WEAPONS: usize = 0x218;
const UNIT_GRENADES: usize = 0x23e;
const UNIT_CAMO_LEVEL: usize = 0x2b0;
const UNIT_CAMO_RATE: usize = 0x2b8;
const WEAPON_FLAGS: usize = 0x16c;
const WEAPON_STATE: usize = 0x17e;
const WEAPON_AMOUNT: usize = 0x184;
const WEAPON_MAGAZINE_A: usize = 0x22a;
const WEAPON_MAGAZINE_B: usize = 0x22c;

/// `0x45dbdc`: how far a desired aim component moves before it is sent.
const AIM_STEP: f32 = f32::from_bits(0x38d1_b717);

/// What a weapon's definition says (the tag's data, read by retail through
/// the tag table at `[0x4e3b44]`).
pub trait Definitions {
    /// The word at `+0x290`: not 0 for a definition whose weapon sends its
    /// flags and state.
    fn flags_word(&self, definition: u32) -> u16;
    /// The count at `+0x2c0`: the definition's magazines.
    fn magazines(&self, definition: u32) -> i32;
    /// The word at `+0xa` of the first magazine's record (`+0x2c4`).
    fn magazine_capacity(&self, definition: u32) -> i16;
    /// Whether a scenery of this definition is an entity (generic, 11): the
    /// definition's tag reference at `+0x38` names a tag whose first block
    /// element (`+0x60`, `+0x64`) has a count above 0 at `+0xbc` or `+0xe0`
    /// (`0xb5a01`).
    fn scenery_replicates(&self, definition: u32) -> bool;
}

/// The definitions of a world that has given none: any capture that reads
/// one panics.
pub struct NoDefinitions;

impl NoDefinitions {
    fn missing(what: &str, definition: u32) -> ! {
        panic!("sim-net bridge: the definition {definition:#x}'s {what} is read and no `Definitions` was given to the bridge (net_world::NetWorld::set_definitions)")
    }
}

impl Definitions for NoDefinitions {
    fn flags_word(&self, definition: u32) -> u16 {
        Self::missing("flags word (+0x290)", definition)
    }
    fn magazines(&self, definition: u32) -> i32 {
        Self::missing("magazine count (+0x2c0)", definition)
    }
    fn magazine_capacity(&self, definition: u32) -> i16 {
        Self::missing("magazine capacity", definition)
    }
    fn scenery_replicates(&self, definition: u32) -> bool {
        Self::missing("scenery entity facts (+0x38)", definition)
    }
}

/// What a capture reads beside the object itself.
pub struct Facts<'a> {
    pub objects: &'a ObjectTable,
    pub defs: &'a dyn Definitions,
    /// `0xa5930`: the entity an object replicates as.
    pub entity_of: &'a dyn Fn(u32) -> Option<u32>,
}

fn float(rec: &ObjectRecord, at: usize) -> f32 {
    f32::from_bits(rec.body_u32(at))
}

/// `0x9d450`, fields 10 to 23: updates the record from the unit and returns
/// the mask of the fields that changed.
pub fn unit(u: &mut Unit, rec: &ObjectRecord, f: &Facts<'_>) -> u32 {
    let mut mask = 0u32;

    let player = rec.body_u32(UNIT_PLAYER);
    let slot = rec.body_u16(UNIT_CONTROL_SLOT);
    let index = if player == NONE { 0xffff } else { player as u16 };
    // Both set is a record the decode refuses: it is left as it was.
    let both = player != NONE && index != 0xffff && slot != 0xffff;
    if !both && (u.w90 as u16 != index || u.w92 as u16 != slot) {
        u.w90 = index as i16;
        u.w92 = slot as i16;
        mask |= 1 << 10;
    }

    let parent = rec.body_u32(PARENT);
    let (mut id, mut seat) = (NONE, -1i16);
    if parent != NONE {
        let s = rec.body_u16(UNIT_SEAT) as i16;
        if s != -1 {
            if let Some(e) = (f.entity_of)(parent) {
                id = e;
                seat = s;
            }
        }
    }
    if u.id94 != id || u.w98 != seat {
        u.id94 = id;
        u.w98 = seat;
        mask |= 1 << 11;
    }

    let aim = [0, 4, 8].map(|k| float(rec, UNIT_DESIRED_AIM + k));
    if (0..3).any(|k| AIM_STEP <= (u.v9c[k] - aim[k]).abs()) {
        u.v9c = aim;
        mask |= 1 << 12;
    }

    let word = rec.body_u32(UNIT_WEAPON_WORD);
    let (a, b, c) = (word as u16 as i16, (word >> 16) as u8 as i8, (word >> 24) as u8 as i8);
    if u.wa8 != a || u.ba_a != b || u.ba_b != c {
        u.wa8 = a;
        u.ba_a = b;
        u.ba_b = c;
        mask |= 1 << 13;
    }

    for i in 0..4 {
        let handle = rec.body_u32(UNIT_WEAPONS + 4 * i);
        let (id, w4, w6, w8, f0c) = if handle == NONE {
            (NONE, -1i16, 0i16, 0i16, 0.0f32)
        } else {
            let w = f.objects.by_raw(handle).unwrap_or_else(|| {
                panic!("sim-net bridge: a unit's weapon slot {i} holds {handle:#x}, which is gone from the objects store")
            });
            let definition = w.body_u32(DEFINITION);
            let (w6, w8) = if f.defs.magazines(definition) > 0 {
                (w.body_u16(WEAPON_MAGAZINE_B) as i16, w.body_u16(WEAPON_MAGAZINE_A) as i16)
            } else {
                (0, 0)
            };
            (definition, w.body_u16(WEAPON_STATE) as i16, w6, w8, float(w, WEAPON_AMOUNT))
        };
        let s = &mut u.slots[i];
        if s.id != id || s.w4 != w4 {
            s.id = id;
            s.w4 = w4;
            mask |= 1 << (14 + i);
        }
        if s.w6 != w6 || s.w8 != w8 || s.f0c != f0c {
            s.w6 = w6;
            s.w8 = w8;
            s.f0c = f0c;
            mask |= 1 << (18 + i);
        }
    }

    let grenades = rec.body_u16(UNIT_GRENADES).to_le_bytes();
    if u.raw_ec != grenades {
        u.raw_ec = grenades;
        mask |= 1 << 22;
    }

    let unit_flag = (rec.body_u32(UNIT_FLAGS) >> 3) & 1 != 0;
    let level = float(rec, UNIT_CAMO_LEVEL).clamp(0.0, 1.0);
    let rate = float(rec, UNIT_CAMO_RATE).clamp(0.0, 1.0);
    if u.b_ee != unit_flag || u.f_f0 != level || u.f_f4 != rate {
        u.b_ee = unit_flag;
        u.f_f0 = level;
        u.f_f4 = rate;
        mask |= 1 << 23;
    }
    mask
}

/// `0xa02e0` (the projectile's `0xa0be0` is the same): the item's field 10.
pub fn item(it: &mut Item, rec: &ObjectRecord) -> u32 {
    let b = rec.body_u8(ITEM_FLAGS) & 1;
    if it.b90 != b {
        it.b90 = b;
        return 1 << 10;
    }
    0
}

/// `0x100f00`: true when it answers 0, which the weapon's field 13 counts as
/// a reason to send.
fn idle(rec: &ObjectRecord, defs: &dyn Definitions, definition: u32) -> bool {
    if float(rec, WEAPON_AMOUNT) >= 1.0 {
        return true;
    }
    if defs.magazines(definition) <= 0 || defs.magazine_capacity(definition) <= 0 {
        return false;
    }
    rec.body_u16(WEAPON_MAGAZINE_B) == 0 && rec.body_u16(WEAPON_MAGAZINE_A) == 0
}

/// `0xa1f70`: the item's field, then fields 11 to 13.
pub fn weapon(wp: &mut Weapon, rec: &ObjectRecord, defs: &dyn Definitions) -> u32 {
    let mut mask = item(&mut wp.item, rec);
    let definition = rec.body_u32(DEFINITION);
    if defs.flags_word(definition) != 0 {
        let b94 = ((rec.body_u16(WEAPON_FLAGS) >> 8) & 0xf) as u8;
        if wp.b94 != b94 {
            wp.b94 = b94;
            mask |= 1 << 11;
        }
        let w96 = rec.body_u16(WEAPON_STATE) as i16;
        if wp.w96 != w96 {
            wp.w96 = w96;
            mask |= 1 << 12;
        }
    }
    let amount = float(rec, WEAPON_AMOUNT);
    let cl = idle(rec, defs, definition);
    let mut changed = false;
    if wp.f9c != amount || cl {
        wp.f9c = amount;
        mask |= 1 << 13;
        changed = true;
    }
    if defs.magazines(definition) > 0 {
        let (w98, w9a) = (rec.body_u16(WEAPON_MAGAZINE_B) as i16, rec.body_u16(WEAPON_MAGAZINE_A) as i16);
        if wp.w98 != w98 || wp.w9a != w9a || changed || cl {
            wp.f9c = amount;
            wp.w98 = w98;
            wp.w9a = w9a;
            mask |= 1 << 13;
        }
    }
    mask
}

#[cfg(test)]
mod tests;
