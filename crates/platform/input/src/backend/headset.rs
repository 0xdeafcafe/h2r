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
//! * Grips are the two spare buttons: left grip White, right grip Black
//!   (the bumpers, [`HostPadState::to_gamepad`]).
//! * Haptics: [`HostBackend::set_rumble`] keeps the motors for the pose
//!   server's answer (`x-h2-rumble`), which the headset applies.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::HostBackend;
use crate::gamepad::Rumble;
use crate::hands::HELD_FOR;
use crate::host::{HostButton, HostPad, HostPadId, HostPadState};

/// The bit layout of `pad.b` and `pad.edge` (one bit per Touch button;
/// the headset app packs them, `platform/quest/app/src/main/cpp/h2quest.h`).
pub mod bit {
    /// Right A: jump.
    pub const A: u16 = 1;
    /// Right B: melee.
    pub const B: u16 = 2;
    /// Left X: action, reload.
    pub const X: u16 = 4;
    /// Left Y: switch weapon.
    pub const Y: u16 = 8;
    /// Left stick click: crouch.
    pub const LEFT_STICK: u16 = 256;
    /// Right stick click: zoom.
    pub const RIGHT_STICK: u16 = 512;
    /// Menu tap: Start.
    pub const START: u16 = 64;
    /// Left grip with Menu: Back.
    pub const BACK: u16 = 128;
    /// Left grip, pressed at 0.6 and released at 0.4 by the headset: White.
    pub const LEFT_GRIP: u16 = 16;
    /// Right grip, the same hysteresis: Black.
    pub const RIGHT_GRIP: u16 = 32;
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
    /// Edge presses not yet seen by a read of the pad.
    pending: u16,
    /// The part of `pending` the last poll reported; a read clears only it.
    reported: u16,
    rumble: Rumble,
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
        }
    }

    /// Whether any sample has arrived.
    pub fn spoken(&self) -> bool {
        self.inner().sample.is_some()
    }

    /// The newest sample and its age at `now`; `None` before any.
    pub fn newest(&self, now: Instant) -> Option<(PadSample, std::time::Duration)> {
        self.inner().sample.map(|(s, at)| (s, now.saturating_duration_since(at)))
    }

    /// The motors the game last set.
    pub fn rumble(&self) -> Rumble {
        self.inner().rumble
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
        let state = state_of(&sample, s.pending);
        adjusted(state, crate::hand_aim::pad_adjust(now))
    }

    /// Forgets the samples and held presses (the headset is gone).
    pub fn clear(&self) {
        let mut s = self.inner();
        s.sample = None;
        s.pending = 0;
        s.reported = 0;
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

/// `sample` with the held `edge` presses as a normalised pad.
pub fn state_of(sample: &PadSample, edge: u16) -> HostPadState {
    let bits = sample.b | edge;
    let down = |b: u16| bits & b != 0;
    let mut state = neutral();
    let pairs = [
        (bit::A, HostButton::South),
        (bit::B, HostButton::East),
        (bit::X, HostButton::West),
        (bit::Y, HostButton::North),
        (bit::LEFT_STICK, HostButton::LeftStick),
        (bit::RIGHT_STICK, HostButton::RightStick),
        (bit::START, HostButton::Start),
        (bit::BACK, HostButton::Back),
        (bit::LEFT_GRIP, HostButton::LeftBumper),
        (bit::RIGHT_GRIP, HostButton::RightBumper),
    ];
    for (b, host) in pairs {
        state.buttons.set(host, down(b));
    }
    let on = |b: u16| if down(b) { 1.0 } else { 0.0 };
    // `bAnalogButtons` order: A, B, X, Y, Black, White. Black is the right
    // grip, White the left.
    state.analog_buttons =
        Some([on(bit::A), on(bit::B), on(bit::X), on(bit::Y), on(bit::RIGHT_GRIP), on(bit::LEFT_GRIP)]);
    state.left_stick = (sample.lx.clamp(-1.0, 1.0), sample.ly.clamp(-1.0, 1.0));
    state.right_stick = (sample.rx.clamp(-1.0, 1.0), sample.ry.clamp(-1.0, 1.0));
    state.left_trigger = sample.lt.clamp(0.0, 1.0);
    state.right_trigger = sample.rt.clamp(0.0, 1.0);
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
        assert_eq!(g.analog(AnalogButton::B), 0);
        assert_eq!(g.analog(AnalogButton::Black), 255, "right grip");
        assert_eq!(g.analog(AnalogButton::White), 255, "left grip");
        assert_eq!(g.analog(AnalogButton::LeftTrigger), 255);
        assert_eq!(g.analog(AnalogButton::RightTrigger), 128);
        assert!(g.buttons.contains(Buttons::START) && g.buttons.contains(Buttons::RIGHT_THUMB));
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
        // B arrives between that poll and the read of the state it made.
        shared.push(PadSample { edge: bit::B, ..PadSample::default() }, t, true);
        h.state_read(HostPadId(1));
        let g = pad(&mut h, t);
        assert_eq!(g.analog(AnalogButton::A), 0, "A was read");
        assert_eq!(g.analog(AnalogButton::B), 255, "B not yet");
    }

    #[test]
    fn a_stale_sample_keeps_its_taps_but_not_its_state() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(PadSample { lx: 1.0, ..PadSample::default() }, t, true);
        shared.push(PadSample { edge: bit::X, lx: -1.0, ..PadSample::default() }, t, false);
        let g = pad(&mut h, t);
        assert_eq!(g.analog(AnalogButton::X), 255);
        assert_eq!(g.thumb_lx, 32767, "the newest sample's stick");
    }

    #[test]
    fn silence_is_neutral_and_drops_held_presses() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        let t = Instant::now();
        shared.push(
            PadSample { b: bit::A, edge: bit::B, rt: 1.0, lx: 1.0, ..PadSample::default() },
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
    fn non_finite_samples_are_dropped_and_rumble_is_kept_for_the_answer() {
        let shared = Headset::new();
        let mut h = HeadsetPads::new(shared.clone());
        shared.push(PadSample { lx: f32::NAN, edge: bit::A, ..PadSample::default() }, Instant::now(), true);
        assert!(!shared.spoken());
        h.set_rumble(HostPadId(1), Rumble { left_motor: 7, right_motor: 9 });
        assert_eq!(shared.rumble(), Rumble { left_motor: 7, right_motor: 9 });
    }

    #[test]
    fn hand_aim_centres_the_right_stick_and_moves_the_left_along_the_body() {
        use crate::hand_aim::PadAdjust;
        let sample = PadSample { lx: 0.0, ly: 1.0, rx: 0.9, ry: -0.4, ..PadSample::default() };
        let plain = state_of(&sample, 0);
        assert_eq!(adjusted(plain, None).right_stick, (0.9, -0.4), "off: the pad as posted");
        let on = adjusted(plain, Some(PadAdjust { rotate: std::f32::consts::FRAC_PI_2 }));
        assert_eq!(on.right_stick, (0.0, 0.0), "the game sees a centred right stick");
        // Body 90 degrees left of the aim: forward is left of the aim.
        assert!((on.left_stick.0 + 1.0).abs() < 1e-5 && on.left_stick.1.abs() < 1e-5, "{:?}", on.left_stick);
        assert_eq!(on.buttons, plain.buttons, "buttons are untouched");
    }
}
