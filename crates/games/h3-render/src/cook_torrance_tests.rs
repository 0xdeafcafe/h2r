use crate::{
    objects,
    reference::{WHITE_CHANGE_COLOURS, cook_torrance},
    world,
};
use h3_tags::shader::{CookTorrance, Halo3Shader, LAYERS};
use level_packs::texture_pack::Curve;

const COOK: CookTorrance = CookTorrance {
    coefficient: 0.25,
    roughness: 0.2,
    area: 0.4,
    analytical: 1.0,
    tint: [0.537255, 0.541176, 0.494118],
    albedo_blend: 0.75,
    fresnel: [0.462745, 0.537255, 0.733333],
    environment: 0.25,
    dynamic: None,
};
const UP: [f32; 3] = [0.0, 0.0, 1.0];
const ALBEDO: [f32; 3] = [0.25, 0.17, 0.12];
const MASK: f32 = 0.65;
const DYNAMIC: CookTorrance = CookTorrance {
    dynamic: Some([0.31, 0.35, 0.45, 2.0]),
    ..COOK
};
const CUBES: [[f32; 4]; 2] = [[0.5, 0.2, 0.1, 0.125], [0.25, 0.1, 0.25, 0.75]];

#[test]
fn cook_torrance_reflection_probes_decode_hdr_before_blending() {
    use crate::reference::cook_environment;
    let shade = |cook, mask, w| cook_environment(cook, ALBEDO, mask, 0.8, CUBES, w);
    assert_eq!(shade(COOK, MASK, 1.0), [0.0; 3]);
    assert_eq!(shade(DYNAMIC, 0.0, 0.5), [0.0; 3]);
    let a = shade(DYNAMIC, MASK, 1.0);
    let b = shade(DYNAMIC, MASK, 0.0);
    let mixed = shade(DYNAMIC, MASK, 0.25);
    for i in 0..3 {
        assert!((mixed[i] - (0.25 * a[i] + 0.75 * b[i])).abs() < 1e-6);
    }
    assert!((b[0] / a[0] - 3.0).abs() < 1e-5);
    // A black specular tint exercises the shader's 0.001 floor. A
    // linear sample of 0.5 with alpha 0.125 represents radiance 16.
    let dark = CookTorrance {
        tint: [0.0; 3],
        ..DYNAMIC
    };
    let expected = 16.0 * 0.31 * 0.001 * 0.25 * 0.25 * MASK;
    assert!((shade(dark, MASK, 1.0)[0] - expected).abs() < 1e-8);
}

// Guardian and Sierra 117 floor probes and a synthetic overhead highlight.
const PROBES: [[[f32; 4]; 4]; 3] = [
    [
        [0.48201, 0.51336, 0.39435, 0.4324],
        [-0.1693, -0.16415, -0.11054, 0.47974],
        [0.10938, 0.16223, 0.14331, 0.34868],
        [-0.15246, -0.1667, -0.12401, 0.0],
    ],
    [
        [0.07794, 0.10634, 0.09918, 0.15519],
        [0.04297, 0.05175, 0.02744, 0.20318],
        [0.04737, 0.07274, 0.07461, 0.15613],
        [0.03443, 0.04521, 0.04063, 0.0],
    ],
    [
        [0.8, 0.8, 0.8, 0.1],
        [0.0, 0.0, 0.0, 0.2],
        [0.25, 0.2, 0.3, 0.3],
        [0.0; 4],
    ],
];

fn packed(cook: Option<CookTorrance>) -> [f32; world::BATCH_FLOATS] {
    let shader = Halo3Shader {
        cook,
        ..Default::default()
    };
    objects::object_uniform(
        &shader,
        [[Curve::Gamma2; 2]; LAYERS],
        [false; LAYERS],
        &WHITE_CHANGE_COLOURS,
    )
}

#[test]
fn cook_torrance_only_adds_object_uniform_rows() {
    let none = packed(None);
    let object = packed(Some(COOK));
    assert_eq!(none[..world::COOK], object[..world::COOK]);
    assert_eq!(none[world::COOK..], [0.0; 12]);
    assert_eq!(&object[world::COOK..], COOK.rows().as_flattened());
    let shader = Halo3Shader {
        cook: Some(COOK),
        ..Default::default()
    };
    let world = world::batch_uniform(&shader, true, [[Curve::Gamma2; 2]; LAYERS], [false; LAYERS]);
    assert_eq!(world[world::COOK..], [0.0; 12]);
}

#[test]
fn cook_torrance_respects_mask_and_separates_dominant_from_area() {
    for sh in PROBES {
        assert_eq!(cook_torrance(COOK, ALBEDO, 0.0, UP, UP, UP, sh), [0.0; 3]);
        assert_eq!(
            cook_torrance(COOK, ALBEDO, MASK, UP, UP, [0.0, 0.0, -1.0], sh),
            [0.0; 3]
        );
        let full = cook_torrance(COOK, ALBEDO, 1.0, UP, UP, UP, sh);
        assert!(full.iter().all(|v| v.is_finite() && *v > 0.0));
        assert_eq!(
            cook_torrance(COOK, ALBEDO, 0.5, UP, UP, UP, sh),
            full.map(|x| x * 0.5)
        );
    }
    // A single projected directional light leaves no residual area light.
    let sh = [
        [0.282095, 0.282095, 0.282095, 1.0],
        [0.0, 0.0, 0.0, 1.0],
        [0.488603, 0.488603, 0.488603, 1.0],
        [0.0; 4],
    ];
    let area_only = CookTorrance {
        analytical: 0.0,
        ..COOK
    };
    assert_eq!(
        cook_torrance(area_only, ALBEDO, MASK, UP, UP, UP, sh),
        [0.0; 3]
    );
    // With a fully opposed unperturbed normal the retail highlight cap is zero.
    assert_eq!(
        cook_torrance(COOK, ALBEDO, MASK, UP, [0.0, 0.0, -1.0], UP, sh),
        [0.0; 3]
    );
    // At normal incidence F approaches F0 and the Beckmann density
    // approaches 1/(pi*m²), with the geometric-normal cap at two.
    let spec = cook_torrance(COOK, ALBEDO, MASK, UP, UP, UP, sh);
    for i in 0..3 {
        let f0 = COOK.fresnel[i] * 0.25 + ALBEDO[i] * 0.75;
        let brdf = f0 / ((std::f32::consts::PI + 1e-5) * (COOK.roughness.powi(2) + 1e-5));
        let expected = COOK.coefficient * MASK * COOK.tint[i] * brdf.min(2.0);
        assert!((spec[i] - expected).abs() < 1e-6, "{spec:?}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn cook_torrance_gpu_matches_reference_for_object_probes() {
    use wgpu::util::DeviceExt;

    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter, skipping Cook–Torrance dispatch");
        return;
    };
    let shader = concat!(
        include_str!("sun_response.wgsl"),
        include_str!("cook_torrance.wgsl"),
        r#"
@group(0) @binding(0) var<storage, read_write> samples: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> rows: array<vec4<f32>>;
@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = H3Cook(rows[0], rows[1], rows[2]);
    let up = vec3<f32>(0.0, 0.0, 1.0);
    let i = 3u + 4u * id.x;
    let value = h3_cook(c, vec3<f32>(0.25, 0.17, 0.12), 0.65, up, up, up, rows[i], rows[i+1u], rows[i+2u], rows[i+3u], h3_no_sun());
    var sky = h3_no_sun();
    if (id.x != 0u) { sky.ambient = vec3f(0.04, 0.08, 0.16); }
    let env = h3_cook_environment(c, vec3<f32>(0.25, 0.17, 0.12), 0.65, 0.8,
        vec3<f32>(0.31, 0.35, 0.45), vec4<f32>(0.5, 0.2, 0.1, 0.125),
        vec4<f32>(0.25, 0.1, 0.25, 0.75), f32(id.x) * 0.5, sky);
    samples[id.x] = vec4<f32>(value, env[id.x]);
}
"#
    );
    let mut rows = packed(Some(COOK))[world::COOK..].to_vec();
    rows.extend(PROBES.into_iter().flatten().flatten());
    let device = &ctx.device;
    let label = Some("Cook–Torrance probe lighting");
    let size = (PROBES.len() * 16) as u64;

    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let inputs = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label,
        contents: bytemuck::cast_slice(&rows),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label,
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: inputs.as_entire_binding(),
            },
        ],
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label,
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(PROBES.len() as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    ctx.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| {
        result.expect("map probe samples")
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll probe samples");
    let samples: [[f32; 4]; PROBES.len()] =
        bytemuck::pod_read_unaligned(&slice.get_mapped_range().unwrap());
    for (k, (sh, gpu)) in PROBES.into_iter().zip(samples).enumerate() {
        let env =
            crate::reference::cook_environment(DYNAMIC, ALBEDO, MASK, 0.8, CUBES, k as f32 * 0.5);
        let expected = env[k] * [1.0, 0.08, 0.16][k];
        assert!((gpu[3] - expected).abs() < 1e-5, "HDR cube pair {gpu:?} vs {expected}");
        let cpu = cook_torrance(COOK, ALBEDO, MASK, UP, UP, UP, sh);
        for i in 0..3 {
            assert!(
                (gpu[i] - cpu[i]).abs() < 1e-5,
                "probe {sh:?}: {gpu:?} vs {cpu:?}"
            );
        }
    }
}
