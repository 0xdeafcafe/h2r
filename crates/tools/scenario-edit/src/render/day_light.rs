//! The viewport's time-of-day preview (docs/apps/studio/light-lens.md,
//! "Studio's preview"): one full-screen pass over the native world's
//! picture that relights it for another sun, moon, sky light and cloud
//! cover than the bake's. The level's lightmaps hold the tag's sun; each
//! pixel is scaled by the light now over the light then,
//!
//! ```text
//! ratio = (A * ambient + S * light * max(n.l_now, 0)) / (A + S * max(n.l_tag, 0))
//! ```
//!
//! `n` the surface normal from the depth buffer's neighbours (the native
//! depth rule: view depth over the far plane), `A` and `S` the sky's and
//! the sun's shares of a lit texel. Sky pixels (at the far plane) take the
//! sky's ratio; fogged pixels lean to the ambient one by the map's fog. At
//! the tag's sun every ratio is 1 and the picture is the map's own. It is
//! a preview: the paired game's renderer is the real look.
//!
//! The pass multiplies what is there (blend `dst * src * 2`, so a ratio
//! up to 2 brightens) and writes no alpha (the retail passes keep data
//! there).

/// One time of day the viewport draws: each colour a ratio over the tag's
/// sun's (1: unchanged).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayLight {
    /// Toward the light that casts now (the sun, or the moon at night).
    pub to_light: [f32; 3],
    /// Its colour and strength over the tag's sun's.
    pub light: [f32; 3],
    /// Toward the tag's sun, which the lightmaps hold.
    pub tag_to_sun: [f32; 3],
    /// The open sky's light over the tag's.
    pub ambient: [f32; 3],
    /// The painted sky's colour over the tag's.
    pub sky: [f32; 3],
}

/// A lit texel's shares: the sky's and the sun's.
pub const AMBIENT_SHARE: f32 = 0.45;
pub const SUN_SHARE: f32 = 0.55;

/// The light a surface with normal `n` takes now, in the shares of a lit
/// texel: the sky's `A * ambient` and the sun's `S * light * max(n.l, 0)`.
/// The ratio is this over what the bake holds, so a ratio alone says
/// nothing of which surface is the brighter.
pub fn live(day: &DayLight, n: [f32; 3]) -> [f32; 3] {
    let now = (n[0] * day.to_light[0] + n[1] * day.to_light[1] + n[2] * day.to_light[2]).max(0.0);
    std::array::from_fn(|i| AMBIENT_SHARE * day.ambient[i] + SUN_SHARE * day.light[i] * now)
}

/// The ratio one surface takes (the shader's, for tests and readers):
/// `n` its normal.
pub fn ratio(day: &DayLight, n: [f32; 3]) -> [f32; 3] {
    let tag = (n[0] * day.tag_to_sun[0] + n[1] * day.tag_to_sun[1] + n[2] * day.tag_to_sun[2]).max(0.0);
    let then = AMBIENT_SHARE + SUN_SHARE * tag;
    let live = live(day, n);
    std::array::from_fn(|i| (live[i] / then).clamp(0.0, 2.0))
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    eye: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    /// tan of half the vertical field of view, aspect, far, 0.
    lens: [f32; 4],
    to_light: [f32; 4],
    light: [f32; 4],
    tag: [f32; 4],
    ambient: [f32; 4],
    sky: [f32; 4],
    /// Width, height, fog start, fog opaque distance.
    size: [f32; 4],
    /// Fog density, 1 when there is fog, the shares A and S.
    fog: [f32; 4],
}

const SHADER: &str = r#"
struct D {
    eye: vec4<f32>, right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>, lens: vec4<f32>,
    to_light: vec4<f32>, light: vec4<f32>, tag: vec4<f32>, ambient: vec4<f32>, sky: vec4<f32>,
    size: vec4<f32>, fog: vec4<f32>,
};
@group(0) @binding(0) var<uniform> d: D;
@group(0) @binding(1) var depth: texture_depth_2d;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4<f32>(p, 0.0, 1.0);
}

fn depth_at(p: vec2<i32>) -> f32 {
    let top = vec2<i32>(d.size.xy) - vec2<i32>(1, 1);
    return textureLoad(depth, clamp(p, vec2<i32>(0, 0), top), 0);
}

// The world point under pixel p: view depth (depth times far) along the
// pixel's ray, whose forward component is 1.
fn world_at(p: vec2<i32>) -> vec3<f32> {
    let uv = (vec2<f32>(p) + 0.5) / d.size.xy;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let ray = d.forward.xyz + d.right.xyz * (ndc.x * d.lens.x * d.lens.y) + d.up.xyz * (ndc.y * d.lens.x);
    return d.eye.xyz + ray * (depth_at(p) * d.lens.z);
}

// The shorter of the two one-pixel steps, so an edge takes its own side.
fn step_of(c: vec3<f32>, a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let fwd = a - c;
    let back = c - b;
    if (dot(fwd, fwd) < dot(back, back)) { return fwd; }
    return back;
}

@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    var r: vec3<f32>;
    if (depth_at(p) >= 0.99999) {
        r = d.sky.rgb;
    } else {
        let c = world_at(p);
        let dx = step_of(c, world_at(p + vec2<i32>(1, 0)), world_at(p - vec2<i32>(1, 0)));
        let dy = step_of(c, world_at(p + vec2<i32>(0, 1)), world_at(p - vec2<i32>(0, 1)));
        var n = normalize(cross(dx, dy) + vec3<f32>(0.0, 0.0, 1e-6));
        if (dot(n, d.eye.xyz - c) < 0.0) { n = -n; }
        let baked = d.fog.z + d.fog.w * max(dot(n, d.tag.xyz), 0.0);
        let live = d.fog.z * d.ambient.rgb + d.fog.w * d.light.rgb * max(dot(n, d.to_light.xyz), 0.0);
        r = live / baked;
        if (d.fog.y > 0.5) {
            let dist = length(c - d.eye.xyz);
            let t = clamp((dist - d.size.z) / max(d.size.w - d.size.z, 1.0), 0.0, 1.0) * d.fog.x;
            r = mix(r, d.ambient.rgb, t);
        }
    }
    // Gamma-space pixels: a linear ratio r is r^(1/2.2) on them; halved
    // for the doubling blend.
    let g = pow(clamp(r, vec3<f32>(0.0), vec3<f32>(2.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(g * 0.5, 1.0);
}
"#;

/// The pass's pipeline, made once a device.
pub(crate) struct DayPass {
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
}

/// The fog the pass leans to the ambient ratio by: start, opaque
/// distance, density; `None` without fog.
pub(crate) type Fog = Option<[f32; 3]>;

impl DayPass {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scenario viewport day light"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scenario viewport day light"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // dst * src + src * dst: twice the product.
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Dst,
                            dst_factor: wgpu::BlendFactor::Src,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scenario viewport day light"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, uniforms }
    }

    /// Relights `target` (the gamma view the native passes drew) by `day`,
    /// its depth read from `depth` (a depth-stencil target with texture
    /// binding).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        camera: &crate::geometry::Camera,
        size: [u32; 2],
        day: &DayLight,
        fog: Fog,
    ) {
        let [f, r, u] = camera.basis();
        let w = |v: [f32; 3]| [v[0], v[1], v[2], 0.0];
        let aspect = size[0] as f32 / size[1].max(1) as f32;
        let e = camera.eye();
        let [fog_start, fog_opaque, fog_density] = fog.unwrap_or([0.0; 3]);
        let words = Uniforms {
            eye: [e[0], e[1], e[2], 1.0],
            right: w(r),
            up: w(u),
            forward: w(f),
            lens: [(camera.fov_y * 0.5).tan(), aspect, camera.near_far().1, 0.0],
            to_light: w(day.to_light),
            light: w(day.light),
            tag: w(day.tag_to_sun),
            ambient: w(day.ambient),
            sky: w(day.sky),
            size: [size[0] as f32, size[1] as f32, fog_start, fog_opaque],
            fog: [fog_density, if fog.is_some() { 1.0 } else { 0.0 }, AMBIENT_SHARE, SUN_SHARE],
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&words));
        let depth_only = depth.texture().create_view(&wgpu::TextureViewDescriptor {
            label: Some("scenario viewport day light depth"),
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scenario viewport day light"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&depth_only) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scenario viewport day light"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(to_light: [f32; 3], light: f32, ambient: f32) -> DayLight {
        DayLight { to_light, light: [light; 3], tag_to_sun: [0.0, 0.0, 1.0], ambient: [ambient; 3], sky: [ambient; 3] }
    }

    #[test]
    fn at_the_tags_sun_every_surface_keeps_its_light() {
        let d = day([0.0, 0.0, 1.0], 1.0, 1.0);
        for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -0.6, 0.8], [0.0, 0.0, -1.0]] {
            assert!(ratio(&d, n).iter().all(|c| (c - 1.0).abs() < 1e-5), "{n:?}");
        }
    }

    #[test]
    fn a_low_sun_lights_the_walls_facing_it_and_night_darkens_the_ground() {
        let low = day([1.0, 0.0, 0.1], 1.0, 1.0);
        let facing = ratio(&low, [1.0, 0.0, 0.0])[0];
        let away = ratio(&low, [-1.0, 0.0, 0.0])[0];
        assert!(facing > 1.0 && away <= 1.0 + 1e-6 && facing > away, "{facing} {away}");
        let night = day([0.0, 0.0, 1.0], 0.0, 0.15);
        assert!(ratio(&night, [0.0, 0.0, 1.0])[0] < 0.1);
    }
}
