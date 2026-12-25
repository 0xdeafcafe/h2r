use super::*;

// ---- model scenes ----

/// The object table element of the datum handle in EAX is twelve bytes.
fn element(cpu: &mut CpuAbi, handle: u32) -> u32 {
    let index = handle & 0xffff;
    logic_flags(cpu, index);
    index.wrapping_mul(3)
}

pub(super) fn initialize_scene(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_0b96 => {
            push_at(cpu, mem, pc, cpu.edi)?;
            cpu.edi = cpu.ecx;
            call(cpu, mem, 0x2b_0b99, INITIALIZE_WIDGET, 0x2b_0b9e)
        }
        0x2b_0b9e => {
            push_at(cpu, mem, pc, 0x0200_01b3)?;
            call(cpu, mem, 0x2b_0ba3, 0x2b_0eeb, 0x2b_0ba8)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            ret(cpu, mem, 0x2b_0ba9, 0)
        }
    }
}

/// Start the animation `[ebp + 8]` on every named object of the scene.
pub(super) fn animate_objects(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_0eeb => {
            push_at(cpu, mem, pc, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            push_at(cpu, mem, 0x2b_0eee, cpu.ecx)?;
            cpu.eax = read(cpu, mem, 0x2b_0eef, cpu.edi.wrapping_add(0x70))?;
            if !test(cpu, cpu.eax) {
                return leave_ret(cpu, mem, 0x2b_0f72, 4);
            }
            cpu.ecx = read(cpu, mem, 0x2b_0ef6, cpu.eax.wrapping_add(0xc))?;
            logic_flags(cpu, cpu.ecx);
            if le(cpu.ecx, 0) {
                return leave_ret(cpu, mem, 0x2b_0f72, 4);
            }
            cpu.edx = read(cpu, mem, 0x2b_0efd, SCENARIO)?;
            push_at(cpu, mem, 0x2b_0f03, cpu.esi)?;
            cpu.esi = zero(cpu);
            logic_flags(cpu, cpu.ecx);
            write(cpu, mem, 0x2b_0f08, cpu.ebp.wrapping_sub(4), cpu.edx)?;
            push_at(cpu, mem, 0x2b_0f0d, cpu.ebx)?;
            cpu.ebx = zero(cpu);
            animate_next(cpu, mem)
        }
        0x2b_0f23 => {
            compare16(cpu, cpu.eax as u16, u16::MAX);
            if cpu.eax as u16 == u16::MAX {
                return animated(cpu, mem);
            }
            call(cpu, mem, 0x2b_0f29, PLACED_OBJECT, 0x2b_0f2e)
        }
        0x2b_0f2e => {
            compare(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return animated(cpu, mem);
            }
            cpu.edx = read(cpu, mem, 0x2b_0f33, OBJECT_TABLE)?;
            cpu.edx = read(cpu, mem, 0x2b_0f39, cpu.edx.wrapping_add(0x44))?;
            cpu.ecx = element(cpu, cpu.eax);
            let at = cpu
                .edx
                .wrapping_add(cpu.ecx.wrapping_mul(4))
                .wrapping_add(3);
            let flags = byte(cpu, mem, 0x2b_0f47, at)?;
            compare_byte(cpu, flags, 0);
            if flags != 0 {
                return animated(cpu, mem);
            }
            cpu.edx = read(cpu, mem, 0x2b_0f4e, cpu.ebp.wrapping_add(8))?;
            push_zero_and_call(cpu, mem)
        }
        _ => animated(cpu, mem),
    }
}

/// `fldz; push 2; push ecx; fstp [esp]`, then the animation call with a zero
/// blend time.
fn push_zero_and_call(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if let Some(stop) = pending(cpu, 0x2b_0f51) {
        return Ok(stop);
    }
    let code = fp::ld_const(&mut cpu.x87, 1);
    if let Some(stop) = x87_done(cpu, 0x2b_0f51, code, 0x1ee, None) {
        return Ok(stop);
    }
    pushes(cpu, mem, &[(0x2b_0f53, 2), (0x2b_0f55, cpu.ecx)])?;
    stop_on!(store_float(cpu, mem, 0x2b_0f56, cpu.esp, 0x11c));
    push_at(cpu, mem, 0x2b_0f59, cpu.eax)?;
    cpu.ecx = 0x0700_0101;
    call(cpu, mem, 0x2b_0f5f, 0x10_f5c0, 0x2b_0f64)
}

/// From the loop's head: look up the next entry that has a name.
fn animate_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loop {
        cpu.eax = read(cpu, mem, 0x2b_0f10, cpu.eax.wrapping_add(0x10))?;
        cpu.eax = add(cpu, cpu.eax, cpu.ebx);
        let name = byte(cpu, mem, 0x2b_0f15, cpu.eax)?;
        compare_byte(cpu, name, 0);
        if name != 0 {
            cpu.ecx = read(cpu, mem, 0x2b_0f1a, cpu.ebp.wrapping_sub(4))?;
            push_at(cpu, mem, 0x2b_0f1d, cpu.eax)?;
            return call(cpu, mem, 0x2b_0f1e, FIND_MARKER, 0x2b_0f23);
        }
        if !animation_step(cpu, mem)? {
            return animation_done(cpu, mem);
        }
    }
}

fn animated(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if animation_step(cpu, mem)? {
        animate_next(cpu, mem)
    } else {
        animation_done(cpu, mem)
    }
}

fn animation_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = read(cpu, mem, 0x2b_0f64, cpu.edi.wrapping_add(0x70))?;
    cpu.esi = inc(cpu, cpu.esi);
    cpu.ebx = add(cpu, cpu.ebx, 0x20);
    let count = read(cpu, mem, 0x2b_0f6b, cpu.eax.wrapping_add(0xc))?;
    compare(cpu, cpu.esi, count);
    Ok((cpu.esi as i32) < count as i32)
}

fn animation_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ebx = pop_at(cpu, mem, 0x2b_0f70)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_0f71)?;
    leave_ret(cpu, mem, 0x2b_0f72, 4)
}

/// Reset the placement of every named object and flag its definition.
pub(super) fn place_objects(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_0f76 => {
            pushes(cpu, mem, &[(pc, cpu.ecx), (0x2b_0f77, cpu.ecx)])?;
            cpu.eax = stack(cpu, mem, 0x2b_0f78, 0xc)?;
            cpu.eax = read(cpu, mem, 0x2b_0f7c, cpu.eax.wrapping_add(0x70))?;
            cpu.ecx = zero(cpu);
            let count = read(cpu, mem, 0x2b_0f81, cpu.eax.wrapping_add(0xc))?;
            compare(cpu, count, cpu.ecx);
            write(cpu, mem, 0x2b_0f84, cpu.esp.wrapping_add(4), cpu.ecx)?;
            if le(count, 0) {
                return placed_end(cpu, mem);
            }
            push_at(cpu, mem, 0x2b_0f8e, cpu.ebx)?;
            cpu.ebx = read(cpu, mem, 0x2b_0f8f, OBJECT_TABLE)?;
            pushes(
                cpu,
                mem,
                &[
                    (0x2b_0f95, cpu.ebp),
                    (0x2b_0f96, cpu.esi),
                    (0x2b_0f97, cpu.edi),
                ],
            )?;
            write(cpu, mem, 0x2b_0f98, cpu.esp.wrapping_add(0x10), cpu.ecx)?;
            place_next(cpu, mem)
        }
        0x2b_0fb4 => {
            compare16(cpu, cpu.eax as u16, u16::MAX);
            if cpu.eax as u16 == u16::MAX {
                return placed(cpu, mem);
            }
            call(cpu, mem, 0x2b_0fba, PLACED_OBJECT, 0x2b_0fbf)
        }
        0x2b_0fbf => {
            compare(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return placed(cpu, mem);
            }
            cpu.ecx = cpu.eax & 0xffff;
            logic_flags(cpu, cpu.ecx);
            cpu.ebp = cpu.ecx.wrapping_mul(3);
            cpu.ecx = read(cpu, mem, 0x2b_0fcf, cpu.ebx.wrapping_add(0x44))?;
            cpu.ebp = shift4(cpu, cpu.ebp, 2);
            let at = cpu.ecx.wrapping_add(cpu.ebp).wrapping_add(3);
            let flags = byte(cpu, mem, 0x2b_0fd5, at)?;
            compare_byte(cpu, flags, 0);
            if flags != 0 {
                return placed(cpu, mem);
            }
            cpu.edi = stack(cpu, mem, 0x2b_0fdc, 0x24)?;
            cpu.esi = stack(cpu, mem, 0x2b_0fe0, 0x20)?;
            push_at(cpu, mem, 0x2b_0fe4, cpu.eax)?;
            call(cpu, mem, 0x2b_0fe5, 0xb_acc0, 0x2b_0fea)
        }
        _ => {
            cpu.eax = read(cpu, mem, pc, cpu.ebx.wrapping_add(0x44))?;
            let at = cpu.eax.wrapping_add(cpu.ebp).wrapping_add(8);
            cpu.eax = read(cpu, mem, 0x2b_0fed, at)?;
            cpu.eax = read(cpu, mem, 0x2b_0ff1, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x2b_0ff3, TAGS)?;
            cpu.eax &= 0xffff;
            logic_flags(cpu, cpu.eax);
            cpu.eax = shift4(cpu, cpu.eax, 4);
            let at = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8);
            cpu.eax = read(cpu, mem, 0x2b_1001, at)?;
            let at = cpu.eax.wrapping_add(0x1c);
            let flags = read(cpu, mem, 0x2b_1005, at)? | 1;
            write(cpu, mem, 0x2b_1005, at, flags)?;
            logic_flags(cpu, flags);
            placed(cpu, mem)
        }
    }
}

/// `shl value, count` for a count above one.
pub(super) fn shift4(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags |= value >> (32 - count) & 1;
    cpu.eflags_defined &= !0x800;
    result
}

fn place_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loop {
        cpu.eax = read(cpu, mem, 0x2b_0f9c, cpu.eax.wrapping_add(0x10))?;
        let offset = stack(cpu, mem, 0x2b_0f9f, 0x10)?;
        cpu.eax = add(cpu, cpu.eax, offset);
        let name = byte(cpu, mem, 0x2b_0fa3, cpu.eax)?;
        compare_byte(cpu, name, 0);
        if name != 0 {
            cpu.ecx = read(cpu, mem, 0x2b_0fa8, SCENARIO)?;
            push_at(cpu, mem, 0x2b_0fae, cpu.eax)?;
            return call(cpu, mem, 0x2b_0faf, FIND_MARKER, 0x2b_0fb4);
        }
        if !placement_step(cpu, mem)? {
            return placement_done(cpu, mem);
        }
    }
}

fn placed(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if placement_step(cpu, mem)? {
        place_next(cpu, mem)
    } else {
        placement_done(cpu, mem)
    }
}

fn placement_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    count_up(cpu, mem, 0x2b_1009, cpu.esp.wrapping_add(0x14))?;
    cpu.eax = stack(cpu, mem, 0x2b_100d, 0x1c)?;
    cpu.eax = read(cpu, mem, 0x2b_1011, cpu.eax.wrapping_add(0x70))?;
    cpu.ecx = stack(cpu, mem, 0x2b_1014, 0x14)?;
    advance(cpu, mem, 0x2b_1018, cpu.esp.wrapping_add(0x10), 0x20)?;
    let count = read(cpu, mem, 0x2b_101d, cpu.eax.wrapping_add(0xc))?;
    compare(cpu, cpu.ecx, count);
    Ok((cpu.ecx as i32) < count as i32)
}

fn placement_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2b_1026)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_1027)?;
    cpu.ebp = pop_at(cpu, mem, 0x2b_1028)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_1029)?;
    placed_end(cpu, mem)
}

fn placed_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ecx = pop_at(cpu, mem, 0x2b_102a)?;
    cpu.ecx = pop_at(cpu, mem, 0x2b_102b)?;
    ret(cpu, mem, 0x2b_102c, 0xc)
}

/// Write the scene's origin to every named object.
pub(super) fn position_objects(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_102f => {
            push_at(cpu, mem, pc, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            push_at(cpu, mem, 0x2b_1032, cpu.ecx)?;
            cpu.eax = read(cpu, mem, 0x2b_1033, cpu.esi.wrapping_add(0x70))?;
            push_at(cpu, mem, 0x2b_1036, cpu.ebx)?;
            cpu.ebx = read(cpu, mem, 0x2b_1037, SCENARIO)?;
            push_at(cpu, mem, 0x2b_103d, cpu.edi)?;
            cpu.edi = zero(cpu);
            let count = read(cpu, mem, 0x2b_1040, cpu.eax.wrapping_add(0xc))?;
            compare(cpu, count, cpu.edi);
            if le(count, 0) {
                return positioning_done(cpu, mem);
            }
            write(cpu, mem, 0x2b_1045, cpu.ebp.wrapping_sub(4), cpu.edi)?;
            position_next(cpu, mem)
        }
        0x2b_105b => {
            compare16(cpu, cpu.eax as u16, u16::MAX);
            if cpu.eax as u16 == u16::MAX {
                return positioned(cpu, mem);
            }
            call(cpu, mem, 0x2b_1061, PLACED_OBJECT, 0x2b_1066)
        }
        _ => {
            compare(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return positioned(cpu, mem);
            }
            cpu.ecx = read(cpu, mem, 0x2b_106b, OBJECT_TABLE)?;
            cpu.ecx = read(cpu, mem, 0x2b_1071, cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = element(cpu, cpu.eax);
            cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
            let flags = byte(cpu, mem, 0x2b_107f, cpu.eax.wrapping_add(3))?;
            compare_byte(cpu, flags, 0);
            if flags == 0 {
                cpu.ecx = read(cpu, mem, 0x2b_1085, cpu.ebp.wrapping_add(8))?;
                cpu.eax = read(cpu, mem, 0x2b_1088, cpu.eax.wrapping_add(8))?;
                cpu.ecx = read(cpu, mem, 0x2b_108b, cpu.ecx)?;
                write(cpu, mem, 0x2b_108d, cpu.eax.wrapping_add(0x24), cpu.ecx)?;
            }
            positioned(cpu, mem)
        }
    }
}

fn position_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loop {
        cpu.eax = read(cpu, mem, 0x2b_1048, cpu.eax.wrapping_add(0x10))?;
        let offset = read(cpu, mem, 0x2b_104b, cpu.ebp.wrapping_sub(4))?;
        cpu.eax = add(cpu, cpu.eax, offset);
        let name = byte(cpu, mem, 0x2b_104e, cpu.eax)?;
        compare_byte(cpu, name, 0);
        if name != 0 {
            push_at(cpu, mem, 0x2b_1053, cpu.eax)?;
            cpu.ecx = cpu.ebx;
            return call(cpu, mem, 0x2b_1056, FIND_MARKER, 0x2b_105b);
        }
        if !position_step(cpu, mem)? {
            return positioning_done(cpu, mem);
        }
    }
}

fn positioned(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if position_step(cpu, mem)? {
        position_next(cpu, mem)
    } else {
        positioning_done(cpu, mem)
    }
}

fn position_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = read(cpu, mem, 0x2b_1090, cpu.esi.wrapping_add(0x70))?;
    advance(cpu, mem, 0x2b_1093, cpu.ebp.wrapping_sub(4), 0x20)?;
    cpu.edi = inc(cpu, cpu.edi);
    let count = read(cpu, mem, 0x2b_1098, cpu.eax.wrapping_add(0xc))?;
    compare(cpu, cpu.edi, count);
    Ok((cpu.edi as i32) < count as i32)
}

fn positioning_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2b_109d)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_109e)?;
    leave_ret(cpu, mem, 0x2b_109f, 4)
}

/// Show the scene when its player count matches, and lay out its four
/// object groups.
pub(super) fn update_scene(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_10a3 => {
            frame(cpu, mem, pc, 0x30)?;
            push_at(cpu, mem, 0x2b_10a9, cpu.edi)?;
            cpu.edi = cpu.eax;
            set_al(cpu, 0);
            zero(cpu);
            if test(cpu, cpu.edi) {
                let count = byte(cpu, mem, 0x2b_10b2, cpu.edi.wrapping_add(4))?;
                cpu.eax = count as i8 as u32;
                let wanted = read(cpu, mem, 0x2b_10b6, cpu.ebp.wrapping_add(8))?;
                compare(cpu, wanted, cpu.eax);
                set_al(cpu, (wanted == cpu.eax).into());
            }
            let shown = cpu.eax as u8;
            logic8(cpu, shown);
            set_byte(cpu, mem, 0x2b_10be, cpu.ebx.wrapping_add(0x6e), shown)?;
            if shown == 0 {
                return scene_done(cpu, mem);
            }
            pushes(
                cpu,
                mem,
                &[(0x2b_10c3, cpu.esi), (0x2b_10c4, 0), (0x2b_10c6, u32::MAX)],
            )?;
            cpu.esi = cpu.ebp.wrapping_sub(0x30);
            call(cpu, mem, 0x2b_10cb, 0x7_f790, 0x2b_10d0)
        }
        0x2b_10d0 => {
            cpu.edi = add(cpu, cpu.edi, 5);
            push_at(cpu, mem, 0x2b_10d3, cpu.edi)?;
            cpu.esi = cpu.ebx;
            call(cpu, mem, 0x2b_10d6, 0x2b_102f, 0x2b_10db)
        }
        0x2b_10db => place_group(cpu, mem, pc, 0x30, 0),
        0x2b_10e7 => place_group(cpu, mem, pc, 0x24, 1),
        0x2b_10f3 => place_group(cpu, mem, pc, 0x18, 2),
        0x2b_10ff => place_group(cpu, mem, pc, 0xc, 3),
        _ => {
            cpu.esi = pop_at(cpu, mem, pc)?;
            scene_done(cpu, mem)
        }
    }
}

fn place_group(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, local: u32, group: u32) -> Out {
    cpu.eax = cpu.ebp.wrapping_sub(local);
    pushes(
        cpu,
        mem,
        &[(pc + 3, cpu.eax), (pc + 4, group), (pc + 6, cpu.ebx)],
    )?;
    call(cpu, mem, pc + 7, PLACE_OBJECTS, pc + 0xc)
}

fn scene_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2b_110c)?;
    leave_ret(cpu, mem, 0x2b_110d, 4)
}
