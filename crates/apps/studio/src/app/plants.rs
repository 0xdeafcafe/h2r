//! Plants on the open level (docs/apps/studio/editor-scenario.md, "Plants"):
//! what the brush lays of a decorator set, what its eraser takes off, and
//! the plants document that keeps them in a package
//! (docs/tools/scenario-edit/plants-document.md). A map made here has them in
//! its own map, laid by its Save, and the document beside its ground
//! (`starter_map::plants`), where the next build reads it.
//!
//! A plant is no placement: it is in none of the scenario's blocks, cannot
//! be selected, and the game draws it once the package is built.
use std::collections::BTreeMap;
use std::sync::Arc;

use ::content::package::{Kind, Maps};
use ::content::plants_doc::{self, PlantRow, Plants, PlantsDoc};
use map::TagId;
use scenario_edit::Scenario;
use scenario_edit::geometry::{self, Vec3};

use super::environment::level_docs::{is_made_here, made_sources};
use super::place_tools::Item;
use super::{App, brush_tool, package_doc, patch_store};
use crate::viewport::brush::nearest;
use crate::viewport::desk::{Desk, DeskMut};
use crate::viewport::scatter::{Point, Region, reroll};

pub(crate) mod layer;

/// How far from the pointer the laid plants are marked, world units, and the
/// most marks at once.
const MARKED: f32 = 24.0;
const MOST_MARKS: usize = 3_000;

/// Where the open level's plants are kept, as [`super::level_file::LevelFile`]
/// has it for its placements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlantsFile {
    pub package: Option<String>,
    /// Why that document is not what is shown. Save leaves it alone.
    pub unread: Option<String>,
}

/// The plant a point of the brush is. Where it stands says how big and of
/// which tint it is, over all its set gives; the brush's size makes it
/// bigger or smaller.
fn plant(p: &Point) -> PlantRow {
    let [x, y, z] = p.at.map(|v| u64::from(v.to_bits()));
    let mut seed = x ^ y.rotate_left(21) ^ z.rotate_left(42);
    let mut part = || {
        seed = reroll(seed);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let (size, tint) = (part(), part());
    let up = geometry::normalize(p.normal);
    PlantRow {
        at: p.at,
        up: if geometry::dot(up, up) > 0.9 { up } else { [0.0, 0.0, 1.0] },
        turn: p.ypr[0],
        size: (size + p.scale - 1.0).clamp(0.0, 1.0),
        tint,
    }
}

/// Whether an eraser of `radius` drawn along `line` goes over `at`.
fn rubs(line: &[Vec3], radius: f32, at: Vec3) -> bool {
    nearest(line, [at[0], at[1]])
        .is_some_and(|(held, d2)| d2 <= radius * radius && (held[2] - at[2]).abs() <= brush_tool::reach(radius))
}

/// Whether `at` is in `area`, or why that kind of area cannot say.
fn inside(area: &Region, at: Vec3) -> Result<bool, &'static str> {
    match area {
        Region::Box { min, max } => Ok((0..3).all(|k| (min[k]..=max[k]).contains(&at[k]))),
        Region::Circle { radius, height, .. } | Region::Stroke { radius, height, .. } => {
            let line = match area {
                Region::Circle { center, .. } => std::slice::from_ref(center),
                Region::Stroke { points, .. } => points,
                _ => &[],
            };
            let held = nearest(line, [at[0], at[1]]);
            Ok(held.is_some_and(|(held, d2)| d2 <= radius * radius && (held[2] - at[2]).abs() <= *height))
        }
        Region::Volume(_) | Region::Flag { .. } => Err("plants are taken off a box, a circle or a stroke"),
    }
}

/// `n` plants, in words.
pub(super) fn words(n: usize) -> String {
    format!("{n} plant{}", if n == 1 { "" } else { "s" })
}

impl Desk<'_> {
    /// The decorator set `item` lays plants of (`DECR:<path>`): none for a
    /// thing one of the level's blocks holds.
    pub(crate) fn plant_set(&self, item: &Item) -> Option<String> {
        self.session.scenario()?.plant_set(item.tag?)
    }

    /// The plants the brush in hand would lay as it is, by set: those of the
    /// stroke being drawn, or of the first touch under the pointer.
    pub(crate) fn plants_in_hand(&self) -> BTreeMap<String, Arc<Vec<PlantRow>>> {
        let scatter = &self.place_tools.scatter;
        let mut rows: BTreeMap<String, Vec<PlantRow>> = BTreeMap::new();
        if scatter.brushing() && !scatter.brush.erase {
            let mut sets: Vec<(Item, Option<String>)> = Vec::new();
            for (item, p) in scatter.brush.shown_items() {
                let at = sets.iter().position(|(held, _)| held == item).unwrap_or_else(|| {
                    sets.push((*item, self.plant_set(item)));
                    sets.len() - 1
                });
                if let Some(set) = &sets[at].1 {
                    match rows.get_mut(set) {
                        Some(rows) => rows.push(plant(p)),
                        None => {
                            rows.insert(set.clone(), vec![plant(p)]);
                        }
                    }
                }
            }
        }
        rows.into_iter().map(|(set, rows)| (set, Arc::new(rows))).collect()
    }

    /// The brush's points that a dot stands for: all but the plants the
    /// picture draws.
    pub(crate) fn points_marked(&self) -> Vec<Point> {
        let drawn = &self.place_tools.plants_drawn;
        let brush = &self.place_tools.scatter.brush;
        let seen = |item: &Item| !drawn.is_empty() && self.plant_set(item).is_some_and(|set| drawn.contains(&set));
        brush.shown_items().filter(|(item, _)| !seen(item)).map(|(_, p)| *p).collect()
    }

    /// The laid plants near the pointer, and whether the eraser takes each:
    /// what the brush shows of them. One the picture draws is marked only
    /// when the eraser takes it.
    pub(crate) fn plants_marked(&self) -> Vec<(Vec3, bool)> {
        let brush = &self.place_tools.scatter.brush;
        let (Some(at), Some(plants)) = (brush.at(), self.session.plants()) else { return Vec::new() };
        let near = |p: &PlantRow| (0..2).all(|k| (p.at[k] - at[k]).abs() <= MARKED);
        let here = [at];
        let line = if brush.rubbed().is_empty() { &here[..] } else { brush.rubbed() };
        let drawn = &self.place_tools.plants_drawn;
        plants
            .0
            .iter()
            .flat_map(|s| {
                let drawn = drawn.contains(&s.set);
                s.plants.iter().map(move |p| (drawn, p))
            })
            .filter(|(_, p)| near(p))
            .map(|(drawn, p)| (drawn, p.at, brush.erase && rubs(line, brush.radius, p.at)))
            .filter(|(drawn, _, goes)| *goes || !drawn)
            .take(MOST_MARKS)
            .map(|(_, at, goes)| (at, goes))
            .collect()
    }
}

impl DeskMut<'_> {
    /// The level's plants with one at each of `points` as well, by set. Why
    /// they cannot be laid, when they cannot.
    pub(super) fn plants_with(&self, points: &[(String, Point)]) -> Result<Plants, String> {
        let mut by_set: BTreeMap<&str, Vec<PlantRow>> = BTreeMap::new();
        for (set, p) in points {
            by_set.entry(set).or_default().push(plant(p));
        }
        let mut next = self.session.plants().cloned().unwrap_or_default();
        for (set, rows) in by_set {
            next = next.with(set, &rows);
        }
        next.problem().map_or(Ok(next), Err)
    }

    /// The eraser came up: what it went over goes, as one undo step.
    pub(crate) fn plants_rubbed(&mut self) {
        let brush = &mut self.place_tools.scatter.brush;
        let (line, radius) = (brush.rubbed().to_vec(), brush.radius);
        brush.put_away();
        match self.session.take_plants(|_, at| rubs(&line, radius, at)) {
            Ok(0) => self.info("no plants of yours there. The level's own stay"),
            Ok(n) => self.info(format!("took off {}", words(n))),
            Err(e) => self.error(e.to_string()),
        }
    }
}

impl App {
    /// The item that places tag `id` of the open level: its palette entry,
    /// or the one placing it adds, or the decorator set its plants are of.
    /// Why nothing places it, when nothing does.
    pub(crate) fn brush_item(&self, id: TagId) -> Result<Item, String> {
        let s = self.session.scenario().ok_or("no scenario is open")?;
        if s.plant_set(id).is_some() {
            return match self.plants_refusal() {
                Some(why) => Err(why),
                None => Ok(Item { palette: None, tag: Some(id), ..Item::default() }),
            };
        }
        let slot = self.palette_slot(id).ok_or("no level places this")?;
        let palette = usize::try_from(slot.index).ok();
        Ok(Item { block: slot.kind, palette, tag: slot.add.map(|_| id), ..Item::default() })
    }

    /// Why no plants can be laid on the open level, if none can.
    pub fn plants_refusal(&self) -> Option<String> {
        if !self.kept_in_package() && !is_made_here(self) {
            return Some("plants are kept in a package, and this map is saved as a file of its own".into());
        }
        let file = &self.level_file.plants;
        let why = file.unread.as_ref()?;
        Some(format!(
            "{} has plants for this level that did not open ({why}), and saving would replace them",
            file.package.as_deref().unwrap_or("a package")
        ))
    }

    /// Take off the laid plants in `area`, those of `set` alone when it is
    /// given, as one undo step. Answers how many.
    pub fn plants_take(&mut self, area: &Region, set: Option<&str>) -> Result<usize, String> {
        inside(area, [0.0; 3])?;
        self.session
            .take_plants(|of, at| set.is_none_or(|s| s.eq_ignore_ascii_case(of)) && inside(area, at) == Ok(true))
            .map_err(|e| e.to_string())
    }

    /// Lay the plants the enabled packages have for the map just opened.
    pub(super) fn open_plants_item(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else { return };
        let mut docs = self.plants_kept(&map).into_iter();
        let Some((pkg, text)) = docs.next() else { return };
        let read = text
            .and_then(|t| PlantsDoc::parse(&t))
            .and_then(|d| self.session.open_plants(&d).map_err(|e| e.to_string()));
        match &read {
            Ok(()) => {
                let n = self.session.plants().map_or(0, Plants::count);
                self.info(format!("{map}: {} saved in {pkg}", words(n)));
            }
            Err(why) => self.notice(format!(
                "{map}: the plants saved in {pkg} are not shown ({why}). Save leaves them as they are"
            )),
        }
        self.level_file.plants = PlantsFile { package: Some(pkg.clone()), unread: read.err() };
        for (other, _) in docs {
            self.notice(format!("{map}: {other} also has plants for it. A map takes one document, so {pkg}'s is used"));
        }
    }

    /// The text of each plants document kept for `map`, which is open, with
    /// its package. A map made here has one of its own and takes no other.
    fn plants_kept(&self, map: &str) -> Vec<(String, Result<String, String>)> {
        let Some(sources) = made_sources(self) else { return self.level_items(map, Kind::Plants) };
        let file = sources.join(starter_map::plants::FILE);
        match hostfs::read_to_string(&file) {
            Ok(text) => vec![(map.to_owned(), Ok(text))],
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => vec![(map.to_owned(), Err(format!("{}: {e}", file.display())))],
        }
    }

    /// All the plants a save of `level`, the open map made here, lays in its
    /// map. `None` when the map has them as they are, and for any other map.
    #[cfg(feature = "native")]
    pub(super) fn plants_to_lay(&self, level: &Scenario) -> Result<Option<PlantsDoc>, String> {
        if !is_made_here(self) || self.session.opened_plants() == Some(level.plants()) {
            return Ok(None);
        }
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let scenario = level.level_tag().map_err(|e| e.to_string())?;
        Ok(Some(PlantsDoc { map, scenario, plants: level.plants().clone(), whole: true }))
    }

    /// `level` is saved in the map made here that is open: its plants are
    /// written down for the next build of it.
    #[cfg(feature = "native")]
    pub(super) fn plants_built_in(&mut self, level: &Scenario) {
        if self.level_file.plants.unread.is_some() {
            return;
        }
        let Some(sources) = made_sources(self) else { return };
        let kept = (|| {
            let map = self.session.map_name().ok_or("no map is open")?;
            let doc = level.plants_doc(map).map_err(|e| e.to_string())?;
            starter_map::plants::write(&sources, doc.as_ref()).map_err(|e| e.to_string())
        })();
        if let Err(why) = kept {
            self.error(format!("the plants are in the map, and the next build of it would leave them out: {why}"));
        }
    }

    /// Save the open level's plants: in the package that has them, else in
    /// `target`. Answers what to say of it; none when there was nothing to
    /// write.
    pub(super) fn save_plants(&mut self, target: &str) -> Result<Option<String>, String> {
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let doc = self.session.plants_doc().map_err(|e| format!("the plants ({e})"))?;
        #[cfg(not(feature = "native"))]
        if let Some(sources) = made_sources(self) {
            return self.save_made_plants(&sources, &map, doc.as_ref());
        }
        let home = self.level_file.plants.package.clone();
        if home.is_none() {
            if doc.is_none() {
                return Ok(None);
            }
            if let Some((other, _)) = self.level_items(&map, Kind::Plants).first() {
                return Err(format!(
                    "the plants: {other} already has some for {map}, which are not the ones shown. Open {map} again to add to them"
                ));
            }
        }
        if self.level_file.plants.unread.is_some() {
            // None could be laid over a document that did not open.
            return Ok(None);
        }
        let pkg = home.unwrap_or_else(|| target.to_owned());
        let n = doc.as_ref().map_or(0, |d| d.plants.count());
        let text = doc.map(|d| d.to_toml()).transpose()?.unwrap_or_default();
        let data = self.data_root();
        if pkg == patch_store::SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let maps = Maps::Names(vec![map.clone()]);
        let changed = package_doc::put_item_file(&data, &pkg, Kind::Plants, &plants_doc::file(&map), maps, &text)
            .map_err(|e| format!("the plants ({e})"))?;
        self.level_file.plants.package = (n > 0).then(|| pkg.clone());
        if !changed {
            return Ok(None);
        }
        self.packages_changed();
        Ok(Some(if n > 0 { format!("saved {map}'s {} in {pkg}", words(n)) } else { format!("took {map}'s plants out of {pkg}") }))
    }

    /// The page saves a map made here to the package saves go to, but for its
    /// plants: they go beside its ground, where the next build of it reads
    /// them and it opens with them.
    #[cfg(not(feature = "native"))]
    fn save_made_plants(&mut self, sources: &std::path::Path, map: &str, doc: Option<&PlantsDoc>) -> Result<Option<String>, String> {
        if self.level_file.plants.unread.is_some() || !self.session.plants_unsaved() {
            return Ok(None);
        }
        starter_map::plants::write(sources, doc).map_err(|e| format!("the plants ({e})"))?;
        let n = doc.map_or(0, |d| d.plants.count());
        self.level_file.plants.package = (n > 0).then(|| map.to_owned());
        self.plants_wait.set(map, true).map_err(|e| format!("that {map} has plants to build in ({e})"))?;
        Ok(Some(format!("saved {map}'s {}: Build them in, under Paint, puts them in the map the game plays", words(n))))
    }
}

#[cfg(test)]
#[path = "plants_tests.rs"]
mod tests;
