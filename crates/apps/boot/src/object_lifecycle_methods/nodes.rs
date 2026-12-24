//! Transform markers, detach at the current world pose and recover the
//! orientation block from an object's model node matrices.
use super::*;

mod attach;
pub(super) use attach::object_attach_to_node;

fn store(c: &CpuAbi, m: &mut Guest, offset: u32, lane: usize) -> Result<(), GuestFault> {
    m.set_u32(c.esp.wrapping_add(offset), scalar(c, lane))
}

fn mul(c: &mut CpuAbi, pc: u32, left: usize, right: usize) -> Result<(), GuestFault> {
    sse(c, pc, SseOp::MulSs, left, scalar(c, right))
}

fn sum(c: &mut CpuAbi, pc: u32, left: usize, right: usize) -> Result<(), GuestFault> {
    sse(c, pc, SseOp::AddSs, left, scalar(c, right))
}

pub(super) fn object_align_marker_to_matrix(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xb92d0 => {
            reserve(c, 0x80);
            pool(c, m)?;
            c.eax = index3(c, c.ebx);
            c.edx = from_offset(m, c.edx, c.eax)?;
            push(c, m, c.esi)?;
            c.eax = c.edx.wrapping_add(0x7c);
            c.ecx = c.edx.wrapping_add(0x70);
            c.esi = c.edx.wrapping_add(0x64);
            push(c, m, c.edi)?;
            c.edx = c.esp.wrapping_add(0x20);
            m.call(c, 0x1420f0, 0xb9301)
        }
        0xb9301 => {
            c.eax = c.esp.wrapping_add(0x54);
            c.ecx = c.esp.wrapping_add(0x20);
            m.call(c, 0x141590, 0xb930e)
        }
        0xb930e => {
            c.edx = arg(c, m, 0x8c)?;
            c.eax = c.esp.wrapping_add(0x54);
            push(c, m, c.eax)?;
            c.edx = add(c, c.edx, 0x38);
            c.ecx = c.eax;
            m.call(c, 0x142a60, 0xb9324)
        }
        0xb9324 => {
            c.eax = c.ecx;
            m.call(c, 0x141590, 0xb932b)
        }
        0xb932b => {
            c.ecx = c.esp.wrapping_add(0x20);
            push(c, m, c.ecx)?;
            c.ecx = arg(c, m, 0x94)?;
            c.edx = c.esp.wrapping_add(0x58);
            m.call(c, 0x142a60, 0xb9340)
        }
        0xb9340 => {
            c.eax = arg(c, m, 0x28)?;
            c.edx = arg(c, m, 0x24)?;
            c.ecx = arg(c, m, 0x2c)?;
            m.set_u32(c.esp.wrapping_add(0x18), c.eax)?;
            c.eax = arg(c, m, 0x40)?;
            m.set_u32(c.esp.wrapping_add(0x14), c.edx)?;
            c.edx = arg(c, m, 0x3c)?;
            m.set_u32(c.esp.wrapping_add(0x1c), c.ecx)?;
            c.ecx = arg(c, m, 0x44)?;
            m.set_u32(c.esp.wrapping_add(12), c.eax)?;
            c.edi = c.esp.wrapping_add(8);
            c.esi = c.esp.wrapping_add(0x14);
            c.eax = c.ebx;
            m.set_u32(c.esp.wrapping_add(8), c.edx)?;
            m.set_u32(c.esp.wrapping_add(16), c.ecx)?;
            m.call(c, 0xb91d0, 0xb937f)
        }
        0xb937f => set_pose(c, m, false),
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            release(c, 0x80);
            m.ret(c, 8)
        }
    }
}

fn set_pose(c: &mut CpuAbi, m: &mut Guest, attached: bool) -> Step {
    for value in [0, 0, 1, 1, 0] {
        push(c, m, value)?;
    }
    c.edx = c.edi;
    push(c, m, c.edx)?;
    c.eax = c.esi;
    if attached {
        c.esi = arg(c, m, 0x94)?;
    }
    push(c, m, c.eax)?;
    c.ecx = c.esp.wrapping_add(if attached { 0x50 } else { 0x64 });
    push(c, m, c.ecx)?;
    push(c, m, if attached { c.esi } else { c.ebx })?;
    m.call(c, 0xb7430, if attached { 0xb97b4 } else { 0xb939a })
}

pub(super) fn object_detach_from_node(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xb98e0 => {
            reserve(c, 0x9c);
            push(c, m, c.edi)?;
            c.xmm[0] = [0; 16];
            pool(c, m)?;
            load(c, 1, m.u32(0x45dbc0)?);
            c.eax = index3(c, c.esi);
            c.ecx = from_offset(m, c.edx, c.eax)?;
            // First matrix is a pure translation. The other reconstructs
            // the basis with the cross product of up and forward.
            for off in [0x38, 0x3c, 0x4c, 0x5c] {
                store(c, m, off, 1)?;
            }
            for off in [0x40, 0x44, 0x48, 0x50, 0x54, 0x58] {
                store(c, m, off, 0)?;
            }
            c.eax = c.ecx.wrapping_add(0x64);
            c.edx = m.u32(c.eax)?;
            m.set_u32(c.esp.wrapping_add(0x60), c.edx)?;
            c.edx = m.u32(c.eax.wrapping_add(4))?;
            m.set_u32(c.esp.wrapping_add(0x64), c.edx)?;
            c.eax = m.u32(c.eax.wrapping_add(8))?;
            m.set_u32(c.esp.wrapping_add(0x68), c.eax)?;
            store(c, m, 4, 1)?;
            c.eax = c.ecx.wrapping_add(0x7c);
            c.ecx = add(c, c.ecx, 0x70);
            c.edx = c.ecx;
            c.edi = m.u32(c.edx)?;
            m.set_u32(c.esp.wrapping_add(8), c.edi)?;
            c.edi = m.u32(c.edx.wrapping_add(4))?;
            m.set_u32(c.esp.wrapping_add(12), c.edi)?;
            c.edx = m.u32(c.edx.wrapping_add(8))?;
            m.set_u32(c.esp.wrapping_add(16), c.edx)?;
            cross_product(c, m)?;
            c.ecx = m.u32(c.eax)?;
            m.set_u32(c.esp.wrapping_add(0x20), c.ecx)?;
            c.edx = m.u32(c.eax.wrapping_add(4))?;
            m.set_u32(c.esp.wrapping_add(0x24), c.edx)?;
            c.eax = m.u32(c.eax.wrapping_add(8))?;
            c.ecx = c.esp.wrapping_add(0x6c);
            push(c, m, c.ecx)?;
            c.ecx = arg(c, m, 0xa8)?;
            c.edx = c.esp.wrapping_add(0x3c);
            m.set_u32(c.esp.wrapping_add(0x2c), c.eax)?;
            for off in [0x30, 0x34, 0x38] {
                store(c, m, off, 0)?;
            }
            m.call(c, 0x142a60, 0xb9a0f)
        }
        0xb9a0f => {
            c.edx = c.esp.wrapping_add(0x6c);
            push(c, m, c.edx)?;
            c.edx = c.esp.wrapping_add(8);
            c.ecx = c.esp.wrapping_add(0x70);
            m.call(c, 0x142a60, 0xb9a21)
        }
        0xb9a21 => {
            push(c, m, 0)?;
            push(c, m, 0)?;
            push(c, m, c.esi)?;
            c.edx = c.esp.wrapping_add(0x94);
            c.ecx = c.esp.wrapping_add(0x7c);
            c.eax = c.esp.wrapping_add(0xa0);
            m.call(c, 0xb75a0, 0xb9a3d)
        }
        _ => {
            c.edi = pop(c, m)?;
            release(c, 0x9c);
            m.ret(c, 4)
        }
    }
}

fn cross_product(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let up = c.eax;
    let forward = c.ecx;
    for (pc, i, u, f) in [
        (0xb9982, 1, 0, 4),
        (0xb998c, 2, 4, 0),
        (0xb9994, 3, 0, 8),
        (0xb999e, 4, 8, 4),
    ] {
        load(c, i, m.u32(up.wrapping_add(u))?);
        sse(c, pc, SseOp::MulSs, i, m.u32(forward.wrapping_add(f))?)?;
    }
    sse(c, 0xb99a3, SseOp::SubSs, 1, scalar(c, 2))?;
    load(c, 2, m.u32(up.wrapping_add(8))?);
    sse(c, 0xb99ac, SseOp::MulSs, 2, m.u32(forward)?)?;
    sse(c, 0xb99b0, SseOp::SubSs, 2, scalar(c, 3))?;
    load(c, 3, m.u32(up.wrapping_add(4))?);
    sse(c, 0xb99b9, SseOp::MulSs, 3, m.u32(forward.wrapping_add(8))?)?;
    store(c, m, 0x18, 2)?;
    store(c, m, 0x1c, 1)?;
    sse(c, 0xb99ca, SseOp::SubSs, 3, scalar(c, 4))?;
    store(c, m, 0x14, 3)
}

pub(super) fn object_force_inside_bsp(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbc1d0 {
        reserve(c, 0x68);
        c.edx = m.u32(OBJECTS)?;
        c.edx = m.u32(c.edx.wrapping_add(0x44))?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.eax = index3(c, c.edi);
        c.esi = from_offset(m, c.edx, c.eax)?;
        c.edx = arg(c, m, 0x74)?;
        c.eax = c.esp.wrapping_add(0x14);
        push(c, m, c.eax)?;
        push(c, m, c.edx)?;
        set_word(m, c.esp.wrapping_add(0x40), 0xffff)?;
        load(c, 0, m.u32(c.esi.wrapping_add(0x64))?);
        sse(c, 0xbc202, SseOp::SubSs, 0, m.u32(c.ecx)?)?;
        store(c, m, 16, 0)?;
        load(c, 0, m.u32(c.esi.wrapping_add(0x68))?);
        sse(c, 0xbc211, SseOp::SubSs, 0, m.u32(c.ecx.wrapping_add(4))?)?;
        push(c, m, c.edi)?;
        c.eax = c.esp.wrapping_add(0x14);
        push(c, m, c.eax)?;
        store(c, m, 0x1c, 0)?;
        load(c, 0, m.u32(c.esi.wrapping_add(0x6c))?);
        sse(c, 0xbc227, SseOp::SubSs, 0, m.u32(c.ecx.wrapping_add(8))?)?;
        push(c, m, c.ecx)?;
        push(c, m, 0x20800005)?;
        low(&mut c.ebx, 0);
        logic_flags(c, 0);
        store(c, m, 0x28, 0)?;
        return m.call(c, 0x1697c0, 0xbc23f);
    }
    let mut result = 1;
    if pc == 0xbc23f {
        test_byte(c, c.eax as u8);
        let mut reposition = c.eax as u8 != 0;
        if !reposition {
            let cluster = word(m, c.esi.wrapping_add(0x2c))?;
            cmp16(c, cluster, 0xffff);
            reposition = cluster == 0xffff;
        }
        if reposition {
            let hit = word(m, c.esp.wrapping_add(0x34))?;
            cmp16(c, hit, 0xffff);
            if hit != 0xffff {
                push(c, m, 0)?;
                c.ecx = c.esp.wrapping_add(0x34);
                push(c, m, c.ecx)?;
                push(c, m, c.edi)?;
                c.edx = 0;
                c.ecx = 0;
                logic_flags(c, 0);
                c.eax = c.esp.wrapping_add(0x28);
                return m.call(c, 0xb75a0, 0xbc267);
            }
            result = c.ebx as u8;
        }
    }
    c.esi = pop(c, m)?;
    low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    release(c, 0x68);
    m.ret(c, 4)
}

pub(super) fn object_reverse_compute_node_orientations_from_matrices(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Step {
    match pc {
        0xbfa40 => {
            pool(c, m)?;
            c.eax &= 0xffff;
            reserve(c, 0xe0);
            c.eax *= 3;
            push(c, m, c.esi)?;
            c.esi = from_offset(m, c.edx, c.eax)?;
            c.edx = NONE;
            logic_flags(c, NONE);
            let block = word(m, c.esi.wrapping_add(0x112))?;
            cmp16(c, block, 0xffff);
            if block == 0xffff {
                return finish(c, m);
            }
            c.eax = m.u32(c.esi)?;
            c.ecx = m.u32(TAGS)?;
            tag(c, m)?;
            c.eax = m.u32(c.eax.wrapping_add(0x38))?;
            cmp(c, c.eax, c.edx);
            if c.eax == c.edx {
                return finish(c, m);
            }
            tag(c, m)?;
            let model = m.u32(c.eax.wrapping_add(4))?;
            cmp(c, model, c.edx);
            m.set_u32(c.esp.wrapping_add(16), c.eax)?;
            if model == c.edx {
                return finish(c, m);
            }
            c.ecx = signed_word(m, c.esi.wrapping_add(0x116))?;
            c.ecx = add(c, c.ecx, c.esi);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = signed_word(m, c.esi.wrapping_add(0x112))?;
            m.set_u32(c.esp.wrapping_add(16), c.ecx)?;
            c.ecx = signed_word(m, c.esi.wrapping_add(0x110))?;
            push(c, m, c.edi)?;
            c.edi = m.u32(c.esi.wrapping_add(0x14))?;
            c.ecx >>= 5;
            c.eax = 0;
            low(&mut c.ebx, 0);
            c.ebp = c.ebp.wrapping_add(c.esi);
            cmp(c, c.edi, c.edx);
            m.set_u32(c.esp.wrapping_add(0x18), c.ecx)?;
            if c.edi != c.edx {
                low_word(&mut c.ecx, m.u8(c.esi.wrapping_add(0x18))? as i8 as u16);
                c.eax = c.edi;
                push(c, m, c.ecx)?;
                return m.call(c, 0xb8bd0, 0xbfae3);
            }
            world_matrix(c, m)
        }
        0xbfae3 => {
            c.ecx = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.edi &= 0xffff;
            c.edx = index3(c, c.edi);
            c.edx = from_offset(m, c.ecx, c.edx)?;
            c.ebx = (m.u32(c.edx.wrapping_add(4))? >> 10) & 0xffffff01;
            test_byte(c, c.ebx as u8);
            world_matrix(c, m)
        }
        0xbfb2b => {
            c.eax = c.esp.wrapping_add(0xbc);
            c.ecx = c.esp.wrapping_add(0x54);
            m.call(c, 0x141590, 0xbfb3b)
        }
        0xbfb3b => {
            c.eax = arg(c, m, 0x18)?;
            c.edi = 0;
            cmp(c, c.eax, 0);
            if c.eax as i32 <= 0 {
                return end_nodes(c, m);
            }
            c.ebx = c.ebp;
            c.ebp = arg(c, m, 0x14)?;
            m.set_u32(c.esp.wrapping_add(16), 0)?;
            next_node(c, m, false)
        }
        0xbfba2 => relative_matrix(c, m, false),
        0xbfbb5 => {
            c.ecx = c.esp.wrapping_add(0x24);
            m.call(c, 0x141f60, 0xbfbbe)
        }
        0xbfbbe => {
            c.ecx = arg(c, m, 0x48)?;
            c.eax = c.ebx.wrapping_add(16);
            m.set_u32(c.eax, c.ecx)?;
            c.edx = arg(c, m, 0x4c)?;
            m.set_u32(c.eax.wrapping_add(4), c.edx)?;
            c.ecx = arg(c, m, 0x50)?;
            m.set_u32(c.eax.wrapping_add(8), c.ecx)?;
            load(c, 0, arg(c, m, 0x20)?);
            m.set_u32(c.ebx.wrapping_add(0x1c), scalar(c, 0))?;
            next_node(c, m, true)
        }
        0xbfbf5 => {
            c.eax = c.ebx;
            c.esi = c.esp.wrapping_add(0x20);
            m.call(c, 0x142360, 0xbfc00)
        }
        _ => next_node(c, m, true),
    }
}

fn world_matrix(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(c.esi.wrapping_add(4))?;
    c.ecx = c.esp.wrapping_add(0x54);
    push(c, m, c.ecx)?;
    push(c, m, c.eax)?;
    c.eax = m.u32(c.esi.wrapping_add(0xa0))?;
    c.edx = (c.edx >> 10) & 0xffffff01;
    logic_flags(c, c.edx);
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    c.eax = c.esi.wrapping_add(0x7c);
    c.ecx = c.esi.wrapping_add(0x70);
    c.esi = add(c, c.esi, 0x64);
    push(c, m, c.esi)?;
    m.call(c, 0xbdc40, 0xbfb2b)
}

fn relative_matrix(c: &mut CpuAbi, m: &mut Guest, root: bool) -> Step {
    c.edx = c.esp.wrapping_add(0x20);
    push(c, m, c.edx)?;
    c.edx = c.ebp;
    c.ecx = c.esp.wrapping_add(if root { 0xc0 } else { 0x8c });
    m.call(c, 0x142a60, if root { 0xbfbf5 } else { 0xbfbb5 })
}

// The signed block size bounds the number of 32-byte orientations. A
// mask can skip a contiguous run without yielding to a matrix callback.
fn next_node(c: &mut CpuAbi, m: &mut Guest, mut advance: bool) -> Step {
    for _ in 0..=1024 {
        if advance {
            c.esi = arg(c, m, 16)?;
            c.eax = arg(c, m, 0x18)?;
            c.edi = c.edi.wrapping_add(1);
            c.esi = c.esi.wrapping_add(0x5c);
            c.ebp = c.ebp.wrapping_add(0x34);
            c.ebx = c.ebx.wrapping_add(0x20);
            cmp(c, c.edi, c.eax);
            m.set_u32(c.esp.wrapping_add(16), c.esi)?;
            if c.edi as i32 >= c.eax as i32 {
                return end_nodes(c, m);
            }
        }
        advance = true;
        c.eax = arg(c, m, 0xf4)?;
        logic_flags(c, c.eax);
        if c.eax != 0 {
            c.edx = 1u32.wrapping_shl(c.edi);
            c.ecx = sar(c, c.edi, 5);
            let selected = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)))? & c.edx;
            logic_flags(c, selected);
            if selected == 0 {
                continue;
            }
        }
        c.edx = arg(c, m, 0x1c)?;
        c.eax = m.u32(c.edx.wrapping_add(0x7c))?;
        c.ecx = arg(c, m, 16)?;
        c.ecx = signed_word(m, c.eax.wrapping_add(c.ecx).wrapping_add(4))?;
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            return relative_matrix(c, m, true);
        }
        c.edx = arg(c, m, 0x14)?;
        c.ecx = imul(c, c.ecx, 0x34);
        c.ecx = add(c, c.ecx, c.edx);
        c.eax = c.esp.wrapping_add(0x88);
        return m.call(c, 0x141590, 0xbfba2);
    }
    Err(invalid(c.edi))
}

fn end_nodes(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    finish(c, m)
}

fn finish(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esi = pop(c, m)?;
    release(c, 0xe0);
    m.ret(c, 4)
}
