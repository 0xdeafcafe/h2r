use super::*;

fn loss(level: &str, tag: &str, why: &str) -> Loss {
    Loss { level: level.into(), tag: tag.into(), why: why.into() }
}

const ATMOS: &str = "its atmosphere setting 2: the real sun (not overridden) is not read";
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
    // 5 distinct shaders have a loss; 4 have the detail loss (one twice), 3 examples shown.
    assert!(s.contains("5 shaders with a loss:"), "{s}");
    assert!(s.contains("the real sun (not overridden) is not read (5)"), "{s}");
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
    assert!(text.contains("halo3\\s4@none.rmsh: its atmosphere setting"), "the atmosphere loss is in the file");
    assert_eq!(text.lines().filter(|l| l.contains("rmsh:")).count(), 10, "{text}");
    // A later run of isolation alone, with nothing lost, clears its section and keeps guardian's.
    let next = merge_file(Some(&text), &["isolation".into()], &[]);
    assert!(next.contains("== guardian =="), "{next}");
    assert!(!next.contains("isolation"), "{next}");
    assert!(next.contains("halo3\\s4@none.rmsh"), "{next}");
}

/// Every leaf system is one kind and every muffin tag another, whatever
/// their numbers (`h3_convert::ambient`).
#[test]
fn leaf_systems_and_muffins_are_one_kind_each() {
    use h3_convert::ambient::{LeafSystem, Muffin};
    let leaf = |types, wind| LeafSystem {
        marker: String::new(),
        bitmap: "levels\\x\\leaf".into(),
        leaf_types: types,
        emission_rate: [1.0, 2.0],
        lifetime: 5.0,
        wind: [0.0, wind],
        wind_scale: 1.0,
        emission_radius: 4.0,
        movement_radius: 9.0,
        flags: vec![],
    };
    let muffin = |types| Muffin { render_model: "m".into(), markers: 2, types, with_death_effect: 0, jiggling: 1 };
    assert_eq!(kind_of(&leaf(3, 1.5).loss()), kind_of(&leaf(9, 0.25).loss()));
    assert_eq!(kind_of(&muffin(2).loss()), kind_of(&muffin(7).loss()));
    assert_ne!(kind_of(&leaf(3, 1.5).loss()), kind_of(&muffin(2).loss()));
    assert!(!is_placement(&leaf(3, 1.5).loss()) && !is_placement(&muffin(2).loss()));
}

#[test]
fn a_kind_prints_its_first_members_real_text_not_the_grouping_key() {
    let losses = vec![
        loss("a", "halo3\\a.effe", "Halo 3's prt3 is not Halo 2's"),
        loss("a", "halo3\\b.effe", "Halo 3's prt7 is not Halo 2's"),
        loss("a", "halo3\\c.scnr", "core/sandboxes/halo3.sandbox.yaml: Halo 3 has no such flag"),
    ];
    let s = summary(&losses).join("\n");
    assert!(s.contains("Halo 3's prt3 is not Halo 2's (2): e.g. halo3\\a.effe, halo3\\b.effe"), "{s}");
    assert!(s.contains("core/sandboxes/halo3.sandbox.yaml"), "{s}");
    assert!(!s.contains("Halo N") && !s.contains("prtN") && !s.contains("haloN"), "{s}");
}

#[test]
fn a_kind_is_one_line_even_when_its_text_has_a_semicolon_list() {
    let losses = vec![loss("a", "halo3\\m.mode", "mesh 4: left out x: no uvs; y: no normals (x2)")];
    let lines = summary(&losses);
    let kind: Vec<_> = lines.iter().filter(|l| l.contains("mesh 4")).collect();
    assert_eq!(kind.len(), 1, "{lines:?}");
    assert!(!kind[0].contains("; ") && !kind[0].contains("(x2)"), "{lines:?}");
    assert_eq!(shown_of("a [1, 2] (x3) b"), "a [..] b");
}

#[test]
fn by_design_differences_are_told_from_losses_that_drop_content() {
    for why in [
        "not placed (x2): a respawn zone (a spawn influence volume): Halo 2's spawn chooser weighs starting locations by position and has no zones",
        "placed without: starting grenades [2, 0, 0, 0] (frag, plasma, spike, firebomb): Halo 2's starting equipment holds no counts",
        "placed without (x3): placement_flags 0x100: only bit 0 (not placed automatically) is written",
        "placed without: symmetric_placement symmetric: Halo 2 has no such field",
        "not placed (x5): a Juggernaut destination: Halo 2's Juggernaut has none, and no netgame flag",
        "not placed (x5): a VIP destination: Halo 2 has no VIP mode",
        "placed without: spawn_flags unique_spawn: Halo 2 has no such flag",
        "production_frequency_bounds 1..2: Halo 2 has one rate, the mean is written",
        "not placed (x2): an invisible multiplayer area marker (box_l: a box volume of size l that Halo 3's game types attach rules to): Halo 2 draws nothing for it",
        "placed without (x15): campaign placement flags 0x400 (pvs_bound) on scen (by design: editor locks, an orientation switch and a cluster activation list, where Halo 2 activates each object by its cluster)",
        "placed without (x15): node_orientations on bipd: 33 node(s) posed (by design: Halo 2's placement holds a place and a turn and no joint pose)",
    ] {
        assert!(is_by_design(why), "{why}");
    }
    for why in [
        "not placed (x2): an effect scenery placement: Halo 3's effects are not converted",
        "game_engine_flags 0x10: placed in every game",
        "placed without: campaign placement flags 0x8000 on scen",
        "no collision: its collision model did not convert (named on the collision model), so it is placed as scenery",
        "not placed (x2): a multiplayer object with no Halo 2 netgame flag",
    ] {
        assert!(!is_by_design(why), "{why}");
    }
}

/// The differences the second import pass named as Halo 2's design are not
/// errors; their neighbours still are.
#[test]
fn the_second_pass_by_design_differences_are_not_errors() {
    for why in [
        "mesh 0: quadratic PRT coefficients (declaration 11): Halo 2 has no PRT lighting; not carried",
        "x.jmad: 4 node z positions",
        "target_distance 30: Halo 2's flock has no target to chase",
        "source bsp_index, cluster_index: Halo 2's source names neither",
        "volume type pill (height 2): placed as a sphere; Halo 2 has no pill",
        "not placed (x9): the placement names no tag",
        "x.mach: its physics model's dynamic rigid bodies are not converted: a machine's parts move by its device and its animation, as in Halo 2 (by design: the same motion)",
        "beam 0: thickness 0.2 to 0.5 along the beam: drawn at 0.5 everywhere (by design: a Halo 2 contrail point's width and alpha follow its age, not its place along the beam)",
    ] {
        assert!(is_by_design(why), "{why}");
    }
    for why in [
        "flags scared_by_ai: Halo 2's flock has no such flag",
        "x.crea: its physics model is not converted: a creature's body",
        "Halo 3 damage response (drdf) has no Halo 2 home: damage_response",
    ] {
        assert!(!is_by_design(why), "{why}");
    }
}

/// The third pass: what Halo 2 has no concept of says so in its own text
/// ("(by design: ...)"), and the same loss with a real gap does not.
#[test]
fn the_third_pass_by_design_differences_are_not_errors() {
    use h3_convert::{arsenal, effects};
    assert!(is_by_design(effects::CONTRAIL_LOSS));
    assert!(is_by_design(effects::BEAM_LOSS));
    for option in ["add_src_times_dstalpha", "inv_alpha_blend", "pre_multiplied_alpha", "invented"] {
        let (_, lost) = effects::contrail_blend(option);
        assert!(is_by_design(&lost.expect("a blend Halo 2 lacks is named")), "{option}");
    }
    assert!(effects::contrail_blend("additive").1.is_none());
    // An effect authored empty plays nothing in either game; one whose
    // parts Halo 2 cannot play is still an error.
    assert!(is_by_design(&format!("{}: {}", arsenal::NO_PART, arsenal::EMPTY_BY_DESIGN)));
    assert!(!is_by_design(arsenal::NO_PART));
    // An image no map of the disc holds pixels for.
    assert!(is_by_design(&format!("no pixel data: resource 4 is empty: no other map of the set has it either {}", h3_map::bitmap::NOWHERE_BY_DESIGN)));
    assert!(!is_by_design("no pixel data: resource 4 is empty: the map stores no pixels for it"));
    for why in [
        "not placed (x2): role vehicle.elephant: core/sandboxes/halo2.sandbox.yaml has none for it (by design: the sandbox file lists none on purpose, with the reason beside the row)",
        "x.bloc: its physics model's 2 spring or position motors and powered chains are not converted: Halo 2's physics model has none (by design: Halo 2's physics model has no motor or powered chain, so a plant's spring sway is not simulated and the body stands still)",
        "water values kept in the engine extension for the buoyancy step: density 1 against water's, mass 2, box [0, 0, 0] to [1, 1, 1] (by design: nothing is lost, Halo 2's tag has no water fields so the engine extension holds them)",
    ] {
        assert!(is_by_design(why), "{why}");
    }
}

/// The fourth pass: a class none, a first-person element with no graph, a
/// kept seat flag, wheel regions and a twinned beam are Halo 3's behaviour
/// kept, so none is an error; a beam with no twin and a seat flag no sim runs
/// still are.
#[test]
fn the_fourth_pass_kept_behaviour_is_not_an_error() {
    for why in [
        "no buoyancy or a fallback: water density class none: no lift (by design: Halo 3 gives an object of class none no buoyancy either, so it takes none here)",
        "first person 0: no graph, left out (by design: Halo 3's own element names no first-person animation graph either, so it has no first-person arms to carry)",
        "seat 0 (warthog_d): prevents weapon stowing (by design: Halo 3's behaviour is kept in full: the weapon of a driver's or gunner's seat is the vehicle's own, which no seat stows)",
        "event 0: part beam left out: first person only (by design: its third-person twin draws the same beam from the world marker, so Halo 2's first-person view shows it too)",
        "4 wheel regions held by the friction points (by design: Halo 2 holds a vehicle up on its friction points, so a wheel needs no body of its own)",
    ] {
        assert!(is_by_design(why), "{why}");
    }
    assert!(!is_by_design("seat 1 (turret_g): flag exits to ground is carried in the seat's flags word and not run: the rider's landing is placed by Halo 2's exit action and fall test (`e68c0`, `e3700`), which have no seam to pick the ground"));
    assert!(!is_by_design("event 0: part beam left out: first person only, and the event has no third-person beam to draw it"));
}
