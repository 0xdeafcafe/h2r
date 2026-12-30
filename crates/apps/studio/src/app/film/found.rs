//! What there is to put in a film: the people and creatures, the props, the
//! sounds and the music of every level of the disc, read on a worker one
//! level at a time (docs/apps/studio/short-film.md, "What it lists"). A
//! thing that is in many levels is listed once, from the first that has it.
//! Nothing read here is written anywhere: a film keeps names.
//! A page has the files of one level, the open one, and lists that alone.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc::{self, Receiver, TryRecvError};

use film_desk::who::{self, Variant};
use level_objects::host::change_colours_in;
use map::{FourCC, TagId};
use scenario_edit::native_view::preview::likeliest;
use scenario_edit::object_collision;
use short_film::Animation;
use tags::object::Context;

use crate::app::App;
#[cfg(not(feature = "native"))]
use crate::app::art_reads::is_reading;
use crate::app::edited_map::AnyMap;
use crate::app::pose::characters_of;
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

/// Someone in one of the looks he has, or a thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// As a film names it: `bipd:objects/characters/marine/marine`.
    pub model: String,
    /// His look. None is the one the game gives him when nothing says
    /// another.
    pub variant: Option<String>,
    /// Every variant that looks like this, by the game's own names.
    pub variants: Vec<String>,
    pub name: String,
    /// What he is listed under: his body, or himself when he has a name.
    pub group: String,
    pub map: String,
    pub object: TagId,
    /// From the floor to the eyes, in world units.
    pub eyes: f64,
    /// The animation graph's path.
    pub graph: String,
    pub moves: Arc<[Move]>,
}

impl Body {
    /// As a call, a drag and a pick name him (`film_desk::who`).
    pub fn key(&self) -> String {
        who::written(&self.model, self.variant.as_deref())
    }

    /// Every one of `words`, in small letters, is in his name, his path or
    /// what the game calls his look.
    fn has(&self, words: &[String]) -> bool {
        let name = self.name.to_lowercase();
        words.iter().all(|w| name.contains(w.as_str()) || self.model.to_lowercase().contains(w.as_str()) || self.variants.iter().any(|v| v.contains(w.as_str())))
    }

    /// The first of its moves with every word of one of `wants`, those
    /// before better: one done on his feet where he has it, since a driver's
    /// idle lies down in the air, and a step into another move is over at
    /// once.
    fn pick(&self, wants: &[&[&str]]) -> Option<Animation> {
        let says = |m: &Move, words: &[&str]| words.iter().all(|w| m.name.split([':', '_', ' ']).any(|part| part == *w));
        let on_his_feet = |m: &Move| matches!(m.name.split(':').next(), Some("combat" | "patrol")) && !m.name.contains(":2:");
        let of = |fits: &dyn Fn(&Move) -> bool| wants.iter().find_map(|words| self.moves.iter().find(|m| fits(m) && says(m, words)));
        let name = of(&on_his_feet).or_else(|| of(&|_| true))?;
        Some(Animation::Clip { graph: self.graph.clone(), name: name.name.clone(), looped: true })
    }

    /// Him as a film takes him.
    pub fn cast(&self) -> film_desk::Cast {
        film_desk::Cast {
            name: self.name.clone(),
            model: self.model.clone(),
            map: Some(self.map.clone()),
            variant: self.variant.clone(),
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

/// Somebody in one variant, as a level has him. Which of them make one row
/// is known when all the variants read so far are together ([`rows`]).
#[derive(Clone)]
struct Seen {
    body: Body,
    variant: Variant,
}

/// A level read, or why it was not.
struct Read {
    map: String,
    people: Vec<Seen>,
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
    seen: Vec<Seen>,
    /// Everybody, each body's looks together with the usual one first.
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

/// The variants `object`'s model has on this level that `new` takes, by
/// name. A level keeps only those it uses, so another may have more. A model
/// with none is one without a name.
fn variants_of(ctx: &Context, object: TagId, mut new: impl FnMut(Option<&str>) -> bool) -> Vec<Variant> {
    let Ok((definition, Some(model))) = object_collision::resolve(ctx, object) else { return Vec::new() };
    let usual = model.variant.index();
    let rows = model.tag.layers.first().map(|l| l.elements("variants")).unwrap_or(&[]);
    let named: Vec<_> = rows.iter().enumerate().filter_map(|(n, v)| v.sid("name").and_then(|(id, name)| Some((n, id, name.filter(|n| !n.is_empty())?)))).collect();
    if named.is_empty() {
        return if new(None) { vec![Variant { usual: true, ..Variant::default() }] } else { Vec::new() };
    }
    let one = |(n, id, name): (usize, tags::StringId, &str)| {
        let look = ctx.resolve_model(model.id, id).ok()?;
        // As it is drawn: the likeliest of what the game leaves to chance.
        let part = |r: &tags::object::RegionChoice| {
            let drawn = likeliest(&r.permutations).filter(|p| !p.hidden).and_then(|p| p.name.as_deref()).unwrap_or("-");
            format!("{}={drawn}", r.region.as_deref().unwrap_or_default())
        };
        Some(Variant {
            name: Some(name.to_owned()),
            usual: usual == Some(n),
            parts: look.regions.iter().map(part).collect::<Vec<_>>().join(" "),
            colours: format!("{:?}", change_colours_in(ctx, definition, Some(id))),
        })
    };
    named.into_iter().filter(|(_, _, name)| new(Some(*name))).filter_map(one).collect()
}

/// The rows everybody of `seen` makes: those of one body that look the same
/// are one (`film_desk::who::looks`).
fn rows(seen: &[Seen]) -> Vec<Body> {
    let mut rows = Vec::new();
    let mut done = BTreeSet::new();
    for Seen { body, .. } in seen {
        if !done.insert(body.model.as_str()) {
            continue;
        }
        let of: Vec<&Seen> = seen.iter().filter(|s| s.body.model == body.model).collect();
        let variants: Vec<Variant> = of.iter().map(|s| s.variant.clone()).collect();
        for look in who::looks(&body.name, &variants) {
            let Seen { body, variant } = of[look.of[0]];
            let names = look.of.iter().filter_map(|n| variants[*n].name.clone()).collect();
            rows.push(Body { variant: variant.name.clone().filter(|_| !variant.usual), variants: names, name: look.name, group: look.group, ..body.clone() });
        }
    }
    // The looks of one body stay in their order.
    rows.sort_by(|a, b| a.group.cmp(&b.group));
    rows
}

fn read_level(map: &mut AnyMap, name: &str, have: &mut HashSet<String>) -> Result<Read, String> {
    let mut out = Read { map: name.to_owned(), people: Vec::new(), props: Vec::new(), sounds: Vec::new(), failed: None };
    let ctx = Context::read(map).map_err(|e| format!("the map's tags: {e}"))?;
    for row in characters_of(&ctx) {
        if !matches!(row.group.as_str(), "bipd" | "crea") {
            continue;
        }
        let model = named(&row.group, &row.name);
        let variants = variants_of(&ctx, row.object, |variant| have.insert(who::written(&model, variant)));
        if variants.is_empty() {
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
        let body = Body { name: nice(&row.name), group: nice(&row.name), model, variant: None, variants: Vec::new(), map: name.to_owned(), object: row.object, eyes, graph, moves };
        out.people.extend(variants.into_iter().map(|variant| Seen { body: body.clone(), variant }));
    }
    let groups = PROPS.map(|g| FourCC(g.as_bytes().try_into().expect("four letters")));
    for tag in map.tags().iter() {
        let Some(path) = &tag.name else { continue };
        if let Some(n) = groups.iter().position(|g| *g == tag.group) {
            let model = named(PROPS[n], path);
            if have.insert(model.clone()) {
                let thing = Body { name: nice(path), group: nice(path), model, variant: None, variants: Vec::new(), map: name.to_owned(), object: tag.id, eyes: 0.0, graph: String::new(), moves: Arc::default() };
                out.props.push(thing);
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

    /// Whoever `who` names, as [`Body::key`] writes him or by any variant of
    /// his body. A body alone is its usual look, and until that is read
    /// whichever is.
    pub fn person(&self, who: &str) -> Option<&Body> {
        let (model, variant) = who::read(who);
        let mut looks = self.people.iter().filter(|b| b.model == model);
        match variant {
            Some(variant) => looks.find(|b| b.variants.iter().any(|v| v == variant)),
            None => looks.clone().find(|b| b.variant.is_none()).or_else(|| looks.next()),
        }
    }

    pub fn body(&self, who: &str) -> Option<&Body> {
        self.person(who).or_else(|| self.props.iter().find(|b| b.model == who))
    }

    /// Whoever moves as `person` does: his body in any look, for all of them
    /// have the same animations.
    pub fn mover(&self, person: &short_film::Person) -> Option<&Body> {
        self.person(&who::of(person)).or_else(|| self.person(&person.model))
    }

    /// The two a new film begins with, and what to say when somebody stands
    /// in for one of them: Johnson and a grunt, and once every level is read
    /// whoever there is.
    pub fn first_two(&self) -> (Vec<String>, Option<String>) {
        let called = |b: &&Body, word: &str| b.variants.iter().any(|v| v == word) || leaf(&b.model) == word;
        let like = |b: &&Body, word: &str| b.variants.iter().any(|v| v.contains(word)) || leaf(&b.model).contains(word);
        let mut two: Vec<&Body> = Vec::new();
        let mut gone = Vec::new();
        for (word, name) in [("johnson", "Sergeant Johnson"), ("grunt", "grunt")] {
            match self.people.iter().find(|b| called(b, word)).or_else(|| self.people.iter().find(|b| like(b, word))) {
                Some(body) => two.push(body),
                None => gone.push(name),
            }
        }
        if gone.is_empty() || self.reading() {
            return (two.into_iter().map(Body::key).collect(), None);
        }
        // Another body rather than another look, and a person before a bird.
        let mut others: Vec<&Body> = self.people.iter().collect();
        others.sort_by_key(|b| (!b.model.starts_with("bipd:"), b.moves.is_empty()));
        for body in others {
            if two.len() < 2 && two.iter().all(|t| t.model != body.model) {
                two.push(body);
            }
        }
        let names: Vec<&str> = two.iter().map(|b| b.name.as_str()).collect();
        let place = if cfg!(feature = "native") { "This disc" } else { "The open level" };
        let said = (!names.is_empty()).then(|| format!("{place} has no {}. The film begins with {}", gone.join(" and no "), names.join(" and ")));
        (two.into_iter().map(Body::key).collect(), said)
    }

    pub fn sound(&self, path: &str) -> Option<&Sound> {
        self.sounds.iter().find(|s| s.path == path)
    }

    /// Those with every word of `find` in their name or their path.
    pub fn matching<'a>(all: &'a [Body], find: &str) -> Vec<&'a Body> {
        let words: Vec<String> = find.split_whitespace().map(str::to_lowercase).collect();
        all.iter().filter(|b| b.has(&words)).collect()
    }

    /// `rows` with each body once, and the other looks of those that have
    /// more: a list shows the first and folds the rest away.
    pub fn folded<'a>(rows: &[&'a Body]) -> (Vec<&'a Body>, Vec<Vec<&'a Body>>) {
        let looks = || rows.chunk_by(|a, b| a.model == b.model && a.group == b.group);
        (looks().map(|of| of[0]).collect(), looks().filter(|of| of.len() > 1).map(|of| of[1..].to_vec()).collect())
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
        for seen in read.people {
            if self.have.insert(who::written(&seen.body.model, seen.variant.name.as_deref())) {
                self.seen.push(seen);
            }
        }
        self.people = rows(&self.seen);
        self.props.extend(read.props);
        self.sounds.extend(read.sounds);
    }

    fn sort(&mut self) {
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

    /// `path` in `variants`, each with its parts, as level `map` has it.
    fn seen(map: &str, path: &str, usual: &str, variants: &[(&str, &str)]) -> Vec<Seen> {
        let body = body(map, path);
        let one = |(name, parts): &(&str, &str)| Variant { name: Some((*name).to_owned()), usual: *name == usual, parts: (*parts).to_owned(), colours: String::new() };
        variants.iter().map(|v| Seen { body: body.clone(), variant: one(v) }).collect()
    }

    fn body(map: &str, path: &str) -> Body {
        Body {
            model: named("bipd", path),
            variant: None,
            variants: Vec::new(),
            name: nice(path),
            group: nice(path),
            map: map.to_owned(),
            object: TagId(1),
            eyes: 0.6,
            graph: "g".to_owned(),
            moves: Arc::default(),
        }
    }

    fn level(map: &str, people: Vec<Seen>) -> Read {
        Read { map: map.to_owned(), people, props: Vec::new(), sounds: Vec::new(), failed: None }
    }

    /// A disc whose second level alone has Johnson.
    fn disc() -> Found {
        let mut found = Found::default();
        let mut first = seen("a", r"people\marine", "default_nrl", &[("default_nrl", "perez"), ("sarge_grf", "morgan")]);
        first.push(Seen { body: body("a", r"people\lord_hood"), variant: Variant { usual: true, ..Variant::default() } });
        found.put(level("a", first));
        let mut second = seen("b", r"people\marine", "default_nrl", &[("default_nrl", "perez"), ("johnson", "johnson"), ("johnson_combat", "johnson")]);
        second.extend(seen("b", r"people\grunt", "minor_crz", &[("minor_crz", ""), ("minor_dop", "")]));
        found.put(level("b", second));
        found.sort();
        found
    }

    #[test]
    fn everybody_is_listed_by_body_and_look() {
        let found = disc();
        let rows: Vec<(&str, String, &str)> = found.people.iter().map(|b| (b.name.as_str(), b.key(), b.map.as_str())).collect();
        let row = |name, key: &str, map| (name, key.to_owned(), map);
        assert_eq!(
            rows,
            [
                row("Grunt", "bipd:people/grunt", "b"),
                row("Johnson", "bipd:people/marine#johnson", "b"),
                row("Lord hood", "bipd:people/lord_hood", "a"),
                row("Marine", "bipd:people/marine", "a"),
                row("Marine, sergeant", "bipd:people/marine#sarge_grf", "a"),
            ]
        );
        let names = |find: &str| Found::matching(&found.people, find).into_iter().map(|b| b.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("johnson"), ["Johnson"]);
        assert_eq!(names("marine johnson"), ["Johnson"], "his body finds him too");
        assert_eq!(names("marine sergeant"), ["Marine, sergeant"]);
        assert_eq!(names("marine"), ["Johnson", "Marine", "Marine, sergeant"]);
        let (each, more) = Found::folded(&Found::matching(&found.people, ""));
        assert_eq!(each.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Grunt", "Johnson", "Lord hood", "Marine"], "a list is a row for each body");
        assert_eq!(more.iter().flatten().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Marine, sergeant"]);
    }

    #[test]
    fn two_looks_of_one_body_are_two_people() {
        let found = disc();
        let name = |who: &str| found.person(who).map(|b| b.name.as_str());
        assert_eq!(name("bipd:people/marine"), Some("Marine"), "a body alone is as the game has it");
        assert_eq!(name("bipd:people/marine#johnson"), Some("Johnson"));
        assert_eq!(name("bipd:people/marine#johnson_combat"), Some("Johnson"), "each variant is in the row it looks like");
        assert_eq!(name("bipd:people/marine#default_nrl"), Some("Marine"));
        assert_eq!(name("bipd:people/marine#nobody"), None);
        let cast = found.person("bipd:people/marine#johnson").unwrap().cast();
        assert_eq!((cast.model.as_str(), cast.variant.as_deref(), cast.map.as_deref()), ("bipd:people/marine", Some("johnson"), Some("b")));
        assert_eq!(found.person("bipd:people/marine").unwrap().cast().variant, None);
    }

    #[test]
    fn a_body_whose_usual_look_is_not_read_yet_is_found_by_its_name() {
        let mut found = Found::default();
        found.put(level("a", seen("a", r"people\elite", "minor_scl", &[("zealot_scl", "gold")])));
        assert_eq!(found.person("bipd:people/elite").unwrap().key(), "bipd:people/elite#zealot_scl");
        found.put(level("b", seen("b", r"people\elite", "minor_scl", &[("minor_scl", "")])));
        assert_eq!(found.person("bipd:people/elite").unwrap().key(), "bipd:people/elite");
    }

    #[test]
    fn a_film_begins_with_johnson_and_a_grunt() {
        assert_eq!(disc().first_two(), (vec!["bipd:people/marine#johnson".to_owned(), "bipd:people/grunt".to_owned()], None));
    }

    #[test]
    fn without_johnson_somebody_stands_in_and_it_is_said() {
        let mut found = Found::default();
        let mut people = seen("a", r"people\grunt", "minor", &[("minor", ""), ("major", "red")]);
        people.extend(seen("a", r"people\brute", "minor", &[("minor", "")]));
        found.put(level("a", people));
        let (two, said) = found.first_two();
        assert_eq!(two, ["bipd:people/grunt", "bipd:people/brute"], "another body, not another grunt");
        assert!(said.unwrap().contains("has no Sergeant Johnson. The film begins with Grunt and Brute"));
        assert_eq!(Found::default().first_two(), (Vec::new(), None));
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_new_film_takes_a_body_or_one_of_its_looks() {
        use crate::app::film::Act;
        let temp = crate::app::shell_tests::Temp::new("film-who");
        let mut app = crate::app::shell_tests::app(&temp.0);
        // As if the level that is open were read, and nothing else were left.
        app.film.found = Found { source: app.film_source(), ..disc() };
        let looks = |app: &mut App| app.film_preview().unwrap().people.iter().map(|p| (p.name.clone(), p.variant.clone())).collect::<Vec<_>>();
        let johnson = ("Johnson".to_owned(), Some("johnson".to_owned()));
        assert_eq!(looks(&mut app), [johnson.clone(), ("Grunt".to_owned(), None)]);
        let draft = |who: &[&str]| Act::Draft { name: None, seconds: None, backdrop: None, who: Some(who.iter().map(|w| (*w).to_owned()).collect()), what: None };
        // As calls named somebody before there were looks, and as they do.
        app.film_act(&draft(&["bipd:people/marine", "bipd:people/marine#johnson"])).unwrap();
        assert_eq!(looks(&mut app), [("Marine".to_owned(), None), johnson]);
        assert!(app.film_act(&draft(&["bipd:people/marine#nobody"])).is_err());
    }

    /// `cargo test -- --ignored`, with a disc.
    #[cfg(feature = "native")]
    #[test]
    #[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
    fn the_disc_has_johnson() {
        let disc = std::env::var_os("H2_DISC").map_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../disc/halo2.iso")), PathBuf::from);
        let source = editor_core::MapSource::open(&disc).unwrap();
        let at = Locator::new(&source, &source.map_names());
        let (mut found, mut have) = (Found::default(), HashSet::new());
        for name in ["03a_oldmombasa", "07a_highcharity"] {
            let (mut map, _files) = at.open_map(name).unwrap();
            found.put(read_level(&mut map, name, &mut have).unwrap());
        }
        let row = |who: &str| found.person(who).unwrap_or_else(|| panic!("{who} is not in {:?}", found.people.iter().map(Body::key).collect::<Vec<_>>()));
        let marine = "bipd:objects/characters/marine/marine";
        assert_eq!((row(&format!("{marine}#johnson")).name.as_str(), row(marine).name.as_str()), ("Johnson", "Marine"));
        let elite = "bipd:objects/characters/elite/elite";
        assert_eq!((row(&format!("{elite}#zealot_dog")).name.as_str(), row(elite).name.as_str()), ("Elite, zealot", "Elite"));
        // The second level has ranks the first has not.
        assert_eq!(row(&format!("{elite}#soc")).map, "07a_highcharity");
        assert_eq!(found.first_two().0[0], format!("{marine}#johnson"));
    }

    #[test]
    fn he_stands_and_walks_with_what_he_has() {
        let moves = ["combat:rifle:idle", "combat:pistol:idle", "combat:pistol:move_front", "combat:any:cheer"].map(|name| Move { name: name.to_owned(), seconds: 1.0 });
        let body = Body { moves: moves.into(), ..body("a", "x") };
        let name = |a: Option<Animation>| match a {
            Some(Animation::Clip { name, .. }) => name,
            _ => String::new(),
        };
        let cast = body.cast();
        assert_eq!([name(cast.idle), name(cast.walk), name(cast.dance)], ["combat:pistol:idle", "combat:pistol:move_front", "combat:any:cheer"]);
        // A driver's seat and a step into another move come before his own.
        let moves = ["banshee_d:unarmed:idle", "combat:unarmed:idle", "combat:unarmed:idle:2:combat:move_front", "combat:unarmed:move_front"];
        let body = Body { moves: moves.map(|name| Move { name: name.to_owned(), seconds: 1.0 }).into(), ..body };
        let cast = body.cast();
        assert_eq!([name(cast.idle), name(cast.walk)], ["combat:unarmed:idle", "combat:unarmed:move_front"]);
        let body = Body { moves: [Move { name: "flight:idle".into(), seconds: 1.0 }].into(), ..body };
        assert_eq!(name(body.cast().idle), "flight:idle", "one that never stands does what it has");
    }
}
