//! `e18d0 (eax object; stack: push)`, `ret 4`: the biped's state fallback
//! (the state 3 step's other states), as a kernel over a [`Callout`] host,
//! transcribed from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Biped leaves").
//!
//! The notice `10f430`, the clearance `df5f0` and the normalise `30bf0`
//! run as Rust (`unit_update::anim_notice`, [`super::clearance`],
//! `unit_update::fx::normalise_framed`), each under the frame retail's
//! call leaves: its arguments, return address and pushes written as
//! retail writes them ([`crate::callout::inline_frame`]; for `30bf0` its
//! return address and the stored length over its `push ecx`), so the
//! notice's guest calls sit at `E-5c` and the clearance's at `E-44`, as
//! retail's do. Every other callee is a guest call at retail's `ESP` and
//! registers.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::clearance::clearance;
use crate::callout::{Callout, inline_frame};
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::{BipedPart, tail};
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::unit_update::anim_notice::notice;
use crate::unit_update::fx::normalise_framed;

/// `e18d0`'s frame (`sub esp, 1ch` and three pushes): `S`, the `ESP` of
/// its calls, is the entry `ESP` less this.
pub const FRAME: u32 = 0x28;

/// The image's words and the guest callees, by address.
/// The guest functions.
pub mod callee {
    /// `bfa40 (eax object; 0)`, `ret 4`: the pose unwake.
    pub const UNWAKE: u32 = 0x000b_fa40;
    /// `ba350 (esi object; rate)`, `ret 4`.
    pub const RATE: u32 = 0x000b_a350;
    /// `b9b90 (dl 0; object)`, `ret 4`: with `dl` 0 clears the object's `+c1` bit 0 (the early-mover latch) and re-files it.
    pub const UNLATCH: u32 = 0x000b_9b90;
    /// `1c3770 (object, 0)`, `ret 8`.
    pub const REQUEST: u32 = 0x001c_3770;
    /// `c5460 (object, -1, 0, 0, 0, push, 0)`, `ret 0x1c`.
    pub const PUSH: u32 = 0x000c_5460;
    /// `ba1d0 (eax object, ecx linear; angular)`, `ret 4`.
    pub const VELOCITY: u32 = 0x000b_a1d0;
    /// `b75a0 (eax 0, ecx vector, edx [4687b0]; object, 0, 0)`, `ret 0xc`.
    pub const BLOCK_VECTOR: u32 = 0x000b_75a0;
}

/// The guest globals and image constants.
pub mod global {
    /// The rate `ba350` sets (`3e88b439`).
    pub const RATE_WORD: u32 = 0x3e88_b439;
    /// The half, the speed floor, the normalise's floor and the zero.
    pub const HALF: u32 = 0x0045_dc0c;
    pub const FLOOR: u32 = 0x0045_e230;
    pub const SMALL: u32 = 0x0045_dbdc;
    pub const ZERO: u32 = 0x0045_dbd8;
    /// `[4687b0]`, `b75a0`'s `edx`.
    pub const BLOCK_VECTOR_ARG: u32 = 0x0046_87b0;
    /// The game globals (`[4e6948]`, the counter at `+1130`).
    pub const GAME_GLOBALS: u32 = 0x004e_6948;
}

const PROBE: u32 = 0x0700_0101;

guest_layout::layout! {
    /// `e18d0`'s frame at `S`.
    pub struct Frame: 0x28 {
        /// The clearance's height.
        HEIGHT height @ 0x0c: f32,
        /// The body's velocity `ba1d0` answers.
        VELOCITY velocity @ 0x10: [f32; 3],
        /// The clearance's position, then the velocity's level part, normalised.
        LEVEL level @ 0x1c: [u32; 3],
    }
}

guest_layout::layout! {
    /// The game globals `[4e6948]` points at.
    pub struct Globals: 0x1134 {
        /// A counter `e18d0` counts down when the state byte was 1.
        COUNTER counter @ 0x1130: u32,
    }
}

/// `e18d0`. `e` is the entry `ESP`; `ebx` the entry's (its low byte becomes
/// whether the state byte `+34b` was 1) and `ebp` the entry's, which the
/// notice and the clearance push. Answers `eax`, which no caller
/// reads.
///
/// With bit 29 of `+4` (the pose awake) and a parent (`+112`), `bfa40`
/// unwakes the pose and the bit clears; either way `ba350` sets the rate
/// and the notice plays `d000042`. The state byte and the low three bits
/// of `+349` clear, then `b9b90` and `1c3770`. With `push` set and the
/// state byte set again, the clearance's radius (over `push` at `E+4`)
/// and half of it go to `c5460`, and a velocity (`ba1d0`) whose square
/// length passes `[45e230]` and whose level length compares unequal or
/// unordered to `[45dbd8]` goes to `b75a0`. A state byte that was 1 counts down
/// the globals' `+1130`.
pub async fn fallback<H: Callout>(h: &mut H, e: u32, object: u32, push: u32, ebx: u32, ebp: u32) -> u32 {
    let mut s = Sse::new();
    let s_at = e.wrapping_sub(FRAME);
    let at = |off: u32| s_at.wrapping_add(off);
    let body = h.body(Datum(object));
    let was_one = h.field(kind_part(body), BipedPart::STATE3_FLAG) == 1;
    let ebx = (ebx & !0xff) | u32::from(was_one);
    let mut eax;
    if (h.field(body, ObjectCore::BODY_FLAGS) >> 29) & 1 != 0 {
        if object != u32::MAX && h.field(body, tail::NODE_WORD) != 0xffff {
            if (h.field(body, ObjectCore::BODY_FLAGS) >> 29) & 1 != 0 {
                let g = GuestCall::new(callee::UNWAKE).eax(object).ebx(ebx).esi(object).edi(body).args([0]);
                h.call("biped fallback unwake bfa40", g).await;
            }
            let flags = h.field(body, ObjectCore::BODY_FLAGS);
            h.set_field(body, ObjectCore::BODY_FLAGS, flags & 0xdfff_ffff);
        }
        let g = GuestCall::new(callee::RATE).ebx(ebx).esi(object).edi(body).args([global::RATE_WORD]);
        h.call("biped fallback rate ba350", g).await;
        // `call 10f430` at `e1955`: its `push ecx` (overwritten by the
        // notice before any call reads it), `ebx`, `ebp`, `esi`, `edi`.
        let call_args = [PROBE, PROBE, PROBE, 0x0d00_0042, 0, 0];
        let entry = inline_frame(h, at(0), 0x000e_195a, &[&[object][..], &call_args[..]].concat(), 0, &[0, ebx, ebp, object, body]);
        notice(h, Some(entry), 0x210, object, call_args).await;
        h.place(at(0));
    }
    h.set_field(kind_part(body), BipedPart::STATE3_FLAG, 0);
    let b = h.field(kind_part(body), BipedPart::MARKS);
    h.set_field(kind_part(body), BipedPart::MARKS, b & 0xf8);
    let g = GuestCall::new(callee::UNLATCH).edx(0).ebx(ebx).esi(object).edi(body).args([object]);
    h.call("biped fallback b9b90", g).await;
    let g = GuestCall::new(callee::REQUEST).ebx(ebx).esi(object).edi(body).args([object, 0]);
    eax = h.call("biped fallback 1c3770", g).await.eax;
    if push as u8 != 0 && h.field(kind_part(body), BipedPart::STATE3_FLAG) != 0 {
        // `df5f0`: the position at `S+1c`, the height at `S+c`, the radius
        // over `push` at `E+4`.
        // `call df5f0` at `e19a2`: `ebx`, `ebp`, `esi`, `edi` pushed.
        let entry = inline_frame(h, at(0), 0x000e_19a7, &[Frame::HEIGHT.at(s_at), e.wrapping_add(4)], 0, &[ebx, ebp, object, body]);
        clearance(h, Some(entry), object, Frame::LEVEL.at(s_at), Frame::HEIGHT.at(s_at), e.wrapping_add(4)).await;
        h.place(at(0));
        let half = s.mul(h.f32_at(e.wrapping_add(4)), h.f32_at(global::HALF));
        let g = GuestCall::new(callee::PUSH).ebx(ebx).esi(object).edi(body).args([object, u32::MAX, 0, 0, 0, half.to_bits(), 0]);
        h.call("biped fallback c5460", g).await;
        let g = GuestCall::new(callee::VELOCITY).eax(object).ecx(Frame::VELOCITY.at(s_at)).ebx(ebx).esi(object).edi(body).args([0]);
        eax = h.call("biped fallback velocity ba1d0", g).await.eax;
        let v = [0, 1, 2].map(|i| h.element(s_at, Frame::VELOCITY, i));
        let sum = s.mul(v[2], v[2]);
        let term = s.mul(v[0], v[0]);
        let sum = s.add(sum, term);
        let term = s.mul(v[1], v[1]);
        let sum = s.add(sum, term);
        if s.above(sum, h.f32_at(global::FLOOR)) {
            // The level part copied to `S+1c` and normalised in place (a
            // short one stays as copied, and `xmm0` is 0).
            let (unit, len, stored) = normalise_framed([v[0], v[1], 0.0], h.f32_at(global::SMALL));
            // `call 30bf0` at `e1a35`: its return address, and its `push ecx`
            // the length stores over.
            h.write_u32(at(0).wrapping_sub(4), 0x000e_1a3a);
            h.write_u32(at(0).wrapping_sub(8), stored.to_bits());
            for (i, w) in unit.iter().enumerate() {
                h.set_element(s_at, Frame::LEVEL, i as u32, w.to_bits());
            }
            eax = Frame::LEVEL.at(s_at);
            // e1a45: JNP skips b75a0 on ordered equality after LAHF and
            // TEST AH,44h. Unordered and nonzero lengths take the call.
            if s.differs(len, h.f32_at(global::ZERO)) {
                let g = GuestCall::new(callee::BLOCK_VECTOR)
                    .eax(0)
                    .ecx(Frame::LEVEL.at(s_at))
                    .edx(h.read_u32(global::BLOCK_VECTOR_ARG))
                    .ebx(ebx)
                    .esi(object)
                    .edi(body)
                    .args([object, 0, 0]);
                eax = h.call("biped fallback b75a0", g).await.eax;
            }
        }
    }
    if was_one {
        let globals = h.read_u32(global::GAME_GLOBALS);
        let n = h.field(globals, Globals::COUNTER);
        h.set_field(globals, Globals::COUNTER, n.wrapping_sub(1));
        eax = globals;
    }
    eax
}
