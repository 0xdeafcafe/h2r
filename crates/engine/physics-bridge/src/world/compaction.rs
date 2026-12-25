//! Closing up the slots that removals left empty in an entity's constraint
//! (`+0x88`), action (`+0x94`) and listener (`+0x7c`) arrays, then shrinking
//! their size. Both indices move one way only over a guest `i32` count.

use super::*;

/// The instructions of one compaction and the registers it keeps the array and
/// the write index in.
struct Compaction {
    array: Register,
    keep: Register,
    load: u32,
    scan: u32,
    reload: u32,
    item: u32,
    store: u32,
    capacity: u32,
    reserve: u32,
}

const EDI: Register = |cpu| &mut cpu.edi;
const ESI: Register = |cpu| &mut cpu.esi;

const CONSTRAINTS: Compaction = Compaction {
    array: EDI,
    keep: ESI,
    load: 0x30_d335,
    scan: 0x30_d337,
    reload: 0x30_d350,
    item: 0x30_d352,
    store: 0x30_d359,
    capacity: 0x30_d362,
    reserve: 0x30_d376,
};
const ACTIONS: Compaction = Compaction {
    array: EDI,
    keep: ESI,
    load: 0x30_d3a5,
    scan: 0x30_d3a7,
    reload: 0x30_d3c0,
    item: 0x30_d3c2,
    store: 0x30_d3c9,
    capacity: 0x30_d3d2,
    reserve: 0x30_d3e6,
};
const LISTENERS: Compaction = Compaction {
    array: ESI,
    keep: EDI,
    load: 0x30_d415,
    scan: 0x30_d417,
    reload: 0x30_d430,
    item: 0x30_d432,
    store: 0x30_d439,
    capacity: 0x30_d442,
    reserve: 0x30_d456,
};

impl Compaction {
    /// With the count in EBX: moves the used slots down, then asks for room.
    fn run(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
        if cpu.ebx as i32 > 0 {
            let array = *(self.array)(cpu);
            cpu.ecx = read(cpu, mem, self.load, array)?;
            loop {
                let used = read(cpu, mem, self.scan, cpu.ecx)?;
                sub_flags(cpu, used, 0, 32);
                if used == 0 {
                    break;
                }
                cpu.eax = inc(cpu, cpu.eax);
                cpu.ecx = add(cpu, cpu.ecx, 4);
                if !compare_less(cpu, cpu.eax, cpu.ebx) {
                    break;
                }
            }
        }
        *(self.keep)(cpu) = cpu.eax;
        cpu.eax = inc(cpu, cpu.eax);
        if compare_less(cpu, cpu.eax, cpu.ebx) {
            loop {
                let array = *(self.array)(cpu);
                cpu.ecx = read(cpu, mem, self.reload, array)?;
                let from = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
                cpu.edx = read(cpu, mem, self.item, from)?;
                if test(cpu, cpu.edx) {
                    let keep = *(self.keep)(cpu);
                    let to = cpu.ecx.wrapping_add(keep.wrapping_mul(4));
                    write(cpu, mem, self.store, to, cpu.edx)?;
                    *(self.keep)(cpu) = inc(cpu, keep);
                }
                cpu.eax = inc(cpu, cpu.eax);
                if !compare_less(cpu, cpu.eax, cpu.ebx) {
                    break;
                }
            }
        }
        let array = *(self.array)(cpu);
        cpu.eax = read(cpu, mem, self.capacity, array.wrapping_add(8))?;
        let want = *(self.keep)(cpu);
        reserve_for(cpu, mem, want, 4, array, self.reserve)
    }
}

pub(super) fn constraints(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30_d320 {
        push_at(cpu, mem, pc, cpu.ebx)?;
        cpu.ebx = read(cpu, mem, 0x30_d321, cpu.ecx.wrapping_add(0x8c))?;
        push_at(cpu, mem, 0x30_d327, cpu.esi)?;
        push_at(cpu, mem, 0x30_d328, cpu.edi)?;
        cpu.edi = cpu.ecx.wrapping_add(0x88);
        cpu.eax = zero(cpu);
        test(cpu, cpu.ebx);
        if let Some(out) = CONSTRAINTS.run(cpu, mem)? {
            return Ok(out);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    finish(
        cpu,
        mem,
        [0x30_d382, 0x30_d385, 0x30_d386, 0x30_d387, 0x30_d388],
    )
}

pub(super) fn actions(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30_d390 {
        push_at(cpu, mem, pc, cpu.ebx)?;
        cpu.ebx = read(cpu, mem, 0x30_d391, cpu.ecx.wrapping_add(0x98))?;
        push_at(cpu, mem, 0x30_d397, cpu.esi)?;
        push_at(cpu, mem, 0x30_d398, cpu.edi)?;
        cpu.edi = cpu.ecx.wrapping_add(0x94);
        cpu.eax = zero(cpu);
        test(cpu, cpu.ebx);
        if let Some(out) = ACTIONS.run(cpu, mem)? {
            return Ok(out);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 0xc);
    }
    finish(
        cpu,
        mem,
        [0x30_d3f2, 0x30_d3f5, 0x30_d3f6, 0x30_d3f7, 0x30_d3f8],
    )
}

/// Stores the new size and returns.
fn finish(cpu: &mut CpuAbi, mem: &mut Guest, pcs: [u32; 5]) -> Step {
    write(cpu, mem, pcs[0], cpu.edi.wrapping_add(4), cpu.esi)?;
    cpu.edi = pop_at(cpu, mem, pcs[1])?;
    cpu.esi = pop_at(cpu, mem, pcs[2])?;
    cpu.ebx = pop_at(cpu, mem, pcs[3])?;
    ret(cpu, mem, pcs[4], 0)
}

/// Closes up the listeners, then the constraints, then tail calls the actions.
pub(super) fn listeners(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x30_d400 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, 0x30_d401, cpu.ebp)?;
            push_at(cpu, mem, 0x30_d402, cpu.esi)?;
            cpu.ebp = cpu.ecx;
            cpu.ebx = read(cpu, mem, 0x30_d405, cpu.ebp.wrapping_add(0x80))?;
            cpu.esi = cpu.ebp.wrapping_add(0x7c);
            cpu.eax = zero(cpu);
            test(cpu, cpu.ebx);
            push_at(cpu, mem, 0x30_d412, cpu.edi)?;
            if let Some(out) = LISTENERS.run(cpu, mem)? {
                return Ok(out);
            }
            clean_constraints(cpu, mem)
        }
        0x30_d45f => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            clean_constraints(cpu, mem)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x30_d46c)?;
            cpu.esi = pop_at(cpu, mem, 0x30_d46d)?;
            cpu.ecx = cpu.ebp;
            cpu.ebp = pop_at(cpu, mem, 0x30_d470)?;
            cpu.ebx = pop_at(cpu, mem, 0x30_d471)?;
            cpu.eip = CLEAN_ACTIONS;
            Ok(TransferAbi::jump(CLEAN_ACTIONS))
        }
    }
}

fn clean_constraints(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.ebp;
    write(cpu, mem, 0x30_d464, cpu.esi.wrapping_add(4), cpu.edi)?;
    call(cpu, mem, 0x30_d467, CLEAN_CONSTRAINTS, 0x30_d46c)
}
