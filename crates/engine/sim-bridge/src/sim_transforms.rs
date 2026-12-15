//! The transform setters and getters and the bounds update as typed entries
//! (docs/engine/sim-world/sim-world-design.md, "How a kind's entries
//! install"): the live [`GuestTransforms`] host over the entry's `Cx` and
//! one entry per replaced point, each running its kernel in
//! `sim_objects::transforms` or `sim_objects::bounds::update`. The kernels
//! read and write the guest's memory in place (the bodies, as retail finds
//! them through the objects array, which the walks' callouts keep current)
//! and await the guest functions they still need.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `b7430` | stack: object, position, forward, up, connect flag, refresh, notify, value, keep, `ret 24` | `al` the position was accepted |
//! | `b7740` | `eax` object, `ecx` linear, `edi` angular, stack: quiet, `ret 4` | |
//! | `b9dd0` | `eax` object, `esi` out | `eax` out; the out words |
//! | `b9fc0` | `eax` object, `esi` forward, `edi` up | the out words |
//! | `ba1d0` | `eax` object, `ecx` linear, stack: angular, `ret 4` | the out words |
//! | `bdef0` | stack: object, `ret 4` | `al` registered anew |
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | `1d09d0`, `1d0ad0` | `eax` index, `edx` component record, `ecx` `&out` | the out words |
//! | `b58c0` | stack: entity, bits | |
//! | `b87b0` | stack: object | |
//! | `b8600` | stack: object, flag | |
//! | `1c4a80` | `eax` object, stack: no position (a byte), value (a byte) | |
//! | `bd020` | stack: object | |
//! | `1d44f0` | stack: component record, `&body+30`, `&body+3c` | `al`; the sphere |
//!
//! An entry returns `eax` (or `al`) and pops its arguments; the other
//! registers it leaves are the callees' (EBX, ESI, EDI, EBP are the
//! caller's), where the register-level bodies reproduced retail's
//! scratch values: no caller reads them.
//!
//! Rust callers whose host reads the guest's memory in place call the
//! kernels directly with a host lent their `Cx` and stack reserve
//! ([`world_position_at`], [`root_velocity_at`], [`set_velocity_at`]).

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::bounds::update as bounds;
use sim_objects::transforms::{self, ObjectMemory, SetTransform, TransformHost, addr};

use crate::callouts::call;

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "transforms: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 6] = [
    &points::OBJECT_SET_TRANSFORM,
    &points::OBJECT_SET_VELOCITY,
    &points::OBJECT_WORLD_POSITION,
    &points::OBJECT_WORLD_BASIS,
    &points::OBJECT_ROOT_VELOCITY,
    &points::OBJECT_BOUNDS,
];

/// The live host: the guest's memory through the entry's `Cx`, and each
/// callout made `reserve` bytes below the entry's `ESP` (0 for an entry,
/// the caller's frame for a Rust caller that lends its `Cx`).
pub struct GuestTransforms {
    cx: Cx,
    reserve: u32,
}

impl GuestTransforms {
    /// The host of an entry: callouts at its `ESP`.
    pub fn new(cx: Cx) -> Self {
        Self { cx, reserve: 0 }
    }

    /// A host whose callouts go `reserve` bytes below the entry's `ESP`.
    pub fn below(cx: Cx, reserve: u32) -> Self {
        Self { cx, reserve }
    }

    async fn go(&self, what: &str, g: GuestCall) -> Regs {
        call(&self.cx, what, g.reserve(self.reserve)).await
    }
}

impl ObjectMemory for GuestTransforms {
    fn read_bytes(&self, addr: u32, out: &mut [u8]) {
        self.cx.read(|m| m.read(addr, out)).unwrap_or_else(|e| panic!("transforms: read {addr:#x}: {e:?}"));
    }
    fn write_bytes(&mut self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("transforms: write {addr:#x}: {e:?}"));
    }
}

impl TransformHost for GuestTransforms {
    async fn rigid_velocity(&mut self, target: u32, index: u32, record: u32, out: u32) {
        let what = if target == addr::RIGID_LINEAR { "root velocity 1d09d0" } else { "root velocity 1d0ad0" };
        self.go(what, GuestCall::new(target).eax(index).edx(record).ecx(out)).await;
    }
    async fn replication_dirty(&mut self, entity: u32, bits: u32) {
        self.go("transform dirty b58c0", GuestCall::new(addr::REPLICATION_DIRTY).args([entity, bits])).await;
    }
    async fn disconnect(&mut self, object: u32) {
        self.go("partition disconnect b87b0", GuestCall::new(addr::DISCONNECT).args([object])).await;
    }
    async fn connect(&mut self, object: u32, flag: u32) {
        self.go("partition connect b8600", GuestCall::new(addr::CONNECT).args([object, flag])).await;
    }
    async fn notify(&mut self, object: u32, no_position: bool, value: u32) {
        let g = GuestCall::new(addr::NOTIFY).eax(object).args([u32::from(no_position), value]);
        self.go("transform notify 1c4a80", g).await;
    }
    async fn refresh(&mut self, object: u32) {
        self.go("transform refresh bd020", GuestCall::new(addr::REFRESH).args([object])).await;
    }
    async fn component_sphere(&mut self, record: u32, centre: u32, radius: u32) -> bool {
        let g = GuestCall::new(bounds::COMPONENT_SPHERE).args([record, centre, radius]);
        self.go("bounds component sphere 1d44f0", g).await.eax as u8 != 0
    }
}

/// `b9dd0` for a Rust caller holding `cx`: the world position of `object`
/// written at `out`.
pub fn world_position_at(cx: &Cx, object: u32, out: u32) {
    transforms::world_position(&mut GuestTransforms::new(cx.clone()), object, out);
}

/// `ba1d0` for a Rust caller holding `cx`, its callouts `reserve` bytes
/// below the entry's `ESP`.
pub async fn root_velocity_at(cx: &Cx, reserve: u32, object: u32, linear: u32, angular: u32) {
    transforms::root_velocity(&mut GuestTransforms::below(cx.clone(), reserve), object, linear, angular).await;
}

/// `b7740` for a Rust caller holding `cx`, its callout `reserve` bytes
/// below the entry's `ESP`.
pub async fn set_velocity_at(cx: &Cx, reserve: u32, object: u32, linear: u32, angular: u32, quiet: bool) {
    transforms::set_velocity(&mut GuestTransforms::below(cx.clone(), reserve), object, linear, angular, quiet).await;
}

/// `b7430`: nine stack words, `ret 24`; `al` the position was accepted.
pub async fn set_transform_entry(cx: Cx) -> EntryResult {
    let mut a = [0u32; 9];
    for (i, w) in a.iter_mut().enumerate() {
        *w = cx.arg(i as u32)?;
    }
    let mut h = GuestTransforms::new(cx);
    let accepted = transforms::set_transform(&mut h, SetTransform::from_args(a)).await;
    Ok(Ret::new(u32::from(accepted), 0x24))
}

/// `b7740 (object: eax, linear: ecx, angular: edi, quiet: stack 0)`; `ret 4`.
pub async fn set_velocity_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let quiet = cx.arg(0)? as u8 != 0;
    let mut h = GuestTransforms::new(cx);
    transforms::set_velocity(&mut h, e.eax, e.ecx, e.edi, quiet).await;
    Ok(Ret::new(0, 4))
}

/// `b9dd0 (object: eax, out: esi) -> eax`.
pub async fn world_position_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    transforms::world_position(&mut GuestTransforms::new(cx), e.eax, e.esi);
    Ok(Ret::new(e.esi, 0))
}

/// `b9fc0 (object: eax, forward: esi, up: edi)`.
pub async fn world_basis_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    transforms::world_basis(&mut GuestTransforms::new(cx), e.eax, e.esi, e.edi);
    Ok(Ret::new(0, 0))
}

/// `ba1d0 (object: eax, linear: ecx, angular: stack 0)`; `ret 4`.
pub async fn root_velocity_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let angular = cx.arg(0)?;
    let mut h = GuestTransforms::new(cx);
    transforms::root_velocity(&mut h, e.eax, e.ecx, angular).await;
    Ok(Ret::new(0, 4))
}

/// `bdef0 (object: stack 0) -> al`; `ret 4`.
pub async fn bounds_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut h = GuestTransforms::new(cx);
    let registered = bounds::update(&mut h, object).await;
    Ok(Ret::new(u32::from(registered), 4))
}

/// This module's row in the typed entry registry (`crate::typed_entries`):
/// the six points, the kernels' guest calls, the installer.
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[
        transforms::ROOT_VELOCITY_CALLS,
        transforms::SET_VELOCITY_CALLS,
        transforms::SET_TRANSFORM_CALLS,
        bounds::GUEST_CALLS,
    ],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::OBJECT_SET_TRANSFORM, LABEL, |cx| -> EntryFuture { Box::pin(set_transform_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_SET_VELOCITY, LABEL, |cx| -> EntryFuture { Box::pin(set_velocity_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_WORLD_POSITION, LABEL, |cx| -> EntryFuture { Box::pin(world_position_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_WORLD_BASIS, LABEL, |cx| -> EntryFuture { Box::pin(world_basis_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_ROOT_VELOCITY, LABEL, |cx| -> EntryFuture { Box::pin(root_velocity_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_BOUNDS, LABEL, |cx| -> EntryFuture { Box::pin(bounds_entry(cx)) })
        .replaces_guest();
}
