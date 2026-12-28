//! What a package's page and the Changes page show and have picked
//! (docs/apps/studio/design/package.md, docs/apps/studio/design/changes.md),
//! which `change.page` reads and sets too: the package, which of its views,
//! what it is narrowed to, the changes picked and the entry of the history
//! that is open.
//!
//! The changes are read from the package's files once, and again when a
//! package, the tag tree or the open level changes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use ::workspace::journal::{self, Change};
use ::workspace::patches::Patch;

use super::changes_disc::{DiscKey, DiscView};
use super::changes_history::{DiffRow, Entry, levels};
use super::changes_rows::{ItemRow, RowKey};
use super::field_addr::FieldPath;
use super::graph::Address;
use super::navigation::NavAction;
use super::past::Filter;
use super::patch_store::{PatchRow, SCRATCH, SCRATCH_LABEL, block_words, value_words, what_words};
use super::Action;
use super::shell::LinkPage;
use crate::App;

/// The page's lens on one entry of the history.
const LENS: &str = "change/";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Changes,
    /// Of the Changes page alone.
    History,
    Levels,
    /// What the package is made of. Of its own page alone.
    Files,
    Sharing,
}

impl View {
    pub const ALL: [View; 5] = [View::Changes, View::History, View::Levels, View::Files, View::Sharing];

    pub fn word(self) -> &'static str {
        match self {
            View::Changes => "changes",
            View::History => "history",
            View::Levels => "levels",
            View::Files => "files",
            View::Sharing => "sharing",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.word() == word)
    }
}

/// Whose changes the history lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Anyone,
    You,
    Agents,
}

impl By {
    pub const ALL: [By; 3] = [By::Anyone, By::You, By::Agents];

    pub fn word(self) -> &'static str {
        match self {
            By::Anyone => "anyone",
            By::You => "you",
            By::Agents => "agents",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.word() == word)
    }

    fn keeps(self, by: &str) -> bool {
        match self {
            By::Anyone => true,
            By::You => by == journal::OWNER,
            By::Agents => by != journal::OWNER,
        }
    }
}

/// A field, a list or a whole tag that a change sets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// The field in words, and its path; none for what is no field.
    pub words: String,
    pub path: Option<String>,
    /// The game's value, where the change names it.
    pub game: Option<String>,
    pub package: Option<String>,
}

/// A field that another package that is on sets too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    pub field: String,
    /// The other package's name.
    pub package: String,
    /// This package's value is the one the game gets.
    pub wins: bool,
}

/// A change of a tag, as the package holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub row: PatchRow,
    /// The levels it is for, in words.
    pub levels: String,
    /// What it sets, one or more.
    pub lines: Vec<Line>,
    pub over: Vec<Over>,
    /// The levels it is for that do not take it, each with why.
    pub skipped: Vec<(String, String)>,
}

impl Saved {
    pub fn key(&self) -> RowKey {
        RowKey::Patch(self.row.id.clone())
    }

    /// Another package's value is used in place of one of its own.
    pub fn beaten(&self) -> bool {
        self.over.iter().any(|o| !o.wins)
    }

    fn has(&self, needle: &str) -> bool {
        let row = &self.row;
        let lines = self.lines.iter().flat_map(|l| [Some(&l.words), l.path.as_ref(), l.game.as_ref(), l.package.as_ref()]);
        let own = [Some(&row.id), row.label.as_ref(), Some(&self.levels)];
        own.into_iter().chain(lines).flatten().any(|w| w.to_lowercase().contains(needle))
    }
}

/// A tag, and every change the package makes to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// `<group>:<path>`.
    pub tag: String,
    pub group: Option<map::FourCC>,
    pub name: String,
    pub saved: Vec<Saved>,
}

impl Part {
    pub fn on(&self) -> bool {
        self.saved.iter().any(|s| s.row.on)
    }

    pub fn keys(&self) -> Vec<RowKey> {
        self.saved.iter().map(Saved::key).collect()
    }
}

/// What a package holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub parts: Vec<Part>,
    /// The items no change of a tag makes: files, scripts, sounds.
    pub items: Vec<ItemRow>,
    pub error: Option<String>,
}

impl Held {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.items.is_empty()
    }

    pub fn keys(&self) -> Vec<RowKey> {
        self.parts.iter().flat_map(Part::keys).chain(self.items.iter().map(|i| i.key.clone())).collect()
    }

    /// The change `key`, and the tag it is of.
    pub fn saved(&self, key: &RowKey) -> Option<(&Part, &Saved)> {
        let RowKey::Patch(id) = key else { return None };
        self.parts.iter().find_map(|p| p.saved.iter().find(|s| s.row.id == *id).map(|s| (p, s)))
    }

    pub fn item(&self, key: &RowKey) -> Option<&ItemRow> {
        self.items.iter().find(|i| i.key == *key)
    }

    /// Those with `find` in them. A tag whose own name has it keeps all of
    /// its changes.
    pub fn found(&self, find: &str) -> Held {
        let needle = find.trim().to_lowercase();
        if needle.is_empty() {
            return self.clone();
        }
        let part = |p: &Part| {
            let whole = p.name.to_lowercase().contains(&needle) || p.tag.to_lowercase().contains(&needle);
            let saved: Vec<Saved> = p.saved.iter().filter(|s| whole || s.has(&needle)).cloned().collect();
            (!saved.is_empty()).then(|| Part { saved, ..p.clone() })
        };
        let item = |i: &&ItemRow| [&i.name, &i.kind, &i.maps].iter().any(|w| w.to_lowercase().contains(&needle));
        Held { parts: self.parts.iter().filter_map(part).collect(), items: self.items.iter().filter(item).cloned().collect(), error: self.error.clone() }
    }
}

/// The page's state (module docs).
#[derive(Default)]
pub struct ChangesPage {
    /// The package shown; the one saves go to when none was picked.
    shown: Option<String>,
    pub view: View,
    /// The changes are rows of a table, and not cards.
    pub list: bool,
    /// The thing whose card was pressed last (`Holds::front`).
    pub thing: Option<String>,
    pub find: String,
    pub by: By,
    picked: BTreeSet<RowKey>,
    lead: Option<RowKey>,
    /// Where Shift has picked to from the lead.
    reached: Option<RowKey>,
    /// The entry of the history that is open.
    pub entry: Option<String>,
    /// Counts up when something asks for the lead or the entry to be seen.
    pub sought: u64,
    /// The address and lens followed last.
    at: Option<(String, String)>,
    held: Option<(DiscKey, Arc<Held>)>,
    history: Option<(DiscKey, Arc<Result<Vec<Entry>, String>>)>,
    disc: Option<(DiscKey, Arc<Result<DiscView, String>>)>,
    diff: Option<(DiscKey, String, Arc<Vec<DiffRow>>)>,
}

impl ChangesPage {
    /// The change the page is about: the last one picked.
    pub fn lead(&self) -> Option<&RowKey> {
        self.lead.as_ref()
    }

    /// Where the arrows go on from.
    pub fn reached(&self) -> Option<&RowKey> {
        self.reached.as_ref().or(self.lead.as_ref())
    }

    pub fn picked(&self) -> &BTreeSet<RowKey> {
        &self.picked
    }

    pub fn is_picked(&self, key: &RowKey) -> bool {
        self.picked.contains(key)
    }

    /// Pick `key` alone, or none.
    pub fn pick(&mut self, key: Option<RowKey>) {
        self.picked = key.iter().cloned().collect();
        self.lead = key;
        self.reached = None;
    }

    /// Pick all of `keys` and no other: the changes of one thing.
    pub fn pick_set(&mut self, keys: &[RowKey]) {
        self.pick(keys.first().cloned());
        self.picked.extend(keys.iter().cloned());
    }

    /// Pick all of `keys` as well, or no longer where they all are.
    pub fn pick_set_also(&mut self, keys: &[RowKey]) {
        let all = keys.iter().all(|k| self.picked.contains(k));
        for key in keys.iter().filter(|k| all == self.picked.contains(*k)).cloned().collect::<Vec<_>>() {
            self.pick_also(key);
        }
    }

    /// Pick `key` as well, or no longer.
    pub fn pick_also(&mut self, key: RowKey) {
        self.reached = None;
        if self.picked.remove(&key) {
            if self.lead.as_ref() == Some(&key) {
                self.lead = self.picked.last().cloned();
            }
        } else {
            self.picked.insert(key.clone());
            self.lead = Some(key);
        }
    }

    /// Pick every one from the last one picked to `key`, as `all` has them,
    /// and no other.
    pub fn pick_to(&mut self, key: RowKey, all: &[RowKey]) {
        let at = |k: &RowKey| all.iter().position(|a| a == k);
        match (self.lead.as_ref().and_then(at), at(&key)) {
            (Some(from), Some(to)) => {
                self.picked = all[from.min(to)..=from.max(to)].iter().cloned().collect();
                self.reached = Some(key);
            }
            _ => self.pick(Some(key)),
        }
    }

    pub fn pick_all(&mut self, all: &[RowKey]) {
        self.picked = all.iter().cloned().collect();
        self.reached = None;
        if self.lead.as_ref().is_none_or(|l| !self.picked.contains(l)) {
            self.lead = all.first().cloned();
        }
    }

    /// What was picked and is not there any more is not picked.
    fn settle(&mut self, held: &Held) {
        let there: BTreeSet<RowKey> = held.keys().into_iter().collect();
        self.picked.retain(|k| there.contains(k));
        self.lead = self.lead.take().filter(|l| self.picked.contains(l)).or_else(|| self.picked.first().cloned());
        self.reached = self.reached.take().filter(|r| self.picked.contains(r));
    }

    fn show(&mut self, id: &str) {
        if self.shown.as_deref() != Some(id) {
            self.shown = Some(id.to_owned());
            self.pick(None);
            self.entry = None;
            self.thing = None;
        }
    }
}

/// What change `p` sets, in words.
fn lines_of(p: &Patch) -> Vec<Line> {
    if p.set.is_empty() && p.block.is_empty() {
        return vec![Line { words: what_words(p), ..Line::default() }];
    }
    let set = p.set.iter().map(|l| Line {
        words: FieldPath::new(l.path.as_str()).words(),
        path: Some(l.path.clone()),
        game: l.from.as_ref().map(value_words),
        package: Some(value_words(&l.value)),
    });
    let block = p.block.iter().map(|l| {
        let (words, what) = block_words(l);
        Line { words, path: Some(l.path.clone()), game: None, package: Some(what) }
    });
    set.chain(block).collect()
}

impl App {
    /// Show what the address in front asks for: its package, and the entry
    /// of the history its lens names. Each is followed once.
    pub fn changes_follow(&mut self) {
        let Some(link) = self.frame.chain.current() else { return };
        let Address::Other { kind, rest } = &link.address else { return };
        if kind != "pkg" {
            return;
        }
        let at = (rest.clone(), link.lens.clone());
        if self.changes_page.at.as_ref() == Some(&at) {
            return;
        }
        if self.changes_listed(&at.0) {
            self.changes_page.show(&at.0);
        }
        if let Some(id) = at.1.strip_prefix(LENS) {
            self.changes_enter(id);
        }
        self.changes_page.at = Some(at);
    }

    /// Whether `id` is a package there is. Unsorted is always one.
    fn changes_listed(&self, id: &str) -> bool {
        id == SCRATCH || self.package_set().listed.iter().any(|l| l.id == id)
    }

    /// The package the page shows.
    pub fn changes_package(&self) -> String {
        let shown = self.changes_page.shown.clone().filter(|id| self.changes_listed(id));
        shown.unwrap_or_else(|| self.working_summary().id)
    }

    /// Whether the package's changes are files here, and not the game's own.
    pub fn changes_local(&self, id: &str) -> bool {
        id == SCRATCH || self.package_set().listed.iter().any(|l| l.id == id && l.dir.is_some())
    }

    /// What a package is called, the game's own too.
    pub fn changes_name(&self, id: &str) -> String {
        if id == SCRATCH {
            return SCRATCH_LABEL.to_owned();
        }
        let set = self.package_set();
        let name = set.listed.iter().find(|l| l.id == id).map(|l| l.name.clone());
        name.filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_owned())
    }

    /// Show package `id` on the page. The address in front names it from
    /// here on, so that coming back to the page finds it.
    pub fn changes_show(&mut self, id: &str) -> Result<(), String> {
        if !self.changes_listed(id) {
            return Err(format!("no package {id:?}"));
        }
        self.changes_page.show(id);
        if let Some(link) = self.frame.chain.cursor.and_then(|c| self.frame.chain.links.get_mut(c))
            && let Address::Other { kind, rest } = &mut link.address
            && kind == "pkg"
        {
            *rest = id.to_owned();
            link.lens = "primary".into();
            self.changes_page.at = Some((rest.clone(), link.lens.clone()));
        }
        Ok(())
    }

    /// Show package `id`, whose own page is in front. The Changes page has
    /// the package of its address again when it is gone back to.
    pub fn changes_host(&mut self, id: &str) {
        if self.changes_page.shown.as_deref() != Some(id) {
            self.changes_page.show(id);
            self.changes_page.at = None;
        }
    }

    /// The thing of the shown package that is looked at, by its place among
    /// them.
    pub fn changes_front(&self) -> Option<usize> {
        self.past.holds.front(self.changes_page.lead(), self.changes_page.thing.as_deref())
    }

    /// Show what was done to package `id` in History.
    pub fn changes_past(&mut self, id: &str) {
        self.open_tool_page(LinkPage::History);
        self.past.page.filter = Filter { package: Some(self.changes_name(id)), ..Filter::default() };
    }

    /// Open entry `id` of the shown package's history.
    pub fn changes_enter(&mut self, id: &str) {
        let page = &mut self.changes_page;
        (page.view, page.by) = (View::History, By::Anyone);
        page.find.clear();
        page.entry = Some(id.to_owned());
        page.sought += 1;
    }

    /// Open entry `change` of package `package`'s history on the page.
    pub fn open_change(&mut self, package: &str, change: &str) {
        self.changes_page.at = None;
        self.hop_to(Address::Other { kind: "pkg".into(), rest: package.into() }, &format!("{LENS}{change}"));
        self.changes_follow();
    }

    /// What the shown package holds.
    pub fn changes_held(&mut self) -> Arc<Held> {
        let pkg = self.changes_package();
        let key = self.against_disc_key(&pkg);
        if let Some((_, held)) = self.changes_page.held.as_ref().filter(|(k, _)| *k == key) {
            return Arc::clone(held);
        }
        let held = Arc::new(self.read_held(&pkg));
        self.changes_page.settle(&held);
        self.changes_page.held = Some((key, Arc::clone(&held)));
        held
    }

    fn read_held(&mut self, pkg: &str) -> Held {
        if !self.changes_local(pkg) {
            return Held::default();
        }
        let rows = self.package_rows(pkg);
        let list: BTreeMap<String, Patch> = self.patches_read(pkg).unwrap_or_default().into_iter().map(|p| (p.id.clone(), p)).collect();
        let mut over: BTreeMap<String, Vec<Over>> = BTreeMap::new();
        for o in self.stack_overrides() {
            let (wins, mine, other) = match (o.winner.0 == pkg, o.loser.0 == pkg) {
                (true, _) => (true, o.winner.1, o.loser.0),
                (_, true) => (false, o.loser.1, o.winner.0),
                _ => continue,
            };
            let field = FieldPath::new(o.path.as_str()).words();
            over.entry(mine).or_default().push(Over { field, package: self.package_name(&other), wins });
        }
        let mut skipped: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        if let Ok(view) = &*self.changes_disc() {
            for (map, s) in view.maps.iter().flat_map(|m| m.skipped.iter().map(move |s| (&m.map, s))) {
                skipped.entry(s.patch.clone()).or_default().push((map.clone(), s.why.clone()));
            }
        }
        let mut saved = |row: PatchRow| {
            let patch = list.get(&row.id);
            Saved {
                levels: patch.map_or_else(|| row.reach.clone(), |p| levels(&p.maps, |map| self.name_of_map(map))),
                lines: patch.map(lines_of).unwrap_or_default(),
                over: over.remove(&row.id).unwrap_or_default(),
                skipped: skipped.remove(&row.id).unwrap_or_default(),
                row,
            }
        };
        let part = |g: super::changes_rows::TagGroup| Part { tag: g.tag, group: g.group, name: g.name, saved: g.patches.into_iter().map(&mut saved).collect() };
        Held { parts: rows.groups.into_iter().map(part).collect(), items: rows.items, error: rows.error }
    }

    /// The whole journal of the shown package, the newest first.
    pub fn changes_history(&mut self) -> Arc<Result<Vec<Entry>, String>> {
        let pkg = self.changes_package();
        let key = self.against_disc_key(&pkg);
        if let Some((_, all)) = self.changes_page.history.as_ref().filter(|(k, _)| *k == key) {
            return Arc::clone(all);
        }
        let all = Arc::new(if self.changes_local(&pkg) { self.history_of(&pkg) } else { Ok(Vec::new()) });
        self.changes_page.history = Some((key, Arc::clone(&all)));
        all
    }

    /// The entries the page lists, by their place in the history: those of
    /// the author and with the words it is narrowed to.
    pub fn changes_entries(&mut self) -> Vec<usize> {
        let all = self.changes_history();
        let (by, needle) = (self.changes_page.by, self.changes_page.find.trim().to_lowercase());
        let has = |e: &Entry| {
            let c = &e.change;
            [&c.name, &c.id, &c.by, &e.levels].iter().any(|w| w.to_lowercase().contains(&needle)) || c.rows.iter().any(|r| r.what().to_lowercase().contains(&needle))
        };
        let shown = |e: &Entry| by.keeps(&e.change.by) && (needle.is_empty() || has(e));
        all.iter().flatten().enumerate().filter(|(_, e)| shown(e)).map(|(n, _)| n).collect()
    }

    /// The entry of the history that is open.
    pub fn changes_entry(&mut self) -> Option<Entry> {
        let id = self.changes_page.entry.clone()?;
        self.changes_history().iter().flatten().find(|e| e.change.id == id).cloned()
    }

    /// What `change` of the shown package did, row by row.
    pub fn changes_diff(&mut self, change: &Change) -> Arc<Vec<DiffRow>> {
        let pkg = self.changes_package();
        let key = self.against_disc_key(&pkg);
        if let Some((.., rows)) = self.changes_page.diff.as_ref().filter(|(k, id, _)| *k == key && *id == change.id) {
            return Arc::clone(rows);
        }
        let rows = Arc::new(self.diff_of(&pkg, change));
        self.changes_page.diff = Some((key, change.id.clone(), Arc::clone(&rows)));
        rows
    }

    /// The shown package against the game, level by level.
    pub fn changes_disc(&mut self) -> Arc<Result<DiscView, String>> {
        let pkg = self.changes_package();
        let key = self.against_disc_key(&pkg);
        if let Some((_, view)) = self.changes_page.disc.as_ref().filter(|(k, _)| *k == key) {
            return Arc::clone(view);
        }
        let view = Arc::new(if self.changes_local(&pkg) { self.package_against_disc(&pkg) } else { Ok(DiscView::default()) });
        self.changes_page.disc = Some((key, Arc::clone(&view)));
        view
    }

    /// Whether the running game waits for a reload before it has `key`.
    pub fn changes_waits(&self, pkg: &str, key: &RowKey) -> bool {
        let RowKey::Patch(id) = key else { return false };
        // No game runs beside the browser's page.
        cfg!(feature = "native") && self.patch_state.waiting.contains_key(&(pkg.to_owned(), id.clone()))
    }

    /// What opens `key` of the shown package where it is edited: its tag, on
    /// its field when the open level has the tag, or its file.
    pub fn changes_opens(&mut self, key: &RowKey) -> Vec<Action> {
        let pkg = self.changes_package();
        let held = self.changes_held();
        let Some((part, saved)) = held.saved(key) else {
            let item = self.item_index(&pkg, key);
            return item.map(|n| Action::OpenAsset { asset: format!("item:{pkg}:{n}"), map: None }).into_iter().collect();
        };
        // One level's change opens on that level when another one is open.
        let names = self.patches_read(&pkg).unwrap_or_default().into_iter().find(|p| p.id == saved.row.id).map(|p| p.maps);
        let map = match names {
            Some(content::package::Maps::Names(names)) if !names.iter().any(|n| self.loaded_map() == Some(n.as_str())) => names.first().cloned(),
            _ => None,
        };
        let path = saved.lines.first().and_then(|l| l.path.clone());
        let id = if map.is_none() { super::tag_api::find_tag(&self.tags, &part.tag) } else { None };
        let mut out = vec![Action::OpenAsset { asset: format!("tag:{}", part.tag), map }];
        if let (Some(tag), Some(path)) = (id, path) {
            out.push(Action::Navigate(NavAction::Go { tag, path: Some(path), element: None }));
        }
        out
    }

    /// The folder of the shown package.
    pub fn changes_folder(&self) -> Option<std::path::PathBuf> {
        let id = self.changes_package();
        self.package_set().listed.iter().find(|l| l.id == id).and_then(|l| l.dir.as_deref()).map(|d| Path::new(d).to_owned())
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "changes_view_tests.rs"]
mod tests;
