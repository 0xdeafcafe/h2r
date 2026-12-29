//! The campaign and multiplayer level records of the globals tag, and the map
//! files of the cache partition that hold them.
//!
//! Each body takes the program counter it runs from: the entry, or a
//! continuation after one of its calls.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:level_record";
pub(crate) const NAME: &str = "Level and map record";

/// The scenario globals and the game globals, whose `+0x170` and `+0x178`
/// blocks list the campaign and multiplayer levels.
const SCENARIO: u32 = 0x4e_0350;
const GLOBALS: u32 = 0x4e_034c;
/// The level select's two data arrays.
const MP_ARRAY: u32 = 0x4e_e4e4;
const CAMPAIGN_ARRAY: u32 = 0x4e_e4e8;
/// The map file table: the open slot, then six records of `0x804` bytes.
const MAP_FILES: u32 = 0x55_7c90;
/// The map copier's state.
const COPY_STATE: u32 = 0x55_bd04;
/// The flush thread's handle and the event it was started for.
const FLUSH_THREAD: u32 = 0x55_bd18;
const FLUSH_EVENT: u32 = 0x55_bd1c;
/// Ranges of map slots and their sizes, five records of 12 bytes.
const SLOT_SIZES: u32 = 0x44_8f98;

const SCENARIO_LEVEL: u32 = 0x19_c270;
const MP_LEVEL: u32 = 0x19_c5f0;
const STRRCHR: u32 = 0x32_1fa0;
const DOWNLOADED_MAP: u32 = 0x19_bfd0;
const FIND_FIRST: u32 = 0x08_d5a0;
const FIND_NEXT: u32 = 0x08_d620;
const VSNPRINTF: u32 = 0x32_1980;
const SPRINTF: u32 = 0x11_c9c0;
const SNPRINTF: u32 = 0x32_03e0;
const DEBUG_PRINT: u32 = 0x0b_66f0;
const STRSTR: u32 = 0x32_18f0;
const STRTOK: u32 = 0x32_1940;
const SHORT_PATH: u32 = 0x21_4d40;
const CANONICAL: u32 = 0x21_4db0;
const FAILED_MAP: u32 = 0x21_4060;
const NEWER_SLOT: u32 = 0x21_4ac0;
const SLOT_SIZE: u32 = 0x21_4c90;
const SLOT_PATH: u32 = 0x21_4cc0;
const DELETE_RANGE: u32 = 0x21_38f0;
const OPEN_ALL: u32 = 0x21_3970;
const HEADER_VERIFY: u32 = 0x12_2870;
const SLEEP: u32 = 0x2d_2084;
const BUSY: u32 = 0x12_0b50;

type Exit = Result<TransferAbi, GuestFault>;
type Step = Result<(), GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body.
    hash: u64,
    run: Run,
    resumes: &'static [u32],
    targets: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u64, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes: &[],
        targets: &[],
    }
}

impl Site {
    const fn calling(mut self, targets: &'static [u32], resumes: &'static [u32]) -> Self {
        self.targets = targets;
        self.resumes = resumes;
        self
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x12_2c70, 117, 0x8d2d_24ba_fbd8_5bf7, next_tag).calling(&[0x12_2d00], &[0x12_2cb2]),
    site(0x12_2d60, 76, 0x4a2b_7196_7bf3_ee48, blocking_read).calling(&[0x21_3760, SLEEP], &[0x12_2d7d, 0x12_2d95]),
    site(0x19_bd50, 97, 0x38f3_c892_114f_4650, dispose_levels).calling(&[], &[0x19_bd76, 0x19_bda4]),
    site(0x19_c120, 109, 0x0e87_3ffc_297d_7d73, downloaded_maps)
        .calling(&[FIND_FIRST, DOWNLOADED_MAP, FIND_NEXT], &[0x19_c155, 0x19_c16b, 0x19_c17f]),
    site(0x19_c1d0, 21, 0x3ec5_6530_f975_163d, dispose_from_old_map),
    site(0x19_c320, 286, 0xdc7b_a9b0_93f2_4657, level_from_path).calling(&[STRRCHR], &[0x19_c3b3, 0x19_c3cc]),
    site(0x19_c4e0, 147, 0xda1d_13bf_e7f1_aed7, highest_campaign_map),
    site(0x19_c580, 112, 0x7c20_a960_bb06_a042, default_multiplayer_map),
    site(0x19_c5f0, 120, 0x6cf9_2d73_b0f3_d2f3, multiplayer_level),
    site(0x19_c670, 37, 0x9de6_b012_f76c_f088, campaign_handles),
    site(0x19_c7c0, 14, 0x87dc_b068_6306_3c89, level_index_after),
    site(0x19_c7d0, 11, 0xc02a_b9de_e6ca_326d, compare_level_indices),
    site(0x19_c970, 44, 0x2f25_5498_b3cf_da59, level_path).calling(&[MP_LEVEL, SCENARIO_LEVEL], &[0x19_c97e, 0x19_c98f]),
    site(0x19_c9a0, 61, 0x0731_c57d_ad41_ee22, sort_multiplayer_map).calling(&[MP_LEVEL, MP_LEVEL], &[0x19_c9ad, 0x19_c9bb]),
    site(0x19_c9e0, 34, 0xe181_5411_9552_626f, print_level).calling(&[VSNPRINTF], &[0x19_c9f5]),
    site(0x21_36c0, 155, 0xfd8d_4e48_af1e_a3a5, initialize)
        .calling(&[0x33_039a, 0x11_ca80, DELETE_RANGE, OPEN_ALL], &[0x21_3706, 0x21_370b, 0x21_3724, 0x21_3748]),
    site(0x21_3800, 144, 0xa818_49e6_11de_f845, read_header_from_dvd).calling(
        &[CANONICAL, 0x2d_2750, 0x2d_2241, HEADER_VERIFY, 0x2d_1f3a],
        &[0x21_3820, 0x21_3839, 0x21_3853, 0x21_3866, 0x21_3876],
    ),
    site(0x21_3890, 90, 0x0eda_e197_de25_a57c, block_until_idle).calling(&[BUSY, SLEEP], &[0x21_38c9, 0x21_38d5, 0x21_38da]),
    site(0x21_38f0, 124, 0x15cd_7b0f_9798_dafd, delete_maps).calling(
        &[SPRINTF, 0x2d_6b6b, 0x2d_1d66],
        &[0x21_3926, 0x21_3931, 0x21_3948, 0x21_3953, 0x21_3961],
    ),
    site(0x21_3ef0, 20, 0x80d3_a986_0ecb_c47d, load_action).calling(&[0x21_3e30, 0x21_3e90], &[0x21_3ef7]),
    site(0x21_3fa0, 49, 0x928d_a371_a25b_b3b2, wait_for_flush).calling(&[0x21_41f0], &[0x21_3fc5]),
    site(0x21_3fe0, 78, 0x12ab_2531_62c9_f14b, start_flush).calling(&[0x12_d520, 0x12_d400], &[0x21_3ff8, 0x21_401d]),
    site(0x21_4030, 38, 0xc282_14ed_7046_bad2, stop_flush).calling(&[0x12_d520], &[0x21_4040]),
    site(0x21_4060, 145, 0x921b_8014_400c_a19f, find_failed_map).calling(&[CANONICAL], &[0x21_407f]),
    site(0x21_4100, 174, 0xc668_20b1_4726_3c09, record_failure).calling(
        &[CANONICAL, FAILED_MAP, 0x33_14b0],
        &[0x21_4121, 0x21_412a, 0x21_4187, 0x21_41a1],
    ),
    site(0x21_41b0, 23, 0x94a9_eff0_862e_61e2, clear_failure).calling(&[FAILED_MAP], &[0x21_41b6]),
    site(0x21_41d0, 24, 0x1e90_a0f6_4a08_dff5, has_terminal_failure).calling(&[FAILED_MAP], &[0x21_41d5]),
    site(0x21_4990, 35, 0xd2ee_c6c5_532f_f0e9, halt_copy),
    site(0x21_49c0, 150, 0x3218_63ad_4aec_8e11, read_header).calling(
        &[SLOT_PATH, 0x1a_0f10, SLEEP, HEADER_VERIFY],
        &[0x21_49f5, 0x21_4a16, 0x21_4a2b, 0x21_4a42],
    ),
    site(0x21_4a60, 92, 0xba96_e8e5_83fe_9a6b, find_map).calling(&[CANONICAL, 0x11_c920], &[0x21_4a7d, 0x21_4a8f]),
    site(0x21_4ac0, 180, 0x114e_4e0b_da35_1ef7, slot_is_better).calling(
        &[0x33_03f3, 0x33_1598, SLOT_SIZE],
        &[0x21_4ad0, 0x21_4b26, 0x21_4b3b, 0x21_4b44, 0x21_4b4f, 0x21_4b5e],
    ),
    site(0x21_4b80, 147, 0x5be2_1904_22dc_cbc0, find_free_map).calling(&[NEWER_SLOT], &[0x21_4bff]),
    site(0x21_4c30, 60, 0x3b5b_ec67_c6b5_7abe, shared_record),
    site(0x21_4c70, 29, 0x9e6e_8c37_2f3b_0ded, shared_index),
    site(0x21_4c90, 45, 0x770b_c90a_ad99_54ba, slot_size),
    site(0x21_4cc0, 123, 0x68e9_7c65_1e97_76e1, slot_path).calling(&[SNPRINTF, SPRINTF], &[0x21_4cf4, 0x21_4d34]),
    site(0x21_4d40, 110, 0xd35d_c03e_d117_805f, strip_suffix)
        .calling(&[SNPRINTF, STRSTR, STRTOK], &[0x21_4d4c, 0x21_4d5e, 0x21_4d75]),
    site(0x21_4db0, 135, 0xb253_565e_3864_900d, canonical_path).calling(
        &[SHORT_PATH, DEBUG_PRINT, STRRCHR],
        &[0x21_4de7, 0x21_4df6, 0x21_4e08, 0x21_4e1d, 0x21_4e2c],
    ),
    site(0x21_4e40, 134, 0x9662_4451_54ed_b426, map_names_equal).calling(&[CANONICAL], &[0x21_4e68, 0x21_4e78]),
];

fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

fn minus_one(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, u32::MAX);
    u32::MAX
}

fn test(cpu: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(cpu, v);
    v
}

fn test8(cpu: &mut CpuAbi, v: u32) -> u8 {
    logic_flags(cpu, v as u8 as i8 as u32);
    v as u8
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `cmp a, b` of signed dwords, answering `a <= b`.
fn not_above(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    cmp(cpu, a, b);
    a as i32 <= b as i32
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let (carry, known) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, a, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | known;
    a.wrapping_sub(1)
}

fn add_esp(cpu: &mut CpuAbi, n: u32) {
    cpu.esp = add(cpu, cpu.esp, n);
}

fn sub_esp(cpu: &mut CpuAbi, n: u32) {
    cmp(cpu, cpu.esp, n);
    cpu.esp = cpu.esp.wrapping_sub(n);
}

fn low(reg: &mut u32, byte: u8) {
    *reg = *reg & !0xff | u32::from(byte);
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

fn rep_stos(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = at(cpu.edi, step(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

fn rep_movs(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    while cpu.ecx != 0 {
        let word = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, word)?;
        cpu.esi = at(cpu.esi, step(cpu));
        cpu.edi = at(cpu.edi, step(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

enum Names {
    LevelPath,
    FailedMap,
    MapPair,
}

/// Retail inlines `strcmp` with three register assignments. A fault on the
/// right byte must leave the preceding loads visible.
fn compare(cpu: &mut CpuAbi, mem: &Guest, names: Names) -> Result<u32, GuestFault> {
    loop {
        for offset in [0, 1] {
            let (left, byte, saved) = match names {
                Names::FailedMap => (&mut cpu.ecx, &mut cpu.eax, &mut cpu.edx),
                _ => (&mut cpu.eax, &mut cpu.edx, &mut cpu.ecx),
            };
            let x = mem.u8(at(*left, offset))?;
            low(byte, x);
            let right = at(cpu.esi, offset);
            let y = if matches!(names, Names::LevelPath) {
                low(saved, x);
                mem.u8(right)?
            } else {
                let y = mem.u8(right)?;
                low(&mut cpu.ebx, y);
                low(saved, x);
                y
            };
            if x != y {
                // The two SBBs leave -1 or +1 before the caller's TEST.
                let order = if x < y { u32::MAX } else { 1 };
                sub_flags(cpu, 0, order.wrapping_neg(), 32);
                return Ok(order);
            }
            if offset == 1 {
                *left = at(*left, 2);
                cpu.esi = at(cpu.esi, 2);
            }
            test8(cpu, x.into());
            if x == 0 {
                return Ok(0);
            }
        }
    }
}

fn pointer(cpu: &mut CpuAbi, mem: &Guest, block: u32, holder: u32) -> Result<u32, GuestFault> {
    Ok(if test(cpu, block) == 0 {
        zero(cpu)
    } else {
        mem.u32(at(holder, 4))?
    })
}

fn dispose_from_old_map(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.ecx = mem.u32(CAMPAIGN_ARRAY)?;
    cpu.edx = mem.u32(MP_ARRAY)?;
    zero(cpu);
    low(&mut cpu.eax, 0);
    mem.set_u8(at(cpu.ecx, 0x29), 0)?;
    mem.set_u8(at(cpu.edx, 0x29), 0)?;
    mem.ret(cpu, 0)
}

fn multiplayer_level(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(GLOBALS)?;
    cpu.eax = mem.u32(at(cpu.ebp, 0x178))?;
    cpu.ecx = pointer(cpu, mem, cpu.eax, at(cpu.ebp, 0x178))?;
    cpu.eax = zero(cpu);
    if test(cpu, cpu.ecx) != 0 {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(at(cpu.ecx, 0x10))?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = zero(cpu);
        if test(cpu, cpu.ebx) as i32 > 0 {
            cpu.eax = mem.u32(at(cpu.ebp, 0x178))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = zero(cpu);
            let found = loop {
                cpu.edx = pointer(cpu, mem, cpu.eax, at(cpu.ebp, 0x178))?;
                cpu.ecx = zero(cpu);
                if test(cpu, cpu.edx) != 0 && !not_above(cpu, mem.u32(at(cpu.edx, 0x10))?, 0) {
                    cpu.ecx = mem.u32(at(cpu.edx, 0x14))?;
                    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
                }
                cpu.edx = mem.u32(at(cpu.esp, 0x14))?;
                let id = mem.u32(cpu.ecx)?;
                cmp(cpu, id, cpu.edx);
                if id == cpu.edx {
                    break true;
                }
                cpu.edi = inc(cpu, cpu.edi);
                cpu.esi = add(cpu, cpu.esi, 0xc64);
                cmp(cpu, cpu.edi, cpu.ebx);
                if cpu.edi as i32 >= cpu.ebx as i32 {
                    break false;
                }
            };
            if found {
                cpu.eax = cpu.ecx;
            }
            cpu.esi = pop(cpu, mem)?;
            if !found {
                cpu.edi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                cpu.eax = zero(cpu);
                cpu.ebp = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn default_multiplayer_map(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(GLOBALS)?;
    let block = at(cpu.edi, 0x178);
    cpu.ecx = mem.u32(block)?;
    cpu.eax = minus_one(cpu);
    'none: {
        if test(cpu, cpu.ecx) == 0 {
            break 'none;
        }
        cpu.ecx = mem.u32(at(block, 4))?;
        if test(cpu, cpu.ecx) == 0 {
            break 'none;
        }
        cpu.ecx = mem.u32(at(cpu.ecx, 0x10))?;
        if test(cpu, cpu.ecx) as i32 <= 0 {
            break 'none;
        }
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(block)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = zero(cpu);
        cpu.ebx = cpu.ecx;
        loop {
            cpu.edx = pointer(cpu, mem, cpu.ebp, block)?;
            cpu.ecx = zero(cpu);
            if test(cpu, cpu.edx) != 0 && !not_above(cpu, mem.u32(at(cpu.edx, 0x10))?, 0) {
                cpu.ecx = mem.u32(at(cpu.edx, 0x14))?;
                cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
            }
            cpu.ecx = mem.u32(cpu.ecx)?;
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx != u32::MAX {
                cmp(cpu, cpu.eax, u32::MAX);
                let lower = cpu.eax == u32::MAX || {
                    cmp(cpu, cpu.ecx, cpu.eax);
                    (cpu.ecx as i32) < cpu.eax as i32
                };
                if lower {
                    cpu.eax = cpu.ecx;
                }
            }
            cpu.esi = add(cpu, cpu.esi, 0xc64);
            cpu.ebx = dec(cpu, cpu.ebx);
            if cpu.ebx == 0 {
                break;
            }
        }
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn highest_campaign_map(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(SCENARIO)?;
    cpu.ecx = zero(cpu);
    test(cpu, cpu.ebp);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(GLOBALS)?;
    if cpu.ebp != 0 && test(cpu, cpu.edi) != 0 {
        cpu.eax = mem.u32(at(cpu.edi, 0x170))?;
        cpu.ecx = pointer(cpu, mem, cpu.eax, at(cpu.edi, 0x170))?;
    }
    cpu.eax = minus_one(cpu);
    'none: {
        if test(cpu, cpu.ecx) == 0 {
            break 'none;
        }
        cpu.ecx = mem.u32(cpu.ecx)?;
        if test(cpu, cpu.ecx) as i32 <= 0 {
            break 'none;
        }
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = zero(cpu);
        cpu.ebx = cpu.ecx;
        loop {
            cpu.edx = zero(cpu);
            if test(cpu, cpu.ebp) != 0 && test(cpu, cpu.edi) != 0 {
                cpu.ecx = mem.u32(at(cpu.edi, 0x170))?;
                cpu.edx = pointer(cpu, mem, cpu.ecx, at(cpu.edi, 0x170))?;
            }
            cpu.ecx = zero(cpu);
            if test(cpu, cpu.edx) != 0 && !not_above(cpu, mem.u32(cpu.edx)?, 0) {
                cpu.ecx = mem.u32(at(cpu.edx, 4))?;
                cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
            }
            cpu.edx = mem.u32(at(cpu.esp, 0x14))?;
            let campaign = mem.u32(cpu.ecx)?;
            cmp(cpu, campaign, cpu.edx);
            if campaign == cpu.edx {
                cpu.ecx = mem.u32(at(cpu.ecx, 4))?;
                cmp(cpu, cpu.ecx, u32::MAX);
                if cpu.ecx != u32::MAX && not_above(cpu, cpu.eax, cpu.ecx) {
                    cpu.eax = cpu.ecx;
                }
            }
            cpu.esi = add(cpu, cpu.esi, 0x108);
            cpu.ebx = dec(cpu, cpu.ebx);
            if cpu.ebx == 0 {
                break;
            }
        }
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn campaign_handles(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(GLOBALS)?;
    let block = at(cpu.eax, 0x178);
    cpu.ecx = mem.u32(block)?;
    cpu.ecx = pointer(cpu, mem, cpu.ecx, block)?;
    cpu.eax = zero(cpu);
    if test(cpu, cpu.ecx) != 0 {
        cpu.eax = mem.u32(CAMPAIGN_ARRAY)?;
    }
    mem.ret(cpu, 0)
}

fn level_index_after(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    let right = mem.u32(at(cpu.esp, 8))?;
    cmp(cpu, cpu.eax, right);
    let above = cpu.eax as i32 > right as i32;
    low(&mut cpu.eax, u8::from(above));
    mem.ret(cpu, 0xc)
}

fn compare_level_indices(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    let right = mem.u32(at(cpu.esp, 8))?;
    cmp(cpu, cpu.eax, right);
    cpu.eax = cpu.eax.wrapping_sub(right);
    mem.ret(cpu, 0xc)
}

fn level_path(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let field = match pc {
        0x19_c970 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = zero(cpu);
            cmp(cpu, cpu.eax, u32::MAX);
            push(cpu, mem, cpu.ecx)?;
            return if cpu.eax == u32::MAX {
                mem.call(cpu, MP_LEVEL, 0x19_c97e)
            } else {
                push(cpu, mem, cpu.eax)?;
                mem.call(cpu, SCENARIO_LEVEL, 0x19_c98f)
            };
        }
        0x19_c97e => 0xb4c,
        _ => 8,
    };
    if test(cpu, cpu.eax) == 0 {
        cpu.eax = cpu.esi;
    } else {
        cpu.eax = add(cpu, cpu.eax, field);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn sort_multiplayer_map(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x19_c9a0 => {
            cpu.eax = mem.u32(at(cpu.esp, 4))?;
            cpu.ecx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, MP_LEVEL, 0x19_c9ad)
        }
        0x19_c9ad => {
            cpu.edx = mem.u32(at(cpu.esp, 0xc))?;
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(cpu.edx)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, MP_LEVEL, 0x19_c9bb)
        }
        _ => {
            cpu.ecx = mem.u32(at(cpu.esi, 0xc4c))?;
            cpu.eax = mem.u32(at(cpu.eax, 0xc4c))?;
            cmp(cpu, cpu.ecx, cpu.eax);
            let (left, right) = (cpu.ecx as i32, cpu.eax as i32);
            cpu.esi = pop(cpu, mem)?;
            if left > right {
                cpu.eax = 1;
            } else {
                cpu.edx = zero(cpu);
                cmp(cpu, cpu.ecx, cpu.eax);
                low(&mut cpu.edx, u8::from(left >= right));
                cpu.edx = dec(cpu, cpu.edx);
                cpu.eax = cpu.edx;
            }
            mem.ret(cpu, 0)
        }
    }
}

fn print_level(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x19_c9e0 {
        cpu.ecx = mem.u32(at(cpu.esp, 4))?;
        cpu.eax = at(cpu.esp, 8);
        for word in [cpu.eax, cpu.ecx, 0x103, cpu.esi] {
            push(cpu, mem, word)?;
        }
        return mem.call(cpu, VSNPRINTF, 0x19_c9f5);
    }
    add_esp(cpu, 0x10);
    mem.set_u8(at(cpu.esi, 0x103), 0)?;
    cpu.eax = cpu.esi;
    mem.ret(cpu, 0)
}

/// `0x19c371` to the first `strrchr` of one record.
fn path_record(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = mem.u32(SCENARIO)?;
    cpu.eax = zero(cpu);
    if test(cpu, cpu.edx) != 0 && test(cpu, cpu.ecx) != 0 {
        cpu.eax = mem.u32(at(cpu.ecx, 0x170))?;
        cpu.eax = pointer(cpu, mem, cpu.eax, at(cpu.ecx, 0x170))?;
    }
    cpu.ebp = zero(cpu);
    if test(cpu, cpu.eax) != 0 && !not_above(cpu, mem.u32(cpu.eax)?, 0) {
        cpu.ebp = mem.u32(at(cpu.eax, 4))?;
        cpu.ebp = add(cpu, cpu.ebp, mem.u32(at(cpu.esp, 0x10))?);
    }
    cpu.edi = mem.u32(at(cpu.esp, 0x1c))?;
    push(cpu, mem, 0x5c)?;
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, STRRCHR, 0x19_c3b3)
}

fn level_from_path(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x19_c320 => {
            cpu.ecx = mem.u32(SCENARIO)?;
            sub_esp(cpu, 8);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = zero(cpu);
            cpu.ebx = zero(cpu);
            let scenario = cpu.ecx;
            cmp(cpu, scenario, 0);
            cpu.ecx = mem.u32(GLOBALS)?;
            'block: {
                if scenario == 0 {
                    break 'block;
                }
                cmp(cpu, cpu.ecx, 0);
                if cpu.ecx == 0 {
                    break 'block;
                }
                let count = mem.u32(at(cpu.ecx, 0x170))?;
                cmp(cpu, count, 0);
                cpu.ebx = if count == 0 {
                    zero(cpu)
                } else {
                    mem.u32(at(cpu.ecx, 0x174))?
                };
            }
            cmp(cpu, cpu.ebx, 0);
            if cpu.ebx != 0 {
                let count = mem.u32(cpu.ebx)?;
                cmp(cpu, count, 0);
                mem.set_u32(at(cpu.esp, 8), 0)?;
                if count as i32 > 0 {
                    for word in [cpu.ebp, cpu.esi, cpu.edi] {
                        push(cpu, mem, word)?;
                    }
                    mem.set_u32(at(cpu.esp, 0x10), 0)?;
                    return path_record(cpu, mem);
                }
            }
        }
        0x19_c3b3 => {
            cpu.esi = cpu.eax;
            add_esp(cpu, 8);
            cpu.esi = if test(cpu, cpu.esi) != 0 {
                inc(cpu, cpu.esi)
            } else {
                cpu.edi
            };
            cpu.edi = at(cpu.ebp, 8);
            push(cpu, mem, 0x5c)?;
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, STRRCHR, 0x19_c3cc);
        }
        _ => {
            add_esp(cpu, 8);
            cpu.eax = if test(cpu, cpu.eax) != 0 {
                inc(cpu, cpu.eax)
            } else {
                cpu.edi
            };
            cpu.eax = compare(cpu, mem, Names::LevelPath)?;
            if test(cpu, cpu.eax) != 0 {
                cpu.eax = mem.u32(at(cpu.esp, 0x14))?;
                cpu.edx = mem.u32(at(cpu.esp, 0x10))?;
                cpu.ecx = mem.u32(cpu.ebx)?;
                cpu.eax = inc(cpu, cpu.eax);
                cpu.edx = add(cpu, cpu.edx, 0x108);
                cmp(cpu, cpu.eax, cpu.ecx);
                mem.set_u32(at(cpu.esp, 0x14), cpu.eax)?;
                mem.set_u32(at(cpu.esp, 0x10), cpu.edx)?;
                if (cpu.eax as i32) < cpu.ecx as i32 {
                    cpu.ecx = mem.u32(GLOBALS)?;
                    return path_record(cpu, mem);
                }
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                cpu.eax = zero(cpu);
            } else {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.eax = cpu.ebp;
                cpu.ebp = pop(cpu, mem)?;
            }
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    add_esp(cpu, 8);
    mem.ret(cpu, 4)
}

fn dispose_campaign_array(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = mem.u32(CAMPAIGN_ARRAY)?;
    if test(cpu, cpu.esi) != 0 {
        cpu.edx = mem.u32(at(cpu.esi, 0x30))?;
        cpu.eax = zero(cpu);
        test(cpu, cpu.edx);
        cpu.ecx = 0x13;
        cpu.edi = cpu.esi;
        rep_stos(cpu, mem)?;
        if cpu.edx != 0 {
            cpu.eax = mem.u32(cpu.edx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.edx;
            let free = mem.u32(at(cpu.eax, 4))?;
            return mem.call(cpu, free, 0x19_bda4);
        }
        mem.set_u32(CAMPAIGN_ARRAY, 0)?;
    }
    finish_dispose(cpu, mem)
}

fn finish_dispose(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn dispose_levels(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x19_bd50 => {
            cpu.edx = mem.u32(MP_ARRAY)?;
            test(cpu, cpu.edx);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            if cpu.edx != 0 {
                cpu.esi = mem.u32(at(cpu.edx, 0x30))?;
                cpu.eax = zero(cpu);
                test(cpu, cpu.esi);
                cpu.ecx = 0x13;
                cpu.edi = cpu.edx;
                rep_stos(cpu, mem)?;
                if cpu.esi != 0 {
                    cpu.eax = mem.u32(cpu.esi)?;
                    push(cpu, mem, cpu.edx)?;
                    cpu.ecx = cpu.esi;
                    let free = mem.u32(at(cpu.eax, 4))?;
                    return mem.call(cpu, free, 0x19_bd76);
                }
                mem.set_u32(MP_ARRAY, 0)?;
            }
            dispose_campaign_array(cpu, mem)
        }
        0x19_bd76 => {
            mem.set_u32(MP_ARRAY, 0)?;
            dispose_campaign_array(cpu, mem)
        }
        _ => {
            mem.set_u32(CAMPAIGN_ARRAY, 0)?;
            finish_dispose(cpu, mem)
        }
    }
}

fn downloaded_maps(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x19_c120 => {
            cpu.ecx = mem.u32(SCENARIO)?;
            cpu.eax = zero(cpu);
            sub_esp(cpu, 0x208);
            mem.set_u8(0x54_e7f8, 0)?;
            let kind = mem.u16(at(cpu.ecx, 0x10))?;
            sub_flags(cpu, u32::from(kind), 2, 16);
            if kind == 2 {
                push(cpu, mem, cpu.ebx)?;
                cpu.edx = at(cpu.esp, 8);
                push(cpu, mem, cpu.edx)?;
                cpu.ebx = at(cpu.esp, 8);
                mem.set_u8(at(cpu.esp, 0xc), 0)?;
                mem.set_u16(at(cpu.esp, 0x110), 0)?;
                return mem.call(cpu, FIND_FIRST, 0x19_c155);
            }
        }
        0x19_c155 => {
            if test8(cpu, cpu.eax) != 0 {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(at(cpu.esp, 0xc))?;
                low(&mut cpu.ebx, 1);
                cpu.eax = at(cpu.esp, 0x10);
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, DOWNLOADED_MAP, 0x19_c16b);
            }
            cpu.ebx = pop(cpu, mem)?;
        }
        0x19_c16b => {
            if test8(cpu, cpu.eax) == 0 {
                mem.set_u8(0x54_e7f8, cpu.ebx as u8)?;
            }
            push(cpu, mem, cpu.edi)?;
            cpu.esi = at(cpu.esp, 0x14);
            return mem.call(cpu, FIND_NEXT, 0x19_c17f);
        }
        _ => {
            if test8(cpu, cpu.eax) != 0 {
                cpu.eax = at(cpu.esp, 0x10);
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, DOWNLOADED_MAP, 0x19_c16b);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
        }
    }
    add_esp(cpu, 0x208);
    mem.ret(cpu, 0)
}

fn load_action(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x21_3ef0 {
        cpu.eax = cpu.esi;
        return mem.call(cpu, 0x21_3e30, 0x21_3ef7);
    }
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        return mem.ret(cpu, 0);
    }
    cpu.eax = cpu.esi;
    Ok(TransferAbi::jump(0x21_3e90))
}

fn wait_for_flush(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    // The entry and the continuation both re-read the thread handle.
    cpu.eax = mem.u32(FLUSH_THREAD)?;
    if test(cpu, cpu.eax) == 0 {
        return mem.ret(cpu, 8);
    }
    let busy = mem.u8(0x55_bd0c)?;
    low(&mut cpu.eax, busy);
    test8(cpu, cpu.eax);
    mem.set_u8(0x55_bd20, 1)?;
    if busy != 0 {
        return mem.call(cpu, 0x21_41f0, 0x21_3fc5);
    }
    // Nothing to flush: retail's thread goes round again. Each turn goes back
    // through the runner, where the other threads get theirs. A loop in here
    // never gives way, and the game stands still.
    Ok(TransferAbi::jump(0x21_3fa0))
}

fn create_flush_thread(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    for word in [0x21_3fa0, 0, 0, cpu.edi] {
        push(cpu, mem, word)?;
    }
    cpu.ecx = zero(cpu);
    mem.call(cpu, 0x12_d400, 0x21_401d)
}

fn clear_flush_thread(mem: &mut Guest) -> Step {
    mem.set_u32(FLUSH_THREAD, 0)?;
    mem.set_u32(FLUSH_EVENT, 0)
}

fn start_flush(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_3fe0 => {
            let event = mem.u32(FLUSH_EVENT)?;
            cmp(cpu, event, cpu.edi);
            if event == cpu.edi {
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(FLUSH_THREAD)?;
            if test(cpu, cpu.esi) != 0 {
                return mem.call(cpu, 0x12_d520, 0x21_3ff8);
            }
            create_flush_thread(cpu, mem)
        }
        0x21_3ff8 => {
            clear_flush_thread(mem)?;
            create_flush_thread(cpu, mem)
        }
        _ => {
            test(cpu, cpu.eax);
            mem.set_u32(FLUSH_THREAD, cpu.eax)?;
            cpu.esi = pop(cpu, mem)?;
            if cpu.eax != 0 {
                mem.set_u32(FLUSH_EVENT, cpu.edi)?;
            }
            mem.ret(cpu, 0)
        }
    }
}

fn stop_flush(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x21_4030 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(FLUSH_THREAD)?;
        if test(cpu, cpu.esi) != 0 {
            return mem.call(cpu, 0x12_d520, 0x21_4040);
        }
    } else {
        clear_flush_thread(mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The failure records: eight of `0x108` bytes, a name, a time and a count.
const FAILURES: u32 = 0x55_acac;

fn find_failed_map(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x21_4060 {
        sub_esp(cpu, 0x104);
        for word in [cpu.ebx, cpu.ebp, cpu.esi] {
            push(cpu, mem, word)?;
        }
        cpu.eax = zero(cpu);
        push(cpu, mem, cpu.edi)?;
        cpu.ebx = at(cpu.esp, 0x14);
        cpu.edi = cpu.ecx;
        mem.set_u8(at(cpu.esp, 0x14), 0)?;
        mem.set_u32(at(cpu.esp, 0x10), 0)?;
        return mem.call(cpu, CANONICAL, 0x21_407f);
    }
    cpu.edi = FAILURES;
    cpu.ebp = zero(cpu);
    loop {
        cpu.esi = cpu.edi;
        cpu.ecx = at(cpu.esp, 0x14);
        cpu.ecx = compare(cpu, mem, Names::FailedMap)?;
        if test(cpu, cpu.ecx) == 0 {
            cpu.eax = cpu.edi;
            break;
        }
        cpu.ebp = add(cpu, cpu.ebp, 0x108);
        cpu.edi = add(cpu, cpu.edi, 0x108);
        cmp(cpu, cpu.ebp, 0x840);
        if cpu.ebp >= 0x840 {
            cpu.eax = mem.u32(at(cpu.esp, 0x10))?;
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_esp(cpu, 0x104);
    mem.ret(cpu, 0)
}

/// Stamps the failure record in `ebx`, `0x214182`.
fn stamp_failure(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    mem.call(cpu, 0x33_14b0, 0x21_4187)
}

fn record_failure(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_4100 => {
            sub_esp(cpu, 0x100);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(at(cpu.esp, 0x10c))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ebx = at(cpu.esp, 0x10);
            cpu.edi = cpu.ebp;
            mem.set_u8(at(cpu.esp, 0x10), 0)?;
            return mem.call(cpu, CANONICAL, 0x21_4121);
        }
        0x21_4121 => {
            cpu.ecx = at(cpu.esp, 0x10);
            return mem.call(cpu, FAILED_MAP, 0x21_412a);
        }
        0x21_412a => {
            cpu.ebx = cpu.eax;
            if test(cpu, cpu.ebx) != 0 {
                return stamp_failure(cpu, mem);
            }
            cpu.eax = FAILURES;
            cpu.ecx = zero(cpu);
            loop {
                let first = mem.u8(cpu.eax)?;
                test8(cpu, u32::from(first));
                if first == 0 {
                    cpu.ebx = cpu.eax;
                    break;
                }
                let mut take = test(cpu, cpu.ebx) == 0;
                if !take {
                    cpu.edx = mem.u32(at(cpu.eax, 0x100))?;
                    let oldest = mem.u32(at(cpu.ebx, 0x100))?;
                    cmp(cpu, cpu.edx, oldest);
                    take = (cpu.edx as i32) < oldest as i32;
                }
                if take {
                    cpu.ebx = cpu.eax;
                }
                cpu.ecx = add(cpu, cpu.ecx, 0x108);
                cpu.eax = add(cpu, cpu.eax, 0x108);
                cmp(cpu, cpu.ecx, 0x840);
                if cpu.ecx >= 0x840 {
                    break;
                }
            }
            if test(cpu, cpu.ebx) != 0 {
                cpu.ecx = 0x40;
                cpu.esi = at(cpu.esp, 0x10);
                cpu.edi = cpu.ebx;
                rep_movs(cpu, mem)?;
                mem.set_u32(at(cpu.ebx, 0x104), 0)?;
                return stamp_failure(cpu, mem);
            }
        }
        0x21_4187 => {
            mem.set_u32(at(cpu.ebx, 0x100), cpu.eax)?;
            cpu.eax = mem.u32(at(cpu.ebx, 0x104))?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = cpu.ebp;
            mem.set_u32(at(cpu.ebx, 0x104), cpu.eax)?;
            return mem.call(cpu, FAILED_MAP, 0x21_41a1);
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_esp(cpu, 0x100);
    mem.ret(cpu, 4)
}

fn clear_failure(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x21_41b0 {
        push(cpu, mem, cpu.edi)?;
        return mem.call(cpu, FAILED_MAP, 0x21_41b6);
    }
    cpu.edi = cpu.eax;
    if test(cpu, cpu.edi) != 0 {
        cpu.ecx = 0x42;
        cpu.eax = zero(cpu);
        rep_stos(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn has_terminal_failure(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x21_41d0 {
        return mem.call(cpu, FAILED_MAP, 0x21_41d5);
    }
    cpu.ecx = zero(cpu);
    if test(cpu, cpu.eax) != 0 {
        cpu.ecx = mem.u32(at(cpu.eax, 0x104))?;
    }
    cmp(cpu, cpu.ecx, 3);
    low(&mut cpu.eax, u8::from(cpu.ecx as i32 >= 3));
    mem.ret(cpu, 0)
}

fn halt_copy(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(COPY_STATE)?;
    if test(cpu, cpu.eax) != 0 {
        cmp(cpu, cpu.eax, 0x11);
        if (cpu.eax as i32) < 0x11 {
            mem.set_u32(0x55_bd08, 2)?;
            mem.set_u32(COPY_STATE, 0x11)?;
        }
    }
    mem.ret(cpu, 0)
}

fn shared_record(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = zero(cpu);
    cmp(cpu, cpu.ecx, 0);
    let index = if cpu.ecx == 0 {
        Some(2)
    } else {
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            Some(zero(cpu))
        } else {
            cpu.ecx = dec(cpu, cpu.ecx);
            (cpu.ecx == 0).then_some(1)
        }
    };
    if let Some(index) = index {
        cpu.eax = add(cpu, index * 0x804, MAP_FILES);
    }
    mem.ret(cpu, 0)
}

fn shared_index(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = minus_one(cpu);
    cmp(cpu, cpu.ecx, 0);
    if cpu.ecx == 0 {
        cpu.eax = 2;
    } else {
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            cpu.eax = zero(cpu);
        } else {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                cpu.eax = 1;
            }
        }
    }
    mem.ret(cpu, 0)
}

/// Walks the slot ranges for `slot`, leaving `entry` at the one that holds it
/// and `offset` at its offset. `false` when none does.
fn slot_range(
    cpu: &mut CpuAbi,
    mem: &Guest,
    slot: u32,
    entry: &mut u32,
    offset: &mut u32,
) -> Result<bool, GuestFault> {
    loop {
        let first = mem.u32(*entry)?;
        cmp(cpu, slot, first);
        if slot as i32 >= first as i32 && not_above(cpu, slot, mem.u32(at(*entry, 4))?) {
            return Ok(true);
        }
        *offset = add(cpu, *offset, 0xc);
        *entry = add(cpu, *entry, 0xc);
        cmp(cpu, *offset, 0x3c);
        if *offset >= 0x3c {
            return Ok(false);
        }
    }
}

fn slot_size(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = zero(cpu);
    cpu.ecx = SLOT_SIZES;
    cpu.edx = zero(cpu);
    let (mut entry, mut offset) = (cpu.ecx, cpu.edx);
    let found = slot_range(cpu, mem, cpu.esi, &mut entry, &mut offset)?;
    (cpu.ecx, cpu.edx) = (entry, offset);
    if found && test(cpu, cpu.ecx) != 0 {
        cpu.eax = mem.u32(at(cpu.ecx, 8))?;
    }
    mem.ret(cpu, 0)
}

fn slot_path(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_4cc0 => {
            for word in [cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, word)?;
            }
            cpu.edi = cpu.eax;
            cpu.esi = cpu.ecx;
            cpu.ebp = zero(cpu);
            cpu.eax = SLOT_SIZES;
            cpu.ecx = zero(cpu);
            let (mut entry, mut offset) = (cpu.eax, cpu.ecx);
            let found = slot_range(cpu, mem, cpu.ebx, &mut entry, &mut offset)?;
            (cpu.eax, cpu.ecx) = (entry, offset);
            if found {
                cpu.ebp = cpu.eax;
            }
            for word in [cpu.edi, 0x43_e5e1, cpu.esi] {
                push(cpu, mem, word)?;
            }
            return mem.call(cpu, SNPRINTF, 0x21_4cf4);
        }
        0x21_4cf4 => {
            add_esp(cpu, 0xc);
            test(cpu, cpu.ebp);
            mem.set_u8(at(cpu.esi, cpu.edi).wrapping_sub(1), 0)?;
            if cpu.ebp != 0 {
                cpu.eax = zero(cpu);
                let slot = cpu.ebx as i32;
                test(cpu, cpu.ebx);
                let mut named = false;
                if slot >= 0 {
                    cmp(cpu, cpu.ebx, 1);
                    if slot <= 1 {
                        cpu.eax = 0x45_6964;
                        named = true;
                    }
                }
                if !named {
                    cmp(cpu, cpu.ebx, 2);
                    if slot >= 2 {
                        cmp(cpu, cpu.ebx, 5);
                        if slot <= 5 {
                            cpu.eax = 0x45_0f48;
                        }
                    }
                }
                cpu.ecx = mem.u32(0x46_880c)?;
                for word in [cpu.ecx, cpu.ebx, cpu.eax, 0x45_6954] {
                    push(cpu, mem, word)?;
                }
                return mem.call(cpu, SPRINTF, 0x21_4d34);
            }
        }
        _ => add_esp(cpu, 0x10),
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x214d7f`: lower-cases the copied name, at most `0x100` bytes.
fn lower_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let first = mem.u8(cpu.esi)?;
    sub_flags(cpu, u32::from(first), 0, 8);
    cpu.edx = 0x100;
    cpu.ecx = cpu.esi;
    if first != 0 {
        loop {
            cpu.eax = cpu.edx;
            cpu.edx = dec(cpu, cpu.edx);
            if test(cpu, cpu.eax) == 0 {
                break;
            }
            let mut byte = mem.u8(cpu.ecx)?;
            if (b'A'..=b'Z').contains(&byte) {
                byte += 0x20;
            }
            low(&mut cpu.eax, byte);
            mem.set_u8(cpu.ecx, byte)?;
            let next = mem.u8(at(cpu.ecx, 1))?;
            low(&mut cpu.eax, next);
            cpu.ecx = inc(cpu, cpu.ecx);
            if test8(cpu, cpu.eax) == 0 {
                break;
            }
        }
    }
    mem.ret(cpu, 0)
}

fn strip_suffix(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_4d40 => {
            for word in [0x100, cpu.eax, cpu.esi] {
                push(cpu, mem, word)?;
            }
            mem.call(cpu, SNPRINTF, 0x21_4d4c)
        }
        0x21_4d4c => {
            push(cpu, mem, 0x45_2f34)?;
            push(cpu, mem, cpu.esi)?;
            mem.set_u8(at(cpu.esi, 0xff), 0)?;
            mem.call(cpu, STRSTR, 0x21_4d5e)
        }
        0x21_4d5e => {
            let byte = mem.u8(at(cpu.eax, cpu.esi))?;
            low(&mut cpu.ecx, byte);
            cpu.eax = add(cpu, cpu.eax, cpu.esi);
            add_esp(cpu, 0x14);
            if test8(cpu, cpu.ecx) == 0 {
                return lower_name(cpu, mem);
            }
            push(cpu, mem, 0x45_2f34)?;
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, STRTOK, 0x21_4d75)
        }
        _ => {
            add_esp(cpu, 8);
            if test(cpu, cpu.eax) != 0 {
                mem.set_u8(cpu.eax, 0)?;
            }
            lower_name(cpu, mem)
        }
    }
}

/// `0x214e14`: shortens the file part of the path in `eax`.
fn shorten_file(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = at(cpu.esp, 4);
    mem.call(cpu, SHORT_PATH, 0x21_4e1d)
}

fn canonical_path(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_4db0 => {
            let first = mem.u8(cpu.edi)?;
            low(&mut cpu.eax, first);
            sub_esp(cpu, 0x100);
            sub_flags(cpu, u32::from(first), u32::from(b't'), 8);
            push(cpu, mem, cpu.esi)?;
            low(&mut cpu.ecx, b':');
            cpu.edx = u32::from(b'\\');
            let mut drive = false;
            for letter in [b't', b'w'] {
                sub_flags(cpu, u32::from(first), u32::from(letter), 8);
                if first != letter {
                    continue;
                }
                let colon = mem.u8(at(cpu.edi, 1))?;
                sub_flags(cpu, u32::from(colon), u32::from(b':'), 8);
                if colon != b':' {
                    continue;
                }
                let slash = mem.u8(at(cpu.edi, 2))?;
                sub_flags(cpu, u32::from(slash), u32::from(b'\\'), 8);
                if slash == b'\\' {
                    drive = true;
                    break;
                }
            }
            if drive {
                cpu.esi = at(cpu.esp, 4);
                cpu.eax = cpu.edi;
                return mem.call(cpu, SHORT_PATH, 0x21_4de7);
            }
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, STRRCHR, 0x21_4e08)
        }
        0x21_4de7 => {
            cpu.eax = cpu.esi;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, 0x45_694c)?;
            cpu.esi = cpu.ebx;
            mem.call(cpu, DEBUG_PRINT, 0x21_4df6)
        }
        0x21_4e08 => {
            add_esp(cpu, 8);
            cpu.eax = if test(cpu, cpu.eax) != 0 {
                inc(cpu, cpu.eax)
            } else {
                cpu.edi
            };
            shorten_file(cpu, mem)
        }
        0x21_4e1d => {
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, 0x45_693c)?;
            cpu.esi = cpu.ebx;
            mem.call(cpu, DEBUG_PRINT, 0x21_4e2c)
        }
        _ => {
            add_esp(cpu, 8);
            cpu.esi = pop(cpu, mem)?;
            add_esp(cpu, 0x100);
            mem.ret(cpu, 0)
        }
    }
}

fn map_names_equal(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_4e40 => {
            sub_esp(cpu, 0x204);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            zero(cpu);
            low(&mut cpu.eax, 0);
            push(cpu, mem, cpu.edi)?;
            cpu.ebx = at(cpu.esp, 0x110);
            cpu.edi = cpu.ecx;
            for offset in [0xf, 0x110, 0x10] {
                mem.set_u8(at(cpu.esp, offset), 0)?;
            }
            mem.call(cpu, CANONICAL, 0x21_4e68)
        }
        0x21_4e68 => {
            cpu.edi = mem.u32(at(cpu.esp, 0x214))?;
            cpu.ebx = at(cpu.esp, 0x10);
            mem.call(cpu, CANONICAL, 0x21_4e78)
        }
        _ => {
            cpu.esi = at(cpu.esp, 0x10);
            cpu.eax = at(cpu.esp, 0x110);
            cpu.eax = compare(cpu, mem, Names::MapPair)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            let order = test(cpu, cpu.eax);
            cpu.ebx = pop(cpu, mem)?;
            low(&mut cpu.eax, 1);
            // Equal names answer 1; others the frame's zero byte.
            if order != 0 {
                let differs = mem.u8(at(cpu.esp, 3))?;
                low(&mut cpu.eax, differs);
            }
            add_esp(cpu, 0x204);
            mem.ret(cpu, 4)
        }
    }
}

fn initialize(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_36c0 => {
            push(cpu, mem, cpu.edi)?;
            cpu.eax = zero(cpu);
            cpu.ecx = 0xe17;
            cpu.edi = MAP_FILES;
            rep_stos(cpu, mem)?;
            cpu.ecx = 0x2d0;
            cpu.edi = 0x55_b4f0;
            rep_stos(cpu, mem)?;
            cpu.eax = mem.u32(0x47_ff38)?;
            cpu.ecx = minus_one(cpu);
            cmp(cpu, cpu.eax, cpu.ecx);
            mem.set_u32(0x55_aca8, cpu.ecx)?;
            mem.set_u8(0x55_bd0c, 1)?;
            mem.set_u32(0x55_bd00, cpu.ecx)?;
            mem.set_u32(0x55_bd10, cpu.ecx)?;
            let unset = cpu.eax == cpu.ecx;
            cpu.edi = pop(cpu, mem)?;
            if unset {
                return mem.call(cpu, 0x33_039a, 0x21_3706);
            }
        }
        0x21_3706 => return mem.call(cpu, 0x11_ca80, 0x21_370b),
        0x21_370b => mem.set_u32(0x47_ff38, cpu.eax)?,
        0x21_3724 => {
            mem.set_u32(0x51_0838, cpu.esi)?;
            mem.set_u8(0x51_0819, 1)?;
            return check_map_version(cpu, mem);
        }
        _ => {
            mem.set_u32(0x51_0a08, cpu.esi)?;
            mem.set_u8(0x51_0819, 1)?;
            return open_all(cpu, mem);
        }
    }
    let stamp = mem.u32(0x51_0838)?;
    cmp(cpu, stamp, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    if stamp != cpu.eax {
        push(cpu, mem, 6)?;
        cpu.eax = zero(cpu);
        return mem.call(cpu, DELETE_RANGE, 0x21_3724);
    }
    check_map_version(cpu, mem)
}

fn check_map_version(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(0x51_0a08)?;
    cpu.esi = 0x2651;
    cmp(cpu, cpu.eax, cpu.esi);
    if cpu.eax != cpu.esi {
        push(cpu, mem, 6)?;
        cpu.eax = zero(cpu);
        return mem.call(cpu, DELETE_RANGE, 0x21_3748);
    }
    open_all(cpu, mem)
}

fn open_all(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(OPEN_ALL))
}

/// Closes the DVD file in `edi` and answers `bl`.
fn close_header(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, 0x2d_1f3a, 0x21_3876)
}

/// The header did not check out: answer the frame's zero byte.
fn reject_header(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let answer = mem.u8(at(cpu.esp, 0xf))?;
    low(&mut cpu.ebx, answer);
    close_header(cpu, mem)
}

fn read_header_from_dvd(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_3800 => {
            sub_esp(cpu, 0x108);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            zero(cpu);
            low(&mut cpu.eax, 0);
            push(cpu, mem, cpu.edi)?;
            cpu.ebx = at(cpu.esp, 0x14);
            cpu.edi = cpu.ecx;
            mem.set_u8(at(cpu.esp, 0x14), 0)?;
            mem.set_u8(at(cpu.esp, 0xf), 0)?;
            mem.call(cpu, CANONICAL, 0x21_3820)
        }
        0x21_3820 => {
            for word in [0, 0, 3, 0, 0, 0x8000_0000] {
                push(cpu, mem, word)?;
            }
            cpu.eax = at(cpu.esp, 0x2c);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x2d_2750, 0x21_3839)
        }
        0x21_3839 => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                let answer = mem.u8(at(cpu.esp, 0xf))?;
                low(&mut cpu.eax, answer);
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                add_esp(cpu, 0x108);
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, 0)?;
            cpu.ecx = at(cpu.esp, 0x14);
            for word in [cpu.ecx, 0x800, cpu.esi, cpu.edi] {
                push(cpu, mem, word)?;
            }
            mem.call(cpu, 0x2d_2241, 0x21_3853)
        }
        0x21_3853 => {
            if test(cpu, cpu.eax) != 0 {
                let read = mem.u32(at(cpu.esp, 0x10))?;
                cmp(cpu, read, 0x800);
                if read == 0x800 {
                    return mem.call(cpu, HEADER_VERIFY, 0x21_3866);
                }
            }
            reject_header(cpu, mem)
        }
        0x21_3866 => {
            let valid = test8(cpu, cpu.eax) != 0;
            low(&mut cpu.ebx, 1);
            if valid {
                close_header(cpu, mem)
            } else {
                reject_header(cpu, mem)
            }
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            let answer = cpu.ebx as u8;
            low(&mut cpu.eax, answer);
            cpu.ebx = pop(cpu, mem)?;
            add_esp(cpu, 0x108);
            mem.ret(cpu, 0)
        }
    }
}

/// `0x2138c0`: the next of the five asynchronous queues to drain.
fn poll_queue(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = mem.u32(at(cpu.esp, 8).wrapping_add(cpu.edi.wrapping_mul(4)))?;
    mem.call(cpu, BUSY, 0x21_38c9)
}

fn block_until_idle(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_3890 => {
            sub_esp(cpu, 0x14);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            for (offset, queue) in [(8, 2), (0xc, 3), (0x10, 4), (0x14, 5), (0x18, 6)] {
                mem.set_u32(at(cpu.esp, offset), queue)?;
            }
            cpu.edi = zero(cpu);
            poll_queue(cpu, mem)
        }
        0x21_38d5 => mem.call(cpu, BUSY, 0x21_38da),
        _ => {
            if test8(cpu, cpu.eax) != 0 {
                return mem.call(cpu, SLEEP, 0x21_38d5);
            }
            cpu.edi = inc(cpu, cpu.edi);
            cmp(cpu, cpu.edi, 5);
            if cpu.edi < 5 {
                return poll_queue(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            add_esp(cpu, 0x14);
            mem.ret(cpu, 0)
        }
    }
}

/// `0x213907`: formats the first name of slot `ebx`.
fn name_slot(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(0x46_880c)?;
    for word in [cpu.eax, cpu.ebx, 0x45_6964, 0x45_6954] {
        push(cpu, mem, word)?;
    }
    cpu.edi = 0x100;
    cpu.esi = at(cpu.esp, 0x20);
    mem.call(cpu, SPRINTF, 0x21_3926)
}

fn delete_maps(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_38f0 => {
            sub_esp(cpu, 0x100);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(at(cpu.esp, 0x10c))?;
            cpu.ebx = cpu.eax;
            cmp(cpu, cpu.ebx, cpu.ebp);
            if (cpu.ebx as i32) < cpu.ebp as i32 {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                return name_slot(cpu, mem);
            }
        }
        0x21_3926 => {
            add_esp(cpu, 0x10);
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.ecx)?;
            return mem.call(cpu, 0x2d_6b6b, 0x21_3931);
        }
        0x21_3931 => {
            cpu.edx = mem.u32(0x46_880c)?;
            for word in [cpu.edx, cpu.ebx, 0x45_0f48, 0x45_6954] {
                push(cpu, mem, word)?;
            }
            return mem.call(cpu, SPRINTF, 0x21_3948);
        }
        0x21_3948 => {
            add_esp(cpu, 0x10);
            cpu.eax = cpu.esi;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, 0x2d_6b6b, 0x21_3953);
        }
        0x21_3953 => {
            cpu.ebx = inc(cpu, cpu.ebx);
            cmp(cpu, cpu.ebx, cpu.ebp);
            if (cpu.ebx as i32) < cpu.ebp as i32 {
                return name_slot(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
        }
        _ => {
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            add_esp(cpu, 0x100);
            return mem.ret(cpu, 4);
        }
    }
    push(cpu, mem, 0)?;
    mem.call(cpu, 0x2d_1d66, 0x21_3961)
}

/// `0x214a84`: compares slot `edi`'s name with the one wanted.
fn match_slot(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = cpu.esi;
    cpu.ecx = at(cpu.esp, 0x10);
    mem.call(cpu, 0x11_c920, 0x21_4a8f)
}

fn find_map(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_4a60 => {
            sub_esp(cpu, 0x100);
            for word in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, word)?;
            }
            cpu.ebx = at(cpu.esp, 0x10);
            cpu.edi = cpu.eax;
            cpu.ebp = minus_one(cpu);
            mem.set_u8(at(cpu.esp, 0x10), 0)?;
            return mem.call(cpu, CANONICAL, 0x21_4a7d);
        }
        0x21_4a7d => {
            cpu.edi = zero(cpu);
            cpu.esi = 0x55_7cb4;
            return match_slot(cpu, mem);
        }
        _ => {}
    }
    if test(cpu, cpu.eax) != 0 {
        cpu.esi = add(cpu, cpu.esi, 0x804);
        cpu.edi = inc(cpu, cpu.edi);
        cmp(cpu, cpu.esi, 0x55_accc);
        if (cpu.esi as i32) < 0x55_accc {
            return match_slot(cpu, mem);
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.eax = cpu.ebp;
    } else {
        cpu.eax = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_esp(cpu, 0x100);
    mem.ret(cpu, 0)
}

/// Leaves `0x214ac0` with `al` = `better`, from below its two saved records.
fn better(cpu: &mut CpuAbi, mem: &mut Guest, better: bool) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    answer(cpu, mem, better)
}

fn answer(cpu: &mut CpuAbi, mem: &mut Guest, yes: bool) -> Exit {
    low(&mut cpu.eax, u8::from(yes));
    cpu.esi = pop(cpu, mem)?;
    add_esp(cpu, 0x10);
    mem.ret(cpu, 0)
}

fn slot_is_better(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_4ac0 => {
            sub_esp(cpu, 0x10);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = at(cpu.esp, 4);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x33_03f3, 0x21_4ad0)
        }
        0x21_4ad0 => {
            cmp(cpu, cpu.esi, u32::MAX);
            cpu.ecx = mem.u32(at(cpu.esp, 4))?;
            cpu.edx = mem.u32(at(cpu.esp, 8))?;
            mem.set_u32(at(cpu.esp, 0xc), cpu.ecx)?;
            mem.set_u32(at(cpu.esp, 0x10), cpu.edx)?;
            if cpu.esi == u32::MAX {
                return answer(cpu, mem, true);
            }
            cmp(cpu, cpu.ebx, u32::MAX);
            if cpu.ebx == u32::MAX {
                return answer(cpu, mem, false);
            }
            cpu.eax = cpu.esi.wrapping_mul(0x804);
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ebx.wrapping_mul(0x804);
            cpu.eax = at(cpu.eax, MAP_FILES);
            cpu.ebp = at(cpu.eax, 0x150);
            cpu.eax = at(cpu.esp, 0x14);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.edi = add(cpu, cpu.edi, MAP_FILES);
            mem.call(cpu, 0x33_1598, 0x21_4b26)
        }
        0x21_4b26 => {
            if test(cpu, cpu.eax) as i32 > 0 {
                return better(cpu, mem, false);
            }
            cpu.ecx = at(cpu.esp, 0x14);
            push(cpu, mem, cpu.ecx)?;
            cpu.edi = add(cpu, cpu.edi, 0x150);
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x33_1598, 0x21_4b3b)
        }
        0x21_4b3b => {
            if test(cpu, cpu.eax) as i32 > 0 {
                return better(cpu, mem, true);
            }
            mem.call(cpu, SLOT_SIZE, 0x21_4b44)
        }
        0x21_4b44 => {
            cpu.esi = cpu.ebx;
            mem.set_u32(at(cpu.esp, 0xc), cpu.eax)?;
            mem.call(cpu, SLOT_SIZE, 0x21_4b4f)
        }
        0x21_4b4f => {
            cpu.ecx = mem.u32(at(cpu.esp, 0xc))?;
            cmp(cpu, cpu.ecx, cpu.eax);
            if cpu.ecx < cpu.eax {
                return better(cpu, mem, true);
            }
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x33_1598, 0x21_4b5e)
        }
        _ => {
            let newer = (test(cpu, cpu.eax) as i32) < 0;
            better(cpu, mem, newer)
        }
    }
}

/// `0x214bc6`: from slot `ebx`, up to the next one worth asking about.
fn free_slots(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        let open = mem.u32(0x55_aca8)?;
        cmp(cpu, open, cpu.ebx);
        if open != cpu.ebx {
            cpu.edx = zero(cpu);
            cpu.eax = SLOT_SIZES;
            cpu.ecx = zero(cpu);
            let (mut entry, mut offset) = (cpu.eax, cpu.ecx);
            let found = slot_range(cpu, mem, cpu.ebx, &mut entry, &mut offset)?;
            (cpu.eax, cpu.ecx) = (entry, offset);
            if found && test(cpu, cpu.eax) != 0 {
                cpu.edx = mem.u32(at(cpu.eax, 8))?;
            }
            cmp(cpu, cpu.edx, cpu.ebp);
            if cpu.edx >= cpu.ebp {
                cpu.eax = cpu.edi;
                return mem.call(cpu, NEWER_SLOT, 0x21_4bff);
            }
        }
        if !next_slot(cpu) {
            return end_free_slots(cpu, mem);
        }
    }
}

fn next_slot(cpu: &mut CpuAbi) -> bool {
    cpu.ebx = inc(cpu, cpu.ebx);
    not_above(cpu, cpu.ebx, cpu.esi)
}

fn end_free_slots(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebx = pop(cpu, mem)?;
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn find_free_map(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x21_4b80 {
        if test8(cpu, cpu.eax) != 0 {
            cpu.edi = cpu.ebx;
        }
        return if next_slot(cpu) {
            free_slots(cpu, mem)
        } else {
            end_free_slots(cpu, mem)
        };
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(at(cpu.esp, 8))?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = minus_one(cpu);
    cpu.eax = cpu.eax as i16 as u32;
    let case = mem.u32(at(0x21_4c14, cpu.eax.wrapping_mul(4)))?;
    (cpu.eax, cpu.esi) = match case {
        0x21_4b94 => (0, 0),
        0x21_4b9a => (1, 1),
        0x21_4ba3 => (3, 3),
        0x21_4bac => (4, 5),
        0x21_4bb8 => (2, 2),
        other => return Ok(TransferAbi::jump(other)),
    };
    cmp(cpu, cpu.eax, cpu.esi);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = cpu.eax;
    if cpu.eax as i32 > cpu.esi as i32 {
        return end_free_slots(cpu, mem);
    }
    free_slots(cpu, mem)
}

/// `0x214a33`: the read is done.
fn header_read(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let read = mem.u32(at(cpu.esp, 0x10))?;
    cmp(cpu, read, 0x800);
    if read == 0x800 {
        return mem.call(cpu, HEADER_VERIFY, 0x21_4a42);
    }
    header_answer(cpu, mem, false)
}

fn header_answer(cpu: &mut CpuAbi, mem: &mut Guest, valid: bool) -> Exit {
    let answer = if valid { 1 } else { mem.u8(at(cpu.esp, 0xf))? };
    low(&mut cpu.eax, answer);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_esp(cpu, 0x108);
    mem.ret(cpu, 0)
}

/// Whether the read's done flag, in the frame, is set; twice before a sleep.
fn done(cpu: &mut CpuAbi, mem: &Guest, offset: u32) -> Result<bool, GuestFault> {
    let flag = mem.u8(at(cpu.esp, offset))?;
    low(&mut cpu.eax, flag);
    Ok(test8(cpu, cpu.eax) != 0)
}

fn read_header(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x21_49c0 => {
            sub_esp(cpu, 0x108);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ebx.wrapping_mul(0x804);
            cpu.eax = zero(cpu);
            mem.set_u8(at(cpu.esp, 0xe), 0)?;
            mem.set_u32(at(cpu.esp, 0x10), 0)?;
            mem.set_u8(at(cpu.esp, 0xf), 0)?;
            cpu.eax = 0x100;
            cpu.ecx = at(cpu.esp, 0x14);
            cpu.edi = add(cpu, cpu.edi, MAP_FILES);
            mem.call(cpu, SLOT_PATH, 0x21_49f5)
        }
        0x21_49f5 => {
            cpu.ecx = mem.u32(cpu.edi)?;
            cpu.eax = at(cpu.esp, 0x10);
            for word in [cpu.eax, 6, 0, 0, 0x800] {
                push(cpu, mem, word)?;
            }
            cpu.esi = at(cpu.edi, 4);
            push(cpu, mem, cpu.ecx)?;
            cpu.ebx = at(cpu.esp, 0x26);
            cpu.edx = cpu.esi;
            mem.call(cpu, 0x1a_0f10, 0x21_4a16)
        }
        0x21_4a16 => {
            if done(cpu, mem, 0xe)? || done(cpu, mem, 0xe)? {
                header_read(cpu, mem)
            } else {
                mem.call(cpu, SLEEP, 0x21_4a2b)
            }
        }
        0x21_4a2b => {
            if done(cpu, mem, 0xe)? {
                header_read(cpu, mem)
            } else {
                mem.call(cpu, SLEEP, 0x21_4a2b)
            }
        }
        _ => {
            let valid = test8(cpu, cpu.eax) != 0;
            header_answer(cpu, mem, valid)
        }
    }
}

fn blocking_read(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let flag = match pc {
        0x12_2d60 => {
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, 6)?;
            push(cpu, mem, 2)?;
            cpu.eax = at(cpu.esp, 0x18);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = at(cpu.esp, 0x10);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(at(cpu.esp, 0x20))?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.esi)?;
            zero(cpu);
            low(&mut cpu.ebx, 0);
            return mem.call(cpu, 0x21_3760, 0x12_2d7d);
        }
        0x12_2d7d => done(cpu, mem, 0x10)? || done(cpu, mem, 0x10)?,
        _ => done(cpu, mem, 0x10)?,
    };
    if !flag {
        return mem.call(cpu, SLEEP, 0x12_2d95);
    }
    let status = mem.u32(at(cpu.esp, 4))?;
    cmp(cpu, status, cpu.esi);
    let answer = if status == cpu.esi { 1 } else { cpu.ebx as u8 };
    low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `0x122c85`: from the iterator's index to the next tag of a wanted group.
fn scan_tags(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.eax = mem.u32(at(cpu.edi, 0xc))?;
        cpu.ecx = mem.u32(0x4e_3b44)?;
        cpu.esi = cpu.eax << 4;
        cpu.esi = add(cpu, cpu.esi, cpu.ecx);
        let null = cpu.esi == 0;
        cpu.eax = at(cpu.eax, 1);
        mem.set_u32(at(cpu.edi, 0xc), cpu.eax)?;
        if !null {
            cpu.ecx = mem.u32(cpu.esi)?;
            cmp(cpu, cpu.ecx, cpu.ebx);
            if cpu.ecx != cpu.ebx {
                let data = mem.u32(at(cpu.esi, 4))?;
                cmp(cpu, data, cpu.ebx);
                if data != cpu.ebx {
                    let group = mem.u32(at(cpu.edi, 0x10))?;
                    cmp(cpu, group, cpu.ebx);
                    if group == cpu.ebx {
                        return found_tag(cpu, mem);
                    }
                    return mem.call(cpu, 0x12_2d00, 0x12_2cb2);
                }
            }
        }
        if !more_tags(cpu, mem)? {
            return end_tags(cpu, mem);
        }
    }
}

fn more_tags(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(0x54_7f00)?;
    cpu.edx = mem.u32(at(cpu.edi, 0xc))?;
    let count = mem.u32(at(cpu.eax, 0x18))?;
    cmp(cpu, cpu.edx, count);
    Ok((cpu.edx as i32) < count as i32)
}

fn end_tags(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn found_tag(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(at(cpu.esi, 4))?;
    mem.set_u32(at(cpu.edi, 8), cpu.ecx)?;
    cpu.eax = mem.u32(at(cpu.esi, 4))?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn next_tag(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x12_2c70 {
        cpu.ecx = mem.u32(0x54_7f00)?;
        cpu.eax = mem.u32(at(cpu.edi, 0xc))?;
        cpu.edx = mem.u32(at(cpu.ecx, 0x18))?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = minus_one(cpu);
        cmp(cpu, cpu.eax, cpu.edx);
        if cpu.eax as i32 >= cpu.edx as i32 {
            cpu.eax = cpu.ebx;
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        push(cpu, mem, cpu.esi)?;
        return scan_tags(cpu, mem);
    }
    cpu.ecx = mem.u32(at(cpu.edi, 0x10))?;
    for offset in [0, 4, 8] {
        let group = mem.u32(at(cpu.eax, offset))?;
        cmp(cpu, cpu.ecx, group);
        if cpu.ecx == group {
            return found_tag(cpu, mem);
        }
    }
    if more_tags(cpu, mem)? {
        scan_tags(cpu, mem)
    } else {
        end_tags(cpu, mem)
    }
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown level record method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate level record method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected level record method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(cpu, &mut ctx.memory(), entry)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(cpu, &mut ctx.memory(), pc)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
