use super::*;
use crate::app::graph::Gathered;

#[test]
fn links_stop_at_owners_and_shared_loops_count_distinct_things() {
    let b = fixture();
    let get = |name: &str| b.things.iter().find(|t| t.name == name).unwrap();
    let rows = |name: &str, part: Part| get(name).parts[&part].iter().map(|&i| b.addresses[i].as_str()).collect::<Vec<_>>();
    assert_eq!(b.things.len(), 4);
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
    for thing in &b.things {
        let members: Vec<_> = thing.parts.values().flatten().copied().collect();
        assert_eq!(members.len(), members.iter().collect::<HashSet<_>>().len());
        assert!(!members.contains(&thing.root));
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
    assert_eq!(b.things[0].name, "Rifle (a\\rifle)");
    assert_eq!(b.things[1].name, "Rifle (b\\rifle)");
    assert_eq!(b.things[0].parts.len(), 1);
    assert!(b.things[1].parts.contains_key(&Part::Sounds));
    assert_eq!(b.things[0].parts[&Part::Shared], b.things[1].parts[&Part::Shared]);
}

#[test]
fn extracted_slots_keep_both_references_to_one_model() {
    use tags::repo::{Body, LooseTag, Node, Tree, Value};
    let model = TagKey::new(FourCC(*b"mode"), "draw");
    let mut root = Node::default();
    root.fields.push((0x2a8, Value::Block(1)));
    let block = Node {
        size: 0x10,
        fields: vec![(4, Value::Ref(model.clone())), (20, Value::Ref(model.clone()))],
        ..Default::default()
    };
    let weapon = LooseTag {
        key: TagKey::new(FourCC(*b"weap"), "bolt"),
        body: Body::Tree(Tree { nodes: vec![root, block], ..Default::default() }),
    };
    assert_eq!(slots(&weapon, &weapon.references()), [(0, 0, 0), (1, 0, 0)]);
}
