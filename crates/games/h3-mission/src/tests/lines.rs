//! What is said, on invented lines: `sq_lone` has two bodies.

use h1_store::Refs;
use map::FourCC;
use map::build::Block;
use tags::repo::{Body, TagKey, Value as Field};

use super::vignettes::STEERING;
use super::*;
use crate::blocks::{at, split};
use crate::cast::Start;
use crate::lines::{Line, Lines, Take, Voice};

const SPEAKING: &[(&str, &str, &[&str])] = &[
    ("ai_play_line_on_object", "real", &["object", "string_id"]),
    ("cinematic_subtitle", "void", &["string_id", "real"]),
    ("sound_impulse_language_time", "long", &["sound"]),
];

fn key(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), format!(r"halo3\{path}"))
}

fn take(voice: &str, sound: &str, effect: &str) -> Take {
    Take { voice: voice.into(), sound: format!(r"invented\{sound}"), effect: effect.into(), seconds: 1.5 }
}

fn line(name: &str, takes: Vec<Take>) -> Line {
    Line { name: name.into(), takes }
}

/// Two lines: anyone's on a radio, and one of two voices, of which the second
/// has words.
fn lines() -> Lines {
    let voice = |body: &str, name: &str| Voice { body: body.into(), name: name.into(), weight: 1.0 };
    Lines {
        path: r"invented\talk".into(),
        all: vec![
            line("call_a", vec![take("va", "call_a_va", "radio")]),
            line("hail_a", vec![take("va", "hail_a_va", ""), take("vb", "hail_a_vb", "")]),
        ],
        voices: BTreeMap::from([(key(b"char", r"invented\actor"), vec![voice("tall", "vb"), voice("short", "va")])]),
        words: BTreeSet::from(["hail_a_vb".to_owned()]),
        subtitles: Some(key(b"unic", r"invented\words")),
        ..Lines::default()
    }
}

fn start(variant: &str) -> Start {
    Start {
        name: "one".into(),
        position: [0.0; 3],
        facing: [0.0; 2],
        flags: 0,
        place_on: 0,
        character: key(b"char", r"invented\actor"),
        primary: None,
        secondary: None,
        vehicle: None,
        seat: 0,
        swarm: 0,
        variant: variant.into(),
        vehicle_variant: String::new(),
        distance: 0.0,
        movement: 0,
        script: Some("greet".into()),
    }
}

/// Each definition's text, all of them compiled, and the names with the lines
/// that were asked for.
fn heard(scripts: Vec<Source>, globals: Vec<Source>) -> (BTreeMap<String, String>, Names) {
    let program = Program { scripts, globals };
    let halo2 = halo2_with(&[STEERING, SPEAKING].concat());
    let mut names = names();
    names.lines = lines();
    names.cast.squads[0].starts = vec![start("tall")];
    names.written.extend(["call_a_va", "hail_a_va", "hail_a_vb"].map(|s| key(b"snd!", &format!(r"invented\{s}"))));
    let definitions = Translator::new(&program, &halo2, &names, Zones::default()).translate();
    let commands = definitions.iter().filter(|d| d.kind.is_some()).enumerate();
    let commands = commands.filter(|(_, d)| d.kind == Some("command_script"));
    names.command_scripts = commands.map(|(i, d)| (d.name.clone(), i as u32)).collect();
    let mut losses = Losses::default();
    compile(&definitions, &names, &halo2, &mut losses).unwrap();
    assert!(losses.is_empty(), "{:?}", losses.lines());
    (definitions.into_iter().map(|d| (d.name, d.text.trim_end().to_owned())).collect(), names)
}

fn says(name: &str) -> Expr {
    named("ai_line", name)
}

fn on(object: &str, ty: &'static str, name: &str) -> Expr {
    call("ai_play_line_on_object", ty, vec![named("object", object), says(name)])
}

fn guide() -> Expr {
    global(0, "guide", "ai")
}

fn scene(then: Vec<Expr>) -> Source {
    let cast = void("vs_cast", vec![named("ai", "sq_lone"), boolean(true), short(10), says("hail_a")]);
    let guide = void("set", vec![guide(), call("vs_role", "ai", vec![short(1)])]);
    script("dormant", "meet", begin([cast, guide].into_iter().chain(then).collect()))
}

fn guided() -> Vec<Source> {
    vec![value("guide", named("ai", "none"))]
}

/// The guide's line, in the voice of his squad, with its words.
const HAIL: &str =
    "(begin (cinematic_subtitle \"hail_a_vb\" 1.5) (ai_play_line_on_object (ai_get_object guide) \"hail_a@1\"))";
const THERE: &str = "(> (ai_living_count guide) 0)";

#[test]
fn a_line_of_no_one_s_is_heard_everywhere_and_waited_out() {
    let wait = void("sleep", vec![on("none", "short", "call_a")]);
    let place = on("crate_a", "void", "call_a");
    let (out, _) = heard(vec![script("dormant", "main", begin(vec![wait, place]))], vec![]);
    assert_eq!(
        out["main"],
        "(script dormant main (begin (sleep (ai_play_line_on_object \"none\" \"call_a\")) \
         (ai_play_line_on_object \"crate_a\" \"call_a\")))"
    );
}

#[test]
fn an_actor_says_it_in_his_voice_while_he_lives() {
    let line = |ty| call("ai_play_line", ty, vec![guide(), says("hail_a")]);
    let (out, _) = heard(vec![scene(vec![void("sleep", vec![line("short")]), line("void")])], guided());
    let meet = &out["meet"];
    assert!(meet.contains(&format!("(sleep (if {THERE} {HAIL} 0)) (if {THERE} {HAIL})")), "{meet}");
}

#[test]
fn a_scene_goes_on_after_a_line_that_blocks_and_can_ask_about_one_that_does_not() {
    let line = |blocks| void("vs_play_line", vec![guide(), boolean(blocks), says("hail_a")]);
    let still = |name| call("not", "boolean", vec![call(name, "boolean", vec![guide()])]);
    let (out, _) = heard(
        vec![scene(vec![
            line(true),
            line(false),
            void("sleep_until", vec![still("vs_running_atom_dialogue"), short(1)]),
            void("sleep_until", vec![still("vs_running_atom_movement"), short(1)]),
        ])],
        guided(),
    );
    let meet = &out["meet"];
    let left = "(> (sound_impulse_language_time \"invented\\\\hail_a_vb\") 0)";
    let all = format!("(sleep (if {THERE} {HAIL} 0)) (if {THERE} {HAIL}) (sleep_until (not {left}) 1)");
    assert!(meet.contains(&all), "{meet}");
    assert_eq!(meet.matches("sound_impulse_language_time").count(), 1, "he was not sent anywhere: {meet}");
}

#[test]
fn a_command_script_waits_for_its_own_line() {
    let greet = script("command_script", "greet", void("cs_play_line", vec![says("hail_a")]));
    let (out, _) = heard(vec![greet], vec![]);
    let line = HAIL.replace("guide", "ai_current_actor");
    assert_eq!(out["greet"], format!("(script command_script greet (sleep {line}))"));
}

#[test]
fn a_line_kept_in_a_variable_is_its_first_take() {
    let kept = value("next_line", says("hail_a"));
    let play = call("ai_play_line_on_object", "void", vec![named("object", "none"), global(0, "next_line", "ai_line")]);
    let (out, names) = heard(vec![script("dormant", "main", play)], vec![kept]);
    assert!(out["next_line"].contains("\"hail_a\""), "{}", out["next_line"]);
    assert_eq!(out["main"], "(script dormant main (ai_play_line_on_object \"none\" next_line))");
    assert_eq!(names.lines.said(), (1, 1.5));
}

#[test]
fn a_line_the_mission_does_not_have_and_one_of_a_film_take_no_time() {
    let wait = |name| void("sleep", vec![on("none", "short", name)]);
    let film = script("static", "shot", begin(vec![void("cinematic_set_shot", vec![]), wait("call_a")]));
    let shot = expr(Kind::Call(0), "shot", "void", vec![]);
    let save = void("game_save", vec![]);
    let (out, names) = heard(vec![film, script("dormant", "main", begin(vec![shot, wait("other"), save]))], vec![]);
    assert_eq!(out["main"], "(script dormant main (game_save))");
    assert_eq!(names.lines.said().0, 0);
}

#[test]
fn the_dialogue_holds_each_take_that_is_said_once() {
    let both = || begin(vec![on("none", "void", "call_a"), void("ai_play_line", vec![named("ai", "sq_lone"), says("hail_a")])]);
    let (_, names) = heard(vec![script("dormant", "main", both()), script("dormant", "again", both())], vec![]);
    assert_eq!(names.lines.said(), (2, 3.0));

    let (mut root, mut refs) = (Block::zeroed(0x400), Refs::new());
    let built = names.lines.write(&mut root, &mut refs).unwrap().unwrap();
    let talk = key(b"mdlg", r"invented\talk");
    assert_eq!(built.tag.key, talk);
    let rows = split(&root, at::DIALOGUE);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tag_at(0).and_then(|id| refs.key(id)), Some(&talk));
    assert_eq!(root.tag_at(at::SUBTITLES).and_then(|id| refs.key(id)), Some(&key(b"unic", r"invented\words")));

    let Body::Tree(tree) = &built.tag.body else { panic!("a tag of its own") };
    assert_eq!((tree.nodes[1].count, tree.nodes[1].size), (2, 0x10));
    let text = |s: &str| Field::String(s.into());
    let strings: Vec<_> = tree.nodes[1].fields.iter().filter(|(_, f)| matches!(f, Field::String(_))).cloned().collect();
    assert_eq!(strings, [(0, text("call_a")), (0xc, text("radio")), (0x10, text("hail_a@1"))]);
    let sounds = tree.nodes.iter().flat_map(|n| &n.fields).filter_map(|(_, f)| match f {
        Field::Ref(sound) => Some(sound.path.as_str()),
        _ => None,
    });
    assert_eq!(sounds.collect::<Vec<_>>(), [r"halo3\invented\call_a_va", r"halo3\invented\hail_a_vb"]);
}

#[test]
fn with_no_line_said_the_scenario_names_no_dialogue() {
    let mut root = Block::zeroed(0x400);
    assert!(lines().write(&mut root, &mut Refs::new()).unwrap().is_none());
    assert!(split(&root, at::DIALOGUE).is_empty());
}
