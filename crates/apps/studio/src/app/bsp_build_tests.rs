//! The Geometry tool's operations as values: their names, the number each
//! is dragged by, and the plane three of them work across. What they do
//! to a level is `api/tests/bsp_whole_tests.rs`'s and
//! `geometry-edit/src/whole_tests.rs`'s.
use super::*;

#[test]
fn every_operation_has_a_name_of_its_own_and_is_found_by_it() {
    for (i, op) in BuildOp::ALL.into_iter().enumerate() {
        assert_eq!(BuildOp::parse(op.id()), Some(op));
        assert!(BuildOp::ALL[..i].iter().all(|o| o.name() != op.name() && o.id() != op.id()), "{op:?}");
    }
    assert_eq!(BuildOp::parse("melt"), None);
}

#[test]
fn what_is_tried_has_a_number_to_drag_and_what_is_not_has_none() {
    for op in BuildOp::ALL {
        let mut t = BuildTools::default();
        assert_eq!(t.amount(op).is_some(), op.is_tried(), "{op:?}");
        if op.is_tried() {
            t.set_amount(op, 0.75);
            assert_eq!(t.amount(op), Some(0.75), "{op:?}");
        }
    }
    // Kept to what each can be.
    let mut t = BuildTools::default();
    t.set_amount(BuildOp::Bevel, -1.0);
    t.set_amount(BuildOp::Cut, 7.0);
    t.set_amount(BuildOp::Pull, -2.0);
    assert_eq!((t.bevel, t.cut_at, t.pull), (0.0, 0.99, -2.0), "a pull goes in too");
}

#[test]
fn the_plane_stands_at_the_selection_or_the_levels_middle_with_its_front_either_way() {
    let mut t = BuildTools::default();
    t.plane = AcrossPlane { axis: 1, offset: 0.5, ..AcrossPlane::default() };
    let centre = Some([1.0, 2.0, 3.0]);
    assert_eq!(t.plane_at(centre), ([1.0, 2.5, 3.0], [0.0, 1.0, 0.0]));
    t.plane.back = true;
    t.plane.level_centre = true;
    assert_eq!(t.plane_at(centre), ([0.0, 0.5, 0.0], [0.0, -1.0, 0.0]));
}

#[test]
fn a_plane_starts_through_the_selection_and_a_width_as_it_was_used_last() {
    let mut t = BuildTools::default();
    t.plane.offset = 3.0;
    t.pull = 2.0;
    let slice = t.started(BuildOp::Slice);
    assert_eq!((slice.op, slice.plane.offset, slice.pull), (BuildOp::Slice, 0.0, 2.0));
    assert_eq!(t.started(BuildOp::Pull).plane.offset, 3.0);
}
