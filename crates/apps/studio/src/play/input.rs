//! Playing the own game from the Game panel: the captured keyboard, mouse
//! and gamepad as the game's pad (docs/apps/studio/game-view.md, "Input").
//!
//! The bindings are the game window's: [`input::bindings::Bindings`] (the
//! desktop table the game's own window plays by) held by the same
//! [`KeyboardMouse`] backend, so a held key, a mouse button and a mouse
//! move make the pad state the window makes. Studio only feeds it the
//! devices ([`Frame`], read from the UI) and sends what it reports as
//! `input.pad` at most once per game tick ([`TICK`]), when it changed.
//!
//! * Capture is asked for ([`Capture::request_capture`]) and decided with
//!   the link in [`Capture::drive`], once a frame: it is refused with no own
//!   game to send to. On capture the camera goes to Player (the game's own
//!   view) and comes back to the mode it was in on release.
//! * Release ([`Capture::request_release`]: Escape, a lost focus, a hidden
//!   panel, a lost game) sends one neutral pad, so no key is left held in
//!   the game. While released nothing is sent.
//! * Escape is Studio's, not the game's: it never reaches the pad.
//!
//! [`Capture::drive`] is the whole policy over a [`Link`], so tests drive it
//! with a recording link; `Play::drive_input` runs it once a frame over the
//! real link without blocking on the answer.

use std::collections::BTreeSet;
use std::fmt;
use std::time::{Duration, Instant};

use agent_proto::editor::method::CONTROLLER;
use agent_proto::{PadParams, PadStep, method};
use input::HostBackend;
use input::HostPadId;
use input::backend::keyboard::KeyboardMouse;
use input::bindings::{Bindings, MouseButton};
use input::host::{HostButton, HostPadState};
use serde_json::{Value, json};

use super::Play;
use super::camera::{self, Mode};
use super::link::Purpose;
use super::stage::Link;
use crate::App;
use crate::camera::CameraMode;

/// How often a changed pad is sent at most: one game tick (30 Hz).
pub const TICK: Duration = Duration::from_nanos(1_000_000_000 / 30);

/// Why a capture was refused with no game to play.
pub const NO_GAME: &str =
    "no game of its own to play: start one with F5 (an attached game takes no input from ick)";

/// What the panel asked for since the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Want {
    #[default]
    Nothing,
    Capture,
    Release,
}

/// A physical gamepad's state, as the panel read it: names from
/// `agent_proto::pad::PAD_BUTTONS`, sticks -1..1 with +y up, triggers 0..1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadSample {
    pub buttons: Vec<&'static str>,
    pub left: [f32; 2],
    pub right: [f32; 2],
    pub lt: f32,
    pub rt: f32,
}

impl PadSample {
    /// The controller `s` as it is: how far each stick and trigger is over.
    pub fn of(s: &HostPadState) -> Self {
        Self {
            buttons: HostButton::ALL.into_iter().filter(|b| s.buttons.contains(*b)).map(pad_name).collect(),
            left: [s.left_stick.0, s.left_stick.1],
            right: [s.right_stick.0, s.right_stick.1],
            lt: s.left_trigger,
            rt: s.right_trigger,
        }
    }
}

/// The devices as one UI frame read them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Held keys by W3C `code` name (`KeyW`, `Space`, `ShiftLeft`).
    pub keys: BTreeSet<&'static str>,
    pub mouse: Vec<MouseButton>,
    /// Mouse movement since the last frame, in counts (+y down).
    pub look: (f64, f64),
    pub pad: PadSample,
}

/// The panel's hold on the keyboard, the mouse and the gamepad.
pub struct Capture {
    keyboard: KeyboardMouse,
    want: Want,
    on: bool,
    /// The panel drew and fed this frame (a hidden panel releases).
    alive: bool,
    /// The click that captured is still down: not a shot.
    mouse_gate: bool,
    keys: BTreeSet<&'static str>,
    mouse: Vec<MouseButton>,
    pad: PadSample,
    /// The camera mode to go back to on release.
    prior: Option<Mode>,
    last: Option<PadStep>,
    next: Option<Instant>,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            keyboard: KeyboardMouse::new(Bindings::default()),
            want: Want::Nothing,
            on: false,
            alive: false,
            mouse_gate: false,
            keys: BTreeSet::new(),
            mouse: Vec::new(),
            pad: PadSample::default(),
            prior: None,
            last: None,
            next: None,
        }
    }
}

impl fmt::Debug for Capture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capture")
            .field("on", &self.on)
            .field("want", &self.want)
            .finish_non_exhaustive()
    }
}

impl Capture {
    /// Studio holds the keyboard, the mouse and the gamepad for the game.
    pub fn captured(&self) -> bool {
        self.on
    }

    /// Ask to capture; [`Capture::drive`] decides.
    pub fn request_capture(&mut self) {
        if !self.on {
            self.want = Want::Capture;
        }
    }

    /// Ask to release (Escape, the toggle, a lost focus).
    pub fn request_release(&mut self) {
        if self.on {
            self.want = Want::Release;
        }
    }

    /// Whether `button` of the controller goes down in `frame`, which is
    /// not fed yet.
    pub fn presses(&self, frame: &Frame, button: &str) -> bool {
        let down = |pad: &PadSample| pad.buttons.contains(&button);
        self.on && down(&frame.pad) && !down(&self.pad)
    }

    /// The panel's devices this frame. Ignored unless captured. Also says
    /// the panel is drawn: a captured panel that stops feeding releases.
    pub fn feed(&mut self, frame: &Frame) {
        if !self.on {
            return;
        }
        self.alive = true;
        let up: Vec<_> = self.keys.difference(&frame.keys).copied().collect();
        let down: Vec<_> = frame.keys.difference(&self.keys).copied().collect();
        for key in up {
            self.keyboard.key_up(key);
        }
        for key in down {
            self.keyboard.key_down(key);
        }
        self.keys = frame.keys.clone();
        // The click that captured is not a shot: mouse buttons count once
        // every one has been up.
        if frame.mouse.is_empty() {
            self.mouse_gate = false;
        }
        let mouse: Vec<MouseButton> = if self.mouse_gate { Vec::new() } else { frame.mouse.clone() };
        for b in self.mouse.iter().filter(|b| !mouse.contains(b)) {
            self.keyboard.mouse_button(*b, false);
        }
        for b in mouse.iter().filter(|b| !self.mouse.contains(b)) {
            self.keyboard.mouse_button(*b, true);
        }
        self.mouse = mouse;
        self.keyboard.mouse_motion(frame.look.0, frame.look.1);
        self.pad = frame.pad.clone();
    }

    /// Once a frame. `game` is the own game's link when it is up and offers
    /// `input.pad`; `view` is the panel's camera. Handles what was asked
    /// for, then sends the pad if it changed. `Ok(true)` when a pad was
    /// sent. An `Err` is a refusal or a failed send for the status line.
    pub fn drive(
        &mut self,
        game: Option<&mut dyn Link>,
        view: &mut camera::Sync,
        now: Instant,
    ) -> Result<bool, String> {
        let want = std::mem::take(&mut self.want);
        let mut alive = std::mem::take(&mut self.alive);
        let Some(game) = game else {
            // The game is gone (or there never was one): nothing to send to.
            let was = self.on;
            self.drop_capture(view);
            return if was && want != Want::Release {
                Err("the game's link is gone: input released".to_owned())
            } else if want == Want::Capture {
                Err(NO_GAME.to_owned())
            } else {
                Ok(false)
            };
        };
        match want {
            Want::Capture if !self.on => {
                self.begin(view);
                alive = true;
            }
            Want::Release => return self.end(game, view),
            _ => {}
        }
        if !self.on {
            return Ok(false);
        }
        if !alive {
            // The panel was not drawn: nobody is holding the keys.
            return self.end(game, view);
        }
        self.step(game, now)
    }

    fn begin(&mut self, view: &mut camera::Sync) {
        self.on = true;
        self.alive = true;
        self.mouse_gate = true;
        self.clear_devices();
        self.last = None;
        self.next = None;
        self.prior = Some(view.mode());
        if view.mode() != Mode::Player {
            view.choose(Mode::Player, None);
        }
    }

    /// Release: the camera goes back, and one neutral pad is sent.
    fn end(&mut self, game: &mut dyn Link, view: &mut camera::Sync) -> Result<bool, String> {
        if !self.on {
            return Ok(false);
        }
        self.drop_capture(view);
        game.call(method::INPUT_PAD, params(PadStep::default()))?;
        Ok(true)
    }

    /// Stop capturing without a send.
    fn drop_capture(&mut self, view: &mut camera::Sync) {
        if !std::mem::replace(&mut self.on, false) {
            return;
        }
        self.clear_devices();
        self.last = None;
        if let Some(mode) = self.prior.take()
            && mode != Mode::Player
        {
            view.choose(mode, None);
        }
    }

    fn clear_devices(&mut self) {
        self.keyboard.release_all();
        self.keys.clear();
        self.mouse.clear();
        self.pad = PadSample::default();
    }

    fn step(&mut self, game: &mut dyn Link, now: Instant) -> Result<bool, String> {
        if self.next.is_some_and(|due| now < due) {
            return Ok(false);
        }
        let step = merge(pad_step(&self.keyboard.state()), &self.pad);
        let changed = self.last.as_ref() != Some(&step);
        if changed {
            game.call(method::INPUT_PAD, params(step.clone()))?;
            self.last = Some(step);
        }
        // The state carried the motion pending: spent either way.
        self.keyboard.state_read(HostPadId(0));
        self.next = Some(now + TICK);
        Ok(changed)
    }
}

/// `input.pad` holding `step` until the next one.
fn params(step: PadStep) -> Value {
    serde_json::to_value(PadParams { steps: vec![step], ..Default::default() })
        .unwrap_or(Value::Null)
}

/// A button's name on the game's pad (`agent_proto::pad::PAD_BUTTONS`).
fn pad_name(b: HostButton) -> &'static str {
    match b {
        HostButton::South => "a",
        HostButton::East => "b",
        HostButton::West => "x",
        HostButton::North => "y",
        HostButton::LeftBumper => "white",
        HostButton::RightBumper => "black",
        HostButton::Back => "back",
        HostButton::Start => "start",
        HostButton::LeftStick => "ls",
        HostButton::RightStick => "rs",
        HostButton::DpadUp => "up",
        HostButton::DpadDown => "down",
        HostButton::DpadLeft => "left",
        HostButton::DpadRight => "right",
    }
}

/// The agent's step for a host pad state: the held buttons by name.
pub fn pad_step(s: &HostPadState) -> PadStep {
    let pad = PadSample::of(s);
    PadStep {
        buttons: pad.buttons.iter().map(|b| (*b).to_owned()).collect(),
        left: pad.left,
        right: pad.right,
        lt: (pad.lt > 0.0).then_some(pad.lt),
        rt: (pad.rt > 0.0).then_some(pad.rt),
        ..Default::default()
    }
}

/// The keyboard's step with a physical gamepad's: the buttons together,
/// the larger stick and the larger pull, as the game's own window merges.
fn merge(mut step: PadStep, pad: &PadSample) -> PadStep {
    for b in &pad.buttons {
        if !step.buttons.iter().any(|h| h == b) {
            step.buttons.push((*b).to_owned());
        }
    }
    let strength = |v: [f32; 2]| v[0].hypot(v[1]);
    if strength(pad.left) > strength(step.left) {
        step.left = pad.left;
    }
    if strength(pad.right) > strength(step.right) {
        step.right = pad.right;
    }
    let pull = |a: Option<f32>, b: f32| {
        let v = a.unwrap_or(0.0).max(b);
        (v > 0.0).then_some(v)
    };
    step.lt = pull(step.lt, pad.lt);
    step.rt = pull(step.rt, pad.rt);
    step
}

/// The real game's link: the call goes to the link's thread and its answer
/// is not held up for. A pad is the whole state, so the newest replaces one
/// still waiting (`Link::call_latest`): a busy game is never sent a backlog
/// of held keys after the keys were let go.
struct Queued<'a>(&'a Play);

impl Link for Queued<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if let Some(l) = &self.0.link {
            l.call_latest(method, params, Purpose::Control("input"));
        }
        Ok(Value::Null)
    }
}

impl Play {
    /// The game this Studio started is the one it is linked to, and offers
    /// `method`.
    fn own_offers(&self, method: &str) -> bool {
        self.is_paired()
            && self.child_endpoint.is_some()
            && self.endpoint() == self.child_endpoint.as_ref()
            && self.has_method(method)
    }

    /// Once a frame: whether the controller goes to and fro between the Free
    /// cam and the game under it, and the game told who has it
    /// (`crate::pads::Hands`).
    pub(super) fn drive_hands(&mut self, app: &mut App, now: Instant) {
        let bridge = &mut app.pairing;
        if !self.own_offers(CONTROLLER) {
            bridge.hands.gone();
            return;
        }
        let free = bridge.view.mode() == Mode::Editor
            && bridge.view.drawn().is_some()
            && bridge.camera.mode == CameraMode::Free
            && !bridge.input.captured();
        bridge.hands.set_free(free);
        if let (Some(studio), Some(link)) = (bridge.hands.tell(now), &self.link) {
            link.call_latest(CONTROLLER, json!({"editor": studio}), Purpose::Control("controller"));
        }
    }

    /// Once a frame: the panel's capture, over the own game's link. With no
    /// own game paired that offers `input.pad` there is nothing to send to.
    pub(super) fn drive_input(&mut self, app: &mut App) {
        let up = self.own_offers(method::INPUT_PAD);
        let now = Instant::now();
        let bridge = &mut app.pairing;
        let result = if up {
            bridge.input.drive(Some(&mut Queued(self)), &mut bridge.view, now)
        } else {
            bridge.input.drive(None, &mut bridge.view, now)
        };
        match result {
            Ok(true) => {
                if let Some(picture) = app.pairing.picture.as_mut() {
                    picture.note_input(now);
                }
            }
            Ok(false) => {}
            Err(why) => app.error(why),
        }
    }
}

#[cfg(test)]
mod tests;
