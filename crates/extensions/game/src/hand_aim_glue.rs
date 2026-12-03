//! Hand aim's game side (docs/extensions/game/vr-head-look.md, "Hand
//! aim"; the pure part is `input::hand_aim`): on foot, with the headset's
//! controllers posted, the right hand's aim ray sets the player's look.
//!
//! One tick row, after the touch turn and the head-look overtake:
//!
//! 1. the hand ray is cast read-only from the hand ([`crate::aim_hit`],
//!    the planner and flags the shot's own obstruction ray uses);
//! 2. `input::hand_aim` turns the hit into the yaw and pitch from the
//!    unit's eye (the shot's origin) through that point, and the player
//!    control's `E+0x10/+0x14` are written ([`crate::touch_glue::face`],
//!    the write touch look and the overtake make), so retail's own muzzle
//!    turn lands the shot where the hand points;
//! 3. the rig heading goes to the renderer (`immersive::set_rig`: the eyes
//!    ride the retail camera's position at that heading, level, and the
//!    head supplies pitch and roll) and the left stick's rotation to the
//!    headset pad (`hand_aim::set_pad`).
//!
//! Off, with the rig and the pad adjustment released: no hands posted (or
//! the right hand's pose unusable), no headset pose, a vehicle seat, a
//! chase camera, a cinematic, or look locked (scripted control). The next
//! tick on reseeds the rig from the game's own yaw. The game's input is the
//! pad (centred right stick) and the yaw/pitch write, both in the action;
//! the hand ray's cast is read-only. Hand aim is host input outside the
//! pad record, so a snapshot is refused while it is live.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use hooks::{Builder, Feature, Manifest, Registry};
use input::hand_aim::{Frame, HandAim};
use input::hands::{OK_ORIENTATION, OK_POSITION};

use crate::layout_glue::Gm;

/// The feature's name (`H2_FEATURES=-hand-aim` leaves the look to the
/// controller's stick, whatever the hands do).
pub const FEATURE: &str = "hand-aim";

/// The fallback tick length, seconds.
const TICK: f32 = 1.0 / 30.0;

/// Whether the right hand is posted with a usable pose.
pub fn right_hand_usable(hands: Option<[input::hands::Hand; 2]>) -> Option<input::hands::Hand> {
    hands.map(|h| h[1]).filter(|h| h.ok & OK_ORIENTATION != 0 && h.ok & OK_POSITION != 0)
}

/// What the tick needs to know before it aims.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gates {
    /// A headset pose is held and the renderer has a retail camera.
    pub headset: bool,
    pub hand: bool,
    pub on_foot: bool,
    pub chase: bool,
    pub cinematic: bool,
    pub look_locked: bool,
}

impl Gates {
    /// Whether hand aim drives the look.
    pub fn live(&self) -> bool {
        self.headset && self.hand && self.on_foot && !self.chase && !self.cinematic && !self.look_locked
    }
}

/// What the newest tick saw and decided, for `vr.rig`
/// (docs/extensions/agent/agent-api-input.md).
#[derive(Clone, Copy, Debug)]
pub struct Last {
    /// Hand aim ticks so far (a paused game holds it).
    pub ticks: u64,
    pub at: Instant,
    pub gates: Gates,
    pub live: bool,
    /// The tick's input and decision; `None` when a gate was shut.
    pub frame: Option<Frame>,
    pub output: Option<input::hand_aim::Output>,
    /// The right hand's grip position in LOCAL, metres.
    pub grip_p: Option<[f32; 3]>,
    /// The hand ray's origin and direction the tick cast, and its hit
    /// distance (`None` for a miss or a declined cast).
    pub ray: Option<([f32; 3], [f32; 3])>,
    pub hit: Option<f32>,
    /// The facing written after the pitch clamp, and the clamp's limits.
    pub written: Option<(f32, f32)>,
    pub limits: Option<(f32, f32)>,
    /// The shot the unit fires next, after the facing was written.
    pub shot: Option<crate::aim_hit::Shot>,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);
#[cfg(feature = "gpu")]
static TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The newest tick's record; `None` before the first.
pub fn last() -> Option<Last> {
    *LAST.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(feature = "gpu")]
fn note(last: Last) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(last);
}

/// The game's yaw in player control record `pc`.
fn read_yaw<M: Gm>(m: &M, pc: u32) -> Option<f32> {
    m.u32(pc.wrapping_add(crate::touch_glue::PC_YAW)).map(f32::from_bits).filter(|v| v.is_finite())
}

/// One live tick against player control record `pc`: reads the game's yaw,
/// steps `aim`, writes the facing. `None` (and nothing written) when the
/// record does not read or the write fails.
#[cfg(test)]
fn apply<M: Gm>(
    m: &mut M,
    aim: &mut HandAim,
    pc: u32,
    frame: Frame,
    trace: impl FnOnce([f32; 3], [f32; 3]) -> Option<f32>,
) -> Option<input::hand_aim::Output> {
    let yaw = read_yaw(m, pc)?;
    let out = aim.step(&Frame { game_yaw: yaw, ..frame }, trace);
    crate::touch_glue::face(m, pc, out.yaw, out.pitch).then_some(out)
}

/// Shared between the tick and the snapshot gate.
#[derive(Default)]
struct State {
    aim: HandAim,
    /// The right hand's soft snap (one per aiming hand).
    snap: input::hand_snap::SoftSnap,
    last: Option<Instant>,
}

fn release(st: &mut State, live: &AtomicBool) {
    st.aim.stop();
    st.snap.reset();
    st.last = None;
    live.store(false, Ordering::Relaxed);
    #[cfg(feature = "gpu")]
    native_render::immersive::set_rig(None);
    #[cfg(feature = "gpu")]
    native_render::immersive::set_aim_point_left(None);
    #[cfg(feature = "gpu")]
    native_render::hand_pose::set_gun_hand(None);
    input::hand_aim::set_pad(None, Instant::now());
}

/// The tick hook.
pub struct HandAimGlue;

impl Feature for HandAimGlue {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "Aim with the right hand in the headset")
            .doc("docs/extensions/game/vr-head-look.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        let st = Arc::new(Mutex::new(State::default()));
        let live = Arc::new(AtomicBool::new(false));
        #[cfg(feature = "gpu")]
        native_render::hand_pose::set_provider(Some(draw_hand));
        let (tick_st, tick_live) = (Arc::clone(&st), Arc::clone(&live));
        b.tick()
            .after("aim from the right hand", move |c| {
                #[cfg(feature = "gpu")]
                {
                    let mut st = tick_st.lock().unwrap_or_else(|e| e.into_inner());
                    tick(&c.ctx, &mut st, &tick_live);
                }
                #[cfg(not(feature = "gpu"))]
                {
                    let _ = (&c, &tick_st, &tick_live);
                }
                Ok(())
            })
            // The facing is written last: after the touch turn and the
            // head-look overtake, which it overrides while live.
            .after_feature(crate::touch_glue::FEATURE)
            .after_feature(crate::head_look_glue::FEATURE)
            .after_feature(crate::skulls_custom::FEATURE)
            .after_feature(crate::h1_hud_text::FEATURE)
            .after_feature(crate::cheats::FEATURE)
            .after_feature(crate::forge_glue::FEATURE)
            .after_feature(crate::hud_kit::FEATURE);
        b.snapshot(hooks::SnapshotPolicy::forbid_while(move || {
            live.load(Ordering::Relaxed).then(|| "hand aim is live (host input outside the pad record)".to_string())
        }));
        Ok(())
    }
}

/// The right hand's gun frame for a draw at `now`: the newest hand sample
/// carried to `now` by its velocities (`input::hands::at`) through the rig
/// heading `rig`. `None` when the right hand is not usable.
/// `head` is the head's `(orientation, position)` in LOCAL for the limits on
/// the gun (`input::hand_limits`); `None` leaves the hand's frame as posted.
pub fn gun_hand_at(
    rig: f32,
    head: Option<([f32; 4], [f32; 3])>,
    hands: Option<[input::hands::Hand; 2]>,
) -> Option<([f32; 3], [f32; 3], [f32; 3])> {
    let hand = right_hand_usable(hands)?;
    Some(input::hand_limits::gun_frame(rig, head, hand.grip.p, hand.aim.q))
}

/// What the first person's extract asks per draw
/// (`native_render::hand_pose::set_provider`): the gun moves with every
/// frame, not once a tick.
#[cfg(feature = "gpu")]
fn draw_hand() -> Option<native_render::hand_pose::DrawHands> {
    use native_render::hand_pose::{DrawHands, GunHand};
    let rig = native_render::immersive::rig()?;
    let head = native_render::immersive::latch().map(|p| p.head);
    let hands = input::hands::at(Instant::now());
    let both = OK_ORIENTATION | OK_POSITION;
    Some(DrawHands {
        right: gun_hand_at(rig, head, hands).map(|(offset, forward, up)| GunHand { offset, forward, up }),
        left_tracked: hands.is_some_and(|h| h[0].ok & both == both),
    })
}

#[cfg(feature = "gpu")]
fn tick(c: &hooks::TickCtx, st: &mut State, live: &AtomicBool) {
    use native_render::immersive;

    let now = Instant::now();
    let hand = right_hand_usable(input::hands::at(now));
    let pose = immersive::latch();
    let camera = immersive::retail_position();
    let mut m = c.memory();
    let pc = crate::touch_glue::record(&*m, 0);
    let gates = Gates {
        headset: pose.is_some() && camera.is_some(),
        hand: hand.is_some(),
        on_foot: pc.is_some() && crate::touch_glue::context(&*m, 0).seat == input::touch_layout::Seat::OnFoot,
        chase: immersive::chase(),
        cinematic: crate::aim_hit::cinematic(&*m).unwrap_or(false),
        look_locked: !matches!(m.u8(crate::touch_glue::LOOK_LOCKED), Ok(0)),
    };
    let ticks = TICKS.fetch_add(1, Ordering::Relaxed) + 1;
    let shut = |live: bool| Last {
        ticks,
        at: now,
        gates,
        live,
        frame: None,
        output: None,
        grip_p: hand.map(|h| h.grip.p),
        ray: None,
        hit: None,
        written: None,
        limits: None,
        shot: None,
    };
    let (Some(pose), Some(camera), Some(hand), Some(pc), true) = (pose, camera, hand, pc, gates.live()) else {
        note(shut(false));
        if st.last.is_some() {
            release(st, live);
        }
        return;
    };
    let unit = guest_layout::DatumHandle(m.u32(pc + crate::touch_glue::PC_UNIT).unwrap_or(u32::MAX));
    let Ok(Some(eye)) = crate::h1_hud_text::weapon::origin::eye(&*m, unit) else {
        note(shut(false));
        release(st, live);
        return;
    };
    let dt = st.last.map_or(TICK, |t| now.saturating_duration_since(t).as_secs_f32());
    let rx = input::backend::headset::Headset::global()
        .newest(now)
        .filter(|(_, age)| *age <= input::hands::HELD_FOR)
        .map_or(0.0, |(s, _)| s.rx);
    let reach = m.f32(crate::aim_hit::RAY_SCALE).ok().filter(|r| r.is_finite() && *r > 0.0).unwrap_or(50.0);
    let frame = Frame {
        dt,
        game_yaw: 0.0,
        // The shot's ray stays the hand's unless it points behind the head.
        aim_q: input::hand_limits::limit_ray(pose.head.0, hand.aim.q),
        aim_p: hand.aim.p,
        head_q: pose.head.0,
        camera,
        eye,
        reach,
        rx,
        zoom: immersive::zoom_now(),
    };
    let yaw = read_yaw(&*m, pc);
    let cast_ray = std::cell::Cell::new(None);
    let hit = std::cell::Cell::new(None);
    let trace = |origin: [f32; 3], dir: [f32; 3]| {
        cast_ray.set(Some((origin, dir)));
        let ray = crate::aim_hit::ray_from(&*m, 0, origin, dir).ok().flatten()?;
        let d = crate::aim_hit::cast(&mut m, &ray).filter(|d| d.is_finite());
        hit.set(d);
        d
    };
    let out = yaw.map(|yaw| st.aim.step(&Frame { game_yaw: yaw, ..frame }, trace));
    // Soft snap: the written facing leans toward the shot assist's target.
    let out = out.map(|mut o| {
        let target = crate::aim_hit::assist_target(&*m, unit).ok().flatten().map(|p| input::hand_aim::angles(eye, p));
        let (dy, dp) = st.snap.step_zoomed(dt, (o.yaw, o.pitch), target, frame.zoom > 1.0);
        o.yaw += dy;
        o.pitch += dp;
        o
    });
    let limits = crate::touch_glue::pitch_limits(&*m, pc);
    let out = out.filter(|out| crate::touch_glue::face(&mut *m, pc, out.yaw, out.pitch));
    let record = Last {
        ticks,
        at: now,
        gates,
        live: out.is_some(),
        frame: Some(Frame { game_yaw: yaw.unwrap_or(0.0), ..frame }),
        output: out,
        grip_p: Some(hand.grip.p),
        ray: cast_ray.get(),
        hit: hit.get(),
        written: out.map(|o| (o.yaw.rem_euclid(std::f32::consts::TAU), o.pitch.clamp(limits.0, limits.1))),
        limits: Some(limits),
        shot: None,
    };
    match out {
        Some(out) => {
            st.last = Some(now);
            // The shot's landing point from the facing just written (the
            // head-look row earlier this tick cast the previous one).
            immersive::set_aim_point(crate::aim_hit::point(&mut m, 0));
            immersive::set_aim_point_left(crate::aim_hit::left_point(&mut m, 0));
            note(Last { shot: crate::aim_hit::shot(&*m, 0).ok().flatten(), ..record });
            let (offset, forward, up) =
                input::hand_limits::gun_frame(out.rig, Some(pose.head), hand.grip.p, hand.aim.q);
            native_render::hand_pose::set_gun_hand(Some(native_render::hand_pose::GunHand { offset, forward, up }));
            live.store(true, Ordering::Relaxed);
            immersive::set_rig(Some(out.rig));
            input::hand_aim::set_pad(Some(input::hand_aim::PadAdjust { rotate: out.rotate }), now);
        }
        None => {
            note(record);
            release(st, live)
        }
    }
}

/// Adds hand aim to `registry`: from then, with the controllers posted, the
/// right hand aims.
pub fn install(registry: &mut Registry) -> anyhow::Result<bool> {
    let added = registry.add(&HandAimGlue).map_err(|e| anyhow::anyhow!("hand aim: {e}"))?;
    if !added {
        logging::info!(target: "hand_aim", "off (H2_FEATURES); the right stick aims in the headset");
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::hands::{Hand, Pose};
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake(BTreeMap<u32, u8>);
    impl Gm for Fake {
        fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
            out.iter_mut().enumerate().all(|(i, b)| self.0.get(&(addr + i as u32)).map(|v| *b = *v).is_some())
        }
        fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
            data.iter().enumerate().for_each(|(i, b)| {
                self.0.insert(addr + i as u32, *b);
            });
            true
        }
    }

    const PC: u32 = 0x1000;

    fn record(yaw: f32, pitch: f32) -> Fake {
        let mut f = Fake::default();
        for (o, v) in [
            (crate::touch_glue::PC_YAW, yaw),
            (crate::touch_glue::PC_PITCH, pitch),
            (crate::touch_glue::PC_PITCH_MIN, -1.0),
            (crate::touch_glue::PC_PITCH_MAX, 1.0),
        ] {
            f.set_u32(PC + o, v.to_bits());
        }
        f
    }

    fn frame() -> Frame {
        Frame {
            dt: TICK,
            game_yaw: 0.0,
            aim_q: [0.0, 0.0, 0.0, 1.0],
            aim_p: [0.0; 3],
            head_q: [0.0, 0.0, 0.0, 1.0],
            camera: [0.0; 3],
            eye: [0.0; 3],
            reach: 50.0,
            rx: 0.0,
            zoom: 1.0,
        }
    }

    fn f32_at(f: &Fake, o: u32) -> f32 {
        f32::from_bits(f.u32(PC + o).unwrap())
    }

    fn hand(ok: u8) -> Hand {
        let pose = Pose { q: [0.0, 0.0, 0.0, 1.0], p: [0.0; 3] };
        Hand { grip: pose, aim: pose, ok, ..Hand::default() }
    }

    #[test]
    fn a_live_tick_writes_the_hands_yaw_and_clamped_pitch() {
        let mut f = record(1.0, 0.0);
        let mut aim = HandAim::new();
        // A hand raised 80 degrees: past the record's +-1 rad limit.
        let a = 80f32.to_radians() / 2.0;
        let fr = Frame { aim_q: [a.sin(), 0.0, 0.0, a.cos()], ..frame() };
        let out = apply(&mut f, &mut aim, PC, fr, |_, _| None).unwrap();
        assert!((f32_at(&f, crate::touch_glue::PC_YAW) - 1.0).abs() < 1e-3, "seeded from the game's yaw: straight ahead");
        assert_eq!(f32_at(&f, crate::touch_glue::PC_PITCH), 1.0, "clamped to the unit's limit");
        assert!(out.pitch > 1.2, "the raw direction is what the hand asked");
    }

    #[test]
    fn nothing_is_written_when_the_record_does_not_read() {
        let mut f = Fake::default();
        let mut aim = HandAim::new();
        assert!(apply(&mut f, &mut aim, PC, frame(), |_, _| None).is_none());
        assert!(f.0.is_empty());
        assert!(aim.rig().is_none(), "and the rig was not seeded");
    }

    #[test]
    fn hand_aim_is_live_only_with_every_gate_open() {
        let open = Gates { headset: true, hand: true, on_foot: true, ..Gates::default() };
        assert!(open.live());
        assert!(!Gates::default().live(), "no hands, no headset: retail untouched");
        for off in [
            Gates { headset: false, ..open },
            Gates { hand: false, ..open },
            Gates { on_foot: false, ..open },
            Gates { chase: true, ..open },
            Gates { cinematic: true, ..open },
            Gates { look_locked: true, ..open },
        ] {
            assert!(!off.live(), "{off:?}");
        }
    }

    #[test]
    fn the_right_hand_needs_both_pose_bits() {
        assert!(right_hand_usable(None).is_none(), "no hands posted");
        assert!(right_hand_usable(Some([hand(3), hand(3)])).is_some());
        assert!(right_hand_usable(Some([hand(3), hand(OK_POSITION)])).is_none());
        assert!(right_hand_usable(Some([hand(3), hand(OK_ORIENTATION)])).is_none());
        assert!(right_hand_usable(Some([hand(0), hand(3)])).is_some(), "the left hand is not asked");
    }

    #[test]
    fn the_draw_hand_is_the_newest_sample_carried_forward() {
        let pose = Pose { q: [0.0, 0.0, 0.0, 1.0], p: [0.0, 0.0, -0.4] };
        let moving = Hand { grip: pose, aim: pose, v: [0.0, 0.0, -1.0], ok: 3, ..Hand::default() };
        let at_sample = gun_hand_at(0.0, None, Some([moving, moving])).unwrap();
        let later = moving.extrapolated(0.02);
        let at_draw = gun_hand_at(0.0, None, Some([later, later])).unwrap();
        assert!(at_draw.0 != at_sample.0, "a later draw places the gun further along the hand's motion");
        // The rig heading turns the offset: the same hand 90 degrees left.
        let turned = gun_hand_at(std::f32::consts::FRAC_PI_2, None, Some([moving, moving])).unwrap();
        assert!(turned.0 != at_sample.0);
        assert!(gun_hand_at(0.0, None, Some([moving, hand(OK_POSITION)])).is_none(), "an unusable right hand gives none");
        assert!(gun_hand_at(0.0, None, None).is_none());
    }

    /// `a * b` for `[x, y, z, w]` quaternions.
    #[cfg(feature = "gpu")]
    fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
        let [ax, ay, az, aw] = a;
        let [bx, by, bz, bw] = b;
        [
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz,
        ]
    }

    /// The whole chain a draw runs: a known controller pose (LOCAL, the
    /// recentred frame) through `gun_hand_at` and `hand_pose::gun_transform`
    /// moves the retail weapon root onto the controller as the headset's eye
    /// sees it (`immersive::eye_camera` on the rig base): the grip at the
    /// controller's metres from the eye, the barrel along its aim.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_known_controller_holds_the_guns_grip_and_aims_its_barrel() {
        use native_render::{hand_pose, immersive};
        let _scale = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let cross = |a: [f32; 3], b: [f32; 3]| {
            [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
        };
        let near = |a: f32, b: f32, what: &str| assert!((a - b).abs() < 2e-3, "{what}: {a} vs {b}");
        let rig = 0.7f32;
        // The retail camera at the unit's eye, pitched by hand aim's write.
        let (p, k) = 0.3f32.sin_cos();
        let retail = frame_scene::Camera {
            position: [5.0, -3.0, 2.0],
            forward: [rig.cos() * k, rig.sin() * k, p],
            up: [-rig.cos() * p, -rig.sin() * p, k],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 640, 480],
            near: 0.015625,
            far: 1024.0,
        };
        // Where the guest posed the weapon's root: low right, ahead, turned.
        let c = hand_pose::camera_frame(&retail).unwrap();
        let (s10, c10) = 10f32.to_radians().sin_cos();
        let root = frame_scene::NodeMatrix {
            position: c.point([0.2, -0.08, -0.1]),
            forward: c.vector([c10, s10, 0.0]),
            left: c.vector([-s10, c10, 0.0]),
            up: c.up,
            scale: 1.0,
        };
        // The controller: grip 0.2 m right, 0.3 m down, 0.4 m ahead of the
        // recentred head; aimed 20 degrees up, then turned 15 degrees left.
        let half = |deg: f32| (deg.to_radians() / 2.0).sin_cos();
        let ((sp, cp), (sy, cy)) = (half(20.0), half(15.0));
        let aim_q = qmul([0.0, sy, 0.0, cy], [sp, 0.0, 0.0, cp]);
        let grip_p = [0.2, -0.3, -0.4];
        let hand = Hand {
            grip: Pose { q: aim_q, p: grip_p },
            aim: Pose { q: aim_q, p: [0.2, -0.28, -0.45] },
            ok: 3,
            ..Hand::default()
        };
        let (offset, forward, up) = gun_hand_at(rig, None, Some([hand, hand])).unwrap();
        let x = hand_pose::gun_transform(&retail, &hand_pose::GunHand { offset, forward, up }, Some(&root)).unwrap();
        // The eye of a head at the recentre point, level, looking ahead.
        let eye = immersive::eye_camera(
            &immersive::rig_base(&retail, rig),
            ([0.0, 0.0, 0.0, 1.0], [0.0; 3], [-0.8, 0.8, 0.8, -0.8]),
        );
        let (f, u) = (eye.forward, eye.up);
        let r = cross(f, u);
        let m = frame_types::world_scale::unit_m();
        let g = x.point(root.position);
        let d = [0, 1, 2].map(|i| (g[i] - eye.position[i]) * m);
        near(dot(d, r), 0.2, "grip right of the eye, metres");
        near(dot(d, u), -0.3, "grip below the eye");
        near(dot(d, f), 0.4, "grip ahead of the eye");
        let b = x.vector(root.forward);
        let (s20, c20) = 20f32.to_radians().sin_cos();
        let (s15, c15) = 15f32.to_radians().sin_cos();
        // The aim's -z in LOCAL: (-cos20 sin15, sin20, -cos20 cos15).
        near(dot(b, r), -c20 * s15, "barrel turned left");
        near(dot(b, u), s20, "barrel raised");
        near(dot(b, f), c20 * c15, "barrel ahead");
        near(dot(x.vector(root.up), u), c20, "the gun's top is the controller's up");
    }

    #[test]
    fn the_snapshot_gate_follows_the_live_flag() {
        let live = AtomicBool::new(false);
        let mut st = State::default();
        let mut f = record(0.0, 0.0);
        apply(&mut f, &mut st.aim, PC, frame(), |_, _| None).unwrap();
        live.store(true, Ordering::Relaxed);
        release(&mut st, &live);
        assert!(!live.load(Ordering::Relaxed));
        assert!(st.aim.rig().is_none(), "released: reseeds next time");
    }
}
