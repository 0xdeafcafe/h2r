//! The transform shape's support and ray queries: take the query into the
//! child's space, ask the child, and bring the answer back.

use super::*;
use crate::shape_math::{M, Step};

/// Rotate the direction into child space, take the child's support there and
/// return the matching projection in the outer space.
pub(super) fn maximum_projection(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_e95d {
        return projected(m);
    }
    frame(m.c, m.g, pc, 0x18)?;
    push_at(m.c, m.g, 0x2d_e8e9, m.c.esi)?;
    m.c.esi = m.c.ecx;
    let shape = m.c.esi;
    m.load_ps(0x2d_e8ec, 3, shape.wrapping_add(0x30))?;
    m.load_ps(0x2d_e8f0, 2, shape.wrapping_add(0x10))?;
    m.load_ps(0x2d_e8f4, 5, shape.wrapping_add(0x20))?;
    m.c.ecx = read(m.c, m.g, 0x2d_e8f8, shape.wrapping_add(0xc))?;
    m.movaps(4, 3);
    m.shufps(4, 3, 0x44);
    m.movaps(7, 3);
    push_at(m.c, m.g, 0x2d_e905, m.c.edi)?;
    m.c.edi = read(m.c, m.g, 0x2d_e906, m.c.ebp.wrapping_add(8))?;
    m.load_ps(0x2d_e909, 1, m.c.edi)?;
    m.movaps(0, 2);
    m.shufps(0, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 0);
    m.movaps(3, 1);
    m.shufps(3, 1, 0x55);
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2d_e929, 5, 3)?;
    m.shufps(0, 4, 0x88);
    m.movaps(3, 1);
    m.movaps(6, 1);
    m.shufps(3, 1, 0);
    m.mulps(0x2d_e93a, 0, 3)?;
    m.shufps(6, 1, 0xaa);
    m.shufps(2, 7, 0x88);
    m.mulps(0x2d_e945, 2, 6)?;
    m.addps(0x2d_e948, 0, 5)?;
    m.addps(0x2d_e94b, 0, 2)?;
    m.c.edx = m.c.esp.wrapping_add(0x10);
    m.store_ps(0x2d_e952, 0, m.c.esp.wrapping_add(0x10))?;
    m.c.eax = read(m.c, m.g, 0x2d_e957, m.c.ecx)?;
    push_at(m.c, m.g, 0x2d_e959, m.c.edx)?;
    Ok(virtual_call(m.c, m.g, 0x2d_e95a, m.c.eax, 0x1c, 0x2d_e95d)?)
}

fn projected(m: &mut M) -> Step {
    let shape = m.c.esi;
    let sp = m.c.esp;
    m.fst(0x2d_e95d, 0x15c, sp.wrapping_add(0xc), true)?;
    m.load_ss(0x2d_e961, 0, sp.wrapping_add(0xc))?;
    m.load_ps(0x2d_e967, 1, sp.wrapping_add(0x10))?;
    m.load_ps(0x2d_e96c, 4, shape.wrapping_add(0x30))?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0);
    m.movaps(0, 2);
    m.load_ps(0x2d_e97a, 2, shape.wrapping_add(0x40))?;
    m.mulps(0x2d_e97e, 0, 1)?;
    m.load_ps(0x2d_e981, 1, m.c.edi)?;
    m.movaps(3, 0);
    m.shufps(3, 0, 0xaa);
    m.mulps(0x2d_e98b, 4, 3)?;
    m.load_ps(0x2d_e98e, 3, shape.wrapping_add(0x20))?;
    m.addps(0x2d_e992, 4, 2)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0x55);
    m.mulps(0x2d_e99c, 3, 2)?;
    m.movaps(2, 0);
    m.shufps(2, 0, 0);
    m.load_ps(0x2d_e9a6, 0, shape.wrapping_add(0x10))?;
    m.mulps(0x2d_e9aa, 0, 2)?;
    m.addps(0x2d_e9ad, 0, 3)?;
    m.addps(0x2d_e9b0, 0, 4)?;
    m.mulps(0x2d_e9b3, 0, 1)?;
    m.movaps(1, 0);
    m.shufps(1, 0, 0x55);
    m.movaps(2, 0);
    m.addss(0x2d_e9c0, 1, 0)?;
    m.shufps(2, 0, 0xaa);
    m.c.eax = sp.wrapping_add(0xc);
    m.addss(0x2d_e9cc, 2, 1)?;
    m.c.edi = pop_at(m.c, m.g, 0x2d_e9d0)?;
    m.store_ss(0x2d_e9d1, 2, m.c.eax)?;
    m.fld(0x2d_e9d5, 0x144, m.c.esp.wrapping_add(8))?;
    m.c.esi = pop_at(m.c, m.g, 0x2d_e9d9)?;
    Ok(unframe(m.c, m.g, 0x2d_e9da, 4)?)
}

/// Ray cast: both ends go into child space, the child casts, and a hit's
/// normal comes back out.
pub(super) fn cast_ray(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_e9e0 => enter_cast(m),
        0x2d_eae3 => {
            let flag = byte(m.c, m.g, pc, m.c.esp.wrapping_add(0xc))?;
            m.c.ecx = m.c.ecx & !0xff | u32::from(flag);
            logic_flags(m.c, flag as i8 as u32);
            if flag == 0 {
                return leave_cast(m);
            }
            m.load_ps(0x2d_eaeb, 0, m.c.edi)?;
            m.c.eax = m.c.esp.wrapping_add(0x10);
            push_at(m.c, m.g, 0x2d_eaf2, m.c.eax)?;
            push_at(m.c, m.g, 0x2d_eaf3, m.c.esi)?;
            m.c.ecx = m.c.edi;
            m.store_ps(0x2d_eaf6, 0, m.c.esp.wrapping_add(0x18))?;
            Ok(call(m.c, m.g, 0x2d_eafb, 0x2d_a6e0, 0x2d_eb00)?)
        }
        _ => {
            let flag = byte(m.c, m.g, pc, m.c.esp.wrapping_add(0xc))?;
            m.c.ecx = m.c.ecx & !0xff | u32::from(flag);
            leave_cast(m)
        }
    }
}

fn leave_cast(m: &mut M) -> Step {
    m.c.eax = read(m.c, m.g, 0x2d_eb04, m.c.ebp.wrapping_add(8))?;
    m.c.edi = pop_at(m.c, m.g, 0x2d_eb07)?;
    set_byte(m.c, m.g, 0x2d_eb08, m.c.eax, m.c.ecx as u8)?;
    m.c.esi = pop_at(m.c, m.g, 0x2d_eb0a)?;
    Ok(unframe(m.c, m.g, 0x2d_eb0b, 0xc)?)
}

fn enter_cast(m: &mut M) -> Step {
    frame(m.c, m.g, 0x2d_e9e0, 0x48)?;
    push_at(m.c, m.g, 0x2d_e9e9, m.c.esi)?;
    push_at(m.c, m.g, 0x2d_e9ea, m.c.edi)?;
    m.c.eax = read(m.c, m.g, 0x2d_e9eb, m.c.ebp.wrapping_add(0xc))?;
    let (this, ray) = (m.c.ecx, m.c.eax);
    m.load_ps(0x2d_e9ee, 3, this.wrapping_add(0x30))?;
    m.load_ps(0x2d_e9f2, 1, this.wrapping_add(0x40))?;
    m.load_ps(0x2d_e9f6, 0, ray)?;
    m.load_ps(0x2d_e9f9, 2, this.wrapping_add(0x10))?;
    m.load_ps(0x2d_e9fd, 5, this.wrapping_add(0x20))?;
    m.c.edx = read(m.c, m.g, 0x2d_ea01, ray.wrapping_add(0x20))?;
    m.subps(0x2d_ea04, 0, 1)?;
    m.c.esi = this.wrapping_add(0x10);
    m.c.ecx = read(m.c, m.g, 0x2d_ea0a, this.wrapping_add(0xc))?;
    let rows = m.c.esi;
    m.movaps(4, 3);
    m.shufps(4, 3, 0x44);
    m.movaps(7, 3);
    m.shufps(7, 3, 0xee);
    m.movaps(1, 2);
    m.shufps(1, 5, 0x44);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 1);
    m.shufps(1, 4, 0x88);
    m.shufps(5, 4, 0xdd);
    m.movaps(3, 0);
    m.shufps(3, 0, 0x55);
    m.mulps(0x2d_ea38, 5, 3)?;
    m.shufps(2, 7, 0x88);
    m.movaps(3, 0);
    m.shufps(3, 0, 0);
    m.mulps(0x2d_ea46, 1, 3)?;
    m.load_ps(0x2d_ea49, 3, rows.wrapping_add(0x20))?;
    m.addps(0x2d_ea4d, 1, 5)?;
    m.load_ps(0x2d_ea50, 5, rows.wrapping_add(0x10))?;
    m.movaps(6, 0);
    m.shufps(6, 0, 0xaa);
    m.load_ps(0x2d_ea5b, 0, ray.wrapping_add(0x10))?;
    m.mulps(0x2d_ea5f, 2, 6)?;
    m.addps(0x2d_ea62, 1, 2)?;
    m.load_ps(0x2d_ea65, 2, rows)?;
    m.store_ps(0x2d_ea68, 1, m.c.esp.wrapping_add(0x20))?;
    m.load_ps(0x2d_ea6d, 1, rows.wrapping_add(0x30))?;
    m.subps(0x2d_ea71, 0, 1)?;
    m.movaps(4, 3);
    m.shufps(4, 3, 0x44);
    m.movaps(7, 3);
    m.movaps(1, 2);
    m.shufps(1, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 1);
    write(m.c, m.g, 0x2d_ea90, m.c.esp.wrapping_add(0x40), m.c.edx)?;
    m.c.edx = read(m.c, m.g, 0x2d_ea94, ray.wrapping_add(0x24))?;
    m.c.edi = read(m.c, m.g, 0x2d_ea97, m.c.ebp.wrapping_add(0x10))?;
    m.movaps(3, 0);
    m.shufps(3, 0, 0x55);
    write(m.c, m.g, 0x2d_eaa1, m.c.esp.wrapping_add(0x44), m.c.edx)?;
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2d_eaa9, 5, 3)?;
    m.shufps(1, 4, 0x88);
    m.movaps(3, 0);
    push_at(m.c, m.g, 0x2d_eab3, m.c.edi)?;
    m.movaps(6, 0);
    m.shufps(3, 0, 0);
    m.mulps(0x2d_eabb, 1, 3)?;
    m.c.edx = m.c.esp.wrapping_add(0x24);
    m.shufps(6, 0, 0xaa);
    m.shufps(2, 7, 0x88);
    push_at(m.c, m.g, 0x2d_eaca, m.c.edx)?;
    m.mulps(0x2d_eacb, 2, 6)?;
    m.addps(0x2d_eace, 1, 5)?;
    m.addps(0x2d_ead1, 1, 2)?;
    m.c.edx = m.c.esp.wrapping_add(0x14);
    m.store_ps(0x2d_ead8, 1, m.c.esp.wrapping_add(0x38))?;
    m.c.eax = read(m.c, m.g, 0x2d_eadd, m.c.ecx)?;
    push_at(m.c, m.g, 0x2d_eadf, m.c.edx)?;
    Ok(virtual_call(m.c, m.g, 0x2d_eae0, m.c.eax, 0x20, 0x2d_eae3)?)
}

/// Ray cast with a collector: build the child-space ray and the composed
/// transform, then run the child's `+24h`.
pub(super) fn cast_ray_collect(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_eb20 => enter_collect(m),
        0x2d_ec39 => collect(m),
        _ => {
            m.c.edi = pop_at(m.c, m.g, pc)?;
            m.c.esi = pop_at(m.c, m.g, 0x2d_ec69)?;
            Ok(unframe(m.c, m.g, 0x2d_ec6a, 0xc)?)
        }
    }
}

fn collect(m: &mut M) -> Step {
    write(m.c, m.g, 0x2d_ec39, m.c.esp.wrapping_add(0x1c), m.c.edi)?;
    m.c.ecx = m.c.esp.wrapping_add(0x50);
    m.c.eax = read(m.c, m.g, 0x2d_ec41, m.c.esi.wrapping_add(0xc))?;
    write(m.c, m.g, 0x2d_ec44, m.c.esp.wrapping_add(0x18), m.c.ecx)?;
    m.c.edx = read(m.c, m.g, 0x2d_ec48, m.c.edi.wrapping_add(4))?;
    write(m.c, m.g, 0x2d_ec4b, m.c.esp.wrapping_add(0x10), m.c.eax)?;
    m.c.ecx = m.c.eax;
    m.c.eax = read(m.c, m.g, 0x2d_ec51, m.c.ebp.wrapping_add(0x10))?;
    push_at(m.c, m.g, 0x2d_ec54, m.c.eax)?;
    m.c.eax = m.c.esp.wrapping_add(0x14);
    push_at(m.c, m.g, 0x2d_ec59, m.c.eax)?;
    m.c.eax = m.c.esp.wrapping_add(0x28);
    write(m.c, m.g, 0x2d_ec5e, m.c.esp.wrapping_add(0x1c), m.c.edx)?;
    m.c.edx = read(m.c, m.g, 0x2d_ec62, m.c.ecx)?;
    push_at(m.c, m.g, 0x2d_ec64, m.c.eax)?;
    Ok(virtual_call(m.c, m.g, 0x2d_ec65, m.c.edx, 0x24, 0x2d_ec68)?)
}

fn enter_collect(m: &mut M) -> Step {
    frame(m.c, m.g, 0x2d_eb20, 0xa8)?;
    push_at(m.c, m.g, 0x2d_eb2c, m.c.esi)?;
    m.c.esi = m.c.ecx;
    let this = m.c.esi;
    m.c.ecx = read(m.c, m.g, 0x2d_eb2f, m.c.ebp.wrapping_add(8))?;
    let ray = m.c.ecx;
    m.c.eax = read(m.c, m.g, 0x2d_eb32, ray.wrapping_add(0x20))?;
    m.load_ps(0x2d_eb35, 3, this.wrapping_add(0x30))?;
    m.load_ps(0x2d_eb39, 1, this.wrapping_add(0x40))?;
    m.load_ps(0x2d_eb3d, 0, ray)?;
    m.load_ps(0x2d_eb40, 2, this.wrapping_add(0x10))?;
    m.load_ps(0x2d_eb44, 5, this.wrapping_add(0x20))?;
    m.subps(0x2d_eb48, 0, 1)?;
    m.c.edx = read(m.c, m.g, 0x2d_eb4b, ray.wrapping_add(0x24))?;
    write(m.c, m.g, 0x2d_eb4e, m.c.esp.wrapping_add(0x3c), m.c.eax)?;
    m.c.eax = this.wrapping_add(0x10);
    let rows = m.c.eax;
    m.movaps(4, 3);
    m.shufps(4, 3, 0x44);
    m.movaps(7, 3);
    m.shufps(7, 3, 0xee);
    m.movaps(1, 2);
    m.shufps(1, 5, 0x44);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 1);
    m.shufps(1, 4, 0x88);
    m.shufps(5, 4, 0xdd);
    m.movaps(3, 0);
    m.shufps(3, 0, 0x55);
    m.mulps(0x2d_eb80, 5, 3)?;
    m.shufps(2, 7, 0x88);
    m.movaps(3, 0);
    m.shufps(3, 0, 0);
    m.mulps(0x2d_eb8e, 1, 3)?;
    m.load_ps(0x2d_eb91, 3, rows.wrapping_add(0x20))?;
    m.addps(0x2d_eb95, 1, 5)?;
    m.load_ps(0x2d_eb98, 5, rows.wrapping_add(0x10))?;
    m.movaps(6, 0);
    m.shufps(6, 0, 0xaa);
    m.load_ps(0x2d_eba3, 0, ray.wrapping_add(0x10))?;
    m.mulps(0x2d_eba7, 2, 6)?;
    m.addps(0x2d_ebaa, 1, 2)?;
    m.load_ps(0x2d_ebad, 2, rows)?;
    m.store_ps(0x2d_ebb0, 1, m.c.esp.wrapping_add(0x1c))?;
    m.load_ps(0x2d_ebb5, 1, rows.wrapping_add(0x30))?;
    m.subps(0x2d_ebb9, 0, 1)?;
    m.movaps(4, 3);
    m.shufps(4, 3, 0x44);
    m.movaps(7, 3);
    m.movaps(1, 2);
    m.shufps(1, 5, 0x44);
    m.shufps(7, 3, 0xee);
    m.shufps(2, 5, 0xee);
    m.movaps(5, 1);
    m.movaps(3, 0);
    m.shufps(3, 0, 0x55);
    push_at(m.c, m.g, 0x2d_ebdf, m.c.edi)?;
    m.c.edi = read(m.c, m.g, 0x2d_ebe0, m.c.ebp.wrapping_add(0xc))?;
    m.c.ecx = read(m.c, m.g, 0x2d_ebe3, m.c.edi.wrapping_add(8))?;
    m.shufps(5, 4, 0xdd);
    m.mulps(0x2d_ebea, 5, 3)?;
    m.movaps(3, 0);
    m.movaps(6, 0);
    m.shufps(3, 0, 0);
    m.shufps(1, 4, 0x88);
    m.shufps(6, 0, 0xaa);
    m.mulps(0x2d_ebff, 1, 3)?;
    m.shufps(2, 7, 0x88);
    push_at(m.c, m.g, 0x2d_ec06, m.c.eax)?;
    m.mulps(0x2d_ec07, 2, 6)?;
    m.addps(0x2d_ec0a, 1, 5)?;
    write(m.c, m.g, 0x2d_ec0d, m.c.esp.wrapping_add(0x48), m.c.edx)?;
    m.addps(0x2d_ec11, 1, 2)?;
    m.store_ps(0x2d_ec14, 1, m.c.esp.wrapping_add(0x34))?;
    m.load_ps(0x2d_ec19, 0, m.c.ecx)?;
    m.c.eax = m.c.ecx;
    m.store_ps(0x2d_ec1e, 0, m.c.esp.wrapping_add(0x54))?;
    m.load_ps(0x2d_ec23, 0, m.c.ecx.wrapping_add(0x10))?;
    add_flags(m.c, m.c.eax, 0x20);
    m.c.eax = m.c.eax.wrapping_add(0x20);
    push_at(m.c, m.g, 0x2d_ec2a, m.c.eax)?;
    m.c.ecx = m.c.esp.wrapping_add(0x78);
    m.store_ps(0x2d_ec2f, 0, m.c.esp.wrapping_add(0x68))?;
    Ok(call(m.c, m.g, 0x2d_ec34, 0x2d_a450, 0x2d_ec39)?)
}
