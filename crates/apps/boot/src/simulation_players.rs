//! The simulation's players and engine state: the player collection and its
//! updates, local input, and the replicated engine globals, engine player,
//! statborg and game events. Each leaves retail's registers and stack writes,
//! and the status flags as they stand at every call, jump and return. The
//! engine's callbacks go through its vtable as they stand.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::events::{GuestException, ShimEvent};
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:simulation_players";
pub(crate) const NAME: &str = "Simulation players";

// Globals.
const PLAYERS: u32 = 0x4e_8c24;
const ENGINE: u32 = 0x4e_9ae8;
const GAME_TIME: u32 = 0x51_0c54;
/// The netgame objects by the engine's variant.
const NETGAMES: u32 = 0x55_e4d0;
/// The jump table of [`apply_update`], by update type.
const UPDATE_KINDS: u32 = 0x08_4e78;

const INITIALIZE: u32 = 0x08_4750;
const LOCAL_INPUT: u32 = 0x08_47d0;
const CLEAR_COLLECTION: u32 = 0x08_4a90;
const BUILD_COLLECTION: u32 = 0x08_4ad0;
const IN_GAME_MASK: u32 = 0x08_4be0;
const APPLY_UPDATE: u32 = 0x08_4c90;
const GENERATE_SWAP: u32 = 0x08_4e90;

const CREATION_DATA: u32 = 0x09_ad80;
const ENCODE_CREATION: u32 = 0x09_ae30;
const DECODE_CREATION: u32 = 0x09_ae80;
const CREATE_PLAYER: u32 = 0x09_aeb0;
const DELETE_PLAYER: u32 = 0x09_af00;
const PLAYER_BASELINE: u32 = 0x09_afb0;
const PLAYER_STATE: u32 = 0x09_aff0;
const ROTATE_PLAYER: u32 = 0x09_b0a0;
const UPDATE_PLAYER: u32 = 0x09_b180;

const STATBORG_BITS: u32 = 0x09_b9d0;
const CREATE_STATBORG: u32 = 0x09_ba90;
const DELETE_STATBORG: u32 = 0x09_bad0;
const ROTATE_STATBORG: u32 = 0x09_bb10;
const STATBORG_BASELINE: u32 = 0x09_bb50;
const STATBORG_STATE: u32 = 0x09_bb70;
const UPDATE_STATBORG: u32 = 0x09_bbb0;
const ENCODE_STATBORG: u32 = 0x09_bbf0;
const DECODE_STATBORG: u32 = 0x09_bd40;

const GLOBALS_BASELINE: u32 = 0x0a_45e0;
const GLOBALS_STATE: u32 = 0x0a_4650;
const ROTATE_GLOBALS: u32 = 0x0a_46c0;
const UPDATE_GLOBALS: u32 = 0x0a_4730;
const PROMOTE_GLOBALS: u32 = 0x0a_47a0;
const CREATE_GLOBALS: u32 = 0x0a_4880;
const DELETE_GLOBALS: u32 = 0x0a_4910;
const GLOBALS_BITS: u32 = 0x0a_4950;
const DESCRIBE_GLOBALS: u32 = 0x0a_49b0;
const EVENT_SENDABLE: u32 = 0x0a_50d0;
const EVENT_BITS: u32 = 0x0a_5140;
const DESCRIBE_EVENT: u32 = 0x0a_51f0;
const DECODE_EVENT: u32 = 0x0a_5570;
const APPLY_EVENT: u32 = 0x0a_5650;
const DESCRIBE_REQUEST: u32 = 0x0a_5780;
const ENCODE_PAIR: u32 = 0x0a_57a0;
const DECODE_PAIR: u32 = 0x0a_5820;
const APPLY_BOOT: u32 = 0x0a_5850;

// Retail functions the methods call that are not above.
const CLEAR_ACTION: u32 = 0x14_d040;
const ENCODE_ACTION: u32 = 0x08_6f90;
const BEGIN_READING: u32 = 0x19_47a0;
const DECODE_ACTION: u32 = 0x08_74c0;
const ITERATOR_NEXT: u32 = 0x06_9470;
const MOTION_DATA: u32 = 0x08_23d0;
const PREDICTION: u32 = 0x08_28b0;
const SEND_PREDICTION: u32 = 0x08_b830;
const STRNCPY: u32 = 0x32_03e0;
const CSNZPRINTF: u32 = 0x11_c9c0;
const WRITE_VALUE: u32 = 0x19_5720;
const READ_VALUE: u32 = 0x19_59c0;
const READ_BIT: u32 = 0x19_57d0;
const PRINT: u32 = 0x0b_66f0;
const BEGIN_COMPONENT: u32 = 0x0b_56e0;
const END_COMPONENT: u32 = 0x0b_5760;
const HANDLE_EVENT: u32 = 0x19_eb30;
const BOOT_PLAYER: u32 = 0x16_2d00;
const BUILD_STATBORG: u32 = 0x1e_98e0;
const APPLY_STATBORG: u32 = 0x1e_9ad0;

const NONE: u32 = u32::MAX;
const STATUS: u32 = 0x8d5;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The offsets after its calls.
    resumes: &'static [u32],
    /// Runs from `pc`, the entry or a resume, to the next call or exit.
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

const fn method(
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(INITIALIZE, 113, 0x6b7c_cc56_9df9_b5c5, &[0x08_47be], initialize),
    method(LOCAL_INPUT, 435, 0xef01_75db_85da_c3d6,
        &[0x08_4846, 0x08_4882, 0x08_488e, 0x08_48ce, 0x08_4928, 0x08_4934, 0x08_4976],
        local_input),
    method(CLEAR_COLLECTION, 53, 0xd28d_89cd_aa0c_05a3, &[], clear_collection),
    method(BUILD_COLLECTION, 272, 0x1ab7_da6d_d93d_231f, &[], build_collection),
    method(IN_GAME_MASK, 165, 0x6aa2_617a_0dce_82da, &[], in_game_mask),
    method(APPLY_UPDATE, 485, 0xed35_58b1_bafa_6f67, &[], apply_update),
    method(GENERATE_SWAP, 156, 0xd628_4d90_f670_edf1, &[], generate_swap),
    method(CREATION_DATA, 176, 0xc1f7_fbd8_6898_1f14, &[], creation_data),
    method(ENCODE_CREATION, 72, 0xac26_aa4c_e53a_e202,
        &[0x09_ae5a, 0x09_ae6e], encode_creation),
    method(DECODE_CREATION, 41, 0x1761_34b9_4913_2418, &[0x09_ae8c], decode_creation),
    method(CREATE_PLAYER, 72, 0xb34c_ff9d_b2e8_22c0, &[], create_player),
    method(DELETE_PLAYER, 176, 0x4de4_8f31_ad6b_09dd, &[], delete_player),
    method(PLAYER_BASELINE, 49, 0x3229_a924_c3cb_9311, &[0x09_afdc], player_baseline),
    method(PLAYER_STATE, 171, 0x3910_a779_a188_a414, &[0x09_b093], player_state),
    method(ROTATE_PLAYER, 223, 0x7db9_e3d7_6de4_000e, &[], rotate_player),
    method(UPDATE_PLAYER, 181, 0x0b32_02dd_5567_584d, &[0x09_b227], update_player),
    method(STATBORG_BITS, 89, 0xdfee_5d93_66fb_8497, &[], statborg_bits),
    method(CREATE_STATBORG, 51, 0x0b5f_5303_7dca_0044, &[], create_statborg),
    method(DELETE_STATBORG, 57, 0x0028_b144_7a49_e63b, &[], delete_statborg),
    method(ROTATE_STATBORG, 57, 0xa62c_7bb6_1ae2_3760, &[], rotate_statborg),
    method(STATBORG_BASELINE, 20, 0x38c4_91be_d2b4_dc9d, &[], statborg_baseline),
    method(STATBORG_STATE, 54, 0x9191_975e_4290_920b, &[0x09_bba1], statborg_state),
    method(UPDATE_STATBORG, 64, 0x3cdd_080f_6c62_6b35, &[0x09_bbe3], update_statborg),
    method(ENCODE_STATBORG, 336, 0xb208_b1eb_9419_4c2f, &[0x09_bc80, 0x09_bca4, 0x09_bcb3, 0x09_bce5,
        0x09_bd06, 0x09_bd15], encode_statborg),
    method(DECODE_STATBORG, 345, 0xcb30_67a7_1a78_d117,
        &[0x09_bda9, 0x09_be47], decode_statborg),
    method(GLOBALS_BASELINE, 105, 0xfc64_09eb_33da_770d,
        &[0x0a_4608, 0x0a_4610, 0x0a_4639], globals_baseline),
    method(GLOBALS_STATE, 110, 0x094c_74bb_7fb6_2103,
        &[0x0a_4678, 0x0a_4680, 0x0a_46ae], globals_state),
    method(ROTATE_GLOBALS, 106, 0x1b43_c738_935d_5153,
        &[0x0a_46e5, 0x0a_46ed], rotate_globals),
    method(UPDATE_GLOBALS, 108, 0x9c84_c6b7_091a_b1ba,
        &[0x0a_4758, 0x0a_4760, 0x0a_478e], update_globals),
    method(PROMOTE_GLOBALS, 82, 0x0a46_c79e_c1cf_8293,
        &[0x0a_47c8, 0x0a_47d0], promote_globals),
    method(CREATE_GLOBALS, 140, 0xfae4_9650_34b5_bda4,
        &[0x0a_48af, 0x0a_48fc], create_globals),
    method(DELETE_GLOBALS, 57, 0x90ee_30d7_6c6f_5eeb, &[], delete_globals),
    method(GLOBALS_BITS, 88, 0xa05c_01f4_c64b_c9d0, &[], globals_bits),
    method(DESCRIBE_GLOBALS, 248, 0x8977_78f7_258a_fd70,
        &[0x0a_49c4, 0x0a_49fe, 0x0a_4a32, 0x0a_4a66, 0x0a_4a9e], describe_globals),
    method(EVENT_SENDABLE, 103, 0xf0f8_5ee5_2aea_085e, &[], event_sendable),
    method(EVENT_BITS, 147, 0x3ddd_6db7_690a_5cb1, &[], event_bits),
    method(DESCRIBE_EVENT, 28, 0x53a2_49d9_1fec_1469, &[0x0a_5204], describe_event),
    method(DECODE_EVENT, 220, 0x0f56_3adf_60ff_cf9a,
        &[0x0a_557e, 0x0a_558b, 0x0a_5599, 0x0a_55a4, 0x0a_55af, 0x0a_55ba, 0x0a_55c5,
          0x0a_55d0, 0x0a_55db, 0x0a_55e6, 0x0a_55f1, 0x0a_55fc, 0x0a_5609, 0x0a_5619,
          0x0a_5624, 0x0a_5633], decode_event),
    method(APPLY_EVENT, 221, 0x2373_a811_ff0e_7f29, &[0x0a_5715], apply_event),
    method(DESCRIBE_REQUEST, 28, 0x4794_7c8c_8ea8_4eca, &[0x0a_5794], describe_request),
    method(ENCODE_PAIR, 125, 0x4a02_1eb1_2381_e5b9,
        &[0x0a_57cf, 0x0a_57e4, 0x0a_5802, 0x0a_5810], encode_pair),
    method(DECODE_PAIR, 36, 0xba15_2867_6bb0_4307,
        &[0x0a_582d, 0x0a_583a], decode_pair),
    method(APPLY_BOOT, 116, 0xed16_4b99_6f26_8af8, &[0x0a_58b3], apply_boot),
];

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// `test` or `xor` of a byte.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `dec`, which keeps CF.
fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let carry = cpu.eflags & 1;
    let defined = cpu.eflags_defined & 1;
    sub_flags(cpu, a, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    a.wrapping_sub(1)
}

/// `imul` of two registers: CF and OF say whether it overflowed.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let overflowed = wide != i64::from(wide as i32);
    cpu.eflags = cpu.eflags & !STATUS | if overflowed { 0x801 } else { 0 };
    cpu.eflags_defined = cpu.eflags_defined & !STATUS | 0x801;
    wide as u32
}

/// The stack word `at` bytes above ESP.
fn local(cpu: &CpuAbi, at: u32) -> u32 {
    cpu.esp.wrapping_add(at)
}

/// The stack word `at` bytes above ESP, read.
fn arg(cpu: &CpuAbi, mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    mem.u32(local(cpu, at))
}

/// `movsx` of a word.
fn signed16(mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(mem.u16(at)? as i16 as u32)
}

fn stride(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

/// `rep movsd` of ECX words from ESI to EDI.
fn rep_movs(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    let step = stride(cpu);
    while cpu.ecx != 0 {
        let word = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, word)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep stosd` of ECX words of EAX at EDI.
fn rep_stos(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    let step = stride(cpu);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// Calls `[table + at]`.
fn call_slot(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, at: u32, resume: u32) -> Step {
    let target = mem.u32(table.wrapping_add(at))?;
    mem.call(cpu, target, resume)
}

fn variant(mem: &Guest, engine: u32) -> Result<u32, GuestFault> {
    mem.u32(engine.wrapping_add(0xc14))
}

fn netgame(mem: &Guest, variant: u32) -> Result<u32, GuestFault> {
    mem.u32(NETGAMES.wrapping_add(variant.wrapping_mul(4)))
}

/// Pops `saved` in order, then returns.
fn leave(cpu: &mut CpuAbi, mem: &mut Guest, saved: &[Reg], cleanup: u32) -> Step {
    for &reg in saved {
        let value = pop(cpu, mem)?;
        match reg {
            Reg::Ebx => cpu.ebx = value,
            Reg::Ecx => cpu.ecx = value,
            Reg::Ebp => cpu.ebp = value,
            Reg::Esi => cpu.esi = value,
            Reg::Edi => cpu.edi = value,
        }
    }
    mem.ret(cpu, cleanup)
}

#[derive(Clone, Copy)]
enum Reg {
    Ebx,
    Ecx,
    Ebp,
    Esi,
    Edi,
}

use Reg::{Ebp, Ebx, Ecx, Edi, Esi};

// Players.

/// EAX the player's simulation record, ECX a position, EDX an identifier,
/// ESI the world; three values on the stack.
fn initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != INITIALIZE {
        return mem.ret(cpu, 0xc);
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    for (from, to) in [(0xc, 0), (0x10, 4), (0x14, 8)] {
        cpu.edi = arg(cpu, mem, from)?;
        mem.set_u32(cpu.eax.wrapping_add(to), cpu.edi)?;
    }
    cpu.ebx = mem.u32(cpu.ecx)?;
    cpu.edi = cpu.eax.wrapping_add(0xc);
    mem.set_u32(cpu.edi, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.edi.wrapping_add(4), cpu.ebx)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.edi.wrapping_add(8), cpu.ecx)?;
    cpu.edi = mem.u32(cpu.edx)?;
    cpu.ecx = cpu.eax.wrapping_add(0x18);
    mem.set_u32(cpu.ecx, cpu.edi)?;
    let tail = mem.u16(cpu.edx.wrapping_add(4))?;
    set_low16(&mut cpu.edx, tail);
    mem.set_u16(cpu.ecx.wrapping_add(4), tail)?;
    mem.set_u8(cpu.eax.wrapping_add(0x24), 0)?;
    mem.set_u32(cpu.eax.wrapping_add(0x20), cpu.esi)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(8))?;
    let synchronous = cpu.ecx == 3 || cpu.ecx == 5;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = u32::from(!synchronous);
    logic8(cpu, cpu.ecx as u8);
    set_low8(&mut cpu.ecx, u8::from(synchronous));
    cpu.edx = cpu.eax.wrapping_add(0x2c);
    mem.set_u8(cpu.eax.wrapping_add(0x25), cpu.ecx as u8)?;
    mem.set_u32(cpu.eax.wrapping_add(0x28), NONE)?;
    mem.call(cpu, CLEAR_ACTION, 0x08_47be)
}

/// The player record and its input on the stack: predicts from the input, or
/// round-trips it through the wire encoding when the world is not
/// distributed.
fn local_input(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        LOCAL_INPUT => {
            sub_flags(cpu, cpu.esp, 0xa0, 32);
            cpu.esp = cpu.esp.wrapping_sub(0xa0);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 0xac)?;
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
            cpu.ecx = 1;
            sub_flags(cpu, cpu.eax, cpu.ecx, 32);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            if cpu.eax == 1 {
                return predict_input(cpu, mem);
            }
            sub_flags(cpu, cpu.eax, 2, 32);
            if cpu.eax == 2 {
                return predict_input(cpu, mem);
            }
            cpu.eax = local(cpu, 0x54);
            mem.set_u32(local(cpu, 0x28), cpu.ecx)?;
            mem.set_u32(local(cpu, 0x2c), cpu.ecx)?;
            mem.set_u32(local(cpu, 0x20), cpu.eax)?;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            cpu.ecx = 0x17;
            cpu.edi = local(cpu, 0x54);
            rep_stos(cpu, mem)?;
            cpu.ecx = arg(cpu, mem, 0xb8)?;
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            push(cpu, mem, cpu.ecx)?;
            cpu.edi = local(cpu, 0x24);
            mem.set_u32(local(cpu, 0x28), 0x5c)?;
            mem.set_u32(local(cpu, 0x34), 0)?;
            mem.set_u32(local(cpu, 0x3c), 0)?;
            mem.set_u8(local(cpu, 0x38), 0)?;
            mem.set_u32(local(cpu, 0x50), 0)?;
            mem.set_u32(local(cpu, 0x54), 0)?;
            mem.call(cpu, ENCODE_ACTION, 0x08_4846)
        }
        0x08_4846 => {
            cpu.eax = arg(cpu, mem, 0x30)?;
            cpu.esi = arg(cpu, mem, 0x28)?;
            // The encoded bits, rounded up to bytes, then to the alignment.
            cpu.eax = cpu.eax.wrapping_add(7);
            cpu.edx = ((cpu.eax as i32) >> 31) as u32 & 7;
            cpu.eax = cpu.eax.wrapping_add(cpu.edx);
            cpu.ecx = (cpu.eax as i32 >> 3) as u32;
            // The encoder or a backwards STOSD can overwrite the alignment.
            if cpu.esi == 0 {
                // SAR ECX,3 set the last flags before MOV EAX,ECX and CDQ.
                logic_flags(cpu, cpu.ecx);
                cpu.eflags = (cpu.eflags & !0x801) | ((cpu.eax >> 2) & 1);
                cpu.eflags_defined &= !0x800;
                cpu.eax = cpu.ecx;
                cpu.edx = (cpu.eax as i32 >> 31) as u32;
                cpu.eip = 0x08_485f;
                return Ok(TransferAbi::fault(ShimEvent::DIVIDE_ERROR));
            }
            // The shift bounds the dividend to 29 signed bits.
            cpu.eax = (cpu.ecx as i32 / cpu.esi as i32) as u32;
            cpu.edx = (cpu.ecx as i32 % cpu.esi as i32) as u32;
            cpu.eflags &= !STATUS;
            cpu.eflags_defined &= !STATUS;
            mem.set_u32(local(cpu, 0x24), cpu.ecx)?;
            sub_flags(cpu, cpu.edx, cpu.ebx, 32);
            if cpu.edx != cpu.ebx {
                cpu.esi = cpu.esi.wrapping_sub(cpu.edx);
                cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
                mem.set_u32(local(cpu, 0x24), cpu.ecx)?;
            }
            cpu.eax = local(cpu, 0x20);
            mem.set_u32(local(cpu, 0x2c), 2)?;
            mem.call(cpu, BEGIN_READING, 0x08_4882)
        }
        0x08_4882 => {
            cpu.esi = cpu.ebp.wrapping_add(0x2c);
            cpu.eax = local(cpu, 0x20);
            mem.call(cpu, DECODE_ACTION, 0x08_488e)
        }
        0x08_488e => {
            cpu.edx = mem.u32(GAME_TIME)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(8))?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.ebp.wrapping_add(0x28), cpu.eax)?;
            leave_input(cpu, mem)
        }
        0x08_48ce => {
            cpu.eax = arg(cpu, mem, 0x10)?;
            sub_flags(cpu, cpu.eax, cpu.ebx, 32);
            if cpu.eax != cpu.ebx {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
                cpu.eax = add(cpu, cpu.eax, 0x5098);
                mem.set_u32(local(cpu, 0x14), cpu.eax)?;
            }
            cpu.edx = mem.u32(GAME_TIME)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(8))?;
            cpu.esi = arg(cpu, mem, 0xb8)?;
            cpu.edx = mem.u32(PLAYERS)?;
            mem.set_u32(cpu.ebp.wrapping_add(0x28), cpu.eax)?;
            cpu.eax = cpu.ebp.wrapping_add(0x2c);
            cpu.edi = cpu.eax;
            cpu.ecx = 0x17;
            rep_movs(cpu, mem)?;
            cpu.ecx = mem.u32(cpu.ebp.wrapping_add(4))?;
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
            cpu.ecx &= 0xffff;
            cpu.ecx = imul(cpu, cpu.ecx, 0x21c);
            let at = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x2c);
            cpu.ecx = mem.u32(at)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            cpu.esi = local(cpu, 0x28);
            mem.call(cpu, MOTION_DATA, 0x08_4928)
        }
        0x08_4928 => {
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(4))?;
            cpu.ebx = local(cpu, 0x54);
            mem.call(cpu, PREDICTION, 0x08_4934)
        }
        0x08_4934 => {
            cpu.ebx = arg(cpu, mem, 0x14)?;
            logic_flags(cpu, cpu.ebx);
            if cpu.ebx != 0 {
                cpu.edx = mem.u32(cpu.ebp)?;
                cpu.ecx = imul(cpu, cpu.edx, 0x34);
                cpu.edi = cpu.ecx.wrapping_add(cpu.ebx).wrapping_add(0x18);
                cpu.ecx = 0xd;
                rep_movs(cpu, mem)?;
                cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x10))?;
                cpu.ecx = cpu.edx;
                cpu.esi = 1 << (cpu.ecx & 31);
                cpu.edi |= cpu.esi;
                logic_flags(cpu, cpu.edi);
                mem.set_u32(cpu.ebx.wrapping_add(0x10), cpu.edi)?;
                let kind = mem.u32(cpu.ebp.wrapping_add(8))?;
                sub_flags(cpu, kind, 1, 32);
                if kind == 1 {
                    logic8(cpu, cpu.eax as u8);
                    if cpu.eax & 0xff != 0 {
                        cpu.eax = local(cpu, 0x54);
                        push(cpu, mem, cpu.eax)?;
                        cpu.eax = cpu.ebx;
                        return mem.call(cpu, SEND_PREDICTION, 0x08_4976);
                    }
                }
            }
            leave_prediction(cpu, mem)
        }
        _ => leave_prediction(cpu, mem),
    }
}

fn predict_input(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = mem.u32(cpu.ebp.wrapping_add(0x20))?;
    cpu.ebx = 0;
    logic_flags(cpu, 0);
    cpu.ecx = local(cpu, 0x10);
    push(cpu, mem, cpu.ecx)?;
    cpu.esi = local(cpu, 0x1c);
    mem.set_u32(local(cpu, 0x18), 0)?;
    mem.set_u32(local(cpu, 0x14), 0)?;
    mem.set_u32(local(cpu, 0x1c), 0xa)?;
    mem.set_u32(local(cpu, 0x20), 0)?;
    mem.call(cpu, ITERATOR_NEXT, 0x08_48ce)
}

fn leave_prediction(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave_input(cpu, mem)
}

fn leave_input(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xa0);
    mem.ret(cpu, 8)
}

/// EDX the collection: empties its sixteen entries.
fn clear_collection(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.edi)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.edi = cpu.edx;
    cpu.ecx = 0x2d1;
    rep_stos(cpu, mem)?;
    cpu.eax = cpu.edx.wrapping_add(0x14);
    cpu.ecx = 0x10;
    cpu.edx = NONE;
    logic_flags(cpu, NONE);
    cpu.edi = pop(cpu, mem)?;
    while cpu.ecx != 0 {
        mem.set_u8(cpu.eax.wrapping_sub(4), 0)?;
        for at in [0, 0x10, 0xc] {
            mem.set_u32(cpu.eax.wrapping_add(at), cpu.edx)?;
        }
        cpu.eax = add(cpu, cpu.eax, 0xb4);
        cpu.ecx = dec(cpu, cpu.ecx);
    }
    mem.ret(cpu, 0)
}

/// The collection on the stack: an entry for each live player.
fn build_collection(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.esp, 0x10, 32);
    cpu.esp = cpu.esp.wrapping_sub(0x10);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(PLAYERS)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 0x1c)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(local(cpu, 0x1c), NONE)?;
    'players: loop {
        cpu.edx = arg(cpu, mem, 0x1c)?.wrapping_add(1);
        if (cpu.edx as i32) < 0 {
            break;
        }
        cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x38))?;
        if cpu.edx as i32 >= cpu.esi as i32 {
            break;
        }
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x48))?;
        loop {
            cpu.edi = 1 << (cpu.edx & 31);
            cpu.ecx = (cpu.edx as i32 >> 5) as u32;
            if mem.u32(cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4)))? & cpu.edi != 0 {
                break;
            }
            cpu.edx = cpu.edx.wrapping_add(1);
            if cpu.edx as i32 >= cpu.esi as i32 {
                break 'players;
            }
        }
        if cpu.edx == NONE {
            break;
        }
        add_player(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 4)
}

/// Copies player EDX of the pool at EBX into the collection at EBP.
fn add_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x24))?;
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x44))?;
    cpu.eax = imul(cpu, cpu.eax, cpu.edx);
    cpu.edi = mem.u32(cpu.ebp)?;
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = signed16(mem, cpu.eax)?;
    cpu.ecx = (cpu.ecx << 0x10 | cpu.edx) & 0xffff;
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(local(cpu, 0x1c), cpu.edx)?;
    cpu.edx = cpu.ecx.wrapping_mul(0xb4);
    cpu.esi = 1 << (cpu.ecx & 31);
    cpu.ecx = cpu.eax.wrapping_add(4);
    cpu.edx = cpu.edx.wrapping_add(cpu.ebp).wrapping_add(4);
    cpu.edi |= cpu.esi;
    logic_flags(cpu, cpu.edi);
    mem.set_u32(cpu.ebp, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx)?;
    cpu.esi = cpu.edx;
    mem.set_u32(cpu.esi, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edi)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.ecx)?;
    let entry = cpu.edx;
    let left = mem.u8(cpu.eax.wrapping_add(2))? & 2;
    logic8(cpu, left);
    if left != 0 {
        mem.set_u8(entry.wrapping_add(0xc), 1)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
        mem.set_u32(entry.wrapping_add(0x10), cpu.eax)?;
        cpu.ecx = 0;
        logic_flags(cpu, 0);
        cpu.eax = entry.wrapping_add(0x14);
        mem.set_u32(cpu.eax, 0)?;
        mem.set_u16(cpu.eax.wrapping_add(4), 0)?;
        cpu.eax = NONE;
        logic_flags(cpu, NONE);
        mem.set_u32(entry.wrapping_add(0x20), NONE)?;
        return mem.set_u32(entry.wrapping_add(0x1c), NONE);
    }
    mem.set_u8(entry.wrapping_add(0xc), 0)?;
    mem.set_u32(entry.wrapping_add(0x10), NONE)?;
    cpu.ecx = cpu.eax.wrapping_add(0x14);
    cpu.edi = mem.u32(cpu.ecx)?;
    cpu.esi = entry.wrapping_add(0x14);
    mem.set_u32(cpu.esi, cpu.edi)?;
    let tail = mem.u16(cpu.ecx.wrapping_add(4))?;
    set_low16(&mut cpu.ecx, tail);
    mem.set_u16(cpu.esi.wrapping_add(4), tail)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x20))?;
    mem.set_u32(entry.wrapping_add(0x20), cpu.ecx)?;
    cpu.ecx = signed16(mem, cpu.eax.wrapping_add(0x1c))?;
    mem.set_u32(entry.wrapping_add(0x1c), cpu.ecx)?;
    cpu.esi = cpu.eax.wrapping_add(0xd4);
    cpu.edi = entry.wrapping_add(0x24);
    cpu.ecx = 0x24;
    rep_movs(cpu, mem)
}

/// ECX the collection: EAX the players in the mask whose entry is in game.
fn in_game_mask(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx)?;
    cpu.eax = 0;
    // Retail scans four slots per iteration. A fault exposes the group's
    // base pointer and the current bit index.
    cpu.ebx = cpu.ecx.wrapping_add(0xc4);
    cpu.esi = 2;
    while cpu.esi < 0x10 {
        for slot in 0..4 {
            cpu.ecx = cpu.esi - 2 + slot;
            cpu.edx = 1 << cpu.ecx;
            logic_flags(cpu, cpu.edi & cpu.edx);
            if cpu.edi & cpu.edx == 0 {
                continue;
            }
            let at = cpu.ebx.wrapping_sub(0xb4).wrapping_add(0xb4 * slot);
            if mem.u8(at)? == 0 {
                cpu.eax |= cpu.edx;
            } else {
                cpu.edx = !cpu.edx;
                cpu.eax &= cpu.edx;
            }
        }
        cpu.esi += 4;
        cpu.ebx = cpu.ebx.wrapping_add(0x2d0);
    }
    cpu.ecx = 0x10;
    sub_flags(cpu, 0x10, 0x10, 32);
    leave(cpu, mem, &[Edi, Esi, Ebx], 0)
}

/// EDX the collection, the update on the stack.
fn apply_update(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    sub_flags(cpu, cpu.esp, 0x14, 32);
    cpu.esp = cpu.esp.wrapping_sub(0x14);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 0x1c)?;
    cpu.ecx = mem.u32(cpu.ebp)?;
    cpu.eax = imul(cpu, cpu.ecx, 0xb4);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ebp.wrapping_add(0x10))?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = cpu.eax.wrapping_add(cpu.edx).wrapping_add(4);
    match cpu.esi {
        0 => left_game(cpu, mem),
        1 => swap(cpu, mem),
        2 => remove(cpu, mem),
        3 => added(cpu, mem),
        4 => configure(cpu, mem),
        // Retail jumps unchecked past its table.
        kind => {
            let at = UPDATE_KINDS.wrapping_add(kind.wrapping_mul(4));
            Ok(TransferAbi::jump(mem.u32(at)?))
        }
    }
}

fn leave_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x14);
    mem.ret(cpu, 4)
}

fn left_game(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(GAME_TIME)?;
    mem.set_u8(cpu.eax.wrapping_add(0xc), 1)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.edx)?;
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    cpu.edx = cpu.eax.wrapping_add(0x14);
    mem.set_u32(cpu.edx, 0)?;
    mem.set_u16(cpu.edx.wrapping_add(4), 0)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ecx = NONE;
    logic_flags(cpu, NONE);
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax.wrapping_add(0x1c), NONE)?;
    mem.set_u32(cpu.eax.wrapping_add(0x20), NONE)?;
    leave_update(cpu, mem)
}

/// SHL of a single set bit. A zero count leaves the previous flags intact.
fn slot_bit(cpu: &mut CpuAbi) -> u32 {
    let count = cpu.ecx & 31;
    let bit = 1 << count;
    if count != 0 {
        logic_flags(cpu, bit);
        if count > 1 {
            cpu.eflags_defined &= !0x800;
        }
    }
    bit
}

/// Exchanges the identities, states and mask bits of two entries.
fn swap(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.ebp.wrapping_add(0xb8))?;
    cpu.esi = imul(cpu, cpu.ebx, 0xb4);
    cpu.edi = mem.u32(cpu.edx)?;
    cpu.esi = cpu.esi.wrapping_add(cpu.edx).wrapping_add(4);
    mem.set_u32(local(cpu, 0x14), cpu.esi)?;
    cpu.esi = slot_bit(cpu);
    let state = mem.u8(cpu.eax.wrapping_add(0xc))?;
    set_low8(&mut cpu.ecx, state);
    mem.set_u8(local(cpu, 0x13), state)?;
    cpu.ecx = arg(cpu, mem, 0x14)?;
    let theirs = mem.u8(cpu.ecx.wrapping_add(0xc))?;
    set_low8(&mut cpu.ecx, theirs);
    mem.set_u8(local(cpu, 0x28), theirs)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x10))?;
    mem.set_u32(local(cpu, 0x20), cpu.ecx)?;
    cpu.ecx = arg(cpu, mem, 0x14)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
    mem.set_u32(local(cpu, 0x1c), cpu.ecx)?;
    cpu.ecx = 1;
    mem.set_u32(local(cpu, 0x18), cpu.ecx)?;
    cpu.ecx = cpu.ebx;
    cpu.ebx = arg(cpu, mem, 0x18)?;
    logic_flags(cpu, cpu.esi & cpu.edi);
    mem.set_u8(local(cpu, 0x12), u8::from(cpu.esi & cpu.edi != 0))?;
    cpu.ebx <<= cpu.ecx & 31;
    logic_flags(cpu, cpu.edi & cpu.ebx);
    let other_set = cpu.edi & cpu.ebx != 0;
    cpu.ebx = pop(cpu, mem)?;
    if other_set {
        cpu.edi |= cpu.esi;
        logic_flags(cpu, cpu.edi);
        mem.set_u32(cpu.edx, cpu.edi)?;
    } else {
        cpu.esi = !cpu.esi & cpu.edi;
        logic_flags(cpu, cpu.esi);
        mem.set_u32(cpu.edx, cpu.esi)?;
    }
    cpu.ecx = cpu.ebp.wrapping_add(0xbc);
    cpu.edi = mem.u32(cpu.ecx)?;
    cpu.esi = cpu.eax;
    mem.set_u32(cpu.esi, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edi)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.ecx)?;
    let state = mem.u8(local(cpu, 0x24))?;
    set_low8(&mut cpu.ecx, state);
    mem.set_u8(cpu.eax.wrapping_add(0xc), state)?;
    cpu.ecx = arg(cpu, mem, 0x18)?;
    mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.ecx)?;
    let was_set = mem.u8(local(cpu, 0xe))?;
    set_low8(&mut cpu.eax, was_set);
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0xb8))?;
    logic8(cpu, was_set);
    cpu.eax = slot_bit(cpu);
    let mask = mem.u32(cpu.edx)?;
    if was_set != 0 {
        cpu.ecx = mask | cpu.eax;
    } else {
        cpu.eax = !cpu.eax;
        cpu.ecx = mask & cpu.eax;
    }
    logic_flags(cpu, cpu.ecx);
    cpu.eax = arg(cpu, mem, 0x10)?;
    mem.set_u32(cpu.edx, cpu.ecx)?;
    cpu.ebp = add(cpu, cpu.ebp, 4);
    cpu.edx = mem.u32(cpu.ebp)?;
    cpu.ecx = cpu.eax;
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(4))?;
    mem.set_u32(cpu.ecx.wrapping_add(4), cpu.edx)?;
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(8))?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
    let mine = mem.u8(local(cpu, 0xb))?;
    set_low8(&mut cpu.ecx, mine);
    cpu.edx = arg(cpu, mem, 0x18)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u8(cpu.eax.wrapping_add(0xc), mine)?;
    mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.edx)?;
    leave_update(cpu, mem)
}

fn remove(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = slot_bit(cpu);
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = !cpu.esi;
    cpu.ecx &= cpu.esi;
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.edx, cpu.ecx)?;
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    cpu.edx = cpu.eax;
    for at in [0, 4, 8] {
        mem.set_u32(cpu.edx.wrapping_add(at), 0)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.set_u8(cpu.eax.wrapping_add(0xc), 0)?;
    mem.set_u32(cpu.eax.wrapping_add(0x10), NONE)?;
    leave_update(cpu, mem)
}

fn added(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = slot_bit(cpu);
    cpu.ecx = mem.u32(cpu.edx)?;
    logic_flags(cpu, cpu.esi & cpu.ecx);
    if cpu.esi & cpu.ecx != 0 {
        mem.set_u8(cpu.eax.wrapping_add(0xc), 0)?;
        mem.set_u32(cpu.eax.wrapping_add(0x10), NONE)?;
    } else {
        cpu.ecx |= cpu.esi;
        logic_flags(cpu, cpu.ecx);
        mem.set_u32(cpu.edx, cpu.ecx)?;
        cpu.ecx = cpu.ebp.wrapping_add(4);
        cpu.esi = mem.u32(cpu.ecx)?;
        cpu.edx = cpu.eax;
        mem.set_u32(cpu.edx, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(4))?;
        mem.set_u32(cpu.edx.wrapping_add(4), cpu.esi)?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
        mem.set_u32(cpu.edx.wrapping_add(8), cpu.ecx)?;
        let joined = mem.u8(cpu.ebp.wrapping_add(0x24))?;
        set_low8(&mut cpu.ecx, joined);
        logic8(cpu, joined);
        if joined != 0 {
            cpu.edx = mem.u32(GAME_TIME)?;
            mem.set_u8(cpu.eax.wrapping_add(0xc), 1)?;
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
            mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.ecx)?;
        }
    }
    cpu.edx = cpu.ebp.wrapping_add(0x14);
    cpu.esi = mem.u32(cpu.edx)?;
    cpu.ecx = cpu.eax.wrapping_add(0x14);
    mem.set_u32(cpu.ecx, cpu.esi)?;
    let tail = mem.u16(cpu.edx.wrapping_add(4))?;
    set_low16(&mut cpu.edx, tail);
    mem.set_u16(cpu.ecx.wrapping_add(4), tail)?;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x1c))?;
    mem.set_u32(cpu.eax.wrapping_add(0x1c), cpu.ecx)?;
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x20))?;
    mem.set_u32(cpu.eax.wrapping_add(0x20), cpu.edx)?;
    configure(cpu, mem)
}

fn configure(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = cpu.ebp.wrapping_add(0x28);
    cpu.edi = cpu.eax.wrapping_add(0x24);
    cpu.ecx = 0x24;
    rep_movs(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave_update(cpu, mem)
}

/// EAX the update to fill, ECX a player, EDX the collection, the other player
/// on the stack; ends in [`apply_update`].
fn generate_swap(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(cpu.eax.wrapping_add(0x10), 1)?;
    mem.set_u32(cpu.eax, cpu.ecx)?;
    let present = mem.u32(cpu.edx)? & 1 << (cpu.ecx & 31) != 0;
    cpu.edi = cpu.eax.wrapping_add(4);
    if present {
        cpu.ecx = cpu.ecx.wrapping_mul(0xb4);
        cpu.ecx = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(4);
        cpu.ebx = mem.u32(cpu.ecx)?;
        mem.set_u32(cpu.edi, cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.ecx.wrapping_add(4))?;
        mem.set_u32(cpu.edi.wrapping_add(4), cpu.ebx)?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    } else {
        cpu.ecx = 0;
        mem.set_u32(cpu.edi, 0)?;
        mem.set_u32(cpu.edi.wrapping_add(4), 0)?;
    }
    mem.set_u32(cpu.edi.wrapping_add(8), cpu.ecx)?;
    cpu.ecx = cpu.esi;
    cpu.edi = 1 << (cpu.ecx & 31);
    mem.set_u32(cpu.eax.wrapping_add(0xb8), cpu.esi)?;
    let other = mem.u32(cpu.edx)? & cpu.edi;
    if other != 0 {
        cpu.esi = imul(cpu, cpu.esi, 0xb4);
        cpu.ecx = cpu.esi.wrapping_add(cpu.edx).wrapping_add(4);
        cpu.edi = mem.u32(cpu.ecx)?;
        cpu.esi = cpu.eax.wrapping_add(0xbc);
        mem.set_u32(cpu.esi, cpu.edi)?;
        cpu.edi = mem.u32(cpu.ecx.wrapping_add(4))?;
        mem.set_u32(cpu.esi.wrapping_add(4), cpu.edi)?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    } else {
        cpu.ecx = 0;
        logic_flags(cpu, 0);
        cpu.esi = cpu.eax.wrapping_add(0xbc);
        mem.set_u32(cpu.esi, 0)?;
        mem.set_u32(cpu.esi.wrapping_add(4), 0)?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.ecx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.set_u32(local(cpu, 4), cpu.eax)?;
    Ok(TransferAbi::jump(APPLY_UPDATE))
}

// Engine players: sixteen entity handles at engine + 0x2c.

/// The first of the sixteen slots holding `key`, or 16, and the last slot
/// value read. Retail compares them four at a time; [`search_flags`] is what
/// that leaves.
fn search(mem: &Guest, engine: u32, object: u32, key: u32) -> Result<(u32, u32), GuestFault> {
    let mut value = NONE;
    for index in 0..16 {
        value = if object == 0 {
            NONE
        } else {
            mem.u32(engine.wrapping_add(0x2c + 4 * index))?
        };
        if value == key {
            return Ok((index, value));
        }
    }
    Ok((16, value))
}

/// The index register and flags after [`search`].
fn search_flags(cpu: &mut CpuAbi, index: u32, key: u32) -> u32 {
    if index == 16 {
        sub_flags(cpu, 16, 16, 32);
        return 16;
    }
    sub_flags(cpu, key, key, 32);
    match index % 4 {
        0 => {}
        1 => inc_flags(cpu, index - 1),
        step => add_flags(cpu, index - step, step),
    }
    index
}

/// A handle pointer and an index out pointer on the stack.
fn creation_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ENGINE)?;
    cpu.ecx = variant(mem, cpu.esi)?;
    cpu.edx = netgame(mem, cpu.ecx)?;
    cpu.ecx = arg(cpu, mem, 8)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx)?;
    let (index, value) = search(mem, cpu.esi, cpu.edx, cpu.edi)?;
    cpu.ecx = value;
    cpu.eax = search_flags(cpu, index, cpu.edi);
    let out = arg(cpu, mem, 0x14)?;
    if index == 16 || index % 2 == 0 {
        cpu.edx = out;
    } else {
        cpu.ecx = out;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u16(out, cpu.eax as u16)?;
    leave(cpu, mem, &[Esi], 0xc)
}

/// A handle pointer on the stack.
fn delete_player(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(ENGINE)?;
    cpu.edx = variant(mem, cpu.edi)?;
    cpu.esi = netgame(mem, cpu.edx)?;
    cpu.edx = arg(cpu, mem, 0x10)?;
    cpu.ebx = mem.u32(cpu.edx)?;
    set_low8(&mut cpu.eax, 0);
    let (index, value) = search(mem, cpu.edi, cpu.esi, cpu.ebx)?;
    cpu.edx = value;
    cpu.ecx = search_flags(cpu, index, cpu.ebx);
    sub_flags(cpu, cpu.ecx, 16, 32);
    if cpu.ecx != 16 {
        cpu.edx = NONE;
        if cpu.esi != 0 {
            cpu.edx = cpu.ecx as u16 as i16 as u32;
            let slot = cpu.edi.wrapping_add(0x2c).wrapping_add(cpu.edx * 4);
            cpu.edx = mem.u32(slot)?;
        }
        sub_flags(cpu, cpu.ebx, cpu.edx, 32);
        if cpu.ebx == cpu.edx {
            cpu.eax = cpu.ecx as u16 as i16 as u32;
            let slot = cpu.edi.wrapping_add(0x2c).wrapping_add(cpu.eax * 4);
            mem.set_u32(slot, NONE)?;
            set_low8(&mut cpu.eax, 1);
        }
    }
    leave(cpu, mem, &[Edi, Esi, Ebx], 4)
}

/// A handle pointer and three update values on the stack.
fn player_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == PLAYER_STATE {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = arg(cpu, mem, 0xc)?;
        cpu.ebx = mem.u32(cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(ENGINE)?;
        cpu.ecx = variant(mem, cpu.edi)?;
        cpu.ecx = netgame(mem, cpu.ecx)?;
        set_low8(&mut cpu.eax, 0);
        let (index, value) = search(mem, cpu.edi, cpu.ecx, cpu.ebx)?;
        cpu.esi = value;
        cpu.edx = search_flags(cpu, index, cpu.ebx);
        sub_flags(cpu, cpu.edx, 16, 32);
        if cpu.edx != 16 {
            cpu.esi = arg(cpu, mem, 0x1c)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = arg(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = arg(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edx)?;
            return call_slot(cpu, mem, cpu.eax, 0xc0, 0x09_b093);
        }
    } else {
        set_low8(&mut cpu.eax, 1);
    }
    leave(cpu, mem, &[Edi, Esi, Ebx], 0x10)
}

/// A handle pointer and three update values on the stack.
fn update_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == UPDATE_PLAYER {
        cpu.edx = arg(cpu, mem, 4)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(ENGINE)?;
        cpu.ecx = variant(mem, cpu.esi)?;
        cpu.ecx = netgame(mem, cpu.ecx)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(cpu.edx)?;
        set_low8(&mut cpu.ebx, 0);
        let (index, value) = search(mem, cpu.esi, cpu.ecx, cpu.edi)?;
        cpu.edx = value;
        cpu.eax = search_flags(cpu, index, cpu.edi);
        sub_flags(cpu, cpu.eax, 16, 32);
        if cpu.eax < 16 {
            cpu.esi = arg(cpu, mem, 0x1c)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = arg(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = arg(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            return call_slot(cpu, mem, cpu.edx, 0xc4, 0x09_b227);
        }
        set_low8(&mut cpu.eax, cpu.ebx as u8);
    } else {
        let applied = cpu.eax as u8;
        logic8(cpu, applied);
        set_low8(&mut cpu.eax, 1);
        if applied == 0 {
            set_low8(&mut cpu.eax, cpu.ebx as u8);
        }
    }
    leave(cpu, mem, &[Edi, Esi, Ebx], 0x10)
}

/// A handle pointer on the stack: retags the slot of the same entity.
fn rotate_player(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(ENGINE)?;
    cpu.ecx = variant(mem, cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 8)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = netgame(mem, cpu.ecx)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    push(cpu, mem, cpu.ebx)?;
    let mut found = 16;
    if cpu.edi != 0 {
        for index in 0..16 {
            cpu.eax = index & !3;
            cpu.ecx = index;
            logic_flags(cpu, cpu.edi);
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x2c + 4 * index))?;
            sub_flags(cpu, cpu.ecx, NONE, 32);
            if cpu.ecx == NONE {
                continue;
            }
            cpu.ebx = mem.u32(cpu.esi)? ^ cpu.ecx;
            if cpu.ebx & 0x3ff == 0 {
                found = index;
                break;
            }
        }
    }
    cpu.eax = found;
    sub_flags(cpu, cpu.eax, 16, 32);
    cpu.ebx = pop(cpu, mem)?;
    if cpu.eax != 16 {
        logic_flags(cpu, cpu.edi);
        if cpu.edi != 0 {
            cpu.eax = cpu.eax as u16 as i16 as u32;
            cpu.edx = cpu.edx.wrapping_add(0x2c).wrapping_add(cpu.eax * 4);
            cpu.eax = mem.u32(cpu.edx)?;
            sub_flags(cpu, cpu.eax, NONE, 32);
            if cpu.eax != NONE {
                cpu.ecx = mem.u32(cpu.esi)?;
                cpu.esi = cpu.ecx ^ cpu.eax;
                logic_flags(cpu, cpu.esi & 0x3ff);
                if cpu.esi & 0x3ff == 0 {
                    mem.set_u32(cpu.edx, cpu.ecx)?;
                }
            }
        }
    }
    leave(cpu, mem, &[Edi, Esi], 4)
}

/// A handle pointer third on the stack.
fn create_player(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 0xc)?;
    let index = mem.u16(cpu.eax)?;
    set_low16(&mut cpu.edx, index);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(ENGINE)?;
    cpu.ecx = variant(mem, cpu.esi)?;
    cpu.eax = netgame(mem, cpu.ecx)?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = index as i16 as u32;
        let slot = cpu
            .esi
            .wrapping_add(0x2c)
            .wrapping_add(cpu.eax.wrapping_mul(4));
        cpu.ecx = mem.u32(slot)?;
        sub_flags(cpu, cpu.ecx, NONE, 32);
        cpu.eax = slot;
        if cpu.ecx != NONE {
            mem.set_u32(slot, NONE)?;
        }
    }
    cpu.ecx = index as i16 as u32;
    cpu.edx = arg(cpu, mem, 8)?;
    cpu.eax = mem.u32(cpu.edx)?;
    let slot = cpu
        .esi
        .wrapping_add(0x2c)
        .wrapping_add(cpu.ecx.wrapping_mul(4));
    mem.set_u32(slot, cpu.eax)?;
    set_low8(&mut cpu.eax, 1);
    leave(cpu, mem, &[Esi], 0x18)
}

/// A slot pointer and two more values on the stack.
fn player_baseline(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != PLAYER_BASELINE {
        set_low8(&mut cpu.eax, 1);
        return mem.ret(cpu, 0x10);
    }
    cpu.eax = mem.u32(ENGINE)?;
    cpu.ecx = variant(mem, cpu.eax)?;
    cpu.eax = arg(cpu, mem, 0x10)?;
    cpu.ecx = netgame(mem, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = arg(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = arg(cpu, mem, 0x10)?;
    cpu.eax = signed16(mem, cpu.eax)?;
    push(cpu, mem, cpu.eax)?;
    call_slot(cpu, mem, cpu.edx, 0xbc, 0x09_afdc)
}

/// Prints that EDI is past `limit`, into the stack buffer `buffer` bytes above
/// the three arguments.
fn print_range(cpu: &mut CpuAbi, mem: &mut Guest, limit: u32, buffer: u32, resume: u32) -> Step {
    push(cpu, mem, limit)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 0x45_3e78)?;
    cpu.esi = local(cpu, buffer);
    mem.set_u8(cpu.esi, 0)?;
    mem.call(cpu, PRINT, resume)
}

/// An index pointer and a stream on the stack.
fn encode_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ENCODE_CREATION => {
            cpu.eax = arg(cpu, mem, 8)?;
            sub_flags(cpu, cpu.esp, 0x100, 32);
            cpu.esp = cpu.esp.wrapping_sub(0x100);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = signed16(mem, cpu.eax)?;
            sub_flags(cpu, cpu.edi, 0x20, 32);
            if cpu.edi >= 0x20 {
                push(cpu, mem, cpu.esi)?;
                return print_range(cpu, mem, 0x20, 0x14, 0x09_ae5a);
            }
            write_creation(cpu, mem)
        }
        0x09_ae5a => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            cpu.esi = pop(cpu, mem)?;
            write_creation(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x100);
            mem.ret(cpu, 0x10)
        }
    }
}

fn write_creation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 0x114)?;
    push(cpu, mem, 5)?;
    cpu.edx = cpu.edi;
    mem.call(cpu, WRITE_VALUE, 0x09_ae6e)
}

/// An index out pointer and a stream on the stack.
fn decode_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == DECODE_CREATION {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = arg(cpu, mem, 0x10)?;
        push(cpu, mem, 5)?;
        return mem.call(cpu, READ_VALUE, 0x09_ae8c);
    }
    let index = cpu.eax as u16;
    logic_flags(cpu, index as i16 as u32);
    cpu.ecx = arg(cpu, mem, 0xc)?;
    mem.set_u16(cpu.ecx, index)?;
    cpu.edi = pop(cpu, mem)?;
    let mut valid = false;
    if index as i16 >= 0 {
        sub_flags(cpu, u32::from(index), 0x10, 16);
        valid = (index as i16) < 0x10;
    }
    if valid {
        set_low8(&mut cpu.eax, 1);
    } else {
        set_low8(&mut cpu.eax, 0);
        logic8(cpu, 0);
    }
    mem.ret(cpu, 0xc)
}

// Statborg: its entity handle at engine + 0x28; the globals' at + 0x24.

/// Deletes the entity whose handle is at `field`, if it is the one on the
/// stack.
fn delete_entity(cpu: &mut CpuAbi, mem: &mut Guest, field: u32) -> Step {
    cpu.edx = mem.u32(ENGINE)?;
    cpu.eax = variant(mem, cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = netgame(mem, cpu.eax)?;
    cpu.ecx = NONE;
    logic_flags(cpu, cpu.esi);
    push(cpu, mem, cpu.edi)?;
    if cpu.esi != 0 {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(field))?;
    }
    cpu.esi = arg(cpu, mem, 0xc)?;
    cpu.edi = mem.u32(cpu.esi)?;
    set_low8(&mut cpu.eax, 0);
    sub_flags(cpu, cpu.edi, cpu.ecx, 32);
    let matches = cpu.edi == cpu.ecx;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    if matches {
        mem.set_u32(cpu.edx.wrapping_add(field), NONE)?;
        set_low8(&mut cpu.eax, 1);
    }
    mem.ret(cpu, 4)
}

fn delete_statborg(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    delete_entity(cpu, mem, 0x28)
}

fn delete_globals(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    delete_entity(cpu, mem, 0x24)
}

fn create_statborg(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(ENGINE)?;
    cpu.ecx = variant(mem, cpu.eax)?;
    cpu.edx = netgame(mem, cpu.ecx)?;
    logic_flags(cpu, cpu.edx);
    if cpu.edx != 0 {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x28))?;
        sub_flags(cpu, cpu.ecx, NONE, 32);
        if cpu.ecx != NONE {
            mem.set_u32(cpu.eax.wrapping_add(0x28), NONE)?;
        }
    }
    cpu.edx = arg(cpu, mem, 4)?;
    cpu.ecx = mem.u32(cpu.edx)?;
    mem.set_u32(cpu.eax.wrapping_add(0x28), cpu.ecx)?;
    set_low8(&mut cpu.eax, 1);
    mem.ret(cpu, 0x18)
}

fn rotate_statborg(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(ENGINE)?;
    cpu.eax = variant(mem, cpu.edx)?;
    cpu.ecx = netgame(mem, cpu.eax)?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x28))?;
        sub_flags(cpu, cpu.ecx, NONE, 32);
        if cpu.ecx != NONE {
            cpu.eax = arg(cpu, mem, 4)?;
            cpu.eax = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax ^ cpu.ecx;
            let different = cpu.esi & 0x3ff;
            logic_flags(cpu, different);
            cpu.esi = pop(cpu, mem)?;
            if different == 0 {
                mem.set_u32(cpu.edx.wrapping_add(0x28), cpu.eax)?;
            }
        }
    }
    mem.ret(cpu, 4)
}

/// A player mask pointer and a bit count out pointer on the stack.
fn statborg_bits(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 8)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.eax)?;
    push(cpu, mem, cpu.edi)?;
    // Any player or team in the mask narrows the count.
    cpu.edx = if cpu.esi & 0xff_ffff != 0 { 0x12 } else { 0x18 };
    cpu.eax = 8;
    cpu.ecx = 0x17;
    cpu.edi = 1 << 0x17;
    sub_flags(cpu, cpu.eax, 8, 32);
    cpu.ecx = arg(cpu, mem, 0x14)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ecx, cpu.edx)?;
    leave(cpu, mem, &[Esi], 0xc)
}

fn statborg_baseline(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = arg(cpu, mem, 0x14)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.ecx = 0x6c;
    rep_stos(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    leave(cpu, mem, &[Edi], 0x10)
}

/// A mask and a state buffer on the stack, built from the statborg.
fn statborg_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != STATBORG_STATE {
        set_low8(&mut cpu.eax, 1);
        return mem.ret(cpu, 0x10);
    }
    cpu.ecx = mem.u32(ENGINE)?;
    cpu.edx = variant(mem, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = netgame(mem, cpu.edx)?;
    cpu.eax = 0;
    logic_flags(cpu, cpu.esi);
    let present = cpu.esi != 0;
    cpu.esi = pop(cpu, mem)?;
    if present {
        cpu.eax = cpu.ecx.wrapping_add(0x304);
    }
    cpu.ecx = arg(cpu, mem, 0x10)?;
    cpu.edx = arg(cpu, mem, 8)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, BUILD_STATBORG, 0x09_bba1)
}

/// A mask and a state buffer on the stack, applied to the statborg.
fn update_statborg(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == UPDATE_STATBORG {
        cpu.ecx = mem.u32(ENGINE)?;
        cpu.edx = variant(mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = netgame(mem, cpu.edx)?;
        set_low8(&mut cpu.ebx, 0);
        cpu.eax = 0;
        logic_flags(cpu, cpu.esi);
        if cpu.esi != 0 {
            cpu.eax = cpu.ecx.wrapping_add(0x304);
        }
        cpu.ecx = arg(cpu, mem, 0x18)?;
        cpu.edx = arg(cpu, mem, 0x10)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.eax)?;
        return mem.call(cpu, APPLY_STATBORG, 0x09_bbe3);
    }
    let applied = cpu.eax as u8;
    logic8(cpu, applied);
    set_low8(&mut cpu.eax, 1);
    if applied == 0 {
        set_low8(&mut cpu.eax, cpu.ebx as u8);
    }
    leave(cpu, mem, &[Esi, Ebx], 0x10)
}

/// Writes a mask out pointer, the state at `+0x14` and the stream at `+0x1c`
/// of the stack: sixteen player records, then eight team records, of nine
/// words.
fn encode_statborg(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ENCODE_STATBORG => {
            sub_flags(cpu, cpu.esp, 0x34, 32);
            cpu.esp = cpu.esp.wrapping_sub(0x34);
            cpu.ecx = arg(cpu, mem, 0x3c)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 0x58)?;
            cpu.edx = mem.u32(cpu.ebp.wrapping_add(4))?;
            cpu.ebx = 0;
            mem.set_u32(local(cpu, 0x14), cpu.ecx)?;
            cpu.ecx = arg(cpu, mem, 0x5c)?;
            cpu.edx <<= 3;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.ebp.wrapping_add(0x10))?;
            mem.set_u32(local(cpu, 0x38), cpu.ecx)?;
            cpu.ecx = cpu.ecx.wrapping_add(0x18);
            cpu.edx = cpu.edx.wrapping_sub(cpu.edi);
            set_low8(&mut cpu.eax, 0);
            mem.set_u32(local(cpu, 0x3c), cpu.ecx)?;
            let fits = cpu.edx as i32 >= cpu.ecx as i32;
            set_low8(&mut cpu.ecx, u8::from(fits));
            logic8(cpu, u8::from(fits));
            mem.set_u32(local(cpu, 0xc), cpu.ebp)?;
            mem.set_u32(local(cpu, 0x10), 0)?;
            mem.set_u32(local(cpu, 0x14), 0x18)?;
            for at in [0x1c, 0x20, 0x24, 0x28] {
                mem.set_u32(local(cpu, at), 0)?;
            }
            mem.set_u32(local(cpu, 0x30), NONE)?;
            mem.set_u32(local(cpu, 0x34), 0)?;
            mem.set_u8(local(cpu, 0x2c), u8::from(fits))?;
            if !fits {
                return leave_encode(cpu, mem);
            }
            cpu.eax = arg(cpu, mem, 0x54)?;
            mem.set_u32(local(cpu, 0x5c), cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            encode_player(cpu, mem)
        }
        0x09_bc80 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return end_record(cpu, mem, 0x09_bcb3);
            }
            cpu.esi = arg(cpu, mem, 0x60)?;
            cpu.edi = 9;
            write_word(cpu, mem, 0x09_bca4)
        }
        0x09_bce5 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return end_record(cpu, mem, 0x09_bd15);
            }
            cpu.esi = arg(cpu, mem, 0x58)?;
            cpu.edi = 9;
            write_word(cpu, mem, 0x09_bd06)
        }
        0x09_bca4 | 0x09_bd06 => {
            cpu.esi = add(cpu, cpu.esi, 2);
            cpu.edi = dec(cpu, cpu.edi);
            if cpu.edi != 0 {
                return write_word(cpu, mem, pc);
            }
            let next = if pc == 0x09_bca4 {
                0x09_bcb3
            } else {
                0x09_bd15
            };
            end_record(cpu, mem, next)
        }
        0x09_bcb3 => {
            cpu.ecx = arg(cpu, mem, 0x60)?;
            cpu.ebx = cpu.ebx.wrapping_add(1);
            cpu.ecx = cpu.ecx.wrapping_add(0x12);
            sub_flags(cpu, cpu.ebx, 0x10, 32);
            mem.set_u32(local(cpu, 0x60), cpu.ecx)?;
            if (cpu.ebx as i32) < 0x10 {
                return encode_player(cpu, mem);
            }
            cpu.ecx = arg(cpu, mem, 0x58)?;
            cpu.ebx = 0;
            cpu.ecx = add(cpu, cpu.ecx, 0x120);
            mem.set_u32(local(cpu, 0x58), cpu.ecx)?;
            encode_team(cpu, mem)
        }
        _ => {
            cpu.ecx = arg(cpu, mem, 0x58)?;
            cpu.ebx = cpu.ebx.wrapping_add(1);
            cpu.ecx = cpu.ecx.wrapping_add(0x12);
            sub_flags(cpu, cpu.ebx, 8, 32);
            mem.set_u32(local(cpu, 0x58), cpu.ecx)?;
            if (cpu.ebx as i32) < 8 {
                return encode_team(cpu, mem);
            }
            cpu.eax = arg(cpu, mem, 0x50)?;
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.edx = arg(cpu, mem, 0x24)?;
            cpu.ecx |= cpu.edx;
            mem.set_u32(cpu.eax, cpu.ecx)?;
            set_low8(&mut cpu.eax, 1);
            cpu.esi = pop(cpu, mem)?;
            leave_encode(cpu, mem)
        }
    }
}

fn leave_encode(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x34);
    mem.ret(cpu, 0x20)
}

fn encode_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = 0x45_1728;
    cpu.ecx = cpu.ebx;
    cpu.esi = local(cpu, 0x10);
    mem.call(cpu, BEGIN_COMPONENT, 0x09_bc80)
}

fn encode_team(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = cpu.ebx.wrapping_add(0x10);
    cpu.edx = 0x45_1714;
    cpu.esi = local(cpu, 0x10);
    mem.call(cpu, BEGIN_COMPONENT, 0x09_bce5)
}

fn write_word(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.edx = 0;
    let word = mem.u16(cpu.esi)?;
    set_low16(&mut cpu.edx, word);
    push(cpu, mem, 0x10)?;
    cpu.eax = cpu.ebp;
    cpu.edx &= 0xffff;
    logic_flags(cpu, cpu.edx);
    mem.call(cpu, WRITE_VALUE, resume)
}

fn end_record(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.edi = local(cpu, 0x10);
    mem.call(cpu, END_COMPONENT, resume)
}

/// The stream in EDI's next bit, inline: AL, with the registers and flags
/// retail's read leaves.
fn read_flag(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.esi = mem.u32(cpu.edi.wrapping_add(0x10))?;
    cpu.ecx <<= 3;
    set_low8(&mut cpu.eax, 0);
    if cpu.esi as i32 <= cpu.ecx as i32 {
        let at = cpu.esi as i32;
        cpu.ecx = (at % 8) as u32;
        cpu.edx = mem.u32(cpu.edi)?;
        cpu.eax = (at / 8) as u32;
        let byte = mem.u8(cpu.eax.wrapping_add(cpu.edx))?;
        cpu.ebx = 1 << (cpu.ecx & 31);
        set_low8(&mut cpu.eax, u8::from(byte & cpu.ebx as u8 != 0));
    }
    cpu.esi = cpu.esi.wrapping_add(1);
    logic8(cpu, cpu.eax as u8);
    mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.esi)
}

/// A mask out pointer, the state and the stream on the stack: the records
/// [`encode_statborg`] writes.
fn decode_statborg(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == DECODE_STATBORG {
        push(cpu, mem, cpu.ecx)?;
        cpu.eax = arg(cpu, mem, 0x14)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = arg(cpu, mem, 0x28)?;
        cpu.ebp = 0;
        mem.set_u32(local(cpu, 0x10), 0)?;
        mem.set_u32(local(cpu, 0x28), cpu.eax)?;
        return decode_records(cpu, mem, false);
    }
    let negative = cpu.eax & 0x8000 != 0;
    logic8(cpu, (cpu.eax >> 8) as u8);
    if negative {
        cpu.eax |= 0xffff_0000;
        logic_flags(cpu, cpu.eax);
    }
    mem.set_u16(cpu.esi, cpu.eax as u16)?;
    cpu.esi = add(cpu, cpu.esi, 2);
    cpu.ebx = dec(cpu, cpu.ebx);
    if cpu.ebx != 0 {
        push(cpu, mem, 0x10)?;
        return mem.call(cpu, READ_VALUE, pc);
    }
    let teams = pc == 0x09_be47;
    cpu.eax = arg(cpu, mem, 0x10)?;
    cpu.ecx = if teams {
        cpu.ebp.wrapping_add(0x10)
    } else {
        cpu.ebp
    };
    cpu.edx = 1 << (cpu.ecx & 31);
    cpu.eax |= cpu.edx;
    logic_flags(cpu, cpu.eax);
    mem.set_u32(local(cpu, 0x10), cpu.eax)?;
    match next_record(cpu, mem, teams)? {
        Some(teams) => decode_records(cpu, mem, teams),
        None => finish_decode(cpu, mem),
    }
}

/// Reads records from EBP until one is present and asks for its first word.
fn decode_records(cpu: &mut CpuAbi, mem: &mut Guest, mut teams: bool) -> Step {
    loop {
        read_flag(cpu, mem)?;
        if cpu.eax & 0xff != 0 {
            let (at, resume) = if teams {
                (0x24, 0x09_be47)
            } else {
                (0x28, 0x09_bda9)
            };
            cpu.esi = arg(cpu, mem, at)?;
            cpu.ebx = 9;
            push(cpu, mem, 0x10)?;
            return mem.call(cpu, READ_VALUE, resume);
        }
        match next_record(cpu, mem, teams)? {
            Some(next) => teams = next,
            None => return finish_decode(cpu, mem),
        }
    }
}

/// Steps to the next record, from the players on to the teams. Answers
/// whether that one is a team's, or none when the teams are done.
fn next_record(cpu: &mut CpuAbi, mem: &mut Guest, teams: bool) -> Result<Option<bool>, GuestFault> {
    let (at, count) = if teams { (0x24, 8) } else { (0x28, 0x10) };
    cpu.ecx = arg(cpu, mem, at)?;
    cpu.ebp = cpu.ebp.wrapping_add(1);
    cpu.ecx = cpu.ecx.wrapping_add(0x12);
    sub_flags(cpu, cpu.ebp, count, 32);
    mem.set_u32(local(cpu, at), cpu.ecx)?;
    if (cpu.ebp as i32) < count as i32 {
        return Ok(Some(teams));
    }
    if teams {
        return Ok(None);
    }
    cpu.eax = arg(cpu, mem, 0x24)?;
    cpu.ebp = 0;
    cpu.eax = add(cpu, cpu.eax, 0x120);
    mem.set_u32(local(cpu, 0x24), cpu.eax)?;
    Ok(Some(true))
}

fn finish_decode(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = arg(cpu, mem, 0x10)?;
    cpu.edx = arg(cpu, mem, 0x1c)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    logic_flags(cpu, cpu.ecx);
    cpu.ebp = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, u8::from(cpu.ecx != 0));
    mem.set_u32(cpu.edx, cpu.ecx)?;
    leave(cpu, mem, &[Ebx, Ecx], 0x14)
}

// Engine globals.

/// What [`netgame_owns`] found.
enum Owner {
    Calling(TransferAbi),
    Answered(bool),
}

/// Whether the netgame's kind (slot `0x9c`) is this entity definition's (its
/// slot 0). EDI the definition, ESI the netgame's kind.
fn netgame_owns(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    resumes: [u32; 2],
    keeps_result: bool,
) -> Result<Owner, GuestFault> {
    if pc == entry {
        cpu.eax = mem.u32(ENGINE)?;
        if keeps_result {
            push(cpu, mem, cpu.ebx)?;
        }
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        cpu.ecx = variant(mem, cpu.eax)?;
        cpu.ecx = netgame(mem, cpu.ecx)?;
        if keeps_result {
            set_low8(&mut cpu.ebx, 0);
        }
        cpu.esi = NONE;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            cpu.edx = mem.u32(cpu.ecx)?;
            return call_slot(cpu, mem, cpu.edx, 0x9c, resumes[0]).map(Owner::Calling);
        }
    } else if pc == resumes[0] {
        cpu.esi = cpu.eax;
    } else {
        sub_flags(cpu, cpu.eax, cpu.esi, 32);
        return Ok(Owner::Answered(cpu.eax == cpu.esi));
    }
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.ecx = cpu.edi;
    call_slot(cpu, mem, cpu.eax, 0, resumes[1]).map(Owner::Calling)
}

/// Returns AL as the callbacks' refusal, BL.
fn refuse(cpu: &mut CpuAbi, mem: &mut Guest, cleanup: u32) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    leave(cpu, mem, &[Ebx], cleanup)
}

/// Passes the `count` arguments at `+8` on to the netgame's `slot`.
fn forward(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    resumes: [u32; 3],
    slot: u32,
    count: u32,
) -> Step {
    if pc == resumes[2] {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        set_low8(&mut cpu.eax, 1);
        return leave(cpu, mem, &[Ebx], 0x10);
    }
    let owns = match netgame_owns(pc, cpu, mem, entry, [resumes[0], resumes[1]], true)? {
        Owner::Calling(call) => return Ok(call),
        Owner::Answered(owns) => owns,
    };
    if !owns {
        return refuse(cpu, mem, 0x10);
    }
    cpu.ecx = mem.u32(ENGINE)?;
    cpu.edx = variant(mem, cpu.ecx)?;
    cpu.ecx = netgame(mem, cpu.edx)?;
    cpu.edx = arg(cpu, mem, 0x1c)?;
    cpu.eax = mem.u32(cpu.ecx)?;
    for i in 0..count {
        if i != 0 {
            cpu.edx = arg(cpu, mem, 0x1c)?;
        }
        push(cpu, mem, cpu.edx)?;
    }
    call_slot(cpu, mem, cpu.eax, slot, resumes[2])
}

fn globals_baseline(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let resumes = [0x0a_4608, 0x0a_4610, 0x0a_4639];
    forward(pc, cpu, mem, GLOBALS_BASELINE, resumes, 0xb0, 2)
}

fn globals_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let resumes = [0x0a_4678, 0x0a_4680, 0x0a_46ae];
    forward(pc, cpu, mem, GLOBALS_STATE, resumes, 0xb4, 3)
}

fn update_globals(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_478e {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        // Retail keeps the callback's AL.
        return leave(cpu, mem, &[Ebx], 0x10);
    }
    let resumes = [0x0a_4758, 0x0a_4760, 0x0a_478e];
    forward(pc, cpu, mem, UPDATE_GLOBALS, resumes, 0xb8, 3)
}

/// A handle pointer on the stack.
fn rotate_globals(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let resumes = [0x0a_46e5, 0x0a_46ed];
    let owns = match netgame_owns(pc, cpu, mem, ROTATE_GLOBALS, resumes, false)? {
        Owner::Calling(call) => return Ok(call),
        Owner::Answered(owns) => owns,
    };
    if owns {
        cpu.edx = mem.u32(ENGINE)?;
        cpu.ecx = variant(mem, cpu.edx)?;
        cpu.eax = netgame(mem, cpu.ecx)?;
        logic_flags(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x24))?;
            sub_flags(cpu, cpu.eax, NONE, 32);
            if cpu.eax != NONE {
                cpu.ecx = arg(cpu, mem, 0xc)?;
                cpu.ecx = mem.u32(cpu.ecx)?;
                cpu.esi = cpu.ecx ^ cpu.eax;
                logic_flags(cpu, cpu.esi & 0x3ff);
                if cpu.esi & 0x3ff == 0 {
                    mem.set_u32(cpu.edx.wrapping_add(0x24), cpu.ecx)?;
                }
            }
        }
    }
    leave(cpu, mem, &[Edi, Esi], 4)
}

/// A handle pointer on the stack.
fn promote_globals(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let resumes = [0x0a_47c8, 0x0a_47d0];
    let owns = match netgame_owns(pc, cpu, mem, PROMOTE_GLOBALS, resumes, true)? {
        Owner::Calling(call) => return Ok(call),
        Owner::Answered(owns) => owns,
    };
    if !owns {
        return refuse(cpu, mem, 4);
    }
    cpu.ecx = arg(cpu, mem, 0x10)?;
    cpu.eax = mem.u32(ENGINE)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax.wrapping_add(0x24), cpu.edx)?;
    set_low8(&mut cpu.eax, 1);
    leave(cpu, mem, &[Ebx], 4)
}

/// A creation record, then the handle, three state values and their size.
fn create_globals(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CREATE_GLOBALS => {
            cpu.edx = mem.u32(ENGINE)?;
            cpu.eax = variant(mem, cpu.edx)?;
            cpu.ecx = netgame(mem, cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = NONE;
            logic_flags(cpu, cpu.ecx);
            push(cpu, mem, cpu.edi)?;
            if cpu.ecx != 0 {
                cpu.esi = mem.u32(cpu.edx.wrapping_add(0x24))?;
            }
            cpu.eax = NONE;
            logic_flags(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                cpu.edx = mem.u32(cpu.ecx)?;
                return call_slot(cpu, mem, cpu.edx, 0x9c, 0x0a_48af);
            }
            adopt_globals(cpu, mem)
        }
        0x0a_48af => {
            cpu.edx = mem.u32(ENGINE)?;
            adopt_globals(cpu, mem)
        }
        _ => created_globals(cpu, mem),
    }
}

fn adopt_globals(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = arg(cpu, mem, 0x10)?;
    cpu.edi = signed16(mem, cpu.ecx.wrapping_add(4))?;
    set_low8(&mut cpu.ebx, 0);
    sub_flags(cpu, cpu.edi, cpu.eax, 32);
    if cpu.edi != cpu.eax {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        set_low8(&mut cpu.eax, cpu.ebx as u8);
        return leave(cpu, mem, &[Ebx], 0x18);
    }
    sub_flags(cpu, cpu.esi, NONE, 32);
    if cpu.esi != NONE {
        mem.set_u32(cpu.edx.wrapping_add(0x24), NONE)?;
    }
    cpu.eax = mem.u32(cpu.ecx)?;
    mem.set_u32(cpu.edx.wrapping_add(0x24), cpu.eax)?;
    cpu.eax = arg(cpu, mem, 0x1c)?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.esi = arg(cpu, mem, 0x24)?;
        cpu.ecx = variant(mem, cpu.edx)?;
        cpu.ecx = netgame(mem, cpu.ecx)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = arg(cpu, mem, 0x24)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.eax)?;
        return call_slot(cpu, mem, cpu.edx, 0xb8, 0x0a_48fc);
    }
    created_globals(cpu, mem)
}

fn created_globals(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    leave(cpu, mem, &[Ebx], 0x18)
}

/// EAX the changed fields: EAX the bits an update needs.
fn globals_bits(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.eax)?;
    let fields = cpu.ecx;
    cpu.eax = if fields & 1 != 0 { 0x4a } else { 0x7fff_ffff };
    for (field, limit) in [(2, 7), (4, 6), (8, 0xa)] {
        if fields & field != 0 && cpu.eax as i32 > limit {
            cpu.eax = limit as u32;
        }
    }
    if fields & 0x10 != 0 {
        sub_flags(cpu, cpu.eax, 0x15, 32);
        if cpu.eax as i32 > 0x15 {
            cpu.eax = 0x15;
            return mem.ret(cpu, 0);
        }
    }
    sub_flags(cpu, cpu.eax, 0x7fff_ffff, 32);
    if cpu.eax == 0x7fff_ffff {
        cpu.eax = 0;
        logic_flags(cpu, 0);
    }
    mem.ret(cpu, 0)
}

/// The names of the changed fields, by the bits that ask for each.
const FIELD_NAMES: [(u8, u32, u32); 4] = [
    (1, 0x45_2b14, 0x0a_49fe),
    (2, 0x45_2b04, 0x0a_4a32),
    (3, 0x45_2af4, 0x0a_4a66),
    (4, 0x45_2ae4, 0x0a_4a9e),
];

/// EAX the changed fields, EDI a buffer of ESI bytes.
fn describe_globals(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let next = match pc {
        DESCRIBE_GLOBALS => {
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, 0x43_e5e1)?;
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(local(cpu, 0x10), cpu.ecx)?;
            return mem.call(cpu, STRNCPY, 0x0a_49c4);
        }
        0x0a_49c4 => {
            let fields = mem.u8(local(cpu, 0x10))?;
            set_low8(&mut cpu.eax, fields);
            cpu.ebx = 0;
            cpu.esp = add(cpu, cpu.esp, 0xc);
            0
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            let asked = FIELD_NAMES.iter().position(|&(_, _, resume)| resume == pc);
            asked.map_or(FIELD_NAMES.len(), |index| index + 1)
        }
    };
    terminate(cpu, mem)?;
    for &(bits, name, resume) in &FIELD_NAMES[next..] {
        let fields = mem.u8(local(cpu, 4))?;
        logic8(cpu, fields & bits);
        if fields & bits != 0 {
            return append(cpu, mem, name, resume);
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Ends the buffer at its last byte.
fn terminate(cpu: &CpuAbi, mem: &mut Guest) -> Done {
    let last = cpu.esi.wrapping_add(cpu.edi).wrapping_sub(1);
    mem.set_u8(last, cpu.ebx as u8)
}

/// `strncpy` of `name` after the buffer's text.
fn append(cpu: &mut CpuAbi, mem: &mut Guest, name: u32, resume: u32) -> Step {
    cpu.eax = 0;
    cpu.ecx = cpu.edi;
    if cpu.esi > cpu.ebx {
        loop {
            let byte = mem.u8(cpu.ecx)?;
            set_low8(&mut cpu.edx, byte);
            cpu.ecx = cpu.ecx.wrapping_add(1);
            if byte == 0 {
                break;
            }
            cpu.eax = cpu.eax.wrapping_add(1);
            if cpu.eax >= cpu.esi {
                break;
            }
        }
    }
    cpu.ecx = cpu.esi.wrapping_sub(cpu.eax);
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = add(cpu, cpu.eax, cpu.edi);
    push(cpu, mem, name)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, STRNCPY, resume)
}

// Game events.

/// An event and a peer on the stack: whether the peer's players can see the
/// event's players.
fn event_sendable(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = arg(cpu, mem, 4)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
    sub_flags(cpu, cpu.ecx, NONE, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 0xc)?;
    set_low8(&mut cpu.eax, 1);
    if cpu.ecx != NONE {
        cpu.eax = 1 << (cpu.ecx & 31);
        let seen = mem.u32(cpu.esi.wrapping_add(8))? & cpu.eax;
        logic_flags(cpu, seen);
        set_low8(&mut cpu.eax, u8::from(seen != 0));
    }
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0xc))?;
    sub_flags(cpu, cpu.ecx, NONE, 32);
    if cpu.ecx != NONE {
        let mut sees = cpu.eax & 0xff != 0;
        if sees {
            cpu.eax = 1 << (cpu.ecx & 31);
            sees = mem.u32(cpu.esi.wrapping_add(8))? & cpu.eax != 0;
        }
        if sees {
            set_low8(&mut cpu.eax, 1);
        } else {
            set_low8(&mut cpu.eax, 0);
            logic8(cpu, 0);
        }
    }
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x14))?;
    sub_flags(cpu, cpu.ecx, NONE, 32);
    if cpu.ecx != NONE {
        let mut sees = cpu.eax & 0xff != 0;
        if sees {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
            cpu.edx = 1 << (cpu.ecx & 31);
            logic_flags(cpu, cpu.eax & cpu.edx);
            sees = cpu.eax & cpu.edx != 0;
        }
        if sees {
            set_low8(&mut cpu.eax, 1);
        } else {
            set_low8(&mut cpu.eax, 0);
            logic8(cpu, 0);
        }
    }
    leave(cpu, mem, &[Esi], 8)
}

/// An event and a bit count out pointer: four bits more for each of its
/// players.
fn event_bits(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 4)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(0x18))?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x1c))?;
    push(cpu, mem, cpu.edi)?;
    let value = match cpu.eax {
        0 => 0,
        1 => 1,
        _ => 0x21,
    };
    let mut bits = [0; 5];
    for (i, bit) in bits.iter_mut().enumerate() {
        let player = mem.u32(cpu.esi.wrapping_add(8 + 4 * i as u32))?;
        *bit = if player == NONE { 0 } else { 4 };
    }
    let [b8, bc, b10, b14, b18] = bits;
    cpu.edx = value + bc + b10 + b14 + b18;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.eax = b8 + cpu.edx + 0x10;
    sub_flags(cpu, cpu.ecx, 9, 32);
    if cpu.ecx == 9 {
        cpu.ecx = arg(cpu, mem, 0xc)?;
        cpu.eax = add(cpu, cpu.eax, 4);
        mem.set_u32(cpu.ecx, cpu.eax)?;
    } else {
        cpu.edx = arg(cpu, mem, 0xc)?;
        mem.set_u32(cpu.edx, cpu.eax)?;
    }
    mem.ret(cpu, 0xc)
}

/// Formats `name` into the buffer and size given as the fourth and fifth
/// stack arguments.
fn describe(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest, name: u32, resume: u32) -> Step {
    if pc != resume {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = arg(cpu, mem, 0x18)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = arg(cpu, mem, 0x18)?;
        push(cpu, mem, name)?;
        return mem.call(cpu, CSNZPRINTF, resume);
    }
    cpu.esp = add(cpu, cpu.esp, 4);
    leave(cpu, mem, &[Edi, Esi], 0x14)
}

fn describe_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    describe(pc, cpu, mem, 0x45_2a54, 0x0a_5204)
}

fn describe_request(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    describe(pc, cpu, mem, 0x45_2a00, 0x0a_5794)
}

/// Asks for the next bit, or the next `bits`.
fn ask(cpu: &mut CpuAbi, mem: &mut Guest, bits: Option<u32>, resume: u32) -> Step {
    match bits {
        Some(bits) => {
            push(cpu, mem, bits)?;
            mem.call(cpu, READ_VALUE, resume)
        }
        None => mem.call(cpu, READ_BIT, resume),
    }
}

/// An event out pointer and a stream on the stack.
fn decode_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // The optional players, by the resume of their presence bit.
    const PLAYERS_AT: [(u32, u32, u32); 5] = [
        (0x0a_5599, 0x0a_55a4, 8),
        (0x0a_55af, 0x0a_55ba, 0xc),
        (0x0a_55c5, 0x0a_55d0, 0x10),
        (0x0a_55db, 0x0a_55e6, 0x14),
        (0x0a_55f1, 0x0a_55fc, 0x18),
    ];
    let out = cpu.esi;
    let store = |mem: &mut Guest, at: u32, value: u32| mem.set_u32(out.wrapping_add(at), value);
    let next = match pc {
        DECODE_EVENT => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = arg(cpu, mem, 0x18)?;
            return ask(cpu, mem, Some(4), 0x0a_557e);
        }
        0x0a_557e => {
            cpu.esi = arg(cpu, mem, 0x14)?;
            push(cpu, mem, 6)?;
            mem.set_u32(cpu.esi, cpu.eax)?;
            return mem.call(cpu, READ_VALUE, 0x0a_558b);
        }
        0x0a_558b => {
            cpu.ebx = NONE;
            logic_flags(cpu, NONE);
            store(mem, 4, cpu.eax)?;
            0
        }
        0x0a_5609 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                store(mem, 0x1c, 1)?;
                return ask(cpu, mem, None, 0x0a_5619);
            }
            return event_kind(cpu, mem);
        }
        0x0a_5619 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return ask(cpu, mem, Some(0x20), 0x0a_5624);
            }
            return event_kind(cpu, mem);
        }
        0x0a_5624 => {
            store(mem, 0x1c, cpu.eax)?;
            return event_kind(cpu, mem);
        }
        0x0a_5633 => {
            cpu.eax = dec(cpu, cpu.eax);
            cpu.edi = pop(cpu, mem)?;
            mem.set_u16(cpu.esi.wrapping_add(0x20), cpu.eax as u16)?;
            return leave_event(cpu, mem);
        }
        _ => {
            let present = PLAYERS_AT.iter().position(|&(bit, _, _)| bit == pc);
            if let Some(index) = present {
                logic8(cpu, cpu.eax as u8);
                if cpu.eax & 0xff == 0 {
                    return ask(cpu, mem, Some(4), PLAYERS_AT[index].1);
                }
                index + 1
            } else {
                let index = PLAYERS_AT.iter().position(|&(_, value, _)| value == pc);
                let index = index.unwrap_or(PLAYERS_AT.len() - 1);
                store(mem, PLAYERS_AT[index].2, cpu.eax)?;
                index + 1
            }
        }
    };
    if let Some(&(bit, _, field)) = PLAYERS_AT.get(next) {
        store(mem, field, cpu.ebx)?;
        return ask(cpu, mem, None, bit);
    }
    cpu.ebx = 0;
    logic_flags(cpu, 0);
    store(mem, 0x1c, 0)?;
    ask(cpu, mem, None, 0x0a_5609)
}

/// Only events of kind 9 carry a fifteenth value.
fn event_kind(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let kind = mem.u32(cpu.esi)?;
    sub_flags(cpu, kind, 9, 32);
    if kind == 9 {
        return ask(cpu, mem, Some(4), 0x0a_5633);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u16(cpu.esi.wrapping_add(0x20), cpu.ebx as u16)?;
    leave_event(cpu, mem)
}

fn leave_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    leave(cpu, mem, &[Ebx], 0xc)
}

/// The event fourth on the stack: turns its player indices into data and
/// hands the copy to the engine.
fn apply_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == APPLY_EVENT {
        sub_flags(cpu, cpu.esp, 0x24, 32);
        cpu.esp = cpu.esp.wrapping_sub(0x24);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = arg(cpu, mem, 0x3c)?;
        cpu.edx = mem.u32(cpu.ebp.wrapping_add(8))?;
        sub_flags(cpu, cpu.edx, NONE, 32);
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.ecx = 9;
        cpu.esi = cpu.ebp;
        cpu.edi = local(cpu, 0x10);
        rep_movs(cpu, mem)?;
        cpu.ecx = mem.u32(PLAYERS)?;
        set_low8(&mut cpu.ebx, 1);
        for (field, at) in [(8, 0x18), (0xc, 0x1c), (0x14, 0x24)] {
            if field != 8 {
                cpu.edx = mem.u32(cpu.ebp.wrapping_add(field))?;
                sub_flags(cpu, cpu.edx, NONE, 32);
            }
            if cpu.edx != NONE && !event_player(cpu, mem, field == 0x14, at)? {
                set_low8(&mut cpu.eax, 0);
                logic8(cpu, 0);
                return leave_applied(cpu, mem);
            }
        }
        cpu.edi = local(cpu, 0x10);
        return mem.call(cpu, HANDLE_EVENT, 0x0a_5715);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x24);
    mem.ret(cpu, 0x10)
}

fn leave_applied(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x24);
    mem.ret(cpu, 0x10)
}

/// Stores player EDX's datum at `at` of the copy, or answers that there is no
/// such player. The third is read through ESI into ECX.
fn event_player(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    third: bool,
    at: u32,
) -> Result<bool, GuestFault> {
    logic_flags(cpu, cpu.edx);
    if (cpu.edx as i32) < 0 {
        return Ok(false);
    }
    let count = mem.u32(cpu.ecx.wrapping_add(0x38))?;
    sub_flags(cpu, cpu.edx, count, 32);
    if cpu.edx as i32 >= count as i32 {
        return Ok(false);
    }
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x24))?;
    let records = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    if third {
        cpu.esi = records;
    } else {
        cpu.edi = records;
    }
    cpu.eax = imul(cpu, cpu.eax, cpu.edx);
    cpu.eax = add(cpu, cpu.eax, records);
    let salt = mem.u16(cpu.eax)?;
    set_low16(&mut cpu.eax, salt);
    logic_flags(cpu, salt as i16 as u32);
    if salt == 0 {
        return Ok(false);
    }
    let datum = (salt as i16 as u32) << 0x10 | cpu.edx;
    logic_flags(cpu, datum);
    if third {
        cpu.ecx = datum;
    } else {
        cpu.eax = datum;
    }
    mem.set_u32(local(cpu, at), datum)?;
    Ok(true)
}

/// Two values first on the stack and a stream third.
fn encode_pair(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ENCODE_PAIR => {
            sub_flags(cpu, cpu.esp, 0x100, 32);
            cpu.esp = cpu.esp.wrapping_sub(0x100);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 0x110)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.ebp)?;
            sub_flags(cpu, cpu.edi, 0x10, 32);
            if cpu.edi >= 0x10 {
                return print_range(cpu, mem, 0x10, 0x1c, 0x0a_57cf);
            }
            write_first(cpu, mem)
        }
        0x0a_57cf => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            write_first(cpu, mem)
        }
        0x0a_57e4 => {
            cpu.edi = mem.u32(cpu.ebp.wrapping_add(4))?;
            sub_flags(cpu, cpu.edi, 0x10, 32);
            if cpu.edi >= 0x10 {
                return print_range(cpu, mem, 0x10, 0x1c, 0x0a_5802);
            }
            write_second(cpu, mem)
        }
        0x0a_5802 => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            write_second(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x100);
            mem.ret(cpu, 0xc)
        }
    }
}

fn write_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = arg(cpu, mem, 0x11c)?;
    push(cpu, mem, 4)?;
    cpu.edx = cpu.edi;
    cpu.eax = cpu.ebx;
    mem.call(cpu, WRITE_VALUE, 0x0a_57e4)
}

fn write_second(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, 4)?;
    cpu.edx = cpu.edi;
    cpu.eax = cpu.ebx;
    mem.call(cpu, WRITE_VALUE, 0x0a_5810)
}

/// An out pointer second on the stack and a stream third.
fn decode_pair(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        DECODE_PAIR => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = arg(cpu, mem, 0x14)?;
            push(cpu, mem, 4)?;
            mem.call(cpu, READ_VALUE, 0x0a_582d)
        }
        0x0a_582d => {
            cpu.esi = arg(cpu, mem, 0x10)?;
            push(cpu, mem, 4)?;
            mem.set_u32(cpu.esi, cpu.eax)?;
            mem.call(cpu, READ_VALUE, 0x0a_583a)
        }
        _ => {
            mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
            cpu.edi = pop(cpu, mem)?;
            set_low8(&mut cpu.eax, 1);
            leave(cpu, mem, &[Esi], 0xc)
        }
    }
}

/// A booter and a player fourth on the stack.
fn apply_boot(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != APPLY_BOOT {
        mem.set_u8(local(cpu, 0x13), 1)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        return leave_boot(cpu, mem);
    }
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 0x18)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ebp)?;
    sub_flags(cpu, cpu.esi, NONE, 32);
    mem.set_u8(local(cpu, 0xb), 0)?;
    if cpu.esi == NONE {
        return leave_boot(cpu, mem);
    }
    logic_flags(cpu, cpu.esi);
    if (cpu.esi as i32) < 0 {
        return leave_boot(cpu, mem);
    }
    cpu.eax = mem.u32(PLAYERS)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.eax.wrapping_add(0x38))?;
    sub_flags(cpu, cpu.esi, cpu.ebx, 32);
    if (cpu.esi as i32) < cpu.ebx as i32 {
        cpu.edx = mem.u32(cpu.eax.wrapping_add(0x24))?;
        cpu.ecx = cpu.edx;
        cpu.ecx = imul(cpu, cpu.ecx, cpu.esi);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(cpu.eax.wrapping_add(0x44))?;
        cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
        let salt = mem.u16(cpu.ecx)?;
        set_low16(&mut cpu.ecx, salt);
        logic_flags(cpu, salt as i16 as u32);
        if salt != 0 && boot_target(cpu, mem, salt)? {
            return mem.call(cpu, BOOT_PLAYER, 0x0a_58b3);
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.ebx = pop(cpu, mem)?;
    leave_boot(cpu, mem)
}

/// Whether the booted player, second in the event, exists. EAX the booter's
/// datum.
fn boot_target(cpu: &mut CpuAbi, mem: &mut Guest, salt: u16) -> Result<bool, GuestFault> {
    cpu.eax = salt as i16 as u32;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(4))?;
    cpu.eax = cpu.eax << 0x10 | cpu.esi;
    logic_flags(cpu, cpu.eax);
    sub_flags(cpu, cpu.ecx, NONE, 32);
    if cpu.ecx == NONE {
        return Ok(false);
    }
    logic_flags(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        return Ok(false);
    }
    sub_flags(cpu, cpu.ecx, cpu.ebx, 32);
    if cpu.ecx as i32 >= cpu.ebx as i32 {
        return Ok(false);
    }
    cpu.edx = imul(cpu, cpu.edx, cpu.ecx);
    cpu.edx = add(cpu, cpu.edx, cpu.edi);
    let target = mem.u16(cpu.edx)?;
    sub_flags(cpu, u32::from(target), 0, 16);
    Ok(target != 0)
}

fn leave_boot(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let booted = mem.u8(local(cpu, 0xb))?;
    set_low8(&mut cpu.eax, booted);
    leave(cpu, mem, &[Esi, Ebp, Ecx], 0x10)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep, besides these methods. The netgame and
/// entity callbacks and the heap's are through vtables.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        CLEAR_ACTION,
        ENCODE_ACTION,
        BEGIN_READING,
        DECODE_ACTION,
        ITERATOR_NEXT,
        MOTION_DATA,
        PREDICTION,
        SEND_PREDICTION,
        STRNCPY,
        CSNZPRINTF,
        WRITE_VALUE,
        READ_VALUE,
        READ_BIT,
        PRINT,
        BEGIN_COMPONENT,
        END_COMPONENT,
        HANDLE_EVENT,
        BOOT_PLAYER,
        BUILD_STATBORG,
        APPLY_STATBORG,
    ]
    .into_iter()
}

fn resume(method: &Method, pc: u32, cpu: &mut CpuAbi, ctx: &mut ExecCtx) -> Step {
    let transfer = (method.run)(pc, cpu, &mut ctx.memory())?;
    if transfer == TransferAbi::fault(ShimEvent::DIVIDE_ERROR) {
        let pc = cpu.eip;
        return Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception: GuestException::DivideError,
            backtrace: ctx.backtrace(pc),
        })));
    }
    Ok(transfer)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|m| m.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown simulation player method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && method
                    .resumes
                    .iter()
                    .all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate simulation player method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected simulation player method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
            resume(method, pc, cpu, ctx)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
