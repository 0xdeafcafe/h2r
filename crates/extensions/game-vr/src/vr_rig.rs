//! `vr.rig`: what hand aim decided on its newest tick, and how the eyes, the
//! reticle and the gun were drawn (docs/extensions/agent/agent-api-input.md).
//!
//! Hand aim keeps the tick's input and decision ([`crate::hand_aim_glue::last`]);
//! the renderer keeps the cameras of the newest immersive walk
//! (`native_render::immersive::drawn_rig`) and the gun transform the newest
//! first-person extract applied (`native_render::hand_pose::last_gun`).
//! Everything here reads those records; nothing is recomputed from the
//! game's state, so the numbers are the ones the frame used.

use agent_proto_vr::{VrAngles, VrFrame, VrGates, VrRigHand, VrRigReply};
#[cfg(feature = "gpu")]
use agent_proto_vr::VrAimPoint;
use input_hands::hand_aim::{Frame, Output};

use crate::hand_aim_glue::{Gates, Last};

/// Why the reticle stands where it does: `assist` when the shot assist bent
/// the direction, `hit` when the ray met something, `reach` for a miss, and
/// `stub` when the sim has given no point (the reticle rides a fixed distance
/// on the camera's ray).
pub fn aim_source(from_sim: bool, assisted: bool, distance: Option<f32>) -> &'static str {
    if !from_sim {
        "stub"
    } else if assisted {
        "assist"
    } else if distance.is_some() {
        "hit"
    } else {
        "reach"
    }
}

/// The wire form of hand aim's gates.
pub fn gates(g: Gates) -> VrGates {
    VrGates {
        headset: g.headset,
        hand: g.hand,
        on_foot: g.on_foot,
        chase: g.chase,
        cinematic: g.cinematic,
        look_locked: g.look_locked,
    }
}

/// The right hand as the tick placed it: LOCAL metres as posted, the grip's
/// offset from the retail camera (what the gun is placed by), where that
/// stands in the world, and how far it is from the unit's eye in metres.
pub fn rig_hand(frame: &Frame, out: &Output, grip_p: [f32; 3], ray: Option<([f32; 3], [f32; 3])>) -> VrRigHand {
    let (offset, _, _) = input_hands::hand_aim::gun_frame(out.rig, grip_p, frame.aim_q);
    let grip_world = [0, 1, 2].map(|i| frame.camera[i] + offset[i]);
    let unit_m = frame_types::world_scale::unit_m();
    let (ray_origin, ray_dir) = ray.unwrap_or((frame.camera, [0.0; 3]));
    VrRigHand {
        grip_local_m: grip_p,
        aim_local_m: frame.aim_p,
        aim_q: frame.aim_q,
        grip_offset: offset,
        ray_origin,
        ray_dir,
        grip_world,
        grip_from_unit_eye_m: [0, 1, 2].map(|i| (grip_world[i] - frame.eye[i]) * unit_m),
    }
}

/// `m` as the wire frame.
pub fn wire_frame(m: &frame_scene::NodeMatrix) -> VrFrame {
    VrFrame { forward: m.forward, left: m.left, up: m.up, position: m.position }
}

fn from_hand_aim(r: &mut VrRigReply, l: &Last) {
    r.tick = l.ticks;
    r.age_ms = Some(l.at.elapsed().as_secs_f64() * 1000.0);
    r.live = l.live;
    r.gates = gates(l.gates);
    if let Some(f) = l.frame {
        r.camera = Some(f.camera);
        r.unit_eye = Some(f.eye);
    }
    if let Some(o) = l.output {
        r.rig_yaw = Some(o.rig);
        r.asked = Some(VrAngles { yaw: o.yaw, pitch: o.pitch });
        r.converged_distance = Some(o.distance);
    }
    r.aim = l.written.map(|(yaw, pitch)| VrAngles { yaw, pitch });
    r.pitch_limits = l.limits.map(|(lo, hi)| [lo, hi]);
    r.hit_distance = l.hit;
    if let (Some(f), Some(o), Some(g)) = (l.frame, l.output, l.grip_p) {
        r.hand = Some(rig_hand(&f, &o, g, l.ray));
    }
    if let Some(s) = l.shot {
        r.shot_origin = Some(s.origin);
        r.shot_dir = Some(s.dir);
        r.shot_assisted = Some(s.assisted);
    }
}

#[cfg(feature = "gpu")]
fn from_renderer(r: &mut VrRigReply, assisted: bool) {
    use native_render::{hand_pose, immersive};

    if let Some(left) = immersive::aim_point_left() {
        r.left_shot_origin = Some(left.origin);
        r.left_shot_dir = Some(left.dir);
    }

    if let Some(d) = immersive::drawn_rig() {
        r.eyes = d
            .eyes
            .iter()
            .zip(d.reticle)
            .map(|(e, reticle_ndc)| agent_proto_vr::VrEyeCamera {
                position: e.position,
                forward: e.forward,
                up: e.up,
                fov: e.fov,
                near: e.near,
                far: e.far,
                reticle_ndc,
            })
            .collect();
        let distance = d.aim.distance.is_finite().then_some(d.aim.distance);
        r.aim_point = Some(VrAimPoint {
            origin: d.aim.origin,
            dir: d.aim.dir,
            distance,
            source: aim_source(d.aim_from_sim, assisted, distance).to_owned(),
        });
    }
    if let Some(cue) = immersive::pickup() {
        let drawn = immersive::pickup_drawn();
        r.pickup = Some(pickup_reply(&cue, drawn));
    }
    if let Some(g) = hand_pose::last_gun() {
        r.gun = Some(agent_proto_vr::VrGun {
            camera: hand_pose::camera_frame(&g.camera).map(|c| wire_frame(&c)).unwrap_or_default(),
            x: wire_frame(&g.x),
            grip_in_camera: g.grip_in_camera,
            from_weapon: g.from_weapon,
            retail_grip_world: g.retail_grip_world,
            placed_grip_world: g.placed_grip_world,
            grip_generation: g.grip_generation,
        });
    }
}

/// The cue and what the newest walk did with it, as `vr.rig` tells it.
#[cfg(feature = "gpu")]
fn pickup_reply(cue: &native_render::immersive::PickupCue, drawn: native_render::immersive::PickupDrawn) -> agent_proto_vr::VrPickup {
    agent_proto_vr::VrPickup {
        object: cue.object,
        kind: cue.kind,
        world: cue.world,
        prompt: cue.prompt.clone(),
        occluded: cue.occluded,
        hidden: drawn.hidden.map(str::to_owned),
        bracket_ndc: drawn.ndc,
        label: cue.label.clone(),
    }
}

#[cfg(feature = "gpu")]
fn from_probe(first_person: Vec<native_render::rig_probe::Instance>) -> Vec<agent_proto_vr::VrInstance> {
    first_person
        .into_iter()
        .map(|i| agent_proto_vr::VrInstance {
            object: i.object,
            definition: i.definition,
            at_hand: i.at_hand,
            sphere: [i.sphere.0[0], i.sphere.0[1], i.sphere.0[2], i.sphere.1],
            nodes: i.nodes.iter().map(wire_frame).collect(),
        })
        .collect()
}

/// The newest tick's rig; `first_person` joins when a probe was armed and
/// answered.
#[cfg_attr(not(feature = "gpu"), allow(unused_variables))]
pub fn reply(probe: Option<Vec<agent_proto_vr::VrInstance>>) -> VrRigReply {
    let mut r = VrRigReply {
        scale: frame_types::world_scale::get(),
        unit_m: frame_types::world_scale::unit_m(),
        first_person: probe.unwrap_or_default(),
        ..VrRigReply::default()
    };
    r.interact = crate::hand_interact::status().map(interact_reply);
    let last = crate::hand_aim_glue::last();
    if let Some(l) = &last {
        from_hand_aim(&mut r, l);
    }
    #[cfg(feature = "gpu")]
    from_renderer(&mut r, last.and_then(|l| l.shot).is_some_and(|s| s.assisted));
    r
}

/// The hands' pickup state as `vr.rig` tells it.
fn interact_reply(s: crate::hand_interact::Status) -> agent_proto_vr::VrInteract {
    let owner = |o: input_hands::hand_command::Owner| format!("{o:?}").to_lowercase();
    agent_proto_vr::VrInteract {
        tick: s.tick,
        owners: s.owners.map(owner),
        marked: s.marked,
        pick_ticks: s.pick,
        toss_ticks: s.toss,
        hold_pickup: s.hold_pickup,
        hold_fire: s.hold_fire,
        label: s.label,
        last: s.last,
    }
}

/// Arms the first-person probe; `take_probe` answers after the next extract.
#[cfg(feature = "gpu")]
pub fn arm_probe() {
    native_render::rig_probe::arm();
}

/// The instances the armed extract recorded, once.
#[cfg(feature = "gpu")]
pub fn take_probe() -> Option<Vec<agent_proto_vr::VrInstance>> {
    native_render::rig_probe::take().map(from_probe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame {
            dt: 1.0 / 30.0,
            game_yaw: 0.0,
            aim_q: [0.0, 0.0, 0.0, 1.0],
            aim_p: [0.2, -0.25, -0.35],
            head_q: [0.0, 0.0, 0.0, 1.0],
            camera: [10.0, 20.0, 30.0],
            eye: [10.0, 20.0, 30.0],
            reach: 50.0,
            rx: 0.0,
            zoom: 1.0,
        }
    }

    fn output(rig: f32) -> Output {
        Output { yaw: 0.1, pitch: 2.0, rig, rotate: 0.0, distance: 5.0 }
    }

    #[test]
    fn the_reticle_names_its_source() {
        assert_eq!(aim_source(false, true, Some(3.0)), "stub", "no sim point: whatever else says");
        assert_eq!(aim_source(true, true, Some(3.0)), "assist");
        assert_eq!(aim_source(true, false, Some(3.0)), "hit");
        assert_eq!(aim_source(true, false, None), "reach");
    }

    #[test]
    fn the_hand_is_reported_in_local_metres_and_in_the_world() {
        // Rig facing +x (yaw 0): the grip 0.2 m right, 0.25 m down, 0.35 m ahead.
        let g = [0.2, -0.25, -0.35];
        let h = rig_hand(&frame(), &output(0.0), g, Some(([1.0, 2.0, 3.0], [1.0, 0.0, 0.0])));
        assert_eq!(h.grip_local_m, g);
        assert_eq!((h.ray_origin, h.ray_dir), ([1.0, 2.0, 3.0], [1.0, 0.0, 0.0]));
        let unit = input_hands::hand_aim::WORLD_UNIT_M;
        // ahead is +x, right is -y, up is +z (world units).
        assert!((h.grip_offset[0] - 0.35 / unit).abs() < 1e-5, "{:?}", h.grip_offset);
        assert!((h.grip_offset[1] + 0.2 / unit).abs() < 1e-5);
        assert!((h.grip_offset[2] + 0.25 / unit).abs() < 1e-5);
        assert!((h.grip_world[0] - (10.0 + 0.35 / unit)).abs() < 1e-5);
        // 0.25 m below the eye reads -0.25 at scale 1.
        let scale = frame_types::world_scale::unit_m() / unit;
        assert!((h.grip_from_unit_eye_m[2] + 0.25 * scale).abs() < 1e-3, "{:?}", h.grip_from_unit_eye_m);
    }

    #[test]
    fn a_clamped_pitch_reports_asked_not_equal_to_aim() {
        let last = Last {
            ticks: 4,
            at: timeline::host_clock::Instant::now(),
            gates: Gates { headset: true, hand: true, on_foot: true, ..Gates::default() },
            live: true,
            frame: Some(frame()),
            output: Some(output(0.0)),
            grip_p: Some([0.2, -0.25, -0.35]),
            ray: None,
            hit: None,
            written: Some((0.1, 1.49)),
            limits: Some((-1.49, 1.49)),
            shot: None,
        };
        let mut r = VrRigReply::default();
        from_hand_aim(&mut r, &last);
        assert_eq!((r.tick, r.live), (4, true));
        assert!(r.gates.headset && r.gates.hand && r.gates.on_foot && !r.gates.chase);
        assert_eq!(r.asked.unwrap().pitch, 2.0);
        assert_eq!(r.aim.unwrap().pitch, 1.49);
        assert_eq!(r.pitch_limits, Some([-1.49, 1.49]));
        assert_eq!(r.hit_distance, None, "a miss");
        assert_eq!(r.converged_distance, Some(5.0));
        assert_eq!(r.camera, Some([10.0, 20.0, 30.0]));
    }

    #[test]
    fn a_shut_gate_leaves_the_decision_empty() {
        let last = Last {
            ticks: 1,
            at: timeline::host_clock::Instant::now(),
            gates: Gates::default(),
            live: false,
            frame: None,
            output: None,
            grip_p: None,
            ray: None,
            hit: None,
            written: None,
            limits: None,
            shot: None,
        };
        let mut r = VrRigReply::default();
        from_hand_aim(&mut r, &last);
        assert!(!r.live && r.hand.is_none() && r.aim.is_none() && r.asked.is_none() && r.rig_yaw.is_none());
    }
}
