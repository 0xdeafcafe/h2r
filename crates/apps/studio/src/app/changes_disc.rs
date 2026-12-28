//! The package page's **Levels** view over one local package
//! (docs/apps/studio/design/package.md, "Levels"): for each map, the
//! tag fields that end up other than the disc's, the other changes that
//! reach it, and the changes it skips with why.
//!
//! The rows are read from the package alone: its patches resolved over the
//! tag tree ([`patches::resolve`], the rule Save and the build use) and the
//! items no patch lowers to. A field's disc value is its line's `from`, the
//! value the guard checked the map against, so a row says nothing the
//! build would not do. `package.diff` answers the same question for a
//! whole load order, by asset, over the API.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::workspace::changes_map;
use ::workspace::patches::{self, Guard, OpKind, Outcome, Patch, World};
use content::package::{Item, Kind, Maps};
use serde_yaml_ng::Value;

use super::changes_rows::{RowKey, kind_word};
use super::patch_store::{tag_words, value_words, what_words};
use crate::App;

/// One tag field a map ends up with.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldDiff {
    pub tag: String,
    /// The tag in words.
    pub name: String,
    pub path: String,
    /// The disc's value; none where the patch names none.
    pub disc: Option<Value>,
    pub package: Value,
    /// The patch that wrote it last.
    pub patch: String,
}

impl FieldDiff {
    /// The field, in words.
    pub fn field(&self) -> String {
        super::field_addr::FieldPath::new(self.path.as_str()).words()
    }

    /// The disc's value and the package's, in words.
    pub fn values(&self) -> (Option<String>, String) {
        (self.disc.as_ref().map(value_words), value_words(&self.package))
    }
}

/// Another change that reaches a map: a block, raw, new or take patch, or
/// an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherDiff {
    /// The tag or file in words.
    pub name: String,
    pub what: String,
    /// The patch's id; none for an item.
    pub patch: Option<String>,
}

/// A change a map does not take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedDiff {
    pub name: String,
    pub what: String,
    pub patch: String,
    pub why: String,
}

/// Everything the package does to one map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapDiff {
    pub map: String,
    pub fields: Vec<FieldDiff>,
    pub others: Vec<OtherDiff>,
    pub skipped: Vec<SkippedDiff>,
}

impl MapDiff {
    /// How many of its differences the map takes.
    pub fn count(&self) -> usize {
        self.fields.len() + self.others.len()
    }
}

/// One selected change's result on a level, within its own package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LevelResult {
    Applies,
    FileInScope,
    MissingTag,
    MissingLevel,
    KeptOriginal,
    Replaced,
    Rejected(String),
    Unchecked,
}

/// Why the selected change may have no verified level results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CoverageNote {
    Off,
    NoTagTree,
    OutsideLevelCheck,
    Unreadable(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Coverage {
    pub levels: BTreeMap<String, LevelResult>,
    pub note: Option<CoverageNote>,
    pub picture: Option<PictureSource>,
    /// What an item declares, even when its kind has no level results.
    pub item_scope: Option<Maps>,
}

/// A picture stored by the selected change and the sizes it explicitly holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PictureSource {
    file: String,
    pub sizes: usize,
}

impl PictureSource {
    fn new(file: &str, inputs: &[String]) -> Option<Self> {
        let extension = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
        if !matches!(extension.as_str(), "png" | "jpg" | "jpeg") {
            return None;
        }
        let sizes = 1 + inputs.iter().filter(|input| ::workspace::stored_picture::copy_of(input).is_some()).count();
        Some(Self { file: file.to_owned(), sizes })
    }

    pub(crate) fn read(&self, dir: &Path) -> Option<Arc<super::map_pack::Picture>> {
        super::map_cards::package_picture(dir, &self.file)
    }
}

/// A package against the disc.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscView {
    /// The maps the package reaches or names, by name.
    pub maps: Vec<MapDiff>,
    /// Patches turned off: they do nothing on any map.
    pub off: usize,
    /// Whether the tag tree was read. Without it only the open map and the
    /// maps the changes name are known, and no value was checked.
    pub tree: bool,
    /// Patches that cannot be read, with why.
    pub errors: Vec<String>,
    /// Resolution before the package-wide list discards each change's identity.
    pub(crate) by_change: BTreeMap<RowKey, Coverage>,
}

/// What a view is drawn from: it is read again when this changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscKey {
    root: PathBuf,
    package: String,
    /// The packages it was read from (`App::packages_written`).
    written: u64,
    index: Option<usize>,
    /// The open map, which stands in for the tree while it is not read.
    map: Option<String>,
}

impl DiscKey {
    /// The package it is of.
    pub(super) fn package(&self) -> &str {
        &self.package
    }
}

/// The package's `list` and `items` over `world`, map by map.
pub(super) fn against_disc(list: &[Patch], items: &[Item], world: &World, tree: bool, guard: &mut Guard<'_>) -> DiscView {
    let mut maps: BTreeMap<String, MapDiff> = BTreeMap::new();
    let mut sets: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut out = DiscView { tree, ..DiscView::default() };
    let mut made = patches::Made::default();
    for p in list {
        let coverage = out.by_change.entry(RowKey::Patch(p.id.clone())).or_default();
        let (group, name) = tag_words(&p.tag);
        if group == Some(map::FourCC(*b"bitm")) {
            coverage.picture = p.raw.as_ref().and_then(|raw| PictureSource::new(&raw.source, &raw.inputs))
                .or_else(|| p.new.as_ref().and_then(|new| PictureSource::new(&new.source, &[])));
        }
        if !p.on {
            coverage.note = Some(CoverageNote::Off);
            out.off += 1;
            continue;
        }
        let resolved = match patches::resolve_after(p, world, &made, guard).and_then(|r| made.note(p, &r).map(|()| r)) {
            Ok(r) => r,
            Err(e) => {
                out.errors.push(format!("{}: {e}", p.id));
                coverage.note = Some(CoverageNote::Unreadable(e));
                continue;
            }
        };
        if !tree {
            unchecked(coverage, &p.maps, world);
        }
        let set = matches!(p.op(), Ok(OpKind::Set));
        for (map, outcome) in resolved.maps {
            let (result, why) = match outcome {
                Outcome::Applies => (LevelResult::Applies, None),
                Outcome::Skipped(why) => (LevelResult::Rejected(why.clone()), Some(why)),
                // A class of maps is not a promise that each holds the tag.
                Outcome::Lacks if matches!(p.maps, Maps::Scope(_)) => continue,
                Outcome::Lacks => {
                    let result = if world.maps.contains_key(&map) || world.forks.contains_key(&map) {
                        LevelResult::MissingTag
                    } else {
                        LevelResult::MissingLevel
                    };
                    (result, Some("the map does not hold it".to_owned()))
                }
            };
            if tree {
                coverage.levels.insert(map.clone(), result);
                if set && why.is_none() {
                    sets.entry(map.clone()).or_default().insert(p.id.clone());
                }
            }
            let row = maps.entry(map).or_default();
            match why {
                Some(why) => row.skipped.push(SkippedDiff { name: name.clone(), what: what_words(p), patch: p.id.clone(), why }),
                None if set => write_fields(row, p, &name),
                None => row.others.push(OtherDiff { name: name.clone(), what: what_words(p), patch: Some(p.id.clone()) }),
            }
        }
    }
    for item in items.iter().filter(|i| !patches::is_lowered(list, i)) {
        let kind = kind_word(item);
        let key = RowKey::Item(item.source.clone().unwrap_or_else(|| kind.clone()));
        let coverage = out.by_change.entry(key).or_default();
        coverage.item_scope = Some(item.maps.clone());
        if matches!(item.kind, Kind::Bitmap | Kind::BitmapImages) {
            coverage.picture = item.source.as_deref().and_then(|file| PictureSource::new(file, &item.inputs));
        }
        if !changes_map(item) {
            coverage.note = Some(CoverageNote::OutsideLevelCheck);
            continue;
        }
        if !tree {
            unchecked(coverage, &item.maps, world);
        }
        let name = item.source.clone().or_else(|| item.tag.clone()).unwrap_or_else(|| kind.clone());
        for map in world.in_scope(&item.maps) {
            if tree {
                let result = if world.maps.contains_key(&map) || world.forks.contains_key(&map) {
                    LevelResult::FileInScope
                } else {
                    LevelResult::MissingLevel
                };
                coverage.levels.insert(map.clone(), result);
            }
            maps.entry(map).or_default().others.push(OtherDiff { name: name.clone(), what: kind.clone(), patch: None });
        }
    }
    let by_change = &mut out.by_change;
    out.maps = maps
        .into_iter()
        .map(|(map, mut d)| {
            let written = sets.get(&map).map(|_| d.fields.iter().map(|f| f.patch.clone()).collect::<BTreeSet<_>>());
            // Set back to the disc's own value: no difference.
            d.fields.retain(|f| f.disc.as_ref() != Some(&f.package));
            if let (Some(set), Some(written)) = (sets.remove(&map), written) {
                let left: BTreeSet<&str> = d.fields.iter().map(|f| f.patch.as_str()).collect();
                for id in set.into_iter().filter(|id| !left.contains(id.as_str())) {
                    let result = if written.contains(&id) { LevelResult::KeptOriginal } else { LevelResult::Replaced };
                    if let Some(coverage) = by_change.get_mut(&RowKey::Patch(id)) {
                        coverage.levels.insert(map.clone(), result);
                    }
                }
            }
            MapDiff { map, ..d }
        })
        .filter(|d| d.count() + d.skipped.len() > 0)
        .collect();
    out
}

fn unchecked(coverage: &mut Coverage, maps: &Maps, world: &World) {
    coverage.note = Some(CoverageNote::NoTagTree);
    if matches!(maps, Maps::Names(_)) {
        coverage.levels.extend(world.in_scope(maps).into_iter().map(|map| (map, LevelResult::Unchecked)));
    }
}

/// Patch `p`'s lines on a map: a later line on a field replaces the value
/// and keeps the first disc value named.
fn write_fields(row: &mut MapDiff, p: &Patch, name: &str) {
    for line in &p.set {
        match row.fields.iter_mut().find(|f| f.tag == p.tag && f.path == line.path) {
            Some(f) => {
                f.disc = f.disc.take().or_else(|| line.from.clone());
                f.package = line.value.clone();
                f.patch = p.id.clone();
            }
            None => row.fields.push(FieldDiff {
                tag: p.tag.clone(),
                name: name.to_owned(),
                path: line.path.clone(),
                disc: line.from.clone(),
                package: line.value.clone(),
                patch: p.id.clone(),
            }),
        }
    }
}

impl DiscView {
    /// The level results for a patch or manifest row of this package.
    pub(crate) fn coverage(&self, key: &RowKey) -> Option<&Coverage> {
        self.by_change.get(key)
    }

    /// The tags and files that differ on any map, each once.
    pub fn assets(&self) -> usize {
        let mut seen = BTreeSet::new();
        for m in &self.maps {
            seen.extend(m.fields.iter().map(|f| f.tag.as_str()));
            seen.extend(m.others.iter().map(|o| o.name.as_str()));
        }
        seen.len()
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The selected change's stored image, when it has a readable source.
    pub(crate) fn read_change_picture(&self, package: &str, source: &PictureSource) -> Option<Arc<super::map_pack::Picture>> {
        let dir = super::package_journal::dir_of(&self.data_root(), package).ok().flatten()?;
        source.read(&dir)
    }

    /// What [`Self::package_against_disc`] of `pkg` reads now.
    pub fn against_disc_key(&self, pkg: &str) -> DiscKey {
        DiscKey {
            root: self.data_root(),
            package: pkg.to_owned(),
            written: self.packages_written(),
            index: self.index_now().map(|i| std::sync::Arc::as_ptr(&i) as usize),
            map: self.loaded_map().map(str::to_owned),
        }
    }

    /// Package `pkg` against the disc (module docs).
    pub fn package_against_disc(&mut self, pkg: &str) -> Result<DiscView, String> {
        let list = self.patches_read(pkg)?;
        let items = super::changes_read::items_of(&self.data_root(), pkg)?;
        let over = self.patches_over(&list);
        Ok(against_disc(&list, &items, &over.world, over.tree.is_some(), &mut *over.guard()))
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::app::graph::tests::Temp;
    use crate::app::package_doc;
    use crate::app::patch_store::tests::{FIELD, TAG, guarded, names, tree};

    fn app(t: &Temp) -> App {
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        tree(&app.tags_root());
        app.start_index();
        app.wait_index();
        package_doc::new(&app.data_root(), "br", "BR").unwrap();
        app
    }

    fn map<'a>(v: &'a DiscView, name: &str) -> &'a MapDiff {
        v.maps.iter().find(|m| m.map == name).unwrap_or_else(|| panic!("no {name}: {v:?}"))
    }

    fn number(v: &Value) -> f64 {
        v.as_f64().unwrap()
    }

    fn coverage<'a>(view: &'a DiscView, patch: &str) -> &'a Coverage {
        view.coverage(&RowKey::Patch(patch.into())).unwrap()
    }

    #[test]
    fn each_map_lists_the_fields_that_differ_and_the_changes_it_skips() {
        let t = Temp::new("against-disc");
        let mut app = app(&t);
        app.patches_write("br", &[guarded("p-0001", Maps::default())]).unwrap();
        let v = app.package_against_disc("br").unwrap();
        assert!(v.tree);
        // 01a lacks the tag, and no change names it.
        assert_eq!(v.maps.iter().map(|m| m.map.as_str()).collect::<Vec<_>>(), ["05a", "05b", "lockout", "midship"]);
        let lockout = map(&v, "lockout");
        assert_eq!(lockout.count(), 1);
        let f = &lockout.fields[0];
        assert_eq!((f.tag.as_str(), f.path.as_str(), f.patch.as_str()), (TAG, FIELD, "p-0001"));
        assert_eq!((f.disc.as_ref().map(number), number(&f.package)), (Some(8.0), 10.0));
        let campaign = map(&v, "05a");
        assert_eq!(campaign.count(), 0);
        assert!(campaign.skipped[0].why.starts_with("was 6"), "{campaign:?}");
        assert_eq!(v.assets(), 1);
        let selected = coverage(&v, "p-0001");
        assert_eq!(selected.levels.get("lockout"), Some(&LevelResult::Applies));
        assert!(matches!(selected.levels.get("05a"), Some(LevelResult::Rejected(why)) if why.starts_with("was 6")));
        assert!(!selected.levels.contains_key("01a"), "an all-level change does not promise that each level has the tag");
    }

    #[test]
    fn a_later_patch_wins_and_a_field_put_back_to_the_disc_is_no_difference() {
        let t = Temp::new("against-disc-later");
        let mut app = app(&t);
        let mut later = guarded("p-0002", names(&["lockout"]));
        later.set[0].value = ::workspace::SetLine::from_json(FIELD, &json!(12.0)).unwrap().value;
        let mut back = guarded("p-0003", names(&["midship"]));
        back.set[0].value = back.set[0].from.clone().unwrap();
        app.patches_write("br", &[guarded("p-0001", Maps::default()), later, back]).unwrap();
        let v = app.package_against_disc("br").unwrap();
        let f = &map(&v, "lockout").fields;
        assert_eq!(f.len(), 1, "one row a field: {f:?}");
        assert_eq!((number(&f[0].package), f[0].patch.as_str()), (12.0, "p-0002"));
        assert!(!v.maps.iter().any(|m| m.map == "midship"), "midship is as the disc has it: {v:?}");
        assert_eq!(coverage(&v, "p-0001").levels["lockout"], LevelResult::Replaced);
        assert_eq!(coverage(&v, "p-0002").levels["lockout"], LevelResult::Applies);
        assert_eq!(coverage(&v, "p-0003").levels["midship"], LevelResult::KeptOriginal);
    }

    #[test]
    fn patches_that_are_off_are_counted_and_a_named_map_without_the_tag_says_so() {
        let t = Temp::new("against-disc-off");
        let mut app = app(&t);
        let mut off = guarded("p-0001", Maps::default());
        off.on = false;
        app.patches_write("br", &[off, guarded("p-0002", names(&["01a"]))]).unwrap();
        let v = app.package_against_disc("br").unwrap();
        assert_eq!(v.off, 1);
        assert_eq!(v.maps.len(), 1, "{v:?}");
        assert_eq!(v.maps[0].skipped[0].why, "the map does not hold it");
        assert_eq!(v.assets(), 0);
        assert_eq!(coverage(&v, "p-0001").note, Some(CoverageNote::Off));
        assert_eq!(coverage(&v, "p-0002").levels["01a"], LevelResult::MissingTag);
    }

    #[test]
    fn an_item_no_patch_lowers_to_is_listed_on_the_maps_it_names() {
        let world = World {
            maps: [("lockout", content::package::MapScope::Multiplayer), ("05a", content::package::MapScope::Campaign)]
                .into_iter()
                .map(|(m, class)| (m.to_owned(), patches::MapInfo { class, tags: BTreeMap::new() }))
                .collect(),
            ..World::default()
        };
        let item = |kind: &str, source: &str| -> Item {
            serde_json::from_value(json!({"kind": kind, "source": source, "tag": "sound\\shot", "maps": ["lockout"]})).unwrap()
        };
        // Rules are read by the game, not built into a map.
        let v = against_disc(&[], &[item("sound", "shot.wav"), item("rules", "a.rules")], &world, true, &mut |_, _, _| Ok(None));
        assert_eq!(v.maps.len(), 1, "{v:?}");
        assert_eq!(v.maps[0].map, "lockout");
        assert_eq!(v.maps[0].others, [OtherDiff { name: "shot.wav".into(), what: "sound".into(), patch: None }]);
        let shot = v.coverage(&RowKey::Item("shot.wav".into())).unwrap();
        assert_eq!(shot.levels["lockout"], LevelResult::FileInScope);
        let rules = v.coverage(&RowKey::Item("a.rules".into())).unwrap();
        assert_eq!(rules.note, Some(CoverageNote::OutsideLevelCheck));
    }

    #[test]
    fn an_unread_tree_shows_only_a_changes_own_named_levels_as_unchecked() {
        let broad = guarded("p-0001", Maps::default());
        let named = guarded("p-0002", names(&["lockout"]));
        let world = World {
            maps: ["lockout", "midship"].into_iter().map(|map| {
                (map.into(), patches::MapInfo {
                    class: content::package::MapScope::Multiplayer,
                    tags: [(broad.key().unwrap(), None)].into(),
                })
            }).collect(),
            ..World::default()
        };
        let v = against_disc(&[broad, named], &[], &world, false, &mut |_, _, _| Ok(None));
        assert_eq!(coverage(&v, "p-0001").note, Some(CoverageNote::NoTagTree));
        assert!(coverage(&v, "p-0001").levels.is_empty());
        assert_eq!(coverage(&v, "p-0002").levels, BTreeMap::from([("lockout".into(), LevelResult::Unchecked)]));
    }

    #[test]
    fn a_paint_change_reads_its_saved_picture_and_counts_the_smaller_copies() {
        let inputs = ["painted.copy1.png".into(), "painted.toml".into(), "painted-layer.png".into()];
        let mut paint = guarded("p-0001", Maps::default());
        paint.tag = r"bitm:objects\paint".into();
        paint.set.clear();
        paint.raw = Some(patches::RawOp {
            image: Some(0),
            source: "painted.png".into(),
            inputs: inputs.into(),
            was: None,
        });
        let view = against_disc(&[paint], &[], &World::default(), false, &mut |_, _, _| Ok(None));
        let source = coverage(&view, "p-0001").picture.as_ref().unwrap();
        assert_eq!(source.sizes, 2);

        let t = Temp::new("change-source-picture");
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        let data = app.data_root();
        package_doc::new(&data, "paint", "Paint").unwrap();
        let dir = super::super::package_journal::dir_of(&data, "paint").unwrap().unwrap();
        let pixels = [12, 34, 56, 255].repeat(6);
        let png = crate::app::plan_draft::encode_png(&pixels, [3, 2]).unwrap();
        std::fs::write(dir.join("painted.png"), png).unwrap();
        let art = app.read_change_picture("paint", source).unwrap();
        assert_eq!(([art.width, art.height], art.rgba.as_slice()), ([3, 2], pixels.as_slice()));
    }
}
