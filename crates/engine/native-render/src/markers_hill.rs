//! The King of the Hill boundary in Halo 2's own look
//! (docs/formats/game-markers/gametype-marker-forms.md, "The retail hill
//! strip"): the hill's shader, `shad multiplayer\hill\hill` on the template
//! `illum_3_channel_plasma`, read from the map file at run time, its one
//! layer-15 pass's combiners translated (`shaders::psh`), its stage 0
//! bitmap decoded, and a pipeline drawing a strip's vertices
//! ([`super::markers::HillVertex`]) with them: additive, depth tested and
//! never written, both sides, the colour channels alone, as the pass's
//! render states set them. The game's marker pass and Studio's viewport
//! draw it; nothing here reads guest memory, and no retail pixel is kept
//! anywhere but in memory.
//!
//! The vertex stage is ours: the retail pass runs the vertex shader
//! `transparent_simple_world` over immediate-mode vertices (position,
//! colour, one texture coordinate). Ours passes the colour and the
//! coordinate through and adds the frame's scroll to `u`.

use std::io::{Read, Seek};
use std::sync::Arc;

use map::{Map, TagId};
use shaders::psh::{self, AlphaFunc, PixelOptions, PixelShaderDef, PixelUniforms, TextureDim};
use tags::shader::{AnimatedProperty, RenderStateValue, render_state_name};
use tags_material::{ResolvedImplementation, ShaderLibrary, TextureSource};

use crate::gpu::Image;
use crate::markers::HillVertex;

/// The hill's shader tag (`maps/shared.txt` of an `h2 tags extract`); the
/// multiplayer globals tag is its only user.
pub const SHADER: &str = r"multiplayer\hill\hill";
/// The layer the shader draws in: the sorted transparents' (`0x00040f60`).
pub const LAYER: usize = 15;

/// The hill's shader as the strip draws it.
#[derive(Clone, Debug)]
pub struct HillLook {
    pub shader: TagId,
    /// The layer-15 pass's one implementation, constants unanimated.
    pub implementation: ResolvedImplementation,
    /// The shader instance's animated properties, which drive its pixel
    /// constants.
    pub properties: Vec<AnimatedProperty>,
    /// Stage 0's bitmap, decoded.
    pub image: Image,
    /// The translated module: the pass's combiners and [`HILL_WGSL`].
    pub wgsl: Arc<str>,
}

/// The render state `name` the implementation sets last on entry.
fn state(states: &[RenderStateValue], name: &str) -> Option<u32> {
    states
        .iter()
        .rev()
        .find(|r| render_state_name(r.state) == Some(name))
        .map(|r| r.value)
}

/// What the pipeline draws with: Xbox `D3DBLEND_ONE` both sides,
/// `D3DBLENDOP_ADD`, no depth writes, the alpha test `NOTEQUAL`. Another
/// set of states is refused by name rather than drawn wrong.
fn check_states(states: &[RenderStateValue]) -> Result<(), String> {
    let want = [
        ("ALPHABLENDENABLE", 1),
        ("SRCBLEND", 1),
        ("DESTBLEND", 1),
        ("BLENDOP", 0x8006),
        ("ZWRITEENABLE", 0),
        ("ALPHATESTENABLE", 1),
        ("ALPHAFUNC", 0x205),
    ];
    for (name, value) in want {
        let got = state(states, name);
        if got != Some(value) {
            return Err(format!("its pass sets {name} {got:?}, not {value:#x}"));
        }
    }
    Ok(())
}

/// The combiners' options: stage 0 a 2D texture, the alpha test the
/// pass's `NOTEQUAL` (its reference is not set by the pass: 0).
fn options() -> PixelOptions {
    PixelOptions {
        texture_dims: [Some(TextureDim::D2), None, None, None],
        alpha_test: Some(AlphaFunc::NotEqual),
        ..Default::default()
    }
}

/// The translated module for `def`, or why it cannot be drawn.
pub fn program(def: &PixelShaderDef) -> Result<Arc<str>, String> {
    let ps = psh::translate(def, &options());
    if !ps.warnings.is_empty() {
        return Err(format!("its combiners: {}", ps.warnings.join("; ")));
    }
    if ps.textures != [Some(TextureDim::D2), None, None, None] {
        return Err(format!("its combiners sample {:?}, not one 2D stage", ps.textures));
    }
    Ok(format!("{}{HILL_WGSL}", ps.module()).into())
}

impl HillLook {
    /// The hill's look from `map` and its raw files, or why there is none:
    /// the shader is not in the map (a map with no King of the Hill
    /// globals, or a built package), its pass is not the one traced, or
    /// its bitmap does not decode.
    pub fn read<R: Read + Seek>(map: &mut Map<R>, files: &mut assets::ResourceFiles) -> Result<HillLook, String> {
        let shader = map
            .tags()
            .iter()
            .find(|t| {
                t.group == map::FourCC(*b"shad") && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(SHADER))
            })
            .map(|t| t.id)
            .ok_or_else(|| format!("the map has no shad {SHADER}"))?;
        let mut lib = ShaderLibrary::read(&mut *map).map_err(|e| format!("the shader tags do not read ({e})"))?;
        let material = lib.material(shader, None).map_err(|e| format!("{SHADER} does not resolve ({e})"))?;
        let layer = material
            .layers
            .iter()
            .find(|l| l.lod == 0 && l.layer == LAYER)
            .ok_or_else(|| format!("{SHADER} has no layer {LAYER}"))?;
        let [pass] = layer.passes.as_slice() else {
            return Err(format!("{SHADER} has {} layer-{LAYER} passes, not one", layer.passes.len()));
        };
        let [implementation] = pass.implementations.as_slice() else {
            return Err(format!("{SHADER}'s pass has {} implementations, not one", pass.implementations.len()));
        };
        check_states(&implementation.render_states).map_err(|e| format!("{SHADER}: {e}"))?;
        let (bitmap, image) = match implementation.textures[0].map(|t| t.source) {
            Some(TextureSource::Bitmap { bitmap, image, .. }) => (bitmap, image),
            other => return Err(format!("{SHADER}'s stage 0 is {other:?}, not a bitmap")),
        };
        let properties = lib
            .shader(shader)
            .ok()
            .and_then(|s| s.postprocess.first().map(|p| p.properties.clone()))
            .unwrap_or_default();
        let def = PixelShaderDef::from_bytes(&implementation.pixel_shader).map_err(|e| format!("{SHADER}: {e:?}"))?;
        let wgsl = program(&def).map_err(|e| format!("{SHADER}: {e}"))?;
        let image = crate::load::decode_image(map, files, bitmap, image as usize)
            .ok_or_else(|| format!("{SHADER}'s bitmap {:#x} image {image} does not decode", bitmap.0))?;
        Ok(HillLook { shader, implementation: implementation.clone(), properties, image, wgsl })
    }

    /// The combiner constants at `time` seconds of the render clock: the
    /// shader's animated properties written over its static constants
    /// (`crate::layer_pass::sample_constants`, `0x00017550`). A property
    /// that does not evaluate leaves the static constants, logged once.
    pub fn uniforms(&self, time: Option<f64>) -> PixelUniforms {
        let sampled = crate::layer_pass::sample_constants(&self.implementation, &self.properties, time, false, 0);
        let words = match &sampled {
            Ok(s) => &s.pixel_shader,
            Err(e) => {
                logging::warn_once!(
                    target: "markers",
                    "hill strip: its animated constants do not evaluate ({e:?}); drawn with the static ones"
                );
                &self.implementation.pixel_shader
            }
        };
        let (c0, c1) = PixelShaderDef::from_bytes(words)
            .map(|d| d.embedded_constants())
            .unwrap_or(([[0.0; 4]; 9], [[0.0; 4]; 9]));
        PixelUniforms { c0, c1, fog: psh::fog::Fog::OFF.uniform(), ..Default::default() }
    }
}

/// The strip's vertex stage and the fragment entry over the translated
/// combiners (`xps_program`): the combiners' colour, then the depth by the
/// target's rule ([`HillDepth`]).
pub const HILL_WGSL: &str = r#"
struct HillU {
    m: mat4x4<f32>,
    // x: 0 the clip depth, 1 the guest's W-buffer, 2 Studio's native rule;
    // y, z, w: that rule's factor, scale and bias.
    depth: vec4<f32>,
    // x: the scroll added to u; y: 1 to decode the colour from sRGB for a
    // target that encodes it.
    look: vec4<f32>,
};
@group(0) @binding(0) var<uniform> hill: HillU;
struct HillIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
};
@vertex fn vs_hill(v: HillIn) -> XboxVaryings {
    var o: XboxVaryings;
    o.position = hill.m * vec4<f32>(v.position, 1.0);
    o.d0 = v.colour;
    o.d1 = vec4<f32>(0.0);
    o.b0 = vec4<f32>(0.0);
    o.b1 = vec4<f32>(0.0);
    o.t0 = vec4<f32>(v.uv.x + hill.look.x, v.uv.y, 0.0, 1.0);
    o.t1 = vec4<f32>(0.0);
    o.t2 = vec4<f32>(0.0);
    o.t3 = vec4<f32>(0.0);
    o.fog = 1.0;
    return o;
}
struct HillOut { @location(0) colour: vec4<f32>, @builtin(frag_depth) depth: f32 };
fn hill_decoded(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((x + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}
@fragment fn fs_hill(v: XboxVaryings, @builtin(front_facing) front: bool) -> HillOut {
    let r = xps_program(XpsInputs(v.d0, v.d1, v.b0, v.b1, v.t0, v.t1, v.t2, v.t3, v.fog, front));
    if (r.kill) { discard; }
    var o: HillOut;
    o.colour = r.color;
    if (hill.look.y > 0.5) { o.colour = vec4<f32>(hill_decoded(r.color.rgb), r.color.a); }
    // The fragment's position.w is 1 / w.
    let w = 1.0 / v.position.w;
    if (hill.depth.x > 1.5) {
        o.depth = clamp(floor(v.position.w * hill.depth.y) / hill.depth.z, 0.0, 1.0);
    } else if (hill.depth.x > 0.5) {
        o.depth = floor(max(w - hill.depth.w, 0.0) * hill.depth.y) / hill.depth.z;
    } else {
        o.depth = v.position.z;
    }
    return o;
}
"#;

/// How the target stores depth, so the strip's test meets the world's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HillDepth {
    /// The clip depth.
    Clip,
    /// The guest's W-buffer (`super::markers::WDepth`): `floor((w - bias) *
    /// scale / far) / scale`.
    W { far: f32, scale: f32, bias: f32 },
    /// Studio's native rule: `floor((1 / w) * scale / far) / scale`.
    Reciprocal { far: f32, scale: f32 },
}

impl HillDepth {
    fn uniform(self) -> [f32; 4] {
        match self {
            Self::Clip => [0.0; 4],
            Self::W { far, scale, bias } => [1.0, scale / far, scale, bias],
            Self::Reciprocal { far, scale } => [2.0, scale / far, scale, 0.0],
        }
    }
}

/// One frame's draw of the strip: the view, the depth rule, the time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HillFrame {
    /// World to clip, column-major.
    pub matrix: [[f32; 4]; 4],
    pub depth: HillDepth,
    /// Seconds of the clock the strip scrolls and the shader animates by.
    pub time: Option<f64>,
    /// The target encodes sRGB: the colour is decoded first.
    pub srgb: bool,
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Uniform {
    matrix: [f32; 16],
    depth: [f32; 4],
    look: [f32; 4],
}

/// The hill's pipeline and its bitmap on one device.
pub struct HillPass {
    look: Arc<HillLook>,
    uniforms: wgpu::BindGroupLayout,
    textures: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
}

/// A frame's strip uploaded: what [`HillPrepared::draw`] needs.
pub struct HillPrepared {
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::BindGroup,
    textures: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    count: u32,
}

impl HillPass {
    /// The pipeline for `look` drawing over `color_format` and
    /// `depth_format`, a fragment passing where `compare` holds against
    /// the stored depth.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        look: Arc<HillLook>,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        compare: wgpu::CompareFunction,
    ) -> Self {
        let buffer_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let uniforms = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hill strip uniforms"),
            entries: &[
                buffer_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                buffer_entry(1, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hill strip bitmap"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let view = crate::gpu::texture(device, queue, &look.image, "hill strip bitmap");
        // The pass's sampler: address wrap along the ring, clamp up the
        // wall; linear filters and mips.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("hill strip bitmap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let textures = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hill strip bitmap"),
            layout: &texture_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hill strip"),
            source: wgpu::ShaderSource::Wgsl(look.wgsl.as_ref().into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hill strip"),
            bind_group_layouts: &[Some(&uniforms), Some(&texture_layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hill strip"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_hill"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<HillVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                // CULLMODE 0: both sides.
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(false),
                depth_compare: Some(compare),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_hill"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState { color: add, alpha: add }),
                    // COLORWRITEENABLE 0x10101: red, green and blue.
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { look, uniforms, textures, pipeline }
    }

    /// The look this pass draws.
    pub fn look(&self) -> &Arc<HillLook> {
        &self.look
    }

    /// `vertices` (a triangle list) uploaded for `frame`; none when empty.
    pub fn prepare(&self, device: &wgpu::Device, frame: &HillFrame, vertices: &[HillVertex]) -> Option<HillPrepared> {
        if vertices.is_empty() {
            return None;
        }
        let buffer = |label: &str, usage, bytes: &[u8]| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.len() as u64,
                usage,
                mapped_at_creation: true,
            });
            buffer.slice(..).get_mapped_range_mut().expect("mapped at creation").copy_from_slice(bytes);
            buffer.unmap();
            buffer
        };
        let scroll = frame.time.map_or(0.0, game_scroll);
        let uniform = Uniform {
            matrix: std::array::from_fn(|i| frame.matrix[i / 4][i % 4]),
            depth: frame.depth.uniform(),
            look: [scroll, if frame.srgb { 1.0 } else { 0.0 }, 0.0, 0.0],
        };
        let hill = buffer("hill strip uniform", wgpu::BufferUsages::UNIFORM, bytemuck::bytes_of(&uniform));
        let pixel = buffer("hill strip combiners", wgpu::BufferUsages::UNIFORM, &self.look.uniforms(frame.time).to_bytes());
        let uniforms = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hill strip uniforms"),
            layout: &self.uniforms,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: hill.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pixel.as_entire_binding() },
            ],
        });
        Some(HillPrepared {
            pipeline: self.pipeline.clone(),
            uniforms,
            textures: self.textures.clone(),
            vertices: buffer("hill strip", wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(vertices)),
            count: u32::try_from(vertices.len()).unwrap_or(u32::MAX),
        })
    }
}

/// The scroll at `seconds` (`game_markers::hill_strip::scroll`: the phase
/// of a two-second period), kept here so the renderer needs no marker
/// crate.
pub fn game_scroll(seconds: f64) -> f32 {
    (seconds.rem_euclid(2.0) / 2.0) as f32
}

impl HillPrepared {
    /// Draws the strip inside an open render pass.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniforms, &[]);
        pass.set_bind_group(1, &self.textures, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..self.count, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(pairs: &[(&str, u32)]) -> Vec<RenderStateValue> {
        pairs
            .iter()
            .map(|&(name, value)| RenderStateValue {
                state: (0..=u8::MAX).find(|&s| render_state_name(s) == Some(name)).expect(name),
                value,
            })
            .collect()
    }

    const TRACED: [(&str, u32); 7] = [
        ("ALPHABLENDENABLE", 1),
        ("SRCBLEND", 1),
        ("DESTBLEND", 1),
        ("BLENDOP", 0x8006),
        ("ZWRITEENABLE", 0),
        ("ALPHATESTENABLE", 1),
        ("ALPHAFUNC", 0x205),
    ];

    #[test]
    fn the_traced_pass_states_are_drawn_and_others_refused() {
        assert_eq!(check_states(&states(&TRACED)), Ok(()));
        let mut alpha = TRACED;
        alpha[2] = ("DESTBLEND", 0x303);
        let refused = check_states(&states(&alpha)).unwrap_err();
        assert!(refused.contains("DESTBLEND"), "{refused}");
        assert!(check_states(&[]).is_err());
    }

    #[test]
    fn the_scroll_is_the_phase_of_a_two_second_period() {
        assert_eq!(game_scroll(0.0), 0.0);
        assert_eq!(game_scroll(1.0), 0.5);
        assert_eq!(game_scroll(2.5), 0.25);
        assert_eq!(game_scroll(7.0), 0.5);
    }

    #[test]
    fn each_depth_rule_gives_its_mode_and_factors() {
        assert_eq!(HillDepth::Clip.uniform(), [0.0; 4]);
        assert_eq!(HillDepth::W { far: 100.0, scale: 200.0, bias: 0.5 }.uniform(), [1.0, 2.0, 200.0, 0.5]);
        assert_eq!(HillDepth::Reciprocal { far: 4.0, scale: 8.0 }.uniform(), [2.0, 2.0, 8.0, 0.0]);
    }
}
