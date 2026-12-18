//! The Games page's content library (docs/apps/studio/home.md, "Games"):
//! everything ick can open, as cards in three sections. No UI here:
//! `ui::games_page` draws it and `content.list` (`api::content`) reads it.
//!
//! | Section | Holds | Decided by |
//! |---|---|---|
//! | [`Section::Mine`] | the edit target and the other local content packages, map packages ick made, the open game type script's file | `[package] tool = "studio"` |
//! | [`Section::Official`] | the disc folder's sources and maps (`h2 import`'s scan), Halo 1 maps converted from them | a source of the scan; a package with a Halo 1 `[origin]` |
//! | [`Section::Downloaded`] | map packages ick did not make (Live mod packs, imported mods), and the open source's maps when it is outside the disc folder | a package without `tool`; a source path outside the folder |
//!
//! "Mine" and "Downloaded" list the newest first, by the manifest's
//! modification time; "Official" keeps the scan's order.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use cmd_import::{Game, Kind, Source};
use editor_core::map_groups::MapGroup;
use editor_core::packages::PackageEntry;
use serde_json::{Value, json};

use super::content_sources::{opens, source_id};
use super::map_cards::{Card, Kind as CardKind};
use super::map_pack::Picture;
use super::{Action, App, ToolKind};

/// One of the library's three tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    Mine,
    /// The disc folder: the page's first tab, as Home opens it.
    #[default]
    Official,
    Downloaded,
}

impl Section {
    /// In the tabs' order.
    pub const ALL: [Section; 3] = [Section::Mine, Section::Official, Section::Downloaded];

    /// The agent API's spelling (`content.list`'s `section`).
    pub fn id(self) -> &'static str {
        match self {
            Section::Mine => "my",
            Section::Official => "official",
            Section::Downloaded => "downloaded",
        }
    }

    /// The tab's name.
    pub fn label(self) -> &'static str {
        match self {
            Section::Mine => "My",
            Section::Official => "Official",
            Section::Downloaded => "Downloaded",
        }
    }

    pub fn parse(s: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|x| x.id().eq_ignore_ascii_case(s))
    }
}

/// Where a card's picture comes from, resolved when drawn ([`picture`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pic {
    None,
    /// A package's `[package] image`, by package directory.
    Package(String),
    /// The open Halo 2 source's card for a map stem.
    Halo2(String),
    /// The open Halo 1 source's card for a map stem.
    Halo1(String),
    /// An installed Map Pack map's record picture.
    Pack(String),
    /// The disc folder's picture reader's (`App::level_picture`), by source
    /// path and map stem.
    Level(PathBuf, String),
}

/// Where opening an item takes Home.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// The editor, on the item's actions' map.
    Editor,
    /// The Game Types workspace.
    GameTypes,
    /// The Content Packages workspace.
    Packages,
}

/// One card.
pub struct Item {
    pub section: Section,
    /// The item's name in the agent API.
    pub id: String,
    /// The card's widget id (what a probe or test clicks).
    pub widget: String,
    /// The game's name for the map, or the package's.
    pub title: String,
    /// `Map`, `Package`, `Content package`, `Game type script` or
    /// `Converted Halo 1 map`.
    pub kind: &'static str,
    /// The game it is for, when it has one (a content package has none).
    pub game: Option<Game>,
    /// `Multiplayer`, `Campaign` or empty when not known.
    pub mode: &'static str,
    /// The chip: where it is from (`Halo 2 disc`, `ick`, `Mod package`).
    pub source: String,
    /// The small line: the file and what it is.
    pub detail: String,
    pub description: Option<String>,
    pub pic: Pic,
    /// Seconds since the Unix epoch of its last change, when known.
    pub modified: Option<u64>,
    /// Why it cannot be opened, when it cannot.
    pub off: Option<&'static str>,
    /// What opening it runs, before Home leaves for `go`.
    pub actions: Vec<Action>,
    pub go: Go,
}

impl Item {
    /// The game's name, or empty.
    pub fn game_label(&self) -> &'static str {
        self.game.map_or("", Game::label)
    }

    /// The words a search matches: every word typed must be in these.
    pub fn haystack(&self) -> String {
        format!(
            "{} {} {} {} {} {}",
            self.title,
            self.kind,
            self.game_label(),
            self.mode,
            self.source,
            self.detail
        )
        .to_lowercase()
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "section": self.section.id(),
            "title": self.title,
            "kind": self.kind,
            "game": self.game_label(),
            "mode": self.mode,
            "source": self.source,
            "detail": self.detail,
            "description": self.description,
            "picture": self.pic != Pic::None,
            "modified": self.modified,
            "opens": self.off.is_none(),
            "why_not": self.off,
        })
    }
}

/// Whether every word of `filter` (lower case) is in the item.
pub fn matches(item: &Item, filter: &str) -> bool {
    let hay = item.haystack();
    filter.split_whitespace().all(|w| hay.contains(w))
}

/// The section's cards.
pub fn items(app: &App, section: Section) -> Vec<Item> {
    match section {
        Section::Mine => mine(app),
        Section::Official => official(app),
        Section::Downloaded => downloaded(app),
    }
}

/// The picture a card shows, when it has one and it has been read.
pub fn picture(app: &App, pic: &Pic) -> Option<Arc<Picture>> {
    match pic {
        Pic::None => None,
        Pic::Package(dir) => app.package_picture(dir).cloned(),
        Pic::Halo2(stem) => app.halo2_card(stem)?.picture.clone(),
        Pic::Halo1(stem) => app
            .halo1_map_entries()
            .into_iter()
            .find(|e| e.stem.eq_ignore_ascii_case(stem))?
            .card?
            .picture
            .clone(),
        Pic::Pack(map) => app.pack_map_named(map)?.picture.clone(),
        Pic::Level(path, stem) => app.level_picture(path, stem).cloned(),
    }
}

fn secs(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn newest_first(items: &mut [Item]) {
    items.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
}

fn mode_of(kind: CardKind) -> &'static str {
    match kind {
        CardKind::Campaign => "Campaign",
        CardKind::Multiplayer => "Multiplayer",
        CardKind::Package => "",
    }
}

// ---- My content ----------------------------------------------------------

fn mine(app: &App) -> Vec<Item> {
    let mut out = Vec::new();
    for e in app.packages().iter().filter(|e| e.halo1.is_none() && e.studio_made) {
        out.push(package_item(Section::Mine, e, "ick".into()));
    }
    if let Some(path) = app.rules.path.as_ref() {
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        out.push(Item {
            section: Section::Mine,
            id: format!("script:{}", path.display()),
            widget: "home-script-open".into(),
            title: name,
            kind: "Game type script",
            game: Some(Game::Halo2),
            mode: "",
            source: "ick".into(),
            detail: format!("{} \u{b7} open in Game Types", path.display()),
            description: None,
            pic: Pic::None,
            modified: secs(path),
            off: None,
            actions: Vec::new(),
            go: Go::GameTypes,
        });
    }
    // The edit target leads; the other content packages follow the newest
    // first with the rest.
    let target = app.edit_target();
    let mut first = Vec::new();
    for (id, name) in app.local_packages() {
        let is_target = target.as_deref() == Some(id.as_str());
        let item = Item {
            section: Section::Mine,
            id: format!("content-package:{id}"),
            widget: format!("home-content-package-{id}"),
            title: name,
            kind: "Content package",
            game: None,
            mode: "",
            source: if is_target { "Edit target".into() } else { "ick".into() },
            detail: if is_target { format!("{id} \u{b7} your edits go here") } else { id.clone() },
            description: None,
            pic: Pic::None,
            modified: None,
            off: None,
            actions: Vec::new(),
            go: Go::Packages,
        };
        if is_target {
            first.push(item)
        } else {
            out.push(item)
        }
    }
    newest_first(&mut out);
    first.extend(out);
    first
}

fn package_item(section: Section, e: &PackageEntry, source: String) -> Item {
    let key = e.key();
    let (kind, what) = if e.halo1.is_some() {
        ("Converted Halo 1 map", "converted from Halo 1")
    } else if e.derived {
        ("Package", "new map")
    } else {
        ("Package", "edit of a disc map")
    };
    let detail = match e.author.as_deref().filter(|a| !a.is_empty()) {
        Some(author) => format!("{}.map \u{b7} {what} \u{b7} by {author}", e.map),
        None => format!("{}.map \u{b7} {what}", e.map),
    };
    Item {
        section,
        id: format!("package:{key}"),
        widget: format!("home-level:package:{key}"),
        title: e.label(),
        kind,
        game: Some(if e.halo1.is_some() { Game::Halo1 } else { Game::Halo2 }),
        mode: if e.halo1.is_some() { "Multiplayer" } else { "" },
        source,
        detail,
        description: e.description.clone().filter(|d| !d.is_empty()),
        pic: if e.image.is_some() { Pic::Package(e.dir.clone()) } else { Pic::None },
        modified: (e.modified > 0).then_some(e.modified),
        off: None,
        actions: vec![Action::OpenPackageEntry(key)],
        go: Go::Editor,
    }
}

// ---- Official content ----------------------------------------------------

/// A source kind's short name, for a card's chip.
pub fn short(kind: Kind) -> &'static str {
    match kind {
        Kind::Halo2Xbox => "Halo 2 disc",
        Kind::MapPack => "Map Pack",
        Kind::Halo2XboxDlc => "Halo 2 DLC",
        Kind::Halo2Vista => "Halo 2 Vista",
        Kind::Halo1Xbox => "Halo 1 disc",
        Kind::Halo1Ce => "Custom Edition",
        Kind::Halo1Pc => "Halo PC",
        Kind::Halo3Xbox => "Halo 3 disc",
        Kind::Halo3XboxDlc => "Halo 3 DLC",
    }
}

impl App {
    /// Games and Home distinguish copies by folder or disc image. Include
    /// the relative path when even the last component is the same.
    pub(crate) fn source_display_name(&self, source: &Source) -> String {
        let name = short(source.kind);
        let Some(found) = self.content() else { return name.to_owned() };
        let others = found.scan.sources.iter().filter(|s| short(s.kind) == name && s.path != source.path);
        if others.clone().next().is_none() {
            return name.to_owned();
        }
        let leaf = source.path.file_name();
        let path = match leaf {
            Some(file) if !others.into_iter().any(|s| s.path.file_name() == leaf) => Path::new(file),
            _ => source.path.strip_prefix(&found.folder).unwrap_or(&source.path),
        };
        let file = path.to_string_lossy().split_whitespace().collect::<Vec<_>>().join(" ");
        format!("{name} ({file})")
    }
}

/// What the open source's lists say of `map` of source `s`: the game's name
/// for it and its card. A source that is not the open one has neither, and
/// its maps keep their file names.
fn named<'a>(app: &'a App, s: &Source, map: &str) -> (Option<String>, Option<&'a Card>) {
    match s.kind {
        Kind::Halo2Xbox | Kind::Halo2XboxDlc if app.source().is_some_and(|o| o.path() == s.path) => {
            let card = app.halo2_card(map);
            (card.map(|c| c.name.clone()), card)
        }
        Kind::Halo1Xbox | Kind::Halo1Ce if app.halo1_source().is_some_and(|o| o.path() == s.path) => {
            let card = app
                .halo1_map_entries()
                .into_iter()
                .find(|e| e.stem.eq_ignore_ascii_case(map))
                .and_then(|e| e.card);
            (card.map(|c| c.name.clone()), card)
        }
        Kind::MapPack => (app.pack_map_named(map).map(|m| m.name.clone()), None),
        _ => (None, None),
    }
}

/// What the finders (`level_sources`) read of level `map` of `s`: its mode.
fn level_mode(app: &App, s: &Source, map: &str) -> Option<&'static str> {
    let found = app.content()?.levels.iter().find(|l| l.path == s.path)?;
    match found.levels.iter().find(|l| l.stem.eq_ignore_ascii_case(map))?.mode {
        level_sources::Mode::Campaign => Some("Campaign"),
        level_sources::Mode::Multiplayer => Some("Multiplayer"),
        level_sources::Mode::Shared => None,
    }
}

/// The cards of one source of the disc folder; `at` is its place in the scan
/// (the card's widget id, `content-{at}-{map}`).
pub fn source_items(app: &App, s: &Source, at: usize) -> Vec<Item> {
    let off = opens(s.kind).err();
    s.maps
        .iter()
        .map(|map| {
            let (name, card) = named(app, s, map);
            // The open source's card says it; else the finders' own read of the level.
            let mode = match (s.kind, card) {
                (_, Some(c)) => mode_of(c.kind),
                _ => level_mode(app, s, map).unwrap_or(match s.kind {
                    Kind::MapPack | Kind::Halo2XboxDlc => "Multiplayer",
                    _ => "",
                }),
            };
            Item {
                section: Section::Official,
                id: format!("{}#{map}", source_id(s)),
                widget: format!("content-{at}-{map}"),
                title: name.unwrap_or_else(|| map.clone()),
                kind: "Map",
                game: Some(s.kind.game()),
                mode,
                source: short(s.kind).into(),
                detail: format!("{map}.map"),
                description: card.map(|c| c.description.clone()).filter(|d| !d.is_empty()),
                pic: Pic::Level(s.path.clone(), map.clone()),
                modified: None,
                off,
                actions: vec![Action::OpenContent { kind: s.kind, path: s.path.clone(), map: map.clone() }],
                go: Go::Editor,
            }
        })
        .collect()
}

fn official(app: &App) -> Vec<Item> {
    let mut out = Vec::new();
    if let Some(found) = app.content() {
        for (at, s) in found.scan.sources.iter().enumerate() {
            out.extend(source_items(app, s, at));
        }
    }
    out.extend(converted(app));
    out
}

/// The Halo 1 maps converted from the user's discs (the install's product).
pub fn converted(app: &App) -> Vec<Item> {
    app.packages()
        .iter()
        .filter(|e| e.halo1.is_some())
        .map(|e| package_item(Section::Official, e, "Converted".into()))
        .collect()
}

// ---- Downloaded content --------------------------------------------------

fn downloaded(app: &App) -> Vec<Item> {
    let mut out = Vec::new();
    for e in app.packages().iter().filter(|e| e.halo1.is_none() && !e.studio_made) {
        out.push(package_item(Section::Downloaded, e, "Mod package".into()));
    }
    let folder = app.content_folder();
    let outside = |path: &Path| !folder.as_deref().is_some_and(|f| path.starts_with(f));
    if app.source().is_some_and(|s| outside(s.path())) {
        for e in app.halo2_map_entries().into_iter().filter(|e| e.group != MapGroup::SharedAndMenu) {
            let action = if app.loaded_map() == Some(e.stem) && app.opened_package().is_none() {
                Action::SetTool(ToolKind::Scenario)
            } else {
                Action::SelectMap(e.stem.to_owned())
            };
            out.push(file_item(e.stem, e.label, e.group, Game::Halo2, Pic::Halo2(e.stem.to_owned()), action, "h2"));
        }
    }
    if app.halo1_source().is_some_and(|s| outside(s.path())) {
        for e in app.halo1_map_entries() {
            let action = if app.loaded_halo1() == Some(e.stem) {
                Action::SetTool(ToolKind::Scenario)
            } else {
                Action::SelectHalo1Map(e.stem.to_owned())
            };
            out.push(file_item(e.stem, e.label, e.group, Game::Halo1, Pic::Halo1(e.stem.to_owned()), action, "h1"));
        }
    }
    newest_first(&mut out);
    out
}

/// A map of a source opened from outside the disc folder (a loose `.map`, an
/// image or a folder of maps).
fn file_item(stem: &str, label: &str, group: MapGroup, game: Game, pic: Pic, action: Action, tag: &str) -> Item {
    Item {
        section: Section::Downloaded,
        id: format!("file:{tag}:{stem}"),
        widget: format!("home-level:{tag}:{stem}"),
        title: label.to_owned(),
        kind: "Map",
        game: Some(game),
        mode: match group {
            MapGroup::Multiplayer => "Multiplayer",
            MapGroup::Campaign => "Campaign",
            _ => "",
        },
        source: "Opened file".into(),
        detail: format!("{stem}.map \u{b7} {}", group.label()),
        description: None,
        pic,
        modified: None,
        off: None,
        actions: vec![action],
        go: Go::Editor,
    }
}

// ---- The agent API -------------------------------------------------------

/// `content.list`: the sections' counts and the cards of `section` (every
/// section's when none), those matching `query`.
pub fn list_json(app: &App, section: Option<Section>, query: &str) -> Value {
    let filter = query.to_lowercase();
    let mut counts = Vec::new();
    let mut cards = Vec::new();
    for s in Section::ALL {
        let all: Vec<Item> = items(app, s).into_iter().filter(|i| matches(i, &filter)).collect();
        counts.push(json!({"section": s.id(), "label": s.label(), "count": all.len()}));
        if section.is_none_or(|want| want == s) {
            cards.extend(all.iter().map(Item::json));
        }
    }
    json!({"sections": counts, "items": cards})
}
