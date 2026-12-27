use guest_callback::site::{
    Run, add_flags, dec, imul, logic_flags, pop_at, push_at, read, ret, sub_flags, write,
};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_havok::layout;
use sim_havok::overflow_pool_statistics::{
    self, Count, DirectoryEntry, DirectoryScan, PoolKind, Report, Reported,
    Statistic as OverflowField,
};
use sim_havok::runtime_pool_statistics::{self, Counter, Product, Statistic, Statistics, Sum};

const _: Run = runtime_pool_synopsis;
pub(super) fn runtime_pool_synopsis(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let pool = cpu.ecx;
    let mut access = ClassStatistics { cpu, mem, pool };
    runtime_pool_statistics::synopsis(&mut access)?;
    let ClassStatistics { cpu, mem, .. } = access;
    cpu.edi = pop_at(cpu, mem, 0x22caf0)?;
    cpu.esi = pop_at(cpu, mem, 0x22caf1)?;
    cpu.ebp = pop_at(cpu, mem, 0x22caf2)?;
    cpu.ebx = pop_at(cpu, mem, 0x22caf3)?;
    ret(cpu, mem, 0x22caf4, 4)
}

struct ClassStatistics<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    pool: u32,
}

impl ClassStatistics<'_> {
    fn pool_word(&mut self, pc: u32, offset: u32) -> Result<u32, GuestFault> {
        read(self.cpu, self.mem, pc, self.pool.wrapping_add(offset))
    }

    fn emit(&mut self, pc: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
        let address = self.cpu.edi.wrapping_add(offset);
        write(self.cpu, self.mem, pc, address, value)
    }
}

impl Statistics for ClassStatistics<'_> {
    type Error = GuestFault;

    fn read(&mut self, source: Counter) -> Result<u32, GuestFault> {
        match source {
            Counter::FirstCopied => {
                let value = self.pool_word(0x22ca70, layout::CLASS_PAGES_CARVED + 8)?;
                let cpu = &mut *self.cpu;
                cpu.eax = value;
                let (ebx, ebp, esi, edi) = (cpu.ebx, cpu.ebp, cpu.esi, cpu.edi);
                push_at(cpu, self.mem, 0x22ca76, ebx)?;
                push_at(cpu, self.mem, 0x22ca77, ebp)?;
                push_at(cpu, self.mem, 0x22ca78, esi)?;
                push_at(cpu, self.mem, 0x22ca79, edi)?;
                cpu.edi = guest_callback::site::stack(cpu, self.mem, 0x22ca7a, 20)?;
                Ok(value)
            }
            Counter::SecondCopied => {
                let value = self.pool_word(0x22ca81, layout::CLASS_PAGES_CARVED + 12)?;
                self.cpu.edx = value;
                Ok(value)
            }
            Counter::ClassAllocations(class) => {
                let lane = (class - 1) as usize % 4;
                let pc = [0x22caa0, 0x22caaa, 0x22cab6, 0x22cac2][lane];
                let value = self.pool_word(pc, layout::CLASS_ALLOCATIONS + 4 * class)?;
                if lane == 0 {
                    self.cpu.ebx = value;
                } else {
                    self.cpu.ebp = value;
                }
                Ok(value)
            }
            Counter::ClassBytes(class) => {
                let pc = [0x22caa6, 0x22cab0, 0x22cabc, 0x22cac8][(class - 1) as usize % 4];
                self.pool_word(pc, layout::CLASS_SIZES + 4 * class)
            }
            Counter::PageBytes => {
                let value = self.pool_word(0x22cad6, layout::CLASS_PAGE_BYTES_AT)?;
                self.cpu.esi = value;
                Ok(value)
            }
            Counter::PageOverhead => {
                let value = self.pool_word(0x22cadc, layout::CLASS_PAGE_BYTES_AT + 4)?;
                self.cpu.eax = value;
                Ok(value)
            }
            Counter::CarvedPages => self.pool_word(0x22cae4, layout::CLASS_PAGES_CARVED),
        }
    }

    fn write(&mut self, output: Statistic, value: u32) -> Result<(), GuestFault> {
        match output {
            Statistic::FirstCopied => self.emit(0x22ca7e, 8, value),
            Statistic::SecondCopied => {
                self.emit(0x22ca87, 12, value)?;
                self.cpu.edx = 0;
                logic_flags(self.cpu, 0);
                self.cpu.eax = self.pool.wrapping_add(0x78);
                self.cpu.esi = 4;
                Ok(())
            }
            Statistic::ReservedBytes => self.emit(0x22caeb, 0, value),
            Statistic::AllocatedBytes => self.emit(0x22caed, 4, value),
        }
    }

    fn product(&mut self, product: Product, lhs: u32, rhs: u32, bytes: u32) {
        imul(self.cpu, lhs, rhs);
        match product {
            Product::Class(class) if (class - 1) % 4 == 0 => self.cpu.ebx = bytes,
            Product::Class(_) => self.cpu.ebp = bytes,
            Product::Pages => self.cpu.eax = bytes,
        }
    }

    fn sum(&mut self, kind: Sum, lhs: u32, rhs: u32, bytes: u32) {
        add_flags(self.cpu, lhs, rhs);
        match kind {
            Sum::ClassGroup => self.cpu.ebx = bytes,
            Sum::PreviousGroups => self.cpu.ebp = bytes,
            Sum::PageStride => self.cpu.eax = bytes,
        }
    }

    fn class_group_complete(&mut self, allocated: u32) {
        let cpu = &mut *self.cpu;
        let (cursor, groups) = (cpu.eax, cpu.esi);
        add_flags(cpu, cursor, 16);
        cpu.eax = cursor.wrapping_add(16);
        cpu.esi = dec(cpu, groups);
        cpu.edx = allocated;
    }
}

const _: Run = overflow_pool_usage;
pub(super) fn overflow_pool_usage(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    run_overflow_report(cpu, mem, &PRIMARY_OVERFLOW)
}

const _: Run = second_overflow_pool_usage;
pub(super) fn second_overflow_pool_usage(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    run_overflow_report(cpu, mem, &SECONDARY_OVERFLOW)
}

struct OverflowAbi {
    kind: PoolKind,
    entry: u32,
    count_offset: u32,
    trailing_pc: u32,
    restore_pc: u32,
    ret_present: u32,
    ret_absent: u32,
    null_writes: &'static [u32],
    null_edx: fn(u32) -> u32,
}

const PRIMARY_OVERFLOW: OverflowAbi = OverflowAbi {
    kind: PoolKind::Primary,
    entry: 0x22cc30,
    count_offset: 8,
    trailing_pc: 0x22cc77,
    restore_pc: 0x22cc7e,
    ret_present: 0x22cc7f,
    ret_absent: 0x22cc8d,
    null_writes: &[0x22cc82, 0x22cc84, 0x22cc87, 0x22cc8a],
    null_edx: |_| 0,
};

const SECONDARY_OVERFLOW: OverflowAbi = OverflowAbi {
    kind: PoolKind::Secondary,
    entry: 0x22cbd0,
    count_offset: 12,
    trailing_pc: 0x22cc11,
    restore_pc: 0x22cc18,
    ret_present: 0x22cc19,
    ret_absent: 0x22cc2a,
    null_writes: &[0x22cc1c, 0x22cc1e, 0x22cc21, 0x22cc24, 0x22cc27],
    null_edx: |edx| edx,
};

fn run_overflow_report(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    abi: &OverflowAbi,
) -> guest_callback::Result {
    let (pool, output) = (cpu.eax, cpu.ecx);
    logic_flags(cpu, pool);
    let mut access = OverflowStatistics {
        cpu,
        mem,
        abi,
        pool,
        output,
    };
    let written = overflow_pool_statistics::report_usage(&mut access, abi.kind, pool != 0)?;
    let pc = match written {
        Reported::Present => abi.ret_present,
        Reported::Absent => abi.ret_absent,
    };
    ret(access.cpu, access.mem, pc, 0)
}

struct OverflowStatistics<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    abi: &'a OverflowAbi,
    pool: u32,
    output: u32,
}

impl OverflowStatistics<'_> {
    fn pool_word(&mut self, pc: u32, offset: u32) -> Result<u32, GuestFault> {
        read(self.cpu, self.mem, pc, self.pool.wrapping_add(offset))
    }

    fn emit(&mut self, pc: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
        write(
            self.cpu,
            self.mem,
            pc,
            self.output.wrapping_add(offset),
            value,
        )
    }
}

impl DirectoryScan for OverflowStatistics<'_> {
    type Error = GuestFault;

    fn entry_bytes(&mut self, entry: DirectoryEntry) -> Result<u32, GuestFault> {
        let start = self.abi.entry;
        let bytes = self.pool_word(start + 0x25, layout::DIR_BYTES)?;
        self.cpu.ebx = bytes;
        let base = self.pool_word(start + 0x28, layout::DIR_BASE)?;
        self.cpu.ebp = base;
        let offset = entry.record_offset();
        sub_flags(self.cpu, bytes, offset, 32);
        self.cpu.ebx = bytes.wrapping_sub(offset);
        let address = base
            .wrapping_add(bytes)
            .wrapping_sub(entry.size_offset_from_end());
        let value = read(self.cpu, self.mem, start + 0x2d, address)?;
        self.cpu.ebx = value;
        Ok(value)
    }

    fn total(&mut self) -> Result<u32, GuestFault> {
        read(
            self.cpu,
            self.mem,
            self.abi.entry + 0x31,
            self.output.wrapping_add(4),
        )
    }

    fn set_total(&mut self, before: u32, bytes: u32, total: u32) -> Result<(), GuestFault> {
        self.emit(self.abi.entry + 0x31, 4, total)?;
        add_flags(self.cpu, before, bytes);
        Ok(())
    }

    fn count_after(&mut self, completed: u32) -> Result<i32, GuestFault> {
        let count = self.pool_word(self.abi.entry + 0x34, layout::DIR_COUNT)?;
        self.cpu.ebx = count;
        self.cpu.edx = completed;
        self.cpu.esi = self.cpu.esi.wrapping_add(8);
        sub_flags(self.cpu, completed, count, 32);
        Ok(count as i32)
    }
}

impl Report for OverflowStatistics<'_> {
    fn read_count(&mut self, sample: Count) -> Result<u32, GuestFault> {
        let entry = self.abi.entry;
        match sample {
            Count::Initial => {
                let value = self.pool_word(entry + 0x0a, layout::DIR_COUNT)?;
                self.cpu.edx = value;
                Ok(value)
            }
            Count::Scan => {
                let value = self.pool_word(entry + 0x18, layout::DIR_COUNT)?;
                self.cpu.esi = value;
                self.cpu.edx = 0;
                logic_flags(self.cpu, value);
                Ok(value)
            }
            Count::Final => {
                let value = self.pool_word(0x22cc71, layout::DIR_COUNT)?;
                self.cpu.eax = value;
                Ok(value)
            }
        }
    }

    fn write(&mut self, field: OverflowField, value: u32) -> Result<(), GuestFault> {
        let entry = self.abi.entry;
        match field {
            OverflowField::EmptyWord(index) => {
                self.cpu.edx = (self.abi.null_edx)(self.cpu.edx);
                self.emit(self.abi.null_writes[index], 4 * index as u32, value)
            }
            OverflowField::ObjectBytes => self.emit(entry + 4, 0, value),
            OverflowField::InitialCount => {
                self.emit(entry + 0x0d, self.abi.count_offset, value)?;
                let saved = self.cpu.esi;
                push_at(self.cpu, self.mem, entry + 0x10, saved)
            }
            OverflowField::InitialTotal => self.emit(entry + 0x11, 4, value),
            OverflowField::FinalCount => self.emit(0x22cc74, self.abi.count_offset, value),
            OverflowField::TrailingZero => {
                self.emit(self.abi.trailing_pc, self.abi.count_offset + 4, value)?;
                self.cpu.esi = pop_at(self.cpu, self.mem, self.abi.restore_pc)?;
                Ok(())
            }
        }
    }

    fn begin_scan(&mut self) -> Result<(), GuestFault> {
        let entry = self.abi.entry;
        let (saved_bx, saved_bp) = (self.cpu.ebx, self.cpu.ebp);
        push_at(self.cpu, self.mem, entry + 0x21, saved_bx)?;
        self.cpu.esi = 0;
        logic_flags(self.cpu, 0);
        push_at(self.cpu, self.mem, entry + 0x24, saved_bp)
    }

    fn end_scan(&mut self) -> Result<(), GuestFault> {
        let entry = self.abi.entry;
        self.cpu.ebp = pop_at(self.cpu, self.mem, entry + 0x3f)?;
        self.cpu.ebx = pop_at(self.cpu, self.mem, entry + 0x40)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};
    use sim_havok::layout;

    const SYNOPSIS: u32 = 0x22ca70;
    const SECONDARY: u32 = 0x22cbd0;
    const PRIMARY: u32 = 0x22cc30;
    const BASE: u32 = 0x0060_0000;
    const END: u32 = BASE + 0x4000;
    const REGIONS: &[(u32, usize)] = &[(BASE, (END - BASE) as usize)];
    const POOL: u32 = BASE + 0x400;
    const OUTPUT: u32 = BASE + 0x1400;
    const DIRECTORY: u32 = BASE + 0x1800;
    const SP: u32 = BASE + 0x3000;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|site| site.entry == entry).unwrap()
    }

    fn fixtures(cases: u32, world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32))) -> Fixture {
        Fixture {
            virtuals: &[],
            regions: REGIONS,
            sp: SP,
            cases,
            world,
            answer: |_, _, _| None,
        }
    }

    fn synopsis_world(_: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        let pool = POOL + (case & 1);
        let output = match case / 2 {
            0 => OUTPUT + (case & 1),
            1 => pool + layout::CLASS_ALLOCATIONS + 4,
            2 => pool + layout::CLASS_PAGES_CARVED,
            _ => SP - 16,
        };

        cpu.ecx = pool;
        put(SP, HARNESS_EXIT);
        put(SP + 4, output);

        for class in 1..layout::CLASSES {
            let bytes = 4 << (class % 9);
            let count = if case & 1 == 0 {
                class * 3
            } else {
                0x7fff_fffc + class
            };
            put(pool + layout::CLASS_ALLOCATIONS + class * 4, count);
            put(pool + layout::CLASS_SIZES + class * 4, bytes);
        }
        let pages = if case & 1 == 0 { 14 } else { u32::MAX };
        put(pool + layout::CLASS_PAGES_CARVED, pages);
        put(pool + layout::CLASS_PAGES_CARVED + 8, 0x37ad_643b);
        put(pool + layout::CLASS_PAGES_CARVED + 12, 0x846e_3d63);
        put(pool + layout::CLASS_PAGE_BYTES_AT, 0x2000);
        put(pool + layout::CLASS_PAGE_BYTES_AT + 4, 0x40);
    }

    fn overflow_world(_: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        let pool = POOL + (case & 1);
        let output = match case {
            5 => pool + layout::DIR_COUNT - 4,
            6 => DIRECTORY + 0x100 - 8,
            7 => SP - 20,
            _ => OUTPUT + (case & 1),
        };
        let count = match case {
            1 => 0,
            2 => 0x8000_0000,
            3 => 1,
            _ => 3,
        };

        cpu.eax = if case == 0 { 0 } else { pool };
        cpu.ecx = output;
        put(SP, HARNESS_EXIT);
        put(pool + layout::DIR_BASE, DIRECTORY);
        put(pool + layout::DIR_BYTES, 0x100);
        put(pool + layout::DIR_COUNT, count);
        for (index, bytes) in [0xffff_ff47, 0x160, 0x5377_aa10].into_iter().enumerate() {
            put(DIRECTORY + 0x100 - 4 - 8 * index as u32, bytes);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn synopsis_matches_original() {
        compare(
            std::slice::from_ref(site(SYNOPSIS)),
            &[],
            &[],
            fixtures(8, synopsis_world),
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn overflow_reports_match_original() {
        for entry in [PRIMARY, SECONDARY] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[],
                fixtures(8, overflow_world),
            );
        }
    }

    fn fault_cpu(entry: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp: SP,
            eax: POOL,
            ecx: OUTPUT,
            edx: 0x1254_7832,
            ebx: 0x8010_0101,
            ebp: 0x9982_2133,
            esi: 0x1234_9876,
            edi: 0x4444_2222,
            eflags: 0x8d7,
            xmm: [[0xa4; 16]; 8],
            ..CpuAbi::default()
        }
    }

    fn fault_bytes() -> Vec<u8> {
        vec![0x31; (END - BASE) as usize]
    }

    fn at(bytes: &mut [u8], address: u32, value: u32) {
        let offset = (address - BASE) as usize;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn synopsis_read_faults_match_original() {
        let mut bytes = fault_bytes();
        at(&mut bytes, SP, HARNESS_EXIT);
        at(&mut bytes, SP + 4, OUTPUT);

        let pool_outside = |offset| CpuAbi {
            ecx: END - offset,
            ..fault_cpu(SYNOPSIS)
        };
        let mut cases = vec![
            pool_outside(layout::CLASS_PAGES_CARVED + 8),
            CpuAbi {
                ecx: POOL,
                esp: END - 4,
                ..fault_cpu(SYNOPSIS)
            },
            pool_outside(layout::CLASS_PAGES_CARVED + 12),
            CpuAbi {
                ecx: BASE - layout::CLASS_SIZES - 8,
                ..fault_cpu(SYNOPSIS)
            },
        ];
        for class in 1..layout::CLASSES {
            cases.push(pool_outside(layout::CLASS_ALLOCATIONS + 4 * class));
        }
        // Once the first class size and the last allocation count fit, the
        // intervening size and page words fit in this contiguous range too.
        // The spills and the stack argument bracket the return-side reads.
        compare_leaf_faults(site(SYNOPSIS), BASE, &bytes, &cases);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn overflow_report_read_faults_match_original() {
        for entry in [PRIMARY, SECONDARY] {
            let site = site(entry);
            let initial = fault_cpu(entry);
            let mut bytes = fault_bytes();
            at(&mut bytes, POOL + layout::DIR_COUNT, 0);
            compare_leaf_faults(
                site,
                BASE,
                &bytes,
                &[
                    CpuAbi {
                        eax: END - layout::DIR_COUNT,
                        ..initial
                    },
                    CpuAbi {
                        eax: 0,
                        esp: END,
                        ..initial
                    },
                    CpuAbi {
                        esp: END,
                        ..initial
                    },
                ],
            );

            let no_size = BASE - layout::DIR_COUNT;
            let no_base = BASE - layout::DIR_BYTES;
            at(&mut bytes, no_size + layout::DIR_COUNT, 1);
            at(&mut bytes, no_base + layout::DIR_COUNT, 1);
            compare_leaf_faults(
                site,
                BASE,
                &bytes,
                &[
                    CpuAbi {
                        eax: no_size,
                        ..initial
                    },
                    CpuAbi {
                        eax: no_base,
                        ..initial
                    },
                ],
            );

            at(&mut bytes, POOL + layout::DIR_BASE, BASE);
            for preceding in 0u32..4 {
                at(&mut bytes, POOL + layout::DIR_COUNT, preceding + 1);
                at(
                    &mut bytes,
                    POOL + layout::DIR_BYTES,
                    (8 * preceding).wrapping_sub(4),
                );
                // The next reverse directory record falls below BASE. This
                // also checks the accumulated writes from every earlier record.
                compare_leaf_faults(site, BASE, &bytes, &[initial]);
            }
            // Count rereads and the tally read use words already accessed.
            // The epilogue's saved registers use the previously written spills.
        }
    }
}
