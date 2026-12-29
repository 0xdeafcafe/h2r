//! On made-up plants.
use super::*;

fn placed(position: V3) -> Placed {
    Placed { position, turn: [0.0, 0.0, 0.0, 1.0], size: 0.5, light: [1.0; 3], ..Placed::default() }
}

fn shape(triangles: usize) -> Shape {
    let v = |x: f32, z: f32| crate::geometry::Vertex { position: [x, 0.0, z], normal: [0.0, 1.0, 0.0], ..Default::default() };
    Shape { vertices: vec![v(-1.0, 0.0), v(1.0, 0.0), v(0.0, 2.0)], triangles: vec![[0, 1, 2]; triangles] }
}

fn planted(place: usize, end: f32, count: usize, triangles: usize) -> Planted {
    Planted {
        place,
        set: Set {
            path: format!("made\\up_{place}"),
            model: H3Id(0),
            texture: None,
            look: Look::Still,
            is_two_sided: false,
            fade: [end / 2.0, end],
            shade: [0.0, 1.0],
            lobe: [0.0; 3],
            hangs: false,
            kinds: Vec::new(),
        },
        shapes: vec![shape(triangles)],
        plants: (0..count).map(|i| placed([i as f32, 0.0, 0.0])).collect(),
        is_baked: false,
    }
}

fn near(a: V3, b: V3) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
}

#[test]
fn a_plant_is_turned_sized_and_placed() {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let p = Placed { turn: [0.0, 0.0, half, half], ..placed([10.0, 0.0, 0.0]) };
    assert!(near(p.rotate([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]), "a quarter turn about +z");
    assert!(near(p.point([2.0, 0.0, 1.0]), [10.0, 1.0, 0.5]));
    assert!(near(p.up(), [0.0, 0.0, 1.0]));
}

#[test]
fn far_sets_are_baked_before_walls_and_each_whole() {
    let wish = |end, is_on_walls, triangles| Wish { end, is_on_walls, triangles };
    let sets = [
        wish(20.0, false, 10),
        wish(30.0, false, BAKED_TRIANGLES),
        wish(120.0, false, 100),
        wish(20.0, true, 50),
        wish(20.0, true, BAKED_TRIANGLES),
        wish(24.0, false, 1),
    ];
    // The one seen furthest leaves the next no room; a wall's takes some.
    assert_eq!(bakes(&sets), [false, false, true, true, false, false]);
}

#[test]
fn a_far_set_with_no_room_is_named_with_its_plants() {
    let mut f = Field { sets: vec![planted(0, 30.0, 2, BAKED_TRIANGLES)], ..Field::default() };
    f.choose();
    assert!(!f.sets[0].is_baked);
    let (why, n) = f.losses.iter().next().unwrap();
    assert_eq!(*n, 2);
    assert!(is_drawn(why) && why.contains("up_0") && why.contains("30"), "{why}");
}

#[test]
fn baked_plants_have_a_texel_each_and_the_rest_are_cached() {
    let mut f = Field { sets: vec![planted(3, 60.0, 70, 1), planted(5, 10.0, 4, 1)], ..Field::default() };
    f.sets[0].plants[69].cluster = 2;
    f.sets[0].plants[69].light = [2.0, 0.0, 0.0];
    f.choose();
    assert_eq!((f.sets[0].is_baked, f.sets[1].is_baked), (true, false));

    let page = f.page(1, None).unwrap();
    assert_eq!((page.index, page.width, page.height), (1, 16, 16));
    let [red, green, ..] = page.mips[0].sh[0][69];
    assert_eq!((red, green), (f16_pack(2.0 / FLAT), 0));
    assert!(page.mips[0].sh[1].iter().flatten().all(|v| *v == 0), "the same whichever way it faces");

    let mut materials = Vec::new();
    let meshes = f.meshes(1, "halo3\\", false, &mut materials).unwrap();
    assert_eq!(materials.len(), 1);
    assert_eq!(materials[0].chart, Chart::Page(1));
    assert_eq!(meshes.iter().map(|(_, m)| (m.cluster, m.triangles.len())).collect::<Vec<_>>(), [(0, 69), (2, 1)]);
    let v = &meshes[1].1.vertices[0];
    assert_eq!((v.lightmap[0] * 16.0) as u32 + (v.lightmap[1] * 16.0) as u32 * 16, 69);

    let r = f.report(1.0, None);
    assert_eq!((r.listed, r.baked, r.triangles, r.cached()), (74, 70, 70, 4));
    assert_eq!(r.cached[0].place, 5);
    assert_eq!(r.grid().unwrap().unwrap().count(), 4);
}

#[test]
fn joined_structures_add_up() {
    let of = |place| {
        let mut f = Field { sets: vec![planted(place, 10.0, 3, 1)], ..Field::default() };
        f.choose();
        f.report(1.0, None)
    };
    let mut a = of(1);
    a.join(of(1));
    a.join(of(2));
    assert_eq!(a.cached.iter().map(|c| (c.place, c.plants.len())).collect::<Vec<_>>(), [(1, 6), (2, 3)]);
    assert_eq!((a.listed, a.cached()), (9, 9));
}

#[test]
fn a_turn_brings_the_plants_forward_back() {
    for up in [[0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]] {
        let read = up.map(|v: f32| ((v + 1.0) * 7.5).round() / 7.5 - 1.0);
        let (ahead, left) = (perpendicular(read), cross(read, perpendicular(read)));
        for step in 0..15 {
            let angle = step as f32 / 15.0 * std::f32::consts::TAU;
            let forward: V3 = std::array::from_fn(|k| ahead[k] * angle.cos() + left[k] * angle.sin());
            let turn = turn_about(up, forward).rem_euclid(std::f32::consts::TAU);
            let off = (turn - angle).abs();
            assert!(off < 1e-3 || (off - std::f32::consts::TAU).abs() < 1e-3, "{up:?} at {angle}: {turn}");
        }
    }
}

#[test]
fn light_is_a_byte_that_grows_with_it() {
    let bytes = [0.0, 0.25, 1.0, 2.0, 100.0].map(lit_byte);
    assert_eq!(bytes[0], 0);
    assert!(bytes.windows(2).all(|w| w[0] < w[1] || w[1] == 255), "{bytes:?}");
    assert_eq!(bytes[4], 255);
}

#[test]
fn a_shaded_set_is_darkest_with_its_back_to_the_sun() {
    let mut s = planted(0, 10.0, 1, 1);
    s.set.look = Look::Shaded;
    s.set.shade = [0.25, 0.75];
    let p = s.plants[0];
    let lit = |z| s.light(&p, Some(&Sun { direction: [0.0, 0.0, z], colour: [1.0; 3] }))[0];
    assert!((lit(-1.0) - 0.25).abs() < 1e-4, "{}", lit(-1.0));
    assert!(lit(1.0) > lit(-1.0));
}
