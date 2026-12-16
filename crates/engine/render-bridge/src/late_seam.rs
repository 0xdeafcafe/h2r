//! A game's draw ahead of a view's post passes (docs/engine/native-render/post/native-post-hud.md,
//! "The Halo 1 cinematic pass").
//!
//! `one_frame::late::draw` runs the post passes (the colour pass, the
//! scenario's screen effects, the flare pass) in Rust; the guest's
//! `render_screen_effects` (`RENDER_SCREEN_EFFECTS`, `0x00013870`) is left
//! out of the lift, so a hook on it never runs. A game that draws before
//! those passes registers here instead. Each draw runs once per game view,
//! where the guest entry was called: after the sorted layers and the first
//! person, before the colour pass. The registry names no game; a draw is
//! keyed by its feature's id, so a plan built twice keeps one.

use std::sync::{Arc, Mutex, MutexGuard};

use guest_layout::memory::GuestMemory;

/// One game's draw.
pub type Draw = dyn Fn(&mut dyn GuestMemory) + Send + Sync;

static DRAWS: Mutex<Vec<(&'static str, Arc<Draw>)>> = Mutex::new(Vec::new());

fn draws() -> MutexGuard<'static, Vec<(&'static str, Arc<Draw>)>> {
    DRAWS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Registers `draw` for the feature `id`, replacing the one it registered
/// before.
pub fn before_screen_effects(id: &'static str, draw: Arc<Draw>) {
    let mut all = draws();
    match all.iter_mut().find(|(i, _)| *i == id) {
        Some(slot) => slot.1 = draw,
        None => all.push((id, draw)),
    }
}

/// Runs every registered draw, in registration order.
// Only `one_frame` (behind the native-render feature) and the tests call it.
#[cfg_attr(not(feature = "native-render"), allow(dead_code))]
pub(crate) fn run(mem: &mut dyn GuestMemory) {
    let all: Vec<Arc<Draw>> = draws().iter().map(|(_, d)| Arc::clone(d)).collect();
    for draw in all {
        draw(mem);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn a_draw_registered_twice_by_one_feature_runs_once() {
        static RAN: AtomicU32 = AtomicU32::new(0);
        let draw: Arc<Draw> = Arc::new(|_| {
            RAN.fetch_add(1, Ordering::Relaxed);
        });
        before_screen_effects("late-seam-test", Arc::clone(&draw));
        before_screen_effects("late-seam-test", draw);
        let mut mem = FlatMemory::new(0x1000, 0x1000);
        run(&mut mem);
        assert_eq!(RAN.load(Ordering::Relaxed), 1);
    }
}
