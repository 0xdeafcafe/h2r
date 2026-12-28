//! `extract.plan` and `extract.run` over invented maps only
//! (docs/apps/studio/extract.md): the two-bone stickman biped and its
//! graph (`api::anim::tests`), the ADPCM blaster sound (`api::sound::tests`)
//! and the 4 by 4 floor bitmap of the textured fixture. Each written file is
//! read back by a reader of its own (the glb by the structure importer and
//! the glTF animation reader, the WAV by sound-edit, the PNG by bitmap-edit).

use super::*;
use crate::api::anim::tests::anim_map_with;
use crate::api::sound::tests::sound_map;
use crate::app::tag_tests;

const BIPED: &str = r"bipd:invented\stickman";
const SOUND: &str = r"snd!:objects\test\blaster";

fn open(t: &Temp, bytes: Vec<u8>) -> (Api, App) {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, bytes, tag_tests::registry());
    app.audition.headless = true;
    (Api::new(), app)
}

/// Every file `run` wrote, as paths.
fn written(r: &Value) -> Vec<PathBuf> {
    r["written"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|w| w["files"].as_array().unwrap().iter().map(|f| PathBuf::from(f.as_str().unwrap())))
        .collect()
}

fn ending(files: &[PathBuf], suffix: &str) -> PathBuf {
    files
        .iter()
        .find(|f| f.to_string_lossy().ends_with(suffix))
        .unwrap_or_else(|| panic!("no file ending {suffix} in {files:?}"))
        .clone()
}

/// A glb's JSON chunk.
fn glb_json(bytes: &[u8]) -> Value {
    assert_eq!(&bytes[0..4], b"glTF");
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    serde_json::from_slice(&bytes[20..20 + len]).unwrap()
}

#[test]
fn extract_methods_are_listed() {
    let t = Temp::new("extract-list");
    let (mut api, mut app) = open(&t, sound_map());
    let list = call(&mut api, &mut app, m::METHODS, json!({}));
    for name in [m::EXTRACT_PLAN, m::EXTRACT_RUN] {
        assert!(list.as_array().unwrap().iter().any(|r| r["name"] == name), "{name} is not listed");
    }
}

#[test]
fn a_biped_extracts_as_a_skinned_glb_with_its_clip_and_an_obj() {
    let t = Temp::new("extract-biped");
    let (mut api, mut app) = open(&t, anim_map_with(true, false));
    let out = t.path("out");
    let r = call(
        &mut api,
        &mut app,
        m::EXTRACT_RUN,
        json!({"tags": [BIPED], "out": out.display().to_string(), "options": {"animations": ["combat:idle"], "obj": true}}),
    );
    assert_eq!(r["failed"], 0, "{r}");
    let files = written(&r);
    let glb = ending(&files, "stickman.glb");
    assert!(glb.starts_with(&out), "{glb:?} is under the folder asked for");
    let bytes = std::fs::read(&glb).unwrap();
    assert!(::content::disc_mark::holds(&bytes), "it says it is the disc's");
    let doc = glb_json(&bytes);
    // The two nodes are the skin's joints, named from the render model.
    let names: Vec<&str> = doc["nodes"].as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).collect();
    assert!(names.contains(&"joint_body") && names.contains(&"joint_arm"), "{names:?}");
    assert_eq!(doc["skins"][0]["joints"].as_array().unwrap().len(), 2);
    assert_eq!(doc["meshes"][0]["name"], "stickman");
    // The clip: three frames on the time line.
    assert_eq!(doc["animations"][0]["name"], "combat:idle");
    let clip = anim_edit::read_gltf(&glb, 0).unwrap();
    assert_eq!(clip.clip.frames(), 3);
    // A rest transform for each of the file's nodes, the joints among them.
    assert_eq!(clip.rest.len(), doc["nodes"].as_array().unwrap().len());
    let clip_nodes: Vec<&str> = clip.clip.nodes().iter().filter_map(|n| n.name.as_deref()).collect();
    assert!(clip_nodes.contains(&"joint_body") && clip_nodes.contains(&"joint_arm"), "{clip_nodes:?}");
    // Two quads, two triangles each; metres and Y up: the arm's far end
    // (x = 1.6 world units) is at 1.6 * 3.048 m.
    let scene = structure_import::gltf::read(&bytes, None).unwrap();
    assert_eq!(scene.triangles(), 4);
    let far = scene.meshes.iter().flat_map(|m| &m.positions).map(|p| p[0]).fold(f32::MIN, f32::max);
    assert!((far - 1.6 * 3.048).abs() < 1e-3, "{far}");
    // The OBJ beside it has the same triangles.
    let obj = std::fs::read_to_string(ending(&files, "stickman.obj")).unwrap();
    assert!(::content::disc_mark::holds(obj.as_bytes()), "it says it is the disc's too");
    let brought = structure_import::model::keep(&ending(&files, "stickman.obj"), &Default::default()).unwrap();
    assert!(::content::disc_mark::holds(&brought), "and so does a model brought in from it");
    assert_eq!(obj.lines().filter(|l| l.starts_with("f ")).count(), 4);
    assert!(obj.contains("mtllib stickman.mtl"));
    ending(&files, "stickman.mtl");
    ending(&files, "stickman.materials.json");
}

#[test]
fn world_units_and_z_up_keep_the_game_frame() {
    let t = Temp::new("extract-frame");
    let (mut api, mut app) = open(&t, anim_map_with(true, false));
    let out = t.path("out");
    let r = call(
        &mut api,
        &mut app,
        m::EXTRACT_RUN,
        json!({"tags": [BIPED], "out": out.display().to_string(), "options": {"up": "z", "units": "world", "skeleton": false}}),
    );
    let bytes = std::fs::read(ending(&written(&r), "stickman.glb")).unwrap();
    let doc = glb_json(&bytes);
    assert!(doc.get("skins").is_none(), "no skeleton asked for");
    let scene = structure_import::gltf::read(&bytes, None).unwrap();
    let far = scene.meshes.iter().flat_map(|m| &m.positions).map(|p| p[0]).fold(f32::MIN, f32::max);
    assert!((far - 1.6).abs() < 1e-4, "{far}");
}

#[test]
fn each_permutation_plans_a_glb_of_its_own_and_plan_writes_nothing() {
    let t = Temp::new("extract-perms");
    let (mut api, mut app) = open(&t, anim_map_with(true, true));
    let out = t.path("out");
    let plan = call(
        &mut api,
        &mut app,
        m::EXTRACT_PLAN,
        json!({"tags": [BIPED], "out": out.display().to_string(), "options": {"permutations": "each", "variant_files": "separate", "materials": false}}),
    );
    let files: Vec<&str> = plan["items"][0]["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    assert!(files.iter().any(|f| f.ends_with("stickman.one.base.glb")), "{files:?}");
    assert!(files.iter().any(|f| f.ends_with("stickman.one.torso.glb")), "{files:?}");
    assert!(!out.exists(), "a plan writes nothing");
    let r = call(
        &mut api,
        &mut app,
        m::EXTRACT_RUN,
        json!({"tags": [BIPED], "out": out.display().to_string(), "options": {"permutations": "each", "variant_files": "separate", "materials": false}}),
    );
    let written = written(&r);
    let torso = structure_import::gltf::read(&std::fs::read(ending(&written, "stickman.one.torso.glb")).unwrap(), None).unwrap();
    // `torso` is the body box alone.
    assert_eq!(torso.triangles(), 2);
}

#[test]
fn a_sound_extracts_as_wav_and_flac_with_its_sidecar() {
    let t = Temp::new("extract-sound");
    let (mut api, mut app) = open(&t, sound_map());
    let out = t.path("out");
    let r = call(
        &mut api,
        &mut app,
        m::EXTRACT_RUN,
        json!({"tags": [SOUND], "out": out.display().to_string(), "options": {"flac": true}, "show": true}),
    );
    assert_eq!(app.extract_result_root(), Some(out.as_path()));
    assert_eq!(app.extract.picked.len(), 1);
    assert!(app.extract.options.flac);
    assert_eq!(app.extract.show_written.as_ref(), Some(&app.extract.picked));
    assert_eq!(r["failed"], 0, "{r}");
    let files = written(&r);
    // 600 ADPCM blocks of 64 frames, mono 22.05 kHz.
    let wave = ::sound_edit::Wave::from_wav(&std::fs::read(ending(&files, "blaster.r0.p0.wav")).unwrap()).unwrap();
    assert_eq!((wave.channels, wave.rate, wave.pcm.len()), (1, 22_050, 38_400));
    let flac = std::fs::read(ending(&files, "blaster.r0.p0.flac")).unwrap();
    assert_eq!(&flac[0..4], b"fLaC");
    let side: Value = serde_json::from_slice(&std::fs::read(ending(&files, "blaster.sound.json")).unwrap()).unwrap();
    assert_eq!(side["permutations"][0]["frames"], 38_400, "{side}");
}

#[test]
fn a_permutations_import_name_is_in_its_file_name_and_the_sidecar() {
    let t = Temp::new("extract-sound-names");
    let (mut api, mut app) = open(&t, crate::api::sound::tests::named_sound_map());
    let ask = json!({"tags": [SOUND], "out": t.path("out").display().to_string()});
    let plan = call(&mut api, &mut app, m::EXTRACT_PLAN, ask.clone());
    // The name's colon is one no file system need take.
    assert!(plan.to_string().contains("blaster.r0.p0.fire_1.wav"), "{plan}");
    let files = written(&call(&mut api, &mut app, m::EXTRACT_RUN, ask));
    ending(&files, "blaster.r0.p0.fire_1.wav");
    let side: Value = serde_json::from_slice(&std::fs::read(ending(&files, "blaster.sound.json")).unwrap()).unwrap();
    let row = &side["permutations"][0];
    assert_eq!((row["range_name"].clone(), row["name"].clone()), (json!("default"), json!("fire:1")));
}

#[test]
fn a_bitmap_extracts_as_png_and_dds() {
    let t = Temp::new("extract-bitmap");
    let mut app = app(&t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    let out = t.path("out");
    let r = call(
        &mut api,
        &mut app,
        m::EXTRACT_RUN,
        json!({"tags": [r"bitm:levels\test\bitmaps\floor"], "out": out.display().to_string(), "options": {"dds": true}}),
    );
    assert_eq!(r["failed"], 0, "{r}");
    let files = written(&r);
    let (w, h, rgba) = bitmap_edit::decode_png(&std::fs::read(ending(&files, "floor.png")).unwrap()).unwrap();
    assert_eq!((w, h), (4, 4));
    assert_eq!(&rgba[..4], &[200, 60, 20, 255]);
    let dds = std::fs::read(ending(&files, "floor.dds")).unwrap();
    assert_eq!(&dds[0..4], b"DDS ");
    assert_eq!(u32::from_le_bytes(dds[12..16].try_into().unwrap()), 4, "height");
    // BGRA: blue first.
    assert_eq!(&dds[128..132], &[20, 60, 200, 255]);
    ending(&files, "floor.bitmap.json");
}

/// The invented textured level's floor is 4 by 4 world units.
#[test]
fn a_structure_extracts_as_a_glb_with_its_collision_and_an_obj() {
    let t = Temp::new("extract-structure");
    let (mut api, mut app) = open(&t, scenario_edit::fixture::fixture_with_textured_level_whole());
    let out = t.path("out").display().to_string();
    let ask = |options: Value| json!({"kinds": ["structure"], "out": out, "options": options});
    let options = json!({"obj": true, "collision": true, "up": "z", "units": "world"});
    let plan = call(&mut api, &mut app, m::EXTRACT_PLAN, ask(options.clone()));
    assert_eq!(plan["files"], 3, "{plan}");
    assert!(!t.path("out").exists(), "a plan writes nothing");
    let r = call(&mut api, &mut app, m::EXTRACT_RUN, ask(options));
    assert_eq!((&r["failed"], &r["files"]), (&json!(0), &json!(3)), "{r}");
    let files = written(&r);
    let read = |path: PathBuf| structure_import::gltf::read(&std::fs::read(path).unwrap(), None).unwrap();
    assert!(::content::disc_mark::holds(&std::fs::read(ending(&files, ".glb")).unwrap()));
    let scene = read(ending(&files, ".glb"));
    let floor = scene.meshes.iter().find(|m| m.name == "cluster_0").expect("the cluster's mesh");
    assert_eq!(floor.triangles.len(), 2);
    assert!(floor.positions.contains(&[4.0, 4.0, 0.0]), "{:?}", floor.positions);
    assert!(scene.meshes.iter().any(|m| m.name == "collision"), "the collision asked for");
    let obj = std::fs::read_to_string(ending(&files, ".obj")).unwrap();
    assert!(::content::disc_mark::holds(obj.as_bytes()));
    assert_eq!(obj.lines().filter(|l| l.starts_with("f ")).count(), scene.triangles());
    assert!(obj.contains("o cluster_0") && obj.contains("v 4 4 0"), "{obj}");
    ending(&files, ".mtl");

    // glTF's own frame and metres, the drawn meshes alone, no pictures.
    let r = call(&mut api, &mut app, m::EXTRACT_RUN, ask(json!({"materials": false})));
    let files = written(&r);
    let glb = ending(&files, ".glb");
    assert_eq!(files.len(), 1);
    assert!(glb_json(&std::fs::read(&glb).unwrap()).get("images").is_none(), "no pictures asked for");
    let scene = read(glb);
    assert!(scene.meshes.iter().all(|m| m.name != "collision" && m.name != "portals"));
    let far = scene.meshes.iter().flat_map(|m| &m.positions).map(|p| p[2]).fold(f32::MAX, f32::min);
    assert!((far + 4.0 * 3.048).abs() < 1e-3, "the game's +Y is glTF's -Z: {far}");
}

/// The window's run: the frame that starts a structure does not wait for
/// it, and its row is there once the thread is done.
#[test]
fn a_structure_is_written_off_the_frame() {
    let t = Temp::new("extract-structure-thread");
    let (_, mut app) = open(&t, scenario_edit::fixture::fixture_with_textured_bsp());
    let tags: Vec<_> = app
        .extract_candidates()
        .into_iter()
        .filter(|i| i.kind == crate::app::extract::Kind::Structure)
        .map(|i| i.tag)
        .collect();
    assert_eq!(app.extract_start(&tags, t.path("out"), Default::default()), Ok(1));
    app.extract_tick();
    assert!(app.extract.job.as_ref().is_some_and(|j| j.results.is_empty()), "the frame did not wait");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.extract.job.is_some() {
        assert!(std::time::Instant::now() < until, "the structure never came");
        std::thread::sleep(std::time::Duration::from_millis(2));
        app.extract_tick();
    }
    let row = &app.extract.last[0];
    assert_eq!((row.error.as_deref(), row.files.len()), (None, 1));
    assert!(row.files[0].is_file());
}

#[test]
fn the_scenario_writes_its_placements() {
    let t = Temp::new("extract-scenario");
    let mut app = app(&t);
    let mut api = Api::new();
    let out = t.path("out");
    let r = call(
        &mut api,
        &mut app,
        m::EXTRACT_RUN,
        json!({"kinds": ["scenario"], "out": out.display().to_string()}),
    );
    assert_eq!(r["failed"], 0, "{r}");
    let v: Value = serde_json::from_slice(&std::fs::read(ending(&written(&r), ".placements.json")).unwrap()).unwrap();
    assert!(v["blocks"]["scenery"].is_array(), "{v}");
}

#[test]
fn unknown_options_and_kinds_are_refused_by_name() {
    let t = Temp::new("extract-refuse");
    let (mut api, mut app) = open(&t, sound_map());
    let e = api.call(&mut app, m::EXTRACT_PLAN, json!({"options": {"wav": true}})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("wav") && e.message.contains("flac"), "{}", e.message);
    let e = api.call(&mut app, m::EXTRACT_PLAN, json!({"kinds": ["meshes"]})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

/// `h2 studio extract` over the folder the sound map is in: the plan names
/// the files the run then writes, and a map that is not there is refused.
#[test]
fn the_command_line_plans_and_writes_a_folders_map() {
    use studio_proto::extract::{parse, print};
    let t = Temp::new("extract-command");
    let (_, mut app) = open(&t, sound_map());
    let out = t.path("out").display().to_string();
    let folder = t.0.display().to_string();
    let ask = |map: &str, more: &[&str]| {
        let mut args = vec![map, "--folder", &folder, "--tag", SOUND, "--out", &out, "--option", "flac"];
        args.extend(more);
        parse(&args.into_iter().map(str::to_owned).collect::<Vec<_>>()).unwrap().unwrap()
    };
    let plan = ask("example", &["--plan"]);
    let planned = print(&plan, &crate::extract_cli::answer(&mut app, &plan).unwrap());
    assert!(!t.path("out").exists(), "a plan writes nothing");
    let run = ask("example", &[]);
    let wrote = print(&run, &crate::extract_cli::answer(&mut app, &run).unwrap());
    assert!(!wrote.failed, "{wrote:?}");
    let sorted = |text: &str| text.lines().map(str::to_owned).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(sorted(&wrote.out), sorted(&planned.out), "the plan named the files");
    let files: Vec<PathBuf> = wrote.out.lines().map(PathBuf::from).collect();
    for suffix in [".wav", ".flac", ".sound.json"] {
        assert!(ending(&files, suffix).is_file());
    }
    let gone = ask("nowhere", &[]);
    let e = crate::extract_cli::answer(&mut app, &gone).unwrap_err().to_string();
    assert!(e.contains("nowhere"), "{e}");
}
