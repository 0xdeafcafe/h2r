//! Limited hinge cinfo, frame validation and Jacobian. In addition to
//! keeping the pivots and axes together, it tracks a continuous hinge
//! angle and optionally builds a friction row about that axis.

use crate::callback_abi::{Site, site};
use crate::joint_frames::{AxisCheck, Spill, check_axis};
use crate::shape_math::{M, Step};
use x87::abi::{arith_op, unary_op};

mod rows;

#[cfg(test)]
mod tests;

macro_rules! body {
    ($body:path) => {
        |pc, cpu, mem| crate::shape_math::run($body, pc, cpu, mem)
    };
}

const CCI_UPDATE: u32 = 0x31_3420;
const VALID: u32 = 0x31_35f0;
const BASE_CINFO: u32 = 0x31_b950;
const BASE_UPDATE: u32 = 0x31_b960;
const BASE_GET: u32 = 0x31_b970;
const BASE_CONSTRUCT: u32 = 0x31_bbd0;
const BUILD_HEADER: u32 = 0x31_e770;
const BUILD_ANGULAR: u32 = 0x31_e7b0;
const BUILD_FRICTION: u32 = 0x31_e900;
const BUILD_LIMIT: u32 = 0x31_f000;
const BUILD_POINTS: u32 = 0x31_f3e0;
const ATAN2: u32 = 0x37_25e0;
const VTABLE: u32 = 0x41_4860;
const CONSTRAINT_TYPE: u32 = 0x41_46ec;
const CONSTRUCT_UNWIND: u32 = 0x37_5a68;
const ZERO: u32 = 0x45_dbd8;
const TURN: u32 = 0x41_23e8;

pub(crate) const CALLEES: [(u32, u32); 11] = [
    (CCI_UPDATE, 4),
    (BASE_CINFO, 0),
    (BASE_UPDATE, 4),
    (BASE_GET, 4),
    (BASE_CONSTRUCT, 4),
    (BUILD_HEADER, 0),
    (BUILD_ANGULAR, 0),
    (BUILD_FRICTION, 0),
    (BUILD_LIMIT, 0),
    (BUILD_POINTS, 0),
    (ATAN2, 0),
];

pub(crate) const REFERENCES: [u32; 3] = [0x2d_7210, 0x2d_7240, CONSTRUCT_UNWIND];

pub(crate) static SITES: [Site; 7] = [
    site(
        0x31_3320,
        73,
        0x8bf698a91df7dbe8,
        body!(cinfo),
        &[0x31_3328],
    ),
    site(
        CCI_UPDATE,
        122,
        0x5deb1c11e8869209,
        body!(update_cci),
        &[0x31_3497],
    ),
    site(
        0x31_34a0,
        114,
        0xaca0787d8199c086,
        body!(get_cinfo),
        &[0x31_34ae],
    ),
    site(
        0x31_3550,
        156,
        0xf24b03c993010be2,
        body!(construct),
        &[0x31_3578, 0x31_35d7],
    ),
    site(VALID, 499, 0x2c656c1897763e70, body!(valid), &[]),
    site(
        0x31_37f0,
        27,
        0xd1087f10b7590444,
        body!(update),
        &[0x31_37fe, 0x31_3806],
    ),
    site(
        0x31_3810,
        746,
        0x283e7c1cca2d8e67,
        body!(rows::build),
        &[
            0x31_3837, 0x31_3954, 0x31_398e, 0x31_3a3d, 0x31_3a92, 0x31_3aa6, 0x31_3aee,
        ],
    ),
];

fn cinfo(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_3320 {
        m.push(pc, m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(0x31_3323, BASE_CINFO, 0x31_3328);
    }

    let record = m.c.esi;
    m.set_x(0, 0);
    for column in 0..7 {
        m.store_ps(
            0x31_332b + column * 4,
            0,
            record.wrapping_add(16 + column * 16),
        )?;
    }
    m.w32(
        0x31_3347,
        record.wrapping_add(128),
        (-std::f32::consts::PI).to_bits(),
    )?;
    m.w32(
        0x31_3351,
        record.wrapping_add(132),
        std::f32::consts::PI.to_bits(),
    )?;
    m.w32(0x31_335b, record.wrapping_add(136), 0)?;
    m.c.eax = record;
    m.c.esi = m.pop(0x31_3367)?;
    m.ret(0x31_3368, 0)
}

/// The compact cinfo orders the A and B pivots before their frame axes.
/// Each pair gives the cinfo and constraint offsets of a packed value.
const FRAME_FIELDS: [(u32, u32); 7] = [
    (16, 32),
    (48, 48),
    (80, 64),
    (96, 80),
    (32, 96),
    (64, 112),
    (112, 128),
];

fn update_cci(m: &mut M, pc: u32) -> Step {
    if pc == 0x31_3497 {
        return m.ret(pc, 4);
    }

    m.c.eax = m.stack(CCI_UPDATE, 4)?;
    let (body, record) = (m.c.ecx, m.c.eax);
    for i in 0..3 {
        let load = 0x31_3424 + i * 12;
        m.c.edx = m.r32(load, record.wrapping_add(128 + i * 4))?;
        m.w32(load + 6, body.wrapping_add(200 + i * 4), m.c.edx)?;
    }
    for (i, (from, to)) in FRAME_FIELDS[..6].iter().copied().enumerate() {
        let load = 0x31_3448 + i as u32 * 8;
        m.load_ps(load, 0, record.wrapping_add(from))?;
        m.store_ps(load + 4, 0, body.wrapping_add(to))?;
    }
    m.load_ps(0x31_3478, 0, record.wrapping_add(112))?;
    m.c.eax = m.r32(0x31_347c, body)?;
    m.c.edx = m.sp(4);
    m.push(0x31_3482, m.c.edx)?;
    m.store_ps(0x31_3483, 0, body.wrapping_add(128))?;
    m.w32(0x31_348a, body.wrapping_add(212), 0)?;
    m.call_slot(0x31_3494, m.c.eax, 28, 0x31_3497)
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
    if pc == 0x31_34a0 {
        return record_call(m, pc, BASE_GET);
    }

    let (body, record) = (m.c.esi, m.c.edi);
    for (i, field) in [0, 4, 1, 5, 2, 3].into_iter().enumerate() {
        let (to, from) = FRAME_FIELDS[field];
        let load = 0x31_34ae + i as u32 * 8;
        m.load_ps(load, 0, body.wrapping_add(from))?;
        m.store_ps(load + 4, 0, record.wrapping_add(to))?;
    }
    m.load_ps(0x31_34de, 0, body.wrapping_add(128))?;
    m.store_ps(0x31_34e5, 0, record.wrapping_add(112))?;
    m.c.eax = m.r32(0x31_34e9, body.wrapping_add(200))?;
    m.w32(0x31_34ef, record.wrapping_add(128), m.c.eax)?;
    m.c.ecx = m.r32(0x31_34f5, body.wrapping_add(204))?;
    m.w32(0x31_34fb, record.wrapping_add(132), m.c.ecx)?;
    m.c.edx = m.r32(0x31_3501, body.wrapping_add(208))?;
    m.w32(0x31_3507, record.wrapping_add(136), m.c.edx)?;
    m.c.edi = m.pop(0x31_350d)?;
    m.c.esi = m.pop(0x31_350e)?;
    m.ret(0x31_350f, 4)
}

fn construct(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_3550 => {
            m.push(pc, u32::MAX)?;
            m.push(0x31_3552, CONSTRUCT_UNWIND)?;
            m.c.eax = m.r32(0x31_3557, m.c.fs_base)?;
            m.push(0x31_355d, m.c.eax)?;
            m.w32(0x31_355e, m.c.fs_base, m.c.esp)?;
            m.push(0x31_3565, m.c.ecx)?;
            m.push(0x31_3566, m.c.esi)?;
            m.push(0x31_3567, m.c.edi)?;
            m.c.edi = m.stack(0x31_3568, 28)?;
            m.c.esi = m.c.ecx;
            m.push(0x31_356e, m.c.edi)?;
            m.w32(0x31_356f, m.sp(12), m.c.esi)?;
            m.call(0x31_3573, BASE_CONSTRUCT, 0x31_3578)
        }
        0x31_3578 => {
            let body = m.c.esi;
            m.test(0);
            m.c.ecx = 0;
            m.w32(0x31_357a, body, VTABLE)?;
            m.w32(0x31_3580, body.wrapping_add(8), CONSTRAINT_TYPE)?;
            m.w32(0x31_3587, body.wrapping_add(144), 0)?;
            m.w32(0x31_358d, body.wrapping_add(148), 0)?;
            m.c.eax = body.wrapping_add(144);
            m.w32(0x31_3599, m.c.eax.wrapping_add(8), 0)?;
            m.w32(0x31_359c, m.c.eax.wrapping_add(12), 0)?;
            m.c.eax = m.add(m.c.eax, 8);
            m.w32(0x31_35a2, m.c.eax.wrapping_add(8), 0)?;
            m.w32(0x31_35a5, m.c.eax.wrapping_add(12), 0)?;
            m.c.eax = m.add(m.c.eax, 8);
            for (write, clear_frame_state) in [
                (0x31_35ae, false),
                (0x31_35b6, false),
                (0x31_35be, false),
                (0x31_35ca, true),
            ] {
                m.c.eax = m.add(m.c.eax, 8);
                if clear_frame_state {
                    m.w32(0x31_35c6, m.sp(20), 0)?;
                }
                m.w32(write, m.c.eax, 0)?;
                m.w32(write + 2, m.c.eax.wrapping_add(4), 0)?;
            }
            m.push(0x31_35cf, m.c.edi)?;
            m.c.ecx = body;
            m.call(0x31_35d2, CCI_UPDATE, 0x31_35d7)
        }
        0x31_35d7 => {
            m.c.ecx = m.stack(pc, 12)?;
            m.c.edi = m.pop(0x31_35db)?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop(0x31_35de)?;
            m.w32(0x31_35df, m.c.fs_base, m.c.ecx)?;
            m.c.esp = m.add(m.c.esp, 16);
            m.ret(0x31_35e9, 4)
        }
        _ => unreachable!("limited hinge constructor entry {pc:#x}"),
    }
}

const AXES: [AxisCheck; 6] = [
    AxisCheck {
        offset: 64,
        load: 0x31_35fd,
        mul: 0x31_3601,
        sums: [0x31_3612, 0x31_361a],
        store: 0x31_361e,
        abs: 0x31_3626,
        spill: Spill::Eax,
        other: Some((0x31_35f9, 80)),
    },
    AxisCheck {
        offset: 128,
        load: 0x31_363f,
        mul: 0x31_3646,
        sums: [0x31_3653, 0x31_365f],
        store: 0x31_3663,
        abs: 0x31_366b,
        spill: Spill::Edx,
        other: Some((0x31_363b, 112)),
    },
    AxisCheck {
        offset: 64,
        load: 0x31_3680,
        mul: 0x31_3684,
        sums: [0x31_3695, 0x31_369d],
        store: 0x31_36a1,
        abs: 0x31_36af,
        spill: Spill::Eax,
        other: None,
    },
    AxisCheck {
        offset: 80,
        load: 0x31_36c2,
        mul: 0x31_36c6,
        sums: [0x31_36d3, 0x31_36df],
        store: 0x31_36e3,
        abs: 0x31_36f1,
        spill: Spill::Edx,
        other: None,
    },
    AxisCheck {
        offset: 112,
        load: 0x31_3700,
        mul: 0x31_3704,
        sums: [0x31_3715, 0x31_371d],
        store: 0x31_3721,
        abs: 0x31_372f,
        spill: Spill::Eax,
        other: None,
    },
    AxisCheck {
        offset: 48,
        load: 0x31_373e,
        mul: 0x31_3742,
        sums: [0x31_374f, 0x31_375b],
        store: 0x31_375f,
        abs: 0x31_376d,
        spill: Spill::Edx,
        other: None,
    },
];

fn valid(m: &mut M, _: u32) -> Step {
    m.frame(VALID)?;
    m.c.esp = m.sub(m.c.esp, 16);
    for axis in &AXES {
        if !check_axis(m, axis)? {
            m.c.eax = m.arg(0x31_377c, 8)?;
            m.w8(0x31_377f, m.c.eax, 0)?;
            return m.leave(0x31_3782, 4);
        }
    }

    let low = m.c.ecx.wrapping_add(200);
    let high = m.c.ecx.wrapping_add(204);
    m.fld(0x31_3788, 0x181, low)?;
    m.fcomp(0x31_378e, 0x01d, ZERO)?;
    let low_branch = m.status_parity(0x41);
    let add_absolute = if low_branch {
        false
    } else {
        m.fld(0x31_379b, 0x181, high)?;
        m.fcomp(0x31_37a1, 0x01d, ZERO)?;
        !m.status_parity(0x41)
    };

    // The limit width may be exactly one turn. Use the same signed and
    // unordered floating comparisons, including the absolute-low path.
    if add_absolute {
        m.fld(0x31_37ae, 0x181, low)?;
        m.funary(0x31_37b4, 0x1e1, unary_op::ABS)?;
        m.farith(0x31_37b6, 0x081, arith_op::ADD, high)?;
    } else {
        m.fld(0x31_37be, 0x181, high)?;
        m.farith(0x31_37c4, 0x0a1, arith_op::SUB, low)?;
    }
    m.fcomp(0x31_37ca, 0x01d, TURN)?;
    let valid = m.status_any(0x41);
    m.c.eax = m.arg(0x31_37d5, 8)?;
    if valid {
        m.w8(0x31_37da, m.c.eax, 1)?;
        m.leave(0x31_37dd, 4)
    } else {
        m.w8(0x31_377f, m.c.eax, 0)?;
        m.leave(0x31_3782, 4)
    }
}

fn update(m: &mut M, pc: u32) -> Step {
    match pc {
        0x31_37f0 => record_call(m, pc, BASE_UPDATE),
        0x31_37fe => {
            m.push(pc, m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(0x31_3801, CCI_UPDATE, 0x31_3806)
        }
        0x31_3806 => {
            m.c.edi = m.pop(pc)?;
            m.c.esi = m.pop(0x31_3807)?;
            m.ret(0x31_3808, 4)
        }
        _ => unreachable!("limited hinge cinfo update entry {pc:#x}"),
    }
}
