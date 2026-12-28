//! Placing something another map holds (docs/apps/studio/editor-scenario.md,
//! "From another map"). The open level names the tag as one to come
//! (`Scenario::expect_tag`) and places it at once, like any of its own:
//! undo, the palettes and the level document all take it by its path.
//!
//! What makes the tag real is a take in the package the level is saved in.
//! **Save** writes one for every tag the level places and no package takes
//! yet, with the level, and takes out its own ones nothing places any more
//! ([`App::save_brought`]). A level opened with a package names what the
//! package takes, so it is placed and seen again
//! ([`App::expect_package_takes`]). A play copy has the tags built into it
//! ([`play`]). A map that is a file or a map package of its own has no such
//! list: its save builds them into the map itself, the same way
//! (`App::with_copies`), and it holds them from then on.
use std::collections::BTreeMap;

use ::content::package::Maps;
use ::tags::defs::parse_fourcc;
use ::tags::repo::TagKey;
use ::workspace::edits::key_text;
use ::workspace::journal::Note;
use ::workspace::patches::{self, Patch};
use map::{FourCC, TagId};
use scenario_edit::BlockKind;
use scenario_edit::geometry::Vec3;

use super::App;
use super::edit_lines;
use super::interact::asset_tag;
#[cfg(feature = "native")]
use super::patch_store::bring::Preview;
use super::place_tools::Item;
use super::tag_tree::leaf;
use crate::viewport::scatter::Point;

#[cfg(feature = "native")]
pub(super) mod play;

/// The label of the takes Save writes. It takes those out again, and no
/// other.
const LABEL: &str = "Placed on the level";

/// Why the other levels cannot say who has a tag, and what makes them.
const OTHERS_UNREAD: &str = if cfg!(feature = "native") {
    "the other levels' tags are not on this computer to bring it from"
} else {
    "the other levels' tags are not read yet: All levels in the Library reads them"
};
const SET_UP: &str = if cfg!(feature = "native") {
    "set up the tag library, in the Library under Tags, to bring it in from another"
} else {
    "All levels in the Library reads the others, to bring it in from one of them"
};

const DECR: FourCC = FourCC(*b"DECR");
const CREA: FourCC = FourCC(*b"crea");

/// A thing of a stroke: of the open level, or of another map.
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    Here(Item),
    Foreign(TagKey),
}

/// A tag the level places and the open map does not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coming {
    pub key: TagKey,
    /// The map it is taken from.
    pub from: String,
}

/// The open level's tags from other maps, by the id the level has them
/// under.
#[derive(Debug, Default)]
pub(crate) struct PlaceBring {
    coming: BTreeMap<TagId, Coming>,
}

/// The tag `asset` names, `tag:<group>:<path>` with or without the `tag:`.
pub(super) fn key_of(asset: &str) -> Option<TagKey> {
    let (group, path) = asset.strip_prefix("tag:").unwrap_or(asset).split_once(':')?;
    Some(TagKey::new(parse_fourcc(group)?, path.replace('/', "\\")))
}

/// Whether `p` brings `key` into `map`.
fn brings(p: &Patch, key: &TagKey, map: &str) -> bool {
    p.on && p.take.is_some() && p.maps.takes(map) && p.key().is_ok_and(|k| same(&k, key))
}

fn same(a: &TagKey, b: &TagKey) -> bool {
    a.group == b.group && a.path.eq_ignore_ascii_case(&b.path)
}

/// Whether `key` is a Halo 1 or Halo 3 thing of the store on this computer.
/// A page has none.
fn is_converted(key: &TagKey) -> bool {
    #[cfg(feature = "native")]
    return super::cross_game::is_converted(key);
    #[cfg(not(feature = "native"))]
    {
        let _ = key;
        false
    }
}

impl App {
    /// The block a tag of `group` is placed in, by the palettes' own groups.
    pub fn placing_block(&self, group: FourCC) -> Option<BlockKind> {
        let blocks = &self.session.scenario()?.blocks;
        let takes = |b: &&scenario_edit::scenario::Block| {
            b.def.palette.as_ref().is_some_and(|p| p.groups.contains(&group.0))
        };
        blocks.iter().find(takes).map(|b| b.def.kind)
    }

    /// Whether a level can place a tag of `group`: as an object, as plants,
    /// or as what a flock is of.
    pub(super) fn places_group(&self, group: FourCC) -> bool {
        matches!(group, DECR | CREA) || self.placing_block(group).is_some()
    }

    /// Whether the level is saved in a package: neither a map file of its
    /// own nor a map package's.
    #[cfg(feature = "native")]
    pub(crate) fn kept_in_package(&self) -> bool {
        self.level_goes_to_package() && self.saved_path().is_none() && self.session.package_dir().is_none()
    }

    /// Why the open level takes nothing of another map whatever is done, if
    /// it does not. A page builds packages on the disc's own levels alone.
    pub(crate) fn brings_nothing(&self) -> Option<&'static str> {
        #[cfg(feature = "native")]
        return None;
        #[cfg(not(feature = "native"))]
        self.takes_nothing()
    }

    /// Why nothing of another map can be placed on the open level.
    pub fn bring_refusal(&self) -> Option<String> {
        if let Some(why) = self.brings_nothing() {
            return Some(why.into());
        }
        if !self.level_goes_to_package() {
            return Some("another map's things come in with a save, and what is changed here is saved nowhere".into());
        }
        let why = self.level_file.unread.as_ref()?;
        Some(format!("the level saved in its package did not open ({why}), so what comes in could not be saved with it"))
    }

    /// The tag `asset` names, of the open map or one to come.
    pub(crate) fn placing_tag(&self, asset: &str) -> Result<TagId, String> {
        asset_tag(&self.tags, asset)
            .map(|t| t.id)
            .or_else(|why| self.coming_tag(asset).ok_or_else(|| self.others_unread(asset).unwrap_or(why)))
    }

    /// Why no other level can be asked for `asset` yet: their tags are not
    /// read. `None` when they are, and for what no level places.
    fn others_unread(&self, asset: &str) -> Option<String> {
        let key = key_of(asset).filter(|k| self.places_group(k.group) && !is_converted(k))?;
        let name = leaf(&key.path);
        let status = self.index_status();
        match status["state"].as_str()? {
            "building" => Some(format!(
                "{name} is not in this level, and the other levels are still being read ({} of {}): try again when they are",
                status["maps_done"], status["maps_total"]
            )),
            "none" => Some(format!(
                "{name} is not in this level, and {OTHERS_UNREAD}"
            )),
            "failed" => Some(format!("{name} is not in this level, and the other levels did not read: {}", status["error"].as_str()?)),
            _ => None,
        }
    }

    /// The tag to come that `asset` names.
    pub(crate) fn coming_tag(&self, asset: &str) -> Option<TagId> {
        let key = key_of(asset)?;
        self.place_bring.coming.iter().find(|(_, c)| same(&c.key, &key)).map(|(id, _)| *id)
    }

    /// What the palettes call tag `id` of the level, when it is to come from
    /// another map.
    pub(crate) fn brought_piece(&self, id: TagId) -> Option<String> {
        let coming = self.place_bring.coming.get(&id).map(|c| format!("tag:{}", key_text(&c.key)));
        // A copy looks as what it is a copy of, which the disc has.
        coming.or_else(|| {
            self.tags.copied(id)?;
            edit_lines::tag_ref(&self.tags, self.tags.root_like(id)).map(|like| format!("tag:{like}"))
        })
    }

    /// Whether the level may place a tag the open map does not hold.
    pub(crate) fn places_brought(&self) -> bool {
        !self.place_bring.coming.is_empty() || !self.tags.copies().is_empty()
    }

    /// The tags the level has from other maps.
    pub fn brought(&self) -> impl Iterator<Item = &Coming> {
        self.place_bring.coming.values()
    }

    /// How much floor `item` takes. The model of a tag to come is not read
    /// before it is in a map: the disc's catalogue knows its size, where
    /// there is one.
    pub(crate) fn thing_radius(&self, item: &Item) -> f32 {
        let listed = || Some(self.session.scenario()?.block(item.block).palette.get(item.palette?)?.id);
        let coming = item.tag.or_else(listed).and_then(|id| self.place_bring.coming.get(&id));
        coming.map_or_else(|| self.desk().brush_radius(item), |c| self.catalogue_radius(&c.key))
    }

    /// How much floor `key` takes by the catalogue, else by its model (a
    /// Halo 1 or Halo 3 thing is not in the catalogue); 0 when neither says.
    pub(crate) fn catalogue_radius(&self, key: &TagKey) -> f32 {
        let id = format!("tag:{}", key_text(key));
        let entry = self.palettes.known().and_then(|c| c.get(&id));
        entry.map(level_palettes::Entry::footprint).or_else(|| self.piece_reach(&id)).unwrap_or(0.0)
    }

    /// A take of each of `keys` into the open level, counted. Nothing is
    /// written.
    #[cfg(feature = "native")]
    pub fn takes_preview(&mut self, keys: &[TagKey]) -> Result<Vec<Preview>, String> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(why) = self.bring_refusal() {
            return Err(why);
        }
        let pkg = self.level_file.package.clone().unwrap_or_else(|| self.patch_package(None));
        let maps = self.bring_default_maps()?;
        keys.iter()
            .map(|key| {
                let from = self.bring_donor(key, None)?;
                self.bring_preview_take(&pkg, key, &from, maps.clone())
            })
            .collect()
    }

    /// Name each of `previews` on the open level, to place at once: its ids,
    /// in order. All of them, or none when one cannot come.
    #[cfg(feature = "native")]
    pub fn bring_in(&mut self, previews: &[Preview]) -> Result<Vec<TagId>, String> {
        if previews.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(why) = self.bring_refusal() {
            return Err(why);
        }
        let root = self.tags_root();
        let mut take = Vec::new();
        for p in previews {
            let problems = p.problems();
            if !problems.is_empty() {
                return Err(format!("{}: {}", p.patch.tag, problems.join("; ")));
            }
            if let Some(why) = p.donor.as_ref().and_then(|d| d.stale(&root)) {
                return Err(why);
            }
            let from = p.patch.take.as_ref().ok_or("a bring is a take")?.from.clone();
            take.push(Coming { key: p.patch.key()?, from });
        }
        take.into_iter().map(|c| self.expect(c)).collect()
    }

    /// The thing `asset` names, brought in from the map that has it.
    pub(crate) fn bring_named(&mut self, asset: &str) -> Result<TagId, String> {
        let why = match self.placing_tag(asset) {
            Ok(id) => return Ok(id),
            Err(why) => why,
        };
        let Some((key, maps)) = self.foreign_tag(asset) else { return Err(self.not_here(asset, why)) };
        if !self.places_group(key.group) {
            return Err(format!("{} is not something a level places", leaf(&key.path)));
        }
        self.bring_key(asset, key, &maps)
    }

    #[cfg(feature = "native")]
    fn bring_key(&mut self, asset: &str, key: TagKey, _maps: &[String]) -> Result<TagId, String> {
        let previews = self.takes_preview(&[key])?;
        self.bring_in(&previews)?.first().copied().ok_or_else(|| format!("{asset} did not come in"))
    }

    /// The page has no tree to count what comes with it: the build of the
    /// package reads that off the disc, and says what cannot be carried over.
    #[cfg(not(feature = "native"))]
    fn bring_key(&mut self, asset: &str, key: TagKey, maps: &[String]) -> Result<TagId, String> {
        if let Some(why) = self.bring_refusal() {
            return Err(why);
        }
        let from = maps.iter().find(|m| self.disc_has(m)).ok_or_else(|| format!("no level of the open disc has {asset}"))?;
        self.expect(Coming { key, from: from.clone() })
    }

    /// Why `asset` can't be placed, `why` being what the open level says of
    /// it. The things of other levels are found in the tag library, so until
    /// that is read the way to one is to set it up.
    pub(super) fn not_here(&self, asset: &str, why: String) -> String {
        let Some(key) = key_of(asset).filter(|_| self.index_now().is_none()) else { return why };
        let name = leaf(&key.path);
        if self.index_status()["state"] == "building" {
            return format!("{name} is not in this level, and the tag library that finds it in others is still being read");
        }
        format!("{name} is not in this level: {SET_UP}")
    }

    /// Whether a drop of `asset` on the viewport places it from another map.
    pub(super) fn brings_placed(&self, asset: &str) -> bool {
        self.bring_refusal().is_none()
            && self.foreign_tag(asset).is_some_and(|(key, _)| self.placing_block(key.group).is_some())
    }

    /// Put the thing `asset` names, which another map holds, on the open
    /// level at `at`, as one undo step. What it did, for the status bar.
    pub(super) fn drop_brought(&mut self, asset: &str, at: Vec3, pose: Option<crate::viewport::placing::Placed>) -> Result<String, String> {
        let id = self.bring_named(asset)?;
        let item = self.brush_item(id)?;
        let point = Point {
            at, ypr: pose.map_or([0.0; 3], |p| p.ypr), scale: pose.map_or(1.0, |p| p.scale),
            normal: self.session.facing_at(at),
        };
        self.brush_commit(&[item], &[point], &[0])?;
        let from = self.place_bring.coming.get(&id).map(|c| format!(" from {}", c.from)).unwrap_or_default();
        let name = asset.rsplit(['\\', '/']).next().unwrap_or(asset);
        let home = if self.kept_in_package() { "the level's package" } else { "the map" };
        Ok(format!("placed {name}{from}: Save puts it in {home}"))
    }

    fn expect(&mut self, coming: Coming) -> Result<TagId, String> {
        let id = self.session.expect_tag(coming.key.group, &coming.key.path).map_err(|e| e.to_string())?;
        if self.session.scenario().is_some_and(|s| s.is_expected(id)) {
            self.place_bring.coming.insert(id, coming);
        }
        Ok(id)
    }

    /// Name the tags the enabled packages take for `map`, which is open and
    /// does not hold them, so its level can place them.
    pub(super) fn expect_package_takes(&mut self, map: &str) {
        for package in self.stack_packages() {
            // A list that does not read is named by the packages list.
            for p in self.patches_read(&package).unwrap_or_default() {
                let Some(take) = p.take.as_ref().filter(|_| p.on && p.maps.takes(map)) else { continue };
                let Some(key) = p.key().ok().filter(|k| self.places_group(k.group)) else { continue };
                if self.expect(Coming { key, from: take.from.clone() }).is_err() {
                    return;
                }
            }
        }
    }

    /// The level opened: none of the last one's tags are this one's.
    pub(super) fn forget_brought(&mut self) {
        self.place_bring = PlaceBring::default();
    }

    /// The tags to come the level names: in a palette, as plants, or in a
    /// flock.
    pub(super) fn brought_used(&self) -> Vec<&Coming> {
        let Some(s) = self.session.scenario() else { return Vec::new() };
        let plants = self.session.plants();
        let used = |(id, c): &(&TagId, &Coming)| {
            let set = key_text(&c.key);
            s.blocks.iter().any(|b| b.palette.iter().any(|t| t.id == **id))
                || plants.is_some_and(|p| p.0.iter().any(|r| r.set.eq_ignore_ascii_case(&set) && !r.plants.is_empty()))
                || super::creatures::file::uses(self.session.flocks(), &c.key)
        };
        self.place_bring.coming.iter().filter(used).map(|(_, c)| c).collect()
    }

    /// Save the takes of what the level places from other maps in its
    /// package, else in `target`, as one change: before the level, which
    /// names them. What it did, or nothing.
    pub(super) fn save_brought(&mut self, target: &str) -> Result<Option<String>, String> {
        if self.level_file.unread.is_some() {
            // The level in the package may place what this one does not show.
            return Ok(None);
        }
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let used: Vec<Coming> = self.brought_used().into_iter().cloned().collect();
        let pkg = self.level_file.package.clone().unwrap_or_else(|| target.to_owned());
        let list = self.patches_read(&pkg)?;
        let gives = |p: &Patch, key: &TagKey| brings(p, key, &map);
        let elsewhere: Vec<Patch> = self
            .stack_packages()
            .into_iter()
            .filter(|other| *other != pkg)
            .flat_map(|other| self.patches_read(&other).unwrap_or_default())
            .collect();
        // Its own takes of things that are gone go.
        let ours = |p: &Patch| {
            p.label.as_deref() == Some(LABEL) && p.take.is_some() && matches!(&p.maps, Maps::Names(n) if *n == [map.clone()])
        };
        let mut next: Vec<Patch> =
            list.iter().filter(|p| !ours(p) || used.iter().any(|c| gives(p, &c.key))).cloned().collect();
        let gone = list.len() - next.len();
        let mut came = Vec::new();
        for c in &used {
            if next.iter().chain(&elsewhere).any(|p| gives(p, &c.key)) {
                continue;
            }
            let id = patches::next_id(&next);
            let take = Patch::take(&id, &key_text(&c.key), &c.from, None, Maps::Names(vec![map.clone()]))?;
            next.push(Patch { label: Some(LABEL.to_owned()), ..take });
            came.push(leaf(&c.key.path).to_owned());
        }
        if came.is_empty() && gone == 0 {
            return Ok(None);
        }
        let said = match (came.len(), gone) {
            (0, n) => format!("took {n} of other maps' things out of {pkg}: {map} places them no more"),
            (_, 0) => format!("{map} takes {} into {pkg}", came.join(", ")),
            (_, n) => format!("{map} takes {} into {pkg}, and {n} it places no more are out", came.join(", ")),
        };
        let note = Note { name: Some(said.clone()), ..Note::default() };
        self.patches_write_recorded(&pkg, &next, note, Vec::new())?;
        Ok(Some(said))
    }
}
