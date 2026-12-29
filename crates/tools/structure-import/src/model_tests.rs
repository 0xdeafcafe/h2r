use serde_json::json;

use super::*;

/// A box from `lo` to `hi` in the file's space, each side with corners of
/// its own.
fn block(name: &str, lo: [f32; 3], hi: [f32; 3], material: Option<u32>) -> Mesh {
    let mut mesh = Mesh { name: name.to_owned(), object: None, positions: Vec::new(), normals: Vec::new(), uvs: Vec::new(), triangles: Vec::new() };
    for k in 0..3 {
        for (side, at) in [(1.0f32, hi), (-1.0, lo)] {
            let mut normal = [0.0; 3];
            normal[k] = side;
            let (a, b) = ((k + 1) % 3, (k + 2) % 3);
            let base = mesh.positions.len() as u32;
            for (x, y) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                let mut p = at;
                p[a] = [lo, hi][x][a];
                p[b] = [lo, hi][y][b];
                mesh.positions.push(p);
                mesh.normals.push(normal);
                mesh.uvs.push([x as f32, y as f32]);
            }
            for f in [[0, 1, 2], [0, 2, 3]] {
                let [p, q, r] = f.map(|i| base + i);
                mesh.triangles.push(Triangle { vertices: if side > 0.0 { [p, q, r] } else { [p, r, q] }, material });
            }
        }
    }
    mesh
}

#[test]
fn a_file_from_the_disc_keeps_its_mark() {
    let glb = glb::write(&scene(vec![block("lid", [0.0; 3], [1.0; 3], None)], Vec::new())).unwrap();
    let marked = disc_mark::seal_glb(&glb).unwrap();
    let kept = keep_bytes(&marked, "glb", None, &Take::default()).unwrap();
    let again = taken_as(&kept, &Take { up: Some(Up::Z), ..Take::default() }).unwrap();
    assert!(disc_mark::holds(&kept) && disc_mark::holds(&again), "taking it another way does not lose it");
    let notes = read(&again).unwrap().scene.notes;
    assert!(notes[0].contains("from your disc"), "{notes:?}");
    let own = keep_bytes(&glb, "glb", None, &Take::default()).unwrap();
    assert!(!disc_mark::holds(&own));
}

/// Part `i` of the model `plan` is, as it is.
fn shape_of(plan: &Plan, i: usize) -> Shape {
    let part = &plan.model.parts[i];
    Shape {
        positions: part.vertices.iter().map(|v| v.position).collect(),
        normals: part.vertices.iter().map(|v| v.normal).collect(),
        uvs: part.vertices.iter().map(|v| v.uv).collect(),
        triangles: part.faces.iter().map(|f| (f.vertices, f.paint)).collect(),
    }
}

#[test]
fn a_part_changed_since_is_put_back_in_its_file() {
    let meshes = vec![block("Lid", [0.0; 3], [1.0; 3], Some(1)), block("Box", [0.0; 3], [2.0; 3], Some(0))];
    let s = scene(meshes, vec![material("Old Wood", Some([4, 4])), material("Brass", None)]);
    let bytes = keep_bytes(&glb::write(&s).unwrap(), "glb", None, &Take { scale: Some(0.5), mass: Some(40.0), ..Take::default() }).unwrap();
    let was = plan(&read(&bytes).unwrap(), "crate", None).unwrap();
    let mut lid = shape_of(&was, 0);
    lid.positions.iter_mut().for_each(|p| p[2] += 3.0);
    let again = read(&reshaped(&bytes, &[(0, lid.clone())]).unwrap()).unwrap();
    assert_eq!(again.take, Take { mass: Some(40.0), ..Take::default() }, "it is written as it was taken");
    let now = plan(&again, "crate", None).unwrap();
    let names = |p: &Plan| (p.model.parts.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), p.model.paints.clone());
    assert_eq!(names(&now), names(&was), "its parts and materials are called what they were");
    let corners = |s: &Shape| s.triangles.iter().flat_map(|(t, m)| t.map(|v| (s.positions[v as usize], s.uvs[v as usize], *m))).collect::<Vec<_>>();
    let near = |a: &Shape, b: &Shape| {
        let (a, b) = (corners(a), corners(b));
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| (a.1, a.2) == (b.1, b.2) && (0..3).all(|k| (a.0[k] - b.0[k]).abs() < 1e-4))
    };
    assert!(near(&shape_of(&now, 0), &lid), "the lid is where it was put");
    assert!(near(&shape_of(&now, 1), &shape_of(&was, 1)), "the box was not touched");
}

#[test]
fn a_part_with_nothing_left_goes_and_the_last_stays() {
    let s = scene(vec![block("lid", [0.0; 3], [1.0; 3], None), block("box", [0.0; 3], [2.0; 3], None)], Vec::new());
    let bytes = keep_bytes(&glb::write(&s).unwrap(), "glb", None, &Take::default()).unwrap();
    let now = plan(&read(&reshaped(&bytes, &[(0, Shape::default())]).unwrap()).unwrap(), "crate", None).unwrap();
    assert_eq!(now.model.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["box"]);
    let none = reshaped(&bytes, &[(0, Shape::default()), (1, Shape::default())]).unwrap_err();
    assert!(none.to_string().contains("nothing is left"), "{none}");
}

#[test]
fn a_changed_file_from_the_disc_keeps_its_mark_and_one_with_bones_is_refused() {
    let glb = glb::write(&scene(vec![block("lid", [0.0; 3], [1.0; 3], None)], Vec::new())).unwrap();
    let marked = keep_bytes(&disc_mark::seal_glb(&glb).unwrap(), "glb", None, &Take::default()).unwrap();
    assert!(disc_mark::holds(&reshaped(&marked, &[]).unwrap()));
    let bones = reshaped(&keep_bytes(&skinned(), "glb", None, &Take::default()).unwrap(), &[]).unwrap_err();
    assert!(bones.to_string().contains("bones"), "{bones}");
}

#[test]
fn an_obj_from_the_disc_keeps_its_mark() {
    let obj = b"o lid\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let marked = keep_bytes(&disc_mark::seal_obj(obj), "obj", None, &Take::default()).unwrap();
    let own = keep_bytes(obj, "obj", None, &Take::default()).unwrap();
    assert!(disc_mark::holds(&marked) && !disc_mark::holds(&own));
    let (marked, own) = (read(&marked).unwrap().scene, read(&own).unwrap().scene);
    assert_eq!(marked.meshes, own.meshes, "the mark is no part of the mesh");
    assert!(marked.notes.iter().any(|n| n.contains("from your disc")), "{:?}", marked.notes);
}

fn material(name: &str, picture: Option<[u32; 2]>) -> Material {
    let picture = picture.map(|[width, height]| Picture { name: name.to_owned(), width, height, rgba: vec![128; (width * height * 4) as usize] });
    Material { name: name.to_owned(), colour: [1.0; 4], picture, two_sided: false, cut_out: false }
}

fn scene(meshes: Vec<Mesh>, materials: Vec<Material>) -> Scene {
    Scene { up: Up::Y, metres: Some(1.0), materials, meshes, notes: Vec::new() }
}

fn source(scene: Scene, take: Take) -> Source {
    Source { scene, skin: Skin::default(), take }
}

fn says(plan: &Plan, words: &str) -> bool {
    plan.notes.iter().any(|n| n.contains(words))
}

#[test]
fn a_box_is_turned_sized_and_said_to_be_as_it_is() {
    // Two metres long, one tall and three deep, in glTF's axes.
    let s = scene(vec![block("Crate Top", [0.0, 0.0, 0.0], [2.0, 1.0, 3.0], Some(0))], vec![material("Old Wood", Some([4, 4]))]);
    let plan = plan(&source(s.clone(), Take::default()), "My Crate", None).unwrap();
    let want = [2.0, 3.0, 1.0].map(|m| m / 3.048);
    assert!((0..3).all(|k| (plan.size[k] - want[k]).abs() < 1e-4), "{:?}", plan.size);
    assert_eq!((plan.up, plan.model.name.as_str()), (Up::Y, "my_crate"));
    assert_eq!(plan.model.parts[0].name, "crate_top");
    assert_eq!(plan.model.bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["frame"]);
    // The picture is see-through by half, and nothing else is changed.
    assert_eq!(plan.notes.len(), 1, "{:?}", plan.notes);
    assert!(says(&plan, "old_wood"));

    let take = Take { up: Some(Up::Z), scale: Some(1.0), ..Take::default() };
    let turned = super::plan(&source(s, take), "crate", None).unwrap();
    assert!((0..3).all(|k| (turned.size[k] - [2.0, 1.0, 3.0][k]).abs() < 1e-5), "{:?}", turned.size);
}

#[test]
fn what_is_missing_is_made_and_said() {
    let mut bare = block("panel", [0.0; 3], [1.0, 1.0, 1.0], None);
    (bare.normals, bare.uvs) = (Vec::new(), Vec::new());
    bare.triangles.push(Triangle { vertices: [0, 0, 1], material: None });
    let mut glass = block("glass", [2.0, 0.0, 0.0], [3.0, 1.0, 1.0], Some(0));
    glass.triangles.truncate(1);
    let mut sheet = material("pane", Some([5, 9]));
    sheet.two_sided = true;
    let plan = plan(&source(scene(vec![bare, glass], vec![sheet]), Take::default()), "it", None).unwrap();
    for words in ["No wrap (UVs) on panel", "No shading of its own on panel", "No picture on", "drawn from both sides", "no area", "4 by 8"] {
        assert!(says(&plan, words), "{words}: {:?}", plan.notes);
    }
    assert_eq!(plan.model.parts[0].faces.len(), 12);
    assert_eq!(plan.model.parts[1].faces.len(), 2);
    assert!(plan.model.parts.iter().flat_map(|p| &p.vertices).all(|v| (v.normal.iter().map(|c| c * c).sum::<f32>() - 1.0).abs() < 1e-3));
}

#[test]
fn a_file_with_no_shading_keeps_its_edges_and_is_round_where_it_bends() {
    // A plain box of eight points, as an .obj has it.
    let mut text = "o box\n".to_owned();
    for [x, y, z] in [[0, 0, 0], [2, 0, 0], [2, 1, 0], [0, 1, 0], [0, 0, 1], [2, 0, 1], [2, 1, 1], [0, 1, 1]] {
        text.push_str(&format!("v {x} {y} {z}\n"));
    }
    text.push_str("f 4 3 2 1\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n");
    let bytes = keep_bytes(text.as_bytes(), "obj", None, &Take { up: Some(Up::Z), ..Take::default() }).unwrap();
    let box_plan = plan(&read(&bytes).unwrap(), "box", None).unwrap();
    let part = &box_plan.model.parts[0];
    assert_eq!((part.vertices.len(), part.faces.len()), (24, 12));
    for v in &part.vertices {
        let straight = v.normal.iter().filter(|c| c.abs() > 0.999).count();
        assert_eq!(straight, 1, "a side is shaded flat: {:?}", v.normal);
    }

    // Two faces that bend by 20 degrees share the shading along the edge.
    let (s, c) = 20f32.to_radians().sin_cos();
    let positions = vec![[0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [c, 0.0, -s]];
    let triangles = [[0, 1, 2], [0, 3, 1]].map(|vertices| Triangle { vertices, material: None }).to_vec();
    let bent = Mesh { name: "bent".into(), object: None, positions, normals: Vec::new(), uvs: vec![[0.0; 2]; 4], triangles };
    let bent = plan(&source(scene(vec![bent], Vec::new()), Take::default()), "bent", None).unwrap();
    assert_eq!(bent.model.parts[0].vertices.len(), 4);
}

#[test]
fn objects_past_what_a_model_takes_are_one_part() {
    let all = (0..20).map(|i| block("bolt", [i as f32 * 2.0, 0.0, 0.0], [i as f32 * 2.0 + 1.0, 1.0, 1.0], None)).collect();
    let plan = plan(&source(scene(all, Vec::new()), Take::default()), "it", None).unwrap();
    assert_eq!(plan.model.parts.len(), MAX_PARTS);
    assert_eq!(plan.model.triangles(), 20 * 12);
    let names: HashSet<_> = plan.model.parts.iter().map(|p| p.name.clone()).collect();
    assert_eq!(names.len(), MAX_PARTS);
    assert!(says(&plan, "20 objects"));
}

/// A post with a lid on a bone of its own: a triangle on each, the lid's
/// stored where its bone is not.
fn skinned() -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut floats = |v: &[f32]| {
        let at = bin.len();
        bin.extend(v.iter().flat_map(|f| f.to_le_bytes()));
        [at, bin.len() - at]
    };
    let positions = floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let weights = floats(&[[1.0, 0.0, 0.0, 0.0]; 6].concat());
    let one = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let rest = floats(&[one, one].concat());
    let joints = [bin.len(), 24];
    bin.extend([[0u8, 0, 0, 0]; 3].concat());
    bin.extend([[1u8, 0, 0, 0]; 3].concat());
    let views: Vec<_> = [positions, weights, rest, joints].iter().map(|[at, len]| json!({ "buffer": 0, "byteOffset": at, "byteLength": len })).collect();
    let text = serde_json::to_vec(&json!({
        "asset": { "version": "2.0" },
        "scenes": [{ "nodes": [0, 3] }],
        "nodes": [
            { "name": "Bip01 Root", "children": [1] },
            { "name": "b_lid", "translation": [0.0, 2.0, 0.0], "children": [2] },
            { "name": "latch" },
            { "name": "body", "mesh": 0, "skin": 0 }
        ],
        "skins": [{ "joints": [0, 1, 2], "inverseBindMatrices": 2 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "WEIGHTS_0": 1, "JOINTS_0": 3 } }] }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 6, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 6, "type": "VEC4" },
            { "bufferView": 2, "componentType": 5126, "count": 2, "type": "MAT4" },
            { "bufferView": 3, "componentType": 5121, "count": 6, "type": "VEC4" }
        ],
        "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }]
    }))
    .unwrap();
    let mut out = b"glTF".to_vec();
    let mut text = text;
    text.resize(text.len().next_multiple_of(4), b' ');
    for word in [2, 28 + text.len() + bin.len(), text.len(), 0x4E4F_534A] {
        out.extend((word as u32).to_le_bytes());
    }
    out.extend(text);
    for word in [bin.len(), 0x004E_4942] {
        out.extend((word as u32).to_le_bytes());
    }
    out.extend(bin);
    out
}

#[test]
fn a_skin_stands_where_its_bones_do_and_keeps_them() {
    let kept = keep_bytes(&skinned(), "glb", None, &Take { scale: Some(1.0), ..Take::default() }).unwrap();
    let source = read(&kept).unwrap();
    assert_eq!(source.take.scale, Some(1.0));
    assert_eq!(source.skin.bones.iter().map(|b| (b.name.as_str(), b.parent)).collect::<Vec<_>>(), [("Bip01 Root", None), ("b_lid", Some(0)), ("latch", Some(1))]);
    // The lid's triangle is lifted to its bone.
    assert_eq!(source.scene.meshes[0].positions[3], [0.0, 2.0, 0.0]);

    let plan = plan(&source, "post", None).unwrap();
    let bones = &plan.model.bones;
    assert_eq!(bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["bip01_root", "b_lid", "latch"]);
    let places = plan.model.places();
    assert!((places[1].t[2] - 2.0).abs() < 1e-5, "{:?}", places[1]);
    let follows: Vec<i16> = plan.model.parts[0].vertices.iter().map(|v| v.bones[0].0).collect();
    assert_eq!(follows, [0, 0, 0, 1, 1, 1]);
}

#[test]
fn a_games_bones_are_matched_by_name() {
    let source = Source { take: Take { scale: Some(1.0), ..Take::default() }, ..read(&keep_bytes(&skinned(), "glb", None, &Take::default()).unwrap()).unwrap() };
    let bone = |name: &str, parent| Bone { name: name.to_owned(), parent, rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3] };
    let game = Skeleton { name: "the post".into(), bones: vec![bone("arm", Some(1)), bone("root", None), bone("lid", Some(1))], animation: None };
    let plan = plan(&source, "post", Some(&game)).unwrap();
    assert_eq!(plan.matched, Some([2, 3]));
    assert!(says(&plan, "the post has no latch"), "{:?}", plan.notes);
    assert_eq!(plan.model.bones, game.bones);
    let follows: Vec<i16> = plan.model.parts[0].vertices.iter().map(|v| v.bones[0].0).collect();
    assert_eq!(follows, [1, 1, 1, 2, 2, 2]);
}

#[test]
fn an_obj_is_kept_with_what_it_could_not_say() {
    let text = b"o plate\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let take = Take { up: Some(Up::Z), ..Take::default() };
    let kept = keep_bytes(text, "obj", None, &take).unwrap();
    let source = read(&kept).unwrap();
    assert_eq!(source.take, take);
    assert!(source.scene.notes.iter().any(|n| n.contains("no unit")));
    // Taken another way, it still says so.
    let again = read(&taken_as(&kept, &Take { scale: Some(2.0), ..take }).unwrap()).unwrap();
    assert_eq!(again.scene.notes, source.scene.notes);
    let plan = plan(&again, "plate", None).unwrap();
    assert!((plan.size[1] - 2.0).abs() < 1e-5, "{:?}", plan.size);
    assert!(keep_bytes(text, "fbx", None, &Take::default()).unwrap_err().to_string().contains(".fbx"));
}

#[test]
fn a_skeleton_is_read_off_a_laid_out_model() {
    let mut nodes = Block::zeroed(2 * HLMT_NODE);
    nodes.string_id(0, "frame").put_u16(4, u16::MAX);
    nodes.string_id(HLMT_NODE as u32, "lid").put_u16(HLMT_NODE + 4, 0);
    nodes.put_f32(HLMT_NODE + 0x14, 2.0);
    nodes.put_f32(HLMT_NODE + 0x24, 1.0);
    let mut root = Block::zeroed(0xfc);
    root.block(HLMT_NODES, 2, nodes);
    root.tag_ref(HLMT_ANIMATION, TagId(0xe174_0003));
    let read = Skeleton::of("chest", &root).unwrap();
    assert_eq!(read.bones[1], Bone { name: "lid".into(), parent: Some(0), rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0, 0.0, 2.0] });
    assert_eq!(read.bones[0].parent, None);
    assert_eq!(read.animation, Some(TagId(0xe174_0003)));
    assert!(Skeleton::of("chest", &Block::zeroed(0xfc)).is_err());
}
