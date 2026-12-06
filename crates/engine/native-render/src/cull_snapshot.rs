//! The stereo cull snapshot ring (`vr.cull_snapshot`,
//! docs/extensions/agent/agent-api-input.md): for each two-eye draw, the
//! headset pose, the eyes drawn, the cameras the frame was gathered and
//! culled with, and, while counting is armed, per-eye object counts.
//!
//! Recording a draw copies a few cameras into a fixed ring under one lock.
//! The object counts are a CPU recount over the view's instances and run
//! only while [`arm`] has been called; unarmed, a record's counts are
//! `None`.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use frame_scene::{FrameScene, RenderCamera};

use crate::cull::Frustum;
use crate::world::Aabb;

/// Draws the ring keeps.
pub const RING: usize = 120;

/// What one eye's cull did to the view's objects, counted on the CPU from
/// the instances the scene carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EyeCounts {
    /// Objects the view's scene carries.
    pub objects: u32,
    /// Of those, the ones the eye's own frustum sees.
    pub in_eye: u32,
    /// The ones the draw's cull camera keeps.
    pub kept: u32,
    /// Of those, the ones the eye shows or the headset's reprojection may
    /// reveal: the eye's frustum widened by the draw's margin.
    pub in_margin: u32,
    /// Shown by the eye, or revealable within the margin, and dropped by the
    /// cull camera: a wrong cull.
    pub wrongly_culled: u32,
    /// The view's visible clusters, and the objects of its gather.
    pub clusters: u32,
    pub gathered_objects: u32,
}

/// One eye of a recorded draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeRecord {
    pub camera: RenderCamera,
    /// The headset's field of view for the eye, `[left, right, up, down]`
    /// radians; `None` in a stereo draw derived from the camera.
    pub xr_fov: Option<[f32; 4]>,
    pub counts: Option<EyeCounts>,
}

/// The headset pose a draw used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoseId {
    pub epoch: u32,
    pub id: u64,
    pub time: i64,
}

/// One two-eye draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Draws recorded since the process started, from 1.
    pub seq: u64,
    pub map_epoch: u64,
    /// The scene's frame (presents before it) and tick.
    pub frame: u64,
    pub tick: u32,
    /// The headset pose drawn; `None` in a stereo draw.
    pub pose: Option<PoseId>,
    /// The head's orientation `[x, y, z, w]` and position, metres.
    pub head: Option<([f32; 4], [f32; 3])>,
    /// The camera the draw's eyes stand on and the one the scene was sealed with.
    pub scene_camera: RenderCamera,
    pub sealed_camera: Option<RenderCamera>,
    /// The eyes the scene's gather was made from, when it carries them.
    pub gather_eyes: Option<[RenderCamera; 2]>,
    /// The camera every frustum test of the draw read.
    pub cull_camera: RenderCamera,
    /// The cull camera is the immersive cover of both eyes.
    pub cull_is_cover: bool,
    /// The reprojection margin the cull cover was widened by, radians, and
    /// the head speed it came from, radians a second.
    pub margin: f32,
    pub head_speed: f32,
    /// Who made the gather's lists, when the view has one.
    pub visibility: Option<&'static str>,
    pub eyes: [EyeRecord; 2],
}

static ARMED: AtomicBool = AtomicBool::new(false);
static RING_STATE: Mutex<State> = Mutex::new(State { next: 1, ring: VecDeque::new() });

struct State {
    next: u64,
    ring: VecDeque<Record>,
}

/// Turns the per-eye counts on or off for the draws that follow.
pub fn arm(on: bool) {
    ARMED.store(on, Ordering::Relaxed);
}

/// Whether the draws being recorded count their objects.
pub fn armed() -> bool {
    ARMED.load(Ordering::Relaxed)
}

/// Adds `record` (its `seq` is set here), dropping the oldest past [`RING`].
pub fn push(mut record: Record) {
    let mut s = RING_STATE.lock().unwrap_or_else(|e| e.into_inner());
    record.seq = s.next;
    s.next += 1;
    if s.ring.len() == RING {
        s.ring.pop_front();
    }
    s.ring.push_back(record);
}

/// The newest `n` records, newest first.
pub fn newest(n: usize) -> Vec<Record> {
    let s = RING_STATE.lock().unwrap_or_else(|e| e.into_inner());
    s.ring.iter().rev().take(n).cloned().collect()
}

/// Empties the ring.
pub fn clear() {
    RING_STATE.lock().unwrap_or_else(|e| e.into_inner()).ring.clear();
}

/// The counts for `spheres` (centre, radius) seen from `eye` (or from `eye`
/// turned by up to `margin` radians, for the wrong culls) and culled by
/// `cull`; a sphere that is not finite proves nothing and counts as kept
/// and seen, as the object pack does ([`crate::instances::pack`]).
pub fn count_spheres(
    spheres: impl Iterator<Item = ([f32; 3], f32)>,
    eye: &RenderCamera,
    cull: &RenderCamera,
    margin: f32,
) -> EyeCounts {
    let eye_f = Frustum::from_view_projection(&eye.view_projection());
    let wide_f = Frustum::from_view_projection(&crate::camera::margin_camera_clamped(*eye, margin).view_projection());
    let cull_f = Frustum::from_view_projection(&cull.view_projection());
    let mut c = EyeCounts::default();
    for (centre, r) in spheres {
        let usable = r.is_finite() && r > 0.0 && centre.iter().all(|x| x.is_finite());
        let b = Aabb { min: centre.map(|x| x - r), max: centre.map(|x| x + r) };
        let (seen, kept) = (!usable || eye_f.may_see(&b), !usable || cull_f.may_see(&b));
        let revealable = seen || wide_f.may_see(&b);
        c.objects += 1;
        c.in_eye += u32::from(seen);
        c.in_margin += u32::from(revealable);
        c.kept += u32::from(kept);
        c.wrongly_culled += u32::from(revealable && !kept);
    }
    c
}

/// The counts of `scene`'s game view `view` for one eye.
pub fn count_view(
    scene: &FrameScene, view: u8, eye: &RenderCamera, cull: &RenderCamera, margin: f32,
) -> Option<EyeCounts> {
    let (ordinal, v) = scene
        .views
        .iter()
        .enumerate()
        .find(|(_, v)| v.key.kind == frame_scene::ViewKind::Game && v.key.view == view)?;
    let mut c = count_spheres(scene.instances_of(v).iter().map(|i| i.sphere), eye, cull, margin);
    c.clusters = v.clusters.len() as u32;
    c.gathered_objects =
        scene.cluster_gathers.get(ordinal).and_then(Option::as_ref).map_or(0, |g| g.objects.len() as u32);
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(forward: [f32; 3]) -> RenderCamera {
        RenderCamera {
            position: [0.0; 3],
            forward,
            up: [0.0, 0.0, 1.0],
            fov: 90f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 100, 100],
            near: 0.1,
            far: 100.0,
        }
    }

    fn record(frame: u64) -> Record {
        let eye = EyeRecord { camera: camera([1.0, 0.0, 0.0]), xr_fov: None, counts: None };
        Record {
            seq: 0,
            map_epoch: 1,
            frame,
            tick: 7,
            pose: None,
            head: None,
            scene_camera: camera([1.0, 0.0, 0.0]),
            sealed_camera: None,
            gather_eyes: None,
            cull_camera: camera([1.0, 0.0, 0.0]),
            cull_is_cover: false,
            margin: 0.0,
            head_speed: 0.0,
            visibility: None,
            eyes: [eye, eye],
        }
    }

    #[test]
    fn counts_split_what_the_eye_sees_from_what_the_cull_keeps() {
        let spheres = [
            ([10.0, 0.0, 0.0], 1.0),
            ([-10.0, 0.0, 0.0], 1.0),
            ([10.0, 40.0, 0.0], 1.0),
            ([f32::NAN, 0.0, 0.0], 1.0),
        ];
        let eye = camera([1.0, 0.0, 0.0]);
        // A cull camera turned away from the eye drops what the eye sees.
        let away = camera([-1.0, 0.0, 0.0]);
        let c = count_spheres(spheres.into_iter(), &eye, &away, 0.0);
        // Ahead and the non-finite one are seen; behind and the non-finite one are kept.
        assert_eq!((c.objects, c.in_eye, c.kept, c.wrongly_culled), (4, 2, 2, 1));
        let same = count_spheres(spheres.into_iter(), &eye, &eye, 0.0);
        assert_eq!((same.in_eye, same.kept, same.wrongly_culled), (2, 2, 0));
    }

    #[test]
    fn a_box_the_reprojection_may_reveal_counts_as_wrongly_culled_when_the_cull_drops_it() {
        // 47.7 degrees off a 45 degree half-angle: outside the eye, inside the eye turned by 10.
        let spheres = [([10.0, 11.0, 0.0], 0.1)];
        let eye = camera([1.0, 0.0, 0.0]);
        let strict = count_spheres(spheres.into_iter(), &eye, &eye, 0.0);
        assert_eq!((strict.in_eye, strict.in_margin, strict.wrongly_culled), (0, 0, 0));
        let wide = count_spheres(spheres.into_iter(), &eye, &eye, 10f32.to_radians());
        assert_eq!((wide.in_eye, wide.in_margin, wide.kept, wide.wrongly_culled), (0, 1, 0, 1));
        // A cull camera widened by the same margin keeps it.
        let cover = crate::camera::margin_camera_clamped(eye, 10f32.to_radians());
        let kept = count_spheres(spheres.into_iter(), &eye, &cover, 10f32.to_radians());
        assert_eq!((kept.kept, kept.wrongly_culled), (1, 0));
    }

    #[test]
    fn the_ring_keeps_the_newest_draws_newest_first() {
        clear();
        for frame in 0..(RING as u64 + 5) {
            push(record(frame));
        }
        let all = newest(usize::MAX);
        assert_eq!(all.len(), RING);
        assert_eq!(all[0].frame, RING as u64 + 4);
        assert_eq!(all.last().unwrap().frame, 5);
        assert!(all.windows(2).all(|w| w[0].seq == w[1].seq + 1), "seq counts every draw");
        let top: Vec<u64> = newest(3).iter().map(|r| r.frame).collect();
        assert_eq!(top, [RING as u64 + 4, RING as u64 + 3, RING as u64 + 2]);
        clear();
        assert!(newest(5).is_empty());
    }
}
