//! The gate: the chord, gestures and swallowing, over the same fake game.

use std::time::Duration;

use input::GatedPad;
use input::host::{HostButton, HostPad, HostPadId, HostPadState, Touchpad};

use super::*;
use crate::gate::CHORD;

const MS: Duration = Duration::from_millis(1);

fn ds(buttons: &[HostButton], touch: Touchpad) -> GatedPad {
    let mut state = HostPadState {
        prefiltered: true,
        // Pushed, but short of the menu's STICK_PUSH: the game's to read
        // while closed, and no menu move while open.
        left_stick: (0.0, 0.4),
        right_trigger: 1.0,
        touchpad: Some(touch),
        ..Default::default()
    };
    for b in buttons {
        state.buttons.set(*b, true);
    }
    GatedPad {
        key: (1, HostPadId(7)),
        port: input::PortIndex::new(0),
        pad: HostPad {
            id: HostPadId(7),
            name: "DualSense Wireless Controller".into(),
            state,
            physical: true,
            supports_rumble: true,
        },
    }
}

fn finger(x: f32, y: f32) -> Touchpad {
    Touchpad {
        primary: Some((x, y)),
        ..Default::default()
    }
}

struct Rig {
    s: Shared,
    fake: Fake,
    gate: Gate,
    t: Duration,
}

impl Rig {
    fn new() -> Self {
        let (s, fake) = menu();
        let gate = s.gate();
        Rig {
            s,
            fake,
            gate,
            t: Duration::ZERO,
        }
    }
    /// One sync: what the game gets.
    fn sync(&mut self, buttons: &[HostButton], touch: Touchpad) -> HostPadState {
        self.t += T;
        let mut pads = [ds(buttons, touch)];
        self.gate.filter_at(&mut pads, self.t);
        pads[0].pad.state
    }
    fn idle(&mut self) -> HostPadState {
        self.sync(&[], Touchpad::default())
    }
}

fn click() -> Touchpad {
    Touchpad {
        click: true,
        ..finger(0.0, 0.1)
    }
}

#[test]
fn touchpad_click_and_options_open_it_and_the_game_sees_nothing() {
    let mut r = Rig::new();
    let st = r.sync(&[HostButton::South], Touchpad::default());
    assert!(
        st.buttons.contains(HostButton::South),
        "closed: the game gets A"
    );
    assert_eq!(st.right_trigger, 1.0);
    // Click first, then Options: opens; the game sees a neutral pad.
    r.sync(&[HostButton::South], click());
    let st = r.sync(&[HostButton::South, HostButton::Start], click());
    assert!(r.s.is_open());
    assert_eq!(st.buttons, Default::default());
    assert_eq!((st.left_stick, st.right_trigger), ((0.0, 0.0), 0.0));
    assert!(st.prefiltered && st.touchpad.is_some());
    // Held through: still nothing, and the click of the chord does not select.
    r.sync(&[HostButton::South, HostButton::Start], click());
    assert_eq!(r.s.lock().menu.cursor(), 0);
    assert_eq!(r.s.lock().menu.current().map(|x| x.id.clone()), None);
}

#[test]
fn options_first_waits_for_the_click_then_reaches_the_game_alone() {
    let mut r = Rig::new();
    // Options, then the click a sync later: opens, and the game never saw Start.
    let st = r.sync(&[HostButton::Start], finger(0.0, 0.0));
    assert!(!st.buttons.contains(HostButton::Start), "held back");
    let st = r.sync(&[HostButton::Start], click());
    assert!(r.s.is_open());
    assert!(!st.buttons.contains(HostButton::Start));
    // Close with the chord again; Options stays hidden until let go.
    r.sync(&[], Touchpad::default());
    r.sync(&[HostButton::Start], click());
    assert!(!r.s.is_open());
    let st = r.sync(&[HostButton::Start], Touchpad::default());
    assert!(
        !st.buttons.contains(HostButton::Start),
        "latched after closing"
    );
    r.idle();
    // Options alone, held: the game gets it once the chord window passes.
    let mut seen = Vec::new();
    for _ in 0..10 {
        seen.push(
            r.sync(&[HostButton::Start], Touchpad::default())
                .buttons
                .contains(HostButton::Start),
        );
    }
    let first = seen
        .iter()
        .position(|s| *s)
        .expect("Start reached the game");
    assert!(
        first as u32 * 16 >= CHORD.as_millis() as u32 - 16,
        "{seen:?}"
    );
    assert!(seen[first..].iter().all(|s| *s));
    r.idle();
    // A quick tap inside the window still reaches it, one sync late.
    assert!(
        !r.sync(&[HostButton::Start], Touchpad::default())
            .buttons
            .contains(HostButton::Start)
    );
    assert!(r.idle().buttons.contains(HostButton::Start), "replayed");
    assert!(!r.idle().buttons.contains(HostButton::Start));
    let _ = MS;
}

#[test]
fn swipes_move_and_change_a_click_selects_two_fingers_go_back() {
    let mut r = Rig::new();
    r.sync(&[], click());
    r.sync(&[HostButton::Start], click());
    r.idle();
    assert!(r.s.is_open());
    // Swipe down four rows, past Cheats, Player, World and Game, to Time
    // (one long drag, then two short ones), click into it.
    for y in [0.6, 0.0, -0.6] {
        r.sync(&[], finger(0.0, y));
    }
    r.idle();
    for _ in 0..2 {
        for y in [0.5, -0.1] {
            r.sync(&[], finger(0.0, y));
        }
        r.idle();
    }
    assert_eq!(r.s.lock().menu.cursor(), 4);
    r.sync(&[], finger(0.0, 0.0));
    r.sync(&[], click());
    r.idle();
    assert_eq!(
        r.s.lock().menu.current().map(|x| x.id.clone()),
        Some("time".into())
    );
    r.s.lines();
    // Swipe right on Game speed: cheat.set.
    for x in [-0.5, 0.1] {
        r.sync(&[], finger(x, 0.0));
    }
    r.idle();
    r.s.lines();
    assert_eq!(r.fake.game(|g| g.speed), 2.0);
    // Two fingers: back to the first page; again: closed.
    let two = Touchpad {
        primary: Some((0.0, 0.0)),
        secondary: Some((0.5, 0.5)),
        click: false,
    };
    r.sync(&[], finger(0.0, 0.0));
    r.sync(&[], two);
    r.idle();
    assert_eq!(r.s.lock().menu.current().map(|x| x.id.clone()), None);
    r.sync(&[], finger(0.0, 0.0));
    let st = r.sync(&[], two);
    assert!(!r.s.is_open());
    assert_eq!(
        st.right_trigger, 0.0,
        "the trigger held across the close stays hidden"
    );
    assert_eq!(r.idle().right_trigger, 0.0, "until it is let go");
    let mut pads = [ds(&[], Touchpad::default())];
    pads[0].pad.state.right_trigger = 0.0;
    r.gate.filter_at(&mut pads, r.t + T);
    let st = r.sync(&[], Touchpad::default());
    assert_eq!(st.right_trigger, 1.0, "pulled again: the game has it");
}

#[test]
fn the_d_pad_and_face_buttons_work_and_circle_never_reaches_the_game() {
    let mut r = Rig::new();
    r.s.key(Key::Toggle);
    // Down three rows, past Cheats, Player and World, to Game.
    for b in [HostButton::DpadDown, HostButton::DpadDown, HostButton::DpadDown] {
        let st = r.sync(&[b], Touchpad::default());
        assert_eq!(st.buttons, Default::default());
        r.idle();
    }
    assert_eq!(r.s.lock().menu.cursor(), 3);
    r.sync(&[HostButton::South], Touchpad::default());
    r.idle();
    assert_eq!(
        r.s.lock().menu.current().map(|x| x.id.clone()),
        Some("game".into())
    );
    r.sync(&[HostButton::East], Touchpad::default());
    r.idle();
    // Circle at the first page closes; held on, it never melees.
    let st = r.sync(&[HostButton::East], Touchpad::default());
    assert!(!r.s.is_open());
    assert!(!st.buttons.contains(HostButton::East));
    let st = r.sync(&[HostButton::East, HostButton::South], Touchpad::default());
    assert!(
        !st.buttons.contains(HostButton::East),
        "still held: still hidden"
    );
    assert!(
        st.buttons.contains(HostButton::South),
        "pressed after closing: the game's"
    );
    r.idle();
    assert!(
        r.sync(&[HostButton::East], Touchpad::default())
            .buttons
            .contains(HostButton::East)
    );
}

#[test]
fn a_pad_without_a_touchpad_gets_start_at_once_and_is_swallowed_too() {
    let mut r = Rig::new();
    let mut pads = [ds(&[HostButton::Start], Touchpad::default())];
    pads[0].pad.state.touchpad = None;
    r.gate.filter_at(&mut pads, T);
    assert!(
        pads[0].pad.state.buttons.contains(HostButton::Start),
        "no chord to wait for"
    );
    r.s.key(Key::Toggle);
    let mut pads = [ds(&[HostButton::West], Touchpad::default())];
    pads[0].pad.state.touchpad = None;
    pads[0].pad.state.analog_buttons = Some([0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    r.gate.filter_at(&mut pads, 2 * T);
    assert_eq!(pads[0].pad.state.buttons, Default::default());
    assert_eq!(pads[0].pad.state.analog_buttons, None);
}

#[test]
fn keys_drive_it_and_closed_keys_pass() {
    let (s, _) = menu();
    assert!(!s.key(Key::Nav(Nav::Down)), "closed: the game's key");
    assert!(s.key(Key::Toggle));
    assert!(s.key(Key::Nav(Nav::Down)));
    assert_eq!(s.lock().menu.cursor(), 1);
    assert!(s.needs_redraw());
    s.lines();
    assert!(!s.needs_redraw());
}

#[test]
fn writes_are_only_what_the_user_asked() {
    let (s, fake) = menu();
    for id in [
        "cheats", "player", "world", "game", "time", "view", "perf", "settings", "dev",
    ] {
        enter(&s, id);
    }
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
}

#[test]
fn a_touchpad_click_alone_opens_it_without_selecting() {
    let mut r = Rig::new();
    let st = r.sync(&[], click());
    assert!(r.s.is_open(), "the click alone opens the menu");
    assert_eq!(st.buttons, Default::default());
    // Held: no select, no close.
    r.sync(&[], click());
    r.sync(&[HostButton::Start], click());
    assert!(r.s.is_open(), "Options with the opening click does not close it");
    assert_eq!(r.s.lock().menu.current().map(|x| x.id.clone()), None);
    // Let go, then a new click selects the row under the cursor.
    r.idle();
    r.sync(&[], click());
    r.idle();
    assert!(r.s.is_open());
    assert!(r.s.lock().menu.current().is_some(), "a later click selects");
}

#[test]
fn the_gate_reports_each_pad_and_the_chord_wait() {
    let mut r = Rig::new();
    assert_eq!(r.s.gate_report(), (false, Default::default()));
    r.sync(&[HostButton::Start], finger(0.0, 0.1));
    let (open, g) = r.s.gate_report();
    assert!(!open);
    assert_eq!(g.syncs, 1);
    assert_eq!(g.pads.len(), 1);
    let p = g.pads[0];
    assert_eq!(p.key, (1, 7));
    assert!(p.touchpad && !p.click && !p.chord);
    assert!(p.chord_pending, "Start waits for the click");
    r.sync(&[HostButton::Start], click());
    let (open, g) = r.s.gate_report();
    assert!(open);
    assert!(g.pads[0].click && g.pads[0].chord && g.pads[0].opened_by_press);
    assert!(!g.pads[0].chord_pending);
    // A pad without a touchpad says so.
    let mut pads = [ds(&[], Touchpad::default())];
    pads[0].pad.state.touchpad = None;
    r.gate.filter_at(&mut pads, r.t + T);
    assert!(!r.s.gate_report().1.pads[0].touchpad);
}

/// The whole path `h2 play` builds: a DualShock 4 behind the keyboard
/// fallback (it is player one, merged with the keyboard), the input
/// manager, and the menu's gate. The merge used to drop the touchpad, so
/// the click never reached the gate.
#[test]
fn a_touchpad_click_on_player_ones_pad_opens_it_through_the_input_manager() {
    use input::backend::fallback::KeyboardFallback;
    use input::backend::keyboard::KeyboardMouse;
    use input::bindings::Bindings;
    use input::{HostBackend, InputManager};
    use std::sync::{Arc, Mutex};

    struct Ds4(Arc<Mutex<Touchpad>>);
    impl HostBackend for Ds4 {
        fn name(&self) -> &str {
            "game-controller"
        }
        fn poll(&mut self) -> Vec<HostPad> {
            vec![HostPad {
                id: HostPadId(1),
                name: "DUALSHOCK 4 Wireless Controller".into(),
                state: HostPadState {
                    prefiltered: true,
                    touchpad: Some(*self.0.lock().unwrap()),
                    ..Default::default()
                },
                physical: true,
                supports_rumble: true,
            }]
        }
    }
    let touch = Arc::new(Mutex::new(Touchpad::default()));
    let (s, _fake) = menu();
    let mut m = InputManager::new(Default::default()).unwrap();
    m.add_backend(Box::new(KeyboardFallback::new(
        KeyboardMouse::new(Bindings::default()),
        Some(Box::new(Ds4(Arc::clone(&touch)))),
        Default::default(),
    )));
    m.set_gate(Box::new(s.gate()));
    m.sync();
    assert!(!s.is_open());
    *touch.lock().unwrap() = click();
    m.sync();
    assert!(s.is_open(), "the click on player one's pad opened the menu");
    let r = m.host_report().get();
    assert_eq!(r.pads[0].backend, "keyboard-fallback");
    assert_eq!(r.pads[0].port, Some(0));
    assert!(r.pads[0].state.touchpad.is_some_and(|t| t.click));
    let (_, g) = s.gate_report();
    assert!(g.pads[0].touchpad && g.pads[0].click);
}

/// One sync of a pad with no touchpad (an Xbox or generic pad).
fn plain(r: &mut Rig, buttons: &[HostButton]) -> HostPadState {
    r.t += T;
    let mut pads = [ds(buttons, Touchpad::default())];
    pads[0].pad.state.touchpad = None;
    r.gate.filter_at(&mut pads, r.t);
    pads[0].pad.state
}

fn moves(r: &Rig) -> usize {
    r.s.lock()
        .menu
        .log()
        .iter()
        .filter(|a| matches!(a, Action::Move(_)))
        .count()
}

#[test]
fn back_and_d_pad_down_held_open_it_on_any_pad() {
    let both = [HostButton::Back, HostButton::DpadDown];
    let mut r = Rig::new();
    // Not yet: the game still has the pair while it is only held.
    for _ in 0..20 {
        let st = plain(&mut r, &both);
        assert!(st.buttons.contains(HostButton::Back));
    }
    assert!(!r.s.is_open());
    // Let go early: nothing opened, and the hold starts over.
    plain(&mut r, &[]);
    for _ in 0..20 {
        plain(&mut r, &both);
    }
    assert!(!r.s.is_open());
    plain(&mut r, &[]);
    // Held past HOLD: it opens, and the game sees a neutral pad.
    let mut st = plain(&mut r, &both);
    for _ in 0..40 {
        st = plain(&mut r, &both);
    }
    assert!(r.s.is_open());
    assert_eq!(st.buttons, Default::default());
    assert_eq!(r.s.lock().menu.device(), Device::Pad);
    // The D-pad down that opened it does not move the cursor, held or not.
    assert_eq!(r.s.lock().menu.cursor(), 0);
    plain(&mut r, &[HostButton::DpadDown]);
    assert_eq!(r.s.lock().menu.cursor(), 0, "still the same hold");
    plain(&mut r, &[]);
    plain(&mut r, &[HostButton::DpadDown]);
    assert_eq!(r.s.lock().menu.cursor(), 1, "a new press moves");
}

#[test]
fn a_held_d_pad_repeats_after_a_delay() {
    let mut r = Rig::new();
    r.s.key(Key::Toggle);
    r.s.lock().menu.take_log();
    // 19 syncs is ~300 ms: the press moved once and nothing repeated.
    for _ in 0..19 {
        plain(&mut r, &[HostButton::DpadDown]);
    }
    assert_eq!(moves(&r), 1);
    // To ~1 s: a repeat every ~80 ms after the 350 ms delay.
    for _ in 0..44 {
        plain(&mut r, &[HostButton::DpadDown]);
    }
    let n = moves(&r);
    assert!((8..=12).contains(&n), "{n} moves in a second");
    // Let go: it stops; a different direction starts again at once.
    plain(&mut r, &[]);
    let before = moves(&r);
    for _ in 0..10 {
        plain(&mut r, &[]);
    }
    assert_eq!(moves(&r), before);
    plain(&mut r, &[HostButton::DpadUp]);
    assert_eq!(moves(&r), before + 1);
}

#[test]
fn bumpers_page_and_y_stars_on_any_pad() {
    let mut r = Rig::new();
    r.s.key(Key::Toggle);
    let last = r.s.lock().menu.rows().len() - 1;
    plain(&mut r, &[HostButton::RightBumper]);
    assert_eq!(
        r.s.lock().menu.cursor(),
        last.min(crate::model::PAGE),
        "a page down"
    );
    plain(&mut r, &[]);
    plain(&mut r, &[HostButton::LeftBumper]);
    assert_eq!(r.s.lock().menu.cursor(), 0);
    plain(&mut r, &[]);
    plain(&mut r, &[HostButton::North]);
    assert!(r.s.lock().menu.rows()[0].heading, "Favourites is pinned");
    let starred = r.s.lock().menu.toast().is_some_and(|t| t.text.ends_with("starred"));
    assert!(starred);
    assert_eq!(r.s.lock().menu.device(), Device::Pad);
}

#[test]
fn the_footer_follows_a_swipe_then_a_button() {
    let mut r = Rig::new();
    r.sync(&[], click());
    r.idle();
    assert_eq!(r.s.lock().menu.device(), Device::Touchpad);
    plain(&mut r, &[HostButton::DpadDown]);
    assert_eq!(r.s.lock().menu.device(), Device::Pad);
}

#[test]
fn back_goes_back_and_start_closes_on_a_plain_pad() {
    let mut r = Rig::new();
    r.s.key(Key::Toggle);
    plain(&mut r, &[HostButton::South]);
    plain(&mut r, &[]);
    assert_eq!(r.s.lock().menu.current().map(|x| x.id.clone()), Some("cheats".into()));
    // Back (View, the Xbox 360's back arrow) goes back a level.
    let st = plain(&mut r, &[HostButton::Back]);
    assert_eq!(st.buttons, Default::default());
    assert_eq!(r.s.lock().menu.current().map(|x| x.id.clone()), None);
    assert!(r.s.is_open());
    plain(&mut r, &[]);
    // Start closes it, and stays hidden from the game until let go: no pause.
    let st = plain(&mut r, &[HostButton::Start]);
    assert!(!r.s.is_open());
    assert!(!st.buttons.contains(HostButton::Start));
    assert!(!plain(&mut r, &[HostButton::Start]).buttons.contains(HostButton::Start));
    plain(&mut r, &[]);
    assert!(
        plain(&mut r, &[HostButton::Start]).buttons.contains(HostButton::Start),
        "closed: the game's"
    );
}

#[test]
fn start_alone_never_closes_it_on_a_touchpad_pad() {
    let mut r = Rig::new();
    r.s.key(Key::Toggle);
    r.sync(&[HostButton::Start], Touchpad::default());
    r.idle();
    assert!(r.s.is_open(), "Options is half of the touchpad pad's chord");
}

#[test]
fn the_left_stick_moves_and_changes_as_the_d_pad_does() {
    fn stick(r: &mut Rig, x: f32, y: f32) {
        r.t += T;
        let mut pads = [ds(&[], Touchpad::default())];
        pads[0].pad.state.touchpad = None;
        pads[0].pad.state.left_stick = (x, y);
        r.gate.filter_at(&mut pads, r.t);
    }
    let mut r = Rig::new();
    r.s.key(Key::Toggle);
    r.s.lock().menu.take_log();
    // Down (y negative), held a sync, let go, then down again: two rows.
    stick(&mut r, 0.1, -0.9);
    stick(&mut r, 0.1, -0.9);
    stick(&mut r, 0.0, 0.0);
    stick(&mut r, -0.2, -0.7);
    assert_eq!(r.s.lock().menu.cursor(), 2);
    assert_eq!(moves(&r), 2);
    // Under STICK_PUSH it is at rest; up moves back.
    stick(&mut r, 0.0, 0.0);
    stick(&mut r, 0.3, 0.3);
    assert_eq!(r.s.lock().menu.cursor(), 2);
    stick(&mut r, 0.0, 0.8);
    assert_eq!(r.s.lock().menu.cursor(), 1);
    // Held, it repeats like the D-pad: about a second gives several moves.
    stick(&mut r, 0.0, 0.0);
    r.s.lock().menu.take_log();
    for _ in 0..63 {
        stick(&mut r, 0.0, -1.0);
    }
    let n = moves(&r);
    assert!((8..=12).contains(&n), "{n} moves in a second");
    assert_eq!(r.s.lock().menu.device(), Device::Pad);
}

/// On an Xbox pad (no touchpad) A did nothing in the menu. Player one is
/// the pad merged with the keyboard through the guest's pad
/// (`KeyboardFallback`), whose face buttons are pressures: the merge
/// carries them as bits too (`HostPadState::from_gamepad`), so A selects,
/// B and Back go back, and the bumpers page.
#[test]
fn a_and_b_on_player_ones_xbox_pad_drive_it_through_the_input_manager() {
    use input::backend::fallback::KeyboardFallback;
    use input::backend::keyboard::KeyboardMouse;
    use input::bindings::Bindings;
    use input::host::HostButtons;
    use input::{HostBackend, InputManager};
    use std::sync::{Arc, Mutex};

    struct Xbox(Arc<Mutex<HostButtons>>);
    impl HostBackend for Xbox {
        fn name(&self) -> &str {
            "game-controller"
        }
        fn poll(&mut self) -> Vec<HostPad> {
            vec![HostPad {
                id: HostPadId(1),
                name: "Xbox Wireless Controller".into(),
                state: HostPadState {
                    prefiltered: true,
                    buttons: *self.0.lock().unwrap(),
                    ..Default::default()
                },
                physical: true,
                supports_rumble: true,
            }]
        }
    }
    let held = Arc::new(Mutex::new(HostButtons::default()));
    let press = |m: &mut InputManager, b: &[HostButton]| {
        let mut set = HostButtons::default();
        for x in b {
            set.set(*x, true);
        }
        *held.lock().unwrap() = set;
        m.sync();
    };
    let (s, _fake) = menu();
    let mut m = InputManager::new(Default::default()).unwrap();
    m.add_backend(Box::new(KeyboardFallback::new(
        KeyboardMouse::new(Bindings::default()),
        Some(Box::new(Xbox(Arc::clone(&held)))),
        Default::default(),
    )));
    m.set_gate(Box::new(s.gate()));
    s.key(Key::Toggle);
    press(&mut m, &[HostButton::South]);
    press(&mut m, &[]);
    assert_eq!(
        s.lock().menu.current().map(|x| x.id.clone()),
        Some("cheats".into()),
        "A on player one's pad selects"
    );
    press(&mut m, &[HostButton::East]);
    press(&mut m, &[]);
    assert_eq!(s.lock().menu.current().map(|x| x.id.clone()), None, "B goes back");
    press(&mut m, &[HostButton::RightBumper]);
    press(&mut m, &[]);
    assert!(s.lock().menu.cursor() > 0, "RB pages");
    press(&mut m, &[HostButton::Back]);
    assert!(!s.is_open(), "Back at the first page closes it");
}
