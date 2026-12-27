use guest_callback::site::{
    byte, inc_flags, pop_at, push_at, read, ret, set_al, set_byte, sub_flags, write,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_havok::entity_iterator::{self, Bounds, Cursor, Islands, Selection};
use sim_havok::layout as l;

pub(super) fn entity_iterator_next(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let it = cpu.ecx;
    cpu.edx = read(cpu, mem, entry, it.wrapping_add(4))?;
    let island = cpu.edx;
    let (ebx, ebp, esi, edi) = (cpu.ebx, cpu.ebp, cpu.esi, cpu.edi);
    push_at(cpu, mem, entry + 3, ebx)?;
    push_at(cpu, mem, entry + 4, ebp)?;
    push_at(cpu, mem, entry + 5, esi)?;
    cpu.ebx = 0;
    set_al(cpu, 0);
    sub_flags(cpu, island, u32::MAX, 32);
    push_at(cpu, mem, entry + 13, edi)?;

    let mut frame = Frame { cpu, mem, it, advanced_inactive: false };
    let hit = entity_iterator::advance(&mut frame, island as i32)?;
    // Only the final inactive-loop back edge can fall through to the first
    // epilogue. Both hits and an initially empty list jump to the second.
    let restore = if frame.advanced_inactive && hit.is_none() { 0x0027_9843 } else { 0x0027_984e };
    set_al(cpu, u8::from(hit.is_some()));
    cpu.edi = pop_at(cpu, mem, restore)?;
    cpu.esi = pop_at(cpu, mem, restore + 1)?;
    cpu.ebp = pop_at(cpu, mem, restore + 2)?;
    cpu.ebx = pop_at(cpu, mem, restore + 3)?;
    ret(cpu, mem, restore + 4, 0)
}

struct Frame<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    it: u32,
    advanced_inactive: bool,
}

// The two array walks have identical access order but different fault sites.
fn array(list: Islands) -> (u32, u32, u32) {
    match list {
        Islands::Active => (l::WORLD_ACTIVE_ISLANDS, 0x0027_97ca, 0x0027_97d5),
        Islands::Inactive => (l::WORLD_INACTIVE_ISLANDS, 0x0027_9814, 0x0027_9820),
    }
}

impl Frame<'_> {
    fn reset(&mut self, pc: u32, index: u32) -> Result<(), GuestFault> {
        write(self.cpu, self.mem, pc, self.it.wrapping_add(4), index)?;
        write(self.cpu, self.mem, pc + 3, self.it.wrapping_add(8), 0)
    }

    fn selector(&mut self, pc: u32) -> Result<bool, GuestFault> {
        let value = byte(self.cpu, self.mem, pc, self.it.wrapping_add(1))?;
        sub_flags(self.cpu, u32::from(value), 0, 8);
        Ok(value != 0)
    }

    fn bounds(&mut self, pc: u32, index: u32, at: u32) -> Result<Bounds, GuestFault> {
        let count = read(self.cpu, self.mem, pc, at)?;
        sub_flags(self.cpu, index, count, 32);
        Ok(Bounds { index: index as i32, count: count as i32 })
    }
}

impl Cursor for Frame<'_> {
    type Error = GuestFault;

    fn rewind(&mut self) -> Result<Selection, GuestFault> {
        let mode = read(self.cpu, self.mem, 0x0027_97b0, self.it.wrapping_add(16))?;
        sub_flags(self.cpu, mode, Selection::INACTIVE_ONLY, 32);
        self.reset(0x0027_97b4, 0)?;
        Ok(Selection(mode))
    }

    fn select_inactive(&mut self) -> Result<(), GuestFault> {
        set_byte(self.cpu, self.mem, 0x0027_97bc, self.it.wrapping_add(1), 1)
    }

    fn slot(&mut self) -> Result<i32, GuestFault> {
        let slot = read(self.cpu, self.mem, 0x0027_97c2, self.it.wrapping_add(8))?;
        inc_flags(self.cpu, slot);
        Ok(slot as i32)
    }

    fn set_slot(&mut self, slot: i32) -> Result<(), GuestFault> {
        write(self.cpu, self.mem, 0x0027_97c2, self.it.wrapping_add(8), slot as u32)
    }

    fn inactive(&mut self) -> Result<bool, GuestFault> {
        self.selector(0x0027_97c5)
    }

    fn switch_and_rewind(&mut self) -> Result<(), GuestFault> {
        set_byte(self.cpu, self.mem, 0x0027_97f8, self.it.wrapping_add(1), 1)?;
        self.reset(0x0027_97fc, 0)
    }

    fn inactive_after_scan(&mut self, found: bool) -> Result<bool, GuestFault> {
        set_al(self.cpu, u8::from(found));
        self.selector(0x0027_9802)
    }

    fn selection(&mut self) -> Result<Selection, GuestFault> {
        let mode = read(self.cpu, self.mem, 0x0027_9807, self.it.wrapping_add(16))?;
        self.cpu.edx = mode;
        // The last CMP is against 2 on equality, otherwise against 1.
        sub_flags(self.cpu, mode, 1 + u32::from(mode == Selection::BOTH), 32);
        Ok(Selection(mode))
    }

    fn islands(&mut self, list: Islands) -> Result<Bounds, GuestFault> {
        let (offset, pc, _) = array(list);
        self.cpu.esi = read(self.cpu, self.mem, pc, self.it.wrapping_add(12))?;
        self.cpu.edx = read(self.cpu, self.mem, pc + 3, self.it.wrapping_add(4))?;
        self.bounds(pc + 6, self.cpu.edx, self.cpu.esi.wrapping_add(offset + l::ARRAY_COUNT))
    }

    fn entities(&mut self, list: Islands) -> Result<(i32, Bounds), GuestFault> {
        let (offset, _, pc) = array(list);
        let island = read(self.cpu, self.mem, pc, self.it.wrapping_add(4))?;
        self.cpu.edx = island;
        let array = self.cpu.esi.wrapping_add(offset);
        self.cpu.edi = read(self.cpu, self.mem, pc + 3, array)?;
        let ptr = self.cpu.edi.wrapping_add(island.wrapping_mul(4));
        self.cpu.edi = read(self.cpu, self.mem, pc + 6, ptr)?;
        self.cpu.ebp = read(self.cpu, self.mem, pc + 9, self.it.wrapping_add(8))?;
        let count = self.cpu.edi.wrapping_add(l::ISLAND_ENTITIES + l::ARRAY_COUNT);
        Ok((island as i32, self.bounds(pc + 12, self.cpu.ebp, count)?))
    }

    fn move_to_island(&mut self, list: Islands, index: i32) -> Result<Bounds, GuestFault> {
        self.advanced_inactive = list == Islands::Inactive;
        let (offset, _, pc) = array(list);
        let previous = self.cpu.edx;
        inc_flags(self.cpu, previous);
        self.cpu.edx = index as u32;
        self.reset(pc + 18, index as u32)?;
        self.cpu.edx = read(self.cpu, self.mem, pc + 24, self.it.wrapping_add(12))?;
        self.cpu.edi = read(self.cpu, self.mem, pc + 27, self.it.wrapping_add(4))?;
        self.bounds(pc + 30, self.cpu.edi, self.cpu.edx.wrapping_add(offset + l::ARRAY_COUNT))
    }
}

#[cfg(test)]
mod tests {
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const ENTRY: u32 = 0x0027_97a0;
    const BASE: u32 = 0x0060_0000;
    const END: u32 = BASE + 0x1000;
    const SP: u32 = BASE + 0xe00;
    const IT: u32 = BASE + 0x100;
    const WORLD: u32 = BASE + 0x200;
    const ACTIVE: u32 = BASE + 0x300;
    const INACTIVE: u32 = BASE + 0x400;
    const EMPTY: u32 = BASE + 0x500;
    const BODY: u32 = BASE + 0x600;

    fn site() -> &'static Site {
        super::super::SITES.iter().find(|s| s.entry == ENTRY).unwrap()
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn visits_and_exhaustion_match_the_image() {
        // Selection, second list, island, entity, active count, inactive count.
        const CASES: &[(u32, u8, i32, i32, i32, i32)] = &[
            (0, 0, -1, -1, 2, 2),
            (0, 0, -1, -1, 0, 2),
            (1, 0, -1, -1, 2, 2),
            (2, 0, -1, -1, 1, 2),
            (2, 0, 1, 0, 2, 2),
            (2, 0, 1, 1, 2, 1),
            (2, 1, 1, 0, 2, 2),
            (1, 1, 1, 1, 2, 2),
            (0, 1, 0, 0, 2, 2),
            (3, 0xff, 0, 0, 2, 2),
            (1, 0, -1, 3, 2, -1),
            (2, 0, -1, 3, -1, 0),
            (2, 0, 1, i32::MAX, 2, 2),
            (2, 1, -1, 0, 2, 2),
            (2, 0, -2, 0, 2, 2),
        ];
        compare(
            std::slice::from_ref(site()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, 0x1000)],
                sp: SP,
                cases: CASES.len() as u32,
                world: |_, case, cpu, put| {
                    let (mode, second, island, slot, active, inactive) = CASES[case as usize];
                    cpu.eax = 0x7654_32fe;
                    cpu.ecx = IT;
                    put(SP, HARNESS_EXIT);
                    put(IT, 0xabcd_0001 | (u32::from(second) << 8));
                    put(IT + 4, island as u32);
                    put(IT + 8, slot as u32);
                    put(IT + 12, WORLD);
                    put(IT + 16, mode);
                    put(WORLD + 8, ACTIVE);
                    put(WORLD + 12, active as u32);
                    put(WORLD + 20, INACTIVE);
                    put(WORLD + 24, inactive as u32);
                    put(ACTIVE - 8, BODY);
                    for array in [ACTIVE, INACTIVE] {
                        put(array, EMPTY);
                        put(array + 4, BODY);
                    }
                    put(EMPTY + 64, 0);
                    put(BODY + 64, 2);
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    fn fault(it: u32, sp: u32, fields: &[(u32, u32)]) {
        let mut bytes = vec![0; (END - BASE) as usize];
        for &(at, value) in fields {
            let i = (at - BASE) as usize;
            bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
        }
        let cpu = CpuAbi {
            eip: ENTRY,
            esp: sp,
            ecx: it,
            eax: 0x1234_5678,
            edx: 0xfedc_ba98,
            ebx: 0x1111,
            ebp: 0x2222,
            esi: 0x3333,
            edi: 0x4444,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        compare_leaf_faults(site(), BASE, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn frame_and_cursor_faults_match_the_image() {
        fault(END - 4, SP, &[]); // Initial island.
        for saved in 0..4 {
            fault(IT, BASE + 4 * saved, &[]);
        }
        fault(END - 16, SP, &[(END - 12, u32::MAX)]); // Initial selection.
        fault(BASE - 4, SP, &[(BASE, u32::MAX), (BASE + 12, 1)]); // Set selector.
        fault(END - 8, SP, &[]); // Increment entity.
        fault(BASE - 4, SP, &[]); // Read selector.
        fault(END - 12, SP, &[]); // Active world.
        fault(END - 16, SP, &[(END - 16, 0x100)]); // Inactive selection.
        fault(END - 16, SP, &[(END - 4, WORLD)]); // Selection after switching.
        fault(IT, END, &[(IT + 12, WORLD)]); // Return after exhaustion.
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn both_island_arrays_fault_at_the_original_reads() {
        for (selector, offset) in [(0, 8), (0x100, 20)] {
            let cursor = [(IT, selector), (IT + 16, 2)];
            let check = |world: u32, sp: u32, fields: &[(u32, u32)]| {
                let mut words = cursor.to_vec();
                words.push((IT + 12, world));
                words.extend_from_slice(fields);
                fault(IT, sp, &words);
            };
            check(END - offset - 4, SP, &[]); // Island count.
            check(BASE - offset - 4, SP, &[(BASE, 1)]); // Array pointer.
            let array = WORLD + offset;
            check(WORLD, SP, &[(array + 4, 1), (array, END)]); // Island pointer.
            check(WORLD, SP, &[(array + 4, 1), (array, ACTIVE), (ACTIVE, END - 64)]);
            // Skip an empty island, then fault reading the next pointer.
            check(WORLD, SP, &[(array + 4, 2), (array, END - 4), (END - 4, EMPTY)]);
            // Return after a hit, exhaustion, or a hit after skipping an empty island.
            check(WORLD, END, &[(array + 4, 1), (array, ACTIVE), (ACTIVE, BODY), (BODY + 64, 2)]);
            check(WORLD, END, &[(array + 4, 1), (array, ACTIVE), (ACTIVE, EMPTY)]);
            check(WORLD, END, &[
                (array + 4, 2), (array, ACTIVE), (ACTIVE, EMPTY), (ACTIVE + 4, BODY), (BODY + 64, 2),
            ]);
        }
    }
}
