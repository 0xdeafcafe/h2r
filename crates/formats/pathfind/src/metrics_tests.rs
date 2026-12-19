use super::*;

fn quad(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Vec<V3> {
    vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]]
}

fn wall(a: [f32; 2], b: [f32; 2], z0: f32, z1: f32) -> Vec<V3> {
    vec![[a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1], [a[0], a[1], z1]]
}

fn hist(p: &Profile, name: &str) -> Vec<f32> {
    let i = HISTOGRAMS.iter().position(|h| h.0 == name).unwrap();
    p.histograms[i].clone()
}

#[test]
fn an_open_plain_is_exposed_flat_and_far_sighted() {
    let p = measure(&[quad(-60., -60., 60., 60., 0.)], &Options::default()).unwrap();
    assert!(p.samples > 1000);
    assert_eq!(*hist(&p, "ceiling").last().unwrap(), 1.);
    assert_eq!(*hist(&p, "sightline").last().unwrap(), 1.);
    assert_eq!(hist(&p, "slope")[0], 1.);
    assert_eq!(hist(&p, "relief")[0], 1.);
}

#[test]
fn a_low_room_is_covered_and_confined() {
    let mut soup = vec![quad(0., 0., 6., 6., 0.), quad(0., 0., 6., 6., 2.)];
    soup.push(wall([0., 0.], [6., 0.], 0., 2.));
    soup.push(wall([6., 0.], [6., 6.], 0., 2.));
    soup.push(wall([6., 6.], [0., 6.], 0., 2.));
    soup.push(wall([0., 6.], [0., 0.], 0., 2.));
    let p = measure(&soup, &Options { bounds: Some(([0.1, 0.1], [5.9, 5.9])), ..Options::default() }).unwrap();
    // Half the samples stand under the 2-unit roof, half on top of it.
    let ceiling = hist(&p, "ceiling");
    assert!(ceiling[0] > 0.4 && ceiling[3] > 0.4, "{ceiling:?}");
    let clearance = hist(&p, "clearance");
    assert!(clearance[0] + clearance[1] > 0.4, "{clearance:?}");
    // Two tiers two units apart.
    assert_eq!(hist(&p, "step")[1], 1.);
    // Under the roof is inside, on top of it outside.
    assert_eq!(hist(&p, "inside.ceiling")[0], 1.);
    assert_eq!(hist(&p, "outside.ceiling")[3], 1.);
    let span = hist(&p, "inside.span");
    assert!((span[1] + span[2] - 1.).abs() < 1e-4, "{span:?}");
}

#[test]
fn a_profile_is_at_zero_distance_from_itself_and_far_from_its_opposite() {
    let plain = measure(&[quad(-60., -60., 60., 60., 0.)], &Options::default()).unwrap();
    let mut soup = vec![quad(0., 0., 6., 6., 0.), quad(0., 0., 6., 6., 1.)];
    soup.push(wall([0., 0.], [6., 0.], 0., 1.));
    soup.push(wall([6., 0.], [6., 6.], 0., 1.));
    soup.push(wall([6., 6.], [0., 6.], 0., 1.));
    soup.push(wall([0., 6.], [0., 0.], 0., 1.));
    let room = measure(&soup, &Options { bounds: Some(([0.1, 0.1], [5.9, 5.9])), ..Options::default() }).unwrap();
    assert_eq!(distance(&plain, &plain), 0.);
    assert!(distance(&plain, &room) > 0.2);
    let both = mean(&[plain.clone(), room.clone()]).unwrap();
    assert!(distance(&both, &plain) < distance(&room, &plain));
}

#[test]
fn regions_limit_the_samples_to_their_floors() {
    let soup = [quad(-60., -60., 60., 60., 0.)];
    let all = measure(&soup, &Options::default()).unwrap();
    let some = measure_in(&soup, &[quad(0., 0., 12., 12., 0.)], &Options::default()).unwrap();
    assert!(some.samples * 20 < all.samples, "{} vs {}", some.samples, all.samples);
}

#[test]
fn an_empty_class_on_one_side_is_the_farthest_apart() {
    let plain = measure(&[quad(-60., -60., 60., 60., 0.)], &Options::default()).unwrap();
    let mut roofed = plain.clone();
    let i = HISTOGRAMS.iter().position(|h| h.0 == "inside.ceiling").unwrap();
    roofed.histograms[i] = vec![1., 0., 0., 0.];
    assert_eq!(per_histogram(&plain, &roofed)[i], 1.);
}

#[test]
fn a_square_yard_is_symmetric_and_an_l_is_less_so() {
    let square = tiles(&[quad(0., 0., 24., 24., 0.)], None, None, &Options::default());
    let sym = FEATURES.iter().position(|f| *f == "symmetry").unwrap();
    assert!(square[0].features[sym] > 0.95, "{:?}", square[0].features);
    let ell = tiles(&[quad(0., 0., 24., 8., 0.), quad(0., 8., 8., 24., 0.)], None, None, &Options::default());
    assert!(ell[0].features[sym] < 0.8, "{:?}", ell[0].features);
}

#[test]
fn ground_types_come_from_material_names_and_reach_the_tile() {
    assert_eq!(GROUNDS[usize::from(ground_of("scenarios\\shaders\\deltatemple\\ground_moss_a"))], "earth");
    assert_eq!(GROUNDS[usize::from(ground_of("beach_sand_wet"))], "sand");
    assert_eq!(GROUNDS[usize::from(ground_of("cliff_sandstone"))], "rock");
    assert_eq!(GROUNDS[usize::from(ground_of("forerunner_floor_panel"))], "built");
    let t = tiles(&[quad(0., 0., 24., 24., 0.)], Some(&[1]), None, &Options::default());
    let sand = FEATURES.iter().position(|f| *f == "ground.sand").unwrap();
    assert_eq!(t[0].features[sand], 1.);
}

#[test]
fn separate_spaces_are_separate_tiles_and_cluster_apart() {
    // An open pad and a low, walled room far away from it.
    let mut soup = vec![quad(0., 0., 30., 30., 0.)];
    soup.extend([quad(200., 0., 206., 6., 0.), quad(200., 0., 206., 6., 2.)]);
    soup.push(wall([200., 0.], [206., 0.], 0., 2.));
    soup.push(wall([206., 0.], [206., 6.], 0., 2.));
    soup.push(wall([206., 6.], [200., 6.], 0., 2.));
    soup.push(wall([200., 6.], [200., 0.], 0., 2.));
    let t = tiles(&soup, None, Some(&[quad(0., 0., 30., 30., 0.), quad(200., 0., 206., 6., 0.)]), &Options::default());
    assert_eq!(t.len(), 1, "the 6 wu room has too few samples for a space");
    let mut f: Vec<Vec<f32>> = (0..10).map(|i| vec![0.1 + i as f32 * 0.001, 0.9]).collect();
    f.extend((0..10).map(|i| vec![0.9 - i as f32 * 0.001, 0.1]));
    let (c, g) = cluster(&f, 2, 7);
    assert_eq!(c.len(), 2);
    assert!(g[..10].iter().all(|&x| x == g[0]) && g[10..].iter().all(|&x| x == g[10]) && g[0] != g[10]);
}
