//! The window identities of the frame's parts (docs/apps/studio/frame.md).
//! The frame pins each window to its rectangle (`ui::frame`); nothing
//! docks. A panel more than one editor reaches keeps an id per scope
//! ([`Panels`], [`panel_id`]), the id `shell.panel` and the scripts name.

use dear_imgui_rs::WindowKey;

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
    pub viewport: WindowKey,
    pub inspector: WindowKey,
    pub patches: WindowKey,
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
            viewport: key(
                &id("viewport"),
                icon::EYE,
                match scope {
                    Scope::Disc => "Asset preview",
                    // Here: the World, the game's picture or the Draft.
                    Scope::Level => "World",
                    _ => "Viewport",
                },
            ),
            inspector: key(&id("inspector"), icon::SLIDERS, "Inspector"),
            patches: key(&id("patches"), icon::SLIDERS, "Patches"),
            log: key(&id("log"), icon::LOG, "Log"),
            problems: key(&id("problems"), icon::ALERT, "Problems"),
            review: key(&id("review"), icon::CHECK, "Review"),
            chat: key(&id("chat"), icon::INFO, "Chat"),
        }
    }
}

pub(super) use crate::app::commands::panels::panel_id;

pub(super) struct Keys {
    panels: [Panels; 5],
    pub scripts: WindowKey,
    pub playtest: WindowKey,
    /// The level's Environment tool (`ui/light.rs`).
    pub light: WindowKey,
    pub render_passes: WindowKey,
    /// The Engine bench (`ui/bench.rs`).
    pub bench: WindowKey,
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
}

fn key(id: &str, icon: &str, title: &str) -> WindowKey {
    WindowKey::new(id, format!("{icon} {title}")).expect("a valid window key")
}

impl Keys {
    pub fn new() -> Self {
        Self {
            panels: Scope::ALL.map(Panels::new),
            package: key("package", icon::PACKAGE, "Package"),
            scripts: key("scripts", icon::FILE, "Scripts"),
            playtest: key("playtest", icon::CROSSHAIR, "Playtest"),
            light: key("level-light", icon::EYE, "Environment"),
            render_passes: key("render-passes", icon::EYE, "Render passes"),
            bench: key("bench", icon::RUN, "Bench"),
            cinematics: key("cinematics", icon::RUN, "Cinematics"),
            bytes: key("bench-bytes", icon::INFO, "Bytes"),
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

    /// A scope's own windows of the shared panels.
    pub fn panels(&self, scope: Scope) -> &Panels {
        &self.panels[scope.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No two windows share an id, in a scope or across them.
    #[test]
    fn every_window_of_every_scope_has_its_own_id() {
        let keys = Keys::new();
        let mut seen = std::collections::HashSet::new();
        for scope in Scope::ALL {
            let p = keys.panels(scope);
            for key in [
                &p.viewport,
                &p.inspector,
                &p.patches,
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
            &keys.scripts,
            &keys.playtest,
            &keys.light,
            &keys.render_passes,
            &keys.bench,
            &keys.cinematics,
            &keys.bytes,
            &keys.rules,
            &keys.package,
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
        assert_eq!(keys.panels(Scope::Disc).viewport.stable_id(), "disc-viewport");
        assert_eq!(keys.panels(Scope::Project).log.stable_id(), "project-log");
        assert_eq!(keys.panels(Scope::Level).review.stable_id(), "review");
        assert_eq!(keys.panels(Scope::Project).review.stable_id(), "project-review");
        assert_eq!(keys.panels(Scope::Level).chat.stable_id(), "chat");
        assert_eq!(keys.panels(Scope::Disc).chat.stable_id(), "disc-chat");
    }
}
