//! Halo 3's water on the game-neutral water module
//! (docs/engine/native-render/water.md, "Halo 3"): a BSP's water pack
//! drawn by [`native_render::water::gpu::Water`], lit by the BSP's Halo 3 lightmap
//! bundle as the level families are.
//!
//! The light ([`light`]): retail's water reads its lightmap's first two
//! layers (`(a + b) * 2 - 2`, times `c210` and the layers' alphas); the
//! bundle holds Halo 3's SH instead, so the water takes the SH page's
//! irradiance for its bent normal over pi (**S**), as `standard.wgsl`
//! lights a diffuse surface. A surface with no page reads the bundle's
//! mean light, as a level material does.

use level_packs::lightmap_bundle::{Bundle, ShLevel, f16_pack};
use gfx::external::ExternalAttachments;
use native_render::gpu::GpuWorld;
use native_render::program::{ProgramSet, ViewInputs};

use super::world::{mean_texel, sh_texture};
use native_render::water::gpu::{LIGHT_BINDING, LightResource, Water};
use native_render::water::Light;

/// `water_light` over the SH page (group 1, [`LIGHT_BINDING`] the four
/// layers, the next their sampler) through the lightmap evaluator.
fn light_wgsl() -> String {
    format!(
        "{}\n@group(1) @binding({LIGHT_BINDING}) var water_sh: texture_2d_array<f32>;\n@group(1) @binding({}) var water_sh_sampler: sampler;\n{}",
        shaders::psh::LIGHTMAP_WGSL,
        LIGHT_BINDING + 1,
        r#"
fn water_light(lightmap: vec2<f32>, n: vec3<f32>) -> vec3<f32> {
    let e = xps_lightmap_halo3(
        textureSample(water_sh, water_sh_sampler, lightmap, 0),
        textureSample(water_sh, water_sh_sampler, lightmap, 1),
        textureSample(water_sh, water_sh_sampler, lightmap, 2),
        textureSample(water_sh, water_sh_sampler, lightmap, 3),
        n,
    );
    return e / 3.14159265;
}
"#
    )
}

/// The light Halo 3's water reads: the SH page and its sampler.
pub fn light() -> Light {
    Light {
        wgsl: light_wgsl(),
        entries: vec![
            wgpu::BindGroupLayoutEntry {
                binding: LIGHT_BINDING,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: LIGHT_BINDING + 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    }
}

/// `pack` bound, its maps from `textures`, each surface lit by its page
/// of `bundle` (the mean light for a surface with none, or no bundle).
/// `None` for a pack with no surfaces.
pub fn new(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &level_packs::water_pack::Pack,
    textures: Option<&level_packs::texture_pack::Pack>,
    bundle: Option<&Bundle>,
) -> Option<Water> {
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("water light"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let mut pages: std::collections::HashMap<i32, wgpu::TextureView> = std::collections::HashMap::new();
    let mut light_for = |page: i32| -> Vec<LightResource> {
        let view = pages
            .entry(page)
            .or_insert_with(|| {
                let found = bundle.and_then(|b| b.sh_pages.iter().find(|q| i64::from(q.index) == i64::from(page))).and_then(|p| p.mips.first().map(|l| (p.width, p.height, l)));
                match found {
                    Some((w, h, l)) => sh_texture(device, queue, w, h, [&l.sh[0], &l.sh[1], &l.sh[2], &l.sh[3]], "water sh page"),
                    None => {
                        if page >= 0 {
                            logging::warn_once!(target: "native_render", "halo 3 water: lightmap page {page} is not in the bundle; drawn in its mean light");
                        }
                        let levels: Vec<&ShLevel> = bundle.iter().flat_map(|b| b.sh_pages.iter().filter_map(|p| p.mips.first())).collect();
                        let m = mean_texel(&levels).map(|k| [k.map(f16_pack)]);
                        sh_texture(device, queue, 1, 1, [&m[0], &m[1], &m[2], &m[3]], "water mean light")
                    }
                }
            })
            .clone();
        vec![LightResource::Texture(view), LightResource::Sampler(sampler.clone())]
    };
    let water = Water::new(device, queue, pack, textures, &light(), &mut light_for)?;
    logging::info!(target: "native_render", "halo 3 water: {} surfaces, {} triangles tessellated, {} mirror planes", pack.surfaces.len(), water.triangles(), water.planes().len());
    Some(water)
}

/// Binds the BSP's Halo 3 water into `set` ([`new`]): `pack`, its maps
/// from `textures`, lit by `bundle`. A pack with no surfaces leaves the
/// level without water.
pub fn install(
    set: &mut ProgramSet,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &level_packs::water_pack::Pack,
    textures: Option<&level_packs::texture_pack::Pack>,
    bundle: Option<&Bundle>,
) {
    set.install_level_water(new(device, queue, pack, textures, bundle));
}

/// The commands that draw the level's Halo 3 water for `view` on `t`
/// (docs/engine/native-render/water.md, "Drawing"): its looks at `time`
/// seconds, under the Reflections row's `mode`, the surfaces whose bounds
/// `visible` passes. `None` when the level has no water or the view sees
/// none of it.
pub fn draw(
    gpu: &GpuWorld,
    t: &ExternalAttachments,
    view: &ViewInputs,
    time: f32,
    mode: native_render::water::Mode,
    visible: &dyn Fn(&native_render::world::Aabb) -> bool,
) -> Option<(usize, Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>)> {
    let water = gpu.level_water()?;
    let exposure = crate::world::current_camera().map_or(crate::world::EXPOSURE, |c| c.exposure);
    let eye = crate::world::eye_of(view);
    let blocks = water
        .looks()
        .map(|(l, curves)| native_render::water::look_block(l, time, exposure, mode, [eye[0], eye[1], eye[2]], curves))
        .collect();
    let frame = bytemuck::cast_slice(&native_render::family::frame_bytes(view)).to_vec();
    water.encode(t, frame, blocks, visible)
}

#[cfg(test)]
mod tests {
    use native_render::water::reference::from_screen;

    /// Halo 3's water module (the SH light, the reflections, the body)
    /// parses and validates as one.
    #[test]
    fn the_water_source_validates() {
        let module = wgpu::naga::front::wgsl::parse_str(&native_render::water::source(&super::light())).unwrap();
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap();
    }

    /// The screen's tone curve inverts back to the exposed value.
    #[test]
    fn from_screen_inverts_the_tone_curve() {
        for x in [0.0f32, 0.01, 0.2, 0.5, 0.8, 0.99, 1.0] {
            let s = crate::reference::to_screen(x);
            assert!((from_screen(s) - x).abs() < 2e-3, "{x}: {}", from_screen(s));
        }
    }
}
