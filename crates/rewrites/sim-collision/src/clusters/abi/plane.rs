//! `0x0014a300`: a collision-BSP plane by index, written to a 16-byte
//! buffer. The index's bit 15 flips the plane (`0 - each word`); the low 15
//! bits select the 16-byte plane in the BSP's plane array (`bsp + 0xc`).
//! The body replays retail register for register and flag producer for flag
//! producer, with the two pushes it makes
//! (`guest_layout::points::COLLISION_PLANE_FETCH`).
use crate::glue::{Memory, Result, pop, push, ret};
use crate::queries::abi::regs;
use crate::replay::test8;
use runtime::CpuAbi;

pub const SITES: &[u32] = &[];

/// The plane array's pointer in the BSP.
const PLANES: u32 = 0xc;

/// `eax` the buffer, `edx` the index, the BSP at `[esp + 4]`; `ret 4`.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    assert_eq!(pc, guest_layout::points::COLLISION_PLANE_FETCH.base, "plane fetch: entered at {pc:#x}");
    push(c, g, c.esi)?;
    c.esi = g.u32(c.esp.wrapping_add(8))?;
    push(c, g, c.edi)?;
    c.edi = g.u32(c.esi.wrapping_add(PLANES))?;
    c.ecx = ((c.edx & 0x7fff) << 4).wrapping_add(c.edi);
    // test dh, dh: the exit's flag producer on both paths.
    let high = (c.edx >> 8) as u8;
    test8(c, high);
    let (plane, out) = (c.ecx, c.eax);
    if high & 0x80 != 0 {
        let mut fp = regs::begin(c, "plane fetch");
        c.xmm[0] = [0; 16];
        for k in 0..3 {
            regs::movaps(c, 1, 0);
            regs::subss(c, &mut fp, 1, g.u32(plane.wrapping_add(4 * k))?);
            g.set_u32(out.wrapping_add(4 * k), regs::lo(c, 1))?;
        }
        regs::subss(c, &mut fp, 0, g.u32(plane.wrapping_add(0xc))?);
        c.edi = pop(c, g)?;
        g.set_u32(out.wrapping_add(0xc), regs::lo(c, 0))?;
        c.esi = pop(c, g)?;
        regs::end(c, &fp, "plane fetch");
    } else {
        c.edx = out;
        for k in 0..3 {
            c.esi = g.u32(plane.wrapping_add(4 * k))?;
            g.set_u32(out.wrapping_add(4 * k), c.esi)?;
        }
        c.ecx = g.u32(plane.wrapping_add(0xc))?;
        c.edi = pop(c, g)?;
        g.set_u32(out.wrapping_add(0xc), c.ecx)?;
        c.esi = pop(c, g)?;
    }
    ret(g, c, 4)
}
