//! `0x3101c0`: the world constructor, `(config, version)`. It reports a
//! version other than 4F4Ch and carries on, then builds the broad phase, the
//! dispatcher, the solver parameters, the fixed island and the defaults the
//! config names.
//!
//! EBX holds zero throughout, ESI the world and EDI the config once the
//! version has been checked.

use x87::abi::{self as fp, arith_op};

use super::MEMORY;
use crate::shape_math::{M, R, Step};

const HANDLER: u32 = 0x37_569f;
const VTABLE: u32 = 0x41_39d8;
const VERSION: u32 = 0x4f4c;
/// The error handler global.
const ERRORS: u32 = 0x48_0178;
const EMPTY_CAPACITY: u32 = 0x8000_0000;

/// The empty arrays, three words each: two zeros and the capacity flag.
const ARRAYS: [(u32, u32); 19] = [
    (0x31_0204, 0x8),
    (0x31_020d, 0x14),
    (0x31_0216, 0x20),
    (0x31_021f, 0x3c),
    (0x31_0228, 0x48),
    (0x31_0231, 0x54),
    (0x31_023a, 0x60),
    (0x31_0243, 0x6c),
    (0x31_024c, 0x78),
    (0x31_0258, 0x84),
    (0x31_026a, 0x90),
    (0x31_027c, 0x9c),
    (0x31_028e, 0xa8),
    (0x31_02a0, 0xb4),
    (0x31_02b2, 0xf0),
    (0x31_02c4, 0xfc),
    (0x31_02d6, 0x108),
    (0x31_02e8, 0x114),
    (0x31_02fa, 0x120),
];

impl M<'_> {
    /// `fild dword [at]`.
    fn fild_word(&mut self, pc: u32, fop: u16, at: u32) -> R {
        let value = self.operand(pc, at)? as i32;
        let code = fp::ld_int(&mut self.c.x87, value.into());
        self.mark(pc, fop, Some(at), code)
    }
}

pub(super) fn world(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_01c0 => enter(m),
        0x31_0343 => report_text(m),
        0x31_0369 => chain(m, pc, 0x2d_8f60, 0x31_0370),
        0x31_0370 => chain(m, pc, 0x2d_8f10, 0x31_0377),
        0x31_0377 => chain(m, pc, 0x2d_8fb0, 0x31_037e),
        0x31_037e => chain(m, pc, 0x2d_8f10, 0x31_0385),
        0x31_0385 => report(m),
        0x31_03ac => {
            m.c.ecx = m.sp(0x20);
            m.w8(0x31_03b0, m.sp(0x2fc), 0x13)?;
            m.call(0x31_03b8, 0x2d_8e70, 0x31_03bd)
        }
        0x31_03bd => broad_phase(m),
        0x31_0433 => collision_input(m),
        0x31_0462 => agent_table(m),
        0x31_0479 => filter(m),
        0x31_049a => listener(m),
        0x31_04e4 => shape_collection(m),
        0x31_04fe => dispatcher_memory(m),
        0x31_051c => dispatcher(m),
        0x31_053f => release_collection(m),
        0x31_0561 => {
            m.c.esp = m.add(m.c.esp, 4);
            if m.test8(m.c.eax as u8) {
                m.c.edx = m.stack(0x31_0568, 0x18)?;
                m.w16(0x31_056c, m.c.edx.wrapping_add(6), 1)?;
                return input(m);
            }
            m.c.ecx = m.stack(0x31_0574, 0x18)?;
            m.c.eax = m.r32(0x31_0578, m.c.ecx)?;
            m.push(0x31_057a, 1)?;
            let target = m.r32(0x31_057c, m.c.eax)?;
            m.call(0x31_057c, target, 0x31_057e)
        }
        0x31_057e => input(m),
        0x31_058d => listeners(m),
        0x31_05ec => collision_record(m),
        0x31_062c => solver(m),
        0x31_06fb => island_memory(m),
        0x31_070d => fixed_island(m),
        0x31_0727 => island(m),
        0x31_0753 => cinfo_memory(m),
        0x31_0780 => fixed_body(m),
        0x31_079e => add_fixed(m),
        0x31_07b1 => release_cinfo(m),
        0x31_07dc => settings(m),
        0x31_088d => tolerances(m),
        _ => finish(m),
    }
}

fn enter(m: &mut M) -> Step {
    m.frame(0x31_01c0)?;
    m.push(0x31_01c6, u32::MAX)?;
    m.push(0x31_01c8, HANDLER)?;
    m.c.eax = m.r32(0x31_01cd, m.c.fs_base)?;
    m.push(0x31_01d3, m.c.eax)?;
    m.w32(0x31_01d4, m.c.fs_base, m.c.esp)?;
    m.c.esp = m.sub(m.c.esp, 0x2e8);
    m.push(0x31_01e1, m.c.ebx)?;
    m.push(0x31_01e2, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.push(0x31_01e5, m.c.edi)?;
    m.w32(0x31_01e6, m.sp(0x2c), m.c.esi)?;
    m.w16(0x31_01ea, m.c.esi.wrapping_add(6), 1)?;
    m.c.ebx = 0;
    m.test(0);
    let world = m.c.esi;
    m.w32(0x31_01f2, world, VTABLE)?;
    m.c.eax = EMPTY_CAPACITY;
    m.w32(0x31_01fd, m.sp(0x2fc), m.c.ebx)?;
    for (first, offset) in ARRAYS {
        // Displacements past 7Fh lengthen each store from three bytes to six.
        let step = if offset < 0x80 { 3 } else { 6 };
        m.w32(first, world.wrapping_add(offset), 0)?;
        m.w32(first + step, world.wrapping_add(offset + 4), 0)?;
        m.w32(first + 2 * step, world.wrapping_add(offset + 8), m.c.eax)?;
    }
    m.c.edi = m.arg(0x31_030c, 0xc)?;
    m.cmp(m.c.edi, VERSION);
    let matches = m.zero_flag();
    m.w8(0x31_0315, m.sp(0x2fc), 0x13)?;
    if matches {
        return broad_phase(m);
    }
    m.push(0x31_0323, m.c.ecx)?;
    m.c.eax = m.c.esp;
    m.w32(0x31_0326, m.sp(0x1c), m.c.esp)?;
    m.w8(0x31_032a, m.c.eax, 1)?;
    m.push(0x31_032d, 0x200)?;
    m.c.eax = m.sp(0xf8);
    m.push(0x31_0339, m.c.eax)?;
    m.c.ecx = m.sp(0x2c);
    m.call(0x31_033e, 0x2d_90e0, 0x31_0343)
}

/// Start the version message: push every part, then stream the first.
fn report_text(m: &mut M) -> Step {
    m.push(0x31_0343, 0x41_39d0)?;
    m.push(0x31_0348, m.c.edi)?;
    m.push(0x31_0349, 0x41_39b0)?;
    m.push(0x31_034e, VERSION)?;
    m.push(0x31_0353, 0x41_398c)?;
    m.c.ecx = m.sp(0x34);
    m.w8(0x31_035c, m.sp(0x310), 0x14)?;
    m.call(0x31_0364, 0x2d_8f10, 0x31_0369)
}

/// The next part of the message goes to the stream just returned.
fn chain(m: &mut M, pc: u32, target: u32, resume: u32) -> Step {
    m.c.ecx = m.c.eax;
    m.call(pc + 2, target, resume)
}

fn report(m: &mut M) -> Step {
    m.c.ecx = m.r32(0x31_0385, ERRORS)?;
    m.c.edx = m.r32(0x31_038b, m.c.ecx)?;
    m.push(0x31_038d, 0xa74)?;
    m.push(0x31_0392, 0x41_3978)?;
    m.c.eax = m.sp(0xf8);
    m.push(0x31_039e, m.c.eax)?;
    m.push(0x31_039f, 0x53c9_4b42)?;
    m.push(0x31_03a4, 0x41_1e68)?;
    let target = m.r32(0x31_03a9, m.c.edx.wrapping_add(8))?;
    m.call(0x31_03a9, target, 0x31_03ac)
}

/// Copy the config's first settings and create the broad phase.
fn broad_phase(m: &mut M) -> Step {
    let world = m.c.esi;
    m.c.edi = m.arg(0x31_03bd, 8)?;
    let config = m.c.edi;
    m.w32(0x31_03c0, world.wrapping_add(0x130), 1)?;
    m.w32(0x31_03ca, world.wrapping_add(0x134), 0x0fff_ffff)?;
    m.load_ps(0x31_03d4, 0, config)?;
    m.store_ps(0x31_03d7, 0, world.wrapping_add(0xe0))?;
    let low = m.r8(0x31_03de, config.wrapping_add(0x10))?;
    m.c.ecx = m.c.ecx & !0xff | u32::from(low);
    m.w8(0x31_03e1, world.wrapping_add(0x23c), low)?;
    let second = m.r8(0x31_03e7, config.wrapping_add(0x84))?;
    m.c.edx = m.c.edx & !0xff | u32::from(second);
    m.w8(0x31_03ed, world.wrapping_add(0x23d), second)?;
    m.c.eax = m.r32(0x31_03f3, config.wrapping_add(0x88))?;
    m.w32(0x31_03f9, world.wrapping_add(0x30), m.c.eax)?;
    m.c.ecx = m.r32(0x31_03fc, config.wrapping_add(0x8c))?;
    m.w32(0x31_0402, world.wrapping_add(0x34), m.c.ecx)?;
    m.load_ps(0x31_0405, 0, config.wrapping_add(0x20))?;
    m.c.eax = world.wrapping_add(0x210);
    m.store_ps(0x31_040f, 0, m.c.eax)?;
    m.load_ps(0x31_0412, 0, config.wrapping_add(0x30))?;
    m.c.ecx = world.wrapping_add(0x220);
    m.store_ps(0x31_041c, 0, m.c.ecx)?;
    m.c.edx = m.r32(0x31_041f, config.wrapping_add(0x40))?;
    m.w32(0x31_0422, world.wrapping_add(0x230), m.c.edx)?;
    m.c.edx = m.r32(0x31_0428, config.wrapping_add(0x40))?;
    m.push(0x31_042b, m.c.edx)?;
    m.push(0x31_042c, m.c.ecx)?;
    m.push(0x31_042d, m.c.eax)?;
    m.call(0x31_042e, 0x2e_4f70, 0x31_0433)
}

/// `ecx = allocator`, and its vtable in the register the site uses.
fn allocator(m: &mut M, pc: u32) -> R<u32> {
    m.c.ecx = m.r32(pc, MEMORY)?;
    m.r32(pc + 6, m.c.ecx)
}

/// `allocator->allocate(size, class)`, both already pushed.
fn allocate(m: &mut M, pc: u32, table: u32) -> Step {
    let target = m.r32(pc, table.wrapping_add(0x10))?;
    m.call(pc, target, pc + 3)
}

fn collision_input(m: &mut M) -> Step {
    let world = m.c.esi;
    m.w32(0x31_0433, world.wrapping_add(0xc4), m.c.eax)?;
    m.c.eax = m.r32(0x31_0439, m.c.edi.wrapping_add(0x14))?;
    m.w32(0x31_043c, world.wrapping_add(0x234), m.c.eax)?;
    m.c.edx = ((m.c.eax as i32) >> 31) as u32;
    m.c.eax = m.sub(m.c.eax, m.c.edx);
    m.c.eax = m.sar(m.c.eax, 1);
    m.c.esp = m.add(m.c.esp, 0xc);
    m.w32(0x31_044a, world.wrapping_add(0x238), m.c.eax)?;
    m.c.eax = allocator(m, 0x31_0450)?;
    m.push(0x31_0458, 0x22)?;
    m.push(0x31_045a, 0x104)?;
    allocate(m, 0x31_045f, m.c.eax)
}

fn agent_table(m: &mut M) -> Step {
    m.w32(0x31_0462, m.sp(0x18), m.c.eax)?;
    m.cmp(m.c.eax, m.c.ebx);
    let null = m.zero_flag();
    m.w8(0x31_0468, m.sp(0x2fc), 0x15)?;
    if null {
        m.c.eax = 0;
        m.test(0);
        return filter(m);
    }
    m.c.ecx = m.c.eax;
    m.call(0x31_0474, 0x37_2a40, 0x31_0479)
}

fn filter(m: &mut M) -> Step {
    m.w32(0x31_047d, m.c.esi.wrapping_add(0x138), m.c.eax)?;
    m.c.edx = allocator(m, 0x31_0483)?;
    m.push(0x31_048b, 0x1c)?;
    m.push(0x31_048d, 4)?;
    m.w8(0x31_048f, m.sp(0x304), 0x13)?;
    allocate(m, 0x31_0497, m.c.edx)
}

fn listener(m: &mut M) -> Step {
    let world = m.c.esi;
    m.cmp(m.c.eax, m.c.ebx);
    if m.zero_flag() {
        m.c.eax = 0;
        m.test(0);
    } else {
        m.w32(0x31_049e, m.c.eax, 0x41_3888)?;
    }
    m.c.ecx = m.r32(0x31_04a8, world.wrapping_add(0x138))?;
    m.w32(0x31_04ae, world.wrapping_add(0x13c), m.c.eax)?;
    m.w32(0x31_04b4, m.c.ecx.wrapping_add(0x28), m.c.eax)?;
    for (pc, offset) in [(0x31_04b7, 0x44), (0x31_04c6, 0x48)] {
        m.c.eax = m.r32(pc, world.wrapping_add(0x13c))?;
        m.c.ecx = m.r32(pc + 6, world.wrapping_add(0x138))?;
        m.w32(pc + 0xc, m.c.ecx.wrapping_add(offset), m.c.eax)?;
    }
    m.c.eax = allocator(m, 0x31_04d5)?;
    m.push(0x31_04dd, 0x1d)?;
    m.push(0x31_04df, 0xc)?;
    allocate(m, 0x31_04e1, m.c.eax)
}

fn shape_collection(m: &mut M) -> Step {
    m.w16(0x31_04e4, m.c.eax.wrapping_add(4), 0xc)?;
    m.w32(0x31_04ea, m.sp(0x18), m.c.eax)?;
    m.push(0x31_04ee, m.c.esi)?;
    m.c.ecx = m.c.eax;
    m.w8(0x31_04f1, m.sp(0x300), 0x16)?;
    m.call(0x31_04f9, 0x31_9080, 0x31_04fe)
}

fn dispatcher_memory(m: &mut M) -> Step {
    m.c.edx = allocator(m, 0x31_04fe)?;
    m.push(0x31_0506, 0x22)?;
    m.push(0x31_0508, 0x4da8)?;
    m.w32(0x31_050d, m.sp(0x20), m.c.eax)?;
    m.w8(0x31_0511, m.sp(0x304), 0x13)?;
    allocate(m, 0x31_0519, m.c.edx)
}

fn dispatcher(m: &mut M) -> Step {
    m.w16(0x31_051c, m.c.eax.wrapping_add(4), 0x4da8)?;
    m.w32(0x31_0522, m.sp(0x1c), m.c.eax)?;
    m.c.ecx = m.stack(0x31_0526, 0x18)?;
    m.push(0x31_052a, m.c.ecx)?;
    m.push(0x31_052b, 0x30_1a40)?;
    m.c.ecx = m.c.eax;
    m.w8(0x31_0532, m.sp(0x304), 0x17)?;
    m.call(0x31_053a, 0x2e_5fd0, 0x31_053f)
}

/// Drop the constructor's reference to the shape collection.
fn release_collection(m: &mut M) -> Step {
    m.w32(0x31_053f, m.c.esi.wrapping_add(0xc8), m.c.eax)?;
    m.c.eax = m.stack(0x31_0545, 0x18)?;
    let count = m.c.eax.wrapping_add(6);
    let old = m.r16(0x31_0549, count)?;
    let new = m.step16(old, false);
    m.w16(0x31_0549, count, new)?;
    let left = m.r16(0x31_054d, count)?;
    m.cmp16(left, m.c.ebx as u16);
    let unused = m.zero_flag();
    m.w8(0x31_0551, m.sp(0x2fc), 0x13)?;
    if !unused {
        return input(m);
    }
    m.push(0x31_055b, m.c.eax)?;
    m.call(0x31_055c, 0x27_9740, 0x31_0561)
}

/// The next allocation: the object holding the five listener interfaces.
fn input(m: &mut M) -> Step {
    m.c.edx = allocator(m, 0x31_057e)?;
    m.push(0x31_0586, 0x22)?;
    m.push(0x31_0588, 0x18)?;
    allocate(m, 0x31_058a, m.c.edx)
}

fn listeners(m: &mut M) -> Step {
    let object = m.c.eax;
    m.w16(0x31_058d, object.wrapping_add(4), 0x18)?;
    m.w16(0x31_0593, object.wrapping_add(6), 1)?;
    for (pc, offset, vtable) in [
        (0x31_0599, 0x8, 0x41_2588),
        (0x31_05a0, 0xc, 0x45_5570),
        (0x31_05a7, 0x10, 0x45_5590),
        (0x31_05ae, 0x14, 0x41_2588),
        (0x31_05b5, 0x0, 0x41_38dc),
        (0x31_05bb, 0x8, 0x41_38c8),
        (0x31_05c2, 0xc, 0x41_38d4),
        (0x31_05c9, 0x10, 0x41_38cc),
        (0x31_05d0, 0x14, 0x41_38c8),
    ] {
        m.w32(pc, object.wrapping_add(offset), vtable)?;
    }
    m.w32(0x31_05d7, m.c.esi.wrapping_add(0xd0), object)?;
    m.c.eax = allocator(m, 0x31_05dd)?;
    m.push(0x31_05e5, 0x1a)?;
    m.push(0x31_05e7, 0x10)?;
    allocate(m, 0x31_05e9, m.c.eax)
}

fn collision_record(m: &mut M) -> Step {
    let world = m.c.esi;
    m.cmp(m.c.eax, m.c.ebx);
    if m.zero_flag() {
        m.c.eax = 0;
        m.test(0);
    } else {
        m.c.ecx = 0;
        m.test(0);
        m.c.edx = m.c.eax;
        for (pc, offset) in [
            (0x31_05f4, 0),
            (0x31_05f6, 4),
            (0x31_05f9, 8),
            (0x31_05fc, 0xc),
        ] {
            m.w32(pc, m.c.edx.wrapping_add(offset), m.c.ecx)?;
        }
    }
    m.c.ecx = m.r32(0x31_0603, world.wrapping_add(0xc8))?;
    m.w32(0x31_0609, world.wrapping_add(0xcc), m.c.eax)?;
    m.w32(0x31_060f, m.c.eax, m.c.ecx)?;
    m.c.edx = m.r32(0x31_0611, world.wrapping_add(0xcc))?;
    m.c.eax = m.r32(0x31_0617, m.c.edi.wrapping_add(0x60))?;
    m.w32(0x31_061a, m.c.edx.wrapping_add(8), m.c.eax)?;
    m.c.edx = allocator(m, 0x31_061d)?;
    m.push(0x31_0625, 0x1a)?;
    m.push(0x31_0627, 0x20)?;
    allocate(m, 0x31_0629, m.c.edx)
}

/// `edx = world->collisionInput; eax = edx->solver`.
fn solver_info(m: &mut M, pc: u32) -> R {
    m.c.edx = m.r32(pc, m.c.esi.wrapping_add(0xcc))?;
    m.c.eax = m.r32(pc + 6, m.c.edx.wrapping_add(0xc))?;
    Ok(())
}

fn solver(m: &mut M) -> Step {
    let (world, config) = (m.c.esi, m.c.edi);
    m.cmp(m.c.eax, m.c.ebx);
    if m.zero_flag() {
        m.c.eax = 0;
        m.test(0);
    } else {
        let at = m.c.eax;
        m.c.ecx = 0.1f32.to_bits();
        m.w8(0x31_0635, at, 1)?;
        m.w32(0x31_0638, at.wrapping_add(4), m.c.ecx)?;
        m.w32(0x31_063b, at.wrapping_add(8), m.c.ecx)?;
        m.w32(0x31_063e, at.wrapping_add(0xc), m.c.ebx)?;
        m.w8(0x31_0641, at.wrapping_add(0x14), 1)?;
        m.w32(0x31_0645, at.wrapping_add(0x18), 0.01f32.to_bits())?;
        m.w32(0x31_064c, at.wrapping_add(0x1c), 0x14)?;
    }
    m.c.ecx = m.r32(0x31_0657, world.wrapping_add(0xcc))?;
    m.w32(0x31_065d, m.c.ecx.wrapping_add(0xc), m.c.eax)?;
    for (pc, from, to) in [
        (0x31_0660, 0x68, 4),
        (0x31_066f, 0x6c, 8),
        (0x31_067e, 0x70, 0xc),
        (0x31_068d, 0x74, 0x10),
    ] {
        solver_info(m, pc)?;
        m.c.ecx = m.r32(pc + 9, config.wrapping_add(from))?;
        m.w32(pc + 0xc, m.c.eax.wrapping_add(to), m.c.ecx)?;
    }
    for (pc, from, to) in [(0x31_069c, 0x64, 0), (0x31_06aa, 0x78, 0x14)] {
        solver_info(m, pc)?;
        let value = m.r8(pc + 9, config.wrapping_add(from))?;
        m.c.ecx = m.c.ecx & !0xff | u32::from(value);
        // A store at offset zero has no displacement byte.
        let store = pc + 0xc;
        m.w8(store, m.c.eax.wrapping_add(to), value)?;
    }
    solver_info(m, 0x31_06b9)?;
    m.c.ecx = m.r32(0x31_06c2, config.wrapping_add(0x7c))?;
    m.w32(0x31_06c5, m.c.eax.wrapping_add(0x18), m.c.ecx)?;
    solver_info(m, 0x31_06c8)?;
    m.c.ecx = m.r32(0x31_06d1, config.wrapping_add(0x80))?;
    m.w32(0x31_06d7, m.c.eax.wrapping_add(0x1c), m.c.ecx)?;

    m.c.eax = m.r32(0x31_06da, world.wrapping_add(0xd0))?;
    m.cmp(m.c.eax, m.c.ebx);
    if m.zero_flag() {
        m.c.eax = 0;
        m.test(0);
    } else {
        m.c.eax = m.add(m.c.eax, 0xc);
    }
    m.c.edx = m.r32(0x31_06eb, world.wrapping_add(0xcc))?;
    m.c.ecx = world;
    m.w32(0x31_06f3, m.c.edx.wrapping_add(4), m.c.eax)?;
    m.call(0x31_06f6, 0x30_c770, 0x31_06fb)
}

fn island_memory(m: &mut M) -> Step {
    m.c.eax = allocator(m, 0x31_06fb)?;
    m.push(0x31_0703, 0x2d)?;
    m.push(0x31_0705, 0xb0)?;
    allocate(m, 0x31_070a, m.c.eax)
}

fn fixed_island(m: &mut M) -> Step {
    m.w16(0x31_070d, m.c.eax.wrapping_add(4), 0xb0)?;
    m.w32(0x31_0713, m.sp(0x1c), m.c.eax)?;
    m.push(0x31_0717, m.c.esi)?;
    m.c.ecx = m.c.eax;
    m.w8(0x31_071a, m.sp(0x300), 0x18)?;
    m.call(0x31_0722, 0x31_71a0, 0x31_0727)
}

fn island(m: &mut M) -> Step {
    let slot = m.c.esi.wrapping_add(0x2c);
    m.w32(0x31_0727, slot, m.c.eax)?;
    m.w32(0x31_072a, m.c.eax.wrapping_add(0x24), u32::MAX)?;
    m.c.eax = m.r32(0x31_0731, slot)?;
    m.c.eax = m.add(m.c.eax, 0x29);
    m.w8(0x31_0737, m.c.eax, m.c.ebx as u8)?;
    m.c.eax = m.r32(0x31_0739, slot)?;
    m.c.eax = m.add(m.c.eax, 0x30);
    m.c.ecx = m.sp(0x30);
    m.w8(0x31_0743, m.sp(0x2fc), 0x13)?;
    m.w8(0x31_074b, m.c.eax, 1)?;
    m.call(0x31_074e, 0x31_1340, 0x31_0753)
}

fn cinfo_memory(m: &mut M) -> Step {
    m.c.ecx = m.r32(0x31_0753, MEMORY)?;
    m.push(0x31_0759, 0x28)?;
    m.w8(0x31_075b, m.sp(0xe8), 7)?;
    m.w32(0x31_0763, m.sp(0xd4), 0)?;
    m.c.edx = m.r32(0x31_076e, m.c.ecx)?;
    m.push(0x31_0770, 0xa0)?;
    m.w8(0x31_0775, m.sp(0x304), 0x19)?;
    allocate(m, 0x31_077d, m.c.edx)
}

fn fixed_body(m: &mut M) -> Step {
    m.w16(0x31_0780, m.c.eax.wrapping_add(4), 0xa0)?;
    m.w32(0x31_0786, m.sp(0x1c), m.c.eax)?;
    m.c.ecx = m.sp(0x30);
    m.push(0x31_078e, m.c.ecx)?;
    m.c.ecx = m.c.eax;
    m.w8(0x31_0791, m.sp(0x300), 0x1a)?;
    m.call(0x31_0799, 0x31_1ba0, 0x31_079e)
}

fn add_fixed(m: &mut M) -> Step {
    m.push(0x31_079e, m.c.eax)?;
    m.c.ecx = m.c.esi;
    m.w8(0x31_07a1, m.sp(0x300), 0x19)?;
    m.w32(0x31_07a9, m.c.esi.wrapping_add(0x38), m.c.eax)?;
    m.call(0x31_07ac, 0x30_f2d0, 0x31_07b1)
}

/// Free the construction record's array unless it does not own it.
fn release_cinfo(m: &mut M) -> Step {
    m.c.eax = m.stack(0x31_07b1, 0x44)?;
    m.test(m.c.eax);
    let borrowed = m.sign_flag();
    m.w8(0x31_07b7, m.sp(0x2fc), 0x13)?;
    if borrowed {
        return settings(m);
    }
    m.c.edx = allocator(m, 0x31_07c1)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(0x31_07ce, 0x12)?;
    m.c.eax = m.shl(m.c.eax, 3);
    m.push(0x31_07d3, m.c.eax)?;
    m.c.eax = m.stack(0x31_07d4, 0x44)?;
    m.push(0x31_07d8, m.c.eax)?;
    let target = m.r32(0x31_07d9, m.c.edx.wrapping_add(0x14))?;
    m.call(0x31_07d9, target, 0x31_07dc)
}

/// The deactivation reference, the step settings and the optional sweep.
fn settings(m: &mut M) -> Step {
    let (world, config) = (m.c.esi, m.c.edi);
    m.c.edx = m.r32(0x31_07dc, world.wrapping_add(0xcc))?;
    m.c.eax = m.r32(0x31_07e2, m.c.edx)?;
    m.c.ecx = world.wrapping_add(0x140);
    m.w32(0x31_07ea, m.c.ecx, m.c.eax)?;
    for (pc, offset) in [(0x31_07ec, 4), (0x31_07f2, 8)] {
        m.c.eax = m.r32(pc, m.c.edx.wrapping_add(offset))?;
        m.w32(pc + 3, m.c.ecx.wrapping_add(offset), m.c.eax)?;
    }
    m.c.edx = m.r32(0x31_07f8, m.c.edx.wrapping_add(0xc))?;
    m.w32(0x31_07fb, m.c.ecx.wrapping_add(0xc), m.c.edx)?;
    m.w32(0x31_07fe, world.wrapping_add(0x160), 1.0f32.to_bits())?;
    m.c.eax = m.r32(0x31_0808, config.wrapping_add(0x44))?;
    m.w32(0x31_080b, world.wrapping_add(0x164), m.c.eax)?;
    m.c.ecx = m.r32(0x31_0811, config.wrapping_add(0x48))?;
    m.w32(0x31_0814, world.wrapping_add(0x168), m.c.ecx)?;
    m.fld(0x31_081a, 0x147, config.wrapping_add(0x44))?;
    m.farith(0x31_081d, 0x00d, arith_op::MUL, 0x45_dbbc)?;
    m.fst(0x31_0823, 0x19e, world.wrapping_add(0x16c), true)?;
    m.c.edx = m.r32(0x31_0829, config.wrapping_add(0x4c))?;
    m.w32(0x31_082c, world.wrapping_add(0x17c), m.c.edx)?;
    m.fild_word(0x31_0832, 0x347, config.wrapping_add(0x4c))?;
    m.w32(0x31_0835, world.wrapping_add(0x178), 0x3f7d_70a4)?;
    m.farith(0x31_083f, 0x03d, arith_op::DIVR, 0x45_dbc0)?;
    m.fst(0x31_0845, 0x19e, world.wrapping_add(0x180), true)?;
    m.c.eax = m.r32(0x31_084b, world.wrapping_add(0x180))?;
    m.w32(0x31_0851, world.wrapping_add(0x1ac), m.c.eax)?;
    m.c.ecx = m.r32(0x31_0857, world.wrapping_add(0x178))?;
    m.w32(0x31_085d, world.wrapping_add(0x1a8), m.c.ecx)?;
    m.w32(0x31_0863, world.wrapping_add(0x150), m.c.ebx)?;
    m.w32(0x31_0869, world.wrapping_add(0x254), m.c.ebx)?;
    m.w8(0x31_086f, world.wrapping_add(0x23e), m.c.ebx as u8)?;
    m.w8(0x31_0875, world.wrapping_add(0x240), m.c.ebx as u8)?;
    let sweep = m.r8(0x31_087b, config.wrapping_add(0x50))?;
    m.cmp8(sweep, m.c.ebx as u8);
    if m.zero_flag() {
        return tolerances(m);
    }
    m.c.edx = 0;
    m.test(0);
    let mode = m.r8(0x31_0882, config.wrapping_add(0x51))?;
    m.c.edx = mode.into();
    m.c.ecx = world;
    m.push(0x31_0887, m.c.edx)?;
    m.call(0x31_0888, 0x30_cb70, 0x31_088d)
}

fn tolerances(m: &mut M) -> Step {
    let (world, config) = (m.c.esi, m.c.edi);
    m.fld(0x31_088d, 0x147, config.wrapping_add(0x54))?;
    m.push(0x31_0890, 4)?;
    m.fst(0x31_0892, 0x196, world.wrapping_add(0x244), false)?;
    m.push(0x31_0898, 8)?;
    m.farith(0x31_089a, 0x04f, arith_op::MUL, config.wrapping_add(0x58))?;
    m.fst(0x31_089d, 0x19e, world.wrapping_add(0x248), true)?;
    m.c.eax = m.r32(0x31_08a3, config.wrapping_add(0x5c))?;
    m.w32(0x31_08a6, world.wrapping_add(0x24c), m.c.eax)?;
    m.c.edx = allocator(m, 0x31_08ac)?;
    allocate(m, 0x31_08b4, m.c.edx)
}

fn finish(m: &mut M) -> Step {
    let world = m.c.esi;
    m.c.ecx = m.stack(0x31_08b7, 0x2f4)?;
    m.w16(0x31_08be, m.c.eax.wrapping_add(4), 8)?;
    m.w16(0x31_08c4, m.c.eax.wrapping_add(6), 1)?;
    m.w32(0x31_08ca, m.c.eax, 0x41_38c0)?;
    m.w8(0x31_08d0, world.wrapping_add(0x12c), m.c.ebx as u8)?;
    m.w32(0x31_08d6, world.wrapping_add(0x250), m.c.eax)?;
    m.w32(0x31_08dc, world.wrapping_add(0xc0), m.c.ebx)?;
    m.w8(0x31_08e2, world.wrapping_add(0x12d), m.c.ebx as u8)?;
    m.c.edi = m.pop(0x31_08e8)?;
    m.c.eax = m.c.esi;
    m.c.esi = m.pop(0x31_08eb)?;
    m.w32(0x31_08ec, m.c.fs_base, m.c.ecx)?;
    m.c.ebx = m.pop(0x31_08f3)?;
    m.c.esp = m.c.ebp;
    m.c.ebp = m.pop(0x31_08f6)?;
    m.ret(0x31_08f7, 8)
}
