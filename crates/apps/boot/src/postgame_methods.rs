//! The postgame report's statistics snapshot, fade and scoreboard rows, and
//! the custom-game variant screen's setup, rows, selection and description.
//! Retained calls stay guest calls, so every callee and virtual method runs
//! as the lift left it. See docs/recompiler/emit/lift-pruning.md.
//!
//! Each body takes the program counter it runs from: the entry, or a
//! continuation after one of its calls. Branches inside a body are labelled
//! with their retail addresses.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi, abi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:postgame_methods";
pub(crate) const NAME: &str = "Postgame and variant screen method";

type Outcome = Result<TransferAbi, GuestFault>;
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

// In address order.
static SITES: [Site; 13] = [
    site(
        0x23_2d77,
        1067,
        0xe964_29e9_117c_91fd,
        store_statistics,
        &[
            0x23_2d85, 0x23_2d95, 0x23_2dc7, 0x23_2dde, 0x23_2e2d, 0x23_2e3e, 0x23_2e46, 0x23_2e53,
            0x23_2e63, 0x23_2e6d, 0x23_2e84, 0x23_2e95, 0x23_2ef3, 0x23_2f1c, 0x23_2f60, 0x23_2f6d,
            0x23_2f75, 0x23_2f82, 0x23_2f93, 0x23_2fa2, 0x23_2fb1, 0x23_2fc0, 0x23_2fcf, 0x23_2fd9,
            0x23_2fea, 0x23_2ffa, 0x23_3008, 0x23_3013, 0x23_3025, 0x23_3035, 0x23_3046, 0x23_304e,
            0x23_3071, 0x23_3088, 0x23_30a8, 0x23_30c5, 0x23_30df, 0x23_30f9, 0x23_3113, 0x23_312d,
            0x23_3141, 0x23_3160, 0x23_316e, 0x23_317c,
        ],
    ),
    site(
        0x23_370e,
        120,
        0x5771_6f7e_9a31_72e3,
        report_fade,
        &[0x23_3727, 0x23_3782],
    ),
    site(
        0x23_418a,
        290,
        0x91c7_8c90_c9b9_fd84,
        format_team,
        &[
            0x23_41a3, 0x23_41b2, 0x23_41c1, 0x23_41cf, 0x23_41ed, 0x23_4200, 0x23_4222, 0x23_4230,
            0x23_423e, 0x23_4255, 0x23_4263, 0x23_427a, 0x23_4288,
        ],
    ),
    site(
        0x23_42e9,
        483,
        0xaa82_455b_be0b_8a76,
        format_score,
        &[
            0x23_4306, 0x23_4315, 0x23_4323, 0x23_4331, 0x23_433f, 0x23_434d, 0x23_435d, 0x23_4369,
            0x23_437f, 0x23_438b, 0x23_43a1, 0x23_43ad, 0x23_43c3, 0x23_4412, 0x23_4422, 0x23_443e,
            0x23_4481, 0x23_4494, 0x23_449e, 0x23_44ac, 0x23_44b4, 0x23_44be,
        ],
    ),
    site(
        0x23_4527,
        374,
        0x0a71_dfdb_92b0_5960,
        format_kills,
        &[
            0x23_454b, 0x23_455a, 0x23_4568, 0x23_4576, 0x23_4584, 0x23_4592, 0x23_45a2, 0x23_45ae,
            0x23_45c4, 0x23_45e6, 0x23_45f0, 0x23_45fa, 0x23_461a, 0x23_4624, 0x23_462e, 0x23_464e,
            0x23_4658, 0x23_4662, 0x23_4682, 0x23_468c, 0x23_4696,
        ],
    ),
    site(
        0x23_46d9,
        278,
        0x135d_4270_f62c_b09f,
        format_versus,
        &[
            0x23_46fd, 0x23_470a, 0x23_4718, 0x23_4727, 0x23_4732, 0x23_473f, 0x23_4759, 0x23_4764,
            0x23_477a, 0x23_479e, 0x23_47a8, 0x23_47b2, 0x23_47d4, 0x23_47de, 0x23_47e8,
        ],
    ),
    site(
        0x23_482c,
        558,
        0x9a8a_713c_b323_e754,
        format_medals,
        &[
            0x23_4849, 0x23_4856, 0x23_4865, 0x23_4874, 0x23_4886, 0x23_4892, 0x23_48a8, 0x23_48d2,
            0x23_48dc, 0x23_48e6, 0x23_49ef, 0x23_49fb, 0x23_4a0a, 0x23_4a20, 0x23_4a3c, 0x23_4a4a,
        ],
    ),
    site(
        0x23_4a97,
        456,
        0xeea6_71ee_c5eb_6e84,
        format_accuracy,
        &[
            0x23_4abb, 0x23_4aca, 0x23_4ad8, 0x23_4ae6, 0x23_4af4, 0x23_4b02, 0x23_4b12, 0x23_4b1e,
            0x23_4b34, 0x23_4b57, 0x23_4b61, 0x23_4b6b, 0x23_4b8e, 0x23_4b98, 0x23_4ba2, 0x23_4bea,
            0x23_4bfa, 0x23_4c0f, 0x23_4c19, 0x23_4c23, 0x23_4c44, 0x23_4c4e, 0x23_4c58,
        ],
    ),
    site(
        0x2c_9eb4,
        161,
        0x666d_705c_491d_6ef4,
        construct_variant_screen,
        &[0x2c_9ec0, 0x2c_9ede, 0x2c_9f3a, 0x2c_9f42, 0x2c_9f4f],
    ),
    site(
        0x2c_9ff4,
        157,
        0x9cd4_c96a_9fe7_44af,
        format_variant,
        &[
            0x2c_a015, 0x2c_a025, 0x2c_a058, 0x2c_a06e, 0x2c_a075, 0x2c_a07f,
        ],
    ),
    site(
        0x2c_a0d9,
        332,
        0x0a93_35d7_b884_3c94,
        fill_variants,
        &[
            0x2c_a0e6, 0x2c_a10d, 0x2c_a113, 0x2c_a11b, 0x2c_a13b, 0x2c_a18d, 0x2c_a1c9, 0x2c_a1fd,
            0x2c_a220,
        ],
    ),
    site(
        0x2c_a284,
        585,
        0x1162_4e8e_adf9_b0a9,
        select_variant,
        &[
            0x2c_a2eb, 0x2c_a350, 0x2c_a356, 0x2c_a367, 0x2c_a370, 0x2c_a377, 0x2c_a3b5, 0x2c_a3d3,
            0x2c_a3f5, 0x2c_a415, 0x2c_a443, 0x2c_a456, 0x2c_a462, 0x2c_a46e, 0x2c_a4a0, 0x2c_a4b0,
            0x2c_a4c3,
        ],
    ),
    site(
        0x2c_af0f,
        242,
        0xdf8c_3e01_78a8_9776,
        describe_variant,
        &[
            0x2c_af26, 0x2c_af63, 0x2c_af73, 0x2c_af82, 0x2c_af91, 0x2c_afd5, 0x2c_afe2, 0x2c_afed,
            0x2c_affc,
        ],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // The array constructor and the screen loaders passed to the UI.
    CALLEES
        .into_iter()
        .map(|(target, _)| target)
        .chain([0x24_abae, 0x2b_aae7, 0x2b_b31d, 0x2c_b001])
}

/// Every fixed callee and the bytes of arguments it pops.
const CALLEES: [(u32, u32); 61] = [
    (0x2_0670, 16),
    (0x7_5890, 4),
    (0x7_f720, 4),
    (0x13_18d0, 0),
    (0x13_1a00, 0),
    (0x13_fa70, 0),
    (0x13_fac0, 0),
    (0x14_7cdb, 4),
    (0x14_89b5, 4),
    (0x14_8aa3, 4),
    (0x14_9f49, 16),
    (0x15_9050, 4),
    (0x15_9130, 0),
    (0x15_dea0, 0),
    (0x15_eaf0, 0),
    (0x16_30e0, 0),
    (0x16_b790, 0),
    (0x16_b7a0, 0),
    (0x16_b840, 0),
    (0x19_69a0, 4),
    (0x19_69d0, 8),
    (0x19_6a10, 4),
    (0x19_6a50, 8),
    (0x19_6a90, 0),
    (0x19_6b70, 0),
    (0x19_6bb0, 0),
    (0x19_6bf0, 0),
    (0x19_6c60, 0),
    (0x19_6ca0, 0),
    (0x19_6ce0, 0),
    (0x19_6d20, 0),
    (0x19_6d50, 0),
    (0x19_6da0, 0),
    (0x19_90b0, 4),
    (0x19_a0c5, 0),
    (0x19_a728, 4),
    (0x19_b5af, 28),
    (0x19_eae0, 0),
    (0x19_fd00, 0),
    (0x1a_2c81, 0),
    (0x1a_480d, 8),
    (0x21_2380, 8),
    (0x21_2bc0, 0),
    (0x21_5900, 20),
    (0x21_5b50, 0),
    (0x21_5f40, 8),
    (0x21_6a50, 0),
    (0x22_e957, 4),
    (0x22_edb8, 12),
    (0x22_eeee, 0),
    (0x22_f4cd, 0),
    (0x23_0134, 0),
    (0x23_3f0f, 4),
    (0x23_8c69, 16),
    (0x24_bb00, 4),
    (0x24_c0c4, 0),
    (0x24_c447, 0),
    (0x25_3af2, 4),
    (0x25_3b1a, 4),
    (0x25_3b65, 4),
    (0x32_0560, 0),
];

// Guest data.
const GAME_MODE: u32 = 0x50_224c;
const TEAM_COUNT: u32 = 0x51_ec08;
const PLAYER_COUNT: u32 = 0x51_ec0c;
const DELETING_PROFILE: u32 = 0x50_933c;
const EDITED_PROFILE: u32 = 0x54_e49c;
const EDITED_VARIANT: u32 = 0x54_e4a0;
const VARIANT_FILE: u32 = 0x55_c154;
/// Sixteen player rows of 0x114 bytes, then team rows of 0x84.
const PLAYERS: u32 = 0x55_caf0;
const PLAYER_ROW: u32 = 0x114;
const TEAMS: u32 = 0x55_dc30;
const TEAM_ROW: u32 = 0x84;
const NUMBER: u32 = 0x45_30bc;

const GET_CHILD: u32 = 0x22_edb8;
const PRINT: u32 = 0x16_30e0;
const COPY_STRING: u32 = 0x13_fac0;
const STATISTIC: u32 = 0x19_69a0;
const MEDAL: u32 = 0x19_69d0;

/// The statistic a team game mode asks for first, for row `+0x10c`, and
/// where its call returns.
fn first_statistic(mode: u32) -> Option<(u32, u32)> {
    Some(match mode {
        1 => (0x10, 0x23_30a8),
        3 => (0x1a, 0x23_30c5),
        4 => (0x1c, 0x23_30df),
        7 => (0x26, 0x23_30f9),
        8 => (0x2b, 0x23_3113),
        9 => (0x15, 0x23_312d),
        _ => return None,
    })
}

fn store_statistics(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_2d77 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x690);
                return mem.call(cpu, 0x15_dea0, 0x23_2d85);
            }
            0x23_2d85 => {
                if zero8(cpu, cpu.eax) {
                    pc = 0x23_31a0;
                    continue;
                }
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                return mem.call(cpu, 0x15_eaf0, 0x23_2d95);
            }
            0x23_2d95 => {
                mem.set_u8(local(cpu, -6), cpu.eax as u8)?;
                cpu.eax = logic(cpu, 0);
                (cpu.ecx, cpu.edi) = (0x450, PLAYERS);
                rep_stosd(cpu, mem)?;
                (cpu.ecx, cpu.edi) = (0x210, TEAMS);
                rep_stosd(cpu, mem)?;
                cpu.eax = local(cpu, -0x90);
                push(cpu, mem, cpu.eax)?;
                cpu.esi = local(cpu, -0x10);
                cpu.eax = local(cpu, -0xc);
                cpu.ecx = local(cpu, -0x50);
                return mem.call(cpu, 0x19_90b0, 0x23_2dc7);
            }
            0x23_2dc7 => {
                cpu.esi = mem.u32(local(cpu, -0xc))?;
                cpu.edx = mem.u32(local(cpu, -0x10))?;
                mem.set_u32(TEAM_COUNT, cpu.esi)?;
                mem.set_u32(PLAYER_COUNT, cpu.edx)?;
                return mem.call(cpu, 0x19_6a90, 0x23_2dde);
            }
            0x23_2dde => {
                let teams = mem.u8(local(cpu, -6))?;
                cmp8(cpu, teams.into(), 0);
                mem.set_u32(GAME_MODE, cpu.eax)?;
                if teams == 0 {
                    pc = 0x23_2eb0;
                    continue;
                }
                mem.set_u32(local(cpu, -4), 0)?;
                logic(cpu, 0);
                if logic(cpu, cpu.edx) as i32 <= 0 {
                    pc = 0x23_2eb0;
                    continue;
                }
                cpu.ebx = TEAMS + 0x40;
                pc = 0x23_2dfe;
            }
            // One team row.
            0x23_2dfe => {
                cpu.eax = mem.u32(local(cpu, -4))?;
                let at = local(cpu, -0x90).wrapping_add(cpu.eax.wrapping_mul(4));
                cpu.ecx = mem.u32(at)?;
                cpu.eax = logic(cpu, 0);
                cpu.esi = local(cpu, -0x690);
                mem.set_u32(local(cpu, -0xc), cpu.ecx)?;
                for offset in [-0x690, -0x290, -0x490] {
                    mem.write(local(cpu, offset), 0u16.to_le_bytes())?;
                }
                return mem.call(cpu, 0x19_eae0, 0x23_2e2d);
            }
            0x23_2e2d => {
                push(cpu, mem, 0x20)?;
                cpu.edi = cpu.ebx.wrapping_sub(0x40);
                cpu.esi = pop(cpu, mem)?;
                cpu.ecx = local(cpu, -0x690);
                return mem.call(cpu, COPY_STRING, 0x23_2e3e);
            }
            0x23_2e3e => {
                cpu.ecx = mem.u32(local(cpu, -0xc))?;
                return mem.call(cpu, 0x19_6bb0, 0x23_2e46);
            }
            0x23_2e46 => {
                cpu.ecx = cpu.eax;
                cpu.eax = local(cpu, -0x290);
                return mem.call(cpu, 0x15_9130, 0x23_2e53);
            }
            0x23_2e53 => {
                push(cpu, mem, 0x10)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ecx = local(cpu, -0x290);
                cpu.edi = cpu.ebx;
                return mem.call(cpu, COPY_STRING, 0x23_2e63);
            }
            0x23_2e63 => {
                cpu.esi = mem.u32(local(cpu, -0xc))?;
                cpu.ecx = cpu.esi;
                return mem.call(cpu, 0x19_6c60, 0x23_2e6d);
            }
            0x23_2e6d => {
                mem.write(cpu.ebx.wrapping_add(0x20), (cpu.eax as u16).to_le_bytes())?;
                cpu.ecx = local(cpu, -0x490);
                cpu.eax = cpu.eax as i16 as u32;
                push(cpu, mem, cpu.ecx)?;
                mem.write(cpu.ebx.wrapping_add(0x22), (cpu.esi as u16).to_le_bytes())?;
                return mem.call(cpu, 0x15_9050, 0x23_2e84);
            }
            0x23_2e84 => {
                push(cpu, mem, 0x10)?;
                cpu.edi = cpu.ebx.wrapping_add(0x24);
                cpu.esi = pop(cpu, mem)?;
                cpu.ecx = local(cpu, -0x490);
                return mem.call(cpu, COPY_STRING, 0x23_2e95);
            }
            0x23_2e95 => {
                let at = local(cpu, -4);
                let next = mem.u32(at)?;
                let next = inc(cpu, next);
                mem.set_u32(at, next)?;
                cpu.eax = next;
                cpu.ebx = add(cpu, cpu.ebx, TEAM_ROW);
                let count = mem.u32(local(cpu, -0x10))?;
                cmp(cpu, cpu.eax, count);
                if (cpu.eax as i32) < count as i32 {
                    pc = 0x23_2dfe;
                    continue;
                }
                cpu.esi = mem.u32(TEAM_COUNT)?;
                pc = 0x23_2eb0;
            }
            // The player rows; ESI counts the players listed.
            0x23_2eb0 => {
                mem.set_u32(local(cpu, -0x10), 0)?;
                logic(cpu, 0);
                if logic(cpu, cpu.esi) as i32 <= 0 {
                    pc = 0x23_319d;
                    continue;
                }
                cpu.ebx = PLAYERS + 0x80;
                pc = 0x23_2ec1;
            }
            0x23_2ec1 => {
                cpu.eax = mem.u32(local(cpu, -0x10))?;
                let at = local(cpu, -0x50).wrapping_add(cpu.eax.wrapping_mul(4));
                cpu.eax = mem.u32(at)?;
                cpu.edi = logic(cpu, 0);
                cmp(cpu, cpu.esi, cpu.edi);
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                for offset in [-0x490, -0x290] {
                    mem.write(local(cpu, offset), (cpu.edi as u16).to_le_bytes())?;
                }
                if cpu.esi as i32 <= 0 {
                    pc = 0x23_2f01;
                    continue;
                }
                cpu.eax = cpu.ebx.wrapping_add(0x10);
                mem.set_u32(local(cpu, -0xc), cpu.eax)?;
                pc = 0x23_2ee5;
            }
            // One head-to-head entry per listed player.
            0x23_2ee5 => {
                cpu.ecx = mem.u32(local(cpu, -4))?;
                push(cpu, mem, 0)?;
                let at = local(cpu, -0x50).wrapping_add(cpu.edi.wrapping_mul(4));
                let other = mem.u32(at)?;
                push(cpu, mem, other)?;
                return mem.call(cpu, 0x19_6a50, 0x23_2ef3);
            }
            0x23_2ef3 => {
                let at = local(cpu, -0xc);
                cpu.ecx = mem.u32(at)?;
                let next = add(cpu, cpu.ecx, 4);
                mem.set_u32(at, next)?;
                cpu.edi = inc(cpu, cpu.edi);
                cmp(cpu, cpu.edi, cpu.esi);
                mem.set_u32(cpu.ecx, cpu.eax)?;
                pc = if (cpu.edi as i32) < cpu.esi as i32 {
                    0x23_2ee5
                } else {
                    0x23_2f01
                };
            }
            0x23_2f01 => {
                mem.set_u32(cpu.ebx.wrapping_sub(4), 0)?;
                mem.set_u32(cpu.ebx, 0)?;
                logic(cpu, 0);
                push(cpu, mem, 0x1f)?;
                mem.set_u8(local(cpu, -7), 0)?;
                mem.set_u8(local(cpu, -5), 0)?;
                cpu.esi = pop(cpu, mem)?;
                pc = 0x23_2f13;
            }
            // Medals 31 down to 0; the two spree ladders count once each.
            0x23_2f13 => {
                cpu.ecx = mem.u32(local(cpu, -4))?;
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x19_6a10, 0x23_2f1c);
            }
            0x23_2f1c => {
                if logic(cpu, cpu.eax) as i32 > 0 {
                    award(cpu, mem)?;
                }
                cpu.esi = dec(cpu, cpu.esi);
                if cpu.esi as i32 >= 0 {
                    pc = 0x23_2f13;
                    continue;
                }
                cpu.ecx = mem.u32(local(cpu, -4))?;
                return mem.call(cpu, 0x19_6ca0, 0x23_2f60);
            }
            0x23_2f60 => {
                push(cpu, mem, 0x20)?;
                cpu.edi = cpu.ebx.wrapping_sub(0x80);
                cpu.esi = pop(cpu, mem)?;
                cpu.ecx = cpu.eax;
                return mem.call(cpu, COPY_STRING, 0x23_2f6d);
            }
            0x23_2f6d => {
                cpu.ecx = mem.u32(local(cpu, -4))?;
                return mem.call(cpu, 0x19_6b70, 0x23_2f75);
            }
            0x23_2f75 => {
                cpu.ecx = cpu.eax;
                cpu.eax = local(cpu, -0x490);
                return mem.call(cpu, 0x15_9130, 0x23_2f82);
            }
            0x23_2f82 => {
                push(cpu, mem, 0x10)?;
                cpu.edi = cpu.ebx.wrapping_sub(0x40);
                cpu.esi = pop(cpu, mem)?;
                cpu.ecx = local(cpu, -0x490);
                return mem.call(cpu, COPY_STRING, 0x23_2f93);
            }
            0x23_2f93 => {
                cpu.edi = mem.u32(local(cpu, -4))?;
                return statistic(cpu, mem, cpu.edi, 7, 0x23_2fa2);
            }
            0x23_2fa2 | 0x23_2fb1 | 0x23_2fc0 => {
                let (id, field, resume) = match pc {
                    0x23_2fa2 => (9, 0x20, 0x23_2fb1),
                    0x23_2fb1 => (8, 0x1c, 0x23_2fc0),
                    _ => (0xb, 0x18, 0x23_2fcf),
                };
                mem.set_u32(cpu.ebx.wrapping_sub(field), cpu.eax)?;
                return statistic(cpu, mem, cpu.edi, id, resume);
            }
            0x23_2fcf => {
                cpu.ecx = cpu.edi;
                mem.set_u32(cpu.ebx.wrapping_sub(0x14), cpu.eax)?;
                return mem.call(cpu, 0x19_6bf0, 0x23_2fd9);
            }
            0x23_2fd9 => {
                let teams = mem.u8(local(cpu, -6))?;
                cmp8(cpu, teams.into(), 0);
                mem.write(cpu.ebx.wrapping_sub(0x10), (cpu.eax as u16).to_le_bytes())?;
                if teams != 0 {
                    cpu.ecx = cpu.edi;
                    return mem.call(cpu, 0x19_6d20, 0x23_2fea);
                }
                cpu.eax = logic(cpu, u32::MAX);
                pc = 0x23_2fef;
            }
            0x23_2fea | 0x23_2fef => {
                cpu.ecx = cpu.edi;
                mem.write(cpu.ebx.wrapping_sub(0xe), (cpu.eax as u16).to_le_bytes())?;
                return mem.call(cpu, 0x19_6d20, 0x23_2ffa);
            }
            0x23_2ffa => {
                cmp(cpu, cpu.eax, u32::MAX);
                cpu.eax = set_low(cpu.eax, u8::from(cpu.eax == u32::MAX));
                mem.set_u8(cpu.ebx.wrapping_sub(0xc), cpu.eax as u8)?;
                return mem.call(cpu, 0x19_a0c5, 0x23_3008);
            }
            0x23_3008 => {
                if !zero8(cpu, cpu.eax) {
                    cpu.ecx = cpu.edi;
                    return mem.call(cpu, 0x19_6da0, 0x23_3013);
                }
                cpu.eax = logic(cpu, u32::MAX);
                pc = 0x23_3013;
            }
            0x23_3013 => {
                mem.set_u32(cpu.ebx.wrapping_sub(8), cpu.eax)?;
                cpu.ecx = cpu.ebx.wrapping_add(0x50);
                cpu.eax = cpu.edi;
                return mem.call(cpu, 0x19_6d50, 0x23_3025);
            }
            0x23_3025 => {
                cpu.eax = local(cpu, -0x290);
                push(cpu, mem, cpu.eax)?;
                let team = read_word(mem, cpu.ebx.wrapping_sub(0x10))?;
                cpu.eax = team as i16 as u32;
                return mem.call(cpu, 0x15_9050, 0x23_3035);
            }
            0x23_3035 => {
                push(cpu, mem, 0x10)?;
                cpu.edi = cpu.ebx.wrapping_add(0x60);
                cpu.esi = pop(cpu, mem)?;
                cpu.ecx = local(cpu, -0x290);
                return mem.call(cpu, COPY_STRING, 0x23_3046);
            }
            0x23_3046 => {
                cpu.ecx = mem.u32(local(cpu, -4))?;
                return mem.call(cpu, 0x19_6ce0, 0x23_304e);
            }
            0x23_304e => {
                cpu.esi = cpu.eax;
                cpu.eax = mem.u32(GAME_MODE)?;
                cmp(cpu, cpu.eax, 2);
                cpu.edi = cpu.ebx.wrapping_add(0x80);
                for _ in 0..3 {
                    movsd(cpu, mem)?;
                }
                if cpu.eax == 2 {
                    return last_statistic(cpu, mem, 9, 0x23_3071);
                }
                // Each compare of the retail chain up to the matching one.
                for mode in [1, 3, 4, 7, 8, 9] {
                    cmp(cpu, cpu.eax, mode);
                    if cpu.eax == mode {
                        break;
                    }
                }
                match first_statistic(cpu.eax) {
                    Some((id, resume)) => return last_statistic(cpu, mem, id, resume),
                    None => pc = 0x23_3147,
                }
            }
            0x23_3071 => {
                let player = mem.u32(local(cpu, -4))?;
                push(cpu, mem, player)?;
                cpu.edi = logic(cpu, 0);
                cpu.eax = inc(cpu, cpu.eax);
                cpu.edi = inc(cpu, cpu.edi);
                cmp(cpu, cpu.eax, cpu.edi);
                push(cpu, mem, 0x0d)?;
                if cpu.eax as i32 > cpu.edi as i32 {
                    cpu.edi = cpu.eax;
                }
                cpu.esi = pop(cpu, mem)?;
                cpu.edx = logic(cpu, u32::MAX);
                return mem.call(cpu, STATISTIC, 0x23_3088);
            }
            0x23_3088 => {
                let player = mem.u32(local(cpu, -4))?;
                push(cpu, mem, player)?;
                // EDI is at least one, so the quotient fits.
                let dividend = cpu.eax as i32;
                let divisor = cpu.edi as i32;
                cpu.eax = (dividend / divisor) as u32;
                cpu.edx = (dividend % divisor) as u32;
                push(cpu, mem, 0x0c)?;
                pc = 0x23_3132;
            }
            0x23_30a8 | 0x23_30c5 | 0x23_30df | 0x23_30f9 | 0x23_3113 | 0x23_312d => {
                let id = match pc {
                    0x23_30a8 => 0x0f,
                    0x23_30c5 => 0x19,
                    0x23_30df => 0x1b,
                    0x23_30f9 => 0x27,
                    0x23_3113 => 0x2c,
                    _ => 0x14,
                };
                let player = mem.u32(local(cpu, -4))?;
                push(cpu, mem, player)?;
                push(cpu, mem, id)?;
                pc = 0x23_3132;
            }
            0x23_3132 => {
                cpu.edx = logic(cpu, u32::MAX);
                cpu.esi = pop(cpu, mem)?;
                mem.set_u32(cpu.ebx.wrapping_add(0x8c), cpu.eax)?;
                return mem.call(cpu, STATISTIC, 0x23_3141);
            }
            0x23_3141 => {
                mem.set_u32(cpu.ebx.wrapping_add(0x90), cpu.eax)?;
                pc = 0x23_3147;
            }
            0x23_3147 => {
                cpu.eax = logic(cpu, 0);
                push(cpu, mem, 5)?;
                for offset in [4, 8, 0xc] {
                    mem.set_u32(cpu.ebx.wrapping_add(offset), cpu.eax)?;
                }
                cpu.esi = pop(cpu, mem)?;
                pc = 0x23_3155;
            }
            // The medal counts of the three tiers, medals 5 to 38.
            0x23_3155 => return medal(cpu, mem, 4, 0x23_3160),
            0x23_3160 | 0x23_316e => {
                let (field, tier, resume) = if pc == 0x23_3160 {
                    (4, 5, 0x23_316e)
                } else {
                    (8, 6, 0x23_317c)
                };
                cpu.ecx = mem.u32(local(cpu, -4))?;
                add_memory(cpu, mem, cpu.ebx.wrapping_add(field), cpu.eax)?;
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, tier)?;
                return mem.call(cpu, MEDAL, resume);
            }
            0x23_317c => {
                add_memory(cpu, mem, cpu.ebx.wrapping_add(0xc), cpu.eax)?;
                cpu.esi = inc(cpu, cpu.esi);
                cmp(cpu, cpu.esi, 0x27);
                if (cpu.esi as i32) < 0x27 {
                    pc = 0x23_3155;
                    continue;
                }
                cpu.esi = mem.u32(TEAM_COUNT)?;
                let at = local(cpu, -0x10);
                let next = mem.u32(at)?;
                let next = inc(cpu, next);
                mem.set_u32(at, next)?;
                cpu.ebx = add(cpu, cpu.ebx, PLAYER_ROW);
                cmp(cpu, next, cpu.esi);
                pc = if (next as i32) < cpu.esi as i32 {
                    0x23_2ec1
                } else {
                    0x23_319d
                };
            }
            0x23_319d => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                pc = 0x23_31a0;
            }
            _ => {
                leave(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
}

/// `0x232f20`: adds a medal's count to the row and marks it, taking only the
/// highest of each ladder (ids 13 to 17, and 0 to 5).
fn award(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cmp(cpu, cpu.esi, 0x11);
    let mut taken = None;
    let above = cpu.esi as i32 > 0x11;
    if !above {
        cmp(cpu, cpu.esi, 0x0d);
    }
    if !above && cpu.esi as i32 >= 0x0d {
        taken = Some(local(cpu, -7));
    } else {
        cmp(cpu, cpu.esi, 5);
        if cpu.esi as i32 <= 5 && logic(cpu, cpu.esi) as i32 >= 0 {
            taken = Some(local(cpu, -5));
        }
    }
    if let Some(flag) = taken {
        let seen = mem.u8(flag)?;
        cmp8(cpu, seen.into(), 0);
        if seen != 0 {
            return add_memory(cpu, mem, cpu.ebx.wrapping_sub(4), cpu.eax);
        }
        mem.set_u8(flag, 1)?;
    }
    cpu.edx = logic(cpu, 0);
    cpu.edx = inc(cpu, cpu.edx);
    cpu.ecx = cpu.esi;
    cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
    let marks = mem.u32(cpu.ebx)? | cpu.edx;
    mem.set_u32(cpu.ebx, logic(cpu, marks))?;
    add_memory(cpu, mem, cpu.ebx.wrapping_sub(4), cpu.eax)
}

/// `push player; push id; pop esi; or edx, -1; call`.
fn statistic(cpu: &mut CpuAbi, mem: &mut Guest, player: u32, id: u32, resume: u32) -> Outcome {
    push(cpu, mem, player)?;
    push(cpu, mem, id)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.edx = logic(cpu, u32::MAX);
    mem.call(cpu, STATISTIC, resume)
}

/// The first of the mode's two statistics, for the player at `[ebp-4]`.
fn last_statistic(cpu: &mut CpuAbi, mem: &mut Guest, id: u32, resume: u32) -> Outcome {
    let player = mem.u32(local(cpu, -4))?;
    statistic(cpu, mem, player, id, resume)
}

fn medal(cpu: &mut CpuAbi, mem: &mut Guest, tier: u32, resume: u32) -> Outcome {
    cpu.ecx = mem.u32(local(cpu, -4))?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, tier)?;
    mem.call(cpu, MEDAL, resume)
}

/// ECX the report, `[esp+4]` the surface: fades the report in after two
/// seconds.
fn report_fade(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_370e => {
                frame(cpu, mem)?;
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, cpu.ecx)?;
                let hidden = mem.u8(cpu.ecx.wrapping_add(0x5ef0))?;
                cmp8(cpu, hidden.into(), 0);
                if hidden != 0 {
                    pc = 0x23_3782;
                    continue;
                }
                let started = mem.u32(cpu.ecx.wrapping_add(0x5ef4))?;
                push(cpu, mem, started)?;
                return mem.call(cpu, 0x7_5890, 0x23_3727);
            }
            0x23_3727 => {
                cpu.ecx = 2000;
                cmp(cpu, cpu.eax, cpu.ecx);
                if cpu.eax as i32 <= 2000 {
                    cpu.eax = 0xff00_0000;
                } else {
                    cpu.eax = add(cpu, cpu.eax, 2000u32.wrapping_neg());
                    if (cpu.eax as i32) < 0 {
                        cpu.eax = logic(cpu, 0);
                    } else {
                        cmp(cpu, cpu.eax, cpu.ecx);
                        cpu.eax = (cpu.eax as i32).min(2000) as u32;
                    }
                    let opaque = mem.u32(0x45_dbc0)?;
                    load_ss(cpu, 1, opaque);
                    if let Some(exit) = fade_alpha(cpu, mem)? {
                        return Ok(exit);
                    }
                    cpu.eax = mem.u32(local(cpu, -8))?;
                    cpu.eax = shl_cl(cpu, cpu.eax, 0x18);
                }
                cpu.ecx = mem.u32(local(cpu, 8))?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, 0x14_7cdb, 0x23_3782);
            }
            _ => {
                leave(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
        }
    }
}

/// `0x233750`: the elapsed milliseconds as an alpha, rounded into `[ebp-8]`.
fn fade_alpha(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    let outcome = (|| -> Result<(), Trap> {
        sse(cpu, 0x23_3750, SseOp::Cvtsi2ss, 0, cpu.eax)?;
        let scale = mem.u32(0x45_e4f0)?;
        sse(cpu, 0x23_3754, SseOp::MulSs, 0, scale)?;
        let elapsed = low_ss(cpu, 0);
        sse(cpu, 0x23_375c, SseOp::SubSs, 1, elapsed)?;
        let range = mem.u32(0x45_dc38)?;
        sse(cpu, 0x23_3760, SseOp::MulSs, 1, range)?;
        store_ss(cpu, mem, 1, local(cpu, -4))?;
        let (rounded, whole) = (local(cpu, -4), local(cpu, -8));
        x87(cpu, mem, 0x23_376d, [0xd9, 0x45, 0xfc], rounded)?;
        x87(cpu, mem, 0x23_3770, [0xdb, 0x5d, 0xf8], whole)
    })();
    match outcome {
        Ok(()) => Ok(None),
        Err(trap) => trapped(cpu, trap).map(Some),
    }
}

/// `[esp+4]` the row widget, `[esp+8]` the team: names, place and colour.
fn format_team(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_418a => {
                frame(cpu, mem)?;
                reserve(cpu, 0x30);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.edi = mem.u32(local(cpu, 8))?;
                cpu.esi = logic(cpu, 0);
                return child(cpu, mem, cpu.edi, [cpu.esi, cpu.esi, 6], 0x23_41a3);
            }
            0x23_41a3 => {
                mem.set_u32(local(cpu, 8), cpu.eax)?;
                return child(cpu, mem, cpu.edi, [cpu.esi, 1, 6], 0x23_41b2);
            }
            0x23_41b2 => {
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                return child(cpu, mem, cpu.edi, [cpu.esi, 2, 6], 0x23_41c1);
            }
            0x23_41c1 => {
                mem.set_u32(local(cpu, -8), cpu.eax)?;
                return child(cpu, mem, cpu.edi, [cpu.esi, cpu.esi, 8], 0x23_41cf);
            }
            0x23_41cf => {
                cpu.ebx = mem.u32(local(cpu, 0xc))?;
                cpu.ebx = imul(cpu, cpu.ebx, TEAM_ROW);
                mem.set_u32(local(cpu, -0xc), cpu.eax)?;
                cpu.eax = logic(cpu, 0);
                let color = read_word(mem, cpu.ebx.wrapping_add(TEAMS + 0x62))?;
                cpu.eax = set_word(cpu.eax, color);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = local(cpu, -0x24);
                return mem.call(cpu, 0x7_f720, 0x23_41ed);
            }
            0x23_41ed => {
                cpu.esi = cpu.eax;
                cpu.edi = local(cpu, -0x30);
                movsd(cpu, mem)?;
                movsd(cpu, mem)?;
                cpu.edx = local(cpu, -0x18);
                cpu.ecx = local(cpu, -0x30);
                movsd(cpu, mem)?;
                return mem.call(cpu, 0x13_18d0, 0x23_4200);
            }
            0x23_4200 => {
                for (from, to) in [(0x45_e19c, -0x14), (0x45_e198, -0x10)] {
                    let value = mem.u32(from)?;
                    load_ss(cpu, 0, value);
                    store_ss(cpu, mem, 0, local(cpu, to))?;
                }
                cpu.ecx = local(cpu, -0x24);
                return mem.call(cpu, 0x13_1a00, 0x23_4222);
            }
            // Each of the three texts, tinted with the team's colour.
            0x23_4222 => {
                cpu.esi = mem.u32(local(cpu, 8))?;
                if logic(cpu, cpu.esi) == 0 {
                    pc = 0x23_4247;
                    continue;
                }
                return text_of(cpu, mem, cpu.esi, 0x23_4230);
            }
            0x23_4230 => {
                cpu.ecx = cpu.ebx.wrapping_add(TEAMS);
                return assign(cpu, mem, 0x23_423e);
            }
            0x23_423e => {
                tint(cpu, mem)?;
                pc = 0x23_4247;
            }
            0x23_4247 => {
                cpu.esi = mem.u32(local(cpu, -4))?;
                if logic(cpu, cpu.esi) == 0 {
                    pc = 0x23_426c;
                    continue;
                }
                return text_of(cpu, mem, cpu.esi, 0x23_4255);
            }
            0x23_4255 => {
                cpu.ecx = cpu.ebx.wrapping_add(TEAMS + 0x64);
                return assign(cpu, mem, 0x23_4263);
            }
            0x23_4263 => {
                tint(cpu, mem)?;
                pc = 0x23_426c;
            }
            0x23_426c => {
                cpu.esi = mem.u32(local(cpu, -8))?;
                if logic(cpu, cpu.esi) == 0 {
                    pc = 0x23_4291;
                    continue;
                }
                return text_of(cpu, mem, cpu.esi, 0x23_427a);
            }
            0x23_427a => {
                cpu.ecx = cpu.ebx.wrapping_add(TEAMS + 0x40);
                return assign(cpu, mem, 0x23_4288);
            }
            0x23_4288 => {
                tint(cpu, mem)?;
                pc = 0x23_4291;
            }
            _ => {
                cpu.eax = mem.u32(local(cpu, -0xc))?;
                if logic(cpu, cpu.eax) != 0 {
                    cpu.edi = cpu.eax.wrapping_add(0x28);
                    cpu.esi = local(cpu, -0x30);
                    for _ in 0..3 {
                        movsd(cpu, mem)?;
                    }
                    mem.set_u8(cpu.eax.wrapping_add(0x6e), 1)?;
                }
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// Copies the colour at `[ebp-0x24]` into the widget at ESI.
fn tint(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edi = cpu.esi.wrapping_add(0x28);
    cpu.esi = local(cpu, -0x24);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    Ok(())
}

/// `[esp+4]` the row widget, `[esp+8]` the player: the scoreboard's own
/// columns. The last is a time, a count or a plain number by game mode.
fn format_score(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_42e9 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x618);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.esi = logic(cpu, 0);
                mem.set_u32(local(cpu, -0x10), cpu.ecx)?;
                cpu.ecx = mem.u32(local(cpu, 8))?;
                return child(cpu, mem, cpu.ecx, [cpu.esi, cpu.esi, 0x0a], 0x23_4306);
            }
            0x23_4306 => {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, 6)?;
                cpu.edi = cpu.eax;
                cpu.ebx = pop(cpu, mem)?;
                push(cpu, mem, cpu.ebx)?;
                cpu.ecx = cpu.edi;
                return mem.call(cpu, GET_CHILD, 0x23_4315);
            }
            0x23_4315 | 0x23_4323 | 0x23_4331 | 0x23_433f => {
                let (to, index, resume) = match pc {
                    0x23_4315 => (-0x14, 1, 0x23_4323),
                    0x23_4323 => (-0x18, 4, 0x23_4331),
                    0x23_4331 => (-0xc, 2, 0x23_433f),
                    _ => (-4, 3, 0x23_434d),
                };
                mem.set_u32(local(cpu, to), cpu.eax)?;
                return child(cpu, mem, cpu.edi, [cpu.esi, index, cpu.ebx], resume);
            }
            0x23_434d => {
                cpu.ebx = mem.u32(local(cpu, 0xc))?;
                let widget = mem.u32(local(cpu, 8))?;
                push(cpu, mem, widget)?;
                mem.set_u32(local(cpu, -8), cpu.eax)?;
                cpu.eax = cpu.ebx;
                return mem.call(cpu, 0x23_3f0f, 0x23_435d);
            }
            0x23_435d | 0x23_437f | 0x23_43a1 => {
                let (from, resume, next) = match pc {
                    0x23_435d => (-0x14, 0x23_4369, 0x23_437f),
                    0x23_437f => (-0x18, 0x23_438b, 0x23_43a1),
                    _ => (-0xc, 0x23_43ad, 0x23_43c3),
                };
                cpu.ecx = mem.u32(local(cpu, from))?;
                cmp(cpu, cpu.ecx, cpu.esi);
                if cpu.ecx == cpu.esi {
                    pc = next;
                    continue;
                }
                return text_of(cpu, mem, cpu.ecx, resume);
            }
            0x23_4369 => return row_text(cpu, mem, cpu.ebx, PLAYERS, 0x23_437f),
            0x23_438b => return row_text(cpu, mem, cpu.ebx, PLAYERS + 0xe0, 0x23_43a1),
            0x23_43ad => return row_text(cpu, mem, cpu.ebx, PLAYERS + 0x40, 0x23_43c3),
            0x23_43c3 => {
                let mut missing = false;
                for offset in [-4, -8] {
                    let widget = mem.u32(local(cpu, offset))?;
                    cmp(cpu, widget, cpu.esi);
                    missing = widget == cpu.esi;
                    if missing {
                        break;
                    }
                }
                if missing {
                    pc = 0x23_44be;
                    continue;
                }
                cpu.eax = mem.u32(GAME_MODE)?;
                cpu.edi = logic(cpu, 0);
                cmp(cpu, cpu.eax, 2);
                for offset in [-0x418, -0x218, -0x618] {
                    mem.write(local(cpu, offset), (cpu.esi as u16).to_le_bytes())?;
                }
                if cpu.eax == 2 {
                    cpu.edx = mem.u32(local(cpu, -0x10))?;
                    cpu.eax = cpu.ebx;
                    cpu.eax = imul(cpu, cpu.eax, PLAYER_ROW);
                    cpu.ebx = mem.u32(cpu.eax.wrapping_add(PLAYERS + 0x10c))?;
                    cpu.edi = mem.u32(cpu.eax.wrapping_add(PLAYERS + 0x110))?;
                    return mem.call(cpu, 0x22_eeee, 0x23_4412);
                }
                let mut scored = false;
                for mode in [1, 3, 4, 7, 8, 9] {
                    cmp(cpu, cpu.eax, mode);
                    scored = cpu.eax == mode;
                    if scored {
                        break;
                    }
                }
                if scored {
                    cpu.eax = cpu.ebx;
                    cpu.eax = imul(cpu, cpu.eax, PLAYER_ROW);
                    cpu.esi = mem.u32(cpu.eax.wrapping_add(PLAYERS + 0x10c))?;
                    cpu.edi = mem.u32(cpu.eax.wrapping_add(PLAYERS + 0x110))?;
                }
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, NUMBER)?;
                cpu.esi = local(cpu, -0x218);
                return mem.call(cpu, PRINT, 0x23_4481);
            }
            0x23_4412 => {
                cpu.esi = local(cpu, -0x418);
                cpu.ecx = 0x0b00_0736;
                return mem.call(cpu, 0x23_0134, 0x23_4422);
            }
            // Minutes and seconds.
            0x23_4422 => {
                push(cpu, mem, 60)?;
                cpu.ecx = pop(cpu, mem)?;
                let seconds = cpu.ebx as i32;
                cpu.eax = (seconds / 60) as u32;
                cpu.edx = (seconds % 60) as u32;
                cpu.esi = local(cpu, -0x218);
                push(cpu, mem, cpu.edx)?;
                push(cpu, mem, cpu.eax)?;
                cpu.eax = local(cpu, -0x418);
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, PRINT, 0x23_443e);
            }
            0x23_443e => {
                cpu.esp = add(cpu, cpu.esp, 0xc);
                pc = 0x23_4483;
            }
            0x23_4481 => {
                drop_two(cpu, mem)?;
                pc = 0x23_4483;
            }
            0x23_4483 => {
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, NUMBER)?;
                cpu.esi = local(cpu, -0x618);
                return mem.call(cpu, PRINT, 0x23_4494);
            }
            0x23_4494 => {
                drop_two(cpu, mem)?;
                let widget = mem.u32(local(cpu, -4))?;
                return text_of(cpu, mem, widget, 0x23_449e);
            }
            0x23_449e => {
                cpu.ecx = local(cpu, -0x218);
                return assign(cpu, mem, 0x23_44ac);
            }
            0x23_44ac => {
                let widget = mem.u32(local(cpu, -8))?;
                return text_of(cpu, mem, widget, 0x23_44b4);
            }
            0x23_44b4 => {
                cpu.ecx = cpu.esi;
                return assign(cpu, mem, 0x23_44be);
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// `[esp+4]` the row widget, `[esp+8]` the player: kills, assists, deaths
/// and betrayals.
fn format_kills(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_4527 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x214);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.edi = logic(cpu, 0);
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, cpu.edi)?;
                mem.set_u32(local(cpu, -0x10), cpu.ecx)?;
                cpu.ecx = mem.u32(local(cpu, 8))?;
                push(cpu, mem, 0x0a)?;
                mem.write(local(cpu, -0x214), (cpu.edi as u16).to_le_bytes())?;
                return mem.call(cpu, GET_CHILD, 0x23_454b);
            }
            0x23_454b => {
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, 6)?;
                cpu.esi = cpu.eax;
                cpu.ebx = pop(cpu, mem)?;
                push(cpu, mem, cpu.ebx)?;
                cpu.ecx = cpu.esi;
                return mem.call(cpu, GET_CHILD, 0x23_455a);
            }
            0x23_455a | 0x23_4568 | 0x23_4576 | 0x23_4584 => {
                let (to, index, resume) = match pc {
                    0x23_455a => (-0x10, 1, 0x23_4568),
                    0x23_4568 => (-0x14, 2, 0x23_4576),
                    0x23_4576 => (-0xc, 3, 0x23_4584),
                    _ => (-4, 4, 0x23_4592),
                };
                mem.set_u32(local(cpu, to), cpu.eax)?;
                return child(cpu, mem, cpu.esi, [cpu.edi, index, cpu.ebx], resume);
            }
            0x23_4592 => {
                cpu.esi = mem.u32(local(cpu, 0xc))?;
                let widget = mem.u32(local(cpu, 8))?;
                push(cpu, mem, widget)?;
                mem.set_u32(local(cpu, -8), cpu.eax)?;
                cpu.eax = cpu.esi;
                return mem.call(cpu, 0x23_3f0f, 0x23_45a2);
            }
            0x23_45a2 => {
                cpu.ecx = mem.u32(local(cpu, -0x10))?;
                cmp(cpu, cpu.ecx, cpu.edi);
                if cpu.ecx == cpu.edi {
                    pc = 0x23_45c4;
                    continue;
                }
                return text_of(cpu, mem, cpu.ecx, 0x23_45ae);
            }
            0x23_45ae => return row_text(cpu, mem, cpu.esi, PLAYERS, 0x23_45c4),
            0x23_45c4 | 0x23_45fd | 0x23_4631 | 0x23_4665 => {
                let (widget, field, resume, next) = match pc {
                    0x23_45c4 => (-0x14, 0x60, 0x23_45e6, 0x23_45fd),
                    0x23_45fd => (-0xc, 0x68, 0x23_461a, 0x23_4631),
                    0x23_4631 => (-4, 0x64, 0x23_464e, 0x23_4665),
                    _ => (-8, 0x6c, 0x23_4682, 0x23_4696),
                };
                let present = mem.u32(local(cpu, widget))?;
                cmp(cpu, present, cpu.edi);
                if pc == 0x23_45c4 {
                    cpu.ebx = NUMBER;
                }
                if present == cpu.edi {
                    pc = next;
                    continue;
                }
                cpu.esi = imul(cpu, cpu.esi, PLAYER_ROW);
                let value = mem.u32(cpu.esi.wrapping_add(PLAYERS + field))?;
                push(cpu, mem, value)?;
                cpu.esi = local(cpu, -0x214);
                push(cpu, mem, cpu.ebx)?;
                return mem.call(cpu, PRINT, resume);
            }
            0x23_45e6 | 0x23_461a | 0x23_464e | 0x23_4682 => {
                let (widget, resume) = match pc {
                    0x23_45e6 => (-0x14, 0x23_45f0),
                    0x23_461a => (-0xc, 0x23_4624),
                    0x23_464e => (-4, 0x23_4658),
                    _ => (-8, 0x23_468c),
                };
                drop_two(cpu, mem)?;
                let widget = mem.u32(local(cpu, widget))?;
                return text_of(cpu, mem, widget, resume);
            }
            0x23_45f0 | 0x23_4624 | 0x23_4658 | 0x23_468c => {
                cpu.ecx = cpu.esi;
                let resume = match pc {
                    0x23_45f0 => 0x23_45fa,
                    0x23_4624 => 0x23_462e,
                    0x23_4658 => 0x23_4662,
                    _ => 0x23_4696,
                };
                return assign(cpu, mem, resume);
            }
            0x23_45fa | 0x23_462e | 0x23_4662 => {
                cpu.esi = mem.u32(local(cpu, 0xc))?;
                pc = match pc {
                    0x23_45fa => 0x23_45fd,
                    0x23_462e => 0x23_4631,
                    _ => 0x23_4665,
                };
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// `[esp+4]` the row widget, `[esp+8]` the player: kills against and deaths
/// to the player the list at ECX selects.
fn format_versus(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_46d9 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x20c);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.ebx = logic(cpu, 0);
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.ebx)?;
                mem.set_u32(local(cpu, -4), cpu.ecx)?;
                cpu.ecx = mem.u32(local(cpu, 8))?;
                push(cpu, mem, 0x0a)?;
                mem.write(local(cpu, -0x20c), (cpu.ebx as u16).to_le_bytes())?;
                return mem.call(cpu, GET_CHILD, 0x23_46fd);
            }
            0x23_46fd => {
                cpu.edi = cpu.eax;
                return child(cpu, mem, cpu.edi, [cpu.ebx, cpu.ebx, 6], 0x23_470a);
            }
            0x23_470a => {
                cpu.esi = cpu.eax;
                return child(cpu, mem, cpu.edi, [cpu.ebx, 1, 6], 0x23_4718);
            }
            0x23_4718 => {
                mem.set_u32(local(cpu, -8), cpu.eax)?;
                return child(cpu, mem, cpu.edi, [cpu.ebx, 2, 6], 0x23_4727);
            }
            0x23_4727 => {
                mem.set_u32(local(cpu, -0xc), cpu.eax)?;
                cpu.eax = mem.u32(local(cpu, -4))?;
                return mem.call(cpu, 0x24_c447, 0x23_4732);
            }
            0x23_4732 => {
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.eax = mem.u32(local(cpu, -4))?;
                    return mem.call(cpu, 0x24_c447, 0x23_473f);
                }
                mem.set_u32(local(cpu, -4), cpu.ebx)?;
                pc = 0x23_474c;
            }
            0x23_473f => {
                cpu.eax = logic(cpu, cpu.eax & 0xffff);
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                pc = 0x23_474c;
            }
            0x23_474c => {
                cpu.edi = mem.u32(local(cpu, 0xc))?;
                let widget = mem.u32(local(cpu, 8))?;
                push(cpu, mem, widget)?;
                cpu.eax = cpu.edi;
                return mem.call(cpu, 0x23_3f0f, 0x23_4759);
            }
            0x23_4759 => {
                cmp(cpu, cpu.esi, cpu.ebx);
                if cpu.esi == cpu.ebx {
                    pc = 0x23_477a;
                    continue;
                }
                return text_of(cpu, mem, cpu.esi, 0x23_4764);
            }
            0x23_4764 => return row_text(cpu, mem, cpu.edi, PLAYERS, 0x23_477a),
            0x23_477a => {
                let widget = mem.u32(local(cpu, -8))?;
                cmp(cpu, widget, cpu.ebx);
                if widget == cpu.ebx {
                    pc = 0x23_47b2;
                    continue;
                }
                cpu.eax = mem.u32(local(cpu, -4))?;
                cpu.eax = imul(cpu, cpu.eax, PLAYER_ROW / 4);
                cpu.eax = add(cpu, cpu.eax, cpu.edi);
                return versus_number(cpu, mem, cpu.eax, 0x23_479e);
            }
            0x23_479e | 0x23_47d4 => {
                let (widget, resume) = if pc == 0x23_479e {
                    (-8, 0x23_47a8)
                } else {
                    (-0xc, 0x23_47de)
                };
                drop_two(cpu, mem)?;
                let widget = mem.u32(local(cpu, widget))?;
                return text_of(cpu, mem, widget, resume);
            }
            0x23_47a8 | 0x23_47de => {
                cpu.ecx = cpu.esi;
                let resume = if pc == 0x23_47a8 {
                    0x23_47b2
                } else {
                    0x23_47e8
                };
                return assign(cpu, mem, resume);
            }
            0x23_47b2 => {
                let widget = mem.u32(local(cpu, -0xc))?;
                cmp(cpu, widget, cpu.ebx);
                if widget == cpu.ebx {
                    pc = 0x23_47e8;
                    continue;
                }
                cpu.edi = imul(cpu, cpu.edi, PLAYER_ROW / 4);
                let other = mem.u32(local(cpu, -4))?;
                cpu.edi = add(cpu, cpu.edi, other);
                return versus_number(cpu, mem, cpu.edi, 0x23_47d4);
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// Prints head-to-head entry `index` of the player rows.
fn versus_number(cpu: &mut CpuAbi, mem: &mut Guest, index: u32, resume: u32) -> Outcome {
    let at = index.wrapping_mul(4).wrapping_add(PLAYERS + 0x90);
    let value = mem.u32(at)?;
    push(cpu, mem, value)?;
    cpu.esi = local(cpu, -0x20c);
    push(cpu, mem, NUMBER)?;
    mem.call(cpu, PRINT, resume)
}

/// The medal name strings, by medal id.
const MEDAL_NAMES: [u32; 24] = [
    0x0f00_0741,
    0x0f00_0742,
    0x0f00_0743,
    0x0f00_0744,
    0x0f00_0745,
    0x0f00_0746,
    0x0b00_0747,
    0x0e00_0748,
    0x0900_0749,
    0x0c00_074a,
    0x0e00_074b,
    0x0f00_074c,
    0x0b00_074d,
    0x1000_074e,
    0x1100_074f,
    0x1100_0750,
    0x1100_0751,
    0x1100_0752,
    0x0900_0753,
    0x1100_0754,
    0x0b00_0755,
    0x0a00_0756,
    0x1100_0757,
    0x0d00_0758,
];

/// `[esp+4]` the row widget, `[esp+8]` the player: the medal count and up to
/// eight of the earned medals' names.
fn format_medals(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_482c => {
                frame(cpu, mem)?;
                reserve(cpu, 0x470);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.ebx = logic(cpu, 0);
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.ebx)?;
                mem.set_u32(local(cpu, -0xc), cpu.ecx)?;
                cpu.ecx = mem.u32(local(cpu, 8))?;
                push(cpu, mem, 0x0a)?;
                return mem.call(cpu, GET_CHILD, 0x23_4849);
            }
            0x23_4849 => {
                cpu.esi = cpu.eax;
                return child(cpu, mem, cpu.esi, [cpu.ebx, cpu.ebx, 6], 0x23_4856);
            }
            0x23_4856 => {
                mem.set_u32(local(cpu, -0x10), cpu.eax)?;
                return child(cpu, mem, cpu.esi, [cpu.ebx, 1, 6], 0x23_4865);
            }
            0x23_4865 => {
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                return child(cpu, mem, cpu.esi, [cpu.ebx, 2, 6], 0x23_4874);
            }
            0x23_4874 => {
                cpu.edi = mem.u32(local(cpu, 0xc))?;
                let widget = mem.u32(local(cpu, 8))?;
                push(cpu, mem, widget)?;
                cpu.esi = cpu.eax;
                cpu.eax = cpu.edi;
                mem.set_u32(local(cpu, -8), cpu.esi)?;
                return mem.call(cpu, 0x23_3f0f, 0x23_4886);
            }
            0x23_4886 => {
                cpu.ecx = mem.u32(local(cpu, -0x10))?;
                cmp(cpu, cpu.ecx, cpu.ebx);
                if cpu.ecx == cpu.ebx {
                    pc = 0x23_48a8;
                    continue;
                }
                return text_of(cpu, mem, cpu.ecx, 0x23_4892);
            }
            0x23_4892 => return row_text(cpu, mem, cpu.edi, PLAYERS, 0x23_48a8),
            0x23_48a8 => {
                let widget = mem.u32(local(cpu, -4))?;
                cmp(cpu, widget, cpu.ebx);
                if widget == cpu.ebx {
                    pc = 0x23_48e9;
                    continue;
                }
                cpu.eax = cpu.edi;
                cpu.eax = imul(cpu, cpu.eax, PLAYER_ROW);
                let count = mem.u32(cpu.eax.wrapping_add(PLAYERS + 0x7c))?;
                push(cpu, mem, count)?;
                cpu.esi = local(cpu, -0x270);
                push(cpu, mem, NUMBER)?;
                mem.write(cpu.esi, (cpu.ebx as u16).to_le_bytes())?;
                return mem.call(cpu, PRINT, 0x23_48d2);
            }
            0x23_48d2 => {
                drop_two(cpu, mem)?;
                let widget = mem.u32(local(cpu, -4))?;
                return text_of(cpu, mem, widget, 0x23_48dc);
            }
            0x23_48dc => {
                cpu.ecx = cpu.esi;
                return assign(cpu, mem, 0x23_48e6);
            }
            0x23_48e6 => {
                cpu.esi = mem.u32(local(cpu, -8))?;
                pc = 0x23_48e9;
            }
            0x23_48e9 => {
                cmp(cpu, cpu.esi, cpu.ebx);
                if cpu.esi == cpu.ebx {
                    pc = 0x23_4a53;
                    continue;
                }
                cpu.edi = imul(cpu, cpu.edi, PLAYER_ROW);
                cpu.eax = cpu.edi.wrapping_add(PLAYERS + 0x80);
                let earned = mem.u32(cpu.eax)?;
                cmp(cpu, earned, cpu.ebx);
                mem.set_u32(local(cpu, 0xc), cpu.eax)?;
                if earned == cpu.ebx {
                    pc = 0x23_4a50;
                    continue;
                }
                push(cpu, mem, 0x17)?;
                for offset in [-0x470, -0x270] {
                    mem.write(local(cpu, offset), (cpu.ebx as u16).to_le_bytes())?;
                }
                mem.set_u32(local(cpu, 8), cpu.ebx)?;
                for (offset, name) in (0..).step_by(4).zip(MEDAL_NAMES) {
                    mem.set_u32(local(cpu, offset - 0x70), name)?;
                }
                cpu.edi = pop(cpu, mem)?;
                pc = 0x23_49c4;
            }
            // Medals 23 down to 0, joined into the string at [ebp-0x270].
            0x23_49c4 => {
                let listed = mem.u32(local(cpu, 8))?;
                cmp(cpu, listed, 8);
                if listed as i32 >= 8 {
                    pc = 0x23_4a30;
                    continue;
                }
                cpu.edx = logic(cpu, 0);
                cpu.edx = inc(cpu, cpu.edx);
                cpu.ecx = cpu.edi;
                cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
                let earned = mem.u32(cpu.eax)?;
                if logic(cpu, earned & cpu.edx) == 0 {
                    pc = 0x23_4a2d;
                    continue;
                }
                let listed = mem.u32(local(cpu, 8))?;
                cmp(cpu, listed, cpu.ebx);
                if listed == cpu.ebx {
                    pc = 0x23_49f3;
                    continue;
                }
                cpu.ecx = 0x100;
                cpu.edx = 0x42_d494;
                cpu.eax = local(cpu, -0x270);
                return mem.call(cpu, 0x13_fa70, 0x23_49ef);
            }
            0x23_49ef => {
                mem.write(local(cpu, -0x72), (cpu.ebx as u16).to_le_bytes())?;
                pc = 0x23_49f3;
            }
            0x23_49f3 => {
                cpu.edx = mem.u32(local(cpu, -0xc))?;
                return mem.call(cpu, 0x22_eeee, 0x23_49fb);
            }
            0x23_49fb => {
                let at = local(cpu, -0x70).wrapping_add(cpu.edi.wrapping_mul(4));
                cpu.ecx = mem.u32(at)?;
                cpu.esi = local(cpu, -0x470);
                return mem.call(cpu, 0x23_0134, 0x23_4a0a);
            }
            0x23_4a0a => {
                cpu.ecx = 0x100;
                cpu.edx = local(cpu, -0x470);
                cpu.eax = local(cpu, -0x270);
                return mem.call(cpu, 0x13_fa70, 0x23_4a20);
            }
            0x23_4a20 => {
                let at = local(cpu, 8);
                let listed = mem.u32(at)?;
                let listed = inc(cpu, listed);
                mem.set_u32(at, listed)?;
                cpu.esi = mem.u32(local(cpu, -8))?;
                cpu.eax = mem.u32(local(cpu, 0xc))?;
                mem.write(local(cpu, -0x72), (cpu.ebx as u16).to_le_bytes())?;
                pc = 0x23_4a2d;
            }
            0x23_4a2d => {
                cpu.edi = dec(cpu, cpu.edi);
                pc = if cpu.edi as i32 >= 0 {
                    0x23_49c4
                } else {
                    0x23_4a30
                };
            }
            0x23_4a30 => {
                let listed = mem.u32(local(cpu, 8))?;
                cmp(cpu, listed, cpu.ebx);
                if listed as i32 <= cpu.ebx as i32 {
                    pc = 0x23_4a50;
                    continue;
                }
                return text_of(cpu, mem, cpu.esi, 0x23_4a3c);
            }
            0x23_4a3c => {
                cpu.ecx = local(cpu, -0x270);
                return assign(cpu, mem, 0x23_4a4a);
            }
            0x23_4a4a => {
                mem.set_u8(cpu.esi.wrapping_add(0x6e), 1)?;
                pc = 0x23_4a53;
            }
            0x23_4a50 => {
                mem.set_u8(cpu.esi.wrapping_add(0x6e), cpu.ebx as u8)?;
                pc = 0x23_4a53;
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// `[esp+4]` the row widget, `[esp+8]` the player: shots hit, fired, the
/// percentage and headshots.
fn format_accuracy(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x23_4a97 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x418);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.edi = logic(cpu, 0);
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, cpu.edi)?;
                mem.set_u32(local(cpu, -0x18), cpu.ecx)?;
                cpu.ecx = mem.u32(local(cpu, 8))?;
                push(cpu, mem, 0x0a)?;
                mem.write(local(cpu, -0x218), (cpu.edi as u16).to_le_bytes())?;
                return mem.call(cpu, GET_CHILD, 0x23_4abb);
            }
            0x23_4abb => {
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, 6)?;
                cpu.esi = cpu.eax;
                cpu.ebx = pop(cpu, mem)?;
                push(cpu, mem, cpu.ebx)?;
                cpu.ecx = cpu.esi;
                return mem.call(cpu, GET_CHILD, 0x23_4aca);
            }
            0x23_4aca | 0x23_4ad8 | 0x23_4ae6 | 0x23_4af4 => {
                let (to, index, resume) = match pc {
                    0x23_4aca => (-0x14, 1, 0x23_4ad8),
                    0x23_4ad8 => (-0x10, 2, 0x23_4ae6),
                    0x23_4ae6 => (-0xc, 3, 0x23_4af4),
                    _ => (-8, 4, 0x23_4b02),
                };
                mem.set_u32(local(cpu, to), cpu.eax)?;
                return child(cpu, mem, cpu.esi, [cpu.edi, index, cpu.ebx], resume);
            }
            0x23_4b02 => {
                cpu.ebx = mem.u32(local(cpu, 0xc))?;
                let widget = mem.u32(local(cpu, 8))?;
                push(cpu, mem, widget)?;
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                cpu.eax = cpu.ebx;
                return mem.call(cpu, 0x23_3f0f, 0x23_4b12);
            }
            0x23_4b12 => {
                cpu.ecx = mem.u32(local(cpu, -0x14))?;
                cmp(cpu, cpu.ecx, cpu.edi);
                if cpu.ecx == cpu.edi {
                    pc = 0x23_4b34;
                    continue;
                }
                return text_of(cpu, mem, cpu.ecx, 0x23_4b1e);
            }
            0x23_4b1e => return row_text(cpu, mem, cpu.ebx, PLAYERS, 0x23_4b34),
            0x23_4b34 | 0x23_4b6b => {
                let (widget, field, resume, next) = if pc == 0x23_4b34 {
                    (-0x10, 0x88, 0x23_4b57, 0x23_4b6b)
                } else {
                    (-0xc, 0x84, 0x23_4b8e, 0x23_4ba2)
                };
                let present = mem.u32(local(cpu, widget))?;
                cmp(cpu, present, cpu.edi);
                if present == cpu.edi {
                    pc = next;
                    continue;
                }
                cpu.eax = cpu.ebx;
                cpu.eax = imul(cpu, cpu.eax, PLAYER_ROW);
                return accuracy_number(cpu, mem, cpu.eax, field, resume);
            }
            0x23_4b57 | 0x23_4b8e | 0x23_4c44 => {
                let (widget, resume) = match pc {
                    0x23_4b57 => (-0x10, 0x23_4b61),
                    0x23_4b8e => (-0xc, 0x23_4b98),
                    _ => (-4, 0x23_4c4e),
                };
                drop_two(cpu, mem)?;
                let widget = mem.u32(local(cpu, widget))?;
                return text_of(cpu, mem, widget, resume);
            }
            0x23_4b61 | 0x23_4b98 | 0x23_4c19 | 0x23_4c4e => {
                cpu.ecx = cpu.esi;
                let resume = match pc {
                    0x23_4b61 => 0x23_4b6b,
                    0x23_4b98 => 0x23_4ba2,
                    0x23_4c19 => 0x23_4c23,
                    _ => 0x23_4c58,
                };
                return assign(cpu, mem, resume);
            }
            0x23_4ba2 => {
                let widget = mem.u32(local(cpu, -8))?;
                cmp(cpu, widget, cpu.edi);
                if widget == cpu.edi {
                    pc = 0x23_4c23;
                    continue;
                }
                cpu.eax = cpu.ebx;
                cpu.eax = imul(cpu, cpu.eax, PLAYER_ROW);
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(PLAYERS + 0x84))?;
                cmp(cpu, cpu.ecx, cpu.edi);
                mem.write(local(cpu, -0x418), (cpu.edi as u16).to_le_bytes())?;
                mem.set_u32(local(cpu, 8), cpu.edi)?;
                if cpu.ecx as i32 > cpu.edi as i32 {
                    if let Some(exit) = percentage(cpu, mem)? {
                        return Ok(exit);
                    }
                    mem.set_u32(local(cpu, 8), cpu.eax)?;
                }
                cpu.edx = mem.u32(local(cpu, -0x18))?;
                return mem.call(cpu, 0x22_eeee, 0x23_4bea);
            }
            0x23_4bea => {
                cpu.esi = local(cpu, -0x218);
                cpu.ecx = 0x1100_0759;
                return mem.call(cpu, 0x23_0134, 0x23_4bfa);
            }
            0x23_4bfa => {
                let percent = mem.u32(local(cpu, 8))?;
                push(cpu, mem, percent)?;
                cpu.eax = local(cpu, -0x218);
                push(cpu, mem, cpu.eax)?;
                cpu.esi = local(cpu, -0x418);
                return mem.call(cpu, PRINT, 0x23_4c0f);
            }
            0x23_4c0f => {
                drop_two(cpu, mem)?;
                let widget = mem.u32(local(cpu, -8))?;
                return text_of(cpu, mem, widget, 0x23_4c19);
            }
            0x23_4c23 => {
                let widget = mem.u32(local(cpu, -4))?;
                cmp(cpu, widget, cpu.edi);
                if widget == cpu.edi {
                    pc = 0x23_4c58;
                    continue;
                }
                cpu.ebx = imul(cpu, cpu.ebx, PLAYER_ROW);
                return accuracy_number(cpu, mem, cpu.ebx, 0x8c, 0x23_4c44);
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

fn accuracy_number(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    row: u32,
    field: u32,
    resume: u32,
) -> Outcome {
    let value = mem.u32(row.wrapping_add(PLAYERS + field))?;
    push(cpu, mem, value)?;
    cpu.esi = local(cpu, -0x218);
    push(cpu, mem, NUMBER)?;
    mem.call(cpu, PRINT, resume)
}

/// `0x234bc3`: EAX the row's hits as a percentage of the ECX shots.
fn percentage(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    let outcome = (|| -> Result<(), Trap> {
        let hits = mem.u32(cpu.eax.wrapping_add(PLAYERS + 0x88))?;
        sse(cpu, 0x23_4bc3, SseOp::Cvtsi2ss, 0, hits)?;
        let hundred = mem.u32(0x44_5420)?;
        sse(cpu, 0x23_4bcb, SseOp::MulSs, 0, hundred)?;
        sse(cpu, 0x23_4bd3, SseOp::Cvtsi2ss, 1, cpu.ecx)?;
        let shots = low_ss(cpu, 1);
        sse(cpu, 0x23_4bd7, SseOp::DivSs, 0, shots)?;
        let args = [u128::from(low_ss(cpu, 0))];
        let result = ir::interp::sse_op(&mut cpu.mxcsr, SseOp::Cvttss2si, &args).map_err(|_| {
            Trap::Raised {
                pc: 0x23_4bdb,
                code: ShimEvent::SIMD_EXCEPTION,
            }
        })?;
        cpu.eax = result as u32;
        Ok(())
    })();
    match outcome {
        Ok(()) => Ok(None),
        Err(trap) => trapped(cpu, trap).map(Some),
    }
}

/// ESI the screen, `[esp+4]` for the base constructor.
fn construct_variant_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let this = cpu.esi;
    let screen = |offset: u32| this.wrapping_add(offset);
    match pc {
        0x2c_9eb4 => {
            push(cpu, mem, cpu.edi)?;
            let argument = stack(cpu, mem, 8)?;
            push(cpu, mem, argument)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x24_bb00, 0x2c_9ec0)
        }
        0x2c_9ec0 => {
            for value in [0x24_abae, 0x0f, 0x80] {
                push(cpu, mem, value)?;
            }
            cpu.eax = screen(0x88);
            push(cpu, mem, cpu.eax)?;
            mem.set_u32(cpu.esi, 0x45_d768)?;
            mem.call(cpu, 0x2_0670, 0x2c_9ede)
        }
        0x2c_9ede => {
            for offset in [0x49a0, 0x49a4] {
                mem.u32(screen(offset))?;
                mem.set_u32(screen(offset), u32::MAX)?;
            }
            cpu.eax = logic(cpu, 0);
            for offset in [0x49a8, 0x49a9, 0x49aa] {
                mem.set_u8(screen(offset), 0)?;
            }
            mem.set_u32(screen(0x499c), 1)?;
            cpu.edi = screen(0x49ac);
            for offset in [8, 4, 0xc] {
                mem.set_u32(cpu.edi.wrapping_add(offset), 0)?;
            }
            push(cpu, mem, 0x0c)?;
            push(cpu, mem, 0x45_d7c0)?;
            cpu.eax = 0x1066;
            mem.set_u32(cpu.edi, 0x45_bdb0)?;
            mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.esi)?;
            mem.set_u32(cpu.edi.wrapping_add(0x14), 0x2c_a284)?;
            mem.call(cpu, 0x1a_480d, 0x2c_9f3a)
        }
        0x2c_9f3a => {
            mem.set_u32(screen(0x70), cpu.eax)?;
            mem.call(cpu, 0x16_b790, 0x2c_9f42)
        }
        0x2c_9f42 => {
            cpu.ecx = screen(0x84);
            cpu.edx = cpu.edi;
            mem.call(cpu, 0x22_f4cd, 0x2c_9f4f)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.edi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// `[esp+4]` the row widget, ECX the screen: the variant's name.
fn format_variant(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x2c_9ff4 => {
                frame(cpu, mem)?;
                reserve(cpu, 0x104);
                for value in [cpu.ebx, cpu.esi, cpu.edi] {
                    push(cpu, mem, value)?;
                }
                cpu.edi = mem.u32(local(cpu, 8))?;
                cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
                cpu.ebx = cpu.ecx;
                return child(cpu, mem, cpu.edi, [0, 0, 6], 0x2c_a015);
            }
            0x2c_a015 => {
                mem.set_u32(local(cpu, 8), cpu.eax)?;
                return child(cpu, mem, cpu.edi, [0, 2, 8], 0x2c_a025);
            }
            0x2c_a025 => {
                cmp(cpu, cpu.esi, u32::MAX);
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                if cpu.esi == u32::MAX {
                    pc = 0x2c_a08a;
                    continue;
                }
                let list = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                let data = mem.u32(list.wrapping_add(0x44))?;
                cpu.esi = logic(cpu, cpu.esi & 0xffff);
                cpu.ecx = cpu.esi.wrapping_mul(3);
                cpu.eax = data.wrapping_add(cpu.ecx.wrapping_mul(4));
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax == u32::MAX {
                    cpu.edi = mem.u32(local(cpu, 8))?;
                    if logic(cpu, cpu.edi) == 0 {
                        pc = 0x2c_a07f;
                        continue;
                    }
                    push(cpu, mem, 0x1200_01db)?;
                    return mem.call(cpu, 0x25_3b1a, 0x2c_a058);
                }
                cpu.ebx = mem.u32(local(cpu, 8))?;
                if logic(cpu, cpu.ebx) == 0 {
                    pc = 0x2c_a07f;
                    continue;
                }
                cpu.esi = local(cpu, -0x104);
                cpu.edx = cpu.eax;
                return mem.call(cpu, 0x21_5b50, 0x2c_a06e);
            }
            0x2c_a06e => return text_of(cpu, mem, cpu.ebx, 0x2c_a075),
            0x2c_a075 => {
                cpu.ecx = cpu.esi;
                return assign(cpu, mem, 0x2c_a07f);
            }
            0x2c_a058 | 0x2c_a07f => {
                cpu.eax = mem.u32(local(cpu, -4))?;
                if logic(cpu, cpu.eax) != 0 {
                    mem.set_u8(cpu.eax.wrapping_add(0x6e), 0)?;
                }
                pc = 0x2c_a08a;
            }
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// ECX the screen: lists the variants of its game type.
fn fill_variants(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x2c_a0d9 => {
                frame(cpu, mem)?;
                cpu.eax = 0x42d4;
                return mem.call(cpu, 0x32_0560, 0x2c_a0e6);
            }
            0x2c_a0e6 => {
                for value in [cpu.ebx, cpu.esi, cpu.edi, 1] {
                    push(cpu, mem, value)?;
                }
                cpu.eax = local(cpu, -0x42d4);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = local(cpu, -4);
                cpu.ebx = cpu.ecx;
                push(cpu, mem, cpu.eax)?;
                let category = mem.u32(cpu.ebx.wrapping_add(0x499c))?;
                push(cpu, mem, category)?;
                cpu.edi = 0x1065;
                cpu.eax = cpu.ebx;
                mem.set_u32(local(cpu, -4), cpu.edi)?;
                return mem.call(cpu, 0x1a_2c81, 0x2c_a10d);
            }
            0x2c_a10d => {
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, 0x21_5900, 0x2c_a113);
            }
            0x2c_a113 => {
                cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                return mem.call(cpu, 0x16_b7a0, 0x2c_a11b);
            }
            0x2c_a11b => {
                cpu.esi = cpu.ebx.wrapping_add(0x808);
                cpu.ecx = cpu.edi;
                cpu.eax = logic(cpu, u32::MAX);
                cpu.edi = cpu.esi;
                rep_stosd(cpu, mem)?;
                let ungrouped = mem.u8(cpu.ebx.wrapping_add(0x49a8))?;
                cmp8(cpu, ungrouped.into(), 0);
                if ungrouped == 0 {
                    pc = 0x2c_a15c;
                    continue;
                }
                cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                return mem.call(cpu, 0x16_b840, 0x2c_a13b);
            }
            // The row that creates a new variant.
            0x2c_a13b => {
                cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.eax = logic(cpu, cpu.eax & 0xffff).wrapping_mul(3);
                let row = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
                cpu.eax = row;
                mem.u32(row.wrapping_add(4))?;
                mem.set_u32(row.wrapping_add(4), u32::MAX)?;
                mem.write(row.wrapping_add(2), 0u16.to_le_bytes())?;
                logic(cpu, 0);
                mem.set_u32(row.wrapping_add(8), 0x1b00_0289)?;
                pc = 0x2c_a15c;
            }
            0x2c_a15c => {
                mem.set_u32(local(cpu, -8), 0)?;
                logic(cpu, 0);
                let count = read_word(mem, local(cpu, -4))?;
                sub_flags(cpu, count.into(), 0x1065, 16);
                if count < 0x1065 {
                    cpu.eax = count.into();
                    mem.set_u32(local(cpu, -0xc), cpu.eax)?;
                } else {
                    mem.set_u32(local(cpu, -0xc), 0x1065)?;
                }
                let count = mem.u32(local(cpu, -0xc))?;
                cmp(cpu, count, 0);
                if count as i32 <= 0 {
                    pc = 0x2c_a21b;
                    continue;
                }
                mem.set_u32(local(cpu, -4), cpu.esi)?;
                pc = 0x2c_a185;
            }
            0x2c_a185 => {
                cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                return mem.call(cpu, 0x16_b840, 0x2c_a18d);
            }
            0x2c_a18d => {
                cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                let data = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.ecx = data;
                cpu.edi = mem.u32(local(cpu, -8))?;
                mem.set_u32(local(cpu, -0x10), cpu.eax)?;
                cpu.eax = logic(cpu, cpu.eax & 0xffff);
                cpu.eax = cpu.eax.wrapping_mul(3);
                cpu.esi = data.wrapping_add(cpu.eax.wrapping_mul(4));
                cpu.edi = local(cpu, -0x42d4).wrapping_add(cpu.edi.wrapping_mul(4));
                cpu.eax = mem.u32(cpu.edi)?;
                mem.write(cpu.esi.wrapping_add(2), 0u16.to_le_bytes())?;
                logic(cpu, 0);
                mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
                mem.set_u32(cpu.esi.wrapping_add(8), 0x0400_021c)?;
                cpu.edx = mem.u32(cpu.edi)?;
                cpu.eax = local(cpu, -0x140);
                return mem.call(cpu, 0x21_2bc0, 0x2c_a1c9);
            }
            0x2c_a1c9 => {
                if !zero8(cpu, cpu.eax) {
                    cpu.eax = mem.u32(cpu.edi)?;
                    cpu.eax = shr(cpu, cpu.eax, 0x15);
                    if !zero8(cpu, cpu.eax & 1) {
                        let level = mem.u8(local(cpu, -0x13d))?;
                        cpu.ecx = set_low(cpu.ecx, level);
                        logic8(cpu, level.into());
                        let signed = level as i8;
                        if signed < 0 {
                            cpu.eax = logic(cpu, 0);
                        } else {
                            cmp8(cpu, level.into(), 100);
                            cpu.eax = signed.min(100) as u32;
                        }
                        cpu.ecx = signed as u32;
                        cmp(cpu, cpu.eax, cpu.ecx);
                        if cpu.eax == cpu.ecx {
                            return mem.call(cpu, 0x19_fd00, 0x2c_a1fd);
                        }
                    }
                }
                pc = 0x2c_a200;
            }
            0x2c_a1fd => {
                mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
                pc = 0x2c_a200;
            }
            0x2c_a200 => {
                cpu.eax = mem.u32(local(cpu, -0x10))?;
                cpu.ecx = mem.u32(local(cpu, -4))?;
                let at = local(cpu, -8);
                let next = mem.u32(at)?;
                let next = inc(cpu, next);
                mem.set_u32(at, next)?;
                let cursor = local(cpu, -4);
                add_memory(cpu, mem, cursor, 4)?;
                mem.set_u32(cpu.ecx, cpu.eax)?;
                cpu.eax = mem.u32(at)?;
                let count = mem.u32(local(cpu, -0xc))?;
                cmp(cpu, cpu.eax, count);
                pc = if (cpu.eax as i32) < count as i32 {
                    0x2c_a185
                } else {
                    0x2c_a21b
                };
            }
            0x2c_a21b => return mem.call(cpu, 0x24_c0c4, 0x2c_a220),
            _ => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
}

/// ECX the screen, `[esp+4]` the controller, `[esp+8]` the selected row.
fn select_variant(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x2c_a284 => {
                push(cpu, mem, cpu.ebp)?;
                cpu.ebp = cpu.esp.wrapping_sub(0x70);
                reserve(cpu, 0x250);
                cpu.eax = mem.u32(local(cpu, 0x7c))?;
                cpu.eax = mem.u32(cpu.eax)?;
                cmp(cpu, cpu.eax, u32::MAX);
                push(cpu, mem, cpu.ebx)?;
                cpu.ebx = cpu.ecx;
                if cpu.eax == u32::MAX {
                    pc = 0x2c_a4c5;
                    continue;
                }
                let list = mem.u32(cpu.ebx.wrapping_add(0x70))?;
                let data = mem.u32(list.wrapping_add(0x44))?;
                cpu.ecx = data;
                cpu.eax = logic(cpu, cpu.eax & 0xffff);
                push(cpu, mem, cpu.esi)?;
                cpu.eax = cpu.eax.wrapping_mul(3);
                cpu.esi = data.wrapping_add(cpu.eax.wrapping_mul(4));
                cpu.edx = mem.u32(cpu.esi.wrapping_add(4))?;
                cmp(cpu, cpu.edx, u32::MAX);
                push(cpu, mem, cpu.edi)?;
                if cpu.edx == u32::MAX {
                    pc = 0x2c_a3ba;
                    continue;
                }
                let flag = mem.u8(cpu.ebx.wrapping_add(0x49a8))?;
                cmp8(cpu, flag.into(), 0);
                if flag != 0 {
                    cpu.eax = shr(cpu, cpu.edx, 0x15);
                    if !zero8(cpu, cpu.eax & 1) {
                        pc = 0x2c_a3ba;
                        continue;
                    }
                }
                let state = read_word(mem, cpu.esi.wrapping_add(2))?;
                sub_flags(cpu, state.into(), 0xffff, 16);
                if state == 0xffff {
                    pc = 0x2c_a38d;
                    continue;
                }
                cpu.eax = local(cpu, -0xe0);
                return mem.call(cpu, 0x21_2bc0, 0x2c_a2eb);
            }
            0x2c_a2eb => {
                if zero8(cpu, cpu.eax) {
                    // The file does not load: ask to delete it.
                    mem.set_u8(cpu.ebx.wrapping_add(0x49aa), 1)?;
                    cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
                    mem.set_u32(DELETING_PROFILE, cpu.eax)?;
                    pc = 0x2c_a393;
                    continue;
                }
                let playing = mem.u8(cpu.ebx.wrapping_add(0x49a8))?;
                cmp8(cpu, playing.into(), 0);
                if playing != 0 {
                    cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
                    push(cpu, mem, 0x4c)?;
                    cpu.ecx = pop(cpu, mem)?;
                    push(cpu, mem, 0x2b_aae7)?;
                    cpu.esi = local(cpu, -0xe0);
                    cpu.edi = EDITED_VARIANT;
                    push(cpu, mem, 4)?;
                    mem.set_u32(EDITED_PROFILE, cpu.eax)?;
                    rep_movsd(cpu, mem)?;
                    push(cpu, mem, 3)?;
                    pc = 0x2c_a331;
                    continue;
                }
                let playlist = mem.u8(cpu.ebx.wrapping_add(0x49a9))?;
                cmp8(cpu, playlist.into(), 0);
                if playlist != 0 {
                    for value in [0x2b_b31d, 4, 5] {
                        push(cpu, mem, value)?;
                    }
                    pc = 0x2c_a331;
                    continue;
                }
                cpu.eax = local(cpu, -0xe0);
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, 0x19_a728, 0x2c_a367);
            }
            0x2c_a331 => {
                cpu.eax = mem.u32(local(cpu, 0x78))?;
                cpu.eax = mem.u32(cpu.eax)?;
                mem.set_u32(local(cpu, 0x5c), 0)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                cpu.edx = logic(cpu, 0);
                cpu.edx = inc(cpu, cpu.edx);
                cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
                cpu.eax = set_word(cpu.eax, 0);
                logic(cpu, 0);
                cpu.ecx = local(cpu, 0x50);
                push(cpu, mem, cpu.edx)?;
                cpu.edx = logic(cpu, 0);
                return mem.call(cpu, 0x14_9f49, 0x2c_a350);
            }
            0x2c_a350 => {
                cpu.eax = cpu.ecx;
                push(cpu, mem, cpu.eax)?;
                return virtual_call(cpu, mem, cpu.ebp, 0x6c, 0x2c_a356);
            }
            0x2c_a367 => {
                push(cpu, mem, 3)?;
                cpu.edx = cpu.ebx;
                return mem.call(cpu, 0x22_eeee, 0x2c_a370);
            }
            0x2c_a370 => {
                cpu.ecx = cpu.eax;
                return mem.call(cpu, 0x22_e957, 0x2c_a377);
            }
            0x2c_a38d => {
                mem.set_u32(DELETING_PROFILE, cpu.edx)?;
                pc = 0x2c_a393;
            }
            0x2c_a393 => {
                cpu.eax = mem.u32(local(cpu, 0x78))?;
                cpu.eax = mem.u32(cpu.eax)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                push(cpu, mem, 0)?;
                cpu.edx = logic(cpu, 0);
                push(cpu, mem, 0)?;
                cpu.edx = inc(cpu, cpu.edx);
                push(cpu, mem, 0x2c_b001)?;
                cpu.edx = shl_cl(cpu, cpu.edx, cpu.ecx);
                for value in [cpu.edx, 4, 0x79, 1] {
                    push(cpu, mem, value)?;
                }
                return mem.call(cpu, 0x19_b5af, 0x2c_a3b5);
            }
            0x2c_a3ba => {
                mem.set_u32(VARIANT_FILE, 0)?;
                logic(cpu, 0);
                cpu.eax = local(cpu, -0x1e0);
                push(cpu, mem, cpu.eax)?;
                let category = mem.u32(cpu.ebx.wrapping_add(0x499c))?;
                push(cpu, mem, category)?;
                return mem.call(cpu, 0x21_5f40, 0x2c_a3d3);
            }
            0x2c_a3d3 => {
                if zero8(cpu, cpu.eax) {
                    pc = 0x2c_a4b2;
                    continue;
                }
                cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x499c))?;
                cpu.eax = local(cpu, -0x1e0);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = mem.u32(local(cpu, 0x78))?;
                cpu.eax = mem.u32(cpu.eax)?;
                let user = mem.u32(cpu.eax.wrapping_add(4))?;
                push(cpu, mem, user)?;
                return mem.call(cpu, 0x21_2380, 0x2c_a3f5);
            }
            0x2c_a3f5 => {
                cpu.edi = cpu.eax;
                cmp(cpu, cpu.edi, u32::MAX);
                if cpu.edi == u32::MAX {
                    pc = 0x2c_a4b2;
                    continue;
                }
                cpu.esi = mem.u32(cpu.esi.wrapping_add(4))?;
                cmp(cpu, cpu.esi, u32::MAX);
                cpu.eax = local(cpu, -0xe0);
                if cpu.esi != u32::MAX {
                    cpu.edx = cpu.esi;
                    return mem.call(cpu, 0x21_2bc0, 0x2c_a46e);
                }
                cpu.edx = cpu.edi;
                return mem.call(cpu, 0x21_2bc0, 0x2c_a415);
            }
            // A new variant of the built-in the row names.
            0x2c_a415 => {
                if zero8(cpu, cpu.eax) {
                    pc = 0x2c_a4b2;
                    continue;
                }
                mem.set_u32(EDITED_PROFILE, cpu.edi)?;
                push(cpu, mem, 0x4c)?;
                cpu.ecx = pop(cpu, mem)?;
                cpu.esi = local(cpu, -0xe0);
                cpu.edi = EDITED_VARIANT;
                rep_movsd(cpu, mem)?;
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x499c))?;
                push(cpu, mem, EDITED_VARIANT)?;
                return mem.call(cpu, 0x14_89b5, 0x2c_a443);
            }
            0x2c_a443 => {
                push(cpu, mem, 0x20)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ecx = local(cpu, -0xdc);
                cpu.edi = EDITED_VARIANT + 4;
                return mem.call(cpu, COPY_STRING, 0x2c_a456);
            }
            0x2c_a456 => {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                cpu.eax = EDITED_VARIANT;
                return mem.call(cpu, 0x21_6a50, 0x2c_a462);
            }
            0x2c_a462 => {
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, 5)?;
                pc = 0x2c_a4a3;
            }
            0x2c_a46e => {
                if zero8(cpu, cpu.eax) {
                    pc = 0x2c_a4b2;
                    continue;
                }
                push(cpu, mem, 0x4c)?;
                cpu.ecx = pop(cpu, mem)?;
                mem.set_u32(EDITED_PROFILE, cpu.edi)?;
                push(cpu, mem, 0x20)?;
                cpu.esi = local(cpu, -0xe0);
                cpu.edi = EDITED_VARIANT;
                rep_movsd(cpu, mem)?;
                let flags = mem.u8(EDITED_VARIANT)? & 0xfe;
                mem.set_u8(EDITED_VARIANT, flags)?;
                logic8(cpu, flags.into());
                push(cpu, mem, EDITED_VARIANT + 4)?;
                cpu.eax = EDITED_VARIANT;
                return mem.call(cpu, 0x21_6a50, 0x2c_a4a0);
            }
            0x2c_a4a0 => {
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, 7)?;
                pc = 0x2c_a4a3;
            }
            0x2c_a4a3 => {
                cpu.eax = mem.u32(local(cpu, 0x78))?;
                cpu.eax = mem.u32(cpu.eax)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                return mem.call(cpu, 0x23_8c69, 0x2c_a4b0);
            }
            0x2c_a4b2 => {
                cpu.eax = logic(cpu, 0);
                let screen = read_word(mem, cpu.ebx.wrapping_add(8))?;
                cpu.eax = set_word(cpu.eax, screen);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = mem.u32(VARIANT_FILE)?;
                return mem.call(cpu, 0x14_8aa3, 0x2c_a4c3);
            }
            0x2c_a356 | 0x2c_a377 | 0x2c_a3b5 | 0x2c_a4b0 | 0x2c_a4c3 => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                pc = 0x2c_a4c5;
            }
            _ => {
                cpu.ebx = pop(cpu, mem)?;
                cpu.ebp = add(cpu, cpu.ebp, 0x70);
                leave(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
        }
    }
}

/// EAX the screen: the selected variant's description, icon and buttons.
fn describe_variant(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    loop {
        match pc {
            0x2c_af0f => {
                frame(cpu, mem)?;
                reserve(cpu, 0x110);
                push(cpu, mem, cpu.esi)?;
                cpu.esi = cpu.eax;
                cpu.eax = cpu.esi.wrapping_add(0x614);
                return mem.call(cpu, 0x24_c447, 0x2c_af26);
            }
            0x2c_af26 => {
                cmp(cpu, cpu.eax, u32::MAX);
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x684))?;
                if cpu.eax == u32::MAX || logic(cpu, cpu.ecx) == 0 {
                    pc = 0x2c_affe;
                    continue;
                }
                let data = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.ecx = data;
                cpu.eax = logic(cpu, cpu.eax & 0xffff);
                push(cpu, mem, cpu.ebx)?;
                cpu.eax = cpu.eax.wrapping_mul(3);
                cpu.ebx = data.wrapping_add(cpu.eax.wrapping_mul(4));
                if logic(cpu, cpu.ebx) == 0 {
                    pc = 0x2c_affd;
                    continue;
                }
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, 0)?;
                push(cpu, mem, 6)?;
                cpu.edi = pop(cpu, mem)?;
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, cpu.edi)?;
                cpu.ecx = cpu.esi;
                return mem.call(cpu, GET_CHILD, 0x2c_af63);
            }
            0x2c_af63 => {
                mem.set_u32(local(cpu, -0x10), cpu.eax)?;
                return child(cpu, mem, cpu.esi, [0, 2, 8], 0x2c_af73);
            }
            0x2c_af73 => {
                mem.set_u32(local(cpu, -8), cpu.eax)?;
                return child(cpu, mem, cpu.esi, [0, 3, cpu.edi], 0x2c_af82);
            }
            0x2c_af82 => {
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                return child(cpu, mem, cpu.esi, [0, 4, cpu.edi], 0x2c_af91);
            }
            0x2c_af91 => {
                mem.set_u32(local(cpu, -0xc), cpu.eax)?;
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
                cpu.ecx = set_low(cpu.ecx, 0);
                logic8(cpu, 0);
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.eax = shr(cpu, cpu.eax, 0x15);
                    if !zero8(cpu, cpu.eax & 1) {
                        inc8_flags(cpu, cpu.ecx as u8);
                        cpu.ecx = set_low(cpu.ecx, (cpu.ecx as u8).wrapping_add(1));
                    }
                }
                cpu.eax = mem.u32(local(cpu, -0x10))?;
                if logic(cpu, cpu.eax) != 0 {
                    mem.set_u8(cpu.eax.wrapping_add(0x6e), cpu.ecx as u8)?;
                }
                cpu.eax = mem.u32(local(cpu, -8))?;
                if logic(cpu, cpu.eax) != 0 {
                    mem.set_u8(cpu.eax.wrapping_add(0x6e), 0)?;
                }
                cpu.edi = mem.u32(local(cpu, -4))?;
                if logic(cpu, cpu.edi) == 0 {
                    pc = 0x2c_afed;
                    continue;
                }
                cpu.edx = mem.u32(cpu.ebx.wrapping_add(4))?;
                cmp(cpu, cpu.edx, u32::MAX);
                if cpu.edx == u32::MAX {
                    push(cpu, mem, 0x1200_01db)?;
                    return mem.call(cpu, 0x25_3b65, 0x2c_afd5);
                }
                cpu.esi = local(cpu, -0x110);
                return mem.call(cpu, 0x21_5b50, 0x2c_afe2);
            }
            0x2c_afe2 => {
                cpu.eax = cpu.esi;
                cpu.esi = mem.u32(local(cpu, -4))?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, 0x25_3af2, 0x2c_afed);
            }
            0x2c_afd5 | 0x2c_afed => {
                cpu.edi = mem.u32(local(cpu, -0xc))?;
                if logic(cpu, cpu.edi) == 0 {
                    pc = 0x2c_affc;
                    continue;
                }
                let name = mem.u32(cpu.ebx.wrapping_add(8))?;
                push(cpu, mem, name)?;
                return mem.call(cpu, 0x25_3b65, 0x2c_affc);
            }
            0x2c_affc => {
                cpu.edi = pop(cpu, mem)?;
                pc = 0x2c_affd;
            }
            0x2c_affd => {
                cpu.ebx = pop(cpu, mem)?;
                pc = 0x2c_affe;
            }
            _ => {
                cpu.esi = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
}

/// `push` the three arguments; `ecx = widget; call` the child lookup.
fn child(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    widget: u32,
    arguments: [u32; 3],
    resume: u32,
) -> Outcome {
    for value in arguments {
        push(cpu, mem, value)?;
    }
    cpu.ecx = widget;
    mem.call(cpu, GET_CHILD, resume)
}

/// `call [table + slot]`.
fn virtual_call(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Outcome {
    let target = mem.u32(table.wrapping_add(slot))?;
    mem.call(cpu, target, resume)
}

/// Asks the widget for its text interface.
fn text_of(cpu: &mut CpuAbi, mem: &mut Guest, widget: u32, resume: u32) -> Outcome {
    cpu.ecx = widget;
    cpu.eax = mem.u32(widget)?;
    virtual_call(cpu, mem, cpu.eax, 0x3c, resume)
}

/// Gives the interface in EAX the string in ECX.
fn assign(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.edx = mem.u32(cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = cpu.eax;
    virtual_call(cpu, mem, cpu.edx, 4, resume)
}

/// [`assign`] with the string at `base` in player `player`'s row.
fn row_text(cpu: &mut CpuAbi, mem: &mut Guest, player: u32, base: u32, resume: u32) -> Outcome {
    cpu.ecx = player;
    cpu.ecx = imul(cpu, cpu.ecx, PLAYER_ROW);
    cpu.ecx = add(cpu, cpu.ecx, base);
    assign(cpu, mem, resume)
}

/// `pop ecx; pop ecx` after a call with two stack arguments.
fn drop_two(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.ecx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(())
}

enum Trap {
    Memory(GuestFault),
    /// The guest exception the instruction at `pc` raises, by its
    /// `ShimEvent` code.
    Raised {
        pc: u32,
        code: u32,
    },
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

/// Leaves the CPU at the faulting instruction for [`finish`] to record.
fn trapped(cpu: &mut CpuAbi, trap: Trap) -> Outcome {
    match trap {
        Trap::Memory(fault) => Err(fault),
        Trap::Raised { pc, code } => {
            cpu.eip = pc;
            Ok(if code == ShimEvent::UNMODELLED {
                TransferAbi::stop(code)
            } else {
                TransferAbi::fault(code)
            })
        }
    }
}

/// Records the exception a body trapped on as generated code does. No body
/// otherwise returns a fault.
fn finish(cpu: &CpuAbi, ctx: &mut ExecCtx, outcome: Outcome) -> Outcome {
    let Ok(transfer) = outcome else {
        return outcome;
    };
    if !matches!(transfer.kind, abi::FAULT | abi::STOP) {
        return outcome;
    }
    let arg = if transfer.event_id == ShimEvent::FP_ERROR {
        u32::from(cpu.x87.status)
    } else {
        0
    };
    let pc = cpu.eip;
    let backtrace = ctx.backtrace(pc);
    Ok(match ShimEvent::decode(transfer.event_id, arg) {
        ShimEvent::Exception(exception) => TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        ShimEvent::Stop(reason) => TransferAbi::stop(ctx.emit(Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason,
            backtrace,
        })),
        ShimEvent::Unknown { .. } => transfer,
    })
}

/// A scalar SSE instruction at `pc`, with the results, MXCSR flags and #XM of
/// the reference semantics.
fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Result<(), Trap> {
    let args = [u128::from_le_bytes(cpu.xmm[register]), source.into()];
    let code = ShimEvent::SIMD_EXCEPTION;
    let result =
        ir::interp::sse_op(&mut cpu.mxcsr, op, &args).map_err(|_| Trap::Raised { pc, code })?;
    cpu.xmm[register] = result.to_le_bytes();
    Ok(())
}

struct X87Memory<'a>(&'a mut Guest, Option<GuestFault>);

impl recomp::x87::Mem for X87Memory<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.0.read_bytes(addr, buf, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.0.write_bytes(addr, data, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }
}

/// An x87 instruction with an `[ebp+disp8]` operand at `operand`.
fn x87(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    bytes: [u8; 3],
    operand: u32,
) -> Result<(), Trap> {
    // A pending #MF precedes even a fault on the operand.
    if cpu.x87.status & ir::x87::SW_ES != 0 {
        let code = ShimEvent::FP_ERROR;
        return Err(Trap::Raised { pc, code });
    }
    let ins = Decoder::with_ip(32, &bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut state = lifted::cpu::to_interp(cpu);
    let mut io = X87Memory(mem, None);
    if recomp::x87::exec(&mut state, &mut io, &ins).is_err() {
        return Err(match io.1 {
            Some(fault) => Trap::Memory(fault),
            None => Trap::Raised {
                pc,
                code: ShimEvent::UNMODELLED,
            },
        });
    }
    cpu.x87 = lifted::cpu::from_interp(&state).x87;
    cpu.x87.instruction_pointer = pc;
    cpu.x87.instruction_selector = ir::x87::GUEST_CS;
    cpu.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    cpu.x87.data_pointer = operand;
    cpu.x87.data_selector = ir::x87::GUEST_DS;
    Ok(())
}

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn set_flags(cpu: &mut CpuAbi, mask: u32, value: u32, defined: u32) {
    cpu.eflags = (cpu.eflags & !mask) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !mask) | defined;
}

fn result_flags(result: u32, sign: u32) -> u32 {
    u32::from(result == 0) * ZF
        + u32::from(result & sign != 0) * SF
        + u32::from((result as u8).count_ones() % 2 == 0) * PF
}

/// `inc`/`dec` of any width: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, sign: u32, overflow: bool) {
    let flags = result_flags(result, sign) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x8000_0000);
    result
}

fn inc8_flags(cpu: &mut CpuAbi, a: u8) {
    let result = a.wrapping_add(1);
    step_flags(cpu, a.into(), result.into(), 0x80, a == 0x7f);
}

/// `imul r, b`: only CF and OF are defined.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    set_flags(cpu, STATUS, u32::from(cut) * (CF | OF), CF | OF);
    product as u32
}

/// `shl r, cl`: a zero count keeps every flag; OF is defined only for one.
fn shl_cl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
    let overflow = count == 1 && (result >> 31) != carry;
    let flags = result_flags(result, 1 << 31) | carry * CF | u32::from(overflow) * OF;
    let defined = CF | PF | ZF | SF | u32::from(count == 1) * OF;
    set_flags(cpu, STATUS, flags, defined);
    result
}

/// `shr r, count` for counts from 2 to 31.
fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a >> count;
    let carry = (a >> (count - 1)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
    result
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// A byte logic result, sign from bit 7.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

/// `test r8, r8` of the low byte: whether it is zero.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic8(cpu, value);
    value as u8 == 0
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `add [at], value`.
fn add_memory(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    let old = mem.u32(at)?;
    mem.set_u32(at, old.wrapping_add(value))?;
    add_flags(cpu, old, value);
    Ok(())
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
}

fn set_low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

fn set_word(value: u32, word: u16) -> u32 {
    (value & !0xffff) | u32::from(word)
}

fn read_word(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

/// `push ebp; mov ebp, esp`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `sub esp, size`.
fn reserve(cpu: &mut CpuAbi, size: u32) {
    sub_flags(cpu, cpu.esp, size, 32);
    cpu.esp = cpu.esp.wrapping_sub(size);
}

fn leave(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

/// The stack slot `offset` bytes from EBP.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

/// The argument or other dword `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// The step the direction flag gives a dword string instruction.
fn direction(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(direction(cpu));
    cpu.edi = cpu.edi.wrapping_add(direction(cpu));
    Ok(())
}

fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        movsd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(direction(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

/// A `movss` load clears the upper lanes.
fn load_ss(cpu: &mut CpuAbi, register: usize, value: u32) {
    cpu.xmm[register] = u128::from(value).to_le_bytes();
}

fn low_ss(cpu: &CpuAbi, register: usize) -> u32 {
    let [a, b, c, d, ..] = cpu.xmm[register];
    u32::from_le_bytes([a, b, c, d])
}

fn store_ss(cpu: &CpuAbi, mem: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    mem.set_u32(at, low_ss(cpu, register))
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown postgame method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate postgame method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected postgame method at {entry:#x}"
        );
        let (entry, run) = (site.entry, site.run);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let outcome = run(entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, outcome)
        });
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            let outcome = run(pc, cpu, &mut ctx.memory());
            finish(cpu, ctx, outcome)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
