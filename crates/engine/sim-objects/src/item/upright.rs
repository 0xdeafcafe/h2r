//! `10b360 (item: stack 0)`, `ret 4`: the item's upright frame, as a
//! kernel over a [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves"). The
//! normalise `30bf0` runs as Rust (`unit_update::fx::normalise`); `b75a0`
//! is a guest call at retail's `ESP` (`E-10`) and registers.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::sse::Sse;
use crate::unit_update::fx::normalise;

/// `10b360`'s frame at its call (four pushes).
pub const FRAME: u32 = 0x10;

/// The image's words and the guest callee, by address.
pub mod addr {
    /// `b75a0 (eax &position, ecx forward, edx up; object, &origin, 0)`,
    /// `ret 0xc`: the object's frame set.
    pub const SET_FRAME: u32 = 0x000b_75a0;
    /// `[4687b0]` the up vector, `[4687a8]` the fallback forward.
    pub const UP: u32 = 0x0046_87b0;
    pub const FORWARD: u32 = 0x0046_87a8;
    /// One, the normalise's floor and the zero.
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const SMALL: u32 = 0x0045_dbdc;
    pub const ZERO: u32 = 0x0045_dbd8;
}

/// `10b360`. Answers `eax`, which no caller reads.
///
/// Only an item with no parent (`+14`), bit 7 of `+4` clear, bit 0 of
/// `D+bc` set and its scale `+84` off 1 by at least `[45dbdc]` (on the x87
/// at 53 bits): the up `+7c` becomes `[4687b0]`, the forward `+70` the
/// up crossed with its own cross with the up, normalised (`[4687a8]` when
/// its length is exactly `[45dbd8]`), and `b75a0` sets the frame.
pub async fn upright<H: Callout>(h: &mut H, item: u32) -> u32 {
    let mut s = Sse::new();
    let body = h.body(Datum(item));
    if h.read_u32(body.wrapping_add(0x14)) != u32::MAX {
        return (item & 0xffff).wrapping_mul(3);
    }
    let flags = h.read_u32(body.wrapping_add(4));
    if (flags >> 7) & 1 != 0 {
        return flags >> 7;
    }
    let def = h.definition(h.read_u32(body));
    if h.read_u8(def.wrapping_add(0xbc)) & 1 == 0 {
        return def;
    }
    // `fld; fsub; fabs; fld; fcomip; ja`: a scale near 1 stays.
    let off = (f64::from(h.f32_at(body.wrapping_add(0x84))) - f64::from(h.f32_at(addr::K_ONE))).abs();
    if f64::from(h.f32_at(addr::SMALL)) > off {
        return def;
    }
    let up = h.read_u32(addr::UP);
    let b = [0u32, 4, 8].map(|o| h.read_u32(up.wrapping_add(o)));
    let (fwd, upv) = (body.wrapping_add(0x70), body.wrapping_add(0x7c));
    for (i, w) in b.iter().enumerate() {
        h.write_u32(upv.wrapping_add(4 * i as u32), *w);
    }
    let [b0, b1, b2] = b.map(f32::from_bits);
    let [a0, a1, a2] = [0u32, 4, 8].map(|o| h.f32_at(fwd.wrapping_add(o)));
    let c0 = s.mul(a2, b1);
    let t = s.mul(b2, a1);
    let c0 = s.sub(c0, t);
    let c1 = s.mul(b2, a0);
    let t = s.mul(a2, b0);
    let c1 = s.sub(c1, t);
    let c2 = s.mul(b0, a1);
    let t = s.mul(a0, b1);
    let c2 = s.sub(c2, t);
    let x4 = s.mul(b0, c1);
    let x3 = s.mul(b1, c0);
    let x5 = s.mul(b2, c0);
    let z = s.sub(x3, x4);
    let x0 = s.mul(b2, c1);
    let x4 = s.mul(b0, c2);
    let x1 = s.mul(b1, c2);
    let y = s.sub(x4, x5);
    let x = s.sub(x0, x1);
    let (v, len) = normalise([x, y, z], h.f32_at(addr::SMALL));
    for (i, w) in v.iter().enumerate() {
        h.write_u32(fwd.wrapping_add(4 * i as u32), w.to_bits());
    }
    if !s.differs(len, h.f32_at(addr::ZERO)) {
        let f = h.read_u32(addr::FORWARD);
        for o in [0u32, 4, 8] {
            let w = h.read_u32(f.wrapping_add(o));
            h.write_u32(fwd.wrapping_add(o), w);
        }
    }
    let g = GuestCall::new(addr::SET_FRAME)
        .eax(body.wrapping_add(0x64))
        .ecx(fwd)
        .edx(upv)
        .ebx(body)
        .esi(upv)
        .edi(fwd)
        .args([item, body.wrapping_add(0x28), 0]);
    h.call("item upright b75a0", g).await.eax
}
