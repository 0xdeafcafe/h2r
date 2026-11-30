//! The public collision wrappers around the whole segment query
//! `0x001697c0` (entry J): the end-point form `0x0016a040`, the clipping
//! form `0x0016a7c0` and the two result-record forms `0x00169430` and
//! `0x001696d0`. Each body replays retail register for register, with its
//! guest calls as call transfers resumed at the retail site after each
//! (`guest_layout::points::COLLISION_SEGMENT_QUERY`,
//! `COLLISION_SEGMENT_CLIP`, `COLLISION_INSTANCE_QUERY` and
//! `COLLISION_OBJECT_QUERY`; docs/rewrites/sim-collision/collision-queries.md).
use super::regs::{self, low8, low16};
use crate::glue::{Memory, add_flags, call, logic_flags, pop, push, ret};
use runtime::{CpuAbi, GuestFault, TransferAbi};

type Out = Result<TransferAbi, GuestFault>;

/// The whole segment query.
pub const SEGMENT_QUERY: u32 = 0x0016_97c0;
/// The structure BSP index the query records in a result's locations.
const ACTIVE_BSP: u32 = 0x0046_86c4;
/// 1.0, the query's initial fraction.
const ONE: u32 = 0x0045_dbc0;

/// `0x0016a040`: the query from `eax` to `ecx` (the delta is built on the
/// stack), the flags, the two ignored objects and the result on the stack.
pub mod segment {
    use super::*;

    const ENTRY: u32 = 0x0016_a040;
    const AFTER_QUERY: u32 = 0x0016_a08b;
    pub const SITES: &[u32] = &[AFTER_QUERY];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Out {
        match pc {
            ENTRY => entry(c, g),
            AFTER_QUERY => {
                // add esp, 0Ch; ret 0Ch
                add_flags(c, c.esp, 0xc);
                c.esp = c.esp.wrapping_add(0xc);
                ret(g, c, 0xc)
            }
            _ => unimplemented!("collision: segment query: entered at {pc:#x}"),
        }
    }

    fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        let mut fp = regs::begin(c, "segment query");
        c.esp = c.esp.wrapping_sub(0xc);
        let mut delta = [0u32; 3];
        for (i, d) in delta.iter_mut().enumerate() {
            let at = 4 * i as u32;
            let end = g.u32(c.ecx.wrapping_add(at))?;
            let start = g.u32(c.eax.wrapping_add(at))?;
            *d = fp.sub(end, start);
            regs::load(c, 0, end);
            regs::set_lo(c, 0, *d);
            if i < 2 {
                g.set_u32(c.esp.wrapping_add(at), *d)?;
            }
        }
        c.ecx = g.u32(c.esp.wrapping_add(0x18))?;
        push(c, g, c.ecx)?;
        c.ecx = g.u32(c.esp.wrapping_add(0x18))?;
        push(c, g, c.edx)?;
        push(c, g, c.ecx)?;
        c.edx = c.esp.wrapping_add(0xc);
        push(c, g, c.edx)?;
        push(c, g, c.eax)?;
        c.eax = g.u32(c.esp.wrapping_add(0x24))?;
        push(c, g, c.eax)?;
        g.set_u32(c.esp.wrapping_add(0x20), delta[2])?;
        regs::end(c, &fp, "segment query");
        call(c, g, SEGMENT_QUERY, AFTER_QUERY)
    }
}

/// `0x0016a7c0`: the query from `esi` to `edi` with the end clipped back
/// to the hit; the clipped point goes to the stack's output.
pub mod clip {
    use super::*;

    const ENTRY: u32 = 0x0016_a7c0;
    /// The vector scaling callee: `eax` the vector.
    const NORMALISE: u32 = 0x0003_0bf0;
    /// The scale a hit point backs off along the segment.
    const BACKOFF: u32 = 0x0045_dc7c;
    const AFTER_QUERY: u32 = 0x0016_a817;
    const AFTER_NORMALISE: u32 = 0x0016_a866;
    pub const SITES: &[u32] = &[AFTER_QUERY, AFTER_NORMALISE];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Out {
        match pc {
            ENTRY => entry(c, g),
            AFTER_QUERY => after_query(c, g),
            AFTER_NORMALISE => after_normalise(c, g),
            _ => unimplemented!("collision: segment clip: entered at {pc:#x}"),
        }
    }

    /// `movss xmm0, [edi + at]; subss xmm0, [esi + at]`.
    fn axis(c: &mut CpuAbi, g: &impl Memory, fp: &mut sim_core::det::Fp, at: u32) -> Result<u32, GuestFault> {
        let end = g.u32(c.edi.wrapping_add(at))?;
        let start = g.u32(c.esi.wrapping_add(at))?;
        let d = fp.sub(end, start);
        regs::load(c, 0, end);
        regs::set_lo(c, 0, d);
        Ok(d)
    }

    fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        let mut fp = regs::begin(c, "segment clip");
        c.esp = c.esp.wrapping_sub(0x68);
        let x = axis(c, &*g, &mut fp, 0)?;
        push(c, g, c.ebx)?;
        push(c, g, c.ebp)?;
        c.ebp = g.u32(c.esp.wrapping_add(0x74))?;
        c.eax = c.esp.wrapping_add(0x14);
        push(c, g, c.eax)?;
        push(c, g, c.ecx)?;
        g.set_u32(c.esp.wrapping_add(0x10), x)?;
        let y = axis(c, &*g, &mut fp, 4)?;
        push(c, g, c.edx)?;
        c.eax = c.esp.wrapping_add(0x14);
        push(c, g, c.eax)?;
        g.set_u32(c.esp.wrapping_add(0x1c), y)?;
        let z = axis(c, &*g, &mut fp, 8)?;
        push(c, g, c.esi)?;
        push(c, g, 0x2490_000f)?;
        g.set_u16(c.esp.wrapping_add(0x50), 0xffff)?;
        c.ebx = low8(c.ebx, 0);
        logic_flags(c, 0);
        g.set_u32(c.esp.wrapping_add(0x28), z)?;
        regs::end(c, &fp, "segment clip");
        call(c, g, SEGMENT_QUERY, AFTER_QUERY)
    }

    /// `add esp, 68h; ret 4`.
    fn leave(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        add_flags(c, c.esp, 0x68);
        c.esp = c.esp.wrapping_add(0x68);
        ret(g, c, 4)
    }

    fn after_query(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        if c.eax & 0xff == 0 {
            // No hit: the end point is the clipped point.
            c.ecx = g.u32(c.edi)?;
            g.set_u32(c.ebp, c.ecx)?;
            c.edx = g.u32(c.edi.wrapping_add(4))?;
            g.set_u32(c.ebp.wrapping_add(4), c.edx)?;
            c.ecx = g.u32(c.edi.wrapping_add(8))?;
            g.set_u32(c.ebp.wrapping_add(8), c.ecx)?;
            c.ebp = pop(c, g)?;
            c.eax = low8(c.eax, 1);
            c.ebx = pop(c, g)?;
            return leave(c, g);
        }
        if g.u16(c.esp.wrapping_add(0x34))? == 0xffff {
            c.ebp = pop(c, g)?;
            c.eax = low8(c.eax, c.ebx as u8);
            c.ebx = pop(c, g)?;
            return leave(c, g);
        }
        let mut fp = regs::begin(c, "segment clip");
        for i in 0..3u32 {
            let from = g.u32(c.esi.wrapping_add(4 * i))?;
            let hit = g.u32(c.esp.wrapping_add(0x1c + 4 * i))?;
            let back = fp.sub(from, hit);
            regs::load(c, 0, from);
            regs::set_lo(c, 0, back);
            g.set_u32(c.esp.wrapping_add(8 + 4 * i), back)?;
        }
        c.eax = c.esp.wrapping_add(8);
        regs::end(c, &fp, "segment clip");
        call(c, g, NORMALISE, AFTER_NORMALISE)
    }

    fn after_normalise(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        let mut fp = regs::begin(c, "segment clip");
        let scale = g.u32(BACKOFF)?;
        regs::load(c, 0, scale);
        for i in 0..3u32 {
            let v = g.u32(c.esp.wrapping_add(8 + 4 * i))?;
            regs::load(c, 1, v);
            let scaled = fp.mul(v, scale);
            let hit = g.u32(c.esp.wrapping_add(0x1c + 4 * i))?;
            let out = fp.add(scaled, hit);
            regs::set_lo(c, 1, out);
            g.set_u32(c.ebp.wrapping_add(4 * i), out)?;
        }
        regs::end(c, &fp, "segment clip");
        c.ebp = pop(c, g)?;
        c.eax = low8(c.eax, 1);
        c.ebx = pop(c, g)?;
        leave(c, g)
    }
}

/// The result record's initial state both record forms write, then the
/// point's location through `0x0011bed0`
/// (`guest_layout::points::COLLISION_LOCATION`).
mod record {
    use super::*;

    /// The location callee: `edx` the point, `esi` the output.
    pub const LOCATION: u32 = 0x0011_bed0;
    /// The filter the two forms build from the flags.
    pub const FILTER: u32 = 0x0016_8ae0;
    const BSP_ANY: u32 = 0x1fff0;

    /// Entry to the `je 0x16948f` join: the result at `edi` is reset, the
    /// frame is `ebx`, `ebp`, `esi` and `ebp` holds the third argument.
    pub fn init(c: &mut CpuAbi, g: &mut impl Memory) -> Result<(), GuestFault> {
        c.ecx = low16(c.ecx, g.u16(ACTIVE_BSP)?);
        let one = g.u32(ONE)?;
        regs::load(c, 0, one);
        push(c, g, c.ebx)?;
        g.set_u32(c.edi, 0)?;
        g.set_u32(c.edi.wrapping_add(4), one)?;
        push(c, g, c.ebp)?;
        c.ebp = g.u32(c.esp.wrapping_add(0x14))?;
        g.set_u16(c.edi.wrapping_add(0x1a), c.ecx as u16)?;
        c.ebx = c.eax;
        c.eax = u32::MAX;
        logic_flags(c, c.eax);
        logic_flags(c, c.ebx & 8);
        g.set_u32(c.edi.wrapping_add(0x14), c.eax)?;
        g.set_u16(c.edi.wrapping_add(0x18), c.eax as u16)?;
        push(c, g, c.esi)?;
        c.esi = c.edi.wrapping_add(0x1c);
        g.set_u32(c.esi, c.eax)?;
        g.set_u16(c.esi.wrapping_add(4), c.eax as u16)?;
        g.set_u16(c.esi.wrapping_add(6), c.ecx as u16)?;
        g.set_u8(c.esp.wrapping_add(0x18), 0)?;
        for at in [0x38, 0x3c, 0x40] {
            g.set_u32(c.edi.wrapping_add(at), c.eax)?;
        }
        if c.ebx & 8 != 0 {
            logic_flags(c, c.ebx & BSP_ANY);
            if c.ebx & BSP_ANY == 0 {
                c.ebx |= BSP_ANY;
                logic_flags(c, c.ebx);
            }
        }
        Ok(())
    }

    /// `0x1694b3` / `0x16976c`: the point `start + fraction * delta` is
    /// stored at `edi + 8` and located.
    pub fn locate(c: &mut CpuAbi, g: &mut impl Memory, site: u32) -> Out {
        let mut fp = regs::begin(c, "collision record");
        let fraction = g.u32(c.edi.wrapping_add(4))?;
        regs::load(c, 0, fraction);
        c.eax = g.u32(c.esp.wrapping_add(0x14))?;
        for i in 0..3u32 {
            let delta = g.u32(c.ebp.wrapping_add(4 * i))?;
            regs::load(c, 1, delta);
            let scaled = fp.mul(delta, fraction);
            let start = g.u32(c.eax.wrapping_add(4 * i))?;
            let at = fp.add(scaled, start);
            regs::set_lo(c, 1, at);
            g.set_u32(c.edi.wrapping_add(8 + 4 * i), at)?;
            if i == 0 {
                c.edx = c.edi.wrapping_add(8);
            }
        }
        regs::end(c, &fp, "collision record");
        call(c, g, LOCATION, site)
    }

    /// `mov al, bl; pop esi; pop ebp; pop ebx; ret` of the frame.
    pub fn finish(c: &mut CpuAbi, g: &mut impl Memory, cleanup: u32) -> Out {
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        c.eax = low8(c.eax, c.ebx as u8);
        c.ebx = pop(c, g)?;
        ret(g, c, cleanup)
    }
}

/// `0x00169430`: one instance placement's result record (`eax` the flags,
/// `edi` the record; stack: key, start, delta).
pub mod instance_query {
    use super::*;

    const ENTRY: u32 = 0x0016_9430;
    /// The placement test, `0x001691a0`.
    const PLACEMENT: u32 = 0x0016_91a0;
    const AFTER_FILTER: u32 = 0x0016_949c;
    const AFTER_PLACEMENT: u32 = 0x0016_94a9;
    const AFTER_LOCATION: u32 = 0x0016_94fc;
    pub const SITES: &[u32] = &[AFTER_FILTER, AFTER_PLACEMENT, AFTER_LOCATION];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Out {
        match pc {
            ENTRY => entry(c, g),
            AFTER_FILTER => {
                push(c, g, c.eax)?;
                c.eax = g.u32(c.esp.wrapping_add(0x1c))?;
                push(c, g, c.ebx)?;
                c.ebx = c.edi;
                call(c, g, PLACEMENT, AFTER_PLACEMENT)
            }
            AFTER_PLACEMENT => {
                logic_flags(c, c.eax & 0xff);
                let found = if c.eax & 0xff != 0 { 1 } else { g.u8(c.esp.wrapping_add(0x18))? };
                c.ebx = low8(c.ebx, found);
                record::locate(c, g, AFTER_LOCATION)
            }
            AFTER_LOCATION => record::finish(c, g, 0xc),
            _ => unimplemented!("collision: instance query: entered at {pc:#x}"),
        }
    }

    fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        record::init(c, g)?;
        c.eax = g.u32(c.esp.wrapping_add(0x14))?;
        push(c, g, c.ebp)?;
        push(c, g, c.eax)?;
        c.ecx = c.ebx;
        call(c, g, record::FILTER, AFTER_FILTER)
    }
}

/// `0x001696d0`: an object's result record (`eax` the flags, `edi` the
/// record; stack: object, start, delta, and two more for the placement).
pub mod object_query {
    use super::*;

    const ENTRY: u32 = 0x0016_96d0;
    /// The object's validity test; `ecx` the handle, `al` the answer.
    const VALID: u32 = 0x000b_9ce0;
    /// The object's own collision test, `0x00169510`.
    const OBJECT_TEST: u32 = 0x0016_9510;
    const AFTER_VALID: u32 = 0x0016_9738;
    const AFTER_FILTER: u32 = 0x0016_9754;
    const AFTER_TEST: u32 = 0x0016_9762;
    const AFTER_LOCATION: u32 = 0x0016_97b5;
    pub const SITES: &[u32] = &[AFTER_VALID, AFTER_FILTER, AFTER_TEST, AFTER_LOCATION];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Out {
        match pc {
            ENTRY => entry(c, g),
            AFTER_VALID => {
                logic_flags(c, c.eax & 0xff);
                if c.eax & 0xff != 0 {
                    return untested(c, g);
                }
                c.eax = g.u32(c.esp.wrapping_add(0x20))?;
                c.ecx = g.u32(c.esp.wrapping_add(0x1c))?;
                c.edx = g.u32(c.esp.wrapping_add(0x14))?;
                push(c, g, c.edi)?;
                push(c, g, c.eax)?;
                push(c, g, c.ecx)?;
                push(c, g, c.ebp)?;
                push(c, g, c.edx)?;
                c.ecx = c.ebx;
                call(c, g, record::FILTER, AFTER_FILTER)
            }
            AFTER_FILTER => {
                push(c, g, c.eax)?;
                c.eax = g.u32(c.esp.wrapping_add(0x28))?;
                push(c, g, c.ebx)?;
                push(c, g, 0)?;
                push(c, g, c.eax)?;
                call(c, g, OBJECT_TEST, AFTER_TEST)
            }
            AFTER_TEST => {
                logic_flags(c, c.eax & 0xff);
                if c.eax & 0xff != 0 {
                    c.ebx = low8(c.ebx, 1);
                    return record::locate(c, g, AFTER_LOCATION);
                }
                untested(c, g)
            }
            AFTER_LOCATION => record::finish(c, g, 0x14),
            _ => unimplemented!("collision: object query: entered at {pc:#x}"),
        }
    }

    fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        record::init(c, g)?;
        c.ecx = g.u32(c.esp.wrapping_add(0x10))?;
        call(c, g, VALID, AFTER_VALID)
    }

    /// `0x169768`: the record keeps its initial state and `bl` the local.
    fn untested(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
        let local = g.u8(c.esp.wrapping_add(0x18))?;
        c.ebx = low8(c.ebx, local);
        record::locate(c, g, AFTER_LOCATION)
    }
}
