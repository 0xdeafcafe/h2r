//! The vehicle physics type `f2360` (the jump table's `f00a0`, the hover
//! step), as a typed kernel (docs/engine/object-update-bodies-units.md,
//! "Slice 10 body"), transcribed from `h2 disasm`. Every guest
//! callee stays one [`Callout`] with the registers and stack arguments
//! retail sets; the frame is retail's, so a callee handed a pointer into it
//! (the velocity, the matrix blocks, the contact solver's vectors) sees what
//! retail wrote there. The slide `2053c0` is [`slide`], over the body's lean
//! cell.
//!
//! `f2360 (stack: object, buffer)`; `ret 8`, no answer. It reads the body
//! (`+134`, `+148`, `+25c`, `+354`, `+358`, `+370`), the definition (`+1d0`,
//! `+1f4..+22c`, `+238`, `+270`, `+27c`, `+280`) and the contact buffer
//! `205be0` filled (`+6c` the step scale), moves the three lean cells toward
//! their targets, builds the orientation blocks (`141590`, `142a60`,
//! `141f60`, `11d790`) and hands the solver `2056e0` the forces.
//!
//! The registers `xmm0..xmm7` carry values between the branches, so they are
//! [`Xmm`]'s. The frame is `0xfc` bytes of locals and four saved registers;
//! `a` below is `ESP` after the saved registers, and a retail `[esp + x]`
//! there is `a + x` (`a + x - p` with `p` bytes pushed since).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::projectile_hit::fpu::Fpu;
use crate::vehicle_leaves::slide;
use crate::sse::Sse;
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: `0xfc` of locals and four
/// saved registers.
pub const FRAME_BYTES: u32 = 0x10c;

/// The guest functions and globals.
pub mod addr {
    pub const UNIT_SCALE: u32 = 0x000d_1210;
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    pub const INVERT: u32 = 0x0014_1590;
    pub const MULTIPLY: u32 = 0x0014_2a60;
    pub const TRACE: u32 = 0x0014_1f60;
    pub const ORIENT: u32 = 0x0011_d790;
    pub const SOLVE: u32 = 0x0020_56e0;
    /// The clock record's pointer.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The first-use flag and the float it caches (the clock's rate times
    /// `[45dc68]`).
    pub const CACHE_FLAG: u32 = 0x0055_eff8;
    pub const CACHE_VALUE: u32 = 0x0055_eff4;
}
use addr::*;

fn rates<H: GuestMem + ?Sized>(h: &H, at: u32) -> [f32; 4] {
    [0, 4, 8, 12].map(|o| h.f32_at(at.wrapping_add(o)))
}

/// `value` limited to `low..=high` the way retail's compare chain does it:
/// below `low` gives `low`, otherwise above `high` gives `high`.
fn clamp_to(s: &mut Sse, value: f32, low: f32, high: f32) -> f32 {
    if s.above(low, value) {
        low
    } else if s.above(value, high) {
        high
    } else {
        value
    }
}

/// `f2360`; `entry` is the callee's `ESP` at its first instruction.
#[allow(unused_assignments, unused_variables, clippy::too_many_lines)]
pub async fn f2360<H: Callout>(h: &mut H, entry: u32, object: u32, buffer0: u32) {
    let a = entry.wrapping_sub(FRAME_BYTES);
    h.enter(a);
    let l = move |o: u32| a.wrapping_add(o);
    let mut buffer = buffer0;
    let mut f = Fpu::new();
    let (mut eax, mut ecx, mut edx, mut esi);

    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let mut def = h.definition(h.read_u32(body));
    let mut s = Sse::new();

    // Block 1: the step, the hover scale and the lift limit.
    let step = h.f32_at(h.read_u32(CLOCK).wrapping_add(4));
    h.put_f32(l(0x10), step);
    let hover = h.f32_at(def.wrapping_add(0x280));
    h.put_f32(l(0x34), hover);
    let flags = h.read_u8(body.wrapping_add(0x348));
    let (scale, unit) = if (flags >> 4) & 1 != 0 {
        let r = h.call("hover unit scale d1210", GuestCall::new(UNIT_SCALE).eax(object)).await;
        let unit = h.f32_at(0x0045_dbc0);
        let unit_scale = f32::from_bits(r.xmm0 as u32);
        let span = s.sub(h.f32_at(def.wrapping_add(0x1d0)), unit);
        let scaled = s.mul(unit_scale, span);
        (s.add(scaled, unit), unit)
    } else {
        let unit = h.f32_at(0x0045_dbc0);
        (unit, unit)
    };
    let lift = s.mul(h.f32_at(def.wrapping_add(0x1f4)), scale);
    h.put_f32(l(0x38), lift);
    esi = body.wrapping_add(0x150);
    // The root velocity's callee may leave `xmm5..xmm7` changed; its out
    // argument is `a + 14`.
    let mut x = Xmm::new();
    x.r[5] = lift;
    x.r[6] = scale;
    x.r[7] = unit;
    let call = x.pass(GuestCall::new(ROOT_VELOCITY).eax(object).ecx(l(0x40)).args([l(0x14)]), &[5, 6, 7]);
    let r = h.call("hover root velocity ba1d0", call).await;
    x.adopt(&r, &[5, 6, 7]);
    let (lift, scale, unit) = (x.r[5], x.r[6], x.r[7]);

    // Block 2: the lean cell at `+370` slides toward the lift limit.
    let w134 = h.read_u32(body.wrapping_add(0x134));
    if (w134 >> 23) & 1 != 0 {
        h.put_f32(body.wrapping_add(0x1b8), h.f32_at(0x0045_dbcc));
    } else if h.read_u8(body.wrapping_add(0x148)) & 2 != 0 {
        h.put_f32(body.wrapping_add(0x1b8), unit);
    }
    let lift_input = h.f32_at(body.wrapping_add(0x1b8));
    let zero = 0.0f32;
    let lift_rate =
        if s.at_most(zero, lift_input) { h.f32_at(def.wrapping_add(0x1f4)) } else { h.f32_at(def.wrapping_add(0x1f8)) };
    let lean_target = s.mul(lift_rate, lift_input);
    ecx = body.wrapping_add(0x370);
    edx = def.wrapping_add(0x22c);
    let lean_at = ecx;
    let lean_now = h.f32_at(lean_at);
    let slide_step = h.f32_at(l(0x10));
    // `2053c0` over the lean at `lean_at` and the rates at `edx`: a pure
    // leaf that leaves `ecx`, `edx` and `xmm3..xmm7` alone.
    let one = h.f32_at(0x0045_dbc0);
    if s.above(lean_now, lean_target) {
        let lean = slide(lean_now, rates(h, edx), one, -1.0, slide_step);
        h.put_f32(lean_at, lean);
        if s.at_least(lean_target, lean) {
            h.put_f32(lean_at, lean_target);
        }
    } else if s.above(lean_target, lean_now) {
        let lean = slide(lean_now, rates(h, edx), one, 1.0, slide_step);
        h.put_f32(lean_at, lean);
        if s.at_least(lean, lean_target) {
            h.put_f32(lean_at, lean_target);
        }
    }
    x.r[4] = zero;
    // Block 3: the lean cells `+354`, `+358` and `+370`, each clamped to
    // plus or minus the lift limit.
    let neg_lift = s.sub(zero, lift);
    let lean_354 = s.mul(h.f32_at(body.wrapping_add(0x354)), scale);
    h.put_f32(l(0x30), lean_354);
    let clamped_354 = clamp_to(&mut s, lean_354, neg_lift, lift);
    let lean_358 = h.f32_at(body.wrapping_add(0x358));
    let inv_lift = s.div(unit, lift);
    h.put_f32(l(0x4c), inv_lift);
    let a_scaled = s.mul(clamped_354, inv_lift);
    let clamped_358 = clamp_to(&mut s, lean_358, neg_lift, lift);
    let clamped_370 = clamp_to(&mut s, h.f32_at(ecx), neg_lift, lift);
    let b_scaled = s.mul(clamped_358, inv_lift);
    x.r[0] = clamped_370;
    x.r[1] = a_scaled;
    x.r[2] = b_scaled;
    x.r[3] = inv_lift;
    // Block 4: the three lean force terms and the unit axis `n`, from the
    // velocity at `esi` and the scaled, clamped lean cells.
    let (vx, vy, vz) = (h.f32_at(esi), h.f32_at(esi.wrapping_add(4)), h.f32_at(esi.wrapping_add(8)));
    let c370_scaled = s.mul(clamped_370, inv_lift);
    f.ld(h.read_u32(esi.wrapping_add(8)));
    f.op_mem(arith_op::MUL, h.read_u32(esi));
    let c370_sq = s.mul(c370_scaled, c370_scaled);
    let mass = h.f32_at(body.wrapping_add(0x25c));
    f.chs();
    let a_sq = s.mul(a_scaled, a_scaled);
    h.write_u32(l(0x20), f.store(true));
    f.ld(h.read_u32(esi.wrapping_add(8)));
    let force_a = s.mul(mass, a_sq);
    f.op_mem(arith_op::MUL, h.read_u32(esi.wrapping_add(4)));
    let force_c = s.mul(mass, c370_sq);
    h.put_f32(l(0x1c), force_c);
    f.chs();
    h.write_u32(l(0x24), f.store(true));
    let b_sq = s.mul(b_scaled, b_scaled);
    let force_b = s.mul(mass, b_sq);
    h.put_f32(l(0x18), force_b);
    let vz_sq = s.mul(vz, vz);
    let z_axis = s.sub(unit, vz_sq);
    h.put_f32(l(0x28), z_axis);
    h.put_f32(l(0x14), force_a);
    f.ld(h.read_u32(l(0x28)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x28)));
    f.ld(h.read_u32(l(0x24)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x24)));
    f.faddp();
    f.ld(h.read_u32(l(0x20)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x20)));
    f.faddp();
    f.sqrt();
    h.write_u32(l(0x10), f.store(false));
    f.abs();
    f.ld(h.read_u32(0x0045_dbdc));
    let short = f.above();
    f.drop_top();
    let mut use_default = short;
    let (mut nx, mut ny, mut nz) = (unit, zero, zero);
    if !short {
        let len = h.f32_at(l(0x10));
        let exact_zero = !s.differs(len, zero);
        let inv_len = s.div(unit, len);
        nx = s.mul(inv_len, h.f32_at(l(0x20)));
        ny = s.mul(inv_len, h.f32_at(l(0x24)));
        nz = s.mul(inv_len, z_axis);
        h.put_f32(l(0x20), nx);
        h.put_f32(l(0x24), ny);
        h.put_f32(l(0x28), nz);
        use_default = exact_zero;
    }
    if use_default {
        nx = unit;
        ny = zero;
        nz = zero;
        h.put_f32(l(0x20), nx);
        h.put_f32(l(0x24), ny);
        h.put_f32(l(0x28), nz);
    }
    x.r[2] = nx;
    x.r[1] = ny;
    x.r[6] = nz;
    // f263c
    x.r[5] = h.f32_at(esi.wrapping_add(0x8));  // f263c
    x.r[0] = h.f32_at(esi.wrapping_add(0x4));  // f2641
    x.r[3] = h.f32_at(esi.wrapping_add(0x8));  // f2646
    x.mul(0, x.r[6]);  // f264b
    x.r[7] = h.f32_at(esi.wrapping_add(0x8));  // f264f
    x.mul(5, x.r[1]);  // f2654
    x.sub(5, x.r[0]);  // f2658
    x.r[0] = x.r[6];  // f265c
    x.mul(0, h.f32_at(esi));  // f265f
    h.put_f32(l(0x64), x.r[0]);  // f2663
    x.mul(3, x.r[2]);  // f2669
    x.sub(0, x.r[3]);  // f266d
    h.put_f32(l(0x58), x.r[0]);  // f2671
    x.r[0] = x.r[1];  // f2677
    x.mul(0, h.f32_at(esi));  // f267a
    x.r[1] = h.f32_at(esi.wrapping_add(0x4));  // f267e
    x.mul(1, x.r[2]);  // f2683
    x.r[2] = h.f32_at(l(0x40));  // f2687
    x.sub(1, x.r[0]);  // f268d
    buffer = buffer0;  // f2691
    h.put_f32(l(0x50), x.r[0]);  // f2698
    h.put_f32(l(0x5c), x.r[1]);  // f269e
    x.r[1] = h.f32_at(l(0x44));  // f26a4
    x.r[0] = x.r[2];  // f26aa
    x.mul(0, h.f32_at(esi));  // f26ad
    x.r[3] = x.r[1];  // f26b1
    x.mul(3, h.f32_at(esi.wrapping_add(0x4)));  // f26b4
    x.add(3, x.r[0]);  // f26b9
    x.r[0] = h.f32_at(l(0x48));  // f26bd
    x.mul(7, x.r[0]);  // f26c3
    x.add(3, x.r[7]);  // f26c7
    x.r[7] = x.r[0];  // f26cb
    x.mul(0, h.f32_at(l(0x5c)));  // f26ce
    x.mul(7, x.r[6]);  // f26d4
    h.put_f32(l(0x10), x.r[7]);  // f26d8
    x.r[6] = x.r[1];  // f26de
    x.mul(6, h.f32_at(l(0x24)));  // f26e1
    x.mul(1, h.f32_at(l(0x58)));  // f26e7
    x.add(7, x.r[6]);  // f26ed
    h.put_f32(l(0x10), x.r[7]);  // f26f1
    x.r[6] = h.f32_at(l(0x10));  // f26f7
    x.add(0, x.r[1]);  // f26fd
    x.r[1] = h.f32_at(body.wrapping_add(0x358));  // f2701
    x.r[7] = x.r[2];  // f2709
    x.mul(7, h.f32_at(l(0x20)));  // f270c
    x.add(6, x.r[7]);  // f2712
    x.r[7] = h.f32_at(l(0x34));  // f2716
    x.mul(2, x.r[5]);  // f271c
    x.add(0, x.r[2]);  // f2720
    x.r[2] = x.r[0];  // f2724
    x.r[0] = h.f32_at(l(0x30));  // f2727
    x.sub(1, x.r[2]);  // f272d
    x.mul(1, h.f32_at(l(0x18)));  // f2731
    h.put_f32(l(0x3c), x.r[2]);  // f2737
    x.r[2] = h.f32_at(ecx);  // f273d
    x.sub(2, x.r[6]);  // f2741
    x.mul(2, h.f32_at(l(0x1c)));  // f2745
    x.mul(1, x.r[7]);  // f274b
    x.mul(1, h.f32_at(buffer.wrapping_add(0x6c)));  // f274f
    x.mul(2, x.r[7]);  // f2754
    x.mul(2, h.f32_at(buffer.wrapping_add(0x6c)));  // f2758
    h.put_f32(l(0x10), x.r[6]);  // f275d
    x.r[6] = h.f32_at(esi);  // f2763
    x.sub(0, x.r[3]);  // f2767
    x.mul(0, h.f32_at(l(0x14)));  // f276b
    x.mul(0, x.r[7]);  // f2771
    x.mul(0, h.f32_at(buffer.wrapping_add(0x6c)));  // f2775
    x.r[7] = h.f32_at(l(0x20));  // f277a
    x.mul(7, x.r[2]);  // f2780
    x.mul(6, x.r[0]);  // f2784
    x.add(6, x.r[7]);  // f2788
    x.r[7] = x.r[5];  // f278c
    x.mul(7, x.r[1]);  // f278f
    x.add(6, x.r[7]);  // f2793
    x.r[7] = h.f32_at(l(0x24));  // f2797
    h.put_f32(l(0x14), x.r[6]);  // f279d
    x.r[6] = h.f32_at(esi.wrapping_add(0x4));  // f27a3
    x.mul(7, x.r[2]);  // f27a8
    x.mul(6, x.r[0]);  // f27ac
    x.add(6, x.r[7]);  // f27b0
    x.r[7] = h.f32_at(l(0x58));  // f27b4
    let cached = h.read_u8(CACHE_FLAG) & 1 != 0;
    x.mul(7, x.r[1]);  // f27c1
    x.add(6, x.r[7]);  // f27c5
    x.r[7] = h.f32_at(esi.wrapping_add(0x8));  // f27c9
    x.mul(7, x.r[0]);  // f27ce
    x.r[0] = h.f32_at(l(0x28));  // f27d2
    x.mul(0, x.r[2]);  // f27d8
    x.add(7, x.r[0]);  // f27dc
    x.r[0] = h.f32_at(l(0x5c));  // f27e0
    x.mul(0, x.r[1]);  // f27e6
    x.add(7, x.r[0]);  // f27ea
    h.put_f32(l(0x18), x.r[6]);  // f27ee
    h.put_f32(l(0x1c), x.r[7]);  // f27f4
    if !cached {
        h.write_u32(CACHE_FLAG, h.read_u32(CACHE_FLAG) | 1);
        let clock = h.read_u32(CLOCK);
        x.r[0] = f32::from(h.read_u16(clock.wrapping_add(2)) as i16);
        x.mul(0, h.f32_at(0x0045_dc68));
        h.put_f32(CACHE_VALUE, x.r[0]);
    }
    // f2820: the lean cells `+354`, `+358` and the cell at `ecx`, each
    // pulled toward zero by the definition's rates when it is zero.
    x.r[0] = h.f32_at(body.wrapping_add(0x354));
    let fl = x.ucmp(x.r[0], x.r[4]);
    if !fl.jp() {
        let fl = x.cmp(x.r[3], x.r[4]);
        x.r[2] = if fl.ja() { h.f32_at(0x0045_dbc0) } else { h.f32_at(0x0045_dbcc) };
        let fl = x.cmp(x.r[3], x.r[4]);
        if fl.jb() {
            x.r[1] = x.r[4];
            x.sub(1, x.r[3]);
        } else {
            x.r[1] = x.r[3];
        }
        x.r[0] = h.f32_at(def.wrapping_add(0x200));
        let fl = x.cmp(x.r[0], x.r[4]);
        if fl.jb() {
            x.r[0] = x.r[4];
            x.sub(0, h.f32_at(def.wrapping_add(0x200)));
        }
    x.r[3] = h.f32_at(def.wrapping_add(0x27c));  // f2875
    x.mul(1, h.f32_at(0x0055eff4));  // f287d
    x.mul(3, x.r[0]);  // f2885
    x.mul(3, x.r[2]);  // f2889
    x.mul(3, h.f32_at(l(0x34)));  // f288d
    x.r[2] = x.r[1];  // f2893
    x.r[0] = x.r[4];  // f2896
    x.r[1] = x.r[4];  // f2899
    x.sub(0, x.r[3]);  // f289c
    x.sub(1, x.r[2]);  // f28a0
        if x.cmp(x.r[1], x.r[0]).ja() {
            x.r[0] = x.r[1];
        } else if x.cmp(x.r[0], x.r[2]).ja() {
            x.r[0] = x.r[2];
        }
    x.mul(0, h.f32_at(buffer.wrapping_add(0x6c)));  // f28b6
    x.r[2] = h.f32_at(esi.wrapping_add(0x8));  // f28bb
    x.r[1] = x.r[0];  // f28c0
    x.mul(1, h.f32_at(esi));  // f28c3
    x.add(1, h.f32_at(l(0x14)));  // f28c7
    x.r[3] = x.r[0];  // f28cd
    x.mul(3, h.f32_at(esi.wrapping_add(0x4)));  // f28d0
    x.mul(2, x.r[0]);  // f28d5
    x.add(3, x.r[6]);  // f28d9
    x.add(2, x.r[7]);  // f28dd
    h.put_f32(l(0x14), x.r[1]);  // f28e1
    h.put_f32(l(0x18), x.r[3]);  // f28e7
    h.put_f32(l(0x1c), x.r[2]);  // f28ed
    x.r[7] = x.r[2];  // f28f3
    x.r[6] = x.r[3];  // f28f6
    }
    x.r[0] = h.f32_at(body.wrapping_add(0x358));
    let fl = x.ucmp(x.r[0], x.r[4]);
    if !fl.jp() {
        x.r[0] = h.f32_at(l(0x3c));
        let fl = x.cmp(x.r[0], x.r[4]);
        x.r[2] = if fl.ja() { h.f32_at(0x0045_dbc0) } else { h.f32_at(0x0045_dbcc) };
        let fl = x.cmp(x.r[0], x.r[4]);
        if fl.jb() {
            x.r[1] = x.r[4];
            x.sub(1, x.r[0]);
        } else {
            x.r[1] = x.r[0];
        }
        x.r[0] = h.f32_at(def.wrapping_add(0x238));
        let fl = x.cmp(x.r[0], x.r[4]);
        if fl.jb() {
            x.r[0] = x.r[4];
            x.sub(0, h.f32_at(def.wrapping_add(0x238)));
        }
    x.r[3] = h.f32_at(def.wrapping_add(0x27c));  // f2954
    x.mul(1, h.f32_at(0x0055eff4));  // f295c
    x.mul(3, x.r[0]);  // f2964
    x.mul(3, x.r[2]);  // f2968
    x.r[0] = x.r[4];  // f296c
    x.sub(0, x.r[3]);  // f296f
    x.r[3] = x.r[1];  // f2973
    x.r[1] = x.r[4];  // f2976
    x.sub(1, x.r[3]);  // f2979
        if x.cmp(x.r[1], x.r[0]).ja() {
            x.r[0] = x.r[1];
        } else if x.cmp(x.r[0], x.r[3]).ja() {
            x.r[0] = x.r[3];
        }
    x.mul(0, h.f32_at(buffer.wrapping_add(0x6c)));  // f298f
    x.r[1] = x.r[0];  // f2994
    x.r[3] = x.r[0];  // f2997
    x.mul(3, h.f32_at(l(0x58)));  // f299a
    x.mul(0, h.f32_at(l(0x5c)));  // f29a0
    x.mul(1, x.r[5]);  // f29a6
    x.add(1, h.f32_at(l(0x14)));  // f29aa
    x.add(3, x.r[6]);  // f29b0
    x.add(0, x.r[7]);  // f29b4
    h.put_f32(l(0x14), x.r[1]);  // f29b8
    h.put_f32(l(0x18), x.r[3]);  // f29be
    h.put_f32(l(0x1c), x.r[0]);  // f29c4
    x.r[7] = x.r[0];  // f29ca
    x.r[6] = x.r[3];  // f29cd
    }
    x.r[0] = h.f32_at(ecx);
    let fl = x.ucmp(x.r[0], x.r[4]);
    if !fl.jp() {
        x.r[0] = h.f32_at(l(0x10));
        let fl = x.cmp(x.r[0], x.r[4]);
        x.r[2] = if fl.ja() { h.f32_at(0x0045_dbc0) } else { h.f32_at(0x0045_dbcc) };
        let fl = x.cmp(x.r[0], x.r[4]);
        if fl.jb() {
            x.r[1] = x.r[4];
            x.sub(1, x.r[0]);
        } else {
            x.r[1] = x.r[0];
        }
        x.r[0] = h.f32_at(def.wrapping_add(0x238));
        let fl = x.cmp(x.r[0], x.r[4]);
        if fl.jb() {
            x.r[0] = x.r[4];
            x.sub(0, h.f32_at(def.wrapping_add(0x238)));
        }
    x.r[3] = h.f32_at(def.wrapping_add(0x27c));  // f2a27
    x.mul(1, h.f32_at(0x0055eff4));  // f2a2f
    x.mul(3, x.r[0]);  // f2a37
    x.mul(3, x.r[2]);  // f2a3b
    x.r[2] = x.r[1];  // f2a3f
    x.r[0] = x.r[4];  // f2a42
    x.r[1] = x.r[4];  // f2a45
    x.sub(0, x.r[3]);  // f2a48
    x.sub(1, x.r[2]);  // f2a4c
        if x.cmp(x.r[1], x.r[0]).ja() {
            x.r[0] = x.r[1];
        } else if x.cmp(x.r[0], x.r[2]).ja() {
            x.r[0] = x.r[2];
        }
    x.mul(0, h.f32_at(buffer.wrapping_add(0x6c)));  // f2a62
    x.r[5] = h.f32_at(l(0x20));  // f2a67
    x.r[1] = x.r[0];  // f2a6d
    x.r[2] = x.r[0];  // f2a70
    x.mul(2, h.f32_at(l(0x24)));  // f2a73
    x.mul(0, h.f32_at(l(0x28)));  // f2a79
    x.mul(1, x.r[5]);  // f2a7f
    x.add(1, h.f32_at(l(0x14)));  // f2a83
    x.add(2, x.r[6]);  // f2a89
    x.add(0, x.r[7]);  // f2a8d
    h.put_f32(l(0x14), x.r[1]);  // f2a91
    h.put_f32(l(0x18), x.r[2]);  // f2a97
    h.put_f32(l(0x1c), x.r[0]);  // f2a9d
    } else {
        x.r[5] = h.f32_at(l(0x20));
    }
    // f2aab
    let word_218 = h.read_u16(def.wrapping_add(0x218));
    x.r[0] = h.f32_at(def.wrapping_add(0x270));  // f2ab3
    x.mul(0, h.f32_at(0x0045dbf8));  // f2abb
    x.r[1] = h.f32_at(0x0045e60c);  // f2ac3
    x.r[6] = h.f32_at(0x004123ec);  // f2acb
    h.put_f32(l(0x60), x.r[0]);  // f2ad3
    h.put_f32(l(0x3c), x.r[1]);  // f2ad9
    h.put_f32(l(0x34), x.r[6]);  // f2adf
    if word_218 == 4 {
        eax = h.read_u32(body.wrapping_add(0x148));
        if (eax >> 12) & 1 != 0 {
            x.r[0] = h.f32_at(0x0047_ff30);
            x.mul(0, x.r[1]);
            h.put_f32(l(0x3c), x.r[0]);
        }
        x.r[6] = h.f32_at(0x0045_e01c);
        h.put_f32(l(0x34), x.r[6]);
    }
    // f2b12
    ecx = h.read_u32(esi);
    eax = h.read_u32(esi.wrapping_add(4));
    x.r[1] = h.f32_at(0x0045_dc70);
    let fl = x.cmp(x.r[1], h.f32_at(edx));
    h.write_u32(l(0x68), ecx);
    ecx = h.read_u32(l(0x40));
    h.write_u32(l(0x6c), eax);
    eax = h.read_u32(l(0x44));
    h.write_u32(l(0x54), ecx);
    h.write_u32(l(0x58), eax);
    if !fl.jbe() {
        x.r[0] = x.r[4];
    } else {
        f.ld(h.read_u32(edx));
        f.abs();
        f.op_mem(arith_op::DIVR, h.read_u32(body.wrapping_add(0x358)));
        h.write_u32(l(0x10), f.store(true));
        x.r[0] = h.f32_at(l(0x10));
    }
    // f2b55
    let fl = x.cmp(x.r[1], h.f32_at(l(0x38)));
    if !fl.jbe() {
        x.r[1] = x.r[4];
        x.r[2] = x.r[1];
    } else {
        x.r[1] = h.f32_at(l(0x4c));
        x.mul(1, h.f32_at(l(0x30)));
        let fl = x.cmp(x.r[1], x.r[4]);
        if !fl.jb() {
            x.r[2] = x.r[1];
        } else {
            x.r[2] = x.r[4];
            x.sub(2, x.r[1]);
        }
    }
    // f2b81
    let fl = x.cmp(x.r[0], x.r[4]);
    if !fl.jb() {
        x.r[3] = x.r[0];
    } else {
        x.r[3] = x.r[4];
        x.sub(3, x.r[0]);
    }
    x.sub(2, x.r[3]);
    let fl = x.cmp(x.r[4], x.r[2]);
    if fl.ja() {
        h.put_f32(l(0x30), x.r[4]);
    } else {
        let fl = x.cmp(x.r[1], x.r[4]);
        if !fl.jb() {
            x.r[2] = x.r[1];
        } else {
            x.r[2] = x.r[4];
            x.sub(2, x.r[1]);
        }
        let fl = x.cmp(x.r[0], x.r[4]);
        if !fl.jb() {
            x.r[1] = x.r[0];
        } else {
            x.r[1] = x.r[4];
            x.sub(1, x.r[0]);
        }
        x.sub(2, x.r[1]);
        h.put_f32(l(0x30), x.r[2]);
    }
    // f2bcf
    f.ld(h.read_u32(l(0x58)));
    x.mul(0, x.r[6]);
    f.op_mem(arith_op::MUL, h.read_u32(l(0x68)));
    x.mul(0, h.f32_at(0x0044_5634));
    let fl = x.cmp(x.r[0], x.r[4]);
    f.ld(h.read_u32(l(0x6c)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x54)));
    f.op_pop(arith_op::SUB, 1);
    f.ld(h.read_u32(l(0x38)));
    f.abs();
    f.xch(1);
    f.xch(1);
    f.op_pop(arith_op::DIV, 1);
    f.op_mem(arith_op::MUL, h.read_u32(l(0x30)));
    f.op_mem(arith_op::MUL, h.read_u32(l(0x34)));
    h.write_u32(l(0x10), f.store(true));
    if !fl.jb() {
        x.r[1] = x.r[0];
    } else {
        x.r[1] = x.r[4];
        x.sub(1, x.r[0]);
    }
    x.r[2] = x.r[6];
    x.mul(2, h.f32_at(0x0044_08a4));
    let fl = x.cmp(x.r[1], x.r[2]);
    if fl.ja() {
        let fl = x.cmp(x.r[4], x.r[0]);
        x.r[1] = h.f32_at(l(0x10));
        if fl.jbe() {
            if !x.cmp(x.r[0], x.r[1]).ja() {
                x.r[0] = x.r[1];
            }
        } else if x.cmp(x.r[0], x.r[1]).ja() {
            x.r[0] = x.r[1];
        }
    } else {
        x.r[3] = h.f32_at(l(0x10));
        let fl = x.cmp(x.r[3], x.r[4]);
        if !fl.jb() {
            x.r[2] = x.r[3];
        } else {
            x.r[2] = x.r[4];
            x.sub(2, x.r[3]);
        }
        let fl = x.cmp(x.r[0], x.r[4]);
        if !fl.jb() {
            x.r[1] = x.r[0];
        } else {
            x.r[1] = x.r[4];
            x.sub(1, x.r[0]);
        }
        if x.cmp(x.r[2], x.r[1]).ja() {
            x.r[0] = x.r[3];
        }
    }
    // f2c75
    x.r[1] = x.r[4];
    x.sub(1, x.r[6]);
    let fl = x.cmp(x.r[1], x.r[0]);
    h.put_f32(l(0x10), x.r[0]);
    if fl.ja() {
        h.put_f32(l(0x10), x.r[1]);
    } else if x.cmp(x.r[0], x.r[6]).ja() {
        h.put_f32(l(0x10), x.r[6]);
    }
    // f2c9a
    f.ld(h.read_u32(l(0x10)));  // f2c9a
    x.r[2] = h.f32_at(esi.wrapping_add(0x4));  // f2c9e
    f.cos();  // f2ca3
    x.r[6] = h.f32_at(l(0x50));  // f2ca5
    x.r[0] = h.f32_at(esi.wrapping_add(0x4));  // f2cab
    x.mul(0, h.f32_at(l(0x28)));  // f2cb0
    x.r[1] = h.f32_at(esi.wrapping_add(0x8));  // f2cb6
    x.mul(1, h.f32_at(l(0x24)));  // f2cbb
    x.mul(2, x.r[5]);  // f2cc1
    x.sub(6, x.r[2]);  // f2cc5
    x.sub(0, x.r[1]);  // f2cc9
    x.r[1] = h.f32_at(esi.wrapping_add(0x8));  // f2ccd
    x.mul(1, x.r[5]);  // f2cd2
    x.sub(1, h.f32_at(l(0x64)));  // f2cd6
    eax = body.wrapping_add(0x70);  // f2cdc
    ecx = eax;  // f2cdf
    edx = h.read_u32(ecx);  // f2ce1
    h.write_u32(l(0x74), edx);  // f2ce3
    edx = h.read_u32(ecx.wrapping_add(0x4));  // f2ce7
    ecx = h.read_u32(ecx.wrapping_add(0x8));  // f2cea
    h.write_u32(l(0x78), edx);  // f2ced
    edx = h.read_u32(body.wrapping_add(0x7c));  // f2cf1
    h.write_u32(l(0x8c), edx);  // f2cf4
    h.write_u32(l(0x7c), ecx);  // f2cfb
    ecx = h.read_u32(body.wrapping_add(0x84));  // f2cff
    edx = esi;  // f2d05
    h.write_u32(l(0x94), ecx);  // f2d07
    h.put_f32(l(0x98), x.r[4]);  // f2d0e
    h.put_f32(l(0x9c), x.r[4]);  // f2d17
    h.put_f32(l(0xa0), x.r[4]);  // f2d20
    h.write_u32(l(0x4c), f.store(true));  // f2d29
    f.ld(h.read_u32(l(0x10)));  // f2d2d
    x.r[2] = h.f32_at(l(0x4c));  // f2d31
    f.sin();  // f2d37
    x.r[3] = x.r[2];  // f2d39
    x.mul(3, x.r[5]);  // f2d3c
    x.r[5] = h.f32_at(eax.wrapping_add(0x8));  // f2d40
    x.mul(5, h.f32_at(body.wrapping_add(0x80)));  // f2d45
    h.write_u32(l(0x38), f.store(true));  // f2d4d
    x.r[7] = h.f32_at(l(0x38));  // f2d51
    x.mul(0, x.r[7]);  // f2d57
    x.mul(6, x.r[7]);  // f2d5b
    x.add(3, x.r[0]);  // f2d5f
    x.r[0] = x.r[2];  // f2d63
    x.mul(2, h.f32_at(l(0x28)));  // f2d66
    x.mul(0, h.f32_at(l(0x24)));  // f2d6c
    x.add(2, x.r[6]);  // f2d72
    x.r[6] = h.f32_at(body.wrapping_add(0x84));  // f2d76
    x.mul(6, h.f32_at(eax.wrapping_add(0x4)));  // f2d7e
    x.sub(5, x.r[6]);  // f2d83
    x.r[6] = h.f32_at(eax.wrapping_add(0x8));  // f2d87
    x.mul(6, h.f32_at(body.wrapping_add(0x7c)));  // f2d8c
    h.put_f32(l(0x80), x.r[5]);  // f2d91
    x.r[5] = h.f32_at(body.wrapping_add(0x84));  // f2d9a
    x.mul(5, h.f32_at(eax));  // f2da2
    x.sub(5, x.r[6]);  // f2da6
    x.r[6] = h.f32_at(eax);  // f2daa
    x.mul(6, h.f32_at(body.wrapping_add(0x80)));  // f2dae
    h.put_f32(l(0x84), x.r[5]);  // f2db6
    x.r[5] = h.f32_at(body.wrapping_add(0x7c));  // f2dbf
    x.mul(5, h.f32_at(eax.wrapping_add(0x4)));  // f2dc4
    eax = h.read_u32(body.wrapping_add(0x80));  // f2dc9
    x.mul(1, x.r[7]);  // f2dcf
    x.add(0, x.r[1]);  // f2dd3
    x.r[1] = h.f32_at(0x0045dbc0);  // f2dd7
    h.write_u32(l(0x90), eax);  // f2ddf
    eax = h.read_u32(edx);  // f2de6
    ecx = h.read_u32(edx.wrapping_add(0x4));  // f2de8
    x.sub(5, x.r[6]);  // f2deb
    h.put_f32(l(0x20), x.r[3]);  // f2def
    h.put_f32(l(0x24), x.r[0]);  // f2df5
    h.put_f32(l(0x28), x.r[2]);  // f2dfb
    h.put_f32(l(0x70), x.r[1]);  // f2e01
    h.put_f32(l(0x88), x.r[5]);  // f2e07
    h.put_f32(l(0xa4), x.r[1]);  // f2e10
    h.write_u32(l(0xa8), eax);  // f2e19
    x.r[1] = h.f32_at(esi.wrapping_add(0x8));  // f2e20
    x.r[5] = h.f32_at(esi.wrapping_add(0x4));  // f2e25
    edx = h.read_u32(edx.wrapping_add(0x8));  // f2e2a
    eax = h.read_u32(l(0x20));  // f2e2d
    x.mul(1, x.r[0]);  // f2e31
    x.mul(0, h.f32_at(esi));  // f2e35
    x.mul(5, x.r[2]);  // f2e39
    x.mul(2, h.f32_at(esi));  // f2e3d
    x.sub(1, x.r[5]);  // f2e41
    h.put_f32(l(0xb4), x.r[1]);  // f2e45
    x.r[1] = h.f32_at(esi.wrapping_add(0x8));  // f2e4e
    x.mul(1, x.r[3]);  // f2e53
    x.sub(2, x.r[1]);  // f2e57
    x.r[1] = h.f32_at(esi.wrapping_add(0x4));  // f2e5b
    h.write_u32(l(0xac), ecx);  // f2e60
    ecx = h.read_u32(l(0x24));  // f2e67
    h.write_u32(l(0xc0), eax);  // f2e6b
    h.write_u32(l(0xb0), edx);  // f2e72
    edx = h.read_u32(l(0x28));  // f2e79
    eax = l(0x70);  // f2e7d
    x.mul(1, x.r[3]);  // f2e81
    h.write_u32(l(0xc4), ecx);  // f2e85
    x.sub(1, x.r[0]);  // f2e8c
    ecx = eax;  // f2e90
    h.put_f32(l(0xb8), x.r[2]);  // f2e92
    h.put_f32(l(0xbc), x.r[1]);  // f2e9b
    h.write_u32(l(0xc8), edx);  // f2ea4
    h.put_f32(l(0xcc), x.r[4]);  // f2eab
    h.put_f32(l(0xd0), x.r[4]);  // f2eb4
    h.put_f32(l(0xd4), x.r[4]);  // f2ebd
    h.call("hover invert 141590", GuestCall::new(INVERT).eax(eax).ecx(ecx)).await;
    eax = l(0xd8);  // f2ecb
    let multiply_arg = eax;
    edx = l(0x70);  // f2ed3
    ecx = l(0xa4);  // f2ed7
    h.call("hover multiply 142a60", GuestCall::new(MULTIPLY).ecx(ecx).edx(edx).args([multiply_arg])).await;
    buffer = l(0x20);  // f2ee3
    ecx = l(0xdc);  // f2ee7
    h.call("hover trace 141f60", GuestCall::new(TRACE).ebx(buffer).ecx(ecx)).await;
    esi = l(0x40);  // f2ef3
    def = l(0x50);  // f2ef7
    eax = buffer;  // f2efb
    h.call("hover orient 11d790", GuestCall::new(ORIENT).eax(eax).esi(esi).edi(def)).await;
    x.r[2] = h.f32_at(l(0x3c));  // f2f02
    x.r[0] = h.f32_at(l(0x50));  // f2f08
    x.r[1] = 0.0;  // f2f0e
    x.mul(0, x.r[2]);  // f2f11
    x.mul(0, h.f32_at(0x0045e608));  // f2f15
    x.sub(1, x.r[2]);  // f2f1d
    if x.cmp(x.r[1], x.r[0]).ja() {
        x.r[0] = x.r[1];
    } else if x.cmp(x.r[0], x.r[2]).ja() {
        x.r[0] = x.r[2];
    }
    x.r[1] = h.f32_at(l(0x40));  // f2f33
    x.r[2] = h.f32_at(l(0x44));  // f2f39
    x.r[3] = h.f32_at(l(0x48));  // f2f3f
    eax = buffer0;  // f2f45
    x.mul(1, x.r[0]);  // f2f4c
    x.sub(1, h.f32_at(body.wrapping_add(0x94)));  // f2f50
    x.mul(2, x.r[0]);  // f2f58
    x.sub(2, h.f32_at(body.wrapping_add(0x98)));  // f2f5c
    x.mul(3, x.r[0]);  // f2f64
    x.r[0] = h.f32_at(l(0x60));  // f2f68
    x.mul(0, h.f32_at(eax.wrapping_add(0x6c)));  // f2f6e
    x.sub(3, h.f32_at(body.wrapping_add(0x9c)));  // f2f73
    x.mul(1, x.r[0]);  // f2f7b
    x.mul(2, x.r[0]);  // f2f7f
    x.mul(3, x.r[0]);  // f2f83
    x.r[0] = h.f32_at(body.wrapping_add(0x25c));  // f2f87
    x.r[4] = x.r[0];  // f2f8f
    x.mul(4, h.f32_at(l(0x14)));  // f2f92
    h.put_f32(l(0x14), x.r[4]);  // f2f98
    ecx = l(0x40);  // f2f9e
    let solve_5 = ecx;
    x.r[4] = x.r[0];  // f2fa3
    x.mul(0, h.f32_at(l(0x1c)));  // f2fa6
    x.mul(4, h.f32_at(l(0x18)));  // f2fac
    edx = l(0x14);  // f2fb2
    let solve_4 = edx;
    h.put_f32(l(0x1c), x.r[0]);  // f2fb7
    x.r[0] = h.f32_at(body.wrapping_add(0x25c));  // f2fbd
    h.put_f32(l(0x18), x.r[4]);  // f2fc7
    x.r[4] = x.r[0];  // f2fcd
    x.mul(4, x.r[1]);  // f2fd0
    let solve_2 = eax;
    eax = object;  // f2fd5
    x.r[1] = x.r[0];  // f2fdc
    x.mul(1, x.r[2]);  // f2fdf
    x.mul(0, x.r[3]);  // f2fe3
    let solve_1 = eax;
    h.put_f32(l(0x40), x.r[4]);  // f2fe8
    h.put_f32(l(0x44), x.r[1]);  // f2fee
    h.put_f32(l(0x48), x.r[0]);  // f2ff4
    h.call("hover solve 2056e0", GuestCall::new(SOLVE).args([solve_1, solve_2, 0, solve_4, solve_5])).await;
}
