//! Dock identities and the default layout shared by the tool workspaces.

use std::ffi::CString;

use dear_imgui_rs::{DockLayout, DockSplit, WindowKey, sys};

use crate::theme::icon;

pub(super) struct ToolWindows {
    pub list: WindowKey,
    pub center: WindowKey,
    pub inspector: WindowKey,
}

impl ToolWindows {
    fn new(list: (&str, &str), center: (&str, &str), inspector: &str) -> Self {
        Self {
            list: key(list.0, icon::TREE, list.1),
            center: key(center.0, icon::EYE, center.1),
            inspector: key(inspector, icon::SLIDERS, "Inspector"),
        }
    }
}

pub(super) struct Keys {
    pub browser: WindowKey,
    pub tags: WindowKey,
    pub scripts: WindowKey,
    pub outliner: WindowKey,
    pub viewport: WindowKey,
    pub inspector: WindowKey,
    pub log: WindowKey,
    pub problems: WindowKey,
    pub playtest: WindowKey,
    pub cinematics: WindowKey,
    pub game: WindowKey,
    pub pending_edits: WindowKey,
    pub bytes: WindowKey,
    /// The game type script editor, beside the Variants tool's settings.
    pub rules: WindowKey,
    pub package: WindowKey,
    pub variants: ToolWindows,
    pub playlists: ToolWindows,
    pub screens: ToolWindows,
    pub hud: ToolWindows,
    pub textures: ToolWindows,
}

fn key(id: &str, icon: &str, title: &str) -> WindowKey {
    WindowKey::new(id, format!("{icon} {title}")).expect("a valid window key")
}

impl Keys {
    pub fn new() -> Self {
        Self {
            package: key("package", icon::PACKAGE, "Package"),
            browser: key("browser", icon::TREE, "Browser"),
            tags: key("tags", icon::BOX, "Tags"),
            scripts: key("scripts", icon::FILE, "Scripts"),
            outliner: key("outliner", icon::TREE, "Scene"),
            viewport: key("viewport", icon::EYE, "Viewport"),
            inspector: key("inspector", icon::SLIDERS, "Inspector"),
            log: key("log", icon::LOG, "Log"),
            problems: key("problems", icon::ALERT, "Problems"),
            playtest: key("playtest", icon::CROSSHAIR, "Playtest"),
            cinematics: key("cinematics", icon::RUN, "Cinematics"),
            game: key("game", icon::ZAP, "Game"),
            pending_edits: key("pending_edits", icon::SLIDERS, "Pending"),
            bytes: key("tag-bytes", icon::INFO, "Data and bytes"),
            rules: key("rules-script", icon::FILE, "Game type script"),
            variants: ToolWindows::new(
                ("variants-list", "Variants"),
                ("variants-settings", "Settings"),
                "variants-inspector",
            ),
            playlists: ToolWindows::new(
                ("playlists-list", "Playlists"),
                ("playlists-entries", "Entries"),
                "playlists-inspector",
            ),
            screens: ToolWindows::new(
                ("screens-list", "Screens"),
                ("screens-preview", "Preview"),
                "screens-inspector",
            ),
            hud: ToolWindows::new(
                ("hud-list", "HUDs"),
                ("hud-preview", "HUD"),
                "hud-inspector",
            ),
            textures: ToolWindows::new(
                ("textures-list", "Bitmaps"),
                ("textures-canvas", "Canvas"),
                "textures-inspector",
            ),
        }
    }

    fn tools(&self) -> [&ToolWindows; 5] {
        [&self.variants, &self.playlists, &self.screens, &self.hud, &self.textures]
    }

    pub fn layout(&self) -> DockLayout {
        let tools = self.tools();
        DockLayout::split(
            DockSplit::Down,
            0.22,
            DockLayout::tabs([
                &self.game,
                &self.log,
                &self.problems,
                &self.playtest,
                &self.cinematics,
                &self.pending_edits,
                &self.bytes,
            ]),
            DockLayout::split(
                DockSplit::Left,
                0.22,
                DockLayout::tabs(
                    [&self.outliner, &self.tags, &self.scripts, &self.browser]
                        .into_iter()
                        .chain(tools.map(|tool| &tool.list)),
                ),
                DockLayout::split(
                    DockSplit::Right,
                    0.28,
                    DockLayout::tabs(
                        [&self.inspector]
                            .into_iter()
                            .chain(tools.map(|tool| &tool.inspector)),
                    ),
                    DockLayout::tabs(
                        [&self.viewport]
                            .into_iter()
                            .chain(tools.map(|tool| &tool.center))
                            .chain([&self.rules, &self.package]),
                    ),
                ),
            ),
        )
    }

    /// Give new windows a home when an existing INI has only the Map
    /// window settings. A saved window can be intentionally undocked.
    pub fn seed_saved_layout(&self) {
        let tools = self.tools();
        seed(
            &self.outliner,
            [&self.browser, &self.tags, &self.scripts]
                .into_iter()
                .chain(tools.map(|t| &t.list)),
        );
        seed(&self.viewport, tools.map(|t| &t.center).into_iter().chain([&self.rules, &self.package]));
        seed(&self.inspector, tools.map(|t| &t.inspector));
        seed(
            &self.log,
            [&self.game, &self.problems, &self.playtest, &self.cinematics, &self.pending_edits, &self.bytes],
        );
    }
}

pub(super) fn has_dock_node(id: u32) -> bool {
    // SAFETY: called on the UI thread with an active Dear ImGui context.
    !unsafe { sys::igDockBuilderGetNode(id) }.is_null()
}

/// Whether the keyed window was built this frame and drew: not behind
/// another tab of its dock node, nor hidden while its node appears.
pub(super) fn shows(key: &WindowKey) -> bool {
    let name = window_name(key);
    // SAFETY: called on the UI thread with an active Dear ImGui context;
    // the window pointer is only read here.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return false;
        }
        let w = sys::igFindWindowByName(name.as_ptr());
        !w.is_null() && (*w).LastFrameActive == (*ctx).FrameCount && !(*w).Hidden
    }
}

fn window_name(key: &WindowKey) -> CString {
    CString::new(format!("###{}", key.stable_id())).expect("an ImGui window name")
}

fn saved_dock(name: &std::ffi::CStr) -> Option<u32> {
    // SAFETY: the context is active on this thread and the settings
    // pointer stays valid until the next settings mutation.
    unsafe {
        let id = sys::igImHashStr(name.as_ptr(), 0, 0);
        sys::igFindWindowSettingsByID(id).as_ref().map(|s| s.DockId)
    }
}

fn seed<'a>(anchor: &WindowKey, windows: impl IntoIterator<Item = &'a WindowKey>) {
    let Some(dock) = saved_dock(&window_name(anchor)) else {
        return;
    };
    if dock == 0 || !has_dock_node(dock) {
        return;
    }
    for window in windows {
        let window = window_name(window);
        if saved_dock(&window).is_none() {
            // SAFETY: the destination is a live dock node, and the name
            // is a NUL-terminated string valid for the duration of the call.
            unsafe { sys::igDockBuilderDockWindow(window.as_ptr(), dock) };
        }
    }
}

/// The dock node the keyed window is in, else the one its saved settings
/// name.
pub(super) fn dock_id(key: &WindowKey) -> Option<u32> {
    let name = window_name(key);
    // SAFETY: called on the UI thread with an active Dear ImGui context;
    // the window pointer is only read here.
    let live = unsafe {
        let w = sys::igFindWindowByName(name.as_ptr());
        if w.is_null() { None } else { Some((*w).DockId) }
    };
    live.filter(|d| *d != 0)
        .or_else(|| saved_dock(&name).filter(|d| *d != 0))
}

/// Dock `window` as a tab of the node `anchor` is in. False while
/// `anchor` has no live node to join.
pub(super) fn dock_beside(window: &WindowKey, anchor: &WindowKey) -> bool {
    let Some(dock) = dock_id(anchor).filter(|d| has_dock_node(*d)) else {
        return false;
    };
    if dock_id(window) == Some(dock) {
        return true;
    }
    let name = window_name(window);
    // SAFETY: the destination is a live dock node, and the name is a
    // NUL-terminated string valid for the duration of the call.
    unsafe { sys::igDockBuilderDockWindow(name.as_ptr(), dock) };
    true
}

/// Brings the Game panel into the central area, a tab beside the
/// viewport, when the game this editor started appears
/// (docs/editor/game-view.md, "Editing in the panel"). Dear ImGui's
/// settings keep it there.
#[derive(Debug, Default)]
pub(super) struct GameDock {
    own: bool,
    pending: bool,
}

impl GameDock {
    /// Whether to dock this frame: the own game appeared (`own` turned
    /// on), or an earlier dock had no viewport node to join yet.
    pub fn update(&mut self, own: bool) -> bool {
        if own && !self.own {
            self.pending = true;
        }
        self.own = own;
        self.pending
    }

    /// Dock on the next frame, as an own game's start does.
    #[cfg(test)]
    pub fn request(&mut self) {
        self.pending = true;
    }

    pub fn done(&mut self) {
        self.pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::GameDock;

    #[test]
    fn the_game_panel_docks_once_each_time_the_own_game_starts() {
        let mut dock = GameDock::default();
        assert!(!dock.update(false));
        assert!(dock.update(true), "the own game started");
        dock.done();
        assert!(!dock.update(true), "a game that stays up docks nothing again");
        assert!(!dock.update(false));
        assert!(dock.update(true), "the next start docks again");
        // No viewport node to join yet: asked again until it docks.
        assert!(dock.update(true));
        dock.done();
        assert!(!dock.update(true));
    }
}
