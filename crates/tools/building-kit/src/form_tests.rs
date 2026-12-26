use super::*;
use crate::fixtures::{STONE, drawn, full_set, one_room};
use crate::need::needs;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_thick_wall_may_be_used_from_both_sides() {
    let library = drawn(|s| s.bays(4, 0.0, 0.0));
    let forms = Forms::new(&library);
    assert_eq!(forms.walls.len(), 2);
    for form in &forms.walls {
        assert!(near(form.width(), 2.5) && near(form.height, 3.0) && form.both);
        assert!(form.fill > 0.99);
    }
    // One bay stands for its kind: one with a neighbour on both sides.
    let known = |j: &&Join| matches!(j.across, Across::Module { .. });
    let rep = &library.modules[forms.walls[0].module];
    assert_eq!(rep.joins.iter().filter(known).count(), 2);
    // From the pilasters' side the wall's own plane is the front.
    let from_front = forms.walls.iter().find(|f| f.front - f.rear < 0.6);
    assert!(near(
        from_front.unwrap().front - from_front.unwrap().rear,
        0.5
    ));
}

#[test]
fn a_wall_with_one_side_is_used_from_it() {
    let library = drawn(|s| s.wall_y(0.0, [0.0, 4.0], [0.0, 3.0], true, STONE));
    let forms = Forms::new(&library);
    assert_eq!(forms.walls.len(), 1);
    assert!(!forms.walls[0].both);
}

#[test]
fn a_form_stands_where_it_is_laid() {
    let library = full_set();
    let forms = Forms::new(&library);
    let mut plan = one_room(8.0, 6.0);
    // A slanted wall.
    plan.floors[0].rooms[0].outline = vec![[0.0, 0.0], [8.0, 6.0], [0.0, 6.0]];
    for need in needs(&plan).iter().filter(|n| n.wall.is_some()) {
        for form in forms.walls.iter().chain(&forms.doors) {
            for mirror in [false, true] {
                let at = form.lay(need, mirror, 1.5, 0.25, 0.1);
                let found = form.on(need, &at).unwrap();
                let want = [1.5, 1.5 + form.width(), 0.25, 0.1];
                assert!(
                    (0..4).all(|k| near(found[k], want[k])),
                    "{found:?} {want:?}"
                );
                // What it is measured by is where its faces are.
                let faces = faces(&library.modules[form.module], &at);
                let along = span(faces.iter().flatten().map(|p| need.place(*p)[0]));
                assert!(near(along[0], want[0]) && near(along[1], want[1]));
                // And it shows its front to the room.
                let mut on = need.sheet();
                need.draw(&faces, &mut on);
                assert!(on.count() > 0);
            }
        }
    }
}

#[test]
fn a_doorways_sill_is_found_along_it() {
    let library = full_set();
    let forms = Forms::new(&library);
    // Its reveals are no side to use it from.
    let [form] = &forms.doors[..] else {
        panic!("{:?}", forms.doors)
    };
    let way = library.modules[form.module].door.unwrap();
    for mirror in [false, true] {
        assert!(near(form.along(mirror, way.sill), 0.75));
    }
}

#[test]
fn a_flight_climbs_from_its_foot() {
    let library = full_set();
    let forms = Forms::new(&library);
    let [f] = &forms.flights[..] else {
        panic!("{:?}", forms.flights)
    };
    assert!(near(f.rise, 3.5) && near(f.run, 7.0));
    let m = &library.modules[f.module];
    let foot = m.placed.point([f.foot[0], f.foot[1], 0.0]);
    assert!(near(foot[0], 0.0) && near(foot[1], 1.5) && near(foot[2], 0.0));
    let up = m.placed.vector([f.toward[0], f.toward[1], 0.0]);
    assert!(up[0] > 0.999);
}

#[test]
fn a_slab_is_a_floor_and_a_ceiling() {
    let library = drawn(|s| s.slab(0.0, 0.0, [5.0, 2.5]));
    let forms = Forms::new(&library);
    assert!(near(forms.floors[0].level, 0.5) && near(forms.ceilings[0].level, 0.0));
    assert!(forms.floors[0].fill > 0.99 && forms.walls.is_empty());
}
