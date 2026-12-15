//! The command bar catalogue. The socket and the window ask for the same
//! candidates and run the selected target through the same API.
use std::cmp::Reverse;
use std::collections::HashSet;

use serde_json::{Value, json};

use super::{
    Action, App, Palette, QuickTags, Selection, assets, levels, other_assets,
};
use crate::app::disc_search::Query;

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
        }
    }
}

fn method(name: &'static str, params: Value) -> BarTarget {
    BarTarget::Method { name, params }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    All,
    Open,
    Commands,
    Tags,
    Objects,
    Shell,
    /// `=`: the open tag's fields, by value only.
    Values,
}

impl Mode {
    fn parse(text: &str, open: bool) -> (Self, &str) {
        let text = text.trim_start();
        let default = if open { Self::Open } else { Self::All };
        for (prefix, mode) in [
            ('>', Self::Commands),
            ('#', Self::Tags),
            ('@', Self::Objects),
            (':', Self::Shell),
            ('=', Self::Values),
        ] {
            if let Some(rest) = text.strip_prefix(prefix) {
                return (mode, rest.trim());
            }
        }
        (default, text.trim_end())
    }

    fn includes(self, kind: &str) -> bool {
        match self {
            Self::All => true,
            Self::Open => matches!(
                kind,
                "level" | "project" | "tag" | "object" | "recent" | "package" | "item" | "voice"
            ),
            Self::Commands => matches!(kind, "command" | "method" | "tab"),
            Self::Tags => kind == "tag",
            Self::Objects => kind == "object",
            Self::Shell => matches!(kind, "tab" | "panel"),
            Self::Values => kind == "field",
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

/// The panels of the dock, each by name. Get Started and the menus'
/// commands are the catalogue's rows ([`super::menu_bar::entries`]).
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

fn add_shell(app: &App, add: &mut impl FnMut(BarEntry, i32)) {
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
            "textures-list" => "Open editor: Textures",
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

/// The score of a menu command Go to lists by its exact name: above every
/// fuzzy match.
const EXACT: i32 = 10_000;

/// The menus' commands (not the API's methods) whose name is `text`.
fn exact_commands(rows: Vec<BarEntry>, text: &str) -> Vec<BarEntry> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    rows.into_iter().filter(|e| e.kind == "command" && e.label.eq_ignore_ascii_case(text)).collect()
}

fn priority(kind: &str) -> u8 {
    match kind {
        "recent" => 0,
        "tab" => 1,
        "project" => 2,
        "level" => 3,
        "panel" => 4,
        "command" => 5,
        _ => 6,
    }
}

fn rank(rows: &mut [(i32, BarEntry)]) {
    rows.sort_by(|(s, a), (t, b)| {
        (Reverse(s), priority(a.kind), &a.label, &a.id).cmp(&(
            Reverse(t),
            priority(b.kind),
            &b.label,
            &b.id,
        ))
    });
}

/// The tag whose fields the bar searches: the one the Tags tool shows,
/// when it or a tag document is in front.
pub(crate) fn open_tag(app: &App) -> Option<map::TagId> {
    let front = matches!(app.front_doc(), Some(crate::app::Doc::Tag(_)));
    if !front && app.tool != crate::ToolKind::Tags {
        return None;
    }
    let doc = app.shown_tags();
    doc.selected.filter(|&id| doc.tag(id).is_some())
}

/// The open tag's fields `text` names, best first ([`crate::fields::find::rank`]),
/// at most `limit`; `values` matches the value text only. Each row runs
/// `tag.view {tag, field}` (a browsed map's tag opens through the Disc
/// browser), which shows the field and focuses it.
pub(crate) fn field_rows(app: &App, text: &str, values: bool, limit: usize) -> Vec<BarEntry> {
    use crate::fields::{self, find};
    let Some(tag) = open_tag(app) else {
        return Vec::new();
    };
    if text.trim().is_empty() {
        return Vec::new();
    }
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

/// The bar's rows for `text`: with a tag open, its fields first
/// ([`field_rows`], at most `limit`), then the other kinds ranked
/// together, at most `limit`.
pub(crate) fn command_rows(
    app: &App,
    text: &str,
    open: bool,
    commands: impl FnOnce() -> Vec<BarEntry>,
    recents: &[String],
    limit: usize,
    sources: &mut CommandSources,
) -> Vec<BarEntry> {
    let (mode, text) = Mode::parse(text, open);
    if limit == 0 {
        return Vec::new();
    }
    let fields = if mode.includes("field") {
        field_rows(app, text, mode == Mode::Values, limit)
    } else {
        Vec::new()
    };
    if mode == Mode::Values {
        return fields;
    }
    // Go to leaves commands out, but a menu command named exactly comes
    // first: "Save" finds File > Save above files that merely contain the
    // word.
    let (commands, exact) = if mode.includes("command") {
        (commands(), Vec::new())
    } else if mode == Mode::Open {
        (Vec::new(), exact_commands(commands(), text))
    } else {
        (Vec::new(), Vec::new())
    };
    let query = Query::parse(text, false);
    let mut ranked: Vec<(i32, BarEntry)> = exact.into_iter().map(|entry| (EXACT, entry)).collect();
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
    if mode.includes("tab") || mode.includes("command") {
        add_shell(app, &mut add);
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
        let set = sources
            .set
            .get_or_insert_with(|| assets::read_set(&app.data_root()));
        let tags = sources
            .tags
            .get_or_insert_with(|| QuickTags::read(&app.tags_root(), set));
        let (_, matches) = tags.matches(app, &query, limit, Some(recents));
        ranked.extend(matches.into_iter().map(|(score, id, mut entry)| {
            if let Action::OpenAsset { map: Some(map), .. } = &entry.action {
                entry.detail.push_str(" · ");
                entry.detail.push_str(map);
            }
            (
                score,
                BarEntry::new(
                    id,
                    "tag",
                    entry.label,
                    entry.detail,
                    BarTarget::Action(entry.action),
                ),
            )
        }));
    }
    rank(&mut ranked);
    fields
        .into_iter()
        .chain(ranked.into_iter().take(limit).map(|(_, entry)| entry))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_prefixes_override_quick_open_and_consume_one_character() {
        for (prefix, mode, kind) in [
            ('>', Mode::Commands, "command"),
            ('#', Mode::Tags, "tag"),
            ('@', Mode::Objects, "object"),
            (':', Mode::Shell, "panel"),
            ('=', Mode::Values, "field"),
        ] {
            let text = format!("  {prefix}  find me ");
            for open in [false, true] {
                assert_eq!(Mode::parse(&text, open), (mode, "find me"));
                assert!(mode.includes(kind));
                assert!(!mode.includes("level"));
            }
        }
        assert_eq!(Mode::parse(" ##tag", false), (Mode::Tags, "#tag"));
        assert_eq!(
            Mode::parse("  battle rifle ", true),
            (Mode::Open, "battle rifle")
        );
        assert!(Mode::Open.includes("project"));
        assert!(!Mode::Open.includes("command"));
        assert!(Mode::All.includes("command"));
        assert!(Mode::All.includes("field"));
        assert!(!Mode::Open.includes("field"));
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
            true,
            || extras,
            &["c".into(), "b".into()],
            1,
            &mut CommandSources::default(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "b");
    }

    /// Blind-5 ux #30: Go to lists a menu command typed by its exact name
    /// first, and only that one; the API's methods are a section of their
    /// own in Commands mode.
    #[test]
    fn go_to_lists_an_exact_command_name_first() {
        let app = App::new();
        let rows = || {
            vec![
                BarEntry::new("menu:save".into(), "command", "Save", "File", BarTarget::Disabled),
                BarEntry::new("menu:save-as".into(), "command", "Save as", "File", BarTarget::Disabled),
                BarEntry::new("method:doc.save".into(), "method", "save", "", BarTarget::Disabled),
            ]
        };
        let list = |q: &str, open| {
            command_rows(&app, q, open, rows, &[], 20, &mut CommandSources::default())
                .into_iter()
                .filter(|r| matches!(r.kind, "command" | "method"))
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(list("save", true), ["menu:save"], "the exact menu name, no method");
        assert_eq!(list(" SAVE ", true), ["menu:save"]);
        assert!(list("sav", true).is_empty(), "Go to lists no partial command");
        assert_eq!(list(">save", true), ["menu:save", "method:doc.save", "menu:save-as"]);
        let first = command_rows(&app, "save", true, rows, &[], 20, &mut CommandSources::default());
        assert_eq!(first[0].id, "menu:save", "above every file and tag");
    }

    #[test]
    fn tags_keep_the_map_filter_and_apply_recency_before_the_row_limit() {
        use crate::{app::tag_tests, play::testing::Temp};
        let dir = Temp::new("command-tag-rank");
        let app = tag_tests::placement_app(&dir.0);
        let mut sources = CommandSources::default();
        let list = |q: &str, recent: &[String], limit, sources: &mut CommandSources| {
            command_rows(&app, q, false, Vec::new, recent, limit, sources)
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
                    "The owner's Keep (refused to the Chat): a finished run's output imported as a tag",
                    BarTarget::Disabled,
                ),
            ]
        };
        let list = |q: &str| {
            command_rows(&app, q, false, rows, &[], 20, &mut CommandSources::default())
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
