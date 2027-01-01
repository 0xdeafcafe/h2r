//! Queries over object headers and their associated physics, attachment,
//! color and name records.
use super::*;
use sim_objects::object_names;

pub(super) fn valid(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let animation = m.u32(c.eax)?;
    cmp(c, animation, NONE);
    if animation != NONE {
        let channel = word(m, c.eax.wrapping_add(6))?;
        sub_flags(c, channel.into(), NONE, 16);
        if channel != 0xffff {
            c.eax = 1;
            return m.ret(c, 0);
        }
    }
    c.eax = 0;
    logic_flags(c, 0);
    m.ret(c, 0)
}

pub(super) fn rigid_body_index(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let index = m.u8(c.ecx.wrapping_add(0x18))? as i8;
    low(&mut c.eax, index as u8);
    test_byte(c, index as u8);
    if index >= 0 {
        push(c, m, c.esi)?;
        c.esi = m.u32(c.ecx.wrapping_add(0x74))?;
        c.edx = index as u32;
        cmp(c, c.edx, c.esi);
        let in_range = (c.edx as i32) < c.esi as i32;
        c.esi = pop(c, m)?;
        if in_range {
            c.eax = (c.eax & 0xffff0000) | c.edx;
            return m.ret(c, 0);
        }
    }
    c.eax |= 0xffff;
    logic_flags(c, NONE);
    m.ret(c, 0)
}

pub(super) fn next_collideable(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebx)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        logic_flags(c, NONE);
        return m.ret(c, 4);
    }
    c.ecx = m.u32(0x4de2e4)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    push(c, m, c.ebp)?;
    c.ebp = arg(c, m, 8)?;
    push(c, m, c.esi)?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    let stride = m.u32(c.ecx.wrapping_add(0x24))?;
    c.eax = crate::callback_abi::imul(c, c.eax, stride);
    c.esi = c.ecx.wrapping_add(0x24);
    push(c, m, c.edi)?;
    c.edi = c.ecx.wrapping_add(0x44);
    add_flags(c, c.eax, c.edx);
    c.eax = c.eax.wrapping_add(c.edx);
    c.edx = m.u32(c.eax.wrapping_add(8))?;
    cmp(c, c.edx, NONE);
    c.ecx = c.eax.wrapping_add(12);
    m.set_u32(c.ebp, c.ecx)?;
    if c.edx != NONE {
        // Compute the prefetch address. PREFETCHT0 itself has no visible access.
        c.ecx = c.edx & 0xffff;
        logic_flags(c, c.ecx);
        c.ecx = crate::callback_abi::imul(c, c.ecx, m.u32(c.esi)?);
        c.esi = m.u32(c.edi)?;
        add_flags(c, c.ecx, c.esi);
        c.ecx = c.ecx.wrapping_add(c.esi);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.set_u32(c.ebx, c.edx)?;
    c.eax = m.u32(c.eax.wrapping_add(4))?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn attachment_marker(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.ecx = body(m, c.edx, c.ecx)?;
    c.edx = m.u32(c.ecx)?;
    c.ecx = m.u32(TAGS)?;
    c.edx &= 0xffff;
    logic_flags(c, c.edx);
    push(c, m, c.esi)?;
    let index = c.eax as i16;
    c.esi = (c.esi & 0xffff0000) | (c.eax & 0xffff);
    c.edx = m.u32(c.ecx.wrapping_add(c.edx * 16).wrapping_add(8))?;
    c.eax = NONE;
    logic_flags(c, index as u32);
    if index >= 0 {
        c.ecx = index as u32;
        let count = m.u32(c.edx.wrapping_add(0x94))?;
        cmp(c, c.ecx, count);
        if (c.ecx as i32) < count as i32 {
            c.eax = c.ecx * 3;
            c.ecx = m.u32(c.edx.wrapping_add(0x98))?;
            c.eax = m.u32(c.ecx.wrapping_add(c.eax * 8).wrapping_add(8))?;
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

// Both callers use the last valid handle, including its salt, from the
// chain. Only the low 16 bits select a slot, so a longer chain is cyclic.
fn root(c: &mut CpuAbi, m: &Guest, entries: u32) -> Result<(), GuestFault> {
    for _ in 0..=u16::MAX {
        c.edx = c.ecx;
        c.ecx = body(m, entries, c.ecx)?;
        c.ecx = m.u32(c.ecx.wrapping_add(0x14))?;
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            return Ok(());
        }
    }
    Err(GuestFault {
        addr: c.ecx,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    })
}

pub(super) fn center_of_mass(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xb9ef0 {
        push(c, m, c.ebx)?;
        c.ebx = m.u32(OBJECTS)?;
        push(c, m, c.esi)?;
        c.edx = NONE;
        cmp(c, c.eax, NONE);
        c.esi = c.ecx;
        push(c, m, c.edi)?;
        c.ecx = c.eax;
        if c.ecx != NONE {
            c.edi = m.u32(c.ebx.wrapping_add(0x44))?;
            root(c, m, c.edi)?;
        }
        c.ecx = m.u32(c.ebx.wrapping_add(0x44))?;
        c.edx = (c.edx & 0xffff) * 3;
        c.ecx = m.u32(c.ecx.wrapping_add(c.edx * 4).wrapping_add(8))?;
        c.ecx = m.u32(c.ecx.wrapping_add(0xb4))?;
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE || !controlling_body(c, m)? {
            return m.call(c, 0xb9dd0, 0xb9fb2);
        }
        c.ecx = m.u32(c.ecx.wrapping_add(0x70))?;
        c.eax = c.edx * 96;
        c.edx = m.u32(c.ecx.wrapping_add(c.eax).wrapping_add(0x40))?;
        c.eax = m.u32(c.edx.wrapping_add(0x3c))?;
        c.xmm[0] = u128::from(m.u32(c.eax.wrapping_add(0x78))?).to_le_bytes();
        c.xmm[1] = u128::from(m.u32(c.eax.wrapping_add(0x74))?).to_le_bytes();
        add_flags(c, c.eax, 0x70);
        c.eax = m.u32(c.eax.wrapping_add(0x70))?;
        m.set_u32(c.esi, c.eax)?;
        c.edi = pop(c, m)?;
        m.set_u32(c.esi.wrapping_add(4), u128::from_le_bytes(c.xmm[1]) as u32)?;
        m.set_u32(c.esi.wrapping_add(8), u128::from_le_bytes(c.xmm[0]) as u32)?;
    } else {
        c.edi = pop(c, m)?;
    }
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

fn controlling_body(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.edx = m.u32(PHYSICS)?;
    c.ebx = m.u32(c.edx.wrapping_add(0x44))?;
    c.ecx = c.ebx.wrapping_add((c.ecx & 0xffff) * 160);
    let index = m.u8(c.ecx.wrapping_add(0x18))? as i8;
    c.edx = NONE;
    if index >= 0 {
        c.ebx = m.u32(c.ecx.wrapping_add(0x74))?;
        c.edi = index as u32;
        if (c.edi as i32) < c.ebx as i32 {
            c.edx = c.edi;
        }
    }
    cmp(c, c.edx, NONE);
    Ok(c.edx != NONE)
}

pub(super) fn location(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = NONE;
    cmp(c, c.ecx, NONE);
    push(c, m, c.edi)?;
    c.edi = m.u32(OBJECTS)?;
    if c.ecx != NONE {
        push(c, m, c.esi)?;
        c.esi = m.u32(c.edi.wrapping_add(0x44))?;
        root(c, m, c.esi)?;
        c.esi = pop(c, m)?;
    }
    c.ecx = m.u32(c.edi.wrapping_add(0x44))?;
    c.edx &= 0xffff;
    logic_flags(c, c.edx);
    c.edx = body(m, c.ecx, c.edx)?;
    c.ecx = m.u32(c.edx.wrapping_add(0x28))?;
    m.set_u32(c.eax, c.ecx)?;
    c.edx = m.u32(c.edx.wrapping_add(0x2c))?;
    m.set_u32(c.eax.wrapping_add(4), c.edx)?;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn change_color(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    lookup(c, m)?;
    c.ecx = signed_word(m, c.eax.wrapping_add(0x126))?;
    c.edx = signed_word(m, c.eax.wrapping_add(0x124))?;
    c.ecx = c.ecx.wrapping_add(c.eax);
    // Initial and current RGB triplets are two consecutive arrays.
    c.eax = c.edx / 24;
    c.edx = 0;
    push(c, m, c.ebx)?;
    low(&mut c.ebx, 0);
    logic_flags(c, c.edi);
    let mut found = false;
    if (c.edi as i32) >= 0 {
        cmp(c, c.edi, c.eax);
        if c.edi < c.eax {
            add_flags(c, c.eax, c.edi);
            c.eax = c.eax.wrapping_add(c.edi).wrapping_mul(3);
            c.ecx = c.ecx.wrapping_add(c.eax.wrapping_mul(4));
            c.edx = m.u32(c.ecx)?;
            m.set_u32(c.esi, c.edx)?;
            c.eax = m.u32(c.ecx.wrapping_add(4))?;
            m.set_u32(c.esi.wrapping_add(4), c.eax)?;
            c.ecx = m.u32(c.ecx.wrapping_add(8))?;
            m.set_u32(c.esi.wrapping_add(8), c.ecx)?;
            found = true;
        }
    }
    low(&mut c.eax, found.into());
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn try_get_typed(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.esi = c.eax;
    c.edi = 0;
    if c.esi != NONE {
        c.ecx = c.esi & 0xffff;
        c.edx = m.u32(OBJECTS)?;
        if (c.ecx as i32) < m.u32(c.edx.wrapping_add(0x38))? as i32 {
            let stride = m.u32(c.edx.wrapping_add(0x24))?;
            c.eax = m
                .u32(c.edx.wrapping_add(0x44))?
                .wrapping_add(stride.wrapping_mul(c.ecx));
            let salt = word(m, c.eax)?;
            c.ecx = u32::from(salt);
            if salt != 0 {
                c.ecx = salt as i16 as u32;
                c.esi = ((c.esi as i32) >> 16) as u32;
                if c.ecx == c.esi {
                    c.edi = c.eax;
                }
            }
        }
    }
    c.eax = 0;
    logic_flags(c, c.edi);
    if c.edi != 0 {
        low(&mut c.ecx, m.u8(c.edi.wrapping_add(3))?);
        c.edx = 1u32.wrapping_shl(c.ecx);
        let mask = arg(c, m, 12)? & c.edx;
        logic_flags(c, mask);
        if mask != 0 {
            c.eax = m.u32(c.edi.wrapping_add(8))?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn closest_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbaff0 {
        table(c, m)?;
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        push(c, m, c.esi)?;
        c.esi = body(m, c.edx, c.eax)?;
        c.ecx = m.u32(c.esi.wrapping_add(0xb4))?;
        cmp(c, c.ecx, NONE);
        if c.ecx != NONE {
            c.eax = arg(c, m, 8)?;
            push(c, m, c.edi)?;
            push(c, m, c.ebx)?;
            return m.call(c, 0x183910, 0xbb01c);
        }
    } else {
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            c.esi = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    // With no physics hit, use the object's origin and the default normal.
    add_flags(c, c.esi, 0x30);
    c.esi = c.esi.wrapping_add(0x30);
    c.eax = m.u32(c.esi)?;
    m.set_u32(c.ebx, c.eax)?;
    c.ecx = m.u32(c.esi.wrapping_add(4))?;
    c.eax = m.u32(0x4687b0)?;
    m.set_u32(c.ebx.wrapping_add(4), c.ecx)?;
    c.edx = m.u32(c.esi.wrapping_add(8))?;
    m.set_u32(c.ebx.wrapping_add(8), c.edx)?;
    c.ecx = m.u32(c.eax)?;
    m.set_u32(c.edi, c.ecx)?;
    c.edx = m.u32(c.eax.wrapping_add(4))?;
    m.set_u32(c.edi.wrapping_add(4), c.edx)?;
    c.eax = m.u32(c.eax.wrapping_add(8))?;
    m.set_u32(c.edi.wrapping_add(8), c.eax)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn index_from_name(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if let Some(index) = object_names::index(c.eax as i16) {
        sub_flags(c, index, object_names::limit(), 16);
        c.ecx = m.u32(NAMES)?;
        c.eax = m.u32(c.ecx.wrapping_add(index * 4))?;
    } else {
        c.eax = NONE;
        logic_flags(c, NONE);
    }
    m.ret(c, 0)
}

pub(super) fn damage_owner(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    c.eax = body(m, c.edx, c.eax)?;
    c.edx = m.u32(c.eax.wrapping_add(0xc8))?;
    m.set_u32(c.ecx.wrapping_add(4), c.edx)?;
    c.edx = m.u32(c.eax.wrapping_add(0xc4))?;
    m.set_u32(c.ecx, c.edx)?;
    let team = word(m, c.eax.wrapping_add(0xc2))?;
    c.eax = (c.eax & 0xffff0000) | u32::from(team);
    m.write(c.ecx.wrapping_add(8), team.to_le_bytes())?;
    m.ret(c, 0)
}

pub(super) fn delete_name(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    table(c, m)?;
    c.eax = body(m, c.edx, c.edi)?;
    let field = c.eax.wrapping_add(0xac);
    let name = word(m, field)?;
    sub_flags(c, name.into(), NONE, 16);
    if name != 0xffff {
        push(c, m, c.esi)?;
        c.esi = m.u32(0x4e0350)?;
        m.write(field, 0xffffu16.to_le_bytes())?;
        c.eax = m.u32(c.esi.wrapping_add(0x48))?;
        c.ecx = 0;
        logic_flags(c, c.eax);
        if c.eax as i32 > 0 {
            c.edx = m.u32(NAMES)?;
            c.eax = 0;
            push(c, m, c.ebp)?;
            // Retail walks as many names as the scenario has, past the
            // table's end when it has more.
            let names = object_names::limit();
            loop {
                let slot = c.edx.wrapping_add(c.eax.wrapping_mul(4));
                if m.u32(slot)? == c.edi {
                    m.set_u32(slot, NONE)?;
                }
                c.ebp = m.u32(c.esi.wrapping_add(0x48))?;
                c.ecx = c.ecx.wrapping_add(1);
                c.eax = c.ecx as i16 as u32;
                cmp(c, c.eax, c.ebp);
                if (c.eax as i32) >= c.ebp as i32 || c.eax == names {
                    break;
                }
                if c.ecx == 0x10000 {
                    return Err(GuestFault {
                        addr: slot,
                        len: 4,
                        access: Access::Read,
                        reason: FaultReason::InvalidOperation,
                    });
                }
            }
            c.ebp = pop(c, m)?;
        }
        c.esi = pop(c, m)?;
    }
    m.ret(c, 0)
}

pub(super) fn can_interpolate(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    lookup(c, m)?;
    c.ecx = 0;
    let offset = word(m, c.eax.wrapping_add(0x112))?;
    sub_flags(c, offset.into(), NONE, 16);
    c.ecx = u32::from(offset != 0xffff);
    low(&mut c.eax, c.ecx as u8);
    m.ret(c, 0)
}
