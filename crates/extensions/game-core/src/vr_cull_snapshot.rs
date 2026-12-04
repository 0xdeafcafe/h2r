//! `vr.cull_snapshot`: the ring of recent two-eye draws, paired
//! (docs/extensions/agent/agent-api-input.md, "vr.cull_snapshot").
//!
//! The renderer records each draw's headset pose, the eyes it drew, the
//! cameras the scene was gathered and culled with and, while counting is
//! on, each eye's object counts (`native_render::cull_snapshot`, written
//! by `frame_graph::walk_eyes`). This module reads that ring and puts it
//! on the wire; nothing is recomputed here, so a frame's numbers are the
//! ones its draw used. Nothing runs between calls but the ring's record.

use agent_proto::{
    VrCullCounts, VrCullEye, VrCullFrame, VrCullSnapshotParams, VrCullSnapshotReply, VrEyeCamera,
};
use native_render::cull_snapshot::{self, EyeCounts, EyeRecord, Record};

/// Frames returned when the caller names none.
pub const DEFAULT_FRAMES: usize = 8;

fn camera(c: &native_render::camera::RenderCamera) -> VrEyeCamera {
    VrEyeCamera {
        position: c.position,
        forward: c.forward,
        up: c.up,
        fov: c.fov,
        near: c.near,
        far: c.far,
        reticle_ndc: None,
    }
}

fn counts(c: EyeCounts) -> VrCullCounts {
    VrCullCounts {
        objects: c.objects,
        in_eye: c.in_eye,
        in_margin: c.in_margin,
        kept: c.kept,
        culled: c.objects - c.kept,
        wrongly_culled: c.wrongly_culled,
        clusters: c.clusters,
        gathered_objects: c.gathered_objects,
    }
}

fn eye(e: &EyeRecord) -> VrCullEye {
    VrCullEye { camera: camera(&e.camera), xr_fov: e.xr_fov, counts: e.counts.map(counts) }
}

/// One recorded draw as the wire has it.
pub fn frame(r: &Record) -> VrCullFrame {
    VrCullFrame {
        seq: r.seq,
        map_epoch: r.map_epoch,
        frame: r.frame,
        tick: r.tick,
        pose_epoch: r.pose.map(|p| p.epoch),
        pose_id: r.pose.map(|p| p.id),
        pose_time: r.pose.map(|p| p.time),
        head_q: r.head.map(|h| h.0),
        head_p: r.head.map(|h| h.1),
        scene_camera: camera(&r.scene_camera),
        sealed_camera: r.sealed_camera.as_ref().map(camera),
        gather_eyes: r.gather_eyes.as_ref().map(|e| [camera(&e[0]), camera(&e[1])]),
        cull_camera: camera(&r.cull_camera),
        cull_is_cover: r.cull_is_cover,
        margin_rad: r.margin,
        head_speed_rad_s: r.head_speed,
        visibility: r.visibility.map(str::to_owned),
        eyes: r.eyes.iter().map(eye).collect(),
    }
}

/// The reply for `records` (newest first), `held` of them in the ring.
pub fn assemble(records: &[Record], counting: bool, held: usize) -> VrCullSnapshotReply {
    VrCullSnapshotReply {
        counting,
        held: held as u32,
        capacity: cull_snapshot::RING as u32,
        frames: records.iter().map(frame).collect(),
    }
}

/// `vr.cull_snapshot`: applies `count`, then answers the newest frames.
pub fn reply(params: VrCullSnapshotParams) -> VrCullSnapshotReply {
    if let Some(on) = params.count {
        cull_snapshot::arm(on);
    }
    let want = match params.frames {
        0 => DEFAULT_FRAMES,
        n => n.min(cull_snapshot::RING),
    };
    let held = cull_snapshot::newest(cull_snapshot::RING).len();
    assemble(&cull_snapshot::newest(want), cull_snapshot::armed(), held)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cull_snapshot::PoseId;
    use native_render::camera::RenderCamera;

    fn cam(x: f32) -> RenderCamera {
        RenderCamera {
            position: [x, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.5,
            projection_xy: None,
            viewport: [0, 0, 10, 10],
            near: 0.05,
            far: 500.0,
        }
    }

    fn record(seq: u64, counted: bool) -> Record {
        let e = |x| EyeRecord {
            camera: cam(x),
            xr_fov: Some([-0.9, 0.9, 0.9, -0.9]),
            counts: counted.then_some(EyeCounts {
                objects: 10,
                in_eye: 6,
                in_margin: 7,
                kept: 5,
                wrongly_culled: 1,
                clusters: 4,
                gathered_objects: 9,
            }),
        };
        Record {
            seq,
            map_epoch: 2,
            frame: 100 + seq,
            tick: 7,
            pose: Some(PoseId { epoch: 3, id: 44, time: 555 }),
            head: Some(([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.6])),
            scene_camera: cam(0.0),
            sealed_camera: Some(cam(-1.0)),
            gather_eyes: Some([cam(-0.03), cam(0.03)]),
            cull_camera: cam(9.0),
            cull_is_cover: true,
            margin: 0.1,
            head_speed: 1.0,
            visibility: Some("rust"),
            eyes: [e(-0.03), e(0.03)],
        }
    }

    #[test]
    fn a_frame_carries_the_pose_eyes_cull_camera_and_counts_together() {
        let f = frame(&record(5, true));
        assert_eq!((f.seq, f.frame, f.tick, f.map_epoch), (5, 105, 7, 2));
        assert_eq!((f.pose_epoch, f.pose_id, f.pose_time), (Some(3), Some(44), Some(555)));
        assert_eq!(f.head_p, Some([0.0, 0.0, 1.6]));
        assert_eq!(f.cull_camera.position, [9.0, 0.0, 0.0]);
        assert_eq!((f.cull_camera.near, f.cull_camera.far, f.cull_camera.fov), (0.05, 500.0, 1.5));
        assert_eq!(f.sealed_camera.unwrap().position, [-1.0, 0.0, 0.0]);
        assert_eq!(f.gather_eyes.unwrap()[1].position, [0.03, 0.0, 0.0]);
        assert_eq!(f.visibility.as_deref(), Some("rust"));
        assert_eq!(f.eyes.len(), 2);
        assert_eq!(f.eyes[0].camera.position, [-0.03, 0.0, 0.0]);
        assert_eq!(f.eyes[1].xr_fov, Some([-0.9, 0.9, 0.9, -0.9]));
        let c = f.eyes[0].counts.unwrap();
        assert_eq!((c.objects, c.in_eye, c.kept, c.culled, c.wrongly_culled), (10, 6, 5, 5, 1));
        assert_eq!((c.clusters, c.gathered_objects), (4, 9));
    }

    #[test]
    fn an_uncounted_draw_has_no_counts_and_a_stereo_draw_no_pose() {
        let mut r = record(1, false);
        r.pose = None;
        r.head = None;
        r.gather_eyes = None;
        r.visibility = None;
        let f = frame(&r);
        assert!(f.eyes.iter().all(|e| e.counts.is_none()));
        assert_eq!((f.pose_epoch, f.pose_id, f.head_q, f.gather_eyes, f.visibility), (None, None, None, None, None));
    }

    #[test]
    fn the_reply_keeps_the_order_it_was_given_and_names_the_ring() {
        let records = [record(3, true), record(2, true), record(1, true)];
        let r = assemble(&records, true, 9);
        assert_eq!(r.frames.iter().map(|f| f.seq).collect::<Vec<_>>(), [3, 2, 1]);
        assert_eq!((r.counting, r.held, r.capacity), (true, 9, cull_snapshot::RING as u32));
    }

    #[test]
    fn params_default_to_eight_frames_and_leave_counting_alone() {
        let p: VrCullSnapshotParams = serde_json::from_str("{}").unwrap();
        assert_eq!((p.frames, p.count), (0, None));
        let p: VrCullSnapshotParams = serde_json::from_str(r#"{"frames":3,"count":true}"#).unwrap();
        assert_eq!((p.frames, p.count), (3, Some(true)));
        assert!(serde_json::from_str::<VrCullSnapshotParams>(r#"{"bogus":1}"#).is_err());
    }
}
