//! The labels on the map (`app::map_text`): notes of your own, each at a
//! place in the level, where the World shows them. They are kept on this
//! machine as they are changed, and Undo steps through them.

use dear_imgui_rs::{Key, Ui};

use super::lines::many;
use super::side::pair;
use crate::app::map_text::Label;
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{area, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll, still};
use crate::ui::screens::parts::{fact, says, words_in};
use crate::ui::shell::{Cell, Cx, Status};

const FIND: &str = "Find a label";
const WORDS_H: f32 = 84.0;
const AXIS_W: f32 = 84.0;

/// Why a label can't be placed now, if it can't.
fn off(app: &App) -> Option<&'static str> {
    if !app.session.is_open() || !app.map_text.is_open() {
        Some("Open a level first")
    } else if app.loaded_halo1().is_some() {
        Some("A Halo 1 level takes no labels")
    } else {
        None
    }
}

#[derive(Default)]
pub(super) struct Labels {
    find: String,
    /// The column they are in the order of, and whether from the top down.
    sorted: Option<(usize, bool)>,
    on: Option<u64>,
    /// The words of one that is there, while they are typed.
    typed: Option<(u64, String)>,
    /// The words take the keyboard when they are drawn next.
    next: bool,
}

impl Labels {
    pub(super) fn type_next(&mut self) {
        self.next = true;
    }

    /// A press on the level puts one there.
    fn place(cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.arm_map_text(&*cx.app);
        cx.actions.push(Action::OpenPage("world".into()));
    }

    fn delete(&mut self, app: &mut App) {
        let Some(id) = self.on else { return };
        app.map_text.error = app.map_text.remove(id).err();
        self.typed = None;
    }

    pub(super) fn search(&mut self, ui: &Ui, width: f32) {
        search(ui, "labels-find", Tip::new(FIND, "By what it says"), FIND, &mut self.find, width);
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let place = Tool::new("label-place", Icon::Add, "Place a label", "Goes to the level, where a press on a surface puts one");
        if place.off(off(cx.app)).show(ui) {
            Self::place(cx);
        }
        bar::next(ui);
        let none = self.picked(cx.app).is_none().then_some("Pick a label first");
        let delete = Tool::new("label-delete", Icon::Delete, "Delete", "Takes it off the map. Undo brings it back");
        if delete.key(Bound::Focused("Delete")).off(none).show(ui) {
            self.delete(cx.app);
        }
    }

    fn picked<'a>(&self, app: &'a App) -> Option<&'a Label> {
        app.map_text.labels().iter().find(|l| Some(l.id) == self.on)
    }

    /// The labels the table lists, in its order.
    fn shown(&self, all: &[Label]) -> Vec<Label> {
        let find = self.find.trim().to_lowercase();
        let mut out: Vec<Label> = all.iter().filter(|l| l.text.to_lowercase().contains(&find)).cloned().collect();
        if let Some((by, down)) = self.sorted {
            out.sort_by(|a, b| {
                let order = match by.checked_sub(1) {
                    Some(axis) => a.at[axis].total_cmp(&b.at[axis]),
                    None => a.text.to_lowercase().cmp(&b.text.to_lowercase()),
                };
                if down { order } else { order.reverse() }
            });
        }
        out
    }

    pub(super) fn table(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let all = cx.app.map_text.labels();
        let shown = self.shown(all);
        if shown.is_empty() {
            if !all.is_empty() {
                let act = Some(("Show every label", "Empties the search"));
                if feedback::empty(ui, "labels-all", Icon::Search, "No label says that", "It looks in what they say", act, room) {
                    self.find.clear();
                }
                return;
            }
            let (words, hint) = match off(cx.app) {
                Some(why) => ("No labels", why),
                None => ("No labels on this map", "A label is a note of your own at a place in the level"),
            };
            let act = off(cx.app).is_none().then_some(("Place a label", "Goes to the level, where a press on a surface puts one"));
            if feedback::empty(ui, "labels-none", Icon::Label, words, hint, act, room) {
                Self::place(cx);
            }
            return;
        }
        let axis = |title| Column { title, width: AXIS_W, right: true };
        let columns = [Column { title: "Label", width: 0.0, right: false }, axis("X"), axis("Y"), axis("Z")];
        let mut sort = None;
        still(ui, "##labels-head", [room[0], size::BAND], || sort = row::table_head(ui, "labels-by", &columns, self.sorted));
        if let Some(by) = sort {
            // Down, up, then the order they were placed in again.
            self.sorted = match self.sorted {
                Some((was, true)) if was == by => Some((by, false)),
                Some((was, false)) if was == by => None,
                _ => Some((by, true)),
            };
        }
        let mut gone = false;
        scroll(ui, "##labels", [room[0], (room[1] - size::BAND).max(size::ROW)], || {
            for l in &shown {
                let at = l.at.map(|v| format!("{v:.2}"));
                let words = l.text.lines().next().unwrap_or_default();
                let cells = [words, &at[0], &at[1], &at[2]];
                let on = self.on == Some(l.id);
                let hit = row::table_row_with(ui, &format!("label-{}", l.id), Some(Icon::Label), &columns, &cells, on, cx.focused, None);
                if hit.clicked {
                    self.next |= on && hit.focused;
                    self.on = Some(l.id);
                }
                gone |= on && hit.key(ui, Key::Delete);
            }
        });
        if gone {
            self.delete(cx.app);
        }
    }

    /// The pane of the label that is picked, or of the one just placed.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##label-side", room, || {
            if let Some(why) = &cx.app.map_text.error {
                says(ui, Level::Error, why);
            }
            if cx.app.map_text.draft.is_some() { self.placed(ui, cx.app) } else { self.words(ui, cx.app) }
        });
    }

    fn position(ui: &Ui, at: [f32; 3]) {
        let [x, y, z] = at;
        fact(ui, "label-at", "Position", "Where it is in the level: X, Y and Z", &format!("{x:.2}, {y:.2}, {z:.2}"));
    }

    /// The box the words of label `id` are typed in: each has its own, so
    /// what was typed in one never lands in the next. Whether it is typed
    /// in, and whether it was just left with other words.
    fn typing(&mut self, ui: &Ui, id: u64, words: &mut String) -> (bool, bool) {
        let [x, y] = ui.cursor_screen_pos();
        let wide = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        if std::mem::take(&mut self.next) {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Words", "What it says. The level shows the first line");
        area(ui, &format!("label-words-{id}"), tip, words, [wide, WORDS_H]);
        let now = (ui.is_item_active(), ui.is_item_deactivated_after_edit());
        end_at(ui, [x, y + WORDS_H + 2.0 * space::ICON]);
        now
    }

    /// One that was just placed and waits for its words.
    fn placed(&mut self, ui: &Ui, app: &mut App) {
        let Some(mut draft) = app.map_text.draft.take() else { return };
        words_in(ui, "Say what is there.");
        self.typing(ui, 0, &mut draft.text);
        Self::position(ui, draft.at);
        let empty = draft.text.trim().is_empty().then_some("It has no words yet");
        app.map_text.draft = Some(draft);
        let add = Button::new("label-add", "Add it", "Puts it on the map").tone(Tone::Primary).off(empty);
        match pair(ui, [add, Button::new("label-cancel", "Cancel", "Leaves the map as it was")]) {
            Some(0) => match app.map_text.save() {
                Ok(()) => self.on = app.map_text.labels().last().map(|l| l.id),
                Err(why) => app.map_text.error = Some(why),
            },
            Some(_) => (app.map_text.draft, app.map_text.error) = (None, None),
            None => {}
        }
    }

    /// The words of one that is there, stored when the box is left.
    fn words(&mut self, ui: &Ui, app: &mut App) {
        let Some(label) = self.picked(app).cloned() else {
            return words_in(ui, "Pick a label to change what it says.");
        };
        let mut words = match self.typed.take() {
            Some((id, words)) if id == label.id => words,
            // The box of the last one went with it: its words are kept.
            Some((id, words)) => {
                app.map_text.error = app.map_text.set_text(id, &words).err();
                label.text.clone()
            }
            None => label.text.clone(),
        };
        let (typing, left) = self.typing(ui, label.id, &mut words);
        if left {
            app.map_text.error = app.map_text.set_text(label.id, &words).err();
        } else if typing {
            self.typed = Some((label.id, words));
        }
        Self::position(ui, label.at);
    }

    pub(super) fn status(&self, app: &App) -> Status {
        let n = app.map_text.labels().len();
        let cells = vec![Cell { id: "labels", words: many(n, "label"), does: "How many this map has", acts: false }];
        let hint = if n == 0 { "" } else { "They are kept on this machine, and are not in the level a player gets" };
        Status { hint: hint.to_owned(), cells }
    }
}
