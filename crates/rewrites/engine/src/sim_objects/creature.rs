//! The creature post-physics update (slice 11 of
//! docs/engine/sim-rewrite-objects.md; contracts in
//! docs/engine/object-update.md, "Slice 11 bodies"): the `crea`
//! descriptor's slot `+44` (`118b80`). The update `118700` is the typed
//! entry `sim_bridge::sim_creature`.
//!
//! A segment body. Its callees stay guest (`1ec500`, `118b10`, `1d1c10`,
//! `1e68a0`, `1e5a60`), except the wake leaves `baf80` and `bba20`,
//! which [`super::drive`] fuses.
//!
//! **`118b80 (object: stack 0)`; `ret 4`.** Frame: `sub esp, 6c`, then
//! `ebp`, `esi`, `edi`, and `ebx` once the creature has a component (`S`
//! = that `esp`): `[S+10]` the definition, `[S+14]` the out buffer of
//! `b9dd0`, `[S+80]` the object argument, whose low byte becomes
//! `118b10`'s `al`. `edi` holds the object, then the definition `+d4`;
//! `ebp` the body; `ebx` the component record, then the flags word of
//! body `+c0`, then body `+17c`. Without a component it returns at once.
//!
//! In order: the root ancestor (`baf80`) and, unless its body `+c1` bit 0,
//! `1ec500` (body `+10a |= 20` when it answers); `b9dd0`; `118b10`;
//! `1d1c10`; unless both answered 0 and body `+c0` bit 6 is set, the AI
//! post update `1e68a0` (10 arguments) and `1e5a60`; the two byte counters
//! at `+130`, `+131` (one counts up to `fe`, the other is cleared) and
//! bit 0 of `+12d` and bit 7 of `+12c` from `1e5a60`'s answer; then bit 5
//! of `+12c` from the counters against a time threshold.

use super::frame::{set_slot, slot};
use super::sse::{self, Ss};
use super::{Cx, Next, Result, unowned};
use guest_layout::datum::layout::DATA;
use guest_layout::points;
use crate::sim_physics::{ARITH, arithmetic, byte, logic, pop, push, status};
use runtime::{CpuAbi, Guest};

pub const GUEST_CALLS: &[u32] = &[
    0xb9dd0,
    points::OBJECT_ROOT.base,
    0x1ec500,
    0x118b10,
    0x1d1c10,
    0x1e68a0,
    0x1e5a60,
];

const NONE: u32 = u32::MAX;
/// `118b80`'s locals.
const POST_FRAME: u32 = 0x6c;

/// `118b80`'s threshold when definition `+d4` bit 3 is clear (L: seconds).
const THRESHOLD_CLEAR: u32 = 0x0045_dbc0;
/// `118b80`'s threshold when definition `+d4` bit 3 is set.
const THRESHOLD_SET: u32 = 0x0045_dbd4;
/// What both thresholds are multiplied by.
const THRESHOLD_SCALE: u32 = 0x0044_07b8;

/// Every return address of `118b80`'s calls.
pub(super) const CREATURE_POST_SITES: [u32; 7] = [0x118be6, 0x118c00, 0x118c16, 0x118c1d, 0x118c2b, 0x118cc7, 0x118cef];

fn at(base: u32, off: u32) -> u32 {
    base.wrapping_add(off)
}

fn call(target: u32, site: u32) -> Result<Next> {
    Ok(Next::Call { target, site })
}
/// `shl r32, n` with `n > 1`: SF, ZF and PF from the result, CF the last
/// bit shifted out; OF and AF undefined.
fn shifted(c: &mut CpuAbi, result: u32, carry: bool) {
    c.eflags = (c.eflags & !ARITH) | status(result, 1 << 31) | u32::from(carry);
    c.eflags_defined = (c.eflags_defined | ARITH) & !0x810;
}

/// A byte store with the flags of the `or`/`and` that made it.
fn store_flags(c: &mut CpuAbi, g: &mut Guest, addr: u32, f: impl FnOnce(u8) -> u8) -> Result<()> {
    let v = f(g.u8(addr)?);
    g.set_u8(addr, v)?;
    logic(c, v.into(), 0x80);
    Ok(())
}

/// `118e01`/`118e02`: restore, drop the frame, `ret 4`.
fn post_ret(c: &mut CpuAbi, g: &Guest, ebx: bool) -> Result<Next> {
    if ebx {
        c.ebx = pop(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, POST_FRAME, false);
    Ok(Next::Ret { pop: 4 })
}

/// `118d8d`/`118dd8`: `counter * [time+4] > threshold * scale`, with the
/// threshold in `xmm0`; leaves the compare in EFLAGS.
fn past(c: &mut CpuAbi, g: &Guest, counter: u32) -> Result<bool> {
    c.edx = u32::from(g.u8(at(c.ebp, counter))?);
    c.eax = g.u32(points::GAME_TIME.base)?;
    sse::ss(c, Ss::Mul, 0, g.u32(THRESHOLD_SCALE)?);
    sse::cvtsi2ss(c, 1, c.edx);
    sse::ss(c, Ss::Mul, 1, g.u32(at(c.eax, 4))?);
    let (a, b) = (sse::lane0(c, 1), sse::lane0(c, 0));
    sse::comiss(c, a, b);
    Ok(!sse::below_or_equal(c))
}

/// `118b80 (object: stack 0)`; `ret 4`.
pub(super) fn creature_post_update(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    let entry = points::CREATURE_POST_UPDATE.base;
    if pc != entry && !CREATURE_POST_SITES.contains(&pc) {
        return Err(unowned(pc));
    }
    let mut pc = pc;
    loop {
        pc = match pc {
            p if p == entry => {
                c.eax = g.u32(points::OBJECTS.base)?;
                c.esp = arithmetic(c, c.esp, POST_FRAME, true);
                push(c, g, c.ebp)?;
                push(c, g, c.esi)?;
                c.esi = g.u32(at(c.eax, DATA))?;
                push(c, g, c.edi)?;
                c.edi = slot(c, g, 0x7c)?;
                c.eax = c.edi & 0xffff;
                c.ecx = c.eax * 3;
                c.ebp = g.u32(at(c.esi, c.ecx * 4 + 8))?;
                c.eax = g.u32(at(c.ebp, 0xb4))?;
                arithmetic(c, c.eax, NONE, true);
                if c.eax == NONE {
                    return post_ret(c, g, false);
                }
                c.edx = g.u32(points::PHYSICS_COMPONENTS.base)?;
                c.ecx = g.u32(points::TAG_ENTRIES.base)?;
                c.eax &= 0xffff;
                push(c, g, c.ebx)?;
                c.ebx = (c.eax * 5) << 5;
                c.eax = g.u32(at(c.edx, DATA))?;
                c.ebx = arithmetic(c, c.ebx, c.eax, false);
                let tag = g.u32(c.ebp)? & 0xffff;
                c.eax = tag << 4;
                shifted(c, c.eax, tag & 1 << 28 != 0);
                c.edx = g.u32(at(at(c.eax, c.ecx), 8))?;
                c.ecx = c.edi;
                set_slot(c, g, 0x10, c.edx)?;
                return call(points::OBJECT_ROOT.base, 0x118be6);
            }
            0x118be6 => {
                c.eax = (c.eax & 0xffff) * 3;
                c.ecx = g.u32(at(c.esi, c.eax * 4 + 8))?;
                let f = g.u8(at(c.ecx, 0xc1))? & 1;
                logic(c, f.into(), 0x80);
                if f != 0 {
                    0x118c0b
                } else {
                    return call(0x1ec500, 0x118c00);
                }
            }
            0x118c00 => {
                logic(c, c.eax & 0xff, 0x80);
                if c.eax & 0xff != 0 {
                    store_flags(c, g, at(c.ebp, 0x10a), |f| f | 0x20)?;
                }
                0x118c0b
            }
            0x118c0b => {
                c.esi = at(c.esp, 0x14);
                c.eax = c.edi;
                return call(0xb9dd0, 0x118c16);
            }
            0x118c16 => {
                c.eax = c.edi;
                return call(0x118b10, 0x118c1d);
            }
            0x118c1d => {
                c.esi = c.ebx;
                g.set_u8(at(c.esp, 0x80), c.eax as u8)?;
                return call(0x1d1c10, 0x118c2b);
            }
            0x118c2b => {
                logic(c, c.eax & 0xff, 0x80);
                if c.eax & 0xff != 0 {
                    0x118c4c
                } else {
                    let al = g.u8(at(c.esp, 0x80))?;
                    c.eax = byte(c.eax, al);
                    logic(c, al.into(), 0x80);
                    if al != 0 {
                        0x118c4c
                    } else {
                        let dl = g.u8(at(c.ebp, 0xc0))? >> 6;
                        c.edx = byte(c.edx, dl);
                        logic(c, u32::from(dl & 1), 0x80);
                        if dl & 1 != 0 {
                            return post_ret(c, g, true);
                        }
                        0x118c4c
                    }
                }
            }
            0x118c4c => {
                c.ebx = (c.ebx & 0xffff_0000) | u32::from(g.u16(at(c.ebp, 0xc0))?);
                let al = (c.ebx as u8) >> 2;
                c.eax = byte(c.eax, al);
                logic(c, u32::from(al & 1), 0x80);
                if al & 1 != 0 {
                    0x118c6a
                } else {
                    let cl = (c.ebx as u8) >> 1;
                    c.ecx = byte(c.ecx, cl);
                    logic(c, u32::from(cl & 1), 0x80);
                    c.eax = NONE;
                    if cl & 1 == 0 { 0x118c70 } else { 0x118c6a }
                }
            }
            0x118c6a => {
                c.eax = g.u32(at(c.ebp, 0xb8))?;
                0x118c70
            }
            0x118c70 => {
                c.edi = slot(c, g, 0x10)?;
                c.edx = at(c.ebp, 0x148);
                push(c, g, c.edx)?;
                c.ecx = at(c.ebp, 0x70);
                push(c, g, c.ecx)?;
                c.ecx = slot(c, g, 0x88)?;
                c.edx = at(c.esp, 0x1c);
                push(c, g, c.edx)?;
                // `xor edx, edx; mov dl, [ebp+12c]`.
                c.edx = u32::from(g.u8(at(c.ebp, 0x12c))?);
                push(c, g, c.ecx)?;
                c.edx = byte(c.edx, (c.edx as u8) >> 5);
                push(c, g, 0)?;
                push(c, g, 0)?;
                c.edi = arithmetic(c, c.edi, 0xd4, false);
                c.esi = at(c.ebp, 0x17c);
                // `mov bl, bh; and bl, 1`.
                c.ebx = byte(c.ebx, ((c.ebx >> 8) as u8) & 1);
                c.edx &= 0xffff_ff01;
                logic(c, c.edx, 1 << 31);
                push(c, g, c.edx)?;
                push(c, g, c.eax)?;
                c.eax = g.u32(at(c.ebp, 0xb4))?;
                push(c, g, c.eax)?;
                push(c, g, c.edi)?;
                c.ecx = c.esi;
                c.eax = at(c.esp, 0x4c);
                return call(0x1e68a0, 0x118cc7);
            }
            0x118cc7 => {
                c.ecx = g.u32(c.edi)? >> 4;
                c.eax = byte(c.eax, 1);
                let t = (c.ecx as u8) & 1;
                logic(c, t.into(), 0x80);
                g.set_u8(at(c.esp, 0x38), 1)?;
                if t == 0 {
                    c.edx = g.u32(at(c.ebp, 0x1a8))?;
                    set_slot(c, g, 0x68, c.edx)?;
                }
                c.eax = at(c.esp, 0x24);
                c.ecx = at(c.esp, 0x14);
                c.ebx = c.esi;
                return call(0x1e5a60, 0x118cef);
            }
            0x118cef => {
                let cl = g.u8(at(c.esp, 0x18))?;
                c.ecx = byte(c.ecx, cl);
                logic(c, u32::from(cl & 1), 0x80);
                // One counter counts the ticks in this state, up to `fe`;
                // the other is cleared.
                let (up, clear) = if cl & 1 != 0 { (0x130, 0x131) } else { (0x131, 0x130) };
                c.eax = u32::from(g.u8(at(c.ebp, up))?) + 1;
                arithmetic(c, c.eax, 0xfe, true);
                if cl & 1 == 0 {
                    g.set_u8(at(c.ebp, clear), 0)?;
                }
                if c.eax as i32 > 0xfe {
                    c.eax = 0xfe;
                }
                g.set_u8(at(c.ebp, up), c.eax as u8)?;
                if cl & 1 != 0 {
                    g.set_u8(at(c.ebp, clear), 0)?;
                }
                // `118d3c`.
                let al = cl & 1;
                c.eax = byte(c.eax, al);
                logic(c, al.into(), 0x80);
                store_flags(c, g, at(c.ebp, 0x12d), |f| if al != 0 { f | 1 } else { f & 0xfe })?;
                logic(c, al.into(), 0x80);
                store_flags(c, g, at(c.ebp, 0x12c), |f| if al != 0 { f | 0x80 } else { f & 0x7f })?;
                // `118d66`.
                let al = g.u8(at(c.ebp, 0x12c))? >> 5;
                c.ecx = g.u32(c.edi)?;
                sse::load(c, 0, g.u32(THRESHOLD_SET)?);
                c.eax = byte(c.eax, al);
                c.ecx >>= 3;
                logic(c, u32::from(al & 1), 0x80);
                let set = c.ecx & 1;
                if al & 1 != 0 {
                    logic(c, set, 0x80);
                    if set == 0 {
                        sse::load(c, 0, g.u32(THRESHOLD_CLEAR)?);
                    }
                    if past(c, g, 0x131)? {
                        store_flags(c, g, at(c.ebp, 0x12c), |f| f & 0xdf)?;
                    }
                    return post_ret(c, g, true);
                }
                logic(c, set, 0x80);
                if set == 0 {
                    sse::load(c, 0, g.u32(THRESHOLD_CLEAR)?);
                }
                let al = g.u8(at(c.esp, 0x80))?;
                c.eax = byte(c.eax, al);
                logic(c, al.into(), 0x80);
                if al != 0 || past(c, g, 0x130)? {
                    store_flags(c, g, at(c.ebp, 0x12c), |f| f | 0x20)?;
                }
                return post_ret(c, g, true);
            }
            _ => return Err(unowned(pc)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::Permissions;

    /// Without a physics component it returns at once, with the frame
    /// dropped and the saved registers back.
    #[test]
    fn without_a_component_it_returns_at_once() {
        const ARRAY: u32 = 0x60_0000;
        const HEADERS: u32 = 0x60_1000;
        const BODY: u32 = 0x61_0000;
        let mut g = Guest::new();
        g.map_zeroed(0, 0x80_0000, Permissions::RW).unwrap();
        g.set_u32(points::OBJECTS.base, ARRAY).unwrap();
        g.set_u32(ARRAY + DATA, HEADERS).unwrap();
        g.set_u32(HEADERS + 12 * 3 + 8, BODY).unwrap();
        g.set_u32(BODY + 0xb4, NONE).unwrap();
        let entry = points::CREATURE_POST_UPDATE.base;
        let mut c = CpuAbi { esp: 0x7f_0000, eax: 0x1234_5678, ebx: 11, ebp: 22, esi: 33, edi: 44, ..Default::default() };
        g.set_u32(c.esp + 4, 0x8200_0003).unwrap();
        let next = creature_post_update(&mut Cx { cpu: &mut c, g: &mut g }, entry).unwrap();
        assert_eq!(next, Next::Ret { pop: 4 });
        assert_eq!(c.esp, 0x7f_0000);
        assert_eq!((c.ebx, c.ebp, c.esi, c.edi), (11, 22, 33, 44));
        assert_eq!(c.eax, NONE);
    }

    #[test]
    fn an_unlisted_pc_is_not_owned() {
        let mut g = Guest::new();
        let mut c = CpuAbi::default();
        assert!(creature_post_update(&mut Cx { cpu: &mut c, g: &mut g }, 0x118b84).is_err());
    }
}
