//! The vehicle physics type `f4800` (the jump table's `f00c5`), as a typed
//! kernel (docs/engine/sim-objects/object-update-bodies-units.md, "The type
//! physics"), transcribed from `h2 disasm` instruction by instruction in
//! the manner of [`super::f3010`]: each basic block is one arm of a
//! `match` on the retail address, the branches test the flags
//! ([`crate::x86::Fl`]) the instruction before them left, the registers
//! `xmm0..xmm7` are [`Xmm`]'s and the x87 stack is [`Fpu`]'s. The frame is
//! retail's: a pushed word, an outgoing argument and a vector a callee
//! is handed are where retail put them.
//!
//! `f4800 (stack: object, buffer)`; `ret 8`, no answer. Every guest callee
//! is one [`Callout`] with the registers and stack arguments retail sets:
//! the trick start `f4360` and its test `f42f0` (type 5's roll and loop: mode byte `+350`, tick counter `+351`), the trick step `f44a0` with
//! its fraction `f4250`, `a9120`, the unit scale `d1210`, the root
//! velocity `ba1d0`, the difference `f1380` (three stack arguments, which
//! retail writes into its frame rather than pushing), the vector
//! normaliser `30bf0`, the matrix product `142eb0` and trace `141f60`, and
//! the contact solver `2056e0`.

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::x86::{self, Fl};
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: the locals, the four saved
/// registers and the deepest stack arguments.
pub const FRAME_BYTES: u32 = 0xfc;

/// The guest functions.
pub mod addr {
    pub const TRICK_START: u32 = 0x000f_4360;
    pub const A9120: u32 = 0x000a_9120;
    pub const TRICK_STEP: u32 = 0x000f_44a0;
    pub const UNIT_SCALE: u32 = 0x000d_1210;
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    pub const DIFFERENCE: u32 = 0x000f_1380;
    pub const NORMALISE: u32 = 0x0003_0bf0;
    pub const TIMER_TEST: u32 = 0x000f_42f0;
    pub const FRACTION: u32 = 0x000f_4250;
    pub const PRODUCT: u32 = 0x0014_2eb0;
    pub const TRACE: u32 = 0x0014_1f60;
    pub const SOLVE: u32 = 0x0020_56e0;
}

#[allow(unused_assignments, unused_variables, unused_mut, clippy::all)]
pub async fn f4800<H: Callout>(h: &mut H, entry: u32, object: u32, buffer: u32) {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let mut args = [object, buffer];
    let mut x = Xmm::new();
    let mut f = Fpu::new();
    let mut fl = Fl::default();
    let (mut eax, mut ecx, mut edx, mut ebx, mut ebp, mut esi, mut edi) = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
    let mut pc: u32 = 0xf4800;
    loop {
        match pc {
            0xf4800 => {
                ecx = h.read_u32(0x510c54);  // f4806
                edx = u32::from(h.read_u16(ecx.wrapping_add(0x2))) as u16 as i16 as i32 as u32;  // f480c
                h.write_u32(entry.wrapping_sub(0xdc), ebx);  // f4810
                ebx = h.read_u32(0x4e0300);  // f4811
                h.write_u32(entry.wrapping_sub(0xe0), ebp);  // f4817
                h.write_u32(entry.wrapping_sub(0xe4), esi);  // f4818
                esi = args[0];  // f4819
                eax = esi;  // f4820
                let (r, nf) = x86::logic(eax & 0xffff, 32); fl = nf;  // f4822
                eax = r;  // f4822
                h.write_u32(entry.wrapping_sub(0xe8), edi);  // f4827
                edi = eax.wrapping_add(eax.wrapping_mul(2));  // f4828
                eax = h.read_u32(ebx.wrapping_add(0x44));  // f482b
                let (r, nf) = x86::shl(edi, 0x2, 32, fl); fl = nf;  // f482e
                edi = r;  // f482e
                ebp = h.read_u32(edi.wrapping_add(eax).wrapping_add(0x8));  // f4831
                x.r[0] = (edx as i32) as f32;  // f4835
                x.mul(0, h.f32_at(0x4678b8));  // f4839
                h.write_u32(entry.wrapping_sub(0xc0), edi);  // f4841
                h.put_f32(entry.wrapping_sub(0xbc), x.r[0]);  // f4845
                f.ld(h.read_u32(entry.wrapping_sub(0xbc)));  // f484b
                h.write_u32(entry.wrapping_sub(0xd8), f.store_i32(true));  // f484f
                eax = u32::from(h.read_u8(ebp.wrapping_add(0x351)));  // f4853
                let (r, nf) = x86::sub(eax, h.read_u32(entry.wrapping_sub(0xd8)), 32); fl = nf;  // f485a
                pc = if fl.jle() { 0xf4886 } else { 0xf4860 };
            }
            0xf4860 => {
                eax = esi;  // f4860
                {
                let call = x.pass(GuestCall::new(0xf4360).eax(eax), &[3, 4, 5, 6, 7]);  // f4862
                let r = h.call("attach timer f4360", call).await;  // f4862
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f4862
                eax = r.eax;  // f4862
                }
                let (r, nf) = x86::logic(eax & eax, 32); fl = nf;  // f4867
                pc = if fl.zf { 0xf4886 } else { 0xf486b };
            }
            0xf486b => {
                ecx = h.read_u32(ebx.wrapping_add(0x44));  // f486b
                ecx = h.read_u32(edi.wrapping_add(ecx).wrapping_add(0x8));  // f486e
                h.write_u32(entry.wrapping_sub(0xec), eax);  // f4872
                h.write_u32(entry.wrapping_sub(0xf0), esi);  // f4873
                h.write_u8(ecx.wrapping_add(0x350), ((eax & 0xff)) as u8);  // f4874
                h.write_u8(ecx.wrapping_add(0x351), (0x0) as u8);  // f487a
                {
                let call = x.pass(GuestCall::new(0xa9120).args([h.read_u32(entry.wrapping_sub(0xf0)), h.read_u32(entry.wrapping_sub(0xec))]), &[3, 4, 5, 6, 7]);  // f4881
                let r = h.call("a9120", call).await;  // f4881
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f4881
                }
                pc = 0xf4886;
            }
            0xf4886 => {
                eax = args[1];  // f4886
                edx = entry.wrapping_sub(0x24);  // f488d
                h.write_u32(entry.wrapping_sub(0xec), edx);  // f4894
                h.write_u32(entry.wrapping_sub(0xf0), eax);  // f4895
                ecx = entry.wrapping_sub(0x78);  // f4896
                eax = esi;  // f489a
                {
                let call = x.pass(GuestCall::new(0xf44a0).eax(eax).ecx(ecx).args([h.read_u32(entry.wrapping_sub(0xf0)), h.read_u32(entry.wrapping_sub(0xec))]), &[3, 4, 5, 6, 7]);  // f489c
                let r = h.call("attach f44a0", call).await;  // f489c
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f489c
                eax = r.eax;  // f489c
                }
                h.write_u8(entry.wrapping_sub(0xcd), ((eax & 0xff)) as u8);  // f48a1
                eax = u32::from(h.read_u8(ebp.wrapping_add(0x351)));  // f48a5
                let (r, nf) = x86::inc(eax, 32, fl); fl = nf;  // f48ac
                eax = r;  // f48ac
                let (r, nf) = x86::sub(eax, 0xfe, 32); fl = nf;  // f48ad
                pc = if fl.jle() { 0xf48b9 } else { 0xf48b4 };
            }
            0xf48b4 => {
                eax = 0xfe;  // f48b4
                pc = 0xf48b9;
            }
            0xf48b9 => {
                h.write_u8(ebp.wrapping_add(0x351), ((eax & 0xff)) as u8);  // f48b9
                f.ld(h.read_u32(ebp.wrapping_add(0x74)));  // f48bf
                f.ld(h.read_u32(ebp.wrapping_add(0x70)));  // f48c2
                esi = ebp.wrapping_add(0x70);  // f48c5
                f.ld(h.read_u32(ebp.wrapping_add(0x78)));  // f48c8
                ecx = h.read_u32(ebp);  // f48cb
                f.ld_st(1);  // f48ce
                edx = h.read_u32(0x4e3b44);  // f48d0
                f.op_st(arith_op::MUL, 0, 2);  // f48d6
                x.r[6] = h.f32_at(0x45dbc0);  // f48d8
                f.ld_st(3);  // f48e0
                let (r, nf) = x86::logic(ecx & 0xffff, 32); fl = nf;  // f48e2
                ecx = r;  // f48e2
                f.op_st(arith_op::MUL, 0, 4);  // f48e8
                let (r, nf) = x86::shl(ecx, 0x4, 32, fl); fl = nf;  // f48ea
                ecx = r;  // f48ea
                ebx = h.read_u32(ecx.wrapping_add(edx).wrapping_add(0x8));  // f48ed
                h.write_u32(entry.wrapping_sub(0x38), ebx);  // f48f1
                f.faddp();  // f48f8
                x.r[3] = x.r[6];  // f48fa
                f.sqrt();  // f48fd
                f.store_st(3, true);  // f48ff
                f.xch(1);  // f4901
                f.xch(2);  // f4903
                f.patan();  // f4905
                f.store_st(1, true);  // f4907
                h.write_u32(entry.wrapping_sub(0xd8), f.store(false));  // f4909
                f.ld(h.read_u32(0x45dbd8));  // f490d
                fl = Fl::from_eflags(f.comip(1));  // f4913
                f.store_st(0, true);  // f4915
                pc = if fl.ja() { 0xf4921 } else { 0xf4919 };
            }
            0xf4919 => {
                x.r[3] = h.f32_at(0x45dbcc);  // f4919
                pc = 0xf4921;
            }
            0xf4921 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0xd8));  // f4921
                x.r[4] = 0.0;  // f4927
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f492a
                pc = if fl.cf { 0xf4934 } else { 0xf492f };
            }
            0xf492f => {
                x.r[0] = x.r[1];  // f492f
                pc = 0xf493b;
            }
            0xf4934 => {
                x.r[0] = x.r[4];  // f4934
                x.sub(0, x.r[1]);  // f4937
                pc = 0xf493b;
            }
            0xf493b => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f493b
                pc = if fl.jbe() { 0xf4945 } else { 0xf4940 };
            }
            0xf4940 => {
                x.r[0] = x.r[4];  // f4940
                pc = 0xf4974;
            }
            0xf4945 => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f4945
                pc = if fl.cf { 0xf494f } else { 0xf494a };
            }
            0xf494a => {
                x.r[2] = x.r[1];  // f494a
                pc = 0xf4956;
            }
            0xf494f => {
                x.r[2] = x.r[4];  // f494f
                x.sub(2, x.r[1]);  // f4952
                pc = 0xf4956;
            }
            0xf4956 => {
                x.r[0] = h.f32_at(0x45e5e4);  // f4956
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[0]));  // f495e
                pc = if fl.ja() { 0xf4974 } else { 0xf4963 };
            }
            0xf4963 => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f4963
                pc = if fl.cf { 0xf496d } else { 0xf4968 };
            }
            0xf4968 => {
                x.r[0] = x.r[1];  // f4968
                pc = 0xf4974;
            }
            0xf496d => {
                x.r[0] = x.r[4];  // f496d
                x.sub(0, x.r[1]);  // f4970
                pc = 0xf4974;
            }
            0xf4974 => {
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(ebp.wrapping_add(0x348)))) & 0xff);  // f4974
                x.mul(0, x.r[3]);  // f497a
                x.mul(0, h.f32_at(0x4678d8));  // f497e
                x.mul(0, h.f32_at(0x45e5e0));  // f4986
                let (r, nf) = x86::shr(eax & 0xff, 0x4, 8, fl); fl = nf;  // f498e
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // f498e
                let (r, nf) = x86::logic((eax & 0xff) & 0x1, 8); fl = nf;  // f4991
                x.add(0, x.r[6]);  // f4993
                x.r[5] = x.r[0];  // f4997
                pc = if fl.zf { 0xf49c7 } else { 0xf499c };
            }
            0xf499c => {
                eax = args[0];  // f499c
                {
                let call = x.pass(GuestCall::new(0xd1210).eax(eax), &[3, 4, 5, 6, 7]);  // f49a3
                let r = h.call("unit scale d1210", call).await;  // f49a3
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f49a3
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // f49a3
                }
                x.r[3] = x.r[0];  // f49a8
                x.r[0] = h.f32_at(ebx.wrapping_add(0x1d0));  // f49ab
                x.sub(0, x.r[6]);  // f49b3
                x.mul(3, x.r[0]);  // f49b7
                x.add(3, x.r[6]);  // f49bb
                h.put_f32(entry.wrapping_sub(0xd8), x.r[3]);  // f49bf
                pc = 0xf49d0;
            }
            0xf49c7 => {
                h.put_f32(entry.wrapping_sub(0xd8), x.r[6]);  // f49c7
                x.r[3] = x.r[6];  // f49cd
                pc = 0xf49d0;
            }
            0xf49d0 => {
                x.r[2] = h.f32_at(ebx.wrapping_add(0x1f4));  // f49d0
                eax = args[0];  // f49d8
                ecx = entry.wrapping_sub(0x54);  // f49df
                h.write_u32(entry.wrapping_sub(0xec), ecx);  // f49e6
                x.mul(2, x.r[3]);  // f49e7
                x.mul(2, x.r[5]);  // f49eb
                ecx = entry.wrapping_sub(0xcc);  // f49ef
                h.put_f32(entry.wrapping_sub(0x2c), x.r[2]);  // f49f3
                {
                let call = x.pass(GuestCall::new(0xba1d0).eax(eax).ecx(ecx).args([h.read_u32(entry.wrapping_sub(0xec))]), &[3, 4, 5, 6, 7]);  // f49fc
                let r = h.call("root velocity ba1d0", call).await;  // f49fc
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f49fc
                }
                eax = h.read_u32(0x51e9c4);  // f4a01
                x.r[0] = h.f32_at(entry.wrapping_sub(0xcc));  // f4a06
                x.sub(0, h.f32_at(eax.wrapping_add(0xc)));  // f4a0c
                x.r[1] = h.f32_at(esi);  // f4a11
                h.put_f32(entry.wrapping_sub(0xcc), x.r[0]);  // f4a15
                x.r[0] = h.f32_at(entry.wrapping_sub(0xc8));  // f4a1b
                x.sub(0, h.f32_at(eax.wrapping_add(0x10)));  // f4a21
                h.put_f32(entry.wrapping_sub(0xc8), x.r[0]);  // f4a26
                x.r[0] = h.f32_at(entry.wrapping_sub(0xc4));  // f4a2c
                x.sub(0, h.f32_at(eax.wrapping_add(0x14)));  // f4a32
                eax = (eax & 0xffff_0000) | ((u32::from(h.read_u16(ebp.wrapping_add(0x348)))) & 0xffff);  // f4a37
                h.put_f32(entry.wrapping_sub(0xc4), x.r[0]);  // f4a3e
                x.r[0] = h.f32_at(ebp.wrapping_add(0x354));  // f4a44
                x.mul(0, x.r[3]);  // f4a4c
                x.mul(0, x.r[5]);  // f4a50
                x.mul(1, x.r[0]);  // f4a54
                h.put_f32(entry.wrapping_sub(0x84), x.r[1]);  // f4a58
                x.r[1] = h.f32_at(esi.wrapping_add(0x4));  // f4a5e
                x.mul(1, x.r[0]);  // f4a63
                ecx = (ecx & 0xffff_ff00) | (((eax & 0xff)) & 0xff);  // f4a67
                h.put_f32(entry.wrapping_sub(0x80), x.r[1]);  // f4a69
                x.r[1] = h.f32_at(esi.wrapping_add(0x8));  // f4a6f
                let (r, nf) = x86::shr(ecx & 0xff, 0x4, 8, fl); fl = nf;  // f4a74
                ecx = (ecx & 0xffff_ff00) | ((r) & 0xff);  // f4a74
                let (r, nf) = x86::logic((ecx & 0xff) & 0x1, 8); fl = nf;  // f4a77
                ecx = (ecx & 0xffff_ff00) | ((r) & 0xff);  // f4a77
                x.mul(1, x.r[0]);  // f4a7a
                h.put_f32(entry.wrapping_sub(0x7c), x.r[1]);  // f4a7e
                h.write_u8(entry.wrapping_sub(0x85), ((ecx & 0xff)) as u8);  // f4a84
                pc = if fl.zf { 0xf4a9e } else { 0xf4a8a };
            }
            0xf4a8a => {
                ecx = (ecx & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0xcd)))) & 0xff);  // f4a8a
                let (r, nf) = x86::logic((ecx & 0xff) & (ecx & 0xff), 8); fl = nf;  // f4a8e
                pc = if !fl.zf { 0xf4a9e } else { 0xf4a92 };
            }
            0xf4a92 => {
                let (r, nf) = x86::shr(eax & 0xff, 0x3, 8, fl); fl = nf;  // f4a92
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // f4a92
                let (r, nf) = x86::logic((eax & 0xff) & 0x1, 8); fl = nf;  // f4a95
                pc = if !fl.zf { 0xf4a9e } else { 0xf4a99 };
            }
            0xf4a99 => {
                x.r[0] = x.r[6];  // f4a99
                pc = 0xf4b1a;
            }
            0xf4a9e => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x354));  // f4a9e
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f4aa6
                pc = if fl.jbe() { 0xf4adc } else { 0xf4aab };
            }
            0xf4aab => {
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[4]));  // f4aab
                pc = if fl.cf { 0xf4ab5 } else { 0xf4ab0 };
            }
            0xf4ab0 => {
                x.r[0] = x.r[2];  // f4ab0
                pc = 0xf4abc;
            }
            0xf4ab5 => {
                x.r[0] = x.r[4];  // f4ab5
                x.sub(0, x.r[2]);  // f4ab8
                pc = 0xf4abc;
            }
            0xf4abc => {
                x.r[1] = h.f32_at(0x45dc70);  // f4abc
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f4ac4
                pc = if fl.jbe() { 0xf4ace } else { 0xf4ac9 };
            }
            0xf4ac9 => {
                x.r[0] = x.r[4];  // f4ac9
                pc = 0xf4b1a;
            }
            0xf4ace => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x354));  // f4ace
                x.div(0, x.r[2]);  // f4ad6
                pc = 0xf4b1a;
            }
            0xf4adc => {
                x.r[0] = h.f32_at(ebx.wrapping_add(0x1f8));  // f4adc
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f4ae4
                pc = if fl.cf { 0xf4aeb } else { 0xf4ae9 };
            }
            0xf4ae9 => {
                pc = 0xf4af6;
            }
            0xf4aeb => {
                x.r[0] = x.r[4];  // f4aeb
                x.sub(0, h.f32_at(ebx.wrapping_add(0x1f8)));  // f4aee
                pc = 0xf4af6;
            }
            0xf4af6 => {
                x.r[1] = h.f32_at(0x45dc70);  // f4af6
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f4afe
                x.r[0] = x.r[4];  // f4b01
                pc = if fl.ja() { 0xf4b1a } else { 0xf4b06 };
            }
            0xf4b06 => {
                x.r[1] = h.f32_at(ebp.wrapping_add(0x354));  // f4b06
                x.div(1, h.f32_at(ebx.wrapping_add(0x1f8)));  // f4b0e
                x.sub(0, x.r[1]);  // f4b16
                pc = 0xf4b1a;
            }
            0xf4b1a => {
                edx = h.read_u32(0x510c54);  // f4b1a
                eax = h.read_u32(edx.wrapping_add(0x4));  // f4b20
                x.r[1] = h.f32_at(ebx.wrapping_add(0x200));  // f4b23
                h.write_u32(entry.wrapping_sub(0xec), eax);  // f4b2b
                x.mul(1, x.r[0]);  // f4b2c
                h.put_f32(entry.wrapping_sub(0xf0), x.r[1]);  // f4b33
                x.r[1] = h.f32_at(ebx.wrapping_add(0x1fc));  // f4b39
                x.mul(1, x.r[0]);  // f4b41
                eax = entry.wrapping_sub(0xb8);  // f4b45
                ecx = entry.wrapping_sub(0x84);  // f4b49
                edx = entry.wrapping_sub(0xcc);  // f4b4d
                h.put_f32(entry.wrapping_sub(0xf4), x.r[1]);  // f4b51
                {
                let call = x.pass(GuestCall::new(0xf1380).eax(eax).ecx(ecx).edx(edx).args([h.read_u32(entry.wrapping_sub(0xf4)), h.read_u32(entry.wrapping_sub(0xf0)), h.read_u32(entry.wrapping_sub(0xec))]), &[3, 4, 5, 6, 7]);  // f4b56
                let r = h.call("difference f1380", call).await;  // f4b56
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f4b56
                }
                x.r[0] = h.f32_at(ebp.wrapping_add(0x354));  // f4b5b
                x.r[4] = 0.0;  // f4b63
                fl = Fl::from_compare(x.ucmp(x.r[0], x.r[4]));  // f4b66
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f4b69
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f4b6a
                pc = if fl.pf { 0xf4c62 } else { 0xf4b73 };
            }
            0xf4b73 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0x6c));  // f4b73
                x.r[2] = h.f32_at(entry.wrapping_sub(0x68));  // f4b79
                x.r[3] = h.f32_at(entry.wrapping_sub(0xcc));  // f4b82
                x.r[5] = h.f32_at(entry.wrapping_sub(0xc8));  // f4b88
                x.r[0] = x.r[1];  // f4b8e
                x.mul(0, x.r[3]);  // f4b91
                x.r[6] = x.r[2];  // f4b95
                x.mul(6, x.r[5]);  // f4b98
                x.add(0, x.r[6]);  // f4b9c
                x.r[6] = h.f32_at(entry.wrapping_sub(0x64));  // f4ba0
                x.mul(6, h.f32_at(entry.wrapping_sub(0xc4)));  // f4ba9
                x.add(0, x.r[6]);  // f4baf
                x.mul(1, x.r[0]);  // f4bb3
                x.mul(2, x.r[0]);  // f4bb7
                x.sub(3, x.r[1]);  // f4bbb
                x.sub(5, x.r[2]);  // f4bbf
                eax = entry.wrapping_sub(0x84);  // f4bc3
                h.put_f32(entry.wrapping_sub(0x84), x.r[3]);  // f4bc7
                h.put_f32(entry.wrapping_sub(0x80), x.r[5]);  // f4bcd
                h.put_f32(entry.wrapping_sub(0x7c), x.r[4]);  // f4bd3
                {
                let call = x.pass(GuestCall::new(0x30bf0).eax(eax), &[3, 4, 5, 6, 7]);  // f4bd9
                let r = h.call("normalise 30bf0", call).await;  // f4bd9
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f4bd9
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // f4bd9
                }
                fl = Fl::from_compare(x.ucmp(x.r[0], h.f32_at(0x45dbd8)));  // f4bde
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f4be5
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f4be6
                pc = if !fl.pf { 0xf4c5f } else { 0xf4beb };
            }
            0xf4beb => {
                x.r[1] = h.f32_at(ebx.wrapping_add(0x200));  // f4beb
                x.r[0] = 0.0;  // f4bf3
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f4bf6
                pc = if fl.cf { 0xf4bfd } else { 0xf4bfb };
            }
            0xf4bfb => {
                pc = 0xf4c08;
            }
            0xf4bfd => {
                x.r[1] = x.r[0];  // f4bfd
                x.sub(1, h.f32_at(ebx.wrapping_add(0x200)));  // f4c00
                pc = 0xf4c08;
            }
            0xf4c08 => {
                x.mul(1, h.f32_at(0x4678d0));  // f4c08
                x.r[2] = h.f32_at(entry.wrapping_sub(0x80));  // f4c10
                x.r[5] = h.f32_at(entry.wrapping_sub(0xb8));  // f4c16
                x.r[3] = h.f32_at(entry.wrapping_sub(0xb4));  // f4c1c
                x.r[4] = 0.0;  // f4c22
                x.sub(0, x.r[1]);  // f4c25
                x.r[1] = h.f32_at(entry.wrapping_sub(0x84));  // f4c29
                x.mul(1, x.r[0]);  // f4c2f
                x.mul(2, x.r[0]);  // f4c33
                x.mul(0, h.f32_at(entry.wrapping_sub(0x7c)));  // f4c37
                x.add(0, h.f32_at(entry.wrapping_sub(0xb0)));  // f4c3d
                x.add(5, x.r[1]);  // f4c43
                x.add(3, x.r[2]);  // f4c47
                h.put_f32(entry.wrapping_sub(0xb8), x.r[5]);  // f4c4b
                h.put_f32(entry.wrapping_sub(0xb4), x.r[3]);  // f4c51
                h.put_f32(entry.wrapping_sub(0xb0), x.r[0]);  // f4c57
                pc = 0xf4c6e;
            }
            0xf4c5f => {
                x.r[4] = 0.0;  // f4c5f
                pc = 0xf4c62;
            }
            0xf4c62 => {
                x.r[3] = h.f32_at(entry.wrapping_sub(0xb4));  // f4c62
                x.r[5] = h.f32_at(entry.wrapping_sub(0xb8));  // f4c68
                pc = 0xf4c6e;
            }
            0xf4c6e => {
                fl = Fl::from_compare(x.cmp(x.r[4], h.f32_at(ebp.wrapping_add(0x354))));  // f4c6e
                x.r[6] = h.f32_at(entry.wrapping_sub(0xc4));  // f4c75
                pc = if fl.cf { 0xf4d0d } else { 0xf4c81 };
            }
            0xf4c81 => {
                x.add(5, h.f32_at(entry.wrapping_sub(0xcc)));  // f4c81
                x.add(3, h.f32_at(entry.wrapping_sub(0xc8)));  // f4c87
                x.r[0] = x.r[6];  // f4c8d
                x.add(0, h.f32_at(entry.wrapping_sub(0xb0)));  // f4c90
                h.put_f32(entry.wrapping_sub(0x84), x.r[5]);  // f4c96
                h.put_f32(entry.wrapping_sub(0x80), x.r[3]);  // f4c9c
                h.put_f32(entry.wrapping_sub(0x7c), x.r[0]);  // f4ca2
                let (r, nf) = x86::logic(eax ^ eax, 32); fl = nf;  // f4ca8
                eax = r;  // f4ca8
                // f4caa: mov ebx, ebx
                pc = 0xf4cb0;
            }
            0xf4cb0 => {
                fl = Fl::from_compare(x.cmp(x.r[4], h.f32_at(entry.wrapping_sub(0xb8).wrapping_add(eax))));  // f4cb0
                pc = if fl.cf { 0xf4cbb } else { 0xf4cb7 };
            }
            0xf4cb7 => {
                edx = (edx & 0xffff_ff00) | ((0x1) & 0xff);  // f4cb7
                pc = 0xf4cbd;
            }
            0xf4cbb => {
                let (r, nf) = x86::logic((edx & 0xff) ^ (edx & 0xff), 8); fl = nf;  // f4cbb
                edx = (edx & 0xffff_ff00) | ((r) & 0xff);  // f4cbb
                pc = 0xf4cbd;
            }
            0xf4cbd => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0x84).wrapping_add(eax));  // f4cbd
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f4cc3
                pc = if fl.cf { 0xf4ccf } else { 0xf4cc8 };
            }
            0xf4cc8 => {
                ecx = 0x1;  // f4cc8
                pc = 0xf4cd1;
            }
            0xf4ccf => {
                let (r, nf) = x86::logic(ecx ^ ecx, 32); fl = nf;  // f4ccf
                ecx = r;  // f4ccf
                pc = 0xf4cd1;
            }
            0xf4cd1 => {
                edx = edx & 0xff;  // f4cd1
                let (r, nf) = x86::sub(ecx, edx, 32); fl = nf;  // f4cd4
                pc = if !fl.zf { 0xf4ce0 } else { 0xf4cd8 };
            }
            0xf4cd8 => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0xb8).wrapping_add(eax));  // f4cd8
                pc = 0xf4ce9;
            }
            0xf4ce0 => {
                x.r[0] = x.r[4];  // f4ce0
                x.sub(0, h.f32_at(entry.wrapping_sub(0xcc).wrapping_add(eax)));  // f4ce3
                pc = 0xf4ce9;
            }
            0xf4ce9 => {
                h.put_f32(entry.wrapping_sub(0xb8).wrapping_add(eax), x.r[0]);  // f4ce9
                let (r, nf) = x86::add(eax, 0x4, 32); fl = nf;  // f4cef
                eax = r;  // f4cef
                let (r, nf) = x86::sub(eax, 0xc, 32); fl = nf;  // f4cf2
                pc = if fl.jl() { 0xf4cb0 } else { 0xf4cf7 };
            }
            0xf4cf7 => {
                x.r[3] = h.f32_at(entry.wrapping_sub(0xb4));  // f4cf7
                x.r[5] = h.f32_at(entry.wrapping_sub(0xb8));  // f4cfd
                edi = h.read_u32(entry.wrapping_sub(0xc0));  // f4d03
                h.put_f32(entry.wrapping_sub(0xb0), x.r[4]);  // f4d07
                pc = 0xf4d0d;
            }
            0xf4d0d => {
                eax = args[0];  // f4d0d
                {
                let call = x.pass(GuestCall::new(0xf42f0).eax(eax), &[3, 4, 5, 6, 7]);  // f4d14
                let r = h.call("attach timer f42f0", call).await;  // f4d14
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f4d14
                eax = r.eax;  // f4d14
                }
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f4d19
                pc = if fl.zf { 0xf4d2f } else { 0xf4d1d };
            }
            0xf4d1d => {
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(ebp.wrapping_add(0x350)))) & 0xff);  // f4d1d
                let (r, nf) = x86::sub(eax & 0xff, 0x1, 8); fl = nf;  // f4d23
                pc = if fl.zf { 0xf4d2b } else { 0xf4d27 };
            }
            0xf4d27 => {
                let (r, nf) = x86::sub(eax & 0xff, 0x2, 8); fl = nf;  // f4d27
                pc = if !fl.zf { 0xf4d2f } else { 0xf4d2b };
            }
            0xf4d2b => {
                eax = (eax & 0xffff_ff00) | ((0x1) & 0xff);  // f4d2b
                pc = 0xf4d31;
            }
            0xf4d2f => {
                let (r, nf) = x86::logic((eax & 0xff) ^ (eax & 0xff), 8); fl = nf;  // f4d2f
                eax = (eax & 0xffff_ff00) | ((r) & 0xff);  // f4d2f
                pc = 0xf4d31;
            }
            0xf4d31 => {
                ecx = (ecx & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0x85)))) & 0xff);  // f4d31
                let (r, nf) = x86::logic((ecx & 0xff) & (ecx & 0xff), 8); fl = nf;  // f4d35
                pc = if fl.zf { 0xf4d43 } else { 0xf4d39 };
            }
            0xf4d39 => {
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f4d39
                pc = if fl.zf { 0xf502e } else { 0xf4d41 };
            }
            0xf4d41 => {
                pc = 0xf4d47;
            }
            0xf4d43 => {
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f4d43
                pc = if fl.zf { 0xf4d6f } else { 0xf4d47 };
            }
            0xf4d47 => {
                eax = args[0];  // f4d47
                {
                let call = x.pass(GuestCall::new(0xf4250).eax(eax), &[3, 4, 5, 6, 7]);  // f4d4e
                let r = h.call("attach fraction f4250", call).await;  // f4d4e
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f4d4e
                x.r[0] = f32::from_bits(r.xmm0 as u32);  // f4d4e
                }
                x.r[5] = h.f32_at(0x45dbc0);  // f4d53
                x.sub(5, x.r[0]);  // f4d5b
                x.mul(5, h.f32_at(0x4678cc));  // f4d5f
                x.mul(5, h.f32_at(entry.wrapping_sub(0xd8)));  // f4d67
                pc = 0xf4d77;
            }
            0xf4d6f => {
                x.r[5] = h.f32_at(0x45dbc0);  // f4d6f
                pc = 0xf4d77;
            }
            0xf4d77 => {
                x.r[0] = h.f32_at(ebx.wrapping_add(0x1f4));  // f4d77
                x.mul(0, x.r[5]);  // f4d7f
                x.r[2] = x.r[0];  // f4d83
                x.r[1] = x.r[0];  // f4d86
                x.r[0] = h.f32_at(ebp.wrapping_add(0x358));  // f4d89
                x.mul(0, x.r[5]);  // f4d91
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f4d95
                pc = if fl.jbe() { 0xf4dc4 } else { 0xf4d9a };
            }
            0xf4d9a => {
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[4]));  // f4d9a
                pc = if fl.cf { 0xf4da1 } else { 0xf4d9f };
            }
            0xf4d9f => {
                pc = 0xf4da8;
            }
            0xf4da1 => {
                x.r[1] = x.r[4];  // f4da1
                x.sub(1, x.r[2]);  // f4da4
                pc = 0xf4da8;
            }
            0xf4da8 => {
                x.r[3] = h.f32_at(0x45dc70);  // f4da8
                fl = Fl::from_compare(x.cmp(x.r[3], x.r[1]));  // f4db0
                pc = if fl.ja() { 0xf4ded } else { 0xf4db5 };
            }
            0xf4db5 => {
                x.r[1] = x.r[0];  // f4db5
                x.div(1, x.r[2]);  // f4db8
                h.put_f32(entry.wrapping_sub(0xd4), x.r[1]);  // f4dbc
                pc = 0xf4df3;
            }
            0xf4dc4 => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f4dc4
                pc = if fl.cf { 0xf4dce } else { 0xf4dc9 };
            }
            0xf4dc9 => {
                x.r[2] = x.r[1];  // f4dc9
                pc = 0xf4dd5;
            }
            0xf4dce => {
                x.r[2] = x.r[4];  // f4dce
                x.sub(2, x.r[1]);  // f4dd1
                pc = 0xf4dd5;
            }
            0xf4dd5 => {
                x.r[3] = h.f32_at(0x45dc70);  // f4dd5
                fl = Fl::from_compare(x.cmp(x.r[3], x.r[2]));  // f4ddd
                pc = if fl.ja() { 0xf4ded } else { 0xf4de2 };
            }
            0xf4de2 => {
                x.r[2] = x.r[0];  // f4de2
                x.div(2, x.r[1]);  // f4de5
                x.sub(4, x.r[2]);  // f4de9
                pc = 0xf4ded;
            }
            0xf4ded => {
                h.put_f32(entry.wrapping_sub(0xd4), x.r[4]);  // f4ded
                pc = 0xf4df3;
            }
            0xf4df3 => {
                x.r[3] = h.f32_at(entry.wrapping_sub(0x6c));  // f4df3
                x.r[2] = h.f32_at(entry.wrapping_sub(0x68));  // f4df9
                eax = h.read_u32(0x510c54);  // f4e02
                ecx = h.read_u32(eax.wrapping_add(0x4));  // f4e07
                x.r[1] = x.r[0];  // f4e0a
                x.mul(1, x.r[3]);  // f4e0d
                h.put_f32(entry.wrapping_sub(0x84), x.r[1]);  // f4e11
                x.r[1] = x.r[2];  // f4e17
                x.mul(1, x.r[0]);  // f4e1a
                h.put_f32(entry.wrapping_sub(0x80), x.r[1]);  // f4e1e
                x.r[1] = h.f32_at(entry.wrapping_sub(0x64));  // f4e24
                x.r[4] = x.r[1];  // f4e2d
                x.mul(4, x.r[0]);  // f4e30
                h.put_f32(entry.wrapping_sub(0x7c), x.r[4]);  // f4e34
                x.r[0] = x.r[3];  // f4e3a
                x.mul(0, h.f32_at(entry.wrapping_sub(0xcc)));  // f4e3d
                x.r[4] = x.r[2];  // f4e43
                x.mul(4, h.f32_at(entry.wrapping_sub(0xc8)));  // f4e46
                x.add(0, x.r[4]);  // f4e4c
                x.r[4] = x.r[1];  // f4e50
                x.mul(4, x.r[6]);  // f4e53
                x.add(0, x.r[4]);  // f4e57
                x.mul(1, x.r[0]);  // f4e5b
                h.put_f32(entry.wrapping_sub(0x3c), x.r[1]);  // f4e5f
                x.mul(3, x.r[0]);  // f4e68
                x.mul(2, x.r[0]);  // f4e6c
                h.put_f32(entry.wrapping_sub(0xbc), x.r[0]);  // f4e70
                x.r[0] = h.f32_at(entry.wrapping_sub(0xd4));  // f4e76
                h.write_u32(entry.wrapping_sub(0xec), ecx);  // f4e7c
                x.r[1] = x.r[0];  // f4e7d
                x.mul(1, x.r[5]);  // f4e80
                x.mul(1, h.f32_at(ebx.wrapping_add(0x238)));  // f4e84
                h.put_f32(entry.wrapping_sub(0xf0), x.r[1]);  // f4e8f
                x.r[1] = h.f32_at(ebx.wrapping_add(0x234));  // f4e95
                x.mul(1, x.r[0]);  // f4e9d
                eax = entry.wrapping_sub(0x54);  // f4ea1
                ecx = entry.wrapping_sub(0x84);  // f4ea8
                edx = entry.wrapping_sub(0x44);  // f4eac
                h.put_f32(entry.wrapping_sub(0x44), x.r[3]);  // f4eb3
                h.put_f32(entry.wrapping_sub(0x40), x.r[2]);  // f4ebc
                h.put_f32(entry.wrapping_sub(0xf4), x.r[1]);  // f4ec5
                {
                let call = x.pass(GuestCall::new(0xf1380).eax(eax).ecx(ecx).edx(edx).args([h.read_u32(entry.wrapping_sub(0xf4)), h.read_u32(entry.wrapping_sub(0xf0)), h.read_u32(entry.wrapping_sub(0xec))]), &[3, 4, 5, 6, 7]);  // f4eca
                let r = h.call("difference f1380", call).await;  // f4eca
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f4eca
                }
                x.r[7] = h.f32_at(entry.wrapping_sub(0xb8));  // f4ecf
                x.r[4] = h.f32_at(entry.wrapping_sub(0x64));  // f4ed5
                x.r[6] = h.f32_at(entry.wrapping_sub(0x6c));  // f4ede
                x.r[5] = h.f32_at(entry.wrapping_sub(0x68));  // f4ee4
                x.r[0] = x.r[4];  // f4eed
                x.mul(0, h.f32_at(entry.wrapping_sub(0xb0)));  // f4ef0
                x.r[1] = x.r[7];  // f4ef6
                x.mul(1, x.r[6]);  // f4ef9
                x.add(0, x.r[1]);  // f4efd
                x.r[1] = h.f32_at(entry.wrapping_sub(0xb4));  // f4f01
                x.mul(1, x.r[5]);  // f4f07
                x.add(0, x.r[1]);  // f4f0b
                x.mul(0, h.f32_at(entry.wrapping_sub(0xd4)));  // f4f0f
                x.r[1] = x.r[0];  // f4f15
                x.mul(1, x.r[6]);  // f4f18
                x.r[2] = x.r[5];  // f4f1c
                x.mul(2, x.r[0]);  // f4f1f
                x.r[3] = x.r[4];  // f4f23
                x.mul(3, x.r[0]);  // f4f26
                x.r[0] = x.r[7];  // f4f2a
                x.sub(0, x.r[1]);  // f4f2d
                x.r[1] = h.f32_at(entry.wrapping_sub(0xb4));  // f4f31
                x.sub(1, x.r[2]);  // f4f37
                x.r[2] = h.f32_at(entry.wrapping_sub(0xb0));  // f4f3b
                x.sub(2, x.r[3]);  // f4f41
                x.r[3] = h.f32_at(entry.wrapping_sub(0x54));  // f4f45
                x.add(3, x.r[0]);  // f4f4e
                x.r[0] = h.f32_at(entry.wrapping_sub(0x50));  // f4f52
                x.add(0, x.r[1]);  // f4f5b
                h.put_f32(entry.wrapping_sub(0xb4), x.r[0]);  // f4f5f
                x.r[0] = h.f32_at(entry.wrapping_sub(0x4c));  // f4f65
                x.add(0, x.r[2]);  // f4f6e
                h.put_f32(entry.wrapping_sub(0xb0), x.r[0]);  // f4f72
                x.r[0] = h.f32_at(ebp.wrapping_add(0x358));  // f4f78
                fl = Fl::from_compare(x.ucmp(x.r[0], h.f32_at(0x45dbd8)));  // f4f80
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f4f87
                h.put_f32(entry.wrapping_sub(0xb8), x.r[3]);  // f4f88
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f4f8e
                pc = if fl.pf { 0xf5019 } else { 0xf4f97 };
            }
            0xf4f97 => {
                x.r[7] = h.f32_at(entry.wrapping_sub(0xbc));  // f4f97
                x.r[0] = 0.0;  // f4f9d
                fl = Fl::from_compare(x.cmp(x.r[7], x.r[0]));  // f4fa0
                pc = if fl.cf { 0xf4faa } else { 0xf4fa5 };
            }
            0xf4fa5 => {
                x.r[2] = x.r[7];  // f4fa5
                pc = 0xf4fb1;
            }
            0xf4faa => {
                x.r[2] = x.r[0];  // f4faa
                x.sub(2, x.r[7]);  // f4fad
                pc = 0xf4fb1;
            }
            0xf4fb1 => {
                x.r[1] = h.f32_at(0x4678d0);  // f4fb1
                x.mul(1, h.f32_at(ebx.wrapping_add(0x238)));  // f4fb9
                x.r[3] = x.r[1];  // f4fc1
                x.r[1] = x.r[0];  // f4fc4
                x.sub(1, x.r[2]);  // f4fc7
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[3]));  // f4fcb
                pc = if fl.ja() { 0xf4fdb } else { 0xf4fd0 };
            }
            0xf4fd0 => {
                fl = Fl::from_compare(x.cmp(x.r[3], x.r[2]));  // f4fd0
                x.r[1] = x.r[2];  // f4fd3
                pc = if fl.ja() { 0xf4fdb } else { 0xf4fd8 };
            }
            0xf4fd8 => {
                x.r[1] = x.r[3];  // f4fd8
                pc = 0xf4fdb;
            }
            0xf4fdb => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[7]));  // f4fdb
                pc = if fl.jbe() { 0xf4fe5 } else { 0xf4fe0 };
            }
            0xf4fe0 => {
                x.r[0] = x.r[1];  // f4fe0
                pc = 0xf4fe9;
            }
            0xf4fe5 => {
                x.sub(0, x.r[1]);  // f4fe5
                pc = 0xf4fe9;
            }
            0xf4fe9 => {
                x.mul(6, x.r[0]);  // f4fe9
                x.add(6, h.f32_at(entry.wrapping_sub(0xb8)));  // f4fed
                x.mul(5, x.r[0]);  // f4ff3
                x.add(5, h.f32_at(entry.wrapping_sub(0xb4)));  // f4ff7
                x.mul(4, x.r[0]);  // f4ffd
                x.add(4, h.f32_at(entry.wrapping_sub(0xb0)));  // f5001
                h.put_f32(entry.wrapping_sub(0xb8), x.r[6]);  // f5007
                h.put_f32(entry.wrapping_sub(0xb4), x.r[5]);  // f500d
                h.put_f32(entry.wrapping_sub(0xb0), x.r[4]);  // f5013
                pc = 0xf5019;
            }
            0xf5019 => {
                x.r[3] = h.f32_at(entry.wrapping_sub(0xb4));  // f5019
                x.r[5] = h.f32_at(entry.wrapping_sub(0xb8));  // f501f
                x.r[6] = h.f32_at(entry.wrapping_sub(0xc4));  // f5025
                x.r[4] = 0.0;  // f502b
                pc = 0xf502e;
            }
            0xf502e => {
                f.ld(h.read_u32(entry.wrapping_sub(0xcc)));  // f502e
                x.r[0] = h.f32_at(ebp.wrapping_add(0x354));  // f5032
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f503a
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xcc)));  // f503d
                f.ld(h.read_u32(entry.wrapping_sub(0xc8)));  // f5041
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xc8)));  // f5045
                f.faddp();  // f5049
                f.sqrt();  // f504b
                h.write_u32(entry.wrapping_sub(0xbc), f.store(true));  // f504d
                pc = if fl.cf { 0xf5058 } else { 0xf5053 };
            }
            0xf5053 => {
                x.r[2] = x.r[0];  // f5053
                pc = 0xf5063;
            }
            0xf5058 => {
                x.r[2] = x.r[4];  // f5058
                x.sub(2, h.f32_at(ebp.wrapping_add(0x354)));  // f505b
                pc = 0xf5063;
            }
            0xf5063 => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x358));  // f5063
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f506b
                pc = if fl.cf { 0xf5075 } else { 0xf5070 };
            }
            0xf5070 => {
                x.r[1] = x.r[0];  // f5070
                pc = 0xf5080;
            }
            0xf5075 => {
                x.r[1] = x.r[4];  // f5075
                x.sub(1, h.f32_at(ebp.wrapping_add(0x358)));  // f5078
                pc = 0xf5080;
            }
            0xf5080 => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0xbc));  // f5080
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f5086
                pc = if fl.jbe() { 0xf50a7 } else { 0xf508b };
            }
            0xf508b => {
                x.r[1] = h.f32_at(ebp.wrapping_add(0x358));  // f508b
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f5093
                pc = if fl.cf { 0xf509a } else { 0xf5098 };
            }
            0xf5098 => {
                pc = 0xf50aa;
            }
            0xf509a => {
                x.r[1] = x.r[4];  // f509a
                x.sub(1, h.f32_at(ebp.wrapping_add(0x358)));  // f509d
                pc = 0xf50aa;
            }
            0xf50a7 => {
                x.r[1] = x.r[0];  // f50a7
                pc = 0xf50aa;
            }
            0xf50aa => {
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[1]));  // f50aa
                pc = if fl.jbe() { 0xf50cb } else { 0xf50af };
            }
            0xf50af => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x354));  // f50af
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f50b7
                pc = if fl.cf { 0xf50be } else { 0xf50bc };
            }
            0xf50bc => {
                pc = 0xf5104;
            }
            0xf50be => {
                x.r[0] = x.r[4];  // f50be
                x.sub(0, h.f32_at(ebp.wrapping_add(0x354)));  // f50c1
                pc = 0xf5104;
            }
            0xf50cb => {
                x.r[1] = h.f32_at(ebp.wrapping_add(0x358));  // f50cb
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f50d3
                pc = if fl.cf { 0xf50da } else { 0xf50d8 };
            }
            0xf50d8 => {
                pc = 0xf50e5;
            }
            0xf50da => {
                x.r[1] = x.r[4];  // f50da
                x.sub(1, h.f32_at(ebp.wrapping_add(0x358)));  // f50dd
                pc = 0xf50e5;
            }
            0xf50e5 => {
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f50e5
                pc = if fl.jbe() { 0xf5104 } else { 0xf50ea };
            }
            0xf50ea => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x358));  // f50ea
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f50f2
                pc = if fl.cf { 0xf50f9 } else { 0xf50f7 };
            }
            0xf50f7 => {
                pc = 0xf5104;
            }
            0xf50f9 => {
                x.r[0] = x.r[4];  // f50f9
                x.sub(0, h.f32_at(ebp.wrapping_add(0x358)));  // f50fc
                pc = 0xf5104;
            }
            0xf5104 => {
                x.r[7] = h.f32_at(0x4678c8);  // f5104
                x.sub(0, x.r[7]);  // f510c
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f5110
                x.r[2] = x.r[4];  // f5113
                pc = if fl.ja() { 0xf511b } else { 0xf5118 };
            }
            0xf5118 => {
                x.r[2] = x.r[0];  // f5118
                pc = 0xf511b;
            }
            0xf511b => {
                x.r[1] = h.f32_at(0x4678c4);  // f511b
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[1]));  // f5123
                pc = if fl.jbe() { 0xf512d } else { 0xf5128 };
            }
            0xf5128 => {
                x.r[0] = x.r[1];  // f5128
                pc = 0xf5135;
            }
            0xf512d => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f512d
                pc = if fl.jbe() { 0xf5135 } else { 0xf5132 };
            }
            0xf5132 => {
                x.r[0] = x.r[4];  // f5132
                pc = 0xf5135;
            }
            0xf5135 => {
                x.sub(1, x.r[7]);  // f5135
                x.r[7] = h.f32_at(0x45dbc0);  // f5139
                x.div(0, x.r[1]);  // f5141
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f5145
                pc = if fl.jbe() { 0xf514f } else { 0xf514a };
            }
            0xf514a => {
                x.r[0] = x.r[4];  // f514a
                pc = 0xf5157;
            }
            0xf514f => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[7]));  // f514f
                pc = if fl.jbe() { 0xf5157 } else { 0xf5154 };
            }
            0xf5154 => {
                x.r[0] = x.r[7];  // f5154
                pc = 0xf5157;
            }
            0xf5157 => {
                x.r[1] = h.f32_at(ebp.wrapping_add(0x354));  // f5157
                fl = Fl::from_compare(x.ucmp(x.r[1], x.r[4]));  // f515f
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f5162
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f5163
                pc = if fl.pf { 0xf519b } else { 0xf5168 };
            }
            0xf5168 => {
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0xcd)))) & 0xff);  // f5168
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f516c
                pc = if !fl.zf { 0xf519b } else { 0xf5170 };
            }
            0xf5170 => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[6]));  // f5170
                pc = if fl.jbe() { 0xf517a } else { 0xf5175 };
            }
            0xf5175 => {
                x.r[1] = x.r[4];  // f5175
                pc = 0xf5185;
            }
            0xf517a => {
                fl = Fl::from_compare(x.cmp(x.r[6], x.r[7]));  // f517a
                x.r[1] = x.r[7];  // f517d
                pc = if fl.ja() { 0xf5185 } else { 0xf5182 };
            }
            0xf5182 => {
                x.r[1] = x.r[6];  // f5182
                pc = 0xf5185;
            }
            0xf5185 => {
                x.mul(1, h.f32_at(0x45dc5c));  // f5185
                x.r[2] = x.r[7];  // f518d
                x.sub(2, x.r[1]);  // f5190
                x.mul(2, x.r[0]);  // f5194
                x.r[0] = x.r[2];  // f5198
                pc = 0xf519b;
            }
            0xf519b => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f519b
                pc = if fl.jbe() { 0xf51a5 } else { 0xf51a0 };
            }
            0xf51a0 => {
                x.r[0] = x.r[4];  // f51a0
                pc = 0xf51ad;
            }
            0xf51a5 => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[7]));  // f51a5
                pc = if fl.jbe() { 0xf51ad } else { 0xf51aa };
            }
            0xf51aa => {
                x.r[0] = x.r[7];  // f51aa
                pc = 0xf51ad;
            }
            0xf51ad => {
                eax = args[1];  // f51ad
                x.r[1] = h.f32_at(ebx.wrapping_add(0x2e0));  // f51b4
                edx = h.read_u32(0x51e9c4);  // f51bc
                x.mul(1, x.r[0]);  // f51c2
                x.mul(1, h.f32_at(edx));  // f51c6
                x.r[0] = h.f32_at(eax.wrapping_add(0x6c));  // f51ca
                x.mul(0, h.f32_at(ebp.wrapping_add(0x25c)));  // f51cf
                x.add(1, h.f32_at(entry.wrapping_sub(0xb0)));  // f51d7
                x.r[2] = x.r[0];  // f51dd
                x.mul(3, x.r[0]);  // f51e0
                x.mul(0, x.r[1]);  // f51e4
                x.r[1] = h.f32_at(ebp.wrapping_add(0x7c));  // f51e8
                x.mul(1, h.f32_at(esi.wrapping_add(0x8)));  // f51ed
                h.put_f32(entry.wrapping_sub(0x3c), x.r[0]);  // f51f2
                x.r[0] = h.f32_at(ebx.wrapping_add(0x210));  // f51fb
                x.mul(0, h.f32_at(0x45dc54));  // f5203
                h.put_f32(entry.wrapping_sub(0x30), x.r[0]);  // f520b
                h.put_f32(entry.wrapping_sub(0x34), x.r[0]);  // f5214
                x.r[0] = h.f32_at(esi.wrapping_add(0x4));  // f521d
                x.mul(0, h.f32_at(ebp.wrapping_add(0x84)));  // f5222
                x.mul(2, x.r[5]);  // f522a
                h.put_f32(entry.wrapping_sub(0x44), x.r[2]);  // f522e
                x.r[2] = h.f32_at(ebp.wrapping_add(0x80));  // f5237
                x.mul(2, h.f32_at(esi.wrapping_add(0x8)));  // f523f
                x.sub(2, x.r[0]);  // f5244
                x.r[0] = h.f32_at(ebp.wrapping_add(0x84));  // f5248
                x.mul(0, h.f32_at(esi));  // f5250
                ecx = esi;  // f5254
                edx = h.read_u32(ecx);  // f5256
                eax = h.read_u32(ecx.wrapping_add(0x4));  // f5258
                ecx = h.read_u32(ecx.wrapping_add(0x8));  // f525b
                x.sub(0, x.r[1]);  // f525e
                x.r[1] = h.f32_at(ebp.wrapping_add(0x80));  // f5262
                x.mul(1, h.f32_at(esi));  // f526a
                h.write_u32(entry.wrapping_sub(0x74), eax);  // f526e
                eax = h.read_u32(ebp.wrapping_add(0x80));  // f5272
                h.put_f32(entry.wrapping_sub(0x68), x.r[0]);  // f5278
                x.r[0] = h.f32_at(esi.wrapping_add(0x4));  // f5281
                x.mul(0, h.f32_at(ebp.wrapping_add(0x7c)));  // f5286
                h.write_u32(entry.wrapping_sub(0x5c), eax);  // f528b
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0xcd)))) & 0xff);  // f5292
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f5296
                h.write_u32(entry.wrapping_sub(0x78), edx);  // f5298
                edx = h.read_u32(ebp.wrapping_add(0x7c));  // f529c
                h.write_u32(entry.wrapping_sub(0x70), ecx);  // f529f
                ecx = h.read_u32(ebp.wrapping_add(0x84));  // f52a3
                x.sub(0, x.r[1]);  // f52a9
                h.put_f32(entry.wrapping_sub(0x40), x.r[3]);  // f52ad
                h.put_f32(entry.wrapping_sub(0x6c), x.r[2]);  // f52b6
                h.put_f32(entry.wrapping_sub(0x64), x.r[0]);  // f52bc
                h.write_u32(entry.wrapping_sub(0x60), edx);  // f52c5
                h.write_u32(entry.wrapping_sub(0x58), ecx);  // f52cc
                pc = if fl.zf { 0xf52f6 } else { 0xf52d5 };
            }
            0xf52d5 => {
                ecx = 0x9;  // f52d5
                esi = entry.wrapping_sub(0x24);  // f52da
                edi = entry.wrapping_sub(0xac);  // f52e1
                (edi, esi) = x86::rep_movsd(h, edi, esi, ecx); ecx = 0;  // f52e5
                x.r[6] = h.f32_at(entry.wrapping_sub(0xa8));  // f52e7
                edi = h.read_u32(entry.wrapping_sub(0xc0));  // f52ed
                pc = 0xf53e2;
            }
            0xf52f6 => {
                edx = ebp.wrapping_add(0x150);  // f52f6
                eax = h.read_u32(edx);  // f52fc
                ecx = h.read_u32(edx.wrapping_add(0x4));  // f52fe
                edx = h.read_u32(edx.wrapping_add(0x8));  // f5301
                h.write_u32(entry.wrapping_sub(0xac), eax);  // f5304
                eax = h.read_u32(0x4687b0);  // f5308
                x.r[3] = h.f32_at(entry.wrapping_sub(0xac));  // f530d
                h.write_u32(entry.wrapping_sub(0xa4), edx);  // f5313
                x.r[1] = h.f32_at(entry.wrapping_sub(0xa4));  // f5317
                x.r[0] = x.r[4];  // f531d
                x.sub(0, x.r[1]);  // f5320
                x.mul(3, x.r[0]);  // f5324
                x.add(3, h.f32_at(eax));  // f5328
                h.write_u32(entry.wrapping_sub(0xa8), ecx);  // f532c
                x.r[6] = h.f32_at(entry.wrapping_sub(0xa8));  // f5330
                h.put_f32(entry.wrapping_sub(0x94), x.r[3]);  // f5336
                f.ld(h.read_u32(entry.wrapping_sub(0x94)));  // f533c
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x94)));  // f5340
                x.r[5] = x.r[6];  // f5344
                x.mul(5, x.r[0]);  // f5347
                x.add(5, h.f32_at(eax.wrapping_add(0x4)));  // f534b
                x.mul(0, x.r[1]);  // f5350
                x.add(0, h.f32_at(eax.wrapping_add(0x8)));  // f5354
                h.put_f32(entry.wrapping_sub(0x8c), x.r[0]);  // f5359
                f.ld(h.read_u32(entry.wrapping_sub(0x8c)));  // f535f
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x8c)));  // f5363
                h.put_f32(entry.wrapping_sub(0x90), x.r[5]);  // f5367
                f.faddp();  // f536d
                f.ld(h.read_u32(entry.wrapping_sub(0x90)));  // f536f
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x90)));  // f5373
                f.faddp();  // f5377
                f.sqrt();  // f5379
                h.write_u32(entry.wrapping_sub(0xd8), f.store(false));  // f537b
                f.abs();  // f537f
                f.ld(h.read_u32(0x45dbdc));  // f5381
                fl = Fl::from_eflags(f.comip(1));  // f5387
                f.store_st(0, true);  // f5389
                pc = if fl.ja() { 0xf53c9 } else { 0xf538d };
            }
            0xf538d => {
                x.r[1] = x.r[7];  // f538d
                x.div(1, h.f32_at(entry.wrapping_sub(0xd8)));  // f5390
                x.r[7] = x.r[1];  // f5396
                x.mul(7, x.r[3]);  // f5399
                x.mul(0, x.r[1]);  // f539d
                x.r[3] = x.r[0];  // f53a1
                x.r[0] = h.f32_at(entry.wrapping_sub(0xd8));  // f53a4
                fl = Fl::from_compare(x.ucmp(x.r[0], x.r[4]));  // f53aa
                eax = (eax & 0xffff_00ff) | (fl.ah() << 8);  // f53ad
                let (r, nf) = x86::logic(((eax >> 8) & 0xff) & 0x44, 8); fl = nf;  // f53ae
                x.mul(5, x.r[1]);  // f53b1
                h.put_f32(entry.wrapping_sub(0x94), x.r[7]);  // f53b5
                h.put_f32(entry.wrapping_sub(0x90), x.r[5]);  // f53bb
                h.put_f32(entry.wrapping_sub(0x8c), x.r[3]);  // f53c1
                pc = if fl.pf { 0xf53f4 } else { 0xf53c9 };
            }
            0xf53c9 => {
                eax = h.read_u32(0x4687a8);  // f53c9
                ecx = h.read_u32(eax);  // f53ce
                edx = h.read_u32(eax.wrapping_add(0x4));  // f53d0
                eax = h.read_u32(eax.wrapping_add(0x8));  // f53d3
                h.write_u32(entry.wrapping_sub(0x94), ecx);  // f53d6
                h.write_u32(entry.wrapping_sub(0x90), edx);  // f53da
                h.write_u32(entry.wrapping_sub(0x8c), eax);  // f53de
                pc = 0xf53e2;
            }
            0xf53e2 => {
                x.r[3] = h.f32_at(entry.wrapping_sub(0x8c));  // f53e2
                x.r[5] = h.f32_at(entry.wrapping_sub(0x90));  // f53e8
                x.r[7] = h.f32_at(entry.wrapping_sub(0x94));  // f53ee
                pc = 0xf53f4;
            }
            0xf53f4 => {
                ecx = h.read_u32(ebp.wrapping_add(0x134));  // f53f4
                let (r, nf) = x86::shr(ecx, 0x1, 32, fl); fl = nf;  // f53fa
                ecx = r;  // f53fa
                let (r, nf) = x86::logic((ecx & 0xff) & 0x1, 8); fl = nf;  // f53fc
                pc = if fl.zf { 0xf5508 } else { 0xf5405 };
            }
            0xf5405 => {
                edx = h.read_u32(0x4e0300);  // f5405
                edx = h.read_u32(edx.wrapping_add(0x44));  // f540b
                ecx = h.read_u32(edx.wrapping_add(edi).wrapping_add(0x8));  // f540e
                eax = h.read_u32(ecx.wrapping_add(0x248));  // f5412
                let (r, nf) = x86::sub(eax, 0xffffffff, 32); fl = nf;  // f5418
                pc = if fl.zf { 0xf5429 } else { 0xf541d };
            }
            0xf541d => {
                let (r, nf) = x86::logic(eax & 0xffff, 32); fl = nf;  // f541d
                eax = r;  // f541d
                eax = eax.wrapping_add(eax.wrapping_mul(2));  // f5422
                ecx = h.read_u32(edx.wrapping_add(eax.wrapping_mul(4)).wrapping_add(0x8));  // f5425
                pc = 0xf5429;
            }
            0xf5429 => {
                let (r, nf) = x86::sub(h.read_u32(ecx.wrapping_add(0x12c)), 0xffffffff, 32); fl = nf;  // f5429
                pc = if !fl.zf { 0xf5508 } else { 0xf5436 };
            }
            0xf5436 => {
                f.ld(h.read_u32(ebx.wrapping_add(0x24c)));  // f5436
                x.r[0] = x.r[4];  // f543c
                f.sin();  // f543f
                x.sub(0, h.f32_at(entry.wrapping_sub(0xac)));  // f5441
                x.r[1] = x.r[4];  // f5447
                x.sub(1, x.r[6]);  // f544a
                x.r[2] = x.r[4];  // f544e
                x.sub(2, h.f32_at(entry.wrapping_sub(0xa4)));  // f5451
                h.write_u32(entry.wrapping_sub(0xd4), f.store(true));  // f5457
                f.ld(h.read_u32(ebx.wrapping_add(0x24c)));  // f545b
                x.mul(0, h.f32_at(entry.wrapping_sub(0xd4)));  // f5461
                f.cos();  // f5467
                h.write_u32(entry.wrapping_sub(0xd8), f.store(true));  // f5469
                f.ld(h.read_u32(entry.wrapping_sub(0xd4)));  // f546d
                x.r[6] = h.f32_at(entry.wrapping_sub(0xd8));  // f5471
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0x94)));  // f5477
                x.mul(6, x.r[7]);  // f547b
                f.ld(h.read_u32(entry.wrapping_sub(0xd8)));  // f547f
                x.add(0, x.r[6]);  // f5483
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xac)));  // f5487
                x.r[6] = h.f32_at(entry.wrapping_sub(0xd8));  // f548b
                x.r[7] = x.r[0];  // f5491
                x.r[0] = h.f32_at(entry.wrapping_sub(0xd4));  // f5494
                f.faddp();  // f549a
                x.mul(5, x.r[6]);  // f549c
                x.mul(3, x.r[6]);  // f54a0
                x.mul(2, x.r[0]);  // f54a4
                h.write_u32(entry.wrapping_sub(0xac), f.store(true));  // f54a8
                x.mul(1, x.r[0]);  // f54ac
                f.ld(h.read_u32(entry.wrapping_sub(0xa8)));  // f54b0
                x.add(2, x.r[3]);  // f54b4
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xd8)));  // f54b8
                x.add(1, x.r[5]);  // f54bc
                f.ld(h.read_u32(entry.wrapping_sub(0x90)));  // f54c0
                x.r[3] = x.r[2];  // f54c4
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xd4)));  // f54c7
                x.r[2] = h.f32_at(entry.wrapping_sub(0x6c));  // f54cb
                x.r[5] = x.r[1];  // f54d1
                h.put_f32(entry.wrapping_sub(0x94), x.r[7]);  // f54d4
                f.faddp();  // f54da
                h.put_f32(entry.wrapping_sub(0x90), x.r[5]);  // f54dc
                h.write_u32(entry.wrapping_sub(0xa8), f.store(true));  // f54e2
                x.r[6] = h.f32_at(entry.wrapping_sub(0xa8));  // f54e6
                f.ld(h.read_u32(entry.wrapping_sub(0xd8)));  // f54ec
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xa4)));  // f54f0
                f.ld(h.read_u32(entry.wrapping_sub(0x8c)));  // f54f4
                h.put_f32(entry.wrapping_sub(0x8c), x.r[3]);  // f54f8
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xd4)));  // f54fe
                f.faddp();  // f5502
                h.write_u32(entry.wrapping_sub(0xa4), f.store(true));  // f5504
                pc = 0xf5508;
            }
            0xf5508 => {
                eax = (eax & 0xffff_ff00) | ((u32::from(h.read_u8(entry.wrapping_sub(0xcd)))) & 0xff);  // f5508
                let (r, nf) = x86::logic((eax & 0xff) & (eax & 0xff), 8); fl = nf;  // f550c
                pc = if fl.zf { 0xf551d } else { 0xf5510 };
            }
            0xf5510 => {
                let (r, nf) = x86::sub(u32::from(h.read_u8(ebp.wrapping_add(0x350))), 0x3, 8); fl = nf;  // f5510
                pc = if fl.zf { 0xf5777 } else { 0xf551d };
            }
            0xf551d => {
                x.r[1] = h.f32_at(ebx.wrapping_add(0x204));  // f551d
                x.r[2] = h.f32_at(0x45dc70);  // f5525
                fl = Fl::from_compare(x.cmp(x.r[2], h.f32_at(ebx.wrapping_add(0x1f4))));  // f552d
                x.mul(1, h.f32_at(0x45dc54));  // f5534
                h.put_f32(entry.wrapping_sub(0x28), x.r[1]);  // f553c
                pc = if fl.jbe() { 0xf554f } else { 0xf5547 };
            }
            0xf5547 => {
                h.put_f32(entry.wrapping_sub(0xd8), x.r[4]);  // f5547
                pc = 0xf5577;
            }
            0xf554f => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x354));  // f554f
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f5557
                pc = if fl.cf { 0xf555e } else { 0xf555c };
            }
            0xf555c => {
                pc = 0xf5569;
            }
            0xf555e => {
                x.r[0] = x.r[4];  // f555e
                x.sub(0, h.f32_at(ebp.wrapping_add(0x354)));  // f5561
                pc = 0xf5569;
            }
            0xf5569 => {
                x.div(0, h.f32_at(ebx.wrapping_add(0x1f4)));  // f5569
                h.put_f32(entry.wrapping_sub(0xd8), x.r[0]);  // f5571
                pc = 0xf5577;
            }
            0xf5577 => {
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[1]));  // f5577
                pc = if fl.jbe() { 0xf5584 } else { 0xf557c };
            }
            0xf557c => {
                h.put_f32(entry.wrapping_sub(0xc0), x.r[4]);  // f557c
                pc = 0xf5596;
            }
            0xf5584 => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x35c));  // f5584
                x.div(0, x.r[1]);  // f558c
                h.put_f32(entry.wrapping_sub(0xc0), x.r[0]);  // f5590
                pc = 0xf5596;
            }
            0xf5596 => {
                fl = Fl::from_compare(x.cmp(x.r[2], h.f32_at(ebx.wrapping_add(0x22c))));  // f5596
                f.ld(h.read_u32(entry.wrapping_sub(0xc0)));  // f559d
                f.abs();  // f55a1
                h.write_u32(entry.wrapping_sub(0xd4), f.store(true));  // f55a3
                pc = if fl.jbe() { 0xf55b1 } else { 0xf55a9 };
            }
            0xf55a9 => {
                h.put_f32(entry.wrapping_sub(0xbc), x.r[4]);  // f55a9
                pc = 0xf55c7;
            }
            0xf55b1 => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x358));  // f55b1
                x.div(0, h.f32_at(ebx.wrapping_add(0x22c)));  // f55b9
                h.put_f32(entry.wrapping_sub(0xbc), x.r[0]);  // f55c1
                pc = 0xf55c7;
            }
            0xf55c7 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0xd4));  // f55c7
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[4]));  // f55cd
                pc = if fl.cf { 0xf55d7 } else { 0xf55d2 };
            }
            0xf55d2 => {
                x.r[0] = x.r[1];  // f55d2
                pc = 0xf55de;
            }
            0xf55d7 => {
                x.r[0] = x.r[4];  // f55d7
                x.sub(0, x.r[1]);  // f55da
                pc = 0xf55de;
            }
            0xf55de => {
                x.mul(0, h.f32_at(0x45dc0c));  // f55de
                h.put_f32(entry.wrapping_sub(0xc0), x.r[0]);  // f55e6
                x.r[0] = h.f32_at(entry.wrapping_sub(0xc8));  // f55ec
                x.mul(0, h.f32_at(entry.wrapping_sub(0xac)));  // f55f2
                x.r[1] = x.r[6];  // f55f8
                x.mul(1, h.f32_at(entry.wrapping_sub(0xcc)));  // f55fb
                x.sub(0, x.r[1]);  // f5601
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f5605
                pc = if fl.cf { 0xf560f } else { 0xf560a };
            }
            0xf560a => {
                x.r[1] = x.r[0];  // f560a
                pc = 0xf5616;
            }
            0xf560f => {
                x.r[1] = x.r[4];  // f560f
                x.sub(1, x.r[0]);  // f5612
                pc = 0xf5616;
            }
            0xf5616 => {
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[1]));  // f5616
                x.r[1] = x.r[4];  // f5619
                pc = if fl.ja() { 0xf564b } else { 0xf561e };
            }
            0xf561e => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f561e
                x.r[2] = h.f32_at(entry.wrapping_sub(0xc0));  // f5621
                pc = if fl.jbe() { 0xf563b } else { 0xf5629 };
            }
            0xf5629 => {
                x.add(0, x.r[2]);  // f5629
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f562d
                pc = if fl.ja() { 0xf5635 } else { 0xf5632 };
            }
            0xf5632 => {
                x.r[1] = x.r[0];  // f5632
                pc = 0xf5635;
            }
            0xf5635 => {
                x.sub(1, x.r[2]);  // f5635
                pc = 0xf564b;
            }
            0xf563b => {
                x.sub(0, x.r[2]);  // f563b
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f563f
                pc = if fl.ja() { 0xf5647 } else { 0xf5644 };
            }
            0xf5644 => {
                x.r[1] = x.r[0];  // f5644
                pc = 0xf5647;
            }
            0xf5647 => {
                x.add(1, x.r[2]);  // f5647
                pc = 0xf564b;
            }
            0xf564b => {
                x.r[2] = h.f32_at(entry.wrapping_sub(0xd8));  // f564b
                x.r[0] = h.f32_at(entry.wrapping_sub(0xd4));  // f5651
                fl = Fl::from_compare(x.cmp(x.r[2], x.r[0]));  // f5657
                pc = if fl.jbe() { 0xf565f } else { 0xf565c };
            }
            0xf565c => {
                x.r[0] = x.r[2];  // f565c
                pc = 0xf565f;
            }
            0xf565f => {
                x.div(0, h.f32_at(entry.wrapping_sub(0x2c)));  // f565f
                x.r[2] = h.f32_at(entry.wrapping_sub(0x28));  // f5668
                x.mul(0, x.r[1]);  // f5671
                x.r[1] = h.f32_at(entry.wrapping_sub(0xbc));  // f5675
                x.mul(1, x.r[2]);  // f567b
                x.mul(1, h.f32_at(0x45e5dc));  // f567f
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[1]));  // f5687
                x.mul(0, x.r[2]);  // f568a
                pc = if fl.jbe() { 0xf56a2 } else { 0xf5690 };
            }
            0xf5690 => {
                fl = Fl::from_compare(x.cmp(x.r[4], x.r[0]));  // f5690
                pc = if fl.jbe() { 0xf56b4 } else { 0xf5695 };
            }
            0xf5695 => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[1]));  // f5695
                pc = if fl.ja() { 0xf56b8 } else { 0xf569a };
            }
            0xf569a => {
                h.put_f32(entry.wrapping_sub(0xd4), x.r[0]);  // f569a
                pc = 0xf56be;
            }
            0xf56a2 => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[4]));  // f56a2
                pc = if fl.cf { 0xf56b4 } else { 0xf56a7 };
            }
            0xf56a7 => {
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[1]));  // f56a7
                pc = if fl.jbe() { 0xf56b8 } else { 0xf56ac };
            }
            0xf56ac => {
                h.put_f32(entry.wrapping_sub(0xd4), x.r[0]);  // f56ac
                pc = 0xf56be;
            }
            0xf56b4 => {
                x.add(1, x.r[0]);  // f56b4
                pc = 0xf56b8;
            }
            0xf56b8 => {
                h.put_f32(entry.wrapping_sub(0xd4), x.r[1]);  // f56b8
                pc = 0xf56be;
            }
            0xf56be => {
                f.ld(h.read_u32(entry.wrapping_sub(0xd4)));  // f56be
                x.r[2] = h.f32_at(entry.wrapping_sub(0xa4));  // f56c2
                f.cos();  // f56c8
                x.r[0] = x.r[3];  // f56ca
                x.mul(0, x.r[6]);  // f56cd
                x.r[1] = x.r[5];  // f56d1
                x.mul(1, x.r[2]);  // f56d4
                x.sub(0, x.r[1]);  // f56d8
                x.r[1] = x.r[7];  // f56dc
                x.mul(1, x.r[2]);  // f56df
                x.r[2] = x.r[3];  // f56e3
                x.mul(2, h.f32_at(entry.wrapping_sub(0xac)));  // f56e6
                x.sub(1, x.r[2]);  // f56ec
                x.r[7] = x.r[6];  // f56f0
                x.r[6] = h.f32_at(entry.wrapping_sub(0x94));  // f56f3
                x.mul(7, x.r[6]);  // f56f9
                x.r[2] = x.r[5];  // f56fd
                x.mul(2, h.f32_at(entry.wrapping_sub(0xac)));  // f5700
                x.sub(2, x.r[7]);  // f5706
                h.write_u32(entry.wrapping_sub(0xc0), f.store(true));  // f570a
                f.ld(h.read_u32(entry.wrapping_sub(0xd4)));  // f570e
                x.r[7] = h.f32_at(entry.wrapping_sub(0xc0));  // f5712
                f.sin();  // f5718
                x.mul(7, x.r[6]);  // f571a
                x.r[6] = h.f32_at(entry.wrapping_sub(0xc0));  // f571e
                x.mul(5, x.r[6]);  // f5724
                x.mul(3, x.r[6]);  // f5728
                x.r[6] = h.f32_at(entry.wrapping_sub(0xa8));  // f572c
                h.write_u32(entry.wrapping_sub(0xbc), f.store(true));  // f5732
                x.mul(0, h.f32_at(entry.wrapping_sub(0xbc)));  // f5736
                x.add(0, x.r[7]);  // f573c
                x.r[7] = x.r[0];  // f5740
                x.r[0] = h.f32_at(entry.wrapping_sub(0xbc));  // f5743
                x.mul(2, x.r[0]);  // f5749
                x.mul(1, x.r[0]);  // f574d
                x.add(2, x.r[3]);  // f5751
                x.add(1, x.r[5]);  // f5755
                x.r[3] = x.r[2];  // f5759
                x.r[2] = h.f32_at(entry.wrapping_sub(0x6c));  // f575c
                x.r[5] = x.r[1];  // f5762
                h.put_f32(entry.wrapping_sub(0x94), x.r[7]);  // f5765
                h.put_f32(entry.wrapping_sub(0x90), x.r[5]);  // f576b
                h.put_f32(entry.wrapping_sub(0x8c), x.r[3]);  // f5771
                pc = 0xf5777;
            }
            0xf5777 => {
                x.r[1] = x.r[3];  // f5777
                x.mul(3, h.f32_at(entry.wrapping_sub(0xac)));  // f577a
                x.mul(1, x.r[6]);  // f5780
                x.r[0] = x.r[5];  // f5784
                x.mul(0, h.f32_at(entry.wrapping_sub(0xa4)));  // f5787
                x.mul(5, h.f32_at(entry.wrapping_sub(0xac)));  // f578d
                x.sub(0, x.r[1]);  // f5793
                x.r[1] = h.f32_at(entry.wrapping_sub(0x60));  // f5797
                h.put_f32(entry.wrapping_sub(0xa0), x.r[0]);  // f57a0
                x.r[0] = x.r[7];  // f57a6
                x.mul(0, h.f32_at(entry.wrapping_sub(0xa4)));  // f57a9
                x.sub(3, x.r[0]);  // f57af
                x.r[0] = h.f32_at(entry.wrapping_sub(0x74));  // f57b3
                h.put_f32(entry.wrapping_sub(0x6c), x.r[0]);  // f57b9
                x.r[0] = h.f32_at(entry.wrapping_sub(0x70));  // f57bf
                h.put_f32(entry.wrapping_sub(0x70), x.r[1]);  // f57c5
                x.r[1] = h.f32_at(entry.wrapping_sub(0x5c));  // f57cb
                h.put_f32(entry.wrapping_sub(0x60), x.r[0]);  // f57d4
                x.r[0] = h.f32_at(entry.wrapping_sub(0x64));  // f57dd
                x.mul(6, x.r[7]);  // f57e6
                x.sub(6, x.r[5]);  // f57ea
                eax = entry.wrapping_sub(0x24);  // f57ee
                ecx = entry.wrapping_sub(0x78);  // f57f5
                edx = entry.wrapping_sub(0xac);  // f57f9
                h.put_f32(entry.wrapping_sub(0x9c), x.r[3]);  // f57fd
                h.put_f32(entry.wrapping_sub(0x98), x.r[6]);  // f5803
                h.put_f32(entry.wrapping_sub(0x74), x.r[2]);  // f5809
                h.put_f32(entry.wrapping_sub(0x64), x.r[1]);  // f580f
                h.put_f32(entry.wrapping_sub(0x5c), x.r[0]);  // f5818
                {
                let call = x.pass(GuestCall::new(0x142eb0).eax(eax).ecx(ecx).edx(edx), &[3, 4, 5, 6, 7]);  // f5821
                let r = h.call("matrix product 142eb0", call).await;  // f5821
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f5821
                eax = r.eax;  // f5821
                }
                ebx = entry.wrapping_sub(0x54);  // f5826
                ecx = eax;  // f582d
                {
                let call = x.pass(GuestCall::new(0x141f60).ebx(ebx).ecx(ecx), &[3, 4, 5, 6, 7]);  // f582f
                let r = h.call("matrix trace 141f60", call).await;  // f582f
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f582f
                }
                eax = h.read_u32(entry.wrapping_sub(0x4c));  // f5834
                edx = h.read_u32(entry.wrapping_sub(0x50));  // f583b
                ecx = h.read_u32(entry.wrapping_sub(0x54));  // f5842
                h.write_u32(entry.wrapping_sub(0xc4), eax);  // f5849
                f.ld(h.read_u32(entry.wrapping_sub(0xc4)));  // f584d
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xc4)));  // f5851
                h.write_u32(entry.wrapping_sub(0xc8), edx);  // f5855
                f.ld(h.read_u32(entry.wrapping_sub(0xc8)));  // f5859
                h.write_u32(entry.wrapping_sub(0xcc), ecx);  // f585d
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xc8)));  // f5861
                x.r[3] = h.f32_at(entry.wrapping_sub(0xc4));  // f5865
                x.r[2] = h.f32_at(entry.wrapping_sub(0xc8));  // f586b
                x.r[7] = h.f32_at(0x45dbc0);  // f5871
                f.faddp();  // f5879
                f.ld(h.read_u32(entry.wrapping_sub(0xcc)));  // f587b
                f.op_mem(arith_op::MUL, h.read_u32(entry.wrapping_sub(0xcc)));  // f587f
                f.faddp();  // f5883
                f.sqrt();  // f5885
                h.write_u32(entry.wrapping_sub(0xd8), f.store(false));  // f5887
                f.abs();  // f588b
                f.ld(h.read_u32(0x45dbdc));  // f588d
                fl = Fl::from_eflags(f.comip(1));  // f5893
                f.store_st(0, true);  // f5895
                pc = if fl.ja() { 0xf58b5 } else { 0xf5899 };
            }
            0xf5899 => {
                x.r[0] = x.r[7];  // f5899
                x.div(0, h.f32_at(entry.wrapping_sub(0xd8)));  // f589c
                x.r[1] = x.r[0];  // f58a2
                x.mul(1, h.f32_at(entry.wrapping_sub(0xcc)));  // f58a5
                x.mul(2, x.r[0]);  // f58ab
                x.mul(3, x.r[0]);  // f58af
                pc = 0xf58c1;
            }
            0xf58b5 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0xcc));  // f58b5
                h.put_f32(entry.wrapping_sub(0xd8), x.r[4]);  // f58bb
                pc = 0xf58c1;
            }
            0xf58c1 => {
                f.ld(h.read_u32(entry.wrapping_sub(0xd8)));  // f58c1
                f.ld(h.read_u32(entry.wrapping_sub(0x48)));  // f58c5
                f.patan();  // f58cc
                f.op_st(arith_op::ADD, 0, 0);  // f58ce
                h.write_u32(entry.wrapping_sub(0xd8), f.store(true));  // f58d0
                f.ld(h.read_u32(0x5476c4));  // f58d4
                f.ld(h.read_u32(entry.wrapping_sub(0xd8)));  // f58da
                fl = Fl::from_eflags(f.comip(1));  // f58de
                f.store_st(0, true);  // f58e0
                pc = if fl.jbe() { 0xf5912 } else { 0xf58e4 };
            }
            0xf58e4 => {
                x.r[0] = x.r[4];  // f58e4
                x.sub(0, x.r[1]);  // f58e7
                x.r[1] = x.r[0];  // f58eb
                x.r[0] = x.r[4];  // f58ee
                x.sub(0, x.r[2]);  // f58f1
                x.r[2] = x.r[0];  // f58f5
                x.r[0] = x.r[4];  // f58f8
                x.sub(0, x.r[3]);  // f58fb
                x.r[3] = x.r[0];  // f58ff
                x.r[0] = h.f32_at(0x5476c8);  // f5902
                x.sub(0, h.f32_at(entry.wrapping_sub(0xd8)));  // f590a
                pc = 0xf5918;
            }
            0xf5912 => {
                x.r[0] = h.f32_at(entry.wrapping_sub(0xd8));  // f5912
                pc = 0xf5918;
            }
            0xf5918 => {
                x.mul(0, h.f32_at(entry.wrapping_sub(0x34)));  // f5918
                x.mul(0, h.f32_at(0x45df80));  // f5921
                ecx = h.read_u32(0x510c54);  // f5929
                ebx = args[1];  // f592f
                x.mul(3, x.r[0]);  // f5936
                x.sub(3, h.f32_at(ebp.wrapping_add(0x9c)));  // f593a
                x.mul(2, x.r[0]);  // f5942
                x.sub(2, h.f32_at(ebp.wrapping_add(0x98)));  // f5946
                x.mul(1, x.r[0]);  // f594e
                x.sub(1, h.f32_at(ebp.wrapping_add(0x94)));  // f5952
                x.r[0] = x.r[7];  // f595a
                x.div(0, h.f32_at(ecx.wrapping_add(0x4)));  // f595d
                x.r[5] = x.r[3];  // f5962
                esi = ebx.wrapping_add(0xc);  // f5965
                ecx = 0x9;  // f5968
                edi = entry.wrapping_sub(0x78);  // f596d
                (edi, esi) = x86::rep_movsd(h, edi, esi, ecx); ecx = 0;  // f5971
                x.r[3] = x.r[0];  // f5973
                x.mul(2, x.r[0]);  // f5976
                ecx = ebx.wrapping_add(0x3c);  // f597a
                eax = entry.wrapping_sub(0xac);  // f597d
                edx = entry.wrapping_sub(0x78);  // f5981
                x.mul(3, x.r[1]);  // f5985
                x.r[6] = x.r[2];  // f5989
                x.mul(5, x.r[0]);  // f598c
                {
                let call = x.pass(GuestCall::new(0x142eb0).eax(eax).ecx(ecx).edx(edx), &[3, 4, 5, 6, 7]);  // f5990
                let r = h.call("matrix product 142eb0", call).await;  // f5990
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f5990
                eax = r.eax;  // f5990
                }
                x.r[0] = h.f32_at(entry.wrapping_sub(0x74));  // f5995
                x.r[1] = h.f32_at(entry.wrapping_sub(0x6c));  // f599b
                h.put_f32(entry.wrapping_sub(0x74), x.r[1]);  // f59a1
                x.r[1] = h.f32_at(entry.wrapping_sub(0x60));  // f59a7
                h.put_f32(entry.wrapping_sub(0x6c), x.r[0]);  // f59b0
                x.r[0] = h.f32_at(entry.wrapping_sub(0x70));  // f59b6
                h.put_f32(entry.wrapping_sub(0x70), x.r[1]);  // f59bc
                x.r[1] = h.f32_at(entry.wrapping_sub(0x5c));  // f59c2
                h.put_f32(entry.wrapping_sub(0x60), x.r[0]);  // f59cb
                x.r[0] = h.f32_at(entry.wrapping_sub(0x64));  // f59d4
                ecx = entry.wrapping_sub(0x78);  // f59dd
                edx = eax;  // f59e1
                h.put_f32(entry.wrapping_sub(0x64), x.r[1]);  // f59e3
                h.put_f32(entry.wrapping_sub(0x5c), x.r[0]);  // f59ec
                {
                let call = x.pass(GuestCall::new(0x142eb0).eax(eax).ecx(ecx).edx(edx), &[3, 4, 5, 6, 7]);  // f59f5
                let r = h.call("matrix product 142eb0", call).await;  // f59f5
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f59f5
                eax = r.eax;  // f59f5
                }
                f.ld(h.read_u32(ebp.wrapping_add(0x9c)));  // f59fa
                x.r[0] = h.f32_at(entry.wrapping_sub(0x94));  // f5a00
                f.ld(h.read_u32(ebp.wrapping_add(0x98)));  // f5a06
                x.r[1] = h.f32_at(entry.wrapping_sub(0xa0));  // f5a0c
                f.ld(h.read_u32(ebp.wrapping_add(0x94)));  // f5a12
                x.r[2] = h.f32_at(entry.wrapping_sub(0x9c));  // f5a18
                f.ld_st(0);  // f5a1e
                edx = h.read_u32(entry.wrapping_sub(0x38));  // f5a20
                f.op_st(arith_op::MUL, 0, 1);  // f5a27
                x.mul(1, x.r[6]);  // f5a29
                f.ld_st(2);  // f5a2d
                x.mul(0, x.r[5]);  // f5a2f
                f.op_st(arith_op::MUL, 0, 3);  // f5a33
                x.add(0, x.r[1]);  // f5a35
                x.r[1] = h.f32_at(entry.wrapping_sub(0xac));  // f5a39
                x.mul(1, x.r[3]);  // f5a3f
                x.add(0, x.r[1]);  // f5a43
                x.r[1] = h.f32_at(entry.wrapping_sub(0x90));  // f5a47
                x.mul(2, x.r[6]);  // f5a4d
                x.mul(1, x.r[5]);  // f5a51
                x.add(1, x.r[2]);  // f5a55
                x.r[2] = h.f32_at(entry.wrapping_sub(0xa8));  // f5a59
                x.mul(2, x.r[3]);  // f5a5f
                x.add(1, x.r[2]);  // f5a63
                x.r[2] = h.f32_at(entry.wrapping_sub(0x8c));  // f5a67
                x.mul(2, x.r[5]);  // f5a6d
                x.r[5] = h.f32_at(entry.wrapping_sub(0x98));  // f5a71
                x.mul(5, x.r[6]);  // f5a77
                x.add(2, x.r[5]);  // f5a7b
                x.r[5] = h.f32_at(entry.wrapping_sub(0xa4));  // f5a7f
                x.mul(5, x.r[3]);  // f5a85
                x.r[3] = h.f32_at(edx.wrapping_add(0x270));  // f5a89
                x.mul(3, h.f32_at(ebp.wrapping_add(0x25c)));  // f5a91
                x.add(2, x.r[5]);  // f5a99
                x.mul(0, x.r[3]);  // f5a9d
                x.mul(1, x.r[3]);  // f5aa1
                x.mul(2, x.r[3]);  // f5aa5
                h.put_f32(entry.wrapping_sub(0x54), x.r[0]);  // f5aa9
                h.put_f32(entry.wrapping_sub(0x50), x.r[1]);  // f5ab2
                h.put_f32(entry.wrapping_sub(0x4c), x.r[2]);  // f5abb
                f.faddp();  // f5ac4
                f.ld_st(3);  // f5ac6
                f.op_st(arith_op::MUL, 0, 4);  // f5ac8
                f.faddp();  // f5aca
                f.sqrt();  // f5acc
                f.store_st(3, true);  // f5ace
                f.store_st(0, true);  // f5ad0
                f.store_st(0, true);  // f5ad2
                f.op_mem(arith_op::DIV, h.read_u32(entry.wrapping_sub(0x30)));  // f5ad4
                h.write_u32(entry.wrapping_sub(0xd8), f.store(true));  // f5adb
                f.ld(h.read_u32(ebp.wrapping_add(0x374)));  // f5adf
                f.ld(h.read_u32(entry.wrapping_sub(0xd8)));  // f5ae5
                fl = Fl::from_eflags(f.comip(1));  // f5ae9
                f.store_st(0, true);  // f5aeb
                pc = if fl.jbe() { 0xf5b38 } else { 0xf5aef };
            }
            0xf5aef => {
                x.sub(7, h.f32_at(ebp.wrapping_add(0x374)));  // f5aef
                x.r[1] = h.f32_at(0x45dc7c);  // f5af7
                x.r[0] = x.r[7];  // f5aff
                x.mul(0, x.r[0]);  // f5b02
                x.mul(0, h.f32_at(0x45dc5c));  // f5b06
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f5b0e
                pc = if fl.ja() { 0xf5b20 } else { 0xf5b13 };
            }
            0xf5b13 => {
                x.r[1] = h.f32_at(0x45dc1c);  // f5b13
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[1]));  // f5b1b
                pc = if fl.jbe() { 0xf5b23 } else { 0xf5b20 };
            }
            0xf5b20 => {
                x.r[0] = x.r[1];  // f5b20
                pc = 0xf5b23;
            }
            0xf5b23 => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0xd8));  // f5b23
                x.sub(1, h.f32_at(ebp.wrapping_add(0x374)));  // f5b29
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f5b31
                pc = if fl.ja() { 0xf5b79 } else { 0xf5b36 };
            }
            0xf5b36 => {
                pc = 0xf5b76;
            }
            0xf5b38 => {
                x.r[0] = h.f32_at(ebp.wrapping_add(0x374));  // f5b38
                x.r[1] = h.f32_at(0x45e21c);  // f5b40
                x.mul(0, x.r[0]);  // f5b48
                x.mul(0, h.f32_at(0x45dc1c));  // f5b4c
                fl = Fl::from_compare(x.cmp(x.r[0], x.r[1]));  // f5b54
                pc = if fl.ja() { 0xf5b5c } else { 0xf5b59 };
            }
            0xf5b59 => {
                x.r[0] = x.r[1];  // f5b59
                pc = 0xf5b5c;
            }
            0xf5b5c => {
                x.r[1] = h.f32_at(entry.wrapping_sub(0xd8));  // f5b5c
                x.sub(1, h.f32_at(ebp.wrapping_add(0x374)));  // f5b62
                x.sub(4, x.r[0]);  // f5b6a
                x.r[0] = x.r[4];  // f5b6e
                fl = Fl::from_compare(x.cmp(x.r[1], x.r[0]));  // f5b71
                pc = if fl.jbe() { 0xf5b79 } else { 0xf5b76 };
            }
            0xf5b76 => {
                x.r[0] = x.r[1];  // f5b76
                pc = 0xf5b79;
            }
            0xf5b79 => {
                x.r[1] = h.f32_at(ebp.wrapping_add(0x374));  // f5b79
                x.add(1, x.r[0]);  // f5b81
                h.put_f32(ebp.wrapping_add(0x374), x.r[1]);  // f5b85
                ecx = h.read_u32(ebx.wrapping_add(0x4));  // f5b8d
                edx = h.read_u32(ecx.wrapping_add(0x3c));  // f5b90
                let (r, nf) = x86::logic(eax ^ eax, 32); fl = nf;  // f5b93
                eax = r;  // f5b93
                let (r, nf) = x86::logic(edx & edx, 32); fl = nf;  // f5b95
                pc = if fl.jle() { 0xf5bb9 } else { 0xf5b99 };
            }
            0xf5b99 => {
                ecx = ebx.wrapping_add(0x12c);  // f5b99
                pc = 0xf5ba0;
            }
            0xf5ba0 => {
                edx = h.read_u32(ebp.wrapping_add(0x25c));  // f5ba0
                h.write_u32(ecx, edx);  // f5ba6
                edx = h.read_u32(ebx.wrapping_add(0x4));  // f5ba8
                esi = h.read_u32(edx.wrapping_add(0x3c));  // f5bab
                let (r, nf) = x86::inc(eax, 32, fl); fl = nf;  // f5bae
                eax = r;  // f5bae
                let (r, nf) = x86::add(ecx, 0xa8, 32); fl = nf;  // f5baf
                ecx = r;  // f5baf
                let (r, nf) = x86::sub(eax, esi, 32); fl = nf;  // f5bb5
                pc = if fl.jl() { 0xf5ba0 } else { 0xf5bb9 };
            }
            0xf5bb9 => {
                edx = args[0];  // f5bb9
                eax = entry.wrapping_sub(0x54);  // f5bc0
                h.write_u32(entry.wrapping_sub(0xec), eax);  // f5bc7
                ecx = entry.wrapping_sub(0x44);  // f5bc8
                h.write_u32(entry.wrapping_sub(0xf0), ecx);  // f5bcf
                h.write_u32(entry.wrapping_sub(0xf4), 0x0);  // f5bd0
                h.write_u32(entry.wrapping_sub(0xf8), ebx);  // f5bd2
                h.write_u32(entry.wrapping_sub(0xfc), edx);  // f5bd3
                {
                let call = x.pass(GuestCall::new(0x2056e0).args([h.read_u32(entry.wrapping_sub(0xfc)), h.read_u32(entry.wrapping_sub(0xf8)), h.read_u32(entry.wrapping_sub(0xf4)), h.read_u32(entry.wrapping_sub(0xf0)), h.read_u32(entry.wrapping_sub(0xec))]), &[3, 4, 5, 6, 7]);  // f5bd4
                let r = h.call("contact solve 2056e0", call).await;  // f5bd4
                x.adopt(&r, &[3, 4, 5, 6, 7]);  // f5bd4
                }
                edi = h.read_u32(entry.wrapping_sub(0xe8));  // f5bd9
                esi = h.read_u32(entry.wrapping_sub(0xe4));  // f5bda
                ebp = h.read_u32(entry.wrapping_sub(0xe0));  // f5bdb
                ebx = h.read_u32(entry.wrapping_sub(0xdc));  // f5bdc
                return;
            }
            other => unreachable!("pc {other:#x}"),
        }
    }
}
