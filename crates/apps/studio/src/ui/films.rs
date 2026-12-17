//! Films & Screenshots (docs/apps/studio/films.md): the browser of the
//! owner's films and screenshots, the film player and the screenshot
//! viewer. Each is one large picture or grid with a clean inspector at the
//! right; the document is `app::films`. A film's inspector lists its saved
//! clips (Theater's ranges): a click plays one, and the player marks new ones.
//!
//! ```text
//! +--------------------------------------------------------+------------+
//! | Films & Screenshots          [Search      ] Newest ▾   | (preview)  |
//! | All 34  Films 24  Screenshots 10                       | Lockout    |
//! | TODAY                                                  | [Watch]    |
//! | +--------+ +--------+ +--------+ +--------+            | Map   ...  |
//! | | thumb  | |        | |        | |        |            | Players    |
//! | +--------+ +--------+ +--------+ +--------+            | Reveal Del |
//! +--------------------------------------------------------+------------+
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui};

use super::controls::{self, MenuItem, MenuRow};
use super::game_view::GameViewUi;
use super::map_list::MapListUi;
use crate::app::App;
use crate::app::films::{
    self, CameraRequest, Clip, ClipRow, FilmOp, FilmRow, Item, Kind, Phase, ShotRow, Sort, ViewState,
};
use crate::app::map_pack::Picture;
use crate::theme::{self, Face, Fonts, Press, icon};
use crate::viewport::Gpu;
use agent_proto::theater::CameraMode;

/// The inspector's width, in points.
const INSPECTOR_W: f32 = 360.0;
/// The gap between the picture or grid and the inspector.
const GAP: f32 = 16.0;
/// The page's margin.
const MARGIN: f32 = 20.0;
/// A card's narrowest width.
const CARD_MIN_W: f32 = 236.0;
const CARD_GAP: f32 = 14.0;
/// The transport's height under the player's picture.
const TRANSPORT_H: f32 = 96.0;
/// The browser's title.
const TITLE: &str = "Films & Screenshots";
/// The browser's search box at its widest.
const SEARCH_W: f32 = 260.0;
/// The kinds' top under the browser's head, while the search shares the
/// title's row.
const KINDS_DY: f32 = 52.0;
use theme::STAGE;

/// What the window keeps between frames.
#[derive(Default)]
pub struct FilmsUi {
    /// The viewer's pan drag: the pointer when it began and the pan then.
    pan_drag: Option<([f32; 2], [f32; 2])>,
    /// The timeline's scrub: the fraction under the pointer while dragged.
    scrub: Option<f32>,
    /// The free camera's look and move not sent yet, and when it last went.
    free: ([f32; 2], [f32; 3], Option<Instant>),
    /// The full picture on the GPU, by path, so another frees it.
    full: Option<PathBuf>,
    /// The clip in being marked: the film and its tick.
    mark_in: Option<(PathBuf, u64)>,
    /// The clip being renamed (its root and range) and the title typed.
    renaming: Option<(PathBuf, Clip, String)>,
}

/// Draw Films & Screenshots' `kind:rest` page.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    gpu: &mut Gpu<'_>,
    st: &mut FilmsUi,
    pictures: &mut MapListUi,
    game_view: &mut GameViewUi,
    fonts: &Fonts,
    kind: &str,
    rest: &str,
) {
    if !app.films.scanned && !app.films.scanning() {
        let root = app.data_root();
        app.films.rescan(&root);
    }
    match kind {
        films::FILM => player(ui, app, gpu, st, pictures, game_view, fonts, Path::new(rest)),
        films::SHOT => viewer(ui, app, gpu, st, pictures, fonts, Path::new(rest)),
        _ => browser(ui, app, gpu, st, pictures, fonts),
    }
    confirm_watch(ui, app);
}

fn confirm_watch(ui: &Ui, app: &mut App) {
    const ASK: &str = "Stop the running game?###film-stop-game";
    let Some((path, session)) = app.films.confirm_watch.clone() else { return };
    if !ui.is_popup_open(ASK) {
        ui.open_popup(ASK);
    }
    let Some(_dialog) = controls::auto_dialog(ui, ASK, None) else { return };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + controls::dialog_width(ui, 390.0));
    ui.text(format!("Watch {name}?"));
    ui.text_disabled("ick will stop the current game and start the film. You will lose the live session.");
    drop(wrap);
    let (cancel, watch) = controls::action_group(ui, |row| {
        (row.ghost("Cancel", "film-cancel"), row.button("Stop game and watch", theme::ButtonKind::Danger))
    });
    if cancel || ui.is_key_pressed(Key::Escape) {
        app.films.confirm_watch = None;
        ui.close_current_popup();
    } else if watch {
        app.request_film(&path, Some(session));
        ui.close_current_popup();
    }
}

// ---- Shared pieces ----

/// The page's inner rectangle: the window's room less the margin.
fn page(ui: &Ui) -> ([f32; 2], [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = ui.content_region_avail();
    ([x + MARGIN - 8.0, y + MARGIN - 12.0], [(w - 2.0 * MARGIN + 16.0).max(200.0), (h - MARGIN + 4.0).max(200.0)])
}

/// A child pane at `at` of `size`, with no padding of its own unless `pad`.
fn pane(ui: &Ui, id: &str, at: [f32; 2], size: [f32; 2], pad: f32, scroll: bool, body: impl FnOnce()) {
    let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([pad, pad]));
    let mut flags = dear_imgui_rs::WindowFlags::empty();
    if !scroll {
        flags |= dear_imgui_rs::WindowFlags::NO_SCROLLBAR | dear_imgui_rs::WindowFlags::NO_SCROLL_WITH_MOUSE;
    }
    let child_flags = if pad > 0.0 { dear_imgui_rs::ChildFlags::ALWAYS_USE_WINDOW_PADDING } else { dear_imgui_rs::ChildFlags::NONE };
    theme::placed_pane(ui, id, at, size, flags, child_flags, body);
}

/// A label and its value on one line of the inspector, the value right
/// aligned and cut to fit.
fn fact(ui: &Ui, label: &str, value: &str) {
    let width = ui.content_region_avail()[0];
    let [x, y] = ui.cursor_screen_pos();
    let line = ui.text_line_height();
    ui.dummy([width, line + 6.0]);
    let dl = ui.get_window_draw_list();
    dl.add_text([x, y + 3.0], theme::DIM, label);
    let room = width - ui.calc_text_size(label)[0] - 16.0;
    let shown = theme::fit_middle(ui, value, room.max(20.0));
    let w = ui.calc_text_size(&shown)[0];
    dl.add_text([x + width - w, y + 3.0], theme::TEXT, &shown);
    drop(dl);
    if shown != value && ui.is_item_hovered() {
        ui.set_item_tooltip(value);
    }
}

/// A section label of the inspector: small, faint, with room above.
fn section(ui: &Ui, fonts: &Fonts, label: &str) {
    ui.dummy([1.0, 10.0]);
    let _font = ui.push_font(fonts.caption);
    ui.text_colored(theme::FAINT, label.to_uppercase());
    ui.dummy([1.0, 2.0]);
}

/// The texture of a decoded picture, uploaded once under `key`.
fn texture(gpu: &mut Gpu<'_>, pictures: &mut MapListUi, key: &str, pic: &Arc<Picture>) -> Option<TextureId> {
    pictures.picture(gpu, key, pic)
}

/// `pic` filling `a`..`b`, cropped to the box's aspect (a cover fit).
fn cover(ui: &Ui, texture: TextureId, pic: [u32; 2], a: [f32; 2], b: [f32; 2], tint: [f32; 4]) {
    let (bw, bh) = (b[0] - a[0], b[1] - a[1]);
    let (pw, ph) = (pic[0].max(1) as f32, pic[1].max(1) as f32);
    let (box_aspect, pic_aspect) = (bw / bh.max(1.0), pw / ph);
    let (uv0, uv1) = if pic_aspect > box_aspect {
        let keep = box_aspect / pic_aspect;
        ([(1.0 - keep) * 0.5, 0.0], [(1.0 + keep) * 0.5, 1.0])
    } else {
        let keep = pic_aspect / box_aspect;
        ([0.0, (1.0 - keep) * 0.5], [1.0, (1.0 + keep) * 0.5])
    };
    ui.get_window_draw_list().add_image_rounded(texture, a, b, uv0, uv1, tint, theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
}

/// A poster for a film with no picture: a dark wash in the map's own tint
/// with the play mark.
fn poster(ui: &Ui, a: [f32; 2], b: [f32; 2], seed: &str, rounding: f32) {
    let hash = seed.bytes().fold(2166136261u32, |h, c| (h ^ u32::from(c)).wrapping_mul(16777619));
    let hue = (hash % 360) as f32 / 360.0;
    let top = hsv(hue, 0.35, 0.30);
    let bottom = hsv((hue + 0.08) % 1.0, 0.45, 0.14);
    let dl = ui.get_window_draw_list();
    let rounding = theme::container_r(rounding);
    dl.add_rect(a, b, bottom).rounding(rounding).filled(true).build();
    dl.add_rect_filled_multicolor([a[0], a[1] + rounding], [b[0], b[1] - rounding], top, top, bottom, bottom);
    let c = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let r = ((b[1] - a[1]) * 0.16).clamp(10.0, 40.0);
    dl.add_circle(c, r, theme::white(0.14)).filled(true).build();
    play_mark(&dl, c, r * 0.5, theme::white(0.85));
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 4] {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [r, g, b, 1.0]
}

/// The play triangle, centred at `c`, `r` from its centre to its tip.
fn play_mark(dl: &dear_imgui_rs::DrawListMut<'_>, c: [f32; 2], r: f32, colour: [f32; 4]) {
    let x = c[0] - r * 0.4;
    dl.add_triangle([x, c[1] - r], [x, c[1] + r], [x + r * 1.6, c[1]], colour).filled(true).build();
}

/// The pause bars, centred at `c`, `r` half their height.
fn pause_mark(dl: &dear_imgui_rs::DrawListMut<'_>, c: [f32; 2], r: f32, colour: [f32; 4]) {
    let w = r * 0.55;
    let gap = r * 0.45;
    for x in [c[0] - gap - w, c[0] + gap] {
        dl.add_rect([x, c[1] - r], [x + w, c[1] + r], colour).rounding(1.5).filled(true).build();
    }
}

/// A pill of caption text over a picture (a duration, a size).
fn pill(ui: &Ui, fonts: &Fonts, right_bottom: [f32; 2], text: &str) {
    let _font = ui.push_font(fonts.caption);
    let [w, h] = ui.calc_text_size(text);
    let a = [right_bottom[0] - w - 12.0, right_bottom[1] - h - 6.0];
    let dl = ui.get_window_draw_list();
    dl.add_rect(a, right_bottom, theme::black(0.72)).rounding(theme::pill_r(4.0, h + 6.0)).filled(true).build();
    dl.add_text([a[0] + 6.0, a[1] + 3.0], theme::white(0.95), text);
}

/// A transport button: a bare face with a drawn mark. Whether it was
/// clicked.
fn mark_button(ui: &Ui, id: &str, size: f32, tip: &str, mark: impl FnOnce(&dear_imgui_rs::DrawListMut<'_>, [f32; 2], [f32; 4]), primary: bool) -> bool {
    let (clicked, hovered, held) = theme::press_box(ui, &format!("##{id}"), [size, size]);
    let a = ui.item_rect_min();
    let b = [a[0] + size, a[1] + size];
    let dl = theme::paint();
    let face = if primary { Face::Primary } else { Face::Bare };
    theme::paint_face(&dl, a, b, face, Press { selected: false, hovered, held });
    let c = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    mark(&ui.get_window_draw_list(), c, if primary { theme::TEXT } else { theme::DIM });
    if hovered {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// Text in `colour`, wrapped at the window's edge.
fn wrapped(ui: &Ui, colour: [f32; 4], text: &str) {
    let _c = ui.push_style_color(dear_imgui_rs::StyleColor::Text, colour);
    ui.text_wrapped(text);
}

fn team_colour(team: i32) -> [f32; 4] {
    let [r, g, b] = theme::team_color(i64::from(team));
    [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0]
}

/// Show `path` in the Finder.
fn reveal(app: &mut App, path: &Path) {
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(not(target_os = "macos"))]
    let spawned = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
    if let Err(e) = spawned {
        app.films.notice = Some(format!("Reveal in Finder: {e}"));
    }
}

/// The delete line: Delete… then, once asked, the question and its two
/// answers in place.
fn delete_row(ui: &Ui, app: &mut App, fonts: &Fonts, path: &Path, what: &str, after: impl FnOnce(&mut App)) {
    let asked = app.films.confirm_delete.as_deref() == Some(path);
    if !asked {
        if controls::action(ui, "Reveal in Finder", "films-reveal") {
            reveal(app, path);
        }
        ui.same_line();
        if theme::button(ui, &format!("Delete {what}\u{2026}###films-delete"), theme::ButtonKind::Danger) {
            app.films.confirm_delete = Some(path.to_owned());
        }
        return;
    }
    let width = ui.content_region_avail()[0];
    let [x, y] = ui.cursor_screen_pos();
    let h = 96.0;
    {
        let dl = ui.get_window_draw_list();
        dl.add_rect([x, y], [x + width, y + h], theme::faded(theme::ERROR, 0.10)).rounding(theme::container_r(6.0)).filled(true).build();
        dl.add_rect([x, y], [x + width, y + h], theme::faded(theme::ERROR, 0.55)).rounding(theme::container_r(6.0)).build();
    }
    ui.set_cursor_screen_pos([x + 12.0, y + 10.0]);
    ui.text(format!("Delete this {what}?"));
    ui.set_cursor_screen_pos([x + 12.0, ui.cursor_screen_pos()[1]]);
    {
        let _font = ui.push_font(fonts.caption);
        let line = if what == "film" { "Its stats go with it. This can't be undone." } else { "This can't be undone." };
        ui.text_colored(theme::DIM, line);
    }
    ui.set_cursor_screen_pos([x + 12.0, y + h - theme::control_h() - 10.0]);
    if theme::button(ui, &format!("Delete {what}###films-delete-yes"), theme::ButtonKind::Danger) {
        match app.films.delete(path) {
            Ok(()) => {
                app.films.notice = Some(format!("Deleted {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                after(app);
            }
            Err(why) => app.films.notice = Some(why),
        }
    }
    ui.same_line();
    if controls::action(ui, "Keep", "films-delete-no") {
        app.films.confirm_delete = None;
    }
    ui.set_cursor_screen_pos([x, y + h + 8.0]);
}

/// The notice line, when there is one.
fn notice(ui: &Ui, app: &App, fonts: &Fonts) {
    if let Some(n) = &app.films.notice {
        let _font = ui.push_font(fonts.caption);
        ui.text_colored(theme::DIM, n);
    }
}

/// The picture of a film: a screenshot taken from it, else the map's card.
fn film_picture(app: &mut App, film: &FilmRow) -> Option<(String, Arc<Picture>)> {
    let from_shot = app
        .films
        .shots
        .iter()
        .find(|s| s.meta.film.as_deref() == Some(film.path.to_string_lossy().as_ref()))
        .map(|s| s.path.clone());
    if let Some(shot) = from_shot
        && let Some(Ok(pic)) = app.films.pictures.get(&shot, true)
    {
        return Some((format!("films-thumb-{}", shot.display()), pic.clone()));
    }
    let card = app.halo2_card(&film.map)?.picture.clone()?;
    Some((format!("films-map-{}", film.map), card))
}

fn map_name(app: &App, map: &str) -> Option<String> {
    app.halo2_card(map).map(|c| c.name.clone()).filter(|n| !n.is_empty())
}

fn film_title(app: &App, film: &FilmRow) -> String {
    film.map_title(map_name(app, &film.map).as_deref())
}

fn shot_title(app: &App, shot: &ShotRow) -> String {
    match &shot.meta.map {
        Some(map) => map_name(app, map).unwrap_or_else(|| films::title_words(map)),
        None => "Screenshot".into(),
    }
}

fn players_line(n: usize) -> String {
    match n {
        0 => "No players".into(),
        1 => "1 player".into(),
        n => format!("{n} players"),
    }
}

fn time_of_day(ms: u64) -> String {
    let (_, _, _, h, m) = films::local_time(ms);
    format!("{h:02}:{m:02}")
}

// ---- The browser ----

fn browser(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FilmsUi, pictures: &mut MapListUi, fonts: &Fonts) {
    let (at, size) = page(ui);
    // With nothing listed there is nothing to pick: the grid's empty state
    // takes the whole width, and no inspector asks for a selection.
    let listed = !app.films.items().is_empty();
    let grid_w = if listed { size[0] - INSPECTOR_W - GAP } else { size[0] };
    // The head: title and counts at the left, search and order at the right.
    ui.set_cursor_screen_pos(at);
    theme::title(ui, fonts, TITLE);
    let [films_n, shots_n] = [app.films.films.len(), app.films.shots.len()];
    let roots = app
        .films
        .roots
        .iter()
        .filter_map(|r| r.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect::<Vec<_>>()
        .join(", ");
    let counts = format!(
        "{} \u{b7} {} \u{b7} from {}",
        match films_n { 1 => "1 film".into(), n => format!("{n} films") },
        match shots_n { 1 => "1 screenshot".into(), n => format!("{n} screenshots") },
        if roots.is_empty() { "no data root".into() } else { roots },
    );
    ui.set_cursor_screen_pos([at[0], ui.cursor_screen_pos()[1]]);
    theme::caption(ui, fonts, &counts, None);
    let counts_bottom = ui.item_rect_max()[1];
    // Search and order share the title's row only while they clear the
    // wider of the title and the counts; else they take a row under the
    // counts and the kinds start after them.
    let space = theme::space();
    let sort = app.films.sort;
    let sort_w = controls::menu_width(ui, sort.name());
    let head_w = {
        let _title = ui.push_font(fonts.title);
        ui.calc_text_size(TITLE)[0]
    }
    .max({
        let _caption = ui.push_font(fonts.caption);
        ui.calc_text_size(&counts)[0]
    });
    let (search_w, group_at) = head_group(at, grid_w, head_w, sort_w, counts_bottom, space.section_gap);
    ui.set_cursor_screen_pos(group_at);
    theme::search(ui, "films-search", "Search map, player, game type", &mut app.films.search, search_w);
    ui.same_line();
    let picked = controls::rich_menu(ui, sort.name(), "films-sort", "The order of the films and screenshots", || {
        Sort::ALL
            .iter()
            .map(|s| {
                let (icon, line) = match s {
                    Sort::Newest => (icon::LOG, "The latest game or picture first"),
                    Sort::Oldest => (icon::LOG, "The earliest first"),
                    Sort::Largest => (icon::DRIVE, "The most disk space first"),
                    Sort::Longest => (icon::RUN, "The longest film first"),
                    Sort::Map => (icon::MAP, "Grouped by map, newest first in each"),
                };
                MenuItem::new(*s, format!("films-sort-{}", s.id()), icon, s.name(), line).current(*s == sort).row()
            })
            .collect::<Vec<MenuRow<Sort>>>()
    });
    if let Some(s) = picked {
        app.films.sort = s;
    }
    // The kinds, under the title (and the search, when it stacked).
    let kinds_y = (at[1] + KINDS_DY).max(group_at[1] + theme::control_h() + space.section_gap);
    ui.set_cursor_screen_pos([at[0], kinds_y]);
    let [all, f, s] = app.films.counts();
    let c = app.films.clips.len();
    let labels = [format!("All  {all}"), format!("Films  {f}"), format!("Screenshots  {s}"), format!("Clips  {c}")];
    let options: Vec<&str> = labels.iter().map(String::as_str).collect();
    let selected = Kind::ALL.iter().position(|k| *k == app.films.kind).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &options, "films-kind", selected) {
        app.films.kind = Kind::ALL[i];
    }
    ui.same_line_with_spacing(0.0, 16.0);
    if app.films.scanning() {
        controls::readout(ui, "Reading\u{2026}", None);
    } else if controls::ghost(ui, "Refresh", "films-refresh") {
        let root = app.data_root();
        app.films.rescan(&root);
    }

    let body_y = kinds_y + theme::control_h() + space.section_gap;
    let body_h = at[1] + size[1] - body_y;
    let items: Vec<OwnedItem> = app.films.items().into_iter().map(OwnedItem::of).collect();
    pane(ui, "##films-grid", [at[0], body_y], [grid_w, body_h], 0.0, true, || {
        grid(ui, app, gpu, pictures, fonts, &items, grid_w);
    });
    if !listed || items.is_empty() {
        return;
    }
    let insp_at = [at[0] + grid_w + GAP, at[1]];
    let insp_size = [INSPECTOR_W, size[1]];
    ui.set_cursor_screen_pos(insp_at);
    theme::panel_rect(insp_at, insp_size, false);
    pane(ui, "##films-inspector", insp_at, insp_size, 16.0, true, || {
        let selected = app.films.selected.clone();
        let item = selected.as_deref().and_then(|p| items.iter().find(|i| i.path() == p));
        match item {
            Some(OwnedItem::Film(film)) => film_inspector(ui, app, gpu, st, pictures, fonts, film),
            Some(OwnedItem::Shot(shot)) => shot_inspector(ui, app, gpu, pictures, fonts, shot, true),
            None => {
                theme::empty_state(
                    ui,
                    icon::IMAGE,
                    "Nothing selected",
                    "Pick a film to watch it, or a screenshot to look at it closely.",
                );
            }
        }
    });
}

/// The search box's width and where the search-and-order group starts:
/// at the head's right while the group clears the wider of the title and
/// the counts (`head_w`) by `gap`, else at the left under the counts, the
/// search no wider than the row leaves it. `sort_w` is the order menu with
/// the spacing before it.
fn head_group(at: [f32; 2], grid_w: f32, head_w: f32, sort_w: f32, counts_bottom: f32, gap: f32) -> (f32, [f32; 2]) {
    let group_w = SEARCH_W + sort_w;
    if head_w + gap + group_w <= grid_w {
        (SEARCH_W, [at[0] + grid_w - group_w, at[1] + 4.0])
    } else {
        (SEARCH_W.min(grid_w - sort_w).max(1.0), [at[0], counts_bottom + gap])
    }
}

#[cfg(test)]
mod head_tests {
    use super::*;

    #[test]
    fn the_search_moves_under_the_counts_before_it_covers_the_title() {
        // Room: at the head's right, on the title's row.
        let (w, at) = head_group([10.0, 20.0], 900.0, 300.0, 100.0, 60.0, 14.0);
        assert_eq!((w, at), (SEARCH_W, [10.0 + 900.0 - SEARCH_W - 100.0, 24.0]));
        // A 900-point window's grid: under the counts, from the left.
        let (w, at) = head_group([10.0, 20.0], 480.0, 300.0, 100.0, 60.0, 14.0);
        assert_eq!((w, at), (SEARCH_W, [10.0, 74.0]));
        // Narrower than the group: the search gives way, the order stays whole.
        let (w, _) = head_group([0.0, 0.0], 300.0, 300.0, 100.0, 60.0, 14.0);
        assert_eq!(w, 200.0);
    }
}

/// A row, owned for the frame (the document is changed while it is drawn).
#[derive(Clone)]
enum OwnedItem {
    Film(FilmRow),
    Shot(ShotRow),
}

impl OwnedItem {
    fn of(item: Item<'_>) -> Self {
        match item {
            Item::Film(f) => OwnedItem::Film(f.clone()),
            Item::Shot(s) => OwnedItem::Shot(s.clone()),
        }
    }
    fn path(&self) -> &Path {
        match self {
            OwnedItem::Film(f) => &f.path,
            OwnedItem::Shot(s) => &s.path,
        }
    }
    fn time_ms(&self) -> u64 {
        match self {
            OwnedItem::Film(f) => f.started_ms,
            OwnedItem::Shot(s) => s.taken_ms,
        }
    }
}

fn grid(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, fonts: &Fonts, items: &[OwnedItem], width: f32) {
    if items.is_empty() {
        let (title, hint) = if !app.films.scanned {
            ("Reading your films", "Films and screenshots are listed from every data root.")
        } else if !app.films.search.is_empty() {
            ("No match", "Nothing matches the search: try a map, a player or a game type.")
        } else if app.films.kind == Kind::Clips {
            ("No clips yet", "Open a film, mark an in, play to the out, then Save clip. Theater's saved clips list here too.")
        } else {
            ("No films or screenshots yet", "Games you play are recorded into the data root's films folder; screenshots go to its screenshots folder.")
        };
        theme::empty_state(ui, icon::IMAGE, title, hint);
        return;
    }
    let width = width - 14.0;
    let cols = (((width + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor() as usize).max(1);
    let card_w = ((width - CARD_GAP * (cols as f32 - 1.0)) / cols as f32).floor();
    let thumb_h = (card_w * 9.0 / 16.0).round();
    let card_h = thumb_h + 58.0;
    let now = films::now_ms();
    let by_day = matches!(app.films.sort, Sort::Newest | Sort::Oldest);
    let mut heading: Option<String> = None;
    let mut col = 0usize;
    let origin_x = ui.cursor_screen_pos()[0];
    for (i, item) in items.iter().enumerate() {
        if by_day {
            let day = films::day_heading(item.time_ms(), now);
            if heading.as_deref() != Some(day.as_str()) {
                if col != 0 {
                    ui.new_line();
                }
                col = 0;
                ui.dummy([1.0, if heading.is_some() { 10.0 } else { 0.0 }]);
                let _font = ui.push_font(fonts.medium);
                ui.text_colored(theme::DIM, &day);
                ui.dummy([1.0, 4.0]);
                heading = Some(day);
            }
        }
        if col > 0 {
            ui.same_line_with_spacing(0.0, CARD_GAP);
        } else {
            let y = ui.cursor_screen_pos()[1];
            ui.set_cursor_screen_pos([origin_x, y]);
        }
        card(ui, app, gpu, pictures, fonts, item, [card_w, card_h], thumb_h, i);
        col += 1;
        if col == cols {
            col = 0;
            ui.dummy([1.0, CARD_GAP - ui.clone_style().item_spacing()[1]]);
        }
    }
    ui.dummy([1.0, 24.0]);
}

#[allow(clippy::too_many_arguments)]
fn card(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, fonts: &Fonts, item: &OwnedItem, size: [f32; 2], thumb_h: f32, index: usize) {
    let selected = app.films.selected.as_deref() == Some(item.path());
    let (clicked, hovered, held) = theme::press_box(ui, &format!("##films-card-{index}"), size);
    let double = hovered && ui.is_mouse_double_clicked(MouseButton::Left);
    let [x, y] = ui.item_rect_min();
    let (a, b) = ([x, y], [x + size[0], y + size[1]]);
    {
        let dl = theme::paint();
        theme::paint_card_face(&dl, a, b, Face::Bare, Press { selected, hovered, held });
    }
    let (ta, tb) = ([x + 6.0, y + 6.0], [x + size[0] - 6.0, y + 6.0 + thumb_h - 6.0]);
    // The picture.
    let pic = match item {
        OwnedItem::Film(film) => film_picture(app, film),
        OwnedItem::Shot(shot) => match app.films.pictures.get(&shot.path, true) {
            Some(Ok(p)) => Some((format!("films-thumb-{}", shot.path.display()), p.clone())),
            _ => None,
        },
    };
    let tex = pic.as_ref().and_then(|(key, p)| texture(gpu, pictures, key, p).map(|t| (t, [p.width, p.height])));
    match (tex, item) {
        (Some((t, px)), _) => {
            ui.get_window_draw_list().add_rect(ta, tb, STAGE).rounding(theme::container_r(4.0)).filled(true).build();
            cover(ui, t, px, ta, tb, theme::white(1.0));
        }
        (None, OwnedItem::Film(film)) => poster(ui, ta, tb, &film.map, 4.0),
        (None, OwnedItem::Shot(_)) => {
            ui.get_window_draw_list().add_rect(ta, tb, theme::INPUT).rounding(theme::container_r(4.0)).filled(true).build();
        }
    }
    // Over the picture: the kind at the top left, the length or size at the
    // bottom right.
    match item {
        OwnedItem::Film(film) => {
            {
                let dl = ui.get_window_draw_list();
                let c = [ta[0] + 15.0, ta[1] + 15.0];
                dl.add_circle(c, 10.0, theme::black(0.6)).filled(true).build();
                play_mark(&dl, c, 4.5, theme::white(0.95));
            }
            pill(ui, fonts, [tb[0] - 6.0, tb[1] - 6.0], &films::clock(film.seconds()));
        }
        OwnedItem::Shot(shot) => pill(ui, fonts, [tb[0] - 6.0, tb[1] - 6.0], &format!("{}\u{d7}{}", shot.width, shot.height)),
    }
    // The name and the line under it.
    let (title, line) = match item {
        OwnedItem::Film(film) => {
            let mut parts = Vec::new();
            parts.extend(film.game_type.clone());
            parts.push(players_line(film.players.len()));
            match app.films.clips_of(film).len() {
                0 => {}
                1 => parts.push("1 clip".into()),
                n => parts.push(format!("{n} clips")),
            }
            parts.push(time_of_day(film.started_ms));
            (film_title(app, film), parts.join(" \u{b7} "))
        }
        OwnedItem::Shot(shot) => (
            shot_title(app, shot),
            format!("Screenshot \u{b7} {} \u{b7} {}", time_of_day(shot.taken_ms), films::size_line(shot.bytes)),
        ),
    };
    let room = size[0] - 20.0;
    let ty = y + thumb_h + 8.0;
    {
        let _font = ui.push_font(fonts.medium);
        let t = theme::fit(ui, &title, room);
        ui.get_window_draw_list().add_text([x + 10.0, ty], theme::TEXT, &t);
    }
    {
        let _font = ui.push_font(fonts.caption);
        let l = theme::fit(ui, &line, room);
        ui.get_window_draw_list().add_text([x + 10.0, ty + 21.0], theme::DIM, &l);
    }
    if let (true, OwnedItem::Film(film)) = (film_problem(item), item) {
        let _font = ui.push_font(fonts.caption);
        ui.get_window_draw_list().add_text([ta[0] + 30.0, ta[1] + 8.0], theme::WARN, "Unreadable");
        let _ = film;
    }
    let border = if selected { theme::ACCENT } else if hovered { theme::CONTROL_BORDER_HOVER } else { [0.0; 4] };
    if border[3] > 0.0 {
        ui.get_window_draw_list().add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], border).rounding(theme::container_r(theme::CONTROL_R + 2.0)).thickness(if selected { 2.0 } else { 1.0 }).build();
    }
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
    }
    if clicked {
        app.films.selected = Some(item.path().to_owned());
        app.films.confirm_delete = None;
    }
    if double {
        match item {
            OwnedItem::Film(f) => app.dispatch(crate::app::Action::OpenFilm(f.path.clone())),
            OwnedItem::Shot(s) => app.dispatch(crate::app::Action::OpenShot(s.path.clone())),
        }
    }
}

fn film_problem(item: &OwnedItem) -> bool {
    matches!(item, OwnedItem::Film(f) if f.problem.is_some())
}

/// The preview at the inspector's top: 16:9, the inspector's width.
fn preview(ui: &Ui, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, pic: Option<(String, Arc<Picture>)>, seed: &str) {
    let w = ui.content_region_avail()[0];
    let h = (w * 9.0 / 16.0).round();
    let a = ui.cursor_screen_pos();
    let b = [a[0] + w, a[1] + h];
    ui.dummy([w, h]);
    match pic.and_then(|(key, p)| texture(gpu, pictures, &key, &p).map(|t| (t, [p.width, p.height]))) {
        Some((t, px)) => {
            ui.get_window_draw_list().add_rect(a, b, STAGE).rounding(theme::container_r(6.0)).filled(true).build();
            cover(ui, t, px, a, b, theme::white(1.0));
        }
        None => poster(ui, a, b, seed, 6.0),
    }
    ui.dummy([1.0, 6.0]);
}

#[allow(clippy::too_many_arguments)]
fn film_inspector(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FilmsUi, pictures: &mut MapListUi, fonts: &Fonts, film: &FilmRow) {
    let pic = film_picture(app, film);
    preview(ui, gpu, pictures, pic, &film.map);
    theme::title(ui, fonts, &film_title(app, film));
    let mut line = Vec::new();
    line.extend(film.game_type.clone());
    line.push(films::date_line(film.started_ms));
    theme::caption(ui, fonts, &line.join(" \u{b7} "), None);
    ui.dummy([1.0, 8.0]);
    let off = film.problem.as_deref().map(|_| "This film's header could not be read");
    let width = ui.content_region_avail()[0];
    // A film this machine's game cannot replay has no Watch: the reason
    // stands in its place.
    if let Some(why) = &film.retired {
        let _font = ui.push_font(fonts.caption);
        wrapped(ui, theme::WARN, why);
    } else {
        let _w = WidthGuard::new(ui, width);
        if controls::primary_action_off(ui, "Watch film", "films-watch", off) {
            app.dispatch(crate::app::Action::OpenFilm(film.path.clone()));
        }
    }
    if let Some(why) = &film.problem {
        let _font = ui.push_font(fonts.caption);
        wrapped(ui, theme::WARN, why);
    }
    section(ui, fonts, "Game");
    fact(ui, "Map", &film_title(app, film));
    fact(ui, "Game type", film.game_type.as_deref().unwrap_or("Unknown"));
    if !film.variant.is_empty() {
        fact(ui, "Variant", &film.variant);
    }
    fact(ui, "Length", &films::clock(film.seconds()));
    fact(ui, "Recorded", &films::date_line(film.started_ms));
    if !film.players.is_empty() {
        section(ui, fonts, &players_line(film.players.len()));
        let mut players = film.players.clone();
        players.sort_by(|a, b| b.score.cmp(&a.score).then(a.name.cmp(&b.name)));
        for p in players.iter().take(16) {
            player_line(ui, &p.name, p.team, Some(p.score), false);
        }
    }
    clips_section(ui, app, st, fonts, film, false);
    section(ui, fonts, "File");
    fact(ui, "Size", &films::size_line(film.bytes));
    fact(ui, "Data root", &film.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    fact(ui, "Name", &film.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    ui.dummy([1.0, 10.0]);
    delete_row(ui, app, fonts, &film.path, "film", |_| {});
    notice(ui, app, fonts);
}

// ---- Clips ----

/// The film's saved clips (Theater's list for its data root): each plays
/// its range, and is renamed or deleted in place. In the player, Mark in
/// and Save clip make one from the film's current tick.
fn clips_section(ui: &Ui, app: &mut App, st: &mut FilmsUi, fonts: &Fonts, film: &FilmRow, in_player: bool) {
    let clips: Vec<ClipRow> = app.films.clips_of(film).into_iter().cloned().collect();
    section(ui, fonts, &match clips.len() {
        1 => "1 clip".to_owned(),
        n => format!("{n} clips"),
    });
    let player = &app.films.player;
    let playing = player.clip.clone().filter(|_| player.film.as_ref().is_some_and(|f| f.path == film.path));
    if in_player {
        if let Some(clip) = &playing {
            let live = app.films.player.phase == Phase::Playing;
            let not_live = (!live).then_some("Play the film first");
            if controls::action_off(ui, "Replay clip", "films-clip-replay", not_live) {
                for op in app.films.player.replay_clip() {
                    app.film_op(op);
                }
            }
            ui.same_line();
            if controls::ghost(ui, "Whole film", "films-clip-clear") {
                app.films.player.clip = None;
            }
            let _font = ui.push_font(fonts.caption);
            let line = if clip.ended { format!("{} ended at its out", clip.title) } else { format!("Playing {}", clip.title) };
            ui.text_colored(theme::DIM, line);
        }
        mark_row(ui, app, st, fonts, film);
    }
    if clips.is_empty() {
        let _font = ui.push_font(fonts.caption);
        let hint = if in_player {
            "Mark an in, play to the out, then Save clip. Theater's Clips tab lists it too."
        } else {
            "No saved clips. Clips saved in Theater or in the player list here."
        };
        wrapped(ui, theme::DIM, hint);
        return;
    }
    for (i, clip) in clips.iter().enumerate() {
        clip_row(ui, app, st, fonts, clip, i, playing.as_ref());
    }
}

/// Mark in at the film's tick, then Save clip at a later one.
fn mark_row(ui: &Ui, app: &mut App, st: &mut FilmsUi, fonts: &Fonts, film: &FilmRow) {
    let player = &app.films.player;
    let live = player.phase == Phase::Playing;
    let (tick, _) = player.position();
    let tps = f64::from(player.tps().max(1));
    let mark = st.mark_in.clone().filter(|(p, _)| *p == film.path).map(|(_, t)| t);
    let not_live = (!live).then_some("Play the film first");
    if controls::action_off(ui, "Mark in", "films-clip-in", not_live) {
        st.mark_in = Some((film.path.clone(), tick));
    }
    ui.same_line();
    let save_off = not_live.or(match mark {
        None => Some("Mark an in first"),
        Some(from) if from >= tick => Some("Play past the in, then save"),
        Some(_) => None,
    });
    if controls::action_off(ui, "Save clip", "films-clip-save", save_off)
        && let Some(from) = mark
    {
        match app.films.add_clip(&film.path, from, tick, None) {
            Ok(row) => {
                app.films.notice = Some(format!("Saved {}", row.title()));
                st.mark_in = None;
            }
            Err(why) => app.films.notice = Some(why),
        }
    }
    if let Some(from) = mark {
        let _font = ui.push_font(fonts.caption);
        ui.text_colored(theme::DIM, format!("In at {}", films::clock(from as f64 / tps)));
    }
}

/// One clip: its title and range (a click plays it), with Rename and
/// Delete; renaming and deleting happen in place.
#[allow(clippy::too_many_arguments)]
fn clip_row(ui: &Ui, app: &mut App, st: &mut FilmsUi, fonts: &Fonts, clip: &ClipRow, i: usize, playing: Option<&films::ClipPlay>) {
    let tps = f64::from(clip.tps.max(1));
    let range = format!(
        "{} \u{2013} {} \u{b7} {}",
        films::clock(clip.clip.from_tick as f64 / tps),
        films::clock(clip.clip.to_tick as f64 / tps),
        films::clock(clip.seconds()),
    );
    let is_playing = playing.is_some_and(|p| clip.is(&p.root, &p.clip));
    // Renaming: the title field in place of the row.
    if let Some((_, _, text)) = st.renaming.as_mut().filter(|(r, c, _)| clip.is(r, c)) {
        ui.set_next_item_width(ui.content_region_avail()[0]);
        let enter = ui.input_text(format!("##films-clip-title-{i}"), text).hint("Clip title").enter_returns_true(true).build();
        let typed = text.clone();
        let save = controls::action(ui, "Save", &format!("films-clip-rename-yes-{i}"));
        ui.same_line();
        let cancel = controls::ghost(ui, "Cancel", &format!("films-clip-rename-no-{i}")) || ui.is_key_pressed(Key::Escape);
        if enter || save {
            match app.films.rename_clip(&clip.root, &clip.clip, &typed) {
                Ok(row) => {
                    app.films.notice = Some(format!("Renamed to {}", row.title()));
                    st.renaming = None;
                }
                Err(why) => app.films.notice = Some(why),
            }
        } else if cancel {
            st.renaming = None;
        }
        return;
    }
    let width = ui.content_region_avail()[0];
    let h = 44.0;
    let (clicked, hovered, held) = theme::press_box(ui, &format!("##films-clip-{i}"), [width, h]);
    let [x, y] = ui.item_rect_min();
    if is_playing || hovered {
        let dl = theme::paint();
        theme::paint_face(&dl, [x, y], [x + width, y + h], Face::Bare, Press { selected: is_playing, hovered, held });
    }
    {
        let dl = ui.get_window_draw_list();
        let c = [x + 14.0, y + h * 0.5];
        play_mark(&dl, c, 5.0, if clip.problem.is_some() { theme::FAINT } else { theme::DIM });
        let room = width - 40.0;
        let title = theme::fit(ui, &clip.title(), room);
        dl.add_text([x + 30.0, y + 5.0], if clip.problem.is_some() { theme::DIM } else { theme::TEXT }, &title);
        let _font = ui.push_font(fonts.caption);
        let line = match (&clip.problem, is_playing) {
            (Some(_), _) => format!("{range} \u{b7} can't play"),
            (None, true) if playing.is_some_and(|p| p.ended) => format!("{range} \u{b7} ended"),
            (None, true) => format!("{range} \u{b7} playing"),
            (None, false) => range.clone(),
        };
        let line = theme::fit(ui, &line, room);
        dl.add_text([x + 30.0, y + 24.0], if clip.problem.is_some() { theme::WARN } else { theme::DIM }, &line);
        if is_playing {
            dl.add_rect([x, y + 4.0], [x + 2.0, y + h - 4.0], theme::ACCENT).filled(true).build();
        }
    }
    if hovered {
        ui.set_item_tooltip(clip.problem.as_deref().unwrap_or("Play this clip: the film seeks to its in and pauses at its out"));
    }
    if clicked && let Err(why) = app.open_clip(clip) {
        app.films.notice = Some(why);
    }
    // Rename and Delete, under the row; Delete asks first.
    let asked = app.films.confirm_clip_delete.as_ref().is_some_and(|(r, c)| clip.is(r, c));
    if asked {
        {
            let _font = ui.push_font(fonts.caption);
            ui.text_colored(theme::DIM, "Delete this clip? The film stays.");
        }
        if theme::button(ui, &format!("Delete clip###films-clip-delete-yes-{i}"), theme::ButtonKind::Danger) {
            match app.films.delete_clip(&clip.root, &clip.clip) {
                Ok(()) => app.films.notice = Some(format!("Deleted {}", clip.title())),
                Err(why) => app.films.notice = Some(why),
            }
        }
        ui.same_line();
        if controls::ghost(ui, "Keep", &format!("films-clip-delete-no-{i}")) {
            app.films.confirm_clip_delete = None;
        }
        return;
    }
    if controls::ghost(ui, "Rename", &format!("films-clip-rename-{i}")) {
        st.renaming = Some((clip.root.clone(), clip.clip.clone(), clip.title()));
    }
    ui.same_line();
    if controls::ghost(ui, "Delete\u{2026}", &format!("films-clip-delete-{i}")) {
        app.films.confirm_clip_delete = Some((clip.root.clone(), clip.clip.clone()));
    }
}

/// A player's line: the team's dot, the name, the score at the right.
/// Whether it was clicked, when `pickable`.
fn player_line(ui: &Ui, name: &str, team: i32, score: Option<i64>, selected: bool) -> bool {
    let width = ui.content_region_avail()[0];
    let h = 26.0;
    let (clicked, hovered, held) = theme::press_box(ui, &format!("##films-player-{name}"), [width, h]);
    let [x, y] = ui.item_rect_min();
    if selected || hovered {
        let dl = theme::paint();
        theme::paint_face(&dl, [x, y], [x + width, y + h], Face::Bare, Press { selected, hovered, held });
    }
    let dl = ui.get_window_draw_list();
    dl.add_circle([x + 10.0, y + h * 0.5], 4.0, team_colour(team)).filled(true).build();
    let room = width - 70.0;
    let shown = theme::fit(ui, name, room);
    dl.add_text([x + 22.0, y + (h - ui.text_line_height()) * 0.5], theme::TEXT, &shown);
    if let Some(score) = score {
        let s = score.to_string();
        let w = ui.calc_text_size(&s)[0];
        dl.add_text([x + width - w - 8.0, y + (h - ui.text_line_height()) * 0.5], theme::DIM, &s);
    }
    if selected {
        dl.add_rect([x, y + 4.0], [x + 2.0, y + h - 4.0], theme::ACCENT).filled(true).build();
    }
    clicked
}

/// Makes the next button fill `width`.
struct WidthGuard<'a>(#[allow(dead_code)] dear_imgui_rs::StyleStackToken<'a>);

impl<'a> WidthGuard<'a> {
    fn new(ui: &'a Ui, width: f32) -> Self {
        // A button's width is its text's and its padding: pad it out.
        let text = ui.calc_text_size("Watch film")[0];
        let pad = ((width - text) * 0.5).max(8.0);
        WidthGuard(ui.push_style_var(dear_imgui_rs::StyleVar::FramePadding([pad, ui.clone_style().frame_padding()[1]])))
    }
}

fn shot_inspector(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, fonts: &Fonts, shot: &ShotRow, browsing: bool) {
    if browsing {
        let pic = match app.films.pictures.get(&shot.path, true) {
            Some(Ok(p)) => Some((format!("films-thumb-{}", shot.path.display()), p.clone())),
            _ => None,
        };
        preview(ui, gpu, pictures, pic, "screenshot");
    }
    theme::title(ui, fonts, &shot_title(app, shot));
    theme::caption(ui, fonts, &films::date_line(shot.taken_ms), None);
    ui.dummy([1.0, 8.0]);
    let place = match (&shot.meta.map, &shot.meta.camera) {
        (Some(map), Some(pose)) => Some((map.clone(), *pose)),
        _ => None,
    };
    let off = place.is_none().then_some("This screenshot doesn't say its map and camera");
    if browsing {
        if controls::primary_action_off(ui, "Open screenshot", "films-open-shot", None) {
            app.dispatch(crate::app::Action::OpenShot(shot.path.clone()));
        }
        ui.same_line();
        if controls::action_off(ui, "Open level here", "films-level-here", off)
            && let Some((map, pose)) = place
        {
            app.open_level_at(&map, pose);
        }
    } else if controls::primary_action_off(ui, "Open level here", "films-level-here", off)
        && let Some((map, pose)) = place
    {
        app.open_level_at(&map, pose);
    }
    section(ui, fonts, "Picture");
    fact(ui, "Size", &format!("{} \u{d7} {}", shot.width, shot.height));
    fact(ui, "File size", &films::size_line(shot.bytes));
    fact(ui, "Taken", &films::date_line(shot.taken_ms));
    section(ui, fonts, "Where");
    match &shot.meta.map {
        Some(map) => fact(ui, "Map", &shot_title_of(app, map)),
        None => fact(ui, "Map", "Not recorded"),
    }
    match &shot.meta.camera {
        Some(c) => {
            fact(ui, "Position", &format!("{:.2}, {:.2}, {:.2}", c.position[0], c.position[1], c.position[2]));
            fact(ui, "Facing", &format!("{:.0}\u{b0} yaw, {:.0}\u{b0} pitch", c.yaw.to_degrees(), c.pitch.to_degrees()));
            fact(ui, "Field of view", &format!("{:.0}\u{b0}", c.fov));
        }
        None => fact(ui, "Camera", "Not recorded"),
    }
    if let Some(tick) = shot.meta.tick {
        fact(ui, "Tick", &tick.to_string());
    }
    if let Some(film) = shot.meta.film.clone() {
        let name = Path::new(&film).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(film.clone());
        fact(ui, "From film", &name);
        if Path::new(&film).is_file() && controls::action(ui, "Watch its film", "films-shot-film") {
            app.dispatch(crate::app::Action::OpenFilm(PathBuf::from(film)));
        }
    }
    section(ui, fonts, "File");
    fact(ui, "Data root", &shot.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    fact(ui, "Name", &shot.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    ui.dummy([1.0, 10.0]);
    let viewing = !browsing;
    let (prev, next) = app.films.shot_neighbours(&shot.path);
    delete_row(ui, app, fonts, &shot.path, "screenshot", move |app| {
        // The viewer goes on to the next picture, else back to the browser.
        if viewing {
            match next.or(prev) {
                Some(p) => app.dispatch(crate::app::Action::OpenShot(p)),
                None => app.dispatch(crate::app::Action::OpenFilms),
            }
        }
    });
    notice(ui, app, fonts);
}

fn shot_title_of(app: &App, map: &str) -> String {
    map_name(app, map).unwrap_or_else(|| films::title_words(map))
}

/// The page head of the player and the viewer: Back at the left, then the
/// title and its line; `right` draws the controls at the right edge, in
/// `right_w` points.
fn sub_head(ui: &Ui, app: &mut App, fonts: &Fonts, at: [f32; 2], width: f32, title: &str, line: &str, right_w: f32, right: impl FnOnce(&Ui, &mut App)) {
    ui.set_cursor_screen_pos(at);
    if controls::ghost(ui, "\u{2039} All films", "films-back") {
        app.dispatch(crate::app::Action::OpenFilms);
    }
    let back_w = ui.item_rect_size()[0] + 12.0;
    ui.set_cursor_screen_pos([at[0] + back_w, at[1] - 3.0]);
    theme::title(ui, fonts, title);
    ui.set_cursor_screen_pos([at[0] + back_w, ui.cursor_screen_pos()[1] - 2.0]);
    theme::caption(ui, fonts, line, None);
    ui.set_cursor_screen_pos([at[0] + width - right_w, at[1]]);
    right(ui, app);
}

// ---- The player ----

#[allow(clippy::too_many_arguments)]
fn player(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FilmsUi, pictures: &mut MapListUi, game_view: &mut GameViewUi, fonts: &Fonts, path: &Path) {
    let film = match app.films.player.film.clone().filter(|f| f.path == path) {
        Some(f) => f,
        None => {
            // Opened by address (a restored chain): read it, idle.
            let root = path.parent().and_then(Path::parent).unwrap_or(Path::new("")).to_owned();
            let row = app.films.film(path).cloned().unwrap_or_else(|| films::read_film(path, &root));
            app.films.player = films::Player::idle(row.clone(), app.films.player.view_size);
            row
        }
    };
    let (at, size) = page(ui);
    let stage_w = size[0] - INSPECTOR_W - GAP;
    let title = film_title(app, &film);
    let mut line = Vec::new();
    line.extend(film.game_type.clone());
    line.push(films::date_line(film.started_ms));
    line.push(players_line(film.players.len()));
    let phase = app.films.player.phase.clone();
    sub_head(ui, app, fonts, at, stage_w, &title, &line.join(" \u{b7} "), 230.0, |ui, app| {
        let busy = matches!(phase, Phase::Starting | Phase::Playing);
        if busy {
            if controls::action(ui, "Capture screenshot", "films-capture") {
                app.film_op(FilmOp::Screenshot);
            }
            ui.same_line();
            if controls::action(ui, "Stop film", "films-stop") {
                app.film_op(FilmOp::Close);
            }
        } else if controls::primary_action_off(ui, "Play film", "films-start", film.problem.as_deref().map(|_| "This film's header could not be read")) {
            app.dispatch(crate::app::Action::OpenFilm(film.path.clone()));
        }
    });

    // The picture.
    let pic_at = [at[0], at[1] + 52.0];
    let pic_size = [stage_w, size[1] - 52.0 - TRANSPORT_H];
    let scale = ui.io().display_framebuffer_scale();
    app.films.player.view_size = Some(std::array::from_fn(|i| {
        (pic_size[i] * scale[i]).round().clamp(64.0, 8192.0) as u32
    }));
    ui.set_cursor_screen_pos(pic_at);
    stage(ui, app, gpu, st, pictures, game_view, fonts, &film, pic_at, pic_size);
    // The transport under it.
    let tr_at = [at[0], pic_at[1] + pic_size[1] + 12.0];
    transport(ui, app, st, fonts, &film, tr_at, stage_w);
    // The inspector.
    let insp_at = [at[0] + stage_w + GAP, at[1]];
    let insp_size = [INSPECTOR_W, size[1]];
    theme::panel_rect(insp_at, insp_size, false);
    pane(ui, "##films-player-inspector", insp_at, insp_size, 16.0, true, || {
        player_inspector(ui, app, gpu, st, pictures, fonts, &film);
    });
    player_keys(ui, app);
}

#[allow(clippy::too_many_arguments)]
fn stage(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FilmsUi, pictures: &mut MapListUi, game_view: &mut GameViewUi, fonts: &Fonts, film: &FilmRow, at: [f32; 2], size: [f32; 2]) {
    let b = [at[0] + size[0], at[1] + size[1]];
    ui.get_window_draw_list().add_rect(at, b, STAGE).rounding(theme::container_r(8.0)).filled(true).build();
    ui.invisible_button("##films-stage", size);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    // The frame, when the session's picture has one.
    let now = Instant::now();
    let mut drawn = false;
    if let Some(picture) = app.pairing.picture.as_mut() {
        picture.show(now);
        picture.poll(now);
        if let Some(tex) = game_view.upload(picture, gpu) {
            let frame = picture.frame().expect("uploaded frame");
            let (w, h) = (frame.width as f32, frame.height as f32);
            let scale = (size[0] / w).min(size[1] / h);
            let (dw, dh) = (w * scale, h * scale);
            let a = [at[0] + (size[0] - dw) * 0.5, at[1] + (size[1] - dh) * 0.5];
            ui.get_window_draw_list().add_image_rounded(tex, a, [a[0] + dw, a[1] + dh], [0.0, 0.0], [1.0, 1.0], theme::white(1.0), theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
            drawn = true;
        }
    }
    let player = app.films.player.clone();
    if !drawn {
        // The film's own picture, dimmed, while its game starts.
        let pic = film_picture(app, film);
        let tex = pic.and_then(|(key, p)| texture(gpu, pictures, &key, &p).map(|t| (t, [p.width, p.height])));
        match tex {
            Some((t, px)) => cover(ui, t, px, at, b, theme::PICTURE_DIM),
            None => poster(ui, at, b, &film.map, 8.0),
        }
        let (title, hint) = match &player.phase {
            Phase::Idle => ("Ready to play".to_owned(), "Play film starts its game on its own map.".to_owned()),
            Phase::Starting => (
                format!("Starting the film on {}", film_title(app, film)),
                "The game loads the film's map and plays from its first tick.".to_owned(),
            ),
            Phase::Playing => ("Waiting for the game's picture".to_owned(), String::new()),
            Phase::Ended(None) => ("The film stopped".to_owned(), "Play film starts it again.".to_owned()),
            Phase::Ended(Some(why)) => ("The film stopped".to_owned(), why.clone()),
        };
        centre_card(ui, fonts, at, size, &title, &hint, matches!(player.phase, Phase::Starting));
    }
    // A jump being served: what it does and how far along it is.
    if let Some(seek) = player.seeking() {
        let text = seek.line(player.tps());
        let w = (ui.calc_text_size(&text)[0] + 40.0).max(320.0);
        let a = [at[0] + (size[0] - w) * 0.5, at[1] + 18.0];
        let bb = [a[0] + w, a[1] + 54.0];
        let dl = ui.get_window_draw_list();
        dl.add_rect(a, bb, theme::PICTURE_BAR).rounding(theme::container_r(8.0)).filled(true).build();
        dl.add_text([a[0] + 20.0, a[1] + 11.0], theme::TEXT, &text);
        let (ba, bw) = ([a[0] + 20.0, a[1] + 36.0], w - 40.0);
        dl.add_rect(ba, [ba[0] + bw, ba[1] + 4.0], theme::white(0.15)).rounding(theme::pill_r(2.0, 4.0)).filled(true).build();
        dl.add_rect(ba, [ba[0] + bw * seek.progress, ba[1] + 4.0], theme::ACCENT).rounding(theme::pill_r(2.0, 4.0)).filled(true).build();
    }
    // The camera's name at the top left of the picture.
    if drawn && let Some(state) = &player.state {
        let name = match (state.camera, &state.camera_player) {
            (CameraMode::Free | CameraMode::Orbit, _) => "Free camera".to_owned(),
            (CameraMode::Follow, Some(p)) => format!("Following {p}"),
            (CameraMode::FirstPerson, Some(p)) => format!("Through {p}'s eyes"),
            _ => "Film camera".to_owned(),
        };
        let _font = ui.push_font(fonts.caption);
        let w = ui.calc_text_size(&name)[0];
        let dl = ui.get_window_draw_list();
        dl.add_rect([at[0] + 12.0, at[1] + 12.0], [at[0] + 28.0 + w, at[1] + 34.0], theme::black(0.6)).rounding(theme::pill_r(4.0, 22.0)).filled(true).build();
        dl.add_text([at[0] + 20.0, at[1] + 16.0], theme::white(0.92), &name);
    }
    // The free camera: drag to look, W A S D to move, Q and E to rise.
    let free = player.state.as_ref().is_some_and(|s| matches!(s.camera, CameraMode::Free));
    if free && drawn {
        free_camera(ui, app, st, hovered, active);
    }
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) && player.phase == Phase::Playing {
        let paused = player.state.as_ref().is_some_and(|s| s.paused);
        app.film_op(if paused { FilmOp::Play } else { FilmOp::Pause });
    }
}

/// A centred card over the picture: a title, a line under it and, while
/// something runs, a sweeping bar.
fn centre_card(ui: &Ui, fonts: &Fonts, at: [f32; 2], size: [f32; 2], title: &str, hint: &str, busy: bool) {
    let tw = {
        let _f = ui.push_font(fonts.title);
        ui.calc_text_size(title)[0]
    };
    let hw = {
        let _f = ui.push_font(fonts.caption);
        ui.calc_text_size(hint)[0]
    };
    let w = (tw.max(hw) + 56.0).max(360.0);
    let h = if hint.is_empty() { 64.0 } else { 84.0 } + if busy { 14.0 } else { 0.0 };
    let a = [at[0] + (size[0] - w) * 0.5, at[1] + (size[1] - h) * 0.5];
    let b = [a[0] + w, a[1] + h];
    let dl = ui.get_window_draw_list();
    dl.add_rect(a, b, theme::PICTURE_CARD).rounding(theme::container_r(10.0)).filled(true).build();
    dl.add_rect(a, b, theme::white(0.08)).rounding(theme::container_r(10.0)).build();
    {
        let _f = ui.push_font(fonts.title);
        dl.add_text([a[0] + (w - tw) * 0.5, a[1] + 20.0], theme::TEXT, title);
    }
    if !hint.is_empty() {
        let _f = ui.push_font(fonts.caption);
        dl.add_text([a[0] + (w - hw) * 0.5, a[1] + 48.0], theme::DIM, hint);
    }
    if busy {
        let bw = w - 80.0;
        let ba = [a[0] + 40.0, b[1] - 18.0];
        dl.add_rect(ba, [ba[0] + bw, ba[1] + 3.0], theme::white(0.12)).rounding(theme::pill_r(1.5, 3.0)).filled(true).build();
        let t = (ui.time() as f32 * 0.6).fract();
        let seg = bw * 0.28;
        let x0 = ba[0] + (bw + seg) * t - seg;
        let (l, r) = (x0.max(ba[0]), (x0 + seg).min(ba[0] + bw));
        if r > l {
            dl.add_rect([l, ba[1]], [r, ba[1] + 3.0], theme::ACCENT).rounding(theme::pill_r(1.5, 3.0)).filled(true).build();
        }
    }
}

/// The free camera's input over the picture, sent at most 20 times a second.
fn free_camera(ui: &Ui, app: &mut App, st: &mut FilmsUi, hovered: bool, active: bool) {
    let io = ui.io();
    if active && ui.is_mouse_down(MouseButton::Left) {
        let [dx, dy] = io.mouse_delta();
        st.free.0[0] -= dx * 0.005;
        st.free.0[1] -= dy * 0.005;
        ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
    }
    if hovered || active {
        let step = 4.0 * io.delta_time() * if io.key_shift() { 3.0 } else { 1.0 };
        let axis = |pos: Key, neg: Key| f32::from(u8::from(ui.is_key_down(pos))) - f32::from(u8::from(ui.is_key_down(neg)));
        st.free.1[0] += axis(Key::D, Key::A) * step;
        st.free.1[1] += axis(Key::W, Key::S) * step;
        st.free.1[2] += axis(Key::E, Key::Q) * step;
    }
    let due = st.free.2.is_none_or(|t| t.elapsed().as_millis() >= 50);
    if due && (st.free.0 != [0.0; 2] || st.free.1 != [0.0; 3]) {
        let request = CameraRequest { mode: CameraMode::Free, player: None, look: st.free.0, movement: st.free.1 };
        app.film_op(FilmOp::Camera(request));
        st.free = ([0.0; 2], [0.0; 3], Some(Instant::now()));
    }
}

fn transport(ui: &Ui, app: &mut App, st: &mut FilmsUi, fonts: &Fonts, film: &FilmRow, at: [f32; 2], width: f32) {
    let player = app.films.player.clone();
    let live = player.phase == Phase::Playing;
    let tps = f64::from(player.tps().max(1));
    let (tick, length) = player.position();
    // The timeline.
    let bar_y = at[1] + 10.0;
    let (bx, bw) = (at[0] + 6.0, width - 12.0);
    ui.set_cursor_screen_pos([bx, bar_y - 10.0]);
    ui.invisible_button("##films-timeline", [bw, 24.0]);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    let mouse = ui.io().mouse_pos();
    let under = ((mouse[0] - bx) / bw).clamp(0.0, 1.0);
    if active && live {
        st.scrub = Some(under);
    }
    if ui.is_item_deactivated() && let Some(f) = st.scrub.take() {
        let target = (f64::from(f) * length as f64).round() as u64;
        app.film_op(FilmOp::Seek(target.min(length)));
    }
    let shown = st.scrub.unwrap_or(tick as f32 / length.max(1) as f32).clamp(0.0, 1.0);
    let target_tick = player.seeking().map(|s| s.target as f32 / length.max(1) as f32);
    {
        let dl = ui.get_window_draw_list();
        let h = if hovered || active { 6.0 } else { 4.0 };
        let y = bar_y - h * 0.5;
        dl.add_rect([bx, y], [bx + bw, y + h], theme::white(0.16)).rounding(h * 0.5).filled(true).build();
        // The clip being played, shaded; the in being marked, a tick.
        let at_tick = |t: u64| bx + bw * (t as f32 / length.max(1) as f32).clamp(0.0, 1.0);
        if let Some(c) = &player.clip {
            let (l, r) = (at_tick(c.clip.from_tick), at_tick(c.clip.to_tick));
            dl.add_rect([l, y - 4.0], [r, y + h + 4.0], theme::faded(theme::ACCENT, 0.3)).rounding(theme::control_r(2.0)).filled(true).build();
        }
        if let Some((path, from)) = &st.mark_in
            && *path == film.path
        {
            let x = at_tick(*from);
            dl.add_rect([x - 1.0, y - 7.0], [x + 1.0, y + h + 7.0], theme::ACCENT).filled(true).build();
        }
        dl.add_rect([bx, y], [bx + bw * shown, y + h], if live { theme::ACCENT } else { theme::FAINT }).rounding(h * 0.5).filled(true).build();
        // Kills, as small marks over the bar.
        if let Some(state) = &player.state {
            for k in &state.kills {
                let x = bx + bw * (*k as f32 / length.max(1) as f32).clamp(0.0, 1.0);
                dl.add_rect([x - 0.75, y - 5.0], [x + 0.75, y - 1.5], theme::white(0.55)).filled(true).build();
            }
        }
        if let Some(t) = target_tick {
            let x = bx + bw * t.clamp(0.0, 1.0);
            dl.add_circle([x, bar_y], 5.0, theme::WARN).thickness(1.5).build();
        }
        let hx = bx + bw * shown;
        let r = if hovered || active { 8.0 } else { 6.5 };
        dl.add_circle([hx, bar_y], r, theme::TEXT).filled(true).build();
        if hovered && live {
            let label = films::clock(f64::from(under) * length as f64 / tps);
            let _font = ui.push_font(fonts.caption);
            let w = ui.calc_text_size(&label)[0];
            let x = (bx + bw * under - w * 0.5 - 6.0).clamp(bx, bx + bw - w - 12.0);
            dl.add_rect([x, bar_y - 34.0], [x + w + 12.0, bar_y - 14.0], theme::PICTURE_TIP).rounding(theme::tooltip_r(4.0)).filled(true).build();
            dl.add_text([x + 6.0, bar_y - 31.0], theme::TEXT, &label);
        }
    }
    if hovered && live {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
    }
    // The buttons and the clock.
    let row_y = at[1] + 30.0;
    let s = 34.0;
    ui.set_cursor_screen_pos([at[0], row_y]);
    let paused = player.state.as_ref().is_none_or(|st| st.paused);
    let jump = (films::JUMP_S * tps) as u64;
    let _off = theme::off_if(ui, !live, "Needs the film playing in a game");
    if mark_button(ui, "films-back10", s, "Back 10 seconds [Left]", |dl, c, col| skip_mark(dl, c, col, false), false) {
        app.film_op(FilmOp::Seek(tick.saturating_sub(jump)));
    }
    ui.same_line_with_spacing(0.0, 4.0);
    let tip = if paused { "Play [Space]" } else { "Pause [Space]" };
    if mark_button(ui, "films-play", s + 6.0, tip, |dl, c, col| if paused { play_mark(dl, c, 7.0, col) } else { pause_mark(dl, c, 7.0, col) }, true) {
        app.film_op(if paused { FilmOp::Play } else { FilmOp::Pause });
    }
    ui.same_line_with_spacing(0.0, 4.0);
    if mark_button(ui, "films-fwd10", s, "Forward 10 seconds [Right]", |dl, c, col| skip_mark(dl, c, col, true), false) {
        app.film_op(FilmOp::Seek((tick + jump).min(length)));
    }
    ui.same_line_with_spacing(0.0, 4.0);
    if mark_button(ui, "films-step", s, "Step one tick [.]", step_mark, false) {
        app.film_op(FilmOp::Step(1));
    }
    drop(_off);
    ui.same_line_with_spacing(0.0, 14.0);
    let clock_line = format!("{}  /  {}", films::clock(tick as f64 / tps), films::clock(length as f64 / tps));
    let y = ui.cursor_screen_pos()[1];
    ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], y + (s + 6.0 - ui.text_line_height()) * 0.5]);
    {
        let _font = ui.push_font(fonts.medium);
        controls::readout(ui, &clock_line, Some(theme::TEXT));
    }
    if let Some(state) = &player.state
        && let Some(reached) = state.speed_reached.filter(|r| *r + 0.05 < state.speed)
    {
        ui.same_line_with_spacing(0.0, 12.0);
        controls::readout(ui, &format!("Running at {reached:.1}\u{d7}"), Some(theme::WARN));
    }
    // The speeds, at the right.
    let labels: Vec<String> = films::SPEEDS.iter().map(|s| speed_label(*s)).collect();
    let options: Vec<&str> = labels.iter().map(String::as_str).collect();
    let speeds_w = controls::segmented_width(ui, &labels);
    ui.set_cursor_screen_pos([at[0] + width - speeds_w, row_y + 3.0]);
    let current = player.state.as_ref().map_or(1.0, |s| s.speed);
    let selected = films::SPEEDS.iter().position(|s| (*s - current).abs() < 1e-6).unwrap_or(2);
    let off: Vec<Option<&str>> = films::SPEEDS.iter().map(|_| (!live).then_some("Play the film first")).collect();
    if let Some(i) = controls::segmented_off(ui, &options, &off, "films-speed", selected) {
        app.film_op(FilmOp::Speed(films::SPEEDS[i]));
    }
}

fn speed_label(s: f64) -> String {
    match s {
        0.25 => "\u{bc}\u{d7}".into(),
        0.5 => "\u{bd}\u{d7}".into(),
        s => format!("{s:.0}\u{d7}"),
    }
}

fn skip_mark(dl: &dear_imgui_rs::DrawListMut<'_>, c: [f32; 2], col: [f32; 4], forward: bool) {
    let r = 5.0;
    let dir = if forward { 1.0 } else { -1.0 };
    for k in [-1.0, 1.0f32] {
        let x = c[0] + k * 4.0 * dir - dir * 2.0;
        let (tip, base) = (x + dir * r, x - dir * r * 0.6);
        dl.add_triangle([base, c[1] - r], [base, c[1] + r], [tip, c[1]], col).filled(true).build();
    }
}

fn step_mark(dl: &dear_imgui_rs::DrawListMut<'_>, c: [f32; 2], col: [f32; 4]) {
    let r = 5.5;
    let x = c[0] - 4.0;
    dl.add_triangle([x, c[1] - r], [x, c[1] + r], [x + r * 1.4, c[1]], col).filled(true).build();
    dl.add_rect([x + r * 1.5, c[1] - r], [x + r * 1.5 + 2.2, c[1] + r], col).filled(true).build();
}

#[allow(clippy::too_many_arguments)]
fn player_inspector(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FilmsUi, pictures: &mut MapListUi, fonts: &Fonts, film: &FilmRow) {
    let player = app.films.player.clone();
    let live = player.phase == Phase::Playing;
    {
        let _font = ui.push_font(fonts.medium);
        ui.text("Camera");
    }
    ui.dummy([1.0, 2.0]);
    let modes = [CameraMode::Free, CameraMode::Follow, CameraMode::FirstPerson];
    let in_use = player.state.as_ref().map(|s| s.camera).or(player.camera.as_ref().map(|c| c.mode)).unwrap_or(CameraMode::Follow);
    let selected = modes.iter().position(|m| *m == in_use || (in_use == CameraMode::Orbit && *m == CameraMode::Free)).unwrap_or(1);
    let off: Vec<Option<&str>> = modes.iter().map(|_| (!live).then_some("Play the film first")).collect();
    let followed = player.state.as_ref().and_then(|s| s.camera_player.clone())
        .or_else(|| player.camera.as_ref().and_then(|c| c.player.clone()))
        .or_else(|| film.players.first().map(|p| p.name.clone()));
    if let Some(i) = controls::segmented_off(ui, &["Free", "Follow", "First person"], &off, "films-camera", selected) {
        let who = (modes[i] != CameraMode::Free).then(|| followed.clone()).flatten();
        app.film_op(FilmOp::Camera(CameraRequest::mode(modes[i], who)));
    }
    {
        let _font = ui.push_font(fonts.caption);
        let hint = match in_use {
            CameraMode::Free | CameraMode::Orbit => "Drag on the picture to look; W A S D to move, Q and E to sink and rise.",
            CameraMode::FirstPerson => "Through the eyes of the player picked below.",
            _ => "Behind the player picked below.",
        };
        wrapped(ui, theme::DIM, hint);
    }
    if !film.players.is_empty() {
        section(ui, fonts, "Players");
        for p in &film.players {
            let picked = followed.as_deref() == Some(p.name.as_str()) && in_use != CameraMode::Free;
            if player_line(ui, &p.name, p.team, Some(p.score), picked) && live {
                let mode = if in_use == CameraMode::FirstPerson { CameraMode::FirstPerson } else { CameraMode::Follow };
                app.film_op(FilmOp::Camera(CameraRequest::mode(mode, Some(p.name.clone()))));
            }
        }
    }
    clips_section(ui, app, st, fonts, film, true);
    section(ui, fonts, "Film");
    fact(ui, "Map", &film_title(app, film));
    fact(ui, "Game type", film.game_type.as_deref().unwrap_or("Unknown"));
    fact(ui, "Length", &films::clock(film.seconds()));
    fact(ui, "Recorded", &films::date_line(film.started_ms));
    fact(ui, "Size", &films::size_line(film.bytes));
    let state_line = match &player.phase {
        Phase::Idle => "Not playing".to_owned(),
        Phase::Starting => "Starting".to_owned(),
        Phase::Playing => match &player.state {
            Some(s) if s.paused => "Paused".to_owned(),
            Some(s) => format!("Playing at {}", speed_label(s.speed)),
            None => "Playing".to_owned(),
        },
        Phase::Ended(_) => "Stopped".to_owned(),
    };
    fact(ui, "Session", &state_line);
    if let Some(note) = &player.note {
        ui.dummy([1.0, 4.0]);
        let _font = ui.push_font(fonts.caption);
        wrapped(ui, theme::WARN, note);
    }
    if let Some(shot) = player.last_shot.clone() {
        section(ui, fonts, "Last screenshot");
        let pic = match app.films.pictures.get(&shot, true) {
            Some(Ok(p)) => Some((format!("films-thumb-{}", shot.display()), p.clone())),
            _ => None,
        };
        preview(ui, gpu, pictures, pic, "screenshot");
        if controls::action(ui, "Open screenshot", "films-last-shot") {
            app.dispatch(crate::app::Action::OpenShot(shot));
        }
    }
    notice(ui, app, fonts);
}

/// Space plays or pauses, Left and Right jump ten seconds, `.` steps.
fn player_keys(ui: &Ui, app: &mut App) {
    if ui.io().want_text_input() || !ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::ROOT_AND_CHILD_WINDOWS) {
        return;
    }
    let player = &app.films.player;
    if player.phase != Phase::Playing {
        return;
    }
    let (tick, length) = player.position();
    let jump = (films::JUMP_S * f64::from(player.tps())) as u64;
    let paused = player.state.as_ref().is_none_or(|s| s.paused);
    if ui.is_key_pressed(Key::Space) {
        app.film_op(if paused { FilmOp::Play } else { FilmOp::Pause });
    } else if ui.is_key_pressed(Key::LeftArrow) {
        app.film_op(FilmOp::Seek(tick.saturating_sub(jump)));
    } else if ui.is_key_pressed(Key::RightArrow) {
        app.film_op(FilmOp::Seek((tick + jump).min(length)));
    } else if ui.is_key_pressed(Key::Period) {
        app.film_op(FilmOp::Step(1));
    }
}

// ---- The screenshot viewer ----

fn viewer(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FilmsUi, pictures: &mut MapListUi, fonts: &Fonts, path: &Path) {
    let Some(shot) = app.films.shot(path).cloned().or_else(|| {
        let root = path.parent().and_then(Path::parent).unwrap_or(Path::new("")).to_owned();
        films::read_shot(path, &root)
    }) else {
        theme::empty_state(ui, icon::IMAGE, "This screenshot is gone", &path.display().to_string());
        return;
    };
    // One full picture on the GPU at a time.
    if st.full.as_deref() != Some(path) {
        if st.full.is_some() {
            pictures.forget(gpu, "films-full-");
        }
        st.full = Some(path.to_owned());
        st.pan_drag = None;
    }
    let (at, size) = page(ui);
    let stage_w = size[0] - INSPECTOR_W - GAP;
    let title = shot_title(app, &shot);
    let line = format!("{} \u{b7} {} \u{d7} {}", films::date_line(shot.taken_ms), shot.width, shot.height);
    let (prev, next) = app.films.shot_neighbours(path);
    let view = match &app.films.view {
        Some((p, v)) if p == path => *v,
        _ => ViewState::default(),
    };
    let mut zoom_pick: Option<f32> = None;
    sub_head(ui, app, fonts, at, stage_w, &title, &line, 268.0, |ui, app| {
        let fit = view.zoom == 0.0;
        if let Some(i) = controls::segmented(ui, &["Fit", "100%"], "films-zoom", if fit { 0 } else { 1 }) {
            zoom_pick = Some(if i == 0 { 0.0 } else { 1.0 });
        }
        ui.same_line_with_spacing(0.0, 12.0);
        let _p = theme::off_if(ui, prev.is_none(), "This is the first screenshot");
        if controls::ghost(ui, "\u{2039} Previous", "films-prev")
            && let Some(p) = prev.clone()
        {
            app.dispatch(crate::app::Action::OpenShot(p));
        }
        drop(_p);
        ui.same_line();
        let _n = theme::off_if(ui, next.is_none(), "This is the last screenshot");
        if controls::ghost(ui, "Next \u{203a}", "films-next")
            && let Some(p) = next.clone()
        {
            app.dispatch(crate::app::Action::OpenShot(p));
        }
    });
    let mut view = view;
    if let Some(z) = zoom_pick {
        view = ViewState { zoom: z, pan: [0.0; 2] };
    }
    let pic_at = [at[0], at[1] + 52.0];
    let pic_size = [stage_w, size[1] - 52.0];
    let b = [pic_at[0] + pic_size[0], pic_at[1] + pic_size[1]];
    ui.get_window_draw_list().add_rect(pic_at, b, STAGE).rounding(theme::container_r(8.0)).filled(true).build();
    ui.set_cursor_screen_pos(pic_at);
    ui.invisible_button("##films-view", pic_size);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    // The whole picture once decoded; the thumbnail meanwhile.
    let full = app.films.pictures.get(path, false).cloned();
    let pic = match &full {
        Some(Ok(p)) => Some((format!("films-full-{}", path.display()), p.clone())),
        _ => match app.films.pictures.get(path, true) {
            Some(Ok(p)) => Some((format!("films-thumb-{}", path.display()), p.clone())),
            _ => None,
        },
    };
    let (iw, ih) = (shot.width.max(1) as f32, shot.height.max(1) as f32);
    let fit = (pic_size[0] / iw).min(pic_size[1] / ih);
    let scale = if view.zoom == 0.0 { fit } else { view.zoom };
    // Wheel zoom about the pointer; drag to pan; double-click: Fit and 100%.
    let io = ui.io();
    let centre = [pic_at[0] + pic_size[0] * 0.5, pic_at[1] + pic_size[1] * 0.5];
    if hovered && io.mouse_wheel() != 0.0 {
        let next = (scale * 1.15f32.powf(io.mouse_wheel())).clamp(fit.min(0.05), 16.0);
        let m = io.mouse_pos();
        let rel = [m[0] - centre[0] - view.pan[0], m[1] - centre[1] - view.pan[1]];
        let k = next / scale;
        view.pan = [view.pan[0] - rel[0] * (k - 1.0), view.pan[1] - rel[1] * (k - 1.0)];
        view.zoom = next;
    }
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
        view = if view.zoom == 0.0 { ViewState { zoom: 1.0, pan: [0.0; 2] } } else { ViewState::default() };
    }
    if active && view.zoom != 0.0 {
        let m = io.mouse_pos();
        let (from, pan) = *st.pan_drag.get_or_insert((m, view.pan));
        view.pan = [pan[0] + m[0] - from[0], pan[1] + m[1] - from[1]];
        ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
    } else {
        st.pan_drag = None;
        if hovered && view.zoom != 0.0 {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
        }
    }
    let scale = if view.zoom == 0.0 { fit } else { view.zoom };
    let (dw, dh) = (iw * scale, ih * scale);
    let a = [centre[0] - dw * 0.5 + view.pan[0], centre[1] - dh * 0.5 + view.pan[1]];
    match pic.and_then(|(key, p)| texture(gpu, pictures, &key, &p)) {
        Some(t) => {
            let dl = ui.get_window_draw_list();
            let _clip = dl.push_clip_rect(pic_at, b, true);
            dl.add_image_rounded(t, a, [a[0] + dw, a[1] + dh], [0.0, 0.0], [1.0, 1.0], theme::white(1.0), theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
        }
        None => match &full {
            Some(Err(why)) => centre_card(ui, fonts, pic_at, pic_size, "The picture could not be read", why, false),
            _ => centre_card(ui, fonts, pic_at, pic_size, "Reading the picture", "", true),
        },
    }
    // The zoom, at the bottom left of the picture.
    {
        let label = format!("{:.0}%", scale * 100.0);
        pill(ui, fonts, [pic_at[0] + 24.0 + ui.calc_text_size(&label)[0], b[1] - 12.0], &label);
    }
    app.films.view = Some((path.to_owned(), view));
    // Left and Right step through the screenshots.
    if ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::ROOT_AND_CHILD_WINDOWS) && !ui.io().want_text_input() {
        if ui.is_key_pressed(Key::LeftArrow) && let Some(p) = prev.clone() {
            app.dispatch(crate::app::Action::OpenShot(p));
        } else if ui.is_key_pressed(Key::RightArrow) && let Some(p) = next.clone() {
            app.dispatch(crate::app::Action::OpenShot(p));
        }
    }
    let insp_at = [at[0] + stage_w + GAP, at[1]];
    let insp_size = [INSPECTOR_W, size[1]];
    theme::panel_rect(insp_at, insp_size, false);
    pane(ui, "##films-shot-inspector", insp_at, insp_size, 16.0, true, || {
        shot_inspector(ui, app, gpu, pictures, fonts, &shot, false);
    });
}
