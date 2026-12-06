//! The unit's aim update `c7840`, taken from its port
//! (`sim_physics::unit_aim`) and run as a body. The unit update `c6b30`,
//! the movement `c60c0` with its clamp and aim update, the direction clamp
//! `cba50`, the idle test `c85c0` and the seat iterator `d0620`, `d0690`
//! are typed (`sim_objects::unit_update`, `sim_bridge::sim_units`,
//! `sim_bridge::sim_units::leaves`); their register-level bodies are gone.
//!
//! The body is a segment over the retail frame, keyed by retail address: at
//! each call and return the eight integer registers, the `xmm` registers,
//! MXCSR and the x87 state are retail's. `c7840` reproduces the arithmetic
//! flags, as its port does.

use super::{Cx, Next, Result, unowned};
use crate::sim_physics::unit_aim;
use guest_layout::points;

/// Whether `pc` is `entry` or one of `sites`.
fn owned(pc: u32, entry: u32, sites: &[u32]) -> Result<()> {
    if pc == entry || sites.contains(&pc) { Ok(()) } else { Err(unowned(pc)) }
}

// ---------------------------------------------------------------- c7840

/// `c7840`'s return sites (the port's).
pub(super) const AIM_SITES: &[u32] = unit_aim::SITES;

/// `c7840`: the aim update (`eax`, `esi`, `edi` and five stack arguments;
/// `ret 14`), the port `sim_physics::unit_aim` run as a body. The port
/// keeps the flags, `xmm` and x87 state at every transfer.
pub(super) fn aim(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    owned(pc, points::UNIT_AIM_UPDATE.base, AIM_SITES)?;
    Ok(match unit_aim::step(c, g, pc)? {
        unit_aim::Exit::Call(target, site) => Next::Call { target, site },
        unit_aim::Exit::Ret(pop) => Next::Ret { pop },
    })
}
