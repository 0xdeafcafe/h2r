//! What there is to put in a film: the people and creatures, the props, the
//! sounds and the music of every level of the disc, read on a worker one
//! level at a time (docs/apps/studio/short-film.md, "What it lists"). A
//! thing that is in many levels is listed once, from the first that has it.
//! Nothing read here is written anywhere: a film keeps names.
//! A page has the files of one level, the open one, and lists that alone.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc::{self, Receiver, TryRecvError};

use map::{FourCC, TagId};
use short_film::Animation;

use crate::app::App;
#[cfg(not(feature = "native"))]
use crate::app::art_reads::is_reading;
use crate::app::edited_map::AnyMap;
use crate::app::pose::characters_in;
#[cfg(feature = "native")]
use crate::app::tag_browse::Locator;

/// The groups a prop is of.
const PROPS: [&str; 8] = ["scen", "bloc", "mach", "ctrl", "eqip", "weap", "vehi", "proj"];
/// Where a `bipd` keeps how high its eyes are as it stands
/// (`sim-tags`, `STANDING_CAMERA_HEIGHT`).
const EYES: usize = 0x218;
/// As high as the eyes of one that does not say.
const USUAL_EYES: f64 = 0.6;

/// Before the name of what is nowhere to be found.
pub(super) const NOT_IN: &str = if cfg!(feature = "native") { "No level of this disc has" } else { "The open level does not have" };

/// An animation of somebody.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub name: String,
    pub seconds: f64,
}

/// Someone, or a thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// As a film names it: `bipd:objects/characters/marine/marine`.
    pub model: String,
    pub name: String,
    pub map: String,
    pub object: TagId,
    /// From the floor to the eyes, in world units.
    pub eyes: f64,
    /// The animation graph's path.
    pub graph: String,
    pub moves: Arc<[Move]>,
}

impl Body {
    /// The first of its moves with every word of one of `wants`, those
    /// before better.
    fn pick(&self, wants: &[&[&str]]) -> Option<Animation> {
        let name = wants.iter().find_map(|words| self.moves.iter().find(|m| words.iter().all(|w| m.name.split([':', '_', ' ']).any(|part| part == *w))))?;
        Some(Animation::Clip { graph: self.graph.clone(), name: name.name.clone(), looped: true })
    }

    /// Him as a film takes him.
    pub fn cast(&self) -> film_desk::Cast {
        film_desk::Cast {
            name: self.name.clone(),
            model: self.model.clone(),
            map: Some(self.map.clone()),
            variant: None,
            head_height: self.eyes,
            idle: self.pick(&[&["unarmed", "idle"], &["pistol", "idle"], &["rifle", "idle"], &["idle"]]),
            walk: self.pick(&[&["unarmed", "move", "front"], &["pistol", "move", "front"], &["rifle", "move", "front"], &["move", "front"], &["walk"]]),
            dance: self.pick(&[&["dance"], &["cheer"], &["celebrate"], &["berserk"], &["taunt"], &["wave"]]),
        }
    }
}

/// What a sound is, by where the game keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Steps,
    Things,
    Creatures,
    Music,
    Talk,
}

impl Kind {
    pub const fn words(self) -> &'static str {
        match self {
            Self::Steps => "Feet and falls",
            Self::Things => "Things",
            Self::Creatures => "Creatures",
            Self::Music => "Music",
            Self::Talk => "Talk",
        }
    }

    fn of(path: &str) -> Self {
        let has = |words: &[&str]| words.iter().any(|w| path.contains(w));
        if has(&["\\music\\", "music\\"]) {
            Self::Music
        } else if has(&["dialog"]) {
            Self::Talk
        } else if has(&["footstep", "foley", "bodyfall", "body_fall", "material_effects", "impact"]) {
            Self::Steps
        } else if has(&["character", "creature", "biped"]) {
            Self::Creatures
        } else {
            Self::Things
        }
    }
}

/// A sound of the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// The tag's path, which a film keeps.
    pub path: String,
    pub name: String,
    pub map: String,
    pub tag: TagId,
    pub kind: Kind,
}

/// A level read, or why it was not.
struct Read {
    map: String,
    people: Vec<Body>,
    props: Vec<Body>,
    sounds: Vec<Sound>,
    failed: Option<String>,
}

impl Read {
    fn failed(map: String, why: String) -> Self {
        Self { map, people: Vec::new(), props: Vec::new(), sounds: Vec::new(), failed: Some(why) }
    }
}

#[derive(Default)]
pub struct Found {
    source: Option<PathBuf>,
    pub people: Vec<Body>,
    pub props: Vec<Body>,
    pub sounds: Vec<Sound>,
    /// Levels a film can stand in, by their file's name.
    pub levels: Vec<String>,
    /// Those read so far, and all there are.
    pub read: [usize; 2],
    /// The one that is read now.
    pub reading: Option<String>,
    pub failed: Vec<String>,
    have: HashSet<String>,
    #[cfg(feature = "native")]
    rx: Option<Receiver<Read>>,
}

fn leaf(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// `odst_johnson` as it is read: `Odst johnson`.
pub fn nice(name: &str) -> String {
    let name = leaf(name).replace('_', " ");
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn named(group: &str, path: &str) -> String {
    format!("{group}:{}", path.replace('\\', "/"))
}

fn moves(map: &mut AnyMap, graph: TagId) -> Arc<[Move]> {
    let Ok(read) = tags::anim::AnimationGraph::read(map, graph) else { return Arc::default() };
    let strings = map.strings();
    let one = |a: &tags::anim::Animation| {
        let name = a.name.resolve(strings).ok()??.to_owned();
        Some(Move { name, seconds: f64::from(a.frame_count.max(1)) / 30.0 })
    };
    read.animations.iter().filter_map(one).collect()
}

fn read_level(map: &mut AnyMap, name: &str, have: &mut HashSet<String>) -> Result<Read, String> {
    let mut out = Read { map: name.to_owned(), people: Vec::new(), props: Vec::new(), sounds: Vec::new(), failed: None };
    for row in characters_in(map)? {
        let model = named(&row.group, &row.name);
        if !matches!(row.group.as_str(), "bipd" | "crea") || !have.insert(model.clone()) {
            continue;
        }
        let eyes = if row.group == "bipd" {
            let bytes = map.read_tag_bytes(row.object).unwrap_or_default();
            bytes.get(EYES..EYES + 4).and_then(|b| b.try_into().ok()).map(f32::from_le_bytes)
        } else {
            None
        };
        let eyes = eyes.filter(|h| (0.05..10.0).contains(h)).map_or(USUAL_EYES, f64::from);
        let graph = map.tags().iter().find(|t| t.id == row.graph).and_then(|t| t.name.clone()).unwrap_or_default();
        let moves = moves(map, row.graph);
        out.people.push(Body { name: nice(&row.name), model, map: name.to_owned(), object: row.object, eyes, graph, moves });
    }
    let groups = PROPS.map(|g| FourCC(g.as_bytes().try_into().expect("four letters")));
    for tag in map.tags().iter() {
        let Some(path) = &tag.name else { continue };
        if let Some(n) = groups.iter().position(|g| *g == tag.group) {
            let model = named(PROPS[n], path);
            if have.insert(model.clone()) {
                out.props.push(Body { name: nice(path), model, map: name.to_owned(), object: tag.id, eyes: 0.0, graph: String::new(), moves: Arc::default() });
            }
        } else if tag.group == FourCC(*b"snd!") && have.insert(format!("snd!:{path}")) {
            out.sounds.push(Sound { path: path.clone(), name: nice(path), map: name.to_owned(), tag: tag.id, kind: Kind::of(path) });
        }
    }
    Ok(out)
}

impl Found {
    #[cfg(feature = "native")]
    pub fn reading(&self) -> bool {
        self.rx.is_some()
    }

    #[cfg(not(feature = "native"))]
    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub fn person(&self, model: &str) -> Option<&Body> {
        self.people.iter().find(|b| b.model == model)
    }

    pub fn body(&self, model: &str) -> Option<&Body> {
        self.person(model).or_else(|| self.props.iter().find(|b| b.model == model))
    }

    pub fn sound(&self, path: &str) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.path == path)
    }

    /// Those with every word of `find` in their name or their path.
    pub fn matching<'a>(all: &'a [Body], find: &str) -> Vec<&'a Body> {
        let words: Vec<String> = find.split_whitespace().map(str::to_lowercase).collect();
        all.iter().filter(|b| words.iter().all(|w| b.name.to_lowercase().contains(w) || b.model.contains(w.as_str()))).collect()
    }

    #[cfg(feature = "native")]
    fn take(&mut self) {
        let mut news = false;
        while let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(read) => {
                    self.put(read);
                    news = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => (self.rx, self.reading) = (None, None),
            }
        }
        if news {
            self.sort();
        }
    }

    /// What the next level has goes in the lists.
    fn put(&mut self, read: Read) {
        self.read[0] += 1;
        self.reading = self.levels.get(self.read[0]).cloned();
        self.failed.extend(read.failed.map(|why| format!("{}: {why}", read.map)));
        for body in read.people {
            if self.have.insert(body.model.clone()) {
                self.people.push(body);
            }
        }
        self.props.extend(read.props);
        self.sounds.extend(read.sounds);
    }

    fn sort(&mut self) {
        self.people.sort_by(|a, b| a.name.cmp(&b.name));
        self.props.sort_by(|a, b| a.name.cmp(&b.name));
        self.sounds.sort_by(|a, b| a.name.cmp(&b.name));
    }
}

impl App {
    /// The lists for the disc that is open: started the first time they are
    /// asked for, and longer as each level is read.
    #[cfg(feature = "native")]
    pub(crate) fn film_found(&mut self) -> &Found {
        let source = self.film_source();
        if self.film.found.source != source {
            let mut found = Found { source: source.clone(), ..Found::default() };
            if let Some(from) = self.source() {
                let names = from.map_names();
                let at = Locator::new(from, &names);
                let (tx, rx) = mpsc::channel();
                let read = names.clone();
                let spawned = std::thread::Builder::new().name("studio-film-lists".into()).spawn(move || {
                    let mut have = HashSet::new();
                    for name in read {
                        let level = at.open_map(&name).and_then(|(mut map, _files)| read_level(&mut map, &name, &mut have));
                        let level = level.unwrap_or_else(|why| Read::failed(name, why));
                        if tx.send(level).is_err() {
                            return;
                        }
                    }
                });
                (found.read, found.reading) = ([0, names.len()], names.first().cloned());
                found.levels = names;
                match spawned {
                    Ok(_) => found.rx = Some(rx),
                    Err(why) => found.failed.push(format!("The levels could not be read: {why}")),
                }
            }
            self.film.found = found;
        }
        self.film.found.take();
        &self.film.found
    }

    /// The lists of the open level, as soon as its bytes are here.
    #[cfg(not(feature = "native"))]
    pub(crate) fn film_found(&mut self) -> &Found {
        let source = self.film_source();
        if self.film.found.source != source {
            let levels: Vec<String> = source.iter().filter_map(|_| self.loaded_map().map(str::to_owned)).collect();
            self.film.found = Found { source, read: [0, levels.len()], reading: levels.first().cloned(), levels, ..Found::default() };
        }
        if let Some(level) = self.film.found.reading.clone() {
            let read = self.disc().read(("film lists", self.level), || {
                let (mut map, _files) = self.shown_map()?.open()?;
                read_level(&mut map, &level, &mut HashSet::new())
            });
            match read {
                Err(why) if is_reading(&why) => {}
                read => {
                    self.film.found.put(read.unwrap_or_else(|why| Read::failed(level, why)));
                    self.film.found.sort();
                }
            }
        }
        &self.film.found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_as_words() {
        assert_eq!(nice(r"objects\characters\marine\marine_johnson"), "Marine johnson");
        assert_eq!(named("scen", r"objects\a\b"), "scen:objects/a/b");
    }

    #[test]
    fn a_sound_is_filed_by_where_the_game_keeps_it() {
        assert_eq!(Kind::of(r"sound\music\03a\03a_02"), Kind::Music);
        assert_eq!(Kind::of(r"sound\dialog\combat\grunt\x"), Kind::Talk);
        assert_eq!(Kind::of(r"sound\materials\footsteps\walk"), Kind::Steps);
        assert_eq!(Kind::of(r"sound\weapons\pistol\fire"), Kind::Things);
    }

    #[test]
    fn he_stands_and_walks_with_what_he_has() {
        let moves = ["combat:rifle:idle", "combat:pistol:idle", "combat:pistol:move_front", "combat:any:cheer"].map(|name| Move { name: name.to_owned(), seconds: 1.0 });
        let body = Body { model: "bipd:x".to_owned(), name: "X".to_owned(), map: "a".to_owned(), object: TagId(1), eyes: 0.6, graph: "g".to_owned(), moves: moves.into() };
        let name = |a: Option<Animation>| match a {
            Some(Animation::Clip { name, .. }) => name,
            _ => String::new(),
        };
        let cast = body.cast();
        assert_eq!([name(cast.idle), name(cast.walk), name(cast.dance)], ["combat:pistol:idle", "combat:pistol:move_front", "combat:any:cheer"]);
    }
}
