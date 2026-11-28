//! The effect cull `179730` and delete `1774f0` as typed Rust over typed
//! guest callouts (docs/engine/effects-parts.md, "The per-effect bodies";
//! docs/engine/object-update.md, "Typed guest callouts"), replacing the
//! register-level bodies of `engine::effect_update`.
//!
//! The kernels are `sim_effects::bodies::{culled, delete}`, `async` over
//! [`CullHost`]/[`DeleteHost`]. [`CullCalls`] and [`DeleteCalls`] are the
//! live hosts: they read the effect through the entry's [`Cx`] and make
//! each callout one awaited guest call ([`crate::callouts`]), with the
//! registers retail holds at the call (the callee-saved ones included, so
//! a callee that reads its caller's `ebx`, `esi` or `edi` sees retail's).
//!
//! | Callee | Registers in | Out |
//! |---|---|---|
//! | `3eb20` | `edx` cluster word sign-extended; `ebx` handle, `esi` datum, `edi` definition | `al` |
//! | `11c080`, `11c050` | `eax` datum `+1c`; `ebx`, `esi`, `edi` as above | `al` |
//! | `177610` | `eax` handle; `ebx`, `esi`, `edi` as above | `al` |
//! | `177590` | `esi` handle, `edx` salt sign-extended, `ecx` handle `>> 16`, `eax` salt; `ebx` header, `edi` datum | |
//! | `1771a0`, `177460` | stack: datum; `esi`, `ebx`, `edi` as above | |
//! | `1773a0` | `eax` handle; `esi`, `ebx`, `edi` as above | |
//! | `16ba40` (tail) | `eax` handle, `edx` header; the caller's `ebx`, `esi`, `edi` | `eax` |
//!
//! Each call but the tail is made below the body's saved registers
//! (`reserve`), as in retail's frame.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_effects::bodies::{self, CullHost, DeleteHost};

use crate::callouts::call;

/// The label of the entries.
pub const LABEL: &str = "effect bodies: typed";

/// The effects array header's pointer.
const ARRAY: u32 = 0x004e_a93c;
const TAGS: u32 = 0x004e_3b44;
const SPLIT: u32 = 0x0051_0c50;
const ATTACHMENTS: u32 = 0x004e_d28c;
const DATUM: u32 = 0x190;

const CLUSTER: u32 = 0x0003_eb20;
const SEEN_B: u32 = 0x0011_c080;
const SEEN_A: u32 = 0x0011_c050;
const RETIRE: u32 = 0x0017_7610;
const SALT_CHECK: u32 = 0x0017_7590;
const RELEASE: u32 = 0x0017_71a0;
const UNLINK: u32 = 0x0017_73a0;
const CLEAR: u32 = 0x0017_7460;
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

    /// A call with `ebx`, `esi` and `edi` as the body holds them.
    fn with_frame(&self, c: GuestCall) -> GuestCall {
        c.ebx(self.handle).esi(self.datum).edi(self.definition).reserve(8)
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

    async fn cluster_test(&mut self, cluster: u16) -> bool {
        let edx = cluster as i16 as i32 as u32;
        let c = self.with_frame(GuestCall::new(CLUSTER).edx(edx));
        call(&self.cx, "cluster test 3eb20", c).await.eax as u8 != 0
    }

    async fn seen_test(&mut self, second: bool) -> bool {
        let (target, what) = if second { (SEEN_B, "seen test 11c080") } else { (SEEN_A, "seen test 11c050") };
        let c = self.with_frame(GuestCall::new(target).eax(self.datum + 0x1c));
        call(&self.cx, what, c).await.eax as u8 != 0
    }

    async fn retire(&mut self) -> bool {
        let c = self.with_frame(GuestCall::new(RETIRE).eax(self.handle));
        call(&self.cx, "effect retire 177610", c).await.eax as u8 != 0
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
            .edx(salt as i16 as i32 as u32);
        call(&self.cx, "effect salt check 177590", c).await;
    }

    async fn release(&mut self, index: u32) {
        let c = self.with_frame(GuestCall::new(RELEASE).args([self.datum(index)]));
        call(&self.cx, "effect release 1771a0", c).await;
    }

    async fn unlink(&mut self, handle: u32) {
        let c = self.with_frame(GuestCall::new(UNLINK).eax(handle));
        call(&self.cx, "effect unlink 1773a0", c).await;
    }

    async fn clear(&mut self, index: u32) {
        let c = self.with_frame(GuestCall::new(CLEAR).args([self.datum(index)]));
        call(&self.cx, "effect clear 177460", c).await;
    }

    async fn free(&mut self, handle: u32) -> u32 {
        let e = self.cx.entry();
        let c = GuestCall::new(FREE).eax(handle).edx(self.header).ebx(e.ebx).esi(e.esi).edi(e.edi);
        call(&self.cx, "datum delete 16ba40", c).await.eax
    }
}

/// `1774f0 (effect: eax)`.
pub async fn delete_entry(cx: Cx) -> EntryResult {
    let handle = cx.entry().eax;
    if handle == bodies::NONE {
        return Ok(Ret::new(handle, 0));
    }
    let header = cx.read(|m| m.u32(ARRAY))?;
    let mut host = DeleteCalls { cx: cx.clone(), handle, header };
    let eax = bodies::delete(&mut host, handle).await;
    Ok(Ret::new(eax, 0))
}

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 2] = [&points::EFFECT_CULLED, &points::EFFECT_DELETE];

pub(crate) fn install(b: &mut Builder) {
    // The alive body `1794e0` calls the delete: through its point, so
    // the call reaches the typed entry instead of fusing into the
    // register-level body.
    engine::effect_update::TABLE.guard(points::EFFECT_DELETE.base);
    b.raw().implement_async(&points::EFFECT_CULLED, LABEL, |cx| -> EntryFuture { Box::pin(culled_entry(cx)) });
    b.raw().implement_async(&points::EFFECT_DELETE, LABEL, |cx| -> EntryFuture { Box::pin(delete_entry(cx)) });
}

#[cfg(test)]
mod tests;
