//! The typed kernels that answer a guest call under the seats in place of
//! handing it to the runner (docs/live/sim-bench/sim-phantom-build.md,
//! "Kernels in place of hand-offs"). Each has its own `impl.sim.*` switch
//! (docs/runtime/switches.md), read once when the seats install
//! (`sim_bridge::sim_seats`) and kept here; every one is on by default.
//! Off, the seat or the phantom executor makes the guest call as before.
use std::sync::atomic::{AtomicU32, Ordering};

/// One kernel, a bit of [`ON`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kernel {
    /// `_chkstk` (`0x320560`) at the target search's entry, in the seat:
    /// [`super::probe`]. `impl.sim.seat-probe`.
    StackProbe = 1 << 0,
    /// The object spatial visit `0xbb050` the interaction search calls, in
    /// the phantom executor: [`spatial_visit`]. `impl.sim.phantom-visit`.
    SpatialVisit = 1 << 1,
}

impl Kernel {
    pub const ALL: [Kernel; 2] = [Kernel::StackProbe, Kernel::SpatialVisit];

    /// The guest call the kernel answers.
    pub fn target(self) -> u32 {
        match self {
            Kernel::StackProbe => super::probe::ENTRY,
            Kernel::SpatialVisit => guest_layout::points::OBJECT_SPATIAL_VISIT.base,
        }
    }
}

static ON: AtomicU32 = AtomicU32::new(u32::MAX);

/// Whether `k` answers its call.
#[inline]
pub fn on(k: Kernel) -> bool {
    ON.load(Ordering::Relaxed) & k as u32 != 0
}

/// Turn `k` on or off, from its switch.
pub fn set(k: Kernel, enabled: bool) {
    if enabled {
        ON.fetch_or(k as u32, Ordering::Relaxed);
    } else {
        ON.fetch_and(!(k as u32), Ordering::Relaxed);
    }
}

/// The object spatial visit `0xbb050` at its entry, whole: the typed visit
/// `sim_collision_bridge::clusters::object_spatial_visit` over
/// `sim_collision::WORLD`, its flood included, with the guest's marks, its
/// list of handles, `eax` and the `ret 0x1c`. `None` when the visit
/// declines (a float environment it does not take, data it cannot read),
/// with nothing written: the caller runs the guest's visit.
///
/// The live game's guest callers keep `sim_objects`' register-level body
/// there, whose list-head calls go to the runner; the phantom executor
/// installs this instead (`game_core::bot_glue::retail_input::body`), so
/// the interaction search's call returns in place.
pub fn spatial_visit(
    c: &mut runtime::CpuAbi,
    g: &mut runtime::Guest,
) -> Result<Option<runtime::TransferAbi>, runtime::GuestFault> {
    if !crate::sim_native::supported(c) {
        return Ok(None);
    }
    let world: &'static sim_collision::CollisionWorld = &sim_collision::WORLD;
    let _ = sim_collision::take_bail();
    let answered = sim_collision_bridge::clusters::object_spatial_visit(c, g, world);
    // A decline's cause is this caller's, not the next collision entry's.
    let _ = sim_collision::take_bail();
    answered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kernel_is_its_own_bit_and_on_by_default() {
        let mut bits = 0;
        for k in Kernel::ALL {
            assert_eq!(bits & k as u32, 0, "{k:?} shares a bit");
            bits |= k as u32;
            assert!(on(k), "{k:?} is off by default");
            assert_ne!(k.target(), 0);
        }
    }
}
