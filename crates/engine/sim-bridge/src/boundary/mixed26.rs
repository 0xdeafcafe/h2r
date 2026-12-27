use guest_callback::site::{pop_at, push_at, read, ret, set_al, stack, sub_flags, word, write};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_ai::dialogue_queue::{self, Link, Queue, Removal};
use sim_ai::guest::at::VOCALISATIONS as RECORDS;
use sim_ai::records::DialogueGlobals;
use sim_world::Handle;

const DATA: u32 = 0x44;
const STRIDE: u32 = 0x54;
const NEXT: u32 = 0x50;

pub(super) fn queue_remove_record(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let saved = cpu.ebp;
    push_at(cpu, mem, 0x0020_f8b0, saved)?;
    cpu.ebp = stack(cpu, mem, 0x0020_f8b1, 8)?;
    let wanted = Handle::from_raw(cpu.ebx);
    let result = dialogue_queue::remove_record(&mut QueueFrame { cpu, mem }, wanted)?;

    // The two nonempty paths save EDI and ESI and have distinct epilogues.
    let return_at = match result {
        Removal::Empty => {
            cpu.ebp = pop_at(cpu, mem, 0x0020_f904)?;
            0x0020_f905
        }
        Removal::Missing => {
            cpu.esi = pop_at(cpu, mem, 0x0020_f8ee)?;
            cpu.edi = pop_at(cpu, mem, 0x0020_f8ef)?;
            cpu.ebp = pop_at(cpu, mem, 0x0020_f8f0)?;
            0x0020_f8f1
        }
        Removal::Removed => {
            cpu.esi = pop_at(cpu, mem, 0x0020_f900)?;
            set_al(cpu, 1);
            cpu.edi = pop_at(cpu, mem, 0x0020_f903)?;
            cpu.ebp = pop_at(cpu, mem, 0x0020_f904)?;
            0x0020_f905
        }
    };
    ret(cpu, mem, return_at, 4)
}

struct QueueFrame<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl Queue for QueueFrame<'_> {
    type Record = Handle;
    type Error = GuestFault;
    const END: Handle = Handle::NONE;

    fn head(&mut self) -> Result<Handle, GuestFault> {
        let head = self.cpu.ebp.wrapping_add(DialogueGlobals::HEAD as u32);
        let raw = read(self.cpu, self.mem, 0x0020_f8b5, head)?;
        self.cpu.ecx = raw;
        self.cpu.edx = head;
        set_al(self.cpu, 0);
        sub_flags(self.cpu, raw, Handle::NONE.raw(), 32);
        Ok(Handle::from_raw(raw))
    }

    fn read_link(&mut self, link: Link<Handle>) -> Result<Handle, GuestFault> {
        if matches!(link, Link::Head) {
            let header = read(self.cpu, self.mem, 0x0020_f8c8, RECORDS)?;
            self.cpu.ecx = header;
            let saved = self.cpu.edi;
            push_at(self.cpu, self.mem, 0x0020_f8ce, saved)?;
            self.cpu.edi = read(self.cpu, self.mem, 0x0020_f8cf, header.wrapping_add(DATA))?;
            let saved = self.cpu.esi;
            push_at(self.cpu, self.mem, 0x0020_f8d2, saved)?;
        }
        let at = self.cpu.edx;
        let raw = read(self.cpu, self.mem, 0x0020_f8d3, at)?;
        let record = Handle::from_raw(raw);
        self.cpu.esi = raw;
        self.cpu.ecx = self.cpu.edi.wrapping_add(u32::from(record.index()) * STRIDE);
        let wanted = self.cpu.ebx;
        sub_flags(self.cpu, raw, wanted, 32);
        Ok(record)
    }

    fn probe_successor(&mut self, _: Handle) -> Result<Handle, GuestFault> {
        let at = self.cpu.ecx.wrapping_add(NEXT);
        self.cpu.edx = at;
        let raw = read(self.cpu, self.mem, 0x0020_f8e9, at)?;
        sub_flags(self.cpu, raw, Handle::NONE.raw(), 32);
        Ok(Handle::from_raw(raw))
    }

    fn successor(&mut self, _: Handle) -> Result<Handle, GuestFault> {
        let at = self.cpu.ecx.wrapping_add(NEXT);
        let raw = read(self.cpu, self.mem, 0x0020_f8f4, at)?;
        self.cpu.eax = raw;
        Ok(Handle::from_raw(raw))
    }

    fn write_link(&mut self, _: Link<Handle>, value: Handle) -> Result<(), GuestFault> {
        let at = self.cpu.edx;
        write(self.cpu, self.mem, 0x0020_f8f7, at, value.raw())
    }

    fn count(&mut self) -> Result<u16, GuestFault> {
        let at = self.cpu.ebp.wrapping_add(DialogueGlobals::COUNT as u32);
        word(self.cpu, self.mem, 0x0020_f8f9, at)
    }

    fn set_count(&mut self, count: u16) -> Result<(), GuestFault> {
        let at = self.cpu.ebp.wrapping_add(DialogueGlobals::COUNT as u32);
        self.mem.set_u16(at, count)?;
        let carry = self.cpu.eflags & 1;
        let carry_defined = self.cpu.eflags_defined & 1;
        sub_flags(self.cpu, u32::from(count.wrapping_add(1)), 1, 16);
        self.cpu.eflags = (self.cpu.eflags & !1) | carry;
        self.cpu.eflags_defined = (self.cpu.eflags_defined & !1) | carry_defined;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const ENTRY: u32 = 0x0020_f8b0;
    const BASE: u32 = 0x004f_9000;
    const SIZE: usize = 0x1000;
    const LIMIT: u32 = BASE + SIZE as u32;
    const STACK: u32 = BASE + 0x100;
    const HEADER: u32 = BASE + 0x200;
    const DATA_START: u32 = BASE + 0x400;
    const QUEUE: u32 = BASE + 0x800;
    const HEAD: u32 = DialogueGlobals::HEAD as u32;
    const COUNT: u32 = DialogueGlobals::COUNT as u32;
    const FIRST: u32 = 0x8123_0000;
    const MIDDLE: u32 = 0x8234_0001;
    const LAST: u32 = 0x8345_0002;
    const NONE: u32 = u32::MAX;

    fn registered() -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == ENTRY)
            .unwrap()
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn queue_removal_matches_the_original_image() {
        compare(
            std::slice::from_ref(registered()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, SIZE), (0x0060_0000, 0x1000)],
                sp: 0x0060_0800,
                cases: 8,
                world: |_, case, cpu, put| {
                    let head = if case == 0 { NONE } else { FIRST };
                    cpu.eax = 0x9567_4abc;
                    cpu.ebx = [FIRST, FIRST, MIDDLE, LAST, 0x9223_0000, NONE, FIRST, MIDDLE]
                        [case as usize];
                    put(cpu.esp, HARNESS_EXIT);
                    put(cpu.esp + 4, QUEUE);
                    put(RECORDS, HEADER);
                    put(HEADER + DATA, DATA_START);
                    put(QUEUE + HEAD, head);
                    let count = [0, 3, 3, 3, 3, 3, 0x8000, 0][case as usize];
                    put(QUEUE + COUNT, 0xb758_0000 | count);
                    put(DATA_START + NEXT, MIDDLE);
                    put(DATA_START + STRIDE + NEXT, LAST);
                    put(DATA_START + 2 * STRIDE + NEXT, NONE);
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn queue_removal_matches_each_faulting_read() {
        let cpu = CpuAbi {
            eip: ENTRY,
            esp: STACK,
            ebp: 0x1234_5678,
            eax: 0x9567_4abc,
            ebx: FIRST,
            ecx: 0x1234_fedc,
            edx: 0x2345_edcb,
            esi: 0x3456_dcba,
            edi: 0x4567_cba9,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        let mut bytes = vec![0x5a; SIZE];
        let put = |bytes: &mut [u8], at: u32, value: u32| {
            let index = (at - BASE) as usize;
            bytes[index..index + 4].copy_from_slice(&value.to_le_bytes());
        };
        put(&mut bytes, STACK, HARNESS_EXIT);
        put(&mut bytes, STACK + 4, QUEUE);
        put(&mut bytes, RECORDS, HEADER);
        put(&mut bytes, HEADER + DATA, DATA_START);
        put(&mut bytes, QUEUE + HEAD, FIRST);
        put(&mut bytes, QUEUE + COUNT, 1);
        put(&mut bytes, DATA_START + NEXT, NONE);

        // Entry argument and queue head.
        compare_leaf_faults(
            registered(),
            BASE,
            &bytes,
            &[CpuAbi { esp: LIMIT - 4, ..cpu.clone() }],
        );
        let mut fault = bytes.clone();
        put(&mut fault, STACK + 4, LIMIT - HEAD);
        compare_leaf_faults(registered(), BASE, &fault, std::slice::from_ref(&cpu));

        // The global pool pointer itself and the header's data pointer.
        let mut fault = bytes.clone();
        let global_end = (RECORDS - BASE) as usize;
        put(&mut fault, STACK + 4, BASE + 0x180 - HEAD);
        put(&mut fault, BASE + 0x180, FIRST);
        compare_leaf_faults(
            registered(),
            BASE,
            &fault[..global_end],
            std::slice::from_ref(&cpu),
        );
        let mut fault = bytes.clone();
        put(&mut fault, RECORDS, LIMIT - DATA);
        compare_leaf_faults(registered(), BASE, &fault, std::slice::from_ref(&cpu));

        // A successor read can fault while scanning or while unlinking.
        let mut fault = bytes.clone();
        put(&mut fault, HEADER + DATA, LIMIT - NEXT);
        compare_leaf_faults(
            registered(),
            BASE,
            &fault,
            &[cpu.clone(), CpuAbi { ebx: MIDDLE, ..cpu.clone() }],
        );

        // The count read happens after writing the replacement link.
        let mut fault = bytes;
        put(&mut fault, STACK + 4, LIMIT - COUNT);
        put(&mut fault, LIMIT - 4, FIRST);
        compare_leaf_faults(registered(), BASE, &fault, &[cpu]);
    }
}
