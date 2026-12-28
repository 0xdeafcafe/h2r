//! What a package's page and its saves in History show and have picked.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ::workspace::journal::{self, Change};
use ::workspace::patches::Patch;
use content::package::Item;

use super::changes_disc::{DiscKey, DiscView};
use super::changes_read::{Found, past_of};
use super::changes_history::{DiffRow, Entry, levels};
use super::changes_rows::{ItemRow, RowKey};
use super::field_addr::FieldPath;
use super::graph::Address;
use super::kept_read::Kept;
use super::navigation::NavAction;
use super::past::Filter;
use super::patch_store::{PatchRow, SCRATCH, SCRATCH_LABEL, block_words, value_words, what_words};
use super::Action;
use super::shell::LinkPage;
use crate::App;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Changes,
    /// The package's individual saves in History.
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

/// A package's changes and its items ([`past_of`]).
type Past = Result<(Vec<Change>, Vec<Item>), String>;

/// The package shown as it was read.
struct Seen {
    of: DiscKey,
    held: Arc<Held>,
    list: Vec<Patch>,
    disc: Arc<Result<DiscView, String>>,
}

/// The past of a package that is being read for the first time.
struct NoPast(Arc<Result<Vec<Entry>, String>>);

impl Default for NoPast {
    fn default() -> Self {
        Self(Arc::new(Ok(Vec::new())))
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
    /// The package shown as it was read last.
    seen: Option<Seen>,
    read: Kept<DiscKey, Found>,
    /// What is held of a package that is being read for the first time.
    nothing: Arc<Held>,
    history: Option<(DiscKey, Arc<Result<Vec<Entry>, String>>)>,
    past: Kept<DiscKey, Past>,
    no_past: NoPast,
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

#[cfg_attr(test, heard_macro::heard)]
impl App {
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

    /// Select package `id` for the package and history controls.
    pub fn changes_show(&mut self, id: &str) -> Result<(), String> {
        if !self.changes_listed(id) {
            return Err(format!("no package {id:?}"));
        }
        self.changes_page.show(id);
        Ok(())
    }

    /// Show package `id`, whose own page is in front.
    pub fn changes_host(&mut self, id: &str) {
        if self.changes_page.shown.as_deref() != Some(id) {
            self.changes_page.show(id);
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
        self.past.page.package_id = Some(id.to_owned());
        self.past.page.saves_open = false;
        self.past.pick(None);
    }

    /// Open the individual saves for this package in History.
    pub(crate) fn open_package_saves(&mut self, id: &str) {
        self.changes_past(id);
        if self.changes_show(id).is_ok() {
            self.changes_page.view = View::History;
            self.past.page.saves_open = true;
        }
    }

    /// Open entry `id` of the shown package's history.
    pub fn changes_enter(&mut self, id: &str) {
        let page = &mut self.changes_page;
        (page.view, page.by) = (View::History, By::Anyone);
        page.find.clear();
        page.entry = Some(id.to_owned());
        page.sought += 1;
    }

    /// Open the entry that contains the save, with its exact rows available
    /// through Saved entries.
    pub fn open_change(&mut self, package: &str, change: &str) {
        self.changes_past(package);
        self.past_select_save(package, change);
        if self.changes_show(package).is_ok() {
            self.changes_enter(change);
        }
    }

    /// Follow an older package link when the saved chain or Back and
    /// Forward brings it into view.
    pub(in crate::app) fn follow_package_link(&mut self) -> bool {
        let link = self.frame.chain.current().filter(|link| {
            matches!(&link.address, Address::Other { kind, .. } if matches!(kind.as_str(), "pkg" | "patch"))
        }).cloned();
        if let Some(link) = link {
            self.frame.chain.restore(None);
            return self.open_package_link(&link.address, &link.lens);
        }
        false
    }

    pub(in crate::app) fn open_package_link(&mut self, address: &Address, lens: &str) -> bool {
        let Address::Other { kind, rest } = address else { return false };
        if !matches!(kind.as_str(), "pkg" | "patch") {
            return false;
        }
        if kind == "pkg" && let Some(change) = lens.strip_prefix("change/") {
            self.open_change(rest, change);
        } else if self.changes_listed(rest) {
            self.open_package_document(rest);
        } else {
            self.open_working_package();
        }
        true
    }

    /// Reads the package shown again where something it is made from is
    /// another: in the window on a thread, and until that is done what there
    /// was of it stands.
    fn changes_follow(&mut self) {
        let pkg = self.changes_package();
        let key = self.against_disc_key(&pkg);
        if self.changes_page.seen.as_ref().is_some_and(|s| s.of == key) {
            return;
        }
        if !self.changes_local(&pkg) {
            self.changes_page.settle(&Held::default());
            self.changes_page.seen = Some(Seen { of: key, held: Arc::default(), list: Vec::new(), disc: Arc::new(Ok(DiscView::default())) });
            return;
        }
        let mut read = std::mem::take(&mut self.changes_page.read);
        let found = read.get(&key, self.reads_kept_aside(), || {
            let reading = self.reading_of(&pkg);
            move || reading.read()
        });
        let found = found.map(|(of, found)| (of.clone(), Arc::clone(found)));
        let stopped = read.stopped(&key);
        self.changes_page.read = read;
        if stopped {
            let why = "Reading the package stopped. The Log says why".to_owned();
            let held = Arc::new(Held { error: Some(why.clone()), ..Held::default() });
            self.changes_page.seen = Some(Seen { of: key, held, list: Vec::new(), disc: Arc::new(Err(why)) });
            return;
        }
        let Some((of, found)) = found else { return };
        // The last one read, still, or that of a package that was left.
        if of.package() != pkg || self.changes_page.seen.as_ref().is_some_and(|s| s.of == of) {
            return;
        }
        #[cfg(feature = "native")]
        if let Some(tree) = &found.tree {
            self.tree_keep(tree.clone());
        }
        if pkg == self.patch_package(None) {
            self.patch_state.shown = found.list.len();
        }
        let held = Arc::new(self.held_of(&pkg, &found));
        self.changes_page.settle(&held);
        self.changes_page.seen = Some(Seen { of, held, list: found.list.clone(), disc: Arc::clone(&found.disc) });
    }

    /// What is known of the package shown: none while it is first read.
    fn changes_seen(&mut self) -> Option<&Seen> {
        self.changes_follow();
        let pkg = self.changes_package();
        self.changes_page.seen.as_ref().filter(|s| s.of.package() == pkg)
    }

    /// Whether the package shown is being read for the first time: there is
    /// nothing to show of it, and nothing to say about that yet.
    pub(crate) fn changes_reading(&mut self) -> bool {
        self.changes_seen().is_none()
    }

    /// Holds the rows of the package as it stands.
    pub fn changes_held(&mut self) -> Arc<Held> {
        match self.changes_seen() {
            Some(seen) => Arc::clone(&seen.held),
            None => Arc::clone(&self.changes_page.nothing),
        }
    }

    /// The patches [`Self::changes_held`] is of.
    pub(super) fn changes_patches(&mut self) -> Vec<Patch> {
        self.changes_seen().map_or_else(Vec::new, |seen| seen.list.clone())
    }

    fn held_of(&self, pkg: &str, found: &Found) -> Held {
        let rows = found.rows.clone();
        let list: BTreeMap<&str, &Patch> = found.list.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut over: BTreeMap<String, Vec<Over>> = BTreeMap::new();
        for o in found.over.iter().cloned() {
            let (wins, mine, other) = match (o.winner.0 == pkg, o.loser.0 == pkg) {
                (true, _) => (true, o.winner.1, o.loser.0),
                (_, true) => (false, o.loser.1, o.winner.0),
                _ => continue,
            };
            let field = FieldPath::new(o.path.as_str()).words();
            over.entry(mine).or_default().push(Over { field, package: self.package_name(&other), wins });
        }
        let mut skipped: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        if let Ok(view) = &*found.disc {
            for (map, s) in view.maps.iter().flat_map(|m| m.skipped.iter().map(move |s| (&m.map, s))) {
                skipped.entry(s.patch.clone()).or_default().push((map.clone(), s.why.clone()));
            }
        }
        let mut saved = |row: PatchRow| {
            let patch = list.get(row.id.as_str()).copied();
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

    /// The whole journal of the shown package, the newest first: none while
    /// it is first read.
    pub fn changes_history(&mut self) -> Arc<Result<Vec<Entry>, String>> {
        let pkg = self.changes_package();
        let key = self.against_disc_key(&pkg);
        if let Some((_, all)) = self.changes_page.history.as_ref().filter(|(k, _)| *k == key) {
            return Arc::clone(all);
        }
        let (data, local, package) = (self.data_root(), self.changes_local(&pkg), pkg.clone());
        let read = || move || if local { past_of(&data, &package) } else { Ok(Default::default()) };
        let aside = self.reads_kept_aside();
        let past = self.changes_page.past.get(&key, aside, read).map(|(of, past)| (of.clone(), Arc::clone(past)));
        if self.changes_page.past.stopped(&key) {
            self.changes_page.history = Some((key, Arc::new(Err("Reading its past stopped. The Log says why".to_owned()))));
        } else if let Some((of, past)) = past
            && of.package() == pkg
            && self.changes_page.history.as_ref().is_none_or(|(k, _)| *k != of)
        {
            let all = match &*past {
                Ok((changes, items)) => Ok(self.entries_of(changes.clone(), items)),
                Err(why) => Err(why.clone()),
            };
            self.changes_page.history = Some((of, Arc::new(all)));
        }
        let known = self.changes_page.history.as_ref().filter(|(k, _)| k.package() == pkg);
        known.map_or_else(|| Arc::clone(&self.changes_page.no_past.0), |(_, all)| Arc::clone(all))
    }

    /// Whether the journal of the package shown is being read for the first
    /// time.
    pub(crate) fn changes_past_reading(&mut self) -> bool {
        let all = self.changes_history();
        Arc::ptr_eq(&all, &self.changes_page.no_past.0)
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

    /// The shown package against the game, level by level; nothing of it
    /// while it is first read ([`Self::changes_reading`]).
    pub fn changes_disc(&mut self) -> Arc<Result<DiscView, String>> {
        self.changes_seen().map_or_else(|| Arc::new(Ok(DiscView { tree: true, ..DiscView::default() })), |seen| Arc::clone(&seen.disc))
    }

    /// Whether the running game waits for a reload before it has `key`.
    pub fn changes_waits(&self, pkg: &str, key: &RowKey) -> bool {
        let RowKey::Patch(id) = key else { return false };
        // No game runs beside the browser's page.
        cfg!(feature = "native") && self.patch_state.waiting.contains_key(&(pkg.to_owned(), id.clone()))
    }

    /// Saved changes that the running game takes on a reload, by package
    /// and patch or file. The browser has no paired game to reload.
    pub(crate) fn changes_waiting(&self) -> impl Iterator<Item = (&str, &str)> {
        self.patch_state.waiting.keys()
            .filter(|_| cfg!(feature = "native"))
            .map(|(package, change)| (package.as_str(), change.as_str()))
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

}

#[cfg(all(test, feature = "native"))]
#[path = "changes_view_tests.rs"]
mod tests;
