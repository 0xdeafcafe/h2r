use std::{cmp::Ordering, num::NonZeroU32};

use guest_callback::site::{self, add_flags, logic_flags, sub_flags};
use guest_layout::points;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_ai::object_actor::{self, ActorLinkSource, ObjectKind};
use sim_anim::melee_animation::{self, AnimationOverride, MeleeAnimation};
use sim_game::allegiance_flags::{FlagBit, FlagChange};

const OVERFLOW: u32 = 0x800;
const STATUS: u32 = 0x8d5;

// Both entries shift a constant 1. A zero count preserves the flags;
// otherwise CF is clear and OF is defined only for a count of one.
fn shift_one_flags(cpu: &mut CpuAbi, count: u32, result: u32) {
    if count != 0 {
        logic_flags(cpu, result);
        if count != 1 {
            cpu.eflags_defined &= !OVERFLOW;
        }
    }
}

pub(super) fn set_allegiance_flag(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let on = cpu.edx as u8;
    let bit = FlagBit::from_index(cpu.ecx as i32);
    let change = FlagChange::from(on != 0);
    cpu.eax = cpu
        .eax
        .wrapping_add((bit.word_index as u32).wrapping_mul(4));
    cpu.ecx &= 31;
    logic_flags(cpu, cpu.ecx);
    cpu.edx = bit.mask;
    shift_one_flags(cpu, cpu.ecx, bit.mask);

    // The set path uses a memory destination. The clear path leaves the
    // updated word in ECX and the inverted mask in EDX.
    let (read_pc, write_pc, return_pc) = match change {
        FlagChange::Set => (0x1dfa_b6, 0x1dfa_b6, 0x1dfa_b8),
        FlagChange::Clear => (0x1dfa_c9, 0x1dfa_cf, 0x1dfa_d1),
    };
    let address = cpu.eax;
    let word = site::read(cpu, mem, read_pc, address)?;
    let result = bit.update(word, change);
    if let FlagChange::Clear = change {
        cpu.ecx = result;
        cpu.edx = !cpu.edx;
    }
    logic_flags(cpu, result);
    site::write(cpu, mem, write_pc, address, result)?;
    site::ret(cpu, mem, return_pc, 0)
}

struct GuestActorLink<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    pop_pc: u32,
}

impl ActorLinkSource for GuestActorLink<'_> {
    type Error = GuestFault;
    type EmbeddedSwarm = NonZeroU32;

    fn kind(&mut self) -> Result<ObjectKind, GuestFault> {
        let c = &mut *self.cpu;
        let g = &mut *self.mem;
        c.ecx &= 0xffff;
        logic_flags(c, c.ecx);
        c.eax = 3 * c.ecx;
        c.ecx = site::read(c, g, 0x1e34_89, points::OBJECTS.base)?;
        c.edx = site::read(c, g, 0x1e34_8f, c.ecx.wrapping_add(0x44))?;
        c.edx = site::read(c, g, 0x1e34_92, c.edx.wrapping_add(4 * c.eax + 8))?;
        let kind = site::byte(c, g, 0x1e34_96, c.edx.wrapping_add(0xaa))?;
        c.ecx = (c.ecx & !0xff) | u32::from(kind);
        let count = u32::from(kind & 31);
        c.eax = 1 << count;
        shift_one_flags(c, count, c.eax);
        site::push_at(c, g, 0x1e34_a3, c.esi)?;
        c.esi = u32::MAX;

        // After the spill, the non-unit exit observes CMP CL, 12.
        // The unit read restores the earlier TEST AL, 3 flags.
        sub_flags(c, u32::from(kind), u32::from(ObjectKind::SWARM), 8);
        Ok(ObjectKind(kind))
    }

    fn unit_actor(&mut self) -> Result<u32, GuestFault> {
        let c = &mut *self.cpu;
        logic_flags(c, c.eax & 3);
        let index = site::read(c, self.mem, 0x1e34_ab, c.edx.wrapping_add(0x12c))?;
        self.pop_pc = 0x1e34_b1;
        Ok(index)
    }

    fn has_external_swarm(&mut self) -> Result<bool, GuestFault> {
        let c = &mut *self.cpu;
        c.eax = site::read(c, self.mem, 0x1e34_b8, c.edx.wrapping_add(0x134))?;
        logic_flags(c, c.eax);
        Ok(c.eax != 0)
    }

    fn embedded_swarm(&mut self) -> Result<Option<NonZeroU32>, GuestFault> {
        let c = &mut *self.cpu;
        let offset = site::word(c, self.mem, 0x1e34_c2, c.edx.wrapping_add(0x13a))? as i16;
        let offset = i32::from(offset) as u32;
        add_flags(c, offset, c.edx);
        c.ecx = offset.wrapping_add(c.edx);
        Ok(NonZeroU32::new(c.ecx))
    }

    fn swarm_actor(&mut self, swarm: NonZeroU32) -> Result<u32, GuestFault> {
        let index = site::read(self.cpu, self.mem, 0x1e34_cd, swarm.get().wrapping_add(4))?;
        self.pop_pc = 0x1e34_d0;
        Ok(index)
    }
}

pub(super) fn actor_index_from_object(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    let mut object = GuestActorLink {
        cpu,
        mem,
        pop_pc: 0x1e34_d4,
    };
    let index = object_actor::actor_index_from_object(&mut object)?;
    let GuestActorLink { cpu, mem, pop_pc } = object;
    cpu.eax = index;
    cpu.esi = site::pop_at(cpu, mem, pop_pc)?;
    site::ret(cpu, mem, pop_pc + 1, 0)
}

const MELEE_ANIMATION_MINIMUM: u32 = 0x0045_dc68;

enum AnimationFault {
    Memory(GuestFault),
    Simd,
}

impl From<GuestFault> for AnimationFault {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

struct GuestMeleeAnimation<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl MeleeAnimation for GuestMeleeAnimation<'_> {
    type Error = AnimationFault;

    fn enabled(&mut self) -> Result<bool, AnimationFault> {
        let c = &mut *self.cpu;
        let value = site::byte(c, self.mem, 0x1ec3_f0, c.eax.wrapping_add(0xbc))?;
        c.ecx = (c.ecx & !0xff) | u32::from(value);
        logic_flags(c, value as i8 as i32 as u32);
        Ok(value != 0)
    }

    fn progress_against_minimum(&mut self) -> Result<Option<Ordering>, AnimationFault> {
        let c = &mut *self.cpu;
        let progress = site::read(c, self.mem, 0x1ec3_fa, c.eax.wrapping_add(0xd8))?;
        c.xmm[0] = u128::from(progress).to_le_bytes();
        let minimum = site::read(c, self.mem, 0x1ec4_02, MELEE_ANIMATION_MINIMUM)?;
        let flags =
            simd::comiss(&mut c.mxcsr, progress, minimum).map_err(|_| AnimationFault::Simd)?;
        c.eflags = (c.eflags & !STATUS) | flags;
        c.eflags_defined |= STATUS;
        Ok(match flags {
            0 => Some(Ordering::Greater),
            1 => Some(Ordering::Less),
            0x40 => Some(Ordering::Equal),
            _ => None,
        })
    }

    fn set_override(&mut self, animation: AnimationOverride) -> Result<(), AnimationFault> {
        let c = &mut *self.cpu;
        c.eax = site::stack(c, self.mem, 0x1ec4_0b, 4)?;
        site::write(
            c,
            self.mem,
            0x1ec4_0f,
            c.eax.wrapping_add(4),
            animation as u32,
        )?;
        Ok(())
    }
}

pub(super) fn update_melee_animation(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> guest_callback::Result {
    match melee_animation::update_animation(&mut GuestMeleeAnimation { cpu, mem }) {
        Ok(()) => site::ret(cpu, mem, 0x1ec4_16, 4),
        Err(AnimationFault::Memory(fault)) => Err(fault),
        Err(AnimationFault::Simd) => Ok(site::SIMD_EXCEPTION),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const FLAG: u32 = 0x001d_faa0;
    const ACTOR: u32 = 0x001e_3480;
    const MELEE: u32 = 0x001e_c3f0;
    const PAGE: usize = 0x1000;
    const BASE: u32 = 0x0060_0000;
    const STACK: u32 = BASE + 0xd00;

    fn registered(entry: u32) -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == entry)
            .expect("leaf site is registered")
    }

    fn fixture(
        regions: &'static [(u32, usize)],
        cases: u32,
        world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32)),
    ) -> Fixture {
        Fixture {
            virtuals: &[],
            regions,
            sp: STACK,
            cases,
            world,
            answer: |_, _, _| unreachable!("leaf has no callee"),
        }
    }

    fn fault_cpu(entry: u32, esp: u32) -> CpuAbi {
        CpuAbi {
            eip: entry,
            esp,
            eax: 0x1234_5678,
            ecx: 0x5678_9abc,
            edx: 0x8765_4321,
            esi: 0x6543_210f,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        }
    }

    fn put(bytes: &mut [u8], base: u32, address: u32, value: u32) {
        let start = (address - base) as usize;
        bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn allegiance_flag_matches_original() {
        const INDICES: [i32; 10] = [i32::MIN, -65, -32, -1, 0, 1, 31, 32, 255, i32::MAX];
        compare(
            std::slice::from_ref(registered(FLAG)),
            &[],
            &[],
            fixture(&[(BASE, PAGE)], 40, |_, case, c, seed| {
                let index = INDICES[(case / 4) as usize];
                let address = BASE + 0x201 + case;
                c.eax = address.wrapping_sub(((index >> 5) as u32).wrapping_mul(4));
                c.ecx = index as u32;
                c.edx = 0xabcd_0000 | [0, 1, 0, 0xff][(case % 4) as usize];
                seed(address, if case & 2 == 0 { 0 } else { u32::MAX });
                seed(STACK, HARNESS_EXIT);
            }),
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn allegiance_flag_matches_original_faults() {
        let end = BASE + PAGE as u32;
        let bytes = [0xa5; PAGE];
        let mut cases = Vec::new();
        for (index, on) in [(0, 1), (1, 0), (31, 1), (-32, 0), (-1, 0)] {
            let offset = ((index >> 5) as u32).wrapping_mul(4);
            let mut c = fault_cpu(FLAG, STACK);
            c.eax = end.wrapping_sub(offset);
            c.ecx = index as u32;
            c.edx = 0x1234_5600 | on;
            cases.push(c);
            c.eax = (BASE + 0x201).wrapping_sub(offset);
            c.esp = end;
            cases.push(c);
        }
        compare_leaf_faults(registered(FLAG), BASE, &bytes, &cases);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn object_actor_matches_original() {
        const LOW_BODY: u32 = 0x2000;
        const GLOBALS: u32 = 0x004e_0000;
        const ARRAY: u32 = BASE + 0x100;
        const RECORDS: u32 = BASE + 0x200;
        const BODY: u32 = BASE + 0x500;
        compare(
            std::slice::from_ref(registered(ACTOR)),
            &[],
            &[],
            fixture(
                &[(LOW_BODY, PAGE), (GLOBALS, PAGE), (BASE, PAGE)],
                12,
                |_, case, c, seed| {
                    let kind = [0, 1, 2, 12, 12, 12, 12, 32, 33, 255, 0, 12][case as usize];
                    let body = match case {
                        6 => LOW_BODY,
                        10 => STACK - 4 - 0x12c,
                        _ => BODY,
                    };
                    let offset = match case {
                        5 => -0x80i16,
                        6 => -(LOW_BODY as i16),
                        _ => 0x180,
                    };
                    c.ecx = 0xa53c_0003;
                    seed(points::OBJECTS.base, ARRAY);
                    seed(ARRAY + 0x44, RECORDS);
                    seed(RECORDS + 3 * 12 + 8, body);
                    seed(body + 0xaa, kind);
                    seed(body + 0x12c, 0xfc3e_0007);
                    seed(body + 0x134, u32::from(case == 4));
                    seed(body + 0x13a, u32::from(offset as u16));
                    if case != 6 {
                        seed(
                            body.wrapping_add_signed(i32::from(offset)) + 4,
                            if case == 11 { u32::MAX } else { 0x7d13_0005 },
                        );
                    }
                    seed(STACK, HARNESS_EXIT);
                },
            ),
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn object_actor_matches_original_faults() {
        const BASE: u32 = 0x004e_0000;
        const END: u32 = BASE + PAGE as u32;
        const ARRAY: u32 = BASE + 0x100;
        const RECORDS: u32 = BASE + 0x200;
        const BODY: u32 = BASE + 0x500;
        let mut c = fault_cpu(ACTOR, BASE + 0xd00);
        c.ecx = 0xabcd_0003;
        let mut bytes = [0; PAGE];

        compare_leaf_faults(registered(ACTOR), 0x0060_0000, &bytes, &[c]);

        put(&mut bytes, BASE, points::OBJECTS.base, END);
        compare_leaf_faults(registered(ACTOR), BASE, &bytes, &[c]);
        put(&mut bytes, BASE, points::OBJECTS.base, ARRAY);
        put(&mut bytes, BASE, ARRAY + 0x44, END);
        compare_leaf_faults(registered(ACTOR), BASE, &bytes, &[c]);
        put(&mut bytes, BASE, ARRAY + 0x44, RECORDS);

        for (body, kind) in [
            (END, None),
            (END - 0x100, Some(0)),
            (END - 0x100, Some(12)),
            (END - 0x138, Some(12)),
        ] {
            let mut bytes = bytes;
            put(&mut bytes, BASE, RECORDS + 3 * 12 + 8, body);
            if let Some(kind) = kind {
                put(&mut bytes, BASE, body + 0xaa, kind);
            }
            compare_leaf_faults(registered(ACTOR), BASE, &bytes, &[c]);
        }

        put(&mut bytes, BASE, RECORDS + 3 * 12 + 8, BODY);
        let mut bad_spill = c;
        bad_spill.esp = BASE;
        compare_leaf_faults(registered(ACTOR), BASE, &bytes, &[bad_spill]);

        put(&mut bytes, BASE, BODY + 0xaa, 12);
        put(&mut bytes, BASE, BODY + 0x13a, 0x2000);
        compare_leaf_faults(registered(ACTOR), BASE, &bytes, &[c]);

        c.esp = END;
        for kind in [0, 2, 12] {
            put(&mut bytes, BASE, BODY + 0xaa, kind);
            put(&mut bytes, BASE, BODY + 0x13a, 0x180);
            compare_leaf_faults(registered(ACTOR), BASE, &bytes, &[c]);
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn melee_animation_matches_original() {
        const MODE: u32 = BASE + 0x100;
        const OUTPUT: u32 = BASE + 0x300;
        compare(
            std::slice::from_ref(registered(MELEE)),
            &[],
            &[],
            fixture(
                &[(0x0045_d000, PAGE), (BASE, PAGE)],
                12,
                |_, case, c, seed| {
                    let (enabled, progress, minimum) = match case {
                        0 => (0, f32::INFINITY, 0.5),
                        1 => (1, 0.099, 0.1),
                        2 => (1, 0.1, 0.1),
                        3 => (0x80, 0.101, 0.1),
                        4 => (1, f32::NAN, 0.5),
                        5 => (1, f32::from_bits(0x7f80_0001), 0.5),
                        6 => (1, 0.75, f32::NAN),
                        7 => (1, -0.0, 0.0),
                        8 => (1, f32::INFINITY, 0.5),
                        9 => (1, f32::NEG_INFINITY, 0.5),
                        10 => (1, f32::from_bits(1), 0.0),
                        _ => (1, -f32::from_bits(1), 0.0),
                    };
                    c.eax = MODE;
                    seed(MODE + 0xbc, enabled);
                    seed(MODE + 0xd8, progress.to_bits());
                    seed(MELEE_ANIMATION_MINIMUM, minimum.to_bits());
                    seed(STACK, HARNESS_EXIT);
                    seed(STACK + 4, OUTPUT);
                },
            ),
        );
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn melee_animation_matches_original_faults() {
        const BASE: u32 = 0x0045_d000;
        const END: u32 = BASE + PAGE as u32;
        const MODE: u32 = BASE + 0x100;
        const STACK: u32 = BASE + 0x500;
        let mut bytes = [0; PAGE];
        let mut c = fault_cpu(MELEE, STACK);
        c.eax = END;
        compare_leaf_faults(registered(MELEE), BASE, &bytes, &[c]);
        c.eax = END - 0xc0;
        put(&mut bytes, BASE, c.eax + 0xbc, 0x80);
        compare_leaf_faults(registered(MELEE), BASE, &bytes, &[c]);

        put(&mut bytes, BASE, MODE + 0xbc, 1);
        put(&mut bytes, BASE, MODE + 0xd8, 1.0f32.to_bits());
        let mut no_minimum = c;
        no_minimum.eax = MODE + 0x1000;
        no_minimum.esp = STACK + 0x1000;
        compare_leaf_faults(registered(MELEE), BASE + 0x1000, &bytes, &[no_minimum]);

        put(&mut bytes, BASE, MELEE_ANIMATION_MINIMUM, 0.5f32.to_bits());
        c.eax = MODE;
        c.esp = END - 4;
        compare_leaf_faults(registered(MELEE), BASE, &bytes, &[c]);
        c.esp = STACK;
        put(&mut bytes, BASE, STACK + 4, END);
        compare_leaf_faults(registered(MELEE), BASE, &bytes, &[c]);

        // An output argument at the first page word can be read even
        // when the return address at the preceding word is unmapped.
        c.esp = BASE - 4;
        put(&mut bytes, BASE, BASE, BASE + 0x400);
        compare_leaf_faults(registered(MELEE), BASE, &bytes, &[c]);
        put(&mut bytes, BASE, MODE + 0xbc, 0);
        compare_leaf_faults(registered(MELEE), BASE, &bytes, &[c]);
    }
}
