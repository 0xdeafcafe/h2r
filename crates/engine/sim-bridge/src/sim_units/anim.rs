//! The unit animation state `111650` as typed Rust over typed guest
//! callouts (docs/engine/sim-world/sim-world-design.md, slice K2): the live
//! [`AnimHost`] on [`UnitCalls`] and the entry. The kernel is
//! `sim_objects::unit_update::animation_state`; its callees and the
//! registers each reads (all others dead):
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | `1cb710` | `esi` block, stack: callback `bf600`, unit, shifted, near, far | |
//! | `e6a20` | `eax` subject, `esi` unit, stack: count, argument | |
//! | `1c6440` | `ecx` block | `eax` pointer |
//! | `e6b00` | `ebx` unit, stack: key, `&A`, `&B` (each may be 0) | the two names |
//! | `bfc90` | `ecx` unit | `al` |
//! | `c7070` | `ecx` unit, `eax` from `111010` | `al` |
//! | `1c7380` | `eax` block, `edi` `&vector` | |
//! | `13e420` | stack: the vector's tail (`10ee70`), seat + 1 | `eax` |
//! | `ba160` | `eax` unit, stack: `&frame` | |
//! | `1c73a0` | `eax` block, `esi` `&local`, stack: 0, the answer of `13e420` less 1 | |
//! | `142570` | `eax`, `edx` `&local`, stack: `&frame` | |
//! | `b8bd0` | `eax` unit, stack: seat | `eax` pointer |
//! | `e5840` | `esi` unit, `ecx` `&vector`, stack: restart | |
//! | `e4300`, `114330`, `a7670`, `10f5f0` | `eax` unit | `al` / `eax` |
//! | `11b710` | `eax` unit, `ecx` name or shifted channel flags, stack: name | |
//! | `d6bc0` | stack: unit | |
//! | `1ccba0`, `1c63f0` | `eax` block or channel | |
//! | `1060a0` | `eax` weapon, `ecx` unit | |
//! | `1ce180` | `ecx`, `edx`, `edi` block, stack: name, 1, 1 | |
//! | `1c68c0` | `eax` channel, stack: block, k, unit | |
//! | `ba350` | `esi` unit, stack: k | |
//!
//! `113910`, `10eef0`, `10eea0`, `10ee70`, `111010`, `10ee20`, `110fc0`,
//! `10dc70`, `10eaf0`, `1103a0` and `10f430` are Rust
//! (`sim_objects::unit_update::{anim_leaves, anim_state, anim_notice}`, entries in
//! `super::anim_leaves`), run over [`Rt`] at the `ESP` retail's
//! call gives each, the table out before and back after as for a callout;
//! their own guest calls (`1d9320`, `c7070`, `1ce180`; `10f430`'s `1cd070`,
//! `113740`, `1cc0a0`, `ba350`, `113410`) go below that frame.

use engine::animation_manager::{Channel, Manager, Update};
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::unit_update::{anim_leaves, anim_notice, anim_state};
use sim_objects::unit_update::{self, AnimHost, SeatFrame};

use super::{LABEL, UnitCalls};
use super::kernels::Rt;
use crate::callouts::Scratch;

/// The weapon refresh's tick counter, and the pointer to the zero vector.
const COUNTER: u32 = 0x0055_e70c;
const ZERO_VECTOR_PTR: u32 = 0x0046_87a4;
/// `111650`'s frame (`sub esp, 80h` and four saved registers): the stack
/// retail keeps above the arguments of its calls to `1cb710`, `1c68c0`
/// and `1c6440`. The typed manager calls take it as their `below`, so
/// their callees get the frames and stack pointers retail gives them.
pub const FRAME: u32 = 0x90;

impl UnitCalls {
    /// Guest memory for a ported callee of `111650` whose call retail
    /// makes with `pushed` bytes of arguments: the table goes out first
    /// (the caller brings it back after), and the callee's guest calls go
    /// `frame` bytes under its entry `ESP`, which is returned with it.
    fn leaf(&mut self, pushed: u32, frame: u32) -> (Rt, u32) {
        self.publish();
        let entry = self.cx.entry().esp.wrapping_sub(FRAME + pushed + 4);
        (Rt::new(&self.cx, entry.wrapping_sub(frame)), entry)
    }
}

impl AnimHost for UnitCalls {
    fn read32(&self, addr: u32) -> u32 {
        self.u32_at(addr)
    }
    fn read16(&self, addr: u32) -> u16 {
        self.u16_at(addr)
    }
    fn read8(&self, addr: u32) -> u8 {
        self.u8_at(addr)
    }
    fn tag_view<V: guest_layout::View>(&self, def: Datum) -> V {
        UnitCalls::tag_view(self, def)
    }
    fn tick_counter(&mut self) -> u32 {
        let n = self.u32_at(COUNTER).wrapping_add(1);
        self.cx
            .write(|m| m.write(COUNTER, &n.to_le_bytes()))
            .unwrap_or_else(|e| panic!("units: the tick counter does not write: {e:?}"));
        n
    }
    fn zero_vector(&self) -> [u32; 3] {
        let p = self.u32_at(ZERO_VECTOR_PTR);
        [self.u32_at(p), self.u32_at(p.wrapping_add(4)), self.u32_at(p.wrapping_add(8))]
    }

    async fn unit_animation_update_interpolators(&mut self, unit: Datum) -> bool {
        let (mut rt, _) = self.leaf(0, anim_leaves::TIMERS_FRAME);
        let any = anim_leaves::timers_tick(&mut rt, unit).await;
        self.reload();
        any != 0
    }
    async fn unit_animation_get_desired_seat(&mut self, unit: Datum, byte: u8) -> u32 {
        let (mut rt, entry) = self.leaf(4, anim_leaves::NAME_FRAME);
        let name = anim_leaves::default_name(&mut rt, Some(entry), unit, byte, 0).await;
        self.reload();
        name
    }
    async fn animation_manager_update_state_animation(&mut self, block: u32, args: [u32; 5]) {
        self.publish();
        Manager(block)
            .update(&self.cx, FRAME, Update::from(args))
            .await
            .unwrap_or_else(|e| panic!("units: animation manager {block:#x} does not update: {e:?}"));
        self.reload();
    }
    async fn unit_action_animation_event(&mut self, unit: Datum, subject: u32, count: u32, argument: u32) {
        let g = GuestCall::new(0x000e_6a20).eax(subject).esi(unit.raw()).args([count, argument]);
        self.callout("animation notice e6a20", g).await;
    }
    async fn c_1c6440(&mut self, block: u32) -> u32 {
        self.publish();
        let element = Channel(block)
            .element(&self.cx, FRAME + 4)
            .await
            .unwrap_or_else(|e| panic!("units: animation channel {block:#x} does not resolve: {e:?}"));
        self.reload();
        element.unwrap_or(0)
    }
    async fn unit_action_animation_finished(&mut self, unit: Datum, key: u32, default: Option<u32>) -> (u32, u32) {
        let s = Scratch::new(&self.cx, 16);
        let (pa, pb) = match default {
            Some(d) => {
                self.cx
                    .write(|m| m.write(s.at(0), &[d.to_le_bytes(), d.to_le_bytes()].concat()))
                    .unwrap_or_else(|e| panic!("units: the names do not write: {e:?}"));
                (s.at(0), s.at(4))
            }
            None => (0, 0),
        };
        let g = s.below(GuestCall::new(0x000e_6b00).ebx(unit.raw()).args([key, pa, pb]));
        self.callout("animation names e6b00", g).await;
        if default.is_some() { (self.u32_at(s.at(0)), self.u32_at(s.at(4))) } else { (0, 0) }
    }
    async fn object_prevent_animation_cache_access(&mut self, unit: Datum) -> bool {
        self.callout("animation test bfc90", GuestCall::new(0x000b_fc90).ecx(unit.raw())).await.eax as u8 != 0
    }
    async fn seat_frame(&mut self, unit: Datum, block: u32, seat: i32) -> Option<SeatFrame> {
        // The vector, then the local vector and the frame, as the retail
        // frame lays them out (`S+0x28`, `S+0x50`, `S+0x5c`).
        let s = Scratch::new(&self.cx, 0x70);
        self.cx
            .write(|m| m.write(s.at(0), &[0u8; 0x70]))
            .unwrap_or_else(|e| panic!("units: the seat scratch does not write: {e:?}"));
        let (vector, local, frame) = (s.at(0), s.at(0x28), s.at(0x34));
        let seat = seat as u32;
        self.callout("seat vector 1c7380", s.below(GuestCall::new(0x001c_7380).eax(block).edi(vector))).await;
        // `10eea0` and `10ee70` read the vector and its descriptor, which
        // the table does not hold: Rust, with no publish.
        let rt = Rt::new(&self.cx, self.cx.entry().esp);
        if !anim_leaves::vector_bit(&rt, seat, vector) {
            return None;
        }
        let x = anim_leaves::vector_tail(&rt, vector);
        // `1119d3`: `10ee70` is a plain `ret`, so the `push edx` (seat + 1) before it is still
        // on the stack and is `13e420`'s second argument, its bit count.
        let y = self.callout("seat 13e420", s.below(GuestCall::new(0x0013_e420).args([x, seat.wrapping_add(1)]))).await.eax;
        let g = s.below(GuestCall::new(0x000b_a160).eax(unit.raw()).args([frame]));
        self.callout("seat frame ba160", g).await;
        let g = s.below(GuestCall::new(0x001c_73a0).eax(block).esi(local).args([0, y.wrapping_sub(1)]));
        self.callout("seat local 1c73a0", g).await;
        let g = s.below(GuestCall::new(0x0014_2570).eax(local).edx(local).args([frame]));
        self.callout("seat 142570", g).await;
        let g = s.below(GuestCall::new(0x000b_8bd0).eax(unit.raw()).args([seat]));
        let p = self.callout("seat position b8bd0", g).await.eax;
        let words = |at: u32| [self.u32_at(at), self.u32_at(at.wrapping_add(4)), self.u32_at(at.wrapping_add(8))];
        Some(SeatFrame { position: words(p.wrapping_add(0x28)), local: words(local) })
    }
    async fn biped_sentinel_physics_translate_origin(&mut self, unit: Datum, vector: [u32; 3], restart: bool) {
        let s = Scratch::new(&self.cx, 16);
        let bytes: Vec<u8> = vector.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.cx
            .write(|m| m.write(s.at(0), &bytes))
            .unwrap_or_else(|e| panic!("units: the vector does not write: {e:?}"));
        let g = s.below(GuestCall::new(0x000e_5840).esi(unit.raw()).ecx(s.at(0)).args([u32::from(restart)]));
        self.callout("animation vector e5840", g).await;
    }
    async fn biped_stop_landing(&mut self, unit: Datum) {
        self.callout("animation e4300", GuestCall::new(0x000e_4300).eax(unit.raw())).await;
    }
    async fn unit_stop_custom_animation(&mut self, unit: Datum, name: u32, source: u32) {
        let call = GuestCall::new(0x0011_b710).eax(unit.raw()).ecx(source).args([name]);
        self.callout("animation name 11b710", call).await;
    }
    async fn unit_animation_get_state(&mut self, unit: Datum) -> u32 {
        self.callout("animation 10f5f0", GuestCall::new(0x0010_f5f0).eax(unit.raw())).await.eax
    }
    async fn simulation_query_object_is_predicted(&mut self, unit: Datum) -> bool {
        self.callout("animation a7670", GuestCall::new(0x000a_7670).eax(unit.raw())).await.eax as u8 != 0
    }
    async fn object_destroy(&mut self, unit: Datum) {
        self.callout("animation d6bc0", GuestCall::new(0x000d_6bc0).args([unit.raw()])).await;
    }
    async fn unit_animation_state_loops(&mut self, unit: Datum) -> u32 {
        let (mut rt, _) = self.leaf(0, anim_leaves::OVERLAY_FRAME);
        let allows = anim_leaves::overlay_allows(&mut rt, unit).await;
        self.reload();
        allows
    }
    async fn unit_is_in_entering_state(&mut self, unit: Datum, eax: u32) -> bool {
        self.callout("animation c7070", GuestCall::new(0x000c_7070).eax(eax).ecx(unit.raw())).await.eax as u8 != 0
    }
    async fn unit_animation_state_interruptable(&mut self, unit: Datum, b: u32, byte: u8) -> bool {
        let (mut rt, entry) = self.leaf(12, anim_state::FRAME);
        let eax = anim_state::name_allowed(&mut rt, Some(entry), unit, b, byte).await;
        self.reload();
        eax as u8 != 0
    }
    async fn unit_animation_set_seat_weapons_and_state(&mut self, unit: Datum, flags: u32, a: u32, b: u32, ks: [u32; 2]) -> bool {
        let (mut rt, entry) = self.leaf(28, anim_notice::FRAME);
        let eax = anim_notice::notice(&mut rt, Some(entry), flags, unit.raw(), [a, ks[0], ks[1], b, 0, 0]).await;
        self.reload();
        eax as u8 != 0
    }
    async fn animation_manager_reset_state_channels(&mut self, block: u32) {
        self.callout("animation 1ccba0", GuestCall::new(0x001c_cba0).eax(block)).await;
    }
    async fn state_channel_paused(&mut self, block: u32) -> bool {
        let (rt, _) = self.leaf(0, 0);
        let done = anim_leaves::block_done(&rt, block);
        self.reload();
        done
    }
    async fn weapon_precache_animations(&mut self, unit: Datum, weapon: Datum) {
        self.callout("animation weapon 1060a0", GuestCall::new(0x0010_60a0).eax(weapon.raw()).ecx(unit.raw())).await;
    }
    async fn animation_manager_precache_goal(&mut self, block: u32, words: [u32; 3]) {
        let g = GuestCall::new(0x001c_e180).ecx(words[1]).edx(words[2]).edi(block).args([words[0], 1, 1]);
        self.callout("animation 1ce180", g).await;
    }
    async fn animation_channel_update(&mut self, unit: Datum, channel: u32, block: u32, k: u32) {
        self.publish();
        Channel(channel)
            .tick(&self.cx, FRAME, block, k, unit.raw())
            .await
            .unwrap_or_else(|e| panic!("units: animation channel {channel:#x} does not tick: {e:?}"));
        self.reload();
    }
    async fn animation_channel_reset(&mut self, channel: u32) {
        // The channel lies in the unit's body, which the table holds: the
        // table goes out first and comes back after, as for a callout.
        // Written past the table, the reset would be lost to the next
        // scatter of a dirty body and the kernel would read the old channel.
        self.publish();
        self.cx
            .write(|memory| Channel(channel).reset(memory))
            .unwrap_or_else(|e| panic!("units: animation channel {channel:#x} does not reset: {e:?}"));
        self.reload();
    }
    async fn unit_animation_locate_constant_overlay(&mut self, unit: Datum) {
        self.callout("animation 114330", GuestCall::new(0x0011_4330).eax(unit.raw())).await;
    }
    async fn unit_animation_action_loops(&mut self, unit: Datum) -> bool {
        let (rt, _) = self.leaf(0, 0);
        let named = anim_leaves::channel_name_test(&rt, unit);
        self.reload();
        named
    }
    async fn object_start_interpolation(&mut self, unit: Datum, k: u32) {
        self.callout("animation ba350", GuestCall::new(0x000b_a350).esi(unit.raw()).args([k])).await;
    }
    async fn unit_update_lipsync_state(&mut self, unit: Datum) -> bool {
        let (mut rt, _) = self.leaf(0, 0);
        let held = anim_leaves::scales_step(&mut rt, unit);
        self.reload();
        held
    }
    async fn unit_update_emotional_state(&mut self, unit: Datum) -> bool {
        let (mut rt, _) = self.leaf(0, 0);
        let more = anim_leaves::weights_blend(&mut rt, unit);
        self.reload();
        more
    }
}

/// `111650 (unit: stack 0, request: stack 1) -> al`; `ret 8`.
pub async fn entry(cx: Cx) -> EntryResult {
    let (unit, request) = (Datum(cx.arg(0)?), cx.arg(1)?);
    let mut host = UnitCalls::new(cx, unit);
    let did = unit_update::animation_state(&mut host, unit, request).await;
    host.finish();
    Ok(Ret::new(u32::from(did), 8))
}

/// The guest functions the entry calls out to, and the callback it hands
/// the animation prepare. Declared so the lift keeps them
/// (docs/recompiler/emit/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[
    engine::animation_manager::BEGIN_BLEND,
    engine::animation_manager::BLEND_FLAGS,
    engine::animation_manager::RESOLVE_ELEMENT,
    engine::animation_manager::PRELOAD,
    0x000e_6a20,
    0x000e_6b00,
    0x000b_fc90,
    0x001c_7380,
    0x0013_e420,
    0x000b_a160,
    0x001c_73a0,
    0x0014_2570,
    0x000b_8bd0,
    0x000e_5840,
    0x000e_4300,
    0x0011_b710,
    0x0010_f5f0,
    0x000a_7670,
    0x000d_6bc0,
    0x000c_7070,
    0x001c_cba0,
    0x0010_60a0,
    0x001c_e180,
    engine::animation_manager::DISPATCH_EVENTS,
    engine::animation_manager::CHANNEL_EVENT_MASK,
    engine::animation_manager::REMAP_CLIP,
    0x0011_4330,
    0x000b_a350,
    0x000b_f600,
];

pub(super) fn install(b: &mut Builder) {
    b.calls_guest_slice(GUEST_CALLS);
    b.raw().implement_async(&points::UNIT_ANIMATION_STATE, LABEL, |cx| -> EntryFuture { Box::pin(entry(cx)) }).replaces_guest();
}
