//! The scratch buffers a merge and a broad phase removal work in,
//! `{data, size, capacity, stack block, stack capacity}` with 16-byte pair
//! records or 8-byte pairs, and the destructor of the collector a broad phase
//! removal fills. Each takes its memory from the allocator's stack when it
//! fits.

use super::*;

/// The two retail copies of the buffer's constructor or destructor. They hold
/// the same instructions: `tail` rebases those after the size computation,
/// whose encodings differ in length.
struct Buffer {
    entry: u32,
    tail: u32,
    handler: u32,
    /// `log2` of the element size.
    shift: u32,
}

const NEW_PAIRS: Buffer = Buffer {
    entry: 0x30_d9a0,
    tail: 0x30_d9a0,
    handler: REFERENCES[0],
    shift: 4,
};
const NEW_ARRAY: Buffer = Buffer {
    entry: 0x30_d870,
    tail: 0x30_d86f,
    handler: REFERENCES[3],
    shift: 3,
};
const FREE_PAIRS: Buffer = Buffer {
    entry: 0x30_da30,
    tail: 0x30_da30,
    handler: REFERENCES[0],
    shift: 4,
};
const FREE_ARRAY: Buffer = Buffer {
    entry: 0x30_d900,
    tail: 0x30_d901,
    handler: REFERENCES[3],
    shift: 3,
};

/// Unlinks the unwind frame with the previous one in ECX, then drops its
/// sixteen bytes.
fn leave_frame(cpu: &mut CpuAbi, mem: &mut Guest, unlink: u32) -> Done {
    write(cpu, mem, unlink, cpu.fs_base, cpu.ecx)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    Ok(())
}

pub(super) fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    NEW_PAIRS.construct(pc, cpu, mem)
}

pub(super) fn construct_array(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    NEW_ARRAY.construct(pc, cpu, mem)
}

pub(super) fn destroy(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    FREE_PAIRS.destroy(pc, cpu, mem)
}

pub(super) fn destroy_array(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    FREE_ARRAY.destroy(pc, cpu, mem)
}

impl Buffer {
    /// EAX = `count` elements' bytes rounded up to sixteen. The pair buffer
    /// shifts, which sets flags, and the array scales with `lea`.
    fn block_bytes(&self, cpu: &mut CpuAbi, count: u32) {
        cpu.eax = if self.shift == 4 {
            let bytes = shl(cpu, count, 4);
            add(cpu, bytes, 0xf)
        } else {
            count.wrapping_mul(8).wrapping_add(0xf)
        };
        cpu.eax = and(cpu, cpu.eax, 0xffff_fff0);
    }

    /// Room for the argument's count of elements, the size left at zero.
    fn construct(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        let (e, t) = (self.entry, self.tail);
        if pc == e {
            enter_frame(cpu, mem, pc, self.handler)?;
            push_at(cpu, mem, e + 0x15, cpu.ecx)?;
            push_at(cpu, mem, e + 0x16, cpu.ebx)?;
            push_at(cpu, mem, e + 0x17, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = zero(cpu);
            write(cpu, mem, e + 0x1c, cpu.esp.wrapping_add(8), cpu.esi)?;
            write(cpu, mem, e + 0x20, cpu.esi, cpu.eax)?;
            write(cpu, mem, e + 0x22, cpu.esi.wrapping_add(4), cpu.eax)?;
            write(cpu, mem, e + 0x25, cpu.esi.wrapping_add(8), 0x8000_0000)?;
            cpu.ebx = stack(cpu, mem, e + 0x2c, 0x1c)?;
            cpu.ecx = read(cpu, mem, e + 0x30, MEMORY)?;
            cpu.edx = read(cpu, mem, e + 0x36, cpu.ecx.wrapping_add(0xc))?;
            write(cpu, mem, e + 0x39, cpu.esp.wrapping_add(0x14), cpu.eax)?;
            self.block_bytes(cpu, cpu.ebx);
            sub_flags(cpu, cpu.eax, cpu.edx, 32);
            if cpu.eax as i32 > cpu.edx as i32 {
                cpu.edx = read(cpu, mem, t + 0x4c, cpu.ecx)?;
                push_at(cpu, mem, t + 0x4e, cpu.eax)?;
                return virtual_call(cpu, mem, t + 0x4f, cpu.edx, 0x24, t + 0x52);
            }
            push_at(cpu, mem, t + 0x54, cpu.ebp)?;
            push_at(cpu, mem, t + 0x55, cpu.edi)?;
            cpu.edi = read(cpu, mem, t + 0x56, cpu.ecx.wrapping_add(8))?;
            cpu.ebp = cpu.edi.wrapping_add(cpu.eax);
            cpu.edx = sub(cpu, cpu.edx, cpu.eax);
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, t + 0x60)?;
            write(cpu, mem, t + 0x61, cpu.ecx.wrapping_add(8), cpu.ebp)?;
            write(cpu, mem, t + 0x64, cpu.ecx.wrapping_add(0xc), cpu.edx)?;
            cpu.ebp = pop_at(cpu, mem, t + 0x67)?;
        }
        cpu.ecx = cpu.ebx;
        write(cpu, mem, t + 0x6a, cpu.esi, cpu.eax)?;
        cpu.ecx |= 0x8000_0000;
        logic_flags(cpu, cpu.ecx);
        write(cpu, mem, t + 0x72, cpu.esi.wrapping_add(0xc), cpu.eax)?;
        write(cpu, mem, t + 0x75, cpu.esi.wrapping_add(8), cpu.ecx)?;
        cpu.ecx = stack(cpu, mem, t + 0x78, 0xc)?;
        write(cpu, mem, t + 0x7c, cpu.esi.wrapping_add(0x10), cpu.ebx)?;
        cpu.eax = cpu.esi;
        cpu.esi = pop_at(cpu, mem, t + 0x81)?;
        cpu.ebx = pop_at(cpu, mem, t + 0x82)?;
        leave_frame(cpu, mem, t + 0x83)?;
        ret(cpu, mem, t + 0x8d, 4)
    }

    /// Gives the stack block back, then the heap storage it spilled into.
    fn destroy(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        let (e, t) = (self.entry, self.tail);
        if pc == t + 0x4f {
            return self.release_heap(cpu, mem);
        }
        if pc != e {
            return self.leave(cpu, mem);
        }
        enter_frame(cpu, mem, pc, self.handler)?;
        push_at(cpu, mem, e + 0x15, cpu.ecx)?;
        push_at(cpu, mem, e + 0x16, cpu.esi)?;
        cpu.esi = cpu.ecx;
        push_at(cpu, mem, e + 0x19, cpu.edi)?;
        write(cpu, mem, e + 0x1a, cpu.esp.wrapping_add(8), cpu.esi)?;
        cpu.eax = read(cpu, mem, e + 0x1e, cpu.esi.wrapping_add(0x10))?;
        cpu.edx = read(cpu, mem, e + 0x21, cpu.esi.wrapping_add(0xc))?;
        cpu.ecx = read(cpu, mem, e + 0x24, MEMORY)?;
        self.block_bytes(cpu, cpu.eax);
        write(cpu, mem, t + 0x33, cpu.esp.wrapping_add(0x14), 0)?;
        if cpu.eax != 0 {
            cpu.edi = read(cpu, mem, t + 0x3d, cpu.ecx.wrapping_add(0x14))?;
            sub_flags(cpu, cpu.edx, cpu.edi, 32);
            if cpu.edx == cpu.edi || !test(cpu, cpu.edi) {
                cpu.edi = read(cpu, mem, t + 0x48, cpu.ecx)?;
                push_at(cpu, mem, t + 0x4a, cpu.eax)?;
                push_at(cpu, mem, t + 0x4b, cpu.edx)?;
                return virtual_call(cpu, mem, t + 0x4c, cpu.edi, 0x28, t + 0x4f);
            }
        }
        cpu.edi = read(cpu, mem, t + 0x51, cpu.ecx.wrapping_add(8))?;
        cpu.edx = read(cpu, mem, t + 0x54, cpu.ecx.wrapping_add(0xc))?;
        cpu.edi = sub(cpu, cpu.edi, cpu.eax);
        cpu.edx = add(cpu, cpu.edx, cpu.eax);
        write(cpu, mem, t + 0x5b, cpu.ecx.wrapping_add(8), cpu.edi)?;
        write(cpu, mem, t + 0x5e, cpu.ecx.wrapping_add(0xc), cpu.edx)?;
        self.release_heap(cpu, mem)
    }

    fn release_heap(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        let t = self.tail;
        cpu.eax = read(cpu, mem, t + 0x61, cpu.esi.wrapping_add(8))?;
        test(cpu, cpu.eax);
        write(cpu, mem, t + 0x66, cpu.esp.wrapping_add(0x14), u32::MAX)?;
        if (cpu.eax as i32) < 0 {
            return self.leave(cpu, mem);
        }
        cpu.ecx = read(cpu, mem, t + 0x70, MEMORY)?;
        cpu.edx = read(cpu, mem, t + 0x76, cpu.ecx)?;
        cpu.eax = and(cpu, cpu.eax, CAPACITY_MASK);
        push_at(cpu, mem, t + 0x7d, 0x12)?;
        cpu.eax = shl(cpu, cpu.eax, self.shift);
        push_at(cpu, mem, t + 0x82, cpu.eax)?;
        cpu.eax = read(cpu, mem, t + 0x83, cpu.esi)?;
        push_at(cpu, mem, t + 0x85, cpu.eax)?;
        virtual_call(cpu, mem, t + 0x86, cpu.edx, 0x14, t + 0x89)
    }

    fn leave(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        let t = self.tail;
        cpu.ecx = stack(cpu, mem, t + 0x89, 0xc)?;
        cpu.edi = pop_at(cpu, mem, t + 0x8d)?;
        cpu.esi = pop_at(cpu, mem, t + 0x8e)?;
        leave_frame(cpu, mem, t + 0x8f)?;
        ret(cpu, mem, t + 0x99, 0)
    }
}

/// Frees the collected entries (`{+8 data, +0x10 capacity}`, four bytes each)
/// and leaves the base class vtable.
pub(super) fn destroy_collector(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30_dc80 {
        enter_frame(cpu, mem, pc, REFERENCES[1])?;
        push_at(cpu, mem, 0x30_dc95, cpu.ecx)?;
        push_at(cpu, mem, 0x30_dc96, cpu.esi)?;
        cpu.esi = cpu.ecx;
        write(cpu, mem, 0x30_dc99, cpu.esp.wrapping_add(4), cpu.esi)?;
        cpu.eax = read(cpu, mem, 0x30_dc9d, cpu.esi.wrapping_add(0x10))?;
        test(cpu, cpu.eax);
        write(cpu, mem, 0x30_dca2, cpu.esp.wrapping_add(0x10), 0)?;
        if cpu.eax as i32 >= 0 {
            cpu.ecx = read(cpu, mem, 0x30_dcac, MEMORY)?;
            cpu.edx = read(cpu, mem, 0x30_dcb2, cpu.ecx)?;
            cpu.eax = and(cpu, cpu.eax, CAPACITY_MASK);
            push_at(cpu, mem, 0x30_dcb9, 0x12)?;
            cpu.eax = shl(cpu, cpu.eax, 2);
            push_at(cpu, mem, 0x30_dcbe, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x30_dcbf, cpu.esi.wrapping_add(8))?;
            push_at(cpu, mem, 0x30_dcc2, cpu.eax)?;
            return virtual_call(cpu, mem, 0x30_dcc3, cpu.edx, 0x14, 0x30_dcc6);
        }
    }
    cpu.ecx = stack(cpu, mem, 0x30_dcc6, 8)?;
    write(cpu, mem, 0x30_dcca, cpu.esi, 0x41_387c)?;
    cpu.esi = pop_at(cpu, mem, 0x30_dcd0)?;
    leave_frame(cpu, mem, 0x30_dcd1)?;
    ret(cpu, mem, 0x30_dcdb, 0)
}
