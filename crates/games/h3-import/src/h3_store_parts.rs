//! The Halo 3 import's parts and their versions (docs/games/h3/import.md,
//! "Converter parts"). Each part of the output has its own version: a
//! change to one part's bytes raises that part, and an import redoes only
//! what reads it.
//!
//! | Part | Constant | Covers | A bump redoes |
//! |---|---|---|---|
//! | `h3` | [`CONVERTER`] | the store's own form: the inputs hash and index line every tag carries | every map, whole, and the cast |
//! | `structure` | [`STRUCTURE`] | `sbsp`, `ltmp`, water packs, lightmap bundles, the composed opening | every map, whole |
//! | `level` | [`LEVEL`] | the level step: objects, weapons, vehicles, characters, effects, shaders, the scenario, the entry | every map, whole, and the cast |
//! | `bitmaps` | `h3_assets::bitmaps::OUTPUT_VERSION` | every `bitm` (its memo) | every map, whole, and the cast |
//! | `sounds` | `h3_assets::sounds::OUTPUT_VERSION` | every sound (its memo) | every map, whole, and the cast |
//! | `hud` | [`HUD`] | the HUD step's `nhdt`, ramps, tints, backings and glows | the HUD step of each map, alone |
//! | `strings` | [`STRINGS`] | the strings step's `unic` | the strings step of each map, alone |
//! | `water` | [`WATER`] | the volumes in the water packs | the volumes of each map's packs, alone |
//! | `cast` | [`CAST`] | the shared campaign characters' own export | the cast |
//!
//! The version text is the parts in that order, `h3.262 structure.265 …`
//! (one short line: `<store>/halo3/converter` and the `halo3` package's
//! stamp, [`converter_version`]). A text with a part missing reads it as
//! the `h3` number, or as the current output version for `bitmaps` and
//! `sounds`: a store recorded as `h3.262` reads as every part at 262, and
//! redoes the parts whose number is above 262 now.
//!
//! `<store>/halo3/parts` keeps, per map, the version text its output was
//! made under (a line `stem<TAB>version`), written as the map's receipt is
//! ([`MapParts::done`]). Texture packs keep their own version in the pack
//! and upgrade in place (`level_packs::texture_pack`); they are no part.
//! `<store>/halo3/jobs` keeps, per multiplayer map, what its packs read
//! beyond the map set ([`JobInputs`]): a map whose texture pack is gone
//! rebuilds its packs alone from it ([`PACKS`], [`without_packs`]).
//!
//! [`CONVERTER`]: crate::h3_store_import::CONVERTER

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::h3_store_import::CONVERTER;

/// The structure BSPs: `sbsp` and `ltmp` tags, the water packs, the
/// lightmap bundles and the composed campaign opening
/// (`h3_store_import::structures`, `compose_opening`, `water_pack`,
/// `lightmaps`). Raise when their bytes change for the same map.
/// A level past one retail section per cluster also writes its `wgeo`
/// (`h3_convert::structure::wide`).
/// A structure whose page its map leaves out is read from the map that has
/// it, and one with more than 255 breakable panes breaks them a set at a
/// time.
/// A structure's plants are in its decorator cache or its own geometry, the
/// latter lit from a page of their own.
/// Geometry that only lit the lightmaps is left out.
pub const STRUCTURE: u32 = 266;

/// The level step (`h3_store_level::level`): the placed objects, the
/// Halo 3 weapons, equipment, projectiles and damage effects, the
/// vehicles, the characters, the effect library, the shaders, the
/// scenario and the level entry. Raise when any of their bytes change for
/// the same map; the shared cast reads the same conversions, so it is
/// exported again too.
/// Covenant scenarios carry movable crash debris bound to crate placements.
/// A vehicle's phantom carries all four of Halo 3's sphere sets.
/// Damage effects carry their response's directional flash (the HUD's
/// damage glow); a damage response's classes come before the effect's own
/// player responses.
/// Each multiplayer biped requests its `default` variant with every region's
/// `base` permutation, and a local Gravity Hammer collection is kept only
/// while its Halo 3 melee effects are complete.
/// A mission exports the bodies it places by hand with its squads' units,
/// and an object with an unnamed material keeps the rest of its model.
/// Avalanche's snow vehicles and light Hornet convert as their plain ones.
/// A level lists its plant sets, each stored as a `DECR` with its shader.
/// A campaign level keeps the unseen walls that stop the player.
/// What floats does so by the water's numbers and its own shape's box.
/// A match starts at the placed respawn points, not the scenario's old list.
/// A turret stands a little clear of the ground, or no one may sit at it.
/// A mission is translated whole: its scripts, squads, zones and points.
/// Its vignettes play, with the animation graphs only its scripts name.
/// Its lines are said, by the actors its scripts give them to or on the radio.
/// It has every zone set it is played in, from its first to its last.
/// A model's sections follow no more bones than a draw has room for.
/// A mesh that numbers its bones itself is drawn on the right ones. Scenery stands
/// where it is placed: a screen stays on its wall.
/// A bush lets whoever walks into it through.
/// A face makes the words it says: in a film over its clips, and in play by the two
/// face clips its graph has, from the mouths its lines carry.
/// A film is seen through lenses as wide as Halo 3's, each shot at its own exposure
/// and its actors under its own lights.
/// A plant whose picture is kept as linear light shows its own colours.
/// A prop of a vehicle has a model of its own, and the vehicle keeps its.
/// A chapter title says where it is shown.
/// A script may place more of a squad than it is by itself.
/// A squad takes the first task it can of the most pressing, not the least.
/// An actor knows how each vehicle is driven.
/// Every body a mission's squads wear has a Halo 2 unit to stand on, a giant's aside.
/// An effect a script sets off is imported, and a script's folder takes the
/// things in it that have no name. A squad stands on what it is placed on,
/// and an empty vehicle of one is there.
/// A material name cut short is the one it begins, and a small machine is
/// whole with two solid parts.
/// A mission's door that opens by itself has a position group to open by.
pub const LEVEL: u32 = 297;

/// The HUD step (`h3_store_hud`): each drawn `chdt` as an `nhdt`, with its
/// ramp, tint, backing and glow bitmaps. Raise when their bytes change. A
/// change to which HUDs are drawn or to their keys reaches the vehicles
/// and weapons that name them: raise [`LEVEL`] too.
/// Score rows draw Halo 3's unfilled meter as a backing under the fill.
/// The empty shield's glow is drawn, pulsed by the walk.
/// HUD tags carry this part's version in the index so a refreshed HUD
/// takes precedence over copies from levels still on an older HUD step.
pub const HUD: u32 = 264;

/// The strings step (`h3_store_strings`): the map's `unic` string lists.
pub const STRINGS: u32 = 262;

/// The volumes of water in a map's water packs (`h3_convert::water::volumes`):
/// their planes and flow, read from its structure designs. A bump puts them
/// in the packs on disk again and converts nothing else; a change to a
/// pack's surfaces or looks raises [`STRUCTURE`].
pub const WATER: u32 = 263;

/// The shared campaign characters' own export (`h3_store_import::shared_cast`):
/// raise for a change there that no map's level step makes.
pub const CAST: u32 = 262;

/// What a bump of a part redoes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Every map, whole.
    Whole,
    /// Its own step of each map, alone, with the map's entry updated.
    Step,
    /// Only the shared cast.
    Cast,
}

/// The parts in their order in the version text: name, version, reach.
pub fn parts() -> [(&'static str, u32, Reach); 9] {
    [
        ("h3", CONVERTER, Reach::Whole),
        ("structure", STRUCTURE, Reach::Whole),
        ("level", LEVEL, Reach::Whole),
        ("bitmaps", h3_assets::bitmaps::OUTPUT_VERSION, Reach::Whole),
        ("sounds", h3_assets::sounds::OUTPUT_VERSION, Reach::Whole),
        ("hud", HUD, Reach::Step),
        ("strings", STRINGS, Reach::Step),
        ("water", WATER, Reach::Step),
        ("cast", CAST, Reach::Cast),
    ]
}

/// The parts the shared cast's export reads: a change to one exports it again.
pub const CAST_READS: [&str; 5] = ["h3", "level", "bitmaps", "sounds", "cast"];

/// The converters' version text, recorded in the store and in the
/// `halo3` package's stamp: every part's version.
pub fn converter_version() -> String {
    parts().iter().map(|(name, v, _)| format!("{name}.{v}")).collect::<Vec<_>>().join(" ")
}

/// Each part's version in a version text, by name; `None` when it is no
/// Halo 3 import's (it does not start `h3.<n>`). A missing part reads as
/// the `h3` number, `bitmaps` and `sounds` as their current versions (a
/// text from before the parts carried only `h3.<n>`).
pub fn read(text: &str) -> Option<BTreeMap<&'static str, u32>> {
    let mut words = text.split_whitespace();
    let base: u32 = words.next()?.strip_prefix("h3.")?.parse().ok()?;
    let mut given = BTreeMap::new();
    for w in words {
        let (name, v) = w.rsplit_once('.')?;
        given.insert(name, v.parse::<u32>().ok()?);
    }
    Some(
        parts()
            .iter()
            .map(|&(name, current, _)| {
                let v = match name {
                    "h3" => base,
                    _ => given.get(name).copied().unwrap_or(match name {
                        "bitmaps" | "sounds" => current,
                        _ => base,
                    }),
                };
                (name, v)
            })
            .collect(),
    )
}

/// The parts whose version differs between the texts `was` and `now`, in
/// order. A text that does not read differs in every part.
pub fn changed(was: &str, now: &str) -> Vec<&'static str> {
    let (a, b) = (read(was), read(now));
    parts()
        .iter()
        .map(|p| p.0)
        .filter(|name| match (&a, &b) {
            (Some(a), Some(b)) => a.get(name) != b.get(name),
            _ => true,
        })
        .collect()
}

fn reach(name: &str) -> Reach {
    parts().iter().find(|p| p.0 == name).map_or(Reach::Whole, |p| p.2)
}

/// Whether a change from `was` to `now` redoes every map whole.
pub fn whole_change(was: &str, now: &str) -> bool {
    changed(was, now).iter().any(|p| reach(p) == Reach::Whole)
}

/// Whether the shared cast exported under `was` is current under `now`.
pub fn cast_current(was: &str, now: &str) -> bool {
    !changed(was, now).iter().any(|p| CAST_READS.contains(p))
}

/// What a map whose output was made under `done` needs under `now`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Redo {
    /// Every part current: skipped.
    Nothing,
    /// Only these steps' parts changed ([`Reach::Step`]), or only the
    /// map's packs are gone ([`PACKS`], [`without_packs`]): they run alone.
    Steps(Vec<&'static str>),
    /// A whole part changed, or no record: the map converts whole.
    Whole,
}

/// What a map made under `done` (`None`: no record) needs under `now`.
pub fn redo(done: Option<&str>, now: &str) -> Redo {
    let Some(done) = done else { return Redo::Whole };
    let changed = changed(done, now);
    if changed.iter().any(|p| reach(p) == Reach::Whole) {
        return Redo::Whole;
    }
    let steps: Vec<&'static str> = changed.into_iter().filter(|p| reach(p) == Reach::Step).collect();
    if steps.is_empty() { Redo::Nothing } else { Redo::Steps(steps) }
}

/// The step that rebuilds a map's files under `<data>/materials` and
/// `<data>/lightmaps` alone: its water packs, lightmap bundles and texture
/// packs, from the map set and its [`JobInputs`] line, no tag converted.
/// It is no part: the packs are redone when they are gone, not when a
/// version changes.
pub const PACKS: &str = "packs";

/// What a map needs under `redo` whose texture pack is gone (someone
/// removed `<data>/materials`). With its job inputs recorded (`recorded`,
/// [`JobInputs::of`]) its packs are rebuilt with the steps `redo` names
/// ([`PACKS`]); without, or under [`Redo::Whole`], it converts whole.
pub fn without_packs(redo: Redo, recorded: bool) -> Redo {
    match redo {
        _ if !recorded => Redo::Whole,
        Redo::Nothing => Redo::Steps(vec![PACKS]),
        Redo::Steps(mut steps) => {
            steps.push(PACKS);
            Redo::Steps(steps)
        }
        Redo::Whole => Redo::Whole,
    }
}

/// What one multiplayer map's lightmap bundles and texture packs read
/// beyond its map set: what its tags' conversion gave them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapJob {
    /// Its structure BSPs.
    pub bsps: usize,
    /// The render method paths of the native shaders its placed objects
    /// name (`LevelStep::object_methods`): their maps join each BSP's
    /// texture pack.
    pub objects: Vec<String>,
}

/// `<store>/halo3/jobs`: per multiplayer map, its [`MapJob`] (a line
/// `stem<TAB>bsps<TAB>method<TAB>method…`), written as its receipt is
/// ([`JobInputs::done`]). A map whose texture pack is gone and whose
/// receipts are current rebuilds its packs from this line ([`PACKS`])
/// rather than converting whole.
#[derive(Clone, Debug, Default)]
pub struct JobInputs {
    file: PathBuf,
    by_map: BTreeMap<String, MapJob>,
}

/// The job inputs' file name under `<store>/halo3/`.
pub const JOBS_FILE: &str = "jobs";

impl JobInputs {
    /// Reads `<dir>/jobs`; a line that does not read is left out, and its
    /// map converts whole if its packs are gone.
    pub fn load(dir: &Path) -> Self {
        let file = dir.join(JOBS_FILE);
        let by_map = hostfs::read_to_string(&file)
            .map(|text| {
                text.lines()
                    .filter_map(|line| {
                        let mut fields = line.split('\t');
                        let stem = fields.next().filter(|s| !s.is_empty())?;
                        let bsps = fields.next()?.parse().ok()?;
                        let objects = fields.filter(|m| !m.is_empty()).map(str::to_owned).collect();
                        Some((stem.to_owned(), MapJob { bsps, objects }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { file, by_map }
    }

    /// `stem`'s recorded job inputs.
    pub fn of(&self, stem: &str) -> Option<&MapJob> {
        self.by_map.get(stem)
    }

    /// Records `stem`'s job inputs and writes the file whole (a temporary
    /// renamed into place).
    pub fn done(&mut self, stem: &str, job: MapJob) -> std::io::Result<()> {
        self.by_map.insert(stem.to_owned(), job);
        if self.file.as_os_str().is_empty() {
            return Ok(());
        }
        let text: String = self
            .by_map
            .iter()
            .map(|(stem, j)| {
                let mut line = format!("{stem}\t{}", j.bsps);
                for m in &j.objects {
                    line.push('\t');
                    line.push_str(m);
                }
                line.push('\n');
                line
            })
            .collect();
        let tmp = self.file.with_extension("tmp");
        hostfs::write(&tmp, text)?;
        hostfs::rename(&tmp, &self.file)
    }
}

/// `<store>/halo3/parts`: the version text each map's output was made
/// under.
#[derive(Clone, Debug, Default)]
pub struct MapParts {
    file: PathBuf,
    by_map: BTreeMap<String, String>,
    /// Why the lines [`MapParts::load`] added for maps with none did not
    /// write, said by the import.
    pub unwritten: Option<String>,
}

/// The file's name under `<store>/halo3/`.
pub const FILE: &str = "parts";

impl MapParts {
    /// Reads `<dir>/parts`. A map in `sources` (the store's recorded
    /// levels) with no line was imported under `before`, the store's
    /// version text before this run (a store from before the parts, or a
    /// receipt whose line was not written): it takes that.
    pub fn load(dir: &Path, before: Option<&str>, sources: impl IntoIterator<Item = String>) -> Self {
        let file = dir.join(FILE);
        let by_map: BTreeMap<String, String> = hostfs::read_to_string(&file)
            .map(|text| {
                text.lines()
                    .filter_map(|l| l.split_once('\t'))
                    .filter(|(_, v)| read(v).is_some())
                    .map(|(stem, v)| (stem.to_owned(), v.to_owned()))
                    .collect()
            })
            .unwrap_or_default();
        let mut parts = Self { file, by_map, unwritten: None };
        let mut seeded = false;
        if let Some(before) = before.filter(|b| read(b).is_some()) {
            for stem in sources {
                if let std::collections::btree_map::Entry::Vacant(entry) = parts.by_map.entry(stem) {
                    entry.insert(before.to_owned());
                    seeded = true;
                }
            }
        }
        // Written at once: the store records this run's version as it
        // starts, so a line left unwritten would read as current next time.
        if seeded && let Err(e) = parts.write() {
            parts.unwritten = Some(format!("{}: not written: {e}", parts.file.display()));
        }
        parts
    }

    /// The version text `stem`'s output was made under.
    pub fn of(&self, stem: &str) -> Option<&str> {
        self.by_map.get(stem).map(String::as_str)
    }

    /// Records `stem` as made under `version` and writes the file whole
    /// (a temporary renamed into place).
    pub fn done(&mut self, stem: &str, version: &str) -> std::io::Result<()> {
        self.by_map.insert(stem.to_owned(), version.to_owned());
        self.write()
    }

    fn write(&self) -> std::io::Result<()> {
        if self.file.as_os_str().is_empty() {
            return Ok(());
        }
        let text: String = self.by_map.iter().map(|(stem, v)| format!("{stem}\t{v}\n")).collect();
        let tmp = self.file.with_extension("tmp");
        hostfs::write(&tmp, text)?;
        hostfs::rename(&tmp, &self.file)
    }
}

#[cfg(test)]
#[path = "h3_store_parts_tests.rs"]
mod tests;
