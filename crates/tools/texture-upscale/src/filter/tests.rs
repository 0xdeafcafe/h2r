use super::*;

fn image(kind: Kind, width: u32, height: u32) -> Source {
    Source {
        map: "sample".into(),
        tag: "pattern".into(),
        image: 0,
        width,
        height,
        kind,
        normal: Default::default(),
        wrap: false,
        sprites: vec![],
        cube: false,
    }
}

fn no_photo(_: &[u8], _: u32, _: u32, _: u32) -> Result<Vec<u8>> {
    panic!("A data or UI picture must never go through the photo model")
}

#[test]
fn the_model_receives_repeated_borders_and_only_its_centre_returns() {
    let mut src = image(Kind::Colour, 3, 1);
    src.wrap = true;
    let original = vec![10, 0, 0, 255, 20, 0, 0, 255, 30, 0, 0, 255];
    let mut infer = |input: &[u8], width: u32, height: u32, scale: u32| -> Result<_> {
        assert_eq!((width, height, scale), (71, 69, 2));
        let at = offset(width, 33, 34);
        assert_eq!(input[at], 30);
        assert_eq!(input[at + 16], 10);
        let mut output = vec![255; (width * height * scale * scale * 4) as usize];
        for v in 68..70 {
            for u in 68..74 {
                let at = offset(2 * width, u, v);
                let idx = ((u - 68) / 2 * 4) as usize;
                output[at..at + 4].copy_from_slice(&original[idx..idx + 4]);
            }
        }
        Ok(output)
    };
    let chain = process(&src, std::slice::from_ref(&original), 2, Some(&mut infer)).unwrap();
    check(&src, &original, &chain[0][0], 2).unwrap();
    assert_eq!(chain[0][0][..8], [10, 0, 0, 255, 10, 0, 0, 255]);
    assert_eq!(
        chain[0].iter().map(Vec::len).collect::<Vec<_>>(),
        [48, 12, 4]
    );
}

#[test]
fn clear_rgb_cannot_stain_a_visible_edge() {
    for kind in [Kind::Cutout, Kind::Hud, Kind::Font, Kind::Menu] {
        let src = image(kind, 4, 1);
        let pixels = vec![255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0];
        let chain = process(&src, &[pixels], 4, Some(&mut no_photo)).unwrap();
        for level in &chain[0] {
            for p in level.chunks_exact(4).filter(|p| p[3] != 0) {
                assert_eq!(&p[..3], &[255, 0, 0]);
            }
        }
        let edge = chain[0][0].chunks_exact(4).position(|p| p[3] == 0).unwrap();
        assert_eq!(&chain[0][0][4 * edge..4 * edge + 4], &[255, 0, 0, 0]);
    }
}

#[test]
fn normals_remain_unit_length_even_with_clear_alpha() {
    let src = image(Kind::Normal, 2, 1);
    let chain = process(
        &src,
        &[vec![255, 128, 128, 0, 128, 128, 255, 0]],
        4,
        Some(&mut no_photo),
    )
    .unwrap();
    for level in &chain[0] {
        for p in level.chunks_exact(4) {
            let [x, y, z, a] = unpack(src.kind, p);
            assert!((x * x + y * y + z * z - 1.0).abs() < 0.02);
            assert_eq!(a, 0.0);
        }
    }
    let last = chain[0].last().unwrap();
    assert!(last[0] > 200 && last[2] > 200);
}

#[test]
fn no_alpha_weight_or_gamma_on_packed_channels() {
    let src = image(Kind::Mask, 2, 1);
    let chain = process(
        &src,
        &[vec![0, 255, 80, 0, 255, 0, 80, 255]],
        2,
        Some(&mut no_photo),
    )
    .unwrap();
    let last = chain[0].last().unwrap();
    assert!(last[0].abs_diff(128) <= 1 && last[1].abs_diff(128) <= 1);
    assert_eq!(last[2], 80);
    assert_eq!(last[3], last[0]);
}

#[test]
fn a_sheet_stops_before_two_frames_share_a_texel() {
    let mut src = image(Kind::Hud, 2, 1);
    src.sprites = vec![[0, 0, 1, 1], [1, 0, 1, 1], [0, 0, 1, 1]];
    let original = vec![255, 0, 0, 255, 0, 0, 255, 255];
    let chain = process(&src, std::slice::from_ref(&original), 4, None).unwrap();
    assert_eq!(chain[0].len(), 3);
    for (mip, data) in chain[0].iter().enumerate() {
        let w = 8usize >> mip;
        for (i, p) in data.chunks_exact(4).enumerate() {
            if i % w < w / 2 {
                assert_eq!(p, &[255, 0, 0, 255]);
            } else {
                assert_eq!(p, &[0, 0, 255, 255]);
            }
        }
    }
    check(&src, &original, &chain[0][0], 4).unwrap();
    src.sprites.push([0, 0, 2, 1]);
    assert!(process(&src, &[original], 4, None).is_err());
}

#[test]
fn cube_padding_turns_into_the_adjacent_face_and_levels_join() {
    assert_eq!(cube::neighbour(0, -1, 2, 8), (4, 7, 2));
    assert_eq!(cube::neighbour(0, 8, 2, 8), (5, 0, 2));
    assert_eq!(cube::neighbour(0, 2, -1, 8), (2, 7, 5));
    let mut src = image(Kind::Colour, 4, 4);
    src.cube = true;
    let faces = (0u8..6)
        .map(|i| [32 * i, 0, 0, 255].repeat(16))
        .collect::<Vec<_>>();
    let chain = process(&src, &faces, 2, None).unwrap();
    for mip in 0..4 {
        let n = 8u32 >> mip;
        for y in 0..n {
            let a = offset(n, 0, y);
            let b = offset(n, n - 1, y);
            assert_eq!(&chain[0][mip][a..a + 4], &chain[4][mip][b..b + 4]);
        }
    }
}

#[test]
fn reject_local_drift_a_whole_picture_mean_would_hide() {
    let src = image(Kind::Mask, 64, 64);
    let original = vec![0; 64 * 64 * 4];
    let mut enlarged = vec![0; 128 * 128 * 4];
    check(&src, &original, &enlarged, 2).unwrap();
    for y in 32..64 {
        for x in 0..32 {
            enlarged[offset(128, x, y)] = 100;
        }
    }
    assert!(check(&src, &original, &enlarged, 2).is_err());
}

#[test]
fn unsafe_inputs_and_short_model_output_are_refused() {
    let mut src = image(Kind::Skip, 1, 1);
    let input = [vec![255; 4]];
    assert!(process(&src, &input, 2, None).is_err());
    src.kind = Kind::Colour;
    assert!(process(&src, &input, 3, None).is_err());
    assert!(process(&src, &input, 2, Some(&mut |_, _, _, _| Ok(vec![]))).is_err());
    src.width = u32::MAX;
    assert!(process(&src, &input, 2, None).is_err());
}

#[test]
fn shine_can_be_zero_on_bright_colours_with_or_without_the_model() {
    let src = image(Kind::Colour, 2, 1);
    let original = [vec![170, 20, 30, 0, 170, 20, 30, 255]];
    let mut run = |_: &[u8], w: u32, h: u32, scale: u32| {
        Ok([170, 20, 30, 255].repeat((w * h * scale * scale) as usize))
    };
    let cpu = process(&src, &original, 2, None).unwrap();
    let model = process(&src, &original, 2, Some(&mut run)).unwrap();
    assert_eq!(cpu, model);
    assert_eq!(&model[0][0][..4], &[170, 20, 30, 0]);
}

#[test]
fn the_cache_tracks_the_model_only_where_it_runs() {
    let mut src = image(Kind::Cutout, 2, 1);
    let faces = [vec![255, 255, 255, 255, 0, 0, 0, 0]];
    assert!(!uses_model(&src, &faces));
    src.sprites = vec![[0, 0, 1, 1], [1, 0, 1, 1]];
    assert!(uses_model(&src, &faces));
    src.kind = Kind::Mask;
    assert!(!uses_model(&src, &faces));
}

#[test]
fn continuous_alpha_keeps_its_average_in_a_mip() {
    let src = image(Kind::Cutout, 2, 1);
    let pixels = vec![255, 0, 0, 20, 255, 0, 0, 150];
    let chain = process(&src, &[pixels], 2, None).unwrap();
    let last = chain[0].last().unwrap();
    assert!(last[3].abs_diff(85) <= 1);
}
