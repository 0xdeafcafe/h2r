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
    OpenSource => ("open-source", "File", "Open disc or map...", "Cmd+O"),
    OpenFolder => ("open-folder", "File", "Open maps folder...", ""),
    ExportMap => ("export-map", "File", "Export map...", "Shift+Cmd+S"),
    OpenPackage => ("open-package", "File", "Open package...", ""),
    ExportHud => ("export-hud", "File", "Export map with HUD edits...", ""),
    ImportPng => ("import-png", "File", "Import PNG...", ""),
    ExportPng => ("export-png", "File", "Export PNG...", ""),
    ImportVariant => ("import-variant", "File", "Import variant...", ""),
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
    GameWindow => ("game-window", "View", "Game in its own window", ""),
    LightLens => ("light-lens", "View", "Light, sky & atmosphere", "Shift+Cmd+L"),
    Play => ("play", "View / Game", "Play", "F5"),
    Stop => ("stop", "View / Game", "Stop", "Shift+F5"),
    PauseEditing => ("pause-while-editing", "View / Game", "Pause the game while I edit", ""),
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
    for (id, title, action) in [
        ("engine-vr", "VR", Action::OpenEngineVr),
        ("engine-ui", "UI screens", Action::SetTool(crate::app::ToolKind::UiScreens)),
        ("engine-hud", "HUD", Action::SetTool(crate::app::ToolKind::Hud)),
    ] {
        add(id, title, "Engine", "", BarTarget::Action(action));
    }
    add("text", "Text", "Content", "", BarTarget::Action(Action::OpenText));
    add("fonts", "Fonts", "Content", "", BarTarget::Action(Action::OpenFonts));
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
    fn listed_menu_alias_queues_the_same_window_item() {
        let mut app = App::new();
        app.window_menus.enabled.push(WindowItem::OpenSource);
        let rows = entries(&app);
        let ids: HashSet<_> = rows.iter().map(|row| &row.id).collect();
        assert_eq!(ids.len(), rows.len());
        let row = rows
            .iter()
            .find(|row| row.label == "Open disc or map...")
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
