//! Recorded animation playback (the event handlers of both stream formats,
//! their controller deltas and the two stream walkers), starting a playback,
//! the time it has left, the threads that control a unit, the playback
//! array's creation and the flying camera's
//! static scale initializers. Each routine runs from its entry, or a return
//! to it, up to the next call, leaving retail's registers, flags, x87 and SSE
//! state, stack and memory.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use runtime::events::GuestException;
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, imul, pop, push};

pub(crate) const FEATURE: &str = "host:recorded_animation";
pub(crate) const NAME: &str = "Recorded animation";

/// The playback threads' data array.
const THREADS: u32 = 0x4f_5724;
/// The allocator the array comes from.
const ALLOCATOR: u32 = 0x51_0c2c;
/// Format 0 handlers by event type, and format 1's.
const HANDLERS: u32 = 0x47_10f0;
const HANDLERS_V1: u32 = 0x47_1220;
const DELAY_TABLE: u32 = 0x29_f16c;
/// Radians a controller unit.
const RADIANS: u32 = 0x45_dfa4;
/// The flying camera's scale.
const SCALE: u32 = 0x45_dfe4;
/// A controller angle's half turn.
const WRAP: u32 = 1000;

const CHECK_STREAM: u32 = 0x2c_4e10;
const NEW_ARRAY: u32 = 0x16_b5f0;
const RESET_CAMERA: u32 = 0x0b_5cd0;
const ADD_CHAR: u32 = 0x29_ed00;
const ADD_SHORT: u32 = 0x29_ed40;
const DIRECTION: u32 = 0x29_ed80;
const HAS_THREAD: u32 = 0x1f_b6f0;
const THREAD_OF: u32 = 0x1f_b760;
/// Claims a slot of the data array at EDX.
const NEW_THREAD: u32 = 0x16_b840;
const BUSY_UNIT: u32 = 0x0c_bf40;
const TAKE_UNIT: u32 = 0x0c_bf60;
/// The scenario, whose block at `+0x110` holds the recordings.
const SCENARIO: u32 = 0x4e_0350;
/// Per stream version, the table whose first method starts a playback.
const STARTERS: u32 = 0x46_fd5c;
const OBJECTS: u32 = 0x4e_0300;
/// The game's clock, and the constant `time_left` scales it by.
const TIME: u32 = 0x51_0c54;
const TICK_SCALE: u32 = 0x45_dcfc;

/// Every direct callee with the bytes of arguments it pops.
const CALLEES: &[(u32, u32)] = &[
    (RESET_CAMERA, 0),
    (NEW_ARRAY, 12),
    (ADD_CHAR, 0),
    (ADD_SHORT, 0),
    (DIRECTION, 0),
    (CHECK_STREAM, 8),
    (HAS_THREAD, 4),
    (THREAD_OF, 4),
    (NEW_THREAD, 0),
    (BUSY_UNIT, 0),
    (TAKE_UNIT, 8),
];

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The addresses its calls return to.
    resumes: &'static [u32],
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Method {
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
    method(0x1f_b2f0, 64, 0xa222_5171_5a23_ed1f, &[0x1f_b303, 0x1f_b322], initialize),
    method(0x1f_b360, 344, 0x4cb1_c688_abf6_d77d, &[0x1f_b3a1, 0x1f_b3b4, 0x1f_b3cb, 0x1f_b434, 0x1f_b43c, 0x1f_b443], play),
    method(0x1f_b4c0, 76, 0x3521_2b91_a3eb_3ef9, &[0x1f_b4cd], time_left),
    method(HAS_THREAD, 109, 0x1bd3_5c87_cf93_3317, &[], has_thread),
    method(THREAD_OF, 122, 0x2473_e833_cbc8_1837, &[], controlling_thread),
    method(0x29_ec30, 20, 0xac26_b8f5_e09b_d049, &[], animation_state),
    method(0x29_ec50, 23, 0x68aa_89ef_6905_b38f, &[], aiming_speed),
    method(0x29_ec70, 21, 0x450a_3503_9dc2_3a8d, &[], control_flags),
    method(0x29_ec90, 21, 0x0c7e_1de8_33a1_6767, &[], primary_weapon),
    method(0x29_ecb0, 21, 0xe6c2_7d6f_7139_0850, &[], secondary_weapon),
    method(0x29_ecd0, 37, 0x77fe_0af1_660f_180e, &[], throttle),
    method(ADD_CHAR, 64, 0xa380_868a_b055_be7f, &[], add_char),
    method(ADD_SHORT, 61, 0x594f_8597_9e78_ce1e, &[], add_short),
    method(DIRECTION, 62, 0x7287_d4af_c7bf_0aa1, &[], direction),
    method(0x29_edc0, 348, 0x82de_7c04_3902_ba88, &[0x29_edfa, 0x29_ee76, 0x29_ee81, 0x29_ef01, 0x29_ef0b], char_vectors),
    method(0x29_ef20, 348, 0xd5af_b7ad_c800_5630, &[0x29_ef5a, 0x29_efd6, 0x29_efe1, 0x29_f061, 0x29_f06b], short_vectors),
    method(0x29_f080, 51, 0x6daa_87c9_e23e_8314, &[0x29_f095], start_stream),
    method(0x29_f0c0, 170, 0x6b0c_76f1_947a_fd13, &[0x29_f13f], apply_stream),
    method(0x29_f180, 24, 0x751b_8302_5bdc_53cf, &[], animation_state_v1),
    method(0x29_f1a0, 27, 0xe3d8_3f4a_1f19_f00d, &[], aiming_speed_v1),
    method(0x29_f1c0, 25, 0xcbf5_bca9_2093_31d6, &[], control_flags_v1),
    method(0x29_f1e0, 24, 0x6585_8646_74d3_a8d9, &[], primary_weapon_v1),
    method(0x29_f200, 24, 0xa45a_4cc5_71f9_47ea, &[], secondary_weapon_v1),
    method(0x29_f220, 38, 0xec42_3fa0_f8df_baa6, &[], throttle_v1),
    method(0x29_f250, 40, 0xe80f_7910_ec01_07c7, &[], facing_v1),
    method(0x29_f280, 40, 0x0903_8887_84dd_9973, &[], aiming_v1),
    method(0x29_f2b0, 40, 0xc453_3bde_91c0_034f, &[], looking_v1),
    method(0x29_f2e0, 135, 0xf38e_446f_ee59_58b5, &[], angles_v1),
    method(0x29_f370, 106, 0x0f36_574a_6a60_24d1, &[], vectors_v1),
    method(0x29_f3e0, 24, 0x4495_eed2_a93c_d313, &[0x29_f3f4], start_stream_v1),
    method(0x29_f400, 115, 0xcdb2_eb1c_3c46_f4cb, &[0x29_f43c], apply_stream_v1),
    method(0x37_6370, 25, 0xb998_2f5c_c2da_54f1, &[], camera_scale),
    method(0x37_64a0, 25, 0x9ad6_3336_34a7_0691, &[], camera_scale),
    method(0x37_6590, 25, 0x7fbf_6a8e_94fe_6e51, &[], camera_scale),
    method(0x37_6670, 25, 0x7625_2869_3330_b731, &[], camera_scale),
    method(0x37_66f0, 25, 0xc58f_9947_3933_9271, &[], camera_scale),
    method(0x37_6960, 25, 0xe0bc_20cd_77dd_a551, &[], camera_scale),
    method(0x37_6bf0, 50, 0x07da_dc68_5877_3d22, &[0x37_6bfb], camera_reset),
    method(0x37_6fd0, 25, 0x094f_c8bf_068b_8189, &[], camera_scale),
    method(0x37_7190, 25, 0xc6e1_f679_690d_5ba9, &[], camera_scale),
    method(0x37_7630, 25, 0xa3f0_251c_c73a_d48d, &[], camera_scale),
    method(0x37_8760, 25, 0x8413_1ee5_9318_44ed, &[], camera_scale),
];

// Operands.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
fn get(m: &Guest, base: u32, offset: u32) -> Fault<u32> {
    m.u32(at(base, offset))
}

fn get16(m: &Guest, base: u32, offset: u32) -> Fault<u16> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

fn get8(m: &Guest, base: u32, offset: u32) -> Fault<u8> {
    m.u8(at(base, offset))
}

fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Fault {
    m.set_u32(at(base, offset), value)
}

fn put16(m: &mut Guest, base: u32, offset: u32, value: u16) -> Fault {
    m.write(at(base, offset), value.to_le_bytes())
}

/// `movsx r32, byte`.
fn sx8(value: u8) -> u32 {
    value as i8 as u32
}

/// `movsx r32, word`.
fn sx16(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

// Flags.

fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

// SHR by two or SAR by five. OF is undefined for both counts.
fn shifted(c: &mut CpuAbi, result: u32, last_bit: u32) {
    logic_flags(c, result);
    c.eflags |= last_bit & 1;
    c.eflags_defined &= !0x800;
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(c, value);
    value.wrapping_add(1)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

/// `dec`, which keeps CF.
fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    cmp(c, value, 1);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// `shl value, count` for `1 < count < 32`.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    shifted(c, result, value >> (32 - count));
    result
}

/// `add r16, r16`.
fn add16(c: &mut CpuAbi, a: u16, b: u16) -> u16 {
    const STATUS: u32 = 0x8d5;
    let (result, carry) = a.overflowing_add(b);
    let parity = (result as u8).count_ones() % 2 == 0;
    let overflow = !(a ^ b) & (a ^ result) & 0x8000 != 0;
    let flags = u32::from(carry)
        | u32::from(parity) << 2
        | u32::from((a ^ b ^ result) & 0x10)
        | u32::from(result == 0) << 6
        | u32::from(result >> 15) << 7
        | u32::from(overflow) << 11;
    c.eflags = c.eflags & !STATUS | flags;
    c.eflags_defined |= STATUS;
    result
}

/// `add dword [address], by`.
fn advance(c: &mut CpuAbi, m: &mut Guest, address: u32, by: u32) -> Fault {
    let value = m.u32(address)?;
    m.set_u32(address, value.wrapping_add(by))?;
    add_flags(c, value, by);
    Ok(())
}

// x87 and SSE.

fn raised(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

/// Publish exceptions only after releasing the memory guard. A fault while
/// reading the instruction or an operand remains a guest memory fault.
fn execute(method: &Method, pc: u32, c: &mut CpuAbi, ctx: &mut runtime::ExecCtx) -> Step {
    let result = (method.run)(pc, c, &mut ctx.memory());
    let Err(fault) = &result else { return result };
    if fault.len != 0 || fault.access != Access::Execute {
        return result;
    }
    let pc = fault.addr;
    c.eip = pc;
    let event = match fault.reason {
        FaultReason::InvalidOperation => {
            return Ok(crate::callback_abi::finish_simd(
                c,
                ctx,
                TransferAbi::fault(0),
            ));
        }
        FaultReason::UnsupportedDevice => runtime::Event::GuestException {
            pc,
            saved_eip: pc,
            exception: GuestException::FpError {
                status: c.x87.status,
            },
            backtrace: ctx.backtrace(pc),
        },
        _ => {
            return Ok(TransferAbi::stop(ctx.emit(runtime::Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
    };
    Ok(TransferAbi::fault(ctx.emit(event)))
}

/// A scalar SSE operation on XMM0.
fn scalar(c: &mut CpuAbi, pc: u32, op: SseOp, operand: u32) -> Fault {
    let value = u128::from_le_bytes(c.xmm[0]);
    let result = ir::interp::sse_op(&mut c.mxcsr, op, &[value, operand.into()])
        .map_err(|_| raised(pc, FaultReason::InvalidOperation))?;
    c.xmm[0] = result.to_le_bytes();
    Ok(())
}

struct Operands<'a> {
    mem: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, address: u32, buffer: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(address, buffer, 1).map_err(|fault| {
            self.fault = Some(fault);
            address
        })
    }

    // The only stores here are `fstp`'s dwords.
    fn write(&mut self, address: u32, buffer: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buffer.try_into().map_err(|_| address)?;
        self.mem.write(address, bytes).map_err(|fault| {
            self.fault = Some(fault);
            address
        })
    }
}

/// The x87 instruction at `pc`, with its memory operand's address.
fn x87(c: &mut CpuAbi, m: &mut Guest, pc: u32, operand: Option<u32>) -> Fault {
    if c.x87.status & ir::x87::SW_ES != 0 {
        return Err(raised(pc, FaultReason::UnsupportedDevice));
    }
    let bytes = m.read::<8>(pc)?;
    let instruction = Decoder::with_ip(32, &bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut operands = Operands {
        mem: m,
        fault: None,
    };
    if recomp::x87::exec(&mut interp, &mut operands, &instruction).is_err() {
        return Err(operands
            .fault
            .unwrap_or_else(|| raised(pc, FaultReason::InvalidBuffer)));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = ir::x87::GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = ir::x87::GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// The unit vector of the controller angles `[esp slot]` and `second`, to
/// `out`: the same seventeen instructions at `pcs`.
fn spherical(
    c: &mut CpuAbi,
    m: &mut Guest,
    pcs: [u32; 17],
    slot: u32,
    second: u32,
    out: u32,
) -> Fault {
    x87(c, m, pcs[0], Some(slot))?;
    m.set_u32(slot, second)?;
    x87(c, m, pcs[1], Some(RADIANS))?;
    x87(c, m, pcs[2], Some(slot))?;
    x87(c, m, pcs[3], Some(RADIANS))?;
    for &pc in &pcs[4..9] {
        x87(c, m, pc, None)?;
    }
    x87(c, m, pcs[9], Some(out))?;
    for &pc in &pcs[10..13] {
        x87(c, m, pc, None)?;
    }
    x87(c, m, pcs[13], Some(at(out, 4)))?;
    x87(c, m, pcs[14], None)?;
    x87(c, m, pcs[15], None)?;
    x87(c, m, pcs[16], Some(at(out, 8)))
}

// The playback array.

/// `0x1fb2f0`: allocate and set up the threads' data array.
fn initialize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_b303 => {
            c.esi = c.eax;
            logic(c, c.esi);
            if c.esi != 0 {
                for word in [c.ebx, c.edi, 0x45_61d0, c.esi] {
                    push(c, m, word)?;
                }
                c.ecx = logic(c, 0);
                c.edx = 0xa0;
                c.ebx = 1;
                return m.call(c, NEW_ARRAY, 0x1f_b322);
            }
        }
        0x1f_b322 => {
            let flags = get8(m, c.esi, 0x2a)? | 4;
            m.set_u8(at(c.esi, 0x2a), flags)?;
            logic(c, sx8(flags));
            c.ebx = pop(c, m)?;
        }
        _ => {
            c.ecx = m.u32(ALLOCATOR)?;
            c.eax = m.u32(c.ecx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, 0xf0)?;
            c.edi = c.ecx;
            let target = m.u32(c.eax)?;
            return m.call(c, target, 0x1f_b303);
        }
    }
    c.edi = pop(c, m)?;
    m.set_u32(THREADS, c.esi)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Both walks' step: from the thread after EDX to the next one in use, with
/// the array in EDI, its in-use words in ESI and the last bit tried in EBP.
fn next_thread(c: &mut CpuAbi, m: &Guest) -> Fault<bool> {
    c.edx = inc(c, c.edx);
    if (c.edx as i32) < 0 {
        return Ok(false);
    }
    let count = get(m, c.edi, 0x38)?;
    cmp(c, c.edx, count);
    if c.edx as i32 >= count as i32 {
        return Ok(false);
    }
    c.esi = get(m, c.edi, 0x48)?;
    loop {
        c.ecx = c.edx & 0x1f;
        c.ebp = 1 << c.ecx;
        c.ecx = (c.edx as i32 >> 5) as u32;
        shifted(c, c.ecx, c.edx >> 4);
        let word = get(m, c.esi, c.ecx.wrapping_mul(4))?;
        logic(c, word & c.ebp);
        if word & c.ebp != 0 {
            return Ok(true);
        }
        c.ecx = get(m, c.edi, 0x38)?;
        c.edx = inc(c, c.edx);
        cmp(c, c.edx, c.ecx);
        if c.edx as i32 >= c.ecx as i32 {
            return Ok(false);
        }
    }
}

/// `0x1fb6f0(unit)`: whether a thread plays on the unit and is not finished.
fn has_thread(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(THREADS)?;
    low8(&mut c.eax, 0);
    logic(c, 0);
    c.edx = logic(c, u32::MAX);
    while next_thread(c, m)? {
        cmp(c, c.edx, u32::MAX);
        if c.edx == u32::MAX {
            break;
        }
        c.ecx = get(m, c.edi, 0x24)?;
        c.esi = get(m, c.edi, 0x44)?;
        c.ecx = imul(c, c.ecx, c.edx);
        c.ecx = add(c, c.ecx, c.esi);
        if c.ecx == 0 {
            break;
        }
        c.esi = get(m, c.esp, 0x10)?;
        let unit = get(m, c.ecx, 4)?;
        cmp(c, unit, c.esi);
        if unit == c.esi {
            let done = get8(m, c.ecx, 0xa)? & 1;
            logic(c, done.into());
            if done == 0 {
                low8(&mut c.eax, 1);
                break;
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x1fb360(flags)`: starts recording CX on the unit in EAX.
fn play(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x1f_b3a1 => {
            c.edi = imul(c, c.edi, 0x34);
            c.esi = c.eax;
            c.eax = get(m, c.ebp, 0x114)?;
            push(c, m, c.ebx)?;
            c.edi = add(c, c.edi, c.eax);
            m.call(c, HAS_THREAD, 0x1f_b3b4)
        }
        0x1f_b3b4 => {
            logic(c, sx8(c.eax as u8));
            if c.eax as u8 != 0 {
                return play_refused(c, m);
            }
            logic(c, c.esi);
            if c.esi != 0 {
                return prepare(c, m);
            }
            c.edx = m.u32(THREADS)?;
            m.call(c, NEW_THREAD, 0x1f_b3cb)
        }
        0x1f_b3cb => {
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return play_refused(c, m);
            }
            c.eax = logic(c, c.eax & 0xffff);
            c.esi = c.eax.wrapping_mul(5);
            c.eax = get(m, c.edx, 0x44)?;
            c.esi = shl(c, c.esi, 5);
            c.esi = add(c, c.esi, c.eax);
            if c.esi == 0 {
                return play_refused(c, m);
            }
            prepare(c, m)
        }
        0x1f_b434 => {
            push(c, m, 1)?;
            push(c, m, c.ebx)?;
            m.call(c, TAKE_UNIT, 0x1f_b43c)
        }
        0x1f_b43c => {
            c.eax = c.ebx;
            m.call(c, BUSY_UNIT, 0x1f_b443)
        }
        0x1f_b443 => started(c, m),
        _ => {
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            low8(&mut c.eax, 0);
            logic(c, 0);
            cmp(c, c.ebx, u32::MAX);
            m.set_u8(at(c.esp, 7), 0)?;
            if c.ebx == u32::MAX {
                return play_leave(c, m);
            }
            cmp16(c, c.ecx as u16, 0xffff);
            if c.ecx as u16 == 0xffff {
                return play_leave(c, m);
            }
            push(c, m, c.ebp)?;
            c.ebp = m.u32(SCENARIO)?;
            push(c, m, c.edi)?;
            c.edi = sx16(c.ecx as u16);
            let count = get(m, c.ebp, 0x110)?;
            cmp(c, c.edi, count);
            if c.edi as i32 >= count as i32 {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                return play_leave(c, m);
            }
            push(c, m, c.esi)?;
            c.eax = at(c.esp, 0x14);
            push(c, m, c.eax)?;
            m.call(c, THREAD_OF, 0x1f_b3a1)
        }
    }
}

/// Fills the thread at ESI from the recording at EDI and calls its version's
/// starter.
fn prepare(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put(m, c.esi, 4, c.ebx)?;
    put(m, c.esi, 0xc, 0)?;
    let ticks = get16(m, c.edi, 0x24)?;
    low16(&mut c.ecx, ticks);
    put16(m, c.esi, 8, ticks)?;
    c.edx = get(m, c.edi, 0x30)?;
    put(m, c.esi, 0x10, c.edx)?;
    let version = get8(m, c.edi, 0x20)?;
    low16(&mut c.ecx, version.into());
    let flags = get8(m, c.esi, 0xa)? & 0xfe;
    m.set_u8(at(c.esi, 0xa), flags)?;
    logic(c, sx8(flags));
    c.eax = at(c.esi, 0x10);
    c.ecx = dec(c, c.ecx);
    c.edx = sx16(c.ecx as u16);
    put16(m, c.esi, 0x9c, c.ecx as u16)?;
    c.ecx = get(m, c.edx.wrapping_mul(4), STARTERS)?;
    c.edx = logic(c, 0);
    let unit_version = get8(m, c.edi, 0x22)?;
    low8(&mut c.edx, unit_version);
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    c.eax = at(c.esi, 0x14);
    push(c, m, c.eax)?;
    c.edx = at(c.esi, 0x90);
    push(c, m, c.edx)?;
    let starter = m.u32(c.ecx)?;
    m.call(c, starter, 0x1f_b434)
}

/// Marks the thread and its unit once the unit is taken.
fn started(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, sx8(c.eax as u8));
    let flags = get8(m, c.esi, 0xa)?;
    let flags = if c.eax as u8 != 0 {
        flags | 4
    } else {
        flags & 0xfb
    };
    m.set_u8(at(c.esi, 0xa), flags)?;
    logic(c, sx8(flags));
    c.edx = m.u32(OBJECTS)?;
    c.ecx = get(m, c.edx, 0x44)?;
    c.ebx = logic(c, c.ebx & 0xffff);
    c.eax = c.ebx.wrapping_mul(3);
    c.eax = shl(c, c.eax, 2);
    c.ecx = get(m, at(c.ecx, c.eax), 8)?;
    c.ebx = get(m, c.ecx, 0x134)?;
    c.ecx = add(c, c.ecx, 0x134);
    c.ebx = logic(c, c.ebx & !1);
    m.set_u32(c.ecx, c.ebx)?;
    c.edx = get(m, c.edx, 0x44)?;
    c.eax = get(m, at(c.edx, c.eax), 8)?;
    c.edx = get(m, c.eax, 0x134)?;
    c.eax = add(c, c.eax, 0x134);
    c.edx = logic(c, c.edx | 0x40_0000);
    m.set_u32(c.eax, c.edx)?;
    let asked = get16(m, c.esp, 0x1c)?;
    low16(&mut c.eax, asked);
    let flags = get16(m, c.esi, 0xa)? | asked;
    put16(m, c.esi, 0xa, flags)?;
    logic(c, sx16(flags));
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 1);
    play_leave(c, m)
}

fn play_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let result = get8(m, c.esp, 0x13)?;
    low8(&mut c.eax, result);
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    play_leave(c, m)
}

fn play_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 4)
}

/// `0x1fb4c0`: the ticks the unit in EAX has left to play.
fn time_left(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x1f_b4cd {
        c.esp = sub(c, c.esp, 8);
        push(c, m, c.ebx)?;
        c.ebx = c.eax;
        push(c, m, 0)?;
        return m.call(c, THREAD_OF, 0x1f_b4cd);
    }
    c.ecx = c.eax;
    c.eax = logic(c, 0);
    logic(c, c.ecx);
    if c.ecx != 0 {
        let unit = get(m, c.ecx, 4)?;
        cmp(c, unit, c.ebx);
        if unit == c.ebx {
            c.eax = get16(m, c.ecx, 8)?.into();
            c.ecx = m.u32(TIME)?;
            scalar(c, 0x1f_b4e4, SseOp::Cvtsi2ss, c.eax)?;
            let rate = get(m, c.ecx, 4)?;
            scalar(c, 0x1f_b4e8, SseOp::MulSs, rate)?;
            let scale = m.u32(TICK_SCALE)?;
            scalar(c, 0x1f_b4ed, SseOp::MulSs, scale)?;
            let [a, b, d, e, ..] = c.xmm[0];
            m.write(at(c.esp, 4), [a, b, d, e])?;
            x87(c, m, 0x1f_b4fb, Some(at(c.esp, 4)))?;
            x87(c, m, 0x1f_b4ff, Some(at(c.esp, 8)))?;
            c.eax = get(m, c.esp, 8)?;
        }
    }
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0)
}

/// `0x1fb760`: the handle of the thread playing on the unit in EBX, or -1,
/// with its record in EAX and, where asked, the handle stored.
fn controlling_thread(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ecx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.eax = logic(c, 0);
    c.edx = logic(c, u32::MAX);
    push(c, m, c.edi)?;
    c.edi = m.u32(THREADS)?;
    put(m, c.esp, 0xc, c.edx)?;
    while next_thread(c, m)? {
        cmp(c, c.edx, u32::MAX);
        if c.edx == u32::MAX {
            break;
        }
        c.ecx = get(m, c.edi, 0x24)?;
        c.esi = get(m, c.edi, 0x44)?;
        c.ecx = imul(c, c.ecx, c.edx);
        c.ebp = get(m, at(c.ecx, c.esi), 4)?;
        c.ecx = add(c, c.ecx, c.esi);
        c.esi = sx16(get16(m, c.ecx, 0)?) << 16 | c.edx;
        cmp(c, c.ebp, c.ebx);
        if c.ebp == c.ebx {
            c.eax = c.ecx;
            put(m, c.esp, 0xc, c.esi)?;
            break;
        }
    }
    c.ecx = get(m, c.esp, 0x14)?;
    logic(c, c.ecx);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    if c.ecx != 0 {
        c.edx = m.u32(c.esp)?;
        m.set_u32(c.ecx, c.edx)?;
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

// Format 0 event handlers: `(event, control, unit, cursor)`, the value at
// the cursor.

/// EAX the cursor's address, ECX the cursor.
fn cursor(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.eax = get(m, c.esp, 0x10)?;
    c.ecx = m.u32(c.eax)?;
    Ok(())
}

/// `0x29ec30`.
fn animation_state(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    cursor(c, m)?;
    c.edx = sx8(get8(m, c.ecx, 0)?);
    c.ecx = get(m, c.esp, 8)?;
    m.set_u32(c.ecx, c.edx)?;
    let value = m.u32(c.eax)?;
    m.set_u32(c.eax, value.wrapping_add(1))?;
    inc_flags(c, value);
    m.ret(c, 0x10)
}

/// `0x29ec50`.
fn aiming_speed(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    cursor(c, m)?;
    let value = sx8(get8(m, c.ecx, 0)?);
    low16(&mut c.edx, value as u16);
    c.ecx = get(m, c.esp, 8)?;
    put16(m, c.ecx, 4, c.edx as u16)?;
    let value = m.u32(c.eax)?;
    m.set_u32(c.eax, value.wrapping_add(1))?;
    inc_flags(c, value);
    m.ret(c, 0x10)
}

/// `0x29ec70`.
fn control_flags(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    cursor(c, m)?;
    c.edx = m.u32(c.ecx)?;
    c.ecx = get(m, c.esp, 8)?;
    put(m, c.ecx, 0x10, c.edx)?;
    advance(c, m, c.eax, 4)?;
    m.ret(c, 0x10)
}

fn weapon(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Step {
    cursor(c, m)?;
    let value = get8(m, c.ecx, 0)?;
    low8(&mut c.edx, value);
    c.ecx = get(m, c.esp, 8)?;
    m.set_u8(at(c.ecx, offset), c.edx as u8)?;
    advance(c, m, c.eax, 2)?;
    m.ret(c, 0x10)
}

/// `0x29ec90`.
fn primary_weapon(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    weapon(c, m, 8)
}

/// `0x29ecb0`.
fn secondary_weapon(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    weapon(c, m, 9)
}

/// `0x29ecd0`: two throttle floats, the third zero.
fn throttle(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    cursor(c, m)?;
    c.edx = get(m, c.esp, 8)?;
    c.xmm[0] = [0; 16];
    push(c, m, c.esi)?;
    c.esi = m.u32(c.ecx)?;
    put(m, c.edx, 0x14, c.esi)?;
    c.ecx = get(m, c.ecx, 4)?;
    put(m, c.edx, 0x18, c.ecx)?;
    put(m, c.edx, 0x1c, 0)?;
    advance(c, m, c.eax, 8)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0x10)
}

// Controller angle deltas.

/// Add the delta at EDX (two bytes or two words) to the angle pair at EAX,
/// wrapping the first into `-1000..=1000`.
fn accumulate(c: &mut CpuAbi, m: &mut Guest, wide: bool) -> Step {
    let delta = if wide {
        get16(m, c.edx, 0)?
    } else {
        sx8(get8(m, c.edx, 0)?) as u16
    };
    low16(&mut c.ecx, delta);
    let sum = get16(m, c.eax, 0)?;
    put16(m, c.eax, 0, sum.wrapping_add(c.ecx as u16))?;
    add16(c, sum, c.ecx as u16);
    c.ecx = logic(c, 0);
    low16(&mut c.ecx, get16(m, c.eax, 0)?);
    let angle = c.ecx as u16 as i16;
    cmp16(c, c.ecx as u16, WRAP as u16);
    let turn = if angle > WRAP as i16 {
        Some(WRAP.wrapping_neg())
    } else {
        cmp16(c, c.ecx as u16, WRAP.wrapping_neg() as u16);
        (angle < -(WRAP as i16)).then_some(WRAP)
    };
    if let Some(turn) = turn {
        c.ecx = add(c, c.ecx, turn);
        put16(m, c.eax, 0, c.ecx as u16)?;
    }
    let delta = if wide {
        get16(m, c.edx, 2)?
    } else {
        sx8(get8(m, c.edx, 1)?) as u16
    };
    low16(&mut c.edx, delta);
    let sum = get16(m, c.eax, 2)?;
    put16(m, c.eax, 2, sum.wrapping_add(c.edx as u16))?;
    add16(c, sum, c.edx as u16);
    m.ret(c, 0)
}

/// `0x29ed00`.
fn add_char(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    accumulate(c, m, false)
}

/// `0x29ed40`.
fn add_short(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    accumulate(c, m, true)
}

/// `0x29ed80`: the unit vector at EAX of the angle pair at ECX.
fn direction(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ecx)?;
    c.edx = sx16(get16(m, c.ecx, 0)?);
    c.ecx = sx16(get16(m, c.ecx, 2)?);
    m.set_u32(c.esp, c.edx)?;
    let pcs = [
        0x29_ed8b, 0x29_ed91, 0x29_ed97, 0x29_ed9a, 0x29_eda0, 0x29_eda2, 0x29_eda4, 0x29_eda6,
        0x29_eda8, 0x29_edaa, 0x29_edac, 0x29_edae, 0x29_edb0, 0x29_edb2, 0x29_edb5, 0x29_edb7,
        0x29_edb9,
    ];
    spherical(c, m, pcs, c.esp, c.ecx, c.eax)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// The two vector difference handlers: `0x29edc0` reads byte deltas,
/// `0x29ef20`, `0x160` bytes on, word deltas. EDI is the angle state (three
/// pairs: facing, aiming, looking), ESI the control, EBP the cursor's
/// address; BL's low bits say which vectors the event carries.
fn vectors(pc: u32, c: &mut CpuAbi, m: &mut Guest, entry: u32) -> Step {
    let wide = entry != 0x29_edc0;
    let (first_type, step, add_delta) = if wide {
        (0xf, 4, ADD_SHORT)
    } else {
        (7, 2, ADD_CHAR)
    };
    let pc_at = |offset: u32| entry + offset;
    let mut label = pc - entry;
    loop {
        match label {
            0 => {
                push(c, m, c.ecx)?;
                c.eax = get(m, c.esp, 0x10)?;
                low8(&mut c.ecx, get8(m, c.eax, 0)?);
                push(c, m, c.ebx)?;
                let kind = (c.ecx as u8) >> 2;
                shifted(c, u32::from(kind), c.ecx >> 1);
                low8(&mut c.ecx, kind);
                low16(&mut c.ebx, kind.into());
                push(c, m, c.ebp)?;
                c.ebp = get(m, c.esp, 0x1c)?;
                c.edx = get(m, c.ebp, 0)?;
                push(c, m, c.esi)?;
                c.esi = get(m, c.esp, 0x18)?;
                push(c, m, c.edi)?;
                c.edi = get(m, c.esp, 0x18)?;
                cmp(c, c.ebx, first_type);
                c.ebx = c.ebx.wrapping_sub(first_type);
                c.eax = c.ebx;
                c.eax = logic(c, c.eax & 1);
                put(m, c.esp, 0x10, c.edx)?;
                put(m, c.esp, 0x24, c.eax)?;
                if c.eax == 0 {
                    label = 0x7a;
                    continue;
                }
                c.eax = c.edi;
                return m.call(c, add_delta, pc_at(0x3a));
            }
            // The facing delta is in: its vector.
            0x3a => {
                c.edx = sx16(get16(m, c.edi, 0)?);
                c.eax = sx16(get16(m, c.edi, 2)?);
                put(m, c.esp, 0x20, c.edx)?;
                let pcs = [
                    0x45, 0x4d, 0x53, 0x57, 0x5d, 0x5f, 0x61, 0x63, 0x65, 0x67, 0x6a, 0x6c, 0x6e,
                    0x70, 0x73, 0x75, 0x77,
                ]
                .map(pc_at);
                spherical(c, m, pcs, at(c.esp, 0x20), c.eax, at(c.esi, 0x28))?;
                label = 0x7a;
            }
            0x7a => {
                c.eax = c.ebx;
                c.eax = logic(c, c.eax & 2);
                put(m, c.esp, 0x20, c.eax)?;
                if c.eax == 0 {
                    label = 0xc1;
                    continue;
                }
                let facing = get16(m, c.esp, 0x24)?;
                cmp16(c, facing, 0);
                if facing != 0 {
                    c.ecx = m.u32(c.edi)?;
                    put(m, c.edi, 4, c.ecx)?;
                    c.edx = at(c.esi, 0x28);
                    c.ecx = m.u32(c.edx)?;
                    c.eax = at(c.esi, 0x34);
                    m.set_u32(c.eax, c.ecx)?;
                    c.ecx = get(m, c.edx, 4)?;
                    c.edx = get(m, c.edx, 8)?;
                    put(m, c.eax, 4, c.ecx)?;
                    put(m, c.eax, 8, c.edx)?;
                    label = 0xc1;
                    continue;
                }
                c.edx = get(m, c.esp, 0x10)?;
                c.eax = at(c.edi, 4);
                return m.call(c, add_delta, pc_at(0xb6));
            }
            0xb6 => {
                c.eax = at(c.esi, 0x34);
                c.ecx = at(c.edi, 4);
                return m.call(c, DIRECTION, pc_at(0xc1));
            }
            0xc1 => {
                logic(c, sx8(c.ebx as u8 & 4));
                if c.ebx & 4 == 0 {
                    label = 0x14b;
                    continue;
                }
                let facing = get16(m, c.esp, 0x24)?;
                cmp16(c, facing, 0);
                if facing != 0 {
                    c.eax = m.u32(c.edi)?;
                    put(m, c.edi, 8, c.eax)?;
                    c.ecx = at(c.esi, 0x28);
                    c.edx = m.u32(c.ecx)?;
                    c.eax = get(m, c.ecx, 4)?;
                    c.ecx = get(m, c.ecx, 8)?;
                    c.esi = add(c, c.esi, 0x40);
                    m.set_u32(c.esi, c.edx)?;
                    put(m, c.esi, 4, c.eax)?;
                    put(m, c.esi, 8, c.ecx)?;
                    label = 0x14b;
                    continue;
                }
                let aiming = get16(m, c.esp, 0x20)?;
                cmp16(c, aiming, 0);
                if aiming != 0 {
                    c.edx = get(m, c.edi, 4)?;
                    put(m, c.edi, 8, c.edx)?;
                    c.eax = at(c.esi, 0x34);
                    c.ecx = m.u32(c.eax)?;
                    c.edx = get(m, c.eax, 4)?;
                    c.eax = get(m, c.eax, 8)?;
                    c.esi = add(c, c.esi, 0x40);
                    m.set_u32(c.esi, c.ecx)?;
                    put(m, c.esi, 4, c.edx)?;
                    put(m, c.esi, 8, c.eax)?;
                    label = 0x14b;
                    continue;
                }
                c.edx = get(m, c.esp, 0x10)?;
                c.edi = add(c, c.edi, 8);
                c.eax = c.edi;
                return m.call(c, add_delta, pc_at(0x141));
            }
            0x141 => {
                c.eax = at(c.esi, 0x40);
                c.ecx = c.edi;
                return m.call(c, DIRECTION, pc_at(0x14b));
            }
            0x14b => {
                c.eax = get(m, c.ebp, 0)?;
                c.edi = pop(c, m)?;
                c.eax = add(c, c.eax, step);
                c.esi = pop(c, m)?;
                put(m, c.ebp, 0, c.eax)?;
                c.ebp = pop(c, m)?;
                c.ebx = pop(c, m)?;
                c.ecx = pop(c, m)?;
                return m.ret(c, 0x10);
            }
            _ => return Err(raised(pc, FaultReason::InvalidBuffer)),
        }
    }
}

/// `0x29edc0`.
fn char_vectors(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    vectors(pc, c, m, 0x29_edc0)
}

/// `0x29ef20`.
fn short_vectors(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    vectors(pc, c, m, 0x29_ef20)
}

// Stream start and walk.

/// `0x29f080`: check the stream, then take the initial facing from it.
fn start_stream(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_f095 {
        c.ecx = m.u32(c.esi)?;
        c.eax = m.u32(c.ecx)?;
        c.edx = get(m, c.esp, 0xc)?;
        m.set_u32(c.edx, c.eax)?;
        c.eax = get(m, c.ecx, 4)?;
        put(m, c.edx, 4, c.eax)?;
        c.ecx = get(m, c.ecx, 8)?;
        put(m, c.edx, 8, c.ecx)?;
        advance(c, m, c.esi, 0xc)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        return m.ret(c, 0x10);
    }
    c.eax = get(m, c.esp, 0x10)?;
    push(c, m, c.ebx)?;
    c.ebx = get(m, c.esp, 0xc)?;
    push(c, m, c.esi)?;
    c.esi = get(m, c.esp, 0x14)?;
    push(c, m, c.eax)?;
    push(c, m, c.esi)?;
    m.call(c, CHECK_STREAM, 0x29_f095)
}

/// `0x29f0c0`: apply every event due, AL whether the stream goes on. EDI is
/// the cursor's address, EBP the elapsed ticks'.
fn apply_stream(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_f13f {
        let ticks = m.u32(c.ebp)?;
        m.set_u32(c.ebp, ticks.wrapping_sub(c.ebx))?;
        cmp(c, ticks, c.ebx);
    } else {
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = get(m, c.esp, 0x14)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = get(m, c.esp, 0x20)?;
    }
    loop {
        c.eax = m.u32(c.edi)?;
        low8(&mut c.edx, m.u8(c.eax)?);
        c.ecx = logic(c, 0);
        low8(&mut c.ecx, c.edx as u8);
        c.ecx = logic(c, c.ecx & 3);
        // The delay's width, and so the header's.
        match m.u32(DELAY_TABLE + c.ecx * 4)? {
            0x29_f0e2 => {
                c.esi = logic(c, 0);
                c.ecx = 1;
            }
            0x29_f0eb => {
                c.esi = 1;
                c.ecx = c.esi;
            }
            0x29_f0f4 => {
                low16(&mut c.esi, get8(m, c.eax, 1)?.into());
                c.ecx = 2;
            }
            0x29_f100 => {
                low16(&mut c.esi, get16(m, c.eax, 1)?);
                c.ecx = 3;
            }
            target => return Ok(TransferAbi::jump(target)),
        }
        c.ebx = c.esi & 0xffff;
        let ticks = m.u32(c.ebp)?;
        cmp(c, ticks, c.ebx);
        if (ticks as i32) < c.ebx as i32 {
            break;
        }
        let kind = c.edx as u8 & 0xfc;
        logic(c, sx8(kind));
        low8(&mut c.edx, kind);
        sub_flags(c, kind.into(), 4, 8);
        if kind == 4 {
            break;
        }
        c.edx = c.ecx & 0xffff;
        c.edx = add(c, c.edx, c.eax);
        m.set_u32(c.edi, c.edx)?;
        let header = u32::from(m.u8(c.eax)?);
        c.ecx = header >> 2;
        shifted(c, c.ecx, header >> 1);
        c.ecx = m.u32(HANDLERS.wrapping_add(c.ecx * 4))?;
        logic(c, c.ecx);
        if c.ecx != 0 {
            c.edx = get(m, c.esp, 0x18)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            c.eax = get(m, c.esp, 0x1c)?;
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            let target = c.ecx;
            return m.call(c, target, 0x29_f13f);
        }
        let ticks = m.u32(c.ebp)?;
        m.set_u32(c.ebp, ticks.wrapping_sub(c.ebx))?;
        cmp(c, ticks, c.ebx);
    }
    // The stream ends at an event of type 1 that is due.
    low8(&mut c.ecx, m.u8(c.eax)?);
    let kind = c.ecx as u8 & 0xfc;
    logic(c, sx8(kind));
    low8(&mut c.ecx, kind);
    sub_flags(c, kind.into(), 4, 8);
    let mut over = false;
    if kind == 4 {
        c.eax = m.u32(c.ebp)?;
        c.edx = c.esi & 0xffff;
        cmp(c, c.eax, c.edx);
        over = c.eax == c.edx;
    }
    finish_stream(c, m, over)
}

/// The walkers' shared epilogue.
fn finish_stream(c: &mut CpuAbi, m: &mut Guest, over: bool) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    if over {
        let al = logic(c, 0) as u8;
        low8(&mut c.eax, al);
    } else {
        low8(&mut c.eax, 1);
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0x10)
}

/// `0x29f3e0`: the format 1 stream has no initial facing.
fn start_stream_v1(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x29_f3f4 {
        c.ebx = pop(c, m)?;
        return m.ret(c, 0x10);
    }
    c.eax = get(m, c.esp, 0x10)?;
    c.ecx = get(m, c.esp, 0xc)?;
    push(c, m, c.ebx)?;
    c.ebx = get(m, c.esp, 0xc)?;
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    m.call(c, CHECK_STREAM, 0x29_f3f4)
}

/// `0x29f400`: format 1's walker. EDI is the cursor's address, EBX the
/// elapsed ticks'.
fn apply_stream_v1(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut applied = pc == 0x29_f43c;
    if !applied {
        push(c, m, c.ebx)?;
        c.ebx = get(m, c.esp, 0x10)?;
        c.ecx = m.u32(c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = get(m, c.esp, 0x20)?;
        c.esi = m.u32(c.edi)?;
        c.eax = get16(m, c.esi, 2)?.into();
        cmp(c, c.ecx, c.eax);
        if (c.ecx as i32) >= c.eax as i32 {
            c.ebp = get(m, c.esp, 0x18)?;
        }
    }
    // The entry test: nothing is due yet.
    let mut due = applied || (c.ecx as i32) >= c.eax as i32;
    let mut end = false;
    while due {
        if !applied {
            low16(&mut c.eax, get16(m, c.esi, 0)?);
            cmp16(c, c.eax as u16, 1);
            if c.eax as u16 == 1 {
                end = true;
                break;
            }
            c.ecx = sx16(c.eax as u16);
            c.eax = m.u32(HANDLERS_V1.wrapping_add(c.ecx.wrapping_mul(4)))?;
            logic(c, c.eax);
            if c.eax != 0 {
                push(c, m, c.edi)?;
                push(c, m, c.esi)?;
                push(c, m, c.ebp)?;
                let target = c.eax;
                return m.call(c, target, 0x29_f43c);
            }
            c.edx = at(c.esi, 4);
            m.set_u32(c.edi, c.edx)?;
        }
        applied = false;
        c.eax = get16(m, c.esi, 2)?.into();
        let ticks = m.u32(c.ebx)?;
        m.set_u32(c.ebx, ticks.wrapping_sub(c.eax))?;
        cmp(c, ticks, c.eax);
        c.esi = m.u32(c.edi)?;
        c.ecx = get16(m, c.esi, 2)?.into();
        let ticks = m.u32(c.ebx)?;
        cmp(c, ticks, c.ecx);
        due = ticks as i32 >= c.ecx as i32;
    }
    if !end {
        let kind = get16(m, c.esi, 0)?;
        cmp16(c, kind, 1);
        end = kind == 1;
    }
    let mut over = false;
    if end {
        c.edx = get16(m, c.esi, 2)?.into();
        let ticks = m.u32(c.ebx)?;
        cmp(c, ticks, c.edx);
        over = ticks == c.edx;
    }
    finish_stream(c, m, over)
}

// Format 1 event handlers: `(control, event, cursor)`, the value in the
// event.

/// EAX the event.
fn event(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.eax = get(m, c.esp, 8)?;
    Ok(())
}

/// EDX the control, EAX the cursor's address.
fn control(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.edx = get(m, c.esp, 4)?;
    c.eax = get(m, c.esp, 0xc)?;
    Ok(())
}

/// Step over the event and return.
fn consume(c: &mut CpuAbi, m: &mut Guest, size: u32) -> Step {
    advance(c, m, c.eax, size)?;
    m.ret(c, 0xc)
}

/// `0x29f180`.
fn animation_state_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    event(c, m)?;
    c.ecx = sx8(get8(m, c.eax, 4)?);
    control(c, m)?;
    m.set_u32(c.edx, c.ecx)?;
    consume(c, m, 6)
}

/// `0x29f1a0`.
fn aiming_speed_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    event(c, m)?;
    let value = sx8(get8(m, c.eax, 4)?);
    low16(&mut c.ecx, value as u16);
    control(c, m)?;
    put16(m, c.edx, 4, c.ecx as u16)?;
    consume(c, m, 6)
}

/// `0x29f1c0`.
fn control_flags_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    event(c, m)?;
    c.ecx = get16(m, c.eax, 4)?.into();
    control(c, m)?;
    put(m, c.edx, 0x10, c.ecx)?;
    consume(c, m, 6)
}

fn weapon_v1(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Step {
    event(c, m)?;
    let value = get8(m, c.eax, 4)?;
    low8(&mut c.ecx, value);
    control(c, m)?;
    m.set_u8(at(c.edx, offset), c.ecx as u8)?;
    consume(c, m, 6)
}

/// `0x29f1e0`.
fn primary_weapon_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    weapon_v1(c, m, 8)
}

/// `0x29f200`.
fn secondary_weapon_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    weapon_v1(c, m, 9)
}

/// `0x29f220`.
fn throttle_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 8)?;
    c.edx = get(m, c.ecx, 4)?;
    c.eax = get(m, c.esp, 4)?;
    c.xmm[0] = [0; 16];
    put(m, c.eax, 0x14, c.edx)?;
    c.ecx = get(m, c.ecx, 8)?;
    put(m, c.eax, 0x18, c.ecx)?;
    put(m, c.eax, 0x1c, 0)?;
    c.eax = get(m, c.esp, 0xc)?;
    consume(c, m, 0xc)
}

/// One vector of the event to the control at `offset`.
fn vector_v1(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Step {
    event(c, m)?;
    c.ecx = get(m, c.esp, 4)?;
    c.eax = at(c.eax, 4);
    c.edx = m.u32(c.eax)?;
    c.ecx = at(c.ecx, offset);
    m.set_u32(c.ecx, c.edx)?;
    c.edx = get(m, c.eax, 4)?;
    put(m, c.ecx, 4, c.edx)?;
    c.eax = get(m, c.eax, 8)?;
    put(m, c.ecx, 8, c.eax)?;
    c.eax = get(m, c.esp, 0xc)?;
    consume(c, m, 0x10)
}

/// `0x29f250`.
fn facing_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    vector_v1(c, m, 0x28)
}

/// `0x29f280`.
fn aiming_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    vector_v1(c, m, 0x34)
}

/// `0x29f2b0`.
fn looking_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    vector_v1(c, m, 0x40)
}

/// `0x29f2e0`: the vector of a yaw and pitch in radians, to the vectors the
/// event's type names.
fn angles_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.esp, 0xc);
    c.esp = c.esp.wrapping_sub(0xc);
    c.eax = get(m, c.esp, 0x14)?;
    let kind = get16(m, c.eax, 0)?;
    cmp16(c, kind, 0x15);
    x87(c, m, 0x29_f2eb, Some(at(c.eax, 8)))?;
    x87(c, m, 0x29_f2ee, None)?;
    c.ecx = get(m, c.esp, 0x10)?;
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    x87(c, m, 0x29_f2f7, Some(at(c.eax, 4)))?;
    x87(c, m, 0x29_f2fa, None)?;
    x87(c, m, 0x29_f2fc, None)?;
    x87(c, m, 0x29_f2fe, Some(at(c.esp, 0xc)))?;
    c.esi = get(m, c.esp, 0xc)?;
    x87(c, m, 0x29_f306, Some(at(c.eax, 4)))?;
    x87(c, m, 0x29_f309, None)?;
    x87(c, m, 0x29_f30b, None)?;
    x87(c, m, 0x29_f30d, Some(at(c.esp, 0x10)))?;
    c.edx = get(m, c.esp, 0x10)?;
    x87(c, m, 0x29_f315, None)?;
    x87(c, m, 0x29_f317, Some(at(c.eax, 8)))?;
    x87(c, m, 0x29_f31a, None)?;
    x87(c, m, 0x29_f31c, Some(at(c.esp, 0x14)))?;
    c.edi = get(m, c.esp, 0x14)?;
    let vector = |c: &CpuAbi, m: &mut Guest, to: u32| -> Fault {
        m.set_u32(to, c.esi)?;
        put(m, to, 4, c.edx)?;
        put(m, to, 8, c.edi)
    };
    // The flags of the type's test reach these branches.
    if kind != 0x15 {
        c.ebx = at(c.ecx, 0x28);
        vector(c, m, c.ebx)?;
    }
    let kind = get16(m, c.eax, 0)?;
    cmp16(c, kind, 0x14);
    if kind != 0x14 {
        c.ebx = at(c.ecx, 0x34);
        vector(c, m, c.ebx)?;
    }
    let kind = get16(m, c.eax, 0)?;
    cmp16(c, kind, 0x13);
    c.eax = get(m, c.esp, 0x24)?;
    if kind != 0x13 {
        c.ecx = add(c, c.ecx, 0x40);
        vector(c, m, c.ecx)?;
    }
    c.ecx = m.u32(c.eax)?;
    c.edi = pop(c, m)?;
    c.ecx = add(c, c.ecx, 0xc);
    c.esi = pop(c, m)?;
    m.set_u32(c.eax, c.ecx)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 0xc)
}

/// `0x29f370`: one vector to the control's vectors the event's type names.
fn vectors_v1(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    event(c, m)?;
    let kind = get16(m, c.eax, 0)?;
    cmp16(c, kind, 0xe);
    c.ecx = get(m, c.esp, 4)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    let copy = |c: &mut CpuAbi, m: &mut Guest, offset: u32| -> Fault {
        c.edx = at(c.eax, 4);
        c.edi = m.u32(c.edx)?;
        c.esi = at(c.ecx, offset);
        m.set_u32(c.esi, c.edi)?;
        c.edi = get(m, c.edx, 4)?;
        put(m, c.esi, 4, c.edi)?;
        c.edx = get(m, c.edx, 8)?;
        put(m, c.esi, 8, c.edx)
    };
    if kind != 0xe {
        copy(c, m, 0x28)?;
    }
    let kind = get16(m, c.eax, 0)?;
    cmp16(c, kind, 0xd);
    if kind != 0xd {
        copy(c, m, 0x34)?;
    }
    let kind = get16(m, c.eax, 0)?;
    cmp16(c, kind, 0xc);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    if kind != 0xc {
        c.eax = add(c, c.eax, 4);
        c.edx = m.u32(c.eax)?;
        c.ecx = add(c, c.ecx, 0x40);
        m.set_u32(c.ecx, c.edx)?;
        c.edx = get(m, c.eax, 4)?;
        put(m, c.ecx, 4, c.edx)?;
        c.eax = get(m, c.eax, 8)?;
        put(m, c.ecx, 8, c.eax)?;
    }
    c.eax = get(m, c.esp, 0xc)?;
    consume(c, m, 0x10)
}

// The flying camera.

/// A static initializer: `out = in * scale`, with `out` eight bytes on.
fn camera_scale(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let from = match pc {
        0x37_6370 => 0x52_34cc,
        0x37_64a0 => 0x52_5908,
        0x37_6590 => 0x52_5924,
        0x37_6670 => 0x52_5940,
        0x37_66f0 => 0x52_5950,
        0x37_6960 => 0x52_59a4,
        0x37_6fd0 => 0x54_76e4,
        0x37_7190 => 0x54_d548,
        0x37_7630 => 0x54_e844,
        0x37_8760 => 0x55_e5dc,
        _ => return Err(raised(pc, FaultReason::InvalidBuffer)),
    };
    c.xmm[0] = u128::from(m.u32(from)?).to_le_bytes();
    let scale = m.u32(SCALE)?;
    let value = u128::from_le_bytes(c.xmm[0]);
    let product = ir::interp::sse_op(&mut c.mxcsr, SseOp::MulSs, &[value, scale.into()])
        .map_err(|_| raised(pc + 8, FaultReason::InvalidOperation))?;
    c.xmm[0] = product.to_le_bytes();
    let [a, b, d, e, ..] = c.xmm[0];
    m.write(from + 8, [a, b, d, e])?;
    m.ret(c, 0)
}

/// `0x376bf0`: reset the camera's state.
fn camera_reset(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0x37_6bfb {
        push(c, m, c.edi)?;
        c.edi = 0x54_6a8c;
        return m.call(c, RESET_CAMERA, 0x37_6bfb);
    }
    c.eax = logic(c, 0);
    for offset in (0..0x1c).step_by(4) {
        m.set_u32(0x54_760c + offset, c.eax)?;
    }
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The direct callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown recorded animation method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate recorded animation method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected recorded animation method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            execute(method, method.entry, cpu, ctx)
        });
        if !method.resumes.is_empty() {
            dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
                execute(method, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
