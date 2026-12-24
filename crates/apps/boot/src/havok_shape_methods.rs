//! Havok shape methods: convex and mesh shape queries, the level shape's key
//! walk, material lookup and the model-region mapping, as native Rust. Guest
//! memory is read and written in the retail order, calls run at their retail
//! sites, and registers, flags, SSE and x87 state are left as the original
//! leaves them. State lives in the guest's registers and stack, so each body
//! takes the address it starts or resumes at.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:havok-shape";
pub(crate) const NAME: &str = "Havok shape method";

const OBJECTS: u32 = 0x4e0300;
const TAGS: u32 = 0x4e3b44;
/// The loaded structure's globals.
const LEVEL: u32 = 0x4e0340;
/// The loaded scenario.
const SCENARIO: u32 = 0x4e0348;
const GAME_GLOBALS: u32 = 0x4e034c;
const PLACEMENTS: u32 = 0x4e0350;
const COMPONENTS: u32 = 0x51e9b8;
/// The level shape's object slots, one handle per key.
const SLOTS: u32 = 0x51e9cc;
const NO_MATERIAL: u32 = 0x54e898;
const ONE: u32 = 0x45dbc0;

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

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    /// The return addresses of its calls.
    resumes: &'static [u32],
    /// The callees named in the body.
    targets: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    targets: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        targets,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x181a80, 331, 0x44457e41571d864a, physics_regions, &[0x181b77], &[0x181cf0]),
    site(0x181cf0, 192, 0x36ad6a3a1f4a1216, region_permutation, &[], &[]),
    site(0x181e90, 66, 0xbd26ae4f9a962020, scales_differ, &[], &[]),
    site(0x181ee0, 155, 0xdc34b1a79edb071c, mass_ratio, &[], &[]),
    site(0x181f80, 154, 0x6ab32ec9b9ad4dd5, inertia_columns, &[], &[]),
    site(0x182180, 34, 0xdecc67c09dc69acd, is_compound, &[0x182188], &[]),
    site(0x1829b0, 233, 0x1e8cc78eb8e97ecb, closest_hit, &[0x1829fc, 0x182a18], &[0x183da0, 0x1cf280]),
    site(0x182b90, 503, 0x57505f2a4d57f1eb, shape_material,
        &[0x182ba1, 0x182bb0, 0x182bc0, 0x182bfe, 0x182c69], &[0x1ee410, 0x1cf280]),
    site(0x183da0, 26, 0x0069ca86ec0093a7, root_collidable, &[], &[]),
    site(0x183dc0, 43, 0x79104878abb2d7c6, inverse_mass, &[], &[]),
    site(0x183df0, 43, 0xbc5e24182cfd2ba5, inverse_value, &[], &[]),
    site(0x183e20, 10, 0x8b7b8e382db09164, byte_is_set, &[], &[]),
    site(0x183e30, 11, 0xe8170a00ecbe11fb, set_byte, &[], &[]),
    site(0x1edbc0, 73, 0xe401ab325f3b1f75, allocate_slots, &[0x1edbff], &[0x163ba0]),
    site(0x1edc10, 225, 0x759232930418cd79, assign_slots, &[0x1edccd], &[0xd5910]),
    site(0x1eded0, 97, 0x18b580cd853e3a31, transformed_vertices,
        &[0x1edeff, 0x1edf25], &[0x2da610, 0x2fe730]),
    site(0x1ee350, 123, 0x9dd10ff4ad01fdb8, support_vertex, &[], &[]),
    site(0x1ee3d0, 62, 0xda7bdd1cbd7aafca, vertices_of_ids, &[], &[]),
    site(0x1ee410, 95, 0x15e1acaa6f04227e, global_material, &[], &[]),
    site(0x1ee470, 24, 0x5e877c4f44fa33b7, child_count, &[], &[]),
    site(0x1ee490, 16, 0x30de715293682870, first_key, &[0x1ee495], &[]),
    site(0x1ee4a0, 34, 0x16021a0b3b8bb44f, next_key, &[0x1ee4af], &[]),
    site(0x1ee4d0, 44, 0xe73953898e1c077a, cast_ray_checked, &[0x1ee4f3], &[0x1edd00]),
    site(0x1ee500, 33, 0x0293dc368a0d6749, cast_ray_filtered, &[0x1ee519], &[0x1edd00]),
    site(0x1ee800, 22, 0x6b170c46f4109bce, cull_forward, &[0x1ee813], &[0x1ee5b0]),
    // The constructor publishes the surface shape vtable at 0x4560f8.
    site(0x1eed40, 671, 0x6e735356c6e6bd9a, level_bounds, &[], &[
        0x1eefe0, 0x2d7210, 0x2d7240, 0x2fbb30, 0x072c70, 0x09bec0, 0x1ef040,
        0x2fbdc0, 0x2fbb70, 0x2fbe90, 0x1edf40, 0x1ef6d0, 0x1ef950, 0x11ca70,
    ]),
    site(0x1ef3e0, 268, 0xc1ba49caacfecc12, key_is_alive, &[0x1ef442], &[0x184000]),
    site(0x1ef500, 462, 0x05ff4aa1aeb0d153, next_instance_key, &[0x1ef53c, 0x1ef54f], &[0x20a9a0]),
    site(0x1ef6d0, 320, 0x7eaf29ad6882e737, next_level_key,
        &[0x1ef7b8, 0x1ef7c6, 0x1ef7db, 0x1ef7e8], &[0x1ef500, 0x1ef810, 0x20a9a0]),
    site(0x1ef810, 192, 0x0664867f656f642d, next_object, &[0x1ef84e, 0x1ef8a5], &[0x1ef8d0]),
    site(0x1ef8d0, 113, 0x9b3041e78b823b8d, object_keys,
        &[0x1ef8da, 0x1ef92a, 0x1ef938], &[0x10a520, 0x1ef500]),
    site(0x1efac0, 9, 0x4f882f1b2bec438f, shape_radius, &[], &[]),
];

fn site_at(entry: u32) -> Option<&'static Site> {
    let i = SITES.binary_search_by_key(&entry, |s| s.entry).ok()?;
    Some(&SITES[i])
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// Direct callees and the callbacks installed by the level shape constructor.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.targets.iter().copied())
        .filter(|&t| site_at(t).is_none())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let site = site_at(entry)
            .ok_or_else(|| anyhow::anyhow!("unknown Havok shape method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok shape method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok shape method at {entry:#x}"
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

// Memory.

fn half(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(u16::from_le_bytes(mem.read::<2>(addr)?)))
}

fn sx16(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(i16::from_le_bytes(mem.read::<2>(addr)?) as u32)
}

fn sx8(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(mem.u8(addr)? as i8 as u32)
}

fn set_half(register: &mut u32, value: u32) {
    *register = (*register & 0xffff_0000) | (value & 0xffff);
}

fn set_low(register: &mut u32, value: u32) {
    *register = (*register & 0xffff_ff00) | (value & 0xff);
}

fn esp(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.esp.wrapping_add(offset)
}

// Integer flags.

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn test(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value);
}

fn test8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn and(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a & b);
    a & b
}

fn or(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(cpu, a | b);
    a | b
}

/// `inc` and `dec` keep CF.
fn keeping_carry(cpu: &mut CpuAbi, f: impl FnOnce(&mut CpuAbi) -> u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    let value = f(cpu);
    cpu.eflags = (cpu.eflags & !1) | carry;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | defined;
    value
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| add(c, a, 1))
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| sub(c, a, 1))
}

/// The flags of a shift by 1 to 31: AF is undefined, and OF unless by one.
fn shifted(cpu: &mut CpuAbi, value: u32, carry: bool, overflow: bool, count: u32) -> u32 {
    let old = cpu.eflags & 0x800;
    logic_flags(cpu, value);
    cpu.eflags = (cpu.eflags & !0x801) | u32::from(carry);
    cpu.eflags_defined |= 1;
    if count == 1 {
        cpu.eflags |= u32::from(overflow) << 11;
        cpu.eflags_defined |= 0x800;
    } else {
        cpu.eflags |= old;
        cpu.eflags_defined &= !0x800;
    }
    value
}

fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    if count == 0 {
        return a;
    }
    let value = a << count;
    let carry = (a >> (32 - count)) & 1 != 0;
    shifted(cpu, value, carry, (value >> 31 != 0) != carry, count)
}

fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let carry = (a >> (count - 1)) & 1 != 0;
    shifted(cpu, a >> count, carry, a >> 31 != 0, count)
}

fn sar(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let carry = (a >> (count - 1)) & 1 != 0;
    shifted(cpu, ((a as i32) >> count) as u32, carry, false, count)
}

/// CF and OF report an overflow; SF, ZF, AF and PF are undefined.
fn multiplied(cpu: &mut CpuAbi, overflow: bool) {
    cpu.eflags = (cpu.eflags & !0x801) | if overflow { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined | 0x801) & !0xd4;
}

fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    multiplied(cpu, i64::from(wide as i32) != wide);
    wide as u32
}

// SSE and x87.

fn load_ss(cpu: &mut CpuAbi, mem: &Guest, x: usize, addr: u32) -> Result<(), GuestFault> {
    let bytes = mem.read::<4>(addr)?;
    cpu.xmm[x] = [0; 16];
    cpu.xmm[x][..4].copy_from_slice(&bytes);
    Ok(())
}

fn store_ss(cpu: &CpuAbi, mem: &mut Guest, x: usize, addr: u32) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[x];
    mem.write(addr, [a, b, c, d])
}

/// A 16-byte `movaps` operand, which must be aligned.
fn load_ps(mem: &Guest, pc: u32, addr: u32) -> Result<[u8; 16], Trap> {
    aligned(pc, addr)?;
    Ok(mem.read::<16>(addr)?)
}

fn store_ps(mem: &mut Guest, pc: u32, addr: u32, value: [u8; 16]) -> Result<(), Trap> {
    aligned(pc, addr)?;
    Ok(mem.write(addr, value)?)
}

fn aligned(pc: u32, addr: u32) -> Result<(), Trap> {
    if addr & 15 != 0 {
        return Err(Trap::Exception(pc, GuestException::GeneralProtection));
    }
    Ok(())
}

fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, dst: usize, src: usize) -> Result<(), Trap> {
    let args = [cpu.xmm[dst], cpu.xmm[src]].map(u128::from_le_bytes);
    let result = ir::interp::sse_op(&mut cpu.mxcsr, op, &args)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
    cpu.xmm[dst] = result.to_le_bytes();
    Ok(())
}

fn low(cpu: &CpuAbi, x: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[x]) as u32
}

/// Commit flags only on a completed compare. JA requires both CF and ZF clear.
fn compare(cpu: &mut CpuAbi, pc: u32, op: SseOp, x: usize, source: u32) -> Result<bool, Trap> {
    let args = [u128::from(low(cpu, x)), source.into()];
    let flags = ir::interp::sse_op(&mut cpu.mxcsr, op, &args)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))? as u32;
    cpu.eflags = (cpu.eflags & !0x8d5) | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(flags & 0x41 == 0)
}

fn above(cpu: &mut CpuAbi, pc: u32, x: usize, y: usize) -> Result<bool, Trap> {
    compare(cpu, pc, SseOp::Comiss, x, low(cpu, y))
}

/// `lahf; test ah,44h` after `ucomiss`: whether the operands compared equal.
fn equal(cpu: &mut CpuAbi) -> bool {
    let ah = (cpu.eflags & 0xd5) | 2;
    cpu.eax = (cpu.eax & 0xffff_00ff) | (ah << 8);
    test8(cpu, ah & 0x44);
    (ah & 0x44) == 0x40
}

struct Operands<'a> {
    mem: &'a Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // No instruction here stores through x87.
    fn write(&mut self, addr: u32, _: &[u8]) -> Result<(), u32> {
        Err(addr)
    }
}

/// One x87 load or divide of a dword at `operand`.
fn x87(
    cpu: &mut CpuAbi,
    mem: &Guest,
    pc: u32,
    code: &[u8],
    opcode: u16,
    operand: u32,
) -> Result<(), Trap> {
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands { mem, fault: None };
    if cpu.x87.status & 0x80 != 0 {
        return Err(Trap::Exception(
            pc,
            GuestException::FpError {
                status: cpu.x87.status,
            },
        ));
    }
    let ins = Decoder::with_ip(32, code, pc.into(), DecoderOptions::NONE).decode();
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.map_or(Trap::Unmodelled(pc), Trap::Memory));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = opcode;
    interp.x87.data_pointer = operand;
    interp.x87.data_selector = GUEST_DS;
    cpu.x87 = lifted::cpu::from_interp(&interp).x87;
    Ok(())
}

// Small queries.

fn root_collidable(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    // Each non-null link is another iteration with ECX as the input.
    // Yield long or cyclic chains to the dispatcher without extra reads.
    for _ in 0..256 {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc))?;
        test(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            return Ok(mem.ret(cpu, 0)?);
        }
        cpu.eax = cpu.ecx;
    }
    Ok(TransferAbi::jump(0x183da0))
}

fn inverse_mass(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x3c))?;
    load_ss(cpu, mem, 0, cpu.eax.wrapping_add(0x2c))?;
    cpu.xmm[1] = [0; 16];
    compare(cpu, 0x183dcc, SseOp::Ucomiss, 0, low(cpu, 1))?;
    if !equal(cpu) {
        load_ss(cpu, mem, 1, ONE)?;
        sse(cpu, 0x183ddd, SseOp::DivSs, 1, 0)?;
    }
    store_ss(cpu, mem, 1, cpu.esp)?;
    x87(cpu, mem, 0x183de6, &[0xd9, 0x04, 0x24], 0x104, cpu.esp)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn inverse_value(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const ZERO: u32 = 0x45dbd8;
    push(cpu, mem, cpu.ecx)?;
    load_ss(cpu, mem, 0, cpu.ecx.wrapping_add(0x2c))?;
    compare(cpu, 0x183df6, SseOp::Ucomiss, 0, mem.u32(ZERO)?)?;
    let same = equal(cpu);
    store_ss(cpu, mem, 0, cpu.esp)?;
    if same {
        x87(
            cpu,
            mem,
            0x183e08,
            &[0xd9, 0x05, 0xd8, 0xdb, 0x45, 0],
            0x105,
            ZERO,
        )?;
    } else {
        x87(
            cpu,
            mem,
            0x183e10,
            &[0xd9, 0x05, 0xc0, 0xdb, 0x45, 0],
            0x105,
            ONE,
        )?;
        x87(cpu, mem, 0x183e16, &[0xd8, 0x34, 0x24], 0x034, cpu.esp)?;
    }
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn shape_radius(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    x87(
        cpu,
        mem,
        0x1efac0,
        &[0xd9, 0x05, 0xd8, 0xdb, 0x45, 0],
        0x105,
        0x45dbd8,
    )?;
    Ok(mem.ret(cpu, 4)?)
}

fn byte_is_set(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let byte = mem.u8(cpu.ecx)?;
    set_low(&mut cpu.edx, byte.into());
    cpu.eax = 0;
    test8(cpu, byte.into());
    cpu.eax = u32::from(byte != 0);
    Ok(mem.ret(cpu, 0)?)
}

fn set_byte(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ecx;
    let byte = mem.u8(esp(cpu, 4))?;
    set_low(&mut cpu.ecx, byte.into());
    mem.set_u8(cpu.eax, byte)?;
    Ok(mem.ret(cpu, 4)?)
}

fn scales_differ(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    load_ss(cpu, mem, 2, 0x45dc70)?;
    let mut differ = false;
    if !above(cpu, 0x181e98, 2, 0)? && !above(cpu, 0x181e9d, 2, 1)? {
        sse(cpu, 0x181ea2, SseOp::DivSs, 0, 1)?;
        load_ss(cpu, mem, 1, 0x54e870)?;
        if !above(cpu, 0x181eae, 1, 0)? {
            load_ss(cpu, mem, 1, 0x44541c)?;
            if !above(cpu, 0x181ebb, 0, 1)? {
                cpu.xmm[1] = cpu.xmm[0];
            }
        }
        compare(cpu, 0x181ec3, SseOp::Ucomiss, 1, low(cpu, 0))?;
        differ = !equal(cpu);
    }
    if differ {
        set_low(&mut cpu.eax, 1);
    } else {
        set_low(&mut cpu.eax, 0);
        logic_flags(cpu, 0);
    }
    Ok(mem.ret(cpu, 0)?)
}

fn mass_ratio(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x3c))?;
    load_ss(cpu, mem, 3, cpu.eax.wrapping_add(0x2c))?;
    cpu.xmm[1] = [0; 16];
    load_ss(cpu, mem, 2, ONE)?;
    compare(cpu, 0x181ef3, SseOp::Ucomiss, 3, low(cpu, 1))?;
    if !equal(cpu) {
        cpu.xmm[0] = cpu.xmm[2];
        sse(cpu, 0x181f04, SseOp::DivSs, 0, 3)?;
    } else {
        cpu.xmm[0] = cpu.xmm[1];
    }
    cpu.eax = mem.u32(esp(cpu, 4))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x3c))?;
    load_ss(cpu, mem, 3, cpu.eax.wrapping_add(0x2c))?;
    compare(cpu, 0x181f14, SseOp::Ucomiss, 3, low(cpu, 1))?;
    if !equal(cpu) {
        cpu.xmm[1] = cpu.xmm[2];
        sse(cpu, 0x181f20, SseOp::DivSs, 1, 3)?;
    }
    load_ss(cpu, mem, 3, 0x45dc70)?;
    let small = above(cpu, 0x181f2c, 3, 0)?;
    store_ss(cpu, mem, 2, cpu.edx)?;
    store_ss(cpu, mem, 2, cpu.ecx)?;
    if small || above(cpu, 0x181f39, 3, 1)? {
        return Ok(mem.ret(cpu, 0)?);
    }
    sse(cpu, 0x181f3e, SseOp::DivSs, 0, 1)?;
    if !above(cpu, 0x181f42, 0, 3)? {
        return Ok(mem.ret(cpu, 0)?);
    }
    load_ss(cpu, mem, 1, 0x54e870)?;
    if above(cpu, 0x181f4f, 1, 0)? {
        sse(cpu, 0x181f54, SseOp::DivSs, 0, 1)?;
        store_ss(cpu, mem, 0, cpu.edx)?;
        store_ss(cpu, mem, 2, cpu.ecx)?;
        return Ok(mem.ret(cpu, 0)?);
    }
    load_ss(cpu, mem, 1, 0x44541c)?;
    if above(cpu, 0x181f69, 0, 1)? {
        sse(cpu, 0x181f6e, SseOp::DivSs, 1, 0)?;
        store_ss(cpu, mem, 1, cpu.edx)?;
        store_ss(cpu, mem, 2, cpu.ecx)?;
    }
    Ok(mem.ret(cpu, 0)?)
}

/// Copy a shape's three columns and translation to four aligned rows.
fn inertia_columns(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = and(cpu, cpu.esp, 0xffff_fff0);
    cpu.esp = sub(cpu, cpu.esp, 0x10);
    let (from, to) = (cpu.ecx, cpu.eax);
    // The first column loads its second and third word before the store.
    load_ss(cpu, mem, 0, from.wrapping_add(0xc))?;
    cpu.edx = mem.u32(from.wrapping_add(4))?;
    load_ss(cpu, mem, 1, from.wrapping_add(8))?;
    mem.set_u32(to, cpu.edx)?;
    store_ss(cpu, mem, 1, to.wrapping_add(4))?;
    store_ss(cpu, mem, 0, to.wrapping_add(8))?;
    cpu.xmm[0] = [0; 16];
    store_ss(cpu, mem, 0, to.wrapping_add(0xc))?;
    for (at, first) in [(0x10u32, 0x10u32), (0x20, 0x1c)] {
        if first == 0x10 {
            cpu.edx = mem.u32(from.wrapping_add(first))?;
            load_ss(cpu, mem, 1, from.wrapping_add(first + 8))?;
            load_ss(cpu, mem, 2, from.wrapping_add(first + 4))?;
        } else {
            load_ss(cpu, mem, 1, from.wrapping_add(first + 8))?;
            cpu.edx = mem.u32(from.wrapping_add(first))?;
            load_ss(cpu, mem, 2, from.wrapping_add(first + 4))?;
        }
        mem.set_u32(to.wrapping_add(at), cpu.edx)?;
        store_ss(cpu, mem, 2, to.wrapping_add(at + 4))?;
        store_ss(cpu, mem, 1, to.wrapping_add(at + 8))?;
        store_ss(cpu, mem, 0, to.wrapping_add(at + 0xc))?;
    }
    for (i, offset) in [0x28u32, 0x2c, 0x30].into_iter().enumerate() {
        load_ss(cpu, mem, 1, from.wrapping_add(offset))?;
        store_ss(cpu, mem, 1, esp(cpu, 4 * i as u32))?;
    }
    store_ss(cpu, mem, 0, esp(cpu, 0xc))?;
    cpu.xmm[0] = load_ps(mem, 0x18200e, cpu.esp)?;
    store_ps(mem, 0x182012, to.wrapping_add(0x30), cpu.xmm[0])?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn is_compound(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x182180 {
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        set_low(&mut cpu.ebx, 0);
        logic_flags(cpu, 0);
        let target = mem.u32(cpu.eax.wrapping_add(0x14))?;
        return Ok(mem.call(cpu, target, 0x182188)?);
    }
    cpu.eax = dec(cpu, cpu.eax);
    cmp(cpu, cpu.eax, 0x17);
    if cpu.eax <= 0x17 {
        cpu.ecx = u32::from(mem.u8(cpu.eax.wrapping_add(0x1821ac))?);
        let case = mem.u32(cpu.ecx.wrapping_mul(4).wrapping_add(0x1821a4))?;
        match case {
            0x18219c => set_low(&mut cpu.ebx, 1),
            0x18219e => {}
            _ => return Ok(TransferAbi::jump(case)),
        }
    }
    let answer = cpu.ebx;
    set_low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn child_count(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xc))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x28))?;
    test(cpu, cpu.eax);
    if cpu.eax as i32 > 0 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x2c))?;
        cpu.edx = cpu.eax;
        let at = cpu
            .ecx
            .wrapping_add(cpu.edx.wrapping_mul(8))
            .wrapping_sub(4);
        let flag = u32::from(mem.u8(at)? & 0x10);
        test8(cpu, flag);
        if flag != 0 {
            cpu.eax = dec(cpu, cpu.eax);
        }
    }
    Ok(mem.ret(cpu, 0)?)
}

fn first_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1ee490 {
        cpu.eax = mem.u32(cpu.ecx)?;
        let target = mem.u32(cpu.eax.wrapping_add(0x28))?;
        return Ok(mem.call(cpu, target, 0x1ee495)?);
    }
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    test(cpu, cpu.eax);
    cpu.ecx = u32::from(cpu.eax as i32 > 0);
    cpu.ecx = dec(cpu, cpu.ecx);
    cpu.eax = cpu.ecx;
    Ok(mem.ret(cpu, 0)?)
}

fn next_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1ee4a0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(esp(cpu, 8))?;
        cmp(cpu, cpu.esi, u32::MAX);
        if cpu.esi != u32::MAX {
            cpu.eax = mem.u32(cpu.ecx)?;
            let target = mem.u32(cpu.eax.wrapping_add(0x28))?;
            return Ok(mem.call(cpu, target, 0x1ee4af)?);
        }
    } else {
        cpu.eax = dec(cpu, cpu.eax);
        cmp(cpu, cpu.esi, cpu.eax);
        if cpu.esi < cpu.eax {
            cpu.eax = cpu.esi.wrapping_add(1);
            cpu.esi = pop(cpu, mem)?;
            return Ok(mem.ret(cpu, 4)?);
        }
    }
    cpu.eax = or(cpu, cpu.eax, u32::MAX);
    cpu.esi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 4)?)
}

fn cast_ray_checked(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1ee4f3 {
        cpu.edi = pop(cpu, mem)?;
        return Ok(mem.ret(cpu, 8)?);
    }
    cpu.eax = cpu.ecx;
    cpu.ecx = mem.u32(esp(cpu, 8))?;
    test(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        cpu.eax = 0;
        logic_flags(cpu, 0);
        return Ok(mem.ret(cpu, 8)?);
    }
    cpu.edx = mem.u32(esp(cpu, 4))?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x30))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    cpu.edi = 0;
    logic_flags(cpu, 0);
    Ok(mem.call(cpu, 0x1edd00, 0x1ee4f3)?)
}

fn cast_ray_filtered(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1ee519 {
        return Ok(mem.ret(cpu, 4)?);
    }
    test(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        cpu.eax = 0;
        logic_flags(cpu, 0);
        return Ok(mem.ret(cpu, 4)?);
    }
    push(cpu, mem, cpu.edx)?;
    cpu.edx = mem.u32(esp(cpu, 8))?;
    push(cpu, mem, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x30))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc))?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    Ok(mem.call(cpu, 0x1edd00, 0x1ee519)?)
}

fn cull_forward(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1ee813 {
        return Ok(mem.ret(cpu, 8)?);
    }
    cpu.eax = mem.u32(esp(cpu, 4))?;
    push(cpu, mem, 1)?;
    push(cpu, mem, 1)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(esp(cpu, 0x14))?;
    push(cpu, mem, cpu.ecx)?;
    Ok(mem.call(cpu, 0x1ee5b0, 0x1ee813)?)
}

// Vertices.

/// `ecx` holds the vertices from `+0x20`: copy the one furthest along the
/// direction to the output.
fn support_vertex(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = and(cpu, cpu.esp, 0xffff_fff0);
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    load_ss(cpu, mem, 1, 0x4409d4)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = 0;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    test(cpu, cpu.edx);
    if cpu.edx as i32 > 0 {
        cpu.esi = mem.u32(cpu.ebp.wrapping_add(8))?;
        cpu.xmm[2] = load_ps(mem, 0x1ee370, cpu.esi)?;
        cpu.esi = cpu.ecx.wrapping_add(0x20);
        loop {
            cpu.xmm[0] = load_ps(mem, 0x1ee376, cpu.esi)?;
            sse(cpu, 0x1ee379, SseOp::MulPs, 0, 2)?;
            // shufps 55h and AAh broadcast the second and third lanes.
            let broadcast =
                |v: [u8; 16], i: usize| -> [u8; 16] { std::array::from_fn(|b| v[4 * i + b % 4]) };
            cpu.xmm[3] = broadcast(cpu.xmm[0], 1);
            cpu.xmm[4] = cpu.xmm[0];
            sse(cpu, 0x1ee386, SseOp::AddSs, 3, 0)?;
            cpu.xmm[4] = broadcast(cpu.xmm[0], 2);
            cpu.ebx = esp(cpu, 0xc);
            sse(cpu, 0x1ee392, SseOp::AddSs, 4, 3)?;
            store_ss(cpu, mem, 4, cpu.ebx)?;
            load_ss(cpu, mem, 0, esp(cpu, 0xc))?;
            if above(cpu, 0x1ee3a0, 0, 1)? {
                cpu.xmm[1] = cpu.xmm[0];
                cpu.edi = cpu.eax;
            }
            cpu.eax = inc(cpu, cpu.eax);
            cpu.esi = add(cpu, cpu.esi, 0x10);
            cmp(cpu, cpu.eax, cpu.edx);
            if cpu.eax as i32 >= cpu.edx as i32 {
                break;
            }
        }
    }
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0xc))?;
    cpu.edi = add(cpu, cpu.edi, 2);
    cpu.edi = shl(cpu, cpu.edi, 4);
    cpu.xmm[0] = load_ps(mem, 0x1ee3bb, cpu.edi.wrapping_add(cpu.ecx))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    store_ps(mem, 0x1ee3c1, cpu.eax, cpu.xmm[0])?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 8)?)
}

fn vertices_of_ids(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(esp(cpu, 8))?;
    cpu.eax = dec(cpu, cpu.eax);
    if (cpu.eax as i32) >= 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(esp(cpu, 0x10))?;
        cpu.edx = cpu.eax;
        cpu.edx = shl(cpu, cpu.edx, 4);
        cpu.edx = add(cpu, cpu.edx, cpu.esi);
        cpu.esi = mem.u32(esp(cpu, 8))?;
        push(cpu, mem, cpu.edi)?;
        loop {
            cpu.edi = half(mem, cpu.esi.wrapping_add(cpu.eax.wrapping_mul(2)))?;
            cpu.edi = add(cpu, cpu.edi, 2);
            cpu.edi = shl(cpu, cpu.edi, 4);
            cpu.xmm[0] = load_ps(mem, 0x1ee3fa, cpu.edi.wrapping_add(cpu.ecx))?;
            store_ps(mem, 0x1ee3fe, cpu.edx, cpu.xmm[0])?;
            cpu.eax = dec(cpu, cpu.eax);
            cpu.edx = sub(cpu, cpu.edx, 0x10);
            test(cpu, cpu.eax);
            if (cpu.eax as i32) < 0 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
    }
    Ok(mem.ret(cpu, 0xc)?)
}

fn transformed_vertices(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let more = match pc {
        0x1eded0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp = and(cpu, cpu.esp, 0xffff_fff0);
            cpu.esp = sub(cpu, cpu.esp, 0x84);
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x14))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            test(cpu, cpu.eax);
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(esp(cpu, 0xc), cpu.ecx)?;
            let more = cpu.eax as i32 > 0;
            if more {
                cpu.edi = esp(cpu, 0x10);
                cpu.esi = cpu.ecx.wrapping_add(0x20);
            }
            more
        }
        0x1edeff => {
            cpu.ecx = mem.u32(esp(cpu, 0xc))?;
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x14))?;
            cpu.ebx = inc(cpu, cpu.ebx);
            cpu.esi = add(cpu, cpu.esi, 0x10);
            cpu.edi = add(cpu, cpu.edi, 0x10);
            cmp(cpu, cpu.ebx, cpu.eax);
            (cpu.ebx as i32) < cpu.eax as i32
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0x10);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = cpu.ebp;
            cpu.ebp = pop(cpu, mem)?;
            return Ok(mem.ret(cpu, 0xc)?);
        }
    };
    if more {
        cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.eax)?;
        cpu.ecx = cpu.edi;
        return Ok(mem.call(cpu, 0x2da610, 0x1edeff)?);
    }
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x10))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = esp(cpu, 0x1c);
    push(cpu, mem, cpu.ecx)?;
    Ok(mem.call(cpu, 0x2fe730, 0x1edf25)?)
}

// Bounds.

/// Widen one axis of the bounds, `low` and `high` XMM registers, by the value
/// at `addr`.
fn widen(
    cpu: &mut CpuAbi,
    mem: &Guest,
    low: usize,
    high: usize,
    addr: u32,
    (first, second): (u32, u32),
) -> Result<(), Trap> {
    if compare(cpu, first, SseOp::Comiss, low, mem.u32(addr)?)? {
        load_ss(cpu, mem, low, addr)?;
    }
    load_ss(cpu, mem, 0, addr)?;
    if above(cpu, second, 0, high)? {
        cpu.xmm[high] = cpu.xmm[0];
    }
    Ok(())
}

/// The level shape's construction: the centre and half extent of the level's
/// vertices.
fn level_bounds(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = sub(cpu, cpu.esp, 0x18);
    cpu.ecx = mem.u32(0x4687e0)?;
    push(cpu, mem, cpu.ebx)?;
    mem.write(cpu.eax.wrapping_add(6), 1u16.to_le_bytes())?;
    mem.set_u32(cpu.eax, 0x4560f8)?;
    cpu.ebx = 0;
    logic_flags(cpu, 0);
    mem.set_u32(cpu.eax.wrapping_add(8), cpu.ebx)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    for (offset, x) in [(4, 7), (8, 4), (0xc, 6)] {
        mem.set_u32(esp(cpu, offset), cpu.edx)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(offset))?;
        load_ss(cpu, mem, x, esp(cpu, offset))?;
    }
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(LEVEL)?;
    mem.set_u32(esp(cpu, 0x14), cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    load_ss(cpu, mem, 3, esp(cpu, 0x14))?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ebp.wrapping_add(0x38))?;
    cmp(cpu, cpu.edi, 4);
    mem.set_u32(esp(cpu, 0x20), cpu.edx)?;
    load_ss(cpu, mem, 5, esp(cpu, 0x20))?;
    mem.set_u32(esp(cpu, 0x24), cpu.ecx)?;
    load_ss(cpu, mem, 2, esp(cpu, 0x24))?;
    mem.set_u32(0x51e9d0, cpu.eax)?;
    if cpu.edi as i32 >= 4 {
        cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x3c))?;
        cpu.esi = sub(cpu, cpu.edi, 4);
        cpu.ecx = cpu.edx.wrapping_add(8);
        cpu.esi = shr(cpu, cpu.esi, 2);
        cpu.edx = add(cpu, cpu.edx, 0x18);
        cpu.esi = inc(cpu, cpu.esi);
        cpu.ebx = cpu.esi.wrapping_mul(4);
        loop {
            let (c, d) = (cpu.ecx, cpu.edx);
            // Four vertices, as x, y, z addresses.
            let vertices = [
                [c.wrapping_sub(8), c.wrapping_sub(4), c],
                [c.wrapping_add(8), d.wrapping_sub(4), d],
                [
                    c.wrapping_add(0x18),
                    d.wrapping_add(0xc),
                    d.wrapping_add(0x10),
                ],
                [
                    c.wrapping_add(0x28),
                    d.wrapping_add(0x1c),
                    d.wrapping_add(0x20),
                ],
            ];
            let compares = [
                [
                    (0x1eede0, 0x1eedf0),
                    (0x1eedf8, 0x1eee08),
                    (0x1eee10, 0x1eee1d),
                ],
                [
                    (0x1eee25, 0x1eee35),
                    (0x1eee3d, 0x1eee4d),
                    (0x1eee55, 0x1eee62),
                ],
                [
                    (0x1eee6a, 0x1eee7a),
                    (0x1eee82, 0x1eee92),
                    (0x1eee9a, 0x1eeeaa),
                ],
                [
                    (0x1eeeb2, 0x1eeec2),
                    (0x1eeeca, 0x1eeeda),
                    (0x1eeee2, 0x1eeef2),
                ],
            ];
            for ([x, y, z], [px, py, pz]) in vertices.into_iter().zip(compares) {
                widen(cpu, mem, 7, 4, x, px)?;
                widen(cpu, mem, 6, 3, y, py)?;
                widen(cpu, mem, 5, 2, z, pz)?;
            }
            cpu.ecx = add(cpu, cpu.ecx, 0x40);
            cpu.edx = add(cpu, cpu.edx, 0x40);
            cpu.esi = dec(cpu, cpu.esi);
            if cpu.esi == 0 {
                break;
            }
        }
    }
    cmp(cpu, cpu.ebx, cpu.edi);
    if (cpu.ebx as i32) < cpu.edi as i32 {
        cpu.esi = mem.u32(cpu.ebp.wrapping_add(0x3c))?;
        cpu.ecx = cpu.ebx;
        cpu.ecx = shl(cpu, cpu.ecx, 4);
        cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
        cpu.edi = sub(cpu, cpu.edi, cpu.ebx);
        cpu.edx = cpu.edi;
        loop {
            widen(cpu, mem, 7, 4, cpu.ecx, (0x1eef20, 0x1eef2d))?;
            widen(
                cpu,
                mem,
                6,
                3,
                cpu.ecx.wrapping_add(4),
                (0x1eef35, 0x1eef45),
            )?;
            widen(
                cpu,
                mem,
                5,
                2,
                cpu.ecx.wrapping_add(8),
                (0x1eef4d, 0x1eef5d),
            )?;
            cpu.ecx = add(cpu, cpu.ecx, 0x10);
            cpu.edx = dec(cpu, cpu.edx);
            if cpu.edx == 0 {
                break;
            }
        }
    }
    let axes = [(4usize, 7usize), (3, 6), (2, 5)];
    load_ss(cpu, mem, 0, 0x45dbbc)?;
    for (i, (high, low)) in axes.into_iter().enumerate() {
        cpu.xmm[1] = cpu.xmm[high];
        let pc = 0x1eef76 + 0x10 * i as u32;
        sse(cpu, pc, SseOp::AddSs, 1, low)?;
        sse(cpu, pc + 4, SseOp::MulSs, 1, 0)?;
        store_ss(cpu, mem, 1, cpu.eax.wrapping_add(0x10 + 4 * i as u32))?;
    }
    cpu.xmm[1] = [0; 16];
    cpu.edi = pop(cpu, mem)?;
    store_ss(cpu, mem, 1, cpu.eax.wrapping_add(0x1c))?;
    sse(cpu, 0x1eefac, SseOp::SubSs, 4, 7)?;
    cpu.esi = pop(cpu, mem)?;
    sse(cpu, 0x1eefb1, SseOp::MulSs, 4, 0)?;
    store_ss(cpu, mem, 4, cpu.eax.wrapping_add(0x20))?;
    sse(cpu, 0x1eefba, SseOp::SubSs, 3, 6)?;
    sse(cpu, 0x1eefbe, SseOp::MulSs, 3, 0)?;
    store_ss(cpu, mem, 3, cpu.eax.wrapping_add(0x24))?;
    sse(cpu, 0x1eefc7, SseOp::SubSs, 2, 5)?;
    sse(cpu, 0x1eefcb, SseOp::MulSs, 2, 0)?;
    cpu.ebp = pop(cpu, mem)?;
    store_ss(cpu, mem, 2, cpu.eax.wrapping_add(0x28))?;
    store_ss(cpu, mem, 1, cpu.eax.wrapping_add(0x2c))?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x18);
    Ok(mem.ret(cpu, 0)?)
}

// Level keys and object slots.

fn allocate_slots(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1edbc0 {
        push(cpu, mem, cpu.ecx)?;
        cpu.eax = mem.u32(SLOTS)?;
        test(cpu, cpu.eax);
        if cpu.eax == 0 {
            cpu.eax = mem.u32(0x4e6084)?;
            cpu.ecx = mem.u32(0x4e6080)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax.wrapping_add(cpu.ecx);
            cpu.eax = add(cpu, cpu.eax, 0x1f40);
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(0x4e6084, cpu.eax)?;
            push(cpu, mem, 0x4e608c)?;
            cpu.edi = 4;
            cpu.eax = esp(cpu, 0xc);
            mem.set_u32(esp(cpu, 0xc), 0x1f40)?;
            return Ok(mem.call(cpu, 0x163ba0, 0x1edbff)?);
        }
    } else {
        cpu.edi = pop(cpu, mem)?;
        mem.set_u32(SLOTS, cpu.esi)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// Give each placed object with a physics slot the key of that slot.
fn assign_slots(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1edc10 {
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(OBJECTS)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(SLOTS)?;
        cpu.eax = or(cpu, cpu.eax, u32::MAX);
        cpu.ecx = 0x7d0;
        let step = if cpu.eflags & 0x400 != 0 { -4i32 } else { 4 };
        while cpu.ecx != 0 {
            mem.set_u32(cpu.edi, cpu.eax)?;
            cpu.edi = cpu.edi.wrapping_add_signed(step);
            cpu.ecx -= 1;
        }
        cpu.ebx = or(cpu, cpu.ebx, u32::MAX);
    } else {
        test8(cpu, cpu.eax);
        if cpu.eax & 0xff != 0 {
            cpu.eax = sx16(mem, cpu.edi.wrapping_add(0x58))?;
            cpu.eax = dec(cpu, cpu.eax);
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.ecx = mem.u32(SLOTS)?;
                mem.set_u32(cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4)), cpu.esi)?;
            }
        }
    }
    'objects: loop {
        cpu.eax = cpu.ebx.wrapping_add(1);
        test(cpu, cpu.eax);
        if (cpu.eax as i32) < 0 {
            break;
        }
        cpu.esi = mem.u32(cpu.ebp.wrapping_add(0x38))?;
        cmp(cpu, cpu.eax, cpu.esi);
        if cpu.eax as i32 >= cpu.esi as i32 {
            break;
        }
        cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x48))?;
        loop {
            cpu.ecx = cpu.eax;
            cpu.ecx = and(cpu, cpu.ecx, 0x1f);
            cpu.edi = 1;
            cpu.edi = shl(cpu, cpu.edi, cpu.ecx & 31);
            cpu.ecx = cpu.eax;
            cpu.ecx = sar(cpu, cpu.ecx, 5);
            let used = mem.u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4)))? & cpu.edi;
            test(cpu, used);
            if used != 0 {
                break;
            }
            cpu.eax = inc(cpu, cpu.eax);
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax as i32 >= cpu.esi as i32 {
                break 'objects;
            }
        }
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            break;
        }
        cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x24))?;
        cpu.ebx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
        cpu.edx = imul(cpu, cpu.edx, cpu.eax);
        cpu.esi = sx16(mem, cpu.edx.wrapping_add(cpu.ebx))?;
        cpu.edx = add(cpu, cpu.edx, cpu.ebx);
        cpu.esi = shl(cpu, cpu.esi, 0x10);
        cpu.esi = or(cpu, cpu.esi, cpu.eax);
        let kind = half(mem, cpu.edx.wrapping_add(4))?;
        sub_flags(cpu, kind, 0xffff, 16);
        cpu.ebx = cpu.eax;
        if kind == 0xffff {
            continue;
        }
        let shift = mem.u8(cpu.edx.wrapping_add(3))?;
        set_low(&mut cpu.ecx, shift.into());
        cpu.eax = 1;
        cpu.eax = shl(cpu, cpu.eax, u32::from(shift & 31));
        test8(cpu, cpu.eax & 0x40);
        if cpu.eax & 0x40 == 0 {
            continue;
        }
        let flags = u32::from(mem.u8(cpu.edx.wrapping_add(2))? & 0x10);
        test8(cpu, flags);
        if flags != 0 {
            continue;
        }
        cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
        cpu.eax = cpu.esi;
        cpu.eax = and(cpu, cpu.eax, 0xffff);
        cpu.ecx = cpu.eax.wrapping_mul(3);
        let entry = cpu
            .edx
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(8);
        cpu.eax = mem.u32(entry)?;
        let model = half(mem, cpu.eax.wrapping_add(0x1a))?;
        set_half(&mut cpu.eax, model);
        sub_flags(cpu, model, 0xffff, 16);
        if model == 0xffff {
            continue;
        }
        cpu.edi = model as u16 as i16 as u32;
        cpu.eax = mem.u32(PLACEMENTS)?;
        cpu.edi = imul(cpu, cpu.edi, 0x5c);
        let base = mem.u32(cpu.eax.wrapping_add(0x54))?;
        cpu.edi = add(cpu, cpu.edi, base);
        push(cpu, mem, 1)?;
        cpu.eax = cpu.edi;
        return Ok(mem.call(cpu, 0xd5910, 0x1edccd)?);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// `edx` is a key whose top three bits say what it names; `al` says whether
/// that still exists.
fn key_is_alive(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let alive = if pc == 0x1ef3e0 {
        cpu.eax = cpu.edx;
        cpu.ecx = cpu.edx;
        cpu.eax = shr(cpu, cpu.eax, 0x10);
        push(cpu, mem, cpu.ebx)?;
        cpu.edx = shr(cpu, cpu.edx, 0x1d);
        cpu.ecx = and(cpu, cpu.ecx, 0xffff);
        cpu.eax = and(cpu, cpu.eax, 0x1fff);
        push(cpu, mem, cpu.esi)?;
        set_low(&mut cpu.ebx, 1);
        cpu.edx = dec(cpu, cpu.edx);
        let case = mem.u32(cpu.edx.wrapping_mul(4).wrapping_add(0x1ef4ec))?;
        match case {
            0x1ef401 => {
                cpu.edx = mem.u32(SCENARIO)?;
                cpu.esi = cpu.ecx;
                cpu.esi = imul(cpu, cpu.esi, 0x58);
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(cpu.edx.wrapping_add(0x144))?;
                cpu.esi = sx16(mem, cpu.edi.wrapping_add(cpu.esi).wrapping_add(0x34))?;
                cpu.edx = mem.u32(cpu.edx.wrapping_add(0x13c))?;
                cpu.esi = imul(cpu, cpu.esi, 0xc8);
                cpu.edx = mem.u32(cpu.esi.wrapping_add(cpu.edx).wrapping_add(0x9c))?;
                cpu.eax = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(8));
                let flag = u32::from(mem.u8(cpu.eax.wrapping_add(4))? & 8);
                test8(cpu, flag);
                cpu.edi = pop(cpu, mem)?;
                if flag != 0 {
                    cpu.eax = u32::from(mem.u8(cpu.eax.wrapping_add(5))?);
                    return Ok(mem.call(cpu, 0x184000, 0x1ef442)?);
                }
                true
            }
            0x1ef451 => {
                cpu.eax = mem.u32(LEVEL)?;
                cpu.edx = mem.u32(cpu.eax.wrapping_add(0x2c))?;
                cpu.eax = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
                let flag = u32::from(mem.u8(cpu.eax.wrapping_add(4))? & 8);
                test8(cpu, flag);
                let mut alive = true;
                if flag != 0 {
                    cpu.ecx = u32::from(mem.u8(cpu.eax.wrapping_add(5))?);
                    cmp(cpu, cpu.ecx, u32::MAX);
                    cpu.eax = sx16(mem, 0x4686c4)?;
                    cpu.edx = cpu.ecx;
                    cpu.edx = sar(cpu, cpu.edx, 5);
                    cpu.eax = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(8));
                    cpu.ecx = and(cpu, cpu.ecx, 0x1f);
                    cpu.edx = 1;
                    cpu.edx = shl(cpu, cpu.edx, cpu.ecx & 31);
                    cpu.ecx = mem.u32(0x4ed280)?;
                    let at = cpu
                        .ecx
                        .wrapping_add(cpu.eax.wrapping_mul(4))
                        .wrapping_add(1);
                    let bit = mem.u32(at)? & cpu.edx;
                    test(cpu, bit);
                    alive = bit != 0;
                }
                alive
            }
            0x1ef49b => {
                cpu.edx = mem.u32(SLOTS)?;
                cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
                cmp(cpu, cpu.ecx, u32::MAX);
                let mut alive = false;
                if cpu.ecx != u32::MAX {
                    cpu.edx = mem.u32(OBJECTS)?;
                    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
                    cpu.ecx = and(cpu, cpu.ecx, 0xffff);
                    cpu.ecx = cpu.ecx.wrapping_mul(3);
                    cpu.edx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
                    let flag = u32::from(mem.u8(cpu.edx.wrapping_add(2))? & 0x10);
                    test8(cpu, flag);
                    if flag == 0 {
                        cpu.esi = mem.u32(cpu.edx.wrapping_add(8))?;
                        cpu.edx = sx16(mem, cpu.esi.wrapping_add(0x11a))?;
                        cpu.ecx = cpu.eax;
                        cpu.ecx = and(cpu, cpu.ecx, 0x1f);
                        cpu.edx = add(cpu, cpu.edx, cpu.esi);
                        cpu.ecx = sx8(mem, cpu.edx.wrapping_add(cpu.ecx))?;
                        cpu.eax = sar(cpu, cpu.eax, 5);
                        cpu.eax = and(cpu, cpu.eax, 0xff);
                        cmp(cpu, cpu.ecx, cpu.eax);
                        alive = cpu.ecx == cpu.eax;
                    }
                }
                alive
            }
            0x1ef4e7 => true,
            _ => return Ok(TransferAbi::jump(case)),
        }
    } else {
        test8(cpu, cpu.eax);
        cpu.eax & 0xff != 0
    };
    if !alive {
        set_low(&mut cpu.ebx, 0);
        logic_flags(cpu, 0);
    }
    cpu.esi = pop(cpu, mem)?;
    let answer = cpu.ebx;
    set_low(&mut cpu.eax, answer);
    cpu.ebx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn instance_keys_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x64);
    Ok(mem.ret(cpu, 0)?)
}

/// `ecx` is an object, `eax` the previous key or -1: its next key.
fn next_instance_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1ef500 => {
            cpu.esp = sub(cpu, cpu.esp, 0x64);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            cpu.ebp = or(cpu, cpu.ebp, u32::MAX);
            cmp(cpu, cpu.edi, u32::MAX);
            cpu.ebx = cpu.ecx;
            if cpu.edi == u32::MAX {
                mem.set_u32(esp(cpu, 0x10), 0)?;
                cpu.edi = or(cpu, cpu.edi, cpu.eax);
            } else {
                cpu.eax = cpu.edi;
                cpu.eax = and(cpu, cpu.eax, 0x1f);
                cpu.edi = sar(cpu, cpu.edi, 5);
                mem.set_u32(esp(cpu, 0x10), cpu.eax)?;
                cpu.edi = and(cpu, cpu.edi, 0xff);
            }
            cpu.eax = cpu.ebx;
            cpu.esi = esp(cpu, 0x20);
            Ok(mem.call(cpu, 0x20a9a0, 0x1ef53c)?)
        }
        0x1ef53c => {
            test8(cpu, cpu.eax);
            if cpu.eax & 0xff != 0 {
                cpu.eax = cpu.ebx;
                cpu.esi = esp(cpu, 0x20);
                return Ok(mem.call(cpu, 0x20a9a0, 0x1ef54f)?);
            }
            next_model_key(cpu, mem)
        }
        _ => next_region_key(cpu, mem),
    }
}

/// The path for an object whose regions the iterator at `esp+20h` names.
fn next_region_key(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(esp(cpu, 0x64))?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x70))?;
    cpu.eax = mem.u32(esp(cpu, 0x10))?;
    cpu.eax = shl(cpu, cpu.eax, 4);
    mem.set_u32(esp(cpu, 0x18), cpu.ecx)?;
    mem.set_u32(esp(cpu, 0x14), cpu.eax)?;
    loop {
        cpu.edx = mem.u32(esp(cpu, 0x18))?;
        let index = mem.u32(esp(cpu, 0x10))?;
        cmp(cpu, index, cpu.edx);
        if index as i32 >= cpu.edx as i32 {
            return instance_keys_return(cpu, mem);
        }
        cpu.ecx = mem.u32(esp(cpu, 0x64))?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x74))?;
        let permutation = mem.u8(cpu.edx.wrapping_add(cpu.eax).wrapping_add(5))?;
        set_low(&mut cpu.ebx, permutation.into());
        cpu.edx = add(cpu, cpu.edx, cpu.eax);
        sub_flags(cpu, permutation.into(), 0xff, 8);
        if permutation != 0xff {
            cpu.edi = inc(cpu, cpu.edi);
            cmp(cpu, cpu.ebp, u32::MAX);
            if cpu.ebp == u32::MAX {
                region_shapes(cpu, mem)?;
            }
        }
        cpu.esi = mem.u32(esp(cpu, 0x10))?;
        cpu.eax = mem.u32(esp(cpu, 0x14))?;
        cpu.edi = or(cpu, cpu.edi, u32::MAX);
        cpu.esi = inc(cpu, cpu.esi);
        cpu.eax = add(cpu, cpu.eax, 0x10);
        cmp(cpu, cpu.ebp, u32::MAX);
        mem.set_u32(esp(cpu, 0x10), cpu.esi)?;
        mem.set_u32(esp(cpu, 0x14), cpu.eax)?;
        if cpu.ebp != u32::MAX {
            return instance_keys_return(cpu, mem);
        }
    }
}

/// The inner walk of one region's shapes, setting `ebp` to the first with
/// more than one child.
fn region_shapes(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    loop {
        let count = mem.u32(cpu.edx.wrapping_add(8))?;
        cmp(cpu, cpu.edi, count);
        if cpu.edi as i32 >= count as i32 {
            return Ok(());
        }
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0xc))?;
        let at = cpu.eax.wrapping_add(cpu.edi.wrapping_mul(8));
        let shape = mem.u8(at.wrapping_add(6))?;
        set_low(&mut cpu.ecx, shape.into());
        sub_flags(cpu, shape.into(), 0xff, 8);
        cpu.eax = at;
        if shape != 0xff {
            cpu.eax = cpu.ebx as u8 as i8 as u32;
            cpu.esi = cpu.eax.wrapping_mul(3);
            cpu.eax = mem.u32(esp(cpu, 0x68))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0xc4))?;
            mem.set_u32(esp(cpu, 0x1c), cpu.eax)?;
            cpu.eax = shape as i8 as u32;
            cpu.ecx = cpu.eax.wrapping_mul(3);
            cpu.eax = mem.u32(esp(cpu, 0x1c))?;
            let table = cpu
                .eax
                .wrapping_add(cpu.esi.wrapping_mul(4))
                .wrapping_add(8);
            cpu.eax = mem.u32(table)?;
            cpu.eax = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            test(cpu, cpu.ecx);
            if cpu.ecx as i32 > 0 {
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
                cpu.eax = sx16(mem, cpu.ecx)?;
                cpu.ecx = mem.u32(esp(cpu, 0x68))?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x3c))?;
                cpu.eax = cpu.eax.wrapping_mul(9);
                cpu.eax = shl(cpu, cpu.eax, 4);
                let at = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x1e);
                let children = half(mem, at)?;
                sub_flags(cpu, children, 1, 16);
                if children as u16 as i16 > 1 {
                    cpu.eax = mem.u32(esp(cpu, 0x10))?;
                    cpu.ebp = cpu.edi;
                    cpu.ebp = shl(cpu, cpu.ebp, 5);
                    cpu.ebp = or(cpu, cpu.ebp, cpu.eax);
                }
            }
        }
        cpu.edi = inc(cpu, cpu.edi);
        cmp(cpu, cpu.ebp, u32::MAX);
        if cpu.ebp != u32::MAX {
            return Ok(());
        }
    }
}

/// The path through the object's model, without the region iterator.
fn next_model_key(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.ebx = and(cpu, cpu.ebx, 0xffff);
    cpu.edx = cpu.ebx.wrapping_mul(3);
    let entry = cpu
        .ecx
        .wrapping_add(cpu.edx.wrapping_mul(4))
        .wrapping_add(8);
    cpu.edx = mem.u32(entry)?;
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.ecx = and(cpu, cpu.ecx, 0xffff);
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x38))?;
    cpu.ecx = and(cpu, cpu.ecx, 0xffff);
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x70))?;
    mem.set_u32(esp(cpu, 0x18), cpu.edx)?;
    cpu.edx = mem.u32(esp(cpu, 0x10))?;
    cpu.ecx = cpu.edx;
    mem.set_u32(esp(cpu, 0x1c), cpu.eax)?;
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    loop {
        let count = mem.u32(esp(cpu, 0x18))?;
        cmp(cpu, cpu.edx, count);
        if cpu.edx as i32 >= count as i32 {
            break;
        }
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x74))?;
        let permutation = mem.u8(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(4))?;
        set_low(&mut cpu.ebx, permutation.into());
        cpu.eax = add(cpu, cpu.eax, cpu.ecx);
        sub_flags(cpu, permutation.into(), 0xff, 8);
        if permutation != 0xff {
            cpu.edi = inc(cpu, cpu.edi);
            cmp(cpu, cpu.ebp, u32::MAX);
            if cpu.ebp == u32::MAX {
                cpu.esi = mem.u32(cpu.eax.wrapping_add(8))?;
                loop {
                    cmp(cpu, cpu.edi, cpu.esi);
                    if cpu.edi as i32 >= cpu.esi as i32 {
                        break;
                    }
                    cpu.ebx = mem.u32(cpu.eax.wrapping_add(0xc))?;
                    let at = cpu
                        .ebx
                        .wrapping_add(cpu.edi.wrapping_mul(8))
                        .wrapping_add(5);
                    let byte = mem.u8(at)?;
                    sub_flags(cpu, byte.into(), 0xff, 8);
                    if byte == 0xff {
                        cpu.edi = inc(cpu, cpu.edi);
                        continue;
                    }
                    cpu.edi = shl(cpu, cpu.edi, 5);
                    cpu.edi = or(cpu, cpu.edi, cpu.edx);
                    cpu.ebp = cpu.edi;
                    break;
                }
            }
        }
        cpu.edi = or(cpu, cpu.edi, u32::MAX);
        cpu.edx = inc(cpu, cpu.edx);
        cpu.ecx = add(cpu, cpu.ecx, 0x10);
        cmp(cpu, cpu.ebp, u32::MAX);
        if cpu.ebp != u32::MAX {
            break;
        }
        cpu.eax = mem.u32(esp(cpu, 0x1c))?;
    }
    instance_keys_return(cpu, mem)
}

fn level_key_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x54);
    Ok(mem.ret(cpu, 4)?)
}

/// `eax = next | kind`, returned after the saved registers.
fn tagged_key(cpu: &mut CpuAbi, mem: &mut Guest, kind: u32) -> Step {
    cpu.eax = cpu.edi.wrapping_add(1);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = or(cpu, cpu.eax, kind);
    level_key_return(cpu, mem)
}

fn no_level_key(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = or(cpu, cpu.eax, u32::MAX);
    level_key_return(cpu, mem)
}

/// The next object after `edi` with keys.
fn find_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.edi;
    Ok(mem.call(cpu, 0x1ef810, 0x1ef7c6)?)
}

/// The level shape's next key: surfaces, then instances, then objects.
fn next_level_key(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1ef6d0 => {
            cpu.eax = mem.u32(LEVEL)?;
            cpu.edx = mem.u32(cpu.eax.wrapping_add(0x28))?;
            cpu.esp = sub(cpu, cpu.esp, 0x54);
            test(cpu, cpu.edx);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            if cpu.edx as i32 > 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x2c))?;
                cpu.ecx = cpu.edx;
                let at = cpu
                    .eax
                    .wrapping_add(cpu.ecx.wrapping_mul(8))
                    .wrapping_sub(4);
                let flag = u32::from(mem.u8(at)? & 0x10);
                test8(cpu, flag);
                if flag != 0 {
                    cpu.edx = dec(cpu, cpu.edx);
                }
            }
            cpu.ecx = mem.u32(esp(cpu, 0x68))?;
            cpu.ebp = mem.u32(SLOTS)?;
            cpu.eax = cpu.ecx;
            cpu.edi = cpu.ecx;
            cpu.eax = shr(cpu, cpu.eax, 0x10);
            cpu.ecx = shr(cpu, cpu.ecx, 0x1d);
            cpu.edi = and(cpu, cpu.edi, 0xffff);
            cpu.eax = and(cpu, cpu.eax, 0x1fff);
            cmp(cpu, cpu.ecx, 1);
            let instances = if cpu.ecx == 1 {
                cpu.edx = dec(cpu, cpu.edx);
                cmp(cpu, cpu.edi, cpu.edx);
                if (cpu.edi as i32) < cpu.edx as i32 {
                    return tagged_key(cpu, mem, 0x2000_0000);
                }
                cpu.edi = or(cpu, cpu.edi, u32::MAX);
                true
            } else {
                cmp(cpu, cpu.ecx, 2);
                cpu.ecx == 2
            };
            if instances {
                cpu.eax = mem.u32(SCENARIO)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x140))?;
                test(cpu, cpu.ecx);
                if cpu.ecx as i32 > 0 {
                    cpu.ecx = dec(cpu, cpu.ecx);
                    cmp(cpu, cpu.edi, cpu.ecx);
                    if (cpu.edi as i32) < cpu.ecx as i32 {
                        cpu.edx = mem.u32(cpu.eax.wrapping_add(0x13c))?;
                        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x144))?;
                        cpu.esi = cpu.edi;
                        cpu.esi = imul(cpu, cpu.esi, 0x58);
                        cpu.eax = cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x8c);
                        loop {
                            cpu.esi = sx16(mem, cpu.eax)?;
                            cpu.esi = imul(cpu, cpu.esi, 0xc8);
                            let at = cpu.esi.wrapping_add(cpu.edx).wrapping_add(0x98);
                            cpu.ebx = mem.u32(at)?;
                            test(cpu, cpu.ebx);
                            if cpu.ebx as i32 > 0 {
                                return tagged_key(cpu, mem, 0x4000_0000);
                            }
                            cpu.edi = inc(cpu, cpu.edi);
                            cpu.eax = add(cpu, cpu.eax, 0x58);
                            cmp(cpu, cpu.edi, cpu.ecx);
                            if cpu.edi as i32 >= cpu.ecx as i32 {
                                break;
                            }
                        }
                    }
                }
                cpu.edi = or(cpu, cpu.edi, u32::MAX);
            } else {
                cmp(cpu, cpu.edi, u32::MAX);
                if cpu.edi != u32::MAX {
                    cpu.esi = mem.u32(cpu.ebp.wrapping_add(cpu.edi.wrapping_mul(4)))?;
                    cmp(cpu, cpu.esi, u32::MAX);
                    if cpu.esi != u32::MAX {
                        cpu.ecx = cpu.esi;
                        return Ok(mem.call(cpu, 0x1ef500, 0x1ef7b8)?);
                    }
                }
            }
            find_object(cpu, mem)
        }
        0x1ef7b8 => {
            cpu.ebx = cpu.eax;
            cmp(cpu, cpu.ebx, u32::MAX);
            if cpu.ebx == u32::MAX {
                return find_object(cpu, mem);
            }
            object_iterator(cpu, mem)
        }
        0x1ef7c6 => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                return no_level_key(cpu, mem);
            }
            cpu.esi = mem.u32(cpu.ebp.wrapping_add(cpu.edi.wrapping_mul(4)))?;
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            cpu.ecx = cpu.esi;
            Ok(mem.call(cpu, 0x1ef500, 0x1ef7db)?)
        }
        0x1ef7db => {
            cpu.ebx = cpu.eax;
            object_iterator(cpu, mem)
        }
        _ => {
            // neg al; sbb eax,eax; add eax,4: 3 for a region object, else 4.
            let kind = if cpu.eax & 0xff != 0 { 3u32 } else { 4 };
            cpu.eax = (kind << 13) | cpu.ebx;
            cpu.eax <<= 16;
            cpu.eax = or(cpu, cpu.eax, cpu.edi);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x54);
            Ok(mem.ret(cpu, 4)?)
        }
    }
}

fn object_iterator(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.esi;
    cpu.esi = esp(cpu, 0x10);
    Ok(mem.call(cpu, 0x20a9a0, 0x1ef7e8)?)
}

/// `eax` is an object slot: the next one holding a collidable object.
fn next_object(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const GLOBALS: u32 = 0x468648;
    if pc == 0x1ef810 {
        push(cpu, mem, cpu.ecx)?;
        cpu.edx = mem.u32(PLACEMENTS)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(SLOTS)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(OBJECTS)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax;
        cpu.eax = mem.u32(GLOBALS)?;
        cpu.ecx = sx16(mem, cpu.eax.wrapping_add(0xa))?;
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx))?;
        cpu.edi = inc(cpu, cpu.edi);
        cmp(cpu, cpu.edi, cpu.eax);
        if (cpu.edi as i32) < cpu.eax as i32 {
            cpu.eax = cpu.edi.wrapping_add(1);
            return object_scan(cpu, mem);
        }
        return last_object(cpu, mem);
    }
    let second = pc == 0x1ef8a5;
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(cpu.edi.wrapping_mul(4)))?;
        cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
        cpu.eax = and(cpu, cpu.eax, 0xffff);
        cpu.ecx = cpu.eax.wrapping_mul(3);
        let at = cpu
            .edx
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(4);
        let kind = half(mem, at)?;
        sub_flags(cpu, kind, 0xffff, 16);
        if kind != 0xffff {
            if second {
                cpu.eax = cpu.edi;
                return object_return(cpu, mem);
            }
            return last_object(cpu, mem);
        }
    }
    if second {
        return no_object(cpu, mem);
    }
    object_step(cpu, mem)
}

fn object_scan(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(cpu.ebx.wrapping_add(cpu.edi.wrapping_mul(4)))?;
    cmp(cpu, cpu.esi, u32::MAX);
    mem.set_u32(esp(cpu, 0x10), cpu.eax)?;
    if cpu.esi == u32::MAX {
        return object_step(cpu, mem);
    }
    Ok(mem.call(cpu, 0x1ef8d0, 0x1ef84e)?)
}

fn object_step(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(0x468648)?;
    cpu.ecx = sx16(mem, cpu.eax.wrapping_add(0xa))?;
    cpu.edx = mem.u32(PLACEMENTS)?;
    cpu.eax = mem.u32(esp(cpu, 0x10))?;
    let count = mem.u32(cpu.ecx.wrapping_add(cpu.edx))?;
    cmp(cpu, cpu.eax, count);
    if (cpu.eax as i32) < count as i32 {
        cpu.edi = inc(cpu, cpu.edi);
        cpu.eax = inc(cpu, cpu.eax);
        return object_scan(cpu, mem);
    }
    last_object(cpu, mem)
}

fn last_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(0x468648)?;
    cpu.edx = sx16(mem, cpu.ecx.wrapping_add(0xa))?;
    cpu.eax = mem.u32(PLACEMENTS)?;
    let count = mem.u32(cpu.edx.wrapping_add(cpu.eax))?;
    cmp(cpu, cpu.edi, count);
    if (cpu.edi as i32) < count as i32 {
        cpu.esi = mem.u32(cpu.ebx.wrapping_add(cpu.edi.wrapping_mul(4)))?;
        cmp(cpu, cpu.esi, u32::MAX);
        if cpu.esi != u32::MAX {
            return Ok(mem.call(cpu, 0x1ef8d0, 0x1ef8a5)?);
        }
    }
    no_object(cpu, mem)
}

fn no_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = or(cpu, cpu.eax, u32::MAX);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn object_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

/// `esi` is an object: how many keys it has.
fn object_keys(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1ef8d0 => {
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.esi;
            cpu.edi = 0;
            logic_flags(cpu, 0);
            return Ok(mem.call(cpu, 0x10a520, 0x1ef8da)?);
        }
        0x1ef8da => {
            test8(cpu, cpu.eax);
            if cpu.eax & 0xff != 0 {
                cpu.ecx = mem.u32(OBJECTS)?;
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.eax = cpu.esi;
                cpu.eax = and(cpu, cpu.eax, 0xffff);
                cpu.eax = cpu.eax.wrapping_mul(3);
                let at = cpu
                    .edx
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(8);
                cpu.eax = mem.u32(at)?;
                cpu.ecx = mem.u32(cpu.eax)?;
                cpu.eax = mem.u32(TAGS)?;
                cpu.ecx = and(cpu, cpu.ecx, 0xffff);
                cpu.ecx = shl(cpu, cpu.ecx, 4);
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
                cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x38))?;
                cpu.ecx = and(cpu, cpu.ecx, 0xffff);
                cpu.ecx = shl(cpu, cpu.ecx, 4);
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
                cpu.eax = mem.u32(cpu.edx.wrapping_add(0x70))?;
                test(cpu, cpu.eax);
                if cpu.eax as i32 > 0 {
                    cpu.eax = or(cpu, cpu.eax, u32::MAX);
                    cpu.ecx = cpu.esi;
                    return Ok(mem.call(cpu, 0x1ef500, 0x1ef92a)?);
                }
            }
        }
        _ => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.ecx = cpu.esi;
                cpu.edi = inc(cpu, cpu.edi);
                return Ok(mem.call(cpu, 0x1ef500, 0x1ef938)?);
            }
        }
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

// Materials and models.

/// `edx` is a material, `eax` where its global material index goes.
fn global_material(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x1c))?;
    cmp(cpu, cpu.ecx, u32::MAX);
    push(cpu, mem, cpu.esi)?;
    let none = half(mem, NO_MATERIAL)?;
    set_half(&mut cpu.esi, none);
    if cpu.ecx != u32::MAX {
        cpu.esi = mem.u32(TAGS)?;
        cpu.ecx = and(cpu, cpu.ecx, 0xffff);
        cpu.ecx = shl(cpu, cpu.ecx, 4);
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
        cpu.ecx = sx16(mem, cpu.edx.wrapping_add(0x18))?;
        cpu.edx = mem.u32(cpu.esi.wrapping_add(0x5c))?;
        cpu.ecx = cpu.ecx.wrapping_mul(5);
        let at = cpu
            .edx
            .wrapping_add(cpu.ecx.wrapping_mul(4))
            .wrapping_add(0x10);
        let value = half(mem, at)?;
        set_half(&mut cpu.ecx, value);
        mem.write(cpu.eax, (value as u16).to_le_bytes())?;
    } else {
        let index = half(mem, cpu.edx.wrapping_add(0x18))?;
        set_half(&mut cpu.edx, index);
        sub_flags(cpu, index, 0xffff, 16);
        if index != 0xffff {
            cpu.ecx = index as u16 as i16 as u32;
            cpu.edx = mem.u32(SCENARIO)?;
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x10))?;
            cpu.ecx = cpu.ecx.wrapping_mul(5);
            let at = cpu
                .edx
                .wrapping_add(cpu.ecx.wrapping_mul(4))
                .wrapping_add(8);
            let value = half(mem, at)?;
            set_half(&mut cpu.ecx, value);
            mem.write(cpu.eax, (value as u16).to_le_bytes())?;
        } else {
            mem.write(cpu.eax, (cpu.esi as u16).to_le_bytes())?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0)?)
}

fn material_exit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 8)?)
}

/// The global material, friction and restitution of a shape. `eax` is the
/// entity, `ecx` the shape, `ebx` and two stack pointers the outputs.
fn shape_material(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x182b90 => {
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(esp(cpu, 0xc))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = cpu.ecx;
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            let target = mem.u32(cpu.eax.wrapping_add(0x14))?;
            Ok(mem.call(cpu, target, 0x182ba1)?)
        }
        0x182ba1 => {
            cmp(cpu, cpu.eax, 0x17);
            if cpu.eax == 0x17 {
                cpu.esi = mem.u32(cpu.esi.wrapping_add(0x30))?;
            }
            cpu.edx = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            let target = mem.u32(cpu.edx.wrapping_add(0x14))?;
            Ok(mem.call(cpu, target, 0x182bb0)?)
        }
        0x182bb0 => {
            cmp(cpu, cpu.eax, 0x18);
            if cpu.eax == 0x18 {
                cpu.eax = esp(cpu, 0x14);
                cpu.edx = cpu.esi;
                return Ok(mem.call(cpu, 0x1ee410, 0x182bc0)?);
            }
            entity_material(cpu, mem)
        }
        0x182bc0 => {
            let index = half(mem, cpu.eax)?;
            set_half(&mut cpu.eax, index);
            cpu.edi = 0;
            logic_flags(cpu, 0);
            sub_flags(cpu, index, 0xffff, 16);
            if index != 0xffff {
                logic_flags(cpu, index as u16 as i16 as u32);
                if index & 0x8000 == 0 {
                    cpu.ecx = mem.u32(GAME_GLOBALS)?;
                    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x150))?;
                    cpu.eax = index as u16 as i16 as u32;
                    cmp(cpu, cpu.eax, cpu.edx);
                    if (cpu.eax as i32) < cpu.edx as i32 {
                        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x154))?;
                        cpu.eax = imul(cpu, cpu.eax, 0xb4);
                        cpu.eax = add(cpu, cpu.eax, cpu.edx);
                        cpu.edi = cpu.eax;
                    }
                }
            }
            cpu.eax = esp(cpu, 0xe);
            cpu.edx = cpu.esi;
            Ok(mem.call(cpu, 0x1ee410, 0x182bfe)?)
        }
        0x182bfe => {
            let index = half(mem, cpu.eax)?;
            set_half(&mut cpu.eax, index);
            cpu.ecx = mem.u32(esp(cpu, 0x18))?;
            mem.write(cpu.ecx, (index as u16).to_le_bytes())?;
            cpu.edx = mem.u32(cpu.edi.wrapping_add(0x1c))?;
            mem.set_u32(cpu.ebp, cpu.edx)?;
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0x20))?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.ebx, cpu.eax)?;
            material_exit(cpu, mem)
        }
        _ => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                let none = half(mem, NO_MATERIAL)?;
                set_half(&mut cpu.edx, none);
                cpu.eax = mem.u32(esp(cpu, 0x18))?;
                mem.write(cpu.eax, (none as u16).to_le_bytes())?;
                return default_material(cpu, mem);
            }
            component_material(cpu, mem)
        }
    }
}

/// A shape without its own material takes it from the entity.
fn entity_material(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        cmp(cpu, cpu.eax, 1);
        if (cpu.eax as i32) < 1 {
            cpu.ecx = 1;
        } else {
            cmp(cpu, cpu.eax, 0x10);
            cpu.ecx = 0x10;
            if cpu.eax as i32 <= 0x10 {
                cpu.ecx = cpu.eax;
            }
        }
        cmp(cpu, cpu.ecx, cpu.eax);
        if cpu.ecx != cpu.eax {
            let value = half(mem, cpu.eax.wrapping_add(6))?;
            set_half(&mut cpu.ecx, value);
            cpu.edx = mem.u32(esp(cpu, 0x18))?;
            mem.write(cpu.edx, (value as u16).to_le_bytes())?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc))?;
            mem.set_u32(cpu.ebp, cpu.ecx)?;
            cpu.edx = mem.u32(cpu.eax.wrapping_add(0x10))?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.ebx, cpu.edx)?;
            return material_exit(cpu, mem);
        }
    }
    test(cpu, cpu.edi);
    if cpu.edi != 0 {
        cpu.ecx = cpu.edi;
        return Ok(mem.call(cpu, 0x1cf280, 0x182c69)?);
    }
    no_entity_material(cpu, mem)
}

fn no_entity_material(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let none = half(mem, NO_MATERIAL)?;
    set_half(&mut cpu.eax, none);
    cpu.ecx = mem.u32(esp(cpu, 0x18))?;
    mem.write(cpu.ecx, (none as u16).to_le_bytes())?;
    default_material(cpu, mem)
}

fn default_material(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    load_ss(cpu, mem, 0, ONE)?;
    cpu.edi = pop(cpu, mem)?;
    store_ss(cpu, mem, 0, cpu.ebp)?;
    cpu.xmm[0] = [0; 16];
    cpu.esi = pop(cpu, mem)?;
    store_ss(cpu, mem, 0, cpu.ebx)?;
    material_exit(cpu, mem)
}

/// The material a biped's or creature's definition gives its body.
fn component_material(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(COMPONENTS)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = and(cpu, cpu.eax, 0xffff);
    cpu.eax = cpu.eax.wrapping_mul(5);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = and(cpu, cpu.eax, 0xffff);
    cpu.eax = cpu.eax.wrapping_mul(3);
    let header = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
    cpu.ecx = u32::from(mem.u8(header.wrapping_add(3))?);
    test(cpu, cpu.ecx);
    cpu.eax = header;
    let offset = if cpu.ecx == 0 {
        0x280
    } else {
        cmp(cpu, cpu.ecx, 0xc);
        if cpu.ecx != 0xc {
            return no_entity_material(cpu, mem);
        }
        0xf0
    };
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.eax)?;
    let flags = mem.u8(cpu.eax.wrapping_add(0x10a))?;
    set_low(&mut cpu.eax, flags.into());
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = and(cpu, cpu.ecx, 0xffff);
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.edx = mem.u32(cpu.edi.wrapping_add(0x4c))?;
    let alternate = (flags >> 2) & 1;
    set_low(&mut cpu.eax, alternate.into());
    test8(cpu, alternate.into());
    mem.set_u8(esp(cpu, 0x14), alternate)?;
    mem.set_u32(cpu.ebp, cpu.edx)?;
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x50))?;
    mem.set_u32(cpu.ebx, cpu.eax)?;
    cpu.eax = cpu
        .ecx
        .wrapping_add(offset + if alternate != 0 { 2 } else { 0 });
    let value = half(mem, cpu.eax)?;
    set_half(&mut cpu.ecx, value);
    cpu.edx = mem.u32(esp(cpu, 0x18))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.write(cpu.edx, (value as u16).to_le_bytes())?;
    material_exit(cpu, mem)
}

/// Keep the nearest hit that faces the ray.
fn closest_hit(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1829b0 => {
            load_ss(cpu, mem, 0, ONE)?;
            cpu.esp = sub(cpu, cpu.esp, 0xc);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(esp(cpu, 0x18))?;
            let nearer = compare(
                cpu,
                0x1829c0,
                SseOp::Comiss,
                0,
                mem.u32(cpu.ebx.wrapping_add(0x14))?,
            )?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            if !nearer {
                return hit_return(cpu, mem);
            }
            load_ss(cpu, mem, 3, cpu.ebx.wrapping_add(0x14))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esi.wrapping_add(8))?;
            load_ss(cpu, mem, 0, cpu.edi.wrapping_add(0x18))?;
            let better = above(cpu, 0x1829db, 0, 3)?;
            store_ss(cpu, mem, 3, esp(cpu, 0x20))?;
            if !better {
                cpu.edi = pop(cpu, mem)?;
                return hit_return(cpu, mem);
            }
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.esi.wrapping_add(0xc))?;
            cmp(cpu, cpu.ebp, u32::MAX);
            if cpu.ebp != u32::MAX {
                cpu.ecx = mem.u32(esp(cpu, 0x20))?;
                return Ok(mem.call(cpu, 0x183da0, 0x1829fc)?);
            }
            cpu.ecx = 0;
            logic_flags(cpu, 0);
            hit_filter(cpu, mem)
        }
        0x1829fc => {
            let kind = mem.u32(cpu.eax.wrapping_add(0x18))?;
            cmp(cpu, kind, 1);
            load_ss(cpu, mem, 3, esp(cpu, 0x24))?;
            if kind == 1 {
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x20))?;
            } else {
                cpu.ecx = 0;
                logic_flags(cpu, 0);
            }
            hit_filter(cpu, mem)
        }
        _ => {
            cmp(cpu, cpu.eax, cpu.ebp);
            if cpu.eax == cpu.ebp {
                return hit_skip(cpu, mem);
            }
            hit_store(cpu, mem)
        }
    }
}

fn hit_filter(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    test(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        return Ok(mem.call(cpu, 0x1cf280, 0x182a18)?);
    }
    hit_store(cpu, mem)
}

fn hit_store(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    load_ss(cpu, mem, 2, cpu.ebx.wrapping_add(8))?;
    load_ss(cpu, mem, 1, cpu.ebx.wrapping_add(4))?;
    load_ss(cpu, mem, 4, cpu.edi.wrapping_add(0x14))?;
    load_ss(cpu, mem, 0, cpu.ebx)?;
    sse(cpu, 0x182a2f, SseOp::MulSs, 4, 2)?;
    store_ss(cpu, mem, 2, esp(cpu, 0x18))?;
    load_ss(cpu, mem, 2, cpu.edi.wrapping_add(0x10))?;
    sse(cpu, 0x182a3e, SseOp::MulSs, 2, 1)?;
    store_ss(cpu, mem, 1, esp(cpu, 0x14))?;
    load_ss(cpu, mem, 1, cpu.edi.wrapping_add(0xc))?;
    sse(cpu, 0x182a4d, SseOp::MulSs, 1, 0)?;
    store_ss(cpu, mem, 0, esp(cpu, 0x10))?;
    cpu.xmm[0] = [0; 16];
    sse(cpu, 0x182a5a, SseOp::AddSs, 4, 2)?;
    sse(cpu, 0x182a5e, SseOp::AddSs, 4, 1)?;
    if above(cpu, 0x182a62, 0, 4)? {
        cpu.ecx = mem.u32(esp(cpu, 0x10))?;
        cpu.edx = mem.u32(esp(cpu, 0x14))?;
        mem.set_u8(cpu.esi.wrapping_add(0x10), 1)?;
        store_ss(cpu, mem, 3, cpu.edi.wrapping_add(0x18))?;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
        cpu.eax = add(cpu, cpu.eax, 0x1c);
        mem.set_u32(cpu.eax, cpu.ecx)?;
        cpu.ecx = mem.u32(esp(cpu, 0x18))?;
        mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.ecx)?;
        store_ss(cpu, mem, 3, cpu.esi.wrapping_add(4))?;
    }
    hit_skip(cpu, mem)
}

fn hit_skip(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    hit_return(cpu, mem)
}

fn hit_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    Ok(mem.ret(cpu, 8)?)
}

/// `eax` an object handle's word, `ecx` another, `ebx` and a stack pointer
/// the outputs: the model region and permutation a physics pair names.
fn region_permutation(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(TAGS)?;
    cpu.eax = and(cpu, cpu.eax, 0xffff);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.ecx = and(cpu, cpu.ecx, 0xffff);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.eax = cpu.ecx.wrapping_mul(3);
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = mem.u32(
        cpu.edx
            .wrapping_add(cpu.eax.wrapping_mul(4))
            .wrapping_add(8),
    )?;
    cpu.ecx = sx16(mem, cpu.eax.wrapping_add(0x11a))?;
    cpu.edx = sx16(mem, cpu.eax.wrapping_add(0x118))?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
    cpu.eax = 0x6666_6667;
    let wide = i64::from(cpu.eax as i32) * i64::from(cpu.edx as i32);
    cpu.eax = wide as u32;
    cpu.edx = (wide >> 32) as u32;
    multiplied(cpu, i64::from(wide as i32) != wide);
    cpu.edx = sar(cpu, cpu.edx, 2);
    cpu.eax = cpu.edx;
    cpu.eax = shr(cpu, cpu.eax, 0x1f);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(esp(cpu, 0x14))?;
    mem.set_u32(cpu.ebx, u32::MAX)?;
    mem.set_u32(cpu.edx, u32::MAX)?;
    cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
    cpu.edx = 0;
    logic_flags(cpu, 0);
    test(cpu, cpu.esi);
    let mut found = false;
    if cpu.esi as i32 > 0 {
        cpu.edi = mem.u32(cpu.edi.wrapping_add(0x74))?;
        push(cpu, mem, cpu.ebp)?;
        loop {
            cpu.ebp = sx8(mem, cpu.edi.wrapping_add(5))?;
            let wanted = mem.u32(esp(cpu, 0x10))?;
            cmp(cpu, cpu.ebp, wanted);
            if cpu.ebp == wanted {
                found = true;
                break;
            }
            cpu.edx = inc(cpu, cpu.edx);
            cpu.edi = add(cpu, cpu.edi, 0x10);
            cmp(cpu, cpu.edx, cpu.esi);
            if cpu.edx as i32 >= cpu.esi as i32 {
                break;
            }
        }
        if !found {
            cpu.ebp = pop(cpu, mem)?;
        }
    }
    if found {
        test(cpu, cpu.edx);
        mem.set_u32(cpu.ebx, cpu.edx)?;
        let in_range = if (cpu.edx as i32) < 0 {
            cpu.eax = 0;
            logic_flags(cpu, 0);
            false
        } else {
            cpu.eax = dec(cpu, cpu.eax);
            cmp(cpu, cpu.edx, cpu.eax);
            cpu.edx as i32 <= cpu.eax as i32
        };
        let go = in_range || {
            cmp(cpu, cpu.eax, cpu.edx);
            cpu.eax == cpu.edx
        };
        if go {
            let value = mem.u8(cpu.ecx.wrapping_add(cpu.edx))?;
            set_low(&mut cpu.ecx, value.into());
            sub_flags(cpu, value.into(), 0xff, 8);
            if value != 0xff {
                cpu.eax = value as i8 as u32;
                cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
                let at = cpu
                    .ecx
                    .wrapping_add(cpu.eax.wrapping_mul(8))
                    .wrapping_add(6);
                cpu.edx = sx8(mem, at)?;
                let wanted = mem.u32(esp(cpu, 0x14))?;
                cmp(cpu, cpu.edx, wanted);
                if cpu.edx == wanted {
                    cpu.ecx = mem.u32(esp(cpu, 0x18))?;
                    mem.set_u32(cpu.ecx, cpu.eax)?;
                }
            }
        }
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    Ok(mem.ret(cpu, 0xc)?)
}

fn regions_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.esi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x14);
    Ok(mem.ret(cpu, 8)?)
}

/// Fill the table at `esi` with each physics region's model regions.
fn physics_regions(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // Whether the loop is entered after the callee, or from the top.
    let mut resumed = pc == 0x181b77;
    if !resumed {
        cpu.esp = sub(cpu, cpu.esp, 0x14);
        cpu.eax = mem.u32(esp(cpu, 0x18))?;
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.ecx = mem.u32(TAGS)?;
        cpu.eax = and(cpu, cpu.eax, 0xffff);
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = mem.u32(
            cpu.edx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(8),
        )?;
        cpu.edx = mem.u32(cpu.eax)?;
        cpu.edx = and(cpu, cpu.edx, 0xffff);
        cpu.edx = shl(cpu, cpu.edx, 4);
        cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8))?;
        cpu.edx = mem.u32(cpu.eax.wrapping_add(0x38))?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = 0;
        logic_flags(cpu, 0);
        cmp(cpu, cpu.edx, u32::MAX);
        mem.set_u32(esp(cpu, 0xc), cpu.edx)?;
        mem.set_u32(cpu.esi, cpu.edi)?;
        if cpu.edx == u32::MAX {
            return regions_return(cpu, mem);
        }
        cpu.eax = cpu.edx;
        cpu.eax = and(cpu, cpu.eax, 0xffff);
        cpu.eax = shl(cpu, cpu.eax, 4);
        cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            return regions_return(cpu, mem);
        }
        cpu.eax = and(cpu, cpu.eax, 0xffff);
        cpu.eax = shl(cpu, cpu.eax, 4);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
        cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0xc8))?;
        cpu.eax = 0;
        logic_flags(cpu, 0);
        cmp(cpu, cpu.ecx, cpu.edi);
        mem.set_u32(cpu.esi, cpu.ecx)?;
        if cpu.ecx as i32 > cpu.edi as i32 {
            cpu.ecx = cpu.esi.wrapping_add(0x44);
            loop {
                mem.set_u32(cpu.ecx, cpu.edi)?;
                cpu.ebx = mem.u32(cpu.esi)?;
                cpu.eax = inc(cpu, cpu.eax);
                cpu.ecx = add(cpu, cpu.ecx, 0x44);
                cmp(cpu, cpu.eax, cpu.ebx);
                if cpu.eax as i32 >= cpu.ebx as i32 {
                    break;
                }
            }
        }
        mem.set_u32(cpu.esi.wrapping_add(0x4444), cpu.edi)?;
        let count = mem.u32(cpu.ebp.wrapping_add(0x38))?;
        cmp(cpu, count, cpu.edi);
        mem.set_u32(esp(cpu, 0xc), cpu.edi)?;
        if count as i32 <= cpu.edi as i32 {
            return regions_end(cpu, mem);
        }
        mem.set_u32(esp(cpu, 0x10), cpu.edi)?;
    }
    loop {
        if resumed {
            cpu.ecx = mem.u32(esp(cpu, 0x18))?;
            cpu.eax = or(cpu, cpu.eax, u32::MAX);
            cmp(cpu, cpu.ecx, cpu.eax);
            let mut wanted = cpu.ecx != cpu.eax;
            if wanted {
                let second = mem.u32(esp(cpu, 0x1c))?;
                cmp(cpu, second, cpu.eax);
                wanted = second != cpu.eax;
            }
            if wanted {
                append_region(cpu, mem)?;
            }
        } else {
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x3c))?;
            cpu.ebx = mem.u32(esp(cpu, 0x10))?;
            cpu.ecx = sx16(mem, cpu.eax.wrapping_add(cpu.ebx))?;
            cpu.eax = add(cpu, cpu.eax, cpu.ebx);
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx == u32::MAX {
                cpu.edi = cpu.esi.wrapping_add(0x4404);
            } else {
                cpu.ecx = imul(cpu, cpu.ecx, 0x44);
                cpu.edi = cpu.ecx.wrapping_add(cpu.esi).wrapping_add(4);
            }
            let all = mem.u8(esp(cpu, 0x28))?;
            set_low(&mut cpu.ecx, all.into());
            test8(cpu, all.into());
            if all == 0 {
                cpu.ecx = esp(cpu, 0x1c);
                push(cpu, mem, cpu.ecx)?;
                cpu.ecx = sx16(mem, cpu.eax.wrapping_add(4))?;
                cpu.eax = sx16(mem, cpu.eax.wrapping_add(2))?;
                push(cpu, mem, cpu.ecx)?;
                cpu.ecx = mem.u32(esp(cpu, 0x2c))?;
                push(cpu, mem, cpu.eax)?;
                cpu.ebx = esp(cpu, 0x24);
                cpu.eax = cpu.edx;
                return Ok(mem.call(cpu, 0x181cf0, 0x181b77)?);
            }
            append_region(cpu, mem)?;
        }
        resumed = false;
        cpu.eax = mem.u32(esp(cpu, 0xc))?;
        cpu.edx = mem.u32(esp(cpu, 0x10))?;
        cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x38))?;
        cpu.eax = inc(cpu, cpu.eax);
        cpu.edx = add(cpu, cpu.edx, 0x90);
        cmp(cpu, cpu.eax, cpu.ecx);
        mem.set_u32(esp(cpu, 0xc), cpu.eax)?;
        mem.set_u32(esp(cpu, 0x10), cpu.edx)?;
        if cpu.eax as i32 >= cpu.ecx as i32 {
            return regions_end(cpu, mem);
        }
        cpu.edx = mem.u32(esp(cpu, 0x14))?;
    }
}

/// Append the region's index to the list at `edi`, counted at `edi+40h`.
fn append_region(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let at = cpu.edi.wrapping_add(0x40);
    cpu.ecx = mem.u32(at)?;
    let index = mem.u8(esp(cpu, 0xc))?;
    set_low(&mut cpu.edx, index.into());
    mem.set_u8(cpu.edi.wrapping_add(cpu.ecx), index)?;
    let count = mem.u32(at)?;
    mem.set_u32(at, count.wrapping_add(1))?;
    inc(cpu, count);
    Ok(())
}

fn regions_end(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    regions_return(cpu, mem)
}

#[cfg(test)]
mod tests;
