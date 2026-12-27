//! King and Territories trait tests at their virtual table slots.

use super::rules;
use engine::game_shared::{ENGINE, PLAYER, PLAYERS};
use guest_callback::site::{
    imul, logic_flags, pop_at, push_at, read, ret, stack, sub_flags, word, write,
};
use guest_layout::game;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::default_rules::PlayerTrait;
use sim_game::king_rules;

type Outcome = Result<TransferAbi, GuestFault>;

/// The base mode's test, which both entries tail into.
const DEFAULT_TEST_TRAIT: u32 = 0x0024_dda0;
/// King's hill traits, from the start of the variant.
const HILL_TRAITS: u32 = 0xf0;

pub(super) fn king_test_trait(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let player = stack(c, m, pc, 4)?;
    c.edx = player;
    push_at(c, m, pc + 4, c.esi)?;
    c.esi = player & 0xffff;
    logic_flags(c, c.esi);
    c.esi = imul(c, c.esi, PLAYER);
    push_at(c, m, pc + 0x13, c.edi)?;
    c.edi = read(c, m, pc + 0x14, PLAYERS)?;
    let data = c.edi.wrapping_add(0x44);
    c.edi = read(c, m, pc + 0x1a, data)?;
    c.eax &= !0xff;
    logic_flags(c, 0);
    let counter = word(
        c,
        m,
        pc + 0x1f,
        c.esi.wrapping_add(c.edi).wrapping_add(0x1b8),
    )?;
    sub_flags(c, counter.into(), 0, 16);
    c.edi = pop_at(c, m, pc + 0x28)?;
    c.esi = pop_at(c, m, pc + 0x29)?;
    if !king_rules::has_hill_traits(counter as i16) {
        let at = c.esp.wrapping_add(4);
        write(c, m, pc + 0x7a, at, c.edx)?;
        return rules::test_trait(DEFAULT_TEST_TRAIT, c, m);
    }
    let id = stack(c, m, pc + 0x2c, 8)?;
    c.ecx = id;
    // The unmatched return shares the last comparison with active camo.
    sub_flags(c, id, 1, 32);
    let mut return_offset = 0x45;
    let field = king_rules::test_hill_trait(id as i32, |which| {
        sub_flags(c, id, id, 32);
        // Only the operand locations and scratch registers differ here.
        let (load, indirect, exit, scratch) = match which {
            PlayerTrait::ActiveCamo => (0x66, 0x6c, 0x77, &mut c.edx),
            PlayerTrait::ExtraDamage => (0x35, 0x3a, 0x45, &mut c.eax),
            PlayerTrait::DamageResistance => (0x4d, 0x53, 0x5e, &mut c.ecx),
        };
        return_offset = exit;
        c.eip = pc + load;
        *scratch = m.u32(ENGINE)?;
        let at = scratch.wrapping_add(game::OPTIONS + game::VARIANT + HILL_TRAITS);
        read(c, m, pc + indirect, at)
    })?;
    // AL carries the bool. The other bytes retain the shifted flag field.
    if let Some(bits) = field {
        let al = u32::from(bits.enabled());
        c.eax = (bits.0 & !0xff) | al;
        logic_flags(c, al);
    }
    ret(c, m, pc + return_offset, 8)
}

/// Territories keeps the base mode's traits: its entry is only a jump.
pub(super) fn territories_test_trait(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    rules::test_trait(DEFAULT_TEST_TRAIT, c, m)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const KING: u32 = 0x002b_d9d0;
    const TERRITORIES: u32 = 0x002c_02e0;
    const BASE: u32 = 0x0060_0000;
    const TABLE: u32 = BASE + 0x40;
    const DATA: u32 = BASE + 0x100;
    const OPTIONS: u32 = BASE + 0x800;
    const SP: u32 = BASE + 0xf00;
    const IDS: [u32; 6] = [0, 1, 2, 3, 4, u32::MAX];
    const UNMAPPED: u32 = 0x7000_0000;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn world(entry: u32, k: u32, c: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        let row = k % 3;
        put(SP, HARNESS_EXIT);
        put(SP + 4, 0xabcd_0000 | row);
        put(SP + 8, IDS[(k % 6) as usize]);
        put(ENGINE, OPTIONS);
        let (base_flags, hill_flags) = if k % 12 < 6 {
            (0x0000_3004, 0xff00_001c)
        } else {
            (0x8070_0002, 0x8070_0001)
        };
        put(OPTIONS + 0x184, base_flags);
        put(OPTIONS + 0x22c, hill_flags);
        c.eax = 0x89ab_cdef;
        c.ecx = 0x9182_7364;
        if entry == KING {
            put(PLAYERS, TABLE);
            put(TABLE + 0x44, DATA);
            let counter = [1, 0, 0x8000, 0x7fff][(k / 12) as usize];
            put(DATA + row * PLAYER + 0x1b8, 0x5555_0000 | counter);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_trait_tests() {
        for (entry, cases) in [(KING, 48), (TERRITORIES, 12)] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[DEFAULT_TEST_TRAIT],
                Fixture {
                    virtuals: &[],
                    regions: &[(PLAYERS, 4), (ENGINE, 4), (BASE, 0x1000)],
                    sp: SP,
                    cases,
                    world,
                    answer: |_, _, _| unreachable!(),
                },
            );
        }
    }

    /// One flat region and the words the two tests read.
    struct Faulting {
        entry: u32,
        base: u32,
        len: u32,
        sp: u32,
        id: u32,
        counter: u32,
        table: u32,
        data: u32,
        options: u32,
    }

    /// The globals, and above them the table, records and stack.
    const LOW: u32 = 0x004e_6000;
    const HIGH: u32 = 0x004e_a000;

    impl Faulting {
        fn new(entry: u32, id: u32, counter: u32) -> Self {
            Self {
                entry,
                base: LOW,
                len: HIGH - LOW,
                sp: 0x004e_9800,
                id,
                counter,
                table: 0x004e_9000,
                data: 0x004e_9100,
                options: 0x004e_7000,
            }
        }

        fn run(&self) {
            let mut bytes = vec![0x55; self.len as usize];
            for (addr, value) in [
                (PLAYERS, self.table),
                (ENGINE, self.options),
                (self.table.wrapping_add(0x44), self.data),
                (self.data.wrapping_add(0x1b8), self.counter),
                (self.sp.wrapping_add(4), 0),
                (self.sp.wrapping_add(8), self.id),
            ] {
                let offset = addr.wrapping_sub(self.base) as usize;
                if offset + 4 <= bytes.len() {
                    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
            let cpu = CpuAbi {
                eip: self.entry,
                esp: self.sp,
                eax: 0x89ab_cdef,
                ebx: 2,
                ecx: 3,
                edx: 4,
                esi: 5,
                edi: 6,
                ebp: 7,
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            compare_leaf_faults(site(self.entry), self.base, &bytes, &[cpu]);
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_king_faults() {
        for counter in [1, 0] {
            for id in [1, 2, 3, 4] {
                let case = || Faulting::new(KING, id, counter);
                // The player argument, then each saved register's push.
                Faulting {
                    sp: HIGH - 4,
                    ..case()
                }
                .run();
                for sp in [LOW, LOW + 4] {
                    Faulting { sp, ..case() }.run();
                }
                // The players global, table and record.
                Faulting {
                    base: BASE,
                    len: 0x1000,
                    sp: BASE + 0x800,
                    ..case()
                }
                .run();
                Faulting {
                    table: UNMAPPED,
                    ..case()
                }
                .run();
                Faulting {
                    data: UNMAPPED,
                    ..case()
                }
                .run();
                // The trait argument, on the hill and off it.
                Faulting {
                    sp: HIGH - 8,
                    ..case()
                }
                .run();
            }
            // Only known traits read the variant: its global, then its flags.
            for id in [1, 2, 3] {
                Faulting {
                    base: 0x004e_7000,
                    len: HIGH - 0x004e_7000,
                    ..Faulting::new(KING, id, counter)
                }
                .run();
                Faulting {
                    options: UNMAPPED,
                    ..Faulting::new(KING, id, counter)
                }
                .run();
            }
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_territories_faults() {
        for id in [1, 2, 3, 4] {
            Faulting {
                sp: HIGH - 8,
                ..Faulting::new(TERRITORIES, id, 0)
            }
            .run();
        }
        for id in [1, 2, 3] {
            Faulting {
                base: BASE,
                len: 0x1000,
                sp: BASE + 0x800,
                ..Faulting::new(TERRITORIES, id, 0)
            }
            .run();
            Faulting {
                options: UNMAPPED,
                ..Faulting::new(TERRITORIES, id, 0)
            }
            .run();
        }
    }
}
