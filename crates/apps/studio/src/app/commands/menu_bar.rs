//! The commands as agents and the command pane see them, from the one
//! catalogue ([`catalogue::CATALOGUE`]): `shell.menus` ([`listing`]),
//! `shell.menu` ([`request`], [`bar_target`]) and the command pane's rows
//! ([`entries`]). The window runs its own items ([`WindowItem`]: file
//! pickers, viewport settings, the game link, its panels); it publishes
//! which are available each frame and consumes the requests queued here.
use host_shell::words;
use serde_json::json;
use studio_proto::{code, method as m};

use super::catalogue::{self, Def, Run};
use super::{BarEntry, BarTarget};
use crate::api::{P, Reply, err};
use crate::app::App;
use crate::app::play_way::{Menu, Way};
use crate::theme::Theme;

/// A command the Studio window runs (`ui::menu_commands`): its id, label,
/// key and place are its catalogue row's ([`catalogue::window`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowItem {
    About,
    NewMap,
    NewAsset,
    NewMade,
    OpenSource,
    OpenFolder,
    ExportMap,
    ExportXbox,
    ShareMap,
    CloseScenario,
    BringBackMap,
    OpenPackage,
    DeviceBuilds,
    ExportHud,
    ImportMesh,
    ImportWav,
    ImportModel,
    ReplaceStructure,
    ExportStructure,
    ImportPng,
    ExportPng,
    ExportPlaylist,
    CommandBar,
    Local,
    SnapGrid,
    SnapAngles,
    SlideGround,
    Blockout,
    LightLens,
    GameText,
    Play,
    PlayHere,
    PlaySetup,
    PlayHeadset,
    TakePicture,
    Stop,
    PauseEditing,
    GameAudio,
    GameWhenNeeded,
    GameWarmsUp,
    GameInBackground,
    GameOnPlay,
    GameNever,
    AimSelect,
    Pause,
    Resume,
    Step,
    Edit,
    Review,
    Assistant,
    AskSpark,
    CheatSheet,
    Back,
    Forward,
    FoldPanes,
    LockLayout,
    ColourTheme(Theme),
    ResetLayout,
}

impl WindowItem {
    pub const ALL: &'static [Self] = &[
        Self::About,
        Self::NewMap,
        Self::NewAsset,
        Self::NewMade,
        Self::OpenSource,
        Self::OpenFolder,
        Self::ExportMap,
        Self::ExportXbox,
        Self::ShareMap,
        Self::CloseScenario,
        Self::BringBackMap,
        Self::OpenPackage,
        Self::DeviceBuilds,
        Self::ExportHud,
        Self::ImportMesh,
        Self::ImportWav,
        Self::ImportModel,
        Self::ReplaceStructure,
        Self::ExportStructure,
        Self::ImportPng,
        Self::ExportPng,
        Self::ExportPlaylist,
        Self::CommandBar,
        Self::Local,
        Self::SnapGrid,
        Self::SnapAngles,
        Self::SlideGround,
        Self::Blockout,
        Self::LightLens,
        Self::GameText,
        Self::Play,
        Self::PlayHere,
        Self::PlaySetup,
        Self::PlayHeadset,
        Self::TakePicture,
        Self::Stop,
        Self::PauseEditing,
        Self::GameAudio,
        Self::GameWhenNeeded,
        Self::GameWarmsUp,
        Self::GameInBackground,
        Self::GameOnPlay,
        Self::GameNever,
        Self::AimSelect,
        Self::Pause,
        Self::Resume,
        Self::Step,
        Self::Edit,
        Self::Review,
        Self::Assistant,
        Self::AskSpark,
        Self::CheatSheet,
        Self::Back,
        Self::Forward,
        Self::FoldPanes,
        Self::LockLayout,
        Self::ColourTheme(Theme::Dark),
        Self::ColourTheme(Theme::Light),
        Self::ColourTheme(Theme::System),
        Self::ResetLayout,
    ];

    /// Its catalogue row.
    pub fn def(self) -> &'static Def {
        catalogue::window(self)
    }

    pub fn id(self) -> &'static str {
        self.def().id
    }

    pub fn label(self) -> &'static str {
        self.def().label
    }

    /// Its key as the menus write it, from the shortcut table.
    pub fn shortcut(self) -> String {
        self.def().shortcut()
    }
}

#[derive(Default)]
pub(crate) struct WindowMenus {
    pub enabled: Vec<WindowItem>,
    /// The ones that are on.
    pub checked: Vec<WindowItem>,
    pub disabled: Vec<(WindowItem, &'static str)>,
    pub queued: Vec<WindowItem>,
}

impl WindowMenus {
    /// Why the window said `item` is off, last frame.
    pub fn reason(&self, item: WindowItem) -> Option<&'static str> {
        self.disabled.iter().find(|(id, _)| *id == item).map(|(_, why)| *why)
    }
}

/// The Live account's id: it holds sign-in fields, so it is the `live.*`
/// methods, and `shell.menu` answers with the status.
pub(crate) const ACCOUNT: &str = "account";

/// Codex's section: it is the `codex.*` methods too.
pub(crate) const CODEX: &str = "codex";

/// The one method a Codex row runs (`codex-status` runs `codex.status`).
pub(crate) fn account_method(id: &str) -> Option<&'static str> {
    match catalogue::find(id)?.run {
        Run::Methods(&[method]) => Some(method),
        _ => None,
    }
}

/// How `shell.menu` runs a command: `window` (queued for the window's
/// next frame), `method` (agent methods) or `bar` (run at once).
fn kind(d: &Def) -> &'static str {
    match d.run {
        Run::Window(_) => "window",
        Run::Methods(_) => "method",
        _ => "bar",
    }
}

/// Every command an agent can name (Cut, Copy, Paste and the system's
/// items aside): its id, menu, group, label, one-line explanation and
/// key, how it runs, whether it can now and why not, and whether it opens
/// the page in front. In the bar's menu order.
pub(crate) fn listing(app: &App) -> Vec<serde_json::Value> {
    let mut rows: Vec<&Def> = catalogue::CATALOGUE.iter().filter(|d| d.listed()).collect();
    rows.sort_by_key(|d| d.menu.rank());
    rows.into_iter()
        .map(|d| {
            let why = catalogue::off(app, d);
            let mut row = json!({
                "id": d.id, "menu": d.menu.title(), "label": d.label, "explain": words::fixed(d.explain),
                "shortcut": words::say(&d.shortcut()), "kind": kind(d), "enabled": why.is_none(), "why": why,
                "current": catalogue::current(app, d),
            });
            if let Some(on) = catalogue::on(app, d) {
                row["on"] = json!(on);
            }
            if !d.group.is_empty() {
                row["group"] = json!(d.group);
            }
            if let Run::Methods(methods) = d.run {
                row["methods"] = json!(methods);
            }
            row
        })
        .collect()
}

/// A command's id, from what an agent wrote: its id, an id it had
/// before, or its label in any case.
pub(crate) fn resolve(item: &str) -> Option<String> {
    let want = item.trim().to_lowercase();
    if let Some(d) = catalogue::find(&want).filter(|d| d.listed()) {
        return Some(d.id.to_owned());
    }
    catalogue::CATALOGUE
        .iter()
        .find(|d| d.listed() && d.label.to_lowercase() == want)
        .map(|d| d.id.to_owned())
}

/// `unknown menu item "x"`, naming every valid id.
pub(crate) fn unknown(item: &str) -> agent_proto::RpcError {
    let ids: Vec<&str> = catalogue::CATALOGUE.iter().filter(|d| d.listed()).map(|d| d.id).collect();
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
            menu.as_deref().is_none_or(|m| has("menu", m))
                && word.as_deref().is_none_or(|w| has("id", w) || has("label", w))
        })
        .collect();
    Ok(json!({"items": items, "play": app.play_bar_json()}))
}

/// A menu of the Play bar, by [`Menu::of_id`]: opened for the next frame, or
/// a way of it picked, which starts as a press of its row does.
pub(crate) fn play(app: &mut App, window: bool, menu: Menu, p: &P) -> Reply {
    let Some(pick) = p.opt_str("pick")? else {
        app.play_bar.opens = Some(menu);
        return Ok(json!({"opened": p.str("item")?}));
    };
    if menu == Menu::Places {
        return Err(err(code::INVALID_PARAMS, "pick a place with device.target"));
    }
    let way = Way::of_id(pick).ok_or_else(|| {
        err(code::INVALID_PARAMS, format!("unknown way {pick:?}: the ways are {}", Way::ALL.map(Way::id).join(", ")))
    })?;
    if !window {
        return Err(err(code::REFUSED, "this item needs the ick window"));
    }
    if app.on_a_mission() && !matches!(way, Way::Walk | Way::Round) {
        return Err(err(code::REFUSED, "It needs a multiplayer level"));
    }
    app.set_play_way(way).map_err(|why| err(code::REFUSED, why))?;
    app.window_menus.queued.push(WindowItem::Play);
    Ok(json!({"queued": WindowItem::Play.id()}))
}

/// The window and socket use the same item id. On a headless editor an
/// agent can use the underlying document methods with explicit paths.
pub(crate) fn request(app: &mut App, window: bool, p: &P) -> Reply {
    let asked = p.str("item")?;
    let id = resolve(asked).ok_or_else(|| unknown(asked))?;
    let Some(item) = WindowItem::ALL.iter().copied().find(|i| i.id() == id) else {
        // A bar item or the account: the caller runs it ([`bar_target`]).
        return Err(err(code::INVALID_PARAMS, format!("{id} is not a window item")));
    };
    // What only ick itself keeps needs no window to change.
    let own = app.own_item_off(item);
    if let Some(Some(why)) = own {
        return Err(err(code::REFUSED, format!("{} — {why}", item.label())));
    }
    if !window {
        if own.is_some() && app.run_own_item(item) {
            return Ok(json!({"ran": id}));
        }
        return Err(err(code::REFUSED, "this item needs the ick window"));
    }
    if own.is_none() && !app.window_menus.enabled.contains(&item) {
        return Err(err(
            code::REFUSED,
            format!("{} — {}", item.label(), app.window_menus.reason(item).unwrap_or("Wait for the ick window")),
        ));
    }
    app.window_menus.queued.push(item);
    Ok(json!({"queued": id}))
}

/// Whether `id` is one of the window's own items ([`WindowItem`]).
pub(crate) fn is_window_item(id: &str) -> bool {
    catalogue::find(id).is_some_and(|d| matches!(d.run, Run::Window(_)))
}

/// Why command `id` cannot run now, in the editor's words.
pub(crate) fn off_reason(app: &App, id: &str) -> Option<String> {
    catalogue::off(app, catalogue::find(id)?)
}

/// What a command runs for the command pane and `shell.menu`: a window
/// item is `shell.menu` itself; one that cannot run now is off.
fn target(app: &App, d: &Def) -> BarTarget {
    if let Run::Window(_) = d.run
        && catalogue::off(app, d).is_none()
    {
        return BarTarget::Method { name: m::SHELL_MENU, params: json!({"item": d.id}) };
    }
    catalogue::action(app, d).map_or(BarTarget::Disabled, BarTarget::Action)
}

/// What `shell.menu` runs for a command `id` that is not a window item.
pub(crate) fn bar_target(app: &App, id: &str) -> Option<BarTarget> {
    let d = catalogue::find(id).filter(|d| d.listed())?;
    match d.run {
        Run::Methods(_) => None,
        _ => Some(target(app, d)),
    }
}

/// The command pane's command rows: every listed command this editor is
/// shown ([`Def::shown`]) but the agent methods, under its one label,
/// its place and explanation (or why it is off) as the detail, and its
/// key. A switch is a `setting` row, which says first which way it stands.
pub(crate) fn entries(app: &App) -> Vec<BarEntry> {
    catalogue::CATALOGUE
        .iter()
        .filter(|d| d.listed() && !matches!(d.run, Run::Methods(_)) && (d.shown)(app))
        .map(|d| {
            // Undo and Redo name the edit they would take back.
            let now = match d.run {
                Run::Command(c) => c.item(app).detail,
                _ => None,
            };
            let line = catalogue::off(app, d).or(now).unwrap_or_else(|| words::fixed(d.explain).to_owned());
            let on = catalogue::on(app, d);
            let stands = match on {
                Some(true) => "On · ",
                Some(false) => "Off · ",
                None => "",
            };
            BarEntry {
                id: format!("menu:{}", d.id),
                kind: if on.is_some() { "setting" } else { "command" },
                label: d.label.to_owned(),
                detail: format!("{stands}{} · {line}", d.place()),
                shortcut: d.shortcut(),
                target: target(app, d),
                field: None,
                on,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;
    use std::collections::HashSet;

    #[test]
    fn every_window_item_is_one_command() {
        let ids: HashSet<&str> = WindowItem::ALL.iter().map(|i| i.id()).collect();
        assert_eq!(ids.len(), WindowItem::ALL.len());
        for item in WindowItem::ALL {
            assert!(is_window_item(item.id()), "{item:?}");
        }
    }

    /// The command pane lists the menus' commands under their one label,
    /// with the place they sit and why one is off.
    #[test]
    fn the_command_bar_rows_are_the_catalogues() {
        let app = App::new();
        let rows = entries(&app);
        let ids: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids.len(), rows.len());
        let row = |id: &str| rows.iter().find(|r| r.id == format!("menu:{id}")).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(row("engine-vr").label, "VR");
        assert!(row("engine-vr").detail.starts_with("Game \u{203a} Inspect · "), "{}", row("engine-vr").detail);
        assert_eq!(row("text").label, "Strings");
        assert!(matches!(&row("text").target, BarTarget::Action(Action::OpenPage(p)) if p == "strings"));
        let patches = row("engine-patches");
        assert!(matches!(patches.target, BarTarget::Disabled));
        assert!(patches.detail.ends_with("Open a level first: it is tested in one"), "{}", patches.detail);
        assert_eq!(row("scale-gizmo").shortcut, "S");
        // Nothing of the cut menus, and no Cut, Copy or Paste (the menu
        // bar's only). About is ick's own window, so the bar opens it.
        assert!(rows.iter().all(|r| !r.detail.starts_with("Workspace") && !r.detail.starts_with("Rules")));
        assert!(!ids.contains("menu:copy") && !ids.contains("menu:cut") && !ids.contains("menu:paste"));
        assert!(row("about").label.starts_with("About "), "{}", row("about").label);
    }

    #[cfg(feature = "native")]
    #[test]
    fn spark_is_asked_with_no_window_and_a_file_dialog_is_not() {
        let mut app = App::new();
        let mut press = |item: &str| request(&mut app, false, &P(&json!({"item": item}))).map(|_| app.spark_state()["asking"] == true);
        assert_eq!(press("ask-spark"), Ok(true));
        assert_eq!(press("Guilty Spark"), Ok(false), "a second press puts his box away");
        assert!(press("import-png").is_err());
    }

    #[test]
    fn the_listing_is_in_the_bars_order_with_one_menu_per_id() {
        let app = App::new();
        let rows = listing(&app);
        let ids: HashSet<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), rows.len(), "no id in two menus");
        let titles: Vec<&str> = catalogue::Menu::ALL.iter().map(|m| m.title()).collect();
        let ranks: Vec<usize> = rows
            .iter()
            .map(|r| titles.iter().position(|t| *t == r["menu"].as_str().unwrap()).unwrap())
            .collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
        assert!(rows.iter().all(|r| r.get("bar_menu").is_none()));
        let find = |id: &str| rows.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(find("codex")["menu"], "File");
        assert_eq!(find("codex")["group"], "New picture");
        assert_eq!(find("game-content")["menu"], "Game");
        assert_eq!(find("playlists")["why"], "Sign in to Live as an admin first");
        assert_eq!(find(ACCOUNT)["menu"], "Tools");
        assert_eq!(find("engine-patches")["why"], "Open a level first: it is tested in one");
        assert_eq!(account_method("codex-test"), Some("codex.test"));
        assert_eq!(account_method(CODEX), None);
        // The old ids still name their command; a label in any case does too.
        assert_eq!(resolve("game-modes").as_deref(), Some("game-content"));
        assert_eq!(resolve("game-variants").as_deref(), Some("game-content"));
        assert_eq!(resolve("clips").as_deref(), Some("films"));
        assert_eq!(resolve("NEW...").as_deref(), Some("new-map"));
        assert_eq!(resolve("copy"), None);
    }

    /// Firefight and Siege are Game rows, on without a map: they
    /// open the map mode, or Game content on the mode, which says how to
    /// get one.
    #[test]
    fn firefight_and_siege_are_listed_and_on_without_a_map() {
        let mut app = App::new();
        let rows = listing(&app);
        for id in ["firefight", "siege"] {
            let row = rows.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(row["enabled"], true, "{id}");
            assert_eq!(row["menu"], "Game", "{id}");
        }
        let Some(BarTarget::Action(action)) = bar_target(&app, "siege") else { panic!("siege runs an action") };
        app.dispatch(action);
        assert_eq!(app.game_setup.hub_focus, Some(crate::app::game_setup::MapMode::Siege));
    }

    /// The items that change what ick itself keeps run with no window, and
    /// each says how it stands; a file picker and Play need the window.
    #[test]
    fn what_ick_keeps_changes_without_a_window() {
        use crate::play::pair::GameStart;

        let mut app = App::new();
        let press = |app: &mut App, id: &str| request(app, false, &P(&json!({"item": id})));
        let on = |app: &App, id: &str| catalogue::on(app, catalogue::find(id).unwrap());
        for (id, item) in [("fold-panes", WindowItem::FoldPanes), ("lock-layout", WindowItem::LockLayout)] {
            assert_eq!(on(&app, id), Some(false), "{id}");
            assert_eq!(press(&mut app, id).unwrap()["ran"], id);
            assert_eq!(app.own_item_on(item), Some(true), "{id}");
            assert_eq!(on(&app, id), Some(true), "{id}");
        }
        assert!(press(&mut app, "reset-layout").unwrap_err().message.contains("unlock it first"));
        press(&mut app, "lock-layout").unwrap();
        press(&mut app, "reset-layout").unwrap();
        press(&mut app, "game-start-never").unwrap();
        assert_eq!(app.pairing.game_start(), GameStart::Never);
        assert_eq!(on(&app, "game-start-never"), Some(true));
        let listed = list(&app, &P(&json!({"match": "game-start"}))).unwrap();
        let ticked: Vec<_> = listed["items"].as_array().unwrap().iter().filter(|r| r["on"] == true).map(|r| r["id"].clone()).collect();
        assert!(ticked.contains(&json!("game-start-never")) && !ticked.contains(&json!("game-start-play")), "{ticked:?}");
        assert!(app.window_menus.queued.is_empty());
        for id in ["open-source", "play"] {
            assert!(press(&mut app, id).unwrap_err().message.contains("window"), "{id}");
        }
        for item in WindowItem::ALL {
            assert_eq!(app.own_item_on(*item).is_some(), app.own_item_off(*item).is_some(), "{item:?}");
        }
    }

    #[test]
    fn listed_menu_alias_queues_the_same_window_item() {
        let mut app = App::new();
        app.window_menus.enabled.push(WindowItem::OpenSource);
        let rows = entries(&app);
        let row = rows.iter().find(|row| row.label == "Open disc or map...").unwrap();
        assert_eq!(row.shortcut, "Cmd+O");
        let BarTarget::Method { name, params } = &row.target else {
            panic!("missing window action")
        };
        assert_eq!(*name, "shell.menu");
        assert!(request(&mut app, false, &P(params)).is_err());
        assert!(app.window_menus.queued.is_empty());
        assert_eq!(request(&mut app, true, &P(params)).unwrap()["queued"], "open-source");
        assert_eq!(app.window_menus.queued, [WindowItem::OpenSource]);
        app.window_menus.enabled.clear();
        let why = "Open an ick window to choose files";
        app.window_menus.disabled.push((WindowItem::OpenSource, why));
        assert_eq!(listing(&app).iter().find(|r| r["id"] == "open-source").unwrap()["why"], why);
        assert!(request(&mut app, true, &P(params)).unwrap_err().message.contains(why));
        assert_eq!(app.window_menus.queued.len(), 1);
    }
}
