//! R2 (docs/graphics/retire-d3d-r2.md, "R2's geometry arm"): the guest
//! body under the sorted dispatch `0x0001e370` that still runs, made in
//! Rust: the standard transparent handler's slot build ([`geometry`]).
//!
//! Rust answers every frame; no frame is the guest's for comparison. A
//! body the answer does not take runs as the guest's, counted by name
//! (`scene_kept_15_<kind>_<cause>`). `render.stats` counts every outcome
//! as `layer_plan_15_effects_shadow_<outcome>`.

pub mod geometry;
pub mod view_update;

#[cfg(test)]
use std::cell::RefCell;
#[cfg(not(test))]
use std::sync::Mutex;

/// `render.stats`: `layer_plan_15_effects_shadow_<outcome>`.
fn count(outcome: &str, n: u64) {
    #[cfg(test)]
    TESTED.with(|t| *t.borrow_mut().entry(outcome.to_owned()).or_default() += n);
    #[cfg(not(test))]
    crate::native_layers::count(15, &format!("effects_shadow_{outcome}"), n);
}

// Tests run in parallel and the outcome counters are process-wide: each
// test counts its own thread's outcomes, read back with `tested`.
#[cfg(test)]
thread_local! {
    static TESTED: RefCell<std::collections::BTreeMap<String, u64>> = const { RefCell::new(std::collections::BTreeMap::new()) };
}

/// This test thread's count of `outcome`.
#[cfg(test)]
fn tested(outcome: &str) -> u64 {
    TESTED.with(|t| t.borrow().get(outcome).copied().unwrap_or(0))
}

/// The gate: every frame is the answer's. It counts the frames and the
/// named refusals; nothing is compared.
#[derive(Debug, Default)]
pub struct Gate {
    frame: Option<u32>,
}

impl Gate {
    /// The frame a hook runs in.
    pub fn frame(&mut self, frame: u32) {
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            count("answering_frames", 1);
        }
    }

    /// A body Rust did not make, named.
    pub fn refused(&mut self, arm: &str, why: &str) {
        count(&format!("{arm}_refused_{why}"), 1);
    }
}

#[cfg(not(test))]
static GATE: Mutex<Option<Gate>> = Mutex::new(None);

#[cfg(not(test))]
fn with_gate<R>(f: impl FnOnce(&mut Gate) -> R) -> R {
    f(GATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Gate::default))
}

// Tests run in parallel: each keeps its own gate.
#[cfg(test)]
thread_local! {
    static GATE: RefCell<Gate> = RefCell::new(Gate::default());
}

#[cfg(test)]
fn with_gate<R>(f: impl FnOnce(&mut Gate) -> R) -> R {
    GATE.with(|g| f(&mut g.borrow_mut()))
}

/// A snapshot load: the geometry arm's open state is dropped.
pub fn forget() {
    geometry::forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter(name: &str) -> u64 {
        super::tested(name)
    }

    #[test]
    fn the_gate_counts_each_frame_once_and_names_its_refusals() {
        let mut g = Gate::default();
        let frames = counter("answering_frames");
        g.frame(1);
        g.frame(1);
        g.frame(2);
        assert_eq!(counter("answering_frames"), frames + 2);
        let refused = counter("stamps_refused_object_path");
        g.refused("stamps", "object_path");
        assert_eq!(counter("stamps_refused_object_path"), refused + 1);
    }
}
