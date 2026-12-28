//! Which pictures are drawn of what an entry changed, in what order, and
//! where they go when they come: on the page, and small in the list
//! (`super::shoot` draws them).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use editor_core::MapSource;

use super::holds::HOLDS;
use super::kept::Kept;
use super::level::{Place, Spot, map_of};
use super::read::Source;
use super::shoot::{self, Hand, Pair, Shot, What};
use super::small::small;
use super::{Drawing, Sides, Thing};
use crate::App;

/// The most that wait to be drawn: what was in sight longest ago is let go,
/// and asked for again when it is in sight.
const WAITS: usize = 24;
/// Nothing was wanted for so long: the Studio that draws ends.
const REST: Duration = Duration::from_secs(45);

/// Whose pictures they are: the entry, as `Past::shown_key` has it, and the
/// thing of it.
type Id = (String, String);

#[derive(Debug, Default)]
struct Waits {
    /// The next one is last. What is looked at goes before what is listed.
    listed: VecDeque<(Id, Shot)>,
    looked_at: VecDeque<(Id, Shot)>,
    /// Nobody listens any more.
    over: bool,
}

#[derive(Debug, Default)]
struct Line {
    waits: Mutex<Waits>,
    bell: Condvar,
}

impl Line {
    fn held(&self) -> MutexGuard<'_, Waits> {
        self.waits.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The pictures that were asked for.
#[derive(Debug, Default)]
pub(super) struct Shots {
    line: Option<(Arc<Line>, Receiver<(Id, Result<Pair, String>)>)>,
}

// What is on its way comes to the one that asked for it.
impl Clone for Shots {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Drop for Shots {
    fn drop(&mut self) {
        if let Some((line, _)) = &self.line {
            line.held().over = true;
            line.bell.notify_all();
        }
    }
}

impl Shots {
    /// Has `shot` drawn, soon where it is `looked_at`. Those that wait no
    /// more for it.
    fn ask(&mut self, id: Id, shot: Shot, looked_at: bool, hand: impl FnOnce() -> Box<dyn Hand>) -> Result<Vec<Id>, String> {
        if self.line.is_none() {
            let (line, (tx, rx)) = (Arc::new(Line::default()), channel());
            let (theirs, mut hand, keep) = (line.clone(), hand(), kept_in());
            let work = move || {
                draw(&theirs, &tx, hand.as_mut(), &keep);
                hand.rest();
                shoot::tidy(&keep);
            };
            std::thread::Builder::new().name("studio-history-pictures".into()).spawn(work).map_err(|e| format!("The pictures are not drawn: {e}"))?;
            self.line = Some((line, rx));
        }
        let Some((line, _)) = &self.line else { return Ok(Vec::new()) };
        let mut waits = line.held();
        waits.listed.retain(|(of, _)| *of != id);
        waits.looked_at.retain(|(of, _)| *of != id);
        let queue = if looked_at { &mut waits.looked_at } else { &mut waits.listed };
        queue.push_back((id, shot));
        let past = queue.len().saturating_sub(WAITS);
        let gone = queue.drain(..past).map(|(id, _)| id).collect();
        drop(waits);
        line.bell.notify_all();
        Ok(gone)
    }

    /// Those that came since it was asked last.
    fn take(&mut self) -> Vec<(Id, Result<Pair, String>)> {
        self.line.iter().flat_map(|(_, rx)| rx.try_iter()).collect()
    }
}

/// Where the pictures are kept.
fn kept_in() -> PathBuf {
    match cfg!(test) {
        true => std::env::temp_dir().join(format!("h2s-history-{}", std::process::id())),
        false => studio_proto::output_dir().join("history"),
    }
}

/// Draws what waits, one after the other, until nobody listens.
fn draw(line: &Line, tx: &Sender<(Id, Result<Pair, String>)>, hand: &mut dyn Hand, keep: &Path) {
    loop {
        let next = {
            let mut waits = line.held();
            loop {
                if waits.over {
                    return;
                }
                if let Some(next) = waits.looked_at.pop_back().or_else(|| waits.listed.pop_back()) {
                    break Some(next);
                }
                let (held, late) = line.bell.wait_timeout(waits, REST).unwrap_or_else(|e| e.into_inner());
                waits = held;
                if late.timed_out() {
                    break None;
                }
            }
        };
        let Some((id, shot)) = next else {
            hand.rest();
            continue;
        };
        let pair = shoot::pair(&shot, hand, keep);
        if tx.send((id, pair)).is_err() {
            return;
        }
        crate::app::new_map::wake();
    }
}

/// What is drawn of a thing: what, the map that says so by its name, and
/// whether what changed can't be seen on it.
fn what(thing: &Thing) -> Option<(What, Option<String>, bool)> {
    if let Some(file) = &thing.file {
        if let Some(map) = map_of(&file.name) {
            return (!thing.places.is_empty()).then(|| (What::Level(thing.places.clone()), Some(map.to_owned()), false));
        }
        // What a level has of its own: its sky, its water.
        let (map, name) = file.name.strip_prefix("sources/")?.split_once('/')?;
        let worn = ["sky", "water", "clouds", "fog", "light"].iter().any(|what| name.starts_with(what));
        return worn.then(|| (What::Level(Vec::new()), Some(map.to_owned()), false));
    }
    let (key, element) = match thing.id.split_once('#') {
        Some((key, element)) => (key, Some(element)),
        None => (thing.id.as_str(), None),
    };
    let (group, path) = key.split_once(':')?;
    let both = |what: What| Some((what, None, false));
    match group.trim() {
        "scnr" => {
            let row = element.and_then(|e| e.strip_suffix(']')?.split_once('['));
            let place = row.and_then(|(list, index)| {
                let at = Spot::Row(index.parse().ok()?);
                Some(Place { list: list.to_owned(), name: thing.name.clone(), spots: [at, at] })
            });
            let map = path.rsplit('\\').next().map(str::to_owned);
            Some((What::Level(place.into_iter().collect()), map, false))
        }
        "sbsp" | "ltmp" | "sky" | "clds" | "fog" => both(What::Level(Vec::new())),
        "mode" | "hlmt" | "scen" | "bloc" | "crat" | "mach" | "ctrl" | "vehi" | "bipd" => both(What::Model(key.to_owned())),
        "weap" | "eqip" | "proj" => Some((What::Model(key.to_owned()), None, true)),
        "wgit" => both(What::Screen(path.to_owned())),
        "nhdt" => both(What::Hud(path.to_owned())),
        _ => None,
    }
}

/// Where the player's own maps are.
fn source_of(app: &App) -> Option<PathBuf> {
    match app.source() {
        Some(MapSource::Disc(disc)) => Some(disc.path().to_owned()),
        Some(MapSource::Folder(maps)) => Some(maps.clone()),
        _ => app.halo2_fallback().map(Path::to_owned),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Has the thing in front of detail `shown` of entry `key` drawn, once.
    pub(super) fn past_draw(&mut self, key: &str, shown: &str) {
        let front = self.past.page.thing;
        let Some(detail) = self.past.details.get(shown) else { return };
        let Some(thing) = detail.things.get(front.min(detail.things.len().saturating_sub(1))) else { return };
        let read = thing.file.as_ref().is_none_or(|f| f.read);
        if thing.drawing != Drawing::No || !read || thing.sides != Sides::None {
            return;
        }
        let thing = thing.clone();
        if let Some(sides) = crate::api::tour_state::history_pictures(key) {
            self.past_thing(shown, &thing.id, |thing| {
                thing.sides = sides;
                thing.drawing = Drawing::Done;
            });
            return;
        }
        let drawing = match self.past_ask(key, shown, &thing, true) {
            Some(Ok(())) => Drawing::Coming,
            Some(Err(why)) => Drawing::Failed(why),
            None => return,
        };
        self.past_thing(shown, &thing.id, |thing| thing.drawing = drawing);
    }

    fn past_thing(&mut self, shown: &str, id: &str, edit: impl FnOnce(&mut Thing)) {
        if let Some(package) = shown.strip_prefix(HOLDS) {
            self.past.holds.edit(package, id, edit);
        } else if let Some(detail) = self.past.details.get_mut(shown)
            && let Some(n) = detail.things.iter().position(|t| t.id == id)
        {
            edit(&mut Arc::make_mut(detail).things[n]);
        }
    }

    /// Asks for the pictures of `thing`, of entry `key`. None where it has
    /// none that are drawn; else why it can't be.
    pub(super) fn past_ask(&mut self, key: &str, shown: &str, thing: &Thing, looked_at: bool) -> Option<Result<(), String>> {
        // One with no window draws for another. It asks nobody.
        if self.no_window || cfg!(test) {
            return None;
        }
        let (what, named, one) = what(thing)?;
        Some(self.past_shot(key, shown, thing, (what, named, one)).and_then(|shot| {
            let id = (shown.to_owned(), thing.id.clone());
            let gone = self.past.reading.shots.ask(id, shot, looked_at, || Box::new(shoot::Studio::default()))?;
            for (key, thing) in gone {
                if key.starts_with(HOLDS) {
                    self.past.holds.tried.remove(&thing);
                } else {
                    self.past.reading.tried.remove(&key);
                }
                self.past_thing(&key, &thing, |thing| thing.drawing = Drawing::No);
            }
            Ok(())
        }))
    }

    fn past_shot(&mut self, key: &str, shown: &str, thing: &Thing, (what, named, one): (What, Option<String>, bool)) -> Result<Shot, String> {
        let source = source_of(self).ok_or("Open your Halo 2 disc to see it")?;
        // What a package does to the game is not of a journal.
        let whole = shown.starts_with(HOLDS);
        let entry = if whole { None } else { Some(self.past.reading.source(key).ok_or("It is not in the history by now")?) };
        let (kept, back) = if let Some(entry) = entry { self.past_shot_back(key, shown, thing, &entry)? } else { (Kept::default(), [None, None]) };
        let on_disc = |map: &str| self.maps().iter().find(|m| m.eq_ignore_ascii_case(map)).cloned();
        let map = match (&named, &what) {
            (Some(map), _) => on_disc(map).ok_or_else(|| format!("{map} is not on your disc"))?,
            (None, What::Screen(_) | What::Hud(_)) => match self.loaded_map() {
                Some(map) => map.to_owned(),
                None => on_disc("mainmenu").ok_or("Open a level to see it")?,
            },
            (None, _) => self.loaded_map().map(str::to_owned).ok_or("Open a level that has it to see it")?,
        };
        Ok(Shot { data: self.data_root(), package: thing.package.clone(), kept, back, whole, map, what, one, source })
    }

    /// The changes that are taken back for entry `key` before and after.
    fn past_shot_back(&mut self, key: &str, shown: &str, thing: &Thing, entry: &Source) -> Result<(Kept, [Option<String>; 2]), String> {
        Ok(if shown == key {
            let Source::Changes { package, ids } = entry else {
                return Err(if matches!(entry, Source::Unsaved(_)) { "It has one once it is saved" } else { "It has one once it is kept" }.into());
            };
            let kept = self.past_back_to(package, ids.first());
            let last = ids.last().and_then(|id| kept.changes().position(|c| c.id == *id)).ok_or("It is not in the history by now")?;
            let after = kept.changes().nth(last + 1).map(|c| c.id.clone());
            (kept, [ids.first().cloned(), after])
        } else {
            let later = self.past_later(entry, key, &thing.package);
            (self.past_back_to(&thing.package, later.first()), [later.first().cloned(), None])
        })
    }

    /// Puts the pictures that came where they are shown.
    pub(super) fn past_drawn(&mut self) {
        for ((shown, id), pair) in self.past.reading.shots.take() {
            match pair {
                Ok(pair) => self.past_put(&shown, &id, pair),
                Err(why) => self.past_thing(&shown, &id, |thing| thing.drawing = Drawing::Failed(why)),
            }
        }
    }

    fn past_put(&mut self, shown: &str, id: &str, pair: Pair) {
        // What everything was then is not what the entry did.
        if !shown.starts_with("then:")
            && !shown.starts_with(HOLDS)
            && let Some(art) = pair.after.as_ref().or(pair.before.as_ref())
        {
            self.past.small.entry(shown.to_owned()).or_insert_with(|| small(art));
        }
        self.past_thing(shown, id, |thing| match (&pair.before, &pair.after) {
            (None, Some(after)) if matches!(what(thing), Some((.., true))) => {
                (thing.face, thing.drawing) = (Some(after.clone()), Drawing::Done);
            }
            (Some(before), Some(after)) if before == after => {
                (thing.face, thing.drawing) = (Some(after.clone()), Drawing::Same);
            }
            _ => {
                thing.sides = Sides::Pictures { before: pair.before, after: pair.after, pixels: false, moved: pair.moved };
                thing.drawing = Drawing::Done;
            }
        });
        if shown.starts_with(HOLDS) {
            self.past.holds.drawn(id);
        }
    }

    /// Asks for a small picture of entry `key`, of the first thing in
    /// `things` that is drawn.
    pub(super) fn past_ask_small(&mut self, key: &str, things: &[Thing]) {
        if let Some(thing) = things.iter().find(|thing| what(thing).is_some()) {
            // One that can't be drawn has the sign of its kind.
            let _ = self.past_ask(key, key, thing, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::KeptFile;
    use super::super::shoot::tests::{Invented, package};
    use super::*;

    fn thing(id: &str) -> Thing {
        Thing { id: id.into(), name: "Crate 3".into(), package: "br".into(), ..Thing::default() }
    }

    #[test]
    fn a_thing_says_what_is_drawn_of_it() {
        let at = Place { list: "crates".into(), name: "Crate 3".into(), spots: [Spot::Row(3); 2] };
        assert_eq!(what(&thing("scnr:scenarios\\multi\\coast\\coast#crates[3]")), Some((What::Level(vec![at.clone()]), Some("coast".into()), false)));
        assert_eq!(what(&thing("weap:objects\\rifle")), Some((What::Model("weap:objects\\rifle".into()), None, true)));
        assert_eq!(what(&thing("wgit:ui\\main")), Some((What::Screen("ui\\main".into()), None, false)));
        assert_eq!(what(&thing("snd!:sound\\shot")), None);
        let file = |name: &str| Thing { file: Some(KeptFile { name: name.into(), ..KeptFile::default() }), ..thing(name) };
        assert_eq!(what(&file("levels/coast.level.toml")), None, "nothing that stands there changed");
        assert_eq!(what(&Thing { places: vec![at.clone()], ..file("levels/coast.level.toml") }), Some((What::Level(vec![at]), Some("coast".into()), false)));
        assert_eq!(what(&file("sources/coast/sky.json")), Some((What::Level(Vec::new()), Some("coast".into()), false)));
        assert_eq!(what(&file("sources/coast/plan.yaml")), None);
    }

    #[test]
    fn what_is_looked_at_is_drawn_before_what_is_listed_and_the_newest_first() {
        let temp = crate::app::graph::tests::Temp::new("past-line");
        let data = temp.path("data");
        std::fs::create_dir_all(&data).unwrap();
        let kept = package(&data);
        let shot = |map: String| Shot {
            data: data.clone(),
            package: "br".into(),
            kept: kept.clone(),
            back: [Some("c-0002".into()), None],
            whole: false,
            map,
            what: What::Level(Vec::new()),
            one: true,
            source: data.join("no.iso"),
        };
        let line = Line::default();
        let id = |n: usize| (format!("change:br/{n}"), "level".to_owned());
        for n in 0..3 {
            line.held().listed.push_back((id(n), shot(format!("m{n}"))));
        }
        line.held().looked_at.push_back((id(9), shot("m9".into())));
        let (tx, rx) = channel();
        let keep = temp.path("keep");
        std::thread::scope(|on| {
            on.spawn(|| draw(&line, &tx, &mut Invented::default(), &keep));
            let came: Vec<Id> = (0..4).map(|_| rx.recv().unwrap()).map(|(id, pair)| pair.map(|_| id).unwrap()).collect();
            line.held().over = true;
            line.bell.notify_all();
            assert_eq!(came, [id(9), id(2), id(1), id(0)]);
        });
    }
}
