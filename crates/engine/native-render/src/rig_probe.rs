//! The first person's instances after the gun is moved to the hand, for
//! `vr.rig {bones: true}` (docs/extensions/agent/agent-api-input.md).
//!
//! [`arm`] asks for one read; the next first-person extract
//! (`render_bridge::native_scene_lists::setup::viewmodels::extract`) sees
//! [`armed`], collects each instance after `hand_pose::apply_nodes`, and
//! gives them to [`fill`]; [`take`] hands them over once. Unarmed, the
//! extract copies nothing.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use frame_scene::NodeMatrix;

/// One first-person object: its datum, model definition, whether the gun
/// transform moved it, its bounding sphere and its node matrices.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub object: u32,
    pub definition: u32,
    pub at_hand: bool,
    pub sphere: ([f32; 3], f32),
    pub nodes: Vec<NodeMatrix>,
}

static ARMED: AtomicBool = AtomicBool::new(false);
static TAKEN: Mutex<Option<Vec<Instance>>> = Mutex::new(None);

fn taken() -> std::sync::MutexGuard<'static, Option<Vec<Instance>>> {
    TAKEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks the next extract to record its instances, dropping an earlier read.
pub fn arm() {
    *taken() = None;
    ARMED.store(true, Ordering::Release);
}

/// An extract should record its instances.
pub fn armed() -> bool {
    ARMED.load(Ordering::Acquire)
}

/// Stores an extract's instances when armed; disarms. Does nothing unarmed.
pub fn fill(instances: Vec<Instance>) {
    if ARMED.swap(false, Ordering::AcqRel) {
        *taken() = Some(instances);
    }
}

/// The instances the armed extract recorded, once.
pub fn take() -> Option<Vec<Instance>> {
    taken().take()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(object: u32) -> Instance {
        Instance { object, definition: 1, at_hand: true, sphere: ([0.0; 3], 1.0), nodes: vec![NodeMatrix::IDENTITY] }
    }

    #[test]
    fn the_probe_fills_only_when_armed_and_is_taken_once() {
        static SERIAL: Mutex<()> = Mutex::new(());
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        take();
        ARMED.store(false, Ordering::Release);
        fill(vec![instance(1)]);
        assert!(take().is_none(), "unarmed: nothing recorded");
        arm();
        assert!(armed());
        fill(vec![instance(2)]);
        assert!(!armed(), "one extract fills it");
        fill(vec![instance(3)]);
        assert_eq!(take().unwrap()[0].object, 2, "a second extract does not overwrite");
        assert!(take().is_none(), "taken once");
    }
}
