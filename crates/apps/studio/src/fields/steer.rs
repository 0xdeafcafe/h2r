//! The **Steer in 3D** button of a field that places something over a model
//! (`crate::app::steer`): a marker's place, the name of a unit's marker, a
//! point of a camera's track. It asks for the dialog
//! (`crate::ui::screens::tag::steer`), which the Tag screen draws.

use dear_imgui_rs::Ui;

use super::{Cx, RUN_GAP, Row};
use crate::app::steer;
use crate::ui::kit::popup_anchor::keep_last_item;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::steer_button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::kit::layout::{Area, Len, column};

/// The button's place at the right of a field, and the room it leaves.
#[derive(Clone, Copy)]
pub(super) struct Beside {
    /// What the field itself has of the width.
    pub width: f32,
    /// It has its words, not its icon alone.
    words: bool,
    button: Area,
}

/// The button beside a field that needs `least` of `width`.
fn beside(ui: &Ui, width: f32, least: f32) -> Beside {
    let long = steer_button("steer", None).natural(ui);
    let words = width >= least + long + RUN_GAP;
    let row = Area::here(ui, [width, size::field()]);
    let cells = row.columns(&[Len::REST, Len::Is(if words { long } else { size::field() })], RUN_GAP);
    Beside { width: cells[0].width().max(1.0), words, button: cells[1] }
}

impl Cx<'_, '_> {
    pub(super) fn steers(&self, r: &Row) -> bool {
        self.form && self.doc.tag(self.tag).is_some_and(|t| steer::steers(t.group, &r.path))
    }

    /// Room for the button beside `r`'s field, when it has one.
    pub(super) fn steer_room(&self, r: &Row, width: f32, least: f32) -> Option<Beside> {
        self.steers(r).then(|| beside(self.ui, width, least))
    }

    /// The button occupies its own cell. Keep the field as the last item
    /// so its popup and keyboard cursor still belong to the value.
    pub(super) fn steer_beside(&mut self, r: &Row, room: Beside) {
        let ui = self.ui;
        let pressed = keep_last_item(|| column(ui, |_| {
            room.button.draw(ui, |cell| {
                if room.words {
                    steer_button("steer", r.read_only).show(ui)
                } else {
                    Tool::new("steer", Icon::Steer, "Steer in 3D", "Places it and turns it over the model").side(cell.width()).off(r.read_only).show(ui)
                }
            }).unwrap_or_default()
        }));
        let last = self.st.cursor.last_part();
        self.part(r, last, room.button.corners().0, room.button.width());
        if pressed || (r.read_only.is_none() && last > 0 && self.part_pressed(r) == Some(last)) {
            self.ask_steer(r);
        }
    }

    pub(super) fn ask_steer(&mut self, r: &Row) {
        self.st.steer = Some((self.tag, r.path.clone()));
    }
}
