//! The early-mover record `109660` as typed Rust over typed guest callouts
//! (docs/engine/sim-objects/object-update.md, "Typed guest callouts"), replacing the
//! register-level body that was `engine::sim_objects::mover_record`.
//!
//! The kernel is `sim_objects::mover_record::update`, `async` over
//! [`MoverHost`]. [`MoverCalls`] is the live host: it reads the mover's
//! body, the physics component, the shape tables and the record through the
//! entry's [`Cx`] and makes each callout one awaited guest call
//! ([`crate::callouts`]). The kernel stores its record before a callout and
//! reloads it after, so the guest sees and leaves what retail's memory
//! held.
//!
//! The retail frame is `0x58` bytes under the entry's `ESP` (`sub esp, 48`
//! and four pushes); the inverse's output lies in it at `+24`, and every
//! callee runs beneath it.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `1d08e0` body transform | `esi` record `+7c`, `ecx` the component, `eax` the picked rigid body index | none |
//! | `141590` inverse | `ecx` record `+48`, `eax` the temporary (frame `+24`) | none |
//! | `142a60` product | `edx` the temporary, `ecx` record `+7c`, stack: record `+b0` | none |
//! | `30bf0` normalise | `eax` the vector's address | `eax` |
//!
//! The entry's `eax` is the last callee's, or the value the kernel names
//! for the paths that end earlier; the lifted body's other registers are
//! the caller's again.

use guest_layout::RecordImage;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_objects::mover_record::{
    self, MoverBody, MoverComponent, MoverHost, MoverRecord, MoverRigid, MoverState, at,
};

use crate::callouts::{Scratch, call};

/// The label of the entry.
pub const LABEL: &str = "mover record: typed";

/// The early-mover block: 32 records of `e8` bytes, then the list; the
/// global holds the block's address.
const RECORDS: u32 = 0x0051_07f0;
/// The global holding the zero vector's address.
const ZERO: u32 = 0x0046_87a4;
/// The size of a record and the stride of components and rigid bodies.
const RECORD_STRIDE: u32 = 0xe8;
const COMPONENT_STRIDE: u32 = 0xa0;
const RIGID_STRIDE: u32 = 0x60;
const SHAPE_STRIDE: u32 = 0x90;

const BODY_TRANSFORM: u32 = 0x001d_08e0;
const INVERSE: u32 = 0x0014_1590;
const NORMALISE: u32 = 0x0003_0bf0;

/// Retail's frame under the entry's `ESP`, and where it keeps the
/// inverse's output.
const FRAME: u32 = 0x58;
const TEMPORARY: u32 = 0x24;

/// The live host: the mover's body and its record, read through the
/// entry's `Cx`.
pub struct MoverCalls {
    pub cx: Cx,
    /// The mover's object datum.
    pub object: u32,
    /// The record's address.
    pub record: u32,
}

impl MoverCalls {
    fn u32_at(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("mover record: read {addr:#x}: {e:?}"))
    }

    fn u8_at(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("mover record: read {addr:#x}: {e:?}"))
    }

    fn f32_at(&self, addr: u32) -> f32 {
        f32::from_bits(self.u32_at(addr))
    }

    fn bytes_at(&self, addr: u32, len: u32) -> Vec<u8> {
        self.cx
            .read(|m| m.bytes(addr, len as usize))
            .unwrap_or_else(|e| panic!("mover record: read {addr:#x}+{len:#x}: {e:?}"))
    }

    fn put(&self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("mover record: write {addr:#x}: {e:?}"));
    }

    /// The mover's body: the object table's data, `slot * 0xc + 8`.
    fn body_address(&self) -> u32 {
        self.cx
            .read(|m| -> Result<u32, MemFault> {
                let array = m.u32(points::OBJECTS.base)?;
                let data = m.u32(array.wrapping_add(DATA))?;
                m.u32(data.wrapping_add((self.object & 0xffff) * 12 + 8))
            })
            .unwrap_or_else(|e| panic!("mover record: the object table: {e:?}"))
    }

    /// The tag instance's data of a tag datum (`[tags] + (datum & ffff) * 16 + 8`).
    fn tag(&self, datum: u32) -> u32 {
        let entries = self.u32_at(points::TAG_ENTRIES.base);
        self.u32_at(entries.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
    }

    /// Retail's frame, the block the callees' pointers lie in.
    fn frame(&self) -> Scratch {
        Scratch { base: self.cx.entry().esp.wrapping_sub(FRAME), bytes: FRAME }
    }
}

impl MoverHost for MoverCalls {
    fn component(&self) -> Option<u32> {
        let index = self.u32_at(self.body_address().wrapping_add(0xb4));
        (index != u32::MAX).then(|| {
            let components = self.u32_at(points::PHYSICS_COMPONENTS.base);
            let data = self.u32_at(components.wrapping_add(DATA));
            data.wrapping_add((index & 0xffff) * COMPONENT_STRIDE)
        })
    }

    fn shapes(&self) -> Option<u32> {
        let definition = self.tag(self.u32_at(self.body_address()));
        let model = self.tag(self.u32_at(definition.wrapping_add(0x38)));
        let shapes = self.u32_at(model.wrapping_add(0x24));
        (shapes != u32::MAX).then(|| self.tag(shapes))
    }

    fn component_record(&self, component: u32) -> MoverComponent {
        MoverComponent::from_retail(&self.bytes_at(component, MoverComponent::SIZE as u32))
    }

    fn rigid(&self, component: &MoverComponent, index: u32) -> MoverRigid {
        let at = component.rigid().wrapping_add(index.wrapping_mul(RIGID_STRIDE));
        MoverRigid::from_retail(&self.bytes_at(at, MoverRigid::SIZE as u32))
    }

    fn shape(&self, rigid: &MoverRigid, index: i32) -> i8 {
        self.u8_at(rigid.shapes().wrapping_add(index as u32)) as i8
    }

    fn shape_flags(&self, shapes: u32, shape: i8) -> u8 {
        let array = self.u32_at(shapes.wrapping_add(0x3c));
        self.u8_at(array.wrapping_add((shape as i32 as u32).wrapping_mul(SHAPE_STRIDE)).wrapping_add(0x18))
    }

    fn body(&self, rigid: &MoverRigid) -> MoverBody {
        MoverBody::from_retail(&self.bytes_at(rigid.body(), MoverBody::SIZE as u32))
    }

    fn state(&self, body: &MoverBody) -> MoverState {
        MoverState::from_retail(&self.bytes_at(body.state(), MoverState::SIZE as u32))
    }

    fn zero(&self) -> [f32; 3] {
        let at = self.u32_at(ZERO);
        [0, 4, 8].map(|i| self.f32_at(at.wrapping_add(i)))
    }

    fn record(&self) -> MoverRecord {
        MoverRecord::from_retail(&self.bytes_at(self.record, MoverRecord::SIZE as u32))
    }

    fn store(&mut self, record: &MoverRecord) {
        self.put(self.record, &record.to_retail());
    }

    fn clear(&mut self) {
        self.put(MoverRecord::WRITTEN.at(self.record), &[0]);
        self.put(MoverRecord::PREVIOUS_VALID.at(self.record), &[0]);
    }

    async fn body_transform(&mut self, component: u32, rigid: u32) {
        let frame = self.frame();
        call(
            &self.cx,
            "mover record body transform 1d08e0",
            frame.below(GuestCall::new(BODY_TRANSFORM).esi(self.record + at::TRANSFORM).ecx(component).eax(rigid)),
        )
        .await;
    }

    async fn inverse(&mut self) {
        let frame = self.frame();
        call(
            &self.cx,
            "mover record inverse 141590",
            frame.below(GuestCall::new(INVERSE).ecx(self.record + at::PREVIOUS_TRANSFORM).eax(frame.at(TEMPORARY))),
        )
        .await;
    }

    async fn product(&mut self) {
        let frame = self.frame();
        call(
            &self.cx,
            "mover record product 142a60",
            frame.below(
                GuestCall::new(points::OBJECT_TRANSFORM_COMPOSE.base)
                    .edx(frame.at(TEMPORARY))
                    .ecx(self.record + at::TRANSFORM)
                    .args([self.record + at::DELTA]),
            ),
        )
        .await;
    }

    async fn normalise(&mut self, offset: u32) -> u32 {
        let frame = self.frame();
        call(
            &self.cx,
            "mover record normalise 30bf0",
            frame.below(GuestCall::new(NORMALISE).eax(self.record + offset)),
        )
        .await
        .eax
    }
}

/// `109660 (index: ecx, mover: eax)`; `ret`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let entry = cx.entry();
    let record = cx.read(|m| m.u32(RECORDS))?.wrapping_add(entry.ecx.wrapping_mul(RECORD_STRIDE));
    let mut host = MoverCalls { cx: cx.clone(), object: entry.eax, record };
    let eax = mover_record::update(&mut host).await;
    Ok(Ret::new(eax, 0))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::OBJECT_EARLY_MOVER_RECORD];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    // The entry never transfers to the guest body (docs/recompiler/emit/lift-pruning.md,
    // "The replaced list").
    b.raw()
        .implement_async(&points::OBJECT_EARLY_MOVER_RECORD, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
