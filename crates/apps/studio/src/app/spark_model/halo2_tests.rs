use super::*;

fn vertices(positions: &[[f32; 3]], v: f32) -> Vertices {
    Vertices {
        positions: positions.to_vec(),
        normals: vec![[1.0, 0.0, 0.0]; positions.len()],
        texcoords: vec![[0.25, v]; positions.len()],
        ..Vertices::default()
    }
}

/// `size` of pixels that each say their row.
fn picture(size: [u32; 2]) -> Rgba {
    Rgba { size, bytes: (0..size[1]).flat_map(|y| [y as u8, 0, 0, 9].repeat(size[0] as usize)).collect() }
}

/// The glass, `off` halves of him forward of where his eye should be.
fn glass(middle: [f32; 3], off: f32) -> Vertices {
    let [right, up, front] = EYE;
    let at = |a: f32, b: f32| {
        let own = [front + off, right + a, up + b];
        std::array::from_fn(|i| middle[i] + own[i] * HALF)
    };
    vertices(&[at(-0.2, -0.2), at(0.2, -0.2), at(0.0, 0.2)], 0.0)
}

#[test]
fn the_levels_he_is_in_come_first_and_the_others_after() {
    let names = ["00a_introduction", "08B_deltacontrol", "lockout", "07a_highcharity"].map(str::to_owned).to_vec();
    assert_eq!(ordered(names), ["07a_highcharity", "08B_deltacontrol", "00a_introduction", "lockout"]);
}

#[test]
fn a_part_is_known_by_the_end_of_its_shaders_name() {
    let of = |name: &str| Of::named(&format!("objects\\characters\\monitor\\shaders\\{name}"));
    assert_eq!(["monitor", "Monitor_illum", "monitor_lens", "elite"].map(of), [Some(Of::Metal), Some(Of::Glow), Some(Of::Lens), None]);
}

#[test]
fn the_strip_goes_on_from_both_ends_of_the_skin() {
    let strip = Strip::below([4, 32]);
    assert_eq!((strip.more, strip.glow, strip.tall()), (2, 4, 40));
    let painted = strip.painted(&picture([4, 32]), [200; 4]);
    assert_eq!(painted.size, [4, 40]);
    let rows: Vec<u8> = painted.bytes.chunks_exact(16).map(|row| row[12]).collect();
    assert_eq!(rows[..32], (0..32).collect::<Vec<u8>>());
    assert_eq!(rows[32..], [0, 1, 200, 200, 200, 200, 30, 31]);
}

#[test]
fn a_place_on_the_skin_stays_on_its_pixel_and_what_glows_is_in_the_strip() {
    let strip = Strip::below([4, 32]);
    let row = |[_, v]: [f32; 2]| v * strip.tall() as f32;
    for y in [0.0, 0.5, 17.25, 32.0, 33.0, -1.0] {
        let place = strip.skin([3.5, y / 32.0]).unwrap();
        assert!((row(place) - y).abs() < 1e-4 && place[0] == 3.5, "{y}: {place:?}");
    }
    assert_eq!(row(strip.lit()), 36.0);
    assert!(strip.skin([0.0, 1.5]).is_err() && strip.skin([0.0, f32::NAN]).is_err());
}

#[test]
fn regions_join_into_one_model_with_only_the_points_they_use() {
    let strip = Strip::below([4, 32]);
    let (metal, glow) = (vertices(&[[0.0; 3], [1.0; 3], [2.0; 3], [3.0; 3]], 0.5), vertices(&[[4.0; 3], [5.0; 3], [6.0; 3]], 7.0));
    let glass = glass([0.0; 3], 0.0);
    let parts = [
        Part { of: Of::Metal, vertices: &metal, triangles: vec![[3, 1, 2], [2, 1, 3]] },
        Part { of: Of::Lens, vertices: &glass, triangles: vec![[0, 1, 2]] },
        Part { of: Of::Glow, vertices: &glow, triangles: vec![[0, 1, 2]] },
    ];
    let (made, indices) = joined(&parts, &strip).unwrap();
    assert_eq!(indices, [0, 1, 2, 2, 1, 0, 3, 4, 5]);
    assert_eq!(made.iter().map(|v| v.position[0]).collect::<Vec<_>>(), [3.0, 1.0, 2.0, 4.0, 5.0, 6.0]);
    assert!(made[..3].iter().all(|v| v.uv == [0.25, 0.4]) && made[3..].iter().all(|v| v.uv == strip.lit()));

    let past = [Part { of: Of::Metal, vertices: &metal, triangles: vec![[0, 1, 4]] }];
    assert!(joined(&past, &strip).is_err());
    assert!(joined(&parts[1..2], &strip).is_err(), "the glass alone is nothing to draw");
}

#[test]
fn his_eye_has_to_be_where_the_poses_have_it() {
    let middle = [0.0, 0.0, 0.1];
    let lands = |vertices: &Vertices, of| eye_lands(&[Part { of, vertices, triangles: vec![[0, 1, 2]] }], middle);
    assert_eq!(lands(&glass(middle, 0.0), Of::Lens), Ok(()));
    assert!(lands(&glass(middle, 0.1), Of::Lens).is_err());
    assert!(lands(&glass([0.0; 3], 0.0), Of::Lens).is_err(), "he stands somewhere else");
    // Another axis is forward.
    let mut turned = glass(middle, 0.0);
    turned.positions.iter_mut().for_each(|p| p.swap(0, 1));
    assert!(lands(&turned, Of::Lens).is_err());
    assert!(lands(&glass(middle, 0.0), Of::Metal).is_err(), "no glass, no eye");
}

/// A cube whose pixels say which way they lie, from 1 to 7 each.
fn cube() -> [Rgba; 6] {
    std::array::from_fn(|face| {
        let bytes = (0..16).flat_map(|n| {
            let [x, y, z] = towards(face, 2 * (n % 4) - 3, 2 * (n / 4) - 3, 4).map(|v| (v + 4) as u8);
            [x, y, z, 255]
        });
        Rgba { size: [4; 2], bytes: bytes.collect() }
    })
}

#[test]
fn what_he_mirrors_stands_up() {
    let world = cube();
    let stood = stood_up(&world).unwrap();
    for (face, picture) in stood.iter().enumerate() {
        for (n, pixel) in picture.bytes.as_chunks::<4>().0.iter().enumerate() {
            let n = n as i32;
            let [right, up, near] = towards(face, 2 * (n % 4) - 3, 2 * (n / 4) - 3, 4).map(|v| (v + 4) as u8);
            assert_eq!(pixel[..3], [near, right, up], "side {face}, pixel {n}");
        }
    }
    // The game's up is the third axis, and his room's is the second.
    assert!(stood[2].bytes.as_chunks::<4>().0.iter().all(|p| p[2] == 8));
    // Three turns of three axes are none.
    assert_eq!(stood_up(&stood_up(&stood).unwrap()).unwrap(), world);

    let mut odd = cube();
    odd[3].size = [2, 8];
    assert!(stood_up(&odd).is_err());
}

#[test]
fn a_short_loop_goes_round_until_it_is_long_enough() {
    assert_eq!(round(vec![1.0, 2.0, 3.0], 7), [1.0, 2.0, 3.0, 1.0, 2.0, 3.0, 1.0, 2.0, 3.0]);
    assert_eq!(round(vec![1.0, 2.0], 2), [1.0, 2.0]);
}

#[test]
#[ignore = "needs a Halo 2 disc: H2_DISC, or disc/halo2.iso"]
fn he_is_read_from_the_disc() {
    let (him, hum) = read(&editor_core::default_disc(None).expect("a Halo 2 disc")).unwrap();
    let hum = hum.unwrap_or_else(|why| panic!("{why}"));
    assert!(hum.seconds() >= LONG as f32, "{} s of sound", hum.seconds());
    assert!(him.indices.len() > 300, "{} indices", him.indices.len());
    let far = him.vertices.iter().map(|v| (0..3).map(|i| (v.position[i] - him.middle[i]).powi(2)).sum::<f32>().sqrt());
    let far = far.fold(0.0, f32::max);
    assert!((0.08..0.16).contains(&far), "he reaches {far} from his middle");
    // Some of him is a mirror, and some of him shines.
    let most = |c: usize| him.sorts.bytes.iter().skip(c).step_by(4).max().copied();
    assert!(most(0) > Some(150) && most(1) == Some(255), "{:?} {:?}", most(0), most(1));
    assert!(him.vertices.iter().any(|v| v.uv == Strip::below([him.base.size[0], him.base.size[1] * 4 / 5]).lit()), "nothing on him glows");
    assert_eq!(him.base.size, him.sorts.size);
    // The sky he mirrors is above him.
    let light = |face: usize| him.room[face].bytes.iter().map(|&b| u64::from(b)).sum::<u64>();
    assert!(light(2) > 2 * light(3), "{} above, {} below", light(2), light(3));
}
