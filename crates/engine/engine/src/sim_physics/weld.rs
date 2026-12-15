//! The welding agents' process call `0x002fa2f0` as a structural port
//! (docs/engine/sim-havok/havok-collide.md, "The weld pass"): its lifted
//! body is pruned, and [`Weld`] runs it between its guest calls, each made
//! at retail's esp with retail's ecx and arguments, the caller's return
//! token where retail has its return address.
//!
//! The pass, `thiscall (a, b, input, out)`, `ret 0x10`, with `agent` the
//! welding agent:
//!
//! 1. The tree's child list brought up to date (`0x002e96a0`, a guest call).
//! 2. A candidate array on the LIFO with one record per child
//!    (`0x002f9c10`); per child with a live agent its shape (the
//!    container's `[vt+0x34]`), both shapes' types (`[vt+0x14]`), the
//!    dispatcher's accept byte (`[0x00461f0c]`), then either the child's
//!    process call (`[vt+0x10]`, rejected) or its closest-feature call
//!    (`[vt+0x20]`) and a pushed record (`0x002f9e80`) filled from it.
//! 3. The records sorted by distance (selection, strictly smaller first);
//!    each accepted one welds away the later ones it hides
//!    ([`super::weld_leaves::weld`], in Rust).
//! 4. Each candidate's child's existing points weld away the candidates
//!    they hide.
//! 5. Each remaining candidate: an accepted one in the welded count is
//!    added (`0x00302c70`), then every candidate's manifold is refreshed
//!    (`0x00302eb0`) with its distance less `[0x0045dc70]`.
//! 6. The candidate array released (`0x002f9ca0`) and an owned buffer
//!    freed (`[vt+0x14]`).
//!
//! The frame is retail's: every local, saved register and the SEH record
//! are stored where retail keeps them, and every register, flag, x87 and
//! XMM value at a guest call is retail's, so the stack the callees and the
//! push see is retail's (the push's stale record bytes,
//! docs/engine/sim-havok/havok-collide.md, "Stale candidate bytes"). The
//! monitor stream's two records are written while it is on, with the
//! counter value the caller reads for that step ([`monitor_on`]).
//! The manifold refresh stays a guest call: `sim_havok::manifold::refresh`
//! declines a non-finite floor, which a candidate's stale distance can be.
use super::*;
use super::havok::{put_vector, vector};
use super::spatial::{finish_fpu, fp_error, load_fpu};
use super::weld_leaves::{rotate, shl, weld};
use crate::light_constants::X87;

const MONITOR_HEAD: u32 = 0x0048_0154;
const MONITOR_END: u32 = 0x0048_0158;
const MONITOR_ENTER: u32 = 0x0041_2f9c;
const MONITOR_LEAVE: u32 = 0x0041_22b4;
const CHILD_LIST: u32 = 0x002e_96a0;
const CHILD_LIST_CALLBACK: u32 = 0x002e_90f0;
const ARRAY_NEW: u32 = 0x002f_9c10;
const ARRAY_FREE: u32 = 0x002f_9ca0;
const PUSH: u32 = 0x002f_9e80;
const ADD_POINT: u32 = 0x0030_2c70;
const REFRESH: u32 = 0x0030_2eb0;
/// The empty agent `0x00301a40` returns: a child holding it is skipped.
const EMPTY_AGENT: u32 = 0x0048_05a4;
const DISPATCH: u32 = 0x0046_1f0c;
const MEMORY: u32 = 0x0048_0118;
/// The refresh floor's offset, subtracted from the distance.
const FLOOR_OFFSET: u32 = 0x0045_dc70;
/// Immediates in the base image: the SEH handler, the candidate array's
/// inline capacity word and the buffer's memory class.
const HANDLER_OPERAND: u32 = 0x002f_a2f9;
const INLINE_CAPACITY_OPERAND: u32 = 0x002f_a39e;
const CLASS_OPERAND: u32 = 0x002f_aa33;

/// The guest functions the pass calls by address; the rest are virtuals
/// and the dispatcher's slot.
pub const GUEST_CALLS: &[u32] = &[CHILD_LIST, ARRAY_NEW, PUSH, ADD_POINT, REFRESH, ARRAY_FREE];

/// Whether the monitor stream is on: the step about to run may append a
/// record, with a counter value the caller reads outside the memory lock.
pub fn monitor_on(g: &Guest) -> bool {
    matches!((g.u32(MONITOR_HEAD), g.u32(MONITOR_END)), (Ok(head), Ok(end)) if head < end)
}

/// Where the pass stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// A guest call: its arguments stored, esp at the first, ecx and the
    /// other registers as retail has them. The caller pushes its return,
    /// enters `target` and calls [`Weld::resume`] when it returns.
    Call { target: u32 },
    /// The pass returned: esp past the return and the four arguments.
    Done { target: u32 },
}

/// The guest call the pass waits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    ChildList,
    ArrayNew,
    ChildShape,
    ShapeType,
    OwnType,
    Dispatch,
    Rejected,
    Closest,
    Pushed,
    Added,
    Refreshed,
    Released,
    Freed,
}

/// The pass between its guest calls: the entry's esp and the call it
/// waits on. Everything else is in the registers and the frame, as in
/// retail.
#[derive(Clone, Copy, Debug)]
pub struct Weld {
    entry: u32,
    stage: Stage,
}

fn call(stage: &mut Stage, to: Stage, target: u32) -> Result<Next> {
    *stage = to;
    Ok(Next::Call { target })
}

impl Weld {
    /// The frame below `entry`: `S` is esp after the prologue.
    fn s(&self) -> u32 {
        (self.entry.wrapping_sub(4) & !15).wrapping_sub(0x330)
    }

    fn arg(&self, g: &Guest, n: u32) -> Result<u32> {
        g.u32(self.entry.wrapping_add(4 + 4 * n))
    }

    /// The pass at its entry, up to its first guest call. `tsc` is the
    /// counter value for the monitor record when [`monitor_on`].
    pub fn begin(c: &mut CpuAbi, g: &mut Guest, tsc: u64) -> Result<(Self, Next)> {
        let entry = c.esp;
        let mut w = Weld { entry, stage: Stage::ChildList };
        push(c, g, c.ebp)?;
        c.ebp = c.esp;
        c.esp = logic_and(c, c.esp, !15);
        push(c, g, u32::MAX)?;
        let handler = g.u32(HANDLER_OPERAND)?;
        push(c, g, handler)?;
        c.eax = g.u32(c.fs_base)?;
        push(c, g, c.eax)?;
        g.set_u32(c.fs_base, c.esp)?;
        c.esp = arithmetic(c, c.esp, 0x318, true);
        push(c, g, c.ebx)?;
        push(c, g, c.esi)?;
        c.esi = c.ecx;
        c.ecx = g.u32(MONITOR_HEAD)?;
        push(c, g, c.edi)?;
        let s = c.esp;
        debug_assert_eq!(s, w.s());
        let on = monitor_test(c, g)?;
        g.set_u32(s + 0x1c, c.esi)?;
        if on {
            monitor_record(c, g, s + 0x20, MONITOR_ENTER, tsc)?;
        }
        c.edi = w.arg(g, 1)?;
        c.ecx = g.u32(c.edi.wrapping_add(8))?;
        c.eax = g.u32(c.edi)?;
        g.set_u32(s + 0x38, c.ecx)?;
        g.set_u32(s + 0x3c, c.edi)?;
        c.eax = g.u32(c.eax.wrapping_add(0xc))?;
        c.edx = g.u32(c.edi.wrapping_add(4))?;
        push(c, g, CHILD_LIST_CALLBACK)?;
        g.set_u32(s + 0x30, c.eax)?;
        c.eax = w.arg(g, 2)?;
        push(c, g, c.eax)?;
        c.ecx = s + 0x30;
        g.set_u32(s + 0x34, c.edx)?;
        c.edx = w.arg(g, 0)?;
        push(c, g, c.ecx)?;
        push(c, g, c.edx)?;
        c.ecx = c.esi;
        let next = call(&mut w.stage, Stage::ChildList, CHILD_LIST)?;
        Ok((w, next))
    }

    /// After the guest call [`Next::Call`] asked for has returned (`c` as
    /// the callee left it): on to the next guest call or the return.
    pub fn resume(&mut self, c: &mut CpuAbi, g: &mut Guest, tsc: u64) -> Result<Next> {
        let s = self.s();
        match self.stage {
            Stage::ChildList => {
                c.eax = s + 0x120;
                c.ebx = 0;
                logic(c, 0, 1 << 31);
                g.set_u32(s + 0x110, c.eax)?;
                g.set_u32(s + 0x114, c.ebx)?;
                let inline = g.u32(INLINE_CAPACITY_OPERAND)?;
                g.set_u32(s + 0x118, inline)?;
                c.eax = g.u32(c.esi.wrapping_add(0x10))?;
                push(c, g, c.eax)?;
                c.ecx = s + 0x6c;
                g.set_u32(s + 0x32c, c.ebx)?;
                call(&mut self.stage, Stage::ArrayNew, ARRAY_NEW)
            }
            Stage::ArrayNew => {
                c.eax = g.u32(c.esi.wrapping_add(0x10))?;
                arithmetic(c, c.eax, c.ebx, true);
                c.ecx = g.u32(c.edi.wrapping_add(8))?;
                c.edx = g.u32(s + 0x30)?;
                g.set_u8(s + 0x32c, 1)?;
                for (off, v) in [(0x70, c.eax), (0x4c, c.edi), (0x48, c.ecx), (0x24, c.edx), (0x28, c.ebx)] {
                    g.set_u32(s + off, v)?;
                }
                if (c.eax as i32) <= (c.ebx as i32) {
                    return self.sort(c, g, tsc);
                }
                g.set_u32(s + 0x14, c.ebx)?;
                g.set_u32(s + 0x20, c.ebx)?;
                self.child(c, g, tsc)
            }
            Stage::ChildShape => {
                c.ecx = self.arg(g, 0)?;
                c.ebx = g.u32(c.ecx)?;
                c.esi = c.eax;
                c.eax = g.u32(c.edi)?;
                g.set_u32(s + 0x40, c.esi)?;
                g.set_u32(s + 0x44, c.eax)?;
                c.edx = g.u32(c.esi)?;
                c.ecx = c.esi;
                let target = g.u32(c.edx.wrapping_add(0x14))?;
                call(&mut self.stage, Stage::ShapeType, target)
            }
            Stage::ShapeType => {
                push(c, g, c.eax)?;
                c.eax = g.u32(c.ebx)?;
                c.ecx = c.ebx;
                let target = g.u32(c.eax.wrapping_add(0x14))?;
                call(&mut self.stage, Stage::OwnType, target)
            }
            Stage::OwnType => {
                c.ebx = self.arg(g, 2)?;
                c.ecx = g.u32(c.ebx)?;
                push(c, g, c.eax)?;
                push(c, g, c.ecx)?;
                c.edx = s + 0x2f;
                push(c, g, c.edx)?;
                let target = g.u32(DISPATCH)?;
                call(&mut self.stage, Stage::Dispatch, target)
            }
            Stage::Dispatch => {
                c.ecx = byte(c.ecx, g.u8(c.eax)?);
                c.esp = arithmetic(c, c.esp, 0x10, false);
                logic(c, c.ecx & 0xff, 0x80);
                if c.ecx as u8 == 0 {
                    c.ecx = self.arg(g, 3)?;
                    c.edi = g.u32(c.edi.wrapping_add(8))?;
                    c.eax = g.u32(c.edi)?;
                    push(c, g, c.ecx)?;
                    c.ecx = self.arg(g, 0)?;
                    push(c, g, c.ebx)?;
                    c.edx = s + 0x40;
                    push(c, g, c.edx)?;
                    push(c, g, c.ecx)?;
                    c.ecx = c.edi;
                    let target = g.u32(c.eax.wrapping_add(0x10))?;
                    return call(&mut self.stage, Stage::Rejected, target);
                }
                c.edx = self.arg(g, 2)?;
                c.ebx = g.u32(c.edi.wrapping_add(8))?;
                c.eax = g.u32(c.ebx)?;
                c.ecx = s + 0x90;
                push(c, g, c.ecx)?;
                push(c, g, c.edx)?;
                c.edx = self.arg(g, 0)?;
                c.ecx = s + 0x40;
                push(c, g, c.ecx)?;
                push(c, g, c.edx)?;
                c.ecx = s + 0x18;
                push(c, g, c.ecx)?;
                c.ecx = c.ebx;
                let target = g.u32(c.eax.wrapping_add(0x20))?;
                call(&mut self.stage, Stage::Closest, target)
            }
            Stage::Rejected => {
                c.esi = g.u32(s + 0x1c)?;
                self.advance(c, g, tsc)
            }
            Stage::Closest => {
                c.ecx = s + 0x110;
                call(&mut self.stage, Stage::Pushed, PUSH)
            }
            Stage::Pushed => {
                self.pushed(c, g)?;
                c.esi = g.u32(s + 0x1c)?;
                self.advance(c, g, tsc)
            }
            Stage::Added => {
                c.esp = arithmetic(c, c.esp, 0x1c, false);
                self.refresh(c, g)
            }
            Stage::Refreshed => {
                c.ecx = g.u32(s + 0x14)?;
                c.eax = g.u32(s + 0x28)?;
                c.esp = arithmetic(c, c.esp, 0x20, false);
                c.edi = c.edi.wrapping_add(1);
                c.ecx = arithmetic(c, c.ecx, 0x80, false);
                arithmetic(c, c.edi, c.eax, true);
                g.set_u32(s + 0x14, c.ecx)?;
                if (c.edi as i32) < (c.eax as i32) {
                    self.emit(c, g)
                } else {
                    self.destroy(c, g, tsc)
                }
            }
            Stage::Released => {
                c.eax = g.u32(s + 0x118)?;
                logic(c, c.eax, 1 << 31);
                g.set_u32(s + 0x32c, u32::MAX)?;
                if (c.eax as i32) < 0 {
                    return self.leave(c, g);
                }
                c.ecx = g.u32(MEMORY)?;
                c.edx = g.u32(c.ecx)?;
                c.eax = logic_and(c, c.eax, 0x7fff_ffff);
                let class = u32::from(g.u8(CLASS_OPERAND)?);
                push(c, g, class)?;
                c.eax = shl(c, c.eax, 7);
                push(c, g, c.eax)?;
                c.eax = g.u32(s + 0x110)?;
                push(c, g, c.eax)?;
                let target = g.u32(c.edx.wrapping_add(0x14))?;
                call(&mut self.stage, Stage::Freed, target)
            }
            Stage::Freed => self.leave(c, g),
        }
    }

    /// `0x002fa3f0`: the next child (`ebx` is twelve times its index); the
    /// empty agent `0x00301a40` returns is inline, its return address
    /// stored as retail's call stores it.
    fn child(&mut self, c: &mut CpuAbi, g: &mut Guest, tsc: u64) -> Result<Next> {
        let s = self.s();
        loop {
            c.edi = arithmetic(c, g.u32(c.esi.wrapping_add(0xc))?, c.ebx, false);
            g.set_u32(s - 4, 0x002f_a3fa)?;
            c.eax = EMPTY_AGENT;
            let agent = g.u32(c.edi.wrapping_add(8))?;
            arithmetic(c, agent, c.eax, true);
            if agent != c.eax {
                break;
            }
            if !self.next_child(c, g)? {
                return self.sort(c, g, tsc);
            }
        }
        c.eax = g.u32(s + 0x24)?;
        c.ecx = g.u32(c.eax.wrapping_add(0xc))?;
        c.eax = g.u32(s + 0x6c)?;
        c.esi = g.u32(s + 0x14)?;
        c.edx = g.u32(c.ecx)?;
        c.esi = arithmetic(c, c.esi, c.eax, false);
        c.eax = g.u32(c.edi)?;
        push(c, g, c.esi)?;
        push(c, g, c.eax)?;
        let target = g.u32(c.edx.wrapping_add(0x34))?;
        call(&mut self.stage, Stage::ChildShape, target)
    }

    /// `0x002fa5f7`: the child index, its offset and its buffer advanced;
    /// whether another child is left (the count is read again).
    fn next_child(&mut self, c: &mut CpuAbi, g: &mut Guest) -> Result<bool> {
        let s = self.s();
        c.eax = g.u32(s + 0x28)?.wrapping_add(1);
        c.ebx = g.u32(s + 0x20)?;
        c.edx = g.u32(s + 0x14)?;
        c.ecx = g.u32(c.esi.wrapping_add(0x10))?;
        c.ebx = c.ebx.wrapping_add(0xc);
        c.edx = c.edx.wrapping_add(0x100);
        arithmetic(c, c.eax, c.ecx, true);
        g.set_u32(s + 0x28, c.eax)?;
        g.set_u32(s + 0x20, c.ebx)?;
        g.set_u32(s + 0x14, c.edx)?;
        Ok((c.eax as i32) < (c.ecx as i32))
    }

    fn advance(&mut self, c: &mut CpuAbi, g: &mut Guest, tsc: u64) -> Result<Next> {
        if self.next_child(c, g)? {
            self.child(c, g, tsc)
        } else {
            self.sort(c, g, tsc)
        }
    }

    /// `0x002fa48c`: the pushed record's child agent, shape, key and
    /// accept flag; an accepted one gets the closest-feature result, its
    /// point again with the distance, the normal rotated by B's transform
    /// (`0x002da730`, inline) and the feature flag.
    fn pushed(&mut self, c: &mut CpuAbi, g: &mut Guest) -> Result<()> {
        let s = self.s();
        c.edx = g.u32(s + 0x114)?;
        c.eax = g.u32(s + 0x110)?;
        c.edx = shl(c, c.edx, 7);
        g.set_u32(c.edx.wrapping_add(c.eax).wrapping_sub(0x10), c.ebx)?;
        c.ecx = g.u32(s + 0x114)?;
        c.edx = g.u32(s + 0x110)?;
        c.edi = g.u32(c.edi)?;
        c.ecx = shl(c, c.ecx, 7);
        g.set_u32(c.ecx.wrapping_add(c.edx).wrapping_sub(0xc), c.esi)?;
        c.eax = g.u32(s + 0x114)?;
        c.ecx = g.u32(s + 0x110)?;
        c.eax = shl(c, c.eax, 7);
        g.set_u32(c.eax.wrapping_add(c.ecx).wrapping_sub(8), c.edi)?;
        c.edx = g.u32(s + 0x114)?;
        c.eax = byte(c.eax, g.u8(s + 0x18)?);
        c.ecx = g.u32(s + 0x110)?;
        c.edx = shl(c, c.edx, 7);
        g.set_u8(c.edx.wrapping_add(c.ecx).wrapping_sub(3), c.eax as u8)?;
        c.eax = byte(c.eax, g.u8(s + 0x18)?);
        logic(c, c.eax & 0xff, 0x80);
        if c.eax as u8 == 0 {
            return Ok(());
        }
        c.edx = g.u32(s + 0x114)?;
        c.eax = g.u32(s + 0x110)?;
        c.edx = shl(c, c.edx, 7);
        c.eax = c.edx.wrapping_add(c.eax).wrapping_sub(0x80);
        let slot = c.eax;
        for off in [0x00, 0x10] {
            let v = vector(g, s + 0x90 + off)?;
            put_vector(g, slot + off, v)?;
        }
        c.ecx = g.u32(s + 0xb0)?;
        g.set_u32(slot + 0x20, c.ecx)?;
        c.edx = g.u32(s + 0xb4)?;
        g.set_u32(slot + 0x24, c.edx)?;
        for off in [0x30, 0x40] {
            let v = vector(g, s + 0x90 + off)?;
            put_vector(g, slot + off, v)?;
        }
        c.ecx = arithmetic(c, g.u32(s + 0x48)?, 0x20, false);
        c.eax = s + 0xd0;
        push(c, g, c.eax)?;
        push(c, g, c.ecx)?;
        c.ecx = s + 0x80;
        push(c, g, 0x002f_a566)?;
        rotate(c, g)?;
        let mut x = load_fpu(c);
        x.fld(g.u32(s + 0xb0)?).map_err(fp_error)?;
        c.edx = g.u32(s + 0x114)?;
        c.eax = g.u32(s + 0x110)?;
        let point = vector(g, s + 0xc0)?;
        c.edx = shl(c, c.edx, 7);
        c.eax = c.edx.wrapping_add(c.eax).wrapping_sub(0x30);
        put_vector(g, c.eax, point)?;
        let normal = vector(g, s + 0x80)?;
        put_vector(g, c.eax.wrapping_add(0x10), normal)?;
        c.xmm[0] = normal.to_le_bytes();
        let distance = c.eax.wrapping_add(0xc);
        g.set_u32(distance, x.fstp_m32().map_err(fp_error)?)?;
        finish_fpu(c, g, x, 0x002f_a599, distance)?;
        let kind = g.u8(c.ebx.wrapping_add(0x15))?;
        c.ebx = byte(c.ebx, kind);
        let feature = matches!(kind, 1 | 2);
        c.ecx = g.u32(s + 0x114)?;
        c.edx = g.u32(s + 0x110)?;
        c.eax = byte(c.eax, u8::from(feature));
        c.ecx = shl(c, c.ecx, 7);
        g.set_u8(c.ecx.wrapping_add(c.edx).wrapping_sub(4), u8::from(feature))
    }

    /// `0x002fa624`: the records sorted; each accepted one welds the rest.
    fn sort(&mut self, c: &mut CpuAbi, g: &mut Guest, tsc: u64) -> Result<Next> {
        let s = self.s();
        c.eax = g.u32(s + 0x114)?;
        c.edx = 0;
        arithmetic(c, c.eax, 0, true);
        c.ebx = c.eax;
        g.set_u32(s + 0x14, 0)?;
        if (c.eax as i32) > 0 {
            g.set_u32(s + 0x18, 0)?;
            loop {
                let head = g.u32(s + 0x110)?;
                let current = head.wrapping_add(g.u32(s + 0x18)?);
                let first = g.u32(s + 0x14)?;
                let mut x = load_fpu(c);
                let best = select_contact(g, head, current, first, c.ebx, &mut x)?;
                swap(c, g, current, best, x)?;
                c.eax = g.u32(s + 0x110)?;
                let flag = g.u8(c.esi.wrapping_add(c.eax).wrapping_add(0x7d))?;
                c.edx = byte(c.edx, flag);
                logic(c, u32::from(flag), 0x80);
                c.ecx = c.esi.wrapping_add(c.eax).wrapping_add(0x50);
                if flag != 0 {
                    c.edx = self.arg(g, 2)?;
                    c.eax = g.u32(c.edx.wrapping_add(0xc))?;
                    c.edx = g.u32(s + 0x14)?;
                    push(c, g, c.eax)?;
                    push(c, g, c.ebx)?;
                    c.edx = c.edx.wrapping_add(1);
                    push(c, g, c.edx)?;
                    c.eax = s + 0x110;
                    push(c, g, c.eax)?;
                    push(c, g, c.ecx)?;
                    c.ecx = g.u32(s + 0x1c)?;
                    push(c, g, 0x002f_a824)?;
                    weld(c, g)?;
                    c.ebx = c.eax;
                }
                c.eax = g.u32(s + 0x14)?.wrapping_add(1);
                c.esi = arithmetic(c, c.esi, 0x80, false);
                arithmetic(c, c.eax, c.ebx, true);
                g.set_u32(s + 0x14, c.eax)?;
                g.set_u32(s + 0x18, c.esi)?;
                if (c.eax as i32) >= (c.ebx as i32) {
                    break;
                }
                c.edx = c.eax;
            }
            c.eax = g.u32(s + 0x114)?;
        }
        self.existing(c, g, tsc)
    }

    /// `0x002fa848`: each candidate's child's existing points (count
    /// `+0x18`, `0x30` bytes each from `+0x40`) weld the candidates they
    /// hide, the point's normal rotated by B's transform.
    fn existing(&mut self, c: &mut CpuAbi, g: &mut Guest, tsc: u64) -> Result<Next> {
        let s = self.s();
        logic(c, c.eax, 1 << 31);
        g.set_u32(s + 0x28, c.eax)?;
        if (c.eax as i32) > 0 {
            g.set_u32(s + 0x18, 0)?;
            g.set_u32(s + 0x20, c.eax)?;
            loop {
                c.ecx = g.u32(s + 0x110)?;
                c.edx = g.u32(s + 0x18)?;
                c.esi = g.u32(c.edx.wrapping_add(c.ecx).wrapping_add(0x70))?;
                c.edi = g.u32(c.esi.wrapping_add(0x18))?;
                logic(c, c.edi, 1 << 31);
                if (c.edi as i32) > 0 {
                    c.esi = arithmetic(c, c.esi, 0x40, false);
                    loop {
                        self.existing_point(c, g)?;
                        c.esi = arithmetic(c, c.esi, 0x30, false);
                        c.edi = c.edi.wrapping_sub(1);
                        logic(c, c.edi, 1 << 31);
                        c.ebx = c.eax;
                        if c.edi == 0 {
                            break;
                        }
                    }
                }
                c.ecx = g.u32(s + 0x18)?;
                c.eax = g.u32(s + 0x20)?;
                c.ecx = arithmetic(c, c.ecx, 0x80, false);
                c.eax = c.eax.wrapping_sub(1);
                logic(c, c.eax, 1 << 31);
                g.set_u32(s + 0x18, c.ecx)?;
                g.set_u32(s + 0x20, c.eax)?;
                if c.eax == 0 {
                    break;
                }
            }
        }
        c.eax = g.u32(s + 0x28)?;
        c.edi = 0;
        logic(c, c.eax, 1 << 31);
        if (c.eax as i32) <= 0 {
            return self.destroy(c, g, tsc);
        }
        g.set_u32(s + 0x14, c.edi)?;
        self.emit(c, g)
    }

    /// `0x002fa880`: one existing point at esi as a query: its position at
    /// `S + 0x40` with its distance in lane 3, its normal rotated, then
    /// the weld from the first candidate.
    fn existing_point(&mut self, c: &mut CpuAbi, g: &mut Guest) -> Result<()> {
        let s = self.s();
        c.ecx = self.arg(g, 1)?;
        let mut x = load_fpu(c);
        x.fld(g.u32(c.esi.wrapping_add(0x1c))?).map_err(fp_error)?;
        c.edx = g.u32(c.ecx.wrapping_add(8))?;
        let position = vector(g, c.esi)?;
        c.xmm[0] = position.to_le_bytes();
        c.eax = c.esi.wrapping_add(0x10);
        push(c, g, c.eax)?;
        c.edx = arithmetic(c, c.edx, 0x20, false);
        put_vector(g, s + 0x40, position)?;
        g.set_u32(s + 0x4c, x.fstp_m32().map_err(fp_error)?)?;
        finish_fpu(c, g, x, 0x002f_a898, s + 0x4c)?;
        push(c, g, c.edx)?;
        c.ecx = s + 0x80;
        push(c, g, 0x002f_a8a9)?;
        rotate(c, g)?;
        c.eax = self.arg(g, 2)?;
        c.ecx = g.u32(c.eax.wrapping_add(0xc))?;
        let normal = vector(g, s + 0x80)?;
        c.xmm[0] = normal.to_le_bytes();
        push(c, g, c.ecx)?;
        c.ecx = g.u32(s + 0x1c)?;
        push(c, g, c.ebx)?;
        push(c, g, 0)?;
        c.edx = s + 0x110;
        push(c, g, c.edx)?;
        c.eax = s + 0x40;
        push(c, g, c.eax)?;
        put_vector(g, s + 0x50, normal)?;
        push(c, g, 0x002f_a8d6)?;
        weld(c, g)
    }

    /// `0x002fa910`: candidate `edi`'s query words at `S + 0x40`, and the
    /// add-point call for an accepted one in the welded count.
    fn emit(&mut self, c: &mut CpuAbi, g: &mut Guest) -> Result<Next> {
        let s = self.s();
        c.eax = self.arg(g, 1)?;
        c.ecx = g.u32(c.eax.wrapping_add(8))?;
        c.edx = g.u32(s + 0x14)?;
        g.set_u32(s + 0x4c, c.eax)?;
        c.eax = arithmetic(c, g.u32(s + 0x110)?, c.edx, false);
        arithmetic(c, c.edi, c.ebx, true);
        g.set_u32(s + 0x48, c.ecx)?;
        c.ecx = g.u32(c.eax.wrapping_add(0x78))?;
        c.edx = g.u32(c.eax.wrapping_add(0x74))?;
        g.set_u32(s + 0x40, c.edx)?;
        g.set_u32(s + 0x44, c.ecx)?;
        c.esi = g.u32(c.eax.wrapping_add(0x70))?;
        if (c.edi as i32) >= (c.ebx as i32) {
            return self.refresh(c, g);
        }
        c.ecx = byte(c.ecx, g.u8(c.eax.wrapping_add(0x7d))?);
        logic(c, c.ecx & 0xff, 0x80);
        if c.ecx as u8 == 0 {
            return self.refresh(c, g);
        }
        c.ecx = c.esi.wrapping_add(0x18);
        push(c, g, c.ecx)?;
        c.ecx = g.u32(s + 0x1c)?;
        c.edx = c.esi.wrapping_add(0x30);
        push(c, g, c.edx)?;
        c.edx = g.u32(c.ecx.wrapping_add(8))?;
        push(c, g, c.edx)?;
        c.edx = self.arg(g, 0)?;
        push(c, g, c.eax)?;
        c.eax = self.arg(g, 2)?;
        push(c, g, c.eax)?;
        c.ecx = s + 0x40;
        push(c, g, c.ecx)?;
        push(c, g, c.edx)?;
        call(&mut self.stage, Stage::Added, ADD_POINT)
    }

    /// `0x002fa96d`: the manifold refresh for candidate `[S + 0x14]`, its
    /// floor the distance less `[0x0045dc70]`.
    fn refresh(&mut self, c: &mut CpuAbi, g: &mut Guest) -> Result<Next> {
        let s = self.s();
        c.ecx = g.u32(s + 0x110)?;
        c.eax = g.u32(s + 0x14)?;
        let mut x = load_fpu(c);
        x.fld(g.u32(c.eax.wrapping_add(c.ecx).wrapping_add(0x20))?).map_err(fp_error)?;
        c.edx = g.u32(s + 0x1c)?;
        c.eax = g.u32(c.edx.wrapping_add(8))?;
        x.arith_m(x87::abi::arith_op::SUB, g.u32(FLOOR_OFFSET)?).map_err(fp_error)?;
        c.ecx = self.arg(g, 3)?;
        push(c, g, c.eax)?;
        push(c, g, c.ecx)?;
        g.set_u32(s + 0x24, x.fstp_m32().map_err(fp_error)?)?;
        finish_fpu(c, g, x, 0x002f_a98e, s + 0x24)?;
        c.eax = g.u32(s + 0x24)?;
        c.ecx = self.arg(g, 2)?;
        c.edx = c.esi.wrapping_add(0x18);
        push(c, g, c.edx)?;
        c.esi = arithmetic(c, c.esi, 0x30, false);
        push(c, g, c.esi)?;
        push(c, g, c.eax)?;
        c.eax = self.arg(g, 0)?;
        push(c, g, c.ecx)?;
        c.edx = s + 0x40;
        push(c, g, c.edx)?;
        push(c, g, c.eax)?;
        call(&mut self.stage, Stage::Refreshed, REFRESH)
    }

    /// `0x002fa9cf`: the monitor's leave record, then the array released.
    fn destroy(&mut self, c: &mut CpuAbi, g: &mut Guest, tsc: u64) -> Result<Next> {
        let s = self.s();
        c.ecx = g.u32(MONITOR_HEAD)?;
        if monitor_test(c, g)? {
            monitor_record(c, g, s + 0x24, MONITOR_LEAVE, tsc)?;
        }
        c.ecx = s + 0x6c;
        g.set_u8(s + 0x32c, 0)?;
        call(&mut self.stage, Stage::Released, ARRAY_FREE)
    }

    /// `0x002faa43`: `fs:[0]` unlinked, the saved registers popped, the
    /// return.
    fn leave(&mut self, c: &mut CpuAbi, g: &mut Guest) -> Result<Next> {
        let s = self.s();
        c.esp = s;
        c.ecx = g.u32(s + 0x324)?;
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        g.set_u32(c.fs_base, c.ecx)?;
        c.ebx = pop(c, g)?;
        c.esp = self.entry.wrapping_sub(4);
        c.ebp = pop(c, g)?;
        let target = g.u32(self.entry)?;
        c.esp = self.entry.wrapping_add(0x14);
        Ok(Next::Done { target })
    }
}

/// `and r, imm` with its flags.
fn logic_and(c: &mut CpuAbi, v: u32, mask: u32) -> u32 {
    let result = v & mask;
    logic(c, result, 1 << 31);
    result
}

/// `cmp ecx, [0x00480158]`, `setb al`, `test al, al`: whether the
/// monitor stream (head in ecx) takes a record.
fn monitor_test(c: &mut CpuAbi, g: &Guest) -> Result<bool> {
    let end = g.u32(MONITOR_END)?;
    let on = c.ecx < end;
    arithmetic(c, c.ecx, end, true);
    c.eax = byte(c.eax, u8::from(on));
    logic(c, u32::from(on), 0x80);
    Ok(on)
}

/// The monitor record at the head in ecx: the tag, `rdtsc` (`tsc`), its
/// low word through the frame slot `slot` (back into eax for the entry's,
/// edx for the leave's), the head advanced.
fn monitor_record(c: &mut CpuAbi, g: &mut Guest, slot: u32, tag: u32, tsc: u64) -> Result<()> {
    g.set_u32(c.ecx, tag)?;
    c.eax = tsc as u32;
    c.edx = (tsc >> 32) as u32;
    g.set_u32(slot, c.eax)?;
    let low = g.u32(slot)?;
    if tag == MONITOR_ENTER {
        c.eax = low;
    } else {
        c.edx = low;
    }
    g.set_u32(c.ecx.wrapping_add(4), low)?;
    c.ecx = arithmetic(c, c.ecx, 0xc, false);
    g.set_u32(MONITOR_HEAD, c.ecx)
}

// The comparison is strictly greater. Ties and unordered values keep
// the position already selected. Selection scans only the unsorted tail.
fn select_contact(g: &Guest, head: u32, current: u32, first: u32, end: u32, x: &mut X87) -> Result<u32> {
    let address = |index: u32| head.wrapping_add(index.wrapping_mul(128));
    let mut keys = [0; 32];
    if let Some(count) = end.checked_sub(first)
        && count > 0 && count as usize <= keys.len() && current == address(first)
    {
        let suffix = &mut keys[..count as usize];
        for (key, index) in suffix.iter_mut().zip(first..end) {
            *key = g.u32(address(index).wrapping_add(32))?;
        }
        if let Some(selected) = sim_havok::weld::select(suffix, &mut x.0) {
            return Ok(address(first + selected as u32));
        }
    }
    let mut best = current;
    x.fld(g.u32(current.wrapping_add(32))?).map_err(fp_error)?;
    for i in first..end {
        let at = address(i);
        let distance = g.u32(at.wrapping_add(32))?;
        X87::ok(x87::abi::cmp(&mut x.0, 0, x87::abi::src_kind::F32,
            u64::from(distance), 0, false)).map_err(fp_error)?;
        if x.0.status & 0x4100 == 0 {
            x.fstp_st(0).map_err(fp_error)?;
            x.fld(distance).map_err(fp_error)?;
            best = at;
        }
    }
    x.fstp_st(0).map_err(fp_error)?;
    Ok(best)
}

/// `0x002fa70a..0x002fa7ee`: the current record `a` and the selected `b`
/// exchanged in retail's order, `b`'s tail words kept in the frame.
fn swap(c:&mut CpuAbi,g:&mut Guest,a:u32,b:u32,mut x:X87)->Result<()> {
    let sp=c.esp;
    let fields=[0,16,48,64,80,96];
    let mut saved=[0u128;6];
    for (dst,off) in saved.iter_mut().zip(fields) {*dst=vector(g,b+off)?;}
    x.fld(g.u32(b+32)?).map_err(fp_error)?;
    x.fld(g.u32(b+36)?).map_err(fp_error)?;
    x.fxch(1).map_err(fp_error)?;
    let tail=g.u32(b+120)?;
    c.esi=g.u32(b+112)?;c.edi=g.u32(b+116)?;
    for off in [0,16] {
        let v=vector(g,a+off)?;put_vector(g,b+off,v)?;
    }
    g.set_u32(sp+264,tail)?;
    for (off,dst) in [(124,268),(125,269)] {let v=g.u8(b+off)?;g.set_u8(sp+dst,v)?;}
    for off in [32,36] {let v=g.u32(a+off)?;g.set_u32(b+off,v)?;}
    for off in [48,64,80,96] {
        let v=vector(g,a+off)?;put_vector(g,b+off,v)?;c.xmm[6]=v.to_le_bytes();
    }
    for off in [112,116,120] {c.edx=g.u32(a+off)?;g.set_u32(b+off,c.edx)?;}
    for off in [124,125] {c.edx=byte(c.edx,g.u8(a+off)?);g.set_u8(b+off,c.edx as u8)?;}
    g.set_u32(a+32,x.fstp_m32().map_err(fp_error)?)?;
    c.eax=g.u32(sp+264)?;c.edx=byte(c.edx,g.u8(sp+268)?);
    g.set_u32(a+36,x.fstp_m32().map_err(fp_error)?)?;
    finish_fpu(c,g,x,0x2fa7bd,a+36)?;
    for (i,(off,v)) in fields.into_iter().zip(saved).enumerate() {
        put_vector(g,a+off,v)?;c.xmm[i]=v.to_le_bytes();
    }
    g.set_u32(a+120,c.eax)?;
    c.eax=byte(c.eax,g.u8(sp+269)?);
    g.set_u32(a+112,c.esi)?;
    c.esi=g.u32(sp+24)?;
    g.set_u32(a+116,c.edi)?;
    g.set_u8(a+124,c.edx as u8)?;g.set_u8(a+125,c.eax as u8)
}
