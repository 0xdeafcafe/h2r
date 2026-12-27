//! Multiplayer rule arguments and results at the remaining lifted callers.

use engine::game_shared::{ENGINE, ONE};
use guest_callback::site::{
    add_flags, logic_flags, pop_at, push_at, read, ret, set_byte, set_word, stack, sub_flags, word,
    write, zero,
};
use guest_layout::{GameVariant, game};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::default_rules;
use sim_net::engine_baselines;

type Outcome = Result<TransferAbi, GuestFault>;

pub(super) fn time_left_in_ticks(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let ticks = stack(c, m, pc, 4)?;
    c.eax = default_rules::time_left_in_ticks(ticks as i32) as u32;
    ret(c, m, pc + 4, 12)
}

pub(super) fn team_is_enemy(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let sp = c.esp;
    let team = word(c, m, pc, sp.wrapping_add(4))?;
    c.ecx = (c.ecx & 0xffff_0000) | u32::from(team);
    c.eax = zero(c);
    let other = word(c, m, pc + 7, sp.wrapping_add(8))?;
    sub_flags(c, team.into(), other.into(), 16);
    c.eax = u32::from(default_rules::team_is_enemy(team as i16, other as i16));
    ret(c, m, pc + 15, 8)
}

pub(super) fn test_trait(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    use default_rules::PlayerTrait;
    let id = stack(c, m, pc, 8)?;
    c.ecx = id;
    c.eax &= !0xff;
    // The unmatched return shares the last comparison with active camo.
    sub_flags(c, id, 1, 32);
    let mut return_offset = 0x4d;
    let field = default_rules::test_trait(id as i32, |which| {
        sub_flags(c, id, id, 32);
        // Only the operand locations and scratch registers differ here.
        let (load, indirect, exit, scratch) = match which {
            PlayerTrait::ActiveCamo => (0x3c, 0x42, 0x4d, &mut c.edx),
            PlayerTrait::ExtraDamage => (0x0b, 0x10, 0x1b, &mut c.eax),
            PlayerTrait::DamageResistance => (0x23, 0x29, 0x34, &mut c.ecx),
        };
        return_offset = exit;
        c.eip = pc + load;
        *scratch = m.u32(ENGINE)?;
        let at = scratch.wrapping_add(game::OPTIONS + game::VARIANT + GameVariant::FLAGS.offset);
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

pub(super) fn player_state_index(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = stack(c, m, pc, 8)?;
    let (index, flag) = default_rules::player_state_index();
    set_byte(c, m, pc + 4, c.eax, u8::from(flag))?;
    c.eax = index.unwrap_or(-1) as u32;
    logic_flags(c, c.eax);
    ret(c, m, pc + 10, 8)
}

pub(super) fn build_player_baseline(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edx = stack(c, m, pc, 12)?;
    let speed = read(c, m, pc + 4, ONE)?;
    let state = engine_baselines::player(f32::from_bits(speed));
    c.xmm[0] = u128::from(state.f14.to_bits()).to_le_bytes();
    push_at(c, m, pc + 12, c.edi)?;
    // The clear precedes the two field stores. Preserve partial progress
    // and the saved register even when the record aliases the stack.
    c.ecx = 14;
    c.eax = zero(c);
    c.edi = c.edx;
    let stride = if c.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while c.ecx != 0 {
        write(c, m, pc + 0x16, c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(stride);
        c.ecx -= 1;
    }
    write(
        c,
        m,
        pc + 0x18,
        c.edx.wrapping_add(0x14),
        state.f14.to_bits(),
    )?;
    write(c, m, pc + 0x1d, c.edx.wrapping_add(0x1c), state.d1c as u32)?;
    c.edi = pop_at(c, m, pc + 0x24)?;
    ret(c, m, pc + 0x25, 12)
}

pub(super) fn build_global_baseline(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = stack(c, m, pc, 4)?;
    let state = engine_baselines::global();
    c.ecx = zero(c);
    c.edx = c.eax;
    // Clear the whole record, including padding, before the packed entries.
    for (i, offset) in [8, 10, 13, 16, 19, 22, 25, 28, 31].into_iter().enumerate() {
        write(c, m, pc + offset, c.edx.wrapping_add(4 * i as u32), c.ecx)?;
    }
    add_flags(c, c.edx, 10);
    c.eax = c.edx.wrapping_add(10);
    for (i, pair) in state.wa.chunks_exact(2).enumerate() {
        c.ecx = u32::from(pair[0] as u16) | (u32::from(pair[1] as u16) << 16);
        let at = c.eax.wrapping_add(4 * i as u32);
        write(c, m, pc + [40, 42, 45, 48][i], at, c.ecx)?;
    }
    set_word(c, m, pc + 51, c.eax.wrapping_add(16), state.wa[8] as u16)?;
    ret(c, m, pc + 55, 4)
}

#[cfg(test)]
mod tests {
    use super::super::SITES;
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const TIME: u32 = 0x0024_dd40;
    const ENEMY: u32 = 0x0024_dd70;
    const TRAIT: u32 = 0x0024_dda0;
    const INDEX: u32 = 0x0024_de40;
    const PLAYER: u32 = 0x0024_de50;
    const GLOBAL: u32 = 0x0024_e320;
    const BASE: u32 = 0x0060_0000;
    const SP: u32 = BASE + 0x800;
    const OUT: u32 = BASE + 0x901;

    fn site(entry: u32) -> &'static Site {
        SITES.iter().find(|s| s.entry == entry).unwrap()
    }

    fn world(entry: u32, k: u32, c: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(SP, HARNESS_EXIT);
        c.ecx = 0x9182_7364;
        c.eax = 0x89ab_cdef;
        let sample = [
            0,
            1,
            0xffff_ffff,
            0x8000_0000,
            0x7fff_ffff,
            0x8000,
            0x7fff,
            0x1234_5678,
        ][k as usize];
        match entry {
            TIME => put(SP + 4, sample),
            ENEMY => {
                put(SP + 4, sample);
                put(
                    SP + 8,
                    [
                        0x4321_0000,
                        0,
                        0xffff,
                        0x8000,
                        1,
                        0x7fff,
                        0x8000,
                        0x1234_5679,
                    ][k as usize],
                );
            }
            TRAIT => {
                put(SP + 8, [0, 1, 2, 3, 1, 2, 3, u32::MAX][k as usize]);
                put(ENGINE, BASE);
                put(BASE + 0x184, if k < 4 { 0xff00_3004 } else { 0x8070_0002 });
            }
            INDEX => put(SP + 8, OUT + k),
            PLAYER => {
                put(ONE, if k == 0 { 1.0f32.to_bits() } else { sample });
                if k == 1 {
                    c.eflags |= 0x400;
                }
                put(SP + 12, if k == 2 { SP - 56 } else { OUT + k });
            }
            GLOBAL => put(SP + 4, OUT + k),
            _ => unreachable!(),
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_rule_returns() {
        for entry in [TIME, ENEMY, TRAIT, INDEX, PLAYER, GLOBAL] {
            compare(
                std::slice::from_ref(site(entry)),
                &[],
                &[],
                Fixture {
                    virtuals: &[],
                    regions: &[(ENGINE, 4), (ONE, 4), (BASE, 0x1000)],
                    sp: SP,
                    cases: 8,
                    world,
                    answer: |_, _, _| unreachable!(),
                },
            );
        }
    }

    fn fault(entry: u32, base: u32, len: u32, esp: u32, words: &[(u32, u32)]) {
        fault_with_flags(entry, base, len, esp, words, 0x8d7);
    }

    fn fault_with_flags(
        entry: u32,
        base: u32,
        len: u32,
        esp: u32,
        words: &[(u32, u32)],
        eflags: u32,
    ) {
        let mut bytes = vec![0x55; len as usize];
        for &(at, value) in words {
            let i = (at - base) as usize;
            bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
        }
        let cpu = CpuAbi {
            eip: entry,
            esp,
            eax: 0x9876_0002,
            ecx: 0x7654_3210,
            edx: 0x1234_5678,
            edi: 0x89ab_cdef,
            eflags,
            xmm: [[0xa5; 16]; 8],
            ..CpuAbi::default()
        };
        compare_leaf_faults(site(entry), base, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn argument_output_and_return_faults() {
        for entry in [TIME, ENEMY, INDEX, TRAIT, PLAYER, GLOBAL] {
            fault(entry, SP, 4, SP, &[]);
        }
        fault(TIME, SP + 4, 4, SP, &[]);
        fault(ENEMY, SP, 8, SP, &[]);
        fault(ENEMY, SP + 4, 8, SP, &[]);
        fault(INDEX, SP, 12, SP, &[(SP + 8, OUT)]);
        fault(INDEX, SP + 8, 8, SP, &[(SP + 8, SP + 12)]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn trait_flags_and_each_return_fault() {
        for id in 1..=3 {
            fault(TRAIT, SP, 12, SP, &[(SP + 8, id)]);
            let sp = ENGINE + 16;
            fault(TRAIT, ENGINE, 32, sp, &[(sp + 8, id), (ENGINE, BASE)]);
            fault(
                TRAIT,
                ENGINE,
                0x188,
                ENGINE - 4,
                &[
                    (ENGINE + 4, id),
                    (ENGINE, ENGINE),
                    (ENGINE + 0x184, 0xdead_beef),
                ],
            );
        }
        fault(TRAIT, SP + 8, 4, SP, &[(SP + 8, 4)]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn baseline_faults_keep_the_completed_stores() {
        fault(PLAYER, SP, 16, SP, &[(SP + 12, OUT)]);
        fault(PLAYER, ONE, 32, ONE, &[(ONE + 12, OUT)]);
        // The saved EDI and return word are both inside the mapped span
        // once the third argument read and the push have succeeded.
        for n in 0..14 {
            fault(PLAYER, ONE, 64 + 4 * n, ONE + 16, &[(ONE + 28, ONE + 64)]);
        }
        // A backwards clear can succeed while either later field is unmapped.
        for tail in [20, 28] {
            fault_with_flags(
                PLAYER,
                ONE,
                128 + tail,
                ONE + 16,
                &[(ONE + 28, ONE + 128)],
                0xcd7,
            );
        }
        for n in 0..9 {
            fault(GLOBAL, SP, 8 + 4 * n, SP, &[(SP + 4, SP + 8)]);
        }
        fault(GLOBAL, SP + 4, 40, SP, &[(SP + 4, SP + 8)]);
    }
}
