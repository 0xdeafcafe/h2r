//! Typed entries for the pose slots, the after-roots and the crate update,
//! marked `replaces_guest` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Pose slots, scenery after-root and crate", "Unit pose and after-root
//! slots"). Each runs its kernel in `sim_objects::poses_crate` or
//! `sim_objects::unit_slots` over [`Host`], which makes the kernel's guest
//! calls below the bytes retail pushed before them, so each callee starts
//! at retail's `ESP`.
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `f0f50` (`VEHICLE_POSE`) | stack: object, s0, s1, s2; `ret 10` | | `vehicle_pose` | `f0760` |
//! | `107000` (`DEVICE_POSE`) | stack: object, s0, s1, s2; `ret 10` | | `device_pose` | `1c6f60` |
//! | `10a390` (`SCENERY_AFTER_ROOT`) | stack: object, matrix; `ret 8` | the matrix | `scenery_after_root` | `badc0`; `142a60` as Rust (`sim_anim::skeleton::compose`) |
//! | `11bce0` (`CRATE_UPDATE`) | stack: object; `ret 4` | `al` | `crate_update` | `1d24a0` |
//! | `112070` (`SIM_UNIT_POSE`) | stack: unit, s0, s1, s2; `ret 10` | | `unit_slots::unit_pose` | `sim_objects::unit_slots::GUEST_CALLS` |
//! | `112dc0` (`UNIT_AFTER_ROOT`) | stack: unit, matrix; `ret 8` | the matrix | `unit_slots::unit_after_root` | `badc0`; `142a60` as Rust |
//!
//! `eax` of the five slots is dead to their dispatchers (`109050` and
//! `1090d0` reload it after every slot call), so they return the entry's.
//! Each is reached only through its descriptor's slot, so no lifted caller
//! is left; the dispatchers run them as Rust (`sim_objects::object_update`).

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_anim::skeleton::compose;
use sim_core::det::Fp;
use sim_core::math::NodeMatrix;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::poses_crate::{self, CRATE_FRAME, DEVICE_FRAME, SCENERY_FRAME, SlotHost, VEHICLE_FRAME};
use sim_objects::unit_slots::{self, UNIT_AFTER_ROOT_FRAME, UNIT_POSE_FRAME};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "pose slots, scenery after root, crate: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 6] = [
    &points::VEHICLE_POSE,
    &points::DEVICE_POSE,
    &points::SCENERY_AFTER_ROOT,
    &points::CRATE_UPDATE,
    &points::SIM_UNIT_POSE,
    &points::UNIT_AFTER_ROOT,
];

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &poses_crate::GUEST_CALLS;
/// The unit slots' guest functions.
pub const UNIT_GUEST_CALLS: &[u32] = &unit_slots::GUEST_CALLS;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries =
    TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS, UNIT_GUEST_CALLS], install };

/// The objects array's and a tag entry's data pointer.
const DATA: u32 = 0x44;
/// The guest's MXCSR under which `142a60` runs (default rounding,
/// exceptions masked), as for the unit's after-root.
const MXCSR: u32 = 0x1f80;

/// Guest memory over the entry's context; each guest call is made with
/// `ESP` at `low` (the entry's less the bytes retail pushed before the
/// call), so those bytes lie above the callee's frame.
pub(crate) struct Host {
    cx: Cx,
    low: u32,
}

impl Host {
    fn new(cx: &Cx, low: u32) -> Self {
        Host { cx: cx.clone(), low }
    }

    fn matrix_at(&self, at: u32) -> NodeMatrix {
        let mut bytes = [0u8; 0x34];
        self.cx
            .read(|m| m.read(at, &mut bytes))
            .unwrap_or_else(|e| panic!("poses crate: the matrix at {at:#x}: {e:?}"));
        NodeMatrix::from_bytes(&bytes)
    }
}

impl GuestMem for Host {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("poses crate: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("poses crate: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("poses crate: read {at:#x}: {e:?}"))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("poses crate: write {at:#x}: {e:?}"));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("poses crate: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("poses crate: write {at:#x}: {e:?}"));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.read_u32(self.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.read_u32(self.read_u32(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, h: Datum) -> u32 {
        logging::gap!(0, "poses crate: no kernel here asks d5b60 (object {:#x})", h.raw())
    }
    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
    /// The calls that follow are made at exactly `esp`, deeper than the
    /// frame (the preload under `1daf30`'s or `111590`'s pushes) or back
    /// at it.
    fn place(&mut self, esp: u32) {
        self.low = esp;
    }
}

impl Callout for Host {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
}

impl SlotHost for Host {
    fn compose(&mut self, parent: u32, matrix: u32) {
        let a = self.matrix_at(parent);
        let b = self.matrix_at(matrix);
        let (out, _) = compose(&mut Fp::guest(MXCSR), &a, &b);
        self.cx
            .write(|m| m.write(matrix, &out.to_bytes()))
            .unwrap_or_else(|e| panic!("poses crate: the matrix at {matrix:#x}: {e:?}"));
    }
}

/// `f0f50 (object, s0, s1, s2)`; `ret 10`.
pub async fn vehicle_pose_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, s) = (cx.arg(0)?, [cx.arg(1)?, cx.arg(2)?, cx.arg(3)?]);
    let mut host = Host::new(&cx, e.esp.wrapping_sub(VEHICLE_FRAME));
    poses_crate::vehicle_pose(&mut host, e.esp, object, s).await;
    Ok(Ret::new(e.eax, 16))
}

/// `107000 (object, s0, s1, s2)`; `ret 10`. It writes its own `object`
/// slot as retail does.
pub async fn device_pose_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, s) = (cx.arg(0)?, [cx.arg(1)?, cx.arg(2)?, cx.arg(3)?]);
    let mut host = Host::new(&cx, e.esp.wrapping_sub(DEVICE_FRAME));
    poses_crate::device_pose(&mut host, e.esp, object, s).await;
    Ok(Ret::new(e.eax, 16))
}

/// `10a390 (object, matrix)`; `ret 8`.
pub async fn scenery_after_root_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, matrix) = (cx.arg(0)?, cx.arg(1)?);
    let mut host = Host::new(&cx, e.esp.wrapping_sub(SCENERY_FRAME));
    poses_crate::scenery_after_root(&mut host, object, matrix).await;
    Ok(Ret::new(e.eax, 8))
}

/// `11bce0 (object) -> al`; `ret 4`. The rest of `eax` is a leftover
/// (the slot's index times 3, or the components array) that the type
/// update dispatcher `108c60` does not read: it ORs `al`.
pub async fn crate_update_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut host = Host::new(&cx, e.esp.wrapping_sub(CRATE_FRAME));
    let al = poses_crate::crate_update(&mut host, object).await;
    Ok(Ret::new(u32::from(al), 4))
}

/// `112070 (unit, s0, s1, s2)`; `ret 10`.
pub async fn unit_pose_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (unit, s) = (cx.arg(0)?, [cx.arg(1)?, cx.arg(2)?, cx.arg(3)?]);
    let mut host = Host::new(&cx, e.esp.wrapping_sub(UNIT_POSE_FRAME));
    unit_slots::unit_pose(&mut host, e.esp, unit, s).await;
    Ok(Ret::new(e.eax, 16))
}

/// `112dc0 (unit, matrix)`; `ret 8`.
pub async fn unit_after_root_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (unit, matrix) = (cx.arg(0)?, cx.arg(1)?);
    let mut host = Host::new(&cx, e.esp.wrapping_sub(UNIT_AFTER_ROOT_FRAME));
    unit_slots::unit_after_root(&mut host, unit, matrix).await;
    Ok(Ret::new(e.eax, 8))
}

/// The six run no guest body.
fn install(b: &mut Builder) {
    b.raw().implement_async(&points::SIM_UNIT_POSE, LABEL, |cx| -> EntryFuture { Box::pin(unit_pose_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_AFTER_ROOT, LABEL, |cx| -> EntryFuture { Box::pin(unit_after_root_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::VEHICLE_POSE, LABEL, |cx| -> EntryFuture { Box::pin(vehicle_pose_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DEVICE_POSE, LABEL, |cx| -> EntryFuture { Box::pin(device_pose_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::SCENERY_AFTER_ROOT, LABEL, |cx| -> EntryFuture { Box::pin(scenery_after_root_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::CRATE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(crate_update_entry(cx)) }).replaces_guest();
}
