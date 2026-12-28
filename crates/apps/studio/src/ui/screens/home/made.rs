//! The maps the visitor made in the browser (`app::made_maps`), under the
//! disc's on Home: to open one, make another or delete one.

use dear_imgui_rs::{Key, MouseButton, Ui};

use crate::app::App;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Column, Len, Pad, across};
use crate::ui::kit::row;
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::buttons;
use crate::web::made;
use crate::web::start::Ask;

/// Why none can be made with no disc open.
pub(super) const NO_DISC: &str = "Open your Halo 2 disc first: a map is built out of it";

/// A pair of actions in a section bar, or wrapped just below it when space is short.
pub(super) fn section_actions(ui: &Ui, col: &mut Column<'_>, title: &str, height: f32, actions: &[Button<'_>; 2]) -> Option<usize> {
    let widths = actions.each_ref().map(|action| action.natural(ui));
    let wide = widths.iter().sum::<f32>() + space::WORD;
    if start::title_width(ui, title) + wide + 3.0 * INSET > col.width() {
        col.put(|w| start::section_note(ui, title, "", w));
        return col.inset(Pad::sides(INSET, space::ICON), |inner| buttons(ui, inner, actions));
    }

    col.put(|w| {
        start::section(ui, title, w, [wide, height], || {
            let mut pressed = None;
            across(ui, [wide, height], &widths.map(Len::Is), space::WORD, |n, cell| {
                if actions[n].width(cell.width()).show(ui) {
                    pressed = Some(n);
                }
            });
            pressed
        })
    })
}

#[derive(Default)]
pub(super) struct MadeHere {
    /// The map picked, by its package.
    picked: Option<String>,
    /// It is asked whether that one is to be deleted.
    sure: bool,
}

impl MadeHere {
    /// Nothing while there is none.
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, col: &mut Column<'_>, focused: bool) {
        let all = app.made_maps.list();
        if all.is_empty() {
            return;
        }
        let picked = all.iter().find(|m| Some(&m.name) == self.picked.as_ref());
        self.sure &= picked.is_some();
        let busy = super::busy(app).or(app.start.disc.is_none().then_some(NO_DISC));
        let pressed = self.actions(ui, col, picked, busy);
        let (to, mut go) = self.list(ui, col, all, app.opened_package(), focused);

        if to.is_some() {
            (self.picked, self.sure) = (to, false);
        }
        match (self.sure, pressed) {
            (true, Some(0)) => self.sure = false,
            (true, Some(1)) => {
                self.sure = false;
                if let Some(Err(why)) = self.picked.take().map(|name| app.delete_made_map(&name)) {
                    app.error(why.to_string());
                }
            }
            (false, Some(0)) => self.sure = true,
            (false, Some(1)) => go = self.picked.clone(),
            _ => {}
        }
        if let Some(name) = go.filter(|_| busy.is_none()) {
            app.start.ask(Ask::Map(made::path_of(&name)));
        }
    }

    fn actions(&self, ui: &Ui, col: &mut Column<'_>, picked: Option<&made::Made>, busy: Option<&str>) -> Option<usize> {
        let why = picked.is_none().then_some("Pick a map first");
        let (sure, delete) = picked.map_or_else(Default::default, |m| (format!("Delete {} for good", m.title), format!("maps/{}/ goes from this browser", m.name)));
        let actions = if self.sure {
            [Button::new("made-keep", "Keep it", "Deletes nothing"), Button::new("made-sure", &sure, &delete).tone(Tone::Danger)]
        } else {
            [Button::new("made-delete", "Delete\u{2026}", "Asks first").off(why), Button::new("made-open", "Open", "Opens the map, its ground and its sky").off(busy.or(why))]
        };
        section_actions(ui, col, "Made here, out of your disc", size::SEARCH, &actions.map(Button::beside_field))
    }

    fn list(&self, ui: &Ui, col: &mut Column<'_>, all: &[made::Made], open: Option<&str>, focused: bool) -> (Option<String>, Option<String>) {
        let columns = [("Map", 0.0), ("Folder", 9.0 * size::ROW), ("Kind", 5.0 * size::PROPERTY)]
            .map(|(title, width)| row::Column { title, width, right: false });
        col.put(|_| row::table_head(ui, "made-maps", &columns, None));
        let (mut to, mut go) = (None, None);
        for m in all {
            let icon = if open == Some(m.name.as_str()) { Icon::Done } else { Icon::Level };
            let cells = [m.title.as_str(), m.name.as_str(), m.kind.as_str()];
            let on = col.put(|_| row::table_row_with(ui, &format!("made-map-{}", m.name), Some(icon), &columns, &cells, self.picked.as_ref() == Some(&m.name), focused, None));
            if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, Key::Enter) {
                go = Some(m.name.clone());
            }
            if on.clicked {
                to = Some(m.name.clone());
            }
        }
        (to, go)
    }
}
