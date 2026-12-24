//! Object state, motion, cluster membership and model changes.
//! Each resume takes its inputs from the guest frame, including after a
//! callback changes the object or one of its tables.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{finish_simd, fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{
    CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

mod model;
mod motion;
mod queries;
#[cfg(test)]
mod tests;
mod world;

pub(crate) const FEATURE: &str = "host:object-state-method";
pub(crate) const NAME: &str = "Object state method";

const OBJECTS: u32 = 0x4e0300;
const TAGS: u32 = 0x4e3b44;
const PHYSICS: u32 = 0x51e9b8;
const GLOBALS: u32 = 0x4de2f4;
const NAMES: u32 = 0x4de2d0;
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
    site(0x0b6760, 21, 0xe598baf2a90aeff2, queries::valid, &[], &[]),
    site(0x0b67a0, 29, 0xb352222811f0ddc9, queries::rigid_body_index, &[], &[]),
    site(0x0b7290, 101, 0xe0e234f5c5164d8c, world::activate, &[0x0b72e0], &[0x1c3850]),
    site(0x0b7680, 177, 0x9ddd1ab23b97badf, motion::set_scale,
        &[0x0b76dd, 0x0b772c], &[0x0ba350, 0x0bd020]),
    site(0x0b77d0, 168, 0x01c9f1ba031a356b, motion::set_velocities,
        &[0x0b77e3, 0x0b77ed, 0x0b7865, 0x0b786c, 0x0b7873], &[0x0b7740, 0x1c4b00, 0x0b9b90, 0x0b7360, 0x0bba20]),
    site(0x0b7880, 161, 0x5a1fb52b9e9bc62f, motion::apply_acceleration,
        &[0x0b78b0, 0x0b78de, 0x0b78e5], &[0x1c4c50, 0x0b7360, 0x0bba20]),
    site(0x0b87b0, 100, 0x56ba6fbd4a9b94f5, world::disconnect_map,
        &[0x0b87e0, 0x0b87fe], &[0x0bef30, 0x1cae40]),
    site(0x0b8840, 68, 0x5317964857a24809, world::disconnect_physics, &[0x0b887b], &[0x1d1260]),
    site(0x0b88e0, 90, 0x69dc48a3fa0167ec, world::cluster_payload, &[0x0b890d], &[0x16b430]),
    site(0x0b89b0, 90, 0x54db36c9bf641039, queries::next_collideable, &[], &[]),
    site(0x0b8c40, 81, 0x6d2d154d37a6cb65, queries::attachment_marker, &[], &[]),
    site(0x0b9c60, 127, 0x8285d211a5e3c895, world::set_hidden,
        &[0x0b9c8f, 0x0b9ca1, 0x0b9caa, 0x0b9cc3, 0x0b9cd5, 0x0b9cda], &[0x0b9d20, 0x0bef30, 0x0b8b70]),
    // Include the padding inside the parent walk and the epilogue after the position call.
    site(0x0b9ef0, 200, 0x393672c7df1f68a2, queries::center_of_mass, &[0x0b9fb2], &[0x0b9dd0]),
    site(0x0ba160, 103, 0xa30f537fb32d2b8e, motion::world_matrix,
        &[0x0ba18d, 0x0ba1be], &[0x1420f0, 0x142a60]),
    site(0x0ba300, 72, 0xc017f5143d828cf4, queries::location, &[], &[]),
    site(0x0ba410, 299, 0x2077a90a02e4f536, model::set_permutation,
        &[0x0ba464, 0x0ba4c4, 0x0ba4f2, 0x0ba527, 0x0ba531], &[0x16d1d0, 0x1c5710, 0x16d220, 0x17b1d0, 0x1c54b0]),
    site(0x0ba690, 95, 0x81e09380f22979f6, model::region_information, &[], &[]),
    site(0x0ba6f0, 256, 0xbf2b776938570b74, model::set_state,
        &[0x0ba799, 0x0ba7ce, 0x0ba7d5, 0x0ba7df, 0x0ba7e6], &[0x1c5710, 0x16d660, 0x17b1d0, 0x1c54b0, 0x0b7360]),
    site(0x0bad50, 97, 0x867cb10d29620e9e, queries::change_color, &[], &[]),
    site(0x0bae20, 91, 0x73efe538cbd33094, queries::try_get_typed, &[], &[]),
    site(0x0baff0, 92, 0x9282513dcfe8e72d, queries::closest_point, &[0x0bb01c], &[0x183910]),
    site(0x0bb760, 28, 0xe776e177b86b2331, queries::index_from_name, &[], &[]),
    site(0x0bb880, 100, 0xfc9034e1def88fef, world::deleted_object,
        &[0x0bb8ac, 0x0bb8ca, 0x0bb8d4], &[0x0baeb0, 0x108ef0]),
    site(0x0bc100, 76, 0x14dd755175c256a5, world::cinematic_collision,
        &[0x0bc137, 0x0bc148], &[0x0b8b70]),
    site(0x0bc190, 50, 0xff2a6ce441f16cf6, queries::damage_owner, &[], &[]),
    site(0x0bf090, 93, 0xf15e477f436f4c94, queries::delete_name, &[], &[]),
    site(0x0bf5d0, 37, 0x6155a9dc9727b621, queries::can_interpolate, &[], &[]),
    site(0x0bfc30, 91, 0x233baa6895413b03, world::make_noise, &[0x0bfc6f], &[0x1ca130]),
    site(0x0bfcc0, 81, 0xe6b20b85e3e5e315, world::setup_lightprobes,
        &[0x0bfcec, 0x0bfcfc, 0x0bfd06], &[0x0baeb0, 0x0bfd20]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

fn invoke(site: &Site, pc: u32, c: &mut CpuAbi, ctx: &mut ExecCtx) -> Step {
    let t = (site.run)(pc, c, &mut ctx.memory())?;
    Ok(finish_simd(c, ctx, t))
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown object state method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate object state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected object state method at {entry:#x}"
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

fn table(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    Ok(())
}

fn lookup(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    table(c, m)?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    c.eax = body(m, c.edx, c.eax)?;
    Ok(())
}
