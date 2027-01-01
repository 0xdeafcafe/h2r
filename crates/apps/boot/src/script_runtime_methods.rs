//! HaloScript runtime support: the value casts and their table, and the
//! object, effect and damage commands the script evaluators call.
//!
//! Each body takes the program counter it runs from: the entry, or a
//! continuation after one of its calls. Scalar SSE goes through the reference
//! semantics and x87 through crates/recompiler/x87, so results, status flags,
//! #XM and #MF are retail's.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions, OpKind, Register};
use ir::SseOp::{self, Cvtsi2ss, Cvttss2si, Ucomiss};
use ir::interp::{Cpu, X87};
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use sim_objects::object_names;
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:script_runtime";
pub(crate) const NAME: &str = "Script runtime";

/// The player pool.
const PLAYERS: u32 = 0x4e_8c24;
const PLAYER_GLOBALS: u32 = 0x4e_8c20;
const OBJECTS: u32 = 0x4e_0300;
const SCENARIO: u32 = 0x4e_0350;
const STRUCTURE: u32 = 0x4e_0348;
const TAGS: u32 = 0x4e_3b44;
const OPTIONS: u32 = 0x4e_6948;
const FRAME: u32 = 0x4e_6488;
/// The object list pool and its reference pool.
const LISTS: u32 = 0x4f_55d8;
const LIST_REFERENCES: u32 = 0x4f_55d4;
/// The object index each scenario object name holds.
const NAMES: u32 = 0x4d_e2d0;
const SOUND_ENVIRONMENT: u32 = 0x4d_e2ec;
const UP: u32 = 0x46_87b0;
/// The four controller ports, `0xc70` bytes each.
const PORTS: u32 = 0x54_e8e0;
/// The initial least distance, and the answer for no distance.
const FAR: u32 = 0x44_aed4;
const NONE_DISTANCE: u32 = 0x45_dbcc;
const ONE: u32 = 0x45_dbc0;
/// The `from type * 0x39 + to type` table of casts.
const CASTS: u32 = 0x4f_5b64;

const CAST_REFUSED: u32 = 0x11_ca70;
const CAST_OBJECT_DEFINITION: u32 = 0x27_2ea0;
const NAMED_LIST_NEW: u32 = 0x1d_ed60;
const LIST_ADD: u32 = 0x1d_edb0;
const LIST_FIRST: u32 = 0x1d_ee80;
const FIRST_PLAYER: u32 = 0x16_bc00;
const INSIDE_TRIGGER: u32 = 0x11_c470;
const ORIENT: u32 = 0x29_ffb0;
const OBJECT_ORIGIN: u32 = 0x0b_9dd0;
const PLACE_OBJECT: u32 = 0x0b_b670;
const DELETE_REFUSED: u32 = 0x0b_eb30;
const DELETE_OBJECT: u32 = 0x0b_8540;
const NEXT_OBJECT: u32 = 0x0b_aeb0;
const DETACH: u32 = 0x0e_6900;
const NAME_CONTAINS: u32 = 0x32_17c0;
const REGION_STATE: u32 = 0x16_d1d0;
const SET_REGION: u32 = 0x0b_a6f0;
const PREDICT_OBJECT: u32 = 0x0b_bec0;
const LOCATION: u32 = 0x11_bed0;
const PREDICT_CLUSTER: u32 = 0x16_e5e0;
const BITMAP_CACHED: u32 = 0x12_ccf0;
const BITMAP_REQUEST: u32 = 0x12_ce00;
const COLLECT: u32 = 0x0b_f380;
const ENVIRONMENT_CHANGED: u32 = 0x18_e470;
const NEW_EFFECT: u32 = 0x17_65e0;
const MARKER: u32 = 0x0b_8d30;
const ATTACH_EFFECT: u32 = 0x17_6870;
const DAMAGE_DATA: u32 = 0x0d_6660;
const DAMAGE_AREA: u32 = 0x0d_6c80;
const DAMAGE_APPLY: u32 = 0x0d_7b80;
const DAMAGE_ONE: u32 = 0x2a_07c0;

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

// In address order.
static SITES: [Site; 33] = [
    site(0x20_a000, 20, 0x926e_a89d_f80b_0e9b, long_to_boolean),
    site(0x20_a020, 20, 0x9fd2_1ae2_ce02_5aaa, short_to_boolean),
    site(0x20_a040, 34, 0x1062_8287_69ba_f295, string_to_boolean),
    site(0x20_a070, 22, 0x6b26_d864_4255_c3a1, short_to_real),
    site(0x20_a090, 19, 0x27e0_3535_df87_402d, long_to_real),
    site(0x20_a0b0, 23, 0x6c58_4b6c_b4b7_8303, enum_to_real),
    site(0x20_a0d0, 18, 0x1d89_1cea_a86e_714d, real_to_short),
    site(0x20_a0f0, 9, 0xd189_6a7d_66b5_73db, real_to_long),
    site(0x20_a100, 8, 0x5395_bdfd_56cc_7829, short_to_long),
    site(0x20_a110, 17, 0x7a6c_67d0_a198_9c94, long_to_short),
    site(0x20_a130, 58, 0x8c98_0137_b472_e2c7, name_to_list)
        .calling(&[NAMED_LIST_NEW, LIST_ADD], &[0x20_a15b, 0x20_a163]),
    site(0x20_a170, 34, 0xcdbe_dabe_694d_3a8c, object_to_list)
        .calling(&[NAMED_LIST_NEW, LIST_ADD], &[0x20_a183, 0x20_a18b]),
    // The casts it stores are reached only through the table.
    site(0x20_a1a0, 230, 0xc679_3ce5_f0e5_6153, initialize_casts).calling(
        &[
            CAST_REFUSED,
            CAST_OBJECT_DEFINITION,
            0x20_a000,
            0x20_a020,
            0x20_a040,
            0x20_a070,
            0x20_a090,
            0x20_a0b0,
            0x20_a0d0,
            0x20_a0f0,
            0x20_a100,
            0x20_a110,
            0x20_a130,
            0x20_a170,
        ],
        &[],
    ),
    site(0x29_f5b0, 267, 0x1502_f06b_2865_2952, teleport_players).calling(
        &[FIRST_PLAYER, INSIDE_TRIGGER, ORIENT],
        &[0x29_f5c1, 0x29_f630, 0x29_f646],
    ),
    site(0x29_fc00, 313, 0x516e_7422_eadc_a57d, distance_to_flag)
        .calling(&[LIST_FIRST, OBJECT_ORIGIN], &[0x29_fc6f, 0x29_fc8c]),
    site(0x29_fd40, 21, 0x8106_157b_6c16_f158, object_create)
        .calling(&[PLACE_OBJECT], &[0x29_fd52]),
    site(0x29_fd60, 21, 0x1376_1ea3_6c2d_7114, object_create_clone)
        .calling(&[PLACE_OBJECT], &[0x29_fd72]),
    site(0x29_fd80, 70, 0x3f98_add9_dcd2_db0c, object_create_anew).calling(
        &[DELETE_REFUSED, DELETE_OBJECT, PLACE_OBJECT],
        &[0x29_fdaf, 0x29_fdb9, 0x29_fdc2],
    ),
    site(0x29_fdd0, 60, 0xf917_6e35_500a_1c56, object_destroy)
        .calling(&[DELETE_REFUSED, DELETE_OBJECT], &[0x29_fdfe, 0x29_fe08]),
    site(0x29_fe10, 327, 0x4daf_4834_0beb_2257, destroy_type_mask).calling(
        &[NEXT_OBJECT, DELETE_REFUSED, DELETE_OBJECT, DETACH],
        &[0x29_fe90, 0x29_fea7, 0x29_feb1, 0x29_febb, 0x29_ff52],
    ),
    site(0x29_ff60, 75, 0xc686_44cb_994c_c35d, iterate_names)
        .calling(&[NAME_CONTAINS], &[0x29_ff90, 0x29_ff9a]),
    site(0x2a_0380, 80, 0x9136_3c2b_56cf_e168, set_region_state)
        .calling(&[REGION_STATE, SET_REGION], &[0x2a_03c6, 0x2a_03cd]),
    site(0x2a_03d0, 158, 0x8dc1_abcb_cad5_7b33, predict_objects)
        .calling(&[LIST_FIRST, PREDICT_OBJECT], &[0x2a_03fd, 0x2a_0424]),
    site(0x2a_0470, 114, 0x8fa0_12d1_cf80_7ea9, predict_position)
        .calling(&[LOCATION, PREDICT_CLUSTER], &[0x2a_04a6, 0x2a_04da]),
    site(0x2a_04f0, 142, 0x972a_255d_0702_9035, predict_bitmap)
        .calling(&[BITMAP_CACHED, BITMAP_REQUEST], &[0x2a_055f, 0x2a_056e]),
    site(0x2a_0580, 104, 0x72f6_8039_e833_697b, delete_by_definition).calling(
        &[NEXT_OBJECT, DELETE_OBJECT, COLLECT, ENVIRONMENT_CHANGED],
        &[0x2a_05ac, 0x2a_05c1, 0x2a_05cb, 0x2a_05d8, 0x2a_05e3],
    ),
    site(0x2a_05f0, 89, 0x00cc_f203_9d29_9d9b, effect_at_flag).calling(&[NEW_EFFECT], &[0x2a_0643]),
    site(0x2a_0650, 80, 0x43a2_1e1f_25d8_2ff5, effect_on_marker)
        .calling(&[MARKER, ATTACH_EFFECT], &[0x2a_0675, 0x2a_0698]),
    site(0x2a_06a0, 135, 0xf666_276f_114e_f2a6, damage_at_flag).calling(
        &[DAMAGE_DATA, LOCATION, DAMAGE_AREA],
        &[0x2a_06e3, 0x2a_0711, 0x2a_071d],
    ),
    site(0x2a_0730, 142, 0x44aa_bd4f_cb69_5b66, damage_list)
        .calling(&[LIST_FIRST, DAMAGE_ONE], &[0x2a_0762, 0x2a_0776]),
    site(0x2a_07c0, 127, 0xf451_9ffa_2a77_732a, damage_object).calling(
        &[DAMAGE_DATA, OBJECT_ORIGIN, LOCATION, DAMAGE_APPLY],
        &[0x2a_07f4, 0x2a_07ff, 0x2a_0822, 0x2a_0835],
    ),
    site(0x2a_0840, 286, 0xdd1b_0baa_4349_31a1, damage_players).calling(
        &[DAMAGE_DATA, OBJECT_ORIGIN, LOCATION, DAMAGE_APPLY],
        &[0x2a_08d6, 0x2a_08e1, 0x2a_0904, 0x2a_0917],
    ),
    site(0x2a_0960, 81, 0xe536_2af0_041e_61ad, last_level_played),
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

fn test16(cpu: &mut CpuAbi, v: u32) {
    logic_flags(cpu, v as u16 as i16 as u32);
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

fn or(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a | b);
    a | b
}

/// `xor r,r`.
fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn cmp16(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xffff, b & 0xffff, 16);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(cpu, a);
    a.wrapping_add(1)
}

fn add_esp(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = add(cpu, cpu.esp, bytes);
}

fn sub_esp(cpu: &mut CpuAbi, bytes: u32) {
    sub_flags(cpu, cpu.esp, bytes, 32);
    cpu.esp = cpu.esp.wrapping_sub(bytes);
}

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

/// `imul r32, r32`.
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

fn extend16(v: u32) -> u32 {
    v as u16 as i16 as u32
}

fn signed16(mem: &Guest, address: u32) -> Result<u32, GuestFault> {
    Ok(mem.u16(address)? as i16 as u32)
}

/// How far a string instruction moves, by the direction flag.
fn stride(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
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

/// The retail x87 instruction at `pc`, run on crates/recompiler/x87's state
/// machine, with the last-instruction record generated code keeps.
fn fpu(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Sse {
    let mut bytes = [0; 8];
    mem.read_bytes(pc, &mut bytes, 1)?;
    let ins = Decoder::with_ip(32, &bytes, pc.into(), DecoderOptions::NONE).decode();
    let x = &cpu.x87;
    let mut unit = Cpu {
        gpr: [
            cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi,
        ],
        eflags: cpu.eflags,
        flags_valid: cpu.eflags_defined,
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
    let mut operands = Operands(mem, None);
    if recomp::x87::exec(&mut unit, &mut operands, &ins).is_err() {
        if let Some(fault) = operands.1 {
            return Err(Trap::Memory(fault));
        }
        // A helper that refuses leaves the state as it was: an exception was
        // already pending, or it is one generated code stops on.
        let (code, arg) = if cpu.x87.status & 0x80 != 0 {
            (ShimEvent::FP_ERROR, cpu.x87.status.into())
        } else {
            (ShimEvent::UNMODELLED, 0)
        };
        return Err(Trap::Event { pc, code, arg });
    }
    cpu.eflags = unit.eflags;
    cpu.eflags_defined = unit.flags_valid;
    cpu.x87.st = unit.x87.st;
    cpu.x87.status = unit.x87.status;
    cpu.x87.tag = unit.x87.tag;
    cpu.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    cpu.x87.instruction_pointer = pc;
    cpu.x87.instruction_selector = GUEST_CS;
    if (0..ins.op_count()).any(|i| ins.op_kind(i) == OpKind::Memory) {
        let base = match ins.memory_base() {
            Register::EAX => cpu.eax,
            Register::EBP => cpu.ebp,
            Register::ESP => cpu.esp,
            _ => 0,
        };
        cpu.x87.data_pointer = at(base, ins.memory_displacement32());
        cpu.x87.data_selector = GUEST_DS;
    }
    Ok(())
}

fn fpu_each(cpu: &mut CpuAbi, mem: &mut Guest, instructions: &[u32]) -> Sse {
    instructions.iter().try_for_each(|&pc| fpu(cpu, mem, pc))
}

/// The casts answer in the argument's own stack word.
fn cast_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    Ok(mem.ret(cpu, 4)?)
}

/// `sete al; mov [esp+4],al`.
fn boolean_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let equal = cpu.eflags & ZF != 0;
    low(&mut cpu.eax, equal.into());
    mem.set_u8(at(cpu.esp, 4), equal.into())?;
    cast_answer(cpu, mem)
}

fn long_to_boolean(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    test(cpu, cpu.eax);
    boolean_answer(cpu, mem)
}

fn short_to_boolean(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let value = mem.u16(at(cpu.esp, 4))?;
    cmp16(cpu, value.into(), 0);
    boolean_answer(cpu, mem)
}

/// Whether the string is empty.
fn string_to_boolean(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    cpu.edx = at(cpu.eax, 1);
    loop {
        low(&mut cpu.ecx, mem.u8(cpu.eax)?);
        cpu.eax = at(cpu.eax, 1);
        if cpu.ecx as u8 == 0 {
            break;
        }
    }
    sub_flags(cpu, cpu.eax, cpu.edx, 32);
    cpu.eax = cpu.eax.wrapping_sub(cpu.edx);
    mem.set_u32(at(cpu.esp, 4), cpu.eax)?;
    boolean_answer(cpu, mem)
}

/// `cvtsi2ss xmm0, value`, answered as the float's bits.
fn integer_answer(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, value: u32) -> Exit {
    sse(cpu, pc, Cvtsi2ss, 0, value)?;
    mem.set_u32(at(cpu.esp, 4), ss(cpu, 0))?;
    cast_answer(cpu, mem)
}

fn short_to_real(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = signed16(mem, at(cpu.esp, 4))?;
    integer_answer(cpu, mem, 0x20_a075, cpu.eax)
}

fn long_to_real(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    let value = mem.u32(at(cpu.esp, 4))?;
    integer_answer(cpu, mem, 0x20_a090, value)
}

fn enum_to_real(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = signed16(mem, at(cpu.esp, 4))?;
    cpu.eax = inc(cpu, cpu.eax);
    integer_answer(cpu, mem, 0x20_a0b6, cpu.eax)
}

/// `cvttss2si eax, [esp+4]` at `pc`.
fn truncate(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Sse {
    let value = mem.u32(at(cpu.esp, 4))?;
    cpu.eax = reference(cpu, pc, Cvttss2si, &[value.into()])? as u32;
    Ok(())
}

fn real_to_short(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    truncate(cpu, mem, pc)?;
    mem.set_u16(at(cpu.esp, 4), cpu.eax as u16)?;
    cast_answer(cpu, mem)
}

fn real_to_long(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    truncate(cpu, mem, pc)?;
    Ok(mem.ret(cpu, 4)?)
}

fn short_to_long(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    cpu.eax = signed16(mem, at(cpu.esp, 4))?;
    Ok(mem.ret(cpu, 4)?)
}

fn long_to_short(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    low16(&mut cpu.eax, mem.u16(at(cpu.esp, 4))?);
    mem.set_u16(at(cpu.esp, 4), cpu.eax as u16)?;
    cast_answer(cpu, mem)
}

/// A new list in `eax` holding the object `esi`.
fn list_of(cpu: &mut CpuAbi, mem: &mut Guest, object: u32, added: u32) -> Exit {
    push(cpu, mem, object)?;
    cpu.edi = cpu.eax;
    Ok(mem.call(cpu, LIST_ADD, added)?)
}

fn name_to_list(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x20_a130 => {
            cpu.ecx = mem.u32(at(cpu.esp, 4))?;
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            test16(cpu, cpu.ecx);
            if (cpu.ecx as u16 as i16) < 0 {
                return Ok(mem.ret(cpu, 4)?);
            }
            cmp16(cpu, cpu.ecx, object_names::limit());
            if object_names::index(cpu.ecx as i16).is_none() {
                return Ok(mem.ret(cpu, 4)?);
            }
            cpu.edx = mem.u32(NAMES)?;
            cpu.ecx = extend16(cpu.ecx);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(at(cpu.edx, cpu.ecx.wrapping_mul(4)))?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi == u32::MAX {
                cpu.esi = pop(cpu, mem)?;
                return Ok(mem.ret(cpu, 4)?);
            }
            push(cpu, mem, cpu.edi)?;
            Ok(mem.call(cpu, NAMED_LIST_NEW, 0x20_a15b)?)
        }
        0x20_a15b => list_of(cpu, mem, cpu.esi, 0x20_a163),
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 4)?)
        }
    }
}

fn object_to_list(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x20_a170 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(at(cpu.esp, 8))?;
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                cpu.edi = pop(cpu, mem)?;
                return Ok(mem.ret(cpu, 4)?);
            }
            push(cpu, mem, cpu.esi)?;
            Ok(mem.call(cpu, NAMED_LIST_NEW, 0x20_a183)?)
        }
        0x20_a183 => {
            push(cpu, mem, cpu.edi)?;
            cpu.esi = cpu.eax;
            Ok(mem.call(cpu, LIST_ADD, 0x20_a18b)?)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 4)?)
        }
    }
}

fn initialize_casts(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.edi)?;
    cpu.eax = CAST_REFUSED;
    cpu.ecx = 0x39;
    cpu.edi = CASTS;
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = at(cpu.edi, stride(cpu));
        cpu.ecx -= 1;
    }
    let mut store = |cpu: &mut CpuAbi, cast: u32, first: u32, count: u32| {
        cpu.eax = cast;
        (0..count).try_for_each(|i| mem.set_u32(first + 4 * i, cast))
    };
    store(cpu, 0x20_a000, 0x4f_5c60, 1)?;
    store(cpu, 0x20_a000, 0x4f_5c68, 1)?;
    store(cpu, 0x20_a0b0, 0x4f_5df0, 6)?;
    store(cpu, 0x20_a170, 0x4f_7640, 6)?;
    cpu.eax = 0x20_a130;
    for (slot, cast) in [
        (0x4f_5c64, 0x20_a020),
        (0x4f_5c6c, 0x20_a040),
        (0x4f_5d5c, 0x20_a070),
        (0x4f_5d60, 0x20_a090),
        (0x4f_5e50, 0x20_a0d0),
        (0x4f_5e58, 0x20_a110),
        (0x4f_5f48, 0x20_a0f0),
        (0x4f_5f4c, 0x20_a100),
    ] {
        mem.set_u32(slot, cast)?;
    }
    for i in 0..6 {
        mem.set_u32(0x4f_7658 + 4 * i, cpu.eax)?;
    }
    mem.set_u32(0x4f_75c4, CAST_OBJECT_DEFINITION)?;
    cpu.edi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// From `ebp`, the player just handled, to the next live player: `ebp` its
/// handle, or whether none is left.
fn next_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cmp(cpu, cpu.ebp, u32::MAX);
    cpu.eax = if cpu.ebp == u32::MAX {
        zero(cpu)
    } else {
        at(cpu.ebx, 1)
    };
    cpu.esi = or(cpu, cpu.esi, u32::MAX);
    test(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 {
        cpu.ebx = mem.u32(at(cpu.edi, 0x38))?;
        cmp(cpu, cpu.eax, cpu.ebx);
        if (cpu.eax as i32) < cpu.ebx as i32 {
            cpu.edx = mem.u32(at(cpu.edi, 0x48))?;
            loop {
                cpu.ecx = cpu.eax & 0x1f;
                cpu.ebp = 1 << cpu.ecx;
                cpu.ecx = (cpu.eax as i32 >> 5) as u32;
                let word = mem.u32(at(cpu.edx, cpu.ecx.wrapping_mul(4)))?;
                test(cpu, word & cpu.ebp);
                if word & cpu.ebp != 0 {
                    cpu.esi = cpu.eax;
                    break;
                }
                cpu.eax = inc(cpu, cpu.eax);
                cmp(cpu, cpu.eax, cpu.ebx);
                if cpu.eax as i32 >= cpu.ebx as i32 {
                    break;
                }
            }
        }
    }
    cpu.eax = or(cpu, cpu.eax, u32::MAX);
    cmp(cpu, cpu.esi, u32::MAX);
    if cpu.esi != u32::MAX {
        cpu.edx = mem.u32(at(cpu.edi, 0x24))?;
        cpu.eax = mem.u32(at(cpu.edi, 0x44))?;
        cpu.edx = imul(cpu, cpu.edx, cpu.esi);
        cpu.eax = signed16(mem, at(cpu.edx, cpu.eax))?;
        cpu.eax = or(cpu, cpu.eax << 16, cpu.esi);
    }
    cmp(cpu, cpu.eax, u32::MAX);
    cpu.ebp = cpu.eax;
    Ok(cpu.eax != u32::MAX)
}

fn players_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 8)?)
}

/// Test the players from `ebp` on until one has a unit to test.
fn teleport_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.edx = mem.u32(at(cpu.edi, 0x44))?;
        cpu.ebx = and(cpu, cpu.ebp, 0xffff);
        cpu.esi = imul(cpu, cpu.ebx, 0x21c);
        cpu.eax = mem.u32(at(at(cpu.esi, cpu.edx), 0x2c))?;
        cpu.esi = add(cpu, cpu.esi, cpu.edx);
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
            cpu.eax = and(cpu, cpu.eax, 0xffff);
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.edi = mem.u32(at(at(cpu.edx, cpu.eax.wrapping_mul(4)), 8))?;
            cpu.eax = signed16(mem, at(cpu.esp, 0x14))?;
            cpu.edi = add(cpu, cpu.edi, 0x30);
            return Ok(mem.call(cpu, INSIDE_TRIGGER, 0x29_f630)?);
        }
        if !next_player(cpu, mem)? {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return players_done(cpu, mem);
        }
    }
}

fn teleport_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = mem.u32(PLAYERS)?;
    if next_player(cpu, mem)? {
        return teleport_from(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    players_done(cpu, mem)
}

fn teleport_players(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x29_f5b0 => {
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(PLAYERS)?;
            cpu.edx = zero(cpu);
            cpu.ecx = cpu.edi;
            Ok(mem.call(cpu, FIRST_PLAYER, 0x29_f5c1)?)
        }
        0x29_f5c1 => {
            cpu.ecx = or(cpu, cpu.ecx, u32::MAX);
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.ecx = mem.u32(at(cpu.edi, 0x24))?;
                cpu.edx = mem.u32(at(cpu.edi, 0x44))?;
                cpu.ecx = imul(cpu, cpu.ecx, cpu.eax);
                cpu.ecx = signed16(mem, at(cpu.ecx, cpu.edx))?;
                cpu.ecx = or(cpu, cpu.ecx << 16, cpu.eax);
            }
            cmp(cpu, cpu.ecx, u32::MAX);
            cpu.ebp = cpu.ecx;
            if cpu.ecx == u32::MAX {
                return players_done(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            teleport_from(cpu, mem)
        }
        0x29_f630 => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 != 0 {
                return teleport_next(cpu, mem);
            }
            cpu.eax = mem.u32(at(cpu.esp, 0x18))?;
            cpu.ecx = mem.u32(at(cpu.esi, 0x2c))?;
            for word in [1, 1, cpu.eax, cpu.ecx] {
                push(cpu, mem, word)?;
            }
            Ok(mem.call(cpu, ORIENT, 0x29_f646)?)
        }
        _ => teleport_next(cpu, mem),
    }
}

fn no_distance(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    load_ss(cpu, 0, mem.u32(NONE_DISTANCE)?);
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    add_esp(cpu, 0x14);
    Ok(mem.ret(cpu, 0)?)
}

/// The least distance from the list's objects to the cutscene flag.
fn distance_to_flag(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x29_fc00 => {
            sub_esp(cpu, 0x14);
            test16(cpu, cpu.eax);
            load_ss(cpu, 6, mem.u32(FAR)?);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.xmm[5] = cpu.xmm[6];
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(at(cpu.esp, 0x10), ss(cpu, 5))?;
            if (cpu.eax as u16 as i16) < 0 {
                return no_distance(cpu, mem);
            }
            cpu.edx = mem.u32(SCENARIO)?;
            cpu.esi = mem.u32(at(cpu.edx, 0x1e0))?;
            cpu.eax = extend16(cpu.eax);
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax as i32 >= cpu.esi as i32 {
                return no_distance(cpu, mem);
            }
            cpu.edx = mem.u32(at(cpu.edx, 0x1e4))?;
            cpu.eax = imul(cpu, cpu.eax, 0x38);
            cpu.ebp = at(at(cpu.eax, cpu.edx), 0x24);
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx != u32::MAX {
                cpu.ecx = and(cpu, cpu.ecx, 0xffff);
                cpu.eax = cpu.ecx.wrapping_mul(3);
                cpu.ecx = mem.u32(LISTS)?;
                cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
                cpu.eax = mem.u32(at(at(cpu.edx, cpu.eax.wrapping_mul(4)), 8))?;
                cpu.ebx = at(cpu.esp, 0xc);
                mem.set_u32(at(cpu.esp, 0xc), cpu.eax)?;
                return Ok(mem.call(cpu, LIST_FIRST, 0x29_fc6f)?);
            }
            distance_first(cpu, mem)
        }
        0x29_fc6f => distance_first(cpu, mem),
        _ => distance_measured(cpu, mem),
    }
}

fn distance_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return no_distance(cpu, mem);
    }
    cpu.ebx = mem.u32(LIST_REFERENCES)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(at(cpu.esp, 0x10))?;
    cpu.esi = at(cpu.esp, 0x18);
    Ok(mem.call(cpu, OBJECT_ORIGIN, 0x29_fc8c)?)
}

fn distance_measured(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    fpu_each(
        cpu,
        mem,
        &[
            0x29_fc8c, 0x29_fc90, 0x29_fc93, 0x29_fc97, 0x29_fc9a, 0x29_fc9e, 0x29_fca1, 0x29_fca3,
            0x29_fca5, 0x29_fca7, 0x29_fca9, 0x29_fcab, 0x29_fcad, 0x29_fcaf, 0x29_fcb1, 0x29_fcb3,
            0x29_fcb5, 0x29_fcb7, 0x29_fcb9, 0x29_fcbd, 0x29_fcc1, 0x29_fcc3,
        ],
    )?;
    // `jbe`.
    if cpu.eflags & (CF | ZF) == 0 {
        load_ss(cpu, 5, mem.u32(at(cpu.esp, 0x10))?);
        mem.set_u32(at(cpu.esp, 0x14), ss(cpu, 5))?;
    }
    cmp(cpu, cpu.edi, u32::MAX);
    if cpu.edi == u32::MAX {
        cpu.esi = or(cpu, cpu.esi, u32::MAX);
    } else {
        cpu.ecx = mem.u32(at(cpu.ebx, 0x24))?;
        cpu.edx = mem.u32(at(cpu.ebx, 0x44))?;
        cpu.edi = and(cpu, cpu.edi, 0xffff);
        cpu.edi = imul(cpu, cpu.edi, cpu.ecx);
        cpu.edi = add(cpu, cpu.edi, cpu.edx);
        cpu.esi = cpu.edi;
        cpu.edi = mem.u32(at(cpu.esi, 8))?;
        cmp(cpu, cpu.edi, u32::MAX);
        if cpu.edi != u32::MAX {
            cpu.eax = and(cpu, cpu.edi, 0xffff);
            cpu.eax = imul(cpu, cpu.eax, cpu.ecx);
            cpu.eax = add(cpu, cpu.eax, cpu.edx);
        }
        cpu.esi = mem.u32(at(cpu.esi, 4))?;
    }
    cmp(cpu, cpu.esi, u32::MAX);
    cpu.eax = cpu.esi;
    if cpu.esi != u32::MAX {
        cpu.esi = at(cpu.esp, 0x18);
        return Ok(mem.call(cpu, OBJECT_ORIGIN, 0x29_fc8c)?);
    }
    let args = [u128::from(ss(cpu, 5)), u128::from(ss(cpu, 6))];
    let flags = reference(cpu, 0x29_fd16, Ucomiss, &args)? as u32;
    cpu.eflags = cpu.eflags & !STATUS | flags;
    cpu.eflags_defined |= STATUS;
    let ah = cpu.eflags & 0xd5 | 2;
    cpu.eax = cpu.eax & !0xff00 | ah << 8;
    test8(cpu, ah & 0x44);
    cpu.edi = pop(cpu, mem)?;
    // `jp`: unordered or unequal keeps the distance.
    if cpu.eflags & PF == 0 {
        return no_distance(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.xmm[0] = cpu.xmm[5];
    cpu.ebx = pop(cpu, mem)?;
    add_esp(cpu, 0x14);
    Ok(mem.ret(cpu, 0)?)
}

fn place(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, entry: u32, clone: u32, placed: u32) -> Exit {
    if pc != entry {
        return Ok(mem.ret(cpu, 4)?);
    }
    cpu.eax = mem.u32(at(cpu.esp, 4))?;
    cmp16(cpu, cpu.eax, 0xffff);
    if cpu.eax as u16 == 0xffff {
        return Ok(mem.ret(cpu, 4)?);
    }
    push(cpu, mem, clone)?;
    push(cpu, mem, cpu.eax)?;
    Ok(mem.call(cpu, PLACE_OBJECT, placed)?)
}

fn object_create(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    place(cpu, mem, pc, 0x29_fd40, 0, 0x29_fd52)
}

fn object_create_clone(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    place(cpu, mem, pc, 0x29_fd60, 1, 0x29_fd72)
}

fn create_again(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.esi)?;
    Ok(mem.call(cpu, PLACE_OBJECT, 0x29_fdc2)?)
}

fn object_create_anew(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x29_fd80 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(at(cpu.esp, 8))?;
            cmp16(cpu, cpu.esi, 0xffff);
            if cpu.esi as u16 == 0xffff {
                cpu.esi = pop(cpu, mem)?;
                return Ok(mem.ret(cpu, 4)?);
            }
            test16(cpu, cpu.esi);
            if (cpu.esi as u16 as i16) < 0 {
                return create_again(cpu, mem);
            }
            cmp16(cpu, cpu.esi, object_names::limit());
            if object_names::index(cpu.esi as i16).is_none() {
                return create_again(cpu, mem);
            }
            cpu.ecx = mem.u32(NAMES)?;
            cpu.eax = extend16(cpu.esi);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(at(cpu.ecx, cpu.eax.wrapping_mul(4)))?;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                cpu.edi = pop(cpu, mem)?;
                return create_again(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            Ok(mem.call(cpu, DELETE_REFUSED, 0x29_fdaf)?)
        }
        0x29_fdaf => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                push(cpu, mem, cpu.edi)?;
                return Ok(mem.call(cpu, DELETE_OBJECT, 0x29_fdb9)?);
            }
            cpu.edi = pop(cpu, mem)?;
            create_again(cpu, mem)
        }
        0x29_fdb9 => {
            cpu.edi = pop(cpu, mem)?;
            create_again(cpu, mem)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 4)?)
        }
    }
}

fn object_destroy(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x29_fdd0 => {
            low16(&mut cpu.eax, mem.u16(at(cpu.esp, 4))?);
            cmp16(cpu, cpu.eax, 0xffff);
            if cpu.eax as u16 == 0xffff {
                return Ok(mem.ret(cpu, 4)?);
            }
            test16(cpu, cpu.eax);
            if (cpu.eax as u16 as i16) < 0 {
                return Ok(mem.ret(cpu, 4)?);
            }
            cmp16(cpu, cpu.eax, object_names::limit());
            if object_names::index(cpu.eax as i16).is_none() {
                return Ok(mem.ret(cpu, 4)?);
            }
            cpu.ecx = mem.u32(NAMES)?;
            cpu.eax = extend16(cpu.eax);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(at(cpu.ecx, cpu.eax.wrapping_mul(4)))?;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                push(cpu, mem, cpu.esi)?;
                return Ok(mem.call(cpu, DELETE_REFUSED, 0x29_fdfe)?);
            }
        }
        0x29_fdfe => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                push(cpu, mem, cpu.esi)?;
                return Ok(mem.call(cpu, DELETE_OBJECT, 0x29_fe08)?);
            }
        }
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn destroy_type_mask(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x29_fe10 => {
            low(&mut cpu.eax, mem.u8(at(cpu.esp, 4))?);
            sub_esp(cpu, 0x20);
            test8(cpu, cpu.eax & 2);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            if cpu.eax & 2 == 0 {
                return destroy_objects(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(PLAYERS)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = or(cpu, cpu.ebp, u32::MAX);
            detach_players(cpu, mem)
        }
        0x29_ff52 => detach_players(cpu, mem),
        0x29_fe90 | 0x29_febb => {
            test(cpu, cpu.eax);
            mem.set_u32(at(cpu.esp, 8), cpu.eax)?;
            if cpu.eax == 0 {
                return destroyed(cpu, mem);
            }
            destroy_found(cpu, mem)
        }
        0x29_fea7 => {
            test8(cpu, cpu.eax);
            if cpu.eax as u8 == 0 {
                push(cpu, mem, cpu.esi)?;
                return Ok(mem.call(cpu, DELETE_OBJECT, 0x29_feb1)?);
            }
            next_found(cpu, mem)
        }
        _ => next_found(cpu, mem),
    }
}

/// For each player after `ebp` with a unit that rides something, detach the
/// player from its root vehicle.
fn detach_players(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.eax = at(cpu.ebp, 1);
        test(cpu, cpu.eax);
        if (cpu.eax as i32) < 0 {
            break;
        }
        cpu.esi = mem.u32(at(cpu.ebx, 0x38))?;
        cmp(cpu, cpu.eax, cpu.esi);
        if cpu.eax as i32 >= cpu.esi as i32 {
            break;
        }
        cpu.edx = mem.u32(at(cpu.ebx, 0x48))?;
        let mut found = false;
        loop {
            cpu.ecx = cpu.eax & 0x1f;
            cpu.edi = 1 << cpu.ecx;
            cpu.ecx = (cpu.eax as i32 >> 5) as u32;
            let word = mem.u32(at(cpu.edx, cpu.ecx.wrapping_mul(4)))?;
            test(cpu, word & cpu.edi);
            if word & cpu.edi != 0 {
                found = true;
                break;
            }
            cpu.eax = inc(cpu, cpu.eax);
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax as i32 >= cpu.esi as i32 {
                break;
            }
        }
        if !found {
            break;
        }
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            break;
        }
        cpu.ecx = mem.u32(at(cpu.ebx, 0x24))?;
        cpu.edx = mem.u32(at(cpu.ebx, 0x44))?;
        cpu.ecx = imul(cpu, cpu.ecx, cpu.eax);
        cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
        cpu.ebp = cpu.eax;
        if cpu.ecx == 0 {
            break;
        }
        cpu.eax = mem.u32(at(cpu.ecx, 0x2c))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            continue;
        }
        cpu.edx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(at(cpu.edx, 0x44))?;
        cpu.ecx = cpu.eax;
        loop {
            cpu.esi = cpu.ecx;
            cpu.ecx = and(cpu, cpu.ecx, 0xffff);
            cpu.ecx = cpu.ecx.wrapping_mul(3);
            cpu.ecx = mem.u32(at(at(cpu.edx, cpu.ecx.wrapping_mul(4)), 8))?;
            cpu.ecx = mem.u32(at(cpu.ecx, 0x14))?;
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx == u32::MAX {
                break;
            }
        }
        cmp(cpu, cpu.esi, cpu.eax);
        if cpu.esi == cpu.eax {
            continue;
        }
        cpu.edx = zero(cpu);
        for offset in (0x10..0x2c).step_by(4) {
            mem.set_u32(at(cpu.esp, offset), cpu.edx)?;
        }
        cpu.edi = at(cpu.esp, 0x10);
        mem.set_u32(at(cpu.esp, 0x2c), cpu.edx)?;
        mem.set_u32(at(cpu.esp, 0x10), 0x1e)?;
        return Ok(mem.call(cpu, DETACH, 0x29_ff52)?);
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    destroy_objects(cpu, mem)
}

fn destroy_objects(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(at(cpu.esp, 0x2c))?;
    cpu.edi = or(cpu, cpu.edi, u32::MAX);
    test(cpu, cpu.eax);
    mem.set_u32(at(cpu.esp, 0x18), 0x8686_8686)?;
    if cpu.eax == 0 {
        cpu.eax = cpu.edi;
    }
    mem.set_u32(at(cpu.esp, 0xc), cpu.eax)?;
    cpu.eax = at(cpu.esp, 0xc);
    push(cpu, mem, cpu.eax)?;
    mem.set_u8(at(cpu.esp, 0x14), 0)?;
    mem.set_u16(at(cpu.esp, 0x16), 0)?;
    mem.set_u32(at(cpu.esp, 0x18), cpu.edi)?;
    Ok(mem.call(cpu, NEXT_OBJECT, 0x29_fe90)?)
}

fn destroy_found(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let parent = mem.u32(at(cpu.eax, 0x14))?;
    cmp(cpu, parent, cpu.edi);
    if parent != cpu.edi {
        return next_found(cpu, mem);
    }
    cpu.esi = mem.u32(at(cpu.esp, 0x14))?;
    push(cpu, mem, cpu.esi)?;
    Ok(mem.call(cpu, DELETE_REFUSED, 0x29_fea7)?)
}

fn next_found(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = at(cpu.esp, 0xc);
    push(cpu, mem, cpu.ecx)?;
    Ok(mem.call(cpu, NEXT_OBJECT, 0x29_febb)?)
}

fn destroyed(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    add_esp(cpu, 0x20);
    Ok(mem.ret(cpu, 4)?)
}

/// Call `ebp` with the index of each scenario object name that matches.
fn name_at(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(at(cpu.esi, 0x4c))?;
    cpu.eax = cpu.eax.wrapping_mul(9);
    cpu.eax = at(cpu.ecx, cpu.eax.wrapping_mul(4));
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.eax)?;
    Ok(mem.call(cpu, NAME_CONTAINS, 0x29_ff90)?)
}

fn names_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn next_name(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ecx = mem.u32(at(cpu.esi, 0x48))?;
    cpu.edi = inc(cpu, cpu.edi);
    cpu.eax = extend16(cpu.edi);
    cmp(cpu, cpu.eax, cpu.ecx);
    if (cpu.eax as i32) < cpu.ecx as i32 {
        return name_at(cpu, mem);
    }
    names_done(cpu, mem)
}

fn iterate_names(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x29_ff60 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(at(cpu.esp, 8))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(SCENARIO)?;
            cpu.eax = mem.u32(at(cpu.esi, 0x48))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = zero(cpu);
            test(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                return names_done(cpu, mem);
            }
            cpu.eax = zero(cpu);
            name_at(cpu, mem)
        }
        0x29_ff90 => {
            add_esp(cpu, 8);
            test(cpu, cpu.eax);
            if cpu.eax != 0 {
                push(cpu, mem, cpu.edi)?;
                return Ok(mem.call(cpu, cpu.ebp, 0x29_ff9a)?);
            }
            next_name(cpu, mem)
        }
        _ => next_name(cpu, mem),
    }
}

fn set_region_state(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_0380 => {
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                cpu.ecx = mem.u32(OBJECTS)?;
                cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
                cpu.eax = and(cpu, cpu.esi, 0xffff);
                cpu.eax = cpu.eax.wrapping_mul(3);
                cpu.eax = mem.u32(at(at(cpu.edx, cpu.eax.wrapping_mul(4)), 8))?;
                cpu.ecx = mem.u32(cpu.eax)?;
                cpu.edx = mem.u32(TAGS)?;
                cpu.ecx &= 0xffff;
                cpu.ecx <<= 4;
                cpu.eax = mem.u32(at(at(cpu.ecx, cpu.edx), 8))?;
                cpu.ecx = mem.u32(at(cpu.eax, 0x38))?;
                cmp(cpu, cpu.ecx, u32::MAX);
                if cpu.ecx != u32::MAX {
                    cpu.eax = signed16(mem, at(cpu.esp, 4))?;
                    push(cpu, mem, 1)?;
                    push(cpu, mem, cpu.eax)?;
                    return Ok(mem.call(cpu, REGION_STATE, 0x2a_03c6)?);
                }
            }
        }
        0x2a_03c6 => {
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            return Ok(mem.call(cpu, SET_REGION, 0x2a_03cd)?);
        }
        _ => {}
    }
    Ok(mem.ret(cpu, 4)?)
}

/// `eax`: the list in `ecx`'s first reference, into the iterator at `ebx`.
fn list_head(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = and(cpu, cpu.ecx, 0xffff);
    cpu.eax = cpu.ecx.wrapping_mul(3);
    cpu.ecx = mem.u32(LISTS)?;
    cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
    cpu.eax = mem.u32(at(at(cpu.edx, cpu.eax.wrapping_mul(4)), 8))?;
    Ok(())
}

/// From the reference `esi`: its object's follower, leaving `edi` the next
/// object, or none.
fn next_member(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cmp(cpu, cpu.esi, u32::MAX);
    if cpu.esi == u32::MAX {
        cpu.edi = or(cpu, cpu.edi, u32::MAX);
        return Ok(());
    }
    cpu.eax = mem.u32(LIST_REFERENCES)?;
    cpu.ecx = mem.u32(at(cpu.eax, 0x24))?;
    cpu.edx = mem.u32(at(cpu.eax, 0x44))?;
    cpu.esi = and(cpu, cpu.esi, 0xffff);
    cpu.esi = imul(cpu, cpu.esi, cpu.ecx);
    cpu.esi = add(cpu, cpu.esi, cpu.edx);
    cpu.edi = cpu.esi;
    cpu.esi = mem.u32(at(cpu.edi, 8))?;
    cmp(cpu, cpu.esi, u32::MAX);
    if cpu.esi != u32::MAX {
        cpu.eax = and(cpu, cpu.esi, 0xffff);
        cpu.eax = imul(cpu, cpu.eax, cpu.ecx);
        cpu.eax = add(cpu, cpu.eax, cpu.edx);
    }
    cpu.edi = mem.u32(at(cpu.edi, 4))?;
    Ok(())
}

fn predict_member(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    low(&mut cpu.ecx, mem.u8(at(cpu.esp, 0x10))?);
    test8(cpu, cpu.ecx);
    let flag = u32::from(cpu.ecx as u8 != 0);
    push(cpu, mem, flag)?;
    push(cpu, mem, cpu.eax)?;
    Ok(mem.call(cpu, PREDICT_OBJECT, 0x2a_0424)?)
}

fn predict_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(at(cpu.esp, 4))?;
        push(cpu, mem, cpu.edi)?;
        return predict_member(cpu, mem);
    }
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn predict_objects(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_03d0 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx == u32::MAX {
                return predict_first(cpu, mem);
            }
            list_head(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = at(cpu.esp, 4);
            mem.set_u32(at(cpu.esp, 4), cpu.eax)?;
            Ok(mem.call(cpu, LIST_FIRST, 0x2a_03fd)?)
        }
        0x2a_03fd => {
            cpu.ebx = pop(cpu, mem)?;
            predict_first(cpu, mem)
        }
        _ => {
            next_member(cpu, mem)?;
            cmp(cpu, cpu.edi, u32::MAX);
            cpu.eax = cpu.edi;
            if cpu.edi != u32::MAX {
                return predict_member(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 4)?)
        }
    }
}

fn predict_position(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_0470 => {
            sub_esp(cpu, 0x14);
            mem.set_u32(at(cpu.esp, 8), ss(cpu, 0))?;
            load_ss(cpu, 0, mem.u32(at(cpu.esp, 0x18))?);
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(at(cpu.esp, 0x10), ss(cpu, 0))?;
            load_ss(cpu, 0, mem.u32(at(cpu.esp, 0x20))?);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(STRUCTURE)?;
            cpu.edx = at(cpu.esp, 0x10);
            cpu.esi = at(cpu.esp, 8);
            mem.set_u32(at(cpu.esp, 0x18), ss(cpu, 0))?;
            return Ok(mem.call(cpu, LOCATION, 0x2a_04a6)?);
        }
        0x2a_04a6 => {
            cpu.eax = mem.u32(at(cpu.esp, 0xc))?;
            test16(cpu, cpu.eax);
            if cpu.eax as u16 as i16 >= 0 {
                cpu.ecx = mem.u32(at(cpu.edi, 0x9c))?;
                cpu.eax = extend16(cpu.eax);
                cmp(cpu, cpu.eax, cpu.ecx);
                if (cpu.eax as i32) < cpu.ecx as i32 {
                    cpu.ecx = mem.u32(at(cpu.edi, 0xa0))?;
                    cpu.eax = imul(cpu, cpu.eax, 0xb0);
                    cpu.edx = at(at(cpu.eax, cpu.ecx), 0x84);
                    push(cpu, mem, cpu.edx)?;
                    cpu.edi = 1;
                    return Ok(mem.call(cpu, PREDICT_CLUSTER, 0x2a_04da)?);
                }
            }
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    add_esp(cpu, 0x14);
    Ok(mem.ret(cpu, 8)?)
}

/// The sequence `ebp` of the bitmap group at `edi`.
fn predict_sequence(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = mem.u32(at(cpu.edi, 0x48))?;
    cpu.edx = mem.u32(at(at(cpu.esi, cpu.ebx), 0x70))?;
    cpu.eax = mem.u32(FRAME)?;
    cpu.esi = add(cpu, cpu.esi, cpu.ebx);
    cmp(cpu, cpu.edx, cpu.eax);
    if cpu.edx as i32 > cpu.eax as i32 {
        cpu.eax = mem.u32(at(cpu.esi, 0x50))?;
        test(cpu, cpu.eax);
        if cpu.eax != 0 {
            return next_sequence(cpu, mem);
        }
    }
    cpu.eax = mem.u32(at(cpu.esi, 0x50))?;
    cpu.xmm[2] = [0; 16];
    cpu.edx = 2;
    cpu.xmm[1] = cpu.xmm[2];
    Ok(mem.call(cpu, BITMAP_CACHED, 0x2a_055f)?)
}

fn sequences_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn next_sequence(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(at(cpu.edi, 0x44))?;
    cpu.ebp = inc(cpu, cpu.ebp);
    cpu.ebx = add(cpu, cpu.ebx, 0x74);
    cmp(cpu, cpu.ebp, cpu.eax);
    if (cpu.ebp as i32) < cpu.eax as i32 {
        return predict_sequence(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    sequences_done(cpu, mem)
}

fn predict_bitmap(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_04f0 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return Ok(mem.ret(cpu, 0)?);
            }
            cpu.ecx = mem.u32(TAGS)?;
            cpu.eax &= 0xffff;
            push(cpu, mem, cpu.ebp)?;
            cpu.eax <<= 4;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(at(at(cpu.eax, cpu.ecx), 8))?;
            cpu.eax = mem.u32(at(cpu.edi, 0x44))?;
            cpu.ebp = zero(cpu);
            test(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                return sequences_done(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = zero(cpu);
            predict_sequence(cpu, mem)
        }
        0x2a_055f => {
            test(cpu, cpu.eax);
            if cpu.eax != 0 {
                return next_sequence(cpu, mem);
            }
            push(cpu, mem, 2)?;
            push(cpu, mem, cpu.esi)?;
            cpu.xmm[1] = cpu.xmm[2];
            Ok(mem.call(cpu, BITMAP_REQUEST, 0x2a_056e)?)
        }
        _ => next_sequence(cpu, mem),
    }
}

fn delete_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let definition = mem.u32(cpu.eax)?;
    cmp(cpu, definition, cpu.esi);
    if definition != cpu.esi {
        return find_next(cpu, mem);
    }
    cpu.ecx = mem.u32(at(cpu.esp, 0xc))?;
    push(cpu, mem, cpu.ecx)?;
    Ok(mem.call(cpu, DELETE_OBJECT, 0x2a_05c1)?)
}

fn find_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = at(cpu.esp, 4);
    push(cpu, mem, cpu.edx)?;
    Ok(mem.call(cpu, NEXT_OBJECT, 0x2a_05cb)?)
}

fn delete_by_definition(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_0580 => {
            sub_esp(cpu, 0x14);
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            mem.set_u32(at(cpu.esp, 4), cpu.eax)?;
            mem.set_u32(at(cpu.esp, 0xc), cpu.eax)?;
            cpu.eax = at(cpu.esp, 4);
            push(cpu, mem, cpu.eax)?;
            mem.set_u32(at(cpu.esp, 0x14), 0x8686_8686)?;
            mem.set_u8(at(cpu.esp, 0xc), 0)?;
            mem.set_u16(at(cpu.esp, 0xe), 0)?;
            Ok(mem.call(cpu, NEXT_OBJECT, 0x2a_05ac)?)
        }
        0x2a_05ac | 0x2a_05cb => {
            test(cpu, cpu.eax);
            mem.set_u32(cpu.esp, cpu.eax)?;
            if cpu.eax != 0 {
                return delete_next(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            Ok(mem.call(cpu, COLLECT, 0x2a_05d8)?)
        }
        0x2a_05c1 => find_next(cpu, mem),
        0x2a_05d8 => {
            cpu.edi = mem.u32(SOUND_ENVIRONMENT)?;
            Ok(mem.call(cpu, ENVIRONMENT_CHANGED, 0x2a_05e3)?)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            add_esp(cpu, 0x14);
            Ok(mem.ret(cpu, 0)?)
        }
    }
}

/// A new effect at the cutscene flag `ax`, facing its yaw and pitch.
fn effect_at_flag(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc != 0x2a_05f0 {
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        add_esp(cpu, 0xc);
        return Ok(mem.ret(cpu, 0)?);
    }
    sub_esp(cpu, 0xc);
    cpu.ecx = mem.u32(SCENARIO)?;
    cpu.eax = extend16(cpu.eax);
    cpu.eax = imul(cpu, cpu.eax, 0x38);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    let flags = mem.u32(at(cpu.ecx, 0x1e4))?;
    cpu.eax = add(cpu, cpu.eax, flags);
    push(cpu, mem, 1)?;
    push(cpu, mem, 1)?;
    fpu(cpu, mem, 0x2a_060b)?;
    cpu.esi = at(cpu.eax, 0x24);
    fpu(cpu, mem, 0x2a_0611)?;
    push(cpu, mem, cpu.edx)?;
    cpu.ebx = at(cpu.esp, 0x14);
    fpu_each(
        cpu,
        mem,
        &[
            0x2a_0618, 0x2a_061b, 0x2a_061d, 0x2a_061f, 0x2a_0623, 0x2a_0626, 0x2a_0628, 0x2a_062a,
            0x2a_062e, 0x2a_0630,
        ],
    )?;
    cpu.eax = mem.u32(UP)?;
    fpu_each(cpu, mem, &[0x2a_0638, 0x2a_063a])?;
    Ok(mem.call(cpu, NEW_EFFECT, 0x2a_0643)?)
}

fn effect_on_marker(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_0650 => {
            sub_esp(cpu, 0x70);
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(at(cpu.esp, 0x78))?;
            cmp(cpu, cpu.ebp, u32::MAX);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            if cpu.ebp != u32::MAX {
                cmp(cpu, cpu.edi, u32::MAX);
                if cpu.edi != u32::MAX {
                    push(cpu, mem, cpu.ebx)?;
                    for word in [1, cpu.esi, cpu.edi] {
                        push(cpu, mem, word)?;
                    }
                    let flag = zero(cpu);
                    low(&mut cpu.ecx, flag as u8);
                    cpu.ebx = at(cpu.esp, 0x18);
                    return Ok(mem.call(cpu, MARKER, 0x2a_0675)?);
                }
            }
        }
        0x2a_0675 => {
            test16(cpu, cpu.eax);
            cpu.ebx = pop(cpu, mem)?;
            if cpu.eax as u16 != 0 {
                load_ss(cpu, 0, mem.u32(ONE)?);
                for word in [0, 0, 0x3f80_0000, u32::MAX, cpu.ebp] {
                    push(cpu, mem, word)?;
                }
                cpu.eax = cpu.edi;
                cpu.edx = zero(cpu);
                return Ok(mem.call(cpu, ATTACH_EFFECT, 0x2a_0698)?);
            }
        }
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    add_esp(cpu, 0x70);
    Ok(mem.ret(cpu, 4)?)
}

/// Whether the game is one where scripts do not damage, and the frame for
/// the damage data.
fn damage_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(OPTIONS)?;
    low(&mut cpu.ecx, mem.u8(at(cpu.eax, 0xc))?);
    sub_esp(cpu, 0x88);
    sub_flags(cpu, cpu.ecx & 0xff, 4, 8);
    Ok(cpu.ecx as u8 == 4)
}

fn damage_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    add_esp(cpu, 0x88);
    Ok(mem.ret(cpu, 4)?)
}

fn damage_at_flag(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_06a0 => {
            if damage_frame(cpu, mem)? {
                return damage_done(cpu, mem);
            }
            cpu.ecx = mem.u32(SCENARIO)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = extend16(cpu.edx);
            cpu.edx = mem.u32(at(cpu.ecx, 0x1e4))?;
            cpu.esi = imul(cpu, cpu.esi, 0x38);
            cpu.esi = add(cpu, cpu.esi, cpu.edx);
            cpu.edx = mem.u32(at(cpu.esp, 0x90))?;
            push(cpu, mem, cpu.edx)?;
            cpu.edx = at(cpu.esp, 8);
            mem.set_u16(at(cpu.esp, 0x84), 0xffff)?;
            Ok(mem.call(cpu, DAMAGE_DATA, 0x2a_06e3)?)
        }
        0x2a_06e3 => {
            cpu.edx = at(cpu.esi, 0x24);
            cpu.esi = cpu.edx;
            cpu.eax = mem.u32(cpu.esi)?;
            mem.set_u32(at(cpu.esp, 0x34), cpu.eax)?;
            cpu.ecx = mem.u32(at(cpu.esi, 4))?;
            mem.set_u32(at(cpu.esp, 0x38), cpu.ecx)?;
            cpu.esi = mem.u32(at(cpu.esi, 8))?;
            mem.set_u32(at(cpu.esp, 0x3c), cpu.esi)?;
            mem.set_u32(at(cpu.esp, 0x30), cpu.esi)?;
            cpu.esi = at(cpu.esp, 0x20);
            mem.set_u32(at(cpu.esp, 0x28), cpu.eax)?;
            mem.set_u32(at(cpu.esp, 0x2c), cpu.ecx)?;
            Ok(mem.call(cpu, LOCATION, 0x2a_0711)?)
        }
        0x2a_0711 => {
            push(cpu, mem, u32::MAX)?;
            cpu.eax = at(cpu.esp, 8);
            push(cpu, mem, cpu.eax)?;
            Ok(mem.call(cpu, DAMAGE_AREA, 0x2a_071d)?)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            damage_done(cpu, mem)
        }
    }
}

fn damage_member(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    Ok(mem.call(cpu, DAMAGE_ONE, 0x2a_0776)?)
}

fn damage_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cmp(cpu, cpu.eax, u32::MAX);
    cpu.edi = cpu.eax;
    if cpu.eax != u32::MAX {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(at(cpu.esp, 0x10))?;
        return damage_member(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn damage_list(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_0730 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(at(cpu.esp, 8))?;
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            cmp(cpu, cpu.ecx, u32::MAX);
            push(cpu, mem, cpu.edi)?;
            if cpu.ecx == u32::MAX {
                return damage_first(cpu, mem);
            }
            list_head(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = at(cpu.esp, 0x10);
            mem.set_u32(at(cpu.esp, 0x10), cpu.eax)?;
            Ok(mem.call(cpu, LIST_FIRST, 0x2a_0762)?)
        }
        0x2a_0762 => {
            cpu.ebx = pop(cpu, mem)?;
            damage_first(cpu, mem)
        }
        _ => {
            next_member(cpu, mem)?;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                return damage_member(cpu, mem);
            }
            cpu.esi = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            Ok(mem.ret(cpu, 4)?)
        }
    }
}

fn damage_object(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_07c0 => {
            if damage_frame(cpu, mem)? {
                return damage_done(cpu, mem);
            }
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                return damage_done(cpu, mem);
            }
            cpu.ecx = mem.u32(at(cpu.esp, 0x8c))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = at(cpu.esp, 8);
            mem.set_u16(at(cpu.esp, 0x84), 0xffff)?;
            Ok(mem.call(cpu, DAMAGE_DATA, 0x2a_07f4)?)
        }
        0x2a_07f4 => {
            cpu.esi = at(cpu.esp, 0x28);
            cpu.eax = cpu.edi;
            Ok(mem.call(cpu, OBJECT_ORIGIN, 0x2a_07ff)?)
        }
        0x2a_07ff => {
            cpu.edx = mem.u32(at(cpu.esp, 0x28))?;
            cpu.eax = mem.u32(at(cpu.esp, 0x2c))?;
            cpu.ecx = mem.u32(at(cpu.esp, 0x30))?;
            mem.set_u32(at(cpu.esp, 0x34), cpu.edx)?;
            cpu.edx = cpu.esi;
            cpu.esi = at(cpu.esp, 0x20);
            mem.set_u32(at(cpu.esp, 0x38), cpu.eax)?;
            mem.set_u32(at(cpu.esp, 0x3c), cpu.ecx)?;
            Ok(mem.call(cpu, LOCATION, 0x2a_0822)?)
        }
        0x2a_0822 => {
            for word in [0, u32::MAX, u32::MAX, u32::MAX, cpu.edi] {
                push(cpu, mem, word)?;
            }
            cpu.edx = at(cpu.esp, 0x18);
            push(cpu, mem, cpu.edx)?;
            Ok(mem.call(cpu, DAMAGE_APPLY, 0x2a_0835)?)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            damage_done(cpu, mem)
        }
    }
}

/// From input user `eax` on, the first signed in: `ecx` walks their slots.
fn scan_users(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    loop {
        let player = mem.u32(cpu.ecx)?;
        cmp(cpu, player, u32::MAX);
        if player != u32::MAX {
            return Ok(true);
        }
        cpu.eax = inc(cpu, cpu.eax);
        cpu.ecx = add(cpu, cpu.ecx, 4);
        cmp(cpu, cpu.eax, 4);
        if cpu.eax as i32 >= 4 {
            return Ok(false);
        }
    }
}

/// Damage the unit of the user `ebx` and of each after it.
fn damage_users(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cmp(cpu, cpu.ebx, u32::MAX);
        if cpu.ebx != u32::MAX {
            cpu.eax = mem.u32(at(at(cpu.esi, cpu.ebx.wrapping_mul(4)), 0xc))?;
            cmp(cpu, cpu.eax, u32::MAX);
            let present = cpu.eax != u32::MAX;
            low(&mut cpu.ecx, present.into());
            test8(cpu, cpu.ecx);
            if present {
                cpu.ecx = mem.u32(PLAYERS)?;
                cpu.edx = mem.u32(at(cpu.ecx, 0x44))?;
                cpu.eax = and(cpu, cpu.eax, 0xffff);
                cpu.eax = imul(cpu, cpu.eax, 0x21c);
                cpu.edi = mem.u32(at(at(cpu.eax, cpu.edx), 0x2c))?;
                cmp(cpu, cpu.edi, u32::MAX);
                if cpu.edi != u32::MAX {
                    cpu.eax = mem.u32(at(cpu.esp, 0x98))?;
                    push(cpu, mem, cpu.eax)?;
                    cpu.edx = at(cpu.esp, 0x10);
                    mem.set_u16(at(cpu.esp, 0x8c), 0xffff)?;
                    return Ok(mem.call(cpu, DAMAGE_DATA, 0x2a_08d6)?);
                }
            }
        }
        if !next_user(cpu, mem)? {
            return users_done(cpu, mem);
        }
    }
}

/// `ebx`: the user after it, or none.
fn next_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = or(cpu, cpu.edx, u32::MAX);
    cmp(cpu, cpu.ebx, u32::MAX);
    cpu.eax = if cpu.ebx == u32::MAX {
        zero(cpu)
    } else {
        at(cpu.ebx, 1)
    };
    cmp(cpu, cpu.eax, 4);
    if (cpu.eax as i32) < 4 {
        cpu.ecx = at(at(cpu.esi, cpu.eax.wrapping_mul(4)), 0xc);
        if scan_users(cpu, mem)? {
            cpu.edx = cpu.eax;
        }
    }
    cmp(cpu, cpu.edx, u32::MAX);
    cpu.ebx = cpu.edx;
    Ok(cpu.edx != u32::MAX)
}

fn users_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    damage_done(cpu, mem)
}

fn damage_players(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x2a_0840 => {
            if damage_frame(cpu, mem)? {
                return damage_done(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(PLAYER_GLOBALS)?;
            cpu.ebx = or(cpu, cpu.ebx, u32::MAX);
            cpu.eax = zero(cpu);
            cpu.ecx = at(cpu.esi, 0xc);
            if scan_users(cpu, mem)? {
                cpu.ebx = cpu.eax;
            }
            cmp(cpu, cpu.ebx, u32::MAX);
            if cpu.ebx == u32::MAX {
                cpu.esi = pop(cpu, mem)?;
                cpu.ebx = pop(cpu, mem)?;
                return damage_done(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            damage_users(cpu, mem)
        }
        0x2a_08d6 => {
            cpu.esi = at(cpu.esp, 0x30);
            cpu.eax = cpu.edi;
            Ok(mem.call(cpu, OBJECT_ORIGIN, 0x2a_08e1)?)
        }
        0x2a_08e1 => {
            cpu.edx = mem.u32(at(cpu.esp, 0x34))?;
            cpu.ecx = mem.u32(at(cpu.esp, 0x30))?;
            cpu.eax = mem.u32(at(cpu.esp, 0x38))?;
            mem.set_u32(at(cpu.esp, 0x40), cpu.edx)?;
            cpu.edx = cpu.esi;
            cpu.esi = at(cpu.esp, 0x28);
            mem.set_u32(at(cpu.esp, 0x3c), cpu.ecx)?;
            mem.set_u32(at(cpu.esp, 0x44), cpu.eax)?;
            Ok(mem.call(cpu, LOCATION, 0x2a_0904)?)
        }
        0x2a_0904 => {
            for word in [0, u32::MAX, u32::MAX, u32::MAX, cpu.edi] {
                push(cpu, mem, word)?;
            }
            cpu.ecx = at(cpu.esp, 0x20);
            push(cpu, mem, cpu.ecx)?;
            Ok(mem.call(cpu, DAMAGE_APPLY, 0x2a_0917)?)
        }
        _ => {
            cpu.esi = mem.u32(PLAYER_GLOBALS)?;
            if next_user(cpu, mem)? {
                return damage_users(cpu, mem);
            }
            users_done(cpu, mem)
        }
    }
}

/// The level the controller `ecx`'s profile last played, or the first.
fn last_level_played(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = and(cpu, cpu.esp, !7);
    sub_esp(cpu, 0x1e0);
    cpu.ecx = extend16(cpu.ecx);
    cmp(cpu, cpu.ecx, u32::MAX);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = 1;
    if cpu.ecx != u32::MAX {
        cpu.ecx = imul(cpu, cpu.ecx, 0xc70);
        cpu.ecx = add(cpu, cpu.ecx, PORTS);
        cpu.edx = cpu.ecx;
        if cpu.ecx != 0 {
            let flags = mem.u8(cpu.edx)?;
            test8(cpu, u32::from(flags & 0x10));
            if flags & 0x10 != 0 {
                cpu.esi = at(cpu.edx, 0x18);
                cpu.ecx = 0x78;
                cpu.edi = at(cpu.esp, 8);
                while cpu.ecx != 0 {
                    let word = mem.u32(cpu.esi)?;
                    mem.set_u32(cpu.edi, word)?;
                    cpu.esi = at(cpu.esi, stride(cpu));
                    cpu.edi = at(cpu.edi, stride(cpu));
                    cpu.ecx -= 1;
                }
                let profile = mem.u32(at(cpu.edx, 0x1f8))?;
                cmp(cpu, profile, u32::MAX);
                if profile != u32::MAX {
                    cpu.eax = mem.u32(at(cpu.esp, 0x64))?;
                }
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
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
            .map_err(|_| anyhow::anyhow!("unknown script runtime method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && (dispatch.has_generated(entry)
                    || !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))),
            "duplicate script runtime method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected script runtime method at {entry:#x}"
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
