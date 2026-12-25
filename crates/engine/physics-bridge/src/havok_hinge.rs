//! The hinge constraint's record, frame validation and Jacobian. Two
//! angular rows align the axes, followed by the ball-and-socket rows.

use crate::callback_abi::{Site, site};
use crate::havok_math::rotate_columns;
use crate::joint_frames::{AxisCheck, Spill, check_axis};
use crate::shape_math::{M, R, Step};

#[cfg(test)]
mod tests;

macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

const BASE_CINFO: u32 = 0x31_b950;
const BASE_UPDATE: u32 = 0x31_b960;
const BASE_GET: u32 = 0x31_b970;
const BASE_CONSTRUCT: u32 = 0x31_bbd0;
const BUILD_HEADER: u32 = 0x31_e770;
const BUILD_ANGULAR: u32 = 0x31_e7b0;
const BUILD_POINTS: u32 = 0x31_f3e0;
const HINGE_VTABLE: u32 = 0x41_490c;
const CONSTRAINT_TYPE: u32 = 0x41_46ec;
const HINGE_UNWIND: u32 = 0x37_5ac8;
const VALID: u32 = 0x31_3cc0;

pub(crate) const CALLEES: [(u32, u32); 7] = [
    (BASE_CINFO, 0),
    (BASE_UPDATE, 4),
    (BASE_GET, 4),
    (BASE_CONSTRUCT, 4),
    (BUILD_HEADER, 0),
    (BUILD_ANGULAR, 0),
    (BUILD_POINTS, 0),
];

pub(crate) const REFERENCES: [u32; 3] = [0x2d_7210, 0x2d_7240, HINGE_UNWIND];

pub(crate) static SITES: [Site; 6] = [
    site(
        0x31_3b30,
        35,
        0x559c909a507ccf9d,
        body!(cinfo),
        &[0x31_3b38],
    ),
    site(
        0x31_3c50,
        59,
        0x095048f5387f2a4a,
        body!(get_cinfo),
        &[0x31_3c5e],
    ),
    site(VALID, 281, 0x83aaf2505b91afb8, body!(valid), &[]),
    site(
        0x31_3de0,
        177,
        0x6af495fd3cc433aa,
        body!(construct),
        &[0x31_3e08, 0x31_3e7c],
    ),
    site(
        0x31_3ea0,
        71,
        0xe5f620a7f137bb10,
        body!(update_cinfo),
        &[0x31_3eae, 0x31_3ee2],
    ),
    // The fingerprint covers the skipped seven-byte alignment NOP.
    site(
        0x31_3ef0,
        413,
        0x88f2e7a60656bef5,
        body!(jacobian),
        &[0x31_3f14, 0x31_4036, 0x31_406d, 0x31_4081],
    ),
];

fn cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_3b30 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x31_3b33, BASE_CINFO, 0x31_3b38);
    }
    let record = m.c.esi;
    m.set_x(0, 0);
    for column in 0..5 {
        m.store_ps(
            0x31_3b3b + column * 4,
            0,
            record.wrapping_add(16 + column * 16),
        )?;
    }
    m.c.eax = record;
    m.c.esi = m.pop(0x31_3b51)?;
    m.ret(0x31_3b52, 0)
}

/// The cinfo getter and updater both call the base-class method first.
fn record_call(m: &mut M, entry: u32, target: u32) -> Step {
    m.push(entry, m.c.esi)?;
    m.push(entry + 1, m.c.edi)?;
    m.c.edi = m.stack(entry + 2, 12)?;
    m.push(entry + 6, m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.call(entry + 9, target, entry + 14)
}

fn get_cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_3c50 {
        return record_call(m, pc, BASE_GET);
    }
    let (body, record) = (m.c.esi, m.c.edi);
    for (column, (from, to)) in [(32, 16), (80, 32), (48, 64), (64, 80), (96, 48)]
        .into_iter()
        .enumerate()
    {
        let load = 0x31_3c5e + column as u32 * 8;
        m.load_ps(load, 0, body.wrapping_add(from))?;
        m.store_ps(load + 4, 0, record.wrapping_add(to))?;
    }
    m.c.edi = m.pop(0x31_3c86)?;
    m.c.esi = m.pop(0x31_3c87)?;
    m.ret(0x31_3c88, 4)
}

const AXES: [AxisCheck; 4] = [
    AxisCheck {
        offset: 48,
        load: 0x31_3ccd,
        mul: 0x31_3cd1,
        sums: [0x31_3ce2, 0x31_3cea],
        store: 0x31_3cee,
        abs: 0x31_3cf6,
        spill: Spill::Eax,
        other: Some((0x31_3cc9, 64)),
    },
    AxisCheck {
        offset: 48,
        load: 0x31_3d07,
        mul: 0x31_3d0b,
        sums: [0x31_3d18, 0x31_3d24],
        store: 0x31_3d28,
        abs: 0x31_3d36,
        spill: Spill::Edx,
        other: None,
    },
    AxisCheck {
        offset: 64,
        load: 0x31_3d45,
        mul: 0x31_3d49,
        sums: [0x31_3d5a, 0x31_3d62],
        store: 0x31_3d66,
        abs: 0x31_3d74,
        spill: Spill::Eax,
        other: None,
    },
    AxisCheck {
        offset: 96,
        load: 0x31_3d8f,
        mul: 0x31_3d93,
        sums: [0x31_3da0, 0x31_3dac],
        store: 0x31_3db0,
        abs: 0x31_3dbe,
        spill: Spill::Ecx,
        other: None,
    },
];

fn valid(m: &mut M, _: u32) -> Step {
    m.frame(VALID)?;
    m.c.esp = m.sub(m.c.esp, 16);
    for axis in &AXES[..3] {
        if !check_axis(m, axis)? {
            m.c.eax = m.arg(0x31_3d83, 8)?;
            m.w8(0x31_3d86, m.c.eax, 0)?;
            return m.leave(0x31_3d89, 4);
        }
    }
    let valid = check_axis(m, &AXES[3])?;
    m.c.eax = m.arg(0x31_3dcb, 8)?;
    if valid {
        m.w8(0x31_3dd0, m.c.eax, 1)?;
        m.leave(0x31_3dd3, 4)
    } else {
        m.w8(0x31_3d86, m.c.eax, 0)?;
        m.leave(0x31_3d89, 4)
    }
}

fn construct(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_3de0 => {
            m.push(pc, u32::MAX)?;
            m.push(0x31_3de2, HINGE_UNWIND)?;
            m.c.eax = m.r32(0x31_3de7, m.c.fs_base)?;
            m.push(0x31_3ded, m.c.eax)?;
            m.w32(0x31_3dee, m.c.fs_base, m.c.esp)?;
            m.push(0x31_3df5, m.c.ecx)?;
            m.push(0x31_3df6, m.c.esi)?;
            m.push(0x31_3df7, m.c.edi)?;
            m.c.edi = m.stack(0x31_3df8, 28)?;
            m.c.esi = m.c.ecx;
            m.push(0x31_3dfe, m.c.edi)?;
            m.w32(0x31_3dff, m.sp(12), m.c.esi)?;
            m.call(0x31_3e03, BASE_CONSTRUCT, 0x31_3e08)
        }
        0x31_3e08 => {
            let (body, record) = (m.c.esi, m.c.edi);
            m.w32(pc, body, HINGE_VTABLE)?;
            m.w32(0x31_3e0e, body.wrapping_add(8), CONSTRAINT_TYPE)?;
            m.test(0);
            m.c.ecx = 0;
            m.w32(0x31_3e17, body.wrapping_add(112), 0)?;
            m.w32(0x31_3e1a, body.wrapping_add(116), 0)?;
            m.c.eax = body.wrapping_add(112);
            for (i, write) in [0x31_3e20, 0x31_3e29, 0x31_3e32, 0x31_3e3b]
                .into_iter()
                .enumerate()
            {
                if i != 0 {
                    m.c.eax = m.add(m.c.eax, 8);
                }
                m.w32(write, m.c.eax.wrapping_add(8), 0)?;
                m.w32(write + 3, m.c.eax.wrapping_add(12), 0)?;
            }
            m.load_ps(0x31_3e41, 0, record.wrapping_add(16))?;
            m.c.eax = m.add(m.c.eax, 8);
            m.c.eax = m.r32(0x31_3e48, body)?;
            m.store_ps(0x31_3e4a, 0, body.wrapping_add(32))?;
            m.load_ps(0x31_3e4e, 0, record.wrapping_add(64))?;
            m.store_ps(0x31_3e52, 0, body.wrapping_add(48))?;
            m.load_ps(0x31_3e56, 0, record.wrapping_add(80))?;
            m.w32(0x31_3e5a, m.sp(20), m.c.ecx)?;
            m.store_ps(0x31_3e5e, 0, body.wrapping_add(64))?;
            m.load_ps(0x31_3e62, 0, record.wrapping_add(32))?;
            m.c.ecx = m.sp(28);
            m.store_ps(0x31_3e6a, 0, body.wrapping_add(80))?;
            m.load_ps(0x31_3e6e, 0, record.wrapping_add(48))?;
            m.push(0x31_3e72, m.c.ecx)?;
            m.c.ecx = body;
            m.store_ps(0x31_3e75, 0, body.wrapping_add(96))?;
            m.call_slot(0x31_3e79, m.c.eax, 28, 0x31_3e7c)
        }
        0x31_3e7c => {
            m.c.ecx = m.stack(pc, 12)?;
            m.c.edi = m.pop(0x31_3e80)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x31_3e83)?;
            m.w32(0x31_3e84, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 16);
            m.ret(0x31_3e8e, 4)
        }
        _ => unreachable!("hinge constructor entry {pc:#x}"),
    }
}

fn update_cinfo(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_3ea0 => record_call(m, pc, BASE_UPDATE),
        0x31_3eae => {
            let (body, record) = (m.c.esi, m.c.edi);
            m.load_ps(pc, 0, record.wrapping_add(16))?;
            m.c.eax = m.r32(0x31_3eb2, body)?;
            m.store_ps(0x31_3eb4, 0, body.wrapping_add(32))?;
            m.load_ps(0x31_3eb8, 0, record.wrapping_add(64))?;
            m.store_ps(0x31_3ebc, 0, body.wrapping_add(48))?;
            m.load_ps(0x31_3ec0, 0, record.wrapping_add(80))?;
            m.store_ps(0x31_3ec4, 0, body.wrapping_add(64))?;
            m.load_ps(0x31_3ec8, 0, record.wrapping_add(32))?;
            m.c.ecx = m.sp(12);
            m.store_ps(0x31_3ed0, 0, body.wrapping_add(80))?;
            m.load_ps(0x31_3ed4, 0, record.wrapping_add(48))?;
            m.push(0x31_3ed8, m.c.ecx)?;
            m.c.ecx = body;
            m.store_ps(0x31_3edb, 0, body.wrapping_add(96))?;
            m.call_slot(0x31_3edf, m.c.eax, 28, 0x31_3ee2)
        }
        0x31_3ee2 => {
            m.c.edi = m.pop(pc)?;
            m.c.esi = m.pop(0x31_3ee3)?;
            m.ret(0x31_3ee4, 4)
        }
        _ => unreachable!("hinge cinfo update entry {pc:#x}"),
    }
}

fn jacobian(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_3ef0 => {
            m.frame(pc)?;
            m.c.esp = m.sub(m.c.esp, 0x84);
            m.c.edx = m.arg(0x31_3efc, 8)?;
            m.push(0x31_3eff, m.c.ebx)?;
            m.push(0x31_3f00, m.c.esi)?;
            m.push(0x31_3f01, m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.arg(0x31_3f04, 12)?;
            m.push(0x31_3f07, 8)?;
            m.c.eax = m.c.esi.wrapping_add(112);
            m.push(0x31_3f0c, m.c.eax)?;
            m.push(0x31_3f0d, m.c.ecx)?;
            m.push(0x31_3f0e, m.c.edx)?;
            m.call(0x31_3f0f, BUILD_HEADER, 0x31_3f14)
        }
        0x31_3f14 => build_first_angular_row(m),
        0x31_4036 => build_second_angular_row(m),
        0x31_406d => {
            m.push(pc, m.c.esi)?;
            m.push(0x31_406e, m.c.edi)?;
            m.c.edx = m.sp(48);
            m.push(0x31_4073, m.c.edx)?;
            m.c.eax = m.sp(132);
            m.push(0x31_407b, m.c.eax)?;
            m.call(0x31_407c, BUILD_POINTS, 0x31_4081)
        }
        0x31_4081 => {
            m.c.esp = m.add(m.c.esp, 40);
            m.c.edi = m.pop(0x31_4084)?;
            m.c.esi = m.pop(0x31_4085)?;
            m.c.ebx = m.pop(0x31_4086)?;
            m.leave(0x31_4087, 8)
        }
        _ => unreachable!("hinge Jacobian entry {pc:#x}"),
    }
}

fn rotate_local_frame(m: &mut M, pc: u32, first_body: bool) -> R {
    let count = if first_body {
        m.c.ebx = 3;
        3
    } else {
        m.c.esi = 2;
        2
    };
    for _ in 0..count {
        m.load_ps(pc, 0, m.c.ecx)?;
        rotate_columns(m, pc + 3, m.c.eax)?;
        m.store_ps(pc + 50, 0, m.c.edx.wrapping_add(m.c.ecx))?;
        m.c.ecx = m.add(m.c.ecx, 16);
        if first_body {
            m.c.ebx = m.dec(m.c.ebx);
        } else {
            m.c.esi = m.dec(m.c.esi);
        }
    }
    Ok(())
}

fn build_first_angular_row(m: &mut M) -> Step {
    // Transform each pivot and its local axes into world space. Apply the
    // motion's translation only to the pivots.
    m.c.eax = m.r32(0x31_3f14, m.c.esi.wrapping_add(16))?;
    m.c.edi = m.r32(0x31_3f17, m.c.esi.wrapping_add(12))?;
    m.w32(0x31_3f1a, m.sp(28), m.c.eax)?;
    m.c.eax = m.r32(0x31_3f1e, m.c.edi.wrapping_add(60))?;
    m.c.ecx = m.c.esi.wrapping_add(32);
    m.c.edx = m.sp(112);
    m.c.esp = m.add(m.c.esp, 16);
    m.c.eax = m.add(m.c.eax, 128);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    rotate_local_frame(m, 0x31_3f40, true)?;

    m.c.ecx = m.r32(0x31_3f7c, m.c.edi.wrapping_add(60))?;
    m.load_ps(0x31_3f7f, 0, m.c.ecx.wrapping_add(176))?;
    m.load_ps(0x31_3f86, 1, m.sp(96))?;
    m.c.edi = m.stack(0x31_3f8b, 12)?;
    m.addps(0x31_3f8f, 1, 0)?;
    m.store_ps(0x31_3f92, 1, m.sp(96))?;
    m.c.eax = m.r32(0x31_3f97, m.c.edi.wrapping_add(60))?;
    m.c.ecx = m.c.esi.wrapping_add(80);
    m.c.edx = m.sp(16);
    m.c.eax = m.add(m.c.eax, 128);
    m.c.edx = m.sub(m.c.edx, m.c.ecx);
    rotate_local_frame(m, 0x31_3fb0, false)?;

    m.c.edx = m.r32(0x31_3fec, m.c.edi.wrapping_add(60))?;
    m.load_ps(0x31_3fef, 0, m.c.edx.wrapping_add(176))?;
    m.load_ps(0x31_3ff6, 1, m.sp(16))?;
    m.c.esi = m.arg(0x31_3ffb, 12)?;
    m.c.edi = m.arg(0x31_3ffe, 8)?;
    m.addps(0x31_4001, 1, 0)?;
    m.load_ps(0x31_4004, 0, m.sp(112))?;
    m.store_ps(0x31_4009, 0, m.sp(80))?;
    m.load_ps(0x31_400e, 0, m.sp(128))?;
    m.push(0x31_4016, m.c.esi)?;
    m.c.eax = m.sp(52);
    m.store_ps(0x31_401b, 0, m.sp(52))?;
    m.load_ps(0x31_4020, 0, m.sp(36))?;
    m.push(0x31_4025, m.c.edi)?;
    m.push(0x31_4026, m.c.eax)?;
    m.store_ps(0x31_4027, 1, m.sp(28))?;
    m.store_ps(0x31_402c, 0, m.sp(76))?;
    m.call(0x31_4031, BUILD_ANGULAR, 0x31_4036)
}

fn build_second_angular_row(m: &mut M) -> Step {
    // Use the opposite B axis with the perpendicular A axis for the
    // second row, while preserving the original row's frame storage.
    m.load_ps(0x31_4036, 0, m.sp(140))?;
    m.load_ps(0x31_403e, 1, m.sp(44))?;
    m.store_ps(0x31_4043, 0, m.sp(92))?;
    m.load_ps(0x31_4048, 0, m.sp(124))?;
    m.push(0x31_404d, m.c.esi)?;
    m.store_ps(0x31_404e, 0, m.sp(64))?;
    m.load_ps(0x31_4053, 0, 0x41_24a0)?;
    m.c.ecx = m.sp(64);
    m.push(0x31_405e, m.c.edi)?;
    m.xorps(1, m.x(0));
    m.push(0x31_4062, m.c.ecx)?;
    m.store_ps(0x31_4063, 1, m.sp(88))?;
    m.call(0x31_4068, BUILD_ANGULAR, 0x31_406d)
}
