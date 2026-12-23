//! `1197b0 (object: stack 0) -> eax`; `ret 4`: an unparented creature's
//! move (read at `1197b0..119bb6` with `h2 disasm`; called by `118700`
//! only). In order:
//!
//! 1. With definition `+d4` bit 4 the AI frame `1faf80` moves it (`eax`
//!    the object, `ebx` body `+154`; the definition's `+13c`, body `+148`,
//!    `0.9`, body `+178`), its `eax` the answer.
//! 2. Else the turn and move rates `a`, `b` (definition `+c4`, `+c8`,
//!    times `+cc` when body byte `+146` is 1). Both zero: the target is
//!    body `+154` and the velocity zero. Otherwise the target is the node
//!    position `118e80` and the velocity body `+16c`, turned toward it
//!    (`11f0d0`, the tick's `dt`, `a`, `b`).
//! 3. The facing: body `+7c`, or with a parent that vector through the
//!    parent's node matrix (the parent body's `+116` matrices, the node
//!    byte `+18`). `11d180` twice orients the forward (`+40`) and facing
//!    (`+1c`) from the target; when the angle `11ce20` between the facing
//!    and the wanted one (`+4c`) is above `a * dt`, `11f0d0` turns it
//!    (`b * [45dc0c]`) and `11d180` again; else the facing is the wanted.
//! 4. `109290` takes the facing and the forward with body `+64`; when
//!    either dot product with the body's own (`+7c`, `+70`) is under
//!    `[45dc78]`, they are stored and the object woken (`bba20`).
//! 5. The velocity goes back to body `+16c`; `eax` its last word.
//!
//! The frame `P` is `0x7c` bytes under the entry `esp`, so every pointer
//! the callees get is retail's. Offsets below are from `P`. Each product
//! and sum is one SSE operation in retail's order.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::{Crea, CreatureHost, NONE, at, float};

/// Bytes the frame lies under the entry `esp`.
pub const FRAME: u32 = 0x7c;
/// `.rdata`: a pointer to the zero vector.
const ZERO_VECTOR: u32 = 0x0046_87a4;
/// A pointer to the tick's time block; its `+4` is the `dt`.
const TICK: u32 = 0x0051_0c54;
/// `.rdata`: the turn rate's scale on the facing turn.
const TURN_SCALE: u32 = 0x0045_dc0c;
/// `.rdata`: the dot product under which a facing is stored.
const FACING_LIMIT: u32 = 0x0045_dc78;
/// `0.9`, the AI frame's fourth argument.
const AI_FRAME_SCALE: u32 = 0x3f66_6666;

fn copy3<H: CreatureHost>(h: &mut H, from: u32, to: u32) {
    for i in [0, 4, 8] {
        let v = h.read32(at(from, i));
        h.write32(at(to, i), v);
    }
}

/// The float at `base + k`.
fn word<H: CreatureHost>(h: &H, base: u32, k: u32) -> f32 {
    float(h, at(base, k))
}

fn put<H: CreatureHost>(h: &mut H, addr: u32, v: f32) {
    h.write32(addr, v.to_bits());
}

/// `1197b0`. `entry` is the function's entry `esp`.
pub async fn unparented<H: CreatureHost>(h: &mut H, entry: u32, object: u32) -> u32 {
    let p = entry.wrapping_sub(FRAME);
    // The callees' frames lie under this one.
    h.reserve(h.frame().wrapping_sub(p));
    let eax = run(h, p, object).await;
    h.reserve(0);
    eax
}

async fn run<H: CreatureHost>(h: &mut H, p: u32, object: u32) -> u32 {
    let s = |k: u32| at(p, k);
    let body = h.body(object);
    let definition = h.definition(body);
    if (h.read32(definition.addr_of(Crea::PHYSICS_FLAGS)) >> 4) & 1 != 0 {
        let args = [definition.addr_of(Crea::BANK_ANGLE), at(body, 0x148), AI_FRAME_SCALE, at(body, 0x178)];
        return h.ai_frame(object, at(body, 0x154), args).await;
    }

    // The rates.
    let mut a = float(h, definition.addr_of(Crea::TURNING_VELOCITY_MAXIMUM));
    let mut b = float(h, definition.addr_of(Crea::TURNING_ACCELERATION_MAXIMUM));
    if h.read8(at(body, 0x146)) == 1 {
        let scale = float(h, definition.addr_of(Crea::CASUAL_TURNING_MODIFIER));
        #[expect(clippy::assign_op_pattern, reason = "Retail multiplies scale first; preserve floating-point operand and NaN payload order.")]
        {
            a = scale * a;
            b = scale * b;
        }
    }
    if a == 0.0 && b == 0.0 {
        copy3(h, at(body, 0x154), s(0x34));
        let zero = h.read32(ZERO_VECTOR);
        copy3(h, zero, s(0x28));
    } else {
        h.node_position(object, s(0x34)).await;
        copy3(h, at(body, 0x16c), s(0x28));
        let dt = h.read32(at(h.read32(TICK), 4));
        h.turn(at(body, 0x154), s(0x34), s(0x28), [dt, a.to_bits(), b.to_bits()]).await;
    }
    let zero = h.read32(ZERO_VECTOR);
    copy3(h, zero, s(0x58));

    // The facing, through the parent's node matrix when there is one.
    let body = h.body(object);
    let parent = h.read32(at(body, 0x14));
    if parent == NONE {
        copy3(h, at(body, 0x7c), s(0x1c));
    } else {
        let (x0, x1, x2) = (float(h, at(body, 0x7c)), float(h, at(body, 0x80)), float(h, at(body, 0x84)));
        let node = (i32::from(h.read8(at(body, 0x18)) as i8) as u32).wrapping_mul(0x34);
        let parent_body = h.body(parent);
        let matrices = i32::from(h.read16(at(parent_body, 0x116)) as i16) as u32;
        let m = parent_body.wrapping_add(node).wrapping_add(matrices);
        let r0 = (word(h, m, 0x1c) * x2 + word(h, m, 0x10) * x1) + word(h, m, 0x4) * x0;
        put(h, s(0x1c), r0);
        let r1 = (word(h, m, 0x20) * x2 + word(h, m, 0x14) * x1) + word(h, m, 0x8) * x0;
        put(h, s(0x20), r1);
        let r2 = (word(h, m, 0x24) * x2 + word(h, m, 0x18) * x1) + word(h, m, 0xc) * x0;
        put(h, s(0x24), r2);
    }

    h.orient_from(s(0x34), s(0x40), at(body, 0x160), s(0x70), s(0x4c)).await;
    let eax = h.orient_from(s(0x34), s(0x70), s(0x1c), s(0x64), s(0x1c)).await;
    let angle = h.angle(eax, s(0x1c), s(0x4c)).await;
    let dt = h.read32(at(h.read32(TICK), 4));
    if angle > a * f32::from_bits(dt) {
        let rate = b * float(h, TURN_SCALE);
        h.turn(s(0x4c), s(0x1c), s(0x58), [dt, a.to_bits(), rate.to_bits()]).await;
        h.orient_from(s(0x34), s(0x70), s(0x1c), s(0x64), s(0x1c)).await;
    } else {
        copy3(h, s(0x4c), s(0x1c));
    }

    let first = body;
    copy3(h, at(first, 0x64), s(0x58));
    h.type_vectors(object, s(0x1c), [s(0x58), s(0x40)]).await;
    let facing = (word(h, first, 0x84) * float(h, s(0x24)) + word(h, first, 0x80) * float(h, s(0x20))) + float(h, s(0x1c)) * word(h, first, 0x7c);
    let limit = float(h, FACING_LIMIT);
    let store = limit > facing || {
        let forward = (word(h, first, 0x74) * float(h, s(0x44)) + word(h, first, 0x78) * float(h, s(0x48))) + float(h, s(0x40)) * word(h, first, 0x70);
        limit > forward
    };
    if store {
        copy3(h, s(0x1c), at(first, 0x7c));
        copy3(h, s(0x40), at(first, 0x70));
        h.wake(object).await;
    }
    copy3(h, s(0x28), at(first, 0x16c));
    h.read32(s(0x30))
}
