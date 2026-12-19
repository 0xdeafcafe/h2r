use super::*;

fn quad(x0: f32, y0: f32, x1: f32, y1: f32, z: impl Fn(f32, f32) -> f32) -> Vec<V3> {
    vec![[x0, y0, z(x0, y0)], [x1, y0, z(x1, y0)], [x1, y1, z(x1, y1)], [x0, y1, z(x0, y1)]]
}

#[test]
fn terrain_sampler_reads_heights_and_holes() {
    // A flat floor over the west half at z 2, a ramp rising 0.25 per wu
    // over the east half's south quarter, nothing else.
    let flat = quad(0., 0., 32., 64., |_, _| 2.);
    let ramp = quad(32., 0., 64., 16., |x, _| 2. + (x - 32.) * 0.25);
    let s = Sampler::new(&[(flat.clone(), 2), (ramp.clone(), 3)], &[flat, ramp]);
    let w = s.window([0., 0.]);
    assert_eq!(w.heights.len(), N * N);
    assert!((w.at(10, 100) - 2.).abs() < 1e-4);
    assert_eq!(w.ground[100 * N + 10], 2);
    // x = 48 (column 96), y = 8 (row 16): 2 + 16 * 0.25.
    assert!((w.at(96, 16) - 6.).abs() < 1e-3, "{}", w.at(96, 16));
    assert_eq!(w.ground[16 * N + 96], 3);
    assert!(w.at(96, 100).is_nan());
    assert_eq!(w.ground[100 * N + 96], 0);
    assert!((w.fill - 0.625).abs() < 0.02, "{}", w.fill);
    assert_eq!(w.inside, 0.);
    assert!((w.slope(48., 8.).unwrap() - 0.25f32.atan().to_degrees()).abs() < 0.5);
    // The east edge may fall outside the ramp: up to one sample short.
    assert!(w.relief() > 7.8 && w.relief() <= 8. + 1e-3, "{}", w.relief());
}

#[test]
fn terrain_sampler_takes_the_top_floor_and_sees_cover() {
    let low = quad(0., 0., 64., 64., |_, _| 0.);
    let deck = quad(10., 10., 20., 20., |_, _| 5.);
    let roof = quad(40., 40., 50., 50., |_, _| 3.);
    // The roof is seen but no floor: its underside covers the ground.
    let s = Sampler::new(&[(low.clone(), 2), (deck.clone(), 5)], &[low, deck, roof]);
    assert_eq!(s.floor_at(15., 15.), Some((5., 5)));
    assert_eq!(s.floor_at(45., 45.), Some((0., 2)));
    assert_eq!(s.top_at(45., 45.), Some(3.));
    assert!(s.covered(45., 45., 0.));
    assert!(!s.covered(30., 30., 0.));
    let w = s.window([0., 0.]);
    assert!(w.inside > 0.01 && w.inside < 0.1, "{}", w.inside);
    // Walls never count as floors.
    let wall = vec![[0., 0., 0.], [10., 0., 0.], [10., 0., 5.], [0., 0., 5.]];
    assert!(Sampler::new(&[(wall, 3)], &[]).floor_at(5., 0.).is_none());
}

#[test]
fn terrain_windows_keep_only_filled_outside_ground() {
    let field = quad(0., 0., 128., 64., |_, _| 0.);
    let roof = quad(64., 0., 128., 64., |_, _| 4.);
    let s = Sampler::new(&[(field.clone(), 2)], &[field, roof]);
    let ws = s.windows(64., 0.5, 0.15);
    assert_eq!(ws.len(), 1);
    assert_eq!(ws[0].origin, [0., 0.]);
}

#[test]
fn terrain_edge_distance_signs() {
    let half = quad(0., 0., 32., 64., |_, _| 0.);
    let w = Sampler::new(&[(half.clone(), 2)], &[half]).window([0., 0.]);
    let e = w.edge_distance();
    // 12 wu inside the floor, 12 wu out over the hole.
    assert!((e[64 * N + 40] - 12.).abs() <= 0.6, "{}", e[64 * N + 40]);
    assert!((e[64 * N + 88] + 12.).abs() <= 0.6, "{}", e[64 * N + 88]);
}

#[test]
fn terrain_classes_by_tag() {
    let c = |t: &str| CLASSES[class_of(t)];
    assert_eq!(c("scenarios\\objects\\nature\\trees\\tree_ancient\\tree_ancient_large\\tree_ancient_large"), "tree");
    assert_eq!(c("scenarios\\objects\\nature\\trees\\tree_ancient\\tree_bush\\tree_bush"), "bush");
    assert_eq!(c("scenarios\\objects\\nature\\boulders\\granite\\giant\\boulder_granite_giant"), "boulder");
    assert_eq!(c("scenarios\\objects\\solo\\deltatemple\\statue_shard_large\\statue_shard_large"), "shard");
    assert_eq!(c("scenarios\\objects\\nature\\rocks\\rock_flat\\rock_flat"), "rock");
    assert_eq!(c("scenarios\\objects\\solo\\deltatemple\\lamp\\lamp"), "other");
    assert_eq!(c("objects\\weapons\\support_high\\rocket_launcher\\rocket_launcher"), "other");
    // Instanced geometry, by its placement's name.
    assert_eq!(c("instance:boulder_narrow01"), "boulder");
    assert_eq!(c("instance:flat_rock"), "rock");
    assert_eq!(c("instance:capsule_m"), "other");
    assert_eq!(c("scenarios\\objects\\nature\\trees\\tree_redalder\\redalder_saplingm\\redalder_saplingm"), "tree");
}

fn field_window() -> Window {
    let f = quad(0., 0., 64., 64., |x, _| x * 0.05);
    Sampler::new(&[(f.clone(), 2)], &[f]).window([0., 0.])
}

#[test]
fn terrain_family_stats_density_and_clustering() {
    let w = field_window();
    // Trees on an 8 wu lattice spread out; boulders in tight clumps cluster.
    let mut scenery = Vec::new();
    for j in 0..8 {
        for i in 0..8 {
            scenery.push(("objects\\nature\\trees\\tree_a\\tree_a".to_owned(), [4. + i as f32 * 8., 4. + j as f32 * 8., 1.], 0., 0.));
        }
    }
    for c in [[10., 10.], [50., 20.], [30., 50.]] {
        for k in 0..5 {
            let a = k as f32 * 1.2566;
            scenery.push(("objects\\nature\\boulders\\b\\boulder_b".to_owned(), [c[0] + a.cos(), c[1] + a.sin(), 0.5], 0., 1.5));
        }
    }
    let ps = placements(&w, &scenery);
    assert_eq!(ps.len(), 79);
    assert!(ps.iter().all(|p| p.dz.is_some() && p.edge > 0.));
    // The same window twice (overlap) must not double count.
    let s = family_stats("test", &[("m".into(), w.clone(), ps.clone()), ("m".into(), w, ps)]);
    assert_eq!(s.windows, 2);
    assert!((s.floor_area - 64.5 * 64.5).abs() < 70., "{}", s.floor_area);
    let tree = s.classes.iter().find(|c| CLASSES[c.class] == "tree").unwrap();
    let boulder = s.classes.iter().find(|c| CLASSES[c.class] == "boulder").unwrap();
    assert_eq!(tree.count, 64);
    assert_eq!(boulder.count, 15);
    assert!((tree.density - 64. / s.floor_area * 1000.).abs() < 1e-3);
    assert!((tree.nearest[1] - 8.).abs() < 1e-3);
    // One window holds them all (the twin counts as a second, as dense).
    assert!((tree.window_density[1] - tree.density).abs() < 1e-2, "{:?}", tree.window_density);
    assert!(tree.clustering > 1.5, "{}", tree.clustering);
    assert!(boulder.clustering < 0.5, "{}", boulder.clustering);
    assert_eq!(boulder.scale, [1.5; 3]);
    assert_eq!(tree.scale, [1.; 3]);
    // The trees stand evenly, so no slope bin is preferred much.
    assert!(tree.on_floor == 1.);
    assert_eq!(tree.tags[0].0, "objects\\nature\\trees\\tree_a\\tree_a");
    let json = family_json(&s);
    assert_eq!(json["classes"][0]["class"], "tree");
}

#[test]
fn terrain_window_json_round_trips() {
    let w = field_window();
    let back = window_from_json(&window_json(&w)).unwrap();
    assert_eq!(back.origin, w.origin);
    assert!(back.heights.iter().zip(&w.heights).all(|(a, b)| (a - b).abs() < 0.006 || (a.is_nan() && b.is_nan())));
    let p = placements(&w, &[("objects\\nature\\trees\\t\\t".into(), [5., 6., 1.], 0.5, 0.)]);
    let q = placement_from_json(&placement_json(&p[0])).unwrap();
    assert_eq!(q.class, 0);
    assert!((q.at[0] - 5.).abs() < 1e-3 && (q.yaw - 0.5).abs() < 1e-3);
}
