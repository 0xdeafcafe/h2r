//! What the Open level picker offers (docs/apps/studio/frame.md, "Open
//! level"): the games' tabs, each game's sources grouped by edition and
//! kind, and the packages under Content. The model is built here from the
//! sources the games' finders name (`level_sources`) joined with each
//! source's install state; the picker only draws it.
//!
//! - **Levels** a source holds, when Studio opens that kind of source:
//!   one card each, opened through [`Action::OpenContent`].
//! - A source detected and **not yet imported** (or out of date): one
//!   card with Import (Update), never hidden. A kind Studio cannot read
//!   lists its levels dimmed once installed, with the reason.
//! - A source Studio cannot import at all: one dimmed card with why.
//! - The disc or folder the user opened by hand, when the disc folder does
//!   not hold it, lists under **Opened**.
//!
//! A level is one row per game and file stem, however many sources hold it
//! (the disc and its installed copy, Map Pack and disc, H1 PC and Custom
//! Edition, the opened source and the scanned one): [`judge`] keeps the best
//! source and names the others in the row's `also`.
use std::hash::Hash;
use std::path::PathBuf;

use cmd_import::{Game, Kind};
use editor_core::map_groups::MapGroup;
use level_sources::{Found, Mode};
use serde_json::{Value, json};

use super::App;
use super::content_sources::opens;
use super::store_levels::store_game;
use super::map_cards::{Card, MapEntry};

pub use ark_install::discovery::registry;

/// Why a level of a source being imported does not open yet: its
/// `What::Locked` reason, which Campaigns reads as importing.
pub const IMPORTING: &str = "Importing now; the level can be opened when it is done";

/// The tab of the packages and our own maps.
pub const CONTENT: &str = "content";

/// How a card opens its level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenWith {
    /// A level of a disc-folder source ([`Action::OpenContent`](super::Action)).
    Content { kind: Kind, path: PathBuf, map: String },
    /// A map of the Halo 2 source the user opened.
    Select(String),
    /// A map of the Halo 1 source the user opened.
    SelectHalo1(String),
    /// A Campaign Evolved IoStore level, shown read-only from its source.
    Evolved { path: PathBuf, map: String },
}

/// What a card does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Opens a level.
    Open(OpenWith),
    /// A source to import: its id ([`source_id`]) and the verb.
    Import { id: String, verb: &'static str },
    /// A level of a source not imported yet: the click imports the source
    /// and opens the level when the import ends.
    ImportOpen { id: String, open: OpenWith },
    /// A level of an installed source Studio cannot read; why.
    Locked(String),
    /// A source nothing can import; why.
    Unsupported(&'static str),
    /// A package under `<data>/maps`, by key.
    Package(String),
}

/// One card.
#[derive(Clone, Debug)]
pub struct Entry<'a> {
    /// A unique ImGui ID (`here-h2-02_pier`).
    pub id: String,
    pub title: String,
    /// The map's file stem (a package's map), for the search.
    pub stem: String,
    /// Its second line.
    pub line: String,
    pub mode: Mode,
    pub what: What,
    /// The open level (or package).
    pub current: bool,
    pub card: Option<&'a Card>,
    /// Its picture from its game's own files, when read.
    pub picture: Option<&'a std::sync::Arc<super::map_pack::Picture>>,
    /// A package's directory, for its picture.
    pub package_dir: Option<String>,
    pub tip: Option<String>,
    /// The source's edition (`Xbox`, `PC`, `Opened`), for "also on".
    pub edition: String,
    /// How good a source this is, best first ([`rank_of`]); a level's other
    /// sources fold into the lowest.
    pub rank: u8,
    /// The editions of the other sources that hold this level.
    pub also: Vec<String>,
}

impl Entry<'_> {
    /// The card's tooltip: its own words, then where else the level is.
    pub fn tooltip(&self) -> Option<String> {
        let own = match &self.what {
            What::Locked(why) => Some(why.clone()),
            What::Unsupported(why) => Some((*why).to_owned()),
            _ => self.tip.clone(),
        };
        let also = (!self.also.is_empty()).then(|| format!("also on: {}", self.also.join(", ")));
        match (own, also) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        }
    }
}

/// How good a source of a level is, best first: an installed one opens
/// fastest, a disc folder next, then a map the user opened by hand; a level
/// Studio cannot read comes after any that it can.
pub fn rank_of(installed: bool, opened_by_hand: bool, locked: bool) -> u8 {
    let base = if installed {
        0
    } else if opened_by_hand {
        2
    } else {
        1
    };
    base + if locked { 4 } else { 0 }
}

/// What [`judge`] says of one candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The row to show, with the indices of the others it stands for.
    Keep(Vec<usize>),
    /// Folded into another row.
    Drop,
}

/// Merge candidates (identity, rank) that name one level: the lowest rank
/// is kept (the first of equals), the rest drop. The result lines up with
/// `items`. Used by the picker and by Cmd+K.
pub fn judge<K: Eq + Hash>(items: &[(K, u8)]) -> Vec<Verdict> {
    let mut best: std::collections::HashMap<&K, usize> = std::collections::HashMap::new();
    for (i, (k, rank)) in items.iter().enumerate() {
        best.entry(k).and_modify(|b| {
            if *rank < items[*b].1 {
                *b = i;
            }
        }).or_insert(i);
    }
    items
        .iter()
        .enumerate()
        .map(|(i, (k, _))| {
            if best[k] != i {
                return Verdict::Drop;
            }
            Verdict::Keep(items.iter().enumerate().filter(|(j, (o, _))| *j != i && o == k).map(|(j, _)| j).collect())
        })
        .collect()
}

impl OpenWith {
    /// The game and lower-case file stem this opens: one level whichever
    /// source it comes from. A Campaign Evolved level is named by its
    /// container and its level.
    pub fn identity(&self) -> (Game, String) {
        match self {
            Self::Content { kind, map, .. } => (kind.game(), map.to_ascii_lowercase()),
            Self::Select(stem) => (Game::Halo2, stem.to_ascii_lowercase()),
            Self::SelectHalo1(stem) => (Game::Halo1, stem.to_ascii_lowercase()),
            Self::Evolved { path, map } => (Game::CampaignEvolved, format!("{}:{map}", path.display()).to_ascii_lowercase()),
        }
    }

    /// The action that opens the level.
    pub fn action(self) -> super::Action {
        match self {
            Self::Content { kind, path, map } => super::Action::OpenContent { kind, path, map },
            Self::SelectHalo1(stem) => super::Action::SelectHalo1Map(stem),
            Self::Evolved { path, map } => super::Action::SelectEvolvedMap { path, map },
            Self::Select(stem) => super::Action::SelectMap(stem),
        }
    }
}

impl Tab<'_> {
    /// One row per level: the levels of this tab's groups that share a file
    /// stem fold into the best source's row, which keeps the first picture
    /// any of them has and names the others in `also`. Groups left empty go.
    pub fn merge_duplicates(&mut self) {
        let mut flat: Vec<(usize, usize)> = Vec::new();
        for (g, group) in self.groups.iter().enumerate() {
            for (n, e) in group.entries.iter().enumerate() {
                if matches!(e.what, What::Open(_) | What::Locked(_)) && !e.stem.is_empty() {
                    flat.push((g, n));
                }
            }
        }
        let items: Vec<(String, u8)> = flat.iter().map(|&(g, n)| {
            let e = &self.groups[g].entries[n];
            (e.stem.to_ascii_lowercase(), e.rank)
        }).collect();
        let verdicts = judge(&items);
        let mut gone: Vec<(usize, usize)> = Vec::new();
        for (i, v) in verdicts.iter().enumerate() {
            match v {
                Verdict::Drop => gone.push(flat[i]),
                Verdict::Keep(others) if !others.is_empty() => {
                    let from: Vec<(String, bool, Option<&std::sync::Arc<super::map_pack::Picture>>, bool)> = others
                        .iter()
                        .map(|&j| {
                            let o = &self.groups[flat[j].0].entries[flat[j].1];
                            (o.edition.clone(), o.current, o.picture, o.card.is_some())
                        })
                        .collect();
                    let (g, n) = flat[i];
                    let e = &mut self.groups[g].entries[n];
                    for (edition, current, picture, _) in from {
                        if !e.also.contains(&edition) && edition != e.edition {
                            e.also.push(edition);
                        }
                        e.current |= current;
                        if e.picture.is_none() {
                            e.picture = picture;
                        }
                    }
                }
                Verdict::Keep(_) => {}
            }
        }
        for g in 0..self.groups.len() {
            let drop: Vec<usize> = gone.iter().filter(|(gg, _)| *gg == g).map(|&(_, n)| n).collect();
            if drop.is_empty() {
                continue;
            }
            let mut n = 0;
            self.groups[g].entries.retain(|_| {
                n += 1;
                !drop.contains(&(n - 1))
            });
        }
        self.groups.retain(|g| !g.entries.is_empty());
    }
}

/// Cards under one label (`Xbox · Campaign`).
#[derive(Clone, Debug)]
pub struct Group<'a> {
    pub label: String,
    pub entries: Vec<Entry<'a>>,
}

/// One tab.
#[derive(Clone, Debug)]
pub struct Tab<'a> {
    /// The game's key, or [`CONTENT`].
    pub key: String,
    pub label: String,
    pub groups: Vec<Group<'a>>,
}

/// The tabs that have something in them.
#[derive(Clone, Debug, Default)]
pub struct Catalog<'a> {
    pub tabs: Vec<Tab<'a>>,
}

/// A source's install state as the agent API words it.
fn availability(state: &str) -> &'static str {
    match state {
        "installed" => "installed",
        "unsupported" => "unsupported",
        _ => "available",
    }
}

/// An ID-safe tag of a path (FNV-1a, four hex digits).
fn path_tag(p: &std::path::Path) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in p.to_string_lossy().bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:04x}", h & 0xffff)
}

pub(super) fn mode_of_group(g: MapGroup) -> Mode {
    match g {
        MapGroup::Campaign => Mode::Campaign,
        MapGroup::SharedAndMenu => Mode::Shared,
        _ => Mode::Multiplayer,
    }
}

/// The group labels' order inside an edition.
const MODES: [Mode; 3] = [Mode::Campaign, Mode::Multiplayer, Mode::Shared];

impl App {
    /// Whether the source of `kind` at `path` is the one open in the editor.
    fn source_is_open(&self, kind: Kind, path: &std::path::Path) -> bool {
        match kind {
            Kind::Halo1Xbox | Kind::Halo1Ce | Kind::Halo1Pc => self.halo1_source().is_some_and(|s| s.path() == path),
            Kind::MapPack => self.mappack().is_some_and(|p| p.path() == path),
            _ => self.source().is_some_and(|s| s.path() == path),
        }
    }

    /// A level's name and card when its source is the open one, else the
    /// name its game's own files give it ([`App::level_seen_name`]), else its
    /// file name; a menu or shared map that no level list names goes by
    /// its own name (`mainmenu` is **Main menu**, `map_cards::shared_map_name`).
    pub(super) fn level_name(&self, kind: Kind, path: &std::path::Path, stem: &str) -> (String, Option<&Card>) {
        let (name, card) = self.listed_name(kind, path, stem);
        (own_name(stem, name), card)
    }

    /// [`Self::level_name`] as the source's level lists give it.
    fn listed_name(&self, kind: Kind, path: &std::path::Path, stem: &str) -> (String, Option<&Card>) {
        fn find<'a>(entries: Vec<MapEntry<'a>>, stem: &str) -> Option<(String, Option<&'a Card>)> {
            entries.into_iter().find(|e| e.stem.eq_ignore_ascii_case(stem)).map(|e| (e.label.to_owned(), e.card))
        }
        let pack = || content::map_pack::title(stem).filter(|_| kind == Kind::MapPack);
        let own = (self.level_seen_name(path, stem).or_else(pack).unwrap_or(stem).to_owned(), None);
        if !self.source_is_open(kind, path) {
            return own;
        }
        match kind {
            Kind::Halo1Xbox | Kind::Halo1Ce => find(self.halo1_map_entries(), stem),
            Kind::MapPack => return (self.pack_map_named(stem).map_or(own.0, |m| m.name.clone()), None),
            _ => find(self.halo2_map_entries(), stem),
        }
        // A map its menu does not list is there by its file name alone.
        .filter(|(name, card)| card.is_some() || !name.eq_ignore_ascii_case(stem))
        .unwrap_or(own)
    }

    /// The level currently shown from the source `kind` at `path`.
    fn level_is_current(&self, kind: Kind, path: &std::path::Path, stem: &str) -> bool {
        if let Some(game) = store_game(kind) {
            return self.store_loaded.as_deref() == Some(game.map_name(stem).as_str());
        }
        if !self.source_is_open(kind, path) {
            return false;
        }
        let here = match kind {
            Kind::Halo1Xbox | Kind::Halo1Ce | Kind::Halo1Pc => self.loaded_halo1(),
            _ => self.loaded_map(),
        };
        here.is_some_and(|h| h.eq_ignore_ascii_case(stem))
    }
}

/// A level's name as shown: `name`, unless it is only the file stem of a
/// menu or shared map, which goes by its own name (`mainmenu` is **Main
/// menu**, `map_cards::shared_map_name`).
fn own_name(stem: &str, name: String) -> String {
    match super::map_cards::shared_map_name(stem) {
        Some(own) if name.eq_ignore_ascii_case(stem) => own.to_owned(),
        _ => name,
    }
}

fn sorted(entries: &mut [Entry<'_>], mode: Mode) {
    // Campaigns in play order (the stems sort that way), the rest by title.
    if mode == Mode::Campaign {
        entries.sort_by_cached_key(|e| e.id.clone());
    } else {
        entries.sort_by_cached_key(|e| (e.title.to_lowercase(), e.id.clone()));
    }
}

impl App {
    /// The picker's tabs: every game the registry names that has a source
    /// or an opened map, then Content when a package exists. Cards are
    /// those the user's search words (`query`, lower case) leave.
    pub fn level_catalog(&self, query: &str) -> Catalog<'_> {
        let games = registry().games();
        let looks = |e: &Entry<'_>, extra: &str| {
            query.is_empty() || e.title.to_lowercase().contains(query) || e.stem.to_lowercase().contains(query) || extra.contains(query)
        };
        let mut tabs: Vec<Tab<'_>> = games
            .iter()
            .map(|g| Tab { key: g.key.to_owned(), label: g.label.to_owned(), groups: Vec::new() })
            .collect();
        let found: &[Found] = self.content().map_or(&[], |f| &f.levels);
        let mut covered_h2 = false;
        let mut covered_h1 = false;
        for f in found {
            if f.game == campaign_evolved_view::GAME {
                let Some(tab) = tabs.iter_mut().find(|t| t.key == f.game) else { continue };
                for mode in MODES {
                    let mut entries: Vec<_> = f.levels.iter().filter(|l| l.mode == mode).map(|l| Entry {
                        id: format!("here-evolved-{}", l.stem),
                        title: l.stem.clone(),
                        stem: l.stem.clone(),
                        line: format!("{} · read only", f.edition),
                        mode,
                        what: What::Open(OpenWith::Evolved { path: f.path.clone(), map: l.stem.clone() }),
                        current: self.loaded_evolved() == Some((f.path.as_path(), l.stem.as_str())),
                        card: None,
                        picture: None,
                        package_dir: None,
                        tip: Some("Campaign Evolved IoStore level inventory".to_owned()),
                        edition: f.edition.to_owned(),
                        rank: 0,
                        also: Vec::new(),
                    }).filter(|e| looks(e, "")).collect();
                    if !entries.is_empty() {
                        sorted(&mut entries, mode);
                        tab.groups.push(Group { label: format!("{} · {}", f.edition, mode.label()), entries });
                    }
                }
                continue;
            }
            let Some(kind) = Kind::from_slug(f.slug) else { continue };
            let Some(tab) = tabs.iter_mut().find(|t| t.key == f.game) else { continue };
            let id = kind.source_id(&f.path);
            let state = self.content_state_of(kind, &id);
            let tag = path_tag(&f.path);
            match kind {
                Kind::Halo2Xbox | Kind::Halo2XboxDlc => covered_h2 |= self.source().is_some_and(|s| s.path() == f.path),
                Kind::Halo1Xbox | Kind::Halo1Ce => covered_h1 |= self.halo1_source().is_some_and(|s| s.path() == f.path),
                _ => {}
            }
            // The source's own card: import it, or say why not.
            let verb = match state {
                "new" => Some("Import"),
                "stale" => Some("Update"),
                "probe_failed" => Some("Retry"),
                _ => None,
            };
            let mut head = Vec::new();
            let what = match (state, verb) {
                ("unsupported", _) => Some(What::Unsupported(opens(kind).err().unwrap_or("Not supported"))),
                (_, Some(verb)) => Some(What::Import { id: id.clone(), verb }),
                _ => None,
            };
            let readable = opens(kind).is_ok();
            // A source Studio cannot read and has not imported has nothing
            // to list but its card.
            if let Some(what) = what {
                let count = crate::app::frame::plural(f.levels.len(), "level", "levels");
                let line = match &what {
                    What::Unsupported(why) => (*why).to_owned(),
                    What::Import { verb, .. } => format!("{verb} to play it \u{b7} {count}"),
                    _ => count,
                };
                head.push(Entry {
                    id: format!("here-source-{}-{tag}", f.slug),
                    title: format!("{} \u{b7} {}", self.game_label(&games, f.game), f.edition),
                    stem: String::new(),
                    line,
                    mode: Mode::Shared,
                    what,
                    current: false,
                    card: None,
                    picture: None,
                    package_dir: None,
                    tip: Some(f.path.display().to_string()),
                    edition: f.edition.to_owned(),
                    rank: u8::MAX,
                    also: Vec::new(),
                });
            }
            let head: Vec<_> = head.into_iter().filter(|e| looks(e, &f.edition.to_lowercase())).collect();
            if !head.is_empty() {
                tab.groups.push(Group { label: f.edition.to_owned(), entries: head });
            }
            if state == "unsupported" || (!readable && (state == "new")) {
                continue;
            }
            for mode in MODES {
                let mut entries: Vec<Entry<'_>> = f
                    .levels
                    .iter()
                    .filter(|l| l.mode == mode)
                    .map(|l| {
                        let (title, card) = self.level_name(kind, &f.path, &l.stem);
                        let open = OpenWith::Content { kind, path: f.path.clone(), map: l.stem.clone() };
                        // A level of the tag store opens when imported; a
                        // card that cannot says so in its second line.
                        let (what, note) = match (store_game(kind), opens(kind)) {
                            (_, Err(why)) => (What::Locked(why.to_owned()), None),
                            (Some(game), Ok(())) if !self.store_holds(game, &l.stem) => {
                                if state == "installing" {
                                    (What::Locked(IMPORTING.into()), Some("importing"))
                                } else {
                                    (What::ImportOpen { id: id.clone(), open }, Some("import to open"))
                                }
                            }
                            _ => (What::Open(open), None),
                        };
                        let locked = matches!(what, What::Locked(_));
                        let tip = match &what {
                            What::ImportOpen { .. } => Some("Not imported yet: this imports the source, then opens the level".to_owned()),
                            _ => card.map(|c| c.description.clone()).filter(|d| !d.is_empty()),
                        };
                        Entry {
                            id: format!("here-{}-{tag}-{}", f.slug, l.stem),
                            // The group's heading names the mode: the line
                            // keeps the map's file (a 168 pt card cut the
                            // repeated mode).
                            line: match note {
                                Some(note) => format!("{}.map \u{b7} {note}", l.stem),
                                None => format!("{}.map", l.stem),
                            },
                            title,
                            stem: l.stem.clone(),
                            mode,
                            what,
                            current: self.level_is_current(kind, &f.path, &l.stem),
                            card,
                            // Its game's own picture: read from the source's
                            // files (`level_picture`), the open source's card,
                            // or the installed Map Pack record.
                            picture: self
                                .level_picture(&f.path, &l.stem)
                                .or(card.and_then(|c| c.picture.as_ref()))
                                .or_else(|| self.pack_map_named(&l.stem).filter(|_| kind == Kind::MapPack)?.picture.as_ref()),
                            package_dir: None,
                            tip,
                            edition: f.edition.to_owned(),
                            rank: rank_of(state == "installed", false, locked),
                            also: Vec::new(),
                        }
                    })
                    .filter(|e| looks(e, ""))
                    .collect();
                if !entries.is_empty() {
                    sorted(&mut entries, mode);
                    tab.groups.push(Group { label: format!("{} \u{b7} {}", f.edition, mode.label()), entries });
                }
            }
        }
        // The disc or folder opened by hand, when the folder does not hold it.
        for (halo1, covered, game) in [(false, covered_h2, Game::Halo2), (true, covered_h1, Game::Halo1)] {
            if covered {
                continue;
            }
            let rows = if halo1 { self.halo1_map_entries() } else { self.halo2_map_entries() };
            let Some(tab) = tabs.iter_mut().find(|t| t.label == game.label()) else { continue };
            for mode in MODES {
                let mut entries: Vec<Entry<'_>> = rows
                    .iter()
                    .filter(|m| mode_of_group(m.group) == mode)
                    .map(|m| Entry {
                        id: format!("here-{}-{}", if halo1 { "h1" } else { "h2" }, m.stem),
                        title: own_name(m.stem, m.label.to_owned()),
                        stem: m.stem.to_owned(),
                        line: format!("{}.map", m.stem),
                        mode,
                        what: What::Open(if halo1 { OpenWith::SelectHalo1(m.stem.to_owned()) } else { OpenWith::Select(m.stem.to_owned()) }),
                        current: if halo1 {
                            self.loaded_halo1() == Some(m.stem)
                        } else {
                            self.loaded_map().is_some_and(|h| h.eq_ignore_ascii_case(m.stem))
                        },
                        card: m.card,
                        picture: m.card.and_then(|c| c.picture.as_ref()),
                        package_dir: None,
                        tip: m.card.map(|c| c.description.clone()).filter(|d| !d.is_empty()),
                        edition: "Opened".to_owned(),
                        rank: rank_of(false, true, false),
                        also: Vec::new(),
                    })
                    .filter(|e| looks(e, ""))
                    .collect();
                if !entries.is_empty() {
                    sorted(&mut entries, mode);
                    tab.groups.push(Group { label: format!("Opened \u{b7} {}", mode.label()), entries });
                }
            }
        }
        for tab in &mut tabs {
            tab.merge_duplicates();
        }
        tabs.retain(|t| !t.groups.is_empty());
        // Content: the packages under `<data>/maps`.
        let opened = self.opened_package();
        let packages: Vec<Entry<'_>> = self
            .packages()
            .iter()
            .map(|p| {
                let kind = if p.halo1.is_some() {
                    "Converted Halo 1 map"
                } else if p.derived {
                    "New map"
                } else {
                    "Edit of a disc map"
                };
                Entry {
                    id: format!("here-package-{}", p.key()),
                    title: p.label(),
                    stem: p.map.clone(),
                    line: format!("{}.map \u{b7} {kind}", p.map),
                    mode: Mode::Multiplayer,
                    what: What::Package(p.key()),
                    current: opened == Some(p.key().as_str()),
                    card: None,
                    picture: self.package_picture(&p.dir),
                    package_dir: Some(p.dir.clone()),
                    tip: p.description.clone().filter(|d| !d.is_empty()),
                    edition: "Package".to_owned(),
                    rank: 0,
                    also: Vec::new(),
                }
            })
            .filter(|e| looks(e, &e.package_dir.clone().unwrap_or_default().to_lowercase()))
            .collect();
        if !self.packages().is_empty() {
            tabs.push(Tab { key: CONTENT.to_owned(), label: "Content".to_owned(), groups: vec![Group { label: "Packages".to_owned(), entries: packages }] });
        }
        Catalog { tabs }
    }

    fn game_label(&self, games: &[level_sources::GameInfo], key: &str) -> String {
        games.iter().find(|g| g.key == key).map_or(key, |g| g.label).to_owned()
    }

    /// Every source and level the picker can offer, as the agent API
    /// lists them: game, source, edition, mode, and whether it is
    /// installed (up to date), available (detected, to import) or
    /// unsupported, and whether Studio opens it.
    pub fn levels_json(&self) -> Value {
        let games = registry().games();
        let found: &[Found] = self.content().map_or(&[], |f| &f.levels);
        let mut sources = Vec::new();
        let mut levels = Vec::new();
        for f in found {
            let kind = Kind::from_slug(f.slug);
            let id = kind.map(|k| k.source_id(&f.path));
            let evolved = f.game == campaign_evolved_view::GAME;
            let state = if evolved { "available" } else { kind.map_or("unsupported", |k| self.content_state_of(k, id.as_deref().unwrap_or_default())) };
            let opens_now = evolved || kind.is_some_and(|k| opens(k).is_ok());
            let id = id.or_else(|| evolved.then(|| format!("{}:{}", f.slug, f.path.display())));
            let game = self.game_label(&games, f.game);
            sources.push(json!({
                "id": id, "game": f.game, "game_label": game, "source": f.slug, "edition": f.edition,
                "path": f.path, "state": state, "availability": availability(state), "opens": opens_now,
                "levels": f.levels.len(),
            }));
            for l in &f.levels {
                let (label, _) = kind.map_or((l.stem.clone(), None), |k| self.level_name(k, &f.path, &l.stem));
                levels.push(json!({
                    "game": f.game, "source": f.slug, "edition": f.edition, "mode": l.mode.key(),
                    "map": l.stem, "label": label, "path": f.path,
                    "state": state, "availability": availability(state), "opens": opens_now,
                }));
            }
        }
        json!({ "sources": sources, "levels": levels })
    }
}

/// Where the install stands, as Home says it
/// (docs/apps/studio/home.md, "Home").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartState {
    /// The disc folder has not been looked at yet.
    Looking,
    /// Nothing to open and nothing found to import: no disc, no maps, no
    /// packages and no source open.
    Empty,
    /// An install is running.
    Installing,
    /// Sources found that are not imported, or out of date.
    MissingContent,
    /// Levels to open.
    Ready,
}

impl StartState {
    pub fn key(self) -> &'static str {
        match self {
            Self::Looking => "looking",
            Self::Empty => "empty",
            Self::Installing => "installing",
            Self::MissingContent => "missing_content",
            Self::Ready => "ready",
        }
    }
}

/// What the install holds, counted from the level catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentSummary {
    /// The disc folder has been looked at.
    pub scanned: bool,
    /// Levels and packages Studio opens now.
    pub levels: usize,
    /// Sources available for a first conversion in Games.
    pub to_import: usize,
    /// The install running: its source id and last line.
    pub installing: Option<(String, String)>,
    /// A source is open (a disc, a folder or a map opened by hand).
    pub source_open: bool,
}

impl ContentSummary {
    /// The one state Home leads with: an install first, then what
    /// is missing, then whether anything opens.
    pub fn state(&self) -> StartState {
        if self.installing.is_some() {
            StartState::Installing
        } else if self.to_import > 0 {
            StartState::MissingContent
        } else if self.levels > 0 || self.source_open {
            StartState::Ready
        } else if !self.scanned {
            StartState::Looking
        } else {
            StartState::Empty
        }
    }

    /// The disc folder was looked at and there is no level to open. There
    /// may be games in it that have to be brought in first.
    pub fn nothing_opens(&self) -> bool {
        self.scanned && self.installing.is_none() && self.levels == 0 && !self.source_open
    }

    pub fn json(&self) -> Value {
        json!({
            "state": self.state().key(),
            "scanned": self.scanned,
            "levels": self.levels,
            "to_import": self.to_import,
            "installing": self.installing.as_ref().map(|(id, line)| json!({"source": id, "line": line})),
            "source_open": self.source_open,
        })
    }
}

impl App {
    /// Sources with an Install button in Games. Updates and failed checks
    /// have their own actions in Needs attention.
    pub(crate) fn conversion_sources(&self) -> impl Iterator<Item = &cmd_import::Source> {
        self.content().into_iter().flat_map(|found| &found.scan.sources).filter(move |s| {
            opens(s.kind).is_ok() && !s.maps.is_empty() && self.content_state(s) == "new"
                && !self.content_last_install().is_some_and(|(id, result)| {
                    result.is_err() && *id == super::content_sources::source_id(s)
                })
        })
    }

    /// Home's counts of openable levels and sources available to convert.
    pub fn content_summary(&self) -> ContentSummary {
        let catalog = self.level_catalog("");
        let mut summary = ContentSummary {
            scanned: self.content().is_some(),
            to_import: self.conversion_sources().count(),
            installing: self.content_progress().map(|p| (p.source, p.line)),
            source_open: self.source().is_some() || self.halo1_source().is_some(),
            ..ContentSummary::default()
        };
        for entry in catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries) {
            match entry.what {
                What::Open(_) | What::Package(_) => summary.levels += 1,
                What::Import { .. } | What::ImportOpen { .. } | What::Locked(_) | What::Unsupported(_) => {}
            }
        }
        summary
    }
}
