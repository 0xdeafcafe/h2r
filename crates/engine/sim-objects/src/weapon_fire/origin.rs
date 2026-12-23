//! The shot origin `c8290` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`.
//!
//! `c8290 (eax: direction, ecx: position; stack: object, velocity, spread,
//! project, aim, clip)`; `ret 18`. The frame is retail's (`sub esp, 0x24`
//! and four pushes): the locals `[esp + n]` lie at `frame + n`, `frame =
//! entry esp - 0x34`, and the callees are handed those addresses.
//!
//! | Step | Does |
//! |---|---|
//! | eye | when `project` or `clip` is set, the unit's eye point `cafc0` into `frame + 0x28` (the Rust kernel, [`super::eye`]) |
//! | aim | when `aim` is set, the direction becomes the body's vector `+168` |
//! | project | when `project` is set, the position is projected onto the line through the eye along the direction |
//! | spread | with a spread pointer: the direction crossed with the world up vector (`[4687b0]`; the vector `[4687ac]` when that has no length) and the result crossed with the direction, each normalised (`30bf0`), the position displaced by the spread's three scales along the direction and the two axes |
//! | clip | when `clip` is set, a segment clip `16a7c0` from the eye to the position, ignoring the object's carrier (`baf40`), moves the position to the hit |
//! | velocity | the object's root's linear velocity into the `velocity` pointer (`ba1d0`) |

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::barrel::words;
use super::eye;
use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;

/// `sub esp, 0x24` and four pushes.
pub const FRAME: u32 = 0x34;

/// The guest functions the shot origin calls.
pub mod callee {
    /// `(eax: object) -> eax`, the object's carrier (`OBJECT_CARRIER`).
    pub const CARRIER: u32 = 0x000b_af40;
    /// `(esi: start, edi: end, edx: ignore, ecx: ignore; stack: out) -> al`, the segment clip.
    pub const SEGMENT_CLIP: u32 = 0x0016_a7c0;
    /// `(eax: object, ecx: linear; stack: angular)`, the object root's velocity.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
}

/// The guest globals the shot origin reads.
pub mod global {
    /// `[4687b0]`: the pointer to the world up vector.
    pub const UP: u32 = 0x0046_87b0;
    /// `[4687ac]`: the pointer to the vector used for a degenerate cross product.
    pub const FALLBACK: u32 = 0x0046_87ac;
}

use callee::*;
use global::*;

guest_layout::layout! {
    /// The shot origin's frame (`esp` once its registers are pushed).
    pub struct Frame: 0x34 {
        /// The spread's first axis, perpendicular to the direction.
        AXIS axis @ 0x10: [f32; 3],
        /// The spread's second axis, then the segment clip's answer.
        ACROSS across @ 0x1c: [f32; 3],
        /// The unit's eye.
        EYE eye @ 0x28: [f32; 3],
    }
}

/// The stack arguments.
#[derive(Clone, Copy, Debug)]
pub struct Args {
    pub object: u32,
    pub velocity: u32,
    pub spread: u32,
    pub project: u8,
    pub aim: u8,
    pub clip: u8,
}

fn vec3<H: GuestMem + ?Sized>(h: &H, at: u32) -> [f32; 3] {
    [h.f32_at(at), h.f32_at(at.wrapping_add(4)), h.f32_at(at.wrapping_add(8))]
}

fn put3<H: GuestMem + ?Sized>(h: &mut H, at: u32, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        h.put_f32(at.wrapping_add(4 * i as u32), x);
    }
}

/// `c8290`. `entry_esp` is the entry's `esp`.
pub async fn shot_origin<H: Callout>(h: &mut H, entry_esp: u32, direction: u32, position: u32, a: Args) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let body = h.body(Datum(a.object));
    if a.project != 0 || a.clip != 0 {
        // The call pushes its return address: the eye's frame lies below `s`.
        eye::eye(h, s.wrapping_sub(4), Frame::EYE.at(s), a.object).await;
    }
    if a.aim != 0 {
        for i in 0..3 {
            let v = h.element(kind_part(body), words(UnitPart::AIM), i);
            h.write_u32(direction.wrapping_add(4 * i), v);
        }
    }
    let d = vec3(h, direction);
    if a.project != 0 {
        let e = h.field(s, Frame::EYE);
        let p = vec3(h, position);
        let dx = p[0] - e[0];
        let dz = p[2] - e[2];
        let dy = p[1] - e[1];
        let t = d[0] * dx + d[2] * dz + d[1] * dy;
        put3(h, position, [d[0] * t + e[0], d[1] * t + e[1], d[2] * t + e[2]]);
    }
    if a.spread != 0 {
        spread(h, s, position, a.spread, d).await;
    }
    if a.clip != 0 {
        let carrier = h.call("shot origin carrier baf40", GuestCall::new(CARRIER).eax(a.object)).await.eax;
        // 0xc837f loads the third stack argument into ebx on both
        // branches. It stays there through the call at 0xc855c.
        let c = GuestCall::new(SEGMENT_CLIP)
            .ebx(a.spread)
            .esi(Frame::EYE.at(s))
            .edi(position)
            .edx(carrier)
            .ecx(NONE)
            .args([Frame::ACROSS.at(s)]);
        if h.call("shot origin clip 16a7c0", c).await.eax as u8 != 0 {
            for i in 0..3 {
                let v = h.element(s, words(Frame::ACROSS), i);
                h.write_u32(position.wrapping_add(4 * i), v);
            }
        }
    }
    // The root of the object's parent chain; none for none.
    let mut root = NONE;
    let mut o = a.object;
    while o != NONE {
        root = o;
        o = h.field(h.body(Datum(o)), ObjectCore::PARENT).0;
    }
    let c = GuestCall::new(ROOT_VELOCITY).eax(root).ecx(a.velocity).args([0]);
    h.call("shot origin root velocity ba1d0", c).await;
}

/// The spread: two axes about the direction `d` and the position's offsets.
async fn spread<H: Callout>(h: &mut H, s: u32, position: u32, scales: u32, d: [f32; 3]) {
    let up = h.read_u32(UP);
    let v = vec3(h, up);
    let n = [d[2] * v[1] - v[2] * d[1], v[2] * d[0] - d[2] * v[0], d[1] * v[0] - d[0] * v[1]];
    h.set_field(s, Frame::AXIS, n);
    let length = f32::from_bits(h.call("shot origin normalise 30bf0", GuestCall::new(eye::callee::NORMALIZE).eax(Frame::AXIS.at(s))).await.xmm0 as u32);
    // `ucomiss` against zero: only an ordered zero length takes the fallback.
    if length == 0.0 {
        let fallback = h.read_u32(FALLBACK);
        for i in 0..3 {
            let w = h.read_u32(fallback.wrapping_add(4 * i));
            h.set_element(s, words(Frame::AXIS), i, w);
        }
    }
    let n = h.field(s, Frame::AXIS);
    let m = [d[1] * n[2] - d[2] * n[1], d[2] * n[0] - d[0] * n[2], d[0] * n[1] - d[1] * n[0]];
    h.set_field(s, Frame::ACROSS, m);
    h.call("shot origin normalise 30bf0", GuestCall::new(eye::callee::NORMALIZE).eax(Frame::ACROSS.at(s))).await;
    let m = h.field(s, Frame::ACROSS);
    let p = vec3(h, position);
    let k = vec3(h, scales);
    let mut out = [0.0f32; 3];
    for i in 0..3 {
        let first = d[i] * k[0] + p[i];
        let second = n[i] * k[1] + first;
        out[i] = m[i] * k[2] + second;
    }
    put3(h, position, out);
}
