//! The unit's type slots: the pose `112070` (`unit` slot `+6c`) and the
//! after-root `112dc0` (`unit` slot `+70`), as typed kernels over a
//! [`Callout`] and a [`SlotHost`] (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Unit pose and after-root slots"), transcribed from the disassembly.
//! Each keeps its callees as guest calls, made where retail makes them: `E`
//! is the entry `ESP`, `A` is `E` less the frame ([`UNIT_POSE_FRAME`],
//! [`UNIT_AFTER_ROOT_FRAME`]), and a retail `[esp + x]` at the frame's
//! depth is `A + x`. Every local retail keeps in its frame is written
//! there and read back where retail reads it, so a callee that takes a
//! pointer into the frame sees retail's bytes.
//!
//! | Kernel | Retail | Guest calls |
//! |---|---|---|
//! | [`unit_pose`] | `(unit, s0, s1, s2)`; `ret 10` | `1c6f60`, `c8fc0`, `10f890`, `1c6470`, `1cc150`, `1cb490`, `1c7200`, `b9fc0`, `1daf30`, `111590`, `10ee20`, `1d9370`, `1c62f0`, `1c7100`, `1d9240`, `11df30`, `1cb410` |
//! | [`unit_after_root`] | `(unit, matrix)`; `ret 8` | `badc0(eax parent; -1)`, then `142a60` as Rust ([`SlotHost::compose`]) |
//!
//! `112070` in order: the unit part `U` (body `+ [body+33e]`); the scratch
//! channel at `A+48` (`20` bytes); the base, second and action channels
//! (`U+9c`, `U+bc`, `U+dc`, the action weighted by `c8fc0`'s `+1c` when
//! `10f890` answers) and the two overlays (`U+104`, `U+108`, bound into the
//! scratch channel by `1c6470` with masks `400` and `800`), each evaluated
//! by `1c6f60`; `U+0 &= 9f`. Unless the definition's `+bc` bit 11 or no
//! graph: the scale channel (`1cc150`, `1cb490`, weighted by body `+208`),
//! then, unless the block's `+7c` is `e0000c2`, with `U+0` bit 1 the three
//! aim channels (`U+118`, weights body `+288`, `1c7200`). Unless the
//! definition's `+bc` bit 10: the basis (`b9fc0`) and the side axis, the two
//! aim tracks (`1daf30` of `U+fc` and `U+100`) and their yaw and pitch (x87
//! `fpatan`, the pitch over `fsqrt`), the track's extents into `U+4..U+10`,
//! the aim blend (`1d9370`, `1c62f0`, `1cb490`, `1c7100`) and its state
//! step (`1d9240`); the look track (`U+114`, `11df30`, extents into
//! `U+14..U+20`, `1c7100`) and its step. Last the seat overlays (`U+10c`,
//! `U+110`) by body `+212`/`+213`.

use guest_layout::entry::GuestCall;
use guest_layout::points;
use x87::abi::{self as fp, ARITH_POP, X87Abi, arith_op, src_kind, unary_op};

use crate::callout::Callout;
use crate::damage::guest::{ONE, SMALL, ZERO};
use crate::poses_crate::{CHANNEL_EVALUATE, LOOKUP, SlotHost};
use crate::sse::Sse;

const NONE: u32 = u32::MAX;
/// The objects' data pointer (`+44`).
const DATA: u32 = 0x44;
/// binary32 1.0, as the `push 3F800000h` immediates.
const ONE_BITS: u32 = 0x3f80_0000;

/// `112070`'s frame below `E`: `sub esp, d4`, then `ebx`, `ebp`, `esi`,
/// `edi` saved.
pub const UNIT_POSE_FRAME: u32 = 0xe4;
/// `112dc0`'s at its calls: `esi`, `edi` saved.
pub const UNIT_AFTER_ROOT_FRAME: u32 = 8;

/// `c8fc0 (ecx unit) -> eax`: the unit's action animation record (`+1c`
/// its weight), or 0.
pub const ACTION_ANIMATION: u32 = points::UNIT_ACTION_ANIMATION.base;
/// `10f890 (eax unit) -> al`: whether the action takes its record's weight.
pub const ACTION_WEIGHTED: u32 = points::UNIT_ACTION_WEIGHTED.base;
/// `1c6470 (eax channel, edx mask; handle, -1, -1, -1, -1) -> al`; `ret 14`.
pub const CHANNEL_BIND: u32 = points::ANIMATION_CHANNEL_BIND.base;
/// `1cc150 (eax block, esi out)`: the block's scale animation.
pub const BLOCK_SCALE: u32 = points::ANIMATION_BLOCK_SCALE.base;
/// `1cb490 (eax block, ebx flags; channel, handle) -> al`; `ret 8`.
pub const CHANNEL_SET: u32 = points::ANIMATION_CHANNEL_SET.base;
/// `1c7200 (ebx channel, edx s0; weight, 1.0, s1, s2)`; `ret 10`.
pub const CHANNEL_OVERLAY: u32 = points::ANIMATION_CHANNEL_OVERLAY.base;
/// `b9fc0 (eax object, esi forward, edi up)`.
pub const WORLD_BASIS: u32 = points::OBJECT_WORLD_BASIS.base;
/// `1daf30 (eax graph; handle) -> eax`; `ret 4`: the aim track, or 0.
pub const GRAPH_TRACK: u32 = points::ANIM_GRAPH_TRACK.base;
/// `111590 (eax unit; which) -> al`; `ret 4`.
pub const UNIT_TRACK_GATE: u32 = points::UNIT_TRACK_GATE.base;
/// `10ee20 (ecx block) -> al`.
pub const BLOCK_DONE: u32 = points::ANIM_BLOCK_DONE.base;
/// `1d9370 (eax state) -> xmm0`: a blend state's weight.
pub const STATE_WEIGHT: u32 = points::ANIMATION_STATE_WEIGHT.base;
/// `1c62f0 (ecx channel)`: a channel record cleared.
pub const CHANNEL_INIT: u32 = points::ANIMATION_CHANNEL_INIT.base;
/// `1c7100 (esi channel; yaw, pitch, weight, s0, s1, s2)`; `ret 18`.
pub const CHANNEL_AIM: u32 = points::ANIMATION_CHANNEL_AIM.base;
/// `1d9240 (ecx state; rate)`; `ret 4`.
pub const STATE_STEP: u32 = points::ANIMATION_STATE_STEP.base;
/// `11df30 (eax out, ecx vector)`: the vector's yaw and pitch.
pub const VECTOR_ANGLES: u32 = points::VECTOR_ANGLES.base;
/// `1cb410 (eax block, ebx flags; channel, handle, -1, -1, -1, -1) -> al`; `ret 18`.
pub const CHANNEL_SET_FLAGS: u32 = points::ANIMATION_CHANNEL_SET_FLAGS.base;

/// Every guest function the two kernels call.
pub const GUEST_CALLS: [u32; 18] = [
    CHANNEL_EVALUATE,
    ACTION_ANIMATION,
    ACTION_WEIGHTED,
    CHANNEL_BIND,
    BLOCK_SCALE,
    CHANNEL_SET,
    CHANNEL_OVERLAY,
    WORLD_BASIS,
    GRAPH_TRACK,
    UNIT_TRACK_GATE,
    BLOCK_DONE,
    STATE_WEIGHT,
    CHANNEL_INIT,
    CHANNEL_AIM,
    STATE_STEP,
    VECTOR_ANGLES,
    CHANNEL_SET_FLAGS,
    LOOKUP,
];

/// `.rdata` constants `112070` reads.
pub mod addr {
    /// `0.5`: the aim weight's scale and offset.
    pub const HALF: u32 = 0x0045_dbbc;
    /// The blend weight below which the aim's second channel is skipped.
    pub const FULL: u32 = 0x0045_dc78;
    /// The state step's rate when the track gate answers.
    pub const RATE_ON: u32 = 0x0044_54e4;
    /// The state step's rate otherwise.
    pub const RATE_OFF: u32 = 0x0045_dcd0;
    /// The pointer to the two default aim angles.
    pub const DEFAULT_ANGLES: u32 = 0x0046_87c4;
    /// The scale-animation block word that skips the aim (`+7c`).
    pub const NO_AIM: u32 = 0x0e00_00c2;
    /// The two block words (`+7c`) whose aim waits on `10ee20`.
    pub const WAIT_A: u32 = 0x0700_005c;
    pub const WAIT_B: u32 = 0x0700_005d;
}
use addr::*;

/// The game thread's x87 control word (53-bit precision, round to
/// nearest, every exception masked).
const CONTROL_WORD: u16 = 0x027f;

/// The x87 steps `112070` runs, on the `x87` model under the game's
/// control word, retail's operands in retail's order. A step the model
/// does not take logs a gap and carries on with what the model left.
struct X87(X87Abi);

impl X87 {
    fn new() -> Self {
        X87(X87Abi { control: CONTROL_WORD, ..X87Abi::default() })
    }

    fn ok(&self, what: &str, code: u32) -> u32 {
        if code & fp::status::MASK != fp::status::OK {
            logging::gap!((), "unit pose 112070: the x87 model does not take the {what} ({code:#x})");
        }
        code
    }

    /// `fld dword`.
    fn ld(&mut self, bits: u32) {
        let c = fp::ld_f32(&mut self.0, bits);
        self.ok("fld", c);
    }

    /// `f<op> st, dword`.
    fn op(&mut self, op: u32, bits: u32) {
        let c = fp::arith(&mut self.0, op, 0, src_kind::F32, u64::from(bits));
        self.ok("arithmetic", c);
    }

    /// `faddp st(1), st`.
    fn faddp(&mut self) {
        let c = fp::arith(&mut self.0, arith_op::ADD | ARITH_POP, 1, src_kind::ST, 0);
        self.ok("faddp", c);
    }

    fn unary(&mut self, what: &str, op: u32) {
        let c = fp::unary(&mut self.0, op);
        self.ok(what, c);
    }

    /// `fxch st(1)`.
    fn xch(&mut self) {
        let c = fp::xch(&mut self.0, 1);
        self.ok("fxch", c);
    }

    /// `fstp dword`: the `f32` stored.
    fn store(&mut self) -> u32 {
        let (code, st) = fp::st_f32(&self.0, 0);
        self.ok("fstp", code);
        fp::store_commit(&mut self.0, st.status, true);
        st.value
    }

    /// `fld [small]; fcomip st, st(1); fstp st(0)`: whether `small` is
    /// above `st(0)` (`ja`), both popped.
    fn small_above(&mut self, small: u32) -> bool {
        self.ld(small);
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true);
        let flags = self.ok("fcomip", flags);
        let c = fp::st_st(&mut self.0, 0, true);
        self.ok("fstp st", c);
        flags & (fp::EFL_CF | fp::EFL_ZF) == 0
    }

    /// `fld dword; fabs; fld [small]; fcomip; fstp st(0)`: `small > |v|`.
    fn small_above_abs(&mut self, v: u32, small: u32) -> bool {
        self.ld(v);
        self.unary("fabs", unary_op::ABS);
        self.small_above(small)
    }
}

/// `cvtsi2ss` of a signed half-word.
fn half_word(v: u16) -> f32 {
    f32::from(v as i16)
}

/// A track's four extents (`[p] * (i16)[p+8]` negated, `[p+4] *
/// (i16)[p+a]`, `[p+c] * (i16)[p+14]` negated, `[p+10] * (i16)[p+16]`)
/// into `out..out+10`.
fn extents<H: Callout>(h: &mut H, x: &mut Sse, p: u32, out: u32) {
    let at = |o: u32| p.wrapping_add(o);
    let a = x.mul(half_word(h.read_u16(at(8))), h.f32_at(p));
    let a = x.sub(0.0, a);
    h.put_f32(out.wrapping_add(4), a);
    let b = x.mul(half_word(h.read_u16(at(0xa))), h.f32_at(at(4)));
    h.put_f32(out.wrapping_add(8), b);
    let c = x.mul(half_word(h.read_u16(at(0x14))), h.f32_at(at(0xc)));
    let c = x.sub(0.0, c);
    h.put_f32(out.wrapping_add(0xc), c);
    let d = x.mul(half_word(h.read_u16(at(0x16))), h.f32_at(at(0x10)));
    h.put_f32(out.wrapping_add(0x10), d);
}

/// The dot products of the vector at `v` (`x`, `y`, `z`) with the forward
/// (`A+74`), the side (`A+80`) and the up (`A+8c`), in retail's order:
/// `(f.z v.z + f.y v.y) + v.x f.x` and the same for the other two.
fn dots<H: Callout>(h: &H, x: &mut Sse, a: u32, v: u32) -> [f32; 3] {
    let l = |o: u32| a.wrapping_add(o);
    let (vx, vy, vz) = (h.f32_at(v), h.f32_at(v.wrapping_add(4)), h.f32_at(v.wrapping_add(8)));
    let mut out = [0.0; 3];
    for (k, base) in [0x74u32, 0x80, 0x8c].into_iter().enumerate() {
        let z = x.mul(h.f32_at(l(base + 8)), vz);
        let y = x.mul(h.f32_at(l(base + 4)), vy);
        let s = x.add(z, y);
        let xx = x.mul(vx, h.f32_at(l(base)));
        out[k] = x.add(s, xx);
    }
    out
}

/// `112070 (unit, s0, s1, s2)`; `ret 10`, entered at `entry` (`E`).
pub async fn unit_pose<H: Callout>(h: &mut H, entry: u32, unit: u32, s: [u32; 3]) {
    let a = entry.wrapping_sub(UNIT_POSE_FRAME);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);
    let [s0, s1, s2] = s;
    let mut x = Sse::new();

    // The prologue: the body, the animation block, the unit part `U`, the
    // definitions, and the scratch channel at `A+48`.
    let scaled = (unit & 0xffff).wrapping_mul(12);
    let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
    let body = h.read_u32(data.wrapping_add(scaled).wrapping_add(8));
    let tag = h.read_u32(body);
    let block = (h.read_u16(body.wrapping_add(0x12a)) as i16 as i32 as u32).wrapping_add(body);
    let graph = h.read_u32(block.wrapping_add(0x68));
    let u = (h.read_u16(body.wrapping_add(0x33e)) as i16 as i32 as u32).wrapping_add(body);
    h.write_u32(l(0x6c), scaled);
    let def = h.definition(tag);
    h.write_u32(l(0x24), def);
    let model = h.read_u32(def.wrapping_add(0x38));
    let graph_def = h.definition(graph);
    h.write_u32(l(0x68), graph_def);
    let model_graph = h.read_u32(h.definition(model).wrapping_add(4));
    let model_graph_def = h.definition(model_graph);
    let channel = l(0x48);
    h.write_u8(l(0x58), 0);
    h.write_u8(l(0x59), 0);
    h.write_u16(l(0x5a), 0);
    h.write_u16(l(0x5c), 0);
    h.write_u16(l(0x5e), 0);
    h.write_u32(l(0x64), 0);
    let one = h.read_u32(ONE);
    h.write_u32(l(0x2c), body);
    h.write_u32(l(0x18), block);
    h.write_u32(l(0x20), model_graph_def);
    h.write_u32(l(0x48), NONE);
    h.write_u16(l(0x4c), 0xffff);
    h.write_u16(l(0x4e), 0xffff);
    h.write_u32(l(0x60), one);
    h.write_u32(l(0x50), NONE);
    h.write_u16(l(0x56), 0xffff);
    h.write_u8(l(0x54), 0xff);
    h.write_u8(l(0x55), 0xff);

    let (mut esi, mut edi) = (block, body);
    let evaluate = |at: u32, weight: u32, esi: u32, edi: u32| {
        GuestCall::new(CHANNEL_EVALUATE).ebx(at).esi(esi).edi(edi).args([weight, s0, s1, s2])
    };

    // The base and second channels.
    for (at, regs) in [(u.wrapping_add(0x9c), (s0, s1)), (u.wrapping_add(0xbc), (s1, s0))] {
        if h.read_u32(at) != NONE && h.read_u16(at.wrapping_add(6)) != 0xffff {
            let c = evaluate(at, ONE_BITS, esi, edi).eax(at).ecx(regs.0).edx(regs.1);
            h.call("unit pose channel 1c6f60", c).await;
        }
    }
    // The action channel, weighted by its record when `10f890` answers.
    if h.read_u32(u.wrapping_add(0xdc)) != NONE && h.read_u16(u.wrapping_add(0xe2)) != 0xffff {
        let c = GuestCall::new(ACTION_ANIMATION).ecx(unit).ebx(NONE).esi(esi).edi(edi);
        let record = h.call("unit pose action animation c8fc0", c).await.eax;
        let c = GuestCall::new(ACTION_WEIGHTED).eax(unit).ebx(record).esi(esi).edi(edi);
        let weighted = h.call("unit pose action weighted 10f890", c).await.eax as u8 != 0;
        let at = u.wrapping_add(0xdc);
        let c = if weighted && record != 0 && x.above(h.f32_at(record.wrapping_add(0x1c)), h.f32_at(ZERO)) {
            let w = h.read_u32(record.wrapping_add(0x1c));
            evaluate(at, w, esi, edi).eax(w).ecx(s1).edx(s0)
        } else {
            evaluate(at, ONE_BITS, esi, edi).eax(s0).ecx(s2).edx(s1)
        };
        h.call("unit pose action channel 1c6f60", c).await;
    }
    // The two overlays, bound into the scratch channel.
    for (word, handle, mask) in [(0x106u32, 0x104u32, 0x400u32), (0x10a, 0x108, 0x800)] {
        if h.read_u16(u.wrapping_add(word)) == 0xffff {
            continue;
        }
        let graph = h.read_u32(block.wrapping_add(0x68));
        if graph == NONE {
            continue;
        }
        let handle = h.read_u32(u.wrapping_add(handle));
        let c = GuestCall::new(CHANNEL_BIND)
            .eax(channel)
            .ecx(graph)
            .edx(mask)
            .ebx(NONE)
            .esi(esi)
            .edi(edi)
            .args([handle, NONE, NONE, NONE, NONE]);
        if h.call("unit pose overlay bind 1c6470", c).await.eax as u8 != 0 {
            let c = evaluate(channel, ONE_BITS, esi, edi).eax(s0).ecx(s2).edx(s1);
            h.call("unit pose overlay 1c6f60", c).await;
        }
    }
    let flags = h.read_u8(u);
    h.write_u8(u, flags & 0x9f);

    let def = h.read_u32(l(0x24));
    'aim: {
        if (h.read_u32(def.wrapping_add(0xbc)) >> 11) & 1 != 0 || h.read_u32(h.read_u32(l(0x18)).wrapping_add(0x68)) == NONE {
            break 'aim;
        }
        // The scale channel, weighted by body `+208`.
        if x.above(h.f32_at(edi.wrapping_add(0x208)), h.f32_at(ZERO)) {
            let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
            let b = h.read_u32(data.wrapping_add(h.read_u32(l(0x6c))).wrapping_add(8));
            let off = h.read_u16(b.wrapping_add(0x33e)) as i16 as i32 as u32;
            if h.read_u16(off.wrapping_add(b).wrapping_add(0x36)) == 0xffff {
                esi = l(0x1c);
                // `ecx` is the offset still: `1cc150` pushes it as its out word's slot.
                let c = GuestCall::new(BLOCK_SCALE).eax(h.read_u32(l(0x18))).ebx(NONE).esi(esi).edi(edi).ecx(off);
                h.call("unit pose scale 1cc150", c).await;
                if h.read_u16(l(0x1e)) != 0xffff {
                    let handle = h.read_u32(l(0x1c));
                    let c = GuestCall::new(CHANNEL_SET)
                        .eax(h.read_u32(l(0x18)))
                        .edx(handle)
                        .ebx(0)
                        .esi(esi)
                        .edi(edi)
                        .args([channel, handle]);
                    if h.call("unit pose scale channel 1cb490", c).await.eax as u8 != 0 {
                        let w = h.read_u32(edi.wrapping_add(0x208));
                        let c = evaluate(channel, w, esi, edi).eax(s0).ecx(w).edx(s1);
                        h.call("unit pose scale 1c6f60", c).await;
                    }
                }
            }
        }
        if h.read_u32(h.read_u32(l(0x18)).wrapping_add(0x7c)) == NO_AIM {
            break 'aim;
        }
        // The three aim channels, each weighted `[288 + 4i] * 0.5 + 0.5`
        // clamped to `[0, 1]`, skipped within `[45dbdc]` of the half.
        if (h.read_u8(u) >> 1) & 1 != 0 {
            esi = body.wrapping_add(0x288);
            edi = u.wrapping_add(0x118);
            h.write_u32(l(0x1c), 3);
            loop {
                let handle = h.read_u32(edi);
                if (handle >> 16) as u16 != 0xffff {
                    h.write_u32(l(0x20), handle);
                    let half = h.f32_at(HALF);
                    let w = x.mul(h.f32_at(esi), half);
                    let w = x.add(w, half);
                    h.put_f32(l(0x14), w);
                    if x.above(0.0, w) {
                        h.put_f32(l(0x14), 0.0);
                    } else {
                        let one = h.f32_at(ONE);
                        if x.above(w, one) {
                            h.put_f32(l(0x14), one);
                        }
                    }
                    let mut f = X87::new();
                    f.ld(h.read_u32(l(0x14)));
                    f.op(arith_op::SUB, h.read_u32(HALF));
                    f.unary("fabs", unary_op::ABS);
                    if !f.small_above(h.read_u32(SMALL)) {
                        let c = GuestCall::new(CHANNEL_SET)
                            .eax(h.read_u32(l(0x18)))
                            .ecx(channel)
                            .ebx(0)
                            .esi(esi)
                            .edi(edi)
                            .args([channel, handle]);
                        if h.call("unit pose aim channel 1cb490", c).await.eax as u8 != 0 {
                            let w = h.read_u32(l(0x14));
                            let c = GuestCall::new(CHANNEL_OVERLAY)
                                .eax(s1)
                                .ecx(w)
                                .edx(s0)
                                .ebx(channel)
                                .esi(esi)
                                .edi(edi)
                                .args([w, ONE_BITS, s1, s2]);
                            h.call("unit pose aim overlay 1c7200", c).await;
                        }
                    }
                }
                let n = h.read_u32(l(0x1c)).wrapping_sub(1);
                edi = edi.wrapping_add(4);
                esi = esi.wrapping_add(4);
                h.write_u32(l(0x1c), n);
                if n == 0 {
                    break;
                }
            }
        }
        if (h.read_u32(h.read_u32(l(0x24)).wrapping_add(0xbc)) >> 10) & 1 != 0 {
            break 'aim;
        }
        // The basis, the side axis and the two aim tracks.
        let angles = h.read_u32(DEFAULT_ANGLES);
        let (yaw0, pitch0) = (h.read_u32(angles), h.read_u32(angles.wrapping_add(4)));
        esi = l(0x74);
        edi = l(0x8c);
        h.write_u32(l(0x34), yaw0);
        h.write_u32(l(0x38), pitch0);
        let c = GuestCall::new(WORLD_BASIS).eax(unit).ebx(NONE).esi(esi).edi(edi);
        h.call("unit pose basis b9fc0", c).await;
        let mut ebx = NONE;
        aim_and_look(h, &mut x, a, unit, body, u, s, &mut esi, &mut edi, &mut ebx).await;
    }
    seat_overlays(h, a, u, s, esi, edi).await;
}

/// `112070` from the basis's return (`1124e6`) to the look step's end
/// (`112c59`): the aim tracks and their blend, then the look track.
#[allow(clippy::too_many_arguments)]
async fn aim_and_look<H: Callout>(
    h: &mut H,
    x: &mut Sse,
    a: u32,
    unit: u32,
    body: u32,
    u: u32,
    s: [u32; 3],
    esi: &mut u32,
    edi: &mut u32,
    ebx: &mut u32,
) {
    let l = move |o: u32| a.wrapping_add(o);
    let [s0, s1, s2] = s;
    let channel = l(0x48);
    let small = h.f32_at(SMALL);

    // The side axis `up x forward`.
    let (fx, fy, fz) = (h.f32_at(l(0x74)), h.f32_at(l(0x78)), h.f32_at(l(0x7c)));
    let (ux, uy, uz) = (h.f32_at(l(0x8c)), h.f32_at(l(0x90)), h.f32_at(l(0x94)));
    let fc = h.read_u32(u.wrapping_add(0xfc));
    let track_b = h.read_u32(u.wrapping_add(0x100));
    let t5 = x.mul(uz, fy);
    let t3 = x.mul(fz, uy);
    let sx = x.sub(t3, t5);
    h.write_u32(l(0x24), fc);
    let t4 = x.mul(uz, fx);
    let t6 = x.mul(fz, ux);
    let t0 = x.mul(fy, ux);
    let t1 = x.mul(uy, fx);
    let sy = x.sub(t4, t6);
    let sz = x.sub(t0, t1);
    h.put_f32(l(0x80), sx);
    h.put_f32(l(0x84), sy);
    h.put_f32(l(0x88), sz);
    h.write_u8(l(0x12), 0);
    h.write_u32(l(0x14), track_b);

    // Whether a track was found: else straight to the state step (`1129c5`).
    let tracked = 'tracks: {
        if (fc >> 16) as u16 == 0xffff && (track_b >> 16) as u16 == 0xffff {
            break 'tracks false;
        }
        *esi = 0;
        *edi = 0;
        if (fc >> 16) as u16 != 0xffff {
            let handle = h.read_u32(l(0x24));
            let c = GuestCall::new(GRAPH_TRACK).eax(h.read_u32(l(0x68))).edx(handle).ebx(NONE).esi(0).edi(0).args([handle]);
            *esi = h.call("unit pose aim track 1daf30", c).await.eax;
        }
        if h.read_u16(l(0x16)) != 0xffff {
            let handle = h.read_u32(l(0x14));
            let c = GuestCall::new(GRAPH_TRACK).eax(h.read_u32(l(0x68))).ebx(NONE).esi(*esi).edi(0).args([handle]);
            *edi = h.call("unit pose aim track 1daf30", c).await.eax;
        }
        if *esi == 0 && *edi == 0 {
            break 'tracks false;
        }
        // The aim direction (body `+168`) against the basis: yaw and pitch.
        let [d_f, d_s, d_u] = dots(h, x, a, body.wrapping_add(0x168));
        h.put_f32(l(0x3c), d_f);
        h.put_f32(l(0x40), d_s);
        let mut f = X87::new();
        f.ld(h.read_u32(l(0x40)));
        f.ld(h.read_u32(l(0x3c)));
        f.unary("fpatan", unary_op::PATAN);
        h.put_f32(l(0x44), d_u);
        let flags = h.read_u8(u);
        h.write_u8(u, flags | 0x20);
        let yaw = f.store();
        h.write_u32(l(0x34), yaw);
        f.ld(h.read_u32(l(0x44)));
        f.ld(h.read_u32(l(0x3c)));
        f.op(arith_op::MUL, h.read_u32(l(0x3c)));
        f.ld(h.read_u32(l(0x40)));
        f.op(arith_op::MUL, h.read_u32(l(0x40)));
        f.faddp();
        f.unary("fsqrt", unary_op::SQRT);
        f.xch();
        f.xch();
        f.unary("fpatan", unary_op::PATAN);
        let pitch = f.store();
        h.write_u32(l(0x38), pitch);
        if *esi != 0 {
            extents(h, x, *esi, u);
        } else if *edi != 0 {
            extents(h, x, *edi, u);
        }
        true
    };
    // `112769`: the gate, whether both angles are within `[45dbdc]`, and
    // the blend.
    let rate = if !tracked {
        h.read_u32(RATE_OFF)
    } else {
        let c = GuestCall::new(UNIT_TRACK_GATE).eax(unit).ebx(*ebx).esi(*esi).edi(*edi).args([4]);
        let gate = h.call("unit pose track gate 111590", c).await.eax as u8;
        h.write_u8(l(0x12), gate);
        let block = h.read_u32(l(0x18));
        let word = h.read_u32(block.wrapping_add(0x7c));
        if word == WAIT_A || word == WAIT_B {
            let c = GuestCall::new(BLOCK_DONE).ecx(block).ebx(*ebx).esi(*esi).edi(*edi);
            let done = h.call("unit pose block done 10ee20", c).await.eax as u8;
            if done == 0 {
                h.write_u8(l(0x12), done);
            }
        }
        let mut f = X87::new();
        if f.small_above_abs(h.read_u32(l(0x38)), h.read_u32(SMALL)) {
            h.write_u8(l(0x13), 1);
            if !f.small_above_abs(h.read_u32(l(0x34)), h.read_u32(SMALL)) {
                h.write_u8(l(0x13), 0);
            }
        } else {
            h.write_u8(l(0x13), 0);
        }
        aim_blend(h, x, a, u, s, esi, edi, ebx, small).await;
        if h.read_u8(l(0x12)) != 0 { h.read_u32(RATE_ON) } else { h.read_u32(RATE_OFF) }
    };
    // `1129cd`: the aim state's step.
    let bl = h.read_u8(l(0x12));
    *ebx = (*ebx & !0xff) | u32::from(bl);
    h.write_u32(l(0x24), rate);
    let c = GuestCall::new(STATE_STEP).eax(rate).ecx(u.wrapping_add(0x90)).ebx(*ebx).esi(*esi).edi(*edi).args([rate]);
    h.call("unit pose aim step 1d9240", c).await;

    // `1129e7`: the look track.
    *esi = h.read_u32(l(0x2c));
    let b = *esi;
    h.write_u8(l(0x12), 0);
    let look = 'look: {
        if h.read_u8(b.wrapping_add(0x212)) == 0xff && h.read_u32(b.wrapping_add(0x13c)) == NONE {
            break 'look None;
        }
        *edi = h.read_u32(u.wrapping_add(0x114));
        h.write_u32(l(0x20), *edi);
        if (*edi >> 16) as u16 == 0xffff {
            break 'look None;
        }
        *ebx = 0;
        let c = GuestCall::new(CHANNEL_SET)
            .eax(h.read_u32(l(0x18)))
            .ecx(channel)
            .ebx(0)
            .esi(*esi)
            .edi(*edi)
            .args([channel, *edi]);
        h.call("unit pose look channel 1cb490", c).await;
        if h.read_u32(l(0x48)) == NONE || h.read_u16(l(0x4e)) == 0xffff {
            break 'look None;
        }
        let c = GuestCall::new(GRAPH_TRACK).eax(h.read_u32(l(0x68))).ebx(0).esi(*esi).edi(*edi).args([*edi]);
        let track = h.call("unit pose look track 1daf30", c).await.eax;
        if track == 0 {
            break 'look None;
        }
        Some(track)
    };
    let rate = match look {
        None => h.read_u32(RATE_OFF),
        Some(track) => {
            let [d_f, d_s, d_u] = dots(h, x, a, b.wrapping_add(0x18c));
            h.put_f32(l(0x3c), d_f);
            h.put_f32(l(0x40), d_s);
            h.put_f32(l(0x44), d_u);
            // `11df30` keeps `edx` (the track), which retail reads after it.
            let c = GuestCall::new(VECTOR_ANGLES).eax(l(0x2c)).ecx(l(0x3c)).edx(track).ebx(0).esi(*esi).edi(*edi);
            h.call("unit pose look angles 11df30", c).await;
            let flags = h.read_u8(u);
            h.write_u8(u, flags | 0x40);
            let dyaw = x.sub(h.f32_at(l(0x2c)), h.f32_at(l(0x34)));
            h.put_f32(l(0x2c), dyaw);
            let dpitch = x.sub(h.f32_at(l(0x30)), h.f32_at(l(0x38)));
            h.put_f32(l(0x30), dpitch);
            extents(h, x, track, u.wrapping_add(0x10));
            let c = GuestCall::new(UNIT_TRACK_GATE).eax(unit).ebx(0).esi(*esi).edi(*edi).args([5]);
            let bl = h.call("unit pose look gate 111590", c).await.eax as u8;
            *ebx = u32::from(bl);
            h.write_u8(l(0x12), bl);
            if h.read_u8(u.wrapping_add(0x8d)) != 0 {
                let c = GuestCall::new(STATE_WEIGHT).eax(u.wrapping_add(0x8c)).ebx(*ebx).esi(*esi).edi(*edi);
                let w = h.call("unit pose look weight 1d9370", c).await.xmm0 as u32;
                h.write_u32(l(0x20), w);
                let w = f32::from_bits(w);
                if x.above(w, small) {
                    let mut f = X87::new();
                    let settled = !x.above(h.f32_at(FULL), w)
                        && f.small_above_abs(h.read_u32(l(0x2c)), h.read_u32(SMALL))
                        && f.small_above_abs(h.read_u32(l(0x30)), h.read_u32(SMALL));
                    if !settled {
                        let (w, dp, dy) = (h.read_u32(l(0x20)), h.read_u32(l(0x30)), h.read_u32(l(0x2c)));
                        let c = GuestCall::new(CHANNEL_AIM)
                            .eax(dp)
                            .ecx(dy)
                            .edx(w)
                            .ebx(*ebx)
                            .esi(channel)
                            .edi(*edi)
                            .args([dy, dp, w, s0, s1, s2]);
                        h.call("unit pose look 1c7100", c).await;
                        *esi = channel;
                    }
                }
            }
            if bl != 0 { h.read_u32(RATE_ON) } else { h.read_u32(RATE_OFF) }
        }
    };
    // `112c3f`: the look state's step.
    let bl = h.read_u8(l(0x12));
    *ebx = (*ebx & !0xff) | u32::from(bl);
    h.write_u32(l(0x2c), rate);
    let c = GuestCall::new(STATE_STEP).ecx(u.wrapping_add(0x8c)).edx(rate).ebx(*ebx).esi(*esi).edi(*edi).args([rate]);
    h.call("unit pose look step 1d9240", c).await;
    *ebx = NONE;
}

/// `112070`'s aim blend (`1127cb` to `1129b5`): with the blend state
/// (`U+90`) live, the two aim channels at `A+a4` and `A+c4` set from the
/// tracks and evaluated by `1c7100` at the yaw and pitch, weighted by the
/// states' weights.
#[allow(clippy::too_many_arguments)]
async fn aim_blend<H: Callout>(
    h: &mut H,
    x: &mut Sse,
    a: u32,
    u: u32,
    s: [u32; 3],
    esi: &mut u32,
    edi: &mut u32,
    ebx: &mut u32,
    small: f32,
) {
    let l = move |o: u32| a.wrapping_add(o);
    let [s0, s1, s2] = s;
    if h.read_u8(u.wrapping_add(0x91)) == 0 {
        return;
    }
    let c = GuestCall::new(STATE_WEIGHT).eax(u.wrapping_add(0x90)).ebx(*ebx).esi(*esi).edi(*edi);
    let wa = h.call("unit pose blend weight 1d9370", c).await.xmm0 as u32;
    h.write_u32(l(0x1c), wa);
    let c = GuestCall::new(STATE_WEIGHT).eax(u.wrapping_add(0x88)).ebx(*ebx).esi(*esi).edi(*edi);
    let wb = h.call("unit pose blend weight 1d9370", c).await.xmm0 as u32;
    h.write_u32(l(0x20), wb);
    for at in [0xa4, 0xc4] {
        let c = GuestCall::new(CHANNEL_INIT).ecx(l(at)).ebx(*ebx).esi(*esi).edi(*edi);
        h.call("unit pose blend channel init 1c62f0", c).await;
    }
    *ebx = 0;
    let fc = h.read_u32(l(0x24));
    let c = GuestCall::new(CHANNEL_SET).eax(h.read_u32(l(0x18))).ecx(l(0xa4)).ebx(0).esi(*esi).edi(*edi).args([l(0xa4), fc]);
    h.call("unit pose blend channel 1cb490", c).await;
    let b = h.read_u32(l(0x14));
    let c = GuestCall::new(CHANNEL_SET).eax(h.read_u32(l(0x18))).edx(b).ebx(0).esi(*esi).edi(*edi).args([l(0xc4), b]);
    h.call("unit pose blend channel 1cb490", c).await;
    let wa = h.f32_at(l(0x1c));
    if !x.above(wa, small) {
        return;
    }
    let skip_unsettled = |h: &H| h.read_u8(l(0x13)) != 0;
    match (*esi != 0, *edi != 0) {
        (true, true) => {
            let one = h.f32_at(ONE);
            let wb = h.f32_at(l(0x20));
            let (yaw, pitch) = (h.read_u32(l(0x34)), h.read_u32(l(0x38)));
            *edi = yaw;
            *ebx = pitch;
            let w0 = x.sub(one, wb);
            let w0 = x.mul(w0, wa);
            let w0_small = x.above(small, w0);
            let w1 = x.mul(wb, wa);
            h.put_f32(l(0x24), w0);
            h.put_f32(l(0x14), w1);
            // Whether the first channel runs, then whether the second does.
            let second = if w0_small {
                h.put_f32(l(0x14), one);
                true
            } else {
                let first = if x.above(small, w1) {
                    h.put_f32(l(0x24), one);
                    h.put_f32(l(0x14), 0.0);
                    !skip_unsettled(h)
                } else if !x.above(w0, small) {
                    false
                } else {
                    x.above(h.f32_at(FULL), w0) || !skip_unsettled(h)
                };
                if first {
                    let w = h.read_u32(l(0x24));
                    *esi = l(0xa4);
                    let c = GuestCall::new(CHANNEL_AIM)
                        .eax(s0)
                        .ecx(w)
                        .edx(s1)
                        .ebx(pitch)
                        .esi(*esi)
                        .edi(yaw)
                        .args([yaw, pitch, w, s0, s1, s2]);
                    h.call("unit pose aim blend 1c7100", c).await;
                }
                x.above(h.f32_at(l(0x14)), small)
            };
            if second {
                let w = h.read_u32(l(0x14));
                *esi = l(0xc4);
                let c = GuestCall::new(CHANNEL_AIM)
                    .eax(s1)
                    .ecx(s0)
                    .edx(w)
                    .ebx(pitch)
                    .esi(*esi)
                    .edi(yaw)
                    .args([yaw, pitch, w, s0, s1, s2]);
                h.call("unit pose aim blend 1c7100", c).await;
            }
        }
        (true, false) => {
            if x.above(h.f32_at(FULL), wa) || !skip_unsettled(h) {
                aim_one(h, a, l(0xa4), s, *ebx, *edi).await;
                *esi = l(0xa4);
            }
        }
        (false, true) => {
            aim_one(h, a, l(0xc4), s, *ebx, *edi).await;
            *esi = l(0xc4);
        }
        (false, false) => {}
    }
}

/// One aim channel at `at` evaluated by `1c7100` at the yaw and pitch,
/// weighted by the blend state's weight (`A+1c`).
async fn aim_one<H: Callout>(h: &mut H, a: u32, at: u32, s: [u32; 3], ebx: u32, edi: u32) {
    let l = move |o: u32| a.wrapping_add(o);
    let [s0, s1, s2] = s;
    let (w, pitch, yaw) = (h.read_u32(l(0x1c)), h.read_u32(l(0x38)), h.read_u32(l(0x34)));
    let c = GuestCall::new(CHANNEL_AIM)
        .eax(w)
        .ecx(pitch)
        .edx(yaw)
        .ebx(ebx)
        .esi(at)
        .edi(edi)
        .args([yaw, pitch, w, s0, s1, s2]);
    h.call("unit pose aim 1c7100", c).await;
}

/// `112070`'s last part (`112c5e`): the seat overlays. A unit whose body
/// `+212` is none, or whose `+213` is none, sets the seat channel `U+10c`
/// through `1cb410` (flag `400` when the seat state `U+80` is live and
/// below `[45dbdc]`); any other binds `U+10c` and `U+110` through
/// `1c6470`. Each evaluated by `1c6f60` into the scratch channel.
async fn seat_overlays<H: Callout>(h: &mut H, a: u32, u: u32, s: [u32; 3], esi: u32, edi: u32) {
    let l = move |o: u32| a.wrapping_add(o);
    let [s0, s1, s2] = s;
    let channel = l(0x48);
    let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
    let body = h.read_u32(data.wrapping_add(h.read_u32(l(0x6c))).wrapping_add(8));
    let block = h.read_u32(l(0x18));
    if h.read_u8(body.wrapping_add(0x212)) == 0xff || h.read_u8(body.wrapping_add(0x213)) == 0xff {
        if h.read_u16(u.wrapping_add(0x10e)) == 0xffff {
            return;
        }
        let mut esi = 0;
        if h.read_u8(u.wrapping_add(0x81)) != 0 {
            let c = GuestCall::new(STATE_WEIGHT).eax(u.wrapping_add(0x80)).ebx(NONE).esi(0).edi(edi);
            let w = f32::from_bits(h.call("unit pose seat weight 1d9370", c).await.xmm0 as u32);
            if Sse::new().above(h.f32_at(SMALL), w) {
                esi = 0x400;
            }
        }
        if h.read_u32(h.read_u32(l(0x18)).wrapping_add(0x68)) == NONE {
            return;
        }
        let handle = h.read_u32(u.wrapping_add(0x10c));
        let c = GuestCall::new(CHANNEL_SET_FLAGS)
            .eax(h.read_u32(l(0x18)))
            .ecx(channel)
            .ebx(esi)
            .esi(esi)
            .edi(edi)
            .args([channel, handle, NONE, NONE, NONE, NONE]);
        if h.call("unit pose seat channel 1cb410", c).await.eax as u8 != 0 {
            let c = GuestCall::new(CHANNEL_EVALUATE)
                .eax(s1)
                .ecx(s0)
                .edx(s2)
                .ebx(channel)
                .esi(esi)
                .edi(edi)
                .args([ONE_BITS, s0, s1, s2]);
            h.call("unit pose seat 1c6f60", c).await;
        }
        return;
    }
    for (word, handle, mask, regs) in [(0x10eu32, 0x10cu32, 0x400u32, (s2, s1, s0)), (0x112, 0x110, 0x800, (s0, s2, s1))] {
        if h.read_u16(u.wrapping_add(word)) == 0xffff {
            continue;
        }
        let graph = h.read_u32(block.wrapping_add(0x68));
        if graph == NONE {
            continue;
        }
        let handle = h.read_u32(u.wrapping_add(handle));
        let c = GuestCall::new(CHANNEL_BIND)
            .eax(channel)
            .ecx(graph)
            .edx(mask)
            .ebx(NONE)
            .esi(esi)
            .edi(edi)
            .args([handle, NONE, NONE, NONE, NONE]);
        if h.call("unit pose seat bind 1c6470", c).await.eax as u8 != 0 {
            let c = GuestCall::new(CHANNEL_EVALUATE)
                .eax(regs.0)
                .ecx(regs.1)
                .edx(regs.2)
                .ebx(channel)
                .esi(esi)
                .edi(edi)
                .args([ONE_BITS, s0, s1, s2]);
            h.call("unit pose seat 1c6f60", c).await;
        }
    }
}

/// `112dc0 (unit, matrix)`; `ret 8`. The parent (the handle at the unit
/// part's `+28`, the part at body `+ [body+33e]`), when not none and
/// `badc0(parent, -1)` answers an object, composes the matrix after its
/// root node matrix (the parent's body `+ [body+116]`). Retail reads the
/// parent's body from its slot, through the objects' data it loaded on
/// entry, not from `badc0`.
pub async fn unit_after_root<H: SlotHost>(h: &mut H, unit: u32, matrix: u32) {
    let data = h.read_u32(h.read_u32(points::OBJECTS.base).wrapping_add(DATA));
    let body = h.read_u32(data.wrapping_add((unit & 0xffff).wrapping_mul(12)).wrapping_add(8));
    let part = h.read_u16(body.wrapping_add(0x33e)) as i16 as i32 as u32;
    let parent = h.read_u32(part.wrapping_add(body).wrapping_add(0x28));
    if parent == NONE {
        return;
    }
    let found = h.call("unit after root lookup badc0", GuestCall::new(LOOKUP).eax(parent).args([NONE])).await.eax;
    if found == 0 {
        return;
    }
    let parent_body = h.read_u32(data.wrapping_add((parent & 0xffff).wrapping_mul(12)).wrapping_add(8));
    let node = h.read_u16(parent_body.wrapping_add(0x116)) as i16 as i32 as u32;
    h.compose(node.wrapping_add(parent_body), matrix);
}

