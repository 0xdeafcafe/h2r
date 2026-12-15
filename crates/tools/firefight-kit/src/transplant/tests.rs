//! Transplanted classes on invented maps: no input files, no game data.
use super::*;
use crate::testkit::{self, DONOR, SHARED_WEAPON};
use crate::{Config, Labels, Mode, build_package_with, build_with_classes};
use h1_campaign::ai::h2::ScenarioAi;
use map::Map;
use std::io::Cursor;

fn classes<'a>(tree: &'a Path, names: &[&str], cut_to_fit: bool) -> Classes<'a> {
    let all = testkit::donor_classes();
    Classes {
        tree,
        donors: vec![DONOR],
        specs: names
            .iter()
            .map(|n| all.iter().find(|c| c.name == *n).unwrap().clone())
            .collect(),
        cut_to_fit,
    }
}

fn build(base: &[u8], with: &Classes<'_>) -> Result<crate::Built> {
    build_with_classes(
        base,
        testkit::NAME,
        Mode::Kit,
        &Config::default(),
        &Labels::default(),
        Some(with),
    )
}

fn datum(bytes: &[u8], at: usize) -> TagId {
    TagId(u32::from_le_bytes(
        bytes[at + 4..at + 8].try_into().unwrap(),
    ))
}

#[test]
fn a_transplanted_closure_resolves() {
    let (base, tree) = (testkit::court(), testkit::Tree::donor());
    let with = classes(tree.path(), &["grunt", "jackal"], false);
    let built = build(&base, &with).unwrap();
    assert!(built.cut.is_empty());
    let mut map = Map::from_reader(Cursor::new(&built.bytes[..])).unwrap();
    map.validate_checksum().unwrap();
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    let elite = map.tag(crate::ai::ELITE_PATH).unwrap().id;
    let grunt = map.tag(r"donor\characters\grunt").unwrap().id;
    let jackal = map.tag(r"donor\characters\jackal").unwrap().id;
    assert_eq!(ai.character_palette, [elite, grunt, jackal]);
    // Each char's references land on tags of the built map: its biped, and
    // the base's own plasma rifle, which the donor's copy did not replace.
    let rifle = map.tag(SHARED_WEAPON).unwrap().id;
    let rail = map.tag(r"donor\weapons\rail").unwrap().id;
    for (class, unit) in [(grunt, "grunt"), (jackal, "jackal")] {
        let bytes = map.read_tag_bytes(class).unwrap();
        let biped = datum(&bytes, 0);
        assert_eq!(
            map.tag(biped).unwrap().name.as_deref(),
            Some(format!(r"donor\units\{unit}").as_str())
        );
        assert_eq!(datum(&bytes, 8), rifle);
        let unit_bytes = map.read_tag_bytes(biped).unwrap();
        assert_eq!(datum(&unit_bytes, 0), rail);
    }
    // The rail and the plasma rifle each exist once.
    for name in [SHARED_WEAPON, r"donor\weapons\rail"] {
        let n = map
            .tags()
            .iter()
            .filter(|t| t.name.as_deref() == Some(name))
            .count();
        assert_eq!(n, 1, "{name}");
    }
    // The second class pays only for its char and biped: the rail came with
    // the first, the plasma rifle was the base's.
    assert_eq!(built.classes[0].tags, 3);
    assert_eq!(built.classes[1].tags, 2);
    assert!(built.classes[1].bytes < built.classes[0].bytes);
    assert_eq!(
        built.costs.classes,
        built.classes.iter().map(|c| c.bytes).sum::<usize>()
    );
}

#[test]
fn a_class_carries_its_faction_through_the_kit() {
    // The Grunt is Covenant and the Jackal stands in for a Flood class
    // (`testkit::donor_classes`): each record squad is on its team.
    let (base, tree) = (testkit::court(), testkit::Tree::donor());
    let with = classes(tree.path(), &["grunt", "jackal"], false);
    let built = build(&base, &with).unwrap();
    let mut map = Map::from_reader(Cursor::new(&built.bytes[..])).unwrap();
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    let record: Vec<(&str, u16)> = ai
        .squads
        .iter()
        .filter_map(|s| Some((s.name.strip_prefix(crate::ai::CLASS_PREFIX)?, s.team)))
        .collect();
    assert_eq!(record, [("elite", 3), ("grunt", 3), ("jackal", 4)]);
}

#[test]
fn a_class_over_the_headroom_is_refused_with_its_cost() {
    let (base, tree) = (testkit::court(), testkit::Tree::donor());
    let base = testkit::tight(&base, 0x2000);
    crate::build(&base, testkit::NAME, Mode::Kit, &Config::default()).expect("the kit alone fits");
    let small = classes(tree.path(), &["grunt"], false);
    build(&base, &small).expect("a small class fits");
    let with = classes(tree.path(), &["grunt", "hunter"], false);
    let error = build(&base, &with).err().expect("must refuse").to_string();
    for part in [
        "exceeds tag headroom by ",
        "transplanted classes ",
        "the last cut first: grunt ",
        "hunter ",
        " tags)",
    ] {
        assert!(error.contains(part), "{error}");
    }
}

#[test]
fn the_cut_order_drops_the_last_class_first() {
    let (base, tree) = (testkit::court(), testkit::Tree::donor());
    let base = testkit::tight(&base, 0x2000);
    let with = classes(tree.path(), &["grunt", "jackal", "hunter"], true);
    let built = build(&base, &with).unwrap();
    assert_eq!(built.cut, ["hunter"]);
    assert_eq!(
        built
            .classes
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["grunt", "jackal"]
    );
    let mut map = Map::from_reader(Cursor::new(&built.bytes[..])).unwrap();
    assert!(map.tag(r"donor\characters\hunter").is_err());
    let ai = ScenarioAi::read_map(&mut map).unwrap();
    assert_eq!(ai.character_palette.len(), 3);
    // With room for all three, nothing is cut.
    let roomy = classes(tree.path(), &["grunt", "jackal", "hunter"], true);
    let built = build(&testkit::court(), &roomy).unwrap();
    assert!(built.cut.is_empty());
    assert_eq!(built.classes.len(), 3);
    assert!(built.classes[2].bytes > 0x10000);
}

#[test]
fn a_donor_or_a_tag_the_tree_lacks_is_refused_by_name() {
    let (base, tree) = (testkit::court(), testkit::Tree::donor());
    // A donor map the tree has no manifest for.
    let mut with = classes(tree.path(), &["grunt"], true);
    with.donors = vec!["nowhere"];
    let error = build(&base, &with).err().unwrap().to_string();
    assert!(error.contains("class grunt") && error.contains("donor nowhere"), "{error}");
    // Cutting only answers the headroom, not a refusal.
    let mut with = classes(tree.path(), &["grunt"], true);
    with.specs[0].path = r"donor\characters\missing".into();
    let error = build(&base, &with).err().unwrap().to_string();
    assert!(error.contains("has no char"), "{error}");
    // A tree that is not a tag repository.
    let nothing = std::env::temp_dir().join("ff-no-such-tree");
    let with = classes(&nothing, &["grunt"], true);
    let error = build(&base, &with).err().unwrap().to_string();
    assert!(error.contains("class grunt") && error.contains("ff-no-such-tree"), "{error}");
}

#[test]
fn two_machines_build_equal_ids() {
    let base = testkit::court();
    let dir = std::env::temp_dir().join(format!("ff-classes-{}", std::process::id()));
    let id = |dir_name: &str, names: &[&str]| {
        // Each machine reads its own copy of the donor.
        let tree = testkit::Tree::donor();
        let with = classes(tree.path(), names, false);
        build_package_with(
            &base,
            testkit::NAME,
            Mode::Kit,
            &Config::default(),
            Some(&with),
            &crate::ai::character::invented_rows(),
            &dir,
            dir_name,
            false,
        )
        .unwrap()
    };
    let (a, b) = (id("a", &["grunt", "jackal"]), id("b", &["grunt", "jackal"]));
    assert_eq!(a.id, b.id);
    assert_eq!(a.costs, b.costs);
    assert_eq!(a.classes, b.classes);
    let stage_one = crate::build_package(
        &base,
        testkit::NAME,
        Mode::Kit,
        &Config::default(),
        &crate::ai::character::invented_rows(),
        &dir,
        "one",
        false,
    )
    .unwrap();
    assert_ne!(a.id, stage_one.id);
    // The class list is part of the id: another list, another package.
    assert_ne!(a.id, id("c", &["jackal", "grunt"]).id);
    assert_ne!(a.id, id("d", &["grunt"]).id);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_partial_animation_graph_is_read_again_from_its_own_stored_map() {
    use map::build::Block;
    use repo::skeleton::Part;
    use tags::anim::{HEADER_SIZE, STATIC_POSE_SIZE, hdr};

    let mut set = TagSet::new(map::CacheType::Multiplayer, DONOR, r"invented\donor");
    for group in [b"matg", b"scnr", b"jmad"] {
        set.add_group(FourCC(*group), None, None);
    }
    set.globals = set.add_tag(FourCC(*b"matg"), "globals", TagPayload::Built(Block::zeroed(0x284))).unwrap();
    set.scenario = set.add_tag(FourCC(*b"scnr"), DONOR, TagPayload::Built(Block::zeroed(0x3e0))).unwrap();
    let key = TagKey::new(FourCC(*b"jmad"), r"invented\graph");
    let mut graph = Block::zeroed(HEADER_SIZE);
    let mut pose = Block::zeroed(STATIC_POSE_SIZE);
    pose.put_u32(4, 0x808b_0000);
    graph.put_u32(4, u32::MAX).block(hdr::STATIC_POSES as u32, 1, pose);
    set.add_tag(key.group, &key.path, TagPayload::Built(graph)).unwrap();
    let bytes = set.build().unwrap().0;
    let tree = testkit::Tree::new();
    let mut repo = TagRepo::open(tree.path()).unwrap();
    let len = bytes.len() as u64;
    repo.put_skeleton(
        DONOR,
        &repo::hex(&repo::sha256(&bytes)),
        len,
        &[Part::Skeleton { offset: 0, len }],
        &mut |offset, n| Ok(bytes[offset as usize..(offset + n) as usize].to_vec()),
    ).unwrap();
    let old = repo::LooseTag {
        key: key.clone(),
        body: repo::Body::Tree(repo::Tree {
            losses: vec!["missing pose".into()],
            nodes: vec![repo::Node {
                bytes: vec![0; HEADER_SIZE],
                count: 1,
                size: HEADER_SIZE as u32,
                align: 4,
                ..Default::default()
            }],
            ..Default::default()
        }),
    };
    repo.put(&old).unwrap();
    repo.write_manifest(&repo::store::Manifest {
        map: DONOR.into(),
        tags: vec![(key.clone(), None)],
        ..Default::default()
    }).unwrap();
    let mut view = View::open(tree.path(), DONOR).unwrap();
    let fresh = view.read(&key).unwrap().unwrap();
    let graph = fresh.tree().unwrap();
    assert!(graph.losses.is_empty());
    assert_eq!(&graph.nodes[1].bytes[4..8], &0x808b_0000u32.to_le_bytes());
    assert_eq!(repo.read(&key).unwrap(), Some(old));
}

#[test]
fn shared_effect_requires_the_whole_donor_tree_and_preserves_its_reference_name() {
    let dir = testkit::Tree::new();
    let mut repo = TagRepo::open(dir.path()).unwrap();
    let effect = |name| TagKey::new(FourCC(*b"jpt!"), name);
    let owner = effect("original");
    let body = repo::Body::Tree(repo::Tree {
        nodes: vec![repo::Node {
            bytes: vec![7; 4],
            size: 4,
            count: 1,
            align: 4,
            ..Default::default()
        }],
        ..Default::default()
    });
    repo.put(&repo::LooseTag { key: owner.clone(), body: body.clone() }).unwrap();
    let mut entries = vec![(owner.clone(), None)];
    for (name, offset) in [("whole", 0), ("interior", 2)] {
        let key = effect(name);
        repo.put(&repo::LooseTag {
            key: key.clone(),
            body: repo::Body::Alias { owner: owner.clone(), offset },
        }).unwrap();
        entries.push((key, None));
    }
    repo.write_manifest(&repo::store::Manifest {
        map: DONOR.into(), tags: entries, ..Default::default()
    }).unwrap();
    let mut view = View::open(dir.path(), DONOR).unwrap();
    assert_eq!(view.read(&effect("whole")).unwrap().unwrap(), repo::LooseTag { key: effect("whole"), body });
    assert!(matches!(view.read(&effect("interior")).unwrap().unwrap().body, repo::Body::Alias { .. }));
    assert!(matches!(repo.read(&effect("whole")).unwrap().unwrap().body, repo::Body::Alias { .. }));
}
