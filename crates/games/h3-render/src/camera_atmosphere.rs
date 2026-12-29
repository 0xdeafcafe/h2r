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

use crate::day::{Day, turn};
use crate::world::{H3Look, LevelFog};
use h3_tags::shader::{Atmosphere, pick_atmosphere};
use std::collections::HashMap;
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

static CAMERA: RwLock<Vec<Atmosphere>> = RwLock::new(Vec::new());

/// All camera-following structure materials receive the same table from
/// the source scenario. Ignore custom settings (including sky overrides)
/// and refuse to pick an arbitrary table if a mixed store disagrees.
fn camera_table<'a>(fog: LevelFog, tables: impl Iterator<Item = &'a [Atmosphere]>) -> &'a [Atmosphere] {
    if fog != LevelFog::Halo3 {
        return &[];
    }
    let mut tables = tables.filter(|table| !table.is_empty());
    let Some(first) = tables.next() else { return &[] };
    if tables.any(|t| t != first) {
        logging::warn_once!(target: "native_render", "structure materials disagree on camera atmosphere slots");
        return &[];
    }
    first
}

/// Attach the level's camera atmosphere to other object material families.
/// The authored screen fog path is mutually exclusive with this hook.
pub fn install_level(slots: Vec<u8>, fog: LevelFog, looks: &HashMap<u16, H3Look>) {
    LevelCamera::of(slots, fog, looks).show();
}

/// What a level's views take the camera's atmosphere from: each cluster's
/// slot and the settings they pick. In force while it is shown.
#[derive(Clone, Debug, Default)]
pub struct LevelCamera {
    slots: Vec<u8>,
    table: Vec<Atmosphere>,
}

impl LevelCamera {
    /// The camera atmosphere of a level whose clusters have `slots`, whose fog
    /// is `fog` and whose structure draws `looks`.
    pub fn of(slots: Vec<u8>, fog: LevelFog, looks: &HashMap<u16, H3Look>) -> Self {
        let table = camera_table(fog, looks.values().map(|l| l.shader.camera_atmospheres.as_slice())).to_vec();
        Self { slots, table }
    }

    /// Puts it in force until another is shown or [`remove`].
    pub fn show(&self) {
        install(self.slots.clone());
        CAMERA.write().unwrap_or_else(|e| e.into_inner()).clone_from(&self.table);
        if self.table.is_empty() {
            native_render::surface_fog::remove();
        } else {
            native_render::surface_fog::install(current);
        }
    }
}

/// The active scene's raw lighting constants, before exposure or sun rotation.
pub(crate) fn setting(slot: u8) -> Option<Atmosphere> {
    pick_atmosphere(&CAMERA.read().unwrap_or_else(|e| e.into_inner()), slot)
}

fn current() -> Option<Atmosphere> {
    let atmosphere = setting(slot())?;
    let mut a = under_day(atmosphere, Day::now(false))?;
    // Other material families already supply exposed surface colour.
    // Apply the camera multiplier only to the added atmospheric light.
    let exposure = crate::world::current_camera()?.exposure;
    for c in &mut a[1][..3] {
        *c *= exposure;
    }
    Some(a)
}

// The shared object stage receives the same turned sun and sky tint
// the structure shader computes from its per-view lighting block.
fn under_day(mut a: Atmosphere, day: Option<Day>) -> Option<Atmosphere> {
    if a[1][3] < 0.0 {
        return None;
    }
    if let Some(day) = day {
        let direction = turn([a[0][0], a[0][1], a[0][2]], day.from, day.to_sun);
        a[0][..3].copy_from_slice(&direction);
        for (c, tint) in a[1][..3].iter_mut().zip(day.tint) {
            *c *= tint;
        }
    }
    Some(a)
}

/// Removes the installed slots and the material provider together.
pub fn remove() {
    native_render::surface_fog::remove();
    CAMERA.write().unwrap_or_else(|e| e.into_inner()).clear();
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

    #[test]
    fn mixed_objects_take_only_the_active_level_camera_table() {
        let one = [[[1.0; 4]; 7]];
        let two = [one[0], [[2.0; 4]; 7]];
        let tables = [&[][..], &one[..], &one[..]];
        assert_eq!(camera_table(LevelFog::Halo3, tables.into_iter()), &one);
        assert!(camera_table(LevelFog::Halo2, tables.into_iter()).is_empty());
        let chosen = camera_table(LevelFog::Halo3, [&[][..], &two[..]].into_iter());
        assert_eq!(pick_atmosphere(chosen, 1), Some(two[1]));
        assert_eq!(pick_atmosphere(chosen, NONE), Some(one[0]));
        assert!(camera_table(LevelFog::Halo3, [&one[..], &two[..]].into_iter()).is_empty());
    }

    #[test]
    fn mixed_objects_keep_the_distance_limits_under_the_live_sun() {
        let mut a = [[1.0; 4]; 7];
        a[0] = [1.0, 0.0, 0.0, -5.0];
        a[1] = [0.8, 0.8, 0.8, 50.0];
        assert_eq!(under_day(a, None), Some(a));
        let day = Day { from: [1., 0., 0.], to_sun: [0., 1., 0.], tint: [0.5, 0.25, 1.] };
        let b = under_day(a, Some(day)).unwrap();
        assert_eq!(b[0], [0., 1., 0., -5.]);
        assert_eq!(b[1], [0.4, 0.2, 0.8, 50.]);
        assert_eq!(b[2..], a[2..]);
        assert_eq!(under_day(h3_tags::shader::ATMOSPHERE_OFF, Some(day)), None);
    }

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
