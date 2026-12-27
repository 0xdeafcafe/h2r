use guest_callback::site::{logic_flags, ret, set_al, sub_flags};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::map_memory_configuration::MapMemoryConfiguration;

pub(super) fn map_memory_configuration_is_online_campaign(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let code = cpu.eax;
    let online = MapMemoryConfiguration(code as i32).is_online_campaign();

    // The true return preserves CMP flags. The false return clears AL by XOR.
    let return_offset = if online {
        sub_flags(cpu, code, 3, 32);
        0x0c
    } else {
        logic_flags(cpu, 0);
        0x0f
    };
    set_al(cpu, u8::from(online));
    ret(cpu, mem, pc + return_offset, 0)
}

#[cfg(test)]
fn site(entry: u32) -> &'static guest_callback::site::Site {
    super::SITES.iter().find(|site| site.entry == entry).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::runner::HARNESS_EXIT;

    const MAP_MEMORY: u32 = 0x0018_eea0;
    const BASE: u32 = 0x0080_0000;
    const LEN: usize = 0x2000;
    const END: u32 = BASE + LEN as u32;
    const SP: u32 = BASE + 0x100;

    const MAP_CODES: [u32; 9] = [
        0,
        1,
        2,
        3,
        4,
        0xff00_0002,
        0x0000_0102,
        i32::MIN as u32,
        i32::MAX as u32,
    ];

    fn map_world(_: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        cpu.eax = MAP_CODES[case as usize];
        put(SP, HARNESS_EXIT);
    }

    fn no_callees(_: u32, _: u32, _: &mut CpuAbi) -> Option<(u32, u32)> {
        unreachable!("leaf called another target")
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn online_campaign_predicate_matches_the_original() {
        compare(
            std::slice::from_ref(site(MAP_MEMORY)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, LEN)],
                sp: SP,
                cases: MAP_CODES.len() as u32,
                world: map_world,
                answer: no_callees,
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn online_campaign_return_read_faults() {
        let cases = [0x8000_0002, 2, 3, 4].map(|eax| CpuAbi {
            eip: MAP_MEMORY,
            esp: END,
            eax,
            eflags: 0x8d7,
            ..CpuAbi::default()
        });
        compare_leaf_faults(site(MAP_MEMORY), BASE, &[0; LEN], &cases);
    }
}
