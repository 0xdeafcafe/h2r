//! The rules on invented scripts, and every mission of the player's disc.

use std::collections::{BTreeMap, BTreeSet};

use h3_map::TagId;
use h3_map::campaign::scripts::{Definition as Source, Expr, Kind, Program};
use hs::Learnt;
use hs::fixture::{Builtin, Exe};

use crate::cast::Cast;
use crate::compile::compile;
use crate::ground::{Point, PointSet, Points};
use crate::halo2::Halo2;
use crate::losses::Losses;
use crate::names::Names;
use crate::script::{Definition, Translator};
use crate::zones::Zones;

mod disc;
mod films;
mod lines;
mod screens;
mod tasks;
mod vignettes;

/// Halo 2's value types, by index: the language's own, not a game's file.
const TYPES: [&str; 62] = [
    "unparsed", "special form", "function name", "passthrough", "void", "boolean", "real", "short", "long",
    "string", "script", "string_id", "unit_seat_mapping", "trigger_volume", "cutscene_flag",
    "cutscene_camera_point", "cutscene_title", "cutscene_recording", "device_group", "ai", "ai_command_list",
    "ai_command_script", "ai_behavior", "ai_orders", "starting_profile", "conversation", "structure_bsp",
    "navpoint", "point reference", "style", "hud_message", "object_list", "sound", "effect", "damage",
    "looping_sound", "animation_graph", "damage_effect", "object_definition", "bitmap", "shader", "render model",
    "structure definition", "lightmap definition", "game_difficulty", "team", "actor_type", "hud_corner",
    "model_state", "network_event", "object", "unit", "vehicle", "weapon", "device", "scenery", "object_name",
    "unit_name", "vehicle_name", "weapon_name", "device_name", "scenery_name",
];

fn type_index(name: &str) -> u16 {
    TYPES.iter().position(|t| *t == name).unwrap() as u16
}

/// An executable with a handful of builtins, each where these tests put it.
fn halo2() -> Halo2 {
    halo2_with(&[])
}

/// The same with some builtins more.
fn halo2_with(also: &[(&'static str, &str, &[&str])]) -> Halo2 {
    const SPECIAL: &[(&str, &str)] = &[
        ("begin", "passthrough"), ("begin_random", "passthrough"), ("if", "passthrough"), ("set", "passthrough"),
        ("and", "boolean"), ("or", "boolean"), ("*", "real"), ("-", "real"), ("=", "boolean"), (">", "boolean"),
        (">=", "boolean"), ("<=", "boolean"), ("sleep", "void"), ("sleep_forever", "void"),
        ("sleep_until", "void"), ("wake", "void"), ("unit", "unit"),
    ];
    const FIXED: &[(&str, &str, &[&str])] = &[
        ("not", "boolean", &["boolean"]),
        ("players", "object_list", &[]),
        ("list_count", "short", &["object_list"]),
        ("list_get", "object", &["object_list", "short"]),
        ("volume_test_objects", "boolean", &["trigger_volume", "object_list"]),
        ("volume_test_object", "boolean", &["trigger_volume", "object"]),
        ("ai_place", "void", &["ai"]),
        ("ai_place", "void", &["ai", "short"]),
        ("ai_living_count", "short", &["ai"]),
        ("ai_get_object", "object", &["ai"]),
        ("cs_run_command_script", "void", &["ai", "ai_command_script"]),
        ("cs_go_to", "void", &["point reference"]),
        ("cs_go_to", "void", &["point reference", "real"]),
        ("game_save", "void", &[]),
        ("game_difficulty_get", "game_difficulty", &[]),
        ("fade_in", "void", &["real", "real", "real", "short"]),
        ("object_create", "void", &["object_name"]),
        ("object_set_function_variable", "void", &["object", "string_id", "real", "real"]),
        ("effect_new", "void", &["effect", "cutscene_flag"]),
        ("random_range", "short", &["short", "short"]),
        ("structure_bsp_index", "short", &[]),
        ("switch_bsp", "void", &["short"]),
        ("ai_set_orders", "void", &["ai", "ai_orders"]),
        ("ai_spawn_count", "short", &["ai"]),
        ("ai_combat_status", "short", &["ai"]),
    ];
    // After the rest, which some tests know by their place.
    const MORE: &[(&str, &str)] = &[("+", "real"), ("<", "boolean"), ("min", "real")];
    let special = |&(name, returns): &(&'static str, &str)| {
        (name, Builtin { returns: type_index(returns), flags: 2, parameters: Vec::new(), usage: None })
    };
    let fixed = |&(name, returns, parameters): &(&'static str, &str, &[&str])| {
        let parameters = parameters.iter().map(|p| type_index(p)).collect();
        (name, Builtin { returns: type_index(returns), flags: 0, parameters, usage: None })
    };
    let first = SPECIAL.iter().map(special).chain(FIXED.iter().map(fixed));
    let all = first.chain(MORE.iter().map(special)).chain(also.iter().map(fixed));
    let (names, builtins): (Vec<_>, Vec<_>) = all.unzip();
    let exe = Exe { types: TYPES.map(str::to_owned).to_vec(), builtins, external_type: type_index("ai"), ..Exe::default() };
    let learnt = Learnt::from_names("invented", names.into_iter().enumerate().map(|(i, n)| (i as u16, n.to_owned())));
    let externals = BTreeMap::from([("ai_current_actor".to_owned(), (0x8003, type_index("ai")))]);
    Halo2::new(exe.catalog(), &learnt, externals)
}

fn expr(kind: Kind, name: &str, ty: &'static str, args: Vec<Expr>) -> Expr {
    let name = (!name.is_empty()).then(|| name.to_owned());
    Expr { id: TagId(0), line: 0, opcode: 0, ty, name, kind, args }
}

fn call(name: &str, ty: &'static str, args: Vec<Expr>) -> Expr {
    expr(Kind::Builtin, name, ty, args)
}

fn void(name: &str, args: Vec<Expr>) -> Expr {
    call(name, "void", args)
}

fn begin(args: Vec<Expr>) -> Expr {
    void("begin", args)
}

/// A name of something, as Halo 3 keeps it: the row in the high half.
fn named(ty: &'static str, name: &str) -> Expr {
    expr(Kind::Literal(0xffff), name, ty, vec![])
}

fn short(n: i16) -> Expr {
    expr(Kind::Literal(u32::from(n as u16) << 16), "", "short", vec![])
}

fn real(n: f32) -> Expr {
    expr(Kind::Literal(n.to_bits()), "", "real", vec![])
}

fn boolean(on: bool) -> Expr {
    expr(Kind::Literal(u32::from(on) << 24), "", "boolean", vec![])
}

fn global(i: usize, name: &str, ty: &'static str) -> Expr {
    expr(Kind::Global(i), name, ty, vec![])
}

fn in_volume(name: &str) -> Expr {
    call("volume_test_players", "boolean", vec![named("trigger_volume", name)])
}

fn script(schedule: &'static str, name: &str, root: Expr) -> Source {
    Source { name: name.into(), schedule: Some(schedule), parameters: Vec::new(), root }
}

fn value(name: &str, root: Expr) -> Source {
    Source { name: name.into(), schedule: None, parameters: Vec::new(), root }
}

fn names() -> Names {
    let mut names = Names {
        objects: vec![("crate_a".into(), true), ("crate_b".into(), true), ("gone".into(), false)],
        volumes: vec!["tv_gate".into()],
        titles: vec!["obj_0".into()],
        folders: vec![("crates".into(), vec!["crate_a".into(), "crate_b".into()], 3)],
        marked: BTreeSet::from([0]),
        points: Points {
            before: 1,
            sets: vec![PointSet {
                name: "ps_ledge".into(),
                bsp: None,
                flags: 0,
                points: vec![Point { name: "p0".into(), position: [0.0; 3], facing: [0.0; 2] }],
            }],
        },
        written: BTreeSet::from([tags::repo::TagKey::new(map::FourCC(*b"effe"), r"halo3\invented\boom")]),
        prefix: r"halo3\".into(),
        ..Names::default()
    };
    names.cast = cast();
    names
}

fn cast() -> Cast {
    use crate::cast::{Group, Squad, Unit};
    let squad = |name: &str, place_on, count| Squad {
        name: name.into(),
        parent: None,
        flags: 0,
        team: 0,
        count,
        upgrade: 0,
        grenades: 0,
        zone: -1,
        place_on,
        starts: Vec::new(),
    };
    Cast {
        groups: vec![Group { name: "sq_pair".into(), parent: None }],
        squads: vec![squad("sq_lone", 0, 2), squad("sq_pair_ft0", 0, 3), squad("sq_pair_ft1", 0b1100, 1)],
        units: vec![
            Unit { name: "sq_lone".into(), squads: vec![0], parent: None, objective: Some(0) },
            Unit { name: "sq_pair".into(), squads: vec![1, 2], parent: None, objective: None },
        ],
        fireteams: BTreeMap::from([("sq_lone".into(), vec![0]), ("sq_pair".into(), vec![1, 2])]),
        at_start: Vec::new(),
    }
}

/// The definitions a program becomes, and how its calls carried over.
fn translated(program: &Program, names: &Names) -> (Vec<Definition>, crate::counts::Counts) {
    let halo2 = halo2();
    let mut t = Translator::new(program, &halo2, names, Zones::default());
    let definitions = t.translate();
    (definitions, t.counts)
}

/// The text of each definition by name, without the ones every mission has.
fn texts(scripts: Vec<Source>, globals: Vec<Source>) -> BTreeMap<String, String> {
    let names = names();
    let (definitions, _) = translated(&Program { scripts, globals }, &names);
    definitions.into_iter().map(|d| (d.name, d.text.trim_end().to_owned())).collect()
}

#[test]
fn a_wait_for_players_is_one_for_a_list_of_objects() {
    let wait = void("sleep_until", vec![in_volume("tv_gate"), short(1)]);
    let place = void("ai_place", vec![named("ai", "sq_lone")]);
    let out = texts(vec![script("dormant", "enc_gate", begin(vec![void("print", vec![named("string", "hi")]), wait, place]))], vec![]);
    assert_eq!(
        out["enc_gate"],
        "(script dormant enc_gate (begin (sleep_until (volume_test_objects \"tv_gate\" (players)) 1) (ai_place \"sq_lone\")))"
    );
}

#[test]
fn a_mission_starts_when_there_is_a_player() {
    let out = texts(vec![script("startup", "mission", begin(vec![void("game_save", vec![])]))], vec![]);
    assert_eq!(
        out["mission"],
        "(script startup mission (begin (sleep_until (> (list_count (players)) 0) 1) (game_save)))"
    );
}

#[test]
fn a_wait_only_a_stub_could_end_passes_and_one_with_more_in_it_does_not() {
    let stub = || call("ai_task_status", "short", vec![named("ai", "obj/task")]);
    let test = |e: Expr| call("=", "boolean", vec![e, short(4)]);
    let alone = void("sleep_until", vec![test(stub()), short(1)]);
    let timed = void("sleep_until", vec![test(stub()), short(1), short(90)]);
    let both = void("sleep_until", vec![call("and", "boolean", vec![test(stub()), in_volume("tv_gate")])]);
    let source = script("dormant", "enc", begin(vec![alone, timed, both, void("game_save", vec![])]));
    let names = names();
    let (definitions, counts) = translated(&Program { scripts: vec![source], globals: vec![] }, &names);
    let text = &definitions.iter().find(|d| d.name == "enc").unwrap().text;
    assert_eq!(
        text.trim_end(),
        "(script dormant enc (begin (sleep 90) (sleep_until (volume_test_objects \"tv_gate\" (players))) (game_save)))"
    );
    assert_eq!(counts.waits, 2);
    assert_eq!(counts.stubbed["ai_task_status"], 3);
}

#[test]
fn a_script_with_nothing_left_to_do_goes_and_so_do_the_calls_of_it() {
    let words = script("static", "say", begin(vec![void("print", vec![named("string", "hi")])]));
    let twice = script("dormant", "say_twice", begin(vec![expr(Kind::Call(0), "say", "void", vec![])]));
    let wakes = void("wake", vec![expr(Kind::Script(1), "say_twice", "script", vec![])]);
    let main = script("dormant", "main", begin(vec![wakes, void("game_save", vec![])]));
    let out = texts(vec![words, twice, main], vec![]);
    assert!(!out.contains_key("say") && !out.contains_key("say_twice"));
    assert_eq!(out["main"], "(script dormant main (game_save))");
}

#[test]
fn a_script_that_takes_arguments_is_written_where_it_is_called() {
    let body = void("ai_place", vec![expr(Kind::Parameter(0), "who", "ai", vec![])]);
    let drop = Source {
        parameters: vec![("who".into(), "ai"), ("where".into(), "point_reference")],
        ..script("static", "drop_them", begin(vec![body]))
    };
    let main = expr(Kind::Call(0), "drop_them", "void", vec![named("ai", "sq_lone"), named("point_reference", "ps_ledge/p0")]);
    let out = texts(vec![drop, script("dormant", "main", main)], vec![]);
    assert!(!out.contains_key("drop_them"));
    assert_eq!(out["main"], "(script dormant main (ai_place \"sq_lone\"))");
}

#[test]
fn a_fireteam_is_placed_on_its_own_difficulties_and_a_count_is_shared_out() {
    let all = void("ai_place", vec![named("ai", "sq_pair")]);
    let some = void("ai_place", vec![named("ai", "sq_pair"), short(4)]);
    let out = texts(vec![script("dormant", "main", all), script("dormant", "some", some)], vec![]);
    let high = "(or (= (game_difficulty_get) \"heroic\") (= (game_difficulty_get) \"legendary\"))";
    assert_eq!(
        out["main"],
        format!("(script dormant main (begin (ai_place \"sq_pair_ft0\") (if {high} (ai_place \"sq_pair_ft1\"))))")
    );
    assert_eq!(
        out["some"],
        format!("(script dormant some (begin (ai_place \"sq_pair_ft0\" 3) (if {high} (ai_place \"sq_pair_ft1\" 1))))")
    );
}

#[test]
fn a_switch_no_script_turns_is_settled_and_so_is_arithmetic_of_numbers() {
    let globals = vec![value("debug", boolean(false)), value("g_wait", call("*", "short", vec![real(30.0), real(2.0)]))];
    let debug = void("if", vec![global(0, "debug", "boolean"), void("game_save", vec![])]);
    let pause = void("sleep", vec![call("*", "short", vec![real(30.0), real(3.0)])]);
    let never = void("sleep", vec![short(-1)]);
    let out = texts(vec![script("dormant", "main", begin(vec![debug, pause, never]))], globals);
    assert_eq!(out["main"], "(script dormant main (begin (sleep 90) (sleep_forever)))");
    assert_eq!(out["g_wait"], "(global \"short\" g_wait 60)");
}

#[test]
fn a_new_objective_is_shown_as_a_title() {
    let tell = |title: &str| void("cinematic_set_chud_objective", vec![named("cutscene_title", title)]);
    let out = texts(vec![script("dormant", "main", begin(vec![tell("obj_0"), tell("obj_9")]))], vec![]);
    assert_eq!(out["main"], "(script dormant main (cinematic_set_title \"obj_0\"))");
}

#[test]
fn a_film_ends_at_once() {
    let shot = script(
        "static",
        "shot",
        begin(vec![void("cinematic_set_shot", vec![]), void("sleep", vec![short(200)]), void("fade_out", vec![])]),
    );
    let film = expr(Kind::Call(0), "shot", "void", vec![]);
    let light = void("fade_in", vec![real(0.0), real(0.0), real(0.0), short(15)]);
    let out = texts(vec![shot, script("dormant", "main", begin(vec![film, light]))], vec![]);
    assert_eq!(out["main"], "(script dormant main (fade_in 0.0 0.0 0.0 15))");
}

#[test]
fn folders_points_and_scripts_asked_about_get_what_they_need() {
    let folder = void("object_create_folder", vec![named("folder", "crates")]);
    let boom = void("effect_new_at_ai_point", vec![named("effect", r"invented\boom"), named("point_reference", "ps_ledge/p0")]);
    let done = call("script_finished", "boolean", vec![named("string", "other")]);
    let wait = void("sleep_until", vec![done]);
    let main = script("dormant", "main", begin(vec![folder, boom, wait]));
    let out = texts(vec![main, script("dormant", "other", void("print", vec![]))], vec![]);
    assert_eq!(
        out["main"],
        "(script dormant main (begin (h3_folder_0_create) (effect_new \"invented\\\\boom\" \"@0/0\") \
         (sleep_until h3_script_1_finished)))"
    );
    assert_eq!(
        out["h3_folder_0_create"],
        "(script static \"void\" h3_folder_0_create (begin (object_create \"crate_a\") (object_create \"crate_b\") \
         (object_create_containing \"folder000_\")))"
    );
    assert_eq!(out["other"], "(script dormant other (begin (set h3_script_1_started true) (set h3_script_1_finished true)))");
}

#[test]
fn an_effect_at_a_point_a_script_chooses_goes_to_one_it_can_choose() {
    let boom = || void("effect_new_at_ai_point", vec![named("effect", r"invented\boom"), global(0, "g_where", "point_reference")]);
    let pick = void("set", vec![global(0, "g_where", "point_reference"), named("point_reference", "ps_ledge/p0")]);
    let globals = || vec![value("g_where", named("point_reference", "ps_none/p0"))];
    let out = texts(vec![script("dormant", "main", begin(vec![pick, boom()]))], globals());
    assert!(out["main"].contains("(effect_new \"invented\\\\boom\" \"@0/0\")"), "{}", out["main"]);
    let out = texts(vec![script("dormant", "main", begin(vec![boom()]))], globals());
    assert!(!out.values().any(|s| s.contains("effect_new")), "it starts where the level has no point");
}

#[test]
fn an_actor_is_asked_for_his_body_and_no_one_does_nothing() {
    let near = call("volume_test_object", "boolean", vec![named("trigger_volume", "tv_gate"), named("ai", "sq_lone")]);
    let role = call("vs_role", "ai", vec![short(1)]);
    let run = |who: Expr| {
        let script = expr(Kind::Script(1), "cs_run", "ai_command_script", vec![]);
        void("cs_run_command_script", vec![who, script])
    };
    let main = begin(vec![
        void("sleep_until", vec![near]),
        run(role),
        run(named("ai", "sq_lone")),
        void("object_set_function_variable", vec![named("object_name", "gone"), named("string_id", "x"), real(1.0), real(0.0)]),
    ]);
    let go = void("cs_go_to_and_posture", vec![named("point_reference", "ps_ledge/p0"), named("string_id", "act")]);
    let out = texts(vec![script("dormant", "main", main), script("command_script", "cs_run", go)], vec![]);
    assert_eq!(
        out["main"],
        "(script dormant main (begin (sleep_until (volume_test_object \"tv_gate\" (ai_get_object \"sq_lone\"))) \
         (cs_run_command_script \"sq_lone\" \"cs_run\")))"
    );
    assert_eq!(out["cs_run"], "(script command_script cs_run (cs_go_to \"ps_ledge/p0\"))");
}

#[test]
fn the_source_compiles_and_every_name_holds_its_value() {
    let set = void("set", vec![global(0, "g_who", "ai"), expr(Kind::External(-1), "ai_current_actor", "ai", vec![])]);
    let run = void("cs_run_command_script", vec![global(0, "g_who", "ai"), expr(Kind::Script(1), "cs_run", "ai_command_script", vec![])]);
    let boom = void("effect_new_at_ai_point", vec![named("effect", r"invented\boom"), named("point_reference", "ps_ledge/p0")]);
    let few = call("<=", "boolean", vec![call("ai_living_count", "real", vec![named("ai", "sq_pair")]), real(1.5)]);
    let main = begin(vec![set, run, boom, void("sleep_until", vec![few, short(5)])]);
    let go = void("cs_go_to", vec![named("point_reference", "ps_ledge/p0")]);
    let program = Program {
        scripts: vec![script("dormant", "main", main), script("command_script", "cs_run", go)],
        globals: vec![value("g_who", named("ai", "none"))],
    };
    let mut names = names();
    let (mut definitions, _) = translated(&program, &names);
    let scripts = definitions.iter().filter(|d| d.kind.is_some()).enumerate();
    names.command_scripts =
        scripts.filter(|(_, d)| d.kind == Some("command_script")).map(|(i, d)| (d.name.clone(), i as u32)).collect();
    let mut losses = Losses::default();
    let halo2 = halo2();
    let done = compile(&definitions, &names, &halo2, &mut losses).unwrap();
    assert!(losses.is_empty(), "{:?}", losses.lines());
    let atom = |ty: &str| {
        let ty = type_index(ty);
        let of = |n: &&hs::Node| n.live() && n.atom() && !n.global() && n.opcode() == ty && n.value_type() != 2;
        done.nodes().iter().filter(of).map(hs::Node::data).collect::<Vec<_>>()
    };
    assert_eq!(atom("ai"), [u32::MAX, 0x4000_0000], "no one, then both fireteams");
    assert_eq!(atom("ai_command_script"), names.command_scripts.values().copied().collect::<Vec<_>>());
    assert_eq!(atom("point reference"), [1 << 16]);
    assert_eq!(atom("cutscene_flag"), [0]);
    assert_eq!(names.tag_of(atom("effect")[0]).unwrap().path, r"halo3\invented\boom");
    let counted = done.nodes().iter().find(|n| n.live() && !n.atom() && n.opcode() == 25).unwrap();
    assert_eq!(counted.value_type(), type_index("real"), "a count meets a real as one");

    // One the compiler refuses is emptied, and the rest stand.
    let bad = definitions.iter_mut().find(|d| d.name == "main").unwrap();
    bad.text = "(script dormant main (nothing_like_it))\n".into();
    let done = compile(&definitions, &names, &halo2, &mut losses).unwrap();
    assert!(done.script("main").is_ok());
    assert_eq!(losses.lines().len(), 1);
    assert!(losses.lines()[0].contains("`main` is left empty"), "{:?}", losses.lines());
}
