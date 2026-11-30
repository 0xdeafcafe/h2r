//! The biped's facing update `e01d0`, as a typed kernel
//! (docs/rewrites/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"),
//! transcribed from `h2 disasm` instruction by instruction in the manner of
//! [`crate::vehicle_physics::f3010`]: each basic block is one arm of a
//! `match` on the retail address, the branches test the flags
//! ([`crate::x86::Fl`]) the instruction before them left, `xmm0..xmm7` are
//! [`Xmm`]'s and the x87 stack is [`Fpu`]'s. The frame is retail's, so a
//! callee handed a pointer into it (the vectors, the matrices) reads what
//! retail wrote there, and every guest callee is one [`Callout`] with the
//! registers and stack arguments retail sets.
//!
//! `e01d0 (stack: object, record)`; `ret 8`; `al` is the byte retail
//! answers. `record` is the three words the caller keeps (the movement
//! step's facing).

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::x86::{self, Fl};
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: the locals, the saved
/// registers and the deepest stack arguments.
pub const FRAME_BYTES: u32 = 0x98;

/// The guest functions.
pub mod addr {
    pub const F_2B400: u32 = 0x0002_b400;
    pub const F_30BF0: u32 = 0x0003_0bf0;
    pub const F_BF5D0: u32 = 0x000b_f5d0;
    pub const F_CBD50: u32 = 0x000c_bd50;
    pub const F_E5D50: u32 = 0x000e_5d50;
    pub const F_E63B0: u32 = 0x000e_63b0;
    pub const F_1012C0: u32 = 0x0010_12c0;
    pub const F_11D090: u32 = 0x0011_d090;
    pub const F_11DBB0: u32 = 0x0011_dbb0;
    pub const F_1417B0: u32 = 0x0014_17b0;
    pub const F_142360: u32 = 0x0014_2360;
    pub const F_1FAF80: u32 = 0x001f_af80;
}

#[allow(unused_assignments, unused_variables, unused_mut, clippy::all)]
pub async fn facing_update<H: Callout>(h: &mut H, entry: u32, object: u32, record: u32) -> u8 {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let mut args = [object, record];
    let mut x = Xmm::new();
    let mut f = Fpu::new();
    let mut fl = Fl::default();
    let (mut eax, mut ecx, mut edx, mut ebx, mut ebp, mut esi, mut edi) = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
    let mut pc: u32 = 0xe01d0;
    loop {
        match pc {
            0xe01d0 => {
                eax = args[0];  // e01d3
                let (r, nf) = x86::logic(eax & 0xffff, 32); fl = nf;  // e01d7
                eax = r;  // e01d7
                h.write_u32(entry.wrapping_sub(0x7c), ebx);  // e01dc
                h.write_u32(entry.wrapping_sub(0x80), ebp);  // e01dd
                ebp = eax.wrapping_add(eax.wrapping_mul(2));  // e01de
                eax = h.read_u32(0x4e0300);  // e01e1
                ecx = h.read_u32(eax.wrapping_add(0x44));  // e01e6
                eax = h.read_u32(0x4e3b44);  // e01e9
                h.write_u32(entry.wrapping_sub(0x84), esi);  // e01ee
                let (r, nf) = x86::shl(ebp, 0x2, 32, fl); fl = nf;  // e01ef
                ebp = r;  // e01ef
                h.write_u32(entry.wrapping_sub(0x88), edi);  // e01f2
                edi = h.read_u32(ecx.wrapping_add(ebp).wrapping_add(0x8));  // e01f3
                edx = h.read_u32(edi);  // e01f7
                esi = (u32::from(h.read_u16(edi.wrapping_add(0x12a))) as u16 as i16 as i32 as u32);  // e01f9
                let (r, nf) = x86::logic(edx & 0xffff, 32); fl = nf;  // e0200
                edx = r;  // e0200
                let (r, nf) = x86::shl(edx, 0x4, 32, fl); fl = nf;  // e0206
                edx = r;  // e0206
                ecx = h.read_u32(edx.wrapping_add(eax).wrapping_add(0x8));  // e0209
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(edi.wrapping_add(0x3dc)))) & 0xff);  // e020d
                let (r, nf) = x86::add(esi, edi, 32); fl = nf;  // e0213
                esi = r;  // e0213
                let (r, nf) = x86::sub((eax & 0xff), 0x3, 8); fl = nf;  // e0215
                h.write_u32(entry.wrapping_sub(0x70), ecx);  // e0217
                h.write_u8(entry.wrapping_sub(0x77), (0x0) as u8);  // e021b
                pc = if fl.zf { 0xe09b6 } else { 0xe0226 };
            }
            0xe0226 => {
                let (r, nf) = x86::sub((eax & 0xff), 0x6, 8); fl = nf;  // e0226
                h.write_u8(entry.wrapping_sub(0x77), (0x1) as u8);  // e0228
                pc = if fl.zf { 0xe09b6 } else { 0xe0233 };
            }
            0xe0233 => {
                let (r, nf) = x86::sub((eax & 0xff), 0x2, 8); fl = nf;  // e0233
                pc = if !fl.zf { 0xe02a1 } else { 0xe0237 };
            }
            0xe0237 => {
                eax = h.read_u32(edi.wrapping_add(0x3ec));  // e0237
                let (r, nf) = x86::logic(eax & eax, 32); fl = nf;  // e023d
                pc = if fl.jg() { 0xe0291 } else { 0xe0241 };
            }
            0xe0241 => {
                let (r, nf) = x86::logic(u32::from(h.read_u8(edi.wrapping_add(0x148))) & 0x8, 8); fl = nf;  // e0241
                x.r[0] = h.f32_at(0x45e0dc);  // e0248
                pc = if !fl.zf { 0xe025a } else { 0xe0252 };
            }
            0xe0252 => {
                x.r[0] = h.f32_at(ecx.wrapping_add(0x24c));  // e0252
                pc = 0xe025a;
            }
            0xe025a => {
                h.put_f32(entry.wrapping_sub(0x70), x.r[0]);  // e025a
                eax = h.read_u32(entry.wrapping_sub(0x70));  // e0260
                edx = edi.wrapping_add(0x3a0);  // e0264
                h.write_u32(entry.wrapping_sub(0x8c), edx);  // e026a
                h.write_u32(entry.wrapping_sub(0x90), eax);  // e026b
                eax = args[0];  // e026c
                edx = edi.wrapping_add(0x1b0);  // e0273
                h.write_u32(entry.wrapping_sub(0x94), edx);  // e0279
                let (r, nf) = x86::add(ecx, 0x2cc, 32); fl = nf;  // e027a
                ecx = r;  // e027a
                ebx = edi.wrapping_add(0x150);  // e0280
                h.write_u32(entry.wrapping_sub(0x98), ecx);  // e0286
                {
                let call = x.pass(GuestCall::new(addr::F_1FAF80).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi).args([h.read_u32(entry.wrapping_sub(0x98)), h.read_u32(entry.wrapping_sub(0x94)), h.read_u32(entry.wrapping_sub(0x90)), h.read_u32(entry.wrapping_sub(0x8c))]), &[3, 4, 5, 6, 7]);  // e0287
                let r = h.call("1faf80", call).await;  // e0287
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0287
                eax = r.eax;  // e0287
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0287
                }
                pc = 0xe09b6;
            }
            0xe0291 => {
                x.r[0] = 0.0;  // e0291
                h.put_f32(edi.wrapping_add(0x3a0), x.r[0]);  // e0294
                pc = 0xe09b6;
            }
            0xe02a1 => {
                let (r, nf) = x86::sub((eax & 0xff), 0x5, 8); fl = nf;  // e02a1
                pc = if fl.zf { 0xe09b6 } else { 0xe02a9 };
            }
            0xe02a9 => {
                eax = h.read_u32(esi.wrapping_add(0x70));  // e02a9
                let (r, nf) = x86::sub(eax, 0x6000084, 32); fl = nf;  // e02ac
                h.write_u8(entry.wrapping_sub(0x76), (0x0) as u8);  // e02b1
                pc = if fl.zf { 0xe09b6 } else { 0xe02bc };
            }
            0xe02bc => {
                let (r, nf) = x86::sub(eax, 0x7000039, 32); fl = nf;  // e02bc
                pc = if !fl.zf { 0xe02c8 } else { 0xe02c3 };
            }
            0xe02c3 => {
                h.write_u8(entry.wrapping_sub(0x76), (0x1) as u8);  // e02c3
                pc = 0xe02c8;
            }
            0xe02c8 => {
                ecx = h.read_u32(ecx.wrapping_add(0x264));  // e02c8
                let (r, nf) = x86::shr(ecx, 0x3, 32, fl); fl = nf;  // e02ce
                ecx = r;  // e02ce
                let (r, nf) = x86::logic((ecx & 0xff) & 0x1, 8); fl = nf;  // e02d1
                ecx = (ecx & 0xffff_ff00) | ((r) & 0xff);  // e02d1
                h.write_u8(entry.wrapping_sub(0x75), ((ecx & 0xff)) as u8);  // e02d4
                pc = if fl.zf { 0xe045b } else { 0xe02de };
            }
            0xe02de => {
                x.r[1] = h.f32_at(edi.wrapping_add(0x154));  // e02de
                x.mul(1, h.f32_at(edi.wrapping_add(0x84)));  // e02e6
                x.r[0] = h.f32_at(edi.wrapping_add(0x80));  // e02ee
                x.mul(0, h.f32_at(edi.wrapping_add(0x158)));  // e02f6
                x.r[2] = h.f32_at(edi.wrapping_add(0x158));  // e02fe
                x.mul(2, h.f32_at(edi.wrapping_add(0x7c)));  // e0306
                x.r[3] = h.f32_at(edi.wrapping_add(0x80));  // e030b
                x.mul(3, h.f32_at(edi.wrapping_add(0x150)));  // e0313
                x.sub(0, x.r[1]);  // e031b
                x.r[1] = h.f32_at(edi.wrapping_add(0x150));  // e031f
                x.mul(1, h.f32_at(edi.wrapping_add(0x84)));  // e0327
                x.sub(1, x.r[2]);  // e032f
                x.r[2] = h.f32_at(edi.wrapping_add(0x154));  // e0333
                x.mul(2, h.f32_at(edi.wrapping_add(0x7c)));  // e033b
                x.sub(2, x.r[3]);  // e0340
                x.r[4] = x.r[2];  // e0344
                x.mul(4, h.f32_at(edi.wrapping_add(0x80)));  // e0347
                x.r[3] = x.r[1];  // e034f
                x.mul(3, h.f32_at(edi.wrapping_add(0x84)));  // e0352
                x.sub(3, x.r[4]);  // e035a
                h.put_f32(entry.wrapping_sub(0x60), x.r[3]);  // e035e
                x.r[3] = h.f32_at(edi.wrapping_add(0x7c));  // e0364
                x.mul(3, x.r[2]);  // e0369
                x.r[2] = x.r[0];  // e036d
                x.mul(2, h.f32_at(edi.wrapping_add(0x84)));  // e0370
                x.mul(0, h.f32_at(edi.wrapping_add(0x80)));  // e0378
                x.sub(3, x.r[2]);  // e0380
                x.r[2] = h.f32_at(edi.wrapping_add(0x7c));  // e0384
                x.mul(2, x.r[1]);  // e0389
                x.sub(0, x.r[2]);  // e038d
                eax = entry.wrapping_sub(0x60);  // e0391
                h.put_f32(entry.wrapping_sub(0x5c), x.r[3]);  // e0395
                h.put_f32(entry.wrapping_sub(0x58), x.r[0]);  // e039b
                {
                let call = x.pass(GuestCall::new(addr::F_30BF0).eax(eax).ecx(ecx).edx(edx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e03a1
                let r = h.call("30bf0", call).await;  // e03a1
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e03a1
                eax = r.eax;  // e03a1
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e03a1
                }
                x.r[5] = 0.0;  // e03a6
                fl = Fl::from_compare(x.ucmp(x.r[0], x.r[5]));  // e03a9
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // e03ac
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // e03ad
                pc = if fl.pf { 0xe03c9 } else { 0xe03b2 };
            }
            0xe03b2 => {
                eax = edi.wrapping_add(0x70);  // e03b2
                ecx = h.read_u32(eax);  // e03b5
                edx = h.read_u32(eax.wrapping_add(0x4));  // e03b7
                eax = h.read_u32(eax.wrapping_add(0x8));  // e03ba
                h.write_u32(entry.wrapping_sub(0x60), ecx);  // e03bd
                h.write_u32(entry.wrapping_sub(0x5c), edx);  // e03c1
                h.write_u32(entry.wrapping_sub(0x58), eax);  // e03c5
                pc = 0xe03c9;
            }
            0xe03c9 => {
                x.r[7] = h.f32_at(entry.wrapping_sub(0x5c));  // e03c9
                x.r[4] = h.f32_at(entry.wrapping_sub(0x58));  // e03cf
                x.r[6] = h.f32_at(entry.wrapping_sub(0x60));  // e03d5
                x.r[3] = h.f32_at(edi.wrapping_add(0x70));  // e03db
                ebx = edi.wrapping_add(0x70);  // e03e0
                x.r[0] = x.r[7];  // e03e3
                x.mul(0, h.f32_at(ebx.wrapping_add(0x8)));  // e03e6
                x.r[1] = x.r[4];  // e03eb
                x.mul(1, h.f32_at(ebx.wrapping_add(0x4)));  // e03ee
                x.sub(0, x.r[1]);  // e03f3
                x.mul(0, h.f32_at(edi.wrapping_add(0x7c)));  // e03f7
                x.r[1] = x.r[6];  // e03fc
                x.mul(1, h.f32_at(ebx.wrapping_add(0x8)));  // e03ff
                x.mul(3, x.r[4]);  // e0404
                x.sub(3, x.r[1]);  // e0408
                x.r[1] = h.f32_at(ebx);  // e040c
                x.mul(1, x.r[7]);  // e0410
                x.r[2] = x.r[6];  // e0414
                x.mul(2, h.f32_at(ebx.wrapping_add(0x4)));  // e0417
                x.sub(2, x.r[1]);  // e041c
                x.r[1] = h.f32_at(edi.wrapping_add(0x84));  // e0420
                x.mul(1, x.r[2]);  // e0428
                x.r[2] = h.f32_at(edi.wrapping_add(0x80));  // e042c
                x.mul(2, x.r[3]);  // e0434
                x.add(1, x.r[2]);  // e0438
                x.r[2] = h.f32_at(ebx.wrapping_add(0x8));  // e043c
                x.add(1, x.r[0]);  // e0441
                x.r[0] = h.f32_at(ebx.wrapping_add(0x4));  // e0445
                x.mul(0, x.r[7]);  // e044a
                x.mul(2, x.r[4]);  // e044e
                x.add(0, x.r[2]);  // e0452
                pc = 0xe04dc;
            }
            0xe045b => {
                x.r[0] = 0.0;  // e045b
                ecx = edi.wrapping_add(0x150);  // e045e
                edx = h.read_u32(ecx);  // e0464
                eax = h.read_u32(ecx.wrapping_add(0x4));  // e0466
                ecx = h.read_u32(ecx.wrapping_add(0x8));  // e0469
                h.write_u32(entry.wrapping_sub(0x5c), eax);  // e046c
                h.write_u32(entry.wrapping_sub(0x58), ecx);  // e0470
                eax = entry.wrapping_sub(0x60);  // e0474
                h.write_u32(entry.wrapping_sub(0x60), edx);  // e0478
                h.put_f32(entry.wrapping_sub(0x58), x.r[0]);  // e047c
                {
                let call = x.pass(GuestCall::new(addr::F_2B400).eax(eax).ecx(ecx).edx(edx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0482
                let r = h.call("2b400", call).await;  // e0482
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0482
                eax = r.eax;  // e0482
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0482
                }
                fl = Fl::from_compare(x.ucmp(x.r[0], h.f32_at(0x45dbd8)));  // e0487
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // e048e
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // e048f
                pc = if fl.pf { 0xe04ab } else { 0xe0494 };
            }
            0xe0494 => {
                edx = edi.wrapping_add(0x70);  // e0494
                eax = h.read_u32(edx);  // e0497
                ecx = h.read_u32(edx.wrapping_add(0x4));  // e0499
                edx = h.read_u32(edx.wrapping_add(0x8));  // e049c
                h.write_u32(entry.wrapping_sub(0x60), eax);  // e049f
                h.write_u32(entry.wrapping_sub(0x5c), ecx);  // e04a3
                h.write_u32(entry.wrapping_sub(0x58), edx);  // e04a7
                pc = 0xe04ab;
            }
            0xe04ab => {
                x.r[7] = h.f32_at(entry.wrapping_sub(0x5c));  // e04ab
                x.r[1] = h.f32_at(edi.wrapping_add(0x74));  // e04b1
                x.r[6] = h.f32_at(entry.wrapping_sub(0x60));  // e04b6
                x.r[0] = h.f32_at(edi.wrapping_add(0x70));  // e04bc
                x.r[5] = 0.0;  // e04c1
                ebx = edi.wrapping_add(0x70);  // e04c4
                x.mul(0, x.r[7]);  // e04c7
                x.mul(1, x.r[6]);  // e04cb
                x.sub(1, x.r[0]);  // e04cf
                x.r[0] = h.f32_at(ebx.wrapping_add(0x4));  // e04d3
                x.mul(0, x.r[7]);  // e04d8
                pc = 0xe04dc;
            }
            0xe04dc => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[5]));  // e04dc
                x.r[2] = h.f32_at(ebx);  // e04df
                x.mul(2, x.r[6]);  // e04e3
                x.add(0, x.r[2]);  // e04e7
                pc = if fl.jbe() { 0xe04f1 } else { 0xe04ed };
            }
            0xe04ed => {
                eax = (eax & 0xffff_ff00) | ((0x1) & 0xff);  // e04ed
                pc = 0xe04f3;
            }
            0xe04f1 => {
                let (r, nf) = x86::logic((eax & 0xff) ^ (eax & 0xff), 8); fl = nf;  // e04f1
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // e04f1
                pc = 0xe04f3;
            }
            0xe04f3 => {
                x.r[1] = h.f32_at(0x45e3a4);  // e04f3
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // e04fb
                pc = if fl.jbe() { 0xe0519 } else { 0xe0500 };
            }
            0xe0500 => {
                esi = h.read_u32(esi.wrapping_add(0x7c));  // e0500
                let (r, nf) = x86::sub(esi, 0xa00000f, 32); fl = nf;  // e0503
                pc = if !fl.zf { 0xe050f } else { 0xe050b };
            }
            0xe050b => {
                eax = (eax & 0xffff_ff00) | ((0x1) & 0xff);  // e050b
                pc = 0xe0519;
            }
            0xe050f => {
                let (r, nf) = x86::sub(esi, 0x900000e, 32); fl = nf;  // e050f
                pc = if !fl.zf { 0xe0519 } else { 0xe0517 };
            }
            0xe0517 => {
                let (r, nf) = x86::logic((eax & 0xff) ^ (eax & 0xff), 8); fl = nf;  // e0517
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // e0517
                pc = 0xe0519;
            }
            0xe0519 => {
                ecx = (ecx & 0xffff_ff00) | ((u32::from(h.read_u8(edi.wrapping_add(0x34a)))) & 0xff);  // e0519
                let (r, nf) = x86::sub((ecx & 0xff), 0x1, 8); fl = nf;  // e051f
                edx = h.read_u32(entry.wrapping_sub(0x70));  // e0522
                pc = if fl.zf { 0xe05b4 } else { 0xe052c };
            }
            0xe052c => {
                let (r, nf) = x86::logic(u32::from(h.read_u8(edx.wrapping_add(0x1f0))) & 0x1, 8); fl = nf;  // e052c
                pc = if !fl.zf { 0xe05b4 } else { 0xe0535 };
            }
            0xe0535 => {
                let (r, nf) = x86::logic((ecx & 0xff) & (ecx & 0xff), 8); fl = nf;  // e0535
                pc = if !fl.zf { 0xe09b6 } else { 0xe053d };
            }
            0xe053d => {
                ecx = (ecx & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0x76)))) & 0xff);  // e053d
                let (r, nf) = x86::logic((ecx & 0xff) & (ecx & 0xff), 8); fl = nf;  // e0541
                pc = if !fl.zf { 0xe09b6 } else { 0xe0549 };
            }
            0xe0549 => {
                ecx = h.read_u32(edi.wrapping_add(0x134));  // e0549
                let (r, nf) = x86::shr(ecx, 0xb, 32, fl); fl = nf;  // e054f
                ecx = r;  // e054f
                let (r, nf) = x86::logic((ecx & 0xff) & 0x1, 8); fl = nf;  // e0552
                pc = if !fl.zf { 0xe09b6 } else { 0xe055b };
            }
            0xe055b => {
                let (r, nf) = x86::logic(u32::from(h.read_u8(edi.wrapping_add(0x148))) & 0x8, 8); fl = nf;  // e055b
                x.r[1] = h.f32_at(0x45e0dc);  // e0562
                pc = if !fl.zf { 0xe057c } else { 0xe056c };
            }
            0xe056c => {
                x.r[1] = h.f32_at(edx.wrapping_add(0x24c));  // e056c
                x.add(1, h.f32_at(0x45dbdc));  // e0574
                pc = 0xe057c;
            }
            0xe057c => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // e057c
                pc = if fl.cf { 0xe09b6 } else { 0xe0585 };
            }
            0xe0585 => {
                edx = h.read_u32(edx.wrapping_add(0xbc));  // e0585
                let (r, nf) = x86::shr(edx, 0x14, 32, fl); fl = nf;  // e058b
                edx = r;  // e058b
                let (r, nf) = x86::logic((edx & 0xff) & 0x1, 8); fl = nf;  // e058e
                pc = if !fl.zf { 0xe09b6 } else { 0xe0597 };
            }
            0xe0597 => {
                ecx = args[1];  // e0597
                let (r, nf) = x86::neg((eax & 0xff), 8); fl = nf;  // e059e
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // e059e
                let (r, nf) = x86::sbb(eax, eax, fl, 32); fl = nf;  // e05a0
                eax = r;  // e05a0
                let (r, nf) = x86::logic(eax & 0x1000001, 32); fl = nf;  // e05a2
                eax = r;  // e05a2
                let (r, nf) = x86::add(eax, 0x900000e, 32); fl = nf;  // e05a7
                eax = r;  // e05a7
                h.write_u32(ecx.wrapping_add(0x4), eax);  // e05ac
                pc = 0xe09b6;
            }
            0xe05b4 => {
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // e05b4
                ecx = h.read_u32(0x510c54);  // e05b6
                f.ld(h.read_u32(ecx.wrapping_add(0x4)));  // e05bc
                f.op_mem(arith_op::MUL, h.read_u32(edx.wrapping_add(0x1ec)));  // e05bf
                edx = ebx;  // e05c5
                ecx = h.read_u32(edx);  // e05c7
                h.write_u32(entry.wrapping_sub(0x6c), ecx);  // e05c9
                f.ld_st(0);  // e05cd
                ecx = h.read_u32(edx.wrapping_add(0x4));  // e05cf
                f.cos();  // e05d2
                edx = h.read_u32(edx.wrapping_add(0x8));  // e05d4
                h.write_u32(entry.wrapping_sub(0x68), ecx);  // e05d7
                h.write_u32(entry.wrapping_sub(0x64), edx);  // e05db
                h.write_u32(entry.wrapping_sub(0x70), f.store(true));  // e05df
                f.sin();  // e05e3
                h.write_u32(entry.wrapping_sub(0x74), f.store(true));  // e05e5
                pc = if fl.zf { 0xe05fc } else { 0xe05eb };
            }
            0xe05eb => {
                x.r[1] = x.r[5];  // e05eb
                x.sub(1, h.f32_at(entry.wrapping_sub(0x74)));  // e05ee
                h.put_f32(entry.wrapping_sub(0x74), x.r[1]);  // e05f4
                pc = 0xe0602;
            }
            0xe05fc => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0x74));  // e05fc
                pc = 0xe0602;
            }
            0xe0602 => {
                ecx = (ecx & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0x75)))) & 0xff);  // e0602
                let (r, nf) = x86::logic((ecx & 0xff) & (ecx & 0xff), 8); fl = nf;  // e0606
                pc = if fl.zf { 0xe077b } else { 0xe060e };
            }
            0xe060e => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0x68));  // e060e
                x.r[2] = h.f32_at(entry.wrapping_sub(0x64));  // e0614
                x.r[4] = h.f32_at(edi.wrapping_add(0x7c));  // e061a
                x.r[6] = h.f32_at(entry.wrapping_sub(0x70));  // e061f
                x.r[5] = h.f32_at(edi.wrapping_add(0x7c));  // e0625
                x.r[7] = h.f32_at(edi.wrapping_add(0x7c));  // e062a
                x.r[3] = x.r[2];  // e062f
                x.mul(3, h.f32_at(edi.wrapping_add(0x84)));  // e0632
                x.mul(5, x.r[2]);  // e063a
                x.r[0] = x.r[1];  // e063e
                x.mul(0, h.f32_at(edi.wrapping_add(0x80)));  // e0641
                x.add(0, x.r[3]);  // e0649
                x.r[3] = h.f32_at(entry.wrapping_sub(0x6c));  // e064d
                x.mul(4, x.r[3]);  // e0653
                x.add(0, x.r[4]);  // e0657
                x.r[4] = h.f32_at(0x45dbc0);  // e065b
                x.sub(4, x.r[6]);  // e0663
                x.mul(0, x.r[4]);  // e0667
                x.mul(7, x.r[1]);  // e066b
                x.r[4] = x.r[3];  // e066f
                x.mul(4, h.f32_at(edi.wrapping_add(0x84)));  // e0672
                x.sub(5, x.r[4]);  // e067a
                x.r[4] = x.r[3];  // e067e
                x.mul(4, h.f32_at(edi.wrapping_add(0x80)));  // e0681
                x.sub(4, x.r[7]);  // e0689
                x.mul(3, x.r[6]);  // e068d
                x.r[6] = h.f32_at(edi.wrapping_add(0x7c));  // e0691
                x.mul(6, x.r[0]);  // e0696
                x.add(3, x.r[6]);  // e069a
                x.r[6] = x.r[2];  // e069e
                x.mul(6, h.f32_at(edi.wrapping_add(0x80)));  // e06a1
                x.mul(2, h.f32_at(entry.wrapping_sub(0x70)));  // e06a9
                x.r[7] = x.r[1];  // e06af
                x.mul(7, h.f32_at(edi.wrapping_add(0x84)));  // e06b2
                x.mul(1, h.f32_at(entry.wrapping_sub(0x70)));  // e06ba
                x.sub(7, x.r[6]);  // e06c0
                x.r[6] = h.f32_at(entry.wrapping_sub(0x74));  // e06c4
                x.mul(7, x.r[6]);  // e06ca
                x.sub(3, x.r[7]);  // e06ce
                x.r[7] = x.r[0];  // e06d2
                x.mul(0, h.f32_at(edi.wrapping_add(0x84)));  // e06d5
                x.mul(7, h.f32_at(edi.wrapping_add(0x80)));  // e06dd
                x.add(2, x.r[0]);  // e06e5
                x.mul(5, x.r[6]);  // e06e9
                x.mul(4, x.r[6]);  // e06ed
                x.r[6] = h.f32_at(entry.wrapping_sub(0x60));  // e06f1
                x.sub(2, x.r[4]);  // e06f7
                x.r[0] = x.r[2];  // e06fb
                x.add(1, x.r[7]);  // e06fe
                x.r[7] = h.f32_at(entry.wrapping_sub(0x5c));  // e0702
                x.sub(1, x.r[5]);  // e0708
                x.r[5] = h.f32_at(entry.wrapping_sub(0x58));  // e070c
                h.put_f32(entry.wrapping_sub(0x64), x.r[2]);  // e0712
                x.mul(2, x.r[6]);  // e0718
                x.mul(0, x.r[7]);  // e071c
                x.r[4] = x.r[1];  // e0720
                x.mul(4, x.r[5]);  // e0723
                x.sub(0, x.r[4]);  // e0727
                x.mul(0, h.f32_at(edi.wrapping_add(0x7c)));  // e072b
                x.r[4] = x.r[3];  // e0730
                x.mul(4, x.r[5]);  // e0733
                x.sub(4, x.r[2]);  // e0737
                x.r[5] = x.r[1];  // e073b
                x.mul(5, x.r[6]);  // e073e
                x.r[2] = x.r[3];  // e0742
                x.mul(2, x.r[7]);  // e0745
                x.sub(5, x.r[2]);  // e0749
                x.r[2] = h.f32_at(edi.wrapping_add(0x84));  // e074d
                x.mul(2, x.r[5]);  // e0755
                x.r[5] = h.f32_at(edi.wrapping_add(0x80));  // e0759
                x.mul(5, x.r[4]);  // e0761
                x.add(2, x.r[5]);  // e0765
                h.put_f32(entry.wrapping_sub(0x6c), x.r[3]);  // e0769
                h.put_f32(entry.wrapping_sub(0x68), x.r[1]);  // e076f
                x.add(2, x.r[0]);  // e0775
                pc = 0xe07c9;
            }
            0xe077b => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0x68));  // e077b
                x.r[3] = h.f32_at(entry.wrapping_sub(0x6c));  // e0781
                x.r[4] = h.f32_at(entry.wrapping_sub(0x70));  // e0787
                x.r[2] = x.r[0];  // e078d
                x.r[5] = x.r[3];  // e0790
                x.mul(0, x.r[1]);  // e0793
                x.mul(2, x.r[4]);  // e0797
                x.mul(5, x.r[1]);  // e079b
                x.add(2, x.r[5]);  // e079f
                x.mul(3, x.r[4]);  // e07a3
                x.sub(3, x.r[0]);  // e07a7
                x.r[1] = x.r[2];  // e07ab
                x.r[0] = x.r[3];  // e07ae
                x.mul(2, x.r[6]);  // e07b1
                x.mul(0, x.r[7]);  // e07b5
                h.put_f32(entry.wrapping_sub(0x6c), x.r[3]);  // e07b9
                h.put_f32(entry.wrapping_sub(0x68), x.r[1]);  // e07bf
                x.sub(2, x.r[0]);  // e07c5
                pc = 0xe07c9;
            }
            0xe07c9 => {
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // e07c9
                x.r[0] = 0.0;  // e07cb
                pc = if fl.zf { 0xe07da } else { 0xe07d0 };
            }
            0xe07d0 => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[2]));  // e07d0
                pc = if fl.ja() { 0xe07e3 } else { 0xe07d5 };
            }
            0xe07d5 => {
                pc = 0xe090e;
            }
            0xe07da => {
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[0]));  // e07da
                pc = if fl.jbe() { 0xe090e } else { 0xe07e3 };
            }
            0xe07e3 => {
                let (r, nf) = x86::logic((ecx & 0xff) & (ecx & 0xff), 8); fl = nf;  // e07e3
                pc = if fl.zf { 0xe08ce } else { 0xe07eb };
            }
            0xe07eb => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0x58));  // e07eb
                x.r[1] = h.f32_at(edi.wrapping_add(0x80));  // e07f1
                x.r[2] = h.f32_at(edi.wrapping_add(0x84));  // e07f9
                x.mul(1, x.r[0]);  // e0801
                x.mul(2, x.r[7]);  // e0805
                x.sub(1, x.r[2]);  // e0809
                x.r[2] = h.f32_at(edi.wrapping_add(0x7c));  // e080d
                h.put_f32(entry.wrapping_sub(0x60), x.r[1]);  // e0812
                x.r[1] = h.f32_at(edi.wrapping_add(0x84));  // e0818
                x.mul(2, x.r[0]);  // e0820
                x.r[0] = h.f32_at(edi.wrapping_add(0x7c));  // e0824
                x.mul(1, x.r[6]);  // e0829
                x.sub(1, x.r[2]);  // e082d
                h.put_f32(entry.wrapping_sub(0x5c), x.r[1]);  // e0831
                x.r[1] = h.f32_at(edi.wrapping_add(0x80));  // e0837
                x.mul(0, x.r[7]);  // e083f
                x.mul(1, x.r[6]);  // e0843
                x.sub(0, x.r[1]);  // e0847
                eax = entry.wrapping_sub(0x60);  // e084b
                h.put_f32(entry.wrapping_sub(0x58), x.r[0]);  // e084f
                {
                let call = x.pass(GuestCall::new(addr::F_30BF0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0855
                let r = h.call("30bf0", call).await;  // e0855
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0855
                eax = r.eax;  // e0855
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0855
                }
                fl = Fl::from_compare(x.cmp(x.r[0], h.f32_at(0x45dbd8)));  // e085a
                pc = if fl.jbe() { 0xe08f9 } else { 0xe0867 };
            }
            0xe0867 => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0x58));  // e0867
                x.r[1] = h.f32_at(entry.wrapping_sub(0x5c));  // e086d
                x.r[3] = x.r[0];  // e0873
                x.mul(3, h.f32_at(edi.wrapping_add(0x80)));  // e0876
                x.r[2] = x.r[1];  // e087e
                x.mul(2, h.f32_at(edi.wrapping_add(0x84)));  // e0881
                x.sub(2, x.r[3]);  // e0889
                h.put_f32(entry.wrapping_sub(0x6c), x.r[2]);  // e088d
                x.r[2] = h.f32_at(edi.wrapping_add(0x7c));  // e0893
                x.mul(2, x.r[0]);  // e0898
                x.r[0] = h.f32_at(entry.wrapping_sub(0x60));  // e089c
                x.r[3] = x.r[0];  // e08a2
                x.mul(3, h.f32_at(edi.wrapping_add(0x84)));  // e08a5
                x.mul(0, h.f32_at(edi.wrapping_add(0x80)));  // e08ad
                x.sub(2, x.r[3]);  // e08b5
                h.put_f32(entry.wrapping_sub(0x68), x.r[2]);  // e08b9
                x.r[2] = h.f32_at(edi.wrapping_add(0x7c));  // e08bf
                x.mul(2, x.r[1]);  // e08c4
                x.sub(0, x.r[2]);  // e08c8
                pc = 0xe08f3;
            }
            0xe08ce => {
                ecx = h.read_u32(0x4687b0);  // e08ce
                edx = h.read_u32(ecx);  // e08d4
                eax = edi.wrapping_add(0x7c);  // e08d6
                h.write_u32(eax, edx);  // e08d9
                edx = h.read_u32(ecx.wrapping_add(0x4));  // e08db
                h.write_u32(eax.wrapping_add(0x4), edx);  // e08de
                ecx = h.read_u32(ecx.wrapping_add(0x8));  // e08e1
                h.put_f32(entry.wrapping_sub(0x6c), x.r[6]);  // e08e4
                h.put_f32(entry.wrapping_sub(0x68), x.r[7]);  // e08ea
                h.write_u32(eax.wrapping_add(0x8), ecx);  // e08f0
                pc = 0xe08f3;
            }
            0xe08f3 => {
                h.put_f32(entry.wrapping_sub(0x64), x.r[0]);  // e08f3
                pc = 0xe08f9;
            }
            0xe08f9 => {
                eax = entry.wrapping_sub(0x6c);  // e08f9
                {
                let call = x.pass(GuestCall::new(addr::F_30BF0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e08fd
                let r = h.call("30bf0", call).await;  // e08fd
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e08fd
                eax = r.eax;  // e08fd
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e08fd
                }
                x.r[3] = h.f32_at(entry.wrapping_sub(0x6c));  // e0902
                x.r[1] = h.f32_at(entry.wrapping_sub(0x68));  // e0908
                pc = 0xe090e;
            }
            0xe090e => {
                let (r, nf) = x86::sub(h.read_u32(edi.wrapping_add(0x13c)), 0xffffffff, 32); fl = nf;  // e090e
                pc = if fl.zf { 0xe09a2 } else { 0xe091b };
            }
            0xe091b => {
                eax = args[0];  // e091b
                {
                let call = x.pass(GuestCall::new(addr::F_BF5D0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0922
                let r = h.call("bf5d0", call).await;  // e0922
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0922
                eax = r.eax;  // e0922
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0922
                }
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // e0927
                pc = if fl.zf { 0xe09a2 } else { 0xe092b };
            }
            0xe092b => {
                x.r[0] = h.f32_at(ebx.wrapping_add(0x4));  // e092b
                x.mul(0, x.r[1]);  // e0930
                x.r[1] = h.f32_at(ebx);  // e0934
                x.mul(1, x.r[3]);  // e0938
                x.add(0, x.r[1]);  // e093c
                x.r[1] = h.f32_at(0x45dc9c);  // e0940
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // e0948
                pc = if fl.jbe() { 0xe09a2 } else { 0xe094d };
            }
            0xe094d => {
                edx = entry.wrapping_sub(0x34);  // e094d
                h.write_u32(entry.wrapping_sub(0x8c), edx);  // e0951
                edx = ebx;  // e0952
                ecx = entry.wrapping_sub(0x6c);  // e0954
                {
                let call = x.pass(GuestCall::new(addr::F_1417B0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi).args([h.read_u32(entry.wrapping_sub(0x8c))]), &[3, 4, 5, 6, 7]);  // e0958
                let r = h.call("1417b0", call).await;  // e0958
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0958
                eax = r.eax;  // e0958
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0958
                }
                eax = entry.wrapping_sub(0x54);  // e095d
                esi = entry.wrapping_sub(0x34);  // e0961
                {
                let call = x.pass(GuestCall::new(addr::F_142360).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0965
                let r = h.call("142360", call).await;  // e0965
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0965
                eax = r.eax;  // e0965
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0965
                }
                eax = (u32::from(h.read_u16(edi.wrapping_add(0x10c))) as u16 as i16 as i32 as u32);  // e096a
                edx = (u32::from(h.read_u16(edi.wrapping_add(0x112))) as u16 as i16 as i32 as u32);  // e0971
                esi = (u32::from(h.read_u16(edi.wrapping_add(0x10e))) as u16 as i16 as i32 as u32);  // e0978
                let (r, nf) = x86::shr(eax, 0x5, 32, fl); fl = nf;  // e097f
                eax = r;  // e097f
                let (r, nf) = x86::add(edx, edi, 32); fl = nf;  // e0982
                edx = r;  // e0982
                let (r, nf) = x86::add(esi, edi, 32); fl = nf;  // e0984
                esi = r;  // e0984
                let (r, nf) = x86::logic(eax & eax, 32); fl = nf;  // e0986
                pc = if fl.jle() { 0xe09a2 } else { 0xe098a };
            }
            0xe098a => {
                h.write_u32(entry.wrapping_sub(0x8c), edx);  // e098a
                ecx = entry.wrapping_sub(0x54);  // e098b
                h.write_u32(entry.wrapping_sub(0x90), ecx);  // e098f
                {
                let call = x.pass(GuestCall::new(addr::F_11DBB0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi).args([h.read_u32(entry.wrapping_sub(0x90)), h.read_u32(entry.wrapping_sub(0x8c))]), &[3, 4, 5, 6, 7]);  // e0990
                let r = h.call("11dbb0", call).await;  // e0990
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0990
                eax = r.eax;  // e0990
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0990
                }
                h.write_u32(entry.wrapping_sub(0x8c), esi);  // e0995
                edx = entry.wrapping_sub(0x54);  // e0996
                h.write_u32(entry.wrapping_sub(0x90), edx);  // e099a
                edx = esi;  // e099b
                {
                let call = x.pass(GuestCall::new(addr::F_11DBB0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi).args([h.read_u32(entry.wrapping_sub(0x90)), h.read_u32(entry.wrapping_sub(0x8c))]), &[3, 4, 5, 6, 7]);  // e099d
                let r = h.call("11dbb0", call).await;  // e099d
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e099d
                eax = r.eax;  // e099d
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e099d
                }
                pc = 0xe09a2;
            }
            0xe09a2 => {
                eax = h.read_u32(entry.wrapping_sub(0x6c));  // e09a2
                ecx = h.read_u32(entry.wrapping_sub(0x68));  // e09a6
                edx = h.read_u32(entry.wrapping_sub(0x64));  // e09aa
                h.write_u32(ebx, eax);  // e09ae
                h.write_u32(ebx.wrapping_add(0x4), ecx);  // e09b0
                h.write_u32(ebx.wrapping_add(0x8), edx);  // e09b3
                pc = 0xe09b6;
            }
            0xe09b6 => {
                eax = h.read_u32(edi.wrapping_add(0x390));  // e09b6
                let (r, nf) = x86::sub(eax, 0xffffffff, 32); fl = nf;  // e09bc
                pc = if fl.zf { 0xe0c5a } else { 0xe09c5 };
            }
            0xe09c5 => {
                let (r, nf) = x86::sub(u32::from(h.read_u8(edi.wrapping_add(0x3dc))), 0x6, 8); fl = nf;  // e09c5
                pc = if !fl.zf { 0xe0c5a } else { 0xe09d2 };
            }
            0xe09d2 => {
                ecx = h.read_u32(0x510c54);  // e09d2
                x.r[0] = h.f32_at(ecx.wrapping_add(0x4));  // e09d8
                ebx = args[0];  // e09dd
                x.mul(0, h.f32_at(0x45e3a0));  // e09e4
                edx = entry.wrapping_sub(0x60);  // e09ec
                h.write_u32(entry.wrapping_sub(0x8c), edx);  // e09f0
                ecx = edi.wrapping_add(0x444);  // e09f1
                h.write_u32(entry.wrapping_sub(0x90), ecx);  // e09f7
                h.write_u32(entry.wrapping_sub(0x94), eax);  // e09f8
                eax = ebx;  // e09f9
                h.put_f32(entry.wrapping_sub(0x70), x.r[0]);  // e09fb
                {
                let call = x.pass(GuestCall::new(addr::F_E5D50).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi).args([h.read_u32(entry.wrapping_sub(0x94)), h.read_u32(entry.wrapping_sub(0x90)), h.read_u32(entry.wrapping_sub(0x8c))]), &[3, 4, 5, 6, 7]);  // e0a01
                let r = h.call("e5d50", call).await;  // e0a01
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0a01
                eax = r.eax;  // e0a01
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0a01
                }
                edx = h.read_u32(0x4e0300);  // e0a06
                eax = h.read_u32(edx.wrapping_add(0x44));  // e0a0c
                eax = h.read_u32(eax.wrapping_add(ebp).wrapping_add(0x8));  // e0a0f
                edx = (edx & 0xffff_0000) | (((u32::from(h.read_u8(eax.wrapping_add(0x212))) as u8 as i8 as i32 as u32)) & 0xffff);  // e0a13
                let (r, nf) = x86::logic(ecx | 0xffffffff, 32); fl = nf;  // e0a1b
                ecx = r;  // e0a1b
                let (r, nf) = x86::sub((edx & 0xffff), 0xffff, 16); fl = nf;  // e0a1e
                pc = if fl.zf { 0xe0a2e } else { 0xe0a24 };
            }
            0xe0a24 => {
                ecx = ((edx & 0xffff) as u16 as i16 as i32 as u32);  // e0a24
                ecx = h.read_u32(eax.wrapping_add(ecx.wrapping_mul(4)).wrapping_add(0x218));  // e0a27
                pc = 0xe0a2e;
            }
            0xe0a2e => {
                {
                let call = x.pass(GuestCall::new(addr::F_1012C0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0a2e
                let r = h.call("1012c0", call).await;  // e0a2e
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0a2e
                eax = r.eax;  // e0a2e
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0a2e
                }
                edx = (edx & 0xffff_ff00) | (((eax & 0xff)) & 0xff);  // e0a33
                ecx = entry.wrapping_sub(0x60);  // e0a35
                {
                let call = x.pass(GuestCall::new(addr::F_E63B0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0a39
                let r = h.call("e63b0", call).await;  // e0a39
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0a39
                eax = r.eax;  // e0a39
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0a39
                }
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // e0a3e
                pc = if fl.zf { 0xe0c4e } else { 0xe0a46 };
            }
            0xe0a46 => {
                eax = h.read_u32(edi.wrapping_add(0x390));  // e0a46
                edx = entry.wrapping_sub(0x6c);  // e0a4c
                h.write_u32(entry.wrapping_sub(0x8c), edx);  // e0a50
                esi = edi.wrapping_add(0x168);  // e0a51
                h.write_u32(entry.wrapping_sub(0x90), esi);  // e0a57
                h.write_u32(entry.wrapping_sub(0x94), eax);  // e0a58
                eax = ebx;  // e0a59
                {
                let call = x.pass(GuestCall::new(addr::F_E5D50).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi).args([h.read_u32(entry.wrapping_sub(0x94)), h.read_u32(entry.wrapping_sub(0x90)), h.read_u32(entry.wrapping_sub(0x8c))]), &[3, 4, 5, 6, 7]);  // e0a5b
                let r = h.call("e5d50", call).await;  // e0a5b
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0a5b
                eax = r.eax;  // e0a5b
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0a5b
                }
                ecx = h.read_u32(0x4e0300);  // e0a60
                edx = h.read_u32(ecx.wrapping_add(0x44));  // e0a66
                eax = h.read_u32(edx.wrapping_add(ebp).wrapping_add(0x8));  // e0a69
                ecx = (ecx & 0xffff_0000) | (((u32::from(h.read_u8(eax.wrapping_add(0x212))) as u8 as i8 as i32 as u32)) & 0xffff);  // e0a6d
                eax = ebx;  // e0a75
                {
                let call = x.pass(GuestCall::new(addr::F_CBD50).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0a77
                let r = h.call("cbd50", call).await;  // e0a77
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0a77
                eax = r.eax;  // e0a77
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0a77
                }
                ecx = eax;  // e0a7c
                {
                let call = x.pass(GuestCall::new(addr::F_1012C0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0a7e
                let r = h.call("1012c0", call).await;  // e0a7e
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0a7e
                eax = r.eax;  // e0a7e
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0a7e
                }
                edx = (edx & 0xffff_ff00) | (((eax & 0xff)) & 0xff);  // e0a83
                ecx = entry.wrapping_sub(0x6c);  // e0a85
                {
                let call = x.pass(GuestCall::new(addr::F_E63B0).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0a89
                let r = h.call("e63b0", call).await;  // e0a89
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0a89
                eax = r.eax;  // e0a89
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0a89
                }
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // e0a8e
                pc = if fl.zf { 0xe0c4e } else { 0xe0a96 };
            }
            0xe0a96 => {
                x.r[0] = 0.0;  // e0a96
                x.r[7] = h.f32_at(entry.wrapping_sub(0x70));  // e0a99
                x.sub(0, x.r[7]);  // e0a9f
                x.r[6] = x.r[0];  // e0aa3
                x.r[0] = h.f32_at(entry.wrapping_sub(0x6c));  // e0aa6
                fl = Fl::from_compare(x.cmp(x.r[6], x.r[0]));  // e0aac
                pc = if fl.jbe() { 0xe0ab9 } else { 0xe0ab1 };
            }
            0xe0ab1 => {
                h.put_f32(entry.wrapping_sub(0x70), x.r[6]);  // e0ab1
                pc = 0xe0aca;
            }
            0xe0ab9 => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[7]));  // e0ab9
                h.put_f32(entry.wrapping_sub(0x70), x.r[7]);  // e0abc
                pc = if fl.ja() { 0xe0aca } else { 0xe0ac4 };
            }
            0xe0ac4 => {
                h.put_f32(entry.wrapping_sub(0x70), x.r[0]);  // e0ac4
                pc = 0xe0aca;
            }
            0xe0aca => {
                edx = entry.wrapping_sub(0x60);  // e0aca
                ecx = esi;  // e0ace
                {
                let call = x.pass(GuestCall::new(addr::F_11D090).eax(eax).ecx(ecx).edx(edx).ebx(ebx).esi(esi).edi(edi), &[3, 4, 5, 6, 7]);  // e0ad0
                let r = h.call("11d090", call).await;  // e0ad0
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // e0ad0
                eax = r.eax;  // e0ad0
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // e0ad0
                }
                f.ld(h.read_u32(entry.wrapping_sub(0x70)));  // e0ad5
                f.sin();  // e0ad9
                x.r[0] = h.f32_at(esi.wrapping_add(0x8));  // e0adb
                x.r[2] = h.f32_at(entry.wrapping_sub(0x5c));  // e0ae0
                x.r[3] = h.f32_at(esi.wrapping_add(0x4));  // e0ae6
                x.r[1] = h.f32_at(entry.wrapping_sub(0x58));  // e0aeb
                x.r[4] = h.f32_at(entry.wrapping_sub(0x60));  // e0af1
                x.mul(3, x.r[1]);  // e0af7
                x.mul(1, h.f32_at(esi));  // e0afb
                x.mul(0, x.r[2]);  // e0aff
                x.mul(2, h.f32_at(esi));  // e0b03
                x.sub(0, x.r[3]);  // e0b07
                x.r[3] = h.f32_at(esi.wrapping_add(0x8));  // e0b0b
                x.mul(3, x.r[4]);  // e0b10
                x.sub(1, x.r[3]);  // e0b14
                x.r[3] = x.r[1];  // e0b18
                x.r[1] = h.f32_at(esi.wrapping_add(0x4));  // e0b1b
                x.mul(1, x.r[4]);  // e0b20
                x.sub(1, x.r[2]);  // e0b24
                h.write_u32(entry.wrapping_sub(0x74), f.store(true));  // e0b28
                f.ld(h.read_u32(entry.wrapping_sub(0x70)));  // e0b2c
                x.r[4] = h.f32_at(entry.wrapping_sub(0x74));  // e0b30
                f.cos();  // e0b36
                x.mul(0, x.r[4]);  // e0b38
                x.mul(3, x.r[4]);  // e0b3c
                x.mul(1, x.r[4]);  // e0b40
                h.write_u32(entry.wrapping_sub(0x70), f.store(true));  // e0b44
                x.r[2] = h.f32_at(entry.wrapping_sub(0x70));  // e0b48
                x.r[5] = x.r[2];  // e0b4e
                x.mul(5, h.f32_at(esi));  // e0b51
                x.add(5, x.r[0]);  // e0b55
                x.r[0] = h.f32_at(esi.wrapping_add(0x4));  // e0b59
                x.mul(0, x.r[2]);  // e0b5e
                x.add(0, x.r[3]);  // e0b62
                h.put_f32(esi.wrapping_add(0x4), x.r[0]);  // e0b66
                x.r[0] = h.f32_at(esi.wrapping_add(0x8));  // e0b6b
                x.mul(0, x.r[2]);  // e0b70
                x.add(0, x.r[1]);  // e0b74
                h.put_f32(esi, x.r[5]);  // e0b78
                h.put_f32(esi.wrapping_add(0x8), x.r[0]);  // e0b7c
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(edi.wrapping_add(0x3f8)))) & 0xff);  // e0b81
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // e0b87
                pc = if fl.zf { 0xe0be9 } else { 0xe0b8b };
            }
            0xe0b8b => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0x68));  // e0b8b
                fl = Fl::from_compare(x.cmp(x.r[6], x.r[0]));  // e0b91
                pc = if fl.jbe() { 0xe0b9e } else { 0xe0b96 };
            }
            0xe0b96 => {
                h.put_f32(entry.wrapping_sub(0x70), x.r[6]);  // e0b96
                pc = 0xe0baf;
            }
            0xe0b9e => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[7]));  // e0b9e
                h.put_f32(entry.wrapping_sub(0x70), x.r[7]);  // e0ba1
                pc = if fl.ja() { 0xe0baf } else { 0xe0ba9 };
            }
            0xe0ba9 => {
                h.put_f32(entry.wrapping_sub(0x70), x.r[0]);  // e0ba9
                pc = 0xe0baf;
            }
            0xe0baf => {
                f.ld(h.read_u32(entry.wrapping_sub(0x70)));  // e0baf
                f.sin();  // e0bb3
                f.ld(h.read_u32(entry.wrapping_sub(0x70)));  // e0bb5
                f.cos();  // e0bb9
                f.ld_st(0);  // e0bbb
                f.op_mem(arith_op::MUL, h.read_u32(esi));  // e0bbd
                f.ld(h.read_u32(entry.wrapping_sub(0x60)));  // e0bbf
                f.op_st(arith_op::MUL, 0, 3);  // e0bc3
                f.faddp();  // e0bc5
                h.write_u32(esi, f.store(true));  // e0bc7
                f.ld_st(0);  // e0bc9
                f.op_mem(arith_op::MUL, h.read_u32(esi.wrapping_add(0x4)));  // e0bcb
                f.ld(h.read_u32(entry.wrapping_sub(0x5c)));  // e0bce
                f.op_st(arith_op::MUL, 0, 3);  // e0bd2
                f.faddp();  // e0bd4
                h.write_u32(esi.wrapping_add(0x4), f.store(true));  // e0bd6
                f.op_mem(arith_op::MUL, h.read_u32(esi.wrapping_add(0x8)));  // e0bd9
                f.ld(h.read_u32(entry.wrapping_sub(0x58)));  // e0bdc
                f.op_st(arith_op::MUL, 0, 2);  // e0be0
                f.faddp();  // e0be2
                h.write_u32(esi.wrapping_add(0x8), f.store(true));  // e0be4
                f.store_st(0, true);  // e0be7
                pc = 0xe0be9;
            }
            0xe0be9 => {
                edx = esi;  // e0be9
                eax = h.read_u32(edx);  // e0beb
                ecx = edi.wrapping_add(0x15c);  // e0bed
                h.write_u32(ecx, eax);  // e0bf3
                eax = h.read_u32(edx.wrapping_add(0x4));  // e0bf5
                edx = h.read_u32(edx.wrapping_add(0x8));  // e0bf8
                h.write_u32(ecx.wrapping_add(0x4), eax);  // e0bfb
                h.write_u32(ecx.wrapping_add(0x8), edx);  // e0bfe
                ecx = esi;  // e0c01
                edx = h.read_u32(ecx);  // e0c03
                eax = edi.wrapping_add(0x18c);  // e0c05
                h.write_u32(eax, edx);  // e0c0b
                edx = h.read_u32(ecx.wrapping_add(0x4));  // e0c0d
                ecx = h.read_u32(ecx.wrapping_add(0x8));  // e0c10
                h.write_u32(eax.wrapping_add(0x4), edx);  // e0c13
                h.write_u32(eax.wrapping_add(0x8), ecx);  // e0c16
                eax = esi;  // e0c19
                ecx = h.read_u32(eax);  // e0c1b
                edx = edi.wrapping_add(0x180);  // e0c1d
                h.write_u32(edx, ecx);  // e0c23
                ecx = h.read_u32(eax.wrapping_add(0x4));  // e0c25
                eax = h.read_u32(eax.wrapping_add(0x8));  // e0c28
                h.write_u32(edx.wrapping_add(0x4), ecx);  // e0c2b
                h.write_u32(edx.wrapping_add(0x8), eax);  // e0c2e
                edx = h.read_u32(esi);  // e0c31
                eax = h.read_u32(esi.wrapping_add(0x4));  // e0c33
                ecx = edi.wrapping_add(0x150);  // e0c36
                h.write_u32(ecx, edx);  // e0c3c
                edx = h.read_u32(esi.wrapping_add(0x8));  // e0c3e
                h.write_u32(ecx.wrapping_add(0x4), eax);  // e0c41
                h.write_u32(ecx.wrapping_add(0x8), edx);  // e0c44
                let (r, nf) = x86::logic(u32::from(h.read_u8(edi.wrapping_add(0x348))) | 0x20, 8); fl = nf;  // e0c47
                h.write_u8(edi.wrapping_add(0x348), (r) as u8);  // e0c47
                pc = 0xe0c4e;
            }
            0xe0c4e => {
                edi = h.read_u32(entry.wrapping_sub(0x88));  // e0c4e
                esi = h.read_u32(entry.wrapping_sub(0x84));  // e0c4f
                ebp = h.read_u32(entry.wrapping_sub(0x80));  // e0c50
                eax = (eax & 0xffff_ff00) | ((0x1) & 0xff);  // e0c51
                ebx = h.read_u32(entry.wrapping_sub(0x7c));  // e0c53
                return (eax & 0xff) as u8;
            }
            0xe0c5a => {
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0x77)))) & 0xff);  // e0c5a
                edi = h.read_u32(entry.wrapping_sub(0x88));  // e0c5e
                esi = h.read_u32(entry.wrapping_sub(0x84));  // e0c5f
                ebp = h.read_u32(entry.wrapping_sub(0x80));  // e0c60
                ebx = h.read_u32(entry.wrapping_sub(0x7c));  // e0c61
                return (eax & 0xff) as u8;
            }
            other => unreachable!("pc {other:#x}"),
        }
    }
}
