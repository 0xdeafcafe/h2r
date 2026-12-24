//! `0x3767d0` to `0x376910`: the fixed bounds at `0x52595c` and `0x525968`,
//! their copies and the ratios over their spans. Leaves; `ret`.

use runtime::{CpuAbi, Guest};

use super::cpu::*;

const LOW: u32 = 0x52_595c;
const HIGH: u32 = 0x52_5968;
const ONE: u32 = 0x45_dbc0;

fn copy(c: &mut CpuAbi, g: &mut Guest, from: u32, to: u32) -> Step {
    for offset in [0, 4, 8] {
        load_ss(c, 0, g.u32(from + offset)?);
        store_ss(c, g, 0, to + offset)?;
    }
    ret(c, g, 0)
}

pub(super) fn copy_low(c: &mut CpuAbi, g: &mut Guest) -> Step {
    copy(c, g, LOW, 0x52_5974)
}

pub(super) fn copy_high(c: &mut CpuAbi, g: &mut Guest) -> Step {
    copy(c, g, HIGH, 0x52_5980)
}

/// `high / (high - low)` of each axis, to `0x525998`.
pub(super) fn high_ratios(c: &mut CpuAbi, g: &mut Guest) -> Step {
    for (offset, sub_pc, div_pc) in [
        (0, 0x37_68cb, 0x37_68d3),
        (4, 0x37_68ea, 0x37_68f2),
        (8, 0x37_6909, 0x37_6911),
    ] {
        load_ss(c, 0, g.u32(HIGH + offset)?);
        c.xmm[1] = c.xmm[0];
        subss(c, sub_pc, 1, g.u32(LOW + offset)?)?;
        divss(c, div_pc, 0, low_ss(c, 1))?;
        store_ss(c, g, 0, 0x52_5998 + offset)?;
    }
    ret(c, g, 0)
}

/// `1 / (high - low)` of each axis, to `0x52598c`. Each quotient is stored
/// after the next span is taken, the last with the second.
pub(super) fn inverse_spans(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, 0, g.u32(ONE)?);
    load_ss(c, 1, g.u32(HIGH)?);
    subss(c, 0x37_6860, 1, g.u32(LOW)?)?;
    c.xmm[2] = c.xmm[0];
    divss(c, 0x37_686b, 2, low_ss(c, 1))?;
    load_ss(c, 1, g.u32(HIGH + 4)?);
    subss(c, 0x37_6877, 1, g.u32(LOW + 4)?)?;
    store_ss(c, g, 2, 0x52_598c)?;
    c.xmm[2] = c.xmm[0];
    divss(c, 0x37_688a, 2, low_ss(c, 1))?;
    load_ss(c, 1, g.u32(HIGH + 8)?);
    subss(c, 0x37_6896, 1, g.u32(LOW + 8)?)?;
    divss(c, 0x37_689e, 0, low_ss(c, 1))?;
    store_ss(c, g, 2, 0x52_5990)?;
    store_ss(c, g, 0, 0x52_5994)?;
    ret(c, g, 0)
}
