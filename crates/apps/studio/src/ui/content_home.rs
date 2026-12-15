//! Home's content sections (docs/apps/studio/home.md, "The Maps page"): what the
//! disc folder holds (`app::content_sources`, `h2 import`'s scan), one section
//! per game. Each source is a header row (icon, name, size, map count, its
//! install chip and Install or Update) and its maps are cards below; a kind
//! ick cannot open shows its cards dimmed with the reason. The library's
//! tabs (My, Official, Downloaded; `app::content_library`) sit over them and
//! draw their cards in the same wells.
use cmd_import::{Game, Kind, Source};
use dear_imgui_rs::{StyleColor, Ui};

use super::controls::{self, ViewState};
use super::map_list::MapListUi;
use super::states;
use crate::app::content_library::{self as library, Go, Item, Section};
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
        let open = card(ui, &label, &format!("content-{at}-{map}"), |a, b| thumb(ui, app, s, map, a, b, pictures, gpu));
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

/// One card at the cursor: the [`CARD`] well, its picture at the left (drawn
/// by `thumb` over the box it is given) and `label` cut to fit, on the
/// card's centre line; `widget` is its id. Whether it was clicked.
fn card(ui: &Ui, label: &str, widget: &str, thumb: impl FnOnce([f32; 2], [f32; 2])) -> bool {
    let inset = controls::row_inset();
    let text = controls::fit_text(ui, label, CARD[0] - 2.0 * inset - THUMB_W - 3.0);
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
        ui.selectable_config(format!("{text}###{widget}")).size(CARD).build()
    };
    let top = y + ((CARD[1] - ui.text_line_height()) * 0.5).round();
    ui.get_window_draw_list().add_text([x + 3.0 + THUMB_W + inset, top], theme::faded(ink, ui.clone_style().alpha()), &text);
    thumb([x + 3.0, y + 3.0], [x + 3.0 + THUMB_W, y + CARD[1] - 3.0]);
    open
}

/// The library's tabs (`app::content_library`): My, Official and
/// Downloaded, each named with the count of its cards `filter` keeps. The
/// tab picked moves `section`.
pub(super) fn tabs(ui: &Ui, app: &App, section: &mut Section, filter: &str) {
    let names: Vec<String> = Section::ALL
        .iter()
        .map(|&s| {
            let n = library::items(app, s).iter().filter(|i| library::matches(i, filter)).count();
            format!("{} \u{b7} {n}", s.label())
        })
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let at = Section::ALL.iter().position(|s| *s == *section).unwrap_or(1);
    if let Some(i) = controls::section_tabs(ui, "home-content-tab", &names, at) {
        *section = Section::ALL[i];
    }
}

/// What a click on a library card asks of Home.
pub(super) enum Picked {
    /// Leave for where the card goes, its actions pushed.
    Go(Go),
    /// The empty state's New scenario.
    NewScenario,
}

/// A library section's cards that `filter` keeps, as a wrapping grid of
/// [`card`]s (`app::content_library::items`); its empty state when there
/// are none. What was picked.
pub(super) fn library_cards(
    ui: &Ui,
    app: &App,
    section: Section,
    filter: &str,
    actions: &mut Vec<Action>,
    pictures: &mut MapListUi,
    gpu: &mut Gpu<'_>,
) -> Option<Picked> {
    let all = library::items(app, section);
    let shown: Vec<&Item> = all.iter().filter(|i| library::matches(i, filter)).collect();
    if shown.is_empty() {
        if !all.is_empty() {
            controls::view_state(ui, ViewState::NoMatches, "No content matches your search", "Every word typed must be in a card's name, kind, game or source.", None);
            return None;
        }
        return match section {
            Section::Mine => controls::view_state(
                ui,
                ViewState::Empty,
                "Nothing of yours yet",
                "Map packages you make, your content packages and the open game type script show here.",
                Some(("New scenario", "content-library-new")),
            )
            .then_some(Picked::NewScenario),
            _ => {
                controls::view_state(
                    ui,
                    ViewState::Empty,
                    "Nothing downloaded",
                    "Mod packages from Live or an import, and maps opened from outside the disc folder, show here.",
                    None,
                );
                None
            }
        };
    }
    grid(ui, app, &shown, actions, pictures, gpu)
}

/// `items` as a wrapping grid of cards; a card that cannot open is dimmed,
/// its reason on hover. Where the one clicked goes.
fn grid(ui: &Ui, app: &App, items: &[&Item], actions: &mut Vec<Action>, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<Picked> {
    let avail = ui.content_region_avail()[0];
    let per_row = (((avail + CARD_GAP) / (CARD[0] + CARD_GAP)).floor() as usize).max(1);
    let mut picked = None;
    for (n, item) in items.iter().enumerate() {
        if n % per_row != 0 {
            ui.same_line_with_spacing(0.0, CARD_GAP);
        }
        let open = {
            let _off = ui.begin_disabled_with_cond(item.off.is_some());
            card(ui, &item.title, &item.widget, |a, b| item_thumb(ui, app, item, a, b, pictures, gpu))
        };
        if open && item.off.is_none() {
            actions.extend(item.actions.iter().cloned());
            picked = Some(Picked::Go(item.go));
        }
        if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
            let mut tip = format!("{} \u{b7} {}\n{}", item.title, item.source, item.detail);
            if let Some(d) = &item.description {
                tip.push_str(&format!("\n{d}"));
            }
            if let Some(why) = item.off {
                tip.push_str(&format!("\n{why}"));
            }
            ui.set_item_tooltip(tip);
        }
    }
    picked
}

/// A library card's picture over `a`..`b` (`content_library::picture`),
/// else the poster of its game and mode ([`POSTER_OTHER`] for a package).
///
/// [`POSTER_OTHER`]: theme::welcome::POSTER_OTHER
fn item_thumb(ui: &Ui, app: &App, item: &Item, a: [f32; 2], b: [f32; 2], pictures: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let room = [b[0] - a[0], b[1] - a[1]];
    let drawn = library::picture(app, &item.pic).and_then(|pic| {
        let texture = pictures.picture(gpu, &format!("library-{}", item.id), &pic)?;
        let (uv0, uv1) = theme::welcome::cover([pic.width, pic.height], room);
        ui.get_window_draw_list().add_image(texture, a, b, uv0, uv1, [1.0, 1.0, 1.0, 1.0]);
        Some(())
    });
    if drawn.is_none() {
        let mode = match item.mode {
            "Campaign" => level_sources::Mode::Campaign,
            "Multiplayer" => level_sources::Mode::Multiplayer,
            _ => level_sources::Mode::Shared,
        };
        let poster = theme::welcome::poster_of(item.game.map_or("", Game::key), mode);
        theme::welcome::poster(ui, &theme::paint(), a, b, poster, "", 0.0);
    }
}

/// The Halo 1 maps converted from the user's discs, as cards under the disc
/// folder's sections (Official). Whether one was picked.
pub(super) fn converted(ui: &Ui, app: &App, filter: &str, actions: &mut Vec<Action>, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> bool {
    let all = library::converted(app);
    let shown: Vec<&Item> = all.iter().filter(|i| library::matches(i, filter)).collect();
    if shown.is_empty() {
        return false;
    }
    theme::section(ui, "Converted from Halo 1");
    grid(ui, app, &shown, actions, pictures, gpu).is_some()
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
