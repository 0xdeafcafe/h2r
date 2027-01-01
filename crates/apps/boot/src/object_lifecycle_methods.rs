//! Object creation, visibility, attachment transforms and disposal.
//! Nested calls may move the table or change links. Each continuation
//! reloads its inputs from the guest registers and stack.
//! See docs/recompiler/emit/lift-pruning.md.
use crate::callback_abi::{finish_simd, fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::{
    CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

mod creation;
mod links;
mod nodes;
#[cfg(test)]
mod tests;
mod visibility;

pub(crate) const FEATURE: &str = "host:object-lifecycle-method";
pub(crate) const NAME: &str = "Object lifecycle method";
const OBJECTS: u32 = 0x4e0300;
const SCENE: u32 = 0x4de2f4;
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
    site(0xb92d0, 213, 0x7ab6d728a43c6255, nodes::object_align_marker_to_matrix, &[0xb9301, 0xb930e, 0xb9324, 0xb932b, 0xb9340, 0xb937f, 0xb939a], &[0x1420f0, 0x141590, 0x142a60, 0xb91d0, 0xb7430]),
    site(0xb93b0, 1236, 0x4a563ff3af701088, nodes::object_attach_to_node, &[0xb94aa, 0xb94b3, 0xb94c8, 0xb94f2, 0xb955d, 0xb9792, 0xb97b4, 0xb97bc, 0xb97c5, 0xb97d7, 0xb97dd, 0xb97eb, 0xb9836, 0xb984b, 0xb9854, 0xb985b, 0xb9869, 0xb9870, 0xb9875, 0xb987a], &[0xb8600, 0xb7300, 0xb87b0, 0xb8840, 0x141590, 0xb91d0, 0xb7430, 0xb9b90, 0xb9d20, 0xbef30, 0xbd020, 0xbaf80, 0xb7290, 0xbba20, 0xb7360, 0x146bf0, 0x1c36f0, 0x278f00]),
    site(0xb98e0, 359, 0x9f503c0bf76c9b4f, nodes::object_detach_from_node, &[0xb9a0f, 0xb9a21, 0xb9a3d], &[0x142a60, 0xb75a0]),
    site(0xb9a50, 63, 0xd35f5938a98bdd58, links::object_stop_having_parent, &[0xb9a8d], &[0xcc590, 0xb9a90]),
    site(0xbb670, 236, 0x3d4d53e2589d5f99, creation::object_new_by_name, &[0xbb6c7, 0xbb751], &[0xbf090, 0xbf0f0]),
    site(0xbb950, 204, 0x787ae2de5fa0bbd9, links::object_set_garbage, &[], &[]),
    site(0xbba80, 895, 0x0fafe2d9e28a98b8, visibility::object_visible_to_any_player, &[0xbbb1a, 0xbbb48, 0xbbbe6, 0xbbc4a, 0xbbcd3, 0xbbd62, 0xbbdbd], &[0xb8a80, 0xb8b20, 0x16bc00, 0xb8d30, 0xc8880, 0x30bf0]),
    site(0xbc1d0, 171, 0x3837b09f95be579c, nodes::object_force_inside_bsp, &[0xbc23f, 0xbc267], &[0x1697c0, 0xb75a0]),
    site(0xbe6d0, 134, 0xdfc2bc8b0de6daea, links::attachment_get_primary_scale, &[0xbe72b], &[0xbab40]),
    site(0xbeb30, 310, 0x1dbb64e4f695367a, links::object_is_or_contains_player, &[0xbeb5b, 0xbeb9a], &[0xbadc0, 0xbeb30]),
    site(0xbee60, 204, 0xbaff83a86e40aee0, links::attachments_delete, &[0xbeec6, 0xbeed3, 0xbeeda, 0xbeee2, 0xbeeed], &[0xc3260, 0x16ba40, 0x177610, 0xbd090, 0x17bbd0]),
    site(0xbf0f0, 207, 0x10d95b9173cfc600, creation::object_new_from_scenario_internal, &[0xbf157, 0xbf16f, 0xbf17e, 0xbf18b, 0xbf19e, 0xbf1a4], &[0xd5060, 0xa7640, 0xb7b40, 0x108b10, 0xbf050, 0xa7870]),
    site(0xbfa40, 491, 0xfc53c2f384f71650, nodes::object_reverse_compute_node_orientations_from_matrices, &[0xbfae3, 0xbfb2b, 0xbfb3b, 0xbfba2, 0xbfbb5, 0xbfbbe, 0xbfbf5, 0xbfc00], &[0xb8bd0, 0xbdc40, 0x141590, 0x142a60, 0x141f60, 0x142360]),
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
            .map_err(|_| anyhow::anyhow!("unknown object lifecycle method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && (dispatch.has_generated(entry)
                    || !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc))),
            "duplicate object lifecycle method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected object lifecycle method at {entry:#x}"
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

fn header(entries: u32, index: u32) -> u32 {
    entries.wrapping_add((index & 0xffff) * 12)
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
    let result = ((value as i32) >> count) as u32;
    logic_flags(c, result);
    shifted(c, (value >> (count - 1)) & 1, 0, count);
    result
}

fn index3(c: &mut CpuAbi, handle: u32) -> u32 {
    let index = handle & 0xffff;
    logic_flags(c, index);
    index * 3
}

fn pool(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    Ok(())
}

fn from_offset(m: &Guest, entries: u32, scaled: u32) -> Result<u32, GuestFault> {
    m.u32(entries.wrapping_add(scaled.wrapping_mul(4)).wrapping_add(8))
}

fn tag(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.eax = shl(c, c.eax & 0xffff, 4);
    c.eax = m.u32(c.ecx.wrapping_add(c.eax).wrapping_add(8))?;
    Ok(())
}
