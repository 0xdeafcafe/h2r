use crate::behavior_math::cpu::{comiss, load_ss, low_ss, set_low8, subss, test8};
use guest_callback::site::{
    SIMD_EXCEPTION, add_flags, byte, inc_flags, logic_flags, pop_at, push_at, read, ret, set_al,
    stack, sub_flags, word, write,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_net::candidate::compare_priority_difference;
use sim_net::entity_deletion_telemetry::{DeletionFlags, DeletionView, deletion_status};
use sim_net::entity_replication_view::{
    EntityDirtyView, LIVE_ENTITY_STATE, LiveEntityWork, PendingEntities, has_data_to_transmit,
    set_entity_dirty,
};
use sim_net::replication_packet_budget::SchedulerSpace;

type Step = Result<TransferAbi, GuestFault>;

const ENTITY_SLOT_MASK: u32 = 0x3ff;
const ENTITY_ROW_SIZE: u32 = 20;
const ENTITY_TABLE_ROW_SIZE: u32 = 8;
const ENTITY_TABLE_ROWS: u32 = 0x44;
const VIEW_ROWS: u32 = 0x24;
const CREATIONS: u32 = 0x502c;
const UPDATES: u32 = 0x5034;
const DELETIONS: u32 = 0x503c;

pub(super) fn telemetry_entity_deletion(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = cpu.eax.wrapping_add(4);
    let source = read(cpu, mem, pc, at)?;
    cpu.ecx = source;
    let manager = read(cpu, mem, pc + 3, source.wrapping_add(8))?;
    add_flags(cpu, manager, 0x30);
    cpu.ecx = manager.wrapping_add(0x30);
    let id = cpu.esi;
    let slot = id & ENTITY_SLOT_MASK;
    cpu.edx = slot;
    set_al(cpu, 0);
    // The slot mask constrains the following bounds check.
    sub_flags(cpu, slot, ENTITY_SLOT_MASK + 1, 32);

    let mut view = TelemetryAbi { pc, cpu, mem };
    let marked = deletion_status(&mut view, slot as usize, id)?;
    if let Some(marked) = marked {
        // The successful flag-field result is returned in both byte registers.
        let bit = u8::from(marked);
        set_low8(&mut cpu.edx, u32::from(bit));
        test8(cpu, bit);
        set_al(cpu, bit);
    }
    ret(cpu, mem, pc + 0x3f, 0)
}

struct TelemetryAbi<'a> {
    pc: u32,
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl DeletionView for TelemetryAbi<'_> {
    type Error = GuestFault;

    fn entity_at(&mut self, slot: usize) -> Result<u32, GuestFault> {
        let Self { pc, cpu, mem } = self;
        let pc = *pc;
        let (saved_bx, saved_di) = (cpu.ebx, cpu.edi);
        push_at(cpu, mem, pc + 0x1d, saved_bx)?;
        push_at(cpu, mem, pc + 0x1e, saved_di)?;
        cpu.edi = slot as u32 * (ENTITY_ROW_SIZE / 4);
        let at = cpu.ecx.wrapping_add(4 * cpu.edi + 0x24);
        cpu.ebx = read(cpu, mem, pc + 0x22, at)?;
        let id = cpu.ebx;
        cpu.edi = pop_at(cpu, mem, pc + 0x26)?;
        let requested_id = cpu.esi;
        sub_flags(cpu, id, requested_id, 32);
        cpu.ebx = pop_at(cpu, mem, pc + 0x29)?;
        Ok(id)
    }

    fn deletion_flags(&mut self, slot: usize) -> Result<DeletionFlags, GuestFault> {
        let Self { pc, cpu, mem } = self;
        let pc = *pc;
        let at = cpu.ecx.wrapping_add(0x14);
        cpu.ecx = read(cpu, mem, pc + 0x2c, at)?;
        let at = cpu
            .ecx
            .wrapping_add(ENTITY_TABLE_ROWS + slot as u32 * ENTITY_TABLE_ROW_SIZE);
        let flags = byte(cpu, mem, pc + 0x2f, at)?;
        set_low8(&mut cpu.edx, u32::from(flags));
        test8(cpu, flags & 4);
        Ok(DeletionFlags {
            tracked: flags & 4 != 0,
            marked: flags & 2 != 0,
        })
    }
}

pub(super) fn scheduler_required_space(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let at = cpu.ecx.wrapping_add(0x24);
    let bits = read(cpu, mem, pc, at)?;
    cpu.eax = SchedulerSpace::from_reserved_bits(bits as i32).required_bits() as u32;
    ret(cpu, mem, pc + 3, 8)
}

pub(super) fn compare_replication_requests(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = stack(cpu, mem, pc, 8)?;
    cpu.ecx = stack(cpu, mem, pc + 4, 4)?;
    let second_at = cpu.eax.wrapping_add(4);
    let second = read(cpu, mem, pc + 8, second_at)?;
    load_ss(cpu, 0, second);
    let first_at = cpu.ecx.wrapping_add(4);
    let first = read(cpu, mem, pc + 0x0d, first_at)?;
    if subss(cpu, pc + 0x0d, 0, first).is_err() {
        return Ok(SIMD_EXCEPTION);
    }
    cpu.xmm[1] = [0; 16];
    let difference = low_ss(cpu, 0);
    if comiss(cpu, pc + 0x15, 0, 0).is_err() {
        return Ok(SIMD_EXCEPTION);
    }

    let order = compare_priority_difference(f32::from_bits(difference));
    // The comparison result selects the register and flags at each RET.
    if order != 1 {
        if comiss(cpu, pc + 0x20, 1, difference).is_err() {
            return Ok(SIMD_EXCEPTION);
        }
        logic_flags(cpu, order as u32);
    }
    let return_pc = pc + [0x28, 0x2b, 0x1f][(order + 1) as usize];
    cpu.eax = order as u32;
    ret(cpu, mem, return_pc, 0)
}

pub(super) fn entity_view_has_pending(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let view = cpu.ecx;
    let enabled = byte(cpu, mem, pc, view.wrapping_add(9))?;
    set_low8(&mut cpu.edx, u32::from(enabled));
    set_al(cpu, 0);
    test8(cpu, enabled);
    let pending = has_data_to_transmit(enabled != 0, || {
        cpu.eax = read(cpu, mem, pc + 9, view.wrapping_add(DELETIONS))?;
        cpu.edx = read(cpu, mem, pc + 0x0f, view.wrapping_add(UPDATES))?;
        let deletions = cpu.eax as i32;
        let updates = cpu.edx as i32;
        // These byte registers are visible if the creation-count read faults.
        let prefix = u8::from(deletions != 0) | u8::from(updates != 0);
        set_low8(&mut cpu.edx, u32::from(updates != 0));
        set_al(cpu, prefix);
        test8(cpu, prefix);

        cpu.edx = read(cpu, mem, pc + 0x21, view.wrapping_add(CREATIONS))?;
        let creations = cpu.edx as i32;
        set_low8(&mut cpu.ecx, u32::from(creations != 0));
        Ok::<_, GuestFault>(PendingEntities {
            creations,
            updates,
            deletions,
        })
    })?;
    let result = u8::from(pending);
    set_al(cpu, result);
    test8(cpu, result);
    ret(cpu, mem, pc + 0x2e, 0)
}

pub(super) fn entity_view_set_dirty(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let slot = cpu.ecx & ENTITY_SLOT_MASK;
    cpu.ecx = slot;
    logic_flags(cpu, slot);
    cpu.eax = slot * (ENTITY_ROW_SIZE / 4);
    let view = cpu.edx;
    let row = view.wrapping_add(VIEW_ROWS + slot * ENTITY_ROW_SIZE);
    let fields = cpu.esi;
    let mut view = DirtyViewAbi {
        cpu,
        mem,
        pc,
        view,
        row,
        slot,
        return_pc: pc + 0x48,
    };
    set_entity_dirty(&mut view, fields)?;
    ret(view.cpu, view.mem, view.return_pc, 0)
}

struct DirtyViewAbi<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    pc: u32,
    view: u32,
    row: u32,
    slot: u32,
    return_pc: u32,
}

impl EntityDirtyView for DirtyViewAbi<'_> {
    type Error = GuestFault;

    fn row_state(&mut self) -> Result<u16, GuestFault> {
        let state = word(self.cpu, self.mem, self.pc + 9, self.row.wrapping_add(8))?;
        sub_flags(self.cpu, u32::from(state), u32::from(LIVE_ENTITY_STATE), 16);
        self.cpu.eax = self.row;
        Ok(state)
    }

    fn live_work(&mut self) -> Result<LiveEntityWork, GuestFault> {
        let Self {
            cpu,
            mem,
            pc,
            view,
            row,
            slot,
            ..
        } = self;
        let pc = *pc;
        let (saved_bx, saved_di) = (cpu.ebx, cpu.edi);
        push_at(cpu, mem, pc + 0x15, saved_bx)?;
        push_at(cpu, mem, pc + 0x16, saved_di)?;
        cpu.edi = read(cpu, mem, pc + 0x17, view.wrapping_add(0x14))?;
        let deletion_mask = cpu
            .edi
            .wrapping_add(ENTITY_TABLE_ROWS + 2 + *slot * ENTITY_TABLE_ROW_SIZE);
        cpu.edi = u32::from(word(cpu, mem, pc + 0x1a, deletion_mask)?);
        cpu.ecx = read(cpu, mem, pc + 0x1f, view.wrapping_add(0x0c))?;
        let shift = cpu.ecx & 31;
        cpu.ebx = match shift {
            0 => 1,
            1 => crate::behavior_math::cpu::shl1(cpu, 1),
            _ => crate::behavior_math::cpu::shl(cpu, 1, shift),
        };
        cpu.ecx = read(cpu, mem, pc + 0x29, row.wrapping_add(4))?;
        let deletion = cpu.ebx & cpu.edi;
        logic_flags(cpu, deletion);
        Ok(LiveEntityWork {
            deleting: deletion != 0,
            dirty_fields: cpu.ecx,
        })
    }

    fn pending_update_fields(&mut self, work: LiveEntityWork) -> u32 {
        logic_flags(self.cpu, work.dirty_fields);
        work.dirty_fields
    }

    fn pending_update_count(&mut self) -> Result<u32, GuestFault> {
        read(
            self.cpu,
            self.mem,
            self.pc + 0x34,
            self.view.wrapping_add(UPDATES),
        )
    }

    fn set_pending_update_count(&mut self, previous: u32, count: u32) -> Result<(), GuestFault> {
        inc_flags(self.cpu, previous);
        write(
            self.cpu,
            self.mem,
            self.pc + 0x34,
            self.view.wrapping_add(UPDATES),
            count,
        )
    }

    fn live_dirty_fields(&mut self) -> Result<u32, GuestFault> {
        self.cpu.ecx = read(self.cpu, self.mem, self.pc + 0x3a, self.row.wrapping_add(4))?;
        Ok(self.cpu.ecx)
    }

    fn inactive_dirty_fields(&mut self) -> Result<u32, GuestFault> {
        read(self.cpu, self.mem, self.pc + 0x45, self.row.wrapping_add(4))
    }

    fn set_live_dirty_fields(&mut self, fields: u32) -> Result<(), GuestFault> {
        self.cpu.ecx = fields;
        logic_flags(self.cpu, fields);
        self.cpu.edi = pop_at(self.cpu, self.mem, self.pc + 0x3f)?;
        write(
            self.cpu,
            self.mem,
            self.pc + 0x40,
            self.row.wrapping_add(4),
            fields,
        )?;
        self.cpu.ebx = pop_at(self.cpu, self.mem, self.pc + 0x43)?;
        self.return_pc = self.pc + 0x44;
        Ok(())
    }

    fn set_inactive_dirty_fields(&mut self, fields: u32) -> Result<(), GuestFault> {
        logic_flags(self.cpu, fields);
        write(
            self.cpu,
            self.mem,
            self.pc + 0x45,
            self.row.wrapping_add(4),
            fields,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const TELEMETRY: u32 = 0x979f0;
    const SPACE: u32 = 0x97a70;
    const REQUEST_ORDER: u32 = 0x97a80;
    const DIRTY: u32 = 0x980d0;
    const PENDING: u32 = 0x98120;

    const BASE: u32 = 0x60_0000;
    const LEN: usize = 0x1_0000;
    const END: u32 = BASE + LEN as u32;
    const SP: u32 = END - 0x100;

    fn site(entry: u32) -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == entry)
            .expect("registered replication leaf")
    }

    fn normal(entry: u32, cases: u32, world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        compare(
            std::slice::from_ref(site(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, LEN)],
                sp: SP,
                cases,
                world,
                answer: |_, _, _| unreachable!("replication leaf has no calls"),
            },
        );
    }

    fn fault(entry: u32, setup: impl FnOnce(&mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        let mut bytes = vec![0xa5; LEN];
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            eax: 0x1234_5678,
            ecx: BASE,
            edx: 0x89ab_cdef,
            ebx: 0x7654_3210,
            esi: 0x1357_2468,
            edi: 0xfedc_ba98,
            ebp: SP + 0x20,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        cpu.x87.tag = 0xffff;
        setup(&mut cpu, &mut |at, value| {
            let at = (at - BASE) as usize;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        });
        compare_leaf_faults(site(entry), BASE, &bytes, &[cpu]);
    }

    fn telemetry_world(cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32), manager: u32, slot: u32) {
        cpu.eax = BASE + 0x100;
        cpu.esi = 0xd000_0000 | slot;
        put(cpu.eax + 4, BASE + 0x200);
        put(BASE + 0x208, manager);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn deletion_telemetry() {
        normal(TELEMETRY, 12, |_, k, cpu, put| {
            let manager = BASE + 0x400;
            let table = BASE + 0x6000;
            let slot = if k < 6 { 0 } else { ENTITY_SLOT_MASK };
            telemetry_world(cpu, put, manager, slot);
            put(SP, HARNESS_EXIT);
            let id = if k % 6 == 5 {
                cpu.esi ^ 0x1000_0000
            } else {
                cpu.esi
            };
            put(manager + 0x54 + slot * ENTITY_ROW_SIZE, id);
            put(manager + 0x44, if k % 6 == 5 { END } else { table });
            put(
                table + ENTITY_TABLE_ROWS + slot * ENTITY_TABLE_ROW_SIZE,
                [0, 2, 4, 6, 0xff, 0][k as usize % 6],
            );
        });

        fault(TELEMETRY, |cpu, _| cpu.eax = END - 4);
        fault(TELEMETRY, |cpu, put| {
            cpu.eax = BASE;
            put(BASE + 4, END - 8);
        });
        // The spills precede the first row read.
        for sp in [BASE, BASE + 4] {
            fault(TELEMETRY, |cpu, put| {
                telemetry_world(cpu, put, BASE + 0x400, 0);
                cpu.esp = sp;
            });
        }
        fault(TELEMETRY, |cpu, put| {
            telemetry_world(cpu, put, END - 0x54, 0)
        });
        fault(TELEMETRY, |cpu, put| {
            let manager = BASE - 0x48;
            telemetry_world(cpu, put, manager, 0);
            put(manager + 0x54, cpu.esi);
        });
        fault(TELEMETRY, |cpu, put| {
            let manager = BASE + 0x400;
            telemetry_world(cpu, put, manager, ENTITY_SLOT_MASK);
            put(manager + 0x54 + ENTITY_SLOT_MASK * ENTITY_ROW_SIZE, cpu.esi);
            put(
                manager + 0x44,
                END - ENTITY_TABLE_ROWS - ENTITY_SLOT_MASK * ENTITY_TABLE_ROW_SIZE,
            );
        });
        fault(TELEMETRY, |cpu, put| {
            let manager = BASE + 0x400;
            telemetry_world(cpu, put, manager, 0);
            put(manager + 0x54, cpu.esi);
            put(manager + 0x44, BASE + 0x6000);
            put(BASE + 0x6000 + ENTITY_TABLE_ROWS, 6);
            cpu.esp = END;
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn scheduler_space() {
        normal(SPACE, 4, |_, k, cpu, put| {
            cpu.ecx = BASE + 0x100;
            put(cpu.ecx + 0x24, [0, 36, 0x8000_0000, u32::MAX][k as usize]);
            put(SP, HARNESS_EXIT);
        });
        fault(SPACE, |cpu, _| cpu.ecx = END - 0x24);
        fault(SPACE, |cpu, _| cpu.esp = END);
    }

    const PRIORITIES: [(u32, u32); 11] = [
        (0x3f80_0000, 0x4000_0000), // increasing
        (0x4000_0000, 0x3f80_0000), // decreasing
        (0x4000_0000, 0x4000_0000), // tie
        (0, 0x8000_0000),           // signed zero
        (0x7f80_0000, 0x7f80_0000), // infinity minus itself
        (0x7fc0_0001, 0x3f80_0000), // quiet NaN
        (0x3f80_0000, 0x7f80_0001), // signalling NaN
        (0x8000_0001, 1),           // denormal inputs
        (0x0080_0000, 0x0080_0001), // denormal result
        (0xff7f_ffff, 0x7f7f_ffff), // positive overflow
        (0x7f7f_ffff, 1),           // negative rounding
    ];

    fn requests(sp: u32, put: &mut dyn FnMut(u32, u32), first: u32, second: u32) {
        put(sp + 4, BASE + 0x100);
        put(sp + 8, BASE + 0x200);
        put(BASE + 0x104, first);
        put(BASE + 0x204, second);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn request_comparison() {
        normal(
            REQUEST_ORDER,
            PRIORITIES.len() as u32 * 16,
            |_, k, cpu, put| {
                let (first, second) = PRIORITIES[k as usize / 16];
                cpu.mxcsr = 0x1f80 | ((k & 3) << 13) | ((k & 4) << 4) | ((k & 8) << 12);
                put(SP, HARNESS_EXIT);
                requests(SP, put, first, second);
            },
        );
        fault(REQUEST_ORDER, |cpu, _| cpu.esp = END - 8);
        fault(REQUEST_ORDER, |cpu, _| cpu.esp = BASE - 8);
        fault(REQUEST_ORDER, |_, put| {
            requests(SP, put, 0, 0);
            put(SP + 8, END - 4);
        });
        fault(REQUEST_ORDER, |_, put| {
            requests(SP, put, 0, 7);
            put(SP + 4, END - 4);
        });
        for (first, second) in PRIORITIES[..3].iter().copied() {
            fault(REQUEST_ORDER, |cpu, put| {
                cpu.esp = BASE - 4;
                requests(cpu.esp, put, first, second);
            });
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn view_pending_entities() {
        normal(PENDING, 24, |_, k, cpu, put| {
            cpu.eax = 0xdead_beef;
            cpu.edx = 0xa5a5_a5ff;
            cpu.ecx = if k < 8 { END - 0x100 } else { BASE + 0x100 };
            put(SP, HARNESS_EXIT);
            put(
                cpu.ecx + 9,
                if k < 8 {
                    0
                } else if k < 16 {
                    1
                } else {
                    0x80
                },
            );
            if k >= 8 {
                put(cpu.ecx + CREATIONS, (k & 1) << 31);
                put(cpu.ecx + UPDATES, (k & 2) << 10);
                put(cpu.ecx + DELETIONS, (k & 4) << 20);
            }
        });
        fault(PENDING, |cpu, _| cpu.ecx = END - 9);
        fault(PENDING, |cpu, put| {
            cpu.ecx = END - DELETIONS;
            put(cpu.ecx + 9, 0x80);
        });
        // A single mapped interval which contains both the enable byte
        // and the deletion count necessarily contains the two lower counts.
        for enabled in [0, 0x80] {
            fault(PENDING, |cpu, put| {
                cpu.esp = END;
                put(cpu.ecx + 9, enabled);
                put(cpu.ecx + CREATIONS, u32::MAX);
                put(cpu.ecx + UPDATES, 0x1234);
                put(cpu.ecx + DELETIONS, 0);
            });
        }
    }

    fn dirty_world(cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32), state: u32) {
        cpu.edx = BASE + 0x100;
        cpu.ecx = 0xc800_0000;
        cpu.esi = 0x44;
        put(cpu.edx + VIEW_ROWS + 8, state);
        put(cpu.edx + VIEW_ROWS + 4, 0);
        put(cpu.edx + 0x0c, 5);
        put(cpu.edx + 0x14, BASE + 0x6000);
        put(BASE + 0x6000 + ENTITY_TABLE_ROWS, 0);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn dirty_entity_view_rows() {
        normal(DIRTY, 64, |_, k, cpu, put| {
            let state = [0, 1, 2, 3, 4, 0xffff, 3, 3][k as usize % 8];
            let variant = k / 8;
            let slot = if variant & 1 == 0 {
                0
            } else {
                ENTITY_SLOT_MASK
            };
            dirty_world(cpu, put, state);
            cpu.ecx |= slot;
            cpu.esi = if k & 1 == 0 { 0 } else { 0x8000_0044 };
            let row = cpu.edx + VIEW_ROWS + slot * ENTITY_ROW_SIZE;
            put(row + 8, state);
            put(row + 4, if variant & 2 == 0 { 0 } else { 0x400 });
            let machine = [0, 1, 5, 35][(variant & 3) as usize];
            put(cpu.edx + 0x0c, machine);
            let deleting = if variant & 4 != 0 {
                (1u32 << (machine & 31)) << 16
            } else {
                0
            };
            put(
                BASE + 0x6000 + ENTITY_TABLE_ROWS + slot * ENTITY_TABLE_ROW_SIZE,
                deleting,
            );
            put(cpu.edx + UPDATES, u32::MAX);
            put(SP, HARNESS_EXIT);
        });
        fault(DIRTY, |cpu, _| {
            cpu.ecx = 0;
            cpu.edx = END - VIEW_ROWS - 8;
        });
        for sp in [BASE, BASE + 4] {
            fault(DIRTY, |cpu, put| {
                dirty_world(cpu, put, 3);
                cpu.esp = sp;
            });
        }
        fault(DIRTY, |cpu, put| {
            cpu.ecx = 0;
            cpu.edx = BASE - 0x18;
            put(cpu.edx + VIEW_ROWS + 8, 3);
        });
        fault(DIRTY, |cpu, put| {
            dirty_world(cpu, put, 3);
            put(cpu.edx + 0x14, END - ENTITY_TABLE_ROWS - 2);
        });
        fault(DIRTY, |cpu, put| {
            cpu.ecx = 0;
            cpu.edx = BASE - 0x10;
            put(cpu.edx + VIEW_ROWS + 8, 3);
            put(cpu.edx + 0x14, BASE + 0x6000);
            put(BASE + 0x6000 + ENTITY_TABLE_ROWS, 0);
        });
        fault(DIRTY, |cpu, put| {
            cpu.ecx = 0;
            cpu.edx = END - UPDATES;
            put(cpu.edx + VIEW_ROWS + 8, 3);
            put(cpu.edx + VIEW_ROWS + 4, 0);
            put(cpu.edx + 0x14, BASE + 0x6000);
            put(cpu.edx + 0x0c, 0);
            put(BASE + 0x6000 + ENTITY_TABLE_ROWS, 0);
        });
        fault(DIRTY, |cpu, put| {
            cpu.ecx = 0;
            cpu.edx = BASE - VIEW_ROWS - 8;
            put(BASE, 1);
        });
        for state in [0, 3] {
            fault(DIRTY, |cpu, put| {
                dirty_world(cpu, put, state);
                cpu.esp = END;
            });
        }
    }
}
