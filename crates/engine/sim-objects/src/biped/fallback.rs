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
use crate::sse::Sse;
use crate::unit_update::anim_notice::notice;
use crate::unit_update::fx::normalise_framed;

/// `e18d0`'s frame (`sub esp, 1ch` and three pushes): `S`, the `ESP` of
/// its calls, is the entry `ESP` less this.
pub const FRAME: u32 = 0x28;

/// The image's words and the guest callees, by address.
pub mod addr {
    /// `bfa40 (eax object; 0)`, `ret 4`: the pose unwake.
    pub const UNWAKE: u32 = 0x000b_fa40;
    /// `ba350 (esi object; rate)`, `ret 4`.
    pub const RATE: u32 = 0x000b_a350;
    /// `b9b90 (dl 0; object)`, `ret 4`.
    pub const B9B90: u32 = 0x000b_9b90;
    /// `1c3770 (object, 0)`, `ret 8`.
    pub const C3770: u32 = 0x001c_3770;
    /// `c5460 (object, -1, 0, 0, 0, push, 0)`, `ret 0x1c`.
    pub const C5460: u32 = 0x000c_5460;
    /// `ba1d0 (eax object, ecx linear; angular)`, `ret 4`.
    pub const VELOCITY: u32 = 0x000b_a1d0;
    /// `b75a0 (eax 0, ecx vector, edx [4687b0]; object, 0, 0)`, `ret 0xc`.
    pub const B75A0: u32 = 0x000b_75a0;
    /// The rate `ba350` sets (`3e88b439`).
    pub const RATE_WORD: u32 = 0x3e88_b439;
    /// The half, the speed floor, the normalise's floor and the zero.
    pub const HALF: u32 = 0x0045_dc0c;
    pub const FLOOR: u32 = 0x0045_e230;
    pub const SMALL: u32 = 0x0045_dbdc;
    pub const ZERO: u32 = 0x0045_dbd8;
    /// `[4687b0]`, `b75a0`'s `edx`.
    pub const B75A0_EDX: u32 = 0x0046_87b0;
    /// The game globals (`[4e6948]`, the counter at `+1130`).
    pub const GAME_GLOBALS: u32 = 0x004e_6948;
}

const PROBE: u32 = 0x0700_0101;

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
/// length passes `[45e230]` and whose level part normalises to a length of
/// exactly `[45dbd8]` goes to `b75a0`. A state byte that was 1 counts down
/// the globals' `+1130`.
pub async fn fallback<H: Callout>(h: &mut H, e: u32, object: u32, push: u32, ebx: u32, ebp: u32) -> u32 {
    let mut s = Sse::new();
    let at = |off: u32| e.wrapping_sub(FRAME).wrapping_add(off);
    let body = h.body(Datum(object));
    let was_one = h.read_u8(body.wrapping_add(0x34b)) == 1;
    let ebx = (ebx & !0xff) | u32::from(was_one);
    let mut eax;
    if (h.read_u32(body.wrapping_add(4)) >> 29) & 1 != 0 {
        if object != u32::MAX && h.read_u16(body.wrapping_add(0x112)) != 0xffff {
            if (h.read_u32(body.wrapping_add(4)) >> 29) & 1 != 0 {
                let g = GuestCall::new(addr::UNWAKE).eax(object).ebx(ebx).esi(object).edi(body).args([0]);
                h.call("biped fallback unwake bfa40", g).await;
            }
            let flags = h.read_u32(body.wrapping_add(4));
            h.write_u32(body.wrapping_add(4), flags & 0xdfff_ffff);
        }
        let g = GuestCall::new(addr::RATE).ebx(ebx).esi(object).edi(body).args([addr::RATE_WORD]);
        h.call("biped fallback rate ba350", g).await;
        // `call 10f430` at `e1955`: its `push ecx` (overwritten by the
        // notice before any call reads it), `ebx`, `ebp`, `esi`, `edi`.
        let call_args = [PROBE, PROBE, PROBE, 0x0d00_0042, 0, 0];
        let entry = inline_frame(h, at(0), 0x000e_195a, &[&[object][..], &call_args[..]].concat(), 0, &[0, ebx, ebp, object, body]);
        notice(h, Some(entry), 0x210, object, call_args).await;
        h.place(at(0));
    }
    h.write_u8(body.wrapping_add(0x34b), 0);
    let b = h.read_u8(body.wrapping_add(0x349));
    h.write_u8(body.wrapping_add(0x349), b & 0xf8);
    let g = GuestCall::new(addr::B9B90).edx(0).ebx(ebx).esi(object).edi(body).args([object]);
    h.call("biped fallback b9b90", g).await;
    let g = GuestCall::new(addr::C3770).ebx(ebx).esi(object).edi(body).args([object, 0]);
    eax = h.call("biped fallback 1c3770", g).await.eax;
    if push as u8 != 0 && h.read_u8(body.wrapping_add(0x34b)) != 0 {
        // `df5f0`: the position at `S+1c`, the height at `S+c`, the radius
        // over `push` at `E+4`.
        // `call df5f0` at `e19a2`: `ebx`, `ebp`, `esi`, `edi` pushed.
        let entry = inline_frame(h, at(0), 0x000e_19a7, &[at(0xc), e.wrapping_add(4)], 0, &[ebx, ebp, object, body]);
        clearance(h, Some(entry), object, at(0x1c), at(0xc), e.wrapping_add(4)).await;
        h.place(at(0));
        let half = s.mul(h.f32_at(e.wrapping_add(4)), h.f32_at(addr::HALF));
        let g = GuestCall::new(addr::C5460).ebx(ebx).esi(object).edi(body).args([object, u32::MAX, 0, 0, 0, half.to_bits(), 0]);
        h.call("biped fallback c5460", g).await;
        let g = GuestCall::new(addr::VELOCITY).eax(object).ecx(at(0x10)).ebx(ebx).esi(object).edi(body).args([0]);
        eax = h.call("biped fallback velocity ba1d0", g).await.eax;
        let v = [h.f32_at(at(0x10)), h.f32_at(at(0x14)), h.f32_at(at(0x18))];
        let sum = s.mul(v[2], v[2]);
        let term = s.mul(v[0], v[0]);
        let sum = s.add(sum, term);
        let term = s.mul(v[1], v[1]);
        let sum = s.add(sum, term);
        if s.above(sum, h.f32_at(addr::FLOOR)) {
            // The level part copied to `S+1c` and normalised in place (a
            // short one stays as copied, and `xmm0` is 0).
            let (unit, len, stored) = normalise_framed([v[0], v[1], 0.0], h.f32_at(addr::SMALL));
            // `call 30bf0` at `e1a35`: its return address, and its `push ecx`
            // the length stores over.
            h.write_u32(at(0).wrapping_sub(4), 0x000e_1a3a);
            h.write_u32(at(0).wrapping_sub(8), stored.to_bits());
            for (i, w) in unit.iter().enumerate() {
                h.write_u32(at(0x1c + 4 * i as u32), w.to_bits());
            }
            eax = at(0x1c);
            if len == h.f32_at(addr::ZERO) {
                let g = GuestCall::new(addr::B75A0)
                    .eax(0)
                    .ecx(at(0x1c))
                    .edx(h.read_u32(addr::B75A0_EDX))
                    .ebx(ebx)
                    .esi(object)
                    .edi(body)
                    .args([object, 0, 0]);
                eax = h.call("biped fallback b75a0", g).await.eax;
            }
        }
    }
    if was_one {
        let globals = h.read_u32(addr::GAME_GLOBALS);
        let n = h.read_u32(globals.wrapping_add(0x1130));
        h.write_u32(globals.wrapping_add(0x1130), n.wrapping_sub(1));
        eax = globals;
    }
    eax
}
