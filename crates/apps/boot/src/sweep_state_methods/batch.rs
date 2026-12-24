//! The batch passes over the sorted endpoints: merging new ones in, removing
//! the marked ones, and renumbering the nodes into endpoint order.
//!
//! An endpoint is `{u16 value, u16 node}`, a node 16 bytes, and the low bit
//! of a value says which end of the box it is.

use super::{ARRAY_RESERVE, Fault, Op, Step};

pub(super) const SORT_PAIRS: u32 = 0x2e_01c0;
pub(super) const SORT_ENDPOINTS: u32 = 0x2e_02d0;
pub(super) const TAKE_NODES: u32 = 0x2e_1980;
pub(super) const GIVE_NODES: u32 = 0x2e_1a10;
pub(super) const TAKE_WORDS: u32 = 0x2e_1ab0;
pub(super) const GIVE_WORDS: u32 = 0x2e_1b40;
/// The offset in a node of each axis's index, by `end + 2 * axis`.
const NODE_FIELDS: u32 = 0x46_1ef0;

impl Op<'_> {
    /// `mov dx, [at]`.
    fn load_dx(&mut self, at: u32) -> Fault {
        let v = self.r16(at)?;
        self.c.edx = self.c.edx & 0xffff_0000 | v;
        Ok(())
    }

    /// `mov bx, [at]`.
    fn load_bx(&mut self, at: u32) -> Fault {
        let v = self.r16(at)?;
        self.c.ebx = self.c.ebx & 0xffff_0000 | v;
        Ok(())
    }

    /// Copy the last three words of the 16-byte node at `from` to `to`
    /// through `ebp` and `edx`.
    fn copy_node(&mut self, from: u32, to: u32) -> Fault {
        for offset in [4, 8] {
            self.c.ebp = self.r32(from.wrapping_add(offset))?;
            self.w32(to.wrapping_add(offset), self.c.ebp)?;
        }
        self.c.edx = self.r32(from.wrapping_add(0x0c))?;
        self.w32(to.wrapping_add(0x0c), self.c.edx)
    }
}

// ---- 2e2190: merge a sorted batch into an axis ----

/// Where the merge stands once one stream is spent.
fn merged_streams(s: &mut Op) -> Fault {
    s.cmp(s.c.esi, s.arg(0x34)?);
    if !s.below() {
        return Ok(());
    }
    s.c.ecx = s.arg(0x38)?;
    s.c.edx = s.c.ecx.wrapping_add(s.c.ecx);
    s.set_arg(0x2c, s.c.edx)?;
    loop {
        s.c.ecx = s.r32(s.c.esi)?;
        s.w32(s.c.eax, s.c.ecx)?;
        s.c.ebx = s.r32(s.c.edi)?;
        s.c.ecx = s.zero();
        s.c.ecx = s.r8(s.c.eax)?;
        s.c.edx = s.c.eax;
        s.c.edx = s.sub(s.c.edx, s.c.ebx);
        s.c.ebx = s.arg(0x2c)?;
        s.c.edx = s.sar(s.c.edx, 2);
        s.c.esi = s.add(s.c.esi, 4);
        s.c.eax = s.add(s.c.eax, 4);
        s.c.ecx = s.and(s.c.ecx, 1);
        s.c.ecx = s.add(s.c.ecx, s.c.ebx);
        s.c.ebx = s.r16(s.c.eax.wrapping_sub(2))?;
        s.c.ebx = s.shl(s.c.ebx, 4);
        let field = s.r32(NODE_FIELDS.wrapping_add(s.c.ecx.wrapping_mul(4)))?;
        s.c.ebx = s.add(s.c.ebx, field);
        s.cmp(s.c.esi, s.arg(0x34)?);
        s.w16(s.c.ebx.wrapping_add(s.c.ebp), s.c.edx)?;
        if !s.below() {
            return Ok(());
        }
    }
}

/// Copy the endpoint at `from` out and record its new index in its node,
/// `edi` at the axis: the body of both merge arms.
fn take_one(s: &mut Op, from_new: bool) -> Fault {
    let from = if from_new { s.c.ecx } else { s.c.esi };
    s.c.edx = s.r32(from)?;
    s.w32(s.c.eax, s.c.edx)?;
    s.c.ebp = s.r32(s.c.edi)?;
    s.c.ebx = s.zero();
    s.c.ebx = s.r8(s.c.eax)?;
    s.c.edx = s.c.eax;
    s.c.edx = s.sub(s.c.edx, s.c.ebp);
    s.c.ebp = s.arg(0x38)?;
    s.c.edx = s.sar(s.c.edx, 2);
    if from_new {
        s.c.ecx = s.add(s.c.ecx, 4);
    } else {
        s.c.esi = s.add(s.c.esi, 4);
    }
    s.c.eax = s.add(s.c.eax, 4);
    s.c.ebx = s.and(s.c.ebx, 1);
    s.c.ebx = s.c.ebx.wrapping_add(s.c.ebp.wrapping_mul(2));
    s.c.ebp = s.r16(s.c.eax.wrapping_sub(2))?;
    s.c.ebp = s.shl(s.c.ebp, 4);
    let field = s.r32(NODE_FIELDS.wrapping_add(s.c.ebx.wrapping_mul(4)))?;
    s.c.ebp = s.add(s.c.ebp, field);
    s.c.ebx = s.c.ebp;
    s.c.ebp = s.arg(0x2c)?;
    s.w16(s.c.ebx.wrapping_add(s.c.ebp), s.c.edx)
}

/// `2e22d0`: the old stream is spent; copy the rest of the new one.
fn drain_new(s: &mut Op) -> Fault {
    s.cmp(s.c.ecx, s.arg(0x30)?);
    if !s.below() {
        return Ok(());
    }
    loop {
        s.c.edx = s.r32(s.c.ecx)?;
        s.w32(s.c.eax, s.c.edx)?;
        s.c.ebp = s.r32(s.c.edi)?;
        s.c.ebx = s.zero();
        s.c.ebx = s.r8(s.c.eax)?;
        s.c.edx = s.c.eax;
        s.c.edx = s.sub(s.c.edx, s.c.ebp);
        s.c.ebp = s.arg(0x38)?;
        s.c.ebp = s.add(s.c.ebp, s.c.ebp);
        s.c.edx = s.sar(s.c.edx, 2);
        s.c.ecx = s.add(s.c.ecx, 4);
        s.c.ebx = s.and(s.c.ebx, 1);
        s.c.ebx = s.add(s.c.ebx, s.c.ebp);
        s.c.ebp = s.r16(s.c.eax.wrapping_add(2))?;
        s.c.ebp = s.shl(s.c.ebp, 4);
        let field = s.r32(NODE_FIELDS.wrapping_add(s.c.ebx.wrapping_mul(4)))?;
        s.c.ebp = s.add(s.c.ebp, field);
        s.c.eax = s.add(s.c.eax, 4);
        s.c.ebx = s.c.ebp;
        s.c.ebp = s.arg(0x2c)?;
        s.w16(s.c.ebx.wrapping_add(s.c.ebp), s.c.edx)?;
        s.cmp(s.c.ecx, s.arg(0x30)?);
        if !s.below() {
            return Ok(());
        }
    }
}

/// `2e2210`: interleave the two streams, `bx` and `dx` their next values.
fn interleave(s: &mut Op) -> Fault {
    loop {
        s.cmp(s.c.esi, s.arg(0x34)?);
        if !s.below() {
            return drain_new(s);
        }
        s.cmp16(s.c.ebx, s.c.edx);
        if s.below() {
            // While the new value is below the old one.
            loop {
                s.cmp(s.c.ecx, s.arg(0x30)?);
                if !s.below() {
                    break;
                }
                take_one(s, true)?;
                s.load_dx(s.c.ecx)?;
                s.cmp16(s.c.edx, s.r16(s.c.esi)?);
                if !s.below() {
                    break;
                }
            }
        }
        s.load_dx(s.c.esi)?;
        s.load_bx(s.c.ecx)?;
        s.cmp16(s.c.ebx, s.c.edx);
        if !s.below() {
            loop {
                s.cmp(s.c.esi, s.arg(0x34)?);
                if !s.below() {
                    break;
                }
                take_one(s, false)?;
                s.load_dx(s.c.esi)?;
                s.load_bx(s.c.ecx)?;
                s.cmp16(s.c.ebx, s.c.edx);
                if s.below() {
                    break;
                }
            }
        }
        s.cmp(s.c.ecx, s.arg(0x30)?);
        if !s.below() {
            return Ok(());
        }
    }
}

pub(super) fn merge(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x2e_21a7 => merge_copied(s),
        0x2e_2362 => {
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.ebx = s.pop()?;
            s.c.esp = s.add(s.c.esp, 0x18);
            s.ret(0x10)
        }
        _ => {
            s.c.esp = s.sub(s.c.esp, 0x18);
            s.push(s.c.ebx)?;
            s.c.ebx = s.arg(0x24)?;
            s.push_all(&[s.c.ebp, s.c.esi, s.c.edi])?;
            s.c.edi = s.c.ecx;
            s.push(s.c.ebx)?;
            s.c.ecx = s.sp(0x18);
            s.call(TAKE_WORDS, 0x2e_21a7)
        }
    }
}

fn merge_copied(s: &mut Op) -> Step {
    s.c.eax = s.zero();
    s.logic(s.c.ebx);
    let empty = s.not_greater();
    s.set_arg(0x18, s.c.ebx)?;
    if !empty {
        // Keep the old endpoints aside.
        loop {
            s.c.ecx = s.r32(s.c.edi)?;
            s.c.edx = s.r32(s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4)))?;
            s.c.ecx = s.arg(0x14)?;
            s.w32(s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4)), s.c.edx)?;
            s.c.eax = s.inc(s.c.eax);
            s.cmp(s.c.eax, s.c.ebx);
            if !s.less() {
                break;
            }
        }
    }
    s.c.ebp = s.arg(0x14)?;
    s.c.edx = s.r32(s.c.edi)?;
    s.c.ecx = s.c.ebp.wrapping_add(4);
    s.c.ebp = s.c.ebp.wrapping_add(s.c.ebx.wrapping_mul(4));
    s.c.esi = s.c.edx.wrapping_add(s.c.ebx.wrapping_mul(4));
    s.set_arg(0x30, s.c.ebp)?;
    s.c.ebp = s.arg(0x34)?;
    s.c.ebx = s.add(s.c.ebx, s.c.ebp);
    s.c.eax = s.c.edx.wrapping_add(4);
    s.c.edx = s.c.edx.wrapping_add(s.c.ebx.wrapping_mul(4));
    s.set_arg(0x34, s.c.edx)?;
    s.load_dx(s.c.esi)?;
    s.cmp16(s.r16(s.c.ecx)?, s.c.edx);
    if s.below() {
        loop {
            s.c.ecx = s.add(s.c.ecx, 4);
            s.c.eax = s.add(s.c.eax, 4);
            s.cmp16(s.r16(s.c.ecx)?, s.c.edx);
            if !s.below() {
                break;
            }
        }
    }
    s.cmp(s.c.ecx, s.arg(0x30)?);
    s.c.ebp = s.arg(0x2c)?;
    if s.below() {
        s.load_bx(s.c.ecx)?;
        interleave(s)?;
    }
    merged_streams(s)?;
    s.c.ecx = s.sp(0x14);
    s.call(GIVE_WORDS, 0x2e_2362)
}

// ---- 2e2370: drop the removed endpoints from an axis ----

pub(super) fn sort_and_remove(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x2e_239b => {
            s.c.esp = s.add(s.c.esp, 0x10);
            remove(s)
        }
        0x2e_2492 => {
            s.c.esp = s.add(s.c.esp, 0x0c);
            removed(s)
        }
        _ => {
            s.c.esp = s.sub(s.c.esp, 0x0c);
            s.push(s.c.ebx)?;
            s.c.ebx = s.arg(0x18)?;
            s.c.eax = s.r32(s.c.ebx.wrapping_add(4))?;
            s.cmp(s.c.eax, 1);
            s.push_all(&[s.c.ebp, s.c.esi, s.c.edi])?;
            s.c.edi = s.c.ecx;
            s.w8(s.sp(0x14), 0)?;
            if s.not_greater() {
                return remove(s);
            }
            s.c.ecx = s.arg(0x14)?;
            s.c.edx = s.r32(s.c.ebx)?;
            s.push(s.c.ecx)?;
            s.c.eax = s.dec(s.c.eax);
            s.push_all(&[s.c.eax, 0, s.c.edx])?;
            s.call(SORT_PAIRS, 0x2e_239b)
        }
    }
}

/// `2e239e`: slide the runs between removed positions down over them.
fn remove(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.ebx)?;
    s.c.eax = s.r32(s.c.ebx.wrapping_add(4))?;
    s.c.esi = s.r16(s.c.ecx)?;
    s.c.edx = s.r32(s.c.edi.wrapping_add(4))?;
    s.set_arg(0x18, s.c.eax)?;
    s.c.eax = 1;
    s.cmp(s.c.esi, s.c.eax);
    s.set_arg(0x14, s.c.edx)?;
    s.set_arg(0x10, s.c.eax)?;
    s.c.ecx = s.c.eax;
    if !s.not_greater() {
        // Renumber the nodes before the first removal.
        loop {
            s.c.edx = s.r32(s.c.edi)?;
            s.c.ebp = s.arg(0x2c)?;
            s.c.ebp = s.r32(s.c.ebp)?;
            s.c.eax =
                s.c.edx
                    .wrapping_add(s.c.ecx.wrapping_mul(4))
                    .wrapping_add(2);
            s.c.edx = s.r16(s.c.eax)?;
            s.load_dx(s.c.ebp.wrapping_add(s.c.edx.wrapping_mul(2)))?;
            s.c.ecx = s.inc(s.c.ecx);
            s.cmp(s.c.ecx, s.c.esi);
            s.w16(s.c.eax, s.c.edx)?;
            if !s.less() {
                break;
            }
        }
        s.c.eax = s.arg(0x10)?;
        s.c.edx = s.arg(0x14)?;
    }
    s.cmp(s.c.ecx, s.c.edx);
    if s.less() {
        runs(s)?;
    }
    s.c.eax = s.r32(s.c.edi.wrapping_add(8))?;
    s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
    s.cmp(s.c.eax, s.c.esi);
    if s.less() {
        s.c.eax = s.add(s.c.eax, s.c.eax);
        s.cmp(s.c.esi, s.c.eax);
        if !s.less() {
            s.c.eax = s.c.esi;
        }
        s.push_all(&[4, s.c.eax, s.c.edi])?;
        return s.call(ARRAY_RESERVE, 0x2e_2492);
    }
    removed(s)
}

/// `2e23f0`: each run up to the next removed position.
fn runs(s: &mut Op) -> Fault {
    loop {
        s.cmp(s.c.eax, s.arg(0x18)?);
        if s.less() {
            s.c.ebp = s.r32(s.c.ebx)?;
            s.c.ebp = s.r16(s.c.ebp.wrapping_add(s.c.eax.wrapping_mul(2)))?;
            s.c.eax = s.inc(s.c.eax);
            s.set_arg(0x10, s.c.eax)?;
        } else {
            s.c.ebp = s.c.edx;
        }
        s.c.ecx = s.inc(s.c.ecx);
        s.cmp(s.c.ecx, s.c.ebp);
        if s.less() {
            run(s)?;
        }
        s.cmp(s.c.ecx, s.c.edx);
        if !s.less() {
            return Ok(());
        }
    }
}

/// `2e2410`: move endpoints `ecx..ebp` down to `esi`, renumbering nodes.
fn run(s: &mut Op) -> Fault {
    loop {
        s.c.eax = s.r32(s.c.edi)?;
        s.c.ebx = s.r32(s.c.eax.wrapping_add(s.c.ecx.wrapping_mul(4)))?;
        s.c.edx = s.c.esi.wrapping_mul(4);
        s.w32(s.c.edx.wrapping_add(s.c.eax), s.c.ebx)?;
        s.c.eax = s.r32(s.c.edi)?;
        s.c.ebx = s.arg(0x2c)?;
        s.c.ebx = s.r32(s.c.ebx)?;
        s.c.eax = s.add(s.c.eax, s.c.edx);
        s.c.edx = s.r16(s.c.eax.wrapping_add(2))?;
        s.load_dx(s.c.ebx.wrapping_add(s.c.edx.wrapping_mul(2)))?;
        s.c.ebx = s.zero();
        s.c.ebx = s.r8(s.c.eax)?;
        s.w16(s.c.eax.wrapping_add(2), s.c.edx)?;
        s.c.eax = s.arg(0x28)?;
        s.c.eax = s.add(s.c.eax, s.c.eax);
        s.c.ebx = s.and(s.c.ebx, 1);
        s.c.ebx = s.add(s.c.ebx, s.c.eax);
        s.c.eax = s.c.edx & 0xffff;
        s.c.edx = s.r32(NODE_FIELDS.wrapping_add(s.c.ebx.wrapping_mul(4)))?;
        s.c.eax = s.shl(s.c.eax, 4);
        s.c.eax = s.add(s.c.eax, s.c.edx);
        s.c.edx = s.arg(0x20)?;
        s.c.ecx = s.inc(s.c.ecx);
        s.w16(s.c.eax.wrapping_add(s.c.edx), s.c.esi)?;
        s.c.esi = s.inc(s.c.esi);
        s.cmp(s.c.ecx, s.c.ebp);
        if !s.less() {
            break;
        }
    }
    s.c.ebx = s.arg(0x24)?;
    s.c.edx = s.arg(0x14)?;
    s.c.eax = s.arg(0x10)?;
    Ok(())
}

fn removed(s: &mut Op) -> Step {
    s.w32(s.c.edi.wrapping_add(4), s.c.esi)?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.c.ebp = s.pop()?;
    s.c.ebx = s.pop()?;
    s.c.esp = s.add(s.c.esp, 0x0c);
    s.ret(0x10)
}

// ---- 2e3b00: renumber the nodes into x-axis order ----

pub(super) fn defragment(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x2e_3b2b => {
            s.push(s.c.edi)?;
            s.c.ecx = s.sp(0x18);
            s.set_arg(0x5c, 0)?;
            s.set_arg(0x44, s.c.edi)?;
            s.call(TAKE_WORDS, 0x2e_3b41)
        }
        0x2e_3b41 => {
            s.c.ebx = 1;
            s.push(s.c.edi)?;
            s.c.ecx = s.sp(0x2c);
            s.w8(s.sp(0x5c), s.c.ebx)?;
            s.set_arg(0x1c, s.c.edi)?;
            s.call(TAKE_WORDS, 0x2e_3b58)
        }
        0x2e_3b58 => keep_nodes(s),
        0x2e_3be0 => {
            s.c.esp = s.add(s.c.esp, 0x10);
            reorder(s)
        }
        0x2e_3d0c => {
            s.c.ecx = s.sp(0x14);
            s.w8(s.sp(0x58), 0)?;
            s.call(GIVE_WORDS, 0x2e_3d1a)
        }
        0x2e_3d1a => {
            s.c.ecx = s.sp(0x3c);
            s.set_arg(0x58, u32::MAX)?;
            s.call(GIVE_NODES, 0x2e_3d2b)
        }
        0x2e_3d2b => {
            s.c.ecx = s.arg(0x50)?;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.ebx = s.pop()?;
            s.w32(s.head(), s.c.ecx)?;
            s.c.esp = s.add(s.c.esp, 0x4c);
            s.ret(0)
        }
        _ => {
            s.link(0x37_4138)?;
            s.c.esp = s.sub(s.c.esp, 0x40);
            s.push_all(&[s.c.ebx, s.c.ebp, s.c.esi])?;
            s.c.esi = s.c.ecx;
            s.push(s.c.edi)?;
            s.c.edi = s.r32(s.c.esi.wrapping_add(0x44))?;
            s.push(s.c.edi)?;
            s.c.ecx = s.sp(0x40);
            s.call(TAKE_NODES, 0x2e_3b2b)
        }
    }
}

/// Copy the nodes aside, note each node's x position and sort those.
fn keep_nodes(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x44))?;
    s.c.eax = s.zero();
    s.logic(s.c.ecx);
    let empty = s.not_greater();
    s.w8(s.sp(0x58), 2)?;
    s.set_arg(0x2c, s.c.edi)?;
    if !empty {
        s.c.ecx = s.zero();
        loop {
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x40))?;
            s.c.edi = s.arg(0x3c)?;
            s.c.edx = s.add(s.c.edx, s.c.ecx);
            s.c.ebp = s.r32(s.c.edx)?;
            s.c.edi = s.add(s.c.edi, s.c.ecx);
            s.w32(s.c.edi, s.c.ebp)?;
            s.copy_node(s.c.edx, s.c.edi)?;
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x40))?;
            s.c.edx = s.r16(s.c.ecx.wrapping_add(s.c.edx).wrapping_add(8))?;
            s.c.edi = s.r32(s.c.esi.wrapping_add(0x4c))?;
            s.load_dx(s.c.edi.wrapping_add(s.c.edx.wrapping_mul(4)))?;
            s.c.edi = s.arg(0x14)?;
            s.w16(s.c.edi.wrapping_add(s.c.eax.wrapping_mul(4)), s.c.edx)?;
            s.c.edx = s.arg(0x14)?;
            let slot = s.c.edx.wrapping_add(s.c.eax.wrapping_mul(4));
            s.w16(slot.wrapping_add(2), s.c.eax)?;
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x44))?;
            s.c.eax = s.inc(s.c.eax);
            s.c.ecx = s.add(s.c.ecx, 0x10);
            s.cmp(s.c.eax, s.c.edx);
            if !s.less() {
                break;
            }
        }
    }
    s.c.eax = s.arg(0x18)?;
    s.c.ecx = s.arg(0x14)?;
    s.c.eax = s.dec(s.c.eax);
    s.c.ecx = s.add(s.c.ecx, 4);
    s.cmp(s.c.eax, s.c.ebx);
    let sorted = s.not_greater();
    s.w8(s.sp(0x10), 0)?;
    if sorted {
        return reorder(s);
    }
    s.c.edx = s.arg(0x10)?;
    s.push(s.c.edx)?;
    s.c.eax = s.dec(s.c.eax);
    s.push_all(&[s.c.eax, 0, s.c.ecx])?;
    s.call(SORT_ENDPOINTS, 0x2e_3be0)
}

/// `2e3be3`: put the nodes in their new order and renumber every reference.
fn reorder(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x44))?;
    s.c.eax = s.zero();
    s.logic(s.c.ecx);
    if !s.not_greater() {
        s.c.ecx = s.zero();
        loop {
            // The new index of each old node, and the node moved there.
            let old = |s: &mut Op| -> Fault {
                s.c.edx = s.arg(0x14)?;
                let at = s.c.edx.wrapping_add(s.c.eax.wrapping_mul(4));
                s.c.edx = s.r16(at.wrapping_add(2))?;
                Ok(())
            };
            old(s)?;
            s.c.edi = s.arg(0x28)?;
            s.w32(s.c.edi.wrapping_add(s.c.edx.wrapping_mul(4)), s.c.eax)?;
            old(s)?;
            s.c.edi = s.arg(0x3c)?;
            s.c.edx = s.shl(s.c.edx, 4);
            s.c.edx = s.add(s.c.edx, s.c.edi);
            s.c.ebp = s.r32(s.c.edx)?;
            s.c.edi = s.r32(s.c.esi.wrapping_add(0x40))?;
            s.c.edi = s.add(s.c.edi, s.c.ecx);
            s.w32(s.c.edi, s.c.ebp)?;
            s.copy_node(s.c.edx, s.c.edi)?;
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x44))?;
            s.c.eax = s.inc(s.c.eax);
            s.c.ecx = s.add(s.c.ecx, 0x10);
            s.cmp(s.c.eax, s.c.edx);
            if !s.less() {
                break;
            }
        }
    }
    repoint(s)?;
    s.c.ecx = s.sp(0x28);
    s.w8(s.sp(0x58), s.c.ebx)?;
    s.call(GIVE_WORDS, 0x2e_3d0c)
}

/// The handles, the markers and the three axes follow their nodes.
fn repoint(s: &mut Op) -> Fault {
    s.cmp(s.r32(s.c.esi.wrapping_add(0x44))?, s.c.ebx);
    s.c.ecx = s.c.ebx;
    if !s.not_greater() {
        s.c.edi = 0x10;
        loop {
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x40))?;
            s.c.edx = s.c.edi.wrapping_add(s.c.eax);
            s.c.eax = s.r32(s.c.edx.wrapping_add(0x0c))?;
            s.logic8(s.c.ebx & s.c.eax);
            if s.zf() {
                s.c.edx = s.c.eax;
                s.w32(s.c.edx, s.c.ecx)?;
            } else {
                s.c.edx = s.r32(s.c.esi.wrapping_add(0x78))?;
                s.c.eax = s.and(s.c.eax, 0xffff_fffe);
                s.w16(s.c.eax.wrapping_add(s.c.edx), s.c.ecx)?;
            }
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x44))?;
            s.c.ecx = s.inc(s.c.ecx);
            s.c.edi = s.add(s.c.edi, 0x10);
            s.cmp(s.c.ecx, s.c.eax);
            if !s.less() {
                break;
            }
        }
    }
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x70))?;
    s.c.edi = s.zero();
    s.cmp(s.c.eax, s.c.edi);
    let none = s.not_greater();
    s.set_arg(0x10, s.c.edi)?;
    if !none {
        loop {
            marker_nodes(s)?;
            s.c.eax = s.arg(0x10)?;
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0x70))?;
            s.c.eax = s.inc(s.c.eax);
            s.c.edi = s.add(s.c.edi, 0x10);
            s.cmp(s.c.eax, s.c.ecx);
            s.set_arg(0x10, s.c.eax)?;
            if !s.less() {
                break;
            }
        }
        s.c.ebx = 1;
    }
    s.c.edx = s.c.esi.wrapping_add(0x50);
    s.c.esi = 3;
    loop {
        axis_nodes(s)?;
        s.c.edx = s.add(s.c.edx, 0x0c);
        s.c.esi = s.dec(s.c.esi);
        if s.zf() {
            return Ok(());
        }
    }
}

/// One marker's node list, last first.
fn marker_nodes(s: &mut Op) -> Fault {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x78))?;
    s.c.ecx = s.r32(s.c.eax.wrapping_add(s.c.edi).wrapping_add(8))?;
    s.c.eax = s.add(s.c.eax, s.c.edi);
    s.c.ecx = s.dec(s.c.ecx);
    while !s.sf() {
        s.c.edx = s.r32(s.c.eax.wrapping_add(4))?;
        s.c.ebx = s.r16(s.c.edx.wrapping_add(s.c.ecx.wrapping_mul(2)))?;
        s.c.ebp = s.arg(0x28)?;
        s.load_bx(s.c.ebp.wrapping_add(s.c.ebx.wrapping_mul(4)))?;
        s.c.edx = s.c.edx.wrapping_add(s.c.ecx.wrapping_mul(2));
        s.c.ecx = s.dec(s.c.ecx);
        s.w16(s.c.edx, s.c.ebx)?;
    }
    Ok(())
}

/// One axis's endpoints.
fn axis_nodes(s: &mut Op) -> Fault {
    s.c.edi = s.r32(s.c.edx)?;
    s.c.eax = s.r32(s.c.edx.wrapping_sub(4))?;
    s.c.ecx = s.zero();
    s.logic(s.c.edi);
    if s.not_greater() {
        return Ok(());
    }
    s.c.eax = s.add(s.c.eax, 2);
    loop {
        s.c.edi = s.r16(s.c.eax)?;
        s.c.ebp = s.arg(0x28)?;
        let new = s.r16(s.c.ebp.wrapping_add(s.c.edi.wrapping_mul(4)))?;
        s.c.edi = s.c.edi & 0xffff_0000 | new;
        s.w16(s.c.eax, s.c.edi)?;
        s.c.edi = s.r32(s.c.edx)?;
        s.c.ecx = s.inc(s.c.ecx);
        s.c.eax = s.add(s.c.eax, 4);
        s.cmp(s.c.ecx, s.c.edi);
        if !s.less() {
            return Ok(());
        }
    }
}
