//! `10b010 (esi item, xmm6 scale; stack: a, b)`, `ret 8`: the item's push,
//! as a kernel over a [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves"). Its
//! callees are guest calls with retail's registers and `ESP`: `b7740` and
//! `1c4b00` at `E-14`, under the pushed `ebx` and `edi`, the last three at
//! `E-c` once those are popped.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::object_core::ObjectCore;
use crate::sse::Sse;

/// The image's words and the guest callees, by address.
pub mod callee {
    /// `b7740 (eax item, ecx &velocity, edi 0; 0)`, `ret 4`.
    pub const SET_VELOCITY: u32 = 0x000b_7740;
    /// `1c4b00 (eax item, ebx &velocity; 0, 1)`, `ret 8`.
    pub const PHYSICS_UPDATE: u32 = 0x001c_4b00;
    /// `b9b90 (dl 0; item)`, `ret 4`; `b7360 (eax item)`; `bba20 (eax item)`.
    pub const WAKE_OBJECT: u32 = 0x000b_9b90;
    pub const WAKE_MARKS: u32 = 0x000b_7360;
    pub const WAKE_FOR_POST: u32 = 0x000b_ba20;
}

/// The image's words, by address.
pub mod global {
    /// The square length the velocity must pass.
    pub const SMALL: u32 = 0x0045_dbdc;
}

pub use callee::*;
pub use global::*;

/// `10b010`. `e` is the entry `ESP`; `scale` the entry's `xmm6`; `ebx`,
/// `edi` and `edx` the entry's. With an item, the velocity at `E-c` is the
/// forward `+70` by `scale`, plus the forward crossed with the up `+7c` by
/// `a`, plus the up by `b`; `b7740` sets it and `1c4b00` reads it back, and
/// one whose square length passes `[45dbdc]` wakes the item (`b9b90`,
/// `b7360`, `bba20`). Answers the last callee's `eax`, which no caller
/// reads.
pub async fn push<H: Callout>(h: &mut H, e: u32, item: u32, scale: f32, a: f32, b: f32, ebx: u32, edi: u32) -> u32 {
    if item == u32::MAX {
        return 0;
    }
    let mut s = Sse::new();
    let body = h.body(Datum(item));
    let forward = ObjectCore::FORWARD.at(body);
    let up = ObjectCore::UP.at(body);
    let c0 = s.mul(h.f32_at(forward.wrapping_add(8)), h.f32_at(up.wrapping_add(4)));
    let t = s.mul(h.f32_at(up.wrapping_add(8)), h.f32_at(forward.wrapping_add(4)));
    let c0 = s.sub(c0, t);
    let c1 = s.mul(h.f32_at(up.wrapping_add(8)), h.f32_at(forward));
    let t = s.mul(h.f32_at(up), h.f32_at(forward.wrapping_add(8)));
    let c1 = s.sub(c1, t);
    let c2 = s.mul(h.f32_at(up), h.f32_at(forward.wrapping_add(4)));
    let t = s.mul(h.f32_at(forward), h.f32_at(up.wrapping_add(4)));
    let c2 = s.sub(c2, t);
    let x3 = s.mul(h.f32_at(forward), scale);
    let x4 = s.mul(h.f32_at(forward.wrapping_add(4)), scale);
    let x5 = s.mul(h.f32_at(forward.wrapping_add(8)), scale);
    let c1 = s.mul(c1, a);
    let c2 = s.mul(c2, a);
    let x4 = s.add(x4, c1);
    let x5 = s.add(x5, c2);
    let c0 = s.mul(c0, a);
    let y6 = s.mul(b, h.f32_at(up));
    let y7 = s.mul(h.f32_at(up.wrapping_add(4)), b);
    let y1 = s.mul(h.f32_at(up.wrapping_add(8)), b);
    let x3 = s.add(x3, c0);
    let x3 = s.add(x3, y6);
    let x4 = s.add(x4, y7);
    let x5 = s.add(x5, y1);
    let v = e.wrapping_sub(0xc);
    h.write_u32(v, x3.to_bits());
    h.write_u32(v.wrapping_add(4), x4.to_bits());
    h.write_u32(v.wrapping_add(8), x5.to_bits());
    // `push ebx`, `push edi`.
    h.write_u32(e.wrapping_sub(0x10), ebx);
    h.write_u32(e.wrapping_sub(0x14), edi);
    h.place(e.wrapping_sub(0x14));
    let g = GuestCall::new(callee::SET_VELOCITY).eax(item).ecx(v).ebx(ebx).esi(item).edi(0).args([0]);
    h.call("item push b7740", g).await;
    let g = GuestCall::new(callee::PHYSICS_UPDATE).eax(item).ebx(v).esi(item).edi(0).args([0, 1]);
    let mut eax = h.call("item push 1c4b00", g).await.eax;
    let w = [0u32, 4, 8].map(|o| h.f32_at(v.wrapping_add(o)));
    let sum = s.mul(w[2], w[2]);
    let term = s.mul(w[1], w[1]);
    let sum = s.add(sum, term);
    let term = s.mul(w[0], w[0]);
    let sum = s.add(sum, term);
    if s.above(sum, h.f32_at(global::SMALL)) {
        // `pop edi`, `pop ebx`: the wake's calls are at `E-c`.
        h.place(e.wrapping_sub(0xc));
        let g = GuestCall::new(callee::WAKE_OBJECT).eax(eax).edx(0).ebx(ebx).esi(item).edi(edi).args([item]);
        h.call("item push b9b90", g).await;
        let g = GuestCall::new(callee::WAKE_MARKS).eax(item).ebx(ebx).esi(item).edi(edi);
        h.call("item push b7360", g).await;
        let g = GuestCall::new(callee::WAKE_FOR_POST).eax(item).ebx(ebx).esi(item).edi(edi);
        eax = h.call("item push bba20", g).await.eax;
    }
    eax
}
