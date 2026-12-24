//! AI reference frames (points relative to a pathfinding reference) and joint
//! behaviours, as native Rust. Guest memory is read and written in the retail
//! order, registers and flags are left as the original leaves them, and every
//! guest callee and behaviour callback is still called.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::events::GuestException;
use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:ai-frame";
pub(crate) const NAME: &str = "AI reference frame and joint behaviour";

const OBJECTS: u32 = 0x4e0300;
const STRUCTURE: u32 = 0x4e0348;
const SCENARIO: u32 = 0x4e0350;
/// 100 references of 16 bytes: object, area, two station bytes.
const REFERENCES: u32 = 0x4f93a0;
const ACTORS: u32 = 0x4f55f0;
const JOINTS: u32 = 0x502424;
const TIME: u32 = 0x510c54;
/// Behaviour definitions, by behaviour type.
const BEHAVIOURS: u32 = 0x46eeb8;
const NO_PROPOSAL: u32 = 0x470fdc;
const FARTHEST: u32 = 0x44aed4;
/// Station offsets as vertex indices, three words for each side.
const LOCAL_STATIONS: u32 = 0x440b94;
const WORLD_STATIONS: u32 = 0x440bb8;
/// `n / 26`, for the number of nodes a model stores.
const DIVIDE_26: u32 = 0x4ec4_ec4f;

const CHKSTK: u32 = 0x320560;
const OBJECTS_IN_RADIUS: u32 = 0x2960e0;
const SURFACE_UNDER: u32 = 0x1efb40;
const TO_LOCAL: u32 = 0x142570;
const TO_WORLD: u32 = 0x142640;
const INVERSE_POINT: u32 = 0x142700;
const INVERSE_VECTOR: u32 = 0x1427f0;
const JOINT_OF_CLUMP: u32 = 0x16b840;
const DELETE_JOINT: u32 = 0x16ba40;

const ADD_OBJECT: u32 = 0x2101d0;
const COLLECT: u32 = 0x210280;
const SURFACE: u32 = 0x210310;
const FORGET: u32 = 0x2103d0;
const MAKE_LOCAL: u32 = 0x210420;
const POSITION_TO_WORLD: u32 = 0x2104b0;
const VECTOR_TO_WORLD: u32 = 0x2105b0;
const POSITION_TO_LOCAL: u32 = 0x210690;
const VECTOR_TO_LOCAL: u32 = 0x210770;
const RESOLVE: u32 = 0x210850;
const STATION_LOCAL: u32 = 0x210d10;
const STATION_WORLD: u32 = 0x210d60;
const START: u32 = 0x26e3d0;
const ALLOCATE_INVITATION: u32 = 0x26e9c0;
const ACCEPTED: u32 = 0x26e600;
const INVITE: u32 = 0x26ea10;
const INVITE_ALL: u32 = 0x26ec20;
const DECLINE: u32 = 0x26ed40;
const REMOVE: u32 = 0x26edb0;
const COUNT: u32 = 0x26ef40;
const TRIM: u32 = 0x26ef70;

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
    resumes: &'static [u32],
    /// The direct callees. Behaviour callbacks are indirect.
    calls: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    calls: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        calls,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(ADD_OBJECT, 171, 0x351a7bc445179530, add_object, &[], &[]),
    site(COLLECT, 132, 0xfe457dae61db54f7, collect, &[0x21028a, 0x2102a1, 0x2102f2], &[CHKSTK, OBJECTS_IN_RADIUS, ADD_OBJECT]),
    site(SURFACE, 192, 0xf09da0782968e7ed, surface, &[0x2103a3], &[SURFACE_UNDER]),
    site(FORGET, 65, 0xc07f04f05dbbe51e, forget, &[], &[]),
    site(MAKE_LOCAL, 138, 0x3f3beea89a2aa871, make_local, &[0x21044e, 0x21047c], &[SURFACE, POSITION_TO_LOCAL]),
    site(POSITION_TO_WORLD, 242, 0x7d783b99fb70886c, position_to_world, &[0x21052c, 0x210546], &[STATION_WORLD, TO_LOCAL]),
    site(VECTOR_TO_WORLD, 223, 0x840b5da5e1cacc14, vector_to_world, &[0x210627, 0x210642], &[STATION_WORLD, TO_WORLD]),
    site(POSITION_TO_LOCAL, 223, 0x0e953b350f61c34c, position_to_local, &[0x21070b, 0x21071d], &[INVERSE_POINT, STATION_LOCAL]),
    site(VECTOR_TO_LOCAL, 218, 0x7570be12ad240f30, vector_to_local, &[0x2107ea, 0x2107fc], &[INVERSE_VECTOR, STATION_LOCAL]),
    site(RESOLVE, 67, 0xaf90f7977e1dae1a, resolve, &[0x210865], &[POSITION_TO_WORLD]),
    site(0x2108a0, 198, 0xee8cb15ac1b26ddf, area_of_surface, &[], &[]),
    site(0x210970, 192, 0x9fa17ba47300623c, distance, &[0x2109d3, 0x2109de], &[RESOLVE]),
    site(0x210a30, 133, 0xe70654f828d067d6, distance_squared, &[0x210a67, 0x210a72], &[RESOLVE]),
    site(0x210ac0, 148, 0xf51e950f561c6d43, distance_to_point, &[0x210b06], &[RESOLVE]),
    site(0x210b60, 115, 0x00ed836489a527c1, distance_squared_to_point, &[0x210b94], &[RESOLVE]),
    site(0x210be0, 162, 0xd20377064f4a9f22, difference, &[0x210c30, 0x210c3f, 0x210c4a], &[VECTOR_TO_WORLD, RESOLVE]),
    site(0x210c90, 120, 0x5db0cba6ae657018, difference_from_point, &[0x210cd5], &[RESOLVE]),
    site(STATION_LOCAL, 67, 0xc9fda689d2bd625a, station_local, &[], &[]),
    site(STATION_WORLD, 67, 0x25cc65acce7e284e, station_world, &[], &[]),
    site(START, 220, 0x11628e9630b7447f, start, &[0x26e414, 0x26e449], &[COUNT, TRIM]),
    site(0x26e4b0, 333, 0xb41dbd0132c19909, propose, &[0x26e4d9, 0x26e58f, 0x26e5bb, 0x26e5f1], &[INVITE_ALL, ACCEPTED]),
    site(0x26e650, 113, 0x146c82dc3ee3d8c2, begin, &[0x26e694, 0x26e6a8], &[START]),
    site(0x26e6d0, 59, 0x08053aaace260d53, notify_update, &[0x26e707], &[]),
    site(0x26e710, 59, 0x5751aa269c53d83f, notify_end, &[0x26e747], &[]),
    site(0x26e750, 333, 0xc5472e74e48ff35b, repropose, &[0x26e779, 0x26e82f, 0x26e85b, 0x26e891], &[INVITE_ALL, ACCEPTED]),
    site(0x26e8a0, 151, 0x51453d854f737600, continue_behaviour, &[0x26e8fb, 0x26e923], &[START]),
    site(0x26e940, 115, 0xa82deb3a7b508300, create_joint, &[0x26e96f], &[JOINT_OF_CLUMP]),
    site(ALLOCATE_INVITATION, 70, 0x62841908337624bc, allocate_invitation, &[], &[]),
    site(INVITE, 195, 0x759cb6306d322b72, invite, &[0x26eaa9, 0x26eac8], &[DECLINE]),
    site(0x26eae0, 132, 0xdd475d06168cc4a3, add_participant, &[0x26eaf2], &[INVITE]),
    site(0x26eb70, 170, 0x85f6b993887b9e3e, invite_replacing, &[0x26ebce], &[INVITE]),
    site(INVITE_ALL, 151, 0x8067ccf84f65d4c7, invite_all, &[0x26ec74], &[INVITE]),
    site(0x26ecc0, 115, 0x250aac237342c6d4, accept, &[], &[]),
    site(DECLINE, 103, 0xa37774dd84f6ba4c, decline, &[], &[]),
    site(REMOVE, 140, 0x5d178813c1cb34e0, remove, &[0x26ee33], &[DECLINE]),
    site(0x26ee40, 254, 0x9d1ad5ba419a61a2, leave, &[0x26eee4], &[ALLOCATE_INVITATION, DELETE_JOINT]),
    site(COUNT, 36, 0x3bb8245cd18e1333, count, &[], &[]),
    site(TRIM, 238, 0xf0ae599fd9ecc3ee, trim, &[0x26efed, 0x26f04f], &[DECLINE, REMOVE]),
    site(0x26f060, 93, 0xf6dfe7d28618bfbc, has_pending_invitation, &[], &[]),
    site(0x26f0c0, 140, 0x096fc12c8710f83e, next_invitation, &[], &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown AI function at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI function or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected AI function at {entry:#x}"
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

// Instructions whose flags or memory accesses need more than a line.

fn invalid(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 16);
}

/// The flags of `test a, a` or a logical result.
fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

fn test16(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u16 as i16 as u32);
}

fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn minus_one(c: &mut CpuAbi) -> u32 {
    logic_flags(c, u32::MAX);
    u32::MAX
}

/// Run an instruction that leaves CF as it was.
fn keep_carry(c: &mut CpuAbi, f: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    f(c);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(c, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

fn dec16(c: &mut CpuAbi, a: u16) -> u16 {
    keep_carry(c, |c| sub_flags(c, a.into(), 1, 16));
    a.wrapping_sub(1)
}

fn inc16(c: &mut CpuAbi, a: u16) -> u16 {
    let r = a.wrapping_add(1);
    keep_carry(c, |c| {
        test16(c, r.into());
        c.eflags |= u32::from((a ^ 1 ^ r) & 0x10) | u32::from(a == 0x7fff) << 11;
        c.eflags_defined |= 0x10;
    });
    r
}

/// CF and OF for a multiply that did or did not fit; the rest undefined.
fn multiply_flags(c: &mut CpuAbi, over: bool) {
    c.eflags &= !0x8d5;
    if over {
        c.eflags |= 0x801;
    }
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x801;
}

fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let (r, over) = (a as i32).overflowing_mul(b as i32);
    multiply_flags(c, over);
    r as u32
}

fn shl(c: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let r = a << count;
    let carry = a >> (32 - count) & 1;
    logic_flags(c, r);
    c.eflags |= carry;
    if count == 1 {
        c.eflags |= (r >> 31 ^ carry) << 11;
    } else {
        c.eflags_defined &= !0x800;
    }
    r
}

/// `movsx r32, r/m16`.
fn sx(v: u32) -> u32 {
    v as u16 as i16 as u32
}

/// `lea r, [r+r*2]`.
fn triple(v: u32) -> u32 {
    v.wrapping_mul(3)
}

/// `[base + index*scale + offset]`.
fn at(base: u32, index: u32, scale: u32, offset: u32) -> u32 {
    base.wrapping_add(index.wrapping_mul(scale))
        .wrapping_add(offset)
}

fn set_low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

fn set_word(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

fn word(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u16::from_le_bytes(m.read(addr)?).into())
}

fn store_word(m: &mut Guest, addr: u32, v: u32) -> Result<(), GuestFault> {
    m.write(addr, (v as u16).to_le_bytes())
}

/// Preserve the loaded register even if the corresponding store faults.
fn copy_word(m: &mut Guest, from: u32, to: u32, register: &mut u32) -> Result<(), GuestFault> {
    *register = m.u32(from)?;
    m.set_u32(to, *register)
}

/// `movss xmm, [addr]`.
fn load(c: &mut CpuAbi, m: &Guest, register: usize, addr: u32) -> Result<(), GuestFault> {
    let v = m.u32(addr)?;
    c.xmm[register] = u128::from(v).to_le_bytes();
    Ok(())
}

/// `movss [addr], xmm`.
fn store(c: &CpuAbi, m: &mut Guest, addr: u32, register: usize) -> Result<(), GuestFault> {
    let [a, b, d, e, ..] = c.xmm[register];
    m.write(addr, [a, b, d, e])
}

fn low(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// A scalar SSE instruction into `xmm[register]`.
fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, operand: u32) -> Result<(), Trap> {
    let a = u128::from_le_bytes(c.xmm[register]);
    let r = ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()])
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
    c.xmm[register] = r.to_le_bytes();
    Ok(())
}

struct Operands<'a> {
    m: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.m.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    // The only store here is `fistp`'s dword.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.m.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// One x87 instruction at `pc`, with its memory operand's address.
fn x87(
    c: &mut CpuAbi,
    m: &mut Guest,
    pc: u32,
    bytes: &[u8],
    operand: Option<u32>,
) -> Result<(), Trap> {
    if c.x87.status & 0x80 != 0 {
        return Err(Trap::Exception(
            pc,
            GuestException::FpError {
                status: c.x87.status,
            },
        ));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.map_or(Trap::Unmodelled(pc), Trap::Memory));
    }
    interp.x87.instruction_pointer = pc;
    interp.x87.instruction_selector = GUEST_CS;
    interp.x87.opcode = u16::from(bytes[0] & 7) << 8 | u16::from(bytes[1]);
    if let Some(address) = operand {
        interp.x87.data_pointer = address;
        interp.x87.data_selector = GUEST_DS;
    }
    let after = lifted::cpu::from_interp(&interp);
    c.x87 = after.x87;
    c.eflags = after.eflags;
    c.eflags_defined = after.eflags_defined;
    Ok(())
}

/// The pathfinding area a biped or vehicle carries, in `ax`, if it has one.
fn object_area(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    let kind = m.u8(c.eax.wrapping_add(0xaa))?;
    set_low(&mut c.ecx, kind);
    sub_flags(c, kind.into(), 6, 8);
    let offset = if kind == 6 {
        0x130
    } else {
        sub_flags(c, kind.into(), 7, 8);
        if kind != 7 {
            return Ok(false);
        }
        0x1d4
    };
    let area = word(m, c.eax.wrapping_add(offset))?;
    set_word(&mut c.eax, area);
    test16(c, c.eax);
    Ok(c.eax as i16 >= 0)
}

/// `0x2101d0`: point the area's references at the object `edx`.
fn add_object(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
    push(c, m, c.esi)?;
    c.esi = c.eax;
    c.eax = and(c, c.edx, 0xffff);
    c.eax = triple(c.eax);
    c.eax = m.u32(at(c.ecx, c.eax, 4, 8))?;
    if object_area(c, m)? {
        push(c, m, c.edi)?;
        c.edi = sx(c.eax);
        let areas = m.u32(c.esi.wrapping_add(0x30))?;
        cmp(c, c.edi, areas);
        if (c.edi as i32) < areas as i32 {
            c.ecx = m.u32(c.esi.wrapping_add(0x34))?;
            c.edi = imul(c, c.edi, 0x1c);
            let flags = m.u8(c.edi.wrapping_add(c.ecx))?;
            set_low(&mut c.eax, flags);
            c.edi = add(c, c.edi, c.ecx);
            test8(c, u32::from(flags & 1));
            if flags & 1 != 0 {
                c.eax = m.u32(c.edi.wrapping_add(0x14))?;
                c.esi = zero(c);
                test(c, c.eax);
                if c.eax as i32 > 0 {
                    claim_references(c, m)?;
                }
            }
        }
        c.edi = pop(c, m)?;
    }
    set_low(&mut c.eax, 0);
    test8(c, 0);
    c.esi = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

fn claim_references(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(REFERENCES)?;
    c.eax = zero(c);
    loop {
        c.ecx = m.u32(c.edi.wrapping_add(0x18))?;
        c.ecx = at(c.ecx, c.eax, 4, 0);
        c.eax = sx(word(m, c.ecx)?);
        c.eax = shl(c, c.eax, 4);
        c.eax = add(c, c.eax, c.ebp);
        store_word(m, c.eax.wrapping_add(6), c.esi)?;
        m.set_u32(c.eax, c.edx)?;
        let near = m.u8(c.ecx.wrapping_add(2))?;
        set_low(&mut c.ebx, near);
        m.set_u8(c.eax.wrapping_add(0xa), near)?;
        let far = m.u8(c.ecx.wrapping_add(3))?;
        set_low(&mut c.ecx, far);
        c.esi = inc(c, c.esi);
        m.set_u8(c.eax.wrapping_add(0xb), far)?;
        c.ecx = m.u32(c.edi.wrapping_add(0x14))?;
        c.eax = sx(c.esi);
        cmp(c, c.eax, c.ecx);
        if c.eax as i32 >= c.ecx as i32 {
            break;
        }
    }
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(())
}

/// `0x210280`: rebuild the references from the objects of the scenario.
fn collect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        COLLECT => {
            c.eax = 0x1f40;
            Ok(m.call(c, CHKSTK, 0x21028a)?)
        }
        0x21028a => {
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = m.u32(SCENARIO)?;
            push(c, m, c.edi)?;
            push(c, m, 0x7d0)?;
            c.ebx = c.esp.wrapping_add(0x10);
            Ok(m.call(c, OBJECTS_IN_RADIUS, 0x2102a1)?)
        }
        0x2102a1 => {
            c.edi = c.eax;
            c.eax = m.u32(STRUCTURE)?;
            c.ecx = m.u32(c.eax.wrapping_add(0xc4))?;
            c.ebx = zero(c);
            test(c, c.ecx);
            if c.ecx as i32 > 0 {
                c.ebx = m.u32(c.eax.wrapping_add(0xc8))?;
            }
            c.eax = m.u32(REFERENCES)?;
            c.ecx = 0x64;
            while c.ecx != 0 {
                m.set_u32(c.eax, u32::MAX)?;
                c.eax = add(c, c.eax, 0x10);
                c.ecx = dec(c, c.ecx);
            }
            test(c, c.ebx);
            if c.ebx != 0 {
                c.esi = zero(c);
                test(c, c.edi);
                if c.edi as i32 > 0 {
                    c.eax = zero(c);
                    return collect_object(c, m);
                }
            }
            collect_exit(c, m)
        }
        0x2102f2 => {
            if collect_next(c) {
                collect_object(c, m)
            } else {
                collect_exit(c, m)
            }
        }
        _ => Err(invalid(pc).into()),
    }
}

fn collect_next(c: &mut CpuAbi) -> bool {
    c.esi = inc(c, c.esi);
    c.eax = sx(c.esi);
    cmp(c, c.eax, c.edi);
    (c.eax as i32) < c.edi as i32
}

fn collect_object(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = m.u32(at(c.esp, c.eax, 4, 0xc))?;
        cmp(c, c.eax, u32::MAX);
        if c.eax != u32::MAX {
            c.edx = c.eax;
            c.eax = c.ebx;
            return Ok(m.call(c, ADD_OBJECT, 0x2102f2)?);
        }
        if !collect_next(c) {
            return collect_exit(c, m);
        }
    }
}

fn collect_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1f40);
    Ok(m.ret(c, 0)?)
}

/// `0x210310`: the pathfinding surface of a point in the object's area, in `ax`.
fn surface(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        SURFACE => surface_enter(c, m),
        0x2103a3 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                c.ebx = and(c, c.ebx, 0xff);
                c.eax = c.ebx;
                test16(c, c.eax);
                if c.eax as i16 >= 0 {
                    c.ecx = m.u32(c.edi.wrapping_add(0x14))?;
                    c.eax = sx(c.eax);
                    cmp(c, c.eax, c.ecx);
                    if (c.eax as i32) < c.ecx as i32 {
                        c.edx = m.u32(c.edi.wrapping_add(0x18))?;
                        let found = word(m, at(c.edx, c.eax, 4, 0))?;
                        set_word(&mut c.ebp, found);
                    }
                }
            }
            c.edi = pop(c, m)?;
            surface_exit(c, m)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn surface_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x14);
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebx = c.eax;
    c.eax = m.u32(STRUCTURE)?;
    push(c, m, c.esi)?;
    c.esi = c.ecx;
    c.ecx = m.u32(c.eax.wrapping_add(0xc4))?;
    c.ebp = minus_one(c);
    test(c, c.ecx);
    if c.ecx as i32 <= 0 {
        return surface_exit(c, m);
    }
    c.edx = m.u32(c.eax.wrapping_add(0xc8))?;
    test(c, c.edx);
    if c.edx == 0 {
        return surface_exit(c, m);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.eax = and(c, c.esi, 0xffff);
    c.eax = triple(c.eax);
    c.eax = m.u32(at(c.ecx, c.eax, 4, 8))?;
    if !object_area(c, m)? {
        return surface_exit(c, m);
    }
    c.ecx = m.u32(c.edx.wrapping_add(0x30))?;
    c.eax = sx(c.eax);
    cmp(c, c.eax, c.ecx);
    if c.eax as i32 >= c.ecx as i32 {
        return surface_exit(c, m);
    }
    c.ecx = m.u32(c.edx.wrapping_add(0x34))?;
    c.eax = imul(c, c.eax, 0x1c);
    c.eax = add(c, c.eax, c.ecx);
    push(c, m, c.edi)?;
    c.edi = c.eax;
    let flags = m.u8(c.edi)?;
    test8(c, u32::from(flags & 1));
    if flags & 1 != 0 {
        cmp(c, c.ebx, u32::MAX);
        if c.ebx != u32::MAX {
            push(c, m, c.esi)?;
            c.esi = c.esp.wrapping_add(0x14);
            return Ok(m.call(c, SURFACE_UNDER, 0x2103a3)?);
        }
    }
    c.edi = pop(c, m)?;
    surface_exit(c, m)
}

fn surface_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    set_word(&mut c.eax, c.ebp);
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x14);
    Ok(m.ret(c, 0)?)
}

/// `0x2103d0`: drop the references to the vehicle `edx`.
fn forget(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.eax = and(c, c.edx, 0xffff);
    c.eax = triple(c.eax);
    c.eax = m.u32(at(c.ecx, c.eax, 4, 8))?;
    let kind = m.u8(c.eax.wrapping_add(0xaa))?;
    sub_flags(c, kind.into(), 7, 8);
    if kind == 7 {
        c.eax = m.u32(REFERENCES)?;
        c.ecx = 0x64;
        while c.ecx != 0 {
            let owner = m.u32(c.eax)?;
            cmp(c, owner, c.edx);
            if owner == c.edx {
                m.set_u32(c.eax, u32::MAX)?;
            }
            c.eax = add(c, c.eax, 0x10);
            c.ecx = dec(c, c.ecx);
        }
    }
    Ok(m.ret(c, 0)?)
}

/// `0x210420`: the point `esi` in the frame of the object `ecx`, into `eax`.
fn make_local(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        MAKE_LOCAL => {
            cmp(c, c.ecx, u32::MAX);
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            if c.ecx == u32::MAX {
                copy_word(m, c.esi, c.eax, &mut c.ecx)?;
                copy_word(m, c.esi.wrapping_add(4), c.eax.wrapping_add(4), &mut c.edx)?;
                copy_word(m, c.esi.wrapping_add(8), c.eax.wrapping_add(8), &mut c.ecx)?;
                store_word(m, c.ebx.wrapping_add(0xc), 0xffff)?;
                set_low(&mut c.eax, 1);
                c.ebx = pop(c, m)?;
                return Ok(m.ret(c, 4)?);
            }
            c.eax = m.u32(c.esp.wrapping_add(8))?;
            push(c, m, c.edi)?;
            Ok(m.call(c, SURFACE, 0x21044e)?)
        }
        0x21044e => {
            c.edi = c.eax;
            cmp16(c, c.edi, 0xffff);
            if c.edi as u16 == 0xffff {
                c.eax = m.u32(c.esi)?;
                c.edx = c.ebx;
                m.set_u32(c.edx, c.eax)?;
                c.ecx = m.u32(c.esi.wrapping_add(4))?;
                m.set_u32(c.edx.wrapping_add(4), c.ecx)?;
                c.eax = m.u32(c.esi.wrapping_add(8))?;
                store_word(m, c.ebx.wrapping_add(0xc), c.edi)?;
                c.edi = pop(c, m)?;
                m.set_u32(c.edx.wrapping_add(8), c.eax)?;
                set_low(&mut c.eax, 1);
                c.ebx = pop(c, m)?;
                return Ok(m.ret(c, 4)?);
            }
            c.ecx = c.esi;
            c.eax = c.edi;
            Ok(m.call(c, POSITION_TO_LOCAL, 0x21047c)?)
        }
        0x21047c => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                store_word(m, c.ebx.wrapping_add(0xc), c.edi)?;
                c.edi = pop(c, m)?;
                set_low(&mut c.eax, 1);
                c.ebx = pop(c, m)?;
                return Ok(m.ret(c, 4)?);
            }
            c.edx = m.u32(c.esi)?;
            c.ecx = c.ebx;
            m.set_u32(c.ecx, c.edx)?;
            c.eax = m.u32(c.esi.wrapping_add(4))?;
            m.set_u32(c.ecx.wrapping_add(4), c.eax)?;
            c.edx = m.u32(c.esi.wrapping_add(8))?;
            c.edi = pop(c, m)?;
            store_word(m, c.ebx.wrapping_add(0xc), 0xffff)?;
            m.set_u32(c.ecx.wrapping_add(8), c.edx)?;
            set_low(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            Ok(m.ret(c, 4)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

/// `movsx edx, word [def+0x114]; mov eax, 26⁻¹; mul edx; shr edx, 4;
/// cmp index, edx; jge`: whether the model has the node `index`.
fn has_node(c: &mut CpuAbi, m: &Guest, model: u32, index: u32) -> Result<bool, GuestFault> {
    let count = sx(word(m, model.wrapping_add(0x114))?);
    let product = u64::from(DIVIDE_26) * u64::from(count);
    c.eax = product as u32;
    c.edx = (product >> 32) as u32 >> 4;
    cmp(c, index, c.edx);
    Ok((index as i32) < c.edx as i32)
}

/// `0x2104b0`: the reference `ax` point `ebp` in the world, into `edi`.
fn position_to_world(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        POSITION_TO_WORLD => position_to_world_enter(c, m),
        0x21052c => {
            c.esi = imul(c, c.esi, 0x34);
            c.ecx = sx(word(m, c.ebx.wrapping_add(0x116))?);
            c.ecx = add(c, c.ecx, c.ebx);
            c.esi = add(c, c.esi, c.ecx);
            push(c, m, c.esi)?;
            c.edx = c.edi;
            c.eax = c.esp.wrapping_add(0x10);
            Ok(m.call(c, TO_LOCAL, 0x210546)?)
        }
        0x210546 => {
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            set_low(&mut c.eax, 1);
            c.ebp = pop(c, m)?;
            c.esp = add(c, c.esp, 0xc);
            Ok(m.ret(c, 4)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn position_to_world_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xc);
    let dl = zero(c) as u8;
    set_low(&mut c.edx, dl);
    cmp16(c, c.eax, 0xffff);
    push(c, m, c.ebp)?;
    c.ebp = m.u32(c.esp.wrapping_add(0x14))?;
    if c.eax as u16 == 0xffff {
        copy_word(m, c.ebp, c.edi, &mut c.ecx)?;
        copy_word(m, c.ebp.wrapping_add(4), c.edi.wrapping_add(4), &mut c.edx)?;
        copy_word(m, c.ebp.wrapping_add(8), c.edi.wrapping_add(8), &mut c.eax)?;
        set_low(&mut c.eax, 1);
        c.ebp = pop(c, m)?;
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 4)?);
    }
    c.ecx = sx(c.eax);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(REFERENCES)?;
    c.ecx = shl(c, c.ecx, 4);
    c.eax = m.u32(c.ecx.wrapping_add(c.ebx))?;
    c.ecx = add(c, c.ecx, c.ebx);
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        c.eax = m.u32(c.ebp)?;
        m.set_u32(c.edi, c.eax)?;
        c.ecx = m.u32(c.ebp.wrapping_add(4))?;
        m.set_u32(c.edi.wrapping_add(4), c.ecx)?;
        c.eax = m.u32(c.ebp.wrapping_add(8))?;
        c.ebx = pop(c, m)?;
        m.set_u32(c.edi.wrapping_add(8), c.eax)?;
        set_low(&mut c.eax, c.edx as u8);
        c.ebp = pop(c, m)?;
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 4)?);
    }
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = triple(c.eax);
    c.ebx = m.u32(at(c.edx, c.eax, 4, 8))?;
    let area = word(m, c.ecx.wrapping_add(6))?;
    set_word(&mut c.eax, area);
    test16(c, c.eax);
    push(c, m, c.esi)?;
    if c.eax as i16 >= 0 {
        c.esi = sx(c.eax);
        if has_node(c, m, c.ebx, c.esi)? {
            c.eax = zero(c);
            let far = m.u8(c.ecx.wrapping_add(0xb))?;
            set_low(&mut c.eax, far);
            let near = sx(m.u8(c.ecx.wrapping_add(0xa))? as i8 as u32);
            set_word(&mut c.ecx, near);
            c.edx = c.ebp;
            push(c, m, c.eax)?;
            c.eax = c.esp.wrapping_add(0x10);
            return Ok(m.call(c, STATION_WORLD, 0x21052c)?);
        }
    }
    c.edx = m.u32(c.ebp)?;
    m.set_u32(c.edi, c.edx)?;
    c.eax = m.u32(c.ebp.wrapping_add(4))?;
    m.set_u32(c.edi.wrapping_add(4), c.eax)?;
    c.ecx = m.u32(c.ebp.wrapping_add(8))?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.set_u32(c.edi.wrapping_add(8), c.ecx)?;
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    Ok(m.ret(c, 4)?)
}

/// `0x2105b0`: the reference `ax` vector `edi` in the world, into `esi`.
fn vector_to_world(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        VECTOR_TO_WORLD => vector_to_world_enter(c, m),
        0x210627 => {
            c.edx = sx(word(m, c.ebp.wrapping_add(0x116))?);
            c.ecx = c.ebx;
            c.ecx = imul(c, c.ecx, 0x34);
            c.edx = add(c, c.edx, c.ebp);
            c.ecx = add(c, c.ecx, c.edx);
            c.edx = c.esi;
            c.eax = c.esp.wrapping_add(8);
            Ok(m.call(c, TO_WORLD, 0x210642)?)
        }
        0x210642 => {
            c.ebx = pop(c, m)?;
            set_low(&mut c.eax, 1);
            c.ebp = pop(c, m)?;
            c.esp = add(c, c.esp, 0xc);
            Ok(m.ret(c, 0)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn vector_to_world_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xc);
    let dl = zero(c) as u8;
    set_low(&mut c.edx, dl);
    cmp16(c, c.eax, 0xffff);
    if c.eax as u16 == 0xffff {
        copy_word(m, c.edi, c.esi, &mut c.ecx)?;
        copy_word(m, c.edi.wrapping_add(4), c.esi.wrapping_add(4), &mut c.edx)?;
        copy_word(m, c.edi.wrapping_add(8), c.esi.wrapping_add(8), &mut c.eax)?;
        set_low(&mut c.eax, 1);
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 0)?);
    }
    c.ecx = sx(c.eax);
    push(c, m, c.ebp)?;
    c.ebp = m.u32(REFERENCES)?;
    c.ecx = shl(c, c.ecx, 4);
    c.eax = m.u32(c.ecx.wrapping_add(c.ebp))?;
    c.ecx = add(c, c.ecx, c.ebp);
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        c.eax = m.u32(c.edi)?;
        m.set_u32(c.esi, c.eax)?;
        c.ecx = m.u32(c.edi.wrapping_add(4))?;
        m.set_u32(c.esi.wrapping_add(4), c.ecx)?;
        c.eax = m.u32(c.edi.wrapping_add(8))?;
        m.set_u32(c.esi.wrapping_add(8), c.eax)?;
        set_low(&mut c.eax, c.edx as u8);
        c.ebp = pop(c, m)?;
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 0)?);
    }
    c.edx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.edx.wrapping_add(0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = triple(c.eax);
    c.ebp = m.u32(at(c.edx, c.eax, 4, 8))?;
    let area = word(m, c.ecx.wrapping_add(6))?;
    set_word(&mut c.eax, area);
    test16(c, c.eax);
    push(c, m, c.ebx)?;
    if c.eax as i16 >= 0 {
        c.ebx = sx(c.eax);
        if has_node(c, m, c.ebp, c.ebx)? {
            c.eax = zero(c);
            let far = m.u8(c.ecx.wrapping_add(0xb))?;
            set_low(&mut c.eax, far);
            let near = sx(m.u8(c.ecx.wrapping_add(0xa))? as i8 as u32);
            set_word(&mut c.ecx, near);
            c.edx = c.edi;
            push(c, m, c.eax)?;
            c.eax = c.esp.wrapping_add(0xc);
            return Ok(m.call(c, STATION_WORLD, 0x210627)?);
        }
    }
    c.eax = m.u32(c.edi)?;
    m.set_u32(c.esi, c.eax)?;
    c.ecx = m.u32(c.edi.wrapping_add(4))?;
    m.set_u32(c.esi.wrapping_add(4), c.ecx)?;
    c.edx = m.u32(c.edi.wrapping_add(8))?;
    c.ebx = pop(c, m)?;
    m.set_u32(c.esi.wrapping_add(8), c.edx)?;
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    Ok(m.ret(c, 0)?)
}

/// `0x210690`: the world point `ecx` in reference `ax`'s frame, into `ebx`.
fn position_to_local(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        POSITION_TO_LOCAL => position_to_local_enter(c, m),
        0x21070b => {
            c.ecx = zero(c);
            let far = m.u8(c.edi.wrapping_add(0xb))?;
            set_low(&mut c.ecx, far);
            c.eax = c.ebx;
            push(c, m, c.ecx)?;
            let near = sx(m.u8(c.edi.wrapping_add(0xa))? as i8 as u32);
            set_word(&mut c.ecx, near);
            Ok(m.call(c, STATION_LOCAL, 0x21071d)?)
        }
        0x21071d => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            set_low(&mut c.eax, 1);
            c.esi = pop(c, m)?;
            c.esp = add(c, c.esp, 0xc);
            Ok(m.ret(c, 0)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn position_to_local_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xc);
    push(c, m, c.esi)?;
    c.esi = c.ecx;
    let cl = zero(c) as u8;
    set_low(&mut c.ecx, cl);
    cmp16(c, c.eax, 0xffff);
    if c.eax as u16 == 0xffff {
        copy_word(m, c.esi, c.ebx, &mut c.eax)?;
        copy_word(m, c.esi.wrapping_add(4), c.ebx.wrapping_add(4), &mut c.ecx)?;
        copy_word(m, c.esi.wrapping_add(8), c.ebx.wrapping_add(8), &mut c.edx)?;
        set_low(&mut c.eax, 1);
        c.esi = pop(c, m)?;
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 0)?);
    }
    push(c, m, c.ebp)?;
    c.ebp = m.u32(REFERENCES)?;
    push(c, m, c.edi)?;
    c.edi = sx(c.eax);
    c.edi = shl(c, c.edi, 4);
    c.eax = m.u32(c.edi.wrapping_add(c.ebp))?;
    c.edi = add(c, c.edi, c.ebp);
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        copy_word(m, c.esi, c.ebx, &mut c.edx)?;
        copy_word(m, c.esi.wrapping_add(4), c.ebx.wrapping_add(4), &mut c.eax)?;
        copy_word(m, c.esi.wrapping_add(8), c.ebx.wrapping_add(8), &mut c.edx)?;
        c.edi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        set_low(&mut c.eax, c.ecx as u8);
        c.esi = pop(c, m)?;
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 0)?);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = triple(c.eax);
    c.ebp = m.u32(at(c.edx, c.eax, 4, 8))?;
    let area = word(m, c.edi.wrapping_add(6))?;
    set_word(&mut c.eax, area);
    test16(c, c.eax);
    if c.eax as i16 >= 0 {
        c.ecx = sx(c.eax);
        if has_node(c, m, c.ebp, c.ecx)? {
            c.eax = sx(word(m, c.ebp.wrapping_add(0x116))?);
            c.ecx = imul(c, c.ecx, 0x34);
            c.eax = add(c, c.eax, c.ebp);
            c.ecx = add(c, c.ecx, c.eax);
            c.edx = c.esp.wrapping_add(0xc);
            return Ok(m.call(c, INVERSE_POINT, 0x21070b)?);
        }
    }
    c.edx = m.u32(c.esi)?;
    m.set_u32(c.ebx, c.edx)?;
    c.eax = m.u32(c.esi.wrapping_add(4))?;
    m.set_u32(c.ebx.wrapping_add(4), c.eax)?;
    c.ecx = m.u32(c.esi.wrapping_add(8))?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.set_u32(c.ebx.wrapping_add(8), c.ecx)?;
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    Ok(m.ret(c, 0)?)
}

/// `0x210770`: the world vector `ebx` in reference `ax`'s frame, into `edi`.
fn vector_to_local(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        VECTOR_TO_LOCAL => vector_to_local_enter(c, m),
        0x2107ea => {
            c.ecx = zero(c);
            let far = m.u8(c.esi.wrapping_add(0xb))?;
            set_low(&mut c.ecx, far);
            c.eax = c.edi;
            push(c, m, c.ecx)?;
            let near = sx(m.u8(c.esi.wrapping_add(0xa))? as i8 as u32);
            set_word(&mut c.ecx, near);
            Ok(m.call(c, STATION_LOCAL, 0x2107fc)?)
        }
        0x2107fc => {
            c.esi = pop(c, m)?;
            set_low(&mut c.eax, 1);
            c.ebp = pop(c, m)?;
            c.esp = add(c, c.esp, 0xc);
            Ok(m.ret(c, 0)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn vector_to_local_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xc);
    let cl = zero(c) as u8;
    set_low(&mut c.ecx, cl);
    cmp16(c, c.eax, 0xffff);
    if c.eax as u16 == 0xffff {
        copy_word(m, c.ebx, c.edi, &mut c.eax)?;
        copy_word(m, c.ebx.wrapping_add(4), c.edi.wrapping_add(4), &mut c.ecx)?;
        copy_word(m, c.ebx.wrapping_add(8), c.edi.wrapping_add(8), &mut c.edx)?;
        set_low(&mut c.eax, 1);
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 0)?);
    }
    push(c, m, c.ebp)?;
    c.ebp = m.u32(REFERENCES)?;
    push(c, m, c.esi)?;
    c.esi = sx(c.eax);
    c.esi = shl(c, c.esi, 4);
    c.eax = m.u32(c.esi.wrapping_add(c.ebp))?;
    c.esi = add(c, c.esi, c.ebp);
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        copy_word(m, c.ebx, c.edi, &mut c.edx)?;
        copy_word(m, c.ebx.wrapping_add(4), c.edi.wrapping_add(4), &mut c.eax)?;
        copy_word(m, c.ebx.wrapping_add(8), c.edi.wrapping_add(8), &mut c.edx)?;
        c.esi = pop(c, m)?;
        set_low(&mut c.eax, c.ecx as u8);
        c.ebp = pop(c, m)?;
        c.esp = add(c, c.esp, 0xc);
        return Ok(m.ret(c, 0)?);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = triple(c.eax);
    c.ebp = m.u32(at(c.edx, c.eax, 4, 8))?;
    let area = word(m, c.esi.wrapping_add(6))?;
    set_word(&mut c.eax, area);
    test16(c, c.eax);
    if c.eax as i16 >= 0 {
        c.ecx = sx(c.eax);
        if has_node(c, m, c.ebp, c.ecx)? {
            c.eax = sx(word(m, c.ebp.wrapping_add(0x116))?);
            c.ecx = imul(c, c.ecx, 0x34);
            c.eax = add(c, c.eax, c.ebp);
            c.ecx = add(c, c.ecx, c.eax);
            c.edx = c.esp.wrapping_add(8);
            c.eax = c.ebx;
            return Ok(m.call(c, INVERSE_VECTOR, 0x2107ea)?);
        }
    }
    c.edx = m.u32(c.ebx)?;
    m.set_u32(c.edi, c.edx)?;
    c.eax = m.u32(c.ebx.wrapping_add(4))?;
    m.set_u32(c.edi.wrapping_add(4), c.eax)?;
    c.ecx = m.u32(c.ebx.wrapping_add(8))?;
    c.esi = pop(c, m)?;
    m.set_u32(c.edi.wrapping_add(8), c.ecx)?;
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    Ok(m.ret(c, 0)?)
}

/// `0x210850`: the world position of the reference point `esi`, into `eax`,
/// which is returned.
fn resolve(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        RESOLVE => {
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = zero(c);
            let reference = word(m, c.esi.wrapping_add(0xc))?;
            set_word(&mut c.eax, reference);
            cmp16(c, c.eax, 0xffff);
            if c.eax as u16 != 0xffff {
                push(c, m, c.esi)?;
                return Ok(m.call(c, POSITION_TO_WORLD, 0x210865)?);
            }
            c.eax = m.u32(c.esi)?;
            c.edx = c.edi;
            m.set_u32(c.edx, c.eax)?;
            c.ecx = m.u32(c.esi.wrapping_add(4))?;
            m.set_u32(c.edx.wrapping_add(4), c.ecx)?;
            c.eax = m.u32(c.esi.wrapping_add(8))?;
            m.set_u32(c.edx.wrapping_add(8), c.eax)?;
            c.eax = c.edi;
        }
        0x210865 => {
            test8(c, c.eax);
            let ok = c.eax as u8 != 0;
            c.eax = c.edi;
            if !ok {
                copy_word(m, c.esi, c.eax, &mut c.ecx)?;
                copy_word(m, c.esi.wrapping_add(4), c.eax.wrapping_add(4), &mut c.edx)?;
                copy_word(m, c.esi.wrapping_add(8), c.eax.wrapping_add(8), &mut c.ecx)?;
            }
        }
        _ => return Err(invalid(pc).into()),
    }
    c.edi = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

/// `0x2108a0`: the pathfinding entry of the area and range holding surface
/// `[esp+4]`, in `ax`.
fn area_of_surface(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(STRUCTURE)?;
    c.edx = m.u32(c.ecx.wrapping_add(0xc4))?;
    c.eax = minus_one(c);
    test(c, c.edx);
    push(c, m, c.ebp)?;
    c.ebp = m.u32(c.esp.wrapping_add(8))?;
    'exit: {
        if c.edx as i32 <= 0 {
            break 'exit;
        }
        c.edx = m.u32(c.ecx.wrapping_add(0xc8))?;
        test(c, c.edx);
        if c.edx == 0 {
            break 'exit;
        }
        test(c, c.ebp);
        if (c.ebp as i32) < 0 {
            break 'exit;
        }
        let surfaces = m.u32(c.edx)?;
        cmp(c, c.ebp, surfaces);
        if c.ebp as i32 >= surfaces as i32 {
            break 'exit;
        }
        c.ecx = m.u32(c.edx.wrapping_add(4))?;
        push(c, m, c.ebx)?;
        let flags = m.u8(at(c.ecx, c.ebp, 8, 0))?;
        test8(c, u32::from(flags & 4));
        if flags & 4 != 0 {
            c.ebx = m.u32(c.edx.wrapping_add(0x30))?;
            push(c, m, c.esi)?;
            c.esi = zero(c);
            test(c, c.ebx);
            if c.ebx as i32 > 0 {
                search_areas(c, m)?;
            }
            c.esi = pop(c, m)?;
        }
        c.ebx = pop(c, m)?;
    }
    c.ebp = pop(c, m)?;
    Ok(m.ret(c, 4)?)
}

fn search_areas(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    push(c, m, c.edi)?;
    c.edi = m.u32(c.edx.wrapping_add(0x34))?;
    c.ecx = zero(c);
    loop {
        c.ecx = imul(c, c.ecx, 0x1c);
        c.ecx = add(c, c.ecx, c.edi);
        c.edx = c.ecx;
        let flags = m.u8(c.edx)?;
        test8(c, u32::from(flags & 1));
        if flags & 1 != 0 && within(c, m, c.edx)? {
            search_ranges(c, m)?;
            break;
        }
        c.esi = inc(c, c.esi);
        c.ecx = sx(c.esi);
        cmp(c, c.ecx, c.ebx);
        if c.ecx as i32 >= c.ebx as i32 {
            break;
        }
    }
    c.edi = pop(c, m)?;
    Ok(())
}

/// Whether `ebp` is within `[record+4, record+8]`.
fn within(c: &mut CpuAbi, m: &Guest, record: u32) -> Result<bool, GuestFault> {
    let first = m.u32(record.wrapping_add(4))?;
    cmp(c, c.ebp, first);
    if (c.ebp as i32) < first as i32 {
        return Ok(false);
    }
    let last = m.u32(record.wrapping_add(8))?;
    cmp(c, c.ebp, last);
    Ok(c.ebp as i32 <= last as i32)
}

fn search_ranges(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.ebx = m.u32(c.edx.wrapping_add(0xc))?;
    c.esi = zero(c);
    test(c, c.ebx);
    if c.ebx as i32 <= 0 {
        return Ok(());
    }
    c.edi = m.u32(c.edx.wrapping_add(0x10))?;
    c.ecx = zero(c);
    loop {
        c.ecx = shl(c, c.ecx, 4);
        c.ecx = add(c, c.ecx, c.edi);
        if within(c, m, c.ecx)? {
            break;
        }
        c.esi = inc(c, c.esi);
        c.ecx = sx(c.esi);
        cmp(c, c.ecx, c.ebx);
        if c.ecx as i32 >= c.ebx as i32 {
            return Ok(());
        }
    }
    let item = word(m, c.ecx.wrapping_add(0xc))?;
    set_word(&mut c.ecx, item);
    test16(c, c.ecx);
    if (item as i16) < 0 {
        return Ok(());
    }
    c.esi = m.u32(c.edx.wrapping_add(0x14))?;
    c.ecx = sx(c.ecx);
    cmp(c, c.ecx, c.esi);
    if (c.ecx as i32) < c.esi as i32 {
        c.edx = m.u32(c.edx.wrapping_add(0x18))?;
        let found = word(m, at(c.edx, c.ecx, 4, 0))?;
        set_word(&mut c.eax, found);
    }
    Ok(())
}

/// Load `[a] - [b]` into `xmm[register]`.
fn load_difference(
    c: &mut CpuAbi,
    m: &Guest,
    pc: u32,
    register: usize,
    a: u32,
    b: u32,
) -> Result<(), Trap> {
    load(c, m, register, a)?;
    let b = m.u32(b)?;
    sse(c, pc, SseOp::SubSs, register, b)
}

/// `movaps d, s; mulss d, s`.
fn square(c: &mut CpuAbi, pc: u32, d: usize, s: usize) -> Result<(), Trap> {
    c.xmm[d] = c.xmm[s];
    sse(c, pc, SseOp::MulSs, d, low(c, s))
}

/// The end of the two distance functions: `fld [esp+4]; pop esi; fsqrt`.
fn root_and_return(c: &mut CpuAbi, m: &mut Guest, pc: u32, frame: u32) -> Step {
    store(c, m, c.esp.wrapping_add(4), 3)?;
    let operand = c.esp.wrapping_add(4);
    x87(c, m, pc, &[0xd9, 0x44, 0x24, 0x04], Some(operand))?;
    c.esi = pop(c, m)?;
    x87(c, m, pc + 5, &[0xd9, 0xfa], None)?;
    c.esp = add(c, c.esp, frame);
    Ok(m.ret(c, 0)?)
}

/// Begin a two-point function: save `esi`, and compare the two references.
fn same_reference(c: &mut CpuAbi, m: &mut Guest, other: u32) -> Result<bool, GuestFault> {
    let mine = word(m, c.esi.wrapping_add(0xc))?;
    set_word(&mut c.eax, mine);
    let theirs = word(m, other.wrapping_add(0xc))?;
    cmp16(c, mine, theirs);
    Ok(mine == theirs)
}

/// `0x210970`: the distance between the reference points `eax` and `edi`.
fn distance(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x210970 => {
            c.esp = sub(c, c.esp, 0x1c);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            if same_reference(c, m, c.edi)? {
                for (register, offset, pc) in [(0, 0, 0x210984), (2, 8, 0x21098d), (1, 4, 0x210997)]
                {
                    let a = c.edi.wrapping_add(offset);
                    let b = c.esi.wrapping_add(offset);
                    load_difference(c, m, pc, register, a, b)?;
                }
                square(c, 0x21099f, 3, 0)?;
                square(c, 0x2109a6, 0, 2)?;
                sse(c, 0x2109aa, SseOp::AddSs, 3, low(c, 0))?;
                square(c, 0x2109b1, 0, 1)?;
                sse(c, 0x2109b5, SseOp::AddSs, 3, low(c, 0))?;
                return root_and_return(c, m, 0x2109bf, 0x1c);
            }
            c.eax = c.esp.wrapping_add(0x14);
            Ok(m.call(c, RESOLVE, 0x2109d3)?)
        }
        0x2109d3 => {
            c.eax = c.esp.wrapping_add(8);
            c.esi = c.edi;
            Ok(m.call(c, RESOLVE, 0x2109de)?)
        }
        0x2109de => {
            for (register, a, b, pc) in [
                (2, 0x10, 0x1c, 0x2109e4),
                (1, 0xc, 0x18, 0x2109f0),
                (0, 8, 0x14, 0x2109fc),
            ] {
                let (a, b) = (c.esp.wrapping_add(a), c.esp.wrapping_add(b));
                load_difference(c, m, pc, register, a, b)?;
            }
            square(c, 0x210a05, 3, 2)?;
            square(c, 0x210a0c, 2, 1)?;
            c.xmm[1] = c.xmm[0];
            sse(c, 0x210a13, SseOp::AddSs, 3, low(c, 2))?;
            sse(c, 0x210a17, SseOp::MulSs, 1, low(c, 0))?;
            sse(c, 0x210a1b, SseOp::AddSs, 3, low(c, 1))?;
            root_and_return(c, m, 0x210a25, 0x1c)
        }
        _ => Err(invalid(pc).into()),
    }
}

/// `movaps x3, x2; mulss x3, x2; mulss x0, x0; movaps x2, x1; addss x0, x3;
/// mulss x2, x1; addss x0, x2`, then return the squared length in `xmm0`.
fn squared_and_return(c: &mut CpuAbi, m: &mut Guest, pc: u32, frame: u32) -> Step {
    square(c, pc, 3, 2)?;
    sse(c, pc + 4, SseOp::MulSs, 0, low(c, 0))?;
    c.xmm[2] = c.xmm[1];
    sse(c, pc + 11, SseOp::AddSs, 0, low(c, 3))?;
    sse(c, pc + 15, SseOp::MulSs, 2, low(c, 1))?;
    sse(c, pc + 19, SseOp::AddSs, 0, low(c, 2))?;
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, frame);
    Ok(m.ret(c, 0)?)
}

/// `0x210a30`: the squared distance between the points `eax` and `edi`.
fn distance_squared(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x210a30 => {
            c.esp = sub(c, c.esp, 0x18);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            if same_reference(c, m, c.edi)? {
                for i in 0..3 {
                    load(c, m, i, c.edi.wrapping_add(4 * i as u32))?;
                }
                for (i, pc) in [0x210a4e, 0x210a52, 0x210a57].into_iter().enumerate() {
                    let b = m.u32(c.esi.wrapping_add(4 * i as u32))?;
                    sse(c, pc, SseOp::SubSs, i, b)?;
                }
                return squared_and_return(c, m, 0x210a99, 0x18);
            }
            c.eax = c.esp.wrapping_add(0x10);
            Ok(m.call(c, RESOLVE, 0x210a67)?)
        }
        0x210a67 => {
            c.eax = c.esp.wrapping_add(4);
            c.esi = c.edi;
            Ok(m.call(c, RESOLVE, 0x210a72)?)
        }
        0x210a72 => {
            for (register, offset) in [(1, 4), (2, 8), (0, 0xc)] {
                load(c, m, register, c.esp.wrapping_add(offset))?;
            }
            for (register, offset, pc) in [
                (1, 0x10, 0x210a84),
                (2, 0x14, 0x210a8a),
                (0, 0x18, 0x210a90),
            ] {
                let b = m.u32(c.esp.wrapping_add(offset))?;
                sse(c, pc, SseOp::SubSs, register, b)?;
            }
            squared_and_return(c, m, 0x210a99, 0x18)
        }
        _ => Err(invalid(pc).into()),
    }
}

/// `0x210ac0`: the distance from the reference point `eax` to the point `edi`.
fn distance_to_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x210ac0 => {
            c.esp = sub(c, c.esp, 0x10);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            let reference = word(m, c.esi.wrapping_add(0xc))?;
            cmp16(c, reference, 0xffff);
            if reference != 0xffff {
                c.eax = c.esp.wrapping_add(8);
                return Ok(m.call(c, RESOLVE, 0x210b06)?);
            }
            for (register, offset, pc) in [(0, 0, 0x210ad1), (2, 8, 0x210ada), (1, 4, 0x210ae4)] {
                let a = c.edi.wrapping_add(offset);
                let b = c.esi.wrapping_add(offset);
                load_difference(c, m, pc, register, a, b)?;
            }
            square(c, 0x210aec, 3, 0)?;
            square(c, 0x210af3, 0, 2)?;
            sse(c, 0x210af7, SseOp::AddSs, 3, low(c, 0))?;
        }
        0x210b06 => {
            for (register, offset, slot, pc) in [
                (2, 8, 0x10, 0x210b0b),
                (0, 0, 8, 0x210b15),
                (1, 4, 0xc, 0x210b20),
            ] {
                let a = c.edi.wrapping_add(offset);
                let b = c.esp.wrapping_add(slot);
                load_difference(c, m, pc, register, a, b)?;
            }
            square(c, 0x210b29, 3, 2)?;
            square(c, 0x210b30, 2, 0)?;
            sse(c, 0x210b34, SseOp::AddSs, 3, low(c, 2))?;
        }
        _ => return Err(invalid(pc).into()),
    }
    square(c, 0x210b3b, 0, 1)?;
    sse(c, 0x210b3f, SseOp::AddSs, 3, low(c, 0))?;
    root_and_return(c, m, 0x210b49, 0x10)
}

/// `0x210b60`: the squared distance from the reference point `eax` to `edi`.
fn distance_squared_to_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x210b60 => {
            c.esp = sub(c, c.esp, 0xc);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            let reference = word(m, c.esi.wrapping_add(0xc))?;
            cmp16(c, reference, 0xffff);
            if reference != 0xffff {
                c.eax = c.esp.wrapping_add(4);
                return Ok(m.call(c, RESOLVE, 0x210b94)?);
            }
            for i in 0..3 {
                load(c, m, i, c.edi.wrapping_add(4 * i as u32))?;
            }
            for (i, pc) in [0x210b7b, 0x210b7f, 0x210b84].into_iter().enumerate() {
                let b = m.u32(c.esi.wrapping_add(4 * i as u32))?;
                sse(c, pc, SseOp::SubSs, i, b)?;
            }
        }
        0x210b94 => {
            for (register, offset) in [(1, 0), (2, 4), (0, 8)] {
                load(c, m, register, c.edi.wrapping_add(offset))?;
            }
            for (register, offset, pc) in [(1, 4, 0x210ba2), (2, 8, 0x210ba8), (0, 0xc, 0x210bae)] {
                let b = m.u32(c.esp.wrapping_add(offset))?;
                sse(c, pc, SseOp::SubSs, register, b)?;
            }
        }
        _ => return Err(invalid(pc).into()),
    }
    squared_and_return(c, m, 0x210bb7, 0xc)
}

/// `0x210be0`: the vector from the reference point `ecx` to `ebx`, into `eax`.
fn difference(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x210be0 => {
            c.esp = sub(c, c.esp, 0x18);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ecx;
            c.edi = c.eax;
            if !same_reference(c, m, c.ebx)? {
                c.eax = c.esp.wrapping_add(0x14);
                return Ok(m.call(c, RESOLVE, 0x210c3f)?);
            }
            for (offset, pc) in [(0, 0x210bf7), (4, 0x210c04)] {
                let a = c.ebx.wrapping_add(offset);
                load_difference(c, m, pc, 0, a, c.esi.wrapping_add(offset))?;
                store(c, m, c.edi.wrapping_add(offset), 0)?;
            }
            load_difference(
                c,
                m,
                0x210c13,
                0,
                c.ebx.wrapping_add(8),
                c.esi.wrapping_add(8),
            )?;
            c.eax = zero(c);
            store(c, m, c.edi.wrapping_add(8), 0)?;
            let reference = word(m, c.esi.wrapping_add(0xc))?;
            set_word(&mut c.eax, reference);
            cmp16(c, c.eax, 0xffff);
            if reference != 0xffff {
                c.esi = c.edi;
                return Ok(m.call(c, VECTOR_TO_WORLD, 0x210c30)?);
            }
        }
        0x210c30 => {}
        0x210c3f => {
            c.eax = c.esp.wrapping_add(8);
            c.esi = c.ebx;
            return Ok(m.call(c, RESOLVE, 0x210c4a)?);
        }
        0x210c4a => {
            for (offset, pc) in [(0, 0x210c50), (4, 0x210c60), (8, 0x210c71)] {
                let a = c.esp.wrapping_add(8 + offset);
                let b = c.esp.wrapping_add(0x14 + offset);
                load_difference(c, m, pc, 0, a, b)?;
                store(c, m, c.edi.wrapping_add(offset), 0)?;
            }
        }
        _ => return Err(invalid(pc).into()),
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x18);
    Ok(m.ret(c, 0)?)
}

/// `0x210c90`: the vector from the point `ebx` to the reference point `eax`,
/// negated as the retail code has it: `point - ebx`, into `edi`.
fn difference_from_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let from = match pc {
        0x210c90 => {
            c.esp = sub(c, c.esp, 0xc);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            let reference = word(m, c.esi.wrapping_add(0xc))?;
            cmp16(c, reference, 0xffff);
            if reference != 0xffff {
                c.eax = c.esp.wrapping_add(4);
                return Ok(m.call(c, RESOLVE, 0x210cd5)?);
            }
            c.esi
        }
        0x210cd5 => c.esp.wrapping_add(4),
        _ => return Err(invalid(pc).into()),
    };
    let subtract = if pc == 0x210c90 {
        [0x210ca1, 0x210cae, 0x210cbd]
    } else {
        [0x210cdb, 0x210ce9, 0x210cf9]
    };
    for (offset, pc) in [0, 4, 8].into_iter().zip(subtract) {
        let a = from.wrapping_add(offset);
        load_difference(c, m, pc, 0, a, c.ebx.wrapping_add(offset))?;
        store(c, m, c.edi.wrapping_add(offset), 0)?;
    }
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    Ok(m.ret(c, 0)?)
}

/// The vertex of the pair of station `cx` and side `[esp+4]`, into `eax`.
fn station(c: &mut CpuAbi, m: &mut Guest, table: u32) -> Step {
    push(c, m, c.esi)?;
    c.esi = m.u8(c.esp.wrapping_add(8))?.into();
    c.ecx = sx(c.ecx);
    c.ecx = at(c.esi, c.ecx, 2, 0);
    c.ecx = triple(c.ecx);
    c.ecx = shl(c, c.ecx, 1);
    c.esi = sx(word(m, c.ecx.wrapping_add(table + 4))?);
    load(c, m, 0, at(c.edx, c.esi, 4, 0))?;
    c.esi = sx(word(m, c.ecx.wrapping_add(table + 2))?);
    c.ecx = sx(word(m, c.ecx.wrapping_add(table))?);
    load(c, m, 1, at(c.edx, c.esi, 4, 0))?;
    c.edx = m.u32(at(c.edx, c.ecx, 4, 0))?;
    m.set_u32(c.eax, c.edx)?;
    store(c, m, c.eax.wrapping_add(4), 1)?;
    store(c, m, c.eax.wrapping_add(8), 0)?;
    c.esi = pop(c, m)?;
    Ok(m.ret(c, 4)?)
}

fn station_local(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    station(c, m, LOCAL_STATIONS)
}

fn station_world(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    station(c, m, WORLD_STATIONS)
}

/// `0x26e3d0`: advance the joint of the instance `edi` and say whether it
/// runs.
fn start(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        START => start_enter(c, m),
        0x26e414 => {
            let at = c.edi.wrapping_add(0x16);
            let previous = word(m, at)? as u16;
            store_word(m, at, previous.wrapping_sub(1).into())?;
            dec16(c, previous);
            let waited = word(m, at)?;
            cmp16(c, waited, 0);
            if waited as i16 > 0 {
                test16(c, c.eax);
                if c.eax as u16 != 0 {
                    return start_check(c, m);
                }
            }
            let need = word(m, c.esi.wrapping_add(0x7c))?;
            set_word(&mut c.ecx, need);
            let minimum = word(m, c.esp.wrapping_add(0x14))?;
            cmp16(c, c.ecx, minimum);
            if (c.ecx as i16) < minimum as i16 {
                store_word(m, c.esi.wrapping_add(2), 3)?;
                c.ebx &= !0xff;
                test8(c, 0);
                return start_check(c, m);
            }
            c.edx = sx(c.eax);
            c.eax = m.u32(c.esp.wrapping_add(0x18))?;
            c.ecx = sx(c.ecx);
            c.ecx = add(c, c.ecx, c.edx);
            c.edx = sx(c.eax);
            cmp(c, c.ecx, c.edx);
            if c.ecx as i32 >= c.edx as i32 {
                push(c, m, c.eax)?;
                push(c, m, c.ebp)?;
                return Ok(m.call(c, TRIM, 0x26e449)?);
            }
            start_running(c, m)
        }
        0x26e449 => start_running(c, m),
        _ => Err(invalid(pc).into()),
    }
}

fn start_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(JOINTS)?;
    c.edx = m.u32(c.eax.wrapping_add(0x44))?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = m.u32(c.esp.wrapping_add(0xc))?;
    push(c, m, c.esi)?;
    c.esi = c.ebp;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0xbc);
    c.eax = sx(word(m, c.esi.wrapping_add(c.edx).wrapping_add(2))?);
    c.esi = add(c, c.esi, c.edx);
    cmp(c, c.eax, 3);
    set_low(&mut c.ebx, 1);
    match c.eax {
        0 => {
            let ready = m.u8(c.edi.wrapping_add(0xc))?;
            set_low(&mut c.eax, ready);
            test8(c, ready.into());
            if ready != 0 {
                c.ecx = c.esi;
                return Ok(m.call(c, COUNT, 0x26e414)?);
            }
            c.eax = sx(word(m, c.edi.wrapping_add(0x18))?);
            c.eax = triple(c.eax);
            let status = word(m, at(c.esi, c.eax, 4, 8))?;
            cmp16(c, status, 2);
            if status == 2 {
                c.ebx &= !0xff;
                test8(c, 0);
            }
            start_check(c, m)
        }
        1 => start_check(c, m),
        2 | 3 => {
            // Both jump-table entries go straight to XOR BL,BL at 26e487.
            c.ebx &= !0xff;
            test8(c, 0);
            start_exit(c, m)
        }
        _ => start_exit(c, m),
    }
}

fn start_running(c: &mut CpuAbi, m: &mut Guest) -> Step {
    store_word(m, c.esi.wrapping_add(2), 1)?;
    start_check(c, m)
}

fn start_check(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let waiting = word(m, c.edi.wrapping_add(0x14))?;
    cmp16(c, waiting, 0);
    if waiting == 0 {
        let ready = m.u8(c.edi.wrapping_add(0xc))?;
        set_low(&mut c.eax, ready);
        test8(c, ready.into());
        if ready == 0 {
            c.eax = sx(word(m, c.edi.wrapping_add(0x18))?);
            c.ecx = triple(c.eax);
            let status = word(m, at(c.esi, c.ecx, 4, 8))?;
            cmp16(c, status, 2);
            if status == 2 {
                c.ebx &= !0xff;
                test8(c, 0);
            }
        }
    }
    start_exit(c, m)
}

fn start_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let state = word(m, c.esi.wrapping_add(2))?;
    set_word(&mut c.edx, state);
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    set_low(&mut c.eax, c.ebx as u8);
    store_word(m, c.edi.wrapping_add(0x14), c.edx)?;
    c.ebx = pop(c, m)?;
    Ok(m.ret(c, 0xc)?)
}

/// Where `0x26e4b0` and `0x26e750` differ: the behaviour's proposal callback,
/// wait limit and timeout, and their resumes and x87 instructions.
struct Proposal {
    entry: u32,
    callback: u32,
    limit: u32,
    seconds: u32,
    resumes: [u32; 4],
    first_fld: u32,
    second_fld: u32,
}

/// `0x26e4b0`: ask the behaviour whether to start, and invite for it.
fn propose(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    proposal(
        &Proposal {
            entry: 0x26e4b0,
            callback: 0x60,
            limit: 0x64,
            seconds: 0x68,
            resumes: [0x26e4d9, 0x26e58f, 0x26e5bb, 0x26e5f1],
            first_fld: 0x26e52d,
            second_fld: 0x26e555,
        },
        pc,
        c,
        m,
    )
}

/// `0x26e750`: the same for a joint that is already running.
fn repropose(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    proposal(
        &Proposal {
            entry: 0x26e750,
            callback: 0x58,
            limit: 0x5c,
            seconds: 0x60,
            resumes: [0x26e779, 0x26e82f, 0x26e85b, 0x26e891],
            first_fld: 0x26e7cd,
            second_fld: 0x26e7f5,
        },
        pc,
        c,
        m,
    )
}

fn proposal(p: &Proposal, pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let [eligible, proposed, invited, accepted] = p.resumes;
    if pc == p.entry {
        c.esp = sub(c, c.esp, 0x1c);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(c.esp.wrapping_add(0x34))?;
        c.eax = sx(word(m, c.edi)?);
        c.ebp = m.u32(at(BEHAVIOURS, c.eax, 4, 0))?;
        c.eax = m.u32(c.ebp.wrapping_add(0x4c))?;
        test(c, c.eax);
        m.set_u8(c.esp.wrapping_add(0x13), 1)?;
        if c.eax == 0 {
            return refuse(c, m);
        }
        c.ebx = m.u32(c.esp.wrapping_add(0x30))?;
        push(c, m, c.edi)?;
        push(c, m, c.ebx)?;
        Ok(m.call(c, c.eax, eligible)?)
    } else if pc == eligible {
        c.esi = c.eax;
        cmp(c, c.esi, u32::MAX);
        if c.esi == u32::MAX {
            return refuse(c, m);
        }
        let ready = m.u8(c.edi.wrapping_add(0xc))?;
        set_low(&mut c.eax, ready);
        test8(c, ready.into());
        if ready == 0 {
            return proposal_exit(c, m);
        }
        ask(p, proposed, c, m)
    } else if pc == proposed {
        c.edx = sx(word(m, c.ebp.wrapping_add(p.limit))?);
        c.ecx = sx(c.eax);
        c.ecx = inc(c, c.ecx);
        cmp(c, c.ecx, c.edx);
        let enough = c.ecx as i32 >= c.edx as i32;
        set_low(&mut c.ebx, enough.into());
        test8(c, c.ebx);
        m.set_u8(c.esp.wrapping_add(0x13), enough.into())?;
        if !enough {
            c.edx = m.u32(c.esp.wrapping_add(0x30))?;
            push(c, m, c.edi)?;
            push(c, m, c.edx)?;
            return Ok(m.call(c, ACCEPTED, accepted)?);
        }
        c.ecx = m.u32(c.esp.wrapping_add(0x30))?;
        let deadline = word(m, c.esp.wrapping_add(0x34))?;
        set_word(&mut c.eax, deadline);
        push(c, m, c.ecx)?;
        c.ebx = c.esp.wrapping_add(0x24);
        store_word(m, c.edi.wrapping_add(0x16), c.eax)?;
        Ok(m.call(c, INVITE_ALL, invited)?)
    } else if pc == invited {
        proposal_exit(c, m)
    } else if pc == accepted {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        set_low(&mut c.eax, c.ebx as u8);
        c.ebx = pop(c, m)?;
        c.esp = add(c, c.esp, 0x1c);
        Ok(m.ret(c, 8)?)
    } else {
        Err(invalid(pc).into())
    }
}

fn refuse(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1c);
    Ok(m.ret(c, 8)?)
}

/// `cvtsi2ss x0, ticks; mulss x0, seconds`, rounded by `fld; fistp`.
fn ticks(p: &Proposal, fld: u32, rate: u32, c: &mut CpuAbi, m: &mut Guest) -> Result<(), Trap> {
    sse(c, fld - 0xf, SseOp::Cvtsi2ss, 0, rate)?;
    let seconds = m.u32(c.ebp.wrapping_add(p.seconds))?;
    sse(c, fld - 0xb, SseOp::MulSs, 0, seconds)?;
    Ok(())
}

fn round(fld: u32, c: &mut CpuAbi, m: &mut Guest) -> Result<(), Trap> {
    let source = c.esp.wrapping_add(0x34);
    store(c, m, source, 0)?;
    x87(c, m, fld, &[0xd9, 0x44, 0x24, 0x34], Some(source))?;
    let to = c.esp.wrapping_add(0x14);
    x87(c, m, fld + 4, &[0xdb, 0x5c, 0x24, 0x14], Some(to))
}

/// Call the behaviour with the joint's deadline.
fn ask(p: &Proposal, resume: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(TIME)?;
    c.edx = sx(word(m, c.eax.wrapping_add(2))?);
    c.ecx = zero(c);
    m.set_u32(c.esp.wrapping_add(0x20), c.ecx)?;
    m.set_u32(c.esp.wrapping_add(0x24), c.ecx)?;
    sse(c, p.first_fld - 0x23, SseOp::Cvtsi2ss, 0, c.edx)?;
    let seconds = m.u32(c.ebp.wrapping_add(p.seconds))?;
    sse(c, p.first_fld - 0x1f, SseOp::MulSs, 0, seconds)?;
    m.set_u32(c.esp.wrapping_add(0x18), 5)?;
    m.set_u32(c.esp.wrapping_add(0x1c), u32::MAX)?;
    m.set_u32(c.esp.wrapping_add(0x28), c.ecx)?;
    round(p.first_fld, c, m)?;
    c.edx = m.u32(c.esp.wrapping_add(0x14))?;
    c.ecx = 2;
    cmp(c, c.edx, c.ecx);
    if c.edx as i32 > 2 {
        c.ecx = sx(word(m, c.eax.wrapping_add(2))?);
        ticks(p, p.second_fld, c.ecx, c, m)?;
        round(p.second_fld, c, m)?;
        c.edx = m.u32(c.esp.wrapping_add(0x14))?;
        m.set_u32(c.esp.wrapping_add(0x34), c.edx)?;
    } else {
        m.set_u32(c.esp.wrapping_add(0x34), c.ecx)?;
    }
    c.edx = m.u32(c.eax.wrapping_add(8))?;
    c.eax = m.u32(c.esp.wrapping_add(0x34))?;
    let kind = word(m, c.edi)?;
    set_word(&mut c.ecx, kind);
    c.edx = add(c, c.edx, c.eax);
    c.eax = c.esp.wrapping_add(0x18);
    push(c, m, c.eax)?;
    push(c, m, c.edi)?;
    push(c, m, c.esi)?;
    push(c, m, c.ebx)?;
    m.set_u32(c.esp.wrapping_add(0x34), c.esi)?;
    store_word(m, c.esp.wrapping_add(0x30), c.ecx)?;
    m.set_u32(c.esp.wrapping_add(0x38), c.edx)?;
    let callback = m.u32(c.ebp.wrapping_add(p.callback))?;
    Ok(m.call(c, callback, resume)?)
}

/// Copy the joint's state to the instance and return whether it was proposed.
fn proposal_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(JOINTS)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
    let proposed = m.u8(c.esp.wrapping_add(0x13))?;
    set_low(&mut c.eax, proposed);
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0xbc);
    let state = word(m, c.esi.wrapping_add(c.ecx).wrapping_add(2))?;
    set_word(&mut c.edx, state);
    store_word(m, c.edi.wrapping_add(0x14), c.edx)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x1c);
    Ok(m.ret(c, 8)?)
}

/// `0x26e650`: start the joint and run the behaviour's begin callback.
fn begin(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26e650 => {
            c.ecx = m.u32(JOINTS)?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(c.ecx.wrapping_add(0x44))?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(c.esp.wrapping_add(0x18))?;
            c.edx = sx(word(m, c.edi)?);
            c.eax = m.u32(c.edi.wrapping_add(0x10))?;
            c.ebp = m.u32(at(BEHAVIOURS, c.edx, 4, 0))?;
            c.esi = c.eax;
            c.ecx = zero(c);
            let minimum = word(m, c.ebp.wrapping_add(0x66))?;
            set_word(&mut c.ecx, minimum);
            c.esi = and(c, c.esi, 0xffff);
            c.edx = zero(c);
            c.esi = imul(c, c.esi, 0xbc);
            let limit = word(m, c.ebp.wrapping_add(0x64))?;
            set_word(&mut c.edx, limit);
            push(c, m, c.ecx)?;
            c.esi = add(c, c.esi, c.ebx);
            set_low(&mut c.ebx, 0);
            test8(c, 0);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            Ok(m.call(c, START, 0x26e694)?)
        }
        0x26e694 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                set_low(&mut c.eax, c.ebx as u8);
                c.ebx = pop(c, m)?;
                return Ok(m.ret(c, 8)?);
            }
            c.ebp = m.u32(c.ebp.wrapping_add(0x54))?;
            test(c, c.ebp);
            if c.ebp == 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                set_low(&mut c.eax, 1);
                c.ebx = pop(c, m)?;
                return Ok(m.ret(c, 8)?);
            }
            c.eax = m.u32(c.esp.wrapping_add(0x14))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            Ok(m.call(c, c.ebp, 0x26e6a8)?)
        }
        0x26e6a8 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            Ok(m.ret(c, 8)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

/// Call the callback at `+slot` of the instance `[esp+8]`'s behaviour with its
/// joint, if it has one.
fn notify(pc: u32, entry: u32, resume: u32, slot: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == entry {
        c.ecx = m.u32(c.esp.wrapping_add(8))?;
        c.eax = sx(word(m, c.ecx)?);
        c.eax = m.u32(at(BEHAVIOURS, c.eax, 4, 0))?;
        c.eax = m.u32(c.eax.wrapping_add(slot))?;
        test(c, c.eax);
        if c.eax == 0 {
            return Ok(m.ret(c, 8)?);
        }
        c.edx = m.u32(c.ecx.wrapping_add(0x10))?;
        c.edx = and(c, c.edx, 0xffff);
        c.edx = imul(c, c.edx, 0xbc);
        push(c, m, c.esi)?;
        c.esi = m.u32(JOINTS)?;
        let joints = m.u32(c.esi.wrapping_add(0x44))?;
        c.edx = add(c, c.edx, joints);
        push(c, m, c.edx)?;
        push(c, m, c.ecx)?;
        c.ecx = m.u32(c.esp.wrapping_add(0x10))?;
        push(c, m, c.ecx)?;
        Ok(m.call(c, c.eax, resume)?)
    } else if pc == resume {
        c.esi = pop(c, m)?;
        Ok(m.ret(c, 8)?)
    } else {
        Err(invalid(pc).into())
    }
}

fn notify_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    notify(pc, 0x26e6d0, 0x26e707, 0x58, c, m)
}

fn notify_end(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    notify(pc, 0x26e710, 0x26e747, 0x5c, c, m)
}

/// `0x26e8a0`: keep the actor's joint behaviour going.
fn continue_behaviour(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26e8a0 => {
            c.edx = m.u32(ACTORS)?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(c.esp.wrapping_add(8))?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(c.esp.wrapping_add(0x10))?;
            c.eax = c.ebx;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0x888);
            c.ecx = sx(c.ebp);
            c.ecx = shl(c, c.ecx, 6);
            c.eax = add(c, c.eax, c.ecx);
            c.ecx = m.u32(c.edx.wrapping_add(0x44))?;
            let instance = c.eax.wrapping_add(c.ecx);
            c.edx = sx(word(m, instance.wrapping_add(0x90))?);
            push(c, m, c.esi)?;
            c.esi = m.u32(at(BEHAVIOURS, c.edx, 4, 0))?;
            c.edx = m.u32(instance.wrapping_add(0xa0))?;
            push(c, m, c.edi)?;
            c.edi = instance.wrapping_add(0x90);
            c.eax = zero(c);
            let minimum = word(m, c.esi.wrapping_add(0x5e))?;
            set_word(&mut c.eax, minimum);
            c.ecx = zero(c);
            let limit = word(m, c.esi.wrapping_add(0x5c))?;
            set_word(&mut c.ecx, limit);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            Ok(m.call(c, START, 0x26e8fb)?)
        }
        0x26e8fb => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                let none = word(m, NO_PROPOSAL)?;
                set_word(&mut c.eax, none);
                return continue_exit(c, m);
            }
            c.eax = m.u32(c.edi.wrapping_add(0x10))?;
            c.ecx = m.u32(JOINTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0xbc);
            c.eax = add(c, c.eax, c.edx);
            c.edx = m.u32(c.esp.wrapping_add(0x1c))?;
            push(c, m, c.eax)?;
            push(c, m, c.edx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.ebx)?;
            let callback = m.u32(c.esi.wrapping_add(0x54))?;
            Ok(m.call(c, callback, 0x26e923)?)
        }
        0x26e923 => continue_exit(c, m),
        _ => Err(invalid(pc).into()),
    }
}

fn continue_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(m.ret(c, 0xc)?)
}

/// `0x26e940`: create the joint of actor `ebx`'s clump.
fn create_joint(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26e940 => {
            c.edx = m.u32(ACTORS)?;
            c.edx = m.u32(c.edx.wrapping_add(0x44))?;
            c.ecx = c.ebx;
            c.ecx = and(c, c.ecx, 0xffff);
            c.ecx = imul(c, c.ecx, 0x888);
            push(c, m, c.esi)?;
            c.esi = m.u32(c.ecx.wrapping_add(c.edx).wrapping_add(0x7c))?;
            c.eax = minus_one(c);
            cmp(c, c.esi, u32::MAX);
            if c.esi != u32::MAX {
                c.edx = m.u32(JOINTS)?;
                return Ok(m.call(c, JOINT_OF_CLUMP, 0x26e96f)?);
            }
        }
        0x26e96f => {
            cmp(c, c.eax, u32::MAX);
            if c.eax != u32::MAX {
                c.esi = m.u32(c.edx.wrapping_add(0x44))?;
                c.ecx = c.eax;
                c.ecx = and(c, c.ecx, 0xffff);
                c.ecx = imul(c, c.ecx, 0xbc);
                c.ecx = add(c, c.ecx, c.esi);
                c.edx = c.ecx.wrapping_add(0x14);
                c.esi = 9;
                while c.esi != 0 {
                    m.set_u32(c.edx.wrapping_sub(4), u32::MAX)?;
                    store_word(m, c.edx, 0)?;
                    c.edx = add(c, c.edx, 0xc);
                    c.esi = dec(c, c.esi);
                }
                m.set_u32(c.ecx.wrapping_add(4), c.ebx)?;
                store_word(m, c.ecx.wrapping_add(8), 3)?;
                store_word(m, c.ecx.wrapping_add(0x7c), 1)?;
            }
        }
        _ => return Err(invalid(pc).into()),
    }
    c.esi = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

/// `0x26e9c0`: actor `ecx`'s invitation slot for joint `esi`, or a free one.
fn allocate_invitation(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(ACTORS)?;
    c.edx = m.u32(c.eax.wrapping_add(0x44))?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, 0x888);
    push(c, m, c.ebx)?;
    push(c, m, c.edi)?;
    c.edi = minus_one(c);
    c.ecx = add(c, c.ecx, c.edx);
    c.eax = zero(c);
    'found: {
        loop {
            c.edx = sx(c.eax);
            c.ebx = triple(c.edx);
            let owner = word(m, at(c.ecx, c.ebx, 4, 0x194))?;
            cmp16(c, owner, c.edi);
            if owner != c.edi & 0xffff {
                c.edx = triple(c.edx).wrapping_add(0x66);
                let joint = m.u32(at(c.ecx, c.edx, 4, 0))?;
                cmp(c, joint, c.esi);
                if joint == c.esi {
                    break 'found;
                }
            }
            c.eax = inc(c, c.eax);
            cmp16(c, c.eax, 4);
            if c.eax as i16 >= 4 {
                break;
            }
        }
        set_word(&mut c.eax, c.edi);
    }
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

/// `0x26ea10`: a slot for an invitation to actor `[esp+4]` of priority
/// `[esp+8]`, evicting an expired or a lower one.
fn invite(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        INVITE => {
            push(c, m, c.ecx)?;
            c.eax = m.u32(ACTORS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = m.u32(c.esp.wrapping_add(0x14))?;
            c.esi = and(c, c.esi, 0xffff);
            c.esi = imul(c, c.esi, 0x888);
            c.ebp = minus_one(c);
            push(c, m, c.edi)?;
            c.esi = add(c, c.esi, c.ecx);
            m.set_u32(c.esp.wrapping_add(0x10), c.ebp)?;
            c.ebx = 8;
            c.edi = zero(c);
            invite_slots(c, m)
        }
        0x26eaa9 => invite_found(c, m),
        0x26eac8 => {
            set_word(&mut c.eax, c.ebp);
            invite_exit(c, m)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn invite_slots(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.ecx = sx(c.edi);
        c.ecx = triple(c.ecx);
        let owner = word(m, at(c.esi, c.ecx, 4, 0x194))?;
        cmp16(c, owner, 0xffff);
        c.edx = at(c.esi, c.ecx, 4, 0x194);
        if owner == 0xffff {
            return invite_found(c, m);
        }
        c.eax = m.u32(c.edx.wrapping_add(8))?;
        c.ecx = m.u32(TIME)?;
        let now = m.u32(c.ecx.wrapping_add(8))?;
        cmp(c, c.eax, now);
        if (c.eax as i32) < now as i32 {
            c.eax = m.u32(c.esp.wrapping_add(0x18))?;
            push(c, m, c.edi)?;
            return Ok(m.call(c, DECLINE, 0x26eaa9)?);
        }
        c.ecx = m.u32(c.edx.wrapping_add(4))?;
        c.edx = sx(word(m, c.edx.wrapping_add(2))?);
        c.eax = m.u32(JOINTS)?;
        c.ecx = and(c, c.ecx, 0xffff);
        c.ecx = imul(c, c.ecx, 0xbc);
        let joints = m.u32(c.eax.wrapping_add(0x44))?;
        c.ecx = add(c, c.ecx, joints);
        c.edx = triple(c.edx);
        c.ecx = sx(word(m, at(c.ecx, c.edx, 4, 0xa))?);
        cmp16(c, c.ecx, c.ebx);
        if (c.ecx as i16) < c.ebx as i16 {
            c.ebx = c.ecx;
            c.ebp = c.edi;
        }
        c.edi = inc(c, c.edi);
        cmp16(c, c.edi, 4);
        if c.edi as i16 >= 4 {
            break;
        }
    }
    c.eax = m.u32(c.esp.wrapping_add(0x10))?;
    invite_evict(c, m)
}

fn invite_found(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp16(c, c.edi, 0xffff);
    c.eax = c.edi;
    if c.edi as u16 != 0xffff {
        return invite_exit(c, m);
    }
    invite_evict(c, m)
}

fn invite_evict(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let priority = word(m, c.esp.wrapping_add(0x1c))?;
    cmp16(c, c.ebx, priority);
    if (c.ebx as i16) < priority as i16 {
        cmp16(c, c.ebp, 0xffff);
        if c.ebp as u16 != 0xffff {
            c.eax = m.u32(c.esp.wrapping_add(0x18))?;
            push(c, m, c.ebp)?;
            return Ok(m.call(c, DECLINE, 0x26eac8)?);
        }
    }
    invite_exit(c, m)
}

fn invite_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    Ok(m.ret(c, 8)?)
}

/// `0x26eae0`: take actor `[esp+4]` into joint `eax` with weight `[esp+8]`.
fn add_participant(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26eae0 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(c.esp.wrapping_add(0xc))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, c.ebp)?;
            c.esi = c.eax;
            set_low(&mut c.ebx, 0);
            test8(c, 0);
            Ok(m.call(c, INVITE, 0x26eaf2)?)
        }
        0x26eaf2 => {
            c.edx = minus_one(c);
            cmp16(c, c.eax, c.edx);
            if c.eax as u16 != 0xffff && take_participant(c, m)? {
                return Ok(m.ret(c, 8)?);
            }
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            set_low(&mut c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            Ok(m.ret(c, 8)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

/// Find the actor's participant or a free one and write it, popping the frame.
fn take_participant(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(JOINTS)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0xbc);
    c.esi = add(c, c.esi, c.ecx);
    c.ecx = m.u32(c.esi.wrapping_add(4))?;
    c.eax = zero(c);
    cmp(c, c.ecx, c.edx);
    if c.ecx != c.edx {
        loop {
            cmp16(c, c.eax, 0xa);
            if c.eax as i16 >= 0xa {
                return Ok(false);
            }
            c.eax = inc(c, c.eax);
            c.ecx = sx(c.eax);
            c.ecx = triple(c.ecx);
            let actor = m.u32(at(c.esi, c.ecx, 4, 4))?;
            cmp(c, actor, c.edx);
            if actor == c.edx {
                break;
            }
        }
        cmp16(c, c.eax, 0xa);
        if c.eax as i16 >= 0xa {
            return Ok(false);
        }
    }
    load(c, m, 0, c.esp.wrapping_add(0x14))?;
    c.eax = sx(c.eax);
    c.edx = triple(c.eax);
    c.eax = at(c.esi, c.edx, 4, 0);
    c.esi = pop(c, m)?;
    m.set_u32(c.eax.wrapping_add(4), c.ebp)?;
    c.ebp = pop(c, m)?;
    store(c, m, c.eax.wrapping_add(0xc), 0)?;
    store_word(m, c.eax.wrapping_add(0xa), c.edi)?;
    set_low(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    Ok(true)
}

/// `0x26eb70`: invite actor `[esp+4]` to take its own place in the joint
/// instance `[esp+8]`.
fn invite_replacing(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26eb70 => {
            c.ecx = m.u32(c.esp.wrapping_add(8))?;
            c.eax = m.u32(ACTORS)?;
            c.edx = m.u32(c.eax.wrapping_add(0x44))?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(c.esp.wrapping_add(0xc))?;
            push(c, m, c.esi)?;
            c.esi = m.u32(c.ecx.wrapping_add(4))?;
            push(c, m, c.edi)?;
            c.edi = c.ebp;
            c.edi = and(c, c.edi, 0xffff);
            c.edi = imul(c, c.edi, 0x888);
            c.esi = and(c, c.esi, 0xffff);
            c.esi = imul(c, c.esi, 0xbc);
            c.edi = add(c, c.edi, c.edx);
            c.edx = m.u32(JOINTS)?;
            let joints = m.u32(c.edx.wrapping_add(0x44))?;
            c.esi = add(c, c.esi, joints);
            c.ebx = zero(c);
            replacing_scan(c, m)
        }
        0x26ebce => {
            cmp16(c, c.eax, 0xffff);
            if c.eax as u16 == 0xffff {
                return if replacing_next(c) {
                    replacing_scan(c, m)
                } else {
                    replacing_exit(c, m)
                };
            }
            c.ecx = m.u32(c.esp.wrapping_add(0x18))?;
            c.esi = m.u32(c.ecx.wrapping_add(4))?;
            c.eax = sx(c.eax);
            c.edx = triple(c.eax).wrapping_add(0x66);
            m.set_u32(at(c.edi, c.edx, 4, 0), c.esi)?;
            let owner = word(m, c.ecx)?;
            set_word(&mut c.edx, owner);
            c.eax = triple(c.eax);
            c.eax = at(c.edi, c.eax, 4, 0);
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            store_word(m, c.eax.wrapping_add(0x194), c.edx)?;
            c.ecx = m.u32(c.ecx.wrapping_add(8))?;
            c.ebp = pop(c, m)?;
            store_word(m, c.eax.wrapping_add(0x196), c.ebx)?;
            m.set_u32(c.eax.wrapping_add(0x19c), c.ecx)?;
            c.ebx = pop(c, m)?;
            Ok(m.ret(c, 8)?)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn replacing_next(c: &mut CpuAbi) -> bool {
    c.ebx = inc(c, c.ebx);
    cmp16(c, c.ebx, 0xa);
    (c.ebx as i16) < 0xa
}

fn replacing_scan(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = sx(c.ebx);
        c.eax = triple(c.eax);
        c.ecx = m.u32(at(c.esi, c.eax, 4, 4))?;
        cmp(c, c.ecx, c.ebp);
        c.eax = at(c.esi, c.eax, 4, 0);
        if c.ecx == c.ebp {
            c.ecx = zero(c);
            let priority = word(m, c.eax.wrapping_add(0xa))?;
            set_word(&mut c.ecx, priority);
            push(c, m, c.ecx)?;
            push(c, m, c.ebp)?;
            return Ok(m.call(c, INVITE, 0x26ebce)?);
        }
        if !replacing_next(c) {
            return replacing_exit(c, m);
        }
    }
}

fn replacing_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(m.ret(c, 8)?)
}

/// `0x26ec20`: invite every participant of instance `ebx` but actor `[esp+4]`.
fn invite_all(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        INVITE_ALL => {
            c.eax = m.u32(c.ebx.wrapping_add(4))?;
            c.ecx = m.u32(JOINTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = imul(c, c.eax, 0xbc);
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.eax = add(c, c.eax, c.edx);
            push(c, m, c.edi)?;
            c.ebp = zero(c);
            c.edi = c.eax.wrapping_add(0xa);
            invite_each(c, m)
        }
        0x26ec74 => {
            cmp16(c, c.eax, 0xffff);
            if c.eax as u16 != 0xffff {
                c.ecx = m.u32(c.ebx.wrapping_add(4))?;
                c.eax = sx(c.eax);
                c.edx = triple(c.eax).wrapping_add(0x66);
                m.set_u32(at(c.esi, c.edx, 4, 0), c.ecx)?;
                let owner = word(m, c.ebx)?;
                set_word(&mut c.ecx, owner);
                c.edx = triple(c.eax);
                c.eax = at(c.esi, c.edx, 4, 0);
                store_word(m, c.eax.wrapping_add(0x194), c.ecx)?;
                c.edx = m.u32(c.ebx.wrapping_add(8))?;
                m.set_u32(c.eax.wrapping_add(0x19c), c.edx)?;
                store_word(m, c.eax.wrapping_add(0x196), c.ebp)?;
            }
            if invite_next(c) {
                invite_each(c, m)
            } else {
                invite_all_exit(c, m)
            }
        }
        _ => Err(invalid(pc).into()),
    }
}

fn invite_next(c: &mut CpuAbi) -> bool {
    c.ebp = inc(c, c.ebp);
    c.edi = add(c, c.edi, 0xc);
    cmp16(c, c.ebp, 0xa);
    (c.ebp as i16) < 0xa
}

fn invite_each(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = m.u32(c.edi.wrapping_sub(6))?;
        cmp(c, c.eax, u32::MAX);
        if c.eax != u32::MAX {
            let skip = m.u32(c.esp.wrapping_add(0x10))?;
            cmp(c, c.eax, skip);
            if c.eax != skip {
                c.edx = m.u32(ACTORS)?;
                c.ecx = m.u32(c.edx.wrapping_add(0x44))?;
                c.esi = c.eax;
                c.esi = and(c, c.esi, 0xffff);
                c.esi = imul(c, c.esi, 0x888);
                c.esi = add(c, c.esi, c.ecx);
                c.ecx = zero(c);
                let priority = word(m, c.edi)?;
                set_word(&mut c.ecx, priority);
                push(c, m, c.ecx)?;
                push(c, m, c.eax)?;
                return Ok(m.call(c, INVITE, 0x26ec74)?);
            }
        }
        if !invite_next(c) {
            return invite_all_exit(c, m);
        }
    }
}

fn invite_all_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    Ok(m.ret(c, 4)?)
}

/// `0x26ecc0`: actor `eax` accepts invitation `[esp+4]`, into instance `edx`.
fn accept(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(ACTORS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x888);
    push(c, m, c.esi)?;
    c.esi = m.u32(JOINTS)?;
    push(c, m, c.edi)?;
    c.edi = m.u32(c.ecx.wrapping_add(0x44))?;
    c.ecx = sx(word(m, c.esp.wrapping_add(0xc))?);
    c.eax = add(c, c.eax, c.edi);
    c.edi = m.u32(c.esi.wrapping_add(0x44))?;
    c.ecx = triple(c.ecx);
    let participant = word(m, at(c.eax, c.ecx, 4, 0x196))?;
    set_word(&mut c.esi, participant);
    c.ecx = at(c.eax, c.ecx, 4, 0x194);
    c.eax = m.u32(c.ecx.wrapping_add(4))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0xbc);
    c.eax = add(c, c.eax, c.edi);
    c.edi = sx(c.esi);
    c.edi = triple(c.edi);
    store_word(m, at(c.eax, c.edi, 4, 8), 3)?;
    store_word(m, c.edx.wrapping_add(0x18), c.esi)?;
    m.set_u8(c.edx.wrapping_add(0xc), 0)?;
    c.esi = m.u32(c.ecx.wrapping_add(4))?;
    m.set_u32(c.edx.wrapping_add(0x10), c.esi)?;
    let at = c.eax.wrapping_add(0x7c);
    let previous = word(m, at)? as u16;
    store_word(m, at, previous.wrapping_add(1).into())?;
    inc16(c, previous);
    c.edi = pop(c, m)?;
    store_word(m, c.ecx, 0xffff)?;
    set_low(&mut c.eax, 1);
    c.esi = pop(c, m)?;
    Ok(m.ret(c, 4)?)
}

/// `0x26ed40`: actor `eax` declines invitation `[esp+4]`.
fn decline(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(ACTORS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x888);
    push(c, m, c.esi)?;
    c.esi = m.u32(c.ecx.wrapping_add(0x44))?;
    c.ecx = sx(word(m, c.esp.wrapping_add(8))?);
    c.eax = add(c, c.eax, c.esi);
    c.edx = triple(c.ecx);
    c.ecx = at(c.eax, c.edx, 4, 0x194);
    c.eax = m.u32(c.ecx.wrapping_add(4))?;
    c.edx = m.u32(JOINTS)?;
    c.esi = m.u32(c.edx.wrapping_add(0x44))?;
    c.edx = sx(word(m, c.ecx.wrapping_add(2))?);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0xbc);
    c.eax = add(c, c.eax, c.esi);
    c.edx = triple(c.edx);
    m.set_u32(at(c.eax, c.edx, 4, 4), u32::MAX)?;
    c.edx = sx(word(m, c.ecx.wrapping_add(2))?);
    c.edx = triple(c.edx);
    store_word(m, at(c.eax, c.edx, 4, 8), 1)?;
    store_word(m, c.ecx, 0xffff)?;
    set_low(&mut c.eax, 1);
    c.esi = pop(c, m)?;
    Ok(m.ret(c, 4)?)
}

/// `0x26edb0`: remove participant `ax` of joint `ebx`, declining for it if it
/// was only invited.
fn remove(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        REMOVE => remove_enter(c, m),
        0x26ee33 => {
            c.esi = pop(c, m)?;
            remove_exit(c, m)
        }
        _ => Err(invalid(pc).into()),
    }
}

fn remove_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = c.ebx;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, 0xbc);
    c.eax = sx(c.eax);
    c.edx = triple(c.eax);
    c.eax = at(c.ecx, c.edx, 4, 0);
    c.ecx = m.u32(JOINTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    let record = c.eax.wrapping_add(c.edx);
    let status = word(m, record.wrapping_add(8))?;
    cmp16(c, status, 0);
    push(c, m, c.edi)?;
    c.edi = record.wrapping_add(4);
    if status != 0 {
        return remove_exit(c, m);
    }
    c.eax = m.u32(c.edi)?;
    c.edx = m.u32(ACTORS)?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, 0x888);
    push(c, m, c.esi)?;
    let actors = m.u32(c.edx.wrapping_add(0x44))?;
    c.ecx = add(c, c.ecx, actors);
    c.esi = zero(c);
    loop {
        c.edx = sx(c.esi);
        c.edx = triple(c.edx);
        let owner = word(m, at(c.ecx, c.edx, 4, 0x194))?;
        cmp16(c, owner, 0xffff);
        c.edx = at(c.ecx, c.edx, 4, 0x194);
        if owner != 0xffff {
            let joint = m.u32(c.edx.wrapping_add(4))?;
            cmp(c, joint, c.ebx);
            if joint == c.ebx {
                push(c, m, c.esi)?;
                return Ok(m.call(c, DECLINE, 0x26ee33)?);
            }
        }
        c.esi = inc(c, c.esi);
        cmp16(c, c.esi, 4);
        if c.esi as i16 >= 4 {
            break;
        }
    }
    c.esi = pop(c, m)?;
    remove_exit(c, m)
}

fn remove_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    store_word(m, c.edi.wrapping_add(4), 2)?;
    c.edi = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

/// `0x26ee40`: the instance `ebx` leaves its joint; the last one out withdraws
/// the invitations and deletes it.
fn leave(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26ee40 => leave_enter(c, m),
        0x26eee4 => {
            cmp16(c, c.eax, 0xffff);
            if c.eax as u16 != 0xffff {
                c.eax = sx(c.eax);
                c.ecx = triple(c.eax);
                c.edx = minus_one(c);
                c.ecx = at(c.edi, c.ecx, 4, 0);
                c.eax = triple(c.eax).wrapping_add(0x66);
                store_word(m, c.ecx.wrapping_add(0x194), c.edx)?;
                m.set_u32(at(c.edi, c.eax, 4, 0), c.edx)?;
                store_word(m, c.ecx.wrapping_add(0x196), c.edx)?;
            }
            if leave_next(c, m)? {
                withdraw(c, m)
            } else {
                delete(c, m)
            }
        }
        _ => Err(invalid(pc).into()),
    }
}

fn leave_enter(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebx.wrapping_add(0x10))?;
    c.ecx = m.u32(JOINTS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0xbc);
    c.esp = sub(c, c.esp, 8);
    push(c, m, c.edi)?;
    c.edi = m.u32(c.ecx.wrapping_add(0x44))?;
    c.ecx = sx(word(m, c.ebx.wrapping_add(0x18))?);
    c.eax = add(c, c.eax, c.edi);
    c.edx = triple(c.ecx);
    m.set_u32(at(c.eax, c.edx, 4, 4), u32::MAX)?;
    c.ecx = sx(word(m, c.ebx.wrapping_add(0x18))?);
    c.ecx = triple(c.ecx);
    store_word(m, at(c.eax, c.ecx, 4, 8), 1)?;
    let count = c.eax.wrapping_add(0x7c);
    let previous = word(m, count)? as u16;
    store_word(m, count, previous.wrapping_sub(1).into())?;
    let left = dec16(c, previous);
    let left_now = word(m, count)?;
    set_word(&mut c.ecx, left_now);
    if left != 0 {
        c.edi = pop(c, m)?;
        c.esp = add(c, c.esp, 8);
        return Ok(m.ret(c, 0)?);
    }
    push(c, m, c.ebp)?;
    c.ebp = m.u32(ACTORS)?;
    c.eax = add(c, c.eax, 4);
    push(c, m, c.esi)?;
    m.set_u32(c.esp.wrapping_add(0xc), c.eax)?;
    m.set_u32(c.esp.wrapping_add(0x10), 0xa)?;
    withdraw(c, m)
}

fn leave_next(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(c.esp.wrapping_add(0xc))?;
    c.ecx = m.u32(c.esp.wrapping_add(0x10))?;
    c.eax = add(c, c.eax, 0xc);
    c.ecx = dec(c, c.ecx);
    m.set_u32(c.esp.wrapping_add(0xc), c.eax)?;
    m.set_u32(c.esp.wrapping_add(0x10), c.ecx)?;
    Ok(c.ecx != 0)
}

fn withdraw(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.ecx = m.u32(c.eax)?;
        cmp(c, c.ecx, u32::MAX);
        if c.ecx != u32::MAX && invited_actor(c, m)? {
            c.esi = m.u32(c.ebx.wrapping_add(0x10))?;
            return Ok(m.call(c, ALLOCATE_INVITATION, 0x26eee4)?);
        }
        if !leave_next(c, m)? {
            return delete(c, m);
        }
    }
}

/// Whether the participant at `eax` (actor `ecx`) was only invited and is
/// still the same actor, leaving its record in `edi`.
fn invited_actor(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    let status = word(m, c.eax.wrapping_add(4))?;
    cmp16(c, status, 0);
    if status != 0 {
        return Ok(false);
    }
    c.edx = m.u32(c.ebp.wrapping_add(0x38))?;
    c.eax = c.ecx;
    c.eax = and(c, c.eax, 0xffff);
    cmp(c, c.eax, c.edx);
    if c.eax as i32 >= c.edx as i32 {
        return Ok(false);
    }
    c.edi = m.u32(c.ebp.wrapping_add(0x24))?;
    c.esi = m.u32(c.ebp.wrapping_add(0x44))?;
    c.edi = imul(c, c.edi, c.eax);
    let salt = word(m, c.edi.wrapping_add(c.esi))?;
    set_word(&mut c.eax, salt);
    c.edi = add(c, c.edi, c.esi);
    test16(c, c.eax);
    if salt == 0 {
        return Ok(false);
    }
    c.edx = c.ecx;
    c.eax = sx(c.eax);
    let value = c.edx;
    c.edx = (value as i32 >> 16) as u32;
    logic_flags(c, c.edx);
    c.eflags |= value >> 15 & 1;
    c.eflags_defined &= !0x800;
    cmp(c, c.eax, c.edx);
    Ok(c.eax == c.edx)
}

fn delete(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebx.wrapping_add(0x10))?;
    c.edx = m.u32(JOINTS)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    Ok(TransferAbi::jump(DELETE_JOINT))
}

/// `0x26ef40`: how many participants of the joint `ecx` are only invited.
fn count(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = zero(c);
    c.ecx = add(c, c.ecx, 8);
    c.edx = 0xa;
    while c.edx != 0 {
        let actor = m.u32(c.ecx.wrapping_sub(4))?;
        cmp(c, actor, u32::MAX);
        if actor != u32::MAX {
            let status = word(m, c.ecx)?;
            cmp16(c, status, 0);
            if status == 0 {
                c.eax = inc(c, c.eax);
            }
        }
        c.ecx = add(c, c.ecx, 0xc);
        c.edx = dec(c, c.edx);
    }
    Ok(m.ret(c, 0)?)
}

/// `0x26ef70`: withdraw every invitation to joint `[esp+4]`, then remove the
/// lowest ranked participants down to `[esp+8]`.
fn trim(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        TRIM => {
            c.eax = m.u32(JOINTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(c.esp.wrapping_add(0xc))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.ebp;
            c.edi = and(c, c.edi, 0xffff);
            c.edi = imul(c, c.edi, 0xbc);
            c.edi = add(c, c.edi, c.ecx);
            c.ebx = c.edi.wrapping_add(4);
            m.set_u32(c.esp.wrapping_add(0x14), 0xa)?;
            trim_invitations(c, m)
        }
        0x26efed => {
            if trim_next(c, m)? {
                trim_invitations(c, m)
            } else {
                trim_participants(c, m)
            }
        }
        0x26f04f => {
            c.esi = dec(c, c.esi);
            let keep = word(m, c.esp.wrapping_add(0x18))?;
            cmp16(c, c.esi, keep);
            if c.esi as i16 > keep as i16 {
                trim_lowest(c, m)
            } else {
                trim_exit(c, m)
            }
        }
        _ => Err(invalid(pc).into()),
    }
}

fn trim_next(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(c.esp.wrapping_add(0x14))?;
    c.ebx = add(c, c.ebx, 0xc);
    c.eax = dec(c, c.eax);
    m.set_u32(c.esp.wrapping_add(0x14), c.eax)?;
    Ok(c.eax != 0)
}

fn trim_invitations(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = m.u32(c.ebx)?;
        cmp(c, c.eax, u32::MAX);
        if c.eax != u32::MAX && find_invitation(c, m)? {
            push(c, m, c.esi)?;
            return Ok(m.call(c, DECLINE, 0x26efed)?);
        }
        if !trim_next(c, m)? {
            return trim_participants(c, m);
        }
    }
}

/// The invitation of actor `eax` to joint `ebp`, its slot in `esi`.
fn find_invitation(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    let status = word(m, c.ebx.wrapping_add(4))?;
    cmp16(c, status, 0);
    if status != 0 {
        return Ok(false);
    }
    c.ecx = m.u32(ACTORS)?;
    c.esi = m.u32(c.ecx.wrapping_add(0x44))?;
    c.edx = c.eax;
    c.edx = and(c, c.edx, 0xffff);
    c.edx = imul(c, c.edx, 0x888);
    c.edx = add(c, c.edx, c.esi);
    c.esi = zero(c);
    loop {
        c.ecx = sx(c.esi);
        c.ecx = add(c, c.ecx, 0x22);
        c.ecx = triple(c.ecx);
        let joint = m.u32(at(c.edx, c.ecx, 4, 0))?;
        cmp(c, joint, c.ebp);
        if joint == c.ebp {
            return Ok(true);
        }
        c.esi = inc(c, c.esi);
        cmp16(c, c.esi, 4);
        if c.esi as i16 >= 4 {
            return Ok(false);
        }
    }
}

fn trim_participants(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let count = word(m, c.edi.wrapping_add(0x7c))?;
    set_word(&mut c.esi, count);
    let keep = word(m, c.esp.wrapping_add(0x18))?;
    cmp16(c, count, keep);
    if count as i16 <= keep as i16 {
        return trim_exit(c, m);
    }
    load(c, m, 1, FARTHEST)?;
    c.edi = add(c, c.edi, 0x18);
    trim_lowest(c, m)
}

fn trim_lowest(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.xmm[0] = c.xmm[1];
    c.eax = minus_one(c);
    c.edx = 1;
    c.ecx = c.edi;
    loop {
        let actor = m.u32(c.ecx.wrapping_sub(8))?;
        cmp(c, actor, u32::MAX);
        if actor != u32::MAX {
            let status = word(m, c.ecx.wrapping_sub(4))?;
            cmp16(c, status, 3);
            if status == 3 {
                let weight = m.u32(c.ecx)?;
                let a = u128::from_le_bytes(c.xmm[0]);
                let flags = ir::interp::sse_op(&mut c.mxcsr, SseOp::Comiss, &[a, weight.into()])
                    .map_err(|_| Trap::Exception(0x26f02d, GuestException::SimdException))?;
                c.eflags = c.eflags & !0x8d5 | flags as u32 & 0x8d5;
                c.eflags_defined |= 0x8d5;
                // `jbe`: CF or ZF.
                if flags as u32 & 0x41 == 0 {
                    load(c, m, 0, c.ecx)?;
                    c.eax = c.edx;
                }
            }
        }
        c.edx = inc(c, c.edx);
        c.ecx = add(c, c.ecx, 0xc);
        cmp16(c, c.edx, 0xa);
        if c.edx as i16 >= 0xa {
            break;
        }
    }
    cmp16(c, c.eax, 0xffff);
    if c.eax as u16 == 0xffff {
        return trim_exit(c, m);
    }
    c.ebx = c.ebp;
    Ok(m.call(c, REMOVE, 0x26f04f)?)
}

fn trim_exit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(m.ret(c, 8)?)
}

/// `0x26f060`: whether actor `ecx` has a live invitation of type `di`.
fn has_pending_invitation(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(ACTORS)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = imul(c, c.ecx, 0x888);
    push(c, m, c.ebx)?;
    c.ebx = m.u32(TIME)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.edx.wrapping_add(0x44))?;
    let al = zero(c) as u8;
    set_low(&mut c.eax, al);
    c.ecx = add(c, c.ecx, c.esi);
    c.esi = zero(c);
    loop {
        c.edx = sx(c.esi);
        c.edx = triple(c.edx);
        let owner = word(m, at(c.ecx, c.edx, 4, 0x194))?;
        cmp16(c, owner, c.edi);
        c.edx = at(c.ecx, c.edx, 4, 0);
        if owner == c.edi & 0xffff {
            c.edx = m.u32(c.edx.wrapping_add(0x19c))?;
            let now = m.u32(c.ebx.wrapping_add(8))?;
            cmp(c, c.edx, now);
            if c.edx as i32 > now as i32 {
                c.esi = pop(c, m)?;
                set_low(&mut c.eax, 1);
                c.ebx = pop(c, m)?;
                return Ok(m.ret(c, 0)?);
            }
        }
        c.esi = inc(c, c.esi);
        cmp16(c, c.esi, 4);
        if c.esi as i16 >= 4 {
            break;
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

/// `0x26f0c0`: the cursor `ecx`'s next live invitation, or null.
fn next_invitation(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let next = word(m, c.ecx.wrapping_add(4))?;
    set_word(&mut c.edx, next);
    c.eax = zero(c);
    cmp16(c, c.edx, 4);
    if c.edx as i16 >= 4 {
        return Ok(m.ret(c, 0)?);
    }
    cmp16(c, c.edx, 0xffff);
    if c.edx as u16 == 0xffff {
        store_word(m, c.ecx.wrapping_add(4), c.eax)?;
    } else {
        c.edx = inc(c, c.edx);
        store_word(m, c.ecx.wrapping_add(4), c.edx)?;
    }
    c.edx = m.u32(ACTORS)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.edx.wrapping_add(0x44))?;
    push(c, m, c.edi)?;
    c.edi = m.u32(c.ecx)?;
    c.edi = and(c, c.edi, 0xffff);
    c.edi = imul(c, c.edi, 0x888);
    c.edi = add(c, c.edi, c.esi);
    let slot = word(m, c.ecx.wrapping_add(4))?;
    cmp16(c, slot, 4);
    if (slot as i16) < 4 {
        c.eax = m.u32(TIME)?;
        push(c, m, c.ebx)?;
        let kind = word(m, c.ecx.wrapping_add(6))?;
        set_word(&mut c.ebx, kind);
        push(c, m, c.ebp)?;
        loop {
            let slot = word(m, c.ecx.wrapping_add(4))?;
            set_word(&mut c.esi, slot);
            c.edx = sx(c.esi);
            c.edx = triple(c.edx);
            let owner = word(m, at(c.edi, c.edx, 4, 0x194))?;
            cmp16(c, owner, c.ebx);
            c.edx = at(c.edi, c.edx, 4, 0x194);
            if owner == c.ebx & 0xffff {
                c.ebp = m.u32(c.edx.wrapping_add(8))?;
                let now = m.u32(c.eax.wrapping_add(8))?;
                cmp(c, c.ebp, now);
                if c.ebp as i32 > now as i32 {
                    c.ebp = pop(c, m)?;
                    c.eax = c.edx;
                    c.ebx = pop(c, m)?;
                    c.edi = pop(c, m)?;
                    c.esi = pop(c, m)?;
                    return Ok(m.ret(c, 0)?);
                }
            }
            c.esi = inc(c, c.esi);
            cmp16(c, c.esi, 4);
            store_word(m, c.ecx.wrapping_add(4), c.esi)?;
            if c.esi as i16 >= 4 {
                break;
            }
        }
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.edi = pop(c, m)?;
        c.eax = zero(c);
        c.esi = pop(c, m)?;
        return Ok(m.ret(c, 0)?);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    Ok(m.ret(c, 0)?)
}

#[cfg(test)]
mod tests;
