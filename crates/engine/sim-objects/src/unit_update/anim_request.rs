//! `10ff40 (ecx slot; stack: unit, a, b, out, c, d) -> al`, `ret 0x18`:
//! the unit's request of the animation slot `k` (`ecx`, below 8), as a
//! kernel over a [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit animation
//! requests"). `C` is the unit's channels block (body plus the word at
//! `+33e`), `A` its animation block (body plus the word at `+12a`), `D` its
//! definition.
//!
//! The slot picks three words from the image's tables: a name
//! (`[440918+4k]`), a channel name (`[440938+4k]`) and an index into the
//! request names (`[4408f8+4k]`, `[46fc30+4i]`). Its one caller is the
//! lifted `c98a0`, which reads `al`.
//!
//! `1103a0` and `10f430` run as their kernels
//! ([`super::anim_state::name_allowed`], [`super::anim_notice::notice`])
//! at retail's depth: the call's arguments, return address and the
//! callee's pushes are written as retail writes them
//! ([`crate::callout::inline_frame`]), so their guest calls sit where
//! retail's do. Every other callee is a guest
//! call at retail's `ESP` and registers. Floats are retail's scalar SSE.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use sim_tags::generated::layout::Unit;

use super::anim_leaves::{AnimationChannel, Channels, anim_block, channels};
use super::anim_state::name_allowed;
use crate::callout::{Callout, inline_frame};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::scenery::{AnimationBlock, block_tail};
use crate::unit_part::UnitPart;
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// `10ff40`'s frame (`sub esp, 38h` and four pushes): `S`, the `ESP` of
/// its calls, is the entry `ESP` less this.
pub const FRAME: u32 = 0x48;

/// The image's words, by address.
/// The guest functions.
pub mod callee {
    /// `c8fc0 (ecx unit) -> eax`.
    pub const UNIT_C8FC0: u32 = 0x000c_8fc0;
    /// `e70b0 (ecx unit, eax out)`: the word `+36` of the unit's block
    /// `+346` into `[eax]`.
    pub const UNIT_E70B0: u32 = 0x000e_70b0;
    /// `e4050 (eax unit) -> al`.
    pub const LANDING_TEST: u32 = 0x000e_4050;
    /// `1c6390 (ecx channel, eax out)`: the channel's `0x20` bytes copied.
    pub const CHANNEL_COPY: u32 = 0x001c_6390;
    /// `1cbb50 (eax, ebx name, esi block, edi body; six words) -> al`,
    /// `ret 0x18`.
    pub const CHANNEL_START: u32 = 0x001c_bb50;
    /// `1cbcb0 (eax, ecx, edx; block, name, a) -> al`, `ret 0xc`.
    pub const BLOCK_START: u32 = 0x001c_bcb0;
    /// `1dbc80 (eax name, ebx passed on; graph, out, three words, 0, 0, 0)`,
    /// `ret 0x20`: the graph's entry for a name.
    pub const GRAPH_FIND: u32 = 0x001d_bc80;
    /// `1cb410 (eax block, ebx flags; channel, entry, name, -1, -1, 1) -> al`,
    /// `ret 0x18`.
    pub const CHANNEL_RESTART: u32 = 0x001c_b410;
}

/// The guest globals and image constants.
pub mod global {
    /// The slot's name, channel name and request index tables.
    pub const SLOT_NAME: u32 = 0x0044_0918;
    pub const SLOT_CHANNEL: u32 = 0x0044_0938;
    pub const SLOT_INDEX: u32 = 0x0044_08f8;
    /// The request names, by index.
    pub const REQUEST_NAMES: u32 = 0x0046_fc30;
    /// The channel rate's scale.
    pub const RATE_SCALE: u32 = 0x0045_dc6c;
    /// The tag entries' pointer, which `114330` leaves in `ecx`.
    pub const TAG_ENTRIES: u32 = 0x004e_3b44;
}

/// The name the request word `600008c` is a step of, and its step
/// (`600008e` likewise).
const STEP_A: (u32, u32) = (0x0600_008c, 0x0600_008b);
const STEP_B: (u32, u32) = (0x0600_008e, 0x0600_008d);
/// The notice's probe name.
const PROBE: u32 = 0x0700_0101;

/// `10ff40`. `e` is the entry `ESP`; `args` the six stack words (`args[3]`
/// the byte out, written 0 first and 1 on a start).
///
/// With a slot name, a slot below 3 asks whether the request is held: not
/// when the overlay `A+7c` is `600008c` and the block's live rate
/// (`A+1c` scaled, 0 without a live block) exceeds `D+110`; else when
/// `1103a0` refuses, or `c8fc0` answers, or the unit's word from `e70b0`
/// is not 0, or the object is a biped (type 0) whose `e4050` answers. With
/// a request name, the block's channel is copied and `1cbb50` asked to
/// start it; a start it refuses, or a held request, steps the names `600008c` and
/// `600008e` and drops the slot name, others answer the notice's byte at
/// once. Then, with bit 7 of `C+0` and the channel `C+dc` live, a rate of
/// it above `D+108` keeps going, else the answer is the notice's byte.
/// The slot name, when left, goes to `10f430`, whose `al` is the notice's
/// byte; the request name then starts on `C+dc` (`1cbb50`, setting bit 7
/// of `C+0`) or on the block (`1cbcb0`), and a start answers 1.
pub async fn slot_request<H: Callout>(h: &mut H, e: u32, k: u32, args: [u32; 6]) -> u8 {
    let mut s = Sse::new();
    let unit = args[0];
    let at = |off: u32| e.wrapping_sub(FRAME).wrapping_add(off);
    let header = h.header(Datum(unit));
    let body = h.read_u32(header.wrapping_add(8));
    let def = h.definition(h.read_u32(body));
    let c = channels(h, body);
    let a = anim_block(h, body);
    h.write_u8(args[3], 0);
    let ki = k.wrapping_mul(4);
    let mut name = h.read_u32(global::SLOT_NAME.wrapping_add(ki));
    let channel_name = h.read_u32(global::SLOT_CHANNEL.wrapping_add(ki));
    let index = h.read_u32(global::SLOT_INDEX.wrapping_add(ki));
    let mut request = if index == NONE { NONE } else { h.read_u32(global::REQUEST_NAMES.wrapping_add(index.wrapping_mul(4))) };
    let mut notice = 0u8;
    let mut held = false;
    // `[S+14]`: the channel `C+dc` once the second test has looked at it.
    let mut live = 0u32;
    let mut second = name == NONE;
    if !second {
        if (k as i32) < 3 {
            let mut busy = false;
            if h.field(a, block_tail::OVERLAY_NAME) == 0x0600_008c {
                let rate = if h.field(a, AnimationChannel::TAG) != NONE && h.field(a, AnimationChannel::INDEX) != 0xffff {
                    s.mul(h.field(a, AnimationChannel::RATE), h.f32_at(global::RATE_SCALE))
                } else {
                    0.0
                };
                busy = s.above(rate, h.field(def, Unit::HARD_PING_INTERRUPT_TIME));
            }
            if !busy {
                held = request_held(h, e.wrapping_sub(FRAME), [request, a, body], unit, header, name, at(0x12)).await;
            }
        }
        // `110099`: a start the copied channel refuses steps the name, as a
        // held request does; one it takes goes on to the notice.
        let mut refused = false;
        if request != NONE {
            let g = GuestCall::new(callee::CHANNEL_COPY).eax(at(0x28)).ecx(a);
            h.call("unit request copy 1c6390", g).await;
            let g = GuestCall::new(callee::CHANNEL_START).eax(args[1]).ebx(request).esi(a).edi(body).args([
                at(0x28),
                request,
                args[1],
                args[2],
                0,
                0,
            ]);
            refused = h.call("unit request start 1cbb50", g).await.eax as u8 == 0;
        }
        if refused || held {
            request = match request {
                r if r == STEP_A.0 => STEP_A.1,
                r if r == STEP_B.0 => STEP_B.1,
                _ => return notice,
            };
            name = NONE;
            second = true;
        }
    }
    if second {
        live = Channels::ACTION.at(c);
        if h.field(c, Channels::FLAGS) >> 7 & 1 != 0
            && h.field(live, AnimationChannel::TAG) != NONE
            && h.field(live, AnimationChannel::INDEX) != 0xffff
        {
            let rate = s.mul(h.field(live, AnimationChannel::RATE), h.f32_at(global::RATE_SCALE));
            if s.at_least(h.field(def, Unit::MINOR_HIT_INTERRUPT_TIME), rate) {
                return notice;
            }
        }
    }
    if name != NONE {
        let flags = if request == NONE { 2 } else { 0xe };
        let parent_free = h.field(body, ObjectCore::PARENT).0 == NONE || h.field(kind_part(body), UnitPart::SEAT) == -1;
        let block_name = if parent_free && channel_name != NONE { channel_name } else { PROBE };
        let call_args = [block_name, PROBE, PROBE, name, 0, 0];
        // `call 10f430` at `110166`: its `push ecx` (the unit), `ebx`, `ebp`
        // (the slot name), `esi`, `edi`.
        let entry = inline_frame(h, at(0), 0x0011_016b, &[&[unit][..], &call_args[..]].concat(), 0, &[unit, request, name, a, body]);
        notice = super::anim_notice::notice(h, Some(entry), flags, unit, call_args).await as u8;
        h.place(at(0));
    }
    if request == NONE {
        return notice;
    }
    let started = if live != 0 {
        let g = GuestCall::new(callee::CHANNEL_START).eax(live).ebx(request).esi(a).edi(body).args([
            live, request, args[1], args[2], args[4], args[5],
        ]);
        let started = h.call("unit request start 1cbb50", g).await.eax as u8 != 0;
        if started {
            let b = h.read_u8(c);
            h.write_u8(c, b | 0x80);
        }
        started
    } else {
        let g = GuestCall::new(callee::BLOCK_START)
            .eax(args[5])
            .ecx(args[4])
            .edx(args[2])
            .ebx(request)
            .esi(a)
            .edi(body)
            .args([a, request, args[1]]);
        h.call("unit request block 1cbcb0", g).await.eax as u8 != 0
    };
    if !started {
        return notice;
    }
    h.write_u8(args[3], 1);
    1
}

/// The test at `11001d`: whether the slot's request is held. `s` is the
/// frame's `ESP` (`S`), `regs` the `ebx`, `esi` and `edi` `1103a0` pushes;
/// `word` is the frame word `S+12` `e70b0` writes.
async fn request_held<H: Callout>(h: &mut H, s: u32, regs: [u32; 3], unit: u32, header: u32, name: u32, word: u32) -> bool {
    let [request, a, body] = regs;
    // `call 1103a0` at `110025`: its `sub esp, 0ch`, then `ebx`, `ebp`
    // (the unit's index times 12), `esi`, `edi`.
    let entry = inline_frame(h, s, 0x0011_002a, &[unit, name, 1], 0xc, &[request, (unit & 0xffff).wrapping_mul(12), a, body]);
    let allowed = name_allowed(h, Some(entry), Datum(unit), name, 1).await as u8;
    h.place(s);
    if allowed == 0 {
        return true;
    }
    if h.call("unit request c8fc0", GuestCall::new(callee::UNIT_C8FC0).ecx(unit)).await.eax != 0 {
        return true;
    }
    h.call("unit request e70b0", GuestCall::new(callee::UNIT_E70B0).eax(word).ecx(unit)).await;
    if h.read_u16(word) != 0 {
        return true;
    }
    if h.read_u8(header.wrapping_add(3)) != 0 {
        return false;
    }
    h.call("unit request e4050", GuestCall::new(callee::LANDING_TEST).eax(unit)).await.eax as u8 != 0
}

/// `114330`'s frame (`push ecx` and two pushes): its calls are made at the
/// entry `ESP` less this, and the graph's answer lands in the kept word at
/// `E-4`.
pub const RESTART_FRAME: u32 = 0xc;

/// The name `114330` looks up and restarts.
const RESTART_NAME: u32 = 0x1000_0551;

/// `114330 (eax unit)`, no answer read: with the animation block's graph
/// `A+68` set, `1dbc80` looks up `10000551` (with `A+70`, `A+74`, `A+78`)
/// into the kept word `E-4`; a found entry (its high word not `ffff`) is
/// started on the channels block's channel `C+dc` (`1cb410`, `ebx` `803f`),
/// and a start clears bit 7 of `C+0`. `e` is the entry `ESP`; `ebx` the
/// entry's, which `1dbc80` passes on; `ecx` the entry's, which retail
/// pushes as the kept word.
pub async fn channel_restart<H: Callout>(h: &mut H, e: u32, unit: Datum, ecx: u32, ebx: u32) {
    // `push ecx`: the kept word starts as the entry's `ecx`.
    h.write_u32(e.wrapping_sub(4), ecx);
    let body = h.body(unit);
    let a = anim_block(h, body);
    let c = channels(h, body);
    let graph = h.field(a, AnimationBlock::STATE);
    if graph == NONE {
        return;
    }
    let kept = e.wrapping_sub(4);
    let (x, y) = (h.read_u32(a.wrapping_add(0x74)), h.read_u32(a.wrapping_add(0x78)));
    let w = h.field(a, block_tail::STATE_NAME);
    let g = GuestCall::new(callee::GRAPH_FIND)
        .eax(RESTART_NAME)
        .ecx(h.read_u32(global::TAG_ENTRIES))
        .edx(h.definition(graph))
        .ebx(ebx)
        .esi(a)
        .edi(c)
        .args([h.definition(graph), kept, w, x, y, 0, 0, 0]);
    h.call("unit restart 1dbc80", g).await;
    if h.read_u16(kept.wrapping_add(2)) == 0xffff {
        return;
    }
    let found = h.read_u32(kept);
    let g = GuestCall::new(callee::CHANNEL_RESTART)
        .eax(a)
        .ecx(Channels::ACTION.at(c))
        .ebx(0x803f)
        .esi(a)
        .edi(c)
        .args([Channels::ACTION.at(c), found, RESTART_NAME, NONE, NONE, 1]);
    if h.call("unit restart 1cb410", g).await.eax as u8 != 0 {
        let b = h.field(c, Channels::FLAGS);
        h.set_field(c, Channels::FLAGS, b & 0x7f);
    }
}

#[cfg(test)]
mod tests {
    use guest_layout::entry::Regs;

    use super::*;
    use crate::damage::guest::GuestMem;
    use crate::damage::guest::fake::{Mem, delegate_guest_mem};
    use crate::lights::block_on;

    /// Answers `1cbb50` with `start` and `1cbcb0` with 1; every other call
    /// with 0. Logs each call's target.
    struct S {
        m: Mem,
        start: u32,
        calls: Vec<u32>,
    }

    delegate_guest_mem!(S, m);

    impl Callout for S {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            self.calls.push(c.target);
            let eax = match c.target {
                callee::CHANNEL_START => self.start,
                callee::BLOCK_START => 1,
                _ => 0,
            };
            Regs { eax, ..Regs::default() }
        }
    }

    /// Slot 3 (no hold test) with a slot name and a request name that is
    /// not one of the stepped pair.
    fn slot_three(start: u32) -> (S, [u32; 6]) {
        let mut m = Mem::new();
        let unit = m.object(1, 1, 0x1234_0005);
        let body = Mem::slot_body(1);
        m.write_u16(body + 0x12a, 0x100);
        m.write_u16(body + 0x33e, 0x200);
        m.write_u32(global::SLOT_NAME + 12, 0x0a00_0001);
        m.write_u32(global::SLOT_CHANNEL + 12, NONE);
        m.write_u32(global::SLOT_INDEX + 12, 0);
        m.write_u32(global::REQUEST_NAMES, 0x0500_0002);
        let out = 0x8000;
        m.write_u8(out, 0x5a);
        (S { m, start, calls: Vec::new() }, [unit.raw(), 0, 0, out, 0, 0])
    }

    /// `110099`: a request the copied channel takes goes on to the notice
    /// and starts on the block; one it refuses (and not of the stepped
    /// pair) answers the notice's byte at once. Retail's `je` on `al` 0 is
    /// the step, not the start.
    #[test]
    fn a_request_the_copied_channel_takes_starts_and_one_it_refuses_does_not() {
        let (mut s, args) = slot_three(1);
        let al = block_on(slot_request(&mut s, 0x9_0000, 3, args));
        assert_eq!(al, 1);
        assert_eq!(s.m.read_u8(args[3]), 1);
        assert!(s.calls.contains(&crate::unit_update::anim_notice::callee::START), "the notice ran: {:x?}", s.calls);
        assert_eq!(s.calls.last(), Some(&callee::BLOCK_START));

        let (mut s, args) = slot_three(0);
        let al = block_on(slot_request(&mut s, 0x9_0000, 3, args));
        assert_eq!(al, 0);
        assert_eq!(s.m.read_u8(args[3]), 0);
        assert_eq!(s.calls, [callee::CHANNEL_COPY, callee::CHANNEL_START]);
    }
}
