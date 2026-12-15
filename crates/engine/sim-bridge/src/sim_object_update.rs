//! Typed entries for the type dispatchers, marked `replaces_guest`, and the
//! per-object updates' kernels as ABI entries for the lifted differential
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Per-object updates and
//! type dispatchers"). Each runs its kernel in
//! `sim_objects::object_update` over [`Host`], which makes each guest call
//! at the `ESP` the kernel names (retail's, below the bytes retail pushed).
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `bc470` (`OBJECT_PRE_UPDATE`) | stack: object; `ebx`, `edx` reach `bba20`, `a9570`; `ret 4` | `al` (all of `eax` retail's) | `pre` | `bba20`, `a9570`, `1cd4e0`, `108c60`, `d5de0`, `be8e0`, `1ced00`; itself as Rust for the children |
//! | `bc820` (`OBJECT_POST_UPDATE`) | stack: object; `ret 4` | `be1d0`'s `eax` | `post` | `bc5e0`, `bd090`, `1d3920`, `bdef0`, `bef30`, `be1d0`; `108cd0` and itself as Rust |
//! | `108cd0` (`OBJECT_TYPE_POST_UPDATE`) | `edi` object; `ret` | the terminating entry's address | `type_post_update` | slot `+44`; `dd990` (biped) as Rust through `BipedCalls::nested`, `118b80` (creature) through `CreatureCalls::nested` |
//! | `109050` (`OBJECT_TYPE_POSE`) | `ebx` object; stack: s0, s1, s2; `ret c` | the terminating entry's address | `type_pose` | slot `+6c`; `112070`, `f0f50`, `107000` as Rust |
//! | `1090d0` (`OBJECT_TYPE_AFTER_ROOT`) | `ebx` object; stack: matrix; `ret 4` | the terminating entry's address | `type_after_root` | slot `+70`; `112dc0`, `10a390` as Rust (`142a60` through `sim_anim::skeleton::compose`) |
//!
//! Callers: the tick's object rows run `pre` and `post` as Rust
//! (`engine::tick_phases::object_walks::rows`, with the unit post updates
//! this module registers in `UNIT_POSTS`), and no guest code calls `bc470`
//! or `bc820` but the walks the rows replace, so nothing installs their
//! entries (`pre_entry` and `post_entry` are the tests' drivers). The typed
//! `bd090` (`sim_post_pose`) runs `1090d0`'s kernel as Rust
//! ([`Host::new`]); the guest's pose path calls `109050`. `108cd0` has no
//! live caller but `bc820`, which runs it as Rust.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_anim::skeleton::compose;
use sim_core::det::Fp;
use sim_core::math::NodeMatrix;
use sim_objects::biped::post::update as biped_post;
use sim_objects::creature;
use sim_objects::object_update::{self, UpdateHost};

use crate::callouts::call;
use crate::sim_biped::BipedCalls;
use crate::sim_creature::CreatureCalls;
use crate::typed_entries::TypedEntries;

#[cfg(test)]
mod tests;

/// The guest's MXCSR under which `142a60` runs for the scenery after-root
/// (default rounding, exceptions masked), as `sim_poses_crate`'s.
const MXCSR: u32 = 0x1f80;

/// The label of the entries.
pub const LABEL: &str = "object updates and type dispatchers: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 3] = [
    &points::OBJECT_TYPE_POST_UPDATE,
    &points::OBJECT_TYPE_POSE,
    &points::OBJECT_TYPE_AFTER_ROOT,
];

/// The guest functions the kernels call by address (the type slots are
/// indirect, through the descriptors).
pub const GUEST_CALLS: &[u32] = &object_update::GUEST_CALLS;

/// This module's row in the typed entry registry (`crate::typed_entries`);
/// the slot kernels the dispatchers run as Rust make the pose slots', the
/// unit slots', the biped's and the creature's guest calls.
pub const TYPED: TypedEntries = TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS, crate::sim_poses_crate::GUEST_CALLS, crate::sim_biped::CALLS, crate::sim_creature::CALLS],
    install,
};

/// Guest memory over the entry's context; each guest call is made with
/// `ESP` at the kernel's `low`, so the bytes retail pushed lie above the
/// callee's frame.
pub(crate) struct Host {
    cx: Cx,
}

impl UpdateHost for Host {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("object update: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("object update: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("object update: read {at:#x}: {e:?}"))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("object update: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("object update: write {at:#x}: {e:?}"));
    }
    async fn call(&mut self, what: &'static str, low: u32, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
    fn compose(&mut self, parent: u32, matrix: u32) {
        let a = self.matrix_at(parent);
        let b = self.matrix_at(matrix);
        let (out, _) = compose(&mut Fp::guest(MXCSR), &a, &b);
        self.cx
            .write(|m| m.write(matrix, &out.to_bytes()))
            .unwrap_or_else(|e| panic!("object update: the matrix at {matrix:#x}: {e:?}"));
    }
    async fn creature_post_update(&mut self, entry: u32, object: u32) {
        let mut host = CreatureCalls::nested(self.cx.clone(), entry, creature::POST_FRAME);
        creature::post_update(&mut host, object).await;
    }
    async fn biped_post_update(&mut self, entry: u32, object: u32) {
        let mut host = BipedCalls::nested(self.cx.clone(), entry, object);
        biped_post::post_update(&mut host, object).await;
        host.finish();
    }
}

impl Host {
    /// The host of a dispatcher run as Rust inside another typed entry
    /// (`sim_post_pose`'s `1090d0`): its calls go below the `low` the
    /// kernel names, an address, so any entry's context serves.
    pub(crate) fn new(cx: Cx) -> Self {
        Host { cx }
    }

    fn matrix_at(&self, at: u32) -> NodeMatrix {
        let mut bytes = [0u8; 0x34];
        self.cx
            .read(|m| m.read(at, &mut bytes))
            .unwrap_or_else(|e| panic!("object update: the matrix at {at:#x}: {e:?}"));
        NodeMatrix::from_bytes(&bytes)
    }
}

/// `bc470 (object) -> al`; `ret 4`: the kernel the tick's pre-physics row
/// runs, as an ABI entry for the lifted differential (`tests`). Nothing
/// installs it: no guest code calls `bc470` but the walk the row replaces.
#[cfg(test)]
pub(crate) async fn pre_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut host = Host { cx: cx.clone() };
    let out = object_update::pre(&mut host, e.esp, e.ebx, Some(e.edx), object).await;
    Ok(Ret::new(out.eax, 4))
}

/// `bc820 (object)`; `ret 4`: the kernel the tick's post-physics and
/// finalize rows run, as an ABI entry for the lifted differential
/// (`tests`). Nothing installs it, as [`pre_entry`].
#[cfg(test)]
pub(crate) async fn post_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut host = Host { cx: cx.clone() };
    let out = object_update::post(&mut host, e.esp, e.ebx, object).await;
    Ok(Ret::new(out.eax, 4))
}

/// `108cd0 (object: edi)`; `ret`.
pub async fn type_post_update_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host { cx: cx.clone() };
    let out = object_update::type_post_update(&mut host, e.esp, e.ebx, e.edi).await;
    Ok(Ret::new(out.eax, 0))
}

/// `109050 (object: ebx, s0, s1, s2)`; `ret c`.
pub async fn type_pose_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host { cx: cx.clone() };
    let out = object_update::type_pose(&mut host, e.esp, e.ebx).await;
    Ok(Ret::new(out.eax, 12))
}

/// `1090d0 (object: ebx, matrix)`; `ret 4`.
pub async fn type_after_root_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut host = Host { cx: cx.clone() };
    let out = object_update::type_after_root(&mut host, e.esp, e.ebx).await;
    Ok(Ret::new(out.eax, 4))
}

/// The biped's and the creature's post updates over a `Cx`: the tick's
/// object rows run them (`engine::tick_phases::object_walks::UNIT_POSTS`).
fn biped_post_at(cx: Cx, entry: u32, object: u32) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    Box::pin(async move {
        let mut host = BipedCalls::nested(cx, entry, object);
        biped_post::post_update(&mut host, object).await;
        host.finish();
    })
}

fn creature_post_at(cx: Cx, entry: u32, object: u32) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    Box::pin(async move {
        let mut host = CreatureCalls::nested(cx, entry, creature::POST_FRAME);
        creature::post_update(&mut host, object).await;
    })
}

/// Gives the tick's object rows the unit post updates (set once; the tick
/// driver and this module's install both call it).
pub(crate) fn register_unit_posts() {
    let _ = engine::tick_phases::object_walks::UNIT_POSTS
        .set(engine::tick_phases::object_walks::UnitPosts { biped: biped_post_at, creature: creature_post_at });
}

/// The three run no guest body; the tick's object rows take the unit post
/// updates.
fn install(b: &mut Builder) {
    register_unit_posts();
    b.raw()
        .implement_async(&points::OBJECT_TYPE_POST_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(type_post_update_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::OBJECT_TYPE_POSE, LABEL, |cx| -> EntryFuture { Box::pin(type_pose_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_TYPE_AFTER_ROOT, LABEL, |cx| -> EntryFuture { Box::pin(type_after_root_entry(cx)) })
        .replaces_guest();
}
