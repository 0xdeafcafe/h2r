//! The Havok component's rigid bodies, phantoms and construction, as native
//! Rust: body queries and motion, velocity clipping, saved state, activation
//! and teardown. Guest memory is read and written in the retail order, calls
//! run at their retail sites, and registers, flags, SSE and x87 state are
//! left as the original leaves them.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:havok-constraint";
pub(crate) const NAME: &str = "Havok component method";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e0300;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e3b44;
/// The Havok component table: 160-byte entries, as [`OBJECTS`].
const COMPONENTS: u32 = 0x51e9b8;
/// The game clock: ticks a second at `+2`, the tick count at `+8`.
const CLOCK: u32 = 0x510c54;
/// The velocity clipping window, in seconds.
const CLIP_SECONDS: u32 = 0x45dd28;
const BYTE_SCALE: u32 = 0x45dbb4;
const HALF: u32 = 0x45dbbc;
const ONE: u32 = 0x45dbc0;
const SWEEP_SCALE: u32 = 0x45dc20;
const ALLOCATOR: u32 = 0x480118;
const ZERO_VECTOR: u32 = 0x4687a4;
const ZERO_PIVOT: u32 = 0x468788;
/// `0x1cff80`'s jump table, by constraint type.
const PIVOT_CASES: u32 = 0x1d0068;
/// `0x1cf120`'s jump table and the object-type bytes that index it.
const BUILD_CASES: u32 = 0x1cf1f4;
const BUILD_KINDS: u32 = 0x1cf20c;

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

type Step = Result<TransferAbi, Trap>;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    /// The return addresses of its calls.
    resumes: &'static [u32],
    /// A body from its entry or one of its resume points, named by `pc`.
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Site {
    Site {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

// In address order.
static SITES: &[Site] = &[
    site(
        0x1cf120,
        209,
        0x36d669143643b461,
        &[0x1cf178, 0x1cf181, 0x1cf188, 0x1cf1a1, 0x1cf1ad, 0x1cf1c4],
        construct_rigid_bodies,
    ),
    site(0x1cf950, 159, 0x93fe59c48d9cdba0, &[], init_component),
    site(
        0x1cf9f0,
        207,
        0x2b94075e053294f4,
        &[
            0x1cf9fd, 0x1cfa04, 0x1cfa2e, 0x1cfa3e, 0x1cfa73, 0x1cfa9a, 0x1cfabe,
        ],
        dispose_component,
    ),
    site(
        0x1cfac0,
        204,
        0xfab79bf1c3adca8a,
        &[0x1cfb88],
        move_shape_phantom,
    ),
    site(
        0x1cfb90,
        382,
        0xbaf659e6b76168b7,
        &[0x1cfcf7, 0x1cfd0a],
        move_aabb_phantom,
    ),
    site(
        0x1cfd10,
        209,
        0x0d76be3f32e723ae,
        &[0x1cfd60],
        velocity_clipped,
    ),
    site(0x1cfdf0, 62, 0xaa83830524b3aa98, &[], clipping_active),
    site(0x1cfe30, 58, 0x1e5f921cf40fc6f6, &[], expire_clipping),
    site(
        0x1cff80,
        229,
        0x20e51ed278934c8f,
        &[
            0x1cffac, 0x1cffb8, 0x1cffc6, 0x1cffd2, 0x1cffe0, 0x1cffec, 0x1cfffa, 0x1d0006,
        ],
        pivots,
    ),
    site(
        0x1d0870,
        104,
        0x9befce24560ce99c,
        &[0x1d0888],
        body_position,
    ),
    site(
        0x1d08e0,
        239,
        0x92198b96376ba530,
        &[0x1d093c],
        body_transform,
    ),
    site(0x1d09d0, 74, 0xf56cbadecdf3b5f7, &[], linear_velocity),
    site(
        0x1d0a20,
        164,
        0x92de13b11674bd4b,
        &[0x1d0a80],
        point_velocity,
    ),
    site(0x1d0ad0, 74, 0x3dc8471304b2ca87, &[], angular_velocity),
    site(
        0x1d0b20,
        135,
        0x8472fb40b47ce7e9,
        &[0x1d0b42],
        inertia_tensor,
    ),
    site(0x1d0bb0, 74, 0x9b0c0476430c191f, &[], body_mass),
    site(
        0x1d0c20,
        198,
        0x23641b03b9381227,
        &[0x1d0cdf],
        set_transform,
    ),
    site(
        0x1d0cf0,
        220,
        0xa770113abbaec27f,
        &[
            0x1d0d3a, 0x1d0d48, 0x1d0d6e, 0x1d0d7f, 0x1d0d86, 0x1d0d98, 0x1d0dab, 0x1d0dc6,
        ],
        apply_transform,
    ),
    site(
        0x1d0dd0,
        125,
        0x5a32aaa5befeffe9,
        &[0x1d0e26, 0x1d0e39, 0x1d0e46],
        set_linear_velocity,
    ),
    site(
        0x1d0e50,
        139,
        0xf1f4b41519b89113,
        &[0x1d0eb4, 0x1d0ec7, 0x1d0ed4],
        set_angular_velocity,
    ),
    site(
        0x1d0ee0,
        293,
        0xb0ffa8db1780eb19,
        &[0x1d0fc0, 0x1d0fce, 0x1d0fdc, 0x1d0ffe],
        hard_keyframe,
    ),
    site(0x1d1010, 151, 0x77590d0e89d7722e, &[0x1d10a1], accelerate),
    site(
        0x1d10b0,
        162,
        0x13ac64542713dfe6,
        &[0x1d112d, 0x1d1140, 0x1d114d],
        accelerate_angular,
    ),
    site(
        0x1d1160,
        198,
        0xde15a3fb600720ed,
        &[0x1d117d, 0x1d1221],
        accelerate_at_point,
    ),
    site(
        0x1d1910,
        177,
        0x4ae9d920e97aa680,
        &[0x1d1989, 0x1d19a5],
        override_deactivation,
    ),
    site(0x1d1a20, 317, 0x76286eba3f96d3b5, &[0x1d1a97], save_bodies),
    site(0x1d1c10, 70, 0x13dce7ee753b8aa5, &[0x1d1c32], is_active),
    site(
        0x1d1c60,
        58,
        0xf0de1b32b1cc56e3,
        &[0x1d1c8c],
        force_activate,
    ),
    site(
        0x1d1ca0,
        85,
        0xd8f7fa5d6c26fdd7,
        &[0x1d1cda],
        position_controlled,
    ),
    site(0x1d3550, 118, 0x7ecf1725da82a316, &[], function_value),
    site(
        0x1d4360,
        102,
        0xdfceb0f17502d6d4,
        &[0x1d438d, 0x1d439e, 0x1d43b0, 0x1d43c0],
        object_transform,
    ),
    site(
        0x1d43d0,
        285,
        0x3f69aaae02972d90,
        &[0x1d4422, 0x1d44d8],
        adjust_transform,
    ),
    site(0x1d6560, 204, 0xae14bc7a9f7f945c, &[0x1d65e7], rigid_edges),
    site(
        0x1d7390,
        105,
        0x984bebe2a429fec4,
        &[0x1d73a3, 0x1d73bb, 0x1d73c6, 0x1d73f0],
        new_sweep_shape,
    ),
    site(0x1d8dd0, 26, 0xe684a9360d8e99ab, &[0x1d8de8], deallocate),
];

/// The direct callees outside this module.
const TARGETS: &[u32] = &[
    0xba160, 0xdb540, 0xe0d70, 0xe5240, 0xefb60, 0x142a60, 0x182b90, 0x1c4b00, 0x1ce210, 0x1d01c0,
    0x1d1260, 0x1d1540, 0x1d56a0, 0x1d56f0, 0x1d5940, 0x1d6b80, 0x1d6ca0, 0x1d8e80, 0x2da2d0,
    0x2da3f0, 0x2da5d0, 0x2db880, 0x2dbcf0, 0x2dbfc0, 0x2dc030, 0x30b080, 0x30bc40, 0x30bc60,
    0x3126f0, 0x312920, 0x312ab0, 0x313320, 0x3134a0, 0x313b30, 0x313c50, 0x3140c0, 0x3141c0,
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep. Virtual callees come from the image's
/// vtables, which the lift already follows.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    TARGETS.iter().copied()
}

fn site_at(entry: u32) -> Option<&'static Site> {
    let i = SITES.binary_search_by_key(&entry, |s| s.entry).ok()?;
    Some(&SITES[i])
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let site = site_at(entry)
            .ok_or_else(|| anyhow::anyhow!("unknown Havok component method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok component method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok component method at {entry:#x}"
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

// Memory, stack and calls.

fn read(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    mem.u32(addr)
}

/// The word at `base + offset`.
fn at(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(base.wrapping_add(offset))
}

fn byte(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(mem.u8(addr)?))
}

fn half(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(u16::from_le_bytes(mem.read::<2>(addr)?)))
}

fn sx16(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(i16::from_le_bytes(mem.read::<2>(addr)?) as u32)
}

fn sp(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.esp.wrapping_add(offset)
}

fn call(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Step {
    Ok(mem.call(cpu, target, resume)?)
}

fn ret(cpu: &mut CpuAbi, mem: &Guest, popped: u32) -> Step {
    Ok(mem.ret(cpu, popped)?)
}

/// `rep movsd` of `ecx` dwords from `esi` to `edi`, either way by `DF`.
fn copy_dwords(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while cpu.ecx != 0 {
        let value = read(mem, cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

// Integer flags.

fn set_low(register: &mut u32, value: u32) {
    *register = (*register & !0xff) | (value & 0xff);
}

fn set_word(register: &mut u32, value: u32) {
    *register = (*register & !0xffff) | (value & 0xffff);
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

/// `test`, `and`, `or` or `xor`.
fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// The same with an 8-bit result.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

/// `inc` or `dec`: CF keeps its value and its definedness.
fn keep_carry(cpu: &mut CpuAbi, flags: impl FnOnce(&mut CpuAbi)) {
    let (value, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    flags(cpu);
    cpu.eflags = (cpu.eflags & !1) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | defined;
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(cpu, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

fn shifted(cpu: &mut CpuAbi, value: u32, carry: bool, overflow: bool, count: u32) -> u32 {
    logic_flags(cpu, value);
    cpu.eflags = (cpu.eflags & !0x801) | u32::from(carry);
    cpu.eflags_defined |= 1;
    if count == 1 {
        cpu.eflags |= u32::from(overflow) << 11;
        cpu.eflags_defined |= 0x800;
    } else {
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

/// `push ebp; mov ebp,esp; and esp,-16; sub esp,size`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, size: u32) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = logic(cpu, cpu.esp & !15);
    cpu.esp = sub(cpu, cpu.esp, size);
    Ok(())
}

/// `mov esp,ebp; pop ebp`.
fn unframe(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

// SSE.

fn low(cpu: &CpuAbi, x: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[x]) as u32
}

/// `movss` from memory clears the upper lanes.
fn load(cpu: &mut CpuAbi, mem: &Guest, x: usize, addr: u32) -> Result<(), GuestFault> {
    let value = read(mem, addr)?;
    cpu.xmm[x] = u128::from(value).to_le_bytes();
    Ok(())
}

fn store(cpu: &CpuAbi, mem: &mut Guest, x: usize, addr: u32) -> Result<(), GuestFault> {
    mem.set_u32(addr, low(cpu, x))
}

/// `movss` through `xmm0` for each `(from, to)` offset pair.
fn copy_floats(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    from: u32,
    to: u32,
    pairs: &[(u32, u32)],
) -> Result<(), GuestFault> {
    for &(source, target) in pairs {
        load(cpu, mem, 0, from.wrapping_add(source))?;
        store(cpu, mem, 0, to.wrapping_add(target))?;
    }
    Ok(())
}

fn aligned(pc: u32, addr: u32) -> Result<(), Trap> {
    if addr & 15 != 0 {
        return Err(Trap::Exception(pc, GuestException::GeneralProtection));
    }
    Ok(())
}

fn load_ps(cpu: &mut CpuAbi, mem: &Guest, pc: u32, x: usize, addr: u32) -> Result<(), Trap> {
    aligned(pc, addr)?;
    cpu.xmm[x] = mem.read::<16>(addr)?;
    Ok(())
}

fn store_ps(cpu: &CpuAbi, mem: &mut Guest, pc: u32, x: usize, addr: u32) -> Result<(), Trap> {
    aligned(pc, addr)?;
    Ok(mem.write(addr, cpu.xmm[x])?)
}

fn sse_value(cpu: &mut CpuAbi, pc: u32, op: SseOp, a: u128, b: u128) -> Result<u128, Trap> {
    ir::interp::sse_op(&mut cpu.mxcsr, op, &[a, b])
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))
}

/// An SSE operation on `xmm[x]` with a dword or register source.
fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, x: usize, source: u128) -> Result<(), Trap> {
    let a = u128::from_le_bytes(cpu.xmm[x]);
    cpu.xmm[x] = sse_value(cpu, pc, op, a, source)?.to_le_bytes();
    Ok(())
}

/// `comiss` or `ucomiss`, the flags committed only when it completes.
fn compare(cpu: &mut CpuAbi, pc: u32, op: SseOp, x: usize, source: u32) -> Result<(), Trap> {
    let a = u128::from(low(cpu, x));
    let flags = sse_value(cpu, pc, op, a, source.into())? as u32;
    cpu.eflags = (cpu.eflags & !0x8d5) | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(())
}

/// `lahf; test ah,44h` after `ucomiss`: whether the operands compared equal.
fn equal(cpu: &mut CpuAbi) -> bool {
    let ah = (cpu.eflags & 0xd5) | 2;
    cpu.eax = (cpu.eax & 0xffff_00ff) | (ah << 8);
    logic8(cpu, ah & 0x44);
    (ah & 0x44) == 0x40
}

// x87.

struct Operands<'a> {
    mem: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.mem.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    fn write(&mut self, addr: u32, bytes: &[u8]) -> Result<(), u32> {
        self.mem.write_bytes(addr, bytes, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// One x87 instruction, its retail bytes and the address of its memory
/// operand, if it has one.
fn x87(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    code: &[u8],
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
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands { mem, fault: None };
    let ins = Decoder::with_ip(32, code, pc.into(), DecoderOptions::NONE).decode();
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.map_or(Trap::Unmodelled(pc), Trap::Memory));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = (u16::from(code[0] & 7) << 8) | u16::from(code[1]);
    if let Some(operand) = operand {
        interp.x87.data_pointer = operand;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    cpu.x87 = after.x87;
    cpu.eflags = after.eflags;
    cpu.eflags_defined = after.eflags_defined;
    Ok(())
}

/// An x87 instruction on `[esp+offset]`; `reg` is its ModRM register field.
fn x87_stack(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    opcode: u8,
    reg: u8,
    offset: u8,
) -> Result<(), Trap> {
    let operand = Some(sp(cpu, offset.into()));
    if offset == 0 {
        x87(cpu, mem, pc, &[opcode, 0x04 | reg << 3, 0x24], operand)
    } else {
        x87(
            cpu,
            mem,
            pc,
            &[opcode, 0x44 | reg << 3, 0x24, offset],
            operand,
        )
    }
}

/// `cvtsi2ss; mulss; movss; fld; fistp`: the clipping window of `rate` ticks a
/// second, rounded by the FPU into `[esp+whole]`.
fn window_ticks(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: [u32; 4],
    rate: u32,
    float: u8,
    whole: u8,
) -> Result<(), Trap> {
    sse(cpu, pc[0], SseOp::Cvtsi2ss, 0, rate.into())?;
    let seconds = read(mem, CLIP_SECONDS)?;
    sse(cpu, pc[1], SseOp::MulSs, 0, seconds.into())?;
    store(cpu, mem, 0, sp(cpu, float.into()))?;
    x87_stack(cpu, mem, pc[2], 0xd9, 0, float)?;
    x87_stack(cpu, mem, pc[3], 0xdb, 3, whole)
}

// Velocity clipping.

/// `0x1cfdf0`, `edx` a clipping record: whether its last clip is recent.
fn clipping_active(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = sub(cpu, cpu.esp, 8);
    cpu.ecx = read(mem, CLOCK)?;
    cpu.eax = at(mem, cpu.ecx, 8)?;
    cpu.ecx = sx16(mem, cpu.ecx.wrapping_add(2))?;
    window_ticks(
        cpu,
        mem,
        [0x1cfe00, 0x1cfe04, 0x1cfe11, 0x1cfe14],
        cpu.ecx,
        0,
        4,
    )?;
    cpu.ecx = at(mem, cpu.edx, 0x10)?;
    cpu.edx = read(mem, sp(cpu, 4))?;
    cpu.eax = sub(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = logic(cpu, 0);
    let less = (cpu.eax as i32) < cpu.edx as i32;
    cmp(cpu, cpu.eax, cpu.edx);
    set_low(&mut cpu.ecx, u32::from(less));
    set_low(&mut cpu.eax, cpu.ecx);
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, mem, 0)
}

/// `0x1cfe30`: move the last clip back so that it expires at the next update.
fn expire_clipping(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = sub(cpu, cpu.esp, 8);
    cpu.ecx = read(mem, CLOCK)?;
    cpu.eax = at(mem, cpu.ecx, 8)?;
    cpu.ecx = sx16(mem, cpu.ecx.wrapping_add(2))?;
    window_ticks(
        cpu,
        mem,
        [0x1cfe40, 0x1cfe44, 0x1cfe51, 0x1cfe54],
        cpu.ecx,
        0,
        4,
    )?;
    let ticks = read(mem, sp(cpu, 4))?;
    cpu.eax = sub(cpu, cpu.eax, ticks);
    cpu.edx = read(mem, sp(cpu, 0x0c))?;
    cpu.eax = inc(cpu, cpu.eax);
    mem.set_u32(cpu.edx.wrapping_add(0x10), cpu.eax)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, mem, 4)
}

/// `0x1cfd10`, `edi` a contact: record the clipped speed if it is the
/// fastest within the window.
fn velocity_clipped(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1cfd10 {
        cpu.esp = sub(cpu, cpu.esp, 0x0c);
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = read(mem, sp(cpu, 0x14))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        push(cpu, mem, cpu.ebx)?;
    }
    let another = pc == 0x1cfd10 || {
        cpu.esi = inc(cpu, cpu.esi);
        cmp(cpu, cpu.esi, 2);
        (cpu.esi as i32) < 2
    };
    // Each of the contact's two bodies, its point velocity from 0x182b90.
    if another {
        logic(cpu, cpu.esi);
        cpu.edx = at(mem, cpu.edi, if cpu.esi == 0 { 8 } else { 0x0c })?;
        cpu.ecx = at(mem, cpu.edx, 0x0c)?;
        logic(cpu, cpu.ecx);
        cpu.eax = cpu.edx;
        // A cyclic parent chain never yields. Check only links already read.
        let mut checkpoint = cpu.edx;
        let mut links = 0u64;
        while cpu.ecx != 0 {
            cpu.eax = cpu.ecx;
            if cpu.eax == checkpoint {
                return Err(GuestFault {
                    addr: cpu.eax.wrapping_add(0x0c),
                    len: 4,
                    access: runtime::guest::Access::Read,
                    reason: runtime::guest::FaultReason::InvalidOperation,
                }
                .into());
            }
            links += 1;
            if links.is_power_of_two() {
                checkpoint = cpu.eax;
            }
            cpu.ecx = at(mem, cpu.eax, 0x0c)?;
            logic(cpu, cpu.ecx);
        }
        let kind = at(mem, cpu.eax, 0x18)?;
        cmp(cpu, kind, 1);
        cpu.eax = if kind == 1 {
            at(mem, cpu.eax, 0x20)?
        } else {
            logic(cpu, 0)
        };
        cpu.ecx = sp(cpu, 0x1c);
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = sp(cpu, 0x10);
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = read(mem, cpu.edx)?;
        cpu.ebx = sp(cpu, 0x18).wrapping_add(cpu.esi.wrapping_mul(4));
        return call(cpu, mem, 0x182b90, 0x1cfd60);
    }
    x87_stack(cpu, mem, 0x1cfd66, 0xd9, 0, 0x10)?;
    cpu.ecx = read(mem, CLOCK)?;
    x87_stack(cpu, mem, 0x1cfd70, 0xd8, 1, 0x14)?;
    cpu.ebx = pop(cpu, mem)?;
    x87(cpu, mem, 0x1cfd75, &[0xd9, 0xfa], None)?;
    x87_stack(cpu, mem, 0x1cfd77, 0xd8, 1, 0x1c)?;
    x87_stack(cpu, mem, 0x1cfd7b, 0xd9, 3, 0x1c)?;
    let best = cpu.ebp.wrapping_add(0x14);
    x87(cpu, mem, 0x1cfd7f, &[0xd9, 0x45, 0x14], Some(best))?;
    x87_stack(cpu, mem, 0x1cfd82, 0xd9, 0, 0x1c)?;
    x87(cpu, mem, 0x1cfd86, &[0xdf, 0xf1], None)?;
    x87(cpu, mem, 0x1cfd88, &[0xdd, 0xd8], None)?;
    let mut keep = false;
    // `ja`: CF and ZF both clear.
    if cpu.eflags & 0x41 != 0 {
        cpu.edx = sx16(mem, cpu.ecx.wrapping_add(2))?;
        cpu.eax = at(mem, cpu.ecx, 8)?;
        window_ticks(
            cpu,
            mem,
            [0x1cfd93, 0x1cfd97, 0x1cfda5, 0x1cfda9],
            cpu.edx,
            0x18,
            8,
        )?;
        cpu.esi = at(mem, cpu.ebp, 0x10)?;
        cpu.edx = read(mem, sp(cpu, 8))?;
        cpu.eax = sub(cpu, cpu.eax, cpu.esi);
        cmp(cpu, cpu.eax, cpu.edx);
        keep = (cpu.eax as i32) < cpu.edx as i32;
    }
    if keep {
        cpu.ecx = at(mem, cpu.ecx, 8)?;
        cpu.esi = pop(cpu, mem)?;
        mem.set_u32(cpu.ebp.wrapping_add(0x10), cpu.ecx)?;
    } else {
        load(cpu, mem, 0, sp(cpu, 0x1c))?;
        store(cpu, mem, 0, cpu.ebp.wrapping_add(0x14))?;
        cpu.eax = at(mem, cpu.ecx, 8)?;
        cpu.esi = pop(cpu, mem)?;
        mem.set_u32(cpu.ebp.wrapping_add(0x10), cpu.eax)?;
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x0c);
    ret(cpu, mem, 8)
}

// Construction and teardown.

/// `0x1cf950`, `eax` a component and `edx` its object: reset the record.
fn init_component(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esp = sub(cpu, cpu.esp, 8);
    let record = cpu.eax;
    let field = |o: u32| record.wrapping_add(o);
    mem.set_u32(field(8), cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = read(mem, CLOCK)?;
    cpu.ecx = logic(cpu, 0);
    cpu.edx = logic(cpu, u32::MAX);
    mem.set_u32(field(4), cpu.ecx)?;
    mem.set_u32(field(0x0c), cpu.edx)?;
    cpu.esi = sx16(mem, cpu.esi.wrapping_add(2))?;
    window_ticks(
        cpu,
        mem,
        [0x1cf96c, 0x1cf970, 0x1cf97e, 0x1cf982],
        cpu.esi,
        4,
        8,
    )?;
    cpu.esi = read(mem, sp(cpu, 8))?;
    cpu.xmm[0] = [0; 16];
    let (dl, cl) = (cpu.edx as u8, cpu.ecx as u8);
    mem.set_u8(field(0x18), dl)?;
    mem.set_u8(field(0x19), dl)?;
    mem.set_u32(field(0x20), cpu.edx)?;
    store(cpu, mem, 0, field(0x14))?;
    for offset in [0x1a, 0x1b, 0x1c] {
        mem.set_u8(field(offset), cl)?;
    }
    cpu.esi = sub(cpu, 0, cpu.esi);
    mem.set_u32(field(0x10), cpu.esi)?;
    mem.set_u32(field(0x70), cpu.ecx)?;
    mem.set_u32(field(0x74), cpu.ecx)?;
    cpu.edx = 0x8000_0000;
    // Three empty arrays, then the two phantoms.
    for (offset, value) in [
        (0x78, cpu.edx),
        (0x7c, 0),
        (0x80, 0),
        (0x84, cpu.edx),
        (0x88, 0),
        (0x8c, 0),
        (0x90, cpu.edx),
        (0x94, 0),
        (0x98, 0),
        (0x9c, 0),
    ] {
        mem.set_u32(field(offset), value)?;
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 8);
    ret(cpu, mem, 0)
}

/// Push the allocator's `deallocate(block, size, tag)` and call it.
fn free(cpu: &mut CpuAbi, mem: &mut Guest, size: u32, pointer: u32, resume: u32) -> Step {
    push(cpu, mem, 0x12)?;
    push(cpu, mem, size)?;
    cpu.eax = at(mem, cpu.esi, pointer)?;
    push(cpu, mem, cpu.eax)?;
    let target = at(mem, cpu.edx, 0x14)?;
    call(cpu, mem, target, resume)
}

/// `0x1cf9f0`, `esi` a component: remove it and free its arrays.
fn dispose_component(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1cf9f0 {
        let flags = byte(mem, cpu.esi.wrapping_add(4))?;
        logic8(cpu, flags & 0x20);
        if flags & 0x20 != 0 {
            cpu.ecx = cpu.esi;
            return call(cpu, mem, 0x1d1260, 0x1cf9fd);
        }
    }
    if pc == 0x1cf9f0 || pc == 0x1cf9fd {
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.esi)?;
        return call(cpu, mem, 0x1d01c0, 0x1cfa04);
    }
    let mut pc = pc;
    if pc == 0x1cfa04 {
        cpu.edi = at(mem, cpu.esi, 0x94)?;
        logic(cpu, cpu.edi);
        if cpu.edi == 0 {
            pc = 0;
        } else {
            cpu.eax = at(mem, cpu.edi, 8)?;
            logic(cpu, cpu.eax);
            if cpu.eax as i32 >= 0 {
                cpu.ecx = read(mem, ALLOCATOR)?;
                cpu.edx = read(mem, cpu.ecx)?;
                cpu.eax = logic(cpu, cpu.eax & 0x7fff_ffff);
                push(cpu, mem, 0x12)?;
                cpu.eax = shl(cpu, cpu.eax, 3);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = read(mem, cpu.edi)?;
                push(cpu, mem, cpu.eax)?;
                let target = at(mem, cpu.edx, 0x14)?;
                return call(cpu, mem, target, 0x1cfa2e);
            }
            pc = 0x1cfa2e;
        }
    }
    if pc == 0x1cfa2e {
        cpu.ecx = read(mem, ALLOCATOR)?;
        cpu.edx = read(mem, cpu.ecx)?;
        push(cpu, mem, 0x12)?;
        push(cpu, mem, 0x0c)?;
        push(cpu, mem, cpu.edi)?;
        let target = at(mem, cpu.edx, 0x14)?;
        return call(cpu, mem, target, 0x1cfa3e);
    }
    if pc == 0x1cfa3e {
        mem.set_u32(cpu.esi.wrapping_add(0x94), 0)?;
        pc = 0;
    }
    // Each array: its capacity's top bit marks storage it does not own.
    if pc == 0 {
        cpu.eax = at(mem, cpu.esi, 0x90)?;
        logic(cpu, cpu.eax);
        cpu.edi = pop(cpu, mem)?;
        if cpu.eax as i32 >= 0 {
            cpu.ecx = read(mem, ALLOCATOR)?;
            cpu.edx = read(mem, cpu.ecx)?;
            cpu.eax = logic(cpu, cpu.eax & 0x7fff_ffff);
            cpu.eax = cpu.eax.wrapping_mul(9);
            cpu.eax = shl(cpu, cpu.eax, 3);
            return free(cpu, mem, cpu.eax, 0x88, 0x1cfa73);
        }
        pc = 0x1cfa73;
    }
    if pc == 0x1cfa73 {
        cpu.eax = at(mem, cpu.esi, 0x84)?;
        logic(cpu, cpu.eax);
        if cpu.eax as i32 >= 0 {
            cpu.ecx = read(mem, ALLOCATOR)?;
            cpu.edx = read(mem, cpu.ecx)?;
            cpu.eax = logic(cpu, cpu.eax & 0x7fff_ffff);
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.eax = shl(cpu, cpu.eax, 2);
            return free(cpu, mem, cpu.eax, 0x7c, 0x1cfa9a);
        }
        pc = 0x1cfa9a;
    }
    if pc == 0x1cfa9a {
        cpu.eax = at(mem, cpu.esi, 0x78)?;
        logic(cpu, cpu.eax);
        if cpu.eax as i32 >= 0 {
            cpu.ecx = read(mem, ALLOCATOR)?;
            cpu.edx = read(mem, cpu.ecx)?;
            cpu.eax = logic(cpu, cpu.eax & 0x7fff_ffff);
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.eax = shl(cpu, cpu.eax, 5);
            return free(cpu, mem, cpu.eax, 0x70, 0x1cfabe);
        }
    }
    ret(cpu, mem, 0)
}

/// `0x1cf120`, `eax` a component index: build its bodies by the object's type,
/// then set its collision filter.
fn construct_rigid_bodies(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1cf120 {
        push(cpu, mem, cpu.ecx)?;
        cpu.edx = read(mem, OBJECTS)?;
        cpu.eax = logic(cpu, cpu.eax & 0xffff);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax.wrapping_mul(5);
        cpu.eax = read(mem, COMPONENTS)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = at(mem, cpu.eax, 0x44)?;
        cpu.esi = shl(cpu, cpu.esi, 5);
        cpu.eax = at(mem, cpu.esi.wrapping_add(cpu.edi), 8)?;
        cpu.esi = add(cpu, cpu.esi, cpu.edi);
        cpu.eax = logic(cpu, cpu.eax & 0xffff);
        cpu.ecx = cpu.eax.wrapping_mul(3);
        cpu.eax = at(mem, cpu.edx, 0x44)?;
        cpu.ebx = at(mem, cpu.eax, cpu.ecx.wrapping_mul(4).wrapping_add(8))?;
        cpu.eax = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
        let kind = byte(mem, cpu.eax.wrapping_add(2))?;
        set_low(&mut cpu.eax, kind);
        cpu.ecx = mem.u8(cpu.ebx.wrapping_add(0xaa))? as i8 as u32;
        cpu.edx = byte(mem, cpu.ecx.wrapping_add(BUILD_KINDS))?;
        let flag = cpu.eax & 1;
        logic8(cpu, flag);
        set_low(&mut cpu.eax, flag);
        mem.set_u8(sp(cpu, 0x0f), cpu.eax as u8)?;
        let target = at(mem, BUILD_CASES, cpu.edx.wrapping_mul(4))?;
        match target {
            0x1cf173 => return call(cpu, mem, 0x1d56a0, 0x1cf178),
            0x1cf17a => {
                cpu.edi = cpu.esi;
                return call(cpu, mem, 0x1d6b80, 0x1cf181);
            }
            0x1cf183 => return call(cpu, mem, 0x1d6ca0, 0x1cf188),
            0x1cf18a => {
                cpu.eax = at(mem, cpu.esi, 4)?;
                push(cpu, mem, 0)?;
                push(cpu, mem, 1)?;
                push(cpu, mem, 0)?;
                cpu.eax = logic(cpu, cpu.eax | 0x80);
                push(cpu, mem, cpu.esi)?;
                mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
                return call(cpu, mem, 0x1d5940, 0x1cf1a1);
            }
            0x1cf1a6 => {
                cpu.eax = cpu.esi;
                return call(cpu, mem, 0x1d56f0, 0x1cf1ad);
            }
            other => return Ok(TransferAbi::jump(other)),
        }
    }
    if pc == 0x1cf1a1 {
        mem.set_u8(cpu.esi.wrapping_add(0x1c), cpu.eax as u8)?;
    }
    if pc != 0x1cf1c4 {
        cpu.eax = cpu.ebx.wrapping_add(0x94);
        push(cpu, mem, 0)?;
        push(cpu, mem, cpu.eax)?;
        cpu.eax = at(mem, cpu.esi, 8)?;
        cpu.ebx = add(cpu, cpu.ebx, 0x88);
        return call(cpu, mem, 0x1c4b00, 0x1cf1c4);
    }
    cpu.edx = at(mem, cpu.esi, 4)?;
    let kind = byte(mem, sp(cpu, 0x0f))?;
    set_low(&mut cpu.ecx, kind);
    cpu.edx = logic(cpu, cpu.edx | 1);
    logic8(cpu, kind);
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
    cpu.eax = cpu.edx;
    cpu.eax = logic(
        cpu,
        if kind != 0 {
            cpu.eax | 0x20000
        } else {
            cpu.eax & 0xfffd_ffff
        },
    );
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// `0x1d7390`, `edi` the shape: a new swept shape of radius `[esp+4]`.
fn new_sweep_shape(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d7390 => {
            cpu.esp = sub(cpu, cpu.esp, 0x14);
            cpu.ecx = read(mem, ALLOCATOR)?;
            cpu.eax = read(mem, cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, 0x22)?;
            push(cpu, mem, 0x40)?;
            let target = at(mem, cpu.eax, 0x10)?;
            call(cpu, mem, target, 0x1d73a3)
        }
        0x1d73a3 => {
            cpu.ecx = read(mem, sp(cpu, 0x1c))?;
            push(cpu, mem, 0x4120_0000)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.eax;
            mem.write(cpu.eax.wrapping_add(4), 0x40u16.to_le_bytes())?;
            call(cpu, mem, 0x2dbfc0, 0x1d73bb)
        }
        0x1d73bb => {
            cpu.ecx = sp(cpu, 4);
            cpu.esi = cpu.eax;
            call(cpu, mem, 0x2dc030, 0x1d73c6)
        }
        0x1d73c6 => {
            load(cpu, mem, 0, sp(cpu, 0x20))?;
            cpu.edx = sp(cpu, 4);
            store(cpu, mem, 0, sp(cpu, 0x10))?;
            let scale = read(mem, SWEEP_SCALE)?;
            sse(cpu, 0x1d73d6, SseOp::MulSs, 0, scale.into())?;
            push(cpu, mem, cpu.edx)?;
            cpu.ecx = cpu.esi;
            mem.set_u32(sp(cpu, 0x10), cpu.edi)?;
            store(cpu, mem, 0, sp(cpu, 0x18))?;
            call(cpu, mem, 0x2dbcf0, 0x1d73f0)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x14);
            ret(cpu, mem, 8)
        }
    }
}

/// `0x1d8dd0`: return `[esp+4]` to the allocator by its own size.
fn deallocate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d8dd0 {
        cpu.eax = read(mem, sp(cpu, 4))?;
        cpu.ecx = read(mem, ALLOCATOR)?;
        cpu.edx = read(mem, cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = half(mem, cpu.eax.wrapping_add(4))?;
        push(cpu, mem, 0x26)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.eax)?;
        let target = at(mem, cpu.edx, 0x14)?;
        return call(cpu, mem, target, 0x1d8de8);
    }
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

// Phantoms.

/// One step of the copy from a 4x3 matrix at `eax` into four stack vectors.
#[derive(Clone, Copy)]
enum Op {
    /// `movss xmmN, [eax+offset]`.
    L(usize, u32),
    /// `movss [esp+offset], xmmN`.
    S(usize, u32),
}
use Op::{L, S};

fn moves(cpu: &mut CpuAbi, mem: &mut Guest, matrix: u32, ops: &[Op]) -> Result<(), GuestFault> {
    for &op in ops {
        match op {
            L(x, offset) => load(cpu, mem, x, matrix.wrapping_add(offset))?,
            S(x, offset) => store(cpu, mem, x, sp(cpu, offset))?,
        }
    }
    Ok(())
}

/// `0x1cfac0`, `eax` a matrix and `ecx` a component: move its shape phantom.
fn move_shape_phantom(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1cfac0 {
        frame(cpu, mem, 0x50)?;
        cpu.ecx = at(mem, cpu.ecx, 0x98)?;
        logic(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            #[rustfmt::skip]
            moves(cpu, mem, cpu.eax, &[
                L(1, 0x10), L(0, 4), S(1, 0x20), L(1, 0x14), S(1, 0x24), L(1, 0x18), S(1, 0x28),
                L(1, 0x1c), S(1, 0x30), L(1, 0x20), S(1, 0x34), L(1, 0x24), S(0, 0x10), L(0, 8),
                S(1, 0x38), L(1, 0x28), S(0, 0x14), L(0, 0x0c), S(1, 0), L(1, 0x2c), S(0, 0x18),
            ])?;
            cpu.xmm[0] = [0; 16];
            moves(cpu, mem, cpu.eax, &[S(1, 4), L(1, 0x30)])?;
            cpu.edx = sp(cpu, 0x10);
            #[rustfmt::skip]
            moves(cpu, mem, cpu.eax, &[
                S(0, 0x1c), S(0, 0x2c), S(0, 0x3c), S(1, 8), S(0, 0x0c),
            ])?;
            load_ps(cpu, mem, 0x1cfb79, 0, cpu.esp)?;
            push(cpu, mem, cpu.edx)?;
            store_ps(cpu, mem, 0x1cfb7e, 0, sp(cpu, 0x44))?;
            return call(cpu, mem, 0x3126f0, 0x1cfb88);
        }
    }
    unframe(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// `0x1cfb90`, `eax` a bounding box, `ecx` a matrix and `esi` a component:
/// move its box phantom to the box transformed by the matrix.
fn move_aabb_phantom(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1cfb90 => {
            frame(cpu, mem, 0x90)?;
            cpu.edx = at(mem, cpu.esi, 0x9c)?;
            logic(cpu, cpu.edx);
            if cpu.edx == 0 {
                unframe(cpu, mem)?;
                return ret(cpu, mem, 0);
            }
            box_query(cpu, mem)?;
            call(cpu, mem, 0x1ce210, 0x1cfcf7)
        }
        0x1cfcf7 => {
            cpu.esp = add(cpu, cpu.esp, 0x14);
            cpu.ecx = sp(cpu, 0x70);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = at(mem, cpu.esi, 0x9c)?;
            call(cpu, mem, 0x30b080, 0x1cfd0a)
        }
        _ => {
            unframe(cpu, mem)?;
            ret(cpu, mem, 0)
        }
    }
}

/// The box's center and half extents and the matrix's vectors, as
/// `0x1ce210`'s arguments.
fn box_query(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), Trap> {
    let (bounds, matrix) = (cpu.eax, cpu.ecx);
    let half_scale = read(mem, HALF)?;
    cpu.xmm[0] = u128::from(half_scale).to_le_bytes();
    // (axis low, high, sum's first operand, stack slots).
    let part = |cpu: &mut CpuAbi,
                mem: &mut Guest,
                x: usize,
                first: u32,
                second: u32,
                op: SseOp,
                pc: u32|
     -> Result<(), Trap> {
        load(cpu, mem, x, bounds.wrapping_add(first))?;
        let value = read(mem, bounds.wrapping_add(second))?;
        sse(cpu, pc, op, x, value.into())
    };
    let halve = |cpu: &mut CpuAbi, x: usize, pc: u32| -> Result<(), Trap> {
        let scale = u128::from_le_bytes(cpu.xmm[0]);
        sse(cpu, pc, SseOp::MulSs, x, scale)
    };
    part(cpu, mem, 1, 0, 4, SseOp::AddSs, 0x1cfbb6)?;
    part(cpu, mem, 2, 4, 0, SseOp::SubSs, 0x1cfbc0)?;
    halve(cpu, 1, 0x1cfbc4)?;
    halve(cpu, 2, 0x1cfbc8)?;
    store(cpu, mem, 1, sp(cpu, 0x20))?;
    part(cpu, mem, 1, 8, 0x0c, SseOp::AddSs, 0x1cfbd7)?;
    halve(cpu, 1, 0x1cfbdc)?;
    store(cpu, mem, 2, sp(cpu, 0))?;
    part(cpu, mem, 2, 0x0c, 8, SseOp::SubSs, 0x1cfbea)?;
    halve(cpu, 2, 0x1cfbef)?;
    store(cpu, mem, 1, sp(cpu, 0x24))?;
    part(cpu, mem, 1, 0x14, 0x10, SseOp::AddSs, 0x1cfbfe)?;
    halve(cpu, 1, 0x1cfc03)?;
    store(cpu, mem, 2, sp(cpu, 4))?;
    part(cpu, mem, 2, 0x14, 0x10, SseOp::SubSs, 0x1cfc12)?;
    halve(cpu, 2, 0x1cfc17)?;
    copy_floats(
        cpu,
        mem,
        matrix,
        cpu.esp,
        &[
            (4, 0x30),
            (8, 0x34),
            (0x0c, 0x38),
            (0x10, 0x40),
            (0x14, 0x44),
            (0x18, 0x48),
            (0x1c, 0x50),
            (0x20, 0x54),
            (0x24, 0x58),
            (0x28, 0x10),
        ],
    )?;
    load(cpu, mem, 0, matrix.wrapping_add(0x2c))?;
    cpu.eax = sp(cpu, 0x70);
    push(cpu, mem, cpu.eax)?;
    store(cpu, mem, 0, sp(cpu, 0x18))?;
    load(cpu, mem, 0, matrix.wrapping_add(0x30))?;
    push(cpu, mem, 0)?;
    cpu.ecx = sp(cpu, 0x28);
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = sp(cpu, 0x0c);
    store(cpu, mem, 1, sp(cpu, 0x34))?;
    cpu.xmm[1] = [0; 16];
    push(cpu, mem, cpu.edx)?;
    cpu.eax = sp(cpu, 0x40);
    store(cpu, mem, 0, sp(cpu, 0x28))?;
    store(cpu, mem, 1, sp(cpu, 0x2c))?;
    load_ps(cpu, mem, 0x1cfcc3, 0, sp(cpu, 0x20))?;
    push(cpu, mem, cpu.eax)?;
    store(cpu, mem, 1, sp(cpu, 0x40))?;
    store(cpu, mem, 2, sp(cpu, 0x1c))?;
    for offset in [0x20, 0x50, 0x60, 0x70] {
        store(cpu, mem, 1, sp(cpu, offset))?;
    }
    store_ps(cpu, mem, 0x1cfced, 0, sp(cpu, 0x74))
}

/// The points `0x1cff80` reads for each constraint type.
fn pivots(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // (case, resume after reading, reader, resume after the query, query).
    const CASES: [(u32, u32, u32, u32, u32); 4] = [
        (0x1cffa0, 0x1cffac, 0x312920, 0x1cffb8, 0x312ab0),
        (0x1cffba, 0x1cffc6, 0x313320, 0x1cffd2, 0x3134a0),
        (0x1cffd4, 0x1cffe0, 0x313b30, 0x1cffec, 0x313c50),
        (0x1cffee, 0x1cfffa, 0x3140c0, 0x1d0006, 0x3141c0),
    ];
    if pc == 0x1cff80 {
        frame(cpu, mem, 0x9c)?;
        cpu.ecx = sx16(mem, cpu.eax)?;
        cmp(cpu, cpu.ecx, 4);
        push(cpu, mem, cpu.ebx)?;
        if cpu.ecx <= 4 {
            let target = at(mem, PIVOT_CASES, cpu.ecx.wrapping_mul(4))?;
            if target != 0x1d0039 {
                let Some(&(_, resume, reader, ..)) = CASES.iter().find(|c| c.0 == target) else {
                    return Ok(TransferAbi::jump(target));
                };
                cpu.ebx = at(mem, cpu.eax, 8)?;
                cpu.ecx = sp(cpu, 0x10);
                return call(cpu, mem, reader, resume);
            }
        }
    } else if let Some(&(case, _, _, resume, query)) = CASES.iter().find(|c| c.1 == pc) {
        let pointer = sp(cpu, 0x10);
        match case {
            0x1cffba => cpu.ecx = pointer,
            0x1cffd4 => cpu.edx = pointer,
            _ => cpu.eax = pointer,
        }
        push(cpu, mem, pointer)?;
        cpu.ecx = cpu.ebx;
        return call(cpu, mem, query, resume);
    } else {
        for (x, offset) in [(0, 0x20), (1, 0x24), (2, 0x28)] {
            load(cpu, mem, x, sp(cpu, offset))?;
        }
        for base in [cpu.edi, cpu.esi] {
            for x in 0..3 {
                store(cpu, mem, x, base.wrapping_add(4 * x as u32))?;
            }
        }
        cpu.ebx = pop(cpu, mem)?;
        unframe(cpu, mem)?;
        return ret(cpu, mem, 0);
    }
    // Any other type: both points are the zero vector.
    cpu.eax = read(mem, ZERO_PIVOT)?;
    cpu.ecx = cpu.eax;
    cpu.edx = read(mem, cpu.ecx)?;
    mem.set_u32(cpu.edi, cpu.edx)?;
    cpu.edx = at(mem, cpu.ecx, 4)?;
    mem.set_u32(cpu.edi.wrapping_add(4), cpu.edx)?;
    cpu.ecx = at(mem, cpu.ecx, 8)?;
    mem.set_u32(cpu.edi.wrapping_add(8), cpu.ecx)?;
    cpu.edx = read(mem, cpu.eax)?;
    mem.set_u32(cpu.esi, cpu.edx)?;
    cpu.ecx = at(mem, cpu.eax, 4)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.ecx)?;
    cpu.edx = at(mem, cpu.eax, 8)?;
    mem.set_u32(cpu.esi.wrapping_add(8), cpu.edx)?;
    cpu.ebx = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 0)
}

// Rigid body queries.

/// `0x1d0870`, `ecx` a component, `eax` a body and `edi` the result: its
/// position.
fn body_position(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d0870 {
        cpu.edx = at(mem, cpu.ecx, 4)?;
        cpu.edx = shr(cpu, cpu.edx, 6);
        cpu.esp = sub(cpu, cpu.esp, 0x34);
        logic8(cpu, cpu.edx & 1);
        if cpu.edx & 1 != 0 {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = sp(cpu, 4);
            return call(cpu, mem, 0x1d08e0, 0x1d0888);
        }
        cpu.ecx = at(mem, cpu.ecx, 0x70)?;
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = shl(cpu, cpu.eax, 5);
        cpu.edx = at(mem, cpu.eax.wrapping_add(cpu.ecx), 0x40)?;
        cpu.eax = at(mem, cpu.edx, 0x3c)?;
        load(cpu, mem, 0, cpu.eax.wrapping_add(0xb8))?;
        load(cpu, mem, 1, cpu.eax.wrapping_add(0xb4))?;
        cpu.eax = add(cpu, cpu.eax, 0xb0);
        cpu.eax = read(mem, cpu.eax)?;
        mem.set_u32(cpu.edi, cpu.eax)?;
        store(cpu, mem, 1, cpu.edi.wrapping_add(4))?;
        store(cpu, mem, 0, cpu.edi.wrapping_add(8))?;
    } else {
        cpu.eax = read(mem, sp(cpu, 0x2c))?;
        cpu.ecx = read(mem, sp(cpu, 0x30))?;
        cpu.edx = read(mem, sp(cpu, 0x34))?;
        mem.set_u32(cpu.edi, cpu.eax)?;
        mem.set_u32(cpu.edi.wrapping_add(4), cpu.ecx)?;
        mem.set_u32(cpu.edi.wrapping_add(8), cpu.edx)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.esp = add(cpu, cpu.esp, 0x34);
    ret(cpu, mem, 0)
}

/// `0x1d08e0`, `ecx` a component, `eax` a body and `esi` the result: its
/// transform, as a scale and a 4x3 matrix.
fn body_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d08e0 {
        frame(cpu, mem, 0x40)?;
        cpu.edx = at(mem, cpu.ecx, 0x70)?;
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = shl(cpu, cpu.eax, 5);
        cpu.eax = at(mem, cpu.eax.wrapping_add(cpu.edx), 0x40)?;
        cpu.eax = at(mem, cpu.eax, 0x3c)?;
        load_ps(cpu, mem, 0x1d08f9, 0, cpu.eax.wrapping_add(0x80))?;
        cpu.edx = at(mem, cpu.ecx, 4)?;
        cpu.eax = add(cpu, cpu.eax, 0x80);
        store_ps(cpu, mem, 0x1d0908, 0, cpu.esp)?;
        load_ps(cpu, mem, 0x1d090c, 0, cpu.eax.wrapping_add(0x10))?;
        store_ps(cpu, mem, 0x1d0910, 0, sp(cpu, 0x10))?;
        load_ps(cpu, mem, 0x1d0915, 0, cpu.eax.wrapping_add(0x20))?;
        cpu.edx = shr(cpu, cpu.edx, 6);
        logic8(cpu, cpu.edx & 1);
        store_ps(cpu, mem, 0x1d091f, 0, sp(cpu, 0x20))?;
        load_ps(cpu, mem, 0x1d0924, 0, cpu.eax.wrapping_add(0x30))?;
        store_ps(cpu, mem, 0x1d0928, 0, sp(cpu, 0x30))?;
        if cpu.edx & 1 != 0 {
            cpu.ecx = add(cpu, cpu.ecx, 0x30);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = sp(cpu, 4);
            return call(cpu, mem, 0x2da5d0, 0x1d093c);
        }
    }
    load(cpu, mem, 0, ONE)?;
    store(cpu, mem, 0, cpu.esi)?;
    copy_floats(
        cpu,
        mem,
        cpu.esp,
        cpu.esi,
        &[
            (0, 4),
            (4, 8),
            (8, 0x0c),
            (0x10, 0x10),
            (0x14, 0x14),
            (0x18, 0x18),
            (0x20, 0x1c),
            (0x24, 0x20),
            (0x28, 0x24),
            (0x30, 0x28),
            (0x34, 0x2c),
            (0x38, 0x30),
        ],
    )?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// `edx` a component, `eax` a body and `ecx` the result: the velocity at
/// `offset` of its motion, or zero for a fixed body.
fn velocity(cpu: &mut CpuAbi, mem: &mut Guest, offset: u32) -> Step {
    cpu.edx = at(mem, cpu.edx, 0x70)?;
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.eax = at(mem, cpu.eax.wrapping_add(cpu.edx), 0x40)?;
    let fixed = byte(mem, cpu.eax.wrapping_add(0x40))?;
    set_low(&mut cpu.edx, fixed);
    logic8(cpu, fixed);
    if fixed == 0 {
        cpu.eax = at(mem, cpu.eax, 0x3c)?;
        load(cpu, mem, 0, cpu.eax.wrapping_add(offset + 8))?;
        load(cpu, mem, 1, cpu.eax.wrapping_add(offset + 4))?;
        cpu.eax = add(cpu, cpu.eax, offset);
        cpu.eax = read(mem, cpu.eax)?;
        mem.set_u32(cpu.ecx, cpu.eax)?;
        store(cpu, mem, 1, cpu.ecx.wrapping_add(4))?;
        store(cpu, mem, 0, cpu.ecx.wrapping_add(8))?;
    } else {
        cpu.edx = read(mem, ZERO_VECTOR)?;
        cpu.eax = read(mem, cpu.edx)?;
        mem.set_u32(cpu.ecx, cpu.eax)?;
        cpu.eax = at(mem, cpu.edx, 4)?;
        mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
        cpu.edx = at(mem, cpu.edx, 8)?;
        mem.set_u32(cpu.ecx.wrapping_add(8), cpu.edx)?;
    }
    ret(cpu, mem, 0)
}

fn linear_velocity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    velocity(cpu, mem, 0x40)
}

fn angular_velocity(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    velocity(cpu, mem, 0x50)
}

/// `0x1d0a20`, `ecx` a point and `esi` the result: a body's velocity there.
fn point_velocity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d0a20 {
        frame(cpu, mem, 0x2c)?;
        cpu.edx = at(mem, cpu.ebp, 8)?;
        cpu.edx = at(mem, cpu.edx, 0x70)?;
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = shl(cpu, cpu.eax, 5);
        cpu.eax = cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x40);
        cpu.edx = read(mem, cpu.eax)?;
        push(cpu, mem, cpu.ebx)?;
        let fixed = byte(mem, cpu.edx.wrapping_add(0x40))?;
        set_low(&mut cpu.ebx, fixed);
        logic8(cpu, fixed);
        if fixed != 0 {
            cpu.ecx = read(mem, ZERO_VECTOR)?;
            cpu.edx = read(mem, cpu.ecx)?;
            mem.set_u32(cpu.esi, cpu.edx)?;
            cpu.eax = at(mem, cpu.ecx, 4)?;
            mem.set_u32(cpu.esi.wrapping_add(4), cpu.eax)?;
            cpu.ecx = at(mem, cpu.ecx, 8)?;
            mem.set_u32(cpu.esi.wrapping_add(8), cpu.ecx)?;
        } else {
            copy_floats(
                cpu,
                mem,
                cpu.ecx,
                cpu.esp,
                &[(0, 0x10), (4, 0x14), (8, 0x18)],
            )?;
            cpu.xmm[0] = [0; 16];
            cpu.eax = cpu.edx;
            store(cpu, mem, 0, sp(cpu, 0x1c))?;
            cpu.ecx = at(mem, cpu.eax, 0x3c)?;
            cpu.edx = read(mem, cpu.ecx)?;
            cpu.eax = sp(cpu, 0x20);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = sp(cpu, 0x14);
            push(cpu, mem, cpu.eax)?;
            let target = at(mem, cpu.edx, 0x58)?;
            return call(cpu, mem, target, 0x1d0a80);
        }
    } else {
        copy_floats(
            cpu,
            mem,
            cpu.esp,
            cpu.esi,
            &[(0x20, 0), (0x24, 4), (0x28, 8)],
        )?;
    }
    cpu.ebx = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// `0x1d0b20`, `ecx` a component, `eax` a body and `esi` the result: its
/// inertia tensor's 3x3.
fn inertia_tensor(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d0b20 {
        frame(cpu, mem, 0x30)?;
        cpu.edx = at(mem, cpu.ecx, 0x70)?;
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = shl(cpu, cpu.eax, 5);
        cpu.eax = at(mem, cpu.eax.wrapping_add(cpu.edx), 0x40)?;
        cpu.ecx = at(mem, cpu.eax, 0x3c)?;
        cpu.edx = read(mem, cpu.ecx)?;
        cpu.eax = cpu.esp;
        push(cpu, mem, cpu.eax)?;
        let target = at(mem, cpu.edx, 0x24)?;
        return call(cpu, mem, target, 0x1d0b42);
    }
    copy_floats(
        cpu,
        mem,
        cpu.esp,
        cpu.esi,
        &[
            (0, 0),
            (4, 4),
            (8, 8),
            (0x10, 0x0c),
            (0x14, 0x10),
            (0x18, 0x14),
            (0x20, 0x18),
            (0x24, 0x1c),
            (0x28, 0x20),
        ],
    )?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// `0x1d0bb0`, `ecx` a component and `eax` a body: its mass in `xmm0`, zero
/// when fixed.
fn body_mass(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = at(mem, cpu.ecx, 0x70)?;
    cpu.xmm[3] = [0; 16];
    load(cpu, mem, 0, ONE)?;
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.eax = at(mem, cpu.eax.wrapping_add(cpu.edx), 0x40)?;
    cpu.ecx = at(mem, cpu.eax, 0x3c)?;
    load(cpu, mem, 2, cpu.ecx.wrapping_add(0x2c))?;
    compare(cpu, 0x1d0bd0, SseOp::Ucomiss, 2, low(cpu, 3))?;
    if equal(cpu) {
        return ret(cpu, mem, 0);
    }
    cpu.xmm[1] = cpu.xmm[0];
    sse(cpu, 0x1d0bdc, SseOp::DivSs, 1, low(cpu, 2).into())?;
    compare(cpu, 0x1d0be0, SseOp::Comiss, 0, low(cpu, 1))?;
    if cpu.eflags & 0x41 == 0 {
        return ret(cpu, mem, 0);
    }
    cpu.xmm[1] = cpu.xmm[2];
    compare(cpu, 0x1d0be8, SseOp::Ucomiss, 1, low(cpu, 3))?;
    if equal(cpu) {
        cpu.xmm[0] = cpu.xmm[3];
    } else {
        sse(cpu, 0x1d0bf5, SseOp::DivSs, 0, low(cpu, 1).into())?;
    }
    ret(cpu, mem, 0)
}

// Rigid body motion.

/// `0x1d0c20`, `eax` a matrix: set a body's transform from it.
fn set_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d0c20 {
        frame(cpu, mem, 0x5c)?;
        push(cpu, mem, cpu.ebx)?;
        matrix_vectors(cpu, mem)?;
        cpu.xmm[0] = [0; 16];
        moves(cpu, mem, cpu.eax, &[S(1, 0x14), L(1, 0x30)])?;
        cpu.ebx = at(mem, cpu.ebp, 8)?;
        #[rustfmt::skip]
        moves(cpu, mem, cpu.eax, &[
            S(0, 0x2c), S(0, 0x3c), S(0, 0x4c), S(1, 0x18), S(0, 0x1c),
        ])?;
        load_ps(cpu, mem, 0x1d0ccc, 0, sp(cpu, 0x10))?;
        cpu.eax = sp(cpu, 0x20);
        store_ps(cpu, mem, 0x1d0cd5, 0, sp(cpu, 0x50))?;
        return call(cpu, mem, 0x1d0cf0, 0x1d0cdf);
    }
    cpu.ebx = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// The matrix's first three vectors and its position's first two words, as
/// `0x1d0c20` copies them.
#[rustfmt::skip]
fn matrix_vectors(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    moves(cpu, mem, cpu.eax, &[
        L(1, 0x10), L(0, 4), S(1, 0x30), L(1, 0x14), S(1, 0x34), L(1, 0x18), S(1, 0x38),
        L(1, 0x1c), S(1, 0x40), L(1, 0x20), S(1, 0x44), L(1, 0x24), S(0, 0x20), L(0, 8),
        S(1, 0x48), L(1, 0x28), S(0, 0x24), L(0, 0x0c), S(1, 0x10), L(1, 0x2c), S(0, 0x28),
    ])
}

/// `0x30bc60` after `0x30bc40` in `obj`'s world, unless it is not needed.
fn wake(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    obj: u32,
    resume: u32,
) -> Result<Option<TransferAbi>, Trap> {
    let locked = byte(mem, cpu.eax)?;
    sub_flags(cpu, locked, 0, 8);
    if locked != 0 {
        return Ok(None);
    }
    cpu.eax = at(mem, obj, 0x44)?;
    logic(cpu, cpu.eax);
    if cpu.eax == 0 {
        return Ok(None);
    }
    cpu.ecx = obj;
    call(cpu, mem, 0x30bc60, resume).map(Some)
}

/// `0x1d0cf0`, `eax` four vectors, `ebx` a component and `ecx` a body: move
/// the body there, in the component's local space when it has one.
fn apply_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut pc = pc;
    if pc == 0x1d0cf0 {
        frame(cpu, mem, 0x88)?;
        for (from, to, loaded, stored) in [
            (0, 8, 0x1d0cfc, 0x1d0cff),
            (0x10, 0x18, 0x1d0d04, 0x1d0d08),
            (0x20, 0x28, 0x1d0d0d, 0x1d0d11),
        ] {
            load_ps(cpu, mem, loaded, 0, cpu.eax.wrapping_add(from))?;
            store_ps(cpu, mem, stored, 0, sp(cpu, to))?;
        }
        load_ps(cpu, mem, 0x1d0d16, 0, cpu.eax.wrapping_add(0x30))?;
        cpu.eax = at(mem, cpu.ebx, 4)?;
        push(cpu, mem, cpu.esi)?;
        cpu.eax = shr(cpu, cpu.eax, 6);
        logic8(cpu, cpu.eax & 1);
        push(cpu, mem, cpu.edi)?;
        cpu.esi = cpu.ecx;
        store_ps(cpu, mem, 0x1d0d26, 0, sp(cpu, 0x40))?;
        if cpu.eax & 1 != 0 {
            cpu.ecx = cpu.ebx.wrapping_add(0x30);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = sp(cpu, 0x54);
            return call(cpu, mem, 0x2da3f0, 0x1d0d3a);
        }
        pc = 0x1d0d48;
    }
    match pc {
        0x1d0d3a => {
            cpu.edx = sp(cpu, 0x50);
            push(cpu, mem, cpu.edx)?;
            cpu.ecx = sp(cpu, 0x14);
            return call(cpu, mem, 0x2da5d0, 0x1d0d48);
        }
        0x1d0d48 => {
            cpu.eax = at(mem, cpu.ebx, 0x70)?;
            cpu.esi = cpu.esi.wrapping_mul(3);
            cpu.esi = shl(cpu, cpu.esi, 5);
            cpu.edi = at(mem, cpu.eax.wrapping_add(cpu.esi), 0x40)?;
            let fixed = byte(mem, cpu.edi.wrapping_add(0x40))?;
            set_low(&mut cpu.eax, fixed);
            logic8(cpu, fixed);
            if fixed != 0 {
                cpu.ecx = at(mem, cpu.ebx, 4)?;
                cpu.ecx = shr(cpu, cpu.ecx, 5);
                logic8(cpu, cpu.ecx & 1);
                if cpu.ecx & 1 != 0 {
                    cpu.ecx = cpu.ebx;
                    return call(cpu, mem, 0x1d1260, 0x1d0d6e);
                }
            }
            cpu.ecx = sp(cpu, 0x0f);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.edi;
            return call(cpu, mem, 0x30bc40, 0x1d0d98);
        }
        // A fixed body in the world is removed, moved and added again.
        0x1d0d6e => {
            cpu.eax = at(mem, cpu.ebx, 0x70)?;
            cpu.esi = at(mem, cpu.eax.wrapping_add(cpu.esi), 0x40)?;
            cpu.edx = sp(cpu, 0x10);
            push(cpu, mem, cpu.edx)?;
            return call(cpu, mem, 0x1d8e80, 0x1d0d7f);
        }
        0x1d0d7f => {
            cpu.ecx = cpu.ebx;
            return call(cpu, mem, 0x1d1540, 0x1d0d86);
        }
        0x1d0d98 => {
            if let Some(transfer) = wake(cpu, mem, cpu.edi, 0x1d0dab)? {
                return Ok(transfer);
            }
        }
        _ => {}
    }
    if pc == 0x1d0d98 || pc == 0x1d0dab {
        let fixed = byte(mem, cpu.edi.wrapping_add(0x40))?;
        set_low(&mut cpu.eax, fixed);
        logic8(cpu, fixed);
        let mut set = fixed == 0;
        if fixed != 0 {
            cpu.eax = at(mem, cpu.edi, 8)?;
            logic(cpu, cpu.eax);
            set = cpu.eax == 0;
        }
        if set {
            cpu.ecx = at(mem, cpu.edi, 0x3c)?;
            cpu.edx = read(mem, cpu.ecx)?;
            cpu.eax = sp(cpu, 0x10);
            push(cpu, mem, cpu.eax)?;
            let target = at(mem, cpu.edx, 0x4c)?;
            return call(cpu, mem, target, 0x1d0dc6);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// Call the motion's virtual at `slot` with the vector at `[esp+10h]`.
fn set_motion(cpu: &mut CpuAbi, mem: &mut Guest, obj: u32, slot: u32, resume: u32) -> Step {
    cpu.ecx = at(mem, obj, 0x3c)?;
    cpu.edx = read(mem, cpu.ecx)?;
    cpu.eax = sp(cpu, 0x10);
    push(cpu, mem, cpu.eax)?;
    let target = at(mem, cpu.edx, slot)?;
    call(cpu, mem, target, resume)
}

/// `0x1d0dd0`, `eax` a velocity, `ecx` a body and `[esp+4]` a component.
fn set_linear_velocity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d0dd0 => {
            frame(cpu, mem, 0x1c)?;
            cpu.edx = at(mem, cpu.ebp, 8)?;
            cpu.edx = at(mem, cpu.edx, 0x70)?;
            cpu.ecx = cpu.ecx.wrapping_mul(3);
            cpu.ecx = shl(cpu, cpu.ecx, 5);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = at(mem, cpu.ecx.wrapping_add(cpu.edx), 0x40)?;
            let fixed = byte(mem, cpu.esi.wrapping_add(0x40))?;
            set_low(&mut cpu.ecx, fixed);
            logic8(cpu, fixed);
            if fixed == 0 {
                copy_floats(cpu, mem, cpu.eax, cpu.esp, &[(0, 0x10), (4, 0x14)])?;
                load(cpu, mem, 0, cpu.eax.wrapping_add(8))?;
                cpu.eax = sp(cpu, 0x0f);
                store(cpu, mem, 0, sp(cpu, 0x18))?;
                cpu.xmm[0] = [0; 16];
                push(cpu, mem, cpu.eax)?;
                cpu.ecx = cpu.esi;
                store(cpu, mem, 0, sp(cpu, 0x20))?;
                return call(cpu, mem, 0x30bc40, 0x1d0e26);
            }
        }
        0x1d0e26 => {
            if let Some(transfer) = wake(cpu, mem, cpu.esi, 0x1d0e39)? {
                return Ok(transfer);
            }
            return set_motion(cpu, mem, cpu.esi, 0x50, 0x1d0e46);
        }
        0x1d0e39 => return set_motion(cpu, mem, cpu.esi, 0x50, 0x1d0e46),
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// `0x1d0e50`, `ecx` a velocity, `eax` a body and `[esp+4]` a component.
fn set_angular_velocity(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d0e50 => {
            frame(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = at(mem, cpu.ebp, 8)?;
            cpu.edx = at(mem, cpu.esi, 4)?;
            cpu.edx = shr(cpu, cpu.edx, 1);
            logic8(cpu, cpu.edx & 1);
            if cpu.edx & 1 == 0 {
                cpu.edx = at(mem, cpu.esi, 0x70)?;
                cpu.eax = cpu.eax.wrapping_mul(3);
                cpu.eax = shl(cpu, cpu.eax, 5);
                cpu.eax = cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x40);
                cpu.edx = read(mem, cpu.eax)?;
                let fixed = byte(mem, cpu.edx.wrapping_add(0x40))?;
                set_low(&mut cpu.edx, fixed);
                logic8(cpu, fixed);
                if fixed == 0 {
                    copy_floats(
                        cpu,
                        mem,
                        cpu.ecx,
                        cpu.esp,
                        &[(0, 0x10), (4, 0x14), (8, 0x18)],
                    )?;
                    cpu.xmm[0] = [0; 16];
                    store(cpu, mem, 0, sp(cpu, 0x1c))?;
                    cpu.esi = read(mem, cpu.eax)?;
                    cpu.eax = sp(cpu, 0x0f);
                    push(cpu, mem, cpu.eax)?;
                    cpu.ecx = cpu.esi;
                    return call(cpu, mem, 0x30bc40, 0x1d0eb4);
                }
            }
        }
        0x1d0eb4 => {
            if let Some(transfer) = wake(cpu, mem, cpu.esi, 0x1d0ec7)? {
                return Ok(transfer);
            }
            return set_motion(cpu, mem, cpu.esi, 0x54, 0x1d0ed4);
        }
        0x1d0ec7 => return set_motion(cpu, mem, cpu.esi, 0x54, 0x1d0ed4),
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// `0x1d0ee0`, `eax` a matrix, `esi` a component and `edi` a body: drive the
/// body to the matrix over one tick.
fn hard_keyframe(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut pc = pc;
    if pc == 0x1d0ee0 {
        frame(cpu, mem, 0xa0)?;
        load(cpu, mem, 1, cpu.eax.wrapping_add(0x10))?;
        cpu.ecx = read(mem, CLOCK)?;
        cpu.edx = sx16(mem, cpu.ecx.wrapping_add(2))?;
        #[rustfmt::skip]
        moves(cpu, mem, cpu.eax, &[
            S(1, 0x30), L(1, 0x14), S(1, 0x34), L(1, 0x18), S(1, 0x38), L(1, 0x1c), S(1, 0x40),
            L(1, 0x20), S(1, 0x44), L(1, 0x24),
        ])?;
        sse(cpu, 0x1d0f32, SseOp::Cvtsi2ss, 0, cpu.edx.into())?;
        #[rustfmt::skip]
        moves(cpu, mem, cpu.eax, &[
            S(0, 0x0c), L(0, 4), S(1, 0x48), L(1, 0x28), S(0, 0x20), L(0, 8), S(1, 0x10),
            L(1, 0x2c), S(0, 0x24), L(0, 0x0c), S(1, 0x14), L(1, 0x30),
        ])?;
        cpu.eax = at(mem, cpu.esi, 4)?;
        store(cpu, mem, 0, sp(cpu, 0x28))?;
        cpu.xmm[0] = [0; 16];
        cpu.eax = shr(cpu, cpu.eax, 6);
        logic8(cpu, cpu.eax & 1);
        #[rustfmt::skip]
        moves(cpu, mem, cpu.eax, &[
            S(0, 0x2c), S(0, 0x3c), S(0, 0x4c), S(1, 0x18), S(0, 0x1c),
        ])?;
        load_ps(cpu, mem, 0x1d0fa7, 0, sp(cpu, 0x10))?;
        store_ps(cpu, mem, 0x1d0fac, 0, sp(cpu, 0x50))?;
        if cpu.eax & 1 != 0 {
            cpu.ecx = cpu.esi.wrapping_add(0x30);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = sp(cpu, 0x64);
            return call(cpu, mem, 0x2da3f0, 0x1d0fc0);
        }
        pc = 0x1d0fce;
    }
    match pc {
        0x1d0fc0 => {
            cpu.edx = sp(cpu, 0x60);
            push(cpu, mem, cpu.edx)?;
            cpu.ecx = sp(cpu, 0x24);
            call(cpu, mem, 0x2da5d0, 0x1d0fce)
        }
        0x1d0fce => {
            cpu.eax = sp(cpu, 0x20);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = sp(cpu, 0x14);
            call(cpu, mem, 0x2da2d0, 0x1d0fdc)
        }
        0x1d0fdc => {
            cpu.edx = at(mem, cpu.esi, 0x70)?;
            cpu.ecx = cpu.edi.wrapping_mul(3);
            cpu.ecx = shl(cpu, cpu.ecx, 5);
            cpu.eax = at(mem, cpu.ecx.wrapping_add(cpu.edx), 0x40)?;
            cpu.ecx = read(mem, sp(cpu, 0x0c))?;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = sp(cpu, 0x18);
            push(cpu, mem, cpu.edx)?;
            cpu.eax = sp(cpu, 0x5c);
            push(cpu, mem, cpu.eax)?;
            call(cpu, mem, 0x2db880, 0x1d0ffe)
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0x10);
            unframe(cpu, mem)?;
            ret(cpu, mem, 0)
        }
    }
}

/// `0x1d1010`, `esi` a component, `ecx` a body and `edx` an acceleration:
/// add it to the body's linear velocity.
fn accelerate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d1010 {
        cpu.esp = sub(cpu, cpu.esp, 0x0c);
        push(cpu, mem, cpu.ebx)?;
        cpu.eax = cpu.ecx.wrapping_mul(3);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = at(mem, cpu.esi, 0x70)?;
        cpu.eax = shl(cpu, cpu.eax, 5);
        cpu.eax = at(mem, cpu.eax.wrapping_add(cpu.edi), 0x40)?;
        let fixed = byte(mem, cpu.eax.wrapping_add(0x40))?;
        set_low(&mut cpu.ebx, fixed);
        logic8(cpu, fixed);
        if fixed == 0 {
            cpu.eax = at(mem, cpu.eax, 0x3c)?;
            load(cpu, mem, 2, cpu.eax.wrapping_add(0x40))?;
            load(cpu, mem, 1, cpu.eax.wrapping_add(0x44))?;
            load(cpu, mem, 0, cpu.eax.wrapping_add(0x48))?;
            cpu.eax = add(cpu, cpu.eax, 0x40);
        } else {
            cpu.eax = read(mem, ZERO_VECTOR)?;
            cpu.edi = read(mem, cpu.eax)?;
            mem.set_u32(sp(cpu, 8), cpu.edi)?;
            cpu.edi = at(mem, cpu.eax, 4)?;
            cpu.eax = at(mem, cpu.eax, 8)?;
            load(cpu, mem, 2, sp(cpu, 8))?;
            mem.set_u32(sp(cpu, 0x0c), cpu.edi)?;
            load(cpu, mem, 1, sp(cpu, 0x0c))?;
            mem.set_u32(sp(cpu, 0x10), cpu.eax)?;
            load(cpu, mem, 0, sp(cpu, 0x10))?;
        }
        for (x, from, offset, pc) in [
            (3, 2, 0, 0x1d106f),
            (2, 1, 4, 0x1d1078),
            (1, 0, 8, 0x1d1081),
        ] {
            load(cpu, mem, x, cpu.edx.wrapping_add(offset))?;
            sse(cpu, pc, SseOp::AddSs, x, low(cpu, from).into())?;
        }
        push(cpu, mem, cpu.esi)?;
        cpu.eax = sp(cpu, 0x0c);
        for (x, offset) in [(3, 0x0c), (2, 0x10), (1, 0x14)] {
            store(cpu, mem, x, sp(cpu, offset))?;
        }
        return call(cpu, mem, 0x1d0dd0, 0x1d10a1);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x0c);
    ret(cpu, mem, 0)
}

/// `xmm0` = the motion's mass from its inverse at `motion+2Ch`, zero when
/// that is zero.
fn mass(cpu: &mut CpuAbi, mem: &mut Guest, motion: u32, pc: u32) -> Result<(), Trap> {
    load(cpu, mem, 1, motion.wrapping_add(0x2c))?;
    compare(cpu, pc, SseOp::Ucomiss, 1, low(cpu, 0))?;
    if !equal(cpu) {
        load(cpu, mem, 0, ONE)?;
        sse(cpu, pc + 0x11, SseOp::DivSs, 0, low(cpu, 1).into())?;
    }
    Ok(())
}

/// `movaps xmm1; movaps xmm2,xmm0; shufps xmm2,xmm0,0`: the vector to scale
/// in `xmm1` and the mass across `xmm2`.
fn broadcast(cpu: &mut CpuAbi, mem: &Guest, pc: u32, vector: u32) -> Result<(), Trap> {
    load_ps(cpu, mem, pc, 1, vector)?;
    let lane: [u8; 4] = low(cpu, 0).to_le_bytes();
    cpu.xmm[2] = std::array::from_fn(|i| lane[i % 4]);
    Ok(())
}

fn scale(cpu: &mut CpuAbi, pc: u32) -> Result<(), Trap> {
    let vector = u128::from_le_bytes(cpu.xmm[1]);
    sse(cpu, pc, SseOp::MulPs, 2, vector)
}

/// `0x1d10b0`, `eax` an angular impulse per mass, `edx` a component and `ecx`
/// a body.
fn accelerate_angular(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d10b0 => {
            frame(cpu, mem, 0x1c)?;
            load(cpu, mem, 0, cpu.eax)?;
            cpu.edx = at(mem, cpu.edx, 0x70)?;
            cpu.ecx = cpu.ecx.wrapping_mul(3);
            cpu.ecx = shl(cpu, cpu.ecx, 5);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = at(mem, cpu.ecx.wrapping_add(cpu.edx), 0x40)?;
            store(cpu, mem, 0, sp(cpu, 0x10))?;
            copy_floats(cpu, mem, cpu.eax, cpu.esp, &[(4, 0x14), (8, 0x18)])?;
            cpu.xmm[0] = [0; 16];
            store(cpu, mem, 0, sp(cpu, 0x1c))?;
            cpu.eax = at(mem, cpu.esi, 0x3c)?;
            mass(cpu, mem, cpu.eax, 0x1d10f8)?;
            cpu.ecx = sp(cpu, 0x0f);
            broadcast(cpu, mem, 0x1d110d, sp(cpu, 0x10))?;
            push(cpu, mem, cpu.ecx)?;
            scale(cpu, 0x1d111e)?;
            cpu.ecx = cpu.esi;
            store_ps(cpu, mem, 0x1d1123, 2, sp(cpu, 0x14))?;
            return call(cpu, mem, 0x30bc40, 0x1d112d);
        }
        0x1d112d => {
            if let Some(transfer) = wake(cpu, mem, cpu.esi, 0x1d1140)? {
                return Ok(transfer);
            }
            return set_motion(cpu, mem, cpu.esi, 0x70, 0x1d114d);
        }
        0x1d1140 => return set_motion(cpu, mem, cpu.esi, 0x70, 0x1d114d),
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// `0x1d1160`, `ecx` a component, `edi` a body, `edx` an acceleration and
/// `eax` the point it acts at.
fn accelerate_at_point(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d1160 {
        frame(cpu, mem, 0x2c)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.ecx = at(mem, cpu.esi, 4)?;
        cpu.ecx = shr(cpu, cpu.ecx, 1);
        logic8(cpu, cpu.ecx & 1);
        if cpu.ecx & 1 != 0 {
            cpu.ecx = cpu.edi;
            return call(cpu, mem, 0x1d1010, 0x1d117d);
        }
        cpu.esi = at(mem, cpu.esi, 0x70)?;
        load(cpu, mem, 0, cpu.eax)?;
        load(cpu, mem, 1, cpu.edx)?;
        cpu.ecx = cpu.edi.wrapping_mul(3);
        cpu.ecx = shl(cpu, cpu.ecx, 5);
        cpu.ecx = at(mem, cpu.ecx.wrapping_add(cpu.esi), 0x40)?;
        store(cpu, mem, 0, sp(cpu, 0x20))?;
        load(cpu, mem, 0, cpu.eax.wrapping_add(4))?;
        store(cpu, mem, 0, sp(cpu, 0x24))?;
        load(cpu, mem, 0, cpu.eax.wrapping_add(8))?;
        store(cpu, mem, 1, sp(cpu, 0x10))?;
        load(cpu, mem, 1, cpu.edx.wrapping_add(4))?;
        store(cpu, mem, 0, sp(cpu, 0x28))?;
        cpu.xmm[0] = [0; 16];
        store(cpu, mem, 1, sp(cpu, 0x14))?;
        load(cpu, mem, 1, cpu.edx.wrapping_add(8))?;
        store(cpu, mem, 0, sp(cpu, 0x2c))?;
        store(cpu, mem, 1, sp(cpu, 0x18))?;
        store(cpu, mem, 0, sp(cpu, 0x1c))?;
        cpu.edx = at(mem, cpu.ecx, 0x3c)?;
        mass(cpu, mem, cpu.edx, 0x1d11e6)?;
        broadcast(cpu, mem, 0x1d11fb, sp(cpu, 0x10))?;
        cpu.edx = sp(cpu, 0x20);
        scale(cpu, 0x1d120b)?;
        store_ps(cpu, mem, 0x1d120e, 2, sp(cpu, 0x10))?;
        cpu.ecx = at(mem, cpu.ecx, 0x3c)?;
        cpu.eax = read(mem, cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        cpu.edx = sp(cpu, 0x14);
        push(cpu, mem, cpu.edx)?;
        let target = at(mem, cpu.eax, 0x60)?;
        return call(cpu, mem, target, 0x1d1221);
    }
    cpu.esi = pop(cpu, mem)?;
    unframe(cpu, mem)?;
    ret(cpu, mem, 0)
}

// Activation and saved state.

/// `0x1d1910`, `eax` a component: whether deactivation is overridden.
fn override_deactivation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest, al: Option<u32>| -> Step {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
        if let Some(al) = al {
            set_low(&mut cpu.eax, al);
        }
        cpu.ebx = pop(cpu, mem)?;
        cpu.ecx = pop(cpu, mem)?;
        ret(cpu, mem, 0)
    };
    if pc != 0x1d1910 {
        logic8(cpu, cpu.eax);
        let forced = cpu.eax & 0xff != 0;
        return finish(cpu, mem, forced.then_some(1));
    }
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = read(mem, OBJECTS)?;
    cpu.edx = at(mem, cpu.edx, 0x44)?;
    for value in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
        push(cpu, mem, value)?;
    }
    cpu.edi = cpu.eax;
    cpu.eax = at(mem, cpu.edi, 0x60)?;
    cpu.ecx = logic(cpu, cpu.eax & 0xffff).wrapping_mul(3);
    cpu.esi = at(mem, cpu.edx, cpu.ecx.wrapping_mul(4).wrapping_add(8))?;
    cpu.edx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    cpu.ecx = at(mem, cpu.esi, 0xb4)?;
    cpu.ebx = logic(cpu, cpu.ecx & 0xffff).wrapping_mul(5);
    cpu.ecx = read(mem, COMPONENTS)?;
    cpu.ebp = at(mem, cpu.ecx, 0x44)?;
    cpu.ecx = at(mem, cpu.edi, 0x64)?;
    cpu.ebx = shl(cpu, cpu.ebx, 5);
    cpu.edi = at(mem, cpu.ebx.wrapping_add(cpu.ebp), 0x70)?;
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    cpu.ecx = shl(cpu, cpu.ecx, 5);
    let state = byte(mem, cpu.edi.wrapping_add(cpu.ecx).wrapping_add(0x44))?;
    set_low(&mut cpu.ebx, state);
    cpu.ecx = byte(mem, cpu.edx.wrapping_add(3))?;
    sub_flags(cpu, state, 1, 8);
    let forced = state == 1;
    set_low(&mut cpu.ebx, u32::from(forced));
    let kind = cpu.ecx;
    cpu.ecx = sub(cpu, kind, 0);
    mem.set_u8(sp(cpu, 0x13), 0)?;
    let (callee, resume) = if kind == 0 {
        let flag = byte(mem, cpu.esi.wrapping_add(0x34b))?;
        sub_flags(cpu, flag, 1, 8);
        if flag == 1 {
            let al = byte(mem, sp(cpu, 0x13))?;
            return finish(cpu, mem, Some(al));
        }
        (0xe5240, 0x1d19a5)
    } else {
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            let al = cpu.ebx;
            return finish(cpu, mem, Some(al));
        }
        (0xefb60, 0x1d1989)
    };
    logic8(cpu, cpu.ebx);
    if forced {
        return finish(cpu, mem, Some(1));
    }
    call(cpu, mem, callee, resume)
}

/// `0x1d1a20`, `[esp+4]` a component and `ebx` the record: save each body's
/// transform and velocities by its node.
fn save_bodies(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let mut resumed = pc != 0x1d1a20;
    if !resumed {
        push(cpu, mem, cpu.ecx)?;
        cpu.eax = logic(cpu, 0);
        cpu.ecx = cpu.ebx;
        mem.set_u32(cpu.ecx, cpu.eax)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = read(mem, sp(cpu, 0x0c))?;
        mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
        cpu.eax = at(mem, cpu.ebp, 0x74)?;
        cpu.edx = logic(cpu, 0);
        logic(cpu, cpu.eax);
        mem.set_u32(sp(cpu, 4), cpu.edx)?;
        if cpu.eax as i32 <= 0 {
            cpu.ebp = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            return ret(cpu, mem, 4);
        }
        cpu.eax = logic(cpu, 0);
        push(cpu, mem, cpu.esi)?;
        mem.set_u32(sp(cpu, 0x10), cpu.eax)?;
        push(cpu, mem, cpu.edi)?;
    }
    loop {
        if resumed {
            resumed = false;
            save_velocities(cpu, mem)?;
        } else {
            cpu.ecx = at(mem, cpu.ebp, 0x70)?;
            cpu.eax = add(cpu, cpu.eax, cpu.ecx);
            cpu.ecx = at(mem, cpu.eax, 0x4c)?;
            logic(cpu, cpu.ecx);
            if cpu.ecx as i32 > 0 {
                cpu.eax = at(mem, cpu.eax, 0x48)?;
                cpu.edi = mem.u8(cpu.eax)? as i8 as u32;
                logic(cpu, cpu.edi);
                if cpu.edi as i32 >= 0 {
                    cmp(cpu, cpu.edi, 0x40);
                    if (cpu.edi as i32) < 0x40 {
                        cpu.ecx = sar(cpu, cpu.edi, 5);
                        cpu.eax = cpu.ebx.wrapping_add(cpu.ecx.wrapping_mul(4));
                        cpu.ecx = logic(cpu, cpu.edi & 0x1f);
                        cpu.esi = shl(cpu, 1, cpu.ecx);
                        let bits = read(mem, cpu.eax)?;
                        mem.set_u32(cpu.eax, bits | cpu.esi)?;
                        logic(cpu, bits | cpu.esi);
                        cpu.eax = imul(cpu, cpu.edi, 0x34);
                        cpu.esi = cpu.eax.wrapping_add(cpu.ebx).wrapping_add(8);
                        cpu.eax = cpu.edx;
                        cpu.ecx = cpu.ebp;
                        return call(cpu, mem, 0x1d08e0, 0x1d1a97);
                    }
                }
            }
        }
        cpu.edx = read(mem, sp(cpu, 0x0c))?;
        cpu.eax = read(mem, sp(cpu, 0x14))?;
        cpu.ecx = at(mem, cpu.ebp, 0x74)?;
        cpu.edx = inc(cpu, cpu.edx);
        cpu.eax = add(cpu, cpu.eax, 0x60);
        cmp(cpu, cpu.edx, cpu.ecx);
        mem.set_u32(sp(cpu, 0x0c), cpu.edx)?;
        mem.set_u32(sp(cpu, 0x14), cpu.eax)?;
        if cpu.edx as i32 >= cpu.ecx as i32 {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// The linear and angular velocity of the body at `[ebp+70h]+[esp+14h]`, into
/// the record's arrays for node `edi`.
fn save_velocities(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = read(mem, sp(cpu, 0x14))?;
    cpu.esi = read(mem, ZERO_VECTOR)?;
    // The record word of node edi in the array at word base.
    let slot = |cpu: &CpuAbi, base: u32| {
        cpu.ebx
            .wrapping_add(cpu.edi.wrapping_mul(3).wrapping_add(base).wrapping_mul(4))
    };
    cpu.eax = slot(cpu, 0x342);
    cpu.ecx = at(mem, cpu.ebp, 0x70)?;
    cpu.ecx = at(mem, cpu.edx.wrapping_add(cpu.ecx), 0x40)?;
    let fixed = byte(mem, cpu.ecx.wrapping_add(0x40))?;
    sub_flags(cpu, fixed, 0, 8);
    if fixed == 0 {
        cpu.ecx = at(mem, cpu.ecx, 0x3c)?;
        load(cpu, mem, 0, cpu.ecx.wrapping_add(0x48))?;
        load(cpu, mem, 1, cpu.ecx.wrapping_add(0x44))?;
        cpu.ecx = add(cpu, cpu.ecx, 0x40);
        cpu.ecx = read(mem, cpu.ecx)?;
        mem.set_u32(cpu.eax, cpu.ecx)?;
        store(cpu, mem, 1, cpu.eax.wrapping_add(4))?;
        store(cpu, mem, 0, cpu.eax.wrapping_add(8))?;
    } else {
        cpu.ecx = read(mem, cpu.esi)?;
        mem.set_u32(cpu.eax, cpu.ecx)?;
        cpu.ecx = at(mem, cpu.esi, 4)?;
        mem.set_u32(cpu.eax.wrapping_add(4), cpu.ecx)?;
        cpu.ecx = at(mem, cpu.esi, 8)?;
        cpu.esi = read(mem, ZERO_VECTOR)?;
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.ecx)?;
    }
    cpu.ecx = at(mem, cpu.ebp, 0x70)?;
    cpu.ecx = at(mem, cpu.edx.wrapping_add(cpu.ecx), 0x40)?;
    let fixed = byte(mem, cpu.ecx.wrapping_add(0x40))?;
    set_low(&mut cpu.edx, fixed);
    logic8(cpu, fixed);
    cpu.eax = slot(cpu, 0x402);
    if fixed == 0 {
        cpu.ecx = at(mem, cpu.ecx, 0x3c)?;
        cpu.edx = at(mem, cpu.ecx, 0x50)?;
        load(cpu, mem, 0, cpu.ecx.wrapping_add(0x58))?;
        load(cpu, mem, 1, cpu.ecx.wrapping_add(0x54))?;
        cpu.ecx = add(cpu, cpu.ecx, 0x50);
        mem.set_u32(cpu.eax, cpu.edx)?;
        store(cpu, mem, 1, cpu.eax.wrapping_add(4))?;
        store(cpu, mem, 0, cpu.eax.wrapping_add(8))?;
    } else {
        cpu.ecx = read(mem, cpu.esi)?;
        mem.set_u32(cpu.eax, cpu.ecx)?;
        cpu.edx = at(mem, cpu.esi, 4)?;
        mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
        cpu.ecx = at(mem, cpu.esi, 8)?;
        mem.set_u32(cpu.eax.wrapping_add(8), cpu.ecx)?;
    }
    Ok(())
}

/// `0x1d1c10`, `esi` a component: whether any body is active.
fn is_active(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let probe = |cpu: &mut CpuAbi, mem: &mut Guest| -> Step {
        cpu.eax = at(mem, cpu.esi, 0x70)?;
        cpu.ecx = at(mem, cpu.eax.wrapping_add(cpu.edi), 0x40)?;
        cpu.edx = sp(cpu, 0x0f);
        push(cpu, mem, cpu.edx)?;
        call(cpu, mem, 0x30bc40, 0x1d1c32)
    };
    let mut found = false;
    if pc == 0x1d1c10 {
        push(cpu, mem, cpu.ecx)?;
        cpu.eax = at(mem, cpu.esi, 0x74)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.ebp)?;
        set_low(&mut cpu.ebx, 0);
        cpu.ebp = logic(cpu, 0);
        logic(cpu, cpu.eax);
        if cpu.eax as i32 > 0 {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, 0);
            return probe(cpu, mem);
        }
    } else {
        let active = byte(mem, cpu.eax)?;
        sub_flags(cpu, active, 0, 8);
        found = active != 0;
        if !found {
            cpu.eax = at(mem, cpu.esi, 0x74)?;
            cpu.ebp = inc(cpu, cpu.ebp);
            cpu.edi = add(cpu, cpu.edi, 0x60);
            cmp(cpu, cpu.ebp, cpu.eax);
            if (cpu.ebp as i32) < cpu.eax as i32 {
                return probe(cpu, mem);
            }
        }
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.ebp = pop(cpu, mem)?;
    set_low(&mut cpu.eax, if found { 1 } else { cpu.ebx });
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// `0x1d1c60`, `esi` a component in the world: activate every body.
fn force_activate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let activate = |cpu: &mut CpuAbi, mem: &mut Guest| -> Step {
        cpu.ecx = at(mem, cpu.esi, 0x70)?;
        cpu.ecx = at(mem, cpu.ecx.wrapping_add(cpu.ebx), 0x40)?;
        call(cpu, mem, 0x30bc60, 0x1d1c8c)
    };
    if pc == 0x1d1c60 {
        cpu.eax = at(mem, cpu.esi, 4)?;
        cpu.eax = shr(cpu, cpu.eax, 5);
        logic8(cpu, cpu.eax & 1);
        if cpu.eax & 1 != 0 {
            cpu.eax = at(mem, cpu.esi, 0x74)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, 0);
            logic(cpu, cpu.eax);
            if cpu.eax as i32 > 0 {
                push(cpu, mem, cpu.ebx)?;
                cpu.ebx = logic(cpu, 0);
                return activate(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
        }
    } else {
        cpu.eax = at(mem, cpu.esi, 0x74)?;
        cpu.edi = inc(cpu, cpu.edi);
        cpu.ebx = add(cpu, cpu.ebx, 0x60);
        cmp(cpu, cpu.edi, cpu.eax);
        if (cpu.edi as i32) < cpu.eax as i32 {
            return activate(cpu, mem);
        }
        cpu.ebx = pop(cpu, mem)?;
        cpu.edi = pop(cpu, mem)?;
    }
    ret(cpu, mem, 0)
}

/// The body index at `component+18h`, or -1 when it names none, in `eax`.
fn root_body(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    let index = byte(mem, cpu.edi.wrapping_add(0x18))?;
    set_low(&mut cpu.eax, index);
    logic8(cpu, index);
    if (index as i8) >= 0 {
        cpu.edx = at(mem, cpu.edi, 0x74)?;
        cpu.ecx = index as i8 as u32;
        cmp(cpu, cpu.ecx, cpu.edx);
        if (cpu.ecx as i32) < cpu.edx as i32 {
            set_word(&mut cpu.eax, index as i8 as u32);
            return Ok(());
        }
    }
    cpu.eax = logic(cpu, u32::MAX);
    Ok(())
}

/// `0x1d1ca0`, `edi` a component: whether its root body is moved by the game.
fn position_controlled(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1d1ca0 {
        root_body(cpu, mem)?;
        cpu.ecx = cpu.eax as i16 as u32;
        set_low(&mut cpu.eax, 0);
        logic8(cpu, 0);
        cmp(cpu, cpu.ecx, u32::MAX);
        if cpu.ecx == u32::MAX {
            return ret(cpu, mem, 0);
        }
        cpu.edx = at(mem, cpu.edi, 0x70)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx.wrapping_mul(3);
        cpu.esi = shl(cpu, cpu.esi, 5);
        cpu.eax = at(mem, cpu.esi.wrapping_add(cpu.edx), 0x40)?;
        cpu.ecx = at(mem, cpu.eax, 0x3c)?;
        cpu.edx = read(mem, cpu.ecx)?;
        let target = at(mem, cpu.edx, 0x18)?;
        return call(cpu, mem, target, 0x1d1cda);
    }
    cmp(cpu, cpu.eax, 6);
    let mut controlled = false;
    if cpu.eax != 6 {
        cpu.eax = at(mem, cpu.edi, 0x70)?;
        cpu.ecx = at(mem, cpu.esi.wrapping_add(cpu.eax), 0x40)?;
        let fixed = byte(mem, cpu.ecx.wrapping_add(0x40))?;
        set_low(&mut cpu.eax, fixed);
        logic8(cpu, fixed);
        controlled = fixed == 0;
    }
    if controlled {
        set_low(&mut cpu.eax, 1);
    } else {
        set_low(&mut cpu.eax, 0);
        logic8(cpu, 0);
    }
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

// Object functions and transforms.

/// `0x1d3550`, `ecx` a function's name, `esi` a component, `edx` its value and
/// `[esp+4]` whether it is active.
fn function_value(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = sub(cpu, cpu.ecx, 0x0a00_0693);
    let first = cpu.ecx == 0;
    cpu.xmm[1] = [0; 16];
    set_low(&mut cpu.eax, 1);
    let mut scaled = None;
    if !first {
        cpu.ecx = sub(cpu, cpu.ecx, 0x2ff_fffe);
        if cpu.ecx == 0 {
            scaled = Some((0x1b, 0x1d3583, 0x1d3587));
        } else {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                set_low(&mut cpu.eax, 0);
                logic8(cpu, 0);
                return ret(cpu, mem, 4);
            }
            scaled = Some((0x1a, 0x1d3571, 0x1d3575));
        }
    }
    if let Some((offset, convert, multiply)) = scaled {
        cpu.ecx = byte(mem, cpu.esi.wrapping_add(offset))?;
        sse(cpu, convert, SseOp::Cvtsi2ss, 0, cpu.ecx.into())?;
        let factor = read(mem, BYTE_SCALE)?;
        sse(cpu, multiply, SseOp::MulSs, 0, factor.into())?;
    } else {
        cpu.ecx = at(mem, cpu.esi, 4)?;
        logic8(cpu, (cpu.ecx >> 8) & 0x20);
        load(cpu, mem, 0, ONE)?;
        if cpu.ecx & 0x2000 == 0 {
            cpu.xmm[0] = cpu.xmm[1];
        }
    }
    compare(cpu, 0x1d35a4, SseOp::Comiss, 0, low(cpu, 1))?;
    store(cpu, mem, 0, cpu.edx)?;
    let positive = cpu.eflags & 0x41 == 0;
    cpu.edx = read(mem, sp(cpu, 4))?;
    cpu.ecx = if positive { 1 } else { logic(cpu, 0) };
    mem.set_u8(cpu.edx, cpu.ecx as u8)?;
    ret(cpu, mem, 4)
}

/// `0x1d4360`, `edi` a component and `[esp+4]` the result: the object
/// transform its root body gives, or the object's own.
fn object_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1d4360 => {
            let index = byte(mem, cpu.edi.wrapping_add(0x18))?;
            set_low(&mut cpu.eax, index);
            cpu.esp = sub(cpu, cpu.esp, 0x34);
            logic8(cpu, index);
            if (index as i8) >= 0 {
                cpu.edx = at(mem, cpu.edi, 0x74)?;
                cpu.ecx = index as i8 as u32;
                cmp(cpu, cpu.ecx, cpu.edx);
                if (cpu.ecx as i32) < cpu.edx as i32 {
                    set_word(&mut cpu.eax, index as i8 as u32);
                    // A non-negative byte is never the 16-bit -1.
                    sub_flags(cpu, cpu.eax, 0xffff, 16);
                    push(cpu, mem, cpu.esi)?;
                    cpu.eax = cpu.eax as i16 as u32;
                    cpu.esi = sp(cpu, 4);
                    cpu.ecx = cpu.edi;
                    return call(cpu, mem, 0x1d08e0, 0x1d438d);
                }
            }
            cpu.eax = at(mem, cpu.edi, 8)?;
            cpu.edx = cpu.esp;
            push(cpu, mem, cpu.edx)?;
            call(cpu, mem, 0xba160, 0x1d43b0)
        }
        0x1d438d | 0x1d43b0 => {
            let resume = if pc == 0x1d438d {
                cpu.eax = read(mem, sp(cpu, 0x3c))?;
                cpu.esi = pop(cpu, mem)?;
                0x1d439e
            } else {
                cpu.eax = read(mem, sp(cpu, 0x38))?;
                0x1d43c0
            };
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = sp(cpu, 4);
            cpu.eax = cpu.edi;
            call(cpu, mem, 0x1d43d0, resume)
        }
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0x34);
            ret(cpu, mem, 4)
        }
    }
}

/// `0x1d43d0`, `ecx` a transform, `eax` a component and `[esp+4]` the result:
/// adjust it for the object's type or its root node.
fn adjust_transform(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let finish = |cpu: &mut CpuAbi, mem: &mut Guest| -> Step {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        ret(cpu, mem, 4)
    };
    let copy = |cpu: &mut CpuAbi, mem: &mut Guest| -> Result<(), GuestFault> {
        cpu.ecx = 0x0d;
        cpu.edi = cpu.ebx;
        copy_dwords(cpu, mem)
    };
    if pc == 0x1d4422 {
        logic8(cpu, cpu.eax);
        if cpu.eax & 0xff == 0 {
            return finish(cpu, mem);
        }
        let height = cpu.ebx.wrapping_add(0x30);
        load(cpu, mem, 0, height)?;
        let offset = read(mem, sp(cpu, 0x10))?;
        sse(cpu, 0x1d442f, SseOp::AddSs, 0, offset.into())?;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        store(cpu, mem, 0, height)?;
        cpu.ebx = pop(cpu, mem)?;
        return ret(cpu, mem, 4);
    }
    if pc != 0x1d43d0 {
        return finish(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = read(mem, sp(cpu, 8))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = at(mem, cpu.eax, 4)?;
    cpu.ecx = shr(cpu, cpu.ecx, 9);
    logic8(cpu, cpu.ecx & 1);
    push(cpu, mem, cpu.edi)?;
    if cpu.ecx & 1 != 0 {
        copy(cpu, mem)?;
        cpu.esi = at(mem, cpu.eax, 8)?;
        cpu.eax = read(mem, OBJECTS)?;
        cpu.ecx = logic(cpu, cpu.esi & 0xffff);
        cpu.edx = cpu.ecx.wrapping_mul(3);
        cpu.ecx = at(mem, cpu.eax, 0x44)?;
        let kind = byte(
            mem,
            cpu.ecx
                .wrapping_add(cpu.edx.wrapping_mul(4))
                .wrapping_add(3),
        )?;
        set_low(&mut cpu.ecx, kind);
        cpu.eax = shl(cpu, 1, kind & 31);
        logic8(cpu, cpu.eax & 1);
        if cpu.eax & 1 == 0 {
            return finish(cpu, mem);
        }
        cpu.ecx = sp(cpu, 0x10);
        push(cpu, mem, cpu.ecx)?;
        cpu.eax = cpu.esi;
        return call(cpu, mem, 0xe0d70, 0x1d4422);
    }
    let index = byte(mem, cpu.eax.wrapping_add(0x18))?;
    set_low(&mut cpu.ecx, index);
    logic8(cpu, index);
    let mut valid = false;
    if (index as i8) >= 0 {
        cpu.edi = at(mem, cpu.eax, 0x74)?;
        cpu.edx = index as i8 as u32;
        cmp(cpu, cpu.edx, cpu.edi);
        if (cpu.edx as i32) < cpu.edi as i32 {
            set_word(&mut cpu.ecx, index as i8 as u32);
            sub_flags(cpu, cpu.ecx, 0xffff, 16);
            valid = true;
        }
    }
    copy(cpu, mem)?;
    if !valid {
        return finish(cpu, mem);
    }
    let node = byte(mem, cpu.eax.wrapping_add(0x19))?;
    set_low(&mut cpu.ecx, node);
    sub_flags(cpu, node, 0xff, 8);
    if node == 0xff {
        return finish(cpu, mem);
    }
    cpu.eax = at(mem, cpu.eax, 8)?;
    cpu.edx = read(mem, OBJECTS)?;
    cpu.edx = at(mem, cpu.edx, 0x44)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff).wrapping_mul(3);
    cpu.eax = at(mem, cpu.edx, cpu.eax.wrapping_mul(4).wrapping_add(8))?;
    cpu.edx = read(mem, cpu.eax)?;
    cpu.eax = read(mem, TAGS)?;
    // Object to model to render model to its nodes.
    for offset in [None, Some(0x38), Some(4)] {
        if let Some(offset) = offset {
            cpu.edx = at(mem, cpu.edx, offset)?;
        }
        cpu.edx = logic(cpu, cpu.edx & 0xffff);
        cpu.edx = shl(cpu, cpu.edx, 4);
        cpu.edx = at(mem, cpu.edx.wrapping_add(cpu.eax), 8)?;
    }
    cpu.eax = node as i8 as u32;
    cpu.ecx = at(mem, cpu.edx, 0x4c)?;
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.edx = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0x28);
    push(cpu, mem, cpu.ebx)?;
    cpu.ecx = cpu.ebx;
    call(cpu, mem, 0x142a60, 0x1d44d8)
}

/// `0x1d6560`, `[esp+4]` the structure, `[esp+8]` its model and `[esp+0Ch]` the
/// bits: mark each node none of whose edges the structure keeps.
fn rigid_edges(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    // The edge test at `[esi+0Ch] + [esp+10h]`, or the call that decides it.
    let test = |cpu: &mut CpuAbi, mem: &mut Guest| -> Result<Option<TransferAbi>, Trap> {
        cpu.ecx = at(mem, cpu.esi, 0x0c)?;
        cpu.edx = read(mem, sp(cpu, 0x10))?;
        let flags = byte(mem, cpu.ecx.wrapping_add(cpu.edx).wrapping_add(4))?;
        set_low(&mut cpu.eax, flags);
        cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
        logic8(cpu, flags & 1);
        if flags & 1 == 0 {
            return Ok(None);
        }
        cpu.edx = read(mem, sp(cpu, 0x20))?;
        cpu.eax = at(mem, cpu.edx, 8)?;
        cpu.edx = sx16(mem, cpu.ecx.wrapping_add(2))?;
        cpu.ecx = sx16(mem, cpu.ecx)?;
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.ecx)?;
        call(cpu, mem, 0xdb540, 0x1d65e7).map(Some)
    };
    let mut resumed = pc != 0x1d6560;
    let mut empty = false;
    if !resumed {
        cpu.eax = read(mem, sp(cpu, 8))?;
        cpu.eax = at(mem, cpu.eax, 0x48)?;
        cpu.ecx = at(mem, cpu.eax, 0x30)?;
        cpu.esp = sub(cpu, cpu.esp, 0x0c);
        push(cpu, mem, cpu.ebx)?;
        cpu.edx = logic(cpu, 0);
        cpu.ebx = logic(cpu, 0);
        cmp(cpu, cpu.ecx, cpu.edx);
        empty = cpu.ecx as i32 <= 0;
        if !empty {
            for value in [cpu.ebp, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            mem.set_u32(sp(cpu, 0x14), cpu.edx)?;
        }
    }
    if !empty {
        let mut first = !resumed;
        loop {
            let mut set = false;
            let mut edges = true;
            if resumed {
                resumed = false;
                logic8(cpu, cpu.eax);
                set = cpu.eax & 0xff == 0;
                edges = !set;
            } else {
                if !first {
                    cpu.edx = logic(cpu, 0);
                }
                first = false;
                cpu.esi = at(mem, cpu.eax, 0x34)?;
                cpu.ebp = read(mem, sp(cpu, 0x14))?;
                cpu.eax = read(mem, sp(cpu, 0x28))?;
                cpu.esi = add(cpu, cpu.esi, cpu.ebp);
                cpu.ecx = logic(cpu, cpu.ebx & 0x1f);
                cpu.ebp = shl(cpu, 1, cpu.ecx);
                cpu.ecx = sar(cpu, cpu.ebx, 5);
                cpu.edi = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4));
                cpu.eax = read(mem, cpu.edi)?;
                cpu.ecx = !cpu.ebp;
                cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
                mem.set_u32(cpu.edi, cpu.eax)?;
                cpu.eax = at(mem, cpu.esi, 8)?;
                cmp(cpu, cpu.eax, cpu.edx);
                if cpu.eax == cpu.edx {
                    set = true;
                    edges = false;
                } else {
                    mem.set_u32(sp(cpu, 0x18), cpu.edx)?;
                    if cpu.eax as i32 <= cpu.edx as i32 {
                        edges = false;
                    } else {
                        mem.set_u32(sp(cpu, 0x10), cpu.edx)?;
                        if let Some(transfer) = test(cpu, mem)? {
                            return Ok(transfer);
                        }
                    }
                }
            }
            // The next edge, after one that did not decide the node.
            while edges {
                cpu.eax = read(mem, sp(cpu, 0x18))?;
                cpu.edx = read(mem, sp(cpu, 0x10))?;
                cpu.ecx = at(mem, cpu.esi, 8)?;
                cpu.eax = inc(cpu, cpu.eax);
                cpu.edx = add(cpu, cpu.edx, 0x0c);
                cmp(cpu, cpu.eax, cpu.ecx);
                mem.set_u32(sp(cpu, 0x18), cpu.eax)?;
                mem.set_u32(sp(cpu, 0x10), cpu.edx)?;
                if cpu.eax as i32 >= cpu.ecx as i32 {
                    break;
                }
                if let Some(transfer) = test(cpu, mem)? {
                    return Ok(transfer);
                }
            }
            if set {
                let bits = read(mem, cpu.edi)?;
                mem.set_u32(cpu.edi, bits | cpu.ebp)?;
                logic(cpu, bits | cpu.ebp);
            }
            let node = sp(cpu, 0x14);
            let offset = read(mem, node)?;
            mem.set_u32(node, offset.wrapping_add(0x18))?;
            add(cpu, offset, 0x18);
            cpu.edx = read(mem, sp(cpu, 0x24))?;
            cpu.eax = at(mem, cpu.edx, 0x48)?;
            cpu.ecx = at(mem, cpu.eax, 0x30)?;
            cpu.ebx = inc(cpu, cpu.ebx);
            cmp(cpu, cpu.ebx, cpu.ecx);
            if cpu.ebx as i32 >= cpu.ecx as i32 {
                break;
            }
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x0c);
    ret(cpu, mem, 0x0c)
}

#[cfg(test)]
mod tests;
