//! Texture binding, shader submission bookkeeping and dynamic light records,
//! as native Rust. Guest memory is read and written in the retail order,
//! callees stay guest calls with their retail return addresses, and registers,
//! flags, XMM and MXCSR are left as the originals leave them.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

mod lights;
mod rasterizer;
mod submit;

pub(crate) const FEATURE: &str = "host:render-submission";
pub(crate) const NAME: &str = "Render submission routine";

pub(super) type Step = Result<TransferAbi, GuestFault>;
pub(super) type Fault<T = ()> = Result<T, GuestFault>;

pub(super) struct Site {
    pub(super) entry: u32,
    /// The body's length and [`fnv32`], so only the retail bytes bind.
    pub(super) len: usize,
    pub(super) hash: u32,
    pub(super) run: fn(&mut CpuAbi, &mut Guest) -> Step,
    /// The return addresses of its calls, and the code after each.
    pub(super) pcs: &'static [u32],
    pub(super) resume: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    pub(super) targets: &'static [u32],
}

pub(super) fn no_resume(pc: u32, _: &mut CpuAbi, _: &mut Guest) -> Step {
    Err(GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::Unmapped,
    })
}

pub(super) const fn leaf(
    entry: u32,
    len: usize,
    hash: u32,
    run: fn(&mut CpuAbi, &mut Guest) -> Step,
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        pcs: &[],
        resume: no_resume,
        targets: &[],
    }
}

macro_rules! site {
    ($entry:expr, $len:expr, $hash:expr, $run:path, $resume:path, $pcs:expr, $targets:expr) => {
        Site {
            entry: $entry,
            len: $len,
            hash: $hash,
            run: $run,
            pcs: &$pcs,
            resume: $resume,
            targets: &$targets,
        }
    };
}
pub(super) use site;

#[rustfmt::skip]
static SITES: &[Site] = &[
    site!(0x012310, 77, 0xd2647d73, rasterizer::load_bitmap, rasterizer::load_bitmap_resume,
        [0x01234c, 0x01235b], [0x012ccf0, 0x012ce00]),
    leaf(0x014280, 102, 0xc3234bfe, rasterizer::vblank),
    site!(0x0142f0, 145, 0x9e5c971f, rasterizer::blend_function, rasterizer::blend_resume,
        [0x014312, 0x01433c, 0x01435a, 0x014378], [0x3f5cf0]),
    site!(0x014390, 46, 0x5f91d200, rasterizer::bitmap_data, rasterizer::bitmap_data_resume,
        [0x01439e], [0x012310]),
    site!(0x014480, 107, 0x22ed1ccf, rasterizer::direct_non_blocking, rasterizer::direct_resume,
        [0x0144b6, 0x0144c4, 0x0144d4], [0x137550, 0x012360, 0x014390]),
    site!(0x0144f0, 106, 0x78745100, rasterizer::set_texture, rasterizer::set_texture_resume,
        [0x014525, 0x014544, 0x014555], [0x137550, 0x014390]),
    site!(0x014560, 160, 0x94c2d784, rasterizer::non_blocking, rasterizer::non_blocking_resume,
        [0x01459d, 0x0145a7, 0x0145cb, 0x0145d9], [0x137550, 0x012360, 0x014390]),
    site!(0x015180, 50, 0x9357d83e, rasterizer::pixel_shader, no_resume, [], [0x3fa3d0]),
    site!(0x0152a0, 199, 0xa0283ccf, rasterizer::model_skinning, rasterizer::skinning_resume,
        [0x0152e7, 0x0152fb, 0x015363], [0x3f7230, 0x3f7330]),
    site!(0x015680, 153, 0xae199e8c, rasterizer::stipple_mode, rasterizer::stipple_resume,
        [0x0156a6, 0x0156c0, 0x0156db, 0x0156f1, 0x015705, 0x015717], [0x3f5cf0, 0x3f5b20]),
    leaf(0x015cd0, 45, 0x37336ea9, rasterizer::hack_palette),
    leaf(0x016ae0, 39, 0x98404466, submit::real_to_long_floor),
    leaf(0x016f60, 154, 0xc60d651c, submit::bitmaps),
    site!(0x017420, 168, 0xf9c8878c, submit::volatile_state, submit::volatile_resume,
        [0x0174a4, 0x0174ae, 0x0174b8, 0x0174c2], [0x0176a0, 0x017960, 0x017b60, 0x018560]),
    site!(0x0174d0, 125, 0xb0b3fed4, submit::volatile_bitmap_state, submit::volatile_bitmap_resume,
        [0x017548], [0x017550]),
    site!(0x0189a0, 231, 0x2bcaf932, submit::texture_states, submit::texture_states_resume,
        [0x018a5a, 0x018a64], [0x3f5ea0, 0x3f5ef0]),
    site!(0x018e80, 92, 0x548881d2, submit::dirty_constants, submit::dirty_constants_resume,
        [0x018eb3], [0x3f7230]),
    site!(0x019be0, 191, 0x4863b37a, submit::pass_vertex_constants, submit::pass_vertex_resume,
        [0x019c64], [0x01b2c0]),
    leaf(0x01bd50, 155, 0xe1e1e71d, submit::signal_extern),
    leaf(0x01be50, 95, 0x40b7f959, submit::signal_light),
    site!(0x01c0d0, 204, 0xfce35001, submit::offscreen_textures, submit::offscreen_resume,
        [0x01c11b, 0x01c12e, 0x01c141, 0x01c154, 0x01c167, 0x01c189, 0x01c19a],
        [0x0352e0, 0x035510, 0x016610, 0x014bc0, 0x016b10]),
    site!(0x0c0040, 92, 0x36bcc72a, lights::new_map, lights::new_map_resume,
        [0x0c0053, 0x0c007a, 0x0c0089], [0x16b7a0]),
    site!(0x0c01c0, 106, 0x551696bd, lights::delete_all, lights::delete_all_resume,
        [0x0c0228], [0x0c3260]),
    site!(0x0c0230, 273, 0xa954e942, lights::new_attached, lights::new_attached_resume,
        [0x0c029c, 0x0c0328], [0x16b840, 0x0c0c80]),
    site!(0x0c09c0, 133, 0x0dcb6fb4, lights::place, lights::place_resume,
        [0x0c0a2f], [0x0c0520]),
    site!(0x0c1670, 163, 0x3386d52a, lights::deleted_object, lights::deleted_object_resume,
        [0x0c1711], [0x0c3260]),
    leaf(0x0c1930, 78, 0x97a5ad51, lights::geometry_from_definition),
    leaf(0x0c1980, 104, 0x5587e767, lights::geometry_from_scenario),
    site!(0x0c19f0, 130, 0xfb91739b, lights::geometry, lights::geometry_resume,
        [0x0c1a49, 0x0c1a54], [0x0c1930, 0x0c1980]),
    site!(0x0c2c50, 162, 0x425aba84, lights::lod_sphere, lights::lod_sphere_resume,
        [0x0c2c78, 0x0c2cae, 0x0c2cc6], [0x0c19f0, 0x0c35a0, 0x1df080]),
    site!(0x0c38e0, 104, 0xc2755cfd, lights::index_from_name, lights::index_resume,
        [0x0c390b], [0x16bc00]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The bodies these routines call, which the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

// A zero-width execution fault carries #XM through the memory-only body.
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn finish(cpu: &mut CpuAbi, ctx: &mut runtime::ExecCtx, step: Step) -> Step {
    match step {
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

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    install_sites(SITES, FEATURE, NAME, dispatch, x, roots)
}

/// Bind the roots of `feature` to `sites`, which are sorted by entry.
pub(super) fn install_sites(
    sites: &'static [Site],
    feature: &str,
    name: &'static str,
    dispatch: &mut Dispatch,
    x: &Xbe<'_>,
    roots: &[Root],
) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == feature) {
        let entry = root.entry;
        let index = sites
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown {name} at {entry:#x}"))?;
        let site = &sites[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && (dispatch.has_generated(entry) || !site.pcs.iter().any(|&pc| dispatch.resume_claimed(pc))),
            "duplicate {name} or resume at {entry:#x}"
        );
        ensure!(
            fnv32(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected {name} at {entry:#x}"
        );
        dispatch.register_override(entry, name, move |cpu, ctx, _| {
            let step = (site.run)(cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.pcs.is_empty() {
            dispatch.implement_resumes(entry, site.pcs, move |cpu, ctx, pc| {
                let step = (site.resume)(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

// ---- instructions ----

pub(super) const CF: u32 = 1;
pub(super) const PF: u32 = 1 << 2;
pub(super) const AF: u32 = 1 << 4;
pub(super) const ZF: u32 = 1 << 6;
pub(super) const SF: u32 = 1 << 7;
pub(super) const DF: u32 = 1 << 10;
pub(super) const OF: u32 = 1 << 11;
pub(super) const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

/// Writes the `written` flags from `value`; the `undefined` ones read as zero
/// and lose their validity bit.
pub(super) fn flags(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = c.eflags & !(written | undefined) | value & written;
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

pub(super) fn result_bits(r: u32) -> u32 {
    u32::from(r >> 31 != 0) * SF
        | u32::from(r == 0) * ZF
        | u32::from((r as u8).count_ones() % 2 == 0) * PF
}

pub(super) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(super) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

pub(super) fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

pub(super) fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 16);
}

pub(super) fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

pub(super) fn or(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a | b);
    a | b
}

/// `xor r, r`.
pub(super) fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

pub(super) fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

/// An 8-bit logic result: SF comes from bit 7.
pub(super) fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

pub(super) fn test16(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u16 as i16 as u32);
}

pub(super) fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

/// `dec`, which preserves the carry.
pub(super) fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    sub_flags(c, a, 1, 32);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | defined;
    a.wrapping_sub(1)
}

/// AF, and OF past a count of one, are undefined after a shift.
fn shifted(c: &mut CpuAbi, r: u32, carry: u32, overflow: u32, n: u32) {
    let one = if n == 1 { OF } else { 0 };
    flags(
        c,
        result_bits(r) | carry * CF | overflow * OF,
        CF | PF | ZF | SF | one,
        AF | (OF & !one),
    );
}

pub(super) fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let n = n & 31;
    if n == 0 {
        return a;
    }
    let r = a << n;
    let carry = (a >> (32 - n)) & 1;
    shifted(c, r, carry, (r >> 31) ^ carry, n);
    r
}

/// `shr a, n` with `0 < n < 32`.
pub(super) fn shr(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a >> n;
    shifted(c, r, (a >> (n - 1)) & 1, a >> 31, n);
    r
}

/// `sar a, n` with `1 < n < 32`.
pub(super) fn sar(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = ((a as i32) >> n) as u32;
    shifted(c, r, (a >> (n - 1)) & 1, 0, n);
    r
}

pub(super) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    flags(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

/// `bsf`; a zero source sets ZF and keeps `old`.
pub(super) fn bsf(c: &mut CpuAbi, old: u32, source: u32) -> u32 {
    flags(c, u32::from(source == 0) * ZF, ZF, CF | PF | AF | SF | OF);
    if source == 0 {
        old
    } else {
        source.trailing_zeros()
    }
}

/// `lea r, [r+r*2]` and friends: no flags.
pub(super) fn times(value: u32, factor: u32) -> u32 {
    value.wrapping_mul(factor)
}

pub(super) fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

pub(super) fn equal(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

pub(super) fn sign(c: &CpuAbi) -> bool {
    c.eflags & SF != 0
}

pub(super) fn less(c: &CpuAbi) -> bool {
    (c.eflags & SF != 0) != (c.eflags & OF != 0)
}

pub(super) fn less_or_equal(c: &CpuAbi) -> bool {
    equal(c) || less(c)
}

pub(super) fn low8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

pub(super) fn low16(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

pub(super) fn byte(g: &Guest, addr: u32) -> Fault<u32> {
    g.u8(addr).map(u32::from)
}

pub(super) fn half(g: &Guest, addr: u32) -> Fault<u32> {
    Ok(u32::from(u16::from_le_bytes(g.read(addr)?)))
}

pub(super) fn signed_half(g: &Guest, addr: u32) -> Fault<u32> {
    half(g, addr).map(|v| v as u16 as i16 as u32)
}

pub(super) fn set_byte(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.set_u8(addr, value as u8)
}

pub(super) fn set_half(g: &mut Guest, addr: u32, value: u32) -> Fault {
    g.write(addr, (value as u16).to_le_bytes())
}

/// `rep stosd`, leaving `ecx` and `edi` where a fault stopped it.
pub(super) fn fill(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    while c.ecx != 0 {
        g.set_u32(c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(if c.eflags & DF == 0 {
            4
        } else {
            4u32.wrapping_neg()
        });
        c.ecx -= 1;
    }
    Ok(())
}

pub(super) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    u128::from_le_bytes(c.xmm[r]) as u32
}

/// `movss` from memory, which clears the upper lanes.
pub(super) fn load_ss(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    c.xmm[r] = u128::from(g.u32(addr)?).to_le_bytes();
    Ok(())
}

pub(super) fn store_ss(c: &CpuAbi, g: &mut Guest, r: usize, addr: u32) -> Fault {
    g.set_u32(addr, low_ss(c, r))
}

pub(super) fn sse_value(c: &mut CpuAbi, pc: u32, op: SseOp, args: &[u128]) -> Fault<u128> {
    ir::interp::sse_op(&mut c.mxcsr, op, args).map_err(|_| simd_fault(pc))
}

pub(super) fn sse(c: &mut CpuAbi, pc: u32, op: SseOp, r: usize, source: u32) -> Fault {
    let a = u128::from_le_bytes(c.xmm[r]);
    c.xmm[r] = sse_value(c, pc, op, &[a, source.into()])?.to_le_bytes();
    Ok(())
}

#[cfg(test)]
mod tests;
