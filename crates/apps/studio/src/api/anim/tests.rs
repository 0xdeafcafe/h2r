//! `anim.*` over an invented map: a two-bone model (a body box on node 0
//! and an arm box on node 1, rigid, untextured), a `jmad` whose base
//! animation turns the arm a quarter about z over three frames and whose
//! overlay turns it a quarter about x, and a `bipd` whose `hlmt` names
//! both. Every byte is invented, built with the Halo 1 converter's own
//! writers (`h1-assets`): what the decoders read is what a converted map
//! holds.

use std::path::PathBuf;

use h1_assets::models::h1;
use map::build::{TagPayload, TagSet};
use map::{FourCC, TagId};
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::defs::{self, Defs, Val};

use crate::api::{Api, Reply};
use crate::app::tag_tests;

const GRAPH: &str = r"jmad:invented\stickman";
const IDLE: &str = "combat:idle";
const ARM_OVER: &str = "combat:arm_over";
const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-anim-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn identity() -> h1::Transform {
    h1::Transform {
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [0.0; 3],
        scale: 1.0,
    }
}

/// The arm's local transform at `frame` of the base: a turn of `frame`
/// quarters (0, 45, 90 degrees) about z, the node's own translation.
pub(crate) fn turn_of(frame: usize) -> h1::Transform {
    let a = frame as f32 * 45.0_f32.to_radians() * 0.5;
    h1::Transform {
        rotation: [0.0, 0.0, a.sin(), a.cos()],
        translation: [1.0, 0.0, 0.0],
        scale: 1.0,
    }
}

/// The arm's local transform in the overlay: a constant quarter about x
/// and no movement of its own.
fn overlay_turn() -> h1::Transform {
    h1::Transform {
        rotation: [SQRT_HALF, 0.0, 0.0, SQRT_HALF],
        translation: [0.0; 3],
        scale: 1.0,
    }
}

/// One vertex of a quad, rigid on `node`.
fn vertex(p: [f32; 3], node: i16) -> h1::Vertex {
    h1::Vertex {
        position: p,
        normal: [0.0, 0.0, 1.0],
        binormal: [0.0, 1.0, 0.0],
        tangent: [1.0, 0.0, 0.0],
        texcoord: [0.0, 0.0],
        nodes: [node, -1],
        weights: [1.0, 0.0],
    }
}

/// A quad (two triangles as a strip) covering the box from `lo` to `hi`.
pub(crate) fn quad(lo: [f32; 3], hi: [f32; 3], node: i16) -> h1::Part {
    let vertices = vec![
        vertex([lo[0], lo[1], lo[2]], node),
        vertex([hi[0], lo[1], lo[2]], node),
        vertex([lo[0], hi[1], hi[2]], node),
        vertex([hi[0], hi[1], hi[2]], node),
    ];
    let centroid = vertices.iter().map(|v| v.position).fold([0.0; 3], |a, p| {
        [a[0] + p[0] / 4.0, a[1] + p[1] / 4.0, a[2] + p[2] / 4.0]
    });
    h1::Part {
        flags: 0,
        shader: 0,
        centroid_nodes: [node, -1],
        centroid_weights: [1.0, 0.0],
        centroid,
        vertices,
        strip: vec![0, 1, 2, 3],
    }
}

pub(crate) fn animation(name: &str, kind: h1::AnimType, arm: Vec<h1::Transform>) -> h1::Animation {
    h1::Animation {
        name: name.into(),
        kind,
        frame_count: 3,
        frame_info_type: 0,
        frame_info: vec![],
        node_list_checksum: 1,
        node_count: 2,
        loop_frame: 0,
        key_frames: [0, 0],
        foot_frames: [0, 0],
        next_permutation: -1,
        first_permutation: -1,
        cumulative_weight: 0.0,
        flags: 0,
        animated: [1u64 << 1, 0, 0],
        frames: arm.into_iter().map(|t| vec![identity(), t]).collect(),
        zero_rotations: 0,
        compressed: None,
    }
}

/// The invented map: the two-bone model, its graph, their `hlmt` and the
/// `bipd` that uses it. With `link` false the map holds no `bipd`, so
/// nothing uses the graph.
pub(crate) fn anim_map(link: bool) -> Vec<u8> {
    anim_map_with(link, false)
}

/// [`anim_map`], and with `setup` the Model tab's fixture: region `one`
/// has a second permutation `torso` (the body box alone, two triangles
/// where `base` has four), and the `hlmt` a variant `default` that draws
/// `one` as `base`.
pub(crate) fn anim_map_with(link: bool, setup: bool) -> Vec<u8> {
    anim_map_shaped(link, setup, &|_| ())
}

/// [`anim_map_with`], and with `setup` the `hlmt` as `shape` leaves it.
pub(crate) fn anim_map_shaped(link: bool, setup: bool, shape: &dyn Fn(&mut defs::Record)) -> Vec<u8> {
    anim_map_parts(link, setup, &[], &|r: &mut defs::Record, _: &[TagId]| shape(r))
}

/// [`anim_map_shaped`] with an object of each name in `guns` for `shape` to
/// attach, all drawing the stickman's own model, which then has a marker
/// `turret` one unit up from its body.
pub(crate) fn anim_map_parts(
    link: bool,
    setup: bool,
    guns: &[&str],
    shape: &dyn Fn(&mut defs::Record, &[TagId]),
) -> Vec<u8> {
    anim_map_all(link, setup, guns, false, shape, None)
}

/// [`anim_map_with`] both, whose stickman has a skin and a shape to move by
/// ([`solids`]), beside a biped `blank` that names no model.
pub(crate) fn anim_map_solid() -> Vec<u8> {
    anim_map_all(true, true, &[], true, &|_: &mut defs::Record, _: &[TagId]| (), None)
}

/// A `coll` whose region `one` has, as `base`, a cube one unit wide on each
/// bone, made of the second of its two materials, and a `phmo` with a ball
/// on `body`, a quarter across and half a unit up.
fn solids(set: &mut TagSet) -> (TagId, TagId) {
    use map::build::Block;
    use tags::collision::{BSP_BLOCKS_SIZE, BSP_SIZE, BSP_STRIDES, COLL_ROOT_SIZE, PHMO_ROOT_SIZE};
    /// Rows of `stride` bytes, each filled by `fill`.
    fn rows(n: usize, stride: usize, mut fill: impl FnMut(&mut Block, usize, u32)) -> Block {
        let mut out = Block::zeroed(n * stride);
        for i in 0..n {
            fill(&mut out, i, (i * stride) as u32);
        }
        out
    }
    let names = |n: &'static [&'static str], stride| rows(n.len(), stride, |b, i, at| {
        b.string_id(at, n[i]);
    });

    let mut cube = scenario_edit::fixture::collision_cube();
    for s in &mut cube.surfaces {
        s.material = 1;
    }
    let encoded = cube.encode_blocks(0);
    let bsps = rows(2, BSP_SIZE, |b, i, at| {
        b.put_u32(at as usize, i as u32);
        let mut from = BSP_BLOCKS_SIZE;
        for (k, stride) in BSP_STRIDES.iter().enumerate() {
            let count = u32::from_le_bytes(encoded[k * 8..k * 8 + 4].try_into().unwrap());
            let len = count as usize * stride;
            if count > 0 {
                b.block(at + 4 + 8 * k as u32, count, Block::new(encoded[from..from + len].to_vec()));
            }
            from += len;
        }
    });
    let mut base = names(&["base"], 0x14);
    base.block(4, 2, bsps);
    let mut region = names(&["one"], 12);
    region.block(4, 1, base);
    let mut coll = Block::zeroed(COLL_ROOT_SIZE);
    coll.block(0x14, 2, names(&["soft_organic_flesh", "hard_metal_solid"], 4));
    coll.block(0x1c, 1, region);
    coll.block(0x2c, 2, names(&["body", "arm"], 12));
    let coll = set.add_tag(FourCC(*b"coll"), r"invented\stickman", TagPayload::Built(coll)).unwrap();

    let mut ball = names(&["torso"], 0x80);
    ball.put_f32(0x2c, 0.125);
    for k in 0..3 {
        ball.put_f32(0x40 + k * 0x14, 1.0);
    }
    ball.put_f32(0x78, 0.5);
    let mut phmo = Block::zeroed(PHMO_ROOT_SIZE);
    // The body: node, region, version and shape all the first of theirs.
    let mut body = Block::zeroed(0x90);
    body.put_f32(0x3c, 80.0);
    phmo.block(0x38, 1, body);
    phmo.block(0x40, 2, names(&["soft_organic_flesh", "hard_metal_solid"], 12));
    phmo.block(0x48, 1, ball);
    phmo.block(0xc8, 2, names(&["body", "arm"], 12));
    let phmo = set.add_tag(FourCC(*b"phmo"), r"invented\stickman", TagPayload::Built(phmo)).unwrap();
    (coll, phmo)
}

/// The same map, its body and its arm two bodies that a ragdoll's joint
/// called `elbow` holds where the arm starts.
pub(crate) fn anim_map_jointed() -> Vec<u8> {
    let d = Defs::builtin().group(FourCC(*b"phmo")).unwrap();
    let mut r = defs::default_record(d);
    let nodes = [("body", -1), ("arm", 0)].map(|(name, parent)| {
        let mut node = defs::default_record(d.child("nodes").unwrap());
        node.set("name", Val::text(name)).unwrap();
        node.set("parent", Val::Int(parent)).unwrap();
        node
    });
    r.set("nodes", Val::Block(nodes.to_vec())).unwrap();
    let mut joint = defs::default_record(d.child("ragdoll_constraints").unwrap());
    let list = |v: [f32; 3]| Val::List(v.map(Val::Float).to_vec());
    joint.set("header.name", Val::text("elbow")).unwrap();
    for (end, node, at) in [("a", 0, 1.0), ("b", 1, 0.0)] {
        joint.set(&format!("header.node_{end}"), Val::Int(node)).unwrap();
        for (field, v) in [("position", [at, 0.0, 0.0]), ("forward", [1.0, 0.0, 0.0]), ("left", [0.0, 1.0, 0.0]), ("up", [0.0, 0.0, 1.0])] {
            joint.set(&format!("header.frame_{end}.{field}"), list(v)).unwrap();
        }
    }
    r.set("ragdoll_constraints", Val::Block(vec![joint])).unwrap();
    let physics = defs::to_built(d, &r, &mut |_| None).unwrap();
    anim_map_all(true, true, &[], false, &|_, _| (), Some(physics))
}

fn anim_map_all(
    link: bool,
    setup: bool,
    guns: &[&str],
    solid: bool,
    shape: &dyn Fn(&mut defs::Record, &[TagId]),
    physics: Option<map::build::Block>,
) -> Vec<u8> {
    use h1_assets::models::{jmad, mode};

    // A fresh multiplayer set (not a decomposed map, whose pinned index
    // has no room for more tags): globals, a scenario, then the model.
    let mut set = TagSet::new(map::CacheType::Multiplayer, "court", r"invented\court");
    // ID zero is the empty string on a retail map. A model variant can
    // pair it with index -1 to hide a region.
    if setup {
        set.strings.push(Some(String::new()));
    }
    for group in [b"scnr", b"matg", b"mode", b"jmad", b"hlmt"] {
        set.add_group(FourCC(*group), None, None);
    }
    set.add_group(FourCC(*b"bipd"), Some(FourCC(*b"unit")), Some(FourCC(*b"obje")));
    if solid {
        set.add_group(FourCC(*b"coll"), None, None);
        set.add_group(FourCC(*b"phmo"), None, None);
    }
    let mut names = map::build::Block::zeroed(0xb4);
    names.string_id(0, "soft_organic_flesh");
    let mut globals = map::build::Block::zeroed(0x284);
    globals.block(0x150, 1, names);
    set.globals = set
        .add_tag(FourCC(*b"matg"), r"globals\globals", TagPayload::Built(globals))
        .unwrap();
    set.scenario = set
        .add_tag(
            FourCC(*b"scnr"),
            r"invented\court",
            TagPayload::Built(map::build::Block::zeroed(0x3e0)),
        )
        .unwrap();

    let model = h1::Model {
        flags: 0,
        node_list_checksum: 1,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0, 1.0],
        markers: (!guns.is_empty())
            .then(|| h1::Marker {
                name: "turret".into(),
                instances: vec![h1::MarkerInstance {
                    region: -1,
                    permutation: -1,
                    node: 0,
                    translation: [0.0, 0.0, 1.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                }],
            })
            .into_iter()
            .collect(),
        nodes: vec![
            h1::Node {
                name: "body".into(),
                next_sibling: 1,
                first_child: 1,
                parent: -1,
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                distance_from_parent: 0.0,
            },
            h1::Node {
                name: "arm".into(),
                next_sibling: -1,
                first_child: -1,
                parent: 0,
                translation: [1.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                distance_from_parent: 1.0,
            },
        ],
        regions: vec![h1::Region {
            name: "one".into(),
            permutations: std::iter::once(h1::Permutation {
                name: "base".into(),
                flags: 0,
                lods: [0; 5],
            })
            .chain(setup.then(|| h1::Permutation {
                name: "torso".into(),
                flags: 0,
                lods: [1; 5],
            }))
            .collect(),
        }],
        geometries: std::iter::once(h1::Geometry {
            flags: 0,
            parts: vec![
                quad([-0.1; 3], [0.1; 3], 0),
                quad([0.9, -0.05, -0.05], [1.6, 0.05, 0.05], 1),
            ],
        })
        .chain(setup.then(|| h1::Geometry {
            flags: 0,
            parts: vec![quad([-0.1; 3], [0.1; 3], 0)],
        }))
        .collect(),
        // An opaque part: the writer draws a `soso` part opaque. The null
        // shader leaves it untextured, drawn grey.
        shaders: vec![h1::ShaderRef {
            group: h1_map::Group::new(b"soso"),
            tag: h1_map::TagId(0),
            permutation: 0,
        }],
    };
    let render = mode::convert_model(
        &model,
        r"invented\stickman",
        &mode::ModelOptions {
            shaders: vec![TagId::NULL],
            strips: false,
        },
    )
    .unwrap()
    .install(&mut set, r"invented\stickman")
    .unwrap();

    let graph = h1::Graph {
        nodes: vec![
            h1::AnimNode {
                name: "body".into(),
                next_sibling: 1,
                first_child: 1,
                parent: -1,
                joint_flags: 0,
                base_vector: [0.0; 3],
                vector_range: 0.0,
            },
            h1::AnimNode {
                name: "arm".into(),
                next_sibling: -1,
                first_child: -1,
                parent: 0,
                joint_flags: 0,
                base_vector: [0.0; 3],
                vector_range: 0.0,
            },
        ],
        animations: vec![
            animation(
                "stand idle",
                h1::AnimType::Base,
                (0..3).map(turn_of).collect(),
            ),
            animation(
                "stand arm-over",
                h1::AnimType::Overlay,
                (0..3).map(|_| overlay_turn()).collect(),
            ),
        ],
        unit_count: 0,
        weapon_count: 0,
        vehicle_count: 0,
        units: vec![],
        damage_slots: vec![],
        first_person_slots: vec![],
        vehicle: None,
        objects: vec![],
    };
    let graph = jmad::convert_graph(&graph, None)
        .unwrap()
        .0
        .install(&mut set, r"invented\stickman")
        .unwrap();

    let solids = solid.then(|| solids(&mut set));
    let physics = physics.map(|root| {
        set.add_group(FourCC(*b"phmo"), None, None);
        set.add_tag(FourCC(*b"phmo"), r"invented\stickman", TagPayload::Built(root)).unwrap()
    });
    let hlmt = h1_objects::rebuild::model(&h1_objects::rebuild::Model {
        render,
        collision: solids.map(|s| s.0),
        animation: Some(graph),
        physics: physics.or(solids.map(|s| s.1)),
        nodes: mode::hlmt_nodes(&model),
        regions: vec![h1_objects::rebuild::Region {
            name: "one".into(),
            collision: if solid { 0 } else { -1 },
            physics: if solid { 0 } else { -1 },
            permutations: std::iter::once("base")
                .chain(setup.then_some("torso"))
                .map(|name| {
                    let has = if solid && name == "base" { 0 } else { -1 };
                    h1_objects::rebuild::Permutation { name: name.into(), collision: has, physics: has, not_random: false }
                })
                .collect(),
        }],
        materials: vec![h1_objects::rebuild::ModelMaterial {
            name: "soft_organic_flesh".into(),
            global: "soft_organic_flesh".into(),
            global_index: 0,
        }],
    })
    .unwrap();
    let bipd = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let object = |set: &mut TagSet, name: &str, hlmt: TagId| {
        let mut r = defs::default_record(bipd);
        if hlmt != TagId::NULL {
            r.set("unit.obje.model", Val::tag(FourCC(*b"hlmt"), hlmt)).unwrap();
        }
        let root = defs::to_built(bipd, &r, &mut |_| None).unwrap();
        set.add_tag(FourCC(*b"bipd"), name, TagPayload::Built(root)).unwrap()
    };
    let guns: Vec<TagId> = guns
        .iter()
        .map(|gun| {
            let name = format!(r"invented\{gun}");
            let own = set.add_tag(FourCC(*b"hlmt"), &name, TagPayload::Built(hlmt.clone())).unwrap();
            object(&mut set, &name, own)
        })
        .collect();
    let hlmt = if setup { with_variant(hlmt, &|r: &mut defs::Record| shape(r, &guns)) } else { hlmt };
    let hlmt = set
        .add_tag(
            FourCC(*b"hlmt"),
            r"invented\stickman",
            TagPayload::Built(hlmt),
        )
        .unwrap();

    if link {
        object(&mut set, r"invented\stickman", hlmt);
    }
    if solid {
        object(&mut set, r"invented\blank", TagId::NULL);
    }
    set.build().unwrap().0
}

/// `hlmt` with one variant, `default`: region `one` (the `hlmt`'s first)
/// as `base` at probability 1, then what `shape` makes of it.
fn with_variant(hlmt: map::build::Block, shape: &dyn Fn(&mut defs::Record)) -> map::build::Block {
    let d = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut r = defs::from_built(d, &hlmt).unwrap();
    let mut perm = defs::default_record(d.child("variants.regions.permutations").unwrap());
    perm.set("permutation", Val::text("base")).unwrap();
    perm.set("probability", Val::Float(1.0)).unwrap();
    let mut region = defs::default_record(d.child("variants.regions").unwrap());
    region.set("region", Val::text("one")).unwrap();
    region.set("model_region", Val::Int(0)).unwrap();
    region.set("permutations", Val::Block(vec![perm])).unwrap();
    let mut variant = defs::default_record(d.child("variants").unwrap());
    variant.set("name", Val::text("default")).unwrap();
    let mut region_map = vec![Val::Int(-1); 16];
    region_map[0] = Val::Int(0);
    variant.set("region_map", Val::List(region_map)).unwrap();
    variant.set("regions", Val::Block(vec![region])).unwrap();
    r.set("variants", Val::Block(vec![variant])).unwrap();
    shape(&mut r);
    defs::to_built(d, &r, &mut |_| None).unwrap()
}

fn open(t: &Temp, link: bool) -> (crate::App, Api) {
    let (app, ..) = tag_tests::app_with_registry(&t.0, anim_map(link), tag_tests::registry());
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut crate::App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

/// The error of `r`: its code and message.
fn refused(r: Reply) -> agent_proto::RpcError {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => e,
    }
}

/// `a` within `eps` of `b`, element-wise.
fn close(a: &Value, b: &[f32], eps: f32) -> bool {
    let a = a.as_array().expect("an array");
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.as_f64()
                .is_some_and(|x| (x - f64::from(*y)).abs() < f64::from(eps))
        })
}

fn rotation(node: &Value) -> &Value {
    &node["rotation"]
}

fn world_column(node: &Value, column: usize) -> &Value {
    &node["world"].as_array().expect("four columns")[column]
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array()
        .expect("an array")
        .iter()
        .map(|x| x.as_f64().expect("a number") as f32)
        .collect()
}

#[test]
fn the_methods_are_listed() {
    let t = Temp::new("list-methods");
    let (mut app, mut api) = open(&t, true);
    let list = call(&mut api, &mut app, m::METHODS, json!({}));
    for name in [m::ANIM_LIST, m::ANIM_POSE] {
        let row = list
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not listed"));
        assert_eq!(row["status"], "ready");
    }
}

/// A stored map can place a graph's blocks outside its own indexed
/// payload. Move the root alone, leaving its node and clip blocks in
/// ordinary metadata, as happens with blocks shared between tags.
#[test]
fn anim_list_reads_graph_blocks_outside_the_tag() {
    use std::io::Cursor;
    use tags::anim::HEADER_SIZE;

    let t = Temp::new("shared-graph");
    let mut map = map::Map::from_reader(Cursor::new(anim_map(false))).unwrap();
    let graph = map
        .tag(map::TagQuery::NameInGroup(r"invented\stickman", FourCC(*b"jmad")))
        .unwrap()
        .id;
    let bytes = map.read_tag_bytes(graph).unwrap();
    let mut edit = map.edit();
    let address = edit.append_metadata(&bytes[..HEADER_SIZE], 4).unwrap();
    edit.move_tag(graph, address, HEADER_SIZE as u32).unwrap();
    let mut out = Cursor::new(Vec::new());
    edit.write_to(&mut out).unwrap();

    let (mut app, ..) = tag_tests::app_with_registry(&t.0, out.into_inner(), tag_tests::registry());
    let list = call(&mut Api::new(), &mut app, m::ANIM_LIST, json!({"tag": GRAPH}));
    assert_eq!(list["animations"][0]["name"], IDLE);
    assert_eq!(list["animations"][0]["error"], Value::Null);
    assert_eq!(list["nodes"], 2);
}

#[test]
fn anim_list_names_the_animations_the_codecs_and_the_model() {
    let t = Temp::new("list");
    let (mut app, mut api) = open(&t, true);
    let r = call(&mut api, &mut app, m::ANIM_LIST, json!({"tag": GRAPH}));
    assert_eq!(r["nodes"], 2);
    let animations = r["animations"].as_array().unwrap();
    assert_eq!(animations.len(), 2);
    assert_eq!(animations[0]["name"], IDLE);
    assert_eq!(animations[0]["type"], "base");
    assert_eq!(animations[0]["frames"], 3);
    assert_eq!(animations[0]["codecs"][0], "uncompressed_static_data");
    assert_eq!(animations[0]["codecs"][1], "8byte_quantized_rotation_only");
    assert_eq!(animations[0]["aim_grid"], false);
    assert_eq!(animations[0]["error"], Value::Null);
    assert_eq!(animations[1]["name"], ARM_OVER);
    assert_eq!(animations[1]["type"], "overlay");
    assert_eq!(animations[1]["frames"], 3);
    let users = r["users"].as_array().unwrap();
    assert_eq!(users.len(), 1);
    assert!(users[0]["name"].as_str().unwrap().contains("stickman"));
    assert!(users[0]["object"].as_str().unwrap().starts_with("0x"));
}

/// The accepted test of the slice: an invented two-bone model posed at a
/// frame gives the expected node transforms, and differs from the rest
/// pose where the clip moves it and nowhere else.
#[test]
fn a_posed_two_bone_model_gives_the_expected_node_transforms() {
    let t = Temp::new("pose");
    let (mut app, mut api) = open(&t, true);
    let rest = call(
        &mut api,
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "frame": 0}),
    );
    let r = call(
        &mut api,
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "frame": 2}),
    );
    assert_eq!(r["animation"]["name"], IDLE);
    assert_eq!(r["frames"], 3);
    assert_eq!(r["frame"], 2.0);
    let model = &r["model"];
    assert!(model["name"].as_str().unwrap().contains("stickman"));
    assert!(model["triangles"].as_u64().unwrap() > 0);
    assert_eq!(model["untextured"], 1);
    let nodes = r["nodes"].as_array().unwrap();
    let rest_nodes = rest["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0]["name"], "body");
    assert_eq!(nodes[0]["parent"], -1);
    assert_eq!(nodes[1]["name"], "arm");
    assert_eq!(nodes[1]["parent"], 0);

    // Node 0 is moved nowhere: the same transforms as frame 0, and its
    // world matrix the identity.
    for n in [&nodes[0], &rest_nodes[0]] {
        assert!(close(rotation(n), &[0.0, 0.0, 0.0, 1.0], 1e-5), "{n}");
        assert!(close(&n["translation"], &[0.0, 0.0, 0.0], 1e-6), "{n}");
        assert!(
            close(world_column(n, 0), &[1.0, 0.0, 0.0, 0.0], 1e-5),
            "{n}"
        );
        assert!(
            close(world_column(n, 3), &[0.0, 0.0, 0.0, 1.0], 1e-5),
            "{n}"
        );
    }
    // Node 1: the animation supplies its rotation (the quantised quarter
    // turn about z); the translation is its own default, at x = 1; the
    // world matrix is the turn about the parent's origin.
    assert!(close(
        rotation(&nodes[1]),
        &[0.0, 0.0, SQRT_HALF, SQRT_HALF],
        1e-3
    ));
    assert!(close(&nodes[1]["translation"], &[1.0, 0.0, 0.0], 1e-6));
    assert_eq!(nodes[1]["has"]["rotation"], true);
    assert_eq!(nodes[1]["has"]["translation"], true);
    // A base animation carries every channel of every node (its static
    // stream holds the default scale of 1).
    assert_eq!(nodes[1]["has"]["scale"], true);
    assert_eq!(nodes[1]["scale"], 1.0);
    assert!(close(
        world_column(&nodes[1], 0),
        &[0.0, 1.0, 0.0, 0.0],
        1e-3
    ));
    assert!(close(
        world_column(&nodes[1], 3),
        &[1.0, 0.0, 0.0, 1.0],
        1e-6
    ));
    // Where the clip moves it, and nowhere else: frame 0 holds the rest
    // rotation and the rest world, and only node 1 differs.
    assert!(close(rotation(&rest_nodes[1]), &[0.0, 0.0, 0.0, 1.0], 1e-3));
    assert!(close(
        world_column(&rest_nodes[1], 0),
        &[1.0, 0.0, 0.0, 0.0],
        1e-3
    ));
    assert!(close(
        &rest_nodes[1]["translation"],
        &floats(&nodes[1]["translation"]),
        1e-6
    ));
    // A frame past the end holds the last one.
    let past = call(
        &mut api,
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "frame": 99.0}),
    );
    assert!(close(
        rotation(&past["nodes"][1]),
        &[0.0, 0.0, SQRT_HALF, SQRT_HALF],
        1e-3
    ));
}

#[test]
fn the_overlay_applies_with_the_engines_scaled_add_rule() {
    let t = Temp::new("overlay");
    let (mut app, mut api) = open(&t, true);
    let plain = call(
        &mut api,
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "frame": 2}),
    );
    // Weight 0 changes nothing.
    let zero = call(
        &mut api,
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "frame": 2,
               "overlay": {"animation": ARM_OVER, "weight": 0.0}}),
    );
    let want = floats(rotation(&plain["nodes"][1]));
    assert!(
        close(rotation(&zero["nodes"][1]), &want, 1e-5),
        "{}",
        zero["nodes"][1]
    );
    // Weight 1 composes the base's quarter about z with the overlay's
    // quarter about x: a third of a turn about the diagonal.
    let one = call(
        &mut api,
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "frame": 2,
               "overlay": {"animation": ARM_OVER, "weight": 1.0}}),
    );
    assert!(
        close(rotation(&one["nodes"][1]), &[0.5, 0.5, 0.5, 0.5], 1e-3),
        "{}",
        one["nodes"][1]
    );
    // A weight out of range is refused by name.
    let e = refused(api.call(
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE,
               "overlay": {"animation": ARM_OVER, "weight": 1.5}}),
    ));
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("overlay.weight"));
}

#[test]
fn refusals_are_named() {
    let t = Temp::new("refusals");
    let (mut app, mut api) = open(&t, true);
    // Not a graph.
    let e = refused(api.call(
        &mut app,
        m::ANIM_LIST,
        json!({"tag": r"hlmt:invented\stickman"}),
    ));
    assert_eq!(e.code, code::REFUSED);
    assert!(
        e.message.contains("not an animation graph"),
        "{}",
        e.message
    );
    // An animation that is not there lists the ones that are.
    let e = refused(api.call(
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": "nope"}),
    ));
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains(IDLE), "{}", e.message);
    // A model that does not use the graph.
    let e = refused(api.call(
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "model": r"weap:objects\test\blaster"}),
    ));
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("not one of the models"), "{}", e.message);
}

#[test]
fn a_graph_nothing_uses_answers_its_own_channels() {
    let t = Temp::new("unlinked");
    let (mut app, mut api) = open(&t, false);
    let r = call(
        &mut api,
        &mut app,
        m::ANIM_POSE,
        json!({"tag": GRAPH, "animation": IDLE, "frame": 2}),
    );
    assert_eq!(r["model"], Value::Null);
    assert!(r["png"].is_null() || r["png"].is_string());
    let notes = r["notes"].as_array().unwrap().iter().filter_map(|n| n.as_str()).collect::<Vec<_>>().join(" ");
    assert!(
        notes.contains("no model of this scenario uses this graph"),
        "{notes}"
    );
    // The channels are the animation's own: the arm's rotation and the
    // default the base carries as its static stream, with no skeleton to
    // merge or compose on.
    assert!(close(
        rotation(&r["nodes"][1]),
        &[0.0, 0.0, SQRT_HALF, SQRT_HALF],
        1e-3
    ));
    assert!(close(&r["nodes"][1]["translation"], &[1.0, 0.0, 0.0], 1e-6));
    assert_eq!(r["nodes"][1]["has"]["translation"], true);
    assert_eq!(r["nodes"][1]["world"], Value::Null);
}
