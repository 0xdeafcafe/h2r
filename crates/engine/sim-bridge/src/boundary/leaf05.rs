//! ABI for the online task table. The shared datum operations choose which
//! slots to inspect and validate salted handles. Keep the registers at each
//! read, including the ones observable only on a fault.
use std::cell::{Cell, RefCell};

use guest_callback::site::{
    add_flags, imul, inc_flags, logic_flags, pop_at, push_at, read, ret, stack, sub_flags, word,
};
use guest_layout::{
    DatumHandle, GuestMemory, MemFault,
    datum::{DatumArray, layout},
};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_net::online_tasks::{self, Controller, TaskKind, TaskTable};

const TASKS: u32 = 0x004c_f78c;
const FIND: u32 = 0x6b800;

pub(super) fn online_task_get_type(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    c.ecx = read(c, m, pc, TASKS)?;
    c.edx = read(c, m, pc + 6, c.ecx.wrapping_add(layout::DATA))?;
    let slot = DatumHandle(c.eax).index();
    logic_flags(c, u32::from(slot));
    let kind = online_tasks::task_kind(slot, |offset| {
        c.eax = offset;
        read(c, m, pc + 17, c.edx.wrapping_add(offset * 4 + 4)).map(TaskKind)
    })?;
    c.eax = kind.0;
    ret(c, m, pc + 21, 0)
}

/// DatumArray reads through &dyn GuestMemory. Retain the runtime's precise
/// fault reason and expose each read to the ABI without rereading a field.
/// The ordinal distinguishes a bitmap word even if it aliases the header.
struct DatumReads<F> {
    load: RefCell<F>,
    ordinal: Cell<u32>,
    fault: Cell<Option<GuestFault>>,
}

impl<F: FnMut(u32, u32) -> Result<u32, GuestFault>> GuestMemory for DatumReads<F> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let n = self.ordinal.get();
        let value = (self.load.borrow_mut())(n, addr).map_err(|fault| {
            let error = MemFault {
                addr: fault.addr,
                len: fault.len as u32,
                write: false,
            };
            self.fault.set(Some(fault));
            error
        })?;
        buf.copy_from_slice(&value.to_le_bytes()[..buf.len()]);
        self.ordinal.set(n + 1);
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        Err(MemFault {
            addr,
            len: data.len() as u32,
            write: true,
        })
    }
}

fn datum_reads<T>(
    load: impl FnMut(u32, u32) -> Result<u32, GuestFault>,
    operation: impl FnOnce(&dyn GuestMemory) -> Result<T, MemFault>,
) -> Result<T, GuestFault> {
    let reads = DatumReads {
        load: RefCell::new(load),
        ordinal: Cell::new(0),
        fault: Cell::new(None),
    };
    operation(&reads).map_err(|_| reads.fault.take().expect("datum read fault"))
}

pub(super) fn online_task_try_and_get(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    push_at(c, m, pc, c.edi)?;
    c.edi = c.eax;
    c.eax = 0;
    let handle = DatumHandle(c.edi);
    sub_flags(c, c.edi, DatumHandle::NONE.raw(), 32);
    if !handle.is_none() {
        push_at(c, m, 0x6b91a, c.esi)?;
        c.esi = read(c, m, 0x6b91b, TASKS)?;
        let array = DatumArray::at(c.esi);
        let record = datum_reads(
            |n, addr| match n {
                0 => {
                    let limit = read(c, m, 0x6b921, addr)?;
                    c.ecx = limit;
                    c.edx = u32::from(handle.index());
                    sub_flags(c, c.edx, limit, 32);
                    Ok(limit)
                }
                1 => {
                    let stride = read(c, m, 0x6b930, addr)?;
                    c.ecx = imul(c, stride, c.edx);
                    Ok(stride)
                }
                2 => {
                    let data = read(c, m, 0x6b936, addr)?;
                    add_flags(c, c.ecx, data);
                    Ok(data)
                }
                3 => {
                    c.ecx = addr;
                    let salt = word(c, m, 0x6b939, addr)?;
                    c.edx = salt as i16 as u32;
                    if salt == 0 {
                        logic_flags(c, 0);
                    } else {
                        c.edi = handle.salt() as i16 as u32;
                        sub_flags(c, c.edx, c.edi, 32);
                    }
                    Ok(u32::from(salt))
                }
                _ => unreachable!(),
            },
            |memory| array.try_get(memory, handle),
        )?;
        c.eax = record.unwrap_or_default();
        c.esi = pop_at(c, m, 0x6b94d)?;
    }
    c.edi = pop_at(c, m, 0x6b94e)?;
    ret(c, m, 0x6b94f, 0)
}

struct Scan<'a> {
    c: &'a mut CpuAbi,
    m: &'a Guest,
    entry: u32,
    row: u32,
    trailing_gap: bool,
}

// The inline ABI refreshes the high-water register after each hole.
// The shared iterator holds the same bound over this immutable memory.
fn after_gap(c: &mut CpuAbi, m: &Guest, entry: u32) -> Result<(), GuestFault> {
    logic_flags(c, 0);
    let limit = read(c, m, entry + 0x36, c.edi.wrapping_add(layout::HIGH_WATER))?;
    if entry == FIND {
        c.eax = limit;
    } else {
        c.ecx = limit;
    }
    c.edx += 1;
    sub_flags(c, c.edx, limit, 32);
    Ok(())
}

impl TaskTable for Scan<'_> {
    type Error = GuestFault;
    type Handle = DatumHandle;

    fn next_index(&mut self, start: i32) -> Result<Option<i32>, GuestFault> {
        let (c, m, entry) = (&mut *self.c, self.m, self.entry);
        let array = DatumArray::at(c.edi);
        inc_flags(c, c.edx);
        c.edx = start as u32;
        let mut scanned = false;
        let index = datum_reads(
            |n, addr| match n {
                0 => {
                    let limit = read(c, m, entry + 0x13, addr)?;
                    sub_flags(c, c.edx, limit, 32);
                    Ok(limit)
                }
                1 => {
                    c.esi = read(c, m, entry + 0x18, addr)?;
                    Ok(c.esi)
                }
                _ => {
                    if scanned {
                        after_gap(c, m, entry)?;
                    }
                    scanned = true;
                    // Only materialize the shift results for a possible load
                    // fault. DatumArray::next_index owns the occupancy test.
                    let mask = 1u32.wrapping_shl(c.edx);
                    if entry == FIND {
                        c.eax = mask;
                    } else {
                        c.ebp = mask;
                    }
                    c.ecx = c.edx >> 5;
                    logic_flags(c, c.ecx);
                    c.eflags |= (c.edx >> 4) & 1;
                    c.eflags_defined &= !0x800;
                    read(c, m, entry + 0x31, addr)
                }
            },
            |memory| array.next_index(memory, start),
        )?;
        self.trailing_gap = scanned && index.is_none();
        if self.trailing_gap {
            after_gap(c, m, entry)?;
        }
        Ok(index)
    }

    fn select(&mut self, index: i32) -> Result<bool, GuestFault> {
        let (c, m) = (&mut *self.c, self.m);
        let array = DatumArray::at(c.edi);
        let at = if self.entry == FIND { 0x6b84c } else { 0x6b8d9 };
        sub_flags(c, index as u32, u32::MAX, 32);
        self.row = datum_reads(
            |n, addr| {
                if n == 0 {
                    c.ecx = read(c, m, at, addr)?;
                    Ok(c.ecx)
                } else {
                    c.esi = read(c, m, at + 3, addr)?;
                    Ok(c.esi)
                }
            },
            |memory| array.element_addr(memory, index),
        )?;
        c.ecx = imul(c, c.ecx, index as u32);
        if self.entry != FIND {
            add_flags(c, c.ecx, c.esi);
            c.ecx = self.row;
        }
        Ok(self.row != 0)
    }

    fn requested_kind(&mut self) -> Result<TaskKind, GuestFault> {
        let c = &mut *self.c;
        if self.entry == FIND {
            Ok(TaskKind(c.ebp))
        } else {
            c.esi = stack(c, self.m, 0x6b8e6, 16)?;
            Ok(TaskKind(c.esi))
        }
    }

    fn kind(&mut self) -> Result<TaskKind, GuestFault> {
        let c = &mut *self.c;
        let addr = self.row.wrapping_add(4);
        if self.entry == FIND {
            c.eax = read(c, self.m, 0x6b855, addr)?;
            add_flags(c, c.ecx, c.esi);
            c.ecx = self.row;
            Ok(TaskKind(c.eax))
        } else {
            let kind = read(c, self.m, 0x6b8ea, addr)?;
            sub_flags(c, kind, c.esi, 32);
            Ok(TaskKind(kind))
        }
    }

    fn handle(&mut self, index: i32) -> Result<DatumHandle, GuestFault> {
        let c = &mut *self.c;
        let salt = word(c, self.m, 0x6b85b, self.row)?;
        let handle = DatumHandle::new(salt, index as u32);
        c.esi = handle.raw();
        sub_flags(c, c.eax, c.ebp, 32);
        Ok(handle)
    }

    fn controller(&mut self) -> Result<Controller, GuestFault> {
        let c = &mut *self.c;
        let at = if self.entry == FIND { 0x6b867 } else { 0x6b8ef };
        let actual = read(c, self.m, at, self.row.wrapping_add(8))?;
        sub_flags(c, c.ebx, Controller::ANY_BYTE.0, 32);
        Ok(Controller(actual))
    }
}

fn scan<'a>(entry: u32, c: &'a mut CpuAbi, m: &'a mut Guest) -> Result<Scan<'a>, GuestFault> {
    push_at(c, m, entry, c.ebp)?;
    let saves = if entry == FIND {
        c.ebp = stack(c, m, entry + 1, 8)?;
        entry + 5
    } else {
        entry + 1
    };
    push_at(c, m, saves, c.esi)?;
    push_at(c, m, saves + 1, c.edi)?;
    c.edi = read(c, m, saves + 2, TASKS)?;
    if entry != FIND {
        c.eax = 0;
    }
    c.edx = u32::MAX;
    logic_flags(c, c.edx);
    Ok(Scan {
        c,
        m,
        entry,
        row: 0,
        trailing_gap: false,
    })
}

pub(super) fn online_task_find_by_type_and_controller(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    let controller = Controller(c.ebx);
    let id = online_tasks::find(&mut scan(pc, c, m)?, controller)?;
    let end = if let Some(handle) = id {
        sub_flags(c, c.ebx, c.ebx, 32);
        c.edi = pop_at(c, m, 0x6b879)?;
        c.eax = handle.raw();
        c.esi = pop_at(c, m, 0x6b87c)?;
        0x6b87d
    } else {
        c.edi = pop_at(c, m, 0x6b83e)?;
        c.esi = pop_at(c, m, 0x6b83f)?;
        c.eax = DatumHandle::NONE.raw();
        logic_flags(c, c.eax);
        0x6b843
    };
    c.ebp = pop_at(c, m, end)?;
    ret(c, m, end + 1, 4)
}

pub(super) fn online_task_count_by_type_and_controller(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> guest_callback::Result {
    let controller = Controller(c.ebx);
    let mut tasks = scan(pc, c, m)?;
    let count = online_tasks::count(&mut tasks, controller)?;
    let end = if tasks.trailing_gap { 0x6b8ce } else { 0x6b906 };
    c.eax = count;
    if count != 0 {
        sub_flags(c, c.ebx, c.ebx, 32);
    }
    c.edi = pop_at(c, m, end)?;
    c.esi = pop_at(c, m, end + 1)?;
    c.ebp = pop_at(c, m, end + 2)?;
    ret(c, m, end + 3, 4)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::{FIND, TASKS};
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use guest_layout::datum::layout::{BITMAP, DATA, ELEMENT_SIZE as STRIDE, HIGH_WATER as LIMIT};
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const KIND: u32 = 0x6b7e0;
    const COUNT: u32 = 0x6b890;
    const RESOLVE: u32 = 0x6b910;
    const POOL: u32 = 0x600000;
    const ROWS: u32 = POOL + 0x100;
    const SP: u32 = POOL + 0xf00;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn world(entry: u32, case: u32, c: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(SP, HARNESS_EXIT);
        put(SP + 4, 17);
        put(TASKS, POOL);
        put(POOL + STRIDE, if case == 8 { 24 } else { 20 });
        put(POOL + DATA, ROWS);
        put(POOL + LIMIT, 34);
        put(POOL + BITMAP, POOL + 0x80);
        if entry == KIND {
            c.eax = [0, 0xabcd_0001, 0xffff_0021, 0x8000_0000][case as usize];
            put(ROWS + 4, 0x8000_0017);
            put(ROWS + 24, 0xffff_ffff);
            put(ROWS + 33 * 20 + 4, 16);
        } else if entry == RESOLVE {
            c.eax = [
                u32::MAX,
                34,
                35,
                1,
                0x34_0001,
                0xffff_0001,
                0x8000_0001,
                1,
                0x8000_0001,
            ][case as usize];
            put(
                ROWS + 20,
                match case {
                    3 => 0xaaaa_0000,
                    4 => 0x1111_0034,
                    5 => 0x1111_ffff,
                    _ => 0x1111_8000,
                },
            );
            put(ROWS + 24, 0xcccc_8000);
            if case == 7 {
                put(POOL + LIMIT, u32::MAX);
            }
        } else {
            c.ebx = match case {
                4 => u32::MAX,
                5 => 255,
                6 => 7,
                _ => 2,
            };
            let stride = if case == 8 { 24 } else { 20 };
            put(POOL + 0x80, if case == 1 { 0 } else { 0b1101 });
            put(POOL + 0x84, if case == 1 { 0 } else { 2 });
            for index in [0, 2, 3, 33] {
                let row = ROWS + index * stride;
                put(row, 0xdead_8000 + index);
                put(row + 4, if index == 0 { 33 } else { 17 });
                put(row + 8, if index == 2 { 3 } else { 2 });
            }
            match case {
                0 => put(POOL + LIMIT, 0),
                2 => put(POOL + LIMIT, 3),
                3 => put(POOL + 0x80, 5),
                7 => put(POOL + LIMIT, u32::MAX),
                9 => put(ROWS + 3 * stride, 0),
                10 if entry == COUNT => put(POOL + DATA, 0),
                _ => {}
            }
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_task_queries() {
        for (entry, cases) in [(KIND, 4), (RESOLVE, 9), (FIND, 10), (COUNT, 11)] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[],
                Fixture {
                    virtuals: &[],
                    regions: &[(TASKS, 4), (POOL, 0x1000)],
                    sp: SP,
                    cases,
                    world,
                    answer: |_, _, _| unreachable!(),
                },
            );
        }
    }

    const BASE: u32 = 0x4cf000;
    const END: u32 = BASE + 0x2000;
    const TABLE: u32 = BASE + 0x100;
    const BITS: u32 = BASE + 0x200;
    const ROW: u32 = BASE + 0x300;
    const STACK: u32 = BASE + 0x1100;

    fn fault(entry: u32, sp: u32, pool: u32, bits: u32, row: u32, mask: u32, limit: u32) {
        let mut bytes = vec![0; (END - BASE) as usize];
        for (addr, value) in [
            (TASKS, pool),
            (pool + LIMIT, limit),
            (pool + STRIDE, 20),
            (pool + BITMAP, bits),
            (pool + DATA, row),
            (bits, mask),
            (row, 0x8000),
            (row + 4, 17),
            (row + 8, 2),
            (sp + 4, 17),
        ] {
            if (BASE..=END - 4).contains(&addr) {
                let offset = (addr - BASE) as usize;
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let cpu = CpuAbi {
            eip: entry,
            esp: sp,
            eax: 0x8000_0000,
            ebx: 2,
            ecx: 3,
            edx: 4,
            edi: 5,
            esi: 6,
            ebp: 7,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        compare_leaf_faults(site(entry), BASE, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_task_read_faults() {
        for entry in [KIND, RESOLVE, FIND, COUNT] {
            // Missing pool global with a readable argument and stack.
            let cpu = CpuAbi {
                eip: entry,
                esp: STACK,
                eax: 0x8000_0000,
                ..CpuAbi::default()
            };
            compare_leaf_faults(site(entry), BASE + 0x1000, &[0; 0x1000], &[cpu]);
            // Pool fields, then the record itself.
            if entry == KIND || entry == RESOLVE {
                fault(entry, STACK, END - DATA, BITS, ROW, 1, 1);
            }
            fault(entry, STACK, TABLE, BITS, END, 1, 1);
            if entry != KIND {
                fault(entry, STACK, END, BITS, ROW, 1, 1);
                fault(entry, STACK, BASE - LIMIT, BITS, ROW, 1, 1);
            }
            if entry != FIND {
                fault(entry, END, TABLE, BITS, ROW, 0, 0);
            }
        }
        fault(RESOLVE, END, TABLE, BITS, ROW, 1, 1);
        // In a single mapped interval, the searches have already read LIMIT
        // and BITMAP before DATA (between them) or a second LIMIT. FIND also
        // reads both sides of the return word before it can return.
        for entry in [FIND, COUNT] {
            fault(entry, END - 4, TABLE, BITS, ROW, 1, 1);
            fault(entry, STACK, END - BITMAP, BITS, ROW, 1, 1);
            fault(entry, STACK, TABLE, END, ROW, 1, 1);
            fault(entry, STACK, TABLE, END - 4, ROW, 0, 33);
            fault(entry, STACK, TABLE, BITS, END - 8, 1, 1);
            // Each saved register can fault on its initial push. Successful
            // pushes make the corresponding pops readable in flat RAM.
            for saved in 0..3 {
                fault(entry, BASE + saved * 4, TABLE, BITS, ROW, 1, 1);
            }
        }
        // The kind at row + 4 is readable while the generation is not.
        fault(FIND, STACK, TABLE, BITS, BASE - 4, 1, 1);
        fault(COUNT, END, TABLE, BITS, ROW, 0, 1);
        // Null row: the return faults, not the deferred kind argument.
        fault(COUNT, END, TABLE, BITS, 0, 1, 1);
        fault(RESOLVE, BASE, TABLE, BITS, ROW, 1, 1);
        fault(RESOLVE, BASE + 4, TABLE, BITS, ROW, 1, 1);
    }
}
