//! `render.flycam`: the local player's own input flies a free camera in
//! place of their view (docs/extensions/agent/agent-api-render-checks.md,
//! "`render.flycam`").
//!
//! Three parts share one [`Flycam`]:
//!
//! - the agent method ([`crate::agent_spawn_view::SpawnViews::install_method`])
//!   starts it at the drawn view and stops it;
//! - the pad gate ([`gate`], added to the input manager at boot) reads the
//!   pads every sync, steps the camera with Theater's free-camera movement
//!   ([`Pose::fly_step`]) over the wall time since the last sync, and hands
//!   the game neutral pads while the camera is on, so the unit stands
//!   still;
//! - the private world view ([`crate::agent_spawn_view`]) draws the camera's
//!   pose in place of the game's view, as `render.view` does, and
//!   `render.view.current` reports it.
//!
//! While it flies, the D-pad's up and down double and halve its speed
//! (the arrow keys on the keyboard), within [`FlycamParams::SPEED`], and B
//! gives the view back; that B is kept from the game until it is let go,
//! so the unit doesn't melee. The debug menu's View page has the same
//! switch, the speed and Teleport to camera
//! (docs/extensions/debug-menu/debug-menu.md).
//!
//! The step runs on the input sync, not on a game tick or a drawn frame, so
//! the camera moves while the simulation is held. A held game thread draws
//! nothing, though: the new pose is on screen from the next frame the game
//! draws (`host.step`, or a resume).

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration};
use timeline::host_clock::Instant;

use agent_proto_render::FlycamParams;
use input::host::{HostButton, HostPadState};
use input::{GatedPad, PadGate};

use crate::spectator_view::{Pose, stick_axis};

/// How much faster the boost button flies and turns the view's travel.
pub const BOOST: f32 = 4.0;
/// A trigger pulled less than this is at rest.
const TRIGGER_DEADZONE: f32 = 0.1;
/// The longest step one sync takes, as Theater's.
const MAX_STEP: Duration = Duration::from_millis(100);

/// What the player's pad (or keyboard and mouse, which the input manager
/// reports as a pad) asks of the camera.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drive {
    /// Strafe, forward and rise, -1..=1.
    pub axes: [f32; 3],
    /// The right stick: x turns right, y looks up.
    pub look: [f32; 2],
    pub boost: bool,
}

impl Drive {
    /// The left stick moves, the right stick looks (the mouse is a right
    /// stick), the right trigger or A (Space) rises, the left trigger or
    /// the left stick's click (Ctrl) falls, and either bumper (Black and
    /// White: F and R) boosts.
    pub fn read(state: &HostPadState) -> Self {
        let trigger = |v: f32| if v.is_finite() && v > TRIGGER_DEADZONE { v.min(1.0) } else { 0.0 };
        let down = |button| f32::from(u8::from(state.buttons.contains(button)));
        let rise = trigger(state.right_trigger) - trigger(state.left_trigger) + down(HostButton::South)
            - down(HostButton::LeftStick);
        Self {
            axes: [
                stick_axis(state.left_stick.0),
                stick_axis(state.left_stick.1),
                rise.clamp(-1.0, 1.0),
            ],
            look: [stick_axis(state.right_stick.0), stick_axis(state.right_stick.1)],
            boost: state.buttons.contains(HostButton::LeftBumper)
                || state.buttons.contains(HostButton::RightBumper),
        }
    }

    pub fn active(&self) -> bool {
        self.axes != [0.0; 3] || self.look != [0.0; 2]
    }
}

/// B and its pressure, kept from the game.
fn hide_b(state: &mut HostPadState) {
    state.buttons.set(HostButton::East, false);
    if let Some(a) = state.analog_buttons.as_mut() {
        a[1] = 0.0;
    }
}

/// What the game reads from a pad while the camera is on: nothing.
pub fn neutral(state: &mut HostPadState) {
    let (prefiltered, touchpad) = (state.prefiltered, state.touchpad);
    *state = HostPadState { prefiltered, touchpad, ..Default::default() };
}

/// The camera as `render.view` would place it, and where it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The scenario it was started in: it is drawn only while that is loaded.
    pub scenario: u32,
    pub pose: Pose,
    /// Horizontal degrees.
    pub fov: f32,
}

struct Inner {
    placed: Option<Placed>,
    speed: f32,
    /// The wall time of the last step; `None` before the first of a flight.
    last: Option<Instant>,
    /// D-pad up, D-pad down and B on any pad at the last sync, for their
    /// presses.
    held: [bool; 3],
    /// The B that stopped the camera: hidden from the game until let go.
    hide_b: bool,
}

/// The free camera's state, shared by the method, the gate and the draw.
pub struct Flycam {
    inner: Mutex<Inner>,
}

impl Default for Flycam {
    fn default() -> Self {
        Self { inner: Mutex::new(Inner { placed: None, speed: 1.0, last: None, held: [false; 3], hide_b: false }) }
    }
}

/// The process's camera: the one the pad gate at boot and the agent method
/// share.
pub fn shared() -> Arc<Flycam> {
    static SHARED: OnceLock<Arc<Flycam>> = OnceLock::new();
    SHARED.get_or_init(Arc::default).clone()
}

impl Flycam {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_on(&self) -> bool {
        self.lock().placed.is_some()
    }

    pub fn speed(&self) -> f32 {
        self.lock().speed
    }

    pub fn set_speed(&self, speed: f32) {
        self.lock().speed = speed;
    }

    /// The camera, while it is on.
    pub fn placed(&self) -> Option<Placed> {
        self.lock().placed
    }

    /// Start flying from `placed`.
    pub fn start(&self, placed: Placed) {
        let mut i = self.lock();
        i.placed = Some(placed);
        i.last = None;
    }

    /// Give the view back.
    pub fn stop(&self) {
        let mut i = self.lock();
        i.placed = None;
        i.last = None;
    }

    /// One sync at `now`: fly by `drive` over the time since the last one,
    /// at most [`MAX_STEP`], with Theater's movement.
    pub fn step(&self, drive: Drive, now: Instant) {
        let mut i = self.lock();
        let seconds = i
            .last
            .replace(now)
            .map_or(0.0, |last| now.saturating_duration_since(last).min(MAX_STEP).as_secs_f32());
        let boost = i.speed * if drive.boost { BOOST } else { 1.0 };
        if let Some(placed) = &mut i.placed {
            placed.pose.fly_step(drive.axes, drive.look, seconds, boost);
        }
    }

    /// The gate's work for one sync: while on, a D-pad up or down press
    /// doubles or halves the speed and a B press stops the camera; then
    /// step by the pads' drive (the first pad that asks for anything) and
    /// make every pad neutral. Returns whether the camera had the pads.
    pub fn take_pads(&self, pads: &mut [GatedPad], now: Instant) -> bool {
        let any = |b| pads.iter().any(|p| p.pad.state.buttons.contains(b));
        let now_held = [any(HostButton::DpadUp), any(HostButton::DpadDown), any(HostButton::East)];
        {
            let mut i = self.lock();
            let pressed: [bool; 3] = std::array::from_fn(|k| now_held[k] && !i.held[k]);
            i.held = now_held;
            if i.placed.is_some() && pressed[2] {
                i.placed = None;
                i.last = None;
                i.hide_b = true;
            }
            if i.hide_b {
                if now_held[2] {
                    for pad in pads.iter_mut() {
                        hide_b(&mut pad.pad.state);
                    }
                } else {
                    i.hide_b = false;
                }
            }
            if i.placed.is_none() {
                return false;
            }
            let (lo, hi) = (*FlycamParams::SPEED.start(), *FlycamParams::SPEED.end());
            if pressed[0] {
                i.speed = (i.speed * 2.0).clamp(lo, hi);
            }
            if pressed[1] {
                i.speed = (i.speed / 2.0).clamp(lo, hi);
            }
        }
        let drive = pads
            .iter()
            .map(|p| Drive::read(&p.pad.state))
            .find(Drive::active)
            .unwrap_or_else(|| Drive {
                boost: pads.iter().any(|p| Drive::read(&p.pad.state).boost),
                ..Drive::default()
            });
        self.step(drive, now);
        for pad in pads.iter_mut() {
            neutral(&mut pad.pad.state);
        }
        true
    }
}

/// The input gate that flies the camera and keeps the pads from the game.
pub struct FlycamGate(Arc<Flycam>);

/// The gate for the process's camera.
pub fn gate() -> FlycamGate {
    FlycamGate(shared())
}

impl FlycamGate {
    pub fn for_camera(camera: Arc<Flycam>) -> Self {
        Self(camera)
    }
}

impl PadGate for FlycamGate {
    fn filter(&mut self, pads: &mut [GatedPad]) {
        self.0.take_pads(pads, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::host::{HostPad, HostPadId};

    fn pad(state: HostPadState) -> GatedPad {
        GatedPad {
            key: (0, HostPadId(0)),
            port: input::PortIndex::new(0),
            pad: HostPad {
                id: HostPadId(0),
                name: "test".into(),
                state,
                physical: false,
                supports_rumble: false,
            },
        }
    }

    fn placed() -> Placed {
        Placed {
            scenario: 7,
            pose: Pose { position: [1.0, 2.0, 3.0], yaw: 0.0, pitch: 0.0 },
            fov: 70.0,
        }
    }

    fn pushing_forward() -> HostPadState {
        HostPadState { left_stick: (0.0, 1.0), ..Default::default() }
    }

    #[test]
    fn the_drive_reads_sticks_triggers_buttons_and_the_deadzone() {
        let s = HostPadState { left_stick: (1.0, -1.0), right_stick: (0.5, 0.0), ..Default::default() };
        let d = Drive::read(&s);
        assert_eq!(d.axes, [1.0, -1.0, 0.0]);
        assert!(d.look[0] > 0.0 && d.look[1] == 0.0);
        assert!(!d.boost);
        // Rest: inside the deadzone is nothing, as in Theater.
        assert!(!Drive::read(&HostPadState { left_stick: (0.1, -0.1), ..Default::default() }).active());
        // Up: right trigger or A (Space); down: left trigger or the left click (Ctrl).
        let up = |f: &dyn Fn(&mut HostPadState)| {
            let mut s = HostPadState::default();
            f(&mut s);
            Drive::read(&s).axes[2]
        };
        assert_eq!(up(&|s| s.right_trigger = 1.0), 1.0);
        assert_eq!(up(&|s| s.buttons.set(HostButton::South, true)), 1.0);
        assert_eq!(up(&|s| s.left_trigger = 1.0), -1.0);
        assert_eq!(up(&|s| s.buttons.set(HostButton::LeftStick, true)), -1.0);
        assert_eq!(up(&|s| { s.right_trigger = 1.0; s.left_trigger = 1.0 }), 0.0);
        let mut boosted = HostPadState::default();
        boosted.buttons.set(HostButton::RightBumper, true);
        assert!(Drive::read(&boosted).boost);
    }

    #[test]
    fn the_step_is_theaters_free_camera_movement() {
        // One second of full forward is Theater's speed along the heading, and
        // the rig's own `Pose::fly` is what Theater's camera control calls.
        let cam = Flycam::default();
        cam.start(placed());
        let t0 = Instant::now();
        cam.step(Drive { axes: [0.0, 1.0, 0.0], ..Drive::default() }, t0);
        assert_eq!(cam.placed().unwrap().pose.position, [1.0, 2.0, 3.0], "the first sync takes no time");
        // Ten steps of a tenth of a second.
        for n in 1..=10 {
            cam.step(Drive { axes: [0.0, 1.0, 0.0], ..Drive::default() }, t0 + MAX_STEP * n);
        }
        let flown = cam.placed().unwrap().pose.position;
        let mut theaters = placed().pose;
        for _ in 0..10 {
            theaters.fly([0.0; 2], [0.0, crate::spectator_view::FLY_SPEED * 0.1, 0.0]);
        }
        for i in 0..3 {
            assert!((flown[i] - theaters.position[i]).abs() < 1e-4, "{flown:?} {:?}", theaters.position);
        }
        assert!((flown[0] - 7.0).abs() < 1e-3, "6 units along +x in a second");
    }

    #[test]
    fn a_long_gap_and_the_boost_and_speed_scale_the_step() {
        let cam = Flycam::default();
        cam.start(placed());
        let t0 = Instant::now();
        let forward = Drive { axes: [0.0, 1.0, 0.0], ..Drive::default() };
        cam.step(forward, t0);
        cam.step(forward, t0 + Duration::from_secs(5));
        // A five second gap is one capped step.
        assert!((cam.placed().unwrap().pose.position[0] - 1.6).abs() < 1e-4);
        cam.set_speed(2.0);
        cam.step(Drive { boost: true, ..forward }, t0 + Duration::from_secs(5) + MAX_STEP);
        let x = cam.placed().unwrap().pose.position[0];
        assert!((x - (1.6 + 0.6 * 2.0 * BOOST)).abs() < 1e-3, "{x}");
    }

    #[test]
    fn the_gate_keeps_the_input_from_the_unit_while_on() {
        let cam = Arc::new(Flycam::default());
        let mut gate = FlycamGate::for_camera(cam.clone());
        // Off: the game sees the pad untouched and the camera does not move.
        let mut pads = [pad(pushing_forward())];
        gate.filter(&mut pads);
        assert_eq!(pads[0].pad.state.left_stick, (0.0, 1.0));
        // On: the stick flies the camera and the game sees a neutral pad.
        cam.start(placed());
        let mut held = pushing_forward();
        held.buttons.set(HostButton::South, true);
        held.right_trigger = 1.0;
        held.prefiltered = true;
        let mut pads = [pad(held)];
        gate.filter(&mut pads);
        let seen = pads[0].pad.state;
        assert_eq!(seen.left_stick, (0.0, 0.0));
        assert_eq!(seen.right_trigger, 0.0);
        assert!(!seen.buttons.contains(HostButton::South));
        assert!(seen.prefiltered, "what is not input stays");
        // Off again: the pad goes back to the game.
        cam.stop();
        let mut pads = [pad(pushing_forward())];
        gate.filter(&mut pads);
        assert_eq!(pads[0].pad.state.left_stick, (0.0, 1.0));
        assert!(cam.placed().is_none());
    }

    fn with(buttons: &[HostButton]) -> HostPadState {
        let mut s = HostPadState::default();
        for b in buttons {
            s.buttons.set(*b, true);
        }
        s
    }

    #[test]
    fn the_d_pad_doubles_and_halves_the_speed_within_its_range() {
        let cam = Flycam::default();
        let t0 = Instant::now();
        // Off: the D-pad is the game's.
        let mut pads = [pad(with(&[HostButton::DpadUp]))];
        assert!(!cam.take_pads(&mut pads, t0));
        assert!(pads[0].pad.state.buttons.contains(HostButton::DpadUp));
        assert_eq!(cam.speed(), 1.0);
        cam.start(placed());
        cam.take_pads(&mut [pad(HostPadState::default())], t0);
        // One press, held: one doubling.
        for _ in 0..3 {
            cam.take_pads(&mut [pad(with(&[HostButton::DpadUp]))], t0);
        }
        assert_eq!(cam.speed(), 2.0);
        cam.take_pads(&mut [pad(HostPadState::default())], t0);
        cam.take_pads(&mut [pad(with(&[HostButton::DpadDown]))], t0);
        cam.take_pads(&mut [pad(HostPadState::default())], t0);
        cam.take_pads(&mut [pad(with(&[HostButton::DpadDown]))], t0);
        assert_eq!(cam.speed(), 0.5);
        // Clamped at the ends of the range the method takes.
        for _ in 0..20 {
            cam.take_pads(&mut [pad(HostPadState::default())], t0);
            cam.take_pads(&mut [pad(with(&[HostButton::DpadUp]))], t0);
        }
        assert_eq!(cam.speed(), *FlycamParams::SPEED.end());
    }

    #[test]
    fn b_gives_the_view_back_and_never_melees() {
        let cam = Flycam::default();
        let t0 = Instant::now();
        cam.start(placed());
        let mut b = with(&[HostButton::East]);
        b.analog_buttons = Some([0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
        let mut pads = [pad(b)];
        cam.take_pads(&mut pads, t0);
        assert!(!cam.is_on(), "B stops the camera");
        assert!(!pads[0].pad.state.buttons.contains(HostButton::East));
        assert_eq!(pads[0].pad.state.analog_buttons.unwrap()[1], 0.0);
        // Still held: still hidden, though the camera is off.
        let mut pads = [pad(b)];
        assert!(!cam.take_pads(&mut pads, t0));
        assert!(!pads[0].pad.state.buttons.contains(HostButton::East));
        // Let go and pressed again: the game's.
        cam.take_pads(&mut [pad(HostPadState::default())], t0);
        let mut pads = [pad(b)];
        cam.take_pads(&mut pads, t0);
        assert!(pads[0].pad.state.buttons.contains(HostButton::East));
    }

    #[test]
    fn every_pad_is_neutral_but_the_first_to_ask_flies() {
        let cam = Flycam::default();
        cam.start(placed());
        let t0 = Instant::now();
        for at in [t0, t0 + MAX_STEP] {
            let mut pads = [pad(HostPadState::default()), pad(pushing_forward())];
            assert!(cam.take_pads(&mut pads, at));
            assert!(pads.iter().all(|p| p.pad.state.left_stick == (0.0, 0.0)));
        }
        // A tenth of a second at Theater's speed.
        assert!((cam.placed().unwrap().pose.position[0] - 1.6).abs() < 1e-4);
    }
}
