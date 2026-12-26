use std::collections::BTreeMap;

use ground_edit::Ground;

use super::{body, bowls, laid, lake, river, shaped};
use crate::{Laid, Level, Look, Shape, Sheet, Waters};

fn mesh(ground: &Ground, laid: &Laid, most: usize) -> Sheet {
    let look = Waters::default().look(&laid.look).expect("a look");
    let sheet = laid.mesh(ground, &look, most).expect("a mesh");
    assert!(sheet.triangles.len() <= most, "{} triangles", sheet.triangles.len());
    for t in &sheet.triangles {
        assert!(area(&sheet, t) > 0.0, "{t:?} is not seen from above");
    }
    for v in &sheet.vertices {
        assert!((0.0..=1.0).contains(&v.waves) && (0.0..=1.0).contains(&v.foam), "{v:?}");
    }
    sheet
}

fn area(sheet: &Sheet, t: &[u32; 3]) -> f64 {
    let [a, b, c] = t.map(|i| sheet.vertices[i as usize].at.map(f64::from));
    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
}

/// Every line of a sheet, and how many triangles have it.
fn lines(sheet: &Sheet) -> BTreeMap<[u32; 2], usize> {
    let mut out = BTreeMap::new();
    for t in &sheet.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *out.entry([a.min(b), a.max(b)]).or_default() += 1;
        }
    }
    out
}

fn long(sheet: &Sheet, [a, b]: [u32; 2]) -> f32 {
    let (a, b) = (sheet.vertices[a as usize].at, sheet.vertices[b as usize].at);
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[test]
fn a_lake_has_no_cracks_and_ends_under_the_bank() {
    let ground = bowls();
    let pools = laid(&ground, vec![lake([20.0, 32.0], 1.0)]);
    let sheet = mesh(&ground, &pools.all[0], 65_536);
    let lines = lines(&sheet);
    for (line, count) in &lines {
        assert!(*count <= 2, "{count} triangles on one line");
        // With one triangle it is the sheet's edge, and the ground hides it.
        if *count == 1 {
            for i in line {
                let v = sheet.vertices[*i as usize];
                assert!(v.shore < 0.0 && v.depth < 0.0, "the edge is seen at {v:?}");
            }
        }
    }
    // Fine by the shore, larger in the middle.
    let near = |line: &[u32; 2]| line.map(|i| sheet.vertices[i as usize].shore);
    let by =
        lines.keys().filter(|l| near(l).iter().all(|s| s.abs() < 1.0)).map(|l| long(&sheet, *l)).fold(0.0, f32::max);
    let open = lines.keys().filter(|l| near(l).iter().all(|&s| s > 4.0)).map(|l| long(&sheet, *l)).fold(0.0, f32::max);
    assert!(by < 1.2 && open > 1.4, "{by} by the shore, {open} in the open");
    // The other hollow has none of it.
    assert!(sheet.vertices.iter().all(|v| v.at[0] < 34.0));
}

#[test]
fn fewer_triangles_make_a_coarser_shore() {
    let ground = bowls();
    let pools = laid(&ground, vec![lake([20.0, 32.0], 1.0)]);
    let (many, few) = (mesh(&ground, &pools.all[0], 65_536), mesh(&ground, &pools.all[0], 200));
    assert!(few.triangles.len() < many.triangles.len() && !few.triangles.is_empty());
    assert!(pools.all[0].mesh(&ground, &Look::presets()[0], 3).is_err());
}

#[test]
fn a_sea_goes_on_past_the_map() {
    let mut ground = shaped(2, |x, _| x / 8.0 - 4.0);
    ground.apply(&ground_edit::Op::Water { level: Some(0.0) }).expect("a level");
    let waters = Waters { level: Level { past: 200.0, ..Level::default() }, ..Waters::default() };
    let pools = waters.lay(&ground).expect("laid");
    let sheet = mesh(&ground, &pools.all[0], 65_536);
    for (a, lo, hi) in [(0, -200.0, 264.0), (1, -200.0, 264.0)] {
        assert!(sheet.vertices.iter().any(|v| v.at[a] == lo) && sheet.vertices.iter().any(|v| v.at[a] == hi));
    }
    // Waves rise away from the shore, and foam lies at it.
    let at = |x: f32, y: f32| {
        let away = |v: &&crate::Vertex| (v.at[0] - x).hypot(v.at[1] - y);
        *sheet.vertices.iter().min_by(|a, b| away(a).total_cmp(&away(b))).expect("some")
    };
    let (shore, open) = (at(31.5, 30.0), at(6.0, 30.0));
    assert!(open.waves > 0.95 && open.foam == 0.0, "{open:?}");
    assert!(shore.waves < 0.2 && shore.foam > 0.5, "{shore:?}");
}

#[test]
fn an_outline_is_filled_to_its_corners() {
    // An L, clockwise, off the map.
    let points = vec![[-60.0, 0.0], [-60.0, 20.0], [-50.0, 20.0], [-50.0, 10.0], [-30.0, 10.0], [-30.0, 0.0]];
    let ground = shaped(1, |_, _| 0.0);
    let pools = laid(&ground, vec![body("pool", Shape::Outline { points, z: 2.0 })]);
    let sheet = mesh(&ground, &pools.all[0], 4_096);
    let whole: f64 = sheet.triangles.iter().map(|t| area(&sheet, t)).sum();
    assert!((whole - 400.0).abs() < 1e-3, "{whole}");
    assert!(sheet.vertices.iter().all(|v| v.at[2] == 2.0 && v.depth == 4.0 && v.foam == 0.0));
}

#[test]
fn a_river_is_a_strip_that_flows_with_it() {
    let ground = shaped(2, |_, y| 0.05 * y);
    let bent = |width: f32| {
        let path = [([12.0, 56.0], width), ([30.0, 20.0], width), ([50.0, 50.0], width)];
        laid(&ground, vec![river(&path, 1.0)])
    };
    // The bend is tighter than this one is wide, so its inner side gives way.
    let sheet = mesh(&ground, &bent(26.0).all[0], 65_536);
    assert!(lines(&sheet).values().all(|&n| n <= 2));
    let few = mesh(&ground, &bent(6.0).all[0], 100);
    assert!(few.triangles.len() > 20);
    let first = sheet.vertices[0];
    assert!(first.flow[1] < 0.0, "{first:?}");
}
