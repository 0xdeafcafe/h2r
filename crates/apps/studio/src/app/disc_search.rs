//! A Disc tag is one map's instance of a tag. Equal paths or datums in two
//! levels can have different fields, references and names.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use super::{App, assets, disc::open_map_name, tag_api, tag_doc::TagDoc};

mod query;
mod refs;
pub use query::{Query, letters};
use refs::{Graph, GraphJob};
pub use refs::{Reference, Relations};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grouping {
    #[default]
    Folders,
    Kind,
    Level,
    UsedBy,
}

impl Grouping {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Folders => "folders",
            Self::Kind => "kind",
            Self::Level => "level",
            Self::UsedBy => "used_by",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = if s == "used-by" { "used_by" } else { s };
        [Self::Folders, Self::Kind, Self::Level, Self::UsedBy]
            .into_iter()
            .find(|g| g.as_str() == s)
    }
}

#[derive(Clone, Debug)]
pub struct DiscTag {
    pub map: String,
    pub tag: u32,
    pub name: String,
    pub group: String,
    pub path: String,
    has_payload: bool,
    /// Of all of it that is searched ([`query::letters`]).
    pub letters: u64,
}

pub fn map_names(app: &App) -> Vec<String> {
    let mut maps = app.maps().to_vec();
    for name in [open_map_name(app), app.browsing()].into_iter().flatten() {
        if !maps.iter().any(|m| m.eq_ignore_ascii_case(name)) {
            maps.push(name.to_owned());
        }
    }
    maps
}

pub(super) fn live_doc<'a>(app: &'a App, map: &str) -> Option<&'a TagDoc> {
    if app
        .browsing()
        .is_some_and(|name| name.eq_ignore_ascii_case(map))
    {
        return Some(app.shown_tags());
    }
    (open_map_name(app).is_some_and(|name| name.eq_ignore_ascii_case(map))
        && app.tags.is_open()
        && app.tags.for_rev == Some(app.session.world_rev()))
    .then_some(&app.tags)
}

/// An edited document captured for a worker, or a location it can open
/// itself. One map is decoded at a time.
pub(super) enum DocInput {
    Snapshot(Box<TagDoc>),
    Source(Result<scenario_edit::MapSource, String>),
}

impl DocInput {
    pub(super) fn capture(app: &App, map: &str) -> Self {
        if let Some(doc) = live_doc(app, map) {
            return Self::Snapshot(Box::new(doc.search_snapshot()));
        }
        Self::Source(Self::source(app, map))
    }

    fn source(app: &App, map: &str) -> Result<scenario_edit::MapSource, String> {
        if open_map_name(app).is_some_and(|name| name.eq_ignore_ascii_case(map))
            && let Some(source) = app.session.source()
        {
            return Ok(source.clone());
        }
        let source = app.source().ok_or("Open a map source first")?;
        let (file, region) = source.location(map).map_err(|e| e.to_string())?;
        Ok(scenario_edit::MapSource::region(file, region))
    }

    pub(super) fn open(
        self,
        registry: &'static tags::registry::Registry,
    ) -> Result<Box<TagDoc>, String> {
        match self {
            Self::Snapshot(doc) => Ok(doc),
            Self::Source(source) => {
                let mut reader = source?.open().map_err(|e| e.to_string())?;
                let mut doc = TagDoc::new(registry);
                doc.load(&mut reader).map_err(|e| e.to_string())?;
                Ok(Box::new(doc))
            }
        }
    }
}

/// Loaded edits take precedence. Other maps occupy memory only for this visit.
pub fn with_doc<T>(app: &App, map: &str, visit: impl FnOnce(&TagDoc) -> T) -> Result<T, String> {
    if let Some(doc) = live_doc(app, map) {
        return Ok(visit(doc));
    }
    let input = DocInput::Source(DocInput::source(app, map));
    let doc = input
        .open(app.tags.registry())
        .map_err(|e| format!("{map}: {e}"))?;
    Ok(visit(&doc))
}

/// The letters of all a search reads of a tag.
pub(super) fn letters_of(name: &str, path: &str, group: &str) -> u64 {
    [name, path, group].into_iter().fold(0, |bits, text| bits | letters(text))
}

fn live_rows(doc: &TagDoc, map: &str) -> Vec<DiscTag> {
    doc.tags()
        .iter()
        .map(|t| {
            let (group, name) = (super::kinds::group_id(t.group), tag_api::display_name(doc, t.id));
            DiscTag {
                map: map.into(),
                tag: t.id.0,
                letters: letters_of(&name, &t.name, &group),
                path: t.name.clone(),
                has_payload: t.size > 0,
                group,
                name,
            }
        })
        .collect()
}

fn read_rows(app: &App, map: &str) -> Result<Vec<DiscTag>, String> {
    if let Some(doc) = live_doc(app, map) {
        return Ok(live_rows(doc, map));
    }
    if open_map_name(app).is_some_and(|name| name.eq_ignore_ascii_case(map)) {
        return with_doc(app, map, |doc| live_rows(doc, map));
    }
    let mut opened = app
        .source()
        .ok_or("Open a map source first")?
        .open_map(map)
        .map_err(|e| format!("{map}: {e}"))?;
    named_rows(&mut opened, map, app.tags.registry())
}

/// The command worker reads names without loading every map's payload.
pub(super) fn command_rows(input: DocInput, map: &str, registry: &'static tags::registry::Registry) -> Result<Vec<DiscTag>, String> {
    match input {
        DocInput::Snapshot(doc) => Ok(live_rows(&doc, map)),
        DocInput::Source(source) => {
            let mut reader = source?.open().map_err(|e| e.to_string())?;
            named_rows(&mut reader, map, registry)
        }
    }
}

fn named_rows<R: std::io::Read + std::io::Seek>(opened: &mut map::Map<R>, map: &str, registry: &'static tags::registry::Registry) -> Result<Vec<DiscTag>, String> {
    // Named maps only need the tag index. Stripped maps can still have names
    // in their fields and string tables.
    if opened
        .tags()
        .iter()
        .any(|t| t.name.as_deref().and_then(tag_api::path_leaf).is_none())
    {
        let mut doc = TagDoc::new(registry);
        doc.load(opened).map_err(|e| format!("{map}: {e}"))?;
        return Ok(live_rows(&doc, map));
    }
    Ok(opened
        .tags()
        .iter()
        .map(|t| {
            let path = t.name.as_deref().unwrap_or_default();
            let (group, name) = (super::kinds::group_id(t.group), tag_api::path_name(path, t.group));
            DiscTag {
                map: map.into(),
                tag: t.id.0,
                letters: letters_of(&name, path, &group),
                path: path.into(),
                has_payload: t.location.is_some_and(|l| l.size > 0),
                group,
                name,
            }
        })
        .collect())
}

#[derive(Default)]
pub struct DiscIndex {
    pub rows: Vec<DiscTag>,
    pub generation: u64,
    pub problems: Vec<String>,
    /// Salted datums are local to a map, including the shared caches.
    by_map: HashMap<String, Arc<HashMap<u32, usize>>>,
    graphs: RefCell<HashMap<String, Result<Arc<Graph>, String>>>,
    worker: RefCell<Option<GraphJob>>,
}

impl DiscIndex {
    fn build(app: &App, generation: u64) -> Self {
        let mut index = Self {
            generation,
            ..Self::default()
        };
        for map in map_names(app) {
            match read_rows(app, &map) {
                Ok(rows) => {
                    let mut lookup = HashMap::with_capacity(rows.len());
                    for row in rows {
                        lookup.insert(row.tag, index.rows.len());
                        index.rows.push(row);
                    }
                    index
                        .by_map
                        .insert(map.to_ascii_lowercase(), Arc::new(lookup));
                }
                Err(message) => index.problems.push(message),
            }
        }
        index
    }

    pub fn row_for(&self, map: &str, tag: u32) -> Option<usize> {
        self.by_map
            .get(&map.to_ascii_lowercase())?
            .get(&tag)
            .copied()
    }

    /// Resolve a shared-cache entry by path and kind. Its datum belongs to
    /// the cache and need not match the referring map's datum.
    pub fn data_home(
        &self,
        app: &App,
        map: &str,
        entry: &super::tag_doc::TagEntry,
    ) -> Result<map::TagId, String> {
        let group = super::kinds::group_id(entry.group);
        if let Some(rows) = self.by_map.get(&map.to_ascii_lowercase()) {
            return rows
                .values()
                .filter_map(|&i| self.rows.get(i))
                .find(|row| row.has_payload && row.group == group && row.path == entry.name)
                .map(|row| map::TagId(row.tag))
                .ok_or_else(|| format!("Tag data is missing from {map}"));
        }
        // A loose map can name a sibling cache outside its source list.
        with_doc(app, map, |doc| {
            doc.tags()
                .iter()
                .find(|t| t.group == entry.group && t.name == entry.name && t.size > 0)
                .map(|t| t.id)
        })?
        .ok_or_else(|| format!("Tag data is missing from {map}"))
    }

    /// Ranked rows; ties follow their map and tag-table order.
    pub fn search(&self, text: &str, any: bool) -> Vec<usize> {
        if text.trim().is_empty() {
            return (0..self.rows.len()).collect();
        }
        let q = Query::parse(text, any);
        let mut hits = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, t)| q.may_find(t.letters))
            .filter_map(|(i, t)| {
                q.score(&t.name, &t.path, &t.group, &t.map)
                    .map(|s| (std::cmp::Reverse(s), i))
            })
            .collect::<Vec<_>>();
        hits.sort_unstable();
        hits.into_iter().map(|(_, i)| i).collect()
    }

    pub fn references(&self, app: &App, row: usize) -> Result<Relations, String> {
        let map = &self.rows.get(row).ok_or("Unknown Disc tag")?.map;
        let graph = self.graph(app, map)?;
        Ok(Relations {
            uses: graph.outgoing.get(&row).cloned().unwrap_or_default(),
            used_by: graph.incoming.get(&row).cloned().unwrap_or_default(),
            incomplete: graph.incomplete,
        })
    }

    pub fn groups(
        &self,
        app: &App,
        hits: &[usize],
        grouping: Grouping,
    ) -> Result<BTreeMap<String, Vec<usize>>, String> {
        let mut groups = BTreeMap::<String, Vec<usize>>::new();
        let mut referrers: HashMap<usize, Vec<usize>> = HashMap::new();
        for &i in hits {
            let row = self.rows.get(i).ok_or("Unknown Disc tag")?;
            let key = match grouping {
                Grouping::Folders => row
                    .path
                    .rsplit_once(['/', '\\'])
                    .map_or_else(String::new, |(dir, _)| dir.replace('/', "\\")),
                Grouping::Kind => {
                    let kind = assets::kind_of(&row.group);
                    if kind == "Other" {
                        row.group.clone()
                    } else {
                        kind.to_owned()
                    }
                }
                Grouping::Level => row.map.clone(),
                Grouping::UsedBy => {
                    let graph = self.graph(app, &row.map)?;
                    let mut has_owner = false;
                    for link in graph.incoming.get(&i).into_iter().flatten() {
                        if link.row == i {
                            continue;
                        }
                        let children = referrers.entry(link.row).or_default();
                        if children.last() != Some(&i) {
                            children.push(i);
                        }
                        has_owner = true;
                    }
                    if has_owner {
                        continue;
                    }
                    if graph.incomplete {
                        "No known uses".into()
                    } else {
                        "Unreferenced".into()
                    }
                }
            };
            groups.entry(key).or_default().push(i);
        }
        for (owner, children) in referrers {
            let owner = &self.rows[owner];
            let label = format!(
                "{} [{}] · {} · {}",
                owner.name, owner.group, owner.map, owner.path
            );
            groups.entry(label).or_default().extend(children);
        }
        Ok(groups)
    }

    /// Maps whose reference walker hit a limit. A tag without an incoming
    /// edge in one of these maps means no *known* use.
    pub fn incomplete_maps(&self) -> Vec<String> {
        let mut maps: Vec<_> = self
            .graphs
            .borrow()
            .iter()
            .filter(|(_, graph)| graph.as_ref().is_ok_and(|g| g.incomplete))
            .map(|(name, _)| name.clone())
            .collect();
        maps.sort();
        maps
    }

    pub fn unreferenced(&self, app: &App, hits: &[usize]) -> Result<Vec<usize>, String> {
        let mut out = Vec::new();
        for &i in hits {
            let row = self.rows.get(i).ok_or("Unknown Disc tag")?;
            let graph = self.graph(app, &row.map)?;

            if !graph
                .incoming
                .get(&i)
                .into_iter()
                .flatten()
                .any(|r| r.row != i)
            {
                out.push(i);
            }
        }
        Ok(out)
    }
}

/// Reuse the disc's map indexes between frames, and invalidate only the
/// current map's labels/edges when it is edited.
#[derive(Default)]
pub struct DiscCache {
    source: Option<PathBuf>,
    maps: Vec<String>,
    world: Option<u64>,
    revision: (u64, u64),
    index: DiscIndex,
}

impl DiscCache {
    pub fn invalidate(&mut self) {
        self.world = None;
        self.index.worker.get_mut().take();
    }

    pub fn index(&mut self, app: &App) -> &DiscIndex {
        let world = app.session.world_rev();
        let source = app.source().map(|s| s.path());
        let maps = map_names(app);
        let revision = (app.tags.rev(), app.session.markers_rev());
        if self.world != Some(world) || self.source.as_deref() != source || maps != self.maps {
            self.index = DiscIndex::build(app, self.index.generation.wrapping_add(1));
            self.world = Some(world);
            self.source = source.map(|s| s.to_owned());
            self.maps = maps;
        } else if self.revision != revision
            && let Some(map) = open_map_name(app)
        {
            if self.revision.0 != revision.0
                && let Some(doc) = live_doc(app, map)
            {
                for entry in doc.tags() {
                    if let Some(i) = self.index.row_for(map, entry.id.0) {
                        let row = &mut self.index.rows[i];
                        row.name = tag_api::display_name(doc, entry.id);
                        row.letters = letters_of(&row.name, &row.path, &row.group);
                    }
                }
            }
            if self
                .index
                .worker
                .get_mut()
                .as_ref()
                .is_some_and(|job| job.map.eq_ignore_ascii_case(map))
            {
                self.index.worker.get_mut().take();
            }
            self.index
                .graphs
                .get_mut()
                .retain(|m, _| !m.eq_ignore_ascii_case(map));
            self.index.generation = self.index.generation.wrapping_add(1);
        }
        self.revision = revision;
        &self.index
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Action, shell_tests::Temp, tag_tests};
    use scenario_edit::fixture;
    use serde_json::Value;

    #[test]
    fn identical_datums_are_map_local_in_folders_levels_and_references() {
        let temp = Temp::new("disc-map-local");
        let (mut app, _, bytes) = tag_tests::app(&temp.0);
        std::fs::write(temp.0.join("second.map"), bytes).unwrap();
        app.dispatch(Action::OpenSource(temp.0.clone()));
        let mut cache = DiscCache::default();
        let index = cache.index(&app);
        assert!(index.problems.is_empty(), "{:?}", index.problems);
        let weapon = tag_tests::weap_id().0;
        let first = index.row_for("example", weapon).unwrap();
        let second = index.row_for("second", weapon).unwrap();
        assert_ne!(first, second);
        assert_eq!(index.search("group:weap in:SeCoNd blstr", false), [second]);
        let levels = index
            .groups(&app, &[first, second], Grouping::Level)
            .unwrap();
        assert_eq!(levels["example"], [first]);
        assert_eq!(levels["second"], [second]);
        let folders = index
            .groups(&app, &[first, second], Grouping::Folders)
            .unwrap();
        assert_eq!(folders["objects\\test"], [first, second]);
        let kit = index.row_for("second", fixture::id(3).0).unwrap();
        let back = index.references(&app, kit).unwrap().used_by;
        assert!(
            back.iter()
                .any(|e| e.row == second && e.focus() == Some("parts[0].item"))
        );
        assert!(back.iter().all(|e| index.rows[e.row].map == "second"));
        assert!(index.unreferenced(&app, &[kit]).unwrap().is_empty());
    }

    #[test]
    fn an_api_read_joins_the_ui_scan_and_an_edit_discards_its_old_generation() {
        let temp = Temp::new("disc-worker");
        let (mut app, _, _) = tag_tests::app(&temp.0);
        let mut cache = DiscCache::default();
        let index = cache.index(&app);
        let weapon = tag_tests::weap_id();
        let owner = index.row_for("example", weapon.0).unwrap();
        let kit = index.row_for("example", fixture::id(3).0).unwrap();
        assert_eq!(
            index.prepare_graphs(&app, &[owner, kit]).unwrap(),
            Some((0, 1))
        );
        assert!(
            index
                .references(&app, kit)
                .unwrap()
                .used_by
                .iter()
                .any(|r| r.row == owner)
        );
        assert_eq!(index.prepare_graphs(&app, &[owner, kit]).unwrap(), None);
        cache.invalidate();
        let index = cache.index(&app);
        let generation = index.generation;
        assert_eq!(index.prepare_graphs(&app, &[kit]).unwrap(), Some((0, 1)));
        let clear = tag_api::set_field(&app.tags, weapon, "parts[0].item", &Value::Null).unwrap();
        app.dispatch(Action::Tag(clear));
        let index = cache.index(&app);
        assert!(index.generation > generation);
        assert!(index.worker.borrow().is_none());
        assert!(
            !index
                .references(&app, kit)
                .unwrap()
                .used_by
                .iter()
                .any(|r| r.row == owner)
        );
    }

    #[test]
    fn reference_edit_invalidates_the_cached_used_by_list() {
        let temp = Temp::new("disc-edit");
        let (mut app, _, _) = tag_tests::app(&temp.0);
        let mut cache = DiscCache::default();
        let index = cache.index(&app);
        let weapon = tag_tests::weap_id();
        let owner = index.row_for("example", weapon.0).unwrap();
        let target = index.row_for("example", fixture::id(3).0).unwrap();
        let refers = |index: &DiscIndex, app: &App| {
            index
                .references(app, target)
                .unwrap()
                .used_by
                .iter()
                .any(|link| link.row == owner)
        };
        assert!(refers(index, &app));
        let clear = tag_api::set_field(&app.tags, weapon, "parts[0].item", &Value::Null).unwrap();
        app.dispatch(Action::Tag(clear));
        assert!(!refers(cache.index(&app), &app));
    }
}
