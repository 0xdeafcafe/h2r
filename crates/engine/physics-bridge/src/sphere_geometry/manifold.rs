//! What the three `processCollision` bodies share: a slot in the result's
//! contact array, and the contact manager's point behind it.

use super::frame::{Close, Reg};
use crate::shape_math::{M, R, Step};

/// `hkArrayUtil::_reserveMore`.
const GROW: u32 = 0x2d_91d0;

/// From `mov ecx, [ebp+14h]` at `pc`: the array in EDI, grown when full.
/// `None` when it has room, so the body runs on at `pc + 0x20`.
pub(super) fn reserve(m: &mut M, pc: u32) -> R<Option<Step>> {
    m.c.ecx = m.arg(pc, 0x14)?;
    m.c.edi = m.r32(pc + 0x3, m.c.ecx)?;
    m.c.edx = m.r32(pc + 0x5, m.c.edi.wrapping_add(8))?;
    m.c.eax = m.r32(pc + 0x8, m.c.edi.wrapping_add(4))?;
    m.c.edx = m.and(m.c.edx, 0x7fff_ffff);
    m.cmp(m.c.eax, m.c.edx);
    if !m.zero_flag() {
        return Ok(None);
    }
    m.push(pc + 0x15, 0x30)?;
    m.push(pc + 0x17, m.c.edi)?;
    Ok(Some(m.call(pc + 0x18, GROW, pc + 0x1d)))
}

/// After the manager's `addContactPoint` returned at `resume`: keep its id.
/// `agent` holds the agent; `scratch` the register loading the result.
pub(super) fn settle(m: &mut M, resume: u32, agent: Reg, scratch: Reg) -> R {
    let at = agent(m.c).wrapping_add(0xc);
    m.w16(resume, at, m.c.eax as u16)?;
    publish(m, resume, agent, scratch)
}

/// The same from the reload of the id, which an agent with a point enters:
/// store it in the new contact, or take the contact back.
pub(super) fn publish(m: &mut M, resume: u32, agent: Reg, scratch: Reg) -> R {
    let at = agent(m.c).wrapping_add(0xc);
    let id = m.r16(resume + 0x4, at)?;
    *agent(m.c) = *agent(m.c) & !0xffff | u32::from(id);
    m.cmp16(id, 0xffff);
    if m.zero_flag() {
        *scratch(m.c) = m.arg(resume + 0x15, 0x14)?;
        let from = *scratch(m.c);
        m.c.eax = m.r32(resume + 0x18, from)?;
        m.decrement(resume + 0x1a, m.c.eax.wrapping_add(4))
    } else {
        m.w16(resume + 0xf, m.c.esi.wrapping_add(0x20), id)
    }
}

impl M<'_> {
    /// `dec dword [at]`.
    pub(super) fn decrement(&mut self, pc: u32, at: u32) -> R {
        let value = self.r32(pc, at)?;
        let value = self.dec(value);
        self.w32(pc, at, value)
    }
}

/// `cDecrement` of a contact that misses: from `mov r, [ebp+14h]` at `pc`,
/// give the slot back and remove the manager's point. `close` ends the
/// body.
pub(super) fn release(m: &mut M, pc: u32, scratch: Reg, close: Close) -> Step {
    *scratch(m.c) = m.arg(pc, 0x14)?;
    m.fdrop(pc + 0x3)?;
    let from = *scratch(m.c);
    m.c.eax = m.r32(pc + 0x5, from)?;
    m.c.edx = m.r32(pc + 0x7, m.c.eax.wrapping_add(4))?;
    m.c.esi = m.stack(pc + 0xa, 0x18)?;
    m.c.edx = m.dec(m.c.edx);
    m.w32(pc + 0xf, m.c.eax.wrapping_add(4), m.c.edx)?;
    m.c.eax = m.or(0, 0);
    m.c.eax = u32::from(m.r16(pc + 0x14, m.c.esi.wrapping_add(0xc))?);
    m.cmp16(m.c.eax as u16, 0xffff);
    if m.zero_flag() {
        return close.run(m);
    }
    m.c.ecx = m.r32(pc + 0x1e, m.c.esi.wrapping_add(8))?;
    m.c.edx = m.r32(pc + 0x21, m.c.ecx)?;
    m.push(pc + 0x23, m.c.eax)?;
    let remove = m.r32(pc + 0x24, m.c.edx.wrapping_add(8))?;
    m.call(pc + 0x24, remove, pc + 0x27)
}
