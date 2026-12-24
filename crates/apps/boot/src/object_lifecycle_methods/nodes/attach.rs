//! Attach at a parent node. Preserve the old header flags around the
//! deactivate/disconnect calls, then reload the table to link the child.
use super::*;

pub(in crate::object_lifecycle_methods) fn object_attach_to_node(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Step {
    match pc {
        0xb93b0 => begin(c, m),
        0xb94aa => deactivate(c, m),
        0xb94b3 => {
            c.edx = m.u32(c.ebp.wrapping_add(4))? >> 8;
            test_byte(c, c.edx as u8 & 1);
            if c.edx & 1 != 0 {
                c.eax = arg(c, m, 0x7c)?;
                push(c, m, c.eax)?;
                return m.call(c, 0xb87b0, 0xb94c8);
            }
            disconnect_physics(c, m)
        }
        0xb94c8 => disconnect_physics(c, m),
        0xb94f2 => link_child(c, m),
        0xb955d => local_pose(c, m),
        0xb9792 => set_pose(c, m, true),
        0xb97b4 => {
            push(c, m, c.esi)?;
            low(&mut c.edx, 1);
            m.call(c, 0xb9b90, 0xb97bc)
        }
        0xb97bc => {
            c.eax = arg(c, m, 0x78)?;
            m.call(c, 0xb9d20, 0xb97c5)
        }
        0xb97c5 | 0xb97d7 => {
            if pc == 0xb97c5 {
                test_byte(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    for v in [0, 0, 1, 0, c.esi] {
                        push(c, m, v)?;
                    }
                    return m.call(c, 0xbef30, 0xb97d7);
                }
            }
            push(c, m, c.esi)?;
            m.call(c, 0xbd020, 0xb97dd)
        }
        0xb97dd => {
            let flags = m.u8(c.ebx)? | 0x20;
            low(&mut c.edx, flags);
            test_byte(c, flags);
            c.ecx = c.esi;
            m.set_u8(c.ebx, flags)?;
            m.call(c, 0xbaf80, 0xb97eb)
        }
        0xb97eb => activate_parent(c, m),
        0xb9836 => update_header(c, m),
        0xb984b => update_parent(c, m),
        0xb9854 => {
            c.eax = c.esi;
            m.call(c, 0xb7360, 0xb985b)
        }
        0xb985b => {
            let owner = m.u32(c.ebp.wrapping_add(0xb4))?;
            cmp(c, owner, NONE);
            if owner != NONE {
                return finish(c, m);
            }
            m.call(c, 0x146bf0, 0xb9869)
        }
        0xb9869 => {
            push(c, m, c.esi)?;
            push(c, m, c.esi)?;
            m.call(c, 0x1c36f0, 0xb9870)
        }
        0xb9870 => m.call(c, 0x278f00, 0xb9875),
        0xb9875 => m.call(c, 0x146bf0, 0xb987a),
        _ => finish(c, m),
    }
}

fn begin(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 8)?;
    reserve(c, 0x64);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(OBJECTS)?;
    push(c, m, c.ebp)?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    push(c, m, c.esi)?;
    c.esi = c.eax * 3;
    push(c, m, c.edi)?;
    c.edi = m.u32(c.ebx.wrapping_add(0x44))?;
    c.esi = shl(c, c.esi, 2);
    c.ebp = m.u32(c.edi.wrapping_add(c.esi).wrapping_add(8))?;
    c.ecx = m.u32(c.ebp.wrapping_add(0x14))?;
    c.eax = NONE;
    cmp(c, c.ecx, NONE);
    low(&mut c.edx, 1);
    let mut free = c.ecx == NONE;
    if free {
        let sibling = m.u32(c.ebp.wrapping_add(12))?;
        cmp(c, sibling, NONE);
        free = sibling == NONE;
    }
    if !free {
        low(&mut c.edx, 0);
        logic_flags(c, 0);
    }
    low(&mut c.ecx, m.u8(c.ebp.wrapping_add(0xaa))?);
    c.eax = 1u32.wrapping_shl(c.ecx);
    test_byte(c, c.eax as u8 & 0x1c);
    let mut constrained = false;
    if c.eax & 0x1c != 0 {
        let flag = m.u8(c.ebp.wrapping_add(0x12c))? & 1;
        test_byte(c, flag);
        constrained = flag != 0;
    }
    c.ecx = arg(c, m, 0x78)?;
    if constrained && m.u32(c.ebp.wrapping_add(0x154))? != c.ecx {
        low(&mut c.edx, 0);
    }
    cmp(c, c.ecx, NONE);
    c.eax = c.ecx;
    let mut budget = 65536;
    while c.eax != NONE {
        if budget == 0 {
            return Err(invalid(c.eax));
        }
        budget -= 1;
        let child = arg(c, m, 0x7c)?;
        cmp(c, c.eax, child);
        if c.eax == child {
            return finish(c, m);
        }
        c.eax = index3(c, c.eax);
        c.eax = from_offset(m, c.edi, c.eax)?;
        c.eax = m.u32(c.eax.wrapping_add(0x14))?;
        cmp(c, c.eax, NONE);
    }
    test_byte(c, c.edx as u8);
    if c.edx as u8 == 0 {
        return finish(c, m);
    }

    c.ebx = m.u32(c.ebx.wrapping_add(0x44))?;
    c.edx = m.u32(c.ebp.wrapping_add(4))?;
    c.eax = c.ecx & 0xffff;
    c.edi = index3(c, c.ecx);
    let flags = c.ebx.wrapping_add(c.esi).wrapping_add(2);
    low(&mut c.eax, m.u8(flags)?);
    c.edi = shl(c, c.edi, 2);
    c.ecx = m.u32(c.edi.wrapping_add(c.ebx).wrapping_add(8))?;
    m.set_u32(c.esp.wrapping_add(0x14), c.ebx)?;
    c.ebx = flags;
    let flagged = (c.eax as u8 >> 2) & 1;
    low(&mut c.eax, flagged);
    c.edx >>= 7;
    test_byte(c, c.edx as u8 & 1);
    m.set_u32(c.esp.wrapping_add(0x18), c.ecx)?;
    m.set_u8(c.esp.wrapping_add(0x13), flagged)?;
    if c.edx & 1 != 0 {
        c.eax = m.u32(c.ebp.wrapping_add(4))? & !0x80;
        logic_flags(c, c.eax);
        m.set_u32(c.ebp.wrapping_add(4), c.eax)?;
        c.eax >>= 8;
        test_byte(c, c.eax as u8 & 1);
        if c.eax & 1 == 0 {
            c.eax = m.u32(SCENE)?;
            logic_flags(c, c.eax);
            if c.eax != 0 {
                let live = m.u8(c.eax)?;
                cmp8(c, live, 0);
                if live != 0 {
                    c.ecx = arg(c, m, 0x7c)?;
                    push(c, m, 0)?;
                    push(c, m, c.ecx)?;
                    return m.call(c, 0xb8600, 0xb94aa);
                }
            }
        }
    }
    deactivate(c, m)
}

fn deactivate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = arg(c, m, 0x7c)?;
    m.call(c, 0xb7300, 0xb94b3)
}

fn disconnect_physics(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let connected = m.u8(c.ebp.wrapping_add(0xc0))? >> 6;
    low(&mut c.ecx, connected);
    test_byte(c, connected & 1);
    if connected & 1 != 0 {
        c.eax = arg(c, m, 0x14)?;
        low(&mut c.ecx, m.u8(c.eax.wrapping_add(c.esi).wrapping_add(3))?);
        c.edx = 1u32.wrapping_shl(c.ecx);
        test_byte(c, c.edx as u8);
        if c.edx & 0x80 == 0 {
            c.eax = arg(c, m, 0x7c)?;
            return m.call(c, 0xb8840, 0xb94f2);
        }
    }
    link_child(c, m)
}

fn link_child(c: &mut CpuAbi, m: &mut Guest) -> Step {
    pool(c, m)?;
    c.edi = m.u32(c.edi.wrapping_add(c.edx).wrapping_add(8))?;
    c.eax = signed_word(m, c.edi.wrapping_add(0x116))?;
    c.edx = arg(c, m, 0x78)?;
    m.set_u32(c.ebp.wrapping_add(0x14), c.edx)?;
    low_word(&mut c.edx, word(m, c.esp.wrapping_add(0x80))?);
    m.set_u8(c.ebp.wrapping_add(0x18), c.edx as u8)?;
    c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.esi = m.u32(c.esi.wrapping_add(c.ecx).wrapping_add(8))?;
    c.ecx = arg(c, m, 0x18)?;
    c.eax = add(c, c.eax, c.edi);
    c.edi = m.u32(c.ecx.wrapping_add(0x10))?;
    m.set_u32(c.esi.wrapping_add(12), c.edi)?;
    c.esi = arg(c, m, 0x7c)?;
    m.set_u32(c.ecx.wrapping_add(16), c.esi)?;
    let flags = m.u8(c.ebx)? | 0x80;
    m.set_u8(c.ebx, flags)?;
    test_byte(c, flags);
    c.ecx = NONE;
    m.set_u32(c.ebp.wrapping_add(0x28), c.ecx)?;
    set_word(m, c.ebp.wrapping_add(0x2c), 0xffff)?;
    low_word(&mut c.ecx, word(m, 0x4686c4)?);
    set_word(m, c.ebp.wrapping_add(0x2e), c.ecx as u16)?;
    c.ecx = imul(c, c.edx as i16 as u32, 0x34);
    c.ecx = add(c, c.ecx, c.eax);
    c.eax = c.esp.wrapping_add(0x40);
    m.call(c, 0x141590, 0xb955d)
}

fn activate_parent(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = c.eax;
    c.eax &= 0xffff;
    c.edx = index3(c, c.eax);
    c.eax = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
    let parent = header(c.ecx, c.edi);
    low(&mut c.eax, m.u8(parent.wrapping_add(2))?);
    test_byte(c, c.eax as u8 & 1);
    c.ebx = parent;
    if c.eax & 1 == 0 {
        let cluster = word(m, parent.wrapping_add(4))?;
        cmp16(c, cluster, 0xffff);
        if cluster != 0xffff {
            c.eax = signed_word(m, parent.wrapping_add(4))?;
            c.ecx = c.eax & 31;
            logic_flags(c, c.ecx);
            c.edx = shl(c, 1, c.ecx);
            c.ecx = m.u32(0x4e6948)?;
            c.eax = sar(c, c.eax, 5);
            let visible = m.u32(
                c.ecx
                    .wrapping_add(c.eax.wrapping_mul(4))
                    .wrapping_add(0x11b8),
            )? & c.edx;
            logic_flags(c, visible);
            if visible != 0 {
                return m.call(c, 0xb7290, 0xb9836);
            }
        }
    }
    update_header(c, m)
}

fn update_header(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low(&mut c.eax, m.u8(c.esp.wrapping_add(0x13))?);
    test_byte(c, c.eax as u8);
    if c.eax as u8 != 0 {
        let flagged = m.u8(c.ebx.wrapping_add(2))? & 4;
        test_byte(c, flagged);
        if flagged == 0 {
            c.eax = c.edi;
            return m.call(c, 0xbba20, 0xb984b);
        }
    }
    update_parent(c, m)
}

fn update_parent(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 0x78)?;
    m.call(c, 0xb7360, 0xb9854)
}

fn finish(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 0x64);
    m.ret(c, 12)
}

// Keep the z, y, x order of the scalar products. The compiler retains
// several matrix elements across all three vectors. Reload the rest at the
// point of use so an unmasked exception exposes the original partial pose.
fn local_pose(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, 0, arg(c, m, 0x40)?);
    sse(c, 0xb9563, SseOp::Ucomiss, 0, m.u32(0x45dbc0)?)?;
    load(c, 2, m.u32(c.ebp.wrapping_add(0x64))?);
    load(c, 6, m.u32(c.ebp.wrapping_add(0x6c))?);
    load(c, 5, m.u32(c.ebp.wrapping_add(0x68))?);
    let status = c.eflags & 0xd5 | 2;
    c.eax = (c.eax & !0xff00) | (status << 8);
    logic_flags(c, status & 0x44);
    store(c, m, 0x14, 2)?;
    store(c, m, 0x80, 6)?;
    if c.eflags & 4 != 0 {
        c.xmm[1] = c.xmm[0];
        mul(c, 0xb9591, 1, 2)?;
        c.xmm[2] = c.xmm[1];
        c.xmm[1] = c.xmm[0];
        mul(c, 0xb959b, 0, 6)?;
        mul(c, 0xb959f, 1, 5)?;
        c.xmm[6] = c.xmm[0];
        store(c, m, 0x14, 2)?;
        c.xmm[5] = c.xmm[1];
        store(c, m, 0x80, 6)?;
    }
    transform_position(c, m)?;
    transform_forward(c, m)?;
    transform_up(c, m)?;
    c.edi = c.esp.wrapping_add(0x1c);
    c.esi = c.esp.wrapping_add(0x28);
    store(c, m, 0x20, 1)?;
    store(c, m, 0x24, 2)?;
    m.call(c, 0xb91d0, 0xb9792)
}

fn transform_position(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    load(c, 0, arg(c, m, 0x5c)?);
    load(c, 3, arg(c, m, 0x50)?);
    c.xmm[1] = c.xmm[0];
    mul(c, 0xb95c7, 1, 6)?;
    c.xmm[4] = c.xmm[3];
    mul(c, 0xb95ce, 4, 5)?;
    sum(c, 0xb95d2, 1, 4)?;
    load(c, 4, arg(c, m, 0x44)?);
    c.xmm[7] = c.xmm[4];
    mul(c, 0xb95df, 7, 2)?;
    sum(c, 0xb95e3, 1, 7)?;
    sse(c, 0xb95e7, SseOp::AddSs, 1, arg(c, m, 0x68)?)?;
    store(c, m, 0x34, 1)?;

    load(c, 1, arg(c, m, 0x60)?);
    c.xmm[7] = c.xmm[1];
    mul(c, 0xb95fc, 7, 6)?;
    load(c, 6, arg(c, m, 0x54)?);
    mul(c, 0xb9606, 6, 5)?;
    sum(c, 0xb960a, 7, 6)?;
    load(c, 6, arg(c, m, 0x48)?);
    mul(c, 0xb9614, 6, 2)?;
    sum(c, 0xb9618, 7, 6)?;
    sse(c, 0xb961c, SseOp::AddSs, 7, arg(c, m, 0x6c)?)?;
    load(c, 2, arg(c, m, 0x64)?);
    store(c, m, 0x38, 7)?;

    load(c, 7, arg(c, m, 0x58)?);
    mul(c, 0xb9634, 7, 5)?;
    load(c, 5, arg(c, m, 0x4c)?);
    sse(c, 0xb963e, SseOp::MulSs, 5, arg(c, m, 0x14)?)?;
    c.xmm[6] = c.xmm[2];
    sse(c, 0xb9647, SseOp::MulSs, 6, arg(c, m, 0x80)?)?;
    sum(c, 0xb9650, 6, 7)?;
    sum(c, 0xb9654, 6, 5)?;
    sse(c, 0xb9658, SseOp::AddSs, 6, arg(c, m, 0x70)?)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x74))?);
    store(c, m, 0x3c, 6)
}

fn transform_forward(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    load(c, 6, m.u32(c.ebp.wrapping_add(0x78))?);
    c.xmm[7] = c.xmm[0];
    mul(c, 0xb9671, 7, 6)?;
    c.xmm[6] = c.xmm[3];
    mul(c, 0xb9678, 6, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x70))?);
    sum(c, 0xb9681, 7, 6)?;
    c.xmm[6] = c.xmm[4];
    mul(c, 0xb9688, 6, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x78))?);
    sum(c, 0xb9691, 7, 6)?;
    store(c, m, 0x28, 7)?;

    load(c, 7, arg(c, m, 0x54)?);
    c.xmm[6] = c.xmm[1];
    mul(c, 0xb96a4, 6, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x74))?);
    mul(c, 0xb96ad, 7, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x70))?);
    sum(c, 0xb96b6, 6, 7)?;
    load(c, 7, arg(c, m, 0x48)?);
    mul(c, 0xb96c0, 7, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x78))?);
    sum(c, 0xb96c9, 6, 7)?;
    load(c, 7, arg(c, m, 0x58)?);
    store(c, m, 0x2c, 6)?;

    c.xmm[6] = c.xmm[2];
    mul(c, 0xb96dc, 6, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x74))?);
    mul(c, 0xb96e5, 7, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x70))?);
    sum(c, 0xb96ee, 6, 7)?;
    load(c, 7, arg(c, m, 0x4c)?);
    mul(c, 0xb96f8, 7, 5)?;
    load(c, 5, m.u32(c.ebp.wrapping_add(0x7c))?);
    sum(c, 0xb9701, 6, 7)?;
    load(c, 7, m.u32(c.ebp.wrapping_add(0x84))?);
    store(c, m, 0x30, 6)
}

fn transform_up(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    load(c, 6, m.u32(c.ebp.wrapping_add(0x80))?);
    mul(c, 0xb971b, 0, 7)?;
    mul(c, 0xb971f, 3, 6)?;
    sum(c, 0xb9723, 0, 3)?;
    mul(c, 0xb9727, 4, 5)?;
    sum(c, 0xb972b, 0, 4)?;
    store(c, m, 0x1c, 0)?;
    mul(c, 0xb9735, 1, 7)?;
    load(c, 0, arg(c, m, 0x54)?);
    c.eax = arg(c, m, 0x7c)?;
    mul(c, 0xb9743, 0, 6)?;
    sum(c, 0xb9747, 1, 0)?;
    load(c, 0, arg(c, m, 0x48)?);
    mul(c, 0xb9751, 0, 5)?;
    sum(c, 0xb9755, 1, 0)?;
    load(c, 0, arg(c, m, 0x58)?);
    mul(c, 0xb975f, 0, 6)?;
    mul(c, 0xb9763, 2, 7)?;
    sum(c, 0xb9767, 2, 0)?;
    load(c, 0, arg(c, m, 0x4c)?);
    mul(c, 0xb9771, 0, 5)?;
    sum(c, 0xb9775, 2, 0)
}
