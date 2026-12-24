//! `0x0eec90(eax: vehicle, stack: out throttle)`: ease the two track
//! velocities toward rest and turn the hull's angle of attack into the
//! smoothed steering value at the vehicle's `+0x35c`; `ret 4`.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
const TIME: u32 = 0x51_0c54;
const ONE: u32 = 0x45_dbc0;
const MINUS_ONE: u32 = 0x45_dbcc;
const LIMIT: u32 = 0x45_df50;
const FLOOR: u32 = 0x45_dddc;
const UNIT: u32 = 0x45_dcc0;
const POWER: u32 = 0x37_2d48;
const EASE: u32 = 0x20_54b0;
const STEP: u32 = 0x20_53c0;

pub(super) fn control(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x14);
    c.edx = g.u32(OBJECTS)?;
    push(c, g, c.ebx)?;
    c.ebx = c.eax;
    c.eax = g.u32(TIME)?;
    let v = g.u32(at(c.eax, 4))?;
    load_ss(c, 0, v);
    c.eax = c.ebx;
    c.eax = and(c, c.eax, 0xffff);
    c.ecx = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, 0x44))?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.eax, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    attack_angle(c, g)?;
    if equal(c) {
        return ease_clear(c, g);
    }
    c.eax = c.ebx;
    g.call(c, 0x0f_42f0, 0x0e_ed64)
}

fn field(c: &CpuAbi, g: &Guest, offset: u32) -> Fault<u32> {
    g.u32(at(c.esi, offset))
}

fn load_field(c: &mut CpuAbi, g: &Guest, pc: u32, offset: u32) -> Fault {
    let v = field(c, g, offset)?;
    let code = if offset < 0x80 { 0xd946 } else { 0xd986 };
    fld32(c, (pc, code), at(c.esi, offset), v)
}

fn mul_field(c: &mut CpuAbi, g: &Guest, pc: u32, offset: u32) -> Fault {
    let v = field(c, g, offset)?;
    let code = if offset < 0x80 { 0xd84e } else { 0xd88e };
    fmul32(c, (pc, code), at(c.esi, offset), v)
}

/// `atan2` of the forward velocity against the left and up axes, stored over
/// the output argument's slot. Leaves the flags of the vehicle's flag test.
fn attack_angle(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    load_field(c, g, 0x0e_ecb9, 0x78)?;
    c.ecx = g.u32(c.esi)?;
    mul_field(c, g, 0x0e_ecbe, 0x80)?;
    let v = g.u8(at(c.esi, 0x348))?;
    set_low8(&mut c.eax, u32::from(v));
    load_field(c, g, 0x0e_ecca, 0x74)?;
    c.edx = g.u32(TAGS)?;
    mul_field(c, g, 0x0e_ecd3, 0x84)?;
    c.ebp = g.u32(at(c.esp, 0x24))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    fsubp(c, (0x0e_ece6, 0xdee9))?;
    let shifted = (c.eax as u8) >> 3;
    set_low8(&mut c.eax, u32::from(shifted));
    test8(c, shifted & 1);
    load_field(c, g, 0x0e_eced, 0x70)?;
    mul_field(c, g, 0x0e_ecf0, 0x84)?;
    push(c, g, c.edi)?;
    load_field(c, g, 0x0e_ecf7, 0x78)?;
    c.edi = g.u32(at(c.ecx, c.edx).wrapping_add(8))?;
    mul_field(c, g, 0x0e_ecfe, 0x7c)?;
    g.set_u32(at(c.esp, 0x10), low_ss(c, 0))?;
    fsubp(c, (0x0e_ed07, 0xdee9))?;
    load_field(c, g, 0x0e_ed09, 0x74)?;
    mul_field(c, g, 0x0e_ed0c, 0x7c)?;
    load_field(c, g, 0x0e_ed0f, 0x70)?;
    mul_field(c, g, 0x0e_ed12, 0x80)?;
    fsubp(c, (0x0e_ed18, 0xdee9))?;
    fxch(c, (0x0e_ed1a, 0xd9c9))?;
    mul_field(c, g, 0x0e_ed1c, 0x154)?;
    fxch(c, (0x0e_ed22, 0xd9c9))?;
    mul_field(c, g, 0x0e_ed24, 0x158)?;
    faddp(c, (0x0e_ed2a, 0xdec1))?;
    fxch(c, (0x0e_ed2c, 0xd9c9))?;
    mul_field(c, g, 0x0e_ed2e, 0x150)?;
    faddp(c, (0x0e_ed34, 0xdec1))?;
    load_field(c, g, 0x0e_ed36, 0x158)?;
    mul_field(c, g, 0x0e_ed3c, 0x78)?;
    load_field(c, g, 0x0e_ed3f, 0x154)?;
    mul_field(c, g, 0x0e_ed45, 0x74)?;
    faddp(c, (0x0e_ed48, 0xdec1))?;
    load_field(c, g, 0x0e_ed4a, 0x70)?;
    mul_field(c, g, 0x0e_ed4d, 0x150)?;
    faddp(c, (0x0e_ed53, 0xdec1))?;
    fpatan(c, (0x0e_ed55, 0xd9f3))?;
    fstp32(c, g, (0x0e_ed57, 0xd95c), at(c.esp, 0x28))
}

/// Ease both velocities outright, towards zero.
fn ease_first(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = g.u32(at(c.esp, 0x10))?;
    push(c, g, c.ebx)?;
    push(c, g, 1.0_f32.to_bits())?;
    c.edx = at(c.edi, 0x1f4);
    c.ecx = at(c.esi, 0x354);
    movaps(c, 3, 4);
    g.call(c, EASE, 0x0e_ed95)
}

fn ease_clear(c: &mut CpuAbi, g: &mut Guest) -> Step {
    clear(c, 4);
    first_side(c, g)
}

/// The target and the current velocity of one side; `true` when the velocity
/// was passed to the stepping call.
fn side(
    c: &mut CpuAbi,
    g: &mut Guest,
    input: u32,
    rates: u32,
    velocity: u32,
    resumes: [u32; 2],
) -> Fault<Option<runtime::TransferAbi>> {
    let v = field(c, g, input)?;
    load_ss(c, 0, v);
    comiss(c, 4, low_ss(c, 0))?;
    c.edx = at(c.edi, rates);
    let rate = if above(c) { at(c.edx, 4) } else { c.edx };
    let v = g.u32(rate)?;
    load_ss(c, 3, v);
    if input == 0x1b0 {
        c.ebx = g.u32(at(c.esp, 0x10))?;
    }
    mulss(c, 3, low_ss(c, 0))?;
    let v = field(c, g, velocity)?;
    load_ss(c, 0, v);
    comiss(c, 0, low_ss(c, 3))?;
    c.ecx = at(c.esi, velocity);
    if above(c) {
        push(c, g, c.ebx)?;
        push(c, g, (-1.0_f32).to_bits())?;
        return g.call(c, STEP, resumes[0]).map(Some);
    }
    let v = g.u32(c.ecx)?;
    comiss(c, 3, v)?;
    if above(c) {
        push(c, g, c.ebx)?;
        push(c, g, 1.0_f32.to_bits())?;
        return g.call(c, STEP, resumes[1]).map(Some);
    }
    Ok(None)
}

fn first_side(c: &mut CpuAbi, g: &mut Guest) -> Step {
    match side(c, g, 0x1b0, 0x1f4, 0x354, [0x0e_edf8, 0x0e_ee0d])? {
        Some(call) => Ok(call),
        None => second_side(c, g),
    }
}

fn second_side(c: &mut CpuAbi, g: &mut Guest) -> Step {
    match side(c, g, 0x1b4, 0x22c, 0x358, [0x0e_ee5a, 0x0e_ee6f])? {
        Some(call) => Ok(call),
        None => steering(c, g),
    }
}

/// Clamp the stepped velocity to its target unless it is still short of it.
fn overshoot(c: &mut CpuAbi, g: &mut Guest, rising: bool) -> Fault {
    if rising {
        let v = g.u32(c.ecx)?;
        load_ss(c, 0, v);
        comiss(c, 0, low_ss(c, 3))?;
    } else {
        let v = g.u32(c.ecx)?;
        comiss(c, 3, v)?;
    }
    if !below(c) {
        g.set_u32(c.ecx, low_ss(c, 3))?;
    }
    Ok(())
}

/// `ucomiss xmm0, xmm[other]; lahf; test ah, 0x44`: whether `jp` is taken,
/// which is when the two differ.
fn differs(c: &mut CpuAbi, r: usize, source: u32) -> Fault<bool> {
    ucomiss(c, r, source)?;
    lahf(c);
    test8(c, (c.eax >> 8) as u8 & 0x44);
    Ok(parity(c))
}

/// Push the scenario value at `+offset`, or one when it is zero. `one` and
/// `value` are the addresses of the two `fld`s.
fn value_or_one(
    c: &mut CpuAbi,
    g: &Guest,
    (one, value): (u32, u32),
    offset: u32,
    differs: bool,
) -> Fault {
    if differs {
        let v = g.u32(at(c.edi, offset))?;
        fld32(c, (value, 0xd987), at(c.edi, offset), v)
    } else {
        fld64(c, g, (one, 0xdd05), UNIT)
    }
}

/// From `0x0eee7c`: the angle of attack over the scenario's range, raised to
/// its exponent.
fn steering(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u32(at(c.edi, 0x250))?;
    load_ss(c, 0, v);
    let has = differs(c, 0, low_ss(c, 4))?;
    value_or_one(c, g, (0x0e_ee8d, 0x0e_ee95), 0x250, has)?;
    let v = g.u32(at(c.edi, 0x254))?;
    load_ss(c, 0, v);
    fmul64(c, g, (0x0e_eea3, 0xdc0d), 0x45_e0a0)?;
    let has = differs(c, 0, low_ss(c, 4))?;
    fstp32(c, g, (0x0e_eeb0, 0xd95c), at(c.esp, 0x14))?;
    value_or_one(c, g, (0x0e_eeb6, 0x0e_eebe), 0x254, has)?;
    let v = g.u32(at(c.esp, 0x28))?;
    load_ss(c, 0, v);
    fstp32(c, g, (0x0e_eeca, 0xd95c), at(c.esp, 0x1c))?;
    let v = g.u32(LIMIT)?;
    load_ss(c, 1, v);
    comiss(c, 1, low_ss(c, 0))?;
    let mut clamp = above(c);
    if !clamp {
        let v = g.u32(FLOOR)?;
        load_ss(c, 1, v);
        comiss(c, 0, low_ss(c, 1))?;
        clamp = above(c);
    }
    if clamp {
        movaps(c, 0, 1);
        g.set_u32(at(c.esp, 0x28), low_ss(c, 0))?;
    }
    let v = g.u32(at(c.esp, 0x28))?;
    fld32(c, (0x0e_eef1, 0xd944), at(c.esp, 0x28), v)?;
    comiss(c, 0, low_ss(c, 4))?;
    let v = g.u32(at(c.esp, 0x14))?;
    fdiv32(c, (0x0e_eef8, 0xd874), at(c.esp, 0x14), v)?;
    let v = g.u32(ONE)?;
    load_ss(c, 0, v);
    fabs(c, (0x0e_ef04, 0xd9e1))?;
    fstp32(c, g, (0x0e_ef06, 0xd95c), at(c.esp, 0x18))?;
    if below(c) {
        let v = g.u32(MINUS_ONE)?;
        load_ss(c, 0, v);
    }
    let v = g.u32(at(c.esp, 0x18))?;
    fld32(c, (0x0e_ef14, 0xd944), at(c.esp, 0x18), v)?;
    g.set_u32(at(c.esp, 0x28), low_ss(c, 0))?;
    let v = g.u32(at(c.esp, 0x1c))?;
    fld32(c, (0x0e_ef1e, 0xd944), at(c.esp, 0x1c), v)?;
    g.call(c, POWER, 0x0e_ef27)
}

/// From `0x0eef27`: clamp the throttle and step the smoothed value.
fn smooth(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let v = g.u32(at(c.esp, 0x28))?;
    fmul32(c, (0x0e_ef27, 0xd84c), at(c.esp, 0x28), v)?;
    let v = g.u32(at(c.esp, 0x14))?;
    fmul32(c, (0x0e_ef2b, 0xd84c), at(c.esp, 0x14), v)?;
    fst32(c, g, (0x0e_ef2f, 0xd954), at(c.esp, 0x28))?;
    let v = g.u32(LIMIT)?;
    fld32(c, (0x0e_ef33, 0xd905), LIMIT, v)?;
    fcompi(c, (0x0e_ef39, 0xdff1))?;
    fdrop(c, (0x0e_ef3b, 0xddd8))?;
    if above(c) {
        let v = g.u32(LIMIT)?;
        load_ss(c, 7, v);
    } else {
        let v = g.u32(at(c.esp, 0x28))?;
        load_ss(c, 7, v);
        let v = g.u32(FLOOR)?;
        load_ss(c, 0, v);
        comiss(c, 7, low_ss(c, 0))?;
        if above(c) {
            movaps(c, 7, 0);
        }
    }
    let v = g.u8(at(c.esi, 0x38b))?;
    set_low8(&mut c.eax, u32::from(v));
    test8(c, v);
    clear(c, 5);
    if equal(c) {
        movaps(c, 4, 5);
        subss(c, 4, low_ss(c, 7))?;
    } else {
        movaps(c, 4, 7);
    }
    let v = g.u32(0x45_dc54)?;
    load_ss(c, 0, v);
    c.ecx = g.u32(at(c.edi, 0x204))?;
    c.edx = g.u32(at(c.edi, 0x208))?;
    let v = g.u32(at(c.edi, 0x210))?;
    load_ss(c, 2, v);
    g.set_u32(at(c.esp, 0x1c), c.ecx)?;
    let v = g.u32(at(c.esp, 0x1c))?;
    load_ss(c, 3, v);
    g.set_u32(at(c.esp, 0x20), c.edx)?;
    let v = g.u32(at(c.esp, 0x20))?;
    load_ss(c, 1, v);
    mulss(c, 2, low_ss(c, 0))?;
    mulss(c, 1, low_ss(c, 0))?;
    mulss(c, 3, low_ss(c, 0))?;
    movaps(c, 0, 4);
    let v = field(c, g, 0x35c)?;
    subss(c, 0, v)?;
    if differs(c, 0, low_ss(c, 5))? {
        approach(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.set_u32(c.ebp, low_ss(c, 7))?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x14);
    g.ret(c, 4)
}

/// `xmm[r] = 1` when the last comparison was above, else `-1`.
fn sign(c: &mut CpuAbi, g: &Guest, r: usize) -> Fault {
    let v = g.u32(ONE)?;
    load_ss(c, r, v);
    if !above(c) {
        let v = g.u32(MINUS_ONE)?;
        load_ss(c, r, v);
    }
    Ok(())
}

/// From `0x0eefcc`: step `+0x35c` towards the throttle, snapping onto it
/// once it is passed.
fn approach(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    comiss(c, 0, low_ss(c, 5))?;
    sign(c, g, 6)?;
    movaps(c, 0, 6);
    mulss(c, 0, low_ss(c, 2))?;
    let v = g.u32(at(c.esp, 0x10))?;
    mulss(c, 0, v)?;
    let v = field(c, g, 0x35c)?;
    addss(c, 0, v)?;
    comiss(c, 1, low_ss(c, 0))?;
    g.set_u32(at(c.esi, 0x35c), low_ss(c, 0))?;
    if above(c) {
        g.set_u32(at(c.esi, 0x35c), low_ss(c, 1))?;
    } else {
        comiss(c, 0, low_ss(c, 3))?;
        if above(c) {
            g.set_u32(at(c.esi, 0x35c), low_ss(c, 3))?;
        }
    }
    movaps(c, 0, 4);
    let v = field(c, g, 0x35c)?;
    subss(c, 0, v)?;
    if differs(c, 0, low_ss(c, 5))? {
        comiss(c, 0, low_ss(c, 5))?;
        sign(c, g, 0)?;
    }
    if differs(c, 6, low_ss(c, 0))? {
        g.set_u32(at(c.esi, 0x35c), low_ss(c, 4))?;
    }
    Ok(())
}

pub(super) fn control_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x0e_ed64 => {
            test8(c, c.eax as u8);
            if !equal(c) {
                return ease_clear(c, g);
            }
            c.eax = c.ebx;
            g.call(c, 0x0d_1210, 0x0e_ed6f)
        }
        0x0e_ed6f => {
            clear(c, 4);
            comiss(c, 0, low_ss(c, 4))?;
            if above(c) {
                return first_side(c, g);
            }
            ease_first(c, g)
        }
        0x0e_ed95 => {
            push(c, g, c.ebx)?;
            push(c, g, 1.0_f32.to_bits())?;
            c.edx = at(c.edi, 0x22c);
            c.ecx = at(c.esi, 0x358);
            g.call(c, EASE, 0x0e_edac)
        }
        0x0e_edf8 => {
            overshoot(c, g, false)?;
            second_side(c, g)
        }
        0x0e_ee0d => {
            overshoot(c, g, true)?;
            second_side(c, g)
        }
        0x0e_ee5a => {
            overshoot(c, g, false)?;
            steering(c, g)
        }
        0x0e_ee6f => {
            overshoot(c, g, true)?;
            steering(c, g)
        }
        0x0e_ef27 => smooth(c, g),
        _ => steering(c, g),
    }
}
