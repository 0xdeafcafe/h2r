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

pub(super) fn desk(pose: Vr) -> Result<VrDesk, agent_proto::RpcError> {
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
            desk.show_tour_grip("Magnum (stand-in)", saved, docs)
                .map_err(super::failed)?;
            desk.view = View::Weapons;
        }
        Vr::Comfort => {
            desk.view = View::Speed;
            desk.frames.pick(Some(12_784));
        }
        Vr::None => {}
    }
    Ok(desk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comfort_holds_the_picked_frame() {
        let desk = desk(Vr::Comfort).unwrap();
        assert!(desk.frames.active && desk.frames.held());
        assert_eq!(desk.frames.picked, Some(12_784));
        assert!(desk.frames.live().head.stand_in);
    }

    #[test]
    fn the_magnum_grip_is_a_draft() {
        let desk = desk(Vr::Hold).unwrap();
        assert!(desk.dirty());
        assert_eq!(desk.view, View::Weapons);
    }
}
