//! An Euler axis plan has acceleration, cruise and braking intervals.
//! Keep each scalar rounding and comparison in the original order.
use super::*;
use SseOp::{AddSs, DivSs, MulSs, SubSs};

fn copy(c: &mut CpuAbi, to: usize, from: usize) {
    c.xmm[to] = c.xmm[from]
}

pub(super) fn advance_axis(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let done = m.u8(c.ecx)?;
    set_low(&mut c.eax, done);
    logic8(c, done);
    copy(c, 0, 5);
    copy(c, 1, 4);
    if done == 0 {
        c.xmm[7] = [0; 16];
        if above(c, 0x0c_7763, 3, 0)? {
            load(c, m, 2, at(c.ecx, 0x10))?;
            let accelerating = above(c, 0x0c_7771, 2, 0)?;
            load(c, m, 6, 0x45_dbbc)?;
            if accelerating {
                if !above(c, 0x0c_777e, 3, low(c, 2))? {
                    copy(c, 2, 3)
                }
                load(c, m, 1, at(c.ecx, 0xc))?;
                scalar(c, 0x0c_778d, MulSs, 1, low(c, 2))?;
                copy(c, 0, 1);
                scalar(c, 0x0c_7794, MulSs, 0, low(c, 6))?;
                scalar(c, 0x0c_7798, AddSs, 0, low(c, 4))?;
                scalar(c, 0x0c_779c, MulSs, 0, low(c, 2))?;
                scalar(c, 0x0c_77a0, AddSs, 0, low(c, 5))?;
                scalar(c, 0x0c_77a4, AddSs, 1, low(c, 4))?;
                scalar(c, 0x0c_77a8, SubSs, 3, low(c, 2))?;
            }
            if above(c, 0x0c_77ac, 3, 0)? {
                cruise(c, m)?
            }
        }
    }
    c.ecx = stack(c, m, 4)?;
    store(c, m, c.ecx, 0)?;
    store(c, m, c.edx, 1)?;
    m.ret(c, 4)
}

fn cruise(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load(c, m, 2, at(c.ecx, 0x14))?;
    if above(c, 0x0c_77b6, 2, 0)? {
        if !above(c, 0x0c_77bb, 3, low(c, 2))? {
            copy(c, 2, 3)
        }
        copy(c, 4, 2);
        scalar(c, 0x0c_77c8, MulSs, 4, low(c, 1))?;
        scalar(c, 0x0c_77cc, AddSs, 4, low(c, 0))?;
        copy(c, 0, 4);
        scalar(c, 0x0c_77d3, SubSs, 3, low(c, 2))?;
    }
    if !above(c, 0x0c_77d7, 3, 0)? {
        return Ok(());
    }
    load(c, m, 2, at(c.ecx, 0x1c))?;
    if above(c, 0x0c_77e1, 2, 0)? {
        let full = above(c, 0x0c_77e6, 3, low(c, 2))?;
        copy(c, 4, if full { 2 } else { 3 });
        load(c, m, 2, at(c.ecx, 0x18))?;
        scalar(c, 0x0c_77f8, MulSs, 2, low(c, 4))?;
        copy(c, 5, 2);
        scalar(c, 0x0c_77ff, MulSs, 5, low(c, 6))?;
        scalar(c, 0x0c_7803, AddSs, 5, low(c, 1))?;
        scalar(c, 0x0c_7807, MulSs, 5, low(c, 4))?;
        scalar(c, 0x0c_780b, AddSs, 5, low(c, 0))?;
        scalar(c, 0x0c_780f, AddSs, 2, low(c, 1))?;
        copy(c, 0, 5);
        copy(c, 1, 2);
        scalar(c, 0x0c_7819, SubSs, 3, low(c, 4))?;
    }
    if above(c, 0x0c_781d, 3, 0)? {
        set_low(&mut c.eax, 1)
    }
    Ok(())
}

pub(super) fn couple_axes(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ecx)?;
    let first = m.u8(c.eax)?;
    cmp8(c, first, 0);
    if first == 0 {
        let second = m.u8(c.ecx)?;
        cmp8(c, second, 0);
        if second == 0 && shorter_axis(c, m)? {
            synchronize(c, m)?
        }
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

/// Select the plan with the smaller total time and a positive first phase.
fn shorter_axis(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    load(c, m, 0, at(c.eax, 0x1c))?;
    load(c, m, 1, at(c.ecx, 0x1c))?;
    load(c, m, 2, at(c.eax, 0x10))?;
    c.xmm[3] = [0; 16];
    let can_adjust = above(c, 0x0c_75f5, 2, 0)?;
    scalar(c, 0x0c_75f8, AddSs, 0, m.u32(at(c.eax, 0x14))?)?;
    scalar(c, 0x0c_75fd, AddSs, 1, m.u32(at(c.ecx, 0x14))?)?;
    scalar(c, 0x0c_7602, AddSs, 0, m.u32(at(c.eax, 0x10))?)?;
    scalar(c, 0x0c_7607, AddSs, 1, m.u32(at(c.ecx, 0x10))?)?;
    if can_adjust && above(c, 0x0c_760e, 1, low(c, 0))? {
        scalar(c, 0x0c_7613, SubSs, 1, low(c, 0))?;
        store(c, m, c.esp, 1)?;
    } else {
        load(c, m, 2, at(c.ecx, 0x10))?;
        if !above(c, 0x0c_7623, 2, 0)? || !above(c, 0x0c_762c, 0, low(c, 1))? {
            return Ok(false);
        }
        scalar(c, 0x0c_7635, SubSs, 0, low(c, 1))?;
        c.eax = c.ecx;
        store(c, m, c.esp, 0)?;
    }
    logic(c, c.eax);
    Ok(c.eax != 0)
}

/// Solve for the time removed from acceleration and braking. Intermediate
/// results stay on the guest x87 stack until the rounded store. The shared
/// helper also records the exact instruction and operand on each operation.
fn synchronize(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let plan = c.eax;
    let delta = c.esp;
    let acceleration = local(c, 8);
    x87(c, m, 0x0c_7648, &[0xd9, 0x04, 0x24], delta)?;
    load(c, m, 0, at(plan, 0x10))?;
    let longer = above(c, 0x0c_7650, 0, m.u32(at(plan, 0x1c))?)?;
    // Scale cruise plus delay, then square it.
    x87(c, m, 0x0c_7654, &[0xd8, 0x40, 0x14], at(plan, 0x14))?;
    x87(c, m, 0x0c_7657, &[0xd8, 0x4c, 0x24, 8], acceleration)?;
    x87(c, m, 0x0c_765b, &[0xd9, 0xc0], 0)?;
    x87(c, m, 0x0c_765d, &[0xd8, 0xc9], 0)?;
    // Peak speed = abs(t * a + initial speed).
    x87(c, m, 0x0c_765f, &[0xd9, 0x40, 0x10], at(plan, 0x10))?;
    x87(c, m, 0x0c_7662, &[0xd8, 0x48, 0x0c], at(plan, 0xc))?;
    x87(c, m, 0x0c_7665, &[0xd8, 0x40, 8], at(plan, 8))?;
    x87(c, m, 0x0c_7668, &[0xd9, 0xe1], 0)?;
    x87(c, m, 0x0c_766a, &[0xd9, 0xc9], 0)?;
    x87(c, m, 0x0c_766c, &[0xd9, 0xc9], 0)?;
    // Complete the discriminant and take the positive root.
    x87(c, m, 0x0c_766e, &[0xd8, 0x0c, 0x24], delta)?;
    x87(c, m, 0x0c_7671, &[0xd9, 0xe0], 0)?;
    x87(c, m, 0x0c_7673, &[0xd8, 0x4c, 0x24, 8], acceleration)?;
    x87(
        c,
        m,
        0x0c_7677,
        &[0xd8, 0x0d, 0x10, 0xdc, 0x45, 0],
        0x45_dc10,
    )?;
    x87(c, m, 0x0c_767d, &[0xde, 0xe9], 0)?;
    x87(c, m, 0x0c_767f, &[0xd9, 0xfa], 0)?;
    x87(c, m, 0x0c_7681, &[0xd8, 0xe1], 0)?;
    x87(c, m, 0x0c_7683, &[0xd9, 0x44, 0x24, 8], acceleration)?;
    x87(c, m, 0x0c_7687, &[0xdc, 0xc0], 0)?;
    x87(c, m, 0x0c_7689, &[0xde, 0xf9], 0)?;
    x87(c, m, 0x0c_768b, &[0xd9, 0x5c, 0x24, 8], acceleration)?;
    x87(c, m, 0x0c_768f, &[0xdd, 0xd8], 0)?;
    load(c, m, 0, at(plan, if longer { 0x1c } else { 0x10 }))?;
    load(c, m, 1, acceleration)?;
    if above(c, 0x0c_76a5, 1, low(c, 0))? {
        load(c, m, 0, at(plan, 0x10))?;
        let capped = above(c, 0x0c_76af, 0, m.u32(at(plan, 0x1c))?)?;
        load(c, m, 1, at(plan, if capped { 0x1c } else { 0x10 }))?;
    }
    if !above(c, 0x0c_76c1, 1, 0)? {
        return Ok(());
    }
    load(c, m, 2, at(plan, 0x10))?;
    scalar(c, 0x0c_76cb, SubSs, 2, low(c, 1))?;
    copy(c, 0, 2);
    scalar(c, 0x0c_76d2, MulSs, 0, m.u32(at(plan, 0xc))?)?;
    scalar(c, 0x0c_76d7, AddSs, 0, m.u32(at(plan, 8))?)?;
    store(c, m, acceleration, 0)?;
    x87(c, m, 0x0c_76e2, &[0xd9, 0x44, 0x24, 8], acceleration)?;
    x87(c, m, 0x0c_76e6, &[0xd9, 0xe1], 0)?;
    x87(c, m, 0x0c_76e8, &[0xd9, 5, 0xdc, 0xdb, 0x45, 0], 0x45_dbdc)?;
    x87(c, m, 0x0c_76ee, &[0xdf, 0xf1], 0)?;
    x87(c, m, 0x0c_76f0, &[0xdd, 0xd8], 0)?;
    if c.eflags & 0x41 == 0 {
        m.set_u8(plan, 1)?;
        for off in [0x10, 0x1c, 0x14] {
            store(c, m, at(plan, off), 3)?
        }
        return Ok(());
    }
    store(c, m, at(plan, 0x10), 2)?;
    load(c, m, 2, at(plan, 0x1c))?;
    scalar(c, 0x0c_7714, SubSs, 2, low(c, 1))?;
    store(c, m, at(plan, 0x1c), 2)?;
    load(c, m, 2, at(plan, 0xc))?;
    scalar(c, 0x0c_7722, MulSs, 2, low(c, 1))?;
    copy(c, 3, 0);
    scalar(c, 0x0c_7729, MulSs, 3, m.u32(0x45_dc0c)?)?;
    scalar(c, 0x0c_7731, AddSs, 2, low(c, 3))?;
    scalar(c, 0x0c_7735, MulSs, 2, low(c, 1))?;
    scalar(c, 0x0c_7739, DivSs, 2, low(c, 0))?;
    store(c, m, at(plan, 0x14), 2)
}
