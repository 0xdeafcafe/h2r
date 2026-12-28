//! A level that stays a sketch under the editor's own geometry, as Studio
//! in the browser shows it (docs/apps/studio-web/viewport-desk.md, "The
//! picture").

use std::collections::HashSet;

use native_render::world::Owner;
use scenario_edit::fixture::{TEX_FLOOR, fixture_with_textured_bsp};
use scenario_edit::native_view::sketch::{Readers, base_maps, whole};
use scenario_edit::render::{AMBIENT_SHARE, DayLight, HostedBase};
use scenario_edit::save::MapSource;

use super::*;

const SIZE: [u32; 2] = [64, 64];

/// A light that comes from all round, `strength` of a lit surface's.
fn all_round(strength: f32) -> Option<DayLight> {
    let ambient = [strength / AMBIENT_SHARE; 3];
    Some(DayLight { to_light: [0.0, 0.0, 1.0], light: [0.0; 3], tag_to_sun: [0.0, 0.0, 1.0], ambient, sky: [1.0; 3] })
}

#[test]
fn the_hour_lights_a_sketch_and_a_section_can_be_left_out() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
    let path = std::env::temp_dir().join(format!("level-picture-sketch-{}.map", std::process::id()));
    std::fs::write(&path, fixture_with_textured_bsp()).unwrap();
    let readers = Readers::open(&MapSource::file(&path), 1, || {}).unwrap();
    let (shapes, errors) = readers.shapes();
    assert!(errors.is_empty(), "{errors:?}");
    let (bitmaps, _) = base_maps(&shapes, None);
    let images = readers.images(&bitmaps, whole);
    let _ = std::fs::remove_file(&path);
    let shape = &shapes[0];
    let [surface, _] = shape.surface(&|_| false);
    let floor: Vec<_> = surface.iter().flat_map(|(_, tris)| tris.iter().copied()).collect();

    let mut vp = Viewport::new(&ctx.device);
    vp.set_native(&ctx.device, &ctx.queue, &[shape.plain_sketch(&images)]);
    vp.set_based_surface(&ctx.device, &floor);
    let mut picture = LevelPicture::default();
    let half = TEX_FLOOR / 2.0;
    let eye = Camera { target: [half, half, 0.0], yaw: 0.0, pitch: 1.3, distance: 6.0, ..Camera::default() };
    let mut centre = |vp: &mut Viewport, day: Option<DayLight>| {
        vp.set_day(day);
        let (worlds, _) = vp.native_shared();
        let level = Level {
            worlds: &worlds,
            objects: None,
            collision: None,
            fog: ViewFog::NONE,
            camera: camera(&eye, SIZE),
            dressing: None,
            air: None,
            mist: None,
            falling: None,
            scene: Vec::new(),
        };
        let drawn = picture.draw(&ctx, level, &LevelLook { view: View::Flat, ..LevelLook::default() }, SIZE);
        assert!(drawn.gaps.is_empty(), "{:?}", drawn.gaps);
        let (width, height) = drawn.frame.size;
        let base = HostedBase { colour: &drawn.frame.colour, depth: &drawn.frame.depth, size: [width, height] };
        vp.render_over(&ctx.device, &ctx.queue, &eye, SIZE, Some(&base));
        let texture = vp.color_texture().unwrap();
        let pixels = gfx::readback::read_texture(&ctx, texture, wgpu::TextureAspect::All, 4, (SIZE[0], SIZE[1]));
        let at = ((SIZE[1] / 2 * SIZE[0] + SIZE[0] / 2) * 4) as usize;
        [0, 1, 2].map(|k| i32::from(pixels[at + k]))
    };

    let plain = centre(&mut vp, None);
    assert!(plain[0] > plain[2] + 10, "its base map: {plain:?}");
    let full = centre(&mut vp, all_round(1.0));
    assert!(plain.iter().zip(full).all(|(a, b)| (a - b).abs() <= 3), "{plain:?} {full:?}");
    let dusk = centre(&mut vp, all_round(0.2));
    assert!(dusk[0] < plain[0] * 2 / 3 && dusk[0] > dusk[2], "{plain:?} {dusk:?}");

    let gone: HashSet<(_, Owner)> = surface.iter().map(|(owner, _)| (shape.bsp(), *owner)).collect();
    vp.leave_native_sections(&ctx.queue, &gone);
    assert_ne!(centre(&mut vp, None), plain, "nothing of it is drawn");
    vp.leave_native_sections(&ctx.queue, &HashSet::new());
    assert_eq!(centre(&mut vp, None), plain, "it is back as it was");
}
