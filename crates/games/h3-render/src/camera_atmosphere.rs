//! Which atmosphere setting the camera's cluster draws under
//! (docs/games/h3/objects.md, "The sky's atmosphere").
//!
//! A material that selects the camera's setting (`shader_flags` with
//! neither bit) draws under the setting its camera cluster's palette entry
//! names. The import stores the setting table in the shader
//! ([`h3_tags::shader::Halo3Shader::camera_atmospheres`]) and each
//! cluster's slot in the structure's cluster `+0x6f`
//! ([`native_render::load::LoadedWorld::cluster_atmospheres`]). The game
//! installs the slots with the level ([`install`]) and names the camera's
//! cluster each frame ([`set_camera_cluster`]); the world's batches and the
//! object parts read [`slot`].
//!
//! Retail's blend between settings as the camera crosses clusters is not
//! traced (**S**): the slot changes with the cluster, whole.

use std::sync::RwLock;
use std::sync::atomic::{AtomicU32, Ordering};

/// A cluster naming no slot (`+0x6f`): slot 0.
const NONE: u8 = 0xff;
/// No camera cluster named.
const OUTSIDE: u32 = u32::MAX;

static SLOTS: RwLock<Vec<u8>> = RwLock::new(Vec::new());
static CLUSTER: AtomicU32 = AtomicU32::new(OUTSIDE);

/// The slot of `cluster` in `slots` (each cluster's `+0x6f`): 0 for no
/// cluster (the eye outside every leaf), a cluster past the list or one
/// naming none.
pub fn slot_of(slots: &[u8], cluster: Option<u16>) -> u8 {
    cluster.and_then(|c| slots.get(usize::from(c))).copied().filter(|&s| s != NONE).unwrap_or(0)
}

/// Installs the loaded BSP's clusters' slots: empty for a level whose
/// materials draw the one setting (every view is slot 0).
pub fn install(slots: Vec<u8>) {
    *SLOTS.write().unwrap_or_else(|e| e.into_inner()) = slots;
}

/// Removes the installed slots.
pub fn remove() {
    install(Vec::new());
}

/// Names the cluster the camera is in (`None`: outside every leaf).
pub fn set_camera_cluster(cluster: Option<u16>) {
    CLUSTER.store(cluster.map_or(OUTSIDE, u32::from), Ordering::Relaxed);
}

/// The slot the camera's cluster draws under.
pub fn slot() -> u8 {
    let c = CLUSTER.load(Ordering::Relaxed);
    let cluster = u16::try_from(c).ok();
    slot_of(&SLOTS.read().unwrap_or_else(|e| e.into_inner()), cluster)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cluster takes its byte; none, no cluster and a cluster past the
    /// list take slot 0.
    #[test]
    fn a_cluster_takes_its_slot_and_the_rest_take_the_first() {
        let slots = [0, 2, NONE, 1];
        assert_eq!(slot_of(&slots, Some(1)), 2);
        assert_eq!(slot_of(&slots, Some(3)), 1);
        assert_eq!(slot_of(&slots, Some(2)), 0, "a cluster naming none");
        assert_eq!(slot_of(&slots, Some(9)), 0, "past the list");
        assert_eq!(slot_of(&slots, None), 0, "outside every leaf");
        assert_eq!(slot_of(&[], Some(0)), 0, "a level with one setting");
    }

    /// The installed slots and the named cluster give the draw's slot.
    #[test]
    fn the_installed_slots_follow_the_named_cluster() {
        install(vec![0, 3, 1]);
        set_camera_cluster(Some(1));
        assert_eq!(slot(), 3);
        set_camera_cluster(Some(2));
        assert_eq!(slot(), 1);
        set_camera_cluster(None);
        assert_eq!(slot(), 0);
        remove();
        set_camera_cluster(Some(1));
        assert_eq!(slot(), 0);
        set_camera_cluster(None);
    }
}
