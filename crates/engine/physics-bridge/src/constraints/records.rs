//! The `Cinfo` records and the small routines that fill memory and return.

use super::{
    BASE_CINFO_CTOR, CONSTRAINT_GET_CINFO, CONSTRAINT_UPDATE, DEACTIVATOR_CINFO_BASE,
    RAGDOLL_UPDATE,
};
use crate::shape_math::{M, R, Step};

/// `[to + offset] = [from + offset]` through `edx`, the load at `pc`.
fn through_edx(m: &mut M, from: (u32, u32), to: (u32, u32)) -> R {
    m.c.edx = m.r32(from.0, from.1)?;
    m.w32(to.0, to.1, m.c.edx)
}

pub(super) fn constraint_cinfo(m: &mut M, _: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.c.ecx = 0;
    m.test(0);
    m.w32(0x31_9284, m.c.eax, 0)?;
    m.w32(0x31_9286, m.c.eax.wrapping_add(4), 0)?;
    m.w32(0x31_9289, m.c.eax.wrapping_add(8), 0)?;
    m.ret(0x31_928c, 0)
}

pub(super) fn update_from_cinfo(m: &mut M, _: u32) -> Step {
    m.c.eax = m.stack(0x31_b960, 4)?;
    m.c.edx = m.r32(0x31_b964, m.c.eax.wrapping_add(8))?;
    m.w32(0x31_b967, m.c.ecx.wrapping_add(0x18), m.c.edx)?;
    m.ret(0x31_b96a, 4)
}

pub(super) fn get_cinfo(m: &mut M, _: u32) -> Step {
    m.c.edx = m.r32(0x31_b970, m.c.ecx.wrapping_add(0xc))?;
    m.c.eax = m.stack(0x31_b973, 4)?;
    m.w32(0x31_b977, m.c.eax, m.c.edx)?;
    through_edx(
        m,
        (0x31_b979, m.c.ecx.wrapping_add(0x10)),
        (0x31_b97c, m.c.eax.wrapping_add(4)),
    )?;
    m.c.ecx = m.r32(0x31_b97f, m.c.ecx.wrapping_add(0x18))?;
    m.w32(0x31_b982, m.c.eax.wrapping_add(8), m.c.ecx)?;
    m.ret(0x31_b985, 4)
}

pub(super) fn get_deactivator_cinfo(m: &mut M, _: u32) -> Step {
    let body = m.c.ecx;
    m.c.edx = m.r32(0x31_4450, body.wrapping_add(0x50))?;
    m.c.eax = m.stack(0x31_4453, 4)?;
    let out = m.c.eax;
    m.w32(0x31_4457, out.wrapping_add(4), m.c.edx)?;
    for (load, store, offset) in [
        (0x31_445a, 0x31_445d, 4),
        (0x31_4460, 0x31_4463, 8),
        (0x31_4466, 0x31_4469, 0xc),
    ] {
        through_edx(
            m,
            (load, body.wrapping_add(0x50 + offset)),
            (store, out.wrapping_add(4 + offset)),
        )?;
    }
    m.c.ecx = m.r32(0x31_446c, body.wrapping_add(8))?;
    m.w32(0x31_446f, out, m.c.ecx)?;
    m.ret(0x31_4471, 4)
}

pub(super) fn update_deactivator_from_cinfo(m: &mut M, _: u32) -> Step {
    m.c.eax = m.stack(0x31_4480, 4)?;
    let (cinfo, body) = (m.c.eax, m.c.ecx);
    for (load, store, offset) in [
        (0x31_4484, 0x31_4487, 0),
        (0x31_448a, 0x31_448d, 4),
        (0x31_4490, 0x31_4493, 8),
        (0x31_4496, 0x31_4499, 0xc),
    ] {
        through_edx(
            m,
            (load, cinfo.wrapping_add(4 + offset)),
            (store, body.wrapping_add(0x50 + offset)),
        )?;
    }
    m.c.eax = m.r32(0x31_449c, cinfo)?;
    m.w32(0x31_449e, body.wrapping_add(8), m.c.eax)?;
    m.ret(0x31_44a1, 4)
}

/// The six vectors of the ragdoll's cinfo, as `(cinfo, constraint)` offsets
/// in the order both copies visit them.
const FRAMES: [(u32, u32); 6] = [
    (0x10, 0x20),
    (0x20, 0x50),
    (0x50, 0x40),
    (0x60, 0x70),
    (0x30, 0x30),
    (0x40, 0x60),
];

pub(super) fn update_from_ragdoll_cinfo(m: &mut M, _: u32) -> Step {
    m.c.eax = m.stack(0x31_2a30, 4)?;
    let (cinfo, body) = (m.c.eax, m.c.ecx);
    let pcs = [
        (0x31_2a34, 0x31_2a38),
        (0x31_2a3c, 0x31_2a40),
        (0x31_2a44, 0x31_2a48),
        (0x31_2a4c, 0x31_2a50),
        (0x31_2a54, 0x31_2a58),
        (0x31_2a5c, 0x31_2a60),
    ];
    for ((from, to), (load, store)) in FRAMES.into_iter().zip(pcs) {
        m.load_ps(load, 0, cinfo.wrapping_add(from))?;
        m.store_ps(store, 0, body.wrapping_add(to))?;
    }
    for (load, store, offset) in [
        (0x31_2a64, 0x31_2a67, 0),
        (0x31_2a6d, 0x31_2a70, 4),
        (0x31_2a76, 0x31_2a79, 8),
        (0x31_2a7f, 0x31_2a82, 0xc),
        (0x31_2a88, 0x31_2a8e, 0x10),
    ] {
        through_edx(
            m,
            (load, cinfo.wrapping_add(0x70 + offset)),
            (store, body.wrapping_add(0x80 + offset)),
        )?;
    }
    m.c.eax = m.r32(0x31_2a94, cinfo.wrapping_add(0x84))?;
    m.w32(0x31_2a9a, body.wrapping_add(0x94), m.c.eax)?;
    m.ret(0x31_2aa0, 4)
}

pub(super) fn get_ragdoll_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_2ab0 {
        m.push(pc, m.c.esi)?;
        m.push(0x31_2ab1, m.c.edi)?;
        m.c.edi = m.stack(0x31_2ab2, 0xc)?;
        m.push(0x31_2ab6, m.c.edi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x31_2ab9, CONSTRAINT_GET_CINFO, 0x31_2abe);
    }
    let (body, cinfo) = (m.c.esi, m.c.edi);
    let pcs = [
        (0x31_2abe, 0x31_2ac2),
        (0x31_2ac6, 0x31_2aca),
        (0x31_2ace, 0x31_2ad2),
        (0x31_2ad6, 0x31_2ada),
        (0x31_2ade, 0x31_2ae2),
        (0x31_2ae6, 0x31_2aea),
    ];
    for ((to, from), (load, store)) in FRAMES.into_iter().zip(pcs) {
        m.load_ps(load, 0, body.wrapping_add(from))?;
        m.store_ps(store, 0, cinfo.wrapping_add(to))?;
    }
    for (load, store, offset) in [
        (0x31_2aee, 0x31_2af4, 0),
        (0x31_2af7, 0x31_2afd, 4),
        (0x31_2b00, 0x31_2b06, 8),
        (0x31_2b09, 0x31_2b0f, 0xc),
        (0x31_2b12, 0x31_2b18, 0x10),
        (0x31_2b1e, 0x31_2b24, 0x14),
    ] {
        let value = m.r32(load, body.wrapping_add(0x80 + offset))?;
        // The copy rotates through eax, ecx and edx.
        match offset % 0xc {
            0 => m.c.eax = value,
            4 => m.c.ecx = value,
            _ => m.c.edx = value,
        }
        m.w32(store, cinfo.wrapping_add(0x70 + offset), value)?;
    }
    m.c.edi = m.pop(0x31_2b2a)?;
    m.c.esi = m.pop(0x31_2b2b)?;
    m.ret(0x31_2b2c, 4)
}

pub(super) fn update_ragdoll_from_cinfo(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_2de0 => {
            m.push(pc, m.c.esi)?;
            m.push(0x31_2de1, m.c.edi)?;
            m.c.edi = m.stack(0x31_2de2, 0xc)?;
            m.push(0x31_2de6, m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.call(0x31_2de9, CONSTRAINT_UPDATE, 0x31_2dee)
        }
        0x31_2dee => {
            m.push(pc, m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x31_2df1, RAGDOLL_UPDATE, 0x31_2df6)
        }
        _ => {
            m.c.edi = m.pop(0x31_2df6)?;
            m.c.esi = m.pop(0x31_2df7)?;
            m.ret(0x31_2df8, 4)
        }
    }
}

/// `hkRagdollConstraintCinfo`: zero frames and the default limits.
pub(super) fn ragdoll_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_2920 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x31_2923, BASE_CINFO_CTOR, 0x31_2928);
    }
    let cinfo = m.c.esi;
    m.set_x(0, 0);
    for (pc, offset) in [
        (0x31_292b, 0x10),
        (0x31_292f, 0x20),
        (0x31_2933, 0x30),
        (0x31_2937, 0x40),
        (0x31_293b, 0x50),
        (0x31_293f, 0x60),
    ] {
        m.store_ps(pc, 0, cinfo.wrapping_add(offset))?;
    }
    for (pc, offset, value) in [
        (0x31_2943, 0x70, 0x3f80_0000),
        (0x31_294a, 0x74, 0xbccc_cccd),
        (0x31_2951, 0x78, 0x3ccc_cccd),
        (0x31_2958, 0x7c, 0xbf06_0aa6),
        (0x31_295f, 0x80, 0x3f06_0aa6),
        (0x31_2969, 0x84, 0),
    ] {
        m.w32(pc, cinfo.wrapping_add(offset), value)?;
    }
    m.c.eax = cinfo;
    m.c.esi = m.pop(0x31_2975)?;
    m.ret(0x31_2976, 0)
}

/// `hkSpatialRigidBodyDeactivatorCinfo`.
pub(super) fn deactivator_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4320 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x31_4323, DEACTIVATOR_CINFO_BASE, 0x31_4328);
    }
    let cinfo = m.c.esi;
    for (pc, offset, value) in [
        (0x31_4328, 0, 0xbf80_0000),
        (0x31_432e, 4, 0x3c23_d70a),
        (0x31_4335, 8, 0x3ba3_d70a),
        (0x31_433c, 0xc, 0x3dcc_cccd),
        (0x31_4343, 0x10, 0x3e4c_cccd),
    ] {
        m.w32(pc, cinfo.wrapping_add(offset), value)?;
    }
    m.c.eax = cinfo;
    m.c.esi = m.pop(0x31_434c)?;
    m.ret(0x31_434d, 0)
}

/// Reports the Jacobian sizes; a friction torque adds the friction rows.
pub(super) fn constraint_info(m: &mut M, _: u32) -> Step {
    m.c.edx = m.stack(0x31_2b30, 4)?;
    let out = m.c.edx;
    m.fld(0x31_2b34, 0x105, 0x45_dbd8)?;
    m.w32(0x31_2b3a, out, 0)?;
    m.w32(0x31_2b40, out.wrapping_add(8), 0x54)?;
    m.w32(0x31_2b47, out.wrapping_add(4), 0xf0)?;
    m.w32(0x31_2b4e, out.wrapping_add(0xc), 6)?;
    m.fld(0x31_2b55, 0x181, m.c.ecx.wrapping_add(0x94))?;
    m.fucompp(0x31_2b5b)?;
    m.fnstsw();
    m.test_ah(0x44);
    if m.parity() {
        m.w32(0x31_2b64, out.wrapping_add(8), 0x6c)?;
        m.w32(0x31_2b6b, out.wrapping_add(4), 0x150)?;
        m.w32(0x31_2b72, out.wrapping_add(0xc), 9)?;
    }
    m.ret(0x31_2b79, 4)
}

pub(super) fn init_header(m: &mut M, _: u32) -> Step {
    m.c.eax = m.stack(0x31_f5e0, 4)?;
    m.c.edx = m.r32(0x31_f5e4, m.c.eax)?;
    m.c.ecx = m.stack(0x31_f5e6, 8)?;
    m.push(0x31_f5ea, m.c.esi)?;
    m.c.esi = m.r32(0x31_f5eb, m.c.eax.wrapping_add(4))?;
    let stream = m.c.ecx;
    m.c.eax = m.r32(0x31_f5ee, stream.wrapping_add(4))?;
    m.push(0x31_f5f1, m.c.edi)?;
    m.c.edi = m.r32(0x31_f5f2, stream)?;
    let row = m.c.eax;
    m.w32(0x31_f5f4, row.wrapping_add(0xc), m.c.edx)?;
    m.c.edx = 0;
    m.test(0);
    m.w32(0x31_f5f9, row.wrapping_add(0x10), m.c.esi)?;
    m.w32(0x31_f5fc, row.wrapping_add(4), m.c.edi)?;
    m.w32(0x31_f5ff, row, 0x1_1801)?;
    m.w32(0x31_f605, row.wrapping_add(8), 0)?;
    m.w32(0x31_f608, row.wrapping_add(0x14), 0)?;
    m.c.eax = m.add(row, 0x18);
    m.c.edi = m.pop(0x31_f60e)?;
    m.w32(0x31_f60f, stream.wrapping_add(4), m.c.eax)?;
    m.c.esi = m.pop(0x31_f612)?;
    m.ret(0x31_f613, 0)
}

/// `hkConstraintAddCallback`: appends a callback record to the schema.
pub(super) fn add_callback(m: &mut M, _: u32) -> Step {
    m.c.edx = m.stack(0x32_0290, 8)?;
    m.c.ecx = m.stack(0x32_0294, 0x10)?;
    let stream = m.c.ecx;
    m.c.eax = m.r32(0x32_0298, stream.wrapping_add(4))?;
    m.push(0x32_029b, m.c.esi)?;
    m.c.esi = m.shl(m.c.edx.wrapping_add(8), 8);
    m.c.esi = m.or(m.c.esi, 0x2_000e);
    m.w32(0x32_02a8, m.c.eax, m.c.esi)?;
    m.c.esi = m.stack(0x32_02aa, 8)?;
    m.w32(0x32_02ae, m.c.eax.wrapping_add(4), m.c.esi)?;
    m.c.eax = m.add(m.c.eax, 8);
    m.c.edx = m.add(m.c.edx, m.c.eax);
    m.w32(0x32_02b6, stream.wrapping_add(4), m.c.edx)?;
    m.c.esi = m.pop(0x32_02b9)?;
    m.ret(0x32_02ba, 0)
}
