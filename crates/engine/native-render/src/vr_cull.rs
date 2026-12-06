//! Counters for what the headset's culls reject, read by `render.stats`'
//! `vr_cull` (docs/extensions/agent/agent-api.md; the culls are
//! docs/extensions/game/vr-head-look.md, "Culling"). Counts since the game
//! started. The gather counters also run in a flat game, where they stay 0
//! because retail's flood stops at the struct's own caps.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

static DRAWS: AtomicU64 = AtomicU64::new(0);
static OVER_CEILING: AtomicU64 = AtomicU64::new(0);
static GATHERS: AtomicU64 = AtomicU64::new(0);
static CLUSTERS_FOUND: AtomicU64 = AtomicU64::new(0);
static CLUSTERS_DROPPED: AtomicU64 = AtomicU64::new(0);
static WINDOWS_DROPPED: AtomicU64 = AtomicU64::new(0);
static PARTS_SEEN: AtomicU64 = AtomicU64::new(0);
static PARTS_REJECTED: AtomicU64 = AtomicU64::new(0);
static OBJECTS_SEEN: AtomicU64 = AtomicU64::new(0);
static OBJECTS_CULLED: AtomicU64 = AtomicU64::new(0);
static OBJECTS_LIST_FULL: AtomicU64 = AtomicU64::new(0);

/// The counters, as `render.stats` reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Two-eye headset draws.
    pub draws: u64,
    /// Of those, draws whose head speed times `cull.latency_ms` was past
    /// `cull.ceiling_deg`: the margin could not cover the head's motion.
    pub head_over_ceiling: u64,
    /// Main-view gathers published to the guest's visibility struct.
    pub gathers: u64,
    /// Clusters the flood found, summed over those gathers.
    pub clusters_found: u64,
    /// Of those, clusters `main_vis::publish` left out at the struct's 128 regions.
    pub clusters_dropped: u64,
    /// Windows left out at the struct's 512 slots.
    pub windows_dropped: u64,
    /// Resident world parts the CPU selection tested against the gather's cover.
    pub parts_seen: u64,
    /// Of those, parts it rejected.
    pub parts_rejected: u64,
    /// Objects the model stage packed for a headset draw (per eye or run).
    pub objects_seen: u64,
    /// Of those, objects its frustum test culled.
    pub objects_culled: u64,
    /// Objects the gather's clip admitted that its list had no room for
    /// (`objects::Rejected::ListFull`): drawn in no frame, so they pop.
    pub objects_list_full: u64,
}

pub fn counts() -> Counts {
    Counts {
        draws: DRAWS.load(Relaxed),
        head_over_ceiling: OVER_CEILING.load(Relaxed),
        gathers: GATHERS.load(Relaxed),
        clusters_found: CLUSTERS_FOUND.load(Relaxed),
        clusters_dropped: CLUSTERS_DROPPED.load(Relaxed),
        windows_dropped: WINDOWS_DROPPED.load(Relaxed),
        parts_seen: PARTS_SEEN.load(Relaxed),
        parts_rejected: PARTS_REJECTED.load(Relaxed),
        objects_seen: OBJECTS_SEEN.load(Relaxed),
        objects_culled: OBJECTS_CULLED.load(Relaxed),
        objects_list_full: OBJECTS_LIST_FULL.load(Relaxed),
    }
}

/// A headset draw began; `over` when the head's motion over the latency
/// is past the margin's ceiling.
pub fn note_draw(over: bool) {
    DRAWS.fetch_add(1, Relaxed);
    if over {
        OVER_CEILING.fetch_add(1, Relaxed);
    }
}

/// Whether the head's `speed` (radians a second) over the cull's latency
/// is past its ceiling ([`crate::immersive::reprojection_margin`] clamps it).
pub fn over_ceiling(speed: f32, cull: &frame_types::vr_tuning::Cull) -> bool {
    !speed.is_finite() || speed.max(0.0) * cull.latency_ms * 1e-3 > cull.ceiling_deg.to_radians()
}

/// One main-view gather published: `found` clusters, `dropped` of them and
/// `windows` windows left out.
pub fn note_gather(found: usize, dropped: usize, windows: usize) {
    GATHERS.fetch_add(1, Relaxed);
    CLUSTERS_FOUND.fetch_add(found as u64, Relaxed);
    CLUSTERS_DROPPED.fetch_add(dropped as u64, Relaxed);
    WINDOWS_DROPPED.fetch_add(windows as u64, Relaxed);
}

/// A headset view's CPU part selection: `seen` resident parts, `rejected` of them.
pub fn note_parts(seen: usize, rejected: usize) {
    PARTS_SEEN.fetch_add(seen as u64, Relaxed);
    PARTS_REJECTED.fetch_add(rejected as u64, Relaxed);
}

/// A headset draw's object pack: `seen` offered, `culled` of them.
pub fn note_objects(seen: usize, culled: usize) {
    OBJECTS_SEEN.fetch_add(seen as u64, Relaxed);
    OBJECTS_CULLED.fetch_add(culled as u64, Relaxed);
}

/// A headset gather's object walk: `listed` objects the view lists,
/// `clipped` its clip rejected (the windows' frusta, the cover) and
/// `full` it admitted but had no room for. The object list is the
/// headset's object visibility decision (`scene_step::game_record`);
/// [`note_objects`] counts the model stage's own frustum cull of it.
pub fn note_gather_objects(listed: usize, clipped: usize, full: usize) {
    OBJECTS_SEEN.fetch_add((listed + clipped + full) as u64, Relaxed);
    OBJECTS_CULLED.fetch_add(clipped as u64, Relaxed);
    OBJECTS_LIST_FULL.fetch_add(full as u64, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ceiling_is_the_head_motion_over_the_latency() {
        let cull = frame_types::vr_tuning::Cull { latency_ms: 100.0, floor_deg: 2.0, ceiling_deg: 25.0 };
        assert!(!over_ceiling(100f32.to_radians(), &cull), "10 degrees of motion");
        assert!(over_ceiling(300f32.to_radians(), &cull), "30 degrees of motion");
        assert!(over_ceiling(f32::NAN, &cull));
    }

    #[test]
    fn notes_add_to_the_counts() {
        let before = counts();
        note_draw(true);
        note_gather(130, 2, 5);
        note_parts(10, 4);
        note_objects(7, 3);
        note_gather_objects(5, 2, 1);
        let after = counts();
        assert!(after.objects_list_full > before.objects_list_full);
        assert!(after.objects_seen >= before.objects_seen + 7 + 8);
        assert!(after.draws > before.draws && after.head_over_ceiling > before.head_over_ceiling);
        assert!(after.clusters_dropped >= before.clusters_dropped + 2);
        assert!(after.parts_rejected >= before.parts_rejected + 4);
        assert!(after.objects_culled >= before.objects_culled + 3);
    }
}
