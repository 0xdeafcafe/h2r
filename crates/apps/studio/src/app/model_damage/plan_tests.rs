//! An invented cart: a hull and a wheel with sections of their own, a tyre
//! that is part of the wheel, and a whole whose end takes the wheel off.

use serde_json::{Value, json};

use super::*;
use crate::app::model_damage::edit::Edit;

fn step(left: f32, part: &str, state: &str) -> Value {
    json!({
        "damage_threshold": left, "region": part, "new_state": state, "flags": [],
        "constraint_damage_type": "none", "response_type": "receives_all_damage",
    })
}

fn section(name: &str, share: f32, flags: Value, steps: Vec<Value>) -> Value {
    json!({"name": name, "vitality_percentage": share, "flags": flags, "instant_responses": steps})
}

pub(crate) fn cart_fields() -> Value {
    let state = |state: &str, shows: &str| json!({"state": state, "permutation_name": shows, "property_flags": []});
    let blur = json!({"state": "major_damage", "permutation_name": "major_blur", "property_flags": ["blurred"]});
    json!({
        "materials": [
            {"material_name": "hull_metal", "damage_section": 1},
            {"material_name": "wheel_metal", "damage_section": 2},
            {"material_name": "wheel_rubber", "damage_section": 3},
        ],
        "new_damage_info": [{
            "maximum_vitality": 200.0, "maximum_shield_vitality": 0.0, "stun_time": 2.0, "recharge_time": 10.0,
            "indirect_damage_section_index": 1, "flags": [],
            "damage_seats": [{"seat_label": "driver", "direct_damage_scale": 0.8}],
            "damage_constraints": [{"damage_constraint_name": "", "damage_constraint_group_name": "axle"}],
            "damage_sections": [
                section("main", 1.0, json!(["takes_full_damage_when_object_dies"]), vec![
                    step(0.0, "wheel", "destroyed"),
                    step(0.0, "", "default"),
                ]),
                section("body", 0.5, json!([]), vec![
                    step(0.75, "hull", "minor_damage"),
                    step(0.5, "hull", "major_damage"),
                    step(0.25, "hull", "medium_damage"),
                ]),
                section("wheel_all", 0.25, json!([]), vec![
                    step(0.5, "wheel", "medium_damage"),
                    step(0.0, "wheel", "major_damage"),
                ]),
                section("tyre", 0.1, json!([]), vec![step(0.0, "wheel", "minor_damage")]),
            ],
        }],
        "regions": [
            {"name": "hull", "permutations": [{"name": "base"}, {"name": "medium"}, {"name": "major"}]},
            {"name": "lamp", "permutations": [{"name": "base"}, {"name": "major_blur"}, {"name": "lamp_destroyed"}]},
            {"name": "wheel", "permutations": [{"name": "base"}, {"name": "medium"}, {"name": "major"}, {"name": "major_blur"}]},
        ],
        "variants": [{"name": "default", "regions": [
            {"region": "wheel", "permutations": [{"permutation": "base", "probability": 1.0, "states": [
                blur, state("medium_damage", "medium"), state("major_damage", "major"), state("destroyed", ""),
            ]}]},
            {"region": "hull", "permutations": [{"permutation": "base", "probability": 1.0, "states": [
                state("medium_damage", "medium"), state("major_damage", "major"),
            ]}]},
        ]}],
    })
}

pub(crate) fn cart() -> Plan {
    Plan::from_fields(&cart_fields(), Some(0))
}

#[test]
fn a_part_has_the_section_most_of_its_steps_are_in() {
    let plan = cart();
    let names: Vec<&str> = plan.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        ["wheel", "hull", "lamp"],
        "the look's order, then the rest"
    );
    assert_eq!(plan.whole, Some(0));
    assert_eq!(plan.section(Some("wheel")).unwrap().name, "wheel_all");
    assert_eq!(plan.section(Some("hull")).unwrap().name, "body");
    assert!(plan.section(Some("lamp")).is_none());
    assert_eq!(plan.points(plan.section(Some("wheel")).unwrap()), 50.0);
    assert_eq!(plan.sections[3].hit_by, ["wheel_rubber"]);
    assert_eq!(plan.groups, ["axle"]);
}

#[test]
fn a_cell_says_when_its_step_comes() {
    let plan = cart();
    let when = |part: Option<&str>, s: State| plan.step(part, s).map(|t| plan.when(part, t));
    assert_eq!(when(Some("wheel"), State::Major).as_deref(), Some("0%"));
    assert_eq!(
        when(Some("wheel"), State::Minor).as_deref(),
        Some("with tyre")
    );
    assert_eq!(
        when(Some("wheel"), State::Destroyed).as_deref(),
        Some("with it all")
    );
    assert_eq!(when(Some("lamp"), State::Major), None);
    assert_eq!(
        plan.steps(None, State::Destroyed).len(),
        1,
        "what the whole does by itself"
    );
    assert_eq!(plan.steps(None, State::Major).len(), 0);
}

#[test]
fn a_version_is_the_still_one() {
    let plan = cart();
    let wheel = plan.part("wheel").unwrap();
    assert_eq!(
        wheel
            .version(Some("base"), State::Major)
            .unwrap()
            .shows
            .as_deref(),
        Some("major"),
        "not the blur"
    );
    assert_eq!(
        wheel.version(None, State::Destroyed).unwrap().shows,
        None,
        "nothing is drawn"
    );
    assert!(wheel.version(None, State::Minor).is_none());
    let lamp = plan.part("lamp").unwrap();
    assert_eq!(lamp.named_for(State::Destroyed), Some("lamp_destroyed"));
    assert_eq!(lamp.named_for(State::Major), None, "a blur is no damage");
}

#[test]
fn what_is_wrong_is_marked_with_its_remedy() {
    let plan = cart();
    assert_eq!(plan.out_of_order("hull"), [State::Medium, State::Major]);
    assert!(plan.out_of_order("wheel").is_empty());
    let of = |part: &str| {
        plan.warnings()
            .into_iter()
            .filter(|w| w.part.as_deref() == Some(part))
            .collect::<Vec<_>>()
    };
    let hull = of("hull");
    assert_eq!(
        hull[0].words,
        "hull looks worse at 50% than at 25%. Drag a step to put it in order"
    );
    assert_eq!(
        hull[0].offer.as_ref().unwrap().1,
        [Edit::Order {
            part: "hull".into()
        }]
    );
    assert_eq!(hull[1].words, "hull has no version for minor damage");
    let lamp = of("lamp");
    assert_eq!(lamp[0].words, "lamp has a version no step shows: lamp_destroyed");
    assert_eq!(lamp[0].offer.as_ref().unwrap().0, "Show them");
}

#[test]
fn a_model_without_damage_is_a_plan_with_only_parts() {
    let plan = Plan::from_fields(
        &json!({"regions": [{"name": "one", "permutations": [{"name": "base"}]}]}),
        None,
    );
    assert!(!plan.known);
    assert_eq!(plan.parts.len(), 1);
    assert!(plan.warnings().is_empty());
}
