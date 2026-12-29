//! Where the user was: every document that was in front, the newest first,
//! with what it takes to open it again where it was left (its level, the
//! camera, what was picked) and what was changed in it, said from the
//! change journal. Home lists it (docs/apps/studio/home.md), and
//! `get_started.read` answers it.
//!
//! It is the person's, in `<data>/studio/work.json`, and every window of
//! theirs adds to it. The levels opened before there was one come from
//! [`tags_side::RecentLevels`](super::tags_side::RecentLevels).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ::workspace::GameSet;
use ::workspace::journal::{self, Change, Row};
use content::package::Maps;
use map::FourCC;
use scenario_edit::geometry::{Camera, Gameplay, sub};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::graph::Address;
use super::kept::Kept;
use super::shell::{Doc, LinkPage, Page, item_key};
use super::tags_side::{self, Opened, Recent, now};
use super::{Action, App, frame, kinds, patch_store};

const FILE: &str = "work.json";
const BEGUN: &str = "begun.json";
/// How many are kept.
const KEEP: usize = 120;
/// How often what is in front is written down while it stays there, in
/// seconds. It is always written as something else comes forward.
const EVERY: u64 = 30;
/// How near a base has to be to say that is where somebody was, in world
/// units.
const NEAR: f32 = 12.0;

/// What kind of thing was worked on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Level,
    Scripts,
    Cinematics,
    Sky,
    Tag,
    Package,
    /// Something of a package that is not a tag of a level.
    Thing,
    GameType,
    Hud,
    Menu,
    Playlists,
    Voice,
    Variant,
    Film,
    Screenshot,
    /// A new vehicle, weapon or skybox, at one of its steps.
    Made,
}

impl Kind {
    /// The level itself, or a page that is part of it.
    pub fn of_level(self) -> bool {
        matches!(self, Self::Level | Self::Scripts | Self::Cinematics | Self::Sky)
    }
}

/// One document that was in front.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// The key of its page ([`App::open_page`]), or the address of a tag
    /// that was open with no level.
    pub key: String,
    pub title: String,
    pub kind: Kind,
    /// A tag's group (`vehi`).
    pub group: String,
    /// How a tag with no level was looked at (`primary`, `data`).
    pub lens: String,
    /// The level it is part of. Empty for one that opens without.
    pub map: String,
    /// How that level opens ([`Opened`]), or the package it is in.
    pub level: Option<Value>,
    pub entry: String,
    /// The package its edits are saved to.
    pub package: String,
    /// When it was last in front, in seconds since 1970.
    pub at: u64,
    /// Where the camera was: what it looks at, yaw, pitch, distance and
    /// field of view.
    pub camera: Option<[f32; 7]>,
    /// The named place the camera was at: "the red base".
    pub near: String,
    /// What was picked in the level: its list and its place in it.
    pub picked: Option<(String, usize)>,
    /// It holds work that is not kept yet. Read from what is open.
    #[serde(skip)]
    pub unsaved: bool,
}

impl Item {
    /// The same for the same thing, however often it is opened.
    pub fn id(&self) -> String {
        format!("{}|{}|{}", self.key, self.entry, self.map)
    }

    fn opened(&self) -> Option<Opened> {
        Opened::from_json_pub(self.level.as_ref()?)
    }

    /// A level known only from the levels last opened.
    fn of_level(r: &Recent) -> Option<Self> {
        let level = r.with.to_json_pub();
        let map = level["map"].as_str()?.to_owned();
        Some(Self { key: "world".into(), title: map.clone(), map, level: Some(level), at: r.at, ..Self::default() })
    }

    /// What it is, in words: "Vehicle", "Level, yours".
    pub fn words(&self) -> String {
        match self.kind {
            Kind::Level if !self.entry.is_empty() => "Level, yours".to_owned(),
            Kind::Level => "Level".to_owned(),
            Kind::Scripts => format!("Scripts of {}", self.title),
            Kind::Cinematics => format!("Cinematics of {}", self.title),
            Kind::Sky => format!("Sky of {}", self.title),
            Kind::Tag => self.group_code().map_or_else(|| "Tag".to_owned(), kinds::group_label),
            Kind::Package => "Package".to_owned(),
            Kind::Thing => "In a package".to_owned(),
            Kind::GameType => "Game type".to_owned(),
            Kind::Hud => "HUD".to_owned(),
            Kind::Menu => "Menu".to_owned(),
            Kind::Playlists => "Playlists".to_owned(),
            Kind::Voice => "Voice".to_owned(),
            Kind::Variant => "Map variant".to_owned(),
            Kind::Film => "Film".to_owned(),
            Kind::Screenshot => "Screenshot".to_owned(),
            Kind::Made => self.title.rsplit_once('.').map_or_else(|| "New asset".to_owned(), |(_, kind)| format!("New {kind}")),
        }
    }

    pub fn group_code(&self) -> Option<FourCC> {
        ::tags::defs::parse_fourcc(&self.group)
    }

    /// The tag it is, as the change journal keys it: `vehi:objects\...`.
    fn tag(&self) -> Option<&str> {
        if self.kind != Kind::Tag {
            return None;
        }
        let rest = self.key.strip_prefix("tag:")?;
        // A tab's key has the map in it, a link's address may end in one.
        let rest = rest.split_once(':').filter(|(map, _)| *map == self.map && !map.is_empty()).map_or(rest, |(_, tag)| tag);
        Some(rest.split(['@', '#']).next().unwrap_or(rest))
    }

    /// Whether `row` of a change is about this.
    fn touched_by(&self, row: &Row) -> bool {
        match (self.kind, row) {
            (Kind::Package, _) => true,
            (kind, Row::Field(f)) if kind.of_level() => of_map(&f.maps, &self.map),
            (kind, Row::Patch(p)) if kind.of_level() => p.after.as_ref().or(p.before.as_ref()).is_some_and(|p| of_map(&p.maps, &self.map)),
            (Kind::Tag, Row::Field(f)) => self.tag() == Some(f.key.as_str()),
            (Kind::Tag, Row::Patch(p)) => self.tag() == Some(p.key.as_str()),
            (Kind::Made, Row::File(f)) => self.key.rsplit_once('/').is_some_and(|(_, name)| f.file.starts_with(&format!("assets/{name}/"))),
            (_, Row::File(f)) => f.file.rsplit(['/', '\\']).next() == Some(self.title.as_str()),
            _ => false,
        }
    }

    /// What `change` did to it: the name somebody gave the change, or what
    /// its rows say.
    fn said(&self, change: &Change) -> Option<String> {
        let rows: Vec<&Row> = change.rows.iter().filter(|r| self.touched_by(r)).collect();
        let first = rows.first()?;
        if self.kind == Kind::Package || change.name != journal::name_of(&change.rows) {
            return Some(change.name.replace(" \u{b7} ", ", "));
        }
        let more = if rows.len() > 1 { format!(", and {} more", rows.len() - 1) } else { String::new() };
        Some(format!("{}{more}", row_words(first)))
    }
}

/// Whether `maps` names `map` itself. A change to every level is no news
/// about one of them.
fn of_map(maps: &Maps, map: &str) -> bool {
    matches!(maps, Maps::Names(names) if names.iter().any(|n| same_map(n, map)))
}

/// A level by either spelling: `halo1_bloodgulch` is `bloodgulch` as its
/// own game names it.
fn same_map(a: &str, b: &str) -> bool {
    let bare = |m: &str| h1_store::key::split_map_name(m).map_or_else(|| m.to_ascii_lowercase(), |(_, bare)| bare.to_ascii_lowercase());
    a.eq_ignore_ascii_case(b) || bare(a) == bare(b)
}

/// One row of a change in words.
fn row_words(row: &Row) -> String {
    match row {
        Row::Field(f) => {
            let field = super::field_addr::FieldPath::new(f.field.as_str()).words();
            match (f.before.as_ref().or(f.disc.as_ref()), &f.after) {
                (Some(from), Some(to)) => format!("{field}: {} to {}", patch_store::value_words(from), patch_store::value_words(to)),
                (None, Some(to)) => format!("{field}: {}", patch_store::value_words(to)),
                (_, None) => format!("{field} back to what it was"),
            }
        }
        Row::Patch(p) => match (&p.after, &p.before) {
            (Some(after), _) => patch_store::what_words(after),
            (None, Some(before)) => format!("Taken back: {}", patch_store::what_words(before)),
            (None, None) => "Changed".to_owned(),
        },
        other => journal::name_of(std::slice::from_ref(other)),
    }
}

/// What was taken off the list last, to put back.
struct Off {
    item: Item,
    /// It was in the list that is kept, not only in the levels last opened.
    kept: bool,
    recent: Option<Recent>,
}

/// The journals of the packages, read again when a package was written.
#[derive(Default)]
struct Said {
    of: Option<Arc<GameSet>>,
    journals: HashMap<String, Vec<Change>>,
    items: HashMap<String, Arc<Vec<String>>>,
}

/// What somebody has done at least once, and what of the news they looked
/// at.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Begun {
    changed: bool,
    played: bool,
    news: Vec<String>,
    /// The package saves went to before they went to Practice.
    saved_to: Option<String>,
}

pub struct Work {
    list: Kept<Vec<Item>>,
    begun: Kept<Begun>,
    /// The page in front as it was last looked at, by its [`Item::id`].
    front: Option<String>,
    /// When it is written down next.
    due: u64,
    off: Option<Off>,
    said: Said,
    /// The file could not be written, and the log says so.
    failed: bool,
}

impl Default for Work {
    fn default() -> Self {
        Self { list: Kept::named(FILE), begun: Kept::named(BEGUN), front: None, due: 0, off: None, said: Said::default(), failed: false }
    }
}

impl Work {
    pub(super) fn at(root: &Path) -> Self {
        Self { list: Kept::at(root, FILE), begun: Kept::at(root, BEGUN), ..Self::default() }
    }

    pub(super) fn saved_to(&self) -> Option<String> {
        self.begun.now().saved_to.clone()
    }
}

impl App {
    /// Write down what is in front, as something else comes forward and
    /// every [`EVERY`] seconds while it stays. The window calls it between
    /// frames.
    pub fn note_work(&mut self) {
        self.note_work_at(now());
        let begun = self.work.begun.now();
        let (changed, played) = (begun.changed, begun.played);
        let plays = !played && self.pairing.play_state == crate::play::warm::PlayState::Playing;
        let changes = !changed && self.package_summaries().iter().any(|s| s.changes > 0);
        if plays || changes {
            let kept = self.work.begun.change(|b| (b.played, b.changed) = (b.played || plays, b.changed || changes));
            self.work_kept(kept.err());
        }
    }

    /// The four things somebody does first, and whether each was done: a
    /// disc added, a level opened, something changed and the game played.
    /// `disc` is whether there is one now.
    pub fn first_steps(&mut self, disc: bool) -> [bool; 4] {
        let level = self.session.is_open() || !self.recent_levels().is_empty() || self.work.list.now().iter().any(|i| !i.map.is_empty());
        let begun = self.work.begun.now();
        let (changed, played) = (begun.changed, begun.played);
        [disc, level, changed || self.unsaved_count() > 0, played]
    }

    /// Whether the news `id` was looked at.
    pub fn news_seen(&self, id: &str) -> bool {
        self.work.begun.now().news.iter().any(|n| n == id)
    }

    pub fn see_news(&mut self, id: &str) {
        if !self.news_seen(id) {
            let kept = self.work.begun.change(|b| b.news.push(id.to_owned()));
            self.work_kept(kept.err());
        }
    }

    pub(super) fn keep_saved_to(&mut self, package: Option<String>) {
        let kept = self.work.begun.change(|b| b.saved_to = package);
        self.work_kept(kept.err());
    }

    /// The same at once, before ick closes.
    pub fn note_work_now(&mut self) {
        self.work.due = 0;
        self.note_work();
    }

    fn note_work_at(&mut self, at: u64) {
        // While a level is on its way what is in front is not settled.
        if self.loads.busy() {
            return;
        }
        let item = self.work_shown();
        let id = item.as_ref().map(Item::id);
        if id == self.work.front && at < self.work.due {
            return;
        }
        // The one that was in front keeps its camera as it was left.
        let left = self.work.front.take().filter(|was| Some(was) != id.as_ref());
        let left = left.and_then(|was| self.work.list.now().iter().find(|i| i.id() == was).cloned());
        let left = left.filter(|was| !was.map.is_empty() && self.level_is_open(was)).map(|was| self.placed(Item { at, ..was }));
        (self.work.front, self.work.due) = (id, at + EVERY);
        let shown = item.map(|i| self.placed(Item { at, ..i }));
        self.keep_work(left.into_iter().chain(shown).collect());
    }

    /// A level of a package was opened: it is the last one now, with the
    /// camera it was left with. A level of a disc is in the levels last
    /// opened as soon as it is asked for (`App::remember_level`), which has
    /// no words for one of a package.
    pub(super) fn remember_package_level(&mut self) {
        let (Some(map), Some(entry)) = (self.loaded_map(), self.opened_package()) else { return };
        let new = Item {
            key: self.page_key(Page::World),
            title: self.name_of_map(map),
            map: map.to_owned(),
            entry: entry.to_owned(),
            package: self.patch_package(None),
            at: now(),
            ..Item::default()
        };
        let id = new.id();
        let kept = self.work.list.now().iter().find(|i| i.id() == id).cloned();
        self.keep_work(vec![match kept {
            Some(kept) => Item { at: new.at, ..kept },
            None => new,
        }]);
    }

    /// Put `items` at the front of the list, the last of them first.
    fn keep_work(&mut self, items: Vec<Item>) {
        if items.is_empty() {
            return;
        }
        let kept = self.work.list.change(|list| {
            for item in items {
                let id = item.id();
                list.retain(|i| i.id() != id);
                list.insert(0, item);
            }
            list.truncate(KEEP);
        });
        self.work_kept(kept.err());
    }

    fn work_kept(&mut self, failed: Option<std::io::Error>) {
        if let Some(why) = &failed
            && !self.work.failed
        {
            self.error(format!("What Home keeps cannot be written: {why}"));
        }
        self.work.failed = failed.is_some();
    }

    /// The document in front, if it is one to come back to: no tool's page,
    /// and nothing that cannot be opened again after a restart.
    fn work_shown(&self) -> Option<Item> {
        let page = self.front_page();
        let of_level = |kind| Item { key: self.page_key(page), kind, ..Item::default() };
        let mut item = match page {
            Page::World => of_level(Kind::Level),
            Page::Scripts => of_level(Kind::Scripts),
            Page::Cinematics => of_level(Kind::Cinematics),
            Page::Sky => of_level(Kind::Sky),
            Page::Tag => {
                let link = self.frame.chain.current()?;
                let Address::Tag { key, .. } = &link.address else { return None };
                let group = ::tags::defs::fourcc_text(key.group);
                Item { key: link.address.to_string(), kind: Kind::Tag, group, lens: link.lens.clone(), ..Item::default() }
            }
            Page::Link(LinkPage::Films) => {
                let key = self.frame.chain.current()?.address.to_string();
                let (kind, _) = item_key(&key)?;
                let kind = if kind == super::films::SHOT { Kind::Screenshot } else { Kind::Film };
                Item { key, kind, ..Item::default() }
            }
            Page::Link(_) => return None,
            Page::Doc(doc) => self.work_doc(doc)?,
        };
        let level = item.kind.of_level() || matches!(page, Page::Doc(Doc::Tag(_) | Doc::Hud));
        if level {
            item.map = self.loaded_map().or_else(|| self.loaded_halo1())?.to_owned();
            item.entry = self.opened_package().unwrap_or_default().to_owned();
            if item.entry.is_empty() {
                // One that nothing says how to open is not offered again.
                item.level = Some(self.level_opened_as(&item.map)?.to_json_pub());
            }
        }
        item.title = match item.kind {
            kind if kind.of_level() => self.name_of_opened(&item.map, item.opened().as_ref()),
            Kind::Film | Kind::Screenshot => frame::short_name(&Address::parse(&item.key).ok()?),
            Kind::Tag => {
                let name = item.tag()?.rsplit('\\').next().unwrap_or_default().to_owned();
                item.group_code().map_or(name.clone(), |g| kinds::file_name(&name, g))
            }
            _ => self.page_title(page),
        };
        item.package = self.patch_package(None);
        Some(item)
    }

    fn work_doc(&self, doc: Doc) -> Option<Item> {
        let key = self.doc_id(doc);
        let kind = match doc {
            Doc::Tag(id) => {
                let group = ::tags::defs::fourcc_text(self.tags.tag(id)?.group);
                return Some(Item { key: self.doc_key(doc), kind: Kind::Tag, group, ..Item::default() });
            }
            Doc::Rules => {
                let key = self.doc_key(doc);
                return key.starts_with("game-type:").then(|| Item { key, kind: Kind::GameType, ..Item::default() });
            }
            Doc::Hud if self.hud.own().is_some() => return Some(Item { key: "hud".into(), kind: Kind::Hud, ..Item::default() }),
            Doc::Ui if self.ui_screens.pick.is_some() => return Some(Item { key: "ui".into(), kind: Kind::Menu, ..Item::default() }),
            Doc::Playlists if self.hoppers.is_open() => return Some(Item { key: "playlists".into(), kind: Kind::Playlists, ..Item::default() }),
            Doc::Package => Kind::Package,
            Doc::SourceAsset(_) => Kind::Thing,
            Doc::Voice => Kind::Voice,
            Doc::Forge => Kind::Variant,
            Doc::Asset(_) => Kind::Made,
            _ => return None,
        };
        item_key(&key)?;
        Some(Item { key, kind, ..Item::default() })
    }

    /// How the level that is open was opened, from the levels last opened.
    fn level_opened_as(&self, map: &str) -> Option<Opened> {
        let is = |o: &Opened| match o {
            Opened::Evolved { map: m, .. } => map.to_ascii_lowercase().contains(&m.to_ascii_lowercase()),
            Opened::Content { map: m, .. } | Opened::Select(m) | Opened::Halo1(m) => same_map(m, map),
        };
        let known = self.recent_levels.known().iter().find(|r| is(&r.with)).map(|r| r.with.clone());
        if !matches!(known, None | Some(Opened::Select(_))) || self.session.is_derived() || self.loaded_map().is_none() {
            return known;
        }
        // A map of a source opened by hand opens again from that source.
        let of = |kind: cmd_import::Kind, path: &Path| Opened::Content { slug: kind.slug().to_owned(), path: path.display().to_string(), map: map.to_owned() };
        match (self.opened_pack_map(), self.mappack(), self.source()) {
            (Some(_), Some(pack), _) => Some(of(cmd_import::Kind::MapPack, pack.path())),
            (None, _, Some(source)) => Some(of(cmd_import::Kind::Halo2Xbox, source.path())),
            _ => known,
        }
    }

    fn level_is_open(&self, item: &Item) -> bool {
        let open = self.loaded_map().or_else(|| self.loaded_halo1());
        self.opened_package().unwrap_or_default() == item.entry && open.is_some_and(|m| same_map(m, &item.map))
    }

    /// `item` with where the camera is and what is picked in its level.
    fn placed(&self, item: Item) -> Item {
        if item.map.is_empty() || !self.session.is_open() {
            return item;
        }
        let c = self.session.camera();
        Item {
            camera: Some([c.target[0], c.target[1], c.target[2], c.yaw, c.pitch, c.distance, c.fov_y]),
            near: self.near_base(c).unwrap_or_default().to_owned(),
            picked: self.session.selected().map(|(block, n)| (format!("{block:?}"), n)),
            ..item
        }
    }

    /// The base the camera is at, by the flag stand of its team.
    fn near_base(&self, camera: &Camera) -> Option<&'static str> {
        let eye = camera.eye();
        let far = |p: [f32; 3]| sub(p, eye).iter().map(|v| v * v).sum::<f32>();
        let scenario = self.session.scenario();
        let stands = self.session.markers().iter().filter_map(|m| {
            let of = Gameplay::of(scenario, m);
            let base = match (of.flag_type?, of.team?) {
                (0 | 1, 0) => "the red base",
                (0 | 1, 1) => "the blue base",
                _ => return None,
            };
            Some((far(m.position), base))
        });
        stands.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|(d, _)| *d <= NEAR * NEAR).map(|(_, base)| base)
    }

    /// Everything that was in front, the newest first.
    pub fn work_list(&mut self) -> Vec<Item> {
        let recent = self.recent_levels();
        let open: Vec<(String, String, Doc)> = self.tabs().iter().map(|t| (self.doc_key(t.doc), self.doc_id(t.doc), t.doc)).collect();
        let mut list = self.work.list.now().clone();
        let mut known: Vec<_> = list.iter().filter(|i| i.kind == Kind::Level).filter_map(|i| i.opened()?.identity()).collect();
        // The newest first: one that was opened by its name and from its disc
        // is one level.
        for level in &recent {
            let id = level.with.identity();
            if id.as_ref().is_some_and(|id| known.contains(id)) {
                continue;
            }
            known.extend(id);
            list.extend(Item::of_level(level));
        }
        list.sort_by_key(|i| std::cmp::Reverse(i.at));
        let mut list: Vec<Item> = list.into_iter().map(|item| self.with_level_name(item)).collect();
        for item in &mut list {
            item.unsaved = match item.kind {
                Kind::Level => self.level_is_open(item) && self.doc_dirty(Doc::Map),
                Kind::Scripts | Kind::Cinematics | Kind::Sky => false,
                _ => open.iter().any(|(key, id, doc)| (*key == item.key || *id == item.key) && self.doc_dirty(*doc)),
            };
        }
        list
    }

    fn work_item(&self, id: &str) -> Option<Item> {
        let kept = self.work.list.now().iter().find(|i| i.id() == id).cloned();
        let item = kept.or_else(|| self.recent_levels.known().iter().filter_map(Item::of_level).find(|i| i.id() == id))?;
        Some(self.with_level_name(item))
    }

    /// `item` by what its level is called, which may not have been known as
    /// it was kept.
    fn with_level_name(&self, item: Item) -> Item {
        match item.kind {
            kind if kind.of_level() && !item.map.is_empty() => {
                Item { title: self.name_of_opened(&item.map, item.opened().as_ref()), ..item }
            }
            _ => item,
        }
    }

    /// The name of `id` in the list, or why it is not in it.
    pub fn work_title(&mut self, id: &str) -> Result<String, String> {
        // The levels last opened are read with the list.
        self.recent_levels();
        self.work_item(id).map(|item| item.title).ok_or_else(|| format!("{id} is not on the list of what was open: get_started.read lists it under work"))
    }

    /// What was changed in `item`, the newest first, from the journal of
    /// the package its edits go to.
    pub fn work_said(&mut self, item: &Item) -> Arc<Vec<String>> {
        let set = self.package_set();
        if !self.work.said.of.as_ref().is_some_and(|was| Arc::ptr_eq(was, &set)) {
            self.work.said = Said { of: Some(set), ..Said::default() };
        }
        let id = item.id();
        if let Some(said) = self.work.said.items.get(&id) {
            return Arc::clone(said);
        }
        let package = if item.kind == Kind::Package { item.key.strip_prefix("package:").unwrap_or_default() } else { item.package.as_str() };
        if !package.is_empty() && !self.work.said.journals.contains_key(package) {
            // A journal that does not read is the package page's to say.
            let changes = self.change_list(package).unwrap_or_default();
            self.work.said.journals.insert(package.to_owned(), changes);
        }
        let changes = self.work.said.journals.get(package).map(Vec::as_slice).unwrap_or_default();
        let said = Arc::new(changes.iter().rev().filter_map(|c| item.said(c)).collect::<Vec<_>>());
        self.work.said.items.insert(id, Arc::clone(&said));
        said
    }

    /// The level that has to open before `id` can, if it is not the one
    /// that is open.
    pub(super) fn work_opens(&self, id: &str) -> Option<Action> {
        let item = self.work_item(id)?;
        if item.map.is_empty() || self.level_is_open(&item) {
            return None;
        }
        if !item.entry.is_empty() {
            return Some(Action::OpenPackageEntry(item.entry));
        }
        let with = item.opened()?;
        let catalog = self.level_catalog("");
        let listed = tags_side::resolve(&[Recent { with: with.clone(), at: 0 }], &catalog).into_iter().next().map(|s| s.with.action());
        listed.or_else(|| with.action())
    }

    /// Open `id` where it was left. `landed` is after its level opened: it
    /// loads in the background, and this runs again once it is in.
    pub(super) fn open_work(&mut self, id: &str, landed: bool) {
        let Some(item) = self.work_item(id) else { return self.error("That is not on the list of what you had open") };
        let mut fresh = landed;
        if !landed && !item.map.is_empty() && !self.level_is_open(&item) {
            let Some(open) = self.work_opens(id) else {
                return self.error(format!("{} is on {}, and no disc that is open has it", item.title, item.map));
            };
            self.run_action(open);
            if self.loads.busy() {
                return;
            }
            fresh = true;
        }
        if !item.map.is_empty() && !self.level_is_open(&item) {
            // The open says itself what went wrong.
            return;
        }
        let there = match item.kind {
            Kind::Tag if item.map.is_empty() => Address::parse(&item.key).map(|address| self.hop_to(address, &item.lens)),
            // A level that is only looked at has no tab to bring forward.
            Kind::Level if fresh => {
                self.leave_home();
                Ok(())
            }
            _ => self.open_page(&item.key),
        };
        if let Err(why) = there {
            return self.error(format!("{} did not open: {why}", item.title));
        }
        if fresh {
            self.back_where(&item);
        }
    }

    /// The camera and what was picked, as they were left.
    fn back_where(&mut self, item: &Item) {
        if !self.session.is_open() {
            return;
        }
        if let Some([x, y, z, yaw, pitch, distance, fov_y]) = item.camera {
            *self.session.camera_mut() = Camera { target: [x, y, z], yaw, pitch, distance, fov_y, exact: None, ortho: None };
            (self.frame.level_framed, self.frame.level_fit) = (true, None);
        }
        let picked = item.picked.as_ref().and_then(|(block, n)| {
            let list = self.session.scenario()?.blocks.iter().find(|b| format!("{:?}", b.def.kind) == *block)?;
            (*n < list.len()).then_some((list.def.kind, *n))
        });
        if picked.is_some() {
            self.session.select(picked);
        }
    }

    /// Take `id` off the list. Its files stay as they are.
    pub fn work_forget(&mut self, id: &str) -> Result<(), String> {
        let item = self.work_item(id).ok_or("That is not on the list of what you had open")?;
        let kept = self.work.list.now().iter().any(|i| i.id() == id);
        let written = self.work.list.change(|list| list.retain(|i| i.id() != id));
        self.work_kept(written.err());
        let level = (item.kind == Kind::Level).then(|| item.opened()?.identity()).flatten();
        let recent = level.and_then(|level| self.recent_take(&level));
        self.work.off = Some(Off { item, kept, recent });
        Ok(())
    }

    /// The name of what was taken off last, while it can be put back.
    pub fn work_taken_off(&self) -> Option<&str> {
        self.work.off.as_ref().map(|off| off.item.title.as_str())
    }

    /// Put it back where it was.
    pub fn work_put_back(&mut self) {
        let Some(Off { item, kept, recent }) = self.work.off.take() else { return };
        if let Some(recent) = recent {
            self.recent_put_back(recent);
        }
        if kept {
            let written = self.work.list.change(|list| {
                list.push(item);
                list.sort_by_key(|i| std::cmp::Reverse(i.at));
            });
            self.work_kept(written.err());
        }
    }

    /// The list as `get_started.read` answers it.
    pub fn work_json(&mut self) -> Vec<Value> {
        let list = self.work_list();
        list.iter()
            .map(|i| {
                json!({
                    "id": i.id(), "title": i.title, "kind": i.kind, "map": i.map, "package": i.package, "at": i.at,
                    "near": i.near, "unsaved": i.unsaved, "changes": self.work_said(i).iter().take(3).collect::<Vec<_>>(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "work_tests.rs"]
mod tests;
