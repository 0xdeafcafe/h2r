//! The vehicle physics type `f3010` (the jump table's `f00b0`), as a typed
//! kernel (docs/engine/sim-objects/object-update-bodies-units.md, "The type
//! physics"), transcribed from `h2 disasm` instruction by instruction.
//! Control flow is retail's: each basic block is one arm of a `match` on
//! the retail address, a jump sets it, and the flags a branch tests are
//! the ones the instruction before it left ([`crate::x86::Fl`]). The
//! integer registers are locals, `xmm0..xmm7` are [`Xmm`]'s and the x87
//! stack is [`Fpu`]'s, so the intermediates keep retail's rounding. The
//! frame is retail's: a pushed word is written where retail wrote it, a
//! callee handed a pointer into it (the velocity, the matrices) sees what
//! retail wrote there, and the arguments are the entry's stack
//! arguments.
//!
//! `f3010 (stack: object, buffer, cell)`; `ret 0xc`, no answer. Every guest
//! callee is one [`Callout`] with the registers and stack arguments retail
//! sets: the root velocity `ba1d0`, the unit scale `d1210` and the vector
//! normaliser `30bf0`. The contact solver `2056e0` is [`super::solve`],
//! entered at the `ESP` retail's call gives it. The two-vector
//! normaliser `2b400` and the length clamp `a75d0` are Rust
//! ([`super::leaves`]), run inline over the registers retail leaves.

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::x86::{self, Fl};
use crate::xmm::Xmm;
use super::leaves;
/// Bytes of the frame below the entry's `ESP`: the locals, the four saved
/// registers and the deepest stack arguments.
pub const FRAME_BYTES: u32 = 0x98;

/// The guest functions.
pub mod addr {
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    pub const UNIT_SCALE: u32 = 0x000d_1210;
    pub const NORMALISE: u32 = 0x0003_0bf0;
}

#[allow(unused_assignments, unused_variables, unused_mut, clippy::all)]
pub async fn f3010<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32, cell: u32) {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let mut args = [object, buffer, cell];
    let mut x = Xmm::new();
    let mut f = Fpu::new();
    let mut fl = Fl::default();
    let (mut eax, mut ecx, mut edx, mut ebx, mut ebp, mut esi, mut edi) = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
    let mut pc: u32 = 0xf3010;
    loop {
        match pc {
            0xf3010 => {
                eax = h.read_u32(0x510c54);  // f3013
                x.r[0] = h.f32_at(eax.wrapping_add(0x4));  // f3018
                ecx = h.read_u32(0x4e0300);  // f301d
                edx = h.read_u32(ecx.wrapping_add(0x44));  // f3023
                ecx = h.read_u32(0x4e3b44);  // f3026
                h.write_u32(entry.wrapping_sub(0x78), ebx);  // f302c
                ebx = h.read_u32(0x4687a4);  // f302d
                h.write_u32(entry.wrapping_sub(0x7c), ebp);  // f3033
                h.write_u32(entry.wrapping_sub(0x80), esi);  // f3034
                h.write_u32(entry.wrapping_sub(0x84), edi);  // f3035
                edi = args[0];  // f3036
                ebp = args[1];  // f303d
                eax = edi;  // f3044
                let (r, nf) = x86::logic(eax & 0xffff, 32); fl = nf;  // f3046
                eax = r;  // f3046
                eax = eax.wrapping_add(eax.wrapping_mul(2));  // f304b
                let (r, nf) = x86::shl(eax, 0x2, 32, fl); fl = nf;  // f304e
                eax = r;  // f304e
                esi = h.read_u32(eax.wrapping_add(edx).wrapping_add(0x8));  // f3051
                x.r[2] = h.f32_at(esi.wrapping_add(0x25c));  // f3055
                h.write_u32(entry.wrapping_sub(0x40), eax);  // f305d
                eax = h.read_u32(esi);  // f3061
                let (r, nf) = x86::logic(eax & 0xffff, 32); fl = nf;  // f3063
                eax = r;  // f3063
                let (r, nf) = x86::shl(eax, 0x4, 32, fl); fl = nf;  // f3068
                eax = r;  // f3068
                edx = h.read_u32(eax.wrapping_add(ecx).wrapping_add(0x8));  // f306b
                h.write_u32(entry.wrapping_sub(0x74), edx);  // f306f
                eax = ebx;  // f3073
                ecx = h.read_u32(eax);  // f3075
                edx = h.read_u32(eax.wrapping_add(0x4));  // f3077
                eax = h.read_u32(eax.wrapping_add(0x8));  // f307a
                h.write_u32(entry.wrapping_sub(0x30), ecx);  // f307d
                h.write_u32(entry.wrapping_sub(0x2c), edx);  // f3081
                ecx = ebx;  // f3085
                edx = h.read_u32(ecx);  // f3087
                h.write_u32(entry.wrapping_sub(0x28), eax);  // f3089
                eax = h.read_u32(ecx.wrapping_add(0x4));  // f308d
                ecx = h.read_u32(ecx.wrapping_add(0x8));  // f3090
                h.write_u32(entry.wrapping_sub(0x3c), edx);  // f3093
                edx = entry.wrapping_sub(0x18);  // f3097
                h.write_u32(entry.wrapping_sub(0x38), eax);  // f309b
                h.write_u32(entry.wrapping_sub(0x34), ecx);  // f309f
                h.write_u32(entry.wrapping_sub(0x88), edx);  // f30a3
                ecx = entry.wrapping_sub(0xc);  // f30a4
                eax = edi;  // f30a8
                h.put_f32(entry.wrapping_sub(0x6c), x.r[0]);  // f30aa
                h.put_f32(entry.wrapping_sub(0x50), x.r[2]);  // f30b0
                {
                let call = x.pass(GuestCall::new(0xba1d0).eax(eax).ecx(ecx).args([h.read_u32(entry.wrapping_sub(0x88))]), &[3, 4, 5, 6, 7]);  // f30b6
                let r = h.call("root velocity ba1d0", call).await;  // f30b6
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f30b6
                }
                x.r[0] = h.f32_at(esi.wrapping_add(0x84));  // f30bb
                fl = Fl::from_compare(x.cmp(x.r[0], h.f32_at(0x45debc)));  // f30c3
                pc = if fl.jbe() { 0xf407d } else { 0xf30d0 };
            }
            0xf30d0 => {
                x.r[4] = h.f32_at(ebp.wrapping_add(0x8));  // f30d0
                x.r[0] = h.f32_at(0x45dbc0);  // f30d5
                x.r[1] = h.f32_at(entry.wrapping_sub(0xc));  // f30dd
                x.r[2] = h.f32_at(entry.wrapping_sub(0x8));  // f30e3
                x.r[3] = h.f32_at(entry.wrapping_sub(0x4));  // f30e9
                fl = Fl::from_compare(x.ucmp(x.r[4], x.r[0]));  // f30f2
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f30f5
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f30f6
                pc = if !fl.pf { 0xf310b } else { 0xf30fb };
            }
            0xf30fb => {
                x.div(0, x.r[4]);  // f30fb
                x.mul(1, x.r[0]);  // f30ff
                x.mul(2, x.r[0]);  // f3103
                x.mul(3, x.r[0]);  // f3107
                pc = 0xf310b;
            }
            0xf310b => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x14));  // f310b
                x.r[4] = h.f32_at(ebp.wrapping_add(0x10));  // f3110
                x.mul(0, x.r[3]);  // f3115
                x.mul(4, x.r[2]);  // f3119
                x.add(0, x.r[4]);  // f311d
                x.r[4] = h.f32_at(ebp.wrapping_add(0xc));  // f3121
                x.mul(4, x.r[1]);  // f3126
                x.add(0, x.r[4]);  // f312a
                h.put_f32(entry.wrapping_sub(0x24), x.r[0]);  // f312e
                x.r[0] = h.f32_at(ebp.wrapping_add(0x20));  // f3134
                x.mul(0, x.r[3]);  // f3139
                x.r[3] = h.f32_at(ebp.wrapping_add(0x1c));  // f313d
                x.mul(3, x.r[2]);  // f3142
                x.r[2] = h.f32_at(ebp.wrapping_add(0x18));  // f3146
                x.add(0, x.r[3]);  // f314b
                x.mul(2, x.r[1]);  // f314f
                x.add(0, x.r[2]);  // f3153
                h.put_f32(entry.wrapping_sub(0x20), x.r[0]);  // f3157
                x.r[0] = h.f32_at(esi.wrapping_add(0x150));  // f315d
                h.put_f32(entry.wrapping_sub(0x58), x.r[0]);  // f3165
                x.r[0] = h.f32_at(esi.wrapping_add(0x154));  // f316b
                eax = entry.wrapping_sub(0x58);  // f3173
                h.put_f32(entry.wrapping_sub(0x54), x.r[0]);  // f3177
                leaves::normalise2(h, &mut x, eax);  // f317d
                x.r[0] = h.f32_at(esi.wrapping_add(0x70));  // f3182
                h.put_f32(entry.wrapping_sub(0x4c), x.r[0]);  // f3187
                x.r[0] = h.f32_at(esi.wrapping_add(0x74));  // f318d
                eax = entry.wrapping_sub(0x4c);  // f3192
                h.put_f32(entry.wrapping_sub(0x48), x.r[0]);  // f3196
                leaves::normalise2(h, &mut x, eax);  // f319c
                x.r[3] = h.f32_at(entry.wrapping_sub(0x4c));  // f31a1
                x.r[2] = h.f32_at(entry.wrapping_sub(0x48));  // f31a7
                x.r[4] = h.f32_at(entry.wrapping_sub(0x58));  // f31ad
                x.r[1] = h.f32_at(entry.wrapping_sub(0x54));  // f31b3
                x.r[5] = x.r[2];  // f31b9
                x.r[0] = x.r[3];  // f31bc
                x.mul(0, x.r[4]);  // f31bf
                x.mul(5, x.r[1]);  // f31c3
                x.mul(1, x.r[3]);  // f31c7
                x.mul(2, x.r[4]);  // f31cb
                x.r[4] = 0.0;  // f31cf
                x.add(0, x.r[5]);  // f31d2
                x.sub(1, x.r[2]);  // f31d6
                x.r[3] = x.r[0];  // f31da
                x.mul(0, h.f32_at(esi.wrapping_add(0x1b4)));  // f31dd
                x.mul(3, h.f32_at(esi.wrapping_add(0x1b0)));  // f31e5
                x.r[2] = x.r[1];  // f31ed
                x.mul(1, h.f32_at(esi.wrapping_add(0x1b0)));  // f31f0
                x.mul(2, h.f32_at(esi.wrapping_add(0x1b4)));  // f31f8
                x.add(0, x.r[1]);  // f3200
                h.put_f32(entry.wrapping_sub(0x14), x.r[0]);  // f3204
                x.r[0] = h.f32_at(esi.wrapping_add(0x370));  // f320a
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f3212
                x.sub(3, x.r[2]);  // f3215
                h.put_f32(entry.wrapping_sub(0x18), x.r[3]);  // f3219
                pc = if fl.jbe() { 0xf3718 } else { 0xf3225 };
            }
            0xf3225 => {
                ebx = (ebx & 0xffff_0000) | ((u32::from(h.read_u16(esi.wrapping_add(0x348)))) & 0xffff);  // f3225
                x.r[6] = h.f32_at(0x45dbc0);  // f322c
                eax = (eax & 0xffff_ff00) | (((ebx & 0xff)) & 0xff);  // f3234
                let (r, nf) = x86::shr(eax & 0xff, 0x4, 8, fl); fl = nf;  // f3236
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // f3236
                let (r, nf) = x86::logic((eax & 0xff) & 0x1, 8); fl = nf;  // f3239
                x.r[0] = x.r[6];  // f323b
                h.put_f32(entry.wrapping_sub(0x68), x.r[0]);  // f323e
                pc = if fl.zf { 0xf326b } else { 0xf3246 };
            }
            0xf3246 => {
                eax = edi;  // f3246
                {
                let call = x.pass(GuestCall::new(0xd1210).eax(eax), &[3, 4, 5, 6, 7]);  // f3248
                let r = h.call("unit scale d1210", call).await;  // f3248
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f3248
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // f3248
                }
                ecx = h.read_u32(entry.wrapping_sub(0x74));  // f324d
                x.r[1] = h.f32_at(ecx.wrapping_add(0x1d0));  // f3251
                x.sub(1, x.r[6]);  // f3259
                x.mul(0, x.r[1]);  // f325d
                x.add(0, x.r[6]);  // f3261
                h.put_f32(entry.wrapping_sub(0x68), x.r[0]);  // f3265
                pc = 0xf326b;
            }
            0xf326b => {
                f.ld(h.read_u32(entry.wrapping_sub(0x14)));  // f326b
                f.ld(h.read_u32(entry.wrapping_sub(0x18)));  // f326f
                f.patan();  // f3273
                f.ld_st(0);  // f3275
                f.abs();  // f3277
                f.op_mem(arith_op::SUBR, h.read_u32(0x4123ec));  // f3279
                f.op_mem(arith_op::MUL, h.read_u32(0x45e26c));  // f327f
                h.write_u32(entry.wrapping_sub(0x64), f.store(false));  // f3285
                f.abs();  // f3289
                h.write_u32(entry.wrapping_sub(0x58), f.store(true));  // f328b
                f.ld(h.read_u32(0x45dbd8));  // f328f
                f.xch(1);  // f3295
                fl = Fl::from_eflags(f.comip(1));  // f3297
                f.store_st(0, true);  // f3299
                pc = if fl.jbe() { 0xf32a5 } else { 0xf329d };
            }
            0xf329d => {
                h.put_f32(entry.wrapping_sub(0x70), x.r[6]);  // f329d
                pc = 0xf32b3;
            }
            0xf32a5 => {
                x.r[1] = h.f32_at(0x45dbcc);  // f32a5
                h.put_f32(entry.wrapping_sub(0x70), x.r[1]);  // f32ad
                pc = 0xf32b3;
            }
            0xf32b3 => {
                f.ld(h.read_u32(0x45dbc0));  // f32b3
                x.r[1] = h.f32_at(entry.wrapping_sub(0x64));  // f32b9
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f32bf
                f.op_mem(arith_op::SUB, h.read_u32(entry.wrapping_sub(0x58)));  // f32c2
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x70)));  // f32c6
                h.write_u32(entry.wrapping_sub(0x70), f.store(false));  // f32ca
                f.abs();  // f32ce
                h.write_u32(entry.wrapping_sub(0x4c), f.store(true));  // f32d0
                pc = if fl.jbe() { 0xf32da } else { 0xf32d6 };
            }
            0xf32d6 => {
                ecx = (ecx & 0xffff_ff00) | ((0x1) & 0xff);  // f32d6
                pc = 0xf32dc;
            }
            0xf32da => {
                let (r, nf) = x86::logic((ecx & 0xff) ^ (ecx & 0xff), 8); fl = nf;  // f32da
                ecx = (ecx & 0xffff_ff00) | ((r) & 0xff);  // f32da
                pc = 0xf32dc;
            }
            0xf32dc => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0x70));  // f32dc
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f32e2
                pc = if fl.jbe() { 0xf32eb } else { 0xf32e7 };
            }
            0xf32e7 => {
                edx = (edx & 0xffff_ff00) | ((0x1) & 0xff);  // f32e7
                pc = 0xf32ed;
            }
            0xf32eb => {
                let (r, nf) = x86::logic((edx & 0xff) ^ (edx & 0xff), 8); fl = nf;  // f32eb
                edx = (edx & 0xffff_ff00) | ((r) & 0xff);  // f32eb
                pc = 0xf32ed;
            }
            0xf32ed => {
                let (r, nf) = x86::logic((ecx & 0xff) & (ecx & 0xff), 8); fl = nf;  // f32ed
                eax = h.read_u32(entry.wrapping_sub(0x74));  // f32ef
                pc = if fl.zf { 0xf32ff } else { 0xf32f5 };
            }
            0xf32f5 => {
                x.r[7] = h.f32_at(eax.wrapping_add(0x1f4));  // f32f5
                pc = 0xf3307;
            }
            0xf32ff => {
                x.r[7] = h.f32_at(eax.wrapping_add(0x1f8));  // f32ff
                pc = 0xf3307;
            }
            0xf3307 => {
                let (r, nf) = x86::logic((edx & 0xff) & (edx & 0xff), 8); fl = nf;  // f3307
                pc = if fl.zf { 0xf3315 } else { 0xf330b };
            }
            0xf330b => {
                x.r[2] = h.f32_at(eax.wrapping_add(0x22c));  // f330b
                pc = 0xf331d;
            }
            0xf3315 => {
                x.r[2] = h.f32_at(eax.wrapping_add(0x230));  // f3315
                pc = 0xf331d;
            }
            0xf331d => {
                let (r, nf) = x86::sub(u32::from(h.read_u16(eax.wrapping_add(0x218))), 0x1, 16); fl = nf;  // f331d
                h.put_f32(entry.wrapping_sub(0x70), x.r[2]);  // f3325
                pc = if !fl.zf { 0xf3459 } else { 0xf3331 };
            }
            0xf3331 => {
                f.ld(h.read_u32(ebp.wrapping_add(0x10)));  // f3331
                x.r[2] = h.f32_at(0x45e604);  // f3334
                f.ld(h.read_u32(ebp.wrapping_add(0xc)));  // f333c
                x.r[0] = x.r[6];  // f333f
                f.ld(h.read_u32(ebp.wrapping_add(0x14)));  // f3342
                f.ld_st(1);  // f3345
                f.op_st(arith_op::MUL, 0, 2);  // f3347
                f.ld_st(3);  // f3349
                f.op_st(arith_op::MUL, 0, 4);  // f334b
                f.faddp();  // f334d
                f.sqrt();  // f334f
                f.store_st(3, true);  // f3351
                f.xch(1);  // f3353
                f.xch(2);  // f3355
                f.patan();  // f3357
                f.store_st(1, true);  // f3359
                h.write_u32(entry.wrapping_sub(0x64), f.store(true));  // f335b
                f.ld(h.read_u32(ebp.wrapping_add(0x1c)));  // f335f
                x.r[1] = h.f32_at(entry.wrapping_sub(0x64));  // f3362
                f.ld(h.read_u32(ebp.wrapping_add(0x18)));  // f3368
                x.mul(1, x.r[2]);  // f336b
                f.ld(h.read_u32(ebp.wrapping_add(0x20)));  // f336f
                x.mul(1, x.r[1]);  // f3372
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[6]));  // f3376
                f.ld_st(1);  // f3379
                f.op_st(arith_op::MUL, 0, 2);  // f337b
                f.ld_st(3);  // f337d
                f.op_st(arith_op::MUL, 0, 4);  // f337f
                f.faddp();  // f3381
                f.sqrt();  // f3383
                f.store_st(3, true);  // f3385
                f.xch(1);  // f3387
                f.xch(2);  // f3389
                f.patan();  // f338b
                f.store_st(1, true);  // f338d
                h.write_u32(entry.wrapping_sub(0x60), f.store(true));  // f338f
                pc = if fl.ja() { 0xf3398 } else { 0xf3395 };
            }
            0xf3395 => {
                x.r[0] = x.r[1];  // f3395
                pc = 0xf3398;
            }
            0xf3398 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0x60));  // f3398
                x.mul(1, x.r[2]);  // f339e
                x.mul(1, x.r[1]);  // f33a2
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[6]));  // f33a6
                x.r[2] = x.r[6];  // f33a9
                pc = if fl.ja() { 0xf33b1 } else { 0xf33ae };
            }
            0xf33ae => {
                x.r[2] = x.r[1];  // f33ae
                pc = 0xf33b1;
            }
            0xf33b1 => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f33b1
                pc = if fl.cf { 0xf33bb } else { 0xf33b6 };
            }
            0xf33b6 => {
                x.r[5] = x.r[0];  // f33b6
                pc = 0xf33c2;
            }
            0xf33bb => {
                x.r[5] = x.r[4];  // f33bb
                x.sub(5, x.r[0]);  // f33be
                pc = 0xf33c2;
            }
            0xf33c2 => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0x64));  // f33c2
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f33c8
                pc = if fl.jbe() { 0xf33d4 } else { 0xf33cd };
            }
            0xf33cd => {
                eax = 0x1;  // f33cd
                pc = 0xf33d6;
            }
            0xf33d4 => {
                let (r, nf) = x86::logic(eax ^ eax, 32); fl = nf;  // f33d4
                eax = r;  // f33d4
                pc = 0xf33d6;
            }
            0xf33d6 => {
                ecx = ecx & 0xff;  // f33d6
                let (r, nf) = x86::sub(ecx, eax, 32); fl = nf;  // f33d9
                x.r[1] = x.r[6];  // f33db
                pc = if fl.zf { 0xf33e8 } else { 0xf33e0 };
            }
            0xf33e0 => {
                x.r[1] = h.f32_at(0x45dbcc);  // f33e0
                pc = 0xf33e8;
            }
            0xf33e8 => {
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[4]));  // f33e8
                x.r[0] = h.f32_at(0x45e1f4);  // f33eb
                x.mul(1, x.r[5]);  // f33f3
                x.mul(1, x.r[7]);  // f33f7
                x.mul(1, x.r[0]);  // f33fb
                x.sub(7, x.r[1]);  // f33ff
                pc = if fl.cf { 0xf340a } else { 0xf3405 };
            }
            0xf3405 => {
                x.r[5] = x.r[2];  // f3405
                pc = 0xf3411;
            }
            0xf340a => {
                x.r[5] = x.r[4];  // f340a
                x.sub(5, x.r[2]);  // f340d
                pc = 0xf3411;
            }
            0xf3411 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0x60));  // f3411
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f3417
                pc = if fl.jbe() { 0xf3423 } else { 0xf341c };
            }
            0xf341c => {
                eax = 0x1;  // f341c
                pc = 0xf3425;
            }
            0xf3423 => {
                let (r, nf) = x86::logic(eax ^ eax, 32); fl = nf;  // f3423
                eax = r;  // f3423
                pc = 0xf3425;
            }
            0xf3425 => {
                edx = edx & 0xff;  // f3425
                let (r, nf) = x86::sub(edx, eax, 32); fl = nf;  // f3428
                x.r[1] = x.r[6];  // f342a
                pc = if fl.zf { 0xf3437 } else { 0xf342f };
            }
            0xf342f => {
                x.r[1] = h.f32_at(0x45dbcc);  // f342f
                pc = 0xf3437;
            }
            0xf3437 => {
                x.r[2] = h.f32_at(entry.wrapping_sub(0x70));  // f3437
                x.mul(1, x.r[5]);  // f343d
                x.mul(1, x.r[2]);  // f3441
                x.mul(1, x.r[0]);  // f3445
                x.r[0] = h.f32_at(entry.wrapping_sub(0x68));  // f3449
                x.sub(2, x.r[1]);  // f344f
                h.put_f32(entry.wrapping_sub(0x70), x.r[2]);  // f3453
                pc = 0xf3459;
            }
            0xf3459 => {
                x.mul(2, h.f32_at(entry.wrapping_sub(0x4c)));  // f3459
                x.mul(7, h.f32_at(entry.wrapping_sub(0x58)));  // f345f
                let (r, nf) = x86::shr(ebx & 0xff, 0x3, 8, fl); fl = nf;  // f3465
                ebx = (ebx & 0xffff_ff00) | ((r) & 0xff);  // f3465
                let (r, nf) = x86::logic((ebx & 0xff) & 0x1, 8); fl = nf;  // f3468
                x.add(2, x.r[7]);  // f346b
                pc = if fl.zf { 0xf3479 } else { 0xf3471 };
            }
            0xf3471 => {
                x.mul(2, h.f32_at(0x44ae88));  // f3471
                pc = 0xf3479;
            }
            0xf3479 => {
                x.mul(2, x.r[0]);  // f3479
                x.r[1] = x.r[2];  // f347d
                x.mul(2, h.f32_at(entry.wrapping_sub(0x14)));  // f3480
                x.mul(1, x.r[3]);  // f3486
                h.put_f32(entry.wrapping_sub(0x4c), x.r[1]);  // f348a
                x.sub(1, h.f32_at(entry.wrapping_sub(0x24)));  // f3490
                x.r[3] = x.r[1];  // f3496
                x.r[1] = x.r[6];  // f3499
                x.div(1, h.f32_at(entry.wrapping_sub(0x6c)));  // f349c
                x.r[0] = x.r[1];  // f34a2
                x.mul(0, x.r[3]);  // f34a5
                h.put_f32(entry.wrapping_sub(0x24), x.r[0]);  // f34a9
                x.r[0] = h.f32_at(esi.wrapping_add(0x1b0));  // f34af
                fl = Fl::from_compare(x.ucmp(x.r[0], x.r[4]));  // f34b7
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f34ba
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f34bb
                h.put_f32(entry.wrapping_sub(0x48), x.r[2]);  // f34be
                x.sub(2, h.f32_at(entry.wrapping_sub(0x20)));  // f34c4
                x.mul(1, x.r[2]);  // f34ca
                h.put_f32(entry.wrapping_sub(0x20), x.r[1]);  // f34ce
                h.put_f32(entry.wrapping_sub(0x1c), x.r[4]);  // f34d4
                pc = if fl.pf { 0xf352c } else { 0xf34dc };
            }
            0xf34dc => {
                x.r[0] = h.f32_at(esi.wrapping_add(0x1b4));  // f34dc
                fl = Fl::from_compare(x.ucmp(x.r[0], x.r[4]));  // f34e4
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f34e7
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f34e8
                pc = if fl.pf { 0xf352c } else { 0xf34ed };
            }
            0xf34ed => {
                f.ld(h.read_u32(entry.wrapping_sub(0x20)));  // f34ed
                let (r, nf) = x86::logic((eax & 0xff) ^ (eax & 0xff), 8); fl = nf;  // f34f1
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // f34f1
                f.chs();  // f34f3
                f.ld(h.read_u32(entry.wrapping_sub(0x24)));  // f34f5
                f.chs();  // f34f9
                pc = 0xf34fb;
            }
            0xf34fb => {
                f.patan();  // f34fb
                h.write_u32(entry.wrapping_sub(0x70), f.store(true));  // f34fd
                f.ld(h.read_u32(entry.wrapping_sub(0x70)));  // f3501
                x.r[0] = h.f32_at(entry.wrapping_sub(0x70));  // f3505
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f350b
                f.abs();  // f350e
                f.op_mem(arith_op::SUBR, h.read_u32(0x4123ec));  // f3510
                f.op_mem(arith_op::MUL, h.read_u32(0x45e26c));  // f3516
                f.abs();  // f351c
                h.write_u32(entry.wrapping_sub(0x60), f.store(true));  // f351e
                pc = if fl.jbe() { 0xf3538 } else { 0xf3524 };
            }
            0xf3524 => {
                h.put_f32(entry.wrapping_sub(0x58), x.r[6]);  // f3524
                pc = 0xf3546;
            }
            0xf352c => {
                f.ld(h.read_u32(entry.wrapping_sub(0x48)));  // f352c
                eax = (eax & 0xffff_ff00) | ((0x1) & 0xff);  // f3530
                f.ld(h.read_u32(entry.wrapping_sub(0x4c)));  // f3532
                pc = 0xf34fb;
            }
            0xf3538 => {
                x.r[0] = h.f32_at(0x45dbcc);  // f3538
                h.put_f32(entry.wrapping_sub(0x58), x.r[0]);  // f3540
                pc = 0xf3546;
            }
            0xf3546 => {
                f.ld(h.read_u32(0x45dbc0));  // f3546
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f354c
                f.op_mem(arith_op::SUB, h.read_u32(entry.wrapping_sub(0x60)));  // f354e
                eax = h.read_u32(entry.wrapping_sub(0x74));  // f3552
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x58)));  // f3556
                f.abs();  // f355a
                h.write_u32(entry.wrapping_sub(0x4c), f.store(true));  // f355c
                pc = if fl.zf { 0xf3574 } else { 0xf3562 };
            }
            0xf3562 => {
                x.r[2] = h.f32_at(eax.wrapping_add(0x1fc));  // f3562
                x.r[1] = h.f32_at(eax.wrapping_add(0x234));  // f356a
                pc = 0xf3584;
            }
            0xf3574 => {
                x.r[2] = h.f32_at(eax.wrapping_add(0x200));  // f3574
                x.r[1] = h.f32_at(eax.wrapping_add(0x238));  // f357c
                pc = 0xf3584;
            }
            0xf3584 => {
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(esi.wrapping_add(0x34f)))) & 0xff);  // f3584
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f358a
                x.mul(1, h.f32_at(entry.wrapping_sub(0x4c)));  // f358c
                x.mul(2, h.f32_at(entry.wrapping_sub(0x60)));  // f3592
                x.add(1, x.r[2]);  // f3598
                pc = if fl.jbe() { 0xf35df } else { 0xf359e };
            }
            0xf359e => {
                f.ld(args[2]);  // f359e
                f.abs();  // f35a5
                f.ld(h.read_u32(0x45e01c));  // f35a7
                f.xch(1);  // f35ad
                fl = Fl::from_eflags(f.comip(1));  // f35af
                f.store_st(0, true);  // f35b1
                pc = if fl.jbe() { 0xf35df } else { 0xf35b5 };
            }
            0xf35b5 => {
                x.r[0] = h.f32_at(0x45dc9c);  // f35b5
                eax = eax & 0xff;  // f35bd
                x.r[2] = (eax as i32) as f32;  // f35c0
                x.mul(2, h.f32_at(0x45dc1c));  // f35c4
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[0]));  // f35cc
                pc = if fl.jbe() { 0xf35d4 } else { 0xf35d1 };
            }
            0xf35d1 => {
                x.r[2] = x.r[0];  // f35d1
                pc = 0xf35d4;
            }
            0xf35d4 => {
                x.sub(6, x.r[2]);  // f35d4
                x.mul(6, x.r[1]);  // f35d8
                x.r[1] = x.r[6];  // f35dc
                pc = 0xf35df;
            }
            0xf35df => {
                x.mul(1, h.f32_at(entry.wrapping_sub(0x68)));  // f35df
                h.write_u32(entry.wrapping_sub(0x88), ecx);  // f35e5
                eax = entry.wrapping_sub(0x24);  // f35e6
                h.put_f32(entry.wrapping_sub(0x88), x.r[1]);  // f35ea
                eax = (eax & 0xffff_ff00) | u32::from(leaves::clamp_length(h, &mut x, eax, f32::from_bits(h.read_u32(entry.wrapping_sub(0x88)))));  // f35ef
                eax = (eax & 0xffff_0000) | ((u32::from(h.read_u16(esi.wrapping_add(0x352)))) & 0xffff);  // f35f4
                let (r, nf) = x86::logic((eax & 0xff) & 0x20, 8); fl = nf;  // f35fb
                x.r[1] = h.f32_at(entry.wrapping_sub(0x1c));  // f35fd
                x.r[2] = h.f32_at(entry.wrapping_sub(0x20));  // f3603
                x.r[3] = h.f32_at(entry.wrapping_sub(0x24));  // f3609
                pc = if fl.zf { 0xf361b } else { 0xf3611 };
            }
            0xf3611 => {
                x.r[0] = h.f32_at(0x45dbbc);  // f3611
                pc = 0xf3627;
            }
            0xf361b => {
                let (r, nf) = x86::logic((eax & 0xff) & 0x10, 8); fl = nf;  // f361b
                pc = if fl.zf { 0xf3633 } else { 0xf361f };
            }
            0xf361f => {
                x.r[0] = h.f32_at(0x45dc84);  // f361f
                pc = 0xf3627;
            }
            0xf3627 => {
                x.mul(3, x.r[0]);  // f3627
                x.mul(2, x.r[0]);  // f362b
                x.mul(1, x.r[0]);  // f362f
                pc = 0xf3633;
            }
            0xf3633 => {
                x.r[6] = h.f32_at(ebp.wrapping_add(0x8));  // f3633
                fl = Fl::from_compare(x.ucmp(x.r[6], h.f32_at(0x45dbc0)));  // f3638
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f363f
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f3640
                x.r[0] = x.r[3];  // f3643
                x.r[4] = x.r[2];  // f3646
                x.r[5] = x.r[1];  // f3649
                pc = if !fl.pf { 0xf3663 } else { 0xf364e };
            }
            0xf364e => {
                x.r[0] = x.r[6];  // f364e
                x.r[4] = x.r[6];  // f3651
                x.r[5] = x.r[6];  // f3654
                x.mul(0, x.r[3]);  // f3657
                x.mul(4, x.r[2]);  // f365b
                x.mul(5, x.r[1]);  // f365f
                pc = 0xf3663;
            }
            0xf3663 => {
                x.r[1] = h.f32_at(ebp.wrapping_add(0x24));  // f3663
                x.r[2] = h.f32_at(ebp.wrapping_add(0x18));  // f3668
                x.r[3] = h.f32_at(ebp.wrapping_add(0x1c));  // f366d
                x.mul(2, x.r[4]);  // f3672
                ebx = h.read_u32(0x4687a4);  // f3676
                x.mul(1, x.r[5]);  // f367c
                x.add(1, x.r[2]);  // f3680
                x.r[2] = h.f32_at(ebp.wrapping_add(0xc));  // f3684
                x.mul(3, x.r[4]);  // f3689
                x.mul(2, x.r[0]);  // f368d
                x.add(1, x.r[2]);  // f3691
                x.r[2] = h.f32_at(ebp.wrapping_add(0x28));  // f3695
                x.mul(2, x.r[5]);  // f369a
                x.add(2, x.r[3]);  // f369e
                x.r[3] = h.f32_at(ebp.wrapping_add(0x10));  // f36a2
                x.mul(3, x.r[0]);  // f36a7
                x.add(2, x.r[3]);  // f36ab
                x.r[3] = h.f32_at(ebp.wrapping_add(0x2c));  // f36af
                x.mul(3, x.r[5]);  // f36b4
                x.r[5] = h.f32_at(ebp.wrapping_add(0x20));  // f36b8
                x.mul(5, x.r[4]);  // f36bd
                x.r[4] = h.f32_at(ebp.wrapping_add(0x14));  // f36c1
                x.mul(4, x.r[0]);  // f36c6
                x.r[0] = h.f32_at(ebp.wrapping_add(0x6c));  // f36ca
                x.mul(0, h.f32_at(esi.wrapping_add(0x370)));  // f36cf
                x.add(3, x.r[5]);  // f36d7
                x.add(3, x.r[4]);  // f36db
                x.r[4] = x.r[0];  // f36df
                x.mul(4, x.r[1]);  // f36e2
                x.add(4, h.f32_at(entry.wrapping_sub(0x30)));  // f36e6
                x.r[1] = x.r[0];  // f36ec
                x.mul(1, x.r[2]);  // f36ef
                x.add(1, h.f32_at(entry.wrapping_sub(0x2c)));  // f36f3
                x.mul(0, x.r[3]);  // f36f9
                x.add(0, h.f32_at(entry.wrapping_sub(0x28)));  // f36fd
                h.put_f32(entry.wrapping_sub(0x30), x.r[4]);  // f3703
                x.r[4] = 0.0;  // f3709
                h.put_f32(entry.wrapping_sub(0x2c), x.r[1]);  // f370c
                h.put_f32(entry.wrapping_sub(0x28), x.r[0]);  // f3712
                pc = 0xf3718;
            }
            0xf3718 => {
                x.r[0] = h.f32_at(esi.wrapping_add(0x370));  // f3718
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f3720
                pc = if fl.jbe() { 0xf39a9 } else { 0xf3729 };
            }
            0xf3729 => {
                ecx = h.read_u32(entry.wrapping_sub(0x74));  // f3729
                eax = (eax & 0xffff_0000) | ((u32::from(h.read_u16(ecx.wrapping_add(0x218)))) & 0xffff);  // f372d
                let (r, nf) = x86::sub(eax & 0xffff, 0x1, 16); fl = nf;  // f3734
                pc = if fl.zf { 0xf3791 } else { 0xf373a };
            }
            0xf373a => {
                let (r, nf) = x86::sub(eax & 0xffff, 0x2, 16); fl = nf;  // f373a
                pc = if fl.zf { 0xf3791 } else { 0xf3740 };
            }
            0xf3740 => {
                let (r, nf) = x86::sub(eax & 0xffff, 0x3, 16); fl = nf;  // f3740
                pc = if fl.zf { 0xf3791 } else { 0xf3746 };
            }
            0xf3746 => {
                x.r[0] = h.f32_at(esi.wrapping_add(0x9c));  // f3746
                x.mul(0, h.f32_at(esi.wrapping_add(0x84)));  // f374e
                x.r[1] = h.f32_at(esi.wrapping_add(0x98));  // f3756
                x.mul(1, h.f32_at(esi.wrapping_add(0x80)));  // f375e
                x.r[6] = h.f32_at(0x45dddc);  // f3766
                x.r[7] = f32::from_bits(args[2]);  // f376e
                x.add(0, x.r[1]);  // f3777
                x.r[1] = h.f32_at(esi.wrapping_add(0x94));  // f377b
                x.mul(1, h.f32_at(esi.wrapping_add(0x7c)));  // f3783
                x.add(0, x.r[1]);  // f3788
                pc = 0xf3853;
            }
            0xf3791 => {
                x.r[0] = h.f32_at(esi.wrapping_add(0x84));  // f3791
                x.mul(0, h.f32_at(esi.wrapping_add(0x9c)));  // f3799
                x.r[1] = h.f32_at(esi.wrapping_add(0x80));  // f37a1
                x.mul(1, h.f32_at(esi.wrapping_add(0x98)));  // f37a9
                x.r[7] = f32::from_bits(args[2]);  // f37b1
                fl = Fl::from_compare(x.cmp(x.r[7], x.r[4]));  // f37ba
                x.r[6] = h.f32_at(0x45e600);  // f37bd
                x.add(0, x.r[1]);  // f37c5
                x.r[1] = h.f32_at(esi.wrapping_add(0x94));  // f37c9
                x.mul(1, h.f32_at(esi.wrapping_add(0x7c)));  // f37d1
                x.add(0, x.r[1]);  // f37d6
                x.add(0, h.f32_at(esi.wrapping_add(0x9c)));  // f37da
                x.mul(0, h.f32_at(0x45dbbc));  // f37e2
                h.put_f32(entry.wrapping_sub(0x68), x.r[6]);  // f37ea
                pc = if fl.jbe() { 0xf37f9 } else { 0xf37f2 };
            }
            0xf37f2 => {
                ecx = 0x1;  // f37f2
                pc = 0xf37fb;
            }
            0xf37f9 => {
                let (r, nf) = x86::logic(ecx ^ ecx, 32); fl = nf;  // f37f9
                ecx = r;  // f37f9
                pc = 0xf37fb;
            }
            0xf37fb => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f37fb
                pc = if fl.jbe() { 0xf3807 } else { 0xf3800 };
            }
            0xf3800 => {
                eax = 0x1;  // f3800
                pc = 0xf3809;
            }
            0xf3807 => {
                let (r, nf) = x86::logic(eax ^ eax, 32); fl = nf;  // f3807
                eax = r;  // f3807
                pc = 0xf3809;
            }
            0xf3809 => {
                let (r, nf) = x86::sub(ecx, eax, 32); fl = nf;  // f3809
                pc = if fl.zf { 0xf3859 } else { 0xf380d };
            }
            0xf380d => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f380d
                pc = if fl.cf { 0xf3817 } else { 0xf3812 };
            }
            0xf3812 => {
                x.r[1] = x.r[0];  // f3812
                pc = 0xf381e;
            }
            0xf3817 => {
                x.r[1] = x.r[4];  // f3817
                x.sub(1, x.r[0]);  // f381a
                pc = 0xf381e;
            }
            0xf381e => {
                x.r[2] = h.f32_at(0x45e01c);  // f381e
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[1]));  // f3826
                pc = if fl.jbe() { 0xf3830 } else { 0xf382b };
            }
            0xf382b => {
                x.r[1] = x.r[2];  // f382b
                pc = 0xf3840;
            }
            0xf3830 => {
                x.r[3] = h.f32_at(0x45dddc);  // f3830
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[3]));  // f3838
                pc = if fl.jbe() { 0xf3840 } else { 0xf383d };
            }
            0xf383d => {
                x.r[1] = x.r[3];  // f383d
                pc = 0xf3840;
            }
            0xf3840 => {
                x.sub(1, x.r[2]);  // f3840
                x.mul(1, h.f32_at(0x45e564));  // f3844
                x.add(1, x.r[6]);  // f384c
                x.r[6] = x.r[1];  // f3850
                pc = 0xf3853;
            }
            0xf3853 => {
                h.put_f32(entry.wrapping_sub(0x68), x.r[6]);  // f3853
                pc = 0xf3859;
            }
            0xf3859 => {
                fl = Fl::from_compare(x.ucmp(x.r[7], x.r[4]));  // f3859
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f385c
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f385d
                pc = if !fl.pf { 0xf387b } else { 0xf3862 };
            }
            0xf3862 => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[7]));  // f3862
                pc = if fl.jbe() { 0xf3871 } else { 0xf3867 };
            }
            0xf3867 => {
                h.write_u32(entry.wrapping_sub(0x70), 0xffffffff);  // f3867
                pc = 0xf3883;
            }
            0xf3871 => {
                h.write_u32(entry.wrapping_sub(0x70), 0x1);  // f3871
                pc = 0xf3883;
            }
            0xf387b => {
                h.write_u32(entry.wrapping_sub(0x70), 0x0);  // f387b
                pc = 0xf3883;
            }
            0xf3883 => {
                f.ld(args[2]);  // f3883
                fl = Fl::from_compare(x.ucmp(x.r[7], x.r[4]));  // f388a
                f.abs();  // f388d
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f388f
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f3890
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x68)));  // f3893
                f.op_st(arith_op::ADD, 0, 0);  // f3897
                f.sqrt();  // f3899
                f.op_i32(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x70)));  // f389b
                h.write_u32(entry.wrapping_sub(0x4c), f.store(true));  // f389f
                pc = if !fl.pf { 0xf38b6 } else { 0xf38a5 };
            }
            0xf38a5 => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[7]));  // f38a5
                pc = if fl.jbe() { 0xf38af } else { 0xf38aa };
            }
            0xf38aa => {
                let (r, nf) = x86::logic(ecx | 0xffffffff, 32); fl = nf;  // f38aa
                ecx = r;  // f38aa
                pc = 0xf38b8;
            }
            0xf38af => {
                ecx = 0x1;  // f38af
                pc = 0xf38b8;
            }
            0xf38b6 => {
                let (r, nf) = x86::logic(ecx ^ ecx, 32); fl = nf;  // f38b6
                ecx = r;  // f38b6
                pc = 0xf38b8;
            }
            0xf38b8 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0x4c));  // f38b8
                fl = Fl::from_compare(x.ucmp(x.r[1], x.r[4]));  // f38be
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f38c1
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f38c2
                pc = if !fl.pf { 0xf38da } else { 0xf38c7 };
            }
            0xf38c7 => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[1]));  // f38c7
                pc = if fl.jbe() { 0xf38d3 } else { 0xf38cc };
            }
            0xf38cc => {
                eax = 0xffffffff;  // f38cc
                pc = 0xf38dc;
            }
            0xf38d3 => {
                eax = 0x1;  // f38d3
                pc = 0xf38dc;
            }
            0xf38da => {
                let (r, nf) = x86::logic(eax ^ eax, 32); fl = nf;  // f38da
                eax = r;  // f38da
                pc = 0xf38dc;
            }
            0xf38dc => {
                let (r, nf) = x86::sub(ecx, eax, 32); fl = nf;  // f38dc
                pc = if !fl.zf { 0xf392a } else { 0xf38e0 };
            }
            0xf38e0 => {
                fl = Fl::from_compare(x.cmp(x.r[7], x.r[4]));  // f38e0
                pc = if fl.cf { 0xf38ea } else { 0xf38e5 };
            }
            0xf38e5 => {
                x.r[5] = x.r[7];  // f38e5
                pc = 0xf38f1;
            }
            0xf38ea => {
                x.r[5] = x.r[4];  // f38ea
                x.sub(5, x.r[7]);  // f38ed
                pc = 0xf38f1;
            }
            0xf38f1 => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f38f1
                pc = if fl.cf { 0xf38fb } else { 0xf38f6 };
            }
            0xf38f6 => {
                x.r[2] = x.r[1];  // f38f6
                pc = 0xf3902;
            }
            0xf38fb => {
                x.r[2] = x.r[4];  // f38fb
                x.sub(2, x.r[1]);  // f38fe
                pc = 0xf3902;
            }
            0xf3902 => {
                x.r[3] = h.f32_at(entry.wrapping_sub(0x6c));  // f3902
                x.mul(2, x.r[3]);  // f3908
                x.mul(2, h.f32_at(0x45dc0c));  // f390c
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[5]));  // f3914
                pc = if fl.jbe() { 0xf3930 } else { 0xf3919 };
            }
            0xf3919 => {
                x.r[1] = x.r[7];  // f3919
                x.div(1, x.r[3]);  // f391c
                x.mul(1, h.f32_at(0x45dbbc));  // f3920
                pc = 0xf3930;
            }
            0xf392a => {
                x.r[3] = h.f32_at(entry.wrapping_sub(0x6c));  // f392a
                pc = 0xf3930;
            }
            0xf3930 => {
                x.sub(1, x.r[0]);  // f3930
                x.r[0] = x.r[4];  // f3934
                x.div(1, x.r[3]);  // f3937
                x.sub(0, x.r[6]);  // f393b
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[1]));  // f393f
                pc = if fl.jbe() { 0xf3949 } else { 0xf3944 };
            }
            0xf3944 => {
                x.r[1] = x.r[0];  // f3944
                pc = 0xf3951;
            }
            0xf3949 => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[6]));  // f3949
                pc = if fl.jbe() { 0xf3951 } else { 0xf394e };
            }
            0xf394e => {
                x.r[1] = x.r[6];  // f394e
                pc = 0xf3951;
            }
            0xf3951 => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x5c));  // f3951
                x.r[5] = h.f32_at(esi.wrapping_add(0x7c));  // f3956
                x.r[7] = h.f32_at(esi.wrapping_add(0x80));  // f395b
                x.mul(0, x.r[1]);  // f3963
                x.mul(0, h.f32_at(esi.wrapping_add(0x370)));  // f3967
                x.r[1] = h.f32_at(esi.wrapping_add(0x84));  // f396f
                x.mul(5, x.r[0]);  // f3977
                x.add(5, h.f32_at(entry.wrapping_sub(0x3c)));  // f397b
                x.mul(7, x.r[0]);  // f3981
                x.add(7, h.f32_at(entry.wrapping_sub(0x38)));  // f3985
                x.mul(1, x.r[0]);  // f398b
                x.add(1, h.f32_at(entry.wrapping_sub(0x34)));  // f398f
                h.put_f32(entry.wrapping_sub(0x3c), x.r[5]);  // f3995
                h.put_f32(entry.wrapping_sub(0x38), x.r[7]);  // f399b
                h.put_f32(entry.wrapping_sub(0x34), x.r[1]);  // f39a1
                pc = 0xf39b5;
            }
            0xf39a9 => {
                x.r[7] = h.f32_at(entry.wrapping_sub(0x38));  // f39a9
                x.r[5] = h.f32_at(entry.wrapping_sub(0x3c));  // f39af
                pc = 0xf39b5;
            }
            0xf39b5 => {
                x.r[0] = h.f32_at(0x45dbc0);  // f39b5
                fl = Fl::from_compare(x.cmp(x.r[0], h.f32_at(esi.wrapping_add(0x370))));  // f39bd
                pc = if fl.jbe() { 0xf3d6d } else { 0xf39ca };
            }
            0xf39ca => {
                x.r[0] = h.f32_at(esi.wrapping_add(0x78));  // f39ca
                x.mul(0, h.f32_at(esi.wrapping_add(0x80)));  // f39cf
                x.r[1] = h.f32_at(esi.wrapping_add(0x74));  // f39d7
                x.mul(1, h.f32_at(esi.wrapping_add(0x84)));  // f39dc
                edi = h.read_u32(0x468774);  // f39e4
                eax = h.read_u32(edi.wrapping_add(0x4));  // f39ea
                edx = h.read_u32(edi);  // f39ed
                ecx = h.read_u32(esi.wrapping_add(0x70));  // f39ef
                x.sub(0, x.r[1]);  // f39f2
                x.r[1] = h.f32_at(esi.wrapping_add(0x78));  // f39f6
                x.mul(1, h.f32_at(esi.wrapping_add(0x7c)));  // f39fb
                h.put_f32(entry.wrapping_sub(0x24), x.r[0]);  // f3a00
                x.r[0] = h.f32_at(esi.wrapping_add(0x70));  // f3a06
                x.mul(0, h.f32_at(esi.wrapping_add(0x84)));  // f3a0b
                x.sub(0, x.r[1]);  // f3a13
                x.r[1] = h.f32_at(esi.wrapping_add(0x70));  // f3a17
                x.mul(1, h.f32_at(esi.wrapping_add(0x80)));  // f3a1c
                h.put_f32(entry.wrapping_sub(0x20), x.r[0]);  // f3a24
                x.r[0] = h.f32_at(esi.wrapping_add(0x74));  // f3a2a
                x.mul(0, h.f32_at(esi.wrapping_add(0x7c)));  // f3a2f
                h.write_u32(entry.wrapping_sub(0x54), eax);  // f3a34
                eax = h.read_u32(entry.wrapping_sub(0x24));  // f3a38
                h.write_u32(entry.wrapping_sub(0x58), edx);  // f3a3c
                edx = h.read_u32(esi.wrapping_add(0x74));  // f3a40
                h.write_u32(entry.wrapping_sub(0x4c), ecx);  // f3a43
                ecx = h.read_u32(entry.wrapping_sub(0x20));  // f3a47
                h.write_u32(entry.wrapping_sub(0x60), eax);  // f3a4b
                x.sub(0, x.r[1]);  // f3a4f
                eax = entry.wrapping_sub(0x4c);  // f3a53
                h.put_f32(entry.wrapping_sub(0x1c), x.r[0]);  // f3a57
                h.write_u32(entry.wrapping_sub(0x48), edx);  // f3a5d
                h.write_u32(entry.wrapping_sub(0x5c), ecx);  // f3a61
                leaves::normalise2(h, &mut x, eax);  // f3a65
                eax = entry.wrapping_sub(0x60);  // f3a6a
                leaves::normalise2(h, &mut x, eax);  // f3a6e
                x.r[0] = h.f32_at(esi.wrapping_add(0x84));  // f3a73
                x.r[3] = 0.0;  // f3a7b
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[3]));  // f3a7e
                pc = if fl.jbe() { 0xf3c74 } else { 0xf3a87 };
            }
            0xf3a87 => {
                x.r[6] = h.f32_at(entry.wrapping_sub(0x48));  // f3a87
                x.r[1] = h.f32_at(entry.wrapping_sub(0x4c));  // f3a8d
                x.r[4] = h.f32_at(esi.wrapping_add(0x80));  // f3a93
                x.r[0] = h.f32_at(esi.wrapping_add(0x7c));  // f3a9b
                x.r[7] = h.f32_at(entry.wrapping_sub(0x5c));  // f3aa0
                x.r[2] = h.f32_at(entry.wrapping_sub(0x60));  // f3aa6
                x.r[5] = h.f32_at(esi.wrapping_add(0x80));  // f3aac
                edx = h.read_u32(edi);  // f3ab4
                eax = h.read_u32(edi.wrapping_add(0x4));  // f3ab6
                x.mul(0, x.r[1]);  // f3ab9
                x.mul(1, h.f32_at(esi.wrapping_add(0x94)));  // f3abd
                x.mul(4, x.r[6]);  // f3ac5
                x.add(4, x.r[0]);  // f3ac9
                x.r[0] = h.f32_at(esi.wrapping_add(0x7c));  // f3acd
                x.mul(0, x.r[2]);  // f3ad2
                x.mul(2, h.f32_at(esi.wrapping_add(0x94)));  // f3ad6
                x.mul(5, x.r[7]);  // f3ade
                x.add(5, x.r[0]);  // f3ae2
                x.r[0] = h.f32_at(esi.wrapping_add(0x98));  // f3ae6
                x.mul(0, x.r[7]);  // f3aee
                x.add(0, x.r[2]);  // f3af2
                x.r[2] = h.f32_at(esi.wrapping_add(0x98));  // f3af6
                x.mul(2, x.r[6]);  // f3afe
                x.add(2, x.r[1]);  // f3b02
                x.r[1] = x.r[3];  // f3b06
                x.sub(1, x.r[2]);  // f3b09
                h.write_u32(entry.wrapping_sub(0x4c), edx);  // f3b0d
                x.r[2] = h.f32_at(entry.wrapping_sub(0x4c));  // f3b11
                x.sub(2, x.r[4]);  // f3b17
                h.write_u32(entry.wrapping_sub(0x48), eax);  // f3b1b
                x.r[4] = h.f32_at(entry.wrapping_sub(0x48));  // f3b1f
                x.sub(4, x.r[5]);  // f3b25
                x.r[5] = h.f32_at(0x45dbbc);  // f3b29
                x.mul(0, x.r[5]);  // f3b31
                x.sub(2, x.r[0]);  // f3b35
                x.mul(1, x.r[5]);  // f3b39
                x.r[5] = h.f32_at(entry.wrapping_sub(0x18));  // f3b3d
                x.r[0] = x.r[2];  // f3b43
                x.mul(0, x.r[5]);  // f3b46
                fl = Fl::from_compare(x.ucmp(x.r[0], x.r[3]));  // f3b4a
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f3b4d
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f3b4e
                x.sub(4, x.r[1]);  // f3b51
                h.put_f32(entry.wrapping_sub(0x4c), x.r[2]);  // f3b55
                h.put_f32(entry.wrapping_sub(0x48), x.r[4]);  // f3b5b
                pc = if !fl.pf { 0xf3b7c } else { 0xf3b63 };
            }
            0xf3b63 => {
                fl = Fl::from_compare(x.cmp(x.r[3], x.r[0]));  // f3b63
                pc = if fl.jbe() { 0xf3b72 } else { 0xf3b68 };
            }
            0xf3b68 => {
                h.write_u32(entry.wrapping_sub(0x68), 0xffffffff);  // f3b68
                pc = 0xf3b84;
            }
            0xf3b72 => {
                h.write_u32(entry.wrapping_sub(0x68), 0x1);  // f3b72
                pc = 0xf3b84;
            }
            0xf3b7c => {
                h.write_u32(entry.wrapping_sub(0x68), 0x0);  // f3b7c
                pc = 0xf3b84;
            }
            0xf3b84 => {
                f.ld(h.read_u32(entry.wrapping_sub(0x4c)));  // f3b84
                x.r[0] = x.r[4];  // f3b88
                x.mul(0, h.f32_at(entry.wrapping_sub(0x14)));  // f3b8b
                f.abs();  // f3b91
                f.op_i32(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x68)));  // f3b93
                fl = Fl::from_compare(x.ucmp(x.r[0], x.r[3]));  // f3b97
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f3b9a
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f3b9b
                h.write_u32(entry.wrapping_sub(0x60), f.store(true));  // f3b9e
                pc = if !fl.pf { 0xf3bbd } else { 0xf3ba4 };
            }
            0xf3ba4 => {
                fl = Fl::from_compare(x.cmp(x.r[3], x.r[0]));  // f3ba4
                pc = if fl.jbe() { 0xf3bb3 } else { 0xf3ba9 };
            }
            0xf3ba9 => {
                h.write_u32(entry.wrapping_sub(0x68), 0xffffffff);  // f3ba9
                pc = 0xf3bc5;
            }
            0xf3bb3 => {
                h.write_u32(entry.wrapping_sub(0x68), 0x1);  // f3bb3
                pc = 0xf3bc5;
            }
            0xf3bbd => {
                h.write_u32(entry.wrapping_sub(0x68), 0x0);  // f3bbd
                pc = 0xf3bc5;
            }
            0xf3bc5 => {
                f.ld(h.read_u32(entry.wrapping_sub(0x48)));  // f3bc5
                x.r[1] = h.f32_at(entry.wrapping_sub(0x60));  // f3bc9
                x.r[7] = h.f32_at(0x45dbc0);  // f3bcf
                f.abs();  // f3bd7
                x.r[0] = h.f32_at(0x44ae90);  // f3bd9
                x.r[6] = h.f32_at(0x45dbf4);  // f3be1
                f.op_i32(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x68)));  // f3be9
                x.add(1, x.r[7]);  // f3bed
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[1]));  // f3bf1
                h.write_u32(entry.wrapping_sub(0x5c), f.store(true));  // f3bf4
                pc = if fl.jbe() { 0xf3bff } else { 0xf3bfa };
            }
            0xf3bfa => {
                x.r[1] = x.r[0];  // f3bfa
                pc = 0xf3c07;
            }
            0xf3bff => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[6]));  // f3bff
                pc = if fl.jbe() { 0xf3c07 } else { 0xf3c04 };
            }
            0xf3c04 => {
                x.r[1] = x.r[6];  // f3c04
                pc = 0xf3c07;
            }
            0xf3c07 => {
                x.r[6] = h.f32_at(0x45e5fc);  // f3c07
                x.mul(1, x.r[5]);  // f3c0f
                x.r[5] = h.f32_at(entry.wrapping_sub(0x5c));  // f3c13
                x.add(5, x.r[7]);  // f3c19
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[5]));  // f3c1d
                x.mul(1, x.r[6]);  // f3c20
                x.add(1, h.f32_at(entry.wrapping_sub(0x58)));  // f3c24
                pc = if fl.ja() { 0xf3c3c } else { 0xf3c2c };
            }
            0xf3c2c => {
                x.r[0] = h.f32_at(0x45dbf4);  // f3c2c
                fl = Fl::from_compare(x.cmp(x.r[5], x.r[0]));  // f3c34
                pc = if fl.ja() { 0xf3c3c } else { 0xf3c39 };
            }
            0xf3c39 => {
                x.r[0] = x.r[5];  // f3c39
                pc = 0xf3c3c;
            }
            0xf3c3c => {
                x.mul(0, h.f32_at(entry.wrapping_sub(0x14)));  // f3c3c
                x.mul(0, x.r[6]);  // f3c42
                x.add(0, h.f32_at(entry.wrapping_sub(0x54)));  // f3c46
                x.r[5] = x.r[0];  // f3c4c
                x.r[0] = x.r[7];  // f3c4f
                x.sub(0, h.f32_at(esi.wrapping_add(0x84)));  // f3c52
                x.mul(0, h.f32_at(0x45e5f8));  // f3c5a
                x.mul(2, x.r[0]);  // f3c62
                x.mul(4, x.r[0]);  // f3c66
                x.add(2, x.r[1]);  // f3c6a
                x.add(4, x.r[5]);  // f3c6e
                pc = 0xf3ca4;
            }
            0xf3c74 => {
                x.r[0] = h.f32_at(0x45e5fc);  // f3c74
                x.r[2] = h.f32_at(entry.wrapping_sub(0x18));  // f3c7c
                x.r[4] = h.f32_at(entry.wrapping_sub(0x14));  // f3c82
                x.r[7] = h.f32_at(0x45dbc0);  // f3c88
                x.mul(2, x.r[0]);  // f3c90
                x.add(2, h.f32_at(entry.wrapping_sub(0x58)));  // f3c94
                x.mul(4, x.r[0]);  // f3c9a
                x.add(4, h.f32_at(entry.wrapping_sub(0x54)));  // f3c9e
                pc = 0xf3ca4;
            }
            0xf3ca4 => {
                edx = h.read_u32(ebx.wrapping_add(0x4));  // f3ca4
                x.r[1] = h.f32_at(ebp.wrapping_add(0x4c));  // f3ca7
                x.r[0] = h.f32_at(entry.wrapping_sub(0x20));  // f3cac
                eax = h.read_u32(ebx.wrapping_add(0x8));  // f3cb2
                ecx = h.read_u32(ebx);  // f3cb5
                x.mul(1, x.r[2]);  // f3cb7
                x.mul(0, x.r[1]);  // f3cbb
                h.write_u32(entry.wrapping_sub(0x14), edx);  // f3cbf
                x.add(0, h.f32_at(entry.wrapping_sub(0x14)));  // f3cc3
                x.r[5] = x.r[0];  // f3cc9
                x.r[0] = h.f32_at(entry.wrapping_sub(0x1c));  // f3ccc
                x.mul(0, x.r[1]);  // f3cd2
                h.write_u32(entry.wrapping_sub(0x10), eax);  // f3cd6
                x.add(0, h.f32_at(entry.wrapping_sub(0x10)));  // f3cda
                x.r[6] = x.r[0];  // f3ce0
                x.r[0] = h.f32_at(ebp.wrapping_add(0x3c));  // f3ce3
                x.mul(0, x.r[4]);  // f3ce8
                x.r[4] = 0.0;  // f3cec
                x.sub(3, x.r[0]);  // f3cef
                x.r[2] = x.r[1];  // f3cf3
                x.mul(2, h.f32_at(entry.wrapping_sub(0x24)));  // f3cf6
                x.r[1] = h.f32_at(esi.wrapping_add(0x74));  // f3cfc
                x.r[0] = x.r[3];  // f3d01
                x.mul(0, h.f32_at(esi.wrapping_add(0x70)));  // f3d04
                h.write_u32(entry.wrapping_sub(0x18), ecx);  // f3d09
                x.add(2, h.f32_at(entry.wrapping_sub(0x18)));  // f3d0d
                x.add(0, x.r[2]);  // f3d13
                x.r[2] = h.f32_at(esi.wrapping_add(0x78));  // f3d17
                x.mul(1, x.r[3]);  // f3d1c
                x.mul(2, x.r[3]);  // f3d20
                x.add(1, x.r[5]);  // f3d24
                x.r[3] = x.r[7];  // f3d28
                x.sub(3, h.f32_at(esi.wrapping_add(0x370)));  // f3d2b
                x.add(2, x.r[6]);  // f3d33
                x.mul(0, x.r[3]);  // f3d37
                x.add(0, h.f32_at(entry.wrapping_sub(0x3c)));  // f3d3b
                x.mul(1, x.r[3]);  // f3d41
                x.add(1, h.f32_at(entry.wrapping_sub(0x38)));  // f3d45
                x.mul(2, x.r[3]);  // f3d4b
                x.add(2, h.f32_at(entry.wrapping_sub(0x34)));  // f3d4f
                h.put_f32(entry.wrapping_sub(0x3c), x.r[0]);  // f3d55
                h.put_f32(entry.wrapping_sub(0x38), x.r[1]);  // f3d5b
                h.put_f32(entry.wrapping_sub(0x34), x.r[2]);  // f3d61
                x.r[7] = x.r[1];  // f3d67
                x.r[5] = x.r[0];  // f3d6a
                pc = 0xf3d6d;
            }
            0xf3d6d => {
                ecx = (ecx & 0xffff_ff00) | ((u32::from(h.read_u8(esi.wrapping_add(0x348)))) & 0xff);  // f3d6d
                let (r, nf) = x86::shr(ecx & 0xff, 0x3, 8, fl); fl = nf;  // f3d73
                ecx = (ecx & 0xffff_ff00) | ((r) & 0xff);  // f3d73
                let (r, nf) = x86::logic((ecx & 0xff) & 0x1, 8); fl = nf;  // f3d76
                pc = if fl.zf { 0xf401e } else { 0xf3d7f };
            }
            0xf3d7f => {
                x.r[1] = h.f32_at(esi.wrapping_add(0x74));  // f3d7f
                x.mul(1, h.f32_at(entry.wrapping_sub(0x8)));  // f3d84
                x.r[0] = h.f32_at(esi.wrapping_add(0x78));  // f3d8a
                x.mul(0, h.f32_at(entry.wrapping_sub(0x4)));  // f3d8f
                edx = h.read_u32(entry.wrapping_sub(0x74));  // f3d98
                x.add(1, x.r[0]);  // f3d9c
                x.r[0] = h.f32_at(entry.wrapping_sub(0xc));  // f3da0
                x.mul(0, h.f32_at(esi.wrapping_add(0x70)));  // f3da6
                x.add(1, x.r[0]);  // f3dab
                x.div(1, h.f32_at(edx.wrapping_add(0x1f4)));  // f3daf
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[1]));  // f3db7
                pc = if fl.jbe() { 0xf3dc1 } else { 0xf3dbc };
            }
            0xf3dbc => {
                x.r[1] = x.r[4];  // f3dbc
                pc = 0xf3dd1;
            }
            0xf3dc1 => {
                x.r[0] = h.f32_at(0x45dbc0);  // f3dc1
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f3dc9
                pc = if fl.jbe() { 0xf3dd1 } else { 0xf3dce };
            }
            0xf3dce => {
                x.r[1] = x.r[0];  // f3dce
                pc = 0xf3dd1;
            }
            0xf3dd1 => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f3dd1
                x.r[6] = h.f32_at(esi.wrapping_add(0x78));  // f3dd4
                x.r[0] = h.f32_at(esi.wrapping_add(0x74));  // f3dd9
                x.mul(0, h.f32_at(esi.wrapping_add(0x84)));  // f3dde
                x.mul(6, h.f32_at(esi.wrapping_add(0x80)));  // f3de6
                x.r[3] = h.f32_at(esi.wrapping_add(0x70));  // f3dee
                x.mul(3, h.f32_at(esi.wrapping_add(0x84)));  // f3df3
                x.r[2] = h.f32_at(esi.wrapping_add(0x7c));  // f3dfb
                x.mul(2, h.f32_at(esi.wrapping_add(0x74)));  // f3e00
                edi = h.read_u32(0x4687b0);  // f3e05
                x.sub(6, x.r[0]);  // f3e0b
                x.r[0] = h.f32_at(esi.wrapping_add(0x7c));  // f3e0f
                x.mul(0, h.f32_at(esi.wrapping_add(0x78)));  // f3e14
                x.sub(3, x.r[0]);  // f3e19
                x.r[0] = h.f32_at(esi.wrapping_add(0x70));  // f3e1d
                x.mul(0, h.f32_at(esi.wrapping_add(0x80)));  // f3e22
                x.sub(2, x.r[0]);  // f3e2a
                pc = if fl.jbe() { 0xf3ee6 } else { 0xf3e34 };
            }
            0xf3e34 => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x4c));  // f3e34
                x.mul(0, x.r[1]);  // f3e39
                x.mul(0, h.f32_at(esi.wrapping_add(0x370)));  // f3e3d
                x.mul(0, h.f32_at(0x45e5f4));  // f3e45
                x.r[7] = x.r[0];  // f3e4d
                x.mul(7, x.r[6]);  // f3e50
                x.add(7, x.r[5]);  // f3e54
                x.r[5] = x.r[3];  // f3e58
                x.mul(5, x.r[0]);  // f3e5b
                x.add(5, h.f32_at(entry.wrapping_sub(0x38)));  // f3e5f
                h.put_f32(entry.wrapping_sub(0x38), x.r[5]);  // f3e65
                x.r[5] = x.r[2];  // f3e6b
                x.mul(5, x.r[0]);  // f3e6e
                x.r[0] = h.f32_at(ebp.wrapping_add(0x6c));  // f3e72
                x.add(5, h.f32_at(entry.wrapping_sub(0x34)));  // f3e77
                x.mul(0, x.r[1]);  // f3e7d
                x.mul(0, h.f32_at(esi.wrapping_add(0x370)));  // f3e81
                x.mul(0, h.f32_at(0x45e5f0));  // f3e89
                x.r[1] = x.r[0];  // f3e91
                x.mul(1, h.f32_at(edi));  // f3e94
                x.add(1, h.f32_at(entry.wrapping_sub(0x30)));  // f3e98
                h.put_f32(entry.wrapping_sub(0x30), x.r[1]);  // f3e9e
                x.r[1] = h.f32_at(edi.wrapping_add(0x4));  // f3ea4
                x.mul(1, x.r[0]);  // f3ea9
                x.add(1, h.f32_at(entry.wrapping_sub(0x2c)));  // f3ead
                h.put_f32(entry.wrapping_sub(0x2c), x.r[1]);  // f3eb3
                x.r[1] = h.f32_at(edi.wrapping_add(0x8));  // f3eb9
                h.put_f32(entry.wrapping_sub(0x3c), x.r[7]);  // f3ebe
                x.r[7] = h.f32_at(entry.wrapping_sub(0x38));  // f3ec4
                x.mul(1, x.r[0]);  // f3eca
                x.add(1, h.f32_at(entry.wrapping_sub(0x28)));  // f3ece
                h.put_f32(entry.wrapping_sub(0x34), x.r[5]);  // f3ed4
                x.r[5] = h.f32_at(entry.wrapping_sub(0x3c));  // f3eda
                h.put_f32(entry.wrapping_sub(0x28), x.r[1]);  // f3ee0
                pc = 0xf3ee6;
            }
            0xf3ee6 => {
                ebx = (ebx & 0xffff_ff00) | ((u32::from(h.read_u8(esi.wrapping_add(0x34c)))) & 0xff);  // f3ee6
                let (r, nf) = x86::logic((ebx & 0xff) & (ebx & 0xff), 8); fl = nf;  // f3eec
                pc = if fl.jbe() { 0xf401e } else { 0xf3ef4 };
            }
            0xf3ef4 => {
                x.r[1] = x.r[2];  // f3ef4
                x.mul(1, h.f32_at(edi.wrapping_add(0x4)));  // f3ef7
                x.mul(2, h.f32_at(edi));  // f3efc
                x.r[0] = x.r[3];  // f3f00
                x.mul(0, h.f32_at(edi.wrapping_add(0x8)));  // f3f03
                x.mul(3, h.f32_at(edi));  // f3f08
                x.sub(0, x.r[1]);  // f3f0c
                h.put_f32(entry.wrapping_sub(0xc), x.r[0]);  // f3f10
                x.r[0] = x.r[6];  // f3f16
                x.mul(0, h.f32_at(edi.wrapping_add(0x8)));  // f3f19
                x.sub(2, x.r[0]);  // f3f1e
                x.r[0] = h.f32_at(edi.wrapping_add(0x4));  // f3f22
                x.mul(0, x.r[6]);  // f3f27
                x.sub(0, x.r[3]);  // f3f2b
                eax = entry.wrapping_sub(0xc);  // f3f2f
                h.put_f32(entry.wrapping_sub(0x8), x.r[2]);  // f3f33
                h.put_f32(entry.wrapping_sub(0x4), x.r[0]);  // f3f39
                {
                let call = x.pass(GuestCall::new(0x30bf0).eax(eax), &[3, 4, 5, 6, 7]);  // f3f42
                let r = h.call("normalise 30bf0", call).await;  // f3f42
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f3f42
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // f3f42
                }
                fl = Fl::from_compare(x.cmp(x.r[0], h.f32_at(0x45dbd8)));  // f3f47
                pc = if fl.jbe() { 0xf400f } else { 0xf3f54 };
            }
            0xf3f54 => {
                x.r[0] = h.f32_at(0x45dbc0);  // f3f54
                eax = ebx & 0xff;  // f3f5c
                x.r[2] = (eax as i32) as f32;  // f3f5f
                x.mul(2, h.f32_at(entry.wrapping_sub(0x6c)));  // f3f63
                x.r[1] = x.r[0];  // f3f69
                x.sub(1, x.r[2]);  // f3f6c
                x.r[2] = 0.0;  // f3f70
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[1]));  // f3f73
                pc = if fl.jbe() { 0xf3f7d } else { 0xf3f78 };
            }
            0xf3f78 => {
                x.r[1] = x.r[2];  // f3f78
                pc = 0xf3f85;
            }
            0xf3f7d => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f3f7d
                pc = if fl.jbe() { 0xf3f85 } else { 0xf3f82 };
            }
            0xf3f82 => {
                x.r[1] = x.r[0];  // f3f82
                pc = 0xf3f85;
            }
            0xf3f85 => {
                x.sub(0, h.f32_at(esi.wrapping_add(0x370)));  // f3f85
                x.mul(0, h.f32_at(ebp.wrapping_add(0x6c)));  // f3f8d
                x.r[2] = h.f32_at(entry.wrapping_sub(0xc));  // f3f92
                x.r[3] = h.f32_at(entry.wrapping_sub(0x8));  // f3f98
                x.r[4] = h.f32_at(entry.wrapping_sub(0x4));  // f3f9e
                x.mul(0, x.r[1]);  // f3fa7
                x.r[1] = x.r[0];  // f3fab
                x.mul(1, h.f32_at(0x45e5ec));  // f3fae
                x.mul(0, h.f32_at(0x45e5e8));  // f3fb6
                x.mul(2, x.r[1]);  // f3fbe
                x.add(2, h.f32_at(entry.wrapping_sub(0x30)));  // f3fc2
                x.mul(3, x.r[1]);  // f3fc8
                x.add(3, h.f32_at(entry.wrapping_sub(0x2c)));  // f3fcc
                x.mul(4, x.r[1]);  // f3fd2
                x.add(4, h.f32_at(entry.wrapping_sub(0x28)));  // f3fd6
                x.r[1] = x.r[0];  // f3fdc
                x.mul(1, h.f32_at(edi));  // f3fdf
                x.add(1, x.r[2]);  // f3fe3
                h.put_f32(entry.wrapping_sub(0x30), x.r[1]);  // f3fe7
                x.r[1] = h.f32_at(edi.wrapping_add(0x4));  // f3fed
                x.mul(1, x.r[0]);  // f3ff2
                x.mul(0, h.f32_at(edi.wrapping_add(0x8)));  // f3ff6
                x.add(1, x.r[3]);  // f3ffb
                x.add(0, x.r[4]);  // f3fff
                h.put_f32(entry.wrapping_sub(0x2c), x.r[1]);  // f4003
                h.put_f32(entry.wrapping_sub(0x28), x.r[0]);  // f4009
                pc = 0xf400f;
            }
            0xf400f => {
                x.r[7] = h.f32_at(entry.wrapping_sub(0x38));  // f400f
                x.r[5] = h.f32_at(entry.wrapping_sub(0x3c));  // f4015
                x.r[4] = 0.0;  // f401b
                pc = 0xf401e;
            }
            0xf401e => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0x50));  // f401e
                x.r[1] = h.f32_at(entry.wrapping_sub(0x30));  // f4024
                x.mul(1, x.r[0]);  // f402a
                h.put_f32(entry.wrapping_sub(0x30), x.r[1]);  // f402e
                x.r[1] = h.f32_at(entry.wrapping_sub(0x2c));  // f4034
                x.mul(1, x.r[0]);  // f403a
                h.put_f32(entry.wrapping_sub(0x2c), x.r[1]);  // f403e
                x.r[1] = h.f32_at(entry.wrapping_sub(0x28));  // f4044
                x.mul(1, x.r[0]);  // f404a
                h.put_f32(entry.wrapping_sub(0x28), x.r[1]);  // f404e
                x.r[1] = h.f32_at(entry.wrapping_sub(0x34));  // f4054
                x.mul(5, x.r[0]);  // f405a
                x.mul(7, x.r[0]);  // f405e
                x.mul(1, x.r[0]);  // f4062
                h.put_f32(entry.wrapping_sub(0x3c), x.r[5]);  // f4066
                h.put_f32(entry.wrapping_sub(0x38), x.r[7]);  // f406c
                h.put_f32(entry.wrapping_sub(0x34), x.r[1]);  // f4072
                x.r[2] = x.r[0];  // f4078
                pc = 0xf4080;
            }
            0xf407d => {
                x.r[4] = 0.0;  // f407d
                pc = 0xf4080;
            }
            0xf4080 => {
                ecx = h.read_u32(0x4e0300);  // f4080
                edx = h.read_u32(ecx.wrapping_add(0x44));  // f4086
                eax = h.read_u32(entry.wrapping_sub(0x40));  // f4089
                eax = h.read_u32(eax.wrapping_add(edx).wrapping_add(0x8));  // f408d
                ecx = u32::from(h.read_u16(eax.wrapping_add(0x11a))) as u16 as i16 as i32 as u32;  // f4091
                edx = u32::from(h.read_u16(eax.wrapping_add(0x118))) as u16 as i16 as i32 as u32;  // f4098
                ebx = h.read_u32(entry.wrapping_sub(0x74));  // f409f
                let (r, nf) = x86::add(ecx, eax, 32); fl = nf;  // f40a3
                ecx = r;  // f40a3
                eax = 0x66666667;  // f40a5
                let (lo, hi, nf) = x86::imul_wide(eax, edx); eax = lo; edx = hi; fl = nf;  // f40aa
                eax = h.read_u32(ebx.wrapping_add(0x2e8));  // f40ac
                let (r, nf) = x86::sar(edx, 0x2, 32, fl); fl = nf;  // f40b2
                edx = r;  // f40b2
                edi = edx;  // f40b5
                let (r, nf) = x86::shr(edi, 0x1f, 32, fl); fl = nf;  // f40b7
                edi = r;  // f40b7
                let (r, nf) = x86::add(edi, edx, 32); fl = nf;  // f40ba
                edi = r;  // f40ba
                ecx = ecx.wrapping_add(edi.wrapping_mul(2));  // f40bc
                let (r, nf) = x86::logic(ebp ^ ebp, 32); fl = nf;  // f40bf
                ebp = r;  // f40bf
                let (r, nf) = x86::logic(eax & eax, 32); fl = nf;  // f40c1
                h.write_u32(entry.wrapping_sub(0x40), ecx);  // f40c3
                pc = if fl.jle() { 0xf4134 } else { 0xf40c9 };
            }
            0xf40c9 => {
                ecx = args[1];  // f40c9
                h.write_u32(entry.wrapping_sub(0x68), ebp);  // f40d0
                let (r, nf) = x86::add(ecx, 0x130, 32); fl = nf;  // f40d4
                ecx = r;  // f40d4
                // f40da: mov ebx, ebx
                pc = 0xf40e0;
            }
            0xf40e0 => {
                eax = h.read_u32(ebx.wrapping_add(0x2ec));  // f40e0
                let (r, nf) = x86::add(eax, h.read_u32(entry.wrapping_sub(0x68)), 32); fl = nf;  // f40e6
                eax = r;  // f40e6
                h.put_f32(ecx.wrapping_add(0xfffffffc), x.r[2]);  // f40ea
                let (r, nf) = x86::logic(u32::from(h.read_u8(eax.wrapping_add(0x4))) & 0x1, 8); fl = nf;  // f40ef
                pc = if fl.zf { 0xf411a } else { 0xf40f5 };
            }
            0xf40f5 => {
                edx = (edx & 0xffff_0000) | ((u32::from(h.read_u16(eax.wrapping_add(0x32)))) & 0xffff);  // f40f5
                let (r, nf) = x86::logic((edx & 0xffff) & (edx & 0xffff), 16); fl = nf;  // f40f9
                pc = if fl.jl() { 0xf411a } else { 0xf40fe };
            }
            0xf40fe => {
                edx = (edx & 0xffff) as u16 as i16 as i32 as u32;  // f40fe
                let (r, nf) = x86::sub(edx, edi, 32); fl = nf;  // f4101
                pc = if fl.jge() { 0xf411a } else { 0xf4105 };
            }
            0xf4105 => {
                ebx = h.read_u32(entry.wrapping_sub(0x40));  // f4105
                edx = u32::from(h.read_u8(ebx.wrapping_add(edx.wrapping_mul(8)).wrapping_add(0x1))) as u8 as i8 as i32 as u32;  // f4109
                eax = h.read_u32(eax.wrapping_add(edx.wrapping_mul(4)).wrapping_add(0x38));  // f410e
                ebx = h.read_u32(entry.wrapping_sub(0x74));  // f4112
                h.write_u32(ecx, eax);  // f4116
                pc = 0xf411e;
            }
            0xf411a => {
                h.put_f32(ecx, x.r[4]);  // f411a
                pc = 0xf411e;
            }
            0xf411e => {
                let (r, nf) = x86::add(h.read_u32(entry.wrapping_sub(0x68)), 0x4c, 32); fl = nf;  // f411e
                h.write_u32(entry.wrapping_sub(0x68), r);  // f411e
                eax = h.read_u32(ebx.wrapping_add(0x2e8));  // f4123
                let (r, nf) = x86::inc(ebp, 32, fl); fl = nf;  // f4129
                ebp = r;  // f4129
                let (r, nf) = x86::add(ecx, 0xa8, 32); fl = nf;  // f412a
                ecx = r;  // f412a
                let (r, nf) = x86::sub(ebp, eax, 32); fl = nf;  // f4130
                pc = if fl.jl() { 0xf40e0 } else { 0xf4134 };
            }
            0xf4134 => {
                edi = args[1];  // f4134
                eax = args[0];  // f413b
                x.r[0] = f32::from_bits(args[2]);  // f4142
                ecx = entry.wrapping_sub(0x3c);  // f414b
                h.write_u32(entry.wrapping_sub(0x88), ecx);  // f414f
                edx = entry.wrapping_sub(0x30);  // f4150
                h.write_u32(entry.wrapping_sub(0x8c), edx);  // f4154
                h.write_u32(entry.wrapping_sub(0x90), 0x0);  // f4155
                h.write_u32(entry.wrapping_sub(0x94), edi);  // f4157
                h.write_u32(entry.wrapping_sub(0x98), eax);  // f4158
                h.put_f32(edi.wrapping_add(0x8c), x.r[0]);  // f4159
                {
                // The solver kernel enters below the five words just written;
                // the `xmm3..xmm7` it leaves are written here before any read.
                let words = [0x98u32, 0x94, 0x90, 0x8c, 0x88].map(|o| h.read_u32(entry.wrapping_sub(o)));
                let [object, buffer, fraction, force, torque] = words;
                super::solve::solve(h, entry.wrapping_sub(0x9c), object, buffer, fraction, force, torque).await;  // f4161
                }
                x.r[2] = h.f32_at(0x45dd30);  // f4166
                fl = Fl::from_compare(x.cmp(x.r[2], h.f32_at(esi.wrapping_add(0x84))));  // f416e
                pc = if fl.ja() { 0xf417f } else { 0xf4177 };
            }
            0xf4177 => {
                x.r[2] = h.f32_at(esi.wrapping_add(0x84));  // f4177
                pc = 0xf417f;
            }
            0xf417f => {
                ecx = h.read_u32(ebx.wrapping_add(0x2e8));  // f417f
                x.r[1] = 0.0;  // f4185
                let (r, nf) = x86::logic(ebp ^ ebp, 32); fl = nf;  // f4188
                ebp = r;  // f4188
                let (r, nf) = x86::logic(ecx & ecx, 32); fl = nf;  // f418a
                x.r[0] = x.r[1];  // f418c
                pc = if fl.jle() { 0xf41be } else { 0xf4191 };
            }
            0xf4191 => {
                eax = edi.wrapping_add(0x110);  // f4191
                edx = ecx;  // f4197
                pc = 0xf41a0;
            }
            0xf41a0 => {
                let (r, nf) = x86::sub(u32::from(h.read_u8(eax)), 0x0, 8); fl = nf;  // f41a0
                pc = if fl.zf { 0xf41a6 } else { 0xf41a5 };
            }
            0xf41a5 => {
                let (r, nf) = x86::inc(ebp, 32, fl); fl = nf;  // f41a5
                ebp = r;  // f41a5
                pc = 0xf41a6;
            }
            0xf41a6 => {
                let (r, nf) = x86::add(eax, 0xa8, 32); fl = nf;  // f41a6
                eax = r;  // f41a6
                let (r, nf) = x86::dec(ecx, 32, fl); fl = nf;  // f41ab
                ecx = r;  // f41ab
                pc = if !fl.zf { 0xf41a0 } else { 0xf41ae };
            }
            0xf41ae => {
                let (r, nf) = x86::logic(edx & edx, 32); fl = nf;  // f41ae
                pc = if fl.jle() { 0xf41be } else { 0xf41b2 };
            }
            0xf41b2 => {
                x.r[0] = (ebp as i32) as f32;  // f41b2
                x.r[3] = (edx as i32) as f32;  // f41b6
                x.div(0, x.r[3]);  // f41ba
                pc = 0xf41be;
            }
            0xf41be => {
                x.mul(0, x.r[2]);  // f41be
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f41c2
                pc = if fl.ja() { 0xf41d7 } else { 0xf41c7 };
            }
            0xf41c7 => {
                x.r[1] = h.f32_at(0x45dbc0);  // f41c7
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[1]));  // f41cf
                pc = if fl.ja() { 0xf41d7 } else { 0xf41d4 };
            }
            0xf41d4 => {
                x.r[1] = x.r[0];  // f41d4
                pc = 0xf41d7;
            }
            0xf41d7 => {
                x.r[2] = h.f32_at(0x45dc68);  // f41d7
                x.r[0] = x.r[1];  // f41df
                x.sub(0, h.f32_at(esi.wrapping_add(0x370)));  // f41e2
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[2]));  // f41ea
                pc = if fl.jbe() { 0xf420d } else { 0xf41ef };
            }
            0xf41ef => {
                x.r[0] = h.f32_at(esi.wrapping_add(0x370));  // f41ef
                edi = h.read_u32(entry.wrapping_sub(0x84));  // f41f7
                x.add(0, x.r[2]);  // f41f8
                h.put_f32(esi.wrapping_add(0x370), x.r[0]);  // f41fc
                esi = h.read_u32(entry.wrapping_sub(0x80));  // f4204
                ebp = h.read_u32(entry.wrapping_sub(0x7c));  // f4205
                ebx = h.read_u32(entry.wrapping_sub(0x78));  // f4206
                return;
            }
            0xf420d => {
                x.r[3] = h.f32_at(0x445630);  // f420d
                fl = Fl::from_compare(x.cmp(x.r[3], x.r[0]));  // f4215
                pc = if fl.jbe() { 0xf4238 } else { 0xf421a };
            }
            0xf421a => {
                x.r[0] = h.f32_at(esi.wrapping_add(0x370));  // f421a
                edi = h.read_u32(entry.wrapping_sub(0x84));  // f4222
                x.sub(0, x.r[2]);  // f4223
                h.put_f32(esi.wrapping_add(0x370), x.r[0]);  // f4227
                esi = h.read_u32(entry.wrapping_sub(0x80));  // f422f
                ebp = h.read_u32(entry.wrapping_sub(0x7c));  // f4230
                ebx = h.read_u32(entry.wrapping_sub(0x78));  // f4231
                return;
            }
            0xf4238 => {
                edi = h.read_u32(entry.wrapping_sub(0x84));  // f4238
                h.put_f32(esi.wrapping_add(0x370), x.r[1]);  // f4239
                esi = h.read_u32(entry.wrapping_sub(0x80));  // f4241
                ebp = h.read_u32(entry.wrapping_sub(0x7c));  // f4242
                ebx = h.read_u32(entry.wrapping_sub(0x78));  // f4243
                return;
            }
            other => unreachable!("pc {other:#x}"),
        }
    }
}
