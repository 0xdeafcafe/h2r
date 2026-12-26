//! Guest ABI for two list accessors and an engine flag.

use guest_callback::site::{add_flags, dec, logic_flags, read, ret, set_al, stack, write};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_game::engine_flags;
use sim_players::{list_item_storage, message_summaries};

struct Words<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a Guest,
    pcs: std::array::IntoIter<u32, 4>,
}

impl Words<'_> {
    fn next(&mut self, at: u32) -> Result<u32, GuestFault> {
        let pc = self.pcs.next().expect("four reads");
        read(self.cpu, self.mem, pc, at)
    }
}

impl message_summaries::ListWords for Words<'_> {
    type Error = GuestFault;

    fn link(&mut self, at: u32) -> Result<u32, GuestFault> {
        let value = self.next(at)?;
        self.cpu.eax = value;
        Ok(value)
    }

    fn count(&mut self, at: u32) -> Result<u32, GuestFault> {
        let value = self.next(at)?;
        self.cpu.ecx = value;
        Ok(value)
    }
}

pub(super) fn get_message_summaries(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let list = cpu.ecx;
    let mut words = Words {
        cpu,
        mem,
        pcs: [0x2b419f, 0x2b41a2, 0x2b41a5, 0x2b41a8].into_iter(),
    };
    let summaries = message_summaries::message_summaries(&mut words, list)?;
    cpu.edx = stack(cpu, mem, 0x2b41ae, 4)?;
    let count_at = cpu.edx;
    write(cpu, mem, 0x2b41b2, count_at, summaries.count)?;
    let block = summaries.first.wrapping_sub(message_summaries::SUMMARIES);
    add_flags(cpu, block, message_summaries::SUMMARIES);
    cpu.eax = summaries.first;
    ret(cpu, mem, 0x2b41b9, 4)
}

pub(super) fn get_list_item_array(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    cpu.eax = list_item_storage::list_item_storage(cpu.ecx);
    ret(cpu, mem, 0x2ba665, 0)
}

pub(super) fn test_flag(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> guest_callback::Result {
    let flag = stack(cpu, mem, pc, 4)?;
    let has_flag = engine_flags::juggernaut_and_slayer_have_flag(flag);
    // XOR AL,AL clears CF, which DEC then keeps.
    logic_flags(cpu, 0);
    set_al(cpu, u8::from(has_flag));
    cpu.ecx = dec(cpu, flag);
    ret(cpu, mem, 0x2bc1ab, 4)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const BASE: u32 = 0x60_0000;
    const LENGTH: usize = 0x8000;
    const END: u32 = BASE + LENGTH as u32;
    const STACK: u32 = BASE + 0x7000;
    const OBJECT: u32 = BASE + 0x100;
    const OUT: u32 = BASE + 0x200;
    const BLOCK: u32 = BASE + 0x400;
    const REGIONS: &[(u32, usize)] = &[(BASE, LENGTH)];

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn no_callee(_: u32, _: u32, _: &mut CpuAbi) -> Option<(u32, u32)> {
        unreachable!("leaf called another routine")
    }

    fn check(entry: u32, regions: &'static [(u32, usize)], cases: u32, world: World) {
        compare(
            std::slice::from_ref(site(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions,
                sp: STACK,
                cases,
                world,
                answer: no_callee,
            },
        );
    }

    type World = fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32));

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn message_summaries_match_original() {
        check(0x2b419f, REGIONS, 6, |_, case, cpu, put| {
            // The last case writes the count over a link already followed.
            let out = if case == 5 { OBJECT + 0x10 } else { OUT };
            let block = BLOCK + case * 0x100;
            cpu.ecx = OBJECT;
            put(STACK, HARNESS_EXIT);
            put(STACK + 4, out);
            put(OBJECT + 0x10, OBJECT + 0x20);
            put(OBJECT + 0x30, OBJECT + 0x40);
            put(OBJECT + 0x50, block);
            put(
                block + 0x55a8,
                [0, 1, 100, 0x8000_0000, u32::MAX, 7][case as usize],
            );
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn list_item_array_matches_original() {
        check(0x2ba65f, REGIONS, 5, |_, case, cpu, put| {
            cpu.ecx = [0, OBJECT, 0x7fff_ff74, u32::MAX - 0x8b, u32::MAX][case as usize];
            put(STACK, HARNESS_EXIT);
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn engine_flag_matches_original() {
        check(0x2bc1a0, REGIONS, 8, |_, case, _, put| {
            let flags = [0, 1, 2, 0x11, 0x101, 0x8000_0000, 0x8000_0001, u32::MAX];
            put(STACK, HARNESS_EXIT);
            put(STACK + 4, flags[case as usize]);
        });
    }

    fn cpu(entry: u32, esp: u32, ecx: u32) -> CpuAbi {
        let mut cpu = CpuAbi {
            eip: entry,
            esp,
            eax: 0x1122_3344,
            ecx,
            edx: 0x3344_5566,
            esi: 0x4455_6677,
            edi: 0x5566_7788,
            eflags: 0x8d7,
            mxcsr: 0x1f80,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        cpu.x87.tag = 0xffff;
        cpu
    }

    fn fault(entry: u32, base: u32, length: usize, words: &[(u32, u32)], esp: u32, ecx: u32) {
        let mut bytes = vec![0; length];
        for &(at, value) in words {
            let start = (at - base) as usize;
            bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
        compare_leaf_faults(site(entry), base, &bytes, &[cpu(entry, esp, ecx)]);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn message_summaries_faults_match_original() {
        let run = |words: &[(u32, u32)], esp, ecx| {
            fault(0x2b419f, BASE, LENGTH, words, esp, ecx);
        };
        let chain = [
            (OBJECT + 0x10, OBJECT + 0x20),
            (OBJECT + 0x30, OBJECT + 0x40),
            (OBJECT + 0x50, BLOCK),
        ];
        run(&[], STACK, END - 0x10); // First link.
        run(&[(OBJECT + 0x10, END - 0x10)], STACK, OBJECT); // Second link.
        run(&[chain[0], (OBJECT + 0x30, END - 0x10)], STACK, OBJECT); // Third link.
        run(
            &[chain[0], chain[1], (OBJECT + 0x50, END - 0x55a8)],
            STACK,
            OBJECT,
        ); // Count.
        run(&chain, END - 4, OBJECT); // Out pointer argument.
        run(
            &[chain[0], chain[1], chain[2], (STACK + 4, END)],
            STACK,
            OBJECT,
        ); // Count store.
        run(
            &[chain[0], chain[1], chain[2], (BASE, OUT)],
            BASE - 4,
            OBJECT,
        ); // Return.
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn list_item_array_fault_matches_original() {
        fault(0x2ba65f, BASE, LENGTH, &[], END, OBJECT); // Return.
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn engine_flag_faults_match_original() {
        fault(0x2bc1a0, BASE, LENGTH, &[], END - 4, OBJECT); // Flag argument.
        fault(0x2bc1a0, BASE, LENGTH, &[(BASE, 1)], BASE - 4, OBJECT); // Return.
    }
}
