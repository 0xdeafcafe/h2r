//! The command pane's rows. The socket and the window ask for the same
//! ones and run the picked one through the same API.
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashSet};

use serde_json::{Value, json};
use tags::repo::TagKey;

use super::{
    Action, App, Palette, QuickTags, Selection, assets, catalogue, levels, other_assets,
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

/// Whether `text` starts with a character that makes it a search of one
/// kind.
pub(crate) fn prefixed(text: &str) -> bool {
    text.trim_start().starts_with(PREFIXES.map(|(c, _)| c))
}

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
            Self::All => true,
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

/// Filesystem-backed rows are read once per popup. Live maps, placements,
/// open tabs, scope and menu availability are evaluated for each request.
#[derive(Default)]
pub(crate) struct CommandSources {
    set: Option<::workspace::GameSet>,
    tags: Option<QuickTags>,
    assets: Option<Palette>,
    projects: Option<Vec<::workspace::project::Listed>>,
    objects: Option<((u64, u64), Vec<BarEntry>)>,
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

fn objects(app: &App) -> Vec<BarEntry> {
    let mut rows = Vec::new();
    let Some(scenario) = app.session.scenario() else {
        return rows;
    };
    let map = app.session.map_name().unwrap_or_default();
    let checksum = app.session.source_checksum().unwrap_or_default();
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
        let detail = if rendered.shown() == Some(b.index) {
            "Rendered BSP: the game renders it"
        } else {
            "Rendered BSP: the game loads it, then the camera frames it"
        };
        let action = Action::Area(crate::app::bsp_areas::AreaAction::Render(b.index));
        add(
            BarEntry::new(format!("render-bsp:{}", b.index), "command", format!("Switch BSP\u{2026} {}", b.name), detail, BarTarget::Action(action)),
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
        let detail = match panel.id {
            "outliner" => "Open editor: Scenario",
            "playlists-list" => "Open editor: Playlists",
            _ => "Focus panel",
        };
        add(
            BarEntry::new(
                format!("panel:{}", panel.id),
                "panel",
                panel.label,
                detail,
                if panel.available(app) {
                    method("shell.panel", json!({"panel":panel.id}))
                } else {
                    BarTarget::Disabled
                },
            ),
            0,
        );
    }
}

/// The keys: every row of the shortcut table, each opening the page that
/// lists them. `all` is every kind together, where a key whose command
/// has its own row is left to that row.
fn add_help(all: bool, add: &mut impl FnMut(BarEntry, i32)) {
    let mut seen = HashSet::new();
    for row in shortcuts::all() {
        let said = matches!(row.run, shortcuts::Run::Shell(k) if catalogue::keyed(k).is_some_and(|d| d.listed()));
        if all && said {
            continue;
        }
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

fn priority(kind: &str) -> u8 {
    match kind {
        "recent" => 0,
        "project" => 1,
        "level" => 2,
        "panel" => 3,
        "command" => 4,
        "setting" => 5,
        "help" => 7,
        _ => 6,
    }
}

/// Where a row stands among rows of its kind: a tag by what it is
/// ([`super::quick_open::standing`]), every other row the same.
fn standing(row: &BarEntry) -> u8 {
    let tag = row.id.strip_prefix("tag:").and_then(|rest| rest.split(':').nth(1));
    tag.map_or(0, super::quick_open::standing)
}

fn rank(rows: &mut [(i32, BarEntry)]) {
    rows.sort_by(|(s, a), (t, b)| {
        (Reverse(s), priority(a.kind), standing(a), &a.label, &a.id).cmp(&(
            Reverse(t),
            priority(b.kind),
            standing(b),
            &b.label,
            &b.id,
        ))
    });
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

/// `tag`'s fields `text` names, best first ([`crate::fields::find::rank`]),
/// at most `limit`; every one with no text, and `values` matches the value
/// text only. Each row runs `tag.view {tag, field}` (a browsed map's tag
/// opens through the Disc browser), which shows the field and focuses it.
fn field_rows(app: &App, tag: map::TagId, text: &str, values: bool, limit: usize) -> Vec<BarEntry> {
    use crate::fields::{self, find};
    let doc = app.shown_tags();
    let query = if values { format!("={text}") } else { text.to_owned() };
    let link = fields::Link::of(app);
    let issues = match (link, &app.pairing.link) {
        (fields::Link::Off, _) | (_, None) => crate::play::issues::IssueIndex::empty(),
        (_, Some(l)) => l.issues.as_ref(),
    };
    let mut found = find::find_from(
        doc,
        tag,
        &mut Vec::new(),
        link,
        issues,
        &query,
        false,
        app.tag_fields.unnamed,
    );
    find::rank(&mut found.hits);
    let tag_crumb = fields::row::breadcrumbs(doc, tag, &[])
        .into_iter()
        .next()
        .map(|(text, _)| text)
        .unwrap_or_default();
    found
        .hits
        .into_iter()
        .take(limit)
        .map(|hit| {
            let path = hit.row["path"].as_str().unwrap_or_default().to_owned();
            let label = hit.row["label"].as_str().unwrap_or_default().to_owned();
            let crumbs: Vec<String> = hit.breadcrumbs.into_iter().skip(1).collect();
            let type_words = hit.row["type"].as_str().unwrap_or_default().to_owned();
            // `tag.view {field}` focuses the field from the root and
            // clears the panel's filters, as a hit of its own list does.
            let target = match app.browsing() {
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

/// Whether each of `terms` (lower case) starts a word of `hay`: at its
/// start or after a character that is not a letter or digit, so "save as"
/// finds "Save as" and "doc.save_as" but a sentence finds no row by
/// letters scattered through its description.
fn starts_words(terms: &[String], hay: &str) -> bool {
    let hay = hay.to_lowercase();
    terms.iter().all(|term| {
        hay.match_indices(term.as_str())
            .any(|(at, _)| hay[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
    })
}

/// The pane's rows for `text`: with a tag open, its fields first
/// ([`field_rows`], at most `limit`), then the other kinds ranked
/// together, at most `limit`. `within` is the tag being searched inside:
/// its fields are then all there is, every one of them with no text.
pub(crate) fn command_rows(
    app: &App,
    text: &str,
    within: Option<map::TagId>,
    commands: impl FnOnce() -> Vec<BarEntry>,
    recents: &[String],
    limit: usize,
    sources: &mut CommandSources,
) -> Vec<BarEntry> {
    let (mode, text) = Mode::parse(text);
    if limit == 0 {
        return Vec::new();
    }
    if let Some(tag) = within {
        return field_rows(app, tag, text, mode == Mode::Values, limit);
    }
    // With every kind listed and nothing typed, a tag's hundred fields
    // would be all there is to see.
    let fields = match open_tag(app) {
        Some(tag) if mode.includes("field") && (mode != Mode::All || !text.is_empty()) => {
            field_rows(app, tag, text, mode == Mode::Values, limit)
        }
        _ => Vec::new(),
    };
    if matches!(mode, Mode::Fields | Mode::Values) {
        return fields;
    }
    let commands = if mode.includes("command") || mode.includes("setting") { commands() } else { Vec::new() };
    let query = Query::parse(text, false);
    let mut ranked: Vec<(i32, BarEntry)> = Vec::new();
    let score = |entry: &BarEntry, base: i32| -> Option<i32> {
        if !mode.includes(entry.kind) {
            return None;
        }
        // Several words are a phrase, not letters to scatter: each must
        // start a word of the row ([`starts_words`]).
        if query.terms().len() > 1
            && !starts_words(query.terms(), &format!("{} {} {}", entry.label, entry.detail, entry.shortcut))
        {
            return None;
        }
        let relevance = if entry.shortcut.is_empty() {
            query.score(&entry.label, &entry.detail, entry.kind, "")
        } else {
            query.score(
                &entry.label,
                &format!("{} {}", entry.detail, entry.shortcut),
                entry.kind,
                "",
            )
        }?;
        let boost = recents
            .iter()
            .position(|id| id == &entry.id)
            .map_or(0, recent_bonus);
        Some(relevance.saturating_add(boost.max(base)))
    };
    let mut add = |entry: BarEntry, base: i32| {
        if let Some(score) = score(&entry, base) {
            ranked.push((score, entry));
        }
    };

    for entry in commands {
        add(entry, 0);
    }
    if mode.includes("help") {
        add_help(mode == Mode::All, &mut add);
    }
    if mode.includes("panel") {
        add_panels(app, &mut add);
    }
    if mode.includes("command") {
        add_rendered_bsps(app, &mut add);
    }
    if mode.includes("level") {
        levels(app, |id, name, detail, action| {
            add(
                BarEntry::new(id, "level", name, detail, BarTarget::Action(action)),
                0,
            )
        });
        let projects = sources
            .projects
            .get_or_insert_with(|| ::workspace::project::list(&app.project_roots()));
        for project in projects.iter() {
            let Some(name) = project.level.as_deref().or(project.name.as_deref()) else {
                continue;
            };
            add(
                BarEntry::new(
                    format!("project:{name}"),
                    "project",
                    name,
                    &project.path,
                    method("doc.open", json!({"project":name})),
                ),
                0,
            );
        }
        add_documents(app, &mut add);
    }
    if mode.includes("package") {
        let set = sources
            .set
            .get_or_insert_with(|| assets::read_set(&app.data_root()));
        let rows = sources.assets.get_or_insert_with(|| {
            let mut palette = Palette::default();
            other_assets(app, "", set, usize::MAX, usize::MAX, &mut palette);
            palette
        });
        for entry in &rows.entries {
            if let Action::OpenAsset { asset, .. } = &entry.action {
                add(
                    BarEntry::new(
                        asset.clone(),
                        entry.kind.name(),
                        &entry.label,
                        &entry.detail,
                        method("shell.open", json!({"asset":asset})),
                    ),
                    0,
                );
            }
        }
    }
    if mode.includes("object") {
        let rev = (app.session.world_rev(), app.session.markers_rev());
        if sources
            .objects
            .as_ref()
            .is_none_or(|(cached, _)| *cached != rev)
        {
            sources.objects = Some((rev, objects(app)));
        }
        if let Some((_, rows)) = &sources.objects {
            ranked.extend(
                rows.iter()
                    .filter_map(|entry| Some((score(entry, 0)?, entry.clone()))),
            );
        }
    }
    if mode.includes("tag") {
        ranked.extend(tag_rows(app, &query, None, recents, limit, sources));
    }
    rank(&mut ranked);
    fields
        .into_iter()
        .chain(ranked.into_iter().take(limit).map(|(_, entry)| entry))
        .collect()
}

/// The pane's rows for `text` among `users` alone: the tags that use the
/// one it was asked about.
pub(crate) fn user_rows(
    app: &App,
    text: &str,
    users: &BTreeSet<TagKey>,
    recents: &[String],
    limit: usize,
    sources: &mut CommandSources,
) -> Vec<BarEntry> {
    let query = Query::parse(Mode::parse(text).1, false);
    let mut ranked = tag_rows(app, &query, Some(users), recents, limit, sources);
    rank(&mut ranked);
    ranked.into_iter().map(|(_, entry)| entry).collect()
}

/// The tags `query` finds, of `only` when it is given.
fn tag_rows(
    app: &App,
    query: &Query,
    only: Option<&BTreeSet<TagKey>>,
    recents: &[String],
    limit: usize,
    sources: &mut CommandSources,
) -> Vec<(i32, BarEntry)> {
    let set = sources
        .set
        .get_or_insert_with(|| assets::read_set(&app.data_root()));
    let tags = sources
        .tags
        .get_or_insert_with(|| QuickTags::read(&app.tags_root(), set));
    let (_, matches) = tags.matches(app, query, only, limit, Some(recents));
    let row = |(score, id, mut entry): (i32, String, super::Entry)| {
        if let Action::OpenAsset { map: Some(map), .. } = &entry.action {
            entry.detail.push_str(" · ");
            entry.detail.push_str(map);
        }
        (score, BarEntry::new(id, "tag", entry.label, entry.detail, BarTarget::Action(entry.action)))
    };
    matches.into_iter().map(row).collect()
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
            assert!(prefixed(&text), "{prefix}");
            assert!(mode.includes(kind));
            assert!(!mode.includes("level"));
        }
        assert_eq!(Mode::parse(" ##tag"), (Mode::Tags, "#tag"));
        assert_eq!(Mode::parse("  battle rifle "), (Mode::All, "battle rifle"));
        assert!(!prefixed("battle rifle"));
        for kind in ["level", "command", "field", "setting", "help"] {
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
            "> smplactn",
            None,
            || extras,
            &["c".into(), "b".into()],
            1,
            &mut CommandSources::default(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "b");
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
        assert_eq!(list("sav").len(), 3, "part of a name finds it too");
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
        let filtered = list("#group:weap in:example blstr", &[], 1, &mut sources);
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

    /// Tags that the words find as well as each other come by what they
    /// are: the vehicle before its model, its graph and its shaders.
    #[test]
    fn a_thing_comes_before_the_tags_it_is_made_of() {
        let q = Query::parse("wart", false);
        let tag = |group: &str, name: &str| {
            let score = q.score(name, "", group, "").unwrap();
            let id = format!("tag:some_level:{group}:objects\\{name}");
            (score, BarEntry::new(id, "tag", name, "", BarTarget::Disabled))
        };
        let mut ranked = vec![
            tag("bitm", "wart"),
            tag("bitm", "wart_glass"),
            tag("jmad", "warthog"),
            tag("hlmt", "warthog"),
            tag("scen", "warthog"),
            tag("vehi", "warthog"),
            tag("weap", "stalwart"),
        ];
        rank(&mut ranked);
        let order: Vec<_> = ranked.iter().map(|(_, row)| row.id.split(':').nth(2).unwrap()).collect();
        // The whole name is still first, and part of a name last.
        assert_eq!(order, ["bitm", "vehi", "scen", "hlmt", "bitm", "jmad", "weap"]);
    }

    #[test]
    fn exact_names_win_then_recency_orders_equal_fuzzy_matches() {
        let q = Query::parse("rifle", false);
        let rows = [
            ("Rifle barrel", 2),
            ("Battle rifle", 0),
            ("Rifle case", 1),
            ("Rifle", 32),
        ];
        let mut ranked: Vec<_> = rows
            .into_iter()
            .map(|(name, rank)| {
                let score = q.score(name, "", "", "").unwrap() + recent_bonus(rank);
                (
                    score,
                    BarEntry::new(name.into(), "tag", name, "", BarTarget::Disabled),
                )
            })
            .collect();
        rank(&mut ranked);
        assert_eq!(
            ranked
                .into_iter()
                .map(|(_, row)| row.label)
                .collect::<Vec<_>>(),
            ["Rifle", "Rifle case", "Rifle barrel", "Battle rifle"]
        );
    }
}

#[cfg(test)]
mod phrase_tests {
    use super::*;

    /// Several words find a row only when each starts one of its words:
    /// a sentence for the agent lists no method by scattered letters.
    #[test]
    fn several_words_each_start_a_word_of_the_row() {
        let terms = |q: &str| q.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        assert!(starts_words(&terms("save as"), "Save as File"));
        assert!(starts_words(&terms("doc save"), "doc.save_as"));
        assert!(starts_words(&terms("scene out"), "Scene outliner Open editor"));
        assert!(!starts_words(&terms("scene outliner"), "cine.set Edit a cutscene's set piece"));
        let app = App::new();
        let rows = || {
            vec![
                BarEntry::new("menu:save-as".into(), "command", "Save as", "File", BarTarget::Disabled),
                BarEntry::new(
                    "method:make.code.keep".into(),
                    "method",
                    "make.code.keep",
                    "The owner's Keep (refused to the assistant): a finished run's output imported as a tag",
                    BarTarget::Disabled,
                ),
            ]
        };
        let list = |q: &str| {
            command_rows(&app, q, None, rows, &[], 20, &mut CommandSources::default())
                .into_iter()
                .filter(|r| matches!(r.kind, "command" | "method"))
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        assert!(list("make the grunts on the bridge more aggressive").is_empty());
        assert_eq!(list("save as"), ["menu:save-as"]);
        // One word still matches by letters ("brfl" finds "battle_rifle").
        assert_eq!(list("mck"), ["method:make.code.keep"]);
    }
}
