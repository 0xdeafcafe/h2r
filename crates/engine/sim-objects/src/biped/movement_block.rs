//! The builders of the movement out block (docs/engine/sim-objects/
//! object-update-bodies-units.md, "The movement block"), written from
//! `h2 disasm`: the prepare `1e5bb0` every biped's movement input `dc5c0`
//! runs, and the per-state finishers it then runs by the movement state.
//!
//! | Retail | Here | Does |
//! |---|---|---|
//! | `1e5bb0` | [`prepare`] | the header, flag word and vectors; then turns the body's velocity `+f4` about the block's up vector by the animation's yaw rate (`1cd6c0`) and sets flag `20` when the turn crosses the body's `+150` |
//! | `1e6120` | [`state1`] | the ground block: the crouch and seat bytes and the speeds of the throttle's direction |
//! | `1e6360` | [`state2`] | the air block: the air control and its limits |
//! | `1e67a0` | [`state3`] | the dead block |
//! | `1e67f0` | [`state5`] | the block of states 4 and 5 |
//! | `1e6850` | [`state6`] | the seat block |
//!
//! The one guest callee is the animation's root motion `1cd6c0`, a
//! [`Callout`]. Its two out pointers are retail's own stack slots below (and,
//! for the float, above) `entry`, the `ESP` retail would enter the builder
//! with. Each builder leaves `xmm3..xmm7` in `x` as retail does, for the
//! callees `dc5c0` calls afterwards.

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::projectile_hit::fpu::Fpu;
use crate::xmm::Xmm;

/// The guest functions these replace, and the one they call.
pub mod addr {
    pub const PREPARE: u32 = 0x001e_5bb0;
    pub const STATE1: u32 = 0x001e_6120;
    pub const STATE2: u32 = 0x001e_6360;
    pub const STATE3: u32 = 0x001e_67a0;
    pub const STATE5: u32 = 0x001e_67f0;
    pub const STATE6: u32 = 0x001e_6850;
    pub const ROOT_MOTION: u32 = 0x001c_d6c0;
}

/// The globals read.
mod at {
    pub const UNITS: u32 = 0x0051_e9b8;
    pub const TICK: u32 = 0x0051_0c54;
    pub const GAME_GLOBALS: u32 = 0x004e_034c;
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    pub const UP_VECTOR: u32 = 0x0046_87b0;
    /// The yaw rate below which nothing turns.
    pub const SMALL_RATE: u32 = 0x0045_dbdc;
    pub const ONE: u32 = 0x0045_dbc0;
    pub const ZERO: u32 = 0x0045_dbd8;
    pub const FACING_MIN: u32 = 0x0045_dbbc;
    pub const FACING_AHEAD: u32 = 0x0045_e0dc;
    pub const PREPARE_SCALE: u32 = 0x0045_e528;
    pub const AIR_FLOOR: u32 = 0x0044_aed4;
    /// A debug byte: the air block's animation-driven control.
    pub const DEBUG_ROOT_MOTION: u32 = 0x0046_fcc4;
    /// A debug byte: the air block's test nudges.
    pub const DEBUG_NUDGE: u32 = 0x0051_e9bc;
    pub const NUDGE_SCALE: u32 = 0x0045_dc5c;
    pub const NUDGE_DOWN: u32 = 0x0045_dbcc;
}

const NONE: u32 = u32::MAX;

/// `n` words from `from` to `to`, in order.
fn copy<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32, n: u32) {
    for i in 0..n {
        let v = h.read_u32(from.wrapping_add(i * 4));
        h.write_u32(to.wrapping_add(i * 4), v);
    }
}

fn vec3<H: GuestMem + ?Sized>(h: &H, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| h.f32_at(at.wrapping_add(o)))
}

fn put3<H: GuestMem + ?Sized>(h: &mut H, at: u32, v: [f32; 3]) {
    for (i, v) in (0..).zip(v) {
        h.put_f32(at.wrapping_add(i * 4), v);
    }
}

/// `1cd6c0 (eax: object, ebx: part, esi: vector, stack: rate)`; `ret 4`. It
/// writes both on every path.
async fn root_motion<H: Callout>(h: &mut H, x: &mut Xmm, what: &'static str, object: u32, part: u32, out: u32, [vector, rate]: [u32; 2]) {
    // Both callers carry the block in EDI through the animation call.
    let call = GuestCall::new(addr::ROOT_MOTION).eax(object).ebx(part).esi(vector).edi(out).args([rate]);
    let regs = h.call(what, x.pass(call, &[3, 4, 5, 6, 7])).await;
    x.adopt(&regs, &[3, 4, 5, 6, 7]);
}

/// The registers `1e5bb0` takes.
#[derive(Clone, Copy)]
pub struct PrepareRegs {
    /// `eax`: the body's animation part.
    pub part: u32,
    /// `ecx`: the body's movement state (`+3dc`).
    pub state_at: u32,
    /// `edx`: the unit datum (`+b4`).
    pub unit: u32,
    /// `edi`: the out block.
    pub out: u32,
    /// `xmm0`: the throttle's scale.
    pub scale: u32,
}

/// `1e5bb0`, the 21 stack words first first.
pub async fn prepare<H: Callout>(h: &mut H, entry: u32, x: &mut Xmm, r: PrepareRegs, args: &[u32; 21]) {
    let PrepareRegs { part, state_at, unit, out, scale } = r;
    let [object, flags_at, word24, crouch, special, turns, aim, b2, b4, b8, b10, time, import, v_dc, v_e8, v_f4, up, forward, v_118, look, gaze] = *args;
    h.enter(entry.wrapping_sub(0x24));
    let units = h.read_u32(h.read_u32(at::UNITS).wrapping_add(0x44));
    let row = units.wrapping_add((unit & 0xffff).wrapping_mul(160));
    let kind = u32::from(h.read_u8(state_at));
    h.write_u32(out, kind);
    h.write_u32(out.wrapping_add(0x18), unit);
    h.write_u32(out.wrapping_add(8), flags_at);
    copy(h, state_at.wrapping_add(8), out.wrapping_add(0xc), 2);
    h.write_u32(out.wrapping_add(0x24), word24);
    h.write_u32(out.wrapping_add(0x14), u32::from(crouch as u8 != 0));
    h.write_u32(out.wrapping_add(0x1c), part);
    h.write_u32(out.wrapping_add(0x20), scale);
    let mut flags = u32::from(crouch as u8 != 0);
    for (byte, bit) in [(b2, 2), (b4, 4), (b8, 8), (b10, 0x10)] {
        flags = if byte as u8 != 0 { flags | bit } else { flags & !bit };
    }
    flags = if h.read_u32(row.wrapping_add(4)) & 2 == 0 { flags | 0x40 } else { flags & !0x40 };
    h.write_u32(out.wrapping_add(0x14), flags);
    h.write_u32(out.wrapping_add(0x130), time);
    h.write_u32(out.wrapping_add(0x134), import);
    for (from, to) in [(v_dc, 0xdc), (v_e8, 0xe8), (v_f4, 0xf4), (up, 0x100), (v_118, 0x118), (forward, 0x10c), (look, 0x124)] {
        copy(h, from, out.wrapping_add(to), 3);
    }
    h.write_u32(out.wrapping_add(0x14c), gaze);
    let zero = h.read_u32(at::ZERO_VECTOR);
    let prepare_scale = h.read_u32(at::PREPARE_SCALE);
    copy(h, zero, out.wrapping_add(0x138), 3);
    h.write_u32(out.wrapping_add(0x144), prepare_scale);
    h.write_u32(out.wrapping_add(0x148), 0);
    h.write_u8(out.wrapping_add(4), 0);

    // No playing animation, or the aim bit: the block stands.
    if h.read_u32(part.wrapping_add(0x68)) == NONE
        || h.read_u32(part) == NONE
        || h.read_u16(part.wrapping_add(6)) == 0xffff
        || aim as u8 != 0
    {
        return;
    }

    // The animation's velocity and yaw rate.
    let motion = entry.wrapping_sub(0x18);
    let rate_at = entry.wrapping_add(0x10);
    root_motion(h, x, "movement prepare root motion 1cd6c0", object, part, out, [motion, rate_at]).await;
    let rate = h.read_u32(rate_at);
    let scale = h.f32_at(out.wrapping_add(0x20));
    let v = vec3(h, motion);
    for (i, v) in (0..).zip(v) {
        x.r[1] = v;
        x.mul(1, scale);
        h.put_f32(out.wrapping_add(0x138 + 4 * i), x.r[1]);
    }
    if h.f32_at(at::SMALL_RATE) > f32::from_bits(rate).abs() {
        return;
    }

    // `v` turns about the up vector `a` (`+100`) by the rate times the tick.
    let ahead = out.wrapping_add(0xf4);
    let v = vec3(h, ahead);
    let a = out.wrapping_add(0x100);
    let mut f = Fpu::new();
    let tick = h.read_u32(at::TICK);
    f.ld(rate);
    f.op_mem(arith_op::MUL, h.read_u32(tick.wrapping_add(4)));
    f.ld_st(0);
    f.sin();
    x.r[5] = v[1];
    x.r[4] = h.f32_at(a.wrapping_add(8));
    x.r[6] = v[2];
    x.r[0] = x.r[5];
    x.mul(0, h.f32_at(a.wrapping_add(4)));
    x.r[1] = x.r[6];
    x.mul(1, h.f32_at(a.wrapping_add(8)));
    x.add(0, x.r[1]);
    x.r[1] = v[0];
    x.r[2] = x.r[1];
    x.mul(2, h.f32_at(a));
    x.add(0, x.r[2]);
    x.r[2] = h.f32_at(at::ONE);
    x.mul(4, x.r[1]);
    x.r[7] = x.r[5];
    x.mul(7, h.f32_at(a));
    let sin = f32::from_bits(f.store(true));
    f.cos();
    let cos = f32::from_bits(f.store(true));
    x.r[3] = cos;
    x.sub(2, x.r[3]);
    x.mul(0, x.r[2]);
    x.r[2] = x.r[6];
    x.mul(2, h.f32_at(a));
    x.sub(2, x.r[4]);
    x.r[4] = h.f32_at(a.wrapping_add(4));
    x.mul(4, x.r[1]);
    x.mul(1, x.r[3]);
    x.sub(4, x.r[7]);
    x.r[3] = x.r[0];
    x.mul(3, h.f32_at(a));
    x.add(1, x.r[3]);
    x.r[3] = x.r[5];
    x.mul(3, h.f32_at(a.wrapping_add(8)));
    x.r[7] = x.r[6];
    x.mul(7, h.f32_at(a.wrapping_add(4)));
    x.sub(3, x.r[7]);
    x.r[7] = sin;
    x.mul(3, x.r[7]);
    x.sub(1, x.r[3]);
    x.r[3] = h.f32_at(a.wrapping_add(4));
    x.mul(2, x.r[7]);
    let turned_x = x.r[1];
    x.r[1] = cos;
    x.mul(3, x.r[0]);
    x.mul(5, x.r[1]);
    x.add(3, x.r[5]);
    x.sub(3, x.r[2]);
    x.r[2] = h.f32_at(a.wrapping_add(8));
    x.mul(2, x.r[0]);
    x.mul(6, x.r[1]);
    x.add(2, x.r[6]);
    x.mul(4, x.r[7]);
    x.sub(2, x.r[4]);
    let turned = [turned_x, x.r[3], x.r[2]];

    // Without the turn and special-part bytes the turned vector is taken.
    if turns as u8 == 0 || special as u8 == 0 {
        put3(h, ahead, turned);
        return;
    }
    let b = forward;
    let b_at = |o: u32| b.wrapping_add(o);
    let w = |o: u32| ahead.wrapping_add(o);
    x.r[0] = h.f32_at(w(4));
    x.mul(0, h.f32_at(b_at(4)));
    x.r[1] = h.f32_at(w(8));
    x.mul(1, h.f32_at(b_at(8)));
    x.add(0, x.r[1]);
    x.r[1] = h.f32_at(b_at(0));
    x.mul(1, h.f32_at(w(0)));
    x.add(0, x.r[1]);
    let facing = x.r[0];
    if !x.cmp(facing, h.f32_at(at::FACING_MIN)).ja() {
        put3(h, ahead, turned);
        return;
    }
    // `c` = the old vector across `b`; `d` = the turned one across `b`.
    x.r[0] = h.f32_at(w(8));
    x.r[1] = h.f32_at(b_at(8));
    x.mul(1, h.f32_at(w(4)));
    x.mul(0, h.f32_at(b_at(4)));
    x.r[4] = h.f32_at(w(0));
    x.mul(4, h.f32_at(b_at(8)));
    x.r[5] = h.f32_at(b_at(0));
    x.mul(5, h.f32_at(w(4)));
    x.r[7] = h.f32_at(b_at(8));
    x.mul(7, turned_x);
    x.sub(0, x.r[1]);
    x.r[1] = h.f32_at(w(8));
    x.mul(1, h.f32_at(b_at(0)));
    x.sub(4, x.r[1]);
    x.r[1] = h.f32_at(w(0));
    x.mul(1, h.f32_at(b_at(4)));
    x.sub(5, x.r[1]);
    x.r[1] = h.f32_at(b_at(8));
    x.mul(1, x.r[3]);
    x.r[6] = x.r[2];
    x.mul(6, h.f32_at(b_at(4)));
    x.sub(6, x.r[1]);
    x.r[1] = h.f32_at(b_at(0));
    x.mul(1, x.r[2]);
    x.sub(7, x.r[1]);
    x.r[1] = h.f32_at(b_at(0));
    x.mul(1, x.r[3]);
    let b_x_turned_y = x.r[1];
    x.r[1] = h.f32_at(b_at(4));
    x.mul(1, turned_x);
    let d_y = x.r[7];
    x.r[7] = b_x_turned_y;
    x.sub(7, x.r[1]);
    let d_z = x.r[7];
    x.r[1] = facing;
    let ahead_enough = x.cmp(x.r[1], h.f32_at(at::FACING_AHEAD)).ja();
    let mut crosses = false;
    if ahead_enough {
        x.mul(3, h.f32_at(b_at(4)));
        x.r[1] = h.f32_at(b_at(0));
        x.mul(1, turned_x);
        x.add(1, x.r[3]);
        x.r[3] = h.f32_at(b_at(8));
        x.mul(3, x.r[2]);
        x.r[2] = facing;
        x.add(1, x.r[3]);
        crosses = x.cmp(x.r[2], x.r[1]).ja();
    }
    x.r[1] = h.f32_at(a.wrapping_add(8));
    x.r[2] = h.f32_at(a.wrapping_add(4));
    x.mul(2, x.r[4]);
    x.mul(1, x.r[5]);
    x.add(1, x.r[2]);
    x.r[2] = h.f32_at(a);
    x.mul(2, x.r[0]);
    x.r[0] = h.f32_at(a.wrapping_add(8));
    x.mul(0, d_z);
    x.add(1, x.r[2]);
    x.r[2] = h.f32_at(a.wrapping_add(4));
    x.mul(2, d_y);
    x.add(0, x.r[2]);
    x.r[2] = h.f32_at(a);
    x.mul(2, x.r[6]);
    x.add(0, x.r[2]);
    x.mul(1, x.r[0]);
    x.r[0] = 0.0;
    // The turn carried the vector over `b` (or past it): it is `b` itself.
    if x.cmp(x.r[0], x.r[1]).jae() || crosses {
        copy(h, b, ahead, 3);
        let flags = h.read_u32(out.wrapping_add(0x14));
        h.write_u32(out.wrapping_add(0x14), flags | 0x20);
    } else {
        put3(h, ahead, turned);
    }
}

/// `1e6120 (eax: out, edx: state, xmm0, stack: special, seat, crouch,
/// forward speed)`; only the low byte of the first three words is read.
pub fn state1<H: GuestMem + ?Sized>(h: &mut H, x: &mut Xmm, out: u32, state_at: u32, scale: u32, args: [u32; 4]) {
    let [special, seat, crouch, forward] = args;
    let o = |n: u32| out.wrapping_add(n);
    copy(h, state_at.wrapping_add(0x2c), o(0x54), 1);
    x.r[4] = 0.0;
    copy(h, state_at.wrapping_add(0x34), o(0x58), 13);
    copy(h, state_at.wrapping_add(0x74), o(0x8c), 3);
    h.write_u8(o(0xa8), crouch as u8);
    copy(h, o(0xf4), o(0x9c), 3);
    let flags = h.read_u32(o(0x14));
    h.write_u32(o(0x98), scale);
    h.write_u8(o(4), 1);
    x.r[2] = if flags & 4 != 0 { x.r[4] } else { f32::from_bits(forward) };
    let table = h.read_u32(o(8));
    if (h.read_u32(table) >> 2) & 1 == 0 || special as u8 != 0 {
        if flags & 0xc == 0 {
            let floor = h.read_u32(at::AIR_FLOOR);
            h.write_u32(o(0x144), floor);
        }
        return;
    }
    let speeds = h.read_u32(h.read_u32(at::GAME_GLOBALS).wrapping_add(0x134));
    let speed = |h: &H, n: u32| h.f32_at(speeds.wrapping_add(n));
    let [vx, vy, vz] = vec3(h, o(0xdc));
    (x.r[3], x.r[5], x.r[0]) = (vx, vy, vz);
    x.mul(0, x.r[0]);
    x.r[1] = x.r[5];
    x.mul(1, x.r[5]);
    x.add(0, x.r[1]);
    x.r[1] = x.r[3];
    x.mul(1, x.r[3]);
    x.add(0, x.r[1]);
    x.r[1] = h.f32_at(at::ONE);
    let length = x.r[0];
    if x.cmp(length, x.r[1]).ja() {
        let mut f = Fpu::new();
        f.ld(length.to_bits());
        f.sqrt();
        f.op_mem(arith_op::DIVR, h.read_u32(at::ONE));
        f.ld(vx.to_bits());
        f.op_st(arith_op::MUL, 0, 1);
        x.r[3] = f32::from_bits(f.store(true));
        f.op_mem(arith_op::MUL, vy.to_bits());
        x.r[5] = f32::from_bits(f.store(true));
    }
    let forwards = x.cmp(x.r[3], x.r[4]).ja();
    x.sub(1, x.r[2]);
    let (run, side) = if forwards { (0x2c, 0x3c) } else { (0x30, 0x40) };
    x.r[0] = speed(h, run);
    x.r[6] = speed(h, side);
    x.mul(0, x.r[1]);
    x.mul(6, x.r[2]);
    x.add(0, x.r[6]);
    h.put_f32(o(0x138), x.r[0]);
    x.r[0] = speed(h, 0x34);
    x.r[6] = speed(h, 0x44);
    x.mul(0, x.r[1]);
    x.mul(6, x.r[2]);
    x.add(0, x.r[6]);
    h.put_f32(o(0x13c), x.r[0]);
    h.put_f32(o(0x140), x.r[4]);
    x.r[0] = speed(h, 0x38);
    x.mul(0, x.r[1]);
    x.r[1] = speed(h, 0x48);
    x.mul(1, x.r[2]);
    x.add(0, x.r[1]);
    h.put_f32(o(0x144), x.r[0]);
    copy(h, speeds.wrapping_add(0x4c), o(0x148), 1);
    if seat as u8 != 0 {
        x.r[0] = if x.cmp(x.r[3], x.r[4]).ja() { speed(h, 0x24) } else { x.r[4] };
        h.put_f32(o(0x138), x.r[0]);
        h.put_f32(o(0x13c), x.r[4]);
    }
    for (at, v) in [(0x138, x.r[3]), (0x13c, x.r[5])] {
        x.r[0] = h.f32_at(o(at));
        x.mul(0, v);
        h.put_f32(o(at), x.r[0]);
    }
    copy(h, o(0x10c), o(0x9c), 3);
}

/// `1e6360 (edi: out, xmm0, stack: object, air blend)`; `ret 8`.
pub async fn state2<H: Callout>(h: &mut H, entry: u32, x: &mut Xmm, out: u32, scale: u32, object: u32, blend: u32) {
    h.enter(entry.wrapping_sub(0x34));
    let o = |n: u32| out.wrapping_add(n);
    h.write_u32(o(0x28), scale);
    h.write_u8(o(4), 1);
    let flags_at = h.read_u32(o(8));
    x.r[3] = h.f32_at(at::ONE);
    // The throttle's length, clamped to one (also when unordered), summed
    // in x87's 53-bit mode.
    let [vx, vy, vz] = vec3(h, o(0xdc)).map(f64::from);
    let length = ((vx * vx + vy * vy) + vz * vz).sqrt();
    x.r[0] = if f64::from(x.r[3]) > length { length as f32 } else { x.r[3] };
    let air = |h: &H, n: u32| h.f32_at(flags_at.wrapping_add(n));
    x.r[1] = air(h, 0x90);
    x.r[4] = 0.0;
    let has_boost = x.cmp(x.r[1], x.r[4]).ja();
    x.r[2] = x.r[3];
    x.sub(2, x.r[0]);
    x.r[0] = x.r[3];
    if has_boost {
        x.r[1] = f32::from_bits(blend);
        if x.r[1] == x.r[3] {
            x.r[0] = air(h, 0x90);
        } else if x.cmp(x.r[1], x.r[4]).ja() {
            x.r[0] = air(h, 0x90);
            x.sub(0, x.r[3]);
            x.mul(0, x.r[1]);
            x.add(0, x.r[3]);
        }
    }
    x.r[1] = h.f32_at(o(0x134));
    x.r[5] = air(h, 0x84);
    x.r[4] = air(h, 0x78);
    x.mul(4, h.f32_at(o(0x20)));
    x.mul(1, x.r[0]);
    x.r[0] = air(h, 0x7c);
    x.mul(0, h.f32_at(o(0x20)));
    let root_driven = h.read_u8(at::DEBUG_ROOT_MOTION) != 0;
    x.mul(0, x.r[1]);
    x.r[6] = x.r[0];
    x.r[7] = x.r[0];
    x.r[0] = x.r[3];
    x.sub(0, x.r[2]);
    x.mul(0, air(h, 0x80));
    x.mul(5, x.r[2]);
    x.add(0, x.r[5]);
    x.mul(0, h.f32_at(o(0x20)));
    x.mul(0, x.r[1]);
    h.put_f32(o(0x144), x.r[0]);
    h.put_f32(o(0x148), x.r[0]);
    x.r[0] = h.f32_at(o(0xdc));
    x.mul(4, x.r[1]);
    x.mul(0, x.r[4]);
    h.put_f32(o(0x138), x.r[0]);
    x.r[0] = h.f32_at(o(0xe0));
    x.mul(0, x.r[6]);
    h.put_f32(o(0x13c), x.r[0]);
    x.r[0] = h.f32_at(o(0xe4));
    x.mul(0, x.r[7]);
    let accel = [x.r[4], x.r[6], x.r[7]];
    h.put_f32(o(0x140), x.r[0]);

    if root_driven {
        let motion = entry.wrapping_sub(0x24);
        let part = h.read_u32(o(0x1c));
        root_motion(h, x, "movement state 2 root motion 1cd6c0", object, part, out, [motion, entry.wrapping_add(8)]).await;
        x.r[0] = h.f32_at(o(0x20));
        let [mx, my, mz] = vec3(h, motion);
        (x.r[5], x.r[6], x.r[4]) = (my, mz, mx);
        x.mul(5, x.r[0]);
        x.mul(6, x.r[0]);
        x.mul(4, x.r[0]);
        let add = [x.r[4], x.r[5], x.r[6]];
        // The motion's direction: the throttle loses its part along it.
        (x.r[2], x.r[1], x.r[3]) = (x.r[6], x.r[5], x.r[4]);
        x.r[0] = x.r[2];
        x.mul(0, x.r[2]);
        x.r[3] = x.r[1];
        x.mul(3, x.r[1]);
        x.add(0, x.r[3]);
        x.r[3] = add[0];
        x.r[7] = x.r[3];
        x.mul(7, x.r[3]);
        x.add(0, x.r[7]);
        let length_squared = x.r[0];
        if length_squared != h.f32_at(at::ZERO) {
            x.r[0] = f32::from_bits(sim_core::det::rsqrt(length_squared.to_bits()));
            x.r[7] = x.r[0];
            x.mul(7, x.r[3]);
            x.r[3] = x.r[7];
            x.mul(1, x.r[0]);
            x.mul(2, x.r[0]);
        }
        x.r[7] = h.f32_at(o(0x140));
        x.r[0] = h.f32_at(o(0x13c));
        x.mul(0, x.r[1]);
        x.mul(7, x.r[2]);
        x.add(7, x.r[0]);
        x.r[0] = x.r[3];
        x.mul(0, h.f32_at(o(0x138)));
        x.add(7, x.r[0]);
        x.r[0] = 0.0;
        x.sub(0, x.r[7]);
        x.r[7] = x.r[0];
        x.mul(1, x.r[0]);
        x.mul(7, x.r[3]);
        x.add(7, h.f32_at(o(0x138)));
        x.r[3] = h.f32_at(at::ONE);
        h.put_f32(o(0x138), x.r[7]);
        x.add(1, h.f32_at(o(0x13c)));
        x.mul(2, x.r[0]);
        h.put_f32(o(0x13c), x.r[1]);
        x.add(2, h.f32_at(o(0x140)));
        h.put_f32(o(0x140), x.r[2]);
        x.r[0] = x.r[7];
        x.r[7] = accel[2];
        x.add(0, add[0]);
        x.r[4] = accel[0];
        h.put_f32(o(0x138), x.r[0]);
        x.r[0] = h.f32_at(o(0x13c));
        x.add(0, x.r[5]);
        h.put_f32(o(0x13c), x.r[0]);
        x.r[0] = h.f32_at(o(0x140));
        x.add(0, x.r[6]);
        x.r[6] = accel[1];
        h.put_f32(o(0x140), x.r[0]);
    }

    // The debug nudges: seven bits of the tick times the unit datum.
    let nudging = h.read_u8(at::DEBUG_NUDGE) != 0;
    x.r[0] = 0.0;
    if !nudging {
        return;
    }
    let tick = h.read_u32(at::TICK);
    let bits = h.read_u32(tick.wrapping_add(8)).wrapping_mul(h.read_u32(o(0x18)));
    let set = |n: u32| bits & (1 << n) != 0;
    let down = h.f32_at(at::NUDGE_DOWN);
    let low = h.f32_at(at::FACING_MIN);
    let pick = |n: u32, other: f32, one: f32| if set(n) { one } else { other };
    let one = x.r[3];
    x.r[0] = down;
    x.r[2] = pick(0, 0.0, one);
    x.r[5] = pick(1, 0.0, one);
    let third = pick(2, 0.0, one);
    x.r[1] = pick(3, down, one);
    x.mul(1, x.r[2]);
    x.r[2] = x.r[1];
    x.r[1] = pick(4, down, one);
    x.mul(1, x.r[5]);
    let second = x.r[1];
    x.r[0] = pick(5, down, one);
    x.mul(0, third);
    x.r[5] = x.r[0];
    x.r[1] = pick(6, low, one);
    x.mul(1, x.r[2]);
    x.r[2] = pick(7, low, one);
    x.mul(2, second);
    x.r[0] = pick(8, low, one);
    x.r[3] = h.f32_at(at::NUDGE_SCALE);
    x.mul(1, x.r[3]);
    x.mul(1, x.r[4]);
    x.add(1, h.f32_at(o(0x138)));
    h.put_f32(o(0x138), x.r[1]);
    x.r[1] = h.f32_at(o(0x13c));
    x.mul(2, x.r[3]);
    x.mul(0, x.r[5]);
    x.mul(2, x.r[6]);
    x.add(1, x.r[2]);
    h.put_f32(o(0x13c), x.r[1]);
    x.r[1] = h.f32_at(o(0x140));
    x.mul(0, x.r[3]);
    x.mul(0, x.r[7]);
    x.add(1, x.r[0]);
    h.put_f32(o(0x140), x.r[1]);
}

/// `1e67a0 (eax: state, ecx: out, stack: byte, byte)`; `ret 8`.
pub fn state3<H: GuestMem + ?Sized>(h: &mut H, state_at: u32, out: u32, first: u32, flag: u32) {
    let from = if h.read_u8(state_at.wrapping_add(0x1d)) == 0 { h.read_u32(at::UP_VECTOR) } else { state_at.wrapping_add(0x10) };
    copy(h, from, out.wrapping_add(0xac), 3);
    h.write_u8(out.wrapping_add(0xb8), first as u8);
    h.write_u8(out.wrapping_add(0xb9), flag as u8);
    h.write_u8(out.wrapping_add(4), 1);
}

/// `1e67f0 (eax: out, ecx: look, edx: position, stack: word, velocity)`;
/// `ret 8`.
pub fn state5<H: GuestMem + ?Sized>(h: &mut H, out: u32, look: u32, position: u32, word: u32, velocity: u32) {
    h.write_u32(out.wrapping_add(0x50), word);
    copy(h, velocity, out.wrapping_add(0x2c), 3);
    copy(h, position, out.wrapping_add(0x38), 3);
    copy(h, look, out.wrapping_add(0x44), 3);
    h.write_u8(out.wrapping_add(4), 1);
}

/// `1e6850 (eax: out, ecx: look, edx: found, xmm0: distance, stack: target)`;
/// `ret 4`.
pub fn state6<H: GuestMem + ?Sized>(h: &mut H, out: u32, look: u32, found: u32, distance: u32, target: u32) {
    h.write_u8(out.wrapping_add(0xbc), found as u8);
    copy(h, target, out.wrapping_add(0xc0), 3);
    copy(h, look, out.wrapping_add(0xcc), 3);
    h.write_u32(out.wrapping_add(0xd8), distance);
    h.write_u8(out.wrapping_add(4), 1);
}
