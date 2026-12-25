//! Agent factories. Each takes its block from the thread memory at
//! `[0x480118]` through `vt[+0x10](bytes, class)`.

use super::frame::{drop_stack, link};
use crate::shape_math::{M, R, Step};

const MEMORY: u32 = 0x48_0118;
const AGENT_CLASS: u32 = 0x1a;
const WELDER_BASE: u32 = 0x2e_95d0;
/// Fill a sphere and triangle agent's contact cache.
const PREPARE_TRIANGLE: u32 = 0x30_8910;

/// Call the allocator for `bytes`, from the `mov ecx, [0x480118]` at `at`.
/// The pushes and the call follow `after_table` bytes later.
fn allocate(m: &mut M, at: u32, bytes: u32, after_table: Option<u32>) -> Step {
    m.c.ecx = m.r32(at, MEMORY)?;
    m.c.eax = m.r32(at + 6, m.c.ecx)?;
    let mut pc = at + 8;
    if let Some(saved) = after_table {
        m.push(pc, saved)?;
        pc += 1;
    }
    m.push(pc, AGENT_CLASS)?;
    m.push(pc + 2, bytes)?;
    let target = m.r32(pc + 4, m.c.eax.wrapping_add(0x10))?;
    m.call(pc + 4, target, pc + 7)
}

/// A sixteen-byte agent holding only its contact manager.
pub(super) struct Small {
    pub entry: u32,
    pub table: u32,
    /// Whether retail stores the table before the empty contact point.
    pub table_first: bool,
}

pub(super) fn small(m: &mut M, pc: u32, agent: &Small) -> Step {
    if pc == agent.entry {
        return allocate(m, pc, 0x10, None);
    }
    let at = agent.entry + 0xf;
    m.c.ecx = m.stack(at, 0x10)?;
    let object = m.c.eax;
    m.w16(at + 4, object.wrapping_add(4), 0x10)?;
    m.w32(at + 0xa, object.wrapping_add(8), m.c.ecx)?;
    let point = object.wrapping_add(0xc);
    if agent.table_first {
        m.w32(at + 0xd, object, agent.table)?;
        m.w16(at + 0x13, point, 0xffff)?;
    } else {
        m.w16(at + 0xd, point, 0xffff)?;
        m.w32(at + 0x13, object, agent.table)?;
    }
    m.ret(at + 0x19, 0)
}

/// Link the exception frame and allocate, saving `esi`.
fn begin_framed(m: &mut M, entry: u32, handler: u32, bytes: u32) -> Step {
    link(m, entry, handler)?;
    m.push(entry + 0x15, m.c.ecx)?;
    let esi = m.c.esi;
    allocate(m, entry + 0x16, bytes, Some(esi))
}

/// `esi = the block; word [esi + 4] = bytes; [esp + 4] = esi`.
fn keep_object(m: &mut M, at: u32, bytes: u16) -> R {
    m.c.esi = m.c.eax;
    m.w16(at + 2, m.c.esi.wrapping_add(4), bytes)?;
    m.w32(at + 8, m.sp(4), m.c.esi)
}

/// `eax = esi; pop esi; mov fs:[0], ecx; add esp, 16; ret`, from `at`.
fn finish_framed(m: &mut M, at: u32) -> Step {
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(at + 2)?;
    let next = at + 3;
    m.w32(next, m.c.fs_base, m.c.ecx)?;
    drop_stack(m, 0x10);
    m.ret(next + 0xa, 0)
}

/// A welder agent: the convex welder base with its own table.
pub(super) struct Welder {
    pub entry: u32,
    pub handler: u32,
    pub table: u32,
}

pub(super) fn welder(m: &mut M, pc: u32, agent: &Welder) -> Step {
    let entry = agent.entry;
    match pc - entry {
        0 => begin_framed(m, entry, agent.handler, 0x40),
        0x26 => {
            keep_object(m, pc, 0x40)?;
            m.c.ecx = m.stack(entry + 0x32, 0x24)?;
            m.push(entry + 0x36, m.c.ecx)?;
            m.c.ecx = m.c.esi;
            m.w32(entry + 0x39, m.sp(0x14), 0)?;
            m.call(entry + 0x41, WELDER_BASE, entry + 0x46)
        }
        _ => {
            m.c.ecx = m.stack(entry + 0x46, 8)?;
            m.w32(entry + 0x4a, m.c.esi, agent.table)?;
            finish_framed(m, entry + 0x50)
        }
    }
}

/// A sphere and triangle agent. The reversed pair reads the shapes the other
/// way round and then replaces the table.
pub(super) struct Triangle {
    pub entry: u32,
    pub body_slot: u32,
    pub reversed_table: Option<u32>,
}

const TRIANGLE_TABLE: u32 = 0x41_2d48;

pub(super) fn triangle(m: &mut M, pc: u32, agent: &Triangle) -> Step {
    let entry = agent.entry;
    match pc - entry {
        0 => begin_framed(m, entry, 0x37_4a33, 0x20),
        0x26 => {
            keep_object(m, pc, 0x20)?;
            prepare_triangle(m, entry, agent.body_slot)
        }
        _ => {
            m.c.ecx = m.stack(entry + 0x65, 0x10)?;
            drop_stack(m, 8);
            let mut at = entry + 0x6c;
            if let Some(table) = agent.reversed_table {
                m.w32(at, m.c.esi, table)?;
                at += 6;
            }
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(at + 2)?;
            m.w32(at + 3, m.c.fs_base, m.c.ecx)?;
            drop_stack(m, 0x10);
            m.ret(at + 0xd, 0)
        }
    }
}

fn prepare_triangle(m: &mut M, entry: u32, body_slot: u32) -> Step {
    m.c.ecx = m.stack(entry + 0x32, 0x24)?;
    m.w32(entry + 0x36, m.sp(0x10), 0)?;
    let object = m.c.esi;
    m.w32(entry + 0x3e, object.wrapping_add(8), m.c.ecx)?;
    m.c.eax = m.stack(entry + 0x41, body_slot)?;
    m.w32(entry + 0x45, object, TRIANGLE_TABLE)?;
    m.w16(entry + 0x4b, object.wrapping_add(0xc), 0xffff)?;
    m.c.ecx = m.r32(entry + 0x51, m.c.eax)?;
    m.c.edx = object.wrapping_add(0x10);
    m.push(entry + 0x56, m.c.edx)?;
    m.c.ecx = m.add(m.c.ecx, 0x10);
    m.push(entry + 0x5a, m.c.ecx)?;
    m.w8(entry + 0x5b, m.sp(0x18), 1)?;
    m.call(entry + 0x60, PREPARE_TRIANGLE, entry + 0x65)
}
