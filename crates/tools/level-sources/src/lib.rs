//! Where the levels Studio can open come from (docs/dev/multi-game.md,
//! "Level sources"; docs/apps/studio/frame.md, "Controls").
//!
//! The host gathers [`Facts`] about a folder of discs and maps (what each
//! image's title and layout are, each map's header bytes) without knowing
//! a game. Each game's crate registers a [`Finder`] that claims what its
//! game owns by those facts (rule 5: by content, never by a file name) and
//! names it a [`Found`] source: its game, its edition, its path and its
//! levels with their [`Mode`]. The installer and Studio project their views
//! from the registry's discovery.
//!
//! - [`Facts::gather`]: read a folder and its immediate subfolders.
//! - [`Registry`]: the finders; [`Registry::discover`] runs them over facts.
//! - [`host`]: Halo 2's own finder (the host game).
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::path::{Path, PathBuf};

pub mod facts;
pub mod host;

pub use facts::{Disc, Facts, Layout, MapDir, MapFile, TocFile};

/// A game as the picker's tabs and labels name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameInfo {
    /// Stable key (`halo1`).
    pub key: &'static str,
    /// What the user sees (`Halo 1`).
    pub label: &'static str,
    /// Tab order, lowest first.
    pub order: u8,
}

/// What a level is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// A campaign mission.
    Campaign,
    /// A multiplayer map.
    Multiplayer,
    /// A shared cache or menu map: not a level to play.
    Shared,
}

impl Mode {
    /// Stable key for the agent API.
    pub fn key(self) -> &'static str {
        match self {
            Self::Campaign => "campaign",
            Self::Multiplayer => "multiplayer",
            Self::Shared => "shared",
        }
    }

    /// What the picker's group label says.
    pub fn label(self) -> &'static str {
        match self {
            Self::Campaign => "Campaign",
            Self::Multiplayer => "Multiplayer",
            Self::Shared => "Shared / UI",
        }
    }
}

/// One level a source holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// The map file's stem, lower case.
    pub stem: String,
    /// Its kind.
    pub mode: Mode,
}

/// One source a finder named: a disc image or a folder of maps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The game's key ([`GameInfo::key`]).
    pub game: &'static str,
    /// The source's kind, stable across runs (`halo1-xbox`, `ce`); the
    /// installer and the agent API use it.
    pub slug: &'static str,
    /// The edition or origin as the picker groups it (`Xbox`, `PC`,
    /// `Custom Edition`, `Map pack`).
    pub edition: &'static str,
    /// The disc image, or the folder of maps.
    pub path: PathBuf,
    /// Its levels, sorted by stem.
    pub levels: Vec<Level>,
}

/// A finder's response to one disc or loose file.
pub enum Claim {
    /// A source's stable slug and display edition.
    Source(&'static str, &'static str),
    /// A known companion file. Suppress diagnostics unless another finder claims it.
    Resource,
    /// A recognized input that cannot be used this way.
    Rejected(String),
    /// This finder does not recognize the input.
    Unclaimed,
}

/// One source with the metadata of just the files that belong to it.
pub struct Source {
    /// The levels and their source identity.
    pub found: Found,
    /// Image or loose maps that contributed to this source, in level order.
    pub files: Vec<FileStamp>,
}

/// Metadata of one input, for totals and for rechecking a selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStamp {
    /// Path on the host filesystem.
    pub path: PathBuf,
    /// File size.
    pub bytes: u64,
    /// Modification time since the epoch, at filesystem precision.
    pub mtime: std::time::Duration,
}

/// The claimed sources and diagnostics from the same folder facts.
#[derive(Default)]
pub struct Discovery {
    /// Sources in game, edition, slug and path order.
    pub sources: Vec<Source>,
    /// Unrecognized or unreadable files and their reasons in path order.
    pub unknown: Vec<(PathBuf, String)>,
}

/// A game's finder claims individual files. The registry groups the results.
pub trait Finder: Send + Sync {
    /// The game it finds.
    fn game(&self) -> GameInfo;
    /// Its edition of a disc.
    fn disc(&self, disc: &Disc) -> Claim;
    /// Its edition of a loose map, or a reason to omit it.
    fn map(&self, map: &MapFile) -> Claim;
    /// The mode of a map belonging to this game.
    fn mode(&self, map: &MapFile) -> Mode;
    /// Its edition of a container index (`.utoc`) in a folder: a UE5
    /// IoStore install claimed by its head. Games without containers
    /// leave every file unclaimed.
    fn container(&self, _toc: &TocFile) -> Claim {
        Claim::Unclaimed
    }
    /// The level a claimed container index names. Only called for a file
    /// this finder claimed as a source.
    fn container_level(&self, toc: &TocFile) -> Level {
        Level { stem: toc.stem.clone(), mode: Mode::Shared }
    }
    /// The picture of level `stem` of `source`, as the encoded PNG or JPEG
    /// bytes the game's own files give it, read at run time from the
    /// user's disc, folder or store (`data` is the data root), or for a map
    /// whose files carry none, an official picture the game's crate keeps
    /// in the checkout.
    /// `None` when there is none; the caller draws its placeholder. Only
    /// called for a source of this game, off the UI thread.
    fn picture(&self, _source: &Found, _stem: &str, _data: &Path) -> Option<Vec<u8>> {
        None
    }
    /// The things level `stem` of `source` holds that can stand in a level,
    /// read from the map's own index at run time, before anything of it is
    /// converted. A game whose things cannot be named so has none. Only
    /// called for a source of this game, off the UI thread.
    fn things(&self, _source: &Found, _stem: &str) -> Result<Vec<Thing>, String> {
        Ok(Vec::new())
    }
}

/// A thing of a game's own map, under the name its conversion has.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Thing {
    /// The Halo 2 group it converts to (`vehi`, `char`).
    pub group: [u8; 4],
    /// Its path in the tag store, the game's prefix included
    /// (`halo1\vehicles\warthog\warthog`).
    pub path: String,
}

/// The finders, in registration order.
#[derive(Default)]
pub struct Registry(Vec<Box<dyn Finder>>);

impl Registry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a game's finder.
    pub fn register(&mut self, finder: Box<dyn Finder>) {
        self.0.push(finder);
    }

    /// The picture of `stem` of `source` from its game's finder.
    pub fn picture(&self, source: &Found, stem: &str, data: &Path) -> Option<Vec<u8>> {
        self.0.iter().filter(|f| f.game().key == source.game).find_map(|f| f.picture(source, stem, data))
    }

    /// The things of `stem` of `source` from its game's finder
    /// ([`Finder::things`]).
    pub fn things(&self, source: &Found, stem: &str) -> Result<Vec<Thing>, String> {
        self.0
            .iter()
            .find(|f| f.game().key == source.game)
            .map_or_else(|| Err(format!("no reader for {}", source.game)), |f| f.things(source, stem))
    }

    /// The registered games, in tab order.
    pub fn games(&self) -> Vec<GameInfo> {
        let mut games: Vec<GameInfo> = self.0.iter().map(|f| f.game()).collect();
        games.sort_by_key(|g| (g.order, g.key));
        games.dedup_by_key(|g| g.key);
        games
    }

    /// Every source of every finder, sorted by game order, then
    /// [`edition_rank`], then slug, then path.
    pub fn find(&self, facts: &Facts) -> Vec<Found> {
        self.discover(facts).sources.into_iter().map(|s| s.found).collect()
    }

    /// Classify files once, grouping loose maps by folder and claimed edition.
    pub fn discover(&self, facts: &Facts) -> Discovery {
        let mut out = Discovery::default();
        for disc in &facts.discs {
            match self.claim(|f| f.disc(disc), || disc_reason(disc)) {
                Ok(Some((finder, slug, edition))) => {
                    let levels = disc.maps.iter().map(|m| level(finder, m)).collect();
                    out.sources.push(Source {
                        found: Found { game: finder.game().key, slug, edition, path: disc.path.clone(), levels },
                        files: vec![FileStamp { path: disc.path.clone(), bytes: disc.bytes, mtime: disc.mtime }],
                    });
                }
                Err(reason) => out.unknown.push((disc.path.clone(), reason)),
                Ok(None) => {}
            }
        }
        for dir in &facts.dirs {
            let mut groups = std::collections::BTreeMap::new();
            for map in &dir.maps {
                match self.claim(|f| f.map(map), || map_reason(map)) {
                    Ok(Some((finder, slug, edition))) => {
                        let game = finder.game().key;
                        let s = groups.entry((game, slug)).or_insert_with(|| Source {
                            found: Found { game, slug, edition, path: dir.path.clone(), levels: Vec::new() },
                            files: Vec::new(),
                        });
                        s.found.levels.push(level(finder, map));
                        s.files.push(FileStamp { path: map.path.clone(), bytes: map.bytes, mtime: map.mtime });
                    }
                    Err(reason) => out.unknown.push((map.path.clone(), reason)),
                    Ok(None) => {}
                }
            }
            for toc in &dir.tocs {
                match self.claim(|f| f.container(toc), || toc_reason(toc)) {
                    Ok(Some((finder, slug, edition))) => {
                        let game = finder.game().key;
                        let s = groups.entry((game, slug)).or_insert_with(|| Source {
                            found: Found { game, slug, edition, path: dir.path.clone(), levels: Vec::new() },
                            files: Vec::new(),
                        });
                        let entry = finder.container_level(toc);
                        s.found.levels.push(entry);
                        s.files.push(FileStamp { path: toc.path.clone(), bytes: toc.bytes, mtime: toc.mtime });
                    }
                    Err(reason) => out.unknown.push((toc.path.clone(), reason)),
                    Ok(None) => {}
                }
            }
            out.sources.extend(groups.into_values());
        }
        let games = self.games();
        let order = |key: &str| games.iter().position(|g| g.key == key).unwrap_or(usize::MAX);
        out.sources.sort_by(|a, b| {
            let (a, b) = (&a.found, &b.found);
            (order(a.game), edition_rank(a.edition), a.slug, &a.path)
                .cmp(&(order(b.game), edition_rank(b.edition), b.slug, &b.path))
        });
        out.unknown.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn claim(&self, probe: impl Fn(&dyn Finder) -> Claim, fallback: impl FnOnce() -> String)
        -> Result<Option<(&dyn Finder, &'static str, &'static str)>, String>
    {
        let mut resource = false;
        let mut reason = None;
        for finder in &self.0 {
            match probe(finder.as_ref()) {
                Claim::Source(slug, edition) => return Ok(Some((finder.as_ref(), slug, edition))),
                Claim::Resource => resource = true,
                Claim::Rejected(why) => reason = Some(why),
                Claim::Unclaimed => {}
            }
        }
        if resource { Ok(None) } else { Err(reason.unwrap_or_else(fallback)) }
    }
}

fn level(finder: &dyn Finder, map: &MapFile) -> Level {
    Level { stem: map.stem.clone(), mode: finder.mode(map) }
}

fn disc_reason(disc: &Disc) -> String {
    match &disc.layout {
        Layout::Unknown(reason) => reason.clone(),
        Layout::Xbox { title_id, title_name } => format!("Xbox disc, title {title_id:08X} ({title_name}): not a game this installs"),
        _ => "disc image not claimed by any registered game".into(),
    }
}

fn toc_reason(toc: &TocFile) -> String {
    if toc.head.len() < 16 {
        return format!("{} bytes: too short for a container index", toc.head.len());
    }
    "container index not claimed by any registered game".into()
}

fn map_reason(map: &MapFile) -> String {
    if let Some(reason) = &map.error {
        return reason.clone();
    }
    let head = &map.head;
    let Some(version) = head.get(4..8) else {
        return format!("{} bytes: too short for a map header", head.len());
    };
    let word = [version[0], version[1], version[2], version[3]];
    let (magic, version) = match &head[..4] {
        b"head" => ("head", u32::from_be_bytes(word)),
        b"daeh" => ("daeh", u32::from_le_bytes(word)),
        _ => return "not a map: no `daeh` or `head` signature".into(),
    };
    format!("`{magic}` map, cache version {version}: not a version this reader knows")
}

/// The editions the picker knows, in the order it lists them: the console
/// discs first, then the maps on a PC. An edition not here sorts last.
pub const EDITIONS: [&str; 7] = ["Xbox", "Xbox 360", "Map pack", "Xbox DLC", "Xbox 360 DLC", "PC", "Custom Edition"];

/// Where an edition sorts ([`EDITIONS`]).
pub fn edition_rank(edition: &str) -> usize {
    EDITIONS.iter().position(|e| *e == edition).unwrap_or(EDITIONS.len())
}

/// The `.map` file of level `stem` in the folder `dir`, whatever the case of
/// its name.
pub fn map_file(dir: &Path, stem: &str) -> Option<PathBuf> {
    let files = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
    files.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"))).find(|p| stem_of(p).eq_ignore_ascii_case(stem))
}

/// The lower-case stem of a map path.
pub fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// A registry with Halo 2's finder only: the host game. Apps add each
/// other game's own (`<game>_<role>::register`).
pub fn host_registry() -> Registry {
    let mut r = Registry::new();
    host::register(&mut r);
    r
}

#[cfg(test)]
mod tests;
