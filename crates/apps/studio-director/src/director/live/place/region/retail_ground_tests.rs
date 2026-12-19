use super::*;

/// A synthetic window: `f(x, y)` heights, holes where it gives NaN.
fn window(f: impl Fn(f32, f32) -> f32, label: u8) -> Window {
    let mut heights = vec![0.; N * N];
    for r in 0..N {
        for c in 0..N {
            heights[r * N + c] = f(c as f32 * STEP, r as f32 * STEP);
        }
    }
    let fill = heights.iter().filter(|z| !z.is_nan()).count() as f32 / (N * N) as f32;
    let ground = heights.iter().map(|z| if z.is_nan() { 0 } else { label }).collect();
    Window { origin: [0., 0.], tops: vec![f32::NAN; N * N], heights, ground, fill, inside: 0. }
}

fn hills() -> Window {
    window(|x, y| 3. * (x / 9.).sin() * (y / 11.).cos(), 2)
}

fn slope_with_pit() -> Window {
    // A 10 wu rise along x with a hole (a pond, say) off the route's line.
    window(|x, y| if (x - 40.).hypot(y - 12.) < 6. { f32::NAN } else { x * 10. / 64. }, 3)
}

#[test]
fn retail_ground_turns_are_bijections() {
    for t in 0..8u8 {
        let mut seen = vec![false; N * N];
        for r in 0..N {
            for c in 0..N {
                let (a, b) = turn(c, r, t);
                assert!(!seen[b * N + a], "turn {t} repeats a sample");
                seen[b * N + a] = true;
            }
        }
    }
}

#[test]
fn retail_ground_fill_keeps_floor_and_closes_holes() {
    let w = slope_with_pit();
    let (h, hole) = fill(&w);
    assert!(h.iter().all(|z| z.is_finite()));
    for k in 0..N * N {
        if !hole[k] {
            assert_eq!(h[k], w.heights[k]);
        }
    }
    // The pond fills between its rims' heights.
    let k = 24 * N + 80;
    assert!(hole[k] && h[k] > 4.5 && h[k] < 8., "{}", h[k]);
}

#[test]
fn retail_ground_variation_stays_within_the_relief_range() {
    let (a, b) = (hills(), slope_with_pit());
    let (ra, rb) = (a.relief(), b.relief());
    for seed in 1..12u32 {
        let turns = [(seed % 8) as u8, ((seed * 3) % 8) as u8];
        let v = vary(&a, &b, turns, [2., 40.], seed);
        let lo = 0.8 * ra.min(rb) - 1e-3;
        let hi = 1.2 * ra.max(rb) + 1e-3;
        assert!(v.relief >= lo && v.relief <= hi, "seed {seed}: relief {} outside {lo}..{hi}", v.relief);
        // A narrow family range wins over the sources' own.
        let v = vary(&a, &b, turns, [7., 8.], seed);
        assert!(v.relief >= 7. - 1e-3 && v.relief <= 8. + 1e-3, "seed {seed}: relief {}", v.relief);
        assert_eq!(v.heights.len(), S * S);
    }
    // Not a copy: two seeds differ, and neither is source a levelled.
    let (v1, v2) = (vary(&a, &b, [0, 0], [2., 40.], 1), vary(&a, &b, [0, 0], [2., 40.], 2));
    assert_ne!(v1.heights, v2.heights);
    assert_eq!(v1, vary(&a, &b, [0, 0], [2., 40.], 1));
}

#[test]
fn retail_ground_route_is_reachable() {
    let (a, b) = (hills(), slope_with_pit());
    for seed in 1..6u64 {
        let v = vary(&a, &b, [(seed % 8) as u8, ((seed + 3) % 8) as u8], [2., 40.], seed as u32);
        let r = finish(Style::Delta, &v, seed);
        assert!(r.route_ok, "seed {seed}: route blocked");
        let (first, last) = (r.route[0], *r.route.last().unwrap());
        assert!(first[0] < 0.01 && (first[1] - MID).abs() < 0.01, "enters at {first:?}");
        assert!((last[0] - WIDTH).abs() < 0.01 && (last[1] - MID).abs() < 0.01, "leaves at {last:?}");
        assert!(r.reach > 0.5, "seed {seed}: reach {}", r.reach);
        assert_eq!(r.patches.len(), PATCHES * PATCHES);
        assert!(r.patches.iter().all(|p| p.weights.chunks(4).all(|w| w.iter().map(|&x| u32::from(x)).sum::<u32>() == 255)));
    }
}

fn model(clustering: f32) -> Model {
    Model {
        family: "delta".into(),
        relief: [1., 5., 10., 20., 40.],
        classes: vec![
            ClassModel {
                class: 1,
                windows_with: 1.,
                local_density: 3.,
                window_density: [0.; 3],
                nearest: [1., 2.5, 5.],
                clustering,
                slope_preference: [1.; 4],
                height_preference: [1.; 4],
                dz: [-0.5, -0.2, 0.],
                tags: vec![("instance:boulder_giant_b".into(), 0.6), ("instance:boulder_small_b".into(), 0.4)],
            },
            ClassModel {
                class: 0,
                windows_with: 1.,
                local_density: 1.,
                window_density: [0.; 3],
                nearest: [4., 8., 14.],
                clustering: 1.2,
                slope_preference: [2., 1., 0.5, 0.1],
                height_preference: [1.; 4],
                dz: [-2., -0.4, 0.],
                tags: vec![(r"scenarios\objects\nature\trees\tree_ancient\tree_branch\tree_branch".into(), 0.6), (r"scenarios\objects\nature\trees\tree_ancient\tree_ancient_large\tree_ancient_large".into(), 0.4)],
            },
        ],
    }
}

fn mean_nn(objs: &[&Object]) -> f32 {
    let d: Vec<f32> = objs
        .iter()
        .enumerate()
        .map(|(i, a)| objs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1])).fold(f32::INFINITY, f32::min))
        .collect();
    d.iter().sum::<f32>() / d.len().max(1) as f32
}

#[test]
fn retail_ground_placement_follows_the_statistics() {
    let v = vary(&hills(), &hills(), [0, 1], [2., 40.], 3);
    let r = finish(Style::Delta, &v, 3);
    let h = Heights(r.heights.clone());
    let plan = region_plan(&r);
    let area = r.reached.iter().filter(|x| **x).count() as f32;
    let (mut clumped, mut spread) = (0., 0.);
    for seed in 1..6u64 {
        let objs = place(Style::Delta, &model(0.2), &h, &r.reached, &plan, seed);
        let boulders: Vec<&Object> = objs.iter().filter(|o| o.class == 1).collect();
        let trees: Vec<&Object> = objs.iter().filter(|o| o.class == 0).collect();
        // About the local density: 3 and 1 per 1000 wu², ±30%, some lost to gaps.
        let want = 3. / 1000. * area;
        assert!(boulders.len() as f32 >= want * 0.5 && boulders.len() as f32 <= want * 1.3 + 1., "boulders {} want {want}", boulders.len());
        assert!(!trees.is_empty() && trees.len() as f32 <= area / 1000. * 1.3 + 1.);
        // Only tags the map can spawn; the instanced giant boulder became granite.
        for o in &objs {
            assert!(o.tag.starts_with("scen:"));
            assert!(spawnable(Style::Delta, o.class).iter().any(|t| o.tag[5..] == **t), "{}", o.tag);
            assert!(!o.tag.contains("tree_branch"));
            // Clear of the route.
            let d = plan.iter().map(|q| (q[0] - o.pos[0]).hypot(q[1] - o.pos[1])).fold(f32::INFINITY, f32::min);
            assert!(d >= clearance(o.class) - 1.5, "{} {d} from the route", o.tag);
            // Standing on the ground, sunk at most 0.6.
            let g = h.sample(o.pos[0], o.pos[1]);
            assert!(o.pos[2] <= g + 1e-3 && o.pos[2] >= g - 0.61);
        }
        // Spread trees keep their least gap.
        for (i, a) in trees.iter().enumerate() {
            for b in &trees[i + 1..] {
                assert!((a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]) >= 4. - 1e-3);
            }
        }
        clumped += mean_nn(&boulders);
        let even = place(Style::Delta, &model(1.3), &h, &r.reached, &plan, seed);
        spread += mean_nn(&even.iter().filter(|o| o.class == 1).collect::<Vec<_>>());
    }
    assert!(clumped < spread * 0.8, "clumped {clumped} spread {spread}");
}

#[test]
fn retail_ground_tags_map_to_spawnable_scenery() {
    let m = &model(0.2).classes[0];
    let w = tag_weights(Style::Delta, m);
    let large = w.iter().find(|(t, _)| t.ends_with("boulder_granite_large")).unwrap().1;
    let small = w.iter().find(|(t, _)| t.ends_with("boulder_granite_small")).unwrap().1;
    assert!((large - 0.6).abs() < 1e-5 && (small - 0.4).abs() < 1e-5);
    // Beach trees are Coagulation's own.
    let palm = ClassModel { class: 0, tags: vec![("instance:palmtree_c".into(), 1.)], ..Default::default() };
    assert!(tag_weights(Style::Beach, &palm).iter().all(|(t, _)| t.contains("tree_red")));
    // Nothing spawnable for an unplaced class.
    assert!(tag_weights(Style::Beach, &ClassModel { class: 3, ..Default::default() }).is_empty());
}

#[test]
fn retail_ground_reads_its_files() {
    let w = hills();
    let mut v = rt::window_json(&w);
    v["map"] = "m".into();
    v["family"] = "delta".into();
    v["scenery"] = serde_json::json!([]);
    let sources = read_sources(&format!("{v}\n")).unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].family, "delta");
    let models = read_models(
        r#"{"families":[{"family":"delta","relief":[1,2,3,4,5],"classes":[{"class":"tree","windows_with":0.1,"local_density":2,"nearest":[1,2,3],"clustering":0.5,"slope_preference":[1,1,1,1],"height_preference":[1,1,1,1],"dz":[0,0,0],"tags":[{"tag":"t","share":1}]}]}]}"#,
    )
    .unwrap();
    assert_eq!(models[0].relief, [1., 2., 3., 4., 5.]);
    assert_eq!(models[0].classes[0].class, 0);
    assert_eq!(models[0].classes[0].tags, vec![("t".to_owned(), 1.)]);
    // And the build draws on them.
    let two = [sources[0].clone(), sources[0].clone()];
    let b = build(Style::Delta, &two, &models, 4).unwrap();
    assert!(b.region.route_ok);
    assert_eq!(build(Style::Delta, &two, &models, 4).unwrap(), b);
}

#[test]
fn retail_ground_places_at_the_dressed_window_density() {
    let v = vary(&hills(), &hills(), [0, 1], [2., 40.], 3);
    let r = finish(Style::Delta, &v, 3);
    let h = Heights(r.heights.clone());
    let plan = region_plan(&r);
    let area = r.reached.iter().filter(|x| **x).count() as f32;
    let mut m = model(1.3);
    m.classes.truncate(1);
    m.classes[0].window_density = [1., 6., 6.];
    let n = place(Style::Delta, &m, &h, &r.reached, &plan, 5).len() as f32;
    let want = 6. / 1000. * area;
    assert!(n >= want * 0.6 && n <= want + 1., "{n} placed, want {want}");
}
