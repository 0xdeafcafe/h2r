use super::*;

// ---- item bounds ----

/// Union the bounds of the shown children of the item in EAX into the
/// rectangle at ECX, `[top, left, bottom, right]`; empty when inverted.
pub(super) fn item_bounds(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_afa4 => {
            push_at(cpu, mem, pc, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            pushes(
                cpu,
                mem,
                &[
                    (0x2b_afa7, cpu.ecx),
                    (0x2b_afa8, cpu.ecx),
                    (0x2b_afa9, cpu.esi),
                    (0x2b_afaa, cpu.edi),
                ],
            )?;
            cpu.edi = cpu.ecx;
            for (at, field, value) in [
                (0x2b_afad, 2, 0x7fff),
                (0x2b_afb3, 6, 0x8000),
                (0x2b_afb9, 0, 0x8000),
                (0x2b_afbe, 4, 0x7fff),
            ] {
                set_word(cpu, mem, at, cpu.edi.wrapping_add(field), value)?;
            }
            cpu.esi = read(cpu, mem, 0x2b_afc4, cpu.eax.wrapping_add(0x14))?;
            next_child(cpu, mem)
        }
        0x2b_afd8 | 0x2b_afe6 => shown_child(cpu, mem),
        _ => {
            unite(cpu, mem)?;
            cpu.esi = read(cpu, mem, 0x2b_b02d, cpu.esi.wrapping_add(0x18))?;
            next_child(cpu, mem)
        }
    }
}

/// Bitmap and shader children may be hidden.
fn next_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if !test(cpu, cpu.esi) {
        return bounds_done(cpu, mem);
    }
    cpu.eax = read(cpu, mem, 0x2b_afc9, cpu.esi.wrapping_add(4))?;
    compare(cpu, cpu.eax, 8);
    if cpu.eax == 8 {
        cpu.eax = cpu.esi;
        return call(cpu, mem, 0x2b_afd3, 0x2b_0a48, 0x2b_afd8);
    }
    compare(cpu, cpu.eax, 9);
    if cpu.eax == 9 {
        cpu.eax = cpu.esi;
        return call(cpu, mem, 0x2b_afe1, 0x2b_12ba, 0x2b_afe6);
    }
    set_al(cpu, 0);
    zero(cpu);
    shown_child(cpu, mem)
}

fn shown_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    logic8(cpu, cpu.eax as u8);
    if cpu.eax as u8 != 0 {
        cpu.esi = read(cpu, mem, 0x2b_b02d, cpu.esi.wrapping_add(0x18))?;
        return next_child(cpu, mem);
    }
    cpu.eax = cpu.ebp.wrapping_sub(8);
    cpu.ecx = cpu.esi;
    call(cpu, mem, 0x2b_aff3, BOUNDS, 0x2b_aff8)
}

fn unite(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    /// Where one edge is read, compared and stored, and whether the smaller
    /// value wins.
    struct Edge {
        load: u32,
        check: u32,
        store: u32,
        local: u32,
        field: u32,
        least: bool,
    }
    const EDGES: [Edge; 4] = [
        Edge {
            load: 0x2b_aff8,
            check: 0x2b_affc,
            store: 0x2b_b002,
            local: 6,
            field: 2,
            least: true,
        },
        Edge {
            load: 0x2b_b006,
            check: 0x2b_b00a,
            store: 0x2b_b010,
            local: 2,
            field: 6,
            least: false,
        },
        Edge {
            load: 0x2b_b014,
            check: 0x2b_b018,
            store: 0x2b_b01d,
            local: 8,
            field: 0,
            least: false,
        },
        Edge {
            load: 0x2b_b020,
            check: 0x2b_b023,
            store: 0x2b_b029,
            local: 4,
            field: 4,
            least: true,
        },
    ];
    for edge in EDGES {
        let at = cpu.ebp.wrapping_sub(edge.local);
        if edge.local == 4 {
            cpu.eax = read(cpu, mem, edge.load, at)?;
        } else {
            let value = word(cpu, mem, edge.load, at)?;
            set_low(&mut cpu.eax, value);
        }
        let held = cpu.edi.wrapping_add(edge.field);
        let (value, old) = (cpu.eax as u16, word(cpu, mem, edge.check, held)?);
        compare16(cpu, value, old);
        let (value, old) = (value as i16, old as i16);
        let wins = if edge.least { value < old } else { value > old };
        if wins {
            set_word(cpu, mem, edge.store, held, cpu.eax as u16)?;
        }
    }
    Ok(())
}

fn bounds_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let mut inverted = false;
    for (load, check, far, near) in [(0x2b_b034, 0x2b_b038, 6, 2), (0x2b_b03e, 0x2b_b041, 0, 4)] {
        let value = word(cpu, mem, load, cpu.edi.wrapping_add(far))?;
        let from = word(cpu, mem, check, cpu.edi.wrapping_add(near))?;
        compare16(cpu, value, from);
        let span = value.wrapping_sub(from);
        set_low(&mut cpu.eax, span);
        if (span as i16) < 0 {
            inverted = true;
            break;
        }
    }
    if inverted {
        cpu.eax = zero(cpu);
        store_word(cpu, mem, 0x2b_b049)?;
    }
    cpu.edi = pop_at(cpu, mem, 0x2b_b04a)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_b04b)?;
    leave_ret(cpu, mem, 0x2b_b04c, 0)
}
