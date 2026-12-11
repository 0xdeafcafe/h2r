//! The contrail, effect-quad and billboard pipelines
//! (docs/engine/native-render/objects/native-particles.md, "Contrails and effect quads"): one
//! pipeline for a blend mode, a vertex stride, a depth test and a pair of
//! target formats, drawing a strip of the scene item's own vertex bytes
//! (a billboard's made by [`billboard_vertices`]). The state is what the
//! contrail material leaves (`contrail_material::material`): culling off,
//! colour write RGB, depth tested `LESSEQUAL` against the guest's W-buffer
//! value (or not tested) and not written, alpha test and stencil off, the
//! blend mode's factors and operation. The shader is the particle draw's
//! module (`particle_draw.wgsl`, its strip entry points). A weather plate
//! is a vertex format of the same pipeline ([`PLATE_STRIDE`]) with its own
//! entry points, three layer textures, the scene's depth words and `Less`
//! depth test.

use frame_scene::effect::{Billboard, EffectMaterial};

use crate::contrail_material::{BLEND_OPS, DEST_BLENDS, OPAQUE_MODE, SRC_BLENDS};

/// A contrail's or billboard's vertex: position, texture coordinates and
/// a `D3DCOLOR`.
pub const RIBBON_STRIDE: u32 = 24;
/// An effect quad's vertex: position and texture coordinates.
pub const QUAD_STRIDE: u32 = 20;
/// A weather plate's vertex: its pixel position and the three layers'
/// coordinates (`weather_scene::STRIDE`).
pub const PLATE_STRIDE: u32 = 32;
/// The blend mode a weather plate draws with: `ONE / INVSRCALPHA`.
pub const PLATE_BLEND: i16 = 7;

const RIBBON_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4Bgra];
const QUAD_ATTRIBUTES: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];

/// The plate's shader reads only the pixel position: a fragment computes
/// its layers' coordinates from the plate uniform (`weather_scene::layer`).
const PLATE_ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x2];

fn factor(d3d: u32) -> Result<wgpu::BlendFactor, &'static str> {
    use wgpu::BlendFactor as F;
    Ok(match d3d {
        0 => F::Zero,
        1 => F::One,
        0x300 => F::Src,
        0x301 => F::OneMinusSrc,
        0x302 => F::SrcAlpha,
        0x303 => F::OneMinusSrcAlpha,
        0x304 => F::DstAlpha,
        0x305 => F::OneMinusDstAlpha,
        0x306 => F::Dst,
        0x307 => F::OneMinusDst,
        0x308 => F::SrcAlphaSaturated,
        // The device's blend colour (modes 8 and 9): no effect tag carries
        // one (`0x000142f0` sets only the factors, so the guest blends by
        // whatever the last setter left), and no disc contrail takes
        // either mode (docs/engine/native-render/notes/2026-11-28-effect-leaves.md).
        0x8001 | 0x8002 => return Err("blend_constant"),
        _ => return Err("blend_factor"),
    })
}

fn operation(d3d: u32) -> Result<wgpu::BlendOperation, &'static str> {
    use wgpu::BlendOperation as O;
    Ok(match d3d {
        0x8006 => O::Add,
        0x8007 => O::Min,
        0x8008 => O::Max,
        0x800a => O::Subtract,
        0x800b => O::ReverseSubtract,
        _ => return Err("blend_operation"),
    })
}

/// The blend of mode `mode` (`0x000142f0`'s tables), the same on colour
/// and alpha; `None` for the mode that turns blending off. `Err` names a
/// mode no pipeline models (`blend_mode`, `blend_constant`).
pub fn blend_state(mode: i16) -> Result<Option<wgpu::BlendState>, &'static str> {
    if mode == OPAQUE_MODE {
        return Ok(None);
    }
    let i = usize::try_from(mode).ok().filter(|&i| i < SRC_BLENDS.len()).ok_or("blend_mode")?;
    let component = wgpu::BlendComponent {
        src_factor: factor(SRC_BLENDS[i]).map_err(|e| if e == "blend_factor" { "blend_mode" } else { e })?,
        dst_factor: factor(DEST_BLENDS[i]).map_err(|e| if e == "blend_factor" { "blend_mode" } else { e })?,
        operation: operation(BLEND_OPS[i]).map_err(|_| "blend_mode")?,
    };
    Ok(Some(wgpu::BlendState { color: component, alpha: component }))
}

/// What `material` asks of a draw beyond its blend: the mode must have a
/// blend. The three-stage combiner (`flags` bit 1) is the shader's.
pub fn check(material: &EffectMaterial) -> Result<(), &'static str> {
    blend_state(material.blend).map(|_| ())
}

/// Why the ribbon stage draws nothing of an item of `material` with
/// `bytes` vertex bytes at `stride` (a strip of fewer than three vertices
/// is `too_few_vertices`), before its bitmap is looked up; `None` when it
/// draws.
pub fn refused(material: &EffectMaterial, stride: u32, bytes: usize) -> Option<&'static str> {
    if let Err(cause) = check(material) {
        return Some(cause);
    }
    if !matches!(stride, RIBBON_STRIDE | QUAD_STRIDE) || bytes == 0 || bytes % stride as usize != 0 {
        return Some("stride");
    }
    (bytes / (stride as usize) < 3).then_some("too_few_vertices")
}

/// The draw uniform (`StripDraw`) of an item of `material`: the blend
/// mode, the three-stage combiner (`flags` bit 1), and with `flare` the
/// flare pass's combiner and its register 8.
pub fn draw_uniform(material: &EffectMaterial, flare: Option<f32>) -> [u32; 8] {
    [
        material.blend as u32,
        u32::from(material.flags >> 1 & 1),
        u32::from(flare.is_some()),
        0,
        flare.unwrap_or(0.0).to_bits(),
        0,
        0,
        0,
    ]
}

/// The plate uniform (`PlateDraw`) of `placed` drawn into `viewport`
/// (target pixels: x, y, width, height): the window, each layer's
/// coordinates at the centre and half span, the layers' tints and the
/// W-buffer value, the viewport the fragment places itself in, then the
/// combiner's values ([`crate::weather_fade::PlateCombiner`]): the fill,
/// the near end's bytes and stage 6's slope, and the multipliers of
/// stages 4 to 6.
pub fn plate_uniform(placed: &crate::weather_scene::Placed, viewport: [f32; 4]) -> [f32; 36] {
    let c = &placed.combiner;
    let mut u = [0.0; 36];
    u[..4].copy_from_slice(&placed.window);
    for (i, l) in placed.layers.iter().enumerate() {
        u[4 + 4 * i..8 + 4 * i].copy_from_slice(l);
    }
    u[16..20].copy_from_slice(&[c.tint[0], c.tint[1], c.tint[2], placed.w]);
    u[20..24].copy_from_slice(&viewport);
    u[24..27].copy_from_slice(&c.fill);
    u[28..32].copy_from_slice(&[c.near[0], c.near[1], c.slope[0], c.slope[1]]);
    u[32..35].copy_from_slice(&c.scale);
    u
}

/// What blend mode `mode` draws as (`0x000142f0`'s tables).
pub fn blend_name(mode: i16) -> &'static str {
    match mode {
        0 => "alpha_blend",
        1 => "multiply",
        2 => "double_multiply",
        3 => "add",
        4 => "subtract",
        5 => "component_min",
        6 => "component_max",
        7 => "alpha_multiply_add",
        8 | 9 => "constant",
        OPAQUE_MODE => "opaque",
        _ => "unknown",
    }
}

/// The sampler `material`'s map flags set on stage 0: bit 1 clamps U, bit
/// 2 clamps V (wrap otherwise), bit 0 filters by point (linear otherwise).
pub fn sampler(device: &wgpu::Device, material: &EffectMaterial) -> wgpu::Sampler {
    let address = |clamp: bool| if clamp { wgpu::AddressMode::ClampToEdge } else { wgpu::AddressMode::Repeat };
    let filter = if material.map_flags & 1 != 0 { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("effect bitmap"),
        address_mode_u: address(material.map_flags & 2 != 0),
        address_mode_v: address(material.map_flags & 4 != 0),
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: if material.map_flags & 1 != 0 {
            wgpu::MipmapFilterMode::Nearest
        } else {
            wgpu::MipmapFilterMode::Linear
        },
        ..Default::default()
    })
}

/// The billboard's four corners as a strip of [`RIBBON_STRIDE`] vertices:
/// the leaf `0x000480a0`'s corners `(+x, +y)`, `(+x, -y)`, `(-x, +y)`,
/// `(-x, -y)` of its extent, turned by its cosine and sine, along the
/// camera's `right` and `up` through its position, with the texture
/// coordinates the leaf sets (`(1, 0)`, `(1, 1)`, `(0, 0)`, `(0, 1)`) and
/// its colour.
pub fn billboard_vertices(b: &Billboard, right: [f32; 3], up: [f32; 3]) -> Vec<u8> {
    const CORNERS: [([f32; 2], [f32; 2]); 4] =
        [([1.0, 1.0], [1.0, 0.0]), ([1.0, -1.0], [1.0, 1.0]), ([-1.0, 1.0], [0.0, 0.0]), ([-1.0, -1.0], [0.0, 1.0])];
    let ([w, h], [c, s]) = (b.extent, b.turn);
    let mut out = Vec::with_capacity(4 * RIBBON_STRIDE as usize);
    for ([x, y], uv) in CORNERS {
        let (lx, ly) = (x * w, y * h);
        let (rx, ry) = (lx * c - ly * s, lx * s + ly * c);
        for i in 0..3 {
            out.extend_from_slice(&(b.position[i] + right[i] * rx + up[i] * ry).to_le_bytes());
        }
        out.extend_from_slice(&uv[0].to_le_bytes());
        out.extend_from_slice(&uv[1].to_le_bytes());
        out.extend_from_slice(&b.colour.to_le_bytes());
    }
    out
}

/// A pipeline for one blend mode, vertex stride and depth test.
pub struct RibbonDraw {
    pipeline: wgpu::RenderPipeline,
}

impl RibbonDraw {
    /// `stride` is [`RIBBON_STRIDE`] or [`QUAD_STRIDE`]; `depth_tested`
    /// false draws without the depth test. `Err` names a mode or stride no
    /// pipeline models.
    pub fn new(
        device: &wgpu::Device,
        colour: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        mode: i16,
        stride: u32,
        depth_tested: bool,
    ) -> Result<Self, &'static str> {
        let blend = blend_state(mode)?;
        let (entry, attributes): (&str, &[wgpu::VertexAttribute]) = match stride {
            RIBBON_STRIDE => ("vs_strip", &RIBBON_ATTRIBUTES[..]),
            QUAD_STRIDE => ("vs_strip_plain", &QUAD_ATTRIBUTES[..]),
            PLATE_STRIDE => ("vs_strip_plate", &PLATE_ATTRIBUTES[..]),
            _ => return Err("stride"),
        };
        let plate = stride == PLATE_STRIDE;
        if plate && mode != PLATE_BLEND {
            return Err("plate_blend");
        }
        let module = crate::particle_compute::draw_module(device, "ribbon draw");
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ribbon draw"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: u64::from(stride),
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth,
                depth_write_enabled: Some(false),
                // A plate draws where the scene is further than its sheet
                // (the scene's depth GREATER than the sheet's).
                depth_compare: Some(if plate {
                    wgpu::CompareFunction::Less
                } else if depth_tested {
                    wgpu::CompareFunction::LessEqual
                } else {
                    wgpu::CompareFunction::Always
                }),
                stencil: wgpu::StencilState::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if plate { "fs_strip_plate" } else { "fs_strip_w" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: colour, blend, write_mask: wgpu::ColorWrites::COLOR })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self { pipeline })
    }

    /// The bindings of one draw: the view uniform ([`crate::particle_system::View`]),
    /// the bitmap and its sampler (the particle draw's bindings 1 to 3),
    /// and the draw uniform (`StripDraw`: the blend mode, the three-stage
    /// combiner and the flare combiner's words, then its register 8), a
    /// range of a buffer the stage's draws share.
    pub fn bind(
        &self,
        device: &wgpu::Device,
        view: &wgpu::Buffer,
        draw: wgpu::BufferBinding<'_>,
        texture: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ribbon draw"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 1, resource: view.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(texture) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Buffer(draw) },
            ],
        })
    }

    /// The bindings of one plate draw (a [`PLATE_STRIDE`] pipeline): the
    /// view uniform, the three layers' textures, one sampler, the plate
    /// uniform (`PlateDraw`), a range of a buffer the stage's draws share,
    /// and the scene's depth as the guest's target 3 reads it
    /// (`crate::fog_quad::DepthWords`: an `Rgba8Unorm` texel per pixel,
    /// `a` depth bits 23..16, `r` 15..8, `g` 7..0).
    pub fn bind_plate(
        &self,
        device: &wgpu::Device,
        view: &wgpu::Buffer,
        plate: wgpu::BufferBinding<'_>,
        layers: [&wgpu::TextureView; 3],
        sampler: &wgpu::Sampler,
        depth_words: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("weather plate"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 1, resource: view.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(layers[0]) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Buffer(plate) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(layers[1]) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(layers[2]) },
                wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(depth_words) },
            ],
        })
    }

    /// Draws `vertices` vertices of `strip` (a range of a buffer the
    /// stage's draws share) as one strip.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, group: &wgpu::BindGroup, strip: wgpu::BufferSlice<'_>, vertices: u32) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.set_vertex_buffer(0, strip);
        pass.draw(0..vertices, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::{BlendFactor as F, BlendOperation as O};

    fn parts(mode: i16) -> (F, F, O) {
        let c = blend_state(mode).unwrap().unwrap().color;
        (c.src_factor, c.dst_factor, c.operation)
    }

    #[test]
    fn each_blend_mode_is_the_images_table_row() {
        assert_eq!(parts(0), (F::SrcAlpha, F::OneMinusSrcAlpha, O::Add));
        assert_eq!(parts(1), (F::Dst, F::Zero, O::Add));
        assert_eq!(parts(2), (F::Dst, F::Src, O::Add));
        assert_eq!(parts(3), (F::One, F::One, O::Add));
        assert_eq!(parts(4), (F::One, F::One, O::ReverseSubtract));
        assert_eq!(parts(5), (F::One, F::One, O::Min));
        assert_eq!(parts(6), (F::One, F::One, O::Max));
        assert_eq!(parts(7), (F::One, F::OneMinusSrcAlpha, O::Add));
        let b = blend_state(0).unwrap().unwrap();
        assert_eq!(b.color, b.alpha, "colour and alpha alike");
    }

    #[test]
    fn mode_ten_is_opaque_and_the_unmodelled_modes_are_named() {
        assert_eq!(blend_state(10), Ok(None));
        assert_eq!(blend_state(11), Err("blend_mode"));
        assert_eq!(blend_state(12), Err("blend_mode"));
        assert_eq!(blend_state(-1), Err("blend_mode"));
    }

    #[test]
    fn the_constant_modes_are_named() {
        assert_eq!(blend_state(8), Err("blend_constant"));
        assert_eq!(blend_state(9), Err("blend_constant"));
    }

    #[test]
    fn a_billboard_is_the_leafs_four_corners_on_the_camera_axes() {
        use frame_scene::effect::BillboardPass;
        let material = EffectMaterial { bitmap: 1, image: 0, blend: 3, flags: 0, map_flags: 0 };
        let b = Billboard {
            position: [1.0, 2.0, 3.0],
            extent: [2.0, 1.0],
            turn: [0.0, 1.0],
            colour: 0x8040_2010,
            depth_tested: true,
            pass: BillboardPass::LightVolume,
            material,
        };
        let v = billboard_vertices(&b, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(v.len(), 4 * RIBBON_STRIDE as usize);
        let f = |i: usize, k: usize| f32::from_le_bytes(v[i * 24 + k * 4..][..4].try_into().unwrap());
        // A quarter turn takes (+x, +y) = (2, 1) to (-1, 2) on (right, up).
        assert_eq!([f(0, 0), f(0, 1), f(0, 2), f(0, 3), f(0, 4)], [1.0, 1.0, 5.0, 1.0, 0.0]);
        // (-x, -y), the strip's last, to (1, -2), with (0, 1).
        assert_eq!([f(3, 0), f(3, 1), f(3, 2), f(3, 3), f(3, 4)], [1.0, 3.0, 1.0, 0.0, 1.0]);
        for i in 0..4 {
            assert_eq!(v[i * 24 + 20..i * 24 + 24], 0x8040_2010u32.to_le_bytes(), "the colour at every corner");
        }
    }

    /// A large sprite at any turn is one flat quad in the camera's plane:
    /// finite corners, one depth across it (the view's forward component),
    /// and both strip triangles with the same non-zero winding.
    #[test]
    fn a_large_rotated_sprite_is_whole_at_every_turn() {
        use frame_scene::effect::BillboardPass;
        let material = EffectMaterial { bitmap: 1, image: 0, blend: 3, flags: 0, map_flags: 0 };
        // A camera looking along (0.8, -0.6, 0) tilted to a low sun: right and up
        // orthonormal to it.
        let forward = [0.8f32, -0.6, 0.0];
        let right = [-0.6f32, -0.8, 0.0];
        let up = [0.0f32, 0.0, 1.0];
        for step in 0..48 {
            let a = step as f32 * std::f32::consts::TAU / 48.0;
            let b = Billboard {
                position: [991.3, -36.6, 509.3],
                extent: [1021.0, 1021.0 * 0.7],
                turn: [a.cos(), a.sin()],
                colour: 0x8040_2010,
                depth_tested: true,
                pass: BillboardPass::Reflection { secondary: 0.5 },
                material,
            };
            let v = billboard_vertices(&b, right, up);
            let f = |i: usize, k: usize| f32::from_le_bytes(v[i * 24 + k * 4..][..4].try_into().unwrap());
            let corner = |i: usize| [f(i, 0), f(i, 1), f(i, 2)];
            let depth = |p: [f32; 3]| p[0] * forward[0] + p[1] * forward[1] + p[2] * forward[2];
            let screen = |p: [f32; 3]| {
                let at = [p[0] - b.position[0], p[1] - b.position[1], p[2] - b.position[2]];
                let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                [dot(at, right), dot(at, up)]
            };
            let c: Vec<_> = (0..4).map(corner).collect();
            assert!(c.iter().flatten().all(|x| x.is_finite()));
            for p in &c {
                assert!((depth(*p) - depth(c[0])).abs() < 0.05, "turn {step}: one depth across the quad");
            }
            let area = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            let s: Vec<_> = c.iter().map(|p| screen(*p)).collect();
            let (t0, t1) = (area(s[0], s[1], s[2]), area(s[1], s[2], s[3]));
            assert!(t0 != 0.0 && t1 != 0.0, "turn {step}: neither triangle degenerate");
            assert_eq!(t0 > 0.0, t1 < 0.0, "turn {step}: the strip's two triangles wind opposite ways, as a strip's do");
        }
    }

    #[test]
    fn the_three_stage_combiner_has_a_pipeline() {
        let m = EffectMaterial { bitmap: 1, image: 0, blend: 0, flags: 0, map_flags: 0 };
        assert_eq!(check(&m), Ok(()));
        assert_eq!(check(&EffectMaterial { flags: 2, ..m }), Ok(()));
        assert_eq!(check(&EffectMaterial { blend: 8, ..m }), Err("blend_constant"));
        assert_eq!(check(&EffectMaterial { blend: 11, ..m }), Err("blend_mode"));
    }
}
