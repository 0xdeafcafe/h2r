//! Breadcrumbs in the global bar (docs/apps/studio/frame.md, "The chain").
//! Following a link restores its bench, and hovering it offers a peek.
//! The bar's level menu also returns to the scenario or Content.

use dear_imgui_rs::{MouseButton, Ui, WindowFlags};

use crate::app::App;
use crate::app::crumbs::{self, Crumb};
use crate::app::frame;
use crate::app::level_catalog::{Entry, OpenWith, What};
use super::controls::{self, MenuItem};
use super::map_list::MapListUi;
use crate::viewport::Gpu;
use crate::theme::{self, icon};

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
                let pinned = app.frame.chain.close_off(i);
                if ui.is_item_hovered() {
                    app.frame.hovered = Some(link.address.clone());
                    let p = frame::peek(&link.address, ix, &link.scope, package.as_deref(), here.as_deref());
                    let peek = frame::peek_text(&p);
                    let peek = if name == full { peek } else { format!("{full} \u{b7} {peek}") };
                    let hint = pinned.unwrap_or("Middle-click or right-click to close");
                    ui.set_item_tooltip(controls::tooltip(&format!("{peek} · {hint}")));
                }
                // Closing a link drops it and the links hopped to from it.
                if pinned.is_none() {
                    let mut close = ui.is_item_clicked_with_button(MouseButton::Middle);
                    if let Some(_popup) = controls::context_menu(ui, &format!("chain-{i}"))
                        && theme::MenuEntry::new("Close").icon(icon::CLOSE).show(ui)
                    {
                        close = true;
                    }
                    if close {
                        let _ = app.frame.chain.close(i);
                    }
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

/// The popup the Maps ribbon's Scenarios row opens (`ui::bar`).
pub(super) const MAPS_POPUP: &str = "##bar-maps-list";

/// The Maps picker's own state: the search and the tab shown (a
/// game's key or Content; the open level's game when none is chosen).
#[derive(Default)]
pub struct LevelPicker {
    /// The path typed in the empty state's source setup: kept until the
    /// source opens.
    source: String,
    /// Why the typed or chosen source did not open, said under the path.
    source_error: Option<String>,
    query: String,
    tab: Option<String>,
}

/// The Maps picker, opened by the Maps ribbon's Scenarios row: a search, the groups as segments,
/// then a grid of level cards, each with its picture (or its kind's glyph),
/// its name, and its file and kind. The list grows to its rows and then
/// scrolls. Arrows move between cards; Enter in the search opens the first
/// match. It opens at `at`, under the Maps ribbon's button.
pub(super) fn maps_popup(
    ui: &Ui,
    app: &mut App,
    state: &mut LevelPicker,
    pictures: &mut MapListUi,
    gpu: &mut Gpu<'_>,
    at: [f32; 2],
) {
    // `shell.dialog {id: "scenarios"}`: closed from here, opened by the bar.
    let close = app.dialogs.take_want_if("scenarios", false);
    app.dialogs.show("scenarios", ui.is_popup_open(MAPS_POPUP) && !close);
    let picked = popup_at(ui, MAPS_POPUP, at, || {
        if close {
            ui.close_current_popup();
            return None;
        }
        let pick = picker_body(ui, app, state, pictures, gpu, Use::Open);
        // A source opens here, so one that does not keeps the picker and
        // its path (`settle_source`). One held by the unsaved-changes
        // prompt closes the picker for the prompt and keeps the path.
        if let Some(Pick::Source(path)) = pick {
            app.dispatch(crate::app::Action::OpenSource(path));
            let close = match app.take_source_outcome() {
                Some(opened) => settle_source(state, opened),
                None => true,
            };
            if close {
                ui.close_current_popup();
            }
            return None;
        }
        pick
    });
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
        // The level opens when its source's import ends (`App::poll_content`).
        Some(Pick::ImportOpen(id, open)) => match app.content_install(&id) {
            Ok(_) => app.open_after_install(open),
            Err(e) => app.error(format!("install: {e}")),
        },
        // Only the scene use returns a scene; a source is opened in the
        // popup, which stays while it does not open.
        Some(Pick::Scene(_) | Pick::Source(_)) | None => {}
    }
}

/// What the picker is for.
#[derive(Clone, Copy)]
pub(super) enum Use<'a> {
    /// Open the level in the editor.
    Open,
    /// Choose a VR test scene (`ui::play::vr_scene`): the host game's levels
    /// only, the stage in place of Close level, `chosen` marked (`None` is
    /// the content stage).
    Scene { chosen: Option<&'a str> },
}

/// The popup `id` at `at`, sized as the picker is, with `body` in it. The
/// pick `body` returns, when it returns one.
fn popup_at(ui: &Ui, id: &str, at: [f32; 2], body: impl FnOnce() -> Option<Pick>) -> Option<Pick> {
    if !ui.is_popup_open(id) {
        return None;
    }
    let h = ui.main_viewport().work_size()[1] * 0.8;
    controls::next_popup_size([PICKER_WIDTH, 0.0], [PICKER_WIDTH, h.max(240.0)]);
    controls::next_popup_at(at, ui);
    let style = theme::popup_style(ui);
    let popup = controls::popup_anchor::begin_placed(ui, id);
    drop(style);
    let _popup = popup?;
    body()
}

/// The popup the VR workspace's scene picker opens (`ui::play::vr_scene`).
pub(super) const SCENE_POPUP: &str = "##vr-scene-picker";

/// The VR scene picker, the Maps picker's own component in its scene use:
/// `Some(Some(stem))` when a level is picked, `Some(None)` for the content
/// stage. It opens at `at`, under the scene button.
pub(super) fn scene_popup(
    ui: &Ui,
    app: &App,
    state: &mut LevelPicker,
    pictures: &mut MapListUi,
    gpu: &mut Gpu<'_>,
    at: [f32; 2],
    chosen: Option<&str>,
) -> Option<Option<String>> {
    let picked = popup_at(ui, SCENE_POPUP, at, || picker_body(ui, app, state, pictures, gpu, Use::Scene { chosen }));
    match picked {
        Some(Pick::Scene(stem)) => Some(Some(stem)),
        Some(Pick::Content) => Some(None),
        _ => None,
    }
}

/// The action that opens a level.
pub(super) fn open_action(open: OpenWith) -> crate::app::Action {
    open.action()
}

/// What the picker asks for.
#[derive(Clone)]
enum Pick {
    Content,
    Back,
    Level(OpenWith),
    /// A source to import, by its id (`Action::InstallContent`).
    Import(String),
    /// A level of a source to import: the import, then the level.
    ImportOpen(String, OpenWith),
    /// A package under `<data>/maps`, by its key.
    Package(String),
    /// A disc image, map or folder to open, from the empty state.
    Source(std::path::PathBuf),
    /// A level's file stem, in the scene use.
    Scene(String),
}

/// The empty picker's source setup: a path to open, or **Choose disc or
/// map…** and **Choose maps folder…** side by side, and the disc folder
/// Studio looks in. A first start reaches a level from here without tags or
/// packages (docs/apps/studio/home.md, "Home"). The path is checked
/// before anything closes: one that is not there, or not a disc image or
/// map, is said under it and stays to be corrected ([`source_problem`]).
fn source_setup(ui: &Ui, app: &App, state: &mut LevelPicker) -> Option<Pick> {
    if let Some(folder) = app.content_folder() {
        ui.text_disabled(format!("Disc folder \u{b7} {}", folder.display()));
    }
    let mut pick = None;
    let open_w = controls::button_width(ui, "Open");
    ui.set_next_item_width((ui.content_region_avail()[0] - open_w - ui.clone_style().item_spacing()[0]).max(64.0));
    let before = state.source.clone();
    let enter = ui
        .input_text("##here-source-path", &mut state.source)
        .hint("Path to a disc image, map or maps folder")
        .enter_returns_true(true)
        .build();
    if state.source != before {
        state.source_error = None;
    }
    ui.same_line();
    let path = state.source.trim();
    if (controls::action_off(ui, "Open", "here-source-open", path.is_empty().then_some("Enter a path")) || enter)
        && !path.is_empty()
    {
        let path = std::path::PathBuf::from(path);
        match source_problem(&path) {
            Some(why) => state.source_error = Some(why),
            None => pick = Some(Pick::Source(path)),
        }
    }
    if let Some(why) = &state.source_error {
        controls::note(ui, why, Some(theme::ERROR));
    }
    // With no levels the source is the way on: Choose disc or map takes the
    // focus as the picker opens (`picker_body` leaves the search alone).
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    if controls::picker(ui, "Choose disc or map", "here-source-choose")
        && let Some(p) = crate::ui::file_dialog::FileDialog::new()
            .set_title("Open a disc image or map")
            .add_filter("Disc image or map", &["iso", "xiso", "map"])
            .pick_file()
    {
        pick = Some(Pick::Source(p));
    }
    ui.same_line();
    if controls::picker(ui, "Choose maps folder", "here-source-folder")
        && let Some(p) = crate::ui::file_dialog::FileDialog::new().set_title("Open a folder of maps").pick_folder()
    {
        pick = Some(Pick::Source(p));
    }
    pick
}

/// Why `path` cannot be a source, before it is opened: nothing there, or a
/// file that is not a disc image or a map. A folder is for the open to
/// read (`App::open_source`).
fn source_problem(path: &std::path::Path) -> Option<String> {
    if !path.exists() {
        return Some(format!("File not found: {}", path.display()));
    }
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    if path.is_file() && !matches!(ext.as_deref(), Some("iso" | "xiso" | "map")) {
        return Some(format!(
            "{} is not a disc image or a map (.iso, .xiso or .map)",
            path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
        ));
    }
    None
}

/// What the picker does with a source's open: it closes once the source is
/// open, and otherwise keeps the path and says why under it.
fn settle_source(state: &mut LevelPicker, opened: Result<(), String>) -> bool {
    match opened {
        Ok(()) => {
            state.source.clear();
            state.source_error = None;
            true
        }
        Err(why) => {
            state.source_error = Some(why);
            false
        }
    }
}

/// The picker's search, tabs and cards in the open popup.
fn picker_body(ui: &Ui, app: &App, state: &mut LevelPicker, pictures: &mut MapListUi, gpu: &mut Gpu<'_>, usage: Use<'_>) -> Option<Pick> {
    let scene = matches!(usage, Use::Scene { .. });
    let here = app.loaded_map().map(str::to_owned);
    let h1 = app.loaded_halo1();
    let mut pick = None;
    // The top row: the search, the tabs, and Close level at the right.
    let full = ui.content_region_avail()[0];
    // The search takes the focus as the picker opens, unless there are no
    // levels to search: then Choose disc or map has it (`source_setup`).
    if ui.is_window_appearing() && (scene || !state.query.trim().is_empty() || !app.level_catalog("").tabs.is_empty()) {
        ui.set_keyboard_focus_here();
    }
    theme::search(ui, "here-search", "Search levels", &mut state.query, 220.0);
    let entered = ui.is_item_deactivated() && ui.is_key_pressed(dear_imgui_rs::Key::Enter);
    let query = state.query.trim().to_lowercase();
    let mut catalog = app.level_catalog(&query);
    if scene {
        // The test runs the host game's levels.
        catalog.tabs.retain(|t| t.key == level_sources::host::GAME);
    }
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
    if let Use::Scene { chosen } = usage {
        let stage = "Content stage";
        ui.same_line_with_pos(full - controls::button_width(ui, stage) + ui.clone_style().item_spacing()[0] + ui.clone_style().window_padding()[0]);
        if controls::ghost(ui, stage, "vr-scene-stage") {
            pick = Some(Pick::Content);
        }
        ui.set_item_tooltip(if chosen.is_none() { "In use: a flat stage with nothing but the content" } else { "A flat stage with nothing but the content" });
    } else if here.is_some() || h1.is_some() {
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
            theme::empty_state(ui, theme::icon::DISC, "No levels yet", "Open a disc image, a map or a folder of maps, or put them in the disc folder");
            if !scene {
                if let Some(p) = source_setup(ui, app, state) {
                    pick = Some(p);
                }
            }
        } else {
            theme::empty_state(ui, theme::icon::SEARCH, "No level matches", "Try another name or file name");
        }
        // A source closes the picker only once it opens (`maps_popup`).
        if pick.is_some() && !matches!(pick, Some(Pick::Source(_))) {
            ui.close_current_popup();
        }
        return pick;
    };
    let width = ui.content_region_avail()[0];
    let columns = (((width + theme::MAP_CARD_GAP) / (theme::MAP_CARD_W + theme::MAP_CARD_GAP)).floor() as usize).max(1);
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([theme::MAP_CARD_GAP, theme::MAP_CARD_GAP]));
    let mut first = None;
    for group in &tab.groups {
        // A scene is a level: a source to import is not one.
        // The menu and shared maps are no place to test either.
        let entries: Vec<&Entry<'_>> = group
            .entries
            .iter()
            .filter(|e| !scene || (matches!(e.what, What::Open(_)) && e.mode != level_sources::Mode::Shared))
            .collect();
        if entries.is_empty() {
            continue;
        }
        theme::menu_group(ui, &group.label, width);
        let mut column = 0;
        for e in entries {
            if column > 0 {
                ui.same_line();
            }
            column = (column + 1) % columns;
            let current = match usage {
                Use::Open => e.current,
                Use::Scene { chosen } => chosen.is_some_and(|c| c.eq_ignore_ascii_case(&e.stem)),
            };
            if let Some(p) = card(ui, &tab.key, e, current, scene, pictures, gpu) {
                pick = Some(p);
            }
            if first.is_none() {
                first = entry_pick(e, scene);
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
        What::Import { .. } | What::ImportOpen { .. } => (theme::icon::PLUS, theme::ACCENT),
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
fn entry_pick(e: &Entry<'_>, scene: bool) -> Option<Pick> {
    if scene {
        return matches!(e.what, What::Open(_)).then(|| Pick::Scene(e.stem.clone()));
    }
    match &e.what {
        What::Open(_) if e.current => Some(Pick::Back),
        What::Open(open) => Some(Pick::Level(open.clone())),
        What::Import { id, .. } => Some(Pick::Import(id.clone())),
        What::ImportOpen { id, open } => Some(Pick::ImportOpen(id.clone(), open.clone())),
        What::Package(key) => Some(Pick::Package(key.clone())),
        What::Locked(_) | What::Unsupported(_) => None,
    }
}

/// One card of the grid, in tab `game` (its game key); what a click on it
/// asks for. A level with no picture draws its poster, the placeholder
/// every surface shares (`theme::welcome::poster_of`).
fn card(ui: &Ui, game: &str, e: &Entry<'_>, current: bool, scene: bool, pictures: &mut MapListUi, gpu: &mut Gpu<'_>) -> Option<Pick> {
    let picture = e.picture.and_then(|pic| {
        let texture = pictures.picture(gpu, &format!("level-picker-{}", e.id), pic)?;
        Some((texture, crop(pic.width, pic.height)))
    });
    let (glyph, tint) = entry_glyph(e);
    let why = match &e.what {
        What::Locked(why) => Some(why.as_str()),
        What::Unsupported(why) => Some(*why),
        _ => None,
    };
    let _off = theme::off(ui, why);
    // A source card (import it, or why not) keeps its glyph.
    let level = !matches!(e.what, What::Import { .. } | What::Unsupported(_));
    let look = theme::MapCardLook {
        picture: picture.map(|(t, (uv0, uv1))| (t, uv0, uv1)),
        poster: level.then(|| theme::welcome::poster_of(game, e.mode)),
        glyph: (glyph, tint),
        title: &e.title,
        line: &e.line,
        current,
    };
    let clicked = theme::map_card(ui, &format!("{}###{}", e.title, e.id), &look);
    if let Some(tip) = e.tooltip() {
        ui.set_item_tooltip(controls::tooltip(&tip));
    }
    if clicked { entry_pick(e, scene) } else { None }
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

/// The card of Space on a chip or row (`frame::peek_rows`), beside the pointer:
/// the type's glyph and the name, the path, then its facts as two columns.
/// It reads the node and moves nothing; Space or Esc closes it, and so do
/// any click and the pointer reaching another row (`frame::peek_stays`).
pub(super) fn peek_card(ui: &Ui, app: &mut App) {
    let Some(address) = app.frame.peek.clone() else {
        return;
    };
    let clicked = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_clicked(b));
    if !frame::peek_stays(&address, app.frame.hovered_before.as_ref(), clicked) {
        app.frame.peek = None;
        return;
    }
    let index = app.index().ok();
    let here = app.loaded_map().map(str::to_owned);
    let package = app.edit_target();
    let scope = frame::scope_for(&app.frame.chain, here.as_deref(), None);
    let peek = frame::peek(&address, index.as_deref(), &scope, package.as_deref(), here.as_deref());
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::ALWAYS_AUTO_RESIZE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV_FOCUS;
    // Beside the pointer where Space was pressed (the row or chip peeked),
    // opening away from the nearer edges; under the bar's left end when
    // the pointer is not on the window.
    let main = controls::Host::main(ui);
    let at = app.frame.peek_at.unwrap_or_else(|| ui.io().mouse_pos());
    let inside = (0..2).all(|i| at[i].is_finite() && at[i] >= main.pos[i] && at[i] <= main.pos[i] + main.size[i]);
    let (host, anchor, offset) = if inside {
        use controls::Anchor as A;
        let anchor = match frame::peek_corner(at, main.pos, main.size) {
            (false, false) => A::TopLeft,
            (true, false) => A::TopRight,
            (false, true) => A::BottomLeft,
            (true, true) => A::BottomRight,
        };
        (controls::Host::point(at), anchor, [16.0, 16.0])
    } else {
        (main, controls::Anchor::TopLeft, [10.0, theme::BAR + 6.0])
    };
    controls::anchored_window(ui, "##studio-peek", host, anchor, offset, flags)
        .build(|| {
            let (glyph, tint) = theme::type_glyph::address(&address);
            ui.text_colored(tint, glyph);
            ui.same_line();
            ui.text(frame::peek_title(&peek));
            if let Some(path) = peek["path"].as_str() {
                ui.text_disabled(path);
            }
            let rows = frame::peek_rows(&peek);
            let left = ui.cursor_pos()[0];
            let column = rows.iter().map(|(label, _)| ui.calc_text_size(label)[0]).fold(0.0, f32::max) + 12.0;
            for (label, value) in &rows {
                ui.text_disabled(label);
                ui.same_line_with_pos(left + column);
                ui.text(value);
            }
            ui.separator();
            ui.text_disabled("Space or Esc closes");
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_path_is_checked_before_it_opens() {
        let t = crate::app::map_cards_tests::Temp::new("source-problem");
        let missing = t.0.join("missing.map");
        assert_eq!(source_problem(&missing), Some(format!("File not found: {}", missing.display())));
        let text = t.0.join("notes.txt");
        std::fs::write(&text, "x").unwrap();
        assert!(source_problem(&text).is_some_and(|why| why.starts_with("notes.txt is not a disc image")));
        let map = t.0.join("Invented.MAP");
        std::fs::write(&map, "x").unwrap();
        assert_eq!(source_problem(&map), None, "the open reads it");
        assert_eq!(source_problem(&t.0), None, "a folder of maps");
    }

    #[test]
    fn a_source_that_does_not_open_keeps_the_picker_and_its_path() {
        let mut state = LevelPicker { source: "/discs/halo2.iso".into(), ..LevelPicker::default() };
        assert!(!settle_source(&mut state, Err("not an Xbox image".into())));
        assert_eq!(state.source, "/discs/halo2.iso");
        assert_eq!(state.source_error.as_deref(), Some("not an Xbox image"));
        assert!(settle_source(&mut state, Ok(())));
        assert!(state.source.is_empty() && state.source_error.is_none());
    }

    #[test]
    fn the_picker_learns_why_a_source_did_not_open() {
        let t = crate::app::map_cards_tests::Temp::new("source-outcome");
        let map = t.0.join("broken.map");
        std::fs::write(&map, "not a map").unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(crate::app::Action::OpenSource(map));
        assert!(matches!(app.take_source_outcome(), Some(Err(_))));
        assert_eq!(app.take_source_outcome(), None, "taken once");
    }
}
