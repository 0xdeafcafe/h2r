//! A building style's own structures, cut out of the disc's levels and
//! closed, as `building_chunks` builds with them. Finding them takes about a
//! hundred seconds for a large style, so they are kept in a cache folder.
//! What is kept there is the game's own geometry.
//!
//! Studio in the browser cuts one level at a time ([`cut`]) and keeps each by
//! its [`cut_key`]: a level's structures are the same whichever style asks.
use std::collections::BTreeMap;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use building_chunks::grow::Miss;
use building_chunks::stock::CUTTER;
use building_chunks::{Class, Made, Palette, Source, Step, Stock, Study, Styled, Wish};
use building_kit::picture::Rgb;
use building_kit::{Library, Style};
use content_hash::Sha256;
use editor_core::MapSource;
use structure_pack::pack::Drawn;
use structure_pack::{Kind, Proposal, Recipes, Settings, choose, find, number};
use timeline::host_clock::Instant;

use crate::looks::{self, Looks};
use crate::{side_by_side, structures};

/// The folder in the caller's cache folder that these are kept in.
pub const FOLDER: &str = "buildings";
/// The most structures of a level that are part of nothing, and as many
/// parts of each.
const MOST: usize = 12;
/// Anything smaller than this, in square units, is no building.
const SMALL: f32 = 40.0;
/// The header of a map.
const HEADER_BYTES: u64 = 2048;

/// A style ready to build with.
pub struct Ready {
    pub style: Style,
    pub styled: Styled,
    /// By material: its texture's average.
    pub colours: Vec<Option<Rgb>>,
    /// Where it came from and how long that took, for a report.
    pub notes: Vec<String>,
}

/// [`Ready::textures`] of the materials `names`, by name, out of `levels`.
pub fn textures(
    source: &MapSource,
    levels: &[String],
    dir: &Path,
    names: &[&str],
) -> Result<BTreeMap<String, Drawn>> {
    let mut out = BTreeMap::new();
    for level in levels {
        let left = |name: &&&str| !out.contains_key(**name);
        let left: Vec<&str> = names.iter().filter(left).copied().collect();
        if left.is_empty() {
            break;
        }
        let mut looks = Looks::open(source, level)?;
        for name in left {
            let Some(shader) = looks.shader(name) else {
                continue;
            };
            if let Some(picture) = looks.picture(shader, name) {
                let cut_out = looks.cuts_out(shader);
                let file = looks::keep(dir, &picture)?;
                out.insert(name.to_owned(), Drawn { file, cut_out });
            }
        }
    }
    Ok(out)
}

impl Ready {
    /// A style's structures as they were kept in `cache`, or off the disc;
    /// `fresh` for off the disc whatever was kept.
    pub fn open(cache: &Path, source: &MapSource, style: &Style, fresh: bool) -> Result<Ready> {
        let stock = stock(cache, source, style, fresh)?;
        if stock.sources.is_empty() {
            bail!("{} has no whole structures to build from", style.name);
        }
        Ok(Ready::of(style, stock))
    }

    pub fn of(style: &Style, stock: Stock) -> Ready {
        let start = Instant::now();
        let studies = side_by_side(usize::MAX, stock.sources.len(), |i| {
            Study::new(&stock.sources[i], &stock.materials)
        });
        let mut ready = Ready::studied(style.clone(), stock, studies);
        let long = start.elapsed().as_secs_f32();
        ready.notes.push(format!("measured in {long:.1} s"));
        ready
    }

    /// With each structure measured already.
    fn studied(style: Style, stock: Stock, studies: Vec<Study>) -> Ready {
        Ready {
            style,
            styled: Styled::studied(stock.sources, stock.materials, studies),
            colours: stock.colours,
            notes: stock.notes,
        }
    }

    /// Writes the picture of each of `materials` under `dir`, and gives what
    /// each that has one is drawn with. Every level of the style is looked in
    /// until all are found.
    pub fn textures(
        &self,
        source: &MapSource,
        dir: &Path,
        materials: &[u16],
    ) -> Result<BTreeMap<u16, Drawn>> {
        let name = |m: &u16| self.styled.materials[usize::from(*m)].name.as_str();
        let names: Vec<&str> = materials.iter().map(name).collect();
        let found = textures(source, &self.style.levels, dir, &names)?;
        let drawn = |m: &u16| Some((*m, found.get(name(m))?.clone()));
        Ok(materials.iter().filter_map(drawn).collect())
    }

    /// `tries` seeds from `first` on, `at_once` together: what came of each.
    pub fn attempts(
        &self,
        first: u64,
        tries: usize,
        wish: &Wish,
        at_once: usize,
    ) -> Vec<Result<Made, Miss>> {
        self.attempts_of(Class::Building, first, tries, wish, at_once)
    }

    /// The same, of a class: buildings or spires.
    pub fn attempts_of(
        &self,
        class: Class,
        first: u64,
        tries: usize,
        wish: &Wish,
        at_once: usize,
    ) -> Vec<Result<Made, Miss>> {
        side_by_side(at_once, tries, |i| {
            self.styled.attempt_of(class, first + i as u64, wish)
        })
    }

    /// The same, of buildings like the one `steps` make of the structure
    /// `base`: every second seed goes on from it, the others begin at `base`
    /// again.
    pub fn alike(
        &self,
        first: u64,
        tries: usize,
        (base, steps): (usize, &[Step]),
        at_once: usize,
    ) -> Vec<Result<Made, Miss>> {
        side_by_side(at_once, tries, |i| {
            let seed = first + i as u64;
            let from = if seed % 2 == 0 { steps } else { &[] };
            self.styled.attempt_from(seed, &Wish::default(), base, from)
        })
    }
}

/// A style made ready a level and a structure at a time, for a page that
/// draws in between and builds from the first level while the rest are cut.
pub struct Filling {
    style: Style,
    stock: Stock,
    /// Of the first sources. Another level adds sources and materials after
    /// those that were there, so what was measured holds.
    studies: Vec<Study>,
    /// How many of the style's levels are in.
    levels: usize,
}

impl Filling {
    pub fn new(style: Style) -> Filling {
        Filling {
            style,
            stock: Stock::default(),
            studies: Vec::new(),
            levels: 0,
        }
    }

    pub fn style(&self) -> &Style {
        &self.style
    }

    /// The level that comes next, unless all are in.
    pub fn next_level(&self) -> Option<&str> {
        self.style.levels.get(self.levels).map(String::as_str)
    }

    /// Takes in what was cut of the level [`next_level`](Self::next_level) names.
    pub fn add(&mut self, cut: Stock) {
        self.stock.add(cut);
        self.levels += 1;
    }

    /// Whether the level `name` is in.
    pub fn has(&self, name: &str) -> bool {
        self.style.levels[..self.levels].iter().any(|l| l == name)
    }

    /// The structures with these keys, of those that are in.
    pub fn pick(&self, keys: &[String]) -> Stock {
        self.stock.pick(keys)
    }

    /// How many levels are in, and how many the style has.
    pub fn levels(&self) -> [usize; 2] {
        [self.levels, self.style.levels.len()]
    }

    /// Measures one more structure. False when none is left.
    pub fn step(&mut self) -> bool {
        let Some(source) = self.stock.sources.get(self.studies.len()) else {
            return false;
        };
        self.studies.push(Study::new(source, &self.stock.materials));
        true
    }

    /// The style as far as it is in, all of that measured. `None` while no
    /// level had a structure.
    pub fn so_far(&mut self) -> Option<Ready> {
        while self.step() {}
        if self.stock.sources.is_empty() {
            return None;
        }
        let (stock, studies) = (self.stock.clone(), self.studies.clone());
        Some(Ready::studied(self.style.clone(), stock, studies))
    }

    /// The whole of it, or as much as is in.
    pub fn ready(mut self) -> Result<Ready> {
        while self.step() {}
        if self.stock.sources.is_empty() {
            bail!("{} has no whole structures to build from", self.style.name);
        }
        Ok(Ready::studied(self.style, self.stock, self.studies))
    }
}

/// The styles a disc has: one for each level whose structures are known, or
/// for a few built by the same hands. Each is named for a person.
pub fn styles(source: &MapSource) -> Result<Vec<Style>> {
    styles_of(&source.map_names())
}

/// The same, of a disc whose maps are called `maps`, without `.map`.
pub fn styles_of(maps: &[String]) -> Result<Vec<Style>> {
    let recipes = recipes()?;
    let has = |level: &String| maps.iter().any(|m| m.eq_ignore_ascii_case(level));
    let mut out: Vec<Style> = Vec::new();
    for row in &recipes.levels {
        let mut style = Style::of_level(&row.name);
        if out.iter().any(|s| s.key == style.key) || !style.levels.iter().all(has) {
            continue;
        }
        if style.key == row.name {
            style.name.clone_from(&row.title);
        }
        out.push(style);
    }
    // Those of more than one level first: they are chosen by hand.
    out.sort_by_key(|s| s.levels.len() < 2);
    Ok(out)
}

fn recipes() -> Result<Recipes> {
    Recipes::built_in().map_err(|e| anyhow!("the committed recipes: {e}"))
}

/// Hears what a cut is at, and how many of how many are done. 0 of 0 while
/// that is not known.
pub type Heard<'a> = &'a (dyn Fn(&'static str, usize, usize) + Sync);

/// The structures of the level `name` alone, cut out and closed. Those of a
/// style's levels put together in its order ([`Stock::add`]) are the style's.
pub fn cut(source: &MapSource, name: &str, heard: Heard) -> Result<Stock> {
    level(source, name, &recipes()?, heard)
}

/// The structures of one level, cut out and closed.
fn level(source: &MapSource, name: &str, recipes: &Recipes, heard: Heard) -> Result<Stock> {
    let row = recipes
        .level(name)
        .with_context(|| format!("the recipe file has no level {name}"))?;
    let words = row.words();
    let mut clock = Clock::new();
    heard("Reading the level", 0, 0);
    let read = structures::level(source, name, false)?;
    clock.tick("read");
    let found = side_by_side(usize::MAX, read.levels.len(), |i| {
        heard("Finding its structures", i, read.levels.len());
        find(&read.levels[i], row, &Settings::default()).proposals
    });
    let mut proposals: Vec<Proposal> = found.into_iter().flatten().collect();
    let left = choose(&mut proposals, MOST);
    number(&mut proposals, row);
    clock.tick("found");
    let all = proposals.len();
    // What nobody built, what only lies about and what is only seen from
    // afar is no building, and one of two that are alike is enough.
    let mut kept: Vec<&Proposal> = Vec::new();
    for p in &proposals {
        let is_building = p.taken.area >= SMALL
            && p.backdrop.is_none()
            && !matches!(p.recipe.kind, Kind::Rock | Kind::Props);
        if is_building && !kept.iter().any(|k| is_alike(k, p)) {
            kept.push(p);
        }
    }
    let mut looks = Looks::open(source, name)?;
    let mut palette = Palette::default();
    let mut out = Stock::default();
    let mut closed = 0;
    for (level, shaders) in read.levels.iter().zip(&read.shaders) {
        let bsp = level.structure.bsp;
        let here: Vec<&Proposal> = kept
            .iter()
            .copied()
            .filter(|p| p.recipe.bsp == bsp)
            .collect();
        if here.is_empty() {
            continue;
        }
        let library = Library::read(
            &Style::of_level(name),
            std::slice::from_ref(&level.structure),
            &building_kit::Settings::default(),
        )?;
        clock.tick("cut into pieces");
        let settled = side_by_side(usize::MAX, here.len(), |i| {
            heard("Closing its structures", closed + i, kept.len());
            let mut p = here[i].clone();
            p.settle(level, &words, &library);
            p
        });
        let made = side_by_side(usize::MAX, settled.len(), |i| {
            // What each has is numbered in one palette below.
            let (p, mut own) = (&settled[i], Palette::default());
            let shut = Source::shut(level, p, &words, &mut own);
            (Source::new(level, p, &words, &mut own), shut, own)
        });
        for (source, shut, own) in made {
            let ids: Vec<u16> = own.materials.iter().map(|m| palette.id(m)).collect();
            for mut s in source.into_iter().chain(shut) {
                for skin in &mut s.mass.skins {
                    skin.material = ids[usize::from(skin.material)];
                }
                out.sources.push(s);
            }
        }
        closed += here.len();
        clock.tick("closed");
        let own = looks.colours(shaders);
        for (material, colour) in level.structure.materials.iter().zip(own) {
            let id = usize::from(palette.id(material));
            if out.colours.len() <= id {
                out.colours.resize(id + 1, None);
            }
            out.colours[id] = out.colours[id].or(colour);
        }
        clock.tick("colours");
    }
    out.materials = palette.materials;
    out.colours.resize(out.materials.len(), None);
    out.notes.push(format!(
        "{} ({name}): {all} structures and parts, {} of them kept, {} left out, {} sections did not decode; {}",
        row.title,
        kept.len(),
        left.len(),
        read.failed,
        clock.says()
    ));
    Ok(out)
}

/// Whether two proposals are of the same geometry, placed twice or in two
/// structure BSPs.
fn is_alike(a: &Proposal, b: &Proposal) -> bool {
    let size = |p: &Proposal| {
        let [low, high] = p.taken.bounds;
        let (x, y) = (high[0] - low[0], high[1] - low[1]);
        [x.min(y), x.max(y), high[2] - low[2]]
    };
    let (own, theirs) = (size(a), size(b));
    a.taken.faces.len() == b.taken.faces.len()
        && (a.taken.area - b.taken.area).abs() <= 0.002 * a.taken.area
        && (0..3).all(|k| (own[k] - theirs[k]).abs() <= 0.05)
}

/// How long each part of a job took, together.
struct Clock {
    last: Instant,
    parts: Vec<(&'static str, f32)>,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            last: Instant::now(),
            parts: Vec::new(),
        }
    }

    /// What was done since the last tick was `part`.
    fn tick(&mut self, part: &'static str) {
        let long = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        match self.parts.iter_mut().find(|p| p.0 == part) {
            Some((_, all)) => *all += long,
            None => self.parts.push((part, long)),
        }
    }

    fn says(&self) -> String {
        let parts = self
            .parts
            .iter()
            .map(|(part, s)| format!("{part} {s:.1} s"));
        parts.collect::<Vec<_>>().join(", ")
    }
}

/// What marks the map of the level `name` as the disc has it: its name, its
/// length and its header, which has its build and a checksum of the rest.
fn marks(source: &MapSource, name: &str) -> Result<Vec<u8>> {
    let (path, region) = source.location(name)?;
    let (from, long) = match region {
        Some(region) => region,
        None => (0, hostfs::metadata(&path)?.len()),
    };
    let mut says = name.as_bytes().to_vec();
    says.extend(long.to_le_bytes());
    let mut file = hostfs::File::open(&path)?;
    file.seek(SeekFrom::Start(from))?;
    file.take(long.min(HEADER_BYTES)).read_to_end(&mut says)?;
    Ok(says)
}

/// What the structures of the level `name` are kept under: its name, then a
/// mark of its map, the recipes and the cutter. Another disc's differ.
pub fn cut_key(source: &MapSource, name: &str) -> Result<String> {
    let mut says = format!("{CUTTER}\n{:?}\n", recipes()?).into_bytes();
    says.extend(marks(source, name)?);
    let key = Sha256::of(&says).to_string();
    Ok(format!("{name}.{}", &key[..16]))
}

/// Where a style's structures are kept once they are cut out: named by the
/// maps as the disc has them, the recipes and the cutter.
fn kept_at(dir: &Path, source: &MapSource, style: &Style, recipes: &Recipes) -> Result<PathBuf> {
    let mut says = format!("{CUTTER}\n{}\n{recipes:?}\n", style.key).into_bytes();
    for level in &style.levels {
        says.extend(marks(source, level)?);
    }
    let key = Sha256::of(&says).to_string();
    Ok(dir.join(format!("{}.{}.chunks", style.key, &key[..16])))
}

/// Keeps a style's structures, and lets go of what was kept for it before.
fn keep(file: &Path, style: &Style, stock: &Stock) -> Result<()> {
    let bytes = stock.to_bytes().context("the structures do not write")?;
    let dir = file.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    // Whole or not at all, whoever else is writing it.
    let part = file.with_extension(format!("part-{}", std::process::id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, file)?;
    let before = format!("{}.", style.key);
    for entry in std::fs::read_dir(dir)?.flatten() {
        let name = entry.file_name();
        let is_old = name
            .to_str()
            .is_some_and(|n| n.starts_with(&before) && n.ends_with(".chunks"));
        if is_old && entry.path() != file {
            // One another run has open goes the next time.
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// A style's structures: as they were kept, or off the disc.
fn stock(cache: &Path, source: &MapSource, style: &Style, fresh: bool) -> Result<Stock> {
    let recipes = recipes()?;
    let file = kept_at(&cache.join(FOLDER), source, style, &recipes)?;
    if !fresh
        && let Ok(bytes) = std::fs::read(&file)
        && let Some(mut stock) = Stock::from_bytes(&bytes)
    {
        stock.notes.push(format!("as kept in {}", file.display()));
        return Ok(stock);
    }
    let read = side_by_side(usize::MAX, style.levels.len(), |i| {
        let name = &style.levels[i];
        level(source, name, &recipes, &|_, _, _| {}).with_context(|| format!("reading {name}"))
    });
    let mut out = Stock::default();
    for own in read {
        out.add(own?);
    }
    if let Err(e) = keep(&file, style, &out) {
        // The buildings are made all the same.
        out.notes.push(format!("not kept for the next time: {e:#}"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_has_the_styles_whose_levels_are_all_on_it() {
        let dir = tempfile::tempdir().unwrap();
        for map in [
            "lockout",
            "beavercreek",
            "05a_deltaapproach",
            "05B_deltatowers",
        ] {
            std::fs::write(dir.path().join(format!("{map}.map")), [0u8; 16]).unwrap();
        }
        let source = MapSource::Folder(dir.path().to_path_buf());
        let keys = |s: &[Style]| s.iter().map(|s| s.key.clone()).collect::<Vec<_>>();
        // Forerunner halls needs Ascension too.
        assert_eq!(keys(&styles(&source).unwrap()), ["delta-stone"]);
        std::fs::write(dir.path().join("zanzibar.map"), [0u8; 16]).unwrap();
        let found = styles(&source).unwrap();
        assert_eq!(keys(&found), ["delta-stone", "zanzibar"]);
        assert_eq!(found, styles_of(&source.map_names()).unwrap());
        assert_eq!(found[1].name, "Zanzibar");
    }

    #[test]
    fn a_disc_names_what_is_kept_of_it_and_the_old_goes() {
        let dir = tempfile::tempdir().unwrap();
        let maps = dir.path().join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        let map = maps.join("invented.map");
        std::fs::write(&map, [1u8; 5000]).unwrap();
        let source = MapSource::Folder(maps);
        let style = Style::of_level("invented");
        let recipes = Recipes::built_in().unwrap();
        let cache = dir.path().join("cache");
        let at = || kept_at(&cache, &source, &style, &recipes).unwrap();
        let first = at();
        assert_eq!(first, at());
        let cut = cut_key(&source, "invented").unwrap();
        assert!(cut.starts_with("invented."), "{cut}");
        assert_eq!(cut, cut_key(&source, "invented").unwrap());
        let stock = Stock::default();
        keep(&first, &style, &stock).unwrap();
        // Another map of the same name.
        std::fs::write(&map, [2u8; 5000]).unwrap();
        let second = at();
        assert_ne!(first, second);
        assert_ne!(cut, cut_key(&source, "invented").unwrap());
        keep(&second, &style, &stock).unwrap();
        let bytes = std::fs::read(&second).unwrap();
        assert_eq!(Stock::from_bytes(&bytes), Some(stock));
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
    }
}
