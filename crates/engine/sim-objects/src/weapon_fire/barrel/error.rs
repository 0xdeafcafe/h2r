//! `10496c..104c12`: the aiming error of the one projectile the seed picks
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"). Two random angles from
//! the shot's generator, `seed * 0x19660d + 0x3c6ef35f` twice, the record's
//! minimum and maximum error (`+40`, `+44`) scaled by `[45dc54]`: the first
//! angle `A = min + (max - min) * r1` turns the marker record's vector `u`
//! (`+54..+5c`) about the direction `d` by a second, `r2 * [43f17c]`, and `A`
//! then turns `d` about the result, written back to `+28..+30`. The
//! trigonometry runs on the `x87` model under the game's control word and
//! the vector arithmetic in single precision in retail's operand order; the
//! scalars are the xmm registers of [`super::R`], as `h2 disasm` has them.
//!
//! | Slot ([`Frame`]) | Holds |
//! |---|---|
//! | `SEED` | the generator state, advanced twice |
//! | `TURNED` | `u`, then `u` turned |
//! | `TURN_SINE`, `COSINE`, `ERROR_SINE` | `sin` of the second angle, `cos` of it, `sin A`; `COSINE` again `cos A` |
//! | `CROSS_X`, `CROSS_A`, `CROSS_B`, `SCRATCH_FLOAT` | the cross-product terms |
//! | `DIRECTION` | the direction out |

use sim_tags::generated::layout::WeapBarrels;
use x87::abi::arith_op;

use super::{Frame, MarkerRecord, R, call, lcg, marker, word_at};
use crate::callout::Callout;
use crate::damage::guest::IMAGE_ONE;
use crate::fields::Fields;
use crate::projectile_hit::fpu::Fpu;

/// The aiming error. `s` is the frame base; the registers `xmm2`, `xmm3` and
/// `xmm5` hold the direction (`+2c`, `+30`, `+28`) as `10493b` loads them.
pub fn run<H: Callout>(h: &mut H, s: u32, r: &mut R) {
    let rec = h.field(s, Frame::RECORD);
    r.x2 = h.f32_at(word_at(s, Frame::DIRECTION, 1));
    r.x3 = h.f32_at(word_at(s, Frame::DIRECTION, 2));
    r.x5 = h.f32_at(word_at(s, Frame::DIRECTION, 0));
    let mut fp = Fpu::new();
    let scale = h.read_u32(call::ANGLE_SCALE);
    let offset = h.field(s, Frame::MARKER_OFFSET);
    fp.ld(h.read_u32(word_at(rec, WeapBarrels::DAMAGE_ERROR, 0)));
    fp.op_mem(arith_op::MUL, scale);
    let across = word_at(marker(s, offset), MarkerRecord::ACROSS, 0);
    let ux = h.read_u32(across);
    fp.ld(h.read_u32(word_at(rec, WeapBarrels::DAMAGE_ERROR, 1)));
    let uy = h.read_u32(across.wrapping_add(4));
    fp.op_mem(arith_op::MUL, scale);
    let uz = h.read_u32(across.wrapping_add(8));
    h.write_u32(word_at(s, Frame::TURNED, 1), uy);
    let first = lcg(h.field(s, Frame::SEED));
    h.write_u32(word_at(s, Frame::TURNED, 0), ux);
    let draw = first >> 16;
    fp.op_st(arith_op::SUB, 0, 1);
    h.set_field(s, Frame::DRAW, draw);
    h.write_u32(word_at(s, Frame::TURNED, 2), uz);
    fp.ld_int(h.field(s, Frame::DRAW) as i32);
    if (draw as i32) < 0 {
        fp.op_mem(arith_op::ADD, h.read_u32(call::NEGATIVE_FIX));
    }
    fp.op_mem(arith_op::MUL, h.read_u32(call::RANDOM_SCALE));
    let second = lcg(first);
    fp.op_pop(arith_op::MUL, 1);
    h.set_field(s, Frame::SEED, second);
    let draw = second >> 16;
    fp.faddp();
    h.set_field(s, Frame::DRAW, draw);
    fp.ld_int(h.field(s, Frame::DRAW) as i32);
    if (draw as i32) < 0 {
        fp.op_mem(arith_op::ADD, h.read_u32(call::NEGATIVE_FIX));
    }
    fp.op_mem(arith_op::MUL, h.read_u32(call::RANDOM_SCALE));
    r.x0 = h.f32_at(word_at(s, Frame::TURNED, 0));
    r.x1 = h.f32_at(word_at(s, Frame::TURNED, 2));
    r.x7 = h.f32_at(word_at(s, Frame::TURNED, 1));
    fp.op_mem(arith_op::MUL, h.read_u32(call::TURN_SCALE));
    r.x4 = r.x0; // 00104a17 movaps xmm4,xmm0
    r.x4 *= r.x5; // 00104a1a mulss xmm4,xmm5
    fp.ld_st(0); // 00104a1e fld st,st(0)
    fp.sin(); // 00104a20 fsin
    r.x6 = r.x1; // 00104a22 movaps xmm6,xmm1
    r.x6 *= r.x3; // 00104a25 mulss xmm6,xmm3
    r.x4 += r.x6; // 00104a29 addss xmm4,xmm6
    r.x6 = r.x7; // 00104a2d movaps xmm6,xmm7
    r.x6 *= r.x2; // 00104a30 mulss xmm6,xmm2
    r.x4 += r.x6; // 00104a34 addss xmm4,xmm6
    r.x6 = h.f32_at(IMAGE_ONE); // 00104a38 movss xmm6,[45DBC0h]
    r.x1 *= r.x5; // 00104a40 mulss xmm1,xmm5
    r.x7 *= r.x5; // 00104a44 mulss xmm7,xmm5
    h.write_u32(Frame::TURN_SINE.at(s), fp.store(true)); // 00104a48 fstp dword ptr [esp+20h],st
    fp.cos(); // 00104a4c fcos
    h.write_u32(Frame::COSINE.at(s), fp.store(true)); // 00104a4e fstp dword ptr [esp+14h],st
    r.x6 -= h.f32_at(Frame::COSINE.at(s)); // 00104a52 subss xmm6,[esp+14h]
    fp.ld_st(0); // 00104a58 fld st,st(0)
    r.x4 *= r.x6; // 00104a5a mulss xmm4,xmm6
    fp.sin(); // 00104a5e fsin
    r.x6 = r.x3; // 00104a60 movaps xmm6,xmm3
    r.x6 *= r.x0; // 00104a63 mulss xmm6,xmm0
    r.x1 -= r.x6; // 00104a67 subss xmm1,xmm6
    r.x6 = r.x2; // 00104a6b movaps xmm6,xmm2
    r.x6 *= r.x0; // 00104a6e mulss xmm6,xmm0
    r.x0 *= h.f32_at(Frame::COSINE.at(s)); // 00104a72 mulss xmm0,[esp+14h]
    r.x6 -= r.x7; // 00104a78 subss xmm6,xmm7
    r.x7 = h.f32_at(word_at(s, Frame::TURNED, 2)); // 00104a7c movss xmm7,[esp+74h]
    h.put_f32(Frame::CROSS_X.at(s), r.x6); // 00104a82 movss [esp+0C8h],xmm6
    r.x6 = r.x4; // 00104a8b movaps xmm6,xmm4
    r.x6 *= r.x5; // 00104a8e mulss xmm6,xmm5
    r.x0 += r.x6; // 00104a92 addss xmm0,xmm6
    r.x6 = h.f32_at(word_at(s, Frame::TURNED, 1)); // 00104a96 movss xmm6,[esp+70h]
    r.x6 *= r.x3; // 00104a9c mulss xmm6,xmm3
    r.x7 *= r.x2; // 00104aa0 mulss xmm7,xmm2
    r.x6 -= r.x7; // 00104aa4 subss xmm6,xmm7
    r.x6 *= h.f32_at(Frame::TURN_SINE.at(s)); // 00104aa8 mulss xmm6,[esp+20h]
    r.x7 = h.f32_at(Frame::COSINE.at(s)); // 00104aae movss xmm7,[esp+14h]
    r.x0 -= r.x6; // 00104ab4 subss xmm0,xmm6
    r.x6 = h.f32_at(word_at(s, Frame::TURNED, 1)); // 00104ab8 movss xmm6,[esp+70h]
    h.put_f32(word_at(s, Frame::TURNED, 0), r.x0); // 00104abe movss [esp+6Ch],xmm0
    r.x6 *= r.x7; // 00104ac4 mulss xmm6,xmm7
    r.x0 = r.x2; // 00104ac8 movaps xmm0,xmm2
    r.x0 *= r.x4; // 00104acb mulss xmm0,xmm4
    r.x0 += r.x6; // 00104acf addss xmm0,xmm6
    r.x6 = h.f32_at(Frame::TURN_SINE.at(s)); // 00104ad3 movss xmm6,[esp+20h]
    r.x1 *= r.x6; // 00104ad9 mulss xmm1,xmm6
    r.x0 -= r.x1; // 00104add subss xmm0,xmm1
    r.x1 = r.x3; // 00104ae1 movaps xmm1,xmm3
    r.x1 *= r.x4; // 00104ae4 mulss xmm1,xmm4
    r.x4 = h.f32_at(word_at(s, Frame::TURNED, 2)); // 00104ae8 movss xmm4,[esp+74h]
    r.x4 *= r.x7; // 00104aee mulss xmm4,xmm7
    r.x1 += r.x4; // 00104af2 addss xmm1,xmm4
    r.x4 = h.f32_at(Frame::CROSS_X.at(s)); // 00104af6 movss xmm4,[esp+0C8h]
    r.x4 *= r.x6; // 00104aff mulss xmm4,xmm6
    r.x1 -= r.x4; // 00104b03 subss xmm1,xmm4
    r.x4 = h.f32_at(word_at(s, Frame::TURNED, 0)); // 00104b07 movss xmm4,[esp+6Ch]
    r.x6 = r.x1; // 00104b0d movaps xmm6,xmm1
    r.x6 *= r.x3; // 00104b10 mulss xmm6,xmm3
    r.x4 *= r.x5; // 00104b14 mulss xmm4,xmm5
    r.x4 += r.x6; // 00104b18 addss xmm4,xmm6
    r.x6 = r.x0; // 00104b1c movaps xmm6,xmm0
    r.x6 *= r.x2; // 00104b1f mulss xmm6,xmm2
    h.write_u32(Frame::ERROR_SINE.at(s), fp.store(true)); // 00104b23 fstp dword ptr [esp+38h],st
    fp.cos(); // 00104b27 fcos
    h.write_u32(Frame::COSINE.at(s), fp.store(true)); // 00104b29 fstp dword ptr [esp+14h],st
    r.x4 += r.x6; // 00104b2d addss xmm4,xmm6
    r.x6 = h.f32_at(IMAGE_ONE); // 00104b31 movss xmm6,[45DBC0h]
    r.x6 -= h.f32_at(Frame::COSINE.at(s)); // 00104b39 subss xmm6,[esp+14h]
    r.x4 *= r.x6; // 00104b3f mulss xmm4,xmm6
    r.x7 = r.x1; // 00104b43 movaps xmm7,xmm1
    r.x7 *= r.x5; // 00104b46 mulss xmm7,xmm5
    r.x6 = r.x3; // 00104b4a movaps xmm6,xmm3
    r.x6 *= h.f32_at(word_at(s, Frame::TURNED, 0)); // 00104b4d mulss xmm6,[esp+6Ch]
    r.x6 -= r.x7; // 00104b53 subss xmm6,xmm7
    h.put_f32(Frame::CROSS_A.at(s), r.x6); // 00104b57 movss [esp+0D0h],xmm6
    r.x6 = r.x0; // 00104b60 movaps xmm6,xmm0
    r.x6 *= r.x5; // 00104b63 mulss xmm6,xmm5
    h.put_f32(Frame::SCRATCH_FLOAT.at(s), r.x6); // 00104b67 movss [esp+18h],xmm6
    r.x7 = h.f32_at(Frame::SCRATCH_FLOAT.at(s)); // 00104b6d movss xmm7,[esp+18h]
    r.x6 = r.x2; // 00104b73 movaps xmm6,xmm2
    r.x6 *= h.f32_at(word_at(s, Frame::TURNED, 0)); // 00104b76 mulss xmm6,[esp+6Ch]
    r.x7 -= r.x6; // 00104b7c subss xmm7,xmm6
    h.put_f32(Frame::CROSS_B.at(s), r.x7); // 00104b80 movss [esp+0D4h],xmm7
    r.x7 = h.f32_at(Frame::COSINE.at(s)); // 00104b89 movss xmm7,[esp+14h]
    r.x7 *= r.x5; // 00104b8f mulss xmm7,xmm5
    r.x5 = r.x0; // 00104b93 movaps xmm5,xmm0
    r.x6 = r.x4; // 00104b96 movaps xmm6,xmm4
    r.x6 *= h.f32_at(word_at(s, Frame::TURNED, 0)); // 00104b99 mulss xmm6,[esp+6Ch]
    r.x6 += r.x7; // 00104b9f addss xmm6,xmm7
    r.x7 = r.x1; // 00104ba3 movaps xmm7,xmm1
    r.x7 *= r.x2; // 00104ba6 mulss xmm7,xmm2
    r.x5 *= r.x3; // 00104baa mulss xmm5,xmm3
    r.x7 -= r.x5; // 00104bae subss xmm7,xmm5
    r.x5 = h.f32_at(Frame::ERROR_SINE.at(s)); // 00104bb2 movss xmm5,[esp+38h]
    r.x7 *= r.x5; // 00104bb8 mulss xmm7,xmm5
    r.x6 -= r.x7; // 00104bbc subss xmm6,xmm7
    r.x0 *= r.x4; // 00104bc0 mulss xmm0,xmm4
    h.put_f32(word_at(s, Frame::DIRECTION, 0), r.x6); // 00104bc4 movss [esp+28h],xmm6
    r.x6 = h.f32_at(Frame::COSINE.at(s)); // 00104bca movss xmm6,[esp+14h]
    r.x2 *= r.x6; // 00104bd0 mulss xmm2,xmm6
    r.x0 += r.x2; // 00104bd4 addss xmm0,xmm2
    r.x2 = h.f32_at(Frame::CROSS_A.at(s)); // 00104bd8 movss xmm2,[esp+0D0h]
    r.x2 *= r.x5; // 00104be1 mulss xmm2,xmm5
    r.x0 -= r.x2; // 00104be5 subss xmm0,xmm2
    h.put_f32(word_at(s, Frame::DIRECTION, 1), r.x0); // 00104be9 movss [esp+2Ch],xmm0
    r.x0 = h.f32_at(Frame::CROSS_B.at(s)); // 00104bef movss xmm0,[esp+0D4h]
    r.x1 *= r.x4; // 00104bf8 mulss xmm1,xmm4
    r.x3 *= r.x6; // 00104bfc mulss xmm3,xmm6
    r.x1 += r.x3; // 00104c00 addss xmm1,xmm3
    r.x0 *= r.x5; // 00104c04 mulss xmm0,xmm5
    r.x1 -= r.x0; // 00104c08 subss xmm1,xmm0
    h.put_f32(word_at(s, Frame::DIRECTION, 2), r.x1); // 00104c0c movss [esp+30h],xmm1
}
