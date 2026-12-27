//! A controller plugged into this machine, for the parts of the window that
//! take one (the camera steered in 3D, `ui::kit::steer`).
//!
//! ```text
//! want()  the dialog, each frame it is up
//!   -> Pads::feed, before the next frame
//!        Studio in front, no game has it -> Dear ImGui's gamepad keys
//!        else                            -> every key let go
//! ```
//!
//! Nothing is read until something asks, and nothing is given once it stops
//! asking. A game reads the same controller itself, behind another window
//! too, so while one runs the controller is the game's ([`taken`]).

use std::cell::Cell;

use dear_imgui_rs::Key;
use input::HostBackend;
use input::host::{HostButton, HostPadState};

use crate::App;
use crate::play::LinkView;
use crate::play::warm::PlayState;

/// Whose the controller is, as of the last [`Pads::feed`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Has {
    /// None is connected, or Studio is not the window in front.
    #[default]
    Nobody,
    /// It works what asked for it.
    Studio,
    /// A game is being played with it.
    Game,
}

thread_local! {
    static WANTED: Cell<bool> = const { Cell::new(false) };
    static HAS: Cell<Has> = const { Cell::new(Has::Nobody) };
}

/// Asks for the controller for the next frame, and says whose it is in this
/// one. While it is Studio's, frames are drawn at full rate: a stick held
/// over sends no window event.
pub fn want() -> Has {
    WANTED.with(|w| w.set(true));
    let has = HAS.with(Cell::get);
    if has == Has::Studio {
        crate::perf::keep_drawing("controller");
    }
    has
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
    /// Once before each frame. `front`: Studio's window has the keyboard.
    /// `taken`: a game has the controller. `give` is Dear ImGui's
    /// `add_key_analog_event`.
    pub fn feed(&mut self, front: bool, taken: bool, mut give: impl FnMut(Key, bool, f32)) {
        let wanted = WANTED.with(|w| w.replace(false));
        let has = if !wanted || !front {
            Has::Nobody
        } else if taken {
            Has::Game
        } else {
            let open = self.open;
            let pads = self.from.get_or_insert_with(open).as_mut().map(|p| p.poll()).unwrap_or_default();
            if pads.is_empty() {
                Has::Nobody
            } else {
                // Two controllers work it together: the one further over.
                let mut most = keys(&HostPadState::default());
                for pad in &pads {
                    for (into, (_, v)) in most.iter_mut().zip(keys(&pad.state)) {
                        into.1 = into.1.max(v);
                    }
                }
                for (key, v) in most {
                    give(key, v >= DOWN, v);
                }
                self.given = true;
                Has::Studio
            }
        };
        if has != Has::Studio && std::mem::take(&mut self.given) {
            for (key, _) in keys(&HostPadState::default()) {
                give(key, false, 0.0);
            }
        }
        HAS.with(|h| h.set(has));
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
    use input::host::{HostPad, HostPadId};

    use super::*;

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
