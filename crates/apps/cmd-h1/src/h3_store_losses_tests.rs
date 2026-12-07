use super::*;

fn loss(level: &str, tag: &str, why: &str) -> Loss {
    Loss { level: level.into(), tag: tag.into(), why: why.into() }
}

const ATMOS: &str = "its camera atmosphere: structure BSP 0 has an atmosphere palette of 1: the setting follows the camera's cluster, which a stored shader cannot";
const DETAIL: &str = "the detail bump map (bump_detail_map): drawn with bump_map alone";

fn sample() -> Vec<Loss> {
    let mut v = Vec::new();
    for i in 0..5 {
        v.push(loss("guardian", &format!("halo3\\s{i}@none.rmsh"), ATMOS));
    }
    for i in 0..4 {
        v.push(loss("guardian", &format!("halo3\\s{i}@none.rmsh"), DETAIL));
    }
    v.push(loss("guardian", "halo3\\s0@none.rmsh", DETAIL));
    v.push(loss("isolation", "halo3\\scen.scnr", "placed without: starting grenades [2, 0, 0, 0] (frag, plasma)"));
    v.push(loss("isolation", "halo3\\scen.scnr", "placed without: starting grenades [1, 1, 0, 0] (frag, plasma)"));
    v.push(loss("isolation", "halo3\\c.bloc", "not placed (x3): a crate"));
    v
}

#[test]
fn kinds_group_entries_that_differ_in_numbers() {
    assert_eq!(kind_of("placed without: starting grenades [2, 0] (frag)"), kind_of("placed without: starting grenades [1, 1] (frag)"));
    assert_eq!(kind_of("a (x3)"), kind_of("a"));
    assert_ne!(kind_of(DETAIL), kind_of(ATMOS));
}

#[test]
fn the_summary_counts_distinct_tags_per_kind_with_three_examples() {
    let s = summary(&sample()).join("\n");
    // The atmosphere is one note, not a counted kind.
    assert!(s.starts_with("note: the camera atmosphere of every shader (5 here)"), "{s}");
    assert!(!s.contains("atmosphere palette"), "{s}");
    // 4 distinct shaders have the detail loss (one twice), 3 examples shown.
    assert!(s.contains("4 shaders with a loss:"), "{s}");
    assert!(s.contains("drawn with bump_map alone (4): e.g. halo3\\s0@none.rmsh, halo3\\s1@none.rmsh, halo3\\s2@none.rmsh"), "{s}");
    assert!(!s.contains("s3@none.rmsh,") && !s.contains("s2@none.rmsh, halo3\\s3"), "{s}");
    // The placement losses are one block for their level, the grenades one kind.
    assert!(s.contains("isolation: 3 placement loss(es):"), "{s}");
    assert!(s.contains("starting grenades [..] (frag, plasma)"), "{s}");
    assert!(s.contains("a crate"), "{s}");
}

#[test]
fn no_losses_say_nothing() {
    assert!(summary(&[]).is_empty());
}

#[test]
fn the_file_lists_every_loss_and_a_run_replaces_only_its_levels() {
    let all = sample();
    let text = merge_file(None, &["guardian".into(), "isolation".into()], &all);
    assert!(text.contains("== guardian =="), "{text}");
    assert!(text.contains("halo3\\s4@none.rmsh: its camera atmosphere"), "the structural loss is in the file");
    assert_eq!(text.lines().filter(|l| l.contains("rmsh:")).count(), 10, "{text}");
    // A later run of isolation alone, with nothing lost, clears its section and keeps guardian's.
    let next = merge_file(Some(&text), &["isolation".into()], &[]);
    assert!(next.contains("== guardian =="), "{next}");
    assert!(!next.contains("isolation"), "{next}");
    assert!(next.contains("halo3\\s4@none.rmsh"), "{next}");
}
