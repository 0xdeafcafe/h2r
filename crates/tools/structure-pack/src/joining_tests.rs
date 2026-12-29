use super::*;
use crate::fixtures::{everything, packed_whole, ring_area};
use crate::handmade::Handmade;
use crate::level::points;
use crate::placed::{Add, Change, Placements};
use crate::{Index, Plane};

/// The invented level cut across at x of 1, with the part behind `away` from
/// the one in front: its numbers are 1 and 2.
fn halves(away: f32) -> (Placements, Packed) {
    let whole = packed_whole(&everything());
    let recipe = whole.summary.recipe.clone();
    let add = Add { key: recipe.key.clone(), at: [0.0, 0.0, 0.4], turn: 0.0, played: true.into() };
    let mut all = Placements::default();
    all.change(&Index::default(), &Change { add: vec![add], wholes: vec![recipe], ..Change::default() }).unwrap();
    let shape: Vec<[Vec3; 3]> = whole.faces.iter().map(points).collect();
    let plane = Plane { at: [1.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] };
    assert_eq!(all.slice(1, &plane, &shape), Ok(Some(2)));
    all.get_mut(2).unwrap().at[0] -= away;
    (all, whole)
}

/// Its open edges in the map.
fn lines(all: &Placements, whole: &Packed, id: u32) -> Vec<CutLine> {
    let p = all.get(id).unwrap();
    let faces: Vec<[Vec3; 3]> = p.of(whole).faces.iter().map(points).collect();
    cut_lines(p, &faces).iter().map(|line| line.stood(&p.stand())).collect()
}

fn edges(lines: &[CutLine]) -> Vec<Segment> {
    lines.iter().flat_map(CutLine::segments).collect()
}

fn shore(all: &Placements, whole: &Packed, id: u32, line: &CutLine) -> Shore {
    let p = all.get(id).unwrap();
    Shore::new(line, &p.of(whole), &p.stand(), false)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn normal(f: &HandFace) -> Vec3 {
    let [a, b, c] = f.points();
    normalize(cross(sub(b, a), sub(c, a)))
}

#[test]
fn a_cut_leaves_a_way_round_each_thing_it_went_through() {
    let (all, whole) = halves(0.0);
    let [front, back] = [1, 2].map(|id| lines(&all, &whole, id));
    let sizes: Vec<[f32; 2]> = front.iter().filter(|l| l.closed).map(CutLine::size).collect();
    assert_eq!(sizes.len(), 2, "the building and the crate: {front:?}");
    assert!(near(sizes[0][0], 10.0) && near(sizes[0][1], 4.5), "{sizes:?}");
    assert_eq!(front[0].points.len(), 4, "straight stretches have no corner along them");
    assert!(front.iter().any(|l| !l.closed && near(l.size()[1], 32.0)), "the ground ends in the cut too");
    assert!(front.iter().all(|l| l.meets(&edges(&back))), "nothing was moved");
    assert!(back.iter().all(|l| l.meets(&edges(&front))));
}

#[test]
fn what_is_moved_away_no_longer_meets_and_says_how_far_it_is() {
    let (all, whole) = halves(3.4);
    let [front, back] = [1, 2].map(|id| lines(&all, &whole, id));
    assert!(front.iter().all(|l| !l.meets(&edges(&back))));
    let [least, mean] = front[0].apart(&back[0]);
    assert!(near(least, 3.4) && near(mean, 3.4), "{least} {mean}");
}

#[test]
fn a_bridge_goes_on_from_the_edge_and_shuts_the_gap() {
    let (all, whole) = halves(3.4);
    let [front, back] = [1, 2].map(|id| lines(&all, &whole, id));
    let [a, b] = [(1, &front[0]), (2, &back[0])].map(|(id, line)| shore(&all, &whole, id, line));
    assert_eq!(a.wears().len(), 1);
    let faces = bridge(&a, &b, &Surface::default()).unwrap();
    let area: f32 = faces.iter().map(|f| ring_area(&f.points())).sum();
    assert_eq!(faces.len(), 8);
    assert!((area - 2.0 * (10.0 + 4.5) * 3.4).abs() < 0.1, "{area}");
    let middle = [0.0, 0.0, 1.75 + 0.4];
    for f in &faces {
        let out = sub(f.points()[0], middle);
        assert!(dot(normal(f), out) > 0.0, "it is seen from outside, as the building is: {f:?}");
        assert_eq!(f.wear.shader, r"shaders\human\stone_wall");
    }
    // The roof's picture is laid out by where it is, and goes on so.
    let roof = |f: &&HandFace| normal(f)[2] > 0.9 && f.corners.iter().filter(|c| near(c[0], 1.0)).count() == 2;
    let roof = faces.iter().find(roof).unwrap();
    for [x, y, _, u, v] in roof.corners {
        assert!(near(u, x) && near(v, y), "{roof:?}");
    }

    let (made, stand) = Handmade::new("Bridge", &faces).unwrap();
    let shape: Vec<[Vec3; 3]> = made.packed().faces.iter().map(|f| points(f).map(|p| stand.point(p))).collect();
    let rim = rim_of(&shape);
    assert!(front[0].meets(&rim) && back[0].meets(&rim), "both ends of it are shut");
    assert!(!front[1].meets(&rim));
}

#[test]
fn a_fill_shuts_a_building_for_whoever_sees_it() {
    let (all, whole) = halves(3.4);
    for (id, way) in [(1, -1.0), (2, 1.0)] {
        let line = &lines(&all, &whole, id)[0];
        let kept = all.get(id).unwrap().at;
        let faces = fill(&shore(&all, &whole, id, line), kept, &Surface::default()).unwrap();
        let area: f32 = faces.iter().map(|f| ring_area(&f.points())).sum();
        assert_eq!(faces.len(), 2);
        assert!(near(area, 45.0), "{area}");
        assert!(faces.iter().all(|f| normal(f)[0] * way > 0.99), "{id}: {faces:?}");
    }
    let flat = CutLine { points: vec![[0.0; 3], [1.0, 0.0, 0.0]], closed: false };
    assert!(fill(&shore(&all, &whole, 1, &flat), [0.0; 3], &Surface::default()).is_err());
}

#[test]
fn the_picture_can_be_made_larger_and_another_one() {
    let (all, whole) = halves(3.4);
    let [a, b] = [1, 2].map(|id| shore(&all, &whole, id, &lines(&all, &whole, id)[0]));
    let plain = bridge(&a, &b, &Surface::default()).unwrap();
    let wear = Wear { shader: "x\\moss".into(), ..plain[0].wear.clone() };
    let other = bridge(&a, &b, &Surface { wear: Some(wear), size: 2.0, turn: 90.0 }).unwrap();
    assert_eq!(other[0].wear.name(), "moss");
    let [[.., u, v], ..] = plain[0].corners;
    let [[.., s, t], ..] = other[0].corners;
    assert!(near(s, -v / 2.0) && near(t, u / 2.0));
}
