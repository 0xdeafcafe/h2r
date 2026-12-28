//! The character picker and the lip-sync sound's picker: every map's
//! posable objects by map, each with its picture (`app::pose_thumbs`), a
//! search, a pick.

use super::*;
use crate::app::pose_ask::Ask;
use crate::app::pose_catalog::Catalog;
use crate::ui::kit::tile::{RowThumb, ThumbRow, thumb_row};
#[cfg(feature = "native")]
use crate::app::tags_side::Thumb;

/// Where the characters come from. A page has the open level's.
pub(super) const FIND: &str = if cfg!(feature = "native") { "Search every map's characters" } else { "Search this level's characters" };
const NONE: &str = if cfg!(feature = "native") {
    "No map of the source has an object whose model has a skeleton and an animation graph"
} else {
    "Nothing in this level has a skeleton and animations"
};

/// The height shared by the kit's thumbnail rows and the clipper.
const ROW_H: f32 = crate::ui::kit::tile::THUMB_ROW_H;
/// The pictures' keys among the other windows' ([`MapListUi::picture`]).
const PREFIX: &str = "pose-thumb-";
/// The most pictures left on the GPU between frames.
const UPLOADED: usize = 512;

/// The pictures the picker has put on the GPU.
#[derive(Default)]
pub(super) struct RowPictures(std::collections::HashSet<String>);

impl RowPictures {
    /// Before anything is drawn: past [`UPLOADED`] they all go, and the
    /// rows in view put theirs back.
    pub(super) fn trim(&mut self, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if self.0.len() > UPLOADED {
            pictures.forget(gpu, PREFIX);
            self.0.clear();
        }
    }
}

/// Every map's posable objects, a group per map (the one shown first),
/// each by kind and name; the one on the page is marked. While maps are
/// still read a progress line heads the list. The pick, if one was made.
#[allow(clippy::too_many_arguments)]
pub(super) fn catalog_list(
    ui: &Ui,
    app: &mut App,
    query: &str,
    dialog: Option<&crate::ui::kit::dialog::Body<'_>>,
    id: &str,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    shown: &mut RowPictures,
) -> Option<(String, TagId)> {
    // Out of the app while the rows ask it for their pictures.
    app.pose_catalog();
    let cat = std::mem::take(&mut app.pose.catalog);
    #[cfg(feature = "native")]
    let picture = |app: &mut App, map: &str, object: TagId| {
        let Thumb::Ready(pic) = app.pose_thumb(map, object) else { return None };
        let pic = Arc::clone(pic);
        let key = format!("{PREFIX}{map}-{:x}", object.0);
        let texture = pictures.picture(gpu, &key, &pic)?;
        shown.0.insert(key);
        Some(texture)
    };
    // A page shows the kind of each in its place: a picture is a model read
    // of the disc.
    #[cfg(not(feature = "native"))]
    let picture = {
        let _ = (gpu, pictures, shown);
        |_: &mut App, _: &str, _: TagId| None
    };
    let picked = catalog_rows(ui, app, &cat, query, dialog, id, picture);
    app.pose.catalog = cat;
    picked
}

fn catalog_rows(
    ui: &Ui,
    app: &mut App,
    cat: &Catalog,
    query: &str,
    dialog: Option<&crate::ui::kit::dialog::Body<'_>>,
    id: &str,
    mut picture: impl FnMut(&mut App, &str, TagId) -> Option<dear_imgui_rs::TextureId>,
) -> Option<(String, TagId)> {
    let first = app.shown_map_name().map(str::to_owned);
    let on = app.pose.character.as_ref().map(|c| (first.clone(), c.object));
    let (reading, read, total) = (cat.reading(), cat.maps.len(), cat.total);
    let groups = pose_catalog::by_map(&cat.maps, query, first.as_deref());
    if reading {
        crate::ui::states::loading_step(ui, &format!("Reading the maps' characters: {read} of {total}"));
    }
    if groups.is_empty() && !reading {
        crate::ui::states::empty(
            ui,
            if query.trim().is_empty() {
                NONE
            } else {
                "No character matches"
            },
        );
        return None;
    }
    let mut picked = None;
    let count = groups.iter().map(|g| g.rows.len()).sum::<usize>();
    let at = dialog.map(|d| d.selection(count));
    let mut i = 0;
    let draw = || {
        for g in &groups {
            if dialog.is_none() { crate::ui::kit::disclosure::list_caption(ui, g.map); }
            for r in &g.rows {
                let mut four = [b' '; 4];
                for (o, b) in four.iter_mut().zip(r.group.bytes()) {
                    *o = b;
                }
                let glyph = theme::type_glyph::tag(FourCC(four));
                let short = short_name(&r.name);
                let current = on.as_ref().is_some_and(|(m, o)| {
                    *o == r.object && m.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(g.map))
                });
                let item = format!("{id}-{}-{:x}", g.map, r.object.0);
                let thumb = picture(app, g.map, r.object).map_or(RowThumb::Glyph(glyph.0, glyph.1), RowThumb::Image);
                let detail = format!("{} · {}", g.map, r.name);
                let row = ThumbRow {
                    thumb: Some(thumb),
                    title: short,
                    meta: if dialog.is_some() { &detail } else { &r.name },
                    chips: &[],
                    trailing: None,
                    selected: at.map_or(current, |at| at == i),
                };
                let hit = thumb_row(ui, &item, row).row;
                if let Some(d) = dialog {
                    if hit { d.select(i); d.accept_on_double_click(); }
                    if at == Some(i) || hit {
                        picked = Some((g.map.to_owned(), r.object));
                        if !hit && (ui.is_key_pressed(dear_imgui_rs::Key::DownArrow) || ui.is_key_pressed(dear_imgui_rs::Key::UpArrow)) {
                            ui.set_scroll_here_y(0.5);
                        }
                    }
                } else if hit {
                    picked = Some((g.map.to_owned(), r.object));
                }
                i += 1;
            }
        }
    };
    let list = format!("##{id}-list");
    if let Some(d) = dialog {
        if count > 0 { d.well(&list, count as f32 * ROW_H, draw); }
    } else {
        crate::ui::kit::pane::window::fixed(ui, &list, [0.0, 0.0], draw);
    }
    picked
}

/// Put a picked character on the page.
pub(super) fn pick_character(app: &mut App, map: &str, object: TagId) {
    app.pose_show(map, object);
}

/// The picker: a search, then every map's posable objects by map
/// ([`catalog_list`]). A pick opens it.
pub(super) fn characters_dialog(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, shown: &mut RowPictures) {
    let mut want = app.pose.characters.open;
    let mut query = std::mem::take(&mut app.pose.characters.query);
    let mut picked = None;
    crate::ui::kit::dialog::Dialog::new(CHARACTERS).lead("Choose a character to pose.").show(ui, &mut want, |d| {
        let choice = d.body(|| {
            if d.search("pose-character-search", "Search characters", &mut query) { d.select(0); }
            catalog_list(ui, app, &query, Some(d), "pose-character", gpu, pictures, shown)
        });
        let answer = d.action("pose-character", "Choose", false, choice.is_none().then_some("Find a character first"));
        if answer == Some(true) { picked = choice; }
        answer.is_some()
    });
    app.pose.characters.open = want;
    app.pose.characters.query = query;
    if let Some((map, object)) = picked {
        app.pose.characters.open = false;
        pick_character(app, &map, object);
    }
}

/// The lip-sync sound's picker: the map's sounds by folder.
pub(super) fn sounds_dialog(ui: &Ui, app: &mut App) {
    let picker = &mut app.pose.sounds;
    let mut want = picker.open;
    let mut query = std::mem::take(&mut picker.query);
    let rows = picker.rows.take();
    let on = app.pose.mouth.sound.as_ref().map(|s| s.0);
    let mut picked = None;
    crate::ui::kit::dialog::Dialog::new(SOUNDS).lead("Choose a sound for lip sync.").show(ui, &mut want, |d| {
        let choice = d.body(|| {
            if d.search("pose-sound-search", "Search sounds", &mut query) { d.select(0); }
            let rows = match &rows {
                Some(Ok(rows)) => rows.as_slice(),
                Some(Err(why)) => {
                    crate::ui::states::empty(ui, why);
                    return None;
                }
                None => &[],
            };
            let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
            let shown: Vec<&(TagId, String)> =
                rows.iter().filter(|(_, n)| words.iter().all(|w| n.to_lowercase().contains(w.as_str()))).collect();
            if shown.is_empty() {
                crate::ui::states::empty(ui, if rows.is_empty() { "This map has no sounds" } else { "No sound matches" });
            }
            let current = shown.iter().position(|(id, _)| Some(*id) == on).unwrap_or_default();
            let mut at = d.cursor(shown.len(), current);
            d.list("##pose-sound-list", shown.len(), false, || {
                for (i, (id, name)) in shown.iter().enumerate() {
                    let (folder, short) = name.rsplit_once(['\\', '/']).unwrap_or(("", name));
                    let key = format!("pose-sound-{:x}", id.0);
                    if d.pick(crate::ui::kit::row::Row::new(&key, short).of(folder).does("Uses this sound"), at == i) { at = i; }
                }
            });
            d.select(at);
            shown.get(at).map(|(id, _)| *id)
        });
        let answer = d.action("pose-sound", "Choose", false, choice.is_none().then_some("Find a sound first"));
        if answer == Some(true) { picked = choice; }
        answer.is_some()
    });
    let picker = &mut app.pose.sounds;
    picker.open = want;
    picker.query = query;
    picker.rows = rows;
    if let Some(sound) = picked {
        app.pose.sounds.open = false;
        app.pose_ask(Ask::Say(sound));
    }
}
