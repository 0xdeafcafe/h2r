//! Using a device as typed Rust over typed guest callouts
//! (docs/engine/sim-objects/devices.md, "Slice 4"): the round reset
//! `1073c0`, the control's press `107840`, `11b9d0` and `11ba50`, the
//! device tests `107870` and `1078f0`, the interaction test `1516c0`, the
//! notify `107520` and the group set `1071e0`.
//!
//! The kernels are `sim_objects::device_use`, `async` over [`UseHost`].
//! [`UseCalls`] is the live host: it reads and writes the body and the
//! tables through the entry's [`Cx`] and makes each callout one awaited
//! guest call ([`crate::callouts`]). The entries' register conventions are
//! the kernel's table.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `b7360` mark | `eax` object | `eax` |
//! | `baeb0` object iterator next | stack: the iterator | `eax` the body, 0 at the end |
//! | `b58c0` effect flags | stack: effect, `0x800` | none |
//! | `107430` group set at once | `xmm0` the value, stack: group | none |
//! | `b8d30` marker | `ecx` 0, `ebx` the block, stack: object, name, 1 | `ax` the count |
//! | `cafc0` view | `eax` a 12-byte block, `ecx` the unit | none |
//! | `11e5e0` aim | `eax` centre, `ecx` origin, `edx` direction, stack: radius | `al` |
//! | `151320` candidate | `ebx` the candidate record, `edi` the best record, stack: player | `al` |
//!
//! The trigger `107980` is [`crate::sim_device::DeviceCalls::trigger_eax`],
//! the update's own. The blocks the callees take live in a frame below the
//! entry's `ESP` that every callout reserves; the group set's iterator is
//! its top 16 bytes, where retail's lies. The machine update runs the group
//! set through [`UseCalls::below`], its frame under the machine's.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Builder;
use sim_objects::device_use::{self, MARKER_FORWARD, FRONT_MARKER, Marker, UseHost};

use crate::callouts::{Scratch, call};
use crate::sim_device::{DEVICE_GROUPS, DeviceCalls};

/// The label of the entries.
pub const LABEL: &str = "device use: typed";

const MARK_CHAIN: u32 = 0x000b_7360;
const OBJECT_NEXT: u32 = 0x000b_aeb0;
const EFFECT_FLAGS: u32 = 0x000b_58c0;
const GROUP_SET_AT_ONCE: u32 = 0x0010_7430;
const MARKER_GET: u32 = 0x000b_8d30;
const VIEW: u32 = 0x000c_afc0;
const AIM: u32 = 0x0011_e5e0;
const CANDIDATE: u32 = 0x0015_1320;
/// The tag table's base, and the player datum array's.
const TAG_TABLE: u32 = 0x004e_3b44;
const PLAYER_ARRAY: u32 = 0x004e_8c24;

/// The frame: the view point (12 bytes), the marker's block (`0x4c` bytes,
/// the forward vector at `+0x3c`) and the candidate record (8 bytes).
const FRAME: u32 = 0x80;
const VIEW_AT: u32 = 0x00;
const MARKER_AT: u32 = 0x10;
const RECORD_AT: u32 = 0x60;
/// The group set's iterator: the 16 bytes under its return address.
const ITERATOR_AT: u32 = FRAME - 0x10;
/// Where `107980`'s entry `esp` lies under the group set's.
const GROUP_TRIGGER_DEPTH: u32 = 0x28;

/// Every guest function the entries call: the lift keeps them although the
/// replaced bodies were their callers (docs/recompiler/emit/lift-pruning.md).
/// The trigger's own callouts are `sim_device`'s.
pub const GUEST_CALLS: &[u32] = &[MARK_CHAIN, OBJECT_NEXT, EFFECT_FLAGS, GROUP_SET_AT_ONCE, MARKER_GET, VIEW, AIM, CANDIDATE];

/// How a typed update reaches the small functions this lane ported (the
/// group set here, the creature's leaves in `sim_creature`): as their Rust
/// kernels (play), or as guest calls, for a differential whose lifted
/// update still calls them and stubs them on both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaves {
    Rust,
    Guest,
}

/// The live host: the entry's `Cx`, the frame the callees' blocks live in
/// and how far the frame's top lies under the entry's `ESP`.
pub struct UseCalls {
    cx: Cx,
    frame: Scratch,
    depth: u32,
}

impl UseCalls {
    pub fn new(cx: Cx) -> Self {
        let frame = Scratch::new(&cx, FRAME);
        UseCalls { cx, frame, depth: 0 }
    }

    /// A host whose frame's top lies `depth` (rounded up to 16) under the
    /// entry's `ESP`, so a caller's frame above it stays whole: the machine
    /// update's group set.
    pub fn below(cx: Cx, depth: u32) -> Self {
        let depth = depth.next_multiple_of(16);
        let frame = Scratch { base: cx.entry().esp.wrapping_sub(depth + FRAME), bytes: depth + FRAME };
        UseCalls { cx, frame, depth }
    }

    fn read<T>(&self, what: &str, addr: u32, f: impl FnOnce(&dyn guest_layout::memory::GuestMemory) -> Result<T, MemFault>) -> T {
        self.cx.read(f).unwrap_or_else(|e| panic!("device use: read {what} {addr:#x}: {e:?}"))
    }

    fn write(&self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("device use: write {addr:#x}: {e:?}"));
    }

    async fn go(&self, what: &str, g: GuestCall) -> u32 {
        call(&self.cx, what, self.frame.below(g)).await.eax
    }
}

impl UseHost for UseCalls {
    fn u8(&self, addr: u32) -> u8 {
        self.read("byte", addr, |m| m.u8(addr))
    }
    fn u16(&self, addr: u32) -> u16 {
        self.read("word", addr, |m| m.u16(addr))
    }
    fn u32(&self, addr: u32) -> u32 {
        self.read("dword", addr, |m| m.u32(addr))
    }
    fn set_u8(&mut self, addr: u32, v: u8) {
        self.write(addr, &[v]);
    }
    fn set_u32(&mut self, addr: u32, v: u32) {
        self.write(addr, &v.to_le_bytes());
    }
    fn set_u16(&mut self, addr: u32, v: u16) {
        self.write(addr, &v.to_le_bytes());
    }
    fn peek_u32(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or(0)
    }
    fn iterator(&self) -> u32 {
        self.frame.at(ITERATOR_AT)
    }

    fn object_array(&self) -> u32 {
        self.u32(points::OBJECTS.base)
    }

    fn object_body(&self, object: u32) -> u32 {
        self.read("object body", object, |m| {
            let array = m.u32(points::OBJECTS.base)?;
            let data = m.u32(array.wrapping_add(DATA))?;
            m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
        })
    }

    fn definition(&self, datum: u32) -> u32 {
        self.read("definition", datum, |m| {
            let entries = m.u32(TAG_TABLE)?;
            m.u32(entries.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
        })
    }

    fn group_array(&self) -> u32 {
        self.u32(DEVICE_GROUPS)
    }

    fn player_array(&self) -> u32 {
        self.u32(PLAYER_ARRAY)
    }

    async fn mark_chain(&mut self, object: u32) -> u32 {
        self.go("device use mark b7360", GuestCall::new(MARK_CHAIN).eax(object)).await
    }

    async fn group_set(&mut self, group: u32, value: f32) -> u32 {
        u32::from(device_use::group_set(self, group, value).await)
    }

    async fn object_next(&mut self, iterator: u32) -> u32 {
        self.go("device use object next baeb0", GuestCall::new(OBJECT_NEXT).args([iterator])).await
    }

    async fn attach_effect(&mut self, effect: u32, flags: u32) {
        self.go("device use effect flags b58c0", GuestCall::new(EFFECT_FLAGS).args([effect, flags])).await;
    }

    async fn group_trigger(&mut self, object: u32, field: u32) -> u32 {
        let body = self.object_body(object);
        let mut device = DeviceCalls { cx: self.cx.clone(), object, body };
        device.trigger_eax(object, field, self.depth + GROUP_TRIGGER_DEPTH).await
    }

    async fn group_set_immediate(&mut self, group: u32, value: f32) {
        self.go(
            "device use group set at once 107430",
            GuestCall::new(GROUP_SET_AT_ONCE).xmm0(u128::from(value.to_bits())).args([group]),
        )
        .await;
    }

    async fn trigger(&mut self, object: u32, field: u32) -> u32 {
        let body = self.object_body(object);
        let mut device = DeviceCalls { cx: self.cx.clone(), object, body };
        device.trigger_eax(object, field, 0).await
    }

    async fn marker(&mut self, object: u32) -> Marker {
        let block = self.frame.at(MARKER_AT);
        // `1078f0 xor cl,cl` before the call: `ecx` is 0.
        let eax = self
            .go("device use marker b8d30", GuestCall::new(MARKER_GET).ecx(0).ebx(block).args([object, FRONT_MARKER, 1]))
            .await;
        let forward = [0, 4, 8].map(|i| f32::from_bits(self.u32(block + MARKER_FORWARD + i)));
        Marker { eax, forward }
    }

    async fn view(&mut self, unit: u32) -> u32 {
        let block = self.frame.at(VIEW_AT);
        self.go("device use view cafc0", GuestCall::new(VIEW).eax(block).ecx(unit)).await;
        block
    }

    async fn aim(&mut self, centre: u32, origin: u32, direction: u32, radius: u32) -> u32 {
        self.go("device use aim 11e5e0", GuestCall::new(AIM).eax(centre).ecx(origin).edx(direction).args([radius])).await
    }

    async fn consider(&mut self, best: u32, candidate: u32, player: u32) -> u32 {
        // The candidate record `1516c0` builds on its stack: the kind 3 (a
        // device) as a word in a cleared dword, then the object.
        let record = self.frame.at(RECORD_AT);
        self.set_u32(record, 3);
        self.set_u32(record + 4, candidate);
        self.go("device use candidate 151320", GuestCall::new(CANDIDATE).ebx(record).edi(best).args([player])).await
    }
}

/// `1073c0 () -> eax`; `ret 0`.
async fn round_reset_entry(cx: Cx) -> EntryResult {
    let eax = device_use::round_reset(&mut UseCalls::new(cx)).await;
    Ok(Ret::new(eax, 0))
}

/// `107840 (eax: object; stack 0 popped) -> eax`; `ret 4`.
async fn control_press_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let eax = device_use::control_press(&mut UseCalls::new(cx), object).await;
    Ok(Ret::new(eax, 4))
}

/// `11b9d0 (eax: object) -> eax`; `ret 0`.
async fn control_touch_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let eax = device_use::control_touch(&mut UseCalls::new(cx), object).await;
    Ok(Ret::new(eax, 0))
}

/// `11ba50 (edi: object) -> eax`; `ret 0`.
async fn control_use_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().edi;
    let eax = device_use::control_use(&mut UseCalls::new(cx), object).await;
    Ok(Ret::new(eax, 0))
}

/// `107870 (eax: object) -> eax`; `ret 0`.
async fn device_usable_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let eax = device_use::device_usable(&UseCalls::new(cx), object);
    Ok(Ret::new(eax, 0))
}

/// `1078f0 (esi: object, edi: the facing) -> eax`; `ret 0`.
async fn usable_from_side_entry(cx: Cx) -> EntryResult {
    let (object, facing) = (cx.entry().esi, cx.entry().edi);
    let eax = device_use::usable_from_side(&mut UseCalls::new(cx), object, facing).await;
    Ok(Ret::new(eax, 0))
}

/// `1516c0 (eax: candidate; stack 0: player, stack 1: best) -> eax`; `ret 8`.
async fn interaction_entry(cx: Cx) -> EntryResult {
    let (candidate, player, best) = (cx.entry().eax, cx.arg(0)?, cx.arg(1)?);
    let eax = device_use::interaction_test(&mut UseCalls::new(cx), candidate, player, best).await;
    Ok(Ret::new(eax, 8))
}

/// `107520 (object: stack 0) -> eax`; `ret 4`.
async fn notify_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = device_use::notify(&mut UseCalls::new(cx), object).await;
    Ok(Ret::new(eax, 4))
}

/// `a3fd0 (eax: object; xmm0: the position; stack: immediate, has position,
/// has target, the target) -> none read`; `ret 16`. Slice 7: the network
/// apply (docs/engine/sim-objects/devices.md, "Slice 7"). The `eax` is the
/// entry's: retail's callers (`a3eb0`, `a3f70`) read none.
async fn network_apply_entry(cx: Cx) -> EntryResult {
    let entry = cx.entry();
    let flag = |v: u32| v & 0xff != 0;
    let (immediate, has_position, has_target) = (flag(cx.arg(0)?), flag(cx.arg(1)?), flag(cx.arg(2)?));
    let target = f32::from_bits(cx.arg(3)?);
    let position = f32::from_bits(entry.xmm0 as u32);
    let net = device_use::Network {
        immediate,
        position: has_position.then_some(position),
        target: has_target.then_some(target),
    };
    device_use::network_apply(&mut UseCalls::new(cx), entry.eax, net).await;
    Ok(Ret::new(entry.eax, 16))
}

/// `11ba10 (eax: object) -> eax`; `ret 0`. The HUD's press-to-use prompt
/// reads the action string id.
async fn control_prompt_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let eax = device_use::control_prompt(&UseCalls::new(cx), object);
    Ok(Ret::new(eax, 0))
}

/// `1071e0 (group: stack 0, value: stack 1) -> al`; `ret 8`. A value
/// clamped is stored over its own argument first, as retail does. The
/// `eax` above `al` is a leftover no caller reads; 0 here.
async fn group_set_entry(cx: Cx) -> EntryResult {
    let (group, value) = (cx.arg(0)?, f32::from_bits(cx.arg(1)?));
    let at = cx.entry().esp.wrapping_add(8);
    let mut h = UseCalls::new(cx);
    let clamped = device_use::clamp_unit(value);
    if clamped.to_bits() != value.to_bits() {
        h.set_u32(at, clamped.to_bits());
    }
    let al = device_use::group_set(&mut h, group, value).await;
    Ok(Ret::new(u32::from(al), 8))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 11] = [
    &points::DEVICE_GROUP_SET,
    &points::DEVICE_ROUND_RESET,
    &points::CONTROL_PRESS,
    &points::CONTROL_TOUCH,
    &points::CONTROL_USE,
    &points::DEVICE_USABLE,
    &points::DEVICE_USABLE_FROM_SIDE,
    &points::DEVICE_INTERACTION,
    &points::DEVICE_NOTIFY,
    &points::DEVICE_NETWORK_APPLY,
    &points::CONTROL_PROMPT,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::DEVICE_GROUP_SET, LABEL, |cx| -> EntryFuture { Box::pin(group_set_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DEVICE_ROUND_RESET, LABEL, |cx| -> EntryFuture { Box::pin(round_reset_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::CONTROL_PRESS, LABEL, |cx| -> EntryFuture { Box::pin(control_press_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::CONTROL_TOUCH, LABEL, |cx| -> EntryFuture { Box::pin(control_touch_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::CONTROL_USE, LABEL, |cx| -> EntryFuture { Box::pin(control_use_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DEVICE_USABLE, LABEL, |cx| -> EntryFuture { Box::pin(device_usable_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::DEVICE_USABLE_FROM_SIDE, LABEL, |cx| -> EntryFuture { Box::pin(usable_from_side_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::DEVICE_INTERACTION, LABEL, |cx| -> EntryFuture { Box::pin(interaction_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DEVICE_NOTIFY, LABEL, |cx| -> EntryFuture { Box::pin(notify_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::DEVICE_NETWORK_APPLY, LABEL, |cx| -> EntryFuture { Box::pin(network_apply_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::CONTROL_PROMPT, LABEL, |cx| -> EntryFuture { Box::pin(control_prompt_entry(cx)) }).replaces_guest();
}

#[cfg(test)]
mod tests;
