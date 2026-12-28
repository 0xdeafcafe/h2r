//! The lists a playlist's maps and game types are picked from.

use dear_imgui_rs::Key;
use hopper_edit::choices::variant_label;
use hopper_edit::map_variants::levels as every;
use live_proto::hopper::defaults;
use variants::GameVariant;

use super::entries::{kind, shot};
use crate::ui::kit::card::{self, Card};
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

pub(super) const LIST_W: f32 = size::RIGHT.0;
/// Levels and game types seen at once.
const LEVELS: usize = 7;
const GAMES: usize = 16;

/// The search at the top of a list that is open, with the keyboard as it
/// opens. Whether Return picks the first found.
fn find(cx: &Cx<'_, '_>, id: &str, what: &str, typed: &mut String) -> bool {
    let ui = cx.ui;
    let opening = ui.is_window_appearing();
    if opening {
        typed.clear();
        ui.set_keyboard_focus_here();
    }
    search(ui, &format!("{id}-find"), Tip::new(what, "Shows only the ones with these words"), what, typed, LIST_W);
    let enter = ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter);
    !opening && enter && !typed.trim().is_empty()
}

fn has(words: &str, typed: &str) -> bool {
    words.to_lowercase().contains(&typed.trim().to_lowercase())
}

/// Every level a match can be on, by its picture: the one picked. `on` are
/// the ones that are marked.
pub(super) fn levels(cx: &mut Cx<'_, '_>, id: &str, typed: &mut String, on: &[u32]) -> Option<u32> {
    let ui = cx.ui;
    let enter = find(cx, id, "Find a level", typed);
    let found: Vec<(u32, &str)> = every().filter(|(_, name)| has(name, typed)).collect();
    let mut picked = None;
    let tall = if found.is_empty() { card::SMALL[1] } else { found.len().min(LEVELS) as f32 * size::row() + size::MENU_ROW };
    Area::here(ui, [LIST_W, tall]).scroll(ui, &format!("##{id}-levels"), |_| {
        if found.is_empty() {
            feedback::empty(ui, &format!("{id}-none"), Icon::Search, "No level by that name", "", None, [LIST_W, card::SMALL[1]]);
        }
        let mut last = "";
        for (n, (map, name)) in found.iter().enumerate() {
            let pack = defaults::MAP_PACK_MAPS.iter().any(|(m, _)| m == map);
            let group = if pack { "In the Map Pack" } else { "On the disc" };
            if last != group {
                menu::group(ui, group);
                last = group;
            }
            let marked = on.contains(map);
            let picture = shot(cx, *map).map(|p| p.0);
            let does = if marked { "It is in there already" } else { "Plays it here" };
            let row = format!("{id}-level-{map}");
            let note = if marked { "In the playlist" } else { "" };
            let card = Card { id: &row, tip: Tip::new(name, does), note, picture, icon: Icon::Level, selected: marked, off: None };
            if card.compact(ui, ui.content_region_avail()[0]).clicked || (enter && n == 0) {
                picked = Some(*map);
            }
        }
    });
    picked
}

/// Every game type a playlist can play, by where it is from: the one
/// picked. One the game would reject is there, and says why it is off.
pub(super) fn games(cx: &mut Cx<'_, '_>, id: &str, typed: &mut String, on: Option<&GameVariant>) -> Option<GameVariant> {
    let ui = cx.ui;
    let enter = find(cx, id, "Find a game type", typed);
    let choices = cx.app.hoppers.variant_choices()?;
    let found: Vec<_> = choices.offered().filter(|(group, c)| has(&c.label(), typed) || has(group, typed)).collect();
    let mut picked = None;
    let first = found.iter().position(|(_, c)| c.usable());
    let rows = (found.len() + 2).clamp(3, GAMES);
    Area::here(ui, [LIST_W, rows as f32 * size::dialog_row()]).scroll(ui, &format!("##{id}-games"), |_| {
        if found.is_empty() {
            let hint = "A playlist plays game types made from a script";
            feedback::empty(ui, &format!("{id}-none"), Icon::Search, "No game type by that name", hint, None, [LIST_W, 3.0 * size::dialog_row()]);
        }
        let mut last = "";
        for (n, (group, c)) in found.iter().enumerate() {
            if last != *group {
                menu::group(ui, group);
                last = *group;
            }
            let label = variant_label(&c.variant);
            let name = crate::app::playlist_edit::game_name(&c.variant);
            let why: Vec<&str> = c.problems.iter().map(|p| p.what.as_str()).collect();
            let why = format!("The game would not take it: {}", why.join(", "));
            let does = kind(&label);
            let row_id = format!("{id}-game-{n}");
            let row = MenuRow::new(&row_id, &name).check(on == Some(&c.variant)).does(&does).off((!c.usable()).then_some(why.as_str())).show(ui);
            if row || (enter && Some(n) == first) {
                picked = Some(c.variant.clone());
            }
        }
    });
    picked
}
