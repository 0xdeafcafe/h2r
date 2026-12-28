//! Going through the menus with the keys or a controller, in the picture
//! (docs/apps/studio/design/hud-ui.md, "Play"): what a press did, and what
//! may happen next where that is not one thing.

use dear_imgui_rs::{Key, Ui};

use crate::app::Action;
use crate::app::menus::MenusAction;
use crate::app::menus::places::name_of;
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, pad};
use crate::ui::shell::Cx;

/// The keys and the pad's, and what each presses.
const KEYS: [(Key, Input); 9] = [
    (Key::UpArrow, Input::Up),
    (Key::DownArrow, Input::Down),
    (Key::LeftArrow, Input::Left),
    (Key::RightArrow, Input::Right),
    (Key::Enter, Input::A),
    (Key::Backspace, Input::B),
    (Key::X, Input::X),
    (Key::Y, Input::Y),
    (Key::S, Input::Start),
];
const PAD: [(Key, Input); 14] = [
    (Key::GamepadDpadUp, Input::Up),
    (Key::GamepadDpadDown, Input::Down),
    (Key::GamepadDpadLeft, Input::Left),
    (Key::GamepadDpadRight, Input::Right),
    (Key::GamepadLStickUp, Input::Up),
    (Key::GamepadLStickDown, Input::Down),
    (Key::GamepadLStickLeft, Input::Left),
    (Key::GamepadLStickRight, Input::Right),
    (Key::GamepadFaceDown, Input::A),
    (Key::GamepadFaceRight, Input::B),
    (Key::GamepadFaceLeft, Input::X),
    (Key::GamepadFaceUp, Input::Y),
    (Key::GamepadStart, Input::Start),
    (Key::GamepadBack, Input::Back),
];

/// The button on the preview bar that starts it.
pub(super) fn button(cx: &mut Cx<'_, '_>, front: Option<&Front>) {
    let on = cx.app.menus.walk.on;
    let off = (!on && !front.is_some_and(Front::is_menu)).then_some("Pick a menu first: a HUD has no presses");
    let does = "Goes through the menus in the picture as a player does, with the keys or a controller. No game runs";
    if Tool::new("menus-walk", Icon::Controller, "Play the menu", does).key(Bound::Own("P")).switch(on).off(off).show(cx.ui) {
        cx.actions.push(Action::Menus(MenusAction::Play(!on)));
    }
}

/// The presses of this frame. The keys are the walk's while the page has
/// them, and the controller's wherever they are.
pub(super) fn presses(cx: &mut Cx<'_, '_>, free: bool) {
    if !cx.app.menus.walk.on {
        return;
    }
    let ui = cx.ui;
    let hit = |key: Key, input: Input| ui.is_key_pressed_with_repeat(key, matches!(input, Input::Up | Input::Down | Input::Left | Input::Right));
    let mut press = None;
    if free {
        press = KEYS.into_iter().find(|(key, input)| hit(*key, *input)).map(|(_, input)| input);
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            cx.actions.push(Action::Menus(MenusAction::Play(false)));
            return;
        }
    }
    if pad::want() == pad::Has::Studio {
        press = press.or_else(|| PAD.into_iter().find(|(key, input)| hit(*key, *input)).map(|(_, input)| input));
    }
    cx.actions.extend(press.map(|input| Action::Menus(MenusAction::Press(input))));
}

/// The bar under the picture: what happened, and the ways on.
pub(super) fn foot(ui: &Ui, cx: &mut Cx<'_, '_>, width: f32) {
    let walk = &cx.app.menus.walk;
    let mut act = None;
    bar::pane_bar(ui, "menus-walk-bar", width, size::TOOL, |end, _| match end {
        bar::End::Left => {
            if Tool::new("menus-walk-back", Icon::Back, "Back", "Presses B").key(Bound::Own("Backspace")).show(ui) {
                act = Some(MenusAction::Press(Input::B));
            }
            bar::next(ui);
            if Tool::new("menus-walk-go", Icon::Forward, "Press", "Presses A on what is lit").key(Bound::Own("Return")).show(ui) {
                act = Some(MenusAction::Press(Input::A));
            }
            bar::gap(ui);
            bar::said(ui, if walk.said.is_empty() { "Arrows move, Return presses, Backspace goes back" } else { &walk.said });
            for (n, (words, front)) in walk.ask.iter().enumerate() {
                bar::gap(ui);
                let does = format!("Goes on to {}", name_of(front));
                if bar::centred(ui, size::BUTTON, || Button::new(&format!("menus-walk-way-{n}"), words, &does).show(ui)) {
                    act = Some(MenusAction::Take(front.clone()));
                }
            }
        }
        bar::End::Right => {
            if Tool::new("menus-walk-end", Icon::Close, "Stop", "Leaves the menus where they are").key(Bound::Own("Escape")).show(ui) {
                act = Some(MenusAction::Play(false));
            }
        }
    });
    cx.actions.extend(act.map(Action::Menus));
}
