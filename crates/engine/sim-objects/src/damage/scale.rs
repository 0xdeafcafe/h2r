//! `d9b60`, the damage scale of one record, as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage instance callees"). Read at its
//! address with `h2 disasm`: `eax` the record, `ecx` the damage definition
//! block (the definition's `+10`), `ebx` the victim; one stack word, a
//! byte the callee sets to 1 on one path (the caller cleared it); `xmm0`
//! the scale.
//!
//! In order:
//!
//! 1. The block's `+10` and `+14` are a range: when they are not equal
//!    (a NaN counts as not equal) a value is drawn from the shared stream
//!    (`[[0x4e7408]]`, `x * 0x19660d + 0x3c6ef35f`), the high half scaled
//!    by `[0x45dc50]` and interpolated on the x87 at 53 bits and stored as
//!    `f32`; otherwise the value is `+10`.
//! 2. `(1 - record[+54]) * block[+0c] + value * record[+54]`, times
//!    `record[+5c]`.
//! 3. A record owner (`+0c`, not -1) whose object `badc0(owner, 3)` finds
//!    (and its parent object, `+24c`, when it has one) has an AI damage
//!    modifier (`+12c`, not -1): `1c8440` may change the amount. With the
//!    game type (`[[0x4e6948] + 8]`) 1, a unit victim whose `+134` bit 31
//!    is set and an owner whose `+138` word is not 1, the amount is 0.
//! 4. When the table `[[0x4e9ae8] + 0xc14] * 4 + 0x55e4d0` holds an entry:
//!    the amount times `15dec0(record[+8], d7ae0(victim))`; the record's
//!    `+68` byte is cleared when that factor is 0.
//! 5. Otherwise a record word `+10` that is not -1, with game type 1,
//!    turns the amount into `1e9700(0)` times the amount, and the byte is
//!    set, unless the word is in `0..16` and its bit is set in the set
//!    at `[0x4f55ec] + 0xc4` (then the amount is as it was, byte clear).

use std::future::Future;

use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Jpt;

use super::guest::{GAME_MODE_RECORD, GuestMem, IMAGE_ONE, IMAGE_ZERO, unit_kind};
use super::record::{BLOCK_OFFSET, DamageRecord};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;

/// The shared random stream's pointer.
pub const RANDOM: u32 = 0x004e_7408;
/// The range's scale, `[0x45dc50]`.
pub const RANGE_SCALE: u32 = 0x0045_dc50;
/// The table the amount's relation switch reads and the world word that
/// indexes it.
pub const WORLD: u32 = 0x004e_9ae8;
pub const RELATION_TABLE: u32 = 0x0055_e4d0;
/// The set whose bits turn the difficulty off, and its offset.
pub const DIFFICULTY_SET: u32 = 0x004f_55ec;

/// One step of the random stream: `seed * 0x19660d + 0x3c6ef35f`.
const STREAM_MULTIPLIER: u32 = 0x0019_660d;
const STREAM_INCREMENT: u32 = 0x3c6e_f35f;
/// The `badc0` type mask of a biped or a vehicle.
const UNITS: u32 = 3;
/// The game type in which the friendly-fire and difficulty rules apply.
const RULED_GAME_TYPE: u32 = 1;
/// The game-mode record's game type word.
const GAME_TYPE: Off<u32> = Off::new(8);
/// The world's word that picks the relation table's entry.
const WORLD_RELATION: Off<u32> = Off::new(0xc14);
/// Where the difficulty set's bits start in the set.
const DIFFICULTY_BITS: u32 = 0xc4;
/// How many team words the difficulty set holds bits for.
const DIFFICULTY_TEAMS: i32 = 16;
/// The owner's team that is damaged by an owner on no team.
const NEUTRAL_TEAM: i16 = 1;
/// The victim's unit flags bit 31: it is protected from owners on teams
/// other than [`NEUTRAL_TEAM`].
const PROTECTED: u32 = 1 << 31;

/// The calls the scale makes.
pub trait ScaleHost: GuestMem {
    /// `badc0(eax: handle; stack: mask)`: the body of the live object of a
    /// type in the mask, else 0.
    fn lookup(&mut self, handle: u32, mask: u32) -> impl Future<Output = u32> + Send;
    /// `1c8440(ecx: actor, edx: the amount's address; stack: record)`.
    fn ai_modifier(&mut self, actor: u32, amount: u32, record: u32) -> impl Future<Output = ()> + Send;
    /// `d7ae0(eax: object)`: `eax`.
    fn owner_chain(&mut self, object: Datum) -> impl Future<Output = u32> + Send;
    /// `15dec0(eax: the chain, ecx: the record's `+8`)`: `xmm0`.
    fn relation(&mut self, chain: u32, owner: u32) -> impl Future<Output = f32> + Send;
    /// `1e9700(0)`: `xmm0`.
    fn difficulty(&mut self) -> impl Future<Output = f32> + Send;
    /// The chevy cheat is on for the tick this runs in. The default is off: retail.
    fn chevy(&self) -> bool {
        false
    }
}

/// What the scale answers: `xmm0`, and whether it set the caller's byte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub value: f32,
    pub flag: bool,
}

/// The object type of a vehicle.
const VEHICLE: u8 = 1;

/// `d9b60 (eax: record, ecx: block, ebx: victim; stack: byte) -> xmm0`.
/// `amount` is the guest address of the 4-byte local `1c8440` reads and
/// writes. With the chevy cheat on, the scale against a vehicle is 0 whatever the steps made of it
/// (the original tests it after the last of them); the byte is as they left it.
pub async fn scale<H: ScaleHost>(h: &mut H, amount: u32, record: u32, block: u32, victim: Datum) -> Scale {
    let mut s = scale_steps(h, amount, record, block, victim).await;
    if h.chevy() && h.field(h.body(victim), ObjectCore::BODY_KIND) == VEHICLE {
        s.value = 0.0;
    }
    s
}

/// [`scale`]'s steps, which every path of the function ends.
async fn scale_steps<H: ScaleHost>(h: &mut H, amount: u32, record: u32, block: u32, victim: Datum) -> Scale {
    let jpt = block.wrapping_sub(BLOCK_OFFSET);
    let [a, b] = h.field(jpt, Jpt::DAMAGE_UPPER_BOUND);
    let mut value = a;
    if !(a == b) {
        let seed_at = h.read_u32(RANDOM);
        let seed = h.read_u32(seed_at).wrapping_mul(STREAM_MULTIPLIER).wrapping_add(STREAM_INCREMENT);
        h.write_u32(seed_at, seed);
        let draw = f64::from(seed >> 16);
        let k = f64::from(h.f32_at(RANGE_SCALE));
        value = ((draw * k) * (f64::from(b) - f64::from(a)) + f64::from(a)) as f32;
    }
    let share = h.field(record, DamageRecord::SHARE);
    let one = h.f32_at(IMAGE_ONE);
    let mixed = (one - share) * h.field(jpt, Jpt::DAMAGE_LOWER_BOUND) + value * share;
    let mut result = mixed * h.field(record, DamageRecord::MULTIPLIER);
    h.put_f32(amount, result);

    let owner = h.field(record, DamageRecord::OWNER_OBJECT).0;
    if owner != u32::MAX {
        let found = h.lookup(owner, UNITS).await;
        if found != 0 {
            let mut who = found;
            // The unit that mans the owner's gun takes the AI's modifier.
            let gunner = h.field(kind_part(found), UnitPart::GUNNER);
            if gunner.0 != u32::MAX {
                who = h.body(gunner);
            }
            let actor = h.field(kind_part(who), UnitPart::ACTOR).0;
            if actor != u32::MAX {
                h.ai_modifier(actor, amount, record).await;
                result = h.f32_at(amount);
            }
            let game_type = h.field(h.read_u32(GAME_MODE_RECORD), GAME_TYPE);
            if game_type == RULED_GAME_TYPE {
                let victim_body = h.body(victim);
                if unit_kind(h.field(victim_body, ObjectCore::BODY_KIND))
                    && (h.field(kind_part(victim_body), UnitPart::FLAGS) & PROTECTED) != 0
                    && h.field(kind_part(who), UnitPart::TEAM) != NEUTRAL_TEAM
                {
                    h.put_f32(amount, 0.0);
                    result = 0.0;
                }
            }
        }
    }

    let world = h.read_u32(WORLD);
    let index = h.field(world, WORLD_RELATION);
    if h.read_u32(index.wrapping_mul(4).wrapping_add(RELATION_TABLE)) != 0 {
        let chain = h.owner_chain(victim).await;
        let relation = h.relation(chain, h.field(record, DamageRecord::OWNER_PLAYER).0).await;
        let scaled = relation * h.f32_at(amount);
        if relation == h.f32_at(IMAGE_ZERO) {
            h.set_field(record, DamageRecord::EMP, 0);
        }
        return Scale { value: scaled, flag: false };
    }

    let team = h.field(record, DamageRecord::OWNER_TEAM);
    if team == -1 || h.field(h.read_u32(GAME_MODE_RECORD), GAME_TYPE) != RULED_GAME_TYPE {
        return Scale { value: result, flag: false };
    }
    let slot = i32::from(team);
    if (0..DIFFICULTY_TEAMS).contains(&slot) {
        let set = h.read_u32(DIFFICULTY_SET).wrapping_add(DIFFICULTY_BITS);
        let bit = (slot << 4) + 1;
        let w = h.read_u32(set.wrapping_add(((bit >> 5) as u32).wrapping_mul(4)));
        if w & (1u32 << (bit & 31)) != 0 {
            return Scale { value: h.f32_at(amount), flag: false };
        }
    }
    let difficulty = h.difficulty().await;
    Scale { value: difficulty * result, flag: true }
}

#[cfg(test)]
mod tests;
