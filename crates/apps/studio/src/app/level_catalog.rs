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
use std::path::PathBuf;

use cmd_import::{Game, Install, Kind, Status};
use editor_core::map_groups::MapGroup;
use level_sources::{Found, Mode, Registry};
use serde_json::{Value, json};

use super::App;
use super::content_sources::{opens, source_id};
use super::map_cards::{Card, MapEntry};

/// The registry with every game's finder: the composition root's one
/// `register` call per game (docs/dev/multi-game.md).
pub fn registry() -> Registry {
    let mut r = level_sources::host_registry();
    h1_store::finder::register(&mut r);
    h3_map::finder::register(&mut r);
    r
}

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
}

/// What a card does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Opens a level.
    Open(OpenWith),
    /// A source to import: its id ([`source_id`]) and the verb.
    Import { id: String, verb: &'static str },
    /// A level of an installed source Studio cannot read; why.
    Locked(&'static str),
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

fn mode_of_group(g: MapGroup) -> Mode {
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

    /// A level's name and card when its source is the open one, else its
    /// file name.
    fn level_name(&self, kind: Kind, path: &std::path::Path, stem: &str) -> (String, Option<&Card>) {
        fn find<'a>(entries: Vec<MapEntry<'a>>, stem: &str) -> Option<(String, Option<&'a Card>)> {
            entries.into_iter().find(|e| e.stem.eq_ignore_ascii_case(stem)).map(|e| (e.label.to_owned(), e.card))
        }
        let own = (stem.to_owned(), None);
        if !self.source_is_open(kind, path) {
            return own;
        }
        match kind {
            Kind::Halo1Xbox | Kind::Halo1Ce => find(self.halo1_map_entries(), stem),
            Kind::MapPack => return (self.pack_map_named(stem).map_or(own.0, |m| m.name.clone()), None),
            _ => find(self.halo2_map_entries(), stem),
        }
        .unwrap_or(own)
    }

    /// The level currently shown from the source `kind` at `path`.
    fn level_is_current(&self, kind: Kind, path: &std::path::Path, stem: &str) -> bool {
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
            let Some(kind) = Kind::from_slug(f.slug) else { continue };
            let Some(tab) = tabs.iter_mut().find(|t| t.key == f.game) else { continue };
            let id = source_id(&cmd_import::Source { kind, path: f.path.clone(), maps: Vec::new(), bytes: 0, mtime: 0 });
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
                        let what = match opens(kind) {
                            Ok(()) => What::Open(OpenWith::Content { kind, path: f.path.clone(), map: l.stem.clone() }),
                            Err(why) => What::Locked(why),
                        };
                        Entry {
                            id: format!("here-{}-{tag}-{}", f.slug, l.stem),
                            line: format!("{}.map \u{b7} {}", l.stem, mode.label()),
                            title,
                            stem: l.stem.clone(),
                            mode,
                            what,
                            current: self.level_is_current(kind, &f.path, &l.stem),
                            card,
                            picture: self.level_picture(&f.path, &l.stem).or(card.and_then(|c| c.picture.as_ref())),
                            package_dir: None,
                            tip: card.map(|c| c.description.clone()).filter(|d| !d.is_empty()),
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
                        title: m.label.to_owned(),
                        stem: m.stem.to_owned(),
                        line: format!("{}.map \u{b7} {}", m.stem, mode.label()),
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
                    })
                    .filter(|e| looks(e, ""))
                    .collect();
                if !entries.is_empty() {
                    sorted(&mut entries, mode);
                    tab.groups.push(Group { label: format!("Opened \u{b7} {}", mode.label()), entries });
                }
            }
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

    /// A kind's state for a source id, as [`App::content_state`] words it.
    fn content_state_of(&self, kind: Kind, id: &str) -> &'static str {
        if kind.status() == Status::Unsupported {
            return "unsupported";
        }
        if self.content_progress().is_some_and(|p| p.source == id) {
            return "installing";
        }
        match self.content().map(|f| f.install_state(kind)) {
            Some(Install::Stale) => "stale",
            Some(Install::UpToDate) => "installed",
            _ => "new",
        }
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
            let id = kind.map(|k| source_id(&cmd_import::Source { kind: k, path: f.path.clone(), maps: Vec::new(), bytes: 0, mtime: 0 }));
            let state = kind.map_or("unsupported", |k| self.content_state_of(k, id.as_deref().unwrap_or_default()));
            let opens_now = kind.is_some_and(|k| opens(k).is_ok());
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
