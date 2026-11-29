//! The unit seat iterator (slice 6c of docs/engine/sim-rewrite-objects.md;
//! contracts in docs/engine/object-update.md, "Slice 6c bodies"): `d0620`
//! and `d0690`, which other callers than the unit update's team step use.
//! The rest of `c6b30`'s children are typed in
//! `sim_objects::unit_update` (docs/engine/sim-world-design.md, slice K1).
//! The animation state `111650` is typed (`sim_bridge::sim_units::anim`).
//!
//! Every body is a segment over the retail frame, the retail code block by
//! block, keyed by retail address: at each call and return the eight
//! integer registers, the `xmm` registers, MXCSR and the x87 state are
//! retail's, and every store retail makes is made, stack slots included.
//! Arithmetic flags are left undefined at every transfer: no caller and no
//! callee reads them (`scripts/sim-liveness.py`, docs/engine/object-update.md,
//! "Register liveness").
//!
//! **`d0620 (unit: eax, iterator: ebx)`; `ret`.** `ecx`, `ebp`, `esi`,
//! `edi` pushed. Climbs from the unit through parents while body `+4`
//! bit 26 is set and the parent is a biped or vehicle (`1 << +aa` & 3;
//! the 1 shifted is stored over the saved `ecx` slot, so `ecx` returns
//! 1 after a step); stores the top twice and its first child (`+10`).
//!
//! **`d0690 (iterator: edx) -> al`; `ret`.** `ecx`, `ebx`, `ebp`, `esi`,
//! `edi` pushed; the found byte is the saved `ecx` slot's top byte
//! (`[esp+13]`), so `ecx` returns with it. Walks the hierarchy under the
//! iterator's root (siblings `+c`, children `+10`; a biped or vehicle
//! child with body `+4` bit 26 is entered) and stops at the next biped or
//! vehicle, storing its handle at `+10`, its seat `+1fc` at `+14` and its
//! parent at `+c`. `al` is whether it found one.

use super::functions::ret;
use super::{Cx, Next, Result, unowned};
use guest_layout::points;
use crate::sim_physics::{byte, pop, push};
use runtime::{CpuAbi, Guest};

/// The bodies call no guest function.
pub const GUEST_CALLS: &[u32] = &[];

const NONE: u32 = u32::MAX;
const OBJECTS: u32 = points::OBJECTS.base;

fn at(a: u32, o: u32) -> u32 {
    a.wrapping_add(o)
}

/// Whether `pc` is `entry` or one of `sites`.
fn owned(pc: u32, entry: u32, sites: &[u32]) -> Result<()> {
    if pc == entry || sites.contains(&pc) { Ok(()) } else { Err(unowned(pc)) }
}

fn word16(r: u32, v: u32) -> u32 {
    (r & !0xffff) | (v & 0xffff)
}

// ---------------------------------------------------------------- d0620

/// `1 << cl` against the biped and vehicle types (`test al, 3`).
fn unit_type(c: &mut CpuAbi, g: &Guest, body: u32) -> Result<bool> {
    c.ecx = byte(c.ecx, g.u8(at(body, 0xaa))?);
    c.eax = 1u32 << (c.ecx & 31);
    Ok(c.eax & 3 != 0)
}

/// `d0620 (unit: eax, iterator: ebx)`.
pub(super) fn seats_begin(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    owned(pc, points::UNIT_SEATS_BEGIN.base, &[])?;
    push(c, g, c.ecx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = c.eax;
    c.eax = g.u32(OBJECTS)?;
    c.esi = g.u32(at(c.eax, 0x44))?;
    loop {
        c.eax = c.edi & 0xffff;
        c.ecx = c.eax.wrapping_mul(3);
        c.ebp = g.u32(at(c.esi, c.ecx.wrapping_mul(4)).wrapping_add(8))?;
        c.edx = g.u32(at(c.ebp, 0x14))?;
        if c.edx == NONE {
            break;
        }
        c.eax = g.u32(at(c.ebp, 4))? >> 0x1a;
        if c.eax & 1 == 0 {
            break;
        }
        c.eax = c.edx & 0xffff;
        c.ecx = c.eax.wrapping_mul(3);
        c.eax = g.u32(at(c.esi, c.ecx.wrapping_mul(4)).wrapping_add(8))?;
        c.ecx = 1;
        g.set_u32(at(c.esp, 0xc), c.ecx)?;
        c.ecx = byte(c.ecx, g.u8(at(c.eax, 0xaa))?);
        c.eax = g.u32(at(c.esp, 0xc))? << (c.ecx & 31);
        if c.eax & 3 == 0 {
            break;
        }
        c.edi = c.edx;
    }
    g.set_u32(c.ebx, c.edi)?;
    g.set_u32(at(c.ebx, 4), c.edi)?;
    c.edx = g.u32(at(c.ebp, 0x10))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.set_u32(at(c.ebx, 8), c.edx)?;
    c.ebp = pop(c, g)?;
    c.ecx = pop(c, g)?;
    ret(c, 0)
}

// ---------------------------------------------------------------- d0690

/// `d0690 (iterator: edx) -> al`.
pub(super) fn seats_next(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    owned(pc, points::UNIT_SEATS_NEXT.base, &[])?;
    let it = |c: &CpuAbi, o: u32| c.edx.wrapping_add(o);
    push(c, g, c.ecx)?;
    c.eax = g.u32(c.edx)?;
    let moved = c.eax != g.u32(it(c, 4))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(OBJECTS)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    g.set_u8(at(c.esp, 0x13), 0)?;
    let mut pc = if moved { 0xd0752 } else { 0xd06ab };
    loop {
        pc = match pc {
            0xd06ab => {
                if g.u32(it(c, 8))? == NONE {
                    0xd06e7
                } else {
                    0xd06b1
                }
            }
            // The root's own children first.
            0xd06b1 => {
                c.edi = g.u32(it(c, 8))?;
                c.ecx = c.edi & 0xffff;
                c.eax = c.ecx.wrapping_mul(3);
                c.ecx = g.u32(at(c.ebx, 0x44))?;
                c.esi = g.u32(at(c.ecx, c.eax.wrapping_mul(4)).wrapping_add(8))?;
                c.eax = g.u32(at(c.esi, 0xc))?;
                g.set_u32(it(c, 8), c.eax)?;
                if unit_type(c, g, c.esi)? {
                    0xd0836
                } else if g.u32(it(c, 8))? != NONE {
                    0xd06b1
                } else {
                    0xd06e7
                }
            }
            0xd06e7 => {
                c.ecx = g.u32(c.edx)?;
                c.ebp = g.u32(at(c.ebx, 0x44))?;
                c.ecx = (c.ecx & 0xffff).wrapping_mul(3);
                c.eax = g.u32(at(c.ebp, c.ecx.wrapping_mul(4)).wrapping_add(8))?;
                c.esi = g.u32(at(c.eax, 0x10))?;
                if c.esi == NONE { 0xd0734 } else { 0xd0701 }
            }
            0xd0701 => {
                c.ecx = (c.esi & 0xffff).wrapping_mul(3);
                c.edi = g.u32(at(c.ebp, c.ecx.wrapping_mul(4)).wrapping_add(8))?;
                if unit_type(c, g, c.edi)? {
                    c.ecx = g.u32(at(c.edi, 4))? >> 0x1a;
                    if c.ecx & 1 != 0 { 0xd0734 } else { 0xd072c }
                } else {
                    0xd072c
                }
            }
            0xd072c => {
                c.esi = g.u32(at(c.edi, 0xc))?;
                if c.esi != NONE { 0xd0701 } else { 0xd0734 }
            }
            0xd0734 => {
                g.set_u32(it(c, 4), c.esi)?;
                if c.esi != NONE {
                    c.ecx = g.u32(at(c.ebx, 0x44))?;
                    c.esi &= 0xffff;
                    c.eax = c.esi.wrapping_mul(3);
                    c.eax = g.u32(at(c.ecx, c.eax.wrapping_mul(4)).wrapping_add(8))?;
                    c.ecx = g.u32(at(c.eax, 0x10))?;
                    g.set_u32(it(c, 8), c.ecx)?;
                }
                0xd0752
            }
            0xd0752 => {
                c.eax = g.u32(it(c, 4))?;
                if g.u32(c.edx)? == c.eax {
                    0xd082c
                } else {
                    c.edi = NONE;
                    if c.eax == c.edi { 0xd082c } else { 0xd0768 }
                }
            }
            0xd0768 => {
                if g.u32(it(c, 8))? == c.edi {
                    0xd07aa
                } else {
                    0xd0770
                }
            }
            0xd0770 => {
                c.edi = g.u32(it(c, 8))?;
                c.ecx = c.edi & 0xffff;
                c.eax = c.ecx.wrapping_mul(3);
                c.ecx = g.u32(at(c.ebx, 0x44))?;
                c.esi = g.u32(at(c.ecx, c.eax.wrapping_mul(4)).wrapping_add(8))?;
                c.eax = g.u32(at(c.esi, 0xc))?;
                g.set_u32(it(c, 8), c.eax)?;
                if unit_type(c, g, c.esi)? {
                    // d0854: found; return at once.
                    g.set_u32(it(c, 0x10), c.edi)?;
                    let cx = g.u16(at(c.esi, 0x1fc))?;
                    c.ecx = word16(c.ecx, u32::from(cx));
                    c.edi = pop(c, g)?;
                    g.set_u16(it(c, 0x14), cx)?;
                    c.ecx = g.u32(at(c.esi, 0x14))?;
                    c.esi = pop(c, g)?;
                    c.ebp = pop(c, g)?;
                    c.eax = byte(c.eax, 1);
                    g.set_u32(it(c, 0xc), c.ecx)?;
                    c.ebx = pop(c, g)?;
                    c.ecx = pop(c, g)?;
                    return ret(c, 0);
                }
                c.eax = g.u32(it(c, 8))?;
                c.edi = NONE;
                if c.eax != c.edi { 0xd0770 } else { 0xd07aa }
            }
            0xd07aa => {
                let al = g.u8(at(c.esp, 0x13))?;
                c.eax = byte(c.eax, al);
                if al != 0 {
                    0xd0830
                } else {
                    c.ecx = g.u32(it(c, 4))?;
                    c.ebp = g.u32(at(c.ebx, 0x44))?;
                    c.ecx = (c.ecx & 0xffff).wrapping_mul(3);
                    c.eax = g.u32(at(c.ebp, c.ecx.wrapping_mul(4)).wrapping_add(8))?;
                    c.esi = g.u32(at(c.eax, 0xc))?;
                    if c.esi == c.edi { 0xd0803 } else { 0xd07d0 }
                }
            }
            0xd07d0 => {
                c.ecx = (c.esi & 0xffff).wrapping_mul(3);
                c.edi = g.u32(at(c.ebp, c.ecx.wrapping_mul(4)).wrapping_add(8))?;
                if unit_type(c, g, c.edi)? {
                    c.ecx = g.u32(at(c.edi, 4))? >> 0x1a;
                    if c.ecx & 1 != 0 { 0xd0803 } else { 0xd07fb }
                } else {
                    0xd07fb
                }
            }
            0xd07fb => {
                c.esi = g.u32(at(c.edi, 0xc))?;
                if c.esi != NONE { 0xd07d0 } else { 0xd0803 }
            }
            0xd0803 => {
                c.edi = NONE;
                g.set_u32(it(c, 4), c.esi)?;
                if c.esi != c.edi {
                    c.ecx = g.u32(at(c.ebx, 0x44))?;
                    c.esi &= 0xffff;
                    c.eax = c.esi.wrapping_mul(3);
                    c.eax = g.u32(at(c.ecx, c.eax.wrapping_mul(4)).wrapping_add(8))?;
                    c.ecx = g.u32(at(c.eax, 0x10))?;
                    g.set_u32(it(c, 8), c.ecx)?;
                }
                if g.u32(it(c, 4))? != c.edi { 0xd0768 } else { 0xd082c }
            }
            0xd082c => {
                let al = g.u8(at(c.esp, 0x13))?;
                c.eax = byte(c.eax, al);
                0xd0830
            }
            0xd0830 => {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                c.ebx = pop(c, g)?;
                c.ecx = pop(c, g)?;
                return ret(c, 0);
            }
            // Found among the root's own children: note it and go on.
            0xd0836 => {
                g.set_u32(it(c, 0x10), c.edi)?;
                let cx = g.u16(at(c.esi, 0x1fc))?;
                c.ecx = word16(c.ecx, u32::from(cx));
                g.set_u16(it(c, 0x14), cx)?;
                c.eax = g.u32(at(c.esi, 0x14))?;
                g.set_u8(at(c.esp, 0x13), 1)?;
                g.set_u32(it(c, 0xc), c.eax)?;
                0xd0752
            }
            _ => return Err(unowned(pc)),
        };
    }
}

