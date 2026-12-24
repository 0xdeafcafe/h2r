//! AI firing position evaluation, clump membership and perception.
//! Guest stack arguments, arithmetic flags and the next caller-visible
//! transfer are part of each method's interface. See docs/recompiler/emit/lift-pruning.md.
use crate::callback_abi::{fnv64, pop, push};
use SseOp::{AddSs, Cvtsi2ss, DivSs, MulSs, SubSs};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::{
    SseOp,
    x87::{GUEST_CS, GUEST_DS},
};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

mod attack;
mod clump;
mod context;
mod corner;
mod cull;
mod dialogue;
mod global;
mod memory;
mod movement;
mod perception;
mod position;
mod post;
mod pre;
mod prop;
mod select;
mod sight;

pub(crate) const FEATURE: &str = "host:ai_spatial_methods";
pub(crate) const NAME: &str = "AI spatial methods";
const ACTORS: u32 = 0x4f55f0;
const CLUMPS: u32 = 0x502420;
const PROPS: u32 = 0x50241c;
const REFS: u32 = 0x502418;
const OBJECTS: u32 = 0x4e0300;
const AI: u32 = 0x4f55d0;
const TIME: u32 = 0x510c54;
const NONE: u32 = u32::MAX;
const ACTOR_STRIDE: u32 = 0x888;
const CANDIDATE_STRIDE: u32 = 0x78;
const DEFINITION: u32 = 0x262b40;

type Fault = Result<(), GuestFault>;

type Step = Result<TransferAbi, GuestFault>;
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

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
fn get(m: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(base, offset))
}

fn get16(m: &Guest, base: u32, offset: u32) -> Result<u16, GuestFault> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

fn get8(m: &Guest, base: u32, offset: u32) -> Result<u8, GuestFault> {
    m.u8(at(base, offset))
}

fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(at(base, offset), value)
}

fn put16(m: &mut Guest, base: u32, offset: u32, value: u16) -> Result<(), GuestFault> {
    m.write(at(base, offset), value.to_le_bytes())
}

fn put8(m: &mut Guest, base: u32, offset: u32, value: u8) -> Result<(), GuestFault> {
    m.set_u8(at(base, offset), value)
}

/// Sign-extends a word, as `movsx`.
fn sx(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

// Flags.

/// `and`, `or`, `xor` or `test` on 32 bits.
fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, value as i8 as u32);
}

fn test16(c: &mut CpuAbi, value: u16) {
    logic_flags(c, sx(value));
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

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

fn actor_offset(handle: u32) -> u32 {
    (handle & 0xffff) * ACTOR_STRIDE
}

fn stride(c: &CpuAbi) -> u32 {
    if c.eflags & 0x400 == 0 {
        4
    } else {
        0u32.wrapping_sub(4)
    }
}

fn load_ss(c: &mut CpuAbi, n: usize, value: u32) {
    c.xmm[n] = u128::from(value).to_le_bytes()
}
fn lane(c: &CpuAbi, n: usize) -> u32 {
    u128::from_le_bytes(c.xmm[n]) as u32
}
fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, operand: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[register]);
    let value =
        ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()]).map_err(|_| simd_fault(pc))?;
    c.xmm[register] = value.to_le_bytes();
    Ok(())
}
fn greater(c: &mut CpuAbi, pc: u32, n: usize, value: u32) -> Result<bool, GuestFault> {
    let a = lane(c, n);
    let flags = ir::interp::sse_op(&mut c.mxcsr, SseOp::Comiss, &[a.into(), value.into()])
        .map_err(|_| simd_fault(pc))? as u32;
    c.eflags = c.eflags & !0x8d5 | flags;
    c.eflags_defined |= 0x8d5;
    Ok(flags & 0x41 == 0)
}
fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let carry = c.eflags & 1;
    let defined = c.eflags_defined & 1;
    let r = sub(c, a, 1);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    r
}
fn reject(m: &mut Guest, context: u32, candidate: u32) -> Result<u8, GuestFault> {
    put8(m, candidate, 0x4d, 1)?;
    let keep = get8(m, context, 0x14)?;
    if keep == 0 {
        put8(m, candidate, 0x4c, 0)?
    }
    Ok(keep)
}
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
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

    // Every store here is a dword.
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), u32> {
        let bytes: [u8; 4] = buf.try_into().map_err(|_| addr)?;
        self.m.write(addr, bytes).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

/// The x87 instruction `bytes` at `pc`, with its memory operand's address.
fn x87(c: &mut CpuAbi, m: &mut Guest, pc: u32, bytes: &[u8], operand: Option<u32>) -> Fault {
    // Every x87 instruction in these bodies waits. #MF takes priority over
    // a fault on the operand, which exec would otherwise read first.
    if c.x87.status & ir::x87::SW_ES != 0 {
        return Err(pending_x87(pc));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(c);
    let mut io = Operands { m, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.unwrap_or_else(|| pending_x87(pc)));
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

fn pending_x87(pc: u32) -> GuestFault {
    GuestFault {
        len: 1,
        ..simd_fault(pc)
    }
}

/// Publish exceptions after releasing the guest memory guard.
fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Step) -> Step {
    match step {
        Err(fault) if fault == divide_fault(fault.addr) => {
            let pc = fault.addr;
            cpu.eip = pc;
            let event = runtime::Event::GuestException {
                pc,
                saved_eip: pc,
                exception: runtime::events::GuestException::DivideError,
                backtrace: ctx.backtrace(pc),
            };
            Ok(TransferAbi::fault(ctx.emit(event)))
        }
        Err(fault) if fault == pending_x87(fault.addr) && cpu.x87.status & ir::x87::SW_ES != 0 => {
            let pc = fault.addr;
            cpu.eip = pc;
            let event = runtime::Event::GuestException {
                pc,
                saved_eip: pc,
                exception: runtime::events::GuestException::FpError {
                    status: cpu.x87.status,
                },
                backtrace: ctx.backtrace(pc),
            };
            Ok(TransferAbi::fault(ctx.emit(event)))
        }
        Err(fault) if fault == simd_fault(fault.addr) => {
            cpu.eip = fault.addr;
            Ok(crate::callback_abi::finish_simd(
                cpu,
                ctx,
                TransferAbi::fault(0),
            ))
        }
        other => other,
    }
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}
pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown AI spatial method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate AI spatial method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected AI spatial method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = (method.run)(method.entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, transfer)
        });
        dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
            let transfer = (method.run)(pc, cpu, &mut ctx.memory());
            finish(cpu, ctx, transfer)
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
fn divide_fault(pc: u32) -> GuestFault {
    GuestFault {
        len: 2,
        ..simd_fault(pc)
    }
}

// The fingerprint covers complete instruction spans, including padding
// skipped within a method and the embedded jump tables.
#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x25dd50, 1746, 0x8e15_e3a8_a722_613c, &[0x25dda8, 0x25deb0, 0x25dfbb, 0x25e048, 0x25e21b], global::evaluate),
    method(0x25e430, 835, 0x266e_a690_56f4_347a, &[0x25e4f6, 0x25e54a, 0x25e6eb, 0x25e701, 0x25e757], corner::evaluate),
    method(0x25e780, 128, 0x74ab_9167_8cfd_dd58, &[], pre::uncover),
    method(0x25e800, 761, 0x8ce9_521b_5940_1945, &[0x25e8e7, 0x25e920], pre::pursuit),
    method(0x25eb00, 107, 0x942a_cd31_6be4_bee9, &[], pre::hint_plane),
    method(0x25eb70, 278, 0x2a7f_0170_161c_161e, &[], pre::panic_distance),
    method(0x25ec90, 193, 0xddb8_6d52_fac2_41a1, &[], pre::guard),
    method(0x25ed60, 100, 0x18cb_ced3_78c6_9e65, &[], pre::postsearch),
    method(0x25edd0, 195, 0xd2a1_40d1_7967_8fa9, &[], pre::hide),
    method(0x25eea0, 995, 0xaef1_c043_9042_b657, &[0x25eeb4, 0x25eed8, 0x25ef18, 0x25ef1f, 0x25ef54, 0x25ef7e, 0x25efa2, 0x25efbb], attack::evaluate),
    method(0x25f290, 1306, 0xe8c3_506b_3e90_ff8a, &[0x25f2ec, 0x25f450, 0x25f46f, 0x25f48e, 0x25f5e4, 0x25f641], movement::evaluate),
    method(0x25f7b0, 944, 0xf418_b2c5_f966_854e, &[0x25f826, 0x25f842, 0x25f87a, 0x25f8de, 0x25f9f7, 0x25fa36, 0x25fa5f, 0x25fa8e, 0x25fb0f, 0x25fb4f], sight::line),
    method(0x25fb60, 202, 0xfeac_abf8_aec3_7b73, &[0x25fbf4], post::flying),
    method(0x25fc30, 280, 0xc4ca_f361_f3d0_df9e, &[], post::pursuit),
    method(0x25fd50, 252, 0x621a_9112_819e_5f34, &[], post::cover),
    method(0x25fe50, 140, 0xe66e_e051_9f4c_9b25, &[], post::cover),
    method(0x25fee0, 168, 0x9f51_750d_f9c2_b6ad, &[], post::uncover),
    method(0x25ff90, 198, 0x3bcd_ce87_bbe8_3e11, &[], post::attack),
    method(0x2600e0, 118, 0x16c1_3ff1_f12e_49ef, &[], position::compare),
    method(0x2601f0, 830, 0xb046_ed72_b18a_ac9f, &[0x260263, 0x26029f, 0x260314, 0x260328, 0x26032d, 0x26034b, 0x260359, 0x2603fc, 0x260407, 0x26047b, 0x2604a9, 0x2604dc, 0x26051d], sight::nearby),
    method(0x260530, 154, 0x426e_b891_e360_92cb, &[0x2605a2], position::flying_distance),
    method(0x260670, 3077, 0xecf1_f5d1_1d0f_9fb6, &[0x260769, 0x26079c, 0x2607d7, 0x260804, 0x260809, 0x26081b, 0x260820, 0x260865, 0x260889, 0x26089e, 0x26090d, 0x260a02, 0x260b0a, 0x260b21, 0x260b26, 0x260c6e, 0x260f3d, 0x260f68, 0x260fb1, 0x260fe8, 0x261073, 0x261088, 0x26112e, 0x2611bd], select::select),
    method(0x261280, 326, 0xe547_58e3_a479_6706, &[0x2612de, 0x26131c, 0x26132c, 0x26139a], position::active),
    method(0x2613d0, 314, 0x22a5_f409_7c6d_bb6b, &[0x261400, 0x261421, 0x26142b, 0x26143d, 0x2614a1, 0x2614cb, 0x2614dc], position::force),
    method(0x261510, 2059, 0x0d7c_5d9d_2368_fb5c, &[0x2615a1, 0x2616a3, 0x2616f8, 0x261701, 0x261728, 0x2617cd, 0x261812, 0x26182b, 0x26183a, 0x26187a, 0x261921, 0x261945, 0x261a11, 0x261a63, 0x261b2c, 0x261b8c, 0x261c79], context::setup),
    method(0x261d20, 415, 0xf2b8_5fa1_ac4f_da0f, &[0x261d6e, 0x261e58, 0x261e74], position::available),
    method(0x261ec0, 695, 0xc81d_c8f5_9e95_c984, &[0x261f3d, 0x261faf, 0x2620dc, 0x26215e], position::squad),
    method(0x262180, 530, 0x9858_5a66_8173_e3ae, &[0x2622bd, 0x2622d8, 0x262384], position::area),
    method(0x2623a0, 295, 0xad86_6661_15fd_aefb, &[0x2623bc, 0x26240e, 0x262450, 0x26245f, 0x26247e], position::consider),
    method(0x262a90, 82, 0x91f7_df2f_0ded_dd43, &[0x262aa4, 0x262ab3, 0x262abb, 0x262ace], position::perch),
    method(0x268510, 481, 0x0a3d_3fee_8bda_2cbb, &[0x2685e8, 0x268622, 0x268679, 0x2686b0, 0x2686b7, 0x2686bd], clump::update),
    method(0x268700, 156, 0x326c_e8b8_d737_ec34, &[0x268795], clump::remove_dead),
    method(0x268840, 188, 0x6c5c_fa67_8056_f9d9, &[0x2688e2, 0x2688e9, 0x2688f0], clump::state),
    method(0x2689d0, 480, 0xd163_cd19_43fa_6962, &[0x268a04, 0x268ad3, 0x268b1a, 0x268b24, 0x268b3f, 0x268b84, 0x268b8e, 0x268b95, 0x268b9e], clump::membership),
    method(0x268c90, 941, 0xf035_257f_5e2e_f11f, &[0x268e3d, 0x268e90, 0x268ea1, 0x268ea9, 0x268edf, 0x268f4c, 0x268fbd, 0x268fc4, 0x268ff7, 0x269001, 0x269030], cull::cull),
    method(0x269040, 355, 0x30e7_52f1_9f75_ec94, &[0x269052, 0x2690a4, 0x2690f2, 0x2690fd], clump::allocate),
    method(0x2691b0, 157, 0x2992_6f58_97c7_67bd, &[0x2691fd, 0x269237, 0x269246], clump::delete),
    method(0x269250, 628, 0xb796_3f58_d92e_d149, &[0x26929c, 0x269352, 0x2693b5, 0x2693ca, 0x2693d9, 0x26944e, 0x2694ae], clump::add_actor),
    method(0x269580, 737, 0x65a7_de92_b5fa_185e, &[0x2697b6, 0x2697db, 0x2697e8], memory::absorb),
    method(0x269870, 1328, 0x6a18_a0bb_db76_7999, &[0x2698e2, 0x269afc, 0x269b09, 0x269b3f, 0x269b71, 0x269b7b, 0x269ba0, 0x269be6, 0x269c1e, 0x269c26, 0x269ce0, 0x269d07, 0x269d83], perception::update),
    method(0x269e60, 937, 0xf6ad_6799_ce19_1fb4, &[0x269e7c, 0x269eeb, 0x26a008, 0x26a07c, 0x26a0c9, 0x26a0d9, 0x26a0e2, 0x26a117], perception::consider),
    method(0x26a210, 254, 0x6813_afb1_f742_f79d, &[0x26a304], prop::refresh),
    method(0x26a310, 356, 0xfe84_bf1f_fbf4_0da9, &[0x26a3a0, 0x26a3eb, 0x26a453], prop::init),
    method(0x26a4f0, 579, 0xf19b_7fdb_5d46_eaf3, &[0x26a514, 0x26a6e6, 0x26a6fe, 0x26a71b], prop::allocate),
    method(0x26a860, 109, 0xcf13_e991_795a_5224, &[0x26a886, 0x26a8ba, 0x26a8c5], prop::new_prop),
    method(0x26aa40, 163, 0xccfe_9288_a42b_2fbd, &[0x26aaa3], prop::add_reference),
    method(0x26ace0, 234, 0x4953_5adb_3396_9f56, &[0x26ad35, 0x26ad43, 0x26ad70], prop::create_reference),
    method(0x26ae30, 741, 0xfe32_a4a9_32fc_2c26, &[0x26b00b], memory::deleted),
    method(0x26b290, 916, 0x565b_ec86_c6cc_18c4, &[0x26b5cb, 0x26b5fe], perception::behavior),
    method(0x26b900, 320, 0xed85_3f7a_0e62_c51d, &[0x26b910, 0x26b943, 0x26b9af, 0x26b9e1, 0x26b9f6, 0x26ba05], dialogue::team),
    method(0x26ba40, 30, 0x862e_4429_9e89_37ec, &[0x26ba55], dialogue::found),
    method(0x26ba60, 507, 0x84f2_9ba2_3d18_f4b5, &[0x26bb29, 0x26bb3e, 0x26bb79, 0x26bb89, 0x26bbaa, 0x26bbca, 0x26bc3e], dialogue::search),
    method(0x26bc60, 307, 0x27e0_8d32_c92a_28c6, &[0x26bc95, 0x26bd41], clump::postcombat),
];

// Target and stack cleanup. Kept for native pruning and the call oracle.
const CALLEES: &[(u32, u32)] = &[
    (0x2b400, 0),
    (0x30bf0, 0),
    (0x3ea30, 0),
    (0x6b380, 0),
    (0xb83b0, 8),
    (0xb8460, 8),
    (0xb8540, 4),
    (0xb9dd0, 0),
    (0xbadc0, 4),
    (0xbaeb0, 4),
    (0xbaf80, 0),
    (0xbba80, 0),
    (0xbec70, 0),
    (0xbfe60, 4),
    (0xd0620, 0),
    (0xd0690, 0),
    (0xe5280, 0),
    (0x11c010, 4),
    (0x11e000, 0),
    (0x11e130, 0),
    (0x13de30, 12),
    (0x13e2d0, 4),
    (0x14a280, 0),
    (0x15e020, 8),
    (0x1697c0, 24),
    (0x16b840, 0),
    (0x16ba40, 0),
    (0x16bc00, 0),
    (0x1b0710, 0),
    (0x1b6070, 8),
    (0x1c8180, 0),
    (0x1c8df0, 24),
    (0x1caa40, 0),
    (0x1caae0, 0),
    (0x1cab80, 0),
    (0x1df560, 0),
    (0x1e1e50, 8),
    (0x1e1f20, 0),
    (0x1e2a90, 4),
    (0x1e3b00, 16),
    (0x1e46c0, 0),
    (0x1e4990, 0),
    (0x1e4a10, 0),
    (0x1e4a50, 0),
    (0x1e51a0, 0),
    (0x1e5240, 0),
    (0x1e5280, 4),
    (0x1f90f0, 4),
    (0x1f9240, 4),
    (0x204ec0, 8),
    (0x205010, 0),
    (0x20f040, 0),
    (0x2104b0, 4),
    (0x210690, 0),
    (0x210770, 0),
    (0x210850, 0),
    (0x25c3e0, 0),
    (0x25ccd0, 12),
    (0x25d690, 0),
    (0x25d740, 0),
    (0x25f7b0, 12),
    (0x25fb60, 12),
    (0x25fc30, 12),
    (0x25fd50, 12),
    (0x25fe50, 12),
    (0x25fee0, 12),
    (0x25ff90, 12),
    (0x260060, 8),
    (0x2600a0, 4),
    (0x260160, 0),
    (0x260530, 0),
    (0x2605d0, 16),
    (0x260670, 32),
    (0x261510, 8),
    (0x261ec0, 24),
    (0x262180, 32),
    (0x2623a0, 12),
    (0x2624d0, 4),
    (0x262890, 4),
    (0x262a30, 4),
    (0x262b40, 4),
    (0x267840, 8),
    (0x267a80, 4),
    (0x268700, 0),
    (0x2687a0, 0),
    (0x268840, 0),
    (0x268900, 0),
    (0x2689d0, 0),
    (0x268bb0, 0),
    (0x268c90, 0),
    (0x269040, 8),
    (0x2691b0, 4),
    (0x269250, 8),
    (0x2694d0, 0),
    (0x269580, 0),
    (0x269870, 0),
    (0x269de0, 16),
    (0x269e60, 20),
    (0x26a210, 0),
    (0x26a310, 4),
    (0x26a480, 4),
    (0x26a4f0, 8),
    (0x26a740, 0),
    (0x26a7d0, 0),
    (0x26a860, 0),
    (0x26a8d0, 0),
    (0x26a960, 4),
    (0x26aa40, 0),
    (0x26aaf0, 8),
    (0x26abd0, 0),
    (0x26add0, 0),
    (0x26b120, 0),
    (0x26b1d0, 0),
    (0x26b230, 0),
    (0x26b290, 4),
    (0x26b630, 12),
    (0x26b660, 12),
    (0x26b6b0, 12),
    (0x26b6e0, 12),
    (0x26b700, 12),
    (0x26b750, 12),
    (0x26b8a0, 0),
    (0x26b900, 4),
    (0x26bda0, 4),
    (0x26c2d0, 0),
    (0x26c590, 24),
    (0x270590, 4),
    (0x270750, 12),
    (0x271300, 8),
    (0x2715a0, 0),
    (0x272a00, 0),
    (0x272af0, 0),
    (0x28e200, 4),
    (0x290c80, 0),
    (0x29d6c0, 4),
    (0x29d7b0, 24),
    (0x29db90, 0),
    (0x29e050, 12),
    (0x321460, 0),
];
