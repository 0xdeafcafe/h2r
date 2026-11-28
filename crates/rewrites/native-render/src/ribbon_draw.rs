//! The contrail and effect-quad pipelines (docs/graphics/native-particles.md,
//! "Contrails and effect quads"): one pipeline for a blend mode, a vertex
//! stride and a pair of target formats, drawing a strip of the scene
//! item's own vertex bytes. The state is what the contrail material leaves
//! (`contrail_material::material`): culling off, colour write RGB, depth
//! tested `LESSEQUAL` against the guest's W-buffer value and not written,
//! alpha test and stencil off, the blend mode's factors and operation.

use frame_scene::effect::EffectMaterial;

use crate::contrail_material::{BLEND_OPS, DEST_BLENDS, OPAQUE_MODE, SRC_BLENDS};

/// A contrail's vertex: position, texture coordinates and a `D3DCOLOR`.
pub const RIBBON_STRIDE: u32 = 24;
/// An effect quad's vertex: position and texture coordinates.
pub const QUAD_STRIDE: u32 = 20;

const RIBBON_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4Bgra];
const QUAD_ATTRIBUTES: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2];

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
        // The device's blend colour, set per draw (`blend_constant`).
        0x8001 => F::Constant,
        0x8002 => F::OneMinusConstant,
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

/// The blend constant of a draw whose device blend colour is the
/// `D3DCOLOR` `argb` (modes 8 and 9 read it as source and destination
/// factor).
pub fn blend_constant(argb: u32) -> wgpu::Color {
    let channel = |shift: u32| f64::from((argb >> shift) & 0xff) / 255.0;
    wgpu::Color { r: channel(16), g: channel(8), b: channel(0), a: channel(24) }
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

/// A pipeline for one blend mode and vertex stride.
pub struct RibbonDraw {
    pipeline: wgpu::RenderPipeline,
}

impl RibbonDraw {
    /// `stride` is [`RIBBON_STRIDE`] or [`QUAD_STRIDE`]; `Err` names a mode
    /// or stride no pipeline models.
    pub fn new(
        device: &wgpu::Device,
        colour: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        mode: i16,
        stride: u32,
    ) -> Result<Self, &'static str> {
        let blend = blend_state(mode)?;
        let (entry, attributes): (&str, &[wgpu::VertexAttribute]) = match stride {
            RIBBON_STRIDE => ("vs", &RIBBON_ATTRIBUTES[..]),
            QUAD_STRIDE => ("vs_plain", &QUAD_ATTRIBUTES[..]),
            _ => return Err("stride"),
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ribbon draw"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ribbon_draw.wgsl").into()),
        });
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
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_w"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: colour, blend, write_mask: wgpu::ColorWrites::COLOR })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self { pipeline })
    }

    /// The bindings of one draw: the view uniform ([`crate::particle_system::View`]),
    /// the draw uniform (the blend mode in its first word), the bitmap and
    /// its sampler.
    pub fn bind(
        &self,
        device: &wgpu::Device,
        view: &wgpu::Buffer,
        draw: &wgpu::Buffer,
        texture: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ribbon draw"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: view.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: draw.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(texture) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        })
    }

    /// Draws `vertices` vertices of `buffer` as one strip.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, group: &wgpu::BindGroup, buffer: &wgpu::Buffer, vertices: u32) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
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
    fn the_constant_modes_blend_by_the_device_colour() {
        assert_eq!(parts(8), (F::Constant, F::OneMinusConstant, O::Add));
        assert_eq!(parts(9), (F::OneMinusConstant, F::Constant, O::Add));
        let c = blend_constant(0x8040_ff00);
        assert_eq!((c.a, c.r, c.g, c.b), (f64::from(0x80) / 255.0, f64::from(0x40) / 255.0, 1.0, 0.0));
    }

    #[test]
    fn the_three_stage_combiner_and_the_constant_modes_have_pipelines() {
        let m = EffectMaterial { bitmap: 1, image: 0, blend: 0, flags: 0, map_flags: 0, blend_colour: 0 };
        assert_eq!(check(&m), Ok(()));
        assert_eq!(check(&EffectMaterial { flags: 2, ..m }), Ok(()));
        assert_eq!(check(&EffectMaterial { blend: 8, ..m }), Ok(()));
        assert_eq!(check(&EffectMaterial { blend: 11, ..m }), Err("blend_mode"));
    }
}
