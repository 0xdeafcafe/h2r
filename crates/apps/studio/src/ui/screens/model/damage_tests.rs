use super::*;
use crate::app::model_damage::plan::tests::cart;

fn step_of(edit: &Edit) -> &StepEdit {
    match edit {
        Edit::Step(e) => e,
        other => panic!("{other:?} is no step"),
    }
}

#[test]
fn a_column_is_a_state_and_a_row_a_part() {
    let plan = cart();
    assert_eq!([0, 1, 2, 6, 7].map(state_of), [None, None, Some(State::New), Some(State::Destroyed), None]);
    assert_eq!([0, 1, 2, 9].map(|row| part_of(&plan, row)), [None, Some("wheel"), Some("hull"), None]);
}

#[test]
fn a_step_that_comes_with_the_whole_is_made_again_when_it_gets_a_number() {
    let plan = cart();
    let edits = comes_at(&plan, Some("wheel"), State::Destroyed, 0.1);
    let [Edit::Remove { part, state, section }, made] = edits.as_slice() else { panic!("{edits:?}") };
    assert_eq!((part.as_deref(), *state, section.as_deref()), (Some("wheel"), State::Destroyed, Some("whole")));
    let made = step_of(made);
    assert_eq!((made.left, made.section.as_ref()), (Some(0.1), None), "in the health of its own");
    assert_eq!(made.shows, Some(None), "it still shows nothing there");
}

#[test]
fn a_step_dragged_onto_another_trades_when_they_come() {
    let plan = cart();
    // The hull shows major at half and medium at a quarter.
    assert_eq!(plan.out_of_order("hull"), [State::Medium, State::Major]);
    let edits = traded(&plan, "hull", State::Major, State::Medium);
    let left: Vec<_> = edits.iter().map(|e| (step_of(e).state, step_of(e).left)).collect();
    assert_eq!(left, [(Some(State::Major), Some(0.25)), (Some(State::Medium), Some(0.5))]);
    assert!(traded(&plan, "hull", State::Major, State::Destroyed).is_empty(), "there is no step there");
    assert!(traded(&plan, "wheel", State::Destroyed, State::Medium).is_empty(), "that one comes with the whole");
}

#[test]
fn a_number_moves_the_step_where_it_is() {
    let plan = cart();
    let edits = comes_at(&plan, Some("wheel"), State::Medium, 0.6);
    let [moved] = edits.as_slice() else { panic!("{edits:?}") };
    let moved = step_of(moved);
    assert_eq!((moved.left, moved.section.as_deref(), &moved.shows), (Some(0.6), Some("wheel_all"), &None));
}

#[test]
fn a_new_step_shows_the_version_named_for_its_state() {
    let plan = cart();
    let edits = made(&plan, Some("lamp"), State::Destroyed, 0.0);
    let new = step_of(&edits[0]);
    assert_eq!(new.shows, Some(Some("lamp_destroyed".to_owned())));
    assert_eq!((new.left, new.section.as_ref()), (Some(0.0), None));
    // With none by that name it stays as it is.
    let edits = made(&plan, Some("hull"), State::Destroyed, 0.0);
    assert_eq!(step_of(&edits[0]).shows, Some(Some("base".to_owned())));
}

#[test]
fn a_thing_nothing_hurts_starts_with_health_for_every_part() {
    let plan = Plan { known: false, ..cart() };
    let edits = started(&plan);
    assert!(matches!(edits[0], Edit::Whole { health: Some(h), .. } if h == START));
    let shares = edits.iter().filter(|e| matches!(e, Edit::Part { share: Some(s), .. } if (*s - 0.333).abs() < 1e-6)).count();
    assert_eq!(shares, 3);
    assert_eq!(edits.last(), Some(&Edit::Fill { part: None }));
}
