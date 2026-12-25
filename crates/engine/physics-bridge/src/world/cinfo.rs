//! `hkWorldCinfo`: its default values, and building a world from one.

use super::*;

/// Allocates a 0x260-byte world and constructs it from the argument.
pub(super) fn create_world(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x31_1140 => {
            enter_frame(cpu, mem, pc, REFERENCES[4])?;
            push_at(cpu, mem, 0x31_1155, cpu.ecx)?;
            cpu.ecx = read(cpu, mem, 0x31_1156, MEMORY)?;
            cpu.eax = read(cpu, mem, 0x31_115c, cpu.ecx)?;
            push_at(cpu, mem, 0x31_115e, 0x2a)?;
            push_at(cpu, mem, 0x31_1160, 0x260)?;
            virtual_call(cpu, mem, 0x31_1165, cpu.eax, 0x10, 0x31_1168)
        }
        0x31_1168 => {
            set_word(cpu, mem, pc, cpu.eax.wrapping_add(4), 0x260)?;
            write(cpu, mem, 0x31_116e, cpu.esp, cpu.eax)?;
            cpu.ecx = stack(cpu, mem, 0x31_1171, 0x14)?;
            push_at(cpu, mem, 0x31_1175, 0x4f4c)?;
            push_at(cpu, mem, 0x31_117a, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            write(cpu, mem, 0x31_117d, cpu.esp.wrapping_add(0x14), 0)?;
            call(cpu, mem, 0x31_1185, CONSTRUCT_WORLD, 0x31_118a)
        }
        _ => {
            cpu.ecx = stack(cpu, mem, 0x31_118a, 4)?;
            write(cpu, mem, 0x31_118e, cpu.fs_base, cpu.ecx)?;
            cpu.esp = add(cpu, cpu.esp, 0x10);
            ret(cpu, mem, 0x31_1198, 0)
        }
    }
}

/// Stores each `(instruction, offset, value)` into the info at EAX.
fn fields<const N: usize>(cpu: &mut CpuAbi, mem: &mut Guest, fields: [(u32, u32, u32); N]) -> Done {
    for (pc, offset, value) in fields {
        write(cpu, mem, pc, cpu.eax.wrapping_add(offset), value)?;
    }
    Ok(())
}

fn flag(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, offset: u32, value: u32) -> Done {
    set_byte(cpu, mem, pc, cpu.eax.wrapping_add(offset), value as u8)
}

pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eip = pc;
    cpu.eax = cpu.ecx;
    cpu.ecx = zero(cpu);
    fields(
        cpu,
        mem,
        [
            (0x31_11d4, 0, 0),
            (0x31_11d6, 4, 0xc11c_cccd),
            (0x31_11dd, 8, 0),
            (0x31_11e0, 0xc, 0),
            (0x31_11e3, 0x14, 0x400),
        ],
    )?;
    push_at(cpu, mem, 0x31_11ea, cpu.esi)?;
    set_dl(cpu, 1);
    flag(cpu, mem, 0x31_11ed, 0x10, cpu.edx)?;
    cpu.esi = 0xc3fa_0000;
    fields(
        cpu,
        mem,
        [
            (0x31_11f5, 0x20, cpu.esi),
            (0x31_11f8, 0x24, cpu.esi),
            (0x31_11fb, 0x28, cpu.esi),
            (0x31_11fe, 0x2c, 0),
        ],
    )?;
    cpu.esi = 0x43fa_0000;
    fields(
        cpu,
        mem,
        [
            (0x31_1206, 0x30, cpu.esi),
            (0x31_1209, 0x34, cpu.esi),
            (0x31_120c, 0x38, cpu.esi),
            (0x31_120f, 0x3c, 0),
        ],
    )?;
    cpu.esi = 0x3e4c_cccd;
    fields(cpu, mem, [(0x31_1217, 0x40, 0)])?;
    flag(cpu, mem, 0x31_121a, 0x50, 0)?;
    flag(cpu, mem, 0x31_121d, 0x51, 0)?;
    cpu.ecx = 0x3c23_d70a;
    fields(
        cpu,
        mem,
        [
            (0x31_1225, 0x6c, cpu.esi),
            (0x31_1228, 0x88, cpu.esi),
            (0x31_122e, 0x44, 0x3f19_999a),
            (0x31_1235, 0x48, 0x3f80_0000),
            (0x31_123c, 0x4c, 4),
            (0x31_1243, 0x54, 0xbcf5_c28f),
            (0x31_124a, 0x58, 0x3e99_999a),
            (0x31_1251, 0x5c, 0x3a83_126f),
            (0x31_1258, 0x60, 0x3dcc_cccd),
        ],
    )?;
    flag(cpu, mem, 0x31_125f, 0x64, cpu.edx)?;
    fields(
        cpu,
        mem,
        [
            (0x31_1262, 0x68, 0x3d4c_cccd),
            (0x31_1269, 0x70, cpu.ecx),
            (0x31_126c, 0x74, 0x3f7f_be77),
        ],
    )?;
    flag(cpu, mem, 0x31_1273, 0x78, cpu.edx)?;
    fields(
        cpu,
        mem,
        [(0x31_1276, 0x7c, cpu.ecx), (0x31_1279, 0x80, 0x14)],
    )?;
    flag(cpu, mem, 0x31_1283, 0x84, cpu.edx)?;
    fields(cpu, mem, [(0x31_1289, 0x8c, 0x4120_0000)])?;
    cpu.esi = pop_at(cpu, mem, 0x31_1293)?;
    ret(cpu, mem, 0x31_1294, 0)
}

/// `mov dl, value`.
fn set_dl(cpu: &mut CpuAbi, value: u8) {
    cpu.edx = cpu.edx & !0xff | u32::from(value);
}
