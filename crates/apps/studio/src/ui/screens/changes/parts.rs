//! What the page's parts share: a package as the page lists it, a table that
//! keeps its head and draws the rows in sight, and what a press on a change
//! picks.

use dear_imgui_rs::{Key as K, MouseButton, Ui};

use super::command::{self, Ask};
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{Touch, end_at, still};
use crate::ui::shell::Cx;

pub(super) use crate::ui::screens::parts::facts::{band, counted, fact};

/// A package in the list at the left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Pack {
    pub id: String,
    pub name: String,
    /// Its changes; none for the game's own.
    pub changes: usize,
    pub on: bool,
    /// Why it is off, when it was not turned off here.
    pub why: Option<String>,
    /// The game always has it.
    pub fixed: bool,
    /// Its files are here, and not in the game.
    pub local: bool,
    /// Saves go to it.
    pub working: bool,
    pub release: Option<String>,
}

impl Pack {
    pub(super) fn unsorted(&self) -> bool {
        self.id == crate::app::patch_store::SCRATCH
    }

    /// Why nothing in it can be changed here.
    pub(super) fn why_fixed(&self) -> Option<&'static str> {
        (!self.local).then_some("It comes with the game")
    }

    /// Every package, the ones that are on in the order they load. Unsorted
    /// is one of them before anything is saved in it.
    pub(super) fn all(app: &App) -> Vec<Self> {
        let working = app.working_summary().id;
        let known = app.package_summaries();
        let mut out: Vec<Pack> = app
            .package_set()
            .listed
            .iter()
            .map(|l| {
                let of = known.iter().find(|s| s.id == l.id);
                Pack {
                    name: app.changes_name(&l.id),
                    changes: of.map_or(0, |s| s.changes),
                    on: l.on,
                    why: l.why.clone(),
                    fixed: l.always_on,
                    local: l.dir.is_some(),
                    working: l.id == working,
                    release: of.and_then(|s| s.release.clone()),
                    id: l.id.clone(),
                }
            })
            .collect();
        if let Some(s) = known.iter().find(|s| s.unsorted()).filter(|s| out.iter().all(|p| p.id != s.id)) {
            out.insert(0, Pack { id: s.id.clone(), name: s.name.clone(), on: true, local: true, working: s.id == working, ..Pack::default() });
        }
        out
    }
}

/// What stands where there is no value.
pub(super) const NONE: &str = "\u{2014}";

/// A table's head over the list it scrolls with, at the list's own width.
#[derive(Default)]
pub(in crate::ui::screens) struct Head {
    /// How wide the list's rows were last frame: its bar takes some.
    wide: Option<f32>,
}

impl Head {
    pub(in crate::ui::screens) fn draw(&self, ui: &Ui, id: &str, columns: &[Column<'_>], sorted: Option<(usize, bool)>) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let mut hit = None;
        still(ui, &format!("##{id}-head"), [self.wide.unwrap_or(ui.content_region_avail()[0]), size::BAND], || {
            hit = row::table_head(ui, id, columns, sorted);
        });
        end_at(ui, [x, y + size::BAND]);
        hit
    }

    /// In the list, before its first row.
    pub(in crate::ui::screens) fn measure(&mut self, ui: &Ui) {
        self.wide = Some(ui.content_region_avail()[0]);
    }
}

/// The part of a list that is in sight.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui::screens) struct Sight([f32; 2]);

impl Sight {
    /// Of the list being drawn.
    pub(in crate::ui::screens) fn of(ui: &Ui) -> Self {
        let top = ui.window_pos()[1];
        Self([top, top + ui.window_size()[1]])
    }

    /// Whether to draw a part `high` at the cursor. One out of sight only
    /// takes its room; the next one each way is drawn, for the keyboard to
    /// go on to.
    pub(in crate::ui::screens) fn has(&self, ui: &Ui, high: f32) -> bool {
        let [x, y] = ui.cursor_screen_pos();
        let [top, foot] = self.0;
        let near = y + 2.0 * high >= top && y - high <= foot;
        if !near {
            end_at(ui, [x, y + high]);
        }
        near
    }

    /// Scroll until the part `high` at the cursor is in sight.
    pub(in crate::ui::screens) fn bring(&self, ui: &Ui, high: f32) {
        let y = ui.cursor_screen_pos()[1];
        let [top, foot] = self.0;
        if y - size::BAND < top {
            ui.set_scroll_y((ui.scroll_y() + y - size::BAND - top).max(0.0));
        } else if y + high > foot {
            ui.set_scroll_y(ui.scroll_y() + y + high - foot);
        }
    }
}

/// The one `by` places from `from` in `all`, the ends kept; the first when
/// `from` is not there.
pub(in crate::ui::screens) fn beside<'a, T: PartialEq>(all: &'a [T], from: Option<&T>, by: isize) -> Option<&'a T> {
    let Some(at) = from.and_then(|f| all.iter().position(|a| a == f)) else { return all.first() };
    all.get(at.saturating_add_signed(by).min(all.len() - 1))
}

/// The row that has the keyboard's ring.
#[derive(Default)]
pub(in crate::ui::screens) struct Ring(Option<String>);

impl Ring {
    /// Whether `on`, row `id`, is what the person now points at: pressed, or
    /// reached with the keyboard.
    pub(in crate::ui::screens) fn came(&mut self, on: &Touch, id: &str) -> bool {
        let came = on.focused && self.0.as_deref() != Some(id);
        if on.focused {
            self.0 = Some(id.to_owned());
        }
        came || on.clicked
    }
}

/// What a press, a menu or a key on row `id`, which is `key`, asks. `all`
/// are the ones listed, in their order.
pub(super) fn act(cx: &mut Cx<'_, '_>, on: &Touch, id: &str, key: &RowKey, all: &[RowKey], ring: &mut Ring) -> Option<Ask> {
    let ui = cx.ui;
    let io = ui.io();
    let page = &mut cx.app.changes_page;
    if ring.came(on, id) {
        if io.key_shift() {
            page.pick_to(key.clone(), all);
        } else if on.clicked && (io.key_super() || io.key_ctrl()) {
            page.pick_also(key.clone());
        } else {
            page.pick(Some(key.clone()));
        }
    }
    if on.asks_menu(ui) && !page.is_picked(key) {
        page.pick(Some(key.clone()));
    }
    let mut ask = None;
    if let Some(_menu) = crate::ui::kit::menu::context(ui, id, on) {
        ask = command::menu(cx);
    }
    let twice = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
    if twice || on.key(ui, K::Enter) {
        ask = Some(Ask::Open(key.clone()));
    }
    if on.key(ui, K::Delete) {
        ask = Some(Ask::TakeOut(command::Picked::of(cx).keys));
    }
    ask
}

/// Room before the next thing in a pane.
pub(super) fn below(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    end_at(ui, [x, y + space::EDGE]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_stops_at_the_ends() {
        let all = [1, 2, 3];
        assert_eq!(beside(&all, None, 1), Some(&1));
        assert_eq!(beside(&all, Some(&1), 1), Some(&2));
        assert_eq!(beside(&all, Some(&3), 1), Some(&3));
        assert_eq!(beside(&all, Some(&1), -1), Some(&1));
        assert_eq!(beside(&all, Some(&9), -1), Some(&1), "one that is gone starts again");
        assert_eq!(beside::<i32>(&[], None, 1), None);
    }
}
