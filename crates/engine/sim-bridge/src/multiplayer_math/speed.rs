//! Desired player speeds: the CTF and Oddball carriers' and the
//! juggernaut's. Each returns its factor on the x87 stack.

use super::cpu::*;
use runtime::{CpuAbi, Guest};

const OPTIONS: u32 = 0x004e_6948;
const JUGGERNAUTS: u32 = 0x0051_0c9c;
const CARRIED_WEAPON: u32 = 0x0019_f3c0;
const ONE: u32 = 0x0045_dbc0;
const HALF: u32 = 0x0045_dc2c;
const FAST: u32 = 0x0045_dc88;
const FASTEST: u32 = 0x0043_ff08;

/// Keeps the default factor in the pushed slot and asks for the weapon of
/// `kind` the player carries.
fn carrier(c: &mut CpuAbi, g: &mut Guest, kind: u32, resume: u32) -> Step {
    push(c, g, c.ecx)?;
    load_ss(c, 0, g.u32(ONE)?);
    c.eax = g.u32(at(c.esp, 8))?;
    push(c, g, kind)?;
    store_ss(c, g, at(c.esp, 4), 0)?;
    g.call(c, CARRIED_WEAPON, resume)
}

/// `fld [esp]; pop ecx; ret 4`.
fn answer(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    fld32(c, g, (pc, 0xd904), c.esp)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 4)
}

/// The slower carry, by the option at `+0x234` (already counted down once).
fn carry_factor(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.eax = dec(c, c.eax);
    if equal(c) {
        return Ok(());
    }
    c.eax = dec(c, c.eax);
    load_ss(c, 0, g.u32(HALF)?);
    if equal(c) {
        load_ss(c, 0, g.u32(FAST)?);
    }
    Ok(())
}

pub(super) fn flag_carrier(c: &mut CpuAbi, g: &mut Guest) -> Step {
    carrier(c, g, 1, 0x0024_0e4a)
}

pub(super) fn flag_carrier_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    cmp(c, c.eax, u32::MAX);
    if !equal(c) {
        c.eax = g.u32(OPTIONS)?;
        c.eax = g.u32(at(c.eax, 0x234))?;
        carry_factor(c, g)?;
        store_ss(c, g, c.esp, 0)?;
    }
    answer(c, g, 0x0024_0e75)
}

pub(super) fn ball_carrier(c: &mut CpuAbi, g: &mut Guest) -> Step {
    carrier(c, g, 2, 0x002b_c3ea)
}

pub(super) fn ball_carrier_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    cmp(c, c.eax, u32::MAX);
    if !equal(c) {
        c.eax = g.u32(OPTIONS)?;
        c.eax = sx16(u32::from(read16(g, at(c.eax, 0x234))?));
        carry_factor(c, g)?;
        store_ss(c, g, c.esp, 0)?;
    }
    answer(c, g, 0x002b_c416)
}

pub(super) fn juggernaut(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    set_low8(&mut c.ecx, u32::from(read8(g, at(c.esp, 8))?));
    load_ss(c, 0, g.u32(ONE)?);
    c.eax = shl(c, 1, c.ecx);
    c.ecx = g.u32(JUGGERNAUTS)?;
    c.edx = u32::from(read16(g, c.ecx)?);
    test(c, c.edx & c.eax);
    store_ss(c, g, c.esp, 0)?;
    if equal(c) {
        return answer(c, g, 0x0019_251e);
    }
    c.eax = g.u32(OPTIONS)?;
    c.eax = sx16(u32::from(read16(g, at(c.eax, 0x230))?));
    c.eax = sub(c, c.eax, 0);
    if !equal(c) {
        c.eax = dec(c, c.eax);
        if !equal(c) {
            c.eax = dec(c, c.eax);
            if !equal(c) {
                return answer(c, g, 0x0019_251e);
            }
            load_ss(c, 0, g.u32(FASTEST)?);
            store_ss(c, g, c.esp, 0)?;
            return answer(c, g, 0x0019_250a);
        }
    } else {
        load_ss(c, 0, g.u32(HALF)?);
    }
    store_ss(c, g, c.esp, 0)?;
    answer(c, g, 0x0019_251e)
}
