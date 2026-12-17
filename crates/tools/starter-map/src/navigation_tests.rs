use crate::navigation::connected;
use map::TagId;
use tags::pathfinding::{PathfindingData, Ref};

fn floors() -> PathfindingData {
    let tile = |x: f32| [[x, 0., 0.], [x + 1., 0., 0.], [x + 1., 1., 0.], [x, 1., 0.]];
    // Surface zero is isolated so keeping the pair must renumber both sectors.
    pathfind::corridor::from_quads(&[tile(4.), tile(0.), tile(1.)]).unwrap()
}

#[test]
fn anchor_keeps_the_linked_floor_and_preserves_collision_surface_indices() {
    let pf = connected(TagId(1), &floors(), [1.5, 0.5, 0.04]).unwrap();
    assert_eq!(pf.refs, [Ref::NONE, Ref::sector(0), Ref::sector(1)]);
    assert_eq!(pf.sectors.len(), 2);
    assert!(
        pf.links
            .iter()
            .any(|link| matches!((link.left_sector, link.right_sector), (0, 1) | (1, 0)))
    );
    assert!(pf.validate(Some(3)).is_empty());
}

#[test]
fn anchor_can_choose_the_smaller_island() {
    let pf = connected(TagId(1), &floors(), [4.5, 0.5, 0.04]).unwrap();
    assert_eq!(pf.refs, [Ref::sector(0), Ref::NONE, Ref::NONE]);
    assert_eq!(pf.sectors.len(), 1);
    assert!(pf.validate(Some(3)).is_empty());
}

#[test]
fn anchor_needs_ground_within_vertical_reach() {
    let pf = floors();
    for anchor in [[3., 0.5, 0.], [0.5, 0.5, 10.]] {
        assert!(connected(TagId(1), &pf, anchor).is_err(), "{anchor:?}");
    }
}
