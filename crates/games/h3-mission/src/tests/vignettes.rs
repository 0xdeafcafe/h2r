//! The scenes, on invented squads: `sq_lone` has two bodies.

use super::*;

pub(super) const STEERING: &[(&str, &str, &[&str])] = &[
    ("cs_queue_command_script", "void", &["ai", "ai_command_script"]),
    ("cs_command_script_queued", "boolean", &["ai", "ai_command_script"]),
    ("ai_actors", "object_list", &["ai"]),
    ("object_get_ai", "ai", &["object"]),
    ("objects_distance_to_object", "real", &["object_list", "object"]),
    ("cs_face_player", "void", &["boolean"]),
    ("cs_enable_moving", "void", &["boolean"]),
    ("cs_abort_on_damage", "void", &["boolean"]),
    ("cs_teleport", "void", &["point reference", "point reference"]),
    ("ai_get_unit", "unit", &["ai"]),
    ("custom_animation_loop", "void", &["unit", "animation_graph", "string_id", "boolean"]),
    ("cs_custom_animation", "void", &["animation_graph", "string_id", "real", "boolean"]),
];

/// Each definition's text, all of them compiled.
fn played(scripts: Vec<Source>) -> BTreeMap<String, String> {
    let program = Program { scripts, globals: vec![value("guide", named("ai", "none"))] };
    let halo2 = halo2_with(STEERING);
    let mut names = names();
    names.written.insert(tags::repo::TagKey::new(map::FourCC(*b"jmad"), r"halo3\invented\wave"));
    let definitions = Translator::new(&program, &halo2, &names, Zones::default()).translate();
    let commands = definitions.iter().filter(|d| d.kind.is_some()).enumerate();
    let commands = commands.filter(|(_, d)| d.kind == Some("command_script"));
    names.command_scripts = commands.map(|(i, d)| (d.name.clone(), i as u32)).collect();
    let mut losses = Losses::default();
    compile(&definitions, &names, &halo2, &mut losses).unwrap();
    assert!(losses.is_empty(), "{:?}", losses.lines());
    definitions.into_iter().map(|d| (d.name, d.text.trim_end().to_owned())).collect()
}

/// A scene that casts one of `sq_lone` as the guide, and what it does then.
fn scene(then: Vec<Expr>) -> Source {
    let line = named("string_id", "line_a");
    let cast = void("vs_cast", vec![named("ai", "sq_lone"), boolean(true), short(10), line]);
    let guide = void("set", vec![guide(), call("vs_role", "ai", vec![short(1)])]);
    script("dormant", "meet", begin([cast, guide].into_iter().chain(then).collect()))
}

fn guide() -> Expr {
    global(0, "guide", "ai")
}

fn ledge() -> Expr {
    named("point_reference", "ps_ledge/p0")
}

fn tell(name: &str, said: Vec<Expr>) -> Expr {
    void(name, std::iter::once(guide()).chain(said).collect())
}

/// The names of the generated scripts a text runs, in order.
fn run(text: &str) -> Vec<&str> {
    let runs = text.split("(cs_run_command_script guide \"").skip(1);
    runs.map(|rest| rest.split('"').next().unwrap()).collect()
}

fn body<'a>(out: &'a BTreeMap<String, String>, name: &str) -> &'a str {
    let head = format!("(script command_script {name} ");
    out[name].strip_prefix(&head).unwrap().strip_suffix(')').unwrap()
}

#[test]
fn a_scene_casts_an_actor_tells_him_and_waits() {
    let out = played(vec![scene(vec![
        tell("vs_enable_moving", vec![boolean(true)]),
        tell("vs_face_player", vec![boolean(true)]),
        tell("vs_go_to", vec![boolean(true), ledge()]),
        void("game_save", vec![]),
    ])]);
    assert_eq!(
        out["meet"],
        "(script dormant meet (begin (sleep_until (h3_vs_cast_0) 1 90) (h3_vs_take) (set guide h3_vs_role_1) \
         (if (cs_command_script_queued guide \"h3_vignette_0\") (begin \
         (cs_run_command_script guide \"h3_vs_do_2\") (cs_queue_command_script guide \"h3_vs_do_1\") \
         (cs_queue_command_script guide \"h3_vignette_0\"))) \
         (sleep_until (not (cs_command_script_queued guide \"h3_vs_do_2\")) 1 1800) (game_save) \
         (set h3_vs_scene \"h3_vignette_0\") (h3_vs_leave)))"
    );
    assert_eq!(body(&out, "h3_vs_do_2"), "(begin (cs_enable_moving true) (cs_face_player true) (cs_go_to \"ps_ledge/p0\"))");
    assert_eq!(body(&out, "h3_vs_do_1"), "(begin (cs_enable_moving true) (cs_face_player true) (sleep_forever))");
    assert!(!out.contains_key("h3_vs_do_0"), "what is replaced in the same tick is not written");
    assert_eq!(
        out["h3_vs_cast_0"],
        "(script static \"boolean\" h3_vs_cast_0 (begin (set h3_vs_from (ai_actors \"sq_lone\")) \
         (set h3_vs_scene \"h3_vignette_0\") (set h3_vs_rank 10) (set h3_vs_again false) (h3_vs_roles_1)))"
    );
}

#[test]
fn he_goes_on_his_way_under_a_new_setting_until_he_is_there() {
    let still = call("vs_running_atom", "boolean", vec![guide()]);
    let out = played(vec![scene(vec![
        tell("vs_go_to", vec![boolean(false), ledge()]),
        void("sleep", vec![short(10)]),
        tell("vs_face_player", vec![boolean(true)]),
        void("sleep_until", vec![call("not", "boolean", vec![still])]),
        tell("vs_face_player", vec![boolean(false)]),
    ])]);
    let runs: Vec<_> = run(&out["meet"]);
    assert_eq!(runs.len(), 3, "{}", out["meet"]);
    assert_eq!(body(&out, runs[0]), "(cs_go_to \"ps_ledge/p0\")");
    assert_eq!(body(&out, runs[1]), "(begin (cs_face_player true) (cs_go_to \"ps_ledge/p0\"))");
    assert_eq!(runs[2], "h3_vs_stand");
    let wait = format!("(sleep_until (not (cs_command_script_queued guide \"{}\")))", runs[1]);
    assert!(out["meet"].contains(&wait), "{}", out["meet"]);
}

#[test]
fn what_takes_no_time_is_waited_for_and_an_abort_is_for_everyone() {
    let wave = || vec![named("animation_graph", r"invented\wave"), named("string_id", "wave"), boolean(true)];
    let out = played(vec![scene(vec![
        void("vs_abort_on_damage", vec![boolean(true)]),
        tell("vs_teleport", vec![ledge(), ledge()]),
        tell("vs_custom_animation_loop", wave()),
        void("sleep", vec![short(60)]),
        tell("vs_abort_on_damage", vec![boolean(false)]),
        tell("vs_custom_animation", std::iter::once(boolean(true)).chain(wave()).collect()),
    ])]);
    let runs: Vec<_> = run(&out["meet"]);
    assert_eq!(runs.len(), 3, "{}", out["meet"]);
    let teleport = "(cs_teleport \"ps_ledge/p0\" \"ps_ledge/p0\")";
    assert_eq!(body(&out, runs[0]), format!("(begin (cs_abort_on_damage true) {teleport})"));
    assert!(out["meet"].contains(&format!("(sleep_until (not (cs_command_script_queued guide \"{}\")) 1 1800)", runs[0])));
    let graph = "\"invented\\\\wave\" \"wave\"";
    assert_eq!(
        body(&out, runs[1]),
        format!(
            "(begin (cs_abort_on_damage true) \
             (custom_animation_loop (ai_get_unit ai_current_actor) {graph} true) (sleep_forever))"
        )
    );
    assert_eq!(body(&out, runs[2]), format!("(begin (cs_abort_on_damage false) (cs_custom_animation {graph} 0.0 true))"));
}

#[test]
fn a_squad_s_name_reaches_the_ones_cast_from_it_and_takes_one_who_was_not() {
    let face = |who: Expr| void("vs_face_player", vec![who, boolean(true)]);
    let told = played(vec![scene(vec![face(named("ai", "sq_lone"))])]);
    assert_eq!(run(&told["meet"]), ["h3_vs_do_0"]);

    let other = played(vec![script("dormant", "meet", begin(vec![face(named("ai", "sq_pair"))]))]);
    assert_eq!(
        other["meet"],
        "(script dormant meet (begin (set h3_vs_one \"sq_pair\") (set h3_vs_scene \"h3_vignette_0\") \
         (set h3_vs_rank 0) (h3_vs_find) (cs_run_command_script \"sq_pair\" \"h3_vs_do_0\") \
         (cs_queue_command_script \"sq_pair\" h3_vs_scene) (set h3_vs_scene \"h3_vignette_0\") (h3_vs_leave)))"
    );
    let unknown = played(vec![script("dormant", "meet", begin(vec![face(guide())]))]);
    assert!(unknown["meet"].contains("(set h3_vs_one guide) (if (h3_vs_alive) (begin "), "{}", unknown["meet"]);
}

#[test]
fn a_scene_lets_go_when_it_says_so_and_when_it_is_put_to_sleep() {
    let release = scene(vec![void("vs_release", vec![guide()]), void("game_save", vec![])]);
    let stop = void("sleep_forever", vec![expr(Kind::Script(0), "meet", "script", vec![])]);
    let out = played(vec![release, script("dormant", "main", stop)]);
    let let_go = "(if (cs_command_script_queued guide \"h3_vignette_0\") (cs_run_command_script guide \"h3_vs_go\"))";
    assert!(out["meet"].contains(let_go), "{}", out["meet"]);
    assert_eq!(
        out["main"],
        "(script dormant main (begin (set h3_vs_scene \"h3_vignette_0\") (h3_vs_leave) (sleep_forever \"meet\")))"
    );
}

#[test]
fn a_mission_with_no_scenes_gets_none_of_their_scripts() {
    let out = played(vec![script("dormant", "main", void("game_save", vec![]))]);
    assert!(!out.keys().any(|name| name.starts_with("h3_v")));
}
