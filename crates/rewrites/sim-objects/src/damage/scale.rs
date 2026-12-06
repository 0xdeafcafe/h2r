//! `d9b60`, the damage scale of one record, as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Damage instance callees"). Read at its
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

use guest_layout::Datum;
use sim_tags::TagBytes;
use sim_tags::formats::TagFormat;

use super::guest::{GuestMem, MODE_RECORD, ONE, ZERO, unit_kind};
use crate::damage_steps::{self, AmountIn, Branch, DamageSteps};
use crate::movement::{Kind, MovementModel};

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
    /// The amount a game's registered step answers for this record, in
    /// place of steps 1 and 2 (the range, the blend and the record's
    /// `+5c`; docs/rewrites/h3-bipeds.md, "Shields and damage"). `None`
    /// runs Halo 2's.
    fn blend(&mut self, _record: u32, _block: u32, _victim: Datum) -> impl Future<Output = Option<f32>> + Send {
        async { None }
    }
}

/// The victim body's type byte; a biped's is 0.
const KIND: u32 = 0xaa;
/// The victim body's definition tag.
const TAG: u32 = 0x00;
/// The damage definition block's start in its record: the `jpt!` data
/// begins this far before the block.
const DAMAGE: u32 = 0x10;

/// The amount a game's registered step answers for `record` against
/// `victim` (steps 1 and 2 of [`scale`], docs/rewrites/h3-bipeds.md,
/// "Shields and damage"), for a host's [`ScaleHost::blend`]: the match's
/// model, the registry and the loaded map's format table are the process's.
/// `None` runs Halo 2's: the model has no step for a biped victim, the
/// victim is not a biped, or the step is a gap (logged).
pub fn registered_amount<H: ScaleHost>(h: &mut H, tags: &dyn TagBytes, record: u32, block: u32, victim: Datum) -> Option<f32> {
    amount_with(
        h,
        &crate::damage_steps::registered(),
        crate::movement::resolve(),
        sim_tags::formats::of,
        tags,
        record,
        block,
        victim,
    )
}

/// [`registered_amount`] over a registry, a model and a format table the
/// caller holds.
#[allow(clippy::too_many_arguments)]
pub fn amount_with<H: ScaleHost>(
    h: &mut H,
    steps: &DamageSteps,
    model: MovementModel,
    format_of: impl Fn(u32) -> TagFormat,
    tags: &dyn TagBytes,
    record: u32,
    block: u32,
    victim: Datum,
) -> Option<f32> {
    if matches!(model, MovementModel::Halo1 | MovementModel::Halo2) || victim.is_none() {
        return None;
    }
    let body = h.body(victim);
    if h.read_u8(body.wrapping_add(KIND)) != 0 {
        return None;
    }
    let tag = h.read_u32(body.wrapping_add(TAG));
    match damage_steps::branch(model, steps.claim(model, Kind::Biped, format_of(tag))) {
        Branch::Step(model) => {
            let step = steps.for_model(model)?;
            let seed_at = h.read_u32(RANDOM);
            let input = AmountIn {
                damage: block.wrapping_sub(DAMAGE),
                share: h.f32_at(record.wrapping_add(0x54)),
                multiplier: h.f32_at(record.wrapping_add(0x5c)),
                bump: h.read_u8(record.wrapping_add(0x68)) != 0,
                seed: h.read_u32(seed_at),
            };
            let out = damage_steps::ran(step.amount(tags, &input), model, tag)?;
            h.write_u32(seed_at, out.seed);
            Some(out.amount)
        }
        Branch::Gap(model) => {
            crate::movement::note_gap(model, Kind::Biped, tag);
            None
        }
        Branch::Halo2 => None,
    }
}

/// What the scale answers: `xmm0`, and whether it set the caller's byte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub value: f32,
    pub flag: bool,
}

/// `d9b60 (eax: record, ecx: block, ebx: victim; stack: byte) -> xmm0`.
/// `amount` is the guest address of the 4-byte local `1c8440` reads and
/// writes.
pub async fn scale<H: ScaleHost>(h: &mut H, amount: u32, record: u32, block: u32, victim: Datum) -> Scale {
    let mut result = match h.blend(record, block, victim).await {
        Some(v) => v,
        None => {
            let a = h.f32_at(block.wrapping_add(0x10));
            let b = h.f32_at(block.wrapping_add(0x14));
            let mut value = a;
            if !(a == b) {
                let seed_at = h.read_u32(RANDOM);
                let seed = h.read_u32(seed_at).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
                h.write_u32(seed_at, seed);
                let draw = f64::from(seed >> 16);
                let k = f64::from(h.f32_at(RANGE_SCALE));
                value = ((draw * k) * (f64::from(b) - f64::from(a)) + f64::from(a)) as f32;
            }
            let share = h.f32_at(record.wrapping_add(0x54));
            let one = h.f32_at(ONE);
            let mixed = (one - share) * h.f32_at(block.wrapping_add(0x0c)) + value * share;
            mixed * h.f32_at(record.wrapping_add(0x5c))
        }
    };
    h.put_f32(amount, result);

    let owner = h.read_u32(record.wrapping_add(0x0c));
    if owner != u32::MAX {
        let found = h.lookup(owner, 3).await;
        if found != 0 {
            let mut who = found;
            let parent = h.read_u32(found.wrapping_add(0x24c));
            if parent != u32::MAX {
                who = h.body(Datum(parent));
            }
            let actor = h.read_u32(who.wrapping_add(0x12c));
            if actor != u32::MAX {
                h.ai_modifier(actor, amount, record).await;
                result = h.f32_at(amount);
            }
            let game_type = h.read_u32(h.read_u32(MODE_RECORD).wrapping_add(8));
            if game_type == 1 {
                let victim_body = h.body(victim);
                if unit_kind(h.read_u8(victim_body.wrapping_add(0xaa)))
                    && (h.read_u32(victim_body.wrapping_add(0x134)) >> 31) & 1 != 0
                    && h.read_u16(who.wrapping_add(0x138)) != 1
                {
                    h.put_f32(amount, 0.0);
                    result = 0.0;
                }
            }
        }
    }

    let world = h.read_u32(WORLD);
    let index = h.read_u32(world.wrapping_add(0xc14));
    if h.read_u32(index.wrapping_mul(4).wrapping_add(RELATION_TABLE)) != 0 {
        let chain = h.owner_chain(victim).await;
        let relation = h.relation(chain, h.read_u32(record.wrapping_add(8))).await;
        let scaled = relation * h.f32_at(amount);
        if relation == h.f32_at(ZERO) {
            h.write_u8(record.wrapping_add(0x68), 0);
        }
        return Scale { value: scaled, flag: false };
    }

    let word = h.read_u16(record.wrapping_add(0x10));
    if word == 0xffff || h.read_u32(h.read_u32(MODE_RECORD).wrapping_add(8)) != 1 {
        return Scale { value: result, flag: false };
    }
    let slot = i32::from(word as i16);
    if (0..16).contains(&slot) {
        let set = h.read_u32(DIFFICULTY_SET).wrapping_add(0xc4);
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
