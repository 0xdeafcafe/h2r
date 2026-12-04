//! The headset's Touch controllers as a host pad: the `pad` object of the
//! immersive pose post (docs/extensions/game/vr-head-look.md, "Hands and
//! pad") becomes the game's port 0 pad.
//!
//! * One pad, present from the first sample on. Silent for
//!   [`HELD_FOR`](crate::hands::HELD_FOR) it reports neutral (no stuck
//!   trigger); it stays connected, so the port does not flicker.
//! * Not physical (no host deadzone) and prefiltered: the headset's runtime
//!   already calibrated the sticks.
//! * The poster keeps the newest sample only, so a tap can vanish between
//!   two samples. `edge` is the OR of presses since the last sample
//!   actually sent; an edge bit is held on until the game has read the pad
//!   once ([`HostBackend::state_read`], called after `XInputGetState`).
//! * Face buttons and grips follow the headset controller layout documented
//!   in docs/platform/input/input.md. The simulator can reserve the right
//!   grip for a Grunt carry before that grip reads as an action button.
//! * Haptics: [`HostBackend::set_rumble`] keeps the motors for the pose
//!   server's answer (`x-h2-rumble`), which the headset applies.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::HostBackend;
use crate::gamepad::Rumble;
use crate::gestures::Fired;
use crate::hands::HELD_FOR;
use crate::host::{HostButton, HostPad, HostPadId, HostPadState};

/// The bit layout of `pad.b` and `pad.edge` (one bit per Touch button;
/// the headset app packs them, `platform/quest/app/src/main/cpp/h2quest.h`).
pub mod bit {
    /// Right A: jump.
    pub const A: u16 = 1;
    /// Right B: crouch (Xbox left stick click).
    pub const B: u16 = 2;
    /// Left X: flashlight or camo (White).
    pub const X: u16 = 4;
    /// Left Y: switch grenade type (Black).
    pub const Y: u16 = 8;
    /// Left stick click: crouch too (Xbox left stick click).
    pub const LEFT_STICK: u16 = 256;
    /// Right stick click: melee (Xbox B).
    pub const RIGHT_STICK: u16 = 512;
    /// Menu tap: Start.
    pub const START: u16 = 64;
    /// Left grip with Menu: Back.
    pub const BACK: u16 = 128;
    /// Left grip: switch weapons or pick up the offhand weapon (Xbox Y).
    pub const LEFT_GRIP: u16 = 16;
    /// Right grip: reload, use, pick up (Xbox X), or grab a Grunt.
    pub const RIGHT_GRIP: u16 = 32;
}

/// What a Touch input drives on the Xbox pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    A,
    B,
    X,
    Y,
    Black,
    White,
    LeftStick,
    RightStick,
    Start,
    Back,
    LeftTrigger,
    RightTrigger,
}

/// One row of the headset's control map: the single list the pad state, the
/// tests and the table in docs/platform/input/input.md ("Headset
/// controllers") are all made from. `bit` is 0 for the triggers (they ride
/// `lt` and `rt`, not bits).
pub struct Binding {
    pub bit: u16,
    pub touch: &'static str,
    pub target: Target,
    pub xbox: &'static str,
    pub game: &'static str,
}

const fn row(bit: u16, touch: &'static str, target: Target, xbox: &'static str, game: &'static str) -> Binding {
    Binding { bit, touch, target, xbox, game }
}

/// The control map, in the order the doc table lists it. A grip is never the
/// flashlight: the grips are the hands' (grab, reload, shield, weapon swap).
pub const BINDINGS: &[Binding] = &[
    row(bit::A, "A", Target::A, "A", "jump"),
    row(bit::B, "B", Target::LeftStick, "left stick click", "crouch"),
    row(0, "Right trigger", Target::RightTrigger, "right trigger", "fire"),
    row(bit::RIGHT_GRIP, "Right grip", Target::X, "X", "reload, use, pick up or grab a Grunt"),
    row(bit::RIGHT_STICK, "Right stick click", Target::B, "B", "melee"),
    row(0, "Left trigger", Target::LeftTrigger, "left trigger", "throw grenade or fire the left weapon while dual wielding"),
    row(bit::LEFT_GRIP, "Left grip", Target::Y, "Y", "switch weapons, hold to pick up a second weapon or take a shield"),
    row(bit::X, "X", Target::White, "White", "flashlight or active camo in campaign"),
    row(bit::Y, "Y", Target::Black, "Black", "change grenade type"),
    row(bit::LEFT_STICK, "Left stick click", Target::LeftStick, "left stick click", "crouch"),
    row(bit::START, "Menu tap", Target::Start, "Start", "pause"),
    row(bit::BACK, "Left grip then Menu", Target::Back, "Back", "Back"),
];

/// The markdown table of [`BINDINGS`] that docs/platform/input/input.md holds.
pub fn bindings_table() -> String {
    let mut t = String::from("| Touch | Xbox | Halo 2 default |\n|---|---|---|\n");
    for b in BINDINGS {
        t.push_str(&format!("| {} | {} | {} |\n", b.touch, b.xbox, b.game));
    }
    t
}

/// The `pad` object: button bits, the presses since the last sample sent,
/// both sticks (+y up), both triggers and both grips as 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadSample {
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

impl PadSample {
    /// Whether every analog is finite.
    pub fn valid(&self) -> bool {
        [self.lx, self.ly, self.rx, self.ry, self.lt, self.rt, self.lg, self.rg]
            .iter()
            .all(|v| v.is_finite())
    }
}

#[derive(Default)]
struct Inner {
    sample: Option<(PadSample, Instant)>,
    /// When a guest read was acknowledged by the input manager.
    read_at: Option<Instant>,
    /// Edge presses not yet seen by a read of the pad.
    pending: u16,
    /// The part of `pending` the last poll reported; a read clears only it.
    reported: u16,
    rumble: Rumble,
    /// The game tick the sim last admitted inputs on.
    tick: u64,
    gesture_counts: [u64; 2],
    grunt_grip: bool,
    grunt_claimed: bool,
    grunt_held: bool,
    /// Before which tick the sim holds the pickup (Xbox X held), for a
    /// hand grab the retail action takes ([`Headset::hold_pickup`]).
    pickup_until: u64,
    /// Before which tick the right trigger reads released
    /// ([`Headset::hold_fire_off`]).
    fire_off_until: u64,
    /// A short pulse on the right controller: the level (the motor, 0 to
    /// 65535) and when it ends ([`Headset::pulse_right`]).
    pulse_right: Option<(u16, Instant)>,
}

/// The shared half: the producer ([`Headset::push`]) and the backend
/// ([`HeadsetPads`]) hold one.
#[derive(Clone, Default)]
pub struct Headset(Arc<Mutex<Inner>>);

impl Headset {
    pub fn new() -> Self {
        Self::default()
    }

    /// The process-wide one, which the pose server fills and the app's
    /// backend reads.
    pub fn global() -> Self {
        static GLOBAL: OnceLock<Headset> = OnceLock::new();
        GLOBAL.get_or_init(Headset::new).clone()
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One posted sample, arrived at `now`. Its `edge` presses are always
    /// kept (a late, stale sample's taps are still real); its state is
    /// kept only when `latest` (the pose latch took it). A sample with a
    /// non-finite analog is dropped whole.
    pub fn push(&self, sample: PadSample, now: Instant, latest: bool) {
        if !sample.valid() {
            return;
        }
        let mut s = self.inner();
        s.pending |= sample.edge;
        if latest {
            s.sample = Some((sample, now));
            if sample.b & bit::RIGHT_GRIP == 0 {
                s.grunt_claimed = false;
            } else if s.grunt_grip {
                s.grunt_claimed = true;
            }
        }
        if s.grunt_grip || s.grunt_claimed {
            s.pending &= !bit::RIGHT_GRIP;
        }
    }

    /// Records motion detections for diagnostics. Combat buttons come
    /// from the controller mapping.
    pub fn note_gestures(&self, tick: u64, fired: Fired) {
        let mut s = self.inner();
        s.tick = tick;
        if fired.melee {
            s.gesture_counts[0] = s.gesture_counts[0].saturating_add(1);
        }
        if fired.reload {
            s.gesture_counts[1] = s.gesture_counts[1].saturating_add(1);
        }
    }

    /// Reserves the right grip for a reachable or held Grunt. While
    /// carrying it, the trigger also reads released.
    pub fn set_grunt_hand(&self, reserved: bool, held: bool) {
        let mut s = self.inner();
        s.grunt_grip = reserved || held;
        s.grunt_held = held;
        if s.grunt_grip {
            s.grunt_claimed |= s.sample.is_some_and(|(pad, _)| pad.b & bit::RIGHT_GRIP != 0);
            s.pending &= !bit::RIGHT_GRIP;
        }
    }

    /// Holds the retail pickup button (Xbox X, held) through the pad reads
    /// after game tick `tick` when `held`, or lets it go: a hand grab of the
    /// marked weapon is that action, so retail takes exactly its own
    /// candidate (docs/extensions/game/vr-head-look.md, "Hand pickup").
    /// Nothing else sets it: the button's own presses are untouched.
    pub fn hold_pickup(&self, tick: u64, held: bool) {
        let mut s = self.inner();
        s.tick = tick;
        s.pickup_until = if held { tick + 2 } else { 0 };
    }

    /// Reads the right trigger (fire) as released through the pad reads
    /// after game tick `tick` when `off`, or lets it through: the gun just
    /// taken in a hand swap does not fire while the toss holds the old one
    /// (docs/extensions/game/vr-head-look.md, "Hand pickup"). Counted in
    /// game ticks, like [`Headset::hold_pickup`].
    pub fn hold_fire_off(&self, tick: u64, off: bool) {
        let mut s = self.inner();
        s.tick = tick;
        s.fire_off_until = if off { tick + 2 } else { 0 };
    }

    /// A haptic pulse on the right controller for `ticks` game ticks at
    /// `level` (0 to 1), merged into [`Headset::rumble`] by the louder of it
    /// and the game's motor. The hand's own feedback (a grab, a release),
    /// timed by the clock, not the sim: it never reaches the simulation.
    pub fn pulse_right(&self, level: f32, ticks: u32, now: Instant) {
        let motor = (level.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let span = std::time::Duration::from_micros(u64::from(ticks) * 1_000_000 / 30);
        self.inner().pulse_right = (motor > 0 && ticks > 0).then_some((motor, now + span));
    }

    /// Whether any sample has arrived.
    pub fn spoken(&self) -> bool {
        self.inner().sample.is_some()
    }

    /// The newest sample and its age at `now`; `None` before any.
    pub fn newest(&self, now: Instant) -> Option<(PadSample, std::time::Duration)> {
        self.inner().sample.map(|(s, at)| (s, now.saturating_duration_since(at)))
    }

    /// Age of the last guest-read acknowledgement, or none since clear.
    pub fn read_age(&self, now: Instant) -> Option<std::time::Duration> {
        self.inner().read_at.map(|at| now.saturating_duration_since(at))
    }

    /// Detected melee and reload ticks since the last clear.
    pub fn gesture_counts(&self) -> [u64; 2] {
        self.inner().gesture_counts
    }

    /// The motors the game last set.
    pub fn rumble(&self) -> Rumble {
        self.rumble_at(Instant::now())
    }

    /// [`Headset::rumble`] at `now`: the game's motors, with the right one
    /// raised to a live [`Headset::pulse_right`].
    pub fn rumble_at(&self, now: Instant) -> Rumble {
        let mut s = self.inner();
        let mut r = s.rumble;
        let pulse = s.pulse_right;
        match pulse {
            Some((motor, until)) if now < until => r.right_motor = r.right_motor.max(motor),
            Some(_) => s.pulse_right = None,
            None => {}
        }
        r
    }

    /// The pad as the game sees it at `now`: the newest sample with held
    /// edge presses, or neutral when silent for [`HELD_FOR`]. Marks the
    /// edge bits it reports.
    fn state(&self, now: Instant) -> HostPadState {
        let mut s = self.inner();
        let live = s.sample.filter(|(_, at)| now.saturating_duration_since(*at) <= HELD_FOR);
        let Some((sample, _)) = live else {
            s.pending = 0;
            s.reported = 0;
            return neutral();
        };
        s.reported = s.pending;
        let pulses = Pulses {
            grunt_grip: s.grunt_grip || s.grunt_claimed,
            pickup: s.tick < s.pickup_until,
            no_fire: s.grunt_held || s.tick < s.fire_off_until,
        };
        let state = state_with(&sample, s.pending, pulses);
        adjusted(state, crate::hand_aim::pad_adjust(now))
    }

    /// Forgets the samples and held presses (the headset is gone).
    pub fn clear(&self) {
        let mut s = self.inner();
        s.sample = None;
        s.read_at = None;
        s.pending = 0;
        s.reported = 0;
        s.grunt_grip = false;
        s.grunt_claimed = false;
        s.grunt_held = false;
        s.gesture_counts = [0; 2];
        s.pickup_until = 0;
        s.fire_off_until = 0;
        s.pulse_right = None;
    }
}

/// `state` with hand aim's adjustment: while it is live the right stick
/// reads centred (the glue turns the rig with it) and the left stick moves
/// along the head, not the aim.
pub fn adjusted(mut state: HostPadState, adjust: Option<crate::hand_aim::PadAdjust>) -> HostPadState {
    if let Some(a) = adjust {
        let (x, y) = crate::hand_aim::rotate_stick(state.left_stick.0, state.left_stick.1, a.rotate);
        state.left_stick = (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0));
        state.right_stick = (0.0, 0.0);
    }
    state
}

fn neutral() -> HostPadState {
    HostPadState { prefiltered: true, analog_buttons: Some([0.0; 6]), ..HostPadState::default() }
}

/// The sim’s contextual button overrides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pulses {
    /// The nearby or held Grunt takes the right grip instead of X.
    pub grunt_grip: bool,
    /// A hand grab's pickup: Xbox X, held.
    pub pickup: bool,
    /// The right trigger reads released.
    pub no_fire: bool,
}

/// `sample` with the held `edge` presses as a normalised pad.
pub fn state_of(sample: &PadSample, edge: u16) -> HostPadState {
    state_with(sample, edge, Pulses::default())
}

/// `sample` with the held `edge` presses and the sim’s button overrides:
/// the Touch buttons onto the Xbox pad (the table in
/// docs/platform/input/input.md, "Headset controllers").
pub fn state_with(sample: &PadSample, edge: u16, pulses: Pulses) -> HostPadState {
    let bits = sample.b | edge;
    let down = |b: u16| bits & b != 0;
    let mut state = neutral();
    let mapped = |t: Target| BINDINGS.iter().any(|r| r.target == t && r.bit != 0 && down(r.bit));
    let a = mapped(Target::A);
    let b = mapped(Target::B);
    let x = (mapped(Target::X) && !pulses.grunt_grip) || pulses.pickup;
    let y = mapped(Target::Y);
    let black = mapped(Target::Black);
    let white = mapped(Target::White);
    let pairs = [
        (a, HostButton::South),
        (b, HostButton::East),
        (x, HostButton::West),
        (y, HostButton::North),
        (mapped(Target::LeftStick), HostButton::LeftStick),
        (mapped(Target::RightStick), HostButton::RightStick),
        (mapped(Target::Start), HostButton::Start),
        (mapped(Target::Back), HostButton::Back),
        (black, HostButton::RightBumper),
        (white, HostButton::LeftBumper),
    ];
    for (on, host) in pairs {
        state.buttons.set(host, on);
    }
    let on = |v: bool| if v { 1.0 } else { 0.0 };
    // `bAnalogButtons` order: A, B, X, Y, Black, White.
    state.analog_buttons = Some([on(a), on(b), on(x), on(y), on(black), on(white)]);
    state.left_stick = (sample.lx.clamp(-1.0, 1.0), sample.ly.clamp(-1.0, 1.0));
    state.right_stick = (sample.rx.clamp(-1.0, 1.0), sample.ry.clamp(-1.0, 1.0));
    // The left trigger: a grenade, or the left weapon when dual wielding.
    state.left_trigger = sample.lt.clamp(0.0, 1.0);
    state.right_trigger = if pulses.no_fire { 0.0 } else { sample.rt.clamp(0.0, 1.0) };
    state
}

/// The headset pad's name: the keyboard fallback makes it player one
/// over any other pad while a headset posts (`fallback::KeyboardFallback`).
pub const PAD_NAME: &str = "Headset controllers";

/// The backend: one pad, once the headset has spoken.
pub struct HeadsetPads {
    shared: Headset,
}

impl HeadsetPads {
    pub fn new(shared: Headset) -> Self {
        Self { shared }
    }

    /// The backend over the process-wide [`Headset::global`].
    pub fn global() -> Self {
        Self::new(Headset::global())
    }

    fn poll_at(&mut self, now: Instant) -> Vec<HostPad> {
        if !self.shared.spoken() {
            return Vec::new();
        }
        vec![HostPad {
            id: HostPadId(1),
            name: PAD_NAME.into(),
            state: self.shared.state(now),
            physical: false,
            supports_rumble: true,
        }]
    }
}

impl HostBackend for HeadsetPads {
    fn name(&self) -> &str {
        "headset"
    }

    fn poll(&mut self) -> Vec<HostPad> {
        self.poll_at(Instant::now())
    }

    fn state_read(&mut self, _id: HostPadId) {
        let mut s = self.shared.inner();
        if s.sample.is_some() {
            s.read_at = Some(Instant::now());
        }
        s.pending &= !s.reported;
        s.reported = 0;
    }

    fn set_rumble(&mut self, _id: HostPadId, rumble: Rumble) {
        self.shared.inner().rumble = rumble;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{AnalogButton, Buttons};
    use crate::host::ConvertConfig;
    use std::time::Duration;

    fn pad(h: &mut HeadsetPads, now: Instant) -> crate::gamepad::Gamepad {
        let pads = h.poll_at(now);
        assert_eq!(pads.len(), 1);
        pads[0].state.to_gamepad(&ConvertConfig::default(), pads[0].physical)
    }

    #[test]
    fn read_age_tracks_guest_acknowledgements_not_polls_and_clears() {
        let shared = Headset::new();
        let mut backend = HeadsetPads::new(shared.clone());
        let start = Instant::now();
        shared.push(PadSample::default(), start, true);
        backend.poll_at(start);
        assert_eq!(shared.read_age(Instant::now()), None);
        backend.state_read(HostPadId(1));
        let after_read = Instant::now();
        let age = shared.read_age(after_read).unwrap();
        backend.poll_at(after_read);
        assert_eq!(shared.read_age(after_read), Some(age));
        let later = after_read + Duration::from_secs(2);
        assert!(shared.read_age(later).unwrap() >= Duration::from_secs(2));
        shared.clear();
        assert_eq!(shared.read_age(Instant::now()), None);
        backend.state_read(HostPadId(1));
        assert_eq!(shared.read_age(Instant::now()), None);
    }

    #[test]
    fn no_pad_before_the_first_sample() {
        let mut h = HeadsetPads::new(Headset::new());
        assert!(h.poll_at(Instant::now()).is_empty());
    }

    #[test]
    fn the_sample_becomes_gamepad_bytes() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(
            PadSample {
                b: bit::A | bit::Y | bit::RIGHT_STICK | bit::START | bit::LEFT_GRIP | bit::RIGHT_GRIP,
                lx: 1.0,
                ly: -1.0,
                rx: 0.5,
                ry: 0.0,
                lt: 1.0,
                rt: 0.5,
                ..PadSample::default()
            },
            t,
            true,
        );
        let g = pad(&mut h, t);
        assert_eq!(g.analog(AnalogButton::A), 255);
        assert_eq!(g.analog(AnalogButton::Y), 255);
        assert_eq!(g.analog(AnalogButton::B), 255, "right stick click is melee");
        assert_eq!(g.analog(AnalogButton::Black), 255, "left Y switches grenades");
        assert_eq!(g.analog(AnalogButton::X), 255, "right grip is action");
        assert_eq!(g.analog(AnalogButton::White), 0, "no grip is White");
        assert_eq!(g.analog(AnalogButton::LeftTrigger), 255);
        assert_eq!(g.analog(AnalogButton::RightTrigger), 128);
        assert!(g.buttons.contains(Buttons::START) && !g.buttons.contains(Buttons::RIGHT_THUMB));
        assert!(!g.buttons.contains(Buttons::BACK) && !g.buttons.contains(Buttons::LEFT_THUMB));
        assert_eq!((g.thumb_lx, g.thumb_ly), (32767, -32768));
        assert_eq!(g.thumb_rx, 16384);
    }

    #[test]
    fn an_edge_press_is_held_until_the_game_reads_the_pad_once() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        // A tap on A: down and up between two samples; only `edge` saw it.
        shared.push(PadSample { b: 0, edge: bit::A, ..PadSample::default() }, t, true);
        assert_eq!(pad(&mut h, t).analog(AnalogButton::A), 255);
        // Polled again before any read: still held.
        assert_eq!(pad(&mut h, t).analog(AnalogButton::A), 255);
        // The game read it; a newer sample with the button up now shows up.
        h.state_read(HostPadId(1));
        shared.push(PadSample::default(), t, true);
        assert_eq!(pad(&mut h, t).analog(AnalogButton::A), 0);
    }

    #[test]
    fn a_press_arriving_after_the_poll_survives_the_read() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(PadSample { edge: bit::A, ..PadSample::default() }, t, true);
        let _ = pad(&mut h, t);
        // Melee arrives between that poll and the read of the state it made.
        shared.push(PadSample { edge: bit::RIGHT_STICK, ..PadSample::default() }, t, true);
        h.state_read(HostPadId(1));
        let g = pad(&mut h, t);
        assert_eq!(g.analog(AnalogButton::A), 0, "A was read");
        assert_eq!(g.analog(AnalogButton::B), 255, "melee was not yet read");
    }

    #[test]
    fn a_stale_sample_keeps_its_taps_but_not_its_state() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(PadSample { lx: 1.0, ..PadSample::default() }, t, true);
        shared.push(PadSample { edge: bit::X, lx: -1.0, ..PadSample::default() }, t, false);
        let g = pad(&mut h, t);
        assert_eq!(g.analog(AnalogButton::White), 255, "left X uses the campaign ability");
        assert_eq!(g.thumb_lx, 32767, "the newest sample's stick");
    }

    #[test]
    fn silence_is_neutral_and_drops_held_presses() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(
            PadSample { b: bit::A, edge: bit::RIGHT_STICK, rt: 1.0, lx: 1.0, ..PadSample::default() },
            t,
            true,
        );
        assert_eq!(pad(&mut h, t + Duration::from_millis(900)).analog(AnalogButton::RightTrigger), 255);
        let g = pad(&mut h, t + HELD_FOR + Duration::from_millis(1));
        assert_eq!(g, crate::gamepad::Gamepad::default(), "no stuck trigger, stick or button");
        // The held B did not come back with a later poll while still silent.
        assert_eq!(pad(&mut h, t + Duration::from_secs(5)).analog(AnalogButton::B), 0);
    }

    #[test]
    fn a_pulse_raises_the_right_motor_until_it_ends_and_never_lowers_it() {
        let shared = Headset::new();
        let t0 = Instant::now();
        let mut pads = HeadsetPads::new(shared.clone());
        pads.set_rumble(HostPadId(1), Rumble { left_motor: 5, right_motor: 100 });
        shared.pulse_right(0.5, 3, t0);
        let r = shared.rumble_at(t0 + std::time::Duration::from_millis(50));
        assert_eq!((r.left_motor, r.right_motor), (5, 32768));
        let r = shared.rumble_at(t0 + std::time::Duration::from_millis(101));
        assert_eq!((r.left_motor, r.right_motor), (5, 100), "over after three ticks");
        shared.pulse_right(0.0, 3, t0);
        assert_eq!(shared.rumble_at(t0).right_motor, 100, "a zero pulse is none");
        shared.pulse_right(1.0, 3, t0);
        shared.clear();
        assert_eq!(shared.rumble_at(t0).right_motor, 100, "cleared with the headset");
    }

    #[test]
    fn non_finite_samples_are_dropped_and_rumble_is_kept_for_the_answer() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        shared.push(PadSample { lx: f32::NAN, edge: bit::A, ..PadSample::default() }, Instant::now(), true);
        assert!(!shared.spoken());
        h.set_rumble(HostPadId(1), Rumble { left_motor: 7, right_motor: 9 });
        assert_eq!(shared.rumble(), Rumble { left_motor: 7, right_motor: 9 });
    }

    #[test]
    fn hand_aim_centres_the_right_stick_and_moves_the_left_along_the_head() {
        use crate::hand_aim::PadAdjust;
        let sample = PadSample { lx: 0.0, ly: 1.0, rx: 0.9, ry: -0.4, ..PadSample::default() };
        let plain = state_of(&sample, 0);
        assert_eq!(adjusted(plain, None).right_stick, (0.9, -0.4), "off: the pad as posted");
        let on = adjusted(plain, Some(PadAdjust { rotate: std::f32::consts::FRAC_PI_2 }));
        assert_eq!(on.right_stick, (0.0, 0.0), "the game sees a centred right stick");
        // Head 90 degrees left of the aim: forward is left of the aim.
        assert!((on.left_stick.0 + 1.0).abs() < 1e-5 && on.left_stick.1.abs() < 1e-5, "{:?}", on.left_stick);
        assert_eq!(on.buttons, plain.buttons, "buttons are untouched");
    }

    fn bits_of(b: u16, pulses: Pulses) -> crate::gamepad::Gamepad {
        let sample = PadSample { b, ..PadSample::default() };
        state_with(&sample, 0, pulses).to_gamepad(&ConvertConfig::default(), false)
    }

    #[test]
    fn a_is_jump_and_no_grip_is_the_flashlight() {
        let row = |touch: &str| BINDINGS.iter().find(|r| r.touch == touch).unwrap();
        assert_eq!((row("A").target, row("A").game), (Target::A, "jump"));
        let flash = |r: &&Binding| r.game.contains("flashlight") || r.target == Target::White;
        assert!(BINDINGS.iter().any(|r| flash(&r)), "the flashlight has a button");
        for r in BINDINGS.iter().filter(flash) {
            assert!(r.bit != bit::LEFT_GRIP && r.bit != bit::RIGHT_GRIP, "{} is a grip", r.touch);
        }
        for r in BINDINGS.iter().filter(|r| r.touch.contains("grip")) {
            assert_ne!(r.target, Target::White, "{}", r.touch);
        }
        let mut seen = 0u16;
        for r in BINDINGS.iter().filter(|r| r.bit != 0) {
            assert_eq!(seen & r.bit, 0, "{} bit used twice", r.touch);
            seen |= r.bit;
        }
    }

    #[test]
    fn the_doc_table_is_the_binding_list() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/platform/input/input.md");
        let doc = std::fs::read_to_string(path).unwrap();
        assert!(doc.contains(&bindings_table()), "docs/platform/input/input.md: the Headset controllers table must equal headset::bindings_table()");
    }

    #[test]
    fn the_mapping_table() {
        use AnalogButton::*;
        let none = Pulses::default();
        let lit = |g: &crate::gamepad::Gamepad| {
            [A, B, X, Y, Black, White].into_iter().filter(|b| g.analog(*b) == 255).collect::<Vec<_>>()
        };
        assert_eq!(lit(&bits_of(bit::A, none)), [A], "right A: jump");
        assert!(lit(&bits_of(bit::B, none)).is_empty(), "right B: no face button");
        assert!(bits_of(bit::B, none).buttons.contains(Buttons::LEFT_THUMB), "right B: crouch");
        assert_eq!(lit(&bits_of(bit::Y, none)), [Black], "left Y: switch grenades");
        assert_eq!(lit(&bits_of(bit::X, none)), [White], "left X: flashlight or camo");
        assert_eq!(lit(&bits_of(bit::LEFT_GRIP, none)), [Y], "left grip: swap or pick up a second weapon");
        assert_eq!(lit(&bits_of(bit::RIGHT_GRIP, none)), [X], "right grip: action or reload");
        assert_eq!(bits_of(bit::RIGHT_GRIP, none).analog(LeftTrigger), 0, "right grip: not the left trigger");
        let g = bits_of(bit::LEFT_STICK | bit::START, none);
        assert!(g.buttons.contains(Buttons::LEFT_THUMB), "left stick click: crouch");
        assert_eq!(lit(&bits_of(bit::RIGHT_STICK, none)), [B], "right stick click: melee");
        assert!(!bits_of(bit::RIGHT_STICK, none).buttons.contains(Buttons::RIGHT_THUMB), "right stick click: no zoom click");
        assert!(g.buttons.contains(Buttons::START), "menu: start");
        let trig = state_with(&PadSample { lt: 1.0, rt: 1.0, ..PadSample::default() }, 0, none)
            .to_gamepad(&ConvertConfig::default(), false);
        assert_eq!((trig.analog(LeftTrigger), trig.analog(RightTrigger)), (255, 255), "grenade, fire");
    }

    /// A hand grab holds the retail X while the sim asks, and no longer; the
    /// button's own press reads as it always did.
    #[test]
    fn a_hand_pickup_holds_x_only_while_the_sim_asks_and_leaves_the_button_alone() {
        use AnalogButton::X;
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(PadSample::default(), t, true);
        assert_eq!(pad(&mut h, t).analog(X), 0, "idle");
        shared.hold_pickup(10, true);
        assert_eq!(pad(&mut h, t).analog(X), 255, "held");
        shared.hold_pickup(11, true);
        assert_eq!(pad(&mut h, t).analog(X), 255, "still held");
        shared.hold_pickup(12, false);
        assert_eq!(pad(&mut h, t).analog(X), 0, "let go at once");
        shared.push(PadSample { b: bit::RIGHT_GRIP, ..PadSample::default() }, t, true);
        assert_eq!(pad(&mut h, t).analog(X), 255, "right grip is still X");
    }

    /// The fire gate reads the right trigger released while the sim asks
    /// (in game ticks), and nothing else on the pad changes.
    #[test]
    fn a_fire_gate_releases_only_the_right_trigger_while_the_sim_asks() {
        use AnalogButton::{LeftTrigger, RightTrigger, X};
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        let held = PadSample { rt: 1.0, lt: 1.0, b: bit::RIGHT_GRIP, ..PadSample::default() };
        shared.push(held, t, true);
        let read = |h: &mut HeadsetPads| {
            let p = pad(h, t);
            (p.analog(RightTrigger), p.analog(LeftTrigger), p.analog(X))
        };
        assert_eq!(read(&mut h), (255, 255, 255), "no gate");
        shared.hold_fire_off(10, true);
        assert_eq!(read(&mut h), (0, 255, 255), "gated: fire off, grenade and X kept");
        shared.hold_fire_off(11, true);
        assert_eq!(read(&mut h).0, 0, "still gated");
        shared.hold_fire_off(12, false);
        assert_eq!(read(&mut h).0, 255, "let through at once");
    }

    #[test]
    fn detected_gestures_update_diagnostics_without_pressing_combat_buttons() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(PadSample::default(), t, true);
        shared.note_gestures(10, Fired { melee: true, reload: true });
        assert_eq!(shared.gesture_counts(), [1, 1]);
        assert_eq!(pad(&mut h, t), crate::gamepad::Gamepad::default());
        shared.clear();
        assert_eq!(shared.gesture_counts(), [0, 0]);
    }

    #[test]
    fn grunt_grip_consumes_the_press_until_release() {
        use AnalogButton::{LeftTrigger, RightTrigger, X};

        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        let squeeze = PadSample {
            b: bit::RIGHT_GRIP, edge: bit::RIGHT_GRIP, rt: 1.0, lt: 1.0,
            ..PadSample::default()
        };
        let buttons = |h: &mut HeadsetPads| {
            let g = pad(h, t);
            (g.analog(X), g.analog(RightTrigger), g.analog(LeftTrigger))
        };

        shared.set_grunt_hand(true, false);
        shared.push(squeeze, t, true);
        assert_eq!(buttons(&mut h), (0, 255, 255));
        shared.set_grunt_hand(false, true);
        assert_eq!(buttons(&mut h), (0, 0, 255));
        shared.set_grunt_hand(false, false);
        assert_eq!(buttons(&mut h), (0, 255, 255));
        shared.push(PadSample::default(), t, true);
        assert_eq!(buttons(&mut h), (0, 0, 0));
        shared.push(squeeze, t, true);
        assert_eq!(buttons(&mut h), (255, 255, 255));
    }

    /// A squeeze already held when the hand enters reach is claimed and
    /// stays claimed if reach is lost mid-hold; only a release frees the
    /// grip, and a fresh squeeze in reach is claimed again.
    #[test]
    fn grunt_grip_claims_a_held_squeeze_and_frees_it_only_on_release() {
        use AnalogButton::X;

        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        let squeeze = PadSample { b: bit::RIGHT_GRIP, edge: bit::RIGHT_GRIP, ..PadSample::default() };
        let held = PadSample { b: bit::RIGHT_GRIP, ..PadSample::default() };
        let x = |h: &mut HeadsetPads| pad(h, t).analog(X);

        shared.push(squeeze, t, true);
        assert_eq!(x(&mut h), 255, "out of reach: the grip is X");
        shared.set_grunt_hand(true, false);
        assert_eq!(x(&mut h), 0, "hand enters reach mid-squeeze: claimed");
        shared.set_grunt_hand(false, false);
        shared.push(held, t, true);
        assert_eq!(x(&mut h), 0, "reach lost, still held: stays claimed");
        shared.push(PadSample::default(), t, true);
        assert_eq!(x(&mut h), 0, "released");
        shared.push(squeeze, t, true);
        assert_eq!(x(&mut h), 255, "fresh squeeze out of reach: X again");
        shared.push(PadSample::default(), t, true);
        shared.set_grunt_hand(true, false);
        shared.push(squeeze, t, true);
        assert_eq!(x(&mut h), 0, "reacquired: a squeeze in reach is claimed");
    }
}
