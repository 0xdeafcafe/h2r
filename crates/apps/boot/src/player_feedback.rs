//! What the local players feel and are taught: training actions, screen
//! flashes, camera shake and controller rumble.
//!
//! Each body takes the program counter it runs from: the entry, or a
//! continuation after one of its calls. Scalar SSE goes through the reference
//! semantics and the FPU conversions through crates/recompiler/x87, so results,
//! status flags, #XM and #MF are retail's.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp::{self, AddSs, Comiss, Cvtsi2ss, Cvttss2si, DivSs, MulSs, SubSs, Ucomiss};
use ir::interp::{Cpu, X87};
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:player_feedback";
pub(crate) const NAME: &str = "Player feedback";

const PLAYERS: u32 = 0x4e_8c24;
const OBJECTS: u32 = 0x4e_0300;
const SCENARIO: u32 = 0x4e_0350;
const TAGS: u32 = 0x4e_3b44;
const OPTIONS: u32 = 0x4e_6948;
const CLOCK: u32 = 0x51_0c54;
/// The four local users' training records, `0x1b0` bytes each.
const TRAINING: u32 = 0x51_e9c0;
/// The player effect globals: the scripted fade, then four records.
const EFFECTS: u32 = 0x51_0c5c;
/// Set while the scripted fade is the engine's own.
const FADE_OWNED: u32 = 0x51_0c60;
const FADE_COLOR: u32 = 0x4e_8c28;
/// How two effects of each kind rank.
const PRIORITY: u32 = 0x46_8cec;
/// The rumble state, `0x88` bytes a local player.
const RUMBLE: u32 = 0x50_2120;
/// The controller ports' records, `0xc70` bytes each.
const PORTS: u32 = 0x54_e8e0;
/// The motor speeds sent to each port.
const MOTORS: u32 = 0x4e_6354;
const ONE: u32 = 0x45_dbc0;
const TICK: u32 = 0x45_dc6c;
const MOTOR_SCALE: u32 = 0x45_dca4;

const SAVE_PROFILES: u32 = 0x1e_75d0;
const TRAINS_TEAM: u32 = 0x1d_f560;
const FADE_OUT: u32 = 0x15_42a0;
const TRANSITION: u32 = 0x17_ca10;
const CLEAR_RUMBLE: u32 = 0x22_2d80;
const CURVE: u32 = 0x13_b390;

enum Trap {
    Memory(GuestFault),
    /// The guest exception or stop the instruction at `pc` raises, as the
    /// shim event generated code reports.
    Event {
        pc: u32,
        code: u32,
        arg: u32,
    },
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Exit = Result<TransferAbi, Trap>;
type Sse = Result<(), Trap>;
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
    site(0x15_38b0, 153, 0x0931_14fa_a935_5b0c, initialize_effects).calling(&[FADE_OUT, FADE_OUT], &[0x15_392b, 0x15_3941]),
    site(0x15_4220, 116, 0x8cf6_666e_9816_2b14, fade_in),
    site(0x15_42a0, 109, 0x4738_404b_d84a_6ad9, fade_out),
    site(0x15_4310, 456, 0xbfcf_cd2d_d44c_08a1, screen_flash).calling(&[TRANSITION, TRANSITION], &[0x15_43e4, 0x15_44a1]),
    site(0x15_4d70, 125, 0xf423_a670_d904_029b, update_screen_flash),
    site(0x15_5240, 154, 0x57fd_1977_8142_7074, update_camera_shake),
    site(0x1e_6980, 80, 0xc958_8067_0946_3838, submit_action),
    site(0x1e_6a80, 92, 0x8874_7b04_fa27_1f3e, initialize_training),
    site(0x1e_6ae0, 8, 0x75de_758b_a0a7_e164, dispose_training).calling(&[SAVE_PROFILES], &[0x1e_6ae7]),
    site(0x1e_6af0, 13, 0xa26d_c975_7005_bfe0, save_game_training).calling(&[SAVE_PROFILES], &[]),
    site(0x1e_8fa0, 207, 0x91ba_40b1_18a6_81b1, notify_kill).calling(&[TRAINS_TEAM], &[0x1e_9004]),
    site(0x1e_9070, 59, 0x8a91_e039_4f99_f0b6, notify_grenade_pickup),
    site(0x22_2a60, 5, 0x12ec_2072_008d_31da, dispose_rumble).calling(&[CLEAR_RUMBLE], &[]),
    site(0x22_2cb0, 198, 0x8803_e4cb_0f19_12b8, rumble_impulse),
    site(0x22_2d80, 265, 0xe58e_ad60_757e_14c8, clear_rumble),
    site(0x22_2e90, 495, 0xe9ce_afef_a1db_dd7a, calculate_rumble).calling(&[CURVE], &[0x22_2f6f]),
];

fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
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

fn cmp8(cpu: &mut CpuAbi, a: u32, b: u8) {
    sub_flags(cpu, a, b.into(), 8);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let (carry, known) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, a, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | known;
    a.wrapping_sub(1)
}

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

/// `imul r32, r32, imm`.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let over = i64::from(wide as i32) != wide;
    cpu.eflags = cpu.eflags & !STATUS | if over { CF | OF } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined | CF | OF) & !(PF | AF | ZF | SF);
    wide as u32
}

fn low(reg: &mut u32, byte: u8) {
    *reg = *reg & !0xff | u32::from(byte);
}

fn low16(reg: &mut u32, half: u16) {
    *reg = *reg & !0xffff | u32::from(half);
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn signed16(mem: &Guest, address: u32) -> Result<u32, GuestFault> {
    Ok(mem.u16(address)? as i16 as u32)
}

fn stride(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

fn rep_stos(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = at(cpu.edi, stride(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

fn rep_movs(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        let word = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, word)?;
        cpu.esi = at(cpu.esi, stride(cpu));
        cpu.edi = at(cpu.edi, stride(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

fn ss(cpu: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[register]) as u32
}

/// `movss` from memory: the upper lanes are cleared.
fn load_ss(cpu: &mut CpuAbi, register: usize, value: u32) {
    cpu.xmm[register] = u128::from(value).to_le_bytes();
}

fn reference(cpu: &mut CpuAbi, pc: u32, op: SseOp, args: &[u128]) -> Result<u128, Trap> {
    ir::interp::sse_op(&mut cpu.mxcsr, op, args).map_err(|_| Trap::Event {
        pc,
        code: ShimEvent::SIMD_EXCEPTION,
        arg: 0,
    })
}

/// The scalar instruction `op register, source` at `pc`.
fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Sse {
    let destination = u128::from_le_bytes(cpu.xmm[register]);
    let result = reference(cpu, pc, op, &[destination, source.into()])?;
    cpu.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// `comiss` or `ucomiss`. Answers the flags it leaves.
fn compare(cpu: &mut CpuAbi, pc: u32, op: SseOp, a: usize, b: u32) -> Result<u32, Trap> {
    let args = [u128::from(ss(cpu, a)), b.into()];
    let flags = reference(cpu, pc, op, &args)? as u32;
    cpu.eflags = cpu.eflags & !STATUS | flags;
    cpu.eflags_defined |= STATUS;
    Ok(flags)
}

/// `comiss a, b` then `ja`.
fn above(cpu: &mut CpuAbi, pc: u32, a: usize, b: u32) -> Result<bool, Trap> {
    Ok(compare(cpu, pc, Comiss, a, b)? & (CF | ZF) == 0)
}

/// Guest memory for `recomp::x87`, keeping the fault of a failed access.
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

/// `fld dword [esp+..]; fistp dword [esp+..]`, four bytes each, the
/// `fistp` at `pc`. crates/recompiler/x87 runs them, so stack faults and
/// pending and unmasked exceptions leave what generated code leaves. Only the
/// x87 state and the destination change.
fn fistp_single(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Sse {
    let x = &cpu.x87;
    let mut fpu = Cpu {
        x87: X87 {
            st: x.st,
            control: x.control,
            status: x.status,
            tag: x.tag,
            opcode: x.opcode,
            instruction_pointer: x.instruction_pointer,
            data_pointer: x.data_pointer,
            instruction_selector: x.instruction_selector,
            data_selector: x.data_selector,
        },
        ..Cpu::default()
    };
    fpu.gpr[4] = cpu.esp;
    for (address, opcode) in [(pc - 4, 0x144), (pc, 0x35c)] {
        let mut bytes = [0; 4];
        mem.read_bytes(address, &mut bytes, 1)?;
        let ins = Decoder::with_ip(32, &bytes, address.into(), DecoderOptions::NONE).decode();
        let mut operands = Operands(mem, None);
        if recomp::x87::exec(&mut fpu, &mut operands, &ins).is_err() {
            if let Some(fault) = operands.1 {
                return Err(Trap::Memory(fault));
            }
            // A helper that refuses leaves the state as it was: an exception
            // was already pending, or it is an unmasked overflow, underflow or
            // precision one, which generated code stops on.
            let (code, arg) = if cpu.x87.status & 0x80 != 0 {
                (ShimEvent::FP_ERROR, cpu.x87.status.into())
            } else {
                (ShimEvent::UNMODELLED, 0)
            };
            return Err(Trap::Event {
                pc: address,
                code,
                arg,
            });
        }
        let x = &fpu.x87;
        cpu.x87.st = x.st;
        cpu.x87.status = x.status;
        cpu.x87.tag = x.tag;
        cpu.x87.opcode = opcode;
        cpu.x87.instruction_pointer = address;
        cpu.x87.instruction_selector = GUEST_CS;
        cpu.x87.data_pointer = cpu.esp.wrapping_add(ins.memory_displacement32());
        cpu.x87.data_selector = GUEST_DS;
    }
    Ok(())
}

/// The record at `eax`: three tick stamps and one more, to overwrite the
/// oldest.
fn submit_action(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.ecx = mem.u32(cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = 0;
    for (slot, offset) in [(1, 8), (2, 0x10)] {
        cpu.esi = mem.u32(at(cpu.eax, offset))?;
        if (cpu.esi as i32) < cpu.ecx as i32 {
            (cpu.edx, cpu.ecx) = (slot, cpu.esi);
        }
    }
    let last = mem.u32(at(cpu.eax, 0x18))?;
    cmp(cpu, last, cpu.ecx);
    cpu.esi = pop(cpu, mem)?;
    if (last as i32) < cpu.ecx as i32 {
        cpu.edx = 3;
    }
    cpu.ecx = mem.u32(CLOCK)?;
    cpu.ecx = mem.u32(at(cpu.ecx, 8))?;
    let record = at(cpu.eax, cpu.edx.wrapping_mul(8));
    mem.set_u32(record, cpu.ecx)?;
    low16(&mut cpu.ecx, mem.u16(at(cpu.esp, 4))?);
    mem.set_u16(at(record, 4), cpu.ecx as u16)?;
    low16(&mut cpu.ecx, mem.u8(at(cpu.esp, 8))?.into());
    mem.set_u16(at(record, 6), cpu.ecx as u16)?;
    Ok(mem.ret(cpu, 8)?)
}

fn initialize_training(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.edx = mem.u32(TRAINING)?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = 0;
    cpu.ecx = 0x1b2;
    cpu.edi = cpu.edx;
    rep_stos(cpu, mem)?;
    cpu.eax = u32::MAX;
    mem.set_u8(at(cpu.edx, 0x6c5), 1)?;
    for offset in [0x80, 0x190, 0x230, 0x340, 0x3e0, 0x4f0, 0x590, 0x6a0] {
        mem.set_u32(at(cpu.edx, offset), cpu.eax)?;
    }
    cpu.eax = zero(cpu);
    mem.set_u32(at(cpu.edx, 0x6c0), cpu.eax)?;
    mem.set_u8(at(cpu.edx, 0x6c4), 0)?;
    cpu.edi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn dispose_training(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1e_6ae0 {
        push(cpu, mem, 1)?;
        return Ok(mem.call(cpu, SAVE_PROFILES, 0x1e_6ae7)?);
    }
    Ok(mem.ret(cpu, 0)?)
}

fn save_game_training(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    mem.set_u32(at(cpu.esp, 4), 0)?;
    Ok(TransferAbi::jump(SAVE_PROFILES))
}

/// Notes the kill's training kind on the victim's local user.
fn notify_kill(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1e_8fa0 {
        cpu.eax = imul(cpu, cpu.eax & 0xffff, 0x21c);
        push(cpu, mem, cpu.ebx)?;
        low(&mut cpu.ebx, cpu.edx as u8);
        cpu.edx = mem.u32(PLAYERS)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(at(cpu.edx, 0x44))?;
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(at(cpu.edx, 0x44))?;
        cpu.eax = add(cpu, cpu.eax, cpu.esi);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = signed16(mem, at(cpu.eax, 0x28))?;
        cpu.ecx &= 0xffff;
        cmp(cpu, cpu.edi, u32::MAX);
        cpu.ecx = cpu.ecx.wrapping_mul(3);
        cpu.esi = mem.u32(at(cpu.edx, cpu.ecx.wrapping_mul(4).wrapping_add(8)))?;
        if cpu.edi != u32::MAX {
            low(&mut cpu.ecx, mem.u8(at(cpu.esi, 0xaa))?);
            cpu.edx = 1 << (cpu.ecx & 31);
            if test8(cpu, cpu.edx & 3) != 0 {
                let team = mem.u8(at(cpu.eax, 0xc0))? as i8 as u16;
                low16(&mut cpu.ecx, team);
                let index = mem.u16(at(cpu.esi, 0x138))?;
                low16(&mut cpu.esi, index);
                return Ok(mem.call(cpu, TRAINS_TEAM, 0x1e_9004)?);
            }
        }
    } else if test8(cpu, cpu.eax) != 0 {
        cpu.esi = mem.u32(TRAINING)?;
        cpu.edi = imul(cpu, cpu.edi, 0x1b0);
        let kind = cpu.ebx as u8 & 0x3f;
        low(&mut cpu.ebx, kind);
        low(&mut cpu.eax, kind);
        cpu.edi = add(cpu, cpu.edi, cpu.esi);
        note_kind(cpu, mem, kind)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn note_kind(cpu: &mut CpuAbi, mem: &mut Guest, kind: u8) -> Result<(), GuestFault> {
    let al = u32::from(kind);
    let is = |cpu: &mut CpuAbi, value: u8| {
        cmp8(cpu, al, value);
        kind == value
    };
    if is(cpu, 0x15) || is(cpu, 0x16) {
        cpu.ecx = mem.u32(CLOCK)?;
        low(&mut cpu.edx, mem.u8(at(cpu.ecx, 2))?);
        return mem.set_u8(at(cpu.edi, 0x198), cpu.edx as u8);
    }
    if is(cpu, 3) {
        cpu.eax = mem.u32(CLOCK)?;
        low(&mut cpu.ecx, mem.u8(at(cpu.eax, 2))?);
        return mem.set_u8(at(cpu.edi, 0x199), cpu.ecx as u8);
    }
    cmp8(cpu, al, 5);
    let mut noted = false;
    if kind >= 5 {
        cmp8(cpu, al, 0x13);
        noted = kind <= 0x13;
    }
    if !noted {
        cmp8(cpu, al, 0x27);
        if kind >= 0x27 {
            cmp8(cpu, al, 0x28);
            noted = kind <= 0x28;
        }
    }
    if noted {
        cpu.edx = mem.u32(CLOCK)?;
        low(&mut cpu.eax, mem.u8(at(cpu.edx, 2))?);
        mem.set_u8(at(cpu.edi, 0x19a), cpu.eax as u8)?;
    }
    Ok(())
}

fn notify_grenade_pickup(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
    cpu.eax = (cpu.eax & 0xffff).wrapping_mul(0x21c);
    cpu.eax = signed16(mem, at(cpu.eax, cpu.edx.wrapping_add(0x28)))?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.ecx = mem.u32(CLOCK)?;
        cpu.eax = imul(cpu, cpu.eax, 0x1b0);
        low(&mut cpu.edx, mem.u8(at(cpu.ecx, 2))?);
        cpu.ecx = mem.u32(TRAINING)?;
        mem.set_u8(at(cpu.eax, cpu.ecx.wrapping_add(0x19b)), cpu.edx as u8)?;
    }
    Ok(mem.ret(cpu, 0)?)
}

fn initialize_effects(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x15_38b0 {
        mem.set_u8(FADE_OWNED, 1)?;
        return Ok(mem.ret(cpu, 0)?);
    }
    cpu.edx = mem.u32(EFFECTS)?;
    cpu.eax = 0;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.edx;
    cpu.ecx = 0xac;
    rep_stos(cpu, mem)?;
    cpu.eax = mem.u32(CLOCK)?;
    mem.set_u16(at(cpu.edx, 4), 0xffff)?;
    cpu.ecx = mem.u32(at(cpu.eax, 8))?;
    mem.set_u32(at(cpu.edx, 0x2c), cpu.ecx)?;
    cpu.edx = mem.u32(0x46_8718)?;
    cpu.eax = mem.u32(cpu.edx)?;
    cpu.ecx = mem.u32(at(cpu.edx, 4))?;
    cpu.edx = mem.u32(at(cpu.edx, 8))?;
    mem.set_u32(FADE_COLOR, cpu.eax)?;
    cpu.eax = mem.u32(OPTIONS)?;
    mem.set_u32(FADE_COLOR + 4, cpu.ecx)?;
    let mode = mem.u32(at(cpu.eax, 8))?;
    cmp(cpu, mode, 1);
    mem.set_u8(FADE_OWNED, 0)?;
    mem.set_u32(FADE_COLOR + 8, cpu.edx)?;
    cpu.edi = pop(cpu, mem)?;
    if mode != 1 {
        return Ok(mem.ret(cpu, 0)?);
    }
    cpu.ecx = mem.u32(SCENARIO)?;
    low(&mut cpu.eax, mem.u8(at(cpu.ecx, 0x12))?);
    let (seconds, resume) = if (test8(cpu, cpu.eax) as i8) < 0 {
        load_ss(cpu, 0, mem.u32(ONE)?);
        (1f32.to_bits(), 0x15_392b)
    } else {
        cpu.xmm[0] = [0; 16];
        (0, 0x15_3941)
    };
    push(cpu, mem, seconds)?;
    push(cpu, mem, seconds)?;
    cpu.eax = zero(cpu);
    Ok(mem.call(cpu, FADE_OUT, resume)?)
}

/// The scripted fade from the colour in `xmm0..` over the stack's seconds:
/// `fistp` is its conversion's address.
fn start_fade(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, fistp: u32) -> Sse {
    cpu.ecx = mem.u32(CLOCK)?;
    cpu.edx = signed16(mem, at(cpu.ecx, 2))?;
    mem.set_u32(FADE_COLOR, ss(cpu, 0))?;
    load_ss(cpu, 0, mem.u32(at(cpu.esp, 4))?);
    mem.set_u32(FADE_COLOR + 4, ss(cpu, 0))?;
    load_ss(cpu, 0, mem.u32(at(cpu.esp, 8))?);
    cpu.eax = cpu.eax as u16 as i16 as u32;
    mem.set_u32(FADE_COLOR + 8, ss(cpu, 0))?;
    sse(cpu, pc + 0x31, Cvtsi2ss, 0, cpu.eax)?;
    sse(cpu, pc + 0x35, MulSs, 0, mem.u32(TICK)?)?;
    sse(cpu, pc + 0x3d, Cvtsi2ss, 1, cpu.edx)?;
    sse(cpu, pc + 0x41, MulSs, 0, ss(cpu, 1))?;
    mem.set_u32(at(cpu.esp, 4), ss(cpu, 0))?;
    fistp_single(cpu, mem, fistp)?;
    cpu.eax = mem.u32(EFFECTS)?;
    low16(&mut cpu.edx, mem.u16(at(cpu.esp, 8))?);
    mem.set_u16(at(cpu.eax, 4), cpu.edx as u16)?;
    Ok(())
}

fn fade_in(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    start_fade(cpu, mem, pc, 0x15_426f)?;
    low(&mut cpu.edx, 0);
    zero(cpu);
    mem.set_u8(at(cpu.eax, 6), 0)?;
    cpu.ecx = mem.u32(at(cpu.ecx, 8))?;
    mem.set_u32(cpu.eax, cpu.ecx)?;
    mem.set_u8(FADE_OWNED, 0)?;
    Ok(mem.ret(cpu, 8)?)
}

fn fade_out(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    start_fade(cpu, mem, pc, 0x15_42ef)?;
    mem.set_u8(at(cpu.eax, 6), 1)?;
    cpu.ecx = mem.u32(at(cpu.ecx, 8))?;
    mem.set_u32(cpu.eax, cpu.ecx)?;
    Ok(mem.ret(cpu, 8)?)
}

/// `0x154396`: the scripted fade's strength after its colour.
fn fade_strength(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    load_ss(cpu, 1, mem.u32(ONE)?);
    mem.set_u32(at(cpu.esi, 8), ss(cpu, 1))?;
    low16(&mut cpu.eax, mem.u16(at(cpu.edi, 4))?);
    let ticks = cpu.eax as u16 as i16;
    // `test ax,ax`.
    logic_flags(cpu, ticks as u32);
    if ticks <= 0 {
        cpu.xmm[0] = cpu.xmm[1];
        return finish_fade(cpu, mem);
    }
    cpu.ecx = mem.u32(CLOCK)?;
    cpu.edx = mem.u32(at(cpu.ecx, 8))?;
    cpu.ecx = mem.u32(cpu.edi)?;
    cpu.eax = ticks as u32;
    cpu.edx = cpu.edx.wrapping_sub(cpu.ecx);
    sse(cpu, 0x15_43bc, Cvtsi2ss, 0, cpu.edx)?;
    sse(cpu, 0x15_43c0, Cvtsi2ss, 3, cpu.eax)?;
    sse(cpu, 0x15_43c4, DivSs, 0, ss(cpu, 3))?;
    if above(cpu, 0x15_43c8, 2, ss(cpu, 0))? {
        cpu.xmm[0] = cpu.xmm[2];
    } else if above(cpu, 0x15_43d2, 0, ss(cpu, 1))? {
        cpu.xmm[0] = cpu.xmm[1];
    }
    cpu.eax = 5;
    Ok(mem.call(cpu, TRANSITION, 0x15_43e4)?)
}

fn finish_fade(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    mem.set_u32(at(cpu.esi, 4), ss(cpu, 0))?;
    low(&mut cpu.eax, mem.u8(at(cpu.edi, 6))?);
    if test8(cpu, cpu.eax) == 0 {
        cpu.xmm[3] = cpu.xmm[1];
        sse(cpu, 0x15_4403, SubSs, 3, ss(cpu, 0))?;
        mem.set_u32(at(cpu.esi, 4), ss(cpu, 3))?;
    }
    if above(cpu, 0x15_440c, 2, mem.u32(at(cpu.esi, 4))?)? {
        cpu.xmm[1] = cpu.xmm[2];
    } else {
        load_ss(cpu, 0, mem.u32(at(cpu.esi, 4))?);
        if !above(cpu, 0x15_4421, 0, ss(cpu, 1))? {
            cpu.xmm[1] = cpu.xmm[0];
        }
    }
    mem.set_u32(at(cpu.esi, 4), ss(cpu, 1))?;
    cpu.edi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// `0x154430`: local player `eax`'s own flash.
fn player_flash(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return end_flash(cpu, mem);
    }
    cpu.ecx = cpu.eax.wrapping_mul(5) << 5;
    let record = at(cpu.ecx, cpu.edi);
    let ticks = mem.u16(at(record, 0xae))?;
    sub_flags(cpu, ticks.into(), 0, 16);
    cpu.edi = at(record, 0x30);
    if ticks as i16 <= 0 && test8(cpu, u32::from(mem.u8(at(cpu.edi, 0x88))?) & 1) == 0 {
        return end_flash(cpu, mem);
    }
    cpu.edx = signed16(mem, at(cpu.edi, 0x18))?;
    cpu.eax = signed16(mem, at(PRIORITY, cpu.edx.wrapping_mul(2)))?;
    mem.set_u32(cpu.esi, cpu.eax)?;
    cpu.ecx = at(cpu.edi, 0x28);
    cpu.eax = mem.u32(cpu.ecx)?;
    cpu.edx = at(cpu.esi, 8);
    mem.set_u32(cpu.edx, cpu.eax)?;
    for offset in [4, 8] {
        cpu.eax = mem.u32(at(cpu.ecx, offset))?;
        mem.set_u32(at(cpu.edx, offset), cpu.eax)?;
    }
    cpu.ecx = mem.u32(at(cpu.ecx, 0xc))?;
    mem.set_u32(at(cpu.edx, 0xc), cpu.ecx)?;
    load_ss(cpu, 0, mem.u32(at(cpu.edi, 0x1c))?);
    if above(cpu, 0x15_4486, 0, ss(cpu, 2))? {
        cpu.edx = signed16(mem, at(cpu.edi, 0x7e))?;
        low16(&mut cpu.eax, mem.u16(at(cpu.edi, 0x20))?);
        sse(cpu, 0x15_4493, Cvtsi2ss, 0, cpu.edx)?;
        sse(cpu, 0x15_4497, DivSs, 0, mem.u32(at(cpu.edi, 0x1c))?)?;
        return Ok(mem.call(cpu, TRANSITION, 0x15_44a1)?);
    }
    cpu.eax = mem.u32(at(cpu.edi, 0x24))?;
    mem.set_u32(at(cpu.esi, 4), cpu.eax)?;
    clamp_flash(cpu, mem)
}

fn clamp_flash(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    if !above(cpu, 0x15_44b6, 2, mem.u32(at(cpu.esi, 4))?)? {
        load_ss(cpu, 0, mem.u32(at(cpu.esi, 4))?);
        load_ss(cpu, 2, mem.u32(ONE)?);
        if !above(cpu, 0x15_44c9, 0, ss(cpu, 2))? {
            cpu.xmm[2] = cpu.xmm[0];
        }
    }
    mem.set_u32(at(cpu.esi, 4), ss(cpu, 2))?;
    end_flash(cpu, mem)
}

fn end_flash(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// The screen flash of local player `eax` into the record at `esi`.
fn screen_flash(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x15_4310 => {
            cpu.xmm[2] = [0; 16];
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(EFFECTS)?;
            mem.set_u32(at(cpu.esi, 4), 0)?;
            let ticks = mem.u16(at(cpu.edi, 4))?;
            sub_flags(cpu, ticks.into(), 0xffff, 16);
            if ticks == 0xffff {
                return player_flash(cpu, mem);
            }
            low(&mut cpu.eax, mem.u8(FADE_OWNED)?);
            test8(cpu, cpu.eax);
            let owned = cpu.eax as u8 != 0;
            mem.set_u32(cpu.esi, 1)?;
            if !owned {
                cpu.eax = mem.u32(FADE_COLOR)?;
                cpu.ecx = mem.u32(FADE_COLOR + 4)?;
                cpu.edx = at(cpu.esi, 0xc);
                mem.set_u32(cpu.edx, cpu.eax)?;
                cpu.eax = mem.u32(FADE_COLOR + 8)?;
                mem.set_u32(at(cpu.edx, 4), cpu.ecx)?;
                mem.set_u32(at(cpu.edx, 8), cpu.eax)?;
                return fade_strength(cpu, mem);
            }
            cpu.eax = mem.u32(SCENARIO)?;
            low(&mut cpu.ecx, mem.u8(at(cpu.eax, 0x12))?);
            if (test8(cpu, cpu.ecx) as i8) < 0 {
                cpu.edx = mem.u32(0x46_8710)?;
                cpu.eax = mem.u32(cpu.edx)?;
                cpu.ecx = at(cpu.esi, 0xc);
                mem.set_u32(cpu.ecx, cpu.eax)?;
                cpu.eax = mem.u32(at(cpu.edx, 4))?;
                mem.set_u32(at(cpu.ecx, 4), cpu.eax)?;
                cpu.edx = mem.u32(at(cpu.edx, 8))?;
                mem.set_u32(at(cpu.ecx, 8), cpu.edx)?;
            } else {
                cpu.ecx = mem.u32(0x46_8718)?;
                cpu.edx = mem.u32(cpu.ecx)?;
                cpu.eax = at(cpu.esi, 0xc);
                mem.set_u32(cpu.eax, cpu.edx)?;
                cpu.edx = mem.u32(at(cpu.ecx, 4))?;
                mem.set_u32(at(cpu.eax, 4), cpu.edx)?;
                cpu.ecx = mem.u32(at(cpu.ecx, 8))?;
                mem.set_u32(at(cpu.eax, 8), cpu.ecx)?;
            }
            fade_strength(cpu, mem)
        }
        0x15_43e4 => {
            load_ss(cpu, 1, mem.u32(ONE)?);
            cpu.xmm[2] = [0; 16];
            finish_fade(cpu, mem)
        }
        _ => {
            sse(cpu, 0x15_44a1, MulSs, 0, mem.u32(at(cpu.edi, 0x24))?)?;
            cpu.xmm[2] = [0; 16];
            mem.set_u32(at(cpu.esi, 4), ss(cpu, 0))?;
            clamp_flash(cpu, mem)
        }
    }
}

/// Replaces the record's flash with the one at `ecx` when it ranks higher or
/// the current one has faded below it.
fn update_screen_flash(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.edx = mem.u32(CLOCK)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    low16(&mut cpu.ecx, mem.u16(at(cpu.eax, 0x1a))?);
    let rank = mem.u16(at(cpu.esi, 2))?;
    sub_flags(cpu, cpu.ecx, rank.into(), 16);
    let mut consider = cpu.ecx as u16 as i16 <= rank as i16;
    if !consider {
        cpu.ecx = signed16(mem, at(cpu.eax, 0x7e))?;
        sse(cpu, 0x15_4d87, Cvtsi2ss, 0, cpu.ecx)?;
        sse(cpu, 0x15_4d8b, MulSs, 0, mem.u32(at(cpu.edx, 4))?)?;
        consider = !above(cpu, 0x15_4d90, 0, mem.u32(at(cpu.esi, 4))?)?;
    }
    if consider {
        cpu.ecx = signed16(mem, cpu.esi)?;
        let kind = mem.u16(at(PRIORITY, cpu.ecx.wrapping_mul(2)))?;
        sub_flags(cpu, kind.into(), 0, 16);
        if kind != 0 {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = at(cpu.eax, 0x18);
            cpu.ecx = 8;
            rep_movs(cpu, mem)?;
            cpu.edx = signed16(mem, at(cpu.edx, 2))?;
            sse(cpu, 0x15_4db3, Cvtsi2ss, 0, cpu.edx)?;
            sse(cpu, 0x15_4db7, MulSs, 0, mem.u32(at(cpu.eax, 0x1c))?)?;
            let args = [u128::from(ss(cpu, 0))];
            cpu.ecx = reference(cpu, 0x15_4dbc, Cvttss2si, &args)? as u32;
            mem.set_u16(at(cpu.eax, 0x7e), cpu.ecx as u16)?;
            low(&mut cpu.ecx, mem.u8(at(cpu.eax, 0x88))?);
            mem.set_u32(at(cpu.eax, 0x1c), ss(cpu, 0))?;
            load_ss(cpu, 0, mem.u32(at(cpu.eax, 0x24))?);
            sse(cpu, 0x15_4dd4, MulSs, 0, mem.u32(at(cpu.esp, 0xc))?)?;
            let flags = cpu.ecx as u8 | 1;
            low(&mut cpu.ecx, flags);
            test8(cpu, flags.into());
            mem.set_u32(at(cpu.eax, 0x24), ss(cpu, 0))?;
            mem.set_u8(at(cpu.eax, 0x88), flags)?;
            cpu.edi = pop(cpu, mem)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn update_camera_shake(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(CLOCK)?;
    load_ss(cpu, 0, mem.u32(at(cpu.ebx, 4))?);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = signed16(mem, at(cpu.eax, 0x82))?;
    sse(cpu, 0x15_5257, Cvtsi2ss, 1, cpu.ecx)?;
    sse(cpu, 0x15_525b, MulSs, 0, ss(cpu, 1))?;
    load_ss(cpu, 1, mem.u32(cpu.esi)?);
    let stronger = above(cpu, 0x15_5263, 1, ss(cpu, 0))?;
    load_ss(cpu, 1, mem.u32(at(cpu.esp, 0x10))?);
    let replace = stronger
        || above(cpu, 0x15_526e, 1, mem.u32(at(cpu.eax, 0x98))?)?
        || (compare(cpu, 0x15_5277, Comiss, 1, mem.u32(at(cpu.eax, 0x98))?)? & CF == 0 && {
            load_ss(cpu, 2, mem.u32(cpu.esi)?);
            above(cpu, 0x15_5284, 2, ss(cpu, 0))?
        });
    if replace {
        cpu.edx = at(cpu.eax, 0x50);
        push(cpu, mem, cpu.edi)?;
        cpu.ecx = 7;
        cpu.edi = cpu.edx;
        rep_movs(cpu, mem)?;
        mem.set_u32(at(cpu.eax, 0x98), ss(cpu, 1))?;
        cpu.ecx = signed16(mem, at(cpu.ebx, 2))?;
        sse(cpu, 0x15_52a2, Cvtsi2ss, 0, cpu.ecx)?;
        sse(cpu, 0x15_52a6, MulSs, 0, mem.u32(cpu.edx)?)?;
        mem.set_u32(at(cpu.esp, 0x14), ss(cpu, 0))?;
        fistp_single(cpu, mem, 0x15_52b4)?;
        low(&mut cpu.ecx, mem.u8(at(cpu.eax, 0x88))?);
        low16(&mut cpu.edx, mem.u16(at(cpu.esp, 0xc))?);
        let flags = cpu.ecx as u8 | 4;
        low(&mut cpu.ecx, flags);
        test8(cpu, flags.into());
        mem.set_u16(at(cpu.eax, 0x82), cpu.edx as u16)?;
        mem.set_u8(at(cpu.eax, 0x88), flags)?;
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn dispose_rumble(_: &mut CpuAbi, _: &mut Guest, _: u32) -> Exit {
    Ok(TransferAbi::jump(CLEAR_RUMBLE))
}

/// Takes the rumble slot of player `eax` with the least left to play.
fn rumble_impulse(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cmp(cpu, cpu.esi, u32::MAX);
    if cpu.esi != u32::MAX {
        cmp(cpu, cpu.edi, u32::MAX);
    }
    if cpu.esi != u32::MAX && cpu.edi != u32::MAX {
        cpu.ecx = mem.u32(RUMBLE)?;
        cpu.eax = imul(cpu, cpu.eax, 0x88);
        load_ss(cpu, 0, mem.u32(at(cpu.eax, cpu.ecx.wrapping_add(0x60)))?);
        load_ss(cpu, 1, mem.u32(at(cpu.eax, cpu.ecx.wrapping_add(0x64)))?);
        cpu.eax = add(cpu, cpu.eax, cpu.ecx);
        cpu.ecx = zero(cpu);
        for slot in 1..8 {
            if slot > 1 {
                load_ss(cpu, 1, mem.u32(at(cpu.eax, 0x60 + 4 * slot))?);
            }
            if above(cpu, 0x22_2cde + 0x12 * (slot - 1), 1, ss(cpu, 0))? {
                cpu.ecx = slot;
                if slot < 7 {
                    cpu.xmm[0] = cpu.xmm[1];
                }
            }
        }
        load_ss(cpu, 0, mem.u32(at(cpu.esp, 4))?);
        cpu.edx = cpu.ecx.wrapping_mul(3);
        cpu.edx = at(cpu.eax, cpu.edx.wrapping_mul(4));
        mem.set_u32(at(cpu.edx, 8), ss(cpu, 0))?;
        cpu.xmm[0] = [0; 16];
        mem.set_u32(cpu.edx, cpu.esi)?;
        mem.set_u32(at(cpu.edx, 4), cpu.edi)?;
        mem.set_u32(at(cpu.eax, cpu.ecx.wrapping_mul(4).wrapping_add(0x60)), 0)?;
    }
    Ok(mem.ret(cpu, 4)?)
}

fn clear_rumble(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = mem.u32(RUMBLE)?;
    load_ss(cpu, 0, mem.u32(ONE)?);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = 0;
    cpu.edi = cpu.edx;
    cpu.ecx = 0x8b;
    rep_stos(cpu, mem)?;
    cpu.esi = at(cpu.edx, 8);
    cpu.edi = 4;
    cpu.edx = u32::MAX;
    while cpu.edi != 0 {
        cpu.eax = cpu.esi;
        cpu.ecx = 8;
        while cpu.ecx != 0 {
            mem.set_u32(cpu.eax.wrapping_sub(8), cpu.edx)?;
            mem.set_u32(cpu.eax.wrapping_sub(4), cpu.edx)?;
            mem.set_u32(cpu.eax, ss(cpu, 0))?;
            cpu.eax = at(cpu.eax, 0xc);
            cpu.ecx -= 1;
        }
        cpu.esi = at(cpu.esi, 0x88);
        cpu.edi -= 1;
    }
    // A port that is in use clears the frame's byte, which `pop ecx` reads.
    let flag = |cpu: &mut CpuAbi, mem: &mut Guest, port: u32| -> Result<(), GuestFault> {
        cpu.ecx = mem.u32(at(PORTS + 0x114, port * 0xc70))? >> 1;
        let byte = !(cpu.ecx as u8) & 1;
        low(&mut cpu.ecx, byte);
        test8(cpu, byte.into());
        mem.set_u8(at(cpu.esp, 3), byte)
    };
    cpu.eax = mem.u32(PORTS)? >> 4;
    let mut used = test8(cpu, cpu.eax & 1) != 0;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    // `[esp+3]` is the top byte of the pushed `ecx`.
    if used {
        flag(cpu, mem, 0)?;
    }
    for port in 1..4 {
        cpu.edx = mem.u32(at(PORTS, port * 0xc70))?;
        cpu.eax = 0;
        cpu.edx >>= 4;
        used = test8(cpu, cpu.edx & 1) != 0;
        let motors = MOTORS + 4 * (port - 1);
        mem.set_u16(motors, 0)?;
        mem.set_u16(motors + 2, 0)?;
        if used {
            flag(cpu, mem, port)?;
        }
    }
    mem.set_u16(MOTORS + 12, 0)?;
    mem.set_u16(MOTORS + 14, 0)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// `0x222f27`: the two motors' curves of one slot, up to the next call.
fn curve(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        load_ss(cpu, 3, mem.u32(cpu.ebx)?);
        if above(cpu, 0x22_2f2b, 3, ss(cpu, 0))? {
            cpu.xmm[1] = [0; 16];
            sse(cpu, 0x22_2f33, DivSs, 0, ss(cpu, 3))?;
            if above(cpu, 0x22_2f37, 1, ss(cpu, 0))? {
                mem.set_u32(at(cpu.esp, 0x10), ss(cpu, 1))?;
            } else {
                load_ss(cpu, 1, mem.u32(ONE)?);
                let over = above(cpu, 0x22_2f4c, 0, ss(cpu, 1))?;
                mem.set_u32(at(cpu.esp, 0x10), ss(cpu, 1))?;
                if !over {
                    mem.set_u32(at(cpu.esp, 0x10), ss(cpu, 0))?;
                }
            }
            cpu.eax = mem.u32(at(cpu.esp, 0x10))?;
            push(cpu, mem, 1f32.to_bits())?;
            push(cpu, mem, cpu.eax)?;
            cpu.edi = at(cpu.ebx, 4);
            return Ok(mem.call(cpu, CURVE, 0x22_2f6f)?);
        }
        if !next_motor(cpu) {
            return next_slot(cpu, mem);
        }
    }
}

fn next_motor(cpu: &mut CpuAbi) -> bool {
    cpu.esi = cpu.esi.wrapping_add(1);
    cpu.ebx = add(cpu, cpu.ebx, 0xc);
    cmp(cpu, cpu.esi, 2);
    (cpu.esi as i32) < 2
}

/// `0x222f9b` on to the next of the eight slots, or the motor words.
fn next_slot(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = mem.u32(at(cpu.esp, 0x14))?;
    cpu.eax = mem.u32(at(cpu.esp, 0x18))?;
    cpu.edx = add(cpu, cpu.edx, 4);
    cpu.ebp = add(cpu, cpu.ebp, 0xc);
    cpu.eax = dec(cpu, cpu.eax);
    mem.set_u32(at(cpu.esp, 0x14), cpu.edx)?;
    mem.set_u32(at(cpu.esp, 0x18), cpu.eax)?;
    if cpu.eax != 0 {
        slot(cpu, mem)
    } else {
        motor_words(cpu, mem)
    }
}

/// `0x222ed0`: one playing slot, or the next.
fn slot(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(cpu.ebp.wrapping_sub(4))?;
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx == u32::MAX {
        return next_slot(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.ebp)?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return next_slot(cpu, mem);
    }
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = (cpu.ecx & 0xffff) << 4;
    test(cpu, cpu.eax);
    cpu.ecx = mem.u32(at(cpu.ecx, cpu.edx.wrapping_add(8)))?;
    cpu.edx = mem.u32(at(cpu.esp, 0x14))?;
    load_ss(cpu, 0, mem.u32(cpu.edx)?);
    mem.set_u32(at(cpu.esp, 0x1c), ss(cpu, 0))?;
    if (cpu.eax as i32) < 0 {
        return next_slot(cpu, mem);
    }
    let count = mem.u32(at(cpu.ecx, 0x6c))?;
    cmp(cpu, cpu.eax, count);
    if cpu.eax as i32 >= count as i32 {
        return next_slot(cpu, mem);
    }
    cpu.edx = mem.u32(at(cpu.ecx, 0x70))?;
    cpu.eax = cpu.eax.wrapping_mul(0x4c);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.esi = zero(cpu);
    cpu.ebx = at(cpu.eax, 0x24);
    curve(cpu, mem)
}

/// `0x222fb8`: the two totals, scaled and clamped to the motors' words.
fn motor_words(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(RUMBLE)?;
    load_ss(cpu, 0, mem.u32(at(cpu.ecx, 0x228))?);
    cpu.xmm[3] = [0; 16];
    cpu.edi = pop(cpu, mem)?;
    compare(cpu, 0x22_2fca, Ucomiss, 0, ss(cpu, 3))?;
    cpu.esi = pop(cpu, mem)?;
    let ah = cpu.eflags as u8 & 0xd5 | 2;
    cpu.eax = cpu.eax & !0xff00 | u32::from(ah) << 8;
    // `jnp` over the scripted pair: taken when only ZF of ZF and PF is set.
    let equal = test8(cpu, u32::from(ah & 0x44)).count_ones() % 2 != 0;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    if !equal {
        for (offset, total, pc) in [(0x220, 1, 0x22_2fde), (0x224, 2, 0x22_2ff5)] {
            load_ss(cpu, 0, mem.u32(at(cpu.ecx, offset))?);
            sse(cpu, pc, MulSs, 0, mem.u32(at(cpu.ecx, 0x228))?)?;
            sse(cpu, pc + 8, AddSs, 0, ss(cpu, total))?;
            cpu.xmm[total] = cpu.xmm[0];
        }
    }
    load_ss(cpu, 0, mem.u32(MOTOR_SCALE)?);
    sse(cpu, 0x22_300c, MulSs, 1, ss(cpu, 0))?;
    clamp_motor(cpu, mem, 0x22_3010)?;
    fistp_single(cpu, mem, 0x22_3032)?;
    low16(&mut cpu.ecx, mem.u16(at(cpu.esp, 0xc))?);
    sse(cpu, 0x22_303b, MulSs, 2, ss(cpu, 0))?;
    cpu.xmm[1] = cpu.xmm[2];
    let below = above(cpu, 0x22_3042, 3, ss(cpu, 1))?;
    mem.set_u16(at(cpu.esp, 8), cpu.ecx as u16)?;
    if below {
        mem.set_u32(at(cpu.esp, 4), ss(cpu, 3))?;
    } else {
        upper_motor(cpu, mem, 0x22_3054)?;
    }
    fistp_single(cpu, mem, 0x22_3069)?;
    low16(&mut cpu.edx, mem.u16(at(cpu.esp, 0xc))?);
    mem.set_u16(at(cpu.esp, 0xa), cpu.edx as u16)?;
    cpu.eax = mem.u32(at(cpu.esp, 8))?;
    cpu.esp = add(cpu, cpu.esp, 0x18);
    Ok(mem.ret(cpu, 0)?)
}

/// `[esp+4]` = `xmm1` clamped to `[0, xmm0]`.
fn clamp_motor(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Sse {
    if above(cpu, pc, 3, ss(cpu, 1))? {
        mem.set_u32(at(cpu.esp, 4), ss(cpu, 3))?;
        return Ok(());
    }
    upper_motor(cpu, mem, pc + 0xd)
}

fn upper_motor(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Sse {
    let over = above(cpu, pc, 1, ss(cpu, 0))?;
    mem.set_u32(at(cpu.esp, 4), ss(cpu, 0))?;
    if !over {
        mem.set_u32(at(cpu.esp, 4), ss(cpu, 1))?;
    }
    Ok(())
}

/// The motors' words of the rumble record at `eax`, returned in `eax`.
fn calculate_rumble(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x22_2e90 {
        cmp(cpu, cpu.esp, 0x18);
        cpu.esp = cpu.esp.wrapping_sub(0x18);
        load_ss(cpu, 1, mem.u32(at(cpu.eax, 0x80))?);
        load_ss(cpu, 2, mem.u32(at(cpu.eax, 0x84))?);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = at(cpu.eax, 4);
        push(cpu, mem, cpu.esi)?;
        cpu.eax = add(cpu, cpu.eax, 0x60);
        push(cpu, mem, cpu.edi)?;
        mem.set_u32(at(cpu.esp, 0x20), ss(cpu, 1))?;
        mem.set_u32(at(cpu.esp, 0x24), ss(cpu, 2))?;
        mem.set_u32(at(cpu.esp, 0x14), cpu.eax)?;
        mem.set_u32(at(cpu.esp, 0x18), 8)?;
        return slot(cpu, mem);
    }
    sse(cpu, 0x22_2f6f, MulSs, 0, mem.u32(at(cpu.ebp, 4))?)?;
    let total = at(cpu.esp, cpu.esi.wrapping_mul(4).wrapping_add(0x20));
    sse(cpu, 0x22_2f74, AddSs, 0, mem.u32(total)?)?;
    mem.set_u32(total, ss(cpu, 0))?;
    load_ss(cpu, 2, mem.u32(at(cpu.esp, 0x24))?);
    load_ss(cpu, 1, mem.u32(at(cpu.esp, 0x20))?);
    load_ss(cpu, 0, mem.u32(at(cpu.esp, 0x1c))?);
    if next_motor(cpu) {
        curve(cpu, mem)
    } else {
        next_slot(cpu, mem)
    }
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

/// Records a raised exception or stop as generated code does, `eip` at the
/// instruction.
fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, outcome: Exit) -> Result<TransferAbi, GuestFault> {
    let (pc, code, arg) = match outcome {
        Ok(transfer) => return Ok(transfer),
        Err(Trap::Memory(fault)) => return Err(fault),
        Err(Trap::Event { pc, code, arg }) => (pc, code, arg),
    };
    cpu.eip = pc;
    let backtrace = ctx.backtrace(pc);
    Ok(match ShimEvent::decode(code, arg) {
        ShimEvent::Exception(exception) => TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        ShimEvent::Stop(reason) => TransferAbi::stop(ctx.emit(Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason,
            backtrace,
        })),
        ShimEvent::Unknown { .. } => TransferAbi::fault(code),
    })
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown player feedback method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate player feedback method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected player feedback method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let outcome = run(cpu, &mut ctx.memory(), entry);
            finish(cpu, ctx, outcome)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let outcome = run(cpu, &mut ctx.memory(), pc);
                finish(cpu, ctx, outcome)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
