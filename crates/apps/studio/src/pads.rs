//! The controllers plugged into this machine, for the two things in Studio
//! that take one:
//!
//! ```text
//! a picture or a dialog that is flown   ui::kit::pad::want()
//!   -> Pads::feed, before the next frame
//!        Studio in front, no game has it -> Dear ImGui's gamepad keys
//!        else                            -> every key let go
//! the game played in the window         held()
//!   -> Pads::hold, before the next frame
//!        its window in front             -> the sticks as they are
//!        else                            -> all at rest
//! ```
//!
//! Nothing is read until something asks, and nothing is given once it stops
//! asking. A game reads the same controller itself, behind another window
//! too, so while one runs the controller is the game's ([`taken`]).
//!
//! A stick sends no window event: one at rest is looked at as often as the
//! window draws with nothing moving (`perf::Redraw`), and while one is over
//! every frame is drawn.

use std::cell::Cell;

use dear_imgui_rs::Key;
use input::HostBackend;
use input::host::{HostButton, HostPad, HostPadState};

use crate::App;
use crate::play::LinkView;
use crate::play::warm::PlayState;
use crate::ui::kit::pad::{self, Has};

thread_local! {
    static HELD_WANTED: Cell<bool> = const { Cell::new(false) };
    static HELD: Cell<HostPadState> = Cell::new(HostPadState::default());
}

/// The controller for the game played in the window, as it was before this
/// frame. Asked for each frame it is played.
pub(crate) fn held() -> HostPadState {
    HELD_WANTED.with(|w| w.set(true));
    let state = HELD.with(Cell::get);
    if state != HostPadState::default() {
        crate::perf::keep_drawing("controller");
    }
    state
}

/// A game has the controller: Studio holds the devices for its own game, or
/// one on this machine runs, which reads the controller itself.
pub fn taken(app: &App) -> bool {
    let p = &app.pairing;
    p.input.captured() || p.link.as_deref().is_some_and(|l| plays(l, p.held, p.play_state))
}

/// A game at rest or paused reads nothing, and one on another machine has a
/// controller of its own.
fn plays(link: &LinkView, held: bool, state: PlayState) -> bool {
    link.paired && !link.over_lab && !link.paused && !held && state != PlayState::Warm
}

/// Dear ImGui's gamepad keys and how far each is over, 0 to 1.
fn keys(s: &HostPadState) -> [(Key, f32); 24] {
    let on = |b| f32::from(u8::from(s.buttons.contains(b)));
    let over = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    [
        (Key::GamepadFaceDown, on(HostButton::South)),
        (Key::GamepadFaceRight, on(HostButton::East)),
        (Key::GamepadFaceLeft, on(HostButton::West)),
        (Key::GamepadFaceUp, on(HostButton::North)),
        (Key::GamepadL1, on(HostButton::LeftBumper)),
        (Key::GamepadR1, on(HostButton::RightBumper)),
        (Key::GamepadBack, on(HostButton::Back)),
        (Key::GamepadStart, on(HostButton::Start)),
        (Key::GamepadL3, on(HostButton::LeftStick)),
        (Key::GamepadR3, on(HostButton::RightStick)),
        (Key::GamepadDpadUp, on(HostButton::DpadUp)),
        (Key::GamepadDpadDown, on(HostButton::DpadDown)),
        (Key::GamepadDpadLeft, on(HostButton::DpadLeft)),
        (Key::GamepadDpadRight, on(HostButton::DpadRight)),
        (Key::GamepadL2, over(s.left_trigger)),
        (Key::GamepadR2, over(s.right_trigger)),
        (Key::GamepadLStickLeft, over(-s.left_stick.0)),
        (Key::GamepadLStickRight, over(s.left_stick.0)),
        (Key::GamepadLStickUp, over(s.left_stick.1)),
        (Key::GamepadLStickDown, over(-s.left_stick.1)),
        (Key::GamepadRStickLeft, over(-s.right_stick.0)),
        (Key::GamepadRStickRight, over(s.right_stick.0)),
        (Key::GamepadRStickUp, over(s.right_stick.1)),
        (Key::GamepadRStickDown, over(-s.right_stick.1)),
    ]
}

/// Two controllers work it together: the buttons of both, and the stick and
/// the trigger that are further over.
fn together(pads: &[HostPad]) -> HostPadState {
    let further = |a: (f32, f32), b: (f32, f32)| if b.0.hypot(b.1) > a.0.hypot(a.1) { b } else { a };
    pads.iter().fold(HostPadState::default(), |mut all, pad| {
        let s = &pad.state;
        for b in HostButton::ALL.into_iter().filter(|b| s.buttons.contains(*b)) {
            all.buttons.set(b, true);
        }
        all.left_stick = further(all.left_stick, s.left_stick);
        all.right_stick = further(all.right_stick, s.right_stick);
        all.left_trigger = all.left_trigger.max(s.left_trigger);
        all.right_trigger = all.right_trigger.max(s.right_trigger);
        all
    })
}

/// How far over a stick or a trigger counts as its key held down.
const DOWN: f32 = 0.5;

/// The machine's controllers, opened the first time one is wanted.
pub struct Pads {
    open: fn() -> Option<Box<dyn HostBackend>>,
    /// `Some(None)`: opening them failed, and is not tried again.
    from: Option<Option<Box<dyn HostBackend>>>,
    /// Dear ImGui has a key of theirs that was not let go.
    given: bool,
}

impl Default for Pads {
    fn default() -> Self {
        Self { open, from: None, given: false }
    }
}

impl Pads {
    /// The controllers as one, or `None` with none connected.
    fn poll(&mut self) -> Option<HostPadState> {
        let open = self.open;
        let pads = self.from.get_or_insert_with(open).as_mut()?.poll();
        (!pads.is_empty()).then(|| together(&pads))
    }

    /// Before each frame that may draw the game being played. `front`: the
    /// window that shows it has the keyboard.
    pub fn hold(&mut self, front: bool) {
        let wanted = HELD_WANTED.with(|w| w.replace(false));
        let state = if wanted && front { self.poll() } else { None };
        HELD.with(|h| h.set(state.unwrap_or_default()));
    }

    /// Once before each frame. `front`: Studio's window has the keyboard.
    /// `taken`: a game has the controller. `give` is Dear ImGui's
    /// `add_key_analog_event`.
    pub fn feed(&mut self, front: bool, taken: bool, mut give: impl FnMut(Key, bool, f32)) {
        let has = if !pad::wanted() || !front {
            Has::Nobody
        } else if taken {
            Has::Game
        } else if let Some(state) = self.poll() {
            for (key, v) in keys(&state) {
                give(key, v >= DOWN, v);
            }
            self.given = true;
            Has::Studio
        } else {
            Has::Nobody
        };
        if has != Has::Studio && std::mem::take(&mut self.given) {
            for (key, _) in keys(&HostPadState::default()) {
                give(key, false, 0.0);
            }
        }
        pad::give(has);
    }
}

#[cfg(target_vendor = "apple")]
fn open() -> Option<Box<dyn HostBackend>> {
    Some(Box::new(input::backend::game_controller::GameControllerPads::new()))
}

#[cfg(not(target_vendor = "apple"))]
fn open() -> Option<Box<dyn HostBackend>> {
    match input::backend::gilrs_pads::GilrsPads::new() {
        Ok(p) => Some(Box::new(p)),
        Err(e) => {
            eprintln!("h2studio: no controllers: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use input::host::HostPadId;

    use super::*;
    use crate::ui::kit::pad::want;

    /// One controller, its left stick up and A down.
    struct Held;

    impl HostBackend for Held {
        fn name(&self) -> &str {
            "held"
        }

        fn poll(&mut self) -> Vec<HostPad> {
            let mut state = HostPadState { left_stick: (0.0, 0.75), ..HostPadState::default() };
            state.buttons.set(HostButton::South, true);
            vec![HostPad { id: HostPadId(1), name: "Held".to_owned(), state, physical: true, supports_rumble: false }]
        }
    }

    fn pads() -> Pads {
        Pads { open: || Some(Box::new(Held)), ..Pads::default() }
    }

    /// What one frame gives, the keys that are over.
    fn fed(pads: &mut Pads, front: bool, taken: bool) -> (usize, Vec<Key>) {
        let (mut all, mut over) = (0, Vec::new());
        pads.feed(front, taken, |key, _, v| {
            all += 1;
            if v > 0.0 {
                over.push(key);
            }
        });
        (all, over)
    }

    #[test]
    fn a_controller_works_studio_only_in_front_and_with_no_game_on_it() {
        let mut p = pads();
        assert_eq!(fed(&mut p, true, false), (0, vec![]), "nothing asked for it");
        assert!(p.from.is_none(), "and it was not opened");

        want();
        assert_eq!(fed(&mut p, true, false).1, [Key::GamepadFaceDown, Key::GamepadLStickUp]);
        assert_eq!(want(), Has::Studio);

        // Behind another window: every key is let go, once.
        assert_eq!(fed(&mut p, false, false), (24, vec![]));
        assert_eq!(want(), Has::Nobody);
        assert_eq!(fed(&mut p, false, false), (0, vec![]));

        // In front again, then a game takes it.
        want();
        assert_eq!(fed(&mut p, true, false).1.len(), 2);
        want();
        assert_eq!(fed(&mut p, true, true), (24, vec![]));
        assert_eq!(want(), Has::Game);
        assert_eq!(fed(&mut p, true, true), (0, vec![]));

        // Nothing asks any more.
        want();
        assert_eq!(fed(&mut p, true, false).1.len(), 2);
        assert_eq!(fed(&mut p, true, false), (24, vec![]));
    }

    #[test]
    fn a_game_played_here_gets_the_sticks_as_they_are() {
        let mut p = pads();
        p.hold(true);
        assert!(p.from.is_none(), "nothing is played");
        assert_eq!(held(), HostPadState::default());

        p.hold(true);
        let state = held();
        assert_eq!(state.left_stick, (0.0, 0.75), "how far over, not only which way");
        assert!(state.buttons.contains(HostButton::South));

        // Its window lost the keyboard: nothing is left held.
        p.hold(false);
        assert_eq!(held(), HostPadState::default());

        // The pictures do not fly with it meanwhile.
        p.hold(true);
        want();
        assert_eq!(fed(&mut p, true, true), (0, vec![]));
        assert_eq!(want(), Has::Game);
        assert_eq!(held().left_stick, (0.0, 0.75));
    }

    #[test]
    fn two_controllers_work_it_together() {
        let pad = |left_stick, down| {
            let mut state = HostPadState { left_stick, ..HostPadState::default() };
            state.buttons.set(down, true);
            HostPad { id: HostPadId(1), name: String::new(), state, physical: true, supports_rumble: false }
        };
        let all = together(&[pad((0.5, 0.0), HostButton::South), pad((0.0, -0.75), HostButton::East)]);
        assert_eq!(all.left_stick, (0.0, -0.75));
        assert!(all.buttons.contains(HostButton::South) && all.buttons.contains(HostButton::East));
    }

    #[test]
    fn a_game_that_runs_has_the_controller_and_one_at_rest_does_not() {
        let app = App::new();
        assert!(!taken(&app), "no game");
        let mut link = crate::play::Play::new().link_view(&app);
        link.paired = true;
        assert!(plays(&link, false, PlayState::Playing));
        assert!(plays(&link, false, PlayState::Idle), "a game Studio did not start");
        assert!(!plays(&link, true, PlayState::Playing), "held at rest");
        assert!(!plays(&link, false, PlayState::Warm));
        link.paused = true;
        assert!(!plays(&link, false, PlayState::Playing));
        link.paused = false;
        link.over_lab = true;
        assert!(!plays(&link, false, PlayState::Playing), "it runs on another machine");
    }
}
