use super::*;

// ---- construction and destruction ----

/// The scalar deleting destructor of a widget window.
pub(super) fn delete_window(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x22_cced {
        let flags = byte(cpu, mem, pc, cpu.esp.wrapping_add(4))?;
        logic8(cpu, flags & 1);
        push_at(cpu, mem, 0x22_ccf2, cpu.esi)?;
        cpu.esi = cpu.ecx;
        write(cpu, mem, 0x22_ccf5, cpu.esi, 0x45_76d0)?;
        if flags & 1 != 0 {
            push_at(cpu, mem, 0x22_ccfd, cpu.esi)?;
            return call(cpu, mem, 0x22_ccfe, FREE, 0x22_cd03);
        }
    } else {
        cpu.ecx = pop_at(cpu, mem, pc)?;
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x22_cd06)?;
    ret(cpu, mem, 0x22_cd07, 4)
}

/// The tail of a deleting destructor after the base disposer returned to
/// `back`: free when asked, then return the object.
fn delete_after(back: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == back {
        let flags = byte(cpu, mem, pc, cpu.esp.wrapping_add(8))?;
        logic8(cpu, flags & 1);
        if flags & 1 != 0 {
            push_at(cpu, mem, back + 7, cpu.esi)?;
            return call(cpu, mem, back + 8, FREE, back + 0xd);
        }
    } else {
        cpu.ecx = pop_at(cpu, mem, pc)?;
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, back + 0x10)?;
    ret(cpu, mem, back + 0x11, 4)
}

pub(super) fn delete_pane(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc != 0x22_f5a1 {
        return delete_after(0x22_f5b6, pc, cpu, mem);
    }
    push_at(cpu, mem, pc, cpu.esi)?;
    cpu.esi = cpu.ecx;
    write(cpu, mem, 0x22_f5a4, cpu.esi.wrapping_add(0x74), 0x45_76d0)?;
    write(cpu, mem, 0x22_f5ab, cpu.esi, 0x45_8788)?;
    call(cpu, mem, 0x22_f5b1, DISPOSE_WIDGET, 0x22_f5b6)
}

pub(super) fn delete_group(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc != 0x2b_ac9a {
        return delete_after(0x2b_aca8, pc, cpu, mem);
    }
    push_at(cpu, mem, pc, cpu.esi)?;
    cpu.esi = cpu.ecx;
    write(cpu, mem, 0x2b_ac9d, cpu.esi, 0x45_8788)?;
    call(cpu, mem, 0x2b_aca3, DISPOSE_WIDGET, 0x2b_aca8)
}

/// A player list item over one of the two text handlers at `+74h`.
fn list_item(entry: u32, handler: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc - entry {
        0 => {
            cpu.eax = cpu.esi;
            call(cpu, mem, entry + 2, 0x25_371e, entry + 7)
        }
        7 => {
            cpu.ecx = cpu.esi.wrapping_add(0x74);
            write(cpu, mem, entry + 0xa, cpu.esi, 0x45_8940)?;
            call(cpu, mem, entry + 0x10, handler, entry + 0x15)
        }
        _ => {
            cpu.eax = cpu.esi;
            ret(cpu, mem, entry + 0x17, 0)
        }
    }
}

pub(super) fn player_item(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    list_item(0x2b_ac52, 0x22_f4fa, pc, cpu, mem)
}

pub(super) fn profile_item(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    list_item(0x2b_ac6a, 0x22_f532, pc, cpu, mem)
}

pub(super) fn construct_group(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2b_ac82 {
        push_at(cpu, mem, pc, cpu.esi)?;
        push_word(cpu, mem, 0x2b_ac83, cpu.esp.wrapping_add(8))?;
        cpu.esi = cpu.ecx;
        return call(cpu, mem, 0x2b_ac89, CONSTRUCT_WIDGET, 0x2b_ac8e);
    }
    write(cpu, mem, pc, cpu.esi, 0x45_c4d0)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2b_ac96)?;
    ret(cpu, mem, 0x2b_ac97, 4)
}

pub(super) fn construct_tabs(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2b_41bc {
        push_at(cpu, mem, pc, cpu.esi)?;
        push_word(cpu, mem, 0x2b_41bd, cpu.esp.wrapping_add(8))?;
        cpu.esi = cpu.eax;
        push_at(cpu, mem, 0x2b_41c3, 5)?;
        cpu.eax = pop_at(cpu, mem, 0x2b_41c5)?;
        return call(cpu, mem, 0x2b_41c6, CONSTRUCT_WIDGET, 0x2b_41cb);
    }
    let focused = cpu.esi.wrapping_add(0x70);
    read(cpu, mem, pc, focused)?;
    write(cpu, mem, pc, focused, 0)?;
    zero(cpu);
    write(cpu, mem, 0x2b_41cf, cpu.esi, 0x45_b570)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2b_41d7)?;
    ret(cpu, mem, 0x2b_41d8, 4)
}

/// Focus the default button at `+14h`, if any, then initialize the widget.
pub(super) fn initialize_tabs(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x2b_41db, cpu.ecx.wrapping_add(0x14))?;
    if test(cpu, cpu.eax) {
        write(cpu, mem, 0x2b_41e2, cpu.ecx.wrapping_add(0x70), cpu.eax)?;
    }
    jump(cpu, 0x2b_41e5, INITIALIZE_WIDGET)
}

pub(super) fn construct_scene(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2b_0b5e {
        pushes(cpu, mem, &[(pc, cpu.esi), (0x2b_0b5f, 0), (0x2b_0b61, 7)])?;
        cpu.esi = cpu.eax;
        cpu.eax = pop_at(cpu, mem, 0x2b_0b65)?;
        return call(cpu, mem, 0x2b_0b66, CONSTRUCT_WIDGET, 0x2b_0b6b);
    }
    let (widget, block) = (cpu.esi, cpu.edi);
    write(cpu, mem, pc, widget, 0x45_ada8)?;
    write(cpu, mem, 0x2b_0b71, widget.wrapping_add(0x70), block)?;
    let kind = word(cpu, mem, 0x2b_0b74, block.wrapping_add(4))?;
    let kind = dec16(cpu, kind);
    set_low(&mut cpu.eax, kind);
    set_word(cpu, mem, 0x2b_0b7a, widget.wrapping_add(0x68), kind)?;
    cpu.eax = read(cpu, mem, 0x2b_0b7e, block.wrapping_add(0x38))?;
    write(cpu, mem, 0x2b_0b81, widget.wrapping_add(0x20), cpu.eax)?;
    cpu.eax = read(cpu, mem, 0x2b_0b84, block.wrapping_add(0x3c))?;
    write(cpu, mem, 0x2b_0b87, widget.wrapping_add(0x24), cpu.eax)?;
    let depth = word(cpu, mem, 0x2b_0b8a, block.wrapping_add(8))?;
    set_low(&mut cpu.eax, depth);
    set_word(cpu, mem, 0x2b_0b8e, widget.wrapping_add(0x6a), depth)?;
    cpu.eax = widget;
    cpu.esi = pop_at(cpu, mem, 0x2b_0b94)?;
    ret(cpu, mem, 0x2b_0b95, 0)
}

/// `dec` on a word, which keeps CF.
fn dec16(cpu: &mut CpuAbi, value: u16) -> u16 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    compare16(cpu, value, 1);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

pub(super) fn construct_shader(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_1111 => {
            pushes(
                cpu,
                mem,
                &[
                    (pc, cpu.esi),
                    (0x2b_1112, cpu.edi),
                    (0x2b_1113, 0),
                    (0x2b_1115, 9),
                ],
            )?;
            cpu.esi = cpu.eax;
            cpu.eax = pop_at(cpu, mem, 0x2b_1119)?;
            call(cpu, mem, 0x2b_111a, CONSTRUCT_WIDGET, 0x2b_111f)
        }
        0x2b_111f => {
            let widget = cpu.esi;
            let team = widget.wrapping_add(0x84);
            word(cpu, mem, pc, team)?;
            set_word(cpu, mem, pc, team, u16::MAX)?;
            logic16(cpu, u16::MAX);
            write(cpu, mem, 0x2b_1127, widget.wrapping_add(0x70), cpu.ebx)?;
            write(cpu, mem, 0x2b_112a, widget, 0x45_adf0)?;
            cpu.eax = zero(cpu);
            cpu.edi = widget.wrapping_add(0x74);
            for pc in 0x2b_1135..0x2b_1139 {
                store_word(cpu, mem, pc)?;
            }
            cpu.eax = read(cpu, mem, 0x2b_1139, widget.wrapping_add(0x70))?;
            cpu.ecx = read(cpu, mem, 0x2b_113c, cpu.eax.wrapping_add(0x1c))?;
            write(cpu, mem, 0x2b_113f, widget.wrapping_add(0x20), cpu.ecx)?;
            cpu.ecx = read(cpu, mem, 0x2b_1142, cpu.eax.wrapping_add(0x20))?;
            write(cpu, mem, 0x2b_1145, widget.wrapping_add(0x24), cpu.ecx)?;
            for (at, store, from, to) in [
                (0x2b_1148, 0x2b_114c, 4, 0x68),
                (0x2b_1150, 0x2b_1154, 8, 0x6a),
            ] {
                let value = word(cpu, mem, at, cpu.ebx.wrapping_add(from))?;
                set_low(&mut cpu.ecx, value);
                set_word(cpu, mem, store, widget.wrapping_add(to), value)?;
            }
            cpu.eax = read(cpu, mem, 0x2b_1158, cpu.eax.wrapping_add(0x10))?;
            compare(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return call(cpu, mem, 0x2b_1160, 0x23_625d, 0x2b_1165);
            }
            shader_built(cpu, mem)
        }
        _ => shader_built(cpu, mem),
    }
}

fn shader_built(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2b_1165)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2b_1168)?;
    ret(cpu, mem, 0x2b_1169, 0)
}

/// Allocate, construct and attach a bitmap widget for the pane in ESI.
pub(super) fn add_bitmap(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x22_fa30 => {
            push_at(cpu, mem, pc, 0x90)?;
            call(cpu, mem, 0x22_fa35, ALLOCATE, 0x22_fa3a)
        }
        0x22_fa3a => {
            if test(cpu, cpu.eax) {
                push_word(cpu, mem, 0x22_fa3e, cpu.esp.wrapping_add(4))?;
                return call(cpu, mem, 0x22_fa42, 0x2b_01eb, 0x22_fa47);
            }
            cpu.eax = zero(cpu);
            attach_bitmap(cpu, mem)
        }
        0x22_fa47 => attach_bitmap(cpu, mem),
        _ => ret(cpu, mem, 0x22_fa58, 4),
    }
}

fn attach_bitmap(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if test(cpu, cpu.eax) {
        set_byte(cpu, mem, 0x22_fa4f, cpu.eax.wrapping_add(0x6c), 1)?;
        return call(cpu, mem, 0x22_fa53, ATTACH, 0x22_fa58);
    }
    ret(cpu, mem, 0x22_fa58, 4)
}

pub(super) fn add_shader(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_af38 => {
            push_at(cpu, mem, pc, 0x88)?;
            call(cpu, mem, 0x2b_af3d, ALLOCATE, 0x2b_af42)
        }
        0x2b_af42 => {
            if test(cpu, cpu.eax) {
                return call(cpu, mem, 0x2b_af46, 0x2b_1111, 0x2b_af4b);
            }
            cpu.eax = zero(cpu);
            attach_shader(cpu, mem)
        }
        _ => attach_shader(cpu, mem),
    }
}

fn attach_shader(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if test(cpu, cpu.eax) {
        set_byte(cpu, mem, 0x2b_af53, cpu.eax.wrapping_add(0x6c), 1)?;
        return jump(cpu, 0x2b_af57, ATTACH);
    }
    ret(cpu, mem, 0x2b_af5c, 0)
}

pub(super) fn add_model(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_af5d => {
            pushes(
                cpu,
                mem,
                &[(pc, cpu.esi), (0x2b_af5e, cpu.edi), (0x2b_af5f, 0x78)],
            )?;
            call(cpu, mem, 0x2b_af61, ALLOCATE, 0x2b_af66)
        }
        0x2b_af66 => {
            if test(cpu, cpu.eax) {
                push_word(cpu, mem, 0x2b_af6a, cpu.esp.wrapping_add(0x18))?;
                cpu.esi = cpu.eax;
                push_word(cpu, mem, 0x2b_af70, cpu.esp.wrapping_add(0x18))?;
                return call(cpu, mem, 0x2b_af74, 0x2a_fd97, 0x2b_af79);
            }
            cpu.edi = zero(cpu);
            attach_model(cpu, mem)
        }
        0x2b_af79 => {
            cpu.edi = cpu.eax;
            attach_model(cpu, mem)
        }
        0x2b_af92 => {
            push_word(cpu, mem, pc, cpu.esp.wrapping_add(0x10))?;
            cpu.ecx = cpu.edi;
            call(cpu, mem, 0x2b_af98, 0x2a_fdbc, 0x2b_af9d)
        }
        _ => model_added(cpu, mem),
    }
}

fn attach_model(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if test(cpu, cpu.edi) {
        cpu.esi = stack(cpu, mem, 0x2b_af83, 0xc)?;
        cpu.eax = cpu.edi;
        set_byte(cpu, mem, 0x2b_af89, cpu.edi.wrapping_add(0x6c), 1)?;
        return call(cpu, mem, 0x2b_af8d, ATTACH, 0x2b_af92);
    }
    model_added(cpu, mem)
}

fn model_added(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = cpu.edi;
    cpu.edi = pop_at(cpu, mem, 0x2b_af9f)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_afa0)?;
    ret(cpu, mem, 0x2b_afa1, 0x10)
}

/// Add a player row of the kind the flags at EBX ask for, then name it.
pub(super) fn add_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_aeb1 => {
            let flags = byte(cpu, mem, pc, cpu.ebx)?;
            logic8(cpu, flags & 0x10);
            pushes(cpu, mem, &[(0x2b_aeb4, cpu.esi), (0x2b_aeb5, cpu.edi)])?;
            if flags & 0x10 != 0 {
                push_at(cpu, mem, 0x2b_aeb8, 0xf8)?;
                call(cpu, mem, 0x2b_aebd, ALLOCATE, 0x2b_aec2)
            } else {
                push_at(cpu, mem, 0x2b_aeda, 0x2b8)?;
                call(cpu, mem, 0x2b_aedf, ALLOCATE, 0x2b_aee4)
            }
        }
        0x2b_aec2 | 0x2b_aee4 => {
            cpu.esi = cpu.eax;
            if !test(cpu, cpu.esi) {
                cpu.edi = zero(cpu);
                return name_player(cpu, mem);
            }
            let (load, at, back) = if pc == 0x2b_aec2 {
                (0x2b_aec8, 0x2b_aecc, 0x2b_aed1)
            } else {
                (0x2b_aeea, 0x2b_aeee, 0x2b_aef3)
            };
            cpu.eax = stack(cpu, mem, load, 0xc)?;
            call(cpu, mem, at, 0x1a_2c81, back)
        }
        0x2b_aed1 => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x2b_aed3, 0x2b_ac52, 0x2b_aed8)
        }
        0x2b_aef3 => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x2b_aef5, 0x2b_ac6a, 0x2b_aefa)
        }
        0x2b_aed8 | 0x2b_aefa => {
            cpu.edi = cpu.eax;
            name_player(cpu, mem)
        }
        0x2b_af13 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_word(cpu, mem, 0x2b_af14, cpu.esp.wrapping_add(0x14))?;
            push_at(cpu, mem, 0x2b_af18, cpu.edi)?;
            call(cpu, mem, 0x2b_af19, 0x25_3765, 0x2b_af1e)
        }
        0x2b_af1e => {
            cpu.eax = read(cpu, mem, pc, cpu.edi)?;
            cpu.ecx = cpu.edi;
            let method = read(cpu, mem, 0x2b_af22, cpu.eax.wrapping_add(0x3c))?;
            call(cpu, mem, 0x2b_af22, method, 0x2b_af25)
        }
        0x2b_af25 => {
            cpu.edx = read(cpu, mem, pc, cpu.eax)?;
            push_at(cpu, mem, 0x2b_af27, 0x45_0aac)?;
            cpu.ecx = cpu.eax;
            let method = read(cpu, mem, 0x2b_af2e, cpu.edx.wrapping_add(4))?;
            call(cpu, mem, 0x2b_af2e, method, 0x2b_af31)
        }
        _ => player_added(cpu, mem),
    }
}

fn name_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if test(cpu, cpu.edi) {
        cpu.esi = stack(cpu, mem, 0x2b_af04, 0xc)?;
        cpu.eax = cpu.edi;
        set_byte(cpu, mem, 0x2b_af0a, cpu.edi.wrapping_add(0x6c), 1)?;
        return call(cpu, mem, 0x2b_af0e, ATTACH, 0x2b_af13);
    }
    player_added(cpu, mem)
}

fn player_added(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = cpu.edi;
    cpu.edi = pop_at(cpu, mem, 0x2b_af33)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_af34)?;
    ret(cpu, mem, 0x2b_af35, 8)
}
