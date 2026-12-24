//! The motion state changes: an entity starts to move and joins an island and
//! the broadphase (`30f380`), or becomes fixed and leaves (`30f960`).

use super::{ARRAY_RESERVE, Fault, Op, Step};
use runtime::TransferAbi;

pub(super) const ADD_ISLAND: u32 = 0x30_c8e0;
pub(super) const ADD_BROADPHASE: u32 = 0x30_df80;
pub(super) const STACK_ARRAY: u32 = 0x30_d740;
pub(super) const STACK_ARRAY_END: u32 = 0x30_d7d0;
pub(super) const SPLIT_CONSTRAINTS: u32 = 0x30_f8d0;
pub(super) const ISLAND_REMOVE_ENTITY: u32 = 0x31_69c0;
pub(super) const ISLAND_ADD_ENTITY: u32 = 0x31_6d60;
/// The constraint type that has no island.
const UNBOUND: u32 = 0x0b;

/// The next slot of the world's pending `{entity, entity}` list at
/// `esi + 0x20`, its new size in `ebx`: the reserving call when it is full.
fn pending_slot(s: &mut Op, resume: u32) -> Fault<Option<TransferAbi>> {
    s.c.ebx = s.r32(s.c.esi.wrapping_add(0x24))?;
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x28))?;
    s.c.edi = s.c.esi.wrapping_add(0x20);
    s.c.ebx = s.inc(s.c.ebx);
    s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
    s.cmp(s.c.eax, s.c.ebx);
    if !s.less() {
        return Ok(None);
    }
    s.c.eax = s.add(s.c.eax, s.c.eax);
    s.cmp(s.c.ebx, s.c.eax);
    if !s.less() {
        s.c.eax = s.c.ebx;
    }
    s.push_all(&[8, s.c.eax, s.c.edi])?;
    s.call(ARRAY_RESERVE, resume).map(Some)
}

/// The end of the last pair of the pending list, `offset` back from it.
fn pending_at(s: &mut Op, offset: u32) -> Fault<u32> {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x24))?;
    let data = s.r32(s.c.edi)?;
    Ok(data
        .wrapping_add(s.c.eax.wrapping_mul(8))
        .wrapping_sub(offset))
}

pub(super) fn to_dynamic(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_f3b6 => {
            s.push(s.c.ebp)?;
            s.c.ecx = s.c.esi;
            s.call(ADD_BROADPHASE, 0x30_f3be)
        }
        0x30_f3be => move_in(s),
        0x30_f40c => {
            s.c.eax = s.arg(0x5c)?;
            s.c.esp = s.add(s.c.esp, 8);
            move_entity(s)
        }
        0x30_f42f => {
            s.c.ecx = s.arg(0x14)?;
            s.c.edx = s.r32(s.c.ecx)?;
            s.c.eax = s.sp(0x1c);
            s.push(s.c.eax)?;
            s.c.eax = s.r32(s.c.ebx)?;
            s.c.eax = s.r32(s.c.eax.wrapping_add(s.c.ebp))?;
            s.push(s.c.eax)?;
            s.virtual_call(s.c.edx, 8, 0x30_f443)
        }
        0x30_f443 => moved(s),
        0x30_f48e => constraint(s),
        0x30_f4dd => {
            s.c.edx = s.arg(0x60)?;
            s.c.esp = s.add(s.c.esp, 0x0c);
            pend_fixed(s)
        }
        0x30_f526 => {
            s.c.ecx = s.arg(0x1c)?;
            s.c.esp = s.add(s.c.esp, 0x0c);
            pend_other(s)
        }
        0x30_f564 => islands(s),
        0x30_f5be => {
            s.c.edx = s.arg(0x54)?;
            s.c.eax = s.r32(s.c.edx)?;
            s.c.ecx = s.r32(s.c.eax.wrapping_add(s.c.edi.wrapping_mul(4)))?;
            s.push(s.c.ecx)?;
            s.c.ecx = s.r32(s.c.esi.wrapping_add(0x2c))?;
            s.call(ISLAND_REMOVE_ENTITY, 0x30_f5d0)
        }
        0x30_f5d0 => {
            s.c.edx = s.r32(s.c.ebp.wrapping_add(0x94))?;
            s.c.eax = s.arg(0x50)?;
            s.c.eax = s.r32(s.c.edx.wrapping_add(s.c.eax.wrapping_mul(4)))?;
            s.w32(s.c.eax.wrapping_add(0x10), s.c.ebx)?;
            query_action(s)
        }
        0x30_f5f7 => actions(s),
        0x30_f63f => {
            s.c.ecx = s.arg(0x24)?;
            s.c.edx = s.arg(0x1c)?;
            s.c.esp = s.add(s.c.esp, 0x0c);
            pend_action(s)
        }
        0x30_f694 => {
            s.c.ecx = s.arg(0x40)?;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.ebx = s.pop()?;
            s.w32(s.head(), s.c.ecx)?;
            s.c.esp = s.add(s.c.esp, 0x3c);
            s.ret(8)
        }
        _ => {
            s.link(0x37_54f8)?;
            s.c.esp = s.sub(s.c.esp, 0x30);
            s.push_all(&[s.c.ebx, s.c.ebp])?;
            s.c.ebp = s.arg(0x48)?;
            s.push(s.c.esi)?;
            s.c.esi = s.c.ecx;
            s.c.ebx = s.r8(s.c.esi.wrapping_add(0x12c))? as u8 as i8 as u32;
            s.push_all(&[s.c.edi, s.c.ebp])?;
            s.w8(s.c.esi.wrapping_add(0x12c), 1)?;
            s.call(ADD_ISLAND, 0x30_f3b6)
        }
    }
}

/// Move the listed entities into the new entity's island.
fn move_in(s: &mut Op) -> Step {
    s.w8(s.c.esi.wrapping_add(0x12c), s.c.ebx)?;
    s.c.ebx = s.arg(0x54)?;
    s.c.eax = s.r32(s.c.ebx.wrapping_add(4))?;
    s.logic(s.c.eax);
    s.c.edi = s.r32(s.c.ebp.wrapping_add(0x44))?;
    s.set_arg(0x14, s.c.edi)?;
    s.set_arg(0x10, 0)?;
    if s.not_greater() {
        return constraints(s);
    }
    s.c.edi = s.add(s.c.edi, 0x58);
    next_move(s)
}

fn next_move(s: &mut Op) -> Step {
    s.c.ebp = s.arg(0x10)?;
    s.c.ecx = s.r32(s.c.edi.wrapping_add(8))?;
    s.c.eax = s.r32(s.c.ebx)?;
    s.c.edx = s.r32(s.c.edi.wrapping_add(4))?;
    s.c.ebp = s.shl(s.c.ebp, 2);
    s.c.eax = s.add(s.c.eax, s.c.ebp);
    s.c.ecx = s.and(s.c.ecx, 0x7fff_ffff);
    s.cmp(s.c.edx, s.c.ecx);
    s.set_arg(0x54, s.c.eax)?;
    if s.zf() {
        return s.grow(s.c.edi, 0x30_f40c);
    }
    move_entity(s)
}

fn move_entity(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.eax)?;
    s.c.edx = s.r32(s.c.edi.wrapping_add(4))?;
    s.c.ecx = s.r32(s.c.edi)?;
    s.w32(s.c.ecx.wrapping_add(s.c.edx.wrapping_mul(4)), s.c.eax)?;
    s.inc_word(s.c.edi.wrapping_add(4))?;
    s.c.ecx = s.r32(s.c.ebx)?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(s.c.ebp))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.eax = s.sp(0x1c);
    s.push(s.c.eax)?;
    s.virtual_call(s.c.edx, 0x28, 0x30_f42f)
}

fn moved(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.ebx)?;
    s.c.ebp = s.r32(s.c.ecx.wrapping_add(s.c.ebp))?;
    s.c.edx = s.arg(0x14)?;
    s.c.eax = s.arg(0x10)?;
    s.w32(s.c.ebp.wrapping_add(0x14), s.c.edx)?;
    s.c.ecx = s.r32(s.c.ebx.wrapping_add(4))?;
    s.c.eax = s.inc(s.c.eax);
    s.cmp(s.c.eax, s.c.ecx);
    s.set_arg(0x10, s.c.eax)?;
    if s.less() {
        return next_move(s);
    }
    s.c.ebp = s.arg(0x50)?;
    constraints(s)
}

/// `30f463`: pair up the entity's constraints.
fn constraints(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x8c))?;
    s.c.edi = s.zero();
    s.logic(s.c.eax);
    let none = s.not_greater();
    s.set_arg(0x50, s.c.edi)?;
    if none {
        return stack_array(s);
    }
    query_constraint(s)
}

fn query_constraint(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x88))?;
    s.c.ecx = s.r32(s.c.eax.wrapping_add(s.c.edi.wrapping_mul(4)))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.virtual_call(s.c.edx, 0x20, 0x30_f48e)
}

fn constraint(s: &mut Op) -> Step {
    s.cmp(s.c.eax, UNBOUND);
    if s.zf() {
        return next_constraint(s);
    }
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x88))?;
    s.c.eax = s.r32(s.c.eax.wrapping_add(s.c.edi.wrapping_mul(4)))?;
    s.c.ecx = s.r32(s.c.eax.wrapping_add(0x0c))?;
    s.cmp(s.c.ecx, s.c.ebp);
    let first = s.zf();
    s.set_arg(0x10, s.c.ecx)?;
    if first {
        s.c.edx = s.r32(s.c.eax.wrapping_add(0x10))?;
        let fixed = s.r8(s.c.edx.wrapping_add(0x40))?;
        s.c.eax = s.c.eax & !0xff | fixed;
        s.logic8(fixed);
        s.set_arg(0x54, s.c.edx)?;
        if fixed == 0 {
            if let Some(call) = pending_slot(s, 0x30_f4dd)? {
                return Ok(call);
            }
            return pend_fixed(s);
        }
    }
    let fixed = s.r8(s.c.ecx.wrapping_add(0x40))?;
    s.c.eax = s.c.eax & !0xff | fixed;
    s.logic8(fixed);
    if fixed != 0 {
        return next_constraint(s);
    }
    if let Some(call) = pending_slot(s, 0x30_f526)? {
        return Ok(call);
    }
    pend_other(s)
}

fn pend_fixed(s: &mut Op) -> Step {
    s.w32(s.c.edi.wrapping_add(4), s.c.ebx)?;
    let at = pending_at(s, 8)?;
    s.c.ecx = s.r32(s.c.edi)?;
    s.w32(at, s.c.ebp)?;
    let at = pending_at(s, 4)?;
    s.c.ecx = s.r32(s.c.edi)?;
    s.w32(at, s.c.edx)?;
    paired(s)
}

fn pend_other(s: &mut Op) -> Step {
    s.w32(s.c.edi.wrapping_add(4), s.c.ebx)?;
    let at = pending_at(s, 8)?;
    s.c.edx = s.r32(s.c.edi)?;
    s.w32(at, s.c.ebp)?;
    let at = pending_at(s, 4)?;
    s.c.edx = s.r32(s.c.edi)?;
    s.w32(at, s.c.ecx)?;
    paired(s)
}

/// `30f542`.
fn paired(s: &mut Op) -> Step {
    s.c.edi = s.arg(0x50)?;
    next_constraint(s)
}

fn next_constraint(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x8c))?;
    s.c.edi = s.inc(s.c.edi);
    s.cmp(s.c.edi, s.c.eax);
    s.set_arg(0x50, s.c.edi)?;
    if s.less() {
        return query_constraint(s);
    }
    stack_array(s)
}

/// `30f559`: a scratch array for each action's entities.
fn stack_array(s: &mut Op) -> Step {
    s.push(0x10)?;
    s.c.ecx = s.sp(0x30);
    s.call(STACK_ARRAY, 0x30_f564)
}

fn islands(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x2c))?;
    s.c.ecx = s.r32(s.c.ebp.wrapping_add(0x98))?;
    s.c.ebx = s.zero();
    s.c.eax = s.add(s.c.eax, 0x4c);
    s.cmp(s.c.ecx, s.c.ebx);
    let none = s.not_greater();
    s.set_arg(0x48, s.c.ebx)?;
    s.set_arg(0x54, s.c.eax)?;
    s.set_arg(0x50, s.c.ebx)?;
    if none {
        return actions_done(s);
    }
    action(s)
}

/// `30f590`: move the action out of the fixed island if it was there.
fn action(s: &mut Op) -> Step {
    s.c.edx = s.r32(s.c.eax.wrapping_add(4))?;
    s.c.edi = s.zero();
    s.logic(s.c.edx);
    if s.not_greater() {
        return query_action(s);
    }
    s.c.ecx = s.r32(s.c.ebp.wrapping_add(0x94))?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(s.c.ebx.wrapping_mul(4)))?;
    s.c.eax = s.r32(s.c.eax)?;
    loop {
        s.cmp(s.c.ecx, s.r32(s.c.eax)?);
        if s.zf() {
            s.c.ebx = s.arg(0x14)?;
            s.push(s.c.ecx)?;
            s.c.ecx = s.c.ebx;
            return s.call(ISLAND_ADD_ENTITY, 0x30_f5be);
        }
        s.c.edi = s.inc(s.c.edi);
        s.c.eax = s.add(s.c.eax, 4);
        s.cmp(s.c.edi, s.c.edx);
        if !s.less() {
            return query_action(s);
        }
    }
}

fn query_action(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.ebp.wrapping_add(0x94))?;
    s.c.ebx = s.arg(0x50)?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(s.c.ebx.wrapping_mul(4)))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.eax = s.sp(0x2c);
    s.push(s.c.eax)?;
    s.virtual_call(s.c.edx, 0x18, 0x30_f5f7)
}

fn actions(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x30)?;
    s.c.edx = s.zero();
    s.logic(s.c.eax);
    let none = s.not_greater();
    s.set_arg(0x10, s.c.edx)?;
    if none {
        return next_action(s);
    }
    action_entity(s)
}

/// `30f605`: pair the entity with each moving one the action names.
fn action_entity(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x2c)?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(s.c.edx.wrapping_mul(4)))?;
    let fixed = s.r8(s.c.ecx.wrapping_add(0x40))?;
    s.c.eax = s.c.eax & !0xff | fixed;
    s.logic8(fixed);
    s.set_arg(0x18, s.c.ecx)?;
    if fixed != 0 {
        return next_action_entity(s);
    }
    s.cmp(s.c.ecx, s.c.ebp);
    if s.zf() {
        return next_action_entity(s);
    }
    if let Some(call) = pending_slot(s, 0x30_f63f)? {
        return Ok(call);
    }
    pend_action(s)
}

fn pend_action(s: &mut Op) -> Step {
    s.w32(s.c.edi.wrapping_add(4), s.c.ebx)?;
    let at = pending_at(s, 8)?;
    s.c.ebx = s.r32(s.c.edi)?;
    s.w32(at, s.c.ecx)?;
    let at = pending_at(s, 4)?;
    s.c.ecx = s.r32(s.c.edi)?;
    s.w32(at, s.c.ebp)?;
    next_action_entity(s)
}

fn next_action_entity(s: &mut Op) -> Step {
    s.c.eax = s.arg(0x30)?;
    s.c.edx = s.inc(s.c.edx);
    s.cmp(s.c.edx, s.c.eax);
    s.set_arg(0x10, s.c.edx)?;
    if s.less() {
        return action_entity(s);
    }
    s.c.ebx = s.arg(0x50)?;
    next_action(s)
}

fn next_action(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.ebp.wrapping_add(0x98))?;
    s.c.ebx = s.inc(s.c.ebx);
    s.cmp(s.c.ebx, s.c.eax);
    s.set_arg(0x50, s.c.ebx)?;
    if s.less() {
        s.c.eax = s.arg(0x54)?;
        return action(s);
    }
    actions_done(s)
}

fn actions_done(s: &mut Op) -> Step {
    s.c.ecx = s.sp(0x2c);
    s.set_arg(0x48, u32::MAX)?;
    s.call(STACK_ARRAY_END, 0x30_f694)
}

pub(super) fn to_fixed(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x30_f99f => island_constraint(s),
        0x30_fa05 => {
            s.c.edx = s.r32(s.c.edi)?;
            s.c.eax = s.sp(0x14);
            s.push_all(&[s.c.eax, s.c.ebx])?;
            s.c.ecx = s.c.edi;
            s.virtual_call(s.c.edx, 0x0c, 0x30_fa12)
        }
        0x30_fa12 => {
            s.c.ecx = s.arg(0x10)?;
            s.c.esi = s.r32(s.c.ecx.wrapping_add(0x2c))?;
            s.c.edx = s.r32(s.c.esi.wrapping_add(0x60))?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x5c))?;
            s.c.esi = s.add(s.c.esi, 0x58);
            s.c.edx = s.and(s.c.edx, 0x7fff_ffff);
            s.cmp(s.c.eax, s.c.edx);
            if s.zf() {
                return s.grow(s.c.esi, 0x30_fa34);
            }
            fix_constraint(s)
        }
        0x30_fa34 => {
            s.c.esp = s.add(s.c.esp, 8);
            fix_constraint(s)
        }
        0x30_fa54 => {
            s.c.esi = s.r32(s.c.esi.wrapping_add(0x2c))?;
            s.w32(s.c.ebx.wrapping_add(0x14), s.c.esi)?;
            s.c.ebx = s.arg(0x48)?;
            s.c.ebp = s.dec(s.c.ebp);
            next_island_constraint(s)
        }
        0x30_fa76 => {
            s.c.eax = s.r32(s.c.ebx.wrapping_add(0x98))?;
            s.c.ebp = s.zero();
            s.cmp(s.c.eax, s.c.ebp);
            let none = s.not_greater();
            s.set_arg(0x40, s.c.ebp)?;
            if none {
                return split(s);
            }
            fixed_action(s)
        }
        0x30_faa3 => action_leaves(s),
        0x30_fad9 => {
            s.c.eax = s.r32(s.c.ebx.wrapping_add(0x94))?;
            s.c.ecx = s.r32(s.c.eax.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
            s.push(s.c.ecx)?;
            s.c.ecx = s.c.edi;
            s.call(ISLAND_REMOVE_ENTITY, 0x30_faea)
        }
        0x30_faea => {
            s.c.edx = s.r32(s.c.ebx.wrapping_add(0x94))?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x2c))?;
            s.c.ecx = s.r32(s.c.edx.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
            s.w32(s.c.ecx.wrapping_add(0x10), s.c.eax)?;
            next_fixed_action(s)
        }
        0x30_fb13 => {
            s.c.ecx = s.sp(0x24);
            s.set_arg(0x40, u32::MAX)?;
            s.call(STACK_ARRAY_END, 0x30_fb24)
        }
        0x30_fb24 => {
            s.c.ecx = s.arg(0x38)?;
            s.c.edi = s.pop()?;
            s.c.esi = s.pop()?;
            s.c.ebp = s.pop()?;
            s.c.ebx = s.pop()?;
            s.w32(s.head(), s.c.ecx)?;
            s.c.esp = s.add(s.c.esp, 0x34);
            s.ret(4)
        }
        _ => {
            s.link(0x37_54f8)?;
            s.c.esp = s.sub(s.c.esp, 0x28);
            s.push(s.c.ebx)?;
            s.c.ebx = s.arg(0x3c)?;
            s.push_all(&[s.c.ebp, s.c.esi, s.c.edi])?;
            s.c.edi = s.r32(s.c.ebx.wrapping_add(0x44))?;
            s.c.eax = s.r32(s.c.edi.wrapping_add(0x5c))?;
            s.c.ebp = s.zero();
            s.logic(s.c.eax);
            let none = s.not_greater();
            s.set_arg(0x10, s.c.ecx)?;
            if none {
                return fixed_array(s);
            }
            query_island_constraint(s)
        }
    }
}

/// `30f994`: the island's constraints that now hold to a fixed entity move to
/// the world's fixed island.
fn query_island_constraint(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.edi.wrapping_add(0x58))?;
    s.c.ecx = s.r32(s.c.eax.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.virtual_call(s.c.edx, 0x20, 0x30_f99f)
}

fn island_constraint(s: &mut Op) -> Step {
    s.cmp(s.c.eax, UNBOUND);
    if s.zf() {
        return next_island_constraint(s);
    }
    s.c.eax = s.r32(s.c.edi.wrapping_add(0x58))?;
    s.c.ecx = s.c.eax.wrapping_add(s.c.ebp.wrapping_mul(4));
    s.c.eax = s.r32(s.c.ecx)?;
    s.c.edx = s.r32(s.c.eax.wrapping_add(0x0c))?;
    s.cmp(s.c.edx, s.c.ebx);
    let mut holds = false;
    if s.zf() {
        s.c.esi = s.r32(s.c.eax.wrapping_add(0x10))?;
        let fixed = s.r8(s.c.esi.wrapping_add(0x40))?;
        s.cmp8(fixed, 0);
        holds = fixed != 0;
    }
    if !holds {
        s.cmp(s.r32(s.c.eax.wrapping_add(0x10))?, s.c.ebx);
        if !s.zf() {
            return next_island_constraint(s);
        }
        let fixed = s.r8(s.c.edx.wrapping_add(0x40))?;
        s.c.eax = s.c.eax & !0xff | fixed;
        s.logic8(fixed);
        if fixed == 0 {
            return next_island_constraint(s);
        }
    }
    // Take it out of the island, closing the gap.
    s.c.esi = s.r32(s.c.edi.wrapping_add(0x5c))?;
    s.c.ebx = s.r32(s.c.ecx)?;
    s.c.esi = s.dec(s.c.esi);
    s.c.ecx = s.c.esi;
    s.cmp(s.c.ebp, s.c.ecx);
    let last = !s.less();
    s.w32(s.c.edi.wrapping_add(0x5c), s.c.esi)?;
    s.c.eax = s.c.ebp;
    if !last {
        loop {
            s.c.ecx = s.r32(s.c.edi.wrapping_add(0x58))?;
            let at = s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4));
            s.c.edx = s.r32(at.wrapping_add(4))?;
            s.c.ecx = at;
            s.w32(s.c.ecx, s.c.edx)?;
            s.c.ecx = s.r32(s.c.edi.wrapping_add(0x5c))?;
            s.c.eax = s.inc(s.c.eax);
            s.cmp(s.c.eax, s.c.ecx);
            if !s.less() {
                break;
            }
        }
    }
    s.c.eax = s.r32(s.c.ebx)?;
    s.c.ecx = s.sp(0x14);
    s.push(s.c.ecx)?;
    s.c.ecx = s.c.ebx;
    s.virtual_call(s.c.eax, 0x28, 0x30_fa05)
}

fn fix_constraint(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(4))?;
    s.c.ecx = s.r32(s.c.esi)?;
    s.w32(s.c.ecx.wrapping_add(s.c.eax.wrapping_mul(4)), s.c.ebx)?;
    s.inc_word(s.c.esi.wrapping_add(4))?;
    s.c.esi = s.arg(0x10)?;
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x2c))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.eax = s.sp(0x14);
    s.push_all(&[s.c.eax, s.c.ebx])?;
    s.virtual_call(s.c.edx, 8, 0x30_fa54)
}

fn next_island_constraint(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.edi.wrapping_add(0x5c))?;
    s.c.ebp = s.inc(s.c.ebp);
    s.cmp(s.c.ebp, s.c.eax);
    if s.less() {
        return query_island_constraint(s);
    }
    fixed_array(s)
}

fn fixed_array(s: &mut Op) -> Step {
    s.push(0x10)?;
    s.c.ecx = s.sp(0x28);
    s.call(STACK_ARRAY, 0x30_fa76)
}

fn fixed_action(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.ebx.wrapping_add(0x94))?;
    s.c.ecx = s.r32(s.c.ecx.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.c.eax = s.sp(0x24);
    s.push(s.c.eax)?;
    s.virtual_call(s.c.edx, 0x18, 0x30_faa3)
}

/// An action whose entities are all fixed, or this one, goes to the fixed
/// island.
fn action_leaves(s: &mut Op) -> Step {
    s.c.esi = s.arg(0x28)?;
    s.c.ecx = s.zero();
    s.logic(s.c.esi);
    if !s.not_greater() {
        s.c.edx = s.arg(0x24)?;
        loop {
            s.c.eax = s.r32(s.c.edx.wrapping_add(s.c.ecx.wrapping_mul(4)))?;
            let fixed = s.r8(s.c.eax.wrapping_add(0x40))?;
            s.cmp8(fixed, 0);
            if fixed == 0 {
                s.cmp(s.c.eax, s.c.ebx);
                if !s.zf() {
                    return next_fixed_action(s);
                }
            }
            s.c.ecx = s.inc(s.c.ecx);
            s.cmp(s.c.ecx, s.c.esi);
            if !s.less() {
                break;
            }
        }
    }
    s.c.ecx = s.r32(s.c.ebx.wrapping_add(0x94))?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(s.c.ebp.wrapping_mul(4)))?;
    s.c.esi = s.arg(0x10)?;
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x2c))?;
    s.push(s.c.edx)?;
    s.call(ISLAND_ADD_ENTITY, 0x30_fad9)
}

fn next_fixed_action(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.ebx.wrapping_add(0x98))?;
    s.c.ebp = s.inc(s.c.ebp);
    s.cmp(s.c.ebp, s.c.eax);
    if s.less() {
        return fixed_action(s);
    }
    split(s)
}

fn split(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x10)?;
    s.push(s.c.ebx)?;
    s.c.eax = s.sp(0x4c);
    s.push(s.c.eax)?;
    s.call(SPLIT_CONSTRAINTS, 0x30_fb13)
}
