//! The Content tree's model (docs/apps/studio/studio-redesign.md, "The
//! browser"; ui-v3 proposal, "The Content tree"): rows in, visible lines
//! out. It has no UI and draws nothing.
//!
//! The rows are one per tag path, as the repo listing dedupes them (not one
//! per map). They sit under five roots: `Levels`, `tags`, `Rules`, `UI` and
//! `Voices`. The `tags` root is folders by tag path, each with a count of
//! the rows below it. A row has an [`Origin`] (disc, project or package) and
//! a list of [`Version`]s, which show only when the row is opened.
//!
//! A filter keeps the matching rows and, through them, their ancestors and
//! the counts. The filtered folders are built once for a (filter text,
//! listing revision) pair and reused; [`ContentTree::visible_lines`]
//! flattens the open folders into one `Vec` for a list clipper and keeps it
//! until the filter, the listing or an expansion changes. Expansion is keyed
//! by path (`tags/objects/weapons`), a row's by its asset id.
use std::collections::{BTreeMap, BTreeSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::path::Path;

use ::workspace::GameSet;
use serde_json::{Value, json};
use ::tags::defs::fourcc_text;

use super::assets::{self, Overlay};

/// Past this many matches the filtered folders stay closed and show counts.
pub const AUTO_OPEN_LIMIT: usize = 2000;

/// A folder of rows: the children by name, the rows (indices into the
/// listing) that sit directly in it, and the count of rows in it and below.
#[derive(Default, Debug)]
pub struct Folder {
    pub children: BTreeMap<String, Folder>,
    pub tags: Vec<usize>,
    pub count: usize,
}

impl Folder {
    /// Folders by path (`\` or `/` separated), each with its rows.
    pub fn from_groups(groups: BTreeMap<String, Vec<usize>>) -> Self {
        let mut root = Self::default();
        for (path, tags) in groups {
            root.add(&path, &tags);
        }
        root
    }

    /// Rows in the folder at `path`, made as needed; every folder on the
    /// way counts them.
    pub fn add(&mut self, path: &str, tags: &[usize]) {
        let mut at = self;
        at.count += tags.len();
        for part in path.split(['\\', '/']).filter(|s| !s.is_empty()) {
            at = at.children.entry(part.to_owned()).or_default();
            at.count += tags.len();
        }
        at.tags.extend_from_slice(tags);
    }

    /// The folder at `parts`, below this one.
    pub fn at<'a>(&self, parts: impl IntoIterator<Item = &'a str>) -> Option<&Folder> {
        let mut at = self;
        for p in parts {
            at = at.children.get(p)?;
        }
        Some(at)
    }
}

/// The five roots, in the order they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Root {
    Levels,
    Tags,
    Rules,
    Ui,
    Voices,
}

impl Root {
    pub const ALL: [Root; 5] = [Root::Levels, Root::Tags, Root::Rules, Root::Ui, Root::Voices];

    /// The first segment of a path.
    pub fn id(self) -> &'static str {
        match self {
            Root::Levels => "levels",
            Root::Tags => "tags",
            Root::Rules => "rules",
            Root::Ui => "ui",
            Root::Voices => "voices",
        }
    }

    /// The name the row shows.
    pub fn label(self) -> &'static str {
        match self {
            Root::Levels => "Levels",
            Root::Tags => "tags",
            Root::Rules => "Rules",
            Root::Ui => "UI",
            Root::Voices => "Voices",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.id().eq_ignore_ascii_case(s))
    }
}

/// Where a row comes from. No badge for the disc; a dot for the project;
/// `+ name` for a package.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    Disc,
    /// Edited by the project.
    Project,
    /// Added or edited by this package.
    Package(String),
}

impl Origin {
    pub fn id(&self) -> &'static str {
        match self {
            Origin::Disc => "disc",
            Origin::Project => "project",
            Origin::Package(_) => "package",
        }
    }

    /// The package, for a package row.
    pub fn package(&self) -> Option<&str> {
        match self {
            Origin::Package(p) => Some(p),
            _ => None,
        }
    }
}

/// One version of a tag: the maps that hold it. `variant` is the version's
/// name in the tree (`None` for the base file).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub variant: Option<String>,
    pub maps: Vec<String>,
}

/// One row: a tag, a level, a rules script, a UI screen or a voice.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    pub root: Root,
    /// The asset id (`tag:<group>:<path>`).
    pub asset: String,
    /// The folder, `/` separated; empty at the root.
    pub dir: String,
    /// The name shown, without the group.
    pub name: String,
    /// The group's text (`weap`): the extension shown dim.
    pub group: String,
    pub origin: Origin,
    pub versions: Vec<Version>,
}

impl Row {
    /// A row of a root with no folders (Rules, UI, Voices).
    pub fn flat(root: Root, asset: &str, name: &str, group: &str, origin: Origin) -> Self {
        Row {
            root,
            asset: asset.to_owned(),
            dir: String::new(),
            name: name.to_owned(),
            group: group.to_owned(),
            origin,
            versions: Vec::new(),
        }
    }

    /// The text a filter word is looked for in, lower case.
    fn hay(&self) -> String {
        let mut s = format!("{}/{} {}", self.dir, self.name, self.group);
        match &self.origin {
            Origin::Disc => {}
            Origin::Project => s.push_str(" project"),
            Origin::Package(p) => {
                s.push(' ');
                s.push_str(p);
            }
        }
        s.to_lowercase()
    }
}

/// What a [`Line`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Root(Root),
    Folder,
    /// A row. `count` is its number of versions when more than one.
    Tag,
    /// One version of the row above. `count` is its maps.
    Version,
}

/// One line of the flattened tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    pub depth: usize,
    /// The expansion key: a folder's path, a row's asset id.
    pub key: String,
    pub label: String,
    pub count: usize,
    /// A folder or a row with versions shows its children.
    pub open: bool,
    /// The row, for a `Tag` or `Version` line.
    pub row: Option<usize>,
    /// The version's index in the row.
    pub version: Option<usize>,
}

struct Filtered {
    text: String,
    revision: u64,
    roots: Vec<(Root, Folder)>,
    matches: usize,
}

/// The Content tree: the listing, the filter and what is open.
pub struct ContentTree {
    rows: Vec<Row>,
    revision: u64,
    roots: Vec<(Root, Folder)>,
    filter: String,
    filtered: Option<Filtered>,
    expanded: BTreeSet<String>,
    shut: BTreeSet<String>,
    lines: Option<Vec<Line>>,
    filter_builds: usize,
}

impl Default for ContentTree {
    fn default() -> Self {
        Self::new()
    }
}

/// A listing's revision: a hash of its rows, for a caller with no better.
pub fn revision_of(rows: &[Row]) -> u64 {
    let mut h = DefaultHasher::new();
    rows.hash(&mut h);
    h.finish()
}

fn normal(text: &str) -> String {
    text.split_whitespace()
        .map(|w| w.to_lowercase().replace('\\', "/"))
        .collect::<Vec<_>>()
        .join(" ")
}

impl ContentTree {
    /// An empty tree with the roots open.
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            revision: 0,
            roots: Root::ALL.iter().map(|r| (*r, Folder::default())).collect(),
            filter: String::new(),
            filtered: None,
            expanded: Root::ALL.iter().map(|r| r.id().to_owned()).collect(),
            shut: BTreeSet::new(),
            lines: None,
            filter_builds: 0,
        }
    }

    /// Replaces the listing. The same `revision` keeps what is built.
    pub fn set_listing(&mut self, mut rows: Vec<Row>, revision: u64) {
        if revision == self.revision && !self.rows.is_empty() {
            return;
        }
        rows.sort_by(|a, b| {
            (a.root, &a.dir, &a.name, &a.group).cmp(&(b.root, &b.dir, &b.name, &b.group))
        });
        self.roots = Root::ALL
            .iter()
            .map(|r| (*r, Folder::default()))
            .collect();
        for (i, row) in rows.iter().enumerate() {
            let at = Root::ALL.iter().position(|r| *r == row.root).unwrap_or(1);
            self.roots[at].1.add(&row.dir, &[i]);
        }
        self.rows = rows;
        self.revision = revision;
        self.filtered = None;
        self.lines = None;
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn row(&self, i: usize) -> Option<&Row> {
        self.rows.get(i)
    }

    /// The text of the filter, as it was normalised: words, lower case.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Sets the filter. Every word must be in a row's path, group, origin
    /// or package. The same text keeps the lines.
    pub fn set_filter(&mut self, text: &str) {
        let text = normal(text);
        if text != self.filter {
            self.filter = text;
            self.lines = None;
        }
    }

    /// How many times a filter's folders were built: a hit does not count.
    pub fn filter_builds(&self) -> usize {
        self.filter_builds
    }

    /// The rows the filter keeps, or all of them with no filter.
    pub fn matches(&mut self) -> usize {
        self.ensure_filtered();
        match &self.filtered {
            Some(f) => f.matches,
            None => self.rows.len(),
        }
    }

    fn ensure_filtered(&mut self) {
        if self.filter.is_empty() {
            self.filtered = None;
            return;
        }
        if let Some(f) = &self.filtered
            && f.text == self.filter
            && f.revision == self.revision
        {
            return;
        }
        let words: Vec<&str> = self.filter.split(' ').collect();
        let mut roots: Vec<(Root, Folder)> =
            Root::ALL.iter().map(|r| (*r, Folder::default())).collect();
        let mut matches = 0;
        for (i, row) in self.rows.iter().enumerate() {
            let hay = row.hay();
            if words.iter().all(|w| hay.contains(w)) {
                let at = Root::ALL.iter().position(|r| *r == row.root).unwrap_or(1);
                roots[at].1.add(&row.dir, &[i]);
                matches += 1;
            }
        }
        self.filter_builds += 1;
        self.filtered = Some(Filtered {
            text: self.filter.clone(),
            revision: self.revision,
            roots,
            matches,
        });
    }

    fn filtering(&self) -> bool {
        !self.filter.is_empty()
    }

    fn active(&self) -> &[(Root, Folder)] {
        match &self.filtered {
            Some(f) if self.filtering() => &f.roots,
            _ => &self.roots,
        }
    }

    fn auto_open(&self) -> bool {
        self.filtering()
            && self
                .filtered
                .as_ref()
                .is_some_and(|f| f.matches <= AUTO_OPEN_LIMIT)
    }

    /// Whether a folder or a row is open. A row's versions are closed until
    /// asked for, filter or not.
    pub fn is_open(&self, key: &str) -> bool {
        if self.shut.contains(key) {
            return false;
        }
        self.expanded.contains(key) || (self.auto_open() && key.contains('/'))
    }

    pub fn set_open(&mut self, key: &str, open: bool) {
        if open {
            self.shut.remove(key);
            self.expanded.insert(key.to_owned());
        } else {
            self.expanded.remove(key);
            self.shut.insert(key.to_owned());
        }
        self.lines = None;
    }

    pub fn toggle(&mut self, key: &str) {
        let open = self.is_open(key);
        self.set_open(key, !open);
    }

    /// The open folders and rows as lines, in order. Built again only after
    /// the filter, the listing or an expansion changed.
    pub fn visible_lines(&mut self) -> &[Line] {
        if self.lines.is_none() {
            self.ensure_filtered();
            let lines = self.flatten();
            self.lines = Some(lines);
        }
        self.lines.as_deref().unwrap_or(&[])
    }

    fn flatten(&self) -> Vec<Line> {
        let mut out = Vec::new();
        for (root, folder) in self.active() {
            if self.filtering() && folder.count == 0 {
                continue;
            }
            let key = root.id();
            let open = self.is_open(key);
            out.push(Line {
                kind: LineKind::Root(*root),
                depth: 0,
                key: key.to_owned(),
                label: root.label().to_owned(),
                count: folder.count,
                open,
                row: None,
                version: None,
            });
            if open {
                self.walk(folder, key, 1, &mut out);
            }
        }
        out
    }

    fn walk(&self, folder: &Folder, key: &str, depth: usize, out: &mut Vec<Line>) {
        for (name, child) in &folder.children {
            let k = format!("{key}/{name}");
            let open = self.is_open(&k);
            out.push(Line {
                kind: LineKind::Folder,
                depth,
                key: k.clone(),
                label: name.clone(),
                count: child.count,
                open,
                row: None,
                version: None,
            });
            if open {
                self.walk(child, &k, depth + 1, out);
            }
        }
        for &i in &folder.tags {
            let row = &self.rows[i];
            let many = row.versions.len() > 1;
            let open = many && self.is_open(&row.asset);
            out.push(Line {
                kind: LineKind::Tag,
                depth,
                key: row.asset.clone(),
                label: row.name.clone(),
                count: if many { row.versions.len() } else { 0 },
                open,
                row: Some(i),
                version: None,
            });
            if open {
                for (v, version) in row.versions.iter().enumerate() {
                    out.push(Line {
                        kind: LineKind::Version,
                        depth: depth + 1,
                        key: format!("{}#{v}", row.asset),
                        label: version.variant.clone().unwrap_or_else(|| "base".to_owned()),
                        count: version.maps.len(),
                        open: false,
                        row: Some(i),
                        version: Some(v),
                    });
                }
            }
        }
    }

    /// `assets.tree`: the folders below `path` down to `depth` levels and
    /// the rows directly in `path`, under the filter. An empty `path` is
    /// above the roots (so no rows). A path is `tags/objects/weapons`.
    pub fn describe(&mut self, path: &str, depth: usize) -> Result<Value, String> {
        self.ensure_filtered();
        let parts: Vec<&str> = path
            .split(['/', '\\'])
            .filter(|s| !s.is_empty())
            .collect();
        let mut folders: Vec<Value> = Vec::new();
        let mut rows: Vec<Value> = Vec::new();
        let count;
        if parts.is_empty() {
            count = self.matches();
            for (root, folder) in self.active() {
                if self.filtering() && folder.count == 0 {
                    continue;
                }
                folders.push(json!({
                    "path": root.id(), "name": root.label(), "count": folder.count, "depth": 1,
                }));
                if depth > 1 {
                    self.collect(folder, root.id(), 2, depth, &mut folders);
                }
            }
        } else {
            let root = Root::parse(parts[0])
                .ok_or_else(|| format!("{:?} is not a root (levels, tags, rules, ui or voices)", parts[0]))?;
            let top = self
                .active()
                .iter()
                .find(|(r, _)| *r == root)
                .map(|(_, f)| f)
                .ok_or_else(|| format!("no root {}", root.id()))?;
            let folder = top
                .at(parts[1..].iter().copied())
                .ok_or_else(|| format!("no folder {path:?}"))?;
            count = folder.count;
            let base = std::iter::once(root.id())
                .chain(parts[1..].iter().copied())
                .collect::<Vec<_>>()
                .join("/");
            self.collect(folder, &base, 1, depth, &mut folders);
            for &i in &folder.tags {
                rows.push(self.row_json(i));
            }
        }
        Ok(json!({
            "path": parts.join("/"),
            "filter": self.filter,
            "count": count,
            "folders": folders,
            "rows": rows,
            "revision": self.revision,
        }))
    }

    fn collect(&self, folder: &Folder, key: &str, at: usize, depth: usize, out: &mut Vec<Value>) {
        if at > depth {
            return;
        }
        for (name, child) in &folder.children {
            let k = format!("{key}/{name}");
            out.push(json!({ "path": k, "name": name, "count": child.count, "depth": at }));
            self.collect(child, &k, at + 1, depth, out);
        }
    }

    fn row_json(&self, i: usize) -> Value {
        let r = &self.rows[i];
        json!({
            "asset": r.asset,
            "name": r.name,
            "group": r.group,
            "origin": r.origin.id(),
            "package": r.origin.package(),
            "versions": r.versions.len().max(1),
        })
    }
}

/// The listing of the tags tree and the packages on, one row per tag path:
/// the tree's tags, the tags packages add, and the scenarios again under
/// `Levels`. A tag a package adds is `Package`; one the project's package
/// edits is `Project`; one another package edits is `Package`.
pub fn listing(
    tags_root: &Path,
    set: &GameSet,
    project: Option<&str>,
) -> Result<Vec<Row>, String> {
    let all = assets::tree(tags_root)?;
    let o: Overlay = assets::overlay(set);
    let mut keys: BTreeSet<&::tags::repo::TagKey> = all.keys().collect();
    keys.extend(o.added.keys());
    let mut rows = Vec::new();
    for key in keys {
        let group = fourcc_text(key.group).trim_end().to_owned();
        let path = key.path.replace('\\', "/");
        let (dir, name) = match path.rsplit_once('/') {
            Some((d, n)) => (d.to_owned(), n.to_owned()),
            None => (String::new(), path.clone()),
        };
        let origin = if let Some(l) = o.added.get(key) {
            Origin::Package(l[0].0.clone())
        } else if let Some(l) = o.edited.get(key) {
            if project.is_some_and(|p| l.iter().any(|(id, _)| id == p)) {
                Origin::Project
            } else {
                Origin::Package(l[0].0.clone())
            }
        } else {
            Origin::Disc
        };
        let versions: Vec<Version> = all
            .get(key)
            .map(|v| {
                v.iter()
                    .map(|(variant, maps)| Version {
                        variant: variant.clone(),
                        maps: maps.iter().cloned().collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let asset = assets::tag_id(key);
        if group == "scnr" {
            rows.push(Row {
                root: Root::Levels,
                asset: asset.clone(),
                dir: String::new(),
                name: name.clone(),
                group: group.clone(),
                origin: origin.clone(),
                versions: Vec::new(),
            });
        }
        rows.push(Row {
            root: Root::Tags,
            asset,
            dir,
            name,
            group,
            origin,
            versions,
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(path: &str, group: &str, origin: Origin, versions: usize) -> Row {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        Row {
            root: Root::Tags,
            asset: format!("tag:{group}:{}", path.replace('/', "\\")),
            dir: dir.to_owned(),
            name: name.to_owned(),
            group: group.to_owned(),
            origin,
            versions: (0..versions)
                .map(|v| Version {
                    variant: (v > 0).then(|| format!("v{v}")),
                    maps: vec![format!("map{v}")],
                })
                .collect(),
        }
    }

    fn sample() -> ContentTree {
        let rows = vec![
            tag("objects/weapons/rifle/battle_rifle/battle_rifle", "weap", Origin::Disc, 1),
            tag("objects/weapons/rifle/battle_rifle/battle_rifle", "mode", Origin::Disc, 1),
            tag("objects/weapons/rifle/battle_rifle/battle_rifle", "bitm", Origin::Disc, 3),
            tag("objects/weapons/rifle/pogo_rifle/pogo_rifle", "weap", Origin::Package("pogo".into()), 0),
            tag("objects/weapons/rifle/smg/smg", "weap", Origin::Project, 1),
            tag("sound/dialog/line", "snd!", Origin::Disc, 1),
            Row {
                root: Root::Levels,
                ..tag("scenarios/lockout", "scnr", Origin::Disc, 1)
            },
            Row::flat(Root::Rules, "rules:slayer", "slayer", "rules", Origin::Disc),
        ];
        let mut t = ContentTree::new();
        t.set_listing(rows, 1);
        t
    }

    fn labels(t: &mut ContentTree) -> Vec<String> {
        t.visible_lines().iter().map(|l| format!("{}{}", " ".repeat(l.depth), l.label)).collect()
    }

    #[test]
    fn it_builds_roots_folders_and_counts() {
        let mut t = sample();
        let lines = t.visible_lines().to_vec();
        let root = |r: Root| lines.iter().find(|l| l.kind == LineKind::Root(r)).unwrap();
        assert_eq!(root(Root::Tags).count, 6);
        assert_eq!(root(Root::Levels).count, 1);
        assert_eq!(root(Root::Rules).count, 1);
        assert_eq!(root(Root::Ui).count, 0);
        // Roots are open, folders are closed.
        assert!(lines.iter().any(|l| l.key == "tags/objects" && !l.open && l.count == 5));
        t.set_open("tags/objects", true);
        t.set_open("tags/objects/weapons", true);
        let l = t.visible_lines().to_vec();
        let rifle = l.iter().find(|l| l.key == "tags/objects/weapons/rifle").unwrap();
        assert_eq!(rifle.count, 5);
        assert_eq!(rifle.depth, 3);
    }

    #[test]
    fn an_open_folder_lists_its_rows_in_order() {
        let mut t = sample();
        for k in [
            "tags/objects",
            "tags/objects/weapons",
            "tags/objects/weapons/rifle",
            "tags/objects/weapons/rifle/battle_rifle",
        ] {
            t.set_open(k, true);
        }
        let l: Vec<String> = labels(&mut t).iter().map(|s| s.trim().to_owned()).collect();
        let at = l.iter().position(|s| s == "battle_rifle").unwrap();
        assert_eq!(
            l[at - 1..at + 6],
            ["rifle", "battle_rifle", "battle_rifle", "battle_rifle", "battle_rifle", "pogo_rifle", "smg"]
        );
    }

    #[test]
    fn a_filter_keeps_ancestors_of_matches_and_their_counts() {
        let mut t = sample();
        t.set_filter("pogo");
        let l = t.visible_lines().to_vec();
        let keys: Vec<&str> = l.iter().map(|l| l.key.as_str()).collect();
        // Folders open on their own with few matches.
        assert_eq!(
            keys,
            [
                "tags",
                "tags/objects",
                "tags/objects/weapons",
                "tags/objects/weapons/rifle",
                "tags/objects/weapons/rifle/pogo_rifle",
                "tag:weap:objects\\weapons\\rifle\\pogo_rifle\\pogo_rifle",
            ]
        );
        assert!(l.iter().filter(|l| l.kind != LineKind::Tag).all(|l| l.count == 1));
        assert_eq!(t.matches(), 1);
        t.set_filter("");
        assert_eq!(t.matches(), 8);
        assert!(t.visible_lines().iter().any(|l| l.key == "tags/sound" || l.key == "tags/objects"));
    }

    #[test]
    fn many_matches_keep_folders_closed() {
        let rows: Vec<Row> = (0..AUTO_OPEN_LIMIT + 1)
            .map(|i| tag(&format!("a/b/t{i}"), "weap", Origin::Disc, 1))
            .collect();
        let mut t = ContentTree::new();
        t.set_listing(rows, 7);
        t.set_filter("weap");
        let l = t.visible_lines().to_vec();
        let a = l.iter().find(|l| l.key == "tags/a").unwrap();
        assert!(!a.open);
        assert_eq!(a.count, AUTO_OPEN_LIMIT + 1);
    }

    #[test]
    fn rows_carry_their_origin() {
        let mut t = sample();
        t.set_filter("rifle smg pogo");
        assert_eq!(t.matches(), 0);
        t.set_filter("weap");
        let origins: Vec<&str> = (0..t.rows().len())
            .map(|i| &t.rows()[i])
            .filter(|r| r.group == "weap")
            .map(|r| r.origin.id())
            .collect();
        assert_eq!(origins, ["disc", "package", "project"]);
        assert_eq!(t.rows().iter().find_map(|r| r.origin.package()), Some("pogo"));
        // A package's name finds its rows.
        t.set_filter("pogo");
        assert_eq!(t.matches(), 1);
    }

    #[test]
    fn versions_are_closed_until_asked() {
        let mut t = sample();
        for k in [
            "tags/objects",
            "tags/objects/weapons",
            "tags/objects/weapons/rifle",
            "tags/objects/weapons/rifle/battle_rifle",
        ] {
            t.set_open(k, true);
        }
        let bitmap = "tag:bitm:objects\\weapons\\rifle\\battle_rifle\\battle_rifle";
        let l = t.visible_lines().to_vec();
        let row = l.iter().find(|l| l.key == bitmap).unwrap();
        assert_eq!((row.count, row.open), (3, false));
        assert!(l.iter().all(|l| l.kind != LineKind::Version));
        // A filter opens folders, never versions.
        t.set_filter("bitm");
        assert!(t.visible_lines().iter().all(|l| l.kind != LineKind::Version));
        t.toggle(bitmap);
        let v: Vec<_> = t
            .visible_lines()
            .iter()
            .filter(|l| l.kind == LineKind::Version)
            .map(|l| l.label.clone())
            .collect();
        assert_eq!(v, ["base", "v1", "v2"]);
    }

    #[test]
    fn the_same_filter_and_revision_build_once() {
        let mut t = sample();
        t.set_filter("rifle");
        t.visible_lines();
        t.set_open("tags/objects", false);
        t.visible_lines();
        t.set_filter("  RIFLE ");
        t.visible_lines();
        assert_eq!(t.filter_builds(), 1);
        t.set_filter("smg");
        t.visible_lines();
        assert_eq!(t.filter_builds(), 2);
        // The same listing revision keeps the cache; a new one drops it.
        let rows = t.rows().to_vec();
        t.set_listing(rows.clone(), 1);
        t.visible_lines();
        assert_eq!(t.filter_builds(), 2);
        t.set_listing(rows, 2);
        t.visible_lines();
        assert_eq!(t.filter_builds(), 3);
    }

    #[test]
    fn describe_answers_folders_and_rows() {
        let mut t = sample();
        let v = t.describe("", 1).unwrap();
        assert_eq!(v["folders"].as_array().unwrap().len(), 5);
        let v = t.describe("tags/objects/weapons/rifle/battle_rifle", 1).unwrap();
        assert_eq!(v["rows"].as_array().unwrap().len(), 3);
        assert_eq!(v["rows"][0]["versions"], 3);
        let v = t.describe("tags", 2).unwrap();
        assert_eq!(v["folders"].as_array().unwrap().len(), 4);
        assert!(t.describe("nope", 1).is_err());
    }
}
