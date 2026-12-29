//! Shores of ground made up for them. The water stands at 1 but where it says
//! so.

use super::*;

const LEVEL: f32 = 1.0;
const UP: Point = [0.0, 0.0, 1.0];
const SHORE: Shore = Shore { reach: 1.5, foam: 1.0, waves: 0.24 };

/// Two triangles over four corners that go round.
fn quad(p: [Point; 4]) -> [Triangle; 2] {
    [[p[0], p[1], p[2]], [p[0], p[2], p[3]]]
}

fn level(lo: [f32; 2], hi: [f32; 2], z: f32) -> [Triangle; 2] {
    quad([[lo[0], lo[1], z], [hi[0], lo[1], z], [hi[0], hi[1], z], [lo[0], hi[1], z]])
}

fn put(ground: &mut Ground, faces: [Triangle; 2], facing: Point) {
    for face in faces {
        ground.face(face, facing);
    }
}

/// A closed box, as a quay or a post is.
fn block(ground: &mut Ground, lo: Point, hi: Point) {
    let at = |x: usize, y: usize, z: usize| [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]];
    put(ground, level([lo[0], lo[1]], [hi[0], hi[1]], hi[2]), UP);
    put(ground, level([lo[0], lo[1]], [hi[0], hi[1]], lo[2]), [0.0, 0.0, -1.0]);
    for x in 0..2 {
        put(ground, quad([at(x, 0, 0), at(x, 1, 0), at(x, 1, 1), at(x, 0, 1)]), [x as f32 * 2.0 - 1.0, 0.0, 0.0]);
    }
    for y in 0..2 {
        put(ground, quad([at(0, y, 0), at(1, y, 0), at(1, y, 1), at(0, y, 1)]), [0.0, y as f32 * 2.0 - 1.0, 0.0]);
    }
}

/// Sand that rises by one in four along x and meets the water at x = 8.
fn beach() -> Ground {
    let mut ground = Ground::default();
    let z = |x: f32| LEVEL + (x - 8.0) / 4.0;
    put(&mut ground, quad([[-8.0, 0.0, z(-8.0)], [16.0, 0.0, z(16.0)], [16.0, 16.0, z(16.0)], [-8.0, 16.0, z(-8.0)]]), UP);
    ground
}

fn water() -> [Triangle; 2] {
    level([0.0, 0.0], [16.0, 16.0], LEVEL)
}

fn painted(ground: &Ground, water: &[Triangle], shore: &Shore) -> Map {
    let on = reaches(ground, water, shore).expect("ground by the water");
    paint(ground, water, on, FINEST, shore)
}

/// Waves, foam and how much shows at a place, 0 to 1.
fn at(map: &Map, p: [f32; 2]) -> [f32; 3] {
    let f = map.frame;
    let [u, v] = f.uv(p);
    let texel = ((v * f.height as f32) as usize).min(f.height - 1) * f.width + ((u * f.width as f32) as usize).min(f.width - 1);
    [0, 2, 3].map(|c| f32::from(map.levels[0][texel * 4 + c]) / 255.0)
}

fn field(ground: &Ground, water: &[Triangle]) -> Field {
    Field::of(ground, water, Frame::over([[0.0; 2], [16.0; 2]], FINEST), 16.0)
}

fn measured(field: &Field, p: [f32; 2]) -> [f32; 2] {
    let f = field.frame;
    let i = ((p[1] - f.lo[1]) / f.texel) as usize * f.width + ((p[0] - f.lo[0]) / f.texel) as usize;
    [field.depth[i], field.shore[i]]
}

#[test]
fn a_beach_fades_to_clear_with_foam_along_it_and_waves_further_out() {
    let ground = beach();
    let field = field(&ground, &water());
    for x in [1.0f32, 4.0, 6.0, 7.5] {
        let [depth, shore] = measured(&field, [x, 9.0]);
        assert!((depth - (8.0 - x) / 4.0).abs() < 0.05, "{depth} deep at {x}");
        assert!((shore - (8.0 - x)).abs() < 0.1, "{shore} from the shore at {x}");
    }
    let map = painted(&ground, &water(), &SHORE);
    let [waves, _, shows] = at(&map, [7.95, 9.0]);
    assert!(shows < 0.02 && waves < 0.02, "clear and still at its bank: {shows} {waves}");
    assert_eq!(at(&map, [9.0, 9.0])[2], 0.0, "and past it");
    let [waves, lies, shows] = at(&map, [2.0, 9.0]);
    assert_eq!([waves, lies, shows], [1.0, 0.0, 1.0], "open water");
    let row: Vec<[f32; 3]> = (0..16).map(|k| at(&map, [8.0 - 0.25 * k as f32, 9.0])).collect();
    assert!(row.windows(2).all(|p| p[1][2] >= p[0][2] && p[1][0] >= p[0][0]), "no step back on the way out: {row:?}");
    assert!(row.windows(2).all(|p| p[1][2] - p[0][2] < 0.35), "and no line: {row:?}");
    assert!(row[1][1] > 0.4 && row[2][1] > 0.4 && row[7][1] < 0.01, "foam lies by the bank: {row:?}");
}

#[test]
fn a_harbour_wall_has_a_line_of_foam_and_no_fade() {
    let mut ground = Ground::default();
    put(&mut ground, level([0.0, 0.0], [16.0, 16.0], -3.0), UP);
    block(&mut ground, [8.03, -1.0, -3.0], [20.0, 17.0, 2.0]);
    let field = field(&ground, &water());
    assert_eq!(measured(&field, [7.95, 9.0])[0], 4.0);
    assert_eq!(measured(&field, [8.2, 9.0])[0], 4.0, "inside it is as deep as beside it");
    let map = painted(&ground, &water(), &SHORE);
    for x in [7.95, 8.2] {
        let [_, lies, shows] = at(&map, [x, 9.0]);
        assert_eq!(shows, 1.0, "at {x}");
        assert!(lies > 0.3, "{lies} at {x}");
    }
    assert!(at(&map, [7.6, 9.0])[1] < 0.02, "a thin line");
}

#[test]
fn water_goes_on_under_a_pier_and_foams_round_its_posts() {
    let mut ground = Ground::default();
    put(&mut ground, level([0.0, 0.0], [16.0, 16.0], -2.0), UP);
    block(&mut ground, [2.0, 6.0, 1.5], [14.0, 10.0, 1.8]);
    block(&mut ground, [7.5, 7.5, -2.0], [8.5, 8.5, 1.5]);
    // An awning with no underside, as some of a level's things are.
    put(&mut ground, level([1.0, 1.0], [5.0, 5.0], 3.0), UP);
    let field = field(&ground, &water());
    assert_eq!(measured(&field, [4.0, 8.0])[0], 3.0, "under the deck");
    assert_eq!(measured(&field, [3.0, 3.0])[0], 3.0, "under the awning");
    let map = painted(&ground, &water(), &SHORE);
    assert_eq!(at(&map, [4.0, 8.0]), [1.0, 0.0, 1.0]);
    assert_eq!(at(&map, [3.0, 3.0]), [1.0, 0.0, 1.0]);
    assert!(at(&map, [7.4, 8.0])[1] > 0.4, "by the post");
    assert_eq!(at(&map, [2.05, 8.0])[1], 0.0, "and not by the deck's edge");
}

#[test]
fn a_cave_is_water_to_its_walls() {
    let mut ground = beach();
    // Rock over the beach, seen from below.
    put(&mut ground, level([0.0, 0.0], [16.0, 16.0], 4.0), [0.0, 0.0, -1.0]);
    let map = painted(&ground, &water(), &SHORE);
    assert_eq!(at(&map, [2.0, 9.0]), [1.0, 0.0, 1.0]);
    assert!(at(&map, [7.95, 9.0])[2] < 0.02);
}

#[test]
fn water_with_no_bottom_is_deep_and_open_sea_needs_no_map() {
    assert_eq!(reaches(&Ground::default(), &water(), &SHORE), None);
    let mut deep = Ground::default();
    put(&mut deep, level([0.0, 0.0], [16.0, 16.0], -20.0), UP);
    assert_eq!(reaches(&deep, &water(), &SHORE), None);
    let mut post = Ground::default();
    block(&mut post, [7.5, 7.5, -2.0], [8.5, 8.5, 1.5]);
    let field = field(&post, &water());
    assert_eq!(measured(&field, [3.0, 3.0])[0], DEEP);
    let [lo, hi] = reaches(&post, &water(), &SHORE).unwrap();
    assert!(lo[0] > 5.0 && hi[0] < 11.0, "only round the post: {lo:?} {hi:?}");
}

#[test]
fn a_sea_s_own_surface_is_not_its_bed() {
    let mut ground = beach();
    put(&mut ground, level([-8.0, 0.0], [16.0, 16.0], LEVEL), UP);
    assert_eq!(field(&ground, &water()).depth, field(&beach(), &water()).depth);
}

#[test]
fn a_stream_is_measured_from_its_own_slope() {
    // It falls by one in eight along y between banks at x = 4 and x = 12.
    let z = |y: f32| 3.0 - y / 8.0;
    let water = quad([[2.0, 0.0, z(0.0)], [14.0, 0.0, z(0.0)], [14.0, 16.0, z(16.0)], [2.0, 16.0, z(16.0)]]);
    let mut ground = Ground::default();
    for [a, b] in [[[0.0, 1.0], [8.0, -1.0]], [[8.0, -1.0], [16.0, 1.0]]] {
        let p = |[x, d]: [f32; 2], y: f32| [x, y, z(y) + d];
        put(&mut ground, quad([p(a, 0.0), p(b, 0.0), p(b, 16.0), p(a, 16.0)]), UP);
    }
    let field = field(&ground, &water);
    for y in [2.0, 8.0, 14.0] {
        let [depth, shore] = measured(&field, [8.0, y]);
        assert!((depth - 1.0).abs() < 0.05 && (shore - 4.0).abs() < 0.15, "{depth} {shore} at {y}");
        let [depth, shore] = measured(&field, [4.5, y]);
        assert!((depth - 0.125).abs() < 0.05 && (shore - 0.5).abs() < 0.15, "{depth} {shore} at {y}");
    }
    assert!(at(&painted(&ground, &water, &SHORE), [4.05, 8.0])[2] < 0.05);
}

#[test]
fn foam_and_waves_are_as_asked() {
    let ground = beach();
    let none = painted(&ground, &water(), &Shore { foam: 0.0, ..SHORE });
    assert!(none.levels[0].chunks(4).all(|t| t[2] == 0));
    assert!(none.levels[0].chunks(4).any(|t| t[3] == 0), "it still fades");
    let wide = painted(&ground, &water(), &Shore { reach: 4.0, ..SHORE });
    assert!(at(&wide, [6.5, 9.0])[1] > at(&painted(&ground, &water(), &SHORE), [6.5, 9.0])[1]);
    assert_eq!(foam(0.1, 0.0, 0.0), 0.0);
}

#[test]
fn a_map_is_the_same_on_every_run_and_no_larger_than_a_gpu_takes() {
    let map = painted(&beach(), &water(), &SHORE);
    assert_eq!(map, painted(&beach(), &water(), &SHORE));
    let (w, h) = (map.frame.width, map.frame.height);
    assert_eq!((w % BLOCK, h % BLOCK, map.levels.len()), (0, 0, 4));
    for (k, level) in map.levels.iter().enumerate() {
        assert_eq!(level.len(), (w >> k) * (h >> k) * 4);
    }
    let wide = Frame::over([[0.0; 2], [4_000.0, 300.0]], FINEST);
    assert!(wide.width <= SIDE && wide.height <= SIDE && wide.texel > FINEST);
    assert_eq!(wide.uv([0.0, 0.0]), [0.0, 0.0]);
    assert_eq!(texel_for([100.0]), FINEST);
    assert!((texel_for([4.0 * TEXELS as f32]) - 2.0).abs() < 1e-3);
}

/// What a level of about a retail one's size takes: `--ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn how_long_a_lake_takes() {
    let mut ground = Ground::default();
    let z = |x: f32, y: f32| 1.0 + ((x * 0.07).sin() + (y * 0.05).cos()) * 2.0 - 0.4;
    for (x, y) in (0..180).flat_map(|y| (0..180).map(move |x| (x as f32, y as f32))) {
        let p = |x: f32, y: f32| [x, y, z(x, y)];
        put(&mut ground, quad([p(x, y), p(x + 1.0, y), p(x + 1.0, y + 1.0), p(x, y + 1.0)]), UP);
    }
    let water = level([0.0, 0.0], [180.0, 180.0], LEVEL);
    let begun = std::time::Instant::now();
    let on = reaches(&ground, &water, &SHORE).unwrap();
    let map = paint(&ground, &water, on, texel_for([180.0 * 180.0]), &SHORE);
    println!("{} faces, {}x{} texels of {}: {:?}", ground.len(), map.frame.width, map.frame.height, map.frame.texel, begun.elapsed());
}

/// Two of Studio's own looks, on sand that falls one in four: foam is gone a
/// unit out where it is to reach half of one, and the sea's, which is to reach
/// 2.2, is thin there and thinnest where it runs out on the sand.
#[test]
fn foam_lies_as_far_out_as_it_is_asked_to_and_no_further() {
    let on_sand = |shore: &Shore, away: f64| lies(away / 4.0, away, shore);
    let lake = Shore { reach: 0.5, foam: 0.25, waves: 0.06 };
    assert!(on_sand(&lake, 0.1) > 0.05 && on_sand(&lake, 0.1) <= 0.25);
    for away in [0.5, 1.0, 3.0] {
        assert_eq!(on_sand(&lake, away), 0.0, "{away} out");
    }
    let sea = Shore { reach: 2.2, foam: 0.85, waves: 0.35 };
    let row = [0.0, 0.5, 1.0, 1.5, 2.2].map(|away| on_sand(&sea, away));
    assert!(row[0] < 0.3, "no hard edge on the sand: {row:?}");
    assert!(row[1] > 0.45 && row[2] < 0.4 && row[3] < 0.15 && row[4] < 1e-6, "{row:?}");
}

#[test]
fn a_bed_is_the_first_floor_under_a_place() {
    let mut ground = Ground::default();
    put(&mut ground, level([0.0, 0.0], [10.0, 10.0], -4.0), UP);
    put(&mut ground, level([0.0, 0.0], [5.0, 10.0], -1.0), UP);
    put(&mut ground, level([0.0, 0.0], [10.0, 10.0], 3.0), UP);
    // The underside of a pier is no floor.
    put(&mut ground, level([0.0, 0.0], [10.0, 10.0], -0.5), [0.0, 0.0, -1.0]);
    let beds = ground.beds(&[[2.0, 3.0, LEVEL], [7.0, 3.0, LEVEL], [12.0, 3.0, LEVEL]]);
    assert_eq!(beds, [Some(-1.0), Some(-4.0), None]);
}
