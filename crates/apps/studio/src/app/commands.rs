//! The command layer's additions to [`Action`]: the edits the inspector,
//! the playlist table and the agent API share, and [`App::perform`], which
//! runs an action for a caller that wants its outcome (the agent API)
//! rather than a log line and a prompt (the window).
//!
//! The window turns clicks into actions and [`App::dispatch`]es them; the
//! API ([`crate::api`]) turns JSON calls into the same actions and
//! [`App::perform`]s them. Both reach [`App::run`], so nothing the window
//! edits is out of the API's reach.
use hopper_edit::map_variants::{self, MapVariantChoice, level_name};
use hopper_edit::model::{self, EditHopper, MAX_WEIGHT};
use hopper_edit::players::Players;
use hopper_edit::presets::{self, PRESETS};
use live_proto::hopper::defaults;
use live_proto::hopper::{MAX_DESCRIPTION, MAX_RECORDS, MAX_TITLE};
use scenario_edit::layout::{self, Role};
use scenario_edit::{BlockKind, Command, Value};

mod bar;
pub(crate) use bar::{BarEntry, BarTarget, CommandSources, command_rows, open_tag, prefixed};
pub(crate) mod catalogue;
pub(crate) mod menu_bar;
pub(crate) mod panels;
mod quick_open;
pub(crate) use quick_open::QuickTags;

use super::assets::{self, Query, Root};
use super::editing::refusal_text;
use super::{Action, App, NavAction, Selection, Surface, ToolKind};

/// Commands that the menus and the palette can dispatch directly. Each is
/// a row of the command catalogue ([`catalogue::command`]), which gives
/// its label, key and place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuCommand {
    Save,
    SavePlaylist,
    Undo,
    Redo,
    Check,
    Duplicate,
    Delete,
    SnapToGround,
    AllowGrowth,
    AllowUnverifiedGeometry,
    FrameAll,
    FocusSelected,
    Overlay,
    Quit,
}

pub(crate) struct MenuItem {
    pub label: &'static str,
    pub shortcut: String,
    pub action: Option<Action>,
    /// What the command would do now, when that depends on the front edit
    /// (Undo and Redo name their owner).
    pub detail: Option<String>,
    /// Why there is no action now, in the editor's words.
    pub off: Option<&'static str>,
}

impl MenuItem {
    /// The menu's words: Undo and Redo name the editor they act on ("Undo
    /// in ascension") while they can run, the plain label otherwise.
    pub fn title(&self) -> String {
        match (&self.detail, &self.action) {
            (Some(detail), Some(_)) => detail.clone(),
            _ => self.label.to_owned(),
        }
    }
}

impl MenuCommand {
    const ALL: [Self; 14] = [
        Self::Save,
        Self::SavePlaylist,
        Self::Undo,
        Self::Redo,
        Self::Check,
        Self::Duplicate,
        Self::Delete,
        Self::SnapToGround,
        Self::AllowGrowth,
        Self::AllowUnverifiedGeometry,
        Self::FrameAll,
        Self::FocusSelected,
        Self::Overlay,
        Self::Quit,
    ];

    pub fn item(self, app: &App) -> MenuItem {
        let playlists = app.tool == ToolKind::Playlists;
        let open = app.session.is_open();
        let selected = app.session.selected().is_some();
        const SCENARIO: &str = "Open a scenario first";
        const PLAYLISTS: &str = "Switch to Playlists";
        // The keys' own check (`ui.rs` `clip_command`): World in front,
        // its viewport or Outliner holding the keys, a placement selected.
        let selection = app.placement_edit_refusal(true);
        // The action, or why there is none.
        let (action, off) = match self {
            Self::Save => {
                let def = catalogue::command(self);
                // The page in front's own save (`App::save_action`), never
                // a document hidden behind the page.
                let saves = app.save_action();
                return MenuItem {
                    label: def.label,
                    shortcut: def.shortcut(),
                    off: saves.as_ref().err().copied(),
                    action: saves.ok(),
                    detail: None,
                };
            }
            Self::SavePlaylist => (
                Action::SaveHopper,
                if !playlists {
                    Some(PLAYLISTS)
                } else if app.hoppers.path().is_none() {
                    Some(super::shell::NO_PLAYLIST_FILE)
                } else {
                    None
                },
            ),
            Self::Undo => (Action::Undo, (!app.can_undo()).then_some("Nothing to undo")),
            Self::Redo => (Action::Redo, (!app.can_redo()).then_some("Nothing to redo")),
            Self::Check => (Action::RefreshProblems(None), None),
            Self::Duplicate => (Action::Duplicate, selection),
            Self::Delete => (Action::Delete, selection),
            Self::SnapToGround => (
                Action::SnapToGround { align: None },
                selection.or((!selected).then_some("Select a placement first")),
            ),
            Self::AllowGrowth => (Action::SetAllowGrowth(!app.session.allow_growth()), (!open).then_some(SCENARIO)),
            Self::AllowUnverifiedGeometry => (
                Action::SetAllowUnverifiedGeometry(!app.modeling.allow_unverified),
                (!open).then_some(SCENARIO),
            ),
            Self::FrameAll => (Action::FrameAll, (!open).then_some(SCENARIO)),
            Self::FocusSelected => (Action::FocusSelected, (!selected).then_some("Select a placement first")),
            Self::Overlay => (
                Action::SetOverlay(!app.overlay_shown()),
                (!app.compare().is_some_and(|c| c.view.is_ok())).then_some("Open a Halo 1 level to compare first"),
            ),
            Self::Quit => (Action::Quit, None),
        };
        let def = catalogue::command(self);
        MenuItem {
            label: def.label,
            // The key is the one table's (`app::shortcuts`), through the
            // catalogue's row.
            shortcut: def.shortcut(),
            action: off.is_none().then_some(action),
            detail: match self {
                Self::Undo => Some(app.edit_menu_text(true)),
                Self::Redo => Some(app.edit_menu_text(false)),
                _ => None,
            },
            off,
        }
    }
}

pub(crate) const PALETTE_LIMIT: usize = 20;

/// How many rows of one root the palette reads. Only [`PALETTE_LIMIT`]
/// are offered; the kind's count under the list is the root's own
/// untruncated total.
const PALETTE_SCAN: usize = 2000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Map,
    Tag,
    Package,
    Item,
    Voice,
    Placement,
    Command,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Map,
        Self::Tag,
        Self::Package,
        Self::Item,
        Self::Voice,
        Self::Placement,
        Self::Command,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Tag => "tag",
            Self::Package => "package",
            Self::Item => "item",
            Self::Voice => "voice",
            Self::Placement => "placement",
            Self::Command => "command",
        }
    }

    #[cfg(test)]
    pub fn title(self) -> &'static str {
        match self {
            Self::Map => "Maps",
            Self::Tag => "Tags",
            Self::Package => "Packages",
            Self::Item => "Items",
            Self::Voice => "Voices",
            Self::Placement => "Placements",
            Self::Command => "Commands",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Entry {
    pub kind: Kind,
    pub label: String,
    pub detail: String,
    pub action: Action,
}

#[derive(Clone, Default)]
pub(crate) struct Palette {
    pub entries: Vec<Entry>,
    totals: [usize; Kind::ALL.len()],
}

impl Palette {
    pub fn total(&self, kind: Kind) -> usize {
        self.totals[kind as usize]
    }

    fn add(
        &mut self,
        kind: Kind,
        label: impl Into<String>,
        detail: impl Into<String>,
        action: Action,
    ) {
        let count = &mut self.totals[kind as usize];
        *count += 1;
        if *count <= PALETTE_LIMIT {
            self.entries.push(Entry {
                kind,
                label: label.into(),
                detail: detail.into(),
                action,
            });
        }
    }

    /// A kind's untruncated total, as the root that answers it counted.
    fn count(&mut self, kind: Kind, total: usize) {
        self.totals[kind as usize] = total;
    }

    /// One row of a root `asset.list` already filtered by the query,
    /// under the kind's cap.
    fn push_row(&mut self, cap: usize, kind: Kind, label: String, detail: String, action: Action) {
        if cap == usize::MAX || self.entries.iter().filter(|e| e.kind == kind).count() < cap {
            self.entries.push(Entry {
                kind,
                label,
                detail,
                action,
            });
        }
    }
}

fn words_match(query: &str, label: &str, detail: &str) -> bool {
    let haystack = format!("{label} {detail}").to_ascii_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_ascii_lowercase()))
}

/// Matches the outliner row's block, placement label or explicit index.
pub(crate) fn placement_matches(query: &str, block: &str, label: &str, index: usize) -> bool {
    words_match(query, label, &format!("{block} #{index}"))
}

/// The command pane searches mounted tags and the extracted tree, packages, items
/// and voices. The popup keeps the extracted keys and package set while
/// open so typing another letter only re-ranks its tag candidates.
pub(crate) fn palette_assets(app: &App, query: &str) -> Palette {
    let set = assets::read_set(&app.data_root());
    let tags = QuickTags::read(&app.tags_root(), &set);
    palette_assets_in(app, query, &set, &tags)
}

pub(crate) fn palette_assets_in(
    app: &App,
    query: &str,
    set: &::workspace::GameSet,
    tags: &QuickTags,
) -> Palette {
    let mut out = Palette::default();
    tags.search(app, query, &mut out);
    other_assets(app, query, set, PALETTE_SCAN, PALETTE_LIMIT, &mut out);
    out
}

fn other_assets(
    app: &App,
    query: &str,
    set: &::workspace::GameSet,
    scan: usize,
    cap: usize,
    out: &mut Palette,
) {
    let q = |root: Root, package: Option<String>| Query {
        root,
        package,
        kind: None,
        map: None,
        text: query.to_owned(),
        limit: scan,
    };
    fn rows(v: &serde_json::Value) -> &[serde_json::Value] {
        v["rows"].as_array().map(Vec::as_slice).unwrap_or(&[])
    }
    // The set's packages.
    if let Ok(v) = assets::list(&app.tags_root(), set, &q(Root::Packages, None)) {
        out.count(Kind::Package, v["total"].as_u64().unwrap_or(0) as usize);
        for row in rows(&v) {
            let Some(asset) = row["asset"].as_str() else {
                continue;
            };
            let detail = format!(
                "{} · {}",
                row["id"].as_str().unwrap_or(""),
                row["origin"].as_str().unwrap_or(""),
            );
            out.push_row(
                cap,
                Kind::Package,
                row["name"].as_str().unwrap_or(asset).to_owned(),
                detail,
                Action::OpenAsset {
                    asset: asset.to_owned(),
                    map: None,
                },
            );
        }
    }
    // The items of each package that is on. Every package is searched
    // even past the cap, so the kind's count stays the set's.
    let mut items = 0usize;
    for listed in set.listed.iter().filter(|l| l.on) {
        let Ok(v) = assets::list(
            &app.tags_root(),
            set,
            &q(Root::Packages, Some(listed.id.clone())),
        ) else {
            continue;
        };
        items += v["total"].as_u64().unwrap_or(0) as usize;
        for row in rows(&v) {
            let Some(asset) = row["asset"].as_str() else {
                continue;
            };
            let detail = format!(
                "{} · {}",
                row["package"].as_str().unwrap_or(&listed.id),
                row["kind"].as_str().unwrap_or(""),
            );
            out.push_row(
                cap,
                Kind::Item,
                row["name"].as_str().unwrap_or(asset).to_owned(),
                detail,
                Action::OpenAsset {
                    asset: asset.to_owned(),
                    map: None,
                },
            );
        }
    }
    out.count(Kind::Item, items);
    // The voices, each opening its document.
    let v = app.voice_asset_list(query, scan);
    out.count(Kind::Voice, v["total"].as_u64().unwrap_or(0) as usize);
    for row in rows(&v) {
        let Some(asset) = row["asset"].as_str() else {
            continue;
        };
        out.push_row(
            cap,
            Kind::Voice,
            row["name"].as_str().unwrap_or(asset).to_owned(),
            format!("voice · {}", row["label"].as_str().unwrap_or("")),
            Action::OpenAsset {
                asset: asset.to_owned(),
                map: None,
            },
        );
    }
}

/// The levels available to open, with the action for each source: one per
/// game and file stem, from the best source (the open one first), the
/// others named in its detail as "also on: ...". A package is its own
/// content and never folds into a disc map.
pub(crate) fn levels(app: &App, mut map: impl FnMut(String, &str, String, Action)) {
    use crate::app::level_catalog::{judge, rank_of, Verdict};
    struct Row {
        game: &'static str,
        stem: String,
        id: String,
        label: String,
        detail: String,
        source: &'static str,
        action: Action,
        rank: u8,
    }
    let mut rows: Vec<Row> = Vec::new();
    for entry in app.halo2_map_entries() {
        let open = app.loaded_map() == Some(entry.stem) && app.opened_package().is_none();
        rows.push(Row {
            game: "halo2",
            stem: entry.stem.to_ascii_lowercase(),
            id: format!("level:h2:{}", entry.stem),
            label: entry.label.to_owned(),
            detail: format!("{}.map · {}", entry.stem, entry.group.label()),
            source: "Opened",
            action: if open { Action::SetTool(ToolKind::Scenario) } else { Action::SelectMap(entry.stem.to_owned()) },
            rank: if open { 0 } else { rank_of(false, true, false) },
        });
    }
    for entry in app.map_pack_entries() {
        let open = app.opened_pack_map() == Some(entry.map.as_str());
        rows.push(Row {
            game: "halo2",
            stem: entry.map.to_ascii_lowercase(),
            id: format!("level:pack:{}", entry.map),
            label: entry.name.clone(),
            detail: format!("{}.map · Map Pack", entry.map),
            source: "Map pack",
            action: if open { Action::SetTool(ToolKind::Scenario) } else { Action::OpenMapPack(entry.map.clone()) },
            // Installed copies come before the disc's.
            rank: if open { 0 } else { rank_of(true, false, false) },
        });
    }
    for entry in app.halo1_map_entries() {
        let open = app.loaded_halo1() == Some(entry.stem);
        rows.push(Row {
            game: "halo1",
            stem: entry.stem.to_ascii_lowercase(),
            id: format!("level:h1:{}", entry.stem),
            label: entry.label.to_owned(),
            detail: format!("{}.map · Halo 1", entry.stem),
            source: "Opened",
            action: if open { Action::SetTool(ToolKind::Scenario) } else { Action::SelectHalo1Map(entry.stem.to_owned()) },
            rank: if open { 0 } else { rank_of(false, true, false) },
        });
    }
    let items: Vec<_> = rows.iter().map(|r| ((r.game, r.stem.clone()), r.rank)).collect();
    let verdicts = judge(&items);
    let mut shown: Vec<Option<(String, String, String, Action)>> = Vec::new();
    for (i, v) in verdicts.iter().enumerate() {
        shown.push(match v {
            Verdict::Drop => None,
            Verdict::Keep(others) => {
                let r = &rows[i];
                let mut also: Vec<&str> = Vec::new();
                for &j in others {
                    if rows[j].source != r.source && !also.contains(&rows[j].source) {
                        also.push(rows[j].source);
                    }
                }
                let detail = if also.is_empty() { r.detail.clone() } else { format!("{} · also on: {}", r.detail, also.join(", ")) };
                Some((r.id.clone(), r.label.clone(), detail, r.action.clone()))
            }
        });
    }
    for (id, label, detail, action) in shown.into_iter().flatten() {
        map(id, &label, detail, action);
    }
    for entry in app.packages() {
        let key = entry.key();
        let action = if app.opened_package() == Some(key.as_str()) {
            Action::SetTool(ToolKind::Scenario)
        } else {
            Action::OpenPackageEntry(key)
        };
        map(
            format!("level:package:{}", entry.key()),
            &entry.label(),
            format!("{}.map · Package {}", entry.map, entry.dir),
            action,
        );
    }
}

fn object_text(
    scenario: &scenario_edit::Scenario,
    kind: BlockKind,
    index: usize,
) -> (String, String) {
    let label = crate::app::tag_api::placement_label(scenario, kind, index);
    let palette_name = scenario
        .object_tag(kind, index)
        .and_then(|reference| scenario.tag_name(reference.id));
    let detail = match palette_name {
        Some(name) => format!("{} · {name}", scenario.block(kind).def.label),
        None => scenario.block(kind).def.label.to_owned(),
    };
    (label, detail)
}

/// The palette's visible entries and untruncated counts, in display
/// order: the maps to open, then the asset rows ([`palette_assets`]),
/// the placements of the open map and the commands.
pub(crate) fn palette(app: &App, query: &str) -> Palette {
    let assets = palette_assets(app, query);
    palette_with(app, query, &assets)
}

/// [`palette`] over asset rows already read: the window keeps
/// [`palette_assets`]'s answer for the query it shows and calls this
/// every frame.
pub(crate) fn palette_with(app: &App, query: &str, assets: &Palette) -> Palette {
    let mut results = Palette::default();
    levels(app, |_, label, detail, action| {
        if words_match(query, label, &detail) {
            results.add(Kind::Map, label, detail, action);
        }
    });
    // The asset rows arrive already filtered by the query, so they are
    // listed as they were read.
    for kind in [Kind::Tag, Kind::Package, Kind::Item, Kind::Voice] {
        results.count(kind, assets.total(kind));
    }
    results.entries.extend(assets.entries.iter().cloned());

    if let Some(scenario) = app.session.scenario() {
        for block in &scenario.blocks {
            let kind = block.def.kind;
            for index in 0..block.len() {
                let (label, detail) = object_text(scenario, kind, index);
                if placement_matches(query, &detail, &label, index) {
                    results.add(
                        Kind::Placement,
                        label,
                        detail,
                        Action::GoTo(Selection::Placement(kind, index)),
                    );
                }
            }
        }
    }

    // The editors and windows the View menu opens, so every one is found
    // by name (docs/apps/studio/studio-flow.md, "One way in").
    for (surface, name) in Surface::EDITORS {
        // Playlists are a Live admin's: no row for anyone else.
        if surface == Surface::Playlists && !app.live_account.is_admin() {
            continue;
        }
        let label = format!("Open editor: {name}");
        // The scenario's editor is still found by "map".
        let detail = if surface == Surface::Scene { OPEN_SCENE_DETAIL } else { OPEN_DETAIL };
        if words_match(query, &label, detail) {
            results.add(Kind::Command, label, detail, Action::Show(surface));
        }
    }
    for command in MenuCommand::ALL {
        let item = command.item(app);
        if let Some(action) = item.action
            && words_match(query, item.label, &item.shortcut)
        {
            results.add(Kind::Command, item.label, item.shortcut, action);
        }
    }
    results
}

/// The detail line of the palette's editor entries.
const OPEN_DETAIL: &str = "Open an editor";

/// [`OPEN_DETAIL`] for the scenario's editor: the map's placements.
const OPEN_SCENE_DETAIL: &str = "Open an editor: the map's placements";

/// One playlist edit, applied to the working copy as one undo step. The
/// playlist table's row buttons and weight drags, and `playlist.*` calls,
/// are these.
#[derive(Clone, Debug, PartialEq)]
pub enum PlaylistEdit {
    Title {
        playlist: usize,
        text: String,
    },
    Description {
        playlist: usize,
        text: String,
    },
    /// An entry's weight, 1..=[`MAX_WEIGHT`].
    Weight {
        playlist: usize,
        entry: usize,
        weight: u32,
    },
    /// Move an entry to a new position.
    Move {
        playlist: usize,
        entry: usize,
        to: usize,
    },
    Duplicate {
        playlist: usize,
        entry: usize,
    },
    Remove {
        playlist: usize,
        entry: usize,
    },
    /// The Forge map variant an entry plays its map as
    /// (`app/playlist_variants.rs`); `None` for the map plain.
    MapVariant {
        playlist: usize,
        entry: usize,
        variant: Option<MapVariantChoice>,
    },
    /// Add an entry: the last one's game type, on `map` when it is given
    /// (a map id), else on the last one's too.
    Add {
        playlist: usize,
        map: Option<u32>,
    },
    /// The level an entry is played on, by map id. Another level drops the
    /// entry's map variant.
    Map {
        playlist: usize,
        entry: usize,
        map: u32,
    },
    /// How many play it ([`hopper_edit::players`]).
    Players {
        playlist: usize,
        players: Players,
    },
    /// Fill the playlist from a preset ([`App::playlist_preset`]).
    Preset {
        playlist: usize,
        /// The preset, and what of it could not be used, for the receipt.
        from: String,
        filled: Box<EditHopper>,
    },
    /// Make the playlist one of a template's kind
    /// ([`live_proto::hopper::defaults::templates`], by default playlist
    /// id): an unused slot becomes a playlist with one entry; a playlist
    /// keeps its text and entries.
    Kind {
        playlist: usize,
        template: u32,
    },
    /// Make the playlist an unused slot.
    Clear {
        playlist: usize,
    },
    /// Take back a Clear before the file is saved: the playlist as it was.
    Restore {
        playlist: usize,
    },
}

impl PlaylistEdit {
    pub fn playlist(&self) -> usize {
        match self {
            PlaylistEdit::Title { playlist, .. }
            | PlaylistEdit::Description { playlist, .. }
            | PlaylistEdit::Weight { playlist, .. }
            | PlaylistEdit::Move { playlist, .. }
            | PlaylistEdit::Duplicate { playlist, .. }
            | PlaylistEdit::Remove { playlist, .. }
            | PlaylistEdit::MapVariant { playlist, .. }
            | PlaylistEdit::Add { playlist, .. }
            | PlaylistEdit::Map { playlist, .. }
            | PlaylistEdit::Players { playlist, .. }
            | PlaylistEdit::Preset { playlist, .. }
            | PlaylistEdit::Kind { playlist, .. }
            | PlaylistEdit::Clear { playlist }
            | PlaylistEdit::Restore { playlist } => *playlist,
        }
    }

    /// What the edit did, as its receipt says it, the playlist by name
    /// (`title`, as the list shows it): "Rumble Pit: removed when the
    /// file is saved".
    pub fn receipt(&self, title: &str) -> String {
        let what = match self {
            PlaylistEdit::Title { .. } => "title set".to_owned(),
            PlaylistEdit::Description { .. } => "description set".to_owned(),
            PlaylistEdit::Weight { entry, weight, .. } => format!("entry {} weight {weight}", entry + 1),
            PlaylistEdit::Move { entry, to, .. } => format!("entry {} moved to row {}", entry + 1, to + 1),
            PlaylistEdit::Duplicate { entry, .. } => format!("entry {} copied", entry + 1),
            PlaylistEdit::Remove { entry, .. } => format!("entry {} removed", entry + 1),
            PlaylistEdit::MapVariant { entry, variant: Some(v), .. } => {
                format!("entry {} plays the map variant {}", entry + 1, v.name)
            }
            PlaylistEdit::MapVariant { entry, variant: None, .. } => {
                format!("entry {} plays its map with no map variant", entry + 1)
            }
            PlaylistEdit::Add { map: None, .. } => "entry added".to_owned(),
            PlaylistEdit::Add { map: Some(map), .. } => format!("entry added on {}", level_name(*map)),
            PlaylistEdit::Map { entry, map, .. } => format!("entry {} is on {}", entry + 1, level_name(*map)),
            PlaylistEdit::Players { players, .. } => players.words(),
            PlaylistEdit::Preset { from, .. } => format!("filled from {from}"),
            PlaylistEdit::Kind { .. } => "kind set".to_owned(),
            PlaylistEdit::Clear { .. } => {
                "removed when the file is saved (Undo removal on its page, or Edit > Undo, brings it back)".to_owned()
            }
            PlaylistEdit::Restore { .. } => "brought back".to_owned(),
        };
        format!("{title}: {what}")
    }

    /// Why the edit's text does not fit its field, before anything is
    /// applied: a title or description longer than the file holds is
    /// refused whole, never cut short behind the caller's back.
    pub fn text_refusal(&self) -> Option<String> {
        match self {
            PlaylistEdit::Title { text, .. } => too_long("title", text, MAX_TITLE),
            PlaylistEdit::Description { text, .. } => too_long("description", text, MAX_DESCRIPTION),
            _ => None,
        }
    }

    /// Applies the edit to its playlist, after checking it.
    pub fn apply(&self, hoppers: &mut [EditHopper]) -> Result<(), String> {
        let n = hoppers.len();
        let h = hoppers
            .get_mut(self.playlist())
            .ok_or_else(|| format!("no playlist {} (1..{n})", self.playlist() + 1))?;
        self.apply_to(h)
    }

    /// Applies the edit to `h`, which must be its playlist.
    pub fn apply_to(&self, h: &mut EditHopper) -> Result<(), String> {
        let len = h.records.len();
        let entry_ok = |e: usize| {
            if e < len {
                Ok(())
            } else {
                Err(format!("no entry {} (the playlist has {len})", e + 1))
            }
        };
        if let Some(why) = self.text_refusal() {
            return Err(why);
        }
        let done = match self {
            PlaylistEdit::Title { text, .. } => {
                h.title = text.clone();
                true
            }
            PlaylistEdit::Description { text, .. } => {
                h.description = text.clone();
                true
            }
            PlaylistEdit::Weight { entry, weight, .. } => {
                entry_ok(*entry)?;
                if !(1..=MAX_WEIGHT).contains(weight) {
                    return Err(format!("a weight is 1..={MAX_WEIGHT}, not {weight}"));
                }
                h.records[*entry].dwords[0] = *weight;
                true
            }
            PlaylistEdit::Move { entry, to, .. } => {
                entry_ok(*entry)?;
                entry_ok(*to)?;
                model::move_record_to(h, *entry, *to)
            }
            PlaylistEdit::Duplicate { entry, .. } => {
                entry_ok(*entry)?;
                if len >= MAX_RECORDS {
                    return Err(format!("a playlist holds at most {MAX_RECORDS} entries"));
                }
                model::duplicate_record(h, *entry)
            }
            PlaylistEdit::Remove { entry, .. } => {
                entry_ok(*entry)?;
                model::remove_record(h, *entry)
            }
            PlaylistEdit::MapVariant { entry, variant, .. } => {
                entry_ok(*entry)?;
                hopper_edit::map_variants::set(&mut h.records[*entry], variant.as_ref())
                    .map_err(|why| format!("entry {}: {why}", entry + 1))?;
                true
            }
            PlaylistEdit::Add { map, .. } => {
                if len >= MAX_RECORDS {
                    return Err(format!("a playlist holds at most {MAX_RECORDS} entries"));
                }
                map.map_or(Ok(()), level_ok)?;
                let added = model::add_record(h);
                if let (Some(map), Some(last)) = (map, h.records.last_mut()) {
                    hopper_edit::map_variants::set_map(last, *map);
                }
                added
            }
            PlaylistEdit::Map { entry, map, .. } => {
                entry_ok(*entry)?;
                level_ok(*map)?;
                hopper_edit::map_variants::set_map(&mut h.records[*entry], *map);
                true
            }
            PlaylistEdit::Players { players, .. } => {
                hopper_edit::players::set(h, *players)?;
                true
            }
            PlaylistEdit::Preset { filled, .. } => {
                if model::is_unused(h) {
                    return Err("this slot is unused: make it a playlist first".into());
                }
                *h = (**filled).clone();
                true
            }
            PlaylistEdit::Kind { template, .. } => {
                if defaults::template(*template).is_none() {
                    return Err(format!("no playlist template {template}"));
                }
                model::create_playlist(h, *template)
            }
            PlaylistEdit::Clear { .. } => {
                model::clear_playlist(h);
                true
            }
            PlaylistEdit::Restore { .. } => {
                if !model::restore_playlist(h) {
                    return Err("the playlist is not removed: there is nothing to bring back".into());
                }
                true
            }
        };
        if done || matches!(self, PlaylistEdit::Move { entry, to, .. } if entry == to) {
            Ok(())
        } else {
            Err("the playlist refused the edit".into())
        }
    }
}

fn level_ok(map: u32) -> Result<(), String> {
    if map_variants::levels().any(|(id, _)| id == map) {
        Ok(())
    } else {
        Err(format!("no multiplayer level has the map id {map}"))
    }
}

/// Why `text` does not fit a playlist `field` of `max` UTF-8 bytes, with
/// the text it would fit as: `None` when it fits. Bytes, not characters:
/// an accented letter takes two, so the limit can come before `max`
/// visible characters.
pub fn too_long(field: &str, text: &str, max: usize) -> Option<String> {
    (text.len() > max).then(|| {
        format!(
            "the {field} is {} bytes and holds {max} (UTF-8 bytes; some characters take two or more): shorten it, for example to {:?}",
            text.len(),
            model::clip(text, max)
        )
    })
}

/// Why [`App::perform`] did not do what was asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// The action would drop `tool`'s unsaved edits.
    Unsaved(ToolKind),
    /// It ran and failed; the log's error lines.
    Failed(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Unsaved(t) => write!(
                f,
                "{} has unsaved edits: save them, or pass \"discard\": true",
                t.title()
            ),
            Refused::Failed(e) => f.write_str(e),
        }
    }
}

/// The `&'static` name of a block's field (commands keep field names
/// static), or why there is none.
pub fn field_name(kind: BlockKind, field: &str) -> Result<&'static str, String> {
    layout::block(kind)
        .fields
        .iter()
        .find(|f| f.name == field)
        .map(|f| f.name)
        .ok_or_else(|| {
            let names: Vec<_> = layout::block(kind).fields.iter().map(|f| f.name).collect();
            format!(
                "{kind:?} has no field {field:?} (fields: {})",
                names.join(", ")
            )
        })
}

impl App {
    /// Why the keys and the Edit menu don't edit the level's placements
    /// now (Delete, Duplicate, Snap to ground, and Cut, Copy and Paste of
    /// placements), `None` when they do. World must be the page in front
    /// and its viewport or its Outliner hold the keys
    /// (`frame.placement_keys`, which the window sets each frame); with
    /// `needs_selection`, a placement must be selected too. Behind another
    /// page the selection stays as it is for the return to World. The
    /// keys (`ui.rs` `clip_command`) and the menus
    /// ([`MenuCommand::item`]) share this check.
    pub(crate) fn placement_edit_refusal(&self, needs_selection: bool) -> Option<&'static str> {
        if self.tool != ToolKind::Scenario || self.front_page() != super::shell::Page::World {
            Some("Switch to World")
        } else if !self.frame.placement_keys {
            Some("Click the viewport or the Outliner first")
        } else if needs_selection && self.session.selected().is_none() && self.session.selected_stood().is_none() {
            Some("Select a placement first")
        } else {
            None
        }
    }

    pub(super) fn go_to(&mut self, selection: Selection) {
        match selection {
            Selection::Tag(tag) => {
                if let Err(e) = self.navigate(NavAction::SelectTag(tag)) {
                    return self.error(e);
                }
            }
            Selection::Placement(kind, index) => {
                if !self
                    .session
                    .scenario()
                    .is_some_and(|s| index < s.block(kind).len())
                {
                    return self.error(format!("no {kind:?} placement {index}"));
                }
                self.run(Action::Select(Some((kind, index))));
                self.frame_selection();
            }
        }
        self.set_tool(ToolKind::Scenario);
    }

    /// Runs `action` for a caller that wants the outcome: the info lines
    /// it logged, or why it did nothing. An action that would drop unsaved
    /// edits is refused unless `discard`, never held for a prompt.
    pub fn perform(&mut self, action: Action, discard: bool) -> Result<Vec<String>, Refused> {
        // Quit, Restart and a map change hold for every unsaved edit beyond
        // the tools (`app/pending_edits.rs`); `discard` drops them.
        let held = self.pending_beyond_tools(&action, discard);
        if !held.is_empty() {
            return Err(Refused::Failed(format!("Unsaved edits in {}", held.join(", "))));
        }
        if let Some(tool) = action.discards(self) {
            if !discard {
                return Err(Refused::Unsaved(tool));
            }
            self.close_tool(tool);
        }
        let before = self.log.mark();
        let asked = self.playlist_table.ask.is_some();
        self.run(action);
        // A Save that left edits a package cannot hold says so in its
        // refusal: the caller gets that, and the window opens no dialog.
        self.take_export_offer();
        // Nor for a playlist save that would replace map variants.
        if !asked {
            self.playlist_table.ask = None;
        }
        let lines = self.log.since(before);
        let errors: Vec<String> = lines
            .iter()
            .filter(|l| l.status.is_error() && !l.notice)
            .map(|l| l.status.text().to_owned())
            .collect();
        if !errors.is_empty() {
            return Err(Refused::Failed(errors.join("; ")));
        }
        Ok(lines.iter().map(|l| l.status.text().to_owned()).collect())
    }

    /// Runs `action` and answers the lines it logged, each with whether it
    /// is an error: what a caller that saves on someone's behalf (the
    /// Changes page's unsaved list) says back, rather than pointing at the log.
    pub(super) fn run_logged(&mut self, action: Action) -> Vec<(bool, String)> {
        let before = self.log.mark();
        self.run(action);
        self.logged_since(before)
    }

    /// The lines logged since the count was `before`, each with whether it
    /// is an error (a notice is not: the change it follows is done).
    pub(super) fn logged_since(&self, before: u64) -> Vec<(bool, String)> {
        self.log.since(before).iter().map(|l| (l.status.is_error() && !l.notice, l.status.text().to_owned())).collect()
    }

    /// The log's count of lines, for [`Self::logged_since`].
    pub(super) fn log_mark(&self) -> u64 {
        self.log.mark()
    }

    /// [`Action::SetField`].
    pub(super) fn set_field(
        &mut self,
        block: BlockKind,
        index: usize,
        field: &str,
        value: Value,
        merge: Option<u64>,
    ) {
        let field = match field_name(block, field) {
            Ok(f) => f,
            Err(e) => return self.error(e),
        };
        let mut command = Command::set(block, index, field, value);
        if let Some(key) = merge {
            command = command.merging(key);
        }
        if let Err(e) = self.session.apply(command) {
            self.error(e.to_string());
        }
    }

    /// [`Action::ConvertHill`].
    pub(super) fn convert_hill(&mut self, index: usize) {
        match self.session.convert_hill(index) {
            Ok(_) => self.info("converted the hill to one flag with an area"),
            Err(e) => self.error(refusal_text(&e)),
        }
    }

    /// [`Action::SnapToGround`].
    pub(super) fn snap_to_ground(&mut self, align: Option<bool>) {
        let align = align.unwrap_or(self.tool_options.ground_align);
        match self.session.snap_to_ground(align) {
            Ok(moved) => self.info(format!(
                "snapped {} placement{} to the ground",
                moved.len(),
                if moved.len() == 1 { "" } else { "s" }
            )),
            Err(e) => self.error(refusal_text(&e)),
        }
    }

    /// [`Action::FacePoint`]: the camera's eye when no point is given.
    pub(super) fn face_point(&mut self, point: Option<[f32; 3]>) {
        let point = point.unwrap_or_else(|| self.session.camera().eye());
        match self.session.face_point(point) {
            Ok(n) => self.info(format!("turned {n} placement{} to face the point", if n == 1 { "" } else { "s" })),
            Err(e) => self.error(refusal_text(&e)),
        }
    }

    /// [`Action::MovePlacement`]: the position and, given, the rotation (or
    /// facing) as one undo step.
    pub(super) fn move_placement(
        &mut self,
        block: BlockKind,
        index: usize,
        position: [f32; 3],
        ypr: Option<[f32; 3]>,
    ) {
        let def = layout::block(block);
        let Some(pos) = def.role(Role::Position) else {
            return self.error(format!("{block:?} has no position"));
        };
        let mut ops = vec![Command::set(block, index, pos.name, Value::Vec3(position)).ops];
        if let Some(ypr) = ypr {
            if let Some(r) = def.role(Role::Rotation) {
                ops.push(Command::set(block, index, r.name, Value::Vec3(ypr)).ops);
            } else if let Some(r) = def.role(Role::Facing) {
                ops.push(Command::set(block, index, r.name, Value::Float(ypr[0])).ops);
            } else {
                return self.error(format!("{block:?} has no rotation or facing"));
            }
        }
        let command = Command {
            label: format!("move {block:?} {index}"),
            ops: ops.concat(),
            merge: None,
        };
        match self.session.apply(command) {
            Ok(()) => self.info(format!("moved {block:?} {index}")),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// The edit that fills playlist `playlist` from the preset `key`: its
    /// title, words, sizes and the games of it that can be used here.
    pub fn playlist_preset(&self, playlist: usize, key: &str) -> Result<PlaylistEdit, String> {
        let preset = PRESETS.iter().find(|p| p.key == key).ok_or_else(|| format!("no preset {key} (playlist.list lists them)"))?;
        let (Some(hoppers), Some(baseline)) = (self.hoppers.hoppers(), self.hoppers.baseline()) else {
            return Err("no playlist file is open".into());
        };
        let found = presets::resolve(preset, self.hoppers.catalog(), baseline);
        let gone = found.games.iter().filter(|g| g.missing.is_some()).count();
        if found.records.is_empty() {
            let why = found.games.iter().find_map(|g| g.missing.clone()).unwrap_or_default();
            return Err(format!("None of {}'s games can be used here: {why}", preset.label));
        }
        let from = match gone {
            0 => preset.label.to_owned(),
            1 => format!("{}, without 1 game that can't be used here", preset.label),
            n => format!("{}, without {n} games that can't be used here", preset.label),
        };
        let h = hoppers.get(playlist).ok_or_else(|| format!("no playlist {}", playlist + 1))?;
        Ok(PlaylistEdit::Preset { playlist, from, filled: Box::new(presets::apply(h, &found)) })
    }

    /// [`Action::EditPlaylist`].
    pub(super) fn edit_playlist(&mut self, edit: PlaylistEdit) {
        if !self.hoppers.is_open() {
            return self.error("no playlist file is open");
        }
        // The playlist by name as it was before the edit: a removal's
        // receipt still names what it removed.
        let title = self.hoppers.hoppers().and_then(|hs| hs.get(edit.playlist())).map(playlist_title).unwrap_or_default();
        let r = self.hoppers.edit_with(|hs, _| (edit.apply(hs), None));
        self.hoppers.seal();
        match r {
            Some(Ok(())) => self.info(edit.receipt(&title)),
            Some(Err(e)) => self.error(e),
            None => self.error("no playlist file is open"),
        }
    }
}

/// A playlist by name as the list shows it: its title, else its raw name,
/// else its number.
pub fn playlist_title(h: &EditHopper) -> String {
    [&h.title, &h.name].into_iter().find(|t| !t.is_empty()).cloned().unwrap_or_else(|| format!("Playlist {}", h.index + 1))
}

/// What one playlist undo or redo step changed, between the working copy
/// `before` and `after` it: the first playlist that differs and the change
/// in words ("Description change in Rumble Pit"), for the receipt and to
/// bring that playlist forward. `None` when no playlist differs (a step
/// past a save).
pub fn playlist_change(before: &[EditHopper], after: &[EditHopper]) -> Option<(usize, String)> {
    let (i, (b, a)) = before.iter().zip(after).enumerate().find(|(_, (b, a))| b != a)?;
    let name = if model::is_unused(a) && !a.clear { playlist_title(b) } else { playlist_title(a) };
    let what = if b.clear != a.clear {
        if a.clear { "removal of" } else { "return of" }
    } else if b.template != a.template || b.hopper_type != a.hopper_type {
        "kind change of"
    } else if b.ranges != a.ranges {
        "player count change of"
    } else if b.title != a.title {
        "Title change in"
    } else if b.description != a.description {
        "Description change in"
    } else if b.records.len() != a.records.len() {
        if a.records.len() > b.records.len() { "entry added to" } else { "entry removed from" }
    } else if b.records.iter().map(|r| r.key).ne(a.records.iter().map(|r| r.key)) {
        "entry move in"
    } else if b.records != a.records {
        "entry change in"
    } else {
        "change to"
    };
    Some((i, format!("{what} {name}")))
}
