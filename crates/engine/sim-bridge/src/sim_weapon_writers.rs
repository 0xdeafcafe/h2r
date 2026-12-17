//! The weapon group's barrel and magazine writers as typed entries
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, slice K), over
//! `sim_objects::weapon::writers`: `100390`, `1003e0`, `102a80`, `102b90`
//! and `102cc0`.
//!
//! Each reads the weapon's header and body into an [`ObjectRecord`] as
//! `sim_weapon` does, runs the kernel on it (which writes through
//! `WeaponPart`), and writes the bytes it changed back to the guest; the
//! callees that read the body are awaited guest calls, the body written out
//! before and read back after.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `1008f0` rounds | `eax` magazine; stack: weapon, 0 | `eax` |
//! | `1058b0` set state | stack: weapon, state, 0 | `ecx` |
//! | `105a80` notify | `eax` code, `ecx` from set state; stack: weapon, magazine | `eax` |
//! | `1039a0` start effect | `eax` effect, `ecx` weapon; stack: none, 0, 0 | `eax` |
//! | `100b80` rounds changed | `eax` magazine; stack: weapon, delta | none |
//! | `a7cd0` replicate | `eax` weapon | `eax` |
//!
//! `101e80`, the idle test, is the Rust leaf (`sim_weapon_leaves`), run in
//! the kernel on the body.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::weapon::writers::{self, Definition, WriterHost};
use sim_objects::{ObjectCore, ObjectRecord};

use crate::callouts::Scratch;
use crate::sim_vehicle::{NONE, VehicleCalls};

/// The label of the entries.
pub const LABEL: &str = "weapon writers: typed";

/// The scratch block the callees' frames lie below.
const FRAME: u32 = 0x40;

const ROUNDS: u32 = 0x0010_08f0;
const SET_STATE: u32 = 0x0010_58b0;
const NOTIFY: u32 = 0x0010_5a80;
const START_EFFECT: u32 = 0x0010_39a0;
const ROUNDS_CHANGED: u32 = 0x0010_0b80;
const REPLICATE: u32 = 0x000a_7cd0;

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 5] = [
    &points::WEAPON_BARREL_MARK_4,
    &points::WEAPON_BARREL_MARK_20,
    &points::WEAPON_MAGAZINE_START,
    &points::WEAPON_MAGAZINE_FILL,
    &points::WEAPON_MAGAZINE_BEGIN,
];

/// The guest functions the entries call out to, declared so the lift keeps
/// them (docs/recompiler/emit/lift-pruning.md, "The replaced list").
/// `START_EFFECT`, `SET_STATE`, `ROUNDS`, `ROUNDS_CHANGED` and `NOTIFY` are typed entries (`sim_weapon_fire`), reached through their hooks.
pub const GUEST_CALLS: &[u32] = &[REPLICATE];

/// The live host: the weapon's body, read and written through the entry's
/// `Cx`.
struct WriterCalls(VehicleCalls);

impl WriterCalls {
    /// The weapon `handle` names: its host, and its body.
    fn open(cx: &Cx, handle: u32) -> (Self, ObjectRecord) {
        let (body_addr, body) = VehicleCalls::record(cx, handle);
        let scratch = Scratch::new(cx, FRAME);
        let host = VehicleCalls { cx: cx.clone(), scratch, body_addr, synced: body.body.clone(), record: 0 };
        (WriterCalls(host), body)
    }

    /// The weapon definition's address.
    fn definition_at(&self, body: &ObjectRecord) -> u32 {
        self.0.definition_address(body.field(ObjectCore::DEFINITION).raw())
    }
}

impl WriterHost for WriterCalls {
    fn definition(&self, body: &ObjectRecord) -> Definition {
        Definition { kind: self.0.u16_at(self.definition_at(body) + 0x292) }
    }

    fn magazine(&self, body: &ObjectRecord, index: i32, at: u32, size: u32) -> u32 {
        let d = self.definition_at(body);
        let record = self.0.u32_at(d + 0x2c4).wrapping_add((index as u32).wrapping_mul(0x5c)).wrapping_add(at);
        match size {
            1 => u32::from(self.0.u8_at(record)),
            2 => u32::from(self.0.u16_at(record)),
            _ => self.0.u32_at(record),
        }
    }

    async fn rounds(&mut self, body: &mut ObjectRecord, weapon: u32, magazine: i32) -> u32 {
        let call = GuestCall::new(ROUNDS).eax(magazine as u32).args([weapon, 0]);
        self.0.on(body, "weapon rounds 1008f0", call).await.eax
    }

    async fn set_state(&mut self, body: &mut ObjectRecord, weapon: u32, state: u32) -> u32 {
        let call = GuestCall::new(SET_STATE).args([weapon, state, 0]);
        self.0.on(body, "weapon set state 1058b0", call).await.ecx
    }

    async fn notify(&mut self, body: &mut ObjectRecord, code: u32, ecx: u32, weapon: u32, magazine: u32) -> u32 {
        let call = GuestCall::new(NOTIFY).eax(code).ecx(ecx).args([weapon, magazine]);
        self.0.on(body, "weapon notify 105a80", call).await.eax
    }

    async fn start_effect(&mut self, body: &mut ObjectRecord, effect: u32, weapon: u32) -> u32 {
        let call = GuestCall::new(START_EFFECT).eax(effect).ecx(weapon).args([NONE, 0, 0]);
        self.0.on(body, "weapon start effect 1039a0", call).await.eax
    }

    async fn rounds_changed(&mut self, body: &mut ObjectRecord, weapon: u32, magazine: i32, delta: i32) {
        let call = GuestCall::new(ROUNDS_CHANGED).eax(magazine as u32).args([weapon, delta as u32]);
        self.0.on(body, "weapon rounds changed 100b80", call).await;
    }

    async fn replicate(&mut self, body: &mut ObjectRecord, weapon: u32) -> u32 {
        self.0.on(body, "weapon replicate a7cd0", GuestCall::new(REPLICATE).eax(weapon)).await.eax
    }
}

/// `100390` and `1003e0 (weapon: eax, barrel: ecx) -> al`.
async fn mark(cx: Cx, bit: u8) -> EntryResult {
    let e = cx.entry();
    let (mut host, mut body) = WriterCalls::open(&cx, e.eax);
    let barrels = host.0.u32_at(host.definition_at(&body) + 0x2d0) as i32;
    let eax = writers::mark_barrel(&mut body, host.0.body_addr, e.eax, barrels, e.ecx as i32, bit);
    host.0.flush(&body);
    Ok(Ret::new(eax, 0))
}

async fn barrel_mark_4(cx: Cx) -> EntryResult {
    mark(cx, 0x04).await
}

async fn barrel_mark_20(cx: Cx) -> EntryResult {
    mark(cx, 0x20).await
}

/// `102a80 (weapon: stack 0, magazine: stack 1) -> al`; `ret 8`.
async fn magazine_start(cx: Cx) -> EntryResult {
    let (weapon, magazine) = (cx.arg(0)?, cx.arg(1)?);
    let (mut host, mut body) = WriterCalls::open(&cx, weapon);
    let eax = writers::magazine_start(&mut host, &mut body, weapon, magazine).await;
    host.0.flush(&body);
    Ok(Ret::new(eax, 8))
}

/// `102b90 (weapon: stack 0, magazine: edi)`; `ret 4`.
async fn magazine_fill(cx: Cx) -> EntryResult {
    let weapon = cx.arg(0)?;
    let edi = cx.entry().edi;
    let (mut host, mut body) = WriterCalls::open(&cx, weapon);
    let eax = writers::magazine_fill(&mut host, &mut body, weapon, edi).await;
    host.0.flush(&body);
    Ok(Ret::new(eax, 4))
}

/// `102cc0 (magazine: stack 0, weapon: edi)`; `ret 4`.
async fn magazine_begin(cx: Cx) -> EntryResult {
    let magazine = cx.arg(0)?;
    let weapon = cx.entry().edi;
    let (mut host, mut body) = WriterCalls::open(&cx, weapon);
    let eax = writers::magazine_begin(&mut host, &mut body, weapon, magazine).await;
    host.0.flush(&body);
    Ok(Ret::new(eax, 4))
}

macro_rules! boxed {
    ($f:path) => {
        |cx: Cx| -> EntryFuture { Box::pin($f(cx)) }
    };
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::WEAPON_BARREL_MARK_4, LABEL, boxed!(barrel_mark_4)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_BARREL_MARK_20, LABEL, boxed!(barrel_mark_20)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_MAGAZINE_START, LABEL, boxed!(magazine_start)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_MAGAZINE_FILL, LABEL, boxed!(magazine_fill)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_MAGAZINE_BEGIN, LABEL, boxed!(magazine_begin)).replaces_guest();
}

#[cfg(test)]
mod tests;
