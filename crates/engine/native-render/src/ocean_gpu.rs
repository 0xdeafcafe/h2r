//! The BSP ocean drawn from the map (docs/engine/render-bridge/display.md,
//! "The water end"): the ocean shader's layer-3 pass 0, implementation 0,
//! compiled as an object pass ([`crate::object_program::object_layer_pass`])
//! with the grid stream's declaration, and drawn with the frame's words
//! (`frame_scene::late::Ocean`) on the bound target.
//!
//! | Piece | Made from |
//! |---|---|
//! | vertex program | the `vrtx`'s rigid classification, its inputs the grid stream's ([`compile`]) |
//! | `c[0..18]` | the view's, from the device |
//! | animated registers | the pass's properties at the render clock under the ocean's zeroed lighting ([`OCEAN_LIGHTING`]: every function input 0) |
//! | `c[21..25]`, bump matrices of stages 1 to 3, fog colour | the definition's parameter block (`frame_scene::StructureParameters`) |
//! | `c[50..53]` | the grid's rows (`0x004c1b38`) |
//! | stages | map bitmaps; engine textures 14, 15 the rasterizer's; 19 and 20 targets `0x15` and `0x16` sampled in place, in texels of their guest size |
//! | an animated bitmap frame | every image of the stage's bitmap uploaded ([`stage_bitmaps`]); each draw binds the one its frame selects (`0x0001b230` samples the frame, `0x0001b0a0` turns it into the image, [`uniforms`]) |
//! | geometry | the grid stream's vertices and the quads as triangles on the Xbox diagonal ([`quad_triangles`]) |
//!
//! A stage, state or input the object path refuses is a load error, which
//! the draw names (`water ocean: program`); there is no other draw.
//!
//! Under Reflections Full the pass draws a second program, the same pass
//! compiled with its target-`0x15` stage marked as the water's mirror
//! ([`OceanProgram::full`], `shaders::psh::water_fresnel`): after the
//! retail combiners the mirror is blended over the colour by Schlick's
//! Fresnel term of the angle the fragment is seen at, its eye ray taken
//! from the view's rows ([`fresnel_block`]) at binding 3 of group 0
//! (docs/engine/native-render/post/graphics-options.md, "The ocean's
//! Fresnel"). Planar uses the projected mirror with retail weights.

use std::collections::HashMap;
use std::sync::Arc;

use frame_scene::StructureParameters;
use gfx::compile::PendingPipeline;
use gfx::pipeline::{ShaderId, ShaderProgram};
use gfx::vertex::OwnedVertexBufferLayout;
use shaders::psh::PixelUniforms;
use shaders::vsh::VertexUniforms;
use tags_material::{Material, ResolvedImplementation, TextureSource};
use tags::shader::AnimatedProperty;

use crate::gpu::{Image, texture};
use crate::look::Stage;
use crate::object_program::{ObjectPass, VIEW_TEXTURE, animated_blocks_with, object_layer_pass};
use crate::object_program_gpu::{attributes, input_fetch, texaccum_scale, with_structure_parameters};
use crate::object_streams::{Element, SLOT, StreamData, StreamElement, declaration, gather, registers};
use crate::program::{MODEL_ROWS, ViewInputs, bias_signed, described_pipeline, frame_pixel, frame_vertex, sampler_descriptor, uniform_entry};

/// The shader layer the ocean draws.
pub const OCEAN_LAYER: usize = 3;
/// The engine textures of the reflection (target `0x15`) and the
/// refraction, the scene copy `0x0003bea0` makes (target `0x16`).
pub const REFLECTION_TEXTURE: u8 = 19;
pub const REFRACTION_TEXTURE: u8 = 20;

/// The shader id the ocean's pipeline reports.
const OCEAN_PROGRAM: ShaderId = ShaderId(u32::MAX - 7);

/// The game target engine texture `id` names when an ocean stage samples
/// it in place: 19 and 20 only (`crate::screen_look::engine_texture`).
pub fn sampled_target(id: u8) -> Option<u8> {
    match (id, crate::screen_look::engine_texture(id)) {
        (REFLECTION_TEXTURE | REFRACTION_TEXTURE, crate::screen_look::EngineTexture::Target(t)) => u8::try_from(t).ok(),
        _ => None,
    }
}

/// What the load gives the compile: the ocean shader's material and
/// animated properties, the globals' rasterizer bitmap (engine textures
/// 14 and 15), and the pass's `vrtx` rigid classification (microcode and
/// input semantics).
pub struct OceanSource<'a> {
    pub material: &'a Material,
    pub properties: &'a [AnimatedProperty],
    pub rasterizer: Option<map::TagId>,
    pub microcode: &'a [u8],
    pub semantics: &'a [u16],
}

/// The ocean's pass compiled for its grid stream.
#[derive(Clone, Debug)]
pub struct OceanProgram {
    pub pass: ObjectPass,
    /// Per stage, the game target it samples in place (`ObjectPass::view`
    /// marks the same stages).
    pub targets: [Option<u8>; 4],
    /// The grid stream's declaration for the program's inputs.
    pub declaration: Vec<Element>,
    /// Bytes per grid vertex in the guest's stream.
    pub stride: usize,
    /// The pass compiled with its reflection stage (engine texture 19,
    /// target `0x15`) weighed by the angle it is seen at, which
    /// Reflections Full draws (`shaders::psh::PixelOptions::water_fresnel`);
    /// `None` for a pass with no reflection stage. Its animation, stages
    /// and states are [`Self::pass`]'s.
    pub full: Option<ObjectPass>,
}

impl OceanProgram {
    /// The targets the pass samples ([`sampled_targets`]).
    pub fn sampled(&self) -> Vec<u8> {
        sampled_targets(&self.targets)
    }
}

/// The targets of `targets`, in stage order, each once: the order of the
/// sampled levels a recording is handed.
pub fn sampled_targets(targets: &[Option<u8>; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    for &t in targets.iter().flatten() {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// `imp` with its engine stages as the object path takes them: 19 and 20
/// a view stage whose target is kept in the second value, 14 and 15 the
/// rasterizer bitmap's images 0 and 1. Any other engine id is an error
/// naming its stage.
pub fn supplied(imp: &ResolvedImplementation, rasterizer: Option<map::TagId>) -> Result<(ResolvedImplementation, [Option<u8>; 4]), String> {
    let mut out = imp.clone();
    let mut targets = [None; 4];
    for (n, t) in out.textures.iter_mut().enumerate() {
        let Some(t) = t else { continue };
        let TextureSource::Engine(id) = t.source else { continue };
        if let Some(target) = sampled_target(id) {
            targets[n] = Some(target);
            t.source = TextureSource::Engine(VIEW_TEXTURE);
        } else if let (14 | 15, Some(bitmap)) = (id, rasterizer) {
            t.source = TextureSource::Bitmap { bitmap, image: crate::look::rasterizer_image(id), lod_offset: 0.0 };
        } else {
            return Err(format!("stage {n} binds engine texture {id}, which the ocean does not supply"));
        }
    }
    Ok((out, targets))
}

/// Bytes per vertex of a stream of format `stream`.
pub fn stride(stream: &[StreamElement]) -> usize {
    stream
        .iter()
        .map(|e| match *e {
            StreamElement::Skip(n) => usize::from(n),
            StreamElement::Attribute { format, .. } => format.size(),
        })
        .sum()
}

/// The ocean's layer-3 pass 0 and its implementation 0, or why not: what
/// the load reads the vertex shader and bitmaps of, and [`compile`] takes.
pub fn implementation(material: &Material) -> Result<(&tags_material::ResolvedPass, &ResolvedImplementation), String> {
    let layer = material
        .layers
        .iter()
        .find(|l| l.lod == 0 && l.layer == OCEAN_LAYER)
        .ok_or("no layer 3 at the first level of detail")?;
    let pass = layer.passes.first().ok_or("no pass 0 in layer 3")?;
    let imp = pass.implementations.first().ok_or("layer 3 pass 0 has no implementation")?;
    Ok((pass, imp))
}

/// The ocean's layer-3 pass 0, implementation 0, compiled for a grid
/// stream of format `stream`, or why not.
pub fn compile(src: &OceanSource<'_>, stream: &[StreamElement]) -> Result<OceanProgram, String> {
    let (pass, imp) = implementation(src.material)?;
    let mirror = reflection_stages(imp);
    let (imp, targets) = supplied(imp, src.rasterizer)?;
    let declaration = declaration(src.semantics, &[stream.to_vec()]);
    let compiled = object_layer_pass(pass.pass, &imp, src.properties, src.microcode, registers(&declaration), input_fetch(&declaration))?;
    for n in 0..4 {
        if compiled.normalization[n] || compiled.texaccum[n] || compiled.scene_copy[n] || compiled.camera[n] {
            return Err(format!("stage {n} binds an engine texture the ocean does not supply"));
        }
    }
    let full = if mirror == 0 {
        None
    } else {
        let _fresnel = crate::program::water_fresnel_scope(mirror);
        let full = object_layer_pass(pass.pass, &imp, src.properties, src.microcode, registers(&declaration), input_fetch(&declaration))
            .map_err(|why| format!("the Reflections Full program: {why}"))?;
        Some(full)
    };
    Ok(OceanProgram { pass: compiled, targets, declaration, stride: stride(stream), full })
}

/// The stages of `imp` that bind the reflection, engine texture
/// [`REFLECTION_TEXTURE`] (target `0x15`), as a mask (bit `n` for stage
/// `n`): the stages Reflections Full weighs as the water's mirror.
pub fn reflection_stages(imp: &ResolvedImplementation) -> u8 {
    (0..4)
        .filter(|&n| matches!(&imp.textures[n], Some(t) if t.source == TextureSource::Engine(REFLECTION_TEXTURE)))
        .fold(0, |m, n| m | (1 << n))
}

/// The Fresnel block of Reflections Full's program
/// (`shaders::psh::water_fresnel`) for a draw under `view`: the rows
/// taking a target pixel to the world direction of the eye ray through
/// it, from the view's clip rows `c[0]`, `c[1]`, `c[3]` and viewport
/// constants `c[10]`, `c[11]`, at the target's guest and host sizes. A
/// view whose rows make no camera gives the block that keeps the retail
/// colour.
pub fn fresnel_block(view: &ViewInputs) -> shaders::psh::water_fresnel::Block {
    let c = &view.constants;
    let eye = shaders::psh::water_fresnel::eye_rows(c[0], c[1], c[3], c[10], c[11], view.guest_size, view.size);
    let mut block = shaders::psh::water_fresnel::Block::water(eye);
    if block.on {
        // Undo the main view's viewport, including split-screen origin.
        // Target 0x15 uses the full reflected window for each eye.
        for (i, (guest, host)) in [(view.guest_size.0, view.size.0), (view.guest_size.1, view.size.1)].into_iter().enumerate() {
            let span = 2.0 * c[10][i].abs();
            block.uv[i] = guest as f32 / host as f32 / span;
            block.uv[i + 2] = 0.5 - (c[11][i] - crate::program::PIXEL_CENTRE) / span;
        }
    }
    block
}

/// One draw's inputs.
#[derive(Clone, Copy, Debug)]
pub struct OceanInputs<'a> {
    pub view: ViewInputs,
    /// `c[50..53]`, the grid's rows.
    pub rows: [[f32; 4]; 3],
    pub structure: &'a StructureParameters,
    /// The render clock, for an animated pass.
    pub time: Option<f64>,
    /// Per stage that samples a target, the target's guest size.
    pub target_sizes: [Option<(u32, u32)>; 4],
}

/// The lighting record the ocean draws with (Code): before its shader
/// begin the ocean zeroes the 30 words at `0x004c1a90`
/// (`0x0003c545..0x0003c551`) and makes them the current lighting
/// `[0x00485a58]` (`0x0003c553`, `0x0001bd50`). Its callback `+4` is 0, so
/// `0x0001b230` skips both provider calls (`0x0001b24e..0x0001b257`): every
/// animated property's function input and range input read 0, and a
/// game-time one's `x` is the render clock over its period
/// (`0x0001b279..0x0001b2a4`).
pub const OCEAN_LIGHTING: u32 = 0x004c_1a90;

/// What [`OCEAN_LIGHTING`] answers `0x0001b230` for any function: 0.
pub fn ocean_input(_name: u32) -> Option<f32> {
    Some(0.0)
}

/// The vertex and pixel blocks of one draw, as retail's sequence from
/// the lighting to the quads sets them (`0x0003c545..0x0003c598`): the
/// pass's registers sampled at the render clock with the ocean's zeroed
/// lighting ([`OCEAN_LIGHTING`]; the shader begin `0x0001bbf0`, its
/// `0x00017550`), the view's, the grid rows `c[50..53]` (`0x000151c0`
/// over `0x004c1b38`, `0x0003c529`), the parameter block's constants,
/// bump matrices and fog colour (`0x0003bf00`: `0x0003c650`,
/// `0x0003d000`), and the target stages' texel scale. Third, per stage
/// an animated bitmap frame reaches, the image it binds this draw: the
/// slot's frame `0x0001b230` samples under the same lighting, which the
/// texture binding copies to the stage (`0x00018afb`) and `0x0001b0a0`
/// wraps by the bitmap's image count ([`crate::layer_pass::frame_image`]).
pub fn uniforms(p: &OceanProgram, i: &OceanInputs<'_>) -> Result<(VertexUniforms, PixelUniforms, [Option<u32>; 4]), String> {
    let lighting: crate::layer_pass::ObjectInputs<'_> = &ocean_input;
    let (vertex, pixel, images) = animated_blocks_with(&p.pass, i.time, Some(lighting))?;
    let mut vertex = frame_vertex(&vertex, &i.view);
    vertex.constants[MODEL_ROWS..MODEL_ROWS + 3].copy_from_slice(&i.rows);
    let mut pixel = frame_pixel(&pixel, &i.view);
    with_structure_parameters(&p.pass, Some(i.structure), &mut vertex, &mut pixel)?;
    pixel.fog_color = shaders::psh::argb(i.structure.fog_colour);
    for (n, target) in p.targets.iter().enumerate() {
        if target.is_some() {
            let size = i.target_sizes[n].ok_or_else(|| format!("stage {n}'s target has no size"))?;
            let mut one = [false; 4];
            one[n] = true;
            texaccum_scale(&mut pixel, one, size);
        }
    }
    Ok((vertex, pixel, images))
}

/// Which of stage `n`'s uploaded images a draw binds: the one its
/// animated frame selects (`image`), else its compiled image, the only
/// one held (`loaded` the images the set holds for the stage).
pub fn bound_image(n: usize, image: Option<u32>, loaded: usize) -> Result<usize, String> {
    let at = image.map_or(0, |i| i as usize);
    if at < loaded {
        Ok(at)
    } else {
        Err(format!("stage {n}'s frame image {at} is not among its {loaded} uploaded"))
    }
}

/// Every bitmap image the ocean's set uploads for `imp` (as [`supplied`]
/// gives it), with its stage: a stage's compiled image, or for a stage an
/// animated bitmap frame reaches ([`crate::layer_pass::frame_counts`])
/// each of its bitmap's images in order, which a draw picks from as
/// `0x0001b0a0` binds the frame's image. A frame stage with no images or
/// more than [`crate::object_program_gpu::MAX_FRAME_IMAGES`] is an error
/// naming it.
pub fn stage_bitmaps(imp: &ResolvedImplementation) -> Result<Vec<(usize, Stage)>, String> {
    let counts = crate::layer_pass::frame_counts(imp);
    let mut out = Vec::new();
    for (n, t) in imp.textures.iter().enumerate() {
        let Some(TextureSource::Bitmap { bitmap, image, .. }) = t.as_ref().map(|t| t.source) else { continue };
        match counts[n] {
            None => out.push((n, Stage::Bitmap { bitmap, image })),
            Some(count) => {
                frame_count(n, count)?;
                out.extend((0..count).map(|i| (n, Stage::Bitmap { bitmap, image: i })));
            }
        }
    }
    Ok(out)
}

/// `count`, the images of stage `n`'s animated frame, or why the set
/// cannot hold them.
fn frame_count(n: usize, count: u32) -> Result<u32, String> {
    use crate::object_program_gpu::MAX_FRAME_IMAGES;
    match count {
        0 => Err(format!("stage {n}'s animated frame wraps a slot with no instance bitmap")),
        c if c > MAX_FRAME_IMAGES => Err(format!("stage {n}'s animated frame wraps {c} images, above {MAX_FRAME_IMAGES}")),
        c => Ok(c),
    }
}

/// The quads as triangles on the Xbox quad's diagonal: `[a, b, c, d]` as
/// `a b c` and `a c d`, corners in the guest's order.
pub fn quad_triangles(quads: &[[u16; 4]]) -> Vec<u32> {
    quads.iter().flat_map(|&[a, b, c, d]| [a, b, c, a, c, d].map(u32::from)).collect()
}

/// The vertices the quads reach: one past the highest index.
pub fn vertex_count(quads: &[[u16; 4]]) -> usize {
    quads.iter().flatten().max().map_or(0, |&i| usize::from(i) + 1)
}

/// The grid as the GPU takes it: per vertex, per declared register, a
/// [`SLOT`] of the guest's bytes; and the triangle indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OceanGrid {
    /// What the bytes were read from (the stream's vertex address and the
    /// quads' hash): a set uploads a grid of a new key again.
    pub key: u64,
    pub vertices: Vec<[u8; SLOT]>,
    pub indices: Vec<u32>,
}

/// The grid of `quads` over the stream's `bytes` (from its first vertex),
/// `p`'s declaration and stride.
pub fn grid(p: &OceanProgram, bytes: &[u8], quads: &[[u16; 4]], key: u64) -> Result<OceanGrid, String> {
    grid_of(&p.declaration, p.stride, bytes, quads, key)
}

fn grid_of(declaration: &[Element], stride: usize, bytes: &[u8], quads: &[[u16; 4]], key: u64) -> Result<OceanGrid, String> {
    let vertices = gather(declaration, &[Some(StreamData { bytes, stride })], vertex_count(quads))?;
    Ok(OceanGrid { key, vertices, indices: quad_triangles(quads) })
}

/// What the ocean draws into: the frame's attachments, and
/// `sampled` holding the targets in [`OceanProgram::sampled`]'s order.
pub struct OceanTarget<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub uploads: &'a gfx::ring::SubmissionUploads,
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub color: &'a wgpu::TextureView,
    pub color_format: wgpu::TextureFormat,
    pub depth: &'a wgpu::TextureView,
    pub depth_format: wgpu::TextureFormat,
    pub viewport: [f32; 4],
    pub guest_size: (u32, u32),
    pub size: (u32, u32),
    pub z_scale: f32,
    pub sampled: &'a [Option<gfx::external::SampledLevel>],
}

/// One draw as a recording takes it.
pub struct OceanDraw<'a> {
    /// The view's `c[0..18]` and W clip.
    pub view: [[f32; 4]; crate::program::VIEW_CONSTANTS],
    pub w_clip: Option<([f32; 2], bool)>,
    pub rows: [[f32; 4]; 3],
    pub structure: &'a StructureParameters,
    pub time: Option<f64>,
    pub grid: &'a OceanGrid,
    /// Per target in [`OceanProgram::sampled`]'s order, its guest size.
    pub target_sizes: &'a [(u32, u32)],
    /// The Reflections row is Full: the draw takes
    /// [`OceanProgram::full`] where the pass has it.
    pub fresnel: bool,
    /// Planar uses the projected mirror with the original combiner weights.
    pub planar: bool,
}

/// One program of the set: its pipelines per attachment formats and its
/// group 0.
struct Variant {
    pipelines: crate::pipelines::Pipelines,
    pending: HashMap<(wgpu::TextureFormat, wgpu::TextureFormat), Arc<PendingPipeline>>,
    uniforms: wgpu::BindGroup,
}

/// The ocean on the GPU: its pipeline per attachment formats, uniform
/// buffers, the bitmap stages, and the grid last uploaded.
pub struct OceanSet {
    program: Arc<OceanProgram>,
    /// The unmodified retail program.
    retail: Variant,
    /// The projected mirror program ([`OceanProgram::full`]) and its Fresnel block
    /// at binding 3.
    full: Option<(Variant, wgpu::Buffer)>,
    vertices: OwnedVertexBufferLayout,
    textures_layout: wgpu::BindGroupLayout,
    vertex_buffer: wgpu::Buffer,
    pixel_buffer: wgpu::Buffer,
    samplers: [wgpu::Sampler; 4],
    /// Per bitmap stage, its compiled image, or every image of its bitmap
    /// when an animated frame reaches it ([`stage_bitmaps`]).
    stage_views: [Vec<wgpu::TextureView>; 4],
    grid: Option<(u64, wgpu::Buffer, wgpu::Buffer, u32)>,
}

impl OceanSet {
    /// Uploads `program`: `stage_image` decodes a bitmap stage's image
    /// (each image of its bitmap for a stage an animated frame reaches).
    /// An error names a stage with no image, or a program that does not
    /// validate.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: Arc<OceanProgram>,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
    ) -> Result<Self, String> {
        let p = &program.pass.program;
        let counts = program.pass.animation.as_ref().map_or([None; 4], |a| a.frame_counts());
        let mut stage_views: [Vec<wgpu::TextureView>; 4] = Default::default();
        for (n, &stage) in p.stages.iter().enumerate() {
            if p.dims[n].is_none() || program.targets[n].is_some() {
                continue;
            }
            match stage {
                Stage::Bitmap { bitmap, .. } => {
                    let images: Vec<Stage> = match counts[n] {
                        None => vec![stage],
                        Some(count) => (0..frame_count(n, count)?).map(|image| Stage::Bitmap { bitmap, image }).collect(),
                    };
                    for s in images {
                        let Stage::Bitmap { image: i, .. } = s else { continue };
                        let mut image = stage_image(s).ok_or_else(|| format!("stage {n}'s bitmap image {i} did not decode"))?;
                        bias_signed(&mut image, p.signed[n]);
                        stage_views[n].push(texture(device, queue, &image, "native ocean stage"));
                    }
                }
                other => return Err(format!("stage {n} samples {other:?}, which the ocean does not supply")),
            }
        }
        let uniforms_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native ocean uniforms"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT), uniform_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let fresnel_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native ocean uniforms (Fresnel)"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                uniform_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
                uniform_entry(shaders::psh::water_fresnel::BINDING, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let mut entries = Vec::new();
        for (n, dim) in p.dims.iter().enumerate() {
            let Some(dim) = *dim else { continue };
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 2 * n as u32,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: crate::program::peek_dimension(&p.pixel_options, n, crate::light_gpu::view_dimension(dim)),
                    multisampled: false,
                },
                count: None,
            });
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 2 * n as u32 + 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
        }
        let textures_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native ocean textures"),
            entries: &entries,
        });
        let shader = |wgsl: &str, uniforms: &wgpu::BindGroupLayout| -> Option<ShaderProgram> {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("native ocean program"),
                bind_group_layouts: &[Some(uniforms), Some(&textures_layout)],
                immediate_size: 0,
            });
            let module = gfx::program::validated_resource(device, || {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("native ocean program"),
                    source: wgpu::ShaderSource::Wgsl(wgsl.into()),
                })
            })?;
            Some(ShaderProgram { module, layout, vs_entry: "vs_main".into(), fs_entry: "fs_main".into() })
        };
        let retail_shader = shader(&p.wgsl, &uniforms_layout).ok_or("the ocean program does not validate")?;
        let buffer = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let vertex_buffer = buffer("native ocean vertex", VertexUniforms::SIZE);
        let pixel_buffer = buffer("native ocean pixel", PixelUniforms::SIZE);
        let uniforms = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("native ocean uniforms"),
            layout: &uniforms_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: vertex_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pixel_buffer.as_entire_binding() },
            ],
        });
        let retail = Variant {
            pipelines: crate::pipelines::Pipelines::new(device, &p.wgsl, retail_shader, "native ocean program"),
            pending: HashMap::new(),
            uniforms,
        };
        let full = match &program.full {
            None => None,
            Some(full) => {
                let wgsl = &full.program.wgsl;
                let shader = shader(wgsl, &fresnel_layout).ok_or("the ocean's Reflections Full program does not validate")?;
                let block = buffer("native ocean Fresnel", shaders::psh::water_fresnel::Block::SIZE);
                let uniforms = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("native ocean uniforms (Fresnel)"),
                    layout: &fresnel_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: vertex_buffer.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: pixel_buffer.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: shaders::psh::water_fresnel::BINDING, resource: block.as_entire_binding() },
                    ],
                });
                let pipelines = crate::pipelines::Pipelines::new(device, wgsl, shader, "native ocean program (Fresnel)");
                Some((Variant { pipelines, pending: HashMap::new(), uniforms }, block))
            }
        };
        let samplers = std::array::from_fn(|n| device.create_sampler(&sampler_descriptor(p.samplers[n].as_ref())));
        let registers: Vec<u8> = program.declaration.iter().map(|e| e.register).collect();
        let formats: Vec<_> = program.declaration.iter().map(|e| e.format).collect();
        let vertices = OwnedVertexBufferLayout {
            stride: (SLOT * program.declaration.len()) as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: attributes(&registers, &formats),
        };
        Ok(Self {
            program,
            retail,
            full,
            vertices,
            textures_layout,
            vertex_buffer,
            pixel_buffer,
            samplers,
            stage_views,
            grid: None,
        })
    }

    /// Whether this set holds `program`.
    pub fn holds(&self, program: &Arc<OceanProgram>) -> bool {
        Arc::ptr_eq(&self.program, program)
    }

    /// The pipeline for `color` and `depth` of the retail program, or of
    /// Reflections Full's where `full` and the pass has one, and its
    /// group 0.
    fn pipeline(&mut self, device: &wgpu::Device, full: bool, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Result<(wgpu::RenderPipeline, wgpu::BindGroup), &'static str> {
        let state = self.program.pass.program.state.as_ref();
        let variant = match &mut self.full {
            Some((variant, _)) if full => variant,
            _ => &mut self.retail,
        };
        let (pipelines, vertices) = (&variant.pipelines, &self.vertices);
        let pending = variant.pending.entry((color, depth)).or_insert_with(|| {
            let mut key = described_pipeline(OCEAN_PROGRAM, color, depth, state, None, wgpu::StencilState::default());
            key.vertex_buffers.push(vertices.clone());
            pipelines.request(device, &key)
        });
        let pipeline = pending.get().clone().ok_or("pipeline")?;
        Ok((pipeline, variant.uniforms.clone()))
    }

    fn upload_grid(&mut self, device: &wgpu::Device, grid: &OceanGrid) {
        if self.grid.as_ref().is_some_and(|(key, ..)| *key == grid.key) {
            return;
        }
        use wgpu::util::DeviceExt;
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("native ocean grid"),
            contents: grid.vertices.as_flattened(),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let bytes: Vec<u8> = grid.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("native ocean grid indices"),
            contents: &bytes,
            usage: wgpu::BufferUsages::INDEX,
        });
        self.grid = Some((grid.key, vertices, indices, grid.indices.len() as u32));
    }

    /// Records the draw on `t`'s attachments: its uniforms staged in the
    /// recording's uploads, then one render pass that loads both.
    /// `t.sampled` holds the targets in [`OceanProgram::sampled`]'s order.
    /// The answer is the program it drew with ([`OceanChoice`]); a change
    /// of program is logged once ([`OceanChoice::log_change`]).
    pub fn record(&mut self, t: &mut OceanTarget<'_>, draw: &OceanDraw<'_>) -> Result<OceanChoice, String> {
        let sampled = self.program.sampled();
        if t.sampled.len() != sampled.len() || draw.target_sizes.len() != sampled.len() {
            return Err("target".into());
        }
        let mut views: Vec<(usize, wgpu::TextureView)> = Vec::new();
        let mut sizes = [None; 4];
        let mut bitmap_stages = Vec::new();
        for (n, target) in self.program.targets.iter().enumerate() {
            let Some(target) = target else {
                if !self.stage_views[n].is_empty() {
                    bitmap_stages.push(n);
                }
                continue;
            };
            let at = sampled.iter().position(|s| s == target).ok_or("target")?;
            let level = t.sampled[at].as_ref().ok_or("target")?;
            let texture = level.view.texture();
            if texture == t.color.texture() || texture == t.depth.texture() {
                return Err("target".into());
            }
            views.push((n, level.layers.clone()));
            sizes[n] = Some(draw.target_sizes[at]);
        }
        let view = ViewInputs {
            constants: draw.view,
            guest_size: t.guest_size,
            size: t.size,
            z_scale: t.z_scale,
            eye_view: false,
            w_clip: draw.w_clip,
        };
        let inputs = OceanInputs { view, rows: draw.rows, structure: draw.structure, time: draw.time, target_sizes: sizes };
        let (vertex, pixel, images) = uniforms(&self.program, &inputs).map_err(|why| format!("uniforms: {why}"))?;
        for n in bitmap_stages {
            let at = bound_image(n, images[n], self.stage_views[n].len()).map_err(|why| format!("uniforms: {why}"))?;
            views.push((n, self.stage_views[n][at].clone()));
        }
        // Reflections Full: the mirror weighed by the angle it is seen at.
        let choice = OceanChoice::of(draw.fresnel, self.full.is_some());
        let full = choice == OceanChoice::Fresnel || (draw.planar && self.full.is_some());
        let (pipeline, uniforms) = self.pipeline(t.device, full, t.color_format, t.depth_format)?;
        self.upload_grid(t.device, draw.grid);
        let mut entries = Vec::new();
        for (n, v) in &views {
            entries.push(wgpu::BindGroupEntry { binding: 2 * *n as u32, resource: wgpu::BindingResource::TextureView(v) });
            entries.push(wgpu::BindGroupEntry { binding: 2 * *n as u32 + 1, resource: wgpu::BindingResource::Sampler(&self.samplers[*n]) });
        }
        let textures = gfx::program::validated_resource(t.device, || {
            t.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("native ocean textures"), layout: &self.textures_layout, entries: &entries })
        })
        .ok_or("textures")?;
        {
            let mut uploads = gfx::ring::EncoderUploads { device: t.device, queue: t.queue, arena: t.uploads, encoder: t.encoder };
            uploads.write(&self.vertex_buffer, 0, &vertex.to_bytes());
            uploads.write(&self.pixel_buffer, 0, &pixel.to_bytes());
            if let Some((_, block)) = self.full.as_ref().filter(|_| full) {
                let mut rows = fresnel_block(&inputs.view);
                rows.on &= draw.fresnel;
                uploads.write(block, 0, &rows.to_bytes());
            }
        }
        let (_, vertices, indices, count) = self.grid.as_ref().ok_or("grid")?;
        let stencil = t.depth_format.has_stencil_aspect();
        let mut pass = t.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native ocean"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: t.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: t.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                stencil_ops: stencil.then_some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
            }),
            timestamp_writes: gfx::timing::pass_stamps("native ocean").render(),
            ..Default::default()
        });
        let [x, y, w, h] = t.viewport;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &uniforms, &[]);
        pass.set_bind_group(1, &textures, &[]);
        if let Some(state) = &self.program.pass.program.state {
            pass.set_blend_constant(state.blend_constant);
        }
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..*count, 0, 0..1);
        drop(pass);
        choice.log_change();
        Ok(choice)
    }
}

/// The program an ocean draw records with: `render.stats`' `water.drawn`
/// counts each frame under [`Self::drawn_key`], and a change is logged
/// once (docs/engine/native-render/post/graphics-options.md, "The
/// ocean's Fresnel").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OceanChoice {
    /// Retail or Planar: the original combiner weights.
    Retail,
    /// Full: the mirror weighed by the angle it is seen at
    /// ([`OceanProgram::full`]).
    Fresnel,
    /// Full, but the pass has no reflection stage to weigh: the retail
    /// program.
    FresnelWithoutMirror,
}

/// The choice last logged ([`OceanChoice::log_change`]); `u8::MAX` before
/// the first draw.
static LOGGED_CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);

impl OceanChoice {
    /// The program a draw takes when the Reflections row is Full
    /// (`full_reflections`) and the pass has (`has_full`) or has not a
    /// Fresnel program.
    pub fn of(full_reflections: bool, has_full: bool) -> Self {
        match (full_reflections, has_full) {
            (false, _) => Self::Retail,
            (true, true) => Self::Fresnel,
            (true, false) => Self::FresnelWithoutMirror,
        }
    }

    /// Its `water.drawn` count in `render.stats`.
    pub fn drawn_key(self) -> &'static str {
        match self {
            Self::Retail => "oceans_retail",
            Self::Fresnel => "oceans_fresnel",
            Self::FresnelWithoutMirror => "oceans_fresnel_no_mirror",
        }
    }

    /// The log line's words.
    pub fn note(self) -> &'static str {
        match self {
            Self::Retail => "Fresnel ocean off: retail weights (Reflections Retail or Planar)",
            Self::Fresnel => "Fresnel ocean on: the mirror weighed by the angle it is seen at (Reflections Full)",
            Self::FresnelWithoutMirror => "Fresnel ocean off: Reflections Full, but the pass has no stage on target 0x15; the retail program",
        }
    }

    /// Whether `self` differs from the choice `last` holds, which then
    /// holds `self`.
    fn changed(self, last: &std::sync::atomic::AtomicU8) -> bool {
        last.swap(self as u8, std::sync::atomic::Ordering::Relaxed) != self as u8
    }

    /// Logs the choice when it differs from the one last logged: once per
    /// program choice, and again at each change of the row.
    pub fn log_change(self) {
        if self.changed(&LOGGED_CHOICE) {
            logging::info!(target: "native_ocean", "ocean program: {}", self.note());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object_streams::Attribute;
    use tags_material::StageTexture;

    fn stage(source: TextureSource) -> Option<StageTexture> {
        Some(StageTexture { source, size: None, stage_size: None })
    }

    #[test]
    fn engine_textures_19_and_20_are_targets_0x15_and_0x16() {
        assert_eq!(sampled_target(REFLECTION_TEXTURE), Some(0x15));
        assert_eq!(sampled_target(REFRACTION_TEXTURE), Some(0x16));
        for id in [0, 1, 3, 5, 14, 17, 21, 24] {
            assert_eq!(sampled_target(id), None, "{id}");
        }
    }

    #[test]
    fn the_grid_quads_keep_corners_and_diagonal() {
        let quads = [[3, 6, 7, 4], [0, 0, 1, 2]];
        assert_eq!(quad_triangles(&quads), [3, 6, 7, 3, 7, 4, 0, 0, 1, 0, 1, 2]);
        assert_eq!(vertex_count(&quads), 8);
        assert_eq!(vertex_count(&[]), 0);
    }

    #[test]
    fn a_stream_stride_counts_attributes_and_skips() {
        let stream = [
            StreamElement::Attribute { semantic: 0, format: Attribute::Float(3) },
            StreamElement::Skip(4),
            StreamElement::Attribute { semantic: 5, format: Attribute::Float(2) },
        ];
        assert_eq!(stride(&stream), 12 + 4 + 8);
    }

    #[test]
    fn the_grid_gathers_the_declared_registers_per_vertex() {
        let stream = [StreamElement::Skip(4), StreamElement::Attribute { semantic: 0, format: Attribute::Float(1) }];
        let decl = declaration(&[0], &[stream.to_vec()]);
        let bytes: Vec<u8> = (0u8..24).collect();
        let g = grid_of(&decl, stride(&stream), &bytes, &[[0, 1, 2, 2]], 7).unwrap();
        assert_eq!((g.key, g.vertices.len()), (7, 3));
        assert_eq!(&g.vertices[1][..4], &[12, 13, 14, 15]);
        assert_eq!(g.indices, [0, 1, 2, 0, 2, 2]);
        assert!(grid_of(&decl, stride(&stream), &bytes[..20], &[[0, 1, 2, 2]], 7).is_err(), "past the stream");
    }

    #[test]
    fn an_unsupplied_stage_is_named() {
        let mut imp = crate::engine_states::tests::implementation(Vec::new(), 4);
        imp.textures[2] = stage(TextureSource::Engine(5));
        let err = supplied(&imp, None).unwrap_err();
        assert!(err.contains("stage 2") && err.contains("engine texture 5"), "{err}");
        imp.textures[2] = stage(TextureSource::Engine(14));
        assert!(supplied(&imp, None).is_err(), "no rasterizer bitmap");
        let (out, targets) = supplied(&imp, Some(map::TagId(9))).unwrap();
        assert_eq!(targets, [None; 4]);
        assert!(matches!(out.textures[2].as_ref().unwrap().source, TextureSource::Bitmap { bitmap: map::TagId(9), .. }));
    }

    #[test]
    fn the_reflection_and_refraction_stages_keep_their_targets() {
        let mut imp = crate::engine_states::tests::implementation(Vec::new(), 4);
        imp.textures[1] = stage(TextureSource::Engine(REFRACTION_TEXTURE));
        imp.textures[3] = stage(TextureSource::Engine(REFLECTION_TEXTURE));
        let (out, targets) = supplied(&imp, None).unwrap();
        assert_eq!(targets, [None, Some(0x16), None, Some(0x15)]);
        for n in [1, 3] {
            assert_eq!(out.textures[n].as_ref().unwrap().source, TextureSource::Engine(VIEW_TEXTURE));
        }
        assert_eq!(sampled_targets(&targets), [0x16, 0x15]);
        assert_eq!(sampled_targets(&[Some(0x15), None, Some(0x15), None]), [0x15]);
    }

    fn ocean_of(pass: ObjectPass) -> OceanProgram {
        OceanProgram { pass, targets: [None; 4], declaration: Vec::new(), stride: 0, full: None }
    }

    const STRUCTURE: StructureParameters =
        StructureParameters { bump_env: [[0; 4]; 3], constants: [[0; 4]; 5], fog_colour: 0x0011_2233, scratch: [0; 13] };
    const ROWS: [[f32; 4]; 3] = [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [9.0, 10.0, 11.0, 12.0]];

    fn inputs(time: Option<f64>) -> OceanInputs<'static> {
        let view = ViewInputs {
            constants: [[0.0; 4]; crate::program::VIEW_CONSTANTS],
            guest_size: (640, 480),
            size: (640, 480),
            z_scale: 1.0,
            eye_view: false,
            w_clip: None,
        };
        OceanInputs { view, rows: ROWS, structure: &STRUCTURE, time, target_sizes: [None; 4] }
    }

    /// Retail draws the ocean with the zeroed lighting `0x004c1a90`
    /// (`0x0003c545..0x0003c558`): a property an object function drives
    /// reads 0 there, where no lighting refuses it; the rows land at
    /// `c[50..53]`.
    #[test]
    fn an_object_function_driven_property_reads_the_zeroed_lighting() {
        const NAME: u32 = 0x0300_0123;
        let p = ocean_of(crate::object_program::tests::driven_pass(NAME));
        let e = crate::object_program::animated_blocks(&p.pass, Some(1.0), None).unwrap_err();
        assert!(e.contains("object_animation"), "no lighting refuses: {e}");
        let (vertex, ..) = uniforms(&p, &inputs(Some(1.0))).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(vertex.constants[23][2], 0.0, "the function reads 0: the bottom of 0..2");
        assert_eq!(vertex.constants[crate::program::MODEL_ROWS..crate::program::MODEL_ROWS + 3], ROWS);
    }

    /// A game-time property still reads the render clock under the zeroed
    /// lighting (`0x0001b279..0x0001b2a4`); no clock is named.
    #[test]
    fn a_game_time_property_reads_the_clock() {
        let p = ocean_of(crate::object_program::tests::driven_pass(0));
        let (vertex, ..) = uniforms(&p, &inputs(Some(11.0))).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(vertex.constants[23][2], 1.5, "11 s over 4 s: 0.75 of 0..2");
        assert!(uniforms(&p, &inputs(None)).unwrap_err().contains("time"));
    }

    /// Each draw binds the image its clock's frame selects under the
    /// zeroed lighting (`0x0001b230`, then `0x0001b0a0`): the frame runs
    /// 0..8 over 4 s, wrapped by the bitmap's 3 images.
    #[test]
    fn an_animated_frame_selects_its_image_per_draw() {
        let p = ocean_of(crate::object_program::tests::frame_pass(3));
        for (time, image) in [(0.0, 0), (1.0, 2), (2.0, 1), (3.5, 1)] {
            let (.., images) = uniforms(&p, &inputs(Some(time))).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(images, [Some(image), None, None, None], "{time} s");
            assert_eq!(bound_image(0, images[0], 3), Ok(image as usize));
        }
        let e = uniforms(&ocean_of(crate::object_program::tests::frame_pass(0)), &inputs(Some(1.0))).unwrap_err();
        assert!(e.contains("default texture"), "{e}");
    }

    /// A stage with no animated frame binds its one image; a frame past
    /// the uploaded images is named, not drawn.
    #[test]
    fn a_stage_binds_its_compiled_image_or_its_frame() {
        assert_eq!(bound_image(1, None, 1), Ok(0));
        assert_eq!(bound_image(1, Some(4), 5), Ok(4));
        let e = bound_image(2, Some(5), 5).unwrap_err();
        assert!(e.contains("stage 2") && e.contains("image 5"), "{e}");
    }

    /// The load decodes every image of an animated frame's bitmap, the
    /// compiled image of any other bitmap stage; a frame stage with no
    /// images is named.
    #[test]
    fn the_load_decodes_every_image_of_a_frame_stage() {
        use crate::layer_pass::tests::animated;
        let mut imp = crate::engine_states::tests::implementation(Vec::new(), 4);
        let (a, b) = (map::TagId(0xe000_0002), map::TagId(0xe000_0003));
        imp.textures[0] = stage(TextureSource::Bitmap { bitmap: a, image: 0, lod_offset: 0.0 });
        imp.textures[2] = stage(TextureSource::Bitmap { bitmap: b, image: 1, lod_offset: 0.0 });
        let mut target = animated(tags_material::AnimationKind::Bitmap, &[(0, 0)]);
        target.stages = vec![tags_material::FrameStage { stage: 0, images: 3 }];
        imp.animated = vec![target];
        let images = stage_bitmaps(&imp).unwrap_or_else(|e| panic!("{e}"));
        let want: Vec<_> = (0..3)
            .map(|i| (0, Stage::Bitmap { bitmap: a, image: i }))
            .chain([(2, Stage::Bitmap { bitmap: b, image: 1 })])
            .collect();
        assert_eq!(images, want);
        imp.animated[0].stages[0].images = 0;
        assert!(stage_bitmaps(&imp).unwrap_err().contains("stage 0"));
    }

    #[test]
    fn a_material_without_layer_three_is_named() {
        let material = Material { shader: map::TagId(1), template: map::TagId(2), inputs: Default::default(), layers: Vec::new() };
        let src = OceanSource { material: &material, properties: &[], rasterizer: None, microcode: &[], semantics: &[] };
        assert!(compile(&src, &[]).unwrap_err().contains("no layer 3"));
    }

    /// Reflections Full's program is the pass with its reflection stage
    /// marked: the mirror kept at its fetch and blended after the
    /// combiners. The retail program, which Retail draws, is the
    /// pass as it always compiled, the scope gone with its guard.
    #[test]
    fn reflections_full_compiles_the_mirror_weighed_and_retail_stays_as_it_was() {
        let mut imp = crate::object_program::tests::lit();
        imp.textures[0] = stage(TextureSource::Bitmap { bitmap: map::TagId(9), image: 0, lod_offset: 0.0 });
        // Stage 0 PROJECT2D (5 bits a stage).
        imp.pixel_shader = shaders::PixelShaderDef { texture_modes: 1, ..Default::default() }.to_bytes();
        let code = crate::object_program::tests::rigid_program();
        let compile = || {
            object_layer_pass(map::TagId(0xe000_0003), &imp, &[], &code, crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16])
                .unwrap_or_else(|e| panic!("{e}"))
        };
        let retail = compile();
        let full = {
            let _fresnel = crate::program::water_fresnel_scope(1);
            compile()
        };
        let again = compile();
        assert!(!retail.program.wgsl.contains("xps_mirror"), "{}", retail.program.wgsl);
        assert_eq!(retail.program.wgsl, again.program.wgsl, "the retail program is unchanged after the scope");
        let m = &full.program.wgsl;
        assert!(m.contains("@group(0) @binding(3) var<uniform> xps_mirror: XpsMirror;"), "{m}");
        assert!(m.contains("    xps_mirror_refl = t0;"), "{m}");
        assert!(m.contains("return XpsResult(xps_mirror_blend(color, xps_frag.xy), kill);"), "{m}");
        assert!(m.contains("xps_frag = v.position;"), "{m}");
    }

    #[test]
    fn the_reflection_stages_are_engine_texture_19s() {
        let mut imp = crate::engine_states::tests::implementation(Vec::new(), 4);
        assert_eq!(reflection_stages(&imp), 0);
        imp.textures[1] = stage(TextureSource::Engine(REFLECTION_TEXTURE));
        imp.textures[2] = stage(TextureSource::Engine(REFRACTION_TEXTURE));
        assert_eq!(reflection_stages(&imp), 0b0010);
    }

    /// The Fresnel block's rows take the pixel a world point lands on back
    /// to the ray from the camera to it, at a render scale of 2; a view
    /// with no rows keeps the retail colour.
    #[test]
    fn the_fresnel_rows_take_a_pixel_back_to_its_eye_ray() {
        let camera = crate::camera::RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [0.970_142_5, 0.0, -0.242_535_63],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        let mut view = ViewInputs::from_camera(&camera, (640, 480));
        view.size = (1280, 960);
        let block = fresnel_block(&view);
        assert!(block.on);
        let c = &view.constants;
        let row = |r: [f32; 4], p: [f32; 3]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
        for p in [[20.0f32, 2.0, -1.0], [8.0, -3.0, 0.0], [40.0, 10.0, 6.0]] {
            let w = row(c[3], p);
            let ndc = [row(c[0], p) / w, row(c[1], p) / w];
            let guest = [ndc[0] * c[10][0] + c[11][0], ndc[1] * c[10][1] + c[11][1]];
            let host = [guest[0] * 2.0, guest[1] * 2.0];
            let d = block.eye.map(|r| r[0] * host[0] + r[1] * host[1] + r[2]);
            let e = [p[0] - camera.position[0], p[1] - camera.position[1], p[2] - camera.position[2]];
            let (dl, el) = (d.iter().map(|v| v * v).sum::<f32>().sqrt(), e.iter().map(|v| v * v).sum::<f32>().sqrt());
            for k in 0..3 {
                assert!((d[k] / dl - e[k] / el).abs() < 1e-3, "{p:?}: {d:?} against {e:?}");
            }
        }
        let mut bottom = view;
        bottom.constants[10] = [320., -120., 0., 0.];
        bottom.constants[11] = [320.5, 360.5, 0., 0.];
        let [sx, sy, ox, oy] = fresnel_block(&bottom).uv;
        for (x, y, expected) in [(640., 720., 0.5), (0., 480., 0.)] {
            let uv = [x * sx + ox, y * sy + oy];
            assert!(uv.iter().all(|v| (*v - expected).abs() < 1e-6), "split viewport ({x}, {y}) maps to {uv:?}");
        }
        let empty = ViewInputs { constants: [[0.0; 4]; crate::program::VIEW_CONSTANTS], ..view };
        assert!(!fresnel_block(&empty).on, "no rows: the retail colour");
    }

    /// Full with a reflection stage uses Fresnel. Retail and Planar keep
    /// the original weights, as does a pass without a mirror.
    /// Each choice has its own `water.drawn` count.
    #[test]
    fn the_row_and_the_pass_pick_the_ocean_program_and_its_count() {
        assert_eq!(OceanChoice::of(true, true), OceanChoice::Fresnel);
        assert_eq!(OceanChoice::of(false, true), OceanChoice::Retail);
        assert_eq!(OceanChoice::of(false, false), OceanChoice::Retail);
        assert_eq!(OceanChoice::of(true, false), OceanChoice::FresnelWithoutMirror);
        let all = [OceanChoice::Retail, OceanChoice::Fresnel, OceanChoice::FresnelWithoutMirror];
        let keys: std::collections::BTreeSet<_> = all.iter().map(|c| c.drawn_key()).collect();
        assert_eq!(keys.len(), 3, "a count per choice");
        assert!(all.iter().all(|c| c.drawn_key().starts_with("oceans_") && c.drawn_key() != "oceans"));
        assert!(OceanChoice::Fresnel.note().starts_with("Fresnel ocean on"));
        assert!(OceanChoice::Retail.note().starts_with("Fresnel ocean off"));
        assert!(OceanChoice::FresnelWithoutMirror.note().starts_with("Fresnel ocean off"));
    }

    /// The log line comes once per choice: at the first draw and at each
    /// change, not every frame.
    #[test]
    fn a_choice_is_logged_once_and_again_when_it_changes() {
        let last = std::sync::atomic::AtomicU8::new(u8::MAX);
        let seen: Vec<bool> = [OceanChoice::Retail, OceanChoice::Retail, OceanChoice::Fresnel, OceanChoice::Fresnel, OceanChoice::Retail]
            .iter()
            .map(|c| c.changed(&last))
            .collect();
        assert_eq!(seen, [true, false, true, false, true]);
    }

    /// The weight the lab's lake view (job 0029: 05a, eye
    /// `[-289.7, -345, 62]` over the water at height 0, yaw 4.71, pitch
    /// -0.4) gives the water: the ray through the screen's centre meets it
    /// at about 67 degrees, where the boosted curve is about 0.4, and the
    /// water just below the camera is near F0. A ray 15 degrees above the
    /// horizon (75 degrees to the normal) reaches about 0.57.
    #[test]
    fn the_lab_lake_view_meets_the_water_at_its_weights() {
        let (yaw, pitch) = (4.71f32, -0.4f32);
        let eye = [-289.7f32, -345.0, 62.0];
        let forward = [pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin()];
        let camera = crate::camera::RenderCamera {
            position: eye,
            forward,
            up: [0.0, 0.0, 1.0],
            fov: 55f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        let mut view = ViewInputs::from_camera(&camera, (640, 480));
        view.size = (2560, 1920);
        let block = fresnel_block(&view);
        let c = &view.constants;
        let row = |r: [f32; 4], p: [f32; 3]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
        // The weight at the pixel of the water point `ahead` world units
        // in front of the eye, flat water.
        let at = |ahead: f32| {
            let p = [eye[0] + ahead * yaw.cos(), eye[1] + ahead * yaw.sin(), 0.0];
            let w = row(c[3], p);
            let ndc = [row(c[0], p) / w, row(c[1], p) / w];
            let guest = [ndc[0] * c[10][0] + c[11][0], ndc[1] * c[10][1] + c[11][1]];
            block.weight([guest[0] * 4.0, guest[1] * 4.0], [0.0, 0.0])
        };
        let schlick = |deg: f32| shaders::psh::water_fresnel::schlick(shaders::psh::water_fresnel::WATER_F0, deg.to_radians().cos());
        // The screen's centre: 62 / tan(0.4) ahead.
        let centre = at(62.0 / 0.4f32.tan());
        assert!((centre - schlick(90.0 - 0.4f32.to_degrees())).abs() < 2e-3, "{centre}");
        assert!((0.35..0.5).contains(&centre), "{centre}");
        assert!(at(60.0) < 0.15, "steep, near the camera: {}", at(60.0));
        // 15 degrees above the water: 62 / tan(15 degrees) ahead.
        let far = at(62.0 / 15f32.to_radians().tan());
        assert!((0.5..0.65).contains(&far), "{far}");
    }
}
