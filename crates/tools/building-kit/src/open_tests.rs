use super::*;
use crate::fixtures::{Sketch, drawn as library_of, full_set, one_room};
use crate::generate;

/// A hall 10 by 7.5, whole but for its third wall.
fn without_a_wall(library: &Library) -> Plan {
    let mut plan = one_room(10.0, 7.5);
    plan.pieces = generate(&plan, library).unwrap().placed;
    assert_eq!(gaps(&plan, library).unwrap(), []);
    plan.pieces
        .retain(|p| p.closes != "Ground floor, Hall, wall 3");
    plan
}

#[test]
fn a_gap_is_closed_by_a_piece_that_is_offered_for_it() {
    let library = library_of(Sketch::plain_set);
    let mut plan = without_a_wall(&library);
    let open = gaps(&plan, &library).unwrap();
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].closes, "Ground floor, Hall, wall 3");
    assert!(!open[0].why.is_empty());

    let whole = open[0].area;
    let mut left = whole;
    // Each time the best is kept, less is open.
    for _ in 0..8 {
        let open = gaps(&plan, &library).unwrap();
        let Some(gap) = open.first() else { break };
        let found = choices(&plan, &library, gap, &Ask::default()).unwrap();
        let Some(best) = found.ranked.first() else {
            break;
        };
        assert!(found.ranked.windows(2).all(|w| w[0].score <= w[1].score));
        assert!(best.closes >= LEAST && best.closes <= 1.0);
        plan.pieces.push(Placed {
            module: best.module.clone(),
            at: best.at,
            closes: gap.closes.clone(),
            locked: false,
            lit: false,
        });
        let now: f32 = gaps(&plan, &library).unwrap().iter().map(|g| g.area).sum();
        assert!(now < left, "{now} of {left}");
        left = now;
    }
    assert!(5.0 * left < whole, "{left} of {whole} left open");
}

#[test]
fn only_the_roles_asked_for_are_offered() {
    let library = full_set();
    let plan = without_a_wall(&library);
    let gap = &gaps(&plan, &library).unwrap()[0];
    let ask = Ask {
        roles: vec![Role::Doorway],
        whole: false,
    };
    let found = choices(&plan, &library, gap, &ask).unwrap();
    let role = |c: &Choice| library.module(&c.module).unwrap().role;
    assert!(found.ranked.iter().all(|c| role(c) == Role::Doorway));
}

#[test]
fn a_gap_that_is_not_there_is_refused() {
    let library = library_of(Sketch::plain_set);
    let plan = without_a_wall(&library);
    let mut gap = gaps(&plan, &library).unwrap()[0].clone();
    gap.closes = "Ground floor, Hall, wall 1".into();
    let why = choices(&plan, &library, &gap, &Ask::default()).unwrap_err();
    assert_eq!(
        why.to_string(),
        "Ground floor, Hall, wall 1 has no gap there."
    );
    gap.closes = "Loft".into();
    let why = choices(&plan, &library, &gap, &Ask::default()).unwrap_err();
    assert_eq!(why.to_string(), "Nothing of this building is called Loft.");
}

#[test]
fn pieces_and_their_faces_are_counted() {
    let library = library_of(Sketch::plain_set);
    let mut plan = one_room(10.0, 7.5);
    plan.pieces = generate(&plan, &library).unwrap().placed;
    let faces: usize = plan
        .pieces
        .iter()
        .map(|p| library.module(&p.module).unwrap().faces.len())
        .sum();
    let all = Counts {
        pieces: plan.pieces.len(),
        faces,
    };
    assert_eq!(counts(&plan, &library), all);
}
