use super::*;
use crate::api::sound::tests::sound_map;
use crate::app::tag_tests;

#[test]
fn a_tag_path_becomes_folders_under_the_output() {
    let out = Path::new("/tmp/out");
    assert_eq!(base_path(out, "objects\\weapons\\rifle\\rifle"), PathBuf::from("/tmp/out/objects/weapons/rifle/rifle"));
    assert_eq!(base_path(out, "..\\a:b\\c"), PathBuf::from("/tmp/out/a_b/c"));
    assert_eq!(with_suffix(Path::new("/x/rifle"), ".glb"), PathBuf::from("/x/rifle.glb"));
}

fn with_sound(dir: &Path) -> (App, Item) {
    let (mut app, ..) = tag_tests::app_with_registry(dir, sound_map(), tag_tests::registry());
    app.audition.headless = true;
    let item = app.extract_candidates().into_iter().find(|item| item.kind == Kind::Sound).unwrap();
    (app, item)
}

#[test]
fn the_running_and_completed_root_follow_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, item) = with_sound(dir.path());
    let out = app.extract_out();
    assert_eq!(app.extract_result_root(), None);
    assert_eq!(app.extract_start(&[item.tag], out.clone(), Options::default()), Ok(1));
    assert_eq!(app.extract_result_root(), Some(out.as_path()));

    let next = dir.path().join("next");
    app.extract.out = next.display().to_string();
    app.extract_tick();
    assert_eq!(app.extract_result_root(), Some(out.as_path()));
    assert_eq!(app.extract.job.as_ref().unwrap().results.len(), 1);
    app.extract_tick();
    assert!(app.extract.job.is_none());
    assert_eq!(app.extract_result_root(), Some(out.as_path()));
    assert_eq!(app.extract.last[0].error, None);
    let file = &app.extract.last[0].files[0];
    assert!(file.starts_with(&out) && file.is_file());

    assert_eq!(app.extract_out(), next);
    assert!(app.extract_start(&[], next, Options::default()).is_err());
    assert_eq!(app.extract_result_root(), Some(out.as_path()));
}

#[test]
fn a_synchronous_run_keeps_its_own_root_and_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, item) = with_sound(dir.path());
    let out = dir.path().join("synchronous");
    let rows = app.extract_now(&[item], &out, &Options::default());
    assert_eq!(rows[0].error, None);
    let file = &rows[0].files[0];
    assert!(file.starts_with(&out) && file.is_file());

    let next = dir.path().join("next");
    app.extract.out = next.display().to_string();
    assert_eq!(app.extract_out(), next);
    assert_eq!(app.extract_result_root(), Some(out.as_path()));
    assert_eq!(app.extract.last, rows);
}

#[test]
fn cancel_drops_the_prepared_tag_and_keeps_finished_results() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("export");
    std::fs::create_dir(&out).unwrap();
    let finished = out.join("finished.glb");
    std::fs::write(&finished, b"complete").unwrap();
    let waiting = out.join("waiting.glb");
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(vec![Out::File(waiting.clone(), b"prepared".to_vec())])).unwrap();
    let item = Item { id: "sbsp:waiting".into(), group: "sbsp".into(), tag: TagId(0), name: "waiting".into(), kind: Kind::Structure };
    let mut app = App::new();
    app.extract.job = Some(Job {
        out: out.clone(), options: Options::default(), queue: vec![item.clone(), item], next: 1,
        results: vec![Written { id: "sbsp:finished".into(), kind: Kind::Structure, files: vec![finished.clone()], notes: Vec::new(), error: None }],
        started: Instant::now(), away: Some(rx),
    });
    app.extract.out = dir.path().join("next").display().to_string();
    let task = app.activity().into_iter().find(|t| t.key == "extract").unwrap();
    app.cancel_work(&task);
    app.extract_tick();
    assert!(app.extract.job.is_none());
    assert_eq!(app.extract_result_root(), Some(out.as_path()));
    assert_eq!(app.extract.last[0].files, [finished.clone()]);
    assert_eq!(std::fs::read(finished).unwrap(), b"complete");
    assert!(!waiting.exists());
}

#[test]
fn options_read_from_json_keep_their_defaults_and_name_unknown_keys() {
    let o = Options::from_json(&json!({"flac": true, "up": "z", "units": "world", "animations": ["idle"], "variants": "all"})).unwrap();
    assert!(o.flac && o.sound_json);
    assert_eq!((o.up, o.units), (Up::Z, Units::World));
    assert_eq!(o.animations, Some(vec!["idle".to_owned()]));
    assert_eq!(o.variants, None);
    assert_eq!(Options::from_json(&o.json()).unwrap(), o, "json round-trips");
    let e = Options::from_json(&json!({"colour": 1})).unwrap_err();
    assert!(e.contains("colour") && e.contains("flac"), "{e}");
    assert!(Options::from_json(&json!({"up": "x"})).unwrap_err().contains("y, z"));
}

#[test]
fn the_default_frame_is_gltf_y_up_in_metres() {
    let o = Options::default();
    // Game Z up is glTF Y up; game +Y (left) is glTF -Z.
    assert_eq!(o.point([1.0, 2.0, 3.0]), [WORLD_UNIT_M, 3.0 * WORLD_UNIT_M, -2.0 * WORLD_UNIT_M]);
    let z = Options { up: Up::Z, units: Units::World, ..Options::default() };
    assert_eq!(z.point([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
}

#[test]
fn the_filter_takes_folder_words_and_kinds() {
    let item = |name: &str, kind| Item { tag: TagId(1), id: name.into(), name: name.into(), group: "snd!".into(), kind };
    let items = vec![item("sound\\weapons\\rifle\\fire", Kind::Sound), item("objects\\weapons\\rifle\\rifle", Kind::Model)];
    assert_eq!(filter(items.clone(), "weapons/rifle", &[]).len(), 2);
    assert_eq!(filter(items.clone(), "", &[Kind::Model]).len(), 1);
    assert_eq!(filter(items, "sound fire", &[Kind::Model]).len(), 0);
}

#[test]
fn permutations_read_as_the_variants_each_or_names() {
    let o = |v: Value| Options::from_json(&json!({ "permutations": v })).unwrap().permutations;
    assert_eq!(o(json!("variant")), None);
    assert_eq!(o(json!("each")), Some(Vec::new()));
    assert_eq!(o(json!(["damaged"])), Some(vec!["damaged".to_owned()]));
    assert!(Options::from_json(&json!({"permutations": "all"})).is_err());
    let each = Options { permutations: Some(Vec::new()), ..Options::default() };
    assert_eq!(Options::from_json(&each.json()).unwrap(), each, "each round-trips");
}

#[test]
fn typed_name_lists_split_on_commas() {
    assert_eq!(names(" a, b ,,c "), Some(vec!["a".into(), "b".into(), "c".into()]));
    assert_eq!(names("  "), None);
}

#[test]
fn the_typed_lists_become_the_options() {
    let mut e = Extract { lists: ["a, b", "", " * ", "idle"].map(str::to_owned), ..Extract::default() };
    e.read_lists();
    assert_eq!(e.options.variants, Some(vec!["a".to_owned(), "b".to_owned()]));
    assert_eq!((e.options.regions.clone(), e.options.permutations.clone()), (None, Some(Vec::new())));
    assert_eq!(e.options.animations, None, "no clip is written while animations are off");
    e.options.animations = Some(Vec::new());
    e.read_lists();
    assert_eq!(e.options.animations, Some(vec!["idle".to_owned()]));
}

#[test]
fn a_cube_cross_puts_each_face_in_its_cell() {
    // Six 1x1 faces, face k coloured k.
    let faces: Vec<Vec<u8>> = (0..6u8).map(|k| vec![k, k, k, 255]).collect();
    let refs: Vec<&[u8]> = faces.iter().map(Vec::as_slice).collect();
    let (w, h, px) = bitmap::cross(1, 1, &refs);
    assert_eq!((w, h), (4, 3));
    let at = |x: usize, y: usize| px[(y * 4 + x) * 4];
    // +X right of +Z, -X left, +Y above, -Y below, -Z at the far right.
    assert_eq!([at(2, 1), at(0, 1), at(1, 0), at(1, 2), at(1, 1), at(3, 1)], [0, 1, 2, 3, 4, 5]);
    assert_eq!(px[3], 0, "an empty cell is transparent");
}

#[test]
fn a_dds_holds_every_level_as_bgra() {
    let level = |level: u32, w: u32| assets::Level { face: 0, level, width: w, height: w, depth: 1, rgba: [1, 2, 3, 4].repeat((w * w) as usize) };
    let dds = bitmap::dds(tags::TextureKind::D2, &[level(0, 2), level(1, 1)]);
    assert_eq!(&dds[..4], b"DDS ");
    assert_eq!(u32::from_le_bytes(dds[28..32].try_into().unwrap()), 2, "mip count");
    assert_eq!(dds.len(), 128 + (4 + 1) * 4);
    assert_eq!(&dds[128..132], &[3, 2, 1, 4]);
}

#[test]
fn an_obj_reads_back_as_one_primitive_per_object() {
    let text = "o a\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\no b\nv 5 5 5\nf 2 3 5\n";
    let groups = model::obj_groups(text);
    assert_eq!(groups.len(), 2);
    assert_eq!((groups[0].0.as_str(), groups[0].1.indices.len()), ("a", 6), "a quad is a fan of two");
    assert_eq!(groups[1].1.positions[2], [5.0, 5.0, 5.0]);
}

#[test]
fn reframing_for_z_up_undoes_the_writers_turn_and_scales() {
    use cmd_live::live_geometry::to_gltf;
    use cmd_live::live_models::{IDENTITY, Model, Primitive};
    let mut frame = IDENTITY;
    frame[3] = [1.0, 2.0, 3.0, 1.0];
    let mut m = Model {
        primitives: vec![Primitive { positions: vec![[1.0, 2.0, 3.0]], normals: vec![[0.0, 0.0, 1.0]], ..Primitive::default() }],
        nodes: vec![("n".into(), frame)],
        ..Model::default()
    };
    // Z up, metres: after the glb writer's own turn the stored point is
    // the game's, scaled.
    let o = Options { up: Up::Z, ..Options::default() };
    model::reframe(&mut m, &o);
    let s = WORLD_UNIT_M;
    assert_eq!(to_gltf(m.primitives[0].positions[0]), [s, 2.0 * s, 3.0 * s]);
    let t = m.nodes[0].1[3];
    assert_eq!(to_gltf([t[0], t[1], t[2]]), [s, 2.0 * s, 3.0 * s]);
    assert_eq!(to_gltf(m.primitives[0].normals[0]), [0.0, 0.0, 1.0]);
}

#[test]
fn strings_csv_quotes_what_needs_it() {
    let langs = tags::localization::Language::ALL.len();
    let mut texts = vec![String::new(); langs];
    texts[0] = "Hello, \"you\"".into();
    let csv = data::strings_csv_text(&[("0x01".into(), "greeting".into(), texts)]);
    let mut lines = csv.lines();
    assert!(lines.next().unwrap().starts_with("id,name,"));
    assert!(lines.next().unwrap().starts_with("0x01,greeting,\"Hello, \"\"you\"\"\","));
}
