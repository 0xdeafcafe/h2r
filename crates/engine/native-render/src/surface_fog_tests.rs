//! Compare the translated object's post-skinning projection with a surface
//! at the same world point. Exercise height falloff and a reflected Y axis.
use super::*;

#[test]
fn scene_lighting_scales_body_and_reflection_but_keeps_unlit_passes_and_camera_fog() {
    use crate::lighting::Lighting;
    use crate::look::Stage;
    use shaders::psh::TextureDim;

    let mut air = [[0.25; 4]; 7];
    air[6][1..].fill(0.0);
    assert!(scene_scale(Lighting::Retail, None).is_none());
    assert_eq!(scene_scale(Lighting::Retail, Some(air)), Some(air));
    assert_eq!(with_sky(Some(air), [1.0; 3]), Some(air), "authored daylight");
    let night = crate::cluster_light::NightShare {
        night: 1.0,
        moon: [0.0; 3],
        sky_hemi: [crate::sky_visibility::OPEN_SKY.map(|c| c * 0.125), [0.0; 3]],
        fog_tint: [0.0; 3],
    };
    let tint = sky_scale([1.0; 3], Some(night));
    assert_eq!(tint, [0.125; 3]);
    let scene = with_sky(None, tint).unwrap();
    let fogged = with_sky(Some(air), tint).unwrap();
    assert_eq!(fogged[6], [0.25, -0.875, -0.875, -0.875]);
    assert!(!for_projection(&scene, true));
    let mut pass = crate::object_program::tests::frame_pass(3);
    assert_eq!(for_material(scene, &pass, false), Some(scene));
    assert_eq!(for_material(fogged, &pass, false), Some(fogged));
    assert_eq!(for_material(fogged, &pass, true), Some(air), "live probe already fitted");
    assert!(for_material(scene, &pass, true).is_none());
    // A change colour or object function alone is not a light input.
    pass.implementation.vector_bindings.retain(|b| b.source == 40);
    pass.implementation.scalar_bindings.clear();
    assert!(for_material(scene, &pass, false).is_none());
    assert_eq!(for_material(fogged, &pass, false), Some(air));
    pass.program.pixel_options.sun_receive = false;
    pass.program.dims[0] = Some(TextureDim::Cube);
    pass.program.stages[0] = Stage::Empty;
    assert!(for_material(scene, &pass, false).is_none(), "engine normalisation cube");
    assert!(!uses_transfer(15, &pass));
    pass.program.stages[0] = Stage::Bitmap { bitmap: map::TagId(7), image: 0 };
    assert_eq!(for_material(fogged, &pass, false), Some(fogged), "environment reflection");
    assert!(uses_transfer(15, &pass), "reflective glass");
    assert!(!uses_transfer(1, &pass), "intermediate target");
    assert_eq!(for_blend(scene, Some(wgpu::BlendState::ALPHA_BLENDING)), Some(scene));
    assert!(for_blend(fogged, Some(wgpu::BlendState::ALPHA_BLENDING)).is_none());
    pass.scene_copy[1] = true;
    assert!(!uses_transfer(15, &pass), "refraction samples the lit scene");
}

#[test]
fn opaque_atmosphere_matches_the_same_world_points_at_near_and_far_depths() {
    let source = [
        WGSL,
        include_str!("object_surface.wgsl"),
        r#"
@group(0) @binding(0) var results: texture_storage_2d<rgba32float, write>;

// Eye at (10, -2, 3), facing +X. Clip XY is (2*dy, 3*dz).
fn object_view_row(i: i32) -> vec4f {
    switch i {
        case 0: { return vec4f(0, 2, 0, 4); }
        case 1: { return vec4f(0, 0, 3, -9); }
        case 3: { return vec4f(1, 0, 0, -10); }
        case 10: { return vec4f(640, -360, 0, 0); }
        default: { return vec4f(640, 360, 0, 0); }
    }
}

@compute @workgroup_size(1)
fn test_air(@builtin(global_invocation_id) id: vec3u) {
    var a: SurfaceAtmosphere;
    a.rows[0] = vec4f(0, 0, 1, 0);
    a.rows[1] = vec4f(0.8, 0.9, 1, 100);
    a.rows[2] = vec4f(0.01, 0.01, 0.01, 1);
    a.rows[3] = vec4f(0.04, 0.07, 0.1, 0);
    a.rows[4] = vec4f(0.4, 0.5, 0.6, 20);
    a.rows[5] = vec4f(0.1, 0.1, 0.1, 10);
    if (id.x == 2u) { a.rows[1].w = -1.0; }
    if (id.x == 3u) { a.rows[1].w = -2.0; a.rows[0] = vec4f(0.125, 0.25, 0.5, 0.0); }
    if (id.x == 4u) { a.rows[6] = vec4f(0.0, -0.875, -0.75, -0.5); }
    let d = select(24.0, 2.0, id.x == 0u);
    let eye = vec3f(10, -2, 3);
    let world = eye + vec3f(d, d/4.0, d/6.0);
    let actual = object_scatter(a, vec4f(960, 180, 0, d));
    var expected = surface_scatter(a, world, eye);
    if (id.x == 3u) { expected = SurfaceScatter(vec3f(0.125, 0.25, 0.5), vec3f(0.0)); }
    if (id.x == 4u) { expected.extinction *= vec3f(0.125, 0.25, 0.5); }
    let delta = abs(actual.extinction - expected.extinction) + abs(actual.inscatter - expected.inscatter);
    textureStore(results, vec2u(id.x, 0), vec4f(delta, actual.extinction.r));
}
"#,
    ].join("\n");
    shaders::validate(&source).unwrap();
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no GPU adapter for object atmosphere comparison");
        return;
    };
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("test_air"),
        compilation_options: Default::default(),
        cache: None,
    });
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 5,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(5, 1, 1);
    }
    ctx.queue.submit([encoder.finish()]);
    let bytes = gfx::readback::read_texture(&ctx, &texture, wgpu::TextureAspect::All, 16, (5, 1));
    let values: Vec<_> = bytes
        .chunks_exact(4)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
        .collect();
    for row in values.chunks_exact(4) {
        assert!(
            row[..3].iter().all(|&x| x < 0.0001),
            "scattering difference {row:?}"
        );
    }
    assert!(
        values[3] > 0.85 && values[3] < 1.0 && values[7] < 0.65 && values[7] > 0.0,
        "{values:?}"
    );
    assert_eq!(values[11], 1.0);
    assert_eq!(values[15], 0.125);
    assert!(first_person(crate::lighting::Lighting::Retail).is_none());
    assert!(!for_projection(&OFF, true));
    let mut viewmodel = OFF;
    viewmodel[1][3] = -2.0;
    assert!(for_projection(&viewmodel, true));
}

#[test]
fn scene_additions_keep_extinction_without_adding_air_again() {
    use wgpu::{BlendComponent, BlendFactor, BlendOperation, BlendState};
    let mut air = [[0.2; 4]; 7];
    air[1] = [0.8, 0.6, 0.4, 240.0];
    assert_eq!(for_blend(air, None), Some(air));
    assert_eq!(for_blend(air, Some(BlendState::REPLACE)), Some(air));
    let mut only_extinction = air;
    only_extinction[1] = [0.0, 0.0, 0.0, 240.0];
    for src_factor in [BlendFactor::One, BlendFactor::SrcAlpha] {
        let color = BlendComponent { src_factor, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
        let blend = BlendState { color, alpha: BlendComponent::REPLACE };
        assert_eq!(for_blend(air, Some(blend)), Some(only_extinction));
    }
    assert_eq!(for_blend(air, Some(BlendState::ALPHA_BLENDING)), None);
    let multiply = BlendState {
        color: BlendComponent { src_factor: BlendFactor::Dst, ..BlendComponent::REPLACE },
        alpha: BlendComponent::REPLACE,
    };
    assert_eq!(for_blend(air, Some(multiply)), None);
    for layer in [2, 5, 7, 8, 20] {
        assert!(object_layer(layer));
    }
    for layer in [1, 3, 15, 17, 18, 19, 21] {
        assert!(!object_layer(layer));
    }
}
