//! The list of the game's things of some classes, under the button that
//! asked: a search, then each that has its words. Unlike `screens::pick` it
//! lists what every map of the disc has, not only the open level.

use dear_imgui_rs::{ListClipper, Ui};
use map::FourCC;

use crate::app::App;
use crate::app::asset_docs::address;
use crate::ui::kit::field::search;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::tags::class;

const ROWS: usize = 14;

#[derive(Default)]
pub(super) struct Things {
    typed: String,
    all: Vec<(FourCC, String)>,
}

impl Things {
    /// Opens the list `id` of `groups` under the button just drawn.
    pub(super) fn open(&mut self, ui: &Ui, app: &mut App, id: &str, groups: &[FourCC]) {
        self.typed.clear();
        self.all = groups.iter().flat_map(|g| app.asset_game_things(*g).into_iter().map(|path| (*g, path))).collect();
        menu::open_below(ui, id, false);
    }

    /// The list while it is open: the address picked in it.
    pub(super) fn show(&mut self, ui: &Ui, id: &str) -> Option<String> {
        let _list = menu::popup(ui, id)?;
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        search(ui, "asset-things-find", Tip::new("Find", "Shows only the ones with these words"), "Find", &mut self.typed, size::EMPTY_WIDTH);
        let find = self.typed.to_lowercase();
        let found: Vec<_> = self.all.iter().filter(|(_, path)| find.split_whitespace().all(|w| path.contains(w))).collect();
        let mut picked = None;
        let rows = found.len().clamp(1, ROWS);
        Area::here(ui, [size::EMPTY_WIDTH, rows as f32 * size::dialog_row()]).scroll(ui, "##asset-things", |column| {
            column.put(|_| {
                if found.is_empty() {
                    menu::group(ui, if self.all.is_empty() { "Open your disc or a level to pick from the game's" } else { "None by that name" });
                }
                for (group, path) in ListClipper::new(found.len()).begin(ui).iter().filter_map(|i| found.get(i)) {
                    let leaf = path.rsplit('\\').next().unwrap_or(path);
                    if MenuRow::new(&format!("asset-thing-{path}"), leaf).does(path).icon(class::icon(*group)).show(ui) {
                        picked = Some(address(*group, path));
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
