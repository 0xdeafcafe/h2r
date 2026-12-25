use super::*;

/// The shared head of the three action loaders: allocate and construct the
/// screen into EDI. `None` once a guest call is pending.
fn screen(
    entry: u32,
    size: u32,
    ctor: u32,
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<Option<TransferAbi>, GuestFault> {
    Ok(match pc - entry {
        0 => {
            pushes(
                cpu,
                mem,
                &[(entry, cpu.ebx), (entry + 1, cpu.edi), (entry + 2, size)],
            )?;
            Some(call(cpu, mem, entry + 7, ALLOCATE, entry + 0xc)?)
        }
        0xc => {
            test(cpu, cpu.eax);
            cpu.ebx = stack(cpu, mem, entry + 0xe, 0xc)?;
            if cpu.eax == 0 {
                cpu.edi = zero(cpu);
                return Ok(None);
            }
            cpu.ecx = zero(cpu);
            cpu.ecx = word(cpu, mem, entry + 0x16, cpu.ebx.wrapping_add(2))?.into();
            cpu.edi = cpu.eax;
            push_at(cpu, mem, entry + 0x1c, cpu.ecx)?;
            push_word(cpu, mem, entry + 0x1d, cpu.ebx.wrapping_add(8))?;
            push_word(cpu, mem, entry + 0x20, cpu.ebx.wrapping_add(4))?;
            Some(call(cpu, mem, entry + 0x23, ctor, entry + 0x28)?)
        }
        _ => {
            cpu.edi = cpu.eax;
            None
        }
    })
}

/// `mov eax, edi; pop edi; pop ebx; ret 4`.
fn return_screen(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Out {
    cpu.eax = cpu.edi;
    cpu.edi = pop_at(cpu, mem, pc + 2)?;
    cpu.ebx = pop_at(cpu, mem, pc + 3)?;
    ret(cpu, mem, pc + 4, 4)
}

pub(super) fn edit_load(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const E: u32 = 0x2b_a666;
    if pc == E + 0x37 {
        return return_screen(cpu, mem, pc);
    }
    if let Some(next) = screen(E, 0x9b8, 0x23_7758, pc, cpu, mem)? {
        return Ok(next);
    }
    set_byte(cpu, mem, E + 0x2e, cpu.edi.wrapping_add(0x6c), 1)?;
    call(cpu, mem, E + 0x32, SHOW_SCREEN, E + 0x37)
}

pub(super) fn load_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const E: u32 = 0x2b_aa9b;
    if pc == E + 0x45 {
        return return_screen(cpu, mem, pc);
    }
    if let Some(next) = screen(E, 0x83c, 0x2b_ab33, pc, cpu, mem)? {
        return Ok(next);
    }
    clear(cpu, mem, E + 0x2e, cpu.edi.wrapping_add(0x614))?;
    clear(cpu, mem, E + 0x35, cpu.edi.wrapping_add(0x6a0))?;
    set_byte(cpu, mem, E + 0x3c, cpu.edi.wrapping_add(0x6c), 1)?;
    call(cpu, mem, E + 0x40, SHOW_SCREEN, E + 0x45)
}

pub(super) fn load_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const E: u32 = 0x2b_aae7;
    if pc == E + 0x45 {
        return return_screen(cpu, mem, pc);
    }
    if let Some(next) = screen(E, 0x83c, 0x2b_ab33, pc, cpu, mem)? {
        return Ok(next);
    }
    cpu.eax = zero(cpu);
    cpu.eax = inc(cpu, cpu.eax);
    set_byte(
        cpu,
        mem,
        E + 0x31,
        cpu.edi.wrapping_add(0x6c),
        cpu.eax as u8,
    )?;
    write(cpu, mem, E + 0x34, cpu.edi.wrapping_add(0x614), cpu.eax)?;
    write(cpu, mem, E + 0x3a, cpu.edi.wrapping_add(0x6a0), cpu.eax)?;
    call(cpu, mem, E + 0x40, SHOW_SCREEN, E + 0x45)
}

/// The two delete confirmations: delete, then report the event handled.
fn confirmed(entry: u32, target: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == entry {
        return call(cpu, mem, pc, target, entry + 5);
    }
    set_al(cpu, 1);
    ret(cpu, mem, entry + 7, 4)
}

pub(super) fn delete_variant_ok(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    confirmed(0x2b_a6a4, 0x14_8a2c, pc, cpu, mem)
}

pub(super) fn delete_profile_ok(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    confirmed(0x2b_a949, 0x14_8afb, pc, cpu, mem)
}

pub(super) fn action_text(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_a798 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x2b_a799, 8)?;
            pushes(cpu, mem, &[(0x2b_a79d, 0), (0x2b_a79f, 0), (0x2b_a7a1, 6)])?;
            cpu.ecx = cpu.esi;
            return call(cpu, mem, 0x2b_a7a5, 0x22_edb8, 0x2b_a7aa);
        }
        0x2b_a7aa => {
            if test(cpu, cpu.eax) {
                let row = word(cpu, mem, 0x2b_a7ae, cpu.esi.wrapping_add(0x70))?;
                cpu.ecx = row as i16 as u32;
                compare(cpu, cpu.ecx, 0);
                let mut text = 0x0400_019e;
                if cpu.ecx != 0 {
                    cpu.ecx = dec(cpu, cpu.ecx);
                    text = 0x0600_019f;
                    if cpu.ecx != 0 {
                        cpu.ecx = dec(cpu, cpu.ecx);
                        text = 0x0600_01a0;
                        if cpu.ecx != 0 {
                            logic_flags(cpu, u32::MAX);
                            text = u32::MAX;
                        }
                    }
                }
                cpu.ecx = text;
                pushes(cpu, mem, &[(0x2b_a7d5, cpu.edi), (0x2b_a7d6, cpu.ecx)])?;
                cpu.edi = cpu.eax;
                return call(cpu, mem, 0x2b_a7d9, SET_TEXT, 0x2b_a7de);
            }
        }
        _ => cpu.edi = pop_at(cpu, mem, pc)?,
    }
    cpu.esi = pop_at(cpu, mem, 0x2b_a7df)?;
    ret(cpu, mem, 0x2b_a7e0, 8)
}

pub(super) fn action_chosen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_a7e3 => {
            enter(cpu, mem, pc)?;
            cpu.eax = read(cpu, mem, 0x2b_a7e6, cpu.ebp.wrapping_add(0xc))?;
            let row = read(cpu, mem, 0x2b_a7e9, cpu.eax)?;
            compare(cpu, row, u32::MAX);
            push_at(cpu, mem, 0x2b_a7ec, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if row == u32::MAX {
                return action_done(cpu, mem);
            }
            cpu.eax = word(cpu, mem, 0x2b_a7f5, cpu.eax)? as i16 as u32;
            cpu.ecx = zero(cpu);
            compare(cpu, cpu.eax, cpu.ecx);
            let mut action = 0;
            if cpu.eax != 0 {
                cpu.eax = dec(cpu, cpu.eax);
                action = 1;
                if cpu.eax != 0 {
                    cpu.eax = dec(cpu, cpu.eax);
                    action = 2;
                    if cpu.eax != 0 {
                        return action_done(cpu, mem);
                    }
                }
            }
            action_on(action, cpu, mem)
        }
        0x2b_a834 => {
            cpu.esi = pop_at(cpu, mem, pc)?;
            action_done(cpu, mem)
        }
        0x2b_a894 => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x2b_a896, 0x22_e957, 0x2b_a89b)
        }
        0x2b_a89b => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            cpu.ebp = pop_at(cpu, mem, 0x2b_a89c)?;
            ret(cpu, mem, 0x2b_a89d, 8)
        }
        _ => action_done(cpu, mem),
    }
}

/// Edit, rename or delete, on a player profile or a variant by the list's
/// mode at `+88h`.
fn action_on(action: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let mode_at = [0x2b_a862, 0x2b_a837, 0x2b_a808][action as usize];
    cpu.eax = read(cpu, mem, mode_at, cpu.edi.wrapping_add(0x88))?;
    compare(cpu, cpu.eax, cpu.ecx);
    let variant = cpu.eax != 0;
    if variant {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax != 0 {
            return action_done(cpu, mem);
        }
    }
    let load = match (action, variant) {
        (0, false) => 0x2b_a87e,
        (0, true) => 0x2b_a86f,
        (1, false) => 0x2b_a853,
        (1, true) => 0x2b_a844,
        (_, false) => 0x2b_a826,
        (_, true) => 0x2b_a815,
    };
    cpu.eax = read(cpu, mem, load, cpu.ebp.wrapping_add(8))?;
    cpu.eax = read(cpu, mem, load + 3, cpu.eax)?;
    let controller = cpu.eax.wrapping_add(4);
    match (action, variant) {
        (2, false) => {
            push_at(cpu, mem, 0x2b_a82b, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x2b_a82c, controller)?;
            call(cpu, mem, 0x2b_a82f, 0x2b_a953, 0x2b_a834)
        }
        (2, true) => {
            push_word(cpu, mem, 0x2b_a81a, controller)?;
            cpu.eax = cpu.edi;
            call(cpu, mem, 0x2b_a81f, 0x2b_aa60, 0x2b_a824)
        }
        _ => {
            push_word(cpu, mem, load + 5, controller)?;
            let (target, back) = match (action, variant) {
                (0, false) => (0x2b_a8a0, 0x2b_a88b),
                (0, true) => (0x2b_a9ab, 0x2b_a87c),
                (1, false) => (0x2b_a8e9, 0x2b_a860),
                _ => (0x2b_a9f4, 0x2b_a851),
            };
            call(cpu, mem, load + 8, target, back)
        }
    }
}

fn action_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    push_at(cpu, mem, 0x2b_a88b, 3)?;
    cpu.edx = cpu.edi;
    call(cpu, mem, 0x2b_a88f, 0x22_eeee, 0x2b_a894)
}

/// `push 2; pop eax; call`: the "cannot change this" message.
fn refuse(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Out {
    push_at(cpu, mem, pc, 2)?;
    cpu.eax = pop_at(cpu, mem, pc + 2)?;
    call(cpu, mem, pc + 3, ERROR, pc + 8)
}

/// Load the editor for the profile or variant named at `file`.
fn edit(entry: u32, file: u32, callback: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc - entry {
        0 => {
            enter(cpu, mem, pc)?;
            reserve(cpu, 0x20);
            cpu.eax = read(cpu, mem, entry + 6, file)?;
            cpu.eax = read_only(cpu, cpu.eax);
            if cpu.eax & 1 != 0 {
                return refuse(cpu, mem, entry + 0x12);
            }
            cpu.ecx = read(cpu, mem, entry + 0x1c, cpu.ebp.wrapping_add(8))?;
            clear(cpu, mem, entry + 0x1f, cpu.ebp.wrapping_sub(0x14))?;
            cpu.eax = zero(cpu);
            push_at(cpu, mem, entry + 0x25, callback)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = shl(cpu, cpu.eax);
            pushes(cpu, mem, &[(entry + 0x2d, 4), (entry + 0x2f, 5)])?;
            cpu.edx = zero(cpu);
            push_at(cpu, mem, entry + 0x33, cpu.eax)?;
            cpu.eax &= !0xffff;
            zero(cpu);
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            call(cpu, mem, entry + 0x3a, BIND_LOADER, entry + 0x3f)
        }
        0x3f => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, entry + 0x41, cpu.eax)?;
            let loader = read(cpu, mem, entry + 0x42, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, entry + 0x42, loader, entry + 0x45)
        }
        _ => leave_ret(cpu, mem, entry + 0x45, 4),
    }
}

pub(super) fn edit_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    edit(0x2b_a8a0, PROFILE_FILE, 0x2b_a666, pc, cpu, mem)
}

pub(super) fn edit_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    edit(0x2b_a9ab, VARIANT_FILE, 0x23_764f, pc, cpu, mem)
}

/// The confirmation shown when the drive is full.
fn ask_to_free(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pcs: [u32; 8],
    callback: u32,
    title: u32,
    back: u32,
) -> Out {
    push_at(cpu, mem, pcs[0], 0)?;
    cpu.eax = zero(cpu);
    push_at(cpu, mem, pcs[1], 0x25_23b7)?;
    cpu.eax = inc(cpu, cpu.eax);
    push_at(cpu, mem, pcs[2], callback)?;
    cpu.eax = shl(cpu, cpu.eax);
    pushes(
        cpu,
        mem,
        &[(pcs[3], cpu.eax), (pcs[4], 4), (pcs[5], title), (pcs[6], 3)],
    )?;
    call(cpu, mem, pcs[7], ASK, back)
}

pub(super) fn rename_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_a8e9 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = read(cpu, mem, 0x2b_a8ea, PROFILE_FILE)?;
            cpu.eax = zero(cpu);
            call(cpu, mem, 0x2b_a8f2, 0x21_6c40, 0x2b_a8f7)
        }
        0x2b_a8f7 => {
            cpu.ecx = read_only(cpu, cpu.esi);
            cpu.esi = pop_at(cpu, mem, 0x2b_a8ff)?;
            if cpu.ecx & 1 != 0 {
                return refuse(cpu, mem, 0x2b_a902);
            }
            call(cpu, mem, 0x2b_a90c, 0x21_6ce0, 0x2b_a911)
        }
        0x2b_a911 => {
            let free = cpu.eax as u8;
            logic8(cpu, free);
            cpu.ecx = stack(cpu, mem, 0x2b_a913, 4)?;
            if free != 0 {
                pushes(
                    cpu,
                    mem,
                    &[(0x2b_a919, 0x20), (0x2b_a91b, 0x54_e5e0), (0x2b_a920, 4)],
                )?;
                return call(cpu, mem, 0x2b_a922, 0x23_8c21, 0x2b_a927);
            }
            let pcs = [
                0x2b_a929, 0x2b_a92d, 0x2b_a933, 0x2b_a93a, 0x2b_a93b, 0x2b_a93d, 0x2b_a93f,
                0x2b_a941,
            ];
            ask_to_free(cpu, mem, pcs, 0x23_6973, 0x4e, 0x2b_a946)
        }
        _ => ret(cpu, mem, 0x2b_a946, 4),
    }
}

pub(super) fn rename_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_a9f4 => {
            cpu.eax = zero(cpu);
            cpu.eax = inc(cpu, cpu.eax);
            call(cpu, mem, 0x2b_a9f7, 0x21_6c40, 0x2b_a9fc)
        }
        0x2b_a9fc => {
            cpu.ecx = read(cpu, mem, pc, VARIANT_FILE)?;
            cpu.ecx = read_only(cpu, cpu.ecx);
            if cpu.ecx & 1 != 0 {
                return refuse(cpu, mem, 0x2b_aa0a);
            }
            call(cpu, mem, 0x2b_aa14, 0x21_6ce0, 0x2b_aa19)
        }
        0x2b_aa19 => {
            let free = cpu.eax as u8;
            logic8(cpu, free);
            if free != 0 {
                pushes(cpu, mem, &[(0x2b_aa1d, 0x20), (0x2b_aa1f, 0x54_e4a4)])?;
                cpu.eax = 0x54_e4a0;
                return call(cpu, mem, 0x2b_aa29, 0x21_6a50, 0x2b_aa2e);
            }
            cpu.ecx = stack(cpu, mem, 0x2b_aa3c, 4)?;
            let pcs = [
                0x2b_aa40, 0x2b_aa44, 0x2b_aa4a, 0x2b_aa51, 0x2b_aa52, 0x2b_aa54, 0x2b_aa56,
                0x2b_aa58,
            ];
            ask_to_free(cpu, mem, pcs, 0x23_6989, 0x4f, 0x2b_aa5d)
        }
        0x2b_aa2e => {
            cpu.ecx = stack(cpu, mem, pc, 0xc)?;
            pushes(cpu, mem, &[(0x2b_aa32, cpu.eax), (0x2b_aa33, 6)])?;
            call(cpu, mem, 0x2b_aa35, 0x23_8c69, 0x2b_aa3a)
        }
        _ => ret(cpu, mem, 0x2b_aa5d, 4),
    }
}

pub(super) fn delete_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_a953 => {
            cpu.eax = read(cpu, mem, pc, PROFILE_FILE)?;
            push_at(cpu, mem, 0x2b_a958, cpu.ebx)?;
            cpu.ebx = zero(cpu);
            cpu.ecx = cpu.eax >> 21;
            cpu.ebx = inc(cpu, cpu.ebx);
            logic8(cpu, cpu.ebx as u8 & cpu.ecx as u8);
            if cpu.ecx & 1 == 0 {
                push_at(cpu, mem, 0x2b_a97c, cpu.eax)?;
                return call(cpu, mem, 0x2b_a97d, 0x18_fc75, 0x2b_a982);
            }
            push_at(cpu, mem, 0x2b_a965, 0)?;
            cpu.eax = cpu.ebx;
            cpu.ecx = cpu.esi;
            cpu.eax = shl(cpu, cpu.eax);
            pushes(
                cpu,
                mem,
                &[
                    (0x2b_a96d, 0),
                    (0x2b_a96f, cpu.eax),
                    (0x2b_a970, 4),
                    (0x2b_a972, 0x53),
                    (0x2b_a974, cpu.ebx),
                ],
            )?;
            call(cpu, mem, 0x2b_a975, 0x19_b527, 0x2b_a97a)
        }
        0x2b_a982 => {
            push_at(cpu, mem, pc, 0)?;
            let in_use = cpu.eax as u8;
            logic8(cpu, in_use);
            cpu.ecx = cpu.esi;
            push_at(cpu, mem, 0x2b_a988, 0)?;
            cpu.eax = cpu.ebx;
            if in_use != 0 {
                cpu.eax = shl(cpu, cpu.eax);
                pushes(
                    cpu,
                    mem,
                    &[
                        (0x2b_a990, cpu.eax),
                        (0x2b_a991, 4),
                        (0x2b_a993, 0x57),
                        (0x2b_a974, cpu.ebx),
                    ],
                )?;
                return call(cpu, mem, 0x2b_a975, 0x19_b527, 0x2b_a97a);
            }
            push_at(cpu, mem, 0x2b_a997, 0x2b_a949)?;
            cpu.eax = shl(cpu, cpu.eax);
            pushes(
                cpu,
                mem,
                &[
                    (0x2b_a99e, cpu.eax),
                    (0x2b_a99f, 4),
                    (0x2b_a9a1, 0x70),
                    (0x2b_a9a3, cpu.ebx),
                ],
            )?;
            call(cpu, mem, 0x2b_a9a4, ASK, 0x2b_a9a9)
        }
        _ => {
            cpu.ebx = pop_at(cpu, mem, pc)?;
            ret(cpu, mem, pc + 1, 0)
        }
    }
}

pub(super) fn delete_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_aa60 => {
            cpu.ecx = read(cpu, mem, pc, VARIANT_FILE)?;
            cpu.ecx = read_only(cpu, cpu.ecx);
            if cpu.ecx & 1 != 0 {
                return refuse(cpu, mem, 0x2b_aa6e);
            }
            cpu.ecx = stack(cpu, mem, 0x2b_aa78, 4)?;
            cpu.edx = zero(cpu);
            cpu.edx = inc(cpu, cpu.edx);
            cpu.edx = shl(cpu, cpu.edx);
            pushes(cpu, mem, &[(0x2b_aa81, 0xb), (0x2b_aa83, 0x2b_a6a4)])?;
            cpu.ecx = cpu.eax;
            push_at(cpu, mem, 0x2b_aa8a, cpu.edx)?;
            cpu.edx = read(cpu, mem, 0x2b_aa8b, cpu.eax)?;
            let method = read(cpu, mem, 0x2b_aa8d, cpu.edx.wrapping_add(0x30))?;
            call(cpu, mem, 0x2b_aa8d, method, 0x2b_aa90)
        }
        0x2b_aa90 => {
            pushes(cpu, mem, &[(pc, cpu.eax), (0x2b_aa91, 3)])?;
            call(cpu, mem, 0x2b_aa93, 0x19_b590, 0x2b_aa98)
        }
        _ => ret(cpu, mem, 0x2b_aa98, 4),
    }
}

pub(super) fn post_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_aba2 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            pushes(cpu, mem, &[(0x2b_aba3, 0), (0x2b_aba5, 2), (0x2b_aba7, 6)])?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x2b_abab, 0x22_edb8, 0x2b_abb0)
        }
        0x2b_abb0 => {
            if !test(cpu, cpu.eax) {
                return initialized(cpu, mem);
            }
            cpu.ecx = read(cpu, mem, 0x2b_abb4, cpu.esi.wrapping_add(0x614))?;
            compare(cpu, cpu.ecx, 0);
            let kind = cpu.ecx;
            pushes(cpu, mem, &[(0x2b_abbd, cpu.ebx), (0x2b_abbe, cpu.edi)])?;
            cpu.ebx = 0x0600_0233;
            if kind == 0 {
                cpu.ecx = 0x1e00_0199;
                cpu.ebx = 0x0e00_019d;
            } else {
                cpu.ecx = dec(cpu, cpu.ecx);
                if cpu.ecx == 0 {
                    cpu.ecx = 0x2300_019a;
                    cpu.ebx = 0x0e00_019c;
                } else {
                    cpu.ecx = u32::MAX;
                    logic_flags(cpu, cpu.ecx);
                }
            }
            push_at(cpu, mem, 0x2b_abe4, cpu.ecx)?;
            cpu.edi = cpu.eax;
            call(cpu, mem, 0x2b_abe7, SET_TEXT, 0x2b_abec)
        }
        0x2b_abec => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.edi = cpu.esi.wrapping_add(0x80);
            call(cpu, mem, 0x2b_abf3, SET_TEXT, 0x2b_abf8)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            cpu.ebx = pop_at(cpu, mem, 0x2b_abf9)?;
            initialized(cpu, mem)
        }
    }
}

fn initialized(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2b_abfc)?;
    cpu.eip = 0x2b_abfd;
    Ok(TransferAbi::jump(0x22_f672))
}

pub(super) fn load_function(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_ac02, cpu.ecx.wrapping_add(0x614))?;
    compare(cpu, cpu.eax, 0);
    cpu.eax = if cpu.eax == 0 { 0x2b_aa9b } else { 0x2b_aae7 };
    ret(cpu, mem, 0x2b_ac17, 0)
}

pub(super) fn handle_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_ac18 => {
            cpu.edx = stack(cpu, mem, pc, 4)?;
            let kind = read(cpu, mem, 0x2b_ac1c, cpu.edx)?;
            compare(cpu, kind, 5);
            push_at(cpu, mem, 0x2b_ac1f, cpu.esi)?;
            cpu.esi = cpu.ecx;
            if kind != 5 {
                return pass_event(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x2b_ac24, cpu.edx.wrapping_add(8))?;
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                compare(cpu, cpu.eax, 0xc);
                cpu.eax = cpu.eax.wrapping_sub(0xc);
                if cpu.eax != 0 {
                    return pass_event(cpu, mem);
                }
            }
            cpu.eax = read(cpu, mem, 0x2b_ac2f, cpu.esi.wrapping_add(0x614))?;
            compare(cpu, cpu.eax, 0);
            if cpu.eax == 0 {
                call(cpu, mem, 0x2b_ac41, 0x14_8c21, 0x2b_ac46)
            } else {
                call(cpu, mem, 0x2b_ac3a, 0x14_8a8d, 0x2b_ac3f)
            }
        }
        0x2b_ac4e => {
            cpu.esi = pop_at(cpu, mem, pc)?;
            ret(cpu, mem, 0x2b_ac4f, 4)
        }
        _ => pass_event(cpu, mem),
    }
}

fn pass_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    push_at(cpu, mem, 0x2b_ac46, cpu.edx)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, 0x2b_ac49, 0x23_00ea, 0x2b_ac4e)
}
