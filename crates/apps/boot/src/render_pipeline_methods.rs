//! The shader submission pipeline around [`render_submission_methods`]: pass
//! constants, dirty state, stream and state caches and their lookups, as
//! native Rust under the same rules. Shares that module's instruction helpers
//! and site table shape. Hooked bodies stay guest calls.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{pop, push};
use crate::render_submission_methods::*;
use anyhow::Result;
use emit::pruned::Root;
use ir::SseOp;
use runtime::{CpuAbi, Dispatch, Guest, TransferAbi};
use xbe::Xbe;

mod constants;
mod state;

pub(crate) const FEATURE: &str = "host:render-pipeline";
pub(crate) const NAME: &str = "Render pipeline routine";

#[rustfmt::skip]
static SITES: &[Site] = &[
    site!(0x017000, 304, 0xf4c37bbe, constants::vertex_constants, no_resume, [], []),
    site!(0x017550, 324, 0xcb633a39, constants::volatile_bitmaps, constants::volatile_bitmaps_resume,
        [0x0175f4], [0x01b230]),
    site!(0x0176a0, 689, 0x556afab2, constants::volatile_pixel, constants::volatile_pixel_resume,
        [0x01773d, 0x0177ca], [0x01b580, 0x131e50]),
    site!(0x017960, 506, 0x31b6ccab, constants::volatile_vertex, constants::volatile_vertex_resume,
        [0x017a3f, 0x017aab, 0x017ab6, 0x017b12], [0x01b230, 0x13bc00, 0x131bb0, 0x01b790]),
    site!(0x018d70, 267, 0xe2ef53aa, state::dirty_vn_constants, state::dirty_vn_resume,
        [0x018dff], [0x3faae0]),
    site!(0x01ae70, 472, 0x09c63cf5, state::dirty_externs, state::dirty_externs_resume,
        [0x01aeeb, 0x01af82, 0x01affe], [0x0336f0, 0x033980, 0x034060]),
    leaf(0x01ba00, 454, 0x0f43600f, state::build_pixel_shader),
    leaf(0x01c620, 129, 0xf8afbc60, state::set_stream),
    leaf(0x01c6b0, 87, 0x4d116552, state::disable_streams),
    site!(0x0224f0, 145, 0x436ef420, state::stage_state, state::stage_state_resume,
        [0x022555, 0x022562, 0x02256f, 0x02257e], [0x3f5d20, 0x3f5ea0, 0x3f5ef0, 0x3f5e30]),
    site!(0x033670, 120, 0x1b76de15, state::active_camo, state::active_camo_resume,
        [0x03367a], [0x0badc0]),
    leaf(0x034060, 126, 0x644628fa, state::switch_extern),
    leaf(0x035510, 121, 0x4b89cc70, state::postprocess_layer),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The bodies these routines call, which the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.targets.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    install_sites(SITES, FEATURE, NAME, dispatch, x, roots)
}

/// `comiss a, b` over two single values.
fn comiss(c: &mut CpuAbi, pc: u32, a: u32, b: u32) -> Fault {
    let bits = sse_value(c, pc, SseOp::Comiss, &[a.into(), b.into()])? as u32;
    flags(c, bits, STATUS, 0);
    Ok(())
}

/// `ja` after a compare.
fn above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) == 0
}

#[cfg(test)]
mod tests;
