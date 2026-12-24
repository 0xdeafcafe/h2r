//! The simulation world's update: the view establishment state machine, the
//! player action builder, the synchronous update budget and queue, and the
//! entity database's local creation, update and mask callbacks.
//! Each leaves retail's registers and stack writes, and the status flags as
//! they stand at every call and return. Packet coding and message sends stay
//! lifted.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:simulation_world_method";
pub(crate) const NAME: &str = "Simulation world method";

// Globals.
const ESTABLISH_TIMEOUT: u32 = 0x4c_ed4c;
const RETRY_LIMIT: u32 = 0x4c_ed58;
const RETRY_TIMEOUT: u32 = 0x4c_ed5c;
const ACKNOWLEDGE: u32 = 0x4c_f778;
const ACTIVATE: u32 = 0x4c_f779;
const ALLOCATOR: u32 = 0x4d_87f8;
const FIXED_CLOCK: u32 = 0x51_0548;
const FIXED_TIME: u32 = 0x51_054c;
// The jump tables of the two mode switches.
const AVAILABLE_TABLE: u32 = 0x06_933c;
const IMMEDIATE_TABLE: u32 = 0x06_938c;

// The methods.
const UPDATE_VIEWS: u32 = 0x06_8f30;
const BUILD_ACTIONS: u32 = 0x06_9110;
const TIME_AVAILABLE: u32 = 0x06_9300;
const IMMEDIATE_UPDATE: u32 = 0x06_9350;
const MAXIMUM_UPDATES: u32 = 0x06_9790;
const JOIN_INITIATE: u32 = 0x06_9c50;
const JOIN_PROGRESS: u32 = 0x06_9c80;
const AUTHORITY_ACTIVE: u32 = 0x06_9d50;
const CLIENT_INITIATE: u32 = 0x06_9eb0;
const CLIENT_PROGRESS: u32 = 0x06_9f10;
const CLIENT_FAILURE: u32 = 0x06_9f90;
const CLIENT_DISCONNECTION: u32 = 0x06_9fe0;
const ESTABLISHING_VIEW: u32 = 0x06_a2a0;
const WRITE_COMPRESSED: u32 = 0x06_a990;
const QUEUE_UPDATE: u32 = 0x06_ab90;
const ESTABLISHMENT: u32 = 0x06_b090;
const ACTIVATION: u32 = 0x06_b110;
const CREATION_DESCRIPTION: u32 = 0x08_a580;
const PROCESS_CREATION: u32 = 0x08_a920;
const PROCESS_UPDATE: u32 = 0x08_ac40;
const UPDATE_MASK: u32 = 0x08_add0;

// Retail functions the methods call that are not above.
const AUTHORITY_HANDOFF: u32 = 0x06_9dd0;
const ITERATOR_NEXT: u32 = 0x06_9470;
const JOINING_VIEW: u32 = 0x06_a040;
const PLAYER_ACTIVATION: u32 = 0x06_a2e0;
const ACKNOWLEDGEMENTS: u32 = 0x06_a560;
const CLIENT_VIEW: u32 = 0x06_ace0;
const VIEW_BY_MACHINE: u32 = 0x06_ad40;
const DISCONNECT: u32 = 0x06_b040;
const STATE_INTERNAL: u32 = 0x06_b160;
const STATE_JOINING: u32 = 0x06_b1f0;
const STATE_ACTIVE: u32 = 0x06_b2a0;
const QUEUED_ACTION: u32 = 0x08_2980;
const PLAYER_ACTION: u32 = 0x08_4990;
const VIEW_PERIODIC: u32 = 0x08_59d0;
const VIEW_MODE: u32 = 0x08_5a70;
const SEND_UPDATE: u32 = 0x08_6140;
const ACTOR_ACTION: u32 = 0x08_b660;
const ACTION_PENDING: u32 = 0x0a_b9f0;
const PUMP: u32 = 0x13_7fe0;
const MILLISECONDS: u32 = 0x33_14b0;

const NONE: u32 = u32::MAX;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The offsets after its calls.
    resumes: &'static [u32],
    /// Runs from `pc`, the entry or a resume, to the next call or transfer.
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
    method(UPDATE_VIEWS, 260, 0xc97c_bd95_7be3_866c, &[
        0x06_8f65, 0x06_8f71, 0x06_8f7e, 0x06_8f8b, 0x06_8f91, 0x06_8fb0, 0x06_8fbc,
        0x06_8fd0, 0x06_8fe8, 0x06_8ff1, 0x06_900f, 0x06_901c, 0x06_902a], update_views),
    method(BUILD_ACTIONS, 322, 0x5598_f319_b2a4_742e,
        &[0x06_913c, 0x06_9188, 0x06_91d3, 0x06_91e1, 0x06_921f], build_actions),
    method(TIME_AVAILABLE, 57, 0xab36_d19e_697c_446c, &[], time_available),
    method(IMMEDIATE_UPDATE, 59, 0xd5a4_f767_f725_593f, &[0x06_9370, 0x06_9388], immediate_update),
    method(MAXIMUM_UPDATES, 237, 0x638c_cdcf_0673_3eb8,
        &[0x06_97cb, 0x06_97f9, 0x06_9842, 0x06_9860, 0x06_986e], maximum_updates),
    method(JOIN_INITIATE, 40, 0x7dd0_c39d_b937_24ad, &[0x06_9c62, 0x06_9c67, 0x06_9c76], join_initiate),
    method(JOIN_PROGRESS, 196, 0xe634_2b5e_abc8_9a3e,
        &[0x06_9cb2, 0x06_9cdd, 0x06_9d03, 0x06_9d16, 0x06_9d3c], join_progress),
    method(AUTHORITY_ACTIVE, 127, 0xfe38_db0d_e6dc_e2e3,
        &[0x06_9d7b, 0x06_9dac, 0x06_9db7, 0x06_9dc5], authority_active),
    method(CLIENT_INITIATE, 90, 0x5066_5c5c_561f_e137, &[0x06_9edd, 0x06_9efb, 0x06_9f04], client_initiate),
    method(CLIENT_PROGRESS, 120, 0x362a_3b0a_7b2f_1dc8,
        &[0x06_9f3d, 0x06_9f53, 0x06_9f71, 0x06_9f82], client_progress),
    method(CLIENT_FAILURE, 78, 0x199e_08bf_2eec_9bf8, &[0x06_9fac, 0x06_9fd4, 0x06_9fdb], client_failure),
    method(CLIENT_DISCONNECTION, 83, 0xa803_94d1_d652_f7d0, &[0x06_a00d, 0x06_a02d], client_disconnection),
    method(ESTABLISHING_VIEW, 54, 0x8e79_71d5_f247_2924, &[0x06_a2c4, 0x06_a2d4], establishing_view),
    method(WRITE_COMPRESSED, 133, 0xf44b_74b3_18cd_d127, &[], write_compressed),
    method(QUEUE_UPDATE, 160, 0x93c5_f7ab_2756_3886, &[0x06_abad, 0x06_abb9, 0x06_abc7], queue_update),
    method(ESTABLISHMENT, 115, 0x7e59_4b5d_35e0_d018, &[0x06_b0c1, 0x06_b0e5, 0x06_b0fc], establishment),
    method(ACTIVATION, 74, 0x2bf6_366f_e7e3_e84e, &[0x06_b13b, 0x06_b153], activation),
    method(CREATION_DESCRIPTION, 54, 0xa095_f8fd_7f67_e4fa, &[0x08_a5b2], creation_description),
    method(PROCESS_CREATION, 154, 0xd65b_1b52_854f_1163, &[0x08_a9aa], process_creation),
    method(PROCESS_UPDATE, 85, 0x69db_0378_6855_6529, &[0x08_ac8f], process_update),
    method(UPDATE_MASK, 166, 0xf628_0a9a_6545_0009, &[0x08_ae01, 0x08_ae32, 0x08_ae39, 0x08_ae5a], update_mask),
];

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

/// `test`, `and`, `or` or `xor` of a byte.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

/// `test al,al`, the answer of a callee.
fn test_al(cpu: &mut CpuAbi) -> bool {
    let al = cpu.eax as u8;
    logic8(cpu, al);
    al != 0
}

/// `test` of a register against itself; whether it is nonzero.
fn test(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value);
    value != 0
}

/// `cmp a,b`; whether they are equal.
fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

/// `cmp a,b` for `jl`.
fn less(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) < (b as i32)
}

/// `cmp a,b` for `jle`.
fn at_most(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) <= (b as i32)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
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

/// The flags of a shift by a nonzero count: AF, and OF past one, undefined.
fn shifted(cpu: &mut CpuAbi, result: u32, carry: u32, overflow: u32, count: u32) -> u32 {
    logic_flags(cpu, result);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= overflow << 11;
    } else {
        cpu.eflags_defined &= !0x800;
    }
    result
}

fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = value << count;
    let carry = value >> (32 - count) & 1;
    shifted(cpu, result, carry, result >> 31 ^ carry, count)
}

fn shr(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let carry = value >> (count - 1) & 1;
    shifted(cpu, value >> count, carry, value >> 31, count)
}

/// The stack word `at` bytes above ESP.
fn local(cpu: &CpuAbi, at: u32) -> u32 {
    cpu.esp.wrapping_add(at)
}

/// The stack word `at` bytes above ESP, read.
fn arg(cpu: &CpuAbi, mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    mem.u32(local(cpu, at))
}

fn string_step(cpu: &CpuAbi, width: u32) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        width.wrapping_neg()
    } else {
        width
    }
}

/// `rep movsd` or, `width` one, `rep movsb`.
fn copy(cpu: &mut CpuAbi, mem: &mut Guest, width: u32) -> Done {
    let step = string_step(cpu, width);
    while cpu.ecx != 0 {
        if width == 4 {
            let value = mem.u32(cpu.esi)?;
            mem.set_u32(cpu.edi, value)?;
        } else {
            let value = mem.u8(cpu.esi)?;
            mem.set_u8(cpu.edi, value)?;
        }
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep movsd` then `rep movsb` for the `size` in ECX and EBX or EDX.
fn copy_tail(cpu: &mut CpuAbi, mem: &mut Guest, size: u32) -> Done {
    cpu.ecx = shr(cpu, cpu.ecx, 2);
    copy(cpu, mem, 4)?;
    cpu.ecx = size & 3;
    logic_flags(cpu, cpu.ecx);
    copy(cpu, mem, 1)
}

/// `rep stosd` or, `width` one, `rep stosb`.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest, width: u32) -> Done {
    let step = string_step(cpu, width);
    while cpu.ecx != 0 {
        if width == 4 {
            mem.set_u32(cpu.edi, cpu.eax)?;
        } else {
            mem.set_u8(cpu.edi, cpu.eax as u8)?;
        }
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// Pushes the out slot and calls the iterator at the two words above it.
fn walk(cpu: &mut CpuAbi, mem: &mut Guest, out: u32, resume: u32) -> Step {
    push(cpu, mem, out)?;
    cpu.esi = out.wrapping_add(4);
    mem.call(cpu, ITERATOR_NEXT, resume)
}

/// `sub esp,0Ch; push esi; push edi; mov edi,eax`.
fn world_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.esp = sub(cpu, cpu.esp, 0xc);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    Ok(())
}

/// The first client view: an iterator over the flags of `0Ah`, its out slot
/// cleared.
fn first_client(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.eax = local(cpu, 8);
    mem.set_u32(local(cpu, 8), 0)?;
    mem.set_u32(local(cpu, 0xc), 0xa)?;
    mem.set_u32(local(cpu, 0x10), 0)?;
    walk(cpu, mem, cpu.eax, resume)
}

/// `pop edi; pop esi; add esp,0Ch; ret n`.
fn world_return(cpu: &mut CpuAbi, mem: &mut Guest, cleanup: u32) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, cleanup)
}

fn update_views(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            UPDATE_VIEWS => {
                world_frame(cpu, mem)?;
                cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
                cpu.esi = 3;
                if cmp(cpu, cpu.eax, 3) || cmp(cpu, cpu.eax, 5) {
                    0x06_8f93
                } else {
                    if initiating(cpu, mem)? {
                        cpu.eax = cpu.edi;
                        return mem.call(cpu, JOIN_INITIATE, 0x06_8f65);
                    }
                    0x06_8f65
                }
            }
            0x06_8f65 => {
                if cmp(cpu, mem.u32(cpu.edi.wrapping_add(0x18))?, cpu.esi) {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, JOIN_PROGRESS, 0x06_8f71);
                }
                0x06_8f71
            }
            0x06_8f71 => {
                if cmp(cpu, mem.u32(cpu.edi.wrapping_add(0x18))?, 4) {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, AUTHORITY_ACTIVE, 0x06_8f7e);
                }
                0x06_8f7e
            }
            0x06_8f7e => {
                if cmp(cpu, mem.u32(cpu.edi.wrapping_add(0x18))?, 5) {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, AUTHORITY_HANDOFF, 0x06_8f8b);
                }
                0x06_8f8b
            }
            0x06_8f8b => {
                push(cpu, mem, cpu.edi)?;
                return mem.call(cpu, PLAYER_ACTIVATION, 0x06_8f91);
            }
            // The other role's states.
            0x06_8f93 => {
                if initiating(cpu, mem)? {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, CLIENT_INITIATE, 0x06_8fb0);
                }
                0x06_8fb0
            }
            0x06_8fb0 => {
                if cmp(cpu, mem.u32(cpu.edi.wrapping_add(0x18))?, cpu.esi) {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, CLIENT_PROGRESS, 0x06_8fbc);
                }
                0x06_8fbc
            }
            0x06_8fbc => {
                cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
                if !(cmp(cpu, cpu.eax, 4) || cmp(cpu, cpu.eax, 1)) {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, CLIENT_FAILURE, 0x06_8fd0);
                }
                0x06_8fd0
            }
            0x06_8fd0 => {
                cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
                let low = less(cpu, cpu.eax, 4);
                if !low && at_most(cpu, cpu.eax, 6) || cmp(cpu, cpu.eax, cpu.esi) {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, CLIENT_DISCONNECTION, 0x06_8fe8);
                }
                0x06_8fe8
            }
            0x06_8fe8 => {
                push(cpu, mem, 0)?;
                cpu.eax = cpu.edi;
                return mem.call(cpu, ACKNOWLEDGEMENTS, 0x06_8ff1);
            }
            // Every view's periodic update.
            0x06_8f91 | 0x06_8ff1 => {
                cpu.eax = local(cpu, 8);
                push(cpu, mem, cpu.eax)?;
                cpu.esi = local(cpu, 0x10);
                mem.set_u32(local(cpu, 0x10), NONE)?;
                mem.set_u32(local(cpu, 0x14), 0)?;
                return mem.call(cpu, ITERATOR_NEXT, 0x06_900f);
            }
            0x06_900f | 0x06_902a => {
                if !test_al(cpu) {
                    return world_return(cpu, mem, 0);
                }
                cpu.eax = arg(cpu, mem, 8)?;
                return mem.call(cpu, VIEW_PERIODIC, 0x06_901c);
            }
            0x06_901c => {
                cpu.ecx = local(cpu, 8);
                return walk(cpu, mem, cpu.ecx, 0x06_902a);
            }
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// Whether the state at `+18h` takes the initiate step: not 4, 5, 6, 3 or 1.
fn initiating(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
    let low = less(cpu, cpu.eax, 4);
    Ok(!(!low && at_most(cpu, cpu.eax, 6) || cmp(cpu, cpu.eax, cpu.esi) || cmp(cpu, cpu.eax, 1)))
}

/// Two stack arguments, the players' inputs and the action update, which gets
/// the masks of the players and actors that have actions.
fn build_actions(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            BUILD_ACTIONS => {
                cpu.esp = sub(cpu, cpu.esp, 0x44);
                push(cpu, mem, cpu.ebx)?;
                cpu.ebx = arg(cpu, mem, 0x4c)?;
                push(cpu, mem, cpu.ebp)?;
                push(cpu, mem, cpu.esi)?;
                cpu.esi = 0;
                logic_flags(cpu, 0);
                push(cpu, mem, cpu.edi)?;
                cpu.edi = arg(cpu, mem, 0x5c)?;
                mem.set_u32(cpu.edi.wrapping_add(8), 0)?;
                mem.set_u32(cpu.edi.wrapping_add(0x5cc), 0)?;
                cpu.ebx = add(cpu, cpu.ebx, 0x7c);
                cpu.ebp = cpu.edi.wrapping_add(0xc);
                0x06_9130
            }
            0x06_9130 => {
                if !cmp(cpu, mem.u32(cpu.ebx)?, NONE) {
                    push(cpu, mem, cpu.ebp)?;
                    push(cpu, mem, cpu.ebx)?;
                    return mem.call(cpu, PLAYER_ACTION, 0x06_913c);
                }
                0x06_914c
            }
            0x06_913c => {
                if test_al(cpu) {
                    cpu.ecx = cpu.esi;
                    cpu.eax = shl(cpu, 1, cpu.ecx);
                    let at = cpu.edi.wrapping_add(8);
                    let mask = mem.u32(at)? | cpu.eax;
                    logic_flags(cpu, mask);
                    mem.set_u32(at, mask)?;
                }
                0x06_914c
            }
            0x06_914c => {
                cpu.esi = inc(cpu, cpu.esi);
                cpu.ebp = add(cpu, cpu.ebp, 0x5c);
                cpu.ebx = add(cpu, cpu.ebx, 0x88);
                if less(cpu, cpu.esi, 0x10) {
                    0x06_9130
                } else {
                    cpu.ebp = arg(cpu, mem, 0x58)?;
                    cpu.ebp = add(cpu, cpu.ebp, 0x84);
                    mem.set_u32(local(cpu, 0x10), 0x10)?;
                    0x06_9170
                }
            }
            // A remote player's queued action, taken from its view.
            0x06_9170 => {
                if cmp(cpu, mem.u32(cpu.ebp.wrapping_sub(8))?, NONE)
                    || !cmp(cpu, mem.u32(cpu.ebp)?, 4)
                {
                    0x06_91e5
                } else {
                    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x18))?;
                    cpu.ebx = cpu.ebp.wrapping_add(0x10);
                    push(cpu, mem, cpu.ecx)?;
                    return mem.call(cpu, VIEW_BY_MACHINE, 0x06_9188);
                }
            }
            0x06_9188 => {
                if queued_action(cpu, mem)? {
                    return mem.call(cpu, ACTION_PENDING, 0x06_91d3);
                }
                0x06_91e5
            }
            0x06_91d3 => {
                if test_al(cpu) {
                    cpu.ecx = mem.u32(cpu.ebp.wrapping_sub(4))?;
                    cpu.eax = cpu.ebx;
                    return mem.call(cpu, QUEUED_ACTION, 0x06_91e1);
                }
                0x06_91e1
            }
            0x06_91e1 => {
                cpu.edi = arg(cpu, mem, 0x5c)?;
                0x06_91e5
            }
            0x06_91e5 => {
                cpu.eax = arg(cpu, mem, 0x10)?;
                cpu.ebp = add(cpu, cpu.ebp, 0x88);
                cpu.eax = dec(cpu, cpu.eax);
                mem.set_u32(local(cpu, 0x10), cpu.eax)?;
                if cpu.eax != 0 {
                    0x06_9170
                } else {
                    cpu.ebx = arg(cpu, mem, 0x58)?;
                    cpu.esi = 0;
                    logic_flags(cpu, 0);
                    cpu.ebx = add(cpu, cpu.ebx, 0x8fc);
                    cpu.ebp = cpu.edi.wrapping_add(0x5d0);
                    cpu.edi = add(cpu, cpu.edi, 0x610);
                    0x06_9212
                }
            }
            0x06_9212 => {
                if !cmp(cpu, mem.u32(cpu.ebx)?, NONE) {
                    push(cpu, mem, cpu.edi)?;
                    push(cpu, mem, cpu.ebp)?;
                    push(cpu, mem, cpu.ebx)?;
                    return mem.call(cpu, ACTOR_ACTION, 0x06_921f);
                }
                0x06_9236
            }
            0x06_921f => {
                if test_al(cpu) {
                    cpu.eax = arg(cpu, mem, 0x5c)?;
                    cpu.ecx = cpu.esi;
                    cpu.edx = shl(cpu, 1, cpu.ecx);
                    let at = cpu.eax.wrapping_add(0x5cc);
                    let mask = mem.u32(at)? | cpu.edx;
                    logic_flags(cpu, mask);
                    mem.set_u32(at, mask)?;
                }
                0x06_9236
            }
            0x06_9236 => {
                cpu.esi = inc(cpu, cpu.esi);
                cpu.ebp = add(cpu, cpu.ebp, 4);
                cpu.edi = add(cpu, cpu.edi, 0x7c);
                cpu.ebx = add(cpu, cpu.ebx, 0x90);
                if less(cpu, cpu.esi, 0x10) {
                    0x06_9212
                } else {
                    cpu.edi = pop(cpu, mem)?;
                    cpu.esi = pop(cpu, mem)?;
                    cpu.ebp = pop(cpu, mem)?;
                    cpu.ebx = pop(cpu, mem)?;
                    cpu.esp = add(cpu, cpu.esp, 0x44);
                    return mem.ret(cpu, 8);
                }
            }
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// Takes the view's action for this player, if one is queued, onto the stack
/// for its check.
fn queued_action(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    if !test(cpu, cpu.eax) {
        return Ok(false);
    }
    cpu.edx = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.edx = add(cpu, cpu.edx, 0x5098);
    if cpu.edx == 0 {
        return Ok(false);
    }
    cpu.ecx = mem.u32(cpu.ebp.wrapping_sub(8))?;
    cpu.ebx = mem.u32(cpu.edx.wrapping_add(0x71c))?;
    cpu.eax = shl(cpu, 1, cpu.ecx);
    if !test(cpu, cpu.eax & cpu.ebx) {
        return Ok(false);
    }
    cpu.ecx = shl(cpu, cpu.ecx, 6);
    cpu.esi = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x720);
    cpu.eax = !cpu.eax & cpu.ebx;
    logic_flags(cpu, cpu.eax);
    cpu.ecx = 0x10;
    cpu.edi = local(cpu, 0x14);
    copy(cpu, mem, 4)?;
    cpu.ebx = local(cpu, 0x14);
    mem.set_u32(cpu.edx.wrapping_add(0x71c), cpu.eax)?;
    Ok(true)
}

/// ECX the world, EDX the out flag; EAX the updates its mode allows.
fn time_available(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = 0;
    logic_flags(cpu, 0);
    push(cpu, mem, cpu.ebx)?;
    mem.set_u8(cpu.edx, 0)?;
    set_low8(&mut cpu.ebx, mem.u8(cpu.ecx.wrapping_add(0x24))?);
    logic8(cpu, cpu.ebx as u8);
    push(cpu, mem, cpu.esi)?;
    if cpu.ebx as u8 != 0 {
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(8))?;
        cpu.eax = 0x7fff_ffff;
        cpu.esi = dec(cpu, cpu.esi);
        let target = mem.u32(AVAILABLE_TABLE.wrapping_add(cpu.esi.wrapping_mul(4)))?;
        match target {
            0x06_931d => {
                cpu.esi = pop(cpu, mem)?;
                cpu.eax = cpu.ecx;
                cpu.ebx = pop(cpu, mem)?;
                return Ok(TransferAbi::jump(MAXIMUM_UPDATES));
            }
            0x06_9326 => {
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x1210))?;
                let from = mem.u32(cpu.ecx.wrapping_add(0x120c))?;
                cpu.eax = sub(cpu, cpu.eax, from);
                cpu.eax = inc(cpu, cpu.eax);
                mem.set_u8(cpu.edx, 1)?;
            }
            0x06_9336 => {}
            other => return Ok(TransferAbi::jump(other)),
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ESI the world, AL whether updates run immediately: pumps until none are
/// available.
fn immediate_update(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            IMMEDIATE_UPDATE => {
                logic8(cpu, cpu.eax as u8);
                mem.set_u8(cpu.esi.wrapping_add(0x25), cpu.eax as u8)?;
                if cpu.eax as u8 == 0 {
                    0x06_938a
                } else {
                    0x06_9357
                }
            }
            0x06_9357 | 0x06_9388 => {
                set_low8(&mut cpu.eax, mem.u8(cpu.esi.wrapping_add(0x24))?);
                if test_al(cpu) {
                    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
                    cpu.eax = dec(cpu, cpu.eax);
                    let at = IMMEDIATE_TABLE.wrapping_add(cpu.eax.wrapping_mul(4));
                    mem.u32(at)?
                } else {
                    0x06_938a
                }
            }
            0x06_9369 => {
                cpu.eax = cpu.esi;
                return mem.call(cpu, MAXIMUM_UPDATES, 0x06_9370);
            }
            0x06_9372 => {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x1210))?;
                let from = mem.u32(cpu.esi.wrapping_add(0x120c))?;
                cpu.eax = sub(cpu, cpu.eax, from);
                cpu.eax = inc(cpu, cpu.eax);
                0x06_937f
            }
            0x06_9370 | 0x06_937f => {
                test(cpu, cpu.eax);
                if cpu.eax as i32 <= 0 {
                    0x06_938a
                } else {
                    0x06_9383
                }
            }
            0x06_9383 => return mem.call(cpu, PUMP, 0x06_9388),
            0x06_938a => return mem.ret(cpu, 0),
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// EAX the world: the updates the slowest client view can still take, with an
/// update sent to each client view.
fn maximum_updates(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            MAXIMUM_UPDATES => {
                push(cpu, mem, cpu.ebp)?;
                cpu.ebp = cpu.esp;
                cpu.esp &= !7;
                logic_flags(cpu, cpu.esp);
                cpu.esp = sub(cpu, cpu.esp, 0x1c);
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                cpu.edi = cpu.eax;
                cpu.eax = 0;
                logic_flags(cpu, 0);
                for at in [0x18, 0x1c, 0x24] {
                    mem.set_u32(local(cpu, at), 0)?;
                }
                cpu.eax = local(cpu, 0x14);
                cpu.ebx = 0x7fff_ffff;
                push(cpu, mem, cpu.eax)?;
                cpu.esi = local(cpu, 0x24);
                mem.set_u32(local(cpu, 0x14), cpu.ebx)?;
                mem.set_u32(local(cpu, 0x24), 4)?;
                return mem.call(cpu, ITERATOR_NEXT, 0x06_97cb);
            }
            0x06_97cb => {
                if test_al(cpu) {
                    0x06_97d0
                } else {
                    0x06_9824
                }
            }
            0x06_97d0 => {
                cpu.ecx = arg(cpu, mem, 0x14)?;
                set_low8(&mut cpu.eax, mem.u8(cpu.ecx.wrapping_add(0x78))?);
                if test_al(cpu) {
                    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x84))?;
                    if less(cpu, cpu.eax, cpu.ebx) {
                        mem.set_u32(local(cpu, 0x18), cpu.ecx)?;
                        cpu.ebx = cpu.eax;
                    }
                }
                cpu.ecx = local(cpu, 0x14);
                push(cpu, mem, cpu.ecx)?;
                cpu.esi = local(cpu, 0x24);
                return mem.call(cpu, ITERATOR_NEXT, 0x06_97f9);
            }
            0x06_97f9 => {
                if test_al(cpu) {
                    0x06_97d0
                } else {
                    cpu.eax = arg(cpu, mem, 0x18)?;
                    if test(cpu, cpu.eax) {
                        let behind = mem.u32(cpu.edi.wrapping_add(0x28))?;
                        cpu.ebx = sub(cpu, cpu.ebx, behind);
                        cpu.ebx = add(cpu, cpu.ebx, 0x81);
                        test(cpu, cpu.ebx);
                        if cpu.ebx as i32 > 0 {
                            mem.set_u32(local(cpu, 0x10), cpu.ebx)?;
                        } else {
                            mem.set_u32(local(cpu, 0x10), 0)?;
                            mem.set_u32(local(cpu, 0x1c), cpu.eax)?;
                        }
                    }
                    0x06_9824
                }
            }
            0x06_9824 => {
                cpu.edx = local(cpu, 0x18);
                push(cpu, mem, cpu.edx)?;
                cpu.esi = local(cpu, 0x24);
                mem.set_u32(local(cpu, 0x24), 4)?;
                mem.set_u32(local(cpu, 0x28), 0)?;
                return mem.call(cpu, ITERATOR_NEXT, 0x06_9842);
            }
            0x06_9842 | 0x06_986e => {
                if test_al(cpu) {
                    cpu.esi = arg(cpu, mem, 0x18)?;
                    let limiting = cmp(cpu, cpu.esi, arg(cpu, mem, 0x1c)?);
                    set_low8(&mut cpu.ebx, u8::from(limiting));
                    return mem.call(cpu, SEND_UPDATE, 0x06_9860);
                }
                cpu.eax = arg(cpu, mem, 0x10)?;
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                cpu.esp = cpu.ebp;
                cpu.ebp = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            0x06_9860 => {
                cpu.eax = local(cpu, 0x18);
                push(cpu, mem, cpu.eax)?;
                cpu.esi = local(cpu, 0x24);
                return mem.call(cpu, ITERATOR_NEXT, 0x06_986e);
            }
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// EAX the world.
fn join_initiate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        JOIN_INITIATE => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            if cmp(cpu, mem.u32(cpu.esi.wrapping_add(8))?, 1) {
                push(cpu, mem, 0)?;
                cpu.eax = cpu.esi;
                mem.call(cpu, STATE_JOINING, 0x06_9c62)
            } else {
                cpu.eax = mem.u32(cpu.esi)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x1c))?;
                push(cpu, mem, cpu.ecx)?;
                cpu.eax = cpu.esi;
                mem.call(cpu, STATE_JOINING, 0x06_9c76)
            }
        }
        0x06_9c62 => mem.call(cpu, STATE_ACTIVE, 0x06_9c67),
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// The milliseconds clock, when it is fixed for the frame.
fn fixed_clock(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    set_low8(&mut cpu.eax, mem.u8(FIXED_CLOCK)?);
    Ok(test_al(cpu))
}

/// EAX the world: moves each peer's view toward established, and the world to
/// active once all are or the time is up.
fn join_progress(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            JOIN_PROGRESS => {
                cpu.esp = sub(cpu, cpu.esp, 0xc);
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.ebp)?;
                push(cpu, mem, cpu.esi)?;
                cpu.esi = cpu.eax;
                cpu.eax = mem.u32(cpu.esi)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x1c))?;
                set_low8(&mut cpu.eax, mem.u8(FIXED_CLOCK)?);
                cpu.ebx = 0;
                cpu.ebp = 0;
                logic_flags(cpu, 0);
                sub_flags(cpu, cpu.eax & 0xff, 0, 8);
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(cpu.esi.wrapping_add(0x1c))?;
                mem.set_u32(local(cpu, 0x14), cpu.ecx)?;
                mem.set_u32(local(cpu, 0x10), 0)?;
                if cpu.eax as u8 != 0 {
                    cpu.eax = mem.u32(FIXED_TIME)?;
                    0x06_9cb2
                } else {
                    return mem.call(cpu, MILLISECONDS, 0x06_9cb2);
                }
            }
            0x06_9cb2 => {
                cpu.eax = sub(cpu, cpu.eax, cpu.edi);
                mem.set_u32(local(cpu, 0x18), cpu.eax)?;
                0x06_9cc0
            }
            0x06_9cc0 => {
                cpu.edx = arg(cpu, mem, 0x14)?;
                cpu.ecx = cpu.ebx;
                cpu.edi = shl(cpu, 1, cpu.ecx);
                if !test(cpu, cpu.edx & cpu.edi)
                    || cmp(cpu, cpu.ebx, mem.u32(cpu.esi.wrapping_add(0x14))?)
                {
                    0x06_9d16
                } else {
                    cpu.eax = cpu.esi;
                    return mem.call(cpu, CLIENT_VIEW, 0x06_9cdd);
                }
            }
            0x06_9cdd => {
                cpu.ebp |= cpu.edi;
                logic_flags(cpu, cpu.ebp);
                if !test(cpu, cpu.eax) {
                    0x06_9d16
                } else {
                    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x28))?;
                    if test(cpu, cpu.ecx) {
                        0x06_9d16
                    } else {
                        match joining_step(cpu, mem)? {
                            Some(next) => next,
                            None => {
                                cpu.ecx = cpu.esi;
                                return mem.call(cpu, JOINING_VIEW, 0x06_9d03);
                            }
                        }
                    }
                }
            }
            // The view is ready.
            0x06_9d03 => {
                if test(cpu, cpu.eax) {
                    let ready = arg(cpu, mem, 0x10)? | cpu.edi;
                    logic_flags(cpu, ready);
                    mem.set_u32(local(cpu, 0x10), ready)?;
                }
                0x06_9d16
            }
            0x06_9d16 => {
                cpu.ebx = inc(cpu, cpu.ebx);
                if less(cpu, cpu.ebx, 0x10) {
                    0x06_9cc0
                } else {
                    cpu.eax = arg(cpu, mem, 0x10)?;
                    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x20))?;
                    cpu.eax = !cpu.eax;
                    cpu.ecx &= cpu.eax;
                    logic_flags(cpu, cpu.ecx);
                    let mut timed_out = !test(cpu, cpu.ebp & cpu.ecx);
                    if !timed_out {
                        cpu.edx = arg(cpu, mem, 0x18)?;
                        timed_out = !less(cpu, cpu.edx, mem.u32(ESTABLISH_TIMEOUT)?);
                    }
                    if timed_out {
                        return mem.call(cpu, STATE_ACTIVE, 0x06_9d3c);
                    }
                    0x06_9d3c
                }
            }
            0x06_9d3c => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                cpu.esp = add(cpu, cpu.esp, 0xc);
                return mem.ret(cpu, 0);
            }
            0x06_9d0d => {
                cpu.ecx = cpu.eax;
                cpu.edx = cpu.esi;
                return mem.call(cpu, ESTABLISHING_VIEW, 0x06_9d16);
            }
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// Which step a view that has no failure takes next: establish it, or skip
/// it, or (none) poll a ready one.
fn joining_step(cpu: &mut CpuAbi, mem: &Guest) -> Result<Option<u32>, GuestFault> {
    if cmp(cpu, mem.u32(cpu.eax.wrapping_add(0x3c))?, NONE) {
        return Ok(Some(0x06_9d0d));
    }
    set_low8(&mut cpu.ecx, mem.u8(cpu.eax.wrapping_add(0x75))?);
    logic8(cpu, cpu.ecx as u8);
    if cpu.ecx as u8 == 0 {
        return Ok(Some(0x06_9d0d));
    }
    let wanted = test(cpu, mem.u32(cpu.esi.wrapping_add(0x20))? & cpu.edi);
    Ok((!wanted).then_some(0x06_9d16))
}

/// EAX the world.
fn authority_active(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            AUTHORITY_ACTIVE => {
                cpu.esp = sub(cpu, cpu.esp, 0xc);
                push(cpu, mem, cpu.edi)?;
                cpu.edi = cpu.eax;
                if cmp(cpu, mem.u32(cpu.edi.wrapping_add(8))?, 1) {
                    0x06_9dca
                } else {
                    push(cpu, mem, cpu.esi)?;
                    cpu.eax = local(cpu, 8);
                    push(cpu, mem, cpu.eax)?;
                    cpu.esi = local(cpu, 0x10);
                    mem.set_u32(local(cpu, 0x10), 0x14)?;
                    mem.set_u32(local(cpu, 0x14), 0)?;
                    return mem.call(cpu, ITERATOR_NEXT, 0x06_9d7b);
                }
            }
            0x06_9d7b | 0x06_9dc5 => {
                if test_al(cpu) {
                    0x06_9d80
                } else {
                    cpu.esi = pop(cpu, mem)?;
                    0x06_9dca
                }
            }
            0x06_9d80 => {
                cpu.eax = arg(cpu, mem, 8)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x28))?;
                if test(cpu, cpu.ecx) {
                    0x06_9db7
                } else {
                    set_low8(&mut cpu.ecx, mem.u8(cpu.eax.wrapping_add(0x78))?);
                    logic8(cpu, cpu.ecx as u8);
                    if cpu.ecx as u8 != 0 || cmp(cpu, mem.u32(cpu.eax.wrapping_add(0x2c))?, 5) {
                        0x06_9db7
                    } else if cmp(cpu, mem.u32(cpu.eax.wrapping_add(0x3c))?, NONE) {
                        0x06_9dae
                    } else {
                        set_low8(&mut cpu.ecx, mem.u8(cpu.eax.wrapping_add(0x75))?);
                        logic8(cpu, cpu.ecx as u8);
                        if cpu.ecx as u8 == 0 {
                            0x06_9dae
                        } else {
                            cpu.ecx = cpu.edi;
                            return mem.call(cpu, JOINING_VIEW, 0x06_9dac);
                        }
                    }
                }
            }
            0x06_9dae => {
                cpu.ecx = cpu.eax;
                cpu.edx = cpu.edi;
                return mem.call(cpu, ESTABLISHING_VIEW, 0x06_9db7);
            }
            0x06_9dac | 0x06_9db7 => {
                cpu.ecx = local(cpu, 8);
                push(cpu, mem, cpu.ecx)?;
                cpu.esi = local(cpu, 0x10);
                return mem.call(cpu, ITERATOR_NEXT, 0x06_9dc5);
            }
            0x06_9dca => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esp = add(cpu, cpu.esp, 0xc);
                return mem.ret(cpu, 0);
            }
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// EAX the world.
fn client_initiate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CLIENT_INITIATE => {
            world_frame(cpu, mem)?;
            first_client(cpu, mem, 0x06_9edd)
        }
        0x06_9edd => {
            cpu.ecx = arg(cpu, mem, 8)?;
            if test(cpu, cpu.ecx) && !cmp(cpu, mem.u32(cpu.ecx.wrapping_add(0x3c))?, NONE) {
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x28))?;
                if !test(cpu, cpu.eax) {
                    push(cpu, mem, NONE)?;
                    push(cpu, mem, 1)?;
                    return mem.call(cpu, VIEW_MODE, 0x06_9efb);
                }
            }
            world_return(cpu, mem, 0)
        }
        0x06_9efb => {
            push(cpu, mem, 0)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, STATE_JOINING, 0x06_9f04)
        }
        _ => world_return(cpu, mem, 0),
    }
}

/// EAX the world: active once the authority's view is, disconnected once the
/// time is up.
fn client_progress(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            CLIENT_PROGRESS => {
                world_frame(cpu, mem)?;
                return first_client(cpu, mem, 0x06_9f3d);
            }
            0x06_9f3d => {
                cpu.eax = arg(cpu, mem, 8)?;
                if !test(cpu, cpu.eax) {
                    0x06_9f7d
                } else {
                    set_low8(&mut cpu.ecx, mem.u8(cpu.eax.wrapping_add(0x78))?);
                    logic8(cpu, cpu.ecx as u8);
                    if cpu.ecx as u8 != 0 {
                        cpu.esi = cpu.edi;
                        return mem.call(cpu, STATE_ACTIVE, 0x06_9f53);
                    }
                    let fixed = fixed_clock(cpu, mem)?;
                    cpu.esi = mem.u32(cpu.edi.wrapping_add(0x1c))?;
                    if !fixed {
                        return mem.call(cpu, MILLISECONDS, 0x06_9f71);
                    }
                    cpu.eax = mem.u32(FIXED_TIME)?;
                    0x06_9f71
                }
            }
            0x06_9f71 => {
                cpu.ecx = mem.u32(ESTABLISH_TIMEOUT)?;
                cpu.eax = sub(cpu, cpu.eax, cpu.esi);
                if less(cpu, cpu.eax, cpu.ecx) {
                    0x06_9f82
                } else {
                    0x06_9f7d
                }
            }
            0x06_9f7d => return mem.call(cpu, DISCONNECT, 0x06_9f82),
            0x06_9f53 | 0x06_9f82 => return world_return(cpu, mem, 0),
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// EAX the world: disconnects after too many failures or too long.
fn client_failure(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            CLIENT_FAILURE => {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                cpu.edi = cpu.eax;
                let fixed = fixed_clock(cpu, mem)?;
                cpu.esi = mem.u32(cpu.edi.wrapping_add(0x34))?;
                if !fixed {
                    return mem.call(cpu, MILLISECONDS, 0x06_9fac);
                }
                cpu.eax = mem.u32(FIXED_TIME)?;
                0x06_9fac
            }
            0x06_9fac => {
                cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x30))?;
                let mut over = !less(cpu, cpu.ecx, mem.u32(RETRY_LIMIT)?);
                if !over {
                    cpu.ecx = mem.u32(RETRY_TIMEOUT)?;
                    cpu.eax = sub(cpu, cpu.eax, cpu.esi);
                    over = !less(cpu, cpu.eax, cpu.ecx);
                }
                if over {
                    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
                    cpu.esi = 1;
                    if !cmp(cpu, cpu.eax, 1) {
                        return mem.call(cpu, DISCONNECT, 0x06_9fd4);
                    }
                }
                0x06_9fdb
            }
            0x06_9fd4 => {
                cpu.eax = cpu.edi;
                return mem.call(cpu, STATE_INTERNAL, 0x06_9fdb);
            }
            0x06_9fdb => {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// EAX the world.
fn client_disconnection(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CLIENT_DISCONNECTION => {
            world_frame(cpu, mem)?;
            first_client(cpu, mem, 0x06_a00d)
        }
        0x06_a00d => {
            cpu.eax = arg(cpu, mem, 8)?;
            if test(cpu, cpu.eax) {
                let mut live = !cmp(cpu, mem.u32(cpu.eax.wrapping_add(0x3c))?, NONE);
                if live {
                    set_low8(&mut cpu.ecx, mem.u8(cpu.eax.wrapping_add(0x75))?);
                    logic8(cpu, cpu.ecx as u8);
                    live = cpu.ecx as u8 != 0;
                }
                if live || cmp(cpu, mem.u32(cpu.edi.wrapping_add(0x18))?, 3) {
                    return world_return(cpu, mem, 0);
                }
            }
            mem.call(cpu, DISCONNECT, 0x06_a02d)
        }
        _ => world_return(cpu, mem, 0),
    }
}

/// ECX the view, EDX the world.
fn establishing_view(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != ESTABLISHING_VIEW {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x2c))?;
    if cmp(cpu, cpu.eax, 2) {
        return mem.ret(cpu, 0);
    }
    let first = cmp(cpu, cpu.eax, 1);
    push(cpu, mem, cpu.esi)?;
    if first {
        if cmp(cpu, mem.u32(cpu.ecx.wrapping_add(0x34))?, cpu.eax) {
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x38))?;
            push(cpu, mem, cpu.eax)?;
            cpu.esi = cpu.eax.wrapping_add(1);
            push(cpu, mem, 2)?;
            mem.set_u32(cpu.edx.wrapping_add(0x38), cpu.esi)?;
            return mem.call(cpu, VIEW_MODE, 0x06_a2c4);
        }
        // Still 1 here: nothing to change.
        cmp(cpu, cpu.eax, 1);
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, NONE)?;
    push(cpu, mem, 1)?;
    mem.call(cpu, VIEW_MODE, 0x06_a2d4)
}

/// EDX the writer, EAX the offset, and on the stack the size and source.
fn write_compressed(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
    test(cpu, cpu.ecx);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = arg(cpu, mem, 8)?;
    mem.set_u8(local(cpu, 8), 0)?;
    let writing = cpu.ecx != 0
        && (cmp(cpu, cpu.ecx, 3) || cmp(cpu, cpu.ecx, 5))
        && !cmp(cpu, cpu.ecx, 4)
        && !cmp(cpu, cpu.ecx, 5);
    if writing {
        write_block(cpu, mem)?;
    }
    let byte_value = mem.u8(local(cpu, 8))?;
    set_low8(&mut cpu.eax, byte_value);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn write_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x1200))?;
    sub_flags(cpu, cpu.ecx, NONE, 32);
    push(cpu, mem, cpu.ebx)?;
    set_low8(&mut cpu.ebx, u8::from(cpu.ecx != NONE));
    logic8(cpu, cpu.ebx as u8);
    let expected = cpu.ebx as u8 != 0;
    cpu.ebx = pop(cpu, mem)?;
    if !expected || !cmp(cpu, cpu.ecx, cpu.eax) {
        return Ok(());
    }
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.edx.wrapping_add(0x1204))?;
    let fits = test(cpu, cpu.edi)
        && {
            test(cpu, cpu.eax);
            cpu.eax as i32 >= 0
        }
        && {
            test(cpu, cpu.ebp);
            cpu.ebp as i32 > 0
        }
        && {
            cpu.ecx = cpu.eax.wrapping_add(cpu.ebp);
            at_most(cpu, cpu.ecx, 0x4_0000)
        };
    if fits {
        cpu.edi = add(cpu, cpu.edi, cpu.eax);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = arg(cpu, mem, 0x14)?;
        cpu.ecx = cpu.ebp;
        cpu.eax = cpu.ecx;
        copy_tail(cpu, mem, cpu.eax)?;
        let at = cpu.edx.wrapping_add(0x1200);
        let offset = add(cpu, mem.u32(at)?, cpu.ebp);
        mem.set_u32(at, offset)?;
        mem.set_u8(local(cpu, 0x10), 1)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    Ok(())
}

/// Stack: the queue and the update to append; AL whether it was queued.
fn queue_update(mut pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    loop {
        pc = match pc {
            QUEUE_UPDATE => {
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.ebp)?;
                cpu.ebp = arg(cpu, mem, 0xc)?;
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(ALLOCATOR)?;
                cpu.ecx = mem.u32(cpu.esi)?;
                cpu.eax = mem.u32(cpu.ecx)?;
                cpu.ebx = 0;
                logic_flags(cpu, 0);
                return allocate(cpu, mem, 0x06_abad);
            }
            0x06_abad => {
                if !cmp(cpu, cpu.eax, cpu.ebx) {
                    0x06_abcb
                } else {
                    cpu.ecx = mem.u32(cpu.esi)?;
                    cpu.edx = mem.u32(cpu.ecx)?;
                    push(cpu, mem, cpu.ebx)?;
                    let target = mem.u32(cpu.edx.wrapping_add(0x28))?;
                    return mem.call(cpu, target, 0x06_abb9);
                }
            }
            0x06_abb9 => {
                cpu.ecx = mem.u32(cpu.esi)?;
                cpu.eax = mem.u32(cpu.ecx)?;
                return allocate(cpu, mem, 0x06_abc7);
            }
            0x06_abc7 => {
                if cmp(cpu, cpu.eax, cpu.ebx) {
                    0x06_ac28
                } else {
                    0x06_abcb
                }
            }
            0x06_abcb => {
                cpu.edx = mem.u32(cpu.esi.wrapping_add(4))?;
                cpu.edx = inc(cpu, cpu.edx);
                let failed = cmp(cpu, cpu.eax, cpu.ebx);
                mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
                if failed {
                    0x06_ac28
                } else {
                    append(cpu, mem)?;
                    return mem.ret(cpu, 8);
                }
            }
            0x06_ac28 => {
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                set_low8(&mut cpu.eax, cpu.ebx as u8);
                cpu.ebx = pop(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
            _ => return Ok(TransferAbi::jump(pc)),
        };
    }
}

/// `allocate(0x404c, 0, 0)` through the allocator's `+14h`.
fn allocate(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, 0x404c)?;
    let target = mem.u32(cpu.eax.wrapping_add(0x14))?;
    mem.call(cpu, target, resume)
}

/// Links the block in EAX at the queue's tail and copies the update into it.
fn append(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x121c))?;
    if cmp(cpu, cpu.ecx, cpu.ebx) {
        mem.set_u32(cpu.ebp.wrapping_add(0x1218), cpu.eax)?;
    } else {
        mem.set_u32(cpu.ecx.wrapping_add(0x4048), cpu.eax)?;
    }
    cpu.edx = arg(cpu, mem, 0x14)?;
    mem.set_u32(cpu.eax.wrapping_add(0x4048), cpu.ebx)?;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x1214))?;
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = inc(cpu, cpu.ecx);
    mem.set_u32(cpu.ebp.wrapping_add(0x1214), cpu.ecx)?;
    mem.set_u32(cpu.ebp.wrapping_add(0x121c), cpu.eax)?;
    cpu.edi = cpu.eax;
    cpu.ecx = 0x1012;
    cpu.esi = cpu.edx;
    copy(cpu, mem, 4)?;
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebp.wrapping_add(0x1210), cpu.ecx)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    Ok(())
}

/// ECX the world, AL whether the view established, and the view on the stack.
fn establishment(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ESTABLISHMENT => {
            cpu.esp = sub(cpu, cpu.esp, 0xc);
            logic8(cpu, cpu.eax as u8);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            if cpu.eax as u8 != 0 {
                push(cpu, mem, cpu.esi)?;
                return first_client(cpu, mem, 0x06_b0c1);
            }
        }
        0x06_b0c1 => {
            cpu.ecx = arg(cpu, mem, 0x18)?;
            let mine = cmp(cpu, cpu.ecx, arg(cpu, mem, 8)?);
            cpu.esi = pop(cpu, mem)?;
            if mine {
                set_low8(&mut cpu.eax, mem.u8(ACKNOWLEDGE)?);
                let pending = test_al(cpu);
                push(cpu, mem, 1)?;
                cpu.eax = cpu.edi;
                return if pending {
                    mem.set_u8(ACKNOWLEDGE, 0)?;
                    mem.call(cpu, ACKNOWLEDGEMENTS, 0x06_b0e5)
                } else {
                    mem.set_u8(ACTIVATE, 1)?;
                    mem.call(cpu, ACKNOWLEDGEMENTS, 0x06_b0fc)
                };
            }
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 4)
}

/// EAX the world, CL whether the view activated, and the view on the stack.
fn activation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ACTIVATION => {
            cpu.esp = sub(cpu, cpu.esp, 0xc);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            sub_flags(cpu, cpu.ecx & 0xff, 0, 8);
            if cpu.ecx as u8 != 0 {
                push(cpu, mem, cpu.esi)?;
                mem.set_u32(local(cpu, 8), 0)?;
                mem.set_u32(local(cpu, 0x10), 0)?;
                cpu.eax = local(cpu, 8);
                push(cpu, mem, cpu.eax)?;
                cpu.esi = local(cpu, 0x10);
                mem.set_u32(local(cpu, 0x10), 0xa)?;
                return mem.call(cpu, ITERATOR_NEXT, 0x06_b13b);
            }
        }
        0x06_b13b => {
            cpu.ecx = arg(cpu, mem, 0x18)?;
            let mine = cmp(cpu, cpu.ecx, arg(cpu, mem, 8)?);
            cpu.esi = pop(cpu, mem)?;
            if mine && cmp(cpu, mem.u32(cpu.edi.wrapping_add(0x18))?, 3) {
                cpu.eax = cpu.edi;
                return mem.call(cpu, CLIENT_PROGRESS, 0x06_b153);
            }
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 4)
}

/// Leaves the address of the entry for the handle in EAX there, from the
/// database in ECX, and returns its type's definition.
fn entry_of(cpu: &mut CpuAbi, mem: &Guest) -> Result<u32, GuestFault> {
    cpu.eax &= 0x3ff;
    logic_flags(cpu, cpu.eax);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.edx = mem.u16(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x18))? as i16 as u32;
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x14);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
    mem.u32(
        cpu.ecx
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(4),
    )
}

/// ECX the database; stack: the handle and three words for the definition's
/// `+28h`.
fn creation_description(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != CREATION_DESCRIPTION {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0x10);
    }
    cpu.eax = arg(cpu, mem, 4)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 0x14)?;
    cpu.ecx = entry_of(cpu, mem)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.eax)?;
    let target = mem.u32(cpu.edx.wrapping_add(0x28))?;
    mem.call(cpu, target, 0x08_a5b2)
}

/// ECX the database; stack: the handle, type, payload size in dwords, out
/// flags and the decoded creation record.
fn process_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != PROCESS_CREATION {
        logic8(cpu, cpu.eax as u8);
        cpu.edi = pop(cpu, mem)?;
        set_low8(&mut cpu.ecx, u8::from(cpu.eax as u8 != 0));
        mem.set_u8(cpu.esi.wrapping_add(6), cpu.ecx as u8)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 0x14);
    }
    for value in [cpu.ecx, cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
        push(cpu, mem, value)?;
    }
    cpu.edi = arg(cpu, mem, 0x28)?;
    cpu.eax = mem.u16(cpu.edi.wrapping_add(8))? as i16 as u32;
    cpu.ebx = mem.u16(cpu.edi)? as i16 as u32;
    cpu.ebp = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.edx = cpu.ecx;
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
    mem.set_u32(local(cpu, 0x28), cpu.eax)?;
    mem.set_u32(local(cpu, 0x10), cpu.ecx)?;
    cpu.ecx = arg(cpu, mem, 0x24)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.ecx = add(cpu, cpu.ecx, cpu.ecx);
    fill(cpu, mem, 4)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x10))?;
    cpu.edi = arg(cpu, mem, 0x18)?;
    cpu.eax = arg(cpu, mem, 0x1c)?;
    cpu.ecx = mem.u32(
        cpu.ecx
            .wrapping_add(cpu.eax.wrapping_mul(4))
            .wrapping_add(4),
    )?;
    cpu.esi = cpu.edi & 0x3ff;
    logic_flags(cpu, cpu.esi);
    cpu.esi = shl(cpu, cpu.esi, 5);
    cpu.esi = cpu.esi.wrapping_add(cpu.edx).wrapping_add(0x14);
    cpu.edx = arg(cpu, mem, 0x28)?;
    mem.set_u16(cpu.esi.wrapping_add(4), cpu.eax as u16)?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    mem.set_u8(cpu.esi.wrapping_add(6), 0)?;
    mem.set_u32(cpu.esi.wrapping_add(0xc), 0)?;
    mem.set_u8(cpu.esi.wrapping_add(7), 0)?;
    cpu.eax = arg(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.eax)?;
    for (at, value) in [
        (0x1c, cpu.eax),
        (0, cpu.edi),
        (8, NONE),
        (0x10, cpu.ebx),
        (0x14, cpu.ebp),
        (0x18, cpu.edx),
    ] {
        mem.set_u32(cpu.esi.wrapping_add(at), value)?;
    }
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x18))?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = arg(cpu, mem, 0x28)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.ebp;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.ebx;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    let target = mem.u32(cpu.edx.wrapping_add(0x58))?;
    mem.call(cpu, target, 0x08_a9aa)
}

/// ECX the database; stack: the handle, mask, an unused word and the decoded
/// update record, whose state is copied into the entry.
fn process_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != PROCESS_UPDATE {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 0x10);
    }
    cpu.eax = arg(cpu, mem, 4)?;
    let definition = entry_of(cpu, mem)?;
    cpu.edx = definition;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x18))?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = arg(cpu, mem, 0x18)?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.ebx = cpu.ecx;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(0x1c))?;
    copy_tail(cpu, mem, cpu.ebx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x1c))?;
    cpu.esi = mem.u32(cpu.edx)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x18))?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = arg(cpu, mem, 0x1c)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.edx;
    let target = mem.u32(cpu.esi.wrapping_add(0x5c))?;
    mem.call(cpu, target, 0x08_ac8f)
}

/// ECX the database and the handle on the stack; EAX the fields of the
/// entry's state that differ from the type's zero state.
fn update_mask(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        UPDATE_MASK => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp &= !7;
            logic_flags(cpu, cpu.esp);
            cpu.esp = sub(cpu, cpu.esp, 0x40c);
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
            cpu.eax &= 0x3ff;
            logic_flags(cpu, cpu.eax);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = shl(cpu, cpu.eax, 5);
            cpu.edx = mem.u16(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x18))? as i16 as u32;
            cpu.ebx = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x14);
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x10))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(
                cpu.eax
                    .wrapping_add(cpu.edx.wrapping_mul(4))
                    .wrapping_add(4),
            )?;
            cpu.edx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            let target = mem.u32(cpu.edx.wrapping_add(8))?;
            mem.call(cpu, target, 0x08_ae01)
        }
        0x08_ae01 => {
            cpu.ecx = cpu.eax;
            cpu.edx = cpu.ecx;
            cpu.ecx = shr(cpu, cpu.ecx, 2);
            mem.set_u32(local(cpu, 0x14), cpu.eax)?;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            cpu.edi = local(cpu, 0x18);
            fill(cpu, mem, 4)?;
            cpu.ecx = cpu.edx & 3;
            logic_flags(cpu, cpu.ecx);
            fill(cpu, mem, 1)?;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = local(cpu, 0x18);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x10))?;
            cpu.edi = cpu.edx;
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x14))?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.esi;
            let target = mem.u32(cpu.eax.wrapping_add(0x4c))?;
            mem.call(cpu, target, 0x08_ae32)
        }
        0x08_ae32 => {
            cpu.edx = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            let target = mem.u32(cpu.edx.wrapping_add(0x10))?;
            mem.call(cpu, target, 0x08_ae39)
        }
        0x08_ae39 => {
            cpu.ecx = cpu.eax;
            cpu.edx = shl(cpu, 1, cpu.ecx);
            cpu.ecx = local(cpu, 0x18);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edx = dec(cpu, cpu.edx);
            mem.set_u32(local(cpu, 0x18), cpu.edx)?;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.edx = local(cpu, 0x18);
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ecx = cpu.esi;
            let target = mem.u32(cpu.eax.wrapping_add(0x50))?;
            mem.call(cpu, target, 0x08_ae5a)
        }
        _ => {
            if test_al(cpu) {
                cpu.eax = arg(cpu, mem, 0x10)?;
            } else {
                cpu.eax = 0;
                logic_flags(cpu, 0);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = cpu.ebp;
            cpu.ebp = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep. Allocator and definition calls are through
/// vtables.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        AUTHORITY_HANDOFF,
        ITERATOR_NEXT,
        JOINING_VIEW,
        PLAYER_ACTIVATION,
        ACKNOWLEDGEMENTS,
        CLIENT_VIEW,
        VIEW_BY_MACHINE,
        DISCONNECT,
        STATE_INTERNAL,
        STATE_JOINING,
        STATE_ACTIVE,
        QUEUED_ACTION,
        PLAYER_ACTION,
        VIEW_PERIODIC,
        VIEW_MODE,
        SEND_UPDATE,
        ACTOR_ACTION,
        ACTION_PENDING,
        PUMP,
        MILLISECONDS,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|m| m.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown simulation world method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && method
                    .resumes
                    .iter()
                    .all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate simulation world method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected simulation world method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                (method.run)(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
