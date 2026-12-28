use super::*;
use std::time::{Duration, Instant};

fn index(names: &[&str]) -> Index {
    let mut index = Index::default();
    for &name in names {
        index.push(name, "", Bias::default());
    }
    index
}

fn rows(index: &Index, text: &str) -> Vec<usize> {
    index.search(text, 100, None).into_iter().map(|h| h.row).collect()
}

#[test]
fn words_runs_and_adjacent_initials_only() {
    let names = index(&["hinge_light_long", "HingeLightLong", "threshold_clouds", "high_lift_loop", "battle rifle"]);
    assert!(rows(&names, "hello").is_empty());
    assert!(rows(&names, "brfl").is_empty());
    assert_eq!(rows(&names, "br"), [4]);
    assert_eq!(rows(&names, "hll"), [1, 3, 0]);
    assert_eq!(rows(&names, "inge long"), [1, 0]);
    assert!(rows(&names, "hinge weather").is_empty());
    assert_eq!(highlights("hingeLightLong", "hll"), [0..1, 5..6, 10..11]);
    assert_eq!(highlights("Ångström", "ÅNG"), [0..4]);
    assert_eq!(highlights("warthog", "hog wart"), [0..7]);
    for name in ["one.two/three", "one_two\\Three", "one Two Three", "oneTwoThree"] {
        assert_eq!(rows(&index(&[name]), "ott"), [0]);
    }
}

#[test]
fn one_correction_only_when_no_strict_hit_is_eligible() {
    let mut names = index(&["warthog", "warthog_kit", "wartxog"]);
    names.push("rocket_launcher", "bazooka", Bias::default());
    assert_eq!(rows(&names, "wartxog"), [2]);
    assert_eq!(names.search("wartxog", 1, Some(&|row| row != 2))[0].row, 0);
    for typo in ["warthg", "wartohg", "warhtog", "warzhog"] {
        assert_eq!(rows(&names, typo), [0, 1]);
    }
    assert!(rows(&names, "wartohg kxt").is_empty());
    assert!(rows(&names, "wartzzg").is_empty());
    assert_eq!(rows(&names, "bazoka"), [3]);
    assert_eq!(rows(&names, "z"), [3]);
    assert_eq!(rows(&names, "z r"), [3]);
    assert_eq!(rows(&names, "w z"), []);
    assert_eq!(rows(&names, "rocket"), [3]);
    assert!(rows(&index(&["stone"]), "stne").is_empty());
}

#[test]
fn score_then_recency_context_length_and_kind() {
    let mut names = index(&["stalwart", "warthog", "wart", "big wart", "wartime", "warts", "warthog"]);
    names.bias_mut(0).recent = 30;
    names.bias_mut(4).current = true;
    names.bias_mut(1).class = 2;
    assert_eq!(rows(&names, "wart"), [2, 4, 5, 6, 1, 3, 0]);
    assert_eq!(&rows(&names, "")[..2], &[0, 4]);
    assert_eq!(rows(&names, "warthog"), [6, 1]);
    assert!(names.search("wart", 0, None).is_empty());
}

fn sample(i: usize) -> String {
    let stem = ["hinge_light_long", "metal_beam", "big_tree", "plasma_pistol", "blue_base", "concrete", "warthog", "rocket_launcher"][i % 8];
    format!("{stem}_{i:05}")
}

#[test]
fn hundred_thousand_names() {
    let mut names = Index::default();
    for i in 0..100_000 {
        names.push(&sample(i), "", Bias::default());
    }
    for text in ["hello", "warthog", "rocket", "wartohg", "hll", "w"] {
        let mut times = Vec::new();
        for _ in 0..11 {
            let start = Instant::now();
            let hits = std::hint::black_box(names.search(text, 200, None));
            times.push(start.elapsed());
            assert_eq!(hits.len(), if text == "hello" { 0 } else { 200 });
        }
        times.sort();
        eprintln!("{text}: median {:?}", times[5]);
        // The target is 5 ms on the editor machine. Allow for shared CI.
        assert!(times[5] < Duration::from_millis(100));
    }
}
