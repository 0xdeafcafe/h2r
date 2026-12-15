//! Home's content sections (docs/apps/studio/home.md, "The Maps page"): what the
//! disc folder holds (`app::content_sources`, `h2 import`'s scan), one section
//! per game. Each source is a header row (icon, name, size, map count, its
//! install chip and Install or Update) and its maps are cards below; a kind
//! Studio cannot open shows its cards dimmed with the reason.
use cmd_import::{Game, Kind, Source};
use dear_imgui_rs::{StyleColor, Ui};

use super::{controls, states};
use super::map_list::MapListUi;
use crate::app::content_sources::{opens, source_id};
use crate::app::panel_state::Loading;
use crate::app::{Action, App};
use crate::play::LinkTone;
use crate::theme::{self, icon};
use crate::viewport::Gpu;

/// A map card's size in points.
const CARD: [f32; 2] = [150.0, 30.0];
/// The width of its picture, at its left: the map's picture, else the
/// poster every surface draws for a level with none.
const THUMB_W: f32 = 40.0;
const CARD_GAP: f32 = 6.0;

/// Draw the sections; whether a card was picked (Home then leaves for the
/// editor). `filter`: lower-case words each card's name must hold.
pub(super) fn draw(ui: &Ui, app: &App, filter: &str, actions: &mut Vec<Action>, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> bool {
    let Some(found) = app.content() else {
        match app.content_folder() {
            Some(folder) => ui.text_disabled(format!("Looking in {}...", folder.display())),
            None => ui.text_disabled("No disc folder: set H2_DISC to a disc image or its folder."),
        }
        return false;
    };
    ui.text_disabled(format!("Disc folder \u{b7} {}", found.folder.display()));
    if found.scan.sources.is_empty() && found.scan.unknown.is_empty() {
        ui.text_disabled("Nothing found. Put a Halo disc image or a folder of maps here.");
        return false;
    }
    let mut picked = false;
    for game in Game::ALL {
        let mut sources = found.scan.sources.iter().enumerate().filter(|(_, s)| s.kind.game() == game).peekable();
        if sources.peek().is_none() {
            continue;
        }
        theme::section(ui, game.label());
        for (at, s) in sources {
            header(ui, app, s, actions);
            picked |= cards(ui, app, at, s, filter, actions, pictures, gpu);
        }
    }
    if !found.scan.unknown.is_empty() {
        theme::section(ui, "Other files");
        let _dim = ui.push_style_color(StyleColor::Text, theme::FAINT);
        for u in &found.scan.unknown {
            let name = u.path.file_name().unwrap_or_default().to_string_lossy();
            ui.text_wrapped(format!("{}  {name} \u{b7} {}", icon::FILE, u.reason));
        }
    }
    picked
}

/// The chip's text and tone for a source's state.
fn chip(state: &str) -> (&'static str, LinkTone) {
    match state {
        "unsupported" => ("Not supported", LinkTone::Idle),
        "installing" => ("Installing", LinkTone::Live),
        "installed" => ("Installed", LinkTone::View),
        "stale" => ("Out of date", LinkTone::Warn),
        "probe_failed" => ("Probe failed", LinkTone::Warn),
        _ => ("Not installed", LinkTone::Notice),
    }
}

fn header(ui: &Ui, app: &App, s: &Source, actions: &mut Vec<Action>) {
    let id = source_id(s);
    let glyph = if s.path.is_file() { icon::DISC } else { icon::FOLDER };
    // One text line for the row: the name and facts sit on the Install
    // button's text line, the chip centred on it.
    let (left, right) = (ui.cursor_pos()[0], ui.cursor_pos()[0] + ui.content_region_avail()[0]);
    ui.align_text_to_frame_padding();
    ui.text(format!("{glyph}  {}", s.kind.label()));
    if ui.is_item_hovered() {
        ui.set_item_tooltip(s.path.display().to_string());
    }
    ui.same_line();
    ui.text_disabled(format!(
        "{} \u{b7} {}",
        cmd_import::ui::size(s.bytes),
        crate::app::frame::plural(s.maps.len(), "scenario", "scenarios")
    ));
    let state = app.content_state(s);
    let (text, tone) = chip(state);
    let verb = match state {
        "new" => Some("Install"),
        "stale" => Some("Update"),
        "probe_failed" => Some("Retry"),
        _ => None,
    };
    // The chip and the verb end at the row's right edge, so every
    // source's Install sits at the same x.
    let gap = theme::space().item_spacing[0];
    let tail = theme::caption_width(ui, text) + 2.0 * theme::BADGE_PAD
        + verb.map_or(0.0, |v| gap + theme::action_width(ui, v, theme::ButtonKind::Secondary));
    let end = ui.item_rect_max()[0] - ui.window_pos()[0] + ui.scroll_x();
    if end + 2.0 * gap + tail <= right && right - tail > left {
        ui.same_line_with_pos(right - tail);
    } else {
        ui.same_line();
    }
    theme::link_badge(ui, tone, text);
    if let Some(verb) = verb {
        ui.same_line();
        let busy = app.content_progress().map(|p| format!("{} is installing", p.source));
        if controls::action_off(ui, verb, &format!("content-install-{id}"), busy.as_deref()) {
            actions.push(Action::InstallContent(id.clone()));
        }
    }
    if let Some(p) = app.content_progress().filter(|p| p.source == id) {
        let step = if p.line.is_empty() { "Installing".to_owned() } else { p.line.clone() };
        let mut loading = Loading::step(step);
        if p.total > 0 {
            loading = loading.fraction(p.done as f32 / p.total as f32);
        }
        states::loading(ui, &loading);
    }
    if let Some((source, Err(e))) = app.content_last_install()
        && *source == id
    {
        states::failed(ui, "The install did not finish", e);
    }
    if let Err(why) = opens(s.kind) {
        let _dim = ui.push_style_color(StyleColor::Text, theme::FAINT);
        ui.text_wrapped(why);
    }
}

/// The game's name for a map when its source is the one open, else its
/// file name.
fn card_label(app: &App, s: &Source, map: &str) -> String {
    let named = match s.kind {
        Kind::Halo2Xbox | Kind::Halo2XboxDlc if app.source().is_some_and(|o| o.path() == s.path) => app
            .halo2_map_entries()
            .into_iter()
            .find(|e| e.stem.eq_ignore_ascii_case(map))
            .map(|e| e.label.to_owned()),
        Kind::Halo1Xbox | Kind::Halo1Ce if app.halo1_source().is_some_and(|o| o.path() == s.path) => app
            .halo1_map_entries()
            .into_iter()
            .find(|e| e.stem.eq_ignore_ascii_case(map))
            .map(|e| e.label.to_owned()),
        Kind::MapPack => app.pack_map_named(map).map(|m| m.name.clone()),
        _ => None,
    };
    named.unwrap_or_else(|| map.to_owned())
}

/// The source's maps as a wrapping grid of cards, each with its picture
/// (`App::level_picture`) or the poster; whether one was picked.
#[allow(clippy::too_many_arguments)]
fn cards(
    ui: &Ui,
    app: &App,
    at: usize,
    s: &Source,
    filter: &str,
    actions: &mut Vec<Action>,
    pictures: &mut MapListUi,
    gpu: &mut Gpu<'_>,
) -> bool {
    let off = opens(s.kind).is_err();
    let avail = ui.content_region_avail()[0];
    let per_row = (((avail + CARD_GAP) / (CARD[0] + CARD_GAP)).floor() as usize).max(1);
    let _disabled = ui.begin_disabled_with_cond(off);
    let mut shown = 0;
    let mut picked = false;
    for map in &s.maps {
        let label = card_label(app, s, map);
        let name = format!("{label} {map}").to_lowercase();
        if !filter.split_whitespace().all(|w| name.contains(w)) {
            continue;
        }
        if shown % per_row != 0 {
            ui.same_line_with_spacing(0.0, CARD_GAP);
        }
        shown += 1;
        let inset = controls::row_inset();
        let text = controls::fit_text(ui, &label, CARD[0] - 2.0 * inset - THUMB_W - 3.0);
        // The card's well, under the selectable's hover and press.
        let [x, y] = ui.cursor_screen_pos();
        ui.get_window_draw_list()
            .add_rect([x, y], [x + CARD[0], y + CARD[1]], theme::INPUT)
            .rounding(theme::CONTROL_R)
            .filled(true)
            .build();
        // The name inset from the well's edge and on its centre line: the
        // selectable's own text (flush with its top left) is hidden.
        let ink = ui.style_color(StyleColor::Text);
        let open = {
            let _hide = ui.push_style_color(StyleColor::Text, [0.0; 4]);
            ui.selectable_config(format!("{text}###content-{at}-{map}")).size(CARD).build()
        };
        let top = y + ((CARD[1] - ui.text_line_height()) * 0.5).round();
        ui.get_window_draw_list().add_text([x + 3.0 + THUMB_W + inset, top], theme::faded(ink, ui.clone_style().alpha()), &text);
        thumb(ui, app, s, map, [x + 3.0, y + 3.0], [x + 3.0 + THUMB_W, y + CARD[1] - 3.0], pictures, gpu);
        if open {
            actions.push(Action::OpenContent {
                kind: s.kind,
                path: s.path.clone(),
                map: map.clone(),
            });
            picked = true;
        }
        if !off && ui.is_item_hovered() {
            ui.set_item_tooltip(format!("{label} \u{b7} {map}.map"));
        }
    }
    if shown == 0 && !s.maps.is_empty() {
        ui.text_disabled("No scenarios match your search.");
    }
    picked
}

/// Map `map` of source `s`'s picture over `a`..`b`, cropped to cover it,
/// else its level's poster (`theme::welcome::poster_of`, by its game and
/// mode).
#[allow(clippy::too_many_arguments)]
fn thumb(ui: &Ui, app: &App, s: &Source, map: &str, a: [f32; 2], b: [f32; 2], pictures: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let room = [b[0] - a[0], b[1] - a[1]];
    let drawn = app.level_picture(&s.path, map).and_then(|pic| {
        let texture = pictures.picture(gpu, &format!("maps-page-{}-{map}", s.path.display()), pic)?;
        let (uv0, uv1) = theme::welcome::cover([pic.width, pic.height], room);
        ui.get_window_draw_list().add_image(texture, a, b, uv0, uv1, [1.0, 1.0, 1.0, 1.0]);
        Some(())
    });
    if drawn.is_none() {
        let mode = app
            .content()
            .and_then(|f| f.levels.iter().find(|l| l.path == s.path)?.levels.iter().find(|l| l.stem.eq_ignore_ascii_case(map)).map(|l| l.mode))
            .unwrap_or(level_sources::Mode::Multiplayer);
        let poster = theme::welcome::poster_of(s.kind.game().key(), mode);
        theme::welcome::poster(ui, &theme::paint(), a, b, poster, "", 0.0);
    }
}
