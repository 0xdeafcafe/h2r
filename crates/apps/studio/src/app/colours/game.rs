//! The game's own sets of colours: UNSC, Covenant, Forerunner and Flood, and
//! one for each level's sky. They are read from the tags on the player's
//! disc, in the background and once, and kept in Studio's cache by the disc
//! they are of. None of them is in the repository, and none goes into a
//! package.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use level_palettes::Look;
use level_palettes::maker::maker;
use serde::{Deserialize, Serialize};

use super::found::{Found, of_tag};
use super::own::Kept;
use super::sort::Tally;
use crate::app::{App, TagDoc, films, kinds};
use crate::ui::kit::colour::swatches::{MADE, Set, Source, Swatch};

/// Goes up when the same disc gives other sets.
const VERSION: u32 = 1;
/// Swatches in one set.
const MOST: usize = 16;
/// Maps read at once: few, so that Studio stays smooth meanwhile.
const AT_ONCE: usize = 2;
/// The tags whose colours say who made a thing: its lights, flares, sprites
/// and trails.
const TELLING: [&[u8; 4]; 6] = [b"ligh", b"lens", b"prt3", b"PRTM", b"cont", b"deca"];
/// Who has a set, and what it is called.
const MAKERS: [(Look, &str); 4] =
    [(Look::Human, "UNSC"), (Look::Covenant, "Covenant"), (Look::Forerunner, "Forerunner"), (Look::Flood, "Flood")];

/// The file in the cache.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct File {
    version: u32,
    sets: Vec<FileSet>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct FileSet {
    key: String,
    name: String,
    colours: Vec<Kept>,
}

impl File {
    fn sets(&self) -> Vec<Set> {
        self.sets
            .iter()
            .map(|s| Set { key: s.key.clone(), name: s.name.clone(), source: Source::Game, swatches: s.colours.iter().map(Kept::swatch).collect() })
            .collect()
    }
}

/// What one map has: a colour, what it is of, and whose.
struct Read {
    map: String,
    sky: Vec<Swatch>,
    /// A tag by its group and path, who made it, and its colours.
    made: Vec<(String, Look, Vec<Swatch>)>,
}

fn swatches(of: &str, found: Vec<Found>) -> Vec<Swatch> {
    found.into_iter().map(|f| Swatch { colour: f.colour, name: if of.is_empty() { f.name } else { of.to_owned() } }).collect()
}

/// `objects\weapons\rifle\battle_rifle\fx\muzzle_flash` as
/// `battle rifle, muzzle flash`: the last folder that names a thing, and
/// the tag.
fn called(path: &str) -> String {
    const PLAIN: [&str; 8] = ["fx", "effects", "lights", "firing", "particles", "contrails", "decals", "bitmaps"];
    let path = path.replace('/', "\\");
    let mut parts = path.rsplit('\\').filter(|p| !p.is_empty());
    let leaf = parts.next().unwrap_or_default().replace('_', " ");
    match parts.find(|p| !PLAIN.contains(p)) {
        Some(thing) if !leaf.contains(&thing.replace('_', " ")) => format!("{}, {leaf}", thing.replace('_', " ")),
        _ => leaf,
    }
}

fn of_map(doc: &TagDoc, map: &str) -> Read {
    let (mut sky, mut made) = (Vec::new(), Vec::new());
    for tag in doc.tags() {
        if tag.group.0 == *b"sky " {
            sky.extend(swatches("", of_tag(doc, tag.id)));
        } else if TELLING.contains(&&tag.group.0)
            && let Some(look) = maker(&tag.name)
            && MAKERS.iter().any(|(of, _)| *of == look)
        {
            let found = swatches(&called(&tag.name), of_tag(doc, tag.id));
            if !found.is_empty() {
                made.push((format!("{}:{}", kinds::group_id(tag.group), tag.name), look, found));
            }
        }
    }
    Read { map: map.to_owned(), sky, made }
}

/// The sets of all maps. A tag in several of them counts once.
fn sets_of(maps: Vec<Read>) -> File {
    let mut met = HashSet::new();
    let mut makers: BTreeMap<Look, Tally> = BTreeMap::new();
    let mut skies = Vec::new();
    for map in maps {
        for (tag, look, found) in map.made {
            if met.insert(tag) {
                let tally = makers.entry(look).or_default();
                found.iter().for_each(|s| tally.add(s.colour, &s.name));
            }
        }
        let mut tally = Tally::default();
        map.sky.iter().for_each(|s| tally.add(s.colour, &s.name));
        skies.push((map.map, tally.best(MOST)));
    }
    let kept = |swatches: Vec<Swatch>| swatches.iter().map(Kept::from).collect::<Vec<_>>();
    let mut sets = Vec::new();
    for (look, name) in MAKERS {
        let colours = kept(makers.remove(&look).unwrap_or_default().best(MOST));
        sets.push(FileSet { key: format!("{MADE}{}", look.name()), name: name.to_owned(), colours });
    }
    for (map, colours) in skies {
        sets.push(FileSet { key: format!("sky-{map}"), name: format!("Sky of {}", films::title_words(&map)), colours: kept(colours) });
    }
    sets.retain(|s| !s.colours.is_empty());
    File { version: VERSION, sets }
}

fn read_file(file: &Path) -> Option<File> {
    let read: File = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    (read.version == VERSION).then_some(read)
}

struct Reading {
    file: PathBuf,
    /// Maps read, of how many.
    at: Arc<Mutex<(usize, usize)>>,
    /// Ends with the maps that did not read, and why.
    thread: JoinHandle<Result<(File, Vec<String>), String>>,
}

/// The game's sets, and the read of the disc for them.
#[derive(Default)]
pub(super) struct Game {
    /// The file they were read from, looked for once.
    file: Option<PathBuf>,
    sets: Vec<Set>,
    read: bool,
    reading: Option<Reading>,
    failed: Option<String>,
}

impl Game {
    /// Why there are none, or how far the read is.
    pub fn said(&self) -> Option<String> {
        match &self.reading {
            Some(r) => {
                let (done, of) = *r.at.lock().unwrap_or_else(|e| e.into_inner());
                Some(if of == 0 { "Reading the disc".into() } else { format!("Reading the disc, {done} of {of} maps") })
            }
            None => self.failed.clone(),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// How the read of the disc goes, or why it failed.
    pub(crate) fn game_colours_said(&self) -> Option<String> {
        self.colours.game.said()
    }

    /// Where the disc's sets are kept; `None` with no disc.
    fn game_colours_file(&mut self) -> Option<PathBuf> {
        self.palettes_turn();
        let disc = self.palettes.disc()?;
        let name = format!("{disc}.json");
        // A test keeps nothing outside its own folder.
        let cache = if cfg!(test) { self.data_root() } else { agent_proto::cache_dir() };
        Some(cache.join("studio").join("colour-sets").join(name))
    }

    /// The sets of the disc at hand; none until it was read for them.
    pub(crate) fn game_colours(&mut self) -> Vec<Set> {
        let file = self.game_colours_file();
        if file != self.colours.game.file {
            let cached = file.as_deref().and_then(read_file);
            self.colours.game.read = cached.is_some();
            self.colours.game.sets = cached.map(|f| f.sets()).unwrap_or_default();
            self.colours.game.file = file;
            self.colours.game.failed = None;
        }
        if let Some(r) = self.colours.game.reading.take_if(|r| r.thread.is_finished()) {
            let ended = r.thread.join().unwrap_or_else(|_| Err("the read stopped short".into()));
            if self.colours.game.file.as_ref() == Some(&r.file) {
                self.took_game_colours(ended);
            }
        }
        if self.colours.game.file.is_some() && !self.colours.game.read
            && self.colours.game.reading.is_none() && self.colours.game.failed.is_none()
            && let Err(why) = self.game_colours_read()
        {
            self.colours.game.failed = Some(why);
        }
        if self.colours.game.reading.is_some() {
            crate::perf::keep_drawing("disc colours");
        }
        self.colours.game.sets.clone()
    }

    fn took_game_colours(&mut self, ended: Result<(File, Vec<String>), String>) {
        match ended {
            Ok((read, problems)) => {
                for problem in problems {
                    self.info(format!("not in the game's colours: {problem}"));
                }
                self.colours.game.sets = read.sets();
                self.colours.game.read = true;
            }
            Err(why) => {
                let why = format!("The disc was not read for its colours: {why}");
                self.error(why.clone());
                self.colours.game.failed = Some(why);
            }
        }
    }

    /// Reads the disc for the sets in the background, unless that is on.
    pub(crate) fn game_colours_read(&mut self) -> Result<(), String> {
        if self.colours.game.reading.is_some() {
            return Ok(());
        }
        self.colours.game.failed = None;
        let source = self.whole_disc().ok_or("The game's colours are read from a Halo 2 disc: open one, or its maps folder")?;
        let file = self.game_colours_file().ok_or("There is no disc to read the colours from")?;
        let registry = self.tags.registry();
        let at = Arc::new(Mutex::new((0, 0)));
        let (told, to) = (at.clone(), file.clone());
        let thread = std::thread::Builder::new()
            .name("colours".into())
            .spawn(move || {
                let maps = source.map_names();
                let step = |done: usize| {
                    let mut at = told.lock().unwrap_or_else(|e| e.into_inner());
                    *at = (at.0 + done, maps.len());
                };
                step(0);
                let read = level_read::side_by_side(AT_ONCE, maps.len(), |i| {
                    let name = &maps[i];
                    let read = source.open_map(name).map_err(|e| format!("{name}: {e:#}")).and_then(|mut map| {
                        let mut doc = TagDoc::new(registry);
                        doc.load(&mut map).map_err(|e| format!("{name}: {e}"))?;
                        Ok(of_map(&doc, name))
                    });
                    step(1);
                    read
                });
                let (mut all, mut problems) = (Vec::new(), Vec::new());
                for read in read {
                    match read {
                        Ok(read) => all.push(read),
                        Err(why) => problems.push(why),
                    }
                }
                let sets = sets_of(all);
                if sets.sets.is_empty() {
                    return Err("no map on it has any".into());
                }
                let said = |e: std::io::Error| format!("{}: {e}", to.display());
                if let Some(dir) = to.parent() {
                    std::fs::create_dir_all(dir).map_err(said)?;
                }
                let text = serde_json::to_vec(&sets).map_err(|e| e.to_string())?;
                content::store::write_atomic(&to, &text).map_err(said)?;
                Ok((sets, problems))
            })
            .map_err(|e| format!("the disc cannot be read in the background: {e}"))?;
        self.colours.game.reading = Some(Reading { file, at, thread });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::kit::colour::Colour;

    fn swatch(shown: [f32; 3], name: &str) -> Swatch {
        Swatch { colour: Colour::plain(shown), name: name.into() }
    }

    #[test]
    fn a_tag_in_two_maps_counts_once_and_every_level_has_its_sky() {
        let made = |c| (String::from("Light:a\\b"), Look::Covenant, vec![swatch(c, "plasma")]);
        let maps = vec![
            Read { map: "tower".into(), sky: vec![swatch([0.2, 0.4, 0.9], "Fog")], made: vec![made([0.0, 0.3, 1.0])] },
            Read { map: "yard".into(), sky: vec![swatch([0.9, 0.4, 0.2], "Fog")], made: vec![made([1.0, 0.0, 0.0])] },
            Read { map: "shared".into(), sky: Vec::new(), made: Vec::new() },
        ];
        let sets = sets_of(maps).sets();
        let names: Vec<&str> = sets.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Covenant", "Sky of Tower", "Sky of Yard"]);
        assert_eq!(sets[0].swatches, [swatch([0.0, 0.3, 1.0], "plasma")]);
        assert!(sets.iter().all(|s| s.source == Source::Game));
    }

    #[test]
    fn a_colour_is_called_by_the_thing_it_is_on() {
        assert_eq!(called("objects\\weapons\\rifle\\long_rifle\\fx\\muzzle_flash"), "long rifle, muzzle flash");
        assert_eq!(called("effects\\lights\\lamp"), "lamp");
        assert_eq!(called("objects\\lamp\\lamp_glow"), "lamp glow");
    }

    #[test]
    fn a_file_of_another_version_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("a.json");
        let mut file = File { version: VERSION, sets: Vec::new() };
        std::fs::write(&at, serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(read_file(&at), Some(file.clone()));
        file.version += 1;
        std::fs::write(&at, serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(read_file(&at), None);
    }
}
