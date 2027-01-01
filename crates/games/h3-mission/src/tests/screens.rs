//! Invented scripts that aim a camera for a screen.

use super::*;

const CAMERA: &[(&str, &str, &[&str])] = &[
    ("texture_camera_set_object_marker", "void", &["object", "string_id", "real"]),
    ("texture_camera_off", "void", &[]),
    ("pvs_set_object", "void", &["object"]),
    ("pvs_clear", "void", &[]),
];

fn texts(scripts: Vec<Source>) -> BTreeMap<String, String> {
    let program = Program { scripts, globals: Vec::new() };
    let (halo2, names) = (halo2_with(CAMERA), names());
    let definitions = Translator::new(&program, &halo2, &names, Zones::default()).translate();
    let mut losses = Losses::default();
    compile(&definitions, &names, &halo2, &mut losses).unwrap();
    assert!(losses.is_empty(), "{:?}", losses.lines());
    definitions.into_iter().map(|d| (d.name, d.text.trim_end().to_owned())).collect()
}

fn aims(object: &str) -> Expr {
    void("texture_camera_set_object_marker", vec![named("object", object), named("string_id", "marker"), real(40.0)])
}

fn aimed(object: &str) -> String {
    format!("(texture_camera_set_object_marker \"{object}\" \"marker\" 40.0)")
}

#[test]
fn a_screen_s_camera_is_aimed_every_tick_until_it_is_off() {
    let on = void("texture_camera_on", vec![]);
    let off = || void("texture_camera_off", vec![]);
    let texts = texts(vec![
        script("dormant", "first", begin(vec![on, void("sleep", vec![short(1)]), aims("crate_a")])),
        script("dormant", "second", begin(vec![aims("crate_b"), void("sleep", vec![short(30)]), aims("crate_a"), off()])),
    ]);
    let (a, b) = (aimed("crate_a"), aimed("crate_b"));
    assert_eq!(
        texts["first"],
        format!("(script dormant first (begin (sleep 1) (set h3_screen 1) (pvs_set_object \"crate_a\") {a}))")
    );
    assert!(texts["second"].ends_with(&format!(
        "(set h3_screen 1) (pvs_set_object \"crate_a\") {a} (if (> h3_screen 0) (pvs_clear)) (set h3_screen 0) (texture_camera_off)))"
    )));
    assert_eq!(
        texts["h3_screens"],
        format!("(script continuous h3_screens (begin (if (= h3_screen 1) {a}) (if (= h3_screen 2) {b})))")
    );
    assert_eq!(texts["h3_screen"], "(global \"short\" h3_screen 0)");
}

#[test]
fn a_camera_on_what_the_level_does_not_have_is_left_out() {
    let visor = call("cinematic_object_get", "object", vec![named("string", "cin_guard")]);
    let drop = void("texture_camera_set_object_marker", vec![visor, named("string_id", "drop"), real(110.0)]);
    let all = begin(vec![aims("nowhere"), drop, void("game_save", vec![])]);
    let texts = texts(vec![script("dormant", "main", all)]);
    assert_eq!(texts["main"], "(script dormant main (game_save))");
    assert!(!texts.keys().any(|name| name.starts_with("h3_screen")), "{texts:?}");
}
