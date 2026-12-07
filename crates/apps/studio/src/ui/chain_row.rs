//! Breadcrumbs in the global bar (docs/apps/studio/frame.md, "The chain").
//! Following a link restores its bench, and hovering it offers a peek.
//! The bar's level menu also returns to the scenario or Content.

use dear_imgui_rs::{Condition, Ui, WindowFlags};

use crate::app::App;
use crate::app::crumbs::{self, Crumb};
use crate::app::frame;
use crate::app::level_catalog::{Entry, OpenWith, What};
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

/// The picker's width, points: four cards and a scrollbar.
const PICKER_WIDTH: f32 = 4.0 * theme::MAP_CARD_W + 3.0 * theme::MAP_CARD_GAP + 2.0 * theme::POPUP_PADDING[0] + 16.0;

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

/// The Open level picker's own state: the search and the tab shown (a
/// game's key or Content; the open level's game when none is chosen).
#[derive(Default)]
pub struct LevelPicker {
    query: String,
    tab: Option<String>,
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
        Some(Pick::Level(open)) => {
            app.frame.chain.restore(None);
            app.dispatch(open_action(open));
        }
        Some(Pick::Import(id)) => app.dispatch(crate::app::Action::InstallContent(id)),
        None => {}
    }
}

/// The action that opens a level.
pub(super) fn open_action(open: OpenWith) -> crate::app::Action {
    match open {
        OpenWith::Content { kind, path, map } => crate::app::Action::OpenContent { kind, path, map },
        OpenWith::SelectHalo1(stem) => crate::app::Action::SelectHalo1Map(stem),
        OpenWith::Select(stem) => crate::app::Action::SelectMap(stem),
    }
}

/// What the picker asks for.
#[derive(Clone)]
enum Pick {
    Content,
    Back,
    Level(OpenWith),
    /// A source to import, by its id (`Action::InstallContent`).
    Import(String),
    /// A package under `<data>/maps`, by its key.
    Package(String),
}

/// The picker's search, tabs and cards in the open popup.
fn picker_body(ui: &Ui, app: &App, state: &mut LevelPicker, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<Pick> {
    let here = app.loaded_map().map(str::to_owned);
    let h1 = app.loaded_halo1();
    let mut pick = None;
    // The top row: the search, the tabs, and Close level at the right.
    let full = ui.content_region_avail()[0];
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    theme::search(ui, "here-search", "Search levels", &mut state.query, 220.0);
    let entered = ui.is_item_deactivated() && ui.is_key_pressed(dear_imgui_rs::Key::Enter);
    let query = state.query.trim().to_lowercase();
    let catalog = app.level_catalog(&query);
    // The open level's game is the tab to start on, else the first.
    let current = catalog
        .tabs
        .iter()
        .find(|t| t.groups.iter().flat_map(|g| &g.entries).any(|e| e.current))
        .map(|t| t.key.clone())
        // A map open that no card names (a hand-opened file) is the host game's.
        .or_else(|| (here.is_some() && h1.is_none()).then(|| level_sources::host::GAME.to_owned()));
    let chosen = state.tab.clone().filter(|k| catalog.tabs.iter().any(|t| t.key == *k)).or(current);
    let at = chosen.and_then(|k| catalog.tabs.iter().position(|t| t.key == k)).unwrap_or(0);
    if catalog.tabs.len() > 1 {
        ui.same_line();
        let labels: Vec<&str> = catalog.tabs.iter().map(|t| t.label.as_str()).collect();
        if let Some(i) = controls::segmented(ui, &labels, "here-tabs", at) {
            state.tab = Some(catalog.tabs[i].key.clone());
        }
    }
    if here.is_some() || h1.is_some() {
        let close = "Close level";
        ui.same_line_with_pos(full - controls::button_width(ui, close) + ui.clone_style().item_spacing()[0] + ui.clone_style().window_padding()[0]);
        if controls::ghost(ui, close, "here-repository") {
            pick = Some(Pick::Content);
        }
        ui.set_item_tooltip("Close the level and work on tags and packages in Content");
    }
    let Some(tab) = catalog.tabs.get(at) else {
        ui.dummy([0.0, 8.0]);
        if query.is_empty() {
            theme::empty_state(ui, theme::icon::DISC, "No levels yet", "Put a disc or a folder of maps in the disc folder, or open one");
        } else {
            theme::empty_state(ui, theme::icon::SEARCH, "No level matches", "Try another name or file name");
        }
        if pick.is_some() {
            ui.close_current_popup();
        }
        return pick;
    };
    let width = ui.content_region_avail()[0];
    let columns = (((width + theme::MAP_CARD_GAP) / (theme::MAP_CARD_W + theme::MAP_CARD_GAP)).floor() as usize).max(1);
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([theme::MAP_CARD_GAP, theme::MAP_CARD_GAP]));
    let mut first = None;
    for group in &tab.groups {
        theme::menu_group(ui, &group.label, width);
        let mut column = 0;
        for e in &group.entries {
            if column > 0 {
                ui.same_line();
            }
            column = (column + 1) % columns;
            if let Some(p) = card(ui, e, pictures, gpu) {
                pick = Some(p);
            }
            if first.is_none() {
                first = entry_pick(e);
            }
        }
    }
    if entered && pick.is_none() {
        pick = first;
    }
    if pick.is_some() {
        ui.close_current_popup();
    }
    pick
}

/// The glyph and tint a level card shows when it has no picture.
pub(super) fn entry_glyph(e: &Entry<'_>) -> (&'static str, [f32; 4]) {
    match &e.what {
        What::Import { .. } => (theme::icon::PLUS, theme::ACCENT),
        What::Package(_) => (theme::icon::PACKAGE, theme::level_tint(false, false)),
        What::Unsupported(_) | What::Locked(_) => (theme::icon::DISC, theme::level_tint(false, false)),
        What::Open(_) => match e.mode {
            level_sources::Mode::Campaign => (theme::icon::MAP, theme::level_tint(true, false)),
            level_sources::Mode::Multiplayer => (theme::icon::SWORDS, theme::level_tint(false, true)),
            level_sources::Mode::Shared => (theme::icon::LAYERS, theme::level_tint(false, false)),
        },
    }
}

/// What a click on `e` asks for.
fn entry_pick(e: &Entry<'_>) -> Option<Pick> {
    match &e.what {
        What::Open(_) if e.current => Some(Pick::Back),
        What::Open(open) => Some(Pick::Level(open.clone())),
        What::Import { id, .. } => Some(Pick::Import(id.clone())),
        What::Package(key) => Some(Pick::Package(key.clone())),
        What::Locked(_) | What::Unsupported(_) => None,
    }
}

/// One card of the grid; what a click on it asks for.
fn card(ui: &Ui, e: &Entry<'_>, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<Pick> {
    let picture = e.picture.and_then(|pic| {
        let texture = pictures.picture(gpu, &format!("level-picker-{}", e.id), pic)?;
        Some((texture, crop(pic.width, pic.height)))
    });
    let (glyph, tint) = entry_glyph(e);
    let off = matches!(e.what, What::Locked(_) | What::Unsupported(_));
    let _off = ui.begin_disabled_with_cond(off);
    let look = theme::MapCardLook {
        picture: picture.map(|(t, (uv0, uv1))| (t, uv0, uv1)),
        glyph: (glyph, tint),
        title: &e.title,
        line: &e.line,
        current: e.current,
    };
    let clicked = theme::map_card(ui, &format!("{}###{}", e.title, e.id), &look);
    let tip = match &e.what {
        What::Locked(why) | What::Unsupported(why) => Some((*why).to_owned()),
        _ => e.tip.clone(),
    };
    if let Some(tip) = tip {
        ui.set_item_tooltip(controls::tooltip(&tip));
    }
    if clicked { entry_pick(e) } else { None }
}

/// The UVs that crop a `w` by `h` picture to the card's thumbnail,
/// centred.
pub(super) fn crop(w: u32, h: u32) -> ([f32; 2], [f32; 2]) {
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
