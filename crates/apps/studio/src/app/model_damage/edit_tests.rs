use serde_json::json;

use super::*;

#[test]
fn an_edit_reads_as_the_table_says_it() {
    let edits: Vec<Edit> = serde_json::from_value(json!([
        {"do": "whole", "health": 200},
        {"do": "step", "part": "wheel", "state": "major", "left": 0.25, "plays": null},
        {"do": "remove", "part": "wheel", "state": "minor_damage"},
        {"do": "even"},
        {"do": "fill"},
    ]))
    .unwrap();
    let Edit::Step(step) = &edits[1] else {
        panic!("a step")
    };
    assert_eq!(step.state, Some(State::Major));
    assert_eq!(step.plays, Some(None), "null empties it");
    assert_eq!(step.at, None, "absent leaves it");
    assert_eq!(
        edits[2],
        Edit::Remove {
            part: Some("wheel".into()),
            state: State::Minor,
            section: None
        }
    );
    assert_eq!(
        serde_json::to_value(&edits[1]).unwrap()["plays"],
        serde_json::Value::Null
    );
    let back: Vec<Edit> = serde_json::from_value(serde_json::to_value(&edits).unwrap()).unwrap();
    assert_eq!(back, edits);
    for bad in [
        json!({"do": "step", "prat": "wheel"}),
        json!({"do": "order"}),
        json!({"do": "mend"}),
    ] {
        assert!(
            serde_json::from_value::<Edit>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn a_step_is_named_for_the_undo_list() {
    let step = StepEdit {
        part: Some("wheel".into()),
        state: Some(State::Major),
        ..StepEdit::default()
    };
    assert_eq!(label(&[Edit::Step(step)]), "Damage: wheel, major damage");
    assert_eq!(label(&[Edit::Even, Edit::Even]), "Damage: 2 edits");
}

#[test]
fn every_version_named_for_a_state_gets_a_step() {
    let plan = crate::app::model_damage::plan::tests::cart();
    let steps = to_fill(&plan, plan.part("lamp").unwrap());
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].state, Some(State::Destroyed));
    assert_eq!(steps[0].shows, Some(Some("lamp_destroyed".into())));
    assert!(to_fill(&plan, plan.part("wheel").unwrap()).is_empty());
}

#[test]
fn a_look_that_changed_along_with_another_is_found() {
    use crate::app::model_damage::plan::{Choice, Part};
    let look = |shows: &str| {
        vec![Part {
            name: "windshield".into(),
            section: None,
            versions: vec!["base".into(), "medium".into()],
            choices: vec![Choice { shows: Some(shows.into()), chance: 1.0, path: String::new(), hurt: Default::default() }],
        }]
    };
    let before = [look("base"), look("base"), look("base")];
    let mut section_only = look("base");
    section_only[0].section = Some(1);
    let after = [look("medium"), look("medium"), section_only];
    assert_eq!(changed_looks(&before, &after), [0, 1], "a new section is not another look");
}
