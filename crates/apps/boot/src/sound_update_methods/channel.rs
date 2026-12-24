//! The DirectSound driver's voice setup and its listener and environment.

use super::fx::*;
use super::{Out, call, ret};
use crate::callback_abi::{imul, pop, push};
use engine::sim_native::{logic_flags, sub_flags};
use ir::SseOp::{Comiss, Ucomiss};
use runtime::{CpuAbi, Guest};

const DRIVER: u32 = 0x0051_ebe4;
const ONE: u32 = 0x0045_dbc0;
/// `FLT_MAX`, the voices' distance limits.
const FAR: u32 = 0x7f7f_ffff;
const SILENT: u32 = 0xffff_e700;
const MUTED: u32 = 0xffff_d8f0;
/// The CRT's `_ftol2`.
const FTOL: u32 = 0x0032_2b0c;

/// Create voice `EAX`'s 3D submix and set its five properties.
pub(super) fn voice_initialize(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x22_0a70 => {
            sub_esp(c, 0x48);
            c.ecx = m.u32(DRIVER)?;
            c.eax = imul(c, c.eax, 0x3c);
            for register in [c.ebx, c.esi, c.edi] {
                push(c, m, register)?;
            }
            c.edi = at(c.eax, c.ecx).wrapping_add(0x1a18);
            c.ecx = m.u32(at(c.ecx, 0x2ab0))?;
            c.eax = zero(c);
            store(c, m, 0x14, c.eax)?;
            store(c, m, 0x18, c.eax)?;
            c.ebx = zero(c);
            push(c, m, c.ebx)?;
            store(c, m, 0x20, c.eax)?;
            c.esi = at(c.edi, 0x34);
            push(c, m, c.esi)?;
            c.edx = at(c.esp, 0x1c);
            store(c, m, 0x28, c.eax)?;
            push(c, m, c.edx)?;
            store(c, m, 0x30, c.eax)?;
            push(c, m, c.ecx)?;
            store(c, m, 0x38, c.eax)?;
            store(c, m, 0x24, 0x18)?;
            store(c, m, 0x28, 0x2010)?;
            return call(c, m, 0x37_d4be, 0x22_0ac8);
        }
        0x22_0ac8 => {
            logic_flags(c, c.eax);
            if (c.eax as i32) < 0 {
                m.set_u32(at(c.edi, 0x38), c.ebx)?;
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.eax = low8(c.eax, c.ebx as u8);
                return voice_leave(c, m);
            }
            c.edx = m.u32(c.esi)?;
            c.ecx = at(c.esp, 0xc);
            push(c, m, c.ecx)?;
            c.eax = at(c.esp, 0x30);
            push(c, m, c.edx)?;
            // Five bins, each with no volume.
            for (offset, value) in [
                (0x34, 6),
                (0x38, c.ebx),
                (0x3c, 8),
                (0x40, c.ebx),
                (0x44, 7),
                (0x48, c.ebx),
                (0x4c, 9),
                (0x50, c.ebx),
                (0x54, 0xa),
                (0x58, c.ebx),
                (0x14, 5),
                (0x18, c.eax),
            ] {
                store(c, m, offset, value)?;
            }
            return call(c, m, 0x37_c5e4, 0x22_0b29);
        }
        0x22_0b29 => {
            c.eax = m.u32(c.esi)?;
            push(c, m, 1)?;
            push(c, m, FAR)?;
            push(c, m, c.eax)?;
            m.set_u32(c.edi, 0x1f)?;
            return call(c, m, 0x37_c620, 0x22_0b3e);
        }
        0x22_0b3e => {
            c.ecx = m.u32(c.esi)?;
            push(c, m, 1)?;
            push(c, m, FAR)?;
            push(c, m, c.ecx)?;
            return call(c, m, 0x37_c644, 0x22_0b4d);
        }
        0x22_0b4d => {
            c.edx = m.u32(c.esi)?;
            push(c, m, 1)?;
            push(c, m, c.ebx)?;
            push(c, m, c.edx)?;
            return call(c, m, 0x37_c6c1, 0x22_0b58);
        }
        0x22_0b58 => {
            c.eax = m.u32(c.esi)?;
            push(c, m, 1)?;
            push(c, m, c.ebx)?;
            push(c, m, c.eax)?;
            return call(c, m, 0x37_c69d, 0x22_0b63);
        }
        0x22_0b63 => {
            c.ecx = m.u32(c.esi)?;
            push(c, m, 1)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ecx)?;
            return call(c, m, 0x37_c600, 0x22_0b6e);
        }
        _ => {}
    }
    m.set_u32(at(c.edi, 0x38), c.ebx)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = low8(c.eax, 1);
    voice_leave(c, m)
}

fn voice_leave(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ebx = pop(c, m)?;
    add_esp(c, 0x48);
    ret(c, m, 0)
}

/// Keep the environment at `EAX`, clamped, and publish it in millibels.
pub(super) fn environment(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x22_0fd0 => {
            push(c, m, c.ecx)?;
            xorps(c, 0);
            let first = m.u32(c.eax)?;
            compare(c, 0x22_0fd4, Comiss, 0, first)?;
            load(c, m, 1, ONE)?;
            if above(c) {
                movaps(c, 3, 0);
            } else {
                load(c, m, 2, c.eax)?;
                compare(c, 0x22_0fea, Comiss, 2, low(c, 1))?;
                movaps(c, 3, 1);
                if !above(c) {
                    movaps(c, 3, 2);
                }
            }
            push(c, m, c.esi)?;
            c.esi = m.u32(DRIVER)?;
            save(c, m, 3, at(c.esi, 0x2abc))?;
            for (offset, pcs, target) in [
                (4, [0x22_1004, 0x22_1014], 0x2ac0),
                (8, [0x22_1029, 0x22_1039], 0x2ac4),
            ] {
                let value = m.u32(at(c.eax, offset))?;
                compare(c, pcs[0], Comiss, 0, value)?;
                if above(c) {
                    movaps(c, 2, 0);
                } else {
                    load(c, m, 2, at(c.eax, offset))?;
                    compare(c, pcs[1], Comiss, 2, low(c, 1))?;
                    movaps(c, 2, 1);
                    if !above(c) {
                        load(c, m, 2, at(c.eax, offset))?;
                    }
                }
                save(c, m, 2, at(c.esi, target))?;
            }
            let value = m.u32(at(c.eax, 0xc))?;
            compare(c, 0x22_104e, Comiss, 0, value)?;
            if above(c) {
                movaps(c, 1, 0);
            } else {
                load(c, m, 2, at(c.eax, 0xc))?;
                compare(c, 0x22_105e, Comiss, 2, low(c, 1))?;
                if !above(c) {
                    movaps(c, 1, 2);
                }
            }
            save(c, m, 1, at(c.esi, 0x2ac8))?;
            c.ecx = m.u32(at(c.eax, 0x10))?;
            movaps(c, 1, 3);
            m.set_u32(at(c.esi, 0x2acc), c.ecx)?;
            c.edx = m.u32(at(c.eax, 0x14))?;
            compare(c, 0x22_107d, Ucomiss, 1, low(c, 0))?;
            let differs = unordered_or_unequal(c);
            m.set_u32(at(c.esi, 0x2ad0), c.edx)?;
            save(c, m, 1, at(c.esp, 4))?;
            if differs {
                millibels(
                    c,
                    m,
                    [0x22_1099, 0x22_109d, 0x22_109f, 0x22_10a1, 0x22_10a3],
                )?;
                return call(c, m, FTOL, 0x22_10ae);
            }
            c.eax = SILENT;
            second(c, m)
        }
        0x22_10ae => {
            clamp_millibels(c);
            second(c, m)
        }
        0x22_10fd => {
            clamp_millibels(c);
            third(c, m)
        }
        _ => {
            cmp(c, c.eax, SILENT);
            if (c.eax as i32) < SILENT as i32 {
                c.eax = SILENT;
            } else {
                logic_flags(c, c.eax);
                if c.eax as i32 > 0 {
                    c.eax = zero(c);
                } else {
                    cmp(c, c.eax, MUTED);
                    if (c.eax as i32) < MUTED as i32 {
                        c.eax = MUTED;
                        return publish(c, m);
                    }
                }
            }
            cap(c, m)
        }
    }
}

/// `fld [esp+4]; fldlg2; fxch; fyl2x; fmul [2000]`.
fn millibels(c: &mut CpuAbi, m: &mut Guest, pcs: [u32; 5]) -> Result<(), super::Trap> {
    fpus(c, m, &pcs)
}

/// Clamp the converted level to -6400..0.
fn clamp_millibels(c: &mut CpuAbi) {
    cmp(c, c.eax, SILENT);
    if (c.eax as i32) < SILENT as i32 {
        c.eax = SILENT;
    } else {
        logic_flags(c, c.eax);
        if c.eax as i32 > 0 {
            c.eax = zero(c);
        }
    }
    xorps(c, 0);
}

fn second(c: &mut CpuAbi, m: &mut Guest) -> Out {
    m.set_u32(0x0047_0060, c.eax)?;
    load(c, m, 1, at(c.esi, 0x2ac0))?;
    compare(c, 0x22_10d2, Ucomiss, 1, low(c, 0))?;
    let differs = unordered_or_unequal(c);
    save(c, m, 1, at(c.esp, 4))?;
    if differs {
        millibels(
            c,
            m,
            [0x22_10e8, 0x22_10ec, 0x22_10ee, 0x22_10f0, 0x22_10f2],
        )?;
        return call(c, m, FTOL, 0x22_10fd);
    }
    c.eax = SILENT;
    third(c, m)
}

fn third(c: &mut CpuAbi, m: &mut Guest) -> Out {
    load(c, m, 1, 0x0045_dc20)?;
    m.set_u32(0x0047_0064, c.eax)?;
    save(c, m, 0, 0x0047_0070)?;
    save(c, m, 0, 0x0047_0078)?;
    save(c, m, 1, 0x0047_0080)?;
    load(c, m, 1, at(c.esi, 0x2ac4))?;
    compare(c, 0x22_1141, Ucomiss, 1, low(c, 0))?;
    let differs = unordered_or_unequal(c);
    save(c, m, 1, at(c.esp, 4))?;
    if differs {
        millibels(
            c,
            m,
            [0x22_1150, 0x22_1154, 0x22_1156, 0x22_1158, 0x22_115a],
        )?;
        return call(c, m, FTOL, 0x22_1165);
    }
    c.eax = SILENT;
    cap(c, m)
}

/// `0x221187`: drop a positive level to zero.
fn cap(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = zero(c);
    logic_flags(c, c.eax);
    c.ecx = u32::from(c.eax as i32 > 0);
    c.ecx = dec(c, c.ecx);
    c.eax = logic(c, c.eax & c.ecx);
    publish(c, m)
}

/// `0x221191`: publish the reflections level and ask each stream to reapply.
fn publish(c: &mut CpuAbi, m: &mut Guest) -> Out {
    m.set_u32(0x0047_0068, c.eax)?;
    m.set_u32(0x0047_006c, c.eax)?;
    c.edx = m.u32(at(c.esi, 0x2acc))?;
    m.set_u32(0x0047_0084, c.edx)?;
    load(c, m, 0, at(c.esi, 0x2ad0))?;
    c.ecx = zero(c);
    save(c, m, 0, 0x0047_0088)?;
    let count = m.u16(at(c.esi, 6))?;
    sub_flags(c, count.into(), c.ecx & 0xffff, 16);
    if count as i16 > 0 {
        c.eax = at(c.esi, 0x1a1c);
        loop {
            byte_op(c, m, c.eax, |v| v & 0xfd)?;
            c.edx = sx16(m.u16(at(c.esi, 6))?);
            c.ecx = inc(c, c.ecx);
            c.eax = add(c, c.eax, 0x3c);
            cmp(c, c.ecx, c.edx);
            if c.ecx as i32 >= c.edx as i32 {
                break;
            }
        }
    }
    m.set_u8(0x0047_005c, 1)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    ret(c, m, 0)
}

/// Send the listener's changed position, orientation and each listener's
/// environment to DirectSound.
pub(super) fn listener(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Out {
    match pc {
        0x22_0790 => {
            c.eax = m.u32(DRIVER)?;
            c.ecx = low8(c.ecx, m.u8(c.eax)?);
            sub_esp(c, 0x18);
            let ready = test8(c, c.ecx as u8);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0x28)?;
            push(c, m, c.edi)?;
            if !ready {
                c.ecx = m.u32(at(c.esi, 4))?;
                c.edx = m.u32(at(c.esi, 8))?;
                push(c, m, 1)?;
                push(c, m, c.ecx)?;
                c.ecx = m.u32(c.esi)?;
                push(c, m, c.edx)?;
                c.edx = m.u32(at(c.eax, 0x2ab0))?;
                push(c, m, c.ecx)?;
                push(c, m, c.edx)?;
                return call(c, m, 0x37_d598, 0x22_07bf);
            }
            position(c, m)
        }
        0x22_07bf => {
            c.eax = m.u32(DRIVER)?;
            c.edx = c.esi;
            c.edi = m.u32(c.edx)?;
            c.ecx = at(c.eax, 0x2918);
            m.set_u32(c.ecx, c.edi)?;
            c.edi = m.u32(at(c.edx, 4))?;
            m.set_u32(at(c.ecx, 4), c.edi)?;
            c.edx = m.u32(at(c.edx, 8))?;
            m.set_u32(at(c.ecx, 8), c.edx)?;
            position(c, m)
        }
        _ => {
            c.edx = m.u32(at(c.esi, 0xc))?;
            c.eax = m.u32(DRIVER)?;
            c.ecx = at(c.eax, 0x2924);
            m.set_u32(c.ecx, c.edx)?;
            for offset in [0x10, 0x14] {
                c.edx = m.u32(at(c.esi, offset))?;
                m.set_u32(at(c.ecx, offset - 0xc), c.edx)?;
            }
            c.edx = m.u32(at(c.esi, 0x18))?;
            c.ecx = at(c.eax, 0x2930);
            m.set_u32(c.ecx, c.edx)?;
            for offset in [0x1c, 0x20] {
                c.edx = m.u32(at(c.esi, offset))?;
                m.set_u32(at(c.ecx, offset - 0x18), c.edx)?;
            }
            listeners(c, m)
        }
    }
}

/// `0x2207dc`: resend the orientation when any component moved.
fn position(c: &mut CpuAbi, m: &mut Guest) -> Out {
    let mut unmoved = true;
    for block in [
        0x22_07dc, 0x22_07f3, 0x22_080a, 0x22_0821, 0x22_0838, 0x22_084f,
    ] {
        fpus(
            c,
            m,
            &[
                block,
                block + 3,
                block + 9,
                block + 0xb,
                block + 0x11,
                block + 0x13,
            ],
        )?;
        // `jbe`: the component moved by at least the tolerance.
        if !above(c) {
            unmoved = false;
            break;
        }
    }
    if unmoved {
        let ready = m.u8(c.eax)?;
        cmp8(c, ready, 0);
        if ready != 0 {
            return listeners(c, m);
        }
    }
    c.ecx = m.u32(at(c.esi, 0x1c))?;
    c.edx = m.u32(at(c.esi, 0x20))?;
    c.eax = m.u32(at(c.eax, 0x2ab0))?;
    push(c, m, 1)?;
    push(c, m, c.ecx)?;
    c.ecx = m.u32(at(c.esi, 0x18))?;
    push(c, m, c.edx)?;
    c.edx = m.u32(at(c.esi, 0x10))?;
    push(c, m, c.ecx)?;
    c.ecx = m.u32(at(c.esi, 0x14))?;
    push(c, m, c.edx)?;
    c.edx = m.u32(at(c.esi, 0xc))?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    call(c, m, 0x37_d54e, 0x22_0891)
}

/// `0x2208c4`: copy each listener's changed environment, then silence the rest.
fn listeners(c: &mut CpuAbi, m: &mut Guest) -> Out {
    c.ecx = m.u32(at(c.esi, 0x30))?;
    cmp(c, c.ecx, 2);
    if c.ecx as i32 >= 2 {
        c.ecx = 2;
    }
    c.edx = zero(c);
    logic_flags(c, c.ecx);
    store(c, m, 0x20, c.ecx)?;
    if c.ecx as i32 > 0 {
        c.ecx = at(c.eax, 0x29e0);
        store(c, m, 0x1c, c.ecx)?;
        c.ecx = at(c.eax, 0x29e8);
        c.edi = at(c.eax, 0x2950);
        store(c, m, 0x14, c.edx)?;
        store(c, m, 0x10, c.ecx)?;
        store(c, m, 0x18, c.edi)?;
        loop {
            given_listener(c, m)?;
            if c.edx as i32 >= c.ecx as i32 {
                break;
            }
            c.esi = stack(c, m, 0x2c)?;
        }
    }
    cmp(c, c.ecx, 2);
    c.edx = c.ecx;
    if (c.ecx as i32) < 2 {
        xorps(c, 0);
        c.esi = at(c.eax, c.ecx.wrapping_mul(4)).wrapping_add(0x29e0);
        c.ecx = c.ecx.wrapping_mul(9);
        store(c, m, 0x2c, c.esi)?;
        c.ebp = at(c.eax, c.ecx.wrapping_mul(8)).wrapping_add(0x2950);
        loop {
            silent_listener(c, m)?;
            if c.edx as i32 >= 2 {
                break;
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    add_esp(c, 0x18);
    ret(c, m, 4)
}

/// `0x220910`.
fn given_listener(c: &mut CpuAbi, m: &mut Guest) -> Result<(), super::Trap> {
    c.ebp = m.u32(at(c.esi, 0x34))?;
    c.ecx = stack(c, m, 0x14)?;
    c.esi = m.u32(at(c.ebp, c.ecx))?;
    c.ebp = add(c, c.ebp, c.ecx);
    c.ecx = 0x12;
    c.ebx = zero(c);
    compare_dwords(c, m)?;
    store(c, m, 0x24, c.ebp)?;
    let mut changed = c.eflags & ZF == 0;
    if !changed {
        let ready = m.u8(c.eax)?;
        cmp8(c, ready, 0);
        changed = ready == 0;
    }
    if changed {
        c.esi = m.u32(c.ebp)?;
        c.edi = stack(c, m, 0x18)?;
        c.ecx = 0x12;
        copy(c, m)?;
        m.set_u8(at(c.eax, c.edx).wrapping_add(0x2a08), 1)?;
    }
    c.esi = stack(c, m, 0x10)?;
    c.ebp = add(c, c.ebp, 4);
    c.ecx = 4;
    c.edi = c.ebp;
    c.ebx = zero(c);
    compare_dwords(c, m)?;
    let mut changed = c.eflags & ZF == 0;
    if !changed {
        let ready = m.u8(c.eax)?;
        cmp8(c, ready, 0);
        changed = ready == 0;
    }
    if changed {
        c.esi = m.u32(c.ebp)?;
        c.ecx = stack(c, m, 0x10)?;
        m.set_u32(c.ecx, c.esi)?;
        for offset in [4, 8, 0xc] {
            c.esi = m.u32(at(c.ebp, offset))?;
            m.set_u32(at(c.ecx, offset), c.esi)?;
        }
        m.set_u8(at(c.eax, c.edx).wrapping_add(0x2a0a), 1)?;
    }
    c.ecx = stack(c, m, 0x1c)?;
    fpu(c, m, 0x22_0987)?;
    c.esi = stack(c, m, 0x24)?;
    fpus(
        c,
        m,
        &[0x22_098d, 0x22_0990, 0x22_0992, 0x22_0998, 0x22_099a],
    )?;
    let mut changed = !above(c);
    if !changed {
        let ready = m.u8(c.eax)?;
        cmp8(c, ready, 0);
        changed = ready == 0;
    }
    if changed {
        c.esi = m.u32(at(c.esi, 0x14))?;
        m.set_u32(c.ecx, c.esi)?;
        m.set_u8(at(c.eax, c.edx).wrapping_add(0x2a0a), 1)?;
    }
    c.edi = stack(c, m, 0x18)?;
    c.ebx = stack(c, m, 0x10)?;
    c.ecx = add(c, c.ecx, 4);
    store(c, m, 0x1c, c.ecx)?;
    let offset = stack(c, m, 0x14)?;
    store(c, m, 0x14, offset.wrapping_add(0x18))?;
    add(c, offset, 0x18);
    c.ecx = stack(c, m, 0x20)?;
    c.edx = inc(c, c.edx);
    c.edi = add(c, c.edi, 0x48);
    c.ebx = add(c, c.ebx, 0x10);
    cmp(c, c.edx, c.ecx);
    store(c, m, 0x18, c.edi)?;
    store(c, m, 0x10, c.ebx)?;
    Ok(())
}

/// `0x220a00`: give an unused listener the default environment and no level.
fn silent_listener(c: &mut CpuAbi, m: &mut Guest) -> Result<(), super::Trap> {
    const DEFAULT: u32 = 0x0044_a2a0;
    c.ecx = 0x12;
    c.edi = c.ebp;
    c.esi = DEFAULT;
    c.ebx = zero(c);
    compare_dwords(c, m)?;
    let mut changed = c.eflags & ZF == 0;
    if !changed {
        let ready = m.u8(c.eax)?;
        cmp8(c, ready, 0);
        changed = ready == 0;
    }
    if changed {
        c.ecx = 0x12;
        c.esi = DEFAULT;
        c.edi = c.ebp;
        copy(c, m)?;
        m.set_u8(at(c.eax, c.edx).wrapping_add(0x2a08), 1)?;
    }
    c.ecx = stack(c, m, 0x2c)?;
    fpus(
        c,
        m,
        &[0x22_0a31, 0x22_0a33, 0x22_0a35, 0x22_0a3b, 0x22_0a3d],
    )?;
    let mut changed = !above(c);
    if !changed {
        let ready = m.u8(c.eax)?;
        cmp8(c, ready, 0);
        changed = ready == 0;
    }
    if changed {
        save(c, m, 0, c.ecx)?;
        m.set_u8(at(c.eax, c.edx).wrapping_add(0x2a0a), 1)?;
    }
    c.edx = inc(c, c.edx);
    c.ecx = add(c, c.ecx, 4);
    c.ebp = add(c, c.ebp, 0x48);
    cmp(c, c.edx, 2);
    store(c, m, 0x2c, c.ecx).map_err(Into::into)
}
