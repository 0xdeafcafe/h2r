//! The command bar catalogue. The socket and the window ask for the same
//! candidates and run the selected target through the same API.
use std::cmp::Reverse;
use std::collections::HashSet;

use serde_json::{Value, json};

use super::{
    Action, App, MenuCommand, Palette, QuickTags, Selection, assets, levels, other_assets,
};
use crate::app::{disc_search::Query, shell::Scope};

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
    Chat,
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
            ('?', Self::Chat),
        ] {
            if let Some(rest) = text.strip_prefix(prefix) {
                return (mode, rest.trim());
            }
        }
        (default, text.trim_end())
    }

    fn includes(self, kind: &str) -> bool {
        match self {
            Self::All => kind != "chat",
            Self::Open => matches!(
                kind,
                "level" | "project" | "tag" | "object" | "recent" | "package" | "item" | "voice"
            ),
            Self::Commands => matches!(kind, "command" | "scope"),
            Self::Tags => kind == "tag",
            Self::Objects => kind == "object",
            Self::Shell => matches!(kind, "scope" | "panel"),
            Self::Chat => kind == "chat",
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

fn add_shell(app: &App, add: &mut impl FnMut(BarEntry, i32)) {
    for scope in Scope::ALL {
        let mut row = BarEntry::new(
            format!("scope:{}", scope.id()),
            "scope",
            scope.title(),
            "Switch scope",
            method("shell.scope", json!({"scope":scope.id()})),
        );
        row.shortcut = format!("Cmd+{}", scope.index() + 1);
        add(row, 0);
    }
    for panel in super::panels::PANELS {
        // An editor opens on its main panel. Keep the View editor names
        // searchable without showing a second destination for the same panel.
        let detail = match panel.id {
            "outliner" => "Open editor: Map",
            "variants-list" => "Open editor: Game variants",
            "playlists-list" => "Open editor: Playlists",
            "screens-list" => "Open editor: UI screens",
            "hud-list" => "Open editor: HUD",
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
    for command in MenuCommand::ALL {
        let item = command.item(app);
        let mut row = BarEntry::new(
            format!("menu:{}", item.label),
            "command",
            item.label,
            "Menu command",
            item.action.map_or(BarTarget::Disabled, BarTarget::Action),
        );
        row.shortcut = item.shortcut.to_owned();
        add(row, 0);
    }
}

fn priority(kind: &str) -> u8 {
    match kind {
        "recent" => 0,
        "scope" => 1,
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
    if mode == Mode::Chat {
        let target = if text.is_empty() {
            BarTarget::Disabled
        } else {
            method("ai.ask", json!({"prompt":text}))
        };
        return vec![BarEntry::new(
            format!("chat:{text}"),
            "chat",
            "Ask AI",
            text,
            target,
        )];
    }
    let query = Query::parse(text, false);
    let mut ranked = Vec::new();
    let score = |entry: &BarEntry, base: i32| -> Option<i32> {
        if !mode.includes(entry.kind) {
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

    if mode.includes("command") {
        for entry in commands() {
            add(entry, 0);
        }
    }
    if mode.includes("scope") || mode.includes("command") {
        add_shell(app, &mut add);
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
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, entry)| entry)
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
            ('?', Mode::Chat, "chat"),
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
