//! The light link `0xc2d00` for a script builtin (`object_hide`: the unhide
//! of a unit, `0xb9c60`): [`sim_objects::light_link`] run over the segment's
//! [`Cx`], its callees guest calls (docs/formats/hs/hs_vm.md, "Builtins in
//! Rust").
//!
//! A builtin body runs inside one `Cx::write` segment and cannot make a guest
//! call. The unhide's attachment refresh (`host::unit_actions`) answers the
//! lights it would link, in the order its walk reaches them, and the leaf
//! records a [`Relink`] with [`request`]; [`super::builtins::run`] hands it
//! back as [`super::builtins::Outcome::Relink`] and the driver
//! ([`super::finish`]) runs [`run`] and resumes the pass. The walk reads
//! nothing the links write (object flags and bodies against light elements
//! and cluster lists), so linking after it is retail's order, and the
//! prediction record `0xb8b70` that follows the refresh comes after the
//! links, as in retail.
use guest_layout::entry::Cx;
use std::sync::Mutex;

use super::delete::Rt;

/// The unit that was unhidden and the lights its refresh would link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relink {
    pub unit: u32,
    pub lights: Vec<u32>,
}

/// What the leaf asked for, taken by [`take`] right after the body.
static REQUEST: Mutex<Option<Relink>> = Mutex::new(None);

/// The leaf asks the driver to link `relink`'s lights.
pub fn request(relink: Relink) {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(relink);
}

/// The relink the body just asked for.
pub fn take() -> Option<Relink> {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// `0xc2d00` for each light in order, then `0xb8b70`, with `reserve` bytes
/// of the driver's own stack kept below the entry.
pub async fn run(cx: &Cx, reserve: u32, relink: Relink) {
    let entry = cx.entry().esp.wrapping_sub(reserve);
    let mut rt = Rt { cx: cx.clone(), low: entry };
    for light in relink.lights {
        sim_objects::light_link::link(&mut rt, entry, light).await;
    }
    let unit = relink.unit;
    if let Err(e) = cx.write(|m| super::host::record_prediction(m, unit)) {
        panic!("hs guest kernel: prediction record of {unit:#x}: {e:?}");
    }
}
