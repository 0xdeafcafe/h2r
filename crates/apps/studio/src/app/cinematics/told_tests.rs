//! A cutscene with its helpers, over invented scripts.
use super::*;
use crate::app::cinematics::set_piece::read;

const SCRIPTS: &[(&str, &str)] = &[
    (
        "show",
        "(script static void show (begin (cinematic_start) (camera_set_field_of_view 40 0) (object_create old_ship) \
         (scene_one) (scene_two) (cinematic_stop)))",
    ),
    ("scene_one", "(script static void scene_one (begin (sleep 100) (object_destroy old_ship) (object_create guide)))"),
    (
        "scene_two",
        "(script static void scene_two (begin (fade_out 0 0 0 0) (set_up) (sleep 10) (fade_in 0 0 0 20) \
         (camera_set_field_of_view 60 10) (sleep 80) (fade_out 1 1 1 15) (object_hide guide true)))",
    ),
    ("set_up", "(script static void set_up (begin (object_create_anew carrier) (wake lights) (wake lights_out) (set_up)))"),
    (
        "lights",
        "(script dormant lights (begin (cinematic_lighting_set_primary_light 0 90 0.5 0.4 0.3) \
         (cinematic_lighting_set_ambient_light 0.1 0.1 0.1) (sleep 30) (object_destroy carrier)))",
    ),
    ("lights_out", "(script dormant lights_out (begin (sleep 50) (cinematic_lighting_set_primary_light 90 0 0 0 0)))"),
];

fn piece(name: &str) -> Option<SetPiece> {
    let (name, source) = SCRIPTS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name))?;
    Some(read(source, name, &|n| SCRIPTS.iter().any(|(s, _)| *s == n)).unwrap())
}

fn callers(name: &str) -> Vec<String> {
    let calls = |s: &str| piece(s).unwrap().calls.iter().any(|c| c.call == name && s != name);
    SCRIPTS.iter().map(|(s, _)| *s).filter(|s| calls(s)).map(str::to_owned).collect()
}

/// Scene two, and what ran before it.
fn two() -> (Vec<Call>, Vec<Call>) {
    (before("scene_two", &callers, &piece), whole(&piece("scene_two").unwrap(), &piece))
}

#[test]
fn a_helper_does_its_part_at_the_tick_it_is_called() {
    let (_, calls) = two();
    let at = |name: &str| calls.iter().filter(|c| c.call == name).map(|c| c.tick).collect::<Vec<_>>();
    assert_eq!(at("object_create_anew"), [0]);
    assert_eq!(at("object_destroy"), [30]);
    assert_eq!(at("cinematic_lighting_set_primary_light"), [0, 50]);
    assert!(calls.is_sorted_by_key(|c| c.tick));
    // Only its own calls have a place in its source.
    let own = |name: &str| calls.iter().find(|c| c.call == name).unwrap();
    assert!(own("fade_in").span != (0, 0) && own("fade_in").top);
    assert!(own("object_destroy").span == (0, 0) && !own("object_destroy").top);
}

#[test]
fn what_the_scenes_before_left_on_is_there() {
    let (before, calls) = two();
    assert!(bars(&before, &calls, 0) && bars(&before, &calls, 500));
    assert!(!bars(&[], &calls, 0));
    let lens = lenses(&before, &calls);
    assert_eq!(lens_at(&lens, 0), Some(40.0));
    assert_eq!(lens_at(&lens, 15), Some(50.0));
    assert_eq!(lens_at(&lens, 90), Some(60.0));
    assert_eq!(lens_at(&[], 90), None);
    assert!(!there("old_ship", &before, &calls, 0));
    assert!(there("guide", &before, &calls, 0) && !there("guide", &before, &calls, 90));
    assert!(there("carrier", &before, &calls, 29) && !there("carrier", &before, &calls, 30));
    // Nothing says anything of this one.
    assert!(there("pillar", &before, &calls, 0));
}

#[test]
fn two_callers_say_nothing_of_what_came_before() {
    let both = |_: &str| vec!["show".to_owned(), "scene_one".to_owned()];
    assert!(before("scene_two", &both, &piece).is_empty());
}

#[test]
fn an_object_is_not_there_before_it_is_made() {
    let piece = read("(script static void late (begin (sleep 40) (object_create_containing gate) (sleep 5)))", "late", &|_| false).unwrap();
    assert!(!there("gate_left", &[], &piece.calls, 39));
    assert!(there("gate_left", &[], &piece.calls, 40));
}

#[test]
fn the_light_is_the_last_that_was_set() {
    let (before, calls) = two();
    let now = light(&before, &calls, 10).unwrap();
    let ray = now.primary.unwrap();
    assert!(ray.towards.iter().zip([0.0, 1.0, 0.0]).all(|(a, b)| (a - b).abs() < 1e-6), "{ray:?}");
    assert_eq!(ray.colour, [0.5, 0.4, 0.3]);
    assert_eq!(now.ambient, Some([0.1; 3]));
    let up = light(&before, &calls, 60).unwrap().primary.unwrap();
    assert!((up.towards[2] - 1.0).abs() < 1e-6, "{up:?}");
    assert_eq!(light(&[], &[], 10), None);
}

#[test]
fn a_fade_out_and_the_fade_in_after_it_are_one_cover() {
    let (_, calls) = two();
    let all = covers(&calls, 90);
    let short: Vec<_> = all.iter().map(|c| (c.at, c.end, c.come, c.go, c.whole)).collect();
    assert_eq!(short, [(0, 30, 0, 20, true), (90, 91, 15, 0, false)]);
    assert_eq!(all[1].colour, [1.0; 3]);
    let alone = read("(script static void in (begin (sleep 5) (fade_in 1 0 0 30) (sleep 60)))", "in", &|_| false).unwrap();
    let all = covers(&alone.calls, 65);
    assert_eq!(all.iter().map(|c| (c.at, c.end, c.go)).collect::<Vec<_>>(), [(5, 35, 30)]);
}
