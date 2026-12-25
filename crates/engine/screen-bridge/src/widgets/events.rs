use super::*;

// ---- events and fan-out ----

/// Call every handler chained from `[eax]` with the caller's arguments. The
/// handler object starts four bytes before its chain link.
fn broadcast(entry: u32, arguments: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    // The one-argument body's loop starts five bytes in, as does the other's.
    let body = entry + 5;
    let extra = arguments - 1;
    let back = body + 0x13 + extra * 4;
    if pc == entry {
        push_at(cpu, mem, entry, cpu.esi)?;
        cpu.esi = read(cpu, mem, entry + 1, cpu.eax)?;
    } else {
        cpu.esi = read(cpu, mem, back, cpu.esi.wrapping_add(4))?;
    }
    if !test(cpu, cpu.esi) {
        let pop = back + 7;
        cpu.esi = pop_at(cpu, mem, pop)?;
        return ret(cpu, mem, pop + 1, arguments * 4);
    }
    let offset = 4 + arguments * 4;
    push_word(cpu, mem, body, cpu.esp.wrapping_add(offset))?;
    cpu.ecx = cpu.esi;
    let mut at = body + 6;
    if arguments == 2 {
        push_word(cpu, mem, at, cpu.esp.wrapping_add(offset))?;
        at += 4;
    }
    // `neg ecx; lea eax, [esi - 4]; sbb ecx, ecx; and ecx, eax`.
    let borrow = u32::from(cpu.ecx != 0);
    compare(cpu, 0, cpu.ecx);
    cpu.eax = cpu.esi.wrapping_sub(4);
    compare(cpu, 0, borrow);
    cpu.ecx = 0u32.wrapping_sub(borrow) & cpu.eax;
    logic_flags(cpu, cpu.ecx);
    cpu.eax = read(cpu, mem, at + 0xb, cpu.ecx)?;
    let method = read(cpu, mem, at + 0xd, cpu.eax)?;
    call(cpu, mem, at + 0xd, method, back)
}

pub(super) fn broadcast_one(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    broadcast(0x24_c7c1, 1, pc, cpu, mem)
}

pub(super) fn broadcast_two(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    broadcast(0x24_c7e4, 2, pc, cpu, mem)
}

/// Where the focus walk goes at a list's end.
#[derive(Clone, Copy)]
struct Walk {
    /// The link followed.
    step: u32,
    /// The link rewound to wrap around.
    back: u32,
    /// The walk's first instruction.
    start: u32,
}

const FORWARD: Walk = Walk {
    step: 0x18,
    back: 0x1c,
    start: 0x2b_4205,
};
const BACKWARD: Walk = Walk {
    step: 0x1c,
    back: 0x18,
    start: 0x2b_4247,
};

/// The next enabled button from ESI, wrapping around the chain.
fn next_button(cpu: &mut CpuAbi, mem: &mut Guest, walk: Walk) -> Result<bool, GuestFault> {
    let Walk { step, back, start } = walk;
    loop {
        cpu.eax = read(cpu, mem, start, cpu.esi.wrapping_add(step))?;
        if test(cpu, cpu.eax) {
            cpu.esi = cpu.eax;
        } else {
            loop {
                cpu.eax = read(cpu, mem, start + 0xd, cpu.esi.wrapping_add(back))?;
                if !test(cpu, cpu.eax) {
                    break;
                }
                cpu.esi = cpu.eax;
            }
        }
        if !test(cpu, cpu.esi) {
            return Ok(false);
        }
        let enabled = byte(cpu, mem, start + 0x18, cpu.esi.wrapping_add(0x6e))?;
        compare_byte(cpu, enabled, 0);
        if enabled != 0 {
            return Ok(true);
        }
    }
}

pub(super) fn compare_byte(cpu: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(cpu, a.into(), b.into(), 8);
}

/// Events 2 and 4 move the focus; the rest go to the base handler.
pub(super) fn tab_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_41ea => {
            pushes(cpu, mem, &[(pc, cpu.esi), (0x2b_41eb, cpu.edi)])?;
            cpu.edi = cpu.ecx;
            cpu.ecx = stack(cpu, mem, 0x2b_41ee, 0xc)?;
            cpu.eax = read(cpu, mem, 0x2b_41f2, cpu.ecx)?;
            cpu.eax = dec(cpu, cpu.eax);
            cpu.eax = dec(cpu, cpu.eax);
            let walk = if cpu.eax == 0 {
                BACKWARD
            } else {
                cpu.eax = dec(cpu, cpu.eax);
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax != 0 {
                    push_at(cpu, mem, 0x2b_4267, cpu.ecx)?;
                    cpu.ecx = cpu.edi;
                    return call(cpu, mem, 0x2b_426a, 0x22_ec73, 0x2b_426f);
                }
                FORWARD
            };
            let load = if walk.step == FORWARD.step {
                0x2b_41fc
            } else {
                0x2b_423e
            };
            cpu.ecx = read(cpu, mem, load, cpu.edi.wrapping_add(0x70))?;
            if test(cpu, cpu.ecx) {
                cpu.esi = cpu.ecx;
                if next_button(cpu, mem, walk)? {
                    compare(cpu, cpu.esi, cpu.ecx);
                    if cpu.esi != cpu.ecx {
                        cpu.eax = read(cpu, mem, 0x2b_4227, cpu.edi)?;
                        push_at(cpu, mem, 0x2b_4229, cpu.esi)?;
                        cpu.ecx = cpu.edi;
                        let method = read(cpu, mem, 0x2b_422c, cpu.eax.wrapping_add(0x1c))?;
                        return call(cpu, mem, 0x2b_422c, method, 0x2b_422f);
                    }
                }
            }
            click(cpu, mem)
        }
        0x2b_422f => {
            write(cpu, mem, pc, cpu.edi.wrapping_add(0x70), cpu.esi)?;
            click(cpu, mem)
        }
        0x2b_423a => {
            set_al(cpu, 1);
            event_done(cpu, mem)
        }
        _ => event_done(cpu, mem),
    }
}

/// The focus sound, played even when the focus stayed.
fn click(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    push_at(cpu, mem, 0x2b_4232, 9)?;
    cpu.eax = pop_at(cpu, mem, 0x2b_4234)?;
    call(cpu, mem, 0x2b_4235, 0x23_6299, 0x2b_423a)
}

fn event_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.edi = pop_at(cpu, mem, 0x2b_426f)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_4270)?;
    ret(cpu, mem, 0x2b_4271, 4)
}
