//! Dock identities and the default layout of each scope
//! (docs/editor/studio-redesign.md, "The shell").
//!
//! Every scope has its own dockspace ([`dock_name`]) and its own windows,
//! so Dear ImGui keeps each scope's arrangement, and the tab picked in
//! each of its dock nodes, apart from the others'. A panel every scope
//! draws (the browser, the viewport, the inspector, the Game panel, the
//! log) is one window a scope ([`Panels`]): its home scope's keeps the
//! bare id, the other scopes' carry the scope's name (`disc-viewport`,
//! [`panel_id`]). A window only one scope draws has one id.

use std::ffi::CString;

use dear_imgui_rs::{DockLayout, DockSplit, WindowKey, sys};

use crate::app::shell::Scope;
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

/// The panels more than one scope draws: one window a scope.
pub(super) struct Panels {
    pub browser: WindowKey,
    pub viewport: WindowKey,
    pub inspector: WindowKey,
    pub game: WindowKey,
    pub pending_edits: WindowKey,
    pub log: WindowKey,
    pub problems: WindowKey,
    /// The Review panel (`ui/review.rs`).
    pub review: WindowKey,
    /// The Chat panel (`ui/chat.rs`).
    pub chat: WindowKey,
}

impl Panels {
    fn new(scope: Scope) -> Self {
        let id = |name: &str| panel_id(scope, name);
        Self {
            browser: key(&id("browser"), icon::TREE, "Browser"),
            viewport: key(&id("viewport"), icon::EYE, "Viewport"),
            inspector: key(&id("inspector"), icon::SLIDERS, "Inspector"),
            game: key(&id("game"), icon::ZAP, "Game"),
            pending_edits: key(&id("pending_edits"), icon::SLIDERS, "Pending"),
            log: key(&id("log"), icon::LOG, "Log"),
            problems: key(&id("problems"), icon::ALERT, "Problems"),
            review: key(&id("review"), icon::CHECK, "Review"),
            chat: key(&id("chat"), icon::INFO, "Chat"),
        }
    }
}

pub(super) use crate::app::commands::panels::panel_id;

/// The name a scope's dockspace root id is made from.
pub(super) fn dock_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Project => "studio-dock-project",
        Scope::Level => "studio-dock-level",
        Scope::Engine => "studio-dock-engine",
        Scope::Disc => "studio-dock-disc",
        Scope::Package => "studio-dock-package",
    }
}

pub(super) struct Keys {
    panels: [Panels; 5],
    /// Project's centre: the levels of the source.
    pub home: WindowKey,
    pub tags: WindowKey,
    pub scripts: WindowKey,
    pub outliner: WindowKey,
    pub playtest: WindowKey,
    pub cinematics: WindowKey,
    pub bytes: WindowKey,
    /// The game type script editor, beside the Variants tool's settings.
    pub rules: WindowKey,
    pub package: WindowKey,
    pub variants: ToolWindows,
    pub playlists: ToolWindows,
    pub screens: ToolWindows,
    pub hud: ToolWindows,
    pub textures: ToolWindows,
    /// The editors whose modules build their own windows (`ui/sound.rs`,
    /// `ui/anim.rs`, `ui/voices.rs`, `ui/forge_variant.rs`): the keys
    /// carry those windows' ids, so the layouts dock them as centre tabs.
    sound: WindowKey,
    anim: WindowKey,
    voice: WindowKey,
    forge_variant: WindowKey,
}

fn key(id: &str, icon: &str, title: &str) -> WindowKey {
    WindowKey::new(id, format!("{icon} {title}")).expect("a valid window key")
}

impl Keys {
    pub fn new() -> Self {
        Self {
            panels: Scope::ALL.map(Panels::new),
            home: key("project-home", icon::MAP, "Levels"),
            package: key("package", icon::PACKAGE, "Package"),
            tags: key("tags", icon::BOX, "Tags"),
            scripts: key("scripts", icon::FILE, "Scripts"),
            outliner: key("outliner", icon::TREE, "Scene"),
            playtest: key("playtest", icon::CROSSHAIR, "Playtest"),
            cinematics: key("cinematics", icon::RUN, "Cinematics"),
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
            sound: key("sound", icon::SOUND, "Sound"),
            anim: key("animation", icon::RUN, "Animation"),
            voice: key("voice", icon::SOUND, "Voice"),
            forge_variant: key("forge-variant", icon::MAP, "Forge variant"),
        }
    }

    /// A scope's own windows of the shared panels.
    pub fn panels(&self, scope: Scope) -> &Panels {
        &self.panels[scope.index()]
    }

    /// A scope's default layout. In a node the last tab listed is the one
    /// in front when the windows first dock.
    ///
    /// ```text
    /// +------+----------------+-----------+
    /// |      | centre         |           |
    /// | left +----------------+ right     |
    /// |      | under (Game)   |           |
    /// +------+----------------+-----------+
    /// | bottom (Review, Chat, Log, Problems; in |
    /// | Level Cinematics and Pending too) |
    /// +-----------------------------------+
    /// ```
    pub fn layout(&self, scope: Scope) -> DockLayout {
        let p = self.panels(scope);
        let engine = [&self.variants, &self.playlists, &self.screens, &self.hud];
        // Level's bottom node has the cinematics and the pending edits too.
        let bottom = match scope {
            Scope::Level => {
                vec![&self.cinematics, &p.pending_edits, &p.review, &p.chat, &p.log, &p.problems]
            }
            _ => vec![&p.review, &p.chat, &p.log, &p.problems],
        };
        let (left, centre, under, right): (Vec<_>, Vec<_>, Vec<_>, Vec<_>) = match scope {
            Scope::Project => (vec![&p.browser], vec![&self.home], vec![], vec![]),
            Scope::Level => (
                vec![&self.textures.list, &p.browser, &self.scripts, &self.outliner],
                vec![&self.forge_variant, &self.textures.center, &p.viewport],
                vec![&self.playtest, &p.game],
                vec![&self.textures.inspector, &p.inspector],
            ),
            Scope::Engine => (
                engine.into_iter().map(|tool| &tool.list).collect(),
                [&self.voice, &self.rules]
                    .into_iter()
                    .chain(engine.into_iter().map(|tool| &tool.center))
                    .collect(),
                vec![&p.pending_edits, &p.game],
                engine.into_iter().map(|tool| &tool.inspector).collect(),
            ),
            Scope::Disc => (
                vec![&p.browser, &self.tags],
                vec![&self.anim, &self.sound, &p.viewport],
                vec![&self.bytes, &p.pending_edits, &p.game],
                vec![&p.inspector],
            ),
            Scope::Package => (vec![&p.browser], vec![&self.package], vec![], vec![]),
        };
        let centre = if under.is_empty() {
            DockLayout::tabs(centre)
        } else {
            DockLayout::split(
                DockSplit::Down,
                UNDER,
                DockLayout::tabs(under),
                DockLayout::tabs(centre),
            )
        };
        let middle = if right.is_empty() {
            centre
        } else {
            DockLayout::split(DockSplit::Right, 0.26, DockLayout::tabs(right), centre)
        };
        DockLayout::split(
            DockSplit::Down,
            0.16,
            DockLayout::tabs(std::iter::once(super::console::key(scope)).chain(bottom)),
            DockLayout::split(DockSplit::Left, 0.2, DockLayout::tabs(left), middle),
        )
    }

    /// Give a scope's windows that a saved layout does not know a home in
    /// it, beside the tab they dock with by default. A saved window can be
    /// intentionally undocked.
    pub fn seed_saved_layout(&self, scope: Scope) {
        let p = self.panels(scope);
        match scope {
            Scope::Level => {
                seed(&p.log, [&self.cinematics, &p.pending_edits]);
                seed(&self.playtest, [&p.game]);
            }
            Scope::Engine | Scope::Disc => seed(&p.game, [&p.pending_edits]),
            Scope::Project | Scope::Package => {}
        }
        // Every scope has the Review and Chat panels, beside its log.
        seed(&p.log, [&p.review, &p.chat]);
    }
}

/// The share of the centre column the Game panel's node takes under the
/// viewport.
const UNDER: f32 = 0.4;

pub(super) fn has_dock_node(id: u32) -> bool {
    // SAFETY: called on the UI thread with an active Dear ImGui context.
    !unsafe { sys::igDockBuilderGetNode(id) }.is_null()
}

/// Whether the keyed window was built this frame and drew: not behind
/// another tab of its dock node, nor hidden while its node appears.
pub(super) fn shows(key: &WindowKey) -> bool {
    shows_named(&focus_name(key))
}

/// Command destinations carry the stable window name across scope changes.
pub(super) fn shows_named(name: &str) -> bool {
    let name = CString::new(name).expect("an ImGui window name");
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

/// The name Dear ImGui finds the keyed window by, whatever its title.
pub(super) fn focus_name(key: &WindowKey) -> String {
    format!("###{}", key.stable_id())
}

fn window_name(key: &WindowKey) -> CString {
    CString::new(focus_name(key)).expect("an ImGui window name")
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
    use super::*;

    /// No two windows share an id, in a scope or across them: a window
    /// docks in one dockspace only.
    #[test]
    fn every_window_of_every_scope_has_its_own_id() {
        let keys = Keys::new();
        let mut seen = std::collections::HashSet::new();
        for scope in Scope::ALL {
            let p = keys.panels(scope);
            for key in [
                &p.browser,
                &p.viewport,
                &p.inspector,
                &p.game,
                &p.pending_edits,
                &p.log,
                &p.problems,
                &p.review,
                &p.chat,
            ] {
                assert!(seen.insert(key.stable_id().to_owned()), "{}", key.stable_id());
            }
        }
        let tools = [&keys.variants, &keys.playlists, &keys.screens, &keys.hud, &keys.textures];
        let own = [
            &keys.home,
            &keys.tags,
            &keys.scripts,
            &keys.outliner,
            &keys.playtest,
            &keys.cinematics,
            &keys.bytes,
            &keys.rules,
            &keys.package,
            &keys.sound,
            &keys.anim,
            &keys.voice,
            &keys.forge_variant,
        ];
        let tools = tools.into_iter().flat_map(|t| [&t.list, &t.center, &t.inspector]);
        for key in own.into_iter().chain(tools) {
            assert!(seen.insert(key.stable_id().to_owned()), "{}", key.stable_id());
        }
    }

    /// A shared panel keeps its bare id in its home scope, the id the
    /// test scripts name; the other scopes' say whose they are.
    #[test]
    fn a_shared_panel_is_bare_in_its_home_scope_and_named_for_its_scope_elsewhere() {
        let keys = Keys::new();
        assert_eq!(keys.panels(Scope::Level).viewport.stable_id(), "viewport");
        assert_eq!(keys.panels(Scope::Level).game.stable_id(), "game");
        assert_eq!(keys.panels(Scope::Disc).viewport.stable_id(), "disc-viewport");
        assert_eq!(keys.panels(Scope::Engine).game.stable_id(), "engine-game");
        assert_eq!(keys.panels(Scope::Project).browser.stable_id(), "browser");
        assert_eq!(keys.panels(Scope::Level).browser.stable_id(), "level-browser");
        assert_eq!(keys.panels(Scope::Project).log.stable_id(), "project-log");
        assert_eq!(keys.panels(Scope::Level).review.stable_id(), "review");
        assert_eq!(keys.panels(Scope::Project).review.stable_id(), "project-review");
        assert_eq!(keys.panels(Scope::Level).chat.stable_id(), "chat");
        assert_eq!(keys.panels(Scope::Disc).chat.stable_id(), "disc-chat");
    }

    /// Each scope has a layout Dear ImGui takes, and its own dockspace.
    #[test]
    fn every_scope_has_a_valid_layout_and_its_own_dockspace() {
        let keys = Keys::new();
        let mut names = std::collections::HashSet::new();
        for scope in Scope::ALL {
            keys.layout(scope).validate().unwrap();
            assert!(names.insert(dock_name(scope)));
        }
    }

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
