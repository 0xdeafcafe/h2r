use guest_callback::site::{
    byte, logic_flags, read, ret, set_al, set_byte, stack, sub_flags, write,
};
use guest_layout::global::{SIM_ENDED, SIM_GLOBALS, SIM_REPLICATION_REGISTRY};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_net::replication_registration::{self, Registration};
use sim_net::simulation_lifecycle::{self, Disposal, WorldMode};

const INITIALIZED: u32 = 0x004c_f770;
const LOAD_PENDING: u32 = 0x004c_f77b;
const WATCHER: u32 = 0x004c_f780;
const MODE_OFFSET: u32 = 8;

const SYNCHRONOUS_CLIENT: u32 = 3;
const DISTRIBUTED_CLIENT: u32 = 5;

fn world_mode(raw: u32) -> WorldMode {
    match raw {
        0 => WorldMode::Inactive,
        1 => WorldMode::Local,
        2 => WorldMode::SynchronousServer,
        SYNCHRONOUS_CLIENT => WorldMode::SynchronousClient,
        4 => WorldMode::DistributedServer,
        DISTRIBUTED_CLIENT => WorldMode::DistributedClient,
        _ => WorldMode::Unknown,
    }
}

pub(super) fn is_authority(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let at = cpu.eax.wrapping_add(MODE_OFFSET);
    let mode = read(cpu, mem, 0x0006_7e10, at)?;
    let authority = world_mode(mode).is_authority();
    cpu.eax = u32::from(authority);
    // The true return preserves the last comparison. The false return
    // writes EAX with XOR and replaces its flags.
    let return_at = if authority {
        sub_flags(cpu, mode, DISTRIBUTED_CLIENT, 32);
        0x0006_7e22
    } else {
        logic_flags(cpu, 0);
        0x0006_7e25
    };
    ret(cpu, mem, return_at, 0)
}

pub(super) fn simulation_dispose(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let initialized = byte(cpu, mem, 0x0006_7eb0, INITIALIZED)?;
    cpu.ecx = (cpu.ecx & !0xff) | u32::from(initialized);
    cpu.eax = 0;
    sub_flags(cpu, u32::from(initialized), 0, 8);
    simulation_lifecycle::dispose(initialized != 0, |effect| match effect {
        Disposal::ClearWorld => write(cpu, mem, 0x0006_7ebc, SIM_GLOBALS.base, 0),
        Disposal::ClearWatcher => write(cpu, mem, 0x0006_7ec1, WATCHER, 0),
        Disposal::ClearTypeRegistry => {
            write(cpu, mem, 0x0006_7ec6, SIM_REPLICATION_REGISTRY.base, 0)
        }
        Disposal::ClearInitialized => set_byte(cpu, mem, 0x0006_7ecb, INITIALIZED, 0),
    })?;
    ret(cpu, mem, 0x0006_7ed0, 0)
}

pub(super) fn simulation_prepare_to_load_saved_game(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    simulation_lifecycle::prepare_to_load_saved_game(|pending| {
        set_byte(cpu, mem, 0x0006_7fb0, LOAD_PENDING, u8::from(pending))
    })?;
    ret(cpu, mem, 0x0006_7fb7, 4)
}

pub(super) fn simulation_aborted(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let initialized = byte(cpu, mem, 0x0006_82c0, INITIALIZED)?;
    set_al(cpu, initialized);
    logic_flags(cpu, initialized as i8 as u32);
    let aborted = simulation_lifecycle::aborted(initialized != 0, || {
        let ended = byte(cpu, mem, 0x0006_82c9, SIM_ENDED.base)?;
        set_al(cpu, ended);
        logic_flags(cpu, ended as i8 as u32);
        Ok::<_, GuestFault>(ended != 0)
    })?;
    cpu.eax = u32::from(aborted);
    let return_at = if aborted {
        0x0006_82d7
    } else {
        logic_flags(cpu, 0);
        0x0006_82da
    };
    ret(cpu, mem, return_at, 0)
}

// Retail definition objects, indexed by entity or event type.
const ENTITY_DEFINITIONS: [u32; sim_net::tuning::ENTITY_TYPES] = [
    0x0047_97b0,
    0x0047_97b4,
    0x0047_97b8,
    0x0047_97bc,
    0x0047_97c0,
    0x0047_97c4,
    0x0047_97c8,
    0x0047_97cc,
    0x0047_97dc,
    0x0047_97e0,
    0x0047_980c,
    0x0047_9810,
    0x0047_9814,
    0x0047_9818,
    0x0047_982c,
    0x0047_9848,
    0x0047_984c,
];
const EVENT_DEFINITIONS: [u32; sim_net::tuning::EVENT_TYPES] = [
    0x0047_97d0,
    0x0047_97d4,
    0x0047_97d8,
    0x0047_981c,
    0x0047_9820,
    0x0047_9824,
    0x0047_9828,
    0x0047_9854,
    0x0047_97ec,
    0x0047_9808,
    0x0047_9844,
    0x0047_97e8,
    0x0047_9830,
    0x0047_9834,
    0x0047_97f0,
    0x0047_97f8,
    0x0047_9838,
    0x0047_983c,
    0x0047_9840,
    0x0047_9800,
    0x0047_9804,
    0x0047_9850,
    0x0047_97f4,
    0x0047_97fc,
    0x0047_97e4,
    0x0047_9858,
];

pub(super) fn simulation_game_register_types(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let registry = cpu.eax;
    let mut store_pc = 0x0008_2240;
    replication_registration::register_types(|registration| match registration {
        Registration::Entity(index) => {
            let at = registry.wrapping_add(4 + index as u32 * 4);
            write(cpu, mem, store_pc, at, ENTITY_DEFINITIONS[index])?;
            store_pc += 7;
            Ok(())
        }
        Registration::Event(index) => {
            let at = registry.wrapping_add(0x88 + index as u32 * 4);
            write(cpu, mem, store_pc, at, EVENT_DEFINITIONS[index])?;
            store_pc += 10;
            Ok(())
        }
        Registration::Counts { entities, events } => {
            let entity_count = stack(cpu, mem, 0x0008_23bb, 4)?;
            cpu.eax = entity_count;
            write(cpu, mem, 0x0008_23bf, entity_count, entities as u32)?;
            let event_count = cpu.ecx;
            write(cpu, mem, 0x0008_23c5, event_count, events as u32)
        }
    })?;
    ret(cpu, mem, 0x0008_23cb, 4)
}

#[cfg(test)]
fn site(entry: u32) -> &'static guest_callback::site::Site {
    super::SITES
        .iter()
        .find(|site| site.entry == entry)
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::runner::HARNESS_EXIT;

    const AUTHORITY_ENTRY: u32 = 0x0006_7e10;
    const DISPOSE_ENTRY: u32 = 0x0006_7eb0;
    const PREPARE_LOAD_ENTRY: u32 = 0x0006_7fb0;
    const ABORTED_ENTRY: u32 = 0x0006_82c0;
    const REGISTER_ENTRY: u32 = 0x0008_2240;

    const GLOBAL_PAGE: u32 = 0x004c_f000;
    const SCRATCH: u32 = 0x0060_0000;
    const PAGE_LEN: usize = 0x1000;
    const STACK: u32 = SCRATCH + 0xd00;
    const WORLD_RECORD: u32 = SCRATCH + 0x100;
    const REGIONS: [(u32, usize); 2] = [(GLOBAL_PAGE, PAGE_LEN), (SCRATCH, PAGE_LEN)];

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn simulation_leaves_match_the_original_image() {
        for entry in [
            AUTHORITY_ENTRY,
            DISPOSE_ENTRY,
            PREPARE_LOAD_ENTRY,
            ABORTED_ENTRY,
            REGISTER_ENTRY,
        ] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[],
                Fixture {
                    virtuals: &[],
                    regions: &REGIONS,
                    sp: STACK,
                    cases: 8,
                    world: |entry, case, cpu, put| {
                        cpu.eax = 0xabcd_1200 | case;
                        cpu.ecx = 0x9876_5400 | case;
                        cpu.edx = 0x1357_9b00 | case;
                        put(STACK, HARNESS_EXIT);
                        put(STACK + 4, u32::MAX);
                        match entry {
                            AUTHORITY_ENTRY => {
                                cpu.eax = WORLD_RECORD;
                                put(
                                    WORLD_RECORD + MODE_OFFSET,
                                    [0, 1, 2, 3, 4, 5, 6, u32::MAX][case as usize],
                                );
                            }
                            DISPOSE_ENTRY => {
                                put(INITIALIZED, [0, 1, 2, 0x80][case as usize % 4]);
                                put(SIM_GLOBALS.base, WORLD_RECORD);
                                put(WATCHER, SCRATCH + 0x300);
                                put(SIM_REPLICATION_REGISTRY.base, SCRATCH + 0x500);
                            }
                            PREPARE_LOAD_ENTRY => put(LOAD_PENDING, 0xabcd_1200 | case),
                            REGISTER_ENTRY => {
                                cpu.eax = WORLD_RECORD;
                                cpu.ecx = SCRATCH + 0x600;
                                put(STACK + 4, SCRATCH + 0x604);
                                if case == 1 {
                                    put(STACK + 4, cpu.ecx);
                                }
                                if case == 2 {
                                    cpu.ecx = WORLD_RECORD + 0x90;
                                }
                            }
                            ABORTED_ENTRY => {
                                let (initialized, ended) = [
                                    (0, 0),
                                    (0, 1),
                                    (1, 0),
                                    (1, 1),
                                    (0x80, 0),
                                    (0x80, 0x80),
                                    (2, 0x7f),
                                    (0xff, 0xff),
                                ][case as usize];
                                put(INITIALIZED, initialized | (ended << 16));
                            }
                            _ => unreachable!("unexpected simulation entry"),
                        }
                    },
                    answer: |_, _, _| unreachable!("simulation leaves have no callees"),
                },
            );
        }
    }

    fn fault_cpu(entry: u32, stack: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp: stack,
            eax: 0x1122_3344,
            ecx: 0x5566_7788,
            edx: 0x99aa_bbcc,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn authority_matches_mode_and_return_read_faults() {
        let mut cpu = fault_cpu(AUTHORITY_ENTRY, STACK);
        let mut bytes = [0xa5; PAGE_LEN];
        compare_leaf_faults(site(AUTHORITY_ENTRY), SCRATCH, &bytes, &[cpu]);
        cpu.eax = WORLD_RECORD;
        cpu.esp = SCRATCH + PAGE_LEN as u32;
        let mode = (WORLD_RECORD + MODE_OFFSET - SCRATCH) as usize;
        for value in [3u32, 5, 4] {
            bytes[mode..mode + 4].copy_from_slice(&value.to_le_bytes());
            compare_leaf_faults(site(AUTHORITY_ENTRY), SCRATCH, &bytes, &[cpu]);
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn dispose_matches_initialization_and_return_read_faults() {
        let cpu = fault_cpu(DISPOSE_ENTRY, STACK);
        compare_leaf_faults(site(DISPOSE_ENTRY), SCRATCH, &[0xa5; PAGE_LEN], &[cpu]);
        // A live world clears each earlier link before a later store fails.
        for first_unmapped in [SIM_GLOBALS.base, WATCHER, SIM_REPLICATION_REGISTRY.base] {
            let bytes = vec![0xa5; (first_unmapped - GLOBAL_PAGE) as usize];
            compare_leaf_faults(site(DISPOSE_ENTRY), GLOBAL_PAGE, &bytes, &[cpu]);
        }
        let mut bytes = [0xa5; PAGE_LEN];
        compare_leaf_faults(site(DISPOSE_ENTRY), GLOBAL_PAGE, &bytes, &[cpu]);
        bytes[(INITIALIZED - GLOBAL_PAGE) as usize] = 0;
        compare_leaf_faults(site(DISPOSE_ENTRY), GLOBAL_PAGE, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn prepare_load_matches_latch_store_and_return_read_faults() {
        let cpu = fault_cpu(PREPARE_LOAD_ENTRY, STACK);
        let bytes = [0xa5; PAGE_LEN];
        compare_leaf_faults(site(PREPARE_LOAD_ENTRY), SCRATCH, &bytes, &[cpu]);
        compare_leaf_faults(site(PREPARE_LOAD_ENTRY), GLOBAL_PAGE, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn aborted_matches_each_latch_and_return_read_fault() {
        let cpu = fault_cpu(ABORTED_ENTRY, STACK);
        compare_leaf_faults(site(ABORTED_ENTRY), SCRATCH, &[0xa5; PAGE_LEN], &[cpu]);
        let mut bytes = [0xa5; PAGE_LEN];
        compare_leaf_faults(
            site(ABORTED_ENTRY),
            GLOBAL_PAGE,
            &bytes[..(SIM_ENDED.base - GLOBAL_PAGE) as usize],
            &[cpu],
        );
        compare_leaf_faults(site(ABORTED_ENTRY), GLOBAL_PAGE, &bytes, &[cpu]);
        bytes[(SIM_ENDED.base - GLOBAL_PAGE) as usize] = 0;
        compare_leaf_faults(site(ABORTED_ENTRY), GLOBAL_PAGE, &bytes, &[cpu]);
        bytes[(INITIALIZED - GLOBAL_PAGE) as usize] = 0;
        compare_leaf_faults(site(ABORTED_ENTRY), GLOBAL_PAGE, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn type_registration_matches_stack_reads_after_definition_stores() {
        let mut bytes = [0xa5; PAGE_LEN];
        let mut cpu = fault_cpu(REGISTER_ENTRY, SCRATCH + PAGE_LEN as u32);
        cpu.eax = WORLD_RECORD;
        cpu.ecx = SCRATCH + 0x600;
        compare_leaf_faults(site(REGISTER_ENTRY), SCRATCH, &bytes, &[cpu]);

        // Exclude the return address while leaving the count argument mapped.
        cpu.esp = SCRATCH - 4;
        bytes[..4].copy_from_slice(&(SCRATCH + 0x604).to_le_bytes());
        compare_leaf_faults(site(REGISTER_ENTRY), SCRATCH, &bytes, &[cpu]);

        // Fault after earlier entries, including the out-of-order event stores.
        for limit in [0x44, 0x94, 0xb0, 0xec] {
            let end = (WORLD_RECORD - SCRATCH) as usize + limit;
            compare_leaf_faults(site(REGISTER_ENTRY), SCRATCH, &bytes[..end], &[cpu]);
        }

        // The entity count is written before the event count.
        let unmapped = SCRATCH + PAGE_LEN as u32;
        cpu.ecx = unmapped;
        compare_leaf_faults(site(REGISTER_ENTRY), SCRATCH, &bytes, &[cpu]);
        cpu.ecx = SCRATCH + 0x600;
        bytes[..4].copy_from_slice(&unmapped.to_le_bytes());
        compare_leaf_faults(site(REGISTER_ENTRY), SCRATCH, &bytes, &[cpu]);
    }
}
