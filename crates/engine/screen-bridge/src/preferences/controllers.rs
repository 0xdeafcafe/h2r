use super::*;

/// Focuses the row of the saved stick preset, then the base post-initialize.
pub(super) fn controller_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2b_467a {
        cpu.ecx = cpu.esi;
        cpu.esi = pop_at(cpu, mem, 0x2b_467c)?;
        return jump(cpu, 0x2b_467d, POST_INITIALIZE);
    }
    cpu.eax = byte(cpu, mem, pc, STICK_PRESET)?.into();
    push_at(cpu, mem, 0x2b_4644, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = 0;
    zero_flags(cpu);
    sub_flags(cpu, cpu.eax, 0, 32);
    let preset = cpu.eax;
    let row = if preset == 0 {
        0
    } else {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            1
        } else {
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax == 0 {
                2
            } else {
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 { 3 } else { 0 }
            }
        }
    };
    cpu.eax = cpu.esi.wrapping_add(0x614);
    push_at(cpu, mem, 0x2b_4674, row)?;
    call(cpu, mem, 0x2b_4675, FOCUS_ITEM, 0x2b_467a)
}

pub(super) fn controller_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    // Return address, the write's address, its value and the next call.
    const ROWS: [(u32, u32, Option<u16>, Option<u32>); 6] = [
        (0x2b_492e, 0x2b_493b, None, Some(0x2b_4941)),
        (0x2b_4949, 0x2b_4951, Some(1), Some(0x2b_4958)),
        (0x2b_4960, 0x2b_4968, Some(2), Some(0x2b_496f)),
        (0x2b_4977, 0x2b_497f, Some(3), Some(0x2b_4986)),
        (0x2b_498e, 0x2b_4996, Some(4), Some(0x2b_499d)),
        (0x2b_49a5, 0x2b_49ad, Some(5), None),
    ];
    match pc {
        0x2b_48c2 => list_base(cpu, mem, pc),
        0x2b_48cf => build_items(cpu, mem, pc, 5, 0x45_b778),
        0x2b_48ed => {
            push_at(cpu, mem, pc, 4)?;
            cpu.edi = cpu.esi.wrapping_add(0x308);
            for (at, field) in [(0x2b_48f5, 8), (0x2b_48f9, 4), (0x2b_48fd, 0xc)] {
                let slot = cpu.edi.wrapping_add(field);
                read(cpu, mem, at, slot)?;
                write(cpu, mem, at, slot, 0)?;
                zero_flags(cpu);
            }
            push_at(cpu, mem, 0x2b_4901, 0x45_b8b0)?;
            push_at(cpu, mem, 0x2b_4906, 6)?;
            cpu.eax = pop_at(cpu, mem, 0x2b_4908)?;
            write(cpu, mem, 0x2b_4909, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x2b_490f, cpu.edi.wrapping_add(0x10), cpu.esi)?;
            write(cpu, mem, 0x2b_4912, cpu.edi.wrapping_add(0x14), 0x2b_4a4d)?;
            call(cpu, mem, 0x2b_4919, NEW_DATA, 0x2b_491e)
        }
        0x2b_491e => {
            write(cpu, mem, pc, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x2b_4921, VALIDATE, 0x2b_4926)
        }
        0x2b_4926 => add_row(cpu, mem, pc),
        _ => {
            let Some((_, write_pc, value, next)) = ROWS.into_iter().find(|row| row.0 == pc) else {
                cpu.edi = pop_at(cpu, mem, 0x2b_49c1)?;
                cpu.eax = cpu.esi;
                cpu.ebx = pop_at(cpu, mem, 0x2b_49c4)?;
                return ret(cpu, mem, 0x2b_49c5, 4);
            };
            cpu.ebx = 0xffff;
            set_row(cpu, mem, pc, write_pc, value)?;
            match next {
                Some(at) => add_row(cpu, mem, at),
                None => add_list(cpu, mem, 0x2b_49bc, cpu.edi),
            }
        }
    }
}

/// A screen's table of item words and label ids, built below EBP.
struct Items {
    entry: u32,
    size: u32,
    count: u32,
    /// Whether the last word is preset to `-1` before the pushes.
    preset: bool,
    /// Instruction, offset from EBP, value and whether it is a word.
    fields: &'static [(u32, u32, u32, bool)],
    /// The address of the call.
    at: u32,
}

/// `format_item`: builds the table and hands it to the list formatter.
fn items(v: &Items, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc != v.entry {
        return leave_ret(cpu, mem, v.at + 5, 8);
    }
    frame(cpu, mem, pc, v.size)?;
    let first = cpu.ebp.wrapping_sub(v.size);
    let and = pc + 6;
    word(cpu, mem, and, first)?;
    set_word(cpu, mem, and, first, 0)?;
    zero_flags(cpu);
    let mut push = pc + 0xb;
    if v.preset {
        let slot = cpu.ebp.wrapping_sub(8);
        word(cpu, mem, push, slot)?;
        set_word(cpu, mem, push, slot, 0xffff)?;
        logic_flags(cpu, u32::MAX);
        push += 5;
    }
    push_at(cpu, mem, push, v.count)?;
    push_at(cpu, mem, push + 2, 0)?;
    push_at(cpu, mem, push + 4, cpu.ecx)?;
    cpu.ecx = read(cpu, mem, push + 5, cpu.ebp.wrapping_add(8))?;
    cpu.eax = first;
    for &(at, down, value, short) in v.fields {
        let slot = cpu.ebp.wrapping_sub(down);
        if short {
            set_word(cpu, mem, at, slot, value as u16)?;
        } else {
            write(cpu, mem, at, slot, value)?;
        }
    }
    call(cpu, mem, v.at, FORMAT_ITEMS, v.at + 5)
}

pub(super) fn controller_items(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const V: Items = Items {
        entry: 0x2b_49e6,
        size: 0x30,
        count: 6,
        preset: false,
        fields: &[
            (0x2b_49fc, 0x2c, 0x1300_03dd, false),
            (0x2b_4a03, 0x28, 1, true),
            (0x2b_4a09, 0x24, 0x0f00_03de, false),
            (0x2b_4a10, 0x20, 2, true),
            (0x2b_4a16, 0x1c, 0x1000_03df, false),
            (0x2b_4a1d, 0x18, 3, true),
            (0x2b_4a23, 0x14, 0x0b00_03e0, false),
            (0x2b_4a2a, 0x10, 4, true),
            (0x2b_4a30, 0x0c, 0x0b00_03e1, false),
            (0x2b_4a37, 0x08, 5, true),
            (0x2b_4a3d, 0x04, 0x0900_03e2, false),
        ],
        at: 0x2b_4a44,
    };
    items(&V, pc, cpu, mem)
}

pub(super) fn team_items(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const V: Items = Items {
        entry: 0x2b_4dcd,
        size: 0x48,
        count: 9,
        preset: true,
        fields: &[
            (0x2b_4de8, 0x44, 0x0300_01be, false),
            (0x2b_4def, 0x40, 1, true),
            (0x2b_4df5, 0x3c, 0x0400_01bf, false),
            (0x2b_4dfc, 0x38, 2, true),
            (0x2b_4e02, 0x34, 0x0500_01c0, false),
            (0x2b_4e09, 0x30, 3, true),
            (0x2b_4e0f, 0x2c, 0x0600_01c1, false),
            (0x2b_4e16, 0x28, 4, true),
            (0x2b_4e1c, 0x24, 0x0600_01c2, false),
            (0x2b_4e23, 0x20, 5, true),
            (0x2b_4e29, 0x1c, 0x0600_01c3, false),
            (0x2b_4e30, 0x18, 6, true),
            (0x2b_4e36, 0x14, 0x0500_01c4, false),
            (0x2b_4e3d, 0x10, 7, true),
            (0x2b_4e43, 0x0c, 0x0400_01c5, false),
            (0x2b_4e4a, 0x04, 0x0900_01c6, false),
        ],
        at: 0x2b_4e51,
    };
    items(&V, pc, cpu, mem)
}

pub(super) fn privacy_items(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const V: Items = Items {
        entry: 0x2b_52e4,
        size: 0x18,
        count: 3,
        preset: false,
        fields: &[
            (0x2b_52fa, 0x14, 0x0400_0201, false),
            (0x2b_5301, 0x10, 1, true),
            (0x2b_5307, 0x0c, 0x0f00_0202, false),
            (0x2b_530e, 0x08, 2, true),
            (0x2b_5314, 0x04, 0x0600_0203, false),
        ],
        at: 0x2b_531b,
    };
    items(&V, pc, cpu, mem)
}

/// Opens the sub-screen of the focused controller settings row.
pub(super) fn controller_select(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let ebp = cpu.ebp;
    match pc {
        0x2b_4a4d => {
            frame(cpu, mem, pc, 0x200)?;
            cpu.eax = read(cpu, mem, 0x2b_4a56, cpu.ebp.wrapping_add(0xc))?;
            cpu.eax = read(cpu, mem, 0x2b_4a59, cpu.eax)?;
            sub_flags(cpu, cpu.eax, u32::MAX, 32);
            push_at(cpu, mem, 0x2b_4a5e, cpu.esi)?;
            cpu.esi = cpu.ecx;
            if cpu.eax == u32::MAX {
                cpu.esi = pop_at(cpu, mem, 0x2b_4b3e)?;
                return leave_ret(cpu, mem, 0x2b_4b3f, 8);
            }
            cpu.ecx = read(cpu, mem, 0x2b_4a67, cpu.esi.wrapping_add(0x70))?;
            cpu.ecx = read(cpu, mem, 0x2b_4a6a, cpu.ecx.wrapping_add(0x44))?;
            let slot = cpu.ebp.wrapping_sub(0x14);
            read(cpu, mem, 0x2b_4a6d, slot)?;
            write(cpu, mem, 0x2b_4a6d, slot, 0)?;
            zero_flags(cpu);
            push_at(cpu, mem, 0x2b_4a71, cpu.ebx)?;
            cpu.eax &= 0xffff;
            logic_flags(cpu, cpu.eax);
            push_at(cpu, mem, 0x2b_4a77, cpu.edi)?;
            cpu.edi = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
            virtual_call(cpu, mem, 0x2b_4a7b, cpu.esi, 0x30, 0x2b_4a82)
        }
        0x2b_4a82 => {
            cpu.ebx = cpu.eax;
            virtual_call(cpu, mem, 0x2b_4a84, cpu.esi, 0x2c, 0x2b_4a8b)
        }
        0x2b_4a8b => {
            push_at(cpu, mem, pc, 0)?;
            push_at(cpu, mem, 0x2b_4a8d, cpu.ebx)?;
            push_at(cpu, mem, 0x2b_4a8e, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x2b_4a8f, ebp.wrapping_add(8))?;
            cpu.eax = read(cpu, mem, 0x2b_4a92, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x2b_4a94, cpu.eax.wrapping_add(4))?;
            cpu.edx = 0;
            zero_flags(cpu);
            inc_flags(cpu, 0);
            cpu.edx = 1;
            shift_edx(cpu);
            cpu.eax &= 0xffff_0000;
            zero_flags(cpu);
            cpu.ecx = ebp.wrapping_sub(0x20);
            push_at(cpu, mem, 0x2b_4aa2, cpu.edx)?;
            cpu.edx = 0;
            zero_flags(cpu);
            call(cpu, mem, 0x2b_4aa5, BIND_LOADER, 0x2b_4aaa)
        }
        0x2b_4aaa => {
            cpu.eax = word(cpu, mem, pc, cpu.edi.wrapping_add(2))? as i16 as u32;
            sub_flags(cpu, cpu.eax, cpu.edx, 32);
            cpu.eax = cpu.eax.wrapping_sub(cpu.edx);
            let loaders = [
                (0x2b_4aee, 0x2b_42b6),
                (0x2b_4ae5, 0x2b_45a7),
                (0x2b_4adc, 0x2b_43d5),
                (0x2b_4ad3, 0x2b_44c3),
                (0x2b_4aca, 0x2b_46e4),
                (0x2b_4ac1, 0x2b_47e5),
            ];
            let slot = ebp.wrapping_sub(4);
            for (i, (at, loader)) in loaders.into_iter().enumerate() {
                if i != 0 {
                    cpu.eax = dec(cpu, cpu.eax);
                }
                if cpu.eax == 0 {
                    write(cpu, mem, at, slot, loader)?;
                    break;
                }
            }
            let loader = read(cpu, mem, 0x2b_4af5, slot)?;
            sub_flags(cpu, loader, 0, 32);
            if loader == 0 {
                return controller_done(cpu, mem);
            }
            let dialog = read(cpu, mem, 0x2b_4afb, PENDING_DIALOG)?;
            sub_flags(cpu, dialog, u32::MAX, 32);
            if dialog != u32::MAX {
                return call(cpu, mem, 0x2b_4b04, 0x14_8bff, 0x2b_4b09);
            }
            controller_profile(cpu, mem)
        }
        0x2b_4b09 => controller_profile(cpu, mem),
        0x2b_4b10 => {
            cpu.ecx = cpu.eax;
            cpu.ebx = ebp.wrapping_add(0xc);
            cpu.eax = ebp.wrapping_sub(0x200);
            call(cpu, mem, 0x2b_4b1b, 0x18_fc44, 0x2b_4b20)
        }
        0x2b_4b20 => {
            let value = read(cpu, mem, pc, ebp.wrapping_add(0xc))?;
            push_at(cpu, mem, pc, value)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2b_4b25, 0x1a_2c81, 0x2b_4b2a)
        }
        0x2b_4b2a => {
            cpu.edx = ebp.wrapping_sub(0x200);
            call(cpu, mem, 0x2b_4b30, 0x14_8ada, 0x2b_4b35)
        }
        0x2b_4b35 => {
            cpu.eax = ebp.wrapping_sub(0x20);
            push_at(cpu, mem, 0x2b_4b38, cpu.eax)?;
            let target = read(cpu, mem, 0x2b_4b39, ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x2b_4b39, target, 0x2b_4b3c)
        }
        _ => controller_done(cpu, mem),
    }
}

/// From `0x2b4b09`.
fn controller_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = cpu.esi;
    call(cpu, mem, 0x2b_4b0b, 0x1a_2c81, 0x2b_4b10)
}

/// From `0x2b4b3c`.
fn controller_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2b_4b3c)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_4b3d)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_4b3e)?;
    leave_ret(cpu, mem, 0x2b_4b3f, 8)
}
