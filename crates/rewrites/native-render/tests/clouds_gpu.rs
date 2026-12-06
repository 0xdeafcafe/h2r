//! The cloud layer (`native_render::clouds`) on a headless device (skips
//! without an adapter): the noise the compute passes make is the CPU's and
//! its mip levels are means of it, the layer draws over the sky and not
//! over a near surface, and two eyes 6.4 cm apart see the same clouds.
//! `preview_frames` renders an item's review sheet.
#![cfg(feature = "gpu")]
use frame_types::RenderCamera;
use frame_types::sky_clouds::SkyClouds;
use native_render::clouds::{Clock, Clouds, DETAIL_SIZE, NOISE_PASSES, SHAPE_SIZE, WEATHER_SIZE, light, noise};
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

/// Both kinds of item on the noise the GPU makes: Delta Halo's deck layer
/// and the multiplayer maps' cumulus towers. The coverage remap leaves clear sky
/// between the clouds (well over 30% of the columns over a weather tile
/// have no cloud) and some cloud, and below the base and above the top
/// there is none.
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
        ("delta", include_str!("../../../../content/sky/delta.clouds.yaml")),
        ("multiplayer", include_str!("../../../../content/sky/multiplayer.clouds.yaml")),
    ];
    for (name, text) in items {
        let look = SkyClouds::parse(text).unwrap();
        let n = 48;
        let (mut clear, mut cloud) = (0, 0);
        for j in 0..n {
            for i in 0..n {
                let xy = [noise::centre(i, n) * look.weather_size, noise::centre(j, n) * look.weather_size];
                let (peak, _) = light::column(&look, xy, 12, weather_at, shape_at, detail_at);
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
        // Below the base (and above the top) the densest weather, shape and
        // detail make no cloud.
        let layer = light::layer_of(&look);
        let (w, s, d) = ([1.0, 1.0, 1.0, 1.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
        assert!(light::cloud(w, s, 1.0, Some(d), layer, 0.2).0 > 0.5, "{name}: inside the layer it is dense");
        for h in [-2.0, -0.01, 0.0, 1.0, 1.3] {
            assert_eq!(light::cloud(w, s, 1.0, Some(d), layer, h).0, 0.0, "{name}: {h}");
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
    let passes = clouds.apply(&ctx.device, &mut enc, &colour_view, (W, H), &depth, 0, rect, camera, &look(), look().fallback_sun(), clock);
    assert!(passes >= 3);
    ctx.queue.submit([enc.finish()]);
    read(ctx, &colour)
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

/// Delta Halo's dome behind the preview, as display values, from the
/// in-game frames (`~/Library/Caches/h2recomp/frames/2026-12-06-delta-rebake/`):
/// a dark indigo overhead, darker towards the horizon and the mountains, no
/// glow round the sun (Glamour draws that), and below the horizon a dark
/// ground. A ridge stands against the sky up to about 7 degrees of
/// elevation, 3000 units away. `w` by `h` RGBA8 texels seen by `camera`,
/// and its W-buffer depth (`Depth16Unorm` texels: the ridge and the ground
/// at their distance over `far`, the sky at 1).
fn preview_sky(camera: &RenderCamera, w: u32, h: u32) -> (Vec<u8>, Vec<u8>) {
    let (horizon, zenith, ground, rock) =
        ([0.10f32, 0.10, 0.20], [0.18f32, 0.16, 0.30], [0.07f32, 0.07, 0.10], [0.09f32, 0.09, 0.12]);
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
                let t = up.max(0.0).sqrt();
                (std::array::from_fn(|i| horizon[i] + (zenith[i] - horizon[i]) * t), u16::MAX)
            };
            colour.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
            colour.push(255);
            depth.extend(s.to_le_bytes());
        }
    }
    (colour, depth)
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

/// Frames of a cloud item for review, not a check:
/// `CLOUDS_PREVIEW_OUT=dir CLOUDS_PREVIEW_ITEM=content/sky/delta.clouds.yaml
/// cargo xtask test -p native-render -E 'test(preview_frames)' --run-ignored only`
/// writes, at 2560x1662 (`CLOUDS_PREVIEW_SIZE=WxH` to change it), RGBA8
/// rows top-down, for five views from 20 units above the ground at a 70
/// degree field of view (`horizon`, `level`, `up`, `into-sun`, `away`):
/// `<view>-sky.rgba`, the dome and the ridge alone (`preview_sky`);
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
    let look = SkyClouds::parse(&text).expect("the item parses");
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
        let mut frame = 0u32;
        for shot in shots {
            let (background, stored) = preview_sky(&shot.camera, w, h);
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
                clouds.apply(&ctx.device, &mut enc, &scene.view, (w, h), &depth, 0, rect, &shot.camera, &look, sun, clock);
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
