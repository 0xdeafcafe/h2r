use std::sync::Arc;

use native_render::own_light::OwnLight;
use scenario_edit::render::SharedWorlds;

use super::*;
use crate::{Level as Picture, LevelLook, LevelPicture};

/// Even mist over the whole level that is one colour by itself.
fn glowing(thick: f32, gives: [f32; 3]) -> Volume {
    Volume {
        over: None,
        floor: -500.0,
        ceiling: 500.0,
        soft: 0.0,
        thick,
        colour: [0.0; 3],
        gives,
        shafts: false,
        torn: 0.0,
        size: 10.0,
        seed: 0,
        blown: [0.0; 2],
        towards: 0.0,
        keeps_out: false,
    }
}

#[test]
fn patches_are_as_far_along_as_the_time_says_whatever_was_drawn() {
    let volume = Volume { blown: [0.5, -2.0], ..glowing(0.1, [0.1; 3]) };
    for (seconds, tick) in [(10.0, 1), (10.0, 300), (0.0, 7), (4.0, 0)] {
        let level = drifted(vec![volume.clone()], seconds, tick);
        // The frame graph's own sum.
        let gone = level.volumes()[0].blown.map(|b| b * tick.max(1) as f32 / TICKS_PER_SECOND);
        for (gone, want) in gone.into_iter().zip([0.5 * seconds, -2.0 * seconds]) {
            assert!((gone - want).abs() < 1e-3, "{seconds} s at tick {tick}: {gone}, not {want}");
        }
    }
}

/// An empty level's picture, where mist is all there is to see.
#[test]
fn a_picture_has_the_mists_under_evolve_and_none_under_retail_or_with_the_fog_off() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
    let worlds: SharedWorlds = Arc::default();
    let size = [64, 48];
    let mut picture = LevelPicture::default();
    let mut middle = |mist: Option<(Vec<Volume>, f32)>, look: &LevelLook| {
        let level = Picture {
            worlds: &worlds,
            objects: None,
            collision: None,
            fog: frame_scene::ViewFog::NONE,
            camera: level_frame::camera([0.0, 0.0, 10.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0),
            dressing: None,
            air: None,
            mist,
            falling: None,
            scene: Vec::new(),
        };
        let frame = picture.draw(&ctx, level, look, size).frame;
        let (wide, high) = frame.size;
        let bytes = gfx::readback::read_texture(&ctx, &frame.colour, wgpu::TextureAspect::All, 4, frame.size);
        let at = ((high / 2 * wide + wide / 2) * 4) as usize;
        [bytes[at], bytes[at + 1], bytes[at + 2]].map(i32::from)
    };
    // Evolve's exposure goes on from one frame to the next.
    let alike = |a: [i32; 3], b: [i32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 12);
    let mist = || Some((vec![glowing(0.05, [0.0, 0.6, 0.0])], 0.0));
    let evolve = LevelLook::default();
    let clear = middle(None, &evolve);
    let green = middle(mist(), &evolve);
    assert!(green[1] > clear[1] + 40 && green[1] > green[0] + 40, "{green:?} over {clear:?}");
    assert!(alike(middle(None, &evolve), clear), "none of it is left for the next picture");
    assert!(alike(middle(mist(), &LevelLook { fog: false, ..evolve.clone() }), clear), "the layer is off");
    let retail = LevelLook { dynamic: false, ..evolve };
    let (given, without) = (middle(mist(), &retail), middle(None, &retail));
    assert!(alike(given, without), "{given:?}, not {without:?}");

    // White mist under a red sky of the level's own, and in the next picture
    // under none.
    let white = || Some((vec![Volume { colour: [1.0; 3], ..glowing(0.05, [0.0; 3]) }], 0.0));
    let red = OwnLight { lamp: [0.0; 3], above: [0.6, 0.0, 0.0], below: [0.6, 0.0, 0.0], through: 1.0 };
    let evolve = LevelLook::default();
    let under = middle(white(), &LevelLook { own_light: Some(red), ..evolve.clone() });
    let after = middle(white(), &evolve);
    assert!(under[0] - under[2] > after[0] - after[2] + 40, "{under:?}, then {after:?}");
}
