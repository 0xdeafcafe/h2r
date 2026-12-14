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
    NewMap => ("new-map", "File", "New map...", ""),
    NewAsset => ("new-asset", "File", "New picture...", ""),
    OpenSource => ("open-source", "File", "Open disc or scenario...", "Cmd+O"),
    OpenFolder => ("open-folder", "File", "Open maps folder...", ""),
    ExportMap => ("export-map", "File", "Export map...", "Shift+Cmd+S"),
    OpenPackage => ("open-package", "File", "Open package...", ""),
    DeviceBuilds => ("device-builds", "File", "Device builds", ""),
    ExportHud => ("export-hud", "File", "Export map with HUD edits...", ""),
    ImportMesh => ("import-mesh", "File", "New map from mesh...", ""),
    ReplaceStructure => ("replace-structure", "File", "Replace structure from mesh...", ""),
    ExportStructure => ("export-structure", "File", "Export structure as GLB...", ""),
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
/// rows. A tile can abbreviate a long command title.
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
        bar("game-modes", "Rules", i::SWORDS, "Browse rules...", "Choose a script or set up its map"),
        bar("firefight", "Rules", i::USERS, "Firefight", "Waves, drops and crates on a multiplayer map"),
        bar("siege", "Rules", i::FLAG, "Siege", "Phases, sites, spawns and gates on a multiplayer map"),
        bar("rules-script", "Rules", i::TERMINAL, "Script editor", "Write and check a .rules file"),
        bar("game-variants", "Rules", i::SLIDERS, "Game variants", "Make a game variant: pick a type, set its rules, save it"),
        bar("forge", "Content", i::PENCIL_RULER, "Forge", "Edit the open level as a map variant: place, move, save"),
        bar("playlists", "Rules", i::LOG, "Playlists", "Which maps and variants a playlist rotates"),
        bar("skulls", "Rules", i::SHIELD, "Skulls", "Skull sets: which skulls are on and our skulls' effects"),
        bar("campaigns", "Rules", i::FLAG, "Campaigns", "Ordered missions of Halo 1, 2 and 3 levels"),
        bar("text", "Content", i::SCROLL, "Strings", "Search and edit the maps' strings and labels"),
        bar("games", "Content", i::DISC, "Games", "The discs and games installed in your disc folder"),
        bar("films", "Content", i::PLAY, "Films & Screenshots", "Watch recorded games and browse your screenshots"),
        bar("all", "Content", i::FOLDER_OPEN, "Clear tag filters", "Show all tags in the library"),
        bar("tags", "Content", i::TREE, "Tags", "Browse every tag in the store, across all maps"),
        bar("map-tags", "Content", i::LAYERS, "Scenario tags", "The open level's tags and what uses each one"),
        bar("lightmaps", "Content", i::SPARKLES, "Lightmaps", "Each BSP's lightmap, the shading views, and Bake"),
        bar("imports", "Content", i::PACKAGE, "Imports...", "Halo 1 and 3 conversions: state, failures and gaps"),
        bar("sky", "Content", i::MOUNTAIN, "Sky", "Turn the level's own skybox on in 3D and move its bodies"),
        bar("water", "Content", i::PALETTE, "Water", "Drag out water on the open level, then pull its height"),
        bar("fonts", "Content", i::PENCIL_RULER, "Fonts", "Edit the game's fonts, glyph by glyph"),
        bar("engine-vr", "Engine", i::FOCUS, "VR", "Test scenes, hands and weapon grips in a headset"),
        bar("engine-ui", "Engine", i::MAXIMIZE, "UI", "The game's menus and screens, laid out and checked"),
        bar("engine-hud", "Engine", i::SLIDERS, "HUD", "The in-game HUD: meters, reticles and text"),
        bar("engine-session", "Engine", i::RUN, "Session", "The running game: its link, state and timing"),
        bar("engine-rendering", "Engine", i::LAYERS, "Rendering", "The game's render passes, with Off and Solo on each"),
        bar("engine-objects", "Engine", i::BOX, "Objects", "The objects alive in the running game"),
        bar("engine-physics", "Engine", i::MOVE, "Physics", "Edit shapes, step game ticks and track bodies and contacts"),
        bar("map-review", "Engine", i::ALERT, "Map Review", "Check starts, geometry, navigation and dark areas"),
        bar("engine-simulations", "Engine", i::PLAY, "Playtests and Simulations", "Launch in a game type, simulate superbounce, check readiness"),
        bar("engine-benchmarking", "Engine", i::COG, "Benchmarking", "The game's frame timing and render pass groups"),
        bar("engine-patches", "Engine", i::DIFF, "Patches", "The edits the running engine has not taken yet"),
    ]
};

/// Group order is shared by the bar and shell.menus. Context actions
/// remain available by id without duplicating them in the ribbon.
pub(crate) type Groups = &'static [(&'static str, &'static [&'static str])];
pub(crate) const CONTENT_GROUPS: Groups = &[
    ("Scenario", &["maps", "new-map", "map-tags", "forge"]),
    ("Environment", &["sky", "water", "lightmaps"]),
    ("Library", &["tags", "new-asset", "text", "fonts", "films"]),
    ("Sources", &["games", "imports"]),
];
pub(crate) const RULES_GROUPS: Groups = &[
    ("Scripts", &["game-modes", "rules-script"]),
    ("Settings and rotation", &["game-variants", "playlists", "skulls", "campaigns"]),
];
pub(crate) const ENGINE_GROUPS: Groups = &[
    ("Interface", &["engine-ui", "engine-hud", "engine-vr"]),
    ("Live game", &["engine-session", "engine-rendering", "engine-objects", "engine-patches"]),
    ("Test and measure", &["engine-physics", "engine-simulations", "map-review", "engine-benchmarking"]),
];

pub(crate) fn content_group(id: &str) -> Option<&'static str> {
    match id {
        "all" => Some("Library"),
        "firefight" | "siege" => Some("Scripts"),
        _ => [CONTENT_GROUPS, RULES_GROUPS, ENGINE_GROUPS].into_iter().flatten()
            .find(|(_, ids)| ids.contains(&id)).map(|(group, _)| *group),
    }
}

/// The New picture dialog's Codex rows: each runs the `codex.*` method of the
/// same name. `(id, label, method)`.
pub(crate) const ACCOUNT_METHODS: &[(&str, &str, &str)] = &[
    ("codex-status", "Codex status", "codex.status"),
    ("codex-sign-in", "Codex: Sign in", "codex.sign_in"),
    ("codex-sign-out", "Codex: Sign out", "codex.sign_out"),
    ("codex-test", "Codex: Test", "codex.test"),
];

/// The method picture row `id` runs.
pub(crate) fn account_method(id: &str) -> Option<&'static str> {
    ACCOUNT_METHODS.iter().find(|row| row.0 == id).map(|row| row.2)
}

/// The bar command `id` ([`BAR_ITEMS`]).
pub(crate) fn bar_item(id: &str) -> &'static BarItem {
    BAR_ITEMS.iter().find(|item| item.id == id).unwrap_or_else(|| panic!("no bar item {id:?}"))
}

#[derive(Default)]
pub(crate) struct WindowMenus {
    pub enabled: Vec<WindowItem>,
    pub disabled: Vec<(WindowItem, &'static str)>,
    pub queued: Vec<WindowItem>,
}

impl WindowMenus {
    fn reason(&self, item: WindowItem) -> Option<&'static str> {
        self.disabled.iter().find(|(id, _)| *id == item).map(|(_, why)| *why)
    }
}

/// The Live account menu's id: it holds sign-in fields, so it is the
/// `live.*` methods, and `shell.menu` answers with the status.
pub(crate) const ACCOUNT: &str = "account";

/// The New picture dialog's Codex section: it is the `codex.*` methods too.
pub(crate) const CODEX: &str = "codex";

/// Every menu item an agent can name: its id, the menu that holds it, its
/// label and shortcut, how it runs and whether it can now. The window's
/// items (`shell.menu` queues them for the next frame), the bar's
/// workspace commands (run at once) and the Live account (its own
/// methods).
pub(crate) fn listing(app: &App) -> Vec<serde_json::Value> {
    let mut out: Vec<serde_json::Value> = WindowItem::ALL
        .iter()
        .map(|&item| {
            let (id, menu, label, _) = item.info();
            json!({
                "id": id, "menu": menu, "label": label, "shortcut": item.shortcut(app),
                "kind": "window", "enabled": app.window_menus.enabled.contains(&item),
                "reason": app.window_menus.reason(item),
            })
        })
        .collect();
    for row in entries(app) {
        let id = row.id.strip_prefix("menu:").unwrap_or(&row.id);
        if WindowItem::ALL.iter().any(|i| i.info().0 == id) {
            continue;
        }
        out.push(json!({
            "id": id, "menu": row.detail, "group": content_group(id), "label": row.label, "shortcut": row.shortcut,
            "kind": "bar", "enabled": !matches!(row.target, BarTarget::Disabled),
        }));
    }
    for item in &mut out {
        if item["id"] == "new-map" || item["id"] == "new-asset" {
            item["group"] = json!(content_group(item["id"].as_str().unwrap()));
            item["bar_menu"] = json!("Content");
        }
    }
    for (id, label, method) in ACCOUNT_METHODS {
        out.push(json!({
            "id": id, "menu": "Content", "group": "New picture", "label": label, "shortcut": "",
            "kind": "method", "enabled": true, "methods": [method],
        }));
    }
    out.push(json!({
        "id": CODEX, "menu": "Content", "group": "New picture", "label": "Codex", "shortcut": "",
        "kind": "method", "enabled": true,
        "methods": ["codex.status", "codex.model", "codex.sign_in", "codex.sign_out", "codex.test", "asset.new.open"],
    }));
    out.push(json!({
        "id": ACCOUNT, "menu": "Account", "label": "Live", "shortcut": "",
        "kind": "method", "enabled": true, "methods": ["live.status", "live.sign_in", "live.sign_out"],
    }));
    // The menus in the order the bar draws them; the items of a menu keep theirs.
    out.sort_by_key(|row| menu_rank(row["menu"].as_str().unwrap_or("")));
    out
}

/// The menus as the bar orders them: the window's own, then Content, Engine
/// and Account. A menu named for two (`View / Game`) sits with the first.
pub(crate) const MENU_ORDER: &[&str] =
    &["Studio", "File", "Edit", "View", "Game", "Window", "Help", "Content", "Rules", "Engine", "Account"];

/// Where a menu sits in [`MENU_ORDER`]; one the bar does not name goes last.
pub(crate) fn menu_rank(menu: &str) -> usize {
    let first = menu.split(" / ").next().unwrap_or(menu);
    MENU_ORDER.iter().position(|m| *m == first).unwrap_or(MENU_ORDER.len())
}

/// A menu item's id, from what an agent wrote: the id, or its label in
/// any case.
pub(crate) fn resolve(app: &App, item: &str) -> Option<String> {
    let want = item.trim().to_lowercase();
    listing(app).into_iter().find_map(|row| {
        let (id, label) = (row["id"].as_str()?, row["label"].as_str()?);
        (id.to_lowercase() == want || label.to_lowercase() == want).then(|| id.to_owned())
    })
}

/// `unknown menu item "x"`, naming every valid id.
pub(crate) fn unknown(app: &App, item: &str) -> agent_proto::RpcError {
    let ids: Vec<String> = listing(app)
        .iter()
        .filter_map(|r| r["id"].as_str().map(str::to_owned))
        .collect();
    err(
        code::INVALID_PARAMS,
        format!("unknown menu item {item:?}: the ids are {} (shell.menus lists them with their menus and labels)", ids.join(", ")),
    )
}

/// `shell.menus`: [`listing`], from one menu (`menu`, a word of its name)
/// and/or whose id or label holds `match`.
pub(crate) fn list(app: &App, p: &P) -> Reply {
    let menu = p.opt_str("menu")?.map(str::to_lowercase);
    let word = p.opt_str("match")?.map(str::to_lowercase);
    let items: Vec<_> = listing(app)
        .into_iter()
        .filter(|r| {
            let has = |k: &str, w: &str| r[k].as_str().is_some_and(|s| s.to_lowercase().contains(w));
            menu.as_deref().is_none_or(|m| has("menu", m) || has("bar_menu", m))
                && word.as_deref().is_none_or(|w| has("id", w) || has("label", w))
        })
        .collect();
    Ok(json!({"items": items}))
}

/// The window and socket use the same item id. On a headless editor an
/// agent can use the underlying document methods with explicit paths.
pub(crate) fn request(app: &mut App, window: bool, p: &P) -> Reply {
    let asked = p.str("item")?;
    let id = resolve(app, asked).ok_or_else(|| unknown(app, asked))?;
    let Some(item) = WindowItem::ALL.iter().copied().find(|i| i.info().0 == id) else {
        // A bar item or the account: the caller runs it ([`bar_target`]).
        return Err(err(code::INVALID_PARAMS, format!("{id} is not a window item")));
    };
    if !window {
        return Err(err(code::REFUSED, "this item needs the Studio window"));
    }
    if !app.window_menus.enabled.contains(&item) {
        return Err(err(
            code::REFUSED,
            format!("{} — {}", item.info().2, app.window_menus.reason(item).unwrap_or("Wait for the Studio window")),
        ));
    }
    app.window_menus.queued.push(item);
    Ok(json!({"queued": id}))
}

/// Whether `id` is one of the window's own items ([`WindowItem`]).
pub(crate) fn is_window_item(id: &str) -> bool {
    WindowItem::ALL.iter().any(|i| i.info().0 == id)
}

/// Why bar row `id` cannot run now, in the editor's words: the rows of the
/// open scenario with none open.
pub(crate) fn off_reason(app: &App, id: &str) -> Option<&'static str> {
    use crate::ui::content_rows::Row;
    let row = match id {
        "map-tags" => Row::MapTags,
        "engine-physics" => Row::EnginePhysics,
        "map-review" => Row::MapReview,
        "engine-simulations" => Row::EngineSimulations,
        "engine-patches" => Row::EnginePatches,
        _ => return None,
    };
    row.needs_scenario().filter(|_| !app.session.is_open())
}

/// What `shell.menu` runs for a non-window item `id`: the bar's target.
pub(crate) fn bar_target(app: &App, id: &str) -> Option<BarTarget> {
    entries(app)
        .into_iter()
        .find(|row| row.id.strip_prefix("menu:") == Some(id))
        .map(|row| row.target)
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
    use crate::ui::content_rows::Row;
    for (id, action) in [
        ("maps", Action::Row(Row::Maps)),
        ("games", Action::Row(Row::Games)),
        ("all", Action::Row(Row::All)),
        ("tags", Action::Row(Row::Tags)),
        ("map-tags", Action::Row(Row::MapTags)),
        ("lightmaps", Action::Row(Row::Lightmaps)),
        ("imports", Action::Row(Row::Imports)),
        ("playlists", Action::Row(Row::Playlists)),
        ("rules-script", Action::Row(Row::RulesScript)),
        ("engine-session", Action::Row(Row::EngineSession)),
        ("engine-rendering", Action::Row(Row::EngineRendering)),
        ("engine-objects", Action::Row(Row::EngineObjects)),
        ("engine-physics", Action::Row(Row::EnginePhysics)),
        ("map-review", Action::Row(Row::MapReview)),
        ("engine-simulations", Action::Row(Row::EngineSimulations)),
        ("engine-patches", Action::Row(Row::EnginePatches)),
        ("engine-vr", Action::OpenEngineVr),
        ("game-variants", Action::GameSetup(crate::app::game_setup::SetupAction::Page(crate::app::game_setup::SetupPage::Variants))),
        ("forge", Action::OpenForge),
        ("game-modes", Action::GameSetup(crate::app::game_setup::SetupAction::Hub(true))),
        ("firefight", Action::GameSetup(crate::app::game_setup::SetupAction::OpenMode(crate::app::game_setup::MapMode::Firefight))),
        ("siege", Action::GameSetup(crate::app::game_setup::SetupAction::OpenMode(crate::app::game_setup::MapMode::Siege))),
        ("skulls", Action::GameSetup(crate::app::game_setup::SetupAction::Page(crate::app::game_setup::SetupPage::Skulls))),
        ("campaigns", Action::GameSetup(crate::app::game_setup::SetupAction::Page(crate::app::game_setup::SetupPage::Campaigns))),
        ("engine-ui", Action::SetTool(crate::app::ToolKind::UiScreens)),
        ("engine-hud", Action::SetTool(crate::app::ToolKind::Hud)),
        ("engine-benchmarking", Action::OpenEngineBench),
        ("text", Action::OpenText),
        ("fonts", Action::OpenFonts),
        ("sky", Action::OpenSky),
        ("water", Action::PlaceWater),
        ("films", Action::OpenFilms),
    ] {
        let item = bar_item(id);
        let off = matches!(&action, Action::Row(row) if row.needs_scenario().is_some()) && !app.session.is_open();
        add(id, item.title, item.menu, "", if off { BarTarget::Disabled } else { BarTarget::Action(action) });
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

    #[test]
    fn pictures_belong_to_content_and_live_only_lists_the_account() {
        let app = App::new();
        let rows = listing(&app);
        let find = |id: &str| rows.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(find("new-asset")["bar_menu"], "Content");
        assert_eq!(find("codex")["menu"], "Content");
        assert_eq!(find("game-modes")["menu"], "Rules");
        assert_eq!(rows.iter().filter(|r| r["menu"] == "Account").count(), 1);
    }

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
        for id in ["engine-physics", "map-review"] {
            assert!(rows.iter().any(|row| row.id == format!("menu:{id}")));
            assert!(off_reason(&App::new(), id).is_some());
        }
        let vr = rows.iter().find(|row| row.id == "menu:engine-vr").unwrap();
        assert_eq!((vr.label.as_str(), vr.detail.as_str()), ("VR", "Engine"));
        // One Lightmaps row opens the window; no row bakes in one click.
        assert!(rows.iter().any(|row| row.id == "menu:lightmaps" && row.label == "Lightmaps"));
        assert!(!rows.iter().any(|row| row.id == "menu:bake-lightmaps"));
        let fonts = rows.iter().find(|row| row.id == "menu:fonts").unwrap();
        assert_eq!((fonts.label.as_str(), fonts.detail.as_str()), ("Fonts", "Content"));
    }

    /// Every bar row, every Content group row and every Codex row has an id
    /// `shell.menus` lists, and every Content row sits in one group.
    #[test]
    fn every_menu_row_has_an_id_and_the_content_rows_a_group() {
        let app = App::new();
        let listed: HashSet<String> = listing(&app).iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect();
        for item in BAR_ITEMS {
            assert!(listed.contains(item.id), "{} has no shell.menus id", item.id);
            let groups = [CONTENT_GROUPS, RULES_GROUPS, ENGINE_GROUPS].into_iter().flatten()
                .filter(|(_, ids)| ids.contains(&item.id)).count();
            let context = matches!(item.id, "all" | "firefight" | "siege");
            assert_eq!(groups, usize::from(!context), "{}", item.id);
            assert!(content_group(item.id).is_some());
        }
        for (menu, groups) in [("Content", CONTENT_GROUPS), ("Rules", RULES_GROUPS), ("Engine", ENGINE_GROUPS)] {
            for (name, ids) in groups {
                assert!(!ids.is_empty());
                for id in *ids {
                    assert!(listed.contains(*id), "{id}");
                    assert_eq!(content_group(id), Some(*name));
                    if !matches!(*id, "new-map" | "new-asset") {
                        assert_eq!(bar_item(id).menu, menu);
                    }
                }
            }
        }
        for (id, _, method) in ACCOUNT_METHODS {
            assert!(listed.contains(*id) && account_method(id) == Some(*method), "{id}");
        }
        let heads: Vec<&str> = CONTENT_GROUPS.iter().map(|g| g.0).collect();
        assert_eq!(heads, ["Scenario", "Environment", "Library", "Sources"]);
    }

    /// The rows of the open scenario are off with none open, and say why in
    /// the editor's words.
    #[test]
    fn the_rows_of_the_open_scenario_are_off_without_one() {
        let app = App::new();
        let rows = entries(&app);
        let row = rows.iter().find(|r| r.id == "menu:map-tags").unwrap();
        assert!(matches!(row.target, BarTarget::Disabled));
        assert_eq!(off_reason(&app, "map-tags"), Some("Open a scenario first: it lists that scenario's tags"));
        let games = rows.iter().find(|r| r.id == "menu:games").unwrap();
        assert!(matches!(games.target, BarTarget::Action(_)));
        assert_eq!(off_reason(&app, "games"), None);
    }

    /// Firefight and Siege are always listed and on: with no multiplayer
    /// map open they open the Rules browser on the mode, which
    /// says how to get one.
    #[test]
    fn firefight_and_siege_are_listed_and_on_without_a_map() {
        let mut app = App::new();
        let rows = listing(&app);
        for id in ["game-modes", "firefight", "siege"] {
            let row = rows.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(row["enabled"], true, "{id}");
            assert_eq!(row["group"], "Scripts", "{id}");
        }
        assert_eq!(bar_item("rules-script").title, "Script editor");
        let Some(BarTarget::Action(action)) = bar_target(&app, "siege") else { panic!("siege runs an action") };
        app.dispatch(action);
        assert!(app.game_setup.hub);
        assert_eq!(app.game_setup.hub_focus, Some(crate::app::game_setup::MapMode::Siege));
    }

    /// `shell.menus` lists the menus in the bar's order.
    #[test]
    fn the_listing_follows_the_bars_menu_order() {
        let rows = listing(&App::new());
        let ranks: Vec<usize> = rows.iter().map(|r| menu_rank(r["menu"].as_str().unwrap_or(""))).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
        assert_eq!(menu_rank("File"), 1);
        assert_eq!(menu_rank("View / Game"), menu_rank("View"));
        assert!(menu_rank("Account") > menu_rank("Help"));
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
        let why = "Open a Studio window to choose files";
        app.window_menus.disabled.push((WindowItem::OpenSource, why));
        assert_eq!(listing(&app).iter().find(|r| r["id"] == "open-source").unwrap()["reason"], why);
        assert!(request(&mut app, true, &P(params)).unwrap_err().message.contains(why));
        assert_eq!(app.window_menus.queued.len(), 1);
    }
}
