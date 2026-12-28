//! The controllers plugged into this machine, for the things in Studio
//! that take one:
//!
//! ```text
//! Pressed by in Cursors and buttons    input::control_sets::listen(true)
//!   -> Pads::feed or Pads::hold, before combining the controllers
//!        neutral, press, release          a single device name and control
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
//! too, so while one runs the controller is the game's ([`side`]).
//!
//! With the Free cam over a game that is played the controller is Studio's,
//! which flies the camera, until it is handed over ([`Hands`]): by Start,
//! the one button such a game never gets (`cli`'s `NoStart`), by the World's
//! View menu or by the command pane. The game is told who has it
//! (`editor.controller`) and sees its controllers at rest meanwhile. Who it
//! goes to starts with all of it let go ([`LetGo`]), either way round.
//!
//! A stick sends no window event: one at rest is looked at as often as the
//! window draws with nothing moving (`perf::Redraw`), and while one is over
//! every frame is drawn.

use std::cell::Cell;
use std::time::{Duration, Instant};

use dear_imgui_rs::Key;
use input::host::{HostButton, HostPad, HostPadState};
use input::{HostBackend, LetGo};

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

/// Whose the controller is, with Studio's window in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// No game reads one.
    Studio,
    /// Studio holds the devices for its own game, or one on this machine
    /// runs, which reads the controller itself.
    Game,
    /// The Free cam is over a game that is played: it goes to and fro, and
    /// the game has it now or not.
    Either { game: bool },
}

impl Side {
    /// The game has it.
    fn game(self) -> bool {
        matches!(self, Self::Game | Self::Either { game: true })
    }
}

/// See [`Side`].
pub fn side(app: &App) -> Side {
    let p = &app.pairing;
    if p.input.captured() {
        Side::Game
    } else if !p.link.as_deref().is_some_and(|l| plays(l, p.held, p.play_state)) {
        Side::Studio
    } else {
        p.hands.whose().map_or(Side::Game, |game| Side::Either { game })
    }
}

/// While it goes to and fro, whether the game has it.
pub(crate) fn shared(app: &App) -> Option<bool> {
    match side(app) {
        Side::Either { game } => Some(game),
        Side::Studio | Side::Game => None,
    }
}

/// Who has the controller while the Free cam is over Studio's own game: the
/// camera, until it is handed to the game.
#[derive(Debug, Default)]
pub struct Hands {
    /// The Free cam is over the game, which can be told.
    free: bool,
    /// It was handed to the game. Forgotten once the camera is another.
    game: bool,
    /// Studio had it in the frame before.
    studio: bool,
    /// When the game was last told that Studio has it.
    told: Option<Instant>,
}

impl Hands {
    /// How often the game is told again, well within its
    /// `agent_proto::editor::controller::LAPSE`.
    const RENEW: Duration = Duration::from_secs(1);

    /// Once a frame: whether the Free cam is over a game that can be told.
    pub(crate) fn set_free(&mut self, free: bool) {
        self.free = free;
        self.game &= free;
    }

    /// It can be handed over, and the game has it.
    pub(crate) fn whose(&self) -> Option<bool> {
        self.free.then_some(self.game)
    }

    /// To the game, or back to the camera.
    pub fn hand_over(&mut self) {
        self.game = self.free && !self.game;
    }

    /// The game does not let go of it: it keeps it.
    pub(crate) fn refused(&mut self) {
        self.game = self.free;
        self.told = None;
    }

    /// After [`Pads::feed`], which answered `over`.
    pub fn fed(&mut self, over: bool) {
        if over {
            self.hand_over();
        }
        self.studio = pad::has() == Has::Studio;
    }

    /// What to tell the game now, if anything: whether Studio has it.
    pub(crate) fn tell(&mut self, now: Instant) -> Option<bool> {
        let studio = self.free && self.studio;
        let due = match self.told {
            Some(at) => !studio || now.saturating_duration_since(at) >= Self::RENEW,
            None => studio,
        };
        if due {
            self.told = studio.then_some(now);
        }
        due.then_some(studio)
    }

    /// There is no game to tell.
    pub(crate) fn gone(&mut self) {
        self.set_free(false);
        self.told = None;
    }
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
    /// Start was seen up since it was last pressed.
    start_up: bool,
    /// For the camera, and for the game played in the window.
    camera: LetGo,
    game: LetGo,
}

impl Default for Pads {
    fn default() -> Self {
        Self { open, from: None, given: false, start_up: false, camera: LetGo::default(), game: LetGo::default() }
    }
}

impl Pads {
    /// The controllers as one, or `None` with none connected.
    fn poll(&mut self) -> Option<HostPadState> {
        let open = self.open;
        let pads = self.from.get_or_insert_with(open).as_mut()?.poll();
        if input::control_sets::observe(&pads) {
            return None;
        }
        (!pads.is_empty()).then(|| together(&pads))
    }

    /// Before each frame that may draw the game being played. `front`: the
    /// window that shows it has the keyboard.
    pub fn hold(&mut self, front: bool, side: Side) {
        let wanted = HELD_WANTED.with(|w| w.replace(false));
        let read = if wanted && front { self.poll() } else { None };
        let state = match read {
            Some(state) if side.game() => self.game.pass(true, state),
            _ if side.game() => HostPadState::default(),
            _ => self.game.pass(false, HostPadState::default()),
        };
        HELD.with(|h| h.set(state));
    }

    /// Once before each frame. `front`: Studio's window has the keyboard.
    /// `give` is Dear ImGui's `add_key_analog_event`. Answers whether Start
    /// handed it over, for [`Hands::fed`].
    pub fn feed(&mut self, front: bool, side: Side, mut give: impl FnMut(Key, bool, f32)) -> bool {
        let asked = pad::wanted() && front;
        let capturing = front && input::control_sets::listening();
        let state = if capturing || (asked && side != Side::Game) { self.poll() } else { None };
        let shared = matches!(side, Side::Either { .. });
        let start = state.is_some_and(|s| s.buttons.contains(HostButton::Start));
        let over = shared && start && self.start_up;
        self.start_up = state.is_some() && !start;
        let has = match state {
            None if asked && side == Side::Game => Has::Game,
            None => Has::Nobody,
            Some(_) if side.game() != over => Has::Game,
            Some(_) => Has::Studio,
        };
        let state = match has {
            Has::Studio | Has::Game => self.camera.pass(has == Has::Studio, state.unwrap_or_default()),
            Has::Nobody => HostPadState::default(),
        };
        if has == Has::Studio || std::mem::take(&mut self.given) {
            for (key, v) in keys(&state) {
                give(key, v >= DOWN, v);
            }
        }
        self.given = has == Has::Studio;
        pad::share(shared && has != Has::Nobody);
        pad::give(has);
        over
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

    thread_local! {
        static NOW: Cell<HostPadState> = Cell::new(HostPadState::default());
    }

    fn holds(left_stick: (f32, f32), down: &[HostButton]) {
        let mut state = HostPadState { left_stick, ..HostPadState::default() };
        for b in down {
            state.buttons.set(*b, true);
        }
        NOW.set(state);
    }

    /// One controller, held as [`holds`] says.
    struct Held;

    impl HostBackend for Held {
        fn name(&self) -> &str {
            "held"
        }

        fn poll(&mut self) -> Vec<HostPad> {
            vec![HostPad { id: HostPadId(1), name: "Held".to_owned(), state: NOW.get(), physical: true, supports_rumble: false }]
        }
    }

    /// Its left stick is up and A is down.
    fn pads() -> Pads {
        holds((0.0, 0.75), &[HostButton::South]);
        Pads { open: || Some(Box::new(Held)), ..Pads::default() }
    }

    /// What one frame gives, the keys that are over.
    fn fed(pads: &mut Pads, front: bool, side: Side) -> (usize, Vec<Key>) {
        let (mut all, mut over) = (0, Vec::new());
        pads.feed(front, side, |key, _, v| {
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
        assert_eq!(fed(&mut p, true, Side::Studio), (0, vec![]), "nothing asked for it");
        assert!(p.from.is_none(), "and it was not opened");

        want();
        assert_eq!(fed(&mut p, true, Side::Studio).1, [Key::GamepadFaceDown, Key::GamepadLStickUp]);
        assert_eq!(want(), Has::Studio);

        // Behind another window: every key is let go, once.
        assert_eq!(fed(&mut p, false, Side::Studio), (24, vec![]));
        assert_eq!(want(), Has::Nobody);
        assert_eq!(fed(&mut p, false, Side::Studio), (0, vec![]));

        // In front again, then a game takes it.
        want();
        assert_eq!(fed(&mut p, true, Side::Studio).1.len(), 2);
        want();
        assert_eq!(fed(&mut p, true, Side::Game), (24, vec![]));
        assert_eq!(want(), Has::Game);
        assert_eq!(fed(&mut p, true, Side::Game), (0, vec![]));

        // The game is gone: what it was held for is over first.
        want();
        assert!(fed(&mut p, true, Side::Studio).1.is_empty());
        holds((0.0, 0.0), &[]);
        want();
        assert!(fed(&mut p, true, Side::Studio).1.is_empty());
        holds((0.0, 0.75), &[HostButton::South]);
        want();
        assert_eq!(fed(&mut p, true, Side::Studio).1.len(), 2);

        // Nothing asks any more.
        assert_eq!(fed(&mut p, true, Side::Studio), (24, vec![]));
    }

    /// One frame with the Free cam over a game that is played, as `main` and
    /// `Play::drive_hands` run it: the keys that are over in Studio, whether
    /// the game's gate has the controller to itself, and what it was told.
    fn round(p: &mut Pads, hands: &mut Hands, front: bool) -> (Vec<Key>, Has, Option<bool>) {
        want();
        hands.set_free(true);
        let mut over = Vec::new();
        let gave = p.feed(front, Side::Either { game: hands.game }, |key, _, v| {
            if v > 0.0 {
                over.push(key);
            }
        });
        hands.fed(gave);
        (over, pad::has(), hands.tell(Instant::now()))
    }

    #[test]
    fn start_hands_the_controller_from_the_free_cam_to_the_game_and_back() {
        const FLIES: (f32, f32) = (0.0, 1.0);
        let (mut p, mut hands) = (pads(), Hands::default());
        holds(FLIES, &[]);
        assert_eq!(round(&mut p, &mut hands, true), (vec![Key::GamepadLStickUp], Has::Studio, Some(true)), "the camera's first, and the game is told");
        assert_eq!(round(&mut p, &mut hands, true).2, None, "once");

        // Start, with the stick still over: the camera stops at once.
        holds(FLIES, &[HostButton::Start]);
        assert_eq!(round(&mut p, &mut hands, true), (vec![], Has::Game, Some(false)));
        // Held down it does not go back.
        assert_eq!(round(&mut p, &mut hands, true), (vec![], Has::Game, None));
        holds(FLIES, &[]);
        assert_eq!(round(&mut p, &mut hands, true), (vec![], Has::Game, None));

        // And back, with the stick over for the game: it does not fly the
        // camera until it was let go.
        holds(FLIES, &[HostButton::Start]);
        assert_eq!(round(&mut p, &mut hands, true), (vec![], Has::Studio, Some(true)));
        holds(FLIES, &[]);
        assert!(round(&mut p, &mut hands, true).0.is_empty());
        holds((0.0, 0.0), &[]);
        assert!(round(&mut p, &mut hands, true).0.is_empty());
        holds(FLIES, &[]);
        assert_eq!(round(&mut p, &mut hands, true).0, [Key::GamepadLStickUp]);

        // Behind another window the game has it.
        assert_eq!(round(&mut p, &mut hands, false), (vec![], Has::Nobody, Some(false)));
    }

    #[test]
    fn a_game_told_that_studio_has_it_is_told_again_and_a_new_camera_starts_with_studio() {
        let mut hands = Hands::default();
        hands.hand_over();
        assert_eq!(hands.whose(), None, "nothing to hand over");
        hands.set_free(true);
        hands.studio = true;
        let now = Instant::now();
        assert_eq!(hands.tell(now), Some(true));
        assert_eq!(hands.tell(now + Hands::RENEW / 2), None);
        assert_eq!(hands.tell(now + Hands::RENEW), Some(true));
        assert!(Hands::RENEW * 2 < agent_proto::editor::controller::LAPSE);
        // Another camera: the game's, and the choice is forgotten.
        hands.hand_over();
        assert_eq!(hands.whose(), Some(true));
        hands.set_free(false);
        assert_eq!(hands.tell(now + Hands::RENEW), Some(false));
        hands.set_free(true);
        assert_eq!(hands.whose(), Some(false));
        // A game that will not let go of it keeps it.
        hands.refused();
        assert_eq!(hands.whose(), Some(true));
    }

    #[test]
    fn a_game_played_here_starts_with_what_flew_the_camera_let_go() {
        let mut p = pads();
        held();
        p.hold(true, Side::Either { game: false });
        assert_eq!(held(), HostPadState::default(), "the camera has it");
        p.hold(true, Side::Game);
        assert_eq!(held(), HostPadState::default(), "still held");
        holds((0.0, 0.1), &[]);
        p.hold(true, Side::Game);
        assert_eq!(held().left_stick, (0.0, 0.1));
        holds((0.0, 1.0), &[]);
        p.hold(true, Side::Game);
        assert_eq!(held().left_stick, (0.0, 1.0));
    }

    #[test]
    fn a_game_played_here_gets_the_sticks_as_they_are() {
        let mut p = pads();
        p.hold(true, Side::Game);
        assert!(p.from.is_none(), "nothing is played");
        assert_eq!(held(), HostPadState::default());

        p.hold(true, Side::Game);
        let state = held();
        assert_eq!(state.left_stick, (0.0, 0.75), "how far over, not only which way");
        assert!(state.buttons.contains(HostButton::South));

        // Its window lost the keyboard: nothing is left held.
        p.hold(false, Side::Game);
        assert_eq!(held(), HostPadState::default());

        // The pictures do not fly with it meanwhile.
        p.hold(true, Side::Game);
        want();
        assert_eq!(fed(&mut p, true, Side::Game), (0, vec![]));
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
        assert_eq!(side(&app), Side::Studio, "no game");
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
