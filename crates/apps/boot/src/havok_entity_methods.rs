//! Havok entity and rigid body methods: activation, the constraint and
//! listener arrays, construction from cinfo, motion state, and changes of
//! motion type, as native Rust. Guest memory (SEH frames included) is read
//! and written in the retail order, calls run at their retail sites, and
//! registers, flags, SSE and x87 state are left as the original leaves them.
//! State lives in the guest's registers and stack, so each body takes the
//! address it starts or resumes at.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions, OpKind, Register};
use ir::SseOp;
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:havok-entity";
pub(crate) const NAME: &str = "Havok entity method";

/// The Havok memory manager; `+0x10` allocates.
const MEMORY: u32 = 0x480118;
/// The fixed rigid motion that static bodies share.
const FIXED_MOTION: u32 = 0x480bb8;
/// Its reference count word.
const FIXED_REFERENCES: u32 = 0x480bbe;
const IDENTITY_TRANSFORM: u32 = 0x461ea0;

const DEACTIVATE: u32 = 0x30cc20;
const CONSTRAINT_REMOVED: u32 = 0x30cd50;
const BASE_GET_CINFO: u32 = 0x312430;
const BASE_UPDATE: u32 = 0x3124c0;
const RESERVE_MORE: u32 = 0x2d91d0;
const BASE_ENTITY: u32 = 0x312590;
const MOTION_STATE: u32 = 0x372500;
const NEW_DEACTIVATOR: u32 = 0x314710;
const SET_DEACTIVATOR: u32 = 0x1d8df0;
const RELEASE_REFERENCE: u32 = 0x279740;
const RIGID_MOTION: u32 = 0x3114d0;
const SPHERE_MOTION: u32 = 0x311890;
const BOX_MOTION: u32 = 0x31ad80;
const STABILIZED_SPHERE: u32 = 0x311920;
const STABILIZED_BOX: u32 = 0x31a870;
const KEYFRAMED_MOTION: u32 = 0x3193c0;
const FIXED_KIND_MOTION: u32 = 0x31a6b0;
const NEW_ARRAY: u32 = 0x311d10;
const FREE_ARRAY: u32 = 0x311da0;
const CREATE_MOTION: u32 = 0x311940;
const SET_MOTION_TYPE: u32 = 0x311e40;
const WORLD_ISLAND: u32 = 0x30c180;
const DETACH_CONSTRAINTS: u32 = 0x30fb40;
const UNREGISTER_DEACTIVATION: u32 = 0x30f960;
const ATTACH_CONSTRAINTS: u32 = 0x30f380;
const REGISTER_DEACTIVATION: u32 = 0x30f340;
const INVERSE_VALUE: u32 = 0x183df0;
const IS_ACTIVE: u32 = 0x30bc40;
const FORCE_ACTIVATE: u32 = 0x30bc60;
const SET_DEACTIVATOR_TYPE: u32 = 0x311690;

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

// In address order. The motion factory's length covers its jump table.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x30bc90, 34, 0xf3682f453cd1ef49, force_deactivate, &[0x30bcb0], &[DEACTIVATE]),
    site(0x30bcc0, 75, 0x6090b523c59a4a16, remove_constraint, &[], &[CONSTRAINT_REMOVED]),
    site(0x30bd10, 63, 0xa68e2536ae4bdcda, remove_activation_listener, &[], &[]),
    site(0x30bd50, 63, 0x12072d2ccef1cb7a, remove_collision_listener, &[], &[]),
    site(0x30bd90, 33, 0xb771107a34085f7d, entity_get_cinfo, &[0x30bd9e], &[BASE_GET_CINFO]),
    site(0x30bdc0, 55, 0xa49fe6adc78dfebf, add_constraint, &[0x30bde1], &[RESERVE_MORE]),
    site(0x30be00, 49, 0x0b9d781a9360c849, add_activation_listener, &[0x30be1b], &[RESERVE_MORE]),
    site(0x30be40, 49, 0xc8986b76a5647a69, add_collision_listener, &[0x30be5b], &[RESERVE_MORE]),
    site(0x30be80, 33, 0x3277f15582594239, entity_update, &[0x30be8e], &[BASE_UPDATE]),
    site(0x30beb0, 157, 0xbee8d95b7089feb9, entity_construct, &[0x30bebe], &[BASE_ENTITY]),
    site(0x3114d0, 157, 0x1bbba263f03f5e4c, rigid_motion, &[0x311555], &[MOTION_STATE]),
    site(0x311690, 280, 0xeb71b9e1f9b93243, set_deactivator,
        &[0x3116b9, 0x3116e0, 0x3116fa, 0x31170c, 0x31171d, 0x311745, 0x311777, 0x31178e],
        &[NEW_DEACTIVATOR, SET_DEACTIVATOR, RELEASE_REFERENCE]),
    site(0x3117b0, 222, 0xd5798491a19b4eb2, set_delta_angle, &[0x3117d0], &[]),
    site(0x311890, 130, 0x4eabbef99393337a, sphere_motion, &[0x3118a4], &[RIGID_MOTION]),
    site(0x311920, 32, 0x2af165fc7c3e67ad, stabilized_sphere, &[0x311934], &[SPHERE_MOTION]),
    site(0x311940, 604, 0x628bf01303c84849, create_motion,
        &[0x31198a, 0x3119a5, 0x3119bc, 0x3119d7, 0x3119ee, 0x311a09, 0x311a20, 0x311a3b,
          0x311a9e, 0x311ab9, 0x311ac8, 0x311ae3, 0x311af7, 0x311b12, 0x311b26, 0x311b41,
          0x311b58, 0x311b64, 0x311b70],
        &[SPHERE_MOTION, BOX_MOTION, STABILIZED_SPHERE, STABILIZED_BOX, KEYFRAMED_MOTION,
          FIXED_KIND_MOTION]),
    site(0x311d10, 143, 0x9aca0199a5b016ab, new_array, &[0x311d61], &[]),
    site(0x311e40, 770, 0xd6f54a42ef0859d5, set_motion_type,
        &[0x311e6b, 0x311eba, 0x311ed4, 0x311ef4, 0x311f01, 0x311f2d, 0x311f3d, 0x311f53,
          0x311f60, 0x311f77, 0x311f8a, 0x311f94, 0x311fac, 0x311fbc, 0x311fd2, 0x311fec,
          0x311ffe, 0x312007, 0x31200f, 0x312026, 0x312052, 0x312071, 0x31208b, 0x31209e,
          0x3120af, 0x3120b9, 0x3120c6, 0x3120d0, 0x3120df, 0x312110, 0x31211d, 0x31212e],
        &[WORLD_ISLAND, NEW_ARRAY, DETACH_CONSTRAINTS, UNREGISTER_DEACTIVATION, INVERSE_VALUE,
          CREATE_MOTION, ATTACH_CONSTRAINTS, REGISTER_DEACTIVATION, FREE_ARRAY]),
    site(0x312150, 266, 0x7d0638775fdd58f2, update_from_cinfo,
        &[0x312165, 0x31216d, 0x312182, 0x312195, 0x3121a1, 0x3121ad, 0x3121c0, 0x3121cc,
          0x3121d4, 0x3121e5, 0x3121f4, 0x312203, 0x31222f, 0x312243],
        &[SET_MOTION_TYPE, IS_ACTIVE, FORCE_ACTIVATE, SET_DEACTIVATOR_TYPE]),
];

fn site_at(entry: u32) -> Option<&'static Site> {
    let i = SITES.binary_search_by_key(&entry, |s| s.entry).ok()?;
    Some(&SITES[i])
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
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
            .ok_or_else(|| anyhow::anyhow!("unknown Havok entity method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok entity method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok entity method at {entry:#x}"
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

fn esp(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.esp.wrapping_add(offset)
}

fn at(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(base.wrapping_add(offset))
}

fn put(mem: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(base.wrapping_add(offset), value)
}

fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(esp(cpu, offset))
}

fn set_stack(cpu: &CpuAbi, mem: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(esp(cpu, offset), value)
}

fn half(mem: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(u16::from_le_bytes(mem.read::<2>(addr)?)))
}

fn set_half(mem: &mut Guest, addr: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(addr, (value as u16).to_le_bytes())
}

fn set_byte(mem: &mut Guest, addr: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(addr, [value as u8])
}

fn set_low(register: &mut u32, value: u32) {
    *register = (*register & 0xffff_ff00) | (value & 0xff);
}

fn set_low_half(register: &mut u32, value: u32) {
    *register = (*register & 0xffff_0000) | (value & 0xffff);
}

fn call(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Step {
    Ok(mem.call(cpu, target, resume)?)
}

/// Call the virtual at `slot` of the table in `table`.
fn call_virtual(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Step {
    let target = at(mem, table, slot)?;
    call(cpu, mem, target, resume)
}

fn ret(cpu: &mut CpuAbi, mem: &Guest, cleanup: u32) -> Step {
    Ok(mem.ret(cpu, cleanup)?)
}

/// Push an SEH frame: state -1, the handler, the previous head.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest, handler: u32) -> Result<(), GuestFault> {
    push(cpu, mem, u32::MAX)?;
    push(cpu, mem, handler)?;
    cpu.eax = mem.u32(cpu.fs_base)?;
    push(cpu, mem, cpu.eax)?;
    mem.set_u32(cpu.fs_base, cpu.esp)
}

// Flags.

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

fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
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

/// `inc word ptr` or `dec word ptr`, which keep CF.
fn step_word(cpu: &mut CpuAbi, mem: &mut Guest, addr: u32, up: bool) -> Result<(), GuestFault> {
    let old = half(mem, addr)?;
    let new = if up { old + 1 } else { old.wrapping_sub(1) } & 0xffff;
    set_half(mem, addr, new)?;
    keeping_carry(cpu, |c| {
        if up {
            logic_flags(c, new as u16 as i16 as u32);
            let auxiliary = (old ^ 1 ^ new) & 0x10;
            let overflow = u32::from(old == 0x7fff) << 11;
            c.eflags = (c.eflags & !0x810) | auxiliary | overflow;
            c.eflags_defined |= 0x810;
        } else {
            sub_flags(c, old, 1, 16);
        }
        new
    });
    Ok(())
}

// SSE and x87.

fn aligned(pc: u32, addr: u32) -> Result<(), Trap> {
    if addr & 15 != 0 {
        return Err(Trap::Exception(pc, GuestException::GeneralProtection));
    }
    Ok(())
}

/// `movaps xmm, m128`.
fn load_ps(cpu: &mut CpuAbi, mem: &Guest, pc: u32, x: usize, addr: u32) -> Result<(), Trap> {
    aligned(pc, addr)?;
    cpu.xmm[x] = mem.read::<16>(addr)?;
    Ok(())
}

/// `movaps m128, xmm`.
fn store_ps(cpu: &CpuAbi, mem: &mut Guest, pc: u32, x: usize, addr: u32) -> Result<(), Trap> {
    aligned(pc, addr)?;
    Ok(mem.write(addr, cpu.xmm[x])?)
}

/// `movss xmm, m32`.
fn load_ss(cpu: &mut CpuAbi, mem: &Guest, x: usize, addr: u32) -> Result<(), GuestFault> {
    let bytes = mem.read::<4>(addr)?;
    cpu.xmm[x] = [0; 16];
    cpu.xmm[x][..4].copy_from_slice(&bytes);
    Ok(())
}

/// `movss m32, xmm`.
fn store_ss(cpu: &CpuAbi, mem: &mut Guest, x: usize, addr: u32) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[x];
    mem.write(addr, [a, b, c, d])
}

fn shufps(cpu: &mut CpuAbi, dst: usize, src: usize, order: u8) {
    let (a, b) = (cpu.xmm[dst], cpu.xmm[src]);
    for lane in 0..4 {
        let from = usize::from((order >> (2 * lane)) & 3);
        let source = if lane < 2 { &a } else { &b };
        cpu.xmm[dst][4 * lane..4 * lane + 4].copy_from_slice(&source[4 * from..4 * from + 4]);
    }
}

fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, dst: usize, src: usize) -> Result<(), Trap> {
    let args = [cpu.xmm[dst], cpu.xmm[src]].map(u128::from_le_bytes);
    let result = ir::interp::sse_op(&mut cpu.mxcsr, op, &args)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
    cpu.xmm[dst] = result.to_le_bytes();
    Ok(())
}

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

    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        self.mem.write_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// Run the one retail x87 instruction `code`, which lives at `pc`.
fn x87(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, code: &[u8]) -> Result<(), Trap> {
    let ins = Decoder::with_ip(32, code, pc.into(), DecoderOptions::NONE).decode();
    // `fnstsw` neither waits nor records itself.
    let control = code == [0xdf, 0xe0];
    if !control && cpu.x87.status & 0x80 != 0 {
        return Err(Trap::Exception(
            pc,
            GuestException::FpError {
                status: cpu.x87.status,
            },
        ));
    }
    let operand = (0..ins.op_count())
        .any(|i| ins.op_kind(i) == OpKind::Memory)
        .then(|| {
            let base = match ins.memory_base() {
                Register::ESP => cpu.esp,
                Register::EBP => cpu.ebp,
                Register::ESI => cpu.esi,
                _ => 0,
            };
            base.wrapping_add(ins.memory_displacement32())
        });
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands { mem, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.map_or(Trap::Unmodelled(pc), Trap::Memory));
    }
    if !control {
        interp.x87.instruction_pointer = pc;
        interp.x87.instruction_selector = GUEST_CS;
        interp.x87.opcode = (u16::from(code[0] & 7) << 8) | u16::from(code[1]);
        if let Some(operand) = operand {
            interp.x87.data_pointer = operand;
            interp.x87.data_selector = GUEST_DS;
        }
    }
    let after = lifted::cpu::from_interp(&interp);
    cpu.x87 = after.x87;
    cpu.eax = after.eax;
    Ok(())
}

// Activation and the entity's arrays.

fn force_deactivate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30bc90 {
        cpu.eax = cpu.ecx;
        cpu.ecx = at(mem, cpu.eax, 8)?;
        test(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            return ret(cpu, mem, 0);
        }
        cpu.edx = at(mem, cpu.eax, 0x44)?;
        push(cpu, mem, cpu.ebx)?;
        let active = u32::from(mem.u8(cpu.edx.wrapping_add(0x29))?);
        set_low(&mut cpu.ebx, active);
        test8(cpu, active);
        if active != 0 {
            let island = at(mem, cpu.edx, 0x24)?;
            cmp(cpu, island, u32::MAX);
            if island != u32::MAX {
                push(cpu, mem, cpu.eax)?;
                return call(cpu, mem, DEACTIVATE, 0x30bcb0);
            }
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// Walk `esi` pointers from `edx` for the one in `edi`, `eax` counting.
fn find(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    loop {
        let entry = mem.u32(cpu.edx)?;
        cmp(cpu, entry, cpu.edi);
        if entry == cpu.edi {
            return Ok(true);
        }
        cpu.eax = inc(cpu, cpu.eax);
        cpu.edx = add(cpu, cpu.edx, 4);
        cmp(cpu, cpu.eax, cpu.esi);
        if cpu.eax as i32 >= cpu.esi as i32 {
            return Ok(false);
        }
    }
}

/// Zero the constraint's slot (index -1 when absent), then tell the island.
fn remove_constraint(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = at(mem, cpu.ecx, 0x8c)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.esi);
    push(cpu, mem, cpu.edi)?;
    let mut found = false;
    if cpu.esi as i32 > 0 {
        cpu.edx = at(mem, cpu.ecx, 0x88)?;
        cpu.edi = stack(cpu, mem, 0xc)?;
        found = find(cpu, mem)?;
    }
    if !found {
        cpu.eax = or(cpu, cpu.eax, u32::MAX);
    }
    cpu.edx = at(mem, cpu.ecx, 0x88)?;
    cpu.edi = pop(cpu, mem)?;
    put(mem, cpu.edx, cpu.eax.wrapping_mul(4), 0)?;
    cpu.eax = at(mem, cpu.ecx, 8)?;
    test(cpu, cpu.eax);
    cpu.esi = pop(cpu, mem)?;
    if cpu.eax == 0 {
        return ret(cpu, mem, 4);
    }
    set_stack(cpu, mem, 4, cpu.ecx)?;
    cpu.ecx = cpu.eax;
    Ok(TransferAbi::jump(CONSTRAINT_REMOVED))
}

/// Zero the listener's slot in the array at `array`, index -1 when absent.
fn remove_listener(cpu: &mut CpuAbi, mem: &mut Guest, array: u32) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = at(mem, cpu.ecx, array + 4)?;
    cpu.eax = zero(cpu);
    test(cpu, cpu.esi);
    push(cpu, mem, cpu.edi)?;
    let mut found = false;
    if cpu.esi as i32 > 0 {
        cpu.edx = at(mem, cpu.ecx, array)?;
        cpu.edi = stack(cpu, mem, 0xc)?;
        found = find(cpu, mem)?;
    }
    if found {
        cpu.ecx = at(mem, cpu.ecx, array)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        put(mem, cpu.ecx, cpu.eax.wrapping_mul(4), 0)?;
    } else {
        cpu.edx = at(mem, cpu.ecx, array)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.eax = or(cpu, cpu.eax, u32::MAX);
        cpu.esi = pop(cpu, mem)?;
        put(mem, cpu.edx, cpu.eax.wrapping_mul(4), 0)?;
    }
    ret(cpu, mem, 4)
}

fn remove_activation_listener(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    remove_listener(cpu, mem, 0x70)
}

fn remove_collision_listener(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    remove_listener(cpu, mem, 0x60)
}

/// Append the argument to the array at `ecx + array`, growing it when full.
fn append(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, array: u32, resume: u32) -> Step {
    if pc == entry {
        cpu.eax = at(mem, cpu.ecx, array + 8)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx.wrapping_add(array);
        cpu.ecx = at(mem, cpu.esi, 4)?;
        cpu.eax = and(cpu, cpu.eax, 0x7fff_ffff);
        cmp(cpu, cpu.ecx, cpu.eax);
        if cpu.ecx == cpu.eax {
            push(cpu, mem, 4)?;
            push(cpu, mem, cpu.esi)?;
            return call(cpu, mem, RESERVE_MORE, resume);
        }
    } else {
        cpu.esp = add(cpu, cpu.esp, 8);
    }
    cpu.ecx = at(mem, cpu.esi, 4)?;
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.eax = stack(cpu, mem, 8)?;
    put(mem, cpu.edx, cpu.ecx.wrapping_mul(4), cpu.eax)?;
    let count = at(mem, cpu.esi, 4)?;
    put(mem, cpu.esi, 4, count.wrapping_add(1))?;
    inc(cpu, count);
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

fn add_constraint(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    append(pc, cpu, mem, 0x30bdc0, 0x88, 0x30bde1)
}

fn add_activation_listener(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    append(pc, cpu, mem, 0x30be00, 0x70, 0x30be1b)
}

fn add_collision_listener(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    append(pc, cpu, mem, 0x30be40, 0x60, 0x30be5b)
}

// Construction and cinfo.

/// Save `esi` and `edi`, pass the argument to the base class's `target`.
fn base_call(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Step {
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.ecx;
    call(cpu, mem, target, resume)
}

fn entity_get_cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30bd90 {
        return base_call(cpu, mem, BASE_GET_CINFO, 0x30bd9e);
    }
    let response = u32::from(mem.u8(cpu.esi.wrapping_add(0x48))?);
    set_low(&mut cpu.eax, response);
    set_byte(mem, cpu.edi.wrapping_add(0x18), response)?;
    let delay = half(mem, cpu.esi.wrapping_add(0x5c))?;
    set_low_half(&mut cpu.ecx, delay);
    set_half(mem, cpu.edi.wrapping_add(0x1a), delay)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

fn entity_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30be80 {
        return base_call(cpu, mem, BASE_UPDATE, 0x30be8e);
    }
    let response = u32::from(mem.u8(cpu.edi.wrapping_add(0x18))?);
    set_low(&mut cpu.eax, response);
    set_byte(mem, cpu.esi.wrapping_add(0x48), response)?;
    let delay = half(mem, cpu.edi.wrapping_add(0x1a))?;
    set_low_half(&mut cpu.ecx, delay);
    cpu.edi = pop(cpu, mem)?;
    set_half(mem, cpu.esi.wrapping_add(0x5c), delay)?;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

fn entity_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x30beb0 {
        return base_call(cpu, mem, BASE_ENTITY, 0x30bebe);
    }
    let esi = cpu.esi;
    put(mem, esi, 0, 0x41_3864)?;
    put(mem, esi, 0x4c, 0x3f00_0000)?;
    put(mem, esi, 0x50, 0x3ecc_cccd)?;
    put(mem, esi, 0x68, 0x8000_0001)?;
    cpu.eax = esi.wrapping_add(0x6c);
    put(mem, esi, 0x60, cpu.eax)?;
    cpu.eax = zero(cpu);
    for offset in [0x64, 0x70, 0x74] {
        put(mem, esi, offset, cpu.eax)?;
    }
    cpu.ecx = 0x8000_0000;
    for offset in [0x78, 0x7c, 0x80, 0x84, 0x88, 0x8c, 0x90, 0x94, 0x98, 0x9c] {
        // Each array is data, size, then capacity with the unowned bit.
        let capacity = matches!(offset, 0x78 | 0x84 | 0x90 | 0x9c);
        put(mem, esi, offset, if capacity { cpu.ecx } else { cpu.eax })?;
    }
    put(mem, esi, 0x2c, esi)?;
    let response = u32::from(mem.u8(cpu.edi.wrapping_add(0x18))?);
    set_low(&mut cpu.ecx, response);
    put(mem, esi, 0x44, cpu.eax)?;
    set_byte(mem, esi.wrapping_add(0x40), cpu.eax)?;
    set_byte(mem, esi.wrapping_add(0x48), response)?;
    let delay = half(mem, cpu.edi.wrapping_add(0x1a))?;
    set_low_half(&mut cpu.edx, delay);
    put(mem, esi, 0x54, cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    set_half(mem, esi.wrapping_add(0x5c), delay)?;
    put(mem, esi, 0x58, u32::MAX)?;
    cpu.eax = esi;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// `0x3114d0(this; position, rotation)`: the common rigid motion state.
fn rigid_motion(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x3114d0 {
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = cpu.esp;
        cpu.esp = and(cpu, cpu.esp, 0xffff_fff0);
        enter(cpu, mem, 0x37_5848)?;
        cpu.esp = sub(cpu, cpu.esp, 0xc);
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.esi = cpu.ecx;
        cpu.edi = zero(cpu);
        let esi = cpu.esi;
        set_stack(cpu, mem, 0xc, esi)?;
        put(mem, esi, 8, cpu.edi)?;
        cpu.eax = at(mem, cpu.ebp, 8)?;
        cpu.xmm[0] = [0; 16];
        put(mem, esi, 0, 0x41_4328)?;
        store_ps(cpu, mem, 0x311507, 0, esi.wrapping_add(0x40))?;
        store_ps(cpu, mem, 0x31150b, 0, esi.wrapping_add(0x50))?;
        put(mem, esi, 0xc, 0x3f80_0000)?;
        put(mem, esi, 0x14, cpu.edi)?;
        put(mem, esi, 0x18, cpu.edi)?;
        store_ps(cpu, mem, 0x31151c, 0, esi.wrapping_add(0x20))?;
        load_ps(cpu, mem, 0x311520, 0, cpu.eax)?;
        store_ps(cpu, mem, 0x311523, 0, esi.wrapping_add(0x60))?;
        put(mem, esi, 0x6c, cpu.edi)?;
        load_ps(cpu, mem, 0x31152a, 0, cpu.eax)?;
        store_ps(cpu, mem, 0x31152d, 0, esi.wrapping_add(0x70))?;
        load_ps(cpu, mem, 0x311531, 0, cpu.eax)?;
        cpu.eax = at(mem, cpu.ebp, 0xc)?;
        store_ps(cpu, mem, 0x311537, 0, esi.wrapping_add(0xb0))?;
        load_ps(cpu, mem, 0x31153e, 0, cpu.eax)?;
        push(cpu, mem, cpu.eax)?;
        cpu.ecx = esi.wrapping_add(0x80);
        set_stack(cpu, mem, 0x20, cpu.edi)?;
        store_ps(cpu, mem, 0x31154c, 0, esi.wrapping_add(0x30))?;
        return call(cpu, mem, MOTION_STATE, 0x311555);
    }
    cpu.ecx = stack(cpu, mem, 0x14)?;
    put(mem, cpu.esi, 0x7c, cpu.edi)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = cpu.esi;
    mem.set_u32(cpu.fs_base, cpu.ecx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    ret(cpu, mem, 8)
}

/// Save `esi`, pass both arguments on to the base constructor.
fn forward_construct(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Step {
    cpu.eax = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, target, resume)
}

fn sphere_motion(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x311890 {
        return forward_construct(cpu, mem, RIGID_MOTION, 0x3118a4);
    }
    cpu.eax = zero(cpu);
    put(mem, cpu.esi, 0, 0x41_43a8)?;
    for offset in (0xc0..0x100).step_by(4) {
        put(mem, cpu.esi, offset, cpu.eax)?;
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 8)
}

fn stabilized_sphere(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x311920 {
        return forward_construct(cpu, mem, SPHERE_MOTION, 0x311934);
    }
    put(mem, cpu.esi, 0, 0x41_4428)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 8)
}

/// What the factory allocates for a motion type.
struct Motion {
    state: u32,
    size: u32,
    constructor: u32,
    allocated: u32,
    constructed: u32,
    /// Whether the allocator's table is read into EDX rather than EAX.
    edx: bool,
}

#[rustfmt::skip]
static MOTIONS: [Motion; 8] = [
    motion(0, 0x100, SPHERE_MOTION, 0x31198a, 0x3119a5, false),
    motion(1, 0x110, BOX_MOTION, 0x3119bc, 0x3119d7, true),
    motion(2, 0x100, STABILIZED_SPHERE, 0x3119ee, 0x311a09, false),
    motion(3, 0x110, STABILIZED_BOX, 0x311a20, 0x311a3b, true),
    motion(4, 0x100, SPHERE_MOTION, 0x311a9e, 0x311ab9, false),
    motion(5, 0x110, BOX_MOTION, 0x311ac8, 0x311ae3, true),
    motion(6, 0xd0, KEYFRAMED_MOTION, 0x311af7, 0x311b12, false),
    motion(7, 0xd0, FIXED_KIND_MOTION, 0x311b26, 0x311b41, true),
];

const fn motion(
    state: u32,
    size: u32,
    constructor: u32,
    allocated: u32,
    constructed: u32,
    edx: bool,
) -> Motion {
    Motion {
        state,
        size,
        constructor,
        allocated,
        constructed,
        edx,
    }
}

/// Read the allocator's table and allocate. Type 1 has pushed the memory
/// class already.
fn allocate(cpu: &mut CpuAbi, mem: &mut Guest, motion: &Motion, pushed: bool) -> Step {
    if !pushed {
        cpu.ecx = mem.u32(MEMORY)?;
    }
    let table = mem.u32(cpu.ecx)?;
    if motion.edx {
        cpu.edx = table;
    } else {
        cpu.eax = table;
    }
    if !pushed {
        push(cpu, mem, 0x29)?;
    }
    push(cpu, mem, motion.size)?;
    call_virtual(cpu, mem, table, 0x10, motion.allocated)
}

/// Motion type 1: a sphere if the inertia's diagonal is nearly uniform, else
/// a box.
fn automatic_motion(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    x87(cpu, mem, 0x311a40, &[0xd9, 0x45, 0x00])?;
    cpu.ecx = mem.u32(MEMORY)?;
    x87(cpu, mem, 0x311a49, &[0xd9, 0x45, 0x14])?;
    push(cpu, mem, 0x29)?;
    let steps: [(u32, &[u8]); 24] = [
        (0x311a4e, &[0xd9, 0x45, 0x28]),
        (0x311a51, &[0xd9, 0xc0]),
        (0x311a53, &[0xd8, 0xc2]),
        (0x311a55, &[0xd8, 0xc3]),
        (0x311a57, &[0xd9, 0x5c, 0x24, 0x14]),
        (0x311a5b, &[0xd9, 0xc1]),
        (0x311a5d, &[0xd8, 0xe1]),
        (0x311a5f, &[0xd9, 0xe1]),
        (0x311a61, &[0xd9, 0x5c, 0x24, 0x10]),
        (0x311a65, &[0xd9, 0xc2]),
        (0x311a67, &[0xde, 0xe1]),
        (0x311a69, &[0xd9, 0xe1]),
        (0x311a6b, &[0xd9, 0x5c, 0x24, 0x28]),
        (0x311a6f, &[0xd9, 0xc9]),
        (0x311a71, &[0xd8, 0xe1]),
        (0x311a73, &[0xd9, 0xe1]),
        (0x311a75, &[0xdd, 0xd9]),
        (0x311a77, &[0xd8, 0x44, 0x24, 0x28]),
        (0x311a7b, &[0xd8, 0x44, 0x24, 0x10]),
        (0x311a7f, &[0xd9, 0x44, 0x24, 0x14]),
        (0x311a83, &[0xd8, 0x0d, 0x68, 0xdc, 0x45, 0x00]),
        (0x311a89, &[0xd9, 0xc9]),
        (0x311a8b, &[0xde, 0xd9]),
        (0x311a8d, &[0xdf, 0xe0]),
    ];
    for (pc, code) in steps {
        x87(cpu, mem, pc, code)?;
    }
    let masked = (cpu.eax >> 8) & 5;
    test8(cpu, masked);
    let motion = if masked.count_ones() % 2 == 0 {
        &MOTIONS[5]
    } else {
        &MOTIONS[4]
    };
    allocate(cpu, mem, motion, true)
}

/// `0x311940(type, mass, inertia, centre)` with the rotation in ECX and the
/// position in EDI: make the motion object for a motion type.
fn create_motion(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x311940 {
        enter(cpu, mem, 0x37_58d8)?;
        cpu.esp = sub(cpu, cpu.esp, 8);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 0x1c)?;
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = stack(cpu, mem, 0x28)?;
        cpu.eax = cpu.ebx.wrapping_sub(1);
        cmp(cpu, cpu.eax, 5);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        let motion = match cpu.eax {
            0 => return automatic_motion(cpu, mem),
            1 => &MOTIONS[0],
            2 => &MOTIONS[2],
            3 => &MOTIONS[1],
            4 => &MOTIONS[3],
            5 => &MOTIONS[6],
            _ => &MOTIONS[7],
        };
        return allocate(cpu, mem, motion, false);
    }
    if let Some(motion) = MOTIONS.iter().find(|m| m.allocated == pc) {
        set_half(mem, cpu.eax.wrapping_add(4), motion.size)?;
        set_stack(cpu, mem, 0x24, cpu.eax)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.ecx = cpu.eax;
        set_stack(cpu, mem, 0x24, motion.state)?;
        return call(cpu, mem, motion.constructor, motion.constructed);
    }
    match pc {
        0x311b58 => {
            cpu.eax = stack(cpu, mem, 0x30)?;
            cpu.edx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            return call_virtual(cpu, mem, cpu.edx, 0x3c, 0x311b64);
        }
        0x311b64 => {
            cpu.eax = stack(cpu, mem, 0x28)?;
            cpu.edx = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            return call_virtual(cpu, mem, cpu.edx, 0x1c, 0x311b70);
        }
        0x311b70 => {}
        _ => {
            cmp(cpu, cpu.ebx, 6);
            set_stack(cpu, mem, 0x1c, u32::MAX)?;
            cpu.esi = cpu.eax;
            if cpu.ebx != 6 {
                cpu.eax = mem.u32(cpu.esi)?;
                push(cpu, mem, cpu.ebp)?;
                cpu.ecx = cpu.esi;
                return call_virtual(cpu, mem, cpu.eax, 0x2c, 0x311b58);
            }
        }
    }
    cpu.ecx = stack(cpu, mem, 0x14)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.set_u32(cpu.fs_base, cpu.ecx)?;
    cpu.esp = add(cpu, cpu.esp, 0x14);
    ret(cpu, mem, 0)
}

/// `0x311d10(this; capacity)`: an array on the Havok stack allocator, from
/// the heap when the block is too small.
fn new_array(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x311d10 {
        enter(cpu, mem, 0x37_5918)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        cpu.eax = zero(cpu);
        set_stack(cpu, mem, 8, cpu.esi)?;
        mem.set_u32(cpu.esi, cpu.eax)?;
        put(mem, cpu.esi, 4, cpu.eax)?;
        put(mem, cpu.esi, 8, 0x8000_0000)?;
        cpu.ebx = stack(cpu, mem, 0x1c)?;
        cpu.ecx = mem.u32(MEMORY)?;
        cpu.edx = at(mem, cpu.ecx, 0xc)?;
        set_stack(cpu, mem, 0x14, cpu.eax)?;
        cpu.eax = cpu.ebx.wrapping_mul(4).wrapping_add(0xf);
        cpu.eax = and(cpu, cpu.eax, 0xffff_fff0);
        cmp(cpu, cpu.eax, cpu.edx);
        if cpu.eax as i32 > cpu.edx as i32 {
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            return call_virtual(cpu, mem, cpu.edx, 0x24, 0x311d61);
        }
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = at(mem, cpu.ecx, 8)?;
        cpu.ebp = cpu.edi.wrapping_add(cpu.eax);
        cpu.edx = sub(cpu, cpu.edx, cpu.eax);
        cpu.eax = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        put(mem, cpu.ecx, 8, cpu.ebp)?;
        put(mem, cpu.ecx, 0xc, cpu.edx)?;
        cpu.ebp = pop(cpu, mem)?;
    }
    cpu.ecx = cpu.ebx;
    mem.set_u32(cpu.esi, cpu.eax)?;
    cpu.ecx = or(cpu, cpu.ecx, 0x8000_0000);
    put(mem, cpu.esi, 0xc, cpu.eax)?;
    put(mem, cpu.esi, 8, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0xc)?;
    put(mem, cpu.esi, 0x10, cpu.ebx)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.set_u32(cpu.fs_base, cpu.ecx)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    ret(cpu, mem, 4)
}

// Deactivation and motion.

/// Change the deactivator at `+0x54` to the kind in the argument: 1 shares
/// the fixed one, 2 makes a new spatial one.
fn set_deactivator(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x311690 => {
            cpu.eax = mem.u32(cpu.fs_base)?;
            push(cpu, mem, u32::MAX)?;
            push(cpu, mem, 0x37_586b)?;
            push(cpu, mem, cpu.eax)?;
            mem.set_u32(cpu.fs_base, cpu.esp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.ecx = at(mem, cpu.edi, 0x54)?;
            test(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                cpu.eax = mem.u32(cpu.ecx)?;
                return call_virtual(cpu, mem, cpu.eax, 0x1c, 0x3116b9);
            }
            change_deactivator(cpu, mem)
        }
        0x3116b9 => {
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax == cpu.esi {
                leave_deactivator(cpu, mem)
            } else {
                change_deactivator(cpu, mem)
            }
        }
        0x3116e0 => {
            set_half(mem, cpu.eax.wrapping_add(4), 0x60)?;
            set_stack(cpu, mem, 0x18, cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.eax;
            set_stack(cpu, mem, 0x14, 0)?;
            call(cpu, mem, NEW_DEACTIVATOR, 0x3116fa)
        }
        0x3116fa => {
            cpu.esi = cpu.eax;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.edi;
            set_stack(cpu, mem, 0x14, u32::MAX)?;
            call(cpu, mem, SET_DEACTIVATOR, 0x31170c)
        }
        0x31170c => {
            let references = cpu.esi.wrapping_add(6);
            step_word(cpu, mem, references, false)?;
            let left = half(mem, references)?;
            sub_flags(cpu, left, 0, 16);
            if left != 0 {
                return leave_deactivator(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            call(cpu, mem, RELEASE_REFERENCE, 0x31171d)
        }
        0x31171d => {
            cpu.esp = add(cpu, cpu.esp, 4);
            test8(cpu, cpu.eax);
            if cpu.eax & 0xff == 0 {
                cpu.eax = mem.u32(cpu.esi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.esi;
                return call_virtual(cpu, mem, cpu.eax, 0, 0x311745);
            }
            set_half(mem, cpu.esi.wrapping_add(6), 1)?;
            cpu.ecx = stack(cpu, mem, 8)?;
            mem.set_u32(cpu.fs_base, cpu.ecx)?;
            finish_deactivator(cpu, mem)
        }
        0x311745 => {
            cpu.ecx = stack(cpu, mem, 8)?;
            mem.set_u32(cpu.fs_base, cpu.ecx)?;
            finish_deactivator(cpu, mem)
        }
        0x311777 => {
            cpu.esp = add(cpu, cpu.esp, 4);
            test8(cpu, cpu.eax);
            if cpu.eax & 0xff == 0 {
                cpu.edx = mem.u32(cpu.esi)?;
                push(cpu, mem, 1)?;
                cpu.ecx = cpu.esi;
                return call_virtual(cpu, mem, cpu.edx, 0, 0x31178e);
            }
            set_half(mem, cpu.esi.wrapping_add(6), 1)?;
            share_fixed(cpu, mem)
        }
        _ => share_fixed(cpu, mem),
    }
}

fn change_deactivator(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.esi;
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax != 0 {
            return leave_deactivator(cpu, mem);
        }
        cpu.ecx = mem.u32(MEMORY)?;
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, 0x26)?;
        push(cpu, mem, 0x60)?;
        return call_virtual(cpu, mem, cpu.edx, 0x10, 0x3116e0);
    }
    step_word(cpu, mem, FIXED_REFERENCES, true)?;
    cpu.esi = at(mem, cpu.edi, 0x54)?;
    test(cpu, cpu.esi);
    if cpu.esi != 0 {
        let references = cpu.esi.wrapping_add(6);
        step_word(cpu, mem, references, false)?;
        let left = half(mem, references)?;
        sub_flags(cpu, left, 0, 16);
        if left == 0 {
            push(cpu, mem, cpu.esi)?;
            return call(cpu, mem, RELEASE_REFERENCE, 0x311777);
        }
    }
    share_fixed(cpu, mem)
}

fn share_fixed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    put(mem, cpu.edi, 0x54, FIXED_MOTION)?;
    leave_deactivator(cpu, mem)
}

fn leave_deactivator(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 8)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.fs_base, cpu.ecx)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    ret(cpu, mem, 4)
}

/// The released paths restore the frame head first.
fn finish_deactivator(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    ret(cpu, mem, 4)
}

/// Set the motion's largest rotation per step from the shape's extent about
/// its centre of mass.
fn set_delta_angle(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x3117b0 {
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = cpu.esp;
        cpu.esp = and(cpu, cpu.esp, 0xffff_fff0);
        cpu.esp = sub(cpu, cpu.esp, 0x3c);
        push(cpu, mem, cpu.esi)?;
        cpu.edx = esp(cpu, 0x20);
        push(cpu, mem, cpu.edx)?;
        cpu.esi = cpu.ecx;
        cpu.ecx = at(mem, cpu.esi, 0xc)?;
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, 0)?;
        push(cpu, mem, IDENTITY_TRANSFORM)?;
        return call_virtual(cpu, mem, cpu.eax, 0x18, 0x3117d0);
    }
    load_ps(cpu, mem, 0x3117d0, 2, esp(cpu, 0x30))?;
    load_ps(cpu, mem, 0x3117d5, 1, esp(cpu, 0x20))?;
    cpu.esi = at(mem, cpu.esi, 0x3c)?;
    cpu.xmm[0] = cpu.xmm[2];
    sse(cpu, 0x3117e0, SseOp::SubPs, 0, 1)?;
    sse(cpu, 0x3117e3, SseOp::MulPs, 0, 0)?;
    cpu.xmm[3] = cpu.xmm[0];
    shufps(cpu, 3, 0, 0x55);
    cpu.xmm[4] = cpu.xmm[0];
    sse(cpu, 0x3117f0, SseOp::AddSs, 3, 0)?;
    shufps(cpu, 4, 0, 0xaa);
    cpu.xmm[0] = cpu.xmm[4];
    sse(cpu, 0x3117fb, SseOp::AddSs, 0, 3)?;
    load_ps(cpu, mem, 0x3117ff, 3, cpu.esi.wrapping_add(0x20))?;
    store_ps(cpu, mem, 0x311803, 0, esp(cpu, 0x10))?;
    sse(cpu, 0x311808, SseOp::SqrtSs, 0, 0)?;
    store_ss(cpu, mem, 0, esp(cpu, 0x10))?;
    load_ps(cpu, mem, 0x311812, 0, esp(cpu, 0x10))?;
    sse(cpu, 0x311817, SseOp::AddPs, 1, 2)?;
    cpu.eax = esp(cpu, 0xc);
    store_ss(cpu, mem, 0, cpu.eax)?;
    x87(cpu, mem, 0x311822, &[0xd9, 0x44, 0x24, 0x0c])?;
    x87(cpu, mem, 0x311826, &[0xd8, 0x0d, 0xbc, 0xdb, 0x45, 0x00])?;
    set_stack(cpu, mem, 8, 0x3f00_0000)?;
    load_ss(cpu, mem, 0, esp(cpu, 8))?;
    cpu.xmm[2] = cpu.xmm[0];
    shufps(cpu, 2, 0, 0);
    cpu.xmm[0] = cpu.xmm[2];
    sse(cpu, 0x311844, SseOp::MulPs, 0, 1)?;
    sse(cpu, 0x311847, SseOp::SubPs, 0, 3)?;
    sse(cpu, 0x31184a, SseOp::MulPs, 0, 0)?;
    cpu.xmm[1] = cpu.xmm[0];
    shufps(cpu, 1, 0, 0x55);
    cpu.xmm[2] = cpu.xmm[0];
    sse(cpu, 0x311857, SseOp::AddSs, 1, 0)?;
    shufps(cpu, 2, 0, 0xaa);
    cpu.xmm[0] = cpu.xmm[2];
    sse(cpu, 0x311862, SseOp::AddSs, 0, 1)?;
    store_ps(cpu, mem, 0x311866, 0, esp(cpu, 0x10))?;
    sse(cpu, 0x31186b, SseOp::SqrtSs, 0, 0)?;
    store_ss(cpu, mem, 0, esp(cpu, 0x10))?;
    load_ps(cpu, mem, 0x311875, 0, esp(cpu, 0x10))?;
    cpu.ecx = esp(cpu, 8);
    store_ss(cpu, mem, 0, cpu.ecx)?;
    x87(cpu, mem, 0x311882, &[0xd8, 0x44, 0x24, 0x08])?;
    x87(cpu, mem, 0x311886, &[0xd9, 0x5e, 0x0c])?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    ret(cpu, mem, 0)
}

/// Call the factory for the replacement of the motion in `ebx`, with the
/// mass `0x183df0` left in ST0 and the type just read into `kind`.
fn call_factory(cpu: &mut CpuAbi, mem: &mut Guest, kind: u32, store: u32, resume: u32) -> Step {
    push(cpu, mem, cpu.ecx)?;
    x87(cpu, mem, store, &[0xd9, 0x1c, 0x24])?;
    cpu.ecx = cpu.ebx.wrapping_add(0x30);
    cpu.edi = cpu.ebx.wrapping_add(0xb0);
    push(cpu, mem, kind)?;
    call(cpu, mem, CREATE_MOTION, resume)
}

/// Ask the motion in `ebx` for its inertia, into the frame's buffer.
fn ask_inertia(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.ebx = at(mem, cpu.esi, 0x3c)?;
    let table = mem.u32(cpu.ebx)?;
    let buffer = esp(cpu, 0x40);
    if resume == 0x311f2d {
        (cpu.edx, cpu.eax) = (table, buffer);
    } else {
        (cpu.eax, cpu.ecx) = (table, buffer);
    }
    push(cpu, mem, buffer)?;
    cpu.ecx = cpu.ebx;
    call_virtual(cpu, mem, table, 0x24, resume)
}

/// Ask `0x183df0` for the inverse of the inverse mass at `ebx + 0x20`.
fn ask_mass(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    let value = cpu.ebx.wrapping_add(0x20);
    if resume == 0x311f3d {
        cpu.ecx = value;
        push(cpu, mem, value)?;
        cpu.edx = esp(cpu, 0x44);
        push(cpu, mem, cpu.edx)?;
    } else {
        cpu.edx = value;
        push(cpu, mem, value)?;
        cpu.eax = esp(cpu, 0x44);
        push(cpu, mem, cpu.eax)?;
    }
    cpu.ecx = cpu.ebx;
    call(cpu, mem, INVERSE_VALUE, resume)
}

/// `0x311e40(this; type)`: replace the body's motion with one of the new
/// type and move it between the simulation and its fixed island.
fn set_motion_type(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x311e40 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            cpu.esp = and(cpu, cpu.esp, 0xffff_fff0);
            enter(cpu, mem, 0x37_594e)?;
            cpu.esp = sub(cpu, cpu.esp, 0x68);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = at(mem, cpu.esi, 0x3c)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.edi)?;
            call_virtual(cpu, mem, cpu.eax, 0x18, 0x311e6b)
        }
        0x311e6b => {
            cpu.ebx = at(mem, cpu.ebp, 8)?;
            cmp(cpu, cpu.eax, cpu.ebx);
            set_stack(cpu, mem, 0x24, cpu.eax)?;
            if cpu.eax == cpu.ebx {
                return leave_motion_type(cpu, mem);
            }
            // Whether the new type and the old one are simulated.
            cmp(cpu, cpu.ebx, 7);
            let mut simulated = false;
            if cpu.ebx != 7 {
                cmp(cpu, cpu.ebx, 6);
                set_byte(mem, esp(cpu, 0x1b), 1)?;
                simulated = cpu.ebx != 6;
            }
            if !simulated {
                set_byte(mem, esp(cpu, 0x1b), 0)?;
            }
            cmp(cpu, cpu.eax, 7);
            let mut was_simulated = false;
            if cpu.eax != 7 {
                cmp(cpu, cpu.eax, 6);
                set_byte(mem, esp(cpu, 0x1a), 1)?;
                was_simulated = cpu.eax != 6;
            }
            if !was_simulated {
                set_byte(mem, esp(cpu, 0x1a), 0)?;
            }
            let new = u32::from(mem.u8(esp(cpu, 0x1b))?);
            set_low(&mut cpu.eax, new);
            test8(cpu, new);
            if new != 0 {
                let old = u32::from(mem.u8(esp(cpu, 0x1a))?);
                set_low(&mut cpu.eax, old);
                test8(cpu, old);
                if old == 0 {
                    cpu.ecx = at(mem, cpu.esi, 0x3c)?;
                    return call(cpu, mem, WORLD_ISLAND, 0x311eba);
                }
            }
            lock_constraints(cpu, mem)
        }
        0x311eba => {
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                leave_motion_type(cpu, mem)
            } else {
                lock_constraints(cpu, mem)
            }
        }
        0x311ed4 => {
            test(cpu, cpu.edi);
            set_stack(cpu, mem, 0x7c, 0)?;
            if cpu.edi == 0 {
                return replace_motion(cpu, mem);
            }
            let old = stack(cpu, mem, 0x24)?;
            cmp(cpu, old, 7);
            if old == 7 {
                cpu.ecx = esp(cpu, 0x2c);
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, cpu.esi)?;
                cpu.ecx = cpu.edi;
                return call(cpu, mem, DETACH_CONSTRAINTS, 0x311ef4);
            }
            unregister(cpu, mem)
        }
        0x311ef4 => unregister(cpu, mem),
        0x311f01 => replace_motion(cpu, mem),
        0x311f2d => ask_mass(cpu, mem, 0x311f3d),
        0x311f3d => {
            cpu.eax = at(mem, cpu.ebp, 8)?;
            call_factory(cpu, mem, cpu.eax, 0x311f41, 0x311f53)
        }
        0x311f53 => {
            cpu.edx = mem.u32(cpu.ebx)?;
            cpu.esp = add(cpu, cpu.esp, 0x10);
            cpu.edi = cpu.eax;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.ebx;
            call_virtual(cpu, mem, cpu.edx, 0x78, 0x311f60)
        }
        0x311f60 => {
            cpu.eax = at(mem, cpu.ebx, 0x14)?;
            put(mem, cpu.edi, 0x14, cpu.eax)?;
            cpu.ecx = at(mem, cpu.ebx, 0x18)?;
            put(mem, cpu.edi, 0x18, cpu.ecx)?;
            put(mem, cpu.esi, 0x3c, cpu.edi)?;
            cpu.edx = mem.u32(cpu.ebx)?;
            push(cpu, mem, 1)?;
            cpu.ecx = cpu.ebx;
            call_virtual(cpu, mem, cpu.edx, 0, 0x311f77)
        }
        0x311f8a => {
            put(mem, cpu.esi, 0x3c, cpu.eax)?;
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = cpu.eax;
            call_virtual(cpu, mem, cpu.edx, 0x18, 0x311f94)
        }
        0x311f94 => {
            cmp(cpu, cpu.eax, cpu.ebx);
            if cpu.eax != cpu.ebx {
                cmp(cpu, cpu.ebx, 1);
                if cpu.ebx != 1 {
                    return ask_inertia(cpu, mem, 0x311fac);
                }
            }
            adopt_state(cpu, mem)
        }
        0x311fac => ask_mass(cpu, mem, 0x311fbc),
        0x311fbc => {
            cpu.edx = at(mem, cpu.ebp, 8)?;
            call_factory(cpu, mem, cpu.edx, 0x311fc0, 0x311fd2)
        }
        0x311fd2 => {
            cpu.ecx = at(mem, cpu.ebx, 0x14)?;
            put(mem, cpu.eax, 0x14, cpu.ecx)?;
            cpu.edx = at(mem, cpu.ebx, 0x18)?;
            put(mem, cpu.eax, 0x18, cpu.edx)?;
            cpu.esp = add(cpu, cpu.esp, 0x10);
            put(mem, cpu.esi, 0x3c, cpu.eax)?;
            cpu.eax = mem.u32(cpu.ebx)?;
            push(cpu, mem, 1)?;
            cpu.ecx = cpu.ebx;
            call_virtual(cpu, mem, cpu.eax, 0, 0x311fec)
        }
        0x311fec => {
            cpu.edi = stack(cpu, mem, 0x20)?;
            cpu.ebx = at(mem, cpu.ebp, 8)?;
            adopt_state(cpu, mem)
        }
        0x311ffe => {
            cpu.eax = mem.u32(cpu.edi)?;
            push(cpu, mem, 0)?;
            cpu.ecx = cpu.edi;
            call_virtual(cpu, mem, cpu.eax, 0x7c, 0x312007)
        }
        0x312007 => {
            cpu.edx = mem.u32(cpu.edi)?;
            push(cpu, mem, 1)?;
            cpu.ecx = cpu.edi;
            call_virtual(cpu, mem, cpu.edx, 0, 0x31200f)
        }
        0x312026 => {
            cmp(cpu, cpu.ebx, 7);
            set_stack(cpu, mem, 0x28, cpu.eax)?;
            set_half(mem, cpu.eax.wrapping_add(4), 0xd0)?;
            cpu.ecx = at(mem, cpu.esi, 0x3c)?;
            cpu.edx = cpu.ecx.wrapping_add(0x30);
            cpu.ecx = add(cpu, cpu.ecx, 0xb0);
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            let (state, constructor, resume) = if cpu.ebx == 7 {
                (1, FIXED_KIND_MOTION, 0x312052)
            } else {
                (2, KEYFRAMED_MOTION, 0x312071)
            };
            set_byte(mem, esp(cpu, 0x84), state)?;
            call(cpu, mem, constructor, resume)
        }
        0x312052 | 0x312071 => {
            cpu.edi = cpu.eax;
            let old = u32::from(mem.u8(esp(cpu, 0x1a))?);
            set_low(&mut cpu.eax, old);
            test8(cpu, old);
            set_byte(mem, esp(cpu, 0x7c), 0)?;
            if old != 0 {
                cpu.eax = at(mem, cpu.esi, 0x3c)?;
                cpu.edx = mem.u32(cpu.edi)?;
                push(cpu, mem, cpu.eax)?;
                cpu.ecx = cpu.edi;
                return call_virtual(cpu, mem, cpu.edx, 0x7c, 0x31208b);
            }
            cpu.ebx = at(mem, cpu.esi, 0x3c)?;
            cpu.ecx = cpu.ebx;
            set_stack(cpu, mem, 0x20, cpu.ebx)?;
            call(cpu, mem, WORLD_ISLAND, 0x31209e)
        }
        0x31208b => {
            put(mem, cpu.esi, 0x3c, cpu.edi)?;
            finish_motion(cpu, mem)
        }
        0x31209e => {
            test(cpu, cpu.eax);
            if cpu.eax == 0 {
                return drop_old(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            set_stack(cpu, mem, 0x28, cpu.eax)?;
            call(cpu, mem, WORLD_ISLAND, 0x3120af)
        }
        0x3120af => {
            push(cpu, mem, cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x2c)?;
            cpu.ecx = cpu.ebx;
            call_virtual(cpu, mem, cpu.eax, 0x78, 0x3120b9)
        }
        0x3120b9 => {
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = cpu.ebx;
            set_stack(cpu, mem, 0x28, cpu.eax)?;
            call(cpu, mem, WORLD_ISLAND, 0x3120c6)
        }
        0x3120c6 => {
            push(cpu, mem, cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x2c)?;
            cpu.ecx = cpu.edi;
            call_virtual(cpu, mem, cpu.eax, 0x7c, 0x3120d0)
        }
        0x3120d0 => drop_old(cpu, mem),
        0x3120df => {
            cpu.ebx = at(mem, cpu.ebp, 8)?;
            finish_motion(cpu, mem)
        }
        0x312110 => register(cpu, mem),
        0x31211d => free_constraints(cpu, mem),
        0x31200f => finish_motion(cpu, mem),
        0x311f77 => {
            cpu.ebx = at(mem, cpu.ebp, 8)?;
            finish_motion(cpu, mem)
        }
        _ => leave_motion_type(cpu, mem),
    }
}

fn lock_constraints(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = at(mem, cpu.esi, 8)?;
    push(cpu, mem, 0x10)?;
    cpu.ecx = esp(cpu, 0x30);
    set_stack(cpu, mem, 0x20, cpu.edi)?;
    call(cpu, mem, NEW_ARRAY, 0x311ed4)
}

fn unregister(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cmp(cpu, cpu.ebx, 7);
    if cpu.ebx == 7 {
        push(cpu, mem, cpu.esi)?;
        cpu.ecx = cpu.edi;
        return call(cpu, mem, UNREGISTER_DEACTIVATION, 0x311f01);
    }
    replace_motion(cpu, mem)
}

fn replace_motion(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let new = u32::from(mem.u8(esp(cpu, 0x1b))?);
    set_low(&mut cpu.eax, new);
    test8(cpu, new);
    if new == 0 {
        cpu.ecx = mem.u32(MEMORY)?;
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, 0x29)?;
        push(cpu, mem, 0xd0)?;
        return call_virtual(cpu, mem, cpu.eax, 0x10, 0x312026);
    }
    let old = u32::from(mem.u8(esp(cpu, 0x1a))?);
    set_low(&mut cpu.eax, old);
    test8(cpu, old);
    if old == 0 {
        cpu.edi = at(mem, cpu.esi, 0x3c)?;
        cpu.ecx = cpu.edi;
        set_stack(cpu, mem, 0x20, cpu.edi)?;
        return call(cpu, mem, WORLD_ISLAND, 0x311f8a);
    }
    cmp(cpu, cpu.ebx, 1);
    if cpu.ebx == 1 {
        return place_motion(cpu, mem);
    }
    ask_inertia(cpu, mem, 0x311f2d)
}

fn adopt_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = at(mem, cpu.esi, 0x3c)?;
    cpu.edx = mem.u32(cpu.edi)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.edi;
    call_virtual(cpu, mem, cpu.edx, 0x78, 0x311ffe)
}

fn drop_old(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    test(cpu, cpu.ebx);
    put(mem, cpu.esi, 0x3c, cpu.edi)?;
    if cpu.ebx != 0 {
        cpu.eax = mem.u32(cpu.ebx)?;
        push(cpu, mem, 1)?;
        cpu.ecx = cpu.ebx;
        return call_virtual(cpu, mem, cpu.eax, 0, 0x3120df);
    }
    cpu.ebx = at(mem, cpu.ebp, 8)?;
    finish_motion(cpu, mem)
}

/// `0x3120e2`: recover the world, then place the new motion.
fn finish_motion(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = stack(cpu, mem, 0x1c)?;
    place_motion(cpu, mem)
}

fn place_motion(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = at(mem, cpu.esi, 0x3c)?;
    cpu.eax = add(cpu, cpu.eax, 0x60);
    cmp(cpu, cpu.ebx, 7);
    set_low(&mut cpu.ecx, u32::from(cpu.ebx == 7));
    test(cpu, cpu.edi);
    put(mem, cpu.esi, 0x14, cpu.eax)?;
    set_byte(mem, cpu.esi.wrapping_add(0x40), cpu.ecx)?;
    if cpu.edi == 0 {
        return free_constraints(cpu, mem);
    }
    let old = stack(cpu, mem, 0x24)?;
    cmp(cpu, old, 7);
    if old == 7 {
        cpu.edx = esp(cpu, 0x2c);
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.ecx = cpu.edi;
        return call(cpu, mem, ATTACH_CONSTRAINTS, 0x312110);
    }
    register(cpu, mem)
}

fn register(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cmp(cpu, cpu.ebx, 7);
    if cpu.ebx == 7 {
        push(cpu, mem, cpu.esi)?;
        cpu.ecx = cpu.edi;
        return call(cpu, mem, REGISTER_DEACTIVATION, 0x31211d);
    }
    free_constraints(cpu, mem)
}

fn free_constraints(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = esp(cpu, 0x2c);
    set_stack(cpu, mem, 0x7c, u32::MAX)?;
    call(cpu, mem, FREE_ARRAY, 0x31212e)
}

fn leave_motion_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 0x74)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.set_u32(cpu.fs_base, cpu.ecx)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

/// Apply a rigid body cinfo: motion type first, then position, rotation,
/// velocities, material, filter, deactivator and solver settings.
fn update_from_cinfo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x312150 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0xc)?;
            cpu.eax = mem.u8(cpu.edi.wrapping_add(0xb4))? as i8 as u32;
            push(cpu, mem, cpu.eax)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, SET_MOTION_TYPE, 0x312165)
        }
        0x312165 => {
            cpu.ecx = at(mem, cpu.esi, 0x3c)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            call_virtual(cpu, mem, cpu.edx, 0x18, 0x31216d)
        }
        0x31216d => {
            cmp(cpu, cpu.eax, 7);
            if cpu.eax == 7 {
                return solver_settings(cpu, mem);
            }
            ask_active(cpu, mem, 0x312182)
        }
        0x312182 => wake(cpu, mem, 0x312195, set_position),
        0x312195 => set_position(cpu, mem),
        0x3121a1 => ask_active(cpu, mem, 0x3121ad),
        0x3121ad => wake(cpu, mem, 0x3121c0, set_rotation),
        0x3121c0 => set_rotation(cpu, mem),
        0x3121cc => {
            cpu.ecx = at(mem, cpu.esi, 0x3c)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            call_virtual(cpu, mem, cpu.edx, 0x18, 0x3121d4)
        }
        0x3121d4 => {
            cmp(cpu, cpu.eax, 6);
            if cpu.eax == 6 {
                return material(cpu, mem);
            }
            set_velocity(cpu, mem, 0x60, 0x2c, 0x3121e5)
        }
        0x3121e5 => set_velocity(cpu, mem, 0x90, 0x3c, 0x3121f4),
        0x3121f4 => {
            cpu.ecx = at(mem, cpu.esi, 0x3c)?;
            cpu.edx = at(mem, cpu.edi, 0xa0)?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.edx)?;
            call_virtual(cpu, mem, cpu.eax, 0x1c, 0x312203)
        }
        0x312203 => material(cpu, mem),
        0x31222f => {
            cmp(cpu, cpu.eax, cpu.ebx);
            let same = cpu.eax == cpu.ebx;
            cpu.ebx = pop(cpu, mem)?;
            if same {
                solver_settings(cpu, mem)
            } else {
                deactivator(cpu, mem)
            }
        }
        _ => solver_settings(cpu, mem),
    }
}

fn ask_active(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    let answer = esp(cpu, 0xc);
    if resume == 0x312182 {
        cpu.eax = answer;
        push(cpu, mem, cpu.eax)?;
    } else {
        cpu.ecx = answer;
        push(cpu, mem, cpu.ecx)?;
    }
    cpu.ecx = cpu.esi;
    call(cpu, mem, IS_ACTIVE, resume)
}

/// Wake an inactive body in a world before changing it.
fn wake(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    resume: u32,
    then: fn(&mut CpuAbi, &mut Guest) -> Step,
) -> Step {
    let active = u32::from(mem.u8(cpu.eax)?);
    sub_flags(cpu, active, 0, 8);
    if active == 0 {
        cpu.eax = at(mem, cpu.esi, 0x44)?;
        test(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.ecx = cpu.esi;
            return call(cpu, mem, FORCE_ACTIVATE, resume);
        }
    }
    then(cpu, mem)
}

fn set_position(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = at(mem, cpu.esi, 0x3c)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = cpu.edi.wrapping_add(0x40);
    push(cpu, mem, cpu.eax)?;
    call_virtual(cpu, mem, cpu.edx, 0x50, 0x3121a1)
}

fn set_rotation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = at(mem, cpu.esi, 0x3c)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = cpu.edi.wrapping_add(0x50);
    push(cpu, mem, cpu.eax)?;
    call_virtual(cpu, mem, cpu.edx, 0x54, 0x3121cc)
}

fn set_velocity(cpu: &mut CpuAbi, mem: &mut Guest, field: u32, slot: u32, resume: u32) -> Step {
    cpu.ecx = at(mem, cpu.esi, 0x3c)?;
    cpu.eax = mem.u32(cpu.ecx)?;
    cpu.edx = cpu.edi.wrapping_add(field);
    push(cpu, mem, cpu.edx)?;
    call_virtual(cpu, mem, cpu.eax, slot, resume)
}

fn material(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = at(mem, cpu.esi, 0x3c)?;
    cpu.ecx = at(mem, cpu.edi, 0xa4)?;
    put(mem, cpu.eax, 0x14, cpu.ecx)?;
    cpu.edx = at(mem, cpu.esi, 0x3c)?;
    cpu.eax = at(mem, cpu.edi, 0xa8)?;
    put(mem, cpu.edx, 0x18, cpu.eax)?;
    cpu.ecx = at(mem, cpu.esi, 0x54)?;
    test(cpu, cpu.ecx);
    if cpu.ecx != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u8(cpu.edi.wrapping_add(0xb5))? as i8 as u32;
        return call_virtual(cpu, mem, cpu.edx, 0x1c, 0x31222f);
    }
    deactivator(cpu, mem)
}

fn deactivator(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u8(cpu.edi.wrapping_add(0xb5))? as i8 as u32;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.esi;
    call(cpu, mem, SET_DEACTIVATOR_TYPE, 0x312243)
}

fn solver_settings(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = at(mem, cpu.edi, 0xac)?;
    put(mem, cpu.esi, 0x4c, cpu.ecx)?;
    cpu.edx = at(mem, cpu.edi, 0xb0)?;
    cpu.edi = pop(cpu, mem)?;
    put(mem, cpu.esi, 0x50, cpu.edx)?;
    cpu.esi = pop(cpu, mem)?;
    ret(cpu, mem, 4)
}

#[cfg(test)]
mod tests;
