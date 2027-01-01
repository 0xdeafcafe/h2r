//! An invented film: one scene at `fl_gate` with a guard and a gate, in
//! three shots. The gate is hidden in the second and third, and the guard
//! comes back.

use h1_store::Refs;
use h3_convert::faces::Spoken;
use h3_map::campaign::films::{Actor, Camera, Film, Scene, Shot, Speech};
use h3_map::mouth::Mouth;
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use super::*;
use crate::blocks::{at, half, name_in, put_rows, split};
use crate::films::{Cast, Films, Sound, said_over, stage};

const FILMING: &[(&str, &str, &[&str])] = &[
    ("camera_set_animation_relative", "void", &["animation_graph", "string_id", "unit", "cutscene_flag"]),
    ("camera_set_field_of_view", "void", &["real", "short"]),
    ("scenery_animation_start_relative", "void", &["scenery", "animation_graph", "string_id", "object"]),
    ("object_create_anew", "void", &["object_name"]),
    ("object_destroy", "void", &["object"]),
    ("object_hide", "void", &["object", "boolean"]),
    ("sound_impulse_start", "void", &["sound", "object", "real"]),
    ("texture_camera_set_object_marker", "void", &["object", "string_id", "real"]),
    ("texture_camera_off", "void", &[]),
    ("pvs_set_object", "void", &["object"]),
    ("pvs_clear", "void", &[]),
];

fn key(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), format!(r"halo3\{path}"))
}

fn films() -> Films {
    let camera = Camera { field_of_view: 60.0, ..Camera::default() };
    let shot = Shot { cameras: vec![camera; 2], ..Shot::default() };
    let line = Speech { sound: Some(TagId(7)), scale: 1.0, ..Speech::default() };
    let first = Shot { speech: vec![line], ..shot.clone() };
    let actor = |name: &str| Actor { name: name.into(), ..Actor::default() };
    let scene = Scene {
        anchor: "fl_gate".into(),
        actors: vec![actor("guard"), actor("gate")],
        shots: vec![first, shot.clone(), shot],
        ..Scene::default()
    };
    let cast = |object: &str| Cast { object: key(b"scen", object), graph: Some(key(b"jmad", r"films\moves")) };
    Films {
        all: vec![Some(Film { path: r"invented\film".into(), scenes: vec![scene], ..Film::default() })],
        cast: BTreeMap::from([((0, 0, 0), cast(r"films\guard")), ((0, 0, 1), cast(r"films\gate"))]),
        sounds: BTreeMap::from([(7, Sound { path: r"invented\halt".into(), is_loop: false, seconds: 1.0 })]),
        ..Films::default()
    }
}

fn of_scene() -> Expr {
    call("cinematic_tag_reference_get_scene", "cinematic_scene", vec![short(0), short(0)])
}

fn who(name: &str) -> Expr {
    call("cinematic_object_get_scenery", "scenery", vec![named("string", name)])
}

fn plays(actor: i16, name: &str, clip: &str) -> Expr {
    let call = "cinematic_scripting_create_and_animate_cinematic_object";
    void(call, vec![short(0), short(0), short(actor), who(name), named("string_id", clip), boolean(true)])
}

fn hides(name: &str) -> Expr {
    void("object_hide", vec![who(name), boolean(true)])
}

/// A shot's script, with every call numbered as on the disc.
fn shot(i: i16, then: Vec<Expr>) -> Source {
    let camera = void("camera_set_cinematic_scene", vec![of_scene(), short(i), named("string_id", "fl_gate")]);
    let mut all = script("static", &format!("shot_{i}"), begin([camera].into_iter().chain(then).collect()));
    fn number(e: &mut Expr, next: &mut u32) {
        *next += 1;
        e.id = TagId(*next);
        e.args.iter_mut().for_each(|a| number(a, next));
    }
    number(&mut all.root, &mut (1000 * i as u32));
    all
}

fn filmed(films: Films) -> (BTreeMap<String, String>, Block) {
    let line = void("cinematic_scripting_start_dialogue", vec![short(0), short(0), short(0), short(0), who("guard")]);
    let gone = void("cinematic_scripting_destroy_object", vec![short(0), short(0), short(0), who("guard")]);
    let scripts = vec![
        shot(0, vec![plays(0, "guard", "walks"), plays(1, "gate", "opens"), line, void("sleep", vec![short(30)])]),
        shot(1, vec![hides("guard"), hides("gate"), void("sleep", vec![short(20)])]),
        shot(2, vec![plays(0, "guard", "stops"), hides("gate"), gone]),
    ];
    let program = Program { scripts, globals: Vec::new() };
    let halo2 = halo2_with(FILMING);
    let mut names = names();
    names.flags = vec!["fl_gate".into()];
    names.films = films;
    names.written.extend([
        key(b"scen", r"objects\cinematics\cinematic_anchor\cinematic_anchor"),
        key(b"jmad", r"films\invented\film"),
        key(b"jmad", r"films\invented\film@screens"),
        key(b"jmad", r"films\moves"),
        key(b"snd!", r"invented\halt"),
    ]);
    let mut root = Block::zeroed(0x400);
    let mut flag = Block::zeroed(at::FLAGS.1);
    flag.put_f32(0x24, 4.0);
    put_rows(&mut root, at::FLAGS, vec![flag]);
    put_rows(&mut root, at::OBJECT_NAMES, names.objects.iter().map(|_| Block::zeroed(at::OBJECT_NAMES.1)).collect());
    let mut losses = Losses::default();
    stage(&mut root, &mut Refs::new(), &program, &mut names, &mut losses);
    let definitions = Translator::new(&program, &halo2, &names, Zones::default()).translate();
    compile(&definitions, &names, &halo2, &mut losses).unwrap();
    assert!(losses.is_empty(), "{:?}", losses.lines());
    (definitions.into_iter().map(|d| (d.name, d.text.trim_end().to_owned())).collect(), root)
}

#[test]
fn a_shot_is_a_camera_and_everyone_s_clip_from_the_anchor() {
    let (texts, _) = filmed(films());
    let first = &texts["shot_0"];
    let camera = r#"(camera_set_animation_relative "films\\invented\\film" "scene_0_shot_0" "none" "fl_gate")"#;
    let in_order = [
        camera,
        "(camera_set_field_of_view 60.0 0)",
        r#"(object_create_anew "h3_film_0")"#,
        r#"(object_create_anew "h3_film_1")"#,
        r#"(scenery_animation_start_relative "h3_film_1" "films\\moves" "walks" "h3_film_0")"#,
        r#"(object_create_anew "h3_film_2")"#,
        r#"(scenery_animation_start_relative "h3_film_2" "films\\moves" "opens" "h3_film_0")"#,
        r#"(sound_impulse_start "invented\\halt" "h3_film_1" 1.0)"#,
        "(sleep 30)",
    ];
    let places: Vec<_> =
        in_order.iter().map(|s| first.find(s).unwrap_or_else(|| panic!("no {s} in {first}"))).collect();
    assert!(places.is_sorted(), "{first}");
}

#[test]
fn an_actor_is_hidden_once_and_shown_when_he_is_back() {
    let (texts, _) = filmed(films());
    assert!(texts["shot_1"].contains(r#"(object_hide "h3_film_2" true)"#), "{}", texts["shot_1"]);
    let last = &texts["shot_2"];
    assert!(last.contains(r#"(object_hide "h3_film_1" false)"#), "{last}");
    assert!(!last.contains("h3_film_2") && !last.contains("object_create"), "the gate is hidden already: {last}");
    assert!(last.contains(r#"(object_destroy "h3_film_1")"#), "{last}");
}

#[test]
fn each_actor_is_scenery_only_a_script_makes() {
    let (_, root) = filmed(films());
    let placed = split(&root, at::SCENERY);
    assert_eq!((placed.len(), split(&root, at::SCENERY_PALETTE).len()), (3, 3));
    let all = split(&root, at::OBJECT_NAMES);
    for (i, row) in placed.iter().enumerate() {
        let name = &all[usize::from(half(row, 2))];
        assert_eq!(name_in(name, 0), format!("h3_film_{i}"));
        assert_eq!((half(name, 0x20), usize::from(half(name, 0x22))), (6, i));
        assert_eq!((half(row, 4), &row.bytes[8..12]), (1, &4.0f32.to_le_bytes()[..]), "it stands at the flag");
    }
}

#[test]
fn a_film_that_can_t_be_read_is_skipped() {
    let (texts, root) = filmed(Films { all: vec![None], ..Films::default() });
    assert!(texts.keys().all(|name| !name.starts_with("shot_")), "{texts:?}");
    assert!(split(&root, at::SCENERY).is_empty());
}

/// The screens have a camera of their own in the first and the last shot.
#[test]
fn a_film_s_screens_show_what_their_own_camera_sees() {
    let mut films = films();
    let camera = Cast { object: key(b"scen", r"films\camera"), graph: Some(key(b"jmad", r"films\invented\film@screens")) };
    films.screens.insert(0, camera);
    let screen = Camera { field_of_view: 40.0, ..Camera::default() };
    let shots = &mut films.all[0].as_mut().unwrap().scenes[0].shots;
    shots[0].screen = vec![screen; 2];
    shots[2].screen = vec![screen; 2];
    let (texts, _) = filmed(films);
    let aim = r#"(texture_camera_set_object_marker "h3_film_3" "marker" 40.0)"#;
    let on = |shot: usize| {
        format!(
            r#"(object_create_anew "h3_film_3") (scenery_animation_start_relative "h3_film_3" "films\\invented\\film@screens" "scene_0_shot_{shot}" "h3_film_0") (set h3_screen 1) (pvs_set_object "h3_film_3") {aim}"#
        )
    };
    let first = &texts["shot_0"];
    let anchor = first.find(r#"(object_create_anew "h3_film_0")"#).unwrap();
    assert!(first.find(&on(0)).is_some_and(|at| at > anchor), "{first}");
    assert!(texts["shot_2"].contains(&on(2)), "{}", texts["shot_2"]);
    let off = "(if (> h3_screen 0) (pvs_clear)) (set h3_screen 0) (texture_camera_off)";
    assert!(texts["shot_1"].contains(off), "{}", texts["shot_1"]);
    assert_eq!(texts["h3_screens"], format!("(script continuous h3_screens (if (= h3_screen 1) {aim}))"));
}

#[test]
fn a_line_goes_on_over_the_clips_of_the_shots_after_it() {
    let mut films = films();
    let scene = &mut films.all[0].as_mut().unwrap().scenes[0];
    scene.actors.iter_mut().for_each(|a| a.graph = Some(TagId(3)));
    let line = |sound, frame| Speech { sound: Some(TagId(sound)), frame, speaker: "Guard".into(), ..Speech::default() };
    scene.shots[0].speech = vec![line(7, 1), line(8, 0)];
    let scripts = vec![
        shot(0, vec![plays(0, "guard", "walks"), plays(1, "gate", "opens")]),
        shot(2, vec![plays(0, "guard", "stops")]),
    ];
    let program = Program { scripts, globals: Vec::new() };
    let long = Mouth { curve: vec![200; 30], face: None };
    let short = Mouth { curve: vec![200; 3], face: None };
    let said = said_over(&films, &program, &mut |id| Some(if id == TagId(7) { long.clone() } else { short.clone() }));
    let over = |clip: &str| said.get(&(TagId(3), clip.to_owned())).cloned().unwrap_or_default();
    let spoken = |tick, mouth: &Mouth| Spoken { tick, mouth: mouth.clone() };
    assert_eq!(over("walks"), [spoken(1, &long), spoken(0, &short)]);
    assert_eq!(over("stops"), [spoken(-3, &long)], "two shots of two ticks are over, and the short line with them");
    assert!(over("opens").is_empty(), "the gate says nothing");
}
