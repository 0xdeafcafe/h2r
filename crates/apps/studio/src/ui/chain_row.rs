//! The level picker the toolbar's Open tool opens, and the peek card over a
//! place the editor has been (docs/apps/studio/frame.md, "The chain").

use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::ButtonKind;
use crate::ui::kit::form::layout;
use crate::ui::kit::words;
use dear_imgui_rs::{MouseButton, Ui, WindowFlags};

use crate::app::App;
use crate::app::frame;
use crate::app::level_catalog::{Entry, OpenWith, What};
use crate::app::shortcuts::Command;
use crate::ui::kit::tips::{self, Bound};
use super::map_list::MapListUi;
use crate::viewport::Gpu;
use crate::theme;

/// The picker's width, points: four cards and a scrollbar.
fn picker_width() -> f32 {
    use crate::ui::kit::tokens::{size, space};
    4.0 * size::LEVEL_CARD + 3.0 * space::LEVEL_CARD_GAP
        + 2.0 * crate::ui::kit::tokens::density::space().window_padding[0] + theme::look_number("theme.SCROLLBAR_W", theme::SCROLLBAR_W) + 4.0
}

/// The list the toolbar's Open tool opens (`shell::toolbar`).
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
    opening_source: bool,
    query: String,
    tab: Option<String>,
}

/// The Maps picker, opened by the toolbar's Open tool: a search, the groups as segments,
/// then a grid of level cards, each with its picture (or its kind's glyph),
/// its name, and its file and kind. The list grows to its rows and then
/// scrolls. Arrows move between cards; Enter in the search opens the first
/// match. It opens at `at`, under the tool.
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
        if state.opening_source {
            if app.pending().is_some() {
                state.opening_source = false;
                ui.close_current_popup();
                return None;
            }
            if let Some(opened) = app.take_source_outcome() {
                state.opening_source = false;
                if settle_source(state, opened) {
                    ui.close_current_popup();
                    return None;
                }
            } else if let Some(progress) = app.opening_source() {
                crate::ui::kit::words::readout(ui, &format!("Opening {} · {}", progress.label, progress.stage), None);
                let cancel = crate::ui::kit::button::ghost(ui, "Cancel", "here-source-cancel");
                if tips::told(ui, cancel, crate::app::activity::CANCEL_SOURCE) {
                    app.cancel_source_open();
                }
                return None;
            } else {
                state.opening_source = false;
            }
        }
        let pick = picker_body(ui, app, state, pictures, gpu, Use::Open);
        // Keep the path on failure and leave room for an unsaved-changes prompt.
        if let Some(Pick::Source(path)) = pick {
            app.dispatch(crate::app::Action::OpenSource(path));
            let close = match app.take_source_outcome() {
                Some(opened) => settle_source(state, opened),
                None => {
                    state.opening_source = app.opening_source().is_some() && app.pending().is_none();
                    !state.opening_source
                }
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
    /// Choose a VR test scene (`ui::screens::vr`): the host game's levels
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
    let width = picker_width();
    crate::ui::kit::popup_anchor::next_popup_size([width, 0.0], [width, h.max(240.0)]);
    crate::ui::kit::popup_anchor::next_popup_at(at, ui);
    let style = crate::ui::kit::popup_anchor::style(ui);
    let popup = crate::ui::kit::popup_anchor::begin_placed(ui, id);
    drop(style);
    let _popup = popup?;
    body()
}

/// The popup the VR page's scene picker opens (`ui::screens::vr`).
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
        words::muted(ui, format!("Disc folder \u{b7} {}", folder.display()));
    }
    let mut pick = None;
    let open_w = bar::action_width(ui, "Open", ButtonKind::Secondary);
    let path_w = (ui.content_region_avail()[0] - open_w - ui.clone_style().item_spacing()[0]).max(64.0);
    bar::action_group(ui, |row| {
        let before = state.source.clone();
        let enter = row.item(path_w, |ui| {
            crate::ui::kit::field::TextField::new("here-source-path", crate::ui::kit::tips::Tip::new("Path", "A disc image, a map or a folder of maps on this Mac. Enter opens it"), "Path to a disc image, map or maps folder", path_w)
                .on_return()
                .show(ui, &mut state.source)
        });
        if state.source != before {
            state.source_error = None;
        }
        let path = state.source.trim();
        let open = row.action_off("Open", "here-source-open", path.is_empty().then_some("Enter a path"));
        tips::says(ui, "Opens the disc image, map or folder at this path");
        if (open || enter) && !path.is_empty() {
            let path = std::path::PathBuf::from(path);
            match source_problem(&path) {
                Some(why) => state.source_error = Some(why),
                None => pick = Some(Pick::Source(path)),
            }
        }
    });
    if let Some(why) = &state.source_error {
        crate::ui::kit::words::note(ui, why, Some(theme::ERROR));
    }
    // With no levels the source is the way on: Choose disc or map takes the
    // focus as the picker opens (`picker_body` leaves the search alone).
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    bar::action_group(ui, |row| {
        let disc = row.ghost("Choose disc or map\u{2026}", "here-source-choose");
        if tips::told_key(ui, disc, "Picks a disc image or a map file on this Mac and opens it", Bound::Shell(Command::OpenSource))
            && let Some(p) = crate::ui::file_dialog::FileDialog::new()
                .set_title("Open a disc image or map")
                .add_filter("Disc image or map", &["iso", "xiso", "map"])
                .pick_file()
        {
            pick = Some(Pick::Source(p));
        }
        let folder = row.ghost("Choose maps folder\u{2026}", "here-source-folder");
        if tips::told(ui, folder, "Picks a folder on this Mac and lists the maps in it")
            && let Some(p) = crate::ui::file_dialog::FileDialog::new().set_title("Open a folder of maps").pick_folder()
        {
            pick = Some(Pick::Source(p));
        }
    });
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
    let right = if let Use::Scene { chosen } = usage {
        let does = if chosen.is_none() { "In use: a flat stage with nothing but the content" } else { "A flat stage with nothing but the content" };
        Some(("Content stage", "vr-scene-stage", does))
    } else if here.is_some() || h1.is_some() {
        Some(("Close level", "here-repository", "Close the level and work on tags and packages in Content"))
    } else {
        None
    };
    let mut list = None;
    let mut header = |end| match end {
        End::Left => bar::action_group(ui, |row| {
            row.item(220.0, |ui| crate::ui::kit::field::Search::new("here-search", "Search levels", 220.0).show(ui, &mut state.query, &mut false));
            let entered = ui.is_item_deactivated() && ui.is_key_pressed(dear_imgui_rs::Key::Enter);
            let query = state.query.trim().to_lowercase();
            let mut catalog = app.level_catalog(&query);
            if scene {
                // The test runs the host game's levels.
                catalog.tabs.retain(|t| t.key == level_sources::host::GAME);
            }
            // The open level's game is the tab to start on, else the first.
            let current = catalog.tabs.iter()
                .find(|t| t.groups.iter().flat_map(|g| &g.entries).any(|e| e.current))
                .map(|t| t.key.clone())
                // A map open that no card names is the host game's.
                .or_else(|| (here.is_some() && h1.is_none()).then(|| level_sources::host::GAME.to_owned()));
            let chosen = state.tab.clone().filter(|k| catalog.tabs.iter().any(|t| t.key == *k)).or(current);
            let at = chosen.and_then(|k| catalog.tabs.iter().position(|t| t.key == k)).unwrap_or(0);
            if catalog.tabs.len() > 1 {
                let names: Vec<_> = catalog.tabs.iter().map(|t| (t.label.as_str(), "Lists the levels from this game or folder only")).collect();
                let width = crate::ui::kit::tabs::switch_width(ui, &names);
                if let Some(i) = row.item(width, |ui| {
                    let labels: Vec<_> = names.iter().map(|(name, _)| *name).collect();
                    crate::ui::kit::tabs::segmented_tips(ui, &labels, &["Lists the levels from this game or folder only"], "here-tabs", at)
                }) {
                    state.tab = Some(catalog.tabs[i].key.clone());
                }
            }
            list = Some((query, catalog, at, entered));
        }),
        End::Right => {
            if let Some((label, id, does)) = right {
                if tips::told(ui, crate::ui::kit::button::ghost(ui, label, id), does) {
                    pick = Some(Pick::Content);
                }
            }
        }
    };
    if let Some((label, _, _)) = right {
        let width = bar::action_width(ui, label, ButtonKind::Ghost);
        bar::ends(ui, full, width, header);
    } else {
        header(End::Left);
    }
    let (query, catalog, at, entered) = list?;
    let Some(tab) = catalog.tabs.get(at) else {
        ui.dummy([0.0, 8.0]);
        if query.is_empty() {
            crate::ui::kit::feedback::empty_state(ui, theme::icon::DISC, "No levels yet", "Open a disc image, a map or a folder of maps, or put them in the disc folder");
            if !scene {
                if let Some(p) = source_setup(ui, app, state) {
                    pick = Some(p);
                }
            }
        } else {
            crate::ui::kit::feedback::empty_state(ui, theme::icon::SEARCH, "No level matches", "Try another name or file name");
        }
        // A source closes the picker only once it opens (`maps_popup`).
        if pick.is_some() && !matches!(pick, Some(Pick::Source(_))) {
            ui.close_current_popup();
        }
        return pick;
    };
    let width = ui.content_region_avail()[0];
    let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([crate::ui::kit::tokens::space::LEVEL_CARD_GAP, crate::ui::kit::tokens::space::LEVEL_CARD_GAP]));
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
        crate::ui::kit::menu::rich::menu_group(ui, &group.label, width);
        bar::action_group(ui, |row| {
            for e in entries {
                let current = match usage {
                    Use::Open => e.current,
                    Use::Scene { chosen } => chosen.is_some_and(|c| c.eq_ignore_ascii_case(&e.stem)),
                };
                let width = crate::ui::kit::tokens::size::LEVEL_CARD;
                if let Some(p) = row.item(width, |ui| card(ui, &tab.key, e, current, scene, pictures, gpu)) {
                    pick = Some(p);
                }
                if first.is_none() {
                    first = entry_pick(e, scene);
                }
            }
        });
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
/// every surface shares (`crate::ui::kit::card::poster::poster_of`).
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
    let _off = crate::ui::kit::touch::disabled::off(ui, why);
    // A source card (import it, or why not) keeps its glyph.
    let level = !matches!(e.what, What::Import { .. } | What::Unsupported(_));
    let look = crate::ui::kit::card::level::MapCardLook {
        picture: picture.map(|(t, (uv0, uv1))| (t, uv0, uv1)),
        poster: level.then(|| crate::ui::kit::card::poster::poster_of(game, e.mode)),
        glyph: (glyph, tint),
        title: &e.title,
        line: &e.line,
        current,
    };
    let clicked = crate::ui::kit::card::level::map_card(ui, &format!("{}###{}", e.title, e.id), &look);
    if let Some(tip) = e.tooltip() {
        tips::says(ui, crate::ui::kit::tips::tooltip(&tip));
    }
    if clicked { entry_pick(e, scene) } else { None }
}

/// The UVs that crop a `w` by `h` picture to the card's thumbnail,
/// centred.
pub(super) fn crop(w: u32, h: u32) -> ([f32; 2], [f32; 2]) {
    let want = (crate::ui::kit::tokens::size::LEVEL_CARD - 8.0) / (crate::ui::kit::tokens::size::LEVEL_PICTURE - 4.0);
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
    let main = crate::ui::kit::anchored::Host::main(ui);
    let at = app.frame.peek_at.unwrap_or_else(|| ui.io().mouse_pos());
    let inside = (0..2).all(|i| at[i].is_finite() && at[i] >= main.pos[i] && at[i] <= main.pos[i] + main.size[i]);
    let (host, anchor, offset) = if inside {
        use crate::ui::kit::anchored::Anchor as A;
        let anchor = match frame::peek_corner(at, main.pos, main.size) {
            (false, false) => A::TopLeft,
            (true, false) => A::TopRight,
            (false, true) => A::BottomLeft,
            (true, true) => A::BottomRight,
        };
        (crate::ui::kit::anchored::Host::point(at), anchor, [16.0, 16.0])
    } else {
        (main, crate::ui::kit::anchored::Anchor::TopLeft, [10.0, super::shell::chrome::height() + 6.0])
    };
    crate::ui::kit::anchored::anchored_window(ui, "##studio-peek", host, anchor, offset, flags)
        .build(|| {
            crate::ui::kit::icon::lead(ui, theme::type_glyph::address(&address));
            words::body(ui, frame::peek_title(&peek));
            if let Some(path) = peek["path"].as_str() {
                words::muted(ui, path);
            }
            let rows = frame::peek_rows(&peek);
            let labels: Vec<_> = rows.iter().map(|(label, _)| (*label, "")).collect();
            let column = layout::field_column(ui, &labels);
            for (label, value) in &rows {
                layout::fact_row(ui, label, "", value, column, None);
            }
            ui.separator();
            words::muted(ui, "Space or Esc closes");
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
