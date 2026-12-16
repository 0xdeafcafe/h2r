//! Dock destinations shared by shell.panel and the command bar.
use crate::app::{Action, App, Doc, Surface, level_tab::LevelTab, shell::Scope};

pub(crate) struct Panel {
    pub id: &'static str,
    pub label: &'static str,
    at: Location,
}

#[derive(Clone, Copy)]
enum Location {
    Scope(Scope),
    Editor(Surface),
    Document(Doc),
    Tag([u8; 4]),
    Shared,
}

impl Panel {
    const fn new(id: &'static str, label: &'static str, at: Location) -> Self {
        Self { id, label, at }
    }

    fn document(&self, app: &App) -> Option<Doc> {
        app.front_doc()
            .into_iter()
            .chain(app.tabs().iter().rev().map(|tab| tab.doc))
            .find(|doc| match (self.at, *doc) {
                (Location::Document(wanted), doc) => wanted == doc,
                (Location::Tag(group), Doc::Tag(id)) => {
                    !app.as_fields(id) && app.tags.tag(id).is_some_and(|tag| tag.group.0 == group)
                }
                _ => false,
            })
    }

    fn browsed_tag(&self, app: &App) -> bool {
        let Location::Tag(group) = self.at else {
            return false;
        };
        app.scope() == Scope::Disc
            && app.browsing().is_some()
            && app.shown_tags().selected.is_some_and(|id| {
                !app.as_fields(id)
                    && app
                        .shown_tags()
                        .tag(id)
                        .is_some_and(|tag| tag.group.0 == group)
            })
    }

    /// The Map home's tab this panel is: the outliner, the scripts, the
    /// playtests and the cinematics are tabs of the open level, not windows.
    pub fn level_tab(&self) -> Option<LevelTab> {
        LevelTab::ALL.iter().copied().find(|tab| tab.id() == self.id)
    }

    /// One of the Playlists tool's panels: a Live admin's alone.
    pub fn playlists(&self) -> bool {
        matches!(self.at, Location::Editor(Surface::Playlists))
    }

    pub fn available(&self, app: &App) -> bool {
        if self.playlists() && !app.live_account.is_admin() {
            return false;
        }
        if self.level_tab().is_some() {
            return app.level_tab().is_some();
        }
        match self.at {
            Location::Document(_) | Location::Tag(_) => {
                self.browsed_tag(app) || self.document(app).is_some()
            }
            _ => true,
        }
    }

    pub fn open(&self, app: &mut App) {
        app.sync_tabs();
        if let Some(tab) = self.level_tab() {
            app.choose_level_tab(tab);
            return;
        }
        if let Some(drawer) = crate::app::frame::Drawer::parse(self.id) {
            app.frame.home = false;
            app.frame.drawer = Some(drawer);
            app.command_panel = None;
            return;
        }
        // Imports is a page of the strip (docs/apps/studio/imports.md).
        if self.id == "imports" {
            app.imports_show(true, None);
            app.command_panel = None;
            return;
        }
        let scope = app.scope();
        let window = match self.at {
            Location::Scope(scope) => {
                app.set_scope(scope);
                self.id.to_owned()
            }
            Location::Editor(surface) => {
                app.set_scope(Scope::of_tool(surface.tool()));
                app.dispatch(Action::Show(surface));
                app.sync_tabs();
                self.id.to_owned()
            }
            Location::Document(_) | Location::Tag(_) => {
                if !self.browsed_tag(app) {
                    let Some(doc) = self.document(app) else {
                        return;
                    };
                    app.set_scope(app.doc_scope(doc));
                    app.dispatch(Action::FocusDoc(doc));
                }
                self.id.to_owned()
            }
            Location::Shared => {
                let dest = match self.id {
                    "browser" => Scope::Disc,
                    "vr-poses" => Scope::Disc,
                    "packages" => Scope::Package,
                    "live-vr-poses" => Scope::Level,
                    "game" => Scope::Level,
                    "viewport" | "inspector" if !matches!(scope, Scope::Level | Scope::Disc) => {
                        Scope::Level
                    }
                    _ => scope,
                };
                app.set_scope(dest);
                if dest == Scope::Level
                    && app.surface() == Surface::Textures
                    && matches!(self.id, "game" | "live-vr-poses" | "viewport" | "inspector")
                {
                    app.dispatch(Action::Show(Surface::Scene));
                }
                panel_id(dest, if self.id == "packages" { "browser" } else { self.id })
            }
        };
        app.command_panel = Some(window);
    }
}

/// The stable ImGui id of a panel used in several scope layouts.
pub(crate) fn panel_id(scope: Scope, name: &str) -> String {
    let home = if name == "browser" {
        Scope::Project
    } else {
        Scope::Level
    };
    if scope == home {
        name.to_owned()
    } else {
        format!("{}-{name}", scope.id())
    }
}

use Location::{Editor, Shared};
pub(crate) const PANELS: &[Panel] = &[
    Panel::new("sound", "Sound", Location::Tag(*b"snd!")),
    Panel::new("animation", "Animation", Location::Tag(*b"jmad")),
    Panel::new("voice", "Voice", Location::Document(Doc::Voice)),
    Panel::new(
        "forge-variant",
        "Forge variant",
        Location::Document(Doc::Forge),
    ),
    Panel::new("browser", "Tags home", Shared),
    Panel::new("packages", "Packages", Shared),
    Panel::new("vr-poses", "VR poses", Shared),
    Panel::new("live-vr-poses", "Live VR controls", Shared),
    Panel::new("viewport", "Viewport", Shared),
    Panel::new("inspector", "Inspector", Shared),
    Panel::new("game", "Game", Shared),
    Panel::new("patches", "Pending edits", Shared),
    Panel::new("jobs", "Jobs", Shared),
    Panel::new("imports", "Imports", Shared),
    Panel::new("console", "Console", Shared),
    Panel::new("problems", "Problems", Shared),
    Panel::new("review", "Review", Shared),
    Panel::new("chat", "Chat", Shared),
    Panel::new("project-home", "Levels", Location::Scope(Scope::Project)),
    Panel::new("outliner", "Scene outliner", Editor(Surface::Scene)),
    Panel::new("scripts", "Level scripts", Editor(Surface::Scripts)),
    Panel::new("playtest", "Playtests and Simulations", Location::Scope(Scope::Level)),
    Panel::new("render-passes", "Render passes", Location::Scope(Scope::Level)),
    Panel::new("bench", "Bench", Location::Scope(Scope::Level)),
    Panel::new("cinematics", "Cinematics", Location::Scope(Scope::Level)),
    Panel::new(
        "package",
        "Package contents",
        Location::Scope(Scope::Package),
    ),
    Panel::new(
        "rules-script",
        "Game type script",
        Location::Document(Doc::Rules),
    ),
    Panel::new("playlists-list", "Playlists", Editor(Surface::Playlists)),
    Panel::new(
        "playlists-entries",
        "Playlist entries",
        Editor(Surface::Playlists),
    ),
    Panel::new(
        "playlists-inspector",
        "Playlist inspector",
        Editor(Surface::Playlists),
    ),
    Panel::new("screens-list", "UI screens", Editor(Surface::UiScreens)),
    Panel::new(
        "screens-preview",
        "Screen preview",
        Editor(Surface::UiScreens),
    ),
    Panel::new(
        "screens-inspector",
        "Screen inspector",
        Editor(Surface::UiScreens),
    ),
    Panel::new("hud-list", "HUDs", Editor(Surface::Hud)),
    Panel::new("hud-preview", "HUD preview", Editor(Surface::Hud)),
    Panel::new("hud-inspector", "HUD inspector", Editor(Surface::Hud)),
    Panel::new("textures-list", "Bitmaps", Editor(Surface::Textures)),
    Panel::new(
        "textures-canvas",
        "Bitmap canvas",
        Editor(Surface::Textures),
    ),
    Panel::new(
        "textures-inspector",
        "Bitmap inspector",
        Editor(Surface::Textures),
    ),
];
