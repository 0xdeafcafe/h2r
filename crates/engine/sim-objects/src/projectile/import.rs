//! `fbe70 (object: stack 0, name: stack 1, value out: stack 2, active out:
//! stack 3) -> al`; `ret 10`: the `proj` level's function import (slot
//! `+4c`), as retail computes it (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Type function imports").
//!
//! Five names, compared signed against the string IDs in the instruction
//! bytes (read from the loaded image), answer from the projectile's body
//! (`+12c` flags, `+158`, `+168`) and definition (`+e0`, `+17c`..`+194`).
//! A recognised name stores the value at `[stack 2]` and "value above
//! zero" at `[stack 3]` and answers `eax` 1; an unknown name answers the
//! name with `al` 0 and stores nothing. No guest calls; retail's one push
//! (`ebx`, at `E-4`) is written as it leaves it.

use guest_layout::Datum;

use crate::damage::guest::GuestMem;
use crate::sse::Sse;

/// The image's constants.
pub mod addr {
    /// One (f32).
    pub const ONE: u32 = 0x0045_dbc0;
}

/// The imm32 of each `cmp eax, imm32` (the instruction address + 1).
pub mod name {
    pub const FBEA4: u32 = 0x000f_bea5;
    pub const FBEB0: u32 = 0x000f_beb1;
    pub const FBEB7: u32 = 0x000f_beb8;
    pub const FBF04: u32 = 0x000f_bf05;
    pub const FBF0B: u32 = 0x000f_bf0c;
    pub const ALL: [u32; 5] = [FBEA4, FBEB0, FBEB7, FBF04, FBF0B];
}

/// Body `+12c`: the projectile's flags.
pub const FLAGS: u32 = 0x12c;

/// `fbe70`. `esp` is the entry `ESP`; `ebx` the caller's, which retail
/// pushes. Answers `eax`.
pub fn projectile_import<H: GuestMem>(h: &mut H, esp: u32, ebx: u32) -> u32 {
    let e = |x: u32| esp.wrapping_add(x);
    let object = h.read_u32(e(4));
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    let name = h.read_u32(e(8));
    h.write_u32(esp.wrapping_sub(4), ebx);
    let mut s = Sse::new();
    let Some(v) = value(h, &mut s, body, def, name) else {
        // `fbf12`.
        return name & !0xff;
    };
    // `fbf99`.
    let positive = s.above(v, 0.0);
    let value_out = h.read_u32(e(0xc));
    h.put_f32(value_out, v);
    let active_out = h.read_u32(e(0x10));
    h.write_u8(active_out, u8::from(positive));
    1
}

/// One when the body flags' bit `n` is set, else zero (`fbf8c`).
fn flag<H: GuestMem>(h: &H, body: u32, n: u32) -> f32 {
    if (h.read_u32(body.wrapping_add(FLAGS)) >> n) & 1 != 0 { h.f32_at(addr::ONE) } else { 0.0 }
}

/// The value a name computes, or none for an unknown name.
fn value<H: GuestMem>(h: &H, s: &mut Sse, body: u32, def: u32, name: u32) -> Option<f32> {
    let n = name as i32;
    let a = h.read_u32(name::FBEA4) as i32;
    if n > a {
        // `fbf04`.
        if name == h.read_u32(name::FBF04) {
            return Some(flag(h, body, 3));
        }
        if name != h.read_u32(name::FBF0B) {
            return None;
        }
        // `fbf18`.
        if (h.read_u32(body.wrapping_add(FLAGS)) >> 8) & 1 != 0 {
            return Some(h.f32_at(addr::ONE));
        }
        // `ucomiss; lahf; test ah, 44h; jp`: either term exactly zero
        // answers one.
        if !s.differs(h.f32_at(def.wrapping_add(0x17c)), 0.0) || !s.differs(h.f32_at(def.wrapping_add(0x180)), 0.0) {
            return Some(h.f32_at(addr::ONE));
        }
        let x = s.sub(h.f32_at(body.wrapping_add(0x168)), h.f32_at(def.wrapping_add(0x18c)));
        let x = s.mul(x, h.f32_at(def.wrapping_add(0x194)));
        if s.above(0.0, x) {
            return Some(0.0);
        }
        let one = h.f32_at(addr::ONE);
        return Some(if s.above(x, one) { one } else { x });
    }
    if n == a {
        // `fbeda`: body `+168` over definition `+e0`, zero when that is zero.
        if !s.differs(h.f32_at(def.wrapping_add(0xe0)), 0.0) {
            return Some(0.0);
        }
        return Some(s.div(h.f32_at(body.wrapping_add(0x168)), h.f32_at(def.wrapping_add(0xe0))));
    }
    if name == h.read_u32(name::FBEB0) {
        // `fbecb`.
        return Some(flag(h, body, 1));
    }
    if name != h.read_u32(name::FBEB7) {
        return None;
    }
    Some(h.f32_at(body.wrapping_add(0x158)))
}
