//! The cloud layer (`native_render::clouds`) on a headless device (skips
//! without an adapter): the noise the compute passes make is the CPU's and
//! its mip levels are means of it, the layer draws over the sky and not
//! over a near surface, two eyes 6.4 cm apart see the same clouds, and the
//! sky cube's numbers on the GPU are the CPU's, and a headless frame
//! through the frame graph holds the layer and lists its passes for
//! `render.frame`. `preview_frames` renders an item's review sheet over a
//! painted sky.
#![cfg(feature = "gpu")]
use frame_types::RenderCamera;
use sky_clouds::SkyClouds;
use native_render::clouds::{
    Clock, Clouds, DETAIL_SIZE, NOISE_PASSES, PAINT_FACES, PAINT_PASSES, PAINT_SIZE, PAINT_STATS_BYTES, SHAPE_SIZE, SKY_PASSES, SKY_SIZE, Sun,
    WEATHER_SIZE, light, noise,
};
use native_render::frame_graph::targets::{COLOUR_FORMAT, Target};
use native_render::glamour::{Glamour, Look};

const W: u32 = 64;
const H: u32 = 48;
const SKY: [f64; 4] = [0.3, 0.5, 0.8, 1.0];

/// Every texel of `texture` (4 bytes a texel), rows unpadded.
fn read(ctx: &gfx::GfxContext, texture: &wgpu::Texture) -> Vec<u8> {
    read_level(ctx, texture, 0)
}

/// Every texel of mip level `level` of `texture` (4 bytes a texel), rows
/// unpadded.
fn read_level(ctx: &gfx::GfxContext, texture: &wgpu::Texture, level: u32) -> Vec<u8> {
    let size = texture.size().mip_level_size(level, texture.dimension());
    let row = size.width * 4;
    let padded = row.div_ceil(256) * 256;
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(padded * size.height * size.depth_or_array_layers),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    let mut copy = texture.as_image_copy();
    copy.mip_level = level;
    enc.copy_texture_to_buffer(
        copy,
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    ctx.queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    bytes.chunks(padded as usize).flat_map(|r| r[..row as usize].to_vec()).collect()
}

#[test]
fn the_gpu_noise_is_the_cpu_noise() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut clouds = Clouds::new(&ctx.device);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    assert_eq!(clouds.make_noise(&mut enc, &ctx.device), NOISE_PASSES);
    assert_eq!(clouds.make_noise(&mut enc, &ctx.device), 0, "made once");
    ctx.queue.submit([enc.finish()]);
    let [shape, detail, weather] = clouds.noise();
    let near = |got: &[u8], want: [f32; 4], at: &str| {
        for (g, w) in got.iter().zip(want) {
            assert!((f32::from(*g) / 255.0 - w).abs() <= 1.5 / 255.0, "{at}: {got:?} against {want:?}");
        }
    };
    let volume = |texture: &wgpu::Texture, n: u32, texel: fn([f32; 3]) -> [f32; 4]| {
        let bytes = read(&ctx, texture);
        assert_eq!(bytes.len(), (n * n * n * 4) as usize);
        for i in 0..97u32 {
            let (x, y, z) = ((i * 37) % n, (i * 53 + 7) % n, (i * 11 + 3) % n);
            let at = (((z * n + y) * n + x) * 4) as usize;
            let p = [noise::centre(x, n), noise::centre(y, n), noise::centre(z, n)];
            near(&bytes[at..at + 4], texel(p), &format!("{x} {y} {z}"));
        }
    };
    volume(shape, SHAPE_SIZE, noise::shape_texel);
    volume(detail, DETAIL_SIZE, noise::detail_texel);
    let bytes = read(&ctx, weather);
    let n = WEATHER_SIZE;
    for i in 0..97u32 {
        let (x, y) = ((i * 37) % n, (i * 53 + 7) % n);
        let at = ((y * n + x) * 4) as usize;
        near(&bytes[at..at + 4], noise::weather_texel([noise::centre(x, n), noise::centre(y, n)]), &format!("{x} {y}"));
    }
}

/// The texel of an `n`-a-side texture's bytes nearest tile position `p`.
fn nearest(bytes: &[u8], n: u32, p: &[f32]) -> [f32; 4] {
    let index = p.iter().rev().fold(0usize, |at, v| at * n as usize + ((v * n as f32) as usize).min(n as usize - 1));
    std::array::from_fn(|k| f32::from(bytes[index * 4 + k]) / 255.0)
}

/// Both kinds of item on the noise the GPU makes: Halo 2's veils (Delta
/// Halo's and the ones over skies with painted cloud layers: Coagulation's,
/// Zanzibar's, Headlong's, Burial Mounds', Containment's) and Halo 3's
/// cumulus (Valhalla's). The coverage remap leaves clear sky between the
/// clouds (well over 30% of the columns over a weather tile have no cloud)
/// and some cloud; the cloudy columns are see-through (their mean optical
/// depth under the full column's, `opacity`); below the base and above the
/// top there is none.
#[test]
fn both_styles_leave_clear_sky_and_nothing_below_the_base() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut clouds = Clouds::new(&ctx.device);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    clouds.make_noise(&mut enc, &ctx.device);
    ctx.queue.submit([enc.finish()]);
    let [shape, detail, weather] = clouds.noise();
    let (shape, detail, weather) = (read(&ctx, shape), read(&ctx, detail), read(&ctx, weather));
    let weather_at = |p: [f32; 2]| nearest(&weather, WEATHER_SIZE, &p);
    let shape_at = |p: [f32; 3]| nearest(&shape, SHAPE_SIZE, &p);
    let detail_at = |p: [f32; 3]| nearest(&detail, DETAIL_SIZE, &p);
    let items = [
        ("delta", include_str!("../../../../content/sky/tags/delta.clds.yaml")),
        ("multiplayer", include_str!("../../../../content/sky/tags/multiplayer.clds.yaml")),
        ("zanzibar", include_str!("../../../../content/sky/tags/zanzibar.clds.yaml")),
        ("headlong", include_str!("../../../../content/sky/tags/headlong.clds.yaml")),
        ("burial_mounds", include_str!("../../../../content/sky/tags/burial_mounds.clds.yaml")),
        ("containment", include_str!("../../../../content/sky/tags/containment.clds.yaml")),
        ("valhalla", include_str!("../../../../content/sky/tags/valhalla.clds.yaml")),
    ];
    for (name, text) in items {
        let look = sky_clouds::tag::read_source(text).unwrap().0;
        let n = 48;
        let (mut clear, mut cloud, mut depth) = (0, 0, 0.0f32);
        for j in 0..n {
            for i in 0..n {
                let xy = [noise::centre(i, n) * look.weather_size, noise::centre(j, n) * look.weather_size];
                let (peak, d) = light::column(&look, xy, 12, weather_at, shape_at, detail_at);
                depth += d;
                if peak < 0.01 {
                    clear += 1;
                } else if peak > 0.05 {
                    cloud += 1;
                }
            }
        }
        let all = (n * n) as f32;
        assert!(clear as f32 / all > 0.3, "{name}: clear share {}", clear as f32 / all);
        assert!(cloud as f32 / all > 0.03, "{name}: cloud share {}", cloud as f32 / all);
        if look.opacity > 0.0 {
            let cloudy = depth / (all - clear as f32).max(1.0);
            let full = -(1.0 - look.opacity.min(0.95)).ln();
            assert!(cloudy < full, "{name}: a cloudy column's mean depth {cloudy} under the full column's {full}");
        }
        // Below the base (and above the top) the densest weather, shape and
        // detail make no cloud.
        let layer = light::layer_of(&look);
        // (A cloud of type 0 stands on the layer's own base.)
        let (w, s, d) = ([1.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
        assert!(light::cloud(w, s, s, Some(d), layer, 0.2).0 > 0.5, "{name}: inside the layer it is dense");
        for h in [-2.0, -0.01, 0.0, 1.0, 1.3] {
            assert_eq!(light::cloud(w, s, s, Some(d), layer, h).0, 0.0, "{name}: {h}");
        }
    }
}

/// Looking up at 40 degrees from the origin, the layer 60 to 140 units up.
fn camera(offset: f32) -> RenderCamera {
    RenderCamera {
        position: [0.0, offset, 0.0],
        forward: [1.0, 0.0, 0.84],
        up: [0.0, 0.0, 1.0],
        fov: 70f32.to_radians(),
        projection_xy: None,
        viewport: [0, 0, H as i16, W as i16],
        near: 0.06,
        far: 1000.0,
    }
}

fn look() -> SkyClouds {
    SkyClouds {
        coverage: 0.95,
        altitude: 60.0,
        thickness: 80.0,
        density: 0.5,
        shape_size: 160.0,
        detail_size: 28.0,
        weather_size: 2400.0,
        ..Default::default()
    }
}

/// The scene's colour after one cloud frame over a sky-blue scene whose
/// depth is `stored` everywhere, drawn by `clouds` for `camera`.
fn draw(ctx: &gfx::GfxContext, clouds: &mut Clouds, camera: &RenderCamera, stored: f32) -> Vec<u8> {
    draw_look(ctx, clouds, camera, stored, &look())
}

/// [`draw`] of the layer `look`.
fn draw_look(ctx: &gfx::GfxContext, clouds: &mut Clouds, camera: &RenderCamera, stored: f32, look: &SkyClouds) -> Vec<u8> {
    draw_under(ctx, clouds, camera, stored, look, Sun::Fallback(look.fallback_sun()))
}

/// [`draw_look`] lit by `sun`.
fn draw_under(ctx: &gfx::GfxContext, clouds: &mut Clouds, camera: &RenderCamera, stored: f32, look: &SkyClouds, sun: Sun) -> Vec<u8> {
    let texture = |format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let attach = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let colour = texture(COLOUR_FORMAT, attach | wgpu::TextureUsages::COPY_SRC);
    let depth = texture(wgpu::TextureFormat::Depth24PlusStencil8, attach);
    let colour_view = colour.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    {
        let [r, g, b, a] = SKY;
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &colour_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(stored), store: wgpu::StoreOp::Store }),
                stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    let clock = Clock { seconds: 4.0, frame: 9 };
    let rect = [0.0, 0.0, W as f32, H as f32];
    let arena = gfx::ring::UploadPool::default().begin();
    let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, encoder: &mut enc, arena: &arena };
    let passes = clouds.apply(&mut uploads, &colour_view, (W, H), &depth, 0, rect, camera, look, sun, clock);
    assert!(passes >= 3);
    arena.flush(&ctx.queue);
    ctx.queue.submit([enc.finish()]);
    read(ctx, &colour)
}

/// A wall close by, under a full deck and the level's own sun, is darker than
/// the wall itself, and its blue the least. Clear sky, a sun of the layer's
/// own and clouds that do not cast leave it as it was.
#[test]
fn the_clouds_shade_the_level_under_its_own_sun() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let sun = Sun::Fixed([0.0, 0.0, 1.0]);
    let wall = |casting: fn() -> bool, look: &SkyClouds, sun: Sun| {
        draw_under(&ctx, &mut Clouds::new(&ctx.device).casting(casting), &camera(0.0), 0.005, look, sun)
    };
    let deck = SkyClouds { coverage: 1.0, deck: 1.0, shafts: 0.0, ..look() };
    let bare = wall(|| false, &deck, sun);
    let under = wall(|| true, &deck, sun);
    let mean = |pixels: &[u8], c: usize| pixels.chunks(4).map(|p| f64::from(p[c])).sum::<f64>() / (pixels.len() / 4) as f64;
    let kept = [0, 1, 2].map(|c| mean(&under, c) / mean(&bare, c).max(1.0));
    assert!(kept[2] < 0.9 && kept[0] < kept[2], "{kept:?}");
    assert_eq!(wall(|| true, &deck, Sun::Fallback([0.0, 0.0, 1.0])), wall(|| false, &deck, Sun::Fallback([0.0, 0.0, 1.0])));
    let clear = SkyClouds { coverage: 0.0, deck: 0.0, cirrus: 0.0, shafts: 0.0, ..look() };
    assert!(mean_difference(&wall(|| true, &clear, sun), &wall(|| false, &clear, sun)) < 0.01);
}

/// The mean distance of `pixels` from the sky's colour, per channel in 0..1.
fn from_sky(pixels: &[u8]) -> f64 {
    let sky = SKY.map(|c| (c * 255.0).round());
    let total: f64 = pixels.chunks(4).map(|p| (0..3).map(|i| (f64::from(p[i]) - sky[i]).abs()).sum::<f64>()).sum();
    total / (pixels.len() / 4 * 3) as f64 / 255.0
}

fn mean_difference(a: &[u8], b: &[u8]) -> f64 {
    let total: f64 = a.iter().zip(b).map(|(x, y)| (f64::from(*x) - f64::from(*y)).abs()).sum();
    total / a.len() as f64 / 255.0
}

#[test]
fn the_layer_draws_over_the_sky_and_not_over_a_near_surface() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut clouds = Clouds::new(&ctx.device);
    let sky = draw(&ctx, &mut clouds, &camera(0.0), 1.0);
    assert!(from_sky(&sky) > 0.05, "the clouds change the sky: {}", from_sky(&sky));
    // A surface one unit away (W-buffer depth 1 / far) stands in front of
    // every cloud.
    let wall = draw(&ctx, &mut clouds, &camera(0.0), 1.0 / 1000.0);
    assert!(from_sky(&wall) < 1.0 / 255.0, "nothing over a near surface: {}", from_sky(&wall));
}

/// Each eye has its own targets and so its own `Clouds`; 6.4 cm apart they
/// draw the same layer (the volume is in world space, the clock and the
/// frame are shared, and the dither follows the ray's direction).
#[test]
fn two_eyes_see_the_same_clouds() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let half = 0.064 / 3.048 / 2.0;
    let left = draw(&ctx, &mut Clouds::new(&ctx.device), &camera(-half), 1.0);
    let right = draw(&ctx, &mut Clouds::new(&ctx.device), &camera(half), 1.0);
    let signal = from_sky(&left);
    let apart = mean_difference(&left, &right);
    assert!(signal > 0.05, "{signal}");
    assert!(apart < signal * 0.1, "the eyes differ by {apart} against a signal of {signal}");
}

/// The last mip level of each volume (one texel) is the mean of the whole
/// first level, within the rounding of each level's 8-bit texels: the
/// levels are made, each the mean of the one above.
#[test]
fn the_volumes_mip_levels_are_the_means_of_the_first() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut clouds = Clouds::new(&ctx.device);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    clouds.make_noise(&mut enc, &ctx.device);
    ctx.queue.submit([enc.finish()]);
    let [shape, detail, _] = clouds.noise();
    for texture in [shape, detail] {
        let levels = texture.mip_level_count();
        assert_eq!(levels, texture.size().width.ilog2() + 1);
        let first = read(&ctx, texture);
        let n = (first.len() / 4) as f64;
        let last = read_level(&ctx, texture, levels - 1);
        assert_eq!(last.len(), 4);
        for k in 0..4 {
            let mean = first.iter().skip(k).step_by(4).map(|v| f64::from(*v)).sum::<f64>() / n;
            assert!((f64::from(last[k]) - mean).abs() <= f64::from(levels), "channel {k}: {} against {mean}", last[k]);
        }
    }
}

/// A plausible painted sky in Delta Halo's manner (display values), from
/// the in-game frames (`~/Library/Caches/h2recomp/frames/2026-12-06-j22/`,
/// `sky-noclouds.png`): a dusky indigo dome, lighter and warmer towards the
/// horizon on the sun's side (the painted glow, brightest round the sun),
/// and painted mountains along the horizon up to about 9 degrees, hazed
/// into the dome, with a dark ground below. Along world direction `dir`,
/// for the sun towards `sun`.
fn painted_sky(dir: [f32; 3], sun: [f32; 3]) -> [f32; 3] {
    let (horizon, zenith, ground) = ([0.24f32, 0.2, 0.32], [0.17f32, 0.16, 0.29], [0.07f32, 0.07, 0.1]);
    let (glow, haze_peak) = ([0.62f32, 0.42, 0.36], [0.36f32, 0.28, 0.36]);
    let up = dir[2];
    if up < -0.02 {
        return ground;
    }
    let elevation = up.max(0.0).asin().to_degrees();
    let az = dir[1].atan2(dir[0]);
    let t = up.max(0.0).sqrt();
    let dome: [f32; 3] = std::array::from_fn(|i| horizon[i] + (zenith[i] - horizon[i]) * t);
    // The glow: round the sun's azimuth, low, broad.
    let flat = (sun[0] * sun[0] + sun[1] * sun[1]).sqrt().max(1e-5);
    let side = ((dir[0] * sun[0] + dir[1] * sun[1]) / flat / (1.0 - up * up).max(1e-5).sqrt()).max(0.0);
    let toward = (dir[0] * sun[0] + dir[1] * sun[1] + dir[2] * sun[2]).max(0.0);
    let low = (1.0 - up.max(0.0)).powf(6.0);
    let g = 0.55 * side.powf(3.0) * low + 0.6 * toward.powf(24.0);
    let mut c: [f32; 3] = std::array::from_fn(|i| dome[i] + (glow[i] - dome[i]) * g.min(1.0));
    // Painted mountains: darker, bluer, hazed towards the horizon's colour
    // at their feet, up to about 9 degrees.
    let peaks = 4.5 + 2.6 * (az * 2.0 + 0.7).sin() + 1.4 * (az * 5.0 + 2.1).sin() + 0.5 * (az * 13.0).sin();
    if elevation < peaks {
        let feet = 1.0 - (elevation / peaks.max(0.1)).clamp(0.0, 1.0);
        let rock = [0.15f32, 0.14, 0.24];
        c = std::array::from_fn(|i| rock[i] + (haze_peak[i] - rock[i]) * 0.6 * feet + 0.15 * g * (glow[i] - rock[i]));
    }
    c
}

/// The preview's background seen by `camera`, `w` by `h` RGBA8 texels: the
/// painted sky ([`painted_sky`]) for the sun towards `sun`, and a ridge of
/// real ground standing against it up to about 7 degrees of elevation,
/// 3000 units away; and its W-buffer depth (`Depth16Unorm` texels: the
/// ridge and the ground at their distance over `far`, the sky at 1).
fn preview_sky(camera: &RenderCamera, w: u32, h: u32, sun: [f32; 3]) -> (Vec<u8>, Vec<u8>) {
    let (ground, rock) = ([0.07f32, 0.07, 0.10], [0.09f32, 0.09, 0.12]);
    const RIDGE: f32 = 3000.0;
    let mut colour = Vec::with_capacity((w * h * 4) as usize);
    let mut depth = Vec::with_capacity((w * h * 2) as usize);
    let stored = |dist: f32| ((dist / camera.far).clamp(0.0, 1.0) * 65535.0).round() as u16;
    for y in 0..h {
        for x in 0..w {
            let ndc = [2.0 * (x as f32 + 0.5) / w as f32 - 1.0, 1.0 - 2.0 * (y as f32 + 0.5) / h as f32];
            let (_, d) = camera.ray(ndc);
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let dir = d.map(|v| v / l);
            let up = dir[2];
            let elevation = up.asin().to_degrees();
            let az = dir[1].atan2(dir[0]);
            // A ridge of a few summits, 1 to 7.5 degrees high.
            let ridge = 4.0 + 2.2 * (az * 3.0).sin() + 1.3 * (az * 7.0 + 1.3).sin() + 0.6 * (az * 17.0 + 0.4).sin();
            // The view depth (along forward) of a surface `dist` along the ray.
            let along = |dist: f32| {
                let f = camera.forward;
                let fl = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
                dist * (dir[0] * f[0] + dir[1] * f[1] + dir[2] * f[2]) / fl
            };
            let (c, s) = if elevation < 0.0 {
                let dist = (camera.position[2] / (-up).max(1e-4)).min(RIDGE);
                (ground, stored(along(dist)))
            } else if elevation < ridge {
                (rock, stored(along(RIDGE)))
            } else {
                (painted_sky(dir, sun), u16::MAX)
            };
            colour.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
            colour.push(255);
            depth.extend(s.to_le_bytes());
        }
    }
    (colour, depth)
}

/// The world direction of texel `(x, y)` of face `face` of a cube `n`
/// texels a side, whose faces are drawn with world z turned (the frame
/// graph's face cameras): the cube's own direction (+x, -x, +y, -y, +z, -z
/// faces, rows down) with z turned.
fn cube_texel_dir(face: u32, x: u32, y: u32, n: u32) -> [f32; 3] {
    let s = 2.0 * (x as f32 + 0.5) / n as f32 - 1.0;
    let t = 2.0 * (y as f32 + 0.5) / n as f32 - 1.0;
    let c = match face {
        0 => [1.0, -t, -s],
        1 => [-1.0, -t, s],
        2 => [s, 1.0, t],
        3 => [s, -1.0, -t],
        4 => [s, -t, 1.0],
        _ => [-s, -t, -1.0],
    };
    let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    [c[0] / l, c[1] / l, -c[2] / l]
}

/// Fills `clouds`'s sky cube from `sky` (a display colour per world
/// direction) as the frame graph's sky draw would, then its levels and
/// numbers.
fn fill_sky_cube(ctx: &gfx::GfxContext, clouds: &mut Clouds, sky: impl Fn([f32; 3]) -> [f32; 3]) {
    let cube = clouds.sky_cube(&ctx.device);
    for face in 0..6 {
        let mut texels = Vec::with_capacity((SKY_SIZE * SKY_SIZE * 4) as usize);
        for y in 0..SKY_SIZE {
            for x in 0..SKY_SIZE {
                let c = sky(cube_texel_dir(face, x, y, SKY_SIZE));
                texels.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
                texels.push(255);
            }
        }
        cube.write_face(&ctx.queue, face, &texels);
    }
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    assert_eq!(cube.finish(&ctx.device, &mut enc), SKY_PASSES);
    ctx.queue.submit([enc.finish()]);
}

/// The sky cube's numbers the GPU made (`light::SkyStats`'s sixteen floats).
fn read_stats(ctx: &gfx::GfxContext, clouds: &mut Clouds) -> [f32; 16] {
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(clouds.sky_cube(&ctx.device).stats(), 0, &buffer, 0, 64u64);
    ctx.queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    std::array::from_fn(|i| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap()))
}

/// The sky cube's numbers on the GPU (from its blurred level) are the
/// CPU's twin's on the painted sky itself, within the blur: the sun found
/// at the glow (so the faces' directions and the z turn agree), the peak,
/// the dome's light and a held sky; a black cube holds none.
#[test]
fn the_sky_cubes_numbers_are_the_cpus() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let sun = {
        let (a, e) = (2.1f32, 12f32.to_radians());
        [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]
    };
    let mut clouds = Clouds::new(&ctx.device);
    fill_sky_cube(&ctx, &mut clouds, |d| painted_sky(d, sun));
    let gpu = read_stats(&ctx, &mut clouds);
    let cpu = light::sky_stats(|d| painted_sky(d, sun));
    assert_eq!(gpu[7], 1.0, "a sky is held: {gpu:?}");
    let (ga, ca) = (gpu[9].atan2(gpu[8]), cpu.sun[1].atan2(cpu.sun[0]));
    assert!((ga - ca).abs() < 0.2, "the sun's azimuth: GPU {ga}, CPU {ca}");
    assert!((ga - 2.1).abs() < 0.25, "at the glow: {ga}");
    assert!((gpu[3] - cpu.peak).abs() < 0.35 * cpu.peak, "the peak: GPU {}, CPU {}", gpu[3], cpu.peak);
    for k in 0..3 {
        assert!((gpu[k] - cpu.ambient[k]).abs() < 0.3 * cpu.ambient[k], "the sky's light: GPU {:?}, CPU {:?}", &gpu[..3], cpu.ambient);
    }
    let mut black = Clouds::new(&ctx.device);
    fill_sky_cube(&ctx, &mut black, |_| [0.0; 3]);
    assert_eq!(read_stats(&ctx, &mut black)[7], 0.0, "a black cube holds no sky");
}

/// Fills `clouds`'s paint cube from `paint` (the painted layers' light
/// over black per world direction) as the frame graph's paint draw would,
/// then its levels and numbers.
fn fill_paint_cube(ctx: &gfx::GfxContext, clouds: &mut Clouds, paint: impl Fn([f32; 3]) -> [f32; 3]) {
    let cube = clouds.paint_cube(&ctx.device);
    for face in 0..6 {
        let mut texels = Vec::with_capacity((PAINT_SIZE * PAINT_SIZE * 4) as usize);
        for y in 0..PAINT_SIZE {
            for x in 0..PAINT_SIZE {
                let c = paint(cube_texel_dir(face, x, y, PAINT_SIZE));
                texels.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
                texels.push(255);
            }
        }
        cube.write_face(&ctx.queue, face, &texels);
    }
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    assert_eq!(cube.finish(&mut enc, &PAINT_FACES), PAINT_PASSES);
    ctx.queue.submit([enc.finish()]);
}

/// The paint cube's numbers the GPU made (`PaintStats`'s four floats).
fn read_paint_stats(ctx: &gfx::GfxContext, clouds: &mut Clouds) -> [f32; 4] {
    let all = read_paint_block(ctx, clouds);
    std::array::from_fn(|i| all[i])
}

/// The paint cube's whole block (`PaintStats`: the numbers, then the
/// histogram's cumulative shares).
fn read_paint_block(ctx: &gfx::GfxContext, clouds: &mut Clouds) -> Vec<f32> {
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: PAINT_STATS_BYTES,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(clouds.paint_cube(&ctx.device).stats(), 0, &buffer, 0, PAINT_STATS_BYTES);
    ctx.queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
}

/// The painting's histogram (clouds.md, "The painted mask"): the GPU's
/// cumulative shares are the CPU twin's (`light::paint_cdf`) for a painting
/// of two values over two quarters of the sky (each in the middle of its
/// bin, so the texels' 8-bit rounding keeps its bin), within the cube's
/// filtering; and after the first draw the cube draws one face a frame in
/// turn, all six again on a cut.
#[test]
fn the_paint_cubes_histogram_is_the_twins() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let painting = |d: [f32; 3]| match (d[0] > 0.0, d[1] > 0.0) {
        (true, true) => [0.104; 3],
        (true, false) => [0.296; 3],
        _ => [0.0; 3],
    };
    let mut clouds = Clouds::new(&ctx.device);
    fill_paint_cube(&ctx, &mut clouds, painting);
    let block = read_paint_block(&ctx, &mut clouds);
    let cpu = light::paint_cdf(painting, painting);
    assert_eq!(block.len(), 4 + light::PAINT_BINS);
    for (b, want) in cpu.iter().enumerate() {
        let got = block[4 + b];
        assert!((got - want).abs() < 0.05, "bin {b}: GPU {got}, CPU {want}");
    }
    assert!((block[4 + light::PAINT_BINS - 1] - 1.0).abs() < 1e-6, "the shares end at 1");
    let cube = clouds.paint_cube(&ctx.device);
    assert_eq!(cube.due(false), &[0u8][..], "drawn: one face a frame");
    assert_eq!(cube.due(false), &[1u8][..]);
    assert_eq!(cube.due(true), &PAINT_FACES[..], "a cut draws all six");
    assert_eq!(cube.due(false), &[0u8][..]);
}

/// The painted mask (clouds.md, "The painted mask"): a painting over the
/// +x half of the sky gives the GPU's numbers the CPU's twin's (a typical
/// cloud at its value over half the sky); the clouds stand where the
/// painting has its cloud (looking up along +x, the mask's cover there
/// nearly full) and nowhere else (along -x), and a black paint cube leaves
/// the procedural weather.
#[test]
fn the_painted_shape_stands_where_the_painting_has_cloud() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let painting = |d: [f32; 3]| if d[0] > 0.0 { [0.3; 3] } else { [0.0; 3] };
    let painted = SkyClouds { paint_shape: 1.0, paint_mean: 0.9, ..look() };
    let mut clouds = Clouds::new(&ctx.device);
    fill_paint_cube(&ctx, &mut clouds, painting);
    let gpu = read_paint_stats(&ctx, &mut clouds);
    let cpu = light::paint_stats(painting);
    assert_eq!(gpu[3], 1.0, "painted cloud is held: {gpu:?}");
    assert!((gpu[0] - cpu[0]).abs() < 0.03, "the typical cloud: GPU {gpu:?}, CPU {cpu:?}");
    assert!((gpu[1] - cpu[1]).abs() < 0.05, "the cloudy share: GPU {gpu:?}, CPU {cpu:?}");
    let up = |x: f32| RenderCamera { forward: [x, 0.0, 0.84], ..camera(0.0) };
    let cloud = draw_look(&ctx, &mut clouds, &up(1.0), 1.0, &painted);
    assert!(from_sky(&cloud) > 0.03, "cloud where the painting has it: {}", from_sky(&cloud));
    let mut clouds = Clouds::new(&ctx.device);
    fill_paint_cube(&ctx, &mut clouds, painting);
    let clear = draw_look(&ctx, &mut clouds, &up(-1.0), 1.0, &painted);
    assert!(from_sky(&clear) < 1.0 / 255.0, "clear where it has none: {}", from_sky(&clear));
    let mut black = Clouds::new(&ctx.device);
    fill_paint_cube(&ctx, &mut black, |_| [0.0; 3]);
    assert_eq!(read_paint_stats(&ctx, &mut black)[3], 0.0, "a black cube holds no painting");
    let procedural = draw_look(&ctx, &mut black, &up(-1.0), 1.0, &painted);
    assert!(from_sky(&procedural) > 0.05, "no painting: the procedural weather: {}", from_sky(&procedural));
}

/// `render.clouds`'s numbers: once the cube is drawn, a few polls map its
/// numbers back and the report holds the buffer's (the lobe at the glow).
#[test]
fn the_report_reads_the_sky_cubes_numbers_back() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let sun = {
        let (a, e) = (2.1f32, 12f32.to_radians());
        [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]
    };
    let mut clouds = Clouds::new(&ctx.device);
    fill_sky_cube(&ctx, &mut clouds, |d| painted_sky(d, sun));
    let gpu = light::SkyStats::from_floats(read_stats(&ctx, &mut clouds));
    for _ in 0..64 {
        clouds.sky_cube(&ctx.device).poll_report(&ctx.device);
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        if native_render::clouds::sky_report().stats.is_some() {
            break;
        }
    }
    let got = native_render::clouds::sky_report().stats.expect("the numbers read back within 64 polls");
    assert_eq!(got, gpu);
    let (az, el) = got.lobe_degrees();
    assert!((az - 2.1f32.to_degrees()).abs() < 15.0 && el > 0.0, "{az} {el}");
}

/// Where the sun lies on `camera`'s target, its uv (y down), when it is in
/// front of the eye.
fn sun_uv(camera: &RenderCamera, sun: [f32; 3]) -> Option<[f32; 2]> {
    let p = camera.position;
    let far = [p[0] + sun[0] * 1000.0, p[1] + sun[1] * 1000.0, p[2] + sun[2] * 1000.0, 1.0];
    let clip = frame_types::transform(&camera.view_projection(), far);
    (clip[3] > 1e-4).then(|| [0.5 + 0.5 * clip[0] / clip[3], 0.5 - 0.5 * clip[1] / clip[3]])
}

/// One view of the preview: the camera, its name, and the clock of each
/// frame drawn before the result is kept.
struct Shot {
    name: String,
    camera: RenderCamera,
    seconds: f32,
}

/// Frames of a cloud tag source for review, not a check:
/// `CLOUDS_PREVIEW_OUT=dir CLOUDS_PREVIEW_ITEM=content/sky/tags/delta.clds.yaml
/// cargo xtask test -p native-render -E 'test(preview_frames)' --run-ignored only`
/// writes, at 2560x1662 (`CLOUDS_PREVIEW_SIZE=WxH` to change it), RGBA8
/// rows top-down, for five views from 20 units above the ground at a 70
/// degree field of view (`horizon`, `level`, `up`, `into-sun`, `away`):
/// `<view>-sky.rgba`, the painted sky and the ridge alone (`preview_sky`,
/// the sky cube filled from the same painted sky);
/// `<view>.rgba`, the clouds over it; `<view>-glamour.rgba`, that through
/// Glamour (bloom, the sun's glare and the grade, as the game draws it).
/// Then `seq-00` to `seq-07`, through Glamour: the camera yawing 6 degrees
/// a frame from the horizon view while the wind blows a second a frame,
/// one history throughout. The sun is `CLOUDS_PREVIEW_SUN=x,y,z` (the map's
/// own, from `render.clouds` on a running game), else the item's fallback.
#[test]
#[ignore]
fn preview_frames() {
    let (Ok(out), Ok(item)) = (std::env::var("CLOUDS_PREVIEW_OUT"), std::env::var("CLOUDS_PREVIEW_ITEM")) else {
        eprintln!("CLOUDS_PREVIEW_OUT and CLOUDS_PREVIEW_ITEM unset; skipping");
        return;
    };
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let text = std::fs::read_to_string(root.join(&item)).expect("the item");
    let look = sky_clouds::tag::read_source(&text).expect("the item reads").0;
    let (w, h) = std::env::var("CLOUDS_PREVIEW_SIZE")
        .ok()
        .and_then(|s| {
            let (a, b) = s.split_once('x')?;
            Some((a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?))
        })
        .unwrap_or((2560, 1662));
    let sun = std::env::var("CLOUDS_PREVIEW_SUN")
        .ok()
        .and_then(|s| {
            let v: Vec<f32> = s.split(',').filter_map(|c| c.trim().parse().ok()).collect();
            let l = v.iter().map(|c| c * c).sum::<f32>().sqrt();
            (v.len() == 3 && l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
        })
        .unwrap_or_else(|| look.fallback_sun());
    let az = sun[1].atan2(sun[0]);
    let elevation = sun[2].clamp(-1.0, 1.0).asin().to_degrees();
    let camera = |yaw: f32, pitch: f32| {
        let p = pitch.to_radians();
        RenderCamera {
            position: [0.0, 0.0, 20.0],
            forward: [p.cos() * yaw.cos(), p.cos() * yaw.sin(), p.sin()],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, h as i16, w as i16],
            near: 0.06,
            far: 20000.0,
        }
    };
    let views: Vec<(&str, f32, f32)> = vec![
        ("horizon", 0.0, 8.0),
        ("level", 0.0, 1.0),
        ("up", 0.0, 35.0),
        ("into-sun", az, (elevation - 10.0).max(4.0)),
        ("away", az + std::f32::consts::PI, 10.0),
    ];
    let texture = |format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let attach = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let colour = texture(COLOUR_FORMAT, attach | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST);
    // Depth16Unorm takes a copy from the CPU; the clouds read its depth.
    let depth = texture(wgpu::TextureFormat::Depth16Unorm, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    let scene = Target {
        view: colour.create_view(&Default::default()),
        layers: colour.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        }),
        texture: colour.clone(),
        format: COLOUR_FORMAT,
        size: (w, h),
        level: 0,
    };
    let full = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let mut glamour = Glamour::new(&ctx.device);
    let glamour_look = Look::GLAMOUR.with(true, false);
    std::fs::create_dir_all(&out).unwrap();
    let save = |name: &str| {
        let pixels = read(&ctx, &colour);
        std::fs::write(std::path::Path::new(&out).join(format!("{name}.rgba")), pixels).unwrap();
    };
    // Draws `shots` in turn with one `Clouds` (one history), each `settle`
    // frames, keeping the clouds and the Glamour frame of each.
    let mut run = |shots: &[Shot], settle: u32, keep_plain: bool| {
        let mut clouds = Clouds::new(&ctx.device);
        fill_sky_cube(&ctx, &mut clouds, |d| painted_sky(d, sun));
        let mut frame = 0u32;
        for shot in shots {
            let (background, stored) = preview_sky(&shot.camera, w, h, sun);
            if keep_plain {
                std::fs::write(std::path::Path::new(&out).join(format!("{}-sky.rgba", shot.name)), &background).unwrap();
            }
            ctx.queue.write_texture(
                depth.as_image_copy(),
                &stored,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 2), rows_per_image: Some(h) },
                full,
            );
            let rect = [0.0, 0.0, w as f32, h as f32];
            for _ in 0..settle {
                ctx.queue.write_texture(
                    colour.as_image_copy(),
                    &background,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                    full,
                );
                let mut enc = ctx.device.create_command_encoder(&Default::default());
                let clock = Clock { seconds: shot.seconds, frame };
                // The item's sun (or the map's own), as in a game without
                // the Dynamic lighting; the painted glow is round it.
                let arena = gfx::ring::UploadPool::default().begin();
                let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, encoder: &mut enc, arena: &arena };
                clouds.apply(&mut uploads, &scene.view, (w, h), &depth, 0, rect, &shot.camera, &look, Sun::Fallback(sun), clock);
                arena.flush(&ctx.queue);
                ctx.queue.submit([enc.finish()]);
                frame += 1;
            }
            if keep_plain {
                save(&shot.name);
            }
            let mut enc = ctx.device.create_command_encoder(&Default::default());
            glamour.apply(&ctx.device, &mut enc, &scene, None, &glamour_look, sun_uv(&shot.camera, sun), None);
            ctx.queue.submit([enc.finish()]);
            save(&format!("{}{}", shot.name, if keep_plain { "-glamour" } else { "" }));
        }
    };
    for (name, yaw, pitch) in views {
        // Each view its own history: settled over 16 frames.
        run(&[Shot { name: name.into(), camera: camera(yaw, pitch), seconds: 4.0 }], 16, true);
    }
    let sequence: Vec<Shot> = (0..8)
        .map(|k| Shot { name: format!("seq-{k:02}"), camera: camera((6.0 * k as f32).to_radians(), 8.0), seconds: 4.0 + k as f32 })
        .collect();
    run(&sequence, 4, false);
}

/// What a walk's observer is told of the clouds, as text: each run, slot
/// and stage, and each draw by its stage, its shader (the pass's label)
/// and its target.
struct Told(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl native_render::frame_graph::WalkObserver for Told {
    fn recording(&self) -> bool {
        true
    }
    fn pass(&mut self, colour: frame_types::TargetRef, depth: frame_types::TargetRef) {
        self.0.lock().unwrap().push(format!("pass {colour:?} {depth:?}"));
    }
    fn slot(&mut self, view: u8, slot: &'static str) {
        self.0.lock().unwrap().push(format!("slot {view} {slot}"));
    }
    fn stage(&mut self, name: &'static str) {
        self.0.lock().unwrap().push(format!("stage {name}"));
    }
    fn draw(&mut self, draw: &native_render::frame_graph::DrawNote) {
        self.0.lock().unwrap().push(format!("draw {} {} {}", draw.stage, draw.summary.shader, draw.target));
    }
    fn clear(&mut self) {}
    fn copy(&mut self, _: frame_types::TargetRef, _: frame_types::TargetRef) {}
    fn snapshot(&mut self, _: usize, _: &mut dyn FnMut() -> Result<native_render::frame_graph::Snapshot, String>) {}
    fn complete(self: Box<Self>, _: &native_render::frame_graph::FrameReport, _: u64) {}
}

/// A stage that draws nothing, in its view's `slot`.
struct Quiet(&'static str);

impl native_render::Stage for Quiet {
    fn name(&self) -> &'static str {
        self.0
    }
    fn record(&mut self, _: &gfx::external::ExternalAttachments, _: &native_render::program::ViewInputs) -> native_render::StageWork {
        native_render::StageWork::Encoded(gfx::external::ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }
}

/// A sky-blue frame with game view 0 looking up into [`look`]'s layer: an
/// opaque stage and a transparent one, watched by `told` when given.
fn cloud_frame(told: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>) -> native_render::Frame {
    use frame_scene::{SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
    use frame_types::{Slot, SlotAt, TargetRef};
    use native_render::FrameOp;
    let mut b = SceneBuilder::default();
    b.begin(SceneId::default());
    // The whole guest frame (top, left, bottom, right).
    let camera = RenderCamera { viewport: [0, 0, 480, 640], ..camera(0.0) };
    b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
    let scene = b.seal(Stamp::default()).expect("a scene");
    let [r, g, b, a] = SKY.map(|c| c as f32);
    let stage = |slot, name| FrameOp::Stage { slot: SlotAt { slot, view: 0 }, stage: Box::new(Quiet(name)) };
    let ops = vec![
        FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
        FrameOp::Clear {
            colour: TargetRef::SceneColour,
            depth: TargetRef::SceneDepth,
            clear: gfx::Clear { color: Some([r, g, b, a]), depth: Some(1.0), stencil: Some(0), color_mask: None },
        },
        stage(Slot::Opaque, "world"),
        stage(Slot::Transparents, "glass"),
    ];
    let observe: Option<native_render::frame_graph::Observe> =
        told.map(|t| Box::new(move |_, _| Box::new(Told(t)) as Box<dyn native_render::frame_graph::WalkObserver>) as _);
    native_render::Frame {
        scene,
        ops,
        present: gfx::present_camera::Present::Guest { image: None, reference: false },
        readback: None,
        observe,
        projection_factor: None,
        particles: None,
    }
}

/// A headless frame through the frame graph with Clouds On and a layer in
/// force (an `h2 serve` with `H2_BOOT_GFX`, a `render.capture`): the
/// capture holds the layer, and the walk tells its observer
/// (`render.frame`) of the clouds' passes, a run of their own on the
/// scene's colour after the view's last stage before its transparents,
/// the noise's passes first on the layer's first frame
/// (docs/engine/native-render/post/clouds.md, "The passes").
#[test]
fn a_headless_frame_with_clouds_on_records_the_cloud_passes() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    use native_render::options::Clouds as Row;
    let size = (160, 120);
    let on = native_render::RenderOptions { lighting: native_render::lighting::Lighting::Dynamic, clouds: Row::On, ..Default::default() };
    let off = native_render::RenderOptions { clouds: Row::Off, ..on };
    sky_clouds::set(Some(look()));
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut renderer = native_render::Renderer::new(ctx.clone(), size);
    let with = renderer.capture_frame_with(&mut cloud_frame(Some(told.clone())), size, on);
    let lines = told.lock().unwrap().clone();
    let without = native_render::Renderer::new(ctx.clone(), size).capture_frame_with(&mut cloud_frame(None), size, off);
    // Fast: the same passes from a smaller march, and clouds all the same.
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let quick = native_render::RenderOptions { clouds: Row::Fast, ..on };
    let quick = native_render::Renderer::new(ctx.clone(), size).capture_frame_with(&mut cloud_frame(Some(told.clone())), size, quick);
    let quick_lines = told.lock().unwrap().clone();
    // Retail, the row On all the same: no cloud stage and the same frame.
    let retail = |clouds: Row| {
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let options = native_render::RenderOptions { lighting: native_render::lighting::Lighting::Retail, clouds, ..Default::default() };
        let frame = native_render::Renderer::new(ctx.clone(), size).capture_frame_with(&mut cloud_frame(Some(told.clone())), size, options);
        let lines: Vec<String> = told.lock().unwrap().clone();
        (frame.rgba, lines)
    };
    let (retail_on, retail_lines) = retail(Row::On);
    assert!(retail_lines.iter().any(|l| l == "stage world") && !retail_lines.iter().any(|l| l == "stage clouds"), "{retail_lines:#?}");
    assert_eq!(retail_on, retail(Row::Off).0, "Retail draws the same frame whatever the row says");
    sky_clouds::set(None);

    let at = |line: &str| lines.iter().position(|l| l == line).unwrap_or_else(|| panic!("{line:?} in {lines:#?}"));
    let clouds = at("stage clouds");
    assert!(at("stage world") < clouds && clouds < at("stage glass"), "after the opaque stage, before the transparents: {lines:#?}");
    assert_eq!(lines[clouds - 2..clouds], ["pass SceneColour None".to_string(), "slot 0 opaque".to_string()], "{lines:#?}");
    let named: Vec<String> = lines[clouds + 1..].iter().take_while(|l| l.starts_with("draw clouds ")).cloned().collect();
    assert_eq!(named.len() as u64, NOISE_PASSES + native_render::clouds::PASSES, "{named:#?}");
    assert!(named[..NOISE_PASSES as usize].iter().all(|l| l.starts_with("draw clouds Clouds noise")), "{named:#?}");
    let frame_passes: Vec<String> = named[NOISE_PASSES as usize..].iter().map(|l| l["draw clouds ".len()..].to_string()).collect();
    for (told, (label, _)) in frame_passes.iter().zip(native_render::clouds::frame_passes(size, native_render::clouds::march_scale(&look(), false))) {
        assert!(told.starts_with(&format!("{label} ")), "{told} is {label}");
    }
    assert!(frame_passes.last().is_some_and(|l| l.ends_with(&format!("{}x{} {:?}", size.0, size.1, COLOUR_FORMAT))), "the composite draws the scene: {frame_passes:#?}");

    let difference = mean_difference(&with.rgba, &without.rgba);
    assert!(difference > 0.02, "the capture holds the layer: {difference}");
    let (apart, drawn) = (mean_difference(&quick.rgba, &with.rgba), mean_difference(&quick.rgba, &without.rgba));
    assert!(drawn > 0.02 && apart < drawn * 0.5, "a fast layer is the same layer: {drawn} from none, {apart} from the full one");
    let marched = native_render::clouds::frame_passes(size, 3)[2].1.expect("the march has a target").0;
    let line = quick_lines.iter().find(|l| l.starts_with("draw clouds Clouds march ")).expect("a march");
    assert!(line.contains(&format!("{}x{}", marched.0, marched.1)), "{line} is of {marched:?}");
}
