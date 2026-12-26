//! ABI boundaries for the remaining lifted callers and stored callbacks.

use guest_callback::site::{logic_flags, pop_at, push_at, read, ret, stack, sub_flags, write};
use map::{CacheType, target::retail_cache_size_limit};
use runtime::events::{
    NonlocalJumpField, UNWIND_FLAGS, UnwindDisposition, record_nonlocal_jump, unwind_disposition,
};
use runtime::{CpuAbi, Guest};
use sim_havok::layout::{SingletonInitLink, prepend_singleton_initializer};
use sim_havok::shape_support::collision_spheres;

const SINGLETON_HEAD: u32 = 0x48_0174;
const DEBUG_DISPLAY_NODE: u32 = 0x46_6de4;
const NLG_DESTINATION: u32 = 0x46_1f80;

pub(super) fn get_collision_spheres(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    cpu.eax = collision_spheres(cpu.ecx);
    ret(cpu, mem, entry + 3, 4)
}

pub(super) fn register_debug_display_factory(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let old_head = read(cpu, mem, entry, SINGLETON_HEAD)?;
    cpu.eax = old_head;
    prepend_singleton_initializer(DEBUG_DISPLAY_NODE, old_head, |link, value| {
        let (offset, address) = match link {
            SingletonInitLink::NodeNext => (5, DEBUG_DISPLAY_NODE + 4),
            SingletonInitLink::ListHead => (10, SINGLETON_HEAD),
        };
        write(cpu, mem, entry + offset, address, value)
    })?;
    ret(cpu, mem, entry + 20, 0)
}

pub(super) fn unwind_handler(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    cpu.ecx = stack(cpu, mem, entry, 4)?;
    let flags = read(cpu, mem, entry + 4, cpu.ecx.wrapping_add(4))?;
    logic_flags(cpu, flags & UNWIND_FLAGS);
    cpu.eax = UnwindDisposition::ContinueSearch as u32;
    let disposition = unwind_disposition(flags);
    if let UnwindDisposition::CollidedUnwind = disposition {
        cpu.eax = stack(cpu, mem, entry + 18, 8)?;
        cpu.edx = stack(cpu, mem, entry + 22, 16)?;
        write(cpu, mem, entry + 26, cpu.edx, cpu.eax)?;
    }
    cpu.eax = disposition as u32;
    ret(cpu, mem, entry + 33, 0)
}

fn notify(
    entry: u32,
    shared: u32,
    code_in_frame: bool,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    push_at(cpu, mem, entry, cpu.ebx)?;
    push_at(cpu, mem, entry + 1, cpu.ecx)?;
    cpu.ebx = NLG_DESTINATION;
    if code_in_frame {
        cpu.ecx = read(cpu, mem, shared + 7, cpu.ebp.wrapping_add(8))?;
    }
    record_nonlocal_jump(cpu.eax, cpu.ecx, cpu.ebp, |field, value| {
        let (offset, address) = match field {
            NonlocalJumpField::Target => (13, NLG_DESTINATION + 4),
            NonlocalJumpField::Code => (10, NLG_DESTINATION + 8),
            NonlocalJumpField::Frame => (16, NLG_DESTINATION + 12),
        };
        write(cpu, mem, shared + offset, address, value)
    })?;
    cpu.ecx = pop_at(cpu, mem, shared + 19)?;
    cpu.ebx = pop_at(cpu, mem, shared + 20)?;
    ret(cpu, mem, shared + 21, 4)
}

pub(super) fn nlg_notify(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    notify(entry, entry, true, cpu, mem)
}

pub(super) fn nlg_notify1(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    notify(entry, entry + 9, false, cpu, mem)
}

pub(super) fn cache_file_get_maximum_size(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    cpu.eax = 0;
    let kind = cpu.ecx;
    sub_flags(cpu, kind, 4, 32);
    if matches!(CacheType::from(kind), CacheType::Unknown(_)) {
        return ret(cpu, mem, entry + 0x25, 0);
    }
    // The pinned image's read-only jump table identifies the return instruction.
    let target = read(cpu, mem, entry + 7, entry + 0x28 + kind * 4)?;
    cpu.eax = retail_cache_size_limit(CacheType::from(kind)).expect("known cache type") as u32;
    ret(cpu, mem, target + 5, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults, image};
    use guest_callback::site::Site;
    use runtime::{guest::Permissions, runner::HARNESS_EXIT};

    const CACHE_LIMIT: u32 = 0x21_4ed0;
    const COLLISION_SPHERES: u32 = 0x2d_dcc0;
    const UNWIND_HANDLER: u32 = 0x32_0c24;
    const NLG_NOTIFY1: u32 = 0x32_0cd1;
    const NLG_NOTIFY: u32 = 0x32_0cda;
    const DEBUG_DISPLAY_FACTORY: u32 = 0x37_9650;

    const NLG_PAGE: u32 = NLG_DESTINATION & !0xfff;
    const DEBUG_NODE_PAGE: u32 = DEBUG_DISPLAY_NODE & !0xfff;
    const SINGLETON_PAGE: u32 = SINGLETON_HEAD & !0xfff;
    const STACK_PAGE: u32 = 0x60_0000;
    const END: u32 = STACK_PAGE + 0x1000;
    const SP: u32 = STACK_PAGE + 0x800;
    const RECORD: u32 = STACK_PAGE + 0x100;
    const FRAME: u32 = STACK_PAGE + 0x200;
    const CONTEXT: u32 = STACK_PAGE + 0x300;

    fn site(entry: u32) -> &'static Site {
        super::super::SITES.iter().find(|site| site.entry == entry).unwrap()
    }

    fn world(entry: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(SP, HARNESS_EXIT);
        match entry {
            COLLISION_SPHERES => {
                cpu.ecx = [0, RECORD, u32::MAX - 15, u32::MAX][case as usize];
                put(SP + 4, u32::MAX);
            }
            UNWIND_HANDLER => {
                let flags = [0, 2, 4, 7][case as usize];
                let context = if case == 3 { RECORD + 4 } else { CONTEXT };
                put(SP + 4, RECORD);
                put(SP + 8, FRAME);
                put(SP + 16, context);
                put(RECORD + 4, flags);
            }
            NLG_NOTIFY | NLG_NOTIFY1 => {
                cpu.ebp = if case == 3 { SP - 12 } else { FRAME };
                put(cpu.ebp + 8, 0x400 + case);
                put(SP + 4, 0x200 + case);
            }
            DEBUG_DISPLAY_FACTORY => {
                put(SINGLETON_HEAD, [0, DEBUG_DISPLAY_NODE, FRAME, u32::MAX][case as usize]);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn native_boundaries_match_original_image() {
        for entry in [COLLISION_SPHERES, UNWIND_HANDLER, NLG_NOTIFY1, NLG_NOTIFY, DEBUG_DISPLAY_FACTORY] {
            let regions: &[(u32, usize)] = match entry {
                NLG_NOTIFY1 | NLG_NOTIFY => &[(NLG_PAGE, 0x1000), (STACK_PAGE, 0x1000)],
                DEBUG_DISPLAY_FACTORY => &[
                    (DEBUG_NODE_PAGE, 0x1000),
                    (SINGLETON_PAGE, 0x1000),
                    (STACK_PAGE, 0x1000),
                ],
                _ => &[(STACK_PAGE, 0x1000)],
            };
            let references: &[u32] = if entry == DEBUG_DISPLAY_FACTORY { &[0x37_26f0] } else { &[] };
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                references,
                Fixture {
                    virtuals: &[],
                    regions,
                    sp: SP,
                    cases: 4,
                    world,
                    answer: |_, _, _| None,
                },
            );
        }
    }

    fn fault(entry: u32, base: u32, end: u32, sp: u32, ebp: u32, words: &[(u32, u32)]) {
        let mut bytes = vec![0x5a; (end - base) as usize];
        for &(at, value) in words {
            let offset = (at - base) as usize;
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let cpu = CpuAbi {
            eip: entry,
            esp: sp,
            ebp,
            eax: 0x1234,
            ebx: 0x2345,
            ecx: FRAME,
            edx: 0x4567,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        compare_leaf_faults(site(entry), base, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn collision_spheres_and_factory_read_faults_match_original_image() {
        fault(COLLISION_SPHERES, STACK_PAGE, END, END, FRAME, &[]);
        // First the head read, then the return read after both stores.
        fault(DEBUG_DISPLAY_FACTORY, STACK_PAGE, END, SP, FRAME, &[]);
        fault(DEBUG_DISPLAY_FACTORY, DEBUG_NODE_PAGE, END, END, FRAME, &[]);
        // A missing next-link destination faults after the head read.
        fault(DEBUG_DISPLAY_FACTORY, SINGLETON_PAGE, END, SP, FRAME, &[]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn unwind_read_faults_match_original_image() {
        fault(UNWIND_HANDLER, STACK_PAGE, END, END - 4, FRAME, &[]);
        fault(UNWIND_HANDLER, STACK_PAGE, END, SP, FRAME, &[(SP + 4, END)]);
        fault(
            UNWIND_HANDLER, STACK_PAGE, END, END - 8, FRAME,
            &[(END - 4, RECORD), (RECORD + 4, 2)],
        );
        fault(
            UNWIND_HANDLER, STACK_PAGE, END, END - 16, FRAME,
            &[(END - 12, RECORD), (RECORD + 4, 4)],
        );
        fault(
            UNWIND_HANDLER, STACK_PAGE, END, SP, FRAME,
            &[(SP + 4, RECORD), (RECORD + 4, 2), (SP + 16, END)],
        );
        for flags in [0, 2] {
            fault(
                UNWIND_HANDLER, STACK_PAGE, END, STACK_PAGE - 4, FRAME,
                &[(STACK_PAGE, RECORD), (RECORD + 4, flags), (STACK_PAGE + 12, CONTEXT)],
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn nonlocal_jump_read_faults_match_original_image() {
        // The frame-supplied code and the two forms' return slots.
        fault(NLG_NOTIFY, NLG_PAGE, END, SP, END - 8, &[]);
        for entry in [NLG_NOTIFY1, NLG_NOTIFY] {
            fault(entry, NLG_PAGE, END, END, FRAME, &[]);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn cache_limits_match_the_original_image() {
        const TABLE: u32 = CACHE_LIMIT + 0x28;
        let xbe = image();
        let mut original = xbe.original();
        for kind in [0, 1, 2, 3, 4, 5, 0x8000_0000, u32::MAX] {
            let mut ram = xbe.fixture_ram(STACK_PAGE..END);
            let mut mem = Guest::new();
            mem.map_zeroed(TABLE, 20, Permissions::RW).unwrap();
            mem.write_bytes(TABLE, xbe.xbe.bytes_at(TABLE, 20).unwrap(), 1).unwrap();
            mem.map_zeroed(STACK_PAGE, END - STACK_PAGE, Permissions::RW).unwrap();
            let return_address = HARNESS_EXIT.to_le_bytes();
            assert!(ram.load(SP, &return_address));
            mem.set_u32(SP, HARNESS_EXIT).unwrap();
            let initial = CpuAbi {
                eip: CACHE_LIMIT,
                esp: SP,
                ecx: kind,
                eax: 0x1234,
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&initial);
            lifted::code::run_until(&mut original, &mut oracle, &mut ram, 32, |cpu| {
                cpu.eip == HARNESS_EXIT
            }).unwrap();
            let mut native = initial;
            let transfer = cache_file_get_maximum_size(CACHE_LIMIT, &mut native, &mut mem).unwrap();
            assert_eq!(transfer, runtime::TransferAbi::ret(HARNESS_EXIT));
            native.eip = HARNESS_EXIT;
            assert_eq!(native, lifted::cpu::from_interp(&oracle));
            lifted::memory::assert_memory(&mem, STACK_PAGE, &ram.bytes[STACK_PAGE as usize..], "cache stack");
            lifted::memory::assert_memory(&mem, TABLE, &ram.bytes[TABLE as usize..TABLE as usize + 20], "cache table");
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn cache_limit_table_and_return_read_faults_match_original_image() {
        const TABLE: u32 = CACHE_LIMIT + 0x28;
        let table = image().xbe.bytes_at(TABLE, 20).unwrap();
        for kind in 0..5 {
            let mut cpu = CpuAbi { eip: CACHE_LIMIT, esp: END, ecx: kind, ..CpuAbi::default() };
            compare_leaf_faults(site(CACHE_LIMIT), STACK_PAGE, &[0; 0x1000], &[cpu.clone()]);
            compare_leaf_faults(site(CACHE_LIMIT), TABLE, table, &[cpu.clone()]);
            cpu.ecx = 5;
            compare_leaf_faults(site(CACHE_LIMIT), TABLE, table, &[cpu]);
        }
    }
}
