//! Breadcrumbs in the global bar (docs/apps/studio/frame.md, "The chain").
//! Following a link restores its bench, and hovering it offers a peek.
//! The bar's level menu also returns to the scenario or Content.

use dear_imgui_rs::{Condition, Ui, WindowFlags};
use editor_core::map_groups::MapGroup;

use crate::app::App;
use crate::app::crumbs::{self, Crumb};
use crate::app::frame;
use crate::app::map_cards::MapEntry;
use super::controls::{self, MenuItem};
use super::map_list::MapListUi;
use crate::viewport::Gpu;
use crate::theme;

/// The chain links shown beside the global controls.
pub(super) fn links(app: &App) -> Vec<Crumb> {
    crumbs::shown(&app.frame.chain.links, app.frame.chain.cursor, app.loaded_map(), 3)
}

/// Draw the links up to `edge` (the window's x).
pub(super) fn draw(ui: &Ui, app: &mut App, crumbs: &[Crumb], edge: f32) {
    app.frame.hovered = None;
    if crumbs.is_empty() {
        return;
    }
    controls::strip_rule(ui);
    let index = app.index().ok();
    let ix = index.as_deref();
    let here = app.loaded_map().map(str::to_owned);
    let links: Vec<_> = app.frame.chain.links.clone();
    let cursor = app.frame.chain.cursor;
    let package = app.edit_target();
    let style = ui.clone_style();
    let pad = style.frame_padding()[0] * 2.0;
    let spacing = style.item_spacing()[0];
    let separator = 13.0;
    // A link that follows keeps at least a short stub of room.
    let stub = ui.calc_text_size(controls::ELLIPSIS)[0] + pad + separator;
    let last = crumbs.len().saturating_sub(1);
    for (n, crumb) in crumbs.iter().enumerate() {
        if n > 0 {
            controls::crumb_separator(ui);
        }
        match crumb {
            Crumb::Hidden(hidden) => {
                let picked = controls::rich_menu(ui, controls::ELLIPSIS, "chain-hidden", "Earlier links", || {
                    hidden
                        .iter()
                        .map(|&i| {
                            let name = crumbs::own_name(&links[i], here.as_deref())
                                .map_or_else(|| frame::display_name(&links[i].address, here.as_deref()), str::to_owned);
                            let word = crumbs::kind_word(&links[i].address);
                            let (glyph, _) = theme::type_glyph::address(&links[i].address);
                            MenuItem::new(i, format!("chain-hidden-{i}"), glyph, name, format!("{word} \u{b7} earlier in the chain")).row()
                        })
                        .collect()
                });
                if let Some(i) = picked {
                    app.frame.chain.restore(Some(i));
                }
            }
            Crumb::Link { index: i, kind_word } => {
                let (i, link) = (*i, &links[*i]);
                let full = crumbs::own_name(link, here.as_deref())
                    .map_or_else(|| frame::display_name(&link.address, here.as_deref()), str::to_owned);
                let word = crumbs::kind_word(&link.address);
                // Keep the type glyph inside the same hit target as the name.
                let glyph = theme::type_glyph::address(&link.address);
                let behind = (last - n) as f32;
                let room = edge - ui.cursor_pos()[0] - behind * stub - pad - ui.calc_text_size(glyph.0)[0] - spacing;
                let suffix = if *kind_word { format!(" {word}") } else { String::new() };
                let name = controls::fit_text(ui, &full, (room - ui.calc_text_size(&suffix)[0]).max(0.0));
                if controls::type_crumb(ui, glyph, &name, &format!("chain-link-{i}"), cursor == Some(i)) {
                    app.frame.chain.restore(Some(i));
                }
                if ui.is_item_hovered() {
                    app.frame.hovered = Some(link.address.clone());
                    let p = frame::peek(&link.address, ix, &link.scope, package.as_deref(), here.as_deref());
                    let peek = frame::peek_text(&p);
                    ui.set_item_tooltip(controls::tooltip(&if name == full { peek } else { format!("{full} \u{b7} {peek}") }));
                }
                if *kind_word {
                    ui.same_line_with_spacing(0.0, 4.0);
                    ui.align_text_to_frame_padding();
                    controls::readout(ui, word, Some(theme::FAINT));
                }
            }
        }
    }
}

/// The Levels picker's sections, in order: the games' campaigns in play
/// order (the stems sort that way), their multiplayer maps, then the
/// shared caches and menu maps of both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Halo2Campaign,
    Halo2Multiplayer,
    Halo1Campaign,
    Halo1Multiplayer,
    Shared,
}

impl Section {
    fn of(m: &MapEntry<'_>) -> Self {
        match (m.group, m.halo1) {
            (MapGroup::SharedAndMenu, _) => Self::Shared,
            (MapGroup::Campaign, false) => Self::Halo2Campaign,
            (MapGroup::Campaign, true) => Self::Halo1Campaign,
            (_, false) => Self::Halo2Multiplayer,
            (_, true) => Self::Halo1Multiplayer,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Halo2Campaign => "Halo 2 campaign",
            Self::Halo2Multiplayer => "Halo 2 multiplayer",
            Self::Halo1Campaign => "Halo 1 campaign",
            Self::Halo1Multiplayer => "Halo 1 multiplayer",
            Self::Shared => "Shared / UI",
        }
    }

    /// A level's kind, on its row's second line.
    fn kind(self) -> &'static str {
        match self {
            Self::Halo2Campaign | Self::Halo1Campaign => "Campaign mission",
            Self::Halo2Multiplayer | Self::Halo1Multiplayer => "Multiplayer",
            Self::Shared => "Shared cache or menu",
        }
    }

    fn tint(self) -> [f32; 4] {
        theme::level_tint(
            matches!(self, Self::Halo2Campaign | Self::Halo1Campaign),
            matches!(self, Self::Halo2Multiplayer | Self::Halo1Multiplayer),
        )
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Halo2Campaign | Self::Halo1Campaign => theme::icon::MAP,
            Self::Halo2Multiplayer | Self::Halo1Multiplayer => theme::icon::SWORDS,
            Self::Shared => theme::icon::LAYERS,
        }
    }
}

/// The picker's width, points: four cards and a scrollbar.
const PICKER_WIDTH: f32 = 4.0 * theme::MAP_CARD_W + 3.0 * theme::MAP_CARD_GAP + 2.0 * theme::POPUP_PADDING[0] + 16.0;

/// Every level of the source under its section. Campaigns sort by stem
/// (their play order), the rest by title.
fn level_rows(app: &App) -> Vec<(Section, MapEntry<'_>)> {
    let mut rows: Vec<_> = app
        .halo2_map_entries()
        .into_iter()
        .chain(app.halo1_map_entries())
        .map(|m| (Section::of(&m), m))
        .collect();
    rows.sort_by_cached_key(|(s, m)| {
        let key = if matches!(s, Section::Halo2Campaign | Section::Halo1Campaign) {
            m.stem.to_lowercase()
        } else {
            m.label.to_lowercase()
        };
        (*s, key, m.halo1)
    });
    rows
}

/// The ID of a level's row: its game and name, as two games share some
/// names (`beavercreek`).
fn level_id(m: &MapEntry<'_>) -> String {
    format!("here-{}-{}", if m.halo1 { "h1" } else { "h2" }, m.stem)
}

pub(super) const OPEN_LEVEL: &str = "Open level";

/// The level menu's words: the open level's name, else **Open level**.
pub(super) fn level_label(app: &App) -> String {
    app.loaded_map().or_else(|| app.loaded_halo1()).map_or_else(|| OPEN_LEVEL.to_owned(), str::to_owned)
}

/// The widest the bar's level menu grows: a long level name is cut in the
/// middle so the menus after it stay on the bar.
const LEVEL_MENU_MAX: f32 = 240.0;

/// [`level_label`] as the bar's menu shows it.
pub(super) fn level_label_fit(ui: &Ui, app: &App) -> String {
    theme::fit_middle(ui, &level_label(app), LEVEL_MENU_MAX)
}

/// The Open level picker's own state: the search and the group shown.
#[derive(Default)]
pub struct LevelPicker {
    query: String,
    tab: usize,
}

/// The picker's groups, as its segments name them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    All,
    Campaign,
    Multiplayer,
    Packages,
    Halo1,
    Shared,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Campaign => "Campaign",
            Self::Multiplayer => "Multiplayer",
            Self::Packages => "Packages",
            Self::Halo1 => "Halo 1",
            Self::Shared => "Shared / UI",
        }
    }

    /// Whether the segment lists the packages under `<data>/maps`.
    fn packages(self) -> bool {
        matches!(self, Self::All | Self::Packages)
    }

    fn holds(self, section: Section) -> bool {
        match self {
            Self::All => true,
            Self::Campaign => section == Section::Halo2Campaign,
            Self::Multiplayer => section == Section::Halo2Multiplayer,
            Self::Packages => false,
            Self::Halo1 => matches!(section, Section::Halo1Campaign | Section::Halo1Multiplayer),
            Self::Shared => section == Section::Shared,
        }
    }
}

/// The global bar's level picker, named for the open level: a search, the groups as segments,
/// then a grid of level cards, each with its picture (or its kind's glyph),
/// its name, and its file and kind. The list grows to its rows and then
/// scrolls. Arrows move between cards; Enter in the search opens the first
/// match.
pub(super) fn level_picker(ui: &Ui, app: &mut App, state: &mut LevelPicker, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) {
    let h = ui.main_viewport().work_size()[1] * 0.8;
    controls::next_popup_size([PICKER_WIDTH, 0.0], [PICKER_WIDTH, h.max(240.0)]);
    let picked = {
        let label = level_label_fit(ui, app);
        let Some(_menu) = controls::menu(ui, &label, "chain-here-menu", "Change level, or close it and stand in Content") else {
            return;
        };
        picker_body(ui, app, state, pictures, gpu)
    };
    match picked {
        Some(Pick::Content) => {
            app.dispatch(crate::app::Action::CloseDoc(crate::app::Doc::Map));
            app.frame.chain.restore(None);
        }
        // The open level again: back to its scenario.
        Some(Pick::Back) => {
            let first = app.scenario_link();
            app.frame.chain.restore(first);
        }
        Some(Pick::Package(key)) => {
            app.frame.chain.restore(None);
            app.dispatch(crate::app::Action::OpenPackageEntry(key));
        }
        Some(Pick::Level(stem, halo1)) => {
            app.frame.chain.restore(None);
            app.dispatch(if halo1 {
                crate::app::Action::SelectHalo1Map(stem)
            } else {
                crate::app::Action::SelectMap(stem)
            });
        }
        None => {}
    }
}

/// What the picker asks for.
#[derive(Clone)]
enum Pick {
    Content,
    Back,
    Level(String, bool),
    /// A package under `<data>/maps`, by its key.
    Package(String),
}

/// The picker's search, segments and cards in the open popup.
fn picker_body(ui: &Ui, app: &App, state: &mut LevelPicker, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<Pick> {
    let here = app.loaded_map().map(str::to_owned);
    let h1 = app.loaded_halo1();
    let rows = level_rows(app);
    let mut pick = None;
    // The top row: the search, the groups, and Close level at the right.
    let full = ui.content_region_avail()[0];
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    theme::search(ui, "here-search", "Search levels", &mut state.query, 220.0);
    let entered = ui.is_item_deactivated() && ui.is_key_pressed(dear_imgui_rs::Key::Enter);
    let packages = app.packages();
    let tabs: Vec<Tab> = [Tab::All, Tab::Campaign, Tab::Multiplayer, Tab::Packages, Tab::Halo1, Tab::Shared]
        .into_iter()
        .filter(|t| {
            *t == Tab::All || rows.iter().any(|(s, _)| t.holds(*s)) || (*t == Tab::Packages && !packages.is_empty())
        })
        .collect();
    state.tab = state.tab.min(tabs.len().saturating_sub(1));
    if tabs.len() > 2 {
        ui.same_line();
        let labels: Vec<&str> = tabs.iter().map(|t| t.label()).collect();
        if let Some(i) = controls::segmented(ui, &labels, "here-tabs", state.tab) {
            state.tab = i;
        }
    }
    let tab = tabs.get(state.tab).copied().unwrap_or(Tab::All);
    if here.is_some() || h1.is_some() {
        let close = "Close level";
        ui.same_line_with_pos(full - controls::button_width(ui, close) + ui.clone_style().item_spacing()[0] + ui.clone_style().window_padding()[0]);
        if controls::ghost(ui, close, "here-repository") {
            pick = Some(Pick::Content);
        }
        ui.set_item_tooltip("Close the level and work on tags and packages in Content");
    }
    if rows.is_empty() && packages.is_empty() {
        ui.dummy([0.0, 8.0]);
        theme::empty_state(ui, theme::icon::DISC, "No levels yet", "Open a disc or a map to stand in a level");
        if pick.is_some() {
            ui.close_current_popup();
        }
        return pick;
    }
    let query = state.query.trim().to_lowercase();
    let shown: Vec<_> = rows
        .iter()
        .filter(|(s, m)| {
            tab.holds(*s)
                && (query.is_empty() || m.label.to_lowercase().contains(&query) || m.stem.to_lowercase().contains(&query))
        })
        .collect();
    let shown_packages: Vec<_> = packages
        .iter()
        .filter(|p| {
            tab.packages()
                && (query.is_empty()
                    || p.label().to_lowercase().contains(&query)
                    || p.map.to_lowercase().contains(&query)
                    || p.dir.to_lowercase().contains(&query))
        })
        .collect();
    if shown.is_empty() && shown_packages.is_empty() {
        ui.dummy([0.0, 8.0]);
        theme::empty_state(ui, theme::icon::SEARCH, "No level matches", "Try another name or file name");
    }
    let width = ui.content_region_avail()[0];
    let columns = (((width + theme::MAP_CARD_GAP) / (theme::MAP_CARD_W + theme::MAP_CARD_GAP)).floor() as usize).max(1);
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([theme::MAP_CARD_GAP, theme::MAP_CARD_GAP]));
    let mut last = None;
    let mut column = 0;
    for (section, m) in &shown {
        // In All, each group under its small caps label.
        if tab == Tab::All && last != Some(*section) {
            last = Some(*section);
            column = 0;
            theme::menu_group(ui, section.label(), width);
        }
        if column > 0 {
            ui.same_line();
        }
        column = (column + 1) % columns;
        let on = if m.halo1 {
            h1 == Some(m.stem)
        } else {
            here.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(m.stem))
        };
        let id = level_id(m);
        let picture = m.card.and_then(|c| c.picture.as_ref()).and_then(|pic| {
            let texture = pictures.picture(gpu, &format!("level-picker-{id}"), pic)?;
            Some((texture, crop(pic.width, pic.height)))
        });
        let line = format!("{}.map \u{b7} {}", m.stem, section.kind());
        let look = theme::MapCardLook {
            picture: picture.map(|(t, (uv0, uv1))| (t, uv0, uv1)),
            glyph: (section.icon(), section.tint()),
            title: m.label,
            line: &line,
            current: on,
        };
        if theme::map_card(ui, &format!("{}###{id}", m.label), &look) {
            pick = Some(if on { Pick::Back } else { Pick::Level(m.stem.to_owned(), m.halo1) });
        }
        if let Some(card) = m.card
            && !card.description.is_empty()
        {
            ui.set_item_tooltip(controls::tooltip(&card.description));
        }
    }
    // Packages last, under their own label in All.
    let opened = app.opened_package();
    for (i, p) in shown_packages.iter().enumerate() {
        if i == 0 && tab == Tab::All {
            theme::menu_group(ui, "Packages", width);
            column = 0;
        }
        if column > 0 {
            ui.same_line();
        }
        column = (column + 1) % columns;
        let key = p.key();
        let on = opened == Some(key.as_str());
        let id = format!("here-package-{key}");
        let picture = app.package_picture(&p.dir).and_then(|pic| {
            let texture = pictures.picture(gpu, &format!("level-picker-{id}"), pic)?;
            Some((texture, crop(pic.width, pic.height)))
        });
        let kind = if p.halo1.is_some() {
            "Converted Halo 1 map"
        } else if p.derived {
            "New map"
        } else {
            "Edit of a disc map"
        };
        let line = format!("{}.map \u{b7} {kind}", p.map);
        let label = p.label();
        let look = theme::MapCardLook {
            picture: picture.map(|(t, (uv0, uv1))| (t, uv0, uv1)),
            glyph: (theme::icon::PACKAGE, theme::level_tint(false, false)),
            title: &label,
            line: &line,
            current: on,
        };
        if theme::map_card(ui, &format!("{label}###{id}"), &look) {
            pick = Some(Pick::Package(key));
        }
        if let Some(description) = p.description.as_deref().filter(|d| !d.is_empty()) {
            ui.set_item_tooltip(controls::tooltip(description));
        }
    }
    if entered && pick.is_none() {
        if let Some((_, m)) = shown.first() {
            pick = Some(Pick::Level(m.stem.to_owned(), m.halo1));
        } else if let Some(p) = shown_packages.first() {
            pick = Some(Pick::Package(p.key()));
        }
    }
    if pick.is_some() {
        ui.close_current_popup();
    }
    pick
}

/// The UVs that crop a `w` by `h` picture to the card's thumbnail,
/// centred.
fn crop(w: u32, h: u32) -> ([f32; 2], [f32; 2]) {
    let want = (theme::MAP_CARD_W - 8.0) / (theme::MAP_CARD_THUMB_H - 4.0);
    let have = w.max(1) as f32 / h.max(1) as f32;
    if have > want {
        let keep = want / have;
        ([(1.0 - keep) * 0.5, 0.0], [(1.0 + keep) * 0.5, 1.0])
    } else {
        let keep = have / want;
        ([0.0, (1.0 - keep) * 0.5], [1.0, (1.0 + keep) * 0.5])
    }
}

/// The card of Space on a chip (`frame::peek_text`), under the bar. It
/// reads the node and moves nothing; Space or Esc closes it.
pub(super) fn peek_card(ui: &Ui, app: &mut App) {
    let Some(address) = app.frame.peek.clone() else {
        return;
    };
    let index = app.index().ok();
    let here = app.loaded_map().map(str::to_owned);
    let package = app.edit_target();
    let scope = frame::scope_for(&app.frame.chain, here.as_deref(), None);
    let peek = frame::peek(&address, index.as_deref(), &scope, package.as_deref(), here.as_deref());
    let pos = ui.main_viewport().work_pos();
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::ALWAYS_AUTO_RESIZE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV_FOCUS;
    ui.window("##studio-peek")
        .flags(flags)
        .position([pos[0] + 10.0, pos[1] + theme::BAR + 6.0], Condition::Always)
        .build(|| {
            ui.text(frame::peek_text(&peek));
            ui.separator();
            ui.text_disabled("Space or Esc: close");
        });
}
