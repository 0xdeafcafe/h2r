//! The command layer's additions to [`Action`]: the edits the inspector,
//! the playlist table and the agent API share, and [`App::perform`], which
//! runs an action for a caller that wants its outcome (the agent API)
//! rather than a log line and a prompt (the window).
//!
//! The window turns clicks into actions and [`App::dispatch`]es them; the
//! API ([`crate::api`]) turns JSON calls into the same actions and
//! [`App::perform`]s them. Both reach [`App::run`], so nothing the window
//! edits is out of the API's reach.
use scenario_edit::layout::{self, Role};
use scenario_edit::{BlockKind, Command, Value};

mod bar;
pub(crate) use bar::{BarEntry, BarTarget, CommandSources, Content, Snapshot, open_tag};
#[cfg(test)]
pub(crate) use bar::command_rows;
pub(crate) mod catalogue;
pub(crate) mod menu_bar;
mod own_items;
pub(crate) mod panels;
mod quick_open;
mod useful;
pub(crate) use quick_open::QuickTags;

use super::assets::{self, Query, Root};
pub use super::editing::field_name;
use super::word_match::{placement_matches, words_match};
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
    Restart,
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
    const ALL: [Self; 15] = [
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
        Self::Restart,
        Self::Quit,
    ];

    pub fn item(self, app: &App) -> MenuItem {
        let playlists = app.tool == ToolKind::Playlists;
        let open = app.session.is_open();
        let selected = app.session.selected().is_some();
        const SCENARIO: &str = "Open a level first";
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
            Self::Delete => {
                if let Some(target) = app.desk().encounter_in_hand() {
                    (Action::Encounter(super::EncounterAction::Remove(target)), app.placement_edit_refusal(false))
                } else if app.session.selected_volume().is_some() {
                    (Action::Delete, app.placement_edit_refusal(false))
                } else {
                    (Action::Delete, selection)
                }
            }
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
            Self::Restart => (Action::RestartStudio, (!app.update.can_relaunch()).then_some("Only the open window can start again")),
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
    package_assets(&app.tags_root(), query, set, scan, cap, out);
    let v = app.voice_asset_list(query, scan);
    out.count(Kind::Voice, v["total"].as_u64().unwrap_or(0) as usize);
    for row in v["rows"].as_array().into_iter().flatten() {
        let Some(asset) = row["asset"].as_str() else { continue };
        out.push_row(
            cap, Kind::Voice, row["name"].as_str().unwrap_or(asset).to_owned(),
            format!("voice · {}", row["label"].as_str().unwrap_or("")),
            Action::OpenAsset { asset: asset.to_owned(), map: None },
        );
    }
}

fn package_assets(root: &std::path::Path, query: &str, set: &::workspace::GameSet, scan: usize, cap: usize, out: &mut Palette) {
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
    if let Ok(v) = assets::list(root, set, &q(Root::Packages, None)) {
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
            root,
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
            label: entry.label.to_string(),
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
            label: entry.label.to_string(),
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
                    return self.error(format!("no {} {index}", kind.noun()));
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
        // A tab that keeps its edits for the next open drops them when told to.
        if discard
            && let Action::CloseDoc(doc) = &action
        {
            self.discard_doc_edits(*doc);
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
    /// package page's unsaved list) says back, rather than pointing at the log.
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
            return self.error(format!("{} has no position", block.noun()));
        };
        let mut ops = vec![Command::set(block, index, pos.name, Value::Vec3(position)).ops];
        if let Some(ypr) = ypr {
            if let Some(r) = def.role(Role::Rotation) {
                ops.push(Command::set(block, index, r.name, Value::Vec3(ypr)).ops);
            } else if let Some(r) = def.role(Role::Facing) {
                ops.push(Command::set(block, index, r.name, Value::Float(ypr[0])).ops);
            } else {
                return self.error(format!("{} has no rotation or facing", block.noun()));
            }
        }
        let command = Command {
            label: format!("move {} {index}", block.noun()),
            ops: ops.concat(),
            merge: None,
        };
        match self.session.apply(command) {
            Ok(()) => self.info(format!("moved {} {index}", block.noun())),
            Err(e) => self.error(e.to_string()),
        }
    }
}
