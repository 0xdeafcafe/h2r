//! The structures of the player's own pack, as the Library lists them with
//! the pieces (docs/apps/studio/structure-pack.md, "In Studio's Library").
//! One is dragged onto the picture, where it stands from then on. The question
//! that asks to save the map, so that it can be built with it, is here too.

use dear_imgui_rs::TextureId;
use starter_map::placed::{Pack, Row as Structure};

use super::pieces::{Pieces, group};
use crate::app::Action;
use crate::app::standing::StandAction;
use crate::ui::kit::card::{Card, PICTURE_ROW};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

const KEY: &str = "structures";
const NAME: &str = "Structures";
/// Metres to a world unit.
pub(super) const METRES: f32 = 3.048;

/// Draw the structures that fit `find`, under a group of their own.
pub(super) fn draw(cx: &mut Cx<'_, '_>, state: &mut Pieces, find: &str) {
    let pack = match cx.app.structure_shelf() {
        Ok(Some(pack)) => pack,
        Ok(None) => return none(cx, find, "no pack", "Bases, towers and bridges cut from your own disc. Run h2 structures pack to build them"),
        Err(why) => return none(cx, find, "not read", &why),
    };
    let groups = pack.index.groups(find);
    let count = groups.iter().map(|(_, rows)| rows.len()).sum();
    if !group(cx, state, KEY, NAME, Icon::Building, count, !find.is_empty()) {
        return;
    }
    let off = cx.app.structures_off();
    // One picture a frame: each is read and made smaller.
    let mut read = false;
    for (kind, rows) in groups {
        row::group(cx.ui, kind.title());
        for structure in rows {
            card(cx, &pack, structure, off, &mut read);
        }
    }
}

/// Over the picture at `at`: the map has edits to save before it can be built
/// with its structures. Whether it asks.
pub(super) fn ask(cx: &mut Cx<'_, '_>, at: [f32; 2]) -> bool {
    if !cx.app.structures_ask() {
        return false;
    }
    cx.ui.set_cursor_screen_pos(at);
    let words = "The structures are built in once the map's edits are saved";
    let does = "Saves the map, which is then built again with its structures";
    match feedback::toast(cx.ui, "world-structures", feedback::Level::Info, words, "Save and build", does) {
        Some(feedback::ToastHit::Act) => cx.actions.push(Action::Save),
        Some(feedback::ToastHit::Close) => cx.app.structures_put_away(),
        None => {}
    }
    true
}

/// A number held in the pane is one undo step until it is let go.
pub(super) fn settle(cx: &mut Cx<'_, '_>) {
    if cx.app.structure_dragged() && !cx.ui.is_any_item_active() {
        cx.actions.push(Action::Stand(StandAction::Release));
    }
}

/// The group's row when there is nothing to list, and why.
fn none(cx: &Cx<'_, '_>, find: &str, note: &str, why: &str) {
    if find.is_empty() {
        Row::new(KEY, NAME).icon(Icon::Building).note(note).tree(0, None).dim(true).does(why).show(cx.ui);
    }
}

fn card(cx: &mut Cx<'_, '_>, pack: &Pack, structure: &Structure, off: Option<&str>, read: &mut bool) {
    let ui = cx.ui;
    let (is, recipe) = (&structure.summary, &structure.summary.recipe);
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let shown = ui.is_rect_visible([w, PICTURE_ROW]);
    let picture = if shown { picture(cx, pack, &recipe.key, read) } else { None };
    let does = format!("{} triangles, from {}. Drag it onto the level to stand it there", crate::theme::thousands(is.triangles), is.from);
    let note = size(is.size);
    let id = format!("{KEY}-{}", recipe.key);
    let card = Card { id: &id, tip: Tip::new(&recipe.name, &does), note: &note, picture, icon: Icon::Building, selected: false, off };
    let on = card.row(ui, w);
    drag::carry(ui, &on, || Carried {
        what: Cargo::Structure(recipe.key.clone()),
        name: recipe.name.clone(),
        icon: Icon::Building,
        picture,
        count: 1,
    });
    end_at(ui, [x, y + PICTURE_ROW]);
    if on.clicked {
        cx.app.info(format!("Drag {} onto the level to stand it there", recipe.name));
    }
}

/// The picture of structure `key`, read when none was yet this frame.
fn picture(cx: &mut Cx<'_, '_>, pack: &Pack, key: &str, read: &mut bool) -> Option<TextureId> {
    if cx.app.structure_shelf.picture(key).is_none() {
        crate::perf::keep_drawing("structure pictures");
        if std::mem::replace(read, true) {
            return None;
        }
        cx.app.read_structure_picture(pack, key);
    }
    let picture = cx.app.structure_shelf.picture(key).cloned().flatten()?;
    cx.studio.map_list.picture(cx.gpu, &format!("structure:{key}"), &picture)
}

/// Its width, depth and height, in metres.
pub(super) fn size([x, y, z]: [f32; 3]) -> String {
    let [x, y, z] = [x, y, z].map(|v| (v * METRES).round());
    format!("{x} \u{d7} {y} \u{d7} {z} m")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_in_whole_metres() {
        assert_eq!(size([10.0, 5.0, 0.98]), "30 \u{d7} 15 \u{d7} 3 m");
    }
}
