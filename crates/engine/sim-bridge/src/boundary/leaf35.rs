use guest_callback::site::{add_flags, dec, read, ret, set_word, write};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_ai::{flocks, records::ScriptGlobals};

const SCRIPT_GLOBALS_SLOT: u32 = 0x50_47f4;

pub(super) fn gravemind_initialize_for_new_map(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let globals = read(cpu, mem, 0x29_5970, SCRIPT_GLOBALS_SLOT)?;
    cpu.eax = globals;

    let mut reset = ScriptGlobals::default();
    flocks::gravemind_initialize_for_new_map(&mut reset);

    set_word(cpu, mem, 0x29_5975, globals, reset.mode() as u16)?;
    set_word(
        cpu,
        mem,
        0x29_597a,
        globals.wrapping_add(2),
        reset.ticks() as u16,
    )?;
    set_word(
        cpu,
        mem,
        0x29_5980,
        globals.wrapping_add(8),
        reset.waited() as u16,
    )?;
    set_word(
        cpu,
        mem,
        0x29_5986,
        globals.wrapping_add(6),
        reset.o6() as u16,
    )?;
    write(
        cpu,
        mem,
        0x29_598c,
        globals.wrapping_add(0xc),
        reset.picked_at(),
    )?;

    let countdowns = reset.countdown();
    cpu.ecx = globals.wrapping_add(0x18);
    add_flags(cpu, globals, 0x12);
    cpu.eax = globals.wrapping_add(0x12);
    cpu.edx = countdowns.len() as u32;

    // Keep the output stores interleaved and publish the cursor after each pair.
    for (countdown, picked) in countdowns.into_iter().zip(reset.picked()) {
        let (countdown_at, picked_at) = (cpu.eax, cpu.ecx);
        set_word(cpu, mem, 0x29_59a0, countdown_at, countdown as u16)?;
        write(cpu, mem, 0x29_59a5, picked_at, picked)?;
        cpu.eax = countdown_at.wrapping_add(2);
        add_flags(cpu, picked_at, 4);
        cpu.ecx = picked_at.wrapping_add(4);
        let remaining = cpu.edx;
        cpu.edx = dec(cpu, remaining);
    }
    ret(cpu, mem, 0x29_59b4, 0)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::SCRIPT_GLOBALS_SLOT;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const ENTRY: u32 = 0x29_5970;
    const GLOBAL_PAGE: u32 = 0x50_4000;
    const STACK_PAGE: u32 = 0x60_0000;
    const SP: u32 = STACK_PAGE + 0x800;
    const PAGE_SIZE: usize = 0x1000;
    const REGIONS: &[(u32, usize)] = &[(GLOBAL_PAGE, PAGE_SIZE), (STACK_PAGE, PAGE_SIZE)];

    fn site() -> &'static guest_callback::site::Site {
        SITES.iter().find(|site| site.entry == ENTRY).unwrap()
    }

    fn world(_: u32, case: u32, _: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        let globals = [
            GLOBAL_PAGE + 0x100,
            GLOBAL_PAGE + 0x103,
            SCRIPT_GLOBALS_SLOT,
            SP + 4,
        ];
        put(SCRIPT_GLOBALS_SLOT, globals[case as usize]);
        put(SP, HARNESS_EXIT);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn gravemind_map_reset_matches_original() {
        compare(
            std::slice::from_ref(site()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: REGIONS,
                sp: SP,
                cases: 4,
                world,
                answer: |_, _, _| None,
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn gravemind_map_reset_matches_original_faults() {
        let initial = CpuAbi {
            eip: ENTRY,
            esp: SP,
            eax: 0x1234,
            ecx: 0x5678,
            edx: 0x9abc,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        // The global pointer is unmapped even with a valid return slot.
        let mut stack = [0x5a; PAGE_SIZE];
        stack[0x800..0x804].copy_from_slice(&HARNESS_EXIT.to_le_bytes());
        compare_leaf_faults(site(), STACK_PAGE, &stack, std::slice::from_ref(&initial));

        // The original leaves the record and returned registers set when RET faults.
        let slot = (SCRIPT_GLOBALS_SLOT - GLOBAL_PAGE) as usize;
        let mut globals = [0xa5; PAGE_SIZE];
        let record = GLOBAL_PAGE + 0x103;
        globals[slot..slot + 4].copy_from_slice(&record.to_le_bytes());
        compare_leaf_faults(
            site(),
            GLOBAL_PAGE,
            &globals,
            std::slice::from_ref(&initial),
        );

        // Place the page end at successive stores. Every earlier store must
        // still be visible on a fault, including the completed array pairs.
        for offset in [0, 2, 8, 0xc, 0x12, 0x18, 0x1c, 0x20] {
            let record = GLOBAL_PAGE + PAGE_SIZE as u32 - offset;
            globals[slot..slot + 4].copy_from_slice(&record.to_le_bytes());
            compare_leaf_faults(
                site(),
                GLOBAL_PAGE,
                &globals,
                std::slice::from_ref(&initial),
            );
        }
    }
}
