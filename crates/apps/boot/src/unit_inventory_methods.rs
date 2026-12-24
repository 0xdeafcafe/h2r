//! Retail's unit action callbacks (`unit_action_system`): seats and boarding,
//! melee, resurrection, berserk, leaping, posture and overheating. Registers,
//! flags, stack slots and guest memory are left as retail leaves them, and
//! every callee stays one guest call. A site binds only the whole retail body,
//! by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use runtime::{
    CpuAbi, Dispatch, Event, Guest, GuestFault, TransferAbi,
    events::{GuestException, StopReason},
    guest::{Access, FaultReason},
};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:unit_inventory";
pub(crate) const NAME: &str = "Unit action callback";

/// The object table; its `+44` the headers, 12 bytes each, `+8` the body.
const OBJECTS: u32 = 0x4e_0300;
/// The tag instances, 16 bytes each, `+8` the definition.
const TAGS: u32 = 0x4e_3b44;
/// Game time: `+2` the tick rate, `+4` the tick length.
const GAME_TIME: u32 = 0x51_0c54;
/// Retail's `.rdata` floats.
const BOARD_SECONDS: u32 = 0x45_dc5c;
const SHORT_SECONDS: u32 = 0x45_dc68;
const BERSERK_SCALE: u32 = 0x45_dc64;
const ZERO: u32 = 0x45_dbd8;
const ONE: u32 = 0x45_dbc0;
const EPSILON: u32 = 0x45_dbdc;
const BYTE_SCALE: u32 = 0x45_dbb4;
const LONG_MELEE_SECONDS: u32 = 0x44_07ec;
const MELEE_SECONDS: u32 = 0x44_07b8;
const NONE: u32 = u32::MAX;

const UNIT_STATE: u32 = 0x10_f630;
const SET_STATE: u32 = 0x10_f430;
const COUNT_BOARDER: u32 = 0x0e_5300;
const BOARDING_KIND: u32 = 0x10_f720;
const ENTER_VEHICLE: u32 = 0x0d_0f30;
const APPLY_MELEE: u32 = 0x11_3e90;
const CLEAR_STUN: u32 = 0x0b_a3d0;
const GRAPH_ENTRY: u32 = 0x1d_aea0;
const FACE: u32 = 0x0e_dfa0;
const ALIGN_FACING: u32 = 0x0e_dff0;
const MAGNITUDE: u32 = 0x02_b400;
const STOP_SEATED: u32 = 0x0c_e040;
const EXIT_TO_GROUND: u32 = 0x0e_a8e0;
const CLEAR_VELOCITY: u32 = 0x0b_9c60;
const DETACH: u32 = 0x0a_8b10;
const LEAVE_SEAT: u32 = 0x0d_12b0;
const PLAY_ANIMATION: u32 = 0x0e_e090;
const CAN_LEAP: u32 = 0x11_0ab0;
const IS_GROUNDED: u32 = 0x0e_4050;
const HAS_IMPULSE: u32 = 0x0e_7020;
const SET_ANIMATION_STATE: u32 = 0x10_fd40;
const MARKERS: u32 = 0x0b_a690;
const PICK_UP: u32 = 0x0d_1360;
const STOP_ACTION: u32 = 0x0e_69c0;
const EXIT_SEAT: u32 = 0x0e_aad0;
const UPDATE_SQUAD: u32 = 0x1b_ba20;
const MELEE_IMPACT: u32 = 0x0c_f3d0;
const MELEE_SWING: u32 = 0x0e_9a20;
const UNIT_POSITION: u32 = 0x0b_9dd0;
const RUMBLE: u32 = 0x20_1520;
const FINISH_EMIT: u32 = 0x0e_d600;
const BERSERK_DURATION: u32 = 0x1c_6ee0;
const DEFAULT_DURATION: u32 = 0x1c_6ea0;
const ACTOR_OF: u32 = 0x1e_4f90;
const PLACEMENT: u32 = 0x0b_7930;
const NEW_OBJECT: u32 = 0x0b_7b40;
const GIVE_WEAPON: u32 = 0x0c_d0c0;
const FORCE_DROP_ACTION: u32 = 0x0e_8de0;
const WEAPON_SEAT: u32 = 0x0b_adc0;
const NEXT_OCCUPANT: u32 = 0x0d_05c0;
const IS_HOSTILE: u32 = 0x1d_f560;
const IS_BUSY: u32 = 0x0e_6fe0;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest) -> Exit;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

#[derive(Clone, Copy)]
struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a 64 of the retail body.
    hash: u64,
    run: Run,
    /// The direct callees.
    callees: &'static [u32],
    resumes: &'static [u32],
    resume: Resume,
}

const fn site(
    entry: u32,
    len: u32,
    hash: u64,
    run: Run,
    callees: &'static [u32],
    resumes: &'static [u32],
    resume: Resume,
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        callees,
        resumes,
        resume,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x0e8620, 248, 0x9bd5_9ad3_181c_bf7c, unarmed_animation,
        &[SET_ANIMATION_STATE], &[0x0e8712], unarmed_resume),
    site(0x0e9690, 226, 0xd80f_424f_c522_e4c6, ai_impulse,
        &[HAS_IMPULSE, SET_STATE, APPLY_MELEE, FACE],
        &[0x0e96b3, 0x0e9711, 0x0e9720, 0x0e975e], impulse_resume),
    site(0x0e9780, 167, 0xa5cf_8fd8_3516_859c, melee_animation,
        &[APPLY_MELEE, CLEAR_STUN, GRAPH_ENTRY, FACE, ALIGN_FACING],
        &[0x0e979d, 0x0e97ca, 0x0e97f0, 0x0e980c, 0x0e9813], melee_animation_resume),
    site(0x0ea090, 289, 0xd2d3_9156_35a1_b93b, melee_update,
        &[MELEE_IMPACT, MELEE_SWING], &[0x0ea0f9, 0x0ea197], melee_update_resume),
    site(0x0ea6b0, 259, 0x9db1_9726_cd23_9959, vehicle_entry_finished,
        &[CLEAR_VELOCITY, MARKERS, PICK_UP],
        &[0x0ea734, 0x0ea768, 0x0ea793, 0x0ea7aa], entry_finished_resume),
    site(0x0ea7c0, 100, 0x5be3_fc8f_35cc_5a38, vehicle_entry_update,
        &[COUNT_BOARDER], &[0x0ea818], entry_update_resume),
    site(0x0eaad0, 161, 0x9164_3c65_ad3e_9130, exit_seat,
        &[STOP_SEATED, EXIT_TO_GROUND, SET_STATE, CLEAR_VELOCITY, DETACH, LEAVE_SEAT],
        &[0x0eab0f, 0x0eab21, 0x0eab44, 0x0eab51, 0x0eab58, 0x0eab69], exit_seat_resume),
    site(0x0eab80, 262, 0x2ca2_1045_115f_6d0e, vehicle_exit_submit,
        &[STOP_ACTION, EXIT_SEAT, UPDATE_SQUAD],
        &[0x0eac00, 0x0eac0c, 0x0eac18, 0x0eac24, 0x0eac32, 0x0eac6b], exit_submit_resume),
    site(0x0eaeb0, 151, 0x7217_d9b8_7b28_1d72, vehicle_exit_update,
        &[UNIT_STATE, EXIT_SEAT, COUNT_BOARDER],
        &[0x0eaee1, 0x0eaef2, 0x0eaf37], exit_update_resume),
    site(0x0eaf50, 316, 0x5014_02fc_b8c0_0a34, allowed_to_board,
        &[WEAPON_SEAT, NEXT_OCCUPANT, IS_HOSTILE, IS_BUSY],
        &[0x0eafaa, 0x0eafdb, 0x0eaffa, 0x0eb012, 0x0eb062, 0x0eb06f], board_resume),
    site(0x0eb340, 128, 0x8485_9ce4_4c5f_b49f, vehicle_board_update,
        &[COUNT_BOARDER, BOARDING_KIND, ENTER_VEHICLE],
        &[0x0eb39b, 0x0eb3aa, 0x0eb3b9], board_update_resume),
    site(0x0ebaa0, 147, 0x2b42_68ac_6fee_67fc, climb_detach,
        &[PLAY_ANIMATION], &[0x0ebb02], climb_detach_resume),
    site(0x0ebf20, 289, 0x1db1_6a41_b6a2_c212, set_posture,
        &[UNIT_POSITION, PLAY_ANIMATION], &[0x0ebf34, 0x0ec039], posture_resume),
    site(0x0ecf30, 136, 0xca74_9c28_f9dd_94aa, leap,
        &[CAN_LEAP, IS_GROUNDED, SET_STATE, FACE],
        &[0x0ecf3e, 0x0ecf6a, 0x0ecf91, 0x0ecfaa], leap_resume),
    site(0x0ed560, 152, 0xdb4c_f1ea_28d8_6be3, resurrect_update,
        &[UNIT_STATE, SET_STATE], &[0x0ed59a, 0x0ed5ee], resurrect_resume),
    site(0x0ed710, 233, 0xe6dd_fd93_433c_9ac3, emit_ai_update,
        &[UNIT_STATE, FINISH_EMIT, RUMBLE], &[0x0ed753, 0x0ed79c, 0x0ed7e2], emit_resume),
    site(0x0ed800, 257, 0xf296_0911_820b_01c6, berserk_submit,
        &[SET_STATE, BERSERK_DURATION, DEFAULT_DURATION],
        &[0x0ed851, 0x0ed878, 0x0ed88c, 0x0ed8bd], berserk_submit_resume),
    site(0x0ed910, 278, 0xf4f8_a450_e20b_0402, berserk_update,
        &[ACTOR_OF, PLACEMENT, NEW_OBJECT, GIVE_WEAPON, FORCE_DROP_ACTION],
        &[0x0ed9c2, 0x0ed9dc, 0x0ed9e4, 0x0ed9f2, 0x0eda18], berserk_update_resume),
    site(0x0ede60, 171, 0x209c_ef99_d243_2c00, deploy_turret,
        &[SET_STATE, MAGNITUDE, FACE], &[0x0edeae, 0x0edee1, 0x0edef5], turret_resume),
    site(0x0edff0, 154, 0x9064_8785_b499_6cb6, align_facing,
        &[FACE], &[0x0ee086], align_resume),
    site(0x0ee8a0, 110, 0x35c4_7471_2f01_2059, overheated_loop, &[], &[], no_resume),
];

// The status flags an instruction leaves; an undefined one reads clear.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn flags(cpu: &mut CpuAbi, defined: u32, set: u32, undefined: u32) {
    cpu.eflags = cpu.eflags & !(defined | undefined) | set;
    cpu.eflags_defined = (cpu.eflags_defined | defined) & !undefined;
}

fn when(set: bool, flag: u32) -> u32 {
    if set { flag } else { 0 }
}

/// SF, ZF and PF of the low `bits` of `v`.
fn szp(v: u32, bits: u32) -> u32 {
    let top = v << (32 - bits);
    when(top == 0, ZF) | when(top >> 31 != 0, SF) | when((v as u8).count_ones() % 2 == 0, PF)
}

/// `and`, `or`, `xor`, `test`.
fn logic(cpu: &mut CpuAbi, result: u32, bits: u32) -> u32 {
    flags(cpu, CF | PF | ZF | SF | OF, szp(result, bits), AF);
    result
}

/// `cmp` or `sub` of the low `bits`.
fn cmp(cpu: &mut CpuAbi, a: u32, b: u32, bits: u32) {
    let (x, y) = (a << (32 - bits), b << (32 - bits));
    let r = x.wrapping_sub(y);
    let set = szp(r >> (32 - bits), bits)
        | when(x < y, CF)
        | when(((x ^ y) & (x ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ a.wrapping_sub(b)) & 0x10 != 0, AF);
    flags(cpu, STATUS, set, 0);
}

/// `cmp a,b` then `je`.
fn equals(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    cmp(cpu, a, b, 32);
    a == b
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let (r, carry) = a.overflowing_add(b);
    let set = szp(r, 32)
        | when(carry, CF)
        | when(((a ^ r) & (b ^ r)) >> 31 != 0, OF)
        | when((a ^ b ^ r) & 0x10 != 0, AF);
    flags(cpu, STATUS, set, 0);
    r
}

/// `inc` or `dec`: `add` or `sub` of 1 that keeps CF.
fn step(cpu: &mut CpuAbi, a: u32, down: bool, bits: u32) -> u32 {
    let (carry, known) = (cpu.eflags & CF, cpu.eflags_defined & CF);
    let b = if down { NONE } else { 1 };
    let r = a.wrapping_add(b) & (NONE >> (32 - bits));
    let top = 1 << (bits - 1);
    let over = if down { r == top - 1 } else { r == top };
    let set = szp(r, bits) | when(over, OF) | when((a ^ r ^ 1) & 0x10 != 0, AF);
    flags(cpu, STATUS, set, 0);
    cpu.eflags = cpu.eflags & !CF | carry;
    cpu.eflags_defined = cpu.eflags_defined & !CF | known;
    r
}

#[derive(Clone, Copy)]
enum Shift {
    Shl,
    Sar,
}

/// `shl` or `sar` of a dword. A count of zero keeps the flags and only a
/// count of one defines OF. Shifts whose flags the next instruction
/// overwrites are plain arithmetic.
fn shift(cpu: &mut CpuAbi, a: u32, count: u32, kind: Shift) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let (r, carry) = match kind {
        Shift::Shl => (a << count, a >> (32 - count) & 1),
        Shift::Sar => (
            (a as i32 >> count) as u32,
            (a as i32 >> (count - 1)) as u32 & 1,
        ),
    };
    let one = when(count == 1, OF);
    let overflow = matches!(kind, Shift::Shl) && count == 1 && r >> 31 != carry;
    flags(
        cpu,
        CF | PF | ZF | SF | one,
        szp(r, 32) | carry | when(overflow, OF),
        AF | (OF & !one),
    );
    r
}

/// A read-modify-write of `N` bytes: the flags `op` leaves commit only once
/// the store has.
fn modify<const N: usize>(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    address: u32,
    op: impl FnOnce(&mut CpuAbi, u32) -> u32,
) -> Result<(), GuestFault> {
    let mut old = [0; 4];
    old[..N].copy_from_slice(&mem.read::<N>(address)?);
    let mut after = *cpu;
    let new = op(&mut after, u32::from_le_bytes(old)).to_le_bytes();
    mem.write::<N>(address, std::array::from_fn(|i| new[i]))?;
    *cpu = after;
    Ok(())
}

/// `add esp,n` and `sub esp,n`.
fn release(cpu: &mut CpuAbi, n: u32) {
    cpu.esp = add(cpu, cpu.esp, n);
}

fn reserve(cpu: &mut CpuAbi, n: u32) {
    cmp(cpu, cpu.esp, n, 32);
    cpu.esp = cpu.esp.wrapping_sub(n);
}

fn low8(old: u32, v: u32) -> u32 {
    old & !0xff | v & 0xff
}

fn low16(old: u32, v: u32) -> u32 {
    old & !0xffff | v & 0xffff
}

fn sx8(v: u32) -> u32 {
    v as u8 as i8 as u32
}

fn sx16(v: u32) -> u32 {
    v as u16 as i16 as u32
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn byte(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u8(at(base, offset)).map(u32::from)
}

fn half(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(u16::from_le_bytes(mem.read(at(base, offset))?)))
}

fn word(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(at(base, offset))
}

fn put8(mem: &mut Guest, base: u32, offset: u32, v: u32) -> Result<(), GuestFault> {
    mem.set_u8(at(base, offset), v as u8)
}

fn put16(mem: &mut Guest, base: u32, offset: u32, v: u32) -> Result<(), GuestFault> {
    mem.write(at(base, offset), (v as u16).to_le_bytes())
}

fn put(mem: &mut Guest, base: u32, offset: u32, v: u32) -> Result<(), GuestFault> {
    mem.set_u32(at(base, offset), v)
}

fn push_all(cpu: &mut CpuAbi, mem: &mut Guest, words: &[u32]) -> Result<(), GuestFault> {
    words.iter().try_for_each(|&v| push(cpu, mem, v))
}

/// `and h,0ffffh; lea h,[h+h*2]`: the handle's slot times three.
fn slot(cpu: &mut CpuAbi, handle: u32) -> u32 {
    logic(cpu, handle & 0xffff, 32) * 3
}

/// The body pointer of the header at `slot`.
fn body(mem: &Guest, headers: u32, slot: u32) -> Result<u32, GuestFault> {
    word(mem, headers, slot.wrapping_mul(4).wrapping_add(8))
}

// SSE and x87. What an instruction raises other than a memory fault travels
// as a zero-length fetch at it, which no memory access makes, until `finish`
// reports it.

/// `#XM`: an unmasked SSE exception.
const SIMD: FaultReason = FaultReason::InvalidOperation;
/// `#MF`: a waiting x87 instruction with an unmasked exception pending.
const PENDING: FaultReason = FaultReason::UnsupportedDevice;
/// An unmasked x87 overflow, underflow or precision case, not modelled.
const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

/// Turns what an instruction raised into the guest's exception or stop, with
/// `eip` at it. Memory faults pass through. Call with no memory guard held.
fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Exit) -> Exit {
    let Err(fault) = &step else {
        return step;
    };
    if fault.len != 0 || fault.access != Access::Execute {
        return step;
    }
    let (pc, reason) = (fault.addr, fault.reason);
    let exception = match reason {
        SIMD => GuestException::SimdException,
        PENDING => GuestException::FpError {
            status: cpu.x87.status,
        },
        UNMODELLED => {
            cpu.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
        _ => return step,
    };
    cpu.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

fn low(cpu: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[register]) as u32
}

/// `movss xmm,m32`, which clears the upper bits.
fn load(cpu: &mut CpuAbi, mem: &Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(at)?).to_le_bytes();
    Ok(())
}

fn sse(
    cpu: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<(), GuestFault> {
    let destination = u128::from_le_bytes(cpu.xmm[register]);
    let result = ir::interp::sse_op(&mut cpu.mxcsr, op, &[destination, source.into()])
        .map_err(|_| raise(pc, SIMD))?;
    cpu.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// `comiss xmm,source` at `pc`, answering the flags it leaves.
fn comiss(cpu: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Result<u32, GuestFault> {
    let args = [u128::from(low(cpu, register)), source.into()];
    let set = ir::interp::sse_op(&mut cpu.mxcsr, SseOp::Comiss, &args)
        .map_err(|_| raise(pc, SIMD))? as u32;
    flags(cpu, STATUS, set, 0);
    Ok(set)
}

/// Whether `ticks` ticks are still within the boarding time: `movss
/// xmm1,[45dc5c]; cvtsi2ss xmm0,ticks; mulss xmm0,[time+4]; comiss
/// xmm1,xmm0`, with `cvtsi2ss` at `pc`.
fn within_board_time(
    cpu: &mut CpuAbi,
    mem: &Guest,
    pc: u32,
    ticks: u32,
    time: u32,
) -> Result<bool, GuestFault> {
    load(cpu, mem, 1, BOARD_SECONDS)?;
    sse(cpu, pc, SseOp::Cvtsi2ss, 0, ticks)?;
    let length = word(mem, time, 4)?;
    sse(cpu, pc + 4, SseOp::MulSs, 0, length)?;
    let elapsed = low(cpu, 0);
    Ok(comiss(cpu, pc + 9, 1, elapsed)? & (CF | ZF) == 0)
}

struct Operands<'a>(&'a mut Guest, Option<GuestFault>);

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.0.read_bytes(addr, buf, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }

    // The stores here are dwords.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.0.write(addr, bytes).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }
}

/// One x87 instruction at `pc`, with its memory operand's address.
fn x87(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    bytes: &[u8],
    operand: Option<u32>,
) -> Result<(), GuestFault> {
    // A pending unmasked exception (ES) faults before the operand is read.
    if cpu.x87.status & 0x80 != 0 {
        return Err(raise(pc, PENDING));
    }
    let instruction = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands(mem, None);
    if recomp::x87::exec(&mut interp, &mut io, &instruction).is_err() {
        return Err(io.1.unwrap_or(raise(pc, UNMODELLED)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = ir::x87::GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = ir::x87::GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    cpu.x87 = after.x87;
    cpu.eflags = after.eflags;
    cpu.eflags_defined = after.eflags_defined;
    Ok(())
}

fn no_resume(_: &mut CpuAbi, _: &mut Guest, pc: u32) -> Exit {
    unreachable!("no unit inventory resume at {pc:#x}")
}

// ---- 0e8620: the unarmed animation of a passenger's weapon ----

fn unarmed_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = word(mem, cpu.esp, 8)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = word(mem, cpu.edx, 0x44)?;
    cpu.eax *= 3;
    cpu.ecx = body(mem, cpu.ebx, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.ecx, 0x14)?;
    cmp(cpu, cpu.esi, NONE, 32);
    cpu.eax = 0x0700_0001;
    put(mem, cpu.esp, 8, cpu.eax)?;
    if cpu.esi != NONE {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = low16(cpu.edi, half(mem, cpu.ecx, 0x1fc)?);
        cmp(cpu, cpu.edi, NONE, 16);
        if cpu.edi & 0xffff != 0xffff {
            unarmed_from_seat(cpu, mem)?;
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.ecx = word(mem, cpu.esp, 8)?;
    cpu.edx = word(mem, cpu.esp, 0x10)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = low8(cpu.ecx, byte(mem, cpu.esp, 0x18)?);
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, SET_ANIMATION_STATE, 0x0e8712)
}

fn unarmed_from_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = cpu.esi;
    cpu.ecx = slot(cpu, cpu.ecx);
    cpu.edx = cpu.ebx;
    cpu.esi = body(mem, cpu.edx, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    cpu.ecx = shift(cpu, cpu.ecx, 4, Shift::Shl);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(TAGS)?;
    cpu.edx = word(mem, at(cpu.ecx, cpu.ebp), 8)?;
    cpu.ecx = sx16(cpu.edi);
    cpu.edi = word(mem, cpu.edx, 0x1cc)?;
    cpu.ecx = imul(cpu, cpu.ecx, 0xb0);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
    cpu.edi = low16(cpu.edi, sx8(byte(mem, cpu.esi, 0x212)?));
    cpu.edx = logic(cpu, NONE, 32);
    cmp(cpu, cpu.edi, NONE, 16);
    if cpu.edi & 0xffff != 0xffff {
        cpu.edx = sx16(cpu.edi);
        cpu.edx = word(mem, at(cpu.esi, cpu.edx.wrapping_mul(4)), 0x218)?;
    }
    cpu.esi = mem.u32(cpu.ecx)?;
    cpu.ecx = cpu.esi >> 3;
    if logic(cpu, cpu.ecx & 1, 8) != 0 {
        cpu.ecx = cpu.esi >> 2;
        if logic(cpu, cpu.ecx & 1, 8) == 0 && !equals(cpu, cpu.edx, NONE) {
            cpu.edx = slot(cpu, cpu.edx);
            cpu.eax = body(mem, cpu.ebx, cpu.edx)?;
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
            cpu.ecx = shift(cpu, cpu.ecx, 4, Shift::Shl);
            cpu.ecx = word(mem, at(cpu.ecx, cpu.ebp), 8)?;
            cpu.edx = word(mem, cpu.ecx, 0x28c)?;
            cpu.eax = word(mem, cpu.ecx, 0x288)?;
            put(mem, cpu.esp, 0x10, cpu.edx)?;
        }
    }
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

fn unarmed_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0e9690: an AI impulse ----

fn ai_impulse(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push_all(cpu, mem, &[cpu.ecx, cpu.ebx, cpu.esi])?;
    cpu.esi = word(mem, cpu.esp, 0x14)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    push(cpu, mem, cpu.edi)?;
    cpu.edi = word(mem, cpu.esp, 0x14)?;
    put8(mem, cpu.esp, 0x0f, cpu.eax)?;
    put8(mem, cpu.esp, 0x0e, cpu.eax)?;
    cpu.eax = word(mem, cpu.esi, 8)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ebx = at(cpu.esp, 0x12);
    mem.call(cpu, HAS_IMPULSE, 0x0e96b3)
}

fn impulse_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0e96b3 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return impulse_refused(cpu, mem);
            }
            cpu.eax = sx8(byte(mem, cpu.esi, 4)?);
            cpu.eax = step(cpu, cpu.eax, true, 32);
            cpu.xmm[0] = [0; 16];
            put(mem, cpu.esp, 0x18, 0)?;
            let seconds = if cpu.eax == 0 {
                Some(SHORT_SECONDS)
            } else {
                cpu.eax = step(cpu, cpu.eax, true, 32);
                (cpu.eax == 0).then_some(BOARD_SECONDS)
            };
            if let Some(seconds) = seconds {
                load(cpu, mem, 0, seconds)?;
                put(mem, cpu.esp, 0x18, low(cpu, 0))?;
            }
            cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x0e)?);
            let queued = logic(cpu, cpu.eax & 0xff, 8) != 0;
            cpu.ebx = word(mem, cpu.esp, 0x18)?;
            if queued {
                push_all(
                    cpu,
                    mem,
                    &[
                        0,
                        cpu.ebx,
                        0x0400_000c,
                        0x0700_0101,
                        0x0700_0101,
                        0x0600_0086,
                    ],
                )?;
                push(cpu, mem, cpu.edi)?;
                cpu.eax = logic(cpu, 0, 32);
                return mem.call(cpu, SET_STATE, 0x0e9711);
            }
            impulse_apply(cpu, mem)
        }
        0x0e9711 => impulse_apply(cpu, mem),
        0x0e9720 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return impulse_refused(cpu, mem);
            }
            cpu.eax = cpu.edi;
            cpu.edx = slot(cpu, cpu.eax);
            cpu.eax &= 0xffff;
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = word(mem, cpu.eax, 0x44)?;
            cpu.ecx = body(mem, cpu.ecx, cpu.edx)?;
            cpu.eax = sx16(half(mem, cpu.ecx, 0x33e)?);
            let flagged = at(cpu.eax, cpu.ecx);
            modify::<1>(cpu, mem, flagged, |cpu, v| logic(cpu, v | 1, 8))?;
            cpu.eax = add(cpu, cpu.eax, cpu.ecx);
            cpu.eax = low8(cpu.eax, byte(mem, cpu.esi, 0x0c)?);
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                let parent = word(mem, cpu.ecx, 0x14)?;
                if equals(cpu, parent, NONE) {
                    cpu.ecx = at(cpu.esi, 0x10);
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, FACE, 0x0e975e);
                }
            }
            impulse_accepted(cpu, mem)
        }
        _ => impulse_accepted(cpu, mem),
    }
}

fn impulse_apply(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = word(mem, cpu.esi, 8)?;
    push_all(cpu, mem, &[0, cpu.ebx, cpu.ecx, cpu.edi])?;
    cpu.ecx = logic(cpu, 0, 32);
    mem.call(cpu, APPLY_MELEE, 0x0e9720)
}

fn impulse_accepted(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn impulse_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x0f)?);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0e9780: a melee animation ----

fn melee_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push_all(cpu, mem, &[cpu.ecx, cpu.ebx, cpu.edi])?;
    cpu.eax = at(cpu.esp, 8);
    push_all(cpu, mem, &[cpu.eax, 0, cpu.ecx, cpu.esi])?;
    cpu.ecx = logic(cpu, 0, 32);
    cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    put(mem, cpu.esp, 0x18, 0)?;
    mem.call(cpu, APPLY_MELEE, 0x0e979d)
}

fn melee_animation_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0e979d => {
            let applied = logic(cpu, cpu.eax & 0xff, 8) != 0;
            cpu.edi = word(mem, cpu.esp, 8)?;
            if !applied {
                return melee_animation_leave(cpu, mem);
            }
            cpu.eax = cpu.esi;
            cpu.edx = slot(cpu, cpu.eax);
            cpu.eax &= 0xffff;
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = word(mem, cpu.eax, 0x44)?;
            cpu.eax = low8(cpu.eax, byte(mem, cpu.esp, 0x10)?);
            let flag = logic(cpu, cpu.eax & 0xff, 8);
            cpu.ebx = body(mem, cpu.ecx, cpu.edx)?;
            if flag == 0 {
                cpu.eax = cpu.esi;
                return mem.call(cpu, CLEAR_STUN, 0x0e97ca);
            }
            melee_animation_graph(cpu, mem)
        }
        0x0e97ca => melee_animation_graph(cpu, mem),
        0x0e97f0 => melee_animation_face(cpu, mem),
        0x0e980c | 0x0e9813 => melee_animation_done(cpu, mem),
        _ => no_resume(cpu, mem, pc),
    }
}

fn melee_animation_graph(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = logic(cpu, 0, 32);
    let entry = half(mem, cpu.edi, 6)?;
    cmp(cpu, entry, NONE, 16);
    if entry != 0xffff {
        cpu.edx = mem.u32(cpu.edi)?;
        cpu.eax = mem.u32(TAGS)?;
        cpu.ecx = word(mem, cpu.edi, 4)?;
        cpu.edx = logic(cpu, cpu.edx & 0xffff, 32);
        cpu.edx = shift(cpu, cpu.edx, 4, Shift::Shl);
        cpu.edx = word(mem, at(cpu.edx, cpu.eax), 8)?;
        push(cpu, mem, cpu.ecx)?;
        return mem.call(cpu, GRAPH_ENTRY, 0x0e97f0);
    }
    melee_animation_face(cpu, mem)
}

fn melee_animation_face(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = low8(cpu.ecx, byte(mem, cpu.eax, 0x10)?);
    if logic(cpu, cpu.ecx & 0xff, 8) == 0 {
        let parent = word(mem, cpu.ebx, 0x14)?;
        if equals(cpu, parent, NONE) {
            cpu.ecx = word(mem, cpu.esp, 0x14)?;
            let aimed = logic(cpu, cpu.ecx, 32) != 0;
            cpu.eax = cpu.esi;
            return if aimed {
                mem.call(cpu, FACE, 0x0e980c)
            } else {
                mem.call(cpu, ALIGN_FACING, 0x0e9813)
            };
        }
    }
    melee_animation_done(cpu, mem)
}

fn melee_animation_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebx = low8(cpu.ebx, 1);
    melee_animation_leave(cpu, mem)
}

fn melee_animation_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 0x18)?;
    if logic(cpu, cpu.eax, 32) != 0 {
        mem.set_u32(cpu.eax, cpu.edi)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ebx);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x0c)
}

// ---- 0ea090: a player's melee, one tick ----

fn melee_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push_all(cpu, mem, &[cpu.ecx, cpu.ebx, cpu.ebp])?;
    cpu.ebp = word(mem, cpu.esp, 0x10)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.ebp;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax * 3;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    cpu.edi = shift(cpu, cpu.edi, 2, Shift::Shl);
    cpu.eax = word(mem, at(cpu.ecx, cpu.edi), 8)?;
    cpu.esi = sx16(half(mem, cpu.eax, 0x346)?);
    cpu.ecx = word(mem, at(cpu.esi, cpu.eax), 0x2c)?;
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    if equals(cpu, cpu.ecx, NONE) {
        return melee_stop(cpu, mem);
    }
    cpu.edx = low8(cpu.edx, byte(mem, cpu.esi, 0x32)?);
    cpu.eax = low8(cpu.eax, byte(mem, cpu.esi, 0x33)?);
    cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    cmp(cpu, cpu.edx, cpu.eax, 8);
    if cpu.edx & 0xff == cpu.eax & 0xff {
        cpu.eax = byte(mem, cpu.esi, 0x31)?;
        cpu.edx = logic(cpu, 0, 32);
        cpu.edx = low8(cpu.edx, byte(mem, cpu.esi, 0x30)?);
        push(cpu, mem, cpu.ecx)?;
        sse(cpu, 0x0ea0e0, SseOp::Cvtsi2ss, 0, cpu.eax)?;
        let scale = mem.u32(BYTE_SCALE)?;
        sse(cpu, 0x0ea0e4, SseOp::MulSs, 0, scale)?;
        mem.set_u32(cpu.esp, low(cpu, 0))?;
        push_all(cpu, mem, &[cpu.edx, cpu.ecx, cpu.ebp])?;
        return mem.call(cpu, MELEE_IMPACT, 0x0ea0f9);
    }
    melee_window(cpu, mem)
}

/// From `0ea0f9`: the swing's second half waits for its moment.
fn melee_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esi, 0x2c)?;
    if equals(cpu, cpu.eax, 0x0a00_05bb) || equals(cpu, cpu.eax, 0x1300_05bc) {
        let long = equals(cpu, cpu.eax, 0x1300_05bc);
        load(cpu, mem, 0, LONG_MELEE_SECONDS)?;
        if !long {
            load(cpu, mem, 0, MELEE_SECONDS)?;
        }
        cpu.eax = mem.u32(GAME_TIME)?;
        cpu.ecx = sx16(half(mem, cpu.eax, 2)?);
        sse(cpu, 0x0ea12a, SseOp::Cvtsi2ss, 1, cpu.ecx)?;
        let seconds = low(cpu, 0);
        sse(cpu, 0x0ea12e, SseOp::MulSs, 1, seconds)?;
        put(mem, cpu.esp, 0x18, low(cpu, 1))?;
        let from = at(cpu.esp, 0x18);
        x87(cpu, mem, 0x0ea138, &[0xd9, 0x44, 0x24, 0x18], Some(from))?;
        let to = at(cpu.esp, 0x10);
        x87(cpu, mem, 0x0ea13c, &[0xdb, 0x5c, 0x24, 0x10], Some(to))?;
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.eax = word(mem, cpu.edx, 0x44)?;
        cpu.edi = word(mem, at(cpu.eax, cpu.edi), 8)?;
        let kind = byte(mem, cpu.edi, 0x3dc)?;
        cmp(cpu, kind, 6, 8);
        let mut early = false;
        if kind == 6 {
            cpu.edi = word(mem, cpu.edi, 0x3ec)?;
            if logic(cpu, cpu.edi, 32) >> 31 == 0 {
                let ticks = word(mem, cpu.esp, 0x10)?;
                cmp(cpu, cpu.edi, ticks, 32);
                early = cpu.edi as i32 > ticks as i32;
            }
        }
        if !early {
            cpu.ebx = low8(cpu.ebx, 1);
        }
    }
    cpu.edx = low8(cpu.edx, byte(mem, cpu.esi, 0x32)?);
    cpu.ecx = low8(cpu.ecx, byte(mem, cpu.esi, 0x35)?);
    let next = step(cpu, cpu.edx & 0xff, false, 8);
    cpu.edx = low8(cpu.edx, next);
    cpu.eax = low8(cpu.eax, cpu.edx);
    let limit = cpu.ecx & 0xff;
    cmp(cpu, cpu.eax, limit, 8);
    let waiting = (cpu.eax as u8 as i8) < (limit as u8 as i8);
    put8(mem, cpu.esi, 0x32, cpu.edx)?;
    if waiting && logic(cpu, cpu.ebx & 0xff, 8) == 0 {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        cpu.eax = low8(cpu.eax, 1);
        cpu.ebx = pop(cpu, mem)?;
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 8);
    }
    cpu.ecx = logic(cpu, 0, 32);
    cpu.ecx = low8(cpu.ecx, byte(mem, cpu.esi, 0x30)?);
    push_all(cpu, mem, &[cpu.ecx, NONE, 0, cpu.ebp])?;
    mem.call(cpu, MELEE_SWING, 0x0ea197)
}

fn melee_update_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0ea0f9 {
        return melee_window(cpu, mem);
    }
    if logic(cpu, cpu.eax & 0xff, 8) != 0 {
        melee_leave(cpu, mem)
    } else {
        melee_stop(cpu, mem)
    }
}

fn melee_stop(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    modify::<4>(cpu, mem, at(cpu.esi, 4), |cpu, v| {
        logic(cpu, v & 0xf7ff_ffff, 32)
    })?;
    put(mem, cpu.esi, 0x2c, NONE)?;
    melee_leave(cpu, mem)
}

fn melee_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0ea6b0: a vehicle entry that finished ----

fn vehicle_entry_finished(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x14);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.eax, 0x44)?;
    cpu.eax = word(mem, cpu.esp, 0x18)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = slot(cpu, cpu.ecx);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = body(mem, cpu.edx, cpu.ecx)?;
    cpu.ecx = word(mem, cpu.esi, 0x14)?;
    cmp(cpu, cpu.ecx, NONE, 32);
    put(mem, cpu.esp, 8, cpu.esi)?;
    if cpu.ecx == NONE {
        return entry_leave(cpu, mem, false);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.edi = low16(cpu.edi, half(mem, cpu.esi, 0x1fc)?);
    cmp(cpu, cpu.edi, NONE, 16);
    if cpu.edi & 0xffff == 0xffff {
        return entry_leave(cpu, mem, true);
    }
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    push(cpu, mem, cpu.ebp)?;
    cpu.ecx *= 3;
    cpu.edx = body(mem, cpu.edx, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ebp = sx16(cpu.edi);
    cpu.ebp = imul(cpu, cpu.ebp, 0xb0);
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    cpu.ecx = shift(cpu, cpu.ecx, 4, Shift::Shl);
    cpu.ecx = word(mem, at(cpu.ecx, cpu.edx), 8)?;
    let seats = word(mem, cpu.ecx, 0x1cc)?;
    cpu.ebp = add(cpu, cpu.ebp, seats);
    cpu.edx = logic(cpu, 0, 32);
    cpu.edx = low8(cpu.edx, byte(mem, cpu.ebp, 0)?);
    cpu.edx = logic(cpu, cpu.edx & 0xffff_ff01, 32);
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, CLEAR_VELOCITY, 0x0ea734)
}

fn entry_finished_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ea734 => {
            cpu.eax = mem.u32(cpu.ebp)?;
            cpu.eax >>= 0x13;
            if logic(cpu, cpu.eax & 1, 8) != 0 {
                let count = word(mem, cpu.ebp, 0xac)?;
                if !equals(cpu, count, NONE) {
                    cpu.edx = word(mem, cpu.esp, 0x10)?;
                    cpu.eax = word(mem, cpu.edx, 0x14)?;
                    push(cpu, mem, cpu.ebx)?;
                    cpu.ecx = at(cpu.esp, 0x1c);
                    push(cpu, mem, cpu.ecx)?;
                    cpu.ebx = logic(cpu, 0, 32);
                    cpu.edi = at(cpu.esp, 0x24);
                    cpu.esi = at(cpu.esp, 0x1c);
                    put8(mem, cpu.esp, 0x14, 0)?;
                    return mem.call(cpu, MARKERS, 0x0ea768);
                }
            }
            entry_pick_up(cpu, mem)
        }
        0x0ea768 => {
            cpu.ebp = word(mem, cpu.ebp, 0xac)?;
            let count = word(mem, cpu.esp, 0x18)?;
            cmp(cpu, cpu.ebp, count, 32);
            let under = (cpu.ebp as i32) < count as i32;
            cpu.ebx = pop(cpu, mem)?;
            if under {
                cpu.eax = word(mem, cpu.esp, 0x18)?;
                let kind = byte(mem, at(cpu.eax, cpu.ebp.wrapping_mul(8)), 1)?;
                cmp(cpu, kind, 3, 8);
                cpu.ecx = low8(cpu.ecx, u32::from((kind as u8 as i8) < 3));
                put8(mem, cpu.esp, 0x0c, cpu.ecx)?;
            }
            cpu.edx = word(mem, cpu.esp, 0x0c)?;
            cpu.eax = word(mem, cpu.esp, 0x24)?;
            push(cpu, mem, cpu.edx)?;
            mem.call(cpu, CLEAR_VELOCITY, 0x0ea793)
        }
        0x0ea793 => {
            cpu.esi = word(mem, cpu.esp, 0x10)?;
            entry_pick_up(cpu, mem)
        }
        _ => {
            cpu.ebp = pop(cpu, mem)?;
            entry_leave(cpu, mem, true)
        }
    }
}

fn entry_pick_up(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = sx16(half(mem, cpu.esi, 0x1fc)?);
    cpu.eax = word(mem, cpu.esi, 0x14)?;
    push_all(cpu, mem, &[0, 0])?;
    mem.call(cpu, PICK_UP, 0x0ea7aa)
}

fn entry_leave(cpu: &mut CpuAbi, mem: &mut Guest, saved_edi: bool) -> Exit {
    if saved_edi {
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    release(cpu, 0x14);
    mem.ret(cpu, 8)
}

// ---- 0ea7c0: a vehicle entry, one tick ----

fn vehicle_entry_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 4)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.edx, 0x44)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = slot(cpu, cpu.ecx);
    cpu.ecx = at(cpu.edx, cpu.ecx.wrapping_mul(4));
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.ecx, 8)?;
    cpu.ecx = low8(cpu.ecx, byte(mem, cpu.ecx, 3)?);
    cpu.edx = 1 << (cpu.ecx & 31);
    if logic(cpu, cpu.edx & 1, 8) != 0 {
        cpu.ecx = sx8(byte(mem, cpu.esi, 0x258)?);
        cpu.edx = mem.u32(GAME_TIME)?;
        if within_board_time(cpu, mem, 0x0ea803, cpu.ecx, cpu.edx)? {
            push(cpu, mem, 1)?;
            return mem.call(cpu, COUNT_BOARDER, 0x0ea818);
        }
    }
    entry_updated(cpu, mem)
}

fn entry_update_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    modify::<1>(cpu, mem, at(cpu.esi, 0x258), |cpu, v| {
        step(cpu, v, false, 8)
    })?;
    entry_updated(cpu, mem)
}

fn entry_updated(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = low8(cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0eaad0: leaving a seat ----

fn exit_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    push_all(cpu, mem, &[cpu.ebx, cpu.ebp, cpu.esi])?;
    cpu.esi = cpu.eax;
    cpu.eax = slot(cpu, cpu.eax);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = body(mem, cpu.edx, cpu.eax)?;
    cpu.ebp = word(mem, cpu.edi, 0x14)?;
    cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    if !equals(cpu, cpu.ebp, NONE) {
        cpu.eax = low16(cpu.eax, half(mem, cpu.edi, 0x1fc)?);
        cmp(cpu, cpu.eax, NONE, 16);
        if cpu.eax & 0xffff != 0xffff {
            cpu.eax = sx16(cpu.eax);
            put(mem, cpu.esp, 0x10, cpu.eax)?;
            return mem.call(cpu, STOP_SEATED, 0x0eab0f);
        }
    }
    seat_left(cpu, mem)
}

fn exit_seat_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0eab0f => {
            let kind = byte(mem, cpu.edi, 0xaa)?;
            cmp(cpu, kind, 1, 8);
            push(cpu, mem, 0)?;
            if kind == 1 {
                cpu.eax = cpu.esi;
                return mem.call(cpu, EXIT_TO_GROUND, 0x0eab21);
            }
            push_all(
                cpu,
                mem,
                &[
                    0,
                    0x0400_004a,
                    0x0700_0101,
                    0x0700_0101,
                    0x0700_0101,
                    cpu.esi,
                ],
            )?;
            cpu.eax = 2;
            mem.call(cpu, SET_STATE, 0x0eab44)
        }
        0x0eab21 => unseat(cpu, mem),
        0x0eab44 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return seat_left(cpu, mem);
            }
            push(cpu, mem, 0)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, CLEAR_VELOCITY, 0x0eab51)
        }
        0x0eab51 => {
            cpu.edx = cpu.esi;
            mem.call(cpu, DETACH, 0x0eab58)
        }
        0x0eab58 => unseat(cpu, mem),
        _ => seat_left(cpu, mem),
    }
}

fn unseat(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = word(mem, cpu.esp, 0x10)?;
    push_all(cpu, mem, &[0, 0])?;
    cpu.eax = cpu.ebp;
    cpu.ebx = low8(cpu.ebx, 1);
    mem.call(cpu, LEAVE_SEAT, 0x0eab69)
}

fn seat_left(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ebx);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// ---- 0eab80: a vehicle exit request ----

fn vehicle_exit_submit(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = word(mem, cpu.esp, 8)?;
    push_all(cpu, mem, &[cpu.ebp, cpu.esi])?;
    cpu.eax = cpu.ebx;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.edi, 0x44)?;
    cpu.eax *= 3;
    cpu.eax = shift(cpu, cpu.eax, 2, Shift::Shl);
    cpu.esi = word(mem, at(cpu.ecx, cpu.eax), 8)?;
    cpu.edx = sx16(half(mem, cpu.esi, 0x346)?);
    cpu.ebp = sx16(half(mem, cpu.esi, 0x346)?);
    cpu.edx = word(mem, at(cpu.edx, cpu.esi), 4)?;
    cpu.edx >>= 0x1d;
    cpu.ebp = add(cpu, cpu.ebp, cpu.esi);
    cpu.ecx = low8(cpu.ecx, logic(cpu, 0, 8));
    if logic(cpu, cpu.edx & 1, 8) != 0 {
        return exit_refused(cpu, mem);
    }
    cpu.edx = word(mem, cpu.edi, 0x44)?;
    cpu.eax = word(mem, at(cpu.edx, cpu.eax), 8)?;
    cpu.edx = sx16(half(mem, cpu.eax, 0x346)?);
    cpu.edx = word(mem, at(cpu.edx, cpu.eax), 4)?;
    cpu.edx >>= 0x1f;
    if logic(cpu, cpu.edx & 1, 8) != 0 {
        return exit_refused(cpu, mem);
    }
    cpu.edx = sx16(half(mem, cpu.eax, 0x346)?);
    let flag = byte(mem, at(cpu.edx, cpu.eax), 8)?;
    if logic(cpu, flag & 1, 8) != 0 {
        return exit_refused(cpu, mem);
    }
    stop_action(cpu, mem, 0x1d, 0x0eac00)
}

fn stop_action(cpu: &mut CpuAbi, mem: &mut Guest, action: u32, resume: u32) -> Exit {
    cpu.edi = action;
    cpu.ecx = cpu.ebx;
    mem.call(cpu, STOP_ACTION, resume)
}

fn exit_submit_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0eac00 => stop_action(cpu, mem, 0x1c, 0x0eac0c),
        0x0eac0c => stop_action(cpu, mem, 0x1f, 0x0eac18),
        0x0eac18 => stop_action(cpu, mem, 0x20, 0x0eac24),
        0x0eac24 => {
            cpu.eax = cpu.ebx;
            put8(mem, cpu.esi, 0x258, 0)?;
            mem.call(cpu, EXIT_SEAT, 0x0eac32)
        }
        0x0eac32 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
                cpu.ebx = pop(cpu, mem)?;
                return mem.ret(cpu, 8);
            }
            cpu.edx = word(mem, cpu.ebp, 4)?;
            cpu.eax = word(mem, cpu.esp, 0x18)?;
            cpu.edx = logic(cpu, cpu.edx | 0x2000_0000, 32);
            put(mem, cpu.ebp, 4, cpu.edx)?;
            cpu.ecx = low8(cpu.ecx, byte(mem, cpu.eax, 4)?);
            let keep = logic(cpu, cpu.ecx & 0xff, 8) != 0;
            cpu.eax = mem.u32(cpu.ebp)?;
            cpu.eax = if keep {
                logic(cpu, cpu.eax | 1, 32)
            } else {
                logic(cpu, cpu.eax & !1, 32)
            };
            mem.set_u32(cpu.ebp, cpu.eax)?;
            cpu.eax = word(mem, cpu.esi, 0x12c)?;
            if !equals(cpu, cpu.eax, NONE) {
                return mem.call(cpu, UPDATE_SQUAD, 0x0eac6b);
            }
            exit_accepted(cpu, mem)
        }
        _ => exit_accepted(cpu, mem),
    }
}

fn exit_accepted(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn exit_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ecx);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0eaeb0: a vehicle exit, one tick ----

fn vehicle_exit_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push_all(cpu, mem, &[cpu.ecx, cpu.ebx])?;
    cpu.ebx = word(mem, cpu.esp, 0x0c)?;
    push_all(cpu, mem, &[cpu.ebp, cpu.esi])?;
    cpu.eax = cpu.ebx;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax * 3;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.eax, 0x44)?;
    cpu.edi = shift(cpu, cpu.edi, 2, Shift::Shl);
    cpu.ebp = word(mem, at(cpu.ecx, cpu.edi), 8)?;
    cpu.edx = at(cpu.esp, 0x18);
    cpu.esi = at(cpu.esp, 0x10);
    cpu.eax = cpu.ebx;
    mem.call(cpu, UNIT_STATE, 0x0eaee1)
}

fn exit_update_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0eaee1 => {
            let state = word(mem, cpu.esp, 0x18)?;
            if !equals(cpu, state, 0x0400_004a) {
                cpu.eax = cpu.ebx;
                return mem.call(cpu, EXIT_SEAT, 0x0eaef2);
            }
            exit_count(cpu, mem)
        }
        0x0eaef2 => exit_count(cpu, mem),
        _ => {
            modify::<1>(cpu, mem, at(cpu.ebp, 0x258), |cpu, v| {
                step(cpu, v, false, 8)
            })?;
            exit_updated(cpu, mem)
        }
    }
}

fn exit_count(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = word(mem, cpu.edx, 0x44)?;
    cpu.ecx = low8(cpu.ecx, byte(mem, at(cpu.eax, cpu.edi), 3)?);
    cpu.edx = 1 << (cpu.ecx & 31);
    if logic(cpu, cpu.edx & 1, 8) != 0 {
        cpu.eax = sx8(byte(mem, cpu.ebp, 0x258)?);
        cpu.ecx = mem.u32(GAME_TIME)?;
        if within_board_time(cpu, mem, 0x0eaf20, cpu.eax, cpu.ecx)? {
            push(cpu, mem, 0)?;
            cpu.eax = cpu.ebx;
            return mem.call(cpu, COUNT_BOARDER, 0x0eaf37);
        }
    }
    exit_updated(cpu, mem)
}

fn exit_updated(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0eaf50: whether a unit may board a vehicle's seats ----

fn allowed_to_board(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    reserve(cpu, 0x14);
    push(cpu, mem, cpu.ebx)?;
    cpu.ecx *= 3;
    cpu.ecx = body(mem, cpu.edx, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.ecx, 0x12c)?;
    cpu.ebx = logic(cpu, NONE, 32);
    if equals(cpu, cpu.esi, cpu.ebx) {
        cpu.esi = pop(cpu, mem)?;
        return board_leave(cpu, mem, true);
    }
    cpu.ecx = cpu.edi;
    cpu.ecx = slot(cpu, cpu.ecx);
    cpu.esi = body(mem, cpu.edx, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.ecx = mem.u32(TAGS)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.edx = logic(cpu, cpu.edx & 0xffff, 32);
    cpu.edx = shift(cpu, cpu.edx, 4, Shift::Shl);
    cpu.ebp = word(mem, at(cpu.edx, cpu.ecx), 8)?;
    push(cpu, mem, 3)?;
    mem.call(cpu, WEAPON_SEAT, 0x0eafaa)
}

fn board_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0eafaa => {
            logic(cpu, cpu.eax, 32);
            put(mem, cpu.esp, 0x0c, cpu.ebx)?;
            if cpu.eax != 0 {
                cpu.edx = low16(cpu.edx, half(mem, cpu.eax, 0x138)?);
                put16(mem, cpu.esp, 0x0c, cpu.edx)?;
            }
            cpu.eax = word(mem, cpu.esi, 0x10)?;
            cpu.esi = at(cpu.esp, 0x10);
            put(mem, cpu.esp, 0x10, cpu.edi)?;
            put(mem, cpu.esp, 0x14, cpu.ebx)?;
            put16(mem, cpu.esp, 0x18, cpu.ebx)?;
            put(mem, cpu.esp, 0x1c, cpu.eax)?;
            mem.call(cpu, NEXT_OCCUPANT, 0x0eafdb)
        }
        0x0eafdb | 0x0eb06f => {
            if logic(cpu, cpu.eax, 32) != 0 {
                board_occupant(cpu, mem)
            } else {
                board_allowed(cpu, mem)
            }
        }
        0x0eaffa => {
            logic(cpu, cpu.eax, 32);
            cpu.esi = cpu.ebx;
            if cpu.eax != 0 {
                cpu.esi = logic(cpu, 0, 32);
                cpu.esi = low16(cpu.esi, half(mem, cpu.eax, 0x138)?);
            }
            cpu.ecx = word(mem, cpu.esp, 0x0c)?;
            mem.call(cpu, IS_HOSTILE, 0x0eb012)
        }
        0x0eb012 => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                board_next(cpu, mem)
            } else {
                board_refused(cpu, mem)
            }
        }
        _ => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                board_refused(cpu, mem)
            } else {
                board_next(cpu, mem)
            }
        }
    }
}

fn board_occupant(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = low16(cpu.ecx, half(mem, cpu.esp, 0x18)?);
    let wanted = half(mem, cpu.esp, 0x24)?;
    cmp(cpu, cpu.ecx, wanted, 16);
    if cpu.ecx & 0xffff == wanted {
        cpu.eax = word(mem, cpu.esp, 0x14)?;
        push(cpu, mem, 3)?;
        return mem.call(cpu, WEAPON_SEAT, 0x0eaffa);
    }
    cmp(cpu, cpu.ecx, cpu.ebx, 16);
    if cpu.ecx & 0xffff == cpu.ebx & 0xffff {
        return board_next(cpu, mem);
    }
    cpu.edx = word(mem, cpu.ebp, 0x1cc)?;
    cpu.ecx = sx16(cpu.ecx);
    cpu.ecx = imul(cpu, cpu.ecx, 0xb0);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.edx >>= 0x0b;
    if logic(cpu, cpu.edx & 1, 8) == 0 {
        return board_next(cpu, mem);
    }
    cpu.edx = low16(cpu.edx, half(mem, cpu.esp, 0x24)?);
    let group = half(mem, cpu.ecx, 0x3e)?;
    cmp(cpu, group, cpu.edx, 16);
    if group != cpu.edx & 0xffff {
        return board_next(cpu, mem);
    }
    let owner = word(mem, cpu.eax, 0x13c)?;
    if !equals(cpu, owner, cpu.ebx) {
        return board_refused(cpu, mem);
    }
    cpu.eax = word(mem, cpu.esp, 0x14)?;
    cpu.ecx = 0x1f;
    mem.call(cpu, IS_BUSY, 0x0eb062)
}

fn board_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = at(cpu.esp, 0x10);
    mem.call(cpu, NEXT_OCCUPANT, 0x0eb06f)
}

fn board_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebp = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x14);
    mem.ret(cpu, 4)
}

fn board_allowed(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebp = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    board_leave(cpu, mem, true)
}

fn board_leave(cpu: &mut CpuAbi, mem: &mut Guest, allowed: bool) -> Exit {
    cpu.eax = low8(cpu.eax, u32::from(allowed));
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x14);
    mem.ret(cpu, 4)
}

// ---- 0eb340: boarding a vehicle, one tick ----

fn vehicle_board_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = word(mem, cpu.esp, 8)?;
    cpu.eax = cpu.esi;
    cpu.eax = slot(cpu, cpu.eax);
    let header = at(cpu.edx, cpu.eax.wrapping_mul(4));
    cpu.ecx = low8(cpu.ecx, byte(mem, header, 3)?);
    cpu.eax = header;
    cpu.edx = shift(cpu, 1, cpu.ecx, Shift::Shl);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = word(mem, cpu.eax, 8)?;
    if logic(cpu, cpu.edx & 1, 8) != 0 {
        cpu.eax = sx8(byte(mem, cpu.edi, 0x258)?);
        cpu.ecx = mem.u32(GAME_TIME)?;
        if within_board_time(cpu, mem, 0x0eb384, cpu.eax, cpu.ecx)? {
            push(cpu, mem, 1)?;
            cpu.eax = cpu.esi;
            return mem.call(cpu, COUNT_BOARDER, 0x0eb39b);
        }
    }
    board_kind(cpu, mem)
}

fn board_kind(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, 1)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, BOARDING_KIND, 0x0eb3aa)
}

fn board_update_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0eb39b => {
            modify::<1>(cpu, mem, at(cpu.edi, 0x258), |cpu, v| {
                step(cpu, v, false, 8)
            })?;
            board_kind(cpu, mem)
        }
        0x0eb3aa => {
            if !equals(cpu, cpu.eax, 2) {
                push_all(cpu, mem, &[0, 0, cpu.esi])?;
                return mem.call(cpu, ENTER_VEHICLE, 0x0eb3b9);
            }
            boarded(cpu, mem)
        }
        _ => boarded(cpu, mem),
    }
}

fn boarded(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0ebaa0: detaching from a climb ----

fn climb_detach(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = word(mem, cpu.esp, 4)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.ecx = word(mem, cpu.ecx, 0x44)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = cpu.edx;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, cpu.ebp)?;
    cpu.eax *= 3;
    cpu.eax = body(mem, cpu.ecx, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = sx16(half(mem, cpu.eax, 0x346)?);
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = word(mem, cpu.esp, 0x18)?;
    cpu.eax = mem.u32(cpu.edi)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 0x1f, 32);
    cpu.ebp = 1 << (cpu.ecx & 31);
    cpu.eax = shift(cpu, cpu.eax, 5, Shift::Sar);
    cpu.ecx = word(mem, at(cpu.esi, cpu.eax.wrapping_mul(4)), 4)?;
    cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    if logic(cpu, cpu.ecx & cpu.ebp, 32) == 0 {
        cpu.eax = at(cpu.edi, 8);
        push(cpu, mem, cpu.eax)?;
        cpu.ecx = at(cpu.edi, 0x14);
        push_all(cpu, mem, &[cpu.ecx, 0x0600_00cd, 1])?;
        cpu.eax = 0x0500_00cb;
        cpu.ecx = cpu.edx;
        return mem.call(cpu, PLAY_ANIMATION, 0x0ebb02);
    }
    climb_refused(cpu, mem)
}

fn climb_detach_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    if logic(cpu, cpu.eax & 0xff, 8) == 0 {
        return climb_refused(cpu, mem);
    }
    cpu.ecx = mem.u32(cpu.edi)?;
    cpu.edx = cpu.ecx;
    cpu.edx = (cpu.edx as i32 >> 5) as u32;
    cpu.eax = at(cpu.esi, cpu.edx.wrapping_mul(4).wrapping_add(4));
    cpu.ecx = logic(cpu, cpu.ecx & 0x1f, 32);
    cpu.edx = shift(cpu, 1, cpu.ecx, Shift::Shl);
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = logic(cpu, cpu.ecx | cpu.edx, 32);
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, cpu.ecx)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn climb_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ebx);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0ebf20: a posture change, played from the unit's mount point ----

fn set_posture(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x18);
    push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
    cpu.edi = word(mem, cpu.esp, 0x24)?;
    cpu.esi = at(cpu.esp, 0x14);
    cpu.eax = cpu.edi;
    mem.call(cpu, UNIT_POSITION, 0x0ebf34)
}

fn posture_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0ebf34 {
        return posture_play(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    release(cpu, 0x18);
    mem.ret(cpu, 8)
}

fn posture_play(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.eax, 0x44)?;
    cpu.eax = cpu.edi;
    let index = logic(cpu, cpu.eax & 0xffff, 32);
    cpu.eax = index;
    cpu.ecx = index * 3;
    cpu.ecx = body(mem, cpu.edx, cpu.ecx)?;
    cpu.eax = word(mem, cpu.ecx, 0x14)?;
    if equals(cpu, cpu.eax, NONE) {
        cpu.ecx = add(cpu, cpu.ecx, 0x70);
        cpu.edx = mem.u32(cpu.ecx)?;
        cpu.eax = word(mem, cpu.ecx, 4)?;
        cpu.ecx = word(mem, cpu.ecx, 8)?;
        put(mem, cpu.esp, 8, cpu.edx)?;
        put(mem, cpu.esp, 0x0c, cpu.eax)?;
        put(mem, cpu.esp, 0x10, cpu.ecx)?;
    } else {
        mount_point(cpu, mem)?;
    }
    cpu.ecx = word(mem, cpu.esp, 0x28)?;
    cpu.eax = word(mem, cpu.ecx, 8)?;
    cpu.ecx = word(mem, cpu.ecx, 4)?;
    cpu.edx = at(cpu.esp, 8);
    push(cpu, mem, cpu.edx)?;
    cpu.edx = at(cpu.esp, 0x18);
    push_all(cpu, mem, &[cpu.edx, 0x0500_0049, cpu.ecx])?;
    cpu.ecx = cpu.edi;
    mem.call(cpu, PLAY_ANIMATION, 0x0ec039)
}

/// Transforms the unit's `+70` offset by its parent's node matrix.
fn mount_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    use SseOp::{AddSs, MulSs};
    cpu.esi = sx8(byte(mem, cpu.ecx, 0x18)?);
    load(cpu, mem, 1, at(cpu.ecx, 0x74))?;
    cpu.esi = imul(cpu, cpu.esi, 0x34);
    load(cpu, mem, 2, at(cpu.ecx, 0x78))?;
    load(cpu, mem, 0, at(cpu.ecx, 0x70))?;
    let index = logic(cpu, cpu.eax & 0xffff, 32);
    cpu.eax = index * 3;
    cpu.edx = body(mem, cpu.edx, cpu.eax)?;
    cpu.eax = sx16(half(mem, cpu.edx, 0x116)?);
    cpu.esi = add(cpu, cpu.esi, cpu.edx);
    let base = at(cpu.eax, cpu.esi);
    load(cpu, mem, 3, at(base, 0x1c))?;
    load(cpu, mem, 4, at(base, 0x10))?;
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    let (x, y, z) = (low(cpu, 0), low(cpu, 1), low(cpu, 2));
    // Each row: xmm3 = c·z + b·y + a·x.
    sse(cpu, 0x0ebfa7, MulSs, 3, z)?;
    sse(cpu, 0x0ebfab, MulSs, 4, y)?;
    sse(cpu, 0x0ebfaf, AddSs, 3, low(cpu, 4))?;
    load(cpu, mem, 4, at(cpu.eax, 4))?;
    sse(cpu, 0x0ebfb8, MulSs, 4, x)?;
    sse(cpu, 0x0ebfbc, AddSs, 3, low(cpu, 4))?;
    load(cpu, mem, 4, at(cpu.eax, 0x14))?;
    put(mem, cpu.esp, 8, low(cpu, 3))?;
    load(cpu, mem, 3, at(cpu.eax, 0x20))?;
    sse(cpu, 0x0ebfd0, MulSs, 3, z)?;
    sse(cpu, 0x0ebfd4, MulSs, 4, y)?;
    sse(cpu, 0x0ebfd8, AddSs, 3, low(cpu, 4))?;
    load(cpu, mem, 4, at(cpu.eax, 8))?;
    sse(cpu, 0x0ebfe1, MulSs, 4, x)?;
    sse(cpu, 0x0ebfe5, AddSs, 3, low(cpu, 4))?;
    put(mem, cpu.esp, 0x0c, low(cpu, 3))?;
    load(cpu, mem, 3, at(cpu.eax, 0x24))?;
    sse(cpu, 0x0ebff4, MulSs, 3, z)?;
    load(cpu, mem, 2, at(cpu.eax, 0x18))?;
    sse(cpu, 0x0ebffd, MulSs, 2, y)?;
    load(cpu, mem, 1, at(cpu.eax, 0x0c))?;
    sse(cpu, 0x0ec006, AddSs, 3, low(cpu, 2))?;
    sse(cpu, 0x0ec00a, MulSs, 1, x)?;
    sse(cpu, 0x0ec00e, AddSs, 3, low(cpu, 1))?;
    put(mem, cpu.esp, 0x10, low(cpu, 3))
}

// ---- 0ecf30: a leap request ----

fn leap(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push_all(cpu, mem, &[cpu.ebx, cpu.esi])?;
    cpu.esi = word(mem, cpu.esp, 0x0c)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    mem.call(cpu, CAN_LEAP, 0x0ecf3e)
}

fn leap_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ecf3e => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                return leap_refused(cpu, mem);
            }
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = word(mem, cpu.ecx, 0x44)?;
            cpu.eax = cpu.esi;
            cpu.eax = slot(cpu, cpu.eax);
            cpu.eax = body(mem, cpu.edx, cpu.eax)?;
            cpu.ecx = low8(cpu.ecx, byte(mem, cpu.eax, 0xaa)?);
            if logic(cpu, cpu.ecx & 0xff, 8) == 0 {
                cpu.eax = cpu.esi;
                return mem.call(cpu, IS_GROUNDED, 0x0ecf6a);
            }
            leap_start(cpu, mem)
        }
        0x0ecf6a => {
            if logic(cpu, cpu.eax & 0xff, 8) != 0 {
                return leap_refused(cpu, mem);
            }
            leap_start(cpu, mem)
        }
        0x0ecf91 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return leap_refused(cpu, mem);
            }
            cpu.eax = word(mem, cpu.esp, 0x10)?;
            cpu.ecx = low8(cpu.ecx, byte(mem, cpu.eax, 4)?);
            if logic(cpu, cpu.ecx & 0xff, 8) != 0 {
                cpu.ecx = at(cpu.eax, 8);
                cpu.eax = cpu.esi;
                return mem.call(cpu, FACE, 0x0ecfaa);
            }
            leaped(cpu, mem)
        }
        _ => leaped(cpu, mem),
    }
}

fn leap_start(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push_all(
        cpu,
        mem,
        &[
            0,
            0x3dcc_cccd,
            0x0a00_003e,
            0x0700_0101,
            0x0700_0101,
            0x0700_0101,
        ],
    )?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = logic(cpu, 0, 32);
    mem.call(cpu, SET_STATE, 0x0ecf91)
}

fn leaped(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn leap_refused(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ebx);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0ed560: a resurrection, one tick ----

fn resurrect_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    push_all(cpu, mem, &[cpu.ebx, cpu.ebp])?;
    cpu.ebp = word(mem, cpu.esp, 0x10)?;
    cpu.eax = cpu.ebp;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.eax = body(mem, cpu.edx, cpu.eax)?;
    push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
    cpu.edi = sx16(half(mem, cpu.eax, 0x346)?);
    cpu.edi = add(cpu, cpu.edi, cpu.eax);
    cpu.edx = at(cpu.esp, 0x18);
    cpu.esi = at(cpu.esp, 0x10);
    cpu.eax = cpu.ebp;
    cpu.ebx = low8(cpu.ebx, logic(cpu, 0, 8));
    mem.call(cpu, UNIT_STATE, 0x0ed59a)
}

fn resurrect_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x0ed59a {
        cpu.eax = word(mem, cpu.esp, 0x18)?;
        if equals(cpu, cpu.eax, 0x0c00_05b7) || equals(cpu, cpu.eax, 0x0b00_05b8) {
            cpu.eax = logic(cpu, 0, 32);
            cpu.eax = low16(cpu.eax, half(mem, cpu.edi, 0x1e)?);
            logic(cpu, cpu.eax & 0xffff, 16);
            if cpu.eax as u16 as i16 > 0 {
                cpu.eax = step(cpu, cpu.eax, true, 32);
                logic(cpu, cpu.eax & 0xffff, 16);
                put16(mem, cpu.edi, 0x1e, cpu.eax)?;
                if cpu.eax as u16 as i16 > 0 {
                    cpu.edi = pop(cpu, mem)?;
                    cpu.esi = pop(cpu, mem)?;
                    cpu.ebp = pop(cpu, mem)?;
                    cpu.eax = low8(cpu.eax, 1);
                    cpu.ebx = pop(cpu, mem)?;
                    cpu.ecx = pop(cpu, mem)?;
                    return mem.ret(cpu, 8);
                }
                push_all(
                    cpu,
                    mem,
                    &[
                        0,
                        0x3dcc_cccd,
                        0x0f00_003a,
                        0x0700_0101,
                        0x0700_0101,
                        0x0600_0086,
                    ],
                )?;
                push(cpu, mem, cpu.ebp)?;
                cpu.eax = logic(cpu, 0, 32);
                return mem.call(cpu, SET_STATE, 0x0ed5ee);
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, cpu.ebx);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0ed710: an AI emitter, one tick ----

fn emit_ai_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = word(mem, cpu.esp, 4)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.edx, 0x44)?;
    reserve(cpu, 8);
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = cpu.ecx;
    push(cpu, mem, cpu.ebp)?;
    cpu.eax = slot(cpu, cpu.eax);
    cpu.ebp = body(mem, cpu.edx, cpu.eax)?;
    cpu.ebx = sx16(half(mem, cpu.ebp, 0x12a)?);
    push_all(cpu, mem, &[cpu.esi, cpu.edi])?;
    cpu.edi = sx16(half(mem, cpu.ebp, 0x346)?);
    cpu.edx = at(cpu.esp, 0x10);
    cpu.esi = at(cpu.esp, 0x14);
    cpu.eax = cpu.ecx;
    cpu.edi = add(cpu, cpu.edi, cpu.ebp);
    cpu.ebx = add(cpu, cpu.ebx, cpu.ebp);
    mem.call(cpu, UNIT_STATE, 0x0ed753)
}

fn emit_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ed753 => emit_decide(cpu, mem),
        0x0ed79c => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 8);
            mem.ret(cpu, 8)
        }
        _ => emit_expired(cpu, mem),
    }
}

fn emit_decide(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esp, 0x10)?;
    if equals(cpu, cpu.eax, 0x0700_005c) {
        let flag = byte(mem, cpu.ebx, 0x6c)?;
        if logic(cpu, flag & 1, 8) == 0 {
            let flag = byte(mem, cpu.ebx, 0x12)?;
            if logic(cpu, flag & 1, 8) != 0 {
                cpu.ebx = low8(cpu.ebx, byte(mem, cpu.ebx, 0x11)?);
                if logic(cpu, cpu.ebx & 1, 8) == 0 && logic(cpu, cpu.ebx & 8, 8) == 0 {
                    return emit_continue(cpu, mem);
                }
            }
        }
    } else if equals(cpu, cpu.eax, 0x0800_061e) {
        return emit_count_down(cpu, mem);
    }
    let remaining = half(mem, cpu.edi, 0x38)?;
    cmp(cpu, remaining, 0, 16);
    if remaining as u16 as i16 > 0 {
        return emit_count_down(cpu, mem);
    }
    cpu.ecx = word(mem, cpu.esp, 0x1c)?;
    cpu.esi = cpu.edi;
    mem.call(cpu, FINISH_EMIT, 0x0ed79c)
}

fn emit_count_down(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = logic(cpu, 0, 32);
    cpu.eax = low16(cpu.eax, half(mem, cpu.edi, 0x38)?);
    logic(cpu, cpu.eax & 0xffff, 16);
    if cpu.eax as u16 as i16 <= 0 {
        return emit_continue(cpu, mem);
    }
    cpu.eax = step(cpu, cpu.eax, true, 32);
    logic(cpu, cpu.eax & 0xffff, 16);
    put16(mem, cpu.edi, 0x38, cpu.eax)?;
    if cpu.eax as u16 as i16 > 0 {
        return emit_continue(cpu, mem);
    }
    cpu.eax = low8(cpu.eax, byte(mem, cpu.ebp, 0x10a)?);
    cpu.eax = low8(cpu.eax, (cpu.eax & 0xff) >> 2);
    if logic(cpu, cpu.eax & 1, 8) == 0 {
        cpu.edx = sx16(half(mem, cpu.edi, 0x3a)?);
        cpu.ecx = logic(cpu, 0, 32);
        cpu.ecx = low16(cpu.ecx, half(mem, cpu.edi, 0x3c)?);
        push_all(cpu, mem, &[0, 1])?;
        cpu.eax = 1;
        push_all(cpu, mem, &[cpu.ecx, cpu.edx])?;
        return mem.call(cpu, RUMBLE, 0x0ed7e2);
    }
    emit_expired(cpu, mem)
}

fn emit_continue(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 8)
}

fn emit_expired(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = logic(cpu, NONE, 32);
    put16(mem, cpu.edi, 0x3a, cpu.eax)?;
    put16(mem, cpu.edi, 0x3c, cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 8)
}

// ---- 0ed800: going berserk ----

fn berserk_submit(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = word(mem, cpu.esp, 0x0c)?;
    push_all(cpu, mem, &[cpu.esi, cpu.edi, 0, 0x3e4c_cccd])?;
    cpu.eax = cpu.ebx;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, 0x0700_002c)?;
    cpu.eax *= 3;
    cpu.edi = body(mem, cpu.edx, cpu.eax)?;
    cpu.esi = sx16(half(mem, cpu.edi, 0x346)?);
    push_all(cpu, mem, &[0x0700_0101, 0x0700_0101, 0x0700_002c])?;
    cpu.esi = add(cpu, cpu.esi, cpu.edi);
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = logic(cpu, 0, 32);
    put16(mem, cpu.esi, 0x3e, 0)?;
    mem.call(cpu, SET_STATE, 0x0ed851)
}

fn berserk_submit_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ed851 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                push_all(
                    cpu,
                    mem,
                    &[
                        0,
                        0x3e4c_cccd,
                        0x0700_002c,
                        0x0700_0101,
                        0x0700_0101,
                        0x0600_0086,
                    ],
                )?;
                push(cpu, mem, cpu.ebx)?;
                cpu.eax = logic(cpu, 0, 32);
                return mem.call(cpu, SET_STATE, 0x0ed878);
            }
            berserk_duration(cpu, mem)
        }
        0x0ed878 => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                return berserk_marked(cpu, mem);
            }
            berserk_duration(cpu, mem)
        }
        0x0ed88c => {
            let zero = mem.u32(ZERO)?;
            if comiss(cpu, 0x0ed88c, 0, zero)? & CF != 0 {
                cpu.eax = cpu.ebx;
                return mem.call(cpu, DEFAULT_DURATION, 0x0ed8bd);
            }
            cpu.eax = mem.u32(GAME_TIME)?;
            cpu.ecx = sx16(half(mem, cpu.eax, 2)?);
            sse(cpu, 0x0ed89e, SseOp::Cvtsi2ss, 1, cpu.ecx)?;
            let seconds = low(cpu, 0);
            sse(cpu, 0x0ed8a2, SseOp::MulSs, 1, seconds)?;
            berserk_ticks(cpu, mem, 0x0ed8ac)
        }
        _ => {
            cpu.eax = mem.u32(GAME_TIME)?;
            cpu.ecx = sx16(half(mem, cpu.eax, 2)?);
            let scale = mem.u32(BERSERK_SCALE)?;
            sse(cpu, 0x0ed8c6, SseOp::MulSs, 0, scale)?;
            sse(cpu, 0x0ed8ce, SseOp::Cvtsi2ss, 1, cpu.ecx)?;
            let seconds = low(cpu, 0);
            sse(cpu, 0x0ed8d2, SseOp::MulSs, 1, seconds)?;
            berserk_ticks(cpu, mem, 0x0ed8dc)
        }
    }
}

fn berserk_duration(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebx = sx16(half(mem, cpu.edi, 0x12a)?);
    cpu.ebx = add(cpu, cpu.ebx, cpu.edi);
    cpu.eax = cpu.ebx;
    mem.call(cpu, BERSERK_DURATION, 0x0ed88c)
}

/// `movss [esp+14h],xmm1; fld; fistp [esp+0ch]`, with `fld` at `pc`, into
/// the countdown.
fn berserk_ticks(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    put(mem, cpu.esp, 0x14, low(cpu, 1))?;
    let from = at(cpu.esp, 0x14);
    x87(cpu, mem, pc, &[0xd9, 0x44, 0x24, 0x14], Some(from))?;
    let to = at(cpu.esp, 0x0c);
    x87(cpu, mem, pc + 4, &[0xdb, 0x5c, 0x24, 0x0c], Some(to))?;
    cpu.edx = low16(cpu.edx, half(mem, cpu.esp, 0x0c)?);
    put16(mem, cpu.esi, 0x3e, cpu.edx)?;
    berserk_marked(cpu, mem)
}

fn berserk_marked(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = word(mem, cpu.esi, 8)?;
    cpu.eax = logic(cpu, cpu.eax | 0x8_0000, 32);
    cpu.edi = pop(cpu, mem)?;
    put(mem, cpu.esi, 8, cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// ---- 0ed910: berserk, one tick ----

fn berserk_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0xe4);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = word(mem, cpu.esp, 0xec)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.ebp;
    cpu.edx = slot(cpu, cpu.eax);
    cpu.eax = logic(cpu, cpu.ebp & 0xffff, 32);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    cpu.eax = word(mem, cpu.edi, 0x44)?;
    cpu.edx = shift(cpu, cpu.edx, 2, Shift::Shl);
    cpu.esi = word(mem, at(cpu.eax, cpu.edx), 8)?;
    cpu.ecx = sx16(half(mem, cpu.esi, 0x346)?);
    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
    modify::<2>(cpu, mem, at(cpu.ecx, 0x3e), |cpu, v| step(cpu, v, true, 16))?;
    cpu.ecx = low16(cpu.ecx, half(mem, cpu.ecx, 0x3e)?);
    logic(cpu, cpu.ecx & 0xffff, 16);
    cpu.eax = low8(cpu.eax, 1);
    if cpu.ecx as u16 as i16 > 0 {
        return berserk_leave(cpu, mem);
    }
    cpu.ecx = word(mem, cpu.edi, 0x44)?;
    cpu.edx = word(mem, at(cpu.ecx, cpu.edx), 8)?;
    cpu.eax = low16(cpu.eax, sx8(byte(mem, cpu.edx, 0x212)?));
    cmp(cpu, cpu.eax, NONE, 16);
    if cpu.eax & 0xffff == 0xffff {
        return berserk_dropped(cpu, mem);
    }
    cpu.eax = sx16(cpu.eax);
    cpu.eax = word(mem, at(cpu.edx, cpu.eax.wrapping_mul(4)), 0x218)?;
    if equals(cpu, cpu.eax, NONE) {
        return berserk_dropped(cpu, mem);
    }
    cpu.edx = word(mem, cpu.edi, 0x44)?;
    cpu.ecx = slot(cpu, cpu.eax);
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    cpu.eax = body(mem, cpu.edx, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    cpu.ecx = shift(cpu, cpu.ecx, 4, Shift::Shl);
    cpu.eax = word(mem, at(cpu.ecx, cpu.edx), 8)?;
    let flag = byte(mem, cpu.eax, 0x12f)?;
    if logic(cpu, flag & 1, 8) != 0 {
        return berserk_dropped(cpu, mem);
    }
    cpu.esi = word(mem, cpu.esi, 0x12c)?;
    if !equals(cpu, cpu.esi, NONE) {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = cpu.esi;
        return mem.call(cpu, ACTOR_OF, 0x0ed9c2);
    }
    berserk_force_drop(cpu, mem)
}

fn berserk_update_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0ed9c2 => {
            logic(cpu, cpu.eax, 32);
            let found = cpu.eax != 0;
            cpu.ebx = pop(cpu, mem)?;
            if found {
                cpu.eax = word(mem, cpu.eax, 0x3c)?;
                if !equals(cpu, cpu.eax, NONE) {
                    push_all(cpu, mem, &[0, cpu.ebp, cpu.eax])?;
                    cpu.esi = at(cpu.esp, 0x38);
                    return mem.call(cpu, PLACEMENT, 0x0ed9dc);
                }
            }
            berserk_force_drop(cpu, mem)
        }
        0x0ed9dc => {
            cpu.ecx = cpu.esi;
            push(cpu, mem, cpu.ecx)?;
            mem.call(cpu, NEW_OBJECT, 0x0ed9e4)
        }
        0x0ed9e4 => {
            if !equals(cpu, cpu.eax, NONE) {
                push_all(cpu, mem, &[4, cpu.eax, cpu.ebp])?;
                return mem.call(cpu, GIVE_WEAPON, 0x0ed9f2);
            }
            berserk_force_drop(cpu, mem)
        }
        0x0ed9f2 => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
            cpu.ebp = pop(cpu, mem)?;
            release(cpu, 0xe4);
            mem.ret(cpu, 8)
        }
        _ => berserk_dropped(cpu, mem),
    }
}

fn berserk_force_drop(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = at(cpu.esp, 0x0c);
    push_all(cpu, mem, &[cpu.edx, cpu.ebp])?;
    put(mem, cpu.esp, 0x14, 9)?;
    put8(mem, cpu.esp, 0x18, 1)?;
    mem.call(cpu, FORCE_DROP_ACTION, 0x0eda18)
}

fn berserk_dropped(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    berserk_leave(cpu, mem)
}

fn berserk_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    release(cpu, 0xe4);
    mem.ret(cpu, 8)
}

// ---- 0ede60: deploying a turret ----

fn deploy_turret(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.ecx, 0x44)?;
    reserve(cpu, 8);
    push_all(cpu, mem, &[cpu.ebx, cpu.esi, cpu.edi])?;
    cpu.edi = word(mem, cpu.esp, 0x18)?;
    cpu.ebx = logic(cpu, 0, 32);
    push_all(cpu, mem, &[cpu.ebx, 0x3e4c_cccd])?;
    cpu.eax = cpu.edi;
    cpu.eax = logic(cpu, cpu.eax & 0xffff, 32);
    push(cpu, mem, 0x0600_06ac)?;
    cpu.eax *= 3;
    cpu.eax = body(mem, cpu.edx, cpu.eax)?;
    cpu.esi = sx16(half(mem, cpu.eax, 0x346)?);
    push_all(cpu, mem, &[0x0700_0101, 0x0700_0101, 0x0600_0086])?;
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    push(cpu, mem, cpu.edi)?;
    cpu.eax = logic(cpu, 0, 32);
    mem.call(cpu, SET_STATE, 0x0edeae)
}

fn turret_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x0edeae => {
            if logic(cpu, cpu.eax & 0xff, 8) == 0 {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                cpu.eax = low8(cpu.eax, cpu.ebx);
                cpu.ebx = pop(cpu, mem)?;
                release(cpu, 8);
                return mem.ret(cpu, 8);
            }
            cpu.edx = word(mem, cpu.esi, 8)?;
            cpu.eax = word(mem, cpu.esp, 0x1c)?;
            cpu.edx = logic(cpu, cpu.edx | 0x20_0000, 32);
            put(mem, cpu.esi, 8, cpu.edx)?;
            put8(mem, cpu.esi, 0x40, cpu.ebx)?;
            let aimed = byte(mem, cpu.eax, 4)?;
            cmp(cpu, aimed, cpu.ebx, 8);
            if aimed != cpu.ebx & 0xff {
                cpu.ecx = word(mem, cpu.eax, 8)?;
                cpu.edx = word(mem, cpu.eax, 0x0c)?;
                cpu.eax = at(cpu.esp, 0x0c);
                put(mem, cpu.esp, 0x0c, cpu.ecx)?;
                put(mem, cpu.esp, 0x10, cpu.edx)?;
                return mem.call(cpu, MAGNITUDE, 0x0edee1);
            }
            turret_deployed(cpu, mem)
        }
        0x0edee1 => {
            let zero = mem.u32(ZERO)?;
            if comiss(cpu, 0x0edee1, 0, zero)? & (CF | ZF) == 0 {
                cpu.ecx = at(cpu.esp, 0x0c);
                cpu.eax = cpu.edi;
                return mem.call(cpu, FACE, 0x0edef5);
            }
            turret_deployed(cpu, mem)
        }
        _ => turret_deployed(cpu, mem),
    }
}

fn turret_deployed(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 8);
    mem.ret(cpu, 8)
}

// ---- 0edff0: facing along the unit's planar aim ----

fn align_facing(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    reserve(cpu, 0x0c);
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.edx, 0x44)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = slot(cpu, cpu.ecx);
    cpu.ecx = body(mem, cpu.edx, cpu.ecx)?;
    cpu.edx = word(mem, cpu.ecx, 0x168)?;
    cpu.ecx = word(mem, cpu.ecx, 0x16c)?;
    put(mem, cpu.esp, 8, cpu.ecx)?;
    let (x, y) = (at(cpu.esp, 4), at(cpu.esp, 8));
    let top = cpu.esp;
    x87(cpu, mem, 0x0ee01b, &[0xd9, 0x44, 0x24, 0x08], Some(y))?;
    x87(cpu, mem, 0x0ee01f, &[0xd8, 0x4c, 0x24, 0x08], Some(y))?;
    mem.set_u32(x, cpu.edx)?;
    x87(cpu, mem, 0x0ee027, &[0xd9, 0x44, 0x24, 0x04], Some(x))?;
    x87(cpu, mem, 0x0ee02b, &[0xd8, 0x4c, 0x24, 0x04], Some(x))?;
    x87(cpu, mem, 0x0ee02f, &[0xde, 0xc1], None)?;
    x87(cpu, mem, 0x0ee031, &[0xd9, 0xfa], None)?;
    x87(cpu, mem, 0x0ee033, &[0xd9, 0x14, 0x24], Some(top))?;
    x87(cpu, mem, 0x0ee036, &[0xd9, 0xe1], None)?;
    x87(
        cpu,
        mem,
        0x0ee038,
        &[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00],
        Some(EPSILON),
    )?;
    x87(cpu, mem, 0x0ee03e, &[0xdf, 0xf1], None)?;
    x87(cpu, mem, 0x0ee040, &[0xdd, 0xd8], None)?;
    if cpu.eflags & (CF | ZF) == 0 {
        return aligned(cpu, mem);
    }
    load(cpu, mem, 1, top)?;
    let zero = mem.u32(ZERO)?;
    let set = comiss(cpu, 0x0ee049, 1, zero)?;
    load(cpu, mem, 0, ONE)?;
    let length = low(cpu, 1);
    sse(cpu, 0x0ee058, SseOp::DivSs, 0, length)?;
    cpu.xmm[2] = cpu.xmm[0];
    let east = mem.u32(x)?;
    sse(cpu, 0x0ee05f, SseOp::MulSs, 2, east)?;
    mem.set_u32(x, low(cpu, 2))?;
    load(cpu, mem, 2, y)?;
    let inverse = low(cpu, 0);
    sse(cpu, 0x0ee071, SseOp::MulSs, 2, inverse)?;
    mem.set_u32(y, low(cpu, 2))?;
    if set & (CF | ZF) == 0 {
        cpu.ecx = x;
        return mem.call(cpu, FACE, 0x0ee086);
    }
    aligned(cpu, mem)
}

fn align_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    aligned(cpu, mem)
}

fn aligned(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    release(cpu, 0x0c);
    mem.ret(cpu, 0)
}

// ---- 0ee8a0: whether a unit's weapon loops its overheat ----

fn overheated_loop(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.edx = word(mem, cpu.esi, 0x44)?;
    cpu.ecx *= 3;
    cpu.ecx = body(mem, cpu.edx, cpu.ecx)?;
    cpu.edx = word(mem, cpu.esp, 8)?;
    cpu.edx = low16(cpu.edx, sx8(byte(mem, at(cpu.ecx, cpu.edx), 0x212)?));
    cpu.eax = low8(cpu.eax, logic(cpu, 0, 8));
    cmp(cpu, cpu.edx, NONE, 16);
    if cpu.edx & 0xffff != 0xffff {
        cpu.edx = sx16(cpu.edx);
        cpu.ecx = word(mem, at(cpu.ecx, cpu.edx.wrapping_mul(4)), 0x218)?;
        if !equals(cpu, cpu.ecx, NONE) {
            cpu.ecx = logic(cpu, cpu.ecx & 0xffff, 32);
            cpu.eax = cpu.ecx * 3;
            cpu.ecx = word(mem, cpu.esi, 0x44)?;
            cpu.eax = body(mem, cpu.ecx, cpu.eax)?;
            cpu.eax = low16(cpu.eax, half(mem, cpu.eax, 0x16c)?);
            cpu.edx = low8(cpu.edx, cpu.eax);
            cpu.edx = low8(cpu.edx, (cpu.edx & 0xff) >> 1);
            let mut looping = false;
            if logic(cpu, cpu.edx & 1, 8) != 0 {
                cpu.eax = low8(cpu.eax, (cpu.eax & 0xff) >> 2);
                looping = logic(cpu, cpu.eax & 1, 8) == 0;
            }
            cpu.eax = if looping {
                low8(cpu.eax, 1)
            } else {
                low8(cpu.eax, logic(cpu, 0, 8))
            };
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep: those this module does not replace.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.callees.iter().copied())
        .filter(|&t| SITES.binary_search_by_key(&t, |s| s.entry).is_err())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown unit action callback at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate unit action callback or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected unit action callback at {entry:#x}"
        );
        let (run, resume) = (site.run, site.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = run(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = resume(cpu, &mut ctx.memory(), pc);
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
