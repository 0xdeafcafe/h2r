//! The matchmaking progress, network squad browser and playlist listing
//! screens' widget routines: loaders, constructors, rows and updates. Calls
//! stay guest calls; matchmaking and the network are only reached through them.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, add_flags, byte, call, dec, imul, inc_flags, leave, logic_flags, pop_at, push_at, read,
    ret, set_byte, set_word, site, stack, sub_flags, test, word, write, zero,
};

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const LIST_CTOR: u32 = 0x24_bb00;
const BUILD_ITEMS: u32 = 0x2_0670;
const NEW_DATUMS: u32 = 0x1a_480d;
const DATUMS_VALID: u32 = 0x16_b790;
const ADD_HANDLER: u32 = 0x22_f4cd;
const FIND_CHILD: u32 = 0x22_edb8;
const SET_STRING: u32 = 0x25_3b1a;
const SET_FRAME: u32 = 0x2b_0a14;
const PLAYER_OF: u32 = 0x19_ab0e;
const SEARCH_STATE: u32 = 0x19_9d7c;
const HOPPER: u32 = 0x5_9590;
const DESTROY_ITEMS: u32 = 0x3_18d0;
const LIST_DTOR: u32 = 0x14_74e8;
const LIST_INITIALIZE: u32 = 0x24_bb9c;
const LIST_DISPOSE: u32 = 0x24_bbd0;
const LIST_UPDATE: u32 = 0x24_bd61;
const HIDE_ICON: u32 = 0x25_1963;
const SHOW_PLAYER: u32 = 0x2b_01a2;
const SET_PLAYER: u32 = 0x22_f042;
const FORMAT_PLAYER: u32 = 0x25_17e2;
const FORMAT_ANONYMOUS: u32 = 0x25_1703;
const FORMAT_EMPTY: u32 = 0x25_1778;
const HAS_VOICE: u32 = 0x5_3b40;
const VOICE_ON: u32 = 0x5_3750;
const CONSTRUCT: u32 = 0x25_19f7;
const SCREEN_CTOR: u32 = 0x22_f5ca;
const MILLISECONDS: u32 = 0x7_5870;
const LIST_CONSTRUCT: u32 = 0x25_1469;
const LOCAL_USER: u32 = 0x14_80ff;
const ADD_ITEM: u32 = 0x22_f8df;
const SCREEN_INITIALIZE: u32 = 0x22_e315;
const SCREEN_EVENT: u32 = 0x23_00ea;
const STAGE: u32 = 0x25_142f;
const LEAVE_SEARCH: u32 = 0x25_217b;
const STATE_STRING: u32 = 0x25_1bff;
const CURRENT_MAP: u32 = 0x19_a84e;
const MAP_INFO: u32 = 0x19_c5f0;
const MAP_PICTURE: u32 = 0x13_7550;
const SET_PICTURE: u32 = 0x2b_0a7b;
const LIST_CONTENTS: u32 = 0x25_2ed8;
const FOCUSED: u32 = 0x24_c447;
const SELECT: u32 = 0x24_c515;
const FOCUSED_DATUM: u32 = 0x24_c5f2;
const BROWSER_CTOR: u32 = 0x25_3221;
const POPULATE: u32 = 0x2b_1ff4;
const USE_LAST: u32 = 0x2b_1eef;
const NEXT_ITEM: u32 = 0x2b_2327;
const PLAYLIST_NAME: u32 = 0x19_44c0;
const PLAYLIST_TEXT: u32 = 0x19_4540;
const CACHED_PLAYLIST: u32 = 0x2b_221d;
const PLAYLIST_DATUM: u32 = 0x16_bae0;
const HOPPER_SELECTED: u32 = 0x2b_2181;
const UPDATE_WIDGET: u32 = 0x22_e391;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 55] = [
    (ALLOCATE, 4),
    (SHOW_SCREEN, 0),
    (LIST_CTOR, 4),
    (BUILD_ITEMS, 16),
    (NEW_DATUMS, 8),
    (DATUMS_VALID, 0),
    (ADD_HANDLER, 0),
    (FIND_CHILD, 12),
    (SET_STRING, 4),
    (SET_FRAME, 0),
    (PLAYER_OF, 0),
    (SEARCH_STATE, 0),
    (HOPPER, 0),
    (DESTROY_ITEMS, 16),
    (LIST_DTOR, 0),
    (LIST_INITIALIZE, 0),
    (LIST_DISPOSE, 0),
    (LIST_UPDATE, 0),
    (HIDE_ICON, 0),
    (SHOW_PLAYER, 4),
    (SET_PLAYER, 8),
    (FORMAT_PLAYER, 12),
    (FORMAT_ANONYMOUS, 4),
    (FORMAT_EMPTY, 4),
    (HAS_VOICE, 0),
    (VOICE_ON, 0),
    (CONSTRUCT, 12),
    (SCREEN_CTOR, 16),
    (MILLISECONDS, 0),
    (LIST_CONSTRUCT, 4),
    (LOCAL_USER, 0),
    (ADD_ITEM, 0),
    (SCREEN_INITIALIZE, 0),
    (SCREEN_EVENT, 4),
    (STAGE, 0),
    (LEAVE_SEARCH, 4),
    (STATE_STRING, 0),
    (CURRENT_MAP, 8),
    (MAP_INFO, 4),
    (MAP_PICTURE, 0),
    (SET_PICTURE, 4),
    (LIST_CONTENTS, 4),
    (FOCUSED, 0),
    (SELECT, 4),
    (FOCUSED_DATUM, 0),
    (BROWSER_CTOR, 12),
    (POPULATE, 0),
    (USE_LAST, 0),
    (NEXT_ITEM, 0),
    (PLAYLIST_NAME, 4),
    (PLAYLIST_TEXT, 4),
    (CACHED_PLAYLIST, 8),
    (PLAYLIST_DATUM, 0),
    (HOPPER_SELECTED, 8),
    (UPDATE_WIDGET, 0),
];

/// Code the bodies hand on as callbacks.
pub(crate) const REFERENCES: [u32; 8] = [
    0x24_abae, 0x14_750b, 0x7_f8a0, 0x25_30ec, 0x25_31c9, 0x25_3185, 0x2b_1ece, 0x2b_2149,
];

// In address order.
#[rustfmt::skip]
pub(crate) const SITES: [Site; 34] = [
    site(0x25_1384, 69, 0x55af_1a93_9bce_ac38, sort_team_rank, &[0x25_1390, 0x25_139d]),
    site(0x25_13c9, 51, 0x37f6_5eaf_5963_138e, sort_team, &[0x25_13d5, 0x25_13e2]),
    site(0x25_13fc, 51, 0x32d2_ee93_73e4_8d3b, sort_rank, &[0x25_1408, 0x25_1415]),
    site(0x25_142f, 58, 0xee9e_a12a_e2fb_be65, stage, &[0x25_1437, 0x25_1450]),
    site(0x25_1469, 46, 0xad89_f3a1_9ee5_f447, progress_list, &[0x25_1474, 0x25_1492]),
    site(0x25_14b5, 34, 0x4cde_24e4_92af_b5e0, progress_list_drop, &[0x25_14d0, 0x25_14d5]),
    site(0x25_14d7, 38, 0xb0f2_3b4c_9e51_fc1a, progress_list_initialize, &[0x25_14e9, 0x25_14f5]),
    site(0x25_16b3, 80, 0x9896_39da_edcd_854e, format_item, &[0x25_16e1, 0x25_16f1, 0x25_16ff]),
    site(0x25_1703, 117, 0x4873_20c1_f500_b777, anonymous_entry, &[
        0x25_1718, 0x25_172a, 0x25_1731, 0x25_173c, 0x25_1749, 0x25_1750, 0x25_1767, 0x25_1772]),
    site(0x25_1778, 106, 0xcec6_0a7b_a5e2_a9bb, empty_entry, &[
        0x25_178d, 0x25_179f, 0x25_17a6, 0x25_17b0, 0x25_17ba, 0x25_17d1, 0x25_17dc]),
    site(0x25_1977, 68, 0x4b0e_ef2b_d2d4_9792, voice_icon, &[0x25_1986, 0x25_1998, 0x25_19a1, 0x25_19b4]),
    site(0x25_19bb, 60, 0x8697_69b7_dbe5_15c0, load_progress, &[0x25_19c7, 0x25_19e1, 0x25_19f0]),
    site(0x25_19f7, 124, 0x33a2_29e1_351a_6c4e, progress_screen, &[0x25_1a12, 0x25_1a2b, 0x25_1a4f, 0x25_1a65]),
    site(0x25_1aa6, 84, 0xfb54_240c_ce39_f718, initialize_progress, &[0x25_1ab9, 0x25_1aec, 0x25_1af3]),
    site(0x25_1afa, 63, 0x20b3_7255_b60c_72cd, progress_event, &[0x25_1b1e, 0x25_1b28, 0x25_1b37]),
    site(0x25_1bff, 69, 0xa723_e489_65bb_ba13, state_string, &[]),
    site(0x25_1c68, 41, 0xd535_16a9_4076_105e, update_searching, &[0x25_1c78, 0x25_1c87, 0x25_1c8d]),
    site(0x25_20ff, 81, 0xff9f_d20e_7568_fb71, map_picture, &[0x25_2111, 0x25_211d, 0x25_2134, 0x25_2144, 0x25_214a]),
    site(0x25_2166, 21, 0x918f_e065_9420_ec9a, may_leave, &[0x25_216e]),
    site(0x25_2b5e, 20, 0x8535_f61c_6cbf_8208, server_list_empty, &[]),
    site(0x25_2b72, 152, 0x0c2e_2950_daa6_4207, browser_list, &[
        0x25_2b7e, 0x25_2b9c, 0x25_2be9, 0x25_2bf1, 0x25_2bf7, 0x25_2c04]),
    site(0x25_2c5e, 12, 0xe2ea_8347_9d9f_cdaa, browser_dispose, &[]),
    site(0x25_2ea0, 56, 0x310a_a4b1_2709_6a7b, browser_update, &[0x25_2ea9, 0x25_2eb0]),
    site(0x25_3185, 68, 0xc234_f377_65c2_4550, load_system_link, &[0x25_3192, 0x25_31b0, 0x25_31c1]),
    site(0x25_31c9, 68, 0x5c2a_8a2c_b06b_ade1, load_live, &[0x25_31d6, 0x25_31f4, 0x25_3205]),
    site(0x25_320d, 20, 0xf0e6_0c34_7228_a8d0, load_function, &[]),
    site(0x2b_1e08, 168, 0xc68d_0575_70ba_3884, playlist_list, &[
        0x2b_1e14, 0x2b_1e32, 0x2b_1e4a, 0x2b_1e95, 0x2b_1e9d, 0x2b_1eaa]),
    site(0x2b_1ece, 7, 0xa005_c5aa_ff42_f454, playlist_item, &[]),
    site(0x2b_1ed5, 26, 0x1105_6eb5_47db_64e5, initialize_playlists, &[0x2b_1ede, 0x2b_1ee5, 0x2b_1eec]),
    site(0x2b_1eef, 107, 0x5159_b6d5_9ad6_c4d6, use_last_playlist, &[0x2b_1f46, 0x2b_1f56]),
    site(0x2b_1f5f, 149, 0x2584_bc05_1dda_f204, format_playlist, &[
        0x2b_1f80, 0x2b_1fab, 0x2b_1fc4, 0x2b_1fd7, 0x2b_1fe5, 0x2b_1fed]),
    site(0x2b_2149, 56, 0xc33e_f5ca_15ae_e101, playlist_selected, &[0x2b_2160, 0x2b_217d]),
    site(0x2b_221d, 61, 0x9b5b_c400_8f89_4ba0, cached_playlist, &[]),
    site(0x2b_225a, 182, 0xf637_1872_4dba_89cd, update_playlists, &[
        0x2b_2274, 0x2b_2284, 0x2b_22a1, 0x2b_22b0, 0x2b_22c2, 0x2b_22cd, 0x2b_22d8,
        0x2b_22eb, 0x2b_22f6, 0x2b_2304, 0x2b_230c]),
];

// ---- instruction effects ----

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

fn test8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value as u8 as i8 as u32);
    value as u8 != 0
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, size: u32) -> Done {
    push_at(cpu, mem, pc, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = sub(cpu, cpu.esp, size);
    Ok(())
}

fn leave_at(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Done {
    cpu.eip = pc;
    leave(cpu, mem)
}

/// Pushes each value at its instruction.
fn pushes(cpu: &mut CpuAbi, mem: &mut Guest, values: &[(u32, u32)]) -> Done {
    for &(pc, value) in values {
        push_at(cpu, mem, pc, value)?;
    }
    Ok(())
}

// ---- matchmaking progress ----

/// `[esp+4]` and `[esp+8]` point at player handles: looks both up, ESI the
/// first and EAX the second.
fn players(
    entry: u32,
    second: u32,
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<Option<TransferAbi>, GuestFault> {
    if pc == entry {
        cpu.eax = stack(cpu, mem, entry, 4)?;
        cpu.eax = read(cpu, mem, entry + 4, cpu.eax)?;
        push_at(cpu, mem, entry + 6, cpu.esi)?;
        return call(cpu, mem, entry + 7, PLAYER_OF, entry + 0xc).map(Some);
    }
    if pc == entry + 0xc {
        cpu.esi = cpu.eax;
        cpu.eax = stack(cpu, mem, entry + 0xe, 0xc)?;
        cpu.eax = read(cpu, mem, entry + 0x12, cpu.eax)?;
        return call(cpu, mem, entry + 0x14, PLAYER_OF, second).map(Some);
    }
    Ok(None)
}

/// Compares CL, the first player's byte at `field`, with the second's in DL
/// or AL.
fn compare_field(
    cpu: &mut CpuAbi,
    mem: &Guest,
    pc: u32,
    field: u32,
    second_dl: bool,
) -> Result<(i8, i8), GuestFault> {
    let first = byte(cpu, mem, pc, cpu.esi.wrapping_add(field))?;
    low8(&mut cpu.ecx, first);
    let at = cpu.eax.wrapping_add(field);
    let second = byte(cpu, mem, pc + 3, at)?;
    low8(
        if second_dl {
            &mut cpu.edx
        } else {
            &mut cpu.eax
        },
        second,
    );
    sub_flags(cpu, first.into(), second.into(), 8);
    Ok((first as i8, second as i8))
}

/// `xor edx, edx; cmp cl, al; setcc dl`.
fn ordered(cpu: &mut CpuAbi, first: i8, second: i8, set: bool) {
    cpu.edx = zero(cpu);
    sub_flags(cpu, first as u8 as u32, second as u8 as u32, 8);
    low8(&mut cpu.edx, set.into());
}

fn sort_team_rank(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if let Some(step) = players(0x25_1384, 0x25_139d, pc, cpu, mem)? {
        return Ok(step);
    }
    let (team, other) = compare_field(cpu, mem, 0x25_139d, 0x7c, true)?;
    if team < other {
        cpu.eax = u32::MAX;
        logic_flags(cpu, u32::MAX);
        cpu.esi = pop_at(cpu, mem, 0x25_13ac)?;
        return ret(cpu, mem, 0x25_13ad, 0);
    }
    if team == other {
        let (rank, least) = compare_field(cpu, mem, 0x25_13ae, 0x7e, false)?;
        if rank >= least {
            ordered(cpu, rank, least, rank <= least);
            cpu.esi = pop_at(cpu, mem, 0x25_13c4)?;
            cpu.edx = dec(cpu, cpu.edx);
            cpu.eax = cpu.edx;
            return ret(cpu, mem, 0x25_13c8, 0);
        }
    }
    cpu.eax = zero(cpu);
    cpu.eax = inc(cpu, cpu.eax);
    cpu.esi = pop_at(cpu, mem, 0x25_13bb)?;
    ret(cpu, mem, 0x25_13bc, 0)
}

fn sort_team(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if let Some(step) = players(0x25_13c9, 0x25_13e2, pc, cpu, mem)? {
        return Ok(step);
    }
    let (team, other) = compare_field(cpu, mem, 0x25_13e2, 0x7c, false)?;
    cpu.esi = pop_at(cpu, mem, 0x25_13ea)?;
    if team > other {
        cpu.eax = zero(cpu);
        cpu.eax = inc(cpu, cpu.eax);
        return ret(cpu, mem, 0x25_13f0, 0);
    }
    ordered(cpu, team, other, team >= other);
    cpu.edx = dec(cpu, cpu.edx);
    cpu.eax = cpu.edx;
    ret(cpu, mem, 0x25_13fb, 0)
}

fn sort_rank(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if let Some(step) = players(0x25_13fc, 0x25_1415, pc, cpu, mem)? {
        return Ok(step);
    }
    let (rank, other) = compare_field(cpu, mem, 0x25_1415, 0x7e, false)?;
    cpu.esi = pop_at(cpu, mem, 0x25_141d)?;
    if rank < other {
        cpu.eax = zero(cpu);
        cpu.eax = inc(cpu, cpu.eax);
        return ret(cpu, mem, 0x25_1423, 0);
    }
    ordered(cpu, rank, other, rank <= other);
    cpu.edx = dec(cpu, cpu.edx);
    cpu.eax = cpu.edx;
    ret(cpu, mem, 0x25_142e, 0)
}

/// EAX the matchmaking stage shown, 0 to 3.
fn stage(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_142f => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = zero(cpu);
            return call(cpu, mem, 0x25_1432, SEARCH_STATE, 0x25_1437);
        }
        0x25_1437 => {
            cpu.eax = sub(cpu, cpu.eax, 4);
            let mut pushed = None;
            if cpu.eax == 0 {
                cpu.esi = zero(cpu);
                cpu.esi = inc(cpu, cpu.esi);
            } else {
                cpu.eax = dec(cpu, cpu.eax);
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    pushed = Some((0x25_145e, 2));
                } else {
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        return call(cpu, mem, 0x25_144b, HOPPER, 0x25_1450);
                    }
                    cpu.eax = dec(cpu, cpu.eax);
                    if cpu.eax == 0 {
                        pushed = Some((0x25_1446, 3));
                    }
                }
            }
            if let Some((at, value)) = pushed {
                push_at(cpu, mem, at, value)?;
                cpu.esi = pop_at(cpu, mem, 0x25_1448)?;
            }
        }
        _ => {
            cpu.ecx = zero(cpu);
            let chosen = !cmp(cpu, cpu.eax, u32::MAX);
            low8(&mut cpu.ecx, chosen.into());
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.esi = cpu.ecx;
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x25_1467)?;
    ret(cpu, mem, 0x25_1468, 0)
}

/// ESI the list: sixteen player rows.
fn progress_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_1469 => {
            let owner = stack(cpu, mem, pc, 4)?;
            push_at(cpu, mem, pc, owner)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x25_146f, LIST_CTOR, 0x25_1474)
        }
        0x25_1474 => {
            pushes(
                cpu,
                mem,
                &[(pc, 0x24_abae), (0x25_1479, 0x10), (0x25_147b, 0x80)],
            )?;
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push_at(cpu, mem, 0x25_1486, cpu.eax)?;
            write(cpu, mem, 0x25_1487, cpu.esi, 0x45_a340)?;
            call(cpu, mem, 0x25_148d, BUILD_ITEMS, 0x25_1492)
        }
        _ => {
            cpu.eax = cpu.esi;
            ret(cpu, mem, 0x25_1494, 4)
        }
    }
}

/// EAX the list: destroys its rows.
fn progress_list_drop(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_14b5 => {
            pushes(
                cpu,
                mem,
                &[(pc, cpu.esi), (0x25_14b6, 0x14_750b), (0x25_14bb, 0x10)],
            )?;
            cpu.esi = cpu.eax;
            push_at(cpu, mem, 0x25_14bf, 0x80)?;
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push_at(cpu, mem, 0x25_14ca, cpu.eax)?;
            call(cpu, mem, 0x25_14cb, DESTROY_ITEMS, 0x25_14d0)
        }
        0x25_14d0 => call(cpu, mem, pc, LIST_DTOR, 0x25_14d5),
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x25_14d5)?;
            ret(cpu, mem, 0x25_14d6, 0)
        }
    }
}

/// ECX the list: its datum array, then the base list.
fn progress_list_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_14d7 => {
            pushes(
                cpu,
                mem,
                &[
                    (pc, cpu.esi),
                    (0x25_14d8, 4),
                    (0x25_14da, 0x45_a408),
                    (0x25_14df, 0x10),
                ],
            )?;
            cpu.eax = pop_at(cpu, mem, 0x25_14e1)?;
            cpu.esi = cpu.ecx;
            return call(cpu, mem, 0x25_14e4, NEW_DATUMS, 0x25_14e9);
        }
        0x25_14e9 => {
            let made = test(cpu, cpu.eax);
            write(cpu, mem, 0x25_14eb, cpu.esi.wrapping_add(0x70), cpu.eax)?;
            if made {
                return call(cpu, mem, 0x25_14f0, DATUMS_VALID, 0x25_14f5);
            }
        }
        _ => {}
    }
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x25_14f7)?;
    Ok(TransferAbi::jump(LIST_INITIALIZE))
}

/// ECX the list, the row widget on the stack: a player, an anonymous player
/// or an empty slot.
fn format_item(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_16b3 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x25_16b4, 8)?;
            cpu.eax = read(cpu, mem, 0x25_16b8, cpu.esi.wrapping_add(0x70))?;
            if !cmp(cpu, cpu.eax, u32::MAX) {
                cpu.edx = read(cpu, mem, 0x25_16c0, cpu.ecx.wrapping_add(0x70))?;
                cpu.edx = read(cpu, mem, 0x25_16c3, cpu.edx.wrapping_add(0x44))?;
                cpu.eax &= 0xffff;
                logic_flags(cpu, cpu.eax);
                let at = cpu
                    .edx
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(2);
                cpu.eax = word(cpu, mem, 0x25_16cb, at)? as i16 as u32;
                test(cpu, cpu.eax);
                let negative = (cpu.eax as i32) < 0;
                if !negative {
                    sub_flags(cpu, cpu.eax, 0x10, 32);
                    if (cpu.eax as i32) < 0x10 {
                        pushes(
                            cpu,
                            mem,
                            &[
                                (0x25_16d9, cpu.eax),
                                (0x25_16da, cpu.esi),
                                (0x25_16db, cpu.ecx),
                            ],
                        )?;
                        return call(cpu, mem, 0x25_16dc, FORMAT_PLAYER, 0x25_16e1);
                    }
                }
                if negative {
                    sub_flags(cpu, cpu.eax, 0x10, 32);
                }
                if cpu.eax == 0x10 {
                    pushes(cpu, mem, &[(0x25_16e8, cpu.ebx), (0x25_16e9, cpu.ecx)])?;
                    cpu.ebx = cpu.esi;
                    return call(cpu, mem, 0x25_16ec, FORMAT_ANONYMOUS, 0x25_16f1);
                }
                if cmp(cpu, cpu.eax, u32::MAX) {
                    push_at(cpu, mem, 0x25_16f9, cpu.ecx)?;
                    return call(cpu, mem, 0x25_16fa, FORMAT_EMPTY, 0x25_16ff);
                }
            }
        }
        0x25_16f1 => cpu.ebx = pop_at(cpu, mem, pc)?,
        _ => {}
    }
    cpu.esi = pop_at(cpu, mem, 0x25_16ff)?;
    ret(cpu, mem, 0x25_1700, 8)
}

/// EBX the row: the anonymous player's look.
fn anonymous_entry(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let frame = cpu.ebp;
    match pc {
        0x25_1703 => {
            enter(cpu, mem, pc, 0x74)?;
            pushes(cpu, mem, &[(0x25_1709, cpu.esi), (0x25_170a, cpu.edi)])?;
            cpu.esi = zero(cpu);
            pushes(cpu, mem, &[(0x25_170d, 0), (0x25_170e, 0), (0x25_170f, 6)])?;
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x25_1713, FIND_CHILD, 0x25_1718)
        }
        0x25_1718 => {
            pushes(
                cpu,
                mem,
                &[
                    (pc, cpu.esi),
                    (0x25_1719, 1),
                    (0x25_171b, 8),
                    (0x25_171d, cpu.esi),
                    (0x25_171e, cpu.esi),
                    (0x25_171f, 0xa),
                ],
            )?;
            cpu.ecx = cpu.ebx;
            cpu.edi = cpu.eax;
            call(cpu, mem, 0x25_1725, FIND_CHILD, 0x25_172a)
        }
        0x25_172a => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x25_172c, FIND_CHILD, 0x25_1731)
        }
        0x25_1731 => {
            low16(&mut cpu.edx, 1);
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x25_1737, SET_FRAME, 0x25_173c)
        }
        0x25_173c => {
            push_at(cpu, mem, pc, 0x0e00_075e)?;
            set_byte(
                cpu,
                mem,
                0x25_1741,
                cpu.edi.wrapping_add(0x6e),
                cpu.edx as u8,
            )?;
            call(cpu, mem, 0x25_1744, SET_STRING, 0x25_1749)
        }
        0x25_1749 => {
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x25_174b, HIDE_ICON, 0x25_1750)
        }
        0x25_1750 => {
            cpu.eax = frame.wrapping_sub(0x74);
            push_at(cpu, mem, 0x25_1753, cpu.eax)?;
            cpu.edi = u32::MAX;
            logic_flags(cpu, u32::MAX);
            set_byte(cpu, mem, 0x25_1757, frame.wrapping_sub(0x16), 1)?;
            write(cpu, mem, 0x25_175b, frame.wrapping_sub(0x74), 0x20)?;
            call(cpu, mem, 0x25_1762, SHOW_PLAYER, 0x25_1767)
        }
        0x25_1767 => {
            pushes(cpu, mem, &[(pc, 1), (0x25_1769, cpu.ebx)])?;
            cpu.eax = frame.wrapping_sub(0x74);
            call(cpu, mem, 0x25_176d, SET_PLAYER, 0x25_1772)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x25_1772)?;
            cpu.esi = pop_at(cpu, mem, 0x25_1773)?;
            leave_at(cpu, mem, 0x25_1774)?;
            ret(cpu, mem, 0x25_1775, 4)
        }
    }
}

/// ESI the row: an empty slot's look.
fn empty_entry(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let frame = cpu.ebp;
    match pc {
        0x25_1778 => {
            enter(cpu, mem, pc, 0x74)?;
            pushes(cpu, mem, &[(0x25_177e, cpu.ebx), (0x25_177f, cpu.edi)])?;
            cpu.ebx = zero(cpu);
            pushes(cpu, mem, &[(0x25_1782, 0), (0x25_1783, 0), (0x25_1784, 6)])?;
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x25_1788, FIND_CHILD, 0x25_178d)
        }
        0x25_178d => {
            pushes(
                cpu,
                mem,
                &[
                    (pc, cpu.ebx),
                    (0x25_178e, 1),
                    (0x25_1790, 8),
                    (0x25_1792, cpu.ebx),
                    (0x25_1793, cpu.ebx),
                    (0x25_1794, 0xa),
                ],
            )?;
            cpu.ecx = cpu.esi;
            cpu.edi = cpu.eax;
            call(cpu, mem, 0x25_179a, FIND_CHILD, 0x25_179f)
        }
        0x25_179f => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x25_17a1, FIND_CHILD, 0x25_17a6)
        }
        0x25_17a6 => {
            low16(&mut cpu.edx, 0);
            logic_flags(cpu, 0);
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x25_17ab, SET_FRAME, 0x25_17b0)
        }
        0x25_17b0 => {
            cpu.ecx = cpu.esi;
            set_byte(
                cpu,
                mem,
                0x25_17b2,
                cpu.edi.wrapping_add(0x6e),
                cpu.ebx as u8,
            )?;
            call(cpu, mem, 0x25_17b5, HIDE_ICON, 0x25_17ba)
        }
        0x25_17ba => {
            cpu.eax = frame.wrapping_sub(0x74);
            push_at(cpu, mem, 0x25_17bd, cpu.eax)?;
            cpu.edi = u32::MAX;
            logic_flags(cpu, u32::MAX);
            set_byte(cpu, mem, 0x25_17c1, frame.wrapping_sub(0x16), 1)?;
            write(cpu, mem, 0x25_17c5, frame.wrapping_sub(0x74), 0x20)?;
            call(cpu, mem, 0x25_17cc, SHOW_PLAYER, 0x25_17d1)
        }
        0x25_17d1 => {
            pushes(cpu, mem, &[(pc, 1), (0x25_17d3, cpu.esi)])?;
            cpu.eax = frame.wrapping_sub(0x74);
            call(cpu, mem, 0x25_17d7, SET_PLAYER, 0x25_17dc)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x25_17dc)?;
            cpu.ebx = pop_at(cpu, mem, 0x25_17dd)?;
            leave_at(cpu, mem, 0x25_17de)?;
            ret(cpu, mem, 0x25_17df, 4)
        }
    }
}

/// EAX the voice index: shows the row's speaker.
fn voice_icon(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_1977 => {
            pushes(
                cpu,
                mem,
                &[
                    (pc, cpu.esi),
                    (0x25_1978, cpu.edi),
                    (0x25_1979, 0),
                    (0x25_197b, 0),
                    (0x25_197d, 8),
                ],
            )?;
            cpu.esi = cpu.eax;
            return call(cpu, mem, 0x25_1981, FIND_CHILD, 0x25_1986);
        }
        0x25_1986 => {
            cpu.edi = cpu.eax;
            if test(cpu, cpu.edi) && !cmp(cpu, cpu.esi, u32::MAX) {
                cpu.eax = cpu.esi;
                return call(cpu, mem, 0x25_1993, HAS_VOICE, 0x25_1998);
            }
        }
        0x25_1998 => {
            if test8(cpu, cpu.eax) {
                return call(cpu, mem, 0x25_199c, VOICE_ON, 0x25_19a1);
            }
            push_at(cpu, mem, 0x25_19aa, 2)?;
            cpu.edx = pop_at(cpu, mem, 0x25_19ac)?;
            cpu.ecx = cpu.edi;
            return call(cpu, mem, 0x25_19af, SET_FRAME, 0x25_19b4);
        }
        0x25_19a1 => {
            // neg al; sbb eax, eax; inc eax
            let on = cpu.eax as u8 != 0;
            sub_flags(cpu, 0, cpu.eax & 0xff, 8);
            sub_flags(cpu, 0, on.into(), 32);
            cpu.eax = 0u32.wrapping_sub(on.into());
            cpu.eax = inc(cpu, cpu.eax);
            cpu.edx = cpu.eax;
            cpu.ecx = cpu.edi;
            return call(cpu, mem, 0x25_19af, SET_FRAME, 0x25_19b4);
        }
        _ => set_byte(cpu, mem, 0x25_19b4, cpu.edi.wrapping_add(0x6e), 1)?,
    }
    cpu.edi = pop_at(cpu, mem, 0x25_19b8)?;
    cpu.esi = pop_at(cpu, mem, 0x25_19b9)?;
    ret(cpu, mem, 0x25_19ba, 0)
}

/// Stack: the load request.
fn load_progress(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_19bb => {
            pushes(
                cpu,
                mem,
                &[(pc, cpu.ebx), (0x25_19bc, cpu.edi), (0x25_19bd, 0x1cac)],
            )?;
            return call(cpu, mem, 0x25_19c2, ALLOCATE, 0x25_19c7);
        }
        0x25_19c7 => {
            test(cpu, cpu.eax);
            let made = cpu.eax != 0;
            cpu.ebx = stack(cpu, mem, 0x25_19c9, 0xc)?;
            if made {
                cpu.ecx = zero(cpu);
                let user = word(cpu, mem, 0x25_19d1, cpu.ebx.wrapping_add(2))?;
                low16(&mut cpu.ecx, user);
                push_at(cpu, mem, 0x25_19d5, cpu.ecx)?;
                for (at, field) in [(0x25_19d6, 8), (0x25_19d9, 4)] {
                    let value = read(cpu, mem, at, cpu.ebx.wrapping_add(field))?;
                    push_at(cpu, mem, at, value)?;
                }
                return call(cpu, mem, 0x25_19dc, CONSTRUCT, 0x25_19e1);
            }
            cpu.edi = zero(cpu);
        }
        0x25_19e1 => cpu.edi = cpu.eax,
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, 0x25_19f2)?;
            cpu.ebx = pop_at(cpu, mem, 0x25_19f3)?;
            return ret(cpu, mem, 0x25_19f4, 4);
        }
    }
    set_byte(cpu, mem, 0x25_19e7, cpu.edi.wrapping_add(0x6c), 1)?;
    call(cpu, mem, 0x25_19eb, SHOW_SCREEN, 0x25_19f0)
}

/// EAX the screen: screen D2h with its sixteen rows.
fn progress_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_19f7 => {
            pushes(
                cpu,
                mem,
                &[(pc, cpu.ebx), (0x25_19f8, cpu.esi), (0x25_19f9, cpu.edi)],
            )?;
            let argument = stack(cpu, mem, 0x25_19fa, 0x18)?;
            push_at(cpu, mem, 0x25_19fa, argument)?;
            cpu.edi = cpu.eax;
            for at in [0x25_1a00, 0x25_1a04] {
                let argument = stack(cpu, mem, at, 0x18)?;
                push_at(cpu, mem, at, argument)?;
            }
            push_at(cpu, mem, 0x25_1a08, 0xd2)?;
            call(cpu, mem, 0x25_1a0d, SCREEN_CTOR, 0x25_1a12)
        }
        0x25_1a12 => {
            cpu.ebx = zero(cpu);
            write(cpu, mem, 0x25_1a14, cpu.edi, 0x45_a398)?;
            write(cpu, mem, 0x25_1a1a, cpu.edi.wrapping_add(0x610), 0)?;
            write(cpu, mem, 0x25_1a20, cpu.edi.wrapping_add(0x618), 0)?;
            call(cpu, mem, 0x25_1a26, MILLISECONDS, 0x25_1a2b)
        }
        0x25_1a2b => {
            pushes(cpu, mem, &[(pc, 0x7_f8a0), (0x25_1a30, 6)])?;
            write(cpu, mem, 0x25_1a32, cpu.edi.wrapping_add(0x61c), cpu.eax)?;
            push_at(cpu, mem, 0x25_1a38, 0x200)?;
            cpu.eax = cpu.edi.wrapping_add(0x622);
            push_at(cpu, mem, 0x25_1a43, cpu.eax)?;
            set_byte(
                cpu,
                mem,
                0x25_1a44,
                cpu.edi.wrapping_add(0x620),
                cpu.ebx as u8,
            )?;
            call(cpu, mem, 0x25_1a4a, BUILD_ITEMS, 0x25_1a4f)
        }
        0x25_1a4f => {
            let owner = stack(cpu, mem, pc, 0x18)?;
            push_at(cpu, mem, pc, owner)?;
            cpu.esi = cpu.edi.wrapping_add(0x1424);
            set_word(
                cpu,
                mem,
                0x25_1a59,
                cpu.edi.wrapping_add(0x1222),
                cpu.ebx as u16,
            )?;
            call(cpu, mem, 0x25_1a60, LIST_CONSTRUCT, 0x25_1a65)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, 0x25_1a67)?;
            cpu.esi = pop_at(cpu, mem, 0x25_1a68)?;
            set_byte(cpu, mem, 0x25_1a69, 0x51_ec99, cpu.ebx as u8)?;
            cpu.ebx = pop_at(cpu, mem, 0x25_1a6f)?;
            ret(cpu, mem, 0x25_1a70, 0xc)
        }
    }
}

/// ECX the screen: builds its item from the list.
fn initialize_progress(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let frame = cpu.ebp;
    let at = |offset: u32| frame.wrapping_sub(offset);
    match pc {
        0x25_1aa6 => {
            enter(cpu, mem, pc, 0x6c)?;
            pushes(cpu, mem, &[(0x25_1aac, cpu.ebx), (0x25_1aad, cpu.esi)])?;
            cpu.ebx = cpu.ecx;
            cpu.esi = read(cpu, mem, 0x25_1ab0, cpu.ebx.wrapping_add(0x70))?;
            push_at(cpu, mem, 0x25_1ab3, cpu.edi)?;
            call(cpu, mem, 0x25_1ab4, LOCAL_USER, 0x25_1ab9)
        }
        0x25_1ab9 => {
            write(cpu, mem, pc, at(4), cpu.eax)?;
            cpu.eax = zero(cpu);
            cpu.ecx = cpu.ebx.wrapping_add(0x1424);
            write(cpu, mem, 0x25_1ac4, at(0x5c), cpu.ecx)?;
            push_at(cpu, mem, 0x25_1ac7, 0x14)?;
            for (pc, offset) in [
                (0x25_1ac9, 0x6c),
                (0x25_1acc, 0x64),
                (0x25_1acf, 0x60),
                (0x25_1ad2, 0x58),
            ] {
                write(cpu, mem, pc, at(offset), 0)?;
            }
            cpu.ecx = pop_at(cpu, mem, 0x25_1ad5)?;
            write(cpu, mem, 0x25_1ad6, at(0x68), 1)?;
            cpu.edi = at(0x54);
            let step = if cpu.eflags & 0x400 != 0 {
                4u32.wrapping_neg()
            } else {
                4
            };
            while cpu.ecx != 0 {
                write(cpu, mem, 0x25_1ae0, cpu.edi, cpu.eax)?;
                cpu.edi = cpu.edi.wrapping_add(step);
                cpu.ecx -= 1;
            }
            cpu.eax = at(0x6c);
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x25_1ae7, ADD_ITEM, 0x25_1aec)
        }
        0x25_1aec => {
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x25_1aee, SCREEN_INITIALIZE, 0x25_1af3)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x25_1af3)?;
            cpu.esi = pop_at(cpu, mem, 0x25_1af4)?;
            cpu.ebx = pop_at(cpu, mem, 0x25_1af5)?;
            leave_at(cpu, mem, 0x25_1af6)?;
            ret(cpu, mem, 0x25_1af7, 4)
        }
    }
}

/// ECX the screen and the event: back and start leave the search.
fn progress_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let forward = |cpu: &mut CpuAbi, mem: &mut Guest| {
        push_at(cpu, mem, 0x25_1b16, cpu.esi)?;
        cpu.ecx = cpu.edi;
        call(cpu, mem, 0x25_1b19, SCREEN_EVENT, 0x25_1b1e)
    };
    match pc {
        0x25_1afa => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x25_1afb, 8)?;
            let kind = read(cpu, mem, 0x25_1aff, cpu.esi)?;
            let button = cmp(cpu, kind, 5);
            push_at(cpu, mem, 0x25_1b02, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if !button {
                return forward(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x25_1b07, cpu.esi.wrapping_add(8))?;
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = dec(cpu, cpu.eax);
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    return call(cpu, mem, 0x25_1b23, STAGE, 0x25_1b28);
                }
                cpu.eax = sub(cpu, cpu.eax, 0xa);
                if cpu.eax != 0 {
                    return forward(cpu, mem);
                }
            }
            push_at(cpu, mem, 0x25_1b31, cpu.edi)?;
            return call(cpu, mem, 0x25_1b32, LEAVE_SEARCH, 0x25_1b37);
        }
        0x25_1b28 => {
            sub_flags(cpu, cpu.eax, 2, 32);
            if (cpu.eax as i32) < 2 {
                return forward(cpu, mem);
            }
            low8(&mut cpu.eax, 1);
        }
        0x25_1b37 => low8(&mut cpu.eax, 1),
        _ => {}
    }
    cpu.edi = pop_at(cpu, mem, 0x25_1b1e)?;
    cpu.esi = pop_at(cpu, mem, 0x25_1b1f)?;
    ret(cpu, mem, 0x25_1b20, 4)
}

/// EAX the screen: EAX its state's string.
fn state_string(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x25_1bff, cpu.eax.wrapping_add(0x610))?;
    sub_flags(cpu, cpu.eax, 8, 32);
    // The retail jump table at `251C44h`, in its own order.
    let (string, end) = match cpu.eax {
        0 => (0x1400_043a, 0x25_1c16),
        1 => (0x1200_043b, 0x25_1c1c),
        2 => (0x1300_043c, 0x25_1c22),
        3 => (0x1300_043d, 0x25_1c28),
        4 => (0x0e00_043e, 0x25_1c2e),
        5 => (0x0c00_043f, 0x25_1c34),
        6 | 7 => (0x0d00_0440, 0x25_1c3a),
        8 => (0x1600_0441, 0x25_1c40),
        _ => {
            logic_flags(cpu, 0);
            (0, 0x25_1c43)
        }
    };
    cpu.eax = string;
    ret(cpu, mem, end, 0)
}

/// The screen on the stack: writes the searching line.
fn update_searching(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_1c68 => {
            cpu.ecx = stack(cpu, mem, pc, 4)?;
            pushes(
                cpu,
                mem,
                &[
                    (0x25_1c6c, cpu.edi),
                    (0x25_1c6d, 0),
                    (0x25_1c6f, 2),
                    (0x25_1c71, 6),
                ],
            )?;
            return call(cpu, mem, 0x25_1c73, FIND_CHILD, 0x25_1c78);
        }
        0x25_1c78 => {
            cpu.edi = cpu.eax;
            if test(cpu, cpu.edi) {
                cpu.eax = stack(cpu, mem, 0x25_1c7e, 8)?;
                return call(cpu, mem, 0x25_1c82, STATE_STRING, 0x25_1c87);
            }
        }
        0x25_1c87 => {
            push_at(cpu, mem, pc, cpu.eax)?;
            return call(cpu, mem, 0x25_1c88, SET_STRING, 0x25_1c8d);
        }
        _ => {}
    }
    cpu.edi = pop_at(cpu, mem, 0x25_1c8d)?;
    ret(cpu, mem, 0x25_1c8e, 4)
}

/// The screen on the stack: the current map's picture.
fn map_picture(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let frame = cpu.ebp;
    match pc {
        0x25_20ff => {
            push_at(cpu, mem, pc, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            pushes(cpu, mem, &[(0x25_2102, cpu.ecx), (0x25_2103, cpu.ecx)])?;
            cpu.eax = cpu.ebp.wrapping_sub(4);
            push_at(cpu, mem, 0x25_2107, cpu.eax)?;
            cpu.eax = cpu.ebp.wrapping_sub(8);
            push_at(cpu, mem, 0x25_210b, cpu.eax)?;
            return call(cpu, mem, 0x25_210c, CURRENT_MAP, 0x25_2111);
        }
        0x25_2111 => {
            if test8(cpu, cpu.eax) {
                let map = read(cpu, mem, 0x25_2115, frame.wrapping_sub(4))?;
                push_at(cpu, mem, 0x25_2115, map)?;
                return call(cpu, mem, 0x25_2118, MAP_INFO, 0x25_211d);
            }
        }
        0x25_211d => {
            if test(cpu, cpu.eax) {
                cpu.ecx = read(cpu, mem, 0x25_2121, frame.wrapping_add(8))?;
                pushes(cpu, mem, &[(0x25_2124, cpu.esi), (0x25_2125, cpu.edi)])?;
                cpu.edi = read(cpu, mem, 0x25_2126, cpu.eax.wrapping_add(8))?;
                pushes(
                    cpu,
                    mem,
                    &[(0x25_2129, 0), (0x25_212b, 0xa), (0x25_212d, 8)],
                )?;
                return call(cpu, mem, 0x25_212f, FIND_CHILD, 0x25_2134);
            }
        }
        0x25_2134 => {
            cpu.esi = cpu.eax;
            if test(cpu, cpu.esi) {
                low16(&mut cpu.ecx, 0);
                logic_flags(cpu, 0);
                cpu.eax = cpu.edi;
                return call(cpu, mem, 0x25_213f, MAP_PICTURE, 0x25_2144);
            }
            cpu.edi = pop_at(cpu, mem, 0x25_214a)?;
            cpu.esi = pop_at(cpu, mem, 0x25_214b)?;
        }
        0x25_2144 => {
            push_at(cpu, mem, pc, cpu.eax)?;
            return call(cpu, mem, 0x25_2145, SET_PICTURE, 0x25_214a);
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x25_214a)?;
            cpu.esi = pop_at(cpu, mem, 0x25_214b)?;
        }
    }
    leave_at(cpu, mem, 0x25_214c)?;
    ret(cpu, mem, 0x25_214d, 4)
}

/// AL whether the dialog's leave answer still applies.
fn may_leave(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x25_2166 {
        push_at(cpu, mem, pc, cpu.ebx)?;
        low8(&mut cpu.ebx, 0);
        logic_flags(cpu, 0);
        return call(cpu, mem, 0x25_2169, STAGE, 0x25_216e);
    }
    sub_flags(cpu, cpu.eax, 2, 32);
    if cpu.eax as i32 >= 2 {
        inc_flags(cpu, 0);
        low8(&mut cpu.ebx, 1);
    }
    low8(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop_at(cpu, mem, 0x25_2177)?;
    ret(cpu, mem, 0x25_2178, 8)
}

// ---- network squad browser ----

fn server_list_empty(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x25_2b5e, cpu.eax.wrapping_add(0x70))?;
    if test(cpu, cpu.eax) {
        let count = read(cpu, mem, 0x25_2b65, cpu.eax.wrapping_add(0x3c))?;
        if !cmp(cpu, count, 0) {
            cpu.eax = zero(cpu);
            return ret(cpu, mem, 0x25_2b6d, 0);
        }
    }
    cpu.eax = zero(cpu);
    cpu.eax = inc(cpu, cpu.eax);
    ret(cpu, mem, 0x25_2b71, 0)
}

/// ESI the list: five rows, its datum array and its join handler.
fn browser_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let list = cpu.esi;
    let at = |offset: u32| list.wrapping_add(offset);
    match pc {
        0x25_2b72 => {
            push_at(cpu, mem, pc, cpu.edi)?;
            let owner = stack(cpu, mem, 0x25_2b73, 8)?;
            push_at(cpu, mem, 0x25_2b73, owner)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x25_2b79, LIST_CTOR, 0x25_2b7e)
        }
        0x25_2b7e => {
            pushes(
                cpu,
                mem,
                &[(pc, 0x24_abae), (0x25_2b83, 5), (0x25_2b85, 0x80)],
            )?;
            cpu.eax = at(0x88);
            write(cpu, mem, 0x25_2b91, list, 0x45_a500)?;
            push_at(cpu, mem, 0x25_2b90, cpu.eax)?;
            call(cpu, mem, 0x25_2b97, BUILD_ITEMS, 0x25_2b9c)
        }
        0x25_2b9c => {
            write(cpu, mem, pc, 0x47_0b18, u32::MAX)?;
            logic_flags(cpu, u32::MAX);
            cpu.eax = zero(cpu);
            write(cpu, mem, 0x25_2ba5, at(0x308), 0)?;
            cpu.edi = at(0x30c);
            for (pc, field) in [(0x25_2bb1, 8), (0x25_2bb4, 4), (0x25_2bb7, 0xc)] {
                write(cpu, mem, pc, cpu.edi.wrapping_add(field), 0)?;
            }
            push_at(cpu, mem, 0x25_2bba, 0xc)?;
            write(cpu, mem, 0x25_2bbc, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x25_2bc2, cpu.edi.wrapping_add(0x10), list)?;
            write(cpu, mem, 0x25_2bc5, cpu.edi.wrapping_add(0x14), 0x25_30ec)?;
            set_byte(cpu, mem, 0x25_2bcc, at(0x324), 0)?;
            let mode = byte(cpu, mem, 0x25_2bd2, cpu.esp.wrapping_add(0x10))?;
            low8(&mut cpu.eax, mode);
            pushes(cpu, mem, &[(0x25_2bd6, 0x45_a5c8), (0x25_2bdb, 0x21)])?;
            set_byte(cpu, mem, 0x25_2bdd, at(0x325), mode)?;
            cpu.eax = pop_at(cpu, mem, 0x25_2be3)?;
            call(cpu, mem, 0x25_2be4, NEW_DATUMS, 0x25_2be9)
        }
        0x25_2be9 => {
            write(cpu, mem, pc, at(0x70), cpu.eax)?;
            call(cpu, mem, 0x25_2bec, DATUMS_VALID, 0x25_2bf1)
        }
        0x25_2bf1 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            call(cpu, mem, 0x25_2bf2, LIST_CONTENTS, 0x25_2bf7)
        }
        0x25_2bf7 => {
            cpu.ecx = at(0x84);
            cpu.edx = cpu.edi;
            call(cpu, mem, 0x25_2bff, ADD_HANDLER, 0x25_2c04)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.edi = pop_at(cpu, mem, 0x25_2c06)?;
            ret(cpu, mem, 0x25_2c07, 8)
        }
    }
}

fn browser_dispose(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    write(cpu, mem, 0x25_2c5e, 0x47_0b18, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    Ok(TransferAbi::jump(LIST_DISPOSE))
}

/// ECX the list: refreshes its rows and remembers the focused one.
fn browser_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x25_2ea0 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.ecx;
            push_at(cpu, mem, 0x25_2ea3, cpu.esi)?;
            return call(cpu, mem, 0x25_2ea4, LIST_CONTENTS, 0x25_2ea9);
        }
        0x25_2ea9 => {
            cpu.eax = cpu.esi;
            return call(cpu, mem, 0x25_2eab, FOCUSED, 0x25_2eb0);
        }
        _ => {
            if !cmp(cpu, cpu.eax, u32::MAX) {
                cpu.ecx = read(cpu, mem, 0x25_2eb5, cpu.esi.wrapping_add(0x70))?;
                if test(cpu, cpu.ecx) {
                    cpu.ecx = read(cpu, mem, 0x25_2ebc, cpu.ecx.wrapping_add(0x44))?;
                    cpu.eax &= 0xffff;
                    logic_flags(cpu, cpu.eax);
                    cpu.eax = cpu.eax.wrapping_mul(3);
                    let at = cpu
                        .ecx
                        .wrapping_add(cpu.eax.wrapping_mul(4))
                        .wrapping_add(4);
                    cpu.eax = read(cpu, mem, 0x25_2ec7, at)?;
                    write(cpu, mem, 0x25_2ecb, 0x47_0b18, cpu.eax)?;
                }
            }
        }
    }
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x25_2ed2)?;
    Ok(TransferAbi::jump(LIST_UPDATE))
}

fn load_system_link(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    browser_loader(0x25_3185, false, pc, cpu, mem)
}

fn load_live(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    browser_loader(0x25_31c9, true, pc, cpu, mem)
}

/// The browser's two loaders differ only in the mode byte in BL.
fn browser_loader(entry: u32, live: bool, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc - entry {
        0 => {
            pushes(
                cpu,
                mem,
                &[
                    (entry, cpu.ebx),
                    (entry + 1, cpu.esi),
                    (entry + 2, cpu.edi),
                    (entry + 3, 0x940),
                ],
            )?;
            return call(cpu, mem, entry + 8, ALLOCATE, entry + 0xd);
        }
        0xd => {
            let made = test(cpu, cpu.eax);
            cpu.esi = stack(cpu, mem, entry + 0xf, 0x10)?;
            if made {
                cpu.ecx = zero(cpu);
                let user = word(cpu, mem, entry + 0x17, cpu.esi.wrapping_add(2))?;
                low16(&mut cpu.ecx, user);
                if live {
                    low8(&mut cpu.ebx, 1);
                } else {
                    low8(&mut cpu.ebx, 0);
                    logic_flags(cpu, 0);
                }
                cpu.edi = cpu.eax;
                push_at(cpu, mem, entry + 0x1f, cpu.ecx)?;
                for (at, field) in [(0x20, 8), (0x23, 4)] {
                    let value = read(cpu, mem, entry + at, cpu.esi.wrapping_add(field))?;
                    push_at(cpu, mem, entry + at, value)?;
                }
                return call(cpu, mem, entry + 0x26, BROWSER_CTOR, entry + 0x2b);
            }
            cpu.edi = zero(cpu);
        }
        0x2b => cpu.edi = cpu.eax,
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, entry + 0x3a)?;
            cpu.esi = pop_at(cpu, mem, entry + 0x3b)?;
            cpu.ebx = pop_at(cpu, mem, entry + 0x3c)?;
            return ret(cpu, mem, entry + 0x3d, 4);
        }
    }
    cpu.ebx = cpu.esi;
    set_byte(cpu, mem, entry + 0x33, cpu.edi.wrapping_add(0x6c), 1)?;
    call(cpu, mem, entry + 0x37, SHOW_SCREEN, entry + 0x3c)
}

/// ECX the screen: EAX the loader that opened it.
fn load_function(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mode = byte(cpu, mem, 0x25_320d, cpu.ecx.wrapping_add(0x93c))?;
    sub_flags(cpu, mode.into(), 0, 8);
    cpu.eax = if mode != 0 { 0x25_31c9 } else { 0x25_3185 };
    ret(cpu, mem, 0x25_3220, 0)
}

// ---- playlist listing ----

/// ESI the list: its sixteen rows, its cached playlists and its handler.
fn playlist_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let list = cpu.esi;
    let at = |offset: u32| list.wrapping_add(offset);
    match pc {
        0x2b_1e08 => {
            push_at(cpu, mem, pc, cpu.edi)?;
            let owner = stack(cpu, mem, 0x2b_1e09, 8)?;
            push_at(cpu, mem, 0x2b_1e09, owner)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2b_1e0f, LIST_CTOR, 0x2b_1e14)
        }
        0x2b_1e14 => {
            pushes(
                cpu,
                mem,
                &[(pc, 0x24_abae), (0x2b_1e19, 0x10), (0x2b_1e1b, 0x80)],
            )?;
            cpu.eax = at(0x88);
            write(cpu, mem, 0x2b_1e27, list, 0x45_b138)?;
            push_at(cpu, mem, 0x2b_1e26, cpu.eax)?;
            call(cpu, mem, 0x2b_1e2d, BUILD_ITEMS, 0x2b_1e32)
        }
        0x2b_1e32 => {
            pushes(
                cpu,
                mem,
                &[(pc, 0x2b_1ece), (0x2b_1e37, 0x10), (0x2b_1e39, 0x2d9c)],
            )?;
            cpu.eax = at(0x888);
            push_at(cpu, mem, 0x2b_1e44, cpu.eax)?;
            call(cpu, mem, 0x2b_1e45, BUILD_ITEMS, 0x2b_1e4a)
        }
        0x2b_1e4a => {
            write(cpu, mem, pc, at(0x2_e24c), u32::MAX)?;
            logic_flags(cpu, u32::MAX);
            cpu.eax = zero(cpu);
            for (pc, offset) in [
                (0x2b_1e53, 0x2_e248),
                (0x2b_1e59, 0x2_e249),
                (0x2b_1e5f, 0x2_e24a),
            ] {
                set_byte(cpu, mem, pc, at(offset), 0)?;
            }
            cpu.edi = at(0x2_e250);
            for (pc, field) in [(0x2b_1e6b, 8), (0x2b_1e6e, 4), (0x2b_1e71, 0xc)] {
                write(cpu, mem, pc, cpu.edi.wrapping_add(field), 0)?;
            }
            pushes(cpu, mem, &[(0x2b_1e74, 8), (0x2b_1e76, 0x45_b190)])?;
            cpu.eax = 0x1001;
            write(cpu, mem, 0x2b_1e80, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x2b_1e86, cpu.edi.wrapping_add(0x10), list)?;
            write(cpu, mem, 0x2b_1e89, cpu.edi.wrapping_add(0x14), 0x2b_2149)?;
            call(cpu, mem, 0x2b_1e90, NEW_DATUMS, 0x2b_1e95)
        }
        0x2b_1e95 => {
            write(cpu, mem, pc, at(0x70), cpu.eax)?;
            call(cpu, mem, 0x2b_1e98, DATUMS_VALID, 0x2b_1e9d)
        }
        0x2b_1e9d => {
            cpu.ecx = at(0x84);
            cpu.edx = cpu.edi;
            call(cpu, mem, 0x2b_1ea5, ADD_HANDLER, 0x2b_1eaa)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.edi = pop_at(cpu, mem, 0x2b_1eac)?;
            ret(cpu, mem, 0x2b_1ead, 4)
        }
    }
}

/// Constructs one cached playlist.
fn playlist_item(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    write(cpu, mem, 0x2b_1ed0, cpu.eax.wrapping_add(4), u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    ret(cpu, mem, 0x2b_1ed4, 0)
}

/// ECX the list.
fn initialize_playlists(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_1ed5 => {
            pushes(cpu, mem, &[(pc, cpu.ebx), (0x2b_1ed6, cpu.edi)])?;
            cpu.edi = cpu.ecx;
            call(cpu, mem, 0x2b_1ed9, POPULATE, 0x2b_1ede)
        }
        0x2b_1ede => {
            cpu.ecx = cpu.edi;
            call(cpu, mem, 0x2b_1ee0, LIST_INITIALIZE, 0x2b_1ee5)
        }
        0x2b_1ee5 => {
            cpu.ebx = cpu.edi;
            call(cpu, mem, 0x2b_1ee7, USE_LAST, 0x2b_1eec)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2b_1eec)?;
            cpu.ebx = pop_at(cpu, mem, 0x2b_1eed)?;
            ret(cpu, mem, 0x2b_1eee, 0)
        }
    }
}

/// EBX the list: focuses the last used playlist's row.
fn use_last_playlist(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        let frame = cpu.ebp;
        pc = match pc {
            0x2b_1eef => {
                enter(cpu, mem, pc, 0x10)?;
                let done = byte(cpu, mem, 0x2b_1ef5, cpu.ebx.wrapping_add(0x2_e24a))?;
                sub_flags(cpu, done.into(), 0, 8);
                if done != 0 {
                    0x2b_1f58
                } else {
                    push_at(cpu, mem, 0x2b_1efe, cpu.esi)?;
                    cpu.esi = read(cpu, mem, 0x2b_1eff, 0x51_0990)?;
                    if cmp(cpu, cpu.esi, u32::MAX) {
                        0x2b_1f57
                    } else {
                        let frame = cpu.ebp;
                        cpu.eax = read(cpu, mem, 0x2b_1f0a, cpu.ebx.wrapping_add(0x70))?;
                        write(cpu, mem, 0x2b_1f0d, frame.wrapping_sub(4), u32::MAX)?;
                        logic_flags(cpu, u32::MAX);
                        write(cpu, mem, 0x2b_1f11, frame.wrapping_sub(8), u32::MAX)?;
                        push_at(cpu, mem, 0x2b_1f15, cpu.edi)?;
                        write(cpu, mem, 0x2b_1f16, frame.wrapping_sub(0xc), cpu.eax)?;
                        0x2b_1f3e
                    }
                }
            }
            0x2b_1f3e => {
                cpu.edi = frame.wrapping_sub(0x10);
                return call(cpu, mem, 0x2b_1f41, NEXT_ITEM, 0x2b_1f46);
            }
            0x2b_1f46 => {
                if !test8(cpu, cpu.eax) {
                    0x2b_1f56
                } else {
                    last_matches(cpu, mem)?
                }
            }
            0x2b_1f4c => {
                let row = read(cpu, mem, pc, frame.wrapping_sub(8))?;
                push_at(cpu, mem, pc, row)?;
                cpu.edi = cpu.ebx;
                return call(cpu, mem, 0x2b_1f51, SELECT, 0x2b_1f56);
            }
            0x2b_1f56 => {
                cpu.edi = pop_at(cpu, mem, pc)?;
                0x2b_1f57
            }
            0x2b_1f57 => {
                cpu.esi = pop_at(cpu, mem, pc)?;
                0x2b_1f58
            }
            _ => {
                leave_at(cpu, mem, 0x2b_1f58)?;
                return ret(cpu, mem, 0x2b_1f59, 0);
            }
        };
    }
}

/// Selects the iterator's item if it is the saved playlist.
fn last_matches(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    const NEXT: u32 = 0x2b_1f3e;
    cpu.eax = read(cpu, mem, 0x2b_1f1b, cpu.ebp.wrapping_sub(0x10))?;
    cpu.ecx = zero(cpu);
    let flags = byte(cpu, mem, 0x2b_1f20, cpu.eax.wrapping_add(2))?;
    cpu.ecx = u32::from(flags >> 1);
    if test8(cpu, cpu.ecx & 1) {
        return Ok(NEXT);
    }
    let allowed = byte(cpu, mem, 0x2b_1f2a, cpu.ebx.wrapping_add(0x2_e248))?;
    sub_flags(cpu, allowed.into(), 0, 8);
    if allowed == 0 {
        return Ok(NEXT);
    }
    let flags = byte(cpu, mem, 0x2b_1f33, cpu.eax.wrapping_add(2))?;
    if !test8(cpu, u32::from(flags & 1)) {
        return Ok(NEXT);
    }
    let id = read(cpu, mem, 0x2b_1f39, cpu.eax.wrapping_add(4))?;
    Ok(if cmp(cpu, id, cpu.esi) {
        0x2b_1f4c
    } else {
        NEXT
    })
}

/// ECX the list and the row on the stack: the playlist's name.
fn format_playlist(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let frame = cpu.ebp;
    let name = |cpu: &mut CpuAbi, mem: &mut Guest| {
        cpu.eax = read(cpu, mem, 0x2b_1fde, cpu.edi)?;
        cpu.ecx = cpu.edi;
        let target = read(cpu, mem, 0x2b_1fe2, cpu.eax.wrapping_add(0x3c))?;
        call(cpu, mem, 0x2b_1fe2, target, 0x2b_1fe5)
    };
    match pc {
        0x2b_1f5f => {
            enter(cpu, mem, pc, 0x20)?;
            pushes(cpu, mem, &[(0x2b_1f65, cpu.ebx), (0x2b_1f66, cpu.esi)])?;
            cpu.esi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x2b_1f69, cpu.ebp.wrapping_add(8))?;
            cpu.ebx = read(cpu, mem, 0x2b_1f6c, cpu.ecx.wrapping_add(0x70))?;
            if !cmp(cpu, cpu.ebx, u32::MAX) {
                pushes(
                    cpu,
                    mem,
                    &[
                        (0x2b_1f74, cpu.edi),
                        (0x2b_1f75, 0),
                        (0x2b_1f77, 0),
                        (0x2b_1f79, 6),
                    ],
                )?;
                return call(cpu, mem, 0x2b_1f7b, FIND_CHILD, 0x2b_1f80);
            }
        }
        0x2b_1f80 => {
            cpu.edi = cpu.eax;
            if test(cpu, cpu.edi) {
                cpu.eax = read(cpu, mem, 0x2b_1f86, cpu.esi.wrapping_add(0x70))?;
                cpu.eax = read(cpu, mem, 0x2b_1f89, cpu.eax.wrapping_add(0x44))?;
                cpu.ebx &= 0xffff;
                cpu.ecx = zero(cpu);
                cpu.eax = cpu.eax.wrapping_add(cpu.ebx.wrapping_mul(8));
                let flags = byte(cpu, mem, 0x2b_1f97, cpu.eax.wrapping_add(2))?;
                cpu.ecx = u32::from(flags >> 1);
                if test8(cpu, cpu.ecx & 1) {
                    push_at(cpu, mem, 0x2b_1fa1, 0x1300_01a1)?;
                    return call(cpu, mem, 0x2b_1fa6, SET_STRING, 0x2b_1fab);
                }
                let flags = byte(cpu, mem, 0x2b_1fad, cpu.eax.wrapping_add(2))?;
                let cached = test8(cpu, u32::from(flags & 1));
                cpu.ebx = 0x45_0aac;
                if cached {
                    cpu.eax = read(cpu, mem, 0x2b_1fb8, cpu.eax.wrapping_add(4))?;
                    cpu.ecx = frame.wrapping_sub(0x20);
                    push_at(cpu, mem, 0x2b_1fbe, cpu.ecx)?;
                    return call(cpu, mem, 0x2b_1fbf, PLAYLIST_NAME, 0x2b_1fc4);
                }
                let id = read(cpu, mem, 0x2b_1fcd, cpu.eax.wrapping_add(4))?;
                pushes(cpu, mem, &[(0x2b_1fcd, id), (0x2b_1fd0, 0)])?;
                return call(cpu, mem, 0x2b_1fd2, CACHED_PLAYLIST, 0x2b_1fd7);
            }
            cpu.edi = pop_at(cpu, mem, 0x2b_1fed)?;
        }
        0x2b_1fc4 => {
            if test8(cpu, cpu.eax) {
                cpu.ebx = frame.wrapping_sub(0x20);
            }
            return name(cpu, mem);
        }
        0x2b_1fd7 => {
            if test(cpu, cpu.eax) {
                cpu.ebx = cpu.eax.wrapping_add(4);
            }
            return name(cpu, mem);
        }
        0x2b_1fe5 => {
            cpu.edx = read(cpu, mem, pc, cpu.eax)?;
            push_at(cpu, mem, 0x2b_1fe7, cpu.ebx)?;
            cpu.ecx = cpu.eax;
            let target = read(cpu, mem, 0x2b_1fea, cpu.edx.wrapping_add(4))?;
            return call(cpu, mem, 0x2b_1fea, target, 0x2b_1fed);
        }
        _ => cpu.edi = pop_at(cpu, mem, 0x2b_1fed)?,
    }
    cpu.esi = pop_at(cpu, mem, 0x2b_1fee)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_1fef)?;
    leave_at(cpu, mem, 0x2b_1ff0)?;
    ret(cpu, mem, 0x2b_1ff1, 8)
}

/// ECX the list; `[esp+8]` points at the pressed row's handle.
fn playlist_selected(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_2149 => {
            cpu.eax = stack(cpu, mem, pc, 8)?;
            cpu.eax = read(cpu, mem, 0x2b_214d, cpu.eax)?;
            let none = cmp(cpu, cpu.eax, u32::MAX);
            push_at(cpu, mem, 0x2b_2152, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if !none {
                push_at(cpu, mem, 0x2b_2157, cpu.esi)?;
                cpu.esi = read(cpu, mem, 0x2b_2158, cpu.edi.wrapping_add(0x70))?;
                return call(cpu, mem, 0x2b_215b, PLAYLIST_DATUM, 0x2b_2160);
            }
        }
        0x2b_2160 => {
            let found = test(cpu, cpu.eax);
            cpu.esi = pop_at(cpu, mem, 0x2b_2162)?;
            if found {
                let flags = byte(cpu, mem, 0x2b_2165, cpu.eax.wrapping_add(2))?;
                if test8(cpu, u32::from(flags & 1)) {
                    cpu.ecx = stack(cpu, mem, 0x2b_216b, 8)?;
                    cpu.ecx = read(cpu, mem, 0x2b_216f, cpu.ecx)?;
                    let id = read(cpu, mem, 0x2b_2171, cpu.ecx.wrapping_add(4))?;
                    pushes(cpu, mem, &[(0x2b_2171, id), (0x2b_2174, cpu.edi)])?;
                    cpu.edi = read(cpu, mem, 0x2b_2175, cpu.eax.wrapping_add(4))?;
                    return call(cpu, mem, 0x2b_2178, HOPPER_SELECTED, 0x2b_217d);
                }
            }
        }
        _ => {}
    }
    cpu.edi = pop_at(cpu, mem, 0x2b_217d)?;
    ret(cpu, mem, 0x2b_217e, 8)
}

/// ESI the list and a mode and id on the stack: EAX the cached playlist's
/// data, or zero.
fn cached_playlist(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push_at(cpu, mem, 0x2b_221d, cpu.edi)?;
    cpu.edi = zero(cpu);
    cpu.ecx = zero(cpu);
    cpu.edx = cpu.esi.wrapping_add(0x88c);
    loop {
        let mode = byte(cpu, mem, 0x2b_2228, cpu.edx.wrapping_sub(4))?;
        low8(&mut cpu.eax, mode);
        let wanted = byte(cpu, mem, 0x2b_222b, cpu.esp.wrapping_add(8))?;
        sub_flags(cpu, mode.into(), wanted.into(), 8);
        if mode == wanted {
            cpu.eax = read(cpu, mem, 0x2b_2231, cpu.edx)?;
            let id = stack(cpu, mem, 0x2b_2233, 0xc)?;
            if cmp(cpu, cpu.eax, id) {
                cpu.ecx = imul(cpu, cpu.ecx, 0x2d9c);
                cpu.edi = cpu.ecx.wrapping_add(cpu.esi).wrapping_add(0x890);
                break;
            }
        }
        cpu.ecx = inc(cpu, cpu.ecx);
        cpu.edx = add(cpu, cpu.edx, 0x2d9c);
        sub_flags(cpu, cpu.ecx, 0x10, 32);
        if cpu.ecx >= 0x10 {
            break;
        }
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop_at(cpu, mem, 0x2b_2256)?;
    ret(cpu, mem, 0x2b_2257, 8)
}

/// Calls the text widget's virtual `+3Ch` for its text buffer.
fn text_of(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, widget: u32, resume: u32) -> Step {
    cpu.eax = read(cpu, mem, pc, widget)?;
    cpu.ecx = widget;
    let target = read(cpu, mem, pc + 4, cpu.eax.wrapping_add(0x3c))?;
    call(cpu, mem, pc + 4, target, resume)
}

/// ECX the screen: the focused playlist's name and description.
fn update_playlists(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        let frame = cpu.ebp;
        pc = match pc {
            0x2b_225a => {
                enter(cpu, mem, pc, 0x124)?;
                pushes(cpu, mem, &[(0x2b_2263, cpu.esi), (0x2b_2264, cpu.edi)])?;
                cpu.edi = cpu.ecx;
                cpu.esi = cpu.edi.wrapping_add(0x614);
                cpu.eax = cpu.esi;
                return call(cpu, mem, 0x2b_226f, FOCUSED, 0x2b_2274);
            }
            0x2b_2274 => {
                if cmp(cpu, cpu.eax, u32::MAX) {
                    0x2b_2305
                } else {
                    cpu.ecx = cpu.esi;
                    return call(cpu, mem, 0x2b_227f, FOCUSED_DATUM, 0x2b_2284);
                }
            }
            0x2b_2284 => {
                if !test(cpu, cpu.eax) {
                    0x2b_2305
                } else {
                    cpu.eax = read(cpu, mem, 0x2b_2288, cpu.eax.wrapping_add(4))?;
                    let none = cmp(cpu, cpu.eax, u32::MAX);
                    write(cpu, mem, 0x2b_228e, frame.wrapping_sub(4), cpu.eax)?;
                    if none {
                        0x2b_2305
                    } else {
                        pushes(
                            cpu,
                            mem,
                            &[
                                (0x2b_2293, cpu.ebx),
                                (0x2b_2294, 0),
                                (0x2b_2296, 3),
                                (0x2b_2298, 6),
                            ],
                        )?;
                        cpu.ecx = cpu.edi;
                        return call(cpu, mem, 0x2b_229c, FIND_CHILD, 0x2b_22a1);
                    }
                }
            }
            0x2b_22a1 => {
                pushes(cpu, mem, &[(pc, 0), (0x2b_22a3, 4), (0x2b_22a5, 6)])?;
                cpu.ecx = cpu.edi;
                cpu.esi = cpu.eax;
                return call(cpu, mem, 0x2b_22ab, FIND_CHILD, 0x2b_22b0);
            }
            0x2b_22b0 => {
                let titled = test(cpu, cpu.esi);
                cpu.ebx = cpu.eax;
                if titled {
                    cpu.eax = frame.wrapping_sub(0x24);
                    push_at(cpu, mem, 0x2b_22b9, cpu.eax)?;
                    cpu.eax = read(cpu, mem, 0x2b_22ba, frame.wrapping_sub(4))?;
                    return call(cpu, mem, 0x2b_22bd, PLAYLIST_NAME, 0x2b_22c2);
                }
                0x2b_22d8
            }
            0x2b_22c2 => {
                if test8(cpu, cpu.eax) {
                    return text_of(cpu, mem, 0x2b_22c6, cpu.esi, 0x2b_22cd);
                }
                0x2b_22d8
            }
            0x2b_22cd => {
                cpu.edx = read(cpu, mem, pc, cpu.eax)?;
                cpu.ecx = frame.wrapping_sub(0x24);
                push_at(cpu, mem, 0x2b_22d2, cpu.ecx)?;
                cpu.ecx = cpu.eax;
                let target = read(cpu, mem, 0x2b_22d5, cpu.edx.wrapping_add(4))?;
                return call(cpu, mem, 0x2b_22d5, target, 0x2b_22d8);
            }
            0x2b_22d8 => {
                if !test(cpu, cpu.ebx) {
                    0x2b_2304
                } else {
                    cpu.eax = frame.wrapping_sub(0x124);
                    push_at(cpu, mem, 0x2b_22e2, cpu.eax)?;
                    cpu.eax = read(cpu, mem, 0x2b_22e3, frame.wrapping_sub(4))?;
                    return call(cpu, mem, 0x2b_22e6, PLAYLIST_TEXT, 0x2b_22eb);
                }
            }
            0x2b_22eb => {
                if test8(cpu, cpu.eax) {
                    return text_of(cpu, mem, 0x2b_22ef, cpu.ebx, 0x2b_22f6);
                }
                0x2b_2304
            }
            0x2b_22f6 => {
                cpu.edx = read(cpu, mem, pc, cpu.eax)?;
                cpu.ecx = frame.wrapping_sub(0x124);
                push_at(cpu, mem, 0x2b_22fe, cpu.ecx)?;
                cpu.ecx = cpu.eax;
                let target = read(cpu, mem, 0x2b_2301, cpu.edx.wrapping_add(4))?;
                return call(cpu, mem, 0x2b_2301, target, 0x2b_2304);
            }
            0x2b_2304 => {
                cpu.ebx = pop_at(cpu, mem, pc)?;
                0x2b_2305
            }
            0x2b_2305 => {
                cpu.ecx = cpu.edi;
                return call(cpu, mem, 0x2b_2307, UPDATE_WIDGET, 0x2b_230c);
            }
            _ => {
                cpu.edi = pop_at(cpu, mem, 0x2b_230c)?;
                cpu.esi = pop_at(cpu, mem, 0x2b_230d)?;
                leave_at(cpu, mem, 0x2b_230e)?;
                return ret(cpu, mem, 0x2b_230f, 0);
            }
        };
    }
}

#[cfg(test)]
mod tests;
