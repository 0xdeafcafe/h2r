use super::*;
use crate::layer::{Layer, Put};
use spark_motion::pulse;

fn pose() -> Pose {
    Pose { at: [70.3, 71.8], yaw: 0.0, pitch: 0.0, roll: 0.0, glow: 1.0, open: 1.0, red: 0.0, float: [0.0; 2] }
}

fn gpu() -> gfx::GfxContext {
    gfx::GfxContext::headless().unwrap()
}

fn read(gpu: &gfx::GfxContext, texture: &wgpu::Texture) -> Vec<[u8; 4]> {
    let [w, h] = [texture.width(), texture.height()];
    let row = (w * 4).next_multiple_of(256);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    bytes.chunks(row as usize).flat_map(|line| line[..(w * 4) as usize].as_chunks::<4>().0.to_vec()).collect()
}

fn bright(p: [u8; 4]) -> f32 {
    0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2])
}

#[test]
fn he_lies_on_whole_pixels_and_moves_by_less() {
    let size = Size { tall: 60.0, scale: 2.0 };
    for step in 0..50 {
        let pose = Pose { at: [70.3 + step as f32 * 0.07, 71.8], ..pose() };
        let (rect, side, off) = lies(&pose, size);
        assert!(rect.iter().all(|v| (v * 2.0).fract() == 0.0), "{rect:?}");
        let middle = (rect[0] + rect[2]) * 0.5 + off[0] * side as f32 / 4.0;
        assert!((middle - pose.at[0]).abs() < 1e-3);
    }
}

#[test]
fn he_has_strong_light_and_clear_corners() {
    let gpu = gpu();
    let mut portrait = Portrait::new(&gpu.device, &gpu.queue, &ball());
    let size = Size { tall: 60.0, scale: 2.0 };
    assert!(portrait.draw(&gpu.device, &gpu.queue, &pose(), size).fresh);
    assert!(!portrait.draw(&gpu.device, &gpu.queue, &pose(), size).fresh);
    let texture = portrait.texture().unwrap();
    let (side, all) = (texture.width() as usize, read(&gpu, texture));
    // In halves of him from his middle, right and up.
    let at = |x: f32, y: f32| {
        let to = |v: f32| ((v / monitor::REACH * 0.5 + 0.5) * side as f32) as usize;
        all[to(-y) * side + to(x)]
    };
    assert_eq!(all[0][3], 0, "the corner is not clear");
    assert_eq!(at(0.5, 0.7)[3], 255);
    let [key, under, eye, socket] = [at(-0.66, 0.70), at(0.35, -0.80), at(0.0, 0.10), at(0.0, -0.42)].map(bright);
    assert!(key > 200.0, "the lit side is grey: {key}");
    assert!(under < 80.0, "the underside is not dark: {under}");
    assert!(eye > 190.0 && socket < 110.0, "the eye {eye} does not stand out of {socket}");
    // Outside him is his shadow, in the blue of the light in him.
    let shadow = at(0.0, -1.18);
    assert!(shadow[3] > 60 && bright(shadow) < 110.0, "{shadow:?}");
    assert!(shadow[2] > shadow[0] + 60, "no blue round him: {shadow:?}");
    let beside = at(1.15, 0.1);
    assert!(beside[2] > beside[0] + 60 && beside[3] > 20, "no blue beside him: {beside:?}");
}

#[test]
fn the_layer_puts_him_over_the_page_and_changes_nothing_else() {
    let gpu = gpu();
    let target = |format| gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: 400, height: 300, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut portrait = Portrait::new(&gpu.device, &gpu.queue, &ball());
    let drawn = portrait.draw(&gpu.device, &gpu.queue, &pose(), Size { tall: 60.0, scale: 2.0 });
    for format in [wgpu::TextureFormat::Rgba8UnormSrgb, FORMAT] {
        let window = target(format);
        let mut layer = Layer::default();
        assert!(!layer.has(&window));
        let page = layer.page(&gpu.device, &window);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &page,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.2, g: 0.4, b: 0.1, a: 1.0 }), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        }));
        layer.put(&gpu.device, &mut encoder, &window, None);
        gpu.queue.submit([encoder.finish()]);
        let without = read(&gpu, &window);
        assert!(layer.has(&window) && without.iter().all(|p| *p == without[0]));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let picture = portrait.texture().unwrap();
        layer.put(&gpu.device, &mut encoder, &window, Some(Put { picture, rect: drawn.rect, scale: 2.0, seen: 1.0, rings: &[], but: None }));
        gpu.queue.submit([encoder.finish()]);
        let with = read(&gpu, &window);
        let [l, t, r, b] = drawn.rect.map(|v| (v * 2.0) as usize);
        let mut changed = 0;
        for (n, (a, b_)) in with.iter().zip(&without).enumerate() {
            let (x, y) = (n % 400, n / 400);
            changed += usize::from(a != b_);
            assert!(a == b_ || (l..r).contains(&x) && (t..b).contains(&y), "{x} {y}");
        }
        assert!(changed > 5000, "{changed}");
        // Over a page drawn into the window itself he is the same.
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        layer.put(&gpu.device, &mut encoder, &window, None);
        layer.over(&gpu.device, &mut encoder, &window, Put { picture, rect: drawn.rect, scale: 2.0, seen: 1.0, rings: &[], but: None });
        gpu.queue.submit([encoder.finish()]);
        assert!(!layer.keeps() && !layer.has(&window), "an old page would be shown");
        assert_eq!(read(&gpu, &window), with);
        // What is solid of him is the same on any window.
        let all = read(&gpu, picture);
        let middle = (r - l) / 2;
        let own = all[(middle - 30) * (r - l) + middle];
        let shown = with[(t + middle - 30) * 400 + l + middle];
        assert!((0..3).all(|c| own[c].abs_diff(shown[c]) <= 2), "{format:?}: {own:?} {shown:?}");
        // His ring goes out behind him, and behind his box.
        let rings: Vec<_> = pulse::drawn(pulse::Ring { out: 1.9, seen: 1.0 }, &pose(), 60.0).collect();
        let but = Some([0.0, 0.0, 40.0, 200.0]);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        layer.page(&gpu.device, &window);
        layer.put(&gpu.device, &mut encoder, &window, Some(Put { picture, rect: drawn.rect, scale: 2.0, seen: 1.0, rings: &rings, but }));
        gpu.queue.submit([encoder.finish()]);
        let ringed = read(&gpu, &window);
        let near = |all: &[[u8; 4]], x: f32, y: f32| all[(y * 2.0) as usize * 400 + (x * 2.0) as usize];
        let line = 1.9 * 30.0;
        let [x, y] = pose().at;
        assert!(bright(near(&ringed, x + line, y)) > bright(near(&with, x + line, y)) + 25.0, "{format:?}: no ring");
        assert_eq!(near(&ringed, x - line, y), near(&with, x - line, y), "{format:?}: over his box");
        let (now, was) = (near(&ringed, x, y), near(&with, x, y));
        assert!((0..3).all(|c| now[c].abs_diff(was[c]) <= 2), "{format:?}: over him, {now:?} {was:?}");
    }
}
