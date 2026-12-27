use super::{checked, hills, level, middle};
use crate::{Area, Climber, Error, Ground, Op, Regenerate, Style};

fn new(style: Style, seed: u32) -> Regenerate {
    Regenerate::new(Area::All, style, seed)
}

fn made(style: Style, seed: u32) -> Ground {
    let mut g = level(2);
    g.apply(&Op::Regenerate(new(style, seed))).unwrap_or_else(|e| panic!("{style:?}: {e}"));
    g
}

/// Every height, low to high, in world units.
fn sorted(g: &Ground) -> Vec<f32> {
    let mut z: Vec<f32> = (0..g.rows()).flat_map(|r| (0..g.columns()).map(move |c| (c, r))).map(|(c, r)| g.z(c, r)).collect();
    z.sort_by(f32::total_cmp);
    z
}

#[test]
fn every_style_makes_ground_and_a_seed_is_itself() {
    for style in Style::ALL {
        let mut g = level(2);
        let change = checked(&mut g, &Op::Regenerate(new(style, 7)));
        assert_eq!(change.blocks.len(), 4, "{style:?}");
        let z = sorted(&g);
        let rise = z[z.len() - 1] - z[0];
        assert!((3.0..40.0).contains(&rise), "{style:?} rises {rise}");
        assert!(g != made(style, 8), "{style:?}: another seed is another ground");
    }
}

#[test]
fn a_canyon_is_high_ground_cut_through_the_middle() {
    for seed in [1, 2, 3] {
        let g = made(Style::Canyon, seed);
        let [x, y] = middle(&g);
        let floor = g.at_place([x, y]).expect("on it").z;
        let z = sorted(&g);
        assert!(floor < 4.0, "seed {seed}: the floor is at {floor}");
        assert!(z[z.len() - 1] > 11.0, "seed {seed}: the top is at {}", z[z.len() - 1]);
    }
}

#[test]
fn a_mesa_has_a_flat_floor_and_a_top_in_the_middle() {
    for seed in [1, 2, 3] {
        let g = made(Style::Mesa, seed);
        let top = g.at_place(middle(&g)).expect("on it").z;
        assert!(top > 6.0, "seed {seed}: the middle is at {top}");
        let z = sorted(&g);
        assert!(z[z.len() / 10] < 3.0, "seed {seed}: a tenth of it is low, up to {}", z[z.len() / 10]);
    }
}

/// What a car climbs here is this test's own: a Warthog's is not known.
fn fits(g: &Ground, c: usize, r: usize) -> bool {
    let car = Climber { name: "car".into(), width: 2.0, tall: None, slope: Some(25.0), step: None };
    (r - 1..=r + 1).all(|r| (c - 1..=c + 1).all(|c| g.passable(c, r, &car) == Some(true)))
}

/// The cells a car gets to from the middle, on a map of the size levels are.
fn reached(style: Style, seed: u32) -> (Ground, Vec<[usize; 2]>) {
    let mut g = level(5);
    g.apply(&Op::Regenerate(new(style, seed))).expect("new ground");
    let [w, h] = [g.columns() - 1, g.rows() - 1];
    let mut seen = vec![false; w * h];
    let mut cells = vec![[w / 2, h / 2]];
    seen[h / 2 * w + w / 2] = true;
    let mut k = 0;
    while k < cells.len() {
        let [c, r] = cells[k];
        for [c, r] in [[c - 1, r], [c + 1, r], [c, r - 1], [c, r + 1]] {
            let inside = c > 0 && r > 0 && c < w - 1 && r < h - 1;
            if inside && !seen[r * w + c] && fits(&g, c, r) {
                seen[r * w + c] = true;
                cells.push([c, r]);
            }
        }
        k += 1;
    }
    (g, cells)
}

#[test]
fn a_car_gets_through_a_canyon_and_out_of_it() {
    for seed in [1, 2, 3] {
        let (g, cells) = reached(Style::Canyon, seed);
        let last = [g.columns() - 3, g.rows() - 3];
        // Along the floor, to two sides of the map.
        let floor: Vec<_> = cells.iter().filter(|p| g.z(p[0], p[1]) < 3.0).collect();
        let sides = [
            floor.iter().any(|p| p[0] == 1),
            floor.iter().any(|p| p[1] == 1),
            floor.iter().any(|p| p[0] == last[0]),
            floor.iter().any(|p| p[1] == last[1]),
        ];
        assert!(sides.iter().filter(|&&s| s).count() >= 2, "seed {seed}: {sides:?}");
        // The ground above, over half the map, is on both sides.
        let high = cells.iter().filter(|p| g.z(p[0], p[1]) > 9.0).count();
        assert!(high * 20 > last[0] * last[1] * 9, "seed {seed}: it gets to {high} cells above");
    }
}

#[test]
fn a_car_gets_down_from_the_middle_mesa() {
    for seed in [1, 2, 3] {
        let (g, cells) = reached(Style::Mesa, seed);
        let low = cells.iter().filter(|p| g.z(p[0], p[1]) < 3.0).count();
        assert!(low * 3 > g.columns() * g.rows(), "seed {seed}: it gets to {low} cells below");
    }
}

#[test]
fn a_car_gets_to_nearly_all_open_ground() {
    for style in [Style::Hills, Style::Coast, Style::SnowRidges] {
        for seed in [1, 2] {
            let (g, cells) = reached(style, seed);
            let [w, h] = [g.columns() - 1, g.rows() - 1];
            let dry = |c: usize, r: usize| style != Style::Coast || g.z(c, r) > 0.0;
            let open = (0..w * h)
                .map(|i| [i % w, i / w])
                .filter(|&[c, r]| c > 0 && r > 0 && c < w - 1 && r < h - 1)
                .filter(|&[c, r]| dry(c, r) && fits(&g, c, r))
                .count();
            let got = cells.iter().filter(|p| dry(p[0], p[1])).count();
            assert!(got * 10 >= open * 9, "{style:?} {seed}: it gets to {got} of {open} cells");
        }
    }
}

/// The highest place, and the highest at least 40 units from it.
fn two_tops(g: &Ground) -> [f32; 2] {
    let all = || (0..g.rows()).flat_map(|r| (0..g.columns()).map(move |c| [c, r]));
    let top = all().max_by_key(|p| g.height(p[0], p[1])).expect("samples");
    let far = |p: &[usize; 2]| p[0].abs_diff(top[0]).pow(2) + p[1].abs_diff(top[1]).pow(2) > 80 * 80;
    let next = all().filter(far).map(|p| g.z(p[0], p[1])).fold(f32::MIN, f32::max);
    [g.z(top[0], top[1]), next]
}

#[test]
fn one_hill_and_one_ridge_stand_over_the_others() {
    for style in [Style::Hills, Style::SnowRidges] {
        for seed in [1, 2] {
            let mut g = level(5);
            g.apply(&Op::Regenerate(new(style, seed))).expect("new ground");
            let [top, next] = two_tops(&g);
            assert!(top > 13.0 && top > next * 1.2, "{style:?} {seed}: {top}, and then {next}");
        }
    }
}

#[test]
fn a_coast_has_cliffs_by_the_sea() {
    for seed in [1, 2, 3] {
        let mut g = level(5);
        g.apply(&Op::Regenerate(new(Style::Coast, seed))).expect("new ground");
        let [w, h] = [g.columns() - 1, g.rows() - 1];
        let by_the_sea = |c: usize, r: usize| {
            let near = |v: usize, most: usize| (v.saturating_sub(28)..=(v + 28).min(most)).step_by(4);
            near(r, h).any(|r| near(c, w).any(|c| g.z(c, r) < 0.0))
        };
        let steep = |c: usize, r: usize| {
            let p = g.place(c, r).map(|v| v as f32 + 0.25);
            g.at_place(p).is_some_and(|p| p.z > 0.5 && p.z < 8.0 && p.slope > 45.0)
        };
        let cells = (0..w * h).map(|i| (i % w, i / w)).filter(|&(c, r)| steep(c, r) && by_the_sea(c, r)).count();
        assert!(cells > 400, "seed {seed}: {cells} cells of cliff by the sea");
    }
}

#[test]
fn a_coast_has_a_sea_and_a_beach_that_can_be_walked() {
    for seed in [1, 2, 3] {
        let g = made(Style::Coast, seed);
        assert_eq!(g.water(), Some(0.0), "it had no water, and is all of the map");
        let z = sorted(&g);
        let under = z.iter().filter(|&&v| v < 0.0).count() * 100 / z.len();
        assert!((15..=85).contains(&under), "seed {seed}: {under}% is under water");
        // The ground up to a unit over the sea is the beach.
        let [w, h] = [g.columns() - 1, g.rows() - 1];
        let mut slopes: Vec<f32> = (0..w * h)
            .map(|i| g.place(i % w, i / w).map(|v| v as f32 + 0.25))
            .filter_map(|p| g.at_place(p))
            .filter(|p| p.z > 0.0 && p.z < 1.0)
            .map(|p| p.slope)
            .collect();
        slopes.sort_by(f32::total_cmp);
        assert!(slopes.len() > 300, "seed {seed}: {} cells of beach", slopes.len());
        let half = slopes[slopes.len() / 2];
        assert!(half < 14.0, "seed {seed}: half the beach is steeper than {half} degrees");
    }
}

#[test]
fn a_coast_uses_the_water_there_is_and_floods_no_other_ground() {
    let mut g = level(2);
    checked(&mut g, &Op::Water { level: Some(3.0) });
    checked(&mut g, &Op::Regenerate(new(Style::Coast, 4)));
    assert_eq!(g.water(), Some(3.0));
    let z = sorted(&g);
    assert!(z[0] < 2.0 && z[z.len() - 1] > 5.0, "{} to {}", z[0], z[z.len() - 1]);
    // In a part of the map, the water is the caller's to add.
    let mut g = level(3);
    let area = Area::Circle { at: middle(&g), radius: 30.0 };
    checked(&mut g, &Op::Regenerate(Regenerate { area, ..new(Style::Coast, 4) }));
    assert_eq!(g.water(), None);
}

#[test]
fn it_is_as_high_as_it_is_told_and_where() {
    let mut g = level(2);
    let told = Regenerate { rise: Some(30.0), scale: Some(40.0), level: Some(-50.0), ..new(Style::Hills, 2) };
    checked(&mut g, &Op::Regenerate(told));
    let z = sorted(&g);
    let (lo, hi) = (z[0], z[z.len() - 1]);
    assert!(lo > -53.0 && lo < -40.0 && hi < -14.0 && hi - lo > 12.0, "{lo} to {hi}");
}

#[test]
fn it_can_stop_part_way() {
    let mut g = hills(2);
    let whole = new(Style::SnowRidges, 3);
    let half = Regenerate { stop: Some(6), ..whole.clone() };
    let mut part = g.clone();
    checked(&mut part, &Op::Regenerate(half));
    checked(&mut g, &Op::Regenerate(whole.clone()));
    assert!(part != g);
    for stop in [0, whole.steps() + 1] {
        let op = Op::Regenerate(Regenerate { stop: Some(stop), ..whole.clone() });
        assert!(matches!(g.apply(&op), Err(Error::Bad { .. })), "{stop}");
    }
}

#[test]
fn new_ground_that_cannot_be_is_refused() {
    let mut g = level(1);
    let plain = new(Style::Mesa, 1);
    for r in [
        Regenerate { rise: Some(0.0), ..plain.clone() },
        Regenerate { rise: Some(200.0), ..plain.clone() },
        Regenerate { scale: Some(2.0), ..plain.clone() },
        Regenerate { level: Some(9_000.0), ..plain.clone() },
        Regenerate { soft: -1.0, ..plain.clone() },
    ] {
        assert!(matches!(g.apply(&Op::Regenerate(r.clone())), Err(Error::Bad { .. })), "{r:?}");
    }
    assert!(g == level(1));
}

#[test]
fn weather_ops_read_back_from_json() {
    for json in [
        r#"{"op":"erode","area":"all","rain":1,"time":3}"#,
        r#"{"op":"regenerate","area":{"circle":{"at":[16,16],"radius":12}},"style":"snow_ridges","seed":9}"#,
    ] {
        let op: Op = serde_json::from_str(json).expect(json);
        let text = serde_json::to_string(&op).expect("writes");
        assert_eq!(serde_json::from_str::<Op>(&text).expect("reads"), op, "{text}");
        checked(&mut level(1), &op);
    }
}
