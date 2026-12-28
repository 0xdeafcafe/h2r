//! The command pane's rows. The socket and the window ask for the same
//! ones and run the picked one through the same API.
use command_search::{Bias, Index, Rank};
use crate::app::{disc_search, guide};
mod library;
mod said;
use library::{Library, LibraryInput};
use std::collections::{BTreeSet, HashSet};

use serde_json::{Value, json};
use tags::repo::TagKey;

use super::{
    Action, App, Palette, QuickTags, Selection, assets, levels, package_assets,
};
use crate::app::disc_search::Query;
use crate::app::shortcuts;

#[derive(Clone)]
pub(crate) enum BarTarget {
    Action(Action),
    Method { name: &'static str, params: Value },
    Registered(crate::api::MethodDef),
    Disabled,
}

#[derive(Clone)]
pub(crate) struct BarEntry {
    pub id: String,
    pub kind: &'static str,
    pub label: String,
    pub detail: String,
    pub shortcut: String,
    pub target: BarTarget,
    /// A `field` row's columns.
    pub field: Option<FieldHit>,
    /// Which way a `setting` row's switch stands.
    pub on: Option<bool>,
}

/// A field of the open tag the bar's query names
/// ([`crate::fields::find`]): its crumbs, value and kind, and what matched.
#[derive(Clone, Debug)]
pub(crate) struct FieldHit {
    /// The tag's crumb (`weap: objects\test\blaster`).
    pub tag: String,
    /// The element crumbs below the tag (`Parts 0  kit`).
    pub crumbs: Vec<String>,
    /// The value as the field panel's hit list draws it.
    pub value: String,
    /// The type words (`Decimal number`).
    pub type_words: String,
    /// The `tag.set` path from the root.
    pub path: String,
    /// What the words matched ([`crate::fields::find::On::id`]).
    pub on: &'static str,
    pub matched: String,
}

impl BarEntry {
    fn new(
        id: String,
        kind: &'static str,
        label: impl Into<String>,
        detail: impl Into<String>,
        target: BarTarget,
    ) -> Self {
        Self {
            id,
            kind,
            label: label.into(),
            detail: detail.into(),
            shortcut: String::new(),
            target,
            field: None,
            on: None,
        }
    }
}

fn method(name: &'static str, params: Value) -> BarTarget {
    BarTarget::Method { name, params }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    All,
    /// `>`: what a menu runs, the panes to go to and the API's methods.
    Commands,
    Tags,
    Objects,
    /// `:`: the open tag's fields.
    Fields,
    /// `=`: the open tag's fields, by value only.
    Values,
    /// `/`: what is on or off.
    Settings,
    /// `?`: the shortcut table.
    Help,
}

/// The character that makes the text a search of one kind, and which.
const PREFIXES: [(char, Mode); 7] = [
    ('>', Mode::Commands),
    ('#', Mode::Tags),
    ('@', Mode::Objects),
    (':', Mode::Fields),
    ('=', Mode::Values),
    ('/', Mode::Settings),
    ('?', Mode::Help),
];

impl Mode {
    fn parse(text: &str) -> (Self, &str) {
        let text = text.trim_start();
        for (prefix, mode) in PREFIXES {
            if let Some(rest) = text.strip_prefix(prefix) {
                return (mode, rest.trim());
            }
        }
        (Self::All, text.trim_end())
    }

    fn includes(self, kind: &str) -> bool {
        match self {
            Self::All => !matches!(kind, "method" | "help"),
            Self::Commands => matches!(kind, "command" | "method" | "panel" | "setting"),
            Self::Tags => kind == "tag",
            Self::Objects => kind == "object",
            Self::Fields | Self::Values => kind == "field",
            Self::Settings => kind == "setting",
            Self::Help => kind == "help",
        }
    }
}

// Scores for adjacent levels of name-match quality differ by at least 100.
// Recency breaks ties and promotes close abbreviations without hiding an exact name.
pub(super) fn recent_bonus(index: usize) -> i32 {
    32usize.saturating_sub(index) as i32
}

fn add_documents(app: &App, add: &mut impl FnMut(BarEntry, i32)) {
    let (visited, _) = app.doc_trail();
    let mut seen = HashSet::new();
    for &doc in visited.iter().rev() {
        if !seen.insert(doc) || !app.tabs().iter().any(|t| t.doc == doc) {
            continue;
        }
        let id = app.doc_id(doc);
        let title = app.doc_title(doc);
        let row = BarEntry::new(
            format!("recent:{id}:{title}"),
            "recent",
            title,
            app.doc_scope(doc).title(),
            method("shell.focus", json!({"doc":id})),
        );
        add(row, recent_bonus(seen.len() - 1));
    }
}

fn objects(scenario: &scenario_edit::Scenario, map: &str, checksum: u32) -> Vec<BarEntry> {
    let mut rows = Vec::new();
    for block in &scenario.blocks {
        let kind = block.def.kind;
        for index in 0..block.len() {
            let Some(identity) = block.placement_id(index) else {
                continue;
            };
            let (label, mut detail) = super::object_text(scenario, kind, index);
            if let Ok(scenario_edit::Value::Vec3([x, y, z])) = scenario.get(kind, index, "position")
            {
                detail.push_str(&format!(" · ({x:.2}, {y:.2}, {z:.2})"));
            }
            let row = BarEntry::new(
                format!("object:{map}:{checksum:08x}:{kind:?}:{identity:?}"),
                "object",
                label,
                detail,
                BarTarget::Action(Action::GoTo(Selection::Placement(kind, index))),
            );
            rows.push(row);
        }
    }
    rows
}

/// `Switch BSP… bsp_03`: one row per structure BSP of a level of several,
/// switching the BSP the paired game renders (`AreaAction::Render`,
/// docs/apps/studio/bsp-editing.md, "The rendered BSP"). The list is the
/// one the World's toolbar last read.
fn add_rendered_bsps(app: &App, add: &mut impl FnMut(BarEntry, i32)) {
    let rendered = &app.areas.rendered;
    let Some(list) = rendered.cached().filter(|l| l.len() > 1) else {
        return;
    };
    for b in list.iter() {
        let detail = if rendered.current == Some(b.index) {
            "Hold the current part of the level"
        } else {
            "Go here and hold until Follow me is on again"
        };
        let action = Action::Area(crate::app::bsp_areas::AreaAction::Render(b.index));
        add(
            BarEntry::new(format!("render-bsp:{}", b.index), "command", format!("Switch BSP\u{2026} {}", b.plain()), detail, BarTarget::Action(action)),
            0,
        );
    }
}

/// The panes, each by name. The menus' commands are the catalogue's rows
/// ([`super::menu_bar::entries`]).
fn add_panels(app: &App, add: &mut impl FnMut(BarEntry, i32)) {
    for panel in super::panels::PANELS {
        // Playlists are a Live admin's: no row for anyone else.
        if panel.playlists() && !app.live_account.is_admin() {
            continue;
        }
        // An editor opens on its main panel. Keep the View editor names
        // searchable without showing a second destination for the same panel.
        let available = panel.available(app);
        let detail = match panel.id {
            _ if !available && panel.level_tab().is_some() => "Open a level first",
            _ if !available => "Open its document first",
            "outliner" => "Open editor: Level",
            "playlists-list" => "Open editor: Playlists",
            _ => "Focus panel",
        };
        add(
            BarEntry::new(
                format!("panel:{}", panel.id),
                "panel",
                panel.label,
                detail,
                if available {
                    method("shell.panel", json!({"panel":panel.id}))
                } else {
                    BarTarget::Disabled
                },
            ),
            0,
        );
    }
}

/// The shortcut table is searchable only through its own prefix.
fn add_help(add: &mut impl FnMut(BarEntry, i32)) {
    let mut seen = HashSet::new();
    for row in shortcuts::all() {
        let chord = row.chord.label();
        let id = format!("help:{}:{chord}:{}", row.context.id(), row.label);
        if !seen.insert(id.clone()) {
            continue;
        }
        let page = BarTarget::Action(Action::OpenPage("shortcuts".into()));
        let mut entry = BarEntry::new(id, "help", host_shell::words::say(&row.label), row.context.title(), page);
        entry.shortcut = chord;
        add(entry, 0);
    }
}

/// The tag whose fields the pane searches when it is told of no other:
/// the one the Tags tool shows, when it or a tag document is in front.
pub(crate) fn open_tag(app: &App) -> Option<map::TagId> {
    let front = matches!(app.front_doc(), Some(crate::app::Doc::Tag(_)));
    if !front && app.tool != crate::ToolKind::Tags {
        return None;
    }
    let doc = app.shown_tags();
    doc.selected.filter(|&id| doc.tag(id).is_some())
}

struct Fields {
    doc: Box<crate::app::TagDoc>,
    tag: map::TagId,
    browsing: Option<String>,
    unnamed: bool,
    link: crate::fields::Link,
    issues: Option<std::sync::Arc<crate::play::issues::IssueIndex>>,
}

/// Walk the snapshot once, including nested values. Separate postings for
/// values keep '=' scoped without walking the tag again.
fn field_rows(input: Fields) -> Vec<BarEntry> {
    use crate::fields::{self, find};
    let Fields { doc, tag, browsing, unnamed, link, issues } = input;
    let doc = doc.as_ref();
    let issues = issues.as_deref().unwrap_or_else(|| crate::play::issues::IssueIndex::empty());
    let found = find::find_from(
        doc,
        tag,
        &mut Vec::new(),
        link,
        issues,
        "",
        false,
        unnamed,
    );
    let tag_crumb = fields::row::breadcrumbs(doc, tag, &[])
        .into_iter()
        .next()
        .map(|(text, _)| text)
        .unwrap_or_default();
    found
        .hits
        .into_iter()
        .map(|hit| {
            let path = hit.row["path"].as_str().unwrap_or_default().to_owned();
            let label = hit.row["label"].as_str().unwrap_or_default().to_owned();
            let crumbs: Vec<String> = hit.breadcrumbs.into_iter().skip(1).collect();
            let type_words = hit.row["type"].as_str().unwrap_or_default().to_owned();
            // `tag.view {field}` focuses the field from the root and
            // clears the panel's filters, as a hit of its own list does.
            let target = match browsing.as_deref() {
                Some(map) => BarTarget::Action(Action::Disc(crate::app::disc::DiscAction::Open {
                    map: map.to_owned(),
                    tag,
                    field: Some(path.clone()),
                })),
                None => method(
                    studio_proto::method::TAG_VIEW,
                    json!({"tag": format!("{:#010x}", tag.0), "field": path}),
                ),
            };
            let mut trail = crumbs.clone();
            trail.push(label.clone());
            let mut row = BarEntry::new(
                format!("field:{:#010x}:{path}", tag.0),
                "field",
                label,
                format!("{} · {type_words} · {path}", trail.join(" > ")),
                target,
            );
            row.field = Some(FieldHit {
                tag: tag_crumb.clone(),
                crumbs,
                value: hit.value,
                type_words,
                path,
                on: hit.on.id(),
                matched: hit.matched,
            });
            row
        })
        .collect()
}

/// Cheap identities only. Reading a stamp must never start a disc scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Content {
    source: Option<std::path::PathBuf>,
    tree: std::path::PathBuf,
    data: std::path::PathBuf,
    shown: Option<String>,
    world: u64,
    markers: u64,
    tags: u64,
    shape: u64,
    tree_revision: u64,
    packages: (bool, u64),
    within: Option<map::TagId>,
    field: Option<map::TagId>,
    unnamed: bool,
}

impl Content {
    pub(crate) fn read(app: &App, within: Option<map::TagId>) -> Self {
        Self {
            source: app.source().map(|s| s.path().to_owned()),
            tree: app.tags_root(),
            data: app.data_root(),
            shown: app.shown_map_name().map(str::to_owned),
            world: app.session.world_rev(),
            markers: app.session.markers_rev(),
            tags: app.shown_tags().rev(),
            shape: app.shown_tags().shape_rev(),
            tree_revision: app.graph.revision,
            packages: app.package_sets.command_revision(),
            within,
            field: within.or_else(|| open_tag(app)),
            unnamed: app.tag_fields.unnamed,
        }
    }

    pub(crate) fn current(&self, app: &App) -> bool {
        *self == Self::read(app, self.within)
    }

    fn same_library(&self, before: &Self) -> bool {
        self.source == before.source && self.tree == before.tree && self.data == before.data
            && self.shown == before.shown && self.world == before.world && self.shape == before.shape
            && self.tree_revision == before.tree_revision && self.packages == before.packages
    }
}

/// A worker receives owned read views, never the editor or the GPU.
pub(crate) struct Snapshot {
    live: Vec<(BarEntry, i32)>,
    recent: Vec<String>,
    /// The commands the page in front is likeliest to want ([`super::useful`]).
    useful: &'static [&'static str],
    shown: String,
    voices: std::path::PathBuf,
    library: Option<LibraryInput>,
    objects: Option<Option<(scenario_edit::Scenario, String, u32)>>,
    fields: Option<Option<Fields>>,
}

impl Snapshot {
    pub(crate) fn capture(app: &App, content: &Content, old: Option<&Content>, entries: Vec<BarEntry>, recent: &[String]) -> Self {
        let mut live: Vec<_> = entries.into_iter().map(|entry| (entry, 0)).collect();
        let mut add = |row, base| live.push((row, base));
        add_documents(app, &mut add);
        add_panels(app, &mut add);
        add_rendered_bsps(app, &mut add);
        levels(app, |id, name, detail, action| {
            add(BarEntry::new(id, "level", name, detail, BarTarget::Action(action)), 0);
        });
        let mut recent = recent.to_vec();
        recent.extend(app.recent_command_tags());
        let reload = old.is_none_or(|o| !content.same_library(o));
        let placements = old.is_none_or(|o| o.world != content.world || o.markers != content.markers || o.source != content.source);
        Self {
            live, recent,
            useful: super::useful::on(app.front_page()),
            shown: content.shown.clone().unwrap_or_default(),
            voices: app.voices_dir(),
            library: reload.then(|| LibraryInput::capture(app)),
            objects: placements.then(|| app.session.scenario().map(|level| (
                level.clone(), app.session.map_name().unwrap_or_default().to_owned(), app.session.source_checksum().unwrap_or_default(),
            ))),
            fields: (old != Some(content)).then(|| content.field.map(|tag| Fields {
                doc: Box::new(app.shown_tags().search_snapshot()),
                tag, browsing: app.browsing().map(str::to_owned), unnamed: content.unnamed,
                link: crate::fields::Link::of(app),
                issues: app.pairing.link.as_ref().map(|l| l.issues.clone()),
            })),
        }
    }
}

fn boost(n: usize) -> u8 {
    u8::MAX.saturating_sub(n.min(254) as u8)
}

#[derive(Default)]
struct Rows {
    rows: Vec<BarEntry>,
    names: Index,
}

impl Rows {
    fn push(&mut self, row: BarEntry, bias: Bias) {
        let alias = match &row.field {
            Some(field) => format!("{} {}", field.path, field.value),
            None if row.kind == "object" => row.detail.split(" · (").next().unwrap_or("").to_owned(),
            None if row.kind == "setting" || row.kind == "command" && row.id.starts_with("menu:") => {
                let detail = row.detail.strip_prefix("On · ").or_else(|| row.detail.strip_prefix("Off · ")).unwrap_or(&row.detail);
                let place = detail.split(" · ").next().unwrap_or("");
                format!("{} {place}", row.shortcut)
            }
            None if row.kind == "panel" && row.detail.starts_with("Open editor") => row.detail.clone(),
            None if row.kind == "level" => row.detail.split('.').next().unwrap_or("").to_owned(),
            None => row.shortcut.clone(),
        };
        self.names.push(&row.label, &alias, bias);
        self.rows.push(row);
    }

    fn recent(&mut self, recent: &[String]) {
        for (i, row) in self.rows.iter().enumerate() {
            if row.kind != "recent" {
                self.names.bias_mut(i).recent = recent.iter().position(|id| id == &row.id).map_or(0, boost);
            }
        }
    }

    fn find(&self, mode: Mode, text: &str, limit: usize, out: &mut Vec<(Rank, BarEntry)>) {
        let include = |n: usize| mode.includes(self.rows[n].kind);
        for hit in self.names.search(text, limit, Some(&include)) {
            let mut row = self.rows[hit.row].clone();
            if let Some(f) = &mut row.field {
                let holds = |s: &str| {
                    let s = s.to_lowercase();
                    text.split_whitespace().all(|word| s.contains(&word.to_lowercase()))
                };
                if !holds(&row.label) {
                    (f.on, f.matched) = if holds(&f.path) { ("name", f.path.clone()) }
                        else if holds(&f.value) { ("value", f.value.clone()) }
                        else { ("spread", row.label.clone()) };
                }
            }
            out.push((hit.rank, row));
        }
    }
}

/// Kept by a single worker across openings. A live menu update does not
/// invalidate the library, placements or the open tag's value walk.
#[derive(Default)]
pub(crate) struct CommandSources {
    input: Option<LibraryInput>,
    library: Library,
    live: Rows,
    placed: Rows,
    fields: Rows,
    values: Index,
    recent: Vec<String>,
    useful: &'static [&'static str],
    shown: String,
}

impl CommandSources {
    pub(crate) fn update(&mut self, snapshot: Snapshot) {
        let Snapshot { mut live, recent, useful, shown, voices, library, objects: level, fields } = snapshot;
        if let Some(input) = library {
            self.input = Some(input);
        }
        self.shown = shown;
        self.recent = recent;
        self.useful = useful;
        self.live = Rows::default();
        add_help(&mut |row, base| live.push((row, base)));
        for shelf in [guide::Shelf::Alone].into_iter().chain(guide::Shelf::FOLDERS) {
            for id in guide::pages(shelf) {
                let page = format!("guide:{id}");
                live.push((BarEntry::new(page.clone(), "guide", guide::title(id), shelf.title(),
                    method("shell.open", json!({"page":page}))), 0));
            }
        }
        for (id, name) in crate::app::voice_cast::command_names(&voices) {
            let asset = format!("voice:{id}");
            live.push((BarEntry::new(asset.clone(), "voice", name, "Voice", method("shell.open", json!({"asset":asset}))), 0));
        }
        for (row, base) in live {
            let current = match row.kind {
                "level" => row.id.strip_prefix("level:h2:").is_some_and(|stem| stem.eq_ignore_ascii_case(&self.shown)),
                "command" | "panel" => !matches!(row.target, BarTarget::Disabled),
                _ => false,
            };
            let class = match row.kind {
                "command" | "panel" | "setting" => 1,
                "method" | "guide" => 6,
                _ => 4,
            };
            self.live.push(row, Bias { recent: base as u8, current, class });
        }
        if let Some(level) = level {
            self.placed = Rows::default();
            if let Some((level, map, checksum)) = level {
                for row in objects(&level, &map, checksum) {
                    self.placed.push(row, Bias { current: true, class: 4, ..Bias::default() });
                }
            }
        }
        if let Some(fields) = fields {
            self.fields = Rows::default();
            self.values = Index::default();
            if let Some(input) = fields {
                for row in field_rows(input) {
                    let bias = Bias { current: true, ..Bias::default() };
                    self.values.push(&row.field.as_ref().unwrap().value, "", bias);
                    self.fields.push(row, bias);
                }
            }
        }
        self.live.recent(&self.recent);
        self.fields.recent(&self.recent);
        self.placed.recent(&self.recent);
        self.library.recent(&self.recent);
    }

    pub(crate) fn search(&mut self, text: &str, within: bool, users: Option<&BTreeSet<TagKey>>, limit: usize) -> Vec<BarEntry> {
        let (mode, text) = Mode::parse(text);
        let mode = if users.is_some() { Mode::Tags } else if within && mode != Mode::Values { Mode::Fields } else { mode };
        let mut out = Vec::new();
        // A blank search is a return to recent work. There is no reason to
        // read every level before showing it when there is no library history.
        let browse = mode == Mode::All && text.is_empty();
        let library = !browse || self.recent.iter().any(|id| {
            matches!(id.split(':').next(), Some("tag" | "item" | "package" | "project"))
        });
        if library && mode.includes("tag") {
            if let Some(input) = self.input.take() {
                self.library = Library::read(input, self.shown.clone());
                self.library.recent(&self.recent);
            }
            self.library.search(text, users, limit, &mut out);
        }
        if library && mode == Mode::All {
            self.library.assets.find(mode, text, limit, &mut out);
        }
        if mode.includes("object") {
            self.placed.find(mode, text, limit, &mut out);
        }
        if mode == Mode::Values {
            for hit in self.values.search(text, limit, None) {
                let mut row = self.fields.rows[hit.row].clone();
                if let Some(field) = &mut row.field {
                    field.on = "value";
                    field.matched.clone_from(&field.value);
                }
                out.push((hit.rank, row));
            }
        } else if mode == Mode::Fields || mode == Mode::All && (!text.is_empty() || self.recent.iter().any(|id| id.starts_with("field:"))) {
            self.fields.find(mode, text, limit, &mut out);
        }
        if matches!(mode, Mode::All | Mode::Commands | Mode::Settings | Mode::Help) {
            self.live.find(mode, text, limit, &mut out);
        }
        if out.iter().any(|(rank, _)| !rank.corrected()) {
            out.retain(|(rank, _)| !rank.corrected());
        }
        out.sort_by_key(|(rank, _)| *rank);
        let mut out: Vec<BarEntry> = out.into_iter().map(|(_, row)| row).collect();
        if text.is_empty() && matches!(mode, Mode::All | Mode::Commands) {
            return self.with_no_words(mode, out, limit);
        }
        out.truncate(limit);
        if limit > 0
            && matches!(mode, Mode::All | Mode::Commands)
            && let Some((row, first)) = said::row(text)
        {
            out.truncate(limit - 1);
            out.insert(if first { 0 } else { out.len() }, row);
        }
        out
    }

    /// `found`, which is in order of rank, as a pane with no words typed has
    /// it: what was used last, the commands the page in front is likeliest to
    /// want, then the rest.
    fn with_no_words(&self, mode: Mode, found: Vec<BarEntry>, limit: usize) -> Vec<BarEntry> {
        let (mut rows, rest): (Vec<_>, Vec<_>) = found.into_iter()
            .partition(|row| row.kind == "recent" || self.recent.contains(&row.id));
        // From the table itself: `found` was cut at `limit`.
        let useful: Vec<BarEntry> = self.useful.iter().filter_map(|id| {
            self.live.rows.iter().find(|row| row.id.strip_prefix("menu:") == Some(*id))
        })
            .filter(|row| mode.includes(row.kind) && !matches!(row.target, BarTarget::Disabled) && !self.recent.contains(&row.id))
            .cloned().collect();
        let rest: Vec<_> = rest.into_iter().filter(|row| !useful.iter().any(|u| u.id == row.id)).collect();
        rows.extend(useful);
        rows.extend(rest);
        rows.truncate(limit);
        rows
    }

    pub(crate) fn warning(&self) -> Option<&str> {
        self.library.warnings.first().map(String::as_str)
    }
}

#[cfg(test)]
pub(crate) fn command_rows(app: &App, text: &str, within: Option<map::TagId>, commands: impl FnOnce() -> Vec<BarEntry>,
    recent: &[String], limit: usize, sources: &mut CommandSources) -> Vec<BarEntry> {
    sources.update(Snapshot::capture(app, &Content::read(app, within), None, commands(), recent));
    sources.search(text, within.is_some(), None, limit)
}

#[cfg(test)]
fn user_rows(app: &App, text: &str, users: &BTreeSet<TagKey>, recent: &[String], limit: usize, sources: &mut CommandSources) -> Vec<BarEntry> {
    sources.update(Snapshot::capture(app, &Content::read(app, None), None, Vec::new(), recent));
    sources.search(text, false, Some(users), limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_searches_one_kind_and_is_one_character() {
        for (prefix, mode, kind) in [
            ('>', Mode::Commands, "command"),
            ('>', Mode::Commands, "panel"),
            ('#', Mode::Tags, "tag"),
            ('@', Mode::Objects, "object"),
            (':', Mode::Fields, "field"),
            ('=', Mode::Values, "field"),
            ('/', Mode::Settings, "setting"),
            ('?', Mode::Help, "help"),
        ] {
            let text = format!("  {prefix}  find me ");
            assert_eq!(Mode::parse(&text), (mode, "find me"));
            assert_ne!(Mode::parse(&text).0, Mode::All);
            assert!(mode.includes(kind));
            assert!(!mode.includes("level"));
        }
        assert_eq!(Mode::parse(" ##tag"), (Mode::Tags, "#tag"));
        assert_eq!(Mode::parse("  battle rifle "), (Mode::All, "battle rifle"));
        assert!(!Mode::All.includes("method") && !Mode::All.includes("help"));
        for kind in ["level", "command", "field", "setting"] {
            assert!(Mode::All.includes(kind), "{kind}");
        }
    }

    /// The switches are a kind of their own, each saying which way it
    /// stands; the keys are another, and a key whose command is listed is
    /// not listed again beside it.
    #[test]
    fn settings_and_keys_are_kinds_of_their_own() {
        let app = App::new();
        let rows = || super::super::menu_bar::entries(&app);
        let list = |q: &str| command_rows(&app, q, None, rows, &[], 1000, &mut CommandSources::default());
        let settings = list("/");
        assert!(list("/theme").iter().any(|r| r.id == "menu:theme-system"));
        assert!(settings.iter().all(|r| r.kind == "setting"));
        let growth = settings.iter().find(|r| r.id == "menu:allow-growth").unwrap();
        assert_eq!(growth.on, Some(true), "blocks may grow unless it is switched off");
        assert!(growth.detail.starts_with("On \u{b7} "), "{}", growth.detail);
        let keys = list("?");
        assert!(keys.iter().all(|r| r.kind == "help" && !r.shortcut.is_empty()));
        assert!(keys.iter().any(|r| r.label == "Save the document in front" && r.shortcut == "Cmd+S"));
        let all = list("save");
        assert!(all.iter().any(|r| r.id == "menu:save"));
        assert!(all.iter().all(|r| r.label != "Save the document in front"), "Save has its own row");
    }

    #[test]
    fn results_boost_the_last_used_command_and_filter_other_kinds_before_the_limit() {
        let app = App::new();
        let extra = |id: &str, kind| {
            BarEntry::new(id.into(), kind, "Sample action", "", BarTarget::Disabled)
        };
        let extras = vec![
            extra("a", "command"),
            extra("b", "command"),
            extra("c", "level"),
        ];
        let rows = command_rows(
            &app,
            "> sa act",
            None,
            || extras,
            &["c".into(), "b".into()],
            1,
            &mut CommandSources::default(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "b");
    }

    /// With no words: what was used last, then the page's own commands, best
    /// first, and no command that is off among them.
    #[test]
    fn no_words_list_what_was_used_then_what_the_page_wants() {
        let app = App::new();
        assert_eq!(app.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::Home));
        let rows = || super::super::menu_bar::entries(&app);
        let list = |q: &str, recent: &[String], limit| command_rows(&app, q, None, rows, recent, limit, &mut CommandSources::default());
        let all = rows();
        let on = |id: &&str| all.iter().any(|row| row.id == format!("menu:{id}") && !matches!(row.target, BarTarget::Disabled));
        let wants: Vec<String> = super::super::useful::on(app.front_page()).iter().filter(|id| on(id)).map(|id| format!("menu:{id}")).collect();
        assert!(wants.len() > 3, "{wants:?}");
        let used: Vec<String> = ["menu:cheat-sheet", wants[1].as_str()].map(str::to_owned).into();
        for text in ["", ">"] {
            let ids: Vec<String> = list(text, &used, 200).into_iter().filter(|row| row.kind != "recent").map(|row| row.id).collect();
            assert_eq!(ids[..2], used[..], "{text:?}");
            let page: Vec<_> = wants.iter().filter(|id| !used.contains(id)).cloned().collect();
            assert_eq!(ids[2..2 + page.len()], page[..], "{text:?}");
            assert!(page.iter().all(|id| ids.iter().filter(|row| *row == id).count() == 1), "each once");
        }
        let first: Vec<_> = list(">", &[], 2).into_iter().map(|row| row.id).collect();
        assert_eq!(first, wants[..2], "a short list has them too");
    }

    /// A command typed by its exact name comes first.
    #[test]
    fn an_exact_command_name_comes_first() {
        let app = App::new();
        let rows = || {
            vec![
                BarEntry::new("menu:save".into(), "command", "Save", "File", BarTarget::Disabled),
                BarEntry::new("menu:save-as".into(), "command", "Save as", "File", BarTarget::Disabled),
                BarEntry::new("method:doc.save".into(), "method", "save", "", BarTarget::Disabled),
            ]
        };
        let list = |q: &str| {
            command_rows(&app, q, None, rows, &[], 20, &mut CommandSources::default())
                .into_iter()
                .filter(|r| matches!(r.kind, "command" | "method"))
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(list(">save"), ["menu:save", "method:doc.save", "menu:save-as"]);
        assert_eq!(list(" SAVE ")[0], "menu:save");
        assert_eq!(list("sav").len(), 2, "part of a name finds it too");
        let first = command_rows(&app, "save", None, rows, &[], 20, &mut CommandSources::default());
        assert_eq!(first[0].id, "menu:save", "above every file and tag");
    }

    #[test]
    fn tags_keep_the_map_filter_and_apply_recency_before_the_row_limit() {
        use crate::{app::tag_tests, play::testing::Temp};
        let dir = Temp::new("command-tag-rank");
        let app = tag_tests::placement_app(&dir.0);
        let mut sources = CommandSources::default();
        let list = |q: &str, recent: &[String], limit, sources: &mut CommandSources| {
            command_rows(&app, q, None, Vec::new, recent, limit, sources)
        };
        let all = list("#", &[], 100, &mut sources);
        assert!(all.len() >= 2);
        let wanted = &all.last().unwrap().id;
        let ranked = list("#", std::slice::from_ref(wanted), 1, &mut sources);
        assert_eq!(&ranked[0].id, wanted);
        let filtered = list("#group:weap in:example blast", &[], 1, &mut sources);
        assert_eq!(filtered[0].label, "blaster");
        assert!(filtered[0].detail.contains("example"));
        assert!(list("#group:weap in:other", &[], 1, &mut sources).is_empty());

        // Among the tags that use one, there are no others.
        let weap = tags::defs::parse_fourcc("weap").unwrap();
        let blaster = all.iter().find(|e| e.label == "blaster").unwrap();
        let path = blaster.id.splitn(4, ':').nth(3).unwrap();
        let users = BTreeSet::from([TagKey::new(weap, path)]);
        let found = |text: &str, sources: &mut CommandSources| -> Vec<String> {
            user_rows(&app, text, &users, &[], 100, sources).into_iter().map(|e| e.label).collect()
        };
        assert_eq!(found("", &mut sources), ["blaster"]);
        assert_eq!(found("#blast", &mut sources), ["blaster"]);
        assert!(found("nothing", &mut sources).is_empty());
    }


    #[test]
    fn only_a_filter_offers_help_or_api_methods() {
        let app = App::new();
        let list = |q: &str| command_rows(&app, q, None, || vec![
            BarEntry::new("method:hinge.light.long".into(), "method", "hinge.light.long", "", BarTarget::Disabled),
        ], &[], 200, &mut CommandSources::default());
        assert!(list("hello").is_empty());
        assert!(list("hll").iter().all(|r| r.kind != "method"));
        assert!(list(">hll").iter().any(|r| r.kind == "method"));
        assert!(list("getting started").iter().any(|r| r.id == "guide:start"));
    }
}
