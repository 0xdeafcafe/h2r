//! `user_interface_controller`'s lifecycle, profile, input and disconnect
//! methods over the four controller records at `0x54e8e0`, `0xc70` apart,
//! and `user_interface_dialog_callbacks`' live sign-out and failure answers.
//! Retained calls stay guest calls, so every callee runs as the lift left it.
//! See docs/recompiler/emit/lift-pruning.md.
//!
//! A body runs from its entry (step 0) or from the continuation after one of
//! its calls, numbered in address order. Retail addresses name the labels.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, imul, leave, pop, push};

pub(crate) const FEATURE: &str = "host:controller_dialog_methods";
pub(crate) const NAME: &str = "UI controller method";

type Outcome = Result<TransferAbi, GuestFault>;
type Run = fn(At, &mut CpuAbi, &mut Guest) -> Outcome;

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

/// Where a body runs from.
#[derive(Clone, Copy)]
struct At {
    site: &'static Site,
    step: usize,
}

impl At {
    /// Calls `target`, continuing at `step`.
    fn call(self, cpu: &mut CpuAbi, mem: &mut Guest, target: u32, step: usize) -> Outcome {
        mem.call(cpu, target, self.site.resumes[step - 1])
    }
}

// In address order.
static SITES: [Site; 42] = [
    site(0x18_f35e, 20, 0xf6d8_5187_7966_95da, clear_entry, &[]),
    site(
        0x18_f372,
        72,
        0xe7f9_72e0_bb8e_b983,
        construct_player,
        &[0x18_f37e, 0x18_f39c, 0x18_f3b4],
    ),
    site(
        0x18_f3f0,
        30,
        0xc6cc_dae7_17c5_5c37,
        destroy_player,
        &[0x18_f407, 0x18_f40c],
    ),
    site(
        0x18_f40e,
        31,
        0xa685_c921_4034_a9f7,
        destroy_entries,
        &[0x18_f426],
    ),
    site(
        0x18_f4bb,
        59,
        0xb73f_4600_4586_5087,
        construct_screen,
        &[0x18_f4d8, 0x18_f4e9],
    ),
    site(
        0x18_f533,
        21,
        0x4ab9_0a30_785b_aa19,
        destroy_screen,
        &[0x18_f53f, 0x18_f546],
    ),
    site(
        0x18_f548,
        28,
        0xeb49_9be3_f03d_f142,
        construct_array,
        &[0x18_f55d],
    ),
    site(
        0x18_f564,
        18,
        0xe499_05ec_d605_651a,
        construct_item,
        &[0x18_f572],
    ),
    site(
        0x18_f58c,
        87,
        0xef8a_eb18_cee7_5f83,
        initialize,
        &[0x18_f5c4, 0x18_f5cb, 0x18_f5d2],
    ),
    site(
        0x18_f5e3,
        72,
        0x146c_abb3_7307_166d,
        synchronize_profiles,
        &[0x18_f5ea, 0x18_f611, 0x18_f61a],
    ),
    site(
        0x18_f62b,
        653,
        0xd62c_9842_b203_870a,
        update,
        &[
            0x18_f686, 0x18_f6b1, 0x18_f6ea, 0x18_f6ff, 0x18_f723, 0x18_f736, 0x18_f756, 0x18_f768,
            0x18_f78a, 0x18_f7a9, 0x18_f7b8, 0x18_f7d2, 0x18_f7ef, 0x18_f827, 0x18_f83f, 0x18_f864,
            0x18_f878, 0x18_f88d, 0x18_f8b0,
        ],
    ),
    site(
        0x18_f973,
        75,
        0x7bd5_9d08_79b1_41f1,
        dialog_present,
        &[0x18_f981, 0x18_f992, 0x18_f9a3, 0x18_f9b4],
    ),
    site(
        0x18_f9be,
        143,
        0xc1e5_b1ea_3412_677a,
        disconnected_update,
        &[0x18_f9d7, 0x18_f9e0, 0x18_fa1c, 0x18_fa38],
    ),
    site(
        0x18_fcc4,
        92,
        0x8a9e_5bcd_dbf0_cb4c,
        update_profile,
        &[0x18_fccd, 0x18_fd11],
    ),
    site(
        0x18_fd20,
        92,
        0xffdd_ef83_c4d7_e953,
        flush_profile,
        &[0x18_fd5e, 0x18_fd74],
    ),
    site(
        0x18_fd94,
        266,
        0x7f8a_7c98_2f68_eb72,
        configuration,
        &[0x18_fde0, 0x18_fdf8, 0x18_fe06, 0x18_fe14],
    ),
    site(
        0x18_fe9e,
        75,
        0x17ee_8707_4a7d_b69e,
        network_properties,
        &[0x18_fecd, 0x18_fed3, 0x18_fee6],
    ),
    site(
        0x19_0001,
        115,
        0xb0e4_b11c_cd5f_e386,
        set_name,
        &[0x19_003c, 0x19_0054, 0x19_0070],
    ),
    site(
        0x19_00be,
        65,
        0x03b2_e8a3_36fc_90a5,
        count_live_members,
        &[0x19_00df],
    ),
    site(
        0x19_01fc,
        51,
        0x1ee1_fcf8_e61d_e928,
        signed_in_mask,
        &[0x19_0225],
    ),
    site(
        0x19_034d,
        117,
        0x4a58_b022_e5e9_0645,
        set_scores,
        &[0x19_03a1],
    ),
    site(
        0x19_03c2,
        75,
        0x1615_f37a_aa46_beeb,
        set_level,
        &[0x19_03e2, 0x19_0409],
    ),
    site(
        0x19_04cb,
        52,
        0x11fb_4704_2c12_c64c,
        profile_flag,
        &[0x19_04e7],
    ),
    site(
        0x19_052c,
        57,
        0xb718_1a17_11b9_4394,
        profile_colors,
        &[0x19_0544, 0x19_0558],
    ),
    site(
        0x19_0728,
        151,
        0xc3e6_e233_edd2_b451,
        reset_live,
        &[0x19_074b, 0x19_0764, 0x19_0799, 0x19_07b3],
    ),
    site(0x19_07bf, 23, 0x175e_cbf2_0c23_5191, stick_held, &[]),
    site(
        0x19_07d6,
        615,
        0xb4f4_6f66_5056_b642,
        read_input,
        &[
            0x19_07f9, 0x19_08fe, 0x19_0927, 0x19_094f, 0x19_0974, 0x19_09c8, 0x19_09de, 0x19_0a36,
        ],
    ),
    site(
        0x19_0a3d,
        296,
        0xa9e9_66c9_0731_1717,
        stick_event,
        &[0x19_0b4a],
    ),
    site(
        0x19_0b65,
        143,
        0x1bbd_27f7_ee31_c2a6,
        button_event,
        &[0x19_0bf0],
    ),
    site(
        0x19_0d0a,
        65,
        0xc75b_c3f1_553f_cdf9,
        release_tasks,
        &[0x19_0d2f, 0x19_0d44],
    ),
    site(
        0x19_0e37,
        58,
        0x9891_306a_80e0_1b66,
        save_dirty,
        &[0x19_0e61, 0x19_0e68],
    ),
    site(
        0x19_0e71,
        66,
        0xf816_fdb7_baab_0c14,
        write_dirty,
        &[0x19_0ea1, 0x19_0ea8],
    ),
    site(
        0x19_0eb3,
        232,
        0x2b8a_9557_9b4b_9bc9,
        display_name,
        &[0x19_0f1a, 0x19_0f41, 0x19_0f66, 0x19_0f82, 0x19_0f94],
    ),
    site(
        0x19_0f9b,
        285,
        0x2412_c738_ecd7_0177,
        voice_state,
        &[
            0x19_0faa, 0x19_0fb7, 0x19_0fd2, 0x19_104f, 0x19_105f, 0x19_10aa,
        ],
    ),
    site(
        0x19_1135,
        103,
        0x04f9_2953_4ce3_9cf0,
        controllers_returned,
        &[0x19_1157],
    ),
    site(
        0x19_119c,
        152,
        0x8c1e_835d_5ad0_41ce,
        controllers_missing,
        &[0x19_11c0, 0x19_11f4, 0x19_1203],
    ),
    site(
        0x19_1234,
        47,
        0x09ab_88b0_db26_1023,
        mark_removed,
        &[0x19_124f],
    ),
    site(
        0x23_6877,
        74,
        0xcd50_0b25_e913_5306,
        split_screen_from_menu,
        &[
            0x23_6882, 0x23_6887, 0x23_689e, 0x23_68ac, 0x23_68b2, 0x23_68bb,
        ],
    ),
    site(
        0x23_68c1,
        74,
        0xfce0_b66c_56ee_3528,
        system_link_from_menu,
        &[
            0x23_68cc, 0x23_68d1, 0x23_68e8, 0x23_68f6, 0x23_68fc, 0x23_6905,
        ],
    ),
    site(
        0x23_690b,
        12,
        0x2cc6_c31f_6186_e4fe,
        return_to_menu,
        &[0x23_6912],
    ),
    site(
        0x23_6946,
        13,
        0x94b0_9ca6_baff_e21c,
        launch_returned,
        &[0x23_694b, 0x23_6952],
    ),
    site(
        0x23_6953,
        17,
        0xb41b_647c_ce38_a55e,
        logon_failed,
        &[0x23_6958, 0x23_695f],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees, tail targets and passed function pointers the lift must keep.
/// Calls to another of these bodies reach its replacement.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // The array constructor and destructor and the two screen loaders.
    CALLEES
        .into_iter()
        .map(|(target, _)| target)
        .chain([0x14_750b, 0x24_abae, 0x25_240c, 0x25_2433])
        .filter(|&target| entries().all(|entry| entry != target))
}

/// Every direct callee and tail target, and the bytes of arguments it pops.
const CALLEES: [(u32, u32); 77] = [
    (0x2_0670, 0x10),
    (0x3_18d0, 0x10),
    (0x5_36b0, 0),
    (0x5_4f40, 4),
    (0x5_8a50, 0),
    (0x6_3d00, 4),
    (0x6_47d0, 4),
    (0x6_4840, 4),
    (0x6_4cf0, 0),
    (0x6_b5d0, 0),
    (0x6_b640, 0),
    (0x6_c7e0, 0),
    (0x6_cb60, 0),
    (0x6_cf00, 0),
    (0x6_d040, 0xc),
    (0xa_bc70, 4),
    (0xa_bd00, 4),
    (0xa_bdb0, 8),
    (0xa_c110, 4),
    (0xa_c1b0, 4),
    (0xa_c250, 8),
    (0x12_49a0, 0),
    (0x12_49f0, 0),
    (0x12_5a90, 0),
    (0x13_8800, 0),
    (0x13_fac0, 0),
    (0x13_fb70, 0),
    (0x14_6840, 0),
    (0x14_73d0, 0),
    (0x14_74e8, 0),
    (0x14_7dbe, 0),
    (0x14_83c3, 4),
    (0x14_8823, 0),
    (0x14_8f36, 4),
    (0x14_92d6, 0),
    (0x14_9f49, 0x10),
    (0x15_37f0, 0),
    (0x18_f1c0, 4),
    (0x18_f372, 4),
    (0x18_f3f0, 0),
    (0x18_f40e, 0),
    (0x18_f911, 0),
    (0x18_f973, 0),
    (0x18_f9be, 0),
    (0x18_fb34, 0xc),
    (0x18_fc44, 0),
    (0x18_fcc4, 0xc),
    (0x18_fd20, 0xc),
    (0x18_fd94, 4),
    (0x18_fe9e, 0),
    (0x19_00a5, 0),
    (0x19_01fc, 0),
    (0x19_0262, 0),
    (0x19_07bf, 8),
    (0x19_07d6, 4),
    (0x19_0a3d, 0xc),
    (0x19_0b65, 4),
    (0x19_0d4b, 0),
    (0x19_0f9b, 4),
    (0x19_1234, 0),
    (0x19_06b4, 0),
    (0x19_a015, 0),
    (0x19_b527, 0x18),
    (0x19_b72a, 4),
    (0x1a_0660, 0),
    (0x1a_06f0, 8),
    (0x21_5790, 0),
    (0x21_70e0, 4),
    (0x22_ee92, 4),
    (0x22_f092, 0),
    (0x21_53dd, 0x10),
    (0x23_0451, 0x14),
    (0x23_620d, 0),
    (0x23_65f7, 0),
    (0x24_9f0d, 4),
    (0x24_b5ed, 0),
    (0x32_03e0, 0),
];

/// The four controller records and their stride.
const BASE: u32 = 0x54_e8e0;
const STRIDE: u32 = 0xc70;
/// The input states that are live, a dword each.
const PADS: u32 = 0x4e_61cc;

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

/// The flags of a byte or word `test`, `and` or `xor`.
fn logic_narrow(cpu: &mut CpuAbi, result: u32, width: u32) {
    let result = result & (u32::MAX >> (32 - width));
    set_flags(
        cpu,
        STATUS,
        result_flags(result, 1 << (width - 1)),
        STATUS & !AF,
    );
}

fn test8(cpu: &mut CpuAbi, value: u32, mask: u32) -> bool {
    logic_narrow(cpu, value & mask, 8);
    value & mask & 0xff != 0
}

fn test32(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value);
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `inc`/`dec`: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, overflow: bool) {
    let flags = result_flags(result, 1 << 31) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, a == 0x8000_0000);
    result
}

/// `neg r`.
fn neg(cpu: &mut CpuAbi, value: u32) -> u32 {
    sub_flags(cpu, 0, value, 32);
    value.wrapping_neg()
}

/// `sbb r, r`.
fn borrow(cpu: &mut CpuAbi) -> u32 {
    let carry = cpu.eflags & CF;
    sub_flags(cpu, 0, carry, 32);
    0u32.wrapping_sub(carry)
}

/// `shr r, count`. A zero count leaves the flags; OF is defined only for one.
fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let result = a >> count;
    let carry = (a >> (count - 1)) & 1;
    let mut flags = result_flags(result, 1 << 31) | carry * CF;
    let mut defined = CF | PF | ZF | SF;
    if count == 1 {
        flags |= (a >> 31) * OF;
        defined |= OF;
    }
    set_flags(cpu, STATUS, flags, defined);
    result
}

/// `shl r, cl`. A zero count leaves the flags; OF is defined only for one.
fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
    let mut flags = result_flags(result, 1 << 31) | carry * CF;
    let mut defined = CF | PF | ZF | SF;
    if count == 1 {
        flags |= ((result >> 31) ^ carry) * OF;
        defined |= OF;
    }
    set_flags(cpu, STATUS, flags, defined);
    result
}

/// How far a string instruction steps a dword, by the direction flag.
fn stride(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(stride(cpu, 4));
    cpu.edi = cpu.edi.wrapping_add(stride(cpu, 4));
    Ok(())
}

fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(cpu.edi, cpu.eax)?;
    cpu.edi = cpu.edi.wrapping_add(stride(cpu, 4));
    Ok(())
}

fn stosw(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.write(cpu.edi, (cpu.eax as u16).to_le_bytes())?;
    cpu.edi = cpu.edi.wrapping_add(stride(cpu, 2));
    Ok(())
}

fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        stosd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        movsd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `repe cmpsd`, and whether the last pair compared matched.
fn repe_cmpsd(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let mut equal = cpu.eflags & ZF != 0;
    while cpu.ecx != 0 {
        let (a, b) = (mem.u32(cpu.esi)?, mem.u32(cpu.edi)?);
        cmp(cpu, a, b);
        cpu.esi = cpu.esi.wrapping_add(stride(cpu, 4));
        cpu.edi = cpu.edi.wrapping_add(stride(cpu, 4));
        cpu.ecx -= 1;
        equal = a == b;
        if !equal {
            break;
        }
    }
    Ok(equal)
}

fn byte(mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    let mut value = [0];
    mem.read_bytes(at, &mut value, 1)?;
    Ok(value[0].into())
}

fn word(mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    let mut value = [0; 2];
    mem.read_bytes(at, &mut value, 1)?;
    Ok(u16::from_le_bytes(value).into())
}

fn set_byte(mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(at, [value as u8])
}

fn set_word(mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(at, (value as u16).to_le_bytes())
}

/// `or dword ptr [at], value`.
fn or_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    let result = mem.u32(at)? | value;
    mem.set_u32(at, result)?;
    logic_flags(cpu, result);
    Ok(())
}

/// `and dword ptr [at], value`.
fn and_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    let result = mem.u32(at)? & value;
    mem.set_u32(at, result)?;
    logic_flags(cpu, result);
    Ok(())
}

/// `xor r, r`.
fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

fn low16(register: u32, value: u32) -> u32 {
    register & 0xffff_0000 | value & 0xffff
}

fn low8(register: u32, value: u32) -> u32 {
    register & 0xffff_ff00 | value & 0xff
}

fn push_memory(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let value = mem.u32(at)?;
    push(cpu, mem, value)
}

fn push_all(cpu: &mut CpuAbi, mem: &mut Guest, values: &[u32]) -> Result<(), GuestFault> {
    for &value in values {
        push(cpu, mem, value)?;
    }
    Ok(())
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, size: u32) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    if size != 0 {
        sub_flags(cpu, cpu.esp, size, 32);
        cpu.esp = cpu.esp.wrapping_sub(size);
    }
    Ok(())
}

/// The stack slot `offset` bytes from EBP.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

/// The dword `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// `imul r, 0xc70; add r, 0x54e8e0`: the record of controller `index`.
fn record(cpu: &mut CpuAbi, index: u32) -> u32 {
    let offset = imul(cpu, index, STRIDE);
    add_flags(cpu, offset, BASE);
    offset.wrapping_add(BASE)
}

/// The controller loops' step: `or r, -1`, the range test, `lea`, then the
/// compare with -1 that ends the loop.
fn following(cpu: &mut CpuAbi, index: u32) -> u32 {
    let mut next = u32::MAX;
    logic_flags(cpu, next);
    test32(cpu, index);
    if index as i32 >= 0 {
        cmp(cpu, index, 3);
        if (index as i32) < 3 {
            next = index + 1;
        }
    }
    cmp(cpu, next, u32::MAX);
    next
}

/// `jne`/`je` over the four controller dialog ids, `0x1c` to `0x1f`.
fn dialog_id(cpu: &mut CpuAbi) {
    cmp(cpu, cpu.eax, 0);
    if cpu.eax == 0 {
        return;
    }
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax == 0 {
        return;
    }
    cpu.eax = dec(cpu, cpu.eax);
}

fn clear_entry(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.ecx;
    or_word(cpu, mem, cpu.edx, u32::MAX)?;
    push(cpu, mem, 0x78)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = zero(cpu);
    cpu.edi = cpu.edx.wrapping_add(4);
    rep_stosd(cpu, mem)?;
    cpu.eax = cpu.edx;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn construct_player(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(8))?;
            cpu.esi = cpu.eax;
            at.call(cpu, mem, 0x24_9f0d, 1)
        }
        1 => {
            push_all(cpu, mem, &[0x24_abae, 4, 0x80])?;
            cpu.eax = cpu.esi.wrapping_add(0xa8);
            push(cpu, mem, cpu.eax)?;
            mem.set_u32(cpu.esi, 0x45_3c48)?;
            at.call(cpu, mem, 0x2_0670, 2)
        }
        2 => {
            push_all(cpu, mem, &[0x18_f35e, 4, 0x248])?;
            cpu.eax = cpu.esi.wrapping_add(0x2a8);
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x2_0670, 3)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn destroy_player(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = cpu.esi.wrapping_add(0x90);
            cpu.ecx = cpu.eax.wrapping_add(4);
            cpu.eax = neg(cpu, cpu.eax);
            cpu.eax = borrow(cpu);
            cpu.eax &= cpu.ecx;
            logic_flags(cpu, cpu.eax);
            at.call(cpu, mem, 0x22_f092, 1)
        }
        1 => at.call(cpu, mem, 0x14_74e8, 2),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn destroy_entries(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push_all(cpu, mem, &[0x14_750b, 4, 0x80])?;
            cpu.eax = cpu.esi.wrapping_add(0xa8);
            push(cpu, mem, cpu.eax)?;
            at.call(cpu, mem, 0x3_18d0, 1)
        }
        _ => {
            cpu.eax = cpu.esi;
            Ok(TransferAbi::jump(0x18_f3f0))
        }
    }
}

fn construct_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.esi.wrapping_add(0x614);
            push(cpu, mem, cpu.edi)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            cpu.eax = cpu.esi;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x14))?;
            push(cpu, mem, 0xa)?;
            at.call(cpu, mem, 0x23_0451, 1)
        }
        1 => {
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x10))?;
            cpu.eax = cpu.edi;
            mem.set_u32(cpu.esi, 0x45_3cb0)?;
            at.call(cpu, mem, 0x18_f372, 2)
        }
        _ => {
            set_byte(mem, cpu.esi.wrapping_add(0x11dc), 0)?;
            cpu.eax = cpu.esi;
            cpu.edi = pop(cpu, mem)?;
            mem.ret(cpu, 0xc)
        }
    }
}

fn destroy_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.edi.wrapping_add(0x614);
            at.call(cpu, mem, 0x18_f40e, 1)
        }
        1 => {
            cpu.esi = cpu.edi;
            at.call(cpu, mem, 0x14_73d0, 2)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn construct_array(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push_all(cpu, mem, &[0x18_f564, 4, STRIDE])?;
        push_memory(cpu, mem, cpu.esp.wrapping_add(0x10))?;
        return at.call(cpu, mem, 0x2_0670, 1);
    }
    cpu.eax = stack(cpu, mem, 4)?;
    mem.ret(cpu, 4)
}

fn construct_item(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.edx = cpu.esi.wrapping_add(0x208);
        return at.call(cpu, mem, 0x24_b5ed, 1);
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn initialize(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push_all(cpu, mem, &[cpu.ebx, cpu.esi, cpu.edi])?;
            cpu.ebx = BASE;
            cpu.eax = zero(cpu);
            cpu.ecx = 0xc82;
            cpu.edi = cpu.ebx;
            rep_stosd(cpu, mem)?;
            cpu.esi = zero(cpu);
            cpu.edi = u32::MAX;
            logic_flags(cpu, cpu.edi);
        }
        1 => {
            cpu.eax = cpu.esi;
            return at.call(cpu, mem, 0x19_0d4b, 2);
        }
        2 => {
            cpu.eax = cpu.esi;
            return at.call(cpu, mem, 0x19_0262, 3);
        }
        _ => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, cpu.edi);
            if cpu.esi == cpu.edi {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                set_byte(mem, 0x55_1ae4, 0)?;
                cpu.ebx = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
    cpu.eax = imul(cpu, cpu.esi, STRIDE);
    add_flags(cpu, cpu.eax, cpu.ebx);
    cpu.eax = cpu.eax.wrapping_add(cpu.ebx);
    cpu.edx = cpu.esi;
    for offset in [4, 0xc14, 0xc18] {
        mem.set_u32(cpu.eax.wrapping_add(offset), cpu.edi)?;
    }
    at.call(cpu, mem, 0x5_8a50, 1)
}

fn synchronize_profiles(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
            return at.call(cpu, mem, 0x21_5790, 1);
        }
        1 => cpu.edi = zero(cpu),
        2 => {
            mem.set_u32(cpu.esi, cpu.eax)?;
            cpu.eax = cpu.edi;
            return at.call(cpu, mem, 0x19_0262, 3);
        }
        _ => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                cpu.edi = pop(cpu, mem)?;
                set_byte(mem, 0x55_c14f, 0)?;
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
    cpu.eax = imul(cpu, cpu.edi, STRIDE);
    add_flags(cpu, cpu.eax, BASE);
    cpu.eax = cpu.eax.wrapping_add(BASE);
    if test8(cpu, byte(mem, cpu.eax)?, 0x10) {
        cpu.esi = cpu.eax.wrapping_add(0x1f8);
        cpu.eax = mem.u32(cpu.esi)?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            push(cpu, mem, cpu.eax)?;
            return at.call(cpu, mem, 0x21_70e0, 2);
        }
    }
    cpu.eax = cpu.edi;
    at.call(cpu, mem, 0x19_0262, 3)
}

/// The controller update's stages; each runs on into the next until a call.
#[derive(Clone, Copy)]
enum Stage {
    /// `0x18f6b1`: past the input read.
    Start,
    /// `0x18f6bb`: ESI is the controller.
    Controller,
    /// `0x18f6ed`: the pad's presence.
    Present,
    /// `0x18f717`: the second pad query.
    Second,
    /// `0x18f72f`.
    Third,
    /// `0x18f747`.
    Live,
    /// `0x18f756`: the first task.
    FirstTask,
    /// `0x18f7be`.
    FirstReload,
    /// `0x18f7c1`.
    FirstDone,
    /// `0x18f7d9`: the second task.
    SecondTask,
    /// `0x18f834`: one found entry, EDI, EBX its index.
    Search,
    /// `0x18f864`.
    SecondReload,
    /// `0x18f867`.
    SecondDone,
    /// `0x18f87f`.
    Finish,
    /// `0x18f88d`.
    Next,
}

fn update(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    use Stage::*;
    let flag = |cpu: &CpuAbi| local(cpu, 0x77);
    let mut stage = match at.step {
        0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x78);
            sub_flags(cpu, cpu.esp, 0x540, 32);
            cpu.esp = cpu.esp.wrapping_sub(0x540);
            let pending = mem.u32(0x55_1aa0)?;
            cmp(cpu, pending, 0);
            push_all(cpu, mem, &[cpu.ebx, cpu.esi, cpu.edi])?;
            for k in 0..8 {
                mem.set_u32(local(cpu, 0x48 + 4 * k), k as u32 + 1)?;
            }
            if pending != 0 {
                cpu.edi = 0x55_1aa0;
                cpu.eax = cpu.edi;
                return at.call(cpu, mem, 0x14_7dbe, 1);
            }
            let held = byte(mem, 0x55_1ae4)?;
            sub_flags(cpu, held, 0, 8);
            if held == 0 {
                push_memory(cpu, mem, 0x54_d5b8)?;
                return at.call(cpu, mem, 0x19_07d6, 2);
            }
            Start
        }
        1 => {
            push(cpu, mem, 0xc)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.esi = 0x55_1ab0;
            rep_movsd(cpu, mem)?;
            cpu.eax = zero(cpu);
            cpu.edi = 0x55_1ad0;
            for _ in 0..4 {
                stosd(cpu, mem)?;
            }
            Start
        }
        2 => Start,
        3 => {
            and_word(cpu, mem, cpu.ebx, !1)?;
            Present
        }
        4 => {
            if test8(cpu, cpu.eax, 0xff) {
                or_word(cpu, mem, cpu.ebx, 2)?;
            } else {
                and_word(cpu, mem, cpu.ebx, !2)?;
            }
            Second
        }
        5 => {
            if test8(cpu, cpu.eax, 0xff) {
                or_word(cpu, mem, cpu.ebx, 4)?;
            } else {
                and_word(cpu, mem, cpu.ebx, !4)?;
            }
            Third
        }
        6 => {
            if test8(cpu, cpu.eax, 0xff) {
                or_word(cpu, mem, cpu.ebx, 8)?;
            } else {
                and_word(cpu, mem, cpu.ebx, !8)?;
            }
            Live
        }
        7 => FirstTask,
        8 => {
            test32(cpu, cpu.eax);
            set_byte(mem, flag(cpu), u32::from(cpu.eax != 0))?;
            test32(cpu, cpu.eax);
            if cpu.eax as i32 > 0 {
                cmp(cpu, cpu.eax, 2);
                if cpu.eax as i32 <= 2 {
                    cpu.eax = local(cpu, -0x18);
                    push(cpu, mem, cpu.eax)?;
                    cpu.ebx = local(cpu, 0x6c);
                    mem.set_u32(local(cpu, 0x6c), 8)?;
                    return at.call(cpu, mem, 0xa_bd00, 9);
                }
            }
            FirstDone
        }
        9 => {
            let found = mem.u32(local(cpu, 0x6c))?;
            cmp(cpu, found, 0);
            if found as i32 > 0 {
                cpu.edi = mem.u32(local(cpu, 0x70))?;
                cpu.ebx = mem.u32(cpu.edi.wrapping_add(0xc14))?;
                cpu.eax = cpu.edi.wrapping_add(0x4e0);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = local(cpu, -0x18);
                push(cpu, mem, cpu.eax)?;
                return at.call(cpu, mem, 0xa_bdb0, 10);
            }
            FirstReload
        }
        10 => {
            push_memory(cpu, mem, local(cpu, 0x68))?;
            cpu.ebx = local(cpu, -0x18);
            set_byte(mem, local(cpu, 0x76), 1)?;
            return at.call(cpu, mem, 0xa_c110, 11);
        }
        11 => {
            mem.set_u32(cpu.edi.wrapping_add(0xc18), cpu.eax)?;
            FirstReload
        }
        12 => {
            or_word(cpu, mem, cpu.ebx.wrapping_add(0xc14), u32::MAX)?;
            SecondTask
        }
        13 => {
            test32(cpu, cpu.eax);
            let mut free = cpu.eax == 0;
            if !free {
                cmp(cpu, cpu.eax, 1);
                set_byte(mem, flag(cpu), 1)?;
                free = cpu.eax == 1;
            }
            if free {
                set_byte(mem, flag(cpu), 0)?;
            }
            cpu.eax = dec(cpu, cpu.eax);
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax == 0 {
                add_flags(cpu, cpu.ebx, 0x470);
                cpu.ebx = cpu.ebx.wrapping_add(0x470);
                cpu.esi = zero(cpu);
                test32(cpu, cpu.ebx);
                cpu.eax = local(cpu, -0x4c8);
                if cpu.ebx != 0 {
                    cpu.esi = cpu.ebx;
                }
                push(cpu, mem, cpu.eax)?;
                cpu.ebx = local(cpu, 0x6c);
                mem.set_u32(local(cpu, 0x6c), 0x64)?;
                return at.call(cpu, mem, 0xa_c1b0, 14);
            }
            SecondDone
        }
        14 => {
            cpu.ebx = zero(cpu);
            let count = mem.u32(local(cpu, 0x6c))?;
            cmp(cpu, count, cpu.ebx);
            if count as i32 > 0 {
                cpu.edi = local(cpu, -0x4c8);
                Search
            } else {
                SecondReload
            }
        }
        15 => {
            if test8(cpu, cpu.eax, 0xff) {
                cpu.eax = mem.u32(local(cpu, 0x70))?;
                cpu.ebx = mem.u32(cpu.eax.wrapping_add(0xc18))?;
                cpu.ecx = cpu.eax.wrapping_add(0xb82);
                push_all(cpu, mem, &[cpu.ecx, cpu.esi])?;
                return at.call(cpu, mem, 0xa_c250, 16);
            }
            cpu.ebx = inc(cpu, cpu.ebx);
            add_flags(cpu, cpu.edi, 0xc);
            cpu.edi = cpu.edi.wrapping_add(0xc);
            let count = mem.u32(local(cpu, 0x6c))?;
            cmp(cpu, cpu.ebx, count);
            if (cpu.ebx as i32) < count as i32 {
                Search
            } else {
                SecondReload
            }
        }
        16 => SecondReload,
        17 => {
            or_word(cpu, mem, cpu.ebx.wrapping_add(0xc18), u32::MAX)?;
            Finish
        }
        18 => Next,
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            add_flags(cpu, cpu.ebp, 0x78);
            cpu.ebp = cpu.ebp.wrapping_add(0x78);
            leave(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    };
    loop {
        stage = match stage {
            Start => {
                cpu.esi = zero(cpu);
                mem.set_u32(local(cpu, 0x68), cpu.esi)?;
                Controller
            }
            Controller => {
                cpu.eax = imul(cpu, cpu.esi, STRIDE);
                cpu.ebx = cpu.eax.wrapping_add(BASE);
                cpu.eax = cpu.esi as i16 as u32;
                let pad = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(PADS))?;
                cmp(cpu, pad, 0);
                set_byte(mem, local(cpu, 0x76), 0)?;
                set_byte(mem, flag(cpu), u32::from(pad != 0))?;
                sub_flags(cpu, u32::from(pad != 0), 0, 8);
                mem.set_u32(local(cpu, 0x70), cpu.ebx)?;
                if pad == 0 {
                    return at.call(cpu, mem, 0x19_1234, 3);
                }
                set_byte(mem, cpu.esi.wrapping_add(0x55_1ae0), 0)?;
                or_word(cpu, mem, cpu.ebx, 1)?;
                Present
            }
            Present => {
                let present = byte(mem, flag(cpu))?;
                sub_flags(cpu, present, 0, 8);
                if present != 0 {
                    cpu.ecx = mem.u32(local(cpu, 0x48).wrapping_add(cpu.esi.wrapping_mul(8)))?;
                    cpu.edx = flag(cpu);
                    return at.call(cpu, mem, 0x12_49f0, 4);
                }
                and_word(cpu, mem, cpu.ebx, 0xffff_fff1)?;
                Live
            }
            Second => {
                cpu.ecx = mem.u32(local(cpu, 0x4c).wrapping_add(cpu.esi.wrapping_mul(8)))?;
                cpu.edx = flag(cpu);
                return at.call(cpu, mem, 0x12_49f0, 5);
            }
            Third => {
                cpu.eax = cpu.esi;
                return at.call(cpu, mem, 0x5_36b0, 6);
            }
            Live => {
                cpu.eax = mem.u32(cpu.ebx)?;
                cpu.eax = shr(cpu, cpu.eax, 5);
                if test8(cpu, cpu.eax, 1) {
                    push(cpu, mem, cpu.esi)?;
                    return at.call(cpu, mem, 0x19_0f9b, 7);
                }
                FirstTask
            }
            FirstTask => {
                cpu.edi = mem.u32(cpu.ebx.wrapping_add(0xc14))?;
                cmp(cpu, cpu.edi, u32::MAX);
                if cpu.edi != u32::MAX {
                    cpu.eax = cpu.edi;
                    return at.call(cpu, mem, 0x6_b5d0, 8);
                }
                SecondTask
            }
            FirstReload => {
                cpu.ebx = mem.u32(local(cpu, 0x70))?;
                FirstDone
            }
            FirstDone => {
                let done = byte(mem, flag(cpu))?;
                sub_flags(cpu, done, 0, 8);
                if done != 0 {
                    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0xc14))?;
                    return at.call(cpu, mem, 0x6_b640, 12);
                }
                SecondTask
            }
            SecondTask => {
                cpu.edi = mem.u32(cpu.ebx.wrapping_add(0xc18))?;
                cmp(cpu, cpu.edi, u32::MAX);
                if cpu.edi != u32::MAX {
                    cpu.eax = cpu.edi;
                    return at.call(cpu, mem, 0x6_b5d0, 13);
                }
                Finish
            }
            Search => {
                push(cpu, mem, 0)?;
                cpu.edx = cpu.esi;
                cpu.ecx = cpu.edi;
                return at.call(cpu, mem, 0x6_3d00, 15);
            }
            SecondReload => {
                cpu.ebx = mem.u32(local(cpu, 0x70))?;
                SecondDone
            }
            SecondDone => {
                let done = byte(mem, flag(cpu))?;
                sub_flags(cpu, done, 0, 8);
                if done != 0 {
                    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0xc18))?;
                    return at.call(cpu, mem, 0x6_b640, 17);
                }
                Finish
            }
            Finish => {
                let changed = byte(mem, local(cpu, 0x76))?;
                sub_flags(cpu, changed, 0, 8);
                if changed != 0 {
                    cpu.edi = mem.u32(local(cpu, 0x68))?;
                    return at.call(cpu, mem, 0x18_fe9e, 18);
                }
                Next
            }
            Next => {
                cpu.ecx = mem.u32(local(cpu, 0x68))?;
                cpu.eax = following(cpu, cpu.ecx);
                mem.set_u32(local(cpu, 0x68), cpu.eax)?;
                if cpu.eax == u32::MAX {
                    return at.call(cpu, mem, 0x18_f9be, 19);
                }
                cpu.esi = mem.u32(local(cpu, 0x68))?;
                Controller
            }
        };
    }
}

fn dialog_present(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.edi)?;
    } else if test8(cpu, cpu.eax, 0xff) {
        cpu.eax = low8(cpu.eax, 1);
        cpu.edi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    if at.step == 4 {
        cpu.edi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, 0x1c + at.step as u32)?;
    cpu.edi = pop(cpu, mem)?;
    push(cpu, mem, 4)?;
    cpu.eax = pop(cpu, mem)?;
    cpu.ecx = zero(cpu);
    at.call(cpu, mem, 0x14_92d6, at.step + 1)
}

fn disconnected_update(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = zero(cpu);
            loop {
                let removed = byte(mem, cpu.esi.wrapping_add(0x55_1ae0))?;
                sub_flags(cpu, removed, 0, 8);
                if removed != 0 {
                    return at.call(cpu, mem, 0x18_f973, 1);
                }
                cpu.esi = inc(cpu, cpu.esi);
                cmp(cpu, cpu.esi, 4);
                if cpu.esi >= 4 {
                    break;
                }
            }
        }
        1 => {
            if !test8(cpu, cpu.eax, 0xff) {
                return at.call(cpu, mem, 0x23_65f7, 2);
            }
        }
        2 => {
            if test8(cpu, cpu.eax, 0xff) {
                cpu.eax = cpu.esi;
                dialog_id(cpu);
                let id = match cpu.esi {
                    0 => 0x1c,
                    1 => 0x1d,
                    2 => 0x1e,
                    _ => 0x1f,
                };
                push(cpu, mem, id)?;
                cpu.eax = pop(cpu, mem)?;
                cpu.edx = zero(cpu);
                push(cpu, mem, 0x19_119c)?;
                cpu.edx = inc(cpu, cpu.edx);
                cpu.ecx = cpu.esi;
                push(cpu, mem, 0x19_1135)?;
                cpu.edx = shl(cpu, cpu.edx, cpu.ecx);
                push_all(cpu, mem, &[cpu.edx, 4, cpu.eax, 0])?;
                return at.call(cpu, mem, 0x19_b527, 3);
            }
        }
        3 => {
            cpu.eax = mem.u32(0x4e_0350)?;
            test32(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.eax = u32::MAX;
                logic_flags(cpu, cpu.eax);
            } else {
                cpu.eax = low16(cpu.eax, word(mem, cpu.eax.wrapping_add(0x10))?);
            }
            logic_narrow(cpu, cpu.eax, 16);
            if cpu.eax & 0xffff == 0 {
                return at.call(cpu, mem, 0x14_6840, 4);
            }
        }
        _ => {
            if !test8(cpu, cpu.eax, 0xff) {
                cpu.eax = mem.u32(0x51_0c54)?;
                set_byte(mem, cpu.eax.wrapping_add(1), 1)?;
                cpu.eax = zero(cpu);
                cpu.esi = pop(cpu, mem)?;
                return Ok(TransferAbi::jump(0x12_5a90));
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EBX to the record of the controller argument, `imul ebx, [ebp+8]`.
fn argument_record(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.ebx = mem.u32(local(cpu, 8))?;
    cpu.ebx = record(cpu, cpu.ebx);
    Ok(())
}

/// Whether the record at EBX already holds the profile at `[ebp+0xc]`.
fn same_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
    cpu.edi = mem.u32(local(cpu, 0xc))?;
    push(cpu, mem, 0x78)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.esi = cpu.ebx.wrapping_add(0x18);
    cpu.eax = zero(cpu);
    let same = repe_cmpsd(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    Ok(same)
}

fn set_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest, step: usize) -> Outcome {
    for offset in [0x10, 0xc, 8] {
        push_memory(cpu, mem, local(cpu, offset))?;
    }
    at.call(cpu, mem, 0x18_fb34, step)
}

fn update_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0)?;
            push(cpu, mem, cpu.ebx)?;
            return at.call(cpu, mem, 0x13_8800, 1);
        }
        1 => {
            let mut flush = !test8(cpu, cpu.eax, 0xff);
            if !flush {
                cpu.eax = mem.u32(0x4e_6948)?;
                let mode = mem.u32(cpu.eax.wrapping_add(8))?;
                cmp(cpu, mode, 3);
                flush = mode == 3;
            }
            if flush {
                cpu.ebx = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                return Ok(TransferAbi::jump(0x18_fd20));
            }
            argument_record(cpu, mem)?;
            if test8(cpu, byte(mem, cpu.ebx)?, 0x10) && !same_profile(cpu, mem)? {
                return set_profile(at, cpu, mem, 2);
            }
        }
        _ => or_word(cpu, mem, cpu.ebx, 0x40)?,
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn flush_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0)?;
            push(cpu, mem, cpu.ebx)?;
            argument_record(cpu, mem)?;
            cpu.eax = mem.u32(cpu.ebx)?;
            if test8(cpu, cpu.eax, 0x10) && (test8(cpu, cpu.eax, 0x40) || !same_profile(cpu, mem)?)
            {
                return set_profile(at, cpu, mem, 1);
            }
        }
        1 => {
            let file = mem.u32(local(cpu, 0x10))?;
            cmp(cpu, file, u32::MAX);
            if file != u32::MAX {
                push(cpu, mem, 0)?;
                for offset in [0xc, 0x10, 8] {
                    push_memory(cpu, mem, local(cpu, offset))?;
                }
                return at.call(cpu, mem, 0x21_53dd, 2);
            }
            and_word(cpu, mem, cpu.ebx, !0x40)?;
        }
        _ => and_word(cpu, mem, cpu.ebx, !0x40)?,
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn configuration(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0x10)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.ecx;
            cpu.ebx = imul(cpu, cpu.ebx, STRIDE);
            push(cpu, mem, cpu.esi)?;
            add_flags(cpu, cpu.ebx, BASE);
            cpu.ebx = cpu.ebx.wrapping_add(BASE);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
            test32(cpu, cpu.eax);
            mem.set_u32(local(cpu, -8), cpu.ebx)?;
            let mut user = cpu.eax as i32 >= 0;
            if user {
                cmp(cpu, cpu.eax, 4);
                set_byte(mem, local(cpu, -1), 1)?;
                user = (cpu.eax as i32) < 4;
            }
            if !user {
                set_byte(mem, local(cpu, -1), 0)?;
            }
            test32(cpu, cpu.edi);
            if cpu.edi != 0 {
                cpu.esi = cpu.ebx.wrapping_add(8);
                for _ in 0..3 {
                    movsd(cpu, mem)?;
                }
            }
            cpu.edi = mem.u32(local(cpu, 8))?;
            test32(cpu, cpu.edi);
            if cpu.edi != 0 {
                cpu.edx = cpu.edi;
                return at.call(cpu, mem, 0x15_37f0, 1);
            }
        }
        1 => {
            let user = byte(mem, local(cpu, -1))?;
            sub_flags(cpu, user, 0, 8);
            if user != 0 {
                cpu.eax = mem.u32(local(cpu, -8))?;
                cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
                push(cpu, mem, cpu.edi)?;
                cpu.ebx = local(cpu, -0xc);
                cpu.ecx = local(cpu, -0x10);
                return at.call(cpu, mem, 0x6_47d0, 2);
            }
            cpu.edx = cpu.edi;
            return at.call(cpu, mem, 0x15_37f0, 3);
        }
        2 => {
            let found = test8(cpu, cpu.eax, 0xff);
            cpu.ebx = mem.u32(local(cpu, -8))?;
            if !found {
                cpu.edx = cpu.edi;
                return at.call(cpu, mem, 0x15_37f0, 3);
            }
            return copy_name(at, cpu, mem);
        }
        3 => return copy_name(at, cpu, mem),
        _ => copy_appearance(cpu, mem)?,
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x18fe06`: copy the record's display name.
fn copy_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 0x20)?;
    cpu.ecx = cpu.ebx.wrapping_add(0xc1c);
    cpu.esi = pop(cpu, mem)?;
    at.call(cpu, mem, 0x13_fac0, 4)
}

/// `0x18fe14`: the profile's appearance into the configuration.
fn copy_appearance(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(local(cpu, 8))?;
    cpu.esi = cpu.ebx.wrapping_add(0x130);
    cpu.edi = cpu.edx.wrapping_add(0x40);
    for _ in 0..4 {
        movsd(cpu, mem)?;
    }
    cpu.esi = cpu.ebx.wrapping_add(0x4e0);
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.eax |= mem.u32(cpu.esi.wrapping_add(4))?;
    logic_flags(cpu, cpu.eax);
    let account = cpu.eax != 0;
    push(cpu, mem, 8)?;
    cpu.edi = cpu.edx.wrapping_add(0x70);
    cpu.ecx = pop(cpu, mem)?;
    if account {
        for _ in 0..3 {
            movsd(cpu, mem)?;
        }
        cpu.esi = cpu.ebx.wrapping_add(0x4ec);
        cpu.edi = cpu.edx.wrapping_add(0x50);
        rep_movsd(cpu, mem)?;
    } else {
        cpu.eax = zero(cpu);
        for _ in 0..3 {
            stosd(cpu, mem)?;
        }
        cpu.eax = zero(cpu);
        cpu.edi = cpu.edx.wrapping_add(0x50);
        rep_stosd(cpu, mem)?;
    }
    for (from, to) in [(0x200, 0x7d), (0x46c, 0x80), (0x204, 0x81)] {
        cpu.eax = low8(cpu.eax, byte(mem, cpu.ebx.wrapping_add(from))?);
        set_byte(mem, cpu.edx.wrapping_add(to), cpu.eax)?;
    }
    cpu.ebx = mem.u32(cpu.ebx.wrapping_add(0x1fc))?;
    cmp(cpu, cpu.ebx, u32::MAX);
    if cpu.ebx != u32::MAX {
        test32(cpu, cpu.ebx);
        if (cpu.ebx as i32) < 0 {
            cpu.ebx = zero(cpu);
        } else {
            cmp(cpu, cpu.ebx, 0x10);
            if cpu.ebx as i32 > 0x10 {
                push(cpu, mem, 0x10)?;
                cpu.ebx = pop(cpu, mem)?;
            }
        }
    }
    set_byte(mem, cpu.edx.wrapping_add(0x7c), cpu.ebx)
}

fn network_properties(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0x9c)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.edi;
            cpu.esi = imul(cpu, cpu.esi, STRIDE);
            add_flags(cpu, cpu.esi, BASE);
            cpu.esi = cpu.esi.wrapping_add(BASE);
            let user = mem.u32(cpu.esi.wrapping_add(4))?;
            cmp(cpu, user, u32::MAX);
            if user != u32::MAX {
                cpu.eax = local(cpu, -0x9c);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = local(cpu, -0xc);
                cpu.ecx = cpu.edi;
                return at.call(cpu, mem, 0x18_fd94, 1);
            }
        }
        1 => {
            push(cpu, mem, cpu.edi)?;
            return at.call(cpu, mem, 0x5_4f40, 2);
        }
        2 => {
            cpu.ecx = local(cpu, -0x9c);
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = cpu.eax;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.ecx = cpu.edi;
            return at.call(cpu, mem, 0x6_4840, 3);
        }
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `lea ebx, [ebp-slot]; lea eax, [ebp-0x1e4]; call 0x18fc44` with the
/// controller already in ECX.
fn load_profile(at: At, cpu: &mut CpuAbi, mem: &mut Guest, profile: i32, file: i32) -> Outcome {
    cpu.ebx = local(cpu, file);
    cpu.eax = local(cpu, profile);
    at.call(cpu, mem, 0x18_fc44, 1)
}

/// `cmp [ebp+file], -1; pop ebx`: whether the profile came from a file.
fn loaded(cpu: &mut CpuAbi, mem: &Guest, file: i32) -> Result<bool, GuestFault> {
    let index = mem.u32(local(cpu, file))?;
    cmp(cpu, index, u32::MAX);
    cpu.ebx = pop(cpu, mem)?;
    Ok(index != u32::MAX)
}

fn set_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0x1e4)?;
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.eax = imul(cpu, cpu.eax, STRIDE);
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(BASE))?;
            cpu.ecx = shr(cpu, cpu.ecx, 4);
            if test8(cpu, cpu.ecx, 1)
                && !test8(cpu, byte(mem, cpu.eax.wrapping_add(BASE + 0x1c))?, 1)
            {
                cpu.ecx = mem.u32(local(cpu, 8))?;
                push(cpu, mem, cpu.ebx)?;
                return load_profile(at, cpu, mem, -0x1e4, -4);
            }
        }
        1 => {
            if loaded(cpu, mem, -4)? {
                push(cpu, mem, 0x10)?;
                push_memory(cpu, mem, local(cpu, 0xc))?;
                cpu.eax = local(cpu, -0x19c);
                push(cpu, mem, cpu.eax)?;
                return at.call(cpu, mem, 0x32_03e0, 2);
            }
        }
        2 => {
            add_flags(cpu, cpu.esp, 0xc);
            cpu.esp = cpu.esp.wrapping_add(0xc);
            push_memory(cpu, mem, local(cpu, -4))?;
            cpu.eax = local(cpu, -0x1e4);
            push(cpu, mem, cpu.eax)?;
            push_memory(cpu, mem, local(cpu, 8))?;
            set_byte(mem, local(cpu, -0x18d), 0)?;
            return at.call(cpu, mem, 0x18_fcc4, 3);
        }
        _ => {}
    }
    leave(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn set_level(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0x1e4)?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                cpu.ecx = mem.u32(local(cpu, 8))?;
                push(cpu, mem, cpu.ebx)?;
                return load_profile(at, cpu, mem, -0x1e4, -4);
            }
        }
        1 => {
            if loaded(cpu, mem, -4)? {
                let level = mem.u32(local(cpu, -0x188))?;
                cmp(cpu, level, cpu.esi);
                if level != cpu.esi {
                    push_memory(cpu, mem, local(cpu, -4))?;
                    mem.set_u32(local(cpu, -0x188), cpu.esi)?;
                    cpu.eax = local(cpu, -0x1e4);
                    push(cpu, mem, cpu.eax)?;
                    push_memory(cpu, mem, local(cpu, 8))?;
                    return at.call(cpu, mem, 0x18_fcc4, 2);
                }
            }
        }
        _ => {}
    }
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn profile_flag(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem, 0x1e8)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = local(cpu, -8);
        cpu.eax = local(cpu, -0x1e8);
        set_byte(mem, local(cpu, -1), 0)?;
        return at.call(cpu, mem, 0x18_fc44, 1);
    }
    if loaded(cpu, mem, -8)? {
        cpu.eax = mem.u32(local(cpu, -0x1e4))?;
        cpu.eax = shr(cpu, cpu.eax, 1);
        cpu.eax = low8(cpu.eax, cpu.eax & 1);
        logic_narrow(cpu, cpu.eax, 8);
    } else {
        cpu.eax = low8(cpu.eax, byte(mem, local(cpu, -1))?);
    }
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn profile_colors(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0x1e4)?;
            push(cpu, mem, cpu.ebx)?;
            return load_profile(at, cpu, mem, -0x1e4, -4);
        }
        1 => {
            if loaded(cpu, mem, -4)? {
                push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
                cpu.ecx = local(cpu, -0x1e4);
                return at.call(cpu, mem, 0x1a_06f0, 2);
            }
            or_word(cpu, mem, cpu.edi, u32::MAX)?;
            mem.set_u32(cpu.esi, 1)?;
        }
        _ => {}
    }
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn count_live_members(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = zero(cpu);
        cpu.edx = zero(cpu);
    } else if !test8(cpu, cpu.eax, 0xff) {
        cpu.esi = inc(cpu, cpu.esi);
    }
    let mut counted = at.step != 0;
    loop {
        if !counted {
            cpu.eax = cpu.edx;
            cpu.eax = imul(cpu, cpu.eax, STRIDE);
            cpu.eax = mem.u32(cpu.eax.wrapping_add(BASE))?;
            cpu.eax = shr(cpu, cpu.eax, 5);
            if test8(cpu, cpu.eax, 1) {
                cpu.eax = cpu.edx;
                return at.call(cpu, mem, 0x19_00a5, 1);
            }
        }
        counted = false;
        cpu.eax = following(cpu, cpu.edx);
        cpu.edx = cpu.eax;
        if cpu.eax == u32::MAX {
            break;
        }
    }
    cpu.eax = low16(cpu.eax, cpu.esi);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn signed_in_mask(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        cpu.edx = zero(cpu);
        cpu.eax = zero(cpu);
        push(cpu, mem, cpu.esi)?;
    } else {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            cpu.eax = low16(cpu.eax, cpu.edx);
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, STRIDE);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(BASE))?;
    cpu.ecx = shr(cpu, cpu.ecx, 4);
    if test8(cpu, cpu.ecx, 1) {
        cpu.esi = zero(cpu);
        cpu.esi = inc(cpu, cpu.esi);
        cpu.ecx = cpu.eax;
        cpu.esi = shl(cpu, cpu.esi, cpu.ecx);
        cpu.edx |= cpu.esi;
        logic_flags(cpu, cpu.edx);
    }
    at.call(cpu, mem, 0x19_0262, 1)
}

fn set_scores(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem, 0x10)?;
        cpu.eax = imul(cpu, cpu.eax, STRIDE);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.eax.wrapping_add(BASE);
        cpu.eax = mem.u32(cpu.ebx)?;
        cpu.eax = shr(cpu, cpu.eax, 5);
        if test8(cpu, cpu.eax, 1) {
            cpu.eax = zero(cpu);
            push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
            cpu.edi = local(cpu, -0x10);
            for _ in 0..4 {
                stosd(cpu, mem)?;
            }
            cpu.eax = mem.u32(local(cpu, 8))?;
            mem.set_u32(local(cpu, -0x10), cpu.eax)?;
            for (from, to) in [(0x14, -4), (0x18, -2)] {
                cpu.eax = low16(cpu.eax, word(mem, local(cpu, from))?);
                set_word(mem, local(cpu, to), cpu.eax)?;
            }
            cpu.eax = mem.u32(local(cpu, 0xc))?;
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            cpu.eax = mem.u32(local(cpu, 0x10))?;
            cpu.edi = local(cpu, -0x10);
            cpu.esi = local(cpu, 0x14);
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            return at.call(cpu, mem, 0x6_cf00, 1);
        }
    } else {
        cpu.eax = cpu.ebx.wrapping_add(0xc5c);
        cpu.edx = mem.u32(cpu.eax)?;
        cpu.ecx = cpu.esi;
        let score = mem.u32(cpu.ecx)?;
        cmp(cpu, cpu.edx, score);
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        if cpu.edx != score {
            cpu.ecx = mem.u32(local(cpu, 0x14))?;
            mem.set_u32(cpu.eax, cpu.ecx)?;
            set_byte(mem, cpu.ebx.wrapping_add(0xc65), 1)?;
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0x14)
}

fn reset_live(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push_all(cpu, mem, &[cpu.ebx, cpu.esi])?;
            cpu.esi = stack(cpu, mem, 0xc)?;
            cpu.esi = imul(cpu, cpu.esi, STRIDE);
            cpu.esi = cpu.esi.wrapping_add(BASE);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esi.wrapping_add(0xc14))?;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                return at.call(cpu, mem, 0x6_b640, 1);
            }
            second_task(at, cpu, mem)
        }
        1 => {
            or_word(cpu, mem, cpu.esi.wrapping_add(0xc14), u32::MAX)?;
            second_task(at, cpu, mem)
        }
        2 => {
            or_word(cpu, mem, cpu.ebx, u32::MAX)?;
            clear_session(at, cpu, mem)
        }
        3 => {
            if !test8(cpu, cpu.eax, 0xff) {
                push_memory(cpu, mem, cpu.esp.wrapping_add(0x10))?;
                cpu.eax = cpu.esi.wrapping_add(0x470);
                cpu.ebx = zero(cpu);
                test32(cpu, cpu.eax);
                if cpu.eax != 0 {
                    cpu.ebx = cpu.eax;
                }
                return at.call(cpu, mem, 0xa_bc70, 4);
            }
            reset_done(cpu, mem)
        }
        _ => {
            mem.set_u32(cpu.esi.wrapping_add(0xc14), cpu.eax)?;
            reset_done(cpu, mem)
        }
    }
}

fn second_task(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = cpu.esi.wrapping_add(0xc18);
    cpu.edi = mem.u32(cpu.ebx)?;
    cmp(cpu, cpu.edi, u32::MAX);
    if cpu.edi != u32::MAX {
        return at.call(cpu, mem, 0x6_b640, 2);
    }
    clear_session(at, cpu, mem)
}

fn clear_session(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = zero(cpu);
    cpu.ecx = 0x1a8;
    cpu.edi = cpu.esi.wrapping_add(0x4e0);
    rep_stosd(cpu, mem)?;
    stosw(cpu, mem)?;
    cpu.eax = zero(cpu);
    push(cpu, mem, 0x24)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = cpu.esi.wrapping_add(0xb82);
    rep_stosd(cpu, mem)?;
    stosw(cpu, mem)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.eax = shr(cpu, cpu.eax, 5);
    if test8(cpu, cpu.eax, 1) {
        cpu.eax = stack(cpu, mem, 0x10)?;
        return at.call(cpu, mem, 0x19_00a5, 3);
    }
    reset_done(cpu, mem)
}

fn reset_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn stick_held(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = low8(cpu.eax, 0);
    logic_narrow(cpu, 0, 8);
    let pressed = byte(mem, cpu.esp.wrapping_add(4))?;
    sub_flags(cpu, pressed, 1, 8);
    let mut held = pressed == 1;
    if !held {
        let time = word(mem, cpu.esp.wrapping_add(8))?;
        sub_flags(cpu, time, 0xfa, 16);
        held = time >= 0xfa;
    }
    if held {
        cpu.eax = low8(cpu.eax, 1);
    }
    mem.ret(cpu, 8)
}

/// The pad's buttons in the order the input read tests them, by offset and
/// event.
const BUTTONS: [(u32, u32); 12] = [
    (0x10, 0),
    (0x11, 1),
    (0x12, 2),
    (0x13, 3),
    (0x14, 4),
    (0x15, 5),
    (0x1c, 0xc),
    (0x1d, 0xd),
    (0x16, 6),
    (0x17, 7),
    (0x1e, 0xe),
    (0x1f, 0xf),
];

/// The four triggers in the order tested: its time word, its byte, the
/// resume of its `0x1907bf` call.
const TRIGGERS: [(u32, u32, usize); 4] = [
    (0x36, 0x1b, 2),
    (0x34, 0x1a, 3),
    (0x30, 0x18, 4),
    (0x32, 0x19, 5),
];

fn ask_trigger(at: At, cpu: &mut CpuAbi, mem: &mut Guest, k: usize) -> Outcome {
    let (time, held, step) = TRIGGERS[k];
    cpu.eax = zero(cpu);
    cpu.eax = low16(cpu.eax, word(mem, cpu.esi.wrapping_add(time))?);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = zero(cpu);
    cpu.eax = low8(cpu.eax, byte(mem, cpu.esi.wrapping_add(held))?);
    push(cpu, mem, cpu.eax)?;
    at.call(cpu, mem, 0x19_07bf, step)
}

/// `push [ebp-4]; push [ebp+8]` with the stick at `[ebp-0xc]`.
fn send_stick(at: At, cpu: &mut CpuAbi, mem: &mut Guest, step: usize) -> Outcome {
    push_memory(cpu, mem, local(cpu, -4))?;
    cpu.eax = local(cpu, -0xc);
    push_memory(cpu, mem, local(cpu, 8))?;
    cpu.ecx = cpu.ebx;
    push(cpu, mem, cpu.eax)?;
    at.call(cpu, mem, 0x19_0a3d, step)
}

/// `cmp word [ebp+offset], di`: whether the stick axis is centred.
fn centred(cpu: &mut CpuAbi, mem: &Guest, offset: i32) -> Result<bool, GuestFault> {
    let axis = word(mem, local(cpu, offset))?;
    sub_flags(cpu, axis, cpu.edi, 16);
    Ok(axis == cpu.edi & 0xffff)
}

/// `0x19088e`: both sticks' dead zones into `[ebp-0xc]` and `[ebp-0xa]`.
fn read_stick(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = low16(cpu.eax, word(mem, cpu.esi.wrapping_add(0x40))?);
    cpu.edi = zero(cpu);
    sub_flags(cpu, cpu.eax, cpu.edi, 16);
    if cpu.eax & 0xffff == 0 {
        let y = word(mem, cpu.esi.wrapping_add(0x42))?;
        sub_flags(cpu, y, cpu.edi, 16);
        if y == 0 {
            return Ok(());
        }
        sub_flags(cpu, cpu.eax, cpu.edi, 16);
    }
    for (offset, first) in [(-0xc, true), (-0xa, false)] {
        if !first {
            cpu.eax = low16(cpu.eax, word(mem, cpu.esi.wrapping_add(0x42))?);
        }
        cpu.ecx = cpu.eax as i16 as u32;
        if !first {
            sub_flags(cpu, cpu.eax, cpu.edi, 16);
        }
        let negative = (cpu.eax as i16) < 0;
        cpu.eax = cpu.ecx;
        if negative {
            cpu.eax = neg(cpu, cpu.eax);
        }
        if first {
            cpu.edx = 0x7332;
        }
        cmp(cpu, cpu.eax, cpu.edx);
        set_word(mem, local(cpu, offset), cpu.ecx)?;
        if (cpu.eax as i32) < cpu.edx as i32 {
            set_word(mem, local(cpu, offset), cpu.edi)?;
        }
    }
    Ok(())
}

fn read_input(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0xc)?;
            push_all(cpu, mem, &[cpu.ebx, cpu.esi, cpu.edi])?;
            cpu.ebx = zero(cpu);
        }
        1 => {
            cpu.esi = cpu.eax;
            test32(cpu, cpu.esi);
            if cpu.esi != 0 {
                and_low_word(cpu, mem, local(cpu, -0xc), 0)?;
                cpu.eax = zero(cpu);
                let connected = byte(mem, cpu.esi.wrapping_add(0x10))?;
                sub_flags(cpu, connected, 1, 8);
                cpu.edi = local(cpu, -0xa);
                mem.set_u32(local(cpu, -4), 0x10)?;
                stosw(cpu, mem)?;
                for (offset, event) in BUTTONS {
                    let state = byte(mem, cpu.esi.wrapping_add(offset))?;
                    sub_flags(cpu, state, 1, 8);
                    if state == 1 {
                        push(cpu, mem, event)?;
                        cpu.ecx = cpu.ebx;
                        return at.call(cpu, mem, 0x19_0b65, 8);
                    }
                }
                read_stick(cpu, mem)?;
                if centred(cpu, mem, -0xc)? && centred(cpu, mem, -0xa)? {
                    return ask_trigger(at, cpu, mem, 0);
                }
                return send_stick(at, cpu, mem, 7);
            }
        }
        2..=5 => return trigger_answer(at, cpu, mem),
        6 => set_byte(mem, cpu.esi, 0)?,
        7 => set_byte(mem, cpu.ebx.wrapping_add(0x55_e778), 1)?,
        _ => return input_done(cpu, mem),
    }
    // `0x1909e5` steps to the next controller after a body ran.
    let mut advance = at.step != 0;
    loop {
        if advance {
            cpu.eax = following(cpu, cpu.ebx);
            cpu.ebx = cpu.eax;
            if cpu.eax == u32::MAX {
                return input_done(cpu, mem);
            }
        }
        advance = true;
        cpu.eax = cpu.ebx as i16 as u32;
        let pad = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(PADS))?;
        cmp(cpu, pad, 0);
        if pad != 0 {
            cpu.ecx = cpu.ebx;
            return at.call(cpu, mem, 0x12_49a0, 1);
        }
    }
}

/// `and word ptr [at], value`.
fn and_low_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    let result = word(mem, at)? & value;
    set_word(mem, at, result)?;
    logic_narrow(cpu, result, 16);
    Ok(())
}

fn input_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The continuation of one trigger's `0x1907bf` test.
fn trigger_answer(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let held = test8(cpu, cpu.eax, 0xff);
    if !held {
        if at.step < 5 {
            return ask_trigger(at, cpu, mem, at.step - 1);
        }
        return idle(at, cpu, mem);
    }
    match at.step {
        2 => {
            set_word(mem, local(cpu, -0xc), 1)?;
            set_word(mem, local(cpu, -0xa), cpu.edi)?;
            mem.set_u32(local(cpu, -4), 0xb)?;
        }
        3 => {
            let at_x = local(cpu, -0xc);
            let value = word(mem, at_x)? | 0xffff;
            set_word(mem, at_x, value)?;
            logic_narrow(cpu, value, 16);
            set_word(mem, local(cpu, -0xa), cpu.edi)?;
            mem.set_u32(local(cpu, -4), 0xa)?;
        }
        4 => {
            set_word(mem, local(cpu, -0xa), 1)?;
            mem.set_u32(local(cpu, -4), 8)?;
            set_word(mem, local(cpu, -0xc), cpu.edi)?;
        }
        _ => {
            let at_y = local(cpu, -0xa);
            let value = word(mem, at_y)? | 0xffff;
            set_word(mem, at_y, value)?;
            logic_narrow(cpu, value, 16);
            mem.set_u32(local(cpu, -4), 9)?;
            set_word(mem, local(cpu, -0xc), cpu.edi)?;
        }
    }
    cpu.eax = mem.u32(local(cpu, -0xc))?;
    cpu.ecx = mem.u32(local(cpu, -0xa))?;
    cpu.eax = imul(cpu, cpu.eax, 0x7fff);
    cpu.ecx = imul(cpu, cpu.ecx, 0x7fff);
    sub_flags(cpu, cpu.eax, cpu.edi, 16);
    set_word(mem, local(cpu, -0xc), cpu.eax)?;
    set_word(mem, local(cpu, -0xa), cpu.ecx)?;
    if cpu.eax & 0xffff != cpu.edi & 0xffff {
        return send_stick(at, cpu, mem, 7);
    }
    sub_flags(cpu, cpu.ecx, cpu.edi, 16);
    if cpu.ecx & 0xffff != cpu.edi & 0xffff {
        return send_stick(at, cpu, mem, 7);
    }
    idle(at, cpu, mem)
}

/// `0x1909ac`: a centred stick is reported once.
fn idle(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = cpu.ebx.wrapping_add(0x55_e778);
    let moved = byte(mem, cpu.esi)?;
    sub_flags(cpu, moved, 0, 8);
    if moved != 0 {
        return send_stick(at, cpu, mem, 6);
    }
    cpu.eax = following(cpu, cpu.ebx);
    cpu.ebx = cpu.eax;
    while cpu.eax != u32::MAX {
        cpu.eax = cpu.ebx as i16 as u32;
        let pad = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(PADS))?;
        cmp(cpu, pad, 0);
        if pad != 0 {
            cpu.ecx = cpu.ebx;
            return at.call(cpu, mem, 0x12_49a0, 1);
        }
        cpu.eax = following(cpu, cpu.ebx);
        cpu.ebx = cpu.eax;
    }
    input_done(cpu, mem)
}

/// `test ax, ax; movsx eax, ax; jge; neg eax; cmp eax, edx`, and whether the
/// magnitude reaches the dead zone in EDX.
fn pushed(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_narrow(cpu, value, 16);
    cpu.eax = value as i16 as u32;
    if (value as i16) < 0 {
        cpu.eax = neg(cpu, cpu.eax);
    }
    cmp(cpu, cpu.eax, cpu.edx);
    cpu.eax as i32 >= cpu.edx as i32
}

/// The direction kind of a signed axis: `2 * sign`, then the set test.
fn direction(cpu: &mut CpuAbi, axis: u32) {
    cpu.eax = zero(cpu);
    logic_narrow(cpu, axis, 16);
    if axis & 0xffff != 0 {
        cpu.eax = low8(cpu.eax, u32::from(axis & 0x8000 == 0));
        cpu.eax = cpu.eax.wrapping_add(cpu.eax).wrapping_sub(1);
    }
    cpu.ecx = zero(cpu);
    test32(cpu, cpu.eax);
}

fn stick_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem, 0x10)?;
        cpu.eax = mem.u32(local(cpu, 8))?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = low16(cpu.ebx, word(mem, cpu.eax)?);
        logic_narrow(cpu, cpu.ebx, 16);
        push(cpu, mem, cpu.esi)?;
        let mut still = cpu.ebx & 0xffff == 0;
        if still {
            let y = word(mem, cpu.eax.wrapping_add(2))?;
            sub_flags(cpu, y, cpu.ebx, 16);
            still = y == cpu.ebx & 0xffff;
        }
        if still {
            cpu.esi = cpu.ecx;
            cpu.esi = shl(cpu, cpu.esi, 2);
            and_word(cpu, mem, cpu.esi.wrapping_add(0x55_e768), 0)?;
            return stick_stored(cpu, mem);
        }
        logic_narrow(cpu, cpu.ebx, 16);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ebx as i16 as u32;
        cpu.eax = cpu.edi;
        if (cpu.ebx as i16) < 0 {
            cpu.eax = neg(cpu, cpu.eax);
        }
        cpu.edx = 0x7332;
        cmp(cpu, cpu.eax, cpu.edx);
        // Whether an axis newly left the dead zone.
        let mut fresh = false;
        if cpu.eax as i32 >= cpu.edx as i32 {
            cpu.esi = cpu.ecx;
            cpu.esi = shl(cpu, cpu.esi, 2);
            cpu.eax = low16(cpu.eax, word(mem, cpu.esi.wrapping_add(0x55_e758))?);
            fresh = !pushed(cpu, cpu.eax);
        }
        if !fresh {
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.eax = low16(cpu.eax, word(mem, cpu.eax.wrapping_add(2))?);
            if pushed(cpu, cpu.eax) {
                cpu.esi = cpu.ecx;
                cpu.esi = shl(cpu, cpu.esi, 2);
                cpu.eax = low16(cpu.eax, word(mem, cpu.esi.wrapping_add(0x55_e75a))?);
                fresh = !pushed(cpu, cpu.eax);
            }
        }
        if !fresh {
            cpu.eax = mem.u32(local(cpu, 0xc))?;
            cpu.esi = cpu.ecx;
            cpu.esi = shl(cpu, cpu.esi, 2);
            let since = mem.u32(cpu.esi.wrapping_add(0x55_e768))?;
            sub_flags(cpu, cpu.eax, since, 32);
            cpu.eax = cpu.eax.wrapping_sub(since);
            cmp(cpu, cpu.eax, 0xfa);
            if cpu.eax < 0xfa {
                cpu.edi = pop(cpu, mem)?;
                return stick_stored(cpu, mem);
            }
        }
        cpu.eax = mem.u32(local(cpu, 0x10))?;
        let at_mask = local(cpu, -4);
        let mask = word(mem, at_mask)? | 0xffff;
        set_word(mem, at_mask, mask)?;
        logic_narrow(cpu, mask, 16);
        logic_narrow(cpu, cpu.ebx, 16);
        mem.set_u32(local(cpu, -0xc), cpu.ecx)?;
        mem.set_u32(local(cpu, -8), cpu.eax)?;
        if (cpu.ebx as i16) < 0 {
            cpu.edi = neg(cpu, cpu.edi);
        }
        cpu.eax = cpu.edi;
        cmp(cpu, cpu.eax, cpu.edx);
        if cpu.eax as i32 >= cpu.edx as i32 {
            direction(cpu, cpu.ebx);
            if cpu.eax as i32 > 0 {
                cpu.ecx = low8(cpu.ecx, 1);
            }
            cpu.ecx = cpu.ecx.wrapping_add(cpu.ecx).wrapping_add(2);
        } else {
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.ecx = low16(cpu.ecx, word(mem, cpu.eax.wrapping_add(2))?);
            logic_narrow(cpu, cpu.ecx, 16);
            cpu.eax = cpu.ecx as i16 as u32;
            if (cpu.ecx as i16) < 0 {
                cpu.eax = neg(cpu, cpu.eax);
            }
            cmp(cpu, cpu.eax, cpu.edx);
            if (cpu.eax as i32) < cpu.edx as i32 {
                cpu.edi = pop(cpu, mem)?;
                return stick_stored(cpu, mem);
            }
            let y = cpu.ecx;
            direction(cpu, y);
            if cpu.eax as i32 <= 0 {
                cpu.ecx = low8(cpu.ecx, 1);
            }
            cpu.ecx = cpu.ecx.wrapping_add(cpu.ecx).wrapping_add(1);
        }
        cpu.eax = local(cpu, -0x10);
        mem.set_u32(local(cpu, -0x10), cpu.ecx)?;
        return at.call(cpu, mem, 0x14_7dbe, 1);
    }
    cpu.eax = mem.u32(local(cpu, 0xc))?;
    mem.set_u32(cpu.esi.wrapping_add(0x55_e768), cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    stick_stored(cpu, mem)
}

/// `0x190b54`: keeps the stick for the next read.
fn stick_stored(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, 8))?;
    cpu.eax = mem.u32(cpu.eax)?;
    mem.set_u32(cpu.esi.wrapping_add(0x55_e758), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn button_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        leave(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    frame(cpu, mem, 0x10)?;
    push(cpu, mem, 5)?;
    cpu.eax = pop(cpu, mem)?;
    mem.set_u32(local(cpu, -0xc), cpu.ecx)?;
    cpu.ecx = byte(mem, local(cpu, 8))?;
    mem.set_u32(local(cpu, -0x10), cpu.eax)?;
    let target = mem.u32(cpu.ecx.wrapping_mul(4).wrapping_add(0x19_0bf4))?;
    let id = match target {
        0x19_0b7f => {
            and_word(cpu, mem, local(cpu, -8), 0)?;
            None
        }
        0x19_0b85 => Some(1),
        0x19_0b8e => Some(2),
        0x19_0b97 => Some(3),
        0x19_0ba0 => Some(4),
        0x19_0ba9 => Some(cpu.eax),
        0x19_0bae => Some(6),
        0x19_0bb7 => Some(7),
        0x19_0bc0 => Some(0xc),
        0x19_0bc9 => Some(0xd),
        0x19_0bd2 => Some(0xe),
        0x19_0bdb => Some(0xf),
        _ => return Ok(TransferAbi::jump(target)),
    };
    if let Some(id) = id {
        mem.set_u32(local(cpu, -8), id)?;
    }
    cpu.eax = local(cpu, -0x10);
    set_word(mem, local(cpu, -4), 0xff)?;
    at.call(cpu, mem, 0x14_7dbe, 1)
}

/// `lea esi, [ebx+offset]; mov edi, [esi]`: whether a task is held there.
fn task_at(cpu: &mut CpuAbi, mem: &Guest, offset: u32) -> Result<bool, GuestFault> {
    cpu.esi = cpu.ebx.wrapping_add(offset);
    cpu.edi = mem.u32(cpu.esi)?;
    cmp(cpu, cpu.edi, u32::MAX);
    Ok(cpu.edi != u32::MAX)
}

fn release_tasks(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            cpu.ebx = record(cpu, cpu.ebx);
            if cpu.ebx == 0 {
                cpu.ebx = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
            if task_at(cpu, mem, 0xc14)? {
                return at.call(cpu, mem, 0x6_b640, 1);
            }
        }
        _ => or_word(cpu, mem, cpu.esi, u32::MAX)?,
    }
    if at.step < 2 && task_at(cpu, mem, 0xc18)? {
        return at.call(cpu, mem, 0x6_b640, 2);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The dirty-profile loops' test of record ESI: signed in with a change to
/// save.
fn dirty(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = cpu.esi;
    cpu.eax = imul(cpu, cpu.eax, STRIDE);
    add_flags(cpu, cpu.eax, BASE);
    cpu.eax = cpu.eax.wrapping_add(BASE);
    cpu.ecx = mem.u32(cpu.eax)?;
    Ok(test8(cpu, cpu.ecx, 0x10) && test8(cpu, cpu.ecx, 0x40))
}

/// Runs the loop from record ESI until it saves one or runs out.
fn save_dirty(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = zero(cpu);
        }
        1 => {
            cpu.eax = cpu.esi;
            return at.call(cpu, mem, 0x19_0262, 2);
        }
        _ => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
        }
    }
    if dirty(cpu, mem)? {
        cpu.edx = cpu.eax.wrapping_add(0x18);
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1f8))?;
        return at.call(cpu, mem, 0x1a_0660, 1);
    }
    cpu.eax = cpu.esi;
    at.call(cpu, mem, 0x19_0262, 2)
}

fn write_dirty(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = zero(cpu);
        }
        1 => {
            cpu.eax = cpu.esi;
            return at.call(cpu, mem, 0x19_0262, 2);
        }
        _ => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
        }
    }
    if dirty(cpu, mem)? {
        push_memory(cpu, mem, cpu.esp.wrapping_add(8))?;
        cpu.ecx = cpu.eax.wrapping_add(0x18);
        push(cpu, mem, cpu.ecx)?;
        push_memory(cpu, mem, cpu.eax.wrapping_add(0x1f8))?;
        push(cpu, mem, cpu.esi)?;
        return at.call(cpu, mem, 0x21_53dd, 1);
    }
    cpu.eax = cpu.esi;
    at.call(cpu, mem, 0x19_0262, 2)
}

/// `test edi, edi; cmovne eax, edi` for the live account at EDI.
fn account(cpu: &mut CpuAbi) {
    cpu.eax = zero(cpu);
    test32(cpu, cpu.edi);
    if cpu.edi != 0 {
        cpu.eax = cpu.edi;
    }
}

/// `mov eax, 0x43e5e1; je; lea eax, [edi+0xc]; push eax`.
fn push_gamertag(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    test32(cpu, cpu.edi);
    cpu.eax = 0x43_e5e1;
    if cpu.edi != 0 {
        cpu.eax = cpu.edi.wrapping_add(0xc);
    }
    push(cpu, mem, cpu.eax)
}

/// `push 0x20; lea edi, [ebx+0xc1c]; pop esi`.
fn name_buffer(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, 0x20)?;
    cpu.edi = cpu.ebx.wrapping_add(0xc1c);
    cpu.esi = pop(cpu, mem)?;
    Ok(())
}

fn refresh(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(local(cpu, 8))?;
    at.call(cpu, mem, 0x18_fe9e, 5)
}

fn display_name(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0x204)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(local(cpu, 8))?;
            cpu.ebx = imul(cpu, cpu.ebx, STRIDE);
            cpu.ebx = cpu.ebx.wrapping_add(BASE);
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.eax;
            cpu.ecx = shr(cpu, cpu.ecx, 5);
            let live = test8(cpu, cpu.ecx, 1);
            push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
            if live {
                cpu.edi = cpu.ebx.wrapping_add(0x470);
                account(cpu);
                if test8(cpu, byte(mem, cpu.eax.wrapping_add(8))?, 3) {
                    account(cpu);
                    cpu.eax = byte(mem, cpu.eax.wrapping_add(8))? as u8 as i8 as u32;
                    and_low_word(cpu, mem, local(cpu, -0x204), 0)?;
                    cpu.eax &= 3;
                    logic_flags(cpu, cpu.eax);
                    mem.set_u32(local(cpu, -4), cpu.eax)?;
                    cpu.esi = local(cpu, -0x204);
                    cpu.eax = 0x2d00_0231;
                    return at.call(cpu, mem, 0x23_620d, 1);
                }
                push_gamertag(cpu, mem)?;
                push(cpu, mem, 0x45_3d20)?;
                name_buffer(cpu, mem)?;
                return at.call(cpu, mem, 0x13_fb70, 3);
            }
            cpu.eax = shr(cpu, cpu.eax, 4);
            if test8(cpu, cpu.eax, 1) {
                push(cpu, mem, 0x20)?;
                cpu.ecx = cpu.ebx.wrapping_add(0x20);
                cpu.edi = cpu.ebx.wrapping_add(0xc1c);
                cpu.esi = pop(cpu, mem)?;
                return at.call(cpu, mem, 0x13_fac0, 4);
            }
            and_low_word(cpu, mem, cpu.ebx.wrapping_add(0xc1c), 0)?;
            refresh(at, cpu, mem)
        }
        1 => {
            push_gamertag(cpu, mem)?;
            cpu.eax = word(mem, local(cpu, -4))? as u16 as i16 as u32;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x204);
            push(cpu, mem, cpu.eax)?;
            name_buffer(cpu, mem)?;
            at.call(cpu, mem, 0x13_fb70, 2)
        }
        2 => {
            add_flags(cpu, cpu.esp, 0xc);
            cpu.esp = cpu.esp.wrapping_add(0xc);
            refresh(at, cpu, mem)
        }
        3 => {
            cpu.ecx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            refresh(at, cpu, mem)
        }
        4 => refresh(at, cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn voice_state(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0)?;
            push_all(cpu, mem, &[cpu.ecx, cpu.ebx])?;
            cpu.ebx = mem.u32(local(cpu, 8))?;
            cpu.eax = cpu.ebx;
            at.call(cpu, mem, 0x19_00a5, 1)
        }
        1 => {
            if test8(cpu, cpu.eax, 0xff) {
                return voice_done(cpu, mem);
            }
            at.call(cpu, mem, 0x6_c7e0, 2)
        }
        2 => {
            if !test8(cpu, cpu.eax, 0xff) {
                return voice_done(cpu, mem);
            }
            cpu.ebx = imul(cpu, cpu.ebx, STRIDE);
            push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
            add_flags(cpu, cpu.ebx, BASE);
            cpu.ebx = cpu.ebx.wrapping_add(BASE);
            at.call(cpu, mem, 0x6_4cf0, 3)
        }
        3 => {
            cpu.ecx = zero(cpu);
            let muted = byte(mem, cpu.ebx.wrapping_add(0x168))?;
            sub_flags(cpu, muted, cpu.ecx, 8);
            cpu.ecx = low8(cpu.ecx, u32::from(muted == 0));
            test32(cpu, cpu.eax);
            mem.set_u32(local(cpu, -4), cpu.ecx)?;
            if cpu.eax == 0 {
                let known = byte(mem, cpu.ebx.wrapping_add(0xc64))?;
                sub_flags(cpu, known, cpu.eax, 8);
                if known != cpu.eax & 0xff {
                    cpu.edi = cpu.ebx.wrapping_add(0xc66);
                    stosd(cpu, mem)?;
                    stosd(cpu, mem)?;
                    set_byte(mem, cpu.ebx.wrapping_add(0xc64), 0)?;
                    set_byte(mem, cpu.ebx.wrapping_add(0xc65), 1)?;
                }
                return voice_flags(at, cpu, mem);
            }
            let known = byte(mem, cpu.ebx.wrapping_add(0xc64))?;
            sub_flags(cpu, known, 0, 8);
            let mut same = false;
            if known != 0 {
                push(cpu, mem, 2)?;
                cpu.ecx = pop(cpu, mem)?;
                cpu.edi = cpu.eax;
                cpu.esi = cpu.ebx.wrapping_add(0xc66);
                cpu.edx = zero(cpu);
                same = repe_cmpsd(cpu, mem)?;
            }
            if !same {
                set_byte(mem, cpu.ebx.wrapping_add(0xc64), 1)?;
                cpu.ecx = mem.u32(cpu.eax)?;
                mem.set_u32(cpu.ebx.wrapping_add(0xc66), cpu.ecx)?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                mem.set_u32(cpu.ebx.wrapping_add(0xc6a), cpu.eax)?;
                set_byte(mem, cpu.ebx.wrapping_add(0xc65), 1)?;
            }
            if test8(cpu, byte(mem, cpu.ebx.wrapping_add(0xc5f))?, 0xc0) {
                or_word(cpu, mem, local(cpu, -4), 2)?;
            }
            at.call(cpu, mem, 0x19_a015, 4)
        }
        4 => {
            if test8(cpu, cpu.eax, 0xff) {
                or_word(cpu, mem, local(cpu, -4), 0x10)?;
            }
            voice_flags(at, cpu, mem)
        }
        5 => {
            let talking = test8(cpu, cpu.eax, 0xff);
            cpu.ecx = mem.u32(local(cpu, -4))?;
            if talking {
                cpu.ecx |= 8;
                logic_flags(cpu, cpu.ecx);
            }
            cpu.eax = cpu.ebx.wrapping_add(0xc60);
            let flags = mem.u32(cpu.eax)?;
            cmp(cpu, flags, cpu.ecx);
            if flags != cpu.ecx {
                mem.set_u32(cpu.eax, cpu.ecx)?;
                set_byte(mem, cpu.ebx.wrapping_add(0xc65), 1)?;
            }
            let dirty = byte(mem, cpu.ebx.wrapping_add(0xc65))?;
            sub_flags(cpu, dirty, 0, 8);
            if dirty != 0 {
                push_memory(cpu, mem, cpu.eax)?;
                cpu.eax = cpu.ebx.wrapping_add(0xc5c);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = low8(cpu.eax, byte(mem, cpu.ebx.wrapping_add(0xc64))?);
                push_memory(cpu, mem, local(cpu, 8))?;
                sub_flags(cpu, 0, cpu.eax, 8);
                cpu.eax = low8(cpu.eax, cpu.eax.wrapping_neg());
                cpu.ecx = cpu.ebx.wrapping_add(0xc66);
                cpu.eax = borrow(cpu);
                cpu.eax &= cpu.ecx;
                logic_flags(cpu, cpu.eax);
                cpu.esi = cpu.eax;
                return at.call(cpu, mem, 0x6_d040, 6);
            }
            voice_restore(cpu, mem)
        }
        _ => {
            set_byte(mem, cpu.ebx.wrapping_add(0xc65), 0)?;
            voice_restore(cpu, mem)
        }
    }
}

/// `0x191057`.
fn voice_flags(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, 8))?;
    at.call(cpu, mem, 0x5_36b0, 5)
}

fn voice_restore(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    voice_done(cpu, mem)
}

fn voice_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Whether controller ESI is still wanted by the dialog: its pad is present.
fn pad_present(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = cpu.esi as i16 as u32;
    let pad = mem.u32(cpu.eax.wrapping_mul(4).wrapping_add(PADS))?;
    cmp(cpu, pad, 0);
    Ok(pad != 0)
}

fn controllers_returned(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut answered = None;
    if at.step == 0 {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = zero(cpu);
        push(cpu, mem, cpu.esi)?;
        cpu.ebx = inc(cpu, cpu.ebx);
        cpu.esi = zero(cpu);
    } else {
        answered = Some(test8(cpu, cpu.eax, 0xff));
    }
    let mut all = true;
    loop {
        let wanted = match answered.take() {
            Some(wanted) => wanted,
            None => {
                cpu.eax = cpu.esi;
                cpu.eax = imul(cpu, cpu.eax, STRIDE);
                cpu.eax = mem.u32(cpu.eax.wrapping_add(BASE))?;
                cpu.eax = shr(cpu, cpu.eax, 4);
                if !test8(cpu, cpu.ebx, cpu.eax) {
                    push(cpu, mem, cpu.esi)?;
                    return at.call(cpu, mem, 0x14_8f36, 1);
                }
                true
            }
        };
        if wanted && !pad_present(cpu, mem)? {
            logic_narrow(cpu, 0, 8);
            cpu.ebx = low8(cpu.ebx, 0);
            all = false;
            break;
        }
        cpu.eax = following(cpu, cpu.esi);
        cpu.esi = cpu.eax;
        if cpu.eax == u32::MAX {
            break;
        }
    }
    if all {
        cpu.eax = mem.u32(0x4e_6948)?;
        let mode = mem.u32(cpu.eax.wrapping_add(8))?;
        cmp(cpu, mode, cpu.ebx);
        if mode == cpu.ebx {
            cpu.eax = mem.u32(0x51_0c54)?;
            set_byte(mem, cpu.eax.wrapping_add(1), 0)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ebx);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn controllers_missing(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut answered = None;
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, 8)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = zero(cpu);
        }
        1 => answered = Some(test8(cpu, cpu.eax, 0xff)),
        2 => {
            cpu.eax = zero(cpu);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = cpu.esi;
            cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
            cpu.ecx = cpu.ebx;
            push(cpu, mem, cpu.eax)?;
            return at.call(cpu, mem, 0x22_ee92, 3);
        }
        _ => {}
    }
    let mut stepping = at.step == 3;
    loop {
        if !stepping {
            let wanted = match answered.take() {
                Some(wanted) => wanted,
                None => {
                    cpu.eax = cpu.esi;
                    cpu.eax = imul(cpu, cpu.eax, STRIDE);
                    add_flags(cpu, cpu.eax, BASE);
                    cpu.eax = cpu.eax.wrapping_add(BASE);
                    cpu.eax = mem.u32(cpu.eax)?;
                    cpu.eax = shr(cpu, cpu.eax, 4);
                    if !test8(cpu, cpu.eax, 1) {
                        push(cpu, mem, cpu.esi)?;
                        return at.call(cpu, mem, 0x14_8f36, 1);
                    }
                    true
                }
            };
            if wanted && !pad_present(cpu, mem)? {
                cpu.eax = cpu.esi;
                dialog_id(cpu);
                let id = match cpu.esi {
                    0 => 0x1c,
                    1 => 0x1d,
                    2 => 0x1e,
                    _ => 0x1f,
                };
                push(cpu, mem, id)?;
                cpu.eax = pop(cpu, mem)?;
                push(cpu, mem, 0)?;
                return at.call(cpu, mem, 0x19_b72a, 2);
            }
        }
        stepping = false;
        cpu.eax = following(cpu, cpu.esi);
        cpu.esi = cpu.eax;
        if cpu.eax == u32::MAX {
            break;
        }
    }
    cpu.eax = mem.u32(0x4e_6948)?;
    let mode = mem.u32(cpu.eax.wrapping_add(8))?;
    cmp(cpu, mode, 1);
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    if mode == 1 {
        cpu.eax = mem.u32(0x51_0c54)?;
        set_byte(mem, cpu.eax.wrapping_add(1), 1)?;
    }
    cpu.eax = low8(cpu.eax, 0);
    logic_narrow(cpu, 0, 8);
    mem.ret(cpu, 8)
}

fn mark_removed(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let wanted = if at.step == 0 {
        cpu.eax = cpu.esi;
        cpu.eax = imul(cpu, cpu.eax, STRIDE);
        cpu.eax = mem.u32(cpu.eax.wrapping_add(BASE))?;
        cpu.eax = shr(cpu, cpu.eax, 4);
        if !test8(cpu, cpu.eax, 1) {
            push(cpu, mem, cpu.esi)?;
            return at.call(cpu, mem, 0x14_8f36, 1);
        }
        true
    } else {
        test8(cpu, cpu.eax, 0xff)
    };
    set_byte(mem, cpu.esi.wrapping_add(0x55_1ae0), u32::from(wanted))?;
    mem.ret(cpu, 0)
}

/// The two "leave Live to play" answers, which differ in the callback.
fn leave_live(at: At, cpu: &mut CpuAbi, mem: &mut Guest, then: u32) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem, 0x20)?;
            at.call(cpu, mem, 0x6_cb60, 1)
        }
        1 => at.call(cpu, mem, 0x18_f911, 2),
        2 => {
            logic_narrow(cpu, cpu.eax, 16);
            if cpu.eax as i16 <= 0 {
                push(cpu, mem, 0)?;
                return at.call(cpu, mem, 0x14_83c3, 6);
            }
            and_word(cpu, mem, local(cpu, -0x14), 0)?;
            push_all(cpu, mem, &[then, 4, 5])?;
            at.call(cpu, mem, 0x19_01fc, 3)
        }
        3 => {
            cpu.edx = zero(cpu);
            cpu.ecx = local(cpu, -0x20);
            push(cpu, mem, cpu.eax)?;
            logic_narrow(cpu, 0, 16);
            cpu.eax = low16(cpu.eax, 0);
            at.call(cpu, mem, 0x14_9f49, 4)
        }
        4 => {
            cpu.eax = cpu.ecx;
            push(cpu, mem, cpu.eax)?;
            let callback = mem.u32(local(cpu, -4))?;
            at.call(cpu, mem, callback, 5)
        }
        _ => {
            cpu.eax = low8(cpu.eax, 1);
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn split_screen_from_menu(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    leave_live(at, cpu, mem, 0x25_240c)
}

fn system_link_from_menu(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    leave_live(at, cpu, mem, 0x25_2433)
}

/// `push 0; call 0x18f1c0`, the way back to the main menu.
fn request_menu(at: At, cpu: &mut CpuAbi, mem: &mut Guest, step: usize) -> Outcome {
    push(cpu, mem, 0)?;
    at.call(cpu, mem, 0x18_f1c0, step)
}

fn return_to_menu(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        return request_menu(at, cpu, mem, 1);
    }
    cpu.eax = low8(cpu.eax, 1);
    mem.ret(cpu, 4)
}

fn launch_returned(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, 0x14_8823, 1),
        1 => request_menu(at, cpu, mem, 2),
        _ => mem.ret(cpu, 0),
    }
}

fn logon_failed(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, 0x19_06b4, 1),
        1 => request_menu(at, cpu, mem, 2),
        _ => {
            cpu.eax = low8(cpu.eax, 1);
            mem.ret(cpu, 4)
        }
    }
}

/// Runs the body holding `pc`, its entry or one of its continuations.
fn run(site: &'static Site, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let step = site
        .resumes
        .iter()
        .position(|&r| r == pc)
        .map_or(0, |i| i + 1);
    (site.run)(At { site, step }, cpu, mem)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown controller method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate controller method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected controller method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(site, entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(site, pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
