//! The world's answers to the control producer: [`sim_net::producer::Units`]
//! over the objects and players stores, with the same results as the guest
//! ports in `engine::record_close` (`unit_moving` for `0x1a1d55`,
//! `pack_tail` for `0x82d20` with `0x82b70`, `0x82c10`, `0x82ac0`; the
//! player's unit is `0x69a00`'s read of `player + 0x2c`), which read guest
//! memory; these read the stores. Offsets are body offsets, which are the
//! object's own.
//!
//! | Retail | Here |
//! |---|---|
//! | `object + 0x210`, `object + 0x240` | [`Units::facts`] |
//! | `0x1a1d55`, the unit-moving test | [`Units::moving`] |
//! | `0x82d20` with `0x82b70`, `0x82c10`, `0x82ac0` | [`Units::tail`] |
//! | `player + 0x2c` | [`Units::player_unit`] |
//! | `0xa58d0`, the tied-handle lookup | [`Units::tied`] (the entity table: [`NetWorld`]'s `by_entity`) |
//!
//! What the stores do not hold is a [`UnitEnv`]: the weapon definition's
//! trigger and magazine records, a rigid body's velocity, the two speed
//! thresholds, the entity rows' flag byte and the network mode. Each has a
//! `logging::gap!` answer in [`NoUnitEnv`], which the run carries on with.

use std::collections::HashMap;

use sim_net::producer::{Forwarded, UnitFacts, Units};
use sim_objects::{ObjectRecord, ObjectTable};
use sim_players::PlayersState;

const NONE: u32 = u32::MAX;

/// `+0` of an object: its definition's tag id.
const DEFINITION: usize = 0x00;
const PARENT: usize = 0x14;
const FIRST_CHILD: usize = 0x10;
const NEXT_SIBLING: usize = 0x0c;
const VELOCITY: usize = 0x88;
const RIGID: usize = 0xb4;
const STILL_FLAGS: usize = 0xc1;
const ENTITY: usize = 0xd4;
const CARRIER_THRESHOLD: usize = 0x13c;
const WEAPON_WORD: usize = 0x210;
const SLOT_BYTES: usize = 0x212;
const SLOT_IDS: usize = 0x218;
const WEAPON_STATES: usize = 0x1a4;
const WEAPON_RECORD_STATES: usize = 0x20c;
const AUX: usize = 0x240;
const CHAIN: usize = 0x24c;
/// A player's unit (`+0x2c` of the player record).
const PLAYER_UNIT: usize = 0x2c;
/// Types 0 and 1 (biped, vehicle) carry weapons.
const CARRIES: u32 = 3;
/// The most links the chain of `+0x24c` has before it is a cycle.
const CHAIN_LIMIT: u32 = 1 << 16;
/// The most trigger or magazine records the forwarded record's flag bytes
/// (`+0x18 + 2 * weapon + i`) hold.
const LIMIT: u32 = 0x34 - 0x18 - 2;

/// A trigger or magazine record of a weapon definition (`0x40` bytes at
/// `+0x2cc`): the word at `+8` and the kind at `+0xc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerRecord {
    pub index: i16,
    pub kind: i16,
}

/// What `0x82d20` reads of a weapon's definition (`+0x2c8` the records,
/// `+0x2d0` the count of state entries, `+0x2d4` the magazine entries of
/// `0xec` bytes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeaponShape {
    pub records: Vec<TriggerRecord>,
    /// The count at `+0x2d0`.
    pub states: i32,
    /// Each magazine entry's word at `+0x34`.
    pub magazines: Vec<u16>,
}

/// The two thresholds and the scale of the moving test: `[[[0x4e034c] +
/// 0x134] + 0x3c]` times `[0x45e1f0]`, `[[0x510c94] + 0x294]` and
/// `[0x45e1f4]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovingScales {
    pub carrying: f32,
    pub other: f32,
    pub z: f32,
}

/// What the stores do not hold.
pub trait UnitEnv {
    /// A weapon definition's records, or `None` for a definition not known.
    fn weapon_shape(&self, definition: u32) -> Option<WeaponShape>;
    /// A rigid body's velocity (`0xba1d0`'s `0x1d09d0` path: zero while it
    /// sleeps); `None` when the handle names no live body, and the object's
    /// own velocity (`+0x88`) answers.
    fn rigid_velocity(&self, rigid: u32) -> Option<[f32; 3]>;
    fn moving_scales(&self) -> MovingScales;
    /// The entity row's flag byte (`+0x44` of the row): bit 2 is the
    /// "allocated on the machine" flag the tail tests.
    fn row_flags(&self, entity: u32) -> u8;
    /// The network block's mode (`[net + 8]`).
    fn network_mode(&self) -> u32;
}

/// The environment of a world that has given none: each answer is a named
/// gap.
pub struct NoUnitEnv;

impl UnitEnv for NoUnitEnv {
    fn weapon_shape(&self, definition: u32) -> Option<WeaponShape> {
        logging::gap!(
            None,
            "sim-net bridge: the weapon definition {definition:#x}'s trigger and magazine records are read by the producer's tail (0x82d20) and no `UnitEnv` was given"
        )
    }
    fn rigid_velocity(&self, _: u32) -> Option<[f32; 3]> {
        logging::gap!(None, "sim-net bridge: a rigid body's velocity (0x1d09d0) is read by the moving test (0x1a1d55) and no `UnitEnv` was given")
    }
    fn moving_scales(&self) -> MovingScales {
        logging::gap!(MovingScales::default(), "sim-net bridge: the moving test's thresholds (0x1a1d55) are read and no `UnitEnv` was given")
    }
    fn row_flags(&self, _: u32) -> u8 {
        logging::gap!(0, "sim-net bridge: an entity row's flag byte (0xa5930) is read by the producer's tail and no `UnitEnv` was given")
    }
    fn network_mode(&self) -> u32 {
        logging::gap!(0, "sim-net bridge: the network mode ([net + 8]) is read by the producer's tail (0x82ac0) and no `UnitEnv` was given")
    }
}

/// [`Units`] over the stores.
pub struct WorldUnits<'a> {
    pub objects: &'a mut ObjectTable,
    pub players: &'a PlayersState,
    /// Entity id to object handle, and back.
    pub by_entity: &'a HashMap<u32, u32>,
    pub env: &'a dyn UnitEnv,
}

fn f32_at(rec: &ObjectRecord, at: usize) -> f32 {
    f32::from_bits(rec.body_u32(at))
}

/// Whether the object's type carries weapons (`1 << type`, tested in its low
/// byte).
fn carries(rec: &ObjectRecord) -> bool {
    1u32.wrapping_shl(u32::from(rec.kind)) & CARRIES != 0
}

impl WorldUnits<'_> {
    /// `object_of`: the object in the handle's slot, whatever its salt.
    fn object(&self, handle: u32) -> &ObjectRecord {
        self.objects
            .at_slot_of(handle)
            .unwrap_or_else(|| panic!("sim-net bridge: the unit {handle:#x} is not in the objects store"))
            .1
    }

    /// `0xcbd50`: the id of the weapon in a unit's slot, from the slot byte.
    fn slot_id(&self, unit: u32, byte: u8) -> u32 {
        if byte == 0xff {
            return NONE;
        }
        let at = SLOT_IDS.wrapping_add((i32::from(byte as i8) * 4) as usize);
        self.object(unit).body_u32(at)
    }

    /// The top of the object's `+0x14` parents.
    fn root(&self, unit: u32) -> u32 {
        let mut root = unit;
        loop {
            let parent = self.object(root).body_u32(PARENT);
            if parent == NONE {
                return root;
            }
            root = parent;
        }
    }

    /// `0xc7100`: the last handle on the chain of `+0x24c` links.
    fn chain_end(&self, object: u32) -> u32 {
        let mut last = NONE;
        let mut at = object;
        for _ in 0..CHAIN_LIMIT {
            let next = self.object(at).body_u32(CHAIN);
            if next == NONE {
                return last;
            }
            last = next;
            at = next;
        }
        panic!("the +0x24c chain from {object:#x} did not end in {CHAIN_LIMIT} links: a cycle")
    }

    /// `0x82b70`.
    fn weapons_up(&self, unit: u32, weapons: &mut [u32; 2]) {
        let root = self.root(unit);
        let object = self.object(root);
        if !carries(object) || object.body_u32(CHAIN) != unit {
            return;
        }
        weapons[0] = self.slot_id(root, object.body_u8(SLOT_BYTES));
        weapons[1] = self.slot_id(root, object.body_u8(SLOT_BYTES + 1));
    }

    /// `0x82c10`.
    fn weapons_down(&self, unit: u32, weapons: &mut [u32; 2]) {
        let mut child = self.object(self.root(unit)).body_u32(FIRST_CHILD);
        while child != NONE {
            let object = self.object(child);
            if carries(object) && object.body_u32(CHAIN) != NONE && self.chain_end(child) == unit {
                if weapons[0] == NONE {
                    weapons[0] = self.slot_id(child, object.body_u8(SLOT_BYTES));
                }
                if weapons[1] == NONE {
                    weapons[1] = self.slot_id(child, object.body_u8(SLOT_BYTES + 1));
                }
            }
            child = object.body_u32(NEXT_SIBLING);
        }
    }

    /// `0xa5930` (`want_set`) and `0xa5980` (not): the unit's entity handle
    /// when its row's flag bit 2 is set (or clear), `NONE` otherwise.
    fn tied_entity(&self, unit: u32, want_set: bool) -> u32 {
        if unit == NONE {
            return NONE;
        }
        let handle = self.object(unit).body_u32(ENTITY);
        if handle == NONE {
            return NONE;
        }
        if (self.env.row_flags(handle) & 4 != 0) == want_set { handle } else { NONE }
    }

    /// `0x82ac0`: the record's trigger fields, for a record with a positive
    /// timer naming an object with a tied handle.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn trigger(&self, src: &[u8], out: &mut Forwarded) {
        let word = |at: usize| u32::from_le_bytes([src[at], src[at + 1], src[at + 2], src[at + 3]]);
        let (a, b) = (f32::from_bits(word(0x1c)), f32::from_bits(word(0x20)));
        if !(a > 0.0) && !(b > 0.0) {
            return;
        }
        let handle = word(0);
        // `0xbadc0(handle, -1)`: the object when its salt matches.
        if handle == NONE || self.objects.by_raw(handle).is_none() {
            return;
        }
        let mode = self.env.network_mode();
        let tied = self.tied_entity(handle, !(mode == 3 || mode == 5));
        if tied == NONE {
            return;
        }
        out.set_u32(0x28, tied);
        out.set_u32(0x2c, word(4));
        out.set_u32(0x20, word(0x1c));
        out.set_u32(0x24, word(0x20));
    }
}

impl Units for WorldUnits<'_> {
    fn facts(&self, unit: u32) -> UnitFacts {
        let object = self.object(unit);
        UnitFacts { weapons: object.body_u32(WEAPON_WORD), aux: object.body_u8(AUX) as i8 }
    }

    /// The root's velocity: its rigid body's when it has a live one (zero
    /// for a body that holds still), else the object's own. Its length with
    /// `z` scaled is tested against the threshold.
    fn moving(&mut self, unit: u32) -> bool {
        let scales = self.env.moving_scales();
        let object = self.object(unit);
        let mut speed = 0.0f32;
        if object.body_u8(STILL_FLAGS) & 1 == 0 {
            let root = self.object(self.root(unit));
            let rigid = root.body_u32(RIGID);
            let v = match (rigid != NONE).then(|| self.env.rigid_velocity(rigid)).flatten() {
                Some(_) if root.body_u8(STILL_FLAGS) & 1 != 0 => [0.0; 3],
                Some(v) => v,
                None => [f32_at(root, VELOCITY), f32_at(root, VELOCITY + 4), f32_at(root, VELOCITY + 8)],
            };
            let z = v[2] * scales.z;
            let (x, y, z) = (f64::from(v[0]), f64::from(v[1]), f64::from(z));
            speed = (((x * x) + (y * y)) + (z * z)).sqrt() as f32;
        }
        let threshold = if carries(object) && object.body_u32(CARRIER_THRESHOLD) != NONE { scales.carrying } else { scales.other };
        // `comiss; jb`: below, or unordered, is no.
        speed >= threshold
    }

    fn tail(&mut self, unit: u32, src: &[u8], out: &mut Forwarded) {
        out.set_u32(0x28, NONE);
        out.set_u32(0x2c, NONE);
        out.set_u32(0x20, 0);
        out.set_u32(0x24, 0);
        out.0[0x18..0x1c].fill(0);
        out.0[0x30] = 0;
        out.0[0x31] = 0;
        out.0[0x1c] = 0;
        if unit == NONE {
            return;
        }
        let object = self.object(unit);
        let mut weapons = [self.slot_id(unit, object.body_u8(SLOT_BYTES)), self.slot_id(unit, object.body_u8(SLOT_BYTES + 1))];
        if weapons == [NONE, NONE] {
            self.weapons_up(unit, &mut weapons);
            if weapons == [NONE, NONE] {
                self.weapons_down(unit, &mut weapons);
            }
        }
        for (i, &weapon) in weapons.iter().enumerate() {
            if weapon == NONE {
                continue;
            }
            let held = weapon;
            let Some(shape) = self.env.weapon_shape(self.object(held).body_u32(DEFINITION)) else { continue };
            let mut j = 0usize;
            while j < shape.records.len() {
                let record = shape.records[j];
                let state = WEAPON_RECORD_STATES + 0xc * j;
                let index = i32::from(record.index);
                if index >= 0 && index <= shape.states.wrapping_sub(1) {
                    let at = WEAPON_STATES + index as usize * 0x34 + 4;
                    let flags = self.object(held).body_u16(at);
                    if flags as u8 & 0x80 != 0 {
                        let (h, _) = self.objects.at_slot_of(held).expect("the weapon is in the store");
                        self.objects.get_mut(h).expect("the weapon is in the store").set_body_u16(at, flags & 0xff7f);
                        out.0[0x30 + i] = 1;
                    }
                }
                let mark = |out: &mut Forwarded| {
                    assert!(j < LIMIT as usize, "a weapon definition lists {} records; the forwarded record holds {LIMIT}", j + 1);
                    out.0[0x18 + 2 * i + j] = 1;
                };
                let held_rec = self.object(held);
                match record.kind {
                    1 => {
                        let magazine = record.index as u16;
                        if held_rec.body_u8(state + 4) & 0x20 != 0 && magazine != 0xffff {
                            let at = usize::try_from(magazine as i16)
                                .unwrap_or_else(|_| panic!("a weapon record names the magazine {}", magazine as i16));
                            let word = shape
                                .magazines
                                .get(at)
                                .unwrap_or_else(|| panic!("a weapon record names the magazine {at}; its definition lists {}", shape.magazines.len()));
                            if *word == 1 {
                                mark(out);
                                out.0[0x1c] = 1;
                            }
                        }
                    }
                    2 => {
                        let kind = held_rec.body_u8(state);
                        if kind == 1 || kind == 2 {
                            mark(out);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
        }
        if out.0[0x1c] != 0 {
            self.trigger(src, out);
        }
    }

    fn player_unit(&self, datum: u32) -> u32 {
        let players = &self.players.players;
        players.handle_at(datum as u16).and_then(|h| players.get(h)).map_or(NONE, |p| p.u32_at(PLAYER_UNIT))
    }

    /// `0xa58d0`: the object a tied entity id names, `NONE` for none.
    fn tied(&mut self, handle: u32) -> u32 {
        self.by_entity.get(&handle).copied().unwrap_or(NONE)
    }
}

#[cfg(test)]
mod tests;
