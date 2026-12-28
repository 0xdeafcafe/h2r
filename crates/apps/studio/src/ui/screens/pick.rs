//! The list of the level's tags of some classes, under the field that takes
//! one: a search, then every tag that has its words.

use dear_imgui_rs::{ListClipper, Ui};
use map::FourCC;

use crate::app::TagDoc;
use crate::fields::picker;
use crate::ui::kit::field::search;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::layout::Area;
use crate::ui::tags::class;

/// Rows seen at once.
const ROWS: usize = 14;

#[derive(Default)]
pub(super) struct Pick {
    typed: String,
}

impl Pick {
    /// Opens the list `id` under the field just drawn.
    pub(super) fn open(&mut self, ui: &Ui, id: &str) {
        self.typed.clear();
        menu::open_below(ui, id, false);
    }

    /// The list `id` while it is open: the path picked in it. `now` is the
    /// one the field has.
    pub(super) fn show(&mut self, ui: &Ui, doc: &TagDoc, id: &str, groups: &[FourCC], now: &str) -> Option<String> {
        let _list = menu::popup(ui, id)?;
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        search(ui, "pick-find", Tip::new("Find", "Shows only the ones with these words"), "Find", &mut self.typed, size::EMPTY_WIDTH);
        let found = picker::tags(doc, groups, None, &self.typed);
        let mut picked = None;
        let rows = found.len().clamp(1, ROWS);
        let list = Area::here(ui, [size::EMPTY_WIDTH, rows as f32 * size::dialog_row()]);
        list.scroll(ui, "##pick-rows", |column| {
            column.put(|_| {
                if found.is_empty() {
                    menu::group(ui, "None by that name");
                }
                for t in ListClipper::new(found.len()).begin(ui).iter().filter_map(|i| found.get(i)) {
                    let leaf = t.name.rsplit('\\').next().unwrap_or(&t.name);
                    let on = t.name.eq_ignore_ascii_case(now);
                    if MenuRow::new(&format!("pick-{:x}", t.id.0), leaf).does(&t.name).icon(class::icon(t.group)).check(on).show(ui) {
                        picked = Some(t.name.clone());
                    }
                }
            });
        });
        if picked.is_some() {
            ui.close_current_popup();
        }
        picked
    }
}
