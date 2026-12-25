use super::*;

/// ECX the screen: the focused squad's members, description, map and roster.
pub(super) fn update_browser(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const PLATES: i32 = -0x754;
    // EBX holds the focused session, or zero.
    loop {
        pc = match pc {
            0x25_3339 => {
                enter(cpu, mem, pc, 0x754)?;
                pushes(cpu, mem, 0x25_3342, &[cpu.ebx, cpu.esi])?;
                cpu.esi = cpu.ecx;
                cpu.eax = cpu.esi.wrapping_add(0x614);
                write(cpu, mem, 0x25_334c, frame(cpu, -0x10), cpu.esi)?;
                return go(cpu, mem, 0x25_30a4, 0x25_3354);
            }
            0x25_3354 => {
                cpu.ebx = cpu.eax;
                let mut hosted = test(cpu, cpu.ebx);
                if hosted {
                    let kind = read(cpu, mem, 0x25_335a, cpu.ebx.wrapping_add(0xa0))?;
                    hosted = !equal(cpu, kind, 0);
                }
                let playing = u8::from(cpu.ebx != 0 && hosted);
                set_byte(cpu, mem, 0x25_3361, frame(cpu, -1), playing)?;
                let found = test(cpu, cpu.ebx);
                push_at(cpu, mem, 0x25_336d, cpu.edi)?;
                if !found {
                    0x25_340c
                } else {
                    pushes(cpu, mem, 0x25_3374, &[0x2b_0149, 0x10, 0x74])?;
                    cpu.eax = frame(cpu, PLATES);
                    push_at(cpu, mem, 0x25_3383, cpu.eax)?;
                    return go(cpu, mem, BUILD_ITEMS, 0x25_3389);
                }
            }
            0x25_3389 => {
                let count = word(cpu, mem, pc, cpu.ebx.wrapping_add(0xbc))?;
                cpu.ecx = count as i16 as u32;
                test(cpu, cpu.ecx);
                if (cpu.ecx as i32) <= 0 {
                    0x25_33fc
                } else {
                    cpu.edx = cpu.ebx.wrapping_add(0x5c0);
                    write(cpu, mem, 0x25_339a, frame(cpu, -0xc), cpu.edx)?;
                    cpu.edx = cpu.ebx.wrapping_add(0x5e0);
                    write(cpu, mem, 0x25_33a3, frame(cpu, -8), cpu.edx)?;
                    cpu.eax = frame(cpu, PLATES);
                    cpu.edx = cpu.ebx.wrapping_add(0x17e);
                    write(cpu, mem, 0x25_33b2, frame(cpu, -0x14), cpu.ecx)?;
                    0x25_33b5
                }
            }
            0x25_33b5 => {
                // One 74h-byte plate per member.
                let mut flags = read(cpu, mem, pc, cpu.eax)? | 1;
                write(cpu, mem, pc, cpu.eax, flags)?;
                logic_flags(cpu, flags);
                let playing = byte(cpu, mem, 0x25_33b8, frame(cpu, -1))?;
                sub_flags(cpu, playing.into(), 0, 8);
                cpu.ecx = cpu.eax.wrapping_add(0x48);
                write(cpu, mem, 0x25_33bf, cpu.ecx.wrapping_sub(0x44), cpu.edx)?;
                if playing != 0 {
                    cpu.esi = read(cpu, mem, 0x25_33c4, frame(cpu, -8))?;
                    flags = read(cpu, mem, 0x25_33c7, cpu.eax)? | 2;
                    write(cpu, mem, 0x25_33c7, cpu.eax, flags)?;
                    logic_flags(cpu, flags);
                    let teams = byte(cpu, mem, 0x25_33ca, cpu.ebx.wrapping_add(0xb0))?;
                    sub_flags(cpu, teams.into(), 0, 8);
                    cpu.edi = cpu.ecx;
                    copy16(cpu, mem, 0x25_33d3)?;
                    if teams != 0 {
                        cpu.esi = read(cpu, mem, 0x25_33d9, frame(cpu, -0xc))?;
                        let team = word(cpu, mem, 0x25_33dc, cpu.esi)?;
                        low16(&mut cpu.esi, team);
                        flags = read(cpu, mem, 0x25_33df, cpu.eax)? | 4;
                        write(cpu, mem, 0x25_33df, cpu.eax, flags)?;
                        logic_flags(cpu, flags);
                        set_word(cpu, mem, 0x25_33e2, cpu.ecx.wrapping_add(0x14), team)?;
                    }
                }
                for (at, local, step) in [(0x25_33e6, -8, 0x10), (0x25_33ea, -0xc, 2)] {
                    let value = read(cpu, mem, at, frame(cpu, local))?;
                    let value = add(cpu, value, step);
                    write(cpu, mem, at, frame(cpu, local), value)?;
                }
                cpu.edx = add(cpu, cpu.edx, 0x40);
                cpu.eax = add(cpu, cpu.eax, 0x74);
                let left = read(cpu, mem, 0x25_33f4, frame(cpu, -0x14))?;
                let left = dec(cpu, left);
                write(cpu, mem, 0x25_33f4, frame(cpu, -0x14), left)?;
                if left != 0 {
                    0x25_33b5
                } else {
                    cpu.esi = read(cpu, mem, 0x25_33f9, frame(cpu, -0x10))?;
                    0x25_33fc
                }
            }
            0x25_33fc => {
                let count = word(cpu, mem, pc, cpu.ebx.wrapping_add(0xbc))?;
                cpu.eax = count as i16 as u32;
                push_at(cpu, mem, 0x25_3403, cpu.eax)?;
                cpu.eax = frame(cpu, PLATES);
                0x25_3410
            }
            0x25_340c => {
                push_at(cpu, mem, pc, 0)?;
                cpu.eax = zero(cpu);
                0x25_3410
            }
            0x25_3410 => {
                push_at(cpu, mem, pc, cpu.esi)?;
                return go(cpu, mem, 0x22_f042, 0x25_3416);
            }
            0x25_3416 => return child(cpu, mem, cpu.esi, 6, 2, 0x25_3423),
            0x25_3423 => {
                cpu.edi = cpu.eax;
                return child(cpu, mem, cpu.esi, 8, 4, 0x25_3432);
            }
            0x25_3432 => {
                let titled = test(cpu, cpu.edi);
                write(cpu, mem, 0x25_3434, frame(cpu, -8), cpu.eax)?;
                if !titled {
                    0x25_34c2
                } else if !test(cpu, cpu.ebx) {
                    cpu.eax = cpu.esi.wrapping_add(0x614);
                    return go(cpu, mem, 0x25_2b5e, 0x25_34ae);
                } else {
                    let playing = byte(cpu, mem, 0x25_3441, frame(cpu, -1))?;
                    if equal8(cpu, playing.into(), 0) {
                        cpu.eax = 0x400_0423;
                    } else {
                        cpu.eax = read(cpu, mem, 0x25_3447, cpu.ebx.wrapping_add(0xa0))?;
                        cpu.eax = describe_game(cpu);
                    }
                    0x25_34bc
                }
            }
            0x25_34ae => {
                spread_al(cpu);
                cpu.eax = and(cpu, cpu.eax, 0x100_00b4);
                cpu.eax = add(cpu, cpu.eax, 0x700_0180);
                0x25_34bc
            }
            0x25_34bc => {
                push_at(cpu, mem, pc, cpu.eax)?;
                return go(cpu, mem, SET_STRING, 0x25_34c2);
            }
            0x25_34c2 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -8))?;
                if !test(cpu, cpu.ecx) {
                    0x25_352c
                } else {
                    let found = test(cpu, cpu.ebx);
                    push_at(cpu, mem, 0x25_34cb, 0xa)?;
                    cpu.edx = pop_at(cpu, mem, 0x25_34cd)?;
                    if found {
                        game_frame(cpu, mem)?;
                    }
                    return go(cpu, mem, SET_FRAME, 0x25_352c);
                }
            }
            0x25_352c => return child(cpu, mem, cpu.esi, 6, 3, 0x25_3539),
            0x25_3539 => {
                cpu.edi = cpu.eax;
                return child(cpu, mem, cpu.esi, 8, 1, 0x25_3548);
            }
            0x25_3548 => {
                let titled = test(cpu, cpu.edi);
                write(cpu, mem, 0x25_354a, frame(cpu, -8), cpu.eax)?;
                if !titled {
                    0x25_359c
                } else if !test(cpu, cpu.ebx) {
                    0x25_3592
                } else {
                    let playing = byte(cpu, mem, 0x25_3553, frame(cpu, -1))?;
                    sub_flags(cpu, playing.into(), 0, 8);
                    let map = read(cpu, mem, 0x25_3557, cpu.ebx.wrapping_add(0xac))?;
                    push_at(cpu, mem, 0x25_3557, map)?;
                    if playing != 0 {
                        return go(cpu, mem, 0x19_c5f0, 0x25_3564);
                    }
                    return go(cpu, mem, 0x19_c1f0, 0x25_3586);
                }
            }
            0x25_3564 => {
                if !test(cpu, cpu.eax) {
                    0x25_3592
                } else {
                    push_at(cpu, mem, 0x25_3568, cpu.eax)?;
                    return go(cpu, mem, 0x2a_fd70, 0x25_356e);
                }
            }
            0x25_3586 => {
                if !test(cpu, cpu.eax) {
                    0x25_3592
                } else {
                    push_at(cpu, mem, 0x25_358a, cpu.eax)?;
                    return go(cpu, mem, 0x2a_fd10, 0x25_3590);
                }
            }
            0x25_356e | 0x25_3590 => {
                cpu.esi = cpu.eax;
                return text_of(cpu, mem, cpu.edi, 0x25_3577);
            }
            0x25_3577 => return set_text(cpu, mem, cpu.esi, 0x25_357f),
            0x25_357f => 0x25_359c,
            0x25_3592 => {
                push_at(cpu, mem, pc, 0x700_0180)?;
                return go(cpu, mem, SET_STRING, 0x25_359c);
            }
            0x25_359c => {
                cpu.esi = read(cpu, mem, pc, frame(cpu, -8))?;
                if !test(cpu, cpu.esi) {
                    0x25_35e8
                } else {
                    push_at(cpu, mem, 0x25_35a3, 0)?;
                    return go(cpu, mem, SET_PICTURE, 0x25_35aa);
                }
            }
            0x25_35aa => {
                if !test(cpu, cpu.ebx) {
                    0x25_35e8
                } else {
                    let kind = read(cpu, mem, 0x25_35ae, cpu.ebx.wrapping_add(0xa0))?;
                    sub_flags(cpu, kind, 0, 32);
                    let map = read(cpu, mem, 0x25_35b5, cpu.ebx.wrapping_add(0xac))?;
                    push_at(cpu, mem, 0x25_35b5, map)?;
                    if kind != 0 {
                        return go(cpu, mem, 0x19_c5f0, 0x25_35c2);
                    }
                    return go(cpu, mem, 0x19_c1f0, 0x25_35d0);
                }
            }
            0x25_35c2 | 0x25_35d0 => {
                if !test(cpu, cpu.eax) {
                    0x25_35e8
                } else {
                    let field = if pc == 0x25_35c2 { 8 } else { 0xc };
                    cpu.eax = read(cpu, mem, pc + 4, cpu.eax.wrapping_add(field))?;
                    low16(&mut cpu.ecx, 0);
                    logic_flags(cpu, 0);
                    return go(cpu, mem, MAP_PICTURE, 0x25_35df);
                }
            }
            0x25_35df => {
                cpu.esi = read(cpu, mem, pc, frame(cpu, -8))?;
                push_at(cpu, mem, 0x25_35e2, cpu.eax)?;
                return go(cpu, mem, SET_PICTURE, 0x25_35e8);
            }
            0x25_35e8 => {
                cpu.eax = cpu.ebx.wrapping_add(0x17e);
                cpu.edi = zero(cpu);
                write(cpu, mem, 0x25_35f0, frame(cpu, -0xc), cpu.eax)?;
                0x25_35f3
            }
            0x25_35f3 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -0x10))?;
                push_at(cpu, mem, 0x25_35f6, 0)?;
                cpu.eax = cpu.edi.wrapping_add(4);
                pushes(cpu, mem, 0x25_35fb, &[cpu.eax, 6])?;
                return go(cpu, mem, FIND_CHILD, 0x25_3603);
            }
            0x25_3603 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -0x10))?;
                cpu.esi = cpu.eax;
                push_at(cpu, mem, 0x25_3608, 0)?;
                cpu.eax = cpu.edi.wrapping_add(5);
                pushes(cpu, mem, 0x25_360d, &[cpu.eax, 8])?;
                return go(cpu, mem, FIND_CHILD, 0x25_3615);
            }
            0x25_3615 => {
                let shown = test(cpu, cpu.esi);
                write(cpu, mem, 0x25_3617, frame(cpu, -8), cpu.eax)?;
                if !shown {
                    0x25_3646
                } else {
                    let mut member = test(cpu, cpu.ebx);
                    if member {
                        let count = word(cpu, mem, 0x25_3620, cpu.ebx.wrapping_add(0xbc))?;
                        cpu.eax = count as i16 as u32;
                        member = less(cpu, cpu.edi, cpu.eax);
                    }
                    if member {
                        cpu.eax = read(cpu, mem, 0x25_362b, cpu.esi)?;
                        cpu.ecx = cpu.esi;
                        set_byte(cpu, mem, 0x25_362f, cpu.esi.wrapping_add(0x6e), 1)?;
                        return virtual_call(cpu, mem, cpu.eax, 0x3c, 0x25_3636);
                    }
                    set_byte(cpu, mem, 0x25_3642, cpu.esi.wrapping_add(0x6e), 0)?;
                    0x25_3646
                }
            }
            0x25_3636 => {
                let name = read(cpu, mem, pc, frame(cpu, -0xc))?;
                push_at(cpu, mem, pc, name)?;
                cpu.edx = read(cpu, mem, 0x25_3639, cpu.eax)?;
                cpu.ecx = cpu.eax;
                return virtual_call(cpu, mem, cpu.edx, 4, 0x25_3640);
            }
            0x25_3640 => 0x25_3646,
            0x25_3646 => {
                cpu.eax = read(cpu, mem, pc, frame(cpu, -8))?;
                if test(cpu, cpu.eax) {
                    if test(cpu, cpu.ebx) {
                        let count = word(cpu, mem, 0x25_3651, cpu.ebx.wrapping_add(0xbc))?;
                        cpu.ecx = count as i16 as u32;
                        let visible = less(cpu, cpu.edi, cpu.ecx);
                        set_al_of(&mut cpu.ecx, visible);
                        set_byte(
                            cpu,
                            mem,
                            0x25_365d,
                            cpu.eax.wrapping_add(0x6e),
                            visible.into(),
                        )?;
                    } else {
                        set_byte(cpu, mem, 0x25_3662, cpu.eax.wrapping_add(0x6e), 0)?;
                    }
                }
                let name = read(cpu, mem, 0x25_3666, frame(cpu, -0xc))?;
                let name = add(cpu, name, 0x40);
                write(cpu, mem, 0x25_3666, frame(cpu, -0xc), name)?;
                cpu.edi = inc(cpu, cpu.edi);
                sub_flags(cpu, cpu.edi, 0x10, 32);
                if cpu.edi < 0x10 {
                    0x25_35f3
                } else {
                    cpu.eax = read(cpu, mem, 0x25_3670, frame(cpu, -0x10))?;
                    let widget = byte(cpu, mem, 0x25_3673, cpu.eax.wrapping_add(0x42))?;
                    cpu.eax = widget as i8 as u32;
                    set_al_of(&mut cpu.ebx, true);
                    cpu.eax >>= 1;
                    let hidden = test8(cpu, cpu.ebx & cpu.eax);
                    cpu.edi = pop_at(cpu, mem, 0x25_367d)?;
                    if hidden {
                        0x25_3692
                    } else {
                        return go(cpu, mem, 0x5_9330, 0x25_3685);
                    }
                }
            }
            0x25_3685 => {
                if test8(cpu, cpu.eax) {
                    0x25_3692
                } else {
                    return go(cpu, mem, 0x5_9260, 0x25_368e);
                }
            }
            0x25_368e => {
                if test8(cpu, cpu.eax) {
                    0x25_3692
                } else {
                    0x25_3694
                }
            }
            0x25_3692 => {
                set_al_of(&mut cpu.ebx, false);
                logic_flags(cpu, 0);
                0x25_3694
            }
            0x25_3694 => {
                cpu.ecx = read(cpu, mem, pc, frame(cpu, -0x10))?;
                set_byte(
                    cpu,
                    mem,
                    0x25_3697,
                    cpu.ecx.wrapping_add(0x938),
                    cpu.ebx as u8,
                )?;
                return go(cpu, mem, UPDATE_WIDGET, 0x25_36a2);
            }
            _ => {
                cpu.esi = pop_at(cpu, mem, 0x25_36a2)?;
                cpu.ebx = pop_at(cpu, mem, 0x25_36a3)?;
                return leave_ret(cpu, mem, 0x25_36a4, 0);
            }
        };
    }
}

/// The description of the session's game kind in EAX, with the flags of the
/// `dec` chain that picks it.
fn describe_game(cpu: &mut CpuAbi) -> u32 {
    for (steps, text) in [
        (1, 0x1000_010d),
        (1, 0x600_010f),
        (1, 0x700_0110),
        (1, 0x400_0237),
        (3, 0xa00_0113),
        (1, 0xb00_0115),
        (1, 0x700_010e),
    ] {
        cpu.eax = if steps == 1 {
            dec(cpu, cpu.eax)
        } else {
            sub(cpu, cpu.eax, steps)
        };
        if cpu.eax == 0 {
            return text;
        }
    }
    0x700_0180
}

/// EDX the icon frame for a found session; 10 if nothing matches.
fn game_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    let playing = byte(cpu, mem, 0x25_34d0, frame(cpu, -1))?;
    if !equal8(cpu, playing.into(), 0) {
        cpu.eax = read(cpu, mem, 0x25_34d6, cpu.ebx.wrapping_add(0xa0))?;
        let mut chosen = None;
        for (steps, icon) in [
            (1, Some(6)),
            (1, None),
            (1, Some(3)),
            (1, Some(1)),
            (3, Some(4)),
            (1, Some(8)),
            (1, Some(7)),
        ] {
            cpu.eax = if steps == 1 {
                dec(cpu, cpu.eax)
            } else {
                sub(cpu, cpu.eax, steps)
            };
            if cpu.eax == 0 {
                chosen = Some(icon);
                break;
            }
        }
        match chosen {
            Some(None) => cpu.edx = zero(cpu),
            Some(Some(1)) => {
                cpu.edx = zero(cpu);
                cpu.edx = inc(cpu, cpu.edx);
            }
            Some(Some(icon)) => {
                push_at(cpu, mem, 0x25_34f3, icon)?;
                cpu.edx = pop_at(cpu, mem, 0x25_351d)?;
            }
            None => {}
        }
    } else {
        cpu.eax = read(cpu, mem, 0x25_3503, cpu.ebx.wrapping_add(0xa8))?;
        cpu.eax = sub(cpu, cpu.eax, 0);
        if cpu.eax == 0 {
            cpu.edx = zero(cpu);
            return Ok(());
        }
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            cpu.edx = zero(cpu);
            cpu.edx = inc(cpu, cpu.edx);
            return Ok(());
        }
        cpu.eax = dec(cpu, cpu.eax);
        let icon = if cpu.eax == 0 {
            2
        } else {
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                return Ok(());
            }
            3
        };
        push_at(cpu, mem, 0x25_3517, icon)?;
        cpu.edx = pop_at(cpu, mem, 0x25_351d)?;
    }
    Ok(())
}
