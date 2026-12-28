use super::*;
use crate::app::graph::Gathered;

#[test]
fn weapon_sections_keep_their_fold_keys_and_follow_the_library_order() {
    let mut parts = [
        Part::Animation, Part::Hands, Part::Model, Part::Shared, Part::Sounds,
        Part::Shots, Part::Pictures, Part::Effects, Part::Hud,
    ];
    parts.sort();
    assert_eq!(
        parts.map(Part::label),
        [
            "Models", "First person", "Animations", "Pictures and materials", "Shots and damage",
            "Effects", "Sounds", "HUD and text", "Shared with others",
        ]
    );
    assert_eq!(Part::Model.key(), "Model and collision");
    assert_eq!(Part::Hands.key(), "In your hands");
}

#[test]
fn part_labels_distinguish_siblings_and_sort_by_what_the_reader_sees() {
    let mut maps = Gathered::default();
    let tag = |group, path| TagKey::new(FourCC(group), path);
    maps.add("one", None, vec![
        (tag(*b"weap", "rifles/sniper_rifle"), (1..=10).collect()),
        (tag(*b"shad", "sniper rifle stock"), vec![]),
        (tag(*b"bitm", "sniper_rifle_scope_mask"), vec![]),
        (tag(*b"shad", r"sniper_rifle\shaders\scope"), vec![]),
        (tag(*b"shad", r"sniper_rifle\fp\shaders\scope"), vec![]),
        (tag(*b"shad", "sniper_rifle_casing"), vec![]),
        (tag(*b"bitm", "sniper_rifle_bkd"), vec![]),
        (tag(*b"bitm", "sniper_rifle_lod"), vec![]),
        (tag(*b"shad", "sniper_rifle_lod"), vec![]),
        (tag(*b"bitm", "sniper_rifle"), vec![]),
        (tag(*b"bitm", "sniper_rifles"), vec![]),
        (tag(*b"weap", "smg"), vec![]),
    ]);
    let book = maps.finish().gather(None).finish();
    assert_eq!(book.objects[0].name, "SMG");
    let pictures = &book.objects[1].parts[&Part::Pictures];
    assert_eq!(
        pictures.iter().map(|&id| book.part_names[id].as_str()).collect::<Vec<_>>(),
        [
            "Background", "Casing", "Level of detail (Material)", "Level of detail (Picture)",
            "Picture", "Scope", "Scope (First person)", "Scope mask", "Sniper rifles", "Stock",
        ]
    );
    assert_eq!(book.addresses[pictures[6]], r"tag:shad:sniper_rifle\fp\shaders\scope");
}

#[test]
fn links_stop_at_owners_and_shared_loops_count_distinct_objects() {
    let b = fixture();
    assert_eq!(b.objects.iter().map(|o| o.kind.singular()).collect::<Vec<_>>(), ["Weapon", "Weapon", "Vehicle", "Character"]);
    let get = |name: &str| b.objects.iter().find(|t| t.name == name).unwrap();
    let rows = |name: &str, part: Part| get(name).parts[&part].iter().map(|&i| b.addresses[i].as_str()).collect::<Vec<_>>();
    assert_eq!(b.objects.len(), 4);
    assert_eq!(get("Buggy").parts.len(), 1);
    assert_eq!(rows("Buggy", Part::Links), ["tag:weap:turret"]);
    assert_eq!(get("Turret").parts.len(), 1);
    for name in ["Sniper rifle", "Turret"] {
        assert_eq!(rows(name, Part::Shared), ["tag:bitm:flash", "tag:effe:spark"]);
        assert!(get(name).parts[&Part::Shared].iter().all(|&id| b.owners[id] == 2));
    }
    assert_eq!(rows("Sniper rifle", Part::Hands), ["tag:jmad:arms", "tag:mode:hands", "tag:mode:in_hand"]);
    assert_eq!(rows("Sniper rifle", Part::Shots), ["tag:proj:dart", "tag:jpt!:wound"]);
    assert_eq!(rows("Sniper rifle", Part::Hud), ["tag:nhdt:sight"]);
    assert_eq!(rows("Elite", Part::Character), ["tag:char:major"]);
    assert_eq!(rows("Elite", Part::Model), ["tag:hlmt:armour"]);
    assert_eq!(rows("Elite", Part::Effects), ["tag:effe:shield"]);
    for object in &b.objects {
        let members: Vec<_> = object.parts.values().flatten().copied().collect();
        assert_eq!(members.len(), members.iter().collect::<HashSet<_>>().len());
        assert!(!members.contains(&object.root));
    }
}

#[test]
fn a_walk_never_switches_maps_and_two_names_differ() {
    let weapon = |p| TagKey::new(FourCC(*b"weap"), p);
    let effect = TagKey::new(FourCC(*b"effe"), "fire");
    let other = TagKey::new(FourCC(*b"snd!"), "far");
    let mut maps = Gathered::default();
    maps.add("a", None, vec![(weapon("a\\rifle"), vec![1]), (effect.clone(), vec![])]);
    maps.add("b", None, vec![(weapon("b\\rifle"), vec![1]), (effect, vec![2]), (other, vec![])]);
    let b = maps.finish().gather(None).finish();
    assert_eq!(b.objects[0].name, "Rifle (a\\rifle)");
    assert_eq!(b.objects[1].name, "Rifle (b\\rifle)");
    assert_eq!(b.objects[0].parts.len(), 1);
    assert!(b.objects[1].parts.contains_key(&Part::Sounds));
    assert_eq!(b.objects[0].parts[&Part::Shared], b.objects[1].parts[&Part::Shared]);
}

#[test]
fn extracted_slots_keep_both_references_to_one_model() {
    use tags::repo::{Body, LooseTag, Node, Tree, Value};
    let model = TagKey::new(FourCC(*b"mode"), "draw");
    let mut root = Node::default();
    root.fields.push((0x2a8, Value::Block(1)));
    let block =
        Node { size: 0x10, fields: vec![(4, Value::Ref(model.clone())), (20, Value::Ref(model.clone()))], ..Default::default() };
    let weapon = LooseTag {
        key: TagKey::new(FourCC(*b"weap"), "bolt"),
        body: Body::Tree(Tree { nodes: vec![root, block], ..Default::default() }),
    };
    assert_eq!(slots(&weapon, &weapon.references()), [(0, 0, 0), (1, 0, 0)]);
}

#[test]
fn the_same_weapon_in_two_maps_is_one_owner() {
    let weapon = TagKey::new(FourCC(*b"weap"), "bolt");
    let effect = TagKey::new(FourCC(*b"effe"), "fire");
    let mut maps = Gathered::default();
    for map in ["a", "b"] {
        maps.add(map, None, vec![(weapon.clone(), vec![1]), (effect.clone(), vec![])]);
    }
    let mut index = maps.finish();
    index.maps.get_mut("b").unwrap().set = "mappack".into();
    let book = index.gather(None).finish();
    assert_eq!(book.objects.len(), 1);
    let id = book.objects[0].parts[&Part::Effects][0];
    assert_eq!(book.owners[id], 1);
    #[cfg(feature = "native")]
    for origin in [None, Some("disc"), Some("map pack")] {
        assert_eq!(index.object_keys(origin).count(), 2);
    }
}

#[cfg(feature = "native")]
#[test]
fn an_explicit_name_wins_over_the_path() {
    use crate::app::tag_tests;
    let temp = crate::play::testing::Temp::new("object-name");
    let (mut app, ..) = tag_tests::app_with_registry(&temp.0, tag_tests::kinds_source(), tag_tests::kinds_registry());
    app.wait_loads();
    app.sync_tags();
    let book = app.library_objects(None, true).unwrap().unwrap();
    let item = book.objects.iter().find(|t| t.kind == Kind::Weapons).unwrap();
    assert_eq!(item.name, "all");
}
