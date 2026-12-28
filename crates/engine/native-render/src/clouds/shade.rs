//! The clouds' shadow on the level and in its mist
//! (docs/engine/native-render/post/clouds.md, "The shadow").
//!
//! ```text
//!  sun
//!    \    ▒▓▓▒       clouds, base to top
//!  ═══\══[ map ]══   what they let through, for each place on the base
//!      \
//!  ─────x─────────   a place in the level is looked up along its ray
//! ```
//!
//! The map goes with the eye by whole texels, so its texels stand still in
//! the world. The scene takes it as one pass before the clouds
//! (`fs_shade`), where the sun's own shadow map says the sun reaches; the
//! mist takes it cell by cell (`mist.wgsl`).
use sky_clouds::SkyClouds;

use super::{SHAFT_FORMAT, Sun, attach, normalised, texture};
use crate::frame_graph::targets::COLOUR_FORMAT;

/// The map's texels a side, and world units.
pub const SIDE: u32 = 256;
pub const SPAN: f32 = 8_192.0;
/// The furthest a ray to the sun goes aside for each unit up: a sun lower than
/// about 14 degrees casts as from there.
const ASIDE: f32 = 4.0;
/// The sines of the sun's height with no shadow and with all of it.
const LOW: [f32; 2] = [0.03, 0.15];
/// The passes [`Cast::draw`] records.
pub const LABELS: [&str; 2] = ["Clouds shade map", "Clouds shade"];

/// Where the shadow map lies and how it is looked up: the two vectors of
/// `clouds_over.wgsl`. The default casts none.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Shade {
    /// The map's middle on the clouds' base, its side and the share that falls.
    pub at: [f32; 4],
    /// The way to the sun x, y for each unit up, the base and the top.
    pub way: [f32; 4],
}

impl Shade {
    /// The shadow of `look` round `eye` under `sun`. A layer's own fallback
    /// sun casts none: the level is not lit by it, and a layer has as
    /// much of it as it says ([`SkyClouds::ground_shadow`]).
    pub fn of(look: &SkyClouds, eye: [f32; 3], sun: Sun) -> Self {
        let Sun::Fixed(to_sun) = sun else { return Self::default() };
        let to_sun = normalised(to_sun);
        let share = ((to_sun[2] - LOW[0]) / (LOW[1] - LOW[0])).clamp(0.0, 1.0) * look.ground_shadow;
        if share <= 0.0 {
            return Self::default();
        }
        let flat = to_sun[0].hypot(to_sun[1]);
        let aside = (flat / to_sun[2]).min(ASIDE) / flat.max(1e-6);
        let way = [to_sun[0] * aside, to_sun[1] * aside];
        let texel = SPAN / SIDE as f32;
        let middle = |n: usize| ((eye[n] + way[n] * (look.altitude - eye[2])) / texel).round() * texel;
        Self { at: [middle(0), middle(1), SPAN, share], way: [way[0], way[1], look.altitude, look.altitude + look.thickness] }
    }

    pub fn falls(&self) -> bool {
        self.at[3] > 0.0
    }
}

pub(super) struct Layouts {
    sun: wgpu::BindGroupLayout,
    map: wgpu::BindGroupLayout,
}

pub(super) struct Pipes {
    map: wgpu::RenderPipeline,
    shade: wgpu::RenderPipeline,
}

impl Pipes {
    /// Of the clouds' one module and their inputs' layout.
    pub fn new(device: &wgpu::Device, inputs: &wgpu::BindGroupLayout, layouts: &Layouts, module: &wgpu::ShaderModule) -> Self {
        let pipe = |label: &str, entry: &str, groups: &[Option<&wgpu::BindGroupLayout>], target: wgpu::ColorTargetState| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: groups, immediate_size: 0 });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState { module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(target)] }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let add = |src_factor, dst_factor| wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
        // The scene times the pass's colour; its alpha is kept.
        let times = wgpu::BlendState { color: add(wgpu::BlendFactor::Dst, wgpu::BlendFactor::Zero), alpha: add(wgpu::BlendFactor::Zero, wgpu::BlendFactor::One) };
        let all = wgpu::ColorWrites::ALL;
        Self {
            map: pipe(LABELS[0], "fs_shade_map", &[Some(inputs)], wgpu::ColorTargetState { format: SHAFT_FORMAT, blend: None, write_mask: all }),
            shade: pipe(
                LABELS[1],
                "fs_shade",
                &[Some(inputs), Some(&layouts.sun), Some(&layouts.map)],
                wgpu::ColorTargetState { format: COLOUR_FORMAT, blend: Some(times), write_mask: all },
            ),
        }
    }
}

/// The map and what its passes bind, made once.
pub(super) struct Cast {
    pub layouts: Layouts,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    sun: crate::sun_world::Keyed<wgpu::BindGroup>,
    /// What the last frame drawn cast.
    now: Shade,
}

impl Cast {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let [_, sun @ ..] = crate::sun_world::SunShared::layout_entries();
        let layouts = Layouts {
            sun: layout("Clouds shade sun", &sun),
            map: layout("Clouds shade map", &[super::entry(0, super::sampled(wgpu::TextureViewDimension::D2, true))]),
        };
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let view = texture(device, "clouds shade", (SIDE, SIDE, 1), wgpu::TextureDimension::D2, SHAFT_FORMAT, usage).create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Clouds shade map"),
            layout: &layouts.map,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
        });
        Self { layouts, view, group, sun: Default::default(), now: Shade::default() }
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub fn now(&self) -> Shade {
        self.now
    }

    pub fn bytes(&self) -> u64 {
        crate::target_stats::texture_bytes(SHAFT_FORMAT, (SIDE, SIDE), 1, 1)
    }

    /// Records the map and the scene's shade within the texels `[x, y, w, h]`.
    /// With none to cast both passes are there and draw nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pipes: &Pipes,
        inputs: &wgpu::BindGroup,
        scene: &wgpu::TextureView,
        [x, y, w, h]: [u32; 4],
        shade: Shade,
    ) {
        self.now = shade;
        for (n, label) in LABELS.into_iter().enumerate() {
            let target = if n == 0 { attach(&self.view, wgpu::LoadOp::Clear(wgpu::Color::WHITE)) } else { attach(scene, wgpu::LoadOp::Load) };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[target],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps(label).render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !shade.falls() {
                continue;
            }
            pass.set_bind_group(0, inputs, &[]);
            if n == 0 {
                pass.set_pipeline(&pipes.map);
            } else {
                let sun = crate::sun_world::shared(device, queue);
                let layout = &self.layouts.sun;
                let group = self.sun.get(sun.generation, || {
                    let entries = &sun.entries(None)[1..];
                    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("Clouds shade sun"), layout, entries })
                });
                pass.set_pipeline(&pipes.shade);
                pass.set_bind_group(1, group, &[]);
                pass.set_bind_group(2, &self.group, &[]);
                pass.set_scissor_rect(x, y, w, h);
            }
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> SkyClouds {
        SkyClouds { altitude: 1_200.0, thickness: 800.0, ..SkyClouds::default() }
    }

    /// `clouds_over_at`.
    fn place(s: &Shade, w: [f32; 3]) -> [f32; 2] {
        [0, 1].map(|n| (w[n] + s.way[n] * (s.way[2] - w[2]) - s.at[n]) / s.at[2].max(1.0) + 0.5)
    }

    #[test]
    fn a_place_is_looked_up_where_its_ray_to_the_sun_meets_the_base() {
        let to_sun = normalised([0.5, -0.3, 0.8]);
        let s = Shade::of(&look(), [40.0, 25.0, 5.0], Sun::Fixed(to_sun));
        assert!(s.falls());
        let w = [300.0, -120.0, 12.0];
        let up = (1_200.0 - w[2]) / to_sun[2];
        let on_base = [w[0] + to_sun[0] * up, w[1] + to_sun[1] * up, 1_200.0];
        let (a, b) = (place(&s, w), place(&s, on_base));
        assert!((0..2).all(|n| (a[n] - b[n]).abs() < 1e-4), "{a:?} {b:?}");
        let eye = place(&s, [40.0, 25.0, 5.0]);
        assert!(eye.iter().all(|c| (c - 0.5).abs() <= 0.51 / SIDE as f32), "the eye's own place is in the middle: {eye:?}");
    }

    #[test]
    fn the_map_goes_by_whole_texels() {
        let sun = Sun::Fixed([0.3, 0.2, 0.9]);
        let texel = SPAN / SIDE as f32;
        let [a, b] = [0.0, 1_000.0].map(|x| Shade::of(&look(), [x, 0.0, 0.0], sun).at[0]);
        assert_eq!((b - a) % texel, 0.0);
        assert!((b - a - 1_000.0).abs() <= texel);
    }

    #[test]
    fn a_low_sun_casts_no_further_than_it_may_and_a_set_one_nothing() {
        let of = |sun| Shade::of(&look(), [0.0; 3], sun);
        let low = of(Sun::Fixed([1.0, 0.0, 0.1]));
        assert!(low.falls() && low.at[3] < 1.0 && (low.way[0] - ASIDE).abs() < 1e-4, "{low:?}");
        let overhead = of(Sun::Fixed([0.0, 0.0, 1.0]));
        assert_eq!((overhead.way[0], overhead.at[3]), (0.0, 1.0));
        assert!(!of(Sun::Fixed([1.0, 0.0, -0.1])).falls());
        assert!(!of(Sun::Fallback([0.0, 0.0, 1.0])).falls(), "no light of the level's");
        let with = |ground_shadow| Shade::of(&SkyClouds { ground_shadow, ..look() }, [0.0; 3], Sun::Fixed([0.0, 0.0, 1.0]));
        assert_eq!(with(0.4).at[3], 0.4);
        assert!(!with(0.0).falls(), "a layer that says so has none");
    }

    #[test]
    fn the_shader_has_the_same_map() {
        assert!(include_str!("../clouds_shade.wgsl").contains(&format!("const SHADE_SIDE: f32 = {SIDE}.0;")));
    }
}
