//! A controller over the window's pictures (docs/apps/studio/component-kit.md,
//! "A controller"): one way to fly for every one of them. It reads Dear
//! ImGui's gamepad keys, which whatever runs the kit fills while something
//! asks ([`want`]) and says whose the controller is ([`give`]); the native
//! build does in `src/pads.rs`.
//!
//! ```text
//! left stick     ahead, back and to the sides    bumpers   slower, faster
//! right stick    looks round                     A         what is picked
//! triggers       down and up
//! ```
//!
//! One picture has it at a time ([`fly`]): the one in the part of the
//! window with the keyboard, else the one that had it, else the first. None
//! has it while a menu or a dialog is open: the dialog may take it
//! ([`super::steer`]).
//!
//! Over a game that is played it goes to and fro between the picture and
//! the game ([`share`]): the card then always says which of the two has it,
//! and that Start hands it over.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{FocusedFlags, Key, PopupQueryFlags, Ui, sys};

use super::tokens::{self as t, size, space};
use super::touch::{fill, text};
use crate::theme;

/// Whose the controller is, as of the frame before.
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
    static SHARED: Cell<bool> = const { Cell::new(false) };
    static TURNS: RefCell<Turns> = RefCell::default();
}

/// Asks for the controller for the next frame, and says whose it is in this
/// one. A stick sends no window event: at rest it is looked at as often as
/// the window draws with nothing moving, and while one is over every frame
/// is drawn.
pub(crate) fn want() -> Has {
    WANTED.with(|w| w.set(true));
    HAS.with(Cell::get)
}

/// Whether anything asked since this was last called.
pub fn wanted() -> bool {
    WANTED.with(|w| w.replace(false))
}

/// Whose it is, for the frame about to be drawn.
pub fn give(has: Has) {
    HAS.with(|h| h.set(has));
}

/// Whose it is in this frame.
pub fn has() -> Has {
    HAS.with(Cell::get)
}

/// Whether it can be handed to the game, or back from it, in the frame about
/// to be drawn.
pub fn share(shared: bool) {
    SHARED.with(|s| s.set(shared));
}

/// How far a stick or a trigger is over before it counts.
const DEAD: f32 = 0.12;
/// Radians a second with the right stick full over.
const LOOK: f32 = 2.2;
/// A press of a bumper makes it this much faster.
const FASTER: f32 = 1.25;
/// The slowest and the fastest a picture is flown, of its usual speed.
const PACES: [f32; 2] = [0.1, 10.0];
/// How long the buttons are shown after they were last used, in seconds.
const SHOWN: f64 = 4.0;

/// How far a key of the controller is over, 0 to 1.
pub(super) fn over(key: Key) -> f32 {
    // SAFETY: reads the UI thread's own input state.
    let v = unsafe { (*sys::igGetKeyData_Key(key as sys::ImGuiKey)).AnalogValue };
    if v.is_finite() && v > DEAD { (v.min(1.0) - DEAD) / (1.0 - DEAD) } else { 0.0 }
}

/// How long the frame is that a stick moves something for: a long one is no
/// leap.
pub(super) fn seconds(ui: &Ui) -> f32 {
    ui.io().delta_time().clamp(0.0, 0.1)
}

/// What a controller asks of a picture this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Fly {
    /// To the right, up and ahead, each -1 to 1.
    pub go: [f32; 3],
    /// Turned right and down, in radians.
    pub look: [f32; 2],
    /// Steps faster; below none, slower.
    pub faster: i32,
    /// Go to what is picked.
    pub picked: bool,
    /// How long the frame is, times how fast pictures are flown now: what
    /// one with no speed of its own goes by.
    pub step: f32,
    /// The right stick to the right as it is held, -1 to 1: what a headset's
    /// stick would turn by.
    pub stick: f32,
}

impl Fly {
    /// A stick or a trigger is over.
    pub(crate) fn moves(&self) -> bool {
        self.go != [0.0; 3] || self.look != [0.0; 2]
    }

    /// The sticks and the triggers as they are.
    fn read(ui: &Ui, step: f32) -> Self {
        let axis = |more: Key, less: Key| over(more) - over(less);
        let go = [
            axis(Key::GamepadLStickRight, Key::GamepadLStickLeft),
            axis(Key::GamepadR2, Key::GamepadL2),
            axis(Key::GamepadLStickUp, Key::GamepadLStickDown),
        ];
        let look = [axis(Key::GamepadRStickRight, Key::GamepadRStickLeft), axis(Key::GamepadRStickDown, Key::GamepadRStickUp)];
        // Finer near the middle.
        let stick = look[0];
        let look = look.map(|v| v * v.abs() * LOOK * seconds(ui));
        let press = |key| i32::from(ui.is_key_pressed(key));
        let faster = press(Key::GamepadR1) - press(Key::GamepadL1);
        Self { go, look, faster, picked: ui.is_key_pressed_with_repeat(Key::GamepadFaceDown, false), step, stick }
    }
}

/// What the buttons do to a picture, for the card that says so.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Does {
    /// It goes to the sides, up and down as well as nearer.
    pub slides: bool,
    /// What A does, if anything.
    pub picked: Option<&'static str>,
}

/// Which picture has the controller.
#[derive(Default)]
struct Turns {
    frame: usize,
    /// The pictures drawn this frame, and whether each is in the part of the
    /// window with the keyboard.
    asked: Vec<(String, bool)>,
    has: Option<String>,
    pace: Option<f32>,
    /// When it was last used, by the window's clock.
    used: Option<f64>,
}

impl Turns {
    /// The picture `id` is drawn on `frame`: whether it has the controller,
    /// going by the frame before.
    fn turn(&mut self, frame: usize, id: &str, focused: bool) -> bool {
        if self.frame != frame {
            self.frame = frame;
            let asked = std::mem::take(&mut self.asked);
            let had = asked.iter().find(|(id, _)| self.has.as_ref() == Some(id));
            let next = asked.iter().find(|(_, focused)| *focused).or(had).or(asked.first());
            let next = next.map(|(id, _)| id.clone());
            if next != self.has {
                (self.has, self.used) = (next, None);
            }
        }
        self.asked.push((id.to_owned(), focused));
        self.has.as_deref() == Some(id)
    }
}

/// What the controller asks of the picture `id` between `min` and `max`.
/// Called once for each picture drawn. While it is in use its buttons are
/// shown in the picture's corner.
pub(crate) fn fly(ui: &Ui, id: &str, [min, max]: [[f32; 2]; 2], does: Does) -> Fly {
    if crate::ui::kit::touch::posed().is_some() {
        return Fly::default();
    }
    let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
    let mine = TURNS.with_borrow_mut(|turns| turns.turn(ui.frame_count(), id, focused));
    let has = want();
    let shared = SHARED.with(Cell::get);
    if ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) || !mine {
        return Fly::default();
    }
    if has != Has::Studio {
        if shared && has == Has::Game {
            card(ui, min, max, &[("Controller", "Plays the game"), (HANDS_OVER, "Flies the camera")]);
        }
        return Fly::default();
    }
    let mut fly = Fly::read(ui, 0.0);
    if fly.moves() {
        crate::perf::keep_drawing("controller");
    }
    let now = ui.time();
    let shown = TURNS.with_borrow_mut(|turns| {
        let pace = (turns.pace.unwrap_or(1.0) * FASTER.powi(fly.faster)).clamp(PACES[0], PACES[1]);
        turns.pace = Some(pace);
        fly.step = pace * seconds(ui);
        if fly.moves() || fly.faster != 0 || fly.picked {
            turns.used = Some(now);
        }
        turns.used.is_some_and(|at| now - at < SHOWN)
    });
    let rows: Vec<_> = [
        ("Controller", shared.then_some("Flies the camera")),
        ("Left stick", shown.then_some(if does.slides { "Moves" } else { "Nearer and further" })),
        ("Right stick", shown.then_some("Looks round")),
        ("Triggers", (shown && does.slides).then_some("Down and up")),
        ("Bumpers", shown.then_some("Slower and faster")),
        ("A or Cross", does.picked.filter(|_| shown)),
        (HANDS_OVER, shared.then_some("Plays the game")),
    ]
    .into_iter()
    .filter_map(|(name, does)| Some((name, does?)))
    .collect();
    if !rows.is_empty() {
        card(ui, min, max, &rows);
    }
    fly
}

/// Start, by the names controllers give it.
const HANDS_OVER: &str = "Menu or Options";

/// The buttons and what each does, on glass at the picture's bottom right,
/// over the line of facts there. A picture too small for them goes without.
fn card(ui: &Ui, min: [f32; 2], max: [f32; 2], rows: &[(&str, &str)]) {
    let wide = |words: &str| ui.calc_text_size(words)[0].ceil();
    let left = rows.iter().map(|(name, _)| wide(name)).fold(0.0, f32::max);
    let w = left + rows.iter().map(|(_, does)| wide(does)).fold(0.0, f32::max) + 3.0 * space::WORD;
    let h = rows.len() as f32 * size::ROW + 2.0 * space::ICON;
    let b = [max[0] - space::WORD, max[1] - 2.0 * space::WORD - size::TOOL];
    let a = [b[0] - w, b[1] - h];
    if a[0] < min[0] + space::WORD || a[1] < min[1] + size::TOOL + space::WORD {
        return;
    }
    let dl = theme::paint();
    fill(&dl, a, b, t::WINDOW);
    for (n, (name, does)) in rows.iter().enumerate() {
        let y = a[1] + space::ICON + n as f32 * size::ROW;
        text(ui, &dl, a[0] + space::WORD, y, size::ROW, left + 1.0, t::TEXT, name);
        text(ui, &dl, a[0] + 2.0 * space::WORD + left, y, size::ROW, w, t::LABEL, does);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_picture_has_the_controller_at_a_time() {
        let (mut turns, mut frame) = (Turns::default(), 0);
        // Drawn twice: the second goes by the first.
        let mut has = |pictures: &[(&str, bool)]| {
            for _ in 0..2 {
                frame += 1;
                for (id, focused) in pictures {
                    turns.turn(frame, id, *focused);
                }
            }
            turns.has.clone()
        };
        assert_eq!(has(&[("world", false), ("preview", false)]).as_deref(), Some("world"), "the first");
        assert_eq!(has(&[("world", false), ("preview", true)]).as_deref(), Some("preview"), "the one with the keyboard");
        assert_eq!(has(&[("world", false), ("preview", false)]).as_deref(), Some("preview"), "it keeps it");
        assert_eq!(has(&[("world", false)]).as_deref(), Some("world"), "until it is gone");
    }
}
