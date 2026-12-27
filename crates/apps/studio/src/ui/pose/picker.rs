//! The character picker and the lip-sync sound's picker: every map's
//! posable objects by map, each with its picture (`app::pose_thumbs`), a
//! search, a pick.

use super::*;
use crate::app::pose_ask::Ask;
use crate::app::pose_catalog::Catalog;
#[cfg(feature = "native")]
use crate::app::tags_side::Thumb;

/// Where the characters come from. A page has the open level's.
pub(super) const FIND: &str = if cfg!(feature = "native") { "Search every map's characters" } else { "Search this level's characters" };
const NONE: &str = if cfg!(feature = "native") {
    "No map of the source has an object whose model has a skeleton and an animation graph"
} else {
    "Nothing in this level has a skeleton and animations"
};

/// A row's height and its picture's side.
const ROW_H: f32 = crate::ui::kit::tile::THUMB_ROW_H;
const PICTURE: f32 = crate::ui::kit::tile::THUMB_PICTURE;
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
    height: f32,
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
    let picked = catalog_rows(ui, app, &cat, query, height, id, picture);
    app.pose.catalog = cat;
    picked
}

fn catalog_rows(
    ui: &Ui,
    app: &mut App,
    cat: &Catalog,
    query: &str,
    height: f32,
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
    // A height of 0 fills what is left of the window.
    let size = if height > 0.0 { [0.0, height.max(80.0)] } else { [0.0, 0.0] };
    theme::fixed_pane(ui, &format!("##{id}-list"), size, || {
        for g in &groups {
            theme::list_caption(ui, g.map);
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
                let label = format!("{short}###{id}-{}-{:x}", g.map, r.object.0);
                let clicked = {
                    // The row's label, for the keys and the probe; its text
                    // is painted beside the picture.
                    let _text = ui.push_style_color(dear_imgui_rs::StyleColor::Text, [0.0; 4]);
                    crate::ui::kit::row::ListRow::new(&label, current).height(ROW_H).draw(ui)
                };
                if clicked {
                    picked = Some((g.map.to_owned(), r.object));
                }
                if ui.is_item_visible() {
                    let texture = picture(app, g.map, r.object);
                    paint_row(ui, texture, glyph, short, &r.name);
                }
            }
        }
    });
    picked
}

/// The row last drawn: its picture (its kind's glyph until there is one),
/// the name and the tag's path under it, whole in the tooltip when cut.
fn paint_row(ui: &Ui, texture: Option<dear_imgui_rs::TextureId>, glyph: theme::type_glyph::Glyph, name: &str, path: &str) {
    let ([x, y], right) = (ui.item_rect_min(), ui.item_rect_max()[0]);
    let hovered = ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::FOR_TOOLTIP);
    let inset = (ROW_H - PICTURE) * 0.5;
    let (a, b) = ([x + inset, y + inset], [x + inset + PICTURE, y + inset + PICTURE]);
    match texture {
        Some(texture) => ui.get_window_draw_list().add_image_rounded(
            texture,
            a,
            b,
            [0.0; 2],
            [1.0; 2],
            theme::IMAGE,
            theme::CONTAINER_R,
            dear_imgui_rs::DrawFlags::ROUND_ALL,
        ),
        None => {
            theme::paint().add_rect(a, b, theme::WELL).rounding(theme::CONTAINER_R).filled(true).build();
            let (mark, colour) = glyph;
            let _icon = theme::icon_size(ui, GLYPH);
            let size = ui.calc_text_size(mark);
            let at = std::array::from_fn(|k| (a[k] + (PICTURE - size[k]) * 0.5).round());
            theme::paint().add_text(at, colour, mark);
        }
    }
    let left = b[0] + theme::space().item_inner_spacing[0] + 4.0;
    let room = (right - inset - left).max(0.0);
    let line = ui.text_line_height();
    let top = y + ((ROW_H - 2.0 * line - 2.0) * 0.5).round();
    let shown = crate::ui::kit::overlay::fit_text(ui, name, room);
    let under = theme::fit_caption(ui, path, room);
    theme::paint().add_text([left, top], theme::TEXT, &shown);
    theme::caption_text(ui, &theme::paint(), [left, top + line + 2.0], theme::DIM, &under);
    if hovered && (shown != name || under != path) {
        ui.tooltip_text(path);
    }
}

/// The glyph that stands in for a picture not drawn yet, points.
const GLYPH: f32 = 20.0;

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
    crate::ui::kit::dialog::dialog(ui, CHARACTERS, &mut want, [440.0, 320.0], [640.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-character-search", "Search characters", &mut query, width);
        let height = ui.content_region_avail()[1].max(160.0);
        picked = catalog_list(ui, app, &query, height, "pose-character", gpu, pictures, shown);
        false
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
    crate::ui::kit::dialog::dialog(ui, SOUNDS, &mut want, [440.0, 320.0], [640.0, 680.0], || {
        let width = ui.content_region_avail()[0];
        theme::search(ui, "pose-sound-search", "Search sounds", &mut query, width);
        let rows = match &rows {
            Some(Ok(rows)) => rows.as_slice(),
            Some(Err(why)) => {
                crate::ui::states::empty(ui, why);
                return false;
            }
            None => &[],
        };
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let shown: Vec<&(TagId, String)> =
            rows.iter().filter(|(_, n)| words.iter().all(|w| n.to_lowercase().contains(w.as_str()))).collect();
        if shown.is_empty() {
            crate::ui::states::empty(ui, if rows.is_empty() { "This map has no sounds" } else { "No sound matches" });
        }
        let folder = |n: &str| n.rsplit_once(['\\', '/']).map_or(String::new(), |(f, _)| f.to_owned());
        let mut count = shown.len();
        count += shown.windows(2).filter(|w| folder(&w[0].1) != folder(&w[1].1)).count() + 1;
        theme::bounded_list(ui, "##pose-sound-list", width, 38.0, count, 10, || {
            let inner = ui.content_region_avail()[0];
            let mut last: Option<String> = None;
            for (id, name) in &shown {
                let f = folder(name);
                if last.as_deref() != Some(f.as_str()) {
                    theme::list_caption(ui, if f.is_empty() { "Sounds" } else { &f });
                    last = Some(f);
                }
                let short = name.rsplit(['\\', '/']).next().unwrap_or(name);
                let item = crate::ui::kit::menu::rich::MenuItem::new((), format!("pose-sound-{:x}", id.0), icon::SOUND, short, name.clone())
                    .current(on == Some(*id));
                if crate::ui::kit::menu::rich::rich_row(ui, &item, inner) {
                    picked = Some(*id);
                }
            }
        });
        false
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
