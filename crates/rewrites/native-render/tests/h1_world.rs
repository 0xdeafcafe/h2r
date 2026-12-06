//! The Halo 1 family bound to the world pass and the object path
//! (docs/rewrites/native-render/h1-shaders.md, slice 1): a part draws
//! through the placeholder, the transparent-list entries follow the sort
//! table and an object material names its look by group alone. Invented
//! tags and texels only.

use map::{FourCC, TagId};
use native_render::h1::look::{self, Origin, SortClass};
use tags::material::{H1Group, ShaderLibrary};
use tags::shader::Metadata;

fn map() -> (ShaderLibrary, Vec<TagId>, TagId, TagId) {
    let ids: Vec<TagId> = (0..9).map(|i| TagId(0xe300_0000 + i)).collect();
    let shad = TagId(0xe301_0000);
    let bitm = TagId(0xe302_0000);
    let mut tags: Vec<(TagId, FourCC, u32)> = ids.iter().zip(H1Group::ALL).map(|(&id, g)| (id, g.fourcc(), 0)).collect();
    tags.push((shad, FourCC(*b"shad"), 0));
    tags.push((bitm, FourCC(*b"bitm"), 0));
    (ShaderLibrary::new(Metadata::new(0x8000_0000, vec![0; 16]), tags), ids, shad, bitm)
}

#[test]
fn h1_world_transparent_entries_follow_the_sort_table() {
    let tag = TagId(1);
    for g in H1Group::ALL {
        let l = look::look(g, tag, Origin::World, false);
        match (g.transparent(), l.transparent_entry()) {
            (false, None) => {}
            (true, Some(e)) => assert_eq!((e.slot, e.class), (frame_types::Slot::Transparents, SortClass::World), "{g:?}"),
            other => panic!("{g:?}: {other:?}"),
        }
    }
    let object = look::look(H1Group::Sgla, tag, Origin::Object, true);
    let e = object.transparent_entry().unwrap();
    assert_eq!((e.slot, e.class), (frame_types::Slot::AfterLights, SortClass::Object));
}

#[test]
fn h1_world_an_object_material_names_its_look_by_group_alone() {
    let (lib, ids, shad, bitm) = map();
    for (&id, group) in ids.iter().zip(H1Group::ALL) {
        let l = native_render::object_program::h1_look(&lib, id, false).expect("a Halo 1 group");
        assert_eq!((l.group, l.tag), (group, id));
        assert_eq!(l.sort.is_some(), group.transparent());
        if let Some(e) = l.transparent_entry() {
            assert_eq!(e.class, SortClass::Object);
        }
    }
    // A Halo 2 shader and a tag that is no shader are not Halo 1's.
    assert!(native_render::object_program::h1_look(&lib, shad, false).is_none());
    assert!(native_render::object_program::h1_look(&lib, bitm, false).is_none());
}

/// A triangle covering the target, drawn by `group`'s look through the
/// world binding over a lightmap page of 128: the pixel is the base (white)
/// times the page.
fn draw(group: H1Group) -> [u8; 4] {
    use native_render::program::{VIEW_CONSTANTS, ViewInputs};
    use native_render::world::{Batch, LightmapKey, World, WorldVertex};
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return [128, 128, 128, 255];
    };
    const SIZE: u32 = 8;
    let vertex = |x: f32, y: f32| WorldVertex { position: [x, y, 0.0], uv: [0.5, 0.5], lightmap_uv: [0.5, 0.5], ..Default::default() };
    let page = LightmapKey { page: 0, palette: None };
    let world = World {
        batches: vec![Batch { material: 3, lightmap: Some(page), first_draw: 0, draw_count: 1 }],
        ..Default::default()
    };
    let looks = [(3, look::look(group, TagId(1), Origin::World, false))].into();
    let mut h1 = native_render::h1::world::H1World::new(
        &ctx.device,
        &ctx.queue,
        &world,
        looks,
        &mut |_| None,
        &mut |_| Some(native_render::gpu::Image::solid([128, 128, 128, 255])),
    )
    .expect("a batch of the look's material");
    let (color_format, depth_format) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
    assert!(h1.pipelines(&ctx.device, color_format, depth_format, &wgpu::StencilState::default()));
    // The game's view layout: clip rows c[0..3], the viewport at c[10], c[11].
    let half = SIZE as f32 / 2.0;
    let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
    constants[0] = [1.0, 0.0, 0.0, 0.0];
    constants[1] = [0.0, 1.0, 0.0, 0.0];
    constants[3] = [0.0, 0.0, 0.0, 1.0];
    constants[10] = [half, -half, 0.0, 0.0];
    constants[11] = [half, half, 0.0, 0.0];
    let z = 16_777_215.0;
    let view = ViewInputs {
        eye_view: false,
        constants,
        guest_size: (SIZE, SIZE),
        size: (SIZE, SIZE),
        z_scale: z,
        w_clip: Some(([0.0, z], false)),
    };
    let (buffer, offset, bytes) = h1.frame_write(&view);
    ctx.queue.write_buffer(&buffer, offset, &bytes);
    let vertices = [vertex(-1.0, -1.0), vertex(3.0, -1.0), vertex(-1.0, 3.0)];
    let vbuf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: std::mem::size_of_val(&vertices) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    ctx.queue.write_buffer(&vbuf, 0, bytemuck::cast_slice(&vertices));
    let target = |format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let color = target(color_format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let depth = target(depth_format, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let (color_view, depth_view) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let (pipeline, frame, bound) =
            h1.batch(0, 3, color_format, depth_format, &wgpu::StencilState::default()).expect("the batch binds");
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, bound, &[]);
        pass.set_vertex_buffer(0, vbuf.slice(..));
        pass.draw(0..3, 0..1);
    }
    ctx.queue.submit([encoder.finish()]);
    let pixels = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

#[test]
fn h1_world_a_part_draws_through_the_placeholder() {
    // Opaque and transparent looks both give base (white) times the page.
    for group in [H1Group::Senv, H1Group::Schi, H1Group::Smet] {
        let [r, g, b, a] = draw(group);
        assert!([r, g, b].iter().all(|&c| (126..=130).contains(&c)), "{group:?}: {r} {g} {b}");
        assert_eq!(a, 255, "{group:?}");
    }
}

#[test]
fn h1_world_the_view_block_is_the_translated_views_constants() {
    use native_render::program::{VIEW_CONSTANTS, ViewInputs};
    let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
    constants[0] = [1.0, 2.0, 3.0, 4.0];
    constants[11] = [5.0, 6.0, 7.0, 8.0];
    constants[12] = [9.0, 10.0, 11.0, 12.0];
    constants[16] = [13.0, 14.0, 15.0, 16.0];
    let view = ViewInputs { eye_view: false, constants, guest_size: (640, 480), size: (640, 480), z_scale: 100.0, w_clip: Some(([1.0, 99.0], true)) };
    let f = native_render::h1::world::frame_bytes(&view);
    assert_eq!(&f[0..4], &[1.0, 2.0, 3.0, 4.0]);
    assert_eq!(&f[20..24], &[5.0, 6.0, 7.0, 8.0]);
    assert_eq!(&f[24..28], &[640.0, 480.0, 100.0, 0.0]);
    assert_eq!(&f[28..32], &[1.0, 99.0, 2.0, 0.0], "a clamped range");
    assert_eq!(&f[36..40], &[9.0, 10.0, 11.0, 12.0]);
    assert_eq!(&f[40..44], &[13.0, 14.0, 15.0, 16.0]);
    assert_eq!(f[47], 0.0, "the default lightmap.scale of 1 is a multiplier of 1 + 0");
}
