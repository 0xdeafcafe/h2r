//! Register and storage conventions for the screen interpolator reset.

use guest_callback::site::{self, logic_flags, read, ret, write};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_effects::screen_interpolators;

const STATES: u32 = 0x004e_6740;

pub(super) fn reset_screen_interpolators(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    site::push_at(c, m, pc, c.edi)?;
    c.edi = read(c, m, pc + 1, STATES)?;
    logic_flags(c, c.edi);
    // REP STOSD follows the caller's direction flag. Its count and cursor
    // advance only past a store that succeeded.
    let step = if c.eflags & 0x400 == 0 { 4 } else { -4 };
    screen_interpolators::reset(c.edi != 0, |word| {
        if word == 0 {
            c.ecx = screen_interpolators::STATE_WORDS;
            c.eax = site::zero(c);
        }
        write(c, m, pc + 0x12, c.edi, 0)?;
        c.edi = c.edi.wrapping_add_signed(step);
        c.ecx -= 1;
        Ok::<_, GuestFault>(())
    })?;
    c.edi = site::pop_at(c, m, pc + 0x14)?;
    ret(c, m, pc + 0x15, 0)
}

#[cfg(test)]
mod tests {
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::CpuAbi;
    use runtime::runner::HARNESS_EXIT;

    const ENTRY: u32 = 0x0013_4de0;
    const BASE: u32 = 0x004e_6000;
    const END: u32 = 0x004e_8000;
    const SP: u32 = 0x004e_7800;
    const BLOCK: u32 = 0x004e_7000;
    const STATES: u32 = super::STATES;

    fn site() -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == ENTRY)
            .expect("screen interpolator reset is registered")
    }

    #[test]
    #[ignore = "requires the original default.xbe in H2_XBE"]
    fn screen_interpolator_reset_matches_original() {
        compare(
            std::slice::from_ref(site()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, (END - BASE) as usize), (0x0060_0000, 0x1000)],
                sp: 0x0060_0800,
                cases: 4,
                world: |_, case, cpu, put| {
                    put(cpu.esp, HARNESS_EXIT);
                    match case {
                        0 => put(STATES, 0),
                        1 | 2 => put(STATES, BLOCK),
                        // A descending fill, from the block's last word.
                        _ => {
                            put(STATES, BLOCK + 0x200);
                            cpu.eflags |= 0x400;
                        }
                    }
                },
                answer: |_, _, _| unreachable!("the reset has no calls"),
            },
        );
    }

    #[test]
    #[ignore = "requires the original default.xbe in H2_XBE"]
    fn screen_interpolator_reset_matches_each_fault() {
        // (mapped base, mapped end, stack pointer, block)
        let cases = [
            // The saved register's store.
            (BASE, END, BASE, BLOCK),
            // The block pointer.
            (BLOCK, END, SP, BLOCK),
            // The first and a later word of the fill.
            (BASE, END, SP, END),
            (BASE, END, SP, END - 8),
            // The return address, with and without a block.
            (BASE, END, END, BLOCK),
            (BASE, END, END, 0),
        ];
        for (base, end, sp, block) in cases {
            let mut bytes = vec![0xa5; (end - base) as usize];
            let mut put = |at: u32, value: u32| {
                if at >= base && at <= end - 4 {
                    let at = (at - base) as usize;
                    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            };
            put(STATES, block);
            put(sp, HARNESS_EXIT);
            let cpu = CpuAbi {
                eip: ENTRY,
                esp: sp,
                eax: 0x1122_3344,
                ecx: 0x2233_4455,
                edi: 0x5566_7788,
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            compare_leaf_faults(site(), base, &bytes, &[cpu]);
        }
    }
}
