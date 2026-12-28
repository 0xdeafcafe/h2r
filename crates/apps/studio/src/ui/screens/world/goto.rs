//! The place in the status bar, and the box it opens to type one to go to
//! (docs/apps/studio/design/shell.md, "Status bar").

use dear_imgui_rs::Ui;

use crate::app::{Action, App};
use crate::ui::kit::popup_anchor;
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{self, Boxed};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Cell, Cx};

pub(super) const ID: &str = "world-at";
const LIST: &str = "##world-go";
const FIELD: f32 = size::SCREEN_STRIP[1] - space::ICON;

/// The three numbers of a place, however they are set apart: `1 2 3`,
/// `1.5, -2, 3`, or the status bar's own `X 1.50   Y -2.00   Z 3.00`.
fn place(words: &str) -> Option<[f32; 3]> {
    let part = |c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+');
    let mut found = words.split(|c| !part(c)).filter(|w| !w.is_empty()).map(|w| w.parse::<f32>().ok().filter(|v| v.is_finite()));
    let at = [found.next()??, found.next()??, found.next()??];
    found.next().is_none().then_some(at)
}

/// Where what is selected is, else where the pointer meets the level, else
/// where the view looks.
fn here(app: &App) -> ([f32; 3], &'static str) {
    if let Some(at) = app.session.selected_transform() {
        return (at.position, "Where what is selected is, in world units. Press to type a place to go to");
    }
    match app.tool_options.pointer {
        Some(at) => (at, "Where the pointer meets the level, in world units. Press to type a place to go to"),
        None => (app.session.camera().target, "Where the view looks, in world units. Press to type a place to go to"),
    }
}

/// The status bar's cell, with a level open.
pub(super) fn cell(app: &App) -> Option<Cell> {
    let ([x, y, z], does) = app.session.is_open().then(|| here(app))?;
    Some(Cell { id: ID, words: format!("X {x:.2}   Y {y:.2}   Z {z:.2}"), does, acts: true })
}

/// The box while it is open.
#[derive(Default)]
pub(super) struct Go {
    asked: bool,
    typed: String,
}

impl Go {
    /// The cell was pressed: the box opens on what it said.
    pub(super) fn ask(&mut self, app: &App) {
        let [x, y, z] = here(app).0;
        self.typed = format!("{x:.2}, {y:.2}, {z:.2}");
        self.asked = true;
    }

    /// The box, over the status bar at the window's right as the game's menu
    /// is.
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if std::mem::take(&mut self.asked) {
            menu::open_here(ui, LIST);
        }
        if !ui.is_popup_open(LIST) {
            return;
        }
        let [w, h] = ui.io().display_size();
        popup_anchor::next_over_right([w - space::ICON, h - size::STATUS - size::TAB_LINE]);
        let Some(_list) = menu::here(ui, LIST) else { return };
        if let Some(at) = self.body(ui) {
            cx.app.go_to_place(at);
            ui.close_current_popup();
        }
        menu::rule(ui);
        let none = cx.app.session.selected_transform().is_none().then_some("Nothing is selected");
        if MenuRow::new("go-selected", "Go to what is selected").does("Frames what is selected").off(none).show(ui) {
            cx.actions.push(Action::FocusSelected);
        }
        let wrong = place(&self.typed).is_none().then_some(WANTS);
        if MenuRow::new("go-copy", "Copy this place").does("Copies the three numbers").off(wrong).show(ui) {
            cx.app.interact.hand_over(self.typed.trim().to_owned());
        }
    }

    /// The field and its button. The place to go to, once there is one.
    fn body(&mut self, ui: &Ui) -> Option<[f32; 3]> {
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Go to a place", "X, Y and Z in world units. Return goes there");
        crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
            let entered = row.item(FIELD, |ui| Boxed { tip, width: FIELD, ..Boxed::default() }.show(ui, |w| field::typed(ui, "##world-go-place", &mut self.typed, "X, Y, Z", w)));
            let at = place(&self.typed);
            let pressed = row.show(Button::new("world-go", "Go", "Moves the view there").off(at.is_none().then_some(WANTS)));
            at.filter(|_| entered || pressed)
        })
    }
}

const WANTS: &str = "Type three numbers: X, Y and Z";

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn a_place_is_three_numbers_however_they_are_set_apart() {
        for words in ["1.5 -2 3", "1.5,-2,3", " [1.5, -2.0, 3.0] ", "X 1.50   Y -2.00   Z 3.00"] {
            assert_eq!(place(words), Some([1.5, -2.0, 3.0]), "{words}");
        }
        for words in ["", "1 2", "1 2 3 4", "x y z", "1 2 -", "1.2.3 4 5"] {
            assert_eq!(place(words), None, "{words}");
        }
    }
}
