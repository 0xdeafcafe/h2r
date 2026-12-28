//! The maps made here in History: one that another took the place of, and one
//! whose structure was replaced. The maps themselves are kept by
//! `starter_map::replaced`; this is what was done to them
//! (`<data>/studio/history/maps.json`), so that it can be undone.
//!
//! ```text
//!  a level ──► another one in its place ──► the first one back
//!     0                 1                          0
//!     each step moves the one that is there to a numbered folder
//! ```

use std::path::Path;

use hostfs as fs;
use serde::{Deserialize, Serialize};
use starter_map::replaced;

use super::act::Marks;
use super::points::folder;
use super::read::{MAP as MARK, Source, who};
use super::{Detail, Entry, Kind, Stands, Thing, Value};
use crate::App;
use crate::app::Action;
use crate::app::dates::date_line;

const FILE: &str = "maps.json";
const GONE: &str = "It is not kept any more: only the last few of a map are";

/// What was done to a map.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MapChange {
    /// The name its folder has.
    pub map: String,
    /// What it was called.
    pub title: String,
    /// The number of the one that went ([`starter_map::replaced`]).
    #[serde(default)]
    pub gone: Option<u32>,
    /// The number the one that came had, where it came back.
    #[serde(default)]
    pub back: Option<u32>,
    /// It is the same level with another structure.
    #[serde(default)]
    pub structure: bool,
    pub by: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Event {
    n: u64,
    /// Unix milliseconds.
    at: u64,
    /// The words a person gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    words: Option<String>,
    #[serde(flatten)]
    did: MapChange,
}

/// Everything that was done to maps, the oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Maps {
    #[serde(default)]
    all: Vec<Event>,
}

/// What was done to one map, and where the levels it had are by now. A level
/// is known by its place in `from`.
struct Told<'a> {
    /// Each event with the level before it and after it.
    steps: Vec<(&'a Event, usize, usize)>,
    /// The level each was put in place of, first.
    from: Vec<Option<usize>>,
    /// The number of its folder. None for the one that is there, and for one
    /// that is no more.
    folders: Vec<Option<u32>>,
    /// The first of those that are the same but for their structure.
    first: Vec<usize>,
    now: usize,
}

impl<'a> Told<'a> {
    fn of(events: impl Iterator<Item = &'a Event>) -> Self {
        let mut told = Self { steps: Vec::new(), from: vec![None], folders: vec![None], first: vec![0], now: 0 };
        for event in events {
            let before = told.now;
            let back = event.did.back.and_then(|id| told.folders.iter().position(|f| *f == Some(id)));
            let after = back.unwrap_or_else(|| {
                told.from.push(event.did.back.is_none().then_some(before));
                told.folders.push(None);
                let first = if event.did.structure { told.first[before] } else { told.first.len() };
                told.first.push(first);
                told.from.len() - 1
            });
            told.folders[after] = None;
            // A number is given again once the folder that had it is gone.
            for folder in told.folders.iter_mut().filter(|f| f.is_some() && **f == event.did.gone) {
                *folder = None;
            }
            told.folders[before] = event.did.gone;
            told.steps.push((event, before, after));
            told.now = after;
        }
        told
    }

    /// Whether `level` is `other`, or came of it.
    fn came_of(&self, level: usize, other: usize) -> bool {
        std::iter::successors(Some(level), |at| self.from[*at]).any(|at| at == other)
    }

    /// Whether step `n` stands while `now` is there.
    fn stands(&self, n: usize, now: usize) -> bool {
        let (_, before, after) = self.steps[n];
        // One that went back does not stand once what it left is there again.
        self.came_of(now, after) && !(self.came_of(before, after) && self.came_of(now, before))
    }

    /// The step that undid step `n`, where it does not stand.
    fn undone_by(&self, n: usize) -> Option<usize> {
        (n..self.steps.len()).rev().take_while(|at| !self.stands(n, self.steps[*at].2)).last()
    }

    fn step(&self, n: u64) -> Option<usize> {
        self.steps.iter().position(|(event, ..)| event.n == n)
    }

    /// The level that was there after event `n`; before the first, for none.
    fn level_at(&self, n: Option<u64>) -> usize {
        self.steps.iter().rev().find(|(event, ..)| n.is_some_and(|n| event.n <= n)).map_or(0, |(_, _, after)| *after)
    }

    /// What step `n` did, in a sentence.
    fn words(&self, n: usize) -> String {
        let (event, before, after) = self.steps[n];
        if let Some(words) = &event.words {
            return words.clone();
        }
        let title = &event.did.title;
        if event.did.back.is_none() {
            return match event.did.structure {
                true => format!("{title} has a new structure"),
                false => format!("{title} was replaced by another map"),
            };
        }
        // What it took back is the last that went the other way.
        match (0..n).rev().find(|of| (self.steps[*of].2, self.steps[*of].1) == (before, after)) {
            Some(of) => {
                let words = self.words(of);
                match words.strip_prefix("Undid: ") {
                    Some(was) => format!("Did again: {was}"),
                    None => format!("Undid: {}", words.strip_prefix("Did again: ").unwrap_or(&words)),
                }
            }
            None if event.did.structure => format!("{title} has another of its structures again"),
            None => format!("An earlier {title} is back"),
        }
    }
}

impl Maps {
    /// Those of the data root `data`: none where there is no file. One that
    /// does not read is kept aside, and why it does not is the error.
    pub fn read(data: &Path) -> Result<Self, String> {
        let file = folder(data).join(FILE);
        let bytes = match fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        serde_json::from_slice(&bytes).map_err(|e| {
            let aside = file.with_extension("json.unread");
            let _ = fs::rename(&file, &aside);
            format!("The history of your maps does not read ({e}). It is kept as {}", aside.display())
        })
    }

    fn write(&self, data: &Path) -> Result<(), String> {
        let dir = folder(data);
        let file = dir.join(FILE);
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir).and_then(|()| content::store::write_atomic(&file, &text)).map_err(|e| format!("{}: {e}", file.display()))
    }

    fn add(&mut self, at: u64, did: MapChange) -> u64 {
        let n = self.all.last().map_or(1, |last| last.n + 1);
        self.all.push(Event { n, at, words: None, did });
        n
    }

    fn get(&self, n: u64) -> Option<&Event> {
        self.all.iter().find(|event| event.n == n)
    }


    fn told(&self, map: &str) -> Told<'_> {
        Told::of(self.all.iter().filter(|event| event.did.map == map))
    }

    /// The maps something was done to.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.all.iter().map(|event| event.did.map.clone()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Whether event `n` came after a save point that has `marks`.
    pub fn is_after(&self, n: u64, marks: &Marks) -> bool {
        let mark = self.get(n).and_then(|event| mark_of(marks, &event.did.map));
        mark.is_none_or(|mark| n > mark)
    }

    /// The last event of each map, for a save point.
    pub fn marks(&self) -> Marks {
        // The last one of a map stays.
        self.all.iter().map(|event| (format!("{MARK}{}", event.did.map), event.n.to_string())).collect()
    }

    pub fn entries(&self) -> Vec<(Entry, Source)> {
        let mut out = Vec::new();
        for map in self.names() {
            let told = self.told(&map);
            for (n, (event, ..)) in told.steps.iter().enumerate() {
                let undone = told.undone_by(n);
                let (who, by) = who(&event.did.by);
                let entry = Entry {
                    key: key(event.n),
                    words: told.words(n),
                    named: event.words.is_some(),
                    who,
                    by,
                    at: event.at,
                    package: event.did.title.clone(),
                    kind: Kind::Level,
                    #[cfg(feature = "native")]
                    review: None,
                    edits: 1,
                    stands: if undone.is_some() { Stands::Undone } else { Stands::Kept },
                    about: undone.map_or_else(String::new, |by| format!("Undone {}", date_line(told.steps[by].0.at))),
                };
                out.push((entry, Source::Map(event.n)));
            }
        }
        out
    }
}

/// The event save point `marks` has for `map`.
fn mark_of(marks: &Marks, map: &str) -> Option<u64> {
    marks.get(&format!("{MARK}{map}"))?.parse().ok()
}

fn key(n: u64) -> String {
    format!("{MARK}{n}")
}

/// What the level of `map` under `root` is, in words.
fn is(root: &Path, map: &str) -> String {
    let mut parts = vec![replaced::title(root, map)];
    parts.extend(replaced::holds(root, map));
    parts.join(", ")
}

/// The file the structure of `map` under `root` was made from.
fn mesh(root: &Path, map: &str) -> Option<String> {
    let file = content::store::maps_dir(root).join(map).join("sources").join(map).join(structure_import::doc::FILE);
    let doc = structure_import::doc::Document::parse(&fs::read_to_string(file).ok()?).ok()?;
    let name = doc.origin.rsplit(['/', '\\']).next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Has History know that a map was replaced, or that one came back.
    pub(crate) fn past_map_changed(&mut self, did: MapChange) {
        if self.past.fixed {
            return;
        }
        let title = did.title.clone();
        if let Err(why) = self.past_maps_write(|maps| {
            maps.add(crate::app::dates::now_ms(), did);
        }) {
            self.error(format!("{title} was replaced, but its history was not written: {why}"));
        }
    }

    fn past_maps_write(&mut self, edit: impl FnOnce(&mut Maps)) -> Result<(), String> {
        self.past_points_read();
        let mut maps = self.past.reading.maps.clone();
        edit(&mut maps);
        maps.write(&self.data_root())?;
        self.past.reading.maps = maps;
        self.past.reading.changed();
        Ok(())
    }

    pub(super) fn past_map_rename(&mut self, n: u64, words: &str) -> Result<(), String> {
        self.past_maps_write(|maps| {
            if let Some(event) = maps.all.iter_mut().find(|event| event.n == n) {
                event.words = (!words.is_empty()).then(|| words.to_owned());
            }
        })
    }

    /// What event `n` did: the level before it and after it, as far as they
    /// are there.
    pub(super) fn past_map_detail(&self, n: u64) -> Detail {
        let Some(event) = self.past.reading.maps.get(n) else { return Detail::default() };
        let told = self.past.reading.maps.told(&event.did.map);
        let Some((_, before, after)) = told.step(n).map(|at| told.steps[at]) else { return Detail::default() };
        Detail { things: vec![self.past_map_thing(&told, event, before, after)], ..Detail::default() }
    }

    fn past_map_thing(&self, told: &Told<'_>, event: &Event, before: usize, after: usize) -> Thing {
        let (data, map) = (self.data_root(), &event.did.map);
        let root = |level: usize| match told.folders[level] {
            _ if level == told.now => Some(data.clone()),
            Some(id) if replaced::is_there(&data, map, id) => Some(replaced::folder(&data, map, id)),
            _ => None,
        };
        let sides = [root(before), root(after)];
        let row = |name: &str, says: &dyn Fn(&Path) -> String| {
            let [was, is] = sides.each_ref().map(|root| root.as_deref().map_or_else(|| "Not kept any more".to_owned(), says));
            let off = Some("It goes back as a whole: press Undo it".to_owned());
            Value { id: format!("{MARK}{map}/{name}"), name: name.to_owned(), was, is, off, ..Value::default() }
        };
        let mut values = Vec::new();
        if event.did.structure {
            values.push(row("Its structure", &|root| mesh(root, map).unwrap_or_else(|| "As it was built".into())));
        }
        values.push(row("The level", &|root| is(root, map)));
        Thing {
            id: format!("{MARK}{map}"),
            name: event.did.title.clone(),
            note: if event.did.structure { "Another structure".into() } else { "Another map".into() },
            kind: Kind::Level,
            values,
            ..Thing::default()
        }
    }

    /// Takes event `n` back, or does it again where it is undone.
    pub(super) fn past_map_undo(&mut self, n: u64) -> Result<(), String> {
        let gone = || "That is not in the history by now".to_owned();
        let map = self.past.reading.maps.get(n).ok_or_else(gone)?.did.map.clone();
        let (id, there) = {
            let told = self.past.reading.maps.told(&map);
            let at = told.step(n).ok_or_else(gone)?;
            let (_, before, after) = told.steps[at];
            let to = if told.stands(at, told.now) { before } else { after };
            (told.folders[to], to == told.now)
        };
        if there {
            self.info("It is as it was already");
            return Ok(());
        }
        self.past_map_swap(&map, id, true)?;
        self.past_map_opens(&[map]);
        self.past.page.choosing = false;
        self.past.page.then = None;
        self.past_follow();
        let last = self.past.reading.maps.all.last().map(|event| key(event.n));
        self.past.pick(last);
        self.info("The whole level is back as it was. How it was until now is kept, and can come back");
        Ok(())
    }

    /// Opens the map event `n` was done to.
    pub(super) fn past_map_open(&mut self, n: u64) -> Result<(), String> {
        let map = self.past.reading.maps.get(n).ok_or("That is not in the history by now")?.did.map.clone();
        self.dispatch(Action::OpenPackageEntry(map));
        Ok(())
    }

    fn past_map_swap(&mut self, map: &str, id: Option<u32>, point: bool) -> Result<(), String> {
        self.swaps_now()?;
        let data = self.data_root();
        let kept = id.and_then(|id| replaced::list(&data, map).into_iter().find(|r| r.id == id));
        self.swap_map(map, kept.ok_or(GONE)?, point).map(drop).map_err(|e| e.to_string())
    }

    /// Opens the one of `maps` again that was open.
    fn past_map_opens(&mut self, maps: &[String]) {
        let open = self.opened_package().filter(|open| maps.iter().any(|map| map == open)).map(str::to_owned);
        if let Some(open) = open {
            self.dispatch(Action::OpenPackageEntry(open));
        }
    }

    /// The maps that were others after entry `key`, each with the level it
    /// was then, as [`Told`] knows it.
    fn past_maps_then(&self, source: &Source, key: &str) -> Vec<(String, usize)> {
        let maps = &self.past.reading.maps;
        let at = self.past.book.as_ref().and_then(|b| b.entry(key)).map_or(0, |e| e.at);
        let point = match source {
            Source::Point(id) => self.past.reading.points.get(*id),
            _ => None,
        };
        let then = |map: &String| {
            let mark = match (source, point) {
                (Source::Map(n), _) => Some(*n),
                (_, Some(point)) => mark_of(&point.marks, map),
                _ => maps.all.iter().filter(|event| event.at <= at).map(|event| event.n).max(),
            };
            let told = maps.told(map);
            let level = told.level_at(mark);
            (level != told.now).then(|| (map.clone(), level))
        };
        maps.names().iter().filter_map(then).collect()
    }

    /// How the maps were after entry `key`, beside how they are.
    pub(super) fn past_maps_since(&self, source: &Source, key: &str) -> Vec<Thing> {
        let maps = &self.past.reading.maps;
        let thing = |(map, level): (String, usize)| {
            let told = maps.told(&map);
            let (last, ..) = told.steps.last()?;
            let same = told.first[level] == told.first[told.now];
            let event = Event { did: MapChange { structure: same, ..last.did.clone() }, ..(*last).clone() };
            Some(self.past_map_thing(&told, &event, level, told.now))
        };
        self.past_maps_then(source, key).into_iter().filter_map(thing).collect()
    }

    /// Puts the maps back as they were after entry `key`: all of them, or
    /// that of `only`. The titles of those that went. Where one has unsaved
    /// edits none goes.
    pub(super) fn past_maps_go(&mut self, source: &Source, key: &str, only: Option<&Thing>) -> Result<Vec<String>, String> {
        let mut then = self.past_maps_then(source, key);
        then.retain(|(map, _)| only.is_none_or(|thing| thing.id.strip_prefix(MARK) == Some(map)));
        if then.is_empty() {
            return Ok(Vec::new());
        }
        self.swaps_now()?;
        if let Some(why) = then.iter().find_map(|(map, _)| self.replace_refusal(map)) {
            return Err(why);
        }
        let mut went = Vec::new();
        for (map, level) in then {
            let title = replaced::title(&self.data_root(), &map);
            let id = self.past.reading.maps.told(&map).folders[level];
            match self.past_map_swap(&map, id, only.is_some()) {
                Ok(()) => went.push((map, title)),
                Err(why) => self.error(format!("{title} stays as it is: {why}")),
            }
        }
        let (maps, titles): (Vec<String>, Vec<String>) = went.into_iter().unzip();
        self.past_map_opens(&maps);
        Ok(titles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn did(gone: u32, back: Option<u32>, structure: bool) -> MapChange {
        MapChange { map: "yard".into(), title: "Yard".into(), gone: Some(gone), back, structure, by: "owner".into() }
    }

    fn maps(all: &[MapChange]) -> Maps {
        let mut maps = Maps::default();
        for (n, one) in all.iter().enumerate() {
            maps.add(1000 * (n as u64 + 1), one.clone());
        }
        maps
    }

    fn stands(maps: &Maps) -> Vec<bool> {
        maps.entries().iter().map(|(entry, _)| entry.stands == Stands::Kept).collect()
    }

    #[test]
    fn a_map_that_came_back_undoes_what_replaced_it_and_can_be_undone() {
        let mut all = maps(&[did(1, None, true), did(2, Some(1), true)]);
        let words = |maps: &Maps| maps.entries().last().unwrap().0.words.clone();
        assert_eq!(all.entries()[0].0.words, "Yard has a new structure");
        assert_eq!((stands(&all), words(&all).as_str()), (vec![false, true], "Undid: Yard has a new structure"));
        assert!(all.entries()[0].0.about.starts_with("Undone "));
        all.add(3000, did(3, Some(2), true));
        assert_eq!((stands(&all), words(&all).as_str()), (vec![true, false, true], "Did again: Yard has a new structure"));
        // A third in its place leaves that as it is.
        all.add(4000, did(4, None, false));
        assert_eq!(stands(&all), [true, false, true, true]);
        assert_eq!(words(&all), "Yard was replaced by another map");
    }

    #[test]
    fn going_back_past_two_undoes_both_and_knows_where_each_is() {
        // First, second, third; then the first again.
        let all = maps(&[did(1, None, true), did(2, None, false), did(3, Some(1), false)]);
        assert_eq!(stands(&all), [false, false, true]);
        let told = all.told("yard");
        assert_eq!((told.now, told.folders.clone()), (0, vec![None, Some(2), Some(3)]));
        assert_eq!(told.first, [0, 0, 2], "the second is the first with another structure");
        assert_eq!([told.level_at(None), told.level_at(Some(1)), told.level_at(Some(2)), told.level_at(Some(3))], [0, 1, 2, 0]);
        assert_eq!(told.words(2), "An earlier Yard is back");
    }

    #[test]
    fn a_number_that_is_given_again_is_the_later_ones() {
        // The first is gone from its folder, which the third got.
        let all = maps(&[did(1, None, false), did(1, None, false)]);
        assert_eq!(all.told("yard").folders, [None, Some(1), None]);
    }

    #[test]
    fn a_point_knows_what_came_after_it_and_the_file_reads_back() {
        let all = maps(&[did(1, None, true), did(2, None, true)]);
        let marks = maps(&[did(1, None, true)]).marks();
        assert_eq!(marks, Marks::from([("map:yard".into(), "1".into())]));
        assert!(!all.is_after(1, &marks) && all.is_after(2, &marks) && all.is_after(1, &Marks::new()));

        let dir = std::env::temp_dir().join(format!("h2s-past-maps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Maps::read(&dir).unwrap(), Maps::default());
        all.write(&dir).unwrap();
        assert_eq!(Maps::read(&dir).unwrap(), all);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
