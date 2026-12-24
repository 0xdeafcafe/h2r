//! Menu selection and list state: the custom-game variant list and the Y
//! menu of a selected player.
//!
//! Each body takes the program counter it runs from: the entry, or a
//! continuation after one of its calls.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:menu_selection";
pub(crate) const NAME: &str = "Menu selection";

// Callees.
const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const VARIANT_SCREEN_NEW: u32 = 0x2c_9ddb;
const PRIVILEGES_SCREEN_NEW: u32 = 0x2b_5444;
const MESSAGE_SCREEN_NEW: u32 = 0x2c_7224;
const DESTROY_LIST: u32 = 0x22_f092;
const DESTROY_ARRAY: u32 = 0x3_18d0;
const DESTROY_LIST_SCREEN: u32 = 0x14_74e8;
const DESTROY_SCREEN: u32 = 0x14_73d0;
const DESTROY_VARIANT_LIST: u32 = 0x2c_9e69;
const DESTROY_PRIVILEGES_LIST: u32 = 0x2b_53a7;
const PROFILES_FILL: u32 = 0x2c_a225;
const INPUT_RESET: u32 = 0x14_8a58;
const LIST_SCREEN_SHOWN: u32 = 0x24_bb9c;
const SELECT_LAST_VARIANT: u32 = 0x2c_9fa2;
const PROFILES_RESET: u32 = 0x2c_a244;
const LIST_UPDATE: u32 = 0x24_bd61;
const GAME_LIST_RESET: u32 = 0x2c_a0d9;
const DATUM_FIRST: u32 = 0x16_bbc0;
const DATUM_AT: u32 = 0x16_bb50;
const LIST_SELECT: u32 = 0x24_c515;
const LIST_SELECTED: u32 = 0x24_c447;
const FILE_CLOSE: u32 = 0x14_8b27;
const VIEW_MESSAGE: u32 = 0x2b_5ecb;
const VIEW_MESSAGE_SCREEN: u32 = 0x2b_61ce;
const JOIN_SQUAD: u32 = 0x2b_5ef9;
const TRANSFER_LEADERSHIP: u32 = 0x2b_5f2e;
const SEND_FEEDBACK: u32 = 0x2b_5f6a;
const SEND_INVITE: u32 = 0x2b_5f7e;
const BOOT_FROM_CLAN: u32 = 0x2b_5fab;
const SET_MUTE: u32 = 0x2b_5fcb;
const UNSET_MUTE: u32 = 0x2b_6021;
const CHANGE_PRIVILEGES: u32 = 0x2b_6068;
const BOOT_FROM_SQUAD: u32 = 0x2b_60e3;
const CONFIRM: u32 = 0x19_b5af;
const JOIN: u32 = 0x23_8ea7;
const FEEDBACK: u32 = 0x23_8ee3;
const CAN_INVITE: u32 = 0x23_9abe;
const PLAYER_ACTION: u32 = 0x23_8e42;
const CLAN_REMOVE: u32 = 0x23_93ae;
const FRIEND_ADD: u32 = 0x23_914b;
const FRIEND_REMOVE: u32 = 0x23_9197;
const INVITE_ACCEPT: u32 = 0x23_90f8;
const INVITE_DECLINE: u32 = 0x23_922e;
const REQUEST_CANCEL: u32 = 0x23_9277;
const WINDOW_OF: u32 = 0x22_eeee;
const WINDOW_CLOSE: u32 = 0x22_e957;
const LIGHT_RELEASE: u32 = 0x6_b640;
const SOUND_RELEASE: u32 = 0x7_b650;
const IN_MAIN_MENU: u32 = 0x14_90ec;
const MENU_RESUME: u32 = 0x1a_35c8;
const PLAYER_LIST_DESTROY: u32 = 0x23_76c8;
const OPEN_PLAYER_OPTIONS: u32 = 0x2b_71a6;
const DISPLAY_OR_SELECT: u32 = 0x2b_70a3;

// Globals.
const GAME: u32 = 0x4e_6948;
const DELETING_PROFILE: u32 = 0x50_933c;
const PRIVILEGES_LIST: u32 = 0x51_ecd0;
const EDITED_PROFILE: u32 = 0x54_e49c;

const ARRAY_DTOR: u32 = 0x14_750b;
const PRIVILEGES_VTABLE: u32 = 0x45_bab0;
const PLAYER_MENU_VTABLE: u32 = 0x45_bbd0;
/// The callbacks confirmation dialogs take.
const CONFIRM_JOIN: u32 = 0x2b_5eeb;
const CONFIRM_BOOT_CLAN: u32 = 0x2b_5f9b;
const CONFIRM_BOOT_SQUAD: u32 = 0x2b_609b;
/// The player menu's choices, one address an item kind.
const CHOICES: u32 = 0x2b_5e7b;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body, without its jump table.
    hash: u64,
    run: Run,
    targets: &'static [u32],
    resumes: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u64, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        targets: &[],
        resumes: &[],
    }
}

impl Site {
    const fn calling(mut self, targets: &'static [u32], resumes: &'static [u32]) -> Self {
        self.targets = targets;
        self.resumes = resumes;
        self
    }
}

const VARIANT_TARGETS: &[u32] = &[ALLOCATE, VARIANT_SCREEN_NEW, SHOW_SCREEN];

/// A variant list loader; `$build` and `$show` offset its later calls.
macro_rules! variants {
    ($entry:literal, $len:literal, $hash:literal, $build:literal, $show:literal) => {
        site($entry, $len, $hash, load_variants).calling(
            VARIANT_TARGETS,
            &[$entry + 0xc, $entry + $build, $entry + $show],
        )
    };
}

// In address order.
static SITES: [Site; 50] = [
    site(
        0x2b_53a7,
        67,
        0x5380_b8c8_f6cc_d7c9,
        destroy_privileges_list,
    )
    .calling(
        &[DESTROY_LIST, DESTROY_ARRAY, DESTROY_LIST_SCREEN],
        &[0x2b_53cb, 0x2b_53e3, 0x2b_53e8],
    ),
    site(0x2b_5406, 62, 0x0e6f_c40e_f592_f847, load_privileges).calling(
        &[ALLOCATE, PRIVILEGES_SCREEN_NEW, SHOW_SCREEN],
        &[0x2b_5412, 0x2b_542e, 0x2b_543d],
    ),
    site(
        0x2b_549d,
        21,
        0x699c_ee94_2a25_baa5,
        destroy_privileges_screen,
    )
    .calling(
        &[DESTROY_PRIVILEGES_LIST, DESTROY_SCREEN],
        &[0x2b_54ab, 0x2b_54b0],
    ),
    site(0x2b_54b2, 66, 0x0f7c_790d_00f3_eea1, load_message).calling(
        &[ALLOCATE, MESSAGE_SCREEN_NEW, SHOW_SCREEN],
        &[0x2b_54be, 0x2b_54da, 0x2b_54ed],
    ),
    site(0x2b_5d3b, 320, 0x8e70_d296_1426_a3e6, option_selected).calling(
        &[
            VIEW_MESSAGE,
            FRIEND_ADD,
            FRIEND_REMOVE,
            JOIN_SQUAD,
            TRANSFER_LEADERSHIP,
            SEND_FEEDBACK,
            SEND_INVITE,
            INVITE_ACCEPT,
            INVITE_DECLINE,
            PLAYER_ACTION,
            CHANGE_PRIVILEGES,
            SET_MUTE,
            UNSET_MUTE,
            BOOT_FROM_SQUAD,
            REQUEST_CANCEL,
            BOOT_FROM_CLAN,
            CLAN_REMOVE,
            WINDOW_OF,
            WINDOW_CLOSE,
        ],
        &[
            0x2b_5d73, 0x2b_5d82, 0x2b_5d91, 0x2b_5d9f, 0x2b_5daa, 0x2b_5db9, 0x2b_5dc0, 0x2b_5dd1,
            0x2b_5ddc, 0x2b_5dec, 0x2b_5dff, 0x2b_5e10, 0x2b_5e1a, 0x2b_5e28, 0x2b_5e36, 0x2b_5e43,
            0x2b_5e55, 0x2b_5e62, 0x2b_5e76,
        ],
    ),
    site(0x2b_5ecb, 32, 0x6145_1205_4da1_ce9a, view_message)
        .calling(&[VIEW_MESSAGE_SCREEN], &[0x2b_5ee8]),
    site(0x2b_5eeb, 14, 0xbd15_ad32_8777_2108, confirm_join).calling(&[JOIN], &[0x2b_5ef4]),
    site(0x2b_5ef9, 53, 0x58c5_9d15_0656_6f13, join_squad)
        .calling(&[CONFIRM, JOIN], &[0x2b_5f24, 0x2b_5f2d]),
    site(0x2b_5f6a, 20, 0xa782_d0b2_ec8c_4b61, send_feedback).calling(&[FEEDBACK], &[0x2b_5f74]),
    site(0x2b_5f7e, 29, 0x5a31_ddcf_7969_bacb, send_invite)
        .calling(&[CAN_INVITE, PLAYER_ACTION], &[0x2b_5f89, 0x2b_5f9a]),
    site(0x2b_5f9b, 16, 0x8913_3334_b4d1_2b75, confirm_boot_clan)
        .calling(&[CLAN_REMOVE], &[0x2b_5fa6]),
    site(0x2b_5fab, 32, 0xb745_28b7_506a_8722, boot_from_clan).calling(&[CONFIRM], &[0x2b_5fca]),
    site(0x2b_60e3, 35, 0xd0b8_e9f9_83c1_eeaf, boot_from_squad).calling(&[CONFIRM], &[0x2b_6105]),
    site(0x2b_6301, 94, 0x45a3_6381_c0dc_7f82, destroy_player_menu).calling(
        &[
            LIGHT_RELEASE,
            SOUND_RELEASE,
            IN_MAIN_MENU,
            MENU_RESUME,
            PLAYER_LIST_DESTROY,
            DESTROY_SCREEN,
        ],
        &[
            0x2b_631e, 0x2b_6333, 0x2b_6340, 0x2b_634b, 0x2b_6356, 0x2b_635b,
        ],
    ),
    site(0x2b_7152, 16, 0x6899_89d5_b545_8e4b, options_for_friend)
        .calling(&[OPEN_PLAYER_OPTIONS], &[0x2b_715e]),
    site(0x2b_7162, 17, 0x9cde_7585_7823_0b94, options_for_friend)
        .calling(&[OPEN_PLAYER_OPTIONS], &[0x2b_716f]),
    site(0x2b_7173, 17, 0x3fb6_b6cb_fc0d_ab74, options_for_friend)
        .calling(&[OPEN_PLAYER_OPTIONS], &[0x2b_7180]),
    site(0x2b_7184, 17, 0x5611_6ef8_f2f9_30ac, options_for_friend)
        .calling(&[OPEN_PLAYER_OPTIONS], &[0x2b_7191]),
    site(0x2b_7195, 17, 0x8555_ab78_a4ef_c0c4, options_for_friend)
        .calling(&[OPEN_PLAYER_OPTIONS], &[0x2b_71a2]),
    site(0x2b_71f0, 17, 0x232b_3f5f_631e_318d, message_or_player)
        .calling(&[DISPLAY_OR_SELECT], &[0x2b_71fd]),
    site(0x2b_7201, 17, 0x79d1_0b78_d725_2a9b, message_or_player)
        .calling(&[DISPLAY_OR_SELECT], &[0x2b_720e]),
    site(0x2b_7212, 17, 0x2eeb_a19b_b4d1_f095, message_or_player)
        .calling(&[DISPLAY_OR_SELECT], &[0x2b_721f]),
    site(0x2b_7223, 17, 0x7732_031f_3d34_c277, message_or_player)
        .calling(&[DISPLAY_OR_SELECT], &[0x2b_7230]),
    site(0x2b_7234, 47, 0x7297_701c_5cbb_d250, load_function),
    site(0x2c_9e26, 37, 0x7419_669c_d3a5_826c, pre_initialize),
    site(0x2c_9e69, 54, 0x5c07_4735_5a09_7a2d, destroy_variant_list).calling(
        &[DESTROY_LIST, DESTROY_ARRAY, DESTROY_LIST_SCREEN],
        &[0x2c_9e80, 0x2c_9e98, 0x2c_9e9d],
    ),
    site(0x2c_9e9f, 21, 0x5188_6702_87f6_e302, destroy_variant_screen).calling(
        &[DESTROY_VARIANT_LIST, DESTROY_SCREEN],
        &[0x2c_9ead, 0x2c_9eb2],
    ),
    site(0x2c_9f73, 47, 0x50b1_72bd_3004_7494, initialize_variants).calling(
        &[
            PROFILES_FILL,
            INPUT_RESET,
            LIST_SCREEN_SHOWN,
            SELECT_LAST_VARIANT,
        ],
        &[0x2c_9f7d, 0x2c_9f82, 0x2c_9f89, 0x2c_9fa0],
    ),
    site(0x2c_a091, 72, 0xc286_fab5_1778_06e7, update_profiles)
        .calling(&[PROFILES_RESET, LIST_UPDATE], &[0x2c_a0bf]),
    site(0x2c_a225, 31, 0x6888_bf02_5dd9_fc92, fill_profiles).calling(
        &[GAME_LIST_RESET, DATUM_FIRST, LIST_SELECT],
        &[0x2c_a230, 0x2c_a23b, 0x2c_a241],
    ),
    site(0x2c_a244, 64, 0x1b75_89a6_d2aa_cb66, reset_profiles).calling(
        &[LIST_SELECTED, GAME_LIST_RESET, DATUM_AT, LIST_SELECT],
        &[0x2c_a24d, 0x2c_a25c, 0x2c_a27b, 0x2c_a281],
    ),
    variants!(0x2c_a5d8, 88, 0xd056_32aa_877b_610a, 0x2a, 0x51),
    variants!(0x2c_a630, 91, 0xe188_dba3_74df_1f51, 0x2d, 0x54),
    variants!(0x2c_a68b, 88, 0xfbef_fd87_ffcf_2fcb, 0x2a, 0x51),
    variants!(0x2c_a6e3, 88, 0x909b_a60e_dd65_c49c, 0x2a, 0x51),
    variants!(0x2c_a73b, 91, 0x3afa_1347_727b_03af, 0x2d, 0x54),
    variants!(0x2c_a796, 88, 0x2560_bc37_c1aa_c68f, 0x2a, 0x51),
    variants!(0x2c_a7ee, 88, 0xadcd_43e2_f3b3_bd69, 0x2a, 0x51),
    variants!(0x2c_a846, 91, 0x0f7f_d84b_3a08_8bfa, 0x2d, 0x54),
    variants!(0x2c_a8a1, 88, 0x9d37_1125_301b_7ab4, 0x2a, 0x51),
    variants!(0x2c_a8f9, 88, 0x74f4_fc2d_df2b_f218, 0x2a, 0x51),
    variants!(0x2c_a951, 91, 0x6571_2b87_795e_fcbc, 0x2d, 0x54),
    variants!(0x2c_a9ac, 88, 0x421f_8e0f_0059_6fe4, 0x2a, 0x51),
    variants!(0x2c_aa04, 88, 0xd770_8fd0_2a0e_6bb1, 0x2a, 0x51),
    variants!(0x2c_aa5c, 91, 0x43ae_5eda_a5e9_2737, 0x2d, 0x54),
    variants!(0x2c_aab7, 88, 0xa1d2_1e7f_117a_047e, 0x2a, 0x51),
    variants!(0x2c_ab0f, 88, 0x6f5e_c394_3576_306a, 0x2a, 0x51),
    variants!(0x2c_ab67, 91, 0x6b35_e525_d3bc_a662, 0x2d, 0x54),
    variants!(0x2c_abc2, 88, 0x4d72_5367_767a_8eef, 0x2a, 0x51),
    site(0x2c_b001, 23, 0x1114_c5f8_1197_6929, delete_corrupt).calling(&[FILE_CLOSE], &[0x2c_b00c]),
];

/// What a variant list loader asks of its screen.
struct Variants {
    entry: u32,
    screen: u32,
    engine: u32,
    edit: u8,
    playlist: u8,
}

const fn list(entry: u32, screen: u32, engine: u32, edit: u8, playlist: u8) -> Variants {
    Variants {
        entry,
        screen,
        engine,
        edit,
        playlist,
    }
}

// Screen 0Fh edits or lists for a playlist, D0h picks for play.
static VARIANTS: [Variants; 18] = [
    list(0x2c_a5d8, 0xf, 2, 1, 0),
    list(0x2c_a630, 0xd0, 2, 0, 0),
    list(0x2c_a68b, 0xf, 2, 0, 1),
    list(0x2c_a6e3, 0xf, 4, 1, 0),
    list(0x2c_a73b, 0xd0, 4, 0, 0),
    list(0x2c_a796, 0xf, 4, 0, 1),
    list(0x2c_a7ee, 0xf, 5, 1, 0),
    list(0x2c_a846, 0xd0, 5, 0, 0),
    list(0x2c_a8a1, 0xf, 5, 0, 1),
    list(0x2c_a8f9, 0xf, 7, 1, 0),
    list(0x2c_a951, 0xd0, 7, 0, 0),
    list(0x2c_a9ac, 0xf, 7, 0, 1),
    list(0x2c_aa04, 0xf, 8, 1, 0),
    list(0x2c_aa5c, 0xd0, 8, 0, 0),
    list(0x2c_aab7, 0xf, 8, 0, 1),
    list(0x2c_ab0f, 0xf, 9, 1, 0),
    list(0x2c_ab67, 0xd0, 9, 0, 0),
    list(0x2c_abc2, 0xf, 9, 0, 1),
];

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn test(cpu: &mut CpuAbi, v: u32) {
    logic_flags(cpu, v);
}

fn test8(cpu: &mut CpuAbi, v: u32) {
    logic_flags(cpu, v as u8 as i8 as u32);
}

/// `xor r,r`.
fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `cmp byte ptr [address],0`.
fn byte_set(cpu: &mut CpuAbi, mem: &Guest, address: u32) -> Result<bool, GuestFault> {
    let byte = mem.u8(address)?;
    sub_flags(cpu, byte.into(), 0, 8);
    Ok(byte != 0)
}

/// `dec`: CF is preserved.
fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    cmp(cpu, a, 1);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    a.wrapping_sub(1)
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

fn low(reg: &mut u32, byte: u8) {
    *reg = *reg & !0xff | u32::from(byte);
}

/// Shift the initial one by the controller index.
fn controller_bit(cpu: &mut CpuAbi) {
    const CF: u32 = 1;
    const PF: u32 = 1 << 2;
    const AF: u32 = 1 << 4;
    const ZF: u32 = 1 << 6;
    const SF: u32 = 1 << 7;
    const OF: u32 = 1 << 11;
    let count = cpu.ecx & 31;
    if count == 0 {
        return;
    }
    cpu.edx <<= count;
    // AF, and OF past a count of one, are undefined. CF is clear.
    let one = if count == 1 { OF } else { 0 };
    let written = CF | PF | ZF | SF | one;
    let undefined = AF | (OF & !one);
    let value = u32::from(cpu.edx >> 31 != 0) * (SF | OF)
        | u32::from((cpu.edx as u8).count_ones() % 2 == 0) * PF;
    cpu.eflags = cpu.eflags & !(written | undefined) | value & written;
    cpu.eflags_defined = (cpu.eflags_defined | written) & !undefined;
}

fn push_all(cpu: &mut CpuAbi, mem: &mut Guest, words: &[u32]) -> Result<(), GuestFault> {
    words.iter().try_for_each(|&word| push(cpu, mem, word))
}

/// `pop edi; pop ebx; ret 4`, answering the screen.
fn loaded(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `push ebx; push edi; push size; call` the allocator.
fn allocate(cpu: &mut CpuAbi, mem: &mut Guest, size: u32, resume: u32) -> Exit {
    push_all(cpu, mem, &[cpu.ebx, cpu.edi, size])?;
    mem.call(cpu, ALLOCATE, resume)
}

/// After the allocation: construct in `edi` from the parameters in `ebx`,
/// with `screen` before them. False when there was no memory.
fn construct(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    screen: Option<u32>,
    target: u32,
    resume: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    test(cpu, cpu.eax);
    cpu.ebx = mem.u32(at(cpu.esp, 0xc))?;
    if cpu.eax == 0 {
        cpu.edi = zero(cpu);
        return Ok(None);
    }
    cpu.ecx = zero(cpu);
    cpu.ecx = mem.u16(at(cpu.ebx, 2))?.into();
    cpu.edi = cpu.eax;
    push(cpu, mem, cpu.ecx)?;
    for offset in [8, 4] {
        let word = mem.u32(at(cpu.ebx, offset))?;
        push(cpu, mem, word)?;
    }
    if let Some(screen) = screen {
        push(cpu, mem, screen)?;
    }
    mem.call(cpu, target, resume).map(Some)
}

/// `mov byte ptr [edi+6Ch],1`: the screen is loaded.
fn mark_loaded(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u8(at(cpu.edi, 0x6c), 1)
}

fn load_variants(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let index = VARIANTS.partition_point(|v| v.entry <= pc) - 1;
    let v = &VARIANTS[index];
    let play = v.screen == 0xd0;
    let (built, shown) = if play {
        (v.entry + 0x2d, v.entry + 0x54)
    } else {
        (v.entry + 0x2a, v.entry + 0x51)
    };
    let allocated = v.entry + 0xc;
    if pc == v.entry {
        return allocate(cpu, mem, 0x4fe0, allocated);
    }
    if pc == shown {
        return loaded(cpu, mem);
    }
    if pc == allocated {
        if let Some(call) = construct(cpu, mem, Some(v.screen), VARIANT_SCREEN_NEW, built)? {
            return Ok(call);
        }
    } else {
        cpu.edi = cpu.eax;
    }
    mark_loaded(cpu, mem)?;
    mem.set_u32(at(cpu.edi, 0x4fd8), v.engine)?;
    mem.set_u8(at(cpu.edi, 0x4fdc), v.edit)?;
    mem.set_u8(at(cpu.edi, 0x4fdd), v.playlist)?;
    mem.call(cpu, SHOW_SCREEN, shown)
}

fn load_privileges(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2b_5406 => return allocate(cpu, mem, 0x8b8, 0x2b_5412),
        0x2b_543d => return loaded(cpu, mem),
        0x2b_5412 => {
            let call = construct(cpu, mem, None, PRIVILEGES_SCREEN_NEW, 0x2b_542e)?;
            if let Some(call) = call {
                return Ok(call);
            }
        }
        _ => cpu.edi = cpu.eax,
    }
    mark_loaded(cpu, mem)?;
    mem.call(cpu, SHOW_SCREEN, 0x2b_543d)
}

fn load_message(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2b_54b2 => return allocate(cpu, mem, 0x7ed0, 0x2b_54be),
        0x2b_54ed => return loaded(cpu, mem),
        0x2b_54be => {
            let call = construct(cpu, mem, None, MESSAGE_SCREEN_NEW, 0x2b_54da)?;
            if let Some(call) = call {
                return Ok(call);
            }
        }
        _ => cpu.edi = cpu.eax,
    }
    test(cpu, cpu.edi);
    if cpu.edi == 0 {
        return loaded(cpu, mem);
    }
    mark_loaded(cpu, mem)?;
    mem.call(cpu, SHOW_SCREEN, 0x2b_54ed)
}

/// `lea eax,[esi+offset]; lea ecx,[eax+4]; neg eax; sbb eax,eax; and eax,ecx`:
/// the base of the member at `offset`, or null.
fn list_of(cpu: &mut CpuAbi, offset: u32) {
    cpu.eax = at(cpu.esi, offset);
    cpu.ecx = at(cpu.eax, 4);
    if cpu.eax != 0 {
        cpu.eax = cpu.ecx;
    }
    logic_flags(cpu, cpu.eax);
}

/// Destroy the four items at `esi+88h`.
fn destroy_items(cpu: &mut CpuAbi, mem: &mut Guest, count: u32, resume: u32) -> Exit {
    push_all(cpu, mem, &[ARRAY_DTOR, count, 0x80])?;
    cpu.eax = at(cpu.esi, 0x88);
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, DESTROY_ARRAY, resume)
}

/// `pop esi; ret`.
fn pop_esi(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn destroy_privileges_list(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2b_53a7 => {
            mem.u32(PRIVILEGES_LIST)?;
            mem.set_u32(PRIVILEGES_LIST, 0)?;
            logic_flags(cpu, 0);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            list_of(cpu, 0x288);
            mem.set_u32(cpu.esi, PRIVILEGES_VTABLE)?;
            mem.call(cpu, DESTROY_LIST, 0x2b_53cb)
        }
        0x2b_53cb => destroy_items(cpu, mem, 4, 0x2b_53e3),
        0x2b_53e3 => mem.call(cpu, DESTROY_LIST_SCREEN, 0x2b_53e8),
        _ => pop_esi(cpu, mem),
    }
}

fn destroy_variant_list(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2c_9e69 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            list_of(cpu, 0x49ac);
            mem.call(cpu, DESTROY_LIST, 0x2c_9e80)
        }
        0x2c_9e80 => destroy_items(cpu, mem, 0xf, 0x2c_9e98),
        0x2c_9e98 => mem.call(cpu, DESTROY_LIST_SCREEN, 0x2c_9e9d),
        _ => pop_esi(cpu, mem),
    }
}

fn destroy_privileges_screen(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2b_549d => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.ecx = at(cpu.esi, 0x614);
            mem.call(cpu, DESTROY_PRIVILEGES_LIST, 0x2b_54ab)
        }
        0x2b_54ab => mem.call(cpu, DESTROY_SCREEN, 0x2b_54b0),
        _ => pop_esi(cpu, mem),
    }
}

fn destroy_variant_screen(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2c_9e9f => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = at(cpu.esi, 0x614);
            mem.call(cpu, DESTROY_VARIANT_LIST, 0x2c_9ead)
        }
        0x2c_9ead => mem.call(cpu, DESTROY_SCREEN, 0x2c_9eb2),
        _ => pop_esi(cpu, mem),
    }
}

/// `push 3; mov edx,esi; call`: find the menu's window to close it.
fn close_menu(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, 3)?;
    cpu.edx = cpu.esi;
    mem.call(cpu, WINDOW_OF, 0x2b_5db9)
}

/// `pop esi; leave; ret 8`.
fn finish_option(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// `eax = [[ebp+8]]`, the chosen player's record.
fn chosen(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(at(cpu.ebp, 8))?;
    cpu.eax = mem.u32(cpu.eax)?;
    Ok(())
}

/// The player at `[eax+4]` in `ecx`, after `action`.
fn player_action(cpu: &mut CpuAbi, mem: &mut Guest, action: u32) -> Exit {
    push(cpu, mem, action)?;
    chosen(cpu, mem)?;
    cpu.ecx = mem.u32(at(cpu.eax, 4))?;
    mem.call(cpu, PLAYER_ACTION, 0x2b_5e10)
}

/// Push the chosen player and call `target`.
fn on_player(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Exit {
    chosen(cpu, mem)?;
    let player = mem.u32(at(cpu.eax, 4))?;
    push(cpu, mem, player)?;
    mem.call(cpu, target, resume)
}

/// `lea eax,[ebp-1]; push eax`: the flag a choice clears to keep the menu.
fn push_keep_flag(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = cpu.ebp.wrapping_sub(1);
    push(cpu, mem, cpu.eax)
}

fn choose(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(at(cpu.ebp, 0xc))?;
    cpu.eax = mem.u32(cpu.eax)?;
    cmp(cpu, cpu.eax, u32::MAX);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    mem.set_u8(cpu.ebp.wrapping_sub(1), 1)?;
    if cpu.eax == u32::MAX {
        return close_menu(cpu, mem);
    }
    cpu.ecx = mem.u32(at(cpu.esi, 0x70))?;
    cpu.ecx = mem.u32(at(cpu.ecx, 0x44))?;
    cpu.eax &= 0xffff;
    logic_flags(cpu, cpu.eax);
    cpu.eax = at(cpu.ecx, cpu.eax.wrapping_mul(4));
    cpu.eax = mem.u16(at(cpu.eax, 2))? as i16 as u32;
    let case = mem.u32(at(CHOICES, cpu.eax.wrapping_mul(4)))?;
    match case {
        0x2b_5d69 => {
            let source = mem.u32(at(cpu.ebp, 8))?;
            push(cpu, mem, source)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, VIEW_MESSAGE, 0x2b_5d73)
        }
        0x2b_5d75 => on_player(cpu, mem, FRIEND_ADD, 0x2b_5d82),
        0x2b_5d84 => on_player(cpu, mem, FRIEND_REMOVE, 0x2b_5d91),
        0x2b_5d93 => player_action(cpu, mem, 4),
        0x2b_5d97 => {
            cpu.eax = mem.u32(at(cpu.ebp, 8))?;
            mem.call(cpu, JOIN_SQUAD, 0x2b_5d9f)
        }
        0x2b_5da1 => {
            push_keep_flag(cpu, mem)?;
            mem.call(cpu, TRANSFER_LEADERSHIP, 0x2b_5daa)
        }
        0x2b_5dc5 => {
            push_keep_flag(cpu, mem)?;
            cpu.eax = mem.u32(at(cpu.ebp, 8))?;
            mem.call(cpu, SEND_FEEDBACK, 0x2b_5dd1)
        }
        0x2b_5dd3 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(at(cpu.ebp, 8))?;
            mem.call(cpu, SEND_INVITE, 0x2b_5ddc)
        }
        0x2b_5ddf => on_player(cpu, mem, INVITE_ACCEPT, 0x2b_5dec),
        0x2b_5dee => player_action(cpu, mem, 1),
        0x2b_5df2 => on_player(cpu, mem, INVITE_DECLINE, 0x2b_5dff),
        0x2b_5e01 => player_action(cpu, mem, 2),
        0x2b_5e12 => {
            cpu.eax = mem.u32(at(cpu.ebp, 8))?;
            mem.call(cpu, CHANGE_PRIVILEGES, 0x2b_5e1a)
        }
        0x2b_5e1c | 0x2b_5e2a => {
            push_keep_flag(cpu, mem)?;
            let source = mem.u32(at(cpu.ebp, 8))?;
            push(cpu, mem, source)?;
            if case == 0x2b_5e1c {
                mem.call(cpu, SET_MUTE, 0x2b_5e28)
            } else {
                mem.call(cpu, UNSET_MUTE, 0x2b_5e36)
            }
        }
        0x2b_5e3b => {
            cpu.eax = mem.u32(at(cpu.ebp, 8))?;
            mem.call(cpu, BOOT_FROM_SQUAD, 0x2b_5e43)
        }
        0x2b_5e48 => {
            chosen(cpu, mem)?;
            cpu.ecx = mem.u32(at(cpu.eax, 4))?;
            mem.call(cpu, REQUEST_CANCEL, 0x2b_5e55)
        }
        0x2b_5e5a => {
            cpu.eax = mem.u32(at(cpu.ebp, 8))?;
            mem.call(cpu, BOOT_FROM_CLAN, 0x2b_5e62)
        }
        0x2b_5e67 => {
            chosen(cpu, mem)?;
            push(cpu, mem, u32::MAX)?;
            let player = mem.u32(at(cpu.eax, 4))?;
            push(cpu, mem, player)?;
            mem.call(cpu, CLAN_REMOVE, 0x2b_5e76)
        }
        // A kind past the table: retail jumps wherever the word says.
        target => Ok(TransferAbi::jump(target)),
    }
}

/// The player menu's item at `[[esp+8]]` was chosen.
fn option_selected(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2b_5d3b => choose(cpu, mem),
        // These choices may keep the menu open.
        0x2b_5daa | 0x2b_5dd1 | 0x2b_5e28 | 0x2b_5e36 => {
            if byte_set(cpu, mem, cpu.ebp.wrapping_sub(1))? {
                close_menu(cpu, mem)
            } else {
                finish_option(cpu, mem)
            }
        }
        0x2b_5ddc => {
            cpu.edi = pop(cpu, mem)?;
            close_menu(cpu, mem)
        }
        0x2b_5db9 => {
            cpu.ecx = cpu.eax;
            mem.call(cpu, WINDOW_CLOSE, 0x2b_5dc0)
        }
        0x2b_5dc0 => finish_option(cpu, mem),
        _ => close_menu(cpu, mem),
    }
}

fn view_message(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x2b_5ecb {
        return mem.ret(cpu, 4);
    }
    cpu.eax = mem.u32(at(cpu.eax, 0x10))?;
    let message = mem.u32(at(cpu.eax, 0x10e8))?;
    push(cpu, mem, message)?;
    cpu.eax = mem.u32(at(cpu.esp, 8))?;
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.ecx = mem.u32(at(cpu.eax, 4))?;
    cpu.edx = zero(cpu);
    cpu.edx = inc(cpu, cpu.edx);
    controller_bit(cpu);
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, VIEW_MESSAGE_SCREEN, 0x2b_5ee8)
}

/// `mov al,1; ret 4`.
fn confirmed(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    low(&mut cpu.eax, 1);
    mem.ret(cpu, 4)
}

fn confirm_join(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x2b_5eeb {
        return confirmed(cpu, mem);
    }
    let player = mem.u32(at(cpu.esp, 4))?;
    push(cpu, mem, player)?;
    mem.call(cpu, JOIN, 0x2b_5ef4)
}

fn confirm_boot_clan(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x2b_5f9b {
        return confirmed(cpu, mem);
    }
    push(cpu, mem, u32::MAX)?;
    let player = mem.u32(at(cpu.esp, 8))?;
    push(cpu, mem, player)?;
    mem.call(cpu, CLAN_REMOVE, 0x2b_5fa6)
}

/// Ask controller `ecx` to confirm, with `callback` on yes.
fn ask(cpu: &mut CpuAbi, mem: &mut Guest, callback: u32, message: [u32; 2], resume: u32) -> Exit {
    push(cpu, mem, 0)?;
    cpu.edx = zero(cpu);
    push(cpu, mem, 0)?;
    cpu.edx = inc(cpu, cpu.edx);
    push(cpu, mem, callback)?;
    controller_bit(cpu);
    push_all(cpu, mem, &[cpu.edx, 4, message[0], message[1]])?;
    mem.call(cpu, CONFIRM, resume)
}

/// `eax = [eax]; ecx = [eax+4]`.
fn player_of(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.ecx = mem.u32(at(cpu.eax, 4))?;
    Ok(())
}

/// Join the chosen player's squad, asking first in a campaign.
fn join_squad(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x2b_5ef9 {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = mem.u32(GAME)?;
    let mode = mem.u32(at(cpu.ecx, 8))?;
    cmp(cpu, mode, 1);
    cpu.eax = mem.u32(cpu.eax)?;
    if mode != 1 {
        let player = mem.u32(at(cpu.eax, 4))?;
        push(cpu, mem, player)?;
        return mem.call(cpu, JOIN, 0x2b_5f2d);
    }
    cpu.ecx = mem.u32(at(cpu.eax, 4))?;
    ask(cpu, mem, CONFIRM_JOIN, [9, 1], 0x2b_5f24)
}

fn boot_from_clan(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x2b_5fab {
        return mem.ret(cpu, 0);
    }
    player_of(cpu, mem)?;
    ask(cpu, mem, CONFIRM_BOOT_CLAN, [0x2f, 3], 0x2b_5fca)
}

fn boot_from_squad(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x2b_60e3 {
        return mem.ret(cpu, 0);
    }
    player_of(cpu, mem)?;
    ask(cpu, mem, CONFIRM_BOOT_SQUAD, [0x97, 3], 0x2b_6105)
}

fn send_feedback(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x2b_5f6a {
        player_of(cpu, mem)?;
        return mem.call(cpu, FEEDBACK, 0x2b_5f74);
    }
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    mem.set_u8(cpu.eax, 0)?;
    mem.ret(cpu, 4)
}

fn send_invite(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2b_5f7e => {
            cpu.eax = mem.u32(cpu.edi)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(at(cpu.eax, 4))?;
            mem.call(cpu, CAN_INVITE, 0x2b_5f89)
        }
        0x2b_5f89 => {
            test8(cpu, cpu.eax);
            cpu.esi = pop(cpu, mem)?;
            if cpu.eax as u8 == 0 {
                return mem.ret(cpu, 0);
            }
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = mem.u32(at(cpu.eax, 4))?;
            push(cpu, mem, 3)?;
            mem.call(cpu, PLAYER_ACTION, 0x2b_5f9a)
        }
        _ => mem.ret(cpu, 0),
    }
}

/// Release the player menu's light and sound, and resume the main menu's.
fn destroy_player_menu(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2b_6301 => {
            push_all(cpu, mem, &[cpu.ebx, cpu.esi])?;
            cpu.esi = cpu.ecx;
            cpu.ebx = at(cpu.esi, 0x9bc);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.ebx)?;
            cmp(cpu, cpu.edi, u32::MAX);
            mem.set_u32(cpu.esi, PLAYER_MENU_VTABLE)?;
            if cpu.edi != u32::MAX {
                return mem.call(cpu, LIGHT_RELEASE, 0x2b_631e);
            }
            release_sound(cpu, mem)
        }
        0x2b_631e => {
            forget_handle(cpu, mem)?;
            release_sound(cpu, mem)
        }
        0x2b_6333 => {
            forget_handle(cpu, mem)?;
            ask_main_menu(cpu, mem)
        }
        0x2b_6340 => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                push(cpu, mem, 1)?;
                return mem.call(cpu, MENU_RESUME, 0x2b_634b);
            }
            destroy_players(cpu, mem)
        }
        0x2b_634b => destroy_players(cpu, mem),
        0x2b_6356 => mem.call(cpu, DESTROY_SCREEN, 0x2b_635b),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// `or dword ptr [ebx],-1`.
fn forget_handle(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.u32(cpu.ebx)?;
    mem.set_u32(cpu.ebx, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    Ok(())
}

fn release_sound(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebx = at(cpu.esi, 0x9c0);
    cpu.edi = mem.u32(cpu.ebx)?;
    cmp(cpu, cpu.edi, u32::MAX);
    if cpu.edi != u32::MAX {
        return mem.call(cpu, SOUND_RELEASE, 0x2b_6333);
    }
    ask_main_menu(cpu, mem)
}

fn ask_main_menu(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, 4)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = cpu.ecx;
    mem.call(cpu, IN_MAIN_MENU, 0x2b_6340)
}

fn destroy_players(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = at(cpu.esi, 0x614);
    mem.call(cpu, PLAYER_LIST_DESTROY, 0x2b_6356)
}

/// The five entries at `2B7152h..2B7195h` and four at `2B71F0h..2B7223h`
/// open the same screen with the kind of list in `esi`.
fn with_kind(cpu: &mut CpuAbi, mem: &mut Guest, kind: u32, target: u32, resume: u32) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    push(cpu, mem, cpu.esi)?;
    match kind {
        0 => cpu.esi = zero(cpu),
        1 => {
            cpu.esi = zero(cpu);
            cpu.esi = inc(cpu, cpu.esi);
        }
        _ => {
            push(cpu, mem, kind)?;
            cpu.esi = pop(cpu, mem)?;
        }
    }
    mem.call(cpu, target, resume)
}

/// `pop esi; ret 4`.
fn opened(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn options_for_friend(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let (kind, resume) = match pc {
        0x2b_7152 => (0, 0x2b_715e),
        0x2b_7162 => (1, 0x2b_716f),
        0x2b_7173 => (2, 0x2b_7180),
        0x2b_7184 => (3, 0x2b_7191),
        0x2b_7195 => (4, 0x2b_71a2),
        _ => return opened(cpu, mem),
    };
    with_kind(cpu, mem, kind, OPEN_PLAYER_OPTIONS, resume)
}

fn message_or_player(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    let (kind, resume) = match pc {
        0x2b_71f0 => (1, 0x2b_71fd),
        0x2b_7201 => (2, 0x2b_720e),
        0x2b_7212 => (3, 0x2b_721f),
        0x2b_7223 => (4, 0x2b_7230),
        _ => return opened(cpu, mem),
    };
    with_kind(cpu, mem, kind, DISPLAY_OR_SELECT, resume)
}

/// The loader of the screen the player menu at `ecx` opens.
fn load_function(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.ecx = mem.u32(at(cpu.ecx, 0x10e8))?;
    cpu.ecx = dec(cpu, cpu.ecx);
    cpu.eax = 0x2b_7152;
    for loader in [0x2b_71f0, 0x2b_7201, 0x2b_7212] {
        if cpu.ecx == 0 {
            cpu.eax = loader;
            return mem.ret(cpu, 0);
        }
        cpu.ecx = dec(cpu, cpu.ecx);
    }
    if cpu.ecx == 0 {
        cpu.eax = 0x2b_7223;
    }
    mem.ret(cpu, 0)
}

/// Copy the list's engine and purpose into the variant screen.
fn pre_initialize(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(at(cpu.ecx, 0x4fd8))?;
    mem.set_u32(at(cpu.ecx, 0x4fb0), cpu.eax)?;
    for (from, to) in [(0x4fdc, 0x4fbc), (0x4fdd, 0x4fbd)] {
        let byte = mem.u8(at(cpu.ecx, from))?;
        low(&mut cpu.eax, byte);
        mem.set_u8(at(cpu.ecx, to), byte)?;
    }
    mem.ret(cpu, 0)
}

fn initialize_variants(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2c_9f73 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.ecx;
            cpu.eax = cpu.ebx;
            mem.call(cpu, PROFILES_FILL, 0x2c_9f7d)
        }
        0x2c_9f7d => mem.call(cpu, INPUT_RESET, 0x2c_9f82),
        0x2c_9f82 => {
            cpu.ecx = cpu.ebx;
            mem.call(cpu, LIST_SCREEN_SHOWN, 0x2c_9f89)
        }
        0x2c_9f89 => {
            let chosen = byte_set(cpu, mem, at(cpu.ebx, 0x49a8))?
                || byte_set(cpu, mem, at(cpu.ebx, 0x49a9))?;
            if !chosen {
                return mem.call(cpu, SELECT_LAST_VARIANT, 0x2c_9fa0);
            }
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// Refill the profile list after a change, then update the list screen.
fn update_profiles(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x2c_a091 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        let shown = mem.u32(at(cpu.esi, 0x49a4))?;
        cmp(cpu, shown, u32::MAX);
        let mut reset = false;
        if shown != u32::MAX {
            let edited = mem.u32(EDITED_PROFILE)?;
            cmp(cpu, edited, u32::MAX);
            reset = edited == u32::MAX;
        }
        if !reset && byte_set(cpu, mem, at(cpu.esi, 0x49aa))? {
            let deleting = mem.u32(DELETING_PROFILE)?;
            cmp(cpu, deleting, u32::MAX);
            reset = deleting == u32::MAX;
        }
        if reset {
            cpu.eax = cpu.esi;
            return mem.call(cpu, PROFILES_RESET, 0x2c_a0bf);
        }
    } else {
        mem.set_u8(at(cpu.esi, 0x49aa), 0)?;
    }
    cpu.eax = mem.u32(EDITED_PROFILE)?;
    mem.set_u32(at(cpu.esi, 0x49a4), cpu.eax)?;
    cpu.ecx = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(LIST_UPDATE))
}

/// `pop edi; pop esi; ret`.
fn pop_edi_esi(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Refill the list and select its first entry.
fn fill_profiles(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2c_a225 => {
            push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
            cpu.edi = cpu.eax;
            cpu.ecx = cpu.edi;
            mem.call(cpu, GAME_LIST_RESET, 0x2c_a230)
        }
        0x2c_a230 => {
            cpu.esi = mem.u32(at(cpu.edi, 0x70))?;
            cpu.eax = u32::MAX;
            logic_flags(cpu, cpu.eax);
            mem.call(cpu, DATUM_FIRST, 0x2c_a23b)
        }
        0x2c_a23b => {
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, LIST_SELECT, 0x2c_a241)
        }
        _ => pop_edi_esi(cpu, mem),
    }
}

/// Refill the list and keep the selection's position.
fn reset_profiles(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2c_a244 => {
            push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
            cpu.edi = cpu.eax;
            mem.call(cpu, LIST_SELECTED, 0x2c_a24d)
        }
        0x2c_a24d => {
            cpu.esi = cpu.eax;
            cpu.ecx = cpu.edi;
            cpu.esi &= 0xffff;
            logic_flags(cpu, cpu.esi);
            mem.call(cpu, GAME_LIST_RESET, 0x2c_a25c)
        }
        0x2c_a25c => {
            // Never negative: retail's zero branch is dead.
            test(cpu, cpu.esi);
            cpu.eax = mem.u32(at(cpu.edi, 0x70))?;
            cpu.eax = mem.u32(at(cpu.eax, 0x3c))?;
            cpu.eax = dec(cpu, cpu.eax);
            cmp(cpu, cpu.esi, cpu.eax);
            if cpu.esi as i32 > cpu.eax as i32 {
                cpu.esi = cpu.eax;
            }
            cpu.edx = mem.u32(at(cpu.edi, 0x70))?;
            cpu.ecx = cpu.esi;
            mem.call(cpu, DATUM_AT, 0x2c_a27b)
        }
        0x2c_a27b => {
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, LIST_SELECT, 0x2c_a281)
        }
        _ => pop_edi_esi(cpu, mem),
    }
}

fn delete_corrupt(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x2c_b001 {
        let profile = mem.u32(DELETING_PROFILE)?;
        push(cpu, mem, profile)?;
        return mem.call(cpu, FILE_CLOSE, 0x2c_b00c);
    }
    mem.u32(DELETING_PROFILE)?;
    mem.set_u32(DELETING_PROFILE, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    confirmed(cpu, mem)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // These callbacks escape as arguments. The other dialog and load
    // callbacks are entries of this family.
    SITES
        .iter()
        .flat_map(|s| s.targets.iter().copied())
        .chain([ARRAY_DTOR, CONFIRM_BOOT_SQUAD])
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown menu selection method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate menu selection method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected menu selection method at {entry:#x}"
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
