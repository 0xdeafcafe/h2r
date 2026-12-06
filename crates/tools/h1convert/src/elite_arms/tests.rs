//! Exercise the freshly converted rig with the retail art and a complete
//! Halo 1 multiplayer import (Xbox plus the PC multiplayer maps).
use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::PathBuf;

use map::build::{TagPayload, TagSet};
use map::{CacheType, FourCC, Map, ResourceFile};
use scenario_edit::geometry::RawFiles;
use tags::defs::{self, Defs, Str, Target, Val};
use tags::model::RenderModelGeometry;
use tags::repo::{LooseTag, TagKey, TagRepo, TagSource};

fn tag(repo: &mut TagRepo, key: &TagKey) -> LooseTag {
    repo.read(key)
        .unwrap()
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn record(tag: &LooseTag) -> defs::Record {
    let def = Defs::builtin().group(tag.key.group).unwrap();
    defs::decode(def, tag).unwrap_or_else(|e| panic!("{}: {e}", tag.key))
}

fn node_names(tag: &LooseTag) -> BTreeSet<String> {
    let record = record(tag);
    let Some(Val::Block(nodes)) = record.get("nodes") else {
        panic!("no nodes in {}", tag.key);
    };
    let mut names = BTreeSet::new();
    for node in nodes {
        let Some(Val::String(Str::Text(name))) = node.get("name") else {
            panic!("unnamed node in {}", tag.key);
        };
        assert!(
            names.insert(name.clone()),
            "{}: duplicate node {name}",
            tag.key
        );
    }
    names
}

fn graph_bindings(repo: &mut TagRepo, arms: &BTreeSet<String>) {
    let mut pairs = BTreeSet::new();
    for key in repo
        .scan()
        .unwrap()
        .into_iter()
        .filter(|k| k.group == FourCC(*b"weap") && h1store::key::Game::Halo1.owns(k))
    {
        let weapon = record(&tag(repo, &key));
        let slots = match weapon.get("first_person") {
            Some(Val::Block(slots)) => slots,
            Some(Val::Unresolved { count: 0, .. }) => continue,
            value => panic!("{key}: invalid first-person slots {value:?}"),
        };
        for slot in slots {
            let ref_key = |name| match slot.get(name) {
                Some(Val::Ref {
                    target: Target::Key(k),
                    ..
                }) => k.clone(),
                v => panic!("{key}: invalid first-person {name} {v:?}"),
            };
            pairs.insert((ref_key("model"), ref_key("animations")));
        }
    }

    // The complete MP import includes the two PC-only weapons, flag and ball.
    assert!(pairs.len() >= 12, "incomplete weapon set: {pairs:?}");
    for (model, graph) in pairs {
        assert_eq!(graph.group, FourCC(*b"jmad"));
        assert_eq!(model.group, FourCC(*b"mode"));
        let graph_names = node_names(&tag(repo, &graph));
        assert!(
            arms.is_subset(&graph_names),
            "{graph} misses {:?}",
            arms.difference(&graph_names)
        );
        // Retail builds a palette for each model: gun-specific nodes belong
        // to the weapon, and the graph interleaves those with the arms.
        let mut both = node_names(&tag(repo, &model));
        both.extend(arms.iter().cloned());
        assert_eq!(
            graph_names, both,
            "{graph} bound to {model} and the Elite arms"
        );
    }
}

// Read the packed sections through the same map decoder that supplies the
// renderer. Only the shader datums need to be present for a geometry read.
fn geometry(built: &h1store::Built) -> RenderModelGeometry {
    let tmp = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(tmp.path()).unwrap();
    for bytes in &built.raws {
        repo.put_raw(bytes).unwrap();
    }
    repo.put(&built.tag).unwrap();
    let mut set = TagSet::new(CacheType::Multiplayer, "arms", "arms");
    for key in &built.templates {
        assert_eq!(key.group, FourCC(*b"shad"), "{key}");
        set.add_group(key.group, None, None);
        set.add_tag(key.group, &key.path, TagPayload::Empty)
            .unwrap();
    }
    let added = tags::repo::build::add_closure(
        &mut set,
        &mut repo,
        std::slice::from_ref(&built.tag.key),
        None,
    )
    .unwrap();
    let (bytes, _) = set.build().unwrap();
    let open = || Map::from_reader(Cursor::new(&bytes)).unwrap();
    let mut raw = RawFiles::new(vec![(ResourceFile::Local, open())]);
    RenderModelGeometry::read(&mut open(), added.roots[0], &mut raw).unwrap()
}

#[test]
#[ignore = "requires $H2_DISC and $H1_STORE (tags directory after a full Xbox/PC MP import)"]
fn all_first_person_graphs_bind_and_every_serialized_vertex_has_a_unit_weight_sum() {
    let disc = PathBuf::from(std::env::var_os("H2_DISC").expect("set H2_DISC"));
    let mut repo = TagRepo::open(std::env::var_os("H1_STORE").expect("set H1_STORE")).unwrap();
    let cyborg = tag(
        &mut repo,
        &TagKey::new(FourCC(*b"mode"), r"halo1\characters\cyborg\fp\fp"),
    );
    let built = super::target::from_disc(&disc, &cyborg).unwrap();
    assert_eq!(built.tag.key.path, r"halo1\characters\elite\fp\fp");
    assert_eq!(
        super::target::read(&built.tag).unwrap(),
        super::target::read(&cyborg).unwrap()
    );

    let arms = node_names(&built.tag);
    assert_eq!(arms.len(), 37);
    graph_bindings(&mut repo, &arms);

    let model = geometry(&built);
    assert_eq!(model.sections.len(), 2);
    for (side, section) in model.sections.iter().enumerate() {
        let mut weighted = BTreeSet::new();
        let verts = &section.vertices;
        assert!(!verts.positions.is_empty());
        assert_eq!(verts.positions.len(), verts.node_indices.len());
        assert_eq!(verts.positions.len(), verts.node_weights.len());
        for (i, (indices, weights)) in verts
            .node_indices
            .iter()
            .zip(&verts.node_weights)
            .enumerate()
        {
            assert!(weights.iter().all(|w| (0.0..=1.0).contains(w)));
            assert!(
                (weights.iter().sum::<f32>() - 1.0).abs() < 1e-6,
                "section {side}, vertex {i}: {weights:?}"
            );
            for (&local, &weight) in indices.iter().zip(weights) {
                if weight > 0.0 {
                    let global = if section.node_map.is_empty() {
                        local
                    } else {
                        section.node_map[usize::from(local)]
                    };
                    let joint = model.nodes[usize::from(global)].name.as_deref().unwrap();
                    weighted.insert(joint);
                }
            }
        }
        // The two disc sections have 15 weighted joints apiece: upper arm,
        // forearm, wrist and all three links of four digits. The root and
        // the cyborg's middle fingers have no Elite vertices.
        let prefix = ["frame l ", "frame r "][side];
        let expected = arms
            .iter()
            .map(String::as_str)
            .filter(|n| n.starts_with(prefix) && !n.contains("middle"))
            .collect::<BTreeSet<_>>();
        assert_eq!(expected.len(), 15);
        assert_eq!(weighted, expected, "section {side}");
    }
}
