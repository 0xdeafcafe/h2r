//! The maps the visitor made in the browser (`app::made_maps`), under the
//! disc's on Home: to open one, make another or delete one.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::parts::Pen;
use crate::app::App;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::tokens::{size, space};
use crate::web::made;
use crate::web::start::Ask;

/// Why none can be made with no disc open.
pub(super) const NO_DISC: &str = "Open your Halo 2 disc first: a map is built out of it";

#[derive(Default)]
pub(super) struct MadeHere {
    /// The map picked, by its package.
    picked: Option<String>,
    /// It is asked whether that one is to be deleted.
    sure: bool,
}

impl MadeHere {
    /// Nothing while there is none.
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, pen: &mut Pen, focused: bool) {
        let all = app.made_maps.list();
        if all.is_empty() {
            return;
        }
        let picked = all.iter().find(|m| Some(&m.name) == self.picked.as_ref());
        self.sure &= picked.is_some();
        let busy = super::busy(app).or(app.start.disc.is_none().then_some(NO_DISC));
        let why = picked.is_none().then_some("Pick a map first");
        let (sure, delete) = picked.map_or_else(Default::default, |m| (format!("Delete {} for good", m.title), format!("maps/{}/ goes from this browser", m.name)));
        let buttons = if self.sure {
            [Button::new("made-keep", "Keep it", "Deletes nothing"), Button::new("made-sure", &sure, &delete).tone(Tone::Danger)]
        } else {
            [Button::new("made-delete", "Delete\u{2026}", "Asks first").off(why), Button::new("made-open", "Open", "Opens the map, its ground and its sky").off(busy.or(why))]
        };
        let widths = buttons.each_ref().map(|b| b.natural(ui));
        let wide = widths[0] + space::WORD + widths[1];
        let pressed = pen.put(ui, |w| {
            start::section(ui, "Made here, out of your disc", w, [wide.min(w - INSET), size::SEARCH], || {
                let [x, y] = ui.cursor_screen_pos();
                let [first, second] = buttons;
                let first = first.beside_field().show(ui);
                ui.set_cursor_screen_pos([x + widths[0] + space::WORD, y]);
                [first, second.beside_field().show(ui)]
            })
        });
        let open = app.opened_package();
        let columns = [("Map", 0.0), ("Folder", 180.0), ("Kind", 110.0)].map(|(title, width)| Column { title, width, right: false });
        let (mut to, mut go) = (None, None);
        pen.put(ui, |_| {
            row::table_head(ui, "made-maps", &columns, None);
            for m in all {
                let icon = if open == Some(&m.name) { Icon::Done } else { Icon::Level };
                let cells = [m.title.as_str(), m.name.as_str(), m.kind.as_str()];
                let on = row::table_row_with(ui, &format!("made-map-{}", m.name), Some(icon), &columns, &cells, self.picked.as_ref() == Some(&m.name), focused, None);
                if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, Key::Enter) {
                    go = Some(m.name.clone());
                }
                if on.clicked {
                    to = Some(m.name.clone());
                }
            }
        });
        if to.is_some() {
            (self.picked, self.sure) = (to, false);
        }
        match (self.sure, pressed) {
            (true, [true, _]) => self.sure = false,
            (true, [_, true]) => {
                self.sure = false;
                if let Some(Err(why)) = self.picked.take().map(|name| app.delete_made_map(&name)) {
                    app.error(why.to_string());
                }
            }
            (false, [true, _]) => self.sure = true,
            (false, [_, true]) => go = self.picked.clone(),
            _ => {}
        }
        if let Some(name) = go.filter(|_| busy.is_none()) {
            app.start.ask(Ask::Map(made::path_of(&name)));
        }
    }
}
