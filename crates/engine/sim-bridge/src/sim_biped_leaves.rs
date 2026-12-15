//! The biped update's four leaves as typed entries (docs/engine/
//! sim-world-design.md, slice K3): the carrier `baf40`, the seconds-to-ticks
//! conversion `1469f0`, the animation kind `dd300` and the landing test
//! `e4050`, over `sim_objects::biped_leaves`. They call no guest code: each
//! reads the guest memory the register-level body read and answers `eax`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `baf40` | `eax` object | `eax` the carrier or none |
//! | `1469f0` | stack: seconds (`f32`), `ret 4` | `eax` ticks |
//! | `dd300` | `ecx` name | `al` the kind |
//! | `e4050` | `eax` object | `eax` 1 or 0 |
//!
//! The objects are read from the arena (`[[0x4de2ec] + 0x44]` and the
//! header's body pointer), which the walk's callouts keep current.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped_leaves::{self, Airborne, KindIds};

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "biped leaves: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 4] = [
    &points::OBJECT_CARRIER,
    &points::GAME_SECONDS_TO_TICKS,
    &points::BIPED_ANIMATION_KIND,
    &points::BIPED_AIRBORNE_TEST,
];

/// The seconds the landing test's tick count is of (`[0x45df20]`).
const LANDING_SECONDS: u32 = 0x0045_df20;
/// The operands `dd300` compares with, as in [`KindIds`].
const KIND: [u32; 9] = biped_leaves::KIND_ADDRESSES;

fn read<T>(cx: &Cx, what: &str, f: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> Result<T, guest_layout::Fault>) -> T {
    cx.read(f).unwrap_or_else(|e| panic!("biped leaves: {what}: {e:?}"))
}

/// The body of `object` (`[[objects] + 0x44] + (object & ffff) * 12 + 8`).
fn body(m: &dyn guest_layout::memory::GuestMemory, object: u32) -> Result<u32, guest_layout::Fault> {
    let array = m.u32(points::OBJECTS.base)?;
    let data = m.u32(array.wrapping_add(0x44))?;
    m.u32(data.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8))
}

fn ticks_per_second(m: &dyn guest_layout::memory::GuestMemory) -> Result<i16, guest_layout::Fault> {
    let time = m.u32(points::GAME_TIME.base)?;
    Ok(m.u16(time.wrapping_add(2))? as i16)
}

/// `baf40 (object: eax) -> eax`.
pub async fn carrier(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let answer = biped_leaves::carrier(object, |o| {
        read(&cx, "carrier", |m| {
            let b = body(m, o)?;
            Ok((m.u32(b.wrapping_add(4))?, m.u32(b.wrapping_add(0x14))?))
        })
    });
    Ok(Ret::new(answer, 0))
}

/// `1469f0 (seconds: stack 0) -> eax`; `ret 4`.
pub async fn seconds_to_ticks(cx: Cx) -> EntryResult {
    let seconds = f32::from_bits(cx.arg(0)?);
    let rate = read(&cx, "seconds to ticks", ticks_per_second);
    Ok(Ret::new(biped_leaves::seconds_to_ticks(rate, seconds) as u32, 4))
}

/// `dd300 (name: ecx) -> al`.
pub async fn animation_kind(cx: Cx) -> EntryResult {
    let name = cx.entry().ecx;
    let w = |i: usize| read(&cx, "animation kind", |m| m.u32(KIND[i])) as i32;
    let k = KindIds {
        a: w(0),
        b: w(1),
        c: w(2),
        d: w(3),
        e: w(4),
        f: w(5),
        g: w(6),
        step: read(&cx, "animation kind", |m| m.u8(KIND[7])) as i8,
        i: w(8),
    };
    Ok(Ret::new(u32::from(biped_leaves::animation_kind(name as i32, &k)), 0))
}

/// `e4050 (object: eax) -> eax`.
pub async fn airborne(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let b = read(&cx, "landing test", |m| {
        let b = body(m, object)?;
        Ok(Airborne {
            physics_flags: m.u8(b.wrapping_add(0xc1))?,
            flags_348: m.u8(b.wrapping_add(0x348))?,
            counter: m.u8(b.wrapping_add(0x399))? as i8,
            state: m.u8(b.wrapping_add(0x3dc))?,
            parent: m.u32(b.wrapping_add(0x14))?,
        })
    });
    let ticks = || {
        let rate = read(&cx, "landing test", ticks_per_second);
        let seconds = f32::from_bits(read(&cx, "landing test", |m| m.u32(LANDING_SECONDS)));
        biped_leaves::seconds_to_ticks(rate, seconds)
    };
    Ok(Ret::new(u32::from(biped_leaves::airborne(&b, ticks)), 0))
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::OBJECT_CARRIER, LABEL, |cx| -> EntryFuture { Box::pin(carrier(cx)) }).replaces_guest();
    b.raw().implement_async(&points::GAME_SECONDS_TO_TICKS, LABEL, |cx| -> EntryFuture { Box::pin(seconds_to_ticks(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_ANIMATION_KIND, LABEL, |cx| -> EntryFuture { Box::pin(animation_kind(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_AIRBORNE_TEST, LABEL, |cx| -> EntryFuture { Box::pin(airborne(cx)) }).replaces_guest();
}



