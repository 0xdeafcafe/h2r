//! Object replication callbacks. Each access records its fault location
//! before changing the destination register or publishing the field.

use guest_callback::site::{
    byte, logic_flags, pop_at, push_at, read, ret, set_al, set_byte, stack, sub_flags, word, write,
};
use guest_layout::{Datum, DatumArray, Object, ObjectHeader, object::DEPLETED, points};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_net::object_replication::{self as replication, CreationData, TurretLinks};

fn header_words(cpu: &mut CpuAbi, object: u32) -> u32 {
    let index = u32::from(Datum(object).index());
    logic_flags(cpu, index);
    index * (ObjectHeader::SIZE / 4)
}

fn body_slot(headers: u32, words: u32) -> u32 {
    ObjectHeader::BODY.at(headers.wrapping_add(words * 4))
}

pub(super) fn object_required_to_join(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    c.eax = stack(c, m, pc, 4)?;
    c.ecx = read(c, m, pc + 4, points::OBJECTS.base)?;
    c.edx = read(c, m, pc + 10, DatumArray::DATA.at(c.ecx))?;
    c.eax = header_words(c, c.eax);
    c.ecx = read(c, m, pc + 21, body_slot(c.edx, c.eax))?;
    let source = byte(c, m, pc + 25, Object::SLOT_AB.at(c.ecx))?;
    c.edx = (c.edx & !255) | u32::from(source);
    set_al(c, 0);
    sub_flags(c, source.into(), replication::OPTIONAL_WHEN_DEPLETED.into(), 8);
    let required = replication::required_to_join(source, || {
        let damage = byte(c, m, pc + 38, Object::DAMAGE_FLAGS.at(c.ecx))?;
        let shifted = damage >> DEPLETED.trailing_zeros();
        c.ecx = (c.ecx & !255) | u32::from(shifted);
        logic_flags(c, c.ecx & 1);
        Ok::<_, GuestFault>(shifted & 1 != 0)
    })?;
    set_al(c, required.into());
    ret(c, m, pc + 54, 4)
}

struct Record<'a> {
    pc: u32,
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl TurretLinks for Record<'_> {
    type Error = GuestFault;

    fn bind_object(&mut self, object: u32) -> Result<(), GuestFault> {
        let (pc, c, m) = (self.pc, &mut *self.cpu, &mut *self.mem);
        c.ecx = read(c, m, pc + 15, c.ecx)?;
        push_at(c, m, pc + 17, c.esi)?;
        c.esi = read(c, m, pc + 18, points::OBJECTS.base)?;
        c.esi = read(c, m, pc + 24, DatumArray::DATA.at(c.esi))?;
        c.eax = header_words(c, object);
        c.eax = read(c, m, pc + 35, body_slot(c.esi, c.eax))?;
        write(c, m, pc + 39, Object::ENTITY.at(c.eax), c.ecx)?;
        c.esi = pop_at(c, m, pc + 45)?;
        Ok(())
    }

    fn parent(&mut self) -> Result<u32, GuestFault> {
        let c = &mut *self.cpu;
        c.eax = read(c, self.mem, self.pc + 46, c.edx.wrapping_add(16))?;
        sub_flags(c, c.eax, u32::MAX, 32);
        Ok(c.eax)
    }

    fn set_parent(&mut self, slot: u32, id: u32) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        c.eax = slot;
        c.ecx = id;
        logic_flags(c, id);
        write(c, self.mem, self.pc + 86, c.edx.wrapping_add(16), id)
    }
}

pub(super) fn rotate_turret_indices(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    c.ecx = stack(c, m, pc, 4)?;
    c.eax = read(c, m, pc + 4, c.ecx.wrapping_add(8))?;
    sub_flags(c, c.eax, u32::MAX, 32);
    c.edx = read(c, m, pc + 10, c.ecx.wrapping_add(20))?;
    replication::rotate_turret_indices(c.eax, &mut Record { pc, cpu: c, mem: m })?;
    ret(c, m, pc + 89, 4)
}

impl CreationData for Record<'_> {
    type Error = GuestFault;

    fn clear(&mut self) -> Result<(), GuestFault> {
        let (pc, c, m) = (self.pc, &mut *self.cpu, &mut *self.mem);
        c.ecx = guest_callback::site::zero(c);
        c.edx = c.eax;
        write(c, m, pc + 8, c.edx, 0)?;
        write(c, m, pc + 10, c.edx.wrapping_add(4), 0)?;
        write(c, m, pc + 13, c.edx.wrapping_add(8), 0)?;
        write(c, m, pc + 16, c.edx.wrapping_add(12), 0)
    }

    fn definition(&mut self) -> Result<u32, GuestFault> {
        let (pc, c, m) = (self.pc, &mut *self.cpu, &*self.mem);
        c.ecx = stack(c, m, pc + 19, 4)?;
        c.edx = read(c, m, pc + 23, points::OBJECTS.base)?;
        c.edx = read(c, m, pc + 29, DatumArray::DATA.at(c.edx))?;
        c.ecx = header_words(c, c.ecx);
        c.ecx = read(c, m, pc + 41, body_slot(c.edx, c.ecx))?;
        c.edx = read(c, m, pc + 45, Object::DEFINITION.at(c.ecx))?;
        Ok(c.edx)
    }

    fn set_definition(&mut self, tag: u32) -> Result<(), GuestFault> {
        write(
            self.cpu,
            self.mem,
            self.pc + 47,
            self.cpu.eax.wrapping_add(4),
            tag,
        )
    }

    fn placement(&mut self) -> Result<i16, GuestFault> {
        let at = Object::PLACEMENT_INDEX.at(self.cpu.ecx);
        Ok(word(self.cpu, self.mem, self.pc + 50, at)? as i16)
    }

    fn set_placement(&mut self, index: i32) -> Result<(), GuestFault> {
        self.cpu.edx = index as u32;
        write(self.cpu, self.mem, self.pc + 54, self.cpu.eax, self.cpu.edx)
    }

    fn equipment(&mut self) -> Result<u8, GuestFault> {
        let at = Object::NETGAME_EQUIPMENT.at(self.cpu.ecx);
        byte(self.cpu, self.mem, self.pc + 56, at)
    }

    fn set_equipment(&mut self, index: u8) -> Result<(), GuestFault> {
        self.cpu.edx = (self.cpu.edx & !255) | u32::from(index);
        set_byte(
            self.cpu,
            self.mem,
            self.pc + 62,
            self.cpu.eax.wrapping_add(8),
            index,
        )
    }

    fn object_word_24(&mut self) -> Result<u32, GuestFault> {
        read(self.cpu, self.mem, self.pc + 65, self.cpu.ecx.wrapping_add(0x24))
    }

    fn set_object_word(&mut self, value: u32) -> Result<(), GuestFault> {
        self.cpu.ecx = value;
        write(
            self.cpu,
            self.mem,
            self.pc + 68,
            self.cpu.eax.wrapping_add(12),
            value,
        )
    }
}

pub(super) fn build_object_creation_data(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    c.eax = stack(c, m, pc, 12)?;
    replication::build_creation_data(&mut Record { pc, cpu: c, mem: m })?;
    ret(c, m, pc + 71, 12)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use guest_layout::points;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const JOIN: u32 = 0x000a_09b0;
    const ROTATE: u32 = 0x000a_3c70;
    const CREATE: u32 = 0x000a_3d60;
    const ROOT: u32 = points::OBJECTS.base;
    const BASE: u32 = 0x0060_0000;
    const SP: u32 = BASE + 0x1e00;
    const ARRAY: u32 = BASE + 0x100;
    const HEADERS: u32 = BASE + 0x200;
    const BODY: u32 = BASE + 0x1100;
    const ENTITY: u32 = BASE + 0x1300;
    const DATA: u32 = BASE + 0x1500;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn world(entry: u32, k: u32, c: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        let handle = 0xcafe_0101;
        put(SP, HARNESS_EXIT);
        put(ROOT, ARRAY);
        put(ARRAY + 0x44, HEADERS);
        put(HEADERS + 12 * 0x101 + 8, BODY);
        put(SP + 4, handle);
        match entry {
            JOIN => {
                put(BODY + 0xab, [0, 1, 2, 2, 2, 255][k as usize]);
                put(BODY + 0x10a, [4, 4, 0, 4, 0xfb, 0xff][k as usize]);
            }
            ROTATE => {
                c.esi = 0xdead_beef;
                put(SP + 4, ENTITY);
                put(ENTITY, 0x8123_0456);
                put(ENTITY + 8, if k % 2 == 0 { handle } else { u32::MAX });
                put(ENTITY + 20, if k == 6 { BODY + 0xc4 } else { DATA });
                put(
                    DATA + 16,
                    [u32::MAX, 0, 0xefff_ffff, 0xf000_03ff, 0xfabc_dcba, u32::MAX, 0][k as usize],
                );
            }
            CREATE => {
                put(
                    SP + 12,
                    [DATA, DATA + 1, BODY, BODY + 0x18, BODY + 0x24, BODY + 0xa8][k as usize],
                );
                put(BODY, 0x8765_4321);
                put(BODY + 0x1a, [0xffff, 0x8000, 0x7fff, 23, 0x807f, 0][k as usize]);
                put(BODY + 0xaf, 0xff - k);
                put(BODY + 0x24, 0xaabb_ccdd);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn object_replication_matches_image() {
        for (entry, cases) in [(JOIN, 6), (ROTATE, 7), (CREATE, 6)] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[],
                Fixture {
                    virtuals: &[],
                    regions: &[(ROOT, 4), (BASE, 0x2000)],
                    sp: SP,
                    cases,
                    world,
                    answer: |_, _, _| None,
                },
            );
        }
    }

    // One contiguous mapping for the global, object table, records and stack.
    // Moving its lower edge above ROOT isolates the global load.
    const LOW: u32 = 0x004e_0000;
    const TOP: u32 = LOW + 0x3000;
    const STACK: u32 = LOW + 0x1100;
    const TABLE: u32 = LOW + 0x1200;
    const SLOTS: u32 = LOW + 0x1300;
    const SLOT_BODY: u32 = SLOTS + 12 + 8;
    const SOURCE: u32 = LOW + 0x1400;
    const OUTPUT: u32 = LOW + 0x1600;
    const ROW: u32 = LOW + 0x1700;
    const ID: u32 = 0x81ab_0001;

    fn fault(entry: u32, base: u32, sp: u32, changes: &[(u32, u32)]) {
        let mut bytes = vec![0x55; (TOP - base) as usize];
        let mut put = |a: u32, v: u32| {
            let i = (a - base) as usize;
            bytes[i..i + 4].copy_from_slice(&v.to_le_bytes());
        };
        if base <= ROOT {
            put(ROOT, TABLE);
        }
        put(TABLE + 0x44, SLOTS);
        put(SLOT_BODY, SOURCE);
        put(SOURCE + 0xab, 2);
        put(SOURCE + 0x10a, 4);
        put(ROW, 0x8123_4567);
        put(ROW + 8, ID);
        put(ROW + 20, OUTPUT);
        put(OUTPUT + 16, 0xf000_0123);
        put(STACK + 4, if entry == ROTATE { ROW } else { ID });
        put(STACK + 12, OUTPUT);
        for &(a, v) in changes {
            put(a, v);
        }
        let cpu = CpuAbi {
            eip: entry,
            esp: sp,
            eax: 0x1010,
            ecx: 0x2020,
            edx: 0x3030,
            esi: 0xaaaa_5555,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        compare_leaf_faults(site(entry), base, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn lookup_faults_match_image() {
        for entry in [JOIN, ROTATE, CREATE] {
            fault(entry, LOW, TOP - 4, &[]);
            fault(entry, LOW + 0x1000, STACK, &[]);
            fault(entry, LOW, STACK, &[(ROOT, TOP)]);
            fault(entry, LOW, STACK, &[(TABLE + 0x44, TOP)]);
            fault(entry, LOW, STACK, &[(SLOT_BODY, TOP)]);
        }
        // Source accessible, damage flags beyond the end.
        fault(JOIN, LOW, STACK, &[(SLOT_BODY, TOP - 0x100), (TOP - 0x55, 2)]);
        fault(JOIN, LOW, LOW - 4, &[(LOW, ID)]);
        fault(JOIN, LOW, LOW - 4, &[(LOW, ID), (SOURCE + 0xab, 1)]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn rotation_faults_match_image() {
        fault(ROTATE, LOW, STACK, &[(STACK + 4, TOP)]);
        fault(ROTATE, LOW, STACK, &[(STACK + 4, TOP - 16), (TOP - 8, ID)]);
        fault(
            ROTATE,
            LOW,
            STACK,
            &[(STACK + 4, LOW - 8), (LOW, ID), (LOW + 12, OUTPUT)],
        );
        fault(ROTATE, LOW, LOW, &[(LOW + 4, ROW)]); // save of ESI
        fault(ROTATE, LOW, STACK, &[(ROW + 20, TOP)]);
        fault(ROTATE, LOW, STACK, &[(ROW + 8, u32::MAX), (ROW + 20, TOP)]);
        // No object means no save below the unreadable return address.
        for parent in [u32::MAX, 0xfabc_0123] {
            fault(
                ROTATE,
                LOW,
                LOW - 4,
                &[(LOW, ROW), (ROW + 8, u32::MAX), (OUTPUT + 16, parent)],
            );
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn creation_faults_match_image() {
        for n in 0..4 {
            fault(CREATE, LOW, STACK, &[(STACK + 12, TOP - n * 4)]);
        }
        // Argument one is read after the entire output has been cleared.
        fault(CREATE, LOW, LOW - 12, &[(LOW, OUTPUT)]);
        fault(CREATE, LOW, STACK, &[(SLOT_BODY, TOP - 0x18)]);
        fault(CREATE, LOW, STACK, &[(SLOT_BODY, TOP - 0x80)]);
        fault(CREATE, LOW, LOW - 4, &[(LOW, ID), (LOW + 8, OUTPUT)]);
    }
}
