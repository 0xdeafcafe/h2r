//! The Halo 3 surfaces' lights and live sun: the falloff fit, the scene
//! mapping, the list's bytes, the sun's fit and its closure, and the WGSL.

use frame_scene::{LightCandidate, LightConstants, LightVariants, LightVolume};

use super::*;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

/// A sphere is 1 at its centre and 0 at its radius, `(R^2 - d^2) / (R^2 +
/// d^2)` between, and nothing past it.
#[test]
fn a_sphere_falls_from_one_at_its_centre_to_none_at_its_radius() {
    let f = Falloff::sphere(2.0);
    assert!(close(f.attenuation(0.0, 0.3), 1.0));
    assert!(close(f.attenuation(4.0, 0.3), 0.0));
    assert!(close(f.attenuation(1.0, -1.0), 3.0 / 5.0));
    assert_eq!(f.attenuation(9.0, 1.0), 0.0);
}

/// A cone is 1 along its axis, falls linearly in the cosine to 0 at its
/// edge and stays 0 past it.
#[test]
fn a_cone_falls_to_none_at_its_edge() {
    let f = Falloff::cone(10.0, 0.8);
    assert!(close(f.attenuation(0.0, 1.0), 1.0));
    assert!(close(f.attenuation(0.0, 0.9), 0.5));
    assert!(close(f.attenuation(0.0, 0.8), 0.0));
    assert_eq!(f.attenuation(0.0, 0.2), 0.0);
}

fn sphere_light(colour: [f32; 3]) -> Light {
    Light { handle: 7, position: [0.0, 0.0, 1.0], forward: [0.0, 0.0, 1.0], colour, falloff: Falloff::sphere(2.0), first_person_spot: false }
}

/// The diffuse arm: colour times falloff times `n . l`, nothing on a face
/// turned away.
#[test]
fn a_light_lights_by_its_cosine_and_not_from_behind() {
    let l = sphere_light([1.0, 0.5, 0.25]);
    let up = l.diffuse([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    // d = 1, R = 2: (4 - 1) / (4 + 1).
    assert!(close(up[0], 0.6) && close(up[1], 0.3) && close(up[2], 0.15), "{up:?}");
    assert_eq!(l.diffuse([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]), [0.0; 3]);
    assert_eq!(l.diffuse([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]), [0.0; 3], "at the light itself");
}

fn constants(colour: [f32; 3], mode: u32) -> LightConstants {
    LightConstants {
        frame: [0; 36],
        flags: 0,
        colour_a: colour.map(f32::to_bits),
        colour_b: [0; 3],
        mode,
        definition_flags: 0,
        definition_8a: 0,
        definition_80: 0,
        falloff_0: 0,
        default_colour: [0; 3],
        gel: None,
        animated_gel: false,
    }
}

fn scene(volume: LightVolume, colour: [f32; 3], mode: u32) -> frame_scene::Light {
    let c = constants(colour, mode);
    frame_scene::Light {
        handle: 0x1234,
        candidate: Some(LightCandidate {
            position: [0.0, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            colour_a: [9.0; 3],
            colour_b: [0.0; 3],
            intensity: 1.0,
            bounds: ([0.0; 3], 4.0),
            owner: None,
            definition_kind: 0,
            volume: Some(volume),
            view_eligible: Some(true),
            priority: None,
            weight: 1.0,
            gel_bitmap: None,
            gel_shader: None,
            constants: Some(LightVariants { unshadowed: c, shadowed: c, projection: None }),
        }),
        ..Default::default()
    }
}

/// A sphere keeps its centre and radius; the colour is colour A as the
/// passes hold it, times 2 to its scale mode.
#[test]
fn a_sphere_light_takes_its_volume_and_its_passes_colour() {
    let l = of_scene(&scene(LightVolume::Sphere { origin: [1.0, 2.0, 3.0], radius: 4.0 }, [0.5, 0.25, 1.0], 1)).unwrap();
    assert_eq!(l.handle, 0x1234);
    assert_eq!(l.position, [1.0, 2.0, 3.0]);
    assert_eq!(l.colour, [1.0, 0.5, 2.0]);
    assert_eq!(l.falloff, Falloff::sphere(4.0));
    assert_eq!(l.forward, [1.0, 0.0, 0.0]);
    let quartered = of_scene(&scene(LightVolume::Sphere { origin: [0.0; 3], radius: 4.0 }, [0.5, 0.25, 1.0], 2)).unwrap();
    assert_eq!(quartered.colour, [2.0, 1.0, 4.0]);
}

fn spotlight() -> Light {
    let v = LightVolume::Projected { kind: FRUSTUM, origin: [0.0; 3], axis: [1.0, 0.0, 0.0], near: 0.0, far: 4.0, far_extent: [3.0, 1.0] };
    of_scene(&scene(v, [1.0; 3], 0)).unwrap()
}

#[test]
fn dynamic_flashlight_concentrates_the_core_and_keeps_a_soft_edge() {
    let v = LightVolume::Projected { kind: FRUSTUM, origin: [0.0; 3], axis: [1.0, 0.0, 0.0], near: 0.0, far: 4.0, far_extent: [3.0, 1.0] };
    let mut input = scene(v, [1.0; 3], 0);
    let uploaded = |light: Light, live| record(&bytes(&[light], [0.0; 3], None, live, None, None), 0);
    let u = &mut input.candidate.as_mut().unwrap().constants.as_mut().unwrap().unshadowed;
    u.definition_flags = u32::from(engine::light_passes::DEFINITION_BIT_5);
    assert!(!of_scene(&input).unwrap().first_person_spot, "no gel");
    input.candidate.as_mut().unwrap().constants.as_mut().unwrap().unshadowed.gel = Some(1);
    let l = of_scene(&input).unwrap();
    assert!(l.first_person_spot);
    let retail = uploaded(l, false);
    let live = uploaded(l, true);
    assert_eq!(retail, uploaded(spotlight(), true), "ordinary cones keep the original response");
    let mut expected = retail;
    expected.colour[3] = native_render::glow_lights::DEFAULT_FOCUS.powi(2);
    assert_eq!(live, expected);
    let beam = Falloff { cone_exponent: live.colour[3], ..l.falloff };
    assert!(close(beam.attenuation(1.0, 1.0), l.falloff.attenuation(1.0, 1.0)), "same central intensity");
    let shoulder = beam.attenuation(1.0, 0.9);
    assert!(shoulder > 0.0 && shoulder < l.falloff.attenuation(1.0, 0.9));
    assert!(close(beam.attenuation(1.0, 0.8), 0.0));
}

/// A frustum lights from its apex along its axis, out to its far corner,
/// inside the cone through its wider half extent.
#[test]
fn a_frustum_light_is_a_cone_from_its_apex() {
    let l = spotlight();
    assert_eq!(l.position, [0.0; 3]);
    assert!(close(l.forward[0], 1.0));
    // Slopes 3/4 and 1/4: the edge's cosine is 4/5.
    let edge = 0.8;
    assert!(close(l.falloff.attenuation(0.0, edge), 0.0) && close(l.falloff.attenuation(0.0, 1.0), 1.0));
    // Reach: the far corner, 4 * sqrt(1 + 9/16 + 1/16).
    let reach = 4.0 * (1.0f32 + 0.5625 + 0.0625).sqrt();
    assert!(close(l.falloff.attenuation(reach * reach, 1.0), 0.0));
    assert!(l.falloff.attenuation(reach * reach * 0.81, 1.0) > 0.0);
}

fn check_spotlight(front: f32, behind: f32, turned_away: f32) {
    // At one unit down the axis, R² = 4² + 3² + 1² = 26.
    assert!(close(front, 25.0 / 27.0), "inside the beam: {front}");
    assert_eq!(behind, 0.0, "behind the apex");
    assert_eq!(turned_away, 0.0, "inside the beam facing away");
}

#[test]
fn spotlight_points_forward_cpu() {
    let l = spotlight();
    let x = [1.0, 0.0, 0.0];
    let back = [-1.0, 0.0, 0.0];
    check_spotlight(l.diffuse(x, back)[0], l.diffuse(back, x)[0], l.diffuse(x, x)[0]);
}

fn spotlight_shader() -> String {
    [LIGHTS_CORE_WGSL, r#"
@group(0) @binding(0) var<storage, read_write> samples: vec4<f32>;
@compute @workgroup_size(1) fn main() {
    let x = vec3<f32>(1.0, 0.0, 0.0);
    samples = vec4<f32>(h3_lights_plain(x, -x).r, h3_lights_plain(-x, x).r, h3_lights_plain(x, x).r, 0.0);
}
"#].concat()
}

/// Exercise the packed scene light and the same WGSL used by the surface passes.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn spotlight_points_forward_gpu() {
    let list = bytes(&[spotlight()], [0.0; 3], None, false, None, None);
    if let Some([front, behind, away, _]) = light_samples(spotlight_shader(), &list) {
        check_spotlight(front, behind, away);
    }
}

// Exercise both layers of the real shadow combiner at the authored angle.
// The test supplies their visibility through the receiver coordinates.
fn controlled_sun_maps() -> String {
    let mut source = wgsl().replace("@group(0) @binding(5) var<uniform> xps_sun:", "var<private> xps_sun:");
    let start = source.find("fn xps_sun_map_lit(").unwrap();
    let end = source.find("fn xps_sun_shadow_at(").unwrap();
    source.replace_range(start..end, r#"
fn xps_sun_map_lit(k: i32, layer: i32, at: vec3f, n: vec3f, slope: f32, offset: f32, lift: f32) -> f32 {
    return select(at.x, at.y, k == 1);
}
"#);
    source
}

fn authored_sun_shader() -> String {
    let mut source = controlled_sun_maps();
    source.push_str(r#"
@group(0) @binding(0) var<storage, read_write> samples: vec4f;
fn sun_delta(original: f32, terrain: f32, moving: f32) -> f32 {
    let up = vec3f(0.0, 0.0, 1.0);
    let s = vec4f(0.0, 0.0, 0.0, original);
    let sun = h3_sun_sample(s, s, vec4f(original), vec4f(0.0), vec4f(1.0), vec3f(terrain, moving, 0.0), up, true);
    return h3_sun_irradiance(vec3f(2.0), sun, up, false).r - 2.0;
}
@compute @workgroup_size(1) fn main() {
    xps_sun.off.w = 1.0;
    xps_sun.light = vec4f(0.0, 0.0, 1.0, 0.35);
    xps_sun.split = vec4f(2.0, 3.0, 0.0, 0.0);
    samples = vec4f(sun_delta(1.0, 1.0, 1.0), sun_delta(1.0, 1.0, 0.0),
                    sun_delta(1.0, 0.0, 1.0), sun_delta(0.0, 1.0, 1.0));
}
"#);
    source
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn authored_angle_uses_both_live_shadow_maps_and_relits_original_shade_gpu() {
    let up = [0.0, 0.0, 1.0];
    let day = crate::day::Day { from: up, to_sun: up, tint: [1.0; 3] };
    let direct = std::f32::consts::PI * level_packs::lightmap_bundle::irradiance::HALO3_DOMINANT;
    let list = bytes(&[spotlight()], [0.0; 3], None, true, Some(day), Some([direct; 3]));
    let Some([open, caster, terrain, relit]) = light_samples(authored_sun_shader(), &list) else { return };
    assert!(close(open, 0.0), "open delta {open}");
    assert!(close(caster, -direct), "moving caster delta {caster}");
    assert!(close(terrain, -direct), "static caster delta {terrain}");
    assert!(close(relit, direct), "relit delta {relit}");
}

// A weak red source and two bright channels. The green reflection,
// Phong bands and Cook highlight must disappear in shade, then follow
// a live sun turned onto an originally dark receiver.
fn specular_sun_shader() -> String {
    let mut source = controlled_sun_maps();
    source.push_str(include_str!("cook_torrance.wgsl"));
    source.push_str(r#"
@group(0) @binding(0) var<storage, read_write> samples: vec4f;
@compute @workgroup_size(1) fn main() {
    let up = vec3f(0.0, 0.0, 1.0);
    let east = vec3f(1.0, 0.0, 0.0);
    let key = vec4f(0.0, 0.0, 0.0, 1.0);
    let z = vec4f(0.0);
    let c = H3Cook(vec4f(1.0, 0.5, 0.0, 1.0), vec4f(1.0, 1.0, 1.0, 0.0), vec4f(0.08));
    xps_sun.off.w = 1.0;
    xps_sun.light = vec4f(up, 0.35);
    xps_sun.split = vec4f(2.0, 3.0, 0.0, 0.0);
    let shade = h3_sun_sample(key, key, vec4f(1.0), z, vec4f(1.0), vec3f(0.0, 1.0, 0.0), up, true);
    let env = h3_sun_irradiance(vec3f(H3_RAY_IRRADIANCE), shade, up, false);
    let bands = h3_phong_bands(shade, up, 0.2820948 * 0.1, 0.4886025 * vec3f(0.1, 1.0, 1.0));
    let spec = h3_cook(c, vec3f(0.5), 1.0, up, up, up, key, key, vec4f(1.0), z, shade);
    xps_sun.light = vec4f(east, 0.35);
    let live = h3_sun_sample(z, z, z, z, vec4f(1.0), vec3f(1.0), east, true);
    let lit = h3_sun_irradiance(vec3f(0.0), live, east, false);
    let phong = h3_phong_bands(live, east, 0.0, vec3f(0.0));
    let cook = h3_cook(c, vec3f(0.5), 1.0, east, east, east, z, z, z, z, live);
    samples = vec4f(shade.removed.r, abs(env.g) + abs(bands.g) + abs(spec.g), lit.g, min(phong.g, cook.g));
}
"#);
    source
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::approx_constant)] // 0.318310 is the literal terrain_specular.wgsl uses, kept to match it
#[test]
fn terrain_lobes_use_the_blended_mask_and_replace_the_baked_sun() {
    use h3_tags::shader::{Family, Halo3Shader, Layer, TerrainEnv, TerrainSpecular};
    use level_packs::texture_pack::Curve;

    // Isolate area on red and direct on alpha. No environment bitmap.
    let shader = Halo3Shader {
        family: Family::Terrain,
        page: Some(0),
        layers: vec![Layer::default(); 4],
        env: Some(TerrainEnv { map: None, tint: [1.0; 3], layers: [[0.0, 5.0, 1.0, 1.0, 1.0]; 4] }),
        terrain_specular: [
            Some(TerrainSpecular { coefficient: 0.5, power: 1.0, area: 0.1, analytical: 0.0, albedo_blend: 0.0 }),
            None,
            None,
            Some(TerrainSpecular { coefficient: 0.2, power: 22.0, area: 0.0, analytical: 0.5, albedo_blend: 0.0 }),
        ],
        ..Default::default()
    };
    let pack = |lit| crate::world::batch_uniform(&shader, lit, [[Curve::Gamma2; 2]; 4], [false; 4]);
    let rows = pack(true);
    assert_eq!(rows[4], 1.0);
    assert_eq!(rows[crate::world::ENV + 3], 0.0, "no cube");
    assert_eq!(pack(false)[4], 0.0, "no highlight on a fallback texel");

    // The test dispatch reads the actual Batch offsets through its storage binding.
    let source = [include_str!("sun_response.wgsl"), include_str!("terrain_specular.wgsl"), r#"
struct Inputs {
    prefix: array<vec4f, 40>,
    glow_b: vec4f, glow_c: vec4f, glow_p: vec4f, glow_q: vec4f,
    middle: array<vec4f, 9>,
    env_k: array<vec4f, 4>, env_s: array<vec4f, 4>,
};
@group(0) @binding(4) var<storage, read> batch: Inputs;
@group(0) @binding(0) var<storage, read_write> samples: vec4f;
@compute @workgroup_size(1) fn main() {
    let up = vec3f(0.0, 0.0, 1.0);
    let z = vec4f(0.0);
    let key = vec4f(0.0, 0.0, 1.0, 1.0);
    let w = vec4f(0.0, 0.5, 0.0, 0.5);
    var sun = h3_no_sun();
    let green = h3_terrain_specular(vec4f(1.0,0.0,0.0,0.0), up, 1.0, up, up, up, vec4f(0.0,1.0,0.0,0.0), z, z, z, sun);
    let baked = h3_terrain_specular(w, up, 0.5, up, up, up, z, z, key, z, sun);
    sun.removed = up;
    sun.baked_direction = up;
    let shadow = h3_terrain_specular(w, up, 0.5, up, up, up, z, z, key, z, sun);
    sun.direction = up;
    sun.radiance = up;
    let relit = h3_terrain_specular(w, up, 0.5, up, up, up, z, z, key, z, sun);
    samples = vec4f(green.g, baked.b, shadow.b, relit.b);
}
"#].join("\n");
    let Some([area, baked, shadow, live]) = light_samples(source, bytemuck::cast_slice(&rows)) else { return };
    let power = (0.001 + 0.5 * 22.0) / 0.501;
    let direct = 0.5 * 0.5 * 0.5 * 0.2 * 0.5 * (power + 1.0) * 0.159155;
    assert!(close(area, 0.5 * 0.1 * 0.886227 * 0.318310));
    assert!(close(baked, direct) && close(shadow, 0.0) && close(live, direct));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn plasma_crossing_the_eye_fades_the_whole_sheet() {
    let source = [include_str!("plasma_visibility.wgsl"), r#"
@group(0) @binding(0) var<storage, read_write> samples: vec4f;
@group(0) @binding(4) var<storage, read> normal: vec4f;
@compute @workgroup_size(1) fn main() {
    samples = vec4f(
        h3_plasma_visibility(vec3f(0.0, 0.08, -0.0111), normal.xyz),
        h3_plasma_visibility(vec3f(0.0, 1.37, -0.0111), normal.xyz),
        h3_plasma_visibility(vec3f(0.0, 1.37, 0.07), normal.xyz),
        h3_plasma_visibility(vec3f(0.0, 0.08, -0.14), normal.xyz));
}
"#].join("\n");
    let normal = [0.0f32, 0.0, -0.9, 0.0];
    let Some([near, far, middle, clear]) = light_samples(source, bytemuck::cast_slice(&normal)) else { return };
    assert_eq!([near, far, clear], [0.0, 0.0, 1.0]);
    assert!(close(middle, 0.5));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn reflections_and_highlights_follow_the_same_live_sun_gpu() {
    let up = [0.0, 0.0, 1.0];
    let day = crate::day::Day { from: up, to_sun: up, tint: [1.0; 3] };
    let k = std::f32::consts::PI * level_packs::lightmap_bundle::irradiance::HALO3_DOMINANT;
    let list = bytes(&[spotlight()], [0.0; 3], None, true, Some(day), Some([0.1 * k, k, k]));
    let Some([red, shade, reflection, highlights]) = light_samples(specular_sun_shader(), &list) else { return };
    assert!(close(red, 0.1) && close(shade, 0.0), "removed {red}, shade {shade}");
    assert!(close(reflection, k) && highlights > 0.0, "reflection {reflection}, highlights {highlights}");
}

fn fogged_lamps_shader() -> String {
    let mut source = wgsl();
    source.push_str(r#"
@group(0) @binding(0) var<storage, read_write> samples: vec4f;
@compute @workgroup_size(1) fn main() {
    let x = vec3f(1.0, 0.0, 0.0);
    let lamp = h3_lights_plain(x, -x);
    let transmit = vec3f(1.0, 0.5, 0.0);
    let air = vec3f(0.0, 0.125, 0.25);
    let base = h3_surface_radiance(vec3f(0.25), lamp, 2.0, transmit, air, false);
    let glow = h3_surface_radiance(vec3f(0.25), lamp, 2.0, transmit, air, true);
    samples = vec4f(base, glow.b);
}
"#);
    source
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_atmosphere_attenuates_the_lamp_and_the_surface_together() {
    let list = bytes(&[spotlight()], [0.0; 3], None, false, None, None);
    let Some([clear, haze, opaque, glow]) = light_samples(fogged_lamps_shader(), &list) else { return };
    let lit = 0.25 + (25.0 / 27.0) / 2.0;
    assert!(close(clear, lit) && close(haze, 0.5 * lit + 0.125), "{clear} {haze}");
    assert!(close(opaque, 0.25), "fully obscured surface shows only air: {opaque}");
    assert!(close(glow, 0.0), "fully obscured addition contributes nothing: {glow}");
}

#[cfg(not(target_arch = "wasm32"))]
fn light_samples(source: String, list: &[u8]) -> Option<[f32; 4]> {
    use wgpu::util::DeviceExt;

    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping light dispatch");
        return None;
    };
    let device = &ctx.device;
    let label = Some("surface light samples");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let lights = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label,
        contents: list,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label,
        size: 16,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: output.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: lights.as_entire_binding() },
        ],
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label,
        size: 16,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, 16);
    ctx.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.expect("map light samples"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll light samples");
    let samples = bytemuck::pod_read_unaligned(&slice.get_mapped_range().unwrap());
    Some(samples)
}

/// A light that adds nothing, or reads no constants, or has no shape the
/// surfaces take, is refused by name; a host light takes its own colour.
#[test]
fn lights_without_colour_constants_or_shape_are_refused() {
    let sphere = LightVolume::Sphere { origin: [0.0; 3], radius: 1.0 };
    assert_eq!(of_scene(&scene(sphere.clone(), [0.0; 3], 0)), Err(Refusal::Dark));
    let mut none = scene(sphere.clone(), [1.0; 3], 0);
    none.candidate.as_mut().unwrap().constants = None;
    assert_eq!(of_scene(&none), Err(Refusal::NoConstants));
    let other = LightVolume::Projected { kind: 3, origin: [0.0; 3], axis: [1.0, 0.0, 0.0], near: 0.0, far: 4.0, far_extent: [1.0, 1.0] };
    assert_eq!(of_scene(&scene(other, [1.0; 3], 0)), Err(Refusal::Shape));
    let host = frame_scene::Light::host_light(0, [1.0, 0.0, 0.0], [0.2, 0.4, 0.6], 3.0);
    let l = of_scene(&host).unwrap();
    assert_eq!(l.colour, [0.2, 0.4, 0.6]);
    assert_eq!(l.falloff, Falloff::sphere(3.0));
}

fn head(b: &[u8]) -> [u32; 4] {
    bytemuck::pod_read_unaligned(&b[..16])
}

fn record(b: &[u8], i: usize) -> GpuLight {
    let at = HEAD_BYTES as usize + i * std::mem::size_of::<GpuLight>();
    bytemuck::pod_read_unaligned(&b[at..at + std::mem::size_of::<GpuLight>()])
}

#[test]
fn the_sun_follows_the_day_before_the_first_scene_light() {
    let up = [0.0, 0.0, 1.0];
    let day = crate::day::Day { from: up, to_sun: up, tint: [1.0; 3] };
    let list = bytes(&[sphere_light([1.0; 3])], [0.0; 3], None, true, Some(day), Some([3.0, 2.0, 0.5]));
    assert_eq!(HEAD_BYTES, 80);
    assert_eq!(bytemuck::pod_read_unaligned::<[f32; 4]>(&list[64..80]), [3.0, 2.0, 0.5, 1.0]);
    assert_eq!(record(&list, 0).position[2], 1.0);
}

/// The list puts the nearest lights first and holds at most
/// [`MAX_LIGHTS`]; a light's shadow record is named only when live.
#[test]
fn the_list_is_nearest_first_and_names_shadows_only_when_live() {
    let at = |handle: u32, x: f32| Light { handle, position: [x, 0.0, 0.0], ..sphere_light([1.0; 3]) };
    let lights = vec![at(1, 5.0), at(2, 1.0), at(3, 3.0)];
    let slots: HashMap<u32, u32> = [(3, 4)].into_iter().collect();
    let off = bytes(&lights, [0.0; 3], Some(&slots), false, None, None);
    assert_eq!(head(&off), [3, 0, 0, 0]);
    assert_eq!(off.len(), HEAD_BYTES as usize + 3 * std::mem::size_of::<GpuLight>());
    assert_eq!([0, 1, 2].map(|i| record(&off, i).position[0]), [1.0, 3.0, 5.0]);
    assert_eq!(record(&off, 1).shadow[0], 0.0);
    let live = bytes(&lights, [0.0; 3], Some(&slots), true, None, None);
    assert_eq!(head(&live), [3, 1, 0, 0]);
    assert_eq!(record(&live, 1).shadow[0], 5.0, "record 4, plus one");
    assert_eq!(record(&live, 0).shadow[0], 0.0, "light 2 has no record");
    let many: Vec<Light> = (0..MAX_LIGHTS as u32 + 5).map(|i| at(i, i as f32)).collect();
    let b = bytes(&many, [0.0; 3], None, false, None, None);
    assert_eq!(head(&b)[0] as usize, MAX_LIGHTS);
    assert!(b.len() as u64 <= H3_LIGHTS);
    // The record carries the constants dynamic_light reads.
    let r = record(&off, 0);
    let f = Falloff::sphere(2.0);
    assert_eq!(r.position[3], f.offset);
    assert_eq!(r.falloff, [f.scale, f.cone_scale, f.bias, f.cone_bias]);
    assert_eq!(r.colour[3], f.cone_exponent);
    assert_eq!(r.forward[3], f.cone_add);
}

/// A texel with linear SH from a light of luminance-direction `d` and the
/// dominant intensity `i` (grey).
fn texel(d: [f32; 3], i: f32) -> [[f32; 4]; 4] {
    // Halo 3's dominant direction is (-L11, -L1-1, L10) of the luminance.
    [[0.5, 0.5, 0.5, i], [-d[1], -d[1], -d[1], i], [d[2], d[2], d[2], i], [-d[0], -d[0], -d[0], 0.0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    v.map(|x| x / l)
}

/// The brightest dominant lights share the sun's direction: the fit finds
/// it among dimmer lights pointing elsewhere.
#[test]
fn the_fit_finds_the_sun_the_bright_dominant_lights_share() {
    let sun = unit([0.6, 0.3, 0.7]);
    let mut texels = Vec::new();
    for k in 0..200 {
        // Sun-lit texels, their direction a little off the sun's.
        let wobble = (k % 7) as f32 * 0.01 - 0.03;
        texels.push(texel(unit([sun[0] + wobble, sun[1] - wobble, sun[2]]), 8.0 + (k % 5) as f32));
    }
    for k in 0..1800 {
        // Shade: the sky and bounce, dim, every way.
        let a = k as f32 * 0.37;
        texels.push(texel(unit([a.cos(), a.sin(), 0.5]), 0.5));
    }
    texels.push([[0.0; 4]; 4]);
    let fit = fit_sun_texels(texels).unwrap();
    assert!(dot(fit, sun) > 0.999, "{fit:?}");
}

/// Bright lights that point many ways (lamps, no sun), or a direction below
/// the horizon, fit no sun; nor does a bundle with no lit texel.
#[test]
fn scattered_or_low_lights_fit_no_sun() {
    let lamps: Vec<_> = (0..400).map(|k| {
        let a = k as f32 * 0.9;
        texel(unit([a.cos(), a.sin(), 0.2]), 5.0)
    }).collect();
    assert_eq!(fit_sun_texels(lamps), None);
    let below: Vec<_> = (0..100).map(|_| texel(unit([0.3, 0.1, -0.9]), 5.0)).collect();
    assert_eq!(fit_sun_texels(below), None);
    assert_eq!(fit_sun_texels(vec![[[0.0; 4]; 4]]), None);
}

/// The level's sun is the one its bundle stores from the sky, normalised;
/// a bundle that stores none (or a zero direction) has no sun, whatever
/// its texels would fit.
#[test]
fn the_sun_is_the_one_the_bundle_stores_from_the_sky() {
    use level_packs::lightmap_bundle::{Basis, Manifest, SkySun};
    let mut manifest = Manifest::new("test", 0, 0, 0, content_hash::Sha256([0; 32]), "import", 1, Vec::new());
    manifest.basis = Basis::Halo3;
    let mut bundle = Bundle { manifest, pages: Vec::new(), sh_pages: Vec::new(), streams: Vec::new() };
    assert_eq!(sky_sun(&bundle), None);
    bundle.manifest.sky_sun = Some(SkySun { sky: 0, direction: [1.282, 0.598, 1.414], colour: [1.0; 3] });
    let sun = sky_sun(&bundle).unwrap();
    assert!(dot(sun, unit([0.641, 0.299, 0.707])) > 0.99999, "{sun:?}");
    assert!((dot(sun, sun) - 1.0).abs() < 1e-5);
    bundle.manifest.sky_sun = Some(SkySun { sky: 0, direction: [0.0; 3], colour: [1.0; 3] });
    assert_eq!(sky_sun(&bundle), None);
}

/// The share is 0 below the low cosine, 1 above the high, and smooth
/// between.
#[test]
fn the_sun_share_rises_over_its_cosines() {
    let s = [0.0, 0.0, 1.0];
    assert_eq!(sun_share(unit([1.0, 0.0, 1.0]), s), 0.0);
    assert_eq!(sun_share(s, s), 1.0);
    let mid = (SUN_SHARE[0] + SUN_SHARE[1]) / 2.0;
    assert!(close(sun_share([(1.0 - mid * mid).sqrt(), 0.0, mid], s), 0.5));
}

/// The page and probe extract the directional source in their own bases.
#[test]
fn only_the_suns_share_of_the_dominant_light_is_removed() {
    use level_packs::lightmap_bundle::irradiance::HALO3_DOMINANT;
    let sun = [0.0, 0.0, 1.0];
    let t = texel(sun, 2.0);
    let stored = stored_sun(&t, sun, sun, false);
    assert!(close(stored[0], std::f32::consts::PI * HALO3_DOMINANT * 2.0));
    assert!(close(stored_sun(&t, sun, sun, true)[0], 2.125));
    let lamp = texel(unit([1.0, 0.0, 0.2]), 2.0);
    assert_eq!(stored_sun(&lamp, sun, sun, false), [0.0; 3]);
}

#[test]
fn weak_sun_cannot_remove_a_brighter_aligned_light() {
    // Guardian sky light, with a brighter dominant at the same angle.
    let sun = unit([0.355, 0.727, 0.588]);
    let direct = [0.035956282, 0.028302869, 0.019162439];
    let k = std::f32::consts::PI * level_packs::lightmap_bundle::irradiance::HALO3_DOMINANT;
    let t = texel(sun, 0.294 / k);
    let page = bounded_stored_sun(&t, sun, sun, false, direct);
    let probe = bounded_stored_sun(&t, sun, sun, true, direct);
    for i in 0..3 {
        assert!(close(page[i], direct[i]), "{page:?}");
        assert!(close(probe[i], direct[i] / k * 1.0625), "{probe:?}");
    }
    assert_eq!(bounded_stored_sun(&t, sun, sun, false, [0.0; 3]), [0.0; 3]);
    let weak = texel(sun, 0.01);
    assert_eq!(bounded_stored_sun(&weak, sun, sun, false, direct), stored_sun(&weak, sun, sun, false));
}

#[test]
fn the_family_with_its_lights_is_valid_wgsl() {
    for source in [crate::world::source(h3_tags::shader::Family::Standard), crate::objects::source(), spotlight_shader(), authored_sun_shader(), specular_sun_shader(), fogged_lamps_shader()] {
        let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    }
}

fn box_at(min: [f32; 3], max: [f32; 3]) -> native_render::world::Aabb {
    native_render::world::Aabb { min, max }
}

fn lamp(handle: u32, at: [f32; 3], radius: f32) -> Light {
    Light { handle, position: at, forward: [0.0, 0.0, 1.0], colour: [1.0; 3], falloff: Falloff::sphere(radius), first_person_spot: false }
}

/// A sphere's attenuation ends at its radius; a falloff that never ends
/// has no reach.
#[test]
fn a_falloff_names_the_distance_it_ends_at() {
    assert!(close(Falloff::sphere(2.0).reach_squared().unwrap(), 4.0));
    assert!(close(Falloff::cone(10.0, 0.5).reach_squared().unwrap(), 100.0));
    let open = Falloff { bias: 0.0, ..Falloff::sphere(2.0) };
    assert_eq!(open.reach_squared(), None);
}

/// The water takes only the lights that reach a drawn surface.
#[test]
fn the_water_leaves_out_lights_that_do_not_reach_it() {
    let pool = box_at([0.0, 0.0, 0.0], [10.0, 10.0, 0.0]);
    let lights = [lamp(1, [5.0, 5.0, 1.0], 3.0), lamp(2, [5.0, 5.0, 20.0], 3.0), lamp(3, [14.0, 5.0, 0.0], 3.0), lamp(4, [14.0, 5.0, 0.0], 5.0)];
    let kept: Vec<u32> = for_water(&lights, &[pool]).iter().map(|l| l.handle).collect();
    // 2 is above the reach; 3 ends at 11, a box edge at 10 is 4 away; 4 reaches.
    assert_eq!(kept, vec![1, 4]);
    assert!(for_water(&lights, &[]).is_empty());
}

/// A light's reach is judged against the nearest of the boxes.
#[test]
fn the_water_judges_a_light_by_its_nearest_surface() {
    let a = box_at([0.0, 0.0, 0.0], [1.0, 1.0, 0.0]);
    let b = box_at([100.0, 0.0, 0.0], [101.0, 1.0, 0.0]);
    let l = lamp(1, [102.0, 0.0, 0.0], 3.0);
    assert_eq!(for_water(&[l], &[a, b]).len(), 1);
    assert!(for_water(&[l], &[a]).is_empty());
}

/// Past the cap the nearest lights stay, ties by handle; the order is the
/// same whatever order the lights come in.
#[test]
fn the_water_keeps_the_nearest_lights_up_to_the_cap() {
    let pool = box_at([0.0; 3], [1.0, 1.0, 0.0]);
    let mut lights: Vec<Light> = (0..40u32).map(|i| lamp(i, [1.0 + i as f32 * 0.1, 0.5, 0.0], 50.0)).collect();
    let kept: Vec<u32> = for_water(&lights, &[pool]).iter().map(|l| l.handle).collect();
    assert_eq!(kept.len(), WATER_MAX_LIGHTS);
    assert_eq!(kept, (0..WATER_MAX_LIGHTS as u32).collect::<Vec<_>>());
    lights.reverse();
    let again: Vec<u32> = for_water(&lights, &[pool]).iter().map(|l| l.handle).collect();
    assert_eq!(again, kept);
    assert!(WATER_MAX_LIGHTS < MAX_LIGHTS);
}

/// The water's list is a prefix of the family's bytes: the same records.
#[test]
fn the_waters_list_is_written_with_the_familys_records() {
    let pool = box_at([0.0; 3], [1.0, 1.0, 0.0]);
    let taken = for_water(&[lamp(1, [0.5, 0.5, 1.0], 3.0), lamp(2, [0.5, 0.5, 90.0], 3.0)], &[pool]);
    let bytes = bytes(&taken, [0.0; 3], None, false, None, None);
    assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1);
}
