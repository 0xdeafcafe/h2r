use std::time::Instant;

use agent_proto_vr::{VrFrameEnd, VrFrameRow, VrStreamFramesReply};
use serde::Deserialize;

use crate::app::vr_desk::{View, VrDesk, hold::Docs};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Vr {
    None,
    Hold,
    Comfort,
}

pub(super) fn desk(
    pose: Vr,
    root: &std::path::Path,
) -> Result<(VrDesk, tempfile::TempDir), agent_proto::RpcError> {
    std::fs::create_dir_all(root).map_err(super::failed)?;
    let files = tempfile::Builder::new()
        .prefix("tour-stand-in-vr-")
        .tempdir_in(root)
        .map_err(super::failed)?;
    let mut desk = VrDesk::default();
    let times = [12_665, 12_706, 12_740, 12_757, 12_784, 12_823];
    let mut gap = 0.0;
    let frames = (12_640..=12_840)
        .map(|n| {
            let late = times.contains(&n);
            if late {
                gap += 1_000.0 / 72.0;
            }
            let delay = if late { 11.5 } else { 0.0 };
            VrFrameRow {
                n,
                frame: n,
                pose: n,
                at_ms: (n - 12_640) as f64 * (1_000.0 / 72.0) + gap,
                bytes: 126_000,
                drawn: Some(1.0),
                submitted: Some(4.0),
                gpu_done: Some(9.0),
                mapped: Some(10.0),
                fed: Some(11.0),
                encoder_in: Some(11.0),
                encoded: Some(14.1 + delay),
                sent: Some(16.0 + delay),
                received: Some(19.4 + delay),
                queued: Some(20.0 + delay),
                decoded: Some(24.6 + delay),
                displayed: Some(36.5 + delay),
                end: Some(VrFrameEnd::Shown),
                pose_to_photon_ms: Some(36.5 + delay),
                rate_mbps: Some(80),
                ..Default::default()
            }
        })
        .collect();
    desk.frames.follow(Some(1));
    let _ = desk.frames.take(
        VrStreamFramesReply {
            active: true,
            stand_in: true,
            refresh_hz: Some(72.0),
            clock_rtt_ms: Some(1.2),
            frames,
            next: 12_841,
            ..Default::default()
        },
        None,
        Instant::now(),
    );
    desk.tour_eye = Some(crate::play::vr::Shot {
        path: files.path().join("headset-eye-stand-in.png"),
        size: [800, 600],
        view: "left".into(),
        rgba: super::captures::scene_rgba(800, 600, 0.5),
        rev: u64::MAX - 1,
    });
    desk.see = crate::app::vr_desk::See::Eye;
    desk.tour_headset = Some(crate::app::vr_desk::HeadsetStandIn {
        stream: headset_status(),
        hands: [true; 2],
        grip_revision: None,
    });
    match pose {
        Vr::Hold => {
            use vr_grip::*;
            let cm = crate::app::vr_desk::hold::CM_PER_UNIT;
            let grip = VrGripDoc {
                format: VR_GRIP_FORMAT,
                weapon: r"objects\weapons\pistol\magnum\magnum".into(),
                character: "all".into(),
                grip: VrGripContact {
                    from: VrGripFrame::Root,
                    p: [0.01, -4.0 / cm, -2.0 / cm],
                    support: None,
                },
                barrel: VrGripBarrel {
                    from: VrGripFrame::Root,
                    axis: [1.0, 0.0, 0.0],
                    roll_deg: 0.0,
                    tip: Some([17.0 / cm, 0.0, 8.0 / cm]),
                },
                arms: VrGripArms {
                    right: VrGripArm::Rigid,
                    left: VrGripArm::Hide,
                },
                animation: VrGripAnimation::Locked,
            };
            let saved = Docs { grip, sight: None };
            let mut docs = saved.clone();
            docs.grip.grip.p[2] += 0.5 / cm;
            desk.show_tour_grip("magnum", saved, docs)
                .map_err(super::failed)?;
            if let Some(headset) = desk.tour_headset.as_mut() {
                headset.grip_revision = Some(desk.grip_revision);
            }
            desk.wear.sit(true);
            desk.view = View::Weapons;
        }
        Vr::Comfort => {
            desk.view = View::Speed;
            desk.frames.runs.open(files.path());
            for (i, name) in [
                "Standing",
                "Through the gate",
                "Ramp turn",
                "Seated, Wi-Fi",
                "Seated, cable",
            ]
            .into_iter()
            .enumerate()
            {
                let mut run = desk.frames.live().clone();
                run.head.name = format!("{name} (stand-in)");
                run.head.ended = i as u64 + 1;
                if name == "Seated, cable" {
                    for (n, frame) in run.rows.iter_mut().enumerate() {
                        frame.at_ms = n as f64 * (1_000.0 / 72.0);
                    }
                }
                let id = desk.frames.runs.add(run).map_err(super::failed)?;
                if name == "Seated, cable" {
                    desk.frames.against = Some(id);
                }
            }
            desk.frames.pick(Some(12_784));
        }
        Vr::None => {}
    }
    Ok((desk, files))
}

fn headset_status() -> agent_proto_vr::VrStreamStatus {
    let mut status = agent_proto_vr::VrStreamStatus {
        on: true,
        stereo: true,
        pose_held: true,
        ..Default::default()
    };
    status.perf.transport.route = Some("wifi".into());
    status.perf.transport.client_display_hz = Some(72.0);
    status.perf.encoding.actual_mbps = Some(78.0);
    status.perf.encoding.target_mbps = Some(80.0);
    status.perf.wire.clock_rtt_ms = Some(1.8);
    status.perf.wire.one_way_ms.p50 = Some(4.1);
    status.perf.wire.pose_to_photon_ms.p50 = Some(36.5);
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comfort_holds_the_picked_frame() {
        let root = tempfile::tempdir().unwrap();
        let (desk, _files) = desk(Vr::Comfort, root.path()).unwrap();
        assert!(desk.frames.active && desk.frames.held());
        assert_eq!(desk.frames.picked, Some(12_784));
        assert!(desk.frames.live().head.stand_in);
        assert_eq!(desk.frames.runs.list().len(), 5);
        assert!(desk.frames.against.is_some());
        let headset = desk.tour_headset.as_ref().unwrap();
        assert!(headset.stream.on && headset.stream.pose_held);
        assert_eq!(headset.hands, [true; 2]);
        assert_eq!(headset.stream.perf.transport.client_display_hz, Some(72.0));
    }

    #[test]
    fn the_magnum_grip_is_a_draft() {
        let root = tempfile::tempdir().unwrap();
        let (desk, _files) = desk(Vr::Hold, root.path()).unwrap();
        let shot = desk.tour_eye.as_ref().unwrap();
        assert_eq!(shot.rgba.len(), 800 * 600 * 4);
        assert!(desk.dirty());
        assert_eq!(desk.view, View::Weapons);
        assert!(desk.wear.head_m < -0.2);
        assert_eq!(
            desk.tour_headset.unwrap().grip_revision,
            Some(desk.grip_revision)
        );
    }
}
