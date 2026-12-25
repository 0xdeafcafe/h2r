//! Prismatic joint records and Jacobian. The Jacobian locks relative
//! orientation, constrains the two axes perpendicular to the slide, and
//! emits a limit and optional friction along the slide axis.

use crate::callback_abi::{Site, site};
use crate::joint_frames::{AxisCheck, Spill, check_axis};
use crate::shape_math::{M, R, Step};

mod rows;

#[cfg(test)]
mod tests;

macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

const TRANSFORM_POSITION: u32 = 0x2d_a610;
const ROTATE_DIRECTION: u32 = 0x2d_a6e0;
const MULTIPLY_MATRICES: u32 = 0x2d_a8c0;
const CCI_UPDATE: u32 = 0x31_4cd0;
const VALID: u32 = 0x31_4e00;
const BASE_CINFO: u32 = 0x31_b950;
const BASE_UPDATE: u32 = 0x31_b960;
const BASE_GET: u32 = 0x31_b970;
const BASE_CONSTRUCT: u32 = 0x31_bbd0;
const BUILD_HEADER: u32 = 0x31_e770;
const BUILD_ANGULAR: u32 = 0x31_e7b0;
const BUILD_FRICTION: u32 = 0x31_ea90;
const BUILD_LINEAR: u32 = 0x31_ec30;
const BUILD_LIMIT: u32 = 0x31_ee10;
const VTABLE: u32 = 0x41_4ca4;
const CONSTRAINT_TYPE: u32 = 0x41_46ec;
const CONSTRUCT_UNWIND: u32 = 0x37_5c08;

pub(crate) const CALLEES: [(u32, u32); 13] = [
    (TRANSFORM_POSITION, 8),
    (ROTATE_DIRECTION, 8),
    (MULTIPLY_MATRICES, 8),
    (CCI_UPDATE, 4),
    (BASE_CINFO, 0),
    (BASE_UPDATE, 4),
    (BASE_GET, 4),
    (BASE_CONSTRUCT, 4),
    (BUILD_HEADER, 0),
    (BUILD_ANGULAR, 0),
    (BUILD_FRICTION, 0),
    (BUILD_LINEAR, 0),
    (BUILD_LIMIT, 0),
];

pub(crate) const REFERENCES: [u32; 3] = [0x2d_7210, 0x2d_7240, CONSTRUCT_UNWIND];

pub(crate) static SITES: [Site; 7] = [
    site(
        0x31_4bb0,
        97,
        0xb5f4ea47239de815,
        body!(cinfo),
        &[0x31_4bb8],
    ),
    site(
        CCI_UPDATE,
        126,
        0xc8db9e5f11b45a03,
        body!(update_cci),
        &[0x31_4d4b],
    ),
    site(
        0x31_4d50,
        128,
        0xfb9d50623f4d8746,
        body!(get_cinfo),
        &[0x31_4d5e],
    ),
    site(VALID, 238, 0x62c32a9ea59312c9, body!(valid), &[]),
    site(
        0x31_4ef0,
        156,
        0x82e21530dc3db555,
        body!(construct),
        &[0x31_4f18, 0x31_4f77],
    ),
    site(
        0x31_4fa0,
        27,
        0x76e9d69fb86f40b1,
        body!(update),
        &[0x31_4fae, 0x31_4fb6],
    ),
    site(
        0x31_4fc0,
        690,
        0xa93ca664634dd910,
        body!(rows::build),
        &[
            0x31_4fe7, 0x31_501d, 0x31_5056, 0x31_5089, 0x31_50b8, 0x31_50d5, 0x31_50f2, 0x31_510c,
            0x31_5171, 0x31_517d, 0x31_51c0, 0x31_5213, 0x31_5266,
        ],
    ),
];

fn cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4bb0 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x31_4bb3, BASE_CINFO, 0x31_4bb8);
    }

    let record = m.c.esi;
    m.set_x(0, 0);
    for column in 0..8 {
        m.store_ps(
            0x31_4bbb + column * 4,
            0,
            record.wrapping_add(16 + column * 16),
        )?;
    }
    m.c.eax = 1.0f32.to_bits();
    // The local basis starts as identity, with unbounded limits.
    for (pc, offset) in [(0x31_4be3, 96), (0x31_4be6, 116), (0x31_4be9, 136)] {
        m.w32(pc, record.wrapping_add(offset), m.c.eax)?;
    }
    m.w32(0x31_4bef, record.wrapping_add(144), f32::MIN.to_bits())?;
    m.w32(0x31_4bf9, record.wrapping_add(148), f32::MAX.to_bits())?;
    m.w32(0x31_4c03, record.wrapping_add(152), 0)?;
    m.c.eax = record;
    m.c.esi = m.pop(0x31_4c0f)?;
    m.ret(0x31_4c10, 0)
}

/// Four consecutive packed values that use the same eight-byte load/store
/// spacing. The larger-displacement fields follow separately.
fn copy_four(m: &mut M, pc: u32, from: u32, to: u32) -> R {
    for column in 0..4 {
        let load = pc + column * 8;
        let offset = column * 16;
        m.load_ps(load, 0, from.wrapping_add(offset))?;
        m.store_ps(load + 4, 0, to.wrapping_add(offset))?;
    }
    Ok(())
}

fn update_cci(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4d4b {
        return m.ret(pc, 4);
    }

    m.c.eax = m.stack(CCI_UPDATE, 4)?;
    let (body, record) = (m.c.ecx, m.c.eax);
    copy_four(m, 0x31_4cd4, record.wrapping_add(16), body.wrapping_add(32))?;
    m.c.edx = m.r32(0x31_4cf4, record.wrapping_add(144))?;
    m.w32(0x31_4cfa, body.wrapping_add(160), m.c.edx)?;
    m.c.edx = m.r32(0x31_4d00, record.wrapping_add(148))?;
    m.w32(0x31_4d06, body.wrapping_add(164), m.c.edx)?;
    for (load, store, from, to) in [
        (0x31_4d0c, 0x31_4d10, 80, 96),
        (0x31_4d14, 0x31_4d18, 96, 112),
        (0x31_4d1c, 0x31_4d20, 112, 128),
        (0x31_4d27, 0x31_4d2e, 128, 144),
    ] {
        m.load_ps(load, 0, record.wrapping_add(from))?;
        m.store_ps(store, 0, body.wrapping_add(to))?;
    }
    m.c.eax = m.r32(0x31_4d35, record.wrapping_add(152))?;
    m.c.edx = m.r32(0x31_4d3b, body)?;
    m.w32(0x31_4d3d, body.wrapping_add(168), m.c.eax)?;
    m.c.eax = m.sp(4);
    m.push(0x31_4d47, m.c.eax)?;
    m.call_slot(0x31_4d48, m.c.edx, 28, 0x31_4d4b)
}

fn record_call(m: &mut M, pc: u32, target: u32) -> Step {
    m.push(pc, m.c.esi)?;
    m.push(pc + 1, m.c.edi)?;
    m.c.edi = m.stack(pc + 2, 12)?;
    m.push(pc + 6, m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.call(pc + 9, target, pc + 14)
}

fn get_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_4d50 {
        return record_call(m, pc, BASE_GET);
    }

    let (body, record) = (m.c.esi, m.c.edi);
    copy_four(m, 0x31_4d5e, body.wrapping_add(32), record.wrapping_add(16))?;
    m.c.eax = m.r32(0x31_4d7e, body.wrapping_add(160))?;
    m.w32(0x31_4d84, record.wrapping_add(144), m.c.eax)?;
    m.c.ecx = m.r32(0x31_4d8a, body.wrapping_add(164))?;
    m.w32(0x31_4d90, record.wrapping_add(148), m.c.ecx)?;
    for (load, store, from, to) in [
        (0x31_4d96, 0x31_4d9a, 96, 80),
        (0x31_4d9e, 0x31_4da2, 112, 96),
        (0x31_4da6, 0x31_4dad, 128, 112),
        (0x31_4db1, 0x31_4db8, 144, 128),
    ] {
        m.load_ps(load, 0, body.wrapping_add(from))?;
        m.store_ps(store, 0, record.wrapping_add(to))?;
    }
    m.c.edx = m.r32(0x31_4dbf, body.wrapping_add(168))?;
    m.w32(0x31_4dc5, record.wrapping_add(152), m.c.edx)?;
    m.c.edi = m.pop(0x31_4dcb)?;
    m.c.esi = m.pop(0x31_4dcc)?;
    m.ret(0x31_4dcd, 4)
}

const AXES: [AxisCheck; 3] = [
    AxisCheck {
        offset: 80,
        load: 0x31_4e0d,
        mul: 0x31_4e11,
        sums: [0x31_4e22, 0x31_4e2a],
        store: 0x31_4e2e,
        abs: 0x31_4e36,
        spill: Spill::Eax,
        other: Some((0x31_4e09, 96)),
    },
    AxisCheck {
        offset: 96,
        load: 0x31_4e47,
        mul: 0x31_4e4b,
        sums: [0x31_4e58, 0x31_4e64],
        store: 0x31_4e68,
        abs: 0x31_4e76,
        spill: Spill::Edx,
        other: None,
    },
    AxisCheck {
        offset: 80,
        load: 0x31_4e85,
        mul: 0x31_4e89,
        sums: [0x31_4e9a, 0x31_4ea2],
        store: 0x31_4ea6,
        abs: 0x31_4eb4,
        spill: Spill::Eax,
        other: None,
    },
];

fn valid(m: &mut M, _: u32) -> Step {
    m.frame(VALID)?;
    m.c.esp = m.sub(m.c.esp, 16);
    for axis in &AXES {
        if !check_axis(m, axis)? {
            m.c.eax = m.arg(0x31_4ec3, 8)?;
            m.w8(0x31_4ec6, m.c.eax, 0)?;
            return m.leave(0x31_4ec9, 4);
        }
    }

    m.fld(0x31_4ecf, 0x181, m.c.ecx.wrapping_add(160))?;
    m.fcomp(0x31_4ed5, 0x099, m.c.ecx.wrapping_add(164))?;
    let ordered = m.status_any(0x41);
    m.c.eax = m.arg(0x31_4ee0, 8)?;
    if ordered {
        m.w8(0x31_4ee5, m.c.eax, 1)?;
        m.leave(0x31_4ee8, 4)
    } else {
        m.w8(0x31_4ec6, m.c.eax, 0)?;
        m.leave(0x31_4ec9, 4)
    }
}

fn construct(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_4ef0 => {
            m.push(pc, u32::MAX)?;
            m.push(0x31_4ef2, CONSTRUCT_UNWIND)?;
            m.c.eax = m.r32(0x31_4ef7, m.c.fs_base)?;
            m.push(0x31_4efd, m.c.eax)?;
            m.w32(0x31_4efe, m.c.fs_base, m.c.esp)?;
            m.push(0x31_4f05, m.c.ecx)?;
            m.push(0x31_4f06, m.c.esi)?;
            m.push(0x31_4f07, m.c.edi)?;
            m.c.edi = m.stack(0x31_4f08, 28)?;
            m.c.esi = m.c.ecx;
            m.push(0x31_4f0e, m.c.edi)?;
            m.w32(0x31_4f0f, m.sp(12), m.c.esi)?;
            m.call(0x31_4f13, BASE_CONSTRUCT, 0x31_4f18)
        }
        0x31_4f18 => {
            let body = m.c.esi;
            m.test(0);
            m.c.ecx = 0;
            m.w32(0x31_4f1a, body, VTABLE)?;
            m.w32(0x31_4f20, body.wrapping_add(8), CONSTRAINT_TYPE)?;
            m.w32(0x31_4f27, body.wrapping_add(172), 0)?;
            m.w32(0x31_4f2d, body.wrapping_add(176), 0)?;
            m.c.eax = body.wrapping_add(172);
            m.w32(0x31_4f39, m.c.eax.wrapping_add(8), 0)?;
            m.w32(0x31_4f3c, m.c.eax.wrapping_add(12), 0)?;
            m.c.eax = m.add(m.c.eax, 8);
            m.w32(0x31_4f42, m.c.eax.wrapping_add(8), 0)?;
            m.w32(0x31_4f45, m.c.eax.wrapping_add(12), 0)?;
            m.c.eax = m.add(m.c.eax, 8);
            for (write, clear_frame_state) in [
                (0x31_4f4e, false),
                (0x31_4f56, false),
                (0x31_4f5e, false),
                (0x31_4f6a, true),
            ] {
                m.c.eax = m.add(m.c.eax, 8);
                if clear_frame_state {
                    m.w32(0x31_4f66, m.sp(20), 0)?;
                }
                m.w32(write, m.c.eax, 0)?;
                m.w32(write + 2, m.c.eax.wrapping_add(4), 0)?;
            }
            m.push(0x31_4f6f, m.c.edi)?;
            m.c.ecx = body;
            m.call(0x31_4f72, CCI_UPDATE, 0x31_4f77)
        }
        0x31_4f77 => {
            m.c.ecx = m.stack(pc, 12)?;
            m.c.edi = m.pop(0x31_4f7b)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x31_4f7e)?;
            m.w32(0x31_4f7f, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 16);
            m.ret(0x31_4f89, 4)
        }
        _ => unreachable!("prismatic constructor entry {pc:#x}"),
    }
}

fn update(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_4fa0 => record_call(m, pc, BASE_UPDATE),
        0x31_4fae => {
            m.push(pc, m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x31_4fb1, CCI_UPDATE, 0x31_4fb6)
        }
        0x31_4fb6 => {
            m.c.edi = m.pop(pc)?;
            m.c.esi = m.pop(0x31_4fb7)?;
            m.ret(0x31_4fb8, 4)
        }
        _ => unreachable!("prismatic cinfo update entry {pc:#x}"),
    }
}
