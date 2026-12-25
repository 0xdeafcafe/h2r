use super::*;

/// `mov edx, [esi + 70h]; call`: the next game type row.
fn add_row(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Out {
    cpu.edx = read(cpu, mem, pc, cpu.esi.wrapping_add(0x70))?;
    call(cpu, mem, pc + 3, ADD_DATUM, pc + 8)
}

/// The handle in EAX to its row: `mov ecx, [esi+70h]; mov ecx, [ecx+44h]`.
fn row_address(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Result<u32, GuestFault> {
    cpu.ecx = read(cpu, mem, pc, cpu.esi.wrapping_add(0x70))?;
    cpu.ecx = read(cpu, mem, pc + 3, cpu.ecx.wrapping_add(0x44))?;
    if pc == 0x2c_5678 {
        cpu.ebx = 0xffff;
    }
    cpu.eax &= cpu.ebx;
    logic_flags(cpu, cpu.eax);
    Ok(cpu
        .ecx
        .wrapping_add(cpu.eax.wrapping_mul(4))
        .wrapping_add(2))
}

/// Outside multiplayer guests, who do not get rows four and eight.
fn host(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Result<bool, GuestFault> {
    let guest = byte(cpu, mem, pc, GUEST_MODE)?;
    compare8(cpu, guest, 0);
    Ok(guest == 0)
}

pub(super) fn game_types(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_55f8 => {
            pushes(cpu, mem, &[(pc, cpu.ebx), (0x2c_55f9, cpu.edi)])?;
            push_word(cpu, mem, 0x2c_55fa, cpu.esp.wrapping_add(0xc))?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2c_5600, 0x24_bb00, 0x2c_5605)
        }
        0x2c_5605 => {
            pushes(
                cpu,
                mem,
                &[(pc, 0x24_abae), (0x2c_560a, 9), (0x2c_560c, 0x80)],
            )?;
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push_at(cpu, mem, 0x2c_5617, cpu.eax)?;
            write(cpu, mem, 0x2c_5618, cpu.esi, 0x45_cad8)?;
            call(cpu, mem, 0x2c_561e, 0x2_0670, 0x2c_5623)
        }
        0x2c_5623 => {
            push_at(cpu, mem, pc, 4)?;
            for (at, field) in [(0x2c_5625, 0x508), (0x2c_562c, 0x509), (0x2c_5633, 0x50a)] {
                set_byte(cpu, mem, at, cpu.esi.wrapping_add(field), 0)?;
            }
            cpu.edi = cpu.esi.wrapping_add(0x50c);
            cpu.eax = zero(cpu);
            push_at(cpu, mem, 0x2c_5642, 0x45_cb30)?;
            for (at, field) in [(0x2c_5647, 8), (0x2c_564a, 4), (0x2c_564d, 0xc)] {
                write(cpu, mem, at, cpu.edi.wrapping_add(field), cpu.eax)?;
            }
            push_at(cpu, mem, 0x2c_5650, 9)?;
            cpu.eax = pop_at(cpu, mem, 0x2c_5652)?;
            write(cpu, mem, 0x2c_5653, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x2c_5659, cpu.edi.wrapping_add(0x10), cpu.esi)?;
            write(cpu, mem, 0x2c_565c, cpu.edi.wrapping_add(0x14), 0x2c_5897)?;
            call(cpu, mem, 0x2c_5663, 0x1a_480d, 0x2c_5668)
        }
        0x2c_5668 => {
            write(cpu, mem, pc, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x2c_566b, 0x16_b790, 0x2c_5670)
        }
        0x2c_5670 => add_row(cpu, mem, pc),
        0x2c_5678 => {
            let row = row_address(cpu, mem, pc)?;
            word(cpu, mem, 0x2c_5685, row)?;
            set_word(cpu, mem, 0x2c_5685, row, 0)?;
            zero(cpu);
            add_row(cpu, mem, 0x2c_568b)
        }
        0x2c_5693 => {
            let row = row_address(cpu, mem, pc)?;
            set_word(cpu, mem, 0x2c_569b, row, 1)?;
            add_row(cpu, mem, 0x2c_56a2)
        }
        0x2c_56aa => {
            let row = row_address(cpu, mem, pc)?;
            set_word(cpu, mem, 0x2c_56b2, row, 3)?;
            if host(cpu, mem, 0x2c_56b9)? {
                add_row(cpu, mem, 0x2c_56c2)
            } else {
                add_row(cpu, mem, 0x2c_56d9)
            }
        }
        0x2c_56ca => {
            let row = row_address(cpu, mem, pc)?;
            set_word(cpu, mem, 0x2c_56d2, row, 4)?;
            add_row(cpu, mem, 0x2c_56d9)
        }
        0x2c_56e1 => {
            let row = row_address(cpu, mem, pc)?;
            set_word(cpu, mem, 0x2c_56e9, row, 6)?;
            add_row(cpu, mem, 0x2c_56f0)
        }
        0x2c_56f8 => {
            let row = row_address(cpu, mem, pc)?;
            set_word(cpu, mem, 0x2c_5700, row, 7)?;
            if host(cpu, mem, 0x2c_5707)? {
                add_row(cpu, mem, 0x2c_5710)
            } else {
                attach_rows(cpu, mem)
            }
        }
        0x2c_5718 => {
            let row = row_address(cpu, mem, pc)?;
            set_word(cpu, mem, 0x2c_5720, row, 8)?;
            attach_rows(cpu, mem)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x2c_5737)?;
            ret(cpu, mem, 0x2c_5738, 4)
        }
    }
}

fn attach_rows(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ecx = cpu.esi.wrapping_add(0x84);
    cpu.edx = cpu.edi;
    call(cpu, mem, 0x2c_572f, 0x22_f4cd, 0x2c_5734)
}

pub(super) fn initialize_types(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_5759 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.ebx = cpu.ecx;
            return call(cpu, mem, 0x2c_575c, 0x24_bb9c, 0x2c_5761);
        }
        0x2c_5761 => {
            set_al(cpu, 0);
            zero(cpu);
            let mut plain = true;
            for (at, field) in [(0x2c_5763, 0x508), (0x2c_576b, 0x509), (0x2c_5773, 0x50a)] {
                let mode = byte(cpu, mem, at, cpu.ebx.wrapping_add(field))?;
                compare8(cpu, mode, cpu.eax as u8);
                if mode != cpu.eax as u8 {
                    plain = false;
                    break;
                }
            }
            if plain {
                return call(cpu, mem, 0x2c_577b, 0x2c_5782, 0x2c_5780);
            }
        }
        _ => {}
    }
    cpu.ebx = pop_at(cpu, mem, 0x2c_5780)?;
    ret(cpu, mem, 0x2c_5781, 0)
}

/// `lea eax, [ebp - 140h]; push eax; call`: start a saved file iterator for
/// the last used variant.
fn last_used(cpu: &mut CpuAbi, mem: &mut Guest, push_pc: u32, back: u32) -> Out {
    push_at(cpu, mem, push_pc, cpu.eax)?;
    call(cpu, mem, push_pc + 1, NEW_ITERATOR, back)
}

/// `lea edi, [ebp - 10h]; call`: the iterator's next row.
fn next_row(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Out {
    cpu.edi = cpu.ebp.wrapping_sub(0x10);
    call(cpu, mem, pc + 3, NEXT_ROW, pc + 8)
}

/// Store the list at `+70h` and no handle into the iterator at `ebp-10h`.
fn iterator(cpu: &mut CpuAbi, mem: &mut Guest, pcs: [u32; 3]) -> Step {
    cpu.eax = read(cpu, mem, pcs[0], cpu.ebx.wrapping_add(0x70))?;
    all_ones(cpu, mem, pcs[1], cpu.ebp.wrapping_sub(4))?;
    all_ones(cpu, mem, pcs[2], cpu.ebp.wrapping_sub(8))
}

fn select_row(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, back: u32) -> Out {
    push_word(cpu, mem, pc, cpu.ebp.wrapping_sub(8))?;
    cpu.edi = cpu.ebx;
    call(cpu, mem, pc + 5, 0x24_c515, back)
}

pub(super) fn last_type(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_5782 => {
            enter(cpu, mem, pc)?;
            reserve(cpu, 0x140);
            cpu.eax = cpu.ebp.wrapping_sub(0x140);
            last_used(cpu, mem, 0x2c_5791, 0x2c_5797)
        }
        0x2c_5797 => {
            compare(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return leave_ret(cpu, mem, 0x2c_5821, 0);
            }
            iterator(cpu, mem, [0x2c_57a0, 0x2c_57a3, 0x2c_57a7])?;
            push_at(cpu, mem, 0x2c_57ab, cpu.edi)?;
            cpu.edi = cpu.ebp.wrapping_sub(0x10);
            write(cpu, mem, 0x2c_57af, cpu.ebp.wrapping_sub(0xc), cpu.eax)?;
            call(cpu, mem, 0x2c_57b2, NEXT_ROW, 0x2c_57b7)
        }
        0x2c_57b7 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                return types_done(cpu, mem);
            }
            push_at(cpu, mem, 0x2c_57bb, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x2c_57bc, cpu.ebp.wrapping_sub(0xfc))?;
            match_type(cpu, mem)
        }
        0x2c_580f => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return match_type(cpu, mem);
            }
            selected_type(cpu, mem)
        }
        _ => selected_type(cpu, mem),
    }
}

/// Select the row whose game type is the saved variant's.
fn match_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2c_57c2, cpu.ebp.wrapping_sub(0x10))?;
    cpu.eax = word(cpu, mem, 0x2c_57c5, cpu.eax.wrapping_add(2))? as i16 as u32;
    let engine = match cpu.eax {
        0 => 2,
        1 => 4,
        3 => 3,
        4 => 7,
        6 => 1,
        7 => 9,
        _ => 8,
    };
    // The compare chain's decrements leave EAX short by the arms passed.
    cpu.eax = cpu.eax.wrapping_sub(match cpu.eax {
        0 => 0,
        1 => 1,
        3 => 3,
        4 => 4,
        6 => 6,
        _ => 7,
    });
    compare(cpu, cpu.esi, engine);
    let found = cpu.esi == engine;
    set_al(cpu, found.into());
    logic8(cpu, found.into());
    if found {
        return select_row(cpu, mem, 0x2c_5815, 0x2c_581f);
    }
    next_row(cpu, mem, 0x2c_5807)
}

fn selected_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.esi = pop_at(cpu, mem, 0x2c_581f)?;
    types_done(cpu, mem)
}

fn types_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2c_5820)?;
    leave_ret(cpu, mem, 0x2c_5821, 0)
}

pub(super) fn last_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2c_9fa2 => {
            enter(cpu, mem, pc)?;
            reserve(cpu, 0x140);
            push_at(cpu, mem, 0x2c_9fab, cpu.esi)?;
            cpu.eax = cpu.ebp.wrapping_sub(0x140);
            last_used(cpu, mem, 0x2c_9fb2, 0x2c_9fb8)
        }
        0x2c_9fb8 => {
            cpu.esi = cpu.eax;
            compare(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                return variant_done(cpu, mem);
            }
            iterator(cpu, mem, [0x2c_9fbf, 0x2c_9fc2, 0x2c_9fc6])?;
            push_at(cpu, mem, 0x2c_9fca, cpu.edi)?;
            write(cpu, mem, 0x2c_9fcb, cpu.ebp.wrapping_sub(0xc), cpu.eax)?;
            next_row(cpu, mem, 0x2c_9fd8)
        }
        0x2c_9fe0 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = read(cpu, mem, 0x2c_9fd0, cpu.ebp.wrapping_sub(0x10))?;
                let file = read(cpu, mem, 0x2c_9fd3, cpu.eax.wrapping_add(4))?;
                compare(cpu, file, cpu.esi);
                if file == cpu.esi {
                    return select_row(cpu, mem, 0x2c_9fe6, 0x2c_9ff0);
                }
                return next_row(cpu, mem, 0x2c_9fd8);
            }
            cpu.edi = pop_at(cpu, mem, 0x2c_9ff0)?;
            variant_done(cpu, mem)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            variant_done(cpu, mem)
        }
    }
}

fn variant_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.esi = pop_at(cpu, mem, 0x2c_9ff1)?;
    leave_ret(cpu, mem, 0x2c_9ff2, 0)
}
