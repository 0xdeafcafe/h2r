//! The live sun on blended particles (docs/engine/native-render/objects/native-particles.md,
//! "Sun and smoke shadows"): under Lighting Dynamic, where the sun's
//! cascades are drawn, a blended particle (`particle_alpha_blend`,
//! `particle_alpha_multiply_add`, `particle_alpha_blend_tint`) takes the
//! sun with its shadow, and the same particles cast a soft shadow of their
//! own into the sun's light on the ground.
//!
//! | Piece | Where |
//! |---|---|
//! | The dials `particle.sun` and `particle.shadow` | [`set_sun`], [`set_shadow`] |
//! | Which draws are lit | [`lit_blend`], [`share_for`] |
//! | The draw's uniform: the opacity map's place and the dials | [`Light`] |
//! | The opacity map, its splat and the ground's shade | [`Smoke`] (`particle_draw.wgsl`'s `vs_smoke`, `fs_smoke`, `fs_smoke_shade`) |
//!
//! Retail and Evolved draw the particle programs as they were: their
//! pipelines are not the lit ones ([`share_for`] is 0), so nothing here
//! reaches their pixels.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::particle_compute::Blend;

/// The opacity map's edge in texels.
pub const EDGE: u32 = 1024;
/// Half the opacity map's width, world units, about the eye: smoke this
/// far across the sun's view of the eye casts a shadow.
pub const HALF_WIDTH: f32 = 48.0;
/// Half the opacity map's depth along the sun, world units.
pub const HALF_DEPTH: f32 = 200.0;
/// The opacity map's texel format: the transmittance (multiplied in) and
/// the nearest smoke's depth (the least kept) each take one.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

/// `particle.sun`'s default: the share of a blended particle's light that
/// is the sun's.
pub const SUN_DEFAULT: f32 = 0.6;
/// `particle.shadow`'s default: the gain on a particle's opacity in the
/// shadow it casts.
pub const SHADOW_DEFAULT: f32 = 1.0;
/// The most `particle.shadow` takes.
pub const SHADOW_MAX: f32 = 4.0;

static SUN: AtomicU32 = AtomicU32::new(SUN_DEFAULT.to_bits());
static SHADOW: AtomicU32 = AtomicU32::new(SHADOW_DEFAULT.to_bits());

fn store(at: &AtomicU32, v: f32, hi: f32) {
    if v.is_finite() {
        at.store(v.clamp(0.0, hi).to_bits(), Ordering::Relaxed);
    }
}

/// `particle.sun`: the sun's share of a blended particle's light under
/// Dynamic, held in 0 to 1; 0 draws the retail program. A value that is
/// not a number is refused.
pub fn set_sun(v: f32) {
    store(&SUN, v, 1.0);
}

/// `particle.shadow`: the gain on a particle's opacity in the shadow it
/// casts, held in 0 to [`SHADOW_MAX`]; 0 casts none.
pub fn set_shadow(v: f32) {
    store(&SHADOW, v, SHADOW_MAX);
}

/// `particle.sun` now.
pub fn sun() -> f32 {
    f32::from_bits(SUN.load(Ordering::Relaxed))
}

/// `particle.shadow` now.
pub fn shadow() -> f32 {
    f32::from_bits(SHADOW.load(Ordering::Relaxed))
}

/// Whether a system of `blend` is a blended particle the sun lights and
/// that casts smoke's shadow: the alpha-blended templates. Additive ones
/// are light, the distortion bends the frame, glass and the alpha test
/// are not smoke.
pub fn lit_blend(blend: Blend) -> bool {
    matches!(blend, Blend::Alpha | Blend::MultiplyAdd | Blend::AlphaTint)
}

/// The sun's share for a target drawn under `lighting` with `sun` the dial:
/// the dial under Dynamic, 0 (retail's program) under every other row.
pub fn share_for(lighting: gfx::external::Lighting, sun: f32) -> f32 {
    match lighting {
        gfx::external::Lighting::Dynamic if sun.is_finite() => sun.clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// The draw's uniform (`particle_draw.wgsl`'s `ParticleLight`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Light {
    /// `xyz`: the opacity map's centre (the eye); `w`: [`HALF_WIDTH`].
    pub centre: [f32; 4],
    /// `x`: the sun's share; `y`: [`HALF_DEPTH`]; `z`: the opacity gain;
    /// `w`: 1 when the opacity map was drawn this frame.
    pub params: [f32; 4],
    /// The view's rectangle in the target's texels: x, y, width, height.
    pub rect: [f32; 4],
}

impl Light {
    /// The uniform for a view whose eye is at `eye`, drawn in `rect`, with
    /// the sun's `share` and the opacity `gain`; `map` when the opacity map
    /// is drawn.
    pub fn new(eye: [f32; 3], rect: [f32; 4], share: f32, gain: f32, map: bool) -> Self {
        Self {
            centre: [eye[0], eye[1], eye[2], HALF_WIDTH],
            params: [share, HALF_DEPTH, gain, if map { 1.0 } else { 0.0 }],
            rect,
        }
    }

    /// The uniform's bytes.
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }
}

/// The light a blended particle draws with, the CPU reference of
/// `particle_draw.wgsl`'s `particle_lit`: `(1 - s) + s * lit * strength`,
/// `s` the share, `lit` the cascades' lit fraction times the smoke's
/// transmittance at the particle, `strength` the live sun's scale with the
/// Glamour boost. A share of 0 is retail's colour exactly.
pub fn particle_factor(share: f32, lit: f32, strength: f32) -> f32 {
    let s = share.clamp(0.0, 1.0);
    if s <= 0.0 {
        return 1.0;
    }
    (1.0 - s) + s * lit.clamp(0.0, 1.0) * strength.max(0.0)
}

/// What the ground under smoke is multiplied by, the CPU reference of
/// `fs_smoke_shade`: `1 - s * min(lit * strength, 1) * (1 - T)`, `T` the
/// smoke's transmittance towards the sun. Where the ground is in the
/// cascades' shadow already, or no smoke is between it and the sun, 1.
pub fn ground_factor(share: f32, lit: f32, strength: f32, through: f32) -> f32 {
    let s = share.clamp(0.0, 1.0);
    let sun = (lit.clamp(0.0, 1.0) * strength.max(0.0)).min(1.0);
    1.0 - s * sun * (1.0 - through.clamp(0.0, 1.0))
}

/// The bindings of [`crate::particle_compute::ParticleDraw`]'s lit draw
/// and of the smoke's passes, after the draw's own (0 to 10).
pub mod bindings {
    /// The sun block (`shaders::psh` `XpsSun`).
    pub const SUN: u32 = 11;
    /// The cascades, a depth array.
    pub const CASCADES: u32 = 12;
    /// Their comparison sampler.
    pub const COMPARE: u32 = 13;
    /// [`super::Light`].
    pub const LIGHT: u32 = 14;
    /// The opacity map's transmittance.
    pub const THROUGH: u32 = 15;
    /// The opacity map's nearest smoke depth.
    pub const NEAR: u32 = 16;
    /// The scene's depth (the ground's shade only).
    pub const SCENE_DEPTH: u32 = 17;
}

/// The draw module's sun lookup: `shaders::psh::SUN_WGSL` with its three
/// resources moved to group 0 at [`bindings::SUN`], [`bindings::CASCADES`]
/// and [`bindings::COMPARE`].
pub fn sun_wgsl() -> String {
    shaders::psh::SUN_WGSL
        .replace("@group(1) @binding(9)", "@group(0) @binding(11)")
        .replace("@group(1) @binding(10)", "@group(0) @binding(12)")
        .replace("@group(1) @binding(11)", "@group(0) @binding(13)")
}

/// The lit fragment entry for retail's `entry` (`particle_draw.wgsl`): the
/// same program with the sun and the smoke's shadow on its colour.
pub fn lit_fragment(entry: &'static str) -> &'static str {
    match entry {
        "fs_tested" => "fs_lit_tested",
        "fs_w_tested" => "fs_w_lit_tested",
        "fs_colour_alpha_tested" => "fs_lit_colour_alpha_tested",
        "fs_w_colour_alpha_tested" => "fs_w_lit_colour_alpha_tested",
        "fs_tint_tested" => "fs_lit_tint_tested",
        "fs_w_tint_tested" => "fs_w_lit_tint_tested",
        other => other,
    }
}

/// The lit draw's resources ([`bindings`] 11 to 16), as a pooled system's
/// binding holds them across frames.
#[derive(Clone)]
pub struct LitResources {
    pub sun: crate::sun_world::SunShared,
    pub light: wgpu::Buffer,
    pub through: wgpu::TextureView,
    pub near: wgpu::TextureView,
}

impl LitResources {
    /// The group entries at [`bindings::SUN`] to [`bindings::NEAR`].
    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 6] {
        use wgpu::BindingResource as R;
        [
            wgpu::BindGroupEntry { binding: bindings::SUN, resource: self.sun.block.as_entire_binding() },
            wgpu::BindGroupEntry { binding: bindings::CASCADES, resource: R::TextureView(&self.sun.map) },
            wgpu::BindGroupEntry { binding: bindings::COMPARE, resource: R::Sampler(&self.sun.compare) },
            wgpu::BindGroupEntry { binding: bindings::LIGHT, resource: self.light.as_entire_binding() },
            wgpu::BindGroupEntry { binding: bindings::THROUGH, resource: R::TextureView(&self.through) },
            wgpu::BindGroupEntry { binding: bindings::NEAR, resource: R::TextureView(&self.near) },
        ]
    }
}

/// One device's smoke: the opacity map, the uniform, the splat and the
/// ground's shade (one pipeline a colour format).
#[derive(Clone)]
pub struct Smoke {
    pub resources: LitResources,
    splat: wgpu::RenderPipeline,
    shades: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    module: wgpu::ShaderModule,
    /// The shade's and the splats' groups, kept across frames
    /// (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    kept: std::sync::Arc<std::sync::Mutex<KeptGroups>>,
}

/// Views an unused kept group stays ([`Smoke::kept_shade`] counts them).
const KEEP_VIEWS: u64 = 8;

/// The smoke's groups by what they bind.
#[derive(Default)]
struct KeptGroups {
    /// Views drawn so far: one per [`Smoke::kept_shade`].
    views: u64,
    /// By target format and scene depth: the view block (written in draw
    /// order) and the shade's group over it.
    shade: Vec<(wgpu::TextureFormat, wgpu::Texture, wgpu::Buffer, wgpu::BindGroup, u64)>,
    /// By a system's particles, its sprite texture and the sampler.
    splat: Vec<((wgpu::Buffer, wgpu::TextureView, wgpu::Sampler), wgpu::BindGroup, u64)>,
}

fn map_texture(device: &wgpu::Device, label: &str) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

impl Smoke {
    /// The smoke for `device`, over `sun` (the cascades' resources).
    pub fn new(device: &wgpu::Device, sun: crate::sun_world::SunShared) -> Self {
        let module = crate::particle_compute::draw_module(device, "particle smoke");
        let light = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particle light"),
            size: size_of::<Light>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The transmittance multiplies in; the nearest depth keeps the least.
        let multiply = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::Src,
            operation: wgpu::BlendOperation::Add,
        };
        let least = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Min,
        };
        let splat = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("particle smoke"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_smoke"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_smoke"),
                compilation_options: Default::default(),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: Some(wgpu::BlendState { color: multiply, alpha: multiply }),
                        write_mask: wgpu::ColorWrites::RED,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: Some(wgpu::BlendState { color: least, alpha: least }),
                        write_mask: wgpu::ColorWrites::RED,
                    }),
                ],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            resources: LitResources {
                sun,
                light,
                through: map_texture(device, "particle smoke transmittance"),
                near: map_texture(device, "particle smoke nearest"),
            },
            splat,
            shades: Vec::new(),
            module,
            kept: Default::default(),
        }
    }

    /// [`Self::shade`] into `format` with its kept group over `depth`
    /// (the scene's depth texture) and the view block (`view_size` bytes)
    /// that group binds,
    /// which the caller writes in draw order ahead of the shade's pass.
    /// Made once per format and depth; a group unused for [`KEEP_VIEWS`]
    /// views goes.
    pub fn kept_shade(
        &mut self, device: &wgpu::Device, format: wgpu::TextureFormat, depth: &wgpu::Texture, sampler: &wgpu::Sampler,
        view_size: u64,
    ) -> (wgpu::RenderPipeline, wgpu::BindGroup, wgpu::Buffer) {
        let pipeline = self.shade(device, format);
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.views += 1;
        let now = kept.views;
        kept.shade.retain(|e| e.4 + KEEP_VIEWS >= now);
        kept.splat.retain(|e| e.2 + KEEP_VIEWS >= now);
        if let Some(e) = kept.shade.iter_mut().find(|e| e.0 == format && e.1 == *depth) {
            e.4 = now;
            return (pipeline, e.3.clone(), e.2.clone());
        }
        let view = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
            label: Some("particle smoke view"),
            size: view_size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let depth_only = depth.create_view(&wgpu::TextureViewDescriptor {
            label: Some("particle smoke depth"),
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        let group = self.shade_group(device, &pipeline, &view, sampler, &depth_only);
        kept.shade.push((format, depth.clone(), view.clone(), group.clone(), now));
        (pipeline, group, view)
    }

    /// [`Self::splat_group`], kept by what it binds while views use it.
    pub fn kept_splat_group(
        &self, device: &wgpu::Device, particles: &wgpu::Buffer, texture: &wgpu::TextureView, sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let now = kept.views;
        if let Some(e) = kept.splat.iter_mut().find(|e| e.0.0 == *particles && e.0.1 == *texture && e.0.2 == *sampler) {
            e.2 = now;
            return e.1.clone();
        }
        let group = self.splat_group(device, particles, texture, sampler);
        kept.splat.push(((particles.clone(), texture.clone(), sampler.clone()), group.clone(), now));
        group
    }

    /// The ground's shade into a target of `format`: the colour multiplied
    /// by `fs_smoke_shade`'s value, its alpha kept.
    pub fn shade(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.shades.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let multiply = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let made = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("particle smoke shade"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some("vs_smoke_shade"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("fs_smoke_shade"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(multiply), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.shades.push((format, made.clone()));
        made
    }

    /// The splat's pipeline.
    pub fn splat(&self) -> &wgpu::RenderPipeline {
        &self.splat
    }

    /// The splat's group for one system: its current particles, its sprite
    /// and sampler, the sun block and the uniform.
    pub fn splat_group(
        &self,
        device: &wgpu::Device,
        particles: &wgpu::Buffer,
        texture: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("particle smoke"),
            layout: &self.splat.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: particles.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(texture) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: bindings::SUN, resource: self.resources.sun.block.as_entire_binding() },
                wgpu::BindGroupEntry { binding: bindings::LIGHT, resource: self.resources.light.as_entire_binding() },
            ],
        })
    }

    /// The ground's shade group: the view, a filtering sampler, the lit
    /// resources and the scene's depth (`depth`, its depth aspect).
    pub fn shade_group(
        &self,
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        view: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        depth: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 1, resource: view.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: bindings::SCENE_DEPTH, resource: wgpu::BindingResource::TextureView(depth) },
        ];
        entries.extend(self.resources.entries());
        gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("particle smoke shade"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        })
    }

    /// Begins the splat's pass: the map cleared to no smoke (transmittance
    /// 1, the nearest depth 1, the far end).
    pub fn begin<'e>(&self, encoder: &'e mut wgpu::CommandEncoder) -> wgpu::RenderPass<'e> {
        let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store };
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("particle smoke"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment { view: &self.resources.through, depth_slice: None, resolve_target: None, ops }),
                Some(wgpu::RenderPassColorAttachment { view: &self.resources.near, depth_slice: None, resolve_target: None, ops }),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: gfx::timing::pass_stamps("particle smoke").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_draw_module_with_the_sun_and_smoke_validates() {
        let source = format!(
            "{}\n{}\n{}",
            include_str!("particle_common.wgsl"),
            sun_wgsl(),
            include_str!("particle_draw.wgsl")
        );
        shaders::validate(&source).expect("particle draw WGSL with the sun");
    }

    #[test]
    fn the_sun_moves_to_group_0_at_its_bindings() {
        let s = sun_wgsl();
        assert!(!s.contains("@group(1)"), "{s}");
        for b in [bindings::SUN, bindings::CASCADES, bindings::COMPARE] {
            assert!(s.contains(&format!("@group(0) @binding({b})")), "binding {b}");
        }
    }

    #[test]
    fn only_the_alpha_blended_templates_are_lit() {
        let lit: Vec<Blend> = Blend::ALL.into_iter().filter(|b| lit_blend(*b)).collect();
        assert_eq!(lit, vec![Blend::Alpha, Blend::MultiplyAdd, Blend::AlphaTint]);
        // Each lit blend's fragments have a lit entry; the others keep theirs.
        for b in Blend::ALL {
            for f in b.plan().fragments {
                assert_eq!(lit_fragment(f) != f, lit_blend(b), "{b:?} {f}");
            }
        }
    }

    #[test]
    fn only_dynamic_takes_the_share() {
        use gfx::external::Lighting;
        assert_eq!(share_for(Lighting::Dynamic, 0.6), 0.6);
        assert_eq!(share_for(Lighting::Dynamic, 3.0), 1.0);
        assert_eq!(share_for(Lighting::Dynamic, f32::NAN), 0.0);
        assert_eq!(share_for(Lighting::Retail, 0.6), 0.0);
        assert_eq!(share_for(Lighting::Vibey, 0.6), 0.0);
    }

    #[test]
    fn a_share_of_0_is_retails_colour_and_shadow_dims_to_the_floor() {
        assert_eq!(particle_factor(0.0, 0.0, 1.0), 1.0);
        assert_eq!(particle_factor(0.6, 1.0, 1.0), 1.0);
        assert!((particle_factor(0.6, 0.0, 1.0) - 0.4).abs() < 1e-6, "in shade: the floor 1 - s");
        assert!(particle_factor(1.0, 0.0, 1.0) == 0.0);
    }

    #[test]
    fn the_ground_darkens_only_under_smoke_in_the_sun() {
        assert_eq!(ground_factor(0.6, 1.0, 1.0, 1.0), 1.0, "no smoke");
        assert_eq!(ground_factor(0.6, 0.0, 1.0, 0.0), 1.0, "shaded already");
        assert_eq!(ground_factor(0.0, 1.0, 1.0, 0.0), 1.0, "share 0");
        assert!((ground_factor(0.6, 1.0, 1.0, 0.0) - 0.4).abs() < 1e-6, "opaque smoke takes the sun's share");
        assert!((ground_factor(0.6, 1.0, 2.0, 0.5) - 0.7).abs() < 1e-6, "a boosted sun darkens no more than its share");
    }

    #[test]
    fn the_dials_hold_their_ranges_and_refuse_nan() {
        set_sun(f32::NAN);
        assert_eq!(sun(), SUN_DEFAULT);
        set_sun(2.0);
        assert_eq!(sun(), 1.0);
        set_sun(SUN_DEFAULT);
        set_shadow(-1.0);
        assert_eq!(shadow(), 0.0);
        set_shadow(9.0);
        assert_eq!(shadow(), SHADOW_MAX);
        set_shadow(SHADOW_DEFAULT);
    }

    #[test]
    fn the_uniform_is_the_shaders_size() {
        assert_eq!(size_of::<Light>(), 48);
        let l = Light::new([1.0, 2.0, 3.0], [0.0, 0.0, 640.0, 480.0], 0.6, 1.0, true);
        assert_eq!(l.centre, [1.0, 2.0, 3.0, HALF_WIDTH]);
        assert_eq!(l.params, [0.6, HALF_DEPTH, 1.0, 1.0]);
    }
}
