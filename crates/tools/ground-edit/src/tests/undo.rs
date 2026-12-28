use super::{differing, hills, level, middle};
use crate::{Brush, Drag, Error, History, Op, Side, Stroke};

fn brushes() -> Vec<Brush> {
    vec![
        Brush::Raise { by: 2.0 },
        Brush::Smooth { amount: 0.8 },
        Brush::Flatten { to: None, amount: 0.7, side: Side::Both, lean: [0.0; 2] },
        Brush::CutOut { depth: 3.0 },
        Brush::Noise { by: 1.0, scale: 5.0, octaves: 3, seed: 9, ridged: true },
        Brush::Cliff { by: 4.0, wall: 1.5, rough: 0.6, seed: 2, facing: None },
        Brush::Hole { fill: false },
    ]
}

/// A path that bends, crosses itself and stops in one place for a while.
fn wander([x, y]: [f32; 2]) -> Vec<[f32; 2]> {
    let steps = [[-14.0, -6.0], [-6.0, 3.0], [2.0, 9.0], [2.0, 9.0], [9.0, 1.0], [-3.0, -7.0], [-9.0, 7.5], [13.0, 12.25]];
    steps.iter().map(|s| [x + s[0], y + s[1]]).collect()
}

#[test]
fn a_drag_ends_as_the_whole_stroke_would() {
    for brush in brushes() {
        let mut dragged = hills(3);
        let start = dragged.clone();
        let path = wander(middle(&dragged));
        let (mut drag, _) = Drag::begin(&mut dragged, Stroke::new(brush, vec![path[0]], 6.0)).expect("begin");
        for &p in &path[1..] {
            let before = dragged.clone();
            let change = drag.extend(&mut dragged, p).expect("extend");
            assert_eq!(change.blocks, differing(&before, &dragged), "{brush:?}");
        }
        let mut whole = start.clone();
        whole.apply(&Op::Stroke(drag.stroke().clone())).expect("whole");
        assert_eq!(dragged, whole, "{brush:?}");
        let edit = drag.finish();
        dragged.replay(&edit.inverse()).expect("undo the drag as one step");
        assert_eq!(dragged, start, "{brush:?}");
    }
}

#[test]
fn pulling_a_hill_up_and_down_ends_as_the_last_height() {
    let mut g = hills(2);
    let start = g.clone();
    let at = middle(&g);
    let hill = |by: f32, radius: f32| Stroke::new(Brush::Raise { by }, vec![at], radius);
    let (mut drag, _) = Drag::begin(&mut g, hill(1.0, 6.0)).expect("begin");
    for (by, radius) in [(3.0, 6.0), (5.0, 9.0), (3.4, 5.0)] {
        drag.set(&mut g, hill(by, radius)).expect("set");
    }
    let mut once = start.clone();
    once.apply(&Op::Stroke(hill(3.4, 5.0))).expect("once");
    assert_eq!(g, once);
    drag.cancel(&mut g).expect("cancel");
    assert_eq!(g, start);
}

#[test]
fn a_refused_drag_step_leaves_the_stroke_as_it_was() {
    let mut g = level(2);
    let at = [32.0, 32.0];
    // Low ground in the same block as the hill, so the block runs out first.
    g.apply(&Op::Stroke(Stroke::new(Brush::Raise { by: -10.0 }, vec![[50.0, 50.0]], 4.0))).expect("a pit");
    let (mut drag, _) = Drag::begin(&mut g, Stroke::new(Brush::Raise { by: 2.0 }, vec![at], 6.0)).expect("begin");
    let before = g.clone();
    assert!(drag.extend(&mut g, [f32::NAN, 0.0]).is_err());
    assert!(drag.set(&mut g, Stroke::new(Brush::Raise { by: 126.5 }, vec![at], 10.0)).is_err());
    assert_eq!(g, before);
    assert_eq!(drag.stroke().path.len(), 1);
}

#[test]
fn undo_and_redo_walk_the_whole_history() {
    let mut g = hills(3);
    let at = middle(&g);
    let mut history = History::default();
    let mut states = vec![g.clone()];
    for (k, brush) in brushes().into_iter().enumerate() {
        let path = vec![[at[0] + k as f32, at[1]], [at[0], at[1] + 9.0]];
        let change = g.apply(&Op::Stroke(Stroke::new(brush, path, 7.0))).expect("stroke");
        history.push(format!("step {k}"), change.edit);
        states.push(g.clone());
    }
    assert_eq!(history.undo_name(), Some("step 6"));
    for state in states.iter().rev().skip(1) {
        history.undo(&mut g).expect("undo").expect("a step");
        assert_eq!(g, *state);
    }
    assert!(history.undo(&mut g).expect("undo").is_none());
    for state in &states[1..] {
        history.redo(&mut g).expect("redo").expect("a step");
        assert_eq!(g, *state);
    }
    assert!(history.redo(&mut g).expect("redo").is_none());
}

#[test]
fn an_edit_from_another_state_is_refused() {
    let mut g = hills(2);
    let at = middle(&g);
    let hill = Op::Stroke(Stroke::new(Brush::Raise { by: 2.0 }, vec![at], 6.0));
    let edit = g.apply(&hill).expect("first").edit;
    g.apply(&hill).expect("second");
    let before = g.clone();
    assert_eq!(g.replay(&edit.inverse()), Err(Error::Stale));
    assert_eq!(g.replay(&edit), Err(Error::Stale));
    assert_eq!(g, before);
}
