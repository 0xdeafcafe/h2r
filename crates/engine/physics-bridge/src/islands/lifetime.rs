//! Construction, destruction and the array releases. Arrays release their
//! storage through the allocator's `+0x14` only while the capacity's high
//! bit is clear.

use super::*;

/// One owned array of the destructor: its capacity word (data is eight bytes
/// before), element shift, unwind state and instruction addresses.
struct Owned {
    capacity: u32,
    shift: u32,
    state: u8,
    /// Load, state store, data load, allocator load, table load, the three
    /// pushes and the call.
    at: [u32; 9],
}

const OWNED: [Owned; 6] = [
    Owned {
        capacity: 0x94,
        shift: 3,
        state: 7,
        at: [
            0x31_72ad, 0x31_72b5, 0x31_72bf, 0x31_72c5, 0x31_72cb, 0x31_72d2, 0x31_72d7, 0x31_72d8,
            0x31_72d9,
        ],
    },
    Owned {
        capacity: 0x88,
        shift: 3,
        state: 6,
        at: [
            0x31_72dc, 0x31_72e4, 0x31_72eb, 0x31_72f1, 0x31_72f7, 0x31_72fe, 0x31_7303, 0x31_7304,
            0x31_7305,
        ],
    },
    Owned {
        capacity: 0x7c,
        shift: 3,
        state: 5,
        at: [
            0x31_7308, 0x31_730d, 0x31_7314, 0x31_7317, 0x31_731d, 0x31_7324, 0x31_7329, 0x31_732a,
            0x31_732b,
        ],
    },
    Owned {
        capacity: 0x70,
        shift: 4,
        state: 4,
        at: [
            0x31_732e, 0x31_7333, 0x31_733a, 0x31_733d, 0x31_7343, 0x31_734a, 0x31_734f, 0x31_7350,
            0x31_7351,
        ],
    },
    Owned {
        capacity: 0x60,
        shift: 2,
        state: 3,
        at: [
            0x31_7354, 0x31_7359, 0x31_7360, 0x31_7363, 0x31_7369, 0x31_7370, 0x31_7375, 0x31_7376,
            0x31_7377,
        ],
    },
    Owned {
        capacity: 0x54,
        shift: 2,
        state: 2,
        at: [
            0x31_737a, 0x31_737f, 0x31_7386, 0x31_7389, 0x31_738f, 0x31_7396, 0x31_739b, 0x31_739c,
            0x31_739d,
        ],
    },
];

const BASE_TABLE: u32 = 0x45_2c30;
const ISLAND_TABLE: u32 = 0x41_4fd0;
const LISTENER_BASE_TABLE: u32 = 0x41_387c;
const LISTENER_TABLE: u32 = 0x41_4fc4;

/// Frees an array of 48-byte elements.
pub(super) fn release_elements(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x31_6da0 {
        cpu.edx = cpu.ecx;
        cpu.eax = read(cpu, mem, 0x31_6da2, cpu.edx.wrapping_add(8))?;
        test(cpu, cpu.eax);
        if (cpu.eax as i32) < 0 {
            return ret(cpu, mem, 0x31_6dc7, 0);
        }
        cpu.ecx = read(cpu, mem, 0x31_6da9, MEMORY)?;
        cpu.edx = read(cpu, mem, 0x31_6daf, cpu.edx)?;
        push_at(cpu, mem, 0x31_6db1, cpu.esi)?;
        cpu.esi = read(cpu, mem, 0x31_6db2, cpu.ecx)?;
        cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
        cpu.eax = cpu.eax.wrapping_mul(3);
        push_at(cpu, mem, 0x31_6dbc, 0x12)?;
        cpu.eax = shl(cpu, cpu.eax, 4);
        push_at(cpu, mem, 0x31_6dc1, cpu.eax)?;
        push_at(cpu, mem, 0x31_6dc2, cpu.edx)?;
        return virtual_call(cpu, mem, 0x31_6dc3, cpu.esi, 0x14, 0x31_6dc6);
    }
    cpu.esi = pop_at(cpu, mem, 0x31_6dc6)?;
    ret(cpu, mem, 0x31_6dc7, 0)
}

/// Links an unwind frame: `fs:[0]`, state -1 and the handler.
fn enter_frame(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    handler: u32,
    pcs: [u32; 4],
) -> Result<(), GuestFault> {
    push_at(cpu, mem, pcs[0], u32::MAX)?;
    push_at(cpu, mem, pcs[1], handler)?;
    cpu.eax = read(cpu, mem, pcs[2], cpu.fs_base)?;
    push_at(cpu, mem, pcs[2] + 6, cpu.eax)?;
    write(cpu, mem, pcs[3], cpu.fs_base, cpu.esp)
}

/// Releases a buffer of 48-byte elements: from the allocator's stack when it
/// came from there, and its own storage when it was spilled.
pub(super) fn release_buffer(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_7100 => {
            enter_frame(
                cpu,
                mem,
                REFERENCES[0],
                [0x31_7100, 0x31_7102, 0x31_7107, 0x31_710e],
            )?;
            push_at(cpu, mem, 0x31_7115, cpu.ecx)?;
            push_at(cpu, mem, 0x31_7116, cpu.esi)?;
            cpu.esi = cpu.ecx;
            push_at(cpu, mem, 0x31_7119, cpu.edi)?;
            write(cpu, mem, 0x31_711a, cpu.esp.wrapping_add(8), cpu.esi)?;
            cpu.eax = read(cpu, mem, 0x31_711e, cpu.esi.wrapping_add(0x10))?;
            cpu.edx = read(cpu, mem, 0x31_7121, cpu.esi.wrapping_add(0xc))?;
            cpu.ecx = read(cpu, mem, 0x31_7124, MEMORY)?;
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.eax = add(cpu, cpu.eax, 0xf);
            cpu.eax = and(cpu, cpu.eax, 0xffff_fff0);
            write(cpu, mem, 0x31_7136, cpu.esp.wrapping_add(0x14), 0)?;
            if cpu.eax != 0 {
                cpu.edi = read(cpu, mem, 0x31_7140, cpu.ecx.wrapping_add(0x14))?;
                sub_flags(cpu, cpu.edx, cpu.edi, 32);
                if cpu.edx == cpu.edi || !test(cpu, cpu.edi) {
                    cpu.edi = read(cpu, mem, 0x31_714b, cpu.ecx)?;
                    push_at(cpu, mem, 0x31_714d, cpu.eax)?;
                    push_at(cpu, mem, 0x31_714e, cpu.edx)?;
                    return virtual_call(cpu, mem, 0x31_714f, cpu.edi, 0x28, 0x31_7152);
                }
            }
            cpu.edi = read(cpu, mem, 0x31_7154, cpu.ecx.wrapping_add(8))?;
            cpu.edx = read(cpu, mem, 0x31_7157, cpu.ecx.wrapping_add(0xc))?;
            cpu.edi = sub(cpu, cpu.edi, cpu.eax);
            cpu.edx = add(cpu, cpu.edx, cpu.eax);
            write(cpu, mem, 0x31_715e, cpu.ecx.wrapping_add(8), cpu.edi)?;
            write(cpu, mem, 0x31_7161, cpu.ecx.wrapping_add(0xc), cpu.edx)?;
            release_spill(cpu, mem)
        }
        0x31_7152 => release_spill(cpu, mem),
        _ => leave_release(cpu, mem),
    }
}

fn release_spill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = read(cpu, mem, 0x31_7164, cpu.esi.wrapping_add(8))?;
    test(cpu, cpu.eax);
    write(cpu, mem, 0x31_7169, cpu.esp.wrapping_add(0x14), u32::MAX)?;
    if (cpu.eax as i32) < 0 {
        return leave_release(cpu, mem);
    }
    cpu.ecx = read(cpu, mem, 0x31_7173, MEMORY)?;
    cpu.edx = read(cpu, mem, 0x31_7179, cpu.ecx)?;
    cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
    cpu.eax = cpu.eax.wrapping_mul(3);
    push_at(cpu, mem, 0x31_7183, 0x12)?;
    cpu.eax = shl(cpu, cpu.eax, 4);
    push_at(cpu, mem, 0x31_7188, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x31_7189, cpu.esi)?;
    push_at(cpu, mem, 0x31_718b, cpu.eax)?;
    virtual_call(cpu, mem, 0x31_718c, cpu.edx, 0x14, 0x31_718f)
}

fn leave_release(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x31_718f, 0xc)?;
    cpu.edi = pop_at(cpu, mem, 0x31_7193)?;
    cpu.esi = pop_at(cpu, mem, 0x31_7194)?;
    write(cpu, mem, 0x31_7195, cpu.fs_base, cpu.ecx)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    ret(cpu, mem, 0x31_719f, 0)
}

/// Builds an empty, active island of the world in the first argument. The
/// entity array starts on its one inline slot, the actions array empty.
pub(super) fn construct(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.eax = cpu.ecx;
    let island = cpu.eax;
    let field = |offset: u32| island.wrapping_add(offset);
    cpu.edx = stack(cpu, mem, 0x31_71a2, 4)?;
    cpu.ecx = zero(cpu);
    for (pc, offset) in [
        (0x31_71a8, 8),
        (0x31_71ab, 0xc),
        (0x31_71ae, 0x10),
        (0x31_71b1, 0x14),
        (0x31_71b4, 0x18),
    ] {
        write(cpu, mem, pc, field(offset), 0)?;
    }
    write(cpu, mem, 0x31_71b7, field(0x1c), LISTENER_BASE_TABLE)?;
    write(cpu, mem, 0x31_71be, field(0x20), cpu.edx)?;
    write(cpu, mem, 0x31_71c1, island, ISLAND_TABLE)?;
    write(cpu, mem, 0x31_71c7, field(0x1c), LISTENER_TABLE)?;
    set_byte(cpu, mem, 0x31_71ce, field(0x28), 0)?;
    cpu.edx = cpu.edx & !0xff | 1;
    for (pc, offset, value) in [
        (0x31_71d3, 0x29, 1),
        (0x31_71d6, 0x2c, 0),
        (0x31_71d9, 0x30, 1),
    ] {
        set_byte(cpu, mem, pc, field(offset), value)?;
    }
    for (pc, offset, value) in [
        (0x31_71dc, 0x34, 0),
        (0x31_71df, 0x38, 0),
        (0x31_71e2, 0x40, 0),
        (0x31_71e5, 0x44, 0x8000_0001),
    ] {
        write(cpu, mem, pc, field(offset), value)?;
    }
    cpu.edx = field(0x48);
    write(cpu, mem, 0x31_71ef, field(0x3c), cpu.edx)?;
    write(cpu, mem, 0x31_71f2, field(0x4c), 0)?;
    write(cpu, mem, 0x31_71f5, field(0x50), 0)?;
    cpu.edx = 0x8000_0000;
    write(cpu, mem, 0x31_71fd, field(0x54), cpu.edx)?;
    write(cpu, mem, 0x31_7200, field(0x5c), 0)?;
    write(cpu, mem, 0x31_7203, field(0x60), 0x8000_0001)?;
    push_at(cpu, mem, 0x31_720a, cpu.edi)?;
    cpu.edi = field(0x64);
    write(cpu, mem, 0x31_720e, field(0x58), cpu.edi)?;
    for (pc, offset, value) in [
        (0x31_7211, 0x68, 0),
        (0x31_7214, 0x6c, 0),
        (0x31_7217, 0x70, cpu.edx),
        (0x31_721a, 0x74, 0),
        (0x31_721d, 0x78, 0),
        (0x31_7220, 0x7c, cpu.edx),
        (0x31_7223, 0x80, 0),
        (0x31_7229, 0x84, 0),
        (0x31_722f, 0x88, cpu.edx),
        (0x31_7235, 0x8c, 0),
        (0x31_723b, 0x90, 0),
        (0x31_7241, 0x94, cpu.edx),
        (0x31_7247, 0xa8, u32::MAX),
    ] {
        write(cpu, mem, pc, field(offset), value)?;
    }
    set_word(cpu, mem, 0x31_7251, field(0xac), 0)?;
    set_byte(cpu, mem, 0x31_7258, field(0xae), 0)?;
    cpu.edi = pop_at(cpu, mem, 0x31_725e)?;
    ret(cpu, mem, 0x31_725f, 4)
}

/// Releases the seven owned arrays, newest first.
pub(super) fn destruct(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let first = match pc {
        0x31_7280 => {
            enter_frame(
                cpu,
                mem,
                REFERENCES[1],
                [0x31_7280, 0x31_7282, 0x31_7287, 0x31_728e],
            )?;
            cpu.esp = sub(cpu, cpu.esp, 8);
            push_at(cpu, mem, 0x31_7298, cpu.esi)?;
            cpu.esi = cpu.ecx;
            push_at(cpu, mem, 0x31_729b, cpu.edi)?;
            write(cpu, mem, 0x31_729c, cpu.esp.wrapping_add(0xc), cpu.esi)?;
            write(cpu, mem, 0x31_72a0, cpu.esi, ISLAND_TABLE)?;
            write(
                cpu,
                mem,
                0x31_72a6,
                cpu.esi.wrapping_add(0x1c),
                LISTENER_TABLE,
            )?;
            0
        }
        // Each return is the next array's first instruction.
        _ => OWNED
            .iter()
            .position(|owned| owned.at[0] == pc)
            .unwrap_or(OWNED.len()),
    };
    if pc == 0x31_73c6 {
        return leave_destructor(cpu, mem);
    }
    for owned in &OWNED[first..] {
        let at = owned.at;
        cpu.eax = read(cpu, mem, at[0], cpu.esi.wrapping_add(owned.capacity))?;
        test(cpu, cpu.eax);
        let state = cpu.esp.wrapping_add(0x18);
        if owned.state == 7 {
            write(cpu, mem, at[1], state, owned.state.into())?;
        } else {
            set_byte(cpu, mem, at[1], state, owned.state)?;
        }
        if (cpu.eax as i32) < 0 {
            continue;
        }
        cpu.edx = read(cpu, mem, at[2], cpu.esi.wrapping_add(owned.capacity - 8))?;
        cpu.ecx = read(cpu, mem, at[3], MEMORY)?;
        cpu.edi = read(cpu, mem, at[4], cpu.ecx)?;
        cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
        push_at(cpu, mem, at[5], 0x12)?;
        cpu.eax = shl(cpu, cpu.eax, owned.shift);
        push_at(cpu, mem, at[6], cpu.eax)?;
        push_at(cpu, mem, at[7], cpu.edx)?;
        return virtual_call(cpu, mem, at[8], cpu.edi, 0x14, at[8] + 3);
    }
    cpu.eax = read(cpu, mem, 0x31_73a0, cpu.esi.wrapping_add(0x44))?;
    test(cpu, cpu.eax);
    set_byte(cpu, mem, 0x31_73a5, cpu.esp.wrapping_add(0x18), 1)?;
    if (cpu.eax as i32) < 0 {
        return leave_destructor(cpu, mem);
    }
    cpu.ecx = read(cpu, mem, 0x31_73ac, MEMORY)?;
    cpu.edx = read(cpu, mem, 0x31_73b2, cpu.ecx)?;
    cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
    push_at(cpu, mem, 0x31_73b9, 0x12)?;
    cpu.eax = shl(cpu, cpu.eax, 2);
    push_at(cpu, mem, 0x31_73be, cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x31_73bf, cpu.esi.wrapping_add(0x3c))?;
    push_at(cpu, mem, 0x31_73c2, cpu.eax)?;
    virtual_call(cpu, mem, 0x31_73c3, cpu.edx, 0x14, 0x31_73c6)
}

fn leave_destructor(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 0x31_73c6, 0x10)?;
    write(
        cpu,
        mem,
        0x31_73ca,
        cpu.esi.wrapping_add(0x1c),
        LISTENER_BASE_TABLE,
    )?;
    write(cpu, mem, 0x31_73d1, cpu.esi, BASE_TABLE)?;
    cpu.edi = pop_at(cpu, mem, 0x31_73d7)?;
    cpu.esi = pop_at(cpu, mem, 0x31_73d8)?;
    write(cpu, mem, 0x31_73d9, cpu.fs_base, cpu.ecx)?;
    cpu.esp = add(cpu, cpu.esp, 0x14);
    ret(cpu, mem, 0x31_73e3, 0)
}

/// The deleting destructor: frees the island when the flag's low bit is set.
pub(super) fn delete(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x31_7fe0 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x31_7fe3, DESTRUCTOR, 0x31_7fe8)
        }
        0x31_7fe8 => {
            let flags = byte(cpu, mem, pc, cpu.esp.wrapping_add(8))?;
            if test_byte(cpu, flags & 1) {
                cpu.edx = word(cpu, mem, 0x31_7fef, cpu.esi.wrapping_add(4))?.into();
                cpu.ecx = read(cpu, mem, 0x31_7ff3, MEMORY)?;
                cpu.eax = read(cpu, mem, 0x31_7ff9, cpu.ecx)?;
                push_at(cpu, mem, 0x31_7ffb, 0x2d)?;
                push_at(cpu, mem, 0x31_7ffd, cpu.edx)?;
                push_at(cpu, mem, 0x31_7ffe, cpu.esi)?;
                return virtual_call(cpu, mem, 0x31_7fff, cpu.eax, 0x14, 0x31_8002);
            }
            leave_delete(cpu, mem)
        }
        _ => leave_delete(cpu, mem),
    }
}

fn leave_delete(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x31_8004)?;
    ret(cpu, mem, 0x31_8005, 4)
}

/// The constructor's unwind step: destroys the member at `+0x1c` of the
/// object in the frame.
pub(super) fn unwind_member(
    _pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let object = cpu.ebp.wrapping_sub(0x10);
    let member = cpu.ebp.wrapping_sub(0x14);
    let value = read(cpu, mem, 0x37_5cc8, object)?;
    sub_flags(cpu, value, 0, 32);
    if value != 0 {
        cpu.eax = read(cpu, mem, 0x37_5cd2, object)?;
        cpu.eax = add(cpu, cpu.eax, 0x1c);
        write(cpu, mem, 0x37_5cd8, member, cpu.eax)?;
    } else {
        write(cpu, mem, 0x37_5ce0, member, 0)?;
    }
    cpu.ecx = read(cpu, mem, 0x37_5ce7, member)?;
    cpu.eip = 0x37_5cea;
    Ok(TransferAbi::jump(MEMBER_DTOR))
}
