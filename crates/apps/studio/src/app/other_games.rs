//! What Halo 1 and Halo 3 have to place, for the Library's game switch and
//! `other_games.*` (docs/apps/studio/other-games.md).
//!
//! A [`Shelf`] is one game's things: those its store holds converted
//! ([`super::cross_game::Converted`]) and, for the levels the store does not
//! hold, those their maps on the player's own disc name
//! (`level_sources::Finder::things`). It is read on a thread and kept in
//! memory, and read again when the disc folder or the store changes.
//!
//! Taking a thing the store does not hold converts its source, which is the
//! install the Games page runs, and takes it when that ends.
//! The level stores a reference to it: a take from the converted level that
//! has it ([`super::place_bring`]), never its geometry.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

use ::tags::repo::TagKey;
use ::workspace::edits::key_text;
use cmd_import::{Kind as SourceKind, Status};
use h1_store::key::Game;
use level_palettes::names::plain_path;
use level_sources::Registry;
use map::FourCC;

use super::App;
use super::cross_game::{Availability, Converted, read_kept};
use super::world_tool::WorldTool;

/// What a thing is, in the order they are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Characters,
    Vehicles,
    Weapons,
    Equipment,
    Scenery,
    Crates,
    Machines,
    Controls,
    Creatures,
    Sounds,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Characters,
        Kind::Vehicles,
        Kind::Weapons,
        Kind::Equipment,
        Kind::Scenery,
        Kind::Crates,
        Kind::Machines,
        Kind::Controls,
        Kind::Creatures,
        Kind::Sounds,
    ];

    /// The kind of a tag of `group`. A body on its own (`bipd`) is not
    /// placed: the character that has it is.
    pub fn of(group: FourCC) -> Option<Kind> {
        Some(match &group.0 {
            b"char" => Kind::Characters,
            b"vehi" => Kind::Vehicles,
            b"weap" => Kind::Weapons,
            b"eqip" => Kind::Equipment,
            b"scen" => Kind::Scenery,
            b"bloc" => Kind::Crates,
            b"mach" => Kind::Machines,
            b"ctrl" => Kind::Controls,
            b"crea" => Kind::Creatures,
            b"ssce" => Kind::Sounds,
            _ => return None,
        })
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Characters => "characters",
            Kind::Vehicles => "vehicles",
            Kind::Weapons => "weapons",
            Kind::Equipment => "equipment",
            Kind::Scenery => "scenery",
            Kind::Crates => "crates",
            Kind::Machines => "machines",
            Kind::Controls => "controls",
            Kind::Creatures => "creatures",
            Kind::Sounds => "sounds",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::Characters => "Characters",
            Kind::Vehicles => "Vehicles",
            Kind::Weapons => "Weapons",
            Kind::Equipment => "Equipment",
            Kind::Scenery => "Scenery",
            Kind::Crates => "Crates",
            Kind::Machines => "Machines",
            Kind::Controls => "Controls",
            Kind::Creatures => "Creatures",
            Kind::Sounds => "Sounds",
        }
    }

    pub fn of_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == key)
    }
}

/// Whether a thing can be taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// The store holds it: it can be placed at once.
    Ready,
    /// It is on the disc of this source (its id) and converts when it is
    /// first taken.
    OnDisc(String),
    /// It cannot be used, and why.
    Broken(String),
}

impl State {
    /// The agent API's word.
    pub fn id(&self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::OnDisc(_) => "on_disc",
            State::Broken(_) => "broken",
        }
    }
}

/// One thing of another game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    /// What the palettes would call it: `tag:<group>:<path>`.
    pub id: String,
    pub key: TagKey,
    pub name: String,
    pub kind: Kind,
    pub state: State,
    /// The levels that have it, by stem. For a ready one, those that hold it
    /// cleanly, the one its picture and model are read from first.
    pub levels: Vec<String>,
    /// For a ready vehicle, the Halo 2 vehicle whose physics it can run in
    /// place of its own game's ([`super::place_bring`]), or why it has no
    /// such choice.
    pub physics: Option<Result<TagKey, String>>,
}

impl Thing {
    /// Whether every word of `find` is in its name, its path or its kind.
    pub fn fits(&self, find: &str) -> bool {
        let all = format!("{} {} {}", self.name, self.key.path, self.kind.title()).to_lowercase();
        find.to_lowercase().split_whitespace().all(|w| all.contains(w))
    }
}

/// One game's things, by kind and then name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    pub things: Vec<Thing>,
    /// The levels that could not be read, and why.
    pub problems: Vec<String>,
}

impl Shelf {
    pub fn get(&self, id: &str) -> Option<&Thing> {
        self.things.iter().find(|t| t.id.eq_ignore_ascii_case(id))
    }
}

/// How a game's shelf stands.
#[derive(Clone, Debug)]
pub enum Stand {
    /// It is being read for the first time.
    Reading,
    Here(Arc<Shelf>),
    /// Nothing of the game is at hand, and what to do about it.
    Missing(String),
}

/// What taking a thing did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Took {
    /// It is in hand: a click in the picture puts one down.
    InHand,
    /// It went into the level's package. What it said.
    Brought(String),
    /// Its source converts first.
    Converting(String),
}

/// A thing asked for before it is converted.
struct Wanted {
    game: Game,
    id: String,
    name: String,
    /// Its source, by id.
    source: String,
    /// The source is converted: the next shelf has the thing or has not.
    ended: bool,
}

#[derive(Default)]
pub(crate) struct OtherGames {
    shelves: BTreeMap<&'static str, Arc<Shelf>>,
    /// The games whose shelf is not of the folder and the store as they are.
    stale: BTreeSet<&'static str>,
    reading: Option<(Game, Receiver<Shelf>)>,
    wanted: Option<Wanted>,
}

impl OtherGames {
    /// The disc folder or a store changed.
    pub(super) fn changed(&mut self) {
        self.stale.extend(self.shelves.keys().copied());
        // What is being read is of the folder as it was.
        self.stale.extend(self.reading.as_ref().map(|(game, _)| game.dir()));
    }

    /// The shelf as it was last read.
    pub(crate) fn held(&self, game: Game) -> Option<&Arc<Shelf>> {
        self.shelves.get(game.dir())
    }

    /// The thing that is taken once its source is converted.
    pub(crate) fn wanted(&self, game: Game) -> Option<&str> {
        self.wanted.as_ref().filter(|w| w.game == game).map(|w| w.name.as_str())
    }
}

/// A source to list: its id and what the finders found.
struct Listed {
    id: String,
    found: level_sources::Found,
}

/// One tag on the way to being a [`Thing`].
struct Raw {
    state: State,
    levels: Vec<String>,
}

/// Reads `game`'s shelf from the tags tree at `root` and `sources`. `data`
/// has the packages.
fn read(game: Game, root: PathBuf, data: &Path, sources: &[Listed], registry: &Registry) -> Shelf {
    let store = read_kept(&root);
    let mut raw: BTreeMap<TagKey, Raw> = converted(game, &store);
    let mut problems = Vec::new();
    for source in sources {
        for level in &source.found.levels {
            if store.holds_level(game, &level.stem) {
                continue;
            }
            match registry.things(&source.found, &level.stem) {
                Ok(things) => {
                    for t in things {
                        let key = TagKey::new(FourCC(t.group), &t.path);
                        if Kind::of(key.group).is_none() {
                            continue;
                        }
                        let held = raw
                            .entry(key)
                            .or_insert_with(|| Raw { state: State::OnDisc(source.id.clone()), levels: Vec::new() });
                        // A thing already converted is told by the levels it
                        // converted in.
                        if matches!(held.state, State::OnDisc(_)) && !held.levels.contains(&level.stem) {
                            held.levels.push(level.stem.clone());
                        }
                    }
                }
                Err(why) => problems.push(why),
            }
        }
    }
    let mut things = named(game, raw);
    let mut vehicles = things.iter_mut().filter(|t| t.kind == Kind::Vehicles && t.state == State::Ready).peekable();
    if vehicles.peek().is_some() {
        let (sandboxes, _) = ::workspace::sandbox::of_set(&super::assets::read_set(data).loaded());
        for t in vehicles {
            t.physics = Some(::workspace::take::halo2_physics(&root, &sandboxes, &t.key));
        }
    }
    Shelf { things, problems }
}

/// What the store holds of `game`, or tried to.
fn converted(game: Game, store: &Converted) -> BTreeMap<TagKey, Raw> {
    let mut raw = BTreeMap::new();
    for key in store.tags.keys().filter(|k| super::cross_game::game_of(k) == Some(game) && Kind::of(k.group).is_some()) {
        let levels: Vec<String> = store.clean(key).map(|p| p.map.clone()).collect();
        let (state, levels) = match store.judge(key) {
            (Availability::Blocked, why) => (State::Broken(why), Vec::new()),
            _ => (State::Ready, levels),
        };
        raw.insert(key.clone(), Raw { state, levels });
    }
    // The level with the most of them first, so that few levels are opened
    // for all the pictures.
    let mut has: BTreeMap<String, usize> = BTreeMap::new();
    for level in raw.values().flat_map(|r| &r.levels) {
        *has.entry(level.clone()).or_default() += 1;
    }
    for r in raw.values_mut() {
        r.levels.sort_by(|a, b| has[b].cmp(&has[a]).then_with(|| a.cmp(b)));
    }
    raw
}

/// The things of `raw` under plain names, by kind and then name.
fn named(game: Game, raw: BTreeMap<TagKey, Raw>) -> Vec<Thing> {
    let mut of: BTreeMap<Kind, Vec<(TagKey, Raw)>> = BTreeMap::new();
    for (key, r) in raw {
        if let Some(kind) = Kind::of(key.group) {
            of.entry(kind).or_default().push((key, r));
        }
    }
    let mut out = Vec::new();
    for (kind, rows) in of {
        let own = |key: &TagKey| plain_path(key.path.strip_prefix(game.prefix()).unwrap_or(&key.path));
        let paths: Vec<String> = rows.iter().map(|(key, _)| own(key)).collect();
        let names = forge::palette::names(&paths);
        let mut things: Vec<Thing> = rows
            .into_iter()
            .zip(names)
            .map(|((key, r), name)| Thing { id: format!("tag:{}", key_text(&key)), key, name, kind, state: r.state, levels: r.levels, physics: None })
            .collect();
        things.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
        out.append(&mut things);
    }
    out
}

impl App {
    /// The sources of the disc folder that hold `game`'s levels and can be
    /// converted.
    fn other_sources(&self, game: Game) -> Vec<Listed> {
        let Some(found) = self.content() else { return Vec::new() };
        let of = |f: &level_sources::Found| {
            let kind = SourceKind::from_slug(f.slug).filter(|k| f.game == game.dir() && k.status() == Status::Supported)?;
            Some(Listed { id: kind.source_id(&f.path), found: f.clone() })
        };
        found.levels.iter().filter_map(of).collect()
    }

    /// Why there is nothing of `game`, and what to do about it.
    fn other_missing(&self, game: Game) -> String {
        let name = game.label();
        let Some(folder) = self.content_folder() else {
            return format!("No disc folder is set, so there is no {name} disc to read. Choose one on the Games page.");
        };
        let at = folder.display();
        if self.content().is_some_and(|f| f.folder_error.is_some()) {
            return format!("The disc folder {at} cannot be read, so there is no {name} disc. Choose another on the Games page.");
        }
        format!("There is no {name} disc in {at}. Put your own disc image, or a folder of its maps, there and look again.")
    }

    /// How `game`'s shelf stands. The first call starts reading it.
    pub fn other_game(&mut self, game: Game) -> Stand {
        self.poll_other_games();
        let dir = game.dir();
        let looking = self.content().is_none() && self.content_scanning();
        let fresh = self.other_games.shelves.contains_key(dir) && !self.other_games.stale.contains(dir);
        if !fresh && !looking && self.other_games.reading.is_none() {
            self.read_other_game(game);
        }
        match self.other_games.shelves.get(dir) {
            Some(shelf) if !shelf.things.is_empty() || !shelf.problems.is_empty() => Stand::Here(shelf.clone()),
            Some(_) if fresh && self.other_sources(game).is_empty() => Stand::Missing(self.other_missing(game)),
            Some(shelf) if fresh => Stand::Here(shelf.clone()),
            _ => Stand::Reading,
        }
    }

    /// Read `game`'s shelf again: the player put a disc in the folder.
    pub fn other_look_again(&mut self, game: Game) {
        self.other_games.stale.insert(game.dir());
    }

    fn read_other_game(&mut self, game: Game) {
        let (root, data, sources) = (self.tags_root(), self.data_root(), self.other_sources(game));
        let (tx, rx) = mpsc::channel();
        self.other_games.stale.remove(game.dir());
        let started = std::thread::Builder::new().name("studio-other-games".into()).spawn(move || {
            let _ = tx.send(read(game, root, &data, &sources, &super::level_catalog::registry()));
        });
        match started {
            Ok(_) => self.other_games.reading = Some((game, rx)),
            Err(e) => {
                let problems = vec![format!("{} cannot be read in the background: {e}", game.label())];
                self.other_games.shelves.insert(game.dir(), Arc::new(Shelf { things: Vec::new(), problems }));
            }
        }
    }

    /// Between frames: take a shelf that was read, and the thing that waited
    /// for it.
    pub(super) fn poll_other_games(&mut self) {
        if let Some((game, rx)) = &self.other_games.reading {
            let (game, read) = (*game, rx.try_recv());
            let shelf = match read {
                Ok(shelf) => shelf,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    Shelf { things: Vec::new(), problems: vec![format!("reading what {} has stopped short", game.label())] }
                }
            };
            self.other_games.reading = None;
            self.other_games.shelves.insert(game.dir(), Arc::new(shelf));
        }
        let Some(game) = self.other_games.wanted.as_ref().filter(|w| w.ended).map(|w| w.game) else { return };
        if self.other_games.stale.contains(game.dir()) || self.other_games.held(game).is_none() {
            self.read_other_game(game);
            return;
        }
        let Some(wanted) = self.other_games.wanted.take() else { return };
        let state = self.other_games.held(game).and_then(|s| s.get(&wanted.id)).map(|t| t.state.clone());
        match state {
            // Another tool in use stays in hand.
            Some(State::Ready) if wanted.id.starts_with("tag:char:") || matches!(self.world_tool(), WorldTool::Select | WorldTool::Place) => match self.other_take(game, &wanted.id) {
                Ok(Took::Brought(said)) => self.info(said),
                Ok(_) => self.info(format!("{} is converted and in hand: click in the picture to place it", wanted.name)),
                Err(why) => self.info(format!("{} is converted. {why}", wanted.name)),
            },
            Some(State::Ready) => self.info(format!("{} is converted: take it from the Library to place it", wanted.name)),
            Some(State::Broken(why)) => self.error(format!("{} did not convert: {why}", wanted.name)),
            _ => self.error(format!("{} did not convert: {} has no copy of it", wanted.name, game.label())),
        }
    }

    /// An install ended: `source`'s, with why it failed.
    pub(super) fn other_games_installed(&mut self, source: &str, failed: Option<&str>) {
        self.other_games.changed();
        let Some(wanted) = self.other_games.wanted.as_mut().filter(|w| w.source == source) else { return };
        match failed {
            None => wanted.ended = true,
            Some(why) => {
                let said = format!("{} is not here: converting its disc failed ({why})", wanted.name);
                self.other_games.wanted = None;
                self.error(said);
            }
        }
    }

    /// Take thing `id` of `game`: in hand to place, into the level's package
    /// when it is a character, or once its source is converted.
    pub fn other_take(&mut self, game: Game, id: &str) -> Result<Took, String> {
        let shelf = self.other_games.held(game).cloned().ok_or_else(|| format!("what {} has is still being read", game.label()))?;
        let thing = shelf.get(id).ok_or_else(|| format!("{} has no {id}", game.label()))?;
        if !self.session.is_open() {
            return Err("Open the level it goes in first".into());
        }
        match &thing.state {
            State::Broken(why) => Err(format!("{} cannot be used: {why}", thing.name)),
            State::OnDisc(source) => self.other_convert(game, thing, source).map(Took::Converting),
            State::Ready if thing.kind == Kind::Characters => {
                if self.placing_tag(&thing.id).is_ok() {
                    return Ok(Took::Brought(format!("the level has {} already: Squads puts it down", thing.name)));
                }
                if let Some(why) = self.bring_refusal() {
                    return Err(why);
                }
                self.bring_dropped(&thing.key).map(Took::Brought)
            }
            State::Ready => {
                if let Some(why) = self.bring_refusal().filter(|_| self.placing_tag(&thing.id).is_err()) {
                    return Err(why);
                }
                self.take_world_tool(WorldTool::Place)?;
                self.world.piece = Some(thing.id.clone());
                Ok(Took::InHand)
            }
        }
    }

    /// Convert `source` for `thing`, or wait for it when it is converting
    /// already.
    fn other_convert(&mut self, game: Game, thing: &Thing, source: &str) -> Result<String, String> {
        let running = self.content_progress().is_some_and(|p| p.source == source);
        if !running {
            self.imports_convert(game, Some(source), None, false)?;
        }
        let said = format!("Converting your {} disc. {} is ready to place when it is done.", game.label(), thing.name);
        self.other_games.wanted =
            Some(Wanted { game, id: thing.id.clone(), name: thing.name.clone(), source: source.to_owned(), ended: false });
        Ok(said)
    }

    /// The level a converted `key`'s picture and model are read from: the
    /// one its shelf puts first, else any that holds it cleanly.
    pub(super) fn converted_home(&self, key: &TagKey) -> Result<(Game, String), String> {
        let game = super::cross_game::game_of(key).ok_or("it is Halo 2's own")?;
        let id = format!("tag:{}", key_text(key));
        let first = self.other_games.held(game).and_then(|s| s.get(&id)).and_then(|t| t.levels.first().filter(|_| t.state == State::Ready).cloned());
        if let Some(stem) = first {
            return Ok((game, stem));
        }
        Ok((game, self.converted_tags().clean_donor(key, None)?.map.clone()))
    }

    /// Say `id` of `game`'s shelf can run the physics of `halo2` (tests).
    #[cfg(test)]
    pub(crate) fn other_games_physics_for_test(&mut self, game: Game, id: &str, halo2: &TagKey) {
        let shelf = self.other_games.shelves.get_mut(game.dir()).expect("the shelf is read");
        let thing = Arc::make_mut(shelf).things.iter_mut().find(|t| t.id == id).expect("it is on the shelf");
        thing.physics = Some(Ok(halo2.clone()));
    }

    /// Waits for what is being read (tests).
    #[cfg(test)]
    pub(crate) fn other_games_wait_for_test(&mut self) {
        if let Some((game, rx)) = self.other_games.reading.take() {
            let shelf = rx.recv().expect("the read ends");
            self.other_games.shelves.insert(game.dir(), Arc::new(shelf));
        }
        self.poll_other_games();
    }
}

#[cfg(test)]
#[path = "other_games_tests.rs"]
mod tests;
