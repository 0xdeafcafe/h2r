use super::*;

/// Red to the north, green to the west, blue to the south, grey to the east,
/// white overhead and black underfoot.
fn compass() -> Dome {
    let (width, height) = (64, 32);
    let colour = |x: u32, y: u32| match (y, x) {
        (0..8, _) => [255, 255, 255, 255],
        (24.., _) => [0, 0, 0, 255],
        (_, 24..40) => [255, 0, 0, 255],
        (_, 8..24) => [0, 255, 0, 255],
        (_, 40..56) => [90, 90, 90, 255],
        _ => [0, 0, 255, 255],
    };
    Dome { width, height, rgba: (0..height).flat_map(|y| (0..width).flat_map(move |x| colour(x, y))).collect() }
}

#[test]
fn each_face_of_the_cube_has_the_sky_that_is_there() {
    let dome = compass();
    let middle = |n: u32| {
        let at = ((SKY_SIZE / 2 * SKY_SIZE + SKY_SIZE / 2) * 4) as usize;
        let face = face(&dome, n);
        assert_eq!(face.len(), (SKY_SIZE * SKY_SIZE * 4) as usize);
        [face[at], face[at + 1], face[at + 2]]
    };
    assert_eq!(middle(0), [255, 0, 0], "north");
    assert_eq!(middle(1), [0, 0, 255], "south");
    assert_eq!(middle(2), [0, 255, 0], "west");
    assert_eq!(middle(3), [90, 90, 90], "east");
    // The cube has the world's z turned.
    assert_eq!((middle(4), middle(5)), ([0, 0, 0], [255, 255, 255]), "down, then up");
}

#[test]
fn they_are_drawn_on_till_they_are_still_and_for_as_long_as_the_wind_blows() {
    let still = SkyClouds { wind: [0.0; 2], ..SkyClouds::default() };
    let blown = SkyClouds { wind: [3.0, 0.0], ..still };
    let settled = CloudLayer { alike: SETTLE, ..CloudLayer::default() };
    assert!(CloudLayer::default().moves(&still));
    assert!(!settled.moves(&still) && settled.moves(&blown));
}

/// A full deck over a blue sky: it is in the picture where nothing stands
/// before it, it takes its light from the sky the map wears, and the ground
/// under it is darker.
#[test]
fn the_clouds_are_over_the_open_sky_and_shade_what_stands_before_it() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
    let size = (96, 64);
    let camera = RenderCamera {
        position: [0.0, 0.0, 5.0],
        forward: [0.6, 0.0, 0.8],
        up: [-0.8, 0.0, 0.6],
        fov: 1.0,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.05,
        far: 4000.0,
    };
    let deck = SkyClouds { coverage: 1.0, deck: 1.0, wind: [0.0; 2], shafts: 0.0, ..SkyClouds::default() };
    let under = |colour: [u8; 4]| {
        let sky = Dome { width: 8, height: 4, rgba: colour.repeat(32) };
        Arc::new(Dressing { sky: Some(sky), ..Dressing::default() })
    };
    let draw = |layer: Option<&SkyClouds>, sky: Option<&Arc<Dressing>>, deep: f32| {
        let texture = |format, usage| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("clouds over a picture"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let depth_format = native_render::frame_graph::targets::DEPTH_FORMAT;
        let colour = texture(COLOUR_FORMAT, wgpu::TextureUsages::COPY_SRC);
        let depth = texture(depth_format, wgpu::TextureUsages::empty());
        let on = Attached {
            device: ctx.device.clone(),
            queue: ctx.queue.clone(),
            color: colour.create_view(&Default::default()),
            color_format: COLOUR_FORMAT,
            depth: depth.create_view(&Default::default()),
            depth_format,
            size,
            lighting: native_render::Lighting::Dynamic,
        };
        let mut clouds = CloudLayer::default();
        for _ in 0..SETTLE {
            let mut encoder = ctx.device.create_command_encoder(&Default::default());
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("a blue sky"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &on.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.1, g: 0.2, b: 0.8, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &on.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(deep), store: wgpu::StoreOp::Store }),
                    stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
                }),
                ..Default::default()
            });
            if let Some(layer) = layer {
                let sun = Sun::Fixed([0.0, 0.0, 1.0]);
                assert!(clouds.lay(&on, &mut encoder, &camera, layer, sun, sky, 0.0) > 0);
            }
            ctx.queue.submit([encoder.finish()]);
        }
        let pixels = gfx::readback::read_texture(&ctx, &colour, wgpu::TextureAspect::All, 4, size);
        let mut sum = [0_u64; 3];
        for p in pixels.chunks(4) {
            (0..3).for_each(|c| sum[c] += u64::from(p[c]));
        }
        sum.map(|c| (c / (pixels.len() as u64 / 4)) as i32)
    };
    let (far, near) = (1.0, 0.005);
    let clear = draw(None, None, far);
    let grey = draw(Some(&deck), None, far);
    assert!(grey[0] > clear[0] + 20, "{grey:?} over {clear:?}");
    let (red, green) = (draw(Some(&deck), Some(&under([200, 20, 20, 255])), far), draw(Some(&deck), Some(&under([20, 200, 20, 255])), far));
    assert!(red[0] - red[1] > green[0] - green[1] + 10, "{red:?} under a red sky, {green:?} under a green one");
    let ground = draw(Some(&deck), None, near);
    assert!(ground[2] < clear[2] && ground[0] <= clear[0], "{ground:?}, in the shade");
}

/// A full deck in a frame of the renderer's own takes its light from the sky
/// the map wears, from the first frame that has it, and has none of the last.
#[test]
fn a_level_s_clouds_are_lit_by_the_sky_it_wears_now() {
    use scenario_edit::geometry::Camera;
    use scenario_edit::render::Viewport;

    let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
    let size = [64, 48];
    let vp = Viewport::new(&ctx.device);
    let deck = SkyClouds { coverage: 1.0, deck: 1.0, wind: [0.0; 2], shafts: 0.0, ..SkyClouds::default() };
    let look = crate::LevelLook { clouds: Some(deck), sky: false, fog: false, ..Default::default() };
    let up = RenderCamera { forward: [0.6, 0.0, 0.8], up: [-0.8, 0.0, 0.6], ..crate::camera(&Camera::default(), size) };
    let under = |colour: [u8; 4]| {
        let sky = Dome { width: 8, height: 4, rgba: colour.repeat(32) };
        Some(Arc::new(Dressing { sky: Some(sky), ..Dressing::default() }))
    };
    let mut picture = crate::LevelPicture::default();
    let mut draw = |dressing: Option<Arc<Dressing>>| {
        let mut sum = [0_i64; 3];
        for _ in 0..SETTLE {
            let (worlds, _) = vp.native_shared();
            let level = crate::Level {
                worlds: &worlds,
                objects: None,
                collision: None,
                fog: frame_scene::ViewFog::NONE,
                camera: up,
                dressing: dressing.clone(),
                air: None,
                mist: None,
                falling: None,
                scene: Vec::new(),
            };
            let frame = picture.draw(&ctx, level, &look, size).frame;
            let pixels = gfx::readback::read_texture(&ctx, &frame.colour, wgpu::TextureAspect::All, 4, frame.size);
            sum = [0, 1, 2].map(|c| pixels.chunks(4).map(|p| i64::from(p[c])).sum::<i64>() / (pixels.len() as i64 / 4));
        }
        sum
    };
    let dark = draw(under([6, 6, 6, 255]));
    let red = draw(under([200, 20, 20, 255]));
    let green_sky = under([20, 200, 20, 255]);
    let green = draw(green_sky.clone());
    let later = draw(green_sky);
    let none = draw(None);
    assert!(red.iter().sum::<i64>() > dark.iter().sum::<i64>() + 30, "{red:?} after a dark sky's {dark:?}");
    assert!(red[0] - red[1] > green[0] - green[1] + 10, "{red:?} under a red sky, {green:?} under a green one");
    let drift = (0..3).map(|c| (later[c] - green[c]).abs()).max().unwrap_or(0);
    assert!(drift <= 6, "{green:?} still had the red sky, {later:?} later");
    assert!((none[0] - none[1]).abs() < (green[0] - green[1]).abs(), "{none:?} has nothing of {green:?}");
}
