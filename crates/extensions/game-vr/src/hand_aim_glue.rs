//! Hand aim's game side (docs/extensions/game/vr-head-look.md, "Hand
//! aim"; the pure part is `input_hands::hand_aim`): on foot, with the headset's
//! controllers posted, the right hand's aim ray sets the player's look.
//!
//! One tick row, after the touch turn and the head-look overtake, reads
//! only the sim's own state and the inputs admitted for the tick
//! (`input_hands::hand_admit`; docs/extensions/game/vr-head-look.md, "Admitted
//! inputs"): the head and hand poses and the right stick as posted (no
//! extrapolation), the retail view record's position, the unit's zoom,
//! the director's kind and the cinematic byte from guest memory, the game
//! tick for time. Nothing the renderer holds, no clock.
//!
//! 1. the hand ray is cast read-only from the hand ([`crate::aim_hit`],
//!    the planner and flags the shot's own obstruction ray uses);
//! 2. `input_hands::hand_aim` turns the hit into the yaw and pitch from the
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
use timeline::host_clock::Instant;

#[cfg(any(feature = "gpu", test))]
use input_hands::hand_admit::Admission;
#[cfg(feature = "gpu")]
use input_hands::hand_admit::Admitted;

use hooks::{Builder, Feature, Manifest, Registry};
use input_hands::hand_aim::Frame;
#[cfg(any(feature = "gpu", test))]
use input_hands::hand_aim::HandAim;
use input_hands::hands::{OK_ORIENTATION, OK_POSITION};

use crate::layout_glue::Gm;

/// The feature's name (`H2_FEATURES=-hand-aim` leaves the look to the
/// controller's stick, whatever the hands do).
pub const FEATURE: &str = "hand-aim";

/// The fallback tick length, seconds.
#[cfg(any(feature = "gpu", test))]
const TICK: f32 = 1.0 / 30.0;

/// Whether the right hand is posted with a usable pose.
pub fn right_hand_usable(hands: Option<[input_hands::hands::Hand; 2]>) -> Option<input_hands::hands::Hand> {
    hands.map(|h| h[1]).filter(|h| h.ok & OK_ORIENTATION != 0 && h.ok & OK_POSITION != 0)
}

/// Whether the left hand is posted with a usable pose.
pub fn left_hand_usable(hands: Option<[input_hands::hands::Hand; 2]>) -> Option<input_hands::hands::Hand> {
    hands.map(|h| h[0]).filter(|h| h.ok & OK_ORIENTATION != 0 && h.ok & OK_POSITION != 0)
}

/// What the tick needs to know before it aims.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gates {
    /// A headset pose is held and the local observer has a valid camera.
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
    pub output: Option<input_hands::hand_aim::Output>,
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
#[cfg(any(feature = "gpu", test))]
fn read_yaw<M: Gm>(m: &M, pc: u32) -> Option<f32> {
    m.u32(pc.wrapping_add(crate::touch_glue::PC_YAW)).map(f32::from_bits).filter(|v| v.is_finite())
}

/// The biped's body forward for facing `yaw`: level, then made
/// perpendicular to `up` (a slope) and normalised. Level when `up` is not a
/// usable vector.
pub fn body_forward(yaw: f32, up: [f32; 3]) -> [f32; 3] {
    let level = [yaw.cos(), yaw.sin(), 0.0];
    let d = level[0] * up[0] + level[1] * up[1] + level[2] * up[2];
    let f = [level[0] - d * up[0], level[1] - d * up[1], level[2] - d * up[2]];
    let len = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
    if up.iter().all(|v| v.is_finite()) && len > 1e-3 { [f[0] / len, f[1] / len, f[2] / len] } else { level }
}

/// Turns the unit's body to face `yaw` at once, at any angle from where it
/// stood. Retail's facing update turns the body toward the control's facing
/// at its own rate, and the aim clamp (`cba50`) limits the aim to the body's
/// frame, so a head or hand yaw far from the body would lag or be clamped;
/// with the body's forward at the player's yaw the shot goes where the
/// player looks. `body` is the unit object's body address.
pub fn face_body<M: Gm>(m: &mut M, body: u32, yaw: f32) -> bool {
    use guest_layout::object::Object;
    let (at_up, at_fwd) = (body.wrapping_add(Object::UP.offset), body.wrapping_add(Object::FORWARD.offset));
    let up = [0, 4, 8].map(|k| m.u32(at_up + k).map_or(f32::NAN, f32::from_bits));
    let f = body_forward(yaw, up);
    f.iter().enumerate().all(|(k, v)| m.wr(at_fwd + 4 * k as u32, &v.to_le_bytes()))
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
) -> Option<input_hands::hand_aim::Output> {
    let yaw = read_yaw(m, pc)?;
    let out = aim.step(&Frame { game_yaw: yaw, ..frame }, trace);
    crate::touch_glue::face(m, pc, out.yaw, out.pitch).then_some(out)
}

/// Shared between the tick and the snapshot gate.
#[derive(Default)]
#[cfg(any(feature = "gpu", test))]
struct State {
    aim: HandAim,
    /// The right hand's soft snap (one per aiming hand).
    snap: input_hands::hand_snap::SoftSnap,
    /// The tick of the last live step, for the step's `dt`.
    last: Option<u64>,
    /// The headset's admitted inputs for seat 0.
    admit: Admission,
    /// The timeline and tick the row last ran on: a second run on one tick
    /// does nothing, and a tick that goes back (an undo, a restore) or a
    /// change of timeline forgets what was latched.
    #[cfg(feature = "gpu")]
    ran: Option<(bool, u64)>,
    /// Row runs outside a game (no game time to count).
    #[cfg(feature = "gpu")]
    rows: u64,
    /// The gun in the right hand this tick, from its grip data: the shot
    /// starts at its muzzle (`input_hands::gun_aim`).
    gun: Option<input_hands::gun_aim::Gun>,
    held: input_hands::gun_aim::HeldAim,
    /// The left hand's grip position in LOCAL when it may steady the gun.
    support: Option<[f32; 3]>,
    /// Whether the right hand is at rest (`input_hands::hand_rest`): while it is,
    /// hand aim is let go and the head aims.
    #[cfg(feature = "gpu")]
    rest: input_hands::hand_rest::HandRest,
    /// How far the gun is blended from the hand's pose to retail's (0..1),
    /// and the pose it was last drawn at, held while it blends out.
    #[cfg(feature = "gpu")]
    rest_blend: f32,
    #[cfg(feature = "gpu")]
    held_pose: Option<native_render::hand_pose::GunHand>,
    /// The loaded map's weapon tag names, for the grip data of the held gun.
    #[cfg(feature = "gpu")]
    names: Option<(String, std::collections::HashMap<u32, String>)>,
}

/// The game ticks a second the step's `dt` counts in.
#[cfg(any(feature = "gpu", test))]
const TICKS_PER_SECOND: f32 = input_hands::hand_admit::TICKS_PER_SECOND as f32;

/// What one aim step reads: the admitted inputs and the sim's state at the
/// tick, nothing from the renderer.
#[derive(Clone, Copy, Debug)]
pub struct Inputs {
    pub tick: u64,
    /// The admitted head's orientation and the right hand.
    pub head_q: [f32; 4],
    pub head_p: [f32; 3],
    pub hand: input_hands::hands::Hand,
    pub rx: f32,
    /// The retail view's position and the shot's origin, world units.
    pub camera: [f32; 3],
    pub eye: [f32; 3],
    pub reach: f32,
    /// The unit's weapon zoom magnification (1 unzoomed).
    pub zoom: f32,
    pub yaw: f32,
    /// The shot assist's target, for the soft snap.
    pub assist: Option<[f32; 3]>,
}

/// One step of the aim over `inputs`: the frame it read and what it
/// decided, the soft snap applied. Time is the game tick's.
#[cfg(any(feature = "gpu", test))]
fn aim_step(
    st: &mut State,
    i: &Inputs,
    trace: impl FnOnce([f32; 3], [f32; 3]) -> Option<f32>,
) -> (Frame, input_hands::hand_aim::Output) {
    let dt = st.last.map_or(TICK, |t| i.tick.saturating_sub(t).max(1) as f32 / TICKS_PER_SECOND);
    // The gun points along the controller, or along the line between the
    // hands when the left one is on its barrel, and the shot starts at its
    // muzzle; with no grip data the controller's own ray stands.
    let held = st.held.step(st.gun, Some((i.head_q, i.head_p)), i.hand.grip.p, i.hand.aim.q, st.support, dt);
    // The shot's ray stays the hand's unless it points behind the head.
    let aim_q = input_hands::hand_limits::limit_ray(i.head_q, held);
    let aim_p = st.gun.as_ref().map_or(i.hand.aim.p, |g| {
        let grip = g.grip_position(Some((i.head_q, i.head_p)), i.hand.grip.p, aim_q);
        input_hands::gun_aim::muzzle(g, grip, aim_q)
    });
    let frame = Frame {
        dt,
        game_yaw: i.yaw,
        aim_q,
        aim_p,
        head_q: i.head_q,
        camera: i.camera,
        eye: i.eye,
        reach: i.reach,
        rx: i.rx,
        zoom: i.zoom,
    };
    let mut out = st.aim.step(&frame, trace);
    // Soft snap: the written facing leans toward the shot assist's target.
    let target = i.assist.map(|p| input_hands::hand_aim::angles(i.eye, p));
    let (dy, dp) = st.snap.step_zoomed(dt, (out.yaw, out.pitch), target, frame.zoom > 1.0);
    out.yaw += dy;
    out.pitch += dp;
    (frame, out)
}

/// The weapon's zoom magnification from the sim: retail's own camera
/// function's ratio (`fov_row`, set each camera update) while the unit's
/// zoom level says it is zoomed, else 1. Not the scope ring the eyes draw.
#[cfg(feature = "gpu")]
fn sim_zoom(m: &dyn guest_layout::GuestMemory) -> f32 {
    if crate::aim_hit::zoomed(m, 0).unwrap_or(false) { input::touch_look::zoom().max(1.0) } else { 1.0 }
}

/// Whether player 0's director is the vehicle chase camera
/// (`render_bridge::scene_step`'s test, read from the sim's own record).
#[cfg(feature = "gpu")]
fn sim_chase(m: &dyn guest_layout::GuestMemory) -> bool {
    /// `engine::camera_mode::director_kind`'s `Following` callback.
    const FOLLOWING: u32 = 0x0023_cbb0;
    m.u32(engine::camera_mode::CAMERAS + 0xc) == Ok(FOLLOWING)
}

#[cfg(any(feature = "gpu", test))]
fn release(st: &mut State, live: &AtomicBool) {
    release_with(st, live, true);
}

/// [`release`]; `pose` false leaves the gun drawn at the hand (it is
/// blending to retail's pose, `input_hands::hand_rest::blend_step`).
#[cfg(any(feature = "gpu", test))]
fn release_with(st: &mut State, live: &AtomicBool, pose: bool) {
    sim_bridge::sim_weapon_fire::set_offhand_aim(None);
    st.gun = None;
    st.support = None;
    st.held = Default::default();
    input_hands::gun_aim::publish(st.held);
    st.aim.stop();
    st.snap.reset();
    st.last = None;
    live.store(false, Ordering::Relaxed);
    #[cfg(feature = "gpu")]
    native_render::immersive::set_rig(None);
    #[cfg(feature = "gpu")]
    native_render::immersive::set_aim_point_left(None);
    #[cfg(feature = "gpu")]
    if pose {
        native_render::hand_pose::set_gun_hand(None);
    }
    #[cfg(not(feature = "gpu"))]
    let _ = pose;
    input_hands::hand_aim::set_pad(None, Instant::now());
}

/// The tick hook.
pub struct HandAimGlue;

impl Feature for HandAimGlue {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "Aim with the right hand in the headset")
            .doc("docs/extensions/game/vr-head-look.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        #[cfg(feature = "gpu")]
        let st = Arc::new(Mutex::new(State::default()));
        let live = Arc::new(AtomicBool::new(false));
        #[cfg(feature = "gpu")]
        native_render::hand_pose::set_provider(Some(draw_hand));
        #[cfg(feature = "gpu")]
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
                    let _ = &c;
                }
                Ok(())
            })
            // The facing is written last: after the touch turn and the
            // head-look overtake, which it overrides while live.
            .after_feature(crate::touch_glue::FEATURE)
            .after_feature(crate::head_look_glue::FEATURE)
            .after_feature(crate::skulls_custom::FEATURE)
            .after_feature(crate::feature_ids::H1_HUD_TEXT)
            .after_feature(crate::cheats::FEATURE)
            .after_feature(crate::feature_ids::FORGE)
            .after_feature(crate::hud_kit::FEATURE);
        b.snapshot(hooks::SnapshotPolicy::forbid_while(move || {
            live.load(Ordering::Relaxed).then(|| "hand aim is live (host input outside the pad record)".to_string())
        }));
        Ok(())
    }
}

/// The right hand's gun frame for a draw at `now`: the newest hand sample
/// carried to `now` by its velocities (`input_hands::hands::at`) through the rig
/// heading `rig`. `None` when the right hand is not usable.
/// `head` is the head's `(orientation, position)` in LOCAL for the limits on
/// the gun (`input_hands::hand_limits`); `None` leaves the hand's frame as posted.
pub fn gun_hand_at(
    rig: f32,
    head: Option<([f32; 4], [f32; 3])>,
    hands: Option<[input_hands::hands::Hand; 2]>,
) -> Option<([f32; 3], [f32; 3], [f32; 3])> {
    Some(right_frame(input_hands::gun_aim::held(), rig, head, right_hand_usable(hands)?))
}

fn right_frame(
    held: input_hands::gun_aim::HeldAim,
    rig: f32,
    head: Option<([f32; 4], [f32; 3])>,
    hand: input_hands::hands::Hand,
) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let q = held.orientation.unwrap_or(hand.aim.q);
    match held.gun {
        Some(gun) => gun.draw_frame(rig, head, hand.grip.p, q),
        None => input_hands::hand_limits::gun_frame(rig, head, hand.grip.p, q),
    }
}

/// [`gun_hand_at`] for the left controller: the frame a dual-wielded left
/// gun (slot 1) is drawn at. Render only; aim never reads it. `None` when
/// the left hand is not usable, which leaves the gun with the right one.
pub fn left_gun_hand_at(
    rig: f32,
    head: Option<([f32; 4], [f32; 3])>,
    hands: Option<[input_hands::hands::Hand; 2]>,
) -> Option<([f32; 3], [f32; 3], [f32; 3])> {
    let hand = left_hand_usable(hands)?;
    Some(input_hands::hand_limits::gun_frame(rig, head, hand.grip.p, hand.aim.q))
}

/// The admitted left controller's shot direction in game-world axes.
/// `None` when the left hand or head pose was not admitted and usable.
#[cfg(any(feature = "gpu", test))]
fn offhand_direction(
    rig: f32,
    head: Option<([f32; 4], [f32; 3])>,
    hands: Option<[input_hands::hands::Hand; 2]>,
) -> Option<[f32; 3]> {
    let (head_q, _) = head?;
    let hand = left_hand_usable(hands)?;
    let aim_q = input_hands::hand_limits::limit_ray(head_q, hand.aim.q);
    let (_, direction, _) = input_hands::hand_aim::gun_frame(rig, hand.grip.p, aim_q);
    let length = direction.iter().map(|v| v * v).sum::<f32>().sqrt();
    (direction.iter().all(|v| v.is_finite()) && length.is_finite() && length > 1e-6)
        .then(|| direction.map(|v| v / length))
}

/// The gun in the right hand, from its tag's grip data: the weapon's muzzle
/// in the controller's frame. `None` with no weapon, no tag name or no muzzle
/// point (a weapon the grip tables do not measure).
#[cfg(feature = "gpu")]
fn held_gun(
    mem: &dyn guest_layout::GuestMemory,
    pc: u32,
    names: &mut Option<(String, std::collections::HashMap<u32, String>)>,
    left_free: bool,
) -> Option<input_hands::gun_aim::Gun> {
    use guest_layout::{DatumHandle, Unit, object::Object, view::objects};

    let unit = DatumHandle(mem.u32(pc + crate::touch_glue::PC_UNIT).ok()?);
    let (_, body) = objects::get(mem, unit).ok()??;
    let weapon = Unit::at(body.addr).held_weapon(mem).ok()??;
    let (_, weapon) = objects::get(mem, DatumHandle(weapon.0)).ok()??;
    let def = mem.u32(weapon.addr + Object::DEFINITION.offset).ok()?;
    let name = crate::grunt_carry_glue::tag_name(names, mem, def)?;
    let grip = native_render::hand_pose::stock_or_typical(name);
    input_hands::gun_aim::Gun::from_grip(grip.point, grip.tip, grip.axis, grip.roll_deg, frame_types::world_scale::unit_m(), left_free,
        grip.support.map(|s| input_hands::gun_aim::Support { palm: s.palm(), shoulder: s.shoulder, settle_s: s.settle_s }))
}

#[cfg(feature = "gpu")]
fn offhand_weapon(mem: &dyn guest_layout::GuestMemory, pc: u32) -> Option<(u32, u32)> {
    use guest_layout::{DatumHandle, Unit, view::objects};

    let unit = DatumHandle(mem.u32(pc + crate::touch_glue::PC_UNIT).ok()?);
    let (_, body) = objects::get(mem, unit).ok()??;
    let slot = mem.u8(body.addr + Unit::LEFT_WEAPON_INDEX.offset).ok()? as i8;
    let weapon = Unit::at(body.addr).weapon(mem, slot).ok()??;
    objects::get(mem, DatumHandle(weapon.0)).ok()??;
    Some((unit.0, weapon.0))
}

/// What the first person's extract asks per draw
/// (`native_render::hand_pose::set_provider`): the gun moves with every
/// frame, not once a tick.
#[cfg(feature = "gpu")]
fn draw_hand() -> Option<native_render::hand_pose::DrawHands> {
    use native_render::hand_pose::{DrawHands, GunHand};
    let rig = native_render::immersive::rig()?;
    let head = native_render::immersive::latch().map(|p| p.head);
    let hands = input_hands::hands::at(Instant::now());
    let gun = |(offset, forward, up)| GunHand { offset, forward, up };
    let held = input_hands::gun_aim::held();
    Some(DrawHands {
        support_engaged: held.orientation.is_some(),
        support_blocked: held.gun.is_some_and(|g| !g.left_free) || crate::hand_authority::owned()[0],
        right: right_hand_usable(hands).map(|h| right_frame(held, rig, head, h)).map(gun),
        left: left_gun_hand_at(rig, head, hands).map(gun),
        // The headset in the hands' frame: the arms hang their shoulders from it.
        head: head.map(|(q, p)| gun(input_hands::hand_aim::gun_frame(rig, p, q))),
    })
}

#[cfg(feature = "gpu")]
fn tick(c: &hooks::TickCtx, st: &mut State, live: &AtomicBool) {
    use input::touch_layout::Seat;
    use native_render::immersive;
    use vr_tuning::controls::Place;

    // The fire phase precedes this row, so this publication is consumed by
    // the next tick. Clear first so every closed gate and early return falls
    // back to the retail/right aim.
    sim_bridge::sim_weapon_fire::set_offhand_aim(None);
    let now = Instant::now();
    let mut m = c.memory();
    let game = crate::coop_players::game_tick(&*m).map(u64::from);
    let (in_game, tick) = match game {
        Some(t) => (true, t),
        None => {
            st.rows += 1;
            (false, st.rows)
        }
    };
    match st.ran {
        Some((g, t)) if g == in_game && t == tick => return,
        Some((g, t)) if g != in_game || tick < t => {
            st.admit.clear();
            release(st, live);
        }
        _ => {}
    }
    st.ran = Some((in_game, tick));
    // Admit the tick's poses and count motion detections for diagnostics.
    // A hand holding a world interaction (a weapon pickup or toss, the Grunt
    // carry, the shield) fires no gesture: the one hand authority's owned().
    let mut adm: Admitted = st.admit.step_masked(tick, input_hands::hand_admit::drain(0), crate::hand_authority::owned());
    let pad = input_hands::headset::Headset::global();
    pad.note_gestures(tick, adm.fired);
    // The left grip is a grab only for a squeeze that began in reach of
    // something to grab; one that began away is the grenade or the left
    // weapon (`input_hands::grip_role`). The right grip stays raw here (a
    // toss holds it ahead of a swap); the Grunt carry gates its own.
    let left_grabs = pad.grabs(input_hands::grip_role::Hand::Left);
    adm.left_grip &= left_grabs;
    adm.left_tap &= left_grabs;
    let hand = right_hand_usable(adm.hands);
    let head = adm.head;
    let rig = immersive::rig();
    let camera = if head.is_some() || rig.is_some() {
        // The frame uses the same local-user store. Release guest memory
        // before borrowing it, then read the observer under guest memory.
        drop(m);
        let locals = sim_bridge::world::with_players(|players| {
            if players.globals.addr == 0 {
                engine::view_records::Locals::NONE
            } else {
                let globals = &players.globals.record;
                engine::view_records::Locals {
                    count: globals.local_player_count() as i16,
                    players: globals.local_users(),
                }
            }
        });
        m = c.memory();
        engine::view_records::seat_camera_origin(&*m, locals, 0).ok().flatten()
    } else {
        None
    };
    let pc = crate::touch_glue::record(&*m, 0);
    let seat = pc.map(|_| crate::touch_glue::context(&*m, 0).seat);
    let gates = Gates {
        headset: head.is_some() && camera.is_some(),
        hand: hand.is_some(),
        on_foot: seat == Some(Seat::OnFoot),
        chase: sim_chase(&*m),
        cinematic: crate::aim_hit::cinematic(&*m).unwrap_or(false),
        look_locked: !matches!(m.u8(crate::touch_glue::LOOK_LOCKED), Ok(0)),
    };
    // The buttons a vehicle or a second weapon has of its own.
    pad.set_place(match (pc, seat) {
        (_, Some(Seat::Driver | Seat::Passenger)) => Place::Vehicle,
        (Some(pc), _) if offhand_weapon(&*m, pc).is_some() => Place::Dual,
        _ => Place::Foot,
    });
    // The left hand's pickup, at this fixed point: the admitted inputs of
    // the tick and the sim's own state, through the rig heading the
    // previous tick's aim set (the sim's, not a draw's).
    if crate::hand_interact::enabled() {
        let view = rig.zip(camera);
        crate::hand_interact::drive(
            &mut m,
            &adm,
            &crate::hand_interact::Frame { tick, control: pc, view, on_foot: gates.on_foot, cinematic: gates.cinematic },
        );
    }
    // A left hand that fits the hold moves the gun, and is neither its
    // support nor a gesture.
    let fitting = crate::vr_fit::on(now);
    // The left hand's middle finger: the detector reads the controller as
    // it arrived, and a solo campaign's Covenant react at the next tick.
    crate::middle_finger::drive(
        &*m,
        &crate::middle_finger::Frame { head, left: !fitting && left_hand_usable(adm.hands).is_some(), rig, camera },
    );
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
    let hand_off = |camera| crate::grunt_carry_glue::admit(crate::grunt_carry_glue::Admit { tick, adm, rig: None, camera });
    let (Some(head), Some(camera), Some(hand), Some(pc), true) = (head, camera, hand, pc, gates.live()) else {
        hand_off(camera);
        note(shut(false));
        st.rest.reset();
        st.rest_blend = 0.0;
        #[cfg(feature = "gpu")]
        native_render::hand_pose::set_gun_blend(0.0);
        if st.last.is_some() {
            release(st, live);
        }
        return;
    };
    // A hand at rest (still, below the waist, not raised to aim) lets go of
    // hand aim: the gun is retail's lowered pose and head aim drives the
    // reticle until the hand moves to aim.
    let resting = st.rest.step(&input_hands::hand_rest::Sample { dt: TICK, grip: hand.grip.p, head: head.1, v: hand.v, w: hand.w });
    // The gun blends between the hand's pose and retail's over `blend_s`,
    // so neither edge of rest pops.
    st.rest_blend = input_hands::hand_rest::blend_step(st.rest_blend, resting, TICK, vr_tuning::get().rest.blend_s);
    #[cfg(feature = "gpu")]
    native_render::hand_pose::set_gun_blend(st.rest_blend);
    if resting {
        hand_off(Some(camera));
        note(shut(false));
        if st.last.is_some() {
            // Aim is let go at once; the gun stays at its last pose until the
            // blend has carried it to retail's.
            let done = st.rest_blend >= 1.0;
            release_with(st, live, done);
        }
        #[cfg(feature = "gpu")]
        {
            if st.rest_blend >= 1.0 {
                native_render::hand_pose::set_gun_hand(None);
                st.held_pose = None;
            } else if let Some(p) = st.held_pose {
                native_render::hand_pose::set_gun_hand(Some(p));
            }
        }
        return;
    }
    let unit = guest_layout::DatumHandle(m.u32(pc + crate::touch_glue::PC_UNIT).unwrap_or(u32::MAX));
    let Ok(Some(eye)) = crate::weapon_origin::eye(&*m, unit) else {
        hand_off(Some(camera));
        note(shut(false));
        release(st, live);
        return;
    };
    // The gun in the right hand and whether the left may steady it: no
    // weapon in the left slot and a usable left hand.
    let left_free = offhand_weapon(&*m, pc).is_none();
    st.gun = held_gun(&*m, pc, &mut st.names, left_free);
    st.support = left_hand_usable(adm.hands).map(|h| h.grip.p)
        .filter(|_| left_free && !fitting && !crate::hand_authority::owned()[0]);
    let fit = rig.zip(left_hand_usable(adm.hands)).filter(|_| left_free).map(|(rig, left)| {
        let unheld = input_hands::gun_aim::HeldAim { gun: st.gun, orientation: None };
        crate::vr_fit::Hands {
            right: right_frame(unheld, rig, Some(head), hand),
            left: input_hands::hand_aim::to_world(rig, left.grip.p).map(|v| v / frame_types::world_scale::unit_m()),
        }
    });
    let refused = || crate::vr_grip::lease(crate::agent_glue::session_view(&*m), crate::agent_glue::live_edit_refusal(&*m)).err().map(|e| e.message);
    crate::vr_fit::drive(tick, fit, refused, now);
    let reach = m.f32(crate::aim_hit::RAY_SCALE).ok().filter(|r| r.is_finite() && *r > 0.0).unwrap_or(50.0);
    let yaw = read_yaw(&*m, pc);
    let inputs = Inputs {
        tick,
        head_q: head.0,
        head_p: head.1,
        hand,
        rx: adm.rx,
        camera,
        eye,
        reach,
        zoom: sim_zoom(&*m),
        yaw: yaw.unwrap_or(0.0),
        assist: crate::aim_hit::assist_target(&*m, unit).ok().flatten(),
    };
    let cast_ray = std::cell::Cell::new(None);
    let hit = std::cell::Cell::new(None);
    let trace = |origin: [f32; 3], dir: [f32; 3]| {
        cast_ray.set(Some((origin, dir)));
        let ray = crate::aim_hit::ray_from(&*m, 0, origin, dir).ok().flatten()?;
        let d = crate::aim_hit::cast(&mut m, &ray).filter(|d| d.is_finite());
        hit.set(d);
        d
    };
    let stepped = yaw.map(|_| aim_step(st, &inputs, trace));
    let frame = stepped.map(|(f, _)| f);
    let out = stepped.map(|(_, o)| o);
    // The Grunt carry's next tick places the right hand through this rig.
    crate::grunt_carry_glue::admit(crate::grunt_carry_glue::Admit { tick, adm, rig: out.map(|o| o.rig), camera: Some(camera) });
    let limits = crate::touch_glue::pitch_limits(&*m, pc);
    let out = out.filter(|out| crate::touch_glue::face(&mut *m, pc, out.yaw, out.pitch));
    // The body follows the facing in the sim, not only the view.
    if let Some(out) = out
        && let Ok(Some((_, body))) = guest_layout::view::objects::get(&*m, unit)
    {
        face_body(&mut *m, body.addr, out.yaw);
    }
    let record = Last {
        ticks,
        at: now,
        gates,
        live: out.is_some(),
        frame: frame.map(|f| Frame { game_yaw: yaw.unwrap_or(0.0), ..f }),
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
            st.last = Some(tick);
            if in_game
                && !crate::aim_assist::active_networked(&*m)
                && let Some(direction) = offhand_direction(out.rig, Some(head), adm.hands)
                && let Some((unit, weapon)) = offhand_weapon(&*m, pc)
            {
                sim_bridge::sim_weapon_fire::set_offhand_aim(Some(sim_bridge::sim_weapon_fire::OffhandAim {
                    unit, weapon, direction,
                }));
            }
            // The shot's landing point from the facing just written (the
            // head-look row earlier this tick cast the previous one).
            immersive::set_aim_point(crate::aim_hit::point(&mut m, 0));
            immersive::set_aim_point_left(crate::aim_hit::left_point(&mut m, 0));
            note(Last { shot: crate::aim_hit::shot(&*m, 0).ok().flatten(), ..record });
            input_hands::gun_aim::publish(st.held);
            let (offset, forward, up) = right_frame(st.held, out.rig, Some(head), hand);
            let pose = native_render::hand_pose::GunHand { offset, forward, up };
            st.held_pose = Some(pose);
            native_render::hand_pose::set_gun_hand(Some(pose));
            live.store(true, Ordering::Relaxed);
            immersive::set_rig(Some(out.rig));
            input_hands::hand_aim::set_pad(Some(input_hands::hand_aim::PadAdjust { rotate: out.rotate }), now);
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
    use input_hands::hands::{Hand, Pose};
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

    /// A head or hand turned `deg` left of the rig (a turn about y, the
    /// test frame's up).
    fn turned_about_up(deg: f32) -> [f32; 4] {
        let a = deg.to_radians() / 2.0;
        [0.0, a.sin(), 0.0, a.cos()]
    }

    #[test]
    fn the_yaw_and_body_follow_a_head_at_any_offset_from_the_rig() {
        use guest_layout::object::Object;
        const BODY: u32 = 0x8000;
        for deg in [0.0f32, 90.0, 170.0, -170.0] {
            let mut f = record(0.0, 0.0);
            for (k, v) in [0.0f32, 0.0, 1.0].iter().enumerate() {
                f.set_u32(BODY + Object::UP.offset + 4 * k as u32, v.to_bits());
            }
            let q = turned_about_up(deg);
            let mut aim = HandAim::new();
            let out = apply(&mut f, &mut aim, PC, Frame { aim_q: q, head_q: q, ..frame() }, |_, _| None).unwrap();
            assert!(face_body(&mut f, BODY, out.yaw));
            let wrote = f32_at(&f, crate::touch_glue::PC_YAW);
            let pi = std::f32::consts::PI;
            let off = (wrote + pi).rem_euclid(std::f32::consts::TAU) - pi;
            assert!((off.abs() - deg.abs().to_radians()).abs() < 1e-2, "{deg}: wrote {wrote}");
            let g = |k: u32| f32::from_bits(f.u32(BODY + Object::FORWARD.offset + 4 * k).unwrap());
            let want = crate::aim_hit::facing_dir(wrote, 0.0);
            assert!((g(0) - want[0]).abs() < 1e-3 && (g(1) - want[1]).abs() < 1e-3 && g(2).abs() < 1e-3, "{deg}: body forward");
        }
    }

    #[test]
    fn a_sloped_body_keeps_its_forward_perpendicular_to_up() {
        let up = [0.0, -0.5f32.sqrt(), 0.5f32.sqrt()];
        let f = body_forward(0.0, up);
        assert!((f[0] * up[0] + f[1] * up[1] + f[2] * up[2]).abs() < 1e-5);
        assert_eq!(body_forward(1.0, [f32::NAN; 3]), [1f32.cos(), 1f32.sin(), 0.0]);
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
    fn the_left_gun_frame_comes_from_the_left_hand_alone() {
        let at = |x: f32| {
            let pose = Pose { q: [0.0, 0.0, 0.0, 1.0], p: [x, 0.0, -0.4] };
            Hand { grip: pose, aim: pose, ok: 3, ..Hand::default() }
        };
        let (left, right) = (at(-0.2), at(0.2));
        let l = left_gun_hand_at(0.0, None, Some([left, right])).unwrap();
        assert_eq!(l, gun_hand_at(0.0, None, Some([right, left])).unwrap(), "the left hand's own pose");
        assert!(l != gun_hand_at(0.0, None, Some([left, right])).unwrap());
        assert!(left_gun_hand_at(0.0, None, Some([hand(OK_POSITION), right])).is_none(), "a lost left hand gives none");
        assert!(gun_hand_at(0.0, None, Some([hand(0), right])).is_some(), "and leaves the right gun");
        assert!(left_gun_hand_at(0.0, None, None).is_none());
    }

    #[test]
    fn offhand_direction_uses_the_admitted_left_aim_and_requires_head_tracking() {
        let left_pose = Pose { q: [0.0, 0.0, 0.0, 1.0], p: [-0.2, 0.0, -0.4] };
        let right_pose = Pose { q: [0.0, 0.70710677, 0.0, 0.70710677], p: [0.2, 0.0, -0.4] };
        let left = Hand { grip: left_pose, aim: left_pose, ok: 3, ..Hand::default() };
        let right = Hand { grip: right_pose, aim: right_pose, ok: 3, ..Hand::default() };
        let head = Some(([0.0, 0.0, 0.0, 1.0], [0.0; 3]));
        let direction = offhand_direction(0.0, head, Some([left, right])).unwrap();
        assert!(direction[0] > 0.999 && direction[1].abs() < 1e-5, "left pose aims along +x: {direction:?}");
        assert!(offhand_direction(0.0, head, Some([hand(OK_POSITION), right])).is_none(), "missing left orientation falls back");
        assert!(offhand_direction(0.0, None, Some([left, right])).is_none(), "missing admitted head falls back");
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

    // The admitted-inputs tests: the tick reads the admitted samples and the
    // sim's state, so the same admitted inputs give the same facing, the
    // same gesture ticks and the same pulses however they were posted.

    use input_hands::hand_admit::{Sample, TICKS_PER_SECOND as RATE};

    /// A hand sweeping its aim about the vertical axis, `a` radians.
    fn swept(a: f32) -> [Hand; 2] {
        let (s, c) = (a / 2.0).sin_cos();
        let pose = |p: [f32; 3]| Pose { q: [0.0, s, 0.0, c], p };
        let mut right = Hand { grip: pose([0.3, -0.3, -0.3]), aim: pose([0.3, -0.3, -0.35]), ok: 3, ..Hand::default() };
        right.v = [0.0; 3];
        let left = Hand { grip: pose([-0.3, -0.3, -0.3]), aim: pose([-0.3, -0.3, -0.3]), ok: 3, ..Hand::default() };
        [left, right]
    }

    /// Sample `id` of a 72 Hz post stream: the hand's angle follows the
    /// stream's time, the right stick pushes on samples 40 to 44.
    fn posted(id: u64) -> Sample {
        let a = 0.004 * id as f32;
        Sample {
            epoch: 0,
            id,
            head: Some(([0.0, 0.0, 0.0, 1.0], [0.0, 1.6, 0.0])),
            hands: Some(swept(a)),
            left_grip: false,
            right_grip: false,
            rx: Some(if (40..45).contains(&id) { 1.0 } else { 0.0 }),
        }
    }

    /// The facing written and the gesture ticks over ticks `100..150`, for
    /// the batch each tick admits; the zoom is the sim's (4x on 120..135).
    fn run_ticks(batches: &[Vec<Sample>]) -> (Vec<(f32, f32, f32)>, Vec<u64>) {
        let mut st = State::default();
        let mut mem = record(0.3, 0.0);
        let (mut facing, mut fired) = (Vec::new(), Vec::new());
        for (n, batch) in batches.iter().enumerate() {
            let tick = 100 + n as u64;
            let adm = st.admit.step(tick, batch.clone());
            if adm.fired.melee || adm.fired.reload {
                fired.push(tick);
            }
            let (Some(head), Some(hand)) = (adm.head, right_hand_usable(adm.hands)) else { continue };
            let inputs = Inputs {
                tick,
                head_q: head.0,
                head_p: head.1,
                hand,
                rx: adm.rx,
                camera: [10.0, 4.0, 1.0],
                eye: [10.0, 4.0, 1.6],
                reach: 50.0,
                zoom: if (120..135).contains(&tick) { 4.0 } else { 1.0 },
                yaw: read_yaw(&mem, PC).unwrap(),
                assist: None,
            };
            let (_, out) = aim_step(&mut st, &inputs, |_, _| Some(20.0));
            assert!(crate::touch_glue::face(&mut mem, PC, out.yaw, out.pitch));
            st.last = Some(tick);
            facing.push((f32_at(&mem, crate::touch_glue::PC_YAW), f32_at(&mem, crate::touch_glue::PC_PITCH), out.rig));
        }
        (facing, fired)
    }

    /// The 72 Hz stream cut into 30 Hz ticks.
    fn stream(ids: std::ops::Range<u64>) -> Vec<Vec<Sample>> {
        let mut out = vec![Vec::new(); 50];
        for id in ids {
            out[(id as usize * 30) / 72].push(posted(id));
        }
        out
    }

    #[test]
    fn identical_admitted_inputs_give_equal_facing_and_gestures_however_they_were_posted() {
        let clean = stream(0..120);
        let want = run_ticks(&clean);
        assert!(want.0.len() > 40, "aimed on most ticks");
        // Out of order, every sample twice, and each tick's last sample
        // posted again a tick later.
        let mut messy: Vec<Vec<Sample>> =
            clean.iter().map(|b| b.iter().rev().chain(b.iter()).copied().collect()).collect();
        for t in 1..messy.len() {
            if let Some(&late) = clean[t - 1].last() {
                messy[t].push(late);
            }
        }
        assert_eq!(run_ticks(&messy), want);
        // A different post cadence that leaves each tick's newest sample as
        // it was: the earlier samples of a tick were not what aimed.
        let thinned: Vec<Vec<Sample>> = clean.iter().map(|b| b.last().copied().into_iter().collect()).collect();
        assert_eq!(run_ticks(&thinned), want);
    }

    #[test]
    fn the_same_inputs_aim_the_same_with_the_renderers_scope_state_changed() {
        let want = run_ticks(&stream(0..120));
        #[cfg(feature = "gpu")]
        {
            use native_render::immersive::{Scope, set_scopes};
            let ring = Scope::ring([0.0, 0.0], [0.2, 0.2], 8.0);
            set_scopes([Some(ring), Some(ring)]);
            assert_eq!(run_ticks(&stream(0..120)), want, "a drawn scope ring at 8x changes nothing");
            set_scopes([None; 2]);
            assert_eq!(run_ticks(&stream(0..120)), want, "no ring (suppressed or restyled) changes nothing");
        }
        // The sim's zoom is what slows the aim: the same hand with the weapon
        // unzoomed on every tick lands elsewhere.
        let unzoomed = {
            let mut st = State::default();
            let mut mem = record(0.3, 0.0);
            for (n, batch) in stream(0..120).iter().enumerate() {
                let tick = 100 + n as u64;
                let adm = st.admit.step(tick, batch.clone());
                let (Some(head), Some(hand)) = (adm.head, right_hand_usable(adm.hands)) else { continue };
                let inputs = Inputs {
                    tick,
                    head_q: head.0,
                    head_p: head.1,
                    hand,
                    rx: adm.rx,
                    camera: [10.0, 4.0, 1.0],
                    eye: [10.0, 4.0, 1.6],
                    reach: 50.0,
                    zoom: 1.0,
                    yaw: read_yaw(&mem, PC).unwrap(),
                    assist: None,
                };
                let (_, out) = aim_step(&mut st, &inputs, |_, _| Some(20.0));
                crate::touch_glue::face(&mut mem, PC, out.yaw, out.pitch);
                st.last = Some(tick);
            }
            f32_at(&mem, crate::touch_glue::PC_YAW)
        };
        assert!((unzoomed - want.0.last().unwrap().0).abs() > 1e-3, "zoom comes from the sim's state");
    }

    /// The shot's ray starts at the held gun's muzzle, not at the
    /// controller, and with the left hand on a long gun's barrel runs along
    /// the line between the hands.
    #[test]
    fn the_shot_starts_at_the_muzzle_and_runs_along_the_two_hand_line() {
        let _scale = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let unit = frame_types::world_scale::unit_m();
        let pose = Pose { q: [0.0, 0.0, 0.0, 1.0], p: [0.2, -0.3, -0.3] };
        let inputs = Inputs {
            tick: 10,
            head_q: [0.0, 0.0, 0.0, 1.0],
            head_p: [0.0; 3],
            hand: Hand { grip: pose, aim: pose, ok: 3, ..Hand::default() },
            rx: 0.0,
            camera: [10.0, 4.0, 1.0],
            eye: [10.0, 4.0, 1.0],
            reach: 50.0,
            zoom: 1.0,
            yaw: 0.0,
            assist: None,
        };
        let cast = |st: &mut State| {
            let seen = std::cell::Cell::new(None);
            aim_step(st, &inputs, |o, d| {
                seen.set(Some((o, d)));
                None
            });
            seen.get().unwrap()
        };
        let (plain_origin, plain_dir) = cast(&mut State::default());
        let gun = input_hands::gun_aim::Gun { muzzle: [-0.04, 0.12, -0.58], left_free: true,
            support: Some(input_hands::gun_aim::Support { palm: [0.0, 0.0, -0.35], shoulder: None, settle_s: 0.045 }) };
        let mut st = State { gun: Some(gun), ..State::default() };
        let (origin, dir) = cast(&mut st);
        // Rig 0: forward is +x, left is +y; the muzzle is 58 cm ahead, 4 cm
        // left and 12 cm up of the fist.
        let want = [0.58 / unit, 0.04 / unit, 0.12 / unit];
        for i in 0..3 {
            assert!((origin[i] - plain_origin[i] - want[i]).abs() < 1e-4, "origin {i}: {origin:?} vs {plain_origin:?}");
            assert!((dir[i] - plain_dir[i]).abs() < 1e-4, "the same way, shifted: {dir:?} vs {plain_dir:?}");
        }
        // The left hand on the barrel: 5 cm left of the fist, 3 cm up, 35 cm
        // ahead.
        let hand = [0.2 - 0.05, -0.3 + 0.03, -0.3 - 0.35];
        let mut st = State { gun: Some(gun), support: Some(hand), ..State::default() };
        let (_, dir) = cast(&mut st);
        let line = [0.35f32, 0.05, 0.03];
        let n = line.iter().map(|v| v * v).sum::<f32>().sqrt();
        for i in 0..3 {
            assert!((dir[i] - line[i] / n).abs() < 1e-3, "along the line between the hands: {dir:?}");
        }
        // A weapon in the left slot leaves the support out: the controller's
        // own direction stands.
        let held = input_hands::gun_aim::Gun { left_free: false, ..gun };
        let mut st = State { gun: Some(held), support: Some(hand), ..State::default() };
        let (_, dir) = cast(&mut st);
        for i in 0..3 {
            assert!((dir[i] - plain_dir[i]).abs() < 1e-4, "{dir:?}");
        }
    }

    #[test]
    fn a_step_counts_game_ticks_not_a_clock() {
        let mut st = State::default();
        let i = |tick| Inputs {
            tick,
            head_q: [0.0, 0.0, 0.0, 1.0],
            head_p: [0.0; 3],
            hand: hand(3),
            rx: 0.0,
            camera: [0.0; 3],
            eye: [0.0; 3],
            reach: 50.0,
            zoom: 1.0,
            yaw: 0.0,
            assist: None,
        };
        assert_eq!(aim_step(&mut st, &i(10), |_, _| None).0.dt, TICK, "the first step: one tick");
        st.last = Some(10);
        assert_eq!(aim_step(&mut st, &i(11), |_, _| None).0.dt, 1.0 / RATE as f32);
        assert_eq!(aim_step(&mut st, &i(13), |_, _| None).0.dt, 3.0 / RATE as f32, "a skipped tick counts");
    }
}
