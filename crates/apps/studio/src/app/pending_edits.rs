//! The one list of unsaved edits that Quit, Restart, another map, Close
//! scenario, Open and another font all ask about (docs/apps/studio/studio-flow.md,
//! "Unsaved edits at every exit"): the dirty tools, the string drafts by
//! map, language and package, the open map's Firefight and Siege layouts,
//! the environment's time of day and its cloud and world drafts (each a
//! row), a typed water height, the variants, scripts and other drafts.
//!
//! [`App::dispatch`] holds an action while its list has edits, and the
//! unsaved-changes dialog (`ui::pending_edits`) offers Save and Review per
//! row, then Save all, Discard and Cancel. Save all saves what it can: a
//! row whose save fails, or that only its own editor saves, stays with the
//! reason, and the action waits. A row's Save saves that row alone; once
//! nothing is left the action goes on. A list with one dirty tool alone
//! keeps the tool's own question, which offers Save, Export map or Save
//! as; the bitmaps alone, whose question has no save, get the list and
//! its row Save. Our UI screens are a row a file ([`Item::UiScreen`]),
//! at an exit and as the UI Screens tab closes: each saved or dropped
//! alone.
//!
//! Each row keeps where its draft is edited and which draft it is
//! ([`Draft`], the string group's map, language and package, the layout's
//! map and mode). Review goes there ([`App::open_page`]) and cancels the
//! held action; when it cannot (another map is open, another font or
//! script took the draft's place) the list stays, with why under the row.

use std::path::PathBuf;

use serde_json::json;
use studio_proto::method;

use super::edit_owner::EditOwner;
use super::game_setup::MapMode;
use super::game_setup::game_type::Lens;
use super::scripts::nav::Key as ScriptKey;
use super::shader_override::Key as ShaderKey;
use super::string_drafts::{DraftFilter, DraftGroup};
use super::ui_screens::edit::ours::{PARTS, SENT, SHARED};
use super::{Action, Answer, App, Doc, SaveTarget, ToolKind, Unsaved};

/// Why the list cannot save a shader override's draft, and what does: it
/// is a renderer override pushed to a paired game, not a file.
const SHADER_SAVE: &str = "a shader override is pushed, not saved: Review opens the tag, where Override (WGSL) pushes it to the paired game; the exit drops the draft";

/// Why the list cannot save a cutscene's draft, and what does: the draft
/// is source the map's scripts did not take.
const CINEMATIC_SAVE: &str = "its recompile failed, so the map's scripts do not hold it: Review opens it on the Cinematics page, with why; the exit drops the draft";

/// What Save all does.
pub const SAVE_ALL: &str = "Saves every open edit into the package it goes to";

/// What an action would drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Quit or Restart: every unsaved edit.
    Exit,
    /// Another map, another source, or the scenario closed: the open
    /// map's edits and bitmaps, its strings, its Firefight and Siege
    /// layouts, the environment (its time of day, cloud and world drafts)
    /// and a typed water height.
    Map,
    /// Another font in the Font editor: the open font's edits.
    Font,
    /// A tab closed that holds its own edits: a skull set, a campaign, the
    /// game type page's file.
    Doc(Doc),
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingEdit {
    /// A tool's unsaved document (the map, a playlist file, the HUD).
    Tool(ToolKind),
    /// A draft one editor holds: the font, the rules script, a game
    /// variant, an animation, pixels, a pose, shader overrides, a Forge
    /// variant, a skull set, a campaign.
    Draft(Draft),
    /// A HaloScript draft no map has yet, by its map, kind and name.
    Script(ScriptKey),
    /// The string drafts of one map, language and package.
    Strings { map: String, language: String, package: String, count: usize },
    /// A map's Firefight or Siege layout that differs from its saved map
    /// variant, keyed by the map and the mode.
    MapMode { map: String, mode: MapMode },
    /// The environment's time of day differs from what is saved.
    Environment { map: String },
    /// The map's cloud layer edited over its source while the open map
    /// holds no `clds` tag (`EnvState::cloud_draft`): the map and the
    /// `content/sky` package whose source it saves into.
    Clouds { map: String, package: String },
    /// The map's world edited over its source while the open map holds no
    /// `wrld` tag (`EnvState::world_source_draft`), as [`PendingEdit::Clouds`].
    World { map: String, package: String },
    /// A tab's own edits, asked about as the tab closes ([`Scope::Doc`]).
    Doc(Doc),
}

/// A draft row: its words, the page that edits it and which draft it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub label: String,
    /// The page Review opens, as [`App::open_page`] takes it; none where
    /// no page can show it now (an animation of a map not open).
    pub page: Option<String>,
    pub item: Item,
}

/// Which draft a [`Draft`] row is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// The open font, by name.
    Font(String),
    /// The cursor and button sets are one package document.
    Controls,
    /// The HUDs of the three games and their weapon pictures, saved
    /// together on this computer.
    HudDesign,
    /// The game type page's script: its file (none for a starter) and
    /// title.
    Rules { path: Option<PathBuf>, title: String },
    /// An animation document of the session, and the map its graph is on.
    Animation { doc: u64, map: Option<String> },
    /// The edits of a tab: the skull set, the campaign, the Forge variant,
    /// a VR pose.
    Tab(Doc),
    /// A Pixels draft of a bitmap, by its tag (`bitm:<path>`): saved here
    /// as the bench saves it, reviewed on the bitmap's page.
    Pixels { tag: String },
    /// A shader override's WGSL draft, by its pass of a shader tag and the
    /// tag's name when the row was made: reviewed on the tag's page.
    Shader { key: ShaderKey, name: String },
    /// A cutscene's draft, a shot edit whose recompile failed, by its map
    /// and the cutscene's name: reviewed on the map's Cinematics page.
    Cinematic { map: String, name: String },
    /// A package cinematic that differs from what the edit target holds,
    /// by its map and script: saved here as package source, reviewed on
    /// the map's Cinematics page.
    Authored { map: String, name: String },
    /// One of our UI screens with unsaved edits, by name: its own file
    /// (`content/ui/screens/<screen>.yaml`), saved and dropped alone.
    UiScreen { screen: String },
    /// The VR page's: the holds, the scopes, the pacing and the buttons.
    Vr,
}

impl PendingEdit {
    /// The open font's row.
    pub fn font(name: &str) -> Self {
        Self::Draft(Draft { label: format!("Font · {name}"), page: Some("fonts".into()), item: Item::Font(name.into()) })
    }

    /// What saving it does.
    pub fn saves(&self) -> &'static str {
        "Saves this one, into the package it goes to"
    }

    /// Where Save puts it, as the Changes pane says it.
    pub fn kept_in(&self, app: &App) -> String {
        match self {
            Self::Strings { package, .. } | Self::Clouds { package, .. } | Self::World { package, .. } => {
                format!("Save to {}", app.package_name(package))
            }
            edit if !edit.saves_here() => "Save it on its own page".to_owned(),
            Self::Draft(_) => "Save to its package".to_owned(),
            _ => format!("Save to {}", app.working_summary().name),
        }
    }

    /// Whether it is the open level, with the tags it holds: what a running
    /// game takes one by one.
    pub fn is_level(&self) -> bool {
        matches!(self, Self::Tool(ToolKind::Scenario))
    }

    /// Whether it is the level's sky, light and air.
    pub fn is_sky(&self) -> bool {
        matches!(self, Self::Environment { .. } | Self::Clouds { .. } | Self::World { .. })
    }

    /// The row's words in the dialog and in a refusal.
    pub fn label(&self, app: &App) -> String {
        match self {
            Self::Tool(tool) => app.edit_owner_name(EditOwner::Tool(*tool)),
            Self::Draft(draft) => draft.label.clone(),
            Self::Script(key) => key.title(),
            Self::Strings { map, language, package, count } => {
                format!("{count} string{} · {} · {language} · {package}", plural(*count), app.name_of_map(map))
            }
            Self::MapMode { map, mode } => format!("{} layout · {}", mode.label(), app.name_of_map(map)),
            Self::Environment { map } => format!("Time of day · {}", app.name_of_map(map)),
            Self::Clouds { map, package } => format!("Clouds · {} · {package}", app.name_of_map(map)),
            Self::World { map, package } => format!("World · {} · {package}", app.name_of_map(map)),
            // The playlist file by name: what Save writes and Discard drops.
            Self::Doc(Doc::Playlists) => match app.hoppers.path().and_then(|p| p.file_name()) {
                Some(file) => format!("{} · {}", app.doc_title(Doc::Playlists), file.to_string_lossy()),
                None => app.doc_title(Doc::Playlists),
            },
            Self::Doc(doc) => app.doc_title(*doc),
        }
    }

    /// A tool's row: a tool's document, or one of our UI screens (the
    /// UI Screens tool's edits, a row a file). The tool question of the
    /// agent API covers these.
    pub fn is_tool(&self) -> bool {
        matches!(self, Self::Tool(_) | Self::Draft(Draft { item: Item::UiScreen { .. }, .. }))
    }

    /// Save all and the row's Save can write it here; the rest are saved
    /// in their editors.
    pub fn saves_here(&self) -> bool {
        match self {
            Self::Draft(draft) => matches!(
                draft.item,
                Item::Font(_)
                    | Item::Controls
                    | Item::HudDesign
                    | Item::Rules { .. }
                    | Item::Tab(Doc::Skulls | Doc::Campaigns | Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_))
                    | Item::Pixels { .. }
                    | Item::Authored { .. }
                    | Item::UiScreen { .. }
                    | Item::Vr
            ),
            Self::Script(_) => false,
            _ => true,
        }
    }

    /// For a row the list cannot save: where it is saved and how, the
    /// dialog's words beside its Review.
    pub fn saved_by(&self) -> Option<&'static str> {
        match self {
            Self::Script(_) => Some("Compile it into its map in Scripts, then save the map: Review opens it"),
            Self::Draft(draft) => match draft.item {
                Item::Animation { .. } => Some("Saved in the animation editor: Review opens it on its graph"),
                Item::Tab(Doc::Forge) => Some("Saved on the Forge variant's tab: Review opens it"),
                Item::Tab(Doc::SourceAsset(_)) => Some("Saved on the pose's tab: Review opens it"),
                Item::Shader { .. } => Some(SHADER_SAVE),
                Item::Cinematic { .. } => Some(CINEMATIC_SAVE),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether `other` is this row, whatever either counts: a string group
    /// is its map, language and package, so a save that wrote some of its
    /// drafts leaves the same row with a smaller count.
    pub fn same_row(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Strings { map, language, package, .. },
                Self::Strings { map: m, language: l, package: p, .. },
            ) => map == m && language == l && package == p,
            _ => self == other,
        }
    }
}

/// What a save that left its document unsaved says: the first error it
/// logged (the playlist's "needs a title", the campaign's "needs a
/// mission"), else where to read more.
pub(super) fn save_failure(lines: &[(bool, String)]) -> String {
    lines
        .iter()
        .find(|(error, _)| *error)
        .map_or_else(|| "the save did not finish: the Console's Log has the details".to_owned(), |(_, text)| text.clone())
}

/// Why a `strings.draft.save` reply did not write everything: the first
/// string that failed, its reason, and how many more failed. None when
/// every draft was written.
fn strings_failure(done: &serde_json::Value) -> Option<String> {
    let failed = done["failed"].as_array().filter(|f| !f.is_empty())?;
    let first = &failed[0];
    let id = first["id"].as_str().unwrap_or("a string");
    let why = first["error"].as_str().unwrap_or("it did not save");
    Some(match failed.len() - 1 {
        0 => format!("{id}: {why}"),
        more => format!("{id}: {why} (and {more} more)"),
    })
}

/// The list a held action shows: the rows, the reason each row that did
/// not save gave, and why the last Review could not open its row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingList {
    pub edits: Vec<PendingEdit>,
    pub failed: Vec<(PendingEdit, String)>,
    pub review: Option<(PendingEdit, String)>,
    /// What this list's saves wrote so far, one receipt a row: its label
    /// and where it went. A Save all that left a row unsaved still says
    /// what it wrote (Cancel does not take a written file back).
    pub saved: Vec<String>,
}

impl PendingList {
    /// Why `edit` did not save, if it did not ([`PendingEdit::same_row`]:
    /// a string group's count may have changed since).
    pub fn failure(&self, edit: &PendingEdit) -> Option<&str> {
        self.failed.iter().find(|(e, _)| e.same_row(edit)).map(|(_, why)| why.as_str())
    }

    /// Why Review could not open `edit`, when its last Review could not.
    pub fn review_failure(&self, edit: &PendingEdit) -> Option<&str> {
        self.review.as_ref().filter(|(e, _)| e.same_row(edit)).map(|(_, why)| why.as_str())
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Whether `action` leaves the open map: the arms of `Action::discards`
/// that drop the map's edits.
pub(super) fn leaves_map(app: &App, action: &Action) -> bool {
    match action {
        Action::InLevelPanel(inner) => leaves_map(app, inner),
        Action::OpenSource(_) | Action::OpenContent { .. } | Action::OpenStoreLevel { .. } | Action::OpenOwnShape => true,
        Action::DropFile { file, .. } => super::assets::DropKind::of(file).is_none(),
        Action::SelectMap(name) if super::tag_browse::opens_as_tags(name) => false,
        Action::SelectMap(name) => app.loaded.as_deref() != Some(name.as_str()) || app.opened_package.is_some(),
        Action::OpenPackageEntry(key) => app.opened_package.as_deref() != Some(key.as_str()),
        Action::OpenMapPack(key) => {
            app.pack_entry(key).is_some_and(|m| app.opened_pack_map() != Some(m.map.as_str()))
        }
        Action::SelectHalo1Map(_) | Action::SelectEvolvedMap { .. } => true,
        Action::OpenAsset { asset, map: Some(name) } | Action::OpenFields { asset, map: Some(name) }
        | Action::TryTag { asset, map: name, .. } => {
            !asset.starts_with("package:")
                && (app.loaded.as_deref() != Some(name.as_str())
                    || app.opened_package.is_some()
                    || app.browsing().is_some())
        }
        Action::OpenWork { id, landed: false } => app.work_opens(id).is_some_and(|open| leaves_map(app, &open)),
        Action::TryIt { id, landed: false } => app.try_opens(id).is_some_and(|open| leaves_map(app, &open)),
        Action::CloseDoc(Doc::Map) => true,
        _ => false,
    }
}

/// What `action` would drop, if it drops anything this list covers.
pub fn scope_of(app: &App, action: &Action) -> Option<Scope> {
    match action {
        Action::Quit | Action::RestartStudio => Some(Scope::Exit),
        Action::OpenFont(name) if app.font_switch_drops(name) => Some(Scope::Font),
        a if leaves_map(app, a) => Some(Scope::Map),
        Action::CloseDoc(doc)
            if !app.doc_edits(*doc).is_empty()
                || closes_changed_playlists(app, *doc)
                || closes_changed_screens(app, *doc) =>
        {
            Some(Scope::Doc(*doc))
        }
        _ => None,
    }
}

/// Closing the UI Screens tab drops every screen of ours with unsaved
/// edits: the list asks about each file by name, with its own Save.
fn closes_changed_screens(app: &App, doc: Doc) -> bool {
    doc == Doc::Ui && app.ui_screens.edit.dirty()
}

/// Closing the Playlists tab drops the open playlist file's unsaved
/// edits: the list asks about that file alone, by name, as closing the
/// tab ("closing the Playlists tab"), not as some other action.
fn closes_changed_playlists(app: &App, doc: Doc) -> bool {
    doc == Doc::Playlists && app.tool_dirty(ToolKind::Playlists)
}

impl App {
    /// The rows the package page lists above the package's
    /// patches: every unsaved edit, the one list Quit asks about, each
    /// with its words. Review on a row goes to it ([`App::review_pending`]).
    pub fn unsaved_rows(&self) -> Vec<(PendingEdit, String)> {
        self.pending_edits(Scope::Exit)
            .into_iter()
            .map(|edit| {
                let label = edit.label(self);
                (edit, label)
            })
            .collect()
    }

    /// Every unsaved edit `scope` would drop, in the dialog's order.
    pub fn pending_edits(&self, scope: Scope) -> Vec<PendingEdit> {
        if scope == Scope::Font {
            return self.font_row().into_iter().collect();
        }
        let mut out = Vec::new();
        let tools: &[ToolKind] = match scope {
            Scope::Exit => &ToolKind::ALL,
            // The browsed maps' drafts too: another source has other maps.
            Scope::Map | Scope::Font => &[ToolKind::Scenario, ToolKind::Tags, ToolKind::Textures],
            // The game type page: its script and its variant, a row each.
            Scope::Doc(Doc::Rules) => return self.game_type_close_rows(),
            // Each screen of ours a row, by its file.
            Scope::Doc(Doc::Ui) => return self.ui_screen_rows(),
            Scope::Doc(doc) => {
                if !self.doc_edits(doc).is_empty() || closes_changed_playlists(self, doc) {
                    out.push(PendingEdit::Doc(doc));
                }
                return out;
            }
        };
        // Our UI screens are a row each, not one row for the tool: each is
        // its own file, saved and dropped alone.
        out.extend(
            tools
                .iter()
                .copied()
                .filter(|t| *t != ToolKind::UiScreens && self.tool_dirty(*t))
                .map(PendingEdit::Tool),
        );
        if tools.contains(&ToolKind::UiScreens) {
            out.extend(self.ui_screen_rows());
        }
        let map = self.loaded_map().or_else(|| self.session.map_name()).map(str::to_owned);
        for (key, count) in self.string_drafts.groups() {
            if scope == Scope::Map && map.as_deref() != Some(key.map.as_str()) {
                continue;
            }
            out.push(PendingEdit::Strings { map: key.map, language: key.language, package: key.package, count });
        }
        // The layouts are the open map's (the tools key their state on the
        // session's map): another map's tool state starts afresh.
        let leaving = if scope == Scope::Map { self.session.map_name() } else { None };
        out.extend(self.map_mode_rows(leaving));
        // The open map's cutscene drafts: they go with the map.
        out.extend(self.cinematic_draft_rows());
        let env = &self.pairing.environment;
        if let Some(map) = &env.map
            && env.dirty()
        {
            out.push(PendingEdit::Environment { map: map.clone() });
        }
        // The cloud and world drafts over their sources, each on its own:
        // the time of day's save writes neither.
        if let Some(map) = &env.map {
            if let Some(item) = env.cloud_draft() {
                out.push(PendingEdit::Clouds { map: map.clone(), package: item.package() });
            }
            if let Some(item) = env.world_source_draft() {
                out.push(PendingEdit::World { map: map.clone(), package: item.package() });
            }
        }
        if scope == Scope::Exit {
            out.extend(self.draft_rows());
            out.extend(self.unsaved_script_drafts().into_iter().map(PendingEdit::Script));
        }
        out
    }

    /// Our UI screens with unsaved edits, typed text counted: a row each,
    /// named by its file.
    pub(super) fn ui_screen_rows(&self) -> Vec<PendingEdit> {
        self.ui_screens
            .edit
            .dirty_screens()
            .into_iter()
            .map(|screen| {
                PendingEdit::Draft(Draft {
                    label: match screen.as_str() {
                        SHARED => "Where buttons go · links.yaml".to_owned(),
                        PARTS => "Parts of the kit · parts.yaml".to_owned(),
                        SENT => {
                            let package = self.ui_screens.edit.ours.home().map_or("the package", |home| &home.id);
                            format!("Where the game's buttons go · links.yaml in {package}")
                        }
                        _ => format!("UI screen · {screen}.yaml"),
                    },
                    page: Some(self.doc_key(Doc::Ui)),
                    item: Item::UiScreen { screen },
                })
            })
            .collect()
    }

    /// What closing the game type page asks about ([`App::doc_edits`]):
    /// its file's row, the rules and the presets together.
    fn game_type_close_rows(&self) -> Vec<PendingEdit> {
        let lenses = self.doc_edits(Doc::Rules);
        self.draft_rows()
            .into_iter()
            .filter(|row| match row {
                PendingEdit::Draft(Draft { item: Item::Rules { .. }, .. }) => lenses.contains(&Lens::Rules),
                _ => false,
            })
            .collect()
    }

    /// The open font's row, while it has unsaved edits.
    fn font_row(&self) -> Option<PendingEdit> {
        self.font_edit.open.as_ref().filter(|f| f.unsaved()).map(|f| PendingEdit::font(&f.name))
    }

    /// The drafts editors hold, one row each, with the page that edits
    /// each and which draft it is. Drafts outlive their tabs, the map and
    /// the selected editor.
    pub(super) fn draft_rows(&self) -> Vec<PendingEdit> {
        let row = |label: String, page: Option<String>, item| PendingEdit::Draft(Draft { label, page, item });
        let mut out: Vec<PendingEdit> =
            self.pixels.unsaved().map(|tag| row(format!("Picture · {tag}"), None, Item::Pixels { tag: tag.to_owned() })).collect();
        out.extend(self.font_row());
        if self.controls.dirty() {
            out.push(row("Cursors and buttons".into(), Some("controls".into()), Item::Controls));
        }
        let huds = self.sandbox_design.unsaved();
        if !huds.is_empty() {
            out.push(row(format!("HUD · {}", huds.join(", ")), Some(self.doc_key(Doc::Hud)), Item::HudDesign));
        }
        if self.vr_desk.dirty() {
            let label = format!("VR · {}", self.vr_desk.unsaved().join(", "));
            out.push(row(label, Some("engine-vr".into()), Item::Vr));
        }
        for (i, source) in self.source_assets.iter().enumerate() {
            let doc = Doc::SourceAsset(i);
            if let Some(source) = source
                && self.vr_grip(doc).is_some_and(|grip| grip.dirty())
            {
                out.push(row(format!("VR pose · {}", source.title()), Some(self.doc_key(doc)), Item::Tab(doc)));
            }
        }
        for (doc, name, map, page) in self.unsaved_animation_docs() {
            out.push(row(format!("Animation · {name}"), page, Item::Animation { doc, map }));
        }
        // A row a pass: the tag by name, so Review finds the same tag.
        for key in self.shader_overrides.draft_keys() {
            let name = match self.tags.tag(key.tag) {
                Some(_) => super::tag_api::display_name(&self.tags, key.tag),
                None => format!("tag {:#010x}", key.tag.0),
            };
            let label = format!("Shader override · {name} · pass {}", key.pass);
            out.push(row(label, None, Item::Shader { key, name }));
        }
        if self.game_type_dirty(Lens::Presets) {
            let item = Item::Rules { path: self.rules.path.clone(), title: self.rules.title.clone() };
            out.push(row(format!("Rules script · {}", self.rules.title), Some(self.doc_key(Doc::Rules)), item));
        }
        for g in self.shader_graphs.all().iter().filter(|g| g.is_changed()) {
            let doc = Doc::Material(g.id);
            out.push(row(format!("Material · {}", g.title()), Some(self.doc_key(doc)), Item::Tab(doc)));
        }
        for m in self.mixes.all().iter().filter(|m| m.is_changed()) {
            let doc = Doc::Sound(m.id);
            out.push(row(format!("Sound · {}", m.title()), Some(self.doc_key(doc)), Item::Tab(doc)));
        }
        for a in self.asset_docs.all().iter().filter(|a| a.history.dirty()) {
            let doc = Doc::Asset(a.id);
            out.push(row(format!("Asset · {}", a.title()), Some(self.doc_key(doc)), Item::Tab(doc)));
        }
        if self.doc_dirty(Doc::Forge) {
            out.push(row("Forge variant".into(), Some(self.doc_key(Doc::Forge)), Item::Tab(Doc::Forge)));
        }
        // Each by name, so the row says which set or campaign it saves.
        let named = |what: &str, name: &str| if name.trim().is_empty() { what.to_owned() } else { format!("{what} · {}", name.trim()) };
        if self.game_setup.skulls.dirty() {
            let label = named("Skull set", &self.game_setup.skulls.set.name);
            out.push(row(label, Some(self.doc_key(Doc::Skulls)), Item::Tab(Doc::Skulls)));
        }
        // An untouched new campaign is clean (`CampaignEditor::dirty`).
        if self.game_setup.campaign.dirty() {
            let label = named("Campaign", &self.game_setup.campaign.info.name);
            out.push(row(label, Some(self.doc_key(Doc::Campaigns)), Item::Tab(Doc::Campaigns)));
        }
        out
    }

    /// The open map's cutscene drafts: each shot edit whose recompile
    /// failed, kept with why until it compiles
    /// ([`super::cinematics::CinematicsTool::pending`]), and each package
    /// cinematic the edit target does not hold as edited
    /// ([`super::cinematics::authored`]), which Save writes there. Each is a
    /// row; Review opens the Cinematics page on it.
    pub(super) fn cinematic_draft_rows(&self) -> Vec<PendingEdit> {
        let Some(map) = self.loaded_map().or_else(|| self.session.map_name()) else {
            return Vec::new();
        };
        self.cinematic_drafts()
            .into_iter()
            .map(|(name, why)| {
                PendingEdit::Draft(Draft {
                    label: format!("Cinematic draft · {name} · {map} (did not compile: {why})"),
                    page: Some("cinematics".into()),
                    item: Item::Cinematic { map: map.to_owned(), name },
                })
            })
            .chain(self.cinematic_authored_unsaved().into_iter().map(|(name, title)| {
                PendingEdit::Draft(Draft {
                    label: format!("Cinematic · {title} · {map} (package source, unsaved)"),
                    page: Some("cinematics".into()),
                    item: Item::Authored { map: map.to_owned(), name },
                })
            }))
            .collect()
    }

    /// The Firefight and Siege layouts that differ from their saved map
    /// variants, keyed by the map each tool's state is for; only `map`'s
    /// when one is named. A Firefight layout counts the open map's marks,
    /// so its state is only compared on its own map.
    pub(super) fn map_mode_rows(&self, map: Option<&str>) -> Vec<PendingEdit> {
        let open = self.session.map_name();
        let firefight = self.game_setup.firefight.map.as_deref().filter(|m| open == Some(*m) && self.firefight_dirty());
        let siege = self.game_setup.siege.map.as_deref().filter(|_| self.game_setup.siege.dirty());
        [(firefight, MapMode::Firefight), (siege, MapMode::Siege)]
            .into_iter()
            .filter_map(|(m, mode)| Some(PendingEdit::MapMode { map: m?.to_owned(), mode }))
            .filter(|row| match (row, map) {
                (PendingEdit::MapMode { map: m, .. }, Some(want)) => m == want,
                _ => true,
            })
            .collect()
    }

    /// The list `action` would be held on: none when it drops nothing, or
    /// when one dirty tool is all and its own question can save it.
    pub(super) fn pending_list_for(&self, action: &Action) -> Option<PendingList> {
        let edits = self.pending_edits_for(action, scope_of(self, action)?);
        match edits.as_slice() {
            [] => None,
            // A UI screen's, the bitmaps' or the browsed maps' own question
            // has no Save: the list's row has it (`save_tool`).
            [PendingEdit::Tool(tool)] if !matches!(tool, ToolKind::UiScreens | ToolKind::Textures | ToolKind::Tags) => None,
            _ => Some(PendingList { edits, ..PendingList::default() }),
        }
    }

    pub(super) fn pending_edits_for(&self, action: &Action, scope: Scope) -> Vec<PendingEdit> {
        let mut edits = self.pending_edits(scope);
        if matches!(action, Action::RestartStudio) && self.string_drafts.carry_on_restart {
            edits.retain(|edit| !matches!(edit, PendingEdit::Strings { .. }));
        }
        edits
    }

    /// The list the held action shows, when it is held on one.
    pub fn pending_list(&self) -> Option<&PendingList> {
        match &self.pending {
            Some((_, Unsaved::List(list))) => Some(list),
            _ => None,
        }
    }

    /// Answer the list: Save all, Discard (every row, when the list is
    /// still what was shown; else it asks again), or Cancel.
    pub(super) fn resolve_list(&mut self, action: Action, list: PendingList, answer: Answer) {
        let scope = scope_of(self, &action).unwrap_or(Scope::Exit);
        match answer {
            Answer::Cancel | Answer::SaveAs(_) => {}
            Answer::Discard => {
                if self.pending_edits_for(&action, scope) == list.edits {
                    // What is drafted for the open level goes before the
                    // level does: the drafts are found by it.
                    let (tools, drafts): (Vec<_>, Vec<_>) = list.edits.iter().partition(|edit| edit.is_tool());
                    for edit in drafts.into_iter().chain(tools) {
                        self.discard_pending(edit);
                    }
                    // A draft its editor keeps goes with the exit itself.
                    self.run(action);
                } else {
                    self.dispatch(action);
                }
            }
            // The map alone, to a home of its own: written on the worker,
            // and the action goes on once it is.
            Answer::Save
                if self.aside()
                    && matches!(list.edits.as_slice(), [PendingEdit::Tool(ToolKind::Scenario | ToolKind::Textures)])
                    && matches!(self.save_target(), SaveTarget::File(_) | SaveTarget::Package(_)) =>
            {
                self.run(Action::Save);
                if self.saves.busy() {
                    self.hold_for_save(action);
                } else {
                    self.dispatch(action);
                }
            }
            Answer::Save => {
                let (failed, saved) = self.save_pending_receipts(&list.edits);
                let saved: Vec<String> = list.saved.into_iter().chain(saved).collect();
                if failed.is_empty() {
                    for receipt in &saved {
                        self.info(receipt.clone());
                    }
                    self.dispatch(action);
                    return;
                }
                self.log_failed(&failed);
                self.hold_after_save(action, scope, failed, saved);
            }
        }
    }

    /// A row's own Save: that row alone is saved and the list stays, with
    /// the row gone or saying why it did not save. Once the list is empty
    /// the held action goes on.
    pub fn save_pending_row(&mut self, edit: &PendingEdit) {
        if self.pending_list().is_none() {
            return;
        }
        let Some((action, Unsaved::List(list))) = self.pending.take() else {
            unreachable!("held on a list, checked above");
        };
        let scope = scope_of(self, &action).unwrap_or(Scope::Exit);
        let mut failed: Vec<_> = list.failed.into_iter().filter(|(e, _)| !e.same_row(edit)).collect();
        let (now, saved) = self.save_pending_receipts(std::slice::from_ref(edit));
        self.log_failed(&now);
        failed.extend(now);
        let saved = list.saved.into_iter().chain(saved).collect();
        self.hold_after_save(action, scope, failed, saved);
    }

    /// After a save: the action goes on once `scope` has nothing left,
    /// else it waits on the list again, each row that did not save with
    /// why.
    fn hold_after_save(&mut self, action: Action, scope: Scope, failed: Vec<(PendingEdit, String)>, saved: Vec<String>) {
        let edits = self.pending_edits_for(&action, scope);
        if edits.is_empty() {
            for receipt in &saved {
                self.info(receipt.clone());
            }
            self.dispatch(action);
            return;
        }
        // A string group that saved in part is the same row with a
        // smaller count: its reason stays with it.
        let failed = failed.into_iter().filter(|(e, _)| edits.iter().any(|x| x.same_row(e))).collect();
        self.ask_unsaved(action, Unsaved::List(PendingList { edits, failed, review: None, saved }));
    }

    /// Each row that did not save, in the Log.
    fn log_failed(&mut self, failed: &[(PendingEdit, String)]) {
        for (edit, why) in failed {
            let label = edit.label(self);
            self.error(format!("{label} did not save: {why}"));
        }
    }

    /// The Strings page's **Save all** (`Action::SaveAllStrings`; Cmd+S
    /// saves only the group on screen): every string draft, group by
    /// group, and says which group did not.
    pub(super) fn save_strings(&mut self) {
        let edits: Vec<_> = self
            .pending_edits(Scope::Exit)
            .into_iter()
            .filter(|e| matches!(e, PendingEdit::Strings { .. }))
            .collect();
        match self.save_pending(&edits).first() {
            Some((edit, why)) => {
                let label = edit.label(self);
                self.error(format!("Strings: {label} did not save: {why}"));
            }
            None => self.info(format!("Strings: saved {} group{}", edits.len(), if edits.len() == 1 { "" } else { "s" })),
        }
    }

    /// Save each row that saves here; the rows that did not, with why.
    pub fn save_pending(&mut self, edits: &[PendingEdit]) -> Vec<(PendingEdit, String)> {
        self.save_pending_receipts(edits).0
    }

    /// [`Self::save_pending`], with a receipt for each row that saved: its
    /// label (the document by name) and where it went, as its save said
    /// it. The list keeps these, so a Save all that saved some rows says
    /// what it wrote, even when another row stays unsaved.
    fn save_pending_receipts(&mut self, edits: &[PendingEdit]) -> (Vec<(PendingEdit, String)>, Vec<String>) {
        let mut failed = Vec::new();
        let mut saved = Vec::new();
        for edit in edits {
            let label = edit.label(self);
            let mark = self.log_mark();
            match self.save_one(edit) {
                Ok(()) => {
                    let said = self.logged_since(mark).into_iter().rev().find(|(error, _)| !error).map(|(_, text)| text);
                    saved.push(match said {
                        Some(text) => format!("{label}: {text}"),
                        None => format!("{label}: saved"),
                    });
                }
                Err(why) => failed.push((edit.clone(), why)),
            }
        }
        (failed, saved)
    }

    fn save_one(&mut self, edit: &PendingEdit) -> Result<(), String> {
        match edit {
            PendingEdit::Tool(tool) => self.save_tool(*tool),
            PendingEdit::Draft(draft) => self.save_draft(draft),
            PendingEdit::Script(_) => Err("compile it into its map in Scripts, then save the map: Review opens it".into()),
            PendingEdit::Doc(doc) => self.save_doc_edits(*doc),
            PendingEdit::Strings { map, language, package, .. } => {
                let params = json!({"map": map, "language": language, "package": package});
                let done = crate::api::Api::new()
                    .call(self, method::STRINGS_DRAFT_SAVE, params)
                    .map_err(|e| e.message)?;
                strings_failure(&done).map_or(Ok(()), Err)
            }
            PendingEdit::MapMode { map, mode } => self.save_map_mode(map, *mode),
            PendingEdit::Environment { map } => {
                if self.pairing.environment.map.as_deref() != Some(map.as_str()) {
                    return Err(format!("the environment open is not {map}'s"));
                }
                super::environment::save(self).map(|_| ())
            }
            PendingEdit::Clouds { map, .. } | PendingEdit::World { map, .. } => {
                if self.pairing.environment.map.as_deref() != Some(map.as_str()) {
                    return Err(format!("the environment open is not {map}'s"));
                }
                match edit {
                    PendingEdit::Clouds { .. } => super::clouds::save(self).map(|_| ()),
                    _ => super::world_tag::save(self).map(|_| ()),
                }
            }
        }
    }

    /// A draft row's save, where the list can run it: the font to its
    /// output file, the script as the game type page saves it, the game
    /// variant to its own file whichever game type the page shows, the
    /// skull set and the campaign as their tabs do, a Pixels draft as the
    /// bench does (into the write target).
    fn save_draft(&mut self, draft: &Draft) -> Result<(), String> {
        match &draft.item {
            Item::Font(_) => self.save_font_draft(),
            Item::Controls => self.controls_save(),
            Item::HudDesign => crate::ui::sandbox::save(self),
            Item::Rules { .. } => self.game_type_save(Lens::Rules).map(|_| ()),
            Item::Tab(doc @ (Doc::Skulls | Doc::Campaigns | Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_))) => self.save_doc_edits(*doc),
            Item::Pixels { tag } => self.pixels_save_draft(tag),
            Item::Shader { .. } => Err(SHADER_SAVE.into()),
            Item::Cinematic { .. } => Err(CINEMATIC_SAVE.into()),
            Item::Authored { name, .. } => self.cinematic_save(Some(name)).map(drop).map_err(|e| e.message().to_owned()),
            Item::UiScreen { screen } => self.ui_save_screen(screen).map(drop),
            Item::Vr => self.save_vr(),
            Item::Tab(_) | Item::Animation { .. } => Err("its own editor saves it: Review opens it".into()),
        }
    }

    /// Save `map`'s `mode` layout as its map variant in the save package,
    /// as the tool's Save does. Refused while another map is open: the
    /// layout names the map's entries.
    fn save_map_mode(&mut self, map: &str, mode: MapMode) -> Result<(), String> {
        if self.session.map_name() != Some(map) {
            return Err(format!("{map} is not open: its {} layout saves with it open", mode.label()));
        }
        let package = self.save_package(None)?;
        let saved = match mode {
            MapMode::Firefight => self.firefight_save(&package),
            MapMode::Siege => self.siege_save(&package),
        };
        saved.map(|_| ()).map_err(|e| e.to_string())
    }

    /// A tool's save, as its own question's Save runs it. One that needs a
    /// path or a package first says so.
    fn save_tool(&mut self, tool: ToolKind) -> Result<(), String> {
        let mark = self.log_mark();
        match tool {
            ToolKind::Scenario | ToolKind::Textures => match self.save_target() {
                SaveTarget::File(_) | SaveTarget::Package(_) | SaveTarget::EditTarget(_) => {
                    self.inline(|app| app.run(Action::Save))
                }
                _ => return Err("it needs Export map: Review opens it".into()),
            },
            // With no package chosen it goes to Unsorted (`App::save_package`).
            ToolKind::Playlists => self.run(Action::SaveHopper),
            ToolKind::Hud => return Err("the HUD saves with Save as: Review opens it".into()),
            ToolKind::UiScreens => {
                self.ui_save_ours()?;
            }
            // The browsed maps' drafts, filed in the edit target.
            ToolKind::Tags => {
                let said = self.save_browsed()?;
                self.info(said);
            }
            ToolKind::Scripts | ToolKind::Package => {}
        }
        let beyond = match (tool, self.save_target()) {
            (ToolKind::Scenario | ToolKind::Textures, SaveTarget::EditTarget(_)) => self.edits_beyond_lines(),
            _ => Vec::new(),
        };
        if !self.tool_dirty(tool) {
            Ok(())
        } else if !beyond.is_empty() {
            Err(format!(
                "its {} cannot be saved in a package: File > Export map... writes them with the whole map",
                beyond.join(", ")
            ))
        } else {
            Err(save_failure(&self.logged_since(mark)))
        }
    }

    /// Drop one row's edits.
    pub fn discard_pending(&mut self, edit: &PendingEdit) {
        match edit {
            PendingEdit::Tool(tool) => self.close_tool(*tool),
            // The file goes back to what was last opened or saved: closing
            // the game type page keeps its editors.
            PendingEdit::Draft(Draft { item: Item::Rules { .. }, .. }) => {
                if self.rules.dirty() {
                    self.rules.revert();
                }
            }
            PendingEdit::Draft(Draft { item: Item::Cinematic { name, .. }, .. }) => {
                self.cinematic_drop_draft(name);
            }
            PendingEdit::Draft(Draft { item: Item::Authored { name, .. }, .. }) => {
                self.cinematic_authored_revert(name);
            }
            PendingEdit::Draft(Draft { item: Item::UiScreen { screen }, .. }) => self.ui_discard_screen(screen),
            PendingEdit::Draft(Draft { item: Item::Vr, .. }) => self.vr_desk.discard(),
            PendingEdit::Draft(Draft { item: Item::Controls, .. }) => self.controls_discard(),
            // Its editor keeps it until the exit (or the other font) drops it.
            PendingEdit::Draft(_) | PendingEdit::Script(_) => {}
            // The tool starts afresh: the next map reads its own layout.
            PendingEdit::MapMode { mode: MapMode::Firefight, .. } => self.game_setup.firefight = Default::default(),
            PendingEdit::MapMode { mode: MapMode::Siege, .. } => self.game_setup.siege = Default::default(),
            PendingEdit::Strings { map, language, package, .. } => {
                self.string_drafts.discard(&DraftFilter {
                    map: Some(map.clone()),
                    language: Some(language.clone()),
                    package: Some(package.clone()),
                    id: None,
                });
            }
            PendingEdit::Environment { .. } => {
                super::environment::revert(self);
                let _ = super::environment::apply(self);
            }
            PendingEdit::Clouds { .. } => {
                if let Err(why) = super::clouds::discard_draft(self) {
                    self.error(format!("The cloud draft was not put back: {why}"));
                }
            }
            PendingEdit::World { .. } => {
                if let Err(why) = super::world_tag::discard_draft(self) {
                    self.error(format!("The world draft was not put back: {why}"));
                }
            }
            PendingEdit::Doc(doc) => self.discard_doc_edits(*doc),
        }
    }

    /// Review a row: the held action is cancelled and the row's draft
    /// comes to the front in its editor. When it cannot be opened the
    /// action stays held and the list says why under the row.
    pub fn review_pending(&mut self, edit: &PendingEdit) {
        let held = self.pending.take();
        let Err(why) = self.review_row_go(edit) else {
            return;
        };
        // From the package page, with no list held: the status
        // line says why.
        if held.is_none() {
            return self.error(format!("{}: {why}", edit.label(self)));
        }
        // A page that asked a question of its own keeps it.
        if self.pending.is_none() {
            self.pending = held.map(|(action, owner)| match owner {
                Unsaved::List(list) => (action, Unsaved::List(PendingList { review: Some((edit.clone(), why)), ..list })),
                other => (action, other),
            });
        }
    }

    /// Go to `edit`'s draft: its page ([`App::open_page`]) and the draft
    /// on it. `Err` says why it cannot be shown now.
    fn review_row_go(&mut self, edit: &PendingEdit) -> Result<(), String> {
        match edit {
            PendingEdit::Tool(tool) => self.bring_tool_forward(*tool),
            PendingEdit::Strings { map, language, package, .. } => {
                return self.review_strings(DraftGroup {
                    map: map.clone(),
                    language: language.clone(),
                    package: package.clone(),
                });
            }
            PendingEdit::MapMode { map, mode } => {
                if self.session.map_name() != Some(map.as_str()) {
                    return Err(format!("{map} is not open: its {} layout is edited with it open", mode.label()));
                }
                if !self.choose_level_tab(mode.tab()) {
                    return Err(format!("the {} editor did not open", mode.label()));
                }
            }
            PendingEdit::Environment { .. } | PendingEdit::Clouds { .. } | PendingEdit::World { .. } => {
                if self.level_tab().is_none() {
                    return Err("no level is open: the environment is edited in its World".into());
                }
                // The section that edits the row's draft, in front.
                let tab = match edit {
                    PendingEdit::Clouds { .. } => "clouds",
                    PendingEdit::World { .. } => "world",
                    _ => "sun",
                };
                self.env_tab_show(tab)?;
            }
            PendingEdit::Script(key) => return self.reveal_script_draft(key),
            PendingEdit::Draft(draft) => return self.review_draft(draft),
            PendingEdit::Doc(doc) => self.focus_tab(*doc),
        }
        Ok(())
    }

    /// A draft row's page, with that draft in front on it. The draft must
    /// still be the one its editor holds.
    fn review_draft(&mut self, draft: &Draft) -> Result<(), String> {
        let label = &draft.label;
        let page = draft.page.as_deref();
        match &draft.item {
            Item::Font(name) => {
                if self.font_edit.open.as_ref().map(|f| f.name.as_str()) != Some(name.as_str()) {
                    return Err(format!("{name} is no longer the open font"));
                }
            }
            Item::Rules { path, title } => {
                if self.rules.path != *path || self.rules.title != *title {
                    return Err(format!("the script open is {} now", self.rules.title));
                }
                // The file's own lens: Presets when that is in front.
                if !self.game_setup.game_type.lens.is_file() {
                    self.game_setup.game_type.lens = Lens::Rules;
                }
            }
            Item::Animation { doc, map } => {
                let Some(page) = page else {
                    let map = map.as_deref().unwrap_or("its map");
                    return Err(format!("{map} is not open: open it to review the animation"));
                };
                self.anim_doc_tag(*doc).map_err(|e| e.to_string())?;
                self.open_page(page)?;
                self.anim.review = Some(*doc);
                return Ok(());
            }
            Item::Tab(_) | Item::Vr | Item::Controls | Item::HudDesign => {}
            // The UI Screens tab on the screen, its first state unless it
            // is shown already.
            Item::UiScreen { screen } if screen == SHARED || screen == SENT => {
                self.dispatch(super::Action::Menus(super::menus::MenusAction::View(super::menus::View::Flow)));
                self.bring_tool_forward(ToolKind::UiScreens);
                return Ok(());
            }
            Item::UiScreen { screen } if screen == PARTS => {
                self.dispatch(super::Action::Menus(super::menus::MenusAction::View(super::menus::View::Design)));
                self.menus.kit = Some(super::menus::kit::Ask { tab: super::menus::kit::Tab::Parts, name: None });
                self.bring_tool_forward(ToolKind::UiScreens);
                return Ok(());
            }
            Item::UiScreen { screen } => {
                let shown = matches!(&self.ui_screens.pick, Some(super::Pick::Native { screen: s, .. }) if s == screen);
                if !shown {
                    let state = super::UiScreens::tree()
                        .into_iter()
                        .find(|(n, _)| *n == screen.as_str())
                        .and_then(|(_, s)| s.first().cloned())
                        .ok_or_else(|| format!("{screen} is not one of our screens"))?;
                    self.dispatch(super::Action::UiPick(super::Pick::Native { screen: screen.clone(), state }));
                }
                self.bring_tool_forward(ToolKind::UiScreens);
                return Ok(());
            }
            // The bitmap's page in the open map: its primary bench is
            // Pixels, with the draft brought in front.
            Item::Pixels { tag } => {
                let target = self.patch_package(None);
                self.open_page(&format!("tag:{tag}")).map_err(|why| {
                    format!("{why}: open the map that has {tag} to see it, or Save writes the draft to {target} as a patch")
                })?;
                return self.pixels_open(tag, None);
            }
            // The open map's Cinematics page, the cutscene shown with its
            // draft and why.
            Item::Cinematic { map, name } | Item::Authored { map, name } => {
                if self.loaded_map().or_else(|| self.session.map_name()) != Some(map.as_str()) {
                    return Err(format!("{map} is not open: open it to review {name}'s draft"));
                }
                self.open_page("cinematics")?;
                return self.cinematic_select(name).map_err(|e| e.message().to_owned());
            }
            // The shader tag's page, while the open map holds that tag
            // under the same name (a draft is keyed by the map's tag id).
            Item::Shader { key, name } => {
                let same = self.tags.tag(key.tag).is_some()
                    && super::tag_api::display_name(&self.tags, key.tag) == *name;
                if !same {
                    return Err(format!(
                        "{name} is not in the open map: open its map, then {name}'s Override (WGSL), pass {}",
                        key.pass
                    ));
                }
                self.dispatch(super::Action::OpenDoc(Doc::Tag(key.tag)));
                if !self.tabs.has(Doc::Tag(key.tag)) {
                    return Err(format!("{name} did not open: find it in Tags, then its Override (WGSL), pass {}", key.pass));
                }
                return Ok(());
            }
        }
        let page = page.ok_or_else(|| format!("{label}: no page opens it now"))?;
        self.open_page(page)
    }

    /// The Strings page on `group`: its map must be the one open and its
    /// package the write target, the listing the page shows.
    fn review_strings(&mut self, group: DraftGroup) -> Result<(), String> {
        let open = self.loaded_map().or_else(|| self.session.map_name());
        if open != Some(group.map.as_str()) {
            return Err(format!("{} is not open: the Strings page lists the open map's strings", group.map));
        }
        let target = self.patch_package(None);
        if target != group.package {
            return Err(format!("they write to {}, not the write target {target}", group.package));
        }
        self.open_page("strings")?;
        self.string_drafts.show = Some(group);
        Ok(())
    }

    /// Put `tool` in front: its document's tab when one is open, else the
    /// tool.
    pub(super) fn bring_tool_forward(&mut self, tool: ToolKind) {
        let own = match tool {
            ToolKind::Scenario => Some(Doc::Map),
            ToolKind::Playlists => Some(Doc::Playlists),
            ToolKind::UiScreens => Some(Doc::Ui),
            ToolKind::Hud => Some(Doc::Hud),
            ToolKind::Package => Some(Doc::Package),
            ToolKind::Tags | ToolKind::Scripts | ToolKind::Textures => None,
        };
        let tab = own.filter(|d| self.tabs().iter().any(|t| t.doc == *d));
        match tab {
            Some(doc) => self.focus_tab(doc),
            None => self.run(Action::SetTool(tool)),
        }
    }

    /// The rows of `action`'s list that the tool question does not cover,
    /// for the agent API's refusal; `discard` drops them instead.
    pub(crate) fn pending_beyond_tools(&mut self, action: &Action, discard: bool) -> Vec<String> {
        let Some(scope) = scope_of(self, action) else {
            return Vec::new();
        };
        let rows: Vec<PendingEdit> =
            self.pending_edits_for(action, scope).into_iter().filter(|e| !e.is_tool()).collect();
        if discard {
            for edit in &rows {
                self.discard_pending(edit);
            }
            return Vec::new();
        }
        rows.iter().map(|e| e.label(self)).collect()
    }
}

#[cfg(test)]
#[path = "pending_edits_tests.rs"]
mod tests;
