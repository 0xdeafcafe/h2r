//! Screen effects, a stored weapon and deleted objects.

use ir::SseOp;
use runtime::{CpuAbi, Guest};

use super::ops::*;
use super::{Fault, OBJECTS, PLAYERS, RECORD, Step, TAGS};

/// Where a screen effect's parameters live: the fade floats, the two words and
/// the colour, in the order the routine loads them.
struct Screen {
    first: u32,
    kind: u32,
    second: u32,
    third: u32,
    fourth: u32,
    fifth: u32,
    priority: u32,
    last: u32,
}

const OVER_SHIELD: Screen = Screen {
    first: 0x47_ff6c,
    kind: 0x55_e750,
    second: 0x47_ff78,
    third: 0x55_e74c,
    fourth: 0x47_ff74,
    fifth: 0x55_e748,
    priority: 0x47_ff7c,
    last: 0x47_ff70,
};

const ACTIVE_CAMO: Screen = Screen {
    first: 0x47_ff58,
    kind: 0x55_e744,
    second: 0x47_ff64,
    third: 0x55_e740,
    fourth: 0x47_ff60,
    fifth: 0x47_ff5c,
    priority: 0x47_ff68,
    last: 0x55_e73c,
};

/// `0x14ea20`: starts the over-shield screen effect for the player at EAX.
pub(super) fn over_shield(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    screen(pc, c, m, &OVER_SHIELD, 0x14_eb0b)
}

/// `0x14eb10`: starts the active camouflage screen effect.
pub(super) fn active_camo(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    screen(pc, c, m, &ACTIVE_CAMO, 0x14_ebfb)
}

fn screen(pc: u32, c: &mut CpuAbi, m: &mut Guest, s: &Screen, done: u32) -> Step {
    if pc == done {
        return effect_done(c, m);
    }
    if !effect_user(c, m)? {
        return effect_done(c, m);
    }
    load_ss(c, m, 0, s.first)?;
    let kind = get16(m, s.kind, 0)?;
    low16(&mut c.ecx, kind.into());
    c.edx = logic(c, 0);
    for offset in [2, 6, 0xa, 0xe] {
        put(m, c.esp, offset, c.edx)?;
    }
    store_ss(c, m, 0, at(c.esp, 4))?;
    load_ss(c, m, 0, s.second)?;
    put(m, c.esp, 0x12, c.edx)?;
    store_ss(c, m, 0, at(c.esp, 0xc))?;
    load_ss(c, m, 0, s.third)?;
    put(m, c.esp, 0x16, c.edx)?;
    put(m, c.esp, 0x1a, c.edx)?;
    store_ss(c, m, 0, at(c.esp, 0x10))?;
    load_ss(c, m, 0, s.fourth)?;
    store_ss(c, m, 0, at(c.esp, 0x14))?;
    load_ss(c, m, 0, s.fifth)?;
    c.eax = sx16(c.eax as u16);
    cmp(c, c.eax, u32::MAX);
    put16(m, c.esp, 0x1e, c.edx)?;
    let priority = get16(m, s.priority, 0)?;
    low16(&mut c.edx, priority.into());
    store_ss(c, m, 0, at(c.esp, 0x18))?;
    load_ss(c, m, 0, s.last)?;
    put16(m, c.esp, 8, c.ecx)?;
    put16(m, c.esp, 0, c.edx)?;
    put16(m, c.esp, 2, 2)?;
    store_ss(c, m, 0, at(c.esp, 0x1c))?;
    if c.eax == u32::MAX {
        return effect_done(c, m);
    }
    start_effect(c, m, done)
}

/// Opens the frame and leaves the player's user in AX; false with none.
fn effect_user(c: &mut CpuAbi, m: &mut Guest) -> Fault<bool> {
    c.esp = sub(c, c.esp, 0x20);
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        return Ok(false);
    }
    c.ecx = m.u32(PLAYERS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = imul(c, c.eax, RECORD);
    c.eax = add(c, c.eax, c.edx);
    let user = get16(m, c.eax, 0x28)?;
    low16(&mut c.eax, user.into());
    cmp16(c, user.into(), 0xffff);
    Ok(user != 0xffff)
}

fn start_effect(c: &mut CpuAbi, m: &mut Guest, done: u32) -> Step {
    c.ecx = m.u32(0x51_0c5c)?;
    c.eax = c.eax.wrapping_mul(5);
    c.eax = shl(c, c.eax, 5);
    c.eax = at(c.eax, c.ecx).wrapping_add(0x30);
    push(c, m, 0x3f80_0000)?;
    c.ecx = at(c.esp, 4);
    m.call(c, 0x15_4d70, done)
}

fn effect_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 0x20);
    m.ret(c, 0)
}

/// `0x14ec00`: starts the health pack screen effect.
pub(super) fn health_pack(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x14_ecd1 || !effect_user(c, m)? {
        return effect_done(c, m);
    }
    load_ss(c, m, 0, 0x45_dc0c)?;
    c.edx = logic(c, 0);
    for offset in [2, 6, 0xa, 0xe, 0x12] {
        put(m, c.esp, offset, c.edx)?;
    }
    store_ss(c, m, 0, at(c.esp, 4))?;
    load_ss(c, m, 0, 0x45_dbbc)?;
    put(m, c.esp, 0x16, c.edx)?;
    put(m, c.esp, 0x1a, c.edx)?;
    store_ss(c, m, 0, at(c.esp, 0xc))?;
    load_ss(c, m, 0, 0x45_dbc0)?;
    c.eax = sx16(c.eax as u16);
    cmp(c, c.eax, u32::MAX);
    store_ss(c, m, 0, at(c.esp, 0x10))?;
    load_ss(c, m, 0, 0x45_de48)?;
    put16(m, c.esp, 0x1e, c.edx)?;
    put16(m, c.esp, 8, 1)?;
    put16(m, c.esp, 0, 6)?;
    put16(m, c.esp, 2, 2)?;
    store_ss(c, m, 0, at(c.esp, 0x14))?;
    store_ss(c, m, 0, at(c.esp, 0x18))?;
    store_ss(c, m, 0, at(c.esp, 0x1c))?;
    if c.eax == u32::MAX {
        return effect_done(c, m);
    }
    start_effect(c, m, 0x14_ecd1)
}

/// `0x152580`: describes, at EBX, the weapon carried over from the unit at EAX.
pub(super) fn store_weapon(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = get(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.edx = get(m, c.edx, c.eax.wrapping_mul(4).wrapping_add(8))?;
    c.eax = m.u32(c.edx)?;
    c.esp = sub(c, c.esp, 8);
    c.eax = logic(c, c.eax & 0xffff);
    push(c, m, c.esi)?;
    c.eax = shl(c, c.eax, 4);
    push(c, m, c.edi)?;
    c.edi = m.u32(TAGS)?;
    c.ecx = get(m, at(c.eax, c.edi), 8)?;
    weapon_kind(c, m)?;
    load_ss(c, m, 0, 0x45_dbc0)?;
    put16(m, c.ebx, 0, c.eax)?;
    let used = get(m, c.edx, 0x184)?;
    sse(c, 0x15_2604, SseOp::SubSs, 0, used)?;
    let scale = m.u32(0x44_5420)?;
    sse(c, 0x15_260c, SseOp::MulSs, 0, scale)?;
    let value = at(c.esp, 8);
    store_ss(c, m, 0, value)?;
    x87(c, m, 0x15_261a, &[0xd9, 0x44, 0x24, 0x08], value)?;
    let whole = at(c.esp, 0xc);
    x87(c, m, 0x15_261e, &[0xdb, 0x5c, 0x24, 0x0c], whole)?;
    let percent = get16(m, c.esp, 0xc)?;
    low16(&mut c.eax, percent.into());
    put16(m, c.ebx, 6, c.eax)?;
    c.eax = get(m, c.ecx, 0x2c0)?;
    logic(c, c.eax);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    if c.eax as i32 > 0 {
        let loaded = get16(m, c.edx, 0x22a)?;
        low16(&mut c.ecx, loaded.into());
        put16(m, c.ebx, 2, c.ecx)?;
        let reserve = get16(m, c.edx, 0x22c)?;
        low16(&mut c.edx, reserve.into());
        put16(m, c.ebx, 4, c.edx)?;
    }
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// The weapon's kind into EAX: its first trigger's, else the definition's own.
fn weapon_kind(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = get(m, c.ecx, 0x2d0)?;
    logic(c, c.eax);
    if c.eax as i32 > 0 {
        c.esi = get(m, c.ecx, 0x2d4)?;
        c.eax = get(m, c.esi, 0x90)?;
        cmp(c, c.eax, u32::MAX);
        let mut read = true;
        if c.eax != u32::MAX {
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = shl(c, c.eax, 4);
            c.eax = get(m, at(c.eax, c.edi), 8)?;
            c.eax = get8(m, c.eax, 0x128)?.into();
        } else {
            let other = get(m, c.esi, 0x98)?;
            cmp(c, other, u32::MAX);
            if other == u32::MAX {
                read = false;
            } else {
                c.eax = get8(m, c.esi, 0x88)?.into();
            }
        }
        if read {
            logic(c, c.eax);
            if c.eax != 0 {
                return Ok(());
            }
        }
    }
    c.eax = get8(m, c.ecx, 0x1fc)?.into();
    Ok(())
}

/// The four per-user controls, each naming the object it holds.
const HELD: [u32; 4] = [0x58, 0xec, 0x180, 0x214];

/// `0x187a60`: forgets the deleted object in EDX.
pub(super) fn deleted_object(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(0x4e_d284)?;
    c.xmm[0] = [0; 16];
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = get(m, c.eax, HELD[0])?;
    c.ecx = logic(c, u32::MAX);
    c.esi = logic(c, 0);
    for (user, base) in HELD.into_iter().enumerate() {
        let held = if user == 0 {
            c.edi
        } else {
            get(m, c.eax, base)?
        };
        cmp(c, held, c.edx);
        if held != c.edx {
            continue;
        }
        store_ss(c, m, 0, at(c.eax, base + 0x1c))?;
        store_ss(c, m, 0, at(c.eax, base + 0x20))?;
        for offset in [0, 4, 8] {
            put(m, c.eax, base + offset, c.ecx)?;
        }
        put16(m, c.eax, base + 0x18, c.esi)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}
