//! Attachments to their owners, listener tests and the fade-in at game
//! start.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

const TAGS: u32 = 0x004e_3b44;
const GESTALT: u32 = 0x0051_ebd4;
const OBJECTS: u32 = 0x004e_0300;
const LOOPING: u32 = 0x004e_d28c;
const SOUND_GLOBALS: u32 = 0x004e_6380;
const STRUCTURE: u32 = 0x004e_0348;
/// One bit per cluster some listener can hear.
const AUDIBLE_CLUSTERS: u32 = 0x0054_e8a0;

/// `0x188850()`: forgets the looping sounds.
pub(super) fn dispose(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = m.u32(LOOPING)?;
    logic_flags(c, c.eax);
    if c.eax != 0 {
        m.set_u32(LOOPING, 0)?;
    }
    m.ret(c, 0)
}

/// The body of `0x189010(ecx = object, edx = sound tag) -> al`: whether the
/// sound follows its owner.
fn follows_owner(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    set_al(c, 0);
    sub_flags(c, c.edx, u32::MAX, 32);
    if c.edx == u32::MAX {
        return Ok(());
    }
    let saved = c.ebx;
    push(c, m, saved)?;
    c.edx &= 0xffff;
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(TAGS)?;
    c.edx <<= 4;
    c.edx = m.u32(c.edx.wrapping_add(c.esi).wrapping_add(8))?;
    let wanted = m.u8(c.edx)? & 0x40;
    logic8(c, wanted);
    if wanted != 0 {
        sub_flags(c, c.ecx, u32::MAX, 32);
        if c.ecx != u32::MAX {
            c.edx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.edx.wrapping_add(0x44))?;
            c.ecx = (c.ecx & 0xffff).wrapping_mul(3);
            set_cl(c, m.u8(c.edx.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(3))?);
            c.ebx = 1_u32.wrapping_shl(c.ecx);
            logic8(c, c.ebx as u8 & 4);
            if c.ebx & 4 != 0 {
                set_al(c, 1);
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(())
}

/// `0x189010`.
pub(super) fn link_to_owner(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    follows_owner(c, m)?;
    m.ret(c, 0)
}

/// `0x1892a0(esi = out, ecx = position, eax = forward, dx = node, tag,
/// object)`: an impulse sound's attachment.
pub(super) fn initialize_attachment_data(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.ebx;
    push(c, m, saved)?;
    let saved = c.ebp;
    push(c, m, saved)?;
    let out = c.esi;
    let at = |offset: u32| out.wrapping_add(offset);
    c.ebp = m.u32(c.ecx)?;
    c.ebx = at(4);
    m.set_u32(c.ebx, c.ebp)?;
    c.ebp = m.u32(c.ecx.wrapping_add(4))?;
    m.set_u32(c.ebx.wrapping_add(4), c.ebp)?;
    c.ecx = m.u32(c.ecx.wrapping_add(8))?;
    m.set_u32(c.ebx.wrapping_add(8), c.ecx)?;
    c.ebx = m.u32(c.eax)?;
    c.ecx = at(0x10);
    m.set_u32(c.ecx, c.ebx)?;
    c.ebx = m.u32(c.eax.wrapping_add(4))?;
    m.set_u32(c.ecx.wrapping_add(4), c.ebx)?;
    c.eax = m.u32(c.eax.wrapping_add(8))?;
    m.set_u32(c.ecx.wrapping_add(8), c.eax)?;
    set_cl(c, if c.edx as u16 == 0xffff { 0 } else { 0xff });
    let saved = c.edi;
    push(c, m, saved)?;
    c.edi = m.u32(c.esp.wrapping_add(0x14))?;
    m.set_u32(at(0x24), u32::MAX)?;
    c.ecx &= c.edx;
    sub_flags(c, c.edi, u32::MAX, 32);
    m.set_u8(out, c.ecx as u8)?;
    'owner: {
        if c.edi == u32::MAX {
            break 'owner;
        }
        c.edx = m.u32(c.esp.wrapping_add(0x10))?;
        c.ecx = c.edi;
        push(c, m, 0x0018_92f1)?;
        follows_owner(c, m)?;
        c.esp = c.esp.wrapping_add(4);
        logic8(c, c.eax as u8);
        if c.eax as u8 == 0 {
            break 'owner;
        }
        c.eax = m.u32(OBJECTS)?;
        c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
        c.edi &= 0xffff;
        c.edx = c.edi.wrapping_mul(3);
        c.eax = c.ecx.wrapping_add(c.edx.wrapping_mul(4));
        set_cl(c, m.u8(c.eax.wrapping_add(3))?);
        c.edx = 1_u32.wrapping_shl(c.ecx);
        logic8(c, c.edx as u8 & 4);
        if c.edx & 4 == 0 {
            break 'owner;
        }
        c.eax = m.u32(c.eax.wrapping_add(8))?;
        let flag = m.u8(c.eax.wrapping_add(0x12c))? & 1;
        logic8(c, flag);
        if flag == 0 {
            break 'owner;
        }
        c.eax = m.u32(c.eax.wrapping_add(0x154))?;
        sub_flags(c, c.eax, u32::MAX, 32);
        if c.eax != u32::MAX {
            m.set_u32(at(0x24), c.eax)?;
        }
    }
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x18c810(_, tag, definition, out) -> eax`: the output overrides of a
/// tag's playback row and of the definition.
pub(super) fn update_impulse_sound_output(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(c.esp.wrapping_add(0x10))?;
    let playback = m.u8(c.esi.wrapping_add(1))? & 1 != 0;
    c.eax = m.u32(c.esp.wrapping_add(0x14))?;
    let out = c.eax;
    let at = |offset: u32| out.wrapping_add(offset);
    'row: {
        if !playback {
            break 'row;
        }
        c.ecx = m.u32(c.esp.wrapping_add(0xc))?;
        c.edx = m.u32(TAGS)?;
        c.ecx = (c.ecx & 0xffff) << 4;
        c.ecx = m.u32(c.ecx.wrapping_add(c.edx).wrapping_add(8))?;
        c.ecx = sx16(m, c.ecx.wrapping_add(6))?;
        c.edx = m.u32(GESTALT)?;
        c.ecx = c.ecx.wrapping_mul(0x38);
        c.ecx = c.ecx.wrapping_add(m.u32(c.edx.wrapping_add(4))?);
        set_dl(c, m.u8(c.ecx.wrapping_add(0x28))?);
        c.ecx = c.ecx.wrapping_add(0x28);
        if c.edx as u8 & 7 == 0 || c.ecx == 0 {
            break 'row;
        }
        if c.edx as u8 & 1 != 0 {
            let value = m.u32(out)? | 2;
            m.set_u32(out, value)?;
        }
        c.edx = m.u32(c.ecx)? >> 1;
        if c.edx & 1 != 0 {
            c.edx = m.u32(c.ecx.wrapping_add(8))?;
            m.set_u32(at(4), c.edx)?;
        }
        c.edx = m.u32(c.ecx)? >> 2;
        if c.edx & 1 != 0 {
            let value = m.u32(out)? | 1;
            m.set_u32(out, value)?;
            c.ecx = m.u32(c.ecx.wrapping_add(0xc))?;
            m.set_u32(at(8), c.ecx)?;
        }
    }
    if m.u8(c.esi.wrapping_add(1))? & 2 != 0 {
        m.set_u32(out, 1)?;
        m.set_u32(at(8), 0)?;
        m.set_u32(at(4), 0xc280_0000)?;
        c.edx = m.u32(c.esi.wrapping_add(0x1c))?;
        m.set_u32(at(0xc), c.edx)?;
        c.ecx = m.u32(c.esi.wrapping_add(0x20))?;
        m.set_u32(at(0x10), c.ecx)?;
    }
    set_cl(c, m.u8(c.esi.wrapping_add(1))?);
    logic8(c, c.ecx as u8);
    c.eax = u32::from(c.ecx as u8 != 0);
    c.esi = pop(c, m)?;
    m.ret(c, 0x10)
}

/// `0x18c980(_, a, _, b) -> eax`: whether both name the same object.
pub(super) fn object_identifiers_are_equal(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = m.u32(c.esp.wrapping_add(8))?;
    c.ecx = m.u32(c.eax.wrapping_add(0x24))?;
    sub_flags(c, c.ecx, u32::MAX, 32);
    if c.ecx != u32::MAX {
        c.edx = m.u32(c.esp.wrapping_add(0x10))?;
        c.eax = m.u32(c.edx.wrapping_add(0x24))?;
        sub_flags(c, c.eax, u32::MAX, 32);
        if c.eax != u32::MAX {
            sub_flags(c, c.ecx, c.eax, 32);
            if c.ecx == c.eax {
                c.eax = 1;
                return m.ret(c, 0x10);
            }
        }
    }
    c.eax = 0;
    logic_flags(c, 0);
    m.ret(c, 0x10)
}

/// `0x18d670(xmm3 = radius, esi = point) -> al`: whether a listener is
/// within the radius.
pub(super) fn audible_to_any_listener(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.ecx = m.u32(SOUND_GLOBALS)?;
    set_al(c, 0);
    c.edx = 0;
    if !scalar(c, 0x0018_d67a, simd::mulss, 3, low(c, 3)) {
        return Ok(TransferAbi::fault(0));
    }
    c.ecx = c.ecx.wrapping_add(0xc0);
    let saved = c.ebx;
    push(c, m, saved)?;
    loop {
        let active = m.u8(c.ecx.wrapping_sub(0x32))?;
        c.ebx = (c.ebx & !0xff) | u32::from(active);
        if active != 0 {
            for (axis, from, pc) in [(0, 8_u32, 0x0018_d691), (1, 4, 0x0018_d69a), (2, 0, 0x0018_d6a3)] {
                load_ss(c, axis, m.u32(c.ecx.wrapping_sub(from))?);
                let point = m.u32(c.esi.wrapping_add(4 * axis as u32))?;
                if !scalar(c, pc, simd::subss, axis, point) {
                    return Ok(TransferAbi::fault(0));
                }
            }
            c.xmm[4] = c.xmm[0];
            if !scalar(c, 0x0018_d6ab, simd::mulss, 4, low(c, 0)) {
                return Ok(TransferAbi::fault(0));
            }
            c.xmm[0] = c.xmm[1];
            if !scalar(c, 0x0018_d6b2, simd::mulss, 0, low(c, 1)) {
                return Ok(TransferAbi::fault(0));
            }
            if !scalar(c, 0x0018_d6b6, simd::addss, 4, low(c, 0)) {
                return Ok(TransferAbi::fault(0));
            }
            c.xmm[0] = c.xmm[2];
            if !scalar(c, 0x0018_d6bd, simd::mulss, 0, low(c, 2)) {
                return Ok(TransferAbi::fault(0));
            }
            if !scalar(c, 0x0018_d6c1, simd::addss, 4, low(c, 0)) {
                return Ok(TransferAbi::fault(0));
            }
            let Some(flags) = comiss(c, 0x0018_d6c5, 3, low(c, 4)) else {
                return Ok(TransferAbi::fault(0));
            };
            // `jae`.
            if flags & 1 == 0 {
                set_al(c, 1);
                break;
            }
        }
        c.edx += 1;
        c.ecx = c.ecx.wrapping_add(0x48);
        sub_flags(c, c.edx, 4, 32);
        if c.edx >= 4 {
            break;
        }
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x18cb10()`: the union of the clusters each listener can hear.
pub(super) fn compute_combined_pas(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    load_ss(c, 3, m.u32(0x0045_dd5c)?);
    let saved = c.ebx;
    push(c, m, saved)?;
    c.ebx = m.u32(STRUCTURE)?;
    c.ecx = m.u32(c.ebx.wrapping_add(0x9c))?;
    c.ecx = ((c.ecx.wrapping_add(0x1f) as i32 >> 5) as u32) << 2;
    let saved = c.ebp;
    push(c, m, saved)?;
    c.edx = c.ecx;
    c.ecx >>= 2;
    let saved = c.esi;
    push(c, m, saved)?;
    let saved = c.edi;
    push(c, m, saved)?;
    c.eax = 0;
    c.edi = AUDIBLE_CLUSTERS;
    let down = c.eflags & 0x400 != 0;
    let step = |size: u32| if down { size.wrapping_neg() } else { size };
    while c.ecx != 0 {
        m.set_u32(c.edi, 0)?;
        c.edi = c.edi.wrapping_add(step(4));
        c.ecx -= 1;
    }
    c.ecx = c.edx & 3;
    while c.ecx != 0 {
        m.set_u8(c.edi, 0)?;
        c.edi = c.edi.wrapping_add(step(1));
        c.ecx -= 1;
    }
    c.edi = m.u32(SOUND_GLOBALS)?.wrapping_add(0x8c);
    c.ebp = 4;
    listeners(c, m)
}

/// The listener loop from its top, with EDI at a listener and EBP left.
fn listeners(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        set_al(c, m.u8(c.edi.wrapping_add(2))?);
        logic8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            let cluster = m.u16(c.edi)?;
            sub_flags(c, u32::from(cluster), 0xffff, 16);
            if cluster != 0xffff {
                c.eax = m.u32(c.ebx.wrapping_add(0x9c))?;
                c.esi = 0;
                logic_flags(c, c.eax);
                if c.eax as i32 > 0 {
                    return hear_cluster(c, m);
                }
            }
        }
        if let Some(done) = next_listener(c, m)? {
            return Ok(done);
        }
    }
}

fn hear_cluster(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.ecx = sx16(m, c.edi)?;
    c.eax = c.esi;
    c.edx = c.ebx;
    m.call(c, 0x0024_9d60, 0x0018_cb7c)
}

/// Returns the transfer once the fourth listener is done.
fn next_listener(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    add_flags(c, c.edi, 0x48);
    c.edi = c.edi.wrapping_add(0x48);
    c.ebp = dec(c, c.ebp);
    if c.ebp != 0 {
        return Ok(None);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0).map(Some)
}

pub(super) fn compute_combined_pas_resume(c: &mut CpuAbi, m: &mut Guest, _: u32) -> Result<TransferAbi, GuestFault> {
    let Some(flags) = comiss(c, 0x0018_cb7c, 3, low(c, 0)) else {
        return Ok(TransferAbi::fault(0));
    };
    // `ja`.
    if flags & 0x41 == 0 {
        c.ecx = c.esi & 0x1f;
        c.eax = (c.esi as i32 >> 5) as u32;
        c.edx = 1 << c.ecx;
        let word = AUDIBLE_CLUSTERS.wrapping_add(c.eax.wrapping_mul(4));
        c.ecx = m.u32(word)?;
        c.eax = word;
        c.ecx |= c.edx;
        m.set_u32(c.eax, c.ecx)?;
    }
    c.eax = m.u32(c.ebx.wrapping_add(0x9c))?;
    c.esi = c.esi.wrapping_add(1);
    sub_flags(c, c.esi, c.eax, 32);
    if (c.esi as i32) < c.eax as i32 {
        return hear_cluster(c, m);
    }
    match next_listener(c, m)? {
        Some(done) => Ok(done),
        None => listeners(c, m),
    }
}

/// `0x188d60()`: the sound classes fade in as a game begins.
pub(super) fn fade_in_at_game_begin(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = m.u32(0x004e_9ae8)?;
    c.ecx = m.u32(c.eax.wrapping_add(0xc14))?;
    c.eax = m.u32(0x0055_e4d0_u32.wrapping_add(c.ecx.wrapping_mul(4)))?;
    logic_flags(c, c.eax);
    if c.eax == 0 {
        return m.ret(c, 0);
    }
    c.xmm[0] = [0; 16];
    m.call(c, 0x0021_97f0, 0x0018_8d7e)
}

/// Each fade is a gain conversion, then the class call with it.
pub(super) fn fade_in_at_game_begin_resume(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Result<TransferAbi, GuestFault> {
    let fade = |c: &mut CpuAbi, m: &mut Guest, seconds: u32, class: u32, resume: u32| {
        push(c, m, seconds)?;
        let gain = c.eax;
        push(c, m, gain)?;
        push(c, m, class)?;
        m.call(c, 0x0022_1980, resume)
    };
    match pc {
        0x0018_8d7e => fade(c, m, 0, 0x0043_e5e1, 0x0018_8d8b),
        0x0018_8d98 => fade(c, m, 0x4000_0000, 0x0043_e5e1, 0x0018_8da8),
        0x0018_8db5 => fade(c, m, 0, 0x0045_3b98, 0x0018_8dc2),
        0x0018_8d8b | 0x0018_8da8 => {
            load_ss(c, 0, m.u32(0x0045_dbc0)?);
            let resume = if pc == 0x0018_8d8b { 0x0018_8d98 } else { 0x0018_8db5 };
            m.call(c, 0x0021_97f0, resume)
        }
        _ => m.ret(c, 0),
    }
}
