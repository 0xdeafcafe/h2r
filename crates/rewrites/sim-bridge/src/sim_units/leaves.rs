//! The unit leaves other trees call, as typed entries over [`UnitCalls`]
//! (docs/engine/lifted-to-rust-map.md, slice K): the import fraction `d1210`,
//! the idle test `c85c0`, the
//! direction clamp `cba50` and the seat iterator `d0620`, `d0690`. Each runs
//! the kernel the update runs (`sim_objects::unit_update::{idle, clamp,
//! SeatWalk}`) and answers what retail's register-level body answered: `al`
//! (the other registers are dead to every caller,
//! `scripts/sim-liveness.py`). The iterator is the six-word record in guest
//! memory the damage walk keeps on its frame: `d0620` writes its top, its
//! current parent and its first child, `d0690` the child, the current parent
//! and, when it finds a unit, its parent, handle and seat (a word, as retail
//! stores it).
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d1210` | `eax` unit | `xmm0` the import fraction |
//! | `c85c0` | `eax` unit | `al` idle |
//! | `cba50` | `eax` unit, stack: `&direction`, look byte; `ret 8` | `al` clamped; the direction rewritten only when it did |
//! | `d0620` | `eax` unit, `ebx` iterator | |
//! | `d0690` | `edx` iterator | `al` found |
//!
//! The biped's look (`sim_bridge::sim_biped`) and the damage walk
//! (`sim_bridge::sim_damage_appliers`) reach them as guest calls.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::{Datum, MemFault, points};
use hooks::Builder;
use sim_objects::unit_update::{self, SeatWalk, UnitHost};
use sim_objects::ObjectCore;

use super::UnitCalls;

/// The label of the entries.
pub const LABEL: &str = "unit leaves: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 6] = [
    &points::UNIT_AFTER_ROOT,
    &points::UNIT_IMPORT_FRACTION,
    &points::UNIT_IDLE_TEST,
    &points::UNIT_CLAMP_DIRECTION,
    &points::UNIT_SEATS_BEGIN,
    &points::UNIT_SEATS_NEXT,
];

/// The iterator's words.
mod walk {
    pub const ROOT: u32 = 0;
    pub const CUR: u32 = 4;
    pub const CHILD: u32 = 8;
    pub const PARENT: u32 = 0xc;
    pub const FOUND: u32 = 0x10;
    pub const SEAT: u32 = 0x14;
}

fn read_u32(cx: &Cx, at: u32) -> u32 {
    cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("unit leaves: read {at:#x}: {e:?}"))
}

fn write_u32(cx: &Cx, at: u32, v: u32) {
    cx.write(|m| m.set_u32(at, v)).unwrap_or_else(|e| panic!("unit leaves: write {at:#x}: {e:?}"));
}

/// `d1210 (unit: eax) -> xmm0`; `ret`: the unit's import fraction
/// (`ObjectRecord::unit_import_fraction`), read from the arena's object and
/// the definition's ramp floats.
pub async fn import_fraction_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.entry().eax);
    let host = UnitCalls::new(cx, unit);
    let fraction = import_fraction(&host, unit);
    host.finish();
    Ok(Ret::new(unit.raw(), 0).with_xmm0(fraction))
}

/// The fraction of `unit` over `host`'s table.
pub(super) fn import_fraction(host: &UnitCalls, unit: Datum) -> f32 {
    let r = host
        .table
        .at_slot_of(unit.raw())
        .unwrap_or_else(|| panic!("unit leaves: d1210 names {unit:?}, which no object holds"))
        .1;
    r.unit_import_fraction(|| host.unit_ramp(r.field(ObjectCore::DEFINITION)))
}

/// `c85c0 (unit: eax) -> al`; `ret`.
pub async fn idle_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.entry().eax);
    let mut host = UnitCalls::new(cx, unit);
    let idle = unit_update::idle(&mut host, unit).await;
    host.finish();
    Ok(Ret::new(u32::from(idle), 0))
}

/// `cba50 (unit: eax, direction: stack 0, look: stack 1) -> al`; `ret 8`.
pub async fn clamp_entry(cx: Cx) -> EntryResult {
    let unit = Datum(cx.entry().eax);
    let (at, look) = (cx.arg(0)?, cx.arg(1)? as u8 != 0);
    let mut host = UnitCalls::new(cx, unit);
    let clamped = clamp(&mut host, unit, at, look).await;
    host.finish();
    Ok(Ret::new(u32::from(clamped), 8))
}

/// The clamp over the direction at `at`, rewritten only when it clamped.
pub(super) async fn clamp(host: &mut UnitCalls, unit: Datum, at: u32, look: bool) -> bool {
    let direction =
        host.cx.read(|m| m.vec3(at)).unwrap_or_else(|e| panic!("unit leaves: the direction at {at:#x}: {e:?}"));
    let (clamped, out) = unit_update::clamp(&mut *host, unit, direction, look).await;
    if clamped {
        host.cx
            .write(|m| {
                for (k, v) in out.into_iter().enumerate() {
                    m.set_f32(at.wrapping_add(4 * k as u32), v)?;
                }
                Ok::<(), MemFault>(())
            })
            .unwrap_or_else(|e| panic!("unit leaves: the clamped direction at {at:#x}: {e:?}"));
    }
    clamped
}

/// `d0620 (unit: eax, iterator: ebx)`; `ret`.
pub async fn seats_begin_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let host = UnitCalls::new(cx, Datum(e.eax));
    seats_begin(&host, Datum(e.eax), e.ebx);
    host.finish();
    Ok(Ret::new(e.eax, 0))
}

/// The walk's start: the top, the current parent and the first child.
pub(super) fn seats_begin(host: &UnitCalls, unit: Datum, it: u32) {
    let w = SeatWalk::begin(&host.table, unit.raw());
    write_u32(&host.cx, it.wrapping_add(walk::ROOT), w.root);
    write_u32(&host.cx, it.wrapping_add(walk::CUR), w.cur);
    write_u32(&host.cx, it.wrapping_add(walk::CHILD), w.child);
}

/// `d0690 (iterator: edx) -> al`; `ret`.
pub async fn seats_next_entry(cx: Cx) -> EntryResult {
    let it = cx.entry().edx;
    let root = read_u32(&cx, it.wrapping_add(walk::ROOT));
    let host = UnitCalls::new(cx, Datum(root));
    let found = seats_next(&host, it);
    host.finish();
    Ok(Ret::new(u32::from(found), 0))
}

/// One step of the walk over the iterator at `it`.
pub(super) fn seats_next(host: &UnitCalls, it: u32) -> bool {
    let at = |o: u32| it.wrapping_add(o);
    let seat = host.cx.read(|m| m.u16(at(walk::SEAT))).unwrap_or_else(|e| panic!("unit leaves: the seat word: {e:?}"));
    let mut w = SeatWalk {
        root: read_u32(&host.cx, at(walk::ROOT)),
        cur: read_u32(&host.cx, at(walk::CUR)),
        child: read_u32(&host.cx, at(walk::CHILD)),
        parent: read_u32(&host.cx, at(walk::PARENT)),
        found: read_u32(&host.cx, at(walk::FOUND)),
        seat: seat as i16,
    };
    let found = w.next(&host.table);
    write_u32(&host.cx, at(walk::CHILD), w.child);
    write_u32(&host.cx, at(walk::CUR), w.cur);
    if found {
        write_u32(&host.cx, at(walk::FOUND), w.found);
        host.cx
            .write(|m| m.set_u16(at(walk::SEAT), w.seat as u16))
            .unwrap_or_else(|e| panic!("unit leaves: the seat word: {e:?}"));
        write_u32(&host.cx, at(walk::PARENT), w.parent);
    }
    found
}

/// The four run no guest body: [`REPLACED`]'s guest code is left out of the
/// lift.
pub(crate) fn install(b: &mut Builder) {
    super::after_root::install(b);
    b.raw()
        .implement_async(&points::UNIT_IMPORT_FRACTION, LABEL, |cx| -> EntryFuture { Box::pin(import_fraction_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::UNIT_IDLE_TEST, LABEL, |cx| -> EntryFuture { Box::pin(idle_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_CLAMP_DIRECTION, LABEL, |cx| -> EntryFuture { Box::pin(clamp_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_SEATS_BEGIN, LABEL, |cx| -> EntryFuture { Box::pin(seats_begin_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_SEATS_NEXT, LABEL, |cx| -> EntryFuture { Box::pin(seats_next_entry(cx)) }).replaces_guest();
}
