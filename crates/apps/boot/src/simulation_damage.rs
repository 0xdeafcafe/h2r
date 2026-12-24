//! Simulation damage events and the breakable surface entity, with three of
//! the vector checks the object entities use, as native Rust. Registers,
//! flags, the guest stack and memory are left as the original leaves them;
//! the bitstream, tag and object callees stay lifted.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::GuestException;
use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:simulation-damage";
pub(crate) const NAME: &str = "Simulation damage";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e_0300;
const SCENARIO: u32 = 0x4e_0350;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e_3b44;
const PLAYERS: u32 = 0x4e_8c24;
/// The object each of the eight breakable surface entities follows.
const SURFACES: u32 = 0x4e_ca60;
/// Per surface entity, 32 handle pairs.
const SURFACE_HANDLES: u32 = 0x4e_ca80;
const SIMULATION: u32 = 0x4e_d280;
const EFFECTS: u32 = 0x4c_ef68;
const TAG_JPT: u32 = 0x6a70_7421;
const RANGE_ERROR: u32 = 0x45_3e78;

/// Each retained callee with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 28] = [
    (0x08_6d20, 8),
    (0x08_6e40, 8),
    (0x0a_0190, 0),
    (0x0a_0200, 4),
    (0x0a_58d0, 0),
    (0x0a_a4d0, 0x14),
    (0x0a_a8e0, 4),
    (0x0a_bac0, 0xc),
    (0x0b_56e0, 0),
    (0x0b_5760, 0),
    (0x0b_66f0, 0),
    (0x0b_9dd0, 0),
    (0x0d_6a70, 0),
    (0x0d_9640, 4),
    (0x0d_b760, 8),
    (0x0e_4a20, 8),
    (0x11_c9c0, 0),
    (0x12_2c10, 0),
    (0x18_3fc0, 0),
    (0x18_4000, 0),
    (0x18_4440, 0x10),
    (0x19_4bc0, 4),
    (0x19_55d0, 4),
    (0x19_5720, 4),
    (0x19_57d0, 0),
    (0x19_5820, 8),
    (0x19_59c0, 4),
    (0x24_f6b0, 0),
];

type Step = Result<TransferAbi, Trap>;

#[derive(Debug)]
enum Trap {
    Memory(GuestFault),
    Exception(u32, GuestException),
    Unmodelled(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

/// Release the memory guard before recording the fault and its backtrace.
fn execute(
    site: &Site,
    pc: u32,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
) -> Result<TransferAbi, GuestFault> {
    let result = (site.run)(pc, cpu, &mut ctx.memory());
    match result {
        Ok(transfer) => Ok(transfer),
        Err(Trap::Memory(fault)) => Err(fault),
        Err(Trap::Exception(pc, exception)) => {
            cpu.eip = pc;
            Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
                pc,
                saved_eip: pc,
                exception,
                backtrace: ctx.backtrace(pc),
            })))
        }
        Err(Trap::Unmodelled(pc)) => {
            cpu.eip = pc;
            Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })))
        }
    }
}
/// One body, entered at its entry or at one of its resumes.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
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
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x09_bef0, 54, 0xc200_ea7b_b180_810c, describe_aftermath, &[0x09_bf06, 0x09_bf1e]),
    site(0x09_bf30, 1049, 0xaa80_0301_20ba_32e3, encode_aftermath, &[
        0x09_bf50, 0x09_bf70, 0x09_bf7e, 0x09_bfcb, 0x09_bff7, 0x09_c019, 0x09_c255, 0x09_c27b,
        0x09_c29b, 0x09_c2a9, 0x09_c2cf, 0x09_c2dd, 0x09_c2fb, 0x09_c309, 0x09_c32e, 0x09_c33c,
    ]),
    site(0x09_c350, 696, 0x8335_9b92_6bd8_58ad, decode_aftermath, &[
        0x09_c361, 0x09_c3a5, 0x09_c3b6, 0x09_c3c4, 0x09_c3ce, 0x09_c3ef, 0x09_c440, 0x09_c483,
        0x09_c49a, 0x09_c4b1, 0x09_c4c8, 0x09_c4df, 0x09_c4f6, 0x09_c50d, 0x09_c528, 0x09_c545,
        0x09_c590, 0x09_c5db, 0x09_c5e7, 0x09_c5f3, 0x09_c5fd,
    ]),
    site(0x09_c610, 429, 0x3633_ec55_d700_cbfc, apply_aftermath, &[
        0x09_c623, 0x09_c631, 0x09_c69c, 0x09_c756, 0x09_c769, 0x09_c773, 0x09_c7a6,
    ]),
    site(0x09_c7f0, 54, 0xb5db_43fe_e934_e899, describe_section, &[0x09_c806, 0x09_c81e]),
    site(0x09_c830, 169, 0x7d8d_1a18_e626_2a60, encode_section, &[
        0x09_c85f, 0x09_c874, 0x09_c892, 0x09_c8a0, 0x09_c8be, 0x09_c8cc,
    ]),
    site(0x09_c8e0, 46, 0x3ca1_31b3_48ef_d0f0, decode_section, &[0x09_c8ed, 0x09_c8fa, 0x09_c904]),
    site(0x09_c910, 297, 0x3694_009b_74c2_0619, apply_section, &[0x09_c923, 0x09_ca1f]),
    site(0x09_ca70, 28, 0xd3c7_2222_8632_5b3a, describe_breakable, &[0x09_ca84]),
    site(0x09_ca90, 304, 0x90b9_ff70_0ba7_9282, encode_breakable, &[
        0x09_cac5, 0x09_cada, 0x09_caff, 0x09_cb0d, 0x09_cb32, 0x09_cb40, 0x09_cb4c, 0x09_cb9a,
        0x09_cbaa, 0x09_cbb3,
    ]),
    site(0x09_cbc0, 212, 0x8d8e_d4e2_e533_4441, decode_breakable, &[
        0x09_cbce, 0x09_cbdc, 0x09_cbe7, 0x09_cbf8, 0x09_cbfd, 0x09_cc0b, 0x09_cc15, 0x09_cc3d,
        0x09_cc47,
    ]),
    site(0x09_cca0, 199, 0xe926_4695_87df_9e64, apply_breakable, &[0x09_ccbf, 0x09_cd5c]),
    site(0x09_cdb0, 105, 0x9d2e_5409_3f7c_8ab6, describe_creation, &[0x09_cdee, 0x09_ce10]),
    site(0x09_ce30, 89, 0xb793_ae6c_0cdf_ba73, describe_update, &[0x09_ce5d, 0x09_ce7e]),
    site(0x09_ce90, 18, 0x468d_8dd5_bf8b_0e7c, encode_creation, &[0x09_ce9f]),
    site(0x09_ceb0, 48, 0x7bdd_f88d_af44_fcf1, decode_creation, &[0x09_cec2]),
    site(0x09_cef0, 166, 0xe4ae_6686_ccc4_bd1d, encode_update, &[0x09_cf64, 0x09_cf75, 0x09_cf7e]),
    site(0x09_cfa0, 43, 0x3df9_2452_483d_ee83, decode_update, &[0x09_cfaa, 0x09_cfbd]),
    site(0x09_cfd0, 18, 0xc1dc_fb6f_0f22_36d3, creation_data, &[]),
    site(0x09_cff0, 15, 0x84ad_c398_00da_f13c, baseline_data, &[]),
    site(0x09_d000, 156, 0xf1bc_ccc0_03ab_d93f, updated_data, &[0x09_d054]),
    site(0x09_d0a0, 54, 0xfacd_4a89_9123_55d0, rotate_indices, &[]),
    site(0x09_d0e0, 48, 0xa7c7_30b6_64c6_3f19, create_entity, &[0x09_d109]),
    site(0x09_d110, 150, 0x7fd1_5ef6_cb55_4074, update_entity, &[0x09_d165, 0x09_d17b]),
    site(0x09_d1b0, 16, 0xcca9_bc44_4a0e_072a, delete_entity, &[]),
    site(0x09_d1c0, 53, 0x67b2_88cb_4c47_a56d, promote_entity, &[]),
    site(0x0a_51e0, 9, 0x4fa3_5f1b_2c03_5cd7, constant_priority, &[]),
    site(0x0a_74c0, 168, 0x8d48_9736_3617_0ed3, valid_axes, &[0x0a_7526, 0x0a_7555]),
    site(0x0a_7570, 90, 0xb231_ead7_d1e5_e966, finite_vector, &[]),
    site(0x0a_75d0, 105, 0x3344_0a65_55c9_0952, limit_vector, &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

// The invalid creation path falls through to a separately owned RET 0xc.
const CREATION_FAILURE: u32 = 0x09_cee0;

/// The direct callees the lift must keep. Virtual calls take their targets
/// from guest memory.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES
        .iter()
        .map(|&(target, _)| target)
        .chain([CREATION_FAILURE])
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown simulation damage method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate simulation damage method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected simulation damage method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            execute(site, entry, cpu, ctx)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                execute(site, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// Instructions.

fn logic(cpu: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(cpu, v);
    v
}

/// The flags of an 8-bit `test`, `and`, `or` or `xor` result.
fn logic8(cpu: &mut CpuAbi, v: u8) {
    logic_flags(cpu, v as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `inc` and `dec` leave CF as it was.
fn keeping_carry(cpu: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    op(cpu);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

#[derive(Clone, Copy)]
enum Shift {
    Left,
    Right,
    Arithmetic,
}

/// A 32-bit shift: a zero count leaves the flags, OF is defined only for a
/// count of one, AF never.
fn shift(cpu: &mut CpuAbi, kind: Shift, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let (result, carry, overflow) = match kind {
        Shift::Left => {
            let result = a << count;
            let carry = (a >> (32 - count)) & 1;
            (result, carry, (result >> 31) ^ carry)
        }
        Shift::Right => (a >> count, (a >> (count - 1)) & 1, a >> 31),
        Shift::Arithmetic => (((a as i32) >> count) as u32, (a >> (count - 1)) & 1, 0),
    };
    logic_flags(cpu, result);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= overflow << 11;
    } else {
        cpu.eflags_defined &= !(1 << 11);
    }
    result
}

/// `imul r, imm`: CF and OF say whether the signed product was cut; the
/// other status flags are undefined.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = cpu.eflags & !0x8d5 | u32::from(cut) * 0x801;
    cpu.eflags_defined = cpu.eflags_defined & !0x8d5 | 0x801;
    product as u32
}

fn set_low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

fn set_low_word(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

fn word(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

fn set_word(mem: &mut Guest, addr: u32, v: u16) -> Result<(), GuestFault> {
    mem.write(addr, v.to_le_bytes())
}

/// `add esp, bytes`.
fn release(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = add(cpu, cpu.esp, bytes);
}

/// `sub esp, bytes`.
fn reserve(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = sub(cpu, cpu.esp, bytes);
}

/// `rep stosd` commits EDI and ECX after each completed write.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 == 0 { 4 } else { -4 };
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add_signed(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

fn unsupported(addr: u32) -> GuestFault {
    GuestFault {
        addr,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    }
}

// SSE.

/// `movss xmm, m32`.
fn load(cpu: &mut CpuAbi, mem: &Guest, register: usize, addr: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(addr)?).to_le_bytes();
    Ok(())
}

/// `movss m32, xmm`.
fn store(cpu: &CpuAbi, mem: &mut Guest, addr: u32, register: usize) -> Result<(), GuestFault> {
    let x = cpu.xmm[register];
    mem.write(addr, [x[0], x[1], x[2], x[3]])
}

fn low(cpu: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[register]) as u32
}

fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Result<(), Trap> {
    let args = [u128::from_le_bytes(cpu.xmm[register]), source.into()];
    let result = ir::interp::sse_op(&mut cpu.mxcsr, op, &args)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
    cpu.xmm[register] = result.to_le_bytes();
    Ok(())
}

fn comiss(cpu: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Result<(), Trap> {
    let args = [u128::from(low(cpu, register)), source.into()];
    let flags = ir::interp::sse_op(&mut cpu.mxcsr, SseOp::Comiss, &args)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))? as u32;
    cpu.eflags = cpu.eflags & !0x8d5 | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(())
}

// x87.

/// Guest operands of one x87 instruction, keeping the access fault.
struct Operands<'a>(&'a mut Guest, Option<GuestFault>);

impl recomp::x87::Mem for Operands<'_> {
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

/// The retail x87 instruction `bytes` at `pc`, its memory operand at
/// `operand`, with its last-instruction record.
fn x87(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    bytes: &[u8],
    operand: Option<u32>,
) -> Result<(), Trap> {
    if cpu.x87.status & 0x80 != 0 {
        return Err(Trap::Exception(
            pc,
            GuestException::FpError {
                status: cpu.x87.status,
            },
        ));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut state = lifted::cpu::to_interp(cpu);
    let mut io = Operands(mem, None);
    if recomp::x87::exec(&mut state, &mut io, &ins).is_err() {
        return Err(io.1.map_or(Trap::Unmodelled(pc), Trap::Memory));
    }
    let done = lifted::cpu::from_interp(&state);
    cpu.x87 = done.x87;
    cpu.eflags = done.eflags;
    cpu.eflags_defined = done.eflags_defined;
    cpu.x87.instruction_pointer = pc;
    cpu.x87.instruction_selector = GUEST_CS;
    cpu.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        cpu.x87.data_pointer = address;
        cpu.x87.data_selector = GUEST_DS;
    }
    Ok(())
}

// Shared tails.

/// Report `value` as out of range of `limit`, the message buffer at
/// `[esp + buffer]` once the three arguments are pushed.
fn report(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    limit: u32,
    value: u32,
    buffer: u32,
    resume: u32,
) -> Step {
    push(cpu, mem, limit)?;
    push(cpu, mem, value)?;
    push(cpu, mem, RANGE_ERROR)?;
    cpu.esi = cpu.esp.wrapping_add(buffer);
    mem.set_u8(cpu.esi, 0)?;
    Ok(mem.call(cpu, 0x0b_66f0, resume)?)
}

/// Sets the bit at position `ecx` of the stream at `stream`.
fn set_stream_bit(cpu: &mut CpuAbi, mem: &mut Guest, stream: u32) -> Result<(), GuestFault> {
    cpu.eax = cpu.ecx;
    cpu.edx = ((cpu.eax as i32) >> 31) as u32 & 7;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(stream)?;
    cpu.eax = ((cpu.eax as i32) >> 3) as u32;
    cpu.ecx = logic(cpu, cpu.ecx & 0x8000_0007);
    cpu.esi = cpu.eax.wrapping_add(cpu.edx);
    if (cpu.ecx as i32) < 0 {
        cpu.ecx = inc(cpu, cpu.ecx.wrapping_sub(1) | !7);
    }
    // SHL AL, CL masks the count to five bits even for a byte. A
    // negative remainder gives a count above seven and clears AL.
    let count = cpu.ecx & 31;
    let bit = (1u32 << count) as u8;
    if count != 0 {
        logic8(cpu, bit);
        if count > 1 {
            cpu.eflags_defined &= !0x800;
        }
        if count >= 8 {
            cpu.eflags_defined &= !1;
        }
    }
    set_low(&mut cpu.eax, bit);
    let byte = mem.u8(cpu.esi)? | bit;
    mem.set_u8(cpu.esi, byte)?;
    logic8(cpu, byte);
    Ok(())
}

/// EAX the scenario name index, ECX the scenario: the element it names, when
/// the index is one of the block's or -1 of an empty one.
fn named_element(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<u32>, GuestFault> {
    logic(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        return Ok(None);
    }
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x3d8))?;
    logic(cpu, cpu.edx);
    if cpu.edx as i32 <= 0 {
        return Ok(None);
    }
    logic(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        cpu.edx = logic(cpu, 0);
    } else {
        cpu.edx = dec(cpu, cpu.edx);
        cmp(cpu, cpu.eax, cpu.edx);
    }
    if (cpu.eax as i32) < 0 || cpu.eax as i32 > cpu.edx as i32 {
        cmp(cpu, cpu.edx, cpu.eax);
        if cpu.edx != cpu.eax {
            return Ok(None);
        }
    }
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x3dc))?;
    mem.u32(cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4)))
        .map(Some)
}

/// `xor bl, bl` leaves the rest of EBX.
fn clear_bl(cpu: &mut CpuAbi) {
    set_low(&mut cpu.ebx, 0);
    logic8(cpu, 0);
}

/// `mov al, 1; ret bytes`.
fn succeed(cpu: &mut CpuAbi, mem: &Guest, bytes: u32) -> Step {
    set_low(&mut cpu.eax, 1);
    Ok(mem.ret(cpu, bytes)?)
}

// Damage aftermath.

/// Asks the event for a number through its virtual method `+0x1c`, then
/// formats it.
fn describe(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, format: u32) -> Step {
    if pc == entry {
        cpu.edx = mem.u32(cpu.esp.wrapping_add(0xc))?;
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.edx)?;
        for _ in 0..2 {
            cpu.edx = mem.u32(cpu.esp.wrapping_add(0x14))?;
            push(cpu, mem, cpu.edx)?;
        }
        let method = mem.u32(cpu.eax.wrapping_add(0x1c))?;
        return Ok(mem.call(cpu, method, entry + 0x16)?);
    }
    if pc == entry + 0x16 {
        cpu.edi = mem.u32(cpu.esp.wrapping_add(0x18))?;
        cpu.esi = mem.u32(cpu.esp.wrapping_add(0x1c))?;
        reserve(cpu, 8);
        x87(cpu, mem, entry + 0x21, &[0xdd, 0x1c, 0x24], Some(cpu.esp))?;
        push(cpu, mem, format)?;
        return Ok(mem.call(cpu, 0x11_c9c0, entry + 0x2e)?);
    }
    release(cpu, 0xc);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0x14)?)
}

fn describe_aftermath(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    describe(pc, cpu, mem, 0x09_bef0, 0x45_19c0)
}

fn describe_section(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    describe(pc, cpu, mem, 0x09_c7f0, 0x45_197c)
}

/// Scales the float at `[ebx + field]` in `register`, rounds it through the
/// x87 and writes `bits` bits of it to the stream in EDI.
#[allow(clippy::too_many_arguments)]
fn put_rounded(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    (spill, rounded): (u8, u8),
    pcs: (u32, u32),
    register: usize,
    bits: u32,
    resume: u32,
) -> Step {
    let at = |offset: u8| cpu.esp.wrapping_add(offset.into());
    let (spill_at, rounded_at) = (at(spill), at(rounded));
    store(cpu, mem, spill_at, register)?;
    x87(cpu, mem, pcs.0, &[0xd9, 0x44, 0x24, spill], Some(spill_at))?;
    x87(
        cpu,
        mem,
        pcs.1,
        &[0xdb, 0x5c, 0x24, rounded],
        Some(rounded_at),
    )?;
    cpu.edx = mem.u32(rounded_at)?;
    push(cpu, mem, bits)?;
    // Only the first field in each pair reloads EAX after the push.
    if matches!(resume, 0x09_bff7 | 0x09_c255) {
        cpu.eax = cpu.edi;
    }
    Ok(mem.call(cpu, 0x19_5720, resume)?)
}

/// Writes the value in `edx`, `bits` wide, to the stream in EDI.
fn put(cpu: &mut CpuAbi, mem: &mut Guest, bits: u32, resume: u32) -> Step {
    push(cpu, mem, bits)?;
    cpu.eax = cpu.edi;
    Ok(mem.call(cpu, 0x19_5720, resume)?)
}

/// One checked field of [`encode_aftermath`]: report it when it doesn't fit
/// and write it otherwise.
fn checked(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    value: u32,
    limit: u32,
    bits: u32,
    (reported, written): (u32, u32),
) -> Step {
    cmp(cpu, value, limit);
    if value >= limit {
        return report(cpu, mem, limit, value, 0x24, reported);
    }
    cpu.edx = value;
    put(cpu, mem, bits, written)
}

/// The bytes left in the stream, then one flag bit when there is room and
/// `set` answers true.
fn put_flag(cpu: &mut CpuAbi, mem: &mut Guest, shift_count: u32) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x10))?;
    cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.edx = shift(cpu, Shift::Left, cpu.edx, 3);
    cpu.ecx = cpu.eax;
    cpu.edx = sub(cpu, cpu.edx, cpu.ecx);
    cmp(cpu, cpu.edx, 1);
    let room = cpu.edx as i32 >= 1;
    mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.eax)?;
    if room {
        flag_bit(cpu, mem, shift_count)?;
    }
    Ok(())
}

fn flag_bit(cpu: &mut CpuAbi, mem: &mut Guest, shift_count: u32) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x20))?;
    cpu.eax = shift(cpu, Shift::Right, cpu.eax, shift_count);
    logic8(cpu, cpu.eax as u8 & 1);
    if cpu.eax & 1 != 0 {
        set_stream_bit(cpu, mem, cpu.edi)?;
    }
    Ok(())
}

/// `movsx ebp, word [ebx + offset]; inc ebp`.
fn index_field(cpu: &mut CpuAbi, mem: &Guest, offset: u32) -> Result<(), GuestFault> {
    cpu.ebp = word(mem, cpu.ebx.wrapping_add(offset))? as i16 as u32;
    cpu.ebp = inc(cpu, cpu.ebp);
    Ok(())
}

/// Writes `[ebx + field] * [scale]` to XMM `register`.
fn scaled(
    cpu: &mut CpuAbi,
    pc: u32,
    mem: &Guest,
    register: usize,
    field: u32,
    scale: u32,
) -> Result<(), Trap> {
    load(cpu, mem, register, cpu.ebx.wrapping_add(field))?;
    sse(cpu, pc, SseOp::MulSs, register, mem.u32(scale)?)
}

fn encode_aftermath(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_bf30 => {
            reserve(cpu, 0x108);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x114))?;
            cpu.ecx = mem.u32(cpu.ebx)?;
            for value in [cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x124))?;
            push(cpu, mem, cpu.edi)?;
            Ok(mem.call(cpu, 0x0a_a8e0, 0x09_bf50)?)
        }
        0x09_bf50 | 0x09_bf70 => {
            if pc == 0x09_bf50 {
                index_field(cpu, mem, 8)?;
                cmp(cpu, cpu.ebp, 0x20);
                if cpu.ebp >= 0x20 {
                    return report(cpu, mem, 0x20, cpu.ebp, 0x24, 0x09_bf70);
                }
            } else {
                release(cpu, 0xc);
            }
            cpu.edx = cpu.ebp;
            put(cpu, mem, 5, 0x09_bf7e)
        }
        0x09_bf7e => {
            cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x10))?;
            cpu.eax = shift(cpu, Shift::Left, cpu.eax, 3);
            cpu.eax = sub(cpu, cpu.eax, cpu.ecx);
            cmp(cpu, cpu.eax, 1);
            if cpu.eax as i32 >= 1 {
                let present = mem.u8(cpu.ebx.wrapping_add(0xa))?;
                set_low(&mut cpu.eax, present);
                logic8(cpu, present);
                if present != 0 {
                    set_stream_bit(cpu, mem, cpu.edi)?;
                }
            }
            let cursor = mem.u32(cpu.edi.wrapping_add(0x10))?;
            mem.set_u32(cpu.edi.wrapping_add(0x10), cursor.wrapping_add(1))?;
            inc(cpu, cursor);
            let present = mem.u8(cpu.ebx.wrapping_add(0xa))?;
            set_low(&mut cpu.eax, present);
            logic8(cpu, present);
            if present != 0 {
                cpu.ecx = cpu.ebx.wrapping_add(0xc);
                push(cpu, mem, cpu.edi)?;
                return Ok(mem.call(cpu, 0x19_4bc0, 0x09_bfcb)?);
            }
            encode_aftermath(0x09_bfcb, cpu, mem)
        }
        0x09_bfcb => {
            load(cpu, mem, 1, cpu.ebx.wrapping_add(0x18))?;
            load(cpu, mem, 0, 0x45_e0d0)?;
            sse(cpu, 0x09_bfd8, SseOp::MulSs, 1, low(cpu, 0))?;
            put_rounded(
                cpu,
                mem,
                (0x14, 0x10),
                (0x09_bfe2, 0x09_bfe6),
                1,
                5,
                0x09_bff7,
            )
        }
        0x09_bff7 => {
            load(cpu, mem, 1, cpu.ebx.wrapping_add(0x1c))?;
            sse(cpu, 0x09_bffc, SseOp::MulSs, 1, low(cpu, 0))?;
            put_rounded(
                cpu,
                mem,
                (0x10, 0x14),
                (0x09_c006, 0x09_c00a),
                1,
                5,
                0x09_c019,
            )
        }
        0x09_c019 => {
            cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x10))?;
            cpu.edx = shift(cpu, Shift::Left, cpu.edx, 3);
            cpu.edx = sub(cpu, cpu.edx, cpu.ecx);
            cmp(cpu, cpu.edx, 1);
            if cpu.edx as i32 >= 1 {
                flag_bit(cpu, mem, 1)?;
            }
            for count in [2, 3, 4, 5, 6, 9, 7] {
                put_flag(cpu, mem, count)?;
            }
            let cursor = mem.u32(cpu.edi.wrapping_add(0x10))?;
            mem.set_u32(cpu.edi.wrapping_add(0x10), cursor.wrapping_add(1))?;
            inc(cpu, cursor);
            scaled(cpu, 0x09_c232, mem, 0, 0x28, 0x45_e0cc)?;
            put_rounded(
                cpu,
                mem,
                (0x10, 0x14),
                (0x09_c240, 0x09_c244),
                0,
                7,
                0x09_c255,
            )
        }
        0x09_c255 => {
            scaled(cpu, 0x09_c25a, mem, 0, 0x24, 0x45_e0c8)?;
            put_rounded(
                cpu,
                mem,
                (0x10, 0x14),
                (0x09_c268, 0x09_c26c),
                0,
                6,
                0x09_c27b,
            )
        }
        0x09_c27b => {
            index_field(cpu, mem, 0x2c)?;
            checked(cpu, mem, cpu.ebp, 0x10, 4, (0x09_c29b, 0x09_c2a9))
        }
        0x09_c29b => {
            release(cpu, 0xc);
            cpu.edx = cpu.ebp;
            put(cpu, mem, 4, 0x09_c2a9)
        }
        0x09_c2a9 => {
            index_field(cpu, mem, 0x2e)?;
            checked(cpu, mem, cpu.ebp, 0x100, 8, (0x09_c2cf, 0x09_c2dd))
        }
        0x09_c2cf => {
            release(cpu, 0xc);
            cpu.edx = cpu.ebp;
            put(cpu, mem, 8, 0x09_c2dd)
        }
        0x09_c2dd => {
            cpu.ebp = mem.u32(cpu.ebx.wrapping_add(0x30))?;
            checked(cpu, mem, cpu.ebp, 8, 3, (0x09_c2fb, 0x09_c309))
        }
        0x09_c2fb => {
            release(cpu, 0xc);
            cpu.edx = cpu.ebp;
            put(cpu, mem, 3, 0x09_c309)
        }
        0x09_c309 => {
            cpu.ebx = mem.u8(cpu.ebx.wrapping_add(0x34))?.into();
            checked(cpu, mem, cpu.ebx, 0x100, 8, (0x09_c32e, 0x09_c33c))
        }
        0x09_c32e => {
            release(cpu, 0xc);
            cpu.edx = cpu.ebx;
            put(cpu, mem, 8, 0x09_c33c)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x108);
            Ok(mem.ret(cpu, 0xc)?)
        }
    }
}

/// Reads `bits` bits from the stream in EDI.
fn get(cpu: &mut CpuAbi, mem: &mut Guest, bits: u32, resume: u32) -> Step {
    push(cpu, mem, bits)?;
    Ok(mem.call(cpu, 0x19_59c0, resume)?)
}

/// The two five-bit values take their bounds from XMM2/3. The other
/// fields read constants only when the corresponding instruction executes.
fn dequantize(cpu: &mut CpuAbi, mem: &Guest, top: u32, count_in_ecx: bool) -> Result<(), Trap> {
    let (pc, scaled, constants) = match top {
        0x7f => (0x09_c564, 2, Some((0x44_0328, 0x44_ac38))),
        0x3f => (0x09_c5af, 1, Some((0x45_dbd4, 0x45_e06c))),
        _ => (if count_in_ecx { 0x09_c41c } else { 0x09_c45a }, 4, None),
    };
    logic(cpu, cpu.eax);
    if cpu.eax == 0 {
        cpu.xmm[0] = cpu.xmm[1];
        return Ok(());
    }
    cmp(cpu, cpu.eax, top);
    if cpu.eax as i32 >= top as i32 {
        if let Some((high, _)) = constants {
            load(cpu, mem, 0, high)?;
        } else {
            cpu.xmm[0] = cpu.xmm[2];
        }
        return Ok(());
    }
    let count = sub(cpu, top, cpu.eax);
    if count_in_ecx {
        cpu.ecx = count;
    } else {
        cpu.edx = count;
    }
    sse(cpu, pc, SseOp::Cvtsi2ss, 0, count)?;
    sse(cpu, pc + 4, SseOp::MulSs, 0, low(cpu, 1))?;
    sse(cpu, pc + 8, SseOp::Cvtsi2ss, scaled, cpu.eax)?;
    let (high, sum) = if let Some((high, _)) = constants {
        (mem.u32(high)?, pc + 20)
    } else {
        (low(cpu, 2), pc + 16)
    };
    sse(cpu, pc + 12, SseOp::MulSs, scaled, high)?;
    sse(cpu, sum, SseOp::AddSs, 0, low(cpu, scaled))?;
    let step = if let Some((_, step)) = constants {
        mem.u32(step)?
    } else {
        low(cpu, 3)
    };
    sse(cpu, sum + 4, SseOp::MulSs, 0, step)
}

/// The response flags of [`decode_aftermath`], in the order they are read.
const FLAGS: [(u32, u32); 8] = [
    (0x09_c483, 2),
    (0x09_c49a, 4),
    (0x09_c4b1, 8),
    (0x09_c4c8, 0x10),
    (0x09_c4df, 0x20),
    (0x09_c4f6, 0x40),
    (0x09_c50d, 0x200),
    (0x09_c528, 0x80),
];

fn decode_aftermath(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let out = |cpu: &CpuAbi, offset: u32| cpu.esi.wrapping_add(offset);
    match pc {
        0x09_c350 => {
            for value in [cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x18))?;
            push(cpu, mem, 9)?;
            cpu.ebp = logic(cpu, u32::MAX);
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c361)?)
        }
        0x09_c361 => {
            cpu.eax = dec(cpu, cpu.eax);
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.ecx = mem.u32(SCENARIO)?;
                cpu.ebp = logic(cpu, u32::MAX);
                if let Some(element) = named_element(cpu, mem)? {
                    cpu.ebp = element;
                }
            }
            cpu.esi = mem.u32(cpu.esp.wrapping_add(0x14))?;
            push(cpu, mem, 5)?;
            mem.set_u32(cpu.esi, cpu.ebp)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c3a5)?)
        }
        0x09_c3a5 => {
            cpu.eax = dec(cpu, cpu.eax);
            set_word(mem, out(cpu, 8), cpu.eax as u16)?;
            mem.set_u32(out(cpu, 4), 0)?;
            Ok(mem.call(cpu, 0x19_57d0, 0x09_c3b6)?)
        }
        0x09_c3b6 => {
            logic8(cpu, cpu.eax as u8);
            mem.set_u8(out(cpu, 0xa), cpu.eax as u8)?;
            if cpu.eax as u8 != 0 {
                return get(cpu, mem, 0x11, 0x09_c3c4);
            }
            cpu.eax = mem.u32(0x46_87a4)?;
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.edx = out(cpu, 0xc);
            mem.set_u32(cpu.edx, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            mem.set_u32(cpu.edx.wrapping_add(4), cpu.ecx)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
            mem.set_u32(cpu.edx.wrapping_add(8), cpu.eax)?;
            get(cpu, mem, 5, 0x09_c3ef)
        }
        0x09_c3c4 => {
            cpu.edx = out(cpu, 0xc);
            cpu.ecx = cpu.eax;
            Ok(mem.call(cpu, 0x24_f6b0, 0x09_c3ce)?)
        }
        0x09_c3ce => get(cpu, mem, 5, 0x09_c3ef),
        0x09_c3ef => {
            logic(cpu, cpu.eax);
            cpu.xmm[1] = [0; 16];
            load(cpu, mem, 3, 0x45_df5c)?;
            load(cpu, mem, 2, 0x45_dc0c)?;
            dequantize(cpu, mem, 0x1f, true)?;
            push(cpu, mem, 5)?;
            store(cpu, mem, out(cpu, 0x18), 0)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c440)?)
        }
        0x09_c440 => {
            dequantize(cpu, mem, 0x1f, false)?;
            store(cpu, mem, out(cpu, 0x1c), 0)?;
            mem.set_u32(out(cpu, 0x20), 0)?;
            Ok(mem.call(cpu, 0x19_57d0, 0x09_c483)?)
        }
        0x09_c545 => {
            dequantize(cpu, mem, 0x7f, true)?;
            push(cpu, mem, 6)?;
            store(cpu, mem, out(cpu, 0x28), 0)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c590)?)
        }
        0x09_c590 => {
            dequantize(cpu, mem, 0x3f, false)?;
            push(cpu, mem, 4)?;
            store(cpu, mem, out(cpu, 0x24), 0)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c5db)?)
        }
        0x09_c5db => {
            cpu.eax = dec(cpu, cpu.eax);
            push(cpu, mem, 8)?;
            set_word(mem, out(cpu, 0x2c), cpu.eax as u16)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c5e7)?)
        }
        0x09_c5e7 => {
            cpu.eax = dec(cpu, cpu.eax);
            push(cpu, mem, 3)?;
            set_word(mem, out(cpu, 0x2e), cpu.eax as u16)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c5f3)?)
        }
        0x09_c5f3 => {
            push(cpu, mem, 8)?;
            mem.set_u32(out(cpu, 0x30), cpu.eax)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c5fd)?)
        }
        0x09_c5fd => {
            cpu.edi = pop(cpu, mem)?;
            mem.set_u8(out(cpu, 0x34), cpu.eax as u8)?;
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.ebp = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0xc)?)
        }
        _ => {
            let index = FLAGS
                .iter()
                .position(|&(at, _)| at == pc)
                .ok_or_else(|| unsupported(pc))?;
            let bit = FLAGS[index].1;
            logic8(cpu, cpu.eax as u8);
            let set = cpu.eax as u8 != 0;
            cpu.eax = mem.u32(out(cpu, 0x20))?;
            cpu.eax = logic(cpu, if set { cpu.eax | bit } else { cpu.eax & !bit });
            match FLAGS.get(index + 1) {
                Some(&(next, _)) => {
                    mem.set_u32(out(cpu, 0x20), cpu.eax)?;
                    Ok(mem.call(cpu, 0x19_57d0, next)?)
                }
                None => {
                    push(cpu, mem, 7)?;
                    mem.set_u32(out(cpu, 0x20), cpu.eax)?;
                    Ok(mem.call(cpu, 0x19_59c0, 0x09_c545)?)
                }
            }
        }
    }
}

fn apply_aftermath(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let local = |cpu: &CpuAbi, offset: u32| cpu.esp.wrapping_add(offset);
    match pc {
        0x09_c610 => {
            reserve(cpu, 0x5c);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0x6c))?;
            cpu.ecx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            clear_bl(cpu);
            Ok(mem.call(cpu, 0x0a_58d0, 0x09_c623)?)
        }
        0x09_c623 => {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.edi = cpu.eax;
            mem.set_u32(local(cpu, 0x10), cpu.edi)?;
            Ok(mem.call(cpu, 0x0a_58d0, 0x09_c631)?)
        }
        0x09_c631 => {
            cpu.esi = logic(cpu, u32::MAX);
            cmp(cpu, cpu.edi, cpu.esi);
            mem.set_u32(local(cpu, 0xc), cpu.eax)?;
            if cpu.edi == cpu.esi {
                cpu.edi = pop(cpu, mem)?;
                cpu.esi = pop(cpu, mem)?;
                set_low(&mut cpu.eax, cpu.ebx as u8);
                cpu.ebx = pop(cpu, mem)?;
                release(cpu, 0x5c);
                return Ok(mem.ret(cpu, 0x10)?);
            }
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(local(cpu, 0x7c))?;
            let damager = word(mem, cpu.ebp.wrapping_add(8))?;
            set_low_word(&mut cpu.eax, damager);
            sub_flags(cpu, damager.into(), cpu.esi & 0xffff, 16);
            mem.set_u32(local(cpu, 0x74), cpu.esi)?;
            if damager != cpu.esi as u16 {
                damaging_player(cpu, mem, damager)?;
            }
            cpu.ecx = mem.u32(cpu.ebp)?;
            cpu.ebx = TAG_JPT;
            Ok(mem.call(cpu, 0x12_2c10, 0x09_c69c)?)
        }
        0x09_c69c => {
            logic(cpu, cpu.eax);
            if cpu.eax == 0 {
                return apply_aftermath(0x09_c7a6, cpu, mem);
            }
            let team = word(mem, local(cpu, 0x74))?;
            set_low_word(&mut cpu.edx, team);
            cpu.eax = logic(cpu, 0);
            cpu.ecx = 0x15;
            cpu.edi = local(cpu, 0x18);
            fill(cpu, mem)?;
            cpu.eax = mem.u32(cpu.ebp)?;
            cpu.ecx = mem.u32(local(cpu, 0x10))?;
            mem.set_u32(local(cpu, 0x20), cpu.eax)?;
            let located = mem.u8(cpu.ebp.wrapping_add(0xa))?;
            set_low(&mut cpu.eax, located);
            logic8(cpu, located);
            mem.set_u32(local(cpu, 0x28), cpu.ecx)?;
            mem.set_u32(local(cpu, 0x24), cpu.esi)?;
            set_word(mem, local(cpu, 0x2c), cpu.edx as u16)?;
            if located != 0 {
                cpu.ecx = cpu.ebp.wrapping_add(0xc);
                cpu.edx = mem.u32(cpu.ecx)?;
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
                mem.set_u32(local(cpu, 0x30), cpu.edx)?;
                mem.set_u32(local(cpu, 0x34), cpu.eax)?;
                mem.set_u32(local(cpu, 0x38), cpu.ecx)?;
            }
            damage_data(cpu, mem)?;
            Ok(mem.call(cpu, 0x0b_9dd0, 0x09_c756)?)
        }
        0x09_c756 => {
            let response = mem.u8(cpu.ebp.wrapping_add(0x20))?;
            logic8(cpu, response & 2);
            store(cpu, mem, local(cpu, 0x64), 5)?;
            if response & 2 != 0 {
                cpu.edi = cpu.ebx;
                return Ok(mem.call(cpu, 0x0d_6a70, 0x09_c769)?);
            }
            apply_aftermath(0x09_c769, cpu, mem)
        }
        0x09_c769 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.edi = local(cpu, 0x1c);
            Ok(mem.call(cpu, 0x0d_9640, 0x09_c773)?)
        }
        0x09_c773 => {
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = cpu.ebx;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = cpu.eax.wrapping_mul(3);
            let at = cpu
                .edx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(3);
            let flags = mem.u8(at)?;
            set_low(&mut cpu.ecx, flags);
            logic8(cpu, flags);
            if flags == 0 {
                let response = mem.u8(cpu.ebp.wrapping_add(0x20))?;
                set_low(&mut cpu.eax, response);
                logic8(cpu, response);
                if (response as i8) < 0 {
                    cpu.ecx = word(mem, cpu.ebp.wrapping_add(0x2e))? as i16 as u32;
                    push(cpu, mem, 0)?;
                    push(cpu, mem, cpu.ecx)?;
                    cpu.eax = cpu.ebp.wrapping_add(0xc);
                    cpu.ecx = cpu.ebx;
                    return Ok(mem.call(cpu, 0x0e_4a20, 0x09_c7a6)?);
                }
            }
            apply_aftermath(0x09_c7a6, cpu, mem)
        }
        _ => {
            cpu.ebp = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x5c);
            Ok(mem.ret(cpu, 0x10)?)
        }
    }
}

/// The damaging player's handle into ESI and team into `[esp+0x74]`, when
/// the player index names one.
fn damaging_player(cpu: &mut CpuAbi, mem: &mut Guest, damager: u16) -> Result<(), GuestFault> {
    cpu.ecx = damager as i16 as u32;
    cmp(cpu, cpu.ecx, cpu.esi);
    if cpu.ecx == cpu.esi {
        return Ok(());
    }
    logic(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        return Ok(());
    }
    cpu.edx = mem.u32(PLAYERS)?;
    let count = mem.u32(cpu.edx.wrapping_add(0x38))?;
    cmp(cpu, cpu.ecx, count);
    if cpu.ecx as i32 >= count as i32 {
        return Ok(());
    }
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x24))?;
    cpu.ebx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = imul(cpu, cpu.eax, cpu.ecx);
    let salt = word(mem, cpu.eax.wrapping_add(cpu.ebx))?;
    set_low_word(&mut cpu.edx, salt);
    cpu.eax = add(cpu, cpu.eax, cpu.ebx);
    logic(cpu, salt as i16 as u32);
    if salt == 0 {
        return Ok(());
    }
    cpu.eax = mem.u8(cpu.eax.wrapping_add(0xc0))? as i8 as u32;
    cpu.esi = salt as i16 as u32;
    cpu.esi = shift(cpu, Shift::Left, cpu.esi, 0x10);
    cpu.esi = logic(cpu, cpu.esi | cpu.ecx);
    mem.set_u32(cpu.esp.wrapping_add(0x74), cpu.eax)
}

/// Copies the event's scalars into the damage data on the stack.
fn damage_data(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let local = |cpu: &CpuAbi, offset: u32| cpu.esp.wrapping_add(offset);
    let event = |cpu: &CpuAbi, offset: u32| cpu.ebp.wrapping_add(offset);
    cpu.eax = mem.u32(event(cpu, 0x20))?;
    load(cpu, mem, 0, event(cpu, 0x18))?;
    cpu.edx = mem.u32(event(cpu, 0x30))?;
    let section = word(mem, event(cpu, 0x2e))?;
    set_low_word(&mut cpu.ecx, section);
    cpu.ebx = mem.u32(local(cpu, 0x14))?;
    cpu.xmm[5] = [0; 16];
    mem.set_u32(local(cpu, 0x1c), cpu.eax)?;
    cpu.eax = word(mem, event(cpu, 0x2c))? as i16 as u32;
    store(cpu, mem, local(cpu, 0x4c), 0)?;
    load(cpu, mem, 0, event(cpu, 0x1c))?;
    store(cpu, mem, local(cpu, 0x50), 0)?;
    load(cpu, mem, 0, event(cpu, 0x28))?;
    mem.set_u32(local(cpu, 0x68), cpu.edx)?;
    let region = mem.u8(event(cpu, 0x34))?;
    set_low(&mut cpu.edx, region);
    mem.set_u32(local(cpu, 0x54), cpu.eax)?;
    store(cpu, mem, local(cpu, 0x5c), 0)?;
    load(cpu, mem, 0, event(cpu, 0x24))?;
    cpu.esi = local(cpu, 0x3c);
    cpu.eax = cpu.ebx;
    set_word(mem, local(cpu, 0x58), cpu.ecx as u16)?;
    store(cpu, mem, local(cpu, 0x60), 0)?;
    mem.set_u8(local(cpu, 0x18), region)?;
    store(cpu, mem, local(cpu, 0x48), 5)
}

// Damage section response.

/// Writes EDI, `bits` wide, to the stream `stream`.
fn write_field(cpu: &mut CpuAbi, mem: &mut Guest, stream: u32, bits: u32, resume: u32) -> Step {
    push(cpu, mem, bits)?;
    cpu.edx = cpu.edi;
    cpu.eax = stream;
    Ok(mem.call(cpu, 0x19_5720, resume)?)
}

fn encode_section(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // Each field: its offset, limit, width and the resumes of its report and write.
    const FIELDS: [(u32, u32, u32, u32, u32); 3] = [
        (0, 0x10, 4, 0x09_c85f, 0x09_c874),
        (4, 0x10, 4, 0x09_c892, 0x09_c8a0),
        (8, 2, 1, 0x09_c8be, 0x09_c8cc),
    ];
    fn field(cpu: &mut CpuAbi, mem: &mut Guest, index: usize) -> Step {
        let (offset, limit, bits, reported, written) = FIELDS[index];
        cpu.edi = mem.u32(cpu.ebp.wrapping_add(offset))?;
        cmp(cpu, cpu.edi, limit);
        if cpu.edi >= limit {
            return report(cpu, mem, limit, cpu.edi, 0x1c, reported);
        }
        if index == 0 {
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x11c))?;
        }
        write_field(cpu, mem, cpu.ebx, bits, written)
    }
    match pc {
        0x09_c830 => {
            reserve(cpu, 0x100);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x110))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            field(cpu, mem, 0)
        }
        0x09_c85f => {
            release(cpu, 0xc);
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x11c))?;
            write_field(cpu, mem, cpu.ebx, 4, 0x09_c874)
        }
        0x09_c874 => field(cpu, mem, 1),
        0x09_c892 => {
            release(cpu, 0xc);
            write_field(cpu, mem, cpu.ebx, 4, 0x09_c8a0)
        }
        0x09_c8a0 => field(cpu, mem, 2),
        0x09_c8be => {
            release(cpu, 0xc);
            write_field(cpu, mem, cpu.ebx, 1, 0x09_c8cc)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x100);
            Ok(mem.ret(cpu, 0xc)?)
        }
    }
}

fn decode_section(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_c8e0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x14))?;
            get(cpu, mem, 4, 0x09_c8ed)
        }
        0x09_c8ed => {
            cpu.esi = mem.u32(cpu.esp.wrapping_add(0x10))?;
            push(cpu, mem, 4)?;
            mem.set_u32(cpu.esi, cpu.eax)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c8fa)?)
        }
        0x09_c8fa => {
            push(cpu, mem, 1)?;
            mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_c904)?)
        }
        _ => {
            mem.set_u32(cpu.esi.wrapping_add(8), cpu.eax)?;
            cpu.edi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.esi = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0xc)?)
        }
    }
}

fn apply_section(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_c910 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0xc))?;
            cpu.ecx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            clear_bl(cpu);
            mem.set_u8(cpu.esp.wrapping_add(7), 0)?;
            Ok(mem.call(cpu, 0x0a_58d0, 0x09_c923)?)
        }
        0x09_c923 => section_target(cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            set_low(&mut cpu.ebx, 1);
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.ebx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0x10)?)
        }
    }
}

/// `al = bl; pop ebx; pop ecx; ret 0x10`.
fn section_result(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0x10)?)
}

/// The object in EAX: respond on the section the event names, unless the
/// object has already.
fn section_target(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cmp(cpu, cpu.eax, u32::MAX);
    mem.set_u32(cpu.esp.wrapping_add(0x10), cpu.eax)?;
    if cpu.eax == u32::MAX {
        return section_result(cpu, mem);
    }
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.ecx = cpu.eax;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    let record = cpu
        .eax
        .wrapping_add(cpu.ecx.wrapping_mul(4))
        .wrapping_add(8);
    cpu.edx = mem.u32(record)?;
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = shift(cpu, Shift::Left, cpu.ecx, 4);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(TAGS)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x38))?;
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx != u32::MAX {
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = word(mem, cpu.edx.wrapping_add(0x122))? as i16 as u32;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(cpu.esp.wrapping_add(0x24))?;
        cpu.eax = mem.u32(cpu.edi)?;
        cpu.ebp = add(cpu, cpu.ebp, cpu.edx);
        if let Some(call) = respond(cpu, mem)? {
            return Ok(call);
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    section_result(cpu, mem)
}

fn respond(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    logic(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        return Ok(None);
    }
    cpu.edx = word(mem, cpu.edx.wrapping_add(0x120))? as i16 as u32;
    cpu.edx = shift(cpu, Shift::Right, cpu.edx, 3);
    cmp(cpu, cpu.eax, cpu.edx);
    if cpu.eax as i32 >= cpu.edx as i32 {
        return Ok(None);
    }
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = shift(cpu, Shift::Left, cpu.ecx, 4);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x60))?;
    logic(cpu, cpu.edx);
    if cpu.edx as i32 <= 0 {
        return Ok(None);
    }
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x64))?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0xc0))?;
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.edx = cpu.eax;
    cpu.edx = imul(cpu, cpu.edx, 0x38);
    cpu.edx = add(cpu, cpu.edx, cpu.esi);
    logic(cpu, cpu.ecx);
    mem.set_u32(cpu.esp.wrapping_add(0x24), cpu.ecx)?;
    if (cpu.ecx as i32) < 0 {
        return Ok(None);
    }
    let responses = mem.u32(cpu.edx.wrapping_add(0xc))?;
    cmp(cpu, cpu.ecx, responses);
    if cpu.ecx as i32 >= responses as i32 {
        return Ok(None);
    }
    cpu.esi = mem.u32(cpu.edi.wrapping_add(8))?;
    logic(cpu, cpu.esi);
    if (cpu.esi as i32) < 0 {
        cpu.ecx = logic(cpu, 0);
    } else {
        cmp(cpu, cpu.esi, 1);
        cpu.ecx = if cpu.esi as i32 > 1 { 1 } else { cpu.esi };
    }
    cmp(cpu, cpu.ecx, cpu.esi);
    if cpu.ecx != cpu.esi {
        return Ok(None);
    }
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.edi = word(mem, cpu.ebp.wrapping_add(cpu.eax.wrapping_mul(8)))?.into();
    cpu.ebx = 1;
    cpu.ebx = shift(cpu, Shift::Left, cpu.ebx, cpu.ecx);
    logic(cpu, cpu.ebx & cpu.edi);
    let mut allowed = cpu.ebx & cpu.edi == 0;
    if allowed {
        cmp(cpu, cpu.esi, 1);
        if cpu.esi == 1 {
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x10))?;
            cpu.ecx = cpu.ecx.wrapping_mul(5);
            cpu.ecx = shift(cpu, Shift::Left, cpu.ecx, 4);
            let at = cpu.ecx.wrapping_add(cpu.edx).wrapping_add(0x34);
            let effect = mem.u32(at)?;
            cmp(cpu, effect, u32::MAX);
            allowed = effect != u32::MAX;
        }
    }
    if !allowed {
        let result = mem.u8(cpu.esp.wrapping_add(0x13))?;
        set_low(&mut cpu.ebx, result);
        return Ok(None);
    }
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x1c))?;
    cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x24))?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, 0x0d_b760, 0x09_ca1f).map(Some)
}

// Breakable surface damage.

fn describe_breakable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_ca70 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.esp.wrapping_add(0x18))?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(cpu.esp.wrapping_add(0x18))?;
        push(cpu, mem, 0x45_1948)?;
        return Ok(mem.call(cpu, 0x11_c9c0, 0x09_ca84)?);
    }
    release(cpu, 4);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0x14)?)
}

fn encode_breakable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // Each field: its offset, limit, width and the resumes of its report and write.
    const FIELDS: [(u32, u32, u32, u32, u32); 3] = [
        (0, 0x400, 0xa, 0x09_cac5, 0x09_cada),
        (4, 0x100, 8, 0x09_caff, 0x09_cb0d),
        (8, 0x2_0000, 0x11, 0x09_cb32, 0x09_cb40),
    ];
    fn field(cpu: &mut CpuAbi, mem: &mut Guest, index: usize) -> Step {
        let (offset, limit, bits, reported, written) = FIELDS[index];
        cpu.edi = mem.u32(cpu.ebx.wrapping_add(offset))?;
        cpu.edi = inc(cpu, cpu.edi);
        cmp(cpu, cpu.edi, limit);
        if cpu.edi >= limit {
            return report(cpu, mem, limit, cpu.edi, 0x1c, reported);
        }
        if index == 0 {
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x11c))?;
        }
        write_field(cpu, mem, cpu.ebp, bits, written)
    }
    match pc {
        0x09_ca90 => {
            reserve(cpu, 0x100);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x10c))?;
            for value in [cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            field(cpu, mem, 0)
        }
        0x09_cac5 => {
            release(cpu, 0xc);
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x11c))?;
            write_field(cpu, mem, cpu.ebp, 0xa, 0x09_cada)
        }
        0x09_cada => field(cpu, mem, 1),
        0x09_caff => {
            release(cpu, 0xc);
            write_field(cpu, mem, cpu.ebp, 8, 0x09_cb0d)
        }
        0x09_cb0d => field(cpu, mem, 2),
        0x09_cb32 => {
            release(cpu, 0xc);
            write_field(cpu, mem, cpu.ebp, 0x11, 0x09_cb40)
        }
        0x09_cb40 => {
            push(cpu, mem, 0x40)?;
            cpu.eax = cpu.ebx.wrapping_add(0xc);
            cpu.edx = cpu.ebp;
            Ok(mem.call(cpu, 0x19_55d0, 0x09_cb4c)?)
        }
        0x09_cb4c => {
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(4))?;
            cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x10))?;
            cpu.eax = shift(cpu, Shift::Left, cpu.eax, 3);
            cpu.eax = sub(cpu, cpu.eax, cpu.ecx);
            cmp(cpu, cpu.eax, 1);
            if cpu.eax as i32 >= 1 {
                let raised = mem.u8(cpu.ebx.wrapping_add(0x14))?;
                set_low(&mut cpu.eax, raised);
                logic8(cpu, raised);
                if raised != 0 {
                    set_stream_bit(cpu, mem, cpu.ebp)?;
                }
            }
            let cursor = mem.u32(cpu.ebp.wrapping_add(0x10))?;
            mem.set_u32(cpu.ebp.wrapping_add(0x10), cursor.wrapping_add(1))?;
            inc(cpu, cursor);
            let raised = mem.u8(cpu.ebx.wrapping_add(0x14))?;
            set_low(&mut cpu.eax, raised);
            logic8(cpu, raised);
            if raised == 0 {
                cpu.ecx = cpu.ebx.wrapping_add(0x18);
                push(cpu, mem, cpu.ebp)?;
                return Ok(mem.call(cpu, 0x19_4bc0, 0x09_cb9a)?);
            }
            encode_breakable(0x09_cb9a, cpu, mem)
        }
        0x09_cb9a => {
            push(cpu, mem, 0)?;
            cpu.eax = cpu.ebx.wrapping_add(0x24);
            push(cpu, mem, cpu.ebp)?;
            cpu.edi = 0xd;
            Ok(mem.call(cpu, 0x08_6d20, 0x09_cbaa)?)
        }
        0x09_cbaa => {
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x30))?;
            push(cpu, mem, cpu.ebp)?;
            Ok(mem.call(cpu, 0x0a_a8e0, 0x09_cbb3)?)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x100);
            Ok(mem.ret(cpu, 0xc)?)
        }
    }
}

fn decode_breakable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let out = |cpu: &CpuAbi, offset: u32| cpu.esi.wrapping_add(offset);
    match pc {
        0x09_cbc0 => {
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x18))?;
            get(cpu, mem, 0xa, 0x09_cbce)
        }
        0x09_cbce => {
            cpu.esi = mem.u32(cpu.esp.wrapping_add(0x14))?;
            cpu.eax = dec(cpu, cpu.eax);
            push(cpu, mem, 8)?;
            mem.set_u32(cpu.esi, cpu.eax)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_cbdc)?)
        }
        0x09_cbdc => {
            cpu.eax = dec(cpu, cpu.eax);
            push(cpu, mem, 0x11)?;
            mem.set_u32(out(cpu, 4), cpu.eax)?;
            Ok(mem.call(cpu, 0x19_59c0, 0x09_cbe7)?)
        }
        0x09_cbe7 => {
            cpu.eax = dec(cpu, cpu.eax);
            mem.set_u32(out(cpu, 8), cpu.eax)?;
            push(cpu, mem, 0x40)?;
            cpu.eax = out(cpu, 0xc);
            push(cpu, mem, cpu.eax)?;
            cpu.ebx = cpu.edi;
            Ok(mem.call(cpu, 0x19_5820, 0x09_cbf8)?)
        }
        0x09_cbf8 => Ok(mem.call(cpu, 0x19_57d0, 0x09_cbfd)?),
        0x09_cbfd => {
            logic8(cpu, cpu.eax as u8);
            mem.set_u8(out(cpu, 0x14), cpu.eax as u8)?;
            if cpu.eax as u8 == 0 {
                return get(cpu, mem, 0x11, 0x09_cc0b);
            }
            cpu.edx = mem.u32(0x46_87b0)?;
            cpu.eax = mem.u32(cpu.edx)?;
            cpu.ecx = out(cpu, 0x18);
            mem.set_u32(cpu.ecx, cpu.eax)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(4))?;
            mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
            cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
            mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
            decode_breakable(0x09_cc15, cpu, mem)
        }
        0x09_cc0b => {
            cpu.edx = out(cpu, 0x18);
            cpu.ecx = cpu.eax;
            Ok(mem.call(cpu, 0x24_f6b0, 0x09_cc15)?)
        }
        0x09_cc15 => {
            push(cpu, mem, 0xd)?;
            cpu.eax = out(cpu, 0x24);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.edi;
            Ok(mem.call(cpu, 0x08_6e40, 0x09_cc3d)?)
        }
        0x09_cc3d => {
            push(cpu, mem, 9)?;
            cpu.ebx = logic(cpu, u32::MAX);
            Ok(mem.call(cpu, 0x19_59c0, 0x09_cc47)?)
        }
        _ => {
            cpu.eax = dec(cpu, cpu.eax);
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                cpu.edi = pop(cpu, mem)?;
                mem.set_u32(out(cpu, 0x30), cpu.ebx)?;
            } else {
                cpu.ecx = mem.u32(SCENARIO)?;
                cpu.edi = logic(cpu, u32::MAX);
                if let Some(element) = named_element(cpu, mem)? {
                    cpu.edi = element;
                }
                mem.set_u32(out(cpu, 0x30), cpu.edi)?;
                cpu.edi = pop(cpu, mem)?;
            }
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.ebx = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0xc)?)
        }
    }
}

fn apply_breakable(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_cca0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp = logic(cpu, cpu.esp & !7);
            reserve(cpu, 0x8c);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ebp.wrapping_add(0x14))?;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x30))?;
            push(cpu, mem, cpu.edi)?;
            cpu.ebx = TAG_JPT;
            Ok(mem.call(cpu, 0x12_2c10, 0x09_ccbf)?)
        }
        0x09_ccbf => {
            logic(cpu, cpu.eax);
            if cpu.eax != 0
                && let Some(call) = break_surface(cpu, mem)?
            {
                return Ok(call);
            }
            apply_breakable(0x09_cd5c, cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 0);
            logic8(cpu, 0);
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = cpu.ebp;
            cpu.ebp = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0x10)?)
        }
    }
}

/// Builds the damage record on the stack and hands it to the breakable
/// surfaces, when this simulation owns them.
fn break_surface(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    let local = |cpu: &CpuAbi, offset: u32| cpu.esp.wrapping_add(offset);
    let event = |cpu: &CpuAbi, offset: u32| cpu.esi.wrapping_add(offset);
    cpu.edx = mem.u32(event(cpu, 0x10))?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = 0x1e;
    cpu.edi = local(cpu, 0x14);
    fill(cpu, mem)?;
    cpu.ecx = mem.u32(event(cpu, 0xc))?;
    mem.set_u32(local(cpu, 0x8e), cpu.eax)?;
    mem.set_u32(local(cpu, 0x92), cpu.eax)?;
    set_word(mem, local(cpu, 0x96), cpu.eax as u16)?;
    mem.set_u32(local(cpu, 0x2c), cpu.ecx)?;
    cpu.eax = event(cpu, 0x24);
    cpu.ecx = mem.u32(cpu.eax)?;
    mem.set_u32(local(cpu, 0x30), cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    mem.set_u32(local(cpu, 0x40), cpu.ecx)?;
    mem.set_u32(local(cpu, 0x44), cpu.edx)?;
    cpu.ecx = event(cpu, 0x18);
    cpu.edx = mem.u32(cpu.ecx)?;
    mem.set_u32(local(cpu, 0x4c), cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    mem.set_u32(local(cpu, 0x50), cpu.edx)?;
    cpu.edx = mem.u32(SIMULATION)?;
    mem.set_u32(local(cpu, 0x54), cpu.ecx)?;
    let owner = mem.u8(cpu.edx)?;
    sub_flags(cpu, owner.into(), 0, 8);
    mem.set_u32(local(cpu, 0x48), cpu.eax)?;
    cpu.eax = mem.u32(event(cpu, 0x30))?;
    set_word(mem, local(cpu, 0x8c), 0xffff)?;
    mem.set_u32(local(cpu, 0x10), cpu.eax)?;
    if owner == 0 {
        return Ok(None);
    }
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return Ok(None);
    }
    cpu.eax = mem.u32(event(cpu, 8))?;
    cpu.edx = mem.u32(event(cpu, 4))?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = local(cpu, 0x14);
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, 0x18_4440, 0x09_cd5c).map(Some)
}

// The breakable surface entity.

fn describe_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_cdb0 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.esp.wrapping_add(8))?;
            cpu.eax = word(mem, cpu.ecx.wrapping_add(4))? as i16 as u32;
            load(cpu, mem, 0, 0x45_dbcc)?;
            cpu.eax = imul(cpu, cpu.eax, 0x4c);
            cpu.eax = add(cpu, cpu.eax, EFFECTS);
            store(cpu, mem, cpu.esp, 0)?;
            load(cpu, mem, 0, cpu.eax)?;
            comiss(cpu, 0x09_cdd2, 0, mem.u32(0x45_dbd8)?)?;
            // `ja`: neither CF nor ZF.
            if cpu.eflags & 0x41 != 0 {
                cpu.edx = mem.u32(cpu.esp.wrapping_add(0xc))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                for value in [0, cpu.edx, cpu.eax, cpu.ecx, 1] {
                    push(cpu, mem, value)?;
                }
                return Ok(mem.call(cpu, 0x0a_a4d0, 0x09_cdee)?);
            }
            format_creation(cpu, mem)
        }
        0x09_cdee => {
            store(cpu, mem, cpu.esp, 0)?;
            format_creation(cpu, mem)
        }
        _ => {
            release(cpu, 0xc);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0x10)?)
        }
    }
}

fn format_creation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    x87(cpu, mem, 0x09_cdf3, &[0xd9, 0x04, 0x24], Some(cpu.esp))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.esp.wrapping_add(0x18))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.esp.wrapping_add(0x18))?;
    reserve(cpu, 8);
    x87(cpu, mem, 0x09_ce03, &[0xdd, 0x1c, 0x24], Some(cpu.esp))?;
    push(cpu, mem, 0x45_18fc)?;
    Ok(mem.call(cpu, 0x11_c9c0, 0x09_ce10)?)
}

fn describe_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let local = |cpu: &CpuAbi, offset: u32| cpu.esp.wrapping_add(offset);
    match pc {
        0x09_ce30 => {
            reserve(cpu, 8);
            cpu.ecx = mem.u32(local(cpu, 0x10))?;
            cpu.edx = mem.u32(local(cpu, 0xc))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = local(cpu, 8);
            for value in [cpu.eax, cpu.ecx, cpu.edx] {
                push(cpu, mem, value)?;
            }
            cpu.eax = local(cpu, 0x18);
            mem.set_u32(local(cpu, 0x18), 0)?;
            mem.set_u32(local(cpu, 0x14), 0)?;
            Ok(mem.call(cpu, 0x0a_bac0, 0x09_ce5d)?)
        }
        0x09_ce5d => {
            let value = local(cpu, 0xc);
            x87(cpu, mem, pc, &[0xd9, 0x44, 0x24, 0x0c], Some(value))?;
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.edi = mem.u32(local(cpu, 0x1c))?;
            cpu.esi = mem.u32(local(cpu, 0x20))?;
            push(cpu, mem, cpu.eax)?;
            reserve(cpu, 8);
            x87(cpu, mem, 0x09_ce71, &[0xdd, 0x1c, 0x24], Some(cpu.esp))?;
            push(cpu, mem, 0x45_18c0)?;
            Ok(mem.call(cpu, 0x11_c9c0, 0x09_ce7e)?)
        }
        _ => {
            release(cpu, 0x10);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            release(cpu, 8);
            Ok(mem.ret(cpu, 0x10)?)
        }
    }
}

fn encode_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_ce90 {
        cpu.eax = mem.u32(cpu.esp.wrapping_add(8))?;
        cpu.edx = mem.u32(cpu.esp.wrapping_add(0x10))?;
        push(cpu, mem, 0x10)?;
        return Ok(mem.call(cpu, 0x19_55d0, 0x09_ce9f)?);
    }
    Ok(mem.ret(cpu, 0x10)?)
}

fn decode_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_ceb0 {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.esp.wrapping_add(0x10))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.esp.wrapping_add(0x10))?;
        push(cpu, mem, 0x10)?;
        push(cpu, mem, cpu.esi)?;
        return Ok(mem.call(cpu, 0x19_5820, 0x09_cec2)?);
    }
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x10))?;
    cpu.eax = shift(cpu, Shift::Left, cpu.eax, 3);
    cmp(cpu, cpu.ecx, cpu.eax);
    let mut valid = cpu.ecx as i32 <= cpu.eax as i32;
    if valid {
        let index = word(mem, cpu.esi)?;
        sub_flags(cpu, index.into(), 0xffff, 16);
        valid = index != 0xffff;
    }
    cpu.esi = pop(cpu, mem)?;
    if valid {
        set_low(&mut cpu.eax, 1);
    } else {
        set_low(&mut cpu.eax, 0);
        logic8(cpu, 0);
    }
    cpu.ebx = pop(cpu, mem)?;
    if valid {
        Ok(mem.ret(cpu, 0xc)?)
    } else {
        Ok(TransferAbi::jump(CREATION_FAILURE))
    }
}

fn encode_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let local = |cpu: &CpuAbi, offset: u32| cpu.esp.wrapping_add(offset);
    match pc {
        0x09_cef0 => {
            reserve(cpu, 0x34);
            cpu.ecx = mem.u32(local(cpu, 0x3c))?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(local(cpu, 0x58))?;
            cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x10))?;
            mem.set_u32(local(cpu, 0x14), cpu.ecx)?;
            cpu.ecx = mem.u32(local(cpu, 0x5c))?;
            cpu.edx = shift(cpu, Shift::Left, cpu.edx, 3);
            mem.set_u32(local(cpu, 0x34), cpu.ecx)?;
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.edx = sub(cpu, cpu.edx, cpu.esi);
            cmp(cpu, cpu.edx, cpu.ecx);
            mem.set_u32(local(cpu, 0x38), cpu.ecx)?;
            let room = cpu.edx as i32 >= cpu.ecx as i32;
            set_low(&mut cpu.ecx, room.into());
            sub_flags(cpu, room.into(), cpu.eax & 0xff, 8);
            mem.set_u32(local(cpu, 8), cpu.edi)?;
            mem.set_u32(local(cpu, 0xc), cpu.eax)?;
            mem.set_u32(local(cpu, 0x10), 1)?;
            for offset in [0x18, 0x1c, 0x20, 0x24] {
                mem.set_u32(local(cpu, offset), cpu.eax)?;
            }
            mem.set_u32(local(cpu, 0x2c), u32::MAX)?;
            mem.set_u32(local(cpu, 0x30), cpu.eax)?;
            mem.set_u8(local(cpu, 0x28), room.into())?;
            if !room {
                return leave_update(cpu, mem);
            }
            cpu.edx = 0x45_18a4;
            cpu.ecx = logic(cpu, 0);
            cpu.esi = local(cpu, 8);
            Ok(mem.call(cpu, 0x0b_56e0, 0x09_cf64)?)
        }
        0x09_cf64 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = mem.u32(local(cpu, 0x50))?;
                push(cpu, mem, 0x20)?;
                cpu.edx = cpu.edi;
                return Ok(mem.call(cpu, 0x19_55d0, 0x09_cf75)?);
            }
            encode_update(0x09_cf75, cpu, mem)
        }
        0x09_cf75 => {
            cpu.edi = local(cpu, 8);
            Ok(mem.call(cpu, 0x0b_5760, 0x09_cf7e)?)
        }
        _ => {
            cpu.eax = mem.u32(local(cpu, 0x48))?;
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = mem.u32(local(cpu, 0x1c))?;
            cpu.edx = logic(cpu, cpu.edx | cpu.ecx);
            mem.set_u32(cpu.eax, cpu.edx)?;
            set_low(&mut cpu.eax, 1);
            leave_update(cpu, mem)
        }
    }
}

fn leave_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    release(cpu, 0x34);
    Ok(mem.ret(cpu, 0x20)?)
}

/// `or dword [eax], 1`.
fn mark(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.eax)? | 1;
    mem.set_u32(cpu.eax, value)?;
    logic_flags(cpu, value);
    Ok(())
}

fn decode_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_cfa0 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x18))?;
            Ok(mem.call(cpu, 0x19_57d0, 0x09_cfaa)?)
        }
        0x09_cfaa => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = mem.u32(cpu.esp.wrapping_add(0x14))?;
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, 0x20)?;
                push(cpu, mem, cpu.eax)?;
                cpu.ebx = cpu.edi;
                return Ok(mem.call(cpu, 0x19_5820, 0x09_cfbd)?);
            }
            set_low(&mut cpu.eax, 1);
            cpu.edi = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0x14)?)
        }
        _ => {
            cpu.eax = mem.u32(cpu.esp.wrapping_add(0x10))?;
            mark(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.edi = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 0x14)?)
        }
    }
}

fn creation_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    let index = word(mem, cpu.eax.wrapping_add(8))?;
    set_low_word(&mut cpu.ecx, index);
    cpu.edx = mem.u32(cpu.esp.wrapping_add(0xc))?;
    set_word(mem, cpu.edx, index)?;
    Ok(mem.ret(cpu, 0xc)?)
}

fn baseline_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x10))?;
    mem.set_u32(cpu.eax, 0)?;
    succeed(cpu, mem, 0x10)
}

fn updated_data(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_d000 {
        cpu.eax = mem.u32(cpu.esp.wrapping_add(8))?;
        let requested = mem.u8(cpu.eax)? & 1;
        logic8(cpu, requested);
        if requested == 0 {
            return succeed(cpu, mem, 0x10);
        }
        cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(8))?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.esp.wrapping_add(0x18))?;
        cpu.ecx = mem.u32(cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax;
        cpu.eax = shift(cpu, Shift::Left, cpu.eax, 8);
        cpu.esi = logic(cpu, 0);
        cpu.edi = shift(cpu, Shift::Left, cpu.edi, 5);
        cpu.eax = add(cpu, cpu.eax, SURFACE_HANDLES + 4);
        mem.set_u32(cpu.esp.wrapping_add(0x20), cpu.ecx)?;
        cpu.ebx = cpu.eax;
    } else {
        logic8(cpu, cpu.eax as u8);
        let gone = cpu.eax as u8 == 0;
        cpu.ecx = cpu.esi;
        if gone {
            cpu.eax = 1;
            cpu.eax = shift(cpu, Shift::Left, cpu.eax, cpu.ecx);
            let bits = mem.u32(cpu.ebp)? | cpu.eax;
            mem.set_u32(cpu.ebp, bits)?;
            logic_flags(cpu, bits);
        } else {
            cpu.eax = mem.u32(cpu.ebp)?;
            cpu.edx = 1;
            cpu.edx = shift(cpu, Shift::Left, cpu.edx, cpu.ecx);
            cpu.edx = !cpu.edx;
            cpu.eax = logic(cpu, cpu.eax & cpu.edx);
            mem.set_u32(cpu.ebp, cpu.eax)?;
        }
        if !next_handle(cpu) {
            return finish_data(cpu, mem);
        }
    }
    loop {
        cmp(cpu, cpu.edi, u32::MAX);
        if cpu.edi != u32::MAX {
            cmp(cpu, cpu.edi, 0x100);
            if (cpu.edi as i32) < 0x100 {
                cpu.ecx = mem.u32(cpu.ebx.wrapping_sub(4))?;
                cmp(cpu, cpu.ecx, u32::MAX);
                cpu.eax = mem.u32(cpu.ebx)?;
                let mut held = cpu.ecx != u32::MAX;
                if !held {
                    cmp(cpu, cpu.eax, cpu.ecx);
                    held = cpu.eax != cpu.ecx;
                }
                if held {
                    return Ok(mem.call(cpu, 0x18_4000, 0x09_d054)?);
                }
            }
        }
        if !next_handle(cpu) {
            return finish_data(cpu, mem);
        }
    }
}

/// The step of [`updated_data`]'s 32 handle loop.
fn next_handle(cpu: &mut CpuAbi) -> bool {
    cpu.esi = inc(cpu, cpu.esi);
    cpu.ebx = add(cpu, cpu.ebx, 8);
    cpu.edi = inc(cpu, cpu.edi);
    cmp(cpu, cpu.esi, 0x20);
    (cpu.esi as i32) < 0x20
}

fn finish_data(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.ebp)?;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x20))?;
    cmp(cpu, cpu.eax, cpu.ecx);
    let changed = cpu.eax != cpu.ecx;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    if changed {
        cpu.eax = mem.u32(cpu.esp.wrapping_add(8))?;
        mark(cpu, mem)?;
    }
    succeed(cpu, mem, 0x10)
}

/// The slot of the surface entity `index`.
fn surface(index: u32) -> u32 {
    SURFACES.wrapping_add(index.wrapping_mul(4))
}

fn rotate_indices(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
    logic(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        return Ok(mem.ret(cpu, 4)?);
    }
    cmp(cpu, cpu.ecx, 8);
    if cpu.ecx as i32 >= 8 {
        return Ok(mem.ret(cpu, 4)?);
    }
    cpu.edx = mem.u32(surface(cpu.ecx))?;
    cmp(cpu, cpu.edx, u32::MAX);
    if cpu.edx == u32::MAX {
        return Ok(mem.ret(cpu, 4)?);
    }
    cpu.eax = mem.u32(cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    cpu.esi = logic(cpu, cpu.esi ^ cpu.edx);
    let other = cpu.esi & 0x3ff;
    logic(cpu, other);
    cpu.esi = pop(cpu, mem)?;
    if other == 0 {
        mem.set_u32(surface(cpu.ecx), cpu.eax)?;
    }
    Ok(mem.ret(cpu, 4)?)
}

fn create_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_d0e0 {
        cpu.eax = mem.u32(cpu.esp.wrapping_add(0xc))?;
        cpu.edx = word(mem, cpu.eax)? as i16 as u32;
        cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.edx)?;
        cpu.edx = mem.u32(cpu.esp.wrapping_add(0x10))?;
        logic(cpu, cpu.edx);
        if cpu.edx == 0 {
            return succeed(cpu, mem, 0x18);
        }
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.edi)?;
        for _ in 0..2 {
            cpu.edi = mem.u32(cpu.esp.wrapping_add(0x20))?;
            push(cpu, mem, cpu.edi)?;
        }
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.eax)?;
        let method = mem.u32(cpu.esi.wrapping_add(0x5c))?;
        return Ok(mem.call(cpu, method, 0x09_d109)?);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    succeed(cpu, mem, 0x18)
}

fn update_entity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_d110 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.esp.wrapping_add(0xc))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ebx = logic(cpu, 0);
        }
        0x09_d165 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.edx = mem.u32(SIMULATION)?;
                let owner = mem.u8(cpu.edx)?;
                sub_flags(cpu, owner.into(), 0, 8);
                if owner != 0 {
                    cpu.eax = cpu.edi;
                    return Ok(mem.call(cpu, 0x18_3fc0, 0x09_d17b)?);
                }
            }
            if !next_update(cpu) {
                return finish_update(cpu, mem);
            }
        }
        _ => {
            cpu.ecx = cpu.esi;
            cpu.ecx = shift(cpu, Shift::Arithmetic, cpu.ecx, 5);
            cpu.eax = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
            cpu.ecx = cpu.esi;
            cpu.ecx = logic(cpu, cpu.ecx & 0x1f);
            cpu.edx = 1;
            cpu.edx = shift(cpu, Shift::Left, cpu.edx, cpu.ecx);
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.edx = !cpu.edx;
            cpu.ecx = logic(cpu, cpu.ecx & cpu.edx);
            mem.set_u32(cpu.eax, cpu.ecx)?;
            if !next_update(cpu) {
                return finish_update(cpu, mem);
            }
        }
    }
    loop {
        cpu.ecx = cpu.ebx;
        cpu.eax = 1;
        cpu.eax = shift(cpu, Shift::Left, cpu.eax, cpu.ecx);
        cpu.ecx = mem.u32(cpu.esp.wrapping_add(0x20))?;
        let requested = mem.u32(cpu.ecx)? & cpu.eax;
        logic(cpu, requested);
        if requested != 0 && live_handle(cpu, mem)? {
            cpu.eax = cpu.esi;
            cpu.ecx = cpu.edi;
            return Ok(mem.call(cpu, 0x18_4000, 0x09_d165)?);
        }
        if !next_update(cpu) {
            return finish_update(cpu, mem);
        }
    }
}

/// EDI and ESI the handle pair the update loop is at, when it holds one.
fn live_handle(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
    cpu.eax = shift(cpu, Shift::Left, cpu.eax, 5);
    cpu.eax = add(cpu, cpu.eax, cpu.ebx);
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return Ok(false);
    }
    cmp(cpu, cpu.eax, 0x100);
    if cpu.eax as i32 >= 0x100 {
        return Ok(false);
    }
    let pair = SURFACE_HANDLES.wrapping_add(cpu.eax.wrapping_mul(8));
    cpu.edi = mem.u32(pair)?;
    cmp(cpu, cpu.edi, u32::MAX);
    cpu.esi = mem.u32(pair.wrapping_add(4))?;
    if cpu.edi != u32::MAX {
        return Ok(true);
    }
    cmp(cpu, cpu.esi, cpu.edi);
    Ok(cpu.esi != cpu.edi)
}

fn next_update(cpu: &mut CpuAbi) -> bool {
    cpu.ebx = inc(cpu, cpu.ebx);
    cmp(cpu, cpu.ebx, 0x20);
    (cpu.ebx as i32) < 0x20
}

fn finish_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0x10)?)
}

fn delete_entity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    mem.set_u32(cpu.eax.wrapping_add(8), u32::MAX)?;
    succeed(cpu, mem, 4)
}

fn promote_entity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.esp.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(8))?;
    logic(cpu, cpu.eax);
    if (cpu.eax as i32) >= 0 {
        cmp(cpu, cpu.eax, 8);
        if (cpu.eax as i32) < 8 {
            cpu.ecx = mem.u32(surface(cpu.eax))?;
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx != u32::MAX {
                mem.set_u32(surface(cpu.eax), u32::MAX)?;
            }
            cpu.ecx = mem.u32(cpu.edx)?;
            mem.set_u32(surface(cpu.eax), cpu.ecx)?;
        }
    }
    succeed(cpu, mem, 4)
}

// Object entity checks.

fn constant_priority(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    x87(
        cpu,
        mem,
        pc,
        &[0xd9, 0x05, 0xd8, 0xdb, 0x45, 0x00],
        Some(0x45_dbd8),
    )?;
    Ok(mem.ret(cpu, 0xc)?)
}

/// The dot product of the vectors at `a` and `b` in XMM0, XMM1 spent.
fn dot(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), Trap> {
    for (register, offset, pc) in [(0, 8, 0x0a_752f), (1, 4, 0x0a_7539)] {
        load(cpu, mem, register, cpu.edi.wrapping_add(offset))?;
        sse(
            cpu,
            pc,
            SseOp::MulSs,
            register,
            mem.u32(cpu.esi.wrapping_add(offset))?,
        )?;
    }
    sse(cpu, 0x0a_753e, SseOp::AddSs, 0, low(cpu, 1))?;
    load(cpu, mem, 1, cpu.esi)?;
    sse(cpu, 0x0a_7546, SseOp::MulSs, 1, mem.u32(cpu.edi)?)
}

/// Leave x² in XMM0, y² in XMM3 and z in XMM1. The callers sum at different points.
fn square_xy(cpu: &mut CpuAbi, mem: &Guest, at: u32, pc: u32) -> Result<(), Trap> {
    load(cpu, mem, 2, at.wrapping_add(4))?;
    load(cpu, mem, 1, at.wrapping_add(8))?;
    load(cpu, mem, 0, at)?;
    cpu.xmm[3] = cpu.xmm[2];
    sse(cpu, pc, SseOp::MulSs, 3, low(cpu, 2))?;
    sse(cpu, pc + 4, SseOp::MulSs, 0, low(cpu, 0))
}

fn not_finite(cpu: &mut CpuAbi, value: u32) -> u32 {
    let exponent = logic(cpu, value & 0x7f80_0000);
    cmp(cpu, exponent, 0x7f80_0000);
    exponent
}

/// ESI and EDI the two axes: unit within tolerance and at right angles.
fn valid_axes(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let passed = match pc {
        0x0a_74c0 => {
            reserve(cpu, 8);
            square_xy(cpu, mem, cpu.esi, 0x0a_74d4)?;
            sse(cpu, 0x0a_74dc, SseOp::AddSs, 0, low(cpu, 3))?;
            cpu.xmm[2] = cpu.xmm[1];
            sse(cpu, 0x0a_74e3, SseOp::MulSs, 2, low(cpu, 1))?;
            sse(cpu, 0x0a_74e7, SseOp::AddSs, 0, low(cpu, 2))?;
            sse(cpu, 0x0a_74eb, SseOp::SubSs, 0, mem.u32(0x45_dbc0)?)?;
            store(cpu, mem, cpu.esp, 0)?;
            cpu.eax = mem.u32(cpu.esp)?;
            cpu.eax = not_finite(cpu, cpu.eax);
            let spill = cpu.esp.wrapping_add(4);
            store(cpu, mem, spill, 0)?;
            if cpu.eax != 0x7f80_0000 {
                let tolerance = 0x45_dc70;
                x87(cpu, mem, 0x0a_750d, &[0xd9, 0x44, 0x24, 0x04], Some(spill))?;
                x87(cpu, mem, 0x0a_7511, &[0xd9, 0xe1], None)?;
                let load = [0xd9, 0x05, 0x70, 0xdc, 0x45, 0x00];
                x87(cpu, mem, 0x0a_7513, &load, Some(tolerance))?;
                x87(cpu, mem, 0x0a_7519, &[0xdf, 0xf1], None)?;
                x87(cpu, mem, 0x0a_751b, &[0xdd, 0xd8], None)?;
                // `jbe`: CF or ZF.
                if cpu.eflags & 0x41 == 0 {
                    cpu.eax = cpu.edi;
                    return Ok(mem.call(cpu, 0x0a_0190, 0x0a_7526)?);
                }
            }
            false
        }
        0x0a_7526 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                dot(cpu, mem)?;
                push(cpu, mem, 0)?;
                sse(cpu, 0x0a_754c, SseOp::AddSs, 0, low(cpu, 1))?;
                return Ok(mem.call(cpu, 0x0a_0200, 0x0a_7555)?);
            }
            false
        }
        _ => {
            logic8(cpu, cpu.eax as u8);
            cpu.eax as u8 != 0
        }
    };
    cpu.eax = if passed { 1 } else { logic(cpu, 0) };
    release(cpu, 8);
    Ok(mem.ret(cpu, 0)?)
}

/// EAX a vector: 1 when every component is finite.
fn finite_vector(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    let vector = cpu.eax;
    let mut finite = true;
    for index in 0..3 {
        load(cpu, mem, 0, vector.wrapping_add(4 * index))?;
        store(cpu, mem, cpu.esp, 0)?;
        let value = mem.u32(cpu.esp)?;
        let exponent = not_finite(cpu, value);
        match index {
            0 => cpu.ecx = exponent,
            1 => cpu.edx = exponent,
            _ => cpu.eax = exponent,
        }
        if exponent == 0x7f80_0000 {
            finite = false;
            break;
        }
    }
    cpu.eax = if finite { 1 } else { logic(cpu, 0) };
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// Scales the vector at EAX down to the length on the stack when it is longer.
fn limit_vector(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    square_xy(cpu, mem, cpu.eax, 0x0a_75e2)?;
    cpu.xmm[2] = cpu.xmm[1];
    sse(cpu, 0x0a_75ed, SseOp::MulSs, 2, low(cpu, 1))?;
    load(cpu, mem, 1, cpu.esp.wrapping_add(8))?;
    sse(cpu, 0x0a_75f7, SseOp::AddSs, 0, low(cpu, 3))?;
    sse(cpu, 0x0a_75fb, SseOp::AddSs, 0, low(cpu, 2))?;
    cpu.xmm[2] = cpu.xmm[1];
    sse(cpu, 0x0a_7602, SseOp::MulSs, 2, low(cpu, 1))?;
    comiss(cpu, 0x0a_7606, 0, low(cpu, 2))?;
    let longer = cpu.eflags & 0x41 == 0;
    store(cpu, mem, cpu.esp, 0)?;
    if longer {
        let (spill, limit) = (cpu.esp, cpu.esp.wrapping_add(8));
        x87(cpu, mem, 0x0a_7610, &[0xd9, 0x04, 0x24], Some(spill))?;
        x87(cpu, mem, 0x0a_7613, &[0xd9, 0xfa], None)?;
        x87(cpu, mem, 0x0a_7615, &[0xd8, 0x7c, 0x24, 0x08], Some(limit))?;
        let x = cpu.eax;
        let (y, z) = (x.wrapping_add(4), x.wrapping_add(8));
        x87(cpu, mem, 0x0a_7619, &[0xd9, 0xc0], None)?;
        x87(cpu, mem, 0x0a_761b, &[0xd8, 0x08], Some(x))?;
        x87(cpu, mem, 0x0a_761d, &[0xd9, 0x18], Some(x))?;
        x87(cpu, mem, 0x0a_761f, &[0xd9, 0xc0], None)?;
        x87(cpu, mem, 0x0a_7621, &[0xd8, 0x48, 0x04], Some(y))?;
        x87(cpu, mem, 0x0a_7624, &[0xd9, 0x58, 0x04], Some(y))?;
        x87(cpu, mem, 0x0a_7627, &[0xd8, 0x48, 0x08], Some(z))?;
        x87(cpu, mem, 0x0a_762a, &[0xd9, 0x58, 0x08], Some(z))?;
        set_low(&mut cpu.eax, 1);
    } else {
        set_low(&mut cpu.eax, 0);
        logic8(cpu, 0);
    }
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

#[cfg(test)]
mod tests;
