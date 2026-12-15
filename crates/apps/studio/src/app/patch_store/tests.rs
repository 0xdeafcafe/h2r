//! The patch store over an invented tree: `lockout` and `midship`
//! (multiplayer) hold the tag as one variant, `05a` and `05b` (campaign) as
//! another, `01a` (campaign) lacks it. The tag is a real `jpt!` file, so the
//! guard reads each variant's value from disc.
use std::path::Path;

use ::tags::defs::{Defs, Val, default_record, encode};
use ::tags::repo::store::Manifest;
use ::tags::repo::{Region, TagKey, TagRepo, format};
use ::workspace::SetLine;
use ::workspace::patches::Patch;
use content::package::{Kind, MapScope, Maps};
use map::FourCC;
use serde_json::json;

use super::*;
use crate::app::graph::tests::Temp;
use crate::app::package_doc;

pub(crate) const TAG: &str = "jpt!:invented\\dmg\\a";
pub(crate) const FIELD: &str = "damage_lower_bound";

fn key() -> TagKey {
    TagKey::new(FourCC(*b"jpt!"), "invented\\dmg\\a")
}

/// The tag file with `damage_lower_bound` set to `value`.
fn write_tag(repo: &TagRepo, variant: Option<&str>, value: f32) {
    let def = Defs::builtin().group(FourCC(*b"jpt!")).expect("jpt! is defined");
    let mut rec = default_record(def);
    rec.set(FIELD, Val::Float(value)).unwrap();
    let tag = encode(def, key(), &rec, Region::Metadata).unwrap();
    let p = repo.path_of(&key(), variant);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, format::encode(&tag)).unwrap();
}

pub(crate) fn tree(root: &Path) {
    let mut repo = TagRepo::create(root).unwrap();
    write_tag(&repo, None, 8.0);
    write_tag(&repo, Some("b"), 6.0);
    let main: Vec<(TagKey, Option<String>)> = vec![(key(), None)];
    let other: Vec<(TagKey, Option<String>)> = vec![(key(), Some("b".to_owned()))];
    for (map, cache_type, tags) in [
        ("lockout", 1u32, main.clone()),
        ("midship", 1, main),
        ("05a", 0, other.clone()),
        ("05b", 0, other),
        ("01a", 0, Vec::new()),
    ] {
        repo.put_manifest(
            &Manifest {
                map: map.to_owned(),
                name: map.to_owned(),
                cache_type,
                tags,
                ..Default::default()
            },
            b"header",
        )
        .unwrap();
    }
}

pub(crate) fn names(v: &[&str]) -> Maps {
    Maps::Names(v.iter().map(|s| (*s).to_owned()).collect())
}

/// `damage_lower_bound` 8.0 to 10.0, guarded by what it holds now.
pub(crate) fn guarded(id: &str, maps: Maps) -> Patch {
    let mut line = SetLine::from_json(FIELD, &json!(10.0)).unwrap();
    line.from = Some(SetLine::from_json("from", &json!(8.0)).unwrap().value);
    Patch::set(id, TAG, maps, line)
}

fn app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    package_doc::new(&app.data_root(), "br", "BR").unwrap();
    app
}

fn items(app: &App) -> Vec<content::package::Item> {
    ::workspace::Loaded::from_dir(&app.data_root().join("packages/br"))
        .unwrap()
        .package
        .manifest
        .items
}

#[test]
fn the_guard_is_read_from_each_variant_and_skips_the_maps_that_hold_another_value() {
    let t = Temp::new("patch-guard");
    let mut app = app(&t);
    let (list, receipt) = app
        .patches_edit("br", |l| {
            l.push(guarded("p-0001", Maps::default()));
            Ok(())
        })
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(receipt.maps["lockout"].applies, ["p-0001"]);
    assert_eq!(receipt.maps["midship"].applies, ["p-0001"]);
    for m in ["05a", "05b"] {
        assert_eq!(receipt.maps[m].skips.len(), 1, "{m}");
        assert!(receipt.maps[m].skips[0].why.starts_with("was 6"), "{:?}", receipt.maps[m]);
    }
    // `all` is every map that has the tag: 01a is not counted.
    assert!(!receipt.maps.contains_key("01a"));

    let rows = app.patch_resolutions(&list).unwrap();
    let r = &rows[0].1;
    assert_eq!(r.variants, 2);
    assert_eq!(r.summary(), "2 of 4, 2 variants, skipped 05a, 05b: was 6");

    // The item the build reads names only the maps that apply.
    let it = items(&app);
    assert_eq!(it.len(), 1);
    assert_eq!(it[0].kind, Kind::Edits);
    assert_eq!(it[0].source.as_deref(), Some("patches/p-0001.yaml"));
    assert_eq!(it[0].maps, names(&["lockout", "midship"]));
    let dir = app.data_root().join("packages/br");
    assert!(dir.join("patches.yaml").is_file());
    assert!(std::fs::read_to_string(dir.join("patches/p-0001.yaml")).unwrap().contains(FIELD));
}

#[test]
fn a_class_scope_counts_the_maps_that_lack_the_tag() {
    let t = Temp::new("patch-class");
    let mut app = app(&t);
    let (list, _) = app
        .patches_edit("br", |l| {
            l.push(guarded("p-0001", Maps::Scope(MapScope::Campaign)));
            Ok(())
        })
        .unwrap();
    let rows = app.patch_resolutions(&list).unwrap();
    assert_eq!(rows[0].1.lacking(), ["01a"]);
    assert!(rows[0].1.applying().is_empty());
    // Nothing applies, so the package holds no item for it.
    assert!(items(&app).is_empty());
}

#[test]
fn rescope_rewrites_maps_and_revert_takes_the_patch_and_its_item_out() {
    let t = Temp::new("patch-rescope");
    let mut app = app(&t);
    app.patches_edit("br", |l| {
        l.push(guarded("p-0001", Maps::Scope(MapScope::Multiplayer)));
        Ok(())
    })
    .unwrap();
    assert_eq!(items(&app)[0].maps, names(&["lockout", "midship"]));

    let (list, receipt) = app
        .patches_edit("br", |l| ::workspace::patches::rescope(l, "p-0001", names(&["lockout"])))
        .unwrap();
    // The value is the one that was written; only the maps moved.
    assert_eq!(list[0].set[0].value.as_f64(), Some(10.0));
    assert_eq!(items(&app)[0].maps, names(&["lockout"]));
    assert!(!receipt.maps.contains_key("midship"));

    let (list, receipt) = app
        .patches_edit("br", |l| ::workspace::patches::revert(l, "p-0001").map(|_| ()))
        .unwrap();
    assert!(list.is_empty());
    assert!(receipt.maps.is_empty());
    assert!(items(&app).is_empty());
    let dir = app.data_root().join("packages/br");
    assert!(!dir.join("patches.yaml").exists());
    assert!(!dir.join("patches/p-0001.yaml").exists());
    assert!(app
        .patches_edit("br", |l| ::workspace::patches::revert(l, "p-0001").map(|_| ()))
        .is_err());
}

#[test]
fn a_toggle_keeps_the_patch_and_drops_its_item() {
    let t = Temp::new("patch-toggle");
    let mut app = app(&t);
    app.patches_edit("br", |l| {
        l.push(guarded("p-0001", Maps::default()));
        Ok(())
    })
    .unwrap();
    let (list, receipt) = app
        .patches_edit("br", |l| ::workspace::patches::toggle(l, "p-0001", false))
        .unwrap();
    assert!(!list[0].on);
    assert_eq!(receipt.off, ["p-0001"]);
    assert!(items(&app).is_empty());
    app.patches_edit("br", |l| ::workspace::patches::toggle(l, "p-0001", true)).unwrap();
    assert_eq!(items(&app).len(), 1);
    assert_eq!(app.patch_receipt("br").unwrap().maps["lockout"].applies, ["p-0001"]);
}

#[test]
fn the_scratch_package_is_made_on_the_first_write_and_a_chosen_target_replaces_it() {
    let t = Temp::new("patch-scratch");
    let mut app = app(&t);
    assert_eq!(app.patch_package(None), "scratch");
    assert_eq!(app.patches_read("scratch").unwrap().len(), 0);
    app.patches_edit("scratch", |l| {
        l.push(guarded("p-0001", names(&["lockout"])));
        Ok(())
    })
    .unwrap();
    assert!(app.data_root().join("packages/scratch/package.toml").is_file());
    assert_eq!(app.patches_read("scratch").unwrap().len(), 1);
    package_doc::edit_target(&app.data_root(), Some("br"), false).unwrap();
    assert_eq!(app.patch_package(None), "br");
    assert_eq!(app.patch_package(Some("scratch")), "scratch");
}

#[test]
fn the_default_maps_follow_the_benchs_scope() {
    let t = Temp::new("patch-default");
    let mut app = app(&t);
    // No level, no bench: every map that has it.
    assert_eq!(app.default_maps(TAG), Maps::Scope(MapScope::All));
    app.show_level_for_test("lockout");
    assert_eq!(app.default_maps(TAG), names(&["lockout"]));
    // A bench reached from the repository is every map, whatever level is open.
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&key()),
        lens: "primary".into(),
        selection: None,
        scope: crate::app::frame::Scope::Everywhere,
    });
    assert_eq!(app.default_maps(TAG), Maps::Scope(MapScope::All));
}

#[test]
fn the_strip_and_the_chip_say_what_is_edited_and_where() {
    let t = Temp::new("patch-strip");
    let mut app = app(&t);
    app.patches_edit("br", |l| {
        l.push(guarded("p-0001", Maps::Scope(MapScope::Multiplayer)));
        Ok(())
    })
    .unwrap();
    let edited = app.edited_for(TAG, "br");
    assert_eq!(edited.patches.len(), 1);
    assert_eq!(edited.patches[0].summary, "2 of 2");
    assert_eq!(edited.patches[0].effect, "live");
    assert_eq!(edited.changed_by("br"), ["br (multiplayer)"]);
    let ix = app.index().unwrap();
    let a = crate::app::graph::Address::tag(&key());
    let strip = crate::app::frame::edit_strip_with(
        &a,
        Some(&*ix),
        &crate::app::frame::Scope::Everywhere,
        Some("br"),
        &edited,
    )
    .unwrap();
    assert!(
        strip["text"]
            .as_str()
            .unwrap()
            .starts_with("Edited in br \u{b7} multiplayer \u{b7} 2 of 2"),
        "{strip}"
    );
    assert_eq!((strip["live"].clone(), strip["reload"].clone()), (json!(1), json!(0)));
    let chip = crate::app::frame::chip_with(&a, Some(&*ix), edited.changed_by("br"));
    assert!(chip["text"].as_str().unwrap().ends_with("changed by: br (multiplayer)"), "{chip}");
    // Another tag has nothing.
    assert!(app.edited_for("jpt!:other", "br").patches.is_empty());
}

#[test]
fn scratch_is_named_local_scratch_and_other_packages_by_their_id() {
    assert_eq!(super::package_label(super::SCRATCH), "Local scratch");
    assert_eq!(super::package_label("mine"), "mine");
}

/// A Pending edits row reads as words: the tag's name, the field's label
/// path and the change, the old value first when the patch names it; the
/// id stays out of the row.
#[test]
fn a_patch_row_names_the_tag_the_field_and_the_change() {
    let p: Patch = serde_yaml_ng::from_str(
        "id: p-0001\ntag: 'weap:objects\\weapons\\rifle\\battle_rifle'\nmaps: [spillway]\nset:\n  - {path: \"barrels[0].rounds_per_second.upper\", from: 8.0, value: 10.0}\n  - {path: \"magazines[0].rounds\", value: 36}\n",
    )
    .unwrap();
    assert_eq!(super::tag_words(&p.tag), (Some(FourCC(*b"weap")), "battle_rifle".to_owned()));
    assert_eq!(super::what_words(&p), "Barrels 0 \u{203a} Rounds per second \u{203a} Upper: 8.0 \u{2192} 10.0 and 1 more");
    assert_eq!(super::reach_words(&p.maps), "spillway only");
    assert_eq!(super::reach_words(&Maps::Scope(MapScope::Multiplayer)), "multiplayer maps");
    // A tag with no readable name is named by its type.
    assert_eq!(super::tag_words("736b7920:#12").1, "Sky");
}

#[test]
fn a_float_reads_at_f32_precision() {
    let v: serde_yaml_ng::Value = serde_yaml_ng::from_str("0.25999999046325684").unwrap();
    assert_eq!(super::value_words(&v), "0.26");
    let v: serde_yaml_ng::Value = serde_yaml_ng::from_str("8.0").unwrap();
    assert_eq!(super::value_words(&v), "8.0");
}

#[cfg(feature = "native")]
#[test]
fn a_value_change_arrow_has_a_glyph() {
    assert!(crate::theme::missing_glyphs("8.0 \u{2192} 10.0").is_empty());
}
