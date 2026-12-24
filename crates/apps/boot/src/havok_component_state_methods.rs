//! The Havok component's runtime state: contact points, impacts, phantom
//! materials, clearing and building bodies, and the constraint and AABB
//! maths, as native Rust. Guest memory is read and written in retail order,
//! calls run at their retail sites, and registers, flags and SSE state are
//! left as the original leaves them. State lives in the guest's registers and
//! stack, so each body takes the address it starts or resumes at.
//! See docs/recompiler/emit/lift-pruning.md.

mod contacts;
mod math;
mod objects;
mod phantom_materials;

use crate::callback_abi::fnv64;
use crate::havok_phantom_methods::{Fault, M, Site, Step, execute, site};
use anyhow::{Result, ensure};
use contacts::*;
use emit::pruned::Root;
use engine::sim_native::{logic_flags, sub_flags};
use math::*;
use objects::*;
use phantom_materials::*;
use runtime::{CpuAbi, Dispatch};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:havok-component-state";
pub(crate) const NAME: &str = "Havok component state method";

/// The Havok memory manager; `+0x10` allocates and `+0x14` frees.
const MEMORY: u32 = 0x480118;
/// The object header table and the tag instance table.
const OBJECTS: u32 = 0x4e0300;
const TAGS: u32 = 0x4e3b44;

const RELEASE_REFERENCE: u32 = 0x279740;

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x1ce210, 200, 0x9747194a42bf42a0, calc_aabb, &[], &[]),
    site(0x1ce2f0, 510, 0xbdc2184904b59a18, set_in_body_space, &[], &[]),
    site(0x1cf400, 278, 0xa3c26528b446cec0, contact_point, &[], &[]),
    site(0x1d01c0, 572, 0xac19b0599c3b5b51, clear_rigid_bodies,
        &[0x1d01fa, 0x1d0211, 0x1d027b, 0x1d028b, 0x1d02bd, 0x1d02cd, 0x1d0323, 0x1d0348,
          0x1d0390, 0x1d03a7, 0x1d03cd, 0x1d03e4],
        &[RELEASE_REFERENCE, 0x3123a0, 0x312530]),
    site(0x1d0400, 459, 0x37a4ae8a7f1366f5, add_contact_point,
        &[0x1d04f7, 0x1d052c, 0x1d0578, 0x1d05bc], &[0x1cf400, 0x1d06c0, 0x1d87b0, 0x2d9160]),
    site(0x1d05d0, 235, 0xd37f84278d419439, remove_contact_point, &[], &[0x1d06c0]),
    site(0x1d06c0, 165, 0xbf7e3cc7bb573de4, remove_contact_point_at,
        &[0x1d0714, 0x1d0762], &[0x1d87b0, 0x2277b0]),
    site(0x1d0770, 251, 0x500f0fe43f7879cc, process_contact_point, &[0x1d0822], &[0x1cf520]),
    site(0x1d1870, 67, 0xbd4556bb939a6a56, deactivate_high_frequency,
        &[0x1d187b, 0x1d18a6], &[0x1d1910, 0x3144b0]),
    site(0x1d1e40, 546, 0x10fe51221297a014, entered_phantom_material,
        &[0x1d1eb7, 0x1d1ef7, 0x1d1fea], &[0x1d1d00, 0x2d91d0]),
    site(0x1d2070, 514, 0xf4d0443d9e09e7d3, left_phantom_material,
        &[0x1d2252, 0x1d2262], &[]),
    site(0x1d5500, 405, 0xc4765aa1ff750462, make_space_for_impact,
        &[0x1d55f7, 0x1d5609, 0x1d5630], &[0x2266a0, 0x227390]),
    site(0x1d6b80, 277, 0x791e4e41ebd9e0a2, build_biped_component,
        &[0x1d6bdd, 0x1d6c32, 0x1d6c42, 0x1d6c8e], &[0xe0dc0, 0x1d01c0, 0x1d5940, 0x1d6d00]),
    site(0x1d8d60, 108, 0x14ac1a7e4a7e59b6, normalize, &[], &[]),
];

fn site_at(entry: u32) -> Option<&'static Site> {
    let i = SITES.binary_search_by_key(&entry, |s| s.entry).ok()?;
    Some(&SITES[i])
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The code the lift must keep.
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
            .ok_or_else(|| anyhow::anyhow!("unknown Havok component state at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok component state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok component state method at {entry:#x}"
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

/// A register the shared loops walk.
type Register = fn(&mut CpuAbi) -> &mut u32;

const EAX: Register = |c| &mut c.eax;
const ECX: Register = |c| &mut c.ecx;
const EDX: Register = |c| &mut c.edx;
const ESI: Register = |c| &mut c.esi;
const EDI: Register = |c| &mut c.edi;

/// Walk the eight-byte properties at `cursor` for `key`, as `cmp; je; inc
/// index; add cursor,8; cmp index,count; jl`. `count` may reload a register
/// before the step. True with `cursor` on the match.
fn find_property(
    m: &mut M,
    key: u32,
    cursor: Register,
    index: Register,
    mut count: impl FnMut(&mut M) -> Fault<u32>,
) -> Fault<bool> {
    loop {
        let at = *cursor(m.c);
        let found = m.r32(at)?;
        m.cmp(found, key);
        if m.zf() {
            return Ok(true);
        }
        let count = count(m)?;
        let old = *index(m.c);
        let next = m.inc(old);
        *index(m.c) = next;
        let at = *cursor(m.c);
        let at = m.add(at, 8);
        *cursor(m.c) = at;
        m.cmp(next, count);
        if !m.less() {
            return Ok(false);
        }
    }
}

impl M<'_> {
    /// `jle` taken.
    fn not_greater(&self) -> bool {
        self.zf() || self.less()
    }

    /// `test r,r`, then `jle` not taken.
    fn positive(&mut self, v: u32) -> bool {
        self.test(v);
        !self.not_greater()
    }

    fn or(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a | b);
        a | b
    }

    /// `lea r,[r+r*scale]`.
    fn lea_scaled(a: u32, scale: u32) -> u32 {
        a.wrapping_add(a.wrapping_mul(scale))
    }

    /// `movsx r,byte ptr [a]`.
    fn r8s(&self, a: u32) -> Fault<u32> {
        Ok(self.r8(a)? as u8 as i8 as u32)
    }

    /// `movsx r,word ptr [a]`.
    fn r16s(&self, a: u32) -> Fault<u32> {
        Ok(self.r16(a)? as u16 as i16 as u32)
    }

    /// `cmp` of two bytes.
    fn cmp8(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a & 0xff, b & 0xff, 8);
    }

    /// `cmp` of two words.
    fn cmp16(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a & 0xffff, b & 0xffff, 16);
    }

    /// `inc byte ptr [a]` or `dec byte ptr [a]`, which keep CF.
    fn step_byte(&mut self, a: u32, up: bool) -> Fault {
        let old = self.r8(a)?;
        let new = if up { old + 1 } else { old.wrapping_sub(1) } & 0xff;
        self.w8(a, new)?;
        let (carry, defined) = (self.c.eflags & 1, self.c.eflags_defined & 1);
        if up {
            logic_flags(self.c, new as u8 as i8 as u32);
            let auxiliary = (old ^ 1 ^ new) & 0x10;
            let overflow = u32::from(old == 0x7f) << 11;
            self.c.eflags = (self.c.eflags & !0x810) | auxiliary | overflow;
            self.c.eflags_defined |= 0x810;
        } else {
            sub_flags(self.c, old, 1, 8);
        }
        self.c.eflags = (self.c.eflags & !1) | carry;
        self.c.eflags_defined = (self.c.eflags_defined & !1) | defined;
        Ok(())
    }
}

/// `mov r8,[..]` into the low byte of `r`.
fn low8(r: u32, v: u32) -> u32 {
    r & !0xff | v & 0xff
}

/// `mov r16,[..]` into the low word of `r`.
fn low16(r: u32, v: u32) -> u32 {
    r & !0xffff | v & 0xffff
}

#[cfg(test)]
mod tests;
