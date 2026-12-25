//! Shared validation of the local frames a joint stores.

use crate::shape_math::{M, R};
use x87::abi::{arith_op, unary_op};

/// The volatile register that holds the spilled dot product's address.
#[derive(Clone, Copy)]
pub(super) enum Spill {
    Eax,
    Edx,
    Ecx,
}

pub(super) struct AxisCheck {
    pub offset: u32,
    pub load: u32,
    pub mul: u32,
    pub sums: [u32; 2],
    pub store: u32,
    pub abs: u32,
    pub spill: Spill,
    /// The perpendicularity check loads the other axis first and compares
    /// the dot product against zero. Unit checks square one axis instead.
    pub other: Option<(u32, u32)>,
}

pub(super) fn check_axis(m: &mut M, check: &AxisCheck) -> R<bool> {
    let source = if let Some((pc, offset)) = check.other {
        m.load_ps(pc, 1, m.c.ecx.wrapping_add(offset))?;
        1
    } else {
        0
    };
    m.load_ps(check.load, 0, m.c.ecx.wrapping_add(check.offset))?;
    m.mulps(check.mul, 0, source)?;
    m.pick(1, 0, 0x55);
    m.movaps(2, 0);
    let dot = m.sp(12);
    if matches!(check.spill, Spill::Eax) {
        m.c.eax = dot;
    }
    m.addss(check.sums[0], 1, 0)?;
    m.shufps(2, 0, 0xaa);
    match check.spill {
        Spill::Eax => {}
        Spill::Edx => m.c.edx = dot,
        Spill::Ecx => m.c.ecx = dot,
    }
    m.addss(check.sums[1], 2, 1)?;
    m.store_ss(check.store, 2, dot)?;

    m.fld(check.store + 4, 0x144, dot)?;
    if check.other.is_none() {
        m.farith(check.abs - 6, 0x025, arith_op::SUB, 0x45_dbc0)?;
    }
    m.funary(check.abs, 0x1e1, unary_op::ABS)?;
    let mut next = check.abs + 2;
    if check.other.is_some() {
        m.funary(next, 0x1e1, unary_op::ABS)?;
        next += 2;
    }
    m.fcomp(next, 0x01d, 0x41_22dc)?;
    Ok(!m.status_parity(5))
}
