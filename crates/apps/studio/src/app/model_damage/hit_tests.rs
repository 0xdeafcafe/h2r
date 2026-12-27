use super::*;
use crate::app::model_damage::plan::tests::cart;

fn hit(section: usize, damage: f32) -> Blow {
    Blow::Hit {
        section: Some(section),
        damage,
    }
}

fn came(hurt: &Hurt) -> Vec<(usize, usize)> {
    hurt.came.iter().map(|c| (c.section, c.step)).collect()
}

#[test]
fn a_hit_wears_its_section_and_the_whole() {
    let plan = cart();
    let hurt = Hurt::replay(&plan, &[hit(2, 12.5)]);
    assert!(
        (hurt.left(&plan, 2) - 0.75).abs() < 0.01,
        "a quarter of its 50"
    );
    assert!((hurt.whole - 0.9375).abs() < 1e-5);
    assert_eq!(hurt.state("wheel"), State::New);
    let hurt = Hurt::replay(&plan, &[hit(2, 12.5), hit(2, 13.0)]);
    assert_eq!(hurt.state("wheel"), State::Medium);
    assert_eq!(came(&hurt), [(2, 0)]);
}

#[test]
fn one_hit_brings_one_step_however_hard_it_is() {
    let plan = cart();
    let hurt = Hurt::replay(&plan, &[hit(1, 150.0)]);
    assert_eq!(
        hurt.state("hull"),
        State::Minor,
        "all of its 100 and more, and one step"
    );
    assert_eq!(hurt.left(&plan, 1), 0.75);
    let hurt = Hurt::replay(&plan, &[hit(1, 25.5), hit(1, 25.5), hit(1, 25.5)]);
    // Major comes before medium in the list, and a part only gets worse.
    assert_eq!(hurt.state("hull"), State::Major);
    assert!(hurt.came.is_empty(), "medium is passed over");
}

#[test]
fn the_end_of_the_whole_brings_its_steps() {
    let plan = cart();
    let hurt = Hurt::replay(&plan, &[hit(1, 199.0)]);
    assert!(!hurt.dead);
    let hurt = Hurt::replay(&plan, &[hit(1, 199.0), hit(1, 2.0)]);
    assert!(hurt.dead);
    assert_eq!(hurt.whole, 0.0);
    assert_eq!(hurt.state("wheel"), State::Destroyed);
    assert!(came(&hurt).ends_with(&[(0, 0), (0, 1)]), "{:?}", hurt.came);
}

#[test]
fn a_section_that_keeps_its_damage_leaves_the_whole() {
    let mut plan = cart();
    plan.sections[2].flags = vec!["absorbs_body_damage".into()];
    let hurt = Hurt::replay(&plan, &[hit(2, 40.0)]);
    assert_eq!(hurt.whole, 1.0);
    assert_eq!(hurt.state("wheel"), State::Medium);
}

#[test]
fn a_step_that_asks_for_a_big_hit_is_lost_to_small_ones() {
    let mut plan = cart();
    plan.sections[2].steps[0].needs = 0.8;
    let small = Hurt::replay(&plan, &[hit(2, 26.0)]);
    assert_eq!(small.state("wheel"), State::New);
    assert_eq!(small.left(&plan, 2), 0.5, "and the next one is on its way");
    let big = Hurt::replay(&plan, &[hit(2, 45.0)]);
    assert_eq!(big.state("wheel"), State::Medium);
}

#[test]
fn mending_a_part_gives_back_what_its_hits_took() {
    let plan = cart();
    let blows = [
        hit(2, 30.0),
        hit(1, 30.0),
        Blow::Mend {
            part: "wheel".into(),
        },
    ];
    let hurt = Hurt::replay(&plan, &blows);
    assert_eq!(hurt.state("wheel"), State::New);
    assert_eq!(hurt.state("hull"), State::Minor);
    assert_eq!(hurt.left(&plan, 2), 1.0);
    assert!((hurt.whole - 0.85).abs() < 1e-5);
}

#[test]
fn what_a_step_breaks_off_is_gone_until_its_part_is_mended() {
    let mut plan = cart();
    plan.sections[2].steps[0].breaks_off = Some("turret".into());
    let hurt = Hurt::replay(&plan, &[hit(2, 12.5)]);
    assert!(!hurt.broken_off("turret"), "its step has not come");
    let hurt = Hurt::replay(&plan, &[hit(2, 30.0)]);
    assert!(hurt.broken_off("turret") && !hurt.broken_off("seat"));
    let mend = Blow::Mend { part: "wheel".into() };
    assert!(!Hurt::replay(&plan, &[hit(2, 30.0), mend]).broken_off("turret"));
}

#[test]
fn left_wears_every_part_evenly() {
    let plan = cart();
    let hurt = Hurt::replay(&plan, &[Blow::Left(0.4)]);
    assert_eq!(hurt.whole, 0.4);
    assert_eq!(hurt.state("wheel"), State::Medium);
    assert_eq!(hurt.state("hull"), State::Major);
    assert!((hurt.left(&plan, 2) - 0.4).abs() < 0.01);
    assert!((hurt.left(&plan, 1) - 0.4).abs() < 0.01);
    assert!(!hurt.dead);
    assert!(Hurt::replay(&plan, &[Blow::Left(0.0)]).dead);
    assert!(Hurt::replay(&plan, &[Blow::Left(1.0)]).is_new());
}

#[test]
fn the_blows_follow_a_step_that_is_moved() {
    let mut plan = cart();
    let blows = [hit(2, 20.0)];
    assert_eq!(Hurt::replay(&plan, &blows).state("wheel"), State::New);
    plan.sections[2].steps[0].left = 0.7;
    assert_eq!(Hurt::replay(&plan, &blows).state("wheel"), State::Medium);
}

#[test]
fn a_tag_with_more_steps_than_the_game_counts_still_ends() {
    let mut plan = cart();
    let one = plan.sections[2].steps[1].clone();
    plan.sections[2].steps = (0..40)
        .map(|index| Step {
            index,
            ..one.clone()
        })
        .collect();
    assert!(Hurt::replay(&plan, &[Blow::Left(0.0), hit(2, 500.0)]).dead);
}
