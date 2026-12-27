//! Pause dialog answers at the remaining lifted callers and callback slots.

use guest_callback::site::{ret, set_al, set_byte};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::campaign_exit;

type Outcome = Result<TransferAbi, GuestFault>;

/// The save-and-exit request byte.
const SAVE_AND_EXIT: u32 = 0x0054_7f71;

pub(super) fn confirm_save_and_exit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let mut requested = false;
    let handled = campaign_exit::confirm_save_and_exit(&mut requested);
    set_byte(c, m, pc, SAVE_AND_EXIT, u8::from(requested))?;
    set_al(c, u8::from(handled));
    ret(c, m, pc + 9, 4)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const CONFIRM: u32 = 0x0023_23ab;
    const FLAGS: u32 = 0x0054_7000;
    const SP: u32 = 0x0060_0800;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_dialog_answer() {
        compare(
            std::slice::from_ref(site(CONFIRM)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(FLAGS, 0x1000), (SP - 0x800, 0x1000)],
                sp: SP,
                cases: 8,
                world: |_, k, c, put| {
                    put(SP, HARNESS_EXIT);
                    c.eax = 0x89ab_cd00 | k;
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn flag_and_return_faults() {
        let cpu = CpuAbi {
            eip: CONFIRM,
            esp: SP,
            eax: 0x9876_5400,
            ecx: 0x7654_3210,
            edx: 0x1234_5678,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        // The request byte is unmapped.
        compare_leaf_faults(site(CONFIRM), SP, &[0x55; 16], std::slice::from_ref(&cpu));
        // The store succeeds and the return address is unmapped.
        compare_leaf_faults(site(CONFIRM), FLAGS, &[0x55; 0x1000], &[cpu]);
    }
}
