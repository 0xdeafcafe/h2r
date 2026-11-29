//! The renderer on the host's GPU, over the same scene load the browser
//! runs. Skipped where wgpu finds no adapter.

use super::*;
use crate::camera::{Orbit, look_at, mul, perspective};
use crate::scene::{load, tests::sources};
use scenario_edit::fixture;

const SIZE: [u32; 2] = [64, 64];

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&Default::default())).ok()
}

/// Draws `view_proj` into a 64 by 64 `Rgba8Unorm` texture and reads back
/// its centre pixel.
fn centre_pixel(device: &wgpu::Device, queue: &wgpu::Queue, r: &mut Renderer, view_proj: &Mat4) -> [u8; 4] {
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    r.render(device, queue, &target.create_view(&Default::default()), SIZE, view_proj);
    let row = 256u32;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * SIZE[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(SIZE[1]) },
        },
        wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap();
    let at = (SIZE[1] / 2 * row + SIZE[0] / 2 * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 3)
}

/// The fixture's floor seen from above is its base map times its lightmap
/// page doubled: the page's half grey leaves the base colour as it is.
/// Looking away from it shows the clear colour.
#[test]
fn the_floor_draws_as_its_base_map_lit_by_its_page() {
    let Some((device, queue)) = device() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let scene = load(sources(fixture::fixture_with_textured_bsp())).unwrap();
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, scene);
    let c = fixture::TEX_FLOOR / 2.0;
    let projection = perspective(1.0, 1.0, 0.1, 100.0);
    let down = mul(&projection, &look_at([c, c, 3.0], [c, c, 0.0], [0.0, 1.0, 0.0]));
    let [red, green, blue, _] = fixture::TEX_BASE_RGBA;
    let lit = |v: u8| (f32::from(v) * (128.0 / 255.0) * 2.0).round().min(255.0) as u8;
    let px = centre_pixel(&device, &queue, &mut r, &down);
    assert!(near(px, [lit(red), lit(green), lit(blue), 255]), "{px:?}");
    let up = mul(&projection, &look_at([c, c, 3.0], [c, c, 6.0], [0.0, 1.0, 0.0]));
    let px = centre_pixel(&device, &queue, &mut r, &up);
    let clear = [CLEAR.r, CLEAR.g, CLEAR.b, CLEAR.a].map(|v| (v * 255.0).round() as u8);
    assert!(near(px, clear), "{px:?}");
}

/// The orbit's camera, from inside the floor's box, sees the floor drawn.
#[test]
fn the_orbit_sees_the_scene() {
    let Some((device, queue)) = device() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let scene = load(sources(fixture::fixture_with_textured_bsp())).unwrap();
    let orbit = Orbit::around(scene.bounds.0, scene.bounds.1);
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, scene);
    let px = centre_pixel(&device, &queue, &mut r, &orbit.view_proj(10.0, 1.0));
    let clear = [CLEAR.r, CLEAR.g, CLEAR.b, CLEAR.a].map(|v| (v * 255.0).round() as u8);
    assert!(!near(px, clear), "the centre shows the floor: {px:?}");
}
