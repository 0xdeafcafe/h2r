//! The unit callouts the unit update and the damage report made, as typed
//! entries marked `replaces_guest` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Unit callouts"):
//!
//! | Entry | In | Out | Kernel |
//! |---|---|---|---|
//! | `d0080` | `eax` unit, `esi` its `desired_facing` | | `unit_update::seat_facing`, over [`UnitCalls`] |
//! | `110ab0` (with `c70b0`) | stack: unit; `ret 4` | `al` | `unit_update::weapon_hold`, over [`UnitCalls`] |
//! | `cc010` (with `10f630` inline) | stack: object, vector; `ret 8` | `al` | `unit_update::contact`, over [`Rt`] |
//! | `ca0b0` | stack: object, report; `ret 8` | | `unit_update::damage_response`, over [`Rt`] |
//!
//! `cc010` and `ca0b0` read and write guest memory directly and keep their
//! callees as guest calls, made below retail's frame, so the frame's bytes
//! lie where retail left them. The unit update runs `d0080` and `110ab0`
//! as Rust (the `UnitHost` defaults); the damage report and the damage
//! instance (`sim_damage_appliers`) still reach `ca0b0` and `cc010` as
//! guest calls, which these entries answer.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::unit_update::{contact, damage_response, seat_facing, weapon_hold};
use sim_objects::{ObjectCore, UnitPart};

use super::UnitCalls;
use crate::callouts::call;

/// The label of the entries.
pub const LABEL: &str = "unit callouts: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 4] = [
    &points::UNIT_SEAT_FACING,
    &points::UNIT_WEAPON_HOLD,
    &points::UNIT_CONTACT_TEST,
    &points::UNIT_DAMAGE_RESPONSE,
];

/// `c70b0`, the overlay test only `110ab0` calls: inline in its kernel.
pub const REPLACED_LEAVES: [(u32, &str); 1] = [(0x000c_70b0, "unit_overlay_holds")];

/// `1e3370`: the actor's facing, the one guest call of `d0080`.
pub(super) const ACTOR_FACING: u32 = 0x001e_3370;

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &[
    ACTOR_FACING,
    contact::LOOKUP,
    damage_response::callee::POSITION,
    damage_response::callee::NOTICE_BUILD,
    damage_response::callee::LOCATION,
    damage_response::callee::AREA,
    damage_response::callee::EFFECT,
    damage_response::callee::PLAYER_HIT,
    damage_response::callee::HOLDER_NOTICE,
    damage_response::callee::C98A0,
    damage_response::callee::OWNER_HIT,
    damage_response::callee::CA700,
    damage_response::callee::HIT_SOUND,
    damage_response::callee::TRIGGER_NOTICE,
    damage_response::callee::AI_NOTICE,
    damage_response::callee::INJURY,
    damage_response::callee::AI_DAMAGE,
    damage_response::callee::CAA60,
];

/// The objects array's data pointer (`+44`) and a tag entry's definition.
const DATA: u32 = 0x44;

/// Guest memory over the entry's context, with the guest calls made below
/// the lowest frame entered.
pub(crate) struct Rt {
    cx: Cx,
    low: u32,
}

impl Rt {
    pub(crate) fn new(cx: &Cx, low: u32) -> Self {
        Rt { cx: cx.clone(), low }
    }

    fn word(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("unit callouts: read {at:#x}: {e:?}"))
    }
}

impl GuestMem for Rt {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("unit callouts: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("unit callouts: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.word(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("unit callouts: write {at:#x}: {e:?}"));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("unit callouts: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("unit callouts: write {at:#x}: {e:?}"));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.word(self.word(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.word(self.word(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, _h: Datum) -> u32 {
        panic!("unit callouts: no kernel here asks d5b60")
    }
    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
    fn place(&mut self, esp: u32) {
        self.low = esp;
    }
}

impl Callout for Rt {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }

    fn damage_cheats(&self) -> sim_objects::callout::DamageCheats {
        crate::sim_damage_appliers::callees::live_damage_cheats()
    }
}

/// `d0080 (unit: eax, facing: esi)`; `ret`. Every caller passes the unit's
/// own `desired_facing`; another `esi` is a gap, and the kernel writes the
/// unit's.
pub async fn seat_facing_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let unit = Datum(e.eax);
    let mut host = UnitCalls::new(cx, unit);
    let own = host.body(unit).wrapping_add(ObjectCore::SIZE as u32 + UnitPart::DESIRED_FACING.offset);
    if e.esi != own {
        logging::gap!((), "unit seat facing d0080: esi {:#x} is not the unit's desired facing {own:#x}", e.esi);
    }
    seat_facing::seat_facing(&mut host, unit).await;
    host.finish();
    Ok(Ret::new(e.eax, 0))
}

/// `110ab0 (unit: stack 0) -> al`; `ret 4`.
pub async fn weapon_hold_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.arg(0)?);
    let host = UnitCalls::new(cx, unit);
    let held = weapon_hold::weapon_hold(&host, unit);
    host.finish();
    Ok(Ret::new(u32::from(held), 4))
}

/// `cc010 (object: stack 0, vector: stack 1) -> al`; `ret 8`.
pub async fn contact_test_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, vector) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(contact::FRAME_BYTES));
    let meets = contact::contact_test(&mut rt, Some(e.esp), Datum(object), vector).await;
    Ok(Ret::new(u32::from(meets), 8))
}

/// `ca0b0 (object: stack 0, report: stack 1)`; `ret 8`. `eax` is whatever
/// the last callee left, which no caller reads.
pub async fn damage_response_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, report) = (cx.arg(0)?, cx.arg(1)?);
    let s = e.esp.wrapping_sub(damage_response::FRAME_BYTES);
    let mut rt = Rt::new(&cx, s);
    damage_response::damage_response(&mut rt, s, Datum(object), report).await;
    Ok(Ret::new(e.eax, 8))
}

/// The four run no guest body: [`REPLACED`]'s and `c70b0`'s guest code is
/// left out of the lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::UNIT_SEAT_FACING, LABEL, |cx| -> EntryFuture { Box::pin(seat_facing_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_WEAPON_HOLD, LABEL, |cx| -> EntryFuture { Box::pin(weapon_hold_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_CONTACT_TEST, LABEL, |cx| -> EntryFuture { Box::pin(contact_test_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_DAMAGE_RESPONSE, LABEL, |cx| -> EntryFuture { Box::pin(damage_response_entry(cx)) })
        .replaces_guest();
    for (addr, name) in REPLACED_LEAVES {
        b.replaces_guest_at(addr, name);
    }
}
