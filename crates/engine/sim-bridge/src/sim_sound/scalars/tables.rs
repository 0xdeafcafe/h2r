//! Label tables, the deterministic draw and the impact loop's flag byte.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

/// `0x1914f0(ecx = DSP effect label) -> eax`: its speaker, else -1.
pub(super) fn speaker_index(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = u32::MAX;
    let label = c.ecx;
    sub_flags(c, label, 0x1600_013d, 32);
    let found = if (label as i32) > 0x1600_013d {
        c.ecx = label.wrapping_sub(0x1600_013e);
        sub_flags(c, label, 0x1600_013e, 32);
        if c.ecx == 0 {
            Some(0x1d)
        } else {
            let before = c.ecx;
            // `dec` keeps the CF of the `sub`.
            let carry = c.eflags & 1;
            c.ecx = before.wrapping_sub(1);
            sub_flags(c, before, 1, 32);
            c.eflags = (c.eflags & !1) | carry;
            (c.ecx == 0).then_some(0x1e)
        }
    } else if label == 0x1600_013d {
        Some(0x1c)
    } else {
        let mut found = None;
        for (name, index) in [(0x1300_012d, 0xd), (0x1400_0135, 0xe), (0x1600_013c, 0x1b)] {
            sub_flags(c, label, name, 32);
            if label == name {
                found = Some(index);
                break;
            }
        }
        found
    };
    if let Some(index) = found {
        c.eax = index;
    }
    m.ret(c, 0)
}

/// `0x191660(ecx = effect label, edx = speaker or -1) -> eax`: DSP flags.
pub(super) fn effect_dsp_flags(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = 0;
    logic_flags(c, 0);
    let (label, speaker) = (c.ecx, c.edx);
    sub_flags(c, speaker, u32::MAX, 32);
    if speaker == u32::MAX {
        for (name, flags) in [
            (0x1100_0138, 0xf0),
            (0x1700_0137, 0xc0),
            (0x1800_0136, 0x30),
            (0x1300_012d, 2),
        ] {
            sub_flags(c, label, name, 32);
            if label == name {
                c.eax = flags;
                break;
            }
        }
    } else {
        sub_flags(c, label, 0x1100_0138, 32);
        if label == 0x1100_0138 {
            sub_flags(c, speaker, 3, 32);
            if speaker <= 3 {
                // The jump table at 0x1916cc.
                c.eax = 0x10 << speaker;
            }
        }
    }
    m.ret(c, 0)
}

/// `0x20b100(ecx = min, max) -> eax`: one step of the deterministic
/// generator at `[[0x4e7408] + 4]`, scaled into the range.
pub(super) fn deterministic_random_range(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.edx = m.u32(0x004e_7408)?;
    let seed = c.edx.wrapping_add(4);
    c.eax = m.u32(seed)?.wrapping_mul(0x0019_660d);
    let saved = c.esi;
    push(c, m, saved)?;
    let max = sx16(m, c.esp.wrapping_add(8))?;
    c.eax = c.eax.wrapping_add(0x3c6e_f35f);
    m.set_u32(seed, c.eax)?;
    c.edx = c.ecx as u16 as i16 as u32;
    let span = max.wrapping_sub(c.edx);
    c.eax >>= 16;
    let product = span.wrapping_mul(c.eax) >> 16;
    add_flags(c, product, c.ecx);
    c.eax = product.wrapping_add(c.ecx) as u16 as i16 as u32;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

/// The row of the impact loop `eax` names, in the pool at `[0x4ed28c]`:
/// `ecx` takes the pool and `edx` its rows.
fn impact_loop_rows(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(0x004e_d28c)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    Ok(())
}

/// `and eax, 0xffff; lea eax, [eax + 2*eax]`.
fn impact_loop_index(c: &mut CpuAbi) {
    let index = c.eax & 0xffff;
    logic_flags(c, index);
    c.eax = index * 3;
}

/// The address of the row's flag byte.
fn impact_loop_flag(c: &CpuAbi) -> u32 {
    c.edx.wrapping_add(c.eax.wrapping_mul(8)).wrapping_add(4)
}

/// `0x18a5e0(eax = loop)`: sets bit 1.
pub(super) fn impact_loop_stop(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    impact_loop_rows(c, m)?;
    impact_loop_index(c);
    let at = impact_loop_flag(c);
    let flags = m.u8(at)? | 2;
    m.set_u8(at, flags)?;
    logic_flags8(c, flags);
    c.eax = at;
    m.ret(c, 0)
}

/// `0x18a720(eax = loop, alternate)`: sets or clears bit 4.
pub(super) fn impact_loop_set_alternate(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    impact_loop_rows(c, m)?;
    let alternate = m.u8(c.esp.wrapping_add(4))?;
    c.ecx = (c.ecx & !0xff) | u32::from(alternate);
    impact_loop_index(c);
    logic_flags8(c, alternate);
    c.eax = impact_loop_flag(c);
    let old = m.u8(c.eax)?;
    let flags = if alternate != 0 { old | 0x10 } else { old & !0x10 };
    m.set_u8(c.eax, flags)?;
    logic_flags8(c, flags);
    m.ret(c, 4)
}
