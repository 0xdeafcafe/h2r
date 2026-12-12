//! Exercise the freshly converted rig with the retail art and a complete
//! Halo 1 multiplayer import (Xbox plus the PC multiplayer maps).
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_assets::models::{h1, mode};

use map::build::{Block, TagPayload, TagSet};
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
        .filter(|k| k.group == FourCC(*b"weap") && h1_store::key::Game::Halo1.owns(k))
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
fn geometry(built: &h1_store::Built) -> RenderModelGeometry {
    let tmp = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(tmp.path()).unwrap();
    for bytes in &built.raws {
        repo.put_raw(bytes).unwrap();
    }
    repo.put(&built.tag).unwrap();
    let mut set = TagSet::new(CacheType::Multiplayer, "arms", "arms");
    for key in built
        .tag
        .references()
        .into_iter()
        .filter(|k| k != &built.tag.key)
    {
        set.add_group(key.group, None, None);
        // Slot zero anchors ordinary metadata, even in a geometry-only fixture.
        set.add_tag(key.group, &key.path, TagPayload::Built(Block::zeroed(4)))
            .unwrap();
    }
    let added = tag_repo_build::build::add_closure(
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

// Every authored arm triangle survives the shoulder cut and the rest-pose
// fit. UV triples identify the textured faces independently of vertex order.
// Keep their winding, but allow a triangle to start at any of its corners.
fn retail_arm_faces(
    map: &h1_map::H1Map,
    built: &h1_store::Built,
    out: &RenderModelGeometry,
    repo: &mut TagRepo,
) {
    let source_tag = map
        .find(h1_map::Group::new(b"mode"), r"characters\elite\elite")
        .unwrap();
    let source = h1::Model::read(map, source_tag.data_address).unwrap();
    let region = source.regions.iter().find(|r| r.name == "arms").unwrap();
    let perm = region
        .permutations
        .iter()
        .find(|p| p.name == "base00")
        .unwrap();
    let arm = &source.geometries[usize::try_from(perm.lods[4]).unwrap()];
    let bounds = out.compression.as_ref().unwrap().texcoord_bounds;
    let pack_uv = |[u, v]: [f32; 2]| {
        [
            mode::quantize(u, bounds[0], bounds[1]),
            mode::quantize(v, bounds[2], bounds[3]),
        ]
    };
    let face = |[a, b, c]: [[i16; 2]; 3]| [a, b, c].min([b, c, a]).min([c, a, b]);
    let scale = source.base_map_scale.map(|s| if s == 0. { 1. } else { s });

    let mut expected = Vec::new();
    let mut shaders = BTreeSet::new();
    for part in &arm.parts {
        let sh = &source.shaders[usize::try_from(part.shader).unwrap()];
        let shader = map.tag(sh.tag).unwrap();
        assert_eq!(shader.group, h1_map::Group::new(b"soso"));
        let group = if crate::h1_shaders::is_native(b"soso") {
            *b"soso"
        } else {
            *b"shad"
        };
        shaders.insert(h1_store::key::key(FourCC(group), &shader.name).unwrap());
        for tri in h1::strip_triangles(&part.strip) {
            expected.push(face(tri.map(|i| {
                let [u, v] = part.vertices[usize::from(i)].texcoord;
                pack_uv([u * scale[0], v * scale[1]])
            })));
        }
    }
    assert_eq!(expected.len(), 490);
    assert_eq!(shaders.len(), 1);
    let used: BTreeSet<_> = built
        .tag
        .references()
        .into_iter()
        .filter(|key| key != &built.tag.key)
        .collect();
    assert_eq!(
        used, shaders,
        "arms must use the converted third-person soso"
    );
    for shader in &used {
        let bitmaps: Vec<_> = tag(repo, shader)
            .references()
            .into_iter()
            .filter(|k| k.group == FourCC(*b"bitm") && h1_store::key::Game::Halo1.owns(k))
            .collect();
        assert!(!bitmaps.is_empty(), "{shader} must use Halo 1 bitmaps");
        for bitmap in bitmaps {
            assert!(tag(repo, &bitmap).tree().is_some(), "{bitmap}");
        }
    }
    assert_eq!(out.materials.len(), 1);

    let mut actual = Vec::new();
    for section in &out.sections {
        for part in &section.geometry.parts {
            assert_eq!(part.material, 0);
            for tri in section.geometry.part_triangles(part) {
                actual.push(face(
                    tri.map(|i| pack_uv(section.vertices.texcoords[usize::from(i)])),
                ));
            }
        }
    }
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(actual, expected, "retail arm faces, UVs and winding");
}

#[test]
#[ignore = "requires $H1_ISO and $H1_STORE (tags directory after a full Xbox/PC MP import)"]
fn all_first_person_graphs_bind_and_every_serialized_vertex_has_a_unit_weight_sum() {
    let path = std::env::var_os("H1_ISO").expect("set H1_ISO");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
    let donor = disc.read_map(&mut iso, "a10").unwrap();
    let mut repo = TagRepo::open(std::env::var_os("H1_STORE").expect("set H1_STORE")).unwrap();
    let cyborg = tag(
        &mut repo,
        &TagKey::new(FourCC(*b"mode"), r"halo1\characters\cyborg\fp\fp"),
    );
    let asset = super::extract(&donor).unwrap();
    let built = super::build(&asset, &super::target::read(&cyborg).unwrap()).unwrap();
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
    retail_arm_faces(&donor, &built, &model, &mut repo);
    for (side, section) in model.sections.iter().enumerate() {
        let mut weighted = BTreeSet::new();
        let verts = &section.vertices;
        assert_eq!(verts.positions.len(), [252, 244][side]);
        assert_eq!(section.wire.triangle_count, [246, 244][side]);
        assert_eq!(verts.positions.len(), verts.node_indices.len());
        assert_eq!(verts.positions.len(), verts.node_weights.len());
        for (i, (indices, weights)) in verts
            .node_indices
            .iter()
            .zip(&verts.node_weights)
            .enumerate()
        {
            assert!(weights.iter().all(|w| (0.0..=1.0).contains(w)));
            let packed = weights.map(|w| (w * 255.0).round() as u16);
            assert_eq!(
                packed.iter().sum::<u16>(),
                255,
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
        // Each fitted arm has 15 weighted joints: upper arm,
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
