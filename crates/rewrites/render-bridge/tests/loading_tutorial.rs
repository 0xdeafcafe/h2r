//! The first retail loading frame of 01a_tutorial. The map supplies the
//! five bitmap datums and image dimensions. The oracle is the four attribute writes at each XBE fan, before
//! triangulation (0x2a205, 0x2a7ef, 0x2aea4 and 0x34639).
#![cfg(feature = "native-render")]

#[path = "fixtures/loading_tutorial.rs"]
mod fixture;

use frame_scene::{Overlay, OverlayBlend, OverlayItem, OverlayKind, OverlayTexture, Sampler};
use render_bridge::native_hud::loading::{self, Art, Bitmaps, Frame};

type Corners = [[f32; 2]; 4];

fn bitmap_rect(l: f32, r: f32, t: f32, b: f32) -> Corners {
    [[l, t], [r, t], [r, b], [l, b]]
}

fn gather<'a>(list: &'a Overlay, target: u32, draws: &mut Vec<(u32, &'a OverlayItem, Corners)>) {
    for item in &list.items {
        if let Some(off) = list.offscreen_of(item) {
            gather(&off.items, off.target, draws);
        } else if item.kind == OverlayKind::Hold {
            assert_eq!(list.hold_of(item), Some(loading::BACK_BUFFER));
        } else {
            assert_eq!(item.kind, OverlayKind::Quad);
            let positions = list.vertices[item.vertices.start as usize..item.vertices.end as usize]
                .iter()
                .map(|v| v.position)
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            draws.push((target, item, positions));
        }
    }
}

// From the five rasterizer references in 01a_tutorial, verified against
// the owner's disc below. Geometry and bitmap identity are pinned in CI
// without including any of the textures.
fn tutorial_bitmaps() -> Bitmaps {
    let art = |tag, images: &[[f32; 2]]| {
        Some(Art {
            tag,
            images: images.to_vec(),
        })
    };
    Bitmaps {
        background: art(0xe9a7_0832, &[[1024.0, 512.0]]),
        sweep: art(0xe9a8_0833, &[[2048.0, 4.0]]),
        rings: art(0xe9a9_0834, &[[512.0, 512.0]; 2]),
        logo: art(0xe9ab_0836, &[[512.0, 64.0]; 2]),
        strips: art(
            0xe9ac_0837,
            &[
                [1024.0, 8.0],
                [1024.0, 4.0],
                [1024.0, 8.0],
                [1024.0, 8.0],
                [1024.0, 8.0],
            ],
        ),
    }
}

#[test]
#[ignore = "reads 01a_tutorial.map from H2_DISC"]
fn tutorial_fixture_matches_the_disc_rasterizer_references() {
    assert_eq!(tutorial_bitmaps(), fixture::bitmaps());
}

#[test]
fn first_tutorial_frame_pins_each_target_bitmap_and_fan() {
    let art = tutorial_bitmaps();
    let frame = Frame::new(0.0, [0.0; 3], 0.0, [1.0; 3]);
    let plan = loading::plan(&frame, &art, true, [0.0, 640.0, 0.0, 480.0]).unwrap();
    let mut draws = Vec::new();
    gather(&plan, 0, &mut draws);
    assert_eq!(draws.len(), 15);
    let bitmap = |tag, image| OverlayTexture::Bitmap { tag, image };
    let single = |s| [Some(s), None, None, None];
    let full = bitmap_rect(0.0, 640.0, 0.0, 480.0);
    let unit = bitmap_rect(0.0, 1.0, 0.0, 1.0);
    let ring = bitmap_rect(135.68001, 504.32, 55.680008, 424.32);
    let spinner = art.rings.unwrap().tag;
    let stages = [
        Some(bitmap(spinner, 0)),
        Some(bitmap(spinner, 1)),
        None,
        None,
    ];
    let ticker = art.strips.unwrap().tag;
    let accumulation = OverlayTexture::Offscreen { target: 1 };
    let scratch = OverlayTexture::Offscreen { target: 3 };
    // 0x34420 follows the opposite winding to the three bitmap writers.
    let fan = [full[0], full[3], full[2], full[1]];
    let fan_unit = [unit[0], unit[3], unit[2], unit[1]];
    let expect = |n: usize, target, stages, positions: Corners, uv0: Corners| {
        let (actual_target, item, xy) = draws[n];
        assert_eq!(actual_target, target, "draw {n} target");
        assert_eq!(item.shader_stages, stages, "draw {n} textures");
        assert_eq!(xy, positions, "draw {n} positions");
        let uv = item.stage_uv.as_ref().unwrap();
        for corner in 0..4 {
            for axis in 0..2 {
                assert!(
                    (uv[corner][0][axis] - uv0[corner][axis]).abs() < 0.000001,
                    "draw {n} UV {corner}/{axis}"
                );
            }
        }
    };
    expect(
        0,
        1,
        single(bitmap(art.background.unwrap().tag, 0)),
        full,
        bitmap_rect(0.0, 0.625, 0.0, 0.9375),
    );
    for n in 1..=3 {
        expect(n, 1, stages, ring, unit);
        assert_eq!(
            std::array::from_fn(|i| draws[n].1.stage_uv.as_ref().unwrap()[i][1]),
            unit
        );
    }
    expect(
        4,
        1,
        single(bitmap(art.sweep.unwrap().tag, 0)),
        full,
        bitmap_rect(0.3125, 0.625, 0.0, 120.0),
    );
    let back_buffer = OverlayTexture::Held { hold: loading::BACK_BUFFER };
    expect(5, 1, single(back_buffer), fan, fan_unit);
    expect(6, 0, single(accumulation), fan, fan_unit);
    expect(
        7,
        0,
        single(bitmap(art.logo.unwrap().tag, 0)),
        bitmap_rect(64.0, 576.0, 194.0, 258.0),
        unit,
    );
    for (image, (top, bottom)) in [
        (182.0, 190.0),
        (176.0, 180.0),
        (259.0, 267.0),
        (262.0, 270.0),
        (180.0, 188.0),
    ]
    .into_iter()
    .enumerate()
    {
        expect(
            8 + image,
            0,
            single(bitmap(ticker, image as u16)),
            bitmap_rect(0.0, 640.0, top, bottom),
            bitmap_rect(0.0, 0.625, 0.0, 1.0),
        );
    }
    let zoom = |scale: f32| fan_unit.map(|xy| xy.map(|v| (v - 0.5) / scale + 0.5));
    expect(13, 3, single(accumulation), fan, zoom(1.05));
    expect(14, 1, [Some(scratch); 4], fan, zoom(1.1));
    let taps = draws[14].1.stage_uv.as_ref().unwrap();
    for (tap, scale) in [1.1, 1.075, 1.05, 1.025].into_iter().enumerate() {
        for (corner, expected) in zoom(scale).into_iter().enumerate() {
            for axis in 0..2 {
                assert!(
                    (taps[corner][tap][axis] - expected[axis]).abs() < 0.000001,
                    "blur UV {corner}/{tap}/{axis}"
                );
            }
        }
    }
}

/// One draw's raster state as the retail setup leaves it: the blend
/// (`0x40304`..`0x40350` writes), the blend colour, stage 0's addressing
/// and filter (`0x404dd0`..`0x404de0`) and the combiner's count, texture
/// modes and final inputs (PSDEF words 53, 54 and 8).
#[derive(Clone, Debug, PartialEq)]
struct Raster {
    blend: OverlayBlend,
    constant: Option<[f32; 4]>,
    sampler: Sampler,
    color_write: u32,
    words: [u32; 3],
}

#[test]
fn first_tutorial_frame_pins_each_draws_blend_and_stage_state() {
    let art = tutorial_bitmaps();
    let frame = Frame::new(0.0, [0.0; 3], 0.0, [1.0; 3]);
    let plan = loading::plan(&frame, &art, true, [0.0, 640.0, 0.0, 480.0]).unwrap();
    let mut draws = Vec::new();
    gather(&plan, 0, &mut draws);
    let got: Vec<Raster> = draws
        .iter()
        .map(|(_, item, _)| {
            let w = item.shader_words.as_ref().unwrap();
            Raster {
                blend: item.material.blend,
                constant: matches!(item.material.blend, OverlayBlend::On { dest: 0x8001, .. })
                    .then_some(item.blend_constant),
                sampler: item.material.sampler,
                color_write: item.color_write,
                words: [w[53], w[54], w[8]],
            }
        })
        .collect();
    let on = |source, dest| OverlayBlend::On { source, dest, equation: 0x8006 };
    // 0.7 times 255 is 178.5: the x87 store rounds it to even.
    let k = 178.0 / 255.0;
    let feedback = Some([k, k, k, 0.0]);
    let rgb = OverlayItem::RGB_WRITE;
    let (wrap, clamp_point, clamp) = (
        Sampler { wrap: true, point: false },
        Sampler { wrap: false, point: true },
        Sampler { wrap: false, point: false },
    );
    let r = |blend, constant, sampler, words| Raster { blend, constant, sampler, color_write: rgb, words };
    let ring = r(on(1, 0x303), None, clamp, [0x0001_1002, 0x21, 0x0c]);
    let band = || r(on(1, 0x303), None, wrap, [0x0001_1001, 1, 0x0818_0000]);
    let copy = || r(OverlayBlend::Off, None, clamp_point, [0x0001_1001, 1, 8]);
    let mut want = vec![
        // 0x2aa02..0x2aa81, 0x2ab85..0x2aba1: the background.
        r(on(1, 0x303), None, wrap, [0x0001_1002, 1, 0x0f20_0000]),
        // 0x29bb0..0x29c14, 0x29d2c..0x29d55: three spinners.
        ring.clone(),
        ring.clone(),
        ring,
        // The multiply flag: DESTCOLOR, ZERO.
        r(on(0x306, 0), None, wrap, [0x0001_1002, 1, 0x0f11_0000]),
        // 0x291de..0x29270: the back buffer at one, target 1 at 0.7.
        r(on(1, 0x8001), feedback, clamp_point, [0x0001_1001, 1, 0x0801_0000]),
        // 0x29796..0x297a2: blending off for the copy.
        copy(),
        // The wordmark's alpha form.
        band(),
    ];
    want.extend((0..5).map(|_| band()));
    want.push(copy());
    // 0x293c0..0x29423: four linear stages; 0x29448..0x29531 the blend.
    want.push(r(on(1, 0x8001), feedback, clamp, [0x0001_1003, 0x8421, 0x0d]));
    assert_eq!(got.len(), want.len());
    for (n, (got, want)) in got.iter().zip(&want).enumerate() {
        assert_eq!(got, want, "draw {n}");
    }
    let feedback_words = draws[5].1.shader_words.as_ref().unwrap();
    assert_eq!(feedback_words[43], 0x00ff_ffff, "the final constant is the RGB tint");
}
