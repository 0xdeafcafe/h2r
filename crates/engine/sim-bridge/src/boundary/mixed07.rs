use engine::lifecycle::PLACEMENT_GLOBALS;
use guest_callback::site::{read, ret, set_word};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_objects::placement_state::PlacementState;

pub(super) fn reset_placement_state(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.eax = read(cpu, mem, pc, PLACEMENT_GLOBALS)?;
    let state = PlacementState::for_new_map();
    let globals = cpu.eax;
    set_word(cpu, mem, pc + 5, globals, state.structure_word())?;
    ret(cpu, mem, pc + 10, 0)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const RESET: u32 = 0x000d_4e20;
    const GLOBAL_PAGE: u32 = 0x004e_0000;
    const SCRATCH: u32 = 0x0060_0000;
    const PAGE_LEN: usize = 0x1000;
    const STACK: u32 = SCRATCH + 0xd00;
    const REGIONS: [(u32, usize); 2] = [(GLOBAL_PAGE, PAGE_LEN), (SCRATCH, PAGE_LEN)];

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|site| site.entry == entry).unwrap()
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn placement_reset_matches_the_original_image() {
        compare(
            std::slice::from_ref(site(RESET)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &REGIONS,
                sp: STACK,
                cases: 8,
                world: |_, case, cpu, put| {
                    cpu.eax = 0xabcd_1200 | case;
                    put(STACK, HARNESS_EXIT);
                    // Odd cases store at an unaligned address.
                    let globals = SCRATCH + 0x100 + case * 0x21;
                    put(PLACEMENT_GLOBALS, globals);
                    // Already none, a small index, and seeded bytes.
                    match case % 3 {
                        0 => put(globals, u32::MAX),
                        1 => put(globals, 0x1234_0000 | case),
                        _ => {}
                    }
                },
                answer: |_, _, _| unreachable!("the placement reset has no callees"),
            },
        );
    }

    fn fault_cpu(stack: u32) -> CpuAbi {
        CpuAbi {
            eip: RESET,
            esp: stack,
            eax: 0x1122_3344,
            ecx: 0x5566_7788,
            edx: 0x99aa_bbcc,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        }
    }

    fn global_page(globals: u32) -> Vec<u8> {
        let mut bytes = vec![0xa5; PAGE_LEN];
        let at = (PLACEMENT_GLOBALS - GLOBAL_PAGE) as usize;
        bytes[at..at + 4].copy_from_slice(&globals.to_le_bytes());
        bytes
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn placement_reset_matches_every_access_fault() {
        let unmapped = GLOBAL_PAGE + PAGE_LEN as u32;
        let stack = GLOBAL_PAGE + 0x800;
        // The globals pointer.
        let bytes = [0xa5; PAGE_LEN];
        compare_leaf_faults(site(RESET), SCRATCH, &bytes, &[fault_cpu(STACK)]);
        // The structure word, with and without a readable return address.
        let cpus = [fault_cpu(stack), fault_cpu(unmapped)];
        compare_leaf_faults(site(RESET), GLOBAL_PAGE, &global_page(unmapped), &cpus);
        // The return address, after the word is stored.
        let bytes = global_page(GLOBAL_PAGE + 0x100);
        compare_leaf_faults(site(RESET), GLOBAL_PAGE, &bytes, &[fault_cpu(unmapped)]);
    }
}
