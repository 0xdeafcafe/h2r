//! Menu commands which need the Studio window (file pickers, viewport
//! settings and the window's game link). The window publishes availability
//! and consumes requests with the same handler that draws each menu item.
use serde_json::json;
use studio_proto::{code, method as m};

use super::{BarEntry, BarTarget};
use crate::api::{P, Reply, err};
use crate::app::{Action, App};

macro_rules! menu_items {
    ($($item:ident => ($id:literal, $menu:literal, $label:literal, $key:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(crate) enum WindowItem { $($item),+ }

        impl WindowItem {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];

            pub fn info(self) -> (&'static str, &'static str, &'static str, &'static str) {
                match self { $(Self::$item => ($id, $menu, $label, $key)),+ }
            }
        }
    };
}

menu_items! {
    NewMap => ("new-map", "File", "New scenario...", ""),
    OpenSource => ("open-source", "File", "Open disc or scenario...", "Cmd+O"),
    OpenFolder => ("open-folder", "File", "Open maps folder...", ""),
    ExportMap => ("export-map", "File", "Export map...", "Shift+Cmd+S"),
    OpenPackage => ("open-package", "File", "Open package...", ""),
    ExportHud => ("export-hud", "File", "Export map with HUD edits...", ""),
    ImportPng => ("import-png", "File", "Import PNG...", ""),
    ExportPng => ("export-png", "File", "Export PNG...", ""),
    OpenPlaylist => ("open-playlist", "File", "Open playlist file...", ""),
    ExportPlaylist => ("export-playlist", "File", "Export playlist file...", ""),
    CommandBar => ("command-bar", "Edit", "Command bar...", "Cmd+K"),
    QuickOpen => ("quick-open", "Edit", "Quick open...", "Cmd+P"),
    Move => ("move-gizmo", "View", "Move gizmo", "W"),
    Rotate => ("rotate-gizmo", "View", "Rotate gizmo", "E"),
    Scale => ("scale-gizmo", "View", "Scale gizmo", "R"),
    Local => ("local-axes", "View", "Gizmo in local axes", "X"),
    SnapGrid => ("snap-grid", "View", "Snap to grid", ""),
    SnapAngles => ("snap-angles", "View", "Snap angles", ""),
    SlideGround => ("slide-ground", "View", "Slide along the ground", ""),
    LightLens => ("light-lens", "View", "Environment", "Shift+Cmd+L"),
    Play => ("play", "View / Game", "Play", "F5"),
    Stop => ("stop", "View / Game", "Stop", "Shift+F5"),
    PauseEditing => ("pause-while-editing", "View / Game", "Pause the game while I edit", ""),
    GameAudio => ("game-audio", "View / Game", "Game audio", ""),
    AimSelect => ("aim-select", "View / Game", "Aim select", ""),
    Pause => ("pause", "View / Game", "Pause", ""),
    Resume => ("resume", "View / Game", "Resume", ""),
    Step => ("step", "View / Game", "Step", ""),
    Edit => ("game-edit", "View / Game", "Edit", ""),
}

impl WindowItem {
    pub fn shortcut(self, app: &App) -> &'static str {
        if self == Self::ExportMap && !app.surface().is_map() {
            ""
        } else {
            self.info().3
        }
    }
}

/// A command of the global bar's workspace menus (`ui::bar`): what it is
/// called, which menu holds it, its icon and what it does in one line.
/// The bar's rich menus and the command bar ([`entries`]) read the same
/// rows, so a title is never spelled two ways.
pub(crate) struct BarItem {
    pub id: &'static str,
    pub menu: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub explain: &'static str,
}

const fn bar(id: &'static str, menu: &'static str, icon: &'static str, title: &'static str, explain: &'static str) -> BarItem {
    BarItem { id, menu, icon, title, explain }
}

pub(crate) const BAR_ITEMS: &[BarItem] = {
    use crate::theme::icon as i;
    &[
        bar("maps", "Content", i::MAP, "Scenarios", "Pick a scenario to open, or close the open one"),
        bar("rules-script", "Content", i::TERMINAL, "Game types", "Write a .rules game type script and check it"),
        bar("game-variants", "Content", i::SLIDERS, "Game variants", "Make a game variant: pick a type, set its rules, save it"),
        bar("forge", "Content", i::PENCIL_RULER, "Forge", "Edit the open level as a map variant: place, move, save"),
        bar("playlists", "Content", i::LOG, "Playlists", "Which maps and variants a playlist rotates"),
        bar("skulls", "Content", i::SHIELD, "Skulls", "Skull sets: which skulls are on and our skulls' effects"),
        bar("campaigns", "Content", i::FLAG, "Campaigns", "Ordered missions of Halo 1, 2 and 3 levels"),
        bar("text", "Content", i::SCROLL, "Strings", "Search and edit the maps' strings and labels"),
        bar("games", "Content", i::DISC, "Games", "The discs and games installed in your disc folder"),
        bar("films", "Content", i::IMAGE, "Films & Screenshots", "Watch recorded games and browse your screenshots"),
        bar("all", "Content", i::FOLDER_OPEN, "All", "Every tag of every kind, with no filter"),
        bar("tags", "Content", i::TREE, "Tags", "Browse every tag in the store, across all maps"),
        bar("map-tags", "Content", i::LAYERS, "Scenario tags", "The open level's tags and what uses each one"),
        bar("lightmaps", "Content", i::SPARKLES, "Generate lightmaps...", "Bake lightmaps for maps, one after another"),
        bar("bake-lightmaps", "Content", i::SPARKLES, "Bake lightmaps", "Bake the open level's lightmaps and show them at once"),
        bar("fonts", "Content", i::PENCIL_RULER, "Fonts", "Edit the game's fonts, glyph by glyph"),
        bar("engine-vr", "Engine", i::FOCUS, "VR", "Test scenes, hands and weapon grips in a headset"),
        bar("engine-ui", "Engine", i::MAXIMIZE, "UI", "The game's menus and screens, laid out and checked"),
        bar("engine-hud", "Engine", i::SLIDERS, "HUD", "The in-game HUD: meters, reticles and text"),
        bar("engine-session", "Engine", i::RUN, "Session", "The running game: its link, state and timing"),
        bar("engine-rendering", "Engine", i::LAYERS, "Rendering", "The game's render passes, with Off and Solo on each"),
        bar("engine-objects", "Engine", i::BOX, "Objects", "The objects alive in the running game"),
        bar("engine-simulations", "Engine", i::RUN, "Playtests and Simulations", "Launch in a game type, simulate superbounce, check readiness"),
        bar("engine-benchmarking", "Engine", i::COG, "Benchmarking", "The game's frame timing and render pass groups"),
        bar("engine-patches", "Engine", i::ALERT, "Patches", "The edits the running engine has not taken yet"),
    ]
};

/// The bar command `id` ([`BAR_ITEMS`]).
pub(crate) fn bar_item(id: &str) -> &'static BarItem {
    BAR_ITEMS.iter().find(|item| item.id == id).unwrap_or_else(|| panic!("no bar item {id:?}"))
}

#[derive(Default)]
pub(crate) struct WindowMenus {
    pub enabled: Vec<WindowItem>,
    pub queued: Vec<WindowItem>,
}

/// The window and socket use the same item id. On a headless editor an
/// agent can use the underlying document methods with explicit paths.
pub(crate) fn request(app: &mut App, window: bool, p: &P) -> Reply {
    let id = p.str("item")?;
    let item = WindowItem::ALL
        .iter()
        .copied()
        .find(|i| i.info().0 == id)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("unknown menu item {id:?}")))?;
    if !window {
        return Err(err(code::REFUSED, "this item needs the Studio window"));
    }
    if !app.window_menus.enabled.contains(&item) {
        return Err(err(
            code::REFUSED,
            format!("{} is unavailable", item.info().2),
        ));
    }
    app.window_menus.queued.push(item);
    Ok(json!({"queued": id}))
}

pub(crate) fn entries(app: &App) -> Vec<BarEntry> {
    let mut rows = Vec::new();
    let mut add = |id: &str, label: &str, menu: &str, shortcut: &str, target| {
        rows.push(BarEntry {
            id: format!("menu:{id}"),
            kind: "command",
            label: label.into(),
            detail: menu.into(),
            shortcut: shortcut.into(),
            target,
            field: None,
        });
    };
    for &item in WindowItem::ALL {
        let (id, menu, label, _) = item.info();
        let target = if app.window_menus.enabled.contains(&item) {
            BarTarget::Method {
                name: m::SHELL_MENU,
                params: json!({"item":id}),
            }
        } else {
            BarTarget::Disabled
        };
        add(id, label, menu, item.shortcut(app), target);
    }
    for (id, action) in [
        ("engine-vr", Action::OpenEngineVr),
        ("game-variants", Action::GameSetup(crate::app::game_setup::SetupAction::Page(crate::app::game_setup::SetupPage::Variants))),
        ("forge", Action::OpenForge),
        ("skulls", Action::GameSetup(crate::app::game_setup::SetupAction::Page(crate::app::game_setup::SetupPage::Skulls))),
        ("campaigns", Action::GameSetup(crate::app::game_setup::SetupAction::Page(crate::app::game_setup::SetupPage::Campaigns))),
        ("engine-ui", Action::SetTool(crate::app::ToolKind::UiScreens)),
        ("engine-hud", Action::SetTool(crate::app::ToolKind::Hud)),
        ("engine-benchmarking", Action::OpenEngineBench),
        ("text", Action::OpenText),
        ("fonts", Action::OpenFonts),
        ("bake-lightmaps", Action::BakeLightmaps),
        ("films", Action::OpenFilms),
    ] {
        let item = bar_item(id);
        add(id, item.title, item.menu, "", BarTarget::Action(action));
    }
    add("new-cinematic", "New cinematic", "Cinematics", "", BarTarget::Action(Action::OpenCinematicDrafts { create: true }));
    add("cinematic-drafts", "Cinematic drafts", "Cinematics", "", BarTarget::Action(Action::OpenCinematicDrafts { create: false }));
    let front = app.front_doc();
    let action = front
        .filter(|doc| app.in_game_available(*doc).is_ok())
        .map(|doc| Action::PreviewInGame(Some(doc)));
    add(
        "preview-in-game",
        "In game",
        "View / Preview",
        "Cmd+Enter",
        action.map(BarTarget::Action).unwrap_or(BarTarget::Disabled),
    );
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Every bar command has a unique id, an icon and a one-line
    /// explainer of 60 characters or fewer.
    #[test]
    fn bar_items_explain_themselves_in_one_short_line() {
        let ids: HashSet<_> = BAR_ITEMS.iter().map(|item| item.id).collect();
        assert_eq!(ids.len(), BAR_ITEMS.len());
        for item in BAR_ITEMS {
            assert!(!item.icon.is_empty() && !item.title.is_empty(), "{}", item.id);
            let n = item.explain.chars().count();
            assert!((1..=60).contains(&n) && !item.explain.contains('\n'), "{}: {n} characters", item.id);
        }
        // The command bar lists them under the bar's titles.
        let rows = entries(&App::new());
        let vr = rows.iter().find(|row| row.id == "menu:engine-vr").unwrap();
        assert_eq!((vr.label.as_str(), vr.detail.as_str()), ("VR", "Engine"));
        let fonts = rows.iter().find(|row| row.id == "menu:fonts").unwrap();
        assert_eq!((fonts.label.as_str(), fonts.detail.as_str()), ("Fonts", "Content"));
    }

    #[test]
    fn listed_menu_alias_queues_the_same_window_item() {
        let mut app = App::new();
        app.window_menus.enabled.push(WindowItem::OpenSource);
        let rows = entries(&app);
        let ids: HashSet<_> = rows.iter().map(|row| &row.id).collect();
        assert_eq!(ids.len(), rows.len());
        let row = rows
            .iter()
            .find(|row| row.label == "Open disc or scenario...")
            .unwrap();
        assert_eq!(row.shortcut, "Cmd+O");
        let BarTarget::Method { name, params } = &row.target else {
            panic!("missing window action")
        };
        assert_eq!(*name, "shell.menu");
        assert!(request(&mut app, false, &P(params)).is_err());
        assert!(app.window_menus.queued.is_empty());
        assert_eq!(
            request(&mut app, true, &P(params)).unwrap()["queued"],
            "open-source"
        );
        assert_eq!(app.window_menus.queued, [WindowItem::OpenSource]);
        app.window_menus.enabled.clear();
        assert!(request(&mut app, true, &P(params)).is_err());
        assert_eq!(app.window_menus.queued.len(), 1);
    }
}
