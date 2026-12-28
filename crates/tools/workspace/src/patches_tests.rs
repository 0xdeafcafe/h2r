//! Scoped patches: the file, scope resolution, the counts the picker shows,
//! the lowering, the receipt, rescope, revert and the window's journal.
use std::collections::BTreeMap;

use content::package::{Kind, MapScope, Maps};
use map::FourCC;
use tags::repo::TagKey;

use crate::edit::{SetLine, TagEdit};
use crate::patches::{
    self, DIR, MapInfo, Outcome, Patch, World, derived_source, is_derived, journal,
    lower, next_id, parse, resolve, rescope, revert, text, toggle,
};

const BR: &str = "weap:objects\\weapons\\rifle\\battle_rifle\\battle_rifle";

fn key() -> TagKey {
    TagKey::new(
        FourCC(*b"weap"),
        "objects\\weapons\\rifle\\battle_rifle\\battle_rifle",
    )
}

/// `lockout` and `midship` (multiplayer, the tag as variant A), `05a` and
/// `05b` (campaign, variant B), `01a` (campaign, no tag), `zanzibar`
/// (multiplayer, no tag).
fn world() -> World {
    let mut maps = BTreeMap::new();
    let mut add = |name: &str, class: MapScope, variant: Option<Option<&str>>| {
        let mut tags = BTreeMap::new();
        if let Some(v) = variant {
            tags.insert(key(), v.map(str::to_owned));
        }
        maps.insert(name.to_owned(), MapInfo { class, tags });
    };
    add("lockout", MapScope::Multiplayer, Some(None));
    add("midship", MapScope::Multiplayer, Some(None));
    add("05a", MapScope::Campaign, Some(Some("b")));
    add("05b", MapScope::Campaign, Some(Some("b")));
    add("01a", MapScope::Campaign, None);
    add("zanzibar", MapScope::Multiplayer, None);
    World { maps, ..World::default() }
}

fn line(from: Option<f64>, value: f64) -> SetLine {
    SetLine {
        path: "barrels[0].rounds_per_second.upper".into(),
        from: from.map(Into::into),
        value: value.into(),
    }
}

fn patch(id: &str, maps: Maps) -> Patch {
    Patch::set(id, BR, maps, line(Some(8.0), 10.0))
}

/// Variant A holds 8.0; variant B holds 6.0.
fn guard(
    _: &TagKey,
    variant: Option<&str>,
    l: &SetLine,
) -> Result<Option<String>, String> {
    let held = if variant == Some("b") { 6.0 } else { 8.0 };
    match l.from.as_ref().and_then(|f| f.as_f64()) {
        Some(f) if f == held => Ok(None),
        Some(_) => Ok(Some(format!("{held:.1}"))),
        None => Ok(None),
    }
}

fn names(v: &[&str]) -> Maps {
    Maps::Names(v.iter().map(|s| (*s).to_owned()).collect())
}

#[test]
fn explicitly_scoped_patches_resolve_against_the_forks_retail_base() {
    let mut world = world();
    world.forks.insert("orphaned".into(), "lockout".into());
    let p = patch("p-0001", names(&["Orphaned"]));
    let (built, receipt) = lower(&[p], &world, &mut guard).unwrap();
    assert_eq!(built.items[0].maps, names(&["orphaned"]));
    assert_eq!(receipt.maps.keys().collect::<Vec<_>>(), ["orphaned"]);
    assert!(!world.in_scope(&Maps::default()).contains(&"orphaned".into()));
}

#[test]
fn a_patch_file_reads_back_to_the_same_patches() {
    let mut a = patch("p-0001", Maps::Scope(MapScope::Multiplayer));
    a.label = Some("BR fires faster".into());
    let mut b = patch("p-0002", names(&["lockout", "midship"]));
    b.on = false;
    let t = text(&[a, b]).unwrap();
    assert!(t.contains("maps: multiplayer"), "{t}");
    let back = parse(&t).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(back[0].label.as_deref(), Some("BR fires faster"));
    assert_eq!(back[1].maps, names(&["lockout", "midship"]));
    assert!(!back[1].on && back[0].on);
    assert_eq!(parse("").unwrap().len(), 0);
    assert_eq!(text(&[]).unwrap(), "");
}

#[test]
fn a_patch_is_one_op_with_a_tag_and_a_plain_id() {
    let mut p = patch("p-0001", Maps::default());
    p.block.push(crate::edit::BlockLine {
        path: "parts".into(),
        op: crate::edit::Op::Remove,
        like: None,
        index: Some(0),
        to: None,
    });
    assert!(p.op().unwrap_err().contains("one patch is one op"));
    let none = Patch {
        set: Vec::new(),
        ..patch("p-0001", Maps::default())
    };
    assert!(none.op().unwrap_err().contains("holds no op"));
    let bad_id = patch("P 1", Maps::default());
    assert!(bad_id.check().unwrap_err().contains("not letters"));
    let raw_on_weapon = Patch {
        set: Vec::new(),
        raw: Some(patches::RawOp {
            image: None,
            source: "sources/a.png".into(),
            inputs: Vec::new(),
            was: None,
        }),
        ..patch("p-0003", Maps::default())
    };
    assert!(raw_on_weapon.check().unwrap_err().contains("not a bitm"));
    let twice = format!("{}{}", text(&[patch("p-0001", Maps::default())]).unwrap(), text(&[patch("p-0001", Maps::default())]).unwrap());
    assert!(parse(&twice).unwrap_err().contains("used twice"));
    assert_eq!(next_id(&[patch("p-0007", Maps::default()), patch("x", Maps::default())]), "p-0008");
    assert_eq!(next_id(&[]), "p-0001");
}

#[test]
fn every_map_that_has_it_does_not_count_the_maps_without() {
    let w = world();
    let r = resolve(&patch("p-0001", Maps::default()), &w, &mut guard).unwrap();
    // 05a and 05b hold 6.0: skipped. lockout and midship apply. 01a and
    // zanzibar do not hold the tag and are not counted under `all`.
    assert_eq!(r.applying(), ["lockout", "midship"]);
    assert_eq!(
        r.skipped().iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(),
        ["05a", "05b"]
    );
    assert!(r.lacking().is_empty());
    assert_eq!(r.total(), 4);
    assert_eq!(r.variants, 2);
    assert_eq!(r.summary(), "2 of 4, 2 variants, skipped 05a, 05b: was 6.0");
}

#[test]
fn a_class_counts_the_maps_that_lack_the_tag() {
    let w = world();
    let r = resolve(&patch("p-0001", Maps::Scope(MapScope::Multiplayer)), &w, &mut guard).unwrap();
    assert_eq!(r.applying(), ["lockout", "midship"]);
    assert_eq!(r.lacking(), ["zanzibar"]);
    assert_eq!(r.summary(), "2 of 2, not in 1 map");
    assert_eq!(r.variants, 1);
    let c = resolve(&patch("p-0001", Maps::Scope(MapScope::Campaign)), &w, &mut guard).unwrap();
    assert!(c.applying().is_empty());
    assert_eq!(c.lacking(), ["01a"]);
    assert_eq!(c.summary(), "0 of 2, skipped 05a, 05b: was 6.0, not in 1 map");
}

#[test]
fn a_list_names_its_maps_whatever_their_case_and_counts_the_absent() {
    let w = world();
    let r = resolve(&patch("p-0001", names(&["LOCKOUT", "midship", "nowhere", "lockout"])), &w, &mut guard).unwrap();
    assert_eq!(r.applying(), ["lockout", "midship"]);
    assert_eq!(r.lacking(), ["nowhere"]);
    assert_eq!(r.summary(), "2 of 2, not in 1 map");
}

#[test]
fn a_guard_that_fails_skips_the_map_and_never_changes_it() {
    let w = world();
    let mut reads = 0;
    let mut counted = |k: &TagKey, v: Option<&str>, l: &SetLine| {
        reads += 1;
        guard(k, v, l)
    };
    let r = resolve(&patch("p-0001", names(&["lockout", "05a", "05b"])), &w, &mut counted).unwrap();
    assert_eq!(r.maps["05a"], Outcome::Skipped("was 6.0".into()));
    assert_eq!(r.maps["lockout"], Outcome::Applies);
    // The guard is read once per variant, not once per map.
    assert_eq!(reads, 2);
    // A line with no `from` has nothing to hold.
    let free = Patch::set("p-0002", BR, names(&["05a"]), line(None, 10.0));
    let r = resolve(&free, &w, &mut guard).unwrap();
    assert_eq!(r.applying(), ["05a"]);
    // A guard that cannot read says why.
    let mut broken = |_: &TagKey, _: Option<&str>, _: &SetLine| Err("no such field".to_owned());
    let r = resolve(&patch("p-0001", names(&["lockout"])), &w, &mut broken).unwrap();
    assert_eq!(r.maps["lockout"], Outcome::Skipped("no such field".into()));
}

#[test]
fn a_take_applies_where_the_tag_is_lacking_and_lowers_to_a_take_file() {
    let p = Patch::take("p-0001", BR, "lockout", None, names(&["zanzibar", "midship", "01a"])).unwrap();
    assert_eq!(p.effect(), "reload");
    let r = resolve(&p, &world(), &mut guard).unwrap();
    assert_eq!(r.maps["zanzibar"], Outcome::Applies);
    assert_eq!(r.maps["01a"], Outcome::Applies);
    assert_eq!(r.maps["midship"], Outcome::Skipped("the map holds it already".into()));
    let (lowered, receipt) = lower(&[p], &world(), &mut guard).unwrap();
    assert_eq!(lowered.items.len(), 1);
    let item = &lowered.items[0];
    assert_eq!(item.kind, Kind::Tag);
    assert_eq!(item.source.as_deref(), Some("patches/p-0001.weap.yaml"));
    assert_eq!(item.maps, names(&["01a", "zanzibar"]));
    assert_eq!(
        String::from_utf8(lowered.files["patches/p-0001.weap.yaml"].clone()).unwrap(),
        "take: 'lockout'\n"
    );
    assert_eq!(receipt.maps["midship"].skips[0].why, "the map holds it already");
}

#[test]
fn a_taken_vehicles_physics_are_in_its_file() {
    let take = |tag: &str, drive: &str| {
        let mut p = Patch::take("p-0001", tag, "halo1_bloodgulch", None, names(&["zanzibar"])).unwrap();
        p.take.as_mut().unwrap().drive = Some(drive.into());
        p
    };
    let jeep = take("vehi:halo1\\jeep", "vehi:v\\warthog");
    jeep.check().unwrap();
    let again = parse(&patches::text(std::slice::from_ref(&jeep)).unwrap()).unwrap();
    assert_eq!(again[0].take, jeep.take);
    assert!(take(BR, "vehi:v\\warthog").check().unwrap_err().contains("physics"), "a weapon has none");
    assert!(take("vehi:halo1\\jeep", BR).check().unwrap_err().contains("physics"));

    let read = |text: &str| crate::tagitem::taken(text.as_bytes());
    let taken = read("take: 'halo1_bloodgulch'\ndrive: 'vehi:v\\warthog'\n").unwrap().unwrap();
    assert_eq!(taken.drive.unwrap().path, "v\\warthog");
    assert!(read("take: 'halo1_bloodgulch'\ndrive: 'weap:v\\gun'\n").unwrap().is_err());
    assert!(read("like: 'vehi:v\\warthog'\n").is_none());
}

#[test]
fn a_take_from_a_map_without_the_tag_as_main_content_is_skipped_with_why() {
    let from = |m: &str| Patch::take("p-0001", BR, m, None, names(&["zanzibar"])).unwrap();
    let why = |m: &str| match resolve(&from(m), &world(), &mut guard).unwrap().maps["zanzibar"].clone() {
        Outcome::Skipped(w) => w,
        o => panic!("{o:?}"),
    };
    assert_eq!(why("nowhere"), "no map nowhere");
    assert_eq!(why("01a"), "01a does not hold it");
    assert_eq!(why("05a"), "05a holds a variant of it (b): only main content is taken");
    assert!(Patch::take("p-0001", BR, " ", None, Maps::default()).is_err());
}

#[test]
fn a_new_from_lowers_to_a_like_file_and_a_tag_item() {
    let p = Patch::new_from("p-0002", BR, "mods/br_copy", names(&["lockout"])).unwrap();
    assert_eq!(p.tag, "weap:mods\\br_copy");
    assert_eq!(p.op().unwrap(), patches::OpKind::New);
    let text = patches::text(std::slice::from_ref(&p)).unwrap();
    let again = parse(&text).unwrap();
    assert_eq!(again[0].new, p.new);
    let (lowered, _) = lower(&[p], &world(), &mut guard).unwrap();
    assert_eq!(lowered.items[0].kind, Kind::Tag);
    assert_eq!(lowered.items[0].tag.as_deref(), Some("mods\\br_copy"));
    assert_eq!(
        String::from_utf8(lowered.files["patches/p-0002.weap.yaml"].clone()).unwrap(),
        format!("like: '{BR}'\n")
    );
    assert!(Patch::new_from("p-0003", BR, "objects\\weapons\\rifle\\battle_rifle\\battle_rifle", Maps::default()).is_err());
    assert!(Patch::new_from("p-0003", "weap:x", "  ", Maps::default()).is_err());
}

/// A tag a list makes is changed by the patches after it, on the maps that
/// get it and on no other, whatever the disc holds there.
#[test]
fn a_new_tag_takes_the_patches_after_it() {
    let new = Patch::new_from("p-0001", BR, "mods/br_copy", names(&["lockout"])).unwrap();
    let mut set = patch("p-0002", names(&["lockout", "midship"]));
    set.tag = new.tag.clone();
    let mut all = patch("p-0003", Maps::default());
    all.tag = new.tag.clone();
    let (lowered, receipt) = lower(&[new.clone(), set.clone(), all], &world(), &mut guard).unwrap();
    assert_eq!(receipt.maps["lockout"].applies, ["p-0001", "p-0002", "p-0003"]);
    assert_eq!(receipt.maps["midship"].lacks, ["p-0002"]);
    let kinds: Vec<Kind> = lowered.items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [Kind::Tag, Kind::Edits, Kind::Edits]);
    assert!(lowered.items.iter().all(|i| i.maps == names(&["lockout"])));
    // Before the patch that makes it, or with that off, there is no such tag.
    let (_, receipt) = lower(&[set.clone(), new.clone()], &world(), &mut guard).unwrap();
    assert_eq!(receipt.maps["lockout"].lacks, ["p-0002"]);
    let off = Patch { on: false, ..new };
    let (_, receipt) = lower(&[off, set], &world(), &mut guard).unwrap();
    assert_eq!(receipt.maps["lockout"].lacks, ["p-0002"]);
}

#[test]
fn a_set_lowers_to_an_edits_item_for_the_maps_that_apply() {
    let w = world();
    let (lowered, receipt) = lower(
        &[patch("p-0001", Maps::Scope(MapScope::Multiplayer))],
        &w,
        &mut guard,
    )
    .unwrap();
    assert_eq!(lowered.items.len(), 1);
    let item = &lowered.items[0];
    assert_eq!(item.kind, Kind::Edits);
    assert_eq!(item.source.as_deref(), Some(derived_source("p-0001").as_str()));
    assert!(is_derived(item));
    assert_eq!(item.tag.as_deref(), Some(BR));
    assert_eq!(item.maps, names(&["lockout", "midship"]));
    let file = String::from_utf8(lowered.files[&derived_source("p-0001")].clone()).unwrap();
    let entries = crate::edit::parse_edits(&file).unwrap();
    assert_eq!(entries[0].0.tag, BR);
    assert_eq!(entries[0].0.set[0].value.as_f64(), Some(10.0));
    assert_eq!(entries[0].0.set[0].from.as_ref().and_then(|v| v.as_f64()), Some(8.0));
    assert_eq!(receipt.maps["lockout"].applies, ["p-0001"]);
    assert_eq!(receipt.maps["zanzibar"].lacks, ["p-0001"]);
    assert!(!DIR.is_empty());
}

#[test]
fn a_raw_scoped_to_some_maps_lowers_to_an_item_for_those_maps_only() {
    // A resource several maps share: each map is built from its own file,
    // so the item names the chosen maps and the others keep the shared one.
    let mut w = world();
    let bitmap = TagKey::new(FourCC(*b"bitm"), "objects\\gear\\crate_diffuse");
    for m in ["lockout", "midship", "05a"] {
        w.maps
            .get_mut(m)
            .unwrap()
            .tags
            .insert(bitmap.clone(), None);
    }
    let raw = Patch {
        id: "p-0002".into(),
        label: None,
        tag: "bitm:objects\\gear\\crate_diffuse".into(),
        maps: names(&["lockout"]),
        on: true,
        block: Vec::new(),
        set: Vec::new(),
        raw: Some(patches::RawOp {
            image: Some(0),
            source: "sources/crate_diffuse.png".into(),
            inputs: vec!["sources/crate_diffuse.copy2.png".into()],
            was: Some("9b".repeat(32)),
        }),
        new: None,
        take: None,
    };
    let (lowered, receipt) = lower(&[raw], &w, &mut guard).unwrap();
    let item = &lowered.items[0];
    assert_eq!(item.kind, Kind::Bitmap);
    assert_eq!(item.maps, names(&["lockout"]));
    assert_eq!(item.tag.as_deref(), Some("objects\\gear\\crate_diffuse"));
    assert_eq!(item.was.as_deref(), Some("9b".repeat(32).as_str()));
    assert!(item.replaces.is_none(), "one image of it changes, the rest stay");
    assert_eq!(item.source.as_deref(), Some("sources/crate_diffuse.png"));
    assert_eq!((item.like, item.inputs.len()), (Some(0), 1));
    assert!(crate::added_tag(item).is_none(), "it is the map's bitmap, painted");
    assert_eq!(crate::painted_tag(item), Some(bitmap));
    assert!(!is_derived(item), "a raw's source is the author's file");
    assert!(lowered.files.is_empty());
    assert!(receipt.maps.contains_key("lockout"));
    assert!(!receipt.maps.contains_key("midship"));
}

#[test]
fn a_patch_that_is_off_lowers_to_nothing_and_is_listed() {
    let mut p = patch("p-0001", Maps::default());
    p.on = false;
    let (lowered, receipt) = lower(&[p], &world(), &mut guard).unwrap();
    assert!(lowered.items.is_empty() && lowered.files.is_empty());
    assert_eq!(receipt.off, ["p-0001"]);
    assert!(receipt.maps.is_empty());
}

#[test]
fn a_receipt_lists_applies_and_skips_per_map() {
    let w = world();
    let list = vec![
        patch("p-0001", Maps::default()),
        Patch::set("p-0002", BR, names(&["05a", "lockout"]), line(None, 11.0)),
    ];
    let (lowered, receipt) = lower(&list, &w, &mut guard).unwrap();
    assert_eq!(lowered.items.len(), 2);
    assert_eq!(receipt.maps["lockout"].applies, ["p-0001", "p-0002"]);
    assert_eq!(receipt.maps["05a"].applies, ["p-0002"]);
    assert_eq!(receipt.maps["05a"].skips.len(), 1);
    assert_eq!(receipt.maps["05a"].skips[0].patch, "p-0001");
    assert_eq!(receipt.maps["05a"].skips[0].why, "was 6.0");
    let json = serde_json::to_value(&receipt).unwrap();
    assert_eq!(json["maps"]["05b"]["skips"][0]["patch"], "p-0001");
}

#[test]
fn rescope_rewrites_maps_and_the_edit_is_not_redone() {
    let w = world();
    let mut list = vec![patch("p-0001", Maps::Scope(MapScope::Multiplayer))];
    let value_before = list[0].set[0].value.clone();
    rescope(&mut list, "p-0001", names(&["lockout"])).unwrap();
    assert_eq!(list[0].maps, names(&["lockout"]));
    assert_eq!(list[0].set[0].value, value_before);
    let (lowered, receipt) = lower(&list, &w, &mut guard).unwrap();
    assert_eq!(lowered.items[0].maps, names(&["lockout"]));
    // midship returned to what the layers give: nothing applies there.
    assert!(!receipt.maps.contains_key("midship"));
    assert!(rescope(&mut list, "p-0001", names(&[])).is_err());
    assert!(rescope(&mut list, "p-9", Maps::default()).unwrap_err().contains("no patch"));
}

#[test]
fn revert_takes_a_patch_out_and_the_maps_go_back() {
    let w = world();
    let mut list = vec![patch("p-0001", Maps::default()), patch("p-0002", names(&["lockout"]))];
    let gone = revert(&mut list, "p-0001").unwrap();
    assert_eq!(gone.id, "p-0001");
    let (lowered, _) = lower(&list, &w, &mut guard).unwrap();
    assert_eq!(lowered.items.len(), 1);
    assert!(revert(&mut list, "p-0001").is_err());
    toggle(&mut list, "p-0002", false).unwrap();
    let (lowered, receipt) = lower(&list, &w, &mut guard).unwrap();
    assert!(lowered.items.is_empty());
    assert_eq!(receipt.off, ["p-0002"]);
}

fn entry(tag: &str, sets: &[(&str, f64, Option<f64>)]) -> TagEdit {
    TagEdit {
        tag: tag.into(),
        was: None,
        block: Vec::new(),
        set: sets
            .iter()
            .map(|(p, v, f)| SetLine {
                path: (*p).into(),
                from: f.map(Into::into),
                value: (*v).into(),
            })
            .collect(),
    }
}

#[test]
fn the_journal_makes_updates_and_takes_out_the_windows_lines() {
    let touched = |tag: &str, _: &str| tag == BR;
    let reaches = |_: &Maps| true;
    let maps_for = |_: &str| names(&["lockout"]);
    let mut list: Vec<Patch> = Vec::new();

    // A first edit makes a patch scoped as the strip says.
    let now = vec![entry(BR, &[("speed", 4.0, Some(2.0))])];
    assert!(journal(&mut list, &touched, &now, &reaches, &maps_for));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "p-0001");
    assert_eq!(list[0].maps, names(&["lockout"]));
    assert_eq!(list[0].set[0].from.as_ref().and_then(|v| v.as_f64()), Some(2.0));

    // The same edit again changes nothing.
    assert!(!journal(&mut list, &touched, &now, &reaches, &maps_for));

    // A new value updates the patch; its maps (rescoped) stay.
    rescope(&mut list, "p-0001", Maps::Scope(MapScope::Multiplayer)).unwrap();
    let now = vec![entry(BR, &[("speed", 6.0, Some(2.0))])];
    assert!(journal(&mut list, &touched, &now, &reaches, &maps_for));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].set[0].value.as_f64(), Some(6.0));
    assert_eq!(list[0].maps, Maps::Scope(MapScope::Multiplayer));

    // A second field is a second patch.
    let now = vec![entry(BR, &[("speed", 6.0, Some(2.0)), ("rounds", 48.0, Some(36.0))])];
    assert!(journal(&mut list, &touched, &now, &reaches, &maps_for));
    assert_eq!(list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p-0001", "p-0002"]);

    // An undo to the file's bytes takes its patch out; another tag's stays.
    let other = Patch::set("p-0009", "weap:other", names(&["lockout"]), line(None, 1.0));
    list.push(other);
    let now = vec![entry(BR, &[("rounds", 48.0, Some(36.0))])];
    assert!(journal(&mut list, &touched, &now, &reaches, &maps_for));
    let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["p-0002", "p-0009"]);
    assert!(journal(&mut list, &touched, &[], &reaches, &maps_for));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "p-0009");
}

#[test]
fn the_journal_keeps_a_line_on_a_changed_tag_that_it_did_not_write() {
    // Another package's (or session's) line on the tag the window changes:
    // the window owns only `speed`, so `rounds` stays, and an undo of speed
    // takes only speed's patch out.
    let rounds = SetLine::from_json("rounds", &serde_json::json!(48.0)).unwrap();
    let mut list = vec![Patch::set("p-0001", BR, names(&["lockout"]), rounds)];
    let owns = |tag: &str, path: &str| tag == BR && path == "speed";
    let reaches = |_: &Maps| true;
    let maps_for = |_: &str| names(&["lockout"]);
    let now = vec![entry(BR, &[("speed", 4.0, Some(2.0))])];
    assert!(journal(&mut list, &owns, &now, &reaches, &maps_for));
    let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["p-0001", "p-0002"]);
    assert_eq!(list[0].set[0].path, "rounds");
    assert!(journal(&mut list, &owns, &[], &reaches, &maps_for));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].set[0].path, "rounds");
    assert_eq!(list[0].set[0].value.as_f64(), Some(48.0));
}

#[test]
fn the_journal_leaves_patches_that_do_not_reach_the_open_map() {
    let touched = |tag: &str, _: &str| tag == BR;
    let mut list = vec![Patch::set("p-0001", BR, names(&["midship"]), line(None, 3.0))];
    let reaches = |m: &Maps| *m != names(&["midship"]);
    let now = vec![entry(BR, &[("speed", 4.0, None)])];
    journal(&mut list, &touched, &now, &reaches, &|_| names(&["lockout"]));
    // midship's patch is untouched, and the open map's edit is its own.
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].set[0].value.as_f64(), Some(3.0));
    assert_eq!(list[1].maps, names(&["lockout"]));
}

#[test]
fn maps_come_from_the_apis_words() {
    use serde_json::json;
    assert_eq!(
        patches::maps_from_json(&json!("multiplayer")).unwrap(),
        Maps::Scope(MapScope::Multiplayer)
    );
    assert_eq!(patches::maps_from_json(&json!(["a", "b"])).unwrap(), names(&["a", "b"]));
    assert!(patches::maps_from_json(&json!([])).is_err());
    assert!(patches::maps_from_json(&json!("everywhere")).is_err());
}

#[test]
fn a_preflight_counts_the_maps_a_guard_holds_on_and_the_ones_it_skips() {
    use crate::patches::preflight;
    let w = world();
    let held = vec![
        Patch::set("p-0001", BR, names(&["lockout", "midship"]), line(Some(8.0), 10.0)),
        Patch::set("p-0002", BR, names(&["lockout"]), line(None, 11.0)),
    ];
    let p = preflight(&held, &w, &mut guard).unwrap();
    assert_eq!(p.summary, "2 patches, 2 maps, every guard holds");
    assert!(p.skipped.is_empty() && p.lacking.is_empty());

    let mixed = vec![patch("p-0001", names(&["lockout", "05a", "05b", "zanzibar"]))];
    let p = preflight(&mixed, &w, &mut guard).unwrap();
    assert_eq!(p.maps_applied, 1);
    assert_eq!(
        p.skipped,
        [
            ("05a".to_owned(), "p-0001".to_owned(), "was 6.0".to_owned()),
            ("05b".to_owned(), "p-0001".to_owned(), "was 6.0".to_owned()),
        ]
    );
    assert_eq!(p.lacking, [("zanzibar".to_owned(), "p-0001".to_owned())]);
    assert_eq!(
        p.summary,
        "1 patch, 1 map, skipped 05a, 05b: was 6.0, the tag is not in 1 map"
    );
}

#[test]
fn a_preflight_leaves_off_patches_out_of_the_counts() {
    use crate::patches::preflight;
    let mut off = patch("p-0001", Maps::default());
    off.on = false;
    let p = preflight(&[off, patch("p-0002", names(&["lockout"]))], &world(), &mut guard).unwrap();
    assert_eq!((p.patches, p.off, p.maps_applied), (1, 1, 1));
}

/// Save files a draft: a tag's list change is one new `block` patch after
/// the list's patches, a field already held over the open map updates its
/// patch, a new one is a new patch, and a field taken back to the disc's
/// value leaves the package (its patch with it when it held nothing else).
#[test]
fn save_files_block_lines_then_sets_and_takes_resets_out() {
    use crate::edit::{BlockLine, Op};
    let reaches = |_: &Maps| true;
    let maps_for = |_: &str| names(&["lockout"]);
    let mut list = vec![
        Patch::set("p-0001", BR, names(&["lockout"]), line(Some(8.0), 10.0)),
        Patch::set(
            "p-0002",
            BR,
            names(&["lockout"]),
            SetLine { path: "speed".into(), from: None, value: 2.0.into() },
        ),
    ];
    let mut now = entry(BR, &[("barrels[0].rounds_per_second.upper", 12.0, Some(8.0)), ("rounds", 48.0, None)]);
    now.block.push(BlockLine { path: "barrels".into(), op: Op::Move, like: None, index: Some(1), to: Some(0), });
    let resets = vec![(BR.to_owned(), "speed".to_owned())];
    let filed = patches::file_draft(&mut list, &[now], &resets, &reaches, &maps_for);
    let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["p-0001", "p-0003", "p-0004", "p-0005"],
        "the reset's patch went; the block patch came first, and the sets after it, since their indices are after the move"
    );
    assert_eq!(list[0].set[0].value.as_f64(), Some(10.0), "a patch before the block patch keeps its line");
    assert_eq!(list[1].block[0].op, Op::Move);
    assert_eq!(list[2].set[0].value.as_f64(), Some(12.0));
    assert_eq!(list[3].set[0].path, "rounds");
    assert_eq!(filed.blocks, [(BR.to_owned(), "p-0003".to_owned())]);
    assert_eq!(
        filed.sets,
        [
            (BR.to_owned(), "barrels[0].rounds_per_second.upper".to_owned(), "p-0004".to_owned()),
            (BR.to_owned(), "rounds".to_owned(), "p-0005".to_owned()),
        ]
    );
    assert_eq!(filed.reset, resets);
    // The file reads back whole: one op per patch.
    assert_eq!(parse(&text(&list).unwrap()).unwrap().len(), 4);
}

/// A mesh file is a model item, and a patch after it may change any tag it is
/// made of, on the maps that get it.
#[test]
fn a_mesh_brought_in_lowers_to_a_model_and_takes_the_patches_after_it() {
    let new = Patch::bring("p-0001", r"hlmt:mine\crate", "models/crate.glb", names(&["lockout"])).unwrap();
    let on = |id: &str, tag: &str| {
        let mut p = patch(id, names(&["lockout", "midship"]));
        p.tag = tag.to_owned();
        p
    };
    let list = [new.clone(), on("p-0002", r"mode:mine\crate"), on("p-0003", r"shad:mine\crate\wood"), on("p-0004", r"shad:mine\crates\wood")];
    let (lowered, receipt) = lower(&list, &world(), &mut guard).unwrap();
    assert_eq!(receipt.maps["lockout"].applies, ["p-0001", "p-0002", "p-0003"]);
    assert_eq!(receipt.maps["lockout"].lacks, ["p-0004"]);
    assert_eq!(receipt.maps["midship"].applies, Vec::<String>::new());
    let first = &lowered.items[0];
    assert_eq!((first.kind, first.source.as_deref(), first.tag.as_deref()), (Kind::Model, Some("models/crate.glb"), Some(r"mine\crate")));
    assert!(patches::is_lowered(&list, first));
    // The file is the package's own: the lowering writes none for it.
    assert!(!lowered.files.contains_key("models/crate.glb"));

    assert!(Patch::bring("p-0001", r"mode:mine\crate", "models/crate.glb", Maps::default()).is_err());
    assert!(Patch::bring("p-0001", r"hlmt:mine\crate", "models/crate.fbx", Maps::default()).is_err());
}

#[test]
fn a_compiled_vehicle_patch_makes_the_vehicle_and_its_model_for_later_edits() {
    let tag = r"vehi:objects\vehicles\test\test";
    let model = r"hlmt:objects\vehicles\test\test";
    let new = Patch::bring("p-0001", tag, "assets/test.glb", names(&["lockout"])).unwrap();
    let edit = |id, tag| Patch::set(id, tag, names(&["lockout", "midship"]), line(None, 1.0));
    let list = [new, edit("p-0002", tag), edit("p-0003", model)];
    let (built, receipt) = lower(&parse(&text(&list).unwrap()).unwrap(), &world(), &mut guard).unwrap();
    assert_eq!(receipt.maps["lockout"].applies, ["p-0001", "p-0002", "p-0003"]);
    assert!(receipt.maps["midship"].applies.is_empty());
    assert_eq!(built.items[0].kind, Kind::Model);
    assert_eq!(built.items[0].tag.as_deref(), Some(tag));
    assert_eq!(crate::added_tag(&built.items[0]).unwrap().group, FourCC(*b"vehi"));
}
