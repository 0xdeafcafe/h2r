//! The Changes page's **Levels** view over one local package
//! (docs/apps/studio/design/changes.md, "Levels"): for each map, the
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
use std::path::PathBuf;

use ::workspace::changes_map;
use ::workspace::patches::{self, Guard, OpKind, Outcome, Patch, World};
use content::package::{Item, Maps};
use serde_yaml_ng::Value;

use super::changes_rows::kind_word;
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
}

/// What a view is drawn from: it is read again when this changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscKey {
    root: PathBuf,
    package: String,
    rev: u64,
    index: Option<usize>,
    /// The open map, which stands in for the tree while it is not read.
    map: Option<String>,
}

/// The package's `list` and `items` over `world`, map by map.
fn against_disc(list: &[Patch], items: &[Item], world: &World, tree: bool, guard: &mut Guard<'_>) -> DiscView {
    let mut maps: BTreeMap<String, MapDiff> = BTreeMap::new();
    let mut out = DiscView { tree, ..DiscView::default() };
    let mut made = patches::Made::default();
    for p in list {
        if !p.on {
            out.off += 1;
            continue;
        }
        let resolved = match patches::resolve_after(p, world, &made, guard).and_then(|r| made.note(p, &r).map(|()| r)) {
            Ok(r) => r,
            Err(e) => {
                out.errors.push(format!("{}: {e}", p.id));
                continue;
            }
        };
        let name = tag_words(&p.tag).1;
        for (map, outcome) in resolved.maps {
            let why = match outcome {
                Outcome::Applies => None,
                Outcome::Skipped(why) => Some(why),
                // A class of maps is not a promise that each holds the tag.
                Outcome::Lacks if matches!(p.maps, Maps::Scope(_)) => continue,
                Outcome::Lacks => Some("the map does not hold it".to_owned()),
            };
            let row = maps.entry(map).or_default();
            match why {
                Some(why) => row.skipped.push(SkippedDiff { name: name.clone(), what: what_words(p), patch: p.id.clone(), why }),
                None if matches!(p.op(), Ok(OpKind::Set)) => write_fields(row, p, &name),
                None => row.others.push(OtherDiff { name: name.clone(), what: what_words(p), patch: Some(p.id.clone()) }),
            }
        }
    }
    for item in items.iter().filter(|i| changes_map(i) && !patches::is_lowered(list, i)) {
        let kind = kind_word(item);
        let name = item.source.clone().or_else(|| item.tag.clone()).unwrap_or_else(|| kind.clone());
        for map in world.in_scope(&item.maps) {
            maps.entry(map).or_default().others.push(OtherDiff { name: name.clone(), what: kind.clone(), patch: None });
        }
    }
    out.maps = maps
        .into_iter()
        .map(|(map, mut d)| {
            // Set back to the disc's own value: no difference.
            d.fields.retain(|f| f.disc.as_ref() != Some(&f.package));
            MapDiff { map, ..d }
        })
        .filter(|d| d.count() + d.skipped.len() > 0)
        .collect();
    out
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

impl App {
    /// What [`Self::package_against_disc`] of `pkg` reads now.
    pub fn against_disc_key(&self, pkg: &str) -> DiscKey {
        DiscKey {
            root: self.data_root(),
            package: pkg.to_owned(),
            rev: self.package_sets.rev(),
            index: self.index_now().map(|i| std::sync::Arc::as_ptr(&i) as usize),
            map: self.loaded_map().map(str::to_owned),
        }
    }

    /// Package `pkg` against the disc (module docs).
    pub fn package_against_disc(&mut self, pkg: &str) -> Result<DiscView, String> {
        let list = self.patches_read(pkg)?;
        let items = super::package_journal::dir_of(&self.data_root(), pkg)?
            .and_then(|dir| super::changes::read_dir(&dir).1)
            .map_or_else(Vec::new, |m| m.items);
        let (world, tree) = self.patch_world(&list);
        let mut guard = self.guard_for(tree);
        Ok(against_disc(&list, &items, &world, tree, &mut *guard))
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
    }
}
