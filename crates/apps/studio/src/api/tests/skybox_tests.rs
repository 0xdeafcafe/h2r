//! `skybox.*` over the invented map (docs/apps/studio/design/skybox.md): a
//! mesh of the maker's own is put in the level's sky, seen, picked and taken
//! back. Pieces of the game's skies are `skybox`'s own tests.

use super::*;

const METRES: f32 = 3.048;

/// An upright square, 400 units a side, that looks along x.
fn spire() -> Vec<u8> {
    let s = 200.0 * METRES;
    let mut bin: Vec<u8> = Vec::new();
    for v in [[0.0, -s, -s], [0.0, -s, s], [0.0, s, s], [0.0, s, -s]].iter().flatten() {
        bin.extend(v.to_le_bytes());
    }
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    let doc = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0.0, -s, -s], "max": [0.0, s, s]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    let mut text = serde_json::to_vec(&doc).unwrap();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = b"glTF".to_vec();
    for v in [2, (28 + text.len() + bin.len()) as u32, text.len() as u32, 0x4E4F_534A] {
        out.extend(v.to_le_bytes());
    }
    out.extend(text);
    for v in [bin.len() as u32, 0x004E_4942] {
        out.extend(v.to_le_bytes());
    }
    out.extend(bin);
    out
}

/// A sky with the mesh `spire` in it as a piece of that name.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp) {
    let file = t.path("out/spire.glb");
    std::fs::create_dir_all(t.path("out")).unwrap();
    std::fs::write(&file, spire()).unwrap();
    call(api, app, m::LEVEL_SKY_START, json!({"preset": "clear day"}));
    assert_eq!(call(api, app, m::SKYBOX_MESH, json!({"file": file}))["name"], json!("spire"));
    let put = json!({"mesh": "spire", "azimuth": 40, "up": 10, "distance": 3000});
    assert_eq!(call(api, app, m::SKYBOX_ADD, put)["id"], json!("spire"));
}

#[test]
fn every_skybox_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "skybox.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 9, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn a_mesh_stands_where_it_is_put_and_is_what_a_click_there_picks() {
    let t = Temp::new("skybox-add");
    let (mut api, mut app) = (Api::new(), app(&t));
    assert_eq!(code_of(api.call(&mut app, m::SKYBOX_PIECES, json!({}))), code::REFUSED, "no sky of its own");
    setup(&mut api, &mut app, &t);
    let pieces = call(&mut api, &mut app, m::SKYBOX_PIECES, json!({}));
    let row = &pieces["pieces"][0];
    let near = |k: &str, want: f64, by: f64| assert!((row[k].as_f64().unwrap() - want).abs() < by, "{k}: {row}");
    near("azimuth", 40.0, 0.1);
    near("up", 10.0, 0.1);
    near("distance", 3000.0, 1.0);
    assert_eq!((&row["mesh"], &row["triangles"], &row["missing"]), (&json!("spire"), &json!(2), &Value::Null));

    let look = json!({"azimuth": 40, "up": 10, "across": 40, "size": [64, 36]});
    let with = |more: Value| {
        let mut all = look.clone();
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    };
    let hit = call(&mut api, &mut app, m::SKYBOX_PICK, with(json!({"at": [32, 18]})));
    assert_eq!(hit["pieces"][0]["id"], json!("spire"), "{hit}");
    assert_eq!(call(&mut api, &mut app, m::SKYBOX_PICK, with(json!({"at": [1, 1]})))["pieces"], json!([]));

    let mut picture = |name: &str, marked: Value| {
        let out = t.path(name);
        let v = call(&mut api, &mut app, m::SKYBOX_RENDER, with(json!({"out": out, "marked": marked})));
        assert_eq!((&v["width"], &v["notes"]), (&json!(64), &json!([])));
        image::open(out).unwrap().to_rgba8()
    };
    let (plain, marked) = (picture("out/a.png", json!([])), picture("out/b.png", json!(["spire"])));
    assert_eq!(plain.get_pixel(32, 18).0, [255; 4], "a mesh with no picture is white");
    assert_ne!(plain.get_pixel(32, 18), marked.get_pixel(32, 18));
    assert_eq!(plain.get_pixel(1, 1), marked.get_pixel(1, 1));

    let check = call(&mut api, &mut app, m::SKYBOX_CHECK, json!({}));
    assert_eq!((&check["fits"], &check["pieces"]), (&json!(true), &json!(1)), "{check}");
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert_eq!(call(&mut api, &mut app, m::SKYBOX_PIECES, json!({}))["pieces"], json!([]));
}

#[test]
fn what_cannot_go_in_is_said() {
    let t = Temp::new("skybox-refused");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let mut code = |method: &str, p: Value| code_of(api.call(&mut app, method, p));
    assert_eq!(code(m::SKYBOX_ADD, json!({})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_ADD, json!({"mesh": "spire", "id": "spire"})), code::REFUSED, "there is one");
    let nowhere = json!({"cut": {"map": "nowhere", "model": "m", "section": 0, "part": 0, "shader": "s"}});
    assert_eq!(code(m::SKYBOX_ADD, nowhere), code::REFUSED);
    assert_eq!(code(m::SKYBOX_LIBRARY, json!({"map": "example", "sort": "soup"})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_MESH, json!({"file": t.path("example.map")})), code::REFUSED);
    assert_eq!(code(m::SKYBOX_RENDER, json!({"size": [0, 10]})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_SPLIT, json!({"id": "spire"})), code::REFUSED);
}
