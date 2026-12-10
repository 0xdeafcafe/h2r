//! The effect cull `179730`, end `177610`, restart `177260` and delete `1774f0` as typed Rust
//! over typed guest callouts (docs/engine/sim-effects/effects-parts.md, "The per-effect bodies";
//! docs/engine/sim-objects/object-update.md, "Typed guest callouts"), for the lifted
//! callers that remain. The effect walk itself runs the same kernels as
//! steps of row 15 (`engine::effects_seam`).
//!
//! The kernels are `sim_effects::bodies::{culled, retire, delete}`, `async`
//! over [`CullHost`]/[`RetireHost`]/[`DeleteHost`]. [`CullCalls`] and [`DeleteCalls`] are the
//! live hosts: they read the effect through the entry's [`Cx`] and make
//! each callout one awaited guest call ([`crate::callouts`]), with the
//! registers retail holds at the call (the callee-saved ones included, so
//! a callee that reads its caller's `ebx`, `esi` or `edi` sees retail's).
//!
//! | Callee | Registers in | Out |
//! |---|---|---|
//! | `177590` | `esi` handle, `edx` salt sign-extended, `ecx` handle `>> 16`, `eax` salt; `ebx` header, `edi` datum | |
//! | `16ba40` (tail) | `eax` handle, `edx` header; the caller's `ebx`, `esi`, `edi` | `eax` |
//!
//! Each call but the tail is made below the body's saved registers
//! (`reserve`), as in retail's frame.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_effects::bodies::{self, CullHost, DeleteHost, RestartHost, RetireHost};
use sim_effects::event;

use crate::callouts::call;

/// The label of the entries.
pub const LABEL: &str = "effect bodies: typed";

/// The effects array header's pointer.
const ARRAY: u32 = 0x004e_a93c;
const TAGS: u32 = 0x004e_3b44;
const SPLIT: u32 = 0x0051_0c50;
const ATTACHMENTS: u32 = 0x004e_d28c;
const DATUM: u32 = 0x190;

const SALT_CHECK: u32 = 0x0017_7590;
const FREE: u32 = 0x0016_ba40;

fn read(cx: &Cx, what: &str, f: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> Result<u32, MemFault>) -> u32 {
    cx.read(f).unwrap_or_else(|e| panic!("effect bodies: {what}: {e:?}"))
}

/// The live cull host.
pub struct CullCalls {
    pub cx: Cx,
    pub handle: u32,
    pub datum: u32,
    pub definition: u32,
}

impl CullCalls {
    fn u16_at(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("effect cull: read {at:#x}: {e:?}"))
    }
}

impl CullHost for CullCalls {
    fn flags(&self) -> u16 {
        self.u16_at(self.datum + 2)
    }

    fn set_flags_low(&mut self, v: u8) {
        let at = self.datum + 2;
        self.cx.write(|m| m.set_u8(at, v)).unwrap_or_else(|e| panic!("effect cull: flags: {e:?}"));
    }

    fn cluster(&self) -> u16 {
        self.u16_at(self.datum + 0x20)
    }

    fn object(&self) -> u32 {
        let at = self.datum + 0x48;
        read(&self.cx, "object", |m| m.u32(at))
    }

    fn definition(&self) -> u32 {
        let at = self.definition;
        read(&self.cx, "definition", |m| m.u32(at))
    }

    fn split_hidden(&self) -> bool {
        let split = read(&self.cx, "split screen", |m| m.u32(SPLIT));
        split != 0 && self.cx.read(|m| m.u8(split + 5)).unwrap_or_else(|e| panic!("effect cull: split: {e:?}")) != 0
    }

    /// `3eb20`, in Rust (`sim_effects::visibility`), as row 15 answers it.
    async fn cluster_test(&mut self, cluster: u16) -> bool {
        self.cx
            .read(|m| sim_effects::visibility::cluster_visible(m, cluster))
            .unwrap_or_else(|e| panic!("effect cull: cluster test: {e:?}"))
    }

    /// `11c050` or `11c080`, in Rust, over the effect's cluster word.
    async fn seen_test(&mut self, second: bool) -> bool {
        let cluster = self.cluster();
        self.cx
            .read(|m| sim_effects::visibility::cluster_seen(m, cluster, second))
            .unwrap_or_else(|e| panic!("effect cull: seen test: {e:?}"))
    }

    /// `177610`, in Rust ([`bodies::retire`]), as row 15 answers it.
    async fn retire(&mut self) -> bool {
        let header = read(&self.cx, "header", |m| m.u32(ARRAY));
        let mut host = DeleteCalls { cx: self.cx.clone(), handle: self.handle, header };
        bodies::retire(&mut host, self.handle).await
    }
}

/// `179730 (effect: ebx) -> al`.
pub async fn culled_entry(cx: Cx) -> EntryResult {
    let handle = cx.entry().ebx;
    let (datum, definition) = cx.read(|m| -> Result<(u32, u32), MemFault> {
        let datum = m.u32(m.u32(ARRAY)?.wrapping_add(0x44))?.wrapping_add((handle & 0xffff) * DATUM);
        let tag = m.u32(datum.wrapping_add(4))? & 0xffff;
        Ok((datum, m.u32(m.u32(TAGS)?.wrapping_add(tag << 4).wrapping_add(8))?))
    })?;
    let mut host = CullCalls { cx: cx.clone(), handle, datum, definition };
    let skip = bodies::culled(&mut host).await;
    Ok(Ret::new(u32::from(skip), 0))
}

/// The live delete host.
pub struct DeleteCalls {
    pub cx: Cx,
    pub handle: u32,
    pub header: u32,
}

impl DeleteCalls {
    fn datum(&self, index: u32) -> u32 {
        let header = self.header;
        read(&self.cx, "datum", |m| {
            Ok(m.u32(header.wrapping_add(0x44))?.wrapping_add(m.u32(header.wrapping_add(0x24))?.wrapping_mul(index)))
        })
    }

    /// A call with `esi`, `ebx` and `edi` as the body holds them.
    fn with_frame(&self, c: GuestCall) -> GuestCall {
        let datum = self.datum(self.handle & 0xffff);
        c.esi(self.handle).ebx(self.header).edi(datum).reserve(12)
    }
}

impl DeleteHost for DeleteCalls {
    fn count(&self) -> i32 {
        let at = self.header.wrapping_add(0x38);
        read(&self.cx, "count", |m| m.u32(at)) as i32
    }

    fn salt(&self, index: u32) -> u16 {
        let at = self.datum(index);
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("effect delete: salt: {e:?}"))
    }

    fn attachment(&self, index: u32) -> u32 {
        let at = self.datum(index).wrapping_add(8);
        read(&self.cx, "attachment", |m| m.u32(at))
    }

    fn detach(&mut self, index: u32, attachment: u32) {
        let datum = self.datum(index);
        self.cx
            .write(|m| -> Result<(), MemFault> {
                let records = m.u32(m.u32(ATTACHMENTS)?.wrapping_add(0x44))?;
                let at = records.wrapping_add((attachment & 0xffff) * 24).wrapping_add(4);
                let b = m.u8(at)?;
                m.set_u8(at, b | 2)?;
                m.set_u32(datum.wrapping_add(8), bodies::NONE)
            })
            .unwrap_or_else(|e| panic!("effect delete: detach: {e:?}"));
    }

    async fn salt_check(&mut self, handle: u32, salt: u16) {
        let c = self
            .with_frame(GuestCall::new(SALT_CHECK))
            .eax(u32::from(salt))
            .ecx(((handle as i32) >> 16) as u32)
            .edx(salt as i16 as i32 as u32)
            .esi(handle);
        call(&self.cx, "effect salt check 177590", c).await;
    }

    async fn release(&mut self, index: u32) {
        // `1771a0`, in Rust (`sim_effects::lifecycle::release`): the effect's
        // tag and object are the guest datum's.
        let datum = self.datum(index);
        self.cx
            .write(|m| -> Result<(), MemFault> {
                let tag = m.u32(datum.wrapping_add(4))?;
                let object = m.u32(datum.wrapping_add(0x48))?;
                sim_effects::lifecycle::release(m, tag, object)
            })
            .unwrap_or_else(|e| panic!("effect delete: release: {e:?}"));
    }

    fn location_count(&self, index: u32) -> i32 {
        let datum = self.datum(index);
        read(&self.cx, "location count", |m| {
            let tag = m.u32(datum.wrapping_add(4))? & 0xffff;
            let definition = m.u32(m.u32(TAGS)?.wrapping_add(tag << 4).wrapping_add(8))?;
            m.u32(definition.wrapping_add(0xc))
        }) as i32
    }

    fn location(&self, index: u32, slot: i32) -> u32 {
        let at = self.datum(index).wrapping_add(0x7c).wrapping_add((slot as u32).wrapping_mul(4));
        read(&self.cx, "location chain", |m| m.u32(at))
    }

    fn free_locations(&mut self, head: u32) {
        self.cx
            .write(|m| {
                engine::sim_anim::markers::seen::note_chain_freed(&*m, head, engine::sim_anim::markers::seen::UNLINK);
                event::free_locations(m, head)
            })
            .unwrap_or_else(|e| panic!("effect delete: freeing the locations: {e:?}"));
    }

    fn clear_location(&mut self, index: u32, slot: i32) {
        let at = self.datum(index).wrapping_add(0x7c).wrapping_add((slot as u32).wrapping_mul(4));
        self.cx
            .write(|m| m.set_u32(at, bodies::NONE))
            .unwrap_or_else(|e| panic!("effect delete: clearing a location chain: {e:?}"));
    }

    /// `177460`, in Rust (`sim_effects::systems::clear`) over the guest's
    /// datum.
    async fn clear(&mut self, index: u32) {
        self.cx
            .write(|m| sim_effects::systems::clear(&mut sim_effects::systems::InGuest, m, index as u16))
            .unwrap_or_else(|e| panic!("effect delete: clearing the particle systems: {e:?}"));
    }

    async fn free(&mut self, handle: u32) -> u32 {
        let e = self.cx.entry();
        let c = GuestCall::new(FREE).eax(handle).edx(self.header).ebx(e.ebx).esi(e.esi).edi(e.edi);
        call(&self.cx, "datum delete 16ba40", c).await.eax
    }
}

impl RestartHost for DeleteCalls {
    fn looping(&self, index: u32) -> bool {
        let at = self.datum(index).wrapping_add(2);
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("effect restart: flags: {e:?}")) & 2 != 0
    }

    fn mark_restart(&mut self, index: u32, ending: bool) {
        let at = self.datum(index).wrapping_add(2);
        self.cx
            .write(|m| -> Result<(), MemFault> {
                let flags = m.u8(at)?;
                m.set_u8(at, if ending { flags | 0x14 } else { (flags & !0x10) | 4 })
            })
            .unwrap_or_else(|e| panic!("effect restart: flags: {e:?}"));
    }
}

impl RetireHost for DeleteCalls {
    fn lifetime(&self, index: u32) -> u32 {
        let at = self.datum(index).wrapping_add(0xfc);
        read(&self.cx, "event systems", |m| m.u32(at))
    }

    fn systems(&self, index: u32) -> u32 {
        let at = self.datum(index).wrapping_add(0x100);
        read(&self.cx, "systems", |m| m.u32(at))
    }

    fn stop_systems(&mut self, first: u32) {
        self.cx
            .write(|m| event::stop_systems(m, first))
            .unwrap_or_else(|e| panic!("effect retire: stopping the systems: {e:?}"));
    }

    fn mark_stopped(&mut self, index: u32) {
        let at = self.datum(index).wrapping_add(2);
        self.cx
            .write(|m| -> Result<(), MemFault> {
                let flags = m.u8(at)?;
                m.set_u8(at, flags | 0x44)
            })
            .unwrap_or_else(|e| panic!("effect retire: flags: {e:?}"));
    }
}

/// `177610 (effect: eax) -> al`.
pub async fn retire_entry(cx: Cx) -> EntryResult {
    let handle = cx.entry().eax;
    let header = cx.read(|m| m.u32(ARRAY))?;
    let mut host = DeleteCalls { cx: cx.clone(), handle, header };
    let gone = bodies::retire(&mut host, handle).await;
    Ok(Ret::new(u32::from(gone), 0))
}

/// `177260 (effect: edi; stack: ending byte)`; `ret 4`. `eax` is whatever
/// the last callee left, which no caller reads.
pub async fn restart_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let ending = cx.arg(0)? as u8 != 0;
    let header = cx.read(|m| m.u32(ARRAY))?;
    let mut host = DeleteCalls { cx: cx.clone(), handle: e.edi, header };
    bodies::restart(&mut host, e.edi, ending).await;
    Ok(Ret::new(e.eax, 4))
}

/// `1774f0 (effect: eax)`.
pub async fn delete_entry(cx: Cx) -> EntryResult {
    let handle = cx.entry().eax;
    if handle == bodies::NONE {
        return Ok(Ret::new(handle, 0));
    }
    let header = cx.read(|m| m.u32(ARRAY))?;
    let caller = cx.read(|m| m.u32(cx.entry().esp))?;
    engine::effect_seen::record_change(engine::effect_seen::Change::Ended { effect: handle, unlink: false, caller });
    let mut host = DeleteCalls { cx: cx.clone(), handle, header };
    let eax = bodies::delete(&mut host, handle).await;
    Ok(Ret::new(eax, 0))
}

/// `1773a0 (effect: eax)`: [`bodies::unlink`] over the guest's datum.
pub async fn unlink_entry(cx: Cx) -> EntryResult {
    let handle = cx.entry().eax;
    if handle == bodies::NONE {
        return Ok(Ret::new(handle, 0));
    }
    let header = cx.read(|m| m.u32(ARRAY))?;
    let caller = cx.read(|m| m.u32(cx.entry().esp))?;
    engine::effect_seen::record_change(engine::effect_seen::Change::Ended { effect: handle, unlink: true, caller });
    let mut host = DeleteCalls { cx: cx.clone(), handle, header };
    bodies::unlink(&mut host, handle);
    Ok(Ret::new(handle, 0))
}

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 5] =
    [&points::EFFECT_CULLED, &points::EFFECT_RETIRE, &points::EFFECT_DELETE, &points::EFFECT_RESTART, &points::EFFECT_UNLINK];

/// The guest functions the two entries call out to. Declared so the lift
/// keeps them (docs/recompiler/emit/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[SALT_CHECK, FREE];

pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(GUEST_CALLS);
    b.raw().implement_async(&points::EFFECT_CULLED, LABEL, |cx| -> EntryFuture { Box::pin(culled_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::EFFECT_RETIRE, LABEL, |cx| -> EntryFuture { Box::pin(retire_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::EFFECT_DELETE, LABEL, |cx| -> EntryFuture { Box::pin(delete_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::EFFECT_UNLINK, LABEL, |cx| -> EntryFuture { Box::pin(unlink_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::EFFECT_RESTART, LABEL, |cx| -> EntryFuture { Box::pin(restart_entry(cx)) }).replaces_guest();
}

#[cfg(test)]
mod tests;
