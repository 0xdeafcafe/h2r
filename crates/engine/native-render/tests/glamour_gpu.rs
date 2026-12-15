//! Check the real contact filter on thin slices of a 1080-pixel target.
#![cfg(feature = "gpu")]

use frame_types::TargetRef;
use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT, Targets};
use native_render::glamour::{Glamour, Lens, Look, PASSES};
use native_render::render_scale::RenderScale;

// Each stripe puts the quarter texel centre and the pixel before it at
// distinct depths. No off-centre blur tap can see either surface. The
// second band is a shallow crease to catch a bypassed depth path.
fn stripes(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Contact stripes"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
            @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                let xy = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
                return vec4f(xy[i], 0., 1.);
            }
            struct Pixel {
                @location(0) colour: vec4f,
                @builtin(frag_depth) depth: f32,
            }
            @fragment fn fs(@builtin(position) pos: vec4f) -> Pixel {
                let n = u32(max(pos.x, pos.y));
                var d = 0.4;
                if n == 89u || n == 137u || n == 253u || n == 397u { d = 0.1; }
                if n == 90u || n == 138u || n == 254u || n == 398u { d = 0.25; }
                if n >= 600u && n < 700u {
                    d = select(0.0099, 0.0100, n % 4u == 2u);
                }
                // Identically bright wall and sky, separated only by depth.
                if n >= 800u {
                    return Pixel(vec4f(0.8, 0.8, 0.8, 1.), select(0.4, 1.0, n >= 940u));
                }
                return Pixel(vec4f(0.5, 0.5, 0.5, 1.), d);
            }
        "#
            .into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Contact stripes"),
        layout: None,
        vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(COLOUR_FORMAT.into())],
        }),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: Default::default(),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[test]
fn isolated_quarter_centres_keep_their_colour_on_both_blur_axes() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no GPU adapter, skipped");
        return;
    };
    let device = &ctx.device;
    let pipeline = stripes(device);
    let mut glamour = Glamour::new(device);
    let lens = Lens { far: 1000., pixels_per_unit: 500. };
    let mut peaks = Vec::new();
    for (size, sun) in [((64, 1080), None), ((1080, 64), None),
        ((1080, 64), Some(870u32)), ((1080, 64), Some(1010))] {
        let look = Look::GLAMOUR.with(sun.is_some(), false);
        let mut targets = Targets::new(RenderScale::for_output(size.0, size.1).unwrap());
        let scene = targets.get(device, TargetRef::SceneColour).unwrap();
        let depth = targets.get(device, TargetRef::SceneDepth).unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Contact stripes"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..1);
        }
        let uv = sun.map(|x| [(x as f32 + 0.5) / 1080., 34.5 / 64.]);
        assert_eq!(glamour.apply(device, &mut encoder, &scene, Some(&depth), &look, uv, Some(lens)), PASSES);
        ctx.queue.submit([encoder.finish()]);
        let pixels = gfx::readback::read_texture(&ctx, &scene.texture, wgpu::TextureAspect::All, 4, size);
        let red = |n: u32| {
            let (x, y) = if size.0 == 64 { (34, n) } else { (n, 34) };
            pixels[((y * size.0 + x) * 4) as usize]
        };
        if size.0 == 1080 {
            peaks.push([red(870), red(1010)]);
        }
        if sun.is_some() {
            continue;
        }
        // The distant stripes have a subpixel contact radius. Every
        // fragment stays mid-grey, including the isolated quarter centres.
        for n in 80..410 {
            let value = red(n);
            assert!((126..=129).contains(&value), "{size:?} pixel {n} changed to {value}");
        }
        // At depth 10 the six-pixel taps cross a shallow crease. The
        // perpendicular and diagonal pairs stay level, so one pair darkens.
        let crease = red(646);
        assert!((112..=122).contains(&crease), "{size:?} crease measured {crease}");
    }
    assert_eq!(peaks[1], peaks[0], "a bright wall cannot create solar glare");
    assert!(peaks[2][1] > peaks[0][1], "the open sky must still glare: {peaks:?}");
}
