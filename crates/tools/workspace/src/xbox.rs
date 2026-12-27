//! A project's map for the original Xbox (docs/apps/studio/xbox-export.md,
//! "What becomes of each thing"). The project stays as it is: this
//! takes the map built from it, puts what the original can do in the place
//! of what is ours, takes the rest out, and says so a line for each.
//!
//! ```text
//! the built map ─► scripts, pictures ─► cache_export ─► laid out, read back ─► the file
//!        └───────────────┴──────────────────┴──► Check: rows and gauges
//! ```
//!
//! [`make`] is the one way through: the check while a map is made and the
//! export give the same rows, since they are the same work. It has no file,
//! thread or native library, so a page runs it too
//! (`crates/apps/h2-web/src/xbox.rs`), and hands on the [`Check`] as JSON.
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Cursor;

use content::package::Item;
use map::build::TagSet;
use map::limits::OBJECT_TYPE_NAMES;
use map::target::is_retail_group;
use map::{CacheTarget, FourCC, Map};
use serde::{Deserialize, Serialize};
use tags::cache_export;
use tags::sound::{Compression, read_header};

mod kinds;
mod pictures;

pub use kinds::{of_group, of_kind};
pub use pictures::{Large, MOST as LARGEST_PICTURE, Smaller, Swap};

const TARGET: CacheTarget = CacheTarget::Xbox;

/// What the original Xbox gets of a thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Fate {
    /// No file is written until it is changed.
    Stops,
    LeftOut,
    /// Something the original can do stands in for it.
    Turned,
    /// It is there as it is. Said only of what may not do well there.
    Kept,
}

impl Fate {
    pub const ALL: [Fate; 4] = [Fate::Stops, Fate::LeftOut, Fate::Turned, Fate::Kept];

    /// Its name in the API.
    pub fn word(self) -> &'static str {
        match self {
            Fate::Stops => "stops",
            Fate::LeftOut => "left_out",
            Fate::Turned => "turned_into",
            Fate::Kept => "kept",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Fate::Stops => "Has to change",
            Fate::LeftOut => "Left out",
            Fate::Turned => "Done another way",
            Fate::Kept => "Kept as it is",
        }
    }
}

/// Where in the project a thing is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Place {
    /// The map as a whole.
    Map,
    /// The item `index` of a package's manifest.
    Item { package: String, index: usize },
    /// A tag, as `group:path`.
    Tag(String),
    /// The placements of an object type (`map::limits::OBJECT_TYPE_NAMES`),
    /// or the netgame equipment.
    Placements(Option<usize>),
    /// A script, or a global of the scripts.
    Script(String),
    /// The map's own sky.
    Sky,
}

/// What becomes of one thing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub fate: Fate,
    /// The thing, as a person names it.
    pub what: String,
    /// What comes of it, or what to change.
    pub why: String,
    pub place: Place,
}

/// How a gauge is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    Bytes,
    Count,
}

/// What the map takes of something the original has only so much of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gauge {
    pub what: Cow<'static, str>,
    pub used: u64,
    pub most: u64,
    pub unit: Unit,
    pub place: Place,
}

impl Gauge {
    pub fn over(&self) -> bool {
        self.used > self.most
    }

    /// `61.2 of 80.0 MB`, `12 of 128`.
    pub fn told(&self) -> String {
        match self.unit {
            Unit::Bytes => format!("{} of {} MB", megabytes(self.used), megabytes(self.most)),
            Unit::Count => format!("{} of {}", self.used, self.most),
        }
    }
}

/// So many bytes in megabytes, to one place, rounded up: what is over a
/// bound never reads as at it.
fn megabytes(bytes: u64) -> String {
    let tenths = (bytes * 10).div_ceil(1 << 20);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// What the original Xbox gets of a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// What stops the export first, then what is left out, then the rest.
    pub rows: Vec<Row>,
    pub gauges: Vec<Gauge>,
}

impl Check {
    /// Whether a file can be written.
    pub fn fits(&self) -> bool {
        self.rows.iter().all(|r| r.fate != Fate::Stops)
    }

    pub fn of(&self, fate: Fate) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(move |r| r.fate == fate)
    }

    fn row(&mut self, fate: Fate, what: impl Into<String>, why: impl Into<String>, place: Place) {
        self.rows.push(Row { fate, what: what.into(), why: why.into(), place });
    }

    /// A line for each thing that is not on the original as it is here.
    pub fn lines(&self) -> Vec<String> {
        self.rows.iter().map(Row::line).collect()
    }
}

impl Row {
    pub fn line(&self) -> String {
        format!("{}: {}", self.fate.label(), self.told())
    }

    /// [`Self::line`] under its fate's own heading.
    pub fn told(&self) -> String {
        format!("{}. {}", self.what, sentence(&self.why))
    }
}

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The things of a project that go with a map besides the map itself.
#[derive(Clone, Copy, Default)]
pub struct Project<'a> {
    /// The items of the packages it is played with, each with its package
    /// and its place there. Those for other maps are left alone.
    pub items: &'a [(&'a str, usize, &'a Item)],
    /// The map's name, for the items that name maps.
    pub map: &'a str,
    /// Pictures the original has in the place of the map's: a sky with its
    /// clouds painted in, for one whose clouds have depth.
    pub skies: &'a [Swap],
    /// The map's file has flag areas after the map (`game_markers::record`).
    pub flag_areas: bool,
    /// Why some of the level is not in the map: it goes in every copy of it,
    /// for either game, and could not.
    pub lacks: &'a [String],
}

/// A map for the original Xbox, or why there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// `None` when a row stops it.
    pub bytes: Option<Vec<u8>>,
    pub check: Check,
}

/// How much memory a level of `level` bytes takes to make: itself, what it is
/// taken apart into and the new file, with something over for what is between.
pub fn memory(level: u64) -> u64 {
    level.saturating_mul(4).saturating_add(64 << 20)
}

/// What [`make_step`] says it is at, in order.
pub const STEPS: [&str; 4] = [
    "Looking at the pictures, the sounds and the scripts",
    "Taking the level apart",
    "Laying the file out",
    "Reading the file back",
];

/// `source`, a map file with nothing after its end, for the original Xbox.
/// An error is a map that does not read.
pub fn make(source: &[u8], project: &Project<'_>) -> Result<Made, String> {
    make_step(source, project, &mut |_| {})
}

/// [`make`], which tells `at` each of [`STEPS`] as it begins, by its number.
/// What it holds meanwhile is within [`memory`].
pub fn make_step(source: &[u8], project: &Project<'_>, at: &mut dyn FnMut(usize)) -> Result<Made, String> {
    at(0);
    let mut check = Check::default();
    of_items(project, &mut check);
    for why in project.lacks {
        check.row(Fate::LeftOut, "Part of the level", why.as_str(), Place::Map);
    }
    if project.flag_areas {
        let why = "there each has the round area Halo 2 gives it: place it where that does well too";
        check.row(Fate::LeftOut, "The areas drawn for the game types' flags", why, Place::Map);
    }
    let edited = edited(source, project, &mut check)?;
    let mut map = Map::from_reader(Cursor::new(&edited[..])).map_err(text)?;
    at(1);
    let mut set = TagSet::from_map(&mut map).map_err(text)?;
    drop(map);
    // The set has bytes of its own.
    drop(edited);
    let (file_limit, memory_limit) =
        (TARGET.file_size_limit(set.cache_type).map_err(text)?, TARGET.metadata_limit(set.cache_type).map_err(text)?);
    let report = cache_export::export(&mut set, TARGET).map_err(text)?;
    of_report(&report, &mut check);
    // The counts come before the layout, which is refused for some of them.
    let counts = cache_export::counts(&set, TARGET);
    // Laid out by this build's own bounds, so what is over the original's is
    // told in numbers.
    set.file_size_limit = Some(CacheTarget::Port.file_size_limit(set.cache_type).map_err(text)?);
    set.metadata_limit = Some(CacheTarget::Port.metadata_limit(set.cache_type).map_err(text)?);
    at(2);
    let (bytes, layout) = set.build().map_err(text)?;
    drop(set);
    check.gauges.push(Gauge {
        what: "File".into(),
        used: layout.file_size.into(),
        most: file_limit,
        unit: Unit::Bytes,
        place: Place::Map,
    });
    check.gauges.push(Gauge {
        what: "Tag memory".into(),
        used: layout.memory_size.into(),
        most: memory_limit.into(),
        unit: Unit::Bytes,
        place: Place::Map,
    });
    for c in counts.iter().filter(|c| c.count > 0 || c.most > 0) {
        check.gauges.push(Gauge {
            what: placed(c.object_type).into(),
            used: c.count as u64,
            most: c.most as u64,
            unit: Unit::Count,
            place: Place::Placements(c.object_type),
        });
    }
    for g in check.gauges.clone().iter().filter(|g| g.over()) {
        check.row(Fate::Stops, format!("{}: {}", g.what, g.told()), change(g), g.place.clone());
    }
    check.rows.sort_by(|a, b| a.fate.cmp(&b.fate));
    let bytes = check.fits().then_some(bytes);
    if let Some(bytes) = &bytes {
        at(3);
        verified(bytes)?;
    }
    Ok(Made { bytes, check })
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// What to do about a gauge that is over.
fn change(g: &Gauge) -> &'static str {
    match (g.unit, &*g.what) {
        (Unit::Count, _) => {
            "take some of them out: the original keeps no state for more, and writes over what is beside it"
        }
        (_, "File") => "use smaller pictures, or fewer sounds and models of its own",
        _ => "use fewer kinds of thing in the map, or a level with less geometry",
    }
}

/// The placements of an object type, in words.
fn placed(object_type: Option<usize>) -> &'static str {
    match object_type.and_then(|t| OBJECT_TYPE_NAMES.get(t).copied()) {
        None => "Weapons and items on respawn points",
        Some("biped") => "Characters placed",
        Some("vehicle") => "Vehicles placed",
        Some("weapon") => "Weapons placed",
        Some("equipment") => "Equipment placed",
        Some("scenery") => "Scenery placed",
        Some("machine") => "Machines placed",
        Some("control") => "Controls placed",
        Some("light fixture") => "Lights placed",
        Some("sound scenery") => "Sounds placed",
        Some("crate") => "Crates placed",
        Some("creature") => "Creatures placed",
        Some(other) => other,
    }
}

/// The items the map does not have in itself.
fn of_items(project: &Project<'_>, check: &mut Check) {
    for (package, index, item) in project.items {
        if !item.maps.takes(project.map) {
            continue;
        }
        let Some((fate, why)) = kinds::of_item(item) else { continue };
        let kind = serde_json::to_value(item.kind).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        let name = item.source.as_deref().or(item.tag.as_deref()).or(item.preset.as_deref()).unwrap_or_default();
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let name = name.split('.').next().unwrap_or_default();
        let what = format!("{} ({})", if name.is_empty() { *package } else { name }, kind.replace('-', " "));
        check.row(fate, what, why, Place::Item { package: (*package).to_owned(), index: *index });
    }
}

/// `source` with what the original can do in the place of what it can't.
fn edited<'a>(source: &'a [u8], project: &Project<'_>, check: &mut Check) -> Result<Cow<'a, [u8]>, String> {
    let mut map = Map::from_reader(Cursor::new(source)).map_err(text)?;
    map.validate_checksum().map_err(text)?;
    let mut fields = scripts(&mut map, check)?;
    let pictures = pictures::plan(&mut map, project.skies).map_err(text)?;
    fields.extend(pictures.fields);
    for (tag, all) in by_tag(&pictures.smaller, |s| &s.tag) {
        let first = &all[0];
        let why = if all.iter().all(|s| s.was == s.now) {
            "it takes half the room, with the same colours".to_owned()
        } else {
            let [w, h] = first.now;
            format!("it is {w} by {h} there: none on the original's disc takes more room")
        };
        let [w, h] = first.was;
        check.row(Fate::Turned, format!("{} ({w} by {h})", last(tag)), why, Place::Tag(format!("bitm:{tag}")));
    }
    for (tag, all) in by_tag(&pictures.large, |l| &l.tag) {
        let ([w, h], bytes) = (all[0].size, all[0].bytes);
        let why = format!(
            "it takes {} MB and no picture on the original's disc more than {}: make it smaller if it does not show",
            megabytes(bytes.into()),
            megabytes(pictures::MOST.into())
        );
        check.row(Fate::Kept, format!("{} ({w} by {h})", last(tag)), why, Place::Tag(format!("bitm:{tag}")));
    }
    if pictures.swapped.contains(&false) {
        check.row(
            Fate::LeftOut,
            "The clouds with depth",
            "the sky was changed after the level was built with it: build the level again and they are painted in",
            Place::Sky,
        );
    } else if !pictures.swapped.is_empty() {
        check.row(
            Fate::Turned,
            "The clouds with depth",
            "they are painted into the sky, and stand still there",
            Place::Sky,
        );
    }
    sounds_and_shaders(&mut map, check)?;
    if fields.is_empty() && pictures.raw.is_empty() {
        return Ok(Cow::Borrowed(source));
    }
    let mut editor = map.edit();
    for (at, bytes) in &fields {
        editor.patch_metadata(*at, bytes).map_err(text)?;
    }
    for (at, size, bytes) in &pictures.raw {
        editor.patch_raw(*at, *size, 0, bytes).map_err(text)?;
    }
    let mut out = Cursor::new(Vec::with_capacity(source.len()));
    editor.write_to(&mut out).map_err(text)?;
    Ok(Cow::Owned(out.into_inner()))
}

fn by_tag<'a, T>(all: &'a [T], tag: impl Fn(&'a T) -> &'a String) -> BTreeMap<&'a str, Vec<&'a T>> {
    let mut out: BTreeMap<&str, Vec<&T>> = BTreeMap::new();
    for t in all {
        out.entry(tag(t)).or_default().push(t);
    }
    out
}

fn last(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// `scnr +0x238`: the script nodes' count and address.
const NODES: usize = 0x238;

/// The script nodes to write so that no script calls a builtin of ours.
fn scripts(map: &mut Map<Cursor<&[u8]>>, check: &mut Check) -> Result<Vec<(u32, Vec<u8>)>, String> {
    let (_, header) = match hs::Scenario::read_header(map) {
        Ok(h) => h,
        // A map without the tables has no scripts to look at.
        Err(_) => return Ok(Vec::new()),
    };
    let word = |at: usize| header.get(at..at + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes);
    let (count, address) = (word(NODES), word(NODES + 4));
    if count == 0 {
        return Ok(Vec::new());
    }
    if count as usize > hs::RETAIL_NODES {
        check.row(
            Fate::Stops,
            format!("The scripts: {count} words and calls"),
            format!("the original has room for {}: take some of the scripts out", hs::RETAIL_NODES),
            Place::Script(String::new()),
        );
    }
    let scenario = hs::Scenario::read(map).map_err(|e| format!("the scripts do not read: {e}"))?;
    let went = scenario.without_host_builtins();
    let mut calls: Vec<_> = went.calls.iter().collect();
    calls.sort_by_key(|c| (&c.from, c.builtin));
    calls.dedup();
    for c in calls {
        let from = if c.from.is_empty() { "a script" } else { &c.from };
        let why = if c.builtin == "time_of_day_get" {
            "the original has no time of day: the script is told -1, as here where none is set"
        } else {
            "the original has no such call: the script goes on without it"
        };
        check.row(Fate::LeftOut, format!("{} in {from}", c.builtin), why, Place::Script(c.from.clone()));
    }
    Ok(went
        .nodes
        .iter()
        .map(|(slot, node)| (address + (slot * hs::Node::SIZE) as u32, node.encode().to_vec()))
        .collect())
}

/// The sounds and the shaders the original could not play and draw. What
/// Studio makes has none of these.
fn sounds_and_shaders(map: &mut Map<Cursor<&[u8]>>, check: &mut Check) -> Result<(), String> {
    let tags: Vec<_> = (map.tags().iter())
        .filter(|t| t.location.is_some())
        .map(|t| (t.id, t.group, t.name.clone().unwrap_or_default()))
        .collect();
    for (id, group, name) in tags {
        match &group.0 {
            b"snd!" => {
                let Ok(header) = read_header(map, id) else { continue };
                if let Compression::Unknown(n) = header.compression {
                    let why =
                        format!("the original has no way to play its codec ({n}): bring the sound in again from a WAV");
                    check.row(Fate::Stops, last(&name), why, Place::Tag(format!("snd!:{name}")));
                }
            }
            b"shad" => {
                let Some(at) = map.tag(id).map_err(text)?.location.filter(|l| l.size >= 8) else { continue };
                let offset = at.space.translate(at.address, 8).map_err(text)?;
                let head = map.read_file_range(offset, 8).map_err(text)?;
                let template = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
                let known = map.tag(map::TagId(template)).is_ok_and(|t| t.group == FourCC(*b"stem"));
                if !known {
                    let why = "it has none of Halo 2's shader templates, so the original draws nothing with it: give it a material with one";
                    check.row(Fate::Stops, last(&name), why, Place::Tag(format!("shad:{name}")));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// What the export took out of the map.
fn of_report(report: &cache_export::Report, check: &mut Check) {
    let painted = check.rows.iter().any(|r| r.place == Place::Sky);
    for r in &report.removed {
        if painted && r.tag.group == FourCC(*b"clds") {
            continue;
        }
        let (fate, why) = kinds::of_group(r.tag.group);
        let place = Place::Tag(format!("{}:{}", r.tag.group, r.tag.name));
        check.row(fate, format!("{} ({})", last(&r.tag.name), r.tag.group), why, place);
    }
    for a in &report.areas {
        let place = Place::Tag(format!("{}:{}", a.tag.group, a.tag.name));
        check.row(
            Fate::LeftOut,
            format!("{} ({})", last(&a.tag.name), a.tag.group),
            kinds::of_area(a.tag.group),
            place,
        );
    }
}

/// The file is read back before anybody has it.
fn verified(bytes: &[u8]) -> Result<(), String> {
    let mut map = Map::from_reader(Cursor::new(bytes)).map_err(text)?;
    map.validate_checksum().map_err(text)?;
    if let Some(t) = map.tags().iter().find(|t| !is_retail_group(t.group)) {
        return Err(format!("the file still has a {} tag", t.group));
    }
    let again = cache_export::survey_map(bytes, TARGET).map_err(text)?;
    if !again.is_clean() || !again.refused.is_empty() {
        return Err("the file still has something of this build's in it".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "xbox_tests.rs"]
mod tests;
