//! The damage group's appliers as typed entries (docs/engine/
//! lifted-to-rust-map.md, slice K): `d6a70`, the shield-depleted step the
//! depletion `d6800` ends with, over `sim_objects::damage::shield`. The
//! entry reads the body's damage fields through the object table's header
//! (`[[0x4e0300] + 0x44] + slot * 12 + 8`) and writes the two words the
//! kernel changes through the typed `DamageBody`'s offsets.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `176780` recharge effect | `edx` object, `ebx` `[0x467420]`, `xmm0` 0; stack: effect, 0, 0, 0 | none |
//! | `ba7f0` shield effect | stack: object, all ones, 2, all ones | `eax` |
//!
//! `d5b60`, the damage information, is the Rust leaf
//! ([`crate::sim_damage_leaves::info_of`]).

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use guest_layout::RecordImage;
use hooks::Builder;
use sim_objects::damage::shield::{self, ShieldHost};
use sim_objects::damage_update::{DamageBody, at};

use crate::callouts::{Scratch, call};

/// The label of the entries.
pub const LABEL: &str = "damage appliers: typed";

const RECHARGE_EFFECT: u32 = 0x0017_6780;
const SHIELD_EFFECT: u32 = 0x000b_a7f0;
/// The owner word `d6a70` passes `176780` in `ebx`.
const OWNER: u32 = 0x0046_7420;
/// The scratch block the callees' frames lie below.
const FRAME: u32 = 0x40;
/// The body's flag word and the shield's running sum.
const FLAGS: u32 = 0x10a;
const SHIELD_SUM: u32 = 0xf4;
/// The damage information's recharge effect.
const INFO_EFFECT: u32 = 0xb0;

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 1] = [&points::DAMAGE_SHIELD_DEPLETED];

/// The guest functions the entries call out to, declared so the lift keeps
/// them (docs/lifter/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[RECHARGE_EFFECT, SHIELD_EFFECT];

fn fault<T>(what: &str, at: u32, r: Result<T, guest_layout::memory::MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("damage appliers: {what} {at:#x}: {e:?}"))
}

/// The live host for one object.
struct ShieldCalls {
    cx: Cx,
    object: u32,
    body: u32,
    scratch: Scratch,
}

impl ShieldCalls {
    fn open(cx: &Cx, object: u32) -> Self {
        let array = fault("read", points::OBJECTS.base, cx.read(|m| m.u32(points::OBJECTS.base)));
        let data = fault("read", array, cx.read(|m| m.u32(array.wrapping_add(DATA))));
        let header = data.wrapping_add((object & 0xffff) * 12);
        let body = fault("read", header, cx.read(|m| m.u32(header.wrapping_add(8))));
        ShieldCalls { cx: cx.clone(), object, body, scratch: Scratch::new(cx, FRAME) }
    }

    fn u32_at(&self, at: u32) -> u32 {
        fault("read", at, self.cx.read(|m| m.u32(at)))
    }
}

impl ShieldHost for ShieldCalls {
    fn body(&self) -> DamageBody {
        let at = self.body.wrapping_add(at::BODY);
        let bytes = fault("read", at, self.cx.read(|m| m.bytes(at, DamageBody::SIZE)));
        DamageBody::from_retail(&bytes)
    }

    fn set_shield_sum(&mut self, v: f32) {
        let at = self.body.wrapping_add(SHIELD_SUM);
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_bits().to_le_bytes())));
    }

    fn set_flags(&mut self, v: u16) {
        let at = self.body.wrapping_add(FLAGS);
        fault("write", at, self.cx.write(|m| m.write(at, &v.to_le_bytes())));
    }

    fn info(&mut self) -> u32 {
        crate::sim_damage_leaves::info_of(&self.cx, self.object)
    }

    fn info_effect(&self, info: u32) -> u32 {
        self.u32_at(info.wrapping_add(INFO_EFFECT))
    }

    fn owner(&self) -> u32 {
        self.u32_at(OWNER)
    }

    async fn recharge_effect(&mut self, effect: u32, owner: u32) {
        let c = GuestCall::new(RECHARGE_EFFECT).edx(self.object).ebx(owner).xmm0(0).args([effect, 0, 0, 0]);
        call(&self.cx, "damage recharge effect 176780", self.scratch.below(c)).await;
    }

    async fn shield_effect(&mut self) -> u32 {
        let c = GuestCall::new(SHIELD_EFFECT).args([self.object, u32::MAX, 2, u32::MAX]);
        call(&self.cx, "damage shield effect ba7f0", self.scratch.below(c)).await.eax
    }
}

/// `d6a70 (object: edi) -> eax`.
async fn shield_depleted(cx: Cx) -> EntryResult {
    let object = cx.entry().edi;
    let mut host = ShieldCalls::open(&cx, object);
    let eax = shield::shield_depleted(&mut host, object & 0xffff).await;
    Ok(Ret::new(eax, 0))
}

pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(GUEST_CALLS);
    b.raw()
        .implement_async(&points::DAMAGE_SHIELD_DEPLETED, LABEL, |cx| -> EntryFuture { Box::pin(shield_depleted(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
