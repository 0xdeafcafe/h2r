//! `vr.hands` and `vr.hands.set`: the headset's controllers as the game
//! holds them (docs/extensions/game/vr-head-look.md, "Hands and pad";
//! docs/extensions/agent/agent-api-input.md).
//!
//! Poses are in the recentred frame the head is drawn in; quaternions
//! `[x, y, z, w]`, positions metres, hand 0 the left.

use serde::{Deserialize, Serialize};

/// A rigid pose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrPose {
    pub q: [f32; 4],
    pub p: [f32; 3],
}

fn both_valid() -> u8 {
    3
}

/// One hand: grip and aim, the grip's velocities (m/s, rad/s) and the
/// `ok` bits (1 position valid, 2 orientation valid).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrHand {
    pub grip: VrPose,
    pub aim: VrPose,
    #[serde(default)]
    pub v: [f32; 3],
    #[serde(default)]
    pub w: [f32; 3],
    #[serde(default = "both_valid")]
    pub ok: u8,
}

/// The pad: `b` and `edge` are button bits (docs "Hands and pad", the
/// `input_hands::headset::bit` table), sticks +y up, triggers and
/// grips 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrPad {
    pub b: u16,
    pub edge: u16,
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
    pub lg: f32,
    pub rg: f32,
}

/// `vr.hands.set`: inject hands and a pad as if the headset had posted
/// them, in the recentred frame, arriving now. Give `hands`, `pad` or
/// both; `clear` forgets both and takes nothing else.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrHandsSetParams {
    pub hands: Option<[VrHand; 2]>,
    pub pad: Option<VrPad>,
    pub clear: bool,
}

/// `vr.hands`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrHandsReply {
    /// Hands are live: a sample arrived within the last second.
    pub live: bool,
    /// Milliseconds since the newest hands sample; null before any.
    pub hands_age_ms: Option<f64>,
    /// The newest hands as latched (recentred); null when silent.
    pub hands: Option<[VrHand; 2]>,
    /// The same hands carried forward to now by their velocities, the age
    /// capped at 50 ms; null when silent.
    pub extrapolated: Option<[VrHand; 2]>,
    /// Milliseconds since the newest pad sample; null before any.
    pub pad_age_ms: Option<f64>,
    /// The newest pad sample, as posted; null before any.
    pub pad: Option<VrPad>,
    /// The pad is live: a sample arrived within the last second (silent,
    /// the game's pad reads neutral).
    pub pad_live: bool,
    /// Age of the last guest-read acknowledgement, null before a read or after clear.
    #[serde(default)]
    pub pad_read_age_ms: Option<f64>,
    /// Admitted ticks detecting melee and reload, respectively, since clear.
    #[serde(default)]
    pub gesture_counts: [u64; 2],
    /// The motors the game last set, `[left, right]`.
    pub rumble: [u16; 2],
}

/// `vr.cull_snapshot`'s params.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrCullSnapshotParams {
    /// How many of the newest draws to return, newest first; 0 is 8, and
    /// more than the ring (120) is the ring.
    pub frames: usize,
    /// `true` starts counting each eye's objects on the draws that follow
    /// (a CPU recount over the view's instances), `false` stops it; absent
    /// leaves it as it is. Draws made before counting began carry no counts.
    pub count: Option<bool>,
}

/// One eye of a recorded draw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrCullEye {
    /// The eye as drawn (`reticle_ndc` is not tracked here and is null).
    pub camera: VrEyeCamera,
    /// The headset's field of view for the eye, `[left, right, up, down]`
    /// radians; null in a stereo draw derived from the camera.
    pub xr_fov: Option<[f32; 4]>,
    /// Null when counting was off for the draw.
    pub counts: Option<VrCullCounts>,
}

/// What an eye's cull did to the view's objects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrCullCounts {
    /// Objects the view's scene carries.
    pub objects: u32,
    /// Of those, the ones the eye's own frustum sees.
    pub in_eye: u32,
    /// The ones the draw's cull camera keeps (drawn).
    pub kept: u32,
    /// `objects - kept`.
    pub culled: u32,
    /// Of those, the ones the eye shows or the headset's reprojection may
    /// reveal within the draw's margin.
    pub in_margin: u32,
    /// Shown by the eye or revealable within the margin, and dropped by the
    /// cull camera: should be 0.
    pub wrongly_culled: u32,
    /// The view's visible clusters, and the objects of its gather.
    pub clusters: u32,
    pub gathered_objects: u32,
}

/// One two-eye draw.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrCullFrame {
    /// Two-eye draws since the process started, from 1.
    pub seq: u64,
    pub map_epoch: u64,
    /// The scene's frame (the presents before it) and tick.
    pub frame: u64,
    pub tick: u32,
    /// The headset pose drawn (epoch, id, time); null in a stereo draw.
    pub pose_epoch: Option<u32>,
    pub pose_id: Option<u64>,
    pub pose_time: Option<i64>,
    /// The head's orientation `[x, y, z, w]` and position, metres.
    pub head_q: Option<[f32; 4]>,
    pub head_p: Option<[f32; 3]>,
    /// The camera the eyes stand on, and the one the scene was sealed with.
    pub scene_camera: VrEyeCamera,
    pub sealed_camera: Option<VrEyeCamera>,
    /// The eyes the scene's gather was made from, when it carries them.
    pub gather_eyes: Option<[VrEyeCamera; 2]>,
    /// The camera every frustum test of the draw read.
    pub cull_camera: VrEyeCamera,
    /// The cull camera is the cover of both eyes (headset draws).
    pub cull_is_cover: bool,
    /// The reprojection margin the cull cover was widened by (radians) and
    /// the head speed it came from (radians a second); 0 in a stereo draw.
    pub margin_rad: f32,
    pub head_speed_rad_s: f32,
    /// Who made the gather's lists: `rust` or `guest`; null without one.
    pub visibility: Option<String>,
    /// Left, then right.
    pub eyes: Vec<VrCullEye>,
}

/// `vr.cull_snapshot`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrCullSnapshotReply {
    /// Counting is on for the draws that follow.
    pub counting: bool,
    /// Draws the ring holds, and its capacity.
    pub held: u32,
    pub capacity: u32,
    /// The newest draws, newest first.
    pub frames: Vec<VrCullFrame>,
}

/// `vr.scale.set`: set the VR world scale. Values outside 0.5 to 2 are
/// clamped; the reply says what is in force.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrScaleSetParams {
    pub scale: f32,
}

/// `vr.scale`'s and `vr.scale.set`'s reply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrScaleReply {
    /// The scale in force: 1 is retail's 3.048 m a world unit; above 1
    /// the world looks bigger.
    pub scale: f32,
    /// Metres a world unit stands for at this scale.
    pub unit_m: f32,
    /// The smallest and largest scale `vr.scale.set` takes.
    pub min: f32,
    pub max: f32,
}

/// One eye's pose and field of view, as `vr.pose.set` takes it: `fov` the
/// four OpenXR angles in radians `[left, right, up, down]` (left and down
/// negative).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrEye {
    pub q: [f32; 4],
    pub p: [f32; 3],
    pub fov: [f32; 4],
}

/// `vr.pose.set`: post a whole headset sample (head, eyes, hands, pad)
/// as the headset's own pose post would, in the LOCAL frame (OpenXR: +x
/// right, +y up, -z forward, metres). `eyes` left out are derived from
/// `head`, `ipd` (default 0.064) and `fov` (default a Quest 3's guess).
/// `extent` is the per-eye pixels (default 1032x1104). `clear` forgets
/// the pose, the hands and the pad, and takes nothing else.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrPoseSetParams {
    pub head: Option<VrPose>,
    pub eyes: Option<[VrEye; 2]>,
    pub ipd: Option<f32>,
    pub fov: Option<[f32; 4]>,
    pub extent: Option<[u32; 2]>,
    pub hands: Option<[VrHand; 2]>,
    pub pad: Option<VrPad>,
    pub clear: bool,
}

/// `vr.pose.set`'s reply.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrPoseSetReply {
    /// The game took the sample (a stale one is dropped).
    pub took: bool,
    /// The epoch and id the sample carried.
    pub epoch: u32,
    pub id: u64,
}

/// `vr.capture`: the eye targets as a PNG. `view` is `eyes` (both side
/// by side, at their own size), `left` or `right`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrCaptureParams {
    pub view: String,
    /// Where the PNG goes; default `frames/vr-<pid>-<seq>.png` in the
    /// agent cache.
    pub out: Option<String>,
    /// Shrinks the PNG by a whole factor (a box filter) until its longer
    /// side is at most this many pixels; null keeps the eyes' own size.
    pub max_px: Option<u32>,
}

impl Default for VrCaptureParams {
    fn default() -> Self {
        Self { view: "eyes".into(), out: None, max_px: None }
    }
}

/// `vr.capture`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrCaptureReply {
    pub path: String,
    /// The PNG's size in pixels.
    pub size: [u32; 2],
    pub view: String,
    /// The present the eyes were read from.
    pub present: u64,
    /// The epoch and id of the pose the draw used.
    pub epoch: u32,
    pub pose_id: u64,
}

/// `vr.rig`: what hand aim decided on the newest tick, and how the eyes
/// and the gun were drawn. `bones` also fills `first_person` from the
/// next first-person extract.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrRigParams {
    pub bones: bool,
}

/// Hand aim's gates (`hand_aim_glue::Gates`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrGates {
    pub headset: bool,
    pub hand: bool,
    pub on_foot: bool,
    pub chase: bool,
    pub cinematic: bool,
    pub look_locked: bool,
}

/// A yaw and pitch, radians, +yaw turns left, +pitch up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrAngles {
    pub yaw: f32,
    pub pitch: f32,
}

/// A rigid frame in the world: axes and position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrFrame {
    pub forward: [f32; 3],
    pub left: [f32; 3],
    pub up: [f32; 3],
    pub position: [f32; 3],
}

/// The right hand, in LOCAL metres as posted and in the world as placed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrRigHand {
    /// The grip's position in LOCAL, metres.
    pub grip_local_m: [f32; 3],
    /// The aim pose's position in LOCAL, metres, and its orientation.
    pub aim_local_m: [f32; 3],
    pub aim_q: [f32; 4],
    /// The grip's offset from the retail camera, world units, through the
    /// rig heading (what the gun is placed by).
    pub grip_offset: [f32; 3],
    /// The hand ray's origin and direction in the world (the origin is the
    /// retail camera plus the aim pose's offset).
    pub ray_origin: [f32; 3],
    pub ray_dir: [f32; 3],
    /// Where the retail camera plus `grip_offset` stands, world units.
    pub grip_world: [f32; 3],
    /// `grip_world` minus the unit's eye, in metres (+z up): below the
    /// player reads negative z.
    pub grip_from_unit_eye_m: [f32; 3],
}

/// Where the reticle stands in the world and why there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrAimPoint {
    pub origin: [f32; 3],
    pub dir: [f32; 3],
    /// World units to the point; null for a miss (the direction alone).
    pub distance: Option<f32>,
    /// `hit` (the shot's ray hit something), `assist` (the shot assist
    /// bent the direction), `reach` (a miss: the reticle stands at the
    /// direction), `stub` (no sim point yet: a fixed distance on the
    /// camera's ray).
    pub source: String,
}

/// The gun at the hand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrGun {
    /// The retail camera the first person's rows were composed in.
    pub camera: VrFrame,
    /// `X = W * R^-1`, the transform the extract applied.
    pub x: VrFrame,
    /// Where the retail grip `R` stood in the camera frame (forward, left,
    /// up, world units).
    pub grip_in_camera: [f32; 3],
    /// The grip came from the right weapon's posed root and contact offset. Otherwise `GRIP_IN_CAMERA` stood in
    /// (no weapon row).
    #[serde(default)]
    pub from_weapon: bool,
    /// Where the retail grip stood in the world, and where `x` carries it:
    /// the second should be the hand (`grip_world`).
    pub retail_grip_world: [f32; 3],
    pub placed_grip_world: [f32; 3],
    /// The grip table's generation the extract drew with (`vr.grip`); 0 before one.
    #[serde(default)]
    pub grip_generation: u64,
}

/// One eye's drawn camera.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrEyeCamera {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    /// Vertical field of view, radians.
    pub fov: f32,
    pub near: f32,
    pub far: f32,
    /// The reticle in this eye's clip space; null when behind the eye.
    pub reticle_ndc: Option<[f32; 2]>,
}

/// One first-person instance's nodes (`bones: true`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrInstance {
    pub object: u32,
    pub definition: u32,
    pub at_hand: bool,
    pub sphere: [f32; 4],
    pub nodes: Vec<VrFrame>,
}

/// The pickup the retail action chose and what the headset did with it
/// (`vr.rig`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrPickup {
    /// The item's datum handle and the interaction record's kind (1 or 7).
    pub object: u32,
    pub kind: u16,
    /// Where it stands, world units.
    pub world: [f32; 3],
    /// The prompt's text as retail wrote it ("Hold X to pick up ...").
    pub prompt: String,
    /// A cast from the unit's eye hits something nearer.
    pub occluded: bool,
    /// Why the newest walk drew no bracket: `ui`, `fade`, `zoom`,
    /// `occluded` or `behind`; null: drawn.
    pub hidden: Option<String>,
    /// Where each eye stood the bracket, in its clip space (left first).
    pub bracket_ndc: [Option<[f32; 2]>; 2],
    /// The label under the bracket while a hand is near; null: the prompt.
    pub label: Option<String>,
}

/// The hands' pickup (`vr.rig`): what each hand holds and the grab and
/// toss in flight.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrInteract {
    /// The game tick it was made on.
    pub tick: u64,
    /// What each hand holds, left first: `free`, `reload`, `biped`,
    /// `shield` or `swap`.
    pub owners: [String; 2],
    /// The weapon the retail pickup would take (its datum handle).
    pub marked: Option<u32>,
    /// Ticks since the grab and since the old gun was taken in the right
    /// hand; null with none.
    pub pick_ticks: Option<u64>,
    pub toss_ticks: Option<u64>,
    /// The retail pickup button is held for the grab this tick.
    pub hold_pickup: bool,
    /// The right trigger reads released while the toss holds the old gun.
    pub hold_fire: bool,
    /// The bracket's label while a hand is near (`Take X`, `Swap Y for X`).
    pub label: Option<String>,
    /// The newest authority record the tick made, as text.
    pub last: Option<String>,
}

/// `vr.rig`'s reply; world units unless named `_m`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrRigReply {
    /// Hand aim's tick count and how long ago the newest ran.
    pub tick: u64,
    pub age_ms: Option<f64>,
    /// Hand aim drove the look on that tick.
    pub live: bool,
    pub gates: VrGates,
    /// The rig heading.
    pub rig_yaw: Option<f32>,
    /// What the hand asked, and what was written after the pitch clamp.
    pub asked: Option<VrAngles>,
    pub aim: Option<VrAngles>,
    pub pitch_limits: Option<[f32; 2]>,
    /// The retail camera and the unit's eye (the shot's origin).
    pub camera: Option<[f32; 3]>,
    pub unit_eye: Option<[f32; 3]>,
    pub hand: Option<VrRigHand>,
    /// The hand ray's first hit (world units); null for a miss.
    pub hit_distance: Option<f32>,
    /// The convergence distance hand aim used.
    pub converged_distance: Option<f32>,
    pub aim_point: Option<VrAimPoint>,
    /// The shot the unit fires next: origin, direction, assist bent it.
    pub shot_origin: Option<[f32; 3]>,
    pub shot_dir: Option<[f32; 3]>,
    pub shot_assisted: Option<bool>,
    /// Latched predicted left aim point's origin and direction, when available.
    #[serde(default)]
    pub left_shot_origin: Option<[f32; 3]>,
    #[serde(default)]
    pub left_shot_dir: Option<[f32; 3]>,
    pub gun: Option<VrGun>,
    /// The eyes of the newest immersive draw, left first.
    pub eyes: Vec<VrEyeCamera>,
    pub scale: f32,
    pub unit_m: f32,
    /// With `bones`: the first person's instances after `X`.
    pub first_person: Vec<VrInstance>,
    /// The pickup the retail interaction names while its prompt shows;
    /// null with none.
    pub pickup: Option<VrPickup>,
    /// The hands' pickup state (the left grab and the right toss); null
    /// while the feature is off or the headset has no view.
    pub interact: Option<VrInteract>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_set_params_default_and_refuse_unknown_fields() {
        let p: VrPoseSetParams = serde_json::from_value(serde_json::json!({
            "head": {"q": [0,0,0,1], "p": [0,0,0]}, "ipd": 0.07
        }))
        .unwrap();
        assert_eq!(p.ipd, Some(0.07));
        assert!(!p.clear && p.eyes.is_none() && p.hands.is_none());
        let c: VrPoseSetParams = serde_json::from_value(serde_json::json!({"clear": true})).unwrap();
        assert!(c.clear && c.head.is_none());
        assert!(serde_json::from_value::<VrPoseSetParams>(serde_json::json!({"hed": {}})).is_err());
    }

    #[test]
    fn capture_and_rig_params_default() {
        let c: VrCaptureParams = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!((c.view.as_str(), c.out), ("eyes", None));
        assert!(serde_json::from_value::<VrCaptureParams>(serde_json::json!({"views": "x"})).is_err());
        let r: VrRigParams = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(!r.bones);
        assert!(serde_json::from_value::<VrRigParams>(serde_json::json!({"bone": true})).is_err());
    }

    #[test]
    fn rig_reply_round_trips() {
        let r = VrRigReply {
            tick: 3,
            live: true,
            asked: Some(VrAngles { yaw: 1.0, pitch: 2.0 }),
            aim: Some(VrAngles { yaw: 1.0, pitch: 1.5 }),
            aim_point: Some(VrAimPoint { distance: None, source: "reach".into(), ..VrAimPoint::default() }),
            eyes: vec![VrEyeCamera { reticle_ndc: Some([0.1, 0.2]), ..VrEyeCamera::default() }],
            pickup: Some(VrPickup {
                object: 7,
                kind: 1,
                prompt: "Hold X to pick up SMG".into(),
                hidden: Some("zoom".into()),
                bracket_ndc: [Some([0.1, -0.2]), None],
                ..VrPickup::default()
            }),
            interact: Some(VrInteract {
                owners: ["free".into(), "swap".into()],
                toss_ticks: Some(3),
                hold_fire: true,
                label: Some("Swap SMG for Needler".into()),
                ..VrInteract::default()
            }),
            ..VrRigReply::default()
        };
        let back: VrRigReply = serde_json::from_value(serde_json::to_value(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn set_params_default_ok_and_refuse_unknown_fields() {
        let p: VrHandsSetParams = serde_json::from_value(serde_json::json!({
            "hands": [
                {"grip": {"q": [0,0,0,1], "p": [0,1,0]}, "aim": {"q": [0,0,0,1], "p": [0,1,-0.1]}},
                {"grip": {"q": [0,0,0,1], "p": [0.2,1,0]}, "aim": {"q": [0,0,0,1], "p": [0.2,1,-0.1]}, "ok": 1}
            ],
            "pad": {"b": 1, "rt": 1.0}
        }))
        .unwrap();
        let hands = p.hands.unwrap();
        assert_eq!((hands[0].ok, hands[1].ok), (3, 1));
        assert_eq!(p.pad.unwrap().rt, 1.0);
        assert!(serde_json::from_value::<VrHandsSetParams>(serde_json::json!({"hand": []})).is_err());
        assert!(serde_json::from_value::<VrHandsSetParams>(serde_json::json!({"hands": [null]})).is_err());
    }

    #[test]
    fn scale_params_need_a_number_and_refuse_unknown_fields() {
        let p: VrScaleSetParams = serde_json::from_value(serde_json::json!({"scale": 1.5})).unwrap();
        assert_eq!(p.scale, 1.5);
        assert!(serde_json::from_value::<VrScaleSetParams>(serde_json::json!({})).is_err());
        assert!(serde_json::from_value::<VrScaleSetParams>(serde_json::json!({"scale": 1, "x": 1})).is_err());
        let r = VrScaleReply { scale: 2.0, unit_m: 6.096, min: 0.5, max: 2.0 };
        let back: VrScaleReply = serde_json::from_value(serde_json::to_value(r).unwrap()).unwrap();
        assert_eq!(back, r);
    }
}

/// A change to the margin used by the next accepted immersive pose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrProjectionSetParams {
    pub overscan_degrees: Option<f32>,
    #[serde(default)]
    pub reset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VrProjectionGeneration {
    pub generation: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VrProjectionReply {
    pub overscan_degrees: f32,
    /// Generation zero is the stock host policy.
    pub active_generation: u32,
    pub previous_generation: u32,
    pub applied_generation: Option<u32>,
    pub applied_overscan_degrees: Option<f32>,
    pub last_error: Option<String>,
    pub reload_enabled: bool,
}

/// The default port of the headset service (`vr.stream.start`): the one the
/// Quest app and `ship/platform/quest` already dial.
pub const VR_STREAM_PORT: u16 = 8771;

/// `vr.stream.start`: opens the running game's headset service, with no
/// restart (docs/extensions/game/vr-head-look.md, "Enabling VR on the
/// running game").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrStreamStartParams {
    /// The loopback port (default [`VR_STREAM_PORT`]).
    pub port: Option<u16>,
    /// Bind every interface instead of loopback, for a headset browser over Wi-Fi.
    pub lan: bool,
}

/// `vr.stream.start`'s, `vr.stream.status`'s and `vr.stream.stop`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrStreamStatus {
    /// The service is listening.
    pub on: bool,
    /// Whether `H2_HEAD_POSE` or `vr.stream.start` opened it.
    pub opened_by: Option<String>,
    pub port: Option<u16>,
    pub lan: bool,
    /// The stereo eyes draw (the switch, or a pose held).
    pub stereo: bool,
    /// A headset pose is held (a headset, or `vr.pose.set`).
    pub pose_held: bool,
    /// Milliseconds since the service opened.
    pub since_ms: Option<u64>,
    /// The game's process id: the same before and after an enable or disable.
    pub pid: u32,
    /// What the eye stream holds, to watch for growth.
    #[serde(default)]
    pub stream: VrStreamSizes,
    /// Where a frame's time goes, stage by stage, over the last completed
    /// once-a-second window (all `None` before one exists).
    #[serde(default)]
    pub timing: VrStreamTiming,
    /// The encoder, the transport, the frame cadence and the process over
    /// the last window ([`crate::VrStreamPerf`]); defaults before one
    /// exists, and from a game that predates it.
    #[serde(default)]
    pub perf: crate::VrStreamPerf,
}

/// Median and 95th percentile, milliseconds, of one stage over a window's frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrStageMs {
    pub p50: Option<f32>,
    pub p95: Option<f32>,
}

/// `vr.stream.status`'s per-stage timing: each stage is the time between
/// two stamps of one frame, so they add up to `total` (medians only
/// approximately). The stages run in order: `draw` (pose receipt to the
/// stereo draw submitted), `gpu` (to the GPU finishing the draw and the
/// readback copy), `readback` (to the readback buffer mapped), `copy` (to
/// the rows unpadded and handed to the encoder), `encode` (to the encoded
/// unit out of the encoder), `send` (to the unit on the socket). A stage
/// whose stamp a frame lacks is left out of that frame's sample.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrStreamTiming {
    /// Milliseconds since the window completed; `None` while there is none.
    pub window_age_ms: Option<u64>,
    /// Frames that reached the socket in the window, about the stream's
    /// frames a second.
    pub frames: usize,
    pub draw: VrStageMs,
    pub gpu: VrStageMs,
    pub readback: VrStageMs,
    pub copy: VrStageMs,
    pub encode: VrStageMs,
    /// `encode` in two parts: `encode_queue`, the frame waiting for the
    /// encoder thread to submit it, and `encode_work`, the encoder from
    /// submit to its unit out.
    pub encode_queue: VrStageMs,
    pub encode_work: VrStageMs,
    pub send: VrStageMs,
    /// Pose receipt to the unit on the socket.
    pub total: VrStageMs,
    /// Frames the encoder's one-slot inbox replaced, and units the ring
    /// skipped, in the window: the encoder or the socket falling behind.
    pub encoder_slot_replaced: u64,
    pub ring_skipped: u64,
    /// Eye frames the renderer skipped in the window with its cap of eye
    /// frames (2) still on the GPU: the GPU falling behind the draw.
    pub eye_frames_skipped: u64,
    /// The headset's decode and display times for its newest
    /// acknowledged unit, when its app reports them; `None` otherwise.
    pub client_decode_ms: Option<f32>,
    pub client_display_ms: Option<f32>,
}

/// What the eye stream holds now, with each queue's cap. A count that
/// climbs past its cap, or `sidecars` or `sessions` above one, is growth.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrStreamSizes {
    /// `/eyes` connections on the stream.
    pub clients: usize,
    /// Encoded units in the ring, and their bytes (cap `ring_cap_bytes`).
    pub ring_units: usize,
    pub ring_bytes: usize,
    pub ring_cap_bytes: usize,
    /// Render records waiting for their unit (cap `pending_cap`).
    pub pending_records: usize,
    pub pending_cap: usize,
    /// Frames in the latency tracker (cap `latency_stages_cap`).
    pub latency_stages: usize,
    pub latency_stages_cap: usize,
    /// Live ffmpeg sidecars and in-process VideoToolbox sessions: at most
    /// one of the two while a client is on, none once the last left.
    pub sidecars: usize,
    pub sessions: usize,
    /// HUD layers held for their frames (cap `hud_held_cap`).
    pub hud_held: usize,
    pub hud_held_cap: usize,
    /// Frames the encoder's one-slot inbox replaced since the last
    /// latency line.
    pub encoder_slot_replaced: u64,
    /// Bytes of the frame waiting in the encoder's inbox slot.
    pub inbox_bytes: usize,
    /// Entries each bounded queue dropped at its cap (the oldest goes):
    /// the ring, the render records, the HUD layers; and the pictures
    /// dropped because their session was gone or stale.
    pub dropped_ring: u64,
    pub dropped_pending: u64,
    pub dropped_hud: u64,
    pub dropped_landed: u64,
}

/// `vr.stream.metrics`: how many completed pose-to-picture windows to return.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrStreamMetricsParams {
    /// Oldest windows are dropped from the reply first; defaults to 30 and
    /// is capped at the service's 120-window history.
    pub limit: Option<usize>,
}

/// One completed once-per-second eye-stream timing window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrStreamDelayStats {
    /// Milliseconds from pose receipt to this stage, over completed frames.
    pub count: usize,
    pub p50_ms: Option<f32>,
    pub p95_ms: Option<f32>,
    /// Milliseconds for the newest completed frame in this window.
    pub latest_ms: Option<f32>,
}

/// One completed once-per-second eye-stream timing window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VrStreamMetricsWindow {
    /// Milliseconds since this game's eye metrics clock started.
    pub at_ms: u64,
    /// Frames that reached socket-write completion in this window.
    pub count: usize,
    pub frame_id: u64,
    pub pose_id: u64,
    pub drawn: VrStreamDelayStats,
    /// The GPU finished the frame's stereo draw and readback copy (the
    /// queue's submitted-work-done callback, seen on the readback worker's
    /// poll). Null for a frame without the stamp.
    pub gpu_done: VrStreamDelayStats,
    /// The readback buffer's map callback fired.
    pub mapped: VrStreamDelayStats,
    pub fed: VrStreamDelayStats,
    pub encoded: VrStreamDelayStats,
    pub sent: VrStreamDelayStats,
    /// Frames replaced in the encoder's one-slot inbox during this window.
    pub encoder_slot_replaced: u64,
    /// Access units skipped in the bounded stream ring during this window.
    pub ring_skipped: u64,
    /// Eye frames the renderer skipped during this window with its cap of
    /// eye frames (2) still on the GPU.
    pub eye_frames_skipped: u64,
}

/// `vr.stream.metrics` reply. An empty history means no completed timing
/// window has been recorded; a stale last window makes a stream stall visible.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrStreamMetricsReply {
    /// An `/eyes` client is attached to the encoder tap.
    pub active: bool,
    /// Milliseconds since the latest completed window, null before one exists.
    pub last_window_age_ms: Option<u64>,
    /// Oldest to newest; bounded to at most 120 windows.
    pub windows: Vec<VrStreamMetricsWindow>,
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    #[test]
    fn stream_params_default_and_refuse_unknown_fields() {
        let p: VrStreamStartParams = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!((p.port, p.lan), (None, false));
        let p: VrStreamStartParams = serde_json::from_value(serde_json::json!({"port": 9000, "lan": true})).unwrap();
        assert_eq!((p.port, p.lan), (Some(9000), true));
        assert!(serde_json::from_value::<VrStreamStartParams>(serde_json::json!({"host": "x"})).is_err());
    }

    #[test]
    fn stream_metrics_defaults_and_refuses_unknown_fields() {
        assert_eq!(
            serde_json::from_value::<VrStreamMetricsParams>(serde_json::json!({})).unwrap(),
            VrStreamMetricsParams { limit: None }
        );
        assert_eq!(
            serde_json::from_value::<VrStreamMetricsParams>(serde_json::json!({"limit": 8})).unwrap().limit,
            Some(8)
        );
        assert!(serde_json::from_value::<VrStreamMetricsParams>(serde_json::json!({"reset": true})).is_err());
    }
}
