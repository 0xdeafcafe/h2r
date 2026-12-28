//! The structures of the player's own pack, as the Library lists them with
//! the pieces (docs/apps/studio/structure-pack.md, "In Studio's Library").
//! One is dragged onto the picture, where it stands from then on. The question
//! that asks to save the map, so that it can be built with it, is here too.

use dear_imgui_rs::TextureId;
use starter_map::placed::{Pack, Row as Structure};

pub(super) use super::metres::size;
use super::pieces::{Pieces, group};
use super::metres::METRES;
use crate::ui::kit::{words, button::Button, menu::{self, MenuRow}};
use crate::app::Action;
use crate::app::standing::StandAction;
use crate::ui::kit::tokens::size as density;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

const KEY: &str = "structures";
const NAME: &str = "Structures";

/// Draw the structures that fit `find`, under a group of their own.
pub(super) fn draw(cx: &mut Cx<'_, '_>, state: &mut Pieces, find: &str) {
    let pack = match cx.app.structure_shelf() {
        Ok(Some(pack)) => pack,
        Ok(None) => return none(cx, find, "no pack", "Bases, towers and bridges cut from your own disc. Run h2 structures pack to build them"),
        Err(why) => return none(cx, find, "not read", &why),
    };
    if !std::mem::replace(&mut state.saw_pack, true) && cx.app.structures_off().is_none() {
        state.open.insert(KEY);
    }
    let mut groups = pack.index.groups(find);
    let count = groups.iter().map(|(_, rows)| rows.len()).sum();
    if !group(cx, state, KEY, NAME, Icon::Building, count, !find.is_empty()) {
        return;
    }
    const STYLES: [&str; 5] = ["All styles", "Human", "Covenant", "Forerunner", "Flood"];
    let tip = Tip::new("Style", "Narrow the structures found by all the words in the search");
    if let Some(n) = super::land::choice(cx.ui, "structure-style", tip, &STYLES, state.style) {
        state.style = n;
    }
    words::wrapped(cx.ui, "Built from your disc. Kept on this computer.");
    let off = cx.app.structures_off();
    if let Some(why) = off { words::wrapped(cx.ui, why); }
    for (_, rows) in &mut groups {
        rows.retain(|r| state.style == 0 || r.summary.recipe.style.key().eq_ignore_ascii_case(STYLES[state.style]));
    }
    groups.retain(|(_, rows)| !rows.is_empty());
    if groups.is_empty() { words::wrapped(cx.ui, "No structures match this style and search."); }
    let ends = &cx.app.structure_shelf.ends;
    let next = cx.app.structure_shelf.picked.as_ref().filter(|k| !ends.contains_key(*k))
        .or_else(|| pack.index.structures.iter().filter(|r| r.summary.joints > 0)
            .map(|r| &r.summary.recipe.key).find(|key| !ends.contains_key(*key))).cloned();
    if let Some(key) = next {
        cx.app.read_ends(&pack, &key);
        crate::perf::keep_drawing("structure openings");
    }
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
    let shown = ui.is_rect_visible([w, density::row()]);
    let picture = if shown { picture(cx, pack, &recipe.key, read) } else { None };
    let joins = match cx.app.structure_shelf.ends.get(&recipe.key) {
        _ if is.joints == 0 => "No joins".into(),
        None => format!("{} openings", is.joints),
        Some(None) => "Cannot read openings".into(),
        Some(Some(ends)) => ends.iter().map(|j| j.kind.key()).collect::<std::collections::BTreeSet<_>>()
            .into_iter().collect::<Vec<_>>().join(", "),
    };
    let note = format!("{} · {} · {joins}", is.from, size(is.size));
    let does = format!("{note}. {} triangles. Inspect before placing. {}", is.triangles,
        off.unwrap_or("Drag onto the level or place at the camera target in Properties"));
    let id = format!("{KEY}-{}", recipe.key);
    let selected = cx.app.structure_shelf.picked.as_ref() == Some(&recipe.key);
    let on = Row::new(&id, &recipe.name).list().icon(Icon::Building).thumbnail(picture)
        .note(&note).name_first().does(&does).selected(selected, cx.focused).show_width(ui, w).at;
    if off.is_none() { drag::carry(ui, &on, || Carried {
        what: Cargo::Structure(recipe.key.clone()),
        name: recipe.name.clone(),
        icon: Icon::Building,
        picture,
        count: 1,
    }); }
    let mut inspect = on.clicked;
    if let Some(_menu) = menu::context(ui, &format!("source-{id}"), &on) {
        inspect |= MenuRow::new("source", "Show source and matching ends").does("Inspect this cut and its openings in Properties").show(ui);
        if MenuRow::new("place", "Place at view centre").off(off).does("Stand this structure at the camera target").show(ui) {
            place(cx, &recipe.key);
        }
    }
    end_at(ui, [x, y + density::row()]);
    if inspect {
        cx.app.structure_shelf.picked = Some(recipe.key.clone());
        cx.show_pane(super::PROPERTIES);
    }
}

fn place(cx: &mut Cx<'_, '_>, key: &str) {
    let at = cx.app.session.camera().target;
    if cx.app.stand_structure(key, at).is_err() {
        cx.app.info("Cannot place this structure. Check the pack and the open level.".to_owned());
    }
}

pub(super) fn inspecting(cx: &Cx<'_, '_>) -> bool {
    cx.app.structure_shelf.picked.is_some()
}

pub(super) fn inspect(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Ok(Some(pack)) = cx.app.structure_shelf() else { return };
    let Some(key) = cx.app.structure_shelf.picked.clone() else { return };
    let Some(row) = pack.index.get(&key) else { return };
    let s = &row.summary;
    row::group(ui, &s.recipe.name);
    words::wrapped(ui, format!("{} · {} · {}", s.from, s.recipe.style.key(), size(s.size)));
    words::wrapped(ui, format!("{} triangles · {} solid faces · {} open holes", s.triangles, s.solid_faces, s.holes_left));
    words::wrapped(ui, format!("{} accompanying objects · {} broken pairs", s.objects, s.parted));
    for (kind, count) in &s.things { words::muted(ui, format!("{count} × {}", kind.name())); }
    if !s.missing.is_empty() { words::warning(ui, format!("{} missing pictures", s.missing.len())); }
    if Button::new("stand-source", "Place at view centre", "Stand it at the camera target, facing you").off(cx.app.structures_off()).show(ui) {
        place(cx, &key);
        return;
    }
    if Button::new("close-source", "Back to selection", "Return to the level selection without placing a structure").show(ui) {
        cx.app.structure_shelf.picked = None;
        return;
    }
    row::group(ui, "Matching openings");
    words::wrapped(ui, "Size and kind only. The floor, outline and clearance still need checking.");
    Button::new("snap-source", "Snap to opening", "Align two matching edges").off(Some("The level cannot check the seam and clearance yet")).show(ui);
    let ends = &cx.app.structure_shelf.ends;
    match ends.get(&key) {
        _ if s.joints == 0 => words::muted(ui, "No openings"),
        None => words::muted(ui, "Reading openings…"),
        Some(None) => words::wrapped(ui, "Cannot read this cut. Rebuild the pack from your disc."),
        Some(Some(own)) => {
            let mut picked = None;
            for (i, end) in own.iter().enumerate() {
                let [w, h] = end.size.map(|v| v * METRES);
                let name = end.name.replace('-', " ");
                words::body(ui, format!("{name} · {w:.1} × {h:.1} m"));
                let mut count = 0;
                for other in &pack.index.structures {
                    let r = &other.summary.recipe;
                    if r.key == key { continue; }
                    let Some(Some(theirs)) = ends.get(&r.key) else { continue };
                    for (n, joint) in theirs.iter().enumerate().filter(|(_, j)| end.fits(j, 0.001)) {
                        let id = format!("match-{i}-{}-{n}", r.key);
                        let note = joint.name.replace('-', " ");
                        if Row::new(&id, &r.name).note(&note).does("Inspect this matching structure and its openings").show(ui).clicked {
                            picked = Some(r.key.clone());
                        }
                        count += 1;
                    }
                }
                if count == 0 { words::muted(ui, "No match in the cuts read so far"); }
            }
            if let Some(other) = picked { cx.app.structure_shelf.picked = Some(other); }
        }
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
