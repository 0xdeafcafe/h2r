//! Guest ABI for resetting the fixed-capacity hash table.

use guest_callback::site::{
    add_flags, dec, imul, logic_flags, pop_at, push_at, read, ret, set_byte, write,
};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_core::hash_table_reset as hash;

// REP stores commit one element at a time. On a fault EDI and ECX still
// describe the first store that did not complete.
fn store_words(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while cpu.ecx != 0 {
        write(cpu, mem, pc, cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

pub(super) fn reset_hash_table(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let base = cpu.edx;
    let payload_bytes = read(cpu, mem, pc, base.wrapping_add(0x28))?;
    add_flags(cpu, payload_bytes, hash::ENTRY_HEADER_BYTES);
    cpu.ecx = hash::entry_stride(payload_bytes);
    let capacity = read(cpu, mem, 0x13e216, base.wrapping_add(0x24))?;
    let entries = hash::Entries {
        payload_bytes,
        capacity: capacity as i32,
    };
    cpu.ecx = imul(cpu, cpu.ecx, capacity);
    push_at(cpu, mem, 0x13e21a, cpu.ebx)?;
    push_at(cpu, mem, 0x13e21b, cpu.esi)?;
    let buckets = read(cpu, mem, 0x13e21c, base.wrapping_add(0x20))?;
    let storage = hash::Storage::new(hash::Link(base.wrapping_add(0x3c)), buckets, entries);
    let end = hash::reset(
        &mut Pool {
            cpu,
            mem,
            first: storage.first,
        },
        storage,
    )?;
    cpu.eax = end.0;
    cpu.edi = pop_at(cpu, mem, 0x13e25e)?;
    cpu.esi = pop_at(cpu, mem, 0x13e25f)?;
    cpu.ebx = pop_at(cpu, mem, 0x13e260)?;
    ret(cpu, mem, 0x13e261, 0)
}

struct Pool<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    first: hash::Link,
}

impl hash::Table for Pool<'_> {
    type Error = GuestFault;

    fn clear_storage(&mut self, storage: hash::Storage) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        c.esi = storage.bucket_bytes;
        c.ebx = storage.total_bytes;
        c.ecx = storage.total_bytes >> 2;
        // SHR by two leaves OF undefined and the second low bit in CF.
        logic_flags(c, c.ecx);
        c.eflags |= (c.ebx >> 1) & 1;
        c.eflags_defined &= !0x800;
        push_at(c, self.mem, 0x13e229, c.edi)?;
        c.eax = 0;
        logic_flags(c, 0);
        c.edi = c.edx.wrapping_add(0x3c);
        store_words(c, self.mem, 0x13e22f)?;
        c.ecx = storage.total_bytes & 3;
        logic_flags(c, c.ecx);
        let step = if c.eflags & 0x400 == 0 { 1 } else { u32::MAX };
        while c.ecx != 0 {
            set_byte(c, self.mem, 0x13e236, c.edi, 0)?;
            c.edi = c.edi.wrapping_add(step);
            c.ecx -= 1;
        }
        Ok(())
    }

    fn entries(&mut self) -> Result<hash::Entries, GuestFault> {
        let c = &mut *self.cpu;
        c.ecx = read(c, self.mem, 0x13e238, c.edx.wrapping_add(0x28))?;
        c.eax = self.first.0;
        c.esi = read(c, self.mem, 0x13e23f, c.edx.wrapping_add(0x24))?;
        let entries = hash::Entries {
            payload_bytes: c.ecx,
            capacity: c.esi as i32,
        };
        c.ecx = entries.stride();
        logic_flags(c, c.esi);
        Ok(entries)
    }

    fn clear_head(&mut self) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        write(c, self.mem, 0x13e247, c.edx.wrapping_add(0x38), 0)
    }

    fn free_head(&mut self) -> Result<hash::Link, GuestFault> {
        let c = &mut *self.cpu;
        c.edi = read(c, self.mem, 0x13e250, c.edx.wrapping_add(0x38))?;
        Ok(hash::Link(c.edi))
    }

    fn set_next(&mut self, entry: hash::Link, next: hash::Link) -> Result<(), GuestFault> {
        self.cpu.eax = entry.0;
        write(
            self.cpu,
            self.mem,
            0x13e253,
            entry.0.wrapping_add(8),
            next.0,
        )
    }

    fn set_free_head(&mut self, head: hash::Link) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        write(c, self.mem, 0x13e256, c.edx.wrapping_add(0x38), head.0)?;
        add_flags(c, head.0, c.ecx);
        c.esi = dec(c, c.esi);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const RESET: u32 = 0x13e210;
    const BASE: u32 = 0x600000;
    const END: u32 = BASE + 0x1000;
    const POOL: u32 = BASE + 0x100;
    const SP: u32 = BASE + 0xd00;

    fn site(entry: u32) -> &'static Site {
        SITES
            .iter()
            .find(|s| s.entry == entry)
            .expect("registered leaf")
    }

    fn no_call(_: u32, _: u32, _: &mut CpuAbi) -> Option<(u32, u32)> {
        unreachable!("unexpected callee")
    }

    fn initial(eip: u32, edx: u32, esp: u32) -> CpuAbi {
        CpuAbi {
            eip,
            edx,
            esp,
            eax: 0x1234_5678,
            ebx: 0x8765_4321,
            ecx: 0x9876_5432,
            esi: 0xaabb_ccdd,
            edi: 0x1122_3344,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn hash_reset_matches_original() {
        const CASES: &[(u32, i32, u32)] = &[
            (0, 0, 0),
            (3, 0, 4),
            (0, 1, 0),
            (5, 3, 1),
            (2, 1, 2),
            (1, 1, 3),
            (17, 15, 4),
            (4, -1, 0),
            (1, 3, u32::MAX),
            (0x4000_0002, 3, 5),
        ];
        compare(
            std::slice::from_ref(site(RESET)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, 0x1000)],
                sp: SP,
                cases: CASES.len() as u32,
                world: |_, k, cpu, put| {
                    let (buckets, capacity, payload) = CASES[k as usize];
                    cpu.edx = POOL;
                    put(SP, HARNESS_EXIT);
                    put(POOL + 0x20, buckets);
                    put(POOL + 0x24, capacity as u32);
                    put(POOL + 0x28, payload);
                },
                answer: no_call,
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn hash_reset_faults_match_original() {
        let fault = |pool: u32, sp, buckets: u32, capacity: i32, payload: u32| {
            let mut bytes = [0x5a; 0x1000];
            for (offset, value) in [(0x20, buckets), (0x24, capacity as u32), (0x28, payload)] {
                let at = pool + offset;
                if (BASE..END).contains(&at) {
                    let i = (at - BASE) as usize;
                    bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
            compare_leaf_faults(site(RESET), BASE, &bytes, &[initial(RESET, pool, sp)]);
        };
        fault(END - 0x28, SP, 1, 1, 4); // Payload.
        fault(BASE - 0x28, SP, 1, 1, u32::MAX); // Capacity.
        fault(BASE - 0x24, SP, 1, 1, 4); // Bucket count.
        fault(POOL, BASE, 2, i32::MAX, 1); // Save EBX.
        fault(POOL, BASE + 4, 2, 3, 2); // Save ESI.
        fault(POOL, BASE + 8, 2, 3, 2); // Save EDI.
        fault(END - 0x40, SP, 2, 0, 0); // Second word.
        fault(END - 0x48, SP, 0, 1, 1); // Trailing byte.
        fault(END - 0x38, SP, 0, 0, 0); // Free head.
        fault(END - 0x40, SP, 0, 1, 0xffff_fff4); // Zero stride, unmapped link.
        fault(POOL, END, 0, 0, 0); // Empty return.
        fault(POOL, END, 2, 3, 1); // Nonempty return.
        // The layout rereads, head reads and restores all follow successful
        // accesses of the same width and address in this fixed mapping.
    }
}
