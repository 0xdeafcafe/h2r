//! The widgets of the matchmaking progress, network squad browser, squad
//! join, delegate leader and level select screens. Calls stay guest
//! calls; matchmaking and the network are only reached through them.
//!
//! Each body is its retail basic blocks, labelled by address. EIP is set to
//! the retail instruction before each access, so a fault reports it; a run
//! of pushes reports its first.

mod browser;
mod levels;
mod loaders;
mod matchmaking;
mod roster;
mod rows;
mod squad;

use rows::set_al_of;

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, add_flags, byte, call, dec, inc_flags, leave, logic_flags, pop_at, push_at, read, ret,
    set_al, set_byte, set_word, site, stack, sub_flags, test, word, write, zero,
};

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const SCREEN_CTOR: u32 = 0x22_f5ca;
const LIST_CTOR: u32 = 0x24_bb00;
const BUILD_ITEMS: u32 = 0x2_0670;
const NEW_DATUMS: u32 = 0x1a_480d;
const DATUMS_VALID: u32 = 0x16_b790;
const DATUMS_EMPTY: u32 = 0x16_b7a0;
const ADD_DATUM: u32 = 0x16_b840;
const DATUM_AT: u32 = 0x16_bae0;
const ADD_AT: u32 = 0x16_bbc0;
const ADD_HANDLER: u32 = 0x22_f4cd;
const FIND_CHILD: u32 = 0x22_edb8;
const SET_STRING: u32 = 0x25_3b1a;
const SET_FRAME: u32 = 0x2b_0a14;
const SET_PICTURE: u32 = 0x2b_0a7b;
const MAP_PICTURE: u32 = 0x13_7550;
const FOCUSED: u32 = 0x24_c447;
const SELECT: u32 = 0x24_c515;
const UPDATE_WIDGET: u32 = 0x22_e391;
const LIST_UPDATE: u32 = 0x24_bd61;
const INITIALIZE: u32 = 0x22_e315;

/// Every fixed callee and the bytes of arguments it pops.
#[rustfmt::skip]
pub(crate) const CALLEES: &[(u32, u32)] = &[
    (BUILD_ITEMS, 16), (0x5_9260, 0), (0x5_9280, 0),
    (0x5_9330, 0), (0x5_9590, 0), (0x6_49c0, 0), (0x6_b380, 0), (0x6_c7e0, 0),
    (0x7_5870, 0), (0x7_5890, 4), (0x7_aaa0, 0), (0x8_ca70, 8), (0x8_cc20, 0),
    (0xb_35e0, 0), (MAP_PICTURE, 0), (0x13_fa70, 0), (SHOW_SCREEN, 0),
    (0x14_80ff, 0), (0x14_8523, 0), (0x14_8b27, 4), (0x14_9ead, 0),
    (0x16_30e0, 0), (DATUMS_VALID, 0),
    (DATUMS_EMPTY, 0), (ADD_DATUM, 0), (DATUM_AT, 0), (ADD_AT, 0), (0x18_f911, 0),
    (0x19_01fc, 0), (0x19_10d9, 0), (0x19_9b5b, 0), (0x19_9b6a, 0),
    (0x19_9ba5, 0), (0x19_9bbf, 0), (0x19_9cfc, 0), (0x19_9d7c, 0), (0x19_9dc9, 12),
    (0x19_9ebc, 0), (0x19_9ef8, 0), (0x19_a0c5, 0), (0x19_a107, 0), (0x19_a127, 0),
    (0x19_a951, 0), (0x19_a9b4, 0), (0x19_aaa5, 0), (0x19_ab0e, 0), (0x19_ab77, 0),
    (0x19_b527, 24), (0x19_c1f0, 4), (0x19_c5f0, 4), (0x1a_0180, 4),
    (ALLOCATE, 4), (NEW_DATUMS, 8), (0x21_7b70, 0), (INITIALIZE, 0),
    (UPDATE_WIDGET, 0), (0x22_e957, 4), (0x22_ecb4, 4), (FIND_CHILD, 12),
    (0x22_f042, 8), (0x22_f0ff, 0), (ADD_HANDLER, 0), (SCREEN_CTOR, 16), (0x22_f871, 0),
    (0x22_f8df, 0), (0x23_0134, 0), (0x23_0195, 0), (0x23_0427, 4),
    (0x23_6299, 0), (LIST_CTOR, 4), (0x24_bb9c, 0), (LIST_UPDATE, 0),
    (0x24_c0c4, 0), (FOCUSED, 0), (SELECT, 4), (0x24_f8c6, 4), (0x24_f902, 12),
    (0x25_092c, 12), (0x25_0a43, 0), (0x25_142f, 0), (0x25_1778, 4), (0x25_1977, 0),
    (0x25_1bff, 0), (0x25_1c68, 4), (0x25_1c91, 4), (0x25_1d84, 0), (0x25_1f8d, 0),
    (0x25_20ff, 4), (0x25_217b, 4), (0x25_2b5e, 0), (0x25_30a4, 0), (SET_STRING, 4),
    (0x2a_fd10, 4), (0x2a_fd40, 4), (0x2a_fd70, 4), (0x2b_01a2, 4), (0x2b_01b5, 0),
    (SET_FRAME, 0), (SET_PICTURE, 4), (0x2b_8323, 4), (0x2b_8446, 0), (0x2b_8572, 12),
    (0x32_1460, 0),
];

/// Code the bodies hand on as callbacks and do not own.
pub(crate) const REFERENCES: [u32; 6] = [
    0x24_abae, 0x25_1384, 0x25_13c9, 0x25_13fc, 0x2b_0149, 0x2b_8497,
];

/// In address order.
#[rustfmt::skip]
pub(crate) const SITES: [Site; 25] = [
    site(0x24_f8c6, 60, 0x97ce_8399_d132_1556, loaders::load_join_progress, &[0x24_f8d2, 0x24_f8ec, 0x24_f8fb]),
    site(0x24_f902, 37, 0x6d1e_a768_8f71_4a27, loaders::join_progress_screen, &[0x24_f91b]),
    site(0x24_f927, 129, 0x5fef_d0b6_a019_2d31, squad::update_join_progress, &[
        0x24_f931, 0x24_f93e, 0x24_f978, 0x24_f983, 0x24_f98c, 0x24_f991, 0x24_f9a0]),
    site(0x24_f9d4, 62, 0x5212_dfe1_9a78_67b0, squad::show_join_progress, &[0x24_fa0f]),
    site(0x25_14fd, 438, 0x6693_180e_864b_01c0, roster::update_roster, &[
        0x25_1518, 0x25_151f, 0x25_1527, 0x25_153f, 0x25_1554, 0x25_156e, 0x25_15a1,
        0x25_15ab, 0x25_15e8, 0x25_163f, 0x25_164d, 0x25_1664, 0x25_16a6, 0x25_16ae]),
    site(0x25_17e2, 385, 0xc289_5874_2d59_4189, roster::format_player, &[
        0x25_17f9, 0x25_1807, 0x25_1815, 0x25_1824, 0x25_1833, 0x25_183a, 0x25_185c,
        0x25_1868, 0x25_1878, 0x25_1887, 0x25_1897, 0x25_18ac, 0x25_18bd, 0x25_18c7,
        0x25_18d1, 0x25_18fc, 0x25_1906, 0x25_1944, 0x25_194f, 0x25_195c]),
    site(0x25_1b39, 198, 0x0fa2_6e65_1d21_243d, matchmaking::update_matchmaking, &[
        0x25_1b55, 0x25_1b6d, 0x25_1b72, 0x25_1b83, 0x25_1b97, 0x25_1ba4, 0x25_1bad,
        0x25_1bc0, 0x25_1bc7, 0x25_1bcf, 0x25_1bd4, 0x25_1bdd, 0x25_1bf4, 0x25_1bfc]),
    site(0x25_1c91, 243, 0xa241_550d_c332_4f6d, matchmaking::clan_matchup, &[
        0x25_1cc6, 0x25_1cd3, 0x25_1ce4, 0x25_1cf4, 0x25_1d13, 0x25_1d23, 0x25_1d3a,
        0x25_1d4e, 0x25_1d60]),
    site(0x25_1d84, 521, 0x1b1f_a5ab_60a3_7e9e, matchmaking::update_countdown, &[
        0x25_1d96, 0x25_1da9, 0x25_1db7, 0x25_1dc4, 0x25_1dd2, 0x25_1de0, 0x25_1dee,
        0x25_1dfc, 0x25_1e0a, 0x25_1e18, 0x25_1e26, 0x25_1e37, 0x25_1e3c, 0x25_1e53,
        0x25_1e5b, 0x25_1e69, 0x25_1e84, 0x25_1e91, 0x25_1ebd, 0x25_1ec7, 0x25_1ee4,
        0x25_1eff, 0x25_1f1a, 0x25_1f35, 0x25_1f50, 0x25_1f6b, 0x25_1f77, 0x25_1f86]),
    site(0x25_1f8d, 370, 0x7715_cc3d_a606_0faf, matchmaking::update_gathering, &[
        0x25_1fb1, 0x25_1fc0, 0x25_1fce, 0x25_1fdd, 0x25_1feb, 0x25_1ff1, 0x25_1ffe,
        0x25_2011, 0x25_2031, 0x25_2046, 0x25_2061, 0x25_206c, 0x25_207a, 0x25_209b,
        0x25_20c1, 0x25_20d7, 0x25_20e3, 0x25_20f1]),
    site(0x25_2c6a, 526, 0xa0b4_10b8_e577_84c0, rows::format_squad, &[
        0x25_2c82, 0x25_2c90, 0x25_2cc7, 0x25_2ce0, 0x25_2ceb, 0x25_2cfd, 0x25_2d08,
        0x25_2d17, 0x25_2d23, 0x25_2d40, 0x25_2d4f, 0x25_2e70]),
    site(0x25_2ed8, 460, 0x2471_2358_23ca_1000, rows::update_squads, &[
        0x25_2efa, 0x25_2f0e, 0x25_2f18, 0x25_2f2a, 0x25_2f3b, 0x25_2f43, 0x25_2f6f,
        0x25_2f7b, 0x25_2f85, 0x25_2fc1, 0x25_2fe6, 0x25_3034, 0x25_306a, 0x25_3089,
        0x25_309d]),
    site(0x25_30a4, 72, 0x0ec7_5541_1655_935d, rows::target_squad, &[0x25_30af, 0x25_30da, 0x25_30e5]),
    site(0x25_3339, 877, 0x0a7d_a7c7_ba75_2c3e, browser::update_browser, &[
        0x25_3354, 0x25_3389, 0x25_3416, 0x25_3423, 0x25_3432, 0x25_34ae, 0x25_34c2,
        0x25_352c, 0x25_3539, 0x25_3548, 0x25_3564, 0x25_356e, 0x25_3577, 0x25_357f,
        0x25_3586, 0x25_3590, 0x25_359c, 0x25_35aa, 0x25_35c2, 0x25_35d0, 0x25_35df,
        0x25_35e8, 0x25_3603, 0x25_3615, 0x25_3636, 0x25_3640, 0x25_3685, 0x25_368e,
        0x25_36a2]),
    site(0x2b_186e, 73, 0xe286_6fa3_15fb_421b, squad::save_dialog_update, &[]),
    site(0x2b_2310, 23, 0x2589_e353_7bc3_6bd1, squad::delete_corrupt_playlist, &[0x2b_231b]),
    site(0x2b_8323, 130, 0xb76c_3443_adc7_54d3, squad::player_list, &[
        0x2b_8330, 0x2b_834e, 0x2b_8384, 0x2b_838c, 0x2b_8399, 0x2b_839e]),
    site(0x2b_83db, 107, 0xd7e1_6635_4458_c5d9, squad::format_member, &[
        0x2b_83f1, 0x2b_8415, 0x2b_8421, 0x2b_842a, 0x2b_8434, 0x2b_8440]),
    site(0x2b_8446, 81, 0x17d8_ab5e_e4a7_fcb3, squad::list_members, &[0x2b_8459, 0x2b_8464, 0x2b_847d]),
    site(0x2b_8536, 60, 0xb562_2005_8d73_87c1, loaders::load_delegate, &[0x2b_8542, 0x2b_855c, 0x2b_856b]),
    site(0x2b_8572, 52, 0x6b40_bfd7_e3a2_f6d3, loaders::delegate_screen, &[0x2b_858b, 0x2b_85a0]),
    site(0x2b_85d9, 84, 0x9a4e_ce2d_0cf9_c988, loaders::initialize_delegate, &[0x2b_85ec, 0x2b_861f, 0x2b_8626]),
    site(0x2c_4ff5, 84, 0x2667_3383_8206_ae11, levels::initialize_levels, &[0x2c_5004, 0x2c_500d, 0x2c_5036, 0x2c_5044]),
    site(0x2c_5049, 83, 0xd114_c368_ce6c_b8d9, levels::format_level, &[0x2c_506b, 0x2c_507e, 0x2c_5086, 0x2c_508f, 0x2c_5097]),
    site(0x2c_51a2, 130, 0x235e_a8ca_0d77_090c, levels::update_levels, &[
        0x2c_51b2, 0x2c_51bd, 0x2c_51cc, 0x2c_51dd, 0x2c_51eb, 0x2c_51fc, 0x2c_5202,
        0x2c_5208, 0x2c_5211, 0x2c_5219]),
];

// ---- shared instruction shapes ----

/// Pushes the values in order.
fn pushes(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, values: &[u32]) -> Done {
    for &value in values {
        push_at(cpu, mem, pc, value)?;
    }
    Ok(())
}

/// A near call: EIP is the five-byte instruction before `resume`.
fn go(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Step {
    call(cpu, mem, resume - 5, target, resume)
}

/// `call [table + slot]`, three bytes long.
fn virtual_call(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Step {
    let target = read(cpu, mem, resume - 3, table.wrapping_add(slot))?;
    call(cpu, mem, resume - 3, target, resume)
}

/// `mov eax, [w]; mov ecx, w; call [eax+3Ch]`: a widget's text buffer.
fn text_of(cpu: &mut CpuAbi, mem: &mut Guest, widget: u32, resume: u32) -> Step {
    cpu.eax = read(cpu, mem, resume - 7, widget)?;
    cpu.ecx = widget;
    virtual_call(cpu, mem, cpu.eax, 0x3c, resume)
}

/// `mov edx, [eax]; push text; mov ecx, eax; call [edx+4]`.
fn set_text(cpu: &mut CpuAbi, mem: &mut Guest, text: u32, resume: u32) -> Step {
    cpu.edx = read(cpu, mem, resume - 8, cpu.eax)?;
    push_at(cpu, mem, resume - 6, text)?;
    cpu.ecx = cpu.eax;
    virtual_call(cpu, mem, cpu.edx, 4, resume)
}

/// The child `(kind, index)` of `parent`.
fn child(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    parent: u32,
    kind: u32,
    index: u32,
    resume: u32,
) -> Step {
    pushes(cpu, mem, resume - 9, &[0, index, kind])?;
    cpu.ecx = parent;
    go(cpu, mem, FIND_CHILD, resume)
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

fn test8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value as u8 as i8 as u32);
    value as u8 != 0
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

/// `or reg, -1`.
fn ones(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, u32::MAX);
    u32::MAX
}

fn equal(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

fn equal8(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 8);
    a as u8 == b as u8
}

/// `cmp a, b` then `jl`.
fn less(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) < (b as i32)
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

/// `neg al; sbb eax, eax`: all ones when AL was set.
fn spread_al(cpu: &mut CpuAbi) {
    let on = u32::from(cpu.eax as u8 != 0);
    sub_flags(cpu, 0, on, 32);
    cpu.eax = 0u32.wrapping_sub(on);
}

fn string_step(cpu: &CpuAbi, bytes: u32) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        bytes.wrapping_neg()
    } else {
        bytes
    }
}

/// `rep stosd`.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Done {
    let step = string_step(cpu, 4);
    while cpu.ecx != 0 {
        write(cpu, mem, pc, cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `movsd`, four times: one 16-byte block.
fn copy16(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Done {
    let step = string_step(cpu, 4);
    for at in 0..4 {
        let value = read(cpu, mem, pc + at, cpu.esi)?;
        write(cpu, mem, pc + at, cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
    }
    Ok(())
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, size: u32) -> Done {
    push_at(cpu, mem, pc, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = sub(cpu, cpu.esp, size);
    Ok(())
}

/// `leave; ret pops`.
fn leave_ret(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Step {
    cpu.eip = pc;
    leave(cpu, mem)?;
    ret(cpu, mem, pc + 1, pops)
}

fn frame(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add(offset as u32)
}

#[cfg(test)]
mod tests;
