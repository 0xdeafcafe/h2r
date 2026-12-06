//! The impulse against hand-worked values of the routine
//! (docs/games/h3/notes/2026-12-06-h3-bipeds-stun-impulse-dash.md).
//! Synthetic numbers; no tag or map is read.

use crate::impulse::*;

/// A biped hit by an acceleration of `acceleration` along z, scale 1, no
/// campaign scale, nothing suppressing.
fn input(acceleration: f32) -> Input {
    Input {
        scale: 1.0,
        acceleration,
        amount: 0.0,
        damage_flags: 0,
        direction: [0.0, 0.0, 1.0],
        kind: 0,
        applies: true,
        suppressed: false,
        caller: false,
        flag_18: false,
        campaign: false,
        has_player: false,
        controlled: false,
    }
}

fn queued(o: Outcome) -> Impulse {
    match o {
        Outcome::Queued(i) => i,
        other => panic!("{other:?} is not a queued impulse"),
    }
}

#[test]
fn the_scale_is_the_first_stopping_object_up_the_chain_or_the_last() {
    let link = |s, stops| Link { acceleration_scale: s, stops };
    assert_eq!(acceleration_scale(&[link(2.0, false), link(0.5, true), link(9.0, false)]), 0.5);
    assert_eq!(acceleration_scale(&[link(2.0, true), link(0.5, false)]), 2.0);
    assert_eq!(acceleration_scale(&[link(2.0, false), link(0.5, false)]), 0.5);
    assert_eq!(acceleration_scale(&[link(3.0, false)]), 3.0);
    assert_eq!(acceleration_scale(&[]), 0.0);
}

#[test]
fn a_biped_takes_an_impulse_above_three_tenths_of_the_scaled_acceleration() {
    let q = queued(plan(&input(0.5)));
    assert_eq!((q.vector, q.flags), ([0.0, 0.0, 0.5], 0));
    // The scale multiplies the acceleration: 0.25 * 2 is 0.5.
    let q = queued(plan(&Input { scale: 2.0, ..input(0.25) }));
    assert_eq!(q.vector, [0.0, 0.0, 0.5]);
    // At the threshold or under it only the position is marked.
    assert_eq!(plan(&input(0.3)), Outcome::Marked);
    assert_eq!(plan(&input(0.2)), Outcome::Marked);
}

#[test]
fn the_other_kinds_have_their_own_threshold_or_none() {
    // A kind 3 is in the threshold set at 0.05.
    assert_eq!(queued(plan(&Input { kind: 3, ..input(0.2) })).vector, [0.0, 0.0, 0.2]);
    assert_eq!(plan(&Input { kind: 3, ..input(0.05) }), Outcome::Marked);
    // A kind 5 is outside the set: anything above 0.001 goes.
    assert_eq!(queued(plan(&Input { kind: 5, ..input(0.002) })).vector, [0.0, 0.0, 0.002]);
}

#[test]
fn nothing_is_done_without_a_scale_an_acceleration_or_the_callers_byte() {
    assert_eq!(plan(&Input { scale: 0.001, ..input(1.0) }), Outcome::Nothing);
    assert_eq!(plan(&Input { scale: f32::NAN, ..input(1.0) }), Outcome::Nothing);
    assert_eq!(plan(&Input { applies: false, ..input(1.0) }), Outcome::Nothing);
    assert_eq!(plan(&Input { suppressed: true, ..input(1.0) }), Outcome::Nothing);
    assert_eq!(plan(&input(0.001)), Outcome::Nothing);
    assert_eq!(plan(&input(0.0)), Outcome::Nothing);
}

#[test]
fn a_biped_with_flag_18_set_takes_none_but_is_marked() {
    assert_eq!(plan(&Input { flag_18: true, ..input(1.0) }), Outcome::Marked);
    // A kind outside the player set ignores the flag.
    assert!(matches!(plan(&Input { kind: 5, flag_18: true, ..input(1.0) }), Outcome::Queued(_)));
}

#[test]
fn a_campaign_game_doubles_the_impulse_of_an_object_with_no_player_or_controller() {
    // 0.2 doubled is 0.4, above the biped's 0.3.
    let c = Input { campaign: true, ..input(0.2) };
    assert_eq!(queued(plan(&c)).vector, [0.0, 0.0, 0.4]);
    // A player or a controlled object keeps 0.2, which is under it.
    assert_eq!(plan(&Input { has_player: true, ..c }), Outcome::Marked);
    assert_eq!(plan(&Input { controlled: true, ..c }), Outcome::Marked);
    // A kind outside the player set is doubled whatever it has.
    let c = Input { kind: 5, campaign: true, has_player: true, ..input(0.2) };
    assert_eq!(queued(plan(&c)).vector, [0.0, 0.0, 0.4]);
}

#[test]
fn the_records_flags_carry_the_caller_the_explosive_hit_and_bit_22() {
    let all = Input { amount: 0.75, damage_flags: JPT_EXPLOSIVE | JPT_BIT_22, caller: true, ..input(0.5) };
    assert_eq!(queued(plan(&all)).flags, record::CALLER | record::EXPLOSIVE | record::BIT_22);
    // The explosive flag needs an amount above a half.
    assert_eq!(queued(plan(&Input { amount: 0.5, ..all })).flags, record::CALLER | record::BIT_22);
    assert_eq!(queued(plan(&Input { damage_flags: 0, caller: false, ..all })).flags, 0);
}

#[test]
fn the_direction_scales_by_each_component() {
    let q = queued(plan(&Input { direction: [1.0, -2.0, 0.5], ..input(0.5) }));
    assert_eq!(q.vector, [0.5, -1.0, 0.25]);
}
