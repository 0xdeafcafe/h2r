//! Birth of one emitter particle. Only the allocator chooses a slot. The
//! particle is linked and gets its five local RNG draws before the shape
//! initializer sees it. The port places the particle, creates attachments
//! and dispatches the birth event on the same guest frame.
use super::Port;
use crate::function_eval::constant::ONE;
use guest_layout::points::{self, Loc, Point, Sig};
use crate::sim_native::Result;
use crate::sim_objects::{alu, sse::{self, Ss}};
use crate::sim_physics::{ARITH, arithmetic, byte, logic, pop, push, status, spatial::{finish_fpu, fp_error, load_fpu}};
use runtime::{CpuAbi, Guest, GuestFault};
use x87::abi::arith_op;

pub const GUEST_CALLS: &[u32] = &[
    0x16b840, 0x173ba0, 0x1751d0, 0x249170, 0x143070, 0x1697c0,
    0x137bd0, 0x173fd0, 0x175070, 0x2ba3e0, 0x246e60,
    // The prt3 and PRTM vtables supply the virtual methods.
    0x224240, 0x224250, 0x224260, 0x224d30, 0x224d40, 0x2243a0,
];

const BIRTH: Point = Point::new("PARTICLE_BIRTH", 0x247950, Sig::Fn {
    args: &[("properties", Loc::Eax), ("emitter", Loc::Ecx), ("system", Loc::Stack(0))],
    ret: None, pop: 24,
}, "docs/rewrites/sim-rewrite.md");
const AFTER_ALLOCATE: u32 = 0x2479a5;
const AFTER_SYSTEM_DEF: u32 = 0x2479c9;
const AFTER_PROPERTIES: u32 = 0x247b74;
const AFTER_SHAPE: u32 = 0x247b8d;
const AFTER_POSITION_TRANSFORM: u32 = 0x247c8f;
const AFTER_VELOCITY_TRANSFORM: u32 = 0x247cb8;
const AFTER_SURFACE_QUERY: u32 = 0x247d30;
const AFTER_TAG_LOOKUP: u32 = 0x247e32;
const AFTER_ATTACHMENT_COUNT: u32 = 0x247e4b;
const AFTER_ATTACHMENT_LOOKUP: u32 = 0x247e7a;
const AFTER_ATTACHMENT_ALLOCATE: u32 = 0x247e81;
const AFTER_ATTACHMENT_TAG: u32 = 0x247ebe;
const AFTER_ATTACHMENT_INIT: u32 = 0x247ef4;
const AFTER_ATTACHMENT_NEXT: u32 = 0x247f4e;
const AFTER_EVENT_QUERY: u32 = 0x247f61;
const AFTER_EVENT_POSITION: u32 = 0x247f86;
const AFTER_EVENT_SYSTEM: u32 = 0x247f92;
const AFTER_EVENT_INDEX: u32 = 0x247f9c;
const AFTER_EVENT_HANDLE: u32 = 0x247fa5;
const AFTER_EVENT: u32 = 0x247fb7;
const PARTICLES: u32 = 0x51ec84;
const EFFECTS: u32 = 0x4ea93c;
const PROPERTY_BITS: u32 = 0xf80f;
const RNG_UNIT_SCALE: u32 = 0x45dc50;
const RNG_SHORT_SCALE: u32 = 0x45dca4;
const SITES: &[u32] = &[
    AFTER_ALLOCATE, AFTER_SYSTEM_DEF, AFTER_PROPERTIES, AFTER_SHAPE,
    AFTER_POSITION_TRANSFORM, AFTER_VELOCITY_TRANSFORM, AFTER_SURFACE_QUERY,
    AFTER_TAG_LOOKUP, AFTER_ATTACHMENT_COUNT, AFTER_ATTACHMENT_LOOKUP,
    AFTER_ATTACHMENT_ALLOCATE, AFTER_ATTACHMENT_TAG, AFTER_ATTACHMENT_INIT,
    AFTER_ATTACHMENT_NEXT, AFTER_EVENT_QUERY, AFTER_EVENT_POSITION,
    AFTER_EVENT_SYSTEM, AFTER_EVENT_INDEX, AFTER_EVENT_HANDLE, AFTER_EVENT,
];

pub(super) const PORTS: &[Port] = &[Port {
    point: &BIRTH, sites: SITES, supported: |c, _, _| crate::sim_native::supported(c), run: birth,
}];

fn leave(c: &mut CpuAbi, g: &Guest) -> Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 0xb0, false);
    g.ret(c, 24)
}

fn allocate(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.esp = c.esp.wrapping_sub(0xb0);
    for saved in [c.ebx, c.ebp, c.esi, c.edi] { push(c, g, saved)?; }
    c.edi = g.u32(c.esp.wrapping_add(0xc4))?;
    c.esi = c.eax;
    c.eax = g.u32(c.edi.wrapping_add(0x18))?;
    c.ebx = c.ecx;
    g.set_u32(c.esp.wrapping_add(0x14), c.eax)?;
    arithmetic(c, c.eax, u32::MAX, true);
    if c.eax != u32::MAX {
        c.ecx = g.u32(EFFECTS)?;
        c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = c.edx.wrapping_add((c.eax & 0xffff) * 0x190);
        let suspended = (g.u8(c.eax.wrapping_add(2))? >> 3) & 1;
        c.edx = (c.edx & !0xff) | u32::from(suspended);
        logic(c, u32::from(suspended), 0x80);
        g.set_u8(c.esp.wrapping_add(0x1b), suspended)?;
        if suspended != 0 { return leave(c, g); }
    }
    c.edx = g.u32(PARTICLES)?;
    g.call(c, 0x16b840, AFTER_ALLOCATE)
}

/// Draw from the local effects stream in program order. Writing each step
/// keeps the seed visible even when another operand aliases the record.
fn draw(g: &mut Guest, seed: u32) -> std::result::Result<u32, GuestFault> {
    let word = g.u32(seed)?.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    g.set_u32(seed, word)?;
    Ok(word >> 16)
}

fn initialize(c: &mut CpuAbi, g: &mut Guest) -> Result {
    let sp = c.esp;
    let particle = c.ebp;
    let emitter = c.ebx;
    let properties = c.esi;
    let handle = g.u32(sp.wrapping_add(0x20))?;
    g.set_u32(sp.wrapping_add(0x1c), c.eax)?;
    g.set_u32(particle.wrapping_add(4), g.u32(emitter.wrapping_add(4))?)?;
    g.set_u32(emitter.wrapping_add(4), handle)?;
    let seed = g.u32(points::RANDOM_SEEDS.base)?.wrapping_add(4);

    let flags = particle.wrapping_add(2);
    g.set_u16(flags, (g.u16(flags)? & 0xe000) | 4)?;
    let variant = ((draw(g, seed)? * 5) >> 16) as u16;
    let preserved = g.u16(flags)? & 0x1fff;
    g.set_u32(particle.wrapping_add(8), 0)?;
    g.set_u16(flags, preserved | (variant << 13))?;

    let scratch = sp.wrapping_add(0x10);
    let mut x = load_fpu(c);
    for offset in [0x14, 0x16, 0x18, 0x1a] {
        let sample = draw(g, seed)?;
        g.set_u32(scratch, sample)?;
        x.fild(sample as i32).map_err(fp_error)?;
        x.arith_m(arith_op::MUL, g.u32(RNG_UNIT_SCALE)?).map_err(fp_error)?;
        x.arith_m(arith_op::MUL, g.u32(RNG_SHORT_SCALE)?).map_err(fp_error)?;
        let scaled = x.fstp_m32().map_err(fp_error)?;
        g.set_u32(scratch, scaled)?;
        let short = sse::cvttss2si(c, scaled);
        g.set_u16(particle.wrapping_add(offset), short as u16)?;
    }
    // Final x87 store's provenance is part of the checkpointed CPU state.
    finish_fpu(c, g, x, 0x247b28, scratch)?;
    let age = g.u32(c.edi.wrapping_add(4))?;
    sse::load(c, 0, age);
    g.set_u32(particle.wrapping_add(0x10), age)?;

    let current = properties.wrapping_add(0x50);
    let valid = properties.wrapping_add(0x44);
    if particle != g.u32(current)? {
        let retained = g.u32(valid)? & !PROPERTY_BITS;
        g.set_u32(current, particle)?;
        g.set_u32(valid, retained)?;
    }
    let current = g.u32(current)?;
    c.ecx = g.u32(properties.wrapping_add(0x4c))?;
    c.edx = g.u32(properties.wrapping_add(0x48))?;
    push(c, g, properties)?;
    push(c, g, current)?;
    c.eax = !g.u32(valid)? & PROPERTY_BITS;
    for arg in [c.ecx, c.edx, c.eax] { push(c, g, arg)?; }
    logic(c, c.eax, 1 << 31);
    g.call(c, 0x173ba0, AFTER_PROPERTIES)
}

fn birth(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result {
    match pc {
        pc if pc == BIRTH.base => allocate(c, g),
        AFTER_ALLOCATE => {
            g.set_u32(c.esp.wrapping_add(0x20), c.eax)?;
            if c.eax == u32::MAX { return leave(c, g); }
            c.ebp = (c.eax & 0xffff) << 6;
            c.eax = g.u32(c.edx.wrapping_add(0x44))?;
            c.ecx = c.edi;
            c.ebp = arithmetic(c, c.ebp, c.eax, false);
            g.call(c, 0x1751d0, AFTER_SYSTEM_DEF)
        }
        AFTER_SYSTEM_DEF => initialize(c, g),
        AFTER_PROPERTIES => {
            let at = c.esi.wrapping_add(0x44);
            let ready = g.u32(at)? | PROPERTY_BITS;
            g.set_u32(at, ready)?;
            logic(c, ready, 1 << 31);
            c.ecx = g.u32(c.esp.wrapping_add(0xc8))?;
            for arg in [c.edi, c.ecx] { push(c, g, arg)?; }
            c.edi = c.ebp;
            c.eax = c.esi;
            g.call(c, 0x249170, AFTER_SHAPE)
        }
        AFTER_SHAPE => place(c, g),
        AFTER_POSITION_TRANSFORM => transform_velocity(c, g),
        AFTER_VELOCITY_TRANSFORM => surface_query(c, g),
        AFTER_SURFACE_QUERY => surface_result(c, g),
        AFTER_TAG_LOOKUP => attachment_count(c, g),
        AFTER_ATTACHMENT_COUNT => {
            logic(c, c.eax, 1 << 31);
            if (c.eax as i32) <= 0 {
                event_query(c, g)
            } else {
                attachment_lookup(c, g)
            }
        }
        AFTER_ATTACHMENT_LOOKUP => {
            c.edi = c.eax;
            g.call(c, 0x173fd0, AFTER_ATTACHMENT_ALLOCATE)
        }
        AFTER_ATTACHMENT_ALLOCATE => attachment_tag(c, g),
        AFTER_ATTACHMENT_TAG => attachment_init(c, g),
        AFTER_ATTACHMENT_INIT => attachment_finish(c, g),
        AFTER_ATTACHMENT_NEXT => {
            arithmetic(c, c.ebx, c.eax, true);
            c.esi = g.u32(c.esp.wrapping_add(0x10))?;
            if (c.ebx as i32) < (c.eax as i32) {
                c.edi = g.u32(c.esp.wrapping_add(0x1c))?;
                attachment_lookup(c, g)
            } else {
                event_query(c, g)
            }
        }
        AFTER_EVENT_QUERY => event_position(c, g),
        AFTER_EVENT_POSITION => {
            c.ecx = g.u32(c.esp.wrapping_add(0xc4))?;
            g.call(c, 0x1751d0, AFTER_EVENT_SYSTEM)
        }
        AFTER_EVENT_SYSTEM => {
            c.edx = g.u32(c.esi)?;
            c.edi = g.u32(c.eax.wrapping_add(4))?;
            c.ecx = c.esi;
            g.call(c, g.u32(c.edx.wrapping_add(0x14))?, AFTER_EVENT_INDEX)
        }
        AFTER_EVENT_INDEX => {
            c.ebx = c.eax;
            c.eax = g.u32(c.esi)?;
            c.ecx = c.esi;
            g.call(c, g.u32(c.eax.wrapping_add(0x10))?, AFTER_EVENT_HANDLE)
        }
        AFTER_EVENT_HANDLE => {
            push(c, g, c.edi)?;
            c.edx = c.eax;
            push(c, g, c.ebp)?;
            c.ecx = c.esp.wrapping_add(0xa0);
            c.eax = c.ebx;
            g.call(c, 0x246e60, AFTER_EVENT)
        }
        AFTER_EVENT => leave(c, g),
        _ => unreachable!("particle birth continuation at {pc:#x}"),
    }
}

/// Scale the initialized particle and place it in its simulation space.
fn place(c: &mut CpuAbi, g: &mut Guest) -> Result {
    let frame = c.esp;
    let particle = c.ebp;
    sse::load(c, 0, g.u32(frame.wrapping_add(0xd8))?);
    sse::load(c, 1, g.u32(frame.wrapping_add(0xd0))?);
    sse::load(c, 5, g.u32(frame.wrapping_add(0xd4))?);
    c.edi = g.u32(frame.wrapping_add(0x1c))?;
    sse::movaps(c, 2, 0);
    sse::ss(c, Ss::Mul, 2, g.u32(particle.wrapping_add(0x1c))?);
    sse::movaps(c, 3, 0);
    sse::ss(c, Ss::Mul, 0, g.u32(particle.wrapping_add(0x24))?);
    sse::ss(c, Ss::Mul, 3, g.u32(particle.wrapping_add(0x20))?);
    sse::movaps(c, 4, 0);
    c.esi = particle.wrapping_add(0x1c);
    sse::movaps(c, 0, 1);
    sse::ss_reg(c, Ss::Mul, 0, 5);
    sse::ss(c, Ss::Mul, 0, g.u32(particle.wrapping_add(0xc))?);
    let age = sse::ss(c, Ss::Add, 0, g.u32(particle.wrapping_add(8))?);
    store_position(c, g)?;
    g.set_u32(particle.wrapping_add(8), age)?;

    let space = g.u16(c.edi.wrapping_add(0xc))?;
    c.eax = (c.eax & 0xffff_0000) | u32::from(space);
    alu::test16(c, c.eax);
    if space != 0 {
        // Emitter-relative particles advance their position by velocity.
        sse::load(c, 0, g.u32(ONE)?);
        sse::ss_reg(c, Ss::Sub, 0, 1);
        sse::load(c, 1, g.u32(particle.wrapping_add(0x28))?);
        sse::ss_reg(c, Ss::Mul, 0, 5);
        for axis in 0..3 {
            if axis != 0 {
                sse::load(c, 1, g.u32(particle.wrapping_add(0x28 + 4 * axis))?);
            }
            sse::ss_reg(c, Ss::Mul, 1, 0);
            let position = sse::ss_reg(c, Ss::Add, 1, 2 + axis as usize);
            g.set_u32(c.esi.wrapping_add(4 * axis), position)?;
        }
        return attach(c, g);
    }

    // A world-space particle can inherit the spawning effect's velocity.
    let effect = g.u32(frame.wrapping_add(0x14))?;
    arithmetic(c, effect, u32::MAX, true);
    let source = if effect == u32::MAX {
        c.edx = g.u32(0x4687a4)?;
        c.edx
    } else {
        c.edx = g.u32(frame.wrapping_add(0xc4))?;
        c.eax = g.u32(c.edx.wrapping_add(0x18))?;
        c.ecx = g.u32(EFFECTS)?;
        c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = (c.eax & 0xffff).wrapping_mul(0x190).wrapping_add(c.edx);
        c.eax = arithmetic(c, c.eax, 0x30, false);
        c.eax
    };
    g.set_u32(frame.wrapping_add(0x14), source)?;

    // Interpolate the emitter's two positions before rotating the offset.
    let emitter = c.ebx;
    sse::load(c, 5, g.u32(ONE)?);
    sse::load(c, 2, g.u32(emitter.wrapping_add(0x34))?);
    sse::load(c, 3, g.u32(emitter.wrapping_add(0x40))?);
    sse::load(c, 4, g.u32(emitter.wrapping_add(0x38))?);
    sse::movaps(c, 0, 5);
    sse::ss_reg(c, Ss::Sub, 0, 1);
    sse::ss_reg(c, Ss::Mul, 3, 0);
    sse::ss_reg(c, Ss::Mul, 2, 1);
    sse::ss_reg(c, Ss::Add, 2, 3);
    sse::load(c, 3, g.u32(emitter.wrapping_add(0x44))?);
    sse::ss_reg(c, Ss::Mul, 4, 1);
    sse::ss_reg(c, Ss::Mul, 3, 0);
    sse::ss_reg(c, Ss::Add, 3, 4);
    sse::load(c, 4, g.u32(emitter.wrapping_add(0x48))?);
    sse::ss_reg(c, Ss::Mul, 4, 0);
    sse::load(c, 0, g.u32(emitter.wrapping_add(0x3c))?);
    sse::ss_reg(c, Ss::Mul, 0, 1);
    c.edx = emitter.wrapping_add(0x10);
    c.eax = c.esi;
    c.ecx = c.esi;
    sse::ss_reg(c, Ss::Add, 4, 0);
    g.call(c, 0x143070, AFTER_POSITION_TRANSFORM)
}

fn store_position(c: &CpuAbi, g: &mut Guest) -> std::result::Result<(), GuestFault> {
    g.set_u32(c.esi, sse::lane0(c, 2))?;
    g.set_u32(c.ebp.wrapping_add(0x20), sse::lane0(c, 3))?;
    g.set_u32(c.ebp.wrapping_add(0x24), sse::lane0(c, 4))
}

fn transform_velocity(c: &mut CpuAbi, g: &mut Guest) -> Result {
    sse::ss(c, Ss::Add, 2, g.u32(c.esi)?);
    sse::ss(c, Ss::Add, 3, g.u32(c.ebp.wrapping_add(0x20))?);
    sse::ss(c, Ss::Add, 4, g.u32(c.ebp.wrapping_add(0x24))?);
    c.eax = c.ebp.wrapping_add(0x28);
    c.ecx = c.eax;
    c.edx = c.ebx.wrapping_add(0x10);
    store_position(c, g)?;
    g.call(c, 0x143070, AFTER_VELOCITY_TRANSFORM)
}

fn surface_query(c: &mut CpuAbi, g: &mut Guest) -> Result {
    let frame = c.esp;
    c.eax = g.u32(frame.wrapping_add(0xc8))?;
    let shape = g.u32(c.eax.wrapping_add(0x78))?;
    arithmetic(c, shape, 8, true);
    if shape != 8 {
        return inherit_velocity(c, g);
    }

    sse::zero(c, 0);
    c.ecx = c.esi;
    c.edx = g.u32(c.ecx)?;
    c.eax = g.u32(c.ecx.wrapping_add(4))?;
    c.ecx = g.u32(c.ecx.wrapping_add(8))?;
    g.set_u32(frame.wrapping_add(0x24), c.edx)?;
    c.edx = frame.wrapping_add(0x3c);
    for arg in [c.edx, u32::MAX, u32::MAX] {
        push(c, g, arg)?;
    }
    g.set_u32(c.esp.wrapping_add(0x34), c.eax)?;
    g.set_u32(c.esp.wrapping_add(0x38), c.ecx)?;
    g.set_u32(c.esp.wrapping_add(0x3c), 0)?;
    g.set_u32(c.esp.wrapping_add(0x40), 0)?;
    sse::load(c, 0, g.u32(0x45dbcc)?);
    c.eax = c.esp.wrapping_add(0x3c);
    push(c, g, c.eax)?;
    c.ecx = c.esp.wrapping_add(0x34);
    g.set_u32(c.esp.wrapping_add(0x48), sse::lane0(c, 0))?;
    sse::load(c, 0, g.u32(c.esp.wrapping_add(0x3c))?);
    push(c, g, c.ecx)?;
    sse::ss_reg(c, Ss::Add, 0, 5);
    push(c, g, 0x0080_0005)?;
    g.set_u16(c.esp.wrapping_add(0x78), u16::MAX)?;
    g.set_u32(c.esp.wrapping_add(0x44), sse::lane0(c, 0))?;
    g.call(c, 0x1697c0, AFTER_SURFACE_QUERY)
}

fn surface_result(c: &mut CpuAbi, g: &mut Guest) -> Result {
    let frame = c.esp;
    let hit = c.eax as u8;
    logic(c, hit.into(), 0x80);
    if hit != 0 {
        sse::load(c, 0, g.u32(0x45e21c)?);
        sse::load(c, 1, g.u32(frame.wrapping_add(0x64))?);
        c.edx = g.u32(frame.wrapping_add(0x64))?;
        c.ecx = g.u32(frame.wrapping_add(0x68))?;
        for axis in 0..3 {
            if axis != 0 {
                sse::load(c, 1, g.u32(frame.wrapping_add(0x64 + 4 * axis))?);
            }
            sse::ss_reg(c, Ss::Mul, 1, 0);
            let coordinate = sse::ss(c, Ss::Add, 1, g.u32(frame.wrapping_add(0x44 + 4 * axis))?);
            g.set_u32(c.esi.wrapping_add(4 * axis), coordinate)?;
        }
        alu::rmw8(c, g, c.ebp.wrapping_add(2), |flags| flags | 0xa)?;
        c.eax = c.ebp.wrapping_add(0x28);
        g.set_u32(c.eax, c.edx)?;
        c.edx = g.u32(frame.wrapping_add(0x6c))?;
        g.set_u32(c.eax.wrapping_add(4), c.ecx)?;
        g.set_u32(c.eax.wrapping_add(8), c.edx)?;
    } else {
        alu::rmw8(c, g, c.ebp.wrapping_add(2), |flags| flags | 1)?;
    }
    inherit_velocity(c, g)
}

fn inherit_velocity(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.eax = byte(c.eax, g.u8(c.edi.wrapping_add(0x16))?);
    let flags = alu::shr(c, c.eax, 4, 8) as u8;
    c.eax = byte(c.eax, flags);
    logic(c, u32::from(flags & 1), 0x80);
    if flags & 1 != 0 {
        c.eax = g.u32(c.esp.wrapping_add(0x14))?;
        for axis in 0..3 {
            let velocity = c.ebp.wrapping_add(0x28 + 4 * axis);
            let source = c.eax.wrapping_add(4 * axis);
            let (first, second) = if axis == 0 {
                (velocity, source)
            } else {
                (source, velocity)
            };
            sse::load(c, 0, g.u32(first)?);
            let sum = sse::ss(c, Ss::Add, 0, g.u32(second)?);
            g.set_u32(velocity, sum)?;
        }
    }
    attach(c, g)
}

fn attach(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.ecx = g.u32(c.esp.wrapping_add(0xcc))?;
    g.set_u32(c.ebp.wrapping_add(0x3c), c.ecx)?;
    let count = c.ebx.wrapping_add(2);
    let value = g.u16(count)?;
    let next = value.wrapping_add(1);
    g.set_u16(count, next)?;
    let defined = ARITH & !1;
    let flags = status(next.into(), 0x8000)
        | (u32::from(value & 15 == 15) << 4)
        | (u32::from(value == 0x7fff) << 11);
    c.eflags = (c.eflags & !defined) | flags;
    c.eflags_defined |= defined;
    c.edx = g.u32(c.edi.wrapping_add(4))?;
    g.call(c, 0x137bd0, AFTER_TAG_LOOKUP)
}

fn attachment_count(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.esi = c.eax;
    c.edx = g.u32(c.esi)?;
    c.ebx = 0;
    logic(c, 0, 1 << 31);
    c.ecx = c.esi;
    g.set_u16(c.esp.wrapping_add(0xbc), u16::MAX)?;
    g.set_u32(c.esp.wrapping_add(0x14), c.ebx)?;
    g.call(c, g.u32(c.edx.wrapping_add(0x18))?, AFTER_ATTACHMENT_COUNT)
}

fn attachment_lookup(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.eax = g.u32(c.edi.wrapping_add(4))?;
    c.ecx = g.u32(c.esp.wrapping_add(0xc4))?;
    c.ecx = g.u32(c.ecx.wrapping_add(0x18))?;
    c.edx = g.u32(c.esi)?;
    for arg in [u32::MAX, c.ebx, c.eax, c.ecx, c.ebx] {
        push(c, g, arg)?;
    }
    c.ecx = c.esi;
    g.call(c, g.u32(c.edx.wrapping_add(0x1c))?, AFTER_ATTACHMENT_LOOKUP)
}

fn attachment_tag(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.edx = g.u32(0x4e3b44)?;
    c.esi = c.eax;
    c.eax = g.u32(c.esp.wrapping_add(0x1c))?;
    c.ecx = g.u32(c.eax.wrapping_add(4))?;
    c.eax = alu::shl(c, c.ecx as i16 as i32 as u32, 4, 32);
    c.eax = arithmetic(c, c.eax, c.edx, false);
    c.eax = g.u32(c.eax)?;
    c.edi = 0;
    logic(c, 0, 1 << 31);
    const MODEL: u32 = u32::from_le_bytes(*b"MTRP");
    const PARTICLE: u32 = u32::from_le_bytes(*b"3trp");
    arithmetic(c, c.eax, MODEL, true);
    if c.eax == MODEL {
        c.edi = 0x479874;
    } else {
        arithmetic(c, c.eax, PARTICLE, true);
        if c.eax != PARTICLE {
            return attachment_init(c, g);
        }
        c.edi = 0x479868;
    }
    c.edx = g.u32(c.edi)?;
    push(c, g, c.ecx)?;
    c.ecx = c.edi;
    g.call(c, g.u32(c.edx.wrapping_add(0x50))?, AFTER_ATTACHMENT_TAG)
}

fn attachment_init(c: &mut CpuAbi, g: &mut Guest) -> Result {
    arithmetic(c, c.esi, u32::MAX, true);
    g.set_u32(c.esp.wrapping_add(0x10), c.edi)?;
    if c.esi == u32::MAX {
        return attachment_next(c, g);
    }
    c.eax = g.u32(0x510c74)?;
    c.edx = g.u32(c.esp.wrapping_add(0xc4))?;
    c.ecx = g.u32(c.eax.wrapping_add(0x44))?;
    c.ebx = g.u32(c.esp.wrapping_add(0xc4))?;
    c.esi = (c.esi & 0xffff) * 0x54;
    c.edx = arithmetic(c, c.edx, 0x40, false);
    c.esi = arithmetic(c, c.esi, c.ecx, false);
    c.ebx = arithmetic(c, c.ebx, 0x44, false);
    push(c, g, c.edx)?;
    g.call(c, 0x175070, AFTER_ATTACHMENT_INIT)
}

fn attachment_finish(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.eax = g.u32(c.esp.wrapping_add(0xc4))?;
    c.ecx = g.u32(c.esp.wrapping_add(0x20))?;
    sse::zero(c, 1);
    sse::load(c, 2, g.u32(ONE)?);
    g.set_u32(c.esi.wrapping_add(0x48), c.eax)?;
    g.set_u32(c.esi.wrapping_add(0x4c), c.ecx)?;
    let rate = g.u32(c.ebp.wrapping_add(0xc))?;
    sse::load(c, 0, rate);
    if sse::comiss(c, rate, 0) & 0x41 == 0 {
        sse::movaps(c, 0, 2);
        sse::ss(c, Ss::Div, 0, g.u32(c.ebp.wrapping_add(0xc))?);
    } else {
        sse::movaps(c, 0, 1);
    }
    alu::rmw8(c, g, c.esi.wrapping_add(0xc), |flags| flags | 1)?;
    let rate = sse::lane0(c, 0);
    let positive = sse::comiss(c, rate, 0) & 0x41 == 0;
    c.ebx = g.u32(c.esp.wrapping_add(0x14))?;
    g.set_u32(c.esi.wrapping_add(4), sse::lane0(c, 1))?;
    if positive {
        sse::ss_reg(c, Ss::Div, 2, 0);
    }
    g.set_u32(c.esi.wrapping_add(8), sse::lane0(c, 2))?;
    attachment_next(c, g)
}

fn attachment_next(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.edx = g.u32(c.edi)?;
    c.ebx = alu::inc32(c, c.ebx);
    c.ecx = c.edi;
    g.set_u32(c.esp.wrapping_add(0x14), c.ebx)?;
    g.call(c, g.u32(c.edx.wrapping_add(0x18))?, AFTER_ATTACHMENT_NEXT)
}

fn event_query(c: &mut CpuAbi, g: &mut Guest) -> Result {
    c.eax = g.u32(c.esi)?;
    c.ecx = c.esi;
    g.call(c, g.u32(c.eax.wrapping_add(0x14))?, AFTER_EVENT_QUERY)
}

fn event_position(c: &mut CpuAbi, g: &mut Guest) -> Result {
    arithmetic(c, c.eax, u32::MAX, true);
    if c.eax == u32::MAX {
        return leave(c, g);
    }
    c.edi = g.u32(0x4687b0)?;
    push(c, g, c.ecx)?;
    c.eax = c.esp;
    g.set_u16(c.eax, 0)?;
    c.eax = c.ebp.wrapping_add(0x28);
    c.ebx = c.ebp.wrapping_add(0x1c);
    c.ecx = c.esp.wrapping_add(0x9c);
    g.call(c, 0x2ba3e0, AFTER_EVENT_POSITION)
}
