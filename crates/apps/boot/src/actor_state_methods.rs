//! Per-actor update and movement, including the unit link, behavior
//! notifications and control outputs. Resumes use only guest state, so
//! callbacks can move data arrays and change the current behavior.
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

mod control;
mod links;
mod movement;
mod notices;
#[cfg(test)]
mod tests;
mod update;

pub(crate) const FEATURE: &str = "host:actor-state-method";
pub(crate) const NAME: &str = "Actor state method";
const ACTORS: u32 = 0x4f55f0;
const OBJECTS: u32 = 0x4e0300;
const AI: u32 = 0x4f55d0;
const TIME: u32 = 0x510c54;
const CURRENT: u32 = 0x46fc80;
const NONE: u32 = u32::MAX;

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
    site(0x1e0d50, 112, 0x9702b9ee690b1077, links::attach_unit,
        &[0x1e0d9d, 0x1e0da9, 0x1e0dba], &[0x1e1a00, 0x1e1250, 0xcbf60]),
    site(0x1e11b0, 150, 0x1ec49cb2bce342b5, links::set_active,
        &[0x1e11de, 0x1e120d], &[0x1e13f0, 0x268810]),
    site(0x1e1250, 88, 0x54345946c92364f6, links::detach_from_unit,
        &[0x1e12a4], &[0xcbf60]),
    site(0x1e12b0, 315, 0x9ec78d0123648dba, links::test_activation_cluster_bit_vector,
        &[0x1e12d7, 0x1e13af], &[0x1e13f0, 0xbaf80]),
    site(0x1e1740, 132, 0x81ef63a0455601f2, notices::handle_deleted_actor,
        &[0x1e17b4], &[]),
    site(0x1e17d0, 284, 0x20fe11e87ed9adf2, notices::handle_deleted_object,
        &[0x1e1894, 0x1e18d4, 0x1e18e6], &[0x26def0, 0x25aa10]),
    site(0x1e1fd0, 86, 0x905b07fdd2d71af0, control::get_secondary_weapon, &[], &[]),
    site(0x1e2150, 370, 0x42ab2eb17bcb2b5a, notices::flush_prop,
        &[0x1e226e, 0x1e22b4], &[0x28fd90]),
    site(0x1e22d0, 228, 0x605b6a8ada9a5805, notices::flush_position_indices,
        &[0x1e22fc, 0x1e232e, 0x1e23a4], &[0x2628f0, 0x1f86a0]),
    site(0x1e2930, 82, 0xca5f4c65107b378f, control::handle_projectile_attach,
        &[0x1e297f], &[0x25d020]),
    site(0x1e2990, 100, 0x7bfc9f1e8294b796, links::erase,
        &[0x1e29b7, 0x1e29cc, 0x1e29d4, 0x1e29df, 0x1e29ef], &[0x1e2a90, 0xb83b0, 0xb8460, 0xb8540, 0x28e200]),
    site(0x1e2a00, 139, 0xfe0565d660490cb5, links::kill,
        &[0x1e2a34, 0x1e2a6b, 0x1e2a7b, 0x1e2a86], &[0x28e2b0, 0xb7360, 0x1e1a00, 0x203360]),
    site(0x1e3400, 122, 0x27422fe54e895acf, links::change_squad,
        &[0x1e342a, 0x1e3436, 0x1e3445, 0x1e344c, 0x1e345f, 0x1e3473], &[0x1e22d0, 0x203fb0, 0x203ed0, 0x1e13f0, 0x203d70, 0x203f60]),
    site(0x1e34e0, 269, 0x1b0c14cc9e05319a, update::update,
        &[0x1e3517, 0x1e351e, 0x1e3525, 0x1e352a, 0x1e3530, 0x1e3536, 0x1e353c, 0x1e3543, 0x1e3573, 0x1e3579, 0x1e3580, 0x1e3587, 0x1e358e, 0x1e35a3, 0x1e35b3, 0x1e35ba, 0x1e35c1, 0x1e35c8, 0x1e35ce, 0x1e35d5], &[0x1a6f70, 0x1e3790, 0x262ba0, 0x204ca0, 0x26dde0, 0x266640, 0x267c50, 0x1e36d0, 0x258660, 0x1a7cc0, 0x1a82d0, 0x1e3860, 0x1a8320, 0x28f700, 0x25a380, 0x1f3190, 0x1f38c0, 0x298370, 0x1fc7e0, 0x1e4390]),
    site(0x1e36d0, 187, 0x14591bb5befae640, update::memory_update, &[], &[]),
    site(0x1e3790, 207, 0x2ec60a0bd2cb1cb9, update::get_timeslices,
        &[0x1e37bb], &[0x26c120]),
    site(0x1e3860, 186, 0x69e1d68ce1471e4f, update::clear_output, &[], &[]),
    site(0x1e3b00, 93, 0x565d37bdd1d049e3, control::estimate_position,
        &[0x1e3b44], &[0xcb500]),
    site(0x1e4220, 62, 0xb7e262f06f002cc3, control::lower_weapon, &[], &[]),
    site(0x1e4260, 39, 0xe8d3a90ce9c12e03, control::jump, &[], &[]),
    site(0x1e4290, 121, 0x850d46ad3a466e46, control::boost, &[], &[]),
    site(0x1e4310, 121, 0xd0e7dcd5d4755106, control::throw_grenade,
        &[0x1e4365], &[0xe6900]),
    site(0x1f2fe0, 277, 0xf14bb8530d252794, movement::path_step_update,
        &[0x1f302a, 0x1f3034, 0x1f30b3], &[0x1caa40, 0x210850]),
    site(0x1f3100, 134, 0x355bfaab8adfc4eb, movement::advance_path,
        &[0x1f3153, 0x1f3167], &[0x1f2fe0, 0x1f8780]),
    site(0x1f3190, 149, 0x63a6c30f7235a87f, movement::destination_update,
        &[0x1f31c7, 0x1f31dd, 0x1f31e2], &[0x1f8660, 0x1f8a70, 0x1f3430, 0x1f2fe0]),
    site(0x1f3430, 124, 0x2a72debe661a885d, movement::test_destination,
        &[0x1f347a, 0x1f3486, 0x1f3498, 0x1f34a7], &[0x1f8780, 0x1e3920, 0x1f3230]),
    site(0x1f3540, 194, 0x34445ee596c6d0d7, movement::persistent_override_get_movement, &[], &[]),
    site(0x1f50e0, 46, 0xb272f6114d085ed9, movement::move_animation_busy,
        &[0x1f5104], &[0x110ab0]),
    site(0x1f57a0, 66, 0xfc7be0db0f9baf17, movement::impulse_available,
        &[0x1f57d7], &[0xe7020]),
    site(0x1f57f0, 208, 0xf92baa52d99aa4ee, movement::impulse_submit,
        &[0x1f58a4, 0x1f58ba], &[0xe6900]),
    site(0x1f5a60, 67, 0x7c22f1d1d594c1ca, movement::climbing_finish_distance,
        &[0x1f5a89], &[0x10f9b0]),
    site(0x1f5ef0, 58, 0xf680f7d3005b2638, movement::test_movement_type,
        &[0x1f5f22], &[0x10f340]),
    site(0x1f8100, 89, 0x18c0ea88137931dd, movement::test_jump,
        &[0x1f810d, 0x1f8152], &[0x1f8050, 0xfa1a0]),
    site(0x1f8720, 37, 0x9e3ea2684c007b4a, movement::path_failed, &[], &[]),
    site(0x1f9450, 56, 0x6f4b077428157d66, movement::ignored_obstacle_register, &[], &[]),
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
            .map_err(|_| anyhow::anyhow!("unknown actor state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate actor state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected actor state method at {entry:#x}"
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

fn body(m: &Guest, entries: u32, index: u32) -> Result<u32, GuestFault> {
    m.u32(header(entries, index).wrapping_add(8))
}

fn pool(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(ACTORS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    Ok(())
}

fn offset(c: &mut CpuAbi, handle: u32) -> u32 {
    imul(c, handle & 0xffff, 0x888)
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn actor(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    pool(c, m)?;
    c.eax = offset(c, c.eax);
    c.eax = add(c, c.eax, c.edx);
    Ok(())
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
    if op == SseOp::Comiss {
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
