//! The decorator stage's loader (docs/engine/native-render/objects/native-decorators.md, "The
//! loader"): a decorator material's pass as the build picks it, its
//! program translated with the set's stream and the instance registers
//! supplied, and the set's vertices as that program reads them. Pure:
//! the material comes from `tags_material`, the set's geometry from its
//! `DECR` tag ([`load_set_geometry`]), the
//! stream formats from `crate::object_streams`. A material that does not
//! fit stays on the D3D path with the reason.

use map::TagId;
use shaders::psh::{self, PixelOptions, PixelShaderDef, PixelUniforms, TextureDim};
use shaders::vsh::{self, VertexUniforms};
use tags_material::Material as TagMaterial;
use tags::shader::{RenderStateValue, StageStates};

use crate::decorators::PROVIDED_INPUTS;
use crate::engine_states::apply_static;
use crate::gpu::Image;
use crate::look::{self, PassLook, Stage};
use crate::object_program_gpu::input_fetch;
use crate::object_streams::{
    Attribute, Element, SLOT, StreamData, StreamElement, declaration, gather, registers,
};
use crate::pass_state::{PassState, geometry_pass_state};
use crate::program::{
    PassParts, VIEW_CONSTANTS, ViewGiven, ViewInputs, constants_read, frame_pixel, frame_vertex,
    translate_pass_with_pixel, world_parity,
};

pub use frame_scene::decorator::{
    DECORATOR_CLASSIFICATION, INSTANCE_SIZE, InstanceWords, MountedRecords, SetGeometry,
};

/// `c[53]`, the batch's detail-level constant.
pub const LOD_CONSTANT: usize = frame_scene::decorator::LOD_CONSTANT as usize;

/// One decorator pass as the build picks it (implementation 0 of the
/// pass the template lists at the item's detail level, layer and pass;
/// `scene_extract::layout::decorators::implementation`) and as the stage
/// draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct DecoratorLook {
    pub look: PassLook,
    pub state: PassState,
    /// The `vrtx`'s classification-1 program (`'x' 0x20` microcode) and
    /// its input semantics (register `v<i>` reads `semantics[i]`).
    pub microcode: Vec<u8>,
    pub semantics: Vec<u16>,
    /// The pass sets no `CULLMODE`: it draws with the cull and winding
    /// the device holds at the layer-3 call
    /// (`decorators_gpu::DrawKey::cull`).
    pub inherits_cull: bool,
    /// The render states (guest slots) the guest's draw of the pass
    /// leaves set once the next switch has restored it: each state of the
    /// implementation's list the restore list does not write back, at the
    /// last value the draw sets it to (its engine-driven values after the
    /// list), then the implementation's restore list ([`skip_holds`]).
    pub leaves: Vec<RenderStateValue>,
}

/// D3D's `TWOSIDEDLIGHTING` (canonical state), which the draw `0x0004e260`
/// turns on before its placements (`0x0004e2da`) and off after them
/// (`0x0004ebb4`).
pub const TWO_SIDED_LIGHTING: u32 = 141;

static STATE_TABLE: std::sync::LazyLock<gfx::xdk::RenderStateTable> =
    std::sync::LazyLock::new(|| gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD));

/// Each state `states` sets, at the last value it sets it to, in the
/// order of those last values.
fn last_values(states: &[RenderStateValue]) -> Vec<RenderStateValue> {
    let mut out: Vec<RenderStateValue> = Vec::with_capacity(states.len());
    for s in states.iter().rev() {
        if !out.iter().any(|o| o.state == s.state) {
            out.push(*s);
        }
    }
    out.reverse();
    out
}

/// Whether skipping the guest's draw of a placement whose pass is `look`
/// leaves the device's render states as drawing it would (`read`: the
/// device's render state at a guest slot, at the layer-3 call), the rule
/// `crate::layer_pass::skip_holds` applies to a world layer's items
/// (docs/engine/native-render/objects/native-decorators.md, "The glue"; **Code**, `h2
/// disasm`): the draw's shader begin `0x0001bbf0` sets the pass's list
/// and its engine-driven values without comparing them with the device
/// (`0x0001a170`; those values come from the shader instance's own inputs,
/// [`decorator_look`]), the next pass switch or layer setup restores the
/// implementation's restore list (`0x00018900`) before another
/// implementation's list is set (`0x00016b90`), so a state the list sets
/// and the restore list writes back is left at the restore's value, and
/// the draw leaves `TwoSidedLighting` off. Skipped, none of it runs. The
/// two agree exactly when every state of [`DecoratorLook::leaves`] and
/// `TwoSidedLighting` off already hold; a state that does not read
/// refuses.
pub fn skip_holds(look: &DecoratorLook, read: &dyn Fn(u32) -> Option<u32>) -> bool {
    let two_sided = STATE_TABLE.canonical_to_guest(TWO_SIDED_LIGHTING);
    two_sided.and_then(read) == Some(0)
        && look
            .leaves
            .iter()
            .all(|s| read(u32::from(s.state)) == Some(s.value))
}

/// The pass of `material` at detail level `lod`, layer `layer`, pass
/// `pass`, implementation 0, or why the stage does not draw it.
/// `program` gives a `vrtx` tag's classification-1 program and semantics
/// (`crate::look::vertex_program`, `vertex_semantics`).
pub fn decorator_look(
    material: &TagMaterial,
    lod: u8,
    layer: u8,
    pass: u8,
    program: &mut dyn FnMut(TagId) -> Option<(Vec<u8>, Vec<u16>)>,
) -> Result<DecoratorLook, String> {
    decorator_look_at(material, lod, layer, pass, 0, program)
}

/// As [`decorator_look`], of implementation `implementation` of the pass:
/// the particle model's draw `0x00224db0` begins its shader at
/// implementation 1 (`0x00224f1a`, `push 1`) and loads that
/// implementation's `vrtx` (`0x00224e5d`, the implementation record at
/// `+0x132`), where the decorator draw takes implementation 0.
pub fn decorator_look_at(
    material: &TagMaterial,
    lod: u8,
    layer: u8,
    pass: u8,
    implementation: usize,
    program: &mut dyn FnMut(TagId) -> Option<(Vec<u8>, Vec<u16>)>,
) -> Result<DecoratorLook, String> {
    let list = material
        .layers
        .iter()
        .find(|l| l.lod == usize::from(lod) && l.layer == usize::from(layer))
        .ok_or_else(|| format!("the template has no layer {layer} at detail level {lod}"))?;
    let p = list
        .passes
        .get(usize::from(pass))
        .ok_or_else(|| format!("the layer has no pass {pass}"))?;
    let imp = p
        .implementations
        .get(implementation)
        .ok_or_else(|| format!("the pass has no implementation {implementation}"))?;
    // Engine-driven states over the pass's own, from the instance's
    // inputs: the stage translates the pass once for every draw.
    let applied =
        apply_static(imp, &material.inputs).map_err(|r| format!("engine-driven states: {r:?}"))?;
    // A pass that leaves the cull to the device draws as the draws before
    // it left it: the device's at the layer-3 call, read at the ask.
    let inherits_cull =
        !look::sets_state(&imp.render_states, gfx::state::RenderStateType::CullMode);
    // A stage sampling the lightmap takes the globals' bitmap (the draw
    // sets the page to -1, `0x0004e277`): [`stage_images`].
    let mut look = look::implementation_look(p.pass, imp).map_err(|r| format!("{r:?}"))?;
    look.stage_states = applied.stage_states;
    // The draw sets no stencil (`decorators_gpu::DrawKey`): a pass that
    // sets its own draws it, with its reference.
    let state = geometry_pass_state(&applied.render_states)
        .map_err(|r| format!("render states: {r:?}"))?;
    let (microcode, semantics) =
        program(look.vertex_shader).ok_or("the vrtx has no classification-1 program")?;
    // A state the restore list writes back is left at the restore's
    // value, whatever the list set it to.
    let restored = |s: &RenderStateValue| imp.restore_states.iter().any(|r| r.state == s.state);
    let mut leaves: Vec<RenderStateValue> = last_values(&applied.render_states)
        .into_iter()
        .filter(|s| !restored(s))
        .collect();
    leaves.extend_from_slice(&imp.restore_states);
    Ok(DecoratorLook {
        look,
        state,
        microcode,
        semantics,
        inherits_cull,
        leaves,
    })
}

/// A decorator pass translated for one set's stream.
#[derive(Clone, Debug)]
pub struct DecoratorProgram {
    /// The linked module (`vs_main`, `fs_main`).
    pub wgsl: String,
    pub stages: [Stage; 4],
    pub samplers: [Option<StageStates>; 4],
    /// The texture each stage's fetch expects (`None`: not sampled).
    pub dims: [Option<TextureDim>; 4],
    /// Per stage, the channels read as signed bytes (the image is stored
    /// biased for them, `crate::program::bias_signed`).
    pub signed: [[bool; 4]; 4],
    /// The uniforms but for the view's constants and `c[53]`.
    pub vertex: VertexUniforms,
    pub pixel: PixelUniforms,
    pub state: PassState,
    /// The registers the set's stream supplies, in vertex-buffer order.
    pub declaration: Vec<Element>,
    /// [`DecoratorLook::inherits_cull`].
    pub inherits_cull: bool,
}

/// The pixel shader as the draw has it: `TwoSidedLighting` on
/// (`0x0004e2da`), so a back face reads the back colours.
fn two_sided(def: &PixelShaderDef, options: &PixelOptions) -> psh::PixelShader {
    psh::translate(
        def,
        &PixelOptions {
            two_sided_lighting: true,
            ..*options
        },
    )
}

/// The pixel shader as the particle model's draw has it: the draw
/// `0x00224db0` does not set `TwoSidedLighting`, which the decorator draw
/// leaves off (`0x0004ebb4`).
fn one_sided(def: &PixelShaderDef, options: &PixelOptions) -> psh::PixelShader {
    psh::translate(def, options)
}

/// Whether the stage sets `c[c]`: the view's (`c[0..18]`, from the device
/// at the pass), the instance's, and with `lod` `c[53]` (per batch).
fn sets_constant(look: &PassLook, c: u8, lod: bool) -> bool {
    usize::from(c) < VIEW_CONSTANTS
        || (lod && usize::from(c) == LOD_CONSTANT)
        || look
            .vertex_constants
            .iter()
            .any(|r| r.index == c && r.written != 0)
}

/// How a stage draws a decorator-shaped pass: the registers of `v11..v15`
/// its instance buffer gives a value, whether it sets `c[53]`, and the
/// pixel shader's lighting side.
struct Drawn {
    instance_inputs: u16,
    lod: bool,
    pixel: fn(&PixelShaderDef, &PixelOptions) -> psh::PixelShader,
}

/// Translates `look` for a set whose stream has the format `stream` (its
/// type's record, `crate::object_streams::StreamFormats::elements`), or
/// says why the stage does not draw it:
///
/// - nothing computed per draw, and nothing the D3D path takes from the
///   device that the stage does not have (`crate::program::world_parity`);
/// - every constant the program reads is one the stage sets
///   ([`sets_constant`]), none addressed relative to `a0.x`, else a
///   named refusal; a view component a game view does not give panics,
///   named ([`crate::program::GAME_VIEW_GIVEN`], [`ViewGiven::check`]);
/// - the stream supplies the registers the program reads but
///   `v11..v15`, which the instance buffer supplies, and none of those.
pub fn compile(look: &DecoratorLook, stream: &[StreamElement]) -> Result<DecoratorProgram, String> {
    compile_with_inputs(look, stream, &Drawn { instance_inputs: PROVIDED_INPUTS, lod: true, pixel: two_sided })
}

/// Decal positions and attributes are baked into the BSP's vertex resource.
pub fn compile_decal(look: &DecoratorLook, stream: &[StreamElement]) -> Result<DecoratorProgram, String> {
    compile_with_inputs(look, stream, &Drawn { instance_inputs: 0, lod: true, pixel: two_sided })
}

/// A particle model's pass (`PRTM`: the draw `0x00224db0` and its
/// callback `0x00224fd0`) translated for the model's stream, as
/// [`compile`] but for what that draw sets: the instance buffer gives
/// only the callback's rows `v12..v14` and, with `tint` (the register of
/// the program's input of semantic `0xe`,
/// `crate::particle_models::tint_register`), the tint. A program reading
/// another register of `v11..v15` (the callback sets none) or `c[53]`
/// (the draw sets no batch constant) is refused by name, and the pixel
/// shader is one-sided ([`one_sided`]). A tint register outside
/// `v11..v15` is refused.
pub fn compile_particle_model(
    look: &DecoratorLook, stream: &[StreamElement], tint: Option<u8>,
) -> Result<DecoratorProgram, String> {
    use frame_scene::decorator::{FIRST_REGISTER, REGISTERS};
    let tint = match tint {
        None => 0,
        Some(r) if (FIRST_REGISTER..FIRST_REGISTER + REGISTERS as u8).contains(&r) => 1u16 << r,
        Some(r) => return Err(format!("the tint register v{r} is not one the instance buffer supplies")),
    };
    let drawn = Drawn { instance_inputs: crate::particle_models::ROW_INPUTS | tint, lod: false, pixel: one_sided };
    compile_with_inputs(look, stream, &drawn)
}

fn compile_with_inputs(
    look: &DecoratorLook, stream: &[StreamElement], drawn: &Drawn,
) -> Result<DecoratorProgram, String> {
    let instance_inputs = drawn.instance_inputs;
    let pass = &look.look;
    if pass.per_draw_inputs {
        return Err("per-draw engine inputs".into());
    }
    world_parity(pass)?;
    let program =
        vsh::Program::parse(&look.microcode).map_err(|e| format!("vertex program: {e:?}"))?;
    if let Some(c) = constants_read(&program)?
        .into_iter()
        .find(|&c| !sets_constant(pass, c, drawn.lod))
    {
        return Err(format!(
            "vertex program reads c[{c}], which the decorator stage does not set"
        ));
    }
    let declaration = declaration(&look.semantics, &[stream.to_vec()]);
    let streamed = registers(&declaration);
    // An instanced draw binds the whole of `v11..v15` from its instance
    // buffer, so the stream may feed none of them.
    let instanced = if instance_inputs != 0 { PROVIDED_INPUTS } else { 0 };
    if streamed & instanced != 0 {
        return Err(format!(
            "the set's stream supplies an instance register ({:#06x})",
            streamed & instanced
        ));
    }
    if declaration.is_empty() {
        return Err("the set's stream supplies no register the program reads".into());
    }
    let t = translate_pass_with_pixel(
        &PassParts {
            microcode: &look.microcode,
            pixel_shader: &pass.pixel_shader,
            dims: pass
                .textures
                .map(|s| (s != Stage::Empty).then_some(TextureDim::D2)),
            biased: pass.textures.map(|s| matches!(s, Stage::Bitmap { .. })),
            stage_states: &pass.stage_states,
            vertex_constants: &pass.vertex_constants,
            vertex_defaults: &pass.vertex_defaults,
            alpha_test: look.state.alpha_test,
            provided_inputs: streamed | instance_inputs,
            input_fetch: input_fetch(&declaration),
            w_buffer: true,
            shadow: [None; 4],
            sharp_shadow: 0,
            sun_stage: None,
            sun_receive: false,
            view: ViewGiven::game_view("decorators"),
        },
        drawn.pixel,
    )?;
    // The pass's polygon offset is its fragments' (`frame_pixel` keeps it).
    let mut pixel = t.pixel;
    crate::pass_state::DepthOffset::apply(look.state.depth_offset, &mut pixel.depth);
    Ok(DecoratorProgram {
        wgsl: t.wgsl,
        stages: pass.textures,
        samplers: t.samplers,
        dims: t.dims,
        signed: t.signed,
        vertex: t.vertex,
        pixel,
        state: look.state,
        declaration,
        inherits_cull: look.inherits_cull,
    })
}

/// The images `program`'s sampled stages bind: a bitmap stage's from
/// `bitmap` (bitmap, image), a lightmap stage's `lightmap`. The draw
/// `0x0004e260` sets the current lightmap page to -1 (`0x0004e277`), so
/// the stage setup binds the globals' rasterizer bitmap at `+0x64` as for
/// an object's record, and the draw adds no lightmap coordinates: the
/// stage takes that image only when it is uniform
/// (`crate::object_program_gpu::uniform`), which samples the same
/// wherever the coordinates fall. An error says why the material stays on
/// the D3D path.
pub fn stage_images(
    program: &DecoratorProgram,
    bitmap: &dyn Fn(TagId, u32) -> Option<Image>,
    lightmap: Option<&Image>,
) -> Result<[Option<Image>; 4], String> {
    let mut images: [Option<Image>; 4] = Default::default();
    for (n, dim) in program.dims.iter().enumerate() {
        if dim.is_none() {
            continue;
        }
        images[n] = Some(match program.stages[n] {
            Stage::Bitmap { bitmap: id, image } => {
                bitmap(id, image).ok_or_else(|| format!("stage {n} bitmap did not load"))?
            }
            Stage::Lightmap => lightmap_image(n, lightmap)?,
            _ => return Err(format!("stage {n} samples what is not a bitmap")),
        });
    }
    Ok(images)
}

/// What one sampled stage of a decorator program reads.
#[derive(Clone, Debug)]
pub enum StageSource {
    /// Image `image` of `bitmap`, which the caller holds.
    Bitmap(TagId, u32),
    /// The uniform lightmap.
    Lightmap(Image),
}

/// What each sampled stage of `program` reads, as [`stage_images`] checks
/// it but for a caller that keeps bitmap textures rather than pixels:
/// `has_bitmap` says whether the caller can make a bitmap image.
pub fn stage_sources(
    program: &DecoratorProgram,
    has_bitmap: &dyn Fn(TagId, u32) -> bool,
    lightmap: Option<&Image>,
) -> Result<[Option<StageSource>; 4], String> {
    let mut sources: [Option<StageSource>; 4] = Default::default();
    for (n, dim) in program.dims.iter().enumerate() {
        if dim.is_none() {
            continue;
        }
        sources[n] = Some(match program.stages[n] {
            Stage::Bitmap { bitmap: id, image } => {
                if !has_bitmap(id, image) {
                    return Err(format!("stage {n} bitmap did not load"));
                }
                StageSource::Bitmap(id, image)
            }
            Stage::Lightmap => StageSource::Lightmap(lightmap_image(n, lightmap)?),
            _ => return Err(format!("stage {n} samples what is not a bitmap")),
        });
    }
    Ok(sources)
}

/// The lightmap image stage `n` samples, which must be uniform.
fn lightmap_image(n: usize, lightmap: Option<&Image>) -> Result<Image, String> {
    let image = lightmap.ok_or_else(|| format!("stage {n} samples the lightmap, which did not load"))?;
    if !crate::object_program_gpu::uniform(image) {
        return Err(format!(
            "stage {n} samples the lightmap, whose image ({}x{}) is not uniform, so the coordinates the draw leaves would matter",
            image.width, image.height
        ));
    }
    Ok(image.clone())
}

/// A set's vertices as one program reads them, and its indices: per
/// vertex, per register of the program's declaration, the guest bytes in
/// a [`SLOT`] (`crate::object_streams::gather`), converted by the vertex
/// unit as the D3D path's fetch converts them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecoratorBuffers {
    pub registers: Vec<u8>,
    pub formats: Vec<Attribute>,
    pub vertices: Vec<[u8; SLOT]>,
    pub indices: Vec<u16>,
}

/// `set`'s geometry for `program`, or why it does not read.
pub fn buffers(program: &DecoratorProgram, set: &SetGeometry) -> Result<DecoratorBuffers, String> {
    if set.stride == 0 {
        return Err("the set's stream has no stride".into());
    }
    let count = set.vertex_count();
    if set.indices.iter().any(|&i| usize::from(i) >= count) {
        return Err("an index names a vertex past the set's stream".into());
    }
    let stream = StreamData {
        bytes: &set.vertices,
        stride: usize::from(set.stride),
    };
    let vertices = gather(&program.declaration, &[Some(stream)], count)?;
    Ok(DecoratorBuffers {
        registers: program.declaration.iter().map(|e| e.register).collect(),
        formats: program.declaration.iter().map(|e| e.format).collect(),
        vertices,
        indices: set.indices.clone(),
    })
}

/// The decal stream in one BSP geometry resource.
pub struct DecalStream {
    pub stream_type: u8,
    pub stride: u8,
    pub vertices: Vec<u8>,
}

/// One BSP decorator geometry record's cache block as loaded from the map:
/// the guest's cache would hold it behind `[record +0x28]`.
pub struct DecoratorRecord {
    /// The section's block at `+0`: the placements' instances.
    pub instances: Vec<InstanceWords>,
    /// The decal decorators' vertices, when the block has them.
    pub decal: Option<DecalStream>,
}

/// The instance block's field in the cache block's section, and the decal
/// vertex descriptor's (inline, `0x20` bytes).
const INSTANCES_FIELD: u16 = 0;
const VERTEX_STREAM: u16 = 0x18;

/// Read the decorator cache blocks at BSP +0x234 and preserve their
/// ordinals (the order of block `+0x14`'s records the placements' `+6`
/// index). `Ok(None)` for a record with no raw block.
pub fn load_decorator_records(
    view: &tags::geometry::TagView<'_>, raw: &mut dyn tags::geometry::RawSource,
) -> tags::Result<Vec<tags::Result<Option<DecoratorRecord>>>> {
    use tags::geometry::{GeometryBlockInfo, load_block};

    const DECORATOR_CACHE_BLOCK: usize = 0x234;
    let header = view.at(0, DECORATOR_CACHE_BLOCK + 8)?;
    let blocks = view.block(header, DECORATOR_CACHE_BLOCK, 0x30)?;
    let Some(decorators) = blocks.first() else {
        return Ok(Vec::new());
    };
    let records = view.block(decorators, 0x10, 0x2c)?;
    Ok(records.into_iter().map(|record| {
        let info = GeometryBlockInfo::decode(view, record, 0)?;
        let Some(block) = load_block(&info, raw)? else {
            return Ok(None);
        };
        Ok(Some(DecoratorRecord { instances: record_instances(&block)?, decal: decal_stream(&block)? }))
    }).collect())
}

/// The cache block's instances: its section's count at `+0`, the block
/// resource for that field ([`INSTANCE_SIZE`] bytes each, as the draw
/// `0x0004e260` reads them from `[[record +0x28] +4]`).
fn record_instances(block: &tags::geometry::LoadedBlock) -> tags::Result<Vec<InstanceWords>> {
    use tags::geometry::ResourceKind;

    let count = block.section().get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .ok_or(tags::Error::Invalid("decorator cache block section truncated"))?;
    let Some(bytes) = block.resource_by_key(ResourceKind::Block, INSTANCES_FIELD, 0) else {
        return if count == 0 { Ok(Vec::new()) } else { Err(tags::Error::Invalid("decorator instances have no resource")) };
    };
    if bytes.len() != count as usize * INSTANCE_SIZE as usize {
        return Err(tags::Error::Invalid("decorator instance block size disagrees with its count"));
    }
    Ok(bytes.chunks_exact(INSTANCE_SIZE as usize).filter_map(InstanceWords::decode).collect())
}

/// A decorator set's geometry from its `DECR` tag (docs/retail/engine-map/formats.md,
/// "DECR"): the index block at root `+0x28` (inline `u16`s) and the
/// geometry block info at `+0x38`. The info's raw block holds one section
/// of one vertex-buffer descriptor (byte 0 the stream type, byte 1 the
/// stride, `+8` the byte offset) and one vertex-buffer resource for it. The
/// set draws vertices `0..=max index`, so those are the vertex bytes kept.
pub fn load_set_geometry(
    view: &tags::geometry::TagView<'_>, raw: &mut dyn tags::geometry::RawSource,
) -> tags::Result<SetGeometry> {
    load_geometry(view, raw, 0x6c, 0x28, 0x38)
}

/// A particle model's mesh from its `PRTM` tag, laid out as a decorator
/// set's ([`load_set_geometry`]): the index block at root `+0x90` (inline
/// `u16`s, the buffer the callback `0x00224fd0` draws each part's range
/// of, `[model + 0x94]`) and the geometry block info at `+0xa0`, whose
/// raw block the draw `0x00224db0` makes resident (`0x0012de70` at
/// `0x00224e93`) and whose one vertex descriptor it binds as stream 0
/// (`[model + 0x9c]`: byte 0 the stream type, byte 1 the stride, `+8` the
/// offset; `0x0001c620` at `0x00224ed3`).
pub fn load_particle_model_geometry(
    view: &tags::geometry::TagView<'_>, raw: &mut dyn tags::geometry::RawSource,
) -> tags::Result<SetGeometry> {
    load_geometry(view, raw, tags::shader::PRTM_ROOT, 0x90, 0xa0)
}

/// The geometry of a tag whose root (`root_size` bytes) holds an index
/// block at `indices` and a geometry block info at `info`.
fn load_geometry(
    view: &tags::geometry::TagView<'_>, raw: &mut dyn tags::geometry::RawSource,
    root_size: usize, indices: usize, info: usize,
) -> tags::Result<SetGeometry> {
    use tags::geometry::{GeometryBlockInfo, ResourceKind, load_block};

    let root = view.at(0, root_size)?;
    let indices: Vec<u16> = view.block(root, indices, 2)?.into_iter()
        .map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    let info = GeometryBlockInfo::decode(view, root, info)?;
    let block = load_block(&info, raw)?.ok_or(tags::Error::Invalid("decorator set or particle model has no geometry block"))?;
    let descriptor = block.section().get(..12)
        .ok_or(tags::Error::Invalid("decorator set or particle model vertex descriptor truncated"))?;
    let [stream_type, stride] = [descriptor[0], descriptor[1]];
    let offset = u32::from_le_bytes(descriptor[8..12].try_into().unwrap()) as usize;
    let Some(max) = indices.iter().max() else {
        return Ok(SetGeometry { stream_type, stride, vertices: Vec::new(), indices });
    };
    let resource = block.resources().iter()
        .find(|r| r.kind == ResourceKind::VertexBuffer && r.field_offset == 0)
        .and_then(|r| block.resource(r))
        .ok_or(tags::Error::Invalid("decorator set or particle model has no vertex buffer resource"))?;
    let bytes = (usize::from(*max) + 1).checked_mul(usize::from(stride))
        .filter(|&n| stride != 0 && n != 0)
        .ok_or(tags::Error::Invalid("decorator set or particle model vertex stride is zero"))?;
    let vertices = resource.get(offset..).and_then(|v| v.get(..bytes))
        .ok_or(tags::Error::Invalid("decorator set or particle model indices name vertices past its buffer"))?;
    Ok(SetGeometry { stream_type, stride, vertices: vertices.to_vec(), indices })
}

/// Each record's instances as `scene_extract::decorators::frame` reads
/// them (`MountedRecords`), the load's errors kept by name.
pub fn mounted_records(records: &Result<Vec<tags::Result<Option<DecoratorRecord>>>, String>) -> MountedRecords {
    let records = records.as_ref().map_err(|e| format!("the BSP's decorator records do not read: {e}"))?;
    Ok(records.iter().map(|r| match r {
        Ok(record) => Ok(record.as_ref().map(|r| r.instances.clone())),
        Err(e) => Err(e.to_string()),
    }).collect())
}

/// The block's decal stream, when it has one.
fn decal_stream(block: &tags::geometry::LoadedBlock) -> tags::Result<Option<DecalStream>> {
    use tags::geometry::ResourceKind;

    let Some(vertices) = block.resource_by_key(ResourceKind::VertexBuffer, VERTEX_STREAM, 0) else {
        return Ok(None);
    };
    let descriptor = block.section().get(usize::from(VERTEX_STREAM)..)
        .filter(|bytes| bytes.len() >= 12)
        .ok_or(tags::Error::Invalid("decal vertex descriptor truncated"))?;
    let [stream_type, stride] = [descriptor[0], descriptor[1]];
    let offset = u32::from_le_bytes(descriptor[8..12].try_into().unwrap()) as usize;
    let vertices = vertices.get(offset..)
        .filter(|bytes| stride != 0 && bytes.len() % usize::from(stride) == 0)
        .ok_or(tags::Error::Invalid("decal vertex range or stride"))?;
    Ok(Some(DecalStream { stream_type, stride, vertices: vertices.to_vec() }))
}

impl DecalStream {
    pub fn placement(&self, item: &frame_scene::decorator::DecalDecorator) -> Result<SetGeometry, String> {
        use frame_scene::decorator::DecalTopology;

        let stride = usize::from(self.stride);
        let first = item.vertices.start as usize * stride;
        let end = item.vertices.end as usize * stride;
        let vertices = self.vertices.get(first..end).ok_or("decal vertices outside the block")?;
        let count = u16::try_from(item.vertices.len()).map_err(|_| "too many decal vertices")?;
        let indices = match item.topology {
            DecalTopology::Quads => (0..count / 4)
                .flat_map(|quad| {
                    let a = quad * 4;
                    [a, a + 1, a + 2, a, a + 2, a + 3]
                })
                .collect(),
            DecalTopology::Triangles => (0..count - count % 3).collect(),
        };
        Ok(SetGeometry { stream_type: self.stream_type, stride: self.stride, vertices: vertices.to_vec(), indices })
    }
}

/// A batch's uniforms: the program's with the view's constants, surface
/// and depth, and `c[53]` the batch's.
pub fn uniforms(
    program: &DecoratorProgram,
    view: &ViewInputs,
    lod_constant: [f32; 4],
) -> (VertexUniforms, PixelUniforms) {
    let mut vertex = frame_vertex(&program.vertex, view);
    vertex.constants[LOD_CONSTANT] = lod_constant;
    (vertex, frame_pixel(&program.pixel, view))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A `DECR` tag built by hand at address `0x8000_0000`: `indices`, and a
    /// raw block of `vertex_count` vertices of `stride` bytes.
    fn set_tag(indices: &[u16], stride: u8, vertex_count: usize) -> (Vec<u8>, Vec<u8>) {
        geometry_tag((0x6c, 0x28, 0x38), indices, stride, vertex_count)
    }

    /// As [`set_tag`], a tag whose root of `root` bytes has its index block
    /// at `indices_at` and its geometry block info at `info`.
    fn geometry_tag(
        (root, indices_at, info): (usize, usize, usize), indices: &[u16], stride: u8, vertex_count: usize,
    ) -> (Vec<u8>, Vec<u8>) {
        let mut tag = vec![0u8; root];
        let index_at = tag.len() as u32;
        tag.extend(indices.iter().flat_map(|i| i.to_le_bytes()));
        // A block's pointer is 4-aligned (`TagView` refuses one that is not).
        tag.resize(tag.len().next_multiple_of(4), 0);
        let table_at = tag.len() as u32;
        let vertices: Vec<u8> = (0..vertex_count * usize::from(stride)).map(|i| i as u8).collect();
        let mut table = [0u8; 16];
        table[0] = 2;
        table[1] = 2;
        table[6..8].copy_from_slice(&0xffffu16.to_le_bytes());
        table[8..12].copy_from_slice(&(vertices.len() as u32).to_le_bytes());
        table[12..16].copy_from_slice(&4u32.to_le_bytes());
        tag.extend(table);
        let at = |o: u32| 0x8000_0000 + o;
        tag[indices_at..indices_at + 4].copy_from_slice(&(indices.len() as u32).to_le_bytes());
        tag[indices_at + 4..indices_at + 8].copy_from_slice(&at(index_at).to_le_bytes());
        let mut section = vec![0u8; 0x20];
        section[0] = 0x33;
        section[1] = stride;
        let mut area = b"crsr".to_vec();
        area.extend(&vertices);
        let mut block = b"hklb".to_vec();
        block.extend((area.len() as u32).to_le_bytes());
        block.extend(&section);
        block.extend(&area);
        block.extend(b"fklb");
        tag[info..info + 4].copy_from_slice(&0x4000u32.to_le_bytes());
        tag[info + 4..info + 8].copy_from_slice(&(block.len() as u32).to_le_bytes());
        tag[info + 8..info + 12].copy_from_slice(&0x20u32.to_le_bytes());
        tag[info + 12..info + 16].copy_from_slice(&(area.len() as u32).to_le_bytes());
        tag[info + 0x10..info + 0x14].copy_from_slice(&1u32.to_le_bytes());
        tag[info + 0x14..info + 0x18].copy_from_slice(&at(table_at).to_le_bytes());
        tag[info + 0x18..info + 0x1c].copy_from_slice(&0xe100_0004u32.to_le_bytes());
        tag[info + 0x1c..info + 0x1e].copy_from_slice(&(-8i16).to_le_bytes());
        tag[info + 0x1f] = 1;
        tag[info + 0x20..info + 0x24].copy_from_slice(&u32::MAX.to_le_bytes());
        (tag, block)
    }

    struct Block(Vec<u8>);
    impl tags::geometry::RawSource for Block {
        fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
            assert_eq!(pointer.offset, 0x4000);
            assert_eq!(size as usize, self.0.len());
            Ok(self.0.clone())
        }
    }

    #[test]
    fn a_sets_geometry_is_its_indices_and_the_vertices_they_name_from_its_tag() {
        // Five vertices in the buffer; the indices name 0..=3.
        let (tag, block) = set_tag(&[0, 1, 2, 2, 1, 3], 8, 5);
        let view = tags::geometry::TagView::new(&tag, 0x8000_0000);
        let set = load_set_geometry(&view, &mut Block(block)).unwrap();
        assert_eq!((set.stream_type, set.stride), (0x33, 8));
        assert_eq!(set.indices, [0, 1, 2, 2, 1, 3]);
        assert_eq!(set.vertex_count(), 4);
        assert_eq!(set.vertices, (0..32).collect::<Vec<u8>>());
    }

    #[test]
    fn a_set_whose_indices_run_past_its_buffer_is_refused_by_name() {
        let (tag, block) = set_tag(&[0, 1, 9], 8, 5);
        let view = tags::geometry::TagView::new(&tag, 0x8000_0000);
        let e = load_set_geometry(&view, &mut Block(block)).unwrap_err();
        assert!(e.to_string().contains("past its buffer"), "{e}");
    }

    #[test]
    fn a_set_with_no_raw_block_is_refused() {
        let (mut tag, block) = set_tag(&[0, 1, 2], 8, 3);
        tag[0x38..0x3c].copy_from_slice(&u32::MAX.to_le_bytes());
        tag[0x3c..0x40].copy_from_slice(&0u32.to_le_bytes());
        let view = tags::geometry::TagView::new(&tag, 0x8000_0000);
        let e = load_set_geometry(&view, &mut Block(block)).unwrap_err();
        assert!(e.to_string().contains("no geometry block"), "{e}");
    }

    /// A `PRTM` keeps its index block at `+0x90` and its geometry block
    /// info at `+0xa0` (`0x00224e85`), in a root of `0xdc` bytes.
    #[test]
    fn a_particle_models_mesh_is_read_from_its_prtm_root() {
        let (tag, block) = geometry_tag((tags::shader::PRTM_ROOT, 0x90, 0xa0), &[0, 2, 1, 1, 2, 3], 8, 6);
        let view = tags::geometry::TagView::new(&tag, 0x8000_0000);
        let mesh = load_particle_model_geometry(&view, &mut Block(block)).unwrap();
        assert_eq!((mesh.stream_type, mesh.stride), (0x33, 8));
        assert_eq!(mesh.indices, [0, 2, 1, 1, 2, 3]);
        assert_eq!(mesh.vertex_count(), 4, "the vertices the indices name");
        assert_eq!(mesh.vertices, (0..32).collect::<Vec<u8>>());
    }

    use shaders::vsh::encode::{Inst, Operand as O, program};
    use shaders::vsh::{MacOp, OutReg};

    /// A pass with no texture and the final combiner D3D programs for
    /// the fixed-function path (the colour is `r0`): the stage refuses a
    /// definition without one (`crate::program::world_parity`).
    pub(crate) fn look() -> PassLook {
        let (final_inputs_abcd, final_inputs_efg) = psh::d3d_default_final_combiner(false, false);
        PassLook {
            pass: TagId(0xe000_0001),
            implementation: 0,
            vertex_shader: TagId(0xe000_0002),
            textures: [Stage::Empty; 4],
            stage_states: Vec::new(),
            pixel_shader: PixelShaderDef {
                final_inputs_abcd,
                final_inputs_efg,
                ..Default::default()
            }
            .to_bytes(),
            vertex_constants: Vec::new(),
            vertex_defaults: Vec::new(),
            per_draw_inputs: false,
        }
    }

    pub(crate) fn state() -> PassState {
        PassState {
            blend: None,
            blend_constant: wgpu::Color::BLACK,
            color_writes: wgpu::ColorWrites::ALL,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::Always,
            primitive: wgpu::PrimitiveState::default(),
            alpha_test: None,
            stencil: None,
            depth_offset: None,
        }
    }

    /// The model vertex `v0` moved to `r1` (an instruction reads one input
    /// register, as the encoding has one field for it), placed by the
    /// instance's rows (`dph` with `v12..v14`), then `dph oPos, r0,
    /// c[0..3]`; the colour `v15` times `c[53]`, the normal `v11` to
    /// `oT0`, and `extra` read as well.
    pub(crate) fn code(extra: Option<O>) -> Vec<u8> {
        let mut code = vec![Inst::mac(MacOp::Mov, Some(O::v(0)), None, None).to_temp(1, 0xf)];
        for k in 0..3u8 {
            code.push(
                Inst::mac(MacOp::Dph, Some(O::r(1)), Some(O::v(12 + k)), None).to_temp(0, 8 >> k),
            );
        }
        for k in 0..4u8 {
            code.push(
                Inst::mac(MacOp::Dph, Some(O::r(0)), Some(O::c(k)), None).to_out(
                    false,
                    OutReg::Pos,
                    8 >> k,
                ),
            );
        }
        code.push(
            Inst::mac(
                MacOp::Mul,
                Some(O::v(15)),
                Some(O::c(LOD_CONSTANT as u8)),
                None,
            )
            .to_out(false, OutReg::D0, 0xf),
        );
        code.push(Inst::mac(MacOp::Mov, Some(O::v(11)), None, None).to_out(
            false,
            OutReg::T(0),
            0xf,
        ));
        if let Some(extra) = extra {
            code.push(Inst::mac(MacOp::Mov, Some(extra), None, None).to_out(
                false,
                OutReg::T(1),
                0xf,
            ));
        }
        program(&code)
    }

    /// Semantic 0 (a three-float position) in `v0`.
    pub(crate) fn decorator(extra: Option<O>) -> DecoratorLook {
        DecoratorLook {
            look: look(),
            state: state(),
            microcode: code(extra),
            semantics: vec![0],
            inherits_cull: false,
            leaves: Vec::new(),
        }
    }

    pub(crate) fn stream() -> Vec<StreamElement> {
        vec![StreamElement::Attribute {
            semantic: 0,
            format: Attribute::Float(3),
        }]
    }

    #[test]
    fn the_program_takes_the_position_from_the_stream_and_v11_to_v15_from_the_instances() {
        let p = compile(&decorator(None), &stream()).unwrap();
        assert_eq!(p.declaration.len(), 1);
        assert_eq!(
            (p.declaration[0].register, p.declaration[0].format),
            (0, Attribute::Float(3))
        );
        assert!(p.wgsl.contains("vs_main") && p.wgsl.contains("fs_main"));
        assert_eq!(p.state, state());
    }

    #[test]
    fn a_pass_draws_its_polygon_offset_in_its_fragments() {
        let mut d = decorator(None);
        d.state.depth_offset = Some(crate::pass_state::DepthOffset { units: -1.0, slope: 2.0 });
        let p = compile(&d, &stream()).unwrap();
        assert_eq!((p.pixel.depth[1], p.pixel.depth[2]), (-1.0, 2.0));
        let view = ViewInputs {
            constants: [[0.0; 4]; VIEW_CONSTANTS],
            guest_size: (8, 8),
            size: (8, 8),
            z_scale: 16_777_215.0,
            eye_view: false,
            w_clip: None,
        };
        let (_, pixel) = uniforms(&p, &view, [0.0; 4]);
        assert_eq!((pixel.depth[1], pixel.depth[2]), (-1.0, 2.0), "over the frame's depth scale");
        let plain = compile(&decorator(None), &stream()).unwrap();
        assert_eq!((plain.pixel.depth[1], plain.pixel.depth[2]), (0.0, 0.0));
    }

    #[test]
    fn what_the_stage_does_not_set_or_supply_is_refused() {
        let e = compile(&decorator(Some(O::c(60))), &stream()).unwrap_err();
        assert!(e.contains("c[60]"), "{e}");
        let e = compile(&decorator(Some(O::v(1))), &stream()).unwrap_err();
        assert!(e.contains("do not supply"), "{e}");
        // A stream that supplies an instance register.
        let mut d = decorator(None);
        d.semantics = (0..13).collect();
        let s = vec![
            StreamElement::Attribute {
                semantic: 12,
                format: Attribute::Float(4),
            },
            stream()[0],
        ];
        assert!(compile(&d, &s).unwrap_err().contains("instance register"));
        // Nothing streamed that the program reads.
        let mut d = decorator(None);
        d.semantics = vec![7];
        assert!(compile(&d, &stream()).is_err());
        let mut d = decorator(None);
        d.look.per_draw_inputs = true;
        assert!(compile(&d, &stream()).unwrap_err().contains("per-draw"));
    }

    /// A particle model's program: `v0` placed by the callback's rows
    /// `v12..v14`, then `c[0..3]`; the tint register `tint` to `oD0`, and
    /// `extra` read as well. No `c[53]`, no `v11`.
    fn particle_code(tint: u8, extra: Option<O>) -> Vec<u8> {
        let mut code = vec![Inst::mac(MacOp::Mov, Some(O::v(0)), None, None).to_temp(1, 0xf)];
        for k in 0..3u8 {
            code.push(Inst::mac(MacOp::Dph, Some(O::r(1)), Some(O::v(12 + k)), None).to_temp(0, 8 >> k));
        }
        for k in 0..4u8 {
            code.push(Inst::mac(MacOp::Dph, Some(O::r(0)), Some(O::c(k)), None).to_out(false, OutReg::Pos, 8 >> k));
        }
        code.push(Inst::mac(MacOp::Mov, Some(O::v(tint)), None, None).to_out(false, OutReg::D0, 0xf));
        if let Some(extra) = extra {
            code.push(Inst::mac(MacOp::Mov, Some(extra), None, None).to_out(false, OutReg::T(1), 0xf));
        }
        program(&code)
    }

    fn particle_model(tint: u8, extra: Option<O>) -> DecoratorLook {
        DecoratorLook { microcode: particle_code(tint, extra), ..decorator(None) }
    }

    #[test]
    fn a_particle_models_program_takes_the_rows_and_tint_from_the_instances_and_nothing_else() {
        let p = compile_particle_model(&particle_model(15, None), &stream(), Some(15)).unwrap();
        assert_eq!(p.declaration.len(), 1, "the position alone is streamed");
        assert!(p.wgsl.contains("vs_main") && p.wgsl.contains("fs_main"));
        // The tint in another register of `v11..v15`.
        compile_particle_model(&particle_model(11, None), &stream(), Some(11)).expect("v11 holds the tint");
        // The callback sets no `v11` when the tint is elsewhere, and no
        // `c[53]`: the decorator program reads both.
        let e = compile_particle_model(&particle_model(15, Some(O::v(11))), &stream(), Some(15)).unwrap_err();
        assert!(e.contains("do not supply"), "{e}");
        let e = compile_particle_model(&decorator(None), &stream(), Some(15)).unwrap_err();
        assert!(e.contains("c[53]"), "{e}");
        // No tint input: the tint register is not given either.
        let e = compile_particle_model(&particle_model(15, None), &stream(), None).unwrap_err();
        assert!(e.contains("do not supply"), "{e}");
        // A tint register the instance buffer does not hold.
        let e = compile_particle_model(&particle_model(15, None), &stream(), Some(3)).unwrap_err();
        assert!(e.contains("v3"), "{e}");
        // The stream may feed no instance register.
        let mut d = particle_model(15, Some(O::v(11)));
        d.semantics = (0..12).collect();
        let s = vec![StreamElement::Attribute { semantic: 11, format: Attribute::Float(4) }, stream()[0]];
        assert!(compile_particle_model(&d, &s, Some(15)).unwrap_err().contains("instance register"));
    }

    /// A game view gives the whole of `c[0..17]`: a program reading the
    /// view's basis, window mapping or `c[10].z` compiles.
    #[test]
    fn every_view_register_is_given_to_a_decorator_program() {
        let reads = [O::c(4), O::c(5), O::c(6), O::c(8), O::c(9)];
        for read in reads.into_iter().chain([O::c(10).swz("z")]) {
            compile(&decorator(Some(read)), &stream()).expect("given");
        }
    }

    #[test]
    fn a_sets_vertices_are_gathered_by_the_declaration_and_c53_is_the_batchs() {
        let p = compile(&decorator(None), &stream()).unwrap();
        let positions: [[f32; 3]; 2] = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]];
        let set = SetGeometry {
            stream_type: 1,
            stride: 12,
            vertices: positions
                .iter()
                .flatten()
                .flat_map(|f| f.to_le_bytes())
                .collect(),
            indices: vec![0, 1, 1],
        };
        let b = buffers(&p, &set).unwrap();
        assert_eq!(
            (b.registers.as_slice(), b.formats.as_slice()),
            (&[0u8][..], &[Attribute::Float(3)][..])
        );
        assert_eq!(b.vertices.len(), 2);
        assert_eq!(b.vertices[1][..12], set.vertices[12..]);
        assert_eq!(b.indices, [0, 1, 1]);
        assert!(
            buffers(
                &p,
                &SetGeometry {
                    stride: 0,
                    ..set.clone()
                }
            )
            .is_err()
        );
        let short = SetGeometry {
            vertices: set.vertices[..20].to_vec(),
            ..set
        };
        assert!(buffers(&p, &short).is_err(), "a vertex past the stream");
        let view = ViewInputs {
            constants: [[0.5; 4]; VIEW_CONSTANTS],
            guest_size: (8, 8),
            size: (8, 8),
            z_scale: 1.0,
            eye_view: false,
            w_clip: None,
        };
        let (v, _) = uniforms(&p, &view, [1.0, 2.0, 0.0, 1.0]);
        assert_eq!(v.constants[LOD_CONSTANT], [1.0, 2.0, 0.0, 1.0]);
        assert_eq!(v.constants[0], [0.5; 4]);
    }

    /// An engine-driven blend-colour alpha from the instance's scalar 21
    /// goes over the pass's own colour; one from a draw's input refuses.
    #[test]
    fn a_pass_takes_its_engine_driven_states_from_the_instance() {
        use gfx::state::RenderStateType as R;
        use tags_material::{EngineInputs, ResolvedLayer, ResolvedPass};
        use tags::shader::{ExternalBinding, RenderStateValue};
        let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
        let slot = |t| {
            (0..=255u8)
                .find(|&s| R::from_guest_index(&table, u32::from(s)) == Some(t))
                .expect("a 5849 slot")
        };
        let rs = |t, value| RenderStateValue {
            state: slot(t),
            value,
        };
        let mut imp = crate::engine_states::tests::implementation(
            vec![
                rs(R::AlphaBlendEnable, 0),
                rs(R::ZWriteEnable, 1),
                rs(R::BlendColor, 0x00ff_ffff),
            ],
            0,
        );
        imp.input_reads.scalars = 1 << 21;
        imp.engine_render_states = vec![ExternalBinding {
            bytes: [0, 1, 0, 21],
        }];
        let mut material = TagMaterial {
            shader: TagId(0xe000_0100),
            template: TagId(0xe000_0101),
            inputs: EngineInputs::default(),
            layers: vec![ResolvedLayer {
                lod: 0,
                layer: 3,
                passes: vec![ResolvedPass {
                    index: 0,
                    pass: TagId(0xe000_0200),
                    implementations: vec![imp],
                }],
            }],
        };
        material.inputs.scalars[21] = 1.0;
        let mut program = |_: TagId| Some((code(None), vec![0]));
        let look = decorator_look(&material, 0, 3, 0, &mut program).unwrap();
        assert_eq!(look.state.blend_constant, wgpu::Color::WHITE);
        material.layers[0].passes[0].implementations[0].engine_render_states =
            vec![ExternalBinding {
                bytes: [0, 1, 0, 3],
            }];
        let e = decorator_look(&material, 0, 3, 0, &mut program).unwrap_err();
        assert!(
            e.contains("engine-driven states") && e.contains("PerDraw"),
            "{e}"
        );
    }

    /// The draw sets no stencil, so a pass that sets its own draws it.
    #[test]
    fn a_pass_that_sets_its_own_stencil_draws_it() {
        use gfx::state::{CompareFunc, RenderStateType as R, StencilOp};
        use tags_material::{EngineInputs, ResolvedLayer, ResolvedPass};
        use tags::shader::RenderStateValue;
        let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
        let slot = |t| {
            (0..=255u8)
                .find(|&s| R::from_guest_index(&table, u32::from(s)) == Some(t))
                .expect("a 5849 slot")
        };
        let rs = |t, value| RenderStateValue { state: slot(t), value };
        let imp = crate::engine_states::tests::implementation(
            vec![
                rs(R::AlphaBlendEnable, 0),
                rs(R::ZWriteEnable, 1),
                rs(R::StencilEnable, 1),
                rs(R::StencilFunc, CompareFunc::Equal.xbox_value()),
                rs(R::StencilRef, 0x40),
                rs(R::StencilMask, 0xff),
                rs(R::StencilWriteMask, 0),
                rs(R::StencilFail, StencilOp::Keep.xbox_value()),
                rs(R::StencilZFail, StencilOp::Keep.xbox_value()),
                rs(R::StencilPass, StencilOp::Keep.xbox_value()),
            ],
            0,
        );
        let material = TagMaterial {
            shader: TagId(0xe000_0100),
            template: TagId(0xe000_0101),
            inputs: EngineInputs::default(),
            layers: vec![ResolvedLayer {
                lod: 0,
                layer: 3,
                passes: vec![ResolvedPass { index: 0, pass: TagId(0xe000_0200), implementations: vec![imp] }],
            }],
        };
        let mut program = |_: TagId| Some((code(None), vec![0]));
        let look = decorator_look(&material, 0, 3, 0, &mut program).expect("not refused");
        let own = look.state.stencil.expect("its own stencil");
        assert_eq!((own.enable, own.func, own.reference), (true, CompareFunc::Equal, 0x40));
        assert_eq!(look.state.own_stencil_reference(), Some(0x40));
        assert!(look.state.writes_depth_stencil(), "the depth write");
    }

    /// A placement's guest draw is skipped only where what it leaves set
    /// already holds: its list at the values it sets (an engine-driven
    /// value over the list's own), its restore list, and `TwoSidedLighting`
    /// off.
    #[test]
    fn a_skipped_placement_holds_only_when_what_its_draw_leaves_already_holds() {
        use gfx::state::RenderStateType as R;
        use std::collections::HashMap;
        use tags_material::{EngineInputs, ResolvedLayer, ResolvedPass};
        use tags::shader::ExternalBinding;
        let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
        let slot = |t| {
            (0..=255u8)
                .find(|&s| R::from_guest_index(&table, u32::from(s)) == Some(t))
                .expect("a 5849 slot")
        };
        let rs = |t, value| RenderStateValue {
            state: slot(t),
            value,
        };
        let mut imp = crate::engine_states::tests::implementation(
            vec![
                rs(R::AlphaBlendEnable, 0),
                rs(R::ZWriteEnable, 1),
                rs(R::BlendColor, 0x00ff_ffff),
            ],
            0,
        );
        imp.restore_states = vec![rs(R::AlphaTestEnable, 0)];
        // The blend colour's alpha from the instance's scalar 21 (1.0).
        imp.input_reads.scalars = 1 << 21;
        imp.engine_render_states = vec![ExternalBinding {
            bytes: [0, 1, 0, 21],
        }];
        let mut material = TagMaterial {
            shader: TagId(0xe000_0100),
            template: TagId(0xe000_0101),
            inputs: EngineInputs::default(),
            layers: vec![ResolvedLayer {
                lod: 0,
                layer: 3,
                passes: vec![ResolvedPass {
                    index: 0,
                    pass: TagId(0xe000_0200),
                    implementations: vec![imp],
                }],
            }],
        };
        material.inputs.scalars[21] = 1.0;
        let mut program = |_: TagId| Some((code(None), vec![0]));
        let look = decorator_look(&material, 0, 3, 0, &mut program).unwrap();
        let blend = rs(R::BlendColor, 0xffff_ffff);
        assert_eq!(
            look.leaves,
            [
                rs(R::AlphaBlendEnable, 0),
                rs(R::ZWriteEnable, 1),
                blend,
                rs(R::AlphaTestEnable, 0)
            ],
            "the driven value in place of the list's"
        );
        let two_sided = table
            .canonical_to_guest(TWO_SIDED_LIGHTING)
            .expect("a 5849 slot");
        let mut device: HashMap<u32, u32> = look
            .leaves
            .iter()
            .map(|s| (u32::from(s.state), s.value))
            .collect();
        device.insert(two_sided, 0);
        let holds =
            |device: &HashMap<u32, u32>| skip_holds(&look, &|slot| device.get(&slot).copied());
        assert!(holds(&device));
        let with = |slot: u8, value: u32| {
            let mut d = device.clone();
            d.insert(u32::from(slot), value);
            d
        };
        assert!(
            !holds(&with(blend.state, 0x00ff_ffff)),
            "the draw would set the driven value"
        );
        assert!(
            !holds(&with(slot(R::AlphaTestEnable), 1)),
            "the switch after it would restore AlphaTestEnable"
        );
        assert!(
            !holds(&with(slot(R::ZWriteEnable), 0)),
            "the draw would set ZWriteEnable"
        );
        let mut lit = device.clone();
        lit.insert(two_sided, 1);
        assert!(!holds(&lit), "the draw leaves two-sided lighting off");
        let mut unread = device.clone();
        unread.remove(&u32::from(slot(R::AlphaBlendEnable)));
        assert!(!holds(&unread), "a state that does not read");
    }

    /// A pass that turns depth writes off and its restore list back on is
    /// skipped over a device that holds them on: the switch after the
    /// guest's draw would leave them on, as skipping it does.
    #[test]
    fn a_placement_whose_restore_list_writes_back_what_it_sets_holds() {
        use gfx::state::RenderStateType as R;
        use std::collections::HashMap;
        use tags_material::{EngineInputs, ResolvedLayer, ResolvedPass};
        let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
        let slot = |t| {
            (0..=255u8)
                .find(|&s| R::from_guest_index(&table, u32::from(s)) == Some(t))
                .expect("a 5849 slot")
        };
        let rs = |t, value| RenderStateValue {
            state: slot(t),
            value,
        };
        let mut imp = crate::engine_states::tests::implementation(
            vec![rs(R::AlphaBlendEnable, 0), rs(R::ZWriteEnable, 0)],
            0,
        );
        imp.restore_states = vec![rs(R::ZWriteEnable, 1)];
        let material = TagMaterial {
            shader: TagId(0xe000_0100),
            template: TagId(0xe000_0101),
            inputs: EngineInputs::default(),
            layers: vec![ResolvedLayer {
                lod: 0,
                layer: 3,
                passes: vec![ResolvedPass {
                    index: 0,
                    pass: TagId(0xe000_0200),
                    implementations: vec![imp],
                }],
            }],
        };
        let mut program = |_: TagId| Some((code(None), vec![0]));
        let look = decorator_look(&material, 0, 3, 0, &mut program).unwrap();
        assert_eq!(
            look.leaves,
            [rs(R::AlphaBlendEnable, 0), rs(R::ZWriteEnable, 1)],
            "the restore's value, not the list's"
        );
        let two_sided = table
            .canonical_to_guest(TWO_SIDED_LIGHTING)
            .expect("a 5849 slot");
        let device = |z: u32| -> HashMap<u32, u32> {
            [
                (u32::from(slot(R::AlphaBlendEnable)), 0),
                (u32::from(slot(R::ZWriteEnable)), z),
                (two_sided, 0),
            ]
            .into_iter()
            .collect()
        };
        let holds =
            |device: &HashMap<u32, u32>| skip_holds(&look, &|slot| device.get(&slot).copied());
        assert!(
            holds(&device(1)),
            "depth writes off for the draw, back on after it"
        );
        assert!(
            !holds(&device(0)),
            "the restore would turn on depth writes the device holds off"
        );
    }

    /// A lightmap stage binds the globals' bitmap when it is uniform, as
    /// an object's does; a bitmap stage its own image.
    #[test]
    fn a_lightmap_stage_takes_the_uniform_globals_bitmap() {
        let mut p = compile(&decorator(None), &stream()).unwrap();
        let base = TagId(0xe000_0007);
        p.stages = [
            Stage::Bitmap {
                bitmap: base,
                image: 0,
            },
            Stage::Lightmap,
            Stage::Empty,
            Stage::Empty,
        ];
        p.dims = [Some(TextureDim::D2), Some(TextureDim::D2), None, None];
        let image = |rgba: Vec<u8>| Image::from_rgba(2, 1, rgba, Vec::new());
        let grey = image(vec![9, 9, 9, 255, 9, 9, 9, 255]);
        let varied = image(vec![9, 9, 9, 255, 1, 2, 3, 255]);
        let bitmap = |id: TagId, n: u32| (id == base && n == 0).then(|| varied.clone());
        let got = stage_images(&p, &bitmap, Some(&grey)).unwrap();
        assert_eq!(
            (got[0].as_ref(), got[1].as_ref(), got[2].as_ref()),
            (Some(&varied), Some(&grey), None)
        );
        assert!(
            stage_images(&p, &bitmap, Some(&varied))
                .unwrap_err()
                .contains("not uniform")
        );
        assert!(
            stage_images(&p, &bitmap, None)
                .unwrap_err()
                .contains("did not load")
        );
        assert!(
            stage_images(&p, &|_, _| None, Some(&grey))
                .unwrap_err()
                .contains("stage 0 bitmap")
        );
    }
}
