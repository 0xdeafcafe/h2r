//! The damage group's appliers as typed entries (docs/engine/
//! lifted-to-rust-map.md, slice K): `d6a70`, the shield-depleted step the
//! depletion `d6800` ends with, over `sim_objects::damage::shield`, and
//! `d6bc0`, the object's destruction, over `sim_objects::damage::destroyed`. The
//! entry reads the body's damage fields through the object table's header
//! (`[[0x4e0300] + 0x44] + slot * 12 + 8`) and writes the two words the
//! kernel changes through the typed `DamageBody`'s offsets.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `176780` recharge effect | `edx` object, `ebx` `[0x467420]`, `xmm0` 0; stack: effect, 0, 0, 0 | none |
//! | `ba7f0` shield effect | stack: object, all ones, 2, all ones | `eax` |
//! | `d6800` depletion | stack: object, `[0x467420]`, 1, 0 | none (`eax` unused) |
//! | `dae60` section effect | stack: information, object, `[0x467420]`, index, record | none |
//! | `e6460` unit destroyed | stack: object | none |
//! | `d6b60` children detached | stack: object | none |
//! | `b8540` finish | stack: object | `eax` |
//!
//! The `0x34`-byte record `dae60` fills is retail's: at `ESP - 0x34` of the
//! entry, zeroed once, so the callee's address is the one retail passed.
//!
//! `d5b60`, the damage information, is the Rust leaf
//! ([`crate::sim_damage_leaves::info_of`]).

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use guest_layout::RecordImage;
use hooks::Builder;
use sim_objects::damage::destroyed::{self, DestroyedHost};
use sim_objects::damage::shield::{self, ShieldHost};
use sim_objects::damage_update::{DamageBody, at};

use crate::callouts::{Scratch, call};

/// The label of the entries.
pub const LABEL: &str = "damage appliers: typed";

const RECHARGE_EFFECT: u32 = 0x0017_6780;
const SHIELD_EFFECT: u32 = 0x000b_a7f0;
const DEPLETE: u32 = 0x000d_6800;
const SECTION_EFFECT: u32 = 0x000d_ae60;
const UNIT_DESTROYED: u32 = 0x000e_6460;
const DETACH_CHILDREN: u32 = 0x000d_6b60;
const FINISH: u32 = 0x000b_8540;
/// The owner word `d6a70` passes `176780` in `ebx`.
const OWNER: u32 = 0x0046_7420;
/// The scratch block the callees' frames lie below.
const FRAME: u32 = 0x40;
/// The frame the destruction keeps below its `ESP` (`sub esp, 34` and
/// three pushes), and where its `0x34`-byte record lies in it.
const DESTROYED_FRAME: u32 = 0x40;
const RECORD: u32 = 0x0c;
const RECORD_SIZE: usize = 0x34;
/// The body's type byte, the information's sections and their size.
const KIND: u32 = 0xaa;
const SECTION_COUNT: u32 = 0xbc;
const SECTIONS: u32 = 0xc0;
const SECTION_SIZE: u32 = 0x38;
/// The body's flag word and the shield's running sum.
const FLAGS: u32 = 0x10a;
const SHIELD_SUM: u32 = 0xf4;
/// The damage information's recharge effect.
const INFO_EFFECT: u32 = 0xb0;

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 2] = [&points::DAMAGE_SHIELD_DEPLETED, &points::DAMAGE_DESTROYED];

/// The guest functions the entries call out to, declared so the lift keeps
/// them (docs/lifter/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[RECHARGE_EFFECT, SHIELD_EFFECT, DEPLETE, SECTION_EFFECT, UNIT_DESTROYED, DETACH_CHILDREN, FINISH];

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

impl DestroyedHost for ShieldCalls {
    fn kind(&self) -> u8 {
        let at = self.body.wrapping_add(KIND);
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }

    fn info(&mut self) -> u32 {
        crate::sim_damage_leaves::info_of(&self.cx, self.object)
    }

    fn owner(&self) -> u32 {
        self.u32_at(OWNER)
    }

    fn count(&self, info: u32) -> i32 {
        self.u32_at(info.wrapping_add(SECTION_COUNT)) as i32
    }

    fn section_flags(&self, info: u32, index: u32) -> u8 {
        let sections = self.u32_at(info.wrapping_add(SECTIONS));
        let at = sections.wrapping_add(index.wrapping_mul(SECTION_SIZE)).wrapping_add(4);
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }

    fn clear_record(&mut self) {
        let at = self.scratch.at(RECORD);
        fault("write", at, self.cx.write(|m| m.write(at, &[0u8; RECORD_SIZE])));
    }

    async fn deplete(&mut self, owner: u32) {
        let c = GuestCall::new(DEPLETE).args([self.object, owner, 1, 0]);
        call(&self.cx, "damage deplete d6800", self.scratch.below(c)).await;
    }

    async fn section_effect(&mut self, info: u32, owner: u32, index: u32) {
        let record = self.scratch.at(RECORD);
        let c = GuestCall::new(SECTION_EFFECT).args([info, self.object, owner, index, record]);
        call(&self.cx, "damage section effect dae60", self.scratch.below(c)).await;
    }

    async fn unit_destroyed(&mut self) {
        let c = GuestCall::new(UNIT_DESTROYED).args([self.object]);
        call(&self.cx, "damage unit destroyed e6460", self.scratch.below(c)).await;
    }

    async fn detach_children(&mut self) {
        let c = GuestCall::new(DETACH_CHILDREN).args([self.object]);
        call(&self.cx, "damage children detached d6b60", self.scratch.below(c)).await;
    }

    async fn finish(&mut self) -> u32 {
        let c = GuestCall::new(FINISH).args([self.object]);
        call(&self.cx, "damage finish b8540", self.scratch.below(c)).await.eax
    }
}

/// `d6bc0 (object: stack 0) -> eax`; `ret 4`.
async fn destroyed_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = ShieldCalls::open(&cx, object);
    host.scratch = Scratch::new(&cx, DESTROYED_FRAME);
    let eax = destroyed::destroyed(&mut host).await;
    Ok(Ret::new(eax, 4))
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
    b.raw()
        .implement_async(&points::DAMAGE_DESTROYED, LABEL, |cx| -> EntryFuture { Box::pin(destroyed_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
