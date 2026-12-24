//! Particle system and texture cache callbacks. Simulation and draw handlers
//! share guest data layout only. Each external renderer, allocation and I/O
//! call yields back to dispatch with the guest's continuation.
//! See docs/recompiler/emit/lift-pruning.md.
use crate::callback_abi::{finish_simd, fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use iced_x86::Code;
use ir::SseOp;
use runtime::{
    CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;
mod bitmap;
mod cache;
mod draw;
mod emission;
mod format;
mod scalar_math;
mod systems;
#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:particle-state-method";
pub(crate) const NAME: &str = "Particle state method";
const SYSTEMS: u32 = 0x510c74;
const LOCATIONS: u32 = 0x51ec8c;
const TAGS: u32 = 0x4e3b44;
const NONE: u32 = u32::MAX;
const CF: u32 = 1;
const OF: u32 = 0x800;
type Step = Result<TransferAbi, GuestFault>;
type Method = fn(u32, &mut CpuAbi, &mut Guest) -> Step;
struct Site {
    entry: u32,
    len: usize,
    hash: u64,
    run: Method,
    resumes: &'static [u32],
    targets: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: Method,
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

#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x12c290, 65, 0x913f3916465308d5, cache::close, &[0x12c29d, 0x12c2c9], &[0x12d0a0, 0x13d8b0]),
    site(0x12c2e0, 277, 0x6edaec40641a981e, cache::idle_five_times_per_second, &[0x12c2fe], &[0x13d950]),
    site(0x12c400, 72, 0x2fb3a4db1f2b1564, cache::idle_stolen_blocks, &[0x12c421], &[]),
    site(0x12c450, 213, 0x00ce203338bd1498, cache::predict_idle, &[0x12c48a, 0x12c4ed, 0x12c4fc, 0x12c510], &[0x16bc00, 0x12ccf0, 0x12ce00, 0x16ba40]),
    site(0x12c530, 122, 0x287a7656c74097c5, cache::reset_lruv_age, &[], &[]),
    site(0x12c5b0, 73, 0x35740879ebafbd74, cache::lruv_idle, &[0x12c5bd, 0x12c5d8], &[0x12c530, 0x13d230]),
    site(0x12c640, 302, 0xcafcc1c6f7cd5014, format::load_low_detail_textures, &[0x12c65d, 0x12c691, 0x12c719, 0x12c73e, 0x12c755], &[0x122c70, 0x2d15da, 0x213760, 0x2d2084]),
    site(0x12c820, 317, 0x0553e3f7a41edd52, format::initialize_low_detail_hardware_format, &[0x12c887], &[0x359e0]),
    site(0x12c960, 47, 0x278142d3783a977d, format::bitmap_get_low_detail_format, &[0x12c98a], &[0x12c820]),
    site(0x12c990, 375, 0x1e9d7d0ed36948d9, bitmap::get_specified_texture, &[0x12ca12, 0x12ca76, 0x12ca89, 0x12ca8e, 0x12caa8], &[0x12d5a0, 0x120ce0, 0x2d2084, 0x125d60]),
    site(0x12cb10, 101, 0x2fca028572f23fd6, bitmap::compute_ideal_texture_size, &[], &[]),
    site(0x12cb80, 130, 0xe3836bef6f5c425e, bitmap::bitmap_permanently_lock, &[0x12cbc7], &[0x12c990]),
    site(0x12cc10, 151, 0xb4e43e4c861fbe9d, bitmap::predict, &[0x12cc6c, 0x12cc8b, 0x12cc98], &[0x16b840, 0x3314b0]),
    site(0x12ccb0, 54, 0x1676eef41a428473, bitmap::cache_usage_is_game, &[], &[]),
    site(0x12ccf0, 260, 0x621c3f7bfcf1958c, bitmap::bitmap_get_hardware_format_fast_path, &[0x12cd46, 0x12cd5c], &[0x12ccb0, 0x12c960]),
    site(0x12ce00, 658, 0xc577eb119088f051, bitmap::bitmap_get_hardware_format_slow_path, &[0x12cec1, 0x12cf1a, 0x12cf37, 0x12cf8f], &[0x12c820, 0x12ccb0, 0x12cb10, 0x12c990]),
    site(0x12d160, 51, 0x116d394b18b2becb, cache::usage_block_proc, &[], &[]),
    site(0x12d520, 113, 0x4369d6342cf74df9, cache::free, &[0x12d54b, 0x12d578, 0x12d58e], &[0x2d15da, 0x13d830]),
    site(0x12d5a0, 295, 0xc50e9bc84ac20c93, format::start_loading_bitmap, &[0x12d5d8, 0x12d62b, 0x12d673, 0x12d6a5], &[0x13d370, 0x16b910, 0x12d6d0, 0x213760]),
    site(0x12d6d0, 468, 0x6dd231a8e4212361, format::initialize_hardware_format, &[0x12d728, 0x12d7b5], &[0x1365a0, 0x359e0]),
    site(0x173ba0, 98, 0x41bf564a894d485c, emission::update_state_list, &[0x173bf1], &[0x248df0]),
    site(0x173c10, 30, 0xcfce2282b5c789c0, emission::update_states, &[0x173c2a], &[0x173ba0]),
    site(0x173c30, 93, 0xd2cb6a55643fc233, emission::shader_context_function, &[], &[]),
    site(0x173c90, 24, 0xf0b094e634f7ce32, draw::render_transparent, &[0x173ca4], &[0x174f80]),
    site(0x173cb0, 207, 0x0559395cb9406027, draw::build_opaque, &[0x173ce9, 0x173cf0], &[0x137bd0]),
    site(0x173d80, 91, 0x7f47663ef511cec6, draw::render_opaque, &[0x173dcc], &[0x174f80]),
    site(0x173ee0, 226, 0xa1bc27789519b0f0, systems::initialize_for_new_structure_bsp, &[0x173f7d, 0x173fbd], &[0x14a280, 0x175180]),
    site(0x173fd0, 430, 0xe52802589cb03664, systems::create, &[0x173ffc, 0x17401a, 0x17402d, 0x174176], &[0x137bd0, 0x178af0, 0x16b840, 0x178b30]),
    site(0x174180, 156, 0xe72282447b4dbabe, systems::destroy, &[0x1741a4, 0x1741d2, 0x1741d8, 0x174208, 0x174215], &[0x1753f0, 0x175100, 0x174180, 0x178b80, 0x16ba40]),
    site(0x174220, 498, 0x1fb80719cc9ed8c7, draw::submit_systems, &[0x174234, 0x17427d, 0x1742b7, 0x1742db, 0x174311, 0x17433f, 0x1743c3, 0x1743e4], &[0x16bc00, 0x1751d0, 0x3eb20, 0x155760, 0x17afd0, 0x174420]),
    site(0x174f80, 225, 0xf6dbaa8dd81431db, draw::render, &[0x174f8d, 0x174f95, 0x174fa6, 0x174fb1, 0x174fc9, 0x17505b], &[0x1751d0, 0x137bd0, 0x16e210, 0x25ca0, 0x3f71d0]),
    site(0x175070, 130, 0x19cc5b15335f969b, systems::add_to_list, &[], &[]),
    site(0x175100, 128, 0x2c6d4705ec6d4ab9, systems::remove_from_list, &[], &[]),
    site(0x175180, 72, 0xc3b0322bc62d6a86, systems::set_location, &[0x1751bb], &[0x175180]),
    site(0x1751d0, 151, 0x22daf2c751219d83, systems::get_particle_system_definition, &[0x175251, 0x175259, 0x175265], &[0x1751d0, 0x137bd0]),
    site(0x175270, 292, 0xc1c6222dcec06cb8, emission::pulse, &[0x1752a3, 0x1752d0, 0x17535e, 0x175385], &[0x248620, 0x248d90, 0x173ba0, 0x248970]),
    site(0x1753a0, 66, 0xadb670abf962faf3, emission::get_active_particle_count, &[0x1753d2], &[0x248d50]),
    site(0x1753f0, 59, 0x9ffbbf7028dc58df, emission::release_particles, &[0x17541b], &[0x2486e0]),
    site(0x175430, 476, 0xb0f7f95e5a6a23f5, emission::add_particle, &[0x17556d, 0x175592, 0x1755eb, 0x175602], &[0x248620, 0x248d90, 0x173c10, 0x248cc0]),
    site(0x175a80, 204, 0xc341ae58be046bd1, emission::update_tint_color, &[0x175a99, 0x175ad7, 0x175aef, 0x175afa, 0x175b37], &[0x131bb0, 0x131ed0]),
];
pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

fn invoke(site: &Site, pc: u32, c: &mut CpuAbi, ctx: &mut ExecCtx) -> Step {
    let result = (site.run)(pc, c, &mut ctx.memory());
    match result {
        Err(e)
            if e.len == 1
                && e.access == Access::Execute
                && e.reason == FaultReason::InvalidOperation =>
        {
            c.eip = e.addr;
            let pc = e.addr;
            let pending = c.x87.status & ir::x87::SW_ES != 0;
            let event = if pending {
                runtime::Event::GuestException {
                    pc,
                    saved_eip: pc,
                    exception: runtime::events::GuestException::FpError {
                        status: c.x87.status,
                    },
                    backtrace: ctx.backtrace(pc),
                }
            } else {
                runtime::Event::GeneratedStop {
                    pc,
                    saved_eip: pc,
                    reason: runtime::events::StopReason::Unmodelled,
                    backtrace: ctx.backtrace(pc),
                }
            };
            let id = ctx.emit(event);
            Ok(if pending {
                TransferAbi::fault(id)
            } else {
                TransferAbi::stop(id)
            })
        }
        Err(e)
            if e.len == 0
                && e.access == Access::Execute
                && e.reason == FaultReason::InvalidOperation =>
        {
            c.eip = e.addr;
            Ok(finish_simd(c, ctx, TransferAbi::fault(0)))
        }
        other => other,
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown particle state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate particle state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected particle state method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |c, ctx, _| invoke(site, entry, c, ctx));
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |c, ctx, pc| {
                invoke(site, pc, c, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn word(m: &Guest, a: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(m.read(a)?))
}

fn signed_word(m: &Guest, a: u32) -> Result<u32, GuestFault> {
    Ok(word(m, a)? as i16 as u32)
}

fn low(r: &mut u32, b: u8) {
    *r = (*r & !255) | u32::from(b);
}

fn test_byte(c: &mut CpuAbi, b: u8) {
    logic_flags(c, b as i8 as u32);
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn reserve(c: &mut CpuAbi, n: u32) {
    cmp(c, c.esp, n);
    c.esp = c.esp.wrapping_sub(n);
}

fn release(c: &mut CpuAbi, n: u32) {
    add_flags(c, c.esp, n);
    c.esp = c.esp.wrapping_add(n);
}

fn arg(c: &CpuAbi, m: &Guest, n: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(n))
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}
fn set_word(m: &mut Guest, addr: u32, v: u16) -> Result<(), GuestFault> {
    m.write(addr, v.to_le_bytes())
}

fn low_word(r: &mut u32, v: u16) {
    *r = *r & 0xffff0000 | u32::from(v);
}

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16)
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8)
}

fn invalid(addr: u32) -> GuestFault {
    GuestFault {
        addr,
        len: 4,
        access: Access::Read,
        reason: FaultReason::InvalidOperation,
    }
}

fn scalar(c: &CpuAbi, i: usize) -> u32 {
    u128::from_le_bytes(c.xmm[i]) as u32
}

fn load(c: &mut CpuAbi, i: usize, v: u32) {
    c.xmm[i] = u128::from(v).to_le_bytes();
}

fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, dst: usize, rhs: u32) -> Result<(), GuestFault> {
    let lhs = u128::from_le_bytes(c.xmm[dst]);
    let v = ir::interp::sse_op(&mut c.mxcsr, op, &[lhs, rhs.into()]).map_err(|_| GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    })?;
    if matches!(op, SseOp::Comiss | SseOp::Ucomiss) {
        c.eflags = c.eflags & !0x8d5 | v as u32;
        c.eflags_defined |= 0x8d5;
    } else {
        c.xmm[dst] = v.to_le_bytes();
    }
    Ok(())
}

fn above(c: &mut CpuAbi, pc: u32, dst: usize, rhs: u32) -> Result<bool, GuestFault> {
    sse(c, pc, SseOp::Comiss, dst, rhs)?;
    Ok(c.eflags & 0x41 == 0)
}
fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !CF) | carry;
    c.eflags_defined = (c.eflags_defined & !CF) | defined;
    a.wrapping_sub(1)
}

/// A shift's flags over its result's: OF is defined only for a count of one.
fn shifted(c: &mut CpuAbi, carry: u32, overflow: u32, count: u32) {
    c.eflags = (c.eflags & !(CF | OF)) | carry;
    c.eflags_defined |= CF;
    if count == 1 {
        c.eflags |= overflow << 11;
        c.eflags_defined |= OF;
    } else {
        c.eflags_defined &= !OF;
    }
}

/// `shl`; a zero count leaves the flags.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let (result, carry) = (value << count, (value >> (32 - count)) & 1);
    logic_flags(c, result);
    shifted(c, carry, (result >> 31) ^ carry, count);
    result
}

/// `sar` by a fixed count of 1 to 31.
fn sar(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = ((value as i32) >> count) as u32;
    logic_flags(c, result);
    shifted(c, (value >> (count - 1)) & 1, 0, count);
    result
}

fn r(m: &Guest, a: u32, off: u32) -> Result<u32, GuestFault> {
    m.u32(a.wrapping_add(off))
}
fn w(m: &mut Guest, a: u32, off: u32, v: u32) -> Result<(), GuestFault> {
    m.set_u32(a.wrapping_add(off), v)
}
fn slot(c: &mut CpuAbi, handle: u32, stride: u32) -> u32 {
    imul(c, handle & 0xffff, stride)
}
fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    cmp(c, a, b);
    a.wrapping_sub(b)
}
fn inc(c: &mut CpuAbi, v: u32) -> u32 {
    inc_flags(c, v);
    v.wrapping_add(1)
}
fn test(c: &mut CpuAbi, v: u32) -> bool {
    logic_flags(c, v);
    v != 0
}
fn test8(c: &mut CpuAbi, v: u8) -> bool {
    test_byte(c, v);
    v != 0
}
fn store(c: &CpuAbi, m: &mut Guest, off: u32, i: usize) -> Result<(), GuestFault> {
    w(m, c.esp, off, scalar(c, i))
}
fn tag_offset(c: &mut CpuAbi, handle: u32) -> u32 {
    shl(c, handle & 0xffff, 4)
}
fn tag_kind(c: &mut CpuAbi, handle: u32) -> u32 {
    shl(c, handle as i16 as u32, 4)
}
fn shr(c: &mut CpuAbi, v: u32, n: u32) -> u32 {
    let n = n & 31;
    if n == 0 {
        return v;
    }
    logic_flags(c, v >> n);
    shifted(c, v >> (n - 1) & 1, v >> 31, n);
    v >> n
}
const TEXTURES: u32 = 0x4e6454;
const PREDICTIONS: u32 = 0x4e6458;
const LRU: u32 = 0x4e6464;
const BIAS: u32 = 0x4e647c;
const AGE: u32 = 0x4e6488;
